//! The menu bar slip, live: hanging from the flower in the menu bar (`--menubar`), or on its own
//! where it's put (`--live-slip [x y]`, for tests and the benchmark). The garden lives while the
//! slip is up (held still with Reduce Motion on); rows light under the pointer and do what the
//! Swift slip does, with made-up answers. Keys (↑ ↓, Return, Escape, ⌘Q, ⌘,) need
//! `IRIS_TAKE_KEYS`, as the test slip never takes the keyboard from the app in front.

use std::time::{Duration, Instant};

use gpui::*;

use crate::page::{Outcome, Page};
use crate::slip::{self, Engine, Slip};

/// Exact physical-pixel anchor on Windows so the slip aligns with `Shell_NotifyIconGetRect`
/// and resizes cleanly from the bottom (above a bottom taskbar) or top without DPI drift or
/// `SetWindowPlacement` work-area shifting.
#[cfg(windows)]
#[derive(Clone, Copy, Debug)]
pub struct PhysicalAnchor {
    pub x_px: i32,
    /// Bottom edge for `TailEdge::Bottom`, top edge for `TailEdge::Top`, preferred top for `None`.
    pub y_px: i32,
    pub mon_left_px: i32,
    pub mon_top_px: i32,
    pub mon_right_px: i32,
    pub mon_bottom_px: i32,
    pub scale: f32,
}

/// Where and how the live slip window opens.
#[derive(Clone, Copy, Debug)]
pub struct Placement {
    pub origin: Point<Pixels>,
    pub size: Size<Pixels>,
    pub tail: slip::Tail,
    pub display_id: Option<DisplayId>,
    #[cfg(windows)]
    pub physical_anchor: Option<PhysicalAnchor>,
}

impl Placement {
    pub fn top_at(origin: Point<Pixels>) -> Self {
        Self {
            origin,
            size: size(px(slip::WIDTH + 36.0), px(480.0)),
            tail: slip::Tail::default(),
            display_id: None,
            #[cfg(windows)]
            physical_anchor: None,
        }
    }
}

pub struct SlipView {
    pub start: Instant,
    /// When it opened, for its grow out of the flower.
    pub opened: Instant,
    pub engine: Engine,
    pub highlighted: Option<&'static str>,
    pub page: bool,
    pub busy: Vec<&'static str>,
    pub focus: FocusHandle,
    pub reduce_motion: bool,
    /// What Settings… does (opens the Settings window, when there is one).
    pub on_settings: Option<std::rc::Rc<dyn Fn(&mut Window, &mut App)>>,
    /// Which edge the paper's tail sits on and its offset from centre.
    pub tail: slip::Tail,
    /// Windows: physical screen anchor for bottom-up / exact placement & resizing.
    #[cfg(windows)]
    pub physical_anchor: Option<PhysicalAnchor>,
    /// Windows: last real non-shell foreground window before the tray click, restored for
    /// "Check text" and "Quick Fix".
    #[cfg(windows)]
    pub return_target: Option<isize>,
    /// Windows: whether this slip has been observed active, so losing activation dismisses it.
    #[cfg(windows)]
    pub seen_active: bool,
    /// Windows: last applied physical `(w, h)` so spring frames don't churn `SetWindowPos`.
    #[cfg(windows)]
    pub last_applied_px: std::rc::Rc<std::cell::Cell<(i32, i32)>>,
    /// Why the model couldn't be got, in the engine's words, when it couldn't.
    pub problem: Option<String>,
    /// Setup's progress: complete (the full rows), else which step (the header's line).
    pub setup_complete: bool,
    pub setup_line: Option<String>,
    pub setup_garden: Option<crate::garden::Stage>,
    /// Where Check for Updates stands (the Updates page follows it).
    pub update: crate::updater::Phase,
    /// Background policy watcher verdict & posture (never triggers butterfly animations on its own).
    pub watch_verdict: crate::update_policy::Verdict,
    pub update_posture: crate::update_policy::Posture,
    /// Hardened single-flight installer progress (real bytes + Cancel).
    pub install_phase: crate::update_install::InstallPhase,
    /// The page's buttons' hover and press, as they move.
    pub anim: std::rc::Rc<std::cell::RefCell<crate::interact::Anim>>,
    _watch: Option<Subscription>,
    _watch_update: Subscription,
    _watch_policy: Subscription,
    _watch_install: Subscription,
    #[cfg(windows)]
    _watch_active: Option<Subscription>,
}

