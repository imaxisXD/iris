//! What makes a window's pictures into controls, for every window (Settings, setup, the confirm
//! card…): a window's render sets a dispatcher (`Live`) while it builds, and the controls in
//! `controls` ask it how far each is hovered and pressed. A state can also be forced
//! (`forcing`), as Swift's `\.forcedInteraction` does, so a sheet can draw every control at
//! rest, hovered, pressed and focused side by side (`components` scene) through the very code
//! the live window runs.
//!
//! Motion follows the Swift app's numbers (`DS.Motion`): hover, press and colour on
//! `DS.easeOut` (cubic-bezier 0.23, 1, 0.32, 1 over 0.15 s), the switch knob on
//! `spring(duration: 0.45, bounce: 0.2)`, the ink choice's marker on `DS.Motion.pill`
//! (`spring(duration: 0.4, bounce: 0.12)`). Each animated thing is tracked by an id: when the
//! value it's drawn from changes, it moves from where it was drawn to the new value. A thing seen
//! for the first time (a page just turned to) starts at rest, so nothing replays.
//!
//! Event handlers run after the page is built, so they capture what they need (`Live` is cheap
//! to clone); they never read the dispatcher.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::*;

use crate::parts::{at, sized, with_zoom, zoom};

/// What a control does when it's used.
pub type Act = Rc<dyn Fn(&mut Window, &mut App)>;

/// An action from a closure.
pub fn act(f: impl Fn(&mut Window, &mut App) + 'static) -> Act {
    Rc::new(f)
}

/// An action that changes the settings (saved at once, as Swift's `AppSettings` saves).
pub fn change(f: impl Fn(&mut crate::store::Settings) + 'static) -> Act {
    Rc::new(move |_, _| crate::app::change(&f))
}

/// The button after `on` among `all`, or before it going `back`, round and round, where Tab goes from
/// button to button. None of them yet: the keyboard is on `main`, the one Return presses.
pub fn next_button<T: Copy + PartialEq>(all: &[T], on: Option<T>, main: Option<T>, back: bool) -> Option<T> {
    let n = all.len();
    let at = on.or(main).and_then(|b| all.iter().position(|x| *x == b));
    all.get(match at {
        Some(i) => (i + if back { n - 1 } else { 1 }) % n,
        None if back => n.saturating_sub(1),
        None => 0,
    }).copied()
}

/// What Return presses: the button Tab has gone to, else `main`. Nothing when the one Tab went to has
/// gone since (it called the update off, or a fix came out): the key was meant for it, not for `main`.
pub fn pressed_button<T: Copy + PartialEq>(all: &[T], on: Option<T>, main: Option<T>) -> Option<T> {
    on.or(main).filter(|b| all.contains(b))
}

/// How a tracked value moves to a new one.
#[derive(Clone, Copy, Debug)]
pub enum Curve {
    /// `DS.Motion.fast`'s curve over this many seconds.
    Ease(f32),
    /// SwiftUI's `.spring(duration:bounce:)`.
    Spring(f32, f32),
}

impl Curve {
    /// `DS.easeOut`: hover, press, colour.
    pub const FAST: Curve = Curve::Ease(0.15);
    /// `DS.Motion.knob`.
    pub const KNOB: Curve = Curve::Spring(0.45, 0.2);

    /// Where it is `t` seconds in, 0 → 1 (a spring overshoots a touch).
    fn at(self, t: f32) -> f32 {
        let t = t / crate::parts::slow();
        match self {
            Curve::Ease(d) => ease_out((t / d).clamp(0.0, 1.0)),
            Curve::Spring(d, b) => spring(t, d, b),
        }
    }
    /// How long it takes to settle.
    fn length(self) -> f32 {
        crate::parts::slow() * match self {
            Curve::Ease(d) => d,
            Curve::Spring(d, _) => d * 1.75,
        }
    }
}

/// `DS.Motion`'s curve (`parts::ds_curve`).
pub fn ease_out(x: f32) -> f32 {
    crate::parts::ds_curve(x)
}

/// SwiftUI's `.spring(duration: d, bounce: b)` (`parts::swift_spring`).
pub fn spring(t: f32, d: f32, b: f32) -> f32 {
    crate::parts::swift_spring(t, d, b)
}

#[derive(Clone, Copy)]
struct Track {
    from: f32,
    to: f32,
    since: Instant,
    curve: Curve,
}

/// An analytical damped spring (`DS.Motion.pill` / SwiftUI `.spring(duration:bounce:)`), carrying
/// live position and velocity so mid-flight retargets redirect smoothly instead of restarting.
#[derive(Clone, Copy)]
struct SpringTrack {
    x0: f32,
    v0: f32,
    target: f32,
    since: Instant,
    duration: f32,
    bounce: f32,
}

impl SpringTrack {
    /// Evaluates `(position, velocity)` at `t` scaled seconds into the spring.
    fn eval(&self, t: f32) -> (f32, f32) {
        let e0 = self.x0 - self.target;
        if t <= 0.0 || (e0.abs() <= 1e-6 && self.v0.abs() <= 1e-6) {
            return (self.x0, self.v0);
        }
        let omega = std::f32::consts::TAU / self.duration.max(1e-3);
        let zeta = (1.0 - self.bounce).clamp(0.05, 1.0);
        if zeta >= 0.9999 {
            // Exact critically damped closed form: zero overshoot and C¹ velocity continuity.
            let decay = (-omega * t).exp();
            let c2 = self.v0 + omega * e0;
            let e = decay * (e0 + c2 * t);
            let v = decay * (self.v0 - omega * c2 * t);
            return (self.target + e, v);
        }
        let wd = omega * (1.0 - zeta * zeta).sqrt();
        let a = e0;
        let b = (self.v0 + zeta * omega * e0) / wd;
        let decay = (-zeta * omega * t).exp();
        let (sin, cos) = (wd * t).sin_cos();
        let e = decay * (a * cos + b * sin);
        let v = decay * (self.v0 * cos - ((zeta * omega * self.v0 + omega * omega * e0) / wd) * sin);
        (self.target + e, v)
    }

    fn settled(&self, t: f32, x: f32, v: f32) -> bool {
        let e0 = self.x0 - self.target;
        if e0.abs() <= 1e-6 && self.v0.abs() <= 1e-6 {
            return true;
        }
        if t >= self.duration * 2.2 {
            return true;
        }
        let omega = std::f32::consts::TAU / self.duration.max(1e-3);
        let scale = e0.abs().max(self.v0.abs() / omega).max(1e-3);
        t > 0.0 && (x - self.target).abs() <= 1e-3 * scale && v.abs() <= 1e-3 * scale * omega
    }
}

/// A move that plays once while something's pointed at (`Live::play`).
#[derive(Clone, Copy)]
struct Play {
    /// Seconds into the move at `since`; before 0, still waiting to begin.
    from: f32,
    since: Instant,
    /// How fast it runs from there, and which way: `ONWARD`, or one of the two ways home.
    rate: f32,
}

impl Play {
    /// A pointer only passing over sets nothing off.
    const WAIT: f32 = 0.04;
    const ONWARD: f32 = 1.0;
    /// The pointer left: back the way it came if it hadn't got this far through, else on to the end,
    /// quicker than it plays either way.
    const HALFWAY: f32 = 0.45;
    const BACK: f32 = -2.0;
    const HURRY: f32 = 3.0;
    /// Drawn 30 times a second when nothing quicker is moving. The timer comes short of two frames
    /// of a 60 Hz screen, or it would miss the second and be drawn at the third.
    const EVERY: Duration = Duration::from_millis(25);

    fn at(&self, now: Instant) -> f32 {
        self.from + self.rate * now.duration_since(self.since).as_secs_f32() / crate::parts::slow()
    }
}

