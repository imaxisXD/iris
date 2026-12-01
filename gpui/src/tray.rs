//! Windows: Iris in the notification area (the tray), with the same hand-cut paper slip that
//! hangs from the Mac's menu bar flower. Left-clicking the flower opens or closes the slip
//! anchored above the taskbar (or beside it on a side taskbar, and cleanly above the taskbar when
//! clicked from Windows 11's overflow flyout); right-clicking gives the system's small menu
//! (`Open Iris`, `Quit Iris`) as an always-available native fallback.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use gpui::{App, AsyncApp, DisplayId, point, px, size};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, Rect as TrayRect, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};

use crate::live_slip::{PhysicalAnchor, Placement};
use crate::slip::{self, Tail, TailEdge};

thread_local! {
    /// The icon lives as long as Iris: dropping it takes it out of the tray.
    static TRAY: RefCell<Option<TrayIcon>> = const { RefCell::new(None) };
    /// Foreground window hook so "Check text" / "Quick Fix" from the slip know which app you
    /// were typing in before the taskbar click stole focus.
    static FG_HOOK: RefCell<Option<HWINEVENTHOOK>> = const { RefCell::new(None) };
    /// Last observed taskbar theme (`true` = light taskbar), to refresh the tray icon on change.
    static LAST_LIGHT_BAR: RefCell<Option<bool>> = const { RefCell::new(None) };
}

/// Last real non-Iris, non-taskbar foreground window observed before a tray click.
static LAST_TARGET: AtomicIsize = AtomicIsize::new(0);

/// Active slip window's HWND (`0` when closed) and whether it has actually taken foreground yet.
static SLIP_HWND: AtomicIsize = AtomicIsize::new(0);
static SLIP_SEEN_FG: AtomicBool = AtomicBool::new(false);

/// Channel to deliver `Ask::CloseSlip` from `EVENT_SYSTEM_FOREGROUND` back to GPUI's main loop.
static ASK_TX: OnceLock<async_channel::Sender<Ask>> = OnceLock::new();

/// Coordinates tray clicks with `WM_ACTIVATE` focus-loss dismissal so clicking the tray icon
/// while the slip is open always closes it cleanly instead of closing-then-reopening.
static TOGGLE: Mutex<ToggleGuard> = Mutex::new(ToggleGuard::new());

struct ToggleGuard {
    slip_open: bool,
    suppress_next_up: bool,
    closed_by_tray_at: Option<Instant>,
}

impl ToggleGuard {
    const fn new() -> Self {
        Self {
            slip_open: false,
            suppress_next_up: false,
            closed_by_tray_at: None,
        }
    }

    fn on_slip_opened(&mut self) {
        self.slip_open = true;
        self.suppress_next_up = false;
        self.closed_by_tray_at = None;
    }

    fn on_slip_closed(&mut self) {
        self.slip_open = false;
    }

    fn on_slip_deactivated(&mut self, cursor_over_tray: bool, now: Instant) {
        self.slip_open = false;
        if cursor_over_tray {
            self.suppress_next_up = true;
            self.closed_by_tray_at = Some(now);
        }
    }

    /// Left button pressed (or double-clicked) on the tray icon. Returns `true` if the open
    /// slip should be closed immediately.
    fn on_tray_left_down(&mut self, now: Instant) -> bool {
        if self.slip_open {
            self.suppress_next_up = true;
            self.closed_by_tray_at = Some(now);
            return true;
        }
        // Windows 11's XAML taskbar delays delivering WM_LBUTTONDOWN + WM_LBUTTONUP until
        // release even on a long press-and-hold (e.g. 650 ms). If deactivation while cursor
        // was over the tray icon already armed `suppress_next_up` and the cursor never left
        // the icon (`on_tray_leave`), keep `suppress_next_up` armed so the release doesn't reopen!
        if self.suppress_next_up {
            return false;
        }
        if self.closed_by_tray_at.is_some_and(|t| now.saturating_duration_since(t) < Duration::from_millis(120)) {
            self.suppress_next_up = true;
            return false;
        }
        self.closed_by_tray_at = None;
        false
    }