#[cfg(windows)]
impl Drop for SlipView {
    fn drop(&mut self) {
        crate::tray::note_slip_closed();
    }
}

impl SlipView {
    pub fn new(cx: &mut Context<Self>) -> SlipView {
        let mut v = SlipView {
            start: Instant::now(),
            opened: Instant::now(),
            engine: Engine::Idle,
            highlighted: None,
            page: false,
            busy: vec![],
            focus: cx.focus_handle(),
            reduce_motion: reduce_motion(),
            on_settings: None,
            tail: slip::Tail::default(),
            #[cfg(windows)]
            physical_anchor: None,
            #[cfg(windows)]
            return_target: None,
            #[cfg(windows)]
            seen_active: false,
            #[cfg(windows)]
            last_applied_px: std::rc::Rc::new(std::cell::Cell::new((0, 0))),
            problem: None,
            setup_complete: true,
            setup_line: None,
            setup_garden: None,
            update: crate::updater::phase(cx),
            watch_verdict: crate::update_watch::verdict(cx),
            update_posture: crate::update_watch::posture(cx),
            install_phase: crate::update_install::phase(cx),
            anim: Default::default(),
            _watch_update: {
                let st = crate::updater::state(cx);
                cx.observe(&st, |v, st, cx| {
                    v.update = st.read(cx).phase.clone();
                    // Up to date: long enough to read the letter, then the page turns back
                    // (`UpdateCheckScene.ending + 2`).
                    if let crate::updater::Phase::Answered(crate::updater::Status::UpToDate, at) = v.update {
                        cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(Duration::from_secs_f64(3.7 * crate::parts::slow() as f64)).await;
                            let _ = this.update(cx, |v, cx| {
                                if matches!(v.update, crate::updater::Phase::Answered(_, a) if a == at) {
                                    v.page = false;
                                    cx.notify();
                                }
                            });
                        })
                        .detach();
                    }
                    cx.notify();
                })
            },
            _watch_policy: {
                let st = crate::update_watch::state(cx);
                cx.observe(&st, |v, st, cx| {
                    let s = st.read(cx);
                    v.watch_verdict = s.verdict.clone();
                    v.update_posture = s.posture.clone();
                    cx.notify();
                })
            },
            _watch_install: {
                let st = crate::update_install::state(cx);
                cx.observe(&st, |v, st, cx| {
                    v.install_phase = st.read(cx).phase.clone();
                    cx.notify();
                })
            },
            // The model's state changes: draw the slip again.
            _watch: crate::brain::get(cx).map(|b| cx.observe(&b, |v, _, cx| { v.sync(cx); cx.notify() })),
            #[cfg(windows)]
            _watch_active: None,
        };
        v.sync(cx);
        // Pace the slip's garden gently instead of spinning at 60–120 Hz; while downloading,
        // loading or updating, keep it alive at 15 fps even in light mode so progress reads clearly.
        if !v.reduce_motion && !crate::driven::on() {
            cx.spawn(async move |this, cx| {
                loop {
                    let light = crate::app::settings().light_mode_active();
                    cx.background_executor().timer(crate::garden::frame_interval(light)).await;
                    let ok = this.update(cx, |v, cx| {
                        let active = matches!(v.engine, Engine::Downloading(_) | Engine::Loading)
                            || matches!(v.update, crate::updater::Phase::Updating(_))
                            || v.install_phase.is_user_visible_progress();
                        if !light || active {
                            cx.notify();
                        }
                    });
                    if ok.is_err() {
                        return;
                    }
                }
            })
            .detach();
        }
        v
    }

    /// The model's state from the brain, when it's running (the made-up one otherwise).
    fn sync(&mut self, cx: &App) {
        let Some(brain) = crate::brain::get(cx) else { return };
        self.setup_complete = crate::live_setup::progress(cx).is_complete();
        self.setup_line = crate::live_setup::slip_line(cx);
        let p = crate::live_setup::progress(cx);
        self.setup_garden = (!p.is_complete()).then(|| crate::setup::garden_stage(p.garden()));
        let b = brain.read(cx);
        self.problem = None;
        self.engine = match &b.engine {
            crate::brain::Engine::Idle => Engine::Idle,
            crate::brain::Engine::Downloading(f) => Engine::Downloading(*f),
            crate::brain::Engine::Loading => Engine::Loading,
            crate::brain::Engine::Ready(_) => Engine::Ready,
            crate::brain::Engine::Failed(f) => {
                self.problem = Some(f.sentence.clone());
                Engine::Idle
            }
        };
        self.busy = if matches!(self.engine, Engine::Loading | Engine::Downloading(_)) { vec!["model"] } else { vec![] };
    }

    fn known_watch_status(&self) -> Option<crate::updater::Status> {
        let st = crate::updater::Status::from_verdict(&self.watch_verdict)?;
        if matches!(st, crate::updater::Status::UpToDate) {
            return None;
        }
        Some(st)
    }

    fn effective_status(&self) -> Option<crate::updater::Status> {
        match &self.update {
            crate::updater::Phase::Answered(status, _) => Some(status.clone()),
            crate::updater::Phase::Idle => self.known_watch_status(),
            _ => None,
        }
    }

    fn shown(&self) -> Slip {
        let ready = self.engine == Engine::Ready;
        let page = self.page.then(|| update_page(&self.update, &self.watch_verdict, &self.install_phase));
        let updating = if self.install_phase.is_user_visible_progress() {
            self.install_phase.progress_fraction()
        } else if let crate::updater::Phase::Updating(since) = self.update {
            Some(crate::updater::progress(since.elapsed().as_secs_f64()))
        } else {
            None
        };
        Slip {
            engine: self.engine,
            groups: slip::rows_with_update(
                crate::app::shortcut_taken(),
                self.setup_complete,
                ready,
                self.update_posture.slip_command.as_deref(),
            ),
            highlighted: self.highlighted,
            busy: self.busy.clone(),
            setup_line: self.setup_line.clone(),
            setup_garden: self.setup_garden,
            update_line: self.update_posture.slip_header_line.clone(),
            problem_line: self.problem.clone(),
            updating,
            page,
        }
    }

    /// A row (or Back) pressed: what the Swift slip does, with made-up answers.
    fn press(&mut self, id: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        match id {
            "quit" => cx.quit(),
            "back" => self.page = false,
            // Check for Updates turns the page; when an update is already known from the signed
            // feed (or already downloading), show it right away instead of making you wait again.
            "update" => {
                self.page = true;
                if !self.install_phase.is_user_visible_progress() && self.known_watch_status().is_none() {
                    crate::updater::start(cx);
                }
            }
            // The answer's own button: Update & reopen, Download, Try again, Cancel.
            "page-action" => {
                if self.install_phase.is_user_visible_progress() {
                    crate::update_install::cancel(cx);
                } else if let Some(status) = self.effective_status() {
                    match status {
                        // A downloaded copy installs the release itself when it can; else its page.
                        crate::updater::Status::NewRelease(tag, _, Some(zip))
                        | crate::updater::Status::RequiredRelease(tag, _, Some(zip), _) => {
                            window.remove_window();
                            crate::updater::install_release(tag, zip, cx);
                        }
                        crate::updater::Status::NewRelease(_, page, None)
                        | crate::updater::Status::RequiredRelease(_, page, None, _) => crate::controls::open_url(&page),
                        crate::updater::Status::Failed(_)
                        | crate::updater::Status::InstallFailed(_)
                        | crate::updater::Status::Recalled(_) => crate::updater::start(cx),
                        crate::updater::Status::Behind(..) => {
                            window.remove_window();
                            crate::updater::install(cx);
                        }
                        _ => {}
                    }
                }
            }
            // With the brain: Load model now loads Gemma; Free model memory lets it go. The slip
            // stays open and follows the model's state.
            "model" if crate::brain::get(cx).is_some() => {
                if self.engine == Engine::Ready { crate::brain::unload() } else { crate::brain::load(false) }
            }
            // Load model now keeps the slip open: the row dims, the header wakes up, then it's ready.
            "model" if self.engine == Engine::Ready => self.engine = Engine::Idle,
            "model" => {
                self.engine = Engine::Loading;
                self.busy = vec!["model"];
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_millis(1400)).await;
                    let _ = this.update(cx, |v, cx| {
                        v.engine = Engine::Ready;
                        v.busy.clear();
                        cx.notify();
                    });
                })
                .detach();
            }
            // Check text and Quick Fix do what their shortcuts do, once the slip has gone and the
            // keyboard is back in the app you were writing in.
            "check" | "quick" if crate::brain::get(cx).is_some() => {
                // Windows: clicking the taskbar gave focus to Explorer, so hand foreground back
                // to the editor we saw before the tray click while Iris still owns foreground.
                #[cfg(windows)]
                if let Some(target) = self.return_target {
                    crate::tray::restore_target(target);
                }
                window.remove_window();
                let quick = id == "quick";
                let delay = if cfg!(windows) { 150 } else { 120 };
                cx.spawn(async move |_, cx| {
                    cx.background_executor().timer(Duration::from_millis(delay)).await;
                    let _ = cx.update(|cx| if quick { crate::flow::quick_fix(None, cx) } else { crate::flow::open_panel(None, cx) });
                })
                .detach();
            }
            "shortcut" => {
                crate::open_settings(crate::settings::Page::Shortcuts, cx);
                window.remove_window();
            }
            "setup" if crate::brain::get(cx).is_some() => {
                crate::live_setup::show(cx);
                window.remove_window();
            }
            "settings" => {
                if let Some(open) = self.on_settings.clone() {
                    open(window, cx);
                }
                window.remove_window();
            }
            _ => window.remove_window(),
        }
        cx.notify();
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        let cmd = if crate::keys::is_mac() { k.modifiers.platform } else { k.modifiers.control };
        let ids: Vec<&'static str> = slip::rows(crate::app::shortcut_taken(), self.setup_complete, self.engine == Engine::Ready)
            .into_iter().flatten().map(|c| c.id).filter(|id| !self.busy.contains(id)).collect();
        match k.key.as_str() {
            "escape" if self.page => self.page = false,
            "escape" => window.remove_window(),
            "down" | "up" if !self.page => {
                let at = self.highlighted.and_then(|h| ids.iter().position(|i| *i == h));
                let n = ids.len();
                let next = match (at, k.key == "down") {
                    (None, true) => 0,
                    (None, false) => n - 1,
                    (Some(i), true) => (i + 1).min(n - 1),
                    (Some(i), false) => i.saturating_sub(1),
                };
                self.highlighted = Some(ids[next]);
            }
            "enter" | "space" if !self.page => {
                if let Some(id) = self.highlighted {
                    self.press(id, window, cx);
                }
            }
            "q" if cmd => cx.quit(),
            "," if cmd => self.press("settings", window, cx),
            // Windows: PopUp windows have no WS_SYSMENU so DefWindowProc ignores Alt+F4; handle it directly.
            "f4" if k.modifiers.alt => window.remove_window(),
            _ => return,
        }
        cx.notify();
    }
}

