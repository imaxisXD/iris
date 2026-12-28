//! Windows: reads the text you're writing in another app through UI Automation, and writes
//! the answer back by pasting (`textbridge.rs` is the Mac's and says the why of each step).
//!
//! Read: the focused element's selection, else its whole text (TextPattern, else ValuePattern).
//! A password box is never read. An app that exposes neither: the selection copied with Ctrl+C,
//! once the shortcut's keys are let go (Ctrl+C sent while Win is still down is Win+Ctrl+C, which
//! turns on the colour filter), and never in a console, where Ctrl+C stops the program.
//!
//! Write: the clipboard kept, the answer put on it out of Windows' clipboard history, the app's
//! window brought back, Ctrl+A (for a whole box) and Ctrl+V, and the clipboard put back. GPUI's
//! own window activation is never used here: it taps Alt, which would reach the app.
//!
//! App identity: the program's file name ("notepad.exe") stands where the Mac has a bundle ID,
//! and its description ("Notepad") is its name.

use super::*;
use crate::terminals::{Copied, Terminal};
use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex, OnceLock};
use windows::core::{BSTR, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, GlobalFree, HANDLE, HGLOBAL, HWND, LPARAM, RECT, STILL_ACTIVE, WPARAM};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::System::DataExchange::{
    CloseClipboard, CountClipboardFormats, EmptyClipboard, EnumClipboardFormats, GetClipboardData, GetClipboardSequenceNumber, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE, GMEM_ZEROINIT};
use windows::Win32::System::Threading::{
    GetExitCodeProcess, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation, IUIAutomationCacheRequest, IUIAutomationElement, IUIAutomationTextPattern,
    IUIAutomationTextPattern2, IUIAutomationTextRange, IUIAutomationValuePattern, TextUnit_Line, TreeScope_Descendants,
    UIA_BoundingRectanglePropertyId, UIA_ClassNamePropertyId, UIA_ControlTypePropertyId, UIA_HasKeyboardFocusPropertyId, UIA_IsPasswordPropertyId,
    UIA_NamePropertyId,
    UIA_ProcessIdPropertyId, UIA_TextPattern2Id, UIA_TextPatternId, UIA_ValueIsReadOnlyPropertyId, UIA_ValuePatternId,
    UIA_ValueValuePropertyId,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_CONTROL, VK_ESCAPE, VK_INSERT, VK_LWIN,
    VK_MENU, VK_RETURN, VK_SPACE, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetAncestor, GetClassNameW, GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId, IsIconic, SendMessageTimeoutW,
    SetForegroundWindow, ShowWindow, GA_ROOT, GUITHREADINFO, SMTO_ABORTIFHUNG, SW_RESTORE, WM_COPY,
};

/// A UI Automation element (free-threaded: COM's multithreaded apartment).
#[derive(Clone)]
pub struct Element(IUIAutomationElement);
unsafe impl Send for Element {}
unsafe impl Sync for Element {}

impl Element {
    fn raw(&self) -> &IUIAutomationElement {
        &self.0
    }
}

/// What was read.
#[derive(Clone)]
pub struct Captured {
    pub pid: i32,
    pub app_name: Option<String>,
    /// The program's file name ("notepad.exe"): Windows' stand-in for a bundle ID.
    pub bundle_id: Option<String>,
    pub element: Option<Element>,
    /// The app's top-level window, to bring back for the paste.
    pub window: isize,
    pub text: String,
    pub scope: Scope,
    pub field_frame: Option<[f64; 4]>,
    pub can_replace: bool,
    pub own: bool,
}

impl Captured {
    pub fn element_known(&self) -> bool {
        self.element.is_some()
    }
}

/// Windows asks for no permission to read other apps' text.
pub fn is_trusted() -> bool {
    true
}

pub fn request_trust() {}

/// The window in front when the shortcut was pressed, by its program.
static FRONT: Mutex<isize> = Mutex::new(0);

/// The process that owns the window in front (remembered, for the paste).
pub fn focused_app() -> Option<i32> {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.0.is_null() {
        return None;
    }
    *FRONT.lock().unwrap() = hwnd.0 as isize;
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    (pid != 0 && pid != std::process::id()).then_some(pid as i32)
}

/// Fast main-thread focused app resolution (same <0.05 ms Win32 call as `focused_app`).
pub fn focused_app_fast() -> Option<i32> {
    focused_app()
}

/// Bounded cache of `exe_path -> (FileDescription, lowercase_exe_name)` so `GetFileVersionInfoW`
/// never opens/parses the same `.exe` PE header on disk repeatedly (avoiding 3× disk + Defender
/// stalls per hotkey press).
static APP_INFO_CACHE: LazyLock<Mutex<HashMap<String, (String, String)>>> = LazyLock::new(Default::default);

/// Chromium/Electron PIDs whose UIA accessibility tree has already materialized once; repeat
/// invocations in canvas/non-Edit editors (Google Docs, Figma, VS Code Monaco) skip the 1.29 s
/// poll loop and fall through cleanly to Ctrl+C in ~15–40 ms.
static CHROMIUM_READY: LazyLock<Mutex<HashSet<i32>>> = LazyLock::new(Default::default);

fn process_alive(pid: i32) -> bool {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid as u32) else { return false };
        let mut code = 0u32;
        let alive = GetExitCodeProcess(h, &mut code).is_ok() && code == STILL_ACTIVE.0 as u32;
        let _ = CloseHandle(h);
        alive
    }
}

type UiaJob = Box<dyn FnOnce(&IUIAutomation, Option<&IUIAutomationCacheRequest>) + Send>;

fn build_focus_cache_request(ua: &IUIAutomation) -> Option<IUIAutomationCacheRequest> {
    unsafe {
        let cr = ua.CreateCacheRequest().ok()?;
        let _ = cr.AddProperty(UIA_ControlTypePropertyId);
        let _ = cr.AddProperty(UIA_ProcessIdPropertyId);
        let _ = cr.AddProperty(UIA_IsPasswordPropertyId);
        let _ = cr.AddProperty(UIA_ClassNamePropertyId);
        let _ = cr.AddProperty(UIA_NamePropertyId);
        let _ = cr.AddProperty(UIA_BoundingRectanglePropertyId);
        let _ = cr.AddProperty(UIA_ValueValuePropertyId);
        let _ = cr.AddProperty(UIA_ValueIsReadOnlyPropertyId);
        let _ = cr.AddPattern(UIA_TextPatternId);
        let _ = cr.AddPattern(UIA_ValuePatternId);
        Some(cr)
    }
}