    /// Called once the physical mouse button finishes releasing after a deactivation on the tray
    /// icon (when the user dragged off and released outside, or after the release window passed).
    fn clear_stale_suppression(&mut self) {
        if !self.slip_open {
            self.suppress_next_up = false;
            self.closed_by_tray_at = None;
        }
    }

    /// Pointer moved off the tray icon: if the user pressed down on the icon to close the slip
    /// and dragged away before releasing outside, clear suppression so the next click opens.
    fn on_tray_leave(&mut self) {
        self.clear_stale_suppression();
    }

    /// Left button released on the tray icon. Returns `true` if this release should toggle open.
    fn on_tray_left_up(&mut self, now: Instant) -> bool {
        if self.suppress_next_up {
            self.suppress_next_up = false;
            self.closed_by_tray_at = None;
            return false;
        }
        if self.closed_by_tray_at.is_some_and(|t| now.saturating_duration_since(t) < Duration::from_millis(250)) {
            self.closed_by_tray_at = None;
            return false;
        }
        true
    }

    /// Right click on the tray icon: close any open slip so the native menu doesn't overlap it.
    fn on_tray_right_click(&mut self) -> bool {
        self.suppress_next_up = false;
        self.closed_by_tray_at = None;
        self.slip_open
    }
}

/// Called when the slip opens on Windows.
pub fn note_slip_opened() {
    SLIP_SEEN_FG.store(false, Ordering::SeqCst);
    if let Ok(mut g) = TOGGLE.lock() {
        g.on_slip_opened();
    }
}

/// Records the live slip's Win32 HWND so `EVENT_SYSTEM_FOREGROUND` can dismiss it reliably
/// whenever the user clicks outside (empty desktop, another app, Start Menu, Alt+Tab, taskbar).
pub fn note_slip_hwnd(raw: isize, already_fg: bool) {
    SLIP_HWND.store(raw, Ordering::SeqCst);
    if already_fg {
        SLIP_SEEN_FG.store(true, Ordering::SeqCst);
    }
}

/// Marks that the slip has taken foreground focus.
pub fn note_slip_foreground(raw: isize) {
    if SLIP_HWND.load(Ordering::SeqCst) == raw {
        SLIP_SEEN_FG.store(true, Ordering::SeqCst);
    }
}

/// Returns `true` when the recorded slip HWND still exists and is visible on screen.
fn slip_hwnd_alive() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{IsWindow, IsWindowVisible};
    let raw = SLIP_HWND.load(Ordering::SeqCst);
    if raw == 0 {
        return false;
    }
    let hwnd = HWND(raw as _);
    unsafe { IsWindow(Some(hwnd)).as_bool() && IsWindowVisible(hwnd).as_bool() }
}

/// Called when the slip window drops on Windows.
pub fn note_slip_closed() {
    SLIP_HWND.store(0, Ordering::SeqCst);
    SLIP_SEEN_FG.store(false, Ordering::SeqCst);
    if let Ok(mut g) = TOGGLE.lock() {
        g.on_slip_closed();
    }
}

/// Called when the slip loses activation (`WM_ACTIVATE` inactive or foreground change) on Windows.
pub fn note_slip_deactivated() {
    let over_tray = cursor_over_tray();
    let now = Instant::now();
    if let Ok(mut g) = TOGGLE.lock() {
        g.on_slip_deactivated(over_tray, now);
    }
    if over_tray {
        // Watch until the physical left mouse button releases:
        // - If released OFF the tray icon (drag-off), clear suppression immediately so the next click opens.
        // - If released ON the tray icon (even after a long press-and-hold), keep suppression armed
        //   just long enough (~150 ms) for Windows 11's XAML taskbar to deliver WM_LBUTTONUP, then clear.
        let rect = TRAY.with(|t| t.borrow().as_ref().and_then(|t| t.rect()));
        std::thread::spawn(move || {
            use windows::Win32::Foundation::POINT;
            use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
            use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                let down = unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 };
                if !down {
                    break;
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            let still_over = rect.is_some_and(|r| {
                let mut p = POINT::default();
                if unsafe { GetCursorPos(&mut p) }.is_err() {
                    return false;
                }
                let l = r.position.x.round() as i32 - 4;
                let t = r.position.y.round() as i32 - 4;
                p.x >= l && p.x <= l + r.size.width as i32 + 8 && p.y >= t && p.y <= t + r.size.height as i32 + 8
            });
            if still_over {
                std::thread::sleep(Duration::from_millis(150));
            }
            if let Ok(mut g) = TOGGLE.lock() {
                g.clear_stale_suppression();
            }
        });
    }
}

