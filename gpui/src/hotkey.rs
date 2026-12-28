//! The global shortcuts (`HotkeyCenter` in the Swift app): Open Iris and Quick Fix, supporting
//! three trigger kinds:
//! - `Trigger::Keys(KeyCombo)`: Carbon `RegisterEventHotKey` on macOS, `RegisterHotKey` on Windows.
//! - `Trigger::TapTwice(SingleKey)` and `Trigger::Hold(SingleKey)`: listen-only `CGEventTap` on
//!   macOS (`kCGSessionEventTap`, `flagsChanged` only — never reading typed letters; chords and
//!   Control-clicks are cancelled via `CGEventSource` activity counters/timestamps) and a
//!   dedicated-thread `WH_KEYBOARD_LL` hook on Windows.
//!
//! When Settings › Shortcuts is frontmost and Try Bench is active, `set_stage_router` intercepts
//! fired shortcuts so pressing your real keys runs the Try Bench stage instead of opening the real
//! floating panel.
//!
//! Never registers global hotkeys under test (`IRIS_CONTROL` / `--on-display`): tests drive the
//! handlers directly so they never collide with the installed Iris.

use crate::record::{KeysWhy, Line};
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

    pub fn is_hold_armed(&self, generation: u64) -> bool {
        self.down.is_some_and(|(_, _, g)| g == generation) && !self.dirty && !self.hold_fired
    }

    pub fn on_hold_timer(&mut self, generation: u64) -> GestureOutcome {
        self.on_hold_timer_checked(generation, false)
    }

    /// Fires Hold for `generation` unless `interfered` (a key press or mouse click landed while
    /// holding). Stale timers from an earlier press are ignored without touching newer presses.
    pub fn on_hold_timer_checked(&mut self, generation: u64, interfered: bool) -> GestureOutcome {
        if let Some((key, _, g)) = self.down
            && g == generation
            && !self.dirty
            && !self.hold_fired
        {
            if interfered {
                self.dirty = true;
                self.last_tap = None;
                return GestureOutcome::None;
            }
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

/// Whether the system is delivering modifier taps and holds to Iris.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ListenerStatus {
    #[default]
    Ready,
    /// macOS Accessibility permission isn't granted yet (setup handles this).
    NeedsAccessibility,
    /// macOS Accessibility is granted, yet the tap failed and Input Monitoring isn't enabled.
    NeedsInputMonitoring,
    /// macOS reports Input Monitoring granted, yet the tap still can't start until Iris reopens.
    NeedsRelaunch,
    /// Windows low-level keyboard hook couldn't start.
    Unavailable,
}

/// Why macOS gives Iris no listener. `says_allowed` is macOS's own answer about Input Monitoring:
/// it's the one from when Iris started, and with every app allowed it's yes without anyone turning
/// Input Monitoring on. So once only some apps are allowed (`only_some`) it says nothing, and what's
/// missing is Input Monitoring itself: reopening Iris wouldn't help.
#[cfg(any(target_os = "macos", test))]
fn blocked_by(trusted: bool, says_allowed: bool, only_some: bool) -> ListenerStatus {
    if !trusted {
        ListenerStatus::NeedsAccessibility
    } else if says_allowed && !only_some {
        ListenerStatus::NeedsRelaunch
    } else {
        ListenerStatus::NeedsInputMonitoring
    }
}

/// Who answers to a shortcut before Iris does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holder {
    /// One of macOS's own shortcuts (System Settings › Keyboard), as it stands now. Being on that
    /// list doesn't prove macOS keeps the keys from Iris, so this one is a warning, never a refusal.
    System,
    /// Another app that keeps the keys to itself.
    App,
}

/// A saved shortcut that something else answers to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Conflict {
    pub action: Action,
    pub trigger: Trigger,
    pub by: Holder,
}

/// Open Iris's conflict, then Quick Fix's.
pub type Conflicts = [Option<Conflict>; 2];

/// What to tell the person about each shortcut. Taps and holds are watched, never registered, so
/// no app can hold them.
pub(crate) fn find_conflicts(open: Trigger, quick: Option<Trigger>, mut holder: impl FnMut(KeyCombo) -> Option<Holder>) -> Conflicts {
    [(Action::Open, Some(open)), (Action::QuickFix, quick)].map(|(action, trigger)| {
        let trigger = trigger?;
        let Trigger::Keys(combo) = trigger else { return None };
        holder(combo).map(|by| Conflict { action, trigger, by })
    })
}

/// Whether one of macOS's own shortcuts (`code`, `modifiers` as `CopySymbolicHotKeys` lists them)
/// is `combo`. macOS marks fn + letter shortcuts and every function key with an extra fn bit: on a
/// letter it means fn has to be held too, which no Iris shortcut asks for; on F1 to F12 it says nothing.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn is_system_shortcut(code: u32, modifiers: u32, combo: KeyCombo) -> bool {
    use crate::store::carbon::{CMD, CONTROL, OPTION, SHIFT};
    const FN: u32 = 0x20000;
    const F1_TO_F12: [u32; 12] = [122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111];
    let ours = CMD | SHIFT | OPTION | CONTROL;
    code == combo.key_code
        && modifiers & ours == combo.modifiers & ours
        && (modifiers & FN == 0 || F1_TO_F12.contains(&code))
}

/// One press of the key a tap or hold is made of, followed while macOS hides key presses (someone is
/// typing a password) on a Mac that counts them late. The listener hears nothing then, and the counts
/// come up to half a second after the press, too late and too rough to tell ⌃C twice from control
/// tapped twice, or a letter typed just before from one typed in between. What stays exact is when
/// anything at all was last pressed (`HIDIdleTime`): not what, only when. As long as that's this
/// very press, nothing else was. Times are nanoseconds since the Mac started.
#[cfg(any(target_os = "macos", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LonePress {
    at: u64,
    /// It was the last input when it was looked at first.
    known: bool,
    /// The first other input seen since.
    other: Option<u64>,
    looked: u64,
}

#[cfg(any(target_os = "macos", test))]
impl LonePress {
    /// How far apart the same press may read.
    const SAME: u64 = 3_000_000;
    /// Longer than this unwatched, and a press could have been missed: the next press of the key
    /// hides it.
    const BLIND: u64 = 40_000_000;

    fn same(a: u64, b: u64) -> bool {
        a.abs_diff(b) <= Self::SAME
    }

    pub fn new(at: u64, last_input: u64) -> Self {
        Self { at, known: Self::same(at, last_input), other: None, looked: at }
    }

    pub fn look(&mut self, now: u64, last_input: u64) {
        if self.other.is_none() && !Self::same(self.at, last_input) {
            self.other = Some(last_input);
        }
        self.looked = now;
    }

    /// Nothing else was pressed, moved or scrolled up to the last look.
    pub fn alone(&self) -> bool {
        self.known && self.other.is_none()
    }

    /// The key came up at `at`, heard now.
    pub fn released(&mut self, at: u64, now: u64, last_input: u64) {
        self.look(now, last_input);
        self.known &= now.saturating_sub(at) <= Self::BLIND;
    }

    /// The key went down again at `next`, which is no other input. From here on `alone` is about the
    /// time up to then.
    pub fn pressed_again(&mut self, next: u64) {
        self.known &= self.other.is_none_or(|o| Self::same(o, next)) && next.saturating_sub(self.looked) <= Self::BLIND;
        self.other = None;
    }
}

/// Snapshot of system-wide key-down and mouse-down event counts, used on macOS to cancel modifier
/// chords (like ⌃A, ⌃→, or Control-click) while macOS hides key presses from the listener, as when a
/// password is typed. Only then, and at once only before macOS 27: from there on the counts come up
/// to half a second late, so a letter typed just before a double tap is counted in the middle of it
/// (`LonePress`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ActivitySnapshot {
    pub key_down_combined: u32,
    pub key_down_hid: u32,
    pub left_mouse_combined: u32,
    pub left_mouse_hid: u32,
    pub right_mouse_combined: u32,
    pub right_mouse_hid: u32,
}

/// Pure rule deciding whether any key press or mouse click interfered with a modifier tap/hold
/// between `start` (captured when the modifier went down) and now, by the counts. With keys not
/// `hidden` the listener has heard for itself whatever came between, and the counts say nothing.
///
/// Checking both the integer counter snapshot AND `min_seconds_since_last <= elapsed_secs`
/// prevents both false positives from keys typed immediately *before* the modifier and false
/// negatives if a key landed in the brief delay before the modifier-down callback ran.
pub(crate) fn interfered_since(
    hidden: bool,
    start: ActivitySnapshot,
    now: ActivitySnapshot,
    min_seconds_since_last: f64,
    elapsed_secs: f64,
) -> bool {
    hidden && (now != start || (min_seconds_since_last.is_finite() && min_seconds_since_last <= elapsed_secs))
}

/// Whether there has been input since the Windows keyboard hook last saw a key (`GetTickCount`
/// milliseconds, which wrap every 49 days; the slack is the clock's own step).
#[cfg(any(windows, test))]
pub(crate) fn input_went_unseen(last_input: u32, last_seen: u32) -> bool {
    const SLACK_MS: i32 = 50;
    last_input.wrapping_sub(last_seen) as i32 > SLACK_MS
}

thread_local! {
    static APP_CX: RefCell<Option<AsyncApp>> = const { RefCell::new(None) };
    static STAGE_ROUTER: RefCell<Option<StageRouter>> = const { RefCell::new(None) };
    static PAUSED: Cell<bool> = const { Cell::new(false) };
    static CONFIG: Cell<(Trigger, Option<Trigger>)> = const {
        Cell::new((Trigger::Keys(KeyCombo::OPEN), Some(crate::keys::quick_fix_default_trigger())))
    };
    static LISTENER_STATUS: Cell<ListenerStatus> = const { Cell::new(ListenerStatus::Ready) };
    static PRETEND_LISTENER: Cell<Option<ListenerStatus>> = const { Cell::new(None) };
    static CONFLICTS: Cell<Conflicts> = const { Cell::new([None; 2]) };
    static PRETEND_CONFLICT: Cell<[Option<Holder>; 2]> = const { Cell::new([None; 2]) };
    static LAST_RECHECK: Cell<Option<Instant>> = const { Cell::new(None) };
    static RETRYING: Cell<bool> = const { Cell::new(false) };
    /// Shortcuts on macOS's list that reached Iris all the same.
    static CAME_THROUGH: RefCell<Vec<KeyCombo>> = const { RefCell::new(vec![]) };
}