/// Dedicated MTA thread for all UI Automation COM calls: keeps UIA off the STA UI thread
/// (avoiding `RPC_E_CHANGED_MODE` and STA deadlocks), reuses a pre-built `IUIAutomationCacheRequest`
/// to batch focused-element metadata into 1 COM RPC, and avoids calling `CoInitializeEx` on
/// Windows Thread Pool workers without matching `CoUninitialize`.
fn on_uia<T: Send + 'static>(
    f: impl FnOnce(&IUIAutomation, Option<&IUIAutomationCacheRequest>) -> T + Send + 'static,
) -> Option<T> {
    static TX: OnceLock<std::sync::mpsc::Sender<UiaJob>> = OnceLock::new();
    let tx = TX.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<UiaJob>();
        let _ = std::thread::Builder::new().name("iris-uia".into()).spawn(move || {
            struct ComGuard(bool);
            impl Drop for ComGuard {
                fn drop(&mut self) {
                    if self.0 {
                        unsafe { CoUninitialize() };
                    }
                }
            }
            let _com = ComGuard(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok());
            // Made on the first job and asked again after a failure, as the old per-call
            // `CoCreateInstance` was, so one bad moment doesn't end every later read.
            let mut ua: Option<IUIAutomation> = None;
            let mut cache_req: Option<IUIAutomationCacheRequest> = None;
            while let Ok(job) = rx.recv() {
                if ua.is_none() {
                    ua = unsafe { CoCreateInstance::<_, IUIAutomation>(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }.ok();
                    cache_req = ua.as_ref().and_then(build_focus_cache_request);
                }
                // No automation: the job is dropped unrun and its caller gets `None`. A job that
                // panics also answers `None`, and the thread lives on for the next one.
                if let Some(ua) = &ua {
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job(ua, cache_req.as_ref())));
                }
            }
            drop(cache_req);
            drop(ua);
        });
        tx
    });
    let (reply_tx, reply_rx) = std::sync::mpsc::sync_channel(1);
    tx.send(Box::new(move |ua, cr| {
        let _ = reply_tx.send(f(ua, cr));
    }))
    .ok()?;
    reply_rx.recv().ok()
}

fn bstr(b: windows::core::Result<BSTR>) -> Option<String> {
    b.ok().map(|s| s.to_string())
}

/// Fast lowercase executable filename (`notepad.exe`) for `pid` with ZERO `GetFileVersionInfoW`
/// PE disk read — used on the main thread for `prewarm` and exclusion checks.
pub fn bundle_id_of(pid: i32) -> Option<String> {
    let path = exe_path(pid)?;
    if let Some((_, file)) = APP_INFO_CACHE.lock().unwrap().get(&path) {
        return Some(file.clone());
    }
    std::path::Path::new(&path).file_name().map(|f| f.to_string_lossy().to_lowercase())
}

/// The program's file name and its description, for `pid` (cached by `exe_path` so
/// `GetFileVersionInfoW` hits disk at most once per executable).
pub fn app_info(pid: i32) -> (Option<String>, Option<String>) {
    let Some(path) = exe_path(pid) else { return (None, None) };
    if let Some((name, file)) = APP_INFO_CACHE.lock().unwrap().get(&path).cloned() {
        return (Some(name), Some(file));
    }
    let file = std::path::Path::new(&path).file_name().map(|f| f.to_string_lossy().to_lowercase());
    let name = compute_program_name(&path);
    if let Some(ref f) = file {
        let mut cache = APP_INFO_CACHE.lock().unwrap();
        if cache.len() >= 128 {
            cache.clear();
        }
        cache.insert(path, (name.clone(), f.clone()));
    }
    (Some(name), file)
}

/// A program's name as people know it: its FileDescription ("Microsoft Edge"), else its file
/// name without ".exe", capitalized (cached by `path`).
pub fn program_name(path: &str) -> String {
    if let Some((name, _)) = APP_INFO_CACHE.lock().unwrap().get(path) {
        return name.clone();
    }
    let name = compute_program_name(path);
    if let Some(file) = std::path::Path::new(path).file_name().map(|f| f.to_string_lossy().to_lowercase()) {
        let mut cache = APP_INFO_CACHE.lock().unwrap();
        if cache.len() >= 128 {
            cache.clear();
        }
        cache.insert(path.to_string(), (name.clone(), file));
    }
    name
}

