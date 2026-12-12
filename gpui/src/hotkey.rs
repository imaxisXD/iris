//! The global shortcuts (`HotkeyCenter` in the Swift app): Open Iris and Quick Fix, supporting
//! three trigger kinds:
//! - `Trigger::Keys(KeyCombo)`: Carbon `RegisterEventHotKey` on macOS, `RegisterHotKey` on Windows.
//! - `Trigger::TapTwice(SingleKey)` and `Trigger::Hold(SingleKey)`: listen-only `CGEventTap` on
//!   macOS (`kCGSessionEventTap`, flagsChanged + keyDown) and a dedicated-thread `WH_KEYBOARD_LL`
//!   hook on Windows.
//!
//! When Settings › Shortcuts is frontmost and Try Bench is active, `set_stage_router` intercepts
//! fired shortcuts so pressing your real keys runs the Try Bench stage instead of opening the real
//! floating panel.
//!
//! Never registers global hotkeys under test (`IRIS_CONTROL` / `--on-display`): tests drive the
//! handlers directly so they never collide with the installed Iris.

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use gpui::{App, AsyncApp};

#[cfg(target_os = "macos")]
use crate::store::carbon;
use crate::store::{KeyCombo, SingleKey, Trigger};

/// Which shortcut was pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Open = 1,
    QuickFix = 2,
}

/// Clean tap must release within 300 ms.
pub const TAP_MAX_HOLD: Duration = Duration::from_millis(300);
/// Second tap must start within 400 ms of first tap release.
pub const TAP_MAX_GAP: Duration = Duration::from_millis(400);
/// Single modifier held cleanly for 450 ms fires Hold.
pub const HOLD_DURATION: Duration = Duration::from_millis(450);

/// What `GestureDetector` asks its host to do after a key event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GestureOutcome {
    None,
    ArmHold { key: SingleKey, generation: u64, duration: Duration },
    Fired(Trigger),
}

/// Pure-Rust state machine for side-specific Tap twice and Hold triggers.
/// Shared by the global listeners (macOS CGEventTap, Windows WH_KEYBOARD_LL) and the
/// Settings › Shortcuts scrap recorder.
#[derive(Clone, Debug, Default)]
pub struct GestureDetector {
    down: Option<(SingleKey, Instant, u64)>,
    dirty: bool,
    hold_fired: bool,
    last_tap: Option<(SingleKey, Instant)>,
    generation: u64,
}

impl GestureDetector {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.down = None;
        self.dirty = false;
        self.hold_fired = false;
        self.last_tap = None;
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn on_modifier_down(&mut self, key: SingleKey, at: Instant, other_mods_down: bool, watch_hold: bool) -> GestureOutcome {
        // OS key auto-repeat (e.g. Windows WH_KEYBOARD_LL WM_KEYDOWN while holding a modifier):
        // ignore duplicate downs for the already-held key so Hold and TapTwice aren't cancelled.
        if !other_mods_down && self.down.is_some_and(|(k, _, _)| k == key) {
            return GestureOutcome::None;
        }
        self.generation = self.generation.wrapping_add(1);
        if other_mods_down || self.down.is_some() {
            self.dirty = true;
            self.last_tap = None;
            return GestureOutcome::None;
        }
        self.down = Some((key, at, self.generation));
        self.dirty = false;
        self.hold_fired = false;
        if watch_hold {
            GestureOutcome::ArmHold { key, generation: self.generation, duration: HOLD_DURATION }
        } else {
            GestureOutcome::None
        }
    }

    pub fn on_modifier_up(&mut self, key: SingleKey, at: Instant) -> GestureOutcome {
        self.generation = self.generation.wrapping_add(1);
        let Some((down_key, down_at, _)) = self.down else {
            self.dirty = false;
            self.hold_fired = false;
            return GestureOutcome::None;
        };
        if down_key != key {
            self.dirty = true;
            self.last_tap = None;
            return GestureOutcome::None;
        }
        self.down = None;
        let was_dirty = std::mem::replace(&mut self.dirty, false);
        let was_hold = std::mem::replace(&mut self.hold_fired, false);
        if was_dirty || was_hold {
            self.last_tap = None;
            return GestureOutcome::None;
        }
        let held = at.saturating_duration_since(down_at);
        if held > TAP_MAX_HOLD {
            self.last_tap = None;
            return GestureOutcome::None;
        }
        if let Some((prev_key, prev_up)) = self.last_tap
            && prev_key == key
            && down_at.saturating_duration_since(prev_up) <= TAP_MAX_GAP
        {
            self.last_tap = None;
            return GestureOutcome::Fired(Trigger::TapTwice(key));
        }
        self.last_tap = Some((key, at));
        GestureOutcome::None
    }

    pub fn on_other_key_down(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.dirty = true;
        self.last_tap = None;
    }

    pub fn on_hold_timer(&mut self, generation: u64) -> GestureOutcome {
        if let Some((key, _, g)) = self.down
            && g == generation
            && !self.dirty
            && !self.hold_fired
        {
            self.hold_fired = true;
            self.last_tap = None;
            return GestureOutcome::Fired(Trigger::Hold(key));
        }
        GestureOutcome::None
    }
}

type StageRouter = Box<dyn Fn(Action, &mut App) -> bool>;

/// Local recorder events delivered to Try Bench while listening on a scrap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecorderSignal {
    /// Carbon modifier bitmask currently held (0 when all released).
    HeldMods(u32),
    /// A complete TapTwice or Hold gesture was captured.
    Gesture(Trigger),
}

thread_local! {
    static APP_CX: RefCell<Option<AsyncApp>> = const { RefCell::new(None) };
    static STAGE_ROUTER: RefCell<Option<StageRouter>> = const { RefCell::new(None) };
    static PAUSED: Cell<bool> = const { Cell::new(false) };
    static CONFIG: Cell<(Trigger, Option<Trigger>)> = const {
        Cell::new((Trigger::Keys(KeyCombo::OPEN), Some(crate::keys::quick_fix_default_trigger())))
    };
    static TAP_READY: Cell<bool> = const { Cell::new(true) };
}

