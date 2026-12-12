//! The ⌃G moment, live: a see-through window the size of the scene in which the flower grows,
//! opens and the panel unrolls; click a tone (or Tab, 1–5 with `IRIS_TAKE_KEYS`), Replace or
//! Return puts the answer in, Escape puts it away; then the window goes.
//!
//! The flower is a CPU drawing (`rig.rs`, about 11 ms a frame in a release build). Drawn on the
//! main thread, as the Rune copy does, it would take most of each frame. Here two background
//! threads draw it a frame ahead (`RigFeed`), the main thread only shows the newest picture,
//! and once the flower has settled it's drawn once and kept.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use gpui::*;

use crate::model::{self, Phase};
use crate::opening::{self, Script};
use crate::riso::Img;
use crate::store::AnswerCache;

/// A picture of the flower drawn for a moment of the script.
struct Drawn {
    seq: u64,
    t: f64,
    img: Img,
    /// Actual CPU raster duration on the worker thread (never polluted by wait-timer pickup delay).
    draw_secs: f64,
}

struct PoolJob {
    seq: u64,
    t: f64,
    script: Script,
    scale: f32,
    done: Arc<Mutex<Option<Drawn>>>,
    in_flight: Arc<AtomicUsize>,
    wake: Arc<crate::brain::WakeSignal>,
}

/// One persistent background worker shared by every `OpeningView` open, keeping `rig.rs`'s
/// reusable `Canvas` and dot-screen tiles warm with zero OS thread spawns per `⌃G`.
fn rig_pool() -> &'static Sender<PoolJob> {
    static POOL: OnceLock<Sender<PoolJob>> = OnceLock::new();
    POOL.get_or_init(|| {
        let (tx, rx) = channel::<PoolJob>();
        let trace = crate::trace_enabled();
        std::thread::Builder::new()
            .name("iris-rig".into())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    let began = Instant::now();
                    let (w, h, bgra) = opening::rig_bgra(job.t, &job.script, job.scale);
                    let img = crate::riso::image_bgra(w, h, bgra);
                    let draw_secs = began.elapsed().as_secs_f64();
                    if trace {
                        eprintln!("rig draw_ms={:.2}", draw_secs * 1000.0);
                    }
                    let mut d = job.done.lock().unwrap();
                    if d.as_ref().is_none_or(|old| old.seq < job.seq) {
                        *d = Some(Drawn { seq: job.seq, t: job.t, img, draw_secs });
                    }
                    drop(d);
                    job.in_flight.fetch_sub(1, Ordering::SeqCst);
                    job.wake.notify();
                }
            })
            .expect("spawn iris-rig worker");
        tx
    })
}

/// Cached `t = 0.0` initial BGRA frames keyed by `(full, bloomed_at_zero, scale_bits)` so warm
/// panel opens never block the main thread rasterizing Frame 0 synchronously.
fn initial_rig_bgra(script: &Script, scale: f32) -> (u32, u32, Vec<u8>) {
    static CACHE: OnceLock<Mutex<HashMap<(bool, bool, u32), (u32, u32, Vec<u8>)>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = (script.full, script.bloom <= 0.0, scale.to_bits());
    if let Ok(guard) = cache.lock()
        && let Some((w, h, bytes)) = guard.get(&key)
    {
        return (*w, *h, bytes.clone());
    }
    let zero_script = Script {
        full: script.full,
        bloom: if script.bloom <= 0.0 { 0.0 } else { f64::INFINITY },
        readable: f64::INFINITY,
        replace: f64::INFINITY,
        replaced: false,
        backdrop: false,
    };
    let (w, h, bytes) = opening::rig_bgra(0.0, &zero_script, scale);
    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= 8 {
            guard.clear();
        }
        guard.insert(key, (w, h, bytes.clone()));
    }
    (w, h, bytes)
}

/// Draws the flower on a persistent background worker thread, a single frame ahead of the screen,
/// and wakes the view the moment a picture lands so waiting and bloom frames never sit in the buffer.
pub struct RigFeed {
    done: Arc<Mutex<Option<Drawn>>>,
    in_flight: Arc<AtomicUsize>,
    wake: Arc<crate::brain::WakeSignal>,
    seq: u64,
    shown: Option<Drawn>,
    /// Smoothed CPU draw duration (clamped to 4..=50 ms), so each active frame is asked for the
    /// moment it will land without wait-cadence inflation.
    lead: f64,
    /// Whether the last render was in a display-rate active transition (arrival, bloom, leaving).
    was_active: bool,
}

impl Drop for RigFeed {
    fn drop(&mut self) {
        // Wake the view's listener task so it sees the dropped entity and exits cleanly.
        self.wake.notify();
    }
}

impl RigFeed {
    pub fn new() -> RigFeed {
        let _ = rig_pool();
        RigFeed {
            done: Arc::new(Mutex::new(None)),
            in_flight: Arc::new(AtomicUsize::new(0)),
            wake: Arc::new(crate::brain::WakeSignal::new()),
            seq: 0,
            shown: None,
            lead: 0.015,
            was_active: true,
        }
    }

    fn wake_signal(&self) -> Arc<crate::brain::WakeSignal> {
        self.wake.clone()
    }

    fn ask(&mut self, t: f64, script: &Script, scale: f32) {
        self.seq += 1;
        self.in_flight.fetch_add(1, Ordering::SeqCst);
        let _ = rig_pool().send(PoolJob {
            seq: self.seq,
            t,
            script: *script,
            scale,
            done: self.done.clone(),
            in_flight: self.in_flight.clone(),
            wake: self.wake.clone(),
        });
    }

    /// The picture to show at `t`. Fast transitions (arriving, blooming, leaving) dispatch one
    /// worker frame at a time; while waiting/streaming after arrival, paces to ~30 fps on fast
    /// machines (keeping the continuous pose smooth while the rig's pen boil stays 8 Hz) or 8 Hz
    /// on Windows / <=8-core machines, and holds the settled bud still when `quiet` or `!waiting_active`.
    fn at(&mut self, t: f64, script: &Script, scale: f32, window: &mut Window, waiting_active: bool, quiet: bool) -> Option<Img> {
        if let Some(d) = self.done.lock().unwrap().take()
            && self.shown.as_ref().is_none_or(|s| s.seq < d.seq)
        {
            if d.draw_secs < 0.1 {
                self.lead = (self.lead * 0.8 + d.draw_secs * 0.2).clamp(0.004, 0.050);
            }
            // The old picture leaves GPUI's texture atlas, or every frame would stay in memory.
            if let Some(old) = self.shown.replace(d) {
                let _ = window.drop_image(old.img);
            }
        }
        if self.shown.is_none() {
            // The first picture is shown immediately so the window never opens without its flower.
            // On warm opens (`t <= 0.025`, not yet wilting), reuse the cached `t = 0.0` BGRA bytes
            // for a 0 ms main-thread Frame 0 instead of blocking 8–25 ms on synchronous CPU raster.
            let (w, h, bgra, draw_secs) = if t <= 0.025 && !script.replace.is_finite() && (!script.bloom.is_finite() || script.bloom <= 0.0) {
                let (w, h, bgra) = initial_rig_bgra(script, scale);
                (w, h, bgra, self.lead)
            } else {
                let began = Instant::now();
                let (w, h, bgra) = opening::rig_bgra(t, script, scale);
                let draw_secs = began.elapsed().as_secs_f64();
                if draw_secs < 0.1 {
                    self.lead = draw_secs.clamp(0.004, 0.050);
                }
                (w, h, bgra, draw_secs)
            };
            self.seq += 1;
            self.shown = Some(Drawn { seq: self.seq, t, img: crate::riso::image_bgra(w, h, bgra), draw_secs });
        }
        let active = opening::rig_active(t, script);
        if active {
            if !self.was_active {
                // Re-entering an active transition (e.g. bloom after a long cold wait): keep
                // lookahead tightly bounded so the bloom never skips its gather or steps backward.
                self.lead = self.lead.clamp(0.004, 0.025);
            }
            if self.in_flight.load(Ordering::SeqCst) == 0 {
                self.ask(t + self.lead, script, scale);
            }
        } else if script.bloom.is_finite() {
            // Bloom settled: draw the still open flower once.
            let still = script.bloom + 2.15;
            let have = self.shown.as_ref().is_some_and(|s| s.t >= still);
            if !have && self.in_flight.load(Ordering::SeqCst) == 0 {
                self.ask(still, script, scale);
            }
        } else if waiting_active && !quiet {
            // Waiting / streaming: ~30 fps on normal machines so the continuous stem/bud pose
            // curves never alias (the rig's pen boil remains 8 Hz), 8 Hz on <=4-core CPUs.
            let cadence = waiting_cadence_secs();
            let stale = self.shown.as_ref().is_none_or(|s| (t - s.t) >= cadence);
            if stale && self.in_flight.load(Ordering::SeqCst) == 0 {
                self.ask(t, script, scale);
            }
        } else {
            // Quiet waiting (Reduce Motion / light mode) or failed check: draw the settled bud once.
            let still_bud = opening::arrival_done(script.full);
            let have = self.shown.as_ref().is_some_and(|s| s.t >= still_bud);
            if !have && self.in_flight.load(Ordering::SeqCst) == 0 {
                self.ask(still_bud, script, scale);
            }
        }
        self.was_active = active;
        self.shown.as_ref().map(|s| s.img.clone())
    }
}

/// On Windows (and <=8-thread machines everywhere), pace the waiting flower bud to 8 Hz so
/// tiny-skia CPU rasterization never steals CPU cores or L3 cache from local inference.
/// Fast transitions (arrival, bloom, leave) still run at full display frame rate.
fn use_light_waiting_cadence() -> bool {
    if cfg!(windows) {
        return true;
    }
    static LOW: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *LOW.get_or_init(|| std::thread::available_parallelism().is_ok_and(|n| n.get() <= 8))
}

fn waiting_cadence_secs() -> f64 {
    // Slightly below `waiting_tick_duration` / `interact::pulse_tick_duration` (33 ms / 125 ms)
    // so sub-millisecond timer jitter never skips a beat and halves the waiting flower FPS.
    if use_light_waiting_cadence() { 0.115 } else { 0.028 }
}

fn waiting_tick_duration() -> Duration {
    Duration::from_millis(if use_light_waiting_cadence() { 125 } else { 33 })
}