fn compute_program_name(path: &str) -> String {
    description(path).unwrap_or_else(|| {
        let stem = std::path::Path::new(path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let mut c = stem.chars();
        c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
    })
}

/// The program file a process runs.
pub fn exe_path(pid: i32) -> Option<String> {
    unsafe {
        let h: HANDLE = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid as u32).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(h);
        ok.then(|| String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// Who made the program `pid` runs, for a Java window: nothing else asks.
fn maker_of(pid: i32, window: &str) -> String {
    let path = window.starts_with("SunAwt").then(|| exe_path(pid)).flatten();
    path.and_then(|p| version_text(&p, "CompanyName")).unwrap_or_default()
}

/// The program's FileDescription ("Notepad", "Microsoft Edge").
fn description(path: &str) -> Option<String> {
    version_text(path, "FileDescription")
}

/// What a program says of itself in its version resource, under `name`.
fn version_text(path: &str, name: &str) -> Option<String> {
    use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
    let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
    unsafe {
        let size = GetFileVersionInfoSizeW(PCWSTR(wide.as_ptr()), None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(PCWSTR(wide.as_ptr()), None, size, data.as_mut_ptr() as _).ok()?;
        let mut ptr = std::ptr::null_mut();
        let mut len = 0u32;
        let q: Vec<u16> = "\\VarFileInfo\\Translation".encode_utf16().chain([0]).collect();
        if !VerQueryValueW(data.as_ptr() as _, PCWSTR(q.as_ptr()), &mut ptr, &mut len).as_bool() || len < 4 {
            return None;
        }
        let lang = *(ptr as *const u16);
        let page = *(ptr as *const u16).add(1);
        let key = format!("\\StringFileInfo\\{lang:04x}{page:04x}\\{name}");
        let k: Vec<u16> = key.encode_utf16().chain([0]).collect();
        if !VerQueryValueW(data.as_ptr() as _, PCWSTR(k.as_ptr()), &mut ptr, &mut len).as_bool() || len == 0 {
            return None;
        }
        let s = std::slice::from_raw_parts(ptr as *const u16, len as usize);
        let text = String::from_utf16_lossy(s).trim_end_matches('\0').trim().to_string();
        (!text.is_empty()).then_some(text)
    }
}

/// Screen pixels to the points GPUI places windows in.
fn to_points(r: RECT, hwnd: HWND) -> [f64; 4] {
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f64;
    let s = 96.0 / dpi;
    [r.left as f64 * s, r.top as f64 * s, (r.right - r.left) as f64 * s, (r.bottom - r.top) as f64 * s]
}

fn class_of(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// A terminal's own window (Windows Terminal, a console, Git Bash): Ctrl+C there stops the program
/// instead of copying.
fn is_console(hwnd: HWND) -> bool {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    terminals::terminal(bundle_id_of(pid as i32).as_deref(), &class_of(hwnd), "").is_some()
}

/// Whether the window in front is an old console with `pid` running in it.
fn old_console_in_front(pid: i32) -> bool {
    let front = unsafe { GetForegroundWindow() };
    let mut owner = 0;
    unsafe { GetWindowThreadProcessId(front, Some(&mut owner)) };
    owner as i32 == pid && terminals::keeps_the_keyboard(&class_of(front))
}

/// Whether Iris's panel couldn't take the keyboard over the window `c` was read in.
pub fn keeps_the_keyboard(c: &Captured) -> bool {
    terminals::keeps_the_keyboard(&class_of(HWND(c.window as _)))
}

/// Reads the text box you're in, in the app `pid`. UI Automation calls go into the other app
/// and can block: call it off the main thread.
#[allow(dead_code)]
pub fn capture(pid: i32) -> Result<Captured, CaptureError> {
    capture_checked(pid, true, &[])
}

pub fn capture_checked(pid: i32, _explicit_target: bool, excluded: &[String]) -> Result<Captured, CaptureError> {
    let window = HWND(*FRONT.lock().unwrap() as _);
    let window = if window.0.is_null() { unsafe { GetForegroundWindow() } } else { window };
    let window = unsafe { GetAncestor(window, GA_ROOT) };
    let (app_name, bundle_id) = app_info(pid);
    if bundle_id.as_deref().is_some_and(|b| excluded.iter().any(|e| e == b)) {
        return Err(CaptureError::Excluded { pid, app_name, bundle_id });
    }
    // Chromium (Edge, Chrome, Electron apps) builds its accessibility tree only once asked: the
    // first answers are a blank pane, then the whole page, before focus reaches the box (measured
    // in Edge, where the page's answer held a password box's dots). On the first visit to a
    // Chromium PID, poll with exponential backoff (15..250 ms, ~1.29 s max). Once that PID's UIA
    // tree has materialized (`CHROMIUM_READY`), repeat invocations on canvas/non-Edit editors
    // (Google Docs, Figma, VS Code Monaco) take only a brief 2-step retry (~40 ms) before falling
    // through cleanly to Ctrl+C instead of burning 1.3 s every single time.
    let chromium = class_of(window).starts_with("Chrome_WidgetWin");
    let chromium_known_ready = if chromium {
        let mut ready = CHROMIUM_READY.lock().unwrap();
        ready.retain(|&p| process_alive(p));
        ready.contains(&pid)
    } else {
        false
    };
    // A terminal in the page (VS Code's) has no text to wait for.
    let settled = |r: &Read| r.secure || terminals::in_page(&r.classes) || (r.text.is_some() && (!chromium || r.is_input || r.scope == Scope::Selection));
    // One read per job, the waits between them here: the UIA thread is never held across sleeps,
    // so a check that `still_holds` or `current_text` asks for meanwhile isn't stuck behind it.
    let ask = || on_uia(move |ua, cr| read_focused(ua, cr, pid)).flatten();
    let mut read = ask();
    if !read.as_ref().is_some_and(settled) {
        // The hook sees the second Alt release before the editor processes it. Notepad
        // can still have focus on File from the first tap. Let focus return to the editor.
        let menu = read.as_ref().is_some_and(|r| r.menu.is_some());
        let schedule: &[u64] = if menu {
            &MENU_LEAVES_MS
        } else if chromium {
            if chromium_known_ready && read.as_ref().is_some_and(|r| r.tree_ready) {
                &[15, 25, 40]
            } else {
                &[15, 25, 40, 60, 100, 150, 200, 200, 250, 250]
            }
        } else if read.is_none() {
            &[20] // Focus was transiently absent.
        } else {
            &[] // An editor without a text pattern needs an immediate copy fallback.
        };
        for &delay_ms in schedule {
            std::thread::sleep(std::time::Duration::from_millis(delay_ms));
            if menu && unsafe { GetForegroundWindow() } != window {
                return Err(CaptureError::NothingToCheck(Nothing::OtherApp));
            }
            read = ask();
            if read.as_ref().is_some_and(|r| settled(r) || (menu && r.menu.is_none() && !chromium)) {
                break;
            }
        }
        // A menu bar that keeps the keyboard: Windows 11 Notepad moves it to File when Alt comes
        // up before Ctrl after Ctrl+Alt+G, and nothing moves it back. Iris leaves the menu bar,
        // as Escape does, and reads the box the keyboard returns to.
        if read.as_ref().is_some_and(|r| r.menu == Some(Menu::Bar)) && escape_menu_bar(pid) {
            // The keyboard lands back in the box a moment after it leaves the menu.
            for delay_ms in [0u64, 20, 40] {
                std::thread::sleep(std::time::Duration::from_millis(delay_ms));
                read = ask();
                if read.as_ref().is_some_and(|r| r.menu.is_none() && r.text.is_some()) {
                    break;
                }
            }
        }
        // Never send Ctrl+C to a menu or to a window that lost focus during the gesture.
        if read.as_ref().is_some_and(|r| r.menu.is_some()) || (menu && read.is_none()) {
            return Err(CaptureError::NothingToCheck(Nothing::MenuOpen));
        }
    }
    if chromium && read.as_ref().is_some_and(|r| settled(r) || r.tree_ready) {
        CHROMIUM_READY.lock().unwrap().insert(pid);
    }
    if chromium && terminals::may_be_in_one(bundle_id.as_deref(), read.as_ref().is_some_and(|r| r.tree_ready)) {
        return Err(CaptureError::NothingToCheck(Nothing::MaybeTerminal));
    }
    let read = read.filter(|r| !chromium || settled(r));
    if let Some(r) = &read {
        // A password box, or text that is only a password box's dots (a second net, whatever
        // the app says about the box).
        let masked = r.text.as_deref().is_some_and(|t| {
            let t: String = t.chars().filter(|c| !c.is_whitespace()).collect();
            !t.is_empty() && t.chars().all(|c| matches!(c, '•' | '●' | '∙' | '*'))
        });
        if r.secure || masked {
            return Err(CaptureError::SecureField);
        }
    }
    let frame = read.as_ref().and_then(|r| r.frame).map(|f| to_points(f, window));
    // In a terminal only what's selected, and never to be pasted back (`terminals`).
    let classes = read.as_ref().map_or("", |r| r.classes.as_str());
    let class = class_of(window);
    let terminal = terminals::terminal(terminals::app_to_judge(bundle_id.as_deref()), &class, classes)
        .or_else(|| terminals::hides_its_terminal(bundle_id.as_deref(), &class, &maker_of(pid, &class)).then_some(Terminal::Hidden));
    let has_text = read.as_ref().filter(|r| r.text.as_deref().is_some_and(|t| !t.trim().is_empty()));
    let take = terminal.map(|t| terminals::take(t, has_text.map(|r| r.scope)));
    let base = |text: String, scope: Scope, element: Option<Element>, editable: bool| Captured {
        pid, app_name: app_name.clone(), bundle_id: bundle_id.clone(), element, window: window.0 as isize, scope,
        // A hidden terminal's is most likely a file's: without its line break, pasting the answer over a
        // whole line would pull the next one up.
        text: if matches!(terminal, None | Some(Terminal::Hidden)) { text } else { terminals::selected(text) },
        field_frame: frame, can_replace: editable && terminal.is_none(), own: false,
    };
    if take == Some(Take::Nothing) {
        return Err(CaptureError::NothingToCheck(Nothing::Terminal));
    }
    if let Some(r) = read.clone().filter(|_| take != Some(Take::Copy)) {
        if let Some(text) = r.text.filter(|t| !t.trim().is_empty()) {
            return Ok(base(text, r.scope, r.element, r.editable));
        }
    }
    // Nothing exposed: copy the selection, never in a console and never under test.
    let keys_do_more = terminal == Some(Terminal::InPage) && !terminals::copies_with_shift(bundle_id.as_deref());
    if under_test() || terminal == Some(Terminal::App) || keys_do_more {
        return Err(CaptureError::NothingToCheck(if terminal.is_some() { Nothing::Terminal } else { Nothing::NoText }));
    }
    let copied = if terminals::copies_with_insert(bundle_id.as_deref(), terminal) {
        copy_with_insert(pid)
    } else if terminal.is_some() {
        copy_from_terminal(pid)
    } else {
        copy_selection(pid)
    };
    let Some((copied, notes)) = copied.filter(|c| !c.0.trim().is_empty()) else { return Err(CaptureError::NothingToCheck(Nothing::NothingCopied)) };
    let editable = read.as_ref().is_none_or(|r| r.editable);
    match terminals::copied(bundle_id.as_deref(), &notes) {
        Copied::Line => Err(CaptureError::NothingToCheck(Nothing::WholeLine)),
        Copied::InTerminal => Ok(base(terminals::selected(copied), Scope::Selection, None, false)),
        Copied::Selection => Ok(base(copied, Scope::Selection, None, editable)),
    }
}

/// How long a menu is given to hand the keyboard back, in steps (250 ms in all).
const MENU_LEAVES_MS: [u64; 5] = [10, 20, 40, 80, 100];

fn menu_of(ua: &IUIAutomation, el: &IUIAutomationElement, kind: i32) -> Option<Menu> {
    super::menu_kind(kind, || {
        unsafe { ua.ControlViewWalker().and_then(|w| w.GetParentElement(el)).and_then(|p| p.CurrentControlType()) }.ok().map(|t| t.0)
    })
}

/// What has the keyboard, for a paste into `expected`.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Keyboard {
    /// The box Iris read.
    Box,
    Menu(Menu),
    /// Something else, or nothing yet (an app just back in front).
    Elsewhere,
}

fn keyboard_now(ua: &IUIAutomation, expected: Option<&Element>) -> Keyboard {
    unsafe {
        let Ok(now) = ua.GetFocusedElement() else { return Keyboard::Elsewhere };
        let kind = now.CurrentControlType().map(|t| t.0).unwrap_or(0);
        if let Some(menu) = menu_of(ua, &now, kind) {
            return Keyboard::Menu(menu);
        }
        let in_box = expected.is_some_and(|el| {
            ua.CompareElements(&now, el.raw()).map(|x| x.as_bool()).unwrap_or(false)
                || (kind == 50030 /* Document */ && el.raw().CurrentHasKeyboardFocus().map(|b| b.as_bool()).unwrap_or(false))
        });
        if in_box { Keyboard::Box } else { Keyboard::Elsewhere }
    }
}

/// Waits for the app's menu to let go of the keyboard; whether it did.
fn menu_left(pid: i32) -> bool {
    for delay_ms in MENU_LEAVES_MS {
        std::thread::sleep(std::time::Duration::from_millis(delay_ms));
        if !has_keyboard(pid) {
            return false;
        }
        if !matches!(on_uia(|ua, _| keyboard_now(ua, None)), Some(Keyboard::Menu(_))) {
            return true;
        }
    }
    false
}

/// Leaves the app's menu bar the way a person does, with Escape, once the shortcut's own keys
/// are up (Ctrl+Escape opens Start, Alt+Escape switches windows). Only while the menu bar still
/// has the keyboard in the app in front; whether the keyboard left the menu.
fn escape_menu_bar(pid: i32) -> bool {
    if !wait_for_keys_up() || !has_keyboard(pid) || on_uia(|ua, _| keyboard_now(ua, None)) != Some(Keyboard::Menu(Menu::Bar)) {
        return false;
    }
    let inputs = [key(VK_ESCAPE, false), key(VK_ESCAPE, true)];
    unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    menu_left(pid)
}

/// Before a paste: takes the keyboard back from the app's menu bar to the box Iris read.
/// Windows 11 Notepad moves the keyboard to File when Alt comes up before Ctrl after
/// Ctrl+Alt+G, and keeps it there while Iris's panel is open: Ctrl+A and Ctrl+V would go to the
/// menu, and nothing would be replaced. False when a menu keeps the keyboard (one the person
/// has opened is left alone), so the answer stays on the clipboard instead.
pub fn leave_menu(c: &Captured) -> bool {
    let expected = c.element.clone();
    // An app just back in front puts its focus back a moment later: a few looks, unless the
    // box already has the keyboard (the usual case, one look).
    let looks: &[u64] = if expected.is_some() { &[0, 10, 20, 30, 40] } else { &[0] };
    let mut on_bar = false;
    for &delay_ms in looks {
        if delay_ms > 0 {
            std::thread::sleep(std::time::Duration::from_millis(delay_ms));
        }
        let el = expected.clone();
        match on_uia(move |ua, _| keyboard_now(ua, el.as_ref())) {
            Some(Keyboard::Box) => return true,
            Some(Keyboard::Menu(Menu::Open)) => return false,
            Some(Keyboard::Menu(Menu::Bar)) => {
                on_bar = true;
                break;
            }
            _ => {}
        }
    }
    if !on_bar {
        return true;
    }
    crate::live::news("paste: the menu bar has the keyboard");
    if let Some(el) = expected {
        let focused = on_uia(move |_, _| unsafe { el.raw().SetFocus() }.is_ok()).unwrap_or(false);
        if focused && menu_left(c.pid) {
            return true;
        }
    }
    escape_menu_bar(c.pid)
}

#[derive(Clone)]
struct Read {
    element: Option<Element>,
    /// The keyboard is on a menu rather than in a box.
    menu: Option<Menu>,
    /// A text box (an edit control, or anything with a value to set), not a document or a page.
    is_input: bool,
    /// True once UIA returned a real control rather than an uninitialized blank Pane/Window.
    tree_ready: bool,
    text: Option<String>,
    scope: Scope,
    frame: Option<RECT>,
    editable: bool,
    secure: bool,
    /// The box's classes, when it's in a page.
    classes: String,
}

fn read_focused(ua: &IUIAutomation, cache_req: Option<&IUIAutomationCacheRequest>, pid: i32) -> Option<Read> {
    unsafe {
        let mut el = match cache_req {
            Some(cr) => ua.GetFocusedElementBuildCache(cr).or_else(|_| ua.GetFocusedElement()).ok()?,
            None => ua.GetFocusedElement().ok()?,
        };
        let mut kind = el
            .CachedControlType()
            .or_else(|_| el.CurrentControlType())
            .map(|t| t.0)
            .unwrap_or(0);
        // A page (Chromium reports its document as focused while a box inside it has the
        // keyboard, a password box for as long as it's focused): the element in it that has
        // the keyboard instead.
        if kind == 50030 /* Document */ {
            let has_keys = ua.CreatePropertyCondition(UIA_HasKeyboardFocusPropertyId, &VARIANT::from(true)).ok();
            let inner = has_keys.and_then(|c| match cache_req {
                Some(cr) => el.FindFirstBuildCache(TreeScope_Descendants, &c, cr).or_else(|_| el.FindFirst(TreeScope_Descendants, &c)).ok(),
                None => el.FindFirst(TreeScope_Descendants, &c).ok(),
            });
            if let Some(inner) = inner {
                el = inner;
                kind = el
                    .CachedControlType()
                    .or_else(|_| el.CurrentControlType())
                    .map(|t| t.0)
                    .unwrap_or(0);
            }
        }
        let el_pid = el.CachedProcessId().or_else(|_| el.CurrentProcessId()).ok()?;
        // An old console window says it belongs to what runs in it, its text to Windows' own program.
        if el_pid != pid && !old_console_in_front(pid) {
            return None;
        }
        let secure = el
            .CachedIsPassword()
            .or_else(|_| el.CurrentIsPassword())
            .map(|b| b.as_bool())
            .unwrap_or(false);
        let frame = el
            .CachedBoundingRectangle()
            .or_else(|_| el.CurrentBoundingRectangle())
            .ok()
            .filter(|r| r.right > r.left && r.bottom > r.top);
        // An edit control or a combo box. Not "anything with a value": Chromium gives the whole
        // page a value (its address), and took a page holding a password box for a text box.
        let is_input = kind == 50004 /* Edit */ || kind == 50003 /* ComboBox */;
        let tree_ready = kind != 0 && kind != 50033 /* Pane */ && kind != 50032 /* Window */;
        let mut read = Read {
            element: Some(Element(el.clone())),
            menu: menu_of(ua, &el, kind),
            is_input,
            tree_ready,
            text: None,
            scope: Scope::WholeField,
            frame,
            editable: true,
            secure,
            classes: bstr(el.CachedClassName().or_else(|_| el.CurrentClassName())).unwrap_or_default(),
        };
        if secure || read.menu.is_some() {
            return Some(read);
        }
        let mut sel_range: Option<IUIAutomationTextRange> = None;
        let tp = el
            .GetCachedPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
            .or_else(|_| el.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId))
            .ok();
        if let Some(ref tp) = tp {
            // The selection, when there is one; else everything.
            if let Ok(sel) = tp.GetSelection() {
                if sel.Length().unwrap_or(0) > 0 {
                    if let Ok(range) = sel.GetElement(0) {
                        if let Some(t) = bstr(range.GetText(-1)).filter(|t| !t.is_empty()) {
                            read.text = Some(t);
                            read.scope = Scope::Selection;
                            sel_range = Some(range);
                        }
                    }
                }
            }
            if read.text.is_none() {
                if let Ok(doc) = tp.DocumentRange() {
                    read.text = bstr(doc.GetText(-1));
                }
            }
        }
        if let Ok(vp) = el
            .GetCachedPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .or_else(|_| el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId))
        {
            read.editable = !vp
                .CachedIsReadOnly()
                .or_else(|_| vp.CurrentIsReadOnly())
                .map(|b| b.as_bool())
                .unwrap_or(false);
            let value = || bstr(vp.CachedValue().or_else(|_| vp.CurrentValue()));
            let label = || bstr(el.CachedName().or_else(|_| el.CurrentName())).unwrap_or_default();
            if read.text.as_deref().is_none_or(str::is_empty) {
                read.text = value();
                read.scope = Scope::WholeField;
            } else if read.scope == Scope::WholeField
                && read.text.as_deref().is_some_and(|t| super::only_its_label(t, &label(), &value().unwrap_or_else(|| t.into())))
            {
                // Nothing it says can be read: what's selected can still be copied.
                read.text = Some(String::new());
            }
        }
        read.text = read.text.map(|t| t.replace("\r\n", "\n").replace('\r', "\n"));
        // A box as big as a document (Notepad's whole page): the panel goes by the line the
        // caret is on, or the selection, as the Mac goes by the selected words in a page.
        // Reuse the already-fetched `sel_range` instead of re-querying TextPattern + GetSelection!
        if read.text.is_some() && read.frame.is_some_and(|r| r.bottom - r.top > 160) {
            let line = if read.scope == Scope::Selection {
                sel_range.as_ref().and_then(range_rect)
            } else {
                el.GetCurrentPatternAs::<IUIAutomationTextPattern2>(UIA_TextPattern2Id).ok().and_then(|tp2| {
                    let mut active = Default::default();
                    let caret = tp2.GetCaretRange(&mut active).ok()?;
                    let _ = caret.ExpandToEnclosingUnit(TextUnit_Line);
                    range_rect(&caret)
                })
            };
            if line.is_some() {
                read.frame = line;
            }
        }
        Some(read)
    }
}

/// The first rectangle a text range covers on screen.
fn range_rect(range: &IUIAutomationTextRange) -> Option<RECT> {
    use windows::Win32::System::Ole::{SafeArrayAccessData, SafeArrayDestroy, SafeArrayGetUBound, SafeArrayUnaccessData};
    unsafe {
        let sa = range.GetBoundingRectangles().ok()?;
        if sa.is_null() {
            return None;
        }
        let upper = SafeArrayGetUBound(sa, 1).unwrap_or(-1);
        let mut out = None;
        if upper >= 3 {
            let mut data = std::ptr::null_mut();
            if SafeArrayAccessData(sa, &mut data).is_ok() {
                let v = std::slice::from_raw_parts(data as *const f64, 4);
                if v[2] > 0.0 && v[3] > 0.0 {
                    out = Some(RECT { left: v[0] as i32, top: v[1] as i32, right: (v[0] + v[2]) as i32, bottom: (v[1] + v[3]) as i32 });
                }
                let _ = SafeArrayUnaccessData(sa);
            }
        }
        let _ = SafeArrayDestroy(sa);
        out
    }
}

/// Whether the box Iris read still holds the same text. Lightweight check: verifies foreground
/// window first (<0.01 ms), checks focus directly on `expected_el` (zero DOM `FindFirst` walk!),
/// and reads text only (skipping `BoundingRectangle`, `IsPassword`, `IsReadOnly`, and `GetCaretRange`).
pub fn still_holds(c: &Captured) -> Result<(), LeftWhy> {
    match holds(c, false) {
        Ok(true) => Ok(()),
        Ok(false) => Err(LeftWhy::Changed),
        Err(why) => Err(why),
    }
}

/// What a look at the box shows after Ctrl+A and Ctrl+V over all of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PasteLook {
    /// It has the keyboard and holds exactly what Iris read: the paste did nothing (the app
    /// found the clipboard open in another program when it went to read it, and doesn't try
    /// a second time).
    Untouched,
    /// It holds something else now.
    Changed,
    /// It can't be told: no element, the keyboard elsewhere, no text to read.
    Unknown,
}

/// The whole box is read, never the selection: Ctrl+A has selected everything by now.
pub fn look_after_paste(c: &Captured) -> PasteLook {
    match holds(c, true) {
        Ok(true) => PasteLook::Untouched,
        Ok(false) => PasteLook::Changed,
        Err(_) => PasteLook::Unknown,
    }
}

/// The Mac's question (Spotlight over an app): here a window that has the keyboard is the one in front.
pub fn somebody_over(_c: &Captured) -> bool {
    false
}

/// Whether the window Iris read is still the one in front.
pub fn still_in_front(c: &Captured) -> bool {
    let fg = unsafe { GetForegroundWindow() };
    let root = unsafe { GetAncestor(fg, GA_ROOT) };
    (c.window == 0 || root.0 as isize == c.window || fg.0 as isize == c.window) && has_keyboard(c.pid)
}

/// Whether the box Iris read has the keyboard and holds the same text, or why that
/// can't be told.
fn holds(c: &Captured, whole_box: bool) -> Result<bool, LeftWhy> {
    let expected_el = c.element.clone().ok_or(LeftWhy::NoAnswer)?;
    if !still_in_front(c) {
        return Err(LeftWhy::OtherWindow);
    }
    let expected_text = c.text.clone();
    on_uia(move |ua, _| unsafe {
        let el = expected_el.raw();
        let focused_match = match ua.GetFocusedElement() {
            Ok(now) => {
                ua.CompareElements(&now, el).map(|x| x.as_bool()).unwrap_or(false)
                    || (now.CurrentControlType().map(|t| t.0) == Ok(50030 /* Document */)
                        && el.CurrentHasKeyboardFocus().map(|b| b.as_bool()).unwrap_or(false))
            }
            Err(_) => return Err(LeftWhy::NoAnswer),
        };
        if !focused_match {
            return Err(LeftWhy::OtherBox);
        }
        let mut text: Option<String> = None;
        if let Ok(tp) = el.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) {
            if !whole_box
                && let Ok(sel) = tp.GetSelection()
                && sel.Length().unwrap_or(0) > 0
                && let Ok(range) = sel.GetElement(0)
                && let Some(t) = bstr(range.GetText(-1)).filter(|t| !t.is_empty())
            {
                text = Some(t);
            }
            if text.is_none()
                && let Ok(doc) = tp.DocumentRange()
            {
                text = bstr(doc.GetText(-1));
            }
        }
        if text.as_deref().is_none_or(str::is_empty)
            && let Ok(vp) = el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
        {
            text = bstr(vp.CurrentValue());
        }
        let normalized = text.map(|t| t.replace("\r\n", "\n").replace('\r', "\n")).ok_or(LeftWhy::NoAnswer)?;
        Ok(normalized == expected_text)
    })
    .unwrap_or(Err(LeftWhy::NoAnswer))
}