/// State for a simultaneous in-place panel body cross-fade (`popLayout`).
struct BodySwap {
    key: String,
    current: Rc<crate::model::Panel>,
    outgoing: Option<Rc<crate::model::Panel>>,
    since: Instant,
    /// Last streaming snapshot time & partial byte length, throttling `Panel::clone()` during
    /// high-rate streaming so 60–120 Hz frames never deep-clone 10 KB+ strings.
    last_snap: Instant,
    last_gen_len: usize,
}

/// Paced tick interval for subtle breathing pulses (`WaitingText`, `ink_dots`): 8 Hz on Windows
/// and <=8-core machines (matching commit `9288837`'s waiting-flower budget), 30 Hz on >8-core
/// Macs so a 1.4 s sine breath stays buttery smooth without spinning 120 Hz ProMotion RAF.
pub fn pulse_tick_duration() -> Duration {
    static DELAY: std::sync::OnceLock<Duration> = std::sync::OnceLock::new();
    *DELAY.get_or_init(|| {
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        let forced_light = cfg!(feature = "tooling")
            && std::env::var("IRIS_LIGHT_CADENCE").is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
        if cfg!(windows) || forced_light || cores <= 8 {
            Duration::from_millis(125)
        } else {
            Duration::from_millis(33)
        }
    })
}

/// The window's moving parts: what's under the pointer, what's held down, each tracked value,
/// and where the controls that pop a menu were last drawn.
#[derive(Default)]
pub struct Anim {
    hovered: HashSet<String>,
    /// Pointed at by a test (`poke`), wherever the real pointer is.
    poked: HashSet<String>,
    pressed: HashSet<String>,
    tracks: HashMap<String, Track>,
    springs: HashMap<String, SpringTrack>,
    plays: HashMap<String, Play>,
    /// Where each roaming marker lives (`Live::roam`).
    homes: HashMap<String, f32>,
    pub bounds: HashMap<String, Bounds<Pixels>>,
    /// A marker's flight: the choice it left, the one it's going to, since when.
    flights: HashMap<String, (usize, usize, Instant)>,
    /// The controls each list that draws only its rows in view (`build_later`) drew last, and the
    /// ones being drawn now.
    lists: HashMap<&'static str, HashSet<String>>,
    drawing: Option<HashSet<String>>,
    /// Simultaneous in-place panel body cross-fade (`panel.rs`).
    body_swap: Option<BodySwap>,
    /// Measured panel chrome height (`paper_h - body_h`) at full scale, so `opening::scene`
    /// places the paper from `chrome_h + animated_body_h` with zero frame lag.
    pub panel_chrome_h: Option<f32>,
    /// Controls whose menu is open.
    open: HashSet<String>,
    /// The control Tab has gone to, in a window whose keys go from button to button: it wears the
    /// pen ring, and Return and Space press it.
    pub keyed: Option<String>,
    /// The note demo's clock (`NotesSection`).
    pub demo: DemoClock,
    /// Frame counter and start instant for contiguous breathing pulses (`WaitingText`), so each
    /// wait begins at full opacity (`1.0`) rather than a random global phase.
    frame_id: u64,
    pulse_frame: u64,
    pulse_since: Option<Instant>,
    /// Separate contiguous pulse clock for `WaitingText` so leaving `Phase::Preparing` into
    /// `Phase::Generating("")` always starts at full opacity (`1.0`) even though the `Checking…`
    /// button's `ink_dots` have been pulsing throughout the wake.
    wait_text_frame: u64,
    wait_text_since: Option<Instant>,
    /// How long the window has been busy, frame after frame (`busy_for`).
    busy_frame: u64,
    busy_since: Option<Instant>,
    /// Something is still moving at display cadence (springs, fades): request an animation frame.
    pub moving: bool,
    /// Something moves that needn't be drawn at display cadence (`WaitingText` and `ink_dots`
    /// breathing, an icon's move): how soon it wants drawing again, by a timer instead of
    /// 60–144 Hz `request_animation_frame`.
    paced: Option<Duration>,
    /// When the timer already on its way for this view goes off.
    timer: Option<Instant>,
}

/// When a window draws its next frame of what's moving on it.
#[derive(Debug, PartialEq)]
enum Redraw {
    NextFrame,
    At(Instant),
}

impl Anim {
    /// True while a coalesced pulse timer task is already scheduled for this view, letting
    /// `OpeningView` avoid scheduling a duplicate out-of-phase waiting tick.
    pub fn has_pulse_timer(&self) -> bool {
        self.timer.is_some()
    }

    /// Whether the pointer came onto `id` and hasn't been heard to leave.
    #[cfg(all(test, feature = "tooling"))]
    pub fn is_on(&self, id: &str) -> bool {
        self.hovered.contains(id)
    }

    /// Whether `id`'s move is being played (`play`).
    #[cfg(all(test, feature = "tooling"))]
    pub fn is_playing(&self, id: &str) -> bool {
        self.plays.contains_key(id)
    }

    /// Where the marker `id` last set off from, and where to (`roam`).
    #[cfg(all(test, feature = "tooling"))]
    pub fn journey(&self, id: &str) -> Option<(f32, f32)> {
        self.springs.get(id).map(|s| (s.x0, s.target))
    }

    /// Before `window` is drawn: nothing has asked to move yet.
    pub fn begin_frame(&mut self, window: &mut Window, cx: &mut App) {
        self.frame_id = self.frame_id.wrapping_add(1);
        self.moving = false;
        self.paced = None;
        #[cfg(windows)]
        if pointer_slipped_away(window) {
            pointer_left(window, cx);
        }
        #[cfg(not(windows))]
        let _ = (window, cx);
    }

    /// Something wants drawing again in `every`, if nothing has the window drawn sooner.
    fn pace(&mut self, every: Duration) {
        self.paced = Some(self.paced.map_or(every, |p| p.min(every)));
    }

    /// What to ask for once a frame is built (none: nothing moves, or a timer that comes in time
    /// is on its way already).
    fn redraw(&self, now: Instant) -> Option<Redraw> {
        if self.moving {
            return Some(Redraw::NextFrame);
        }
        let due = now + self.paced?;
        self.timer.is_none_or(|t| t > due).then_some(Redraw::At(due))
    }

    /// Forgets every tracked value (a page turned), so the next page starts at rest.
    pub fn reset(&mut self) {
        self.turn_page(|_| false);
    }

    /// `reset`, but for the controls that `stay`: the ones round the page (Settings' rail), whose
    /// hover and motion carry on as it turns.
    pub fn turn_page(&mut self, stay: impl Fn(&str) -> bool) {
        // `hover:<id>` and `press:<id>` are the control's too.
        let keeps = |key: &str| stay(key.split_once(':').map_or(key, |(_, id)| id));
        self.tracks.retain(|k, _| keeps(k));
        self.springs.retain(|k, _| keeps(k));
        self.plays.retain(|k, _| keeps(k));
        self.homes.retain(|k, _| keeps(k));
        self.bounds.retain(|k, _| keeps(k));
        self.hovered.retain(|k| keeps(k));
        self.poked.retain(|k| keeps(k));
        self.pressed.retain(|k| keeps(k));
        self.keyed = self.keyed.take().filter(|k| keeps(k));
        self.flights.clear();
        self.lists.clear();
        self.body_swap = None;
        self.panel_chrome_h = None;
        self.pulse_since = None;
        self.wait_text_since = None;
        self.busy_since = None;
    }

    /// Forgets the pointer was ever on control `id`.
    fn forget(&mut self, id: &str) {
        self.hovered.remove(id);
        self.pressed.remove(id);
        self.bounds.remove(id);
        self.tracks.remove(&format!("hover:{id}"));
        self.tracks.remove(&format!("press:{id}"));
    }