/// Bloom-first hold window on initial panel opening (seconds): fast checks finish behind the
/// breathing bud and bloom straight into the completed inline diff like Mac, never flashing a
/// 1-token typewriter. Still well under `opening::UNFOLD_ANYWAY` (1.1 s).
const INITIAL_BLOOM_HOLD_SECS: f64 = 0.80;
/// Hold window on Tab tone switch when the panel is already open: keeps the calm breathing draft
/// for short waits so fast tone switches cross-fade straight into the finished answer.
const TAB_SWITCH_HOLD_SECS: f64 = 0.45;
const CLAUSE_MIN_DELTA_BYTES: usize = 16;
const PHRASE_MIN_DELTA_BYTES: usize = 36;
const PHRASE_MIN_INTERVAL_SECS: f64 = 0.16;
const SLOW_WORD_FALLBACK_SECS: f64 = 0.35;
/// Debounce window (ms) on keyboard `Tab`/`Shift-Tab`/`Left`/`Right` before cancelling prior
/// in-flight work and dispatching an uncached check. Visual tab selection, cached results, and
/// promoting an already-running check remain 0 ms.
const TAB_DEBOUNCE_MS: u64 = 150;
/// Quiet settle window (ms) after the active tone finishes before starting a low-priority
/// speculative prefetch for the next uncached tone on fast backends.
const PREFETCH_DELAY_MS: u64 = 250;
/// Maximum number of tones ahead of `selected` (in Tab order) to speculatively prefetch while
/// the panel stays open and idle on fast backends.
const PREFETCH_LOOKAHEAD: usize = 2;

/// Picks the next uncached tone within `1..=PREFETCH_LOOKAHEAD` steps ahead of `selected`
/// (wrapping in Tab order, never selecting `selected` itself). Returns `None` once up to
/// `min(PREFETCH_LOOKAHEAD, mode_count - 1)` tones ahead are already cached.
pub(crate) fn next_prefetch_target<F>(
    selected: usize,
    mode_count: usize,
    mut is_cached: F,
) -> Option<usize>
where
    F: FnMut(usize) -> bool,
{
    if mode_count <= 1 {
        return None;
    }
    let horizon = PREFETCH_LOOKAHEAD.min(mode_count - 1);
    for offset in 1..=horizon {
        let idx = (selected + offset) % mode_count;
        if !is_cached(idx) {
            return Some(idx);
        }
    }
    None
}

#[derive(Debug, PartialEq)]
enum RevealAction {
    HoldUntil(f64),
    Update(String),
    NoChange,
}

/// Gates streamed partials on Windows so fast checks bloom straight into the finished diff, and
/// long slow-CPU generations reveal in calm clause/phrase bursts instead of subword trickling.
pub(crate) struct RevealGate {
    enabled: bool,
    epoch: u64,
    ask_started_t: f64,
    latest_raw: String,
    shown: String,
    last_commit_t: f64,
    timer_scheduled: bool,
}

impl RevealGate {
    fn new(enabled: bool) -> Self {
        Self {
            enabled,
            epoch: 0,
            ask_started_t: 0.0,
            latest_raw: String::new(),
            shown: String::new(),
            last_commit_t: 0.0,
            timer_scheduled: false,
        }
    }

    fn reset(&mut self, t: f64) {
        self.epoch = self.epoch.wrapping_add(1);
        self.ask_started_t = t;
        self.latest_raw.clear();
        self.shown.clear();
        self.last_commit_t = t;
        self.timer_scheduled = false;
    }

    /// Attaches to an already-accumulated partial (e.g. when promoting a parked or prefetched
    /// in-flight check) so existing progress renders immediately without re-holding.
    fn attach_existing(&mut self, text: String, t: f64) {
        self.epoch = self.epoch.wrapping_add(1);
        self.ask_started_t = t;
        self.last_commit_t = t;
        self.timer_scheduled = false;
        if self.enabled {
            self.shown = text.clone();
            self.latest_raw = text;
        } else {
            self.shown.clear();
            self.latest_raw.clear();
        }
    }

    fn clear_pending(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.latest_raw.clear();
        self.shown.clear();
        self.timer_scheduled = false;
    }

    fn on_partial(&mut self, raw: String, t: f64, already_bloomed: bool, is_patch: bool) -> RevealAction {
        if raw.is_empty() {
            return RevealAction::NoChange;
        }
        if !self.enabled {
            // Zero-copy pass-through on macOS / mock: never hold or clone `raw` twice.
            self.last_commit_t = t;
            return RevealAction::Update(raw);
        }
        // Full-document EditFix patch (`kind == "patch"`): commit immediately without holding or
        // scanning 5,000+ chars from byte 0 for clause boundaries.
        if is_patch {
            if raw == self.shown {
                self.latest_raw = raw;
                return RevealAction::NoChange;
            }
            self.shown = raw.clone();
            self.latest_raw = raw;
            self.last_commit_t = t;
            self.timer_scheduled = false;
            return RevealAction::Update(self.shown.clone());
        }
        self.latest_raw = raw;
        let hold = if already_bloomed { TAB_SWITCH_HOLD_SECS } else { INITIAL_BLOOM_HOLD_SECS };
        let hold_until = self.ask_started_t + hold;
        if self.shown.is_empty() && t < hold_until {
            return RevealAction::HoldUntil(hold_until);
        }
        match self.commit_ready(t, false) {
            Some(text) => RevealAction::Update(text),
            None => RevealAction::NoChange,
        }
    }

    fn flush_hold(&mut self, t: f64, already_bloomed: bool) -> Option<String> {
        self.timer_scheduled = false;
        if !self.enabled || self.latest_raw.is_empty() || !self.shown.is_empty() {
            return None;
        }
        let hold = if already_bloomed { TAB_SWITCH_HOLD_SECS } else { INITIAL_BLOOM_HOLD_SECS };
        if t + 1e-4 < self.ask_started_t + hold {
            return None;
        }
        self.commit_ready(t, true)
    }

    fn commit_ready(&mut self, t: f64, force_first: bool) -> Option<String> {
        let raw = self.latest_raw.as_str();
        if raw.is_empty() || raw == self.shown {
            return None;
        }
        // Non-prefix update (fallback patch when legacy partial mutates an interior sentence):
        // show the completed sentence edit immediately without re-buffering from byte 0.
        if !self.shown.is_empty() && !raw.starts_with(&self.shown) {
            self.shown = raw.to_string();
            self.last_commit_t = t;
            return Some(self.shown.clone());
        }

        let shown_len = self.shown.len();
        let since = (t - self.last_commit_t).max(0.0);

        // Scan only the newly arrived suffix `&raw[shown_len..]` (`O(delta)` instead of `O(N)`).
        let min_clause = if shown_len == 0 { 12 } else { shown_len + CLAUSE_MIN_DELTA_BYTES };
        if let Some(end) = last_clause_boundary_from(raw, shown_len)
            && end >= min_clause
            && end > shown_len
        {
            let slice = raw[..end].trim_end_matches([' ', '\t']);
            if !slice.is_empty() && slice != self.shown {
                self.shown = slice.to_string();
                self.last_commit_t = t;
                return Some(self.shown.clone());
            }
        }

        if force_first || shown_len == 0 {
            if let Some(end) = last_word_boundary_from(raw, shown_len)
                && end > shown_len
            {
                let slice = raw[..end].trim_end();
                if !slice.is_empty() && slice != self.shown {
                    self.shown = slice.to_string();
                    self.last_commit_t = t;
                    return Some(self.shown.clone());
                }
            }
            if force_first {
                self.shown = raw.to_string();
                self.last_commit_t = t;
                return Some(self.shown.clone());
            }
            return None;
        }

        let want_phrase = since >= PHRASE_MIN_INTERVAL_SECS && raw.len() >= shown_len + PHRASE_MIN_DELTA_BYTES;
        let want_slow_word = since >= SLOW_WORD_FALLBACK_SECS;
        if (want_phrase || want_slow_word)
            && let Some(end) = last_word_boundary_from(raw, shown_len)
            && end > shown_len
        {
            let slice = raw[..end].trim_end();
            if !slice.is_empty() && slice != self.shown {
                self.shown = slice.to_string();
                self.last_commit_t = t;
                return Some(self.shown.clone());
            }
        }
        None
    }
}

fn is_clause_punct(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | ',' | ';' | ':' | '\u{2014}' | '\u{2013}' | '\u{0964}' | '\u{0965}')
}

/// Byte index of the last natural clause/sentence boundary in `s` at or after `from_byte`
/// (`O(delta)` over newly arrived bytes, never splitting UTF-8).
fn last_clause_boundary_from(s: &str, from_byte: usize) -> Option<usize> {
    let mut start = from_byte.min(s.len());
    while start > 0 && !s.is_char_boundary(start) {
        start -= 1;
    }
    // Step back one char if possible so punctuation right at `from_byte` followed by newly arrived
    // whitespace is still recognized as a boundary.
    if start > 0 {
        if let Some((prev_idx, _)) = s[..start].char_indices().next_back() {
            start = prev_idx;
        }
    }
    let tail = &s[start..];
    let mut best = None;
    let mut iter = tail.char_indices().peekable();
    while let Some((rel, ch)) = iter.next() {
        let next_abs = start + rel + ch.len_utf8();
        if ch == '\n' {
            best = Some(next_abs);
        } else if is_clause_punct(ch) {
            if let Some(&(_, next_ch)) = iter.peek() {
                if next_ch.is_whitespace() {
                    best = Some(next_abs);
                }
            } else if matches!(ch, '.' | '!' | '?' | '\u{0964}' | '\u{0965}') {
                best = Some(next_abs);
            }
        }
    }
    best
}

/// Byte index of the last complete word boundary in `s` at or after `from_byte` (`O(delta)`).
fn last_word_boundary_from(s: &str, from_byte: usize) -> Option<usize> {
    let mut start = from_byte.min(s.len());
    while start > 0 && !s.is_char_boundary(start) {
        start -= 1;
    }
    let mut prev_non_ws = start > 0 && s[..start].chars().next_back().is_some_and(|c| !c.is_whitespace());
    let mut best = None;
    for (rel, ch) in s[start..].char_indices() {
        if ch.is_whitespace() {
            if prev_non_ws {
                best = Some(start + rel);
            }
            prev_non_ws = false;
        } else {
            prev_non_ws = true;
        }
    }
    best
}

/// One in-flight check owned by the open panel (foreground, parked in background while viewing a
/// cached tone, or idle-time speculative prefetch for the next tone).
pub(crate) struct InFlightCheck {
    pub(crate) token: u64,
    pub(crate) check_id: i64,
    pub(crate) mode_id: String,
    pub(crate) partial: String,
    pub(crate) is_patch: bool,
    pub(crate) is_prefetch: bool,
    pub(crate) prev_retry_text: Option<String>,
}