/// Registers an optional stage interceptor (Try Bench on Settings › Shortcuts).
/// Return `true` from `f` when the stage consumed the shortcut so the floating panel does not open.
pub fn set_stage_router(f: Option<StageRouter>) {
    STAGE_ROUTER.with(|r| *r.borrow_mut() = f);
}

/// Whether the system allows Tap twice / Hold listening (false on macOS if Accessibility was revoked).
pub fn tap_listener_ready() -> bool {
    TAP_READY.with(|r| r.get())
}

/// Dispatches a triggered shortcut to Try Bench if routed, otherwise to Iris's normal flow.
pub fn dispatch(action: Action, cx: &mut App) {
    let handled = STAGE_ROUTER.with(|r| r.borrow().as_ref().is_some_and(|f| f(action, cx)));
    if handled {
        return;
    }
    match action {
        Action::Open => crate::flow::open_panel(None, cx),
        Action::QuickFix => crate::flow::quick_fix(None, cx),
    }
}

fn schedule_dispatch(action: Action) {
    APP_CX.with(|cell| {
        if let Some(acx) = cell.borrow().clone() {
            let acx_inner = acx.clone();
            acx.foreground_executor()
                .spawn(async move {
                    let _ = acx_inner.update(|cx| dispatch(action, cx));
                })
                .detach();
        }
    });
}

fn action_for_gesture(trigger: Trigger) -> Option<Action> {
    let (open, quick) = CONFIG.with(|c| c.get());
    if open == trigger {
        Some(Action::Open)
    } else if quick == Some(trigger) {
        Some(Action::QuickFix)
    } else {
        None
    }
}

fn wants_hold_for(key: SingleKey) -> bool {
    let (open, quick) = CONFIG.with(|c| c.get());
    open == Trigger::Hold(key) || quick == Some(Trigger::Hold(key))
}

#[cfg(target_os = "macos")]
mod mac_tap {
    use super::*;
    use std::ffi::c_void;

    type CFMachPortRef = *mut c_void;
    type CFRunLoopSourceRef = *mut c_void;
    type CFRunLoopRef = *mut c_void;
    type CGEventTapProxy = *mut c_void;
    type CGEventRef = *mut c_void;

    const K_CG_SESSION_EVENT_TAP: u32 = 1;
    const K_CG_HEAD_INSERT_EVENT_TAP: u32 = 0;
    const K_CG_EVENT_TAP_OPTION_LISTEN_ONLY: u32 = 1;
    const K_CG_EVENT_KEY_DOWN: u32 = 10;
    const K_CG_EVENT_FLAGS_CHANGED: u32 = 12;
    const K_CG_EVENT_TAP_DISABLED_BY_TIMEOUT: u32 = 0xFFFFFFFE;
    const K_CG_EVENT_TAP_DISABLED_BY_USER_INPUT: u32 = 0xFFFFFFFF;
    const K_CG_KEYBOARD_EVENT_KEYCODE: u32 = 9;

    const ALL_MOD_FLAGS: u64 = (1 << 17) | (1 << 18) | (1 << 19) | (1 << 20) | (1 << 23);
    const ALL_DEV_FLAGS: u64 = 0x0001 | 0x0002 | 0x0004 | 0x0008 | 0x0010 | 0x0020 | 0x0040 | 0x2000;