    fn track(&mut self, id: &str, target: f32, curve: Curve, now: Instant) -> f32 {
        let tr = self.tracks.entry(id.to_string()).or_insert(Track { from: target, to: target, since: now, curve });
        let shown = |tr: &Track| {
            let t = now.duration_since(tr.since).as_secs_f32();
            tr.from + (tr.to - tr.from) * tr.curve.at(t)
        };
        if (tr.to - target).abs() > 1e-6 {
            let at_now = shown(tr);
            *tr = Track { from: at_now, to: target, since: now, curve };
        }
        let t = now.duration_since(tr.since).as_secs_f32();
        if t < tr.curve.length() && (tr.to - tr.from).abs() > 1e-6 {
            self.moving = true;
            shown(tr)
        } else {
            tr.to
        }
    }

    fn spring(&mut self, id: &str, target: f32, duration: f32, bounce: f32, now: Instant) -> (f32, bool) {
        let slow = crate::parts::slow().max(1e-3);
        let tr = self.springs.entry(id.to_string()).or_insert(SpringTrack {
            x0: target,
            v0: 0.0,
            target,
            since: now,
            duration,
            bounce,
        });
        if (tr.target - target).abs() > 1e-6 {
            let elapsed = now.duration_since(tr.since).as_secs_f32() / slow;
            let (cur_x, cur_v) = tr.eval(elapsed);
            *tr = SpringTrack { x0: cur_x, v0: cur_v, target, since: now, duration, bounce };
        }
        let elapsed = now.duration_since(tr.since).as_secs_f32() / slow;
        let (x, v) = tr.eval(elapsed);
        if tr.settled(elapsed, x, v) {
            tr.x0 = tr.target;
            tr.v0 = 0.0;
            (tr.target, false)
        } else {
            self.moving = true;
            (x, true)
        }
    }

    fn roam(&mut self, id: &str, home: f32, away: Option<f32>, duration: f32, bounce: f32, now: Instant) -> Option<f32> {
        // Where a thing is drawn is rounded to a pixel, so a point off is where it was.
        let moved_house = self.homes.insert(id.to_string(), home).is_some_and(|h| (h - home).abs() > 1.0);
        if moved_house && away.is_none() {
            self.springs.remove(id);
        }
        let (x, moving) = self.spring(id, away.unwrap_or(home), duration, bounce, now);
        (moving || away.is_some_and(|a| a != home)).then_some(x)
    }

    fn play(&mut self, id: &str, on: bool, length: f32, now: Instant) -> Option<f32> {
        let mut p = match self.plays.get(id) {
            Some(p) => *p,
            None if on => Play { from: -Play::WAIT, since: now, rate: Play::ONWARD },
            None => return None,
        };
        if on != (p.rate == Play::ONWARD) {
            let from = p.at(now);
            let rate = if on {
                Play::ONWARD
            } else if from < length * Play::HALFWAY {
                Play::BACK
            } else {
                Play::HURRY
            };
            p = Play { from, since: now, rate };
        }
        let at = p.at(now);
        let over = at >= length;
        if !on && (at <= 0.0 || over) {
            self.plays.remove(id);
            return None;
        }
        // Played through, it's kept until the pointer goes: it plays once a visit.
        self.plays.insert(id.to_string(), p);
        if over {
            return None;
        }
        self.pace(Play::EVERY);
        (at > 0.0).then_some(at)
    }
}

/// `NotesSection`'s clock: with nothing pointed at, the stage plays every message in turn;
/// pointing at a row holds that row's clip; letting go carries on the run from the one held.
pub struct DemoClock {
    pub start: Instant,
    pub first: usize,
    pub held: Option<usize>,
}

impl Default for DemoClock {
    fn default() -> Self {
        DemoClock { start: Instant::now(), first: 0, held: None }
    }
}

impl DemoClock {
    /// The pointer came onto row `row` (`Some`) or left it (`None`).
    pub fn hold(&mut self, note: Option<usize>, row: usize) {
        let note = match note {
            Some(n) => Some(n),
            None if self.held == Some(row) => None,
            None => return,
        };
        if note == self.held {
            return;
        }
        if note.is_none() && let Some(h) = self.held {
            self.first = h;
        }
        self.held = note;
        self.start = Instant::now();
    }

    /// The clip on the stage and how far into it, `length` seconds a clip, `count` clips.
    pub fn playing(&self, now: Instant, length: f64, count: usize, still: Option<&dyn Fn(usize) -> f64>) -> (usize, f64) {
        if count == 0 {
            return (0, 0.0);
        }
        if let Some(landed) = still {
            let n = self.held.unwrap_or(self.first).min(count - 1);
            return (n, landed(n));
        }
        if !(length.is_finite() && length > 0.0) {
            let n = self.held.unwrap_or(self.first) % count;
            return (n, 0.0);
        }
        let slow = (crate::parts::slow() as f64).max(1e-6);
        let elapsed = now.saturating_duration_since(self.start).as_secs_f64() / slow;
        let local = elapsed % length;
        match self.held {
            Some(h) => (h.min(count - 1), local),
            None => ((self.first.wrapping_add((elapsed / length) as usize)) % count, local),
        }
    }
}

/// Hover, press and keyboard focus for one control (`Interaction`): hover and press run 0 → 1 as
/// they fade in.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Interaction {
    pub hover: f32,
    pub pressed: f32,
    pub focused: bool,
}

impl Interaction {
    #[cfg(feature = "tooling")]
    pub const REST: Interaction = Interaction { hover: 0.0, pressed: 0.0, focused: false };
    pub const HOVER: Interaction = Interaction { hover: 1.0, pressed: 0.0, focused: false };
    /// Pressed is under the pointer too, as Swift's sheet draws it.
    #[cfg(feature = "tooling")]
    pub const PRESSED: Interaction = Interaction { hover: 1.0, pressed: 1.0, focused: false };
    #[cfg(feature = "tooling")]
    pub const FOCUSED: Interaction = Interaction { hover: 0.0, pressed: 0.0, focused: true };
}

thread_local! {
    static FORCED: std::cell::Cell<Option<Interaction>> = const { std::cell::Cell::new(None) };
}

/// Builds with every control drawn in `state` (`\.forcedInteraction`).
#[cfg(feature = "tooling")]
pub fn forcing<R>(state: Interaction, f: impl FnOnce() -> R) -> R {
    let before = FORCED.replace(Some(state));
    let r = f();
    FORCED.set(before);
    r
}

/// The state being forced, if one is.
pub fn forced() -> Option<Interaction> {
    FORCED.get()
}

/// The dispatcher: set while a live window builds.
#[derive(Clone)]
pub struct Live {
    pub anim: Rc<RefCell<Anim>>,
    /// The view to draw again when something moves (none for a sheet drawn once).
    pub view: Option<AnyWeakEntity>,
    pub now: Instant,
    pub reduce_motion: bool,
    /// Where the pointer is in the window, as this frame is built (none: not known).
    pub mouse: Option<Point<Pixels>>,
    /// The window's display scale factor (2.0 on Retina, 1.0 on standard displays).
    pub scale: f32,
}

thread_local! {
    static LIVE: RefCell<Option<Live>> = const { RefCell::new(None) };
}

/// The dispatcher, while the live window builds its page; none in a snapshot.
pub fn get() -> Option<Live> {
    LIVE.with(|l| l.borrow().clone())
}

/// Builds with `live` set, and clears it after (even if building panics).
pub fn with<R>(live: Live, f: impl FnOnce() -> R) -> R {
    struct Clear;
    impl Drop for Clear {
        fn drop(&mut self) {
            LIVE.with(|l| *l.borrow_mut() = None);
        }
    }
    LIVE.with(|l| *l.borrow_mut() = Some(live));
    let _clear = Clear;
    f()
}

impl Live {
    /// A dispatcher for a picture drawn once (the component sheet): nothing moves.
    pub fn still() -> Live {
        Self::still_at(2.0)
    }

