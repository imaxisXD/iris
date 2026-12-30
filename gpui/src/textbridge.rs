//! Reads the text you're writing in another app, and writes the answer back
//! (`TextBridge.swift`, ported).
//!
//! Read: Accessibility (the selected text, else the whole box). Electron apps (Slack) build
//! their tree only once asked (`AXManualAccessibility`); Chromium browsers only for a screen
//! reader (`AXEnhancedUserInterface`). Fallback: copy the selection with ⌘C.
//!
//! Write: paste, the one way that works the same in native boxes, Electron and browsers. The
//! clipboard is saved first and put back after, unless something else wrote to it meanwhile.
//!
//! Under test (`IRIS_CONTROL`), as the Swift app's `OnDisplay`: only the app the test named is
//! read (never whatever has focus on someone's screen), the clipboard is never touched, no key
//! press is posted, and a paste is written into the box through Accessibility instead.

#![allow(clippy::missing_safety_doc)]

use crate::record::{LeftWhy, Nothing};
use crate::terminals::{self, Copied, Take};

/// Where the text came from: the selection, or the whole box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Selection,
    WholeField,
}

/// Why nothing could be read.
#[derive(Clone, Debug, PartialEq)]
pub enum CaptureError {
    NotTrusted,
    SecureField,
    NothingToCheck(Nothing),
    /// The Mac hasn't let Iris into this app (`app_access`: Macs that ask app by app).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    NotAllowedHere {
        pid: i32,
        app_name: Option<String>,
        /// The Mac is asking the person about it right now: where its box is.
        asking: Option<[f64; 4]>,
    },
    Excluded {
        pid: i32,
        app_name: Option<String>,
        bundle_id: Option<String>,
    },
}

/// Whether a test drives this Iris (see the module's comment).
pub fn under_test() -> bool {
    std::env::var("IRIS_CONTROL").is_ok() || crate::driven::on()
}

/// Bumped by every new `copy_selection` or Replace so an earlier late-copy watchdog stops.
#[cfg(any(target_os = "macos", windows))]
static LATE_COPY_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// The app the last read went to: an overlay, or a box's own app, can take the place of the one in
/// front. For the record, when there was nothing to read.
#[cfg(target_os = "macos")]
pub static READ_IN: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
/// Tracks active Replace clipboard borrows so `copy_selection` waits instead of snapshotting
/// Iris's own transient clipboard entry.
#[cfg(any(target_os = "macos", windows))]
static REPLACE_BORROW: (std::sync::Mutex<usize>, std::sync::Condvar) =
    (std::sync::Mutex::new(0), std::sync::Condvar::new());
/// Tracks an in-flight asynchronous clipboard restore from `copy_selection_with` so a fast
/// follow-up Replace or copy waits (~1–5 ms) instead of snapshotting the transient selection.
#[cfg(any(target_os = "macos", windows))]
static COPY_RESTORE: (std::sync::Mutex<usize>, std::sync::Condvar) =
    (std::sync::Mutex::new(0), std::sync::Condvar::new());

/// Whether the Mac keeps Iris out of this app now, though it read there a moment ago: a yes that
/// lasted until tomorrow has run out (`app_access`). Keys sent there go nowhere, and nothing says so.
pub fn shut_out(pid: i32) -> bool {
    #[cfg(target_os = "macos")]
    return mac::kept_out(pid);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = pid;
        false
    }
}

/// Only Windows' old console window does (`terminals`).
#[cfg(not(windows))]
pub fn keeps_the_keyboard(_: &Captured) -> bool {
    false
}

/// Guards the clipboard while Replace owns it; dropping releases waiting `copy_selection`s.
pub struct ReplaceBorrow;

#[cfg(any(target_os = "macos", windows))]
impl Drop for ReplaceBorrow {
    fn drop(&mut self) {
        let (lock, cvar) = &REPLACE_BORROW;
        let mut count = lock.lock().unwrap();
        *count = count.saturating_sub(1);
        if *count == 0 {
            cvar.notify_all();
        }
    }
}

#[cfg(any(target_os = "macos", windows))]
fn wait_for_copy_restore() {
    let (lock, cvar) = &COPY_RESTORE;
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(500);
    let mut count = lock.lock().unwrap();
    while *count > 0 {
        let Some(remaining) = deadline.checked_duration_since(std::time::Instant::now()) else { break };
        let (next, timeout) = cvar.wait_timeout(count, remaining).unwrap();
        count = next;
        if timeout.timed_out() {
            break;
        }
    }
}

/// Cancels any pending late-copy watchdog and marks the clipboard as borrowed by Replace.
pub fn begin_replace_borrow() -> ReplaceBorrow {
    #[cfg(any(target_os = "macos", windows))]
    {
        // Let any async post-copy clipboard restore finish first so `Clipboard::take` saves
        // the user's real original clipboard instead of our transient copied selection.
        wait_for_copy_restore();
        LATE_COPY_GEN.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        *REPLACE_BORROW.0.lock().unwrap() += 1;
    }
    ReplaceBorrow
}

#[cfg(any(target_os = "macos", windows))]
fn wait_for_replace_borrow() {
    wait_for_copy_restore();
    let (lock, cvar) = &REPLACE_BORROW;
    // Covers `paste::start_replace`'s worst-case hold (the keyboard handed back, focus wait, select-all,
    // the box watched, 450ms restore).
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(3_000);
    let mut count = lock.lock().unwrap();
    while *count > 0 {
        let Some(remaining) = deadline.checked_duration_since(std::time::Instant::now()) else { break };
        let (next, timeout) = cvar.wait_timeout(count, remaining).unwrap();
        count = next;
        if timeout.timed_out() {
            break;
        }
    }
}

/// Adaptive polling schedule for `copy_selection_with`: fast initial checks (4, 6, 10, 15 ms)
/// catch typical 3–8 ms copy completions without burning a flat 20 ms minimum, then 20 ms up to
/// `max_ms`.
fn copy_poll_schedule(max_ms: u64) -> Vec<u64> {
    const FAST: [u64; 4] = [4, 6, 10, 15];
    let mut out = Vec::with_capacity(24);
    let mut elapsed = 0u64;
    for d in FAST {
        if elapsed >= max_ms {
            break;
        }
        let step = (max_ms - elapsed).min(d);
        out.push(step);
        elapsed += step;
    }
    while elapsed < max_ms {
        let step = (max_ms - elapsed).min(20);
        out.push(step);
        elapsed += step;
    }
    out
}

#[cfg(any(target_os = "macos", windows))]
struct CopyRestoreGuard;

#[cfg(any(target_os = "macos", windows))]
impl Drop for CopyRestoreGuard {
    fn drop(&mut self) {
        let (lock, cvar) = &COPY_RESTORE;
        let mut c = lock.lock().unwrap();
        *c = c.saturating_sub(1);
        if *c == 0 {
            cvar.notify_all();
        }
    }
}

/// Shared copy-selection fallback (`copy`: ⌘C on macOS, Ctrl+C on Windows): saves the clipboard,
/// polls adaptively up to `max_ms` for a change, returns `copied` immediately while restoring
/// the user's clipboard asynchronously off the critical path, and keeps watching for 1 s if the
/// app answers late. With the words comes what the app wrote for itself (`copy_notes`).
#[cfg(any(target_os = "macos", windows))]
fn copy_selection_with(
    expected_pid: i32,
    max_ms: u64,
    #[cfg(target_os = "macos")] copy: fn(),
    #[cfg(windows)] copy: win::CopyKey,
    clean: fn(String) -> String,
) -> Result<(String, String), Nothing> {
    wait_for_replace_borrow();
    let generation = LATE_COPY_GEN.fetch_add(1, std::sync::atomic::Ordering::AcqRel) + 1;
    if !has_keyboard(expected_pid) {
        return Err(Nothing::OtherApp);
    }
    #[cfg(windows)]
    let (mut saved, before) = win::SelectionCopy::start(expected_pid, generation, copy)?;
    #[cfg(windows)]
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(max_ms + 1000);
    #[cfg(target_os = "macos")]
    let (saved, before) = {
        let saved = Clipboard::take();
        let before = clipboard_count();
        copy();
        (saved, before)
    };
    // Check immediately once (0 ms) before sleeping so synchronous native `WM_COPY` completes
    // without even the first 4 ms poll delay, then poll adaptively up to `max_ms`.
    for delay_ms in std::iter::once(0u64).chain(copy_poll_schedule(max_ms)) {
        if delay_ms > 0 {
            std::thread::sleep(std::time::Duration::from_millis(delay_ms));
        }
        #[cfg(windows)]
        if saved.input.interrupted() {
            return Err(Nothing::NothingCopied);
        }
        let now_count = clipboard_count();
        if now_count != before {
            // Windows counts every form an app writes, so this may be the middle of it: the words not
            // there yet, and a count that won't be the last, by which the person's clipboard would
            // never be put back. Read again until it holds still. Zed's note comes last on a Mac, and
            // decides something (`terminals::copied`): it's waited for too.
            let read = || clipboard_string().map(|text| (clean(text), copy_notes()));
            let (mut now_count, mut copied) = (now_count, read());
            let zed = terminals::is_zed(bundle_id_of(expected_pid).as_deref());
            for ms in [4, 8, 12, 16] {
                let whole = copied.as_ref().is_some_and(|(_, note)| !zed || !note.is_empty());
                if whole && clipboard_count() == now_count {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(ms));
                now_count = clipboard_count();
                copied = read().or(copied);
            }
            #[cfg(windows)]
            if copied.is_none() {
                // The editor can still be holding the clipboard open. Keep
                // watching for the end of its write under the same deadline.
                break;
            }
            #[cfg(windows)]
            if !saved.is_reply(now_count, false) {
                return Err(Nothing::NothingCopied);
            }
            let still_focused = has_keyboard(expected_pid);
            // Restore the user's clipboard off the capture -> brain::check critical path;
            // `COPY_RESTORE` synchronizes with any immediate follow-up Replace or copy.
            *COPY_RESTORE.0.lock().unwrap() += 1;
            let guard = CopyRestoreGuard;
            std::thread::spawn(move || {
                let _guard = guard;
                if LATE_COPY_GEN.load(std::sync::atomic::Ordering::Acquire) == generation
                    && clipboard_count() == now_count
                {
                    #[cfg(windows)]
                    saved.restore(now_count);
                    #[cfg(target_os = "macos")]
                    saved.restore();
                }
            });
            // Abort if another app took focus during copy so we never misattribute its text.
            return still_focused.then_some(copied).flatten().ok_or(Nothing::NothingCopied);
        }
    }
    // An app answering copy after Iris stopped waiting would leave the selection on the
    // clipboard: keep looking for a second more, and put the clipboard back if it does.
    std::thread::spawn(move || {
        for _ in 0..50 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            if LATE_COPY_GEN.load(std::sync::atomic::Ordering::Acquire) != generation {
                return;
            }
            #[cfg(windows)]
            if std::time::Instant::now() >= deadline || saved.input.interrupted() {
                return;
            }
            let count = clipboard_count();
            if count != before {
                #[cfg(windows)]
                if !saved.restore_late(count) { continue; }
                #[cfg(target_os = "macos")]
                saved.restore();
                return;
            }
        }
    });
    Err(Nothing::NothingCopied)
}

/// The box's own copy of what's selected in it, formatting and all, for a Replace to change
/// only its words. The clipboard is already Iris's to use (`begin_replace_borrow`, and the
/// person's kept), and what the app writes there is replaced a moment later. `None` when the app
/// hasn't answered in 400 ms: it may still, so the paste after it has to be watched
/// (`clipboard_changed_within`).
pub fn rich_copy(pid: i32) -> Option<crate::rich::Rich> {
    // Ctrl+C stops the program running in a Windows console, and there's no formatting there.
    #[cfg(windows)]
    if console_in_front() {
        return Some(Default::default());
    }
    let before = clipboard_count();
    copy_shortcut();
    if !clipboard_changed_within(before, 400) {
        return None;
    }
    // Some apps write their forms one after another: read once two looks find the same.
    let mut rich = read_rich();
    for _ in 0..6 {
        std::thread::sleep(std::time::Duration::from_millis(4));
        let now = read_rich();
        if now == rich {
            break;
        }
        rich = now;
    }
    Some(if has_keyboard(pid) { rich } else { Default::default() })
}