fn cursor_over_tray() -> bool {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let Some(rect) = TRAY.with(|t| t.borrow().as_ref().and_then(|t| t.rect())) else {
        return false;
    };
    let mut p = POINT::default();
    if unsafe { GetCursorPos(&mut p) }.is_err() {
        return false;
    }
    let l = rect.position.x.round() as i32 - 4;
    let t = rect.position.y.round() as i32 - 4;
    let r = l + rect.size.width as i32 + 8;
    let b = t + rect.size.height as i32 + 8;
    p.x >= l && p.x <= r && p.y >= t && p.y <= b
}

/// What a tray event asked for, carried from the tray's window procedure to GPUI's main loop.
enum Ask {
    ToggleSlip {
        rect: Option<[i32; 4]>,
        cursor: (i32, i32),
        target: Option<isize>,
    },
    CloseSlip,
    OpenSettings,
    Quit,
}

// MARK: - Foreground window tracking

fn is_shell_class(class: &str) -> bool {
    matches!(
        class,
        "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "NotifyIconOverflowWindow"
            | "TopLevelWindowForOverflowXamlIsland"
            | "Windows.UI.Core.CoreWindow"
            | "Progman"
            | "WorkerW"
            | "#32768"
            | "Xaml_WindowedPopupClass"
            | "MultitaskingViewFrame"
            | "TaskListThumbnailWnd"
            | "Shell_InputSwitchTopLevelWindow"
    )
}

fn is_trackable_target(hwnd: HWND) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible,
    };
    if hwnd.0.is_null() {
        return false;
    }
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() || !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || pid == std::process::id() {
            return false;
        }
        let mut buf = [0u16; 128];
        let n = GetClassNameW(hwnd, &mut buf) as usize;
        if n == 0 {
            return false;
        }
        let class = String::from_utf16_lossy(&buf[..n]);
        !is_shell_class(&class)
    }
}

unsafe extern "system" fn foreground_hook(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _event_thread: u32,
    _event_time: u32,
) {
    let raw = hwnd.0 as isize;
    let slip = SLIP_HWND.load(Ordering::SeqCst);
    if slip != 0 {
        if raw == slip {
            SLIP_SEEN_FG.store(true, Ordering::SeqCst);
            return;
        }
        if SLIP_SEEN_FG.load(Ordering::SeqCst) {
            note_slip_deactivated();
            if let Some(tx) = ASK_TX.get() {
                let _ = tx.try_send(Ask::CloseSlip);
            }
        }
    }
    if is_trackable_target(hwnd) {
        LAST_TARGET.store(raw, Ordering::SeqCst);
    }
}

fn install_foreground_hook() {
    use windows::Win32::UI::WindowsAndMessaging::{
        EVENT_SYSTEM_FOREGROUND, GetForegroundWindow, WINEVENT_OUTOFCONTEXT,
    };
    unsafe {
        let fg = GetForegroundWindow();
        if is_trackable_target(fg) {
            LAST_TARGET.store(fg.0 as isize, Ordering::SeqCst);
        }
        let hook = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(foreground_hook),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        if !hook.0.is_null() {
            FG_HOOK.with(|h| *h.borrow_mut() = Some(hook));
        }
    }
}

/// Snapshot the last real editor/app window before the taskbar stole focus.
fn capture_target_for_slip() -> Option<isize> {
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    let fg = unsafe { GetForegroundWindow() };
    if is_trackable_target(fg) {
        let raw = fg.0 as isize;
        LAST_TARGET.store(raw, Ordering::SeqCst);
        return Some(raw);
    }
    let saved = LAST_TARGET.load(Ordering::SeqCst);
    (saved != 0 && is_trackable_target(HWND(saved as _))).then_some(saved)
}