    /// A dispatcher for a picture drawn once at a specific display scale factor.
    pub fn still_at(scale: f32) -> Live {
        Live { anim: Rc::new(RefCell::new(Anim::default())), view: None, now: Instant::now(), reduce_motion: false, mouse: None, scale }
    }

    /// The state `id` draws in: forced, else as the pointer and keyboard have it. `presses`:
    /// whether it can be pressed at all (a disabled control never is).
    pub fn state(&self, id: &str, presses: bool) -> Interaction {
        if let Some(f) = forced() {
            return Interaction { pressed: if presses { f.pressed } else { 0.0 }, ..f };
        }
        let focused = presses && self.keyed(id);
        Interaction { hover: self.hover(id), pressed: if presses { self.press(id) } else { 0.0 }, focused }
    }

    /// Whether the keyboard is on `id`, one that can't be pressed just now too.
    pub fn keyed(&self, id: &str) -> bool {
        self.anim.borrow().keyed.as_deref() == Some(id)
    }

    /// Asks the window to draw again.
    pub fn notify(&self, cx: &mut App) {
        if let Some(e) = self.view.as_ref().and_then(|v| v.upgrade()) {
            cx.notify(e.entity_id());
        }
    }

    /// A value drawn from `target`, moving there on `curve` when it changes. Under Reduce
    /// Motion springs are quick fades instead (`DS.Motion.fast`), as Swift drops their travel.
    pub fn track(&self, id: &str, target: f32, curve: Curve) -> f32 {
        let curve = match curve {
            Curve::Spring(..) if self.reduce_motion => Curve::FAST,
            c => c,
        };
        self.anim.borrow_mut().track(id, target, curve, self.now)
    }

    /// How far something that began at `then` has come, 0 → 1 over `secs`, drawing on until it's there. In a
    /// picture drawn once, and under Reduce Motion, it's there already.
    pub fn since(&self, then: Instant, secs: f32) -> f32 {
        if self.view.is_none() || self.reduce_motion {
            return 1.0;
        }
        let u = self.now.saturating_duration_since(then).as_secs_f32() / (secs * crate::parts::slow());
        if u < 1.0 {
            self.anim.borrow_mut().moving = true;
        }
        u.min(1.0)
    }

    /// A value driven by an analytical damped spring (`DS.Motion.pill`), preserving live velocity
    /// when retargeted mid-flight. Under Reduce Motion it lands immediately with no travel.
    /// Returns `(current_value, still_moving)`.
    pub fn spring(&self, id: &str, target: f32, duration: f32, bounce: f32) -> (f32, bool) {
        if self.reduce_motion {
            return (target, false);
        }
        self.anim.borrow_mut().spring(id, target, duration, bounce, self.now)
    }

    /// Forgets spring `id`: its next `spring` call starts at rest on its target.
    pub fn spring_reset(&self, id: &str) {
        self.anim.borrow_mut().springs.remove(id);
    }

    /// Where to draw a marker that lives at `home` and goes `away` to what's pointed at, on a spring
    /// (`Live::spring`); none while it's in at home. When home itself moves with nothing pointed at
    /// (a page turned from elsewhere), it's simply home there: nobody sent it anywhere.
    pub fn roam(&self, id: &str, home: f32, away: Option<f32>, duration: f32, bounce: f32) -> Option<f32> {
        if self.reduce_motion {
            return away.filter(|a| *a != home);
        }
        self.anim.borrow_mut().roam(id, home, away, duration, bounce, self.now)
    }

    /// How many seconds into its `length` a move that plays while `id` is pointed at (`on`) has got;
    /// none when there's nothing to draw but the thing at rest: before it, after it, and always
    /// under Reduce Motion. It plays once a visit, and when the pointer leaves it takes the shorter
    /// way back to rest, so it's never cut off and never left halfway.
    pub fn play(&self, id: &str, on: bool, length: f32) -> Option<f32> {
        if self.reduce_motion {
            self.anim.borrow_mut().plays.remove(id);
            return None;
        }
        self.anim.borrow_mut().play(id, on, length, self.now)
    }

    /// Scaled seconds elapsed since a contiguous breathing wait (`WaitingText`) began, resetting
    /// cleanly to `0.0` (full opacity) whenever a wait starts anew.
    pub fn pulse_elapsed(&self) -> f32 {
        let mut a = self.anim.borrow_mut();
        let frame = a.frame_id;
        let fresh = a.pulse_since.is_none() || (a.pulse_frame != frame && a.pulse_frame + 1 != frame);
        if fresh {
            a.pulse_since = Some(self.now);
        }
        a.pulse_frame = frame;
        a.pace(pulse_tick_duration());
        let since = a.pulse_since.unwrap_or(self.now);
        self.now.duration_since(since).as_secs_f32() / crate::parts::slow().max(1e-3)
    }

    /// How far in something is that shows once the window has been busy for `after` seconds, 0 → 1. Asked on
    /// every busy frame; it has the window draw again until it's there, and never after.
    pub fn busy_for(&self, after: f32) -> f32 {
        let mut a = self.anim.borrow_mut();
        let frame = a.frame_id;
        if a.busy_since.is_none() || (a.busy_frame != frame && a.busy_frame + 1 != frame) {
            a.busy_since = Some(self.now);
        }
        a.busy_frame = frame;
        let e = self.now.duration_since(a.busy_since.unwrap_or(self.now)).as_secs_f32() / crate::parts::slow().max(1e-3) - after;
        if e < 0.0 {
            a.pace(pulse_tick_duration());
        } else if e < 0.15 {
            a.moving = true;
        }
        ease_out((e / 0.15).clamp(0.0, 1.0))
    }

    /// Scaled seconds elapsed since `WaitingText` (`Phase::Generating("")`) began breathing,
    /// isolated from the `Checking…` button's `ink_dots` clock so transitioning from
    /// `Phase::Preparing` into `Phase::Generating("")` never snaps from 1.0 to 0.45 opacity.
    pub fn waiting_text_elapsed(&self) -> f32 {
        let mut a = self.anim.borrow_mut();
        let frame = a.frame_id;
        let fresh = a.wait_text_since.is_none() || (a.wait_text_frame != frame && a.wait_text_frame + 1 != frame);
        if fresh {
            a.wait_text_since = Some(self.now);
        }
        a.wait_text_frame = frame;
        a.pace(pulse_tick_duration());
        let since = a.wait_text_since.unwrap_or(self.now);
        self.now.duration_since(since).as_secs_f32() / crate::parts::slow().max(1e-3)
    }

    /// A flight between choices: `(from, to, elapsed_scaled_s)`. While `from != to` and
    /// `elapsed_scaled_s < duration`, marks the window as moving so it draws another frame.
    /// Once settled (`elapsed_scaled_s >= duration`), returns `(to, to, duration)`.
    pub fn flight_elapsed(&self, id: &str, target: usize, duration: f32) -> (usize, usize, f32) {
        let mut a = self.anim.borrow_mut();
        let f = a.flights.entry(id.to_string()).or_insert((target, target, self.now));
        if f.1 != target {
            *f = (f.1, target, self.now);
        }
        let (from, to, since) = *f;
        let slow = crate::parts::slow().max(1e-3);
        let elapsed = self.now.duration_since(since).as_secs_f32() / slow;
        if from != to && elapsed < duration {
            a.moving = true;
            (from, to, elapsed)
        } else {
            (to, to, duration)
        }
    }