/// What the box holds now.
pub fn current_text(c: &Captured) -> Option<String> {
    let el = c.element.clone()?;
    on_uia(move |_, _| unsafe {
        if let Ok(tp) = el.raw().GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) {
            return bstr(tp.DocumentRange().ok()?.GetText(-1)).map(|t| t.replace("\r\n", "\n"));
        }
        bstr(el.raw().GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId).ok()?.CurrentValue())
    })
    .flatten()
}

/// Under test: the whole box set through ValuePattern (no keyboard, no clipboard).
pub fn write_for_test(c: &Captured, text: &str) -> bool {
    let Some(el) = c.element.clone() else { return false };
    let text = text.to_string();
    on_uia(move |_, _| unsafe {
        el.raw().GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .and_then(|vp| vp.SetValue(&BSTR::from(text)))
            .is_ok()
    })
    .unwrap_or(false)
}

// MARK: - The clipboard

/// Every format on the clipboard that is plain memory, to put back exactly.
pub struct Clipboard(Vec<(u32, Vec<u8>)>);

fn open_clipboard() -> bool {
    for _ in 0..20 {
        if unsafe { OpenClipboard(None) }.is_ok() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    false
}

impl Clipboard {
    pub fn take() -> Clipboard {
        // Held only until `restore`, so the ceiling is far above any real clipboard (an 8K
        // screenshot is about 130 MB) and only stops a runaway app-private blob.
        const MAX_CLIPBOARD_BYTES: usize = 1024 * 1024 * 1024;
        let mut saved = vec![];
        let mut total = 0usize;
        if !open_clipboard() {
            return Clipboard(saved);
        }
        unsafe {
            let mut f = EnumClipboardFormats(0);
            while f != 0 {
                // Skip GDI handles, owner-display, display, and private/GDI-object formats
                // (none of which are valid HGLOBAL memory handles for GlobalLock).
                let non_hglobal = matches!(f, 2 | 3 | 9 | 14 | 0x0080..=0x008E | 0x0200..=0x03FF);
                if !non_hglobal {
                    if let Ok(h) = GetClipboardData(f) {
                        let g = HGLOBAL(h.0);
                        let n = GlobalSize(g);
                        if n > 0 && total.saturating_add(n) <= MAX_CLIPBOARD_BYTES {
                            let p = GlobalLock(g);
                            if !p.is_null() {
                                saved.push((f, std::slice::from_raw_parts(p as *const u8, n).to_vec()));
                                total += n;
                                let _ = GlobalUnlock(g);
                            }
                        }
                    }
                }
                f = EnumClipboardFormats(f);
            }
            let _ = CloseClipboard();
        }
        Clipboard(saved)
    }

    pub fn restore(&self) {
        if !open_clipboard() {
            return;
        }
        unsafe {
            let _ = EmptyClipboard();
            for (f, bytes) in &self.0 {
                put(*f, bytes);
            }
            let _ = CloseClipboard();
        }
    }
}

unsafe fn put(format: u32, bytes: &[u8]) -> bool {
    unsafe {
        let Ok(g) = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, bytes.len().max(1)) else { return false };
        let p = GlobalLock(g);
        if p.is_null() {
            let _ = GlobalFree(Some(g));
            return false;
        }
        if !bytes.is_empty() {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), p as *mut u8, bytes.len());
        }
        let _ = GlobalUnlock(g);
        // SetClipboardData only takes ownership of `g` on success; free it on failure.
        if SetClipboardData(format, Some(HANDLE(g.0))).is_err() {
            let _ = GlobalFree(Some(g));
            return false;
        }
        true
    }
}