/// Hands foreground focus back to the app that was active before the tray click (called while
/// Iris's slip still holds foreground, so `SetForegroundWindow` succeeds cleanly).
pub fn restore_target(raw: isize) -> bool {
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId, SetForegroundWindow,
    };
    let hwnd = HWND(raw as _);
    if !is_trackable_target(hwnd) {
        return false;
    }
    unsafe {
        if SetForegroundWindow(hwnd).as_bool() {
            return true;
        }
        let front = GetForegroundWindow();
        let theirs = GetWindowThreadProcessId(front, None);
        let ours = GetCurrentThreadId();
        let joined = theirs != 0 && theirs != ours && AttachThreadInput(ours, theirs, true).as_bool();
        let ok = SetForegroundWindow(hwnd).as_bool();
        if joined {
            let _ = AttachThreadInput(ours, theirs, false);
        }
        ok
    }
}

// MARK: - Tray icon & tooltip

/// The flower at the tray's size: 16 pixels at 100% scaling, more on a sharper screen.
fn icon_for(light_bar: bool) -> Option<tray_icon::Icon> {
    use windows::Win32::UI::HiDpi::GetDpiForSystem;
    let dpi = unsafe { GetDpiForSystem() }.max(96) as f32;
    let px = (16.0 * dpi / 96.0).round();
    let dark = !light_bar;
    let png = crate::menubar::png(dark, px / 18.0);
    let rgba = image::load_from_memory(&png).ok()?.to_rgba8();
    let (w, h) = rgba.dimensions();
    tray_icon::Icon::from_rgba(rgba.into_raw(), w, h).ok()
}

fn light_taskbar() -> bool {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows::core::w;
    let mut value: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    let ok = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut _),
            Some(&mut size),
        )
    };
    ok.is_ok() && value == 1
}

/// Refreshes the tray icon if Windows' taskbar light/dark theme changed since launch.
fn refresh_icon_theme() {
    let light = light_taskbar();
    let changed = LAST_LIGHT_BAR.with(|b| {
        let prev = *b.borrow();
        if prev != Some(light) {
            *b.borrow_mut() = Some(light);
            true
        } else {
            false
        }
    });
    if changed && let Some(ic) = icon_for(light) {
        TRAY.with(|t| {
            if let Some(t) = t.borrow().as_ref() {
                let _ = t.set_icon(Some(ic));
            }
        });
    }
}

/// The tooltip: Iris, how the model stands, and any available or urgent update.
fn tooltip(cx: &App) -> String {
    let verdict = crate::update_watch::verdict(cx);
    if verdict.is_hard() {
        return "Iris: update needed".into();
    }
    let state = match crate::brain::get(cx).map(|b| b.read(cx).engine.clone()) {
        Some(crate::brain::Engine::Ready(_)) => "ready",
        Some(crate::brain::Engine::Loading) => "waking up",
        Some(crate::brain::Engine::Downloading(_)) => "getting the model",
        Some(crate::brain::Engine::Failed(_)) => "the model needs a look",
        _ => "resting",
    };
    if let crate::update_policy::Verdict::Available { target, .. } = verdict {
        return format!("Iris: {state} · {target} is out");
    }
    format!("Iris: {state}")
}

// MARK: - Slip placement

fn tray_rect_to_array(r: TrayRect) -> Option<[i32; 4]> {
    let l = r.position.x.round() as i32;
    let t = r.position.y.round() as i32;
    let w = r.size.width as i32;
    let h = r.size.height as i32;
    (w > 0 && h > 0).then_some([l, t, l + w, t + h])
}

/// Pure geometry calculation for anchoring the slip to a Windows tray icon on any taskbar edge
/// (bottom, top, left, right, auto-hide) or inside Windows 11's `^` overflow flyout.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ComputedPlacement {
    x_px: i32,
    top_px: i32,
    y_anchor_px: i32,
    init_h_pt: f32,
    tail: Tail,
}