    /// Tracks the panel's displayed body keyed by `key`. When `key` changes, keeps the previous
    /// panel as an outgoing layer for `duration` scaled seconds so incoming and outgoing content
    /// cross-fade simultaneously (`popLayout`), marking the window as moving while active.
    pub fn body_swap(&self, panel: &crate::model::Panel, key: String, duration: f32) -> Option<(Rc<crate::model::Panel>, f32)> {
        let mut a = self.anim.borrow_mut();
        let slow = crate::parts::slow().max(1e-3);
        let gen_len = match &panel.phase {
            crate::model::Phase::Generating(s) => s.len(),
            _ => 0,
        };
        match &mut a.body_swap {
            None => {
                a.body_swap = Some(BodySwap {
                    key,
                    current: Rc::new(panel.clone()),
                    outgoing: None,
                    since: self.now,
                    last_snap: self.now,
                    last_gen_len: gen_len,
                });
                None
            }
            Some(s) => {
                if s.key != key {
                    let prev = std::mem::replace(&mut s.current, Rc::new(panel.clone()));
                    s.key = key;
                    s.outgoing = Some(prev);
                    s.since = self.now;
                    s.last_snap = self.now;
                    s.last_gen_len = gen_len;
                } else if matches!(panel.phase, crate::model::Phase::Generating(_)) {
                    // Snapshot the latest generating text on first non-empty arrival and at most
                    // every 150 ms thereafter, avoiding 10 KB+ deep clones at 60–120 Hz.
                    let first_text = s.last_gen_len == 0 && gen_len > 0;
                    let interval_due = gen_len != s.last_gen_len
                        && self.now.duration_since(s.last_snap) >= Duration::from_millis(150);
                    if first_text || interval_due {
                        s.current = Rc::new(panel.clone());
                        s.last_snap = self.now;
                        s.last_gen_len = gen_len;
                    }
                } else if s.current.skipped != panel.skipped || s.current.picked != panel.picked {
                    // A fix undone since the answer came in: it leaves as it was last seen, or the
                    // words put back would turn into Iris's again on their way out.
                    s.current = Rc::new(panel.clone());
                }
                let elapsed = self.now.duration_since(s.since).as_secs_f32() / slow;
                if elapsed < duration {
                    if let Some(out) = s.outgoing.clone() {
                        a.moving = true;
                        return Some((out, elapsed));
                    }
                } else {
                    s.outgoing = None;
                }
                None
            }
        }
    }

    /// Whether `id`'s menu is open.
    pub fn is_open(&self, id: &str) -> bool {
        self.anim.borrow().open.contains(id)
    }

    pub fn set_open(&self, id: &str, on: bool) {
        let mut a = self.anim.borrow_mut();
        if on { a.open.insert(id.to_string()); } else { a.open.remove(id); }
    }

    /// The pointer is on `id`.
    pub fn is_hovered(&self, id: &str) -> bool {
        if let Some(f) = forced() {
            return f.hover > 0.5;
        }
        let mut a = self.anim.borrow_mut();
        if a.poked.contains(id) {
            return true;
        }
        if !a.hovered.contains(id) {
            return false;
        }
        // The pointer left without a word (GPUI can miss a leave as a page turns or the window
        // goes behind another): it's where the pointer is that counts, as SwiftUI's onHover.
        if let (Some(m), Some(b)) = (self.mouse, a.bounds.get(id))
            && !b.contains(&m)
        {
            a.hovered.remove(id);
            return false;
        }
        true
    }

    /// How far `id`'s hover look has come in (0 → 1, fading on `DS.easeOut` both ways).
    pub fn hover(&self, id: &str) -> f32 {
        if let Some(f) = forced() {
            return f.hover;
        }
        let on = self.is_hovered(id);
        if let Some(d) = &mut self.anim.borrow_mut().drawing {
            d.insert(id.to_string());
        }
        self.track(&format!("hover:{id}"), on as u8 as f32, Curve::FAST)
    }

    /// How far `id` is pressed in (0 → 1).
    pub fn press(&self, id: &str) -> f32 {
        if let Some(f) = forced() {
            return f.pressed;
        }
        let on = self.anim.borrow().pressed.contains(id);
        self.track(&format!("press:{id}"), on as u8 as f32, Curve::FAST)
    }

    /// A handler that keeps `id`'s hover, then calls `also`.
    pub fn hover_handler(&self, id: &str, also: Option<Rc<dyn Fn(bool, &mut App)>>) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
        let (live, id) = (self.clone(), id.to_string());
        move |on: &bool, window, cx| {
            // Under /verify the pointer is never a person's: an accessibility press synthesizes a
            // click there, and Swift's controls take no hover from those presses.
            if crate::driven::on() {
                return;
            }
            {
                let mut a = live.anim.borrow_mut();
                // GPUI says the pointer has left as soon as it moves with the button down. A click by
                // an unsteady hand isn't a leave: that's when it's off it (`bounds_marker` hears it go).
                let held = a.pressed.contains(&id) && a.bounds.get(&id).is_some_and(|b| b.contains(&window.mouse_position()));
                if *on || held { a.hovered.insert(id.clone()); } else { a.hovered.remove(&id); }
            }
            if let Some(f) = &also {
                f(*on, cx);
            }
            live.notify(cx);
        }
    }

    pub fn set_pressed(&self, id: &str, on: bool, cx: &mut App) {
        let changed = {
            let mut a = self.anim.borrow_mut();
            if on { a.pressed.insert(id.to_string()) } else { a.pressed.remove(id) }
        };
        if changed {
            self.notify(cx);
        }
    }

    /// Where `id` was last drawn, in the window.
    pub fn bounds(&self, id: &str) -> Option<Bounds<Pixels>> {
        self.anim.borrow().bounds.get(id).copied()
    }
}

/// The pointer has left the window. GPUI goes on taking its last place there for where it is, so what
/// it shot out from would stay pointed at, hint and all: it's told the pointer is nowhere in the window.
///
/// On Windows every window built here finds out for itself (`Anim::begin_frame`). On a Mac a window has
/// to listen for it (`pointer_exit`).
fn pointer_left(window: &mut Window, cx: &mut App) {
    let nowhere = MouseMoveEvent { position: point(px(-1.0), px(-1.0)), pressed_button: None, modifiers: window.modifiers() };
    window.defer(cx, |window, cx| {
        window.dispatch_event(PlatformInput::MouseMove(nowhere), cx);
    });
}

/// Whether the pointer has left the window since the window last heard of it. All Windows says is that
/// it isn't over the window now, and it says the same of one resting on Minimise, Maximise or Close:
/// taken for gone, it would have nothing under it, and the click would do nothing.
#[cfg(windows)]
fn pointer_slipped_away(window: &Window) -> bool {
    use windows::Win32::{Foundation::POINT, Graphics::Gdi::ScreenToClient, UI::WindowsAndMessaging::GetCursorPos};
    let heard = window.mouse_position();
    if window.is_window_hovered() || !Bounds::new(Point::default(), window.viewport_size()).contains(&heard) {
        return false;
    }
    let Some(handle) = crate::win32_handle(window) else { return false };
    let mut now = POINT::default();
    if unsafe { GetCursorPos(&mut now).is_err() || !ScreenToClient(handle, &mut now).as_bool() } {
        return false;
    }
    let now = point(px(now.x as f32), px(now.y as f32)) / window.scale_factor();
    (now.x - heard.x).abs() > px(1.0) || (now.y - heard.y).abs() > px(1.0)
}

/// Draws nothing, and hears the pointer leave the window it's in (`pointer_left`). GPUI's own
/// `on_mouse_exit` says nothing if the last thing pressed was a key.
pub fn pointer_exit() -> AnyElement {
    canvas(|_, _, _| (), |_, _, window, _| {
        window.on_mouse_event(|_: &MouseExitEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble {
                pointer_left(window, cx);
            }
        });
    })
    .absolute().size_0().into_any_element()
}