    type CGEventTapCallBack = extern "C" fn(CGEventTapProxy, u32, CGEventRef, *mut c_void) -> CGEventRef;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventTapCreate(
            tap: u32,
            place: u32,
            options: u32,
            events_of_interest: u64,
            callback: CGEventTapCallBack,
            user_info: *mut c_void,
        ) -> CFMachPortRef;
        fn CGEventTapEnable(tap: CFMachPortRef, enable: bool);
        fn CGEventGetFlags(event: CGEventRef) -> u64;
        fn CGEventGetIntegerValueField(event: CGEventRef, field: u32) -> i64;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFRunLoopCommonModes: *const c_void;
        fn CFMachPortCreateRunLoopSource(allocator: *const c_void, port: CFMachPortRef, order: isize) -> CFRunLoopSourceRef;
        fn CFRunLoopGetMain() -> CFRunLoopRef;
        fn CFRunLoopAddSource(rl: CFRunLoopRef, source: CFRunLoopSourceRef, mode: *const c_void);
    }

    thread_local! {
        static TAP_PORT: Cell<CFMachPortRef> = const { Cell::new(std::ptr::null_mut()) };
        static DETECTOR: RefCell<GestureDetector> = RefCell::new(GestureDetector::new());
    }

    pub fn mac_key_state(key: SingleKey, flags: u64) -> (bool, bool) {
        let is_down = if key == SingleKey::Fn {
            flags & key.mac_flag_mask() != 0
        } else if flags & ALL_DEV_FLAGS != 0 {
            flags & key.mac_device_mask() != 0
        } else {
            flags & key.mac_flag_mask() != 0
        };
        let other_down = if key == SingleKey::Fn {
            (flags & (ALL_MOD_FLAGS & !key.mac_flag_mask())) != 0
        } else if flags & ALL_DEV_FLAGS != 0 {
            ((flags & ALL_DEV_FLAGS) & !key.mac_device_mask()) != 0 || (flags & (1 << 23)) != 0
        } else {
            (flags & (ALL_MOD_FLAGS & !key.mac_flag_mask())) != 0
        };
        (is_down, other_down)
    }

    pub fn mac_flags_to_carbon(flags: u64) -> u32 {
        let mut mods = 0u32;
        if flags & (1 << 17) != 0 { mods |= carbon::SHIFT; }
        if flags & (1 << 18) != 0 { mods |= carbon::CONTROL; }
        if flags & (1 << 19) != 0 { mods |= carbon::OPTION; }
        if flags & (1 << 20) != 0 { mods |= carbon::CMD; }
        mods
    }

    extern "C" fn on_event(_proxy: CGEventTapProxy, kind: u32, event: CGEventRef, _user: *mut c_void) -> CGEventRef {
        if kind == K_CG_EVENT_TAP_DISABLED_BY_TIMEOUT || kind == K_CG_EVENT_TAP_DISABLED_BY_USER_INPUT {
            let port = TAP_PORT.with(|p| p.get());
            if !port.is_null() {
                unsafe { CGEventTapEnable(port, true) };
            }
            return event;
        }
        if PAUSED.with(|p| p.get()) {
            return event;
        }
        match kind {
            K_CG_EVENT_KEY_DOWN => {
                DETECTOR.with(|d| d.borrow_mut().on_other_key_down());
            }
            K_CG_EVENT_FLAGS_CHANGED => {
                let code = unsafe { CGEventGetIntegerValueField(event, K_CG_KEYBOARD_EVENT_KEYCODE) } as u16;
                let flags = unsafe { CGEventGetFlags(event) };
                if let Some(key) = SingleKey::from_mac_keycode(code) {
                    let (is_down, other_down) = mac_key_state(key, flags);
                    let now = Instant::now();
                    let outcome = DETECTOR.with(|d| {
                        let mut d = d.borrow_mut();
                        if is_down {
                            d.on_modifier_down(key, now, other_down, wants_hold_for(key))
                        } else {
                            d.on_modifier_up(key, now)
                        }
                    });
                    match outcome {
                        GestureOutcome::None => {}
                        GestureOutcome::Fired(trigger) => {
                            if let Some(action) = action_for_gesture(trigger) {
                                schedule_dispatch(action);
                            }
                        }
                        GestureOutcome::ArmHold { generation, duration, .. } => {
                            APP_CX.with(|cell| {
                                if let Some(acx) = cell.borrow().clone() {
                                    let bg = acx.background_executor().clone();
                                    acx.foreground_executor()
                                        .spawn(async move {
                                            bg.timer(duration).await;
                                            if PAUSED.with(|p| p.get()) {
                                                return;
                                            }
                                            let fired = DETECTOR.with(|d| d.borrow_mut().on_hold_timer(generation));
                                            if let GestureOutcome::Fired(trigger) = fired
                                                && let Some(action) = action_for_gesture(trigger)
                                            {
                                                schedule_dispatch(action);
                                            }
                                        })
                                        .detach();
                                }
                            });
                        }
                    }
                }
            }
            _ => {}
        }
        event
    }

    pub fn sync(needed: bool) -> bool {
        DETECTOR.with(|d| d.borrow_mut().reset());
        let port = TAP_PORT.with(|p| p.get());
        if !needed {
            if !port.is_null() {
                unsafe { CGEventTapEnable(port, false) };
            }
            return true;
        }
        if !port.is_null() {
            unsafe { CGEventTapEnable(port, true) };
            return true;
        }
        let mask = (1u64 << K_CG_EVENT_KEY_DOWN) | (1u64 << K_CG_EVENT_FLAGS_CHANGED);
        let created = unsafe {
            CGEventTapCreate(
                K_CG_SESSION_EVENT_TAP,
                K_CG_HEAD_INSERT_EVENT_TAP,
                K_CG_EVENT_TAP_OPTION_LISTEN_ONLY,
                mask,
                on_event,
                std::ptr::null_mut(),
            )
        };
        if created.is_null() {
            eprintln!("hotkey: CGEventTapCreate returned null (needs Accessibility permission)");
            return false;
        }
        unsafe {
            let source = CFMachPortCreateRunLoopSource(std::ptr::null(), created, 0);
            if !source.is_null() {
                CFRunLoopAddSource(CFRunLoopGetMain(), source, kCFRunLoopCommonModes);
            }
            CGEventTapEnable(created, true);
        }
        TAP_PORT.with(|p| p.set(created));
        true
    }
}

/// Local window monitor used while a Try Bench scrap is listening for new keys.
/// Needs zero Accessibility/Input Monitoring permissions because it only watches Iris's own window.
#[cfg(target_os = "macos")]
mod mac_recorder {
    use super::*;
    use std::ptr::NonNull;
    use std::rc::Rc;

    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_app_kit::{NSEvent, NSEventMask, NSEventType};

    thread_local! {
        static MONITOR: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
        static DETECTOR: RefCell<GestureDetector> = RefCell::new(GestureDetector::new());
        static CALLBACK: RefCell<Option<Rc<dyn Fn(RecorderSignal)>>> = const { RefCell::new(None) };
    }

    pub fn start(on_signal: Rc<dyn Fn(RecorderSignal)>, acx: AsyncApp) {
        stop();
        DETECTOR.with(|d| d.borrow_mut().reset());
        CALLBACK.with(|c| *c.borrow_mut() = Some(on_signal));
        let mask = NSEventMask::FlagsChanged | NSEventMask::KeyDown;
        let block = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
            let ev = unsafe { event.as_ref() };
            let kind = ev.r#type();
            if kind == NSEventType::KeyDown {
                DETECTOR.with(|d| d.borrow_mut().on_other_key_down());
            } else if kind == NSEventType::FlagsChanged {
                let code = ev.keyCode();
                let flags = ev.modifierFlags().bits() as u64;
                let carbon_mods = mac_tap::mac_flags_to_carbon(flags);
                let cb = CALLBACK.with(|c| c.borrow().clone());
                if let Some(cb) = &cb {
                    cb(RecorderSignal::HeldMods(carbon_mods));
                }
                if let Some(key) = SingleKey::from_mac_keycode(code) {
                    let (is_down, other_down) = mac_tap::mac_key_state(key, flags);
                    let now = Instant::now();
                    let outcome = DETECTOR.with(|d| {
                        let mut d = d.borrow_mut();
                        if is_down {
                            d.on_modifier_down(key, now, other_down, true)
                        } else {
                            d.on_modifier_up(key, now)
                        }
                    });
                    match outcome {
                        GestureOutcome::None => {}
                        GestureOutcome::Fired(trigger) => {
                            if let Some(cb) = cb {
                                cb(RecorderSignal::Gesture(trigger));
                            }
                        }
                        GestureOutcome::ArmHold { generation, duration, .. } => {
                            let bg = acx.background_executor().clone();
                            acx.foreground_executor()
                                .spawn(async move {
                                    bg.timer(duration).await;
                                    let active = MONITOR.with(|m| m.borrow().is_some());
                                    if !active {
                                        return;
                                    }
                                    let fired = DETECTOR.with(|d| d.borrow_mut().on_hold_timer(generation));
                                    if let GestureOutcome::Fired(trigger) = fired
                                        && let Some(cb) = CALLBACK.with(|c| c.borrow().clone())
                                    {
                                        cb(RecorderSignal::Gesture(trigger));
                                    }
                                })
                                .detach();
                        }
                    }
                }
            }
            event.as_ptr()
        });
        let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &block) };
        MONITOR.with(|m| *m.borrow_mut() = monitor);
    }

    pub fn stop() {
        CALLBACK.with(|c| *c.borrow_mut() = None);
        DETECTOR.with(|d| d.borrow_mut().reset());
        MONITOR.with(|m| {
            if let Some(mon) = m.borrow_mut().take() {
                unsafe { NSEvent::removeMonitor(&mon) };
            }
        });
    }
}