impl Render for SlipView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let began = Instant::now();
        crate::riso::let_go_of_last_frame(window);
        let scale = window.scale_factor();
        // The garden lives while the slip is up (paced by our timer in `new`). Under Reduce Motion
        // it holds still; in light mode it holds still at rest, but keeps raining/growing during
        // downloads, loading and updates so progress stays visible on slower PCs.
        let active = matches!(self.engine, Engine::Downloading(_) | Engine::Loading)
            || matches!(self.update, crate::updater::Phase::Updating(_))
            || self.install_phase.is_user_visible_progress();
        let quiet = self.reduce_motion || crate::driven::on() || (crate::app::settings().light_mode_active() && !active);
        let t = if quiet { 1000.0 } else { 1000.001 + self.start.elapsed().as_secs_f64() };
        let entity = cx.entity();
        let hover = {
            let e = entity.clone();
            move |id: &'static str| -> Box<dyn Fn(&bool, &mut Window, &mut App)> {
                let e = e.clone();
                Box::new(move |inside, _, cx| if *inside { e.update(cx, |v, cx| { v.highlighted = Some(id); cx.notify() }) })
            }
        };
        let press = {
            let e = entity.clone();
            move |id: &'static str| -> Box<dyn Fn(&ClickEvent, &mut Window, &mut App)> {
                let e = e.clone();
                Box::new(move |_, window, cx| e.update(cx, |v, cx| v.press(id, window, cx)))
            }
        };
        let acts = slip::Acts { hover: &hover, press: &press };
        // Opens from the tail: a small grow out of the flower (0.94 → 1 on SwiftUI's
        // `.spring(duration: 0.28, bounce: 0.18)`), fading in over `DS.Motion.fast.enter`.
        let since = self.opened.elapsed().as_secs_f32() / crate::parts::slow();
        let (k, alpha) = if self.reduce_motion { (1.0, crate::parts::ds_curve(since / 0.15)) } else {
            (0.94 + 0.06 * crate::parts::swift_spring(since, 0.28, 0.18), crate::parts::ds_curve(since / 0.15))
        };
        if since < 0.6 || self.opened.elapsed().as_secs_f32() < 0.6 * crate::parts::slow() {
            window.request_animation_frame();
        }
        let shown = self.shown();
        let slip_w = slip::width_for(&shown);
        let tail = self.tail;
        // The Updates page's letter plays from the check's clocks.
        crate::page::set_phase(&self.update);
        let anim = self.anim.clone();
        let reduce = self.reduce_motion;
        let body = crate::interact::build(&anim, reduce, window, cx, || {
            crate::parts::with_zoom(k, || slip::slip_live_with(&shown, t, Some(&acts), tail, scale))
        });
        // Grow out from the tail's horizontal position (0.5 when centred, shifted when clamped).
        let tail_frac = if tail.edge == slip::TailEdge::None {
            0.5
        } else {
            (0.5 + tail.offset / slip_w).clamp(22.0 / slip_w, (slip_w - 22.0) / slip_w)
        };
        let body = div().relative().left(px(slip_w * (1.0 - k) * tail_frac)).opacity(alpha).child(body);
        let trace = std::env::var("IRIS_TRACE").is_ok();
        let (pad_t, pad_b) = match tail.edge {
            slip::TailEdge::Top => (0.0f32, 26.0f32),
            slip::TailEdge::Bottom => (16.0, 0.0),
            slip::TailEdge::None => (14.0, 26.0),
        };
        #[cfg(windows)]
        let physical_anchor = self.physical_anchor;
        #[cfg(windows)]
        let last_applied_px = self.last_applied_px.clone();
        // The window fits the slip: measure it and resize.
        let fit = canvas(|_, _, _| (), move |b, _, window, cx| {
            if trace {
                eprintln!("frame cpu_ms={:.3}", began.elapsed().as_secs_f64() * 1000.0);
            }
            #[cfg(windows)]
            if let Some(anchor) = physical_anchor {
                let pad_v = pad_t + pad_b;
                // Keep one steady window height across the short opening spring so DirectX
                // doesn't reallocate the swapchain every frame, then snap to exact height.
                let want_w = slip_w + 36.0;
                let want_h = if (k - 1.0).abs() > 0.002 {
                    ((f32::from(b.size.height) - pad_v) / k + pad_v).ceil() + 4.0
                } else {
                    f32::from(b.size.height).ceil()
                };
                let sf = window.scale_factor();
                let key = ((want_w * sf).round() as i32, (want_h * sf).round() as i32);
                if last_applied_px.get() != key {
                    last_applied_px.set(key);
                    // Run SetWindowPos on a clean main-loop turn (outside Window::draw) so GPUI's
                    // synchronous WM_SIZE handler can update viewport_size and resize DirectX cleanly.
                    if let Some(hwnd) = crate::win32_handle(window) {
                        let raw = hwnd.0 as isize;
                        cx.spawn(async move |_| {
                            apply_physical_anchor_hwnd(raw, sf, anchor, tail.edge, want_w, want_h);
                        })
                        .detach();
                    }
                }
                return;
            }
            #[cfg(not(windows))]
            let _ = cx;
            let want = size(b.size.width, b.size.height);
            if (window.bounds().size.height - want.height).abs() > px(0.5)
                || (window.bounds().size.width - want.width).abs() > px(0.5)
            {
                window.resize(want);
            }
        }).absolute().top_0().left_0().size_full();
        // The window's root fills the window; when bottom-tailed (above a Windows taskbar),
        // align to the bottom so the slip sits glued to the taskbar from frame 1 without jumping.
        let mut root = div().size_full().track_focus(&self.focus)
            // The slip's keys are its own: handled once (see the panel's).
            .on_key_down(cx.listener(|v, e: &KeyDownEvent, window, cx| {
                v.key(e, window, cx);
                cx.stop_propagation();
            }));
        if tail.edge == slip::TailEdge::Bottom {
            root = root.flex().flex_col().justify_end();
        }
        // Room round the paper for its shadow (none on the tail's edge so the window never
        // steals clicks from the menu bar or taskbar). `.flex_none()` keeps flexbox from ever
        // compressing the slip when the window resizes.
        root.child(div().relative().flex_none().pl(px(18.0)).pr(px(18.0)).pt(px(pad_t)).pb(px(pad_b)).child(body).child(fit))
    }
}