/// Chromium's note: its header and lengths come out as odd characters, the words in it whole.
#[cfg(any(target_os = "macos", windows, test))]
fn wide(bytes: &[u8]) -> String {
    String::from_utf16_lossy(&bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect::<Vec<_>>())
}

/// Whether what a box reads as is only its label: Chromium gives a box with nothing in it its label
/// to read, though its value is empty. VS Code's editor is such a box on Windows, whatever is in it,
/// until a screen reader turns its own mode on: its label says it's "not accessible at this time".
#[cfg(any(windows, test))]
fn only_its_label(text: &str, label: &str, value: &str) -> bool {
    value.is_empty() && !label.is_empty() && text.trim() == label.trim()
}

/// Whether the app's last copy is of a whole line, which some make when nothing is selected.
pub fn copied_a_line(c: &Captured) -> bool {
    matches!(terminals::copied(c.bundle_id.as_deref(), &copy_notes()), Copied::Line)
}

/// Whether anything is written to the clipboard after `count` within `max_ms`.
pub fn clipboard_changed_within(count: isize, max_ms: u64) -> bool {
    std::iter::once(0u64).chain(copy_poll_schedule(max_ms)).any(|delay_ms| {
        std::thread::sleep(std::time::Duration::from_millis(delay_ms));
        clipboard_count() != count
    })
}

/// Windows: which kind of menu has the keyboard instead of a box.
#[cfg(any(windows, test))]
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Menu {
    /// The menu bar itself (File, Edit…), nothing opened: where a lone Alt puts the keyboard,
    /// and where Windows 11 Notepad puts it when Alt comes up before Ctrl after Ctrl+Alt+G.
    /// Iris takes the keyboard back to the box from here.
    Bar,
    /// Something in a menu that's open: the person is choosing, and it's left alone.
    Open,
}

/// The menu a control of UI Automation type `kind` is, if it is one; `parent_kind` looks up
/// its parent's type (asked only for a menu item, which is in the bar or in an open menu).
#[cfg(any(windows, test))]
pub(crate) fn menu_kind(kind: i32, parent_kind: impl FnOnce() -> Option<i32>) -> Option<Menu> {
    const MENU: i32 = 50009;
    const MENU_BAR: i32 = 50010;
    const MENU_ITEM: i32 = 50011;
    match kind {
        MENU_BAR => Some(Menu::Bar),
        MENU_ITEM if parent_kind() == Some(MENU_BAR) => Some(Menu::Bar),
        MENU | MENU_ITEM => Some(Menu::Open),
        _ => None,
    }
}

#[cfg(target_os = "macos")]
pub use mac::*;

#[cfg(windows)]
#[path = "textbridge_win.rs"]
mod win;
#[cfg(windows)]
pub use win::*;

#[cfg(not(any(target_os = "macos", windows)))]
pub use other::*;