/// Records where its parent is drawn under `id` (for a menu to pop from it). Fills the parent.
/// While the parent's held down, it also hears the pointer dragged off it, which GPUI doesn't tell
/// (`Live::hover_handler`).
pub fn bounds_marker(live: &Live, id: &str) -> AnyElement {
    let (anim, live, id) = (live.anim.clone(), live.clone(), id.to_string());
    let name = id.clone();
    canvas(move |b, _, _| {
        anim.borrow_mut().bounds.insert(name, b);
    }, move |b, _, window, _| {
        if !live.anim.borrow().pressed.contains(&id) {
            return;
        }
        window.on_mouse_event(move |e: &MouseMoveEvent, _, _, cx| {
            if !b.contains(&e.position) && live.anim.borrow_mut().hovered.remove(&id) {
                live.notify(cx);
            }
        });
    })
    .absolute().top_0().left_0().size_full().into_any_element()
}

/// Makes `el` (already `w`×`h`) a button live: hover and press tracked under `id`, squeezed to
/// `squeeze` of its size while held (`SqueezeStyle`; none under Reduce Motion), `act` on click.
/// `build` draws the face given how far hover has come in; under a squeeze it's laid out smaller,
/// centred in its box, because GPUI can't scale a box.
pub fn pressable(live: &Live, id: &str, w: f32, h: f32, squeeze: f32, act: Option<Act>, build: impl FnOnce(f32) -> AnyElement) -> Stateful<Div> {
    pressable_hearing(live, id, w, h, squeeze, act, None, build)
}

/// `pressable`, also telling `also` when the pointer comes onto it or leaves (GPUI takes one
/// hover handler an element).
#[allow(clippy::too_many_arguments)]
pub fn pressable_hearing(live: &Live, id: &str, w: f32, h: f32, squeeze: f32, act: Option<Act>, also: Option<Rc<dyn Fn(bool, &mut App)>>, build: impl FnOnce(f32) -> AnyElement) -> Stateful<Div> {
    let hover = live.hover(id);
    let press = if act.is_some() { live.press(id) } else { 0.0 };
    let k = if live.reduce_motion { 1.0 } else { 1.0 - (1.0 - squeeze) * press };
    let face = if (1.0 - k).abs() > 1e-4 {
        let outer = zoom();
        let inner = with_zoom(outer * k, || build(hover));
        at(inner, (w - w * k) / 2.0, (h - h * k) / 2.0).into_any_element()
    } else {
        at(build(hover), 0.0, 0.0).into_any_element()
    };
    let mut el = sized(w, h).child(face).child(bounds_marker(live, id)).id(SharedString::from(format!("live-{id}")));
    // Keyboard focus: a pen ring 4 points outside (`focusRing`).
    if forced().is_some_and(|f| f.focused) {
        el = el.child(crate::controls::focus_ring(w, h));
    }
    // A sheet drawn once has nothing to hear.
    if live.view.is_none() {
        return el;
    }
    el = el.on_hover(live.hover_handler(id, also));
    if let Some(a) = act {
        let (l1, l2, l3, i1, i2, i3) = (live.clone(), live.clone(), live.clone(), id.to_string(), id.to_string(), id.to_string());
        el = el
            .on_mouse_down(MouseButton::Left, move |_, _, cx| l1.set_pressed(&i1, true, cx))
            .on_mouse_up(MouseButton::Left, move |_, _, cx| l2.set_pressed(&i2, false, cx))
            .on_mouse_up_out(MouseButton::Left, {
                let l = live.clone();
                let i = id.to_string();
                move |_, _, cx| l.set_pressed(&i, false, cx)
            })
            .on_click(move |_, window, cx| {
                l3.set_pressed(&i3, false, cx);
                a(window, cx);
                l3.notify(cx);
            });
    }
    el
}