#[cfg(windows)]
fn is_win32_foreground(window: &Window) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    crate::win32_handle(window).is_some_and(|hwnd| unsafe { GetForegroundWindow() } == hwnd)
}

#[cfg(windows)]
fn apply_physical_anchor_hwnd(raw: isize, scale: f32, anchor: PhysicalAnchor, tail_edge: slip::TailEdge, want_w: f32, want_h: f32) {
    use windows::Win32::Foundation::{HWND, POINT, RECT};
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClientRect, GetWindowRect, HWND_TOPMOST, IsWindow, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SetWindowPos,
    };
    let hwnd = HWND(raw as _);
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return;
    }
    let client_w = (want_w * scale).round().max(1.0) as i32;
    let client_h = (want_h * scale).round().max(1.0) as i32;
    let side_pad_px = (18.0 * scale).round() as i32;

    // GPUI's Windows PopUp still carries an invisible non-client border (typically 8 px on left,
    // right, and bottom). Measure the live delta between outer window rect and client rect so
    // `SetWindowPos` places the *client* area at the exact anchor and never clips the tail or
    // shrinks the window on re-render.
    let (left_nc, top_nc, right_nc, bottom_nc) = unsafe {
        let (mut wr, mut cr) = (RECT::default(), RECT::default());
        let mut co = POINT::default();
        if GetWindowRect(hwnd, &mut wr).is_ok()
            && GetClientRect(hwnd, &mut cr).is_ok()
            && ClientToScreen(hwnd, &mut co).as_bool()
        {
            (
                (co.x - wr.left).max(0),
                (co.y - wr.top).max(0),
                (wr.right - (co.x + cr.right)).max(0),
                (wr.bottom - (co.y + cr.bottom)).max(0),
            )
        } else {
            (0, 0, 0, 0)
        }
    };

    let client_top = match tail_edge {
        slip::TailEdge::Bottom => (anchor.y_px - client_h).max(anchor.mon_top_px),
        slip::TailEdge::Top => anchor.y_px.min((anchor.mon_bottom_px - client_h).max(anchor.mon_top_px)),
        slip::TailEdge::None => anchor.y_px.clamp(anchor.mon_top_px, (anchor.mon_bottom_px - client_h).max(anchor.mon_top_px)),
    };
    let min_x = anchor.mon_left_px - side_pad_px;
    let max_x = (anchor.mon_right_px - client_w + side_pad_px).max(min_x);
    let client_x = anchor.x_px.clamp(min_x, max_x);

    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            client_x - left_nc,
            client_top - top_nc,
            client_w + left_nc + right_nc,
            client_h + top_nc + bottom_nc,
            SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        );
    }
}