fn format(name: &str) -> u32 {
    let w: Vec<u16> = name.encode_utf16().chain([0]).collect();
    unsafe { RegisterClipboardFormatW(PCWSTR(w.as_ptr())) }
}

fn transient_formats() -> (u32, u32, u32) {
    static FMTS: OnceLock<(u32, u32, u32)> = OnceLock::new();
    *FMTS.get_or_init(|| {
        (
            format("ExcludeClipboardContentFromMonitorProcessing"),
            format("CanIncludeInClipboardHistory"),
            format("CanUploadToCloudClipboard"),
        )
    })
}

/// Puts `text` on the clipboard (kept out of Windows' clipboard history and cloud clipboard
/// when `transient`); returns `Some(sequence_number)` on success or `None` if clipboard write failed.
pub fn put_on_clipboard(text: &str, transient: bool) -> Option<isize> {
    put_rich_on_clipboard(text, None, transient)
}

/// One of the clipboard's forms, as it is.
fn clipboard_data(kind: u32) -> Option<Vec<u8>> {
    if !open_clipboard() {
        return None;
    }
    unsafe {
        let data = GetClipboardData(kind).ok().and_then(|h| {
            let g = HGLOBAL(h.0);
            let p = GlobalLock(g) as *const u8;
            if p.is_null() {
                return None;
            }
            let data = std::slice::from_raw_parts(p, GlobalSize(g)).to_vec();
            let _ = GlobalUnlock(g);
            Some(data)
        });
        let _ = CloseClipboard();
        data
    }
}