fn compute_placement(
    icon_rect: Option<[i32; 4]>,
    cursor_px: (i32, i32),
    mon: [i32; 4],
    work: [i32; 4],
    scale: f64,
    slip_w: f32,
    est_h: f32,
) -> ComputedPlacement {
    let valid_icon = icon_rect.filter(|&[l, t, r, b]| {
        r > l && b > t && r >= mon[0] - 64 && l <= mon[2] + 64 && b >= mon[1] - 64 && t <= mon[3] + 64
    });
    let (il, it, ir, ib) = match valid_icon {
        Some([l, t, r, b]) => (l, t, r, b),
        None => (cursor_px.0 - 12, cursor_px.1 - 12, cursor_px.0 + 12, cursor_px.1 + 12),
    };
    let icx = (il + ir) / 2;
    let icy = (it + ib) / 2;

    let bottom_bar = mon[3] - work[3] >= 16;
    let top_bar = work[1] - mon[1] >= 16;
    let right_bar = mon[2] - work[2] >= 16;
    let left_bar = work[0] - mon[0] >= 16;

    let side_pad = (18.0 * scale).round() as i32;
    let gap = (2.0 * scale).round() as i32;
    let margin = (8.0 * scale).round() as i32;
    let win_w = ((slip_w + 36.0) as f64 * scale).round() as i32;
    let max_h_pt = ((work[3] - work[1]) as f64 / scale - 16.0).max(220.0) as f32;
    let init_h_pt = est_h.min(max_h_pt);
    let win_h = (init_h_pt as f64 * scale).round() as i32;

    if bottom_bar || (!top_bar && !right_bar && !left_bar && icy >= (mon[1] + mon[3]) / 2) {
        // Pinned icons sit inside the taskbar band (below `work[3]`); icons inside Windows 11's
        // `^` overflow flyout float above `work[3]` and that flyout closes as soon as the slip
        // opens, so anchor flush to the taskbar edge instead of floating in mid-air.
        let on_taskbar = ib > work[3] || it >= work[3] - 4;
        let y_anchor_px = if on_taskbar { it.min(work[3]) - gap } else { work[3] - gap };
        let ideal_x = icx - win_w / 2;
        let min_x = work[0] + margin - side_pad;
        let max_x = (work[2] - margin - win_w + side_pad).max(min_x);
        let x_px = ideal_x.clamp(min_x, max_x);
        let tail_offset = (ideal_x - x_px) as f32 / scale as f32;
        let top_px = (y_anchor_px - win_h).max(work[1]);
        ComputedPlacement {
            x_px,
            top_px,
            y_anchor_px,
            init_h_pt,
            tail: Tail { edge: TailEdge::Bottom, offset: tail_offset },
        }
    } else if top_bar || (!right_bar && !left_bar) {
        let on_taskbar = it < work[1] || ib <= work[1] + 4;
        let y_anchor_px = if on_taskbar { ib.max(work[1]) + gap } else { work[1] + gap };
        let ideal_x = icx - win_w / 2;
        let min_x = work[0] + margin - side_pad;
        let max_x = (work[2] - margin - win_w + side_pad).max(min_x);
        let x_px = ideal_x.clamp(min_x, max_x);
        let tail_offset = (ideal_x - x_px) as f32 / scale as f32;
        let top_px = y_anchor_px.min((work[3] - win_h).max(work[1]));
        ComputedPlacement {
            x_px,
            top_px,
            y_anchor_px,
            init_h_pt,
            tail: Tail { edge: TailEdge::Top, offset: tail_offset },
        }
    } else if right_bar {
        let x_px = (work[2] - margin - win_w + side_pad).max(work[0] + margin - side_pad);
        let y_anchor_px = (icy - win_h / 2).clamp(work[1] + margin, (work[3] - margin - win_h).max(work[1] + margin));
        ComputedPlacement {
            x_px,
            top_px: y_anchor_px,
            y_anchor_px,
            init_h_pt,
            tail: Tail { edge: TailEdge::None, offset: 0.0 },
        }
    } else {
        let x_px = work[0] + margin - side_pad;
        let y_anchor_px = (icy - win_h / 2).clamp(work[1] + margin, (work[3] - margin - win_h).max(work[1] + margin));
        ComputedPlacement {
            x_px,
            top_px: y_anchor_px,
            y_anchor_px,
            init_h_pt,
            tail: Tail { edge: TailEdge::None, offset: 0.0 },
        }
    }
}

fn current_slip_width(cx: &App) -> f32 {
    let setup_complete = crate::live_setup::progress(cx).is_complete();
    let ready = crate::brain::get(cx).is_some_and(|b| matches!(b.read(cx).engine, crate::brain::Engine::Ready(_)));
    let posture = crate::update_watch::posture(cx);
    let groups = slip::rows_with_update(crate::app::shortcut_taken(), setup_complete, ready, posture.slip_command.as_deref());
    let probe = slip::Slip {
        engine: slip::Engine::Idle,
        groups,
        highlighted: None,
        busy: vec![],
        setup_line: None,
        setup_garden: None,
        update_line: posture.slip_header_line,
        problem_line: None,
        updating: None,
        page: None,
    };
    slip::width_for(&probe)
}