/// Registers an optional stage interceptor (Try Bench on Settings › Shortcuts).
/// Return `true` from `f` when the stage consumed the shortcut so the floating panel does not open.
pub fn set_stage_router(f: Option<StageRouter>) {
    STAGE_ROUTER.with(|r| *r.borrow_mut() = f);
}

fn set_listener_status(status: ListenerStatus) {
    let changed = LISTENER_STATUS.with(|s| s.replace(status) != status);
    if changed {
        crate::record::say(Line::Keys(match status {
            ListenerStatus::Ready => KeysWhy::Listening,
            ListenerStatus::NeedsAccessibility => KeysWhy::NeedsAccessibility,
            ListenerStatus::NeedsInputMonitoring => KeysWhy::NeedsInputMonitoring,
            ListenerStatus::NeedsRelaunch => KeysWhy::NeedsReopening,
            ListenerStatus::Unavailable => KeysWhy::NoListener,
        }));
        crate::app::notify_settings();
    }
}

fn set_conflicts(now: Conflicts) {
    let before = CONFLICTS.with(|c| c.replace(now));
    if before != now {
        for (was, is) in before.iter().zip(&now).filter(|(was, is)| was != is) {
            match is.or(*was).map(|c| c.action) {
                Some(Action::Open) if is.is_some() => crate::record::say(Line::Keys(KeysWhy::OpenTaken)),
                Some(Action::QuickFix) if is.is_some() => crate::record::say(Line::Keys(KeysWhy::QuickFixTaken)),
                _ => crate::record::say(Line::Keys(KeysWhy::Listening)),
            }
        }
        crate::app::notify_settings();
    }
    if held_by_an_app(now) {
        retry_while_taken();
    }
}

fn held_by_an_app(conflicts: Conflicts) -> bool {
    conflicts.iter().flatten().any(|c| c.by == Holder::App)
}

/// A press came through, so macOS doesn't keep this shortcut to itself, whatever its list says:
/// Iris stops warning about it.
#[cfg(target_os = "macos")]
fn press_came_through(action: Action) {
    let now = conflicts();
    if let Some(Conflict { trigger: Trigger::Keys(combo), by: Holder::System, .. }) = now.into_iter().flatten().find(|c| c.action == action) {
        CAME_THROUGH.with(|h| h.borrow_mut().push(combo));
        set_conflicts(now.map(|c| c.filter(|c| c.action != action)));
    }
}

/// While another app holds a shortcut, asks for it again every few seconds, so quitting that app is
/// all it takes to get Iris's keys back. Nothing runs while the shortcuts are free, or for one of
/// macOS's own, which only changes in System Settings.
fn retry_while_taken() {
    const EVERY: Duration = Duration::from_secs(10);
    let Some(cx) = APP_CX.with(|c| c.borrow().clone()) else { return };
    if RETRYING.with(|r| r.replace(true)) {
        return;
    }
    cx.foreground_executor()
        .clone()
        .spawn(async move {
            while held_by_an_app(CONFLICTS.with(|c| c.get())) {
                cx.background_executor().timer(EVERY).await;
                let _ = cx.update(|cx| recheck(false, cx));
            }
            RETRYING.with(|r| r.set(false));
        })
        .detach();
}

/// The saved shortcuts something else answers to (respects `pretend` under test).
pub fn conflicts() -> Conflicts {
    let made_up = PRETEND_CONFLICT.with(|p| p.get());
    if crate::textbridge::under_test() && made_up != [None; 2] {
        let (open, quick) = crate::app::with_settings(|s| (s.open_shortcut, s.quick_fix_shortcut));
        return [(Action::Open, Some(open), made_up[0]), (Action::QuickFix, quick, made_up[1])]
            .map(|(action, trigger, by)| Some(Conflict { action, trigger: trigger?, by: by? }));
    }
    CONFLICTS.with(|c| c.get())
}

/// Whether anything else answers to one of the shortcuts.
pub fn any_conflict() -> bool {
    conflicts().iter().any(Option::is_some)
}

/// Control-socket helper: `pretend conflict-app|conflict-system|conflict-quick|conflict-both|conflict-off`.
pub fn pretend_conflict(what: &str) -> bool {
    let made_up = match what {
        "conflict-app" => [Some(Holder::App), None],
        "conflict-system" => [Some(Holder::System), None],
        "conflict-quick" => [None, Some(Holder::App)],
        "conflict-both" => [Some(Holder::App); 2],
        "conflict-off" | "off" => [None; 2],
        _ => return false,
    };
    PRETEND_CONFLICT.with(|p| p.set(made_up));
    crate::app::notify_settings();
    true
}

/// Looks again at who holds the shortcuts, since an app opened or set up later can take one and an
/// app that quits lets go. Called when Settings or the menu bar slip opens, every few seconds while
/// another app has one and, on the Mac, as the person moves between apps (at most once a minute,
/// so never while the Mac sits idle). Says so from the menu bar when a shortcut has just been taken.
pub fn recheck(from_app_switch: bool, cx: &mut App) {
    const EVERY: Duration = Duration::from_secs(60);
    if crate::textbridge::under_test() || PAUSED.with(|p| p.get()) {
        return;
    }
    if from_app_switch && LAST_RECHECK.with(|l| l.get()).is_some_and(|at| at.elapsed() < EVERY) {
        return;
    }
    LAST_RECHECK.with(|l| l.set(Some(Instant::now())));
    let (open, quick) = CONFIG.with(|c| c.get());
    let before = conflicts();
    // Windows gives a shortcut to one app only: once it's Iris's nobody can take it.
    if cfg!(windows) && before == [None; 2] {
        return;
    }
    if !matches!(open, Trigger::Keys(_)) && !matches!(quick, Some(Trigger::Keys(_))) {
        return;
    }
    let now = register_keys(open, quick);
    set_conflicts(now);
    if from_app_switch && now != before && now != [None; 2] {
        crate::app::tell_conflict(cx);
    }
}

/// Current status of the global Tap twice / Hold listener (respects `pretend` under test).
pub fn listener_status() -> ListenerStatus {
    if crate::textbridge::under_test()
        && let Some(p) = PRETEND_LISTENER.with(|p| p.get())
    {
        return p;
    }
    LISTENER_STATUS.with(|s| s.get())
}

/// Whether the system allows Tap twice / Hold listening.
pub fn tap_listener_ready() -> bool {
    listener_status() == ListenerStatus::Ready
}

/// Quick Fix's own shortcut, if pressing it now would work: to be named in a message that says to press it.
pub fn quick_fix_that_works() -> Option<Trigger> {
    let quick = crate::app::with_settings(|s| s.quick_fix_shortcut)?;
    let taken = conflicts().iter().flatten().any(|c| c.action == Action::QuickFix);
    reaches_iris(quick, taken, tap_listener_ready()).then_some(quick)
}

/// Whether something else has the shortcut, or it's one that needs a listener that isn't running.
fn reaches_iris(shortcut: Trigger, taken: bool, listening: bool) -> bool {
    !taken && (listening || !shortcut.needs_tap_listener())
}

/// How long ago a key (not Control and the like on its own) or a mouse button was last pressed, as the
/// Mac counts them. From macOS 27 it hears of one up to half a second late, and says it was up to half
/// a second longer ago than it was.
#[cfg(target_os = "macos")]
pub fn seconds_since_a_press() -> f64 {
    mac_tap::min_seconds_since_interfering()
}

/// Starts the Tap twice / Hold listener again if it isn't running, and leaves the keys pressed
/// together alone: they go on working while someone is trying them. It has to try: once Input
/// Monitoring is turned on, macOS 27.3 lets the listener start at once, yet goes on answering
/// "not allowed" to whoever asks first (`CGPreflightListenEventAccess`) until Iris reopens.
pub fn retry_listener() {
    #[cfg(target_os = "macos")]
    if !crate::textbridge::under_test() && !PAUSED.with(|p| p.get()) && listener_status() != ListenerStatus::Ready {
        let (open, quick) = CONFIG.with(|c| c.get());
        let needed = open.needs_tap_listener() || quick.is_some_and(Trigger::needs_tap_listener);
        set_listener_status(mac_tap::sync(needed));
    }
}

/// Control-socket helper for testing listener permission banners.
pub fn pretend_listener_status(what: &str) -> bool {
    match what {
        "listener-blocked" => PRETEND_LISTENER.with(|p| p.set(Some(ListenerStatus::NeedsInputMonitoring))),
        "listener-accessibility" => PRETEND_LISTENER.with(|p| p.set(Some(ListenerStatus::NeedsAccessibility))),
        "listener-relaunch" => PRETEND_LISTENER.with(|p| p.set(Some(ListenerStatus::NeedsRelaunch))),
        "listener-unavailable" => PRETEND_LISTENER.with(|p| p.set(Some(ListenerStatus::Unavailable))),
        "listener-ok" => PRETEND_LISTENER.with(|p| p.set(Some(ListenerStatus::Ready))),
        "off" => PRETEND_LISTENER.with(|p| p.set(None)),
        _ => return false,
    }
    crate::app::notify_settings();
    true
}