/// Decision for a tone switch given cache state and any active `InFlightCheck`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ToneSwitchDecision {
    /// Target tone is already cached: display at 0 ms and keep any in-flight check running.
    UseCached,
    /// Target tone matches the currently running `in_flight` check: promote/attach at 0 ms!
    PromoteInFlight,
    /// Target tone is uncached and differs from `in_flight`: wait `TAB_DEBOUNCE_MS` before
    /// cancelling `in_flight` and dispatching (keyboard Tab/arrow navigation).
    DebounceDispatch,
    /// Target tone is uncached and differs from `in_flight`: cancel & dispatch immediately
    /// (direct click or number key).
    ImmediateDispatch,
}

pub(crate) fn plan_tone_switch(
    has_cached: bool,
    in_flight_mode_id: Option<&str>,
    target_mode_id: &str,
    debounced: bool,
) -> ToneSwitchDecision {
    if has_cached {
        ToneSwitchDecision::UseCached
    } else if in_flight_mode_id == Some(target_mode_id) {
        ToneSwitchDecision::PromoteInFlight
    } else if debounced {
        ToneSwitchDecision::DebounceDispatch
    } else {
        ToneSwitchDecision::ImmediateDispatch
    }
}

/// The live moment.
pub struct OpeningView {
    pub start: Instant,
    pub panel: model::Panel,
    /// When the panel went, in seconds into the moment, and whether by Replace.
    pub went: Option<(f64, bool)>,
    pub due: Option<Instant>,
    /// Answers already computed while this panel stays open, keyed by tone id.
    pub results: HashMap<String, model::Answer>,
    /// The tones this panel shows, in tab order (matches `panel.tones` 1-for-1).
    pub modes: Vec<crate::brain::Mode>,
    /// Generation counter for the 1.2 s "copied" flash so rapid ⌘C presses don't clear early.
    pub copied_gen: u64,
    pub focus: FocusHandle,
    pub paper_h: Rc<Cell<f32>>,
    pub feed: RigFeed,
    /// Active check under way with the brain (foreground, parked in background while viewing a
    /// cached tone, or speculative prefetch for the next tone).
    pub(crate) in_flight: Option<InFlightCheck>,
    /// Monotonic token distinguishing each spawned check callback.
    pub(crate) check_token: u64,
    /// Generation counter for 150 ms keyboard Tab debounce timers.
    pub(crate) tab_debounce_gen: u64,
    /// Generation counter for 250 ms idle-time speculative prefetch timers.
    pub(crate) prefetch_gen: u64,
    /// The text box the panel is for (none: the stand-in draft).
    pub captured: Option<crate::textbridge::Captured>,
    /// Its controls' hover and press, as they move.
    pub anim: Rc<std::cell::RefCell<crate::interact::Anim>>,
    /// Where the drawing sits in its window: moved when the window was kept on the screen.
    pub shift: (f32, f32),
    /// When the shortcut that opened it was pressed, until the panel has started to unroll
    /// (then it's said, for tests and `IRIS_NEWS`: how long a press takes to show something).
    pub pressed: Option<Instant>,
    /// This arrival plays in full (`next_arrival`) or quick.
    pub full: bool,
    /// When the answer came and the flower opened, in seconds into the moment.
    pub bloomed: Option<f64>,
    /// When there was first something else to read with the flower shut: a failure, or the
    /// model waking up.
    pub readable: Option<f64>,
    /// How tall this window has been asked to be (it grows for a long answer, never shrinks).
    pub asked_h: f32,
    /// Whether an 8 Hz waiting tick is already scheduled (prevents 60 FPS spin while streaming).
    pub tick_scheduled: bool,
    /// Target `t` for a one-shot wake timer while the panel is folded waiting for `unfold_at`.
    pub(crate) unfold_timer_target: Option<f64>,
    /// Coalescing timestamp & flag so high-rate macOS streaming partials stay capped at <=60 Hz.
    pub(crate) last_partial_notify: Option<Instant>,
    pub(crate) partial_flush_scheduled: bool,
    /// Bloom-first hold & clause-burst reveal gate for Windows streaming.
    pub(crate) reveal: RevealGate,
    /// Cached `(window.bounds(), origin, visible_frame)` so `room()` avoids 60fps `NSScreen` queries.
    pub cached_screen: Option<(Bounds<Pixels>, (f64, f64), [f64; 4])>,
    pub(crate) _watch_updates: Subscription,
    pub(crate) _watch_install: Subscription,
    /// Watches the brain so `Phase::Preparing` transitions cleanly when the model finishes waking up.
    pub _watch_brain: Option<Subscription>,
}

const MEMO_LIMIT: usize = 64;
const MEMO_LIMIT_LIGHT: usize = 24;

pub(crate) fn memo_limit(light_mode: bool) -> usize {
    if light_mode { MEMO_LIMIT_LIGHT } else { MEMO_LIMIT }
}

/// In-memory true-LRU of recent answers (`PanelModel.memo`), kept only while Iris runs and never
/// written to disk. Keyed by everything an answer depends on (`memo_key`) using a single shared
/// `Rc<str>` allocation across `entries` and `order` (zero duplicate key clones).
#[derive(Default)]
struct AnswerMemo {
    entries: HashMap<Rc<str>, model::Answer>,
    order: VecDeque<Rc<str>>,
}

impl AnswerMemo {
    fn get(&mut self, key: &str) -> Option<model::Answer> {
        let (stored_key, val) = self.entries.get_key_value(key)?;
        let key_rc = Rc::clone(stored_key);
        let val = val.clone();
        // True LRU: bump recency on hit without allocating a new String key.
        if let Some(pos) = self.order.iter().position(|k| k.as_ref() == key) {
            self.order.remove(pos);
        }
        self.order.push_back(key_rc);
        Some(val)
    }

    fn contains(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    #[cfg(test)]
    fn put(&mut self, key: String, answer: model::Answer) {
        self.put_with_limit(key, answer, MEMO_LIMIT);
    }

    fn put_with_limit(&mut self, key: String, answer: model::Answer, limit: usize) {
        let key_rc: Rc<str> = Rc::from(key);
        if let Some(pos) = self.order.iter().position(|k| k.as_ref() == key_rc.as_ref()) {
            self.order.remove(pos);
        }
        self.order.push_back(Rc::clone(&key_rc));
        self.entries.insert(key_rc, answer);
        while self.order.len() > limit {
            if let Some(old) = self.order.pop_front() {
                self.entries.remove(&old);
            }
        }
    }

    fn remove(&mut self, key: &str) {
        self.entries.remove(key);
        if let Some(pos) = self.order.iter().position(|k| k.as_ref() == key) {
            self.order.remove(pos);
        }
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
    }
}

/// Resolves the canonical active model id for `memo_key`: prefers explicit `Settings.model`
/// (never stale right after a Settings switch) and falls back to `Brain.chosen`.
fn resolved_model_id(s_model: Option<String>, brain: Option<&crate::brain::Brain>) -> String {
    s_model
        .filter(|m| !m.is_empty())
        .or_else(|| brain.and_then(|b| b.chosen.clone()))
        .unwrap_or_default()
}

/// Names one answer (`CheckSetup.key`): this draft, in this tone (with its instruction), under
/// this glossary, style rules and model.
fn memo_key(text: &str, mode: &crate::brain::Mode, glossary: &[String], style_rules: &[String], model_id: &str) -> String {
    [
        mode.id.as_str(),
        mode.instruction.as_str(),
        &glossary.join("\x01"),
        &style_rules.join("\x01"),
        model_id,
        text,
    ]
    .join("\x02")
}

/// Drops all remembered cross-panel answers (called when Remember answers leaves Recent).
pub fn clear_memo() {
    MEMO.with(|m| m.borrow_mut().clear());
}

/// Computes the current `MEMO` key for `(text, mode)` under live settings and resolved model.
fn current_memo_key(text: &str, mode: &crate::brain::Mode, cx: &App) -> (AnswerCache, String) {
    let (policy, glossary, style_rules, s_model) = crate::app::with_settings(|s| {
        (s.answer_cache, s.glossary.clone(), s.style_rules.clone(), s.model.clone())
    });
    let brain_ref = crate::brain::get(cx);
    let model_id = resolved_model_id(s_model, brain_ref.as_ref().map(|b| b.read(cx)));
    let key = memo_key(text, mode, &glossary, &style_rules, &model_id);
    (policy, key)
}

/// True when `(text, mode)` is already cached in `MEMO` under current settings and model,
/// letting `flow::show` skip dispatching a speculative `brain::check_early`.
pub fn has_cached_answer(text: &str, mode: &crate::brain::Mode, cx: &App) -> bool {
    let (policy, key) = current_memo_key(text, mode, cx);
    if policy != AnswerCache::Recent {
        return false;
    }
    MEMO.with(|m| m.borrow().contains(&key))
}

/// Looks up `(text, mode)` in `MEMO` (bumping LRU recency on hit) when `AnswerCache::Recent` is active.
/// Shared with Quick Fix (`flow.rs`) so Quick Fix and the panel reuse each other's completed answers.
pub fn get_cached_answer(text: &str, mode: &crate::brain::Mode, cx: &App) -> Option<model::Answer> {
    let (policy, key) = current_memo_key(text, mode, cx);
    if policy != AnswerCache::Recent {
        return None;
    }
    MEMO.with(|m| m.borrow_mut().get(&key))
}

/// Stores `(text, mode) -> answer` in `MEMO` when `AnswerCache::Recent` is active,
/// respecting the light-mode cap (`24`) vs normal cap (`64`).
pub fn put_cached_answer(text: &str, mode: &crate::brain::Mode, answer: model::Answer, cx: &App) {
    let (policy, key) = current_memo_key(text, mode, cx);
    if policy != AnswerCache::Recent {
        return;
    }
    let limit = memo_limit(crate::app::with_settings(|s| s.light_mode_active()));
    MEMO.with(|m| m.borrow_mut().put_with_limit(key, answer, limit));
}

thread_local! {
    /// When the open or Quick Fix shortcut was last pressed (`pressed`).
    static PRESSED: Cell<Option<Instant>> = const { Cell::new(None) };
    /// The panel that's open, for a second press of the shortcut and for tests' keys.
    static OPEN: std::cell::RefCell<Option<WindowHandle<OpeningView>>> = const { std::cell::RefCell::new(None) };
    /// The panel asked for and not there yet (GPUI opens a window a moment after it's asked for).
    pub(crate) static PANEL_OPENING: crate::winopen::Slot = const { crate::winopen::Slot::new() };
    /// Recent answers across panels (up to 32), used when `Settings.answer_cache == Recent`.
    static MEMO: RefCell<AnswerMemo> = RefCell::new(AnswerMemo::default());
}

/// Whether this arrival of the flower plays in full (`BudShow.next`), counted on this Mac: the
/// first five ever, the first each day, and now and then after (`opening::arrival_is_full`).
pub fn next_arrival() -> bool {
    let (light, count, last_day) = crate::app::with_settings(|s| {
        (s.light_mode_active(), s.bud_arrivals.unwrap_or(0), s.bud_last_day)
    });
    if light {
        return false;
    }
    let today = local_midnight();
    let first_today = last_day != Some(today);
    // Avoid writing settings.json synchronously on every ⌃G press once the first-5 full arrivals
    // and today's first-of-day mark are already recorded (only `roll == 0` varies after that).
    if count < opening::ARRIVAL_FIRST_FULL || first_today {
        crate::app::change(|s| {
            s.bud_arrivals = Some(count.saturating_add(1));
            s.bud_last_day = Some(today);
        });
    }
    opening::arrival_is_full(count, first_today, fastrand::u32(0..opening::ARRIVAL_NOW_AND_THEN))
}

/// The start of today here, in seconds since 1970 (`Calendar.current.startOfDay`).
fn local_midnight() -> f64 {
    use chrono::{Local, TimeZone};
    let now = Local::now();
    let midnight = now.date_naive().and_hms_opt(0, 0, 0).expect("midnight");
    // A day that starts in a clock change has no 00:00; its first moment is the next one.
    Local.from_local_datetime(&midnight).earliest().map_or(now.timestamp(), |m| m.timestamp()) as f64
}

/// A shortcut was pressed: the panel it opens says how long it took to unroll.
pub fn pressed() {
    PRESSED.with(|p| p.set(Some(Instant::now())));
}

/// The open panel, if there is one.
pub fn open_panel() -> Option<WindowHandle<OpeningView>> {
    OPEN.with(|o| o.borrow().clone())
}

/// A panel open, or asked for and on its way.
pub fn panel_up() -> bool {
    open_panel().is_some() || panel_on_its_way()
}

/// True while the panel is asked for but not open yet.
pub fn panel_on_its_way() -> bool {
    PANEL_OPENING.with(crate::winopen::Slot::waiting)
}

pub fn set_open_panel(h: Option<WindowHandle<OpeningView>>) {
    OPEN.with(|o| *o.borrow_mut() = h);
}

/// A key pressed in the open panel (tab, shift-tab, 1…5, return, escape, cmd-r), as tests send
/// it. False when there's no panel to take it.
pub fn key(name: &str, cx: &mut App) -> bool {
    let Some(h) = open_panel() else { return false };
    h.update(cx, |v, window, cx| v.key(name, window, cx)).is_ok()
}

/// Tells a test what happened ("iris: panel open", "iris: replaced …"), on stderr.
pub fn news(s: &str) {
    static NEWS_ENV: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    // Under test, or asked for (`IRIS_NEWS=1`, a person's run with the steps written down).
    if crate::textbridge::under_test() || *NEWS_ENV.get_or_init(|| std::env::var("IRIS_NEWS").is_ok()) {
        eprintln!("iris: {s}");
    }
}

impl OpeningView {
    pub fn new(cx: &mut Context<Self>) -> OpeningView {
        let mut v = OpeningView::new_blank(cx);
        let modes = current_modes(cx);
        v.panel.tones = modes.iter().map(|m| m.label.clone()).collect();
        v.modes = modes;
        // With the brain running, the panel opens on the real answer for its draft; without
        // it, on the stand-in's, the flower opening as the design frames have it.
        if crate::brain::get(cx).is_some() {
            v.ask(0, false, cx);
        } else {
            v.bloomed = Some(opening::FULL.bloom);
        }
        v
    }