fn display_for_point(x_pt: f32, y_pt: f32, cx: &App) -> Option<DisplayId> {
    for d in cx.displays() {
        let b = d.bounds();
        let (bx, by, bw, bh): (f32, f32, f32, f32) = (b.origin.x.into(), b.origin.y.into(), b.size.width.into(), b.size.height.into());
        if x_pt >= bx && x_pt < bx + bw && y_pt >= by && y_pt < by + bh {
            return Some(d.id());
        }
    }
    cx.primary_display().map(|d| d.id())
}

fn place_for_tray(icon_rect: Option<[i32; 4]>, cursor: (i32, i32), cx: &App) -> Placement {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint};

    let probe_pt = match icon_rect {
        Some([l, t, r, b]) if r > l && b > t => POINT { x: (l + r) / 2, y: (t + b) / 2 },
        _ => POINT { x: cursor.0, y: cursor.1 },
    };
    let (mon, work, scale) = unsafe {
        let hmon = MonitorFromPoint(probe_pt, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(hmon, &mut info).as_bool() {
            let m: RECT = info.rcMonitor;
            let w: RECT = info.rcWork;
            let s = crate::screen_scale_at(probe_pt.x, probe_pt.y);
            ([m.left, m.top, m.right, m.bottom], [w.left, w.top, w.right, w.bottom], s)
        } else {
            ([0, 0, 1920, 1080], [0, 0, 1920, 1040], 1.0)
        }
    };

    let slip_w = current_slip_width(cx);
    // Estimate matches typical resting/ready slip height (~382 pt), refined cleanly on frame 1.
    let est_h = if crate::live_setup::progress(cx).is_complete() { 396.0 } else { 310.0 };
    let c = compute_placement(icon_rect, cursor, mon, work, scale, slip_w, est_h);

    let origin_x_pt = (c.x_px as f64 / scale) as f32;
    let origin_y_pt = (c.top_px as f64 / scale) as f32;
    let center_x_pt = origin_x_pt + (slip_w + 36.0) / 2.0;
    let center_y_pt = origin_y_pt + c.init_h_pt / 2.0;

    Placement {
        origin: point(px(origin_x_pt), px(origin_y_pt)),
        size: size(px(slip_w + 36.0), px(c.init_h_pt)),
        tail: c.tail,
        display_id: display_for_point(center_x_pt, center_y_pt, cx),
        physical_anchor: Some(PhysicalAnchor {
            x_px: c.x_px,
            y_px: c.y_anchor_px,
            mon_left_px: work[0],
            mon_top_px: work[1],
            mon_right_px: work[2],
            mon_bottom_px: work[3],
            scale: scale as f32,
        }),
    }
}

// MARK: - Install