/// Whether Reduce Motion is on (`IRIS_REDUCE_MOTION=1` says so for tests).
pub fn reduce_motion() -> bool {
    if let Ok(v) = std::env::var("IRIS_REDUCE_MOTION") {
        return v == "1";
    }
    #[cfg(target_os = "macos")]
    unsafe {
        use objc2::runtime::{AnyClass, AnyObject, Bool};
        use objc2::msg_send;
        let Some(class) = AnyClass::get(c"NSWorkspace") else { return false };
        let ws: *mut AnyObject = msg_send![class, sharedWorkspace];
        let on: Bool = msg_send![ws, accessibilityDisplayShouldReduceMotion];
        on.as_bool()
    }
    // Windows: Settings › Accessibility › Visual effects › Animation effects.
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};
        let mut on = windows::core::BOOL(1);
        let asked = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        asked.is_ok() && !on.as_bool()
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    false
}

/// The slip's window options for `placement`.
pub fn options_for(placement: Placement) -> WindowOptions {
    // On Windows tray opens (`physical_anchor.is_some()`), keep the HWND hidden until
    // `no_system_shadow` disables Windows 11's DWM 1 px border and `apply_physical_anchor_hwnd`
    // moves it onto the anchor, avoiding a one-frame hollow border outline on open.
    #[cfg(windows)]
    let show = placement.physical_anchor.is_none();
    #[cfg(not(windows))]
    let show = true;
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds { origin: placement.origin, size: placement.size })),
        display_id: placement.display_id,
        titlebar: None,
        focus: crate::takes_keys(),
        show,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        inactive_frame_interval: None,
        ..Default::default()
    }
}