/// Two colours mixed, `k` of the way from `a` to `b`.
pub fn mix(a: crate::riso::Rgb8, b: crate::riso::Rgb8, k: f32) -> crate::riso::Rgb8 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * k.clamp(0.0, 1.0)).round() as u8;
    (m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

/// A colour at `alpha` (washes fade by their ink's alpha).
pub fn alpha(c: Rgba, a: f32) -> Rgba {
    Rgba { a: c.a * a.clamp(0.0, 1.0), ..c }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's own `test` attribute would shadow the standard one.
    use std::time::{Duration, Instant};
    use super::{Anim, Redraw, ease_out, spring};

    #[test]
    fn curves_run_from_zero_to_one() {
        assert!(ease_out(0.0).abs() < 1e-6 && (ease_out(1.0) - 1.0).abs() < 1e-6);
        // The fast tier is mostly there early on.
        assert!(ease_out(0.3) > 0.8);
        assert!(spring(0.0, 0.45, 0.2).abs() < 1e-4);
        assert!((spring(0.45 * 1.75, 0.45, 0.2) - 1.0).abs() < 0.01);
        // A bounce overshoots.
        assert!((0..100).any(|i| spring(i as f32 * 0.01, 0.45, 0.2) > 1.01));
    }

    #[test]
    fn spring_track_matches_swift_spring_and_retargets_smoothly() {
        let t0 = Instant::now();
        let mut anim = Anim::default();
        // First sight starts at rest.
        assert_eq!(anim.spring("x", 0.0, 0.4, 0.12, t0), (0.0, false));
        // Retarget to 100.0; at t = 0.1 s it must match `swift_spring(0.1, 0.4, 0.12) * 100.0`.
        let (x0, moving0) = anim.spring("x", 100.0, 0.4, 0.12, t0);
        assert!(moving0 && x0.abs() < 1e-4);
        let t1 = t0 + Duration::from_millis(100);
        let (x1, moving1) = anim.spring("x", 100.0, 0.4, 0.12, t1);
        assert!(moving1);
        let expected = spring(0.1, 0.4, 0.12) * 100.0;
        assert!((x1 - expected).abs() < 1e-3, "got {x1}, expected {expected}");
        // Mid-flight retarget to 220.0 preserves position (no teleport) and continues forward smoothly.
        let (x_retarget, moving_r) = anim.spring("x", 220.0, 0.4, 0.12, t1);
        assert!(moving_r && (x_retarget - x1).abs() < 1e-3);
        let t2 = t1 + Duration::from_millis(16);
        let (x2, _) = anim.spring("x", 220.0, 0.4, 0.12, t2);
        assert!(x2 > x_retarget, "velocity should carry marker forward: {x_retarget} -> {x2}");
        // Eventually settles cleanly on target.
        let t_end = t1 + Duration::from_millis(1000);
        assert_eq!(anim.spring("x", 220.0, 0.4, 0.12, t_end), (220.0, false));
    }

    #[test]
    fn critically_damped_spring_never_overshoots_and_retargets_smoothly() {
        let t0 = Instant::now();
        let mut anim = Anim::default();
        assert_eq!(anim.spring("h", 61.0, 0.24, 0.0, t0), (61.0, false));
        // Shrink from 61 → 17 pt: must be strictly monotonic decreasing with zero overshoot below 17.
        let (h0, m0) = anim.spring("h", 17.0, 0.24, 0.0, t0);
        assert!(m0 && (h0 - 61.0).abs() < 1e-4);
        let mut prev = h0;
        for ms in (8..=360).step_by(8) {
            let (h, _) = anim.spring("h", 17.0, 0.24, 0.0, t0 + Duration::from_millis(ms));
            assert!(h <= prev + 1e-4, "must decrease monotonically: {prev} -> {h} at {ms}ms");
            assert!(h >= 17.0 - 1e-4, "critically damped spring overshot target at {ms}ms: {h}");
            prev = h;
        }
        // Settles cleanly on target.
        assert_eq!(anim.spring("h", 17.0, 0.24, 0.0, t0 + Duration::from_millis(600)), (17.0, false));

        // Mid-flight reversal preserves position with zero teleport.
        let t_rev = t0 + Duration::from_millis(700);
        let _ = anim.spring("h", 61.0, 0.24, 0.0, t_rev);
        let t_mid = t_rev + Duration::from_millis(60);
        let (h_mid, m_mid) = anim.spring("h", 61.0, 0.24, 0.0, t_mid);
        assert!(m_mid && h_mid > 25.0 && h_mid < 55.0);
        let (h_after_rev, m_rev) = anim.spring("h", 17.0, 0.24, 0.0, t_mid);
        assert!(m_rev && (h_after_rev - h_mid).abs() < 1e-3);
    }

    /// `Anim::play` as a window would ask for it, a frame every 8 ms from `from` to `to`, `on` being
    /// where the pointer is. What each frame drew.
    fn played(anim: &mut Anim, t0: Instant, from: u64, to: u64, on: bool) -> Vec<Option<f32>> {
        (from..to).step_by(8).map(|ms| anim.play("icon", on, 0.8, t0 + Duration::from_millis(ms))).collect()
    }

    #[test]
    fn a_move_plays_once_a_visit() {
        let (t0, mut anim) = (Instant::now(), Anim::default());
        assert_eq!(anim.play("icon", false, 0.8, t0), None);
        assert!(anim.plays.is_empty(), "nothing is kept for what was never pointed at");
        // Nothing for the first 40 ms, then straight through, then still for as long as it's pointed at.
        let visit = played(&mut anim, t0, 0, 3000, true);
        let moving: Vec<f32> = visit.iter().flatten().copied().collect();
        assert_eq!(visit.iter().position(|t| t.is_some()), Some(6));
        assert!(moving.is_sorted() && moving.last().is_some_and(|t| *t > 0.78));
        assert!(visit[6 + moving.len()..].iter().all(|t| t.is_none()));
        // It asks for no more frames then, however long it's pointed at.
        let later = t0 + Duration::from_millis(3000);
        anim.paced = None;
        anim.play("icon", true, 0.8, later);
        assert_eq!(anim.redraw(later), None);
        // Gone and come back: once more.
        assert!(played(&mut anim, t0, 3000, 3100, false).iter().all(|t| t.is_none()));
        assert!(anim.plays.is_empty());
        assert!(played(&mut anim, t0, 3100, 4000, true).iter().any(|t| t.is_some()));
    }

    #[test]
    fn a_move_left_early_takes_the_shorter_way_home() {
        let t0 = Instant::now();
        for (left, back) in [(200, true), (600, false)] {
            let mut anim = Anim::default();
            let there = played(&mut anim, t0, 0, left, true).last().copied().flatten().unwrap();
            let home: Vec<f32> = played(&mut anim, t0, left, left + 400, false).into_iter().flatten().collect();
            assert_eq!(home.last().unwrap() < &there, back, "left {left} ms in");
            assert!(if back { home.is_sorted_by(|a, b| a > b) } else { home.is_sorted() });
            // Within a tenth of a second or so.
            assert!(home.len() < 15 && anim.plays.is_empty(), "still going {} frames later", home.len());
        }
    }

    #[test]
    fn a_move_come_back_to_carries_on_from_where_it_is() {
        let (t0, mut anim) = (Instant::now(), Anim::default());
        played(&mut anim, t0, 0, 200, true);
        let going = played(&mut anim, t0, 200, 240, false).last().copied().flatten().unwrap();
        let back = anim.play("icon", true, 0.8, t0 + Duration::from_millis(240)).unwrap();
        assert!((back - going).abs() < 0.02, "{going} then {back}");
        assert!(anim.play("icon", true, 0.8, t0 + Duration::from_millis(248)).unwrap() > back);
    }

    /// The pointer drawn down a list of ten: nothing it only brushes past sets off, and at a hand's
    /// speed no more than two move at once.
    #[test]
    fn a_pointer_passing_by_leaves_little_moving() {
        let most = |row: u64| {
            let (t0, mut anim) = (Instant::now(), Anim::default());
            (0..row * 12)
                .step_by(8)
                .map(|ms| {
                    let now = t0 + Duration::from_millis(ms);
                    (0..10).filter(|i| anim.play(&i.to_string(), ms / row == *i, 0.8, now).is_some()).count()
                })
                .max()
        };
        assert_eq!(most(32), Some(0));
        assert_eq!(most(90), Some(1));
        assert_eq!(most(250), Some(2));
    }

    #[test]
    fn a_marker_leaves_home_and_comes_back() {
        let (t0, mut anim) = (Instant::now(), Anim::default());
        let mut at = |home, away, ms| anim.roam("wash", home, away, 0.42, 0.24, t0 + Duration::from_millis(ms));
        assert_eq!(at(0.0, None, 0), None);
        // Out to what's pointed at, from home.
        assert_eq!(at(0.0, Some(99.0), 10), Some(0.0));
        assert!(at(0.0, Some(99.0), 100).is_some_and(|y| y > 0.0 && y < 99.0));
        assert_eq!(at(0.0, Some(99.0), 2000), Some(99.0));
        // The thing pointed at is clicked, and is home now: it's in, and hasn't stirred.
        assert_eq!(at(99.0, Some(99.0), 2010), None);
        assert_eq!(at(99.0, None, 2020), None);
        // Home changes with nothing pointed at: it's there, not on its way.
        assert_eq!(at(231.0, None, 2030), None);
        assert_eq!(at(231.0, Some(198.0), 2040), Some(231.0));
        // On its way home, which is drawn a pixel off (the rail scrolled): it goes on.
        at(231.0, None, 2100);
        assert!(at(231.5, None, 2110).is_some());
    }

    /// Clicked before the marker has got there: it carries on to its new home, and is in when it lands.
    #[test]
    fn a_marker_on_its_way_isnt_stopped_by_home_moving() {
        let (t0, mut anim) = (Instant::now(), Anim::default());
        let mut at = |home, away, ms| anim.roam("wash", home, away, 0.42, 0.24, t0 + Duration::from_millis(ms));
        at(0.0, None, 0);
        at(0.0, Some(99.0), 0);
        let before = at(0.0, Some(99.0), 100).unwrap();
        let after = at(99.0, Some(99.0), 104).unwrap();
        assert!(after > before && after - before < 6.0, "{before} then {after}");
        assert_eq!(at(99.0, Some(99.0), 2000), None);
    }

    #[test]
    fn a_page_turned_leaves_what_stays_as_it_was() {
        let (t0, mut anim) = (Instant::now(), Anim::default());
        for id in ["rail-tones", "switch"] {
            anim.hovered.insert(id.into());
            anim.track(&format!("hover:{id}"), 0.0, super::Curve::FAST, t0);
            anim.play(id, true, 0.8, t0);
        }
        anim.turn_page(|id| id.starts_with("rail-"));
        assert_eq!(anim.hovered.iter().collect::<Vec<_>>(), ["rail-tones"]);
        assert_eq!(anim.tracks.keys().collect::<Vec<_>>(), ["hover:rail-tones"]);
        assert_eq!(anim.plays.keys().collect::<Vec<_>>(), ["rail-tones"]);
        anim.reset();
        assert!(anim.hovered.is_empty() && anim.tracks.is_empty() && anim.plays.is_empty());
    }

    #[test]
    fn the_next_frame_comes_as_soon_as_whats_moving_wants_it() {
        let (t0, ms) = (Instant::now(), Duration::from_millis);
        let mut anim = Anim::default();
        assert_eq!(anim.redraw(t0), None);
        anim.pace(ms(125));
        anim.pace(ms(33));
        assert_eq!(anim.redraw(t0), Some(Redraw::At(t0 + ms(33))));
        // A timer already on its way will do if it comes in time, and won't if it doesn't.
        anim.timer = Some(t0 + ms(20));
        assert_eq!(anim.redraw(t0), None);
        anim.timer = Some(t0 + ms(100));
        assert_eq!(anim.redraw(t0), Some(Redraw::At(t0 + ms(33))));
        anim.moving = true;
        assert_eq!(anim.redraw(t0), Some(Redraw::NextFrame));
    }

    #[test]
    fn flight_elapsed_and_body_swap_track_changes_cleanly() {
        use std::cell::RefCell;
        use std::rc::Rc;
        let t0 = Instant::now();
        let anim = Rc::new(RefCell::new(Anim::default()));
        let make = |now| super::Live { anim: anim.clone(), view: None, now, reduce_motion: false, mouse: None, scale: 2.0 };

        // First sight starts at rest.
        assert_eq!(make(t0).flight_elapsed("tabs", 1, 0.21), (1, 1, 0.21));
        // Switching 1 → 3 reports direction and elapsed time, marking moving = true.
        assert_eq!(make(t0).flight_elapsed("tabs", 3, 0.21), (1, 3, 0.0));
        assert!(anim.borrow().moving);
        let (f, to, el) = make(t0 + Duration::from_millis(100)).flight_elapsed("tabs", 3, 0.21);
        assert_eq!((f, to), (1, 3));
        assert!((el - 0.1).abs() < 1e-3);
        assert_eq!(make(t0 + Duration::from_millis(250)).flight_elapsed("tabs", 3, 0.21), (3, 3, 0.21));

        // BodySwap: first sight is at rest; same key (e.g. streamed tokens) never restarts swap;
        // new key exposes previous panel for duration, then clears it.
        let p0 = crate::opening::panel_state();
        let mut p1 = p0.clone();
        p1.selected = 1;
        assert!(make(t0).body_swap(&p0, "0:done:a".into(), 0.16).is_none());
        assert!(make(t0 + Duration::from_millis(20)).body_swap(&p0, "0:done:a".into(), 0.16).is_none());
        let (out, el0) = make(t0 + Duration::from_millis(40)).body_swap(&p1, "1:gen".into(), 0.16).expect("swap starts");
        assert_eq!(out.selected, 0);
        assert!(el0 < 1e-4);
        // Updating partial text under the same key continues the swap without resetting elapsed time.
        let mut p1_stream = p1.clone();
        p1_stream.phase = crate::model::Phase::Generating("Hi".into());
        let (_, el1) = make(t0 + Duration::from_millis(100)).body_swap(&p1_stream, "1:gen".into(), 0.16).expect("still swapping");
        assert!((el1 - 0.06).abs() < 1e-3);
        // Settles after 160 ms.
        assert!(make(t0 + Duration::from_millis(220)).body_swap(&p1_stream, "1:gen".into(), 0.16).is_none());
    }
}

thread_local! {
    /// Every live window's moving parts, so a test can point at a control (`poke`).
    static WINDOWS: RefCell<Vec<(std::rc::Weak<RefCell<Anim>>, AnyWeakEntity)>> = const { RefCell::new(Vec::new()) };
}

/// Builds a live window's content with its dispatcher set, and asks for the next frame while
/// anything on it still moves. Any window with controls builds through this.
pub fn build<V: 'static, R>(anim: &Rc<RefCell<Anim>>, reduce_motion: bool, window: &mut Window, cx: &mut Context<V>, f: impl FnOnce() -> R) -> R {
    let view: AnyWeakEntity = cx.entity().downgrade().into();
    WINDOWS.with(|w| {
        let mut w = w.borrow_mut();
        w.retain(|(a, _)| a.strong_count() > 0);
        if !w.iter().any(|(a, _)| a.upgrade().is_some_and(|a| Rc::ptr_eq(&a, anim))) {
            w.push((Rc::downgrade(anim), view.clone()));
        }
    });
    anim.borrow_mut().begin_frame(window, cx);
    let live = Live { anim: anim.clone(), view: Some(view), now: Instant::now(), reduce_motion, mouse: Some(window.mouse_position()), scale: window.scale_factor() };
    let out = with(live, f);
    let next = anim.borrow().redraw(Instant::now());
    match next {
        Some(Redraw::NextFrame) => window.request_animation_frame(),
        Some(Redraw::At(due)) => {
            anim.borrow_mut().timer = Some(due);
            let anim = Rc::downgrade(anim);
            cx.spawn(async move |this: WeakEntity<V>, cx| {
                cx.background_executor().timer(due.saturating_duration_since(Instant::now())).await;
                if let Some(a) = anim.upgrade() {
                    // Unless a sooner one was set meanwhile, which is still to come.
                    a.borrow_mut().timer.take_if(|t| *t == due);
                }
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
        None => {}
    }
    out
}

/// Builds part of a live page once it's laid out: the rows of `list` that turned out to be in the
/// window. What moves in them asks for the next frame, as `build` does for the page. A row that's no
/// longer drawn is forgotten: GPUI doesn't say the pointer left something that's gone, so it would
/// come back still lit.
pub fn build_later<R>(live: &Live, list: &'static str, window: &Window, f: impl FnOnce() -> R) -> R {
    let moving = {
        let mut a = live.anim.borrow_mut();
        a.drawing = Some(HashSet::new());
        std::mem::take(&mut a.moving)
    };
    let out = with(live.clone(), f);
    let mut a = live.anim.borrow_mut();
    if a.moving && !moving {
        window.request_animation_frame();
    }
    a.moving |= moving;
    let now = a.drawing.take().unwrap_or_default();
    let before = a.lists.remove(list).unwrap_or_default();
    for gone in before.difference(&now) {
        a.forget(gone);
    }
    a.lists.insert(list, now);
    out
}

/// For a test, which can't move the pointer: as if the pointer came onto (or left) the control
/// `id`, or pressed (or let go of) it, in every live window. True if a window has a control
/// by that name.
pub fn poke(what: &str, id: &str, on: bool, cx: &mut App) -> bool {
    let windows: Vec<_> = WINDOWS.with(|w| w.borrow().iter().filter_map(|(a, v)| Some((a.upgrade()?, v.clone()))).collect());
    let mut found = false;
    for (anim, view) in windows {
        {
            let mut a = anim.borrow_mut();
            found |= a.tracks.keys().any(|k| k.ends_with(&format!(":{id}")) || k == id);
            let set = if what == "press" { &mut a.pressed } else { &mut a.poked };
            if on { set.insert(id.to_string()); } else { set.remove(id); }
        }
        if let Some(e) = view.upgrade() {
            cx.notify(e.entity_id());
        }
    }
    found
}

/// The controls drawn in live windows, by the names `poke` takes.
pub fn names() -> Vec<String> {
    let windows: Vec<_> = WINDOWS.with(|w| w.borrow().iter().filter_map(|(a, _)| a.upgrade()).collect());
    let mut out: Vec<String> = windows.iter().flat_map(|a| a.borrow().tracks.keys().filter_map(|k| k.strip_prefix("hover:").map(String::from)).collect::<Vec<_>>()).collect();
    out.sort();
    out.dedup();
    out
}

#[cfg(all(test, feature = "tooling"))]
mod window_tests {
    use super::{Anim, build, get};
    use gpui::{Context, IntoElement, Render, TestAppContext, Window, div};
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::time::Duration;

    /// A window with nothing on it but a move that plays.
    struct Playing {
        anim: Rc<RefCell<Anim>>,
        frames: Rc<Cell<usize>>,
    }

    impl Render for Playing {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            self.frames.set(self.frames.get() + 1);
            build(&self.anim.clone(), false, window, cx, || get().unwrap().play("icon", true, 0.8));
            div()
        }
    }

    /// The timer a move is drawn by has the window drawn again.
    #[gpui::test]
    fn a_move_draws_its_next_frame(cx: &mut TestAppContext) {
        let frames = Rc::new(Cell::new(0));
        let (_, cx) = cx.add_window_view(|_, _| Playing { anim: Rc::default(), frames: frames.clone() });
        let first = frames.get();
        cx.executor().advance_clock(Duration::from_millis(30));
        cx.run_until_parked();
        assert_eq!(frames.get(), first + 1);
    }
}