#[cfg(not(any(target_os = "macos", windows)))]
mod other {
    use super::*;
    /// What was read. (Windows reads through UI Automation: still to come.)
    #[derive(Clone)]
    pub struct Captured {
        pub pid: i32,
        pub app_name: Option<String>,
        pub bundle_id: Option<String>,
        pub text: String,
        pub scope: Scope,
        pub field_frame: Option<[f64; 4]>,
        pub can_replace: bool,
        pub own: bool,
    }
    pub fn is_trusted() -> bool { false }
    pub fn request_trust() {}
    pub fn focused_app() -> Option<i32> { None }
    pub fn focused_app_fast() -> Option<i32> { None }
    pub fn bundle_id_of(_pid: i32) -> Option<String> { None }
    pub fn capture(_pid: i32) -> Result<Captured, CaptureError> { Err(CaptureError::NothingToCheck(Nothing::NoText)) }
    pub fn capture_checked(_pid: i32, _explicit_target: bool, _excluded: &[String]) -> Result<Captured, CaptureError> { Err(CaptureError::NothingToCheck(Nothing::NoText)) }
    pub fn still_holds(_c: &Captured) -> Result<(), LeftWhy> { Err(LeftWhy::NoAnswer) }
    pub fn still_in_front(_c: &Captured) -> bool { false }
    impl Captured {
        pub fn element_known(&self) -> bool { false }
    }
    pub fn current_text(_c: &Captured) -> Option<String> { None }
    pub fn holds_source(_c: &Captured) -> bool { false }
    pub fn now_in(_c: &Captured) -> crate::still_same::Now { Default::default() }
    pub fn write_for_test(_c: &Captured, _text: &str) -> bool { false }
    pub struct Clipboard;
    impl Clipboard {
        pub fn take() -> Clipboard { Clipboard }
        pub fn restore(&self) {}
    }
    pub struct ReplaceBorrow;
    pub fn begin_replace_borrow() -> ReplaceBorrow { ReplaceBorrow }
    pub fn put_on_clipboard(_text: &str, _transient: bool) -> Option<isize> { None }
    pub fn clipboard_count() -> isize { 0 }
    pub fn clipboard_is_empty() -> bool { false }
    pub fn activate(_pid: i32) {}
    pub fn has_keyboard(_pid: i32) -> bool { false }
    pub fn select_all_and_paste(_there: impl Fn() -> bool, _whole: bool) -> bool { false }
    pub fn select_all(_there: impl Fn() -> bool) -> bool { false }
    pub struct Stood;
    pub fn stands(_c: &Captured) -> Option<Stood> { None }
    pub fn unselect(_c: &Captured, _stood: Option<Stood>, _there: impl Fn() -> bool) {}
    pub fn somebody_over(_c: &Captured) -> bool { false }
    pub fn read_rich() -> crate::rich::Rich { Default::default() }
    pub fn put_rich_on_clipboard(_text: &str, _rich: Option<&crate::rich::Rich>, _transient: bool) -> Option<isize> { None }
    pub fn copy_shortcut() {}
    pub fn closing_key_down(_button: Option<u16>) -> bool { false }
    pub fn pressing_key_down() -> bool { false }
    pub fn clipboard_string() -> Option<String> { None }
    pub fn copy_notes() -> String { String::new() }
}

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use std::ffi::c_void;

    use accessibility_sys::*;
    use core_foundation::base::{CFRelease, CFRetain, CFType, CFTypeRef, TCFType};
    use core_foundation::boolean::CFBoolean;
    use core_foundation::dictionary::CFDictionary;
    use core_foundation::string::CFString;
    use objc2::rc::{Retained, autoreleasepool};
    use objc2_app_kit::{NSApplicationActivationOptions, NSApplicationActivationPolicy, NSPasteboard, NSPasteboardItem, NSRunningApplication, NSWorkspace};
    use objc2_foundation::{NSArray, NSData, NSString};

    /// How long one Accessibility call may block before giving up on that app (a hung app
    /// would otherwise stall Iris for seconds).
    const AX_TIMEOUT: f32 = 0.25;

    /// Whether `pid` is this very Iris: never to be asked anything through Accessibility.
    pub(super) fn is_iris(pid: Option<i32>) -> bool {
        pid == Some(std::process::id() as i32)
    }

    /// An Accessibility element, retained.
    pub struct Element(AXUIElementRef);

    impl Element {
        unsafe fn retain(r: AXUIElementRef) -> Element {
            unsafe { CFRetain(r as CFTypeRef) };
            Element(r)
        }
        /// `None` for Iris itself. macOS answers an app's questions about itself on the thread that
        /// asked: a read in the background looked straight into Iris's own window while the main
        /// thread closed it, and now and then Iris crashed on a panel that was already gone.
        pub(super) fn app(pid: i32) -> Option<Element> {
            if is_iris(Some(pid)) {
                return None;
            }
            let e = Element(unsafe { AXUIElementCreateApplication(pid) });
            unsafe { AXUIElementSetMessagingTimeout(e.0, AX_TIMEOUT) };
            Some(e)
        }
        fn system_wide() -> Element {
            let e = Element(unsafe { AXUIElementCreateSystemWide() });
            unsafe { AXUIElementSetMessagingTimeout(e.0, AX_TIMEOUT) };
            e
        }
        fn attr(&self, name: &str) -> Option<CFType> {
            let mut value: CFTypeRef = std::ptr::null();
            let key = CFString::new(name);
            let err = unsafe { AXUIElementCopyAttributeValue(self.0, key.as_concrete_TypeRef(), &mut value) };
            (err == kAXErrorSuccess && !value.is_null()).then(|| unsafe { CFType::wrap_under_create_rule(value) })
        }
        /// Fetches multiple attributes in ONE synchronous Mach AX IPC round-trip using
        /// `AXUIElementCopyMultipleAttributeValues` (falling back to single calls only if the
        /// target app rejects the multi-attribute request).
        fn attrs_batch(&self, names: &[&str]) -> Vec<Option<CFType>> {
            let cf_names: Vec<CFString> = names.iter().map(|n| CFString::new(n)).collect();
            let arr = core_foundation::array::CFArray::from_CFTypes(&cf_names);
            let mut values_ref: core_foundation::array::CFArrayRef = std::ptr::null();
            let err = unsafe {
                AXUIElementCopyMultipleAttributeValues(
                    self.0,
                    arr.as_concrete_TypeRef(),
                    0, // Do NOT stop on missing/unsupported attribute; errors arrive as kAXValueTypeAXError.
                    &mut values_ref,
                )
            };
            if err != kAXErrorSuccess || values_ref.is_null() {
                return names.iter().map(|n| self.attr(n)).collect();
            }
            let values: core_foundation::array::CFArray = unsafe { TCFType::wrap_under_create_rule(values_ref) };
            if values.len() as usize != names.len() {
                return names.iter().map(|n| self.attr(n)).collect();
            }
            let ax_val_tid = unsafe { AXValueGetTypeID() };
            let null_tid = unsafe { core_foundation::base::CFNullGetTypeID() };
            values
                .iter()
                .map(|ptr| {
                    let r = *ptr as CFTypeRef;
                    if r.is_null() {
                        return None;
                    }
                    let tid = unsafe { core_foundation::base::CFGetTypeID(r) };
                    if tid == null_tid {
                        return None;
                    }
                    if tid == ax_val_tid && unsafe { AXValueGetType(r as AXValueRef) } == kAXValueTypeAXError {
                        return None;
                    }
                    Some(unsafe { CFType::wrap_under_get_rule(r) })
                })
                .collect()
        }
        /// The Mac refuses to show Iris this app at all.
        fn refused(&self) -> bool {
            let mut value: CFTypeRef = std::ptr::null();
            let key = CFString::new("AXRole");
            let err = unsafe { AXUIElementCopyAttributeValue(self.0, key.as_concrete_TypeRef(), &mut value) };
            if !value.is_null() {
                unsafe { CFRelease(value) };
            }
            err == kAXErrorAPIDisabled
        }
        fn element(&self, name: &str) -> Option<Element> {
            let v = self.attr(name)?;
            (v.type_of() == unsafe { AXUIElementGetTypeID() }).then(|| unsafe { Element::retain(v.as_CFTypeRef() as AXUIElementRef) })
        }
        /// What the app answers about `arg` (a range, a place in the text).
        fn attr_for(&self, name: &str, arg: &CFType) -> Option<CFType> {
            let mut value: CFTypeRef = std::ptr::null();
            let key = CFString::new(name);
            let err = unsafe { AXUIElementCopyParameterizedAttributeValue(self.0, key.as_concrete_TypeRef(), arg.as_CFTypeRef(), &mut value) };
            (err == kAXErrorSuccess && !value.is_null()).then(|| unsafe { CFType::wrap_under_create_rule(value) })
        }
        fn string(&self, name: &str) -> Option<String> {
            self.attr(name)?.downcast::<CFString>().map(|s| s.to_string())
        }
        fn set(&self, name: &str, value: &CFType) -> bool {
            let key = CFString::new(name);
            unsafe { AXUIElementSetAttributeValue(self.0, key.as_concrete_TypeRef(), value.as_CFTypeRef()) == kAXErrorSuccess }
        }
        fn settable(&self, name: &str) -> bool {
            let key = CFString::new(name);
            let mut ok: u8 = 0;
            unsafe { AXUIElementIsAttributeSettable(self.0, key.as_concrete_TypeRef(), &mut ok) == kAXErrorSuccess && ok != 0 }
        }
        fn pid(&self) -> Option<i32> {
            let mut pid = 0;
            (unsafe { AXUIElementGetPid(self.0, &mut pid) } == kAXErrorSuccess && pid > 0).then_some(pid)
        }
        fn role(&self) -> String {
            self.string("AXRole").unwrap_or_default()
        }
        fn children(&self) -> Vec<Element> {
            let Some(v) = self.attr("AXChildren") else { return vec![] };
            let Some(arr) = v.downcast::<core_foundation::array::CFArray>() else { return vec![] };
            arr.iter().filter_map(|item| {
                let r = *item as CFTypeRef;
                (unsafe { core_foundation::base::CFGetTypeID(r) } == unsafe { AXUIElementGetTypeID() }).then(|| unsafe { Element::retain(r as AXUIElementRef) })
            }).collect()
        }
        fn same(&self, other: &Element) -> bool {
            unsafe { core_foundation::base::CFEqual(self.0 as CFTypeRef, other.0 as CFTypeRef) != 0 }
        }
    }

    impl Clone for Element {
        fn clone(&self) -> Self {
            unsafe { Element::retain(self.0) }
        }
    }

    impl Drop for Element {
        fn drop(&mut self) {
            unsafe { CFRelease(self.0 as CFTypeRef) };
        }
    }

    // Accessibility elements are Core Foundation objects, safe to use from any thread.
    unsafe impl Send for Element {}
    unsafe impl Sync for Element {}

    /// What was read.
    #[derive(Clone)]
    pub struct Captured {
        pub pid: i32,
        pub app_name: Option<String>,
        pub bundle_id: Option<String>,
        pub element: Option<Element>,
        pub text: String,
        pub scope: Scope,
        /// Where the bud stands and notes appear, in screen points from the top left: the box,
        /// or the selected words when the "box" is a whole page. None: at the pointer.
        pub field_frame: Option<[f64; 4]>,
        /// False when the text can't be edited (selected in a page): Copy instead of Replace.
        pub can_replace: bool,
        /// Iris's own box (setup's practice box): read and written directly, never through
        /// Accessibility or the clipboard.
        pub own: bool,
        /// The app Accessibility named as the one with the keyboard when Iris began to read. Not always
        /// `pid`: a box can live in another app than the one that's named.
        pub named: Option<i32>,
    }

    pub fn is_trusted() -> bool {
        unsafe { AXIsProcessTrusted() }
    }

    /// Whether Iris is allowed in every app, on a Mac that asks app by app. The question and its
    /// answer are looked up by name, since older Macs don't have them; `None` when they're missing.
    pub fn trusted_everywhere() -> Option<bool> {
        unsafe extern "C" {
            fn dlsym(handle: *mut c_void, name: *const std::ffi::c_char) -> *mut c_void;
        }
        const RTLD_DEFAULT: *mut c_void = -2isize as *mut c_void;
        // A framework's exported CFString: the symbol is the address of the pointer to it.
        let named = |name: &std::ffi::CStr| unsafe {
            let at = dlsym(RTLD_DEFAULT, name.as_ptr()) as *const CFTypeRef;
            (!at.is_null() && !(*at).is_null()).then(|| CFType::wrap_under_get_rule(*at))
        };
        let key = named(c"kAXTrustedCheckOptionTargetBundleIdentifier")?;
        let every = named(c"kAXTrustedCheckTargetAllApplications")?;
        let options = CFDictionary::from_CFType_pairs(&[(key, every)]);
        Some(unsafe { AXIsProcessTrustedWithOptions(options.as_concrete_TypeRef() as _) })
    }

    /// The Mac keeps Iris out of this app, though it lets Iris into others. An app can refuse for
    /// reasons of its own, so never when Iris is allowed in every app.
    pub(super) fn kept_out(pid: i32) -> bool {
        crate::app_access::asks()
            && (crate::app_access::pretend_closed() || (Element::app(pid).is_some_and(|a| a.refused()) && crate::app_access::only_some()))
    }

    /// The Mac's own question about an app is on the screen. It comes up a moment after Iris is
    /// refused, so this looks for a little while. Call it off the main thread.
    pub fn mac_is_asking(wait_ms: u64) -> Option<[f64; 4]> {
        if under_test() {
            let (x, y) = crate::app_access::pretend_asking().then(crate::test_display).flatten()?;
            return Some([x + 830.0, y + 200.0, 260.0, 314.0]);
        }
        for _ in 0..wait_ms / 50 {
            let up = crate::host_level::on_screen().into_iter()
                .find(|w| w.bounds[3] > 100.0 && bundle_id_of(w.owner).as_deref() == Some(crate::app_access::mac::ASKER_BUNDLE));
            if let Some(w) = up {
                return Some(w.bounds);
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        None
    }

    impl Captured {
        /// Whether the box can be read again (text copied out of an app that hides it can't).
        pub fn element_known(&self) -> bool {
            self.element.is_some()
        }
    }

    /// Asks macOS to show its Accessibility prompt for Iris.
    pub fn request_trust() {
        let key = unsafe { CFString::wrap_under_get_rule(kAXTrustedCheckOptionPrompt) };
        let options = CFDictionary::from_CFType_pairs(&[(key.as_CFType(), CFBoolean::true_value().as_CFType())]);
        unsafe { AXIsProcessTrustedWithOptions(options.as_concrete_TypeRef() as _) };
    }

    fn running(pid: i32) -> Option<Retained<NSRunningApplication>> {
        NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
    }

    /// An app's name as people know it, and its bundle ID.
    pub fn app_info(pid: i32) -> (Option<String>, Option<String>) {
        if let Some((bundle, name)) = crate::driven::box_app() {
            return (Some(name), Some(bundle));
        }
        autoreleasepool(|_| {
            let Some(app) = running(pid) else { return (None, None) };
            let name = (app.activationPolicy() == NSApplicationActivationPolicy::Regular)
                .then(|| app.localizedName().map(|n| n.to_string())).flatten().filter(|n| !n.is_empty());
            (name, app.bundleIdentifier().map(|b| b.to_string()))
        })
    }

    /// Bundle ID only for `pid` (lightweight lookup for prewarm/exclusion checks).
    pub fn bundle_id_of(pid: i32) -> Option<String> {
        autoreleasepool(|_| running(pid)?.bundleIdentifier().map(|b| b.to_string()))
    }

    fn can_own_text_box(pid: i32) -> bool {
        let Some(app) = running(pid) else { return false };
        app.bundleIdentifier().map(|b| b.to_string()).as_deref() != Some("com.apple.loginwindow")
            && app.activationPolicy() != NSApplicationActivationPolicy::Prohibited
    }

    /// The app with keyboard focus, as Accessibility sees it.
    fn focused_application_pid() -> Option<i32> {
        Element::system_wide().element("AXFocusedApplication")?.pid()
    }

    /// Fast main-thread app resolution with ZERO synchronous AX IPC (checks NSWorkspace only).
    /// Non-activating overlays (e.g. 1Password Quick Access, Raycast) are still resolved off the
    /// main thread inside `capture_checked` before touching any text or clipboard.
    pub fn focused_app_fast() -> Option<i32> {
        autoreleasepool(|_| {
            let ws = NSWorkspace::sharedWorkspace();
            ws.frontmostApplication()
                .map(|a| a.processIdentifier())
                .filter(|p| can_own_text_box(*p))
                .or_else(|| {
                    ws.menuBarOwningApplication()
                        .map(|a| a.processIdentifier())
                        .filter(|p| can_own_text_box(*p))
                })
        })
    }

    /// The app whose text box you're in: the one Accessibility says has the keyboard, else the
    /// menu bar's owner, else the frontmost app; never loginwindow or a background helper.
    /// Evaluates lazily so `NSWorkspace` isn't queried when `AXFocusedApplication` already succeeds.
    pub fn focused_app() -> Option<i32> {
        autoreleasepool(|_| {
            focused_application_pid()
                .filter(|p| can_own_text_box(*p))
                .or_else(|| {
                    let ws = NSWorkspace::sharedWorkspace();
                    ws.menuBarOwningApplication()
                        .map(|a| a.processIdentifier())
                        .filter(|p| can_own_text_box(*p))
                        .or_else(|| {
                            ws.frontmostApplication()
                                .map(|a| a.processIdentifier())
                                .filter(|p| can_own_text_box(*p))
                        })
                })
        })
    }

    /// Apps already asked to build their Electron/Chromium tree.
    static ELECTRON: std::sync::Mutex<Vec<i32>> = std::sync::Mutex::new(Vec::new());
    /// Cached result of `draws_pages_like_chrome` disk walk keyed by app bundle path.
    static CHROME_LIKE_CACHE: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, bool>>> =
        std::sync::LazyLock::new(Default::default);

    #[derive(Default)]
    pub(super) struct Read {
        pub(super) element: Option<Element>,
        role: String,
        pub(super) text: Option<String>,
        scope: Option<Scope>,
        frame: Option<[f64; 4]>,
        pub(super) editable: bool,
        secure: bool,
        owner: Option<i32>,
        /// The box's classes, when it's in a page.
        classes: String,
        /// What the app calls the box.
        name: String,
    }

    /// Reads the text box you're in, in the app `pid`. Accessibility calls are synchronous
    /// calls into the other app: call it off the main thread.
    #[allow(dead_code)]
    pub fn capture(pid: i32) -> Result<Captured, CaptureError> {
        capture_checked(pid, true, &[])
    }

    /// Background capture entry point: resolves `AXFocusedApplication` off the main thread when
    /// `!explicit_target`, refuses `excluded` bundle IDs before touching any text or clipboard,
    /// and warms the app icon asynchronously.
    pub fn capture_checked(pid: i32, explicit_target: bool, excluded: &[String]) -> Result<Captured, CaptureError> {
        autoreleasepool(|_| capture_inner(pid, explicit_target, excluded))
    }

    fn capture_inner(mut pid: i32, explicit_target: bool, excluded: &[String]) -> Result<Captured, CaptureError> {
        if !is_trusted() {
            return Err(CaptureError::NotTrusted);
        }
        // Resolve non-activating focused overlays (e.g., 1Password Quick Access, Raycast) off the
        // main thread and refuse excluded apps before reading any AX text or touching the clipboard.
        if !explicit_target && !under_test() {
            if let Some(ax_pid) = focused_application_pid().filter(|p| can_own_text_box(*p))
                && ax_pid != pid
            {
                pid = ax_pid;
                let (app_name, bundle_id) = app_info(pid);
                if bundle_id.as_deref().is_some_and(|b| excluded.iter().any(|e| e == b)) {
                    return Err(CaptureError::Excluded { pid, app_name, bundle_id });
                }
            }
        }
        let named = if explicit_target && !under_test() { focused_application_pid() } else { Some(pid) };
        super::READ_IN.store(pid, std::sync::atomic::Ordering::SeqCst);
        // Before anything is read or copied: from an app the Mac keeps Iris out of, both come back
        // empty, which would look like there was nothing to read.
        if kept_out(pid) {
            return Err(CaptureError::NotAllowedHere { pid, app_name: app_info(pid).0, asking: mac_is_asking(600) });
        }
        let first = {
            let mut seen = ELECTRON.lock().unwrap();
            // Prune terminated processes so a recycled PID is treated as a new app.
            seen.retain(|p| running(*p).is_some_and(|a| !a.isTerminated()));
            !seen.contains(&pid)
        };
        let (read, mark_seen) = read_focused(pid, first);
        if first && mark_seen {
            let mut seen = ELECTRON.lock().unwrap();
            if !seen.contains(&pid) {
                seen.push(pid);
            }
        }
        if read.secure {
            return Err(CaptureError::SecureField);
        }
        // The box itself says which app it lives in: the one a Replace must paste into.
        if let Some(owner) = read.owner.filter(|o| *o != pid) {
            if under_test() {
                return Err(CaptureError::NothingToCheck(Nothing::OtherApp));
            }
            if can_own_text_box(owner) {
                pid = owner;
                super::READ_IN.store(pid, std::sync::atomic::Ordering::SeqCst);
            }
        }
        let (app_name, bundle_id) = app_info(pid);
        if bundle_id.as_deref().is_some_and(|b| excluded.iter().any(|e| e == b)) {
            return Err(CaptureError::Excluded { pid, app_name, bundle_id });
        }
        if let Some(ref b) = bundle_id {
            crate::warm_app_icon(b.clone());
        }
        let resolve_frame = || {
            read.frame.or_else(|| {
                let el = read.element.as_ref()?;
                selection_bounds(el)
                    .or_else(|| web_area_containing(el).and_then(|w| selection_bounds(&w)))
                    .or_else(|| web_areas_under(el).iter().find_map(selection_bounds))
            })
        };
        // In a terminal only what's selected, and never to be pasted back (`terminals`).
        let judged = terminals::app_to_judge(bundle_id.as_deref());
        let terminal = terminals::terminal(judged, "", &read.classes).or_else(|| terminals::in_jetbrains(judged, &read.role, &read.name));
        let take = terminal.map(|t| terminals::take(t, read.scope));
        let says_where = is_settled_web_role(&read.role) && read.role != "AXWebArea";
        let can_replace = read.editable && terminal.is_none() && !terminals::may_be_in_one(judged, says_where);
        if take == Some(Take::Nothing) {
            return Err(CaptureError::NothingToCheck(Nothing::Terminal));
        }
        let tidy = |text: String| if terminal.is_some() { terminals::selected(text) } else { text };
        if let Some(text) = read.text.clone().filter(|_| take != Some(Take::Copy)).map(tidy) {
            let frame = resolve_frame();
            return Ok(Captured { pid, app_name, bundle_id, element: read.element, text, scope: read.scope.unwrap_or(Scope::WholeField), field_frame: frame, can_replace, own: false, named });
        }
        // Copying borrows the clipboard and presses ⌘C: never under test.
        if under_test() {
            return Err(CaptureError::NothingToCheck(Nothing::NoText));
        }
        let Some((copied, notes)) = copy_selection(pid).filter(|c| !c.0.trim().is_empty()) else {
            return Err(CaptureError::NothingToCheck(Nothing::NothingCopied));
        };
        let (text, can_replace) = match terminals::copied(bundle_id.as_deref(), &notes) {
            Copied::Line => return Err(CaptureError::NothingToCheck(Nothing::WholeLine)),
            Copied::InTerminal => (terminals::selected(copied), false),
            Copied::Selection => (tidy(copied), can_replace),
        };
        let frame = resolve_frame();
        Ok(Captured { pid, app_name, bundle_id, element: None, text, scope: Scope::Selection, field_frame: frame, can_replace, own: false, named })
    }

    pub(super) fn is_known_chromium_bundle(id: &str) -> bool {
        const KNOWN: [&str; 8] = [
            "com.google.Chrome",
            "com.brave.Browser",
            "com.microsoft.edgemac",
            "company.thebrowser.Browser",
            "com.vivaldi.Vivaldi",
            "com.operasoftware.Opera",
            "org.chromium.Chromium",
            // New Teams draws its pages with an embedded Edge WebView2, so it wants the
            // screen-reader tree like Edge does, not Electron's `AXManualAccessibility`.
            "com.microsoft.teams2",
        ];
        KNOWN.iter().any(|k| id == *k || id.starts_with(&format!("{k}.")))
    }

    /// True when the AX tree has materialized a real non-root element (e.g. `AXWebArea`,
    /// `AXGroup`, `AXStaticText`) rather than an uninitialized app/window stub.
    fn is_settled_web_role(role: &str) -> bool {
        !role.is_empty() && !matches!(role, "AXApplication" | "AXWindow" | "AXUnknown")
    }

    /// What a page that gives no text box shows instead.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) enum Shows {
        /// Nothing that says whether a box is still to come.
        Nothing,
        /// Words selected on the page itself, outside any box.
        SelectedWords,
        /// A PDF filling the page. Safari never says what has focus there.
        Pdf,
    }

    /// A page that was asleep hasn't got to its text box yet: nothing has focus, or the page itself
    /// does, with nothing selected in it. A page that `shows` where the person is has no box to come:
    /// waiting on would only keep them from the copy that reads it.
    pub(super) fn still_waking(has_focus: bool, role: &str, has_text: bool, shows: Shows) -> bool {
        if has_focus {
            role == "AXWebArea" && !has_text && shows != Shows::SelectedWords
        } else {
            shows != Shows::Pdf
        }
    }

    /// What's selected on a page, by the words, and the role of what they start in. Only a sure answer
    /// counts: in a box, or in something that didn't say, the box itself may be on its way.
    pub(super) fn selection_shows(words: &str, starts_in: Option<&str>, in_a_box: bool) -> Shows {
        let plain = starts_in.is_some_and(|role| !role.is_empty() && !matches!(role, "AXTextField" | "AXTextArea" | "AXComboBox"));
        if plain && !in_a_box && !words.trim().is_empty() { Shows::SelectedWords } else { Shows::Nothing }
    }

    /// What the page in front shows, when `read` found no text box in it.
    fn page_shows(app: &Element, read: &Read, until: std::time::Instant) -> Shows {
        match &read.element {
            None if shows_a_pdf(app, until) => Shows::Pdf,
            Some(page) if read.role == "AXWebArea" && read.text.is_none() => selected_on(page).unwrap_or(Shows::Nothing),
            _ => Shows::Nothing,
        }
    }

    /// The words selected on `page`, and whether they're in a box.
    fn selected_on(page: &Element) -> Option<Shows> {
        #[link(name = "ApplicationServices", kind = "framework")]
        unsafe extern "C" {
            fn AXTextMarkerRangeGetTypeID() -> core_foundation::base::CFTypeID;
            fn AXTextMarkerRangeCopyStartMarker(range: CFTypeRef) -> CFTypeRef;
        }
        let range = page.attr("AXSelectedTextMarkerRange").filter(|r| r.type_of() == unsafe { AXTextMarkerRangeGetTypeID() })?;
        let words = page.attr_for("AXStringForTextMarkerRange", &range)?.downcast::<CFString>()?.to_string();
        if words.trim().is_empty() {
            return None;
        }
        let start = unsafe { AXTextMarkerRangeCopyStartMarker(range.as_CFTypeRef()) };
        if start.is_null() {
            return None;
        }
        let at = page.attr_for("AXUIElementForTextMarker", &unsafe { CFType::wrap_under_create_rule(start) })?;
        if at.type_of() != unsafe { AXUIElementGetTypeID() } {
            return None;
        }
        let at = unsafe { Element::retain(at.as_CFTypeRef() as AXUIElementRef) };
        unsafe { AXUIElementSetMessagingTimeout(at.0, AX_TIMEOUT) };
        Some(selection_shows(&words, Some(&at.role()), at.attr("AXEditableAncestor").is_some()))
    }

    /// Whether the window in front is a page that is a PDF. Looks only where a page can be (not in the
    /// toolbar or the tabs), and not inside one: a PDF set in a page may have a box beside it. Gives up
    /// at `until`, so an app that hangs is never waited for longer than without it.
    fn shows_a_pdf(app: &Element, until: std::time::Instant) -> bool {
        let Some(window) = app.element("AXFocusedWindow") else { return false };
        unsafe { AXUIElementSetMessagingTimeout(window.0, AX_TIMEOUT) };
        let mut next = window.children();
        for _ in 0..40 {
            let Some(e) = next.pop().filter(|_| std::time::Instant::now() < until) else { return false };
            unsafe { AXUIElementSetMessagingTimeout(e.0, AX_TIMEOUT) };
            if e.string("AXSubrole").as_deref() == Some("AXPDFPluginSubrole") {
                return true;
            }
            if matches!(e.role().as_str(), "AXGroup" | "AXSplitGroup" | "AXTabGroup" | "AXScrollArea") {
                next.extend(e.children());
            }
        }
        false
    }

    /// What there is to know about Iris's own window in front (Settings, the panel) without asking
    /// it: a place text may be pasted into. What's selected in it is copied, as from any app that
    /// hides its text, and where it is comes from the main thread (`own_window_frame`).
    fn own_window() -> Read {
        Read { role: "AXWindow".into(), editable: true, ..Read::default() }
    }

    /// Iris's window that has the keyboard, in screen points from the top left.
    pub fn own_window_frame(mtm: objc2::MainThreadMarker) -> Option<[f64; 4]> {
        let f = objc2_app_kit::NSApplication::sharedApplication(mtm).keyWindow()?.frame();
        let top = crate::primary_screen_height()?;
        Some([f.origin.x, top - (f.origin.y + f.size.height), f.size.width, f.size.height])
    }

    pub(super) fn read_focused(pid: i32, first_time: bool) -> (Read, bool) {
        let Some(app) = Element::app(pid) else { return (own_window(), false) };
        // Always try reading immediately first: native macOS apps (and Electron/Chromium apps
        // whose tree is already built) answer in ~1–5 ms via 1 batched AX IPC.
        let mut read = read_in(&app);
        // A web page in Safari has no focus to tell until something looks, and this was the look. It
        // answers 0.15 to 0.3 s later (seconds on a busy Mac): first with the page itself, then with
        // the box in it. A page that shows there's no box coming isn't waited for. Chromium and Electron
        // are asked their own way, below.
        if read.element.is_none() && !draws_pages_like_chrome(pid) {
            let safari = bundle_id_of(pid).is_some_and(|b| b.starts_with("com.apple.Safari"));
            let until = std::time::Instant::now() + std::time::Duration::from_millis(if safari { 2000 } else { 400 });
            while std::time::Instant::now() < until && still_waking(read.element.is_some(), &read.role, read.text.is_some(), page_shows(&app, &read, until)) {
                std::thread::sleep(std::time::Duration::from_millis(40));
                read = read_in(&app);
            }
        }
        let saw = read.text.is_some() || read.secure;
        if !first_time || saw {
            return (read, saw);
        }
        // A terminal in a page has no text to wait for. The app isn't marked as seen for it: its
        // editor beside it (VS Code) still has to be asked for its text, below.
        let in_terminal = |r: &Read| terminals::in_page(&r.classes);
        if in_terminal(&read) {
            return (read, false);
        }
        let mut enabled = false;
        let known_chrome = bundle_id_of(pid).as_deref().is_some_and(is_known_chromium_bundle);
        // Known Chromium browsers require `AXEnhancedUserInterface` (not `AXManualAccessibility`):
        // skip the 200 ms Electron poll loop and enable the screen-reader tree immediately.
        if !known_chrome && app.set("AXManualAccessibility", &CFBoolean::true_value().as_CFType()) {
            enabled = true;
            // Electron builds its tree only when asked; poll lightly (no frame/BFS during polls).
            const ELECTRON_POLL_MS: [u64; 6] = [15, 20, 25, 30, 40, 50];
            for delay_ms in ELECTRON_POLL_MS {
                std::thread::sleep(std::time::Duration::from_millis(delay_ms));
                let probe = probe_in(&app);
                if probe.text.is_some() || probe.secure || in_terminal(&probe) {
                    let seen = !in_terminal(&probe);
                    return (finalize_probe(probe), seen);
                }
                read = probe;
            }
        }
        // Chromium builds a page's tree only for a screen reader: ask as VoiceOver does, once,
        // only when nothing was read, with exponential backoff and early exit once the AX tree
        // settles on a non-empty web role (e.g. canvas editors like Google Docs/Figma) instead of
        // burning a flat 3,000 ms before falling back to ⌘C.
        if read.text.is_none()
            && !read.secure
            && (known_chrome || draws_pages_like_chrome(pid))
            && ask_for_screen_reader_tree(&app)
        {
            enabled = true;
            const CHROME_POLL_MS: [u64; 10] = [15, 25, 40, 60, 100, 150, 200, 200, 250, 250];
            let mut elapsed_ms = 0u64;
            let mut settled_streak = 0u8;
            let mut last_role = String::new();
            for delay_ms in CHROME_POLL_MS {
                std::thread::sleep(std::time::Duration::from_millis(delay_ms));
                elapsed_ms += delay_ms;
                let probe = probe_in(&app);
                if probe.text.is_some() || probe.secure || in_terminal(&probe) {
                    read = finalize_probe(probe);
                    break;
                }
                if is_settled_web_role(&probe.role) {
                    if probe.role == last_role {
                        settled_streak = settled_streak.saturating_add(1);
                    } else {
                        last_role = probe.role.clone();
                        settled_streak = 1;
                    }
                    // After >=150 ms with 3 consecutive settled non-window/app roles and no text
                    // (and not a text input still populating), the tree is materialized and holds
                    // no AX text (e.g. canvas editor or plain selection): fall through to ⌘C.
                    let is_input_role = matches!(probe.role.as_str(), "AXTextField" | "AXTextArea" | "AXComboBox");
                    if elapsed_ms >= 150 && settled_streak >= 3 && !is_input_role {
                        read = finalize_probe(probe);
                        break;
                    }
                } else {
                    settled_streak = 0;
                    last_role.clear();
                }
                read = probe;
            }
            if read.text.is_none() && !read.secure && read.frame.is_none() && read.element.is_some() {
                read = finalize_probe(read);
            }
        }
        let mark_seen = enabled || read.text.is_some() || read.secure;
        (read, mark_seen)
    }

    fn ask_for_screen_reader_tree(app: &Element) -> bool {
        let is_on = || app.attr("AXEnhancedUserInterface").and_then(|v| v.downcast::<CFBoolean>()).map(bool::from);
        if is_on() != Some(false) {
            return false;
        }
        app.set("AXEnhancedUserInterface", &CFBoolean::true_value().as_CFType());
        is_on() == Some(true)
    }

    /// A Chromium browser or Electron renderer app, by its bundle ID or the page renderer it
    /// ships (disk walk result cached per bundle path).
    fn draws_pages_like_chrome(pid: i32) -> bool {
        let Some(app) = running(pid) else { return false };
        if let Some(id) = app.bundleIdentifier().map(|b| b.to_string())
            && is_known_chromium_bundle(&id)
        {
            return true;
        }
        let Some(url) = app.bundleURL() else { return false };
        let Some(path) = url.path() else { return false };
        let path_str = path.to_string();
        if let Some(&hit) = CHROME_LIKE_CACHE.lock().unwrap().get(&path_str) {
            return hit;
        }
        let frameworks = std::path::Path::new(&path_str).join("Contents/Frameworks");
        fn walk(dir: &std::path::Path, depth: usize) -> bool {
            let Ok(entries) = std::fs::read_dir(dir) else { return false };
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.ends_with("Helper (Renderer).app") {
                    return true;
                }
                if !name.ends_with(".app") && depth < 5 && e.path().is_dir() && walk(&e.path(), depth + 1) {
                    return true;
                }
            }
            false
        }
        let result = walk(&frameworks, 0);
        let mut cache = CHROME_LIKE_CACHE.lock().unwrap();
        if cache.len() >= 128 {
            cache.clear();
        }
        cache.insert(path_str, result);
        result
    }

    /// Editors keep private markers in their text (Slack starts each bullet line with U+E506);
    /// pasted back they show as stray glyphs (`EditorText.removingEditorMarkers`): the private
    /// use areas and U+FFFC go, except U+F8FF (the Apple logo, which people type).
    pub fn clean(s: String) -> String {
        s.chars().filter(|c| {
            let v = *c as u32;
            v == 0xF8FF || !((0xE000..=0xF8FE).contains(&v) || v >= 0xF0000 || v == 0xFFFC)
        }).collect()
    }

    fn cf_str(v: &Option<CFType>) -> Option<String> {
        v.as_ref()?.downcast::<CFString>().map(|s| s.to_string())
    }

    /// The classes a page gives the box, with spaces between.
    fn classes_in(v: &Option<CFType>) -> String {
        let Some(list) = v.as_ref().and_then(|v| v.downcast::<core_foundation::array::CFArray>()) else { return String::new() };
        let names = list.iter().filter_map(|c| {
            let c = unsafe { CFType::wrap_under_get_rule(*c as CFTypeRef) };
            c.downcast::<CFString>().map(|s| s.to_string())
        });
        names.collect::<Vec<_>>().join(" ")
    }

    fn frame_from_attrs(pos: &Option<CFType>, size: &Option<CFType>) -> Option<[f64; 4]> {
        let p: Pt = value_of(pos.as_ref()?, kAXValueTypeCGPoint)?;
        let s: Pt = value_of(size.as_ref()?, kAXValueTypeCGSize)?;
        (s.0 > 0.0 && s.1 > 0.0).then_some([p.0, p.1, s.0, s.1])
    }

    /// Lightweight poll-only read: fetches only role/subrole/text in 1 batched Mach AX IPC,
    /// skipping frame, editable, and expensive `web_areas_under` BFS until text is actually found.
    fn probe_in(app: &Element) -> Read {
        let mut read = Read::default();
        let Some(element) = focused_element(app) else { return read };
        unsafe { AXUIElementSetMessagingTimeout(element.0, AX_TIMEOUT) };
        read.owner = element.pid();
        let attrs = element.attrs_batch(&[
            "AXRole",
            "AXSubrole",
            "AXSelectedText",
            "AXValue",
            "AXPlaceholderValue",
            "AXDOMClassList",
            "AXDescription",
        ]);
        let role = cf_str(&attrs[0]).unwrap_or_default();
        let subrole = cf_str(&attrs[1]);
        read.role = role.clone();
        read.classes = classes_in(&attrs[5]);
        read.name = cf_str(&attrs[6]).unwrap_or_default();
        if role == "AXSecureTextField" || subrole.as_deref() == Some("AXSecureTextField") {
            read.secure = true;
            read.element = Some(element);
            return read;
        }
        if let Some(sel) = cf_str(&attrs[2]).map(clean).filter(|s| !s.trim().is_empty()) {
            read.text = Some(sel);
            read.scope = Some(Scope::Selection);
        } else if let Some(value) = cf_str(&attrs[3]).map(clean).filter(|v| !v.trim().is_empty())
            && Some(&value) != cf_str(&attrs[4]).map(clean).as_ref()
        {
            read.text = Some(value);
            read.scope = Some(Scope::WholeField);
        }
        read.element = Some(element);
        read
    }

    /// Completes frame + editability on a `Read` produced by `probe_in` using 1 batched AX IPC.
    fn finalize_probe(mut read: Read) -> Read {
        if read.secure {
            return read;
        }
        let Some(element) = read.element.as_ref() else { return read };
        let attrs = element.attrs_batch(&["AXPosition", "AXSize", "AXEditableAncestor"]);
        read.frame = frame_from_attrs(&attrs[0], &attrs[1]);
        read.editable = is_editable_from(element, &read.role, attrs[2].is_some());
        read
    }

    /// Full read using ONE batched `AXUIElementCopyMultipleAttributeValues` IPC (replacing 9–12
    /// sequential Mach IPCs). Selection/web-area bounds lookup is deferred until text is captured.
    fn read_in(app: &Element) -> Read {
        let mut read = Read::default();
        let Some(element) = focused_element(app) else { return read };
        unsafe { AXUIElementSetMessagingTimeout(element.0, AX_TIMEOUT) };
        read.owner = element.pid();
        let attrs = element.attrs_batch(&[
            "AXRole",
            "AXSubrole",
            "AXPosition",
            "AXSize",
            "AXSelectedText",
            "AXValue",
            "AXPlaceholderValue",
            "AXEditableAncestor",
            "AXDOMClassList",
            "AXDescription",
        ]);
        let role = cf_str(&attrs[0]).unwrap_or_default();
        let subrole = cf_str(&attrs[1]);
        read.role = role.clone();
        read.classes = classes_in(&attrs[8]);
        read.name = cf_str(&attrs[9]).unwrap_or_default();
        if role == "AXSecureTextField" || subrole.as_deref() == Some("AXSecureTextField") {
            read.secure = true;
            read.element = Some(element);
            return read;
        }
        if let Some(sel) = cf_str(&attrs[4]).map(clean).filter(|s| !s.trim().is_empty()) {
            read.text = Some(sel);
            read.scope = Some(Scope::Selection);
        } else if let Some(value) = cf_str(&attrs[5]).map(clean).filter(|v| !v.trim().is_empty())
            && Some(&value) != cf_str(&attrs[6]).map(clean).as_ref()
        {
            read.text = Some(value);
            read.scope = Some(Scope::WholeField);
        }
        read.frame = frame_from_attrs(&attrs[2], &attrs[3]);
        read.editable = is_editable_from(&element, &role, attrs[7].is_some());
        read.element = Some(element);
        read
    }

    fn focused_element(app: &Element) -> Option<Element> {
        if let Some(e) = app.element("AXFocusedUIElement") {
            return Some(e);
        }
        // What has focus system-wide is on someone's screen: never under test.
        if under_test() {
            return None;
        }
        // Iris took the keyboard meanwhile: its own window would be asked (`Element::app`).
        if is_iris(focused_application_pid()) {
            return None;
        }
        Element::system_wide().element("AXFocusedUIElement")
    }

    fn value_of<T: Default>(v: &CFType, kind: u32) -> Option<T> {
        if v.type_of() != unsafe { AXValueGetTypeID() } {
            return None;
        }
        let mut out = T::default();
        unsafe { AXValueGetValue(v.as_CFTypeRef() as AXValueRef, kind, &mut out as *mut T as *mut c_void) }.then_some(out)
    }

    #[derive(Default, Clone, Copy)]
    #[repr(C)]
    struct Pt(f64, f64);
    #[derive(Default, Clone, Copy)]
    #[repr(C)]
    struct Rect(f64, f64, f64, f64);

    /// Whether a paste here would land; only no when it's sure. Uses the already-fetched `AXRole`
    /// and `AXEditableAncestor` to avoid redundant IPCs.
    fn is_editable_from(e: &Element, role: &str, has_editable_ancestor: bool) -> bool {
        if matches!(role, "AXTextField" | "AXTextArea" | "AXComboBox")
            || has_editable_ancestor
            || e.settable("AXValue")
        {
            return true;
        }
        !matches!(
            role,
            "AXWebArea" | "AXStaticText" | "AXGroup" | "AXScrollArea" | "AXList" | "AXRow" | "AXCell"
        )
    }

    fn web_area_containing(e: &Element) -> Option<Element> {
        let mut current = e.clone();
        for _ in 0..12 {
            current = current.element("AXParent")?;
            if current.role() == "AXWebArea" {
                return Some(current);
            }
        }
        None
    }

    fn web_areas_under(e: &Element) -> Vec<Element> {
        let mut queue = std::collections::VecDeque::from([e.clone()]);
        let (mut found, mut seen) = (vec![], 0);
        // Bounded BFS cap (40 nodes instead of 400) so a missing frame never triggers hundreds of
        // synchronous AX IPCs on complex Electron/browser trees.
        while let Some(current) = queue.pop_front() {
            if seen >= 40 || found.len() >= 2 {
                break;
            }
            seen += 1;
            if current.role() == "AXWebArea" {
                found.push(current);
                continue;
            }
            queue.extend(current.children());
        }
        found
    }

    /// Where the selected words (or the caret) are: a character range in text views, text
    /// markers in web views.
    fn selection_bounds(e: &Element) -> Option<[f64; 4]> {
        for (range, bounds) in [("AXSelectedTextRange", "AXBoundsForRange"), ("AXSelectedTextMarkerRange", "AXBoundsForTextMarkerRange")] {
            let Some(r) = e.attr(range) else { continue };
            let mut out: CFTypeRef = std::ptr::null();
            let key = CFString::new(bounds);
            let err = unsafe { AXUIElementCopyParameterizedAttributeValue(e.0, key.as_concrete_TypeRef(), r.as_CFTypeRef(), &mut out) };
            if err != kAXErrorSuccess || out.is_null() {
                continue;
            }
            let v = unsafe { CFType::wrap_under_create_rule(out) };
            if let Some(rect) = value_of::<Rect>(&v, kAXValueTypeCGRect)
                && rect.3 > 0.0
            {
                return Some([rect.0, rect.1, rect.2.max(1.0), rect.3]);
            }
        }
        None
    }

    /// Whether the box Iris read still holds the same text (a Quick Fix that finished late
    /// must never paste over something else). Lightweight check: 1 batched multi-attr AX IPC.
    pub fn still_holds(c: &Captured) -> Result<(), LeftWhy> {
        let Some(element) = &c.element else { return Err(LeftWhy::NoAnswer) };
        // First: an app goes on telling which box it had last after the person has left it. Under test
        // it's never the one in front.
        if !under_test() && !still_in_front(c) {
            return Err(LeftWhy::OtherWindow);
        }
        let Some(now) = Element::app(c.pid).and_then(|app| focused_element(&app)) else { return Err(LeftWhy::NoAnswer) };
        if !now.same(element) {
            return Err(LeftWhy::OtherBox);
        }
        unsafe { AXUIElementSetMessagingTimeout(now.0, AX_TIMEOUT) };
        let attrs = now.attrs_batch(&["AXSelectedText", "AXValue", "AXPlaceholderValue"]);
        let words = |i: usize| cf_str(&attrs[i]).map(clean).filter(|s| !s.trim().is_empty());
        let all = words(1).filter(|v| Some(v) != cf_str(&attrs[2]).map(clean).as_ref());
        // What was selected is compared with what's selected, and a whole box with all of it: either in
        // place of the other would put the answer beside the old text, or over newer words.
        let text = match c.scope {
            Scope::Selection => words(0).or_else(|| all.map(|_| String::new())),
            Scope::WholeField => all,
        };
        match text {
            None => Err(LeftWhy::NoAnswer),
            Some(text) if text == c.text => Ok(()),
            Some(_) => Err(LeftWhy::Changed),
        }
    }

    /// Whether the person is still in the app Iris read, for a box that can't be looked at again.
    /// Asks Accessibility: call it off the main thread.
    pub fn still_in_front(c: &Captured) -> bool {
        has_keyboard(c.pid) && !somebody_over(c)
    }

    /// Whether a window that takes the keyboard without making its app the active one (Spotlight, Raycast,
    /// 1Password's Quick Access) has opened over the app Iris read: a paste would land in it.
    /// `has_keyboard` can't tell, and mustn't: the panel's Replace has only just given the keyboard back
    /// then, and for a moment the Mac still names the app that had it before. For the same reason a yes is
    /// looked at twice here. Chrome and apps built like it often name nobody, which is a no.
    pub fn somebody_over(c: &Captured) -> bool {
        let over = || is_over(focused_application_pid(), c.pid, c.named, can_own_text_box);
        autoreleasepool(|_| {
            over() && {
                std::thread::sleep(std::time::Duration::from_millis(100));
                over()
            }
        })
    }

    /// `now`: the app the Mac names. `named`: the one it named when `pid`'s box was read.
    pub(super) fn is_over(now: Option<i32>, pid: i32, named: Option<i32>, can_own: impl Fn(i32) -> bool) -> bool {
        now.is_some_and(|now| now != pid && Some(now) != named && can_own(now))
    }

    /// Whether another box of the app has the keyboard than the one Iris read: the person clicked it with the
    /// panel open, and the answer would go in there. A no whenever that isn't certain.
    pub fn in_another_box(c: &Captured) -> bool {
        let Some(read) = &c.element else { return false };
        let other = || {
            let Some(now) = Element::app(c.pid).and_then(|app| app.element("AXFocusedUIElement")) else { return false };
            unsafe { AXUIElementSetMessagingTimeout(now.0, AX_TIMEOUT) };
            is_another_box(now.same(read), &now.role(), || {
                let about = |e: &Element| {
                    let a = e.attrs_batch(&["AXRole", "AXValue", "AXPosition", "AXSize"]);
                    cf_str(&a[0]).map(|_| (cf_str(&a[1]), frame_from_attrs(&a[2], &a[3])))
                };
                about(read).map(|was| Some(was) == about(&now))
            })
        };
        autoreleasepool(|_| {
            other() && {
                std::thread::sleep(std::time::Duration::from_millis(100));
                other()
            }
        })
    }

    /// `same`: the Mac calls them the same. `role`: of the one with the keyboard now; a page or a button has it
    /// for a moment on its way to a box. `alike`: whether the two hold the same words in the same place, and
    /// none when the one Iris read is no longer there: a page may draw its box anew.
    pub(super) fn is_another_box(same: bool, role: &str, alike: impl FnOnce() -> Option<bool>) -> bool {
        !same && matches!(role, "AXTextField" | "AXTextArea" | "AXComboBox") && alike() == Some(false)
    }

    /// What the box holds now.
    pub fn current_text(c: &Captured) -> Option<String> {
        c.element.as_ref()?.string("AXValue")
    }

    /// What the box Iris read says now, asked as it was read (`still_same`).
    pub fn now_in(c: &Captured) -> crate::still_same::Now {
        let Some(e) = &c.element else { return Default::default() };
        if in_another_box(c) {
            return crate::still_same::Now { elsewhere: true, ..Default::default() };
        }
        autoreleasepool(|_| {
            unsafe { AXUIElementSetMessagingTimeout(e.0, AX_TIMEOUT) };
            let a = e.attrs_batch(&["AXSelectedText", "AXValue", "AXPlaceholderValue"]);
            let [selected, all, hint] = [0, 1, 2].map(|i| cf_str(&a[i]).map(clean));
            // Some boxes name no selection when there's none.
            let selected = selected.or_else(|| all.is_some().then(String::new));
            // Nothing is in it but its hint.
            let mut all = all.filter(|t| Some(t) != hint.as_ref());
            // Words the app suggests, in grey after the caret, came by themselves.
            if c.scope == Scope::WholeField
                && all.as_deref().is_some_and(|t| !crate::still_same::same_words(t, &c.text))
                && let Some(own) = cf_str(&a[1]).and_then(|t| without_suggestion(e, &t, &c.text))
            {
                crate::live::news("paste: a suggestion stands after the caret");
                all = Some(clean(own));
            }
            crate::still_same::Now { selected, all, elsewhere: false }
        })
    }

    /// Whether the `count` characters after the one at `before` are in another colour than that one.
    fn in_another_colour(e: &Element, before: isize, count: isize) -> bool {
        #[link(name = "CoreFoundation", kind = "framework")]
        unsafe extern "C" {
            fn CFAttributedStringGetTypeID() -> core_foundation::base::CFTypeID;
            fn CFAttributedStringGetLength(s: CFTypeRef) -> isize;
            fn CFAttributedStringGetAttribute(s: CFTypeRef, at: isize, name: core_foundation::string::CFStringRef, range: *mut c_void) -> CFTypeRef;
        }
        let range = core_foundation::base::CFRange { location: before, length: count + 1 };
        let range = unsafe { AXValueCreate(kAXValueTypeCFRange, &range as *const _ as *const c_void) };
        if range.is_null() {
            return false;
        }
        let range = unsafe { CFType::wrap_under_create_rule(range as _) };
        let Some(said) = e.attr_for("AXAttributedStringForRange", &range).filter(|s| s.type_of() == unsafe { CFAttributedStringGetTypeID() }) else { return false };
        if unsafe { CFAttributedStringGetLength(said.as_CFTypeRef()) } != count + 1 {
            return false;
        }
        let name = CFString::new("AXForegroundColor");
        let colour = |at: isize| {
            let c = unsafe { CFAttributedStringGetAttribute(said.as_CFTypeRef(), at, name.as_concrete_TypeRef(), std::ptr::null_mut()) };
            (!c.is_null()).then(|| unsafe { CFType::wrap_under_get_rule(c) })
        };
        let (Some(first), Some(own)) = (colour(1), colour(0)) else { return false };
        first != own && (2..=count).all(|at| colour(at).as_ref() == Some(&first))
    }

    /// `now` without what an app suggests writing next (Gmail's Smart Compose), when it's what was read then:
    /// words from the caret to the end of its line, in another colour (Safari) or a piece of text of their
    /// own (Chrome). What a person writes joins the words before it, and the caret stands behind it.
    fn without_suggestion(e: &Element, now: &str, read: &str) -> Option<String> {
        const MOST: usize = 400;
        let (at, selected) = value_of::<(isize, isize)>(&e.attr("AXSelectedTextRange")?, kAXValueTypeCFRange)?;
        let at = usize::try_from(at).ok().filter(|_| selected == 0)?;
        let units: Vec<u16> = now.encode_utf16().collect();
        let off = |at: usize| crate::still_same::without_end_of_line(&units, at).filter(|(own, _)| crate::still_same::same_words(own, read));
        if let Some((own, added)) = off(at)
            && in_another_colour(e, at as isize - 1, added.encode_utf16().count() as isize)
        {
            return Some(own);
        }
        // Chrome leaves some ends of lines out when it counts. In a very long text there's no time to look
        // at every line, and then it's a change.
        let since = std::time::Instant::now();
        let (own, added) = (at..=at + now.lines().count()).take_while(|_| since.elapsed() < std::time::Duration::from_millis(100)).find_map(off)?;
        let before = ends_at_the_caret(e)?;
        let line = format!("{before}{added}");
        if before.trim().is_empty() || !now.lines().any(|l| l.ends_with(&line)) {
            return None;
        }
        let since = std::time::Instant::now();
        let (mut left, mut seen) = (vec![unsafe { Element::retain(e.0) }], 0);
        while let Some(next) = left.pop() {
            seen += 1;
            if seen > MOST || since.elapsed() > std::time::Duration::from_millis(150) {
                return None;
            }
            if next.role() == "AXStaticText" && next.string("AXValue").as_ref() == Some(&added) {
                return Some(own);
            }
            left.extend(next.children());
        }
        None
    }

    /// The piece of text the caret stands at the end of.
    fn ends_at_the_caret(e: &Element) -> Option<String> {
        #[link(name = "ApplicationServices", kind = "framework")]
        unsafe extern "C" {
            fn AXTextMarkerRangeGetTypeID() -> core_foundation::base::CFTypeID;
            fn AXTextMarkerRangeCopyStartMarker(range: CFTypeRef) -> CFTypeRef;
            fn AXTextMarkerRangeCopyEndMarker(range: CFTypeRef) -> CFTypeRef;
            fn AXTextMarkerRangeCreate(allocator: *const c_void, from: CFTypeRef, to: CFTypeRef) -> CFTypeRef;
        }
        let a_range = |r: &CFType| r.type_of() == unsafe { AXTextMarkerRangeGetTypeID() };
        let owned = |t: CFTypeRef| (!t.is_null()).then(|| unsafe { CFType::wrap_under_create_rule(t) });
        let caret = e.attr("AXSelectedTextMarkerRange").filter(a_range)?;
        let caret = owned(unsafe { AXTextMarkerRangeCopyStartMarker(caret.as_CFTypeRef()) })?;
        let piece = e.attr_for("AXUIElementForTextMarker", &caret).filter(|p| p.type_of() == unsafe { AXUIElementGetTypeID() })?;
        let whole = e.attr_for("AXTextMarkerRangeForUIElement", &piece).filter(a_range)?;
        let end = owned(unsafe { AXTextMarkerRangeCopyEndMarker(whole.as_CFTypeRef()) })?;
        let rest = owned(unsafe { AXTextMarkerRangeCreate(std::ptr::null(), caret.as_CFTypeRef(), end.as_CFTypeRef()) })?;
        let rest = e.attr_for("AXStringForTextMarkerRange", &rest)?.downcast::<CFString>()?.to_string();
        let piece = unsafe { Element::retain(piece.as_CFTypeRef() as AXUIElementRef) };
        rest.is_empty().then(|| piece.string("AXValue")).flatten()
    }

    /// Whether the box is an editor whose own copy is its source, word for word: CodeMirror. It draws
    /// only the lines near the screen, and not all that's in them (`source`).
    pub fn holds_source(c: &Captured) -> bool {
        c.element.as_ref().is_some_and(|e| classes_in(&e.attr("AXDOMClassList")).split_whitespace().any(|c| c == "cm-content"))
    }

    /// Under test: the paste's last step done through Accessibility (no keyboard, no
    /// clipboard): the whole box replaced, or just the selection.
    pub fn write_for_test(c: &Captured, text: &str) -> bool {
        let Some(element) = &c.element else { return false };
        let attr = if c.scope == Scope::WholeField { "AXValue" } else { "AXSelectedText" };
        element.set(attr, &CFString::new(text).as_CFType())
    }

    /// Where the caret or the selection stood in the box, to put it back.
    pub struct Stood(core_foundation::base::CFRange);

    pub fn stands(c: &Captured) -> Option<Stood> {
        let range = c.element.as_ref()?.attr("AXSelectedTextRange")?;
        let (location, length) = value_of::<(isize, isize)>(&range, kAXValueTypeCFRange)?;
        Some(Stood(core_foundation::base::CFRange { location, length }))
    }

    /// Nothing was pasted, and everything is selected: the next key would wipe it. The caret goes back where
    /// it `stood`, or to the end of the text. Only in the box that was read, and only while it has the keyboard.
    pub fn unselect(c: &Captured, stood: Option<Stood>, there: impl Fn() -> bool) {
        let Some(e) = &c.element else { return };
        if !there() || in_another_box(c) {
            return;
        }
        if let Some(Stood(range)) = stood {
            let value = unsafe { AXValueCreate(kAXValueTypeCFRange, &range as *const _ as *const c_void) };
            if !value.is_null() {
                e.set("AXSelectedTextRange", &unsafe { CFType::wrap_under_create_rule(value as _) });
            }
        }
        // A page hears of it a moment later. One that doesn't say gets the key.
        let left = ![0, 20, 40].into_iter().any(|ms| {
            std::thread::sleep(std::time::Duration::from_millis(ms));
            e.string("AXSelectedText").is_some_and(|t| t.is_empty())
        });
        if left && there() {
            const RIGHT_ARROW: u16 = 124;
            post_key(RIGHT_ARROW, false);
        }
        crate::live::news(&format!("paste: nothing left selected{}", if left { ", by a key" } else { "" }));
    }

    /// Under test: selects everything in the box of app `pid`, as a person drags over it.
    pub fn select_box_for_test(pid: i32) -> bool {
        let Some(element) = Element::app(pid).and_then(|app| focused_element(&app)).filter(|_| under_test()) else { return false };
        let length = element.attr("AXValue").and_then(|v| v.downcast::<CFString>()).map_or(0, |s| s.char_len());
        let range = core_foundation::base::CFRange { location: 0, length };
        let value = unsafe { AXValueCreate(kAXValueTypeCFRange, &range as *const _ as *const c_void) };
        !value.is_null() && element.set("AXSelectedTextRange", &unsafe { CFType::wrap_under_create_rule(value as _) })
    }

    // MARK: - The clipboard and the keyboard

    /// Every item and type on the clipboard, to put back exactly. Stored as plain Rust bytes so
    /// the snapshot can safely move onto the late-copy watchdog thread.
    pub struct Clipboard(Vec<Vec<(String, Vec<u8>)>>);

    impl Clipboard {
        pub fn take() -> Clipboard {
            autoreleasepool(|_| {
                let pb = NSPasteboard::generalPasteboard();
                let items = pb.pasteboardItems().map(|items| items.to_vec()).unwrap_or_default();
                Clipboard(items.iter().map(|item| {
                    item.types().to_vec().into_iter().filter_map(|t| {
                        item.dataForType(&t).map(|d| (t.to_string(), d.to_vec()))
                    }).collect()
                }).collect())
            })
        }
        pub fn restore(&self) {
            autoreleasepool(|_| {
                let pb = NSPasteboard::generalPasteboard();
                pb.clearContents();
                let items: Vec<Retained<NSPasteboardItem>> = self.0.iter().map(|types| {
                    let item = NSPasteboardItem::new();
                    for (t, d) in types {
                        item.setData_forType(&NSData::with_bytes(d), &NSString::from_str(t));
                    }
                    item
                }).collect();
                if !items.is_empty() {
                    let refs: Vec<&objc2::runtime::ProtocolObject<dyn objc2_app_kit::NSPasteboardWriting>> =
                        items.iter().map(|i| objc2::runtime::ProtocolObject::from_ref(&**i)).collect();
                    pb.writeObjects(&NSArray::from_slice(&refs));
                }
            })
        }
    }

    /// Puts `text` on the clipboard (marked transient, so clipboard managers skip it, when
    /// `transient`); returns `Some(change_count)` on success.
    pub fn put_on_clipboard(text: &str, transient: bool) -> Option<isize> {
        put_rich_on_clipboard(text, None, transient)
    }

    /// The forms of the app's copy a Replace can work in.
    pub fn read_rich() -> crate::rich::Rich {
        autoreleasepool(|_| {
            let pb = NSPasteboard::generalPasteboard();
            let data = |kind: &str| pb.dataForType(&NSString::from_str(kind)).map(|d| d.to_vec());
            crate::rich::Rich {
                html: data("public.html").and_then(|d| String::from_utf8(d).ok()),
                rtf: data("public.rtf"),
                rtfd: data("com.apple.flat-rtfd"),
            }
        })
    }

    /// `put_on_clipboard`, with the answer's formatted forms beside its plain text.
    pub fn put_rich_on_clipboard(text: &str, rich: Option<&crate::rich::Rich>, transient: bool) -> Option<isize> {
        autoreleasepool(|_| {
            let pb = NSPasteboard::generalPasteboard();
            pb.clearContents();
            let item = NSPasteboardItem::new();
            item.setString_forType(&NSString::from_str(text), &NSString::from_str("public.utf8-plain-text"));
            if let Some(rich) = rich {
                for (kind, data) in [
                    ("com.apple.flat-rtfd", rich.rtfd.as_deref()),
                    ("public.rtf", rich.rtf.as_deref()),
                    ("public.html", rich.html.as_deref().map(str::as_bytes)),
                ] {
                    if let Some(data) = data {
                        item.setData_forType(&NSData::with_bytes(data), &NSString::from_str(kind));
                    }
                }
            }
            if transient {
                for t in ["org.nspasteboard.TransientType", "org.nspasteboard.AutoGeneratedType"] {
                    item.setData_forType(&NSData::new(), &NSString::from_str(t));
                }
            }
            let refs = [objc2::runtime::ProtocolObject::from_ref(&*item)];
            let ok = pb.writeObjects(&NSArray::from_slice(&refs));
            ok.then(|| pb.changeCount())
        })
    }

    pub fn clipboard_count() -> isize {
        autoreleasepool(|_| NSPasteboard::generalPasteboard().changeCount())
    }

    pub fn clipboard_is_empty() -> bool {
        autoreleasepool(|_| NSPasteboard::generalPasteboard().types().is_none_or(|t| t.is_empty()))
    }

    pub fn clipboard_string() -> Option<String> {
        autoreleasepool(|_| NSPasteboard::generalPasteboard().stringForType(&NSString::from_str("public.utf8-plain-text")).map(|s| s.to_string()))
    }

    /// What an editor wrote beside its words for itself (`terminals::copied`): Zed's own note, and
    /// the one VS Code and its kin leave through Chromium.
    pub fn copy_notes() -> String {
        autoreleasepool(|_| {
            let pb = NSPasteboard::generalPasteboard();
            let zed = pb.stringForType(&NSString::from_str("zed-metadata")).map(|s| s.to_string());
            let page = pb.dataForType(&NSString::from_str("org.chromium.web-custom-data")).map(|d| wide(&d.to_vec()));
            zed.or(page).unwrap_or_default()
        })
    }

    pub fn activate(pid: i32) {
        autoreleasepool(|_| {
            if let Some(app) = running(pid) {
                #[allow(deprecated)]
                app.activateWithOptions(NSApplicationActivationOptions::empty());
            }
        })
    }

    /// Whether Accessibility names `pid` as the app with the keyboard. Asks it: off the main thread.
    pub fn is_named(pid: i32) -> bool {
        autoreleasepool(|_| focused_application_pid() == Some(pid))
    }

    pub fn is_running(pid: i32) -> bool {
        autoreleasepool(|_| running(pid).is_some_and(|app| !app.isTerminated()))
    }

    pub fn is_active(pid: i32) -> bool {
        autoreleasepool(|_| running(pid).is_some_and(|app| app.isActive()))
    }

    fn iris() -> Option<Retained<objc2_app_kit::NSApplication>> {
        objc2::MainThreadMarker::new().map(objc2_app_kit::NSApplication::sharedApplication)
    }

    /// Whether Iris is the active app, by its own word (`paste::hand_back`). On the main thread, as the
    /// two below.
    pub fn iris_active() -> bool {
        iris().is_some_and(|iris| iris.isActive())
    }

    pub fn iris_forward() {
        if let Some(iris) = iris() {
            stand_down(&iris);
            #[allow(deprecated)]
            iris.activateIgnoringOtherApps(true);
        }
    }

    pub fn iris_gives_way_to(pid: i32) {
        if let (Some(iris), Some(app)) = (iris(), running(pid)) {
            iris.yieldActivationToApplication(&app);
        }
        activate(pid);
    }

    /// Iris has been over, whether or not the app came back. Still the active one, it goes: out of sight,
    /// which is what makes the Mac pick the app behind it, and its windows straight back where they were.
    pub fn iris_has_passed() {
        if let Some(iris) = iris().filter(|iris| iris.isActive()) {
            iris.hide(None);
            iris.unhideWithoutActivation();
        }
        stand_again();
    }

    thread_local! {
        /// Iris's own windows (Settings, setup) while it goes over and back, front to back, each with the
        /// windows that stood in front of it, the nearest first.
        static STOOD: std::cell::RefCell<Vec<(Retained<objc2_app_kit::NSWindow>, Vec<isize>)>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    /// Being the active app brings its last window up over everybody's: Settings, left open at the back,
    /// came up over whatever it was behind. It goes a level down for the moment.
    fn stand_down(iris: &objc2_app_kit::NSApplication) {
        let order = ordinary_windows();
        let windows = iris.windows();
        let stood = order
            .iter()
            .enumerate()
            .filter_map(|(at, number)| {
                let w = windows.iter().find(|w| w.windowNumber() == *number)?;
                w.setLevel(objc2_app_kit::NSNormalWindowLevel - 1);
                Some((w, order[..at].iter().rev().copied().collect()))
            })
            .collect();
        STOOD.with(|s| *s.borrow_mut() = stood);
    }

    /// And back to where it was: under the nearest of the windows it was under that's still there.
    fn stand_again() {
        for (w, over) in STOOD.with(|s| s.take()) {
            if !w.isVisible() {
                w.setLevel(objc2_app_kit::NSNormalWindowLevel);
                continue;
            }
            let there = ordinary_windows();
            w.setLevel(objc2_app_kit::NSNormalWindowLevel);
            if let Some(over) = over.into_iter().find(|n| there.contains(n)) {
                w.orderWindow_relativeTo(objc2_app_kit::NSWindowOrderingMode::Below, over);
            }
        }
    }

    /// The numbers of everybody's ordinary windows on the screen, front to back.
    fn ordinary_windows() -> Vec<isize> {
        use core_graphics::window::{copy_window_info, kCGNullWindowID, kCGWindowLayer, kCGWindowListOptionOnScreenOnly, kCGWindowNumber};
        let Some(all) = copy_window_info(kCGWindowListOptionOnScreenOnly, kCGNullWindowID) else { return vec![] };
        let number = |w: &CFDictionary<CFString, CFType>, key| {
            let key = unsafe { CFString::wrap_under_get_rule(key) };
            w.find(&key).and_then(|v| v.downcast::<core_foundation::number::CFNumber>()).and_then(|n| n.to_i64())
        };
        all.iter()
            .filter_map(|w| {
                let w: CFDictionary<CFString, CFType> = unsafe { TCFType::wrap_under_get_rule(*w as _) };
                (number(&w, unsafe { kCGWindowLayer }) == Some(0)).then(|| number(&w, unsafe { kCGWindowNumber }).map(|n| n as isize)).flatten()
            })
            .collect()
    }

    /// Whether `pid` has the keyboard (any one sign: active, owns the menu bar, or has focus).
    pub fn has_keyboard(pid: i32) -> bool {
        autoreleasepool(|_| {
            let Some(app) = running(pid) else { return false };
            if app.isTerminated() {
                return false;
            }
            // An Iris window can hold it over an app that's still the active one.
            let me = std::process::id() as i32;
            if pid != me && focused_application_pid() == Some(me) {
                return false;
            }
            app.isActive()
                || NSWorkspace::sharedWorkspace().menuBarOwningApplication().map(|a| a.processIdentifier()) == Some(pid)
                || focused_application_pid() == Some(pid)
        })
    }

    /// Whether a key that puts the panel away is held down: Esc, Return, Enter, or the `button`'s own
    /// when someone has picked another.
    pub fn closing_key_down(button: Option<u16>) -> bool {
        any_down(&[53, 36, 76]) || button.is_some_and(|key| any_down(&[key]))
    }

    /// Whether a key that presses a button is held down: Return, Enter, Esc or Space.
    pub fn pressing_key_down() -> bool {
        any_down(&[53, 36, 76, 49])
    }

    fn any_down(keys: &[u16]) -> bool {
        #[link(name = "CoreGraphics", kind = "framework")]
        unsafe extern "C" {
            fn CGEventSourceKeyState(state: i32, key: u16) -> bool;
        }
        const SESSION: i32 = 0;
        keys.iter().any(|key| unsafe { CGEventSourceKeyState(SESSION, *key) })
    }

    /// ⌘ and a key, by its place on the keyboard (`keys::edit_keys`), to the app in front.
    /// A Mac that lets Iris into only some apps drops keys sent as the keyboard's own (`HID`)
    /// without a word, and takes them one step later, for the apps on its list.
    fn post_shortcut(key: u16) {
        post_key(key, true);
    }

    fn post_key(key: u16, command: bool) {
        use core_graphics::event::{CGEvent, CGEventFlags, CGEventTapLocation};
        use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
        let Ok(source) = CGEventSource::new(CGEventSourceStateID::CombinedSessionState) else { return };
        let to = if crate::app_access::only_some() { CGEventTapLocation::Session } else { CGEventTapLocation::HID };
        for down in [true, false] {
            if let Ok(e) = CGEvent::new_keyboard_event(source.clone(), key, down) {
                e.set_flags(if command { CGEventFlags::CGEventFlagCommand } else { CGEventFlags::CGEventFlagNull });
                e.post(to);
            }
        }
    }

    /// ⌘A (for the whole box) then ⌘V, to the app in front, asking whether it's still `there` before
    /// each so a focus switch, also one during the 35 ms gap, never sends them to another app.
    pub fn select_all_and_paste(there: impl Fn() -> bool, whole: bool) -> bool {
        if whole {
            if !there() {
                return false;
            }
            post_shortcut(crate::keys::edit_keys().select_all);
            std::thread::sleep(std::time::Duration::from_millis(35));
        }
        if !there() {
            return false;
        }
        post_shortcut(crate::keys::edit_keys().paste);
        true
    }

    /// ⌘A alone, to the app in front if it's `there`, and whether it still is.
    pub fn select_all(there: impl Fn() -> bool) -> bool {
        if !there() {
            return false;
        }
        post_shortcut(crate::keys::edit_keys().select_all);
        std::thread::sleep(std::time::Duration::from_millis(35));
        there()
    }

    /// ⌘C to the app in front.
    pub fn copy_shortcut() {
        post_shortcut(crate::keys::edit_keys().copy);
    }

    /// Copies the selection with ⌘C, restoring the clipboard asynchronously. Waits up to 300 ms
    /// adaptively, and keeps watching for a further second if the app answers late.
    fn copy_selection(expected_pid: i32) -> Option<(String, String)> {
        copy_selection_with(expected_pid, 300, copy_shortcut, clean).ok()
    }
}