/// What an editor wrote beside its words for itself (`terminals::copied`): Zed's own note, and the
/// one VS Code and its kin leave through Chromium.
pub fn copy_notes() -> String {
    static KINDS: OnceLock<(u32, u32)> = OnceLock::new();
    let (zed, page) = *KINDS.get_or_init(|| (format("GPUI internal metadata"), format("Chromium Web Custom MIME Data Format")));
    clipboard_data(zed).or_else(|| clipboard_data(page)).map(|d| super::wide(&d)).unwrap_or_default()
}

/// The form of the app's copy a Replace can work in: "HTML Format", which browsers, Office and
/// most apps with formatting write.
pub fn read_rich() -> crate::rich::Rich {
    crate::rich::Rich { html: clipboard_data(html_format()).and_then(|d| crate::rich::from_cf_html(&d)) }
}

fn html_format() -> u32 {
    static FMT: OnceLock<u32> = OnceLock::new();
    *FMT.get_or_init(|| format("HTML Format"))
}

/// How often the words are put on the clipboard before Iris says it couldn't.
const CLIPBOARD_TRIES: usize = 5;

/// `put_on_clipboard`, with the answer's formatted form beside its plain text.
///
/// Emptying the clipboard first asks the app that last filled it, and Windows waits about 5 seconds for one
/// that has stopped answering. Any app that looks at the clipboard in that time closes it under Iris when it's
/// done looking, and then the words don't go on: the clipboard stayed empty. By the next try it belongs to
/// nobody, so there's nothing left to wait for. Unless the person has copied something else by then: that's
/// newer, and stays.
pub fn put_rich_on_clipboard(text: &str, rich: Option<&crate::rich::Rich>, transient: bool) -> Option<isize> {
    let mut emptied = false;
    for again in 0..CLIPBOARD_TRIES {
        if again > 0 {
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        match write_clipboard(text, rich, transient, &mut emptied) {
            Wrote::Done(count) => return Some(count),
            Wrote::NotNow => {}
            Wrote::SomethingNewer => return None,
        }
    }
    None
}

enum Wrote {
    Done(isize),
    /// Another try may do it.
    NotNow,
    /// The person has copied something since the first try.
    SomethingNewer,
}

/// `emptied`: whether what was there before is gone, also when the words didn't get on.
fn write_clipboard(text: &str, rich: Option<&crate::rich::Rich>, transient: bool, emptied: &mut bool) -> Wrote {
    if !open_clipboard() {
        return Wrote::NotNow;
    }
    // Looked at once it's Iris's: an app in the middle of a copy has finished it by then.
    if *emptied && !clipboard_is_empty() {
        let _ = unsafe { CloseClipboard() };
        return Wrote::SomethingNewer;
    }
    let wrote = unsafe {
        *emptied |= EmptyClipboard().is_ok();
        // Normalize existing CRLF/CR first so `\r\n` never becomes `\r\r\n`.
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n").replace('\n', "\r\n");
        let wide: Vec<u16> = normalized.encode_utf16().chain([0]).collect();
        let ok = put(13, std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2)); // CF_UNICODETEXT
        if let Some(html) = rich.and_then(|r| r.html.as_deref()).filter(|_| ok) {
            let _ = put(html_format(), &crate::rich::to_cf_html(html));
        }
        if ok && transient {
            let (f_excl, f_hist, f_cloud) = transient_formats();
            let _ = put(f_excl, &[0]);
            let _ = put(f_hist, &0u32.to_le_bytes());
            let _ = put(f_cloud, &0u32.to_le_bytes());
        }
        let _ = CloseClipboard();
        ok
    };
    if wrote { Wrote::Done(clipboard_count()) } else { Wrote::NotNow }
}