/// Prompts macOS for Input Monitoring access and opens System Settings › Privacy & Security ›
/// Input Monitoring.
pub fn open_input_monitoring() {
    crate::live_guide::put_away();
    if crate::textbridge::under_test() {
        crate::live::news("would open Input Monitoring");
        return;
    }
    #[cfg(target_os = "macos")]
    {
        mac_tap::request_listen_access();
        crate::controls::open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent");
    }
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

#[cfg(target_os = "macos")]
fn wants_tap_twice_for(key: SingleKey) -> bool {
    let (open, quick) = CONFIG.with(|c| c.get());
    open == Trigger::TapTwice(key) || quick == Some(Trigger::TapTwice(key))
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
    const K_CG_EVENT_LEFT_MOUSE_DOWN: u32 = 1;
    const K_CG_EVENT_RIGHT_MOUSE_DOWN: u32 = 3;
    const K_CG_EVENT_KEY_DOWN: u32 = 10;
    const K_CG_EVENT_FLAGS_CHANGED: u32 = 12;
    const K_CG_EVENT_TAP_DISABLED_BY_TIMEOUT: u32 = 0xFFFFFFFE;
    const K_CG_EVENT_TAP_DISABLED_BY_USER_INPUT: u32 = 0xFFFFFFFF;
    const K_CG_KEYBOARD_EVENT_KEYCODE: u32 = 9;
    /// What the listener hears: the keys a gesture is made of, and that some other key or a click
    /// came between, in the order they happened. It never asks which key that was. Counting key
    /// presses instead (`ActivitySnapshot`) isn't enough by itself: macOS 27.3 brings that count up
    /// to date about twice a second, too late to tell ⌃C ⌃C from control tapped twice.
    const HEARD: u64 = (1 << K_CG_EVENT_FLAGS_CHANGED)
        | (1 << K_CG_EVENT_KEY_DOWN)
        | (1 << K_CG_EVENT_LEFT_MOUSE_DOWN)
        | (1 << K_CG_EVENT_RIGHT_MOUSE_DOWN);
    const K_CG_EVENT_SOURCE_COMBINED: i32 = 0;
    const K_CG_EVENT_SOURCE_HID: i32 = 1;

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
        fn CGEventTapIsEnabled(tap: CFMachPortRef) -> bool;
        fn CGEventGetFlags(event: CGEventRef) -> u64;
        fn CGEventGetIntegerValueField(event: CGEventRef, field: u32) -> i64;
        fn CGEventGetTimestamp(event: CGEventRef) -> u64;
        fn CGEventSourceCounterForEventType(state_id: i32, event_type: u32) -> u32;
        fn CGEventSourceSecondsSinceLastEventType(state_id: i32, event_type: u32) -> f64;
        fn CGPreflightListenEventAccess() -> bool;
        fn CGRequestListenEventAccess() -> bool;
    }

    #[link(name = "Carbon", kind = "framework")]
    unsafe extern "C" {
        /// Whether some app keeps key presses from everyone else (a password box, Terminal's Secure
        /// Keyboard Entry).
        fn IsSecureEventInputEnabled() -> bool;
    }

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOServiceMatching(name: *const std::ffi::c_char) -> *mut c_void;
        fn IOServiceGetMatchingService(main_port: u32, matching: *mut c_void) -> u32;
        fn IORegistryEntryCreateCFProperty(entry: u32, key: *const c_void, allocator: *const c_void, options: u32) -> *const c_void;
    }

    unsafe extern "C" {
        fn clock_gettime_nsec_np(clock: u32) -> u64;
    }
    /// The clock events carry: time since the Mac started, sleep left out.
    const CLOCK_UPTIME_RAW: u32 = 8;

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFRunLoopCommonModes: *const c_void;
        fn CFMachPortCreateRunLoopSource(allocator: *const c_void, port: CFMachPortRef, order: isize) -> CFRunLoopSourceRef;
        fn CFMachPortInvalidate(port: CFMachPortRef);
        fn CFRunLoopGetMain() -> CFRunLoopRef;
        fn CFRunLoopAddSource(rl: CFRunLoopRef, source: CFRunLoopSourceRef, mode: *const c_void);
        fn CFRunLoopRemoveSource(rl: CFRunLoopRef, source: CFRunLoopSourceRef, mode: *const c_void);
        fn CFRelease(cf: *const c_void);
    }

    #[derive(Clone, Copy)]
    struct TapMark {
        ts_ns: u64,
        wall: Instant,
        activity: ActivitySnapshot,
        /// While key presses are hidden and counted late (`LonePress`).
        lone: Option<LonePress>,
    }

    thread_local! {
        static TAP_PORT: Cell<CFMachPortRef> = const { Cell::new(std::ptr::null_mut()) };
        static TAP_SOURCE: Cell<CFRunLoopSourceRef> = const { Cell::new(std::ptr::null_mut()) };
        static DETECTOR: RefCell<GestureDetector> = RefCell::new(GestureDetector::new());
        /// Hardware timestamp anchor so `CGEventGetTimestamp` maps cleanly into `Instant`.
        static TS_ANCHOR: Cell<Option<(Instant, u64)>> = const { Cell::new(None) };
        /// Activity captured at the current modifier-down (for hold & single-tap chord checks).
        static DOWN_MARK: Cell<Option<(SingleKey, TapMark)>> = const { Cell::new(None) };
        /// Activity captured at the first clean tap's down (to cancel keys/clicks between taps).
        static FIRST_TAP_MARK: Cell<Option<(SingleKey, TapMark)>> = const { Cell::new(None) };
        static OBSERVERS_INSTALLED: Cell<bool> = const { Cell::new(false) };
        /// Goes up with every press heard: whoever waits or watches for an older one stops.
        static PRESS: Cell<u64> = const { Cell::new(0) };
        /// Where macOS keeps when the last input was (0: not found).
        static INPUT_CLOCK: u32 = unsafe { IOServiceGetMatchingService(0, IOServiceMatching(c"IOHIDSystem".as_ptr())) };
    }

    /// From macOS 27 on, `activity_now` learns of a press up to half a second late, and when it
    /// happened only to the half second.
    fn counts_come_late() -> bool {
        static LATE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *LATE.get_or_init(|| crate::update_policy::meets_min_os(crate::update_feed::current_os_version(), Some("27")))
    }

    fn hidden_and_counted_late() -> bool {
        counts_come_late() && unsafe { IsSecureEventInputEnabled() }
    }

    /// Now, and when anything was last pressed, moved or scrolled: never what. 0 when macOS won't say.
    fn last_input() -> (u64, u64) {
        use core_foundation::base::TCFType;
        let key = core_foundation::string::CFString::from_static_string("HIDIdleTime");
        let idle = INPUT_CLOCK.with(|service| unsafe {
            let value = IORegistryEntryCreateCFProperty(*service, key.as_concrete_TypeRef() as _, std::ptr::null(), 0);
            (!value.is_null()).then(|| core_foundation::base::CFType::wrap_under_create_rule(value as _))
        });
        let idle = idle.and_then(|v| v.downcast::<core_foundation::number::CFNumber>()).and_then(|n| n.to_i64());
        let now = unsafe { clock_gettime_nsec_np(CLOCK_UPTIME_RAW) };
        (now, idle.map_or(0, |i| now.saturating_sub(i as u64)))
    }

    fn new_press() -> u64 {
        PRESS.with(|p| {
            p.set(p.get().wrapping_add(1));
            p.get()
        })
    }

    /// Runs `then` on the main thread `after` a while, unless another press was heard since.
    fn unless_pressed_again(after: Duration, then: impl FnOnce() + 'static) {
        let press = PRESS.with(|p| p.get());
        APP_CX.with(|cell| {
            if let Some(acx) = cell.borrow().clone() {
                let bg = acx.background_executor().clone();
                acx.foreground_executor()
                    .spawn(async move {
                        bg.timer(after).await;
                        if PRESS.with(|p| p.get()) == press && !PAUSED.with(|p| p.get()) {
                            then();
                        }
                    })
                    .detach();
            }
        });
    }

    /// Looks for other input after a clean first tap, up to the second: that one hides it.
    fn watch_the_gap(left: Duration) {
        const EVERY: Duration = Duration::from_millis(10);
        unless_pressed_again(EVERY, move || {
            let Some((key, mut mark)) = FIRST_TAP_MARK.with(|m| m.get()) else { return };
            let Some(lone) = mark.lone.as_mut() else { return };
            let (now, last) = last_input();
            lone.look(now, last);
            let go_on = lone.alone() && left > EVERY;
            FIRST_TAP_MARK.with(|m| m.set(Some((key, mark))));
            if go_on {
                watch_the_gap(left - EVERY);
            }
        });
    }

    /// There was other input, perhaps only the pointer moving: waits until every key press and click
    /// is counted, and goes ahead if there was none since `start`.
    fn dispatch_unless_counted(action: Action, start: ActivitySnapshot) {
        const ALL_COUNTED: Duration = Duration::from_millis(600);
        unless_pressed_again(ALL_COUNTED, move || {
            if activity_now() == start {
                schedule_dispatch(action);
            }
        });
    }

    fn activity_now() -> ActivitySnapshot {
        unsafe {
            ActivitySnapshot {
                key_down_combined: CGEventSourceCounterForEventType(K_CG_EVENT_SOURCE_COMBINED, K_CG_EVENT_KEY_DOWN),
                key_down_hid: CGEventSourceCounterForEventType(K_CG_EVENT_SOURCE_HID, K_CG_EVENT_KEY_DOWN),
                left_mouse_combined: CGEventSourceCounterForEventType(K_CG_EVENT_SOURCE_COMBINED, K_CG_EVENT_LEFT_MOUSE_DOWN),
                left_mouse_hid: CGEventSourceCounterForEventType(K_CG_EVENT_SOURCE_HID, K_CG_EVENT_LEFT_MOUSE_DOWN),
                right_mouse_combined: CGEventSourceCounterForEventType(K_CG_EVENT_SOURCE_COMBINED, K_CG_EVENT_RIGHT_MOUSE_DOWN),
                right_mouse_hid: CGEventSourceCounterForEventType(K_CG_EVENT_SOURCE_HID, K_CG_EVENT_RIGHT_MOUSE_DOWN),
            }
        }
    }

    pub(super) fn min_seconds_since_interfering() -> f64 {
        let mut best = f64::INFINITY;
        for state in [K_CG_EVENT_SOURCE_COMBINED, K_CG_EVENT_SOURCE_HID] {
            for kind in [K_CG_EVENT_KEY_DOWN, K_CG_EVENT_LEFT_MOUSE_DOWN, K_CG_EVENT_RIGHT_MOUSE_DOWN] {
                let s = unsafe { CGEventSourceSecondsSinceLastEventType(state, kind) };
                if s.is_finite() && s >= 0.0 && s < best {
                    best = s;
                }
            }
        }
        best
    }

    fn event_instant(ts_ns: u64) -> Instant {
        if ts_ns == 0 {
            return Instant::now();
        }
        TS_ANCHOR.with(|cell| {
            let (base_i, base_ts) = match cell.get() {
                Some(pair) if ts_ns >= pair.1 => pair,
                _ => {
                    let pair = (Instant::now(), ts_ns);
                    cell.set(Some(pair));
                    pair
                }
            };
            base_i + Duration::from_nanos(ts_ns.saturating_sub(base_ts))
        })
    }

    fn interfered_since_mark(mark: TapMark, now_ts_ns: u64) -> bool {
        let now_act = activity_now();
        let wall_elapsed = Instant::now().saturating_duration_since(mark.wall).as_secs_f64();
        let hw_elapsed = if now_ts_ns >= mark.ts_ns && mark.ts_ns != 0 {
            (now_ts_ns - mark.ts_ns) as f64 / 1_000_000_000.0
        } else {
            0.0
        };
        let elapsed = wall_elapsed.max(hw_elapsed);
        let hidden = unsafe { IsSecureEventInputEnabled() } && !counts_come_late();
        interfered_since(hidden, mark.activity, now_act, min_seconds_since_interfering(), elapsed)
    }

    fn blocked_status() -> ListenerStatus {
        super::blocked_by(crate::textbridge::is_trusted(), unsafe { CGPreflightListenEventAccess() }, crate::app_access::only_some())
    }

    pub fn request_listen_access() {
        let _ = unsafe { CGRequestListenEventAccess() };
    }

    /// Subscribes once to macOS wake and Accessibility change notifications so the event tap
    /// re-syncs automatically even when Setup, Settings, and the menu bar slip are closed.
    pub fn install_system_observers(acx: AsyncApp) {
        if OBSERVERS_INSTALLED.with(|c| c.replace(true)) {
            return;
        }
        unsafe {
            use objc2::msg_send;
            use objc2::runtime::{AnyClass, AnyObject};
            use objc2_foundation::NSString;

            let null_obj: *mut AnyObject = std::ptr::null_mut();
            let main_queue: *mut AnyObject = AnyClass::get(c"NSOperationQueue")
                .map_or(null_obj, |cls| msg_send![cls, mainQueue]);

            // Wake from sleep: re-sync tap immediately on the main loop.
            if let Some(ws_cls) = AnyClass::get(c"NSWorkspace") {
                let ws: *mut AnyObject = msg_send![ws_cls, sharedWorkspace];
                if !ws.is_null() {
                    let nc: *mut AnyObject = msg_send![ws, notificationCenter];
                    if !nc.is_null() {
                        let name = NSString::from_str("NSWorkspaceDidWakeNotification");
                        let acx_wake = acx.clone();
                        let block = block2::RcBlock::new(move |_note: *mut AnyObject| {
                            let acx_inner = acx_wake.clone();
                            acx_wake.foreground_executor()
                                .spawn(async move {
                                    let _ = acx_inner.update(|_| {
                                        if !PAUSED.with(|p| p.get()) {
                                            refresh();
                                        }
                                    });
                                })
                                .detach();
                        });
                        let _token: *mut AnyObject = msg_send![
                            nc,
                            addObserverForName: &*name,
                            object: null_obj,
                            queue: main_queue,
                            usingBlock: &*block
                        ];
                    }
                }
            }

            // Moving to another app: whoever took a shortcut since the last look shows up here,
            // and so does Input Monitoring turned on in System Settings, which tells nobody.
            if let Some(ws_cls) = AnyClass::get(c"NSWorkspace") {
                let ws: *mut AnyObject = msg_send![ws_cls, sharedWorkspace];
                let nc: *mut AnyObject = if ws.is_null() { null_obj } else { msg_send![ws, notificationCenter] };
                if !nc.is_null() {
                    let name = NSString::from_str("NSWorkspaceDidActivateApplicationNotification");
                    let acx_app = acx.clone();
                    let block = block2::RcBlock::new(move |_note: *mut AnyObject| {
                        let acx_inner = acx_app.clone();
                        acx_app.foreground_executor()
                            .spawn(async move {
                                let _ = acx_inner.update(|cx| {
                                    retry_listener();
                                    recheck(true, cx);
                                });
                            })
                            .detach();
                    });
                    let _token: *mut AnyObject = msg_send![
                        nc,
                        addObserverForName: &*name,
                        object: null_obj,
                        queue: main_queue,
                        usingBlock: &*block
                    ];
                }
            }

            // Another keyboard layout: the same keys now print other letters.
            if let Some(dnc_cls) = AnyClass::get(c"NSDistributedNotificationCenter") {
                let dnc: *mut AnyObject = msg_send![dnc_cls, defaultCenter];
                if !dnc.is_null() {
                    let name = NSString::from_str("com.apple.Carbon.TISNotifySelectedKeyboardInputSourceChanged");
                    let acx_layout = acx.clone();
                    let block = block2::RcBlock::new(move |_note: *mut AnyObject| {
                        let acx_inner = acx_layout.clone();
                        acx_layout.foreground_executor()
                            .spawn(async move {
                                let _ = acx_inner.update(|_| read_keyboard_layout());
                            })
                            .detach();
                    });
                    let _token: *mut AnyObject = msg_send![
                        dnc,
                        addObserverForName: &*name,
                        object: null_obj,
                        queue: main_queue,
                        usingBlock: &*block
                    ];
                }
            }

            // Accessibility toggle in System Settings: refresh shortly after macOS updates TCC.
            if let Some(dnc_cls) = AnyClass::get(c"NSDistributedNotificationCenter") {
                let dnc: *mut AnyObject = msg_send![dnc_cls, defaultCenter];
                if !dnc.is_null() {
                    let name = NSString::from_str("com.apple.accessibility.api");
                    let acx_ax = acx;
                    let block = block2::RcBlock::new(move |_note: *mut AnyObject| {
                        let bg = acx_ax.background_executor().clone();
                        let acx_inner = acx_ax.clone();
                        acx_ax.foreground_executor()
                            .spawn(async move {
                                bg.timer(Duration::from_millis(250)).await;
                                let _ = acx_inner.update(|_| {
                                    if !PAUSED.with(|p| p.get()) {
                                        refresh();
                                    }
                                });
                            })
                            .detach();
                    });
                    let _token: *mut AnyObject = msg_send![
                        dnc,
                        addObserverForName: &*name,
                        object: null_obj,
                        queue: main_queue,
                        usingBlock: &*block
                    ];
                }
            }
        }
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

    fn something_else_pressed() {
        new_press();
        DETECTOR.with(|d| d.borrow_mut().on_other_key_down());
        DOWN_MARK.with(|m| m.set(None));
        FIRST_TAP_MARK.with(|m| m.set(None));
    }

    extern "C" fn on_event(_proxy: CGEventTapProxy, kind: u32, event: CGEventRef, _user: *mut c_void) -> CGEventRef {
        if kind == K_CG_EVENT_TAP_DISABLED_BY_TIMEOUT || kind == K_CG_EVENT_TAP_DISABLED_BY_USER_INPUT {
            // Whatever was pressed meanwhile went unheard.
            something_else_pressed();
            let port = TAP_PORT.with(|p| p.get());
            if !port.is_null() {
                unsafe {
                    CGEventTapEnable(port, true);
                    if !CGEventTapIsEnabled(port) {
                        set_listener_status(blocked_status());
                    }
                }
            }
            return event;
        }
        if PAUSED.with(|p| p.get()) {
            return event;
        }
        if kind != K_CG_EVENT_FLAGS_CHANGED {
            // Another key or a click: whatever was under way is no tap or hold. Which key it was is
            // never read.
            something_else_pressed();
            return event;
        }
        set_listener_status(ListenerStatus::Ready);

        let code = unsafe { CGEventGetIntegerValueField(event, K_CG_KEYBOARD_EVENT_KEYCODE) } as u16;
        let flags = unsafe { CGEventGetFlags(event) };
        let ts_ns = unsafe { CGEventGetTimestamp(event) };
        let at = event_instant(ts_ns);

        if let Some(key) = SingleKey::from_mac_keycode(code) {
            let (is_down, other_down) = mac_key_state(key, flags);
            if is_down {
                new_press();
                let lone = hidden_and_counted_late().then(|| LonePress::new(ts_ns, last_input().1));
                let mark = TapMark { ts_ns, wall: Instant::now(), activity: activity_now(), lone };
                FIRST_TAP_MARK.with(|m| {
                    if let Some((first, mut mark)) = m.get()
                        && let Some(lone) = mark.lone.as_mut()
                    {
                        lone.pressed_again(ts_ns);
                        m.set(Some((first, mark)));
                    }
                });
                if !other_down && DOWN_MARK.with(|m| m.get().is_none()) {
                    DOWN_MARK.with(|m| m.set(Some((key, mark))));
                } else {
                    DOWN_MARK.with(|m| m.set(None));
                    FIRST_TAP_MARK.with(|m| m.set(None));
                }
                let outcome = DETECTOR.with(|d| d.borrow_mut().on_modifier_down(key, at, other_down, wants_hold_for(key)));
                if let GestureOutcome::ArmHold { generation, duration, .. } = outcome {
                    APP_CX.with(|cell| {
                        if let Some(acx) = cell.borrow().clone() {
                            let bg = acx.background_executor().clone();
                            acx.foreground_executor()
                                .spawn(async move {
                                    bg.timer(duration).await;
                                    if PAUSED.with(|p| p.get()) {
                                        return;
                                    }
                                    // Only check interference and fire if this exact press is still
                                    // held; a stale timer from an earlier press must never cancel
                                    // a newer press.
                                    if !DETECTOR.with(|d| d.borrow().is_hold_armed(generation)) {
                                        return;
                                    }
                                    let interfered = interfered_since_mark(mark, 0);
                                    let fired = DETECTOR.with(|d| d.borrow_mut().on_hold_timer_checked(generation, interfered));
                                    if let GestureOutcome::Fired(trigger) = fired
                                        && let Some(action) = action_for_gesture(trigger)
                                    {
                                        let alone = mark.lone.is_some_and(|mut lone| {
                                            let (now, last) = last_input();
                                            lone.look(now, last);
                                            lone.alone()
                                        });
                                        if !alone && (mark.lone.is_some() || hidden_and_counted_late()) {
                                            dispatch_unless_counted(action, mark.activity);
                                        } else {
                                            schedule_dispatch(action);
                                        }
                                    }
                                })
                                .detach();
                        }
                    });
                }
            } else {
                let mut down_mark = DOWN_MARK.with(|m| m.take());
                if let Some(lone) = down_mark.as_mut().and_then(|(_, mark)| mark.lone.as_mut()) {
                    let (now, last) = last_input();
                    lone.released(ts_ns, now, last);
                }
                let tap_interfered = down_mark
                    .filter(|(k, _)| *k == key)
                    .is_some_and(|(_, mark)| interfered_since_mark(mark, ts_ns));
                if tap_interfered {
                    FIRST_TAP_MARK.with(|m| m.set(None));
                    DETECTOR.with(|d| {
                        let mut d = d.borrow_mut();
                        d.on_other_key_down();
                        let _ = d.on_modifier_up(key, at);
                    });
                    return event;
                }
                let first_mark = FIRST_TAP_MARK.with(|m| m.get());
                let outcome = DETECTOR.with(|d| d.borrow_mut().on_modifier_up(key, at));
                match outcome {
                    GestureOutcome::None => {
                        if let Some((dk, mark)) = down_mark
                            && dk == key
                        {
                            FIRST_TAP_MARK.with(|m| m.set(Some((key, mark))));
                            if mark.lone.is_some_and(|l| l.alone()) && wants_tap_twice_for(key) {
                                watch_the_gap(TAP_MAX_GAP);
                            }
                        } else {
                            FIRST_TAP_MARK.with(|m| m.set(None));
                        }
                    }
                    GestureOutcome::Fired(trigger) => {
                        FIRST_TAP_MARK.with(|m| m.set(None));
                        let gap_interfered = first_mark
                            .filter(|(k, _)| *k == key)
                            .is_some_and(|(_, mark)| interfered_since_mark(mark, ts_ns));
                        let marks = [first_mark, down_mark].map(|m| m.filter(|(k, _)| *k == key).map(|(_, mark)| mark));
                        let alone = marks.iter().all(|m| m.is_some_and(|m| m.lone.is_some_and(|l| l.alone())));
                        let hidden = hidden_and_counted_late() || marks.iter().flatten().any(|m| m.lone.is_some());
                        if gap_interfered {
                            return event;
                        }
                        let Some(action) = action_for_gesture(trigger) else { return event };
                        match marks[0].or(marks[1]) {
                            Some(first) if hidden && !alone => dispatch_unless_counted(action, first.activity),
                            _ => schedule_dispatch(action),
                        }
                    }
                    GestureOutcome::ArmHold { .. } => {}
                }
            }
        }
        event
    }

    fn reset_gesture_state() {
        new_press();
        DETECTOR.with(|d| d.borrow_mut().reset());
        DOWN_MARK.with(|m| m.set(None));
        FIRST_TAP_MARK.with(|m| m.set(None));
    }

    fn teardown() {
        reset_gesture_state();
        let src = TAP_SOURCE.with(|s| s.replace(std::ptr::null_mut()));
        let port = TAP_PORT.with(|p| p.replace(std::ptr::null_mut()));
        unsafe {
            if !src.is_null() {
                CFRunLoopRemoveSource(CFRunLoopGetMain(), src, kCFRunLoopCommonModes);
                CFRelease(src as *const c_void);
            }
            if !port.is_null() {
                CGEventTapEnable(port, false);
                CFMachPortInvalidate(port);
                CFRelease(port as *const c_void);
            }
        }
    }

    /// Silences the tap while a recorder listens without losing the current permission status.
    pub fn pause() {
        reset_gesture_state();
        let port = TAP_PORT.with(|p| p.get());
        if !port.is_null() {
            unsafe { CGEventTapEnable(port, false) };
        }
    }

    /// Rebuilds the listen-only event tap (`HEARD`) cleanly whenever needed and Accessibility is
    /// trusted — never reusing a stale pre-permission or disabled port.
    pub fn sync(needed: bool) -> ListenerStatus {
        teardown();
        if !needed {
            return ListenerStatus::Ready;
        }
        if !crate::textbridge::is_trusted() {
            return ListenerStatus::NeedsAccessibility;
        }
        let created = unsafe {
            CGEventTapCreate(
                K_CG_SESSION_EVENT_TAP,
                K_CG_HEAD_INSERT_EVENT_TAP,
                K_CG_EVENT_TAP_OPTION_LISTEN_ONLY,
                HEARD,
                on_event,
                std::ptr::null_mut(),
            )
        };
        if created.is_null() {
            let st = blocked_status();
            if st != super::listener_status() {
                eprintln!("hotkey: CGEventTapCreate returned null ({st:?})");
            }
            return st;
        }
        let source = unsafe { CFMachPortCreateRunLoopSource(std::ptr::null(), created, 0) };
        if source.is_null() {
            unsafe {
                CFMachPortInvalidate(created);
                CFRelease(created as *const c_void);
            }
            return blocked_status();
        }
        unsafe {
            CFRunLoopAddSource(CFRunLoopGetMain(), source, kCFRunLoopCommonModes);
            CGEventTapEnable(created, true);
        }
        if !unsafe { CGEventTapIsEnabled(created) } {
            unsafe {
                CFRunLoopRemoveSource(CFRunLoopGetMain(), source, kCFRunLoopCommonModes);
                CFRelease(source as *const c_void);
                CFMachPortInvalidate(created);
                CFRelease(created as *const c_void);
            }
            let st = blocked_status();
            if st != super::listener_status() {
                eprintln!("hotkey: CGEventTapCreate created disabled ({st:?})");
            }
            return st;
        }
        TAP_PORT.with(|p| p.set(created));
        TAP_SOURCE.with(|s| s.set(source));
        ListenerStatus::Ready
    }

    /// ⌃C ⌃C once set off Quick Fix on macOS 27.3, because nothing told the listener about the C.
    #[test]
    fn another_key_or_a_click_ends_a_tap_or_hold_the_moment_it_is_heard() {
        let key = SingleKey::LeftControl;
        let ms = Duration::from_millis;
        for other in [K_CG_EVENT_KEY_DOWN, K_CG_EVENT_LEFT_MOUSE_DOWN, K_CG_EVENT_RIGHT_MOUSE_DOWN] {
            assert_ne!(HEARD & (1 << other), 0, "the listener asks macOS for {other}");
            // No event to read: only that it happened.
            let press = || drop(on_event(std::ptr::null_mut(), other, std::ptr::null_mut(), std::ptr::null_mut()));
            let down = |at| DETECTOR.with(|d| d.borrow_mut().on_modifier_down(key, at, false, true));
            let up = |at| DETECTOR.with(|d| d.borrow_mut().on_modifier_up(key, at));
            let t = Instant::now();

            // Pressed while control is held, both times: ⌃C ⌃C.
            reset_gesture_state();
            for at in [t, t + ms(200)] {
                let GestureOutcome::ArmHold { generation, .. } = down(at) else { panic!("a press starts a hold") };
                press();
                assert!(!DETECTOR.with(|d| d.borrow().is_hold_armed(generation)));
                assert_eq!(up(at + ms(80)), GestureOutcome::None);
            }

            // Pressed between two clean taps.
            reset_gesture_state();
            down(t);
            assert_eq!(up(t + ms(80)), GestureOutcome::None);
            press();
            down(t + ms(200));
            assert_eq!(up(t + ms(280)), GestureOutcome::None);

            // Nothing in between: still a tap twice.
            reset_gesture_state();
            down(t);
            up(t + ms(80));
            down(t + ms(200));
            assert_eq!(up(t + ms(280)), GestureOutcome::Fired(Trigger::TapTwice(key)));
        }
        reset_gesture_state();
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
        static PRESSED: Cell<Option<KeyCombo>> = const { Cell::new(None) };
    }

    /// The key just pressed, as the keyboard sent it (its place, not a letter), read once.
    pub fn take_pressed() -> Option<KeyCombo> {
        PRESSED.with(|p| p.take())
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
                let modifiers = mac_tap::mac_flags_to_carbon(ev.modifierFlags().bits() as u64);
                PRESSED.with(|p| p.set(Some(KeyCombo { key_code: ev.keyCode() as u32, modifiers })));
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
        PRESSED.with(|p| p.set(None));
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

/// The key press a recorder is being told about, by its place on the keyboard: the letter GPUI
/// gives depends on the layout, and a digit with Shift comes as "#". None on Windows (shortcuts
/// there go by letter) and for a press made up under test.
pub fn take_pressed() -> Option<KeyCombo> {
    #[cfg(target_os = "macos")]
    return mac_recorder::take_pressed();
    #[cfg(not(target_os = "macos"))]
    None
}

/// The key of a press inside Iris's own window, the way the panel and Settings' recorder both take it: by
/// its place on the keyboard, so a key means the same whatever alphabet it types. With ⌘ held it goes by
/// what it types then, as every app reads ⌘C: "Dvorak - QWERTY ⌘" has another keyboard under ⌘. A key
/// that's there twice (the number pad's, its Enter) goes by its name too. None for one Iris has no name
/// for. A press made up under test has no place, only a name.
pub fn pressed(e: &gpui::KeyDownEvent) -> Option<KeyCombo> {
    let k = &e.keystroke;
    let modifiers = crate::pages::shortcuts::mods_from_gpui(k.modifiers);
    #[cfg(target_os = "macos")]
    if crate::takes_keys()
        && !(k.modifiers.platform && crate::keys::panel_key_code(&k.key).is_some())
        && let Some(key_code) = key_place()
        && (key_code <= 50 || crate::keys::can_be_a_panel_key(key_code))
    {
        return Some(KeyCombo { key_code, modifiers });
    }
    Some(KeyCombo { key_code: crate::keys::panel_key_code(&k.key)?, modifiers })
}

/// The key macOS is telling Iris about right now.
#[cfg(target_os = "macos")]
fn key_now() -> Option<objc2::rc::Retained<objc2_app_kit::NSEvent>> {
    use objc2_app_kit::{NSApplication, NSEventType};
    let event = NSApplication::sharedApplication(objc2::MainThreadMarker::new()?).currentEvent()?;
    (event.r#type() == NSEventType::KeyDown).then_some(event)
}

/// Where that key sits.
#[cfg(target_os = "macos")]
fn key_place() -> Option<u32> {
    key_now().map(|event| event.keyCode() as u32)
}

/// Whether a press is a key that's still down from before. GPUI forgets that on a Mac for the keys that
/// type nothing (the arrows, Esc, ⌫), so macOS is asked too.
pub fn still_held(e: &gpui::KeyDownEvent) -> bool {
    #[cfg(target_os = "macos")]
    if crate::takes_keys() && key_now().is_some_and(|event| event.isARepeat()) {
        return true;
    }
    e.is_held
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
    pub const HOTKEY_EXCLUSIVE: u32 = 1;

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
        pub fn CopySymbolicHotKeys(out: *mut *const c_void) -> OSStatus;
        pub static kTISPropertyUnicodeKeyLayoutData: *const c_void;
        pub static kTISPropertyInputSourceID: *const c_void;
        pub fn TISCopyCurrentASCIICapableKeyboardLayoutInputSource() -> *const c_void;
        pub fn TISCopyCurrentKeyboardLayoutInputSource() -> *const c_void;
        pub fn TISCreateInputSourceList(properties: *const c_void, include_all: u8) -> *const c_void;
        pub fn TISGetInputSourceProperty(source: *const c_void, key: *const c_void) -> *const c_void;
        pub fn LMGetKbdType() -> u8;
        pub fn UCKeyTranslate(layout: *const c_void, code: u16, action: u16, modifiers: u32, keyboard: u32, options: u32,
                              dead: *mut u32, max: usize, len: *mut usize, out: *mut u16) -> OSStatus;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        pub fn CFRelease(cf: *const c_void);
        pub fn CFArrayGetCount(array: *const c_void) -> isize;
        pub fn CFArrayGetValueAtIndex(array: *const c_void, index: isize) -> *const c_void;
        pub fn CFDataGetBytePtr(data: *const c_void) -> *const u8;
    }
}

/// Every macOS shortcut that's on right now, by key code and modifiers. Read each time: the person
/// can change them in System Settings whenever they like (about 2 ms).
#[cfg(target_os = "macos")]
fn system_shortcuts() -> Vec<(u32, u32)> {
    use objc2::rc::Retained;
    use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};
    let mut raw: *const std::ffi::c_void = std::ptr::null();
    if unsafe { mac_carbon::CopySymbolicHotKeys(&mut raw) } != 0 || raw.is_null() {
        return vec![];
    }
    // SAFETY: a CFArray of CFDictionaries (CFString to CFNumber or CFBoolean), owned by us; both
    // bridge to their Foundation classes.
    let Some(list) = (unsafe { Retained::from_raw(raw as *mut NSArray<NSDictionary<NSString, NSNumber>>) }) else { return vec![] };
    let (code, mods, on) = (
        NSString::from_str("kHISymbolicHotKeyCode"),
        NSString::from_str("kHISymbolicHotKeyModifiers"),
        NSString::from_str("kHISymbolicHotKeyEnabled"),
    );
    list.iter()
        .filter(|d| d.objectForKey(&on).is_some_and(|v| v.boolValue()))
        .filter_map(|d| Some((d.objectForKey(&code)?.unsignedIntValue(), d.objectForKey(&mods)?.unsignedIntValue())))
        .collect()
}

/// Who answers to `combo` before Iris. macOS says nothing about an app that merely shares a
/// shortcut (both apps hear it, so Iris still opens); asking for it exclusively, for a moment,
/// fails when another app keeps it to itself. Iris never holds on to that: it would silence other
/// apps' shortcuts. Ask only while Iris's own are let go, or it finds itself.
#[cfg(target_os = "macos")]
fn holder(combo: KeyCombo) -> Option<Holder> {
    if system_shortcuts().iter().any(|(code, mods)| is_system_shortcut(*code, *mods, combo)) {
        return Some(Holder::System);
    }
    let mut out: mac_carbon::EventHotKeyRef = std::ptr::null_mut();
    let id = mac_carbon::EventHotKeyID { signature: mac_carbon::SIGNATURE, id: 99 };
    let status = unsafe {
        mac_carbon::RegisterEventHotKey(combo.key_code, combo.modifiers, id, mac_carbon::GetApplicationEventTarget(), mac_carbon::HOTKEY_EXCLUSIVE, &mut out)
    };
    if status == 0 {
        unsafe { mac_carbon::UnregisterEventHotKey(out) };
        return None;
    }
    (status == mac_carbon::HOTKEY_EXISTS).then_some(Holder::App)
}

/// Learns which letter this Mac's keyboard prints on each key, and redraws the shortcuts if that
/// changed. A layout without Latin letters (Russian, Hindi) uses the Latin one macOS pairs with it.
/// Learns the keys for select all, copy and paste too, from the layout itself. macOS answers only
/// on the main thread, so they're ready before a Replace needs them.
#[cfg(target_os = "macos")]
fn read_keyboard_layout() {
    let current = unsafe { mac_carbon::TISCopyCurrentKeyboardLayoutInputSource() };
    if !current.is_null() {
        const CMD_HELD: u32 = 1;
        if let Some(typed) = unsafe { typed_by(current) } {
            crate::keys::set_edit_keys(crate::keys::edit_keys_in(|code| typed(code, CMD_HELD)));
        }
        unsafe { mac_carbon::CFRelease(current) };
    }
    let source = unsafe { mac_carbon::TISCopyCurrentASCIICapableKeyboardLayoutInputSource() };
    if source.is_null() {
        return;
    }
    let layout = unsafe { printed_letters(source) };
    unsafe { mac_carbon::CFRelease(source) };
    use_layout(layout);
}

#[cfg(target_os = "macos")]
fn use_layout(layout: crate::keys::Layout) {
    if crate::keys::set_layout(layout) {
        crate::app::tell_keys();
        crate::app::notify_settings();
    }
}

/// What a key of `source` (a `TISInputSourceRef`) types with some modifiers held. Good for as long
/// as `source` is.
#[cfg(target_os = "macos")]
unsafe fn typed_by(source: *const std::ffi::c_void) -> Option<impl Fn(u16, u32) -> String> {
    const DISPLAY: u16 = 3;
    const NO_DEAD_KEYS: u32 = 1;
    let data = unsafe { mac_carbon::TISGetInputSourceProperty(source, mac_carbon::kTISPropertyUnicodeKeyLayoutData) };
    if data.is_null() {
        return None;
    }
    let table = unsafe { mac_carbon::CFDataGetBytePtr(data) } as *const std::ffi::c_void;
    let keyboard = unsafe { mac_carbon::LMGetKbdType() } as u32;
    Some(move |code: u16, modifiers: u32| -> String {
        let (mut dead, mut len, mut out) = (0u32, 0usize, [0u16; 4]);
        let status = unsafe {
            mac_carbon::UCKeyTranslate(table, code, DISPLAY, modifiers, keyboard, NO_DEAD_KEYS, &mut dead, out.len(), &mut len, out.as_mut_ptr())
        };
        if status == 0 { String::from_utf16_lossy(&out[..len.min(out.len())]) } else { String::new() }
    })
}

/// The label on each typing key of `source` (a `TISInputSourceRef`), by key code.
#[cfg(target_os = "macos")]
unsafe fn printed_letters(source: *const std::ffi::c_void) -> crate::keys::Layout {
    const SHIFT_HELD: u32 = 2;
    let Some(typed) = (unsafe { typed_by(source) }) else { return vec![] };
    (0..=50).map(|code| crate::keys::printed_label(&typed(code, 0), &typed(code, SHIFT_HELD))).collect()
}

/// `pretend layout-<name>` (under test only): the letters of a layout macOS ships, such as French,
/// without switching this Mac to it. `layout-off` goes back to US letters.
#[cfg(target_os = "macos")]
pub fn pretend_layout(name: &str) -> bool {
    use objc2_foundation::NSString;
    if name == "off" {
        use_layout(vec![]);
        return true;
    }
    let want = format!("com.apple.keylayout.{name}");
    unsafe {
        let list = mac_carbon::TISCreateInputSourceList(std::ptr::null(), 1);
        if list.is_null() {
            return false;
        }
        let found = (0..mac_carbon::CFArrayGetCount(list)).map(|i| mac_carbon::CFArrayGetValueAtIndex(list, i)).find(|source| {
            let id = mac_carbon::TISGetInputSourceProperty(*source, mac_carbon::kTISPropertyInputSourceID) as *const NSString;
            id.as_ref().is_some_and(|id| id.to_string() == want)
        });
        let layout = found.map(|source| printed_letters(source));
        mac_carbon::CFRelease(list);
        let Some(layout) = layout else { return false };
        use_layout(layout);
    }
    true
}

#[cfg(not(target_os = "macos"))]
pub fn pretend_layout(_name: &str) -> bool {
    false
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
        press_came_through(action);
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
    use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, AtomicUsize, Ordering};
    use std::time::Instant;
    use windows::core::w;
    use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, GetLastInputInfo, LASTINPUTINFO, RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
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
    const HOOK_CHANGED: u32 = WM_APP + 10;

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
        if msg == HOOK_CHANGED {
            super::set_listener_status(if hook_ready() { super::ListenerStatus::Ready } else { super::ListenerStatus::Unavailable });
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
        if code >= 0 {
            HOOK_SAW.store(unsafe { GetTickCount() }, Ordering::SeqCst);
        }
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
    /// When the hook last saw a key, on `GetTickCount`'s clock (the one `GetLastInputInfo` uses).
    static HOOK_SAW: AtomicU32 = AtomicU32::new(0);
    /// How often the hook's thread asks whether it still hears the keyboard.
    const HOOK_CHECK_MS: u32 = 5_000;

    /// Tells the main thread whether the listener is running, once the hook's own thread knows.
    fn report_hook(ok: bool) {
        HOOK_OK.store(ok, Ordering::SeqCst);
        let raw = SHARED_HWND.load(Ordering::SeqCst);
        if raw != 0 {
            unsafe { let _ = PostMessageW(Some(HWND(raw as _)), HOOK_CHANGED, WPARAM(0), LPARAM(0)); }
        }
    }

    fn last_input() -> u32 {
        let mut info = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        if unsafe { GetLastInputInfo(&mut info) }.as_bool() { info.dwTime } else { 0 }
    }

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
            // The thread's first word on how it went is posted to this window.
            let _ = window();
            std::thread::spawn(|| unsafe {
                let install = || {
                    HOOK_SAW.store(GetTickCount(), Ordering::SeqCst);
                    SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_hook), None, 0).ok()
                };
                let mut hook = install();
                if hook.is_none() {
                    eprintln!("hotkey: WH_KEYBOARD_LL failed");
                }
                report_hook(hook.is_some());
                // Microsoft documents that Windows may drop a hook that answered late (a busy or
                // just-woken PC) and never say so. So every few seconds, if there was input the
                // hook didn't see, it's put in again. Moving the mouse counts too, so it's also
                // swapped every few seconds of mouse use, which costs next to nothing; nothing
                // happens while the PC sits idle. New before old, on the thread both answer on, so
                // no key is missed or heard twice.
                let check = SetTimer(None, 0, HOOK_CHECK_MS, None);
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    if msg.message == WM_TIMER && check != 0 && msg.wParam.0 == check {
                        if HOOK_ACTIVE.load(Ordering::Relaxed)
                            && (hook.is_none() || super::input_went_unseen(last_input(), HOOK_SAW.load(Ordering::SeqCst)))
                        {
                            let had = hook.is_some();
                            if let Some(fresh) = install() {
                                if let Some(old) = hook.replace(fresh) {
                                    let _ = UnhookWindowsHookEx(old);
                                }
                                if !had {
                                    report_hook(true);
                                }
                            }
                        }
                        continue;
                    }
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
                if let Some(hook) = hook {
                    let _ = UnhookWindowsHookEx(hook);
                }
            });
        }
    }

    /// Its number to Windows.
    pub fn vk(k: KeyCombo) -> Option<u32> {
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
                "←" => Some(0x25),
                "↑" => Some(0x26),
                "→" => Some(0x27),
                "↓" => Some(0x28),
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
    #[cfg(target_os = "macos")]
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
}