#[cfg(all(test, target_os = "macos"))]
mod over_tests {
    use super::mac::{is_another_box, is_over};

    #[test]
    fn another_box_is_only_one_that_surely_is() {
        assert!(is_another_box(false, "AXTextArea", || Some(false)) && is_another_box(false, "AXTextField", || Some(false)));
        assert!(!is_another_box(true, "AXTextArea", || Some(false)), "the one Iris read");
        assert!(!is_another_box(false, "AXTextArea", || Some(true)), "the same one by another name");
        assert!(!is_another_box(false, "AXTextArea", || None), "the one Iris read was drawn anew");
        for role in ["AXWebArea", "AXButton", "AXWindow", ""] {
            assert!(!is_another_box(false, role, || Some(false)), "{role}: on its way to a box");
        }
    }

    /// What a real macOS 27.3 names: Spotlight and the emoji picker while the app under them stays the
    /// active one, and nobody at all in VS Code.
    #[test]
    fn a_window_over_the_app_is_told_from_the_app_itself() {
        const APP: i32 = 10;
        let can_own = |pid| pid != 99;
        assert!(is_over(Some(20), APP, Some(APP), can_own) && is_over(Some(20), APP, None, can_own));
        assert!(!is_over(Some(APP), APP, Some(APP), can_own));
        assert!(!is_over(None, APP, Some(APP), can_own) && !is_over(None, APP, None, can_own), "it names nobody");
        assert!(!is_over(Some(20), APP, Some(20), can_own), "the box lives in another app than the one it names");
        assert!(!is_over(Some(99), APP, Some(APP), can_own), "a helper with no windows");
    }
}