pub fn clipboard_count() -> isize {
    unsafe { GetClipboardSequenceNumber() as isize }
}

pub fn clipboard_is_empty() -> bool {
    unsafe { CountClipboardFormats() == 0 }
}

pub fn clipboard_string() -> Option<String> {
    if !open_clipboard() {
        return None;
    }
    unsafe {
        let out = GetClipboardData(13).ok().and_then(|h| {
            let g = HGLOBAL(h.0);
            let p = GlobalLock(g) as *const u16;
            if p.is_null() {
                return None;
            }
            let n = GlobalSize(g) / 2;
            let s = std::slice::from_raw_parts(p, n);
            let end = s.iter().position(|c| *c == 0).unwrap_or(n);
            let text = String::from_utf16_lossy(&s[..end]).replace("\r\n", "\n");
            let _ = GlobalUnlock(g);
            Some(text)
        });
        let _ = CloseClipboard();
        out
    }
}

// MARK: - The keyboard

/// Brings the app's window back to the front (Iris is in front, so Windows lets it).
pub fn activate(_pid: i32) {
    let hwnd = HWND(*FRONT.lock().unwrap() as _);
    if hwnd.0.is_null() {
        return;
    }
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
}

pub fn has_keyboard(pid: i32) -> bool {
    let mut front = 0u32;
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut front)) };
    front == pid as u32
}