/// Lets go of every registered shortcut.
fn release_keys() {
    #[cfg(target_os = "macos")]
    REGISTERED.with(|r| {
        for k in r.borrow_mut().drain(..) {
            unsafe { mac_carbon::UnregisterEventHotKey(k) };
        }
    });
    #[cfg(windows)]
    {
        win::unregister(Action::Open as i32);
        win::unregister(Action::QuickFix as i32);
    }
}

/// Registers the `Trigger::Keys` shortcuts afresh and says which one something else answers to. A
/// taken one is still registered where the system allows it, so it works again the moment the
/// other app lets go.
fn register_keys(open: Trigger, quick_fix: Option<Trigger>) -> Conflicts {
    release_keys();
    #[cfg(target_os = "macos")]
    {
        let mut found = find_conflicts(open, quick_fix, |combo| {
            holder(combo).filter(|by| *by == Holder::App || !CAME_THROUGH.with(|h| h.borrow().contains(&combo)))
        });
        for (action, trigger) in [(Action::Open, Some(open)), (Action::QuickFix, quick_fix)] {
            let Some(trigger @ Trigger::Keys(combo)) = trigger else { continue };
            let mut out: mac_carbon::EventHotKeyRef = std::ptr::null_mut();
            let id = mac_carbon::EventHotKeyID { signature: mac_carbon::SIGNATURE, id: action as u32 };
            let status = unsafe {
                mac_carbon::RegisterEventHotKey(combo.key_code, combo.modifiers, id, mac_carbon::GetApplicationEventTarget(), 0, &mut out)
            };
            if status == 0 {
                REGISTERED.with(|r| r.borrow_mut().push(out));
            } else {
                eprintln!("hotkey: {action:?} registration failed ({status})");
                let slot = &mut found[usize::from(action == Action::QuickFix)];
                *slot = slot.or(Some(Conflict { action, trigger, by: Holder::App }));
            }
        }
        found
    }
    #[cfg(windows)]
    {
        let mut action = Action::Open as i32;
        // Both are registered whatever happens to the first.
        let mut results = vec![];
        for trigger in [Some(open), quick_fix] {
            if let Some(Trigger::Keys(combo)) = trigger {
                let failed = match win::register(combo, action) {
                    Ok(()) => false,
                    Err(win::RegErr::Taken) => true,
                    Err(win::RegErr::Other(err)) => {
                        eprintln!("hotkey: shortcut {action} registration failed ({err})");
                        true
                    }
                };
                results.push((combo, failed));
            }
            action = Action::QuickFix as i32;
        }
        find_conflicts(open, quick_fix, |combo| results.iter().any(|(c, failed)| *c == combo && *failed).then_some(Holder::App))
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        find_conflicts(open, quick_fix, |_| None)
    }
}