    fn new_blank(cx: &mut Context<Self>) -> OpeningView {
        let feed = RigFeed::new();
        let wake = feed.wake_signal();
        cx.spawn(async move |this, cx| {
            let mut last = Instant::now() - Duration::from_secs(1);
            loop {
                wake.wait().await;
                // Cap rig-driven wakes to <=60 Hz so tiny early bud frames on fast CPUs never
                // wake at 200+ Hz, while slow frames (>16 ms) wake immediately with zero lag.
                let min_gap = Duration::from_millis(16);
                let elapsed = last.elapsed();
                if elapsed < min_gap {
                    cx.background_executor().timer(min_gap - elapsed).await;
                }
                last = Instant::now();
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
        .detach();
        OpeningView {
            start: Instant::now(),
            panel: opening::panel_state(),
            went: None,
            due: None,
            results: HashMap::new(),
            modes: vec![crate::brain::Mode::fix()],
            copied_gen: 0,
            focus: cx.focus_handle(),
            paper_h: Rc::new(Cell::new(173.0)),
            feed,
            in_flight: None,
            check_token: 0,
            tab_debounce_gen: 0,
            prefetch_gen: 0,
            captured: None,
            anim: Default::default(),
            shift: (0.0, 0.0),
            pressed: PRESSED.with(|p| p.take()),
            full: true,
            bloomed: None,
            readable: None,
            asked_h: 0.0,
            tick_scheduled: false,
            unfold_timer_target: None,
            last_partial_notify: None,
            partial_flush_scheduled: false,
            reveal: RevealGate::new(cfg!(windows) && !crate::mock::on()),
            cached_screen: None,
            _watch_updates: {
                let st = crate::update_watch::state(cx);
                cx.observe(&st, |_, _, cx| cx.notify())
            },
            _watch_install: {
                let st = crate::update_install::state(cx);
                cx.observe(&st, |_, _, cx| cx.notify())
            },
            _watch_brain: crate::brain::get(cx).map(|b| {
                cx.observe(&b, |v, brain, cx| {
                    if matches!(v.panel.phase, Phase::Preparing) {
                        let b = brain.read(cx);
                        let s_model = crate::app::with_settings(|s| s.model.clone());
                        let model_id = b.chosen.as_deref().or(s_model.as_deref()).unwrap_or("");
                        let ready = matches!(&b.engine, crate::brain::Engine::Ready(m) if model_id.is_empty() || m == model_id);
                        if ready {
                            v.panel.phase = Phase::Generating(String::new());
                            cx.notify();
                        }
                    }
                })
            }),
        }
    }

    /// The panel for a text box that was read: its words, its app, the tone it starts on.
    pub fn for_captured(captured: crate::textbridge::Captured, starting: usize, cx: &mut Context<Self>) -> OpeningView {
        Self::for_captured_with_early(captured, starting, None, cx)
    }

    /// Same as `for_captured`, attaching an in-flight `EarlyCheck` dispatched before OS window
    /// creation so LLM prefill overlaps GPUI window/swapchain startup.
    pub fn for_captured_with_early(
        captured: crate::textbridge::Captured,
        starting: usize,
        early: Option<crate::brain::EarlyCheck>,
        cx: &mut Context<Self>,
    ) -> OpeningView {
        let mut v = OpeningView::new_blank(cx);
        let modes = current_modes(cx);
        let starting = starting.min(modes.len().saturating_sub(1));
        v.panel.tones = modes.iter().map(|m| m.label.clone()).collect();
        v.modes = modes;
        v.panel.original = captured.text.clone();
        v.panel.app_name = captured.app_name.clone();
        v.panel.app_bundle = captured.bundle_id.clone();
        v.panel.can_replace = captured.can_replace;
        v.panel.selected = starting;
        v.captured = Some(captured);
        v.full = next_arrival();
        v.ask_with_early(starting, false, early, cx);
        v
    }

    /// The panel for a Quick Fix a person should look at: its answer already in.
    pub fn with_answer(captured: crate::textbridge::Captured, answer: model::Answer, cx: &mut Context<Self>) -> OpeningView {
        let mut v = OpeningView::new_blank(cx);
        let modes = current_modes(cx);
        v.panel.tones = modes.iter().map(|m| m.label.clone()).collect();
        v.modes = modes;
        v.panel.original = captured.text.clone();
        v.panel.app_name = captured.app_name.clone();
        v.panel.app_bundle = captured.bundle_id.clone();
        v.panel.can_replace = captured.can_replace;
        v.panel.selected = 0;
        let (policy, light, s_model, glossary, style_rules) = crate::app::with_settings(|s| {
            (s.answer_cache, s.light_mode_active(), s.model.clone(), s.glossary.clone(), s.style_rules.clone())
        });
        if policy != AnswerCache::Off {
            v.results.insert("fix".into(), answer.clone());
            if policy == AnswerCache::Recent {
                let brain_ref = crate::brain::get(cx);
                let model_id = resolved_model_id(s_model, brain_ref.as_ref().map(|b| b.read(cx)));
                let key = memo_key(&captured.text, &crate::brain::Mode::fix(), &glossary, &style_rules, &model_id);
                MEMO.with(|m| m.borrow_mut().put_with_limit(key, answer.clone(), memo_limit(light)));
            }
        }
        v.panel.streaming_patch = false;
        v.panel.phase = Phase::Done(answer);
        v.captured = Some(captured);
        v.full = next_arrival();
        v.bloomed = Some(0.0);
        v.schedule_prefetch(cx);
        v
    }

    /// The panel for a Quick Fix check that failed in a retryable way: shows the failure note and
    /// `Try again` right away in Fix mode instead of silently starting another check.
    pub fn with_problem(captured: crate::textbridge::Captured, problem: crate::brain::Problem, cx: &mut Context<Self>) -> OpeningView {
        let mut v = OpeningView::new_blank(cx);
        let modes = current_modes(cx);
        v.panel.tones = modes.iter().map(|m| m.label.clone()).collect();
        v.modes = modes;
        v.panel.original = captured.text.clone();
        v.panel.app_name = captured.app_name.clone();
        v.panel.app_bundle = captured.bundle_id.clone();
        v.panel.can_replace = captured.can_replace;
        v.panel.selected = 0;
        v.panel.phase = Phase::Failed(model::Failure { note: problem.note.into(), can_retry: problem.can_retry });
        v.captured = Some(captured);
        v.full = next_arrival();
        v.read_immediately();
        v
    }

    fn selected_mode_id(&self) -> Option<&str> {
        self.modes.get(self.panel.selected).map(|m| m.id.as_str())
    }

    fn is_tone_cached(&self, mode: &crate::brain::Mode, cx: &App) -> bool {
        let (policy, key) = current_memo_key(&self.panel.original, mode, cx);
        match policy {
            AnswerCache::Off => false,
            AnswerCache::WhileOpen => self.results.contains_key(&mode.id),
            AnswerCache::Recent => {
                self.results.contains_key(&mode.id) || MEMO.with(|m| m.borrow().contains(&key))
            }
        }
    }

    fn lookup_cached(&self, mode: &crate::brain::Mode, cx: &App) -> (AnswerCache, String, Option<model::Answer>) {
        let (policy, key) = current_memo_key(&self.panel.original, mode, cx);
        let cached = match policy {
            AnswerCache::Off => None,
            AnswerCache::WhileOpen => self.results.get(&mode.id).cloned(),
            AnswerCache::Recent => self
                .results
                .get(&mode.id)
                .cloned()
                .or_else(|| MEMO.with(|m| m.borrow_mut().get(&key))),
        };
        (policy, key, cached)
    }

    fn engine_ready_for_chosen(&self, brain: &Entity<crate::brain::Brain>, cx: &App) -> bool {
        let s_model = crate::app::with_settings(|s| s.model.clone());
        let b = brain.read(cx);
        let model_id = resolved_model_id(s_model, Some(b));
        matches!(&b.engine, crate::brain::Engine::Ready(m) if model_id.is_empty() || m == &model_id)
    }

    fn cancel_in_flight(&mut self) {
        if let Some(old) = self.in_flight.take() {
            crate::brain::cancel(old.check_id);
        }
    }

    /// Promotes an already-running `in_flight` check whose `mode_id` matches the currently selected
    /// tone, surfacing its accumulated partial immediately at 0 ms with zero cancel or restart.
    fn promote_in_flight(&mut self, ready_for_chosen: bool) {
        let Some(f) = self.in_flight.as_mut() else { return };
        f.is_prefetch = false;
        let partial = f.partial.clone();
        let is_patch = f.is_patch;
        let now = self.t();
        self.last_partial_notify = None;
        self.partial_flush_scheduled = false;
        self.panel.streaming_patch = is_patch;
        if partial.is_empty() {
            self.reveal.reset(now);
            self.panel.phase = if ready_for_chosen { Phase::Generating(String::new()) } else { Phase::Preparing };
            if matches!(self.panel.phase, Phase::Preparing) {
                self.read_immediately();
            }
        } else {
            self.reveal.attach_existing(partial.clone(), now);
            if self.bloomed.is_none() {
                self.read_now();
            }
            self.panel.phase = Phase::Generating(partial);
        }
    }

    /// Builds the unified brain-event callback for `token` + `mode` (foreground, parked in
    /// background, or speculative prefetch). Always keeps `in_flight.partial` up to date and
    /// populates `results`/`MEMO` on completion; only touches `panel.phase` / notifies when this
    /// check matches the currently selected tone.
    fn make_check_handler(
        &mut self,
        token: u64,
        mode: crate::brain::Mode,
        cx: &mut Context<Self>,
    ) -> impl FnMut(crate::brain::Event, &mut App) + 'static {
        let mode_id = mode.id.clone();
        let this = cx.entity().downgrade();
        move |event: crate::brain::Event, cx: &mut App| {
            let _ = this.update(cx, |v, cx| {
                if !v.in_flight.as_ref().is_some_and(|f| f.token == token) {
                    return;
                }
                let is_visible = v.selected_mode_id() == Some(mode_id.as_str());
                let mut notify = false;
                let (p_opt, is_patch_val) = match event {
                    crate::brain::Event::Partial(p) => (Some(p), false),
                    crate::brain::Event::PartialPatch(p) => (Some(p), true),
                    other => {
                        match other {
                            crate::brain::Event::Finished(a, _) => {
                                let finished = v.in_flight.take();
                                let prev_retry_text = finished.as_ref().and_then(|f| f.prev_retry_text.clone());
                                // Recompute `memo_key` at completion using the resolved active model id so
                                // pre-`hello` checks never store under an empty `model_id` and miss later.
                                let (policy, fresh_key) = current_memo_key(&v.panel.original, &mode, cx);
                                if policy != AnswerCache::Off {
                                    v.results.insert(mode_id.clone(), a.clone());
                                }
                                if policy == AnswerCache::Recent {
                                    let limit = memo_limit(crate::app::with_settings(|s| s.light_mode_active()));
                                    MEMO.with(|m| m.borrow_mut().put_with_limit(fresh_key, a.clone(), limit));
                                }
                                if is_visible {
                                    v.reveal.clear_pending();
                                    v.panel.streaming_patch = false;
                                    v.panel.retry_note = prev_retry_text
                                        .as_deref()
                                        .filter(|prev| *prev == a.text.as_str())
                                        .map(|_| "Came out the same".into());
                                    v.panel.phase = Phase::Done(a);
                                    // The answer is in: the flower opens (once: a later tone doesn't open
                                    // it again), and the panel follows.
                                    if v.bloomed.is_none() {
                                        v.bloomed = Some(v.t());
                                    }
                                    v.schedule_prefetch(cx);
                                    cx.notify();
                                } else if v.went.is_none() && matches!(v.panel.phase, Phase::Done(_)) {
                                    // Chain idle speculative prefetch up to `PREFETCH_LOOKAHEAD` (2) uncached
                                    // tones ahead while the panel remains open and quiet.
                                    v.schedule_prefetch(cx);
                                }
                            }
                            crate::brain::Event::Failed(p) => {
                                let _ = v.in_flight.take();
                                if is_visible {
                                    v.reveal.clear_pending();
                                    v.panel.streaming_patch = false;
                                    v.panel.phase = Phase::Failed(model::Failure { note: p.note.into(), can_retry: p.can_retry });
                                    // A failed check leaves the flower shut; the panel says what's wrong.
                                    v.read_now();
                                    cx.notify();
                                }
                            }
                            crate::brain::Event::Partial(_) | crate::brain::Event::PartialPatch(_) => {}
                        }
                        return;
                    }
                };
                if let Some(p) = p_opt {
                    let is_patch = is_patch_val;
                    if let Some(f) = v.in_flight.as_mut() {
                        f.partial = p.clone();
                        f.is_patch = is_patch;
                    }
                    if !is_visible {
                        return;
                    }
                    notify = true;
                    let now = v.t();
                    let already_bloomed = v.bloomed.is_some();
                    match v.reveal.on_partial(p, now, already_bloomed, is_patch) {
                        RevealAction::HoldUntil(until) => {
                            notify = false;
                            if !v.reveal.timer_scheduled {
                                v.reveal.timer_scheduled = true;
                                let expected_epoch = v.reveal.epoch;
                                let wait = Duration::from_secs_f64((until - now).max(0.01));
                                cx.spawn(async move |this, cx| {
                                    cx.background_executor().timer(wait).await;
                                    let _ = this.update(cx, |v, cx| {
                                        if v.reveal.epoch != expected_epoch
                                            || !matches!(v.panel.phase, Phase::Generating(_) | Phase::Preparing)
                                        {
                                            return;
                                        }
                                        let t_now = v.t();
                                        let bloomed = v.bloomed.is_some();
                                        if let Some(text) = v.reveal.flush_hold(t_now, bloomed) {
                                            if v.bloomed.is_none() {
                                                v.read_now();
                                            }
                                            v.panel.streaming_patch = false;
                                            v.panel.phase = Phase::Generating(text);
                                            cx.notify();
                                        }
                                    });
                                })
                                .detach();
                            }
                        }
                        RevealAction::Update(text) => {
                            let was_readable = v.readable.is_some();
                            if !text.is_empty() && v.bloomed.is_none() {
                                // First revealed clause (or immediate on macOS/mock): open the
                                // panel after `bud_moment` instead of waiting to UNFOLD_ANYWAY.
                                v.read_now();
                            }
                            v.panel.streaming_patch = is_patch;
                            v.panel.phase = Phase::Generating(text);
                            let folded = v.went.is_none() && opening::unroll(now, &v.script()).0 <= 0.0;
                            if folded {
                                // Panel is still folded: only notify once when `readable` first
                                // flips so `render` arms the earlier unfold timer; subsequent
                                // tokens accumulate silently until the paper unrolls.
                                notify = !was_readable && v.readable.is_some();
                            } else if !v.reveal.enabled {
                                // Coalesce high-rate macOS streaming tokens to <=60 Hz (16 ms).
                                let gap = Duration::from_millis(16);
                                if let Some(last) = v.last_partial_notify
                                    && last.elapsed() < gap
                                {
                                    notify = false;
                                    if !v.partial_flush_scheduled {
                                        v.partial_flush_scheduled = true;
                                        let wait = gap - last.elapsed();
                                        cx.spawn(async move |this, cx| {
                                            cx.background_executor().timer(wait).await;
                                            let _ = this.update(cx, |v, cx| {
                                                v.partial_flush_scheduled = false;
                                                v.last_partial_notify = Some(Instant::now());
                                                if matches!(v.panel.phase, Phase::Generating(_)) && v.went.is_none() {
                                                    cx.notify();
                                                }
                                            });
                                        })
                                        .detach();
                                    }
                                } else {
                                    v.last_partial_notify = Some(Instant::now());
                                }
                            }
                        }
                        RevealAction::NoChange => {
                            notify = false;
                        }
                    }
                }
                if notify {
                    cx.notify();
                }
            });
        }
    }

    /// 250 ms after the active (or prefetched) tone finishes, speculatively prefetches the next
    /// uncached tone up to `PREFETCH_LOOKAHEAD` (2) tones ahead in Tab order on fast backends
    /// (`brain.fast_prefetch && !light_mode_active() && answer_cache != Off && !mock::on()`).
    fn schedule_prefetch(&mut self, cx: &mut Context<Self>) {
        if self.went.is_some() || crate::mock::on() || self.in_flight.is_some() || self.modes.len() <= 1 {
            return;
        }
        let (policy, light) = crate::app::with_settings(|s| (s.answer_cache, s.light_mode_active()));
        if policy == AnswerCache::Off || light {
            return;
        }
        let Some(brain) = crate::brain::get(cx) else { return };
        if !brain.read(cx).fast_prefetch {
            return;
        }
        if next_prefetch_target(self.panel.selected, self.modes.len(), |idx| self.is_tone_cached(&self.modes[idx], cx)).is_none() {
            return;
        }
        self.prefetch_gen = self.prefetch_gen.wrapping_add(1);
        let epoch = self.prefetch_gen;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(PREFETCH_DELAY_MS)).await;
            let _ = this.update(cx, |v, cx| {
                if v.went.is_some() || v.prefetch_gen != epoch || v.in_flight.is_some() {
                    return;
                }
                let (policy, light) = crate::app::with_settings(|s| (s.answer_cache, s.light_mode_active()));
                if policy == AnswerCache::Off || light {
                    return;
                }
                let Some(brain) = crate::brain::get(cx) else { return };
                if !brain.read(cx).fast_prefetch {
                    return;
                }
                let Some(next_idx) = next_prefetch_target(v.panel.selected, v.modes.len(), |idx| {
                    v.is_tone_cached(&v.modes[idx], cx)
                }) else {
                    return;
                };
                let next_mode = v.modes[next_idx].clone();
                v.check_token = v.check_token.wrapping_add(1);
                let token = v.check_token;
                let on_event = v.make_check_handler(token, next_mode.clone(), cx);
                let id = crate::brain::check_background(&v.panel.original, &next_mode, on_event);
                v.in_flight = Some(InFlightCheck {
                    token,
                    check_id: id,
                    mode_id: next_mode.id.clone(),
                    partial: String::new(),
                    is_patch: false,
                    is_prefetch: true,
                    prev_retry_text: None,
                });
            });
        })
        .detach();
    }