/// Puts the flower in the tray and answers its clicks.
pub fn install(cx: &mut App) {
    // GPUI quits with the last window on Windows; Iris lives on in the tray until Quit Iris.
    cx.set_quit_mode(gpui::QuitMode::Explicit);
    install_foreground_hook();

    let (tx, rx) = async_channel::unbounded::<Ask>();
    let _ = ASK_TX.set(tx.clone());
    let open = MenuItem::with_id("open", "Open Iris", true, None);
    let quit = MenuItem::with_id("quit", "Quit Iris", true, None);
    let menu = Menu::new();
    let _ = menu.append_items(&[&open, &PredefinedMenuItem::separator(), &quit]);

    let light = light_taskbar();
    LAST_LIGHT_BAR.with(|b| *b.borrow_mut() = Some(light));
    let built = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        // Left click opens Iris's paper slip; right click keeps the native Open / Quit menu.
        .with_menu_on_left_click(false)
        .with_tooltip(tooltip(cx))
        .with_icon(match icon_for(light) {
            Some(i) => i,
            None => return eprintln!("tray: no icon"),
        })
        .build();
    let tray = match built {
        Ok(t) => t,
        Err(e) => return eprintln!("tray: {e}"),
    };
    TRAY.with(|t| *t.borrow_mut() = Some(tray));

    // Both handlers run inside the tray window's procedure, on the main thread but outside
    // GPUI: they only pass the ask on.
    let menu_tx = tx.clone();
    MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
        let ask = if e.id.0 == "quit" { Ask::Quit } else { Ask::OpenSettings };
        let _ = menu_tx.try_send(ask);
    }));
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        let now = Instant::now();
        match e {
            TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Down, .. }
            | TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } => {
                let close = TOGGLE.lock().is_ok_and(|mut g| {
                    // Self-heal if a slip closed without running Drop or failed to show:
                    // never let a stale `slip_open = true` trap future left-clicks.
                    if g.slip_open && !slip_hwnd_alive() {
                        g.on_slip_closed();
                    }
                    g.on_tray_left_down(now)
                });
                if close {
                    let _ = tx.try_send(Ask::CloseSlip);
                }
            }
            TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, rect, position, .. } => {
                let should_toggle = TOGGLE.lock().is_ok_and(|mut g| g.on_tray_left_up(now));
                if should_toggle {
                    let target = capture_target_for_slip();
                    let _ = tx.try_send(Ask::ToggleSlip {
                        rect: tray_rect_to_array(rect),
                        cursor: (position.x.round() as i32, position.y.round() as i32),
                        target,
                    });
                }
            }
            TrayIconEvent::Click { button: MouseButton::Right, .. } => {
                let close = TOGGLE.lock().is_ok_and(|mut g| g.on_tray_right_click());
                if close {
                    let _ = tx.try_send(Ask::CloseSlip);
                }
            }
            TrayIconEvent::Leave { .. } => {
                if let Ok(mut g) = TOGGLE.lock() {
                    g.on_tray_leave();
                }
            }
            _ => {}
        }
    }));

    cx.spawn(async move |cx: &mut AsyncApp| {
        while let Ok(ask) = rx.recv().await {
            let _ = cx.update(|cx| match ask {
                Ask::ToggleSlip { rect, cursor, target } => {
                    refresh_icon_theme();
                    let placement = place_for_tray(rect, cursor, cx);
                    crate::toggle_slip_placed(placement, target, cx);
                }
                Ask::CloseSlip => {
                    if !crate::close_slip(cx) {
                        note_slip_closed();
                    }
                }
                Ask::OpenSettings => {
                    crate::close_slip(cx);
                    let page = if crate::update_watch::has_pending_update(cx) {
                        crate::settings::Page::Updates
                    } else {
                        crate::settings::Page::General
                    };
                    crate::open_settings(page, cx);
                }
                Ask::Quit => cx.quit(),
            });
        }
    })
    .detach();

    // The tooltip follows both the model and the background update watcher.
    let refresh_tip = |cx: &App| {
        let text = tooltip(cx);
        TRAY.with(|t| {
            if let Some(t) = t.borrow().as_ref() {
                let _ = t.set_tooltip(Some(text));
            }
        });
    };
    if let Some(brain) = crate::brain::get(cx) {
        cx.observe(&brain, move |_, cx| refresh_tip(cx)).detach();
    }
    let watch = crate::update_watch::state(cx);
    cx.observe(&watch, move |_, cx| refresh_tip(cx)).detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_guard_handles_reclick_races() {
        let t0 = Instant::now();
        let mut g = ToggleGuard::new();

        // 1. Click while closed -> opens.
        assert!(!g.on_tray_left_down(t0));
        assert!(g.on_tray_left_up(t0 + Duration::from_millis(40)));
        g.on_slip_opened();

        // 2. Fast re-click while open (Down before WM_ACTIVATE) -> closes and suppresses Up.
        assert!(g.on_tray_left_down(t0 + Duration::from_millis(500)));
        g.on_slip_deactivated(true, t0 + Duration::from_millis(505));
        assert!(!g.on_tray_left_up(t0 + Duration::from_millis(540)));

        // 3. Slow 1-second hold click while open -> still stays closed on release.
        g.on_slip_opened();
        assert!(g.on_tray_left_down(t0 + Duration::from_millis(1000)));
        g.on_slip_deactivated(true, t0 + Duration::from_millis(1005));
        assert!(!g.on_tray_left_up(t0 + Duration::from_millis(2000)));

        // 4. WM_ACTIVATE arrives BEFORE WM_LBUTTONDOWN on the same click -> stays closed.
        g.on_slip_opened();
        g.on_slip_deactivated(true, t0 + Duration::from_millis(3000));
        assert!(!g.on_tray_left_down(t0 + Duration::from_millis(3010)));
        assert!(!g.on_tray_left_up(t0 + Duration::from_millis(3050)));

        // 5. Press on tray while open, drag off (Leave fires) and release outside -> next click opens!
        g.on_slip_opened();
        assert!(g.on_tray_left_down(t0 + Duration::from_millis(4000)));
        g.on_slip_closed();
        g.on_tray_leave();
        // No Up ever arrives; user clicks again 500ms later.
        assert!(!g.on_tray_left_down(t0 + Duration::from_millis(4500)));
        assert!(g.on_tray_left_up(t0 + Duration::from_millis(4540)));

        // 5b. Windows 11 XAML slow 650ms hold-click: deactivation happens at press, Down+Up arrive at release.
        g.on_slip_opened();
        g.on_slip_deactivated(true, t0 + Duration::from_millis(6000));
        assert!(!g.on_tray_left_down(t0 + Duration::from_millis(6650)));
        assert!(!g.on_tray_left_up(t0 + Duration::from_millis(6652)));
        // Next normal click opens immediately without moving off the icon.
        assert!(!g.on_tray_left_down(t0 + Duration::from_millis(7000)));
        assert!(g.on_tray_left_up(t0 + Duration::from_millis(7040)));

        // 6. Click outside (Notepad), then click tray 60ms later -> opens immediately.
        g.on_slip_opened();
        g.on_slip_deactivated(false, t0 + Duration::from_millis(5000));
        assert!(!g.on_tray_left_down(t0 + Duration::from_millis(5060)));
        assert!(g.on_tray_left_up(t0 + Duration::from_millis(5100)));
    }

    #[test]
    fn placement_anchors_all_edges_and_overflow() {
        let mon = [0, 0, 1600, 1000];
        let work = [0, 0, 1600, 952];

        // Pinned icon near bottom-right: bottom tail, clamped inside right edge, positive tail_offset.
        let p = compute_placement(Some([1480, 960, 1504, 992]), (1492, 976), mon, work, 1.0, 286.0, 430.0);
        assert_eq!(p.tail.edge, TailEdge::Bottom);
        assert_eq!(p.y_anchor_px, 950);
        assert!(p.x_px + 18 + 286 <= 1592, "paper right edge must respect margin: {}", p.x_px);
        assert!(p.tail.offset > 30.0, "tail should shift right toward icon: {}", p.tail.offset);

        // Windows 11 overflow flyout (icon floating above work.bottom): anchors flush to taskbar.
        let ov = compute_placement(Some([1440, 820, 1472, 852]), (1456, 836), mon, work, 1.0, 286.0, 430.0);
        assert_eq!(ov.tail.edge, TailEdge::Bottom);
        assert_eq!(ov.y_anchor_px, 950);

        // Top taskbar: top tail hanging below work.top.
        let top = compute_placement(Some([1480, 8, 1504, 40]), (1492, 24), mon, [0, 48, 1600, 1000], 1.0, 286.0, 430.0);
        assert_eq!(top.tail.edge, TailEdge::Top);
        assert_eq!(top.y_anchor_px, 50);

        // Right taskbar: no tail, placed left of taskbar.
        let right = compute_placement(Some([1556, 900, 1588, 932]), (1572, 916), mon, [0, 0, 1538, 1000], 1.0, 286.0, 430.0);
        assert_eq!(right.tail.edge, TailEdge::None);
        assert!(right.x_px + 18 + 286 <= 1530);

        // 150% DPI scaling: coordinates scale cleanly.
        let hi = compute_placement(Some([2220, 1440, 2256, 1488]), (2238, 1464), [0, 0, 2400, 1500], [0, 0, 2400, 1428], 1.5, 286.0, 430.0);
        assert_eq!(hi.tail.edge, TailEdge::Bottom);
        assert_eq!(hi.y_anchor_px, 1425);
        assert!(hi.tail.offset > 0.0);
    }
}