/// Registers the shortcuts from the settings (dropping any registered before). Returns the one
/// something else answers to (never conflated with gesture listener permission, which is tracked
/// separately in `listener_status()`). While paused (a recorder is listening), drops existing
/// registrations without re-arming keys.
pub fn apply(open: Trigger, quick_fix: Option<Trigger>) -> Conflicts {
    CONFIG.with(|c| c.set((open, quick_fix)));
    let needs_tap = open.needs_tap_listener() || quick_fix.is_some_and(Trigger::needs_tap_listener);
    if PAUSED.with(|p| p.get()) {
        release_keys();
        #[cfg(target_os = "macos")]
        mac_tap::pause();
        #[cfg(windows)]
        win::sync_gestures(win::GestureTarget::Paused);
        return [None; 2];
    }
    #[cfg(target_os = "macos")]
    if !INSTALLED.with(|i| i.get()) {
        let spec = mac_carbon::EventTypeSpec {
            event_class: mac_carbon::EVENT_CLASS_KEYBOARD,
            event_kind: mac_carbon::EVENT_HOTKEY_PRESSED,
        };
        let status = unsafe {
            mac_carbon::InstallEventHandler(mac_carbon::GetApplicationEventTarget(), on_hotkey, 1, &spec, std::ptr::null_mut(), std::ptr::null_mut())
        };
        if status == 0 {
            INSTALLED.with(|i| i.set(true));
        } else {
            eprintln!("hotkey: InstallEventHandler failed ({status})");
        }
    }
    let conflicts = register_keys(open, quick_fix);
    LAST_RECHECK.with(|l| l.set(Some(Instant::now())));
    #[cfg(target_os = "macos")]
    set_listener_status(mac_tap::sync(needs_tap));
    #[cfg(windows)]
    {
        win::sync_gestures(if needs_tap {
            win::GestureTarget::Global { open, quick: quick_fix }
        } else {
            win::GestureTarget::Paused
        });
        set_listener_status(if win::hook_ready() { ListenerStatus::Ready } else { ListenerStatus::Unavailable });
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    let _ = needs_tap;
    conflicts
}

/// Registers the shortcuts and runs their handlers when they're pressed.
pub fn start(cx: &mut App) {
    let s = crate::app::settings();
    crate::app::tell_keys();
    APP_CX.with(|cell| *cell.borrow_mut() = Some(cx.to_async()));
    if crate::textbridge::under_test() {
        return;
    }
    #[cfg(target_os = "macos")]
    {
        read_keyboard_layout();
        mac_tap::install_system_observers(cx.to_async());
    }
    let conflicts = apply(s.open_shortcut, s.quick_fix_shortcut);
    if conflicts[0].is_none() {
        eprintln!("hotkey: {} registered", crate::keys::trigger_inline(s.open_shortcut));
    }
    for c in conflicts.iter().flatten() {
        eprintln!("hotkey: {:?} {} is held by {:?}", c.action, crate::keys::trigger_inline(c.trigger), c.by);
    }
    set_conflicts(conflicts);
}

/// Lets go of the shortcuts while a recorder listens, so the current keys can be pressed again
/// (`HotkeyCenter.setPaused`), and takes them back after. Never under test.
pub fn set_paused(paused: bool) {
    PAUSED.with(|p| p.set(paused));
    if crate::textbridge::under_test() {
        return;
    }
    if paused {
        release_keys();
        #[cfg(target_os = "macos")]
        mac_tap::pause();
        #[cfg(windows)]
        win::sync_gestures(win::GestureTarget::Paused);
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
    set_conflicts(apply(s.open_shortcut, s.quick_fix_shortcut));
}

/// Who already answers to a shortcut the person has just picked (`HotkeyCenter.isAvailable`).
/// Taps and holds aren't registered, so they're only checked by `Problem::check_trigger`.
pub fn held_by(trigger: Trigger) -> Option<Holder> {
    let Trigger::Keys(combo) = trigger else { return None };
    if crate::textbridge::under_test() {
        return PRETEND_CONFLICT.with(|p| p.get()).into_iter().flatten().next();
    }
    #[cfg(target_os = "macos")]
    return holder(combo);
    #[cfg(windows)]
    {
        let free = win::register(combo, 99).is_ok();
        win::unregister(99);
        (!free).then_some(Holder::App)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = combo;
        None
    }
}

/// A key's number to this computer, for asking whether it's held down.
pub fn key_number(k: KeyCombo) -> Option<u16> {
    #[cfg(windows)]
    return win::vk(k).map(|n| n as u16);
    #[cfg(not(windows))]
    Some(k.key_code as u16)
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
    fn a_shortcut_that_cannot_work_now_is_not_one_to_name() {
        let (tap, keys) = (crate::keys::quick_fix_default_trigger(), Trigger::Keys(KeyCombo::QUICK_FIX));
        assert!(tap.needs_tap_listener());
        assert!(reaches_iris(tap, false, true) && !reaches_iris(tap, false, false));
        assert!(reaches_iris(keys, false, false), "keys pressed together need no listener");
        assert!(!reaches_iris(keys, true, true) && !reaches_iris(tap, true, true));
    }

    #[test]
    fn reopening_is_only_asked_for_when_it_would_help() {
        use ListenerStatus::*;
        assert_eq!(blocked_by(false, true, false), NeedsAccessibility);
        assert_eq!(blocked_by(true, true, false), NeedsRelaunch);
        assert_eq!(blocked_by(true, false, false), NeedsInputMonitoring);
        // Only some apps allowed: macOS still gives its answer from when Iris started.
        assert_eq!(blocked_by(true, true, true), NeedsInputMonitoring);
        assert_eq!(blocked_by(true, false, true), NeedsInputMonitoring);
    }

    #[test]
    fn each_taken_shortcut_is_told_and_taps_are_never_held() {
        let (open, quick) = (Trigger::Keys(KeyCombo::OPEN), Trigger::Keys(KeyCombo::QUICK_FIX));
        let tap = Trigger::TapTwice(SingleKey::LeftControl);
        let all = |_| Some(Holder::App);
        let taken = |action, trigger, by| Some(Conflict { action, trigger, by });
        assert_eq!(find_conflicts(open, Some(quick), all), [taken(Action::Open, open, Holder::App), taken(Action::QuickFix, quick, Holder::App)]);
        assert_eq!(find_conflicts(open, Some(quick), |c| (c == KeyCombo::QUICK_FIX).then_some(Holder::System)),
            [None, taken(Action::QuickFix, quick, Holder::System)]);
        assert_eq!(find_conflicts(tap, Some(quick), all), [None, taken(Action::QuickFix, quick, Holder::App)]);
        assert_eq!(find_conflicts(tap, Some(tap), all), [None; 2]);
        assert_eq!(find_conflicts(open, None, |_| None), [None; 2]);
    }

    #[test]
    fn a_macos_shortcut_with_fn_only_clashes_on_function_keys() {
        use crate::store::carbon::{CMD, CONTROL, OPTION, SHIFT};
        const FN: u32 = 0x20000;
        let k = |key_code, modifiers| KeyCombo { key_code, modifiers };
        // Screenshots, shift command 3.
        assert!(is_system_shortcut(20, CMD | SHIFT, k(20, CMD | SHIFT)));
        assert!(!is_system_shortcut(20, CMD | SHIFT, k(20, CMD)));
        assert!(!is_system_shortcut(20, CMD | SHIFT, k(5, CMD | SHIFT)));
        // fn control C is macOS's; control C alone is free. Control F2 always carries fn.
        assert!(!is_system_shortcut(8, CONTROL | FN, k(8, CONTROL)));
        assert!(is_system_shortcut(120, CONTROL | FN, k(120, CONTROL)));
        assert!(!is_system_shortcut(2, CMD | OPTION, KeyCombo::OPEN));
    }

    #[test]
    fn a_dropped_windows_listener_is_noticed_across_the_clock_wrap() {
        assert!(!input_went_unseen(10_000, 10_000));
        assert!(!input_went_unseen(10_016, 10_000), "one tick of the clock is not a miss");
        assert!(!input_went_unseen(9_000, 10_000), "the hook saw something newer");
        assert!(input_went_unseen(12_000, 10_000));
        assert!(input_went_unseen(500, u32::MAX - 500));
        assert!(!input_went_unseen(u32::MAX - 500, 500));
    }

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

    #[test]
    fn activity_interference_cancels_chords_and_clicks_without_false_positives() {
        let base = ActivitySnapshot {
            key_down_combined: 10,
            key_down_hid: 10,
            left_mouse_combined: 4,
            left_mouse_hid: 4,
            right_mouse_combined: 1,
            right_mouse_hid: 1,
        };
        // Clean tap: same counts, and the previous key/click happened before this tap went down.
        assert!(!interfered_since(true, base, base, 0.250, 0.080));
        // Clean tap right after typing (key 10 ms before down, tap held 60 ms -> since_last 70 ms > 60 ms).
        assert!(!interfered_since(true, base, base, 0.070, 0.060));

        // Key pressed during tap or between taps (combined OR hid counter advanced).
        let with_key = ActivitySnapshot { key_down_combined: 11, ..base };
        assert!(interfered_since(true, base, with_key, 5.0, 0.080));
        let with_hid_key = ActivitySnapshot { key_down_hid: 11, ..base };
        assert!(interfered_since(true, base, with_hid_key, 5.0, 0.080));

        // Control-click or right-click during modifier hold.
        let with_click = ActivitySnapshot { left_mouse_combined: 5, ..base };
        assert!(interfered_since(true, base, with_click, 5.0, 0.080));
        let with_rclick = ActivitySnapshot { right_mouse_hid: 2, ..base };
        assert!(interfered_since(true, base, with_rclick, 5.0, 0.080));

        // Key landed during callback delay before down snapshot was taken -> caught by seconds_since_last <= elapsed.
        assert!(interfered_since(true, base, base, 0.040, 0.080));
        // Infinite / NaN seconds (no key ever pressed since boot) never falsely cancels.
        assert!(!interfered_since(true, base, base, f64::INFINITY, 0.080));
        assert!(!interfered_since(true, base, base, f64::NAN, 0.080));
        // Keys are heard: a letter typed just before the taps, counted late, doesn't cancel them.
        assert!(!interfered_since(false, base, with_key, 0.040, 0.080));
    }

    /// macOS 27.3.1 with key presses hidden, as measured: the last input's time is exact, and a
    /// key coming up doesn't change it.
    #[test]
    fn a_press_hidden_from_the_listener_still_shows_beside_the_taps() {
        const MS: u64 = 1_000_000;
        // Control goes down at 1000 ms and 1180 ms and comes up 60 ms later; `other` is anything else
        // pressed. Looked at every 10 ms between the taps, as `watch_the_gap` does.
        let taps = |other: &[u64], late: u64| {
            let (first, second) = (1000 * MS, 1180 * MS);
            let last = |now: u64| {
                let ours = [first, second].into_iter().filter(|t| *t <= now);
                ours.chain(other.iter().map(|t| t * MS).filter(|t| *t <= now)).max().unwrap_or(0)
            };
            let press = |at: u64| LonePress::new(at, last(at + late * MS));
            let release = |lone: &mut LonePress, at: u64| lone.released(at, at + late * MS, last(at + late * MS));
            let mut one = press(first);
            release(&mut one, first + 60 * MS);
            for look in (first + 70 * MS..second).step_by(10 * MS as usize) {
                one.look(look, last(look));
            }
            one.pressed_again(second);
            let mut two = press(second);
            release(&mut two, second + 60 * MS);
            one.alone() && two.alone()
        };
        // Nothing else, or a letter just before: tapped twice, known at once.
        assert!(taps(&[], 0));
        assert!(taps(&[900, 990], 2));
        // ⌃C ⌃C, ⌃C once, and a letter between the taps.
        assert!(!taps(&[1030, 1210], 2));
        assert!(!taps(&[1030], 2));
        assert!(!taps(&[1210], 2));
        assert!(!taps(&[1120], 2));

        // Heard too late to know what came between: unsure, never "nothing".
        assert!(!taps(&[], 60));
        // The watching stopped long before the second tap.
        let mut one = LonePress::new(1000 * MS, 1000 * MS);
        one.released(1060 * MS, 1060 * MS, 1000 * MS);
        one.pressed_again(1180 * MS);
        assert!(!one.alone());
        // The second tap itself, seen by the watch before the listener heard of it, is no other input.
        let mut one = LonePress::new(1000 * MS, 1000 * MS);
        one.look(1181 * MS, 1180 * MS);
        one.pressed_again(1180 * MS);
        assert!(one.alone());
        // A Mac that won't say, or keys pressed by a program: unsure.
        assert!(!LonePress::new(1000 * MS, 0).alone());
        assert!(!LonePress::new(1000 * MS, 700 * MS).alone());
    }

    #[test]
    fn stale_hold_timer_never_cancels_newer_press() {
        let mut g = GestureDetector::new();
        let t0 = Instant::now();
        // Press 1 arms a Hold timer (gen1), then releases early.
        let GestureOutcome::ArmHold { generation: gen1, .. } = g.on_modifier_down(SingleKey::RightOption, t0, false, true) else {
            panic!("expected ArmHold for press 1");
        };
        assert_eq!(g.on_modifier_up(SingleKey::RightOption, t0 + Duration::from_millis(120)), GestureOutcome::None);
        // Press 2 starts cleanly (gen2).
        let GestureOutcome::ArmHold { generation: gen2, .. } = g.on_modifier_down(SingleKey::RightOption, t0 + Duration::from_millis(250), false, true) else {
            panic!("expected ArmHold for press 2");
        };
        assert!(!g.is_hold_armed(gen1));
        assert!(g.is_hold_armed(gen2));

        // Stale timer from press 1 waking up with `interfered = true` must NOT taint press 2.
        assert_eq!(g.on_hold_timer_checked(gen1, true), GestureOutcome::None);
        assert!(g.is_hold_armed(gen2));
        assert_eq!(g.on_hold_timer_checked(gen2, false), GestureOutcome::Fired(Trigger::Hold(SingleKey::RightOption)));

        // Active timer with `interfered = true` DOES cancel its own press cleanly.
        g.reset();
        let GestureOutcome::ArmHold { generation: gen3, .. } = g.on_modifier_down(SingleKey::LeftControl, t0, false, true) else {
            panic!("expected ArmHold for press 3");
        };
        assert_eq!(g.on_hold_timer_checked(gen3, true), GestureOutcome::None);
        assert!(!g.is_hold_armed(gen3));
        // Releasing after an interfered hold must not seed a tap either.
        assert_eq!(g.on_modifier_up(SingleKey::LeftControl, t0 + Duration::from_millis(100)), GestureOutcome::None);
        assert_eq!(g.on_modifier_down(SingleKey::LeftControl, t0 + Duration::from_millis(180), false, false), GestureOutcome::None);
        assert_eq!(g.on_modifier_up(SingleKey::LeftControl, t0 + Duration::from_millis(240)), GestureOutcome::None);
    }
}