/// The slip's window options at `origin` (screen points, top-anchored).
#[allow(dead_code)]
pub fn options(origin: Point<Pixels>) -> WindowOptions {
    options_for(Placement::top_at(origin))
}

/// Opens the slip at `origin` (top-anchored, as under the Mac menu bar).
pub fn open(origin: Point<Pixels>, on_settings: Option<std::rc::Rc<dyn Fn(&mut Window, &mut App)>>, cx: &mut App) -> Option<WindowHandle<SlipView>> {
    open_placed(Placement::top_at(origin), on_settings, None, cx)
}

/// Opens the slip at `placement`. Clicking outside closes it: on macOS via global mouse monitor
/// (keeping the front app active), on Windows via window deactivation (`WM_ACTIVATE`, avoiding
/// low-level hooks). Never under test on macOS, where clicks belong to the user.
pub fn open_placed(
    placement: Placement,
    on_settings: Option<std::rc::Rc<dyn Fn(&mut Window, &mut App)>>,
    return_target: Option<isize>,
    cx: &mut App,
) -> Option<WindowHandle<SlipView>> {
    #[cfg(not(windows))]
    let _ = return_target;
    crate::slip::set_solid_paper(true);
    #[cfg(windows)]
    crate::tray::note_slip_opened();
    #[cfg(windows)]
    let opened_raw = std::rc::Rc::new(std::cell::Cell::new(None::<isize>));
    #[cfg(windows)]
    let opened_raw_cb = opened_raw.clone();
    let handle = cx.open_window(options_for(placement), move |window, cx| {
        crate::no_system_shadow(window);
        #[cfg(windows)]
        let fg_now = is_win32_foreground(window);
        #[cfg(windows)]
        if let Some(hwnd) = crate::win32_handle(window) {
            opened_raw_cb.set(Some(hwnd.0 as isize));
            crate::tray::note_slip_hwnd(hwnd.0 as isize, fg_now);
        }
        let view = cx.new(|cx| {
            let mut v = SlipView::new(cx);
            v.on_settings = on_settings;
            v.tail = placement.tail;
            #[cfg(windows)]
            {
                v.physical_anchor = placement.physical_anchor;
                v.return_target = return_target;
                v.seen_active = window.is_window_active() || fg_now;
                if !crate::textbridge::under_test() {
                    v._watch_active = Some(cx.observe_window_activation(window, |v, window, _| {
                        if window.is_window_active() {
                            v.seen_active = true;
                        } else if v.seen_active || v.opened.elapsed() > Duration::from_millis(300) {
                            crate::tray::note_slip_deactivated();
                            window.remove_window();
                        }
                    }));
                }
            }
            v
        });
        let focus = view.read(cx).focus.clone();
        window.focus(&focus, cx);
        #[cfg(windows)]
        if crate::takes_keys() {
            window.on_next_frame(|window, _| {
                crate::take_keyboard(window);
                if let Some(hwnd) = crate::win32_handle(window) && is_win32_foreground(window) {
                    crate::tray::note_slip_foreground(hwnd.0 as isize);
                }
            });
        }
        view
    })
    .map_err(|e| {
        eprintln!("slip: open_window failed: {e:?}");
        e
    })
    .ok();
    #[cfg(windows)]
    if handle.is_none() {
        crate::tray::note_slip_closed();
    }
    let handle = handle?;
    // Now that `no_system_shadow` has run on the hidden HWND and `Window` is no longer borrowed,
    // place it on the physical anchor and show it (triggering synchronous WM_SHOWWINDOW paint)
    // so there is never a 1-frame hollow DWM border outline before the paper appears.
    #[cfg(windows)]
    if let (Some(anchor), Some(raw)) = (placement.physical_anchor, opened_raw.get()) {
        apply_physical_anchor_hwnd(
            raw,
            anchor.scale,
            anchor,
            placement.tail.edge,
            f32::from(placement.size.width),
            f32::from(placement.size.height),
        );
        unsafe {
            use windows::Win32::Foundation::HWND;
            use windows::Win32::UI::WindowsAndMessaging::{SW_SHOW, SW_SHOWNOACTIVATE, ShowWindow};
            let cmd = if crate::takes_keys() { SW_SHOW } else { SW_SHOWNOACTIVATE };
            let _ = ShowWindow(HWND(raw as _), cmd);
        }
        let _ = handle.update(cx, |v, window, _| {
            v.opened = Instant::now();
            if crate::takes_keys() {
                crate::take_keyboard(window);
                if is_win32_foreground(window) {
                    v.seen_active = true;
                    crate::tray::note_slip_foreground(raw);
                }
            }
        });
    }
    #[cfg(target_os = "macos")]
    if !crate::textbridge::under_test() {
        let clicked = std::rc::Rc::new(std::cell::Cell::new(false));
        let c = clicked.clone();
        let id = crate::monitor::watch(crate::monitor::Watch::Clicks, move || c.set(true));
        cx.spawn(async move |cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(40)).await;
                let gone = cx.update(|cx| {
                    if clicked.get() {
                        let _ = handle.update(cx, |_, window, _| window.remove_window());
                        return true;
                    }
                    handle.update(cx, |_, _, _| ()).is_err()
                });
                if gone {
                    crate::monitor::stop(id);
                    return;
                }
            }
        })
        .detach();
    }
    Some(handle)
}