    /// Asks the brain for tone `tone` on the draft; checks per-panel/recent cache AND any matching
    /// in-flight check BEFORE cancelling anything (bypassed on `retry` / ⌘R).
    fn ask(&mut self, tone: usize, retry: bool, cx: &mut Context<Self>) {
        self.ask_with_early(tone, retry, None, cx);
    }

    fn ask_with_early(&mut self, tone: usize, retry: bool, early: Option<crate::brain::EarlyCheck>, cx: &mut Context<Self>) {
        // A new answer coming: "copied" was about the last one (`clearCopiedFlash`).
        self.panel.copied = false;
        self.panel.retry_note = None;
        self.prefetch_gen = self.prefetch_gen.wrapping_add(1);
        let prev_retry_text = if retry {
            match &self.panel.phase {
                Phase::Done(a) => Some(a.text.clone()),
                _ => None,
            }
        } else {
            None
        };
        let Some(brain) = crate::brain::get(cx) else {
            self.panel.streaming_patch = false;
            self.panel.phase = Phase::Failed(model::Failure {
                note: "iris isn't running. reopen iris and try again.".into(),
                can_retry: false,
            });
            self.read_immediately();
            return;
        };
        let mode = self.modes.get(tone).cloned().unwrap_or_else(crate::brain::Mode::fix);
        let ready_for_chosen = self.engine_ready_for_chosen(&brain, cx);

        if retry {
            self.cancel_in_flight();
            let (_, key) = current_memo_key(&self.panel.original, &mode, cx);
            self.results.remove(&mode.id);
            MEMO.with(|m| m.borrow_mut().remove(&key));
        } else {
            // 1) Check cache BEFORE cancelling any in-flight check so glancing at a cached tone
            //    (e.g. Fix) never kills an in-flight tone stream (e.g. Professional)!
            let (policy, _, cached) = self.lookup_cached(&mode, cx);
            if let Some(answer) = cached {
                if policy != AnswerCache::Off {
                    self.results.insert(mode.id.clone(), answer.clone());
                }
                self.panel.streaming_patch = false;
                self.panel.phase = Phase::Done(answer);
                if self.bloomed.is_none() {
                    self.bloomed = Some(self.t());
                }
                if self.in_flight.is_none() {
                    self.schedule_prefetch(cx);
                }
                return;
            }
            // 2) If `in_flight` is ALREADY running for this exact tone (parked or prefetched),
            //    promote/attach at 0 ms with zero cancel or restart!
            if self.in_flight.as_ref().is_some_and(|f| f.mode_id == mode.id) {
                self.promote_in_flight(ready_for_chosen);
                return;
            }
            // 3) Switching to a different uncached tone: now cancel prior in-flight work.
            self.cancel_in_flight();
        }

        self.reveal.reset(self.t());
        self.last_partial_notify = None;
        self.partial_flush_scheduled = false;
        self.panel.streaming_patch = false;
        self.panel.phase = if ready_for_chosen { Phase::Generating(String::new()) } else { Phase::Preparing };
        if matches!(self.panel.phase, Phase::Preparing) {
            // The model is waking up: unroll at once (even on first-of-day full arrival) so the
            // panel can explain the wait right away.
            self.read_immediately();
        }
        self.check_token = self.check_token.wrapping_add(1);
        let token = self.check_token;
        let on_event = self.make_check_handler(token, mode.clone(), cx);
        let id = match early {
            Some(e) => e.attach(on_event, cx),
            None => crate::brain::check(&self.panel.original, &mode, retry, on_event),
        };
        self.in_flight = Some(InFlightCheck {
            token,
            check_id: id,
            mode_id: mode.id.clone(),
            partial: String::new(),
            is_patch: false,
            is_prefetch: false,
            prev_retry_text,
        });
    }