/// Starts listening for side-specific modifiers, Tap twice, and Hold inside Iris's Settings window.
pub fn start_local_recorder(on_signal: std::rc::Rc<dyn Fn(RecorderSignal)>, _window: &gpui::Window, cx: &App) {
    #[cfg(target_os = "macos")]
    mac_recorder::start(on_signal, cx.to_async());
    #[cfg(windows)]
    if !crate::textbridge::under_test() && let Some(hwnd) = crate::win32_handle(_window) {
        win::start_recorder(hwnd, on_signal, cx);
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    let _ = (on_signal, cx);
}

/// Stops the local scrap recorder monitor.
pub fn stop_local_recorder() {
    #[cfg(target_os = "macos")]
    mac_recorder::stop();
    #[cfg(windows)]
    win::sync_gestures(win::GestureTarget::Paused);
}

#[cfg(target_os = "macos")]
mod mac_carbon {
    use std::ffi::c_void;

    pub type OSStatus = i32;
    pub type EventTargetRef = *mut c_void;
    pub type EventHandlerRef = *mut c_void;
    pub type EventHandlerCallRef = *mut c_void;
    pub type EventRef = *mut c_void;
    pub type EventHotKeyRef = *mut c_void;

    #[repr(C)]
    pub struct EventTypeSpec {
        pub event_class: u32,
        pub event_kind: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    pub struct EventHotKeyID {
        pub signature: u32,
        pub id: u32,
    }

    pub const EVENT_CLASS_KEYBOARD: u32 = u32::from_be_bytes(*b"keyb");
    pub const EVENT_HOTKEY_PRESSED: u32 = 5;
    pub const PARAM_DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");
    pub const TYPE_HOTKEY_ID: u32 = u32::from_be_bytes(*b"hkid");
    pub const SIGNATURE: u32 = u32::from_be_bytes(*b"IRIS");
    pub const HOTKEY_EXISTS: OSStatus = -9878;

    pub type Handler = extern "C" fn(EventHandlerCallRef, EventRef, *mut c_void) -> OSStatus;

    #[link(name = "Carbon", kind = "framework")]
    unsafe extern "C" {
        pub fn GetApplicationEventTarget() -> EventTargetRef;
        pub fn InstallEventHandler(target: EventTargetRef, handler: Handler, count: u32, types: *const EventTypeSpec,
                                   user: *mut c_void, out: *mut EventHandlerRef) -> OSStatus;
        pub fn RegisterEventHotKey(code: u32, modifiers: u32, id: EventHotKeyID, target: EventTargetRef, options: u32,
                                   out: *mut EventHotKeyRef) -> OSStatus;
        pub fn UnregisterEventHotKey(key: EventHotKeyRef) -> OSStatus;
        pub fn GetEventParameter(event: EventRef, name: u32, kind: u32, actual: *mut u32, size: usize, actual_size: *mut usize,
                                 data: *mut c_void) -> OSStatus;
    }
}

#[cfg(target_os = "macos")]
extern "C" fn on_hotkey(_call: mac_carbon::EventHandlerCallRef, event: mac_carbon::EventRef, _user: *mut std::ffi::c_void) -> mac_carbon::OSStatus {
    let mut id = mac_carbon::EventHotKeyID::default();
    let status = unsafe {
        mac_carbon::GetEventParameter(event, mac_carbon::PARAM_DIRECT_OBJECT, mac_carbon::TYPE_HOTKEY_ID, std::ptr::null_mut(),
                                      std::mem::size_of::<mac_carbon::EventHotKeyID>(), std::ptr::null_mut(), &mut id as *mut _ as *mut _)
    };
    if status == 0 && id.signature == mac_carbon::SIGNATURE {
        let action = if id.id == Action::QuickFix as u32 { Action::QuickFix } else { Action::Open };
        schedule_dispatch(action);
    }
    0
}

/// Windows: `RegisterHotKey` against a message-only window for `Trigger::Keys`, plus a dedicated
/// thread running `WH_KEYBOARD_LL` (with its own Win32 message loop so it never hits
/// `LowLevelHooksTimeout`) for `Trigger::TapTwice` and `Trigger::Hold`.
#[cfg(windows)]
mod win {
    use super::{Action, APP_CX, GestureDetector, GestureOutcome, HOLD_DURATION, RecorderSignal, dispatch};
    use crate::store::{carbon, KeyCombo, SingleKey, Trigger};
    use std::sync::{Mutex, OnceLock};
    use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, AtomicUsize, Ordering};
    use std::time::Instant;
    use windows::core::w;
    use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, CreateWindowExW, DefWindowProcW, DispatchMessageW, FindWindowExW, GetForegroundWindow, GetMessageW, KBDLLHOOKSTRUCT, KillTimer,
        PostMessageW, RegisterClassW, SetTimer, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, HHOOK, HWND_MESSAGE, MSG,
        WH_KEYBOARD_LL, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_HOTKEY, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER,
        WNDCLASSW,
    };

    const TAKEN: u32 = 1409;
    const SHOW_SETTINGS: u32 = WM_APP + 7;
    const GESTURE_OPEN: u32 = WM_APP + 8;
    const GESTURE_QUICK: u32 = WM_APP + 9;

    thread_local! {
        static WINDOW: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
    }

    static SHARED_HWND: AtomicIsize = AtomicIsize::new(0);
    static HOOK_STARTED: AtomicBool = AtomicBool::new(false);
    static HOOK_ACTIVE: AtomicBool = AtomicBool::new(false);
    static HOOK_HOLD_GEN: AtomicU64 = AtomicU64::new(0);
    /// Actual timer ID returned by `SetTimer(None, 0, ...)` (Win32 ignores caller-supplied IDs when `hWnd` is `None`).
    static HOOK_TIMER_ID: AtomicUsize = AtomicUsize::new(0);
    static HOOK_STATE: OnceLock<Mutex<(GestureTarget, GestureDetector)>> = OnceLock::new();

    pub(super) enum GestureTarget {
        Paused,
        Global { open: Trigger, quick: Option<Trigger> },
        Recorder { hwnd: isize, tx: async_channel::Sender<Trigger> },
    }

    impl GestureTarget {
        fn listening(&self) -> bool {
            match self {
                Self::Paused => false,
                Self::Global { .. } => true,
                Self::Recorder { hwnd, .. } => unsafe { GetForegroundWindow().0 as isize == *hwnd },
            }
        }

        fn wants_hold(&self, key: SingleKey) -> bool {
            match self {
                Self::Paused => false,
                Self::Global { open, quick } => *open == Trigger::Hold(key) || *quick == Some(Trigger::Hold(key)),
                Self::Recorder { .. } => true,
            }
        }

        fn fire(&self, trigger: Trigger) {
            match self {
                Self::Recorder { tx, .. } => { let _ = tx.try_send(trigger); }
                Self::Global { open, .. } if *open == trigger => post_action(Action::Open),
                Self::Global { quick, .. } if *quick == Some(trigger) => post_action(Action::QuickFix),
                _ => {}
            }
        }
    }

    // One channel per recording. Switching cards or cancelling drops the sender, invalidating
    // even an already queued gesture. GPUI still handles ordinary key combinations and keycaps.
    pub fn start_recorder(hwnd: HWND, on_signal: std::rc::Rc<dyn Fn(RecorderSignal)>, cx: &gpui::App) {
        let (tx, rx) = async_channel::bounded(1);
        sync_gestures(GestureTarget::Recorder { hwnd: hwnd.0 as isize, tx });
        cx.foreground_executor().spawn(async move {
            while let Ok(trigger) = rx.recv().await {
                if !rx.is_closed() && unsafe { GetForegroundWindow() } == hwnd {
                    on_signal(RecorderSignal::Gesture(trigger));
                }
            }
        }).detach();
    }

    fn disarm_hold_timer() {
        let id = HOOK_TIMER_ID.swap(0, Ordering::SeqCst);
        if id != 0 {
            unsafe { let _ = KillTimer(None, id); }
        }
    }

    fn hook_state() -> &'static Mutex<(GestureTarget, GestureDetector)> {
        HOOK_STATE.get_or_init(|| Mutex::new((GestureTarget::Paused, GestureDetector::new())))
    }

    fn run(f: impl FnOnce(&mut gpui::App) + 'static) {
        APP_CX.with(|cell| {
            if let Some(acx) = cell.borrow().clone() {
                let inner = acx.clone();
                acx.foreground_executor().spawn(async move { let _ = inner.update(f); }).detach();
            }
        });
    }

    fn class() -> Vec<u16> {
        format!("IrisHotkeys-{}", crate::store::bundle_id()).encode_utf16().chain([0]).collect()
    }

    static INSTANCE_MUTEX: OnceLock<isize> = OnceLock::new();

    pub fn already_running() -> bool {
        let mutex_name: Vec<u16> = format!("Local\\IrisInstance-{}", crate::store::bundle_id())
            .encode_utf16()
            .chain([0])
            .collect();
        let class = class();
        unsafe {
            if let Ok(handle) = CreateMutexW(None, false, windows::core::PCWSTR(mutex_name.as_ptr())) {
                let existed = GetLastError() == ERROR_ALREADY_EXISTS;
                if existed {
                    let _ = CloseHandle(handle);
                    let deadline = Instant::now() + std::time::Duration::from_secs(10);
                    while Instant::now() < deadline {
                        if let Ok(h) = FindWindowExW(Some(HWND_MESSAGE), None, windows::core::PCWSTR(class.as_ptr()), None)
                            && !h.0.is_null()
                        {
                            let _ = PostMessageW(Some(h), SHOW_SETTINGS, WPARAM(0), LPARAM(0));
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(100));
                    }
                    return true;
                }
                let _ = INSTANCE_MUTEX.set(handle.0 as isize);
                return false;
            }
            match FindWindowExW(Some(HWND_MESSAGE), None, windows::core::PCWSTR(class.as_ptr()), None) {
                Ok(h) if !h.0.is_null() => {
                    let _ = PostMessageW(Some(h), SHOW_SETTINGS, WPARAM(0), LPARAM(0));
                    true
                }
                _ => false,
            }
        }
    }

    unsafe extern "system" fn proc_(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if msg == SHOW_SETTINGS {
            run(|cx| crate::app::reopen_default_window(cx));
            return LRESULT(0);
        }
        if msg == WM_HOTKEY {
            let action = if wparam.0 == Action::QuickFix as usize { Action::QuickFix } else { Action::Open };
            eprintln!("hotkey: {action:?} pressed");
            run(move |cx| dispatch(action, cx));
            return LRESULT(0);
        }
        if msg == GESTURE_OPEN || msg == GESTURE_QUICK {
            let action = if msg == GESTURE_QUICK { Action::QuickFix } else { Action::Open };
            run(move |cx| dispatch(action, cx));
            return LRESULT(0);
        }
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    fn window() -> HWND {
        let made = WINDOW.with(|w| w.get());
        if made != 0 {
            return HWND(made as _);
        }
        unsafe {
            let instance = GetModuleHandleW(None).unwrap_or_default();
            let name = class();
            let class = WNDCLASSW { lpfnWndProc: Some(proc_), hInstance: instance.into(), lpszClassName: windows::core::PCWSTR(name.as_ptr()), ..Default::default() };
            RegisterClassW(&class);
            let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), windows::core::PCWSTR(name.as_ptr()), w!("Iris shortcuts"), WINDOW_STYLE(0), 0, 0, 0, 0,
                Some(HWND_MESSAGE), None, Some(instance.into()), None).unwrap_or_default();
            WINDOW.with(|w| w.set(hwnd.0 as isize));
            SHARED_HWND.store(hwnd.0 as isize, Ordering::SeqCst);
            hwnd
        }
    }

    fn other_mods_down(except_vk: u32) -> bool {
        const MOD_VKS: [u32; 8] = [0xA0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5, 0x5B, 0x5C];
        MOD_VKS.iter().any(|&vk| vk != except_vk && (unsafe { GetAsyncKeyState(vk as i32) } as u16 & 0x8000) != 0)
    }

    fn post_action(action: Action) {
        let raw = SHARED_HWND.load(Ordering::SeqCst);
        if raw != 0 {
            let msg = if action == Action::QuickFix { GESTURE_QUICK } else { GESTURE_OPEN };
            unsafe { let _ = PostMessageW(Some(HWND(raw as _)), msg, WPARAM(0), LPARAM(0)); }
        }
    }

    unsafe extern "system" fn ll_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code >= 0 && HOOK_ACTIVE.load(Ordering::Relaxed) {
            let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
            let msg = wparam.0 as u32;
            let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
            let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
            if is_down || is_up {
                let (target, detector) = &mut *hook_state().lock().unwrap();
                if !target.listening() {
                    detector.reset();
                } else if let Some(key) = SingleKey::from_win_vk(info.vkCode) {
                    let now = Instant::now();
                    let outcome = if is_down {
                        detector.on_modifier_down(key, now, other_mods_down(info.vkCode), target.wants_hold(key))
                    } else {
                        disarm_hold_timer();
                        detector.on_modifier_up(key, now)
                    };
                    match outcome {
                        GestureOutcome::None => {}
                        GestureOutcome::Fired(trigger) => target.fire(trigger),
                        GestureOutcome::ArmHold { generation, .. } => {
                            HOOK_HOLD_GEN.store(generation, Ordering::SeqCst);
                            disarm_hold_timer();
                            let id = unsafe { SetTimer(None, 0, HOLD_DURATION.as_millis() as u32, None) };
                            if id != 0 {
                                HOOK_TIMER_ID.store(id, Ordering::SeqCst);
                            }
                        }
                    }
                } else if is_down {
                    disarm_hold_timer();
                    detector.on_other_key_down();
                }
            }
        }
        unsafe { CallNextHookEx(Some(HHOOK::default()), code, wparam, lparam) }
    }

    static HOOK_OK: AtomicBool = AtomicBool::new(true);

    pub fn hook_ready() -> bool {
        HOOK_OK.load(Ordering::SeqCst)
    }

    pub(super) fn sync_gestures(target: GestureTarget) {
        let active = !matches!(target, GestureTarget::Paused);
        {
            let mut st = hook_state().lock().unwrap();
            st.0 = target;
            st.1.reset();
        }
        HOOK_ACTIVE.store(active, Ordering::SeqCst);
        if active && !HOOK_STARTED.swap(true, Ordering::SeqCst) {
            std::thread::spawn(|| unsafe {
                let Ok(hook) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_hook), None, 0) else {
                    eprintln!("hotkey: WH_KEYBOARD_LL failed");
                    HOOK_OK.store(false, Ordering::SeqCst);
                    HOOK_STARTED.store(false, Ordering::SeqCst);
                    return;
                };
                HOOK_OK.store(true, Ordering::SeqCst);
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let active_timer = HOOK_TIMER_ID.load(Ordering::SeqCst);
                    if msg.message == WM_TIMER && active_timer != 0 && msg.wParam.0 == active_timer {
                        disarm_hold_timer();
                        if HOOK_ACTIVE.load(Ordering::Relaxed) {
                            let gen_id = HOOK_HOLD_GEN.load(Ordering::SeqCst);
                            let (target, detector) = &mut *hook_state().lock().unwrap();
                            if target.listening() && let GestureOutcome::Fired(trigger) = detector.on_hold_timer(gen_id) {
                                target.fire(trigger);
                            }
                        }
                        continue;
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                let _ = UnhookWindowsHookEx(hook);
            });
        }
    }

    fn vk(k: KeyCombo) -> Option<u32> {
        let name = crate::keys::key_name(k.key_code);
        let mut chars = name.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) if c.is_ascii_uppercase() || c.is_ascii_digit() => Some(c as u32),
            _ => match name.as_str() {
                "Space" => Some(0x20),
                "↩" => Some(0x0D),
                "⇥" => Some(0x09),
                "esc" => Some(0x1B),
                "⌫" => Some(0x08),
                f if f.starts_with('F') => f[1..].parse::<u32>().ok().filter(|n| (1..=24).contains(n)).map(|n| 0x6F + n),
                _ => None,
            },
        }
    }

    fn mods(k: KeyCombo) -> HOT_KEY_MODIFIERS {
        let mut m = MOD_NOREPEAT;
        for (bit, flag) in [(carbon::CONTROL, MOD_CONTROL), (carbon::OPTION, MOD_ALT), (carbon::SHIFT, MOD_SHIFT), (carbon::CMD, MOD_WIN)] {
            if k.modifiers & bit != 0 {
                m |= flag;
            }
        }
        m
    }

    pub enum RegErr {
        Taken,
        Other(String),
    }

    pub fn register(k: KeyCombo, id: i32) -> Result<(), RegErr> {
        let Some(code) = vk(k) else {
            return Err(RegErr::Other(format!("unmapped key code {}", k.key_code)));
        };
        let hwnd = window();
        if hwnd.0.is_null() {
            return Err(RegErr::Other("no message window".into()));
        }
        unsafe {
            RegisterHotKey(Some(hwnd), id, mods(k), code).map_err(|err| {
                if err.code() == windows::core::HRESULT::from_win32(TAKEN) {
                    RegErr::Taken
                } else {
                    RegErr::Other(format!("{err}"))
                }
            })
        }
    }

    pub fn listen() {
        let _ = window();
    }

    pub fn unregister(id: i32) {
        unsafe {
            let _ = UnregisterHotKey(Some(window()), id);
        }
    }
}