/// The Updates page for where the check stands (`UpdateCheck.Words`, the slip's page).
fn update_page(
    phase: &crate::updater::Phase,
    watch_verdict: &crate::update_policy::Verdict,
    install_phase: &crate::update_install::InstallPhase,
) -> Page {
    use crate::updater::{Phase, Status};
    if install_phase.is_user_visible_progress() {
        return Page {
            title: "Updating".into(),
            lead: install_phase.progress_caption().unwrap_or_else(|| "Downloading Iris…".into()),
            outcome: Outcome::Looking,
            changes: vec![],
            button: matches!(
                install_phase,
                crate::update_install::InstallPhase::Downloading { .. } | crate::update_install::InstallPhase::Verifying { .. }
            )
            .then_some("Cancel"),
            warning: false,
        };
    }
    let page_for_status = |status: &Status| {
        let (title, lead, warning) = crate::updater::words(status);
        let outcome = match status {
            Status::UpToDate => Outcome::UpToDate,
            Status::Behind(n, _) => Outcome::Changes(*n),
            Status::NewRelease(..) | Status::RequiredRelease(..) => Outcome::Changes(1),
            _ => Outcome::Failed,
        };
        let changes = if let Status::Behind(_, s) = status { s.clone() } else { vec![] };
        let button = match status {
            Status::NewRelease(_, _, Some(_)) | Status::RequiredRelease(_, _, Some(_), _) => Some("Update & reopen"),
            Status::NewRelease(_, _, None) | Status::RequiredRelease(_, _, None, _) => Some("Download"),
            Status::Failed(_) | Status::InstallFailed(_) => Some("Try again"),
            Status::Recalled(_) => Some("Check again"),
            _ => None,
        };
        Page { title, lead, outcome, changes, button, warning }
    };
    match phase {
        Phase::Idle => {
            if let Some(status) = Status::from_verdict(watch_verdict)
                && !matches!(status, Status::UpToDate)
            {
                return page_for_status(&status);
            }
            Page { title: "Updates".into(), lead: "Looking for a new Iris…".into(), outcome: Outcome::Looking, changes: vec![], button: None, warning: false }
        }
        Phase::Looking(_) | Phase::Updating(_) => Page {
            title: "Updates".into(),
            lead: "Looking for a new Iris…".into(),
            outcome: Outcome::Looking,
            changes: vec![],
            button: None,
            warning: false,
        },
        Phase::Answered(status, _) => page_for_status(status),
    }
}