    fn t(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    /// Model waking up: unroll immediately (`0.0`) with the flower shut.
    fn read_immediately(&mut self) {
        if self.readable.is_none() {
            self.readable = Some(0.0);
        }
    }

    /// Something to read with the flower shut (first streamed token or failure), after `bud_moment`.
    fn read_now(&mut self) {
        if self.readable.is_none() {
            self.readable = Some(self.t().max(1e-4));
        }
    }

    /// The moment so far: the flower opens when the answer comes and the panel unrolls when
    /// there's something to read (`opening::unfold_at`), as the Swift app's bud and panel do.
    fn script(&self) -> Script {
        let (replace, replaced) = self.went.unwrap_or((f64::INFINITY, false));
        Script {
            full: self.full,
            bloom: self.bloomed.unwrap_or(f64::INFINITY),
            readable: self.readable.unwrap_or(f64::INFINITY),
            replace,
            replaced,
            backdrop: false,
        }
    }

    fn open(&self) -> bool {
        let (u, _) = opening::unroll(self.t(), &self.script());
        self.went.is_none() && (u > 0.5 || (matches!(self.panel.phase, Phase::Done(_)) && u > 0.05))
    }

    fn pick(&mut self, tone: usize, cx: &mut Context<Self>) {
        self.pick_with_debounce(tone, false, cx);
    }

    fn pick_with_debounce(&mut self, tone: usize, debounced: bool, cx: &mut Context<Self>) {
        if !self.open() || tone >= self.panel.tones.len().max(1) || (tone == self.panel.selected && self.due.is_none()) {
            return;
        }
        self.panel.selected = tone;
        self.tab_debounce_gen = self.tab_debounce_gen.wrapping_add(1);
        self.prefetch_gen = self.prefetch_gen.wrapping_add(1);
        if let Some(brain) = crate::brain::get(cx) {
            let mode = self.modes.get(tone).cloned().unwrap_or_else(crate::brain::Mode::fix);
            let (_, _, cached) = self.lookup_cached(&mode, cx);
            let decision = plan_tone_switch(
                cached.is_some(),
                self.in_flight.as_ref().map(|f| f.mode_id.as_str()),
                &mode.id,
                debounced,
            );
            match decision {
                ToneSwitchDecision::UseCached | ToneSwitchDecision::PromoteInFlight | ToneSwitchDecision::ImmediateDispatch => {
                    self.ask(tone, false, cx);
                }
                ToneSwitchDecision::DebounceDispatch => {
                    // Keyboard Tab/arrow onto an uncached tone: show waiting state immediately
                    // while delaying cancellation of prior work & new check dispatch by 150 ms so
                    // multi-Tab jumps never waste LLM calls or destroy in-flight work.
                    self.panel.copied = false;
                    self.panel.retry_note = None;
                    self.panel.streaming_patch = false;
                    let ready = self.engine_ready_for_chosen(&brain, cx);
                    self.panel.phase = if ready { Phase::Generating(String::new()) } else { Phase::Preparing };
                    let epoch = self.tab_debounce_gen;
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(Duration::from_millis(TAB_DEBOUNCE_MS)).await;
                        let _ = this.update(cx, |v, cx| {
                            if v.went.is_none() && v.tab_debounce_gen == epoch && v.panel.selected == tone {
                                v.ask(tone, false, cx);
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                }
            }
            cx.notify();
            return;
        }
        let key = tone.to_string();
        if crate::app::with_settings(|s| s.answer_cache) != AnswerCache::Off
            && let Some(cached) = self.results.get(&key).cloned()
        {
            self.due = None;
            self.panel.streaming_patch = false;
            self.panel.phase = Phase::Done(cached);
            cx.notify();
            return;
        }
        self.panel.streaming_patch = false;
        self.panel.phase = Phase::Generating(String::new());
        let due = Instant::now() + Duration::from_millis(350);
        self.due = Some(due);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(350)).await;
            let _ = this.update(cx, |v, cx| {
                if v.due == Some(due) {
                    v.due = None;
                    let answer = opening::answer(v.panel.selected);
                    if crate::app::with_settings(|s| s.answer_cache) != AnswerCache::Off {
                        v.results.insert(v.panel.selected.to_string(), answer.clone());
                    }
                    v.panel.phase = Phase::Done(answer);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Replace (the panel closes at once, a petal stamps the box) or put away (it folds back
    /// into the flower); the flower folds and sinks, and the window goes.
    /// Once the flower has sunk, the window goes (the app stays running; `--live-panel` quits
    /// when its only window goes).
    fn go(&mut self, replaced: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.went.is_some() || (replaced && self.due.is_some()) {
            return;
        }
        self.went = Some((self.t(), replaced));
        // Clear the active-panel slot as soon as closing starts so a quick follow-up ⌃⌥G
        // opens a fresh panel instead of trying to dismiss this wilting window.
        if open_panel().is_some_and(|h| h.window_id() == window.window_handle().window_id()) {
            set_open_panel(None);
        }
        self.tab_debounce_gen = self.tab_debounce_gen.wrapping_add(1);
        self.prefetch_gen = self.prefetch_gen.wrapping_add(1);
        self.cancel_in_flight();
        if replaced
            && let (Some(captured), Phase::Done(answer)) = (self.captured.clone(), &self.panel.phase)
        {
            crate::flow::replace_and_say(captured, answer.text.clone(), answer.keep.clone(), crate::flow::Said::Replaced, cx);
        }
        news(if replaced { "panel replaced" } else { "panel put away" });
        // Replaced: the paste's keys must reach the app, not the panel (`close(immediately:)`).
        // Swift's panel leaves at once and its bud wilts in a window of its own; GPUI draws both
        // in one window, so that window lets go of the keyboard instead (taken off screen and
        // straight back, without it) and the flower wilts on in it.
        if replaced {
            crate::give_up_keys(window);
        }
        let wait = if !opening::show_flower() {
            if replaced { 0.05 } else { 0.25 }
        } else if replaced {
            if self.full { 1.25 } else { 0.55 }
        } else if self.full {
            0.65
        } else {
            0.52
        };
        cx.spawn_in(window, async move |_, cx| {
            cx.background_executor().timer(Duration::from_secs_f64(wait)).await;
            let _ = cx.update(|window, _| {
                if open_panel().is_none() {
                    crate::panel::clear_para_cache();
                }
                window.remove_window();
            });
        })
        .detach();
        cx.notify();
    }
}

impl OpeningView {
    /// Return, or the footer's button (`PanelModel.accept`): what the button says. Replace;
    /// Copy when the text can't be replaced (a selection in a page): copied, the panel goes and
    /// says so by the text; Done when there's nothing to fix; Try again after a failure.
    fn accept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.went.is_some() || !self.open() {
            return;
        }
        match self.panel.footer().action {
            model::Action::Replace => self.go(true, window, cx),
            model::Action::Done => self.go(false, window, cx),
            model::Action::Copy => {
                let Phase::Done(answer) = &self.panel.phase else { return };
                let text = answer.text.clone();
                put_on_clipboard(&text);
                let frame = self.captured.as_ref().and_then(|c| c.field_frame);
                self.go(false, window, cx);
                crate::notes_live::show(crate::toast::Message::copied(), None, frame, cx);
            }
            model::Action::TryAgain => {
                let tone = self.panel.selected;
                self.ask(tone, true, cx);
                cx.notify();
            }
            _ => {}
        }
    }

    /// ⌘C (`PanelModel.copy`): the answer on the clipboard, "copied" in the footer for a moment.
    fn copy(&mut self, cx: &mut Context<Self>) {
        if self.went.is_some() || !self.open() {
            return;
        }
        let Phase::Done(answer) = &self.panel.phase else { return };
        put_on_clipboard(&answer.text.clone());
        news("panel copied");
        self.panel.copied = true;
        self.copied_gen = self.copied_gen.wrapping_add(1);
        let gen_id = self.copied_gen;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs_f64(1.2)).await;
            let _ = this.update(cx, |v, cx| {
                if v.copied_gen == gen_id {
                    v.panel.copied = false;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// A key in the panel (`PanelController.handle`): Tab, ⇧Tab, Left/Right and 1–6 move through
    /// the tones, Return replaces, Escape puts it away, ⌘R tries again, ⌘C copies.
    pub fn key(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.went.is_some() {
            return false;
        }
        let n = self.panel.tones.len().max(1);
        match name {
            "tab" | "right" => self.pick_with_debounce((self.panel.selected + 1) % n, true, cx),
            "shift-tab" | "left" => self.pick_with_debounce((self.panel.selected + n - 1) % n, true, cx),
            "1" | "2" | "3" | "4" | "5" | "6" => {
                let idx = name.parse::<usize>().unwrap() - 1;
                if idx < n {
                    self.pick(idx, cx);
                }
            }
            "enter" | "return" => self.accept(window, cx),
            // A long answer scrolls a line at a time (← → are the tones).
            "up" | "down" => {
                crate::panel::scroll_answer(&self.panel, if name == "up" { -22.0 } else { 22.0 });
                cx.notify();
            }
            "cmd-c" => self.copy(cx),
            "escape" => self.go(false, window, cx),
            "cmd-r" => {
                if !self.open() {
                    return true;
                }
                let tone = self.panel.selected;
                self.ask(tone, true, cx);
                cx.notify();
            }
            _ => return false,
        }
        true
    }
}

/// The tones the panel should display right now: from settings (or `mock::tones()` under mock mode),
/// always keeping Fix first and never returning an empty list.
pub fn current_modes(_cx: &App) -> Vec<crate::brain::Mode> {
    if crate::mock::on() {
        return crate::mock::tones();
    }
    let shown = crate::app::with_settings(|s| crate::tones::ToneList::from_settings(s).shown());
    if shown.is_empty() { vec![crate::brain::Mode::fix()] } else { shown }
}

impl Render for OpeningView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let frame_began = Instant::now();
        crate::riso::let_go_of_last_frame(window);
        // Set `show_flower`, paper width, max body, and room BEFORE consulting `RigFeed` so narrow
        // displays (< 740 pt) never rasterize an invisible flower.
        self.room(window, cx);
        let t = self.t();
        let script = self.script();
        let scale = window.scale_factor();
        let reduce = crate::live_slip::reduce_motion();
        let quiet = reduce || crate::app::with_settings(|s| s.light_mode_active());
        let working = matches!(self.panel.phase, Phase::Preparing | Phase::Generating(_));
        let show_flower = opening::show_flower();
        let rig = if show_flower {
            self.feed.at(t, &script, scale, window, working && self.went.is_none(), quiet)
        } else {
            None
        };
        if self.went.is_none() && opening::unroll(t, &script).0 > 0.0
            && let Some(at) = self.pressed.take()
        {
            news(&format!("panel unrolls {} ms after the press ({} ms after its window)", at.elapsed().as_millis(), (t * 1000.0) as u64));
        }
        let entity = cx.entity();
        let pick_fn = {
            let e = entity.clone();
            move |i: usize| -> crate::interact::Act {
                let e = e.clone();
                crate::interact::act(move |_, cx| e.update(cx, |v, cx| v.pick(i, cx)))
            }
        };
        let act = {
            let e = entity.clone();
            crate::interact::act(move |window, cx| e.update(cx, |v, cx| v.accept(window, cx)))
        };
        let update_strip = crate::update_watch::posture(cx).panel_strip.map(|lead| {
            let verdict = crate::update_watch::verdict(cx);
            let staged = verdict.target().is_some_and(|tgt| crate::update_install::is_staged_for(tgt, cx));
            let action_label = if staged { "Install" } else { "Update" }.to_string();
            let on_click = crate::interact::act(|window, cx| {
                set_open_panel(None);
                window.remove_window();
                crate::update_gate::open_card_and_install(cx);
            });
            (lead, action_label, on_click)
        });
        let look = crate::panel::Look { scale, icon: &crate::app_icon, pick: Some(&pick_fn), act: Some(act), update_strip };
        let body = crate::interact::build(&self.anim, reduce, window, cx, || {
            opening::scene(t, &script, &self.panel, &look, self.paper_h.get(), self.paper_h.clone(), rig.as_ref())
        });

        // Drive only genuine panel spring transitions (`actively_unrolling`, fold-away) at display
        // refresh rate. Flower frames are wake-driven by `RigFeed` (capped <=60 Hz during active
        // transitions and 8/30 Hz while waiting), and still-frame completion wakes once via `RigFeed`
        // — never spinning 120 Hz RAF waiting for a background worker or while folded.
        let unfold_t = opening::unfold_at(&script);
        let folded_waiting = !script.replace.is_finite() && t < unfold_t;
        let actively_unrolling = !script.replace.is_finite() && t >= unfold_t && t < unfold_t + 0.75;
        let folding_away = self.went.is_some_and(|(at, replaced)| !replaced && t < at + 0.25);
        if actively_unrolling || folding_away {
            window.request_animation_frame();
        } else if folded_waiting {
            let need_timer = self.unfold_timer_target.is_none_or(|prev| unfold_t + 1e-3 < prev);
            if need_timer {
                self.unfold_timer_target = Some(unfold_t);
                let wait = Duration::from_secs_f64((unfold_t - t + 0.002).max(0.005));
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(wait).await;
                    let _ = this.update(cx, |v, cx| {
                        v.unfold_timer_target = None;
                        if v.went.is_none() {
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
        }
        if !actively_unrolling
            && !folding_away
            && show_flower
            && working
            && !quiet
            && self.went.is_none()
            && !opening::rig_active(t, &script)
            && !self.tick_scheduled
            && !self.anim.borrow().has_pulse_timer()
        {
            self.tick_scheduled = true;
            let tick = waiting_tick_duration();
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(tick).await;
                let _ = this.update(cx, |v, cx| {
                    v.tick_scheduled = false;
                    if matches!(v.panel.phase, Phase::Preparing | Phase::Generating(_)) && v.went.is_none() {
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        let trace = crate::trace_enabled();
        let done = canvas(|_, _, _| (), move |_, _, _, _| {
            if trace {
                eprintln!("frame cpu_ms={:.3} t={t:.3}", frame_began.elapsed().as_secs_f64() * 1000.0);
            }
        }).absolute().size_0();
        div().size_full().track_focus(&self.focus)
            .on_key_down(cx.listener(|v, e: &KeyDownEvent, window, cx| {
                let k = &e.keystroke;
                let cmd = if crate::keys::is_mac() { k.modifiers.platform } else { k.modifiers.control };
                let name = match (k.key.as_str(), k.modifiers.shift, cmd) {
                    ("tab", true, _) => "shift-tab".to_string(),
                    ("r", _, true) => "cmd-r".to_string(),
                    ("c", _, true) => "cmd-c".to_string(),
                    ("left" | "right", _, true) => String::new(),
                    (key, _, _) => key.to_string(),
                };
                // Handled: said so, or GPUI hands the same press on by its other routes (macOS
                // delivers a key more than one way) and it counts two or three times.
                if v.key(&name, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(div().relative().left(px(self.shift.0)).top(px(self.shift.1)).child(body))
            .child(done)
    }
}

impl OpeningView {
    /// The room this window gives the paper, read from its size now (so the drawing always
    /// matches the window it's in), and, when the answer is about to outgrow it, a taller window:
    /// grown towards the paper's open side, as far as the screen allows, once per need. Past the
    /// screen's edge the paper slides over the box instead (`opening::place`), as Swift's did.
    fn room(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = window.bounds();
        let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
        let grown = (h - opening::SCENE.1).max(0.0);
        let ((_ox, oy), visible) = match self.cached_screen {
            Some((prev, origin, vis)) if prev == b => (origin, vis),
            _ => {
                let origin = crate::window_origin(window).unwrap_or((f32::from(b.origin.x) as f64, f32::from(b.origin.y) as f64));
                let vis = crate::visible_frame_at(origin.0 + w as f64 / 2.0, origin.1 + h as f64 / 2.0);
                self.cached_screen = Some((b, origin, vis));
                (origin, vis)
            }
        };
        let [_, vy, vw, vh] = visible;
        let (oy, vy, vw, vh) = (oy as f32, vy as f32, vw as f32, vh as f32);
        let below = opening::below();
        let sy = self.shift.1;
        crate::panel::set_width(crate::panel::width_for_screen(vw));
        crate::opening::set_show_flower(vw >= 740.0);
        crate::panel::set_max_body(crate::panel::max_body(vh));
        opening::set_room(opening::Room {
            above: if below { 0.0 } else { grown },
            below: if below { grown } else { 0.0 },
            top: (vy + 8.0).max(oy) - oy - sy,
            bottom: (vy + vh - 8.0).min(oy + h) - oy - sy,
        });
        if self.went.is_some() {
            return;
        }
        let chrome = self.anim.borrow().panel_chrome_h.unwrap_or(crate::panel::CHROME);
        let paper = chrome + crate::panel::body_height(&self.panel);
        if opening::more_room(paper, sy, grown).is_none() {
            return;
        }
        // Once a streamed answer outgrows the initial window, grow directly to the screen-capped
        // maximum paper height in ONE OS window resize instead of resizing every 2 lines.
        let max_paper = chrome + crate::panel::max_body(vh);
        let Some((up, down)) = opening::more_room(max_paper.max(paper), sy, grown) else { return };
        let up = up.min((oy - vy).max(0.0));
        let down = down.min((vy + vh - oy - h).max(0.0));
        let want = h + up + down;
        if up + down < 1.0 || want <= self.asked_h + 0.5 {
            return;
        }
        self.asked_h = want;
        news(&format!("panel window grows {up:.0} up, {down:.0} down"));
        crate::grow_window(window, up as f64, down as f64, cx);
    }
}

/// The person's clipboard gets `text` (`TextBridge.copyToClipboard`); under test a clipboard of
/// the test's own, never the Mac's.
fn put_on_clipboard(text: &str) {
    if crate::textbridge::under_test() {
        crate::text_field::set_test_clipboard(text);
    } else {
        crate::textbridge::put_on_clipboard(text, false);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AnswerMemo, INITIAL_BLOOM_HOLD_SECS, MEMO_LIMIT, MEMO_LIMIT_LIGHT, RevealAction, RevealGate,
        TAB_SWITCH_HOLD_SECS, ToneSwitchDecision, memo_key, memo_limit, next_prefetch_target,
        plan_tone_switch,
    };
    use crate::brain::Mode;
    use crate::model::Answer;

    #[test]
    fn reveal_gate_disabled_passes_every_partial_immediately() {
        let mut gate = RevealGate::new(false);
        gate.reset(0.0);
        assert_eq!(gate.on_partial("Hey".into(), 0.05, false, false), RevealAction::Update("Hey".into()));
        assert_eq!(gate.on_partial("Hey,".into(), 0.07, false, false), RevealAction::Update("Hey,".into()));
    }

    #[test]
    fn reveal_gate_holds_behind_bud_then_flushes_clean_clause() {
        let mut gate = RevealGate::new(true);
        gate.reset(0.10);
        // Inside the initial 0.80 s bloom hold: never snaps panel open on token #1.
        assert_eq!(
            gate.on_partial("Hey".into(), 0.25, false, false),
            RevealAction::HoldUntil(0.10 + INITIAL_BLOOM_HOLD_SECS)
        );
        assert_eq!(gate.flush_hold(0.50, false), None);
        // More tokens arrive while still inside hold.
        assert_eq!(
            gate.on_partial("Hey, I checked the PR and it looks good. Just one".into(), 0.70, false, false),
            RevealAction::HoldUntil(0.10 + INITIAL_BLOOM_HOLD_SECS)
        );
        // When the hold window elapses, flush commits up to the clean sentence boundary (never mid-clause).
        assert_eq!(
            gate.flush_hold(0.95, false),
            Some("Hey, I checked the PR and it looks good.".into())
        );
        // A tiny subword trickle afterward doesn't spam repaints.
        assert_eq!(
            gate.on_partial("Hey, I checked the PR and it looks good. Just one sm".into(), 1.00, false, false),
            RevealAction::NoChange
        );
        // Completing the next sentence commits cleanly in one burst.
        assert_eq!(
            gate.on_partial("Hey, I checked the PR and it looks good. Just one small fix needed.".into(), 1.15, false, false),
            RevealAction::Update("Hey, I checked the PR and it looks good. Just one small fix needed.".into())
        );
    }

    #[test]
    fn reveal_gate_tab_switch_hold_and_unicode_word_boundaries() {
        let mut gate = RevealGate::new(true);
        gate.reset(2.0);
        // Tab switch uses shorter 0.45 s hold.
        assert_eq!(
            gate.on_partial("नमस्ते दुनिया, यह परीक्षण है। आगे का भाग".into(), 2.20, true, false),
            RevealAction::HoldUntil(2.0 + TAB_SWITCH_HOLD_SECS)
        );
        // UTF-8 Devanagari danda (।) commits safely on a char boundary without panicking.
        let flushed = gate.flush_hold(2.50, true).unwrap();
        assert_eq!(flushed, "नमस्ते दुनिया, यह परीक्षण है।");
    }

    #[test]
    fn reveal_gate_hybrid_edit_full_doc_patch_commits_immediately_without_hold_or_rescan() {
        let mut gate = RevealGate::new(true);
        gate.reset(0.0);
        let patched1 = "First sentence has no errors at all. Second sentence has a typo here. Third sentence is fine too.";
        let patched2 = "First sentence has no errors at all. Second sentence has a typo here. Third sentence is great too.";
        // Even inside the initial hold window (t = 0.15 < 0.80), `is_patch = true` commits immediately.
        assert_eq!(gate.on_partial(patched1.into(), 0.15, false, true), RevealAction::Update(patched1.into()));
        // Duplicate patch is a no-op.
        assert_eq!(gate.on_partial(patched1.into(), 0.20, false, true), RevealAction::NoChange);
        // Interior chunk patch commits immediately.
        assert_eq!(gate.on_partial(patched2.into(), 0.25, false, true), RevealAction::Update(patched2.into()));
        // Promoting an already-accumulated partial via `attach_existing` skips the hold window.
        let mut gate2 = RevealGate::new(true);
        gate2.attach_existing("Already streamed first clause.".into(), 3.0);
        assert_eq!(
            gate2.on_partial("Already streamed first clause. Second clause done.".into(), 3.05, true, false),
            RevealAction::Update("Already streamed first clause. Second clause done.".into())
        );
    }

    #[test]
    fn tone_switch_plan_preserves_in_flight_on_cache_hit_promotes_and_debounces_tab() {
        // Switching to a cached tone (e.g. Fix while Professional is in flight) uses cache without cancelling.
        assert_eq!(
            plan_tone_switch(true, Some("professional"), "fix", true),
            ToneSwitchDecision::UseCached
        );
        // Switching back to the in-flight tone promotes it at 0 ms (even on keyboard Tab).
        assert_eq!(
            plan_tone_switch(false, Some("professional"), "professional", true),
            ToneSwitchDecision::PromoteInFlight
        );
        // Keyboard Tab to a different uncached tone debounces before cancelling prior work.
        assert_eq!(
            plan_tone_switch(false, Some("fix"), "friendly", true),
            ToneSwitchDecision::DebounceDispatch
        );
        // Direct click / number key to a different uncached tone dispatches immediately.
        assert_eq!(
            plan_tone_switch(false, Some("fix"), "friendly", false),
            ToneSwitchDecision::ImmediateDispatch
        );
    }

    #[test]
    fn answer_memo_true_lru_cap_and_remove() {
        assert_eq!(MEMO_LIMIT, 64);
        let mut memo = AnswerMemo::default();
        for i in 0..(MEMO_LIMIT + 4) {
            memo.put(format!("k{i}"), Answer::tone("a", &format!("v{i}"), false));
        }
        assert_eq!(memo.entries.len(), MEMO_LIMIT);
        assert!(memo.get("k0").is_none() && memo.get("k3").is_none());
        // Reading k4 bumps its LRU recency so the next insert evicts k5, NOT k4!
        assert_eq!(memo.get("k4").unwrap().text, "v4");
        memo.put("k-after-read".into(), Answer::tone("a", "v-new", false));
        assert_eq!(memo.entries.len(), MEMO_LIMIT);
        assert!(memo.get("k4").is_some(), "LRU read must protect k4 from eviction");
        assert!(memo.get("k5").is_none(), "oldest untouched entry k5 should be evicted");
        memo.remove("k4");
        assert!(memo.get("k4").is_none());
        memo.clear();
        assert!(memo.entries.is_empty());
    }

    #[test]
    fn memo_key_separates_every_answer_input() {
        let fix = Mode::fix();
        let custom = Mode { id: "custom-1".into(), label: "Pirate".into(), instruction: "talk like a pirate".into() };
        let custom_edited = Mode { instruction: "keep it subtle".into(), ..custom.clone() };
        let base = memo_key("hello", &fix, &[], &[], "best");
        assert_ne!(base, memo_key("hello!", &fix, &[], &[], "best"));
        assert_ne!(base, memo_key("hello", &custom, &[], &[], "best"));
        assert_ne!(memo_key("hello", &custom, &[], &[], "best"), memo_key("hello", &custom_edited, &[], &[], "best"));
        assert_ne!(base, memo_key("hello", &fix, &["Iris".into()], &[], "best"));
        assert_ne!(base, memo_key("hello", &fix, &[], &["keep it brief".into()], "best"));
        assert_ne!(base, memo_key("hello", &fix, &[], &[], "lighter"));
    }

    #[test]
    fn answer_memo_light_mode_cap_and_rc_key_dedup() {
        assert_eq!(memo_limit(false), MEMO_LIMIT);
        assert_eq!(memo_limit(true), MEMO_LIMIT_LIGHT);
        assert_eq!(MEMO_LIMIT_LIGHT, 24);
        let mut memo = AnswerMemo::default();
        for i in 0..30 {
            memo.put_with_limit(format!("k{i}"), Answer::tone("a", &format!("v{i}"), false), memo_limit(true));
        }
        assert_eq!(memo.entries.len(), 24);
        assert_eq!(memo.order.len(), 24);
        assert!(memo.get("k0").is_none() && memo.get("k5").is_none());
        assert!(memo.get("k6").is_some());
        // Verify entries & order share the exact same `Rc<str>` allocation (refcount == 2).
        for key in &memo.order {
            assert_eq!(std::rc::Rc::strong_count(key), 2);
        }
    }

    #[test]
    fn next_prefetch_target_chains_up_to_two_uncached_tones_ahead_and_wraps() {
        // 6 tones, selected=0: picks +1 first, then +2 once +1 is cached, then stops at None.
        assert_eq!(next_prefetch_target(0, 6, |_| false), Some(1));
        assert_eq!(next_prefetch_target(0, 6, |i| i == 1), Some(2));
        assert_eq!(next_prefetch_target(0, 6, |i| i == 1 || i == 2), None);
        // Wraps cleanly near the end of the tab strip.
        assert_eq!(next_prefetch_target(5, 6, |_| false), Some(0));
        assert_eq!(next_prefetch_target(5, 6, |i| i == 0), Some(1));
        assert_eq!(next_prefetch_target(5, 6, |i| i == 0 || i == 1), None);
        // 2-tone panel never wraps back to `selected`.
        assert_eq!(next_prefetch_target(0, 2, |_| false), Some(1));
        assert_eq!(next_prefetch_target(0, 2, |i| i == 1), None);
        // 1-tone panel never prefetches.
        assert_eq!(next_prefetch_target(0, 1, |_| false), None);
    }
}