#[cfg(test)]
mod menu_tests {
    use super::{menu_kind, Menu};

    const PARENTLESS: fn() -> Option<i32> = || None;

    #[test]
    fn a_menu_bar_gives_the_keyboard_back_and_an_open_menu_is_left_alone() {
        // The bar itself, and File/Edit/View in it (Windows 11 Notepad after Ctrl+Alt+G with
        // Alt up before Ctrl; any app after a lone Alt).
        assert_eq!(menu_kind(50010, PARENTLESS), Some(Menu::Bar));
        assert_eq!(menu_kind(50011, || Some(50010)), Some(Menu::Bar));
        // An item in a menu the person opened, the open menu itself, an item whose parent
        // can't be read.
        assert_eq!(menu_kind(50011, || Some(50009)), Some(Menu::Open));
        assert_eq!(menu_kind(50009, PARENTLESS), Some(Menu::Open));
        assert_eq!(menu_kind(50011, PARENTLESS), Some(Menu::Open));
        // Text boxes, documents, buttons: not a menu, and the parent is never asked.
        for kind in [50004, 50030, 50000, 50033, 0] {
            assert_eq!(menu_kind(kind, || panic!("only a menu item's parent matters")), None);
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::copy_poll_schedule;
    use super::mac::{clean, is_iris, is_known_chromium_bundle, read_focused, selection_shows, still_waking, Element, Shows};

    /// Asked about itself off the main thread, Iris could crash when the shortcut met one of its
    /// own windows closing.
    #[test]
    fn iris_never_asks_itself_through_accessibility() {
        let me = std::process::id() as i32;
        assert!(Element::app(me).is_none(), "Iris itself");
        assert!(Element::app(1).is_some(), "any other app");
        assert!(is_iris(Some(me)) && !is_iris(Some(1)) && !is_iris(None));
        // Its own window in front still takes a paste over what's selected in it.
        let (read, _) = read_focused(me, true);
        assert!(read.element.is_none() && read.text.is_none(), "nothing is read out of it");
        assert!(read.editable, "Replace, not Copy, over words selected in Settings");
    }

    #[test]
    fn teams_is_asked_for_its_text_the_way_edge_is() {
        assert!(is_known_chromium_bundle("com.microsoft.teams2"));
        assert!(is_known_chromium_bundle("com.microsoft.teams2.helper"), "what draws its pages");
        assert!(is_known_chromium_bundle("com.microsoft.edgemac"));
        // A name that only starts the same, and apps that draw their own text.
        assert!(!is_known_chromium_bundle("com.microsoft.teams2000"));
        assert!(!is_known_chromium_bundle("com.microsoft.Word"));
        assert!(!is_known_chromium_bundle("com.apple.TextEdit"));
    }

    #[test]
    fn a_waking_page_is_waited_for_until_its_box_answers() {
        let wakes = |focus, role, text| still_waking(focus, role, text, Shows::Nothing);
        assert!(wakes(false, "", false), "nothing has focus yet");
        assert!(wakes(true, "AXWebArea", false), "the page answers before its box does");
        assert!(!wakes(true, "AXWebArea", true), "text selected on the page is what to read");
        assert!(!wakes(true, "AXTextArea", false), "an empty box is an answer");
    }

    #[test]
    fn a_page_that_shows_no_box_is_coming_is_not_waited_for() {
        assert!(!still_waking(true, "AXWebArea", false, Shows::SelectedWords), "words selected on the page");
        assert!(!still_waking(false, "", false, Shows::Pdf), "a PDF in Safari, where nothing ever has focus");
        // Focus on the page around a PDF: its box may still come.
        assert!(still_waking(true, "AXWebArea", false, Shows::Pdf));
    }

    #[test]
    fn only_words_surely_outside_a_box_end_the_wait() {
        assert_eq!(selection_shows("he go to school", Some("AXStaticText"), false), Shows::SelectedWords);
        // In a box: stopping there would offer Copy where Replace works.
        assert_eq!(selection_shows("he go to school", Some("AXStaticText"), true), Shows::Nothing);
        for of_a_box in ["AXTextArea", "AXTextField", "AXComboBox"] {
            assert_eq!(selection_shows("\u{2022}\u{2022}\u{2022}", Some(of_a_box), false), Shows::Nothing, "a password box, too");
        }
        // Nothing selected, or no word on where.
        assert_eq!(selection_shows(" \n", Some("AXStaticText"), false), Shows::Nothing);
        assert_eq!(selection_shows("he go to school", Some(""), false), Shows::Nothing);
        assert_eq!(selection_shows("he go to school", None, false), Shows::Nothing);
    }

    #[test]
    fn clean_removes_editor_markers_and_keeps_real_characters() {
        assert_eq!(
            clean("\u{E506}Going thriugh meganav stories\n\u{E506}NO\n\u{E506}NO".into()),
            "Going thriugh meganav stories\nNO\nNO"
        );
        assert_eq!(clean("see \u{FFFC} above".into()), "see  above");
        let real = "Ship it \u{F8FF} 🚀 — नमस्ते, “done” • item";
        assert_eq!(clean(real.into()), real);
    }

    #[test]
    fn a_box_that_reads_as_its_label_has_nothing_to_read() {
        let label = "The editor is not accessible at this time. To enable screen reader optimized mode, use Shift+Alt+F1";
        assert!(super::only_its_label(label, label, ""), "VS Code's editor on Windows");
        assert!(super::only_its_label("Message #general\n", "Message #general", ""), "an empty box");
        // Someone typed the label, or the app gives no label.
        assert!(!super::only_its_label("Subject", "Subject", "Subject"));
        assert!(!super::only_its_label("i has a cat", "", ""));
        assert!(!super::only_its_label("i has a cat", "Message", ""));
    }

    #[test]
    fn copy_poll_schedule_starts_fast_and_caps_at_max_ms() {
        let mac_sched = copy_poll_schedule(300);
        assert_eq!(&mac_sched[..4], &[4, 6, 10, 15]);
        assert_eq!(mac_sched.iter().sum::<u64>(), 300);
        assert!(mac_sched.iter().all(|&d| d <= 20));

        let win_sched = copy_poll_schedule(400);
        assert_eq!(&win_sched[..4], &[4, 6, 10, 15]);
        assert_eq!(win_sched.iter().sum::<u64>(), 400);

        let tiny = copy_poll_schedule(10);
        assert_eq!(tiny, vec![4, 6]);
    }
}