/// Waits (up to a second) until Ctrl, Alt, Shift and Win are all up: keys sent while the
/// shortcut is still held would combine with it. Whether they came up.
fn wait_for_keys_up() -> bool {
    for _ in 0..200 {
        let down = [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN].iter().any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } as u16 & 0x8000 != 0);
        if !down {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    false
}

/// Whether a key that puts the panel away is held down: Esc, Enter, or the `button`'s own when someone has
/// picked another.
pub fn closing_key_down(button: Option<u16>) -> bool {
    [VK_ESCAPE.0, VK_RETURN.0].into_iter().chain(button).any(|k| unsafe { GetAsyncKeyState(k as i32) } as u16 & 0x8000 != 0)
}

/// Whether a key that presses a button is held down: Enter, Esc or Space.
pub fn pressing_key_down() -> bool {
    closing_key_down(None) || unsafe { GetAsyncKeyState(VK_SPACE.0 as i32) } as u16 & 0x8000 != 0
}

fn key(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() }, time: 0, dwExtraInfo: 0 } },
    }
}

fn ctrl(letter: u16) {
    let k = VIRTUAL_KEY(letter);
    let inputs = [key(VK_CONTROL, false), key(k, false), key(k, true), key(VK_CONTROL, true)];
    unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
}

/// Ctrl+A (for the whole box) then Ctrl+V, to the window in front, asking whether it's still `there`
/// before Ctrl+V so a switch during the 35 ms gap never pastes into another window.
pub fn select_all_and_paste(there: impl Fn() -> bool, whole: bool) -> bool {
    wait_for_keys_up();
    if whole {
        ctrl(b'A' as u16);
        std::thread::sleep(std::time::Duration::from_millis(35));
    }
    if !there() {
        return false;
    }
    ctrl(b'V' as u16);
    true
}

/// A console has the keyboard: Ctrl+C there stops what's running.
pub fn console_in_front() -> bool {
    is_console(unsafe { GetForegroundWindow() })
}

/// Ctrl+A alone, to the window in front, and whether it's still `there`.
pub fn select_all(there: impl Fn() -> bool) -> bool {
    wait_for_keys_up();
    ctrl(b'A' as u16);
    std::thread::sleep(std::time::Duration::from_millis(35));
    there()
}

/// Fast-path `WM_COPY` for classic Win32 Edit/RichEdit controls: copies immediately with zero
/// `wait_for_keys_up()` stall and without injecting synthetic keyboard input.
fn try_wm_copy_native() -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return false;
        }
        let tid = GetWindowThreadProcessId(fg, None);
        if tid == 0 {
            return false;
        }
        let mut gui = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        if GetGUIThreadInfo(tid, &mut gui).is_err() || gui.hwndFocus.0.is_null() {
            return false;
        }
        let cls = class_of(gui.hwndFocus).to_ascii_lowercase();
        let is_classic_edit = cls == "edit" || cls.starts_with("richedit") || cls.starts_with("rich_edit");
        if !is_classic_edit {
            return false;
        }
        let before = clipboard_count();
        let _ = SendMessageTimeoutW(gui.hwndFocus, WM_COPY, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 50, None);
        clipboard_count() != before
    }
}

/// Ctrl+C to the window in front (or `WM_COPY` directly on native Win32 Edit/RichEdit controls,
/// bypassing `wait_for_keys_up()` and synthetic keyboard injection completely). Never synthesizes
/// fake `KEYUP` for physically held modifier keys and never sends bare `C` without `VK_CONTROL`
/// (which could race with lifting Ctrl and overwrite the user's selection with `'c'`).
pub fn copy_shortcut() {
    if try_wm_copy_native() {
        return;
    }
    wait_for_keys_up();
    ctrl(b'C' as u16);
}

/// Copies the selection with Ctrl+C, restoring the clipboard asynchronously. Waits adaptively
/// up to 400 ms, and keeps watching a second more in case the app answers late (as the Mac does).
/// Nothing when another window took the keyboard, before or during the copy.
fn copy_selection(expected_pid: i32) -> Option<(String, String)> {
    super::copy_selection_with(expected_pid, 400, copy_shortcut, |s| s)
}

/// Copies the selection with Ctrl+Insert (`terminals::copies_with_insert`).
fn copy_with_insert(expected_pid: i32) -> Option<(String, String)> {
    let keys = || {
        wait_for_keys_up();
        let inputs = [key(VK_CONTROL, false), key(VK_INSERT, false), key(VK_INSERT, true), key(VK_CONTROL, true)];
        unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    };
    super::copy_selection_with(expected_pid, 400, keys, |s| s)
}

/// Copies what's selected in a terminal in a page with Ctrl+Shift+C: Ctrl+C there stops the
/// program when nothing is selected.
fn copy_from_terminal(expected_pid: i32) -> Option<(String, String)> {
    let keys = || {
        wait_for_keys_up();
        let c = VIRTUAL_KEY(b'C' as u16);
        let inputs = [key(VK_CONTROL, false), key(VK_SHIFT, false), key(c, false), key(c, true), key(VK_SHIFT, true), key(VK_CONTROL, true)];
        unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    };
    super::copy_selection_with(expected_pid, 400, keys, |s| s)
}