thread_local! {
    #[cfg(target_os = "macos")]
    static REGISTERED: RefCell<Vec<mac_carbon::EventHotKeyRef>> = const { RefCell::new(Vec::new()) };
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
}

/// Registers the shortcuts from the settings (dropping any registered before). Returns whether
/// the open shortcut is taken by another app (or its tap listener couldn't start).
pub fn apply(open: Trigger, quick_fix: Option<Trigger>) -> bool {
    CONFIG.with(|c| c.set((open, quick_fix)));
    let needs_tap = open.needs_tap_listener() || quick_fix.is_some_and(Trigger::needs_tap_listener);

    #[cfg(target_os = "macos")]
    unsafe {
        if !INSTALLED.with(|i| i.get()) {
            let spec = mac_carbon::EventTypeSpec {
                event_class: mac_carbon::EVENT_CLASS_KEYBOARD,
                event_kind: mac_carbon::EVENT_HOTKEY_PRESSED,
            };
            let status = mac_carbon::InstallEventHandler(
                mac_carbon::GetApplicationEventTarget(),
                on_hotkey,
                1,
                &spec,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            if status == 0 {
                INSTALLED.with(|i| i.set(true));
            } else {
                eprintln!("hotkey: InstallEventHandler failed ({status})");
            }
        }
        REGISTERED.with(|r| {
            for k in r.borrow_mut().drain(..) {
                mac_carbon::UnregisterEventHotKey(k);
            }
        });
        let register = |combo: KeyCombo, action: Action| -> mac_carbon::OSStatus {
            let mut out: mac_carbon::EventHotKeyRef = std::ptr::null_mut();
            let id = mac_carbon::EventHotKeyID { signature: mac_carbon::SIGNATURE, id: action as u32 };
            let status = mac_carbon::RegisterEventHotKey(combo.key_code, combo.modifiers, id, mac_carbon::GetApplicationEventTarget(), 0, &mut out);
            if status == 0 {
                REGISTERED.with(|r| r.borrow_mut().push(out));
            }
            status
        };
        let mut taken = false;
        if let Trigger::Keys(combo) = open {
            let open_status = register(combo, Action::Open);
            taken = open_status != 0;
            if open_status != 0 && open_status != mac_carbon::HOTKEY_EXISTS {
                eprintln!("hotkey: open shortcut registration failed ({open_status})");
            }
        }
        if let Some(Trigger::Keys(q)) = quick_fix {
            let q_status = register(q, Action::QuickFix);
            if q_status != 0 {
                eprintln!("hotkey: quick-fix shortcut registration failed ({q_status})");
            }
        }
        let tap_ok = mac_tap::sync(needs_tap && !PAUSED.with(|p| p.get()));
        TAP_READY.with(|r| r.set(tap_ok));
        if open.needs_tap_listener() && !tap_ok {
            taken = true;
        }
        taken
    }
    #[cfg(windows)]
    {
        let _ = &INSTALLED;
        win::unregister(Action::Open as i32);
        win::unregister(Action::QuickFix as i32);
        let taken = match open {
            Trigger::Keys(combo) => match win::register(combo, Action::Open as i32) {
                Ok(()) => false,
                Err(win::RegErr::Taken) => true,
                Err(win::RegErr::Other(err)) => {
                    eprintln!("hotkey: open shortcut registration failed ({err})");
                    true
                }
            },
            _ => false,
        };
        if let Some(Trigger::Keys(q)) = quick_fix
            && let Err(err) = win::register(q, Action::QuickFix as i32)
        {
            match err {
                win::RegErr::Taken => eprintln!("hotkey: quick-fix shortcut is taken by another app"),
                win::RegErr::Other(msg) => eprintln!("hotkey: quick-fix shortcut registration failed ({msg})"),
            }
        }
        win::sync_gestures(if needs_tap && !PAUSED.with(|p| p.get()) {
            win::GestureTarget::Global { open, quick: quick_fix }
        } else {
            win::GestureTarget::Paused
        });
        TAP_READY.with(|r| r.set(win::hook_ready()));
        taken
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (open, quick_fix, needs_tap);
        false
    }
}

/// Registers the shortcuts and runs their handlers when they're pressed.
pub fn start(cx: &mut App) {
    let s = crate::app::settings();
    crate::app::tell_keys();
    APP_CX.with(|cell| *cell.borrow_mut() = Some(cx.to_async()));
    if crate::textbridge::under_test() {
        return;
    }
    let taken = apply(s.open_shortcut, s.quick_fix_shortcut);
    let keys = crate::keys::trigger_inline(s.open_shortcut);
    eprintln!("hotkey: {keys} {}", if taken { "is taken by another app" } else { "registered" });
    crate::app::set_shortcut_taken(taken);
}

/// Lets go of the shortcuts while a recorder listens, so the current keys can be pressed again
/// (`HotkeyCenter.setPaused`), and takes them back after. Never under test.
pub fn set_paused(paused: bool) {
    PAUSED.with(|p| p.set(paused));
    if crate::textbridge::under_test() {
        return;
    }
    if paused {
        #[cfg(target_os = "macos")]
        {
            REGISTERED.with(|r| {
                for k in r.borrow_mut().drain(..) {
                    unsafe { mac_carbon::UnregisterEventHotKey(k) };
                }
            });
            mac_tap::sync(false);
        }
        #[cfg(windows)]
        {
            win::unregister(Action::Open as i32);
            win::unregister(Action::QuickFix as i32);
            win::sync_gestures(win::GestureTarget::Paused);
        }
    } else {
        refresh();
    }
}

/// Registers the shortcuts as saved now (after a recorder saved new keys, or Restore
/// defaults), and tells the slip and setup which keys they are. Never registers under test.
pub fn refresh() {
    let s = crate::app::settings();
    crate::app::tell_keys();
    if crate::textbridge::under_test() {
        return;
    }
    let taken = apply(s.open_shortcut, s.quick_fix_shortcut);
    crate::app::set_shortcut_taken(taken);
}

/// Whether no other app holds `trigger` (`HotkeyCenter.isAvailable`): registered for a moment and
/// let go for `Trigger::Keys`; `TapTwice` and `Hold` don't register with Carbon so they're checked
/// via `Problem::check_trigger`.
pub fn is_available(trigger: Trigger) -> bool {
    let Trigger::Keys(combo) = trigger else {
        return true;
    };
    if crate::textbridge::under_test() {
        return true;
    }
    #[cfg(target_os = "macos")]
    unsafe {
        let mut out: mac_carbon::EventHotKeyRef = std::ptr::null_mut();
        let id = mac_carbon::EventHotKeyID { signature: mac_carbon::SIGNATURE, id: 99 };
        let status = mac_carbon::RegisterEventHotKey(combo.key_code, combo.modifiers, id, mac_carbon::GetApplicationEventTarget(), 0, &mut out);
        if status == 0 {
            mac_carbon::UnregisterEventHotKey(out);
        }
        status == 0
    }
    #[cfg(windows)]
    {
        let free = win::register(combo, 99).is_ok();
        win::unregister(99);
        free
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = combo;
        true
    }
}

#[cfg(windows)]
pub fn already_running() -> bool {
    win::already_running()
}

#[cfg(windows)]
pub fn listen() {
    win::listen()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tap_twice_fires_on_clean_double_tap_only() {
        let mut g = GestureDetector::new();
        let t0 = Instant::now();
        assert_eq!(g.on_modifier_down(SingleKey::RightOption, t0, false, false), GestureOutcome::None);
        assert_eq!(g.on_modifier_up(SingleKey::RightOption, t0 + Duration::from_millis(80)), GestureOutcome::None);
        assert_eq!(g.on_modifier_down(SingleKey::RightOption, t0 + Duration::from_millis(200), false, false), GestureOutcome::None);
        assert_eq!(
            g.on_modifier_up(SingleKey::RightOption, t0 + Duration::from_millis(270)),
            GestureOutcome::Fired(Trigger::TapTwice(SingleKey::RightOption))
        );
    }

    #[test]
    fn tap_twice_distinguishes_left_and_right_and_rejects_slow_taps() {
        let mut g = GestureDetector::new();
        let t0 = Instant::now();
        // Left then Right does NOT fire.
        g.on_modifier_down(SingleKey::LeftOption, t0, false, false);
        g.on_modifier_up(SingleKey::LeftOption, t0 + Duration::from_millis(50));
        g.on_modifier_down(SingleKey::RightOption, t0 + Duration::from_millis(120), false, false);
        assert_eq!(g.on_modifier_up(SingleKey::RightOption, t0 + Duration::from_millis(180)), GestureOutcome::None);

        // Hold > 300 ms cancels tap.
        g.reset();
        g.on_modifier_down(SingleKey::RightOption, t0, false, false);
        g.on_modifier_up(SingleKey::RightOption, t0 + Duration::from_millis(350));
        g.on_modifier_down(SingleKey::RightOption, t0 + Duration::from_millis(420), false, false);
        assert_eq!(g.on_modifier_up(SingleKey::RightOption, t0 + Duration::from_millis(480)), GestureOutcome::None);

        // Gap > 400 ms cancels tap.
        g.reset();
        g.on_modifier_down(SingleKey::RightOption, t0, false, false);
        g.on_modifier_up(SingleKey::RightOption, t0 + Duration::from_millis(60));
        g.on_modifier_down(SingleKey::RightOption, t0 + Duration::from_millis(520), false, false);
        assert_eq!(g.on_modifier_up(SingleKey::RightOption, t0 + Duration::from_millis(580)), GestureOutcome::None);
    }

    #[test]
    fn other_key_cancels_both_tap_twice_and_hold() {
        let mut g = GestureDetector::new();
        let t0 = Instant::now();
        // Intervening letter between two taps cancels TapTwice.
        g.on_modifier_down(SingleKey::RightOption, t0, false, false);
        g.on_modifier_up(SingleKey::RightOption, t0 + Duration::from_millis(50));
        g.on_other_key_down();
        g.on_modifier_down(SingleKey::RightOption, t0 + Duration::from_millis(120), false, false);
        assert_eq!(g.on_modifier_up(SingleKey::RightOption, t0 + Duration::from_millis(180)), GestureOutcome::None);

        // Intervening letter while holding cancels Hold.
        g.reset();
        let arm = g.on_modifier_down(SingleKey::RightOption, t0, false, true);
        let GestureOutcome::ArmHold { generation, .. } = arm else { panic!("expected ArmHold") };
        g.on_other_key_down();
        assert_eq!(g.on_hold_timer(generation), GestureOutcome::None);
    }

    #[test]
    fn hold_fires_at_450ms_and_release_does_not_double_fire() {
        let mut g = GestureDetector::new();
        let t0 = Instant::now();
        let arm = g.on_modifier_down(SingleKey::RightOption, t0, false, true);
        let GestureOutcome::ArmHold { generation, duration, .. } = arm else { panic!("expected ArmHold") };
        assert_eq!(duration, HOLD_DURATION);
        assert_eq!(g.on_hold_timer(generation), GestureOutcome::Fired(Trigger::Hold(SingleKey::RightOption)));
        // Releasing after hold fired does not count as a tap.
        assert_eq!(g.on_modifier_up(SingleKey::RightOption, t0 + Duration::from_millis(500)), GestureOutcome::None);

        // Releasing before timer expires cancels Hold cleanly.
        g.reset();
        let arm = g.on_modifier_down(SingleKey::LeftControl, t0, false, true);
        let GestureOutcome::ArmHold { generation, .. } = arm else { panic!("expected ArmHold") };
        g.on_modifier_up(SingleKey::LeftControl, t0 + Duration::from_millis(200));
        assert_eq!(g.on_hold_timer(generation), GestureOutcome::None);
    }
}
