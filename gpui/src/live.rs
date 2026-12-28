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

use crate::model::{self, Copied, Phase};
use crate::panel_keys::{Action as Does, Keymap, Typing};
use crate::opening::{self, Script};
use crate::riso::Img;
use crate::store::{AnswerCache, KeyCombo};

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
    *LOW.get_or_init(|| {
        let forced = cfg!(feature = "tooling")
            && std::env::var("IRIS_LIGHT_CADENCE").is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
        forced || std::thread::available_parallelism().is_ok_and(|n| n.get() <= 8)
    })
}

fn waiting_cadence_secs() -> f64 {
    // Slightly below `waiting_tick_duration` / `interact::pulse_tick_duration` (33 ms / 125 ms)
    // so sub-millisecond timer jitter never skips a beat and halves the waiting flower FPS.
    if use_light_waiting_cadence() { 0.115 } else { 0.028 }
}

fn waiting_tick_duration() -> Duration {
    Duration::from_millis(if use_light_waiting_cadence() { 125 } else { 33 })
}

/// Bloom-first hold window on initial panel opening (seconds): an answer about to finish stays
/// behind the breathing bud this long and blooms straight into the completed inline diff like
/// Mac, never flashing a 1-token typewriter. Still well under `opening::UNFOLD_ANYWAY` (1.1 s).
const INITIAL_BLOOM_HOLD_SECS: f64 = 0.80;
/// Hold window on Tab tone switch when the panel is already open: keeps the calm breathing draft
/// for short waits so fast tone switches cross-fade straight into the finished answer.
const TAB_SWITCH_HOLD_SECS: f64 = 0.45;
/// The first words of an answer with a long way to go show this soon after the ask (seconds):
/// only an answer that is nearly written (`NEARLY_DONE_BYTES`) waits out the whole hold above.
/// A fast check (0.3–0.45 s on a four-core PC) is over before this, so it still blooms whole.
const INITIAL_FIRST_WORDS_SECS: f64 = 0.30;
/// The same on a Tab tone switch, where the panel is already open.
const TAB_FIRST_WORDS_SECS: f64 = 0.20;
/// An answer this close to its draft's length (about ten words) is nearly written: under a second
/// of writing on the slowest PC, so the finished answer is worth the rest of the hold.
const NEARLY_DONE_BYTES: usize = 48;
const CLAUSE_MIN_DELTA_BYTES: usize = 16;
const PHRASE_MIN_DELTA_BYTES: usize = 36;
const PHRASE_MIN_INTERVAL_SECS: f64 = 0.16;
const SLOW_WORD_FALLBACK_SECS: f64 = 0.35;
/// Debounce window (ms) on keyboard `Tab`/`Shift-Tab`/`Left`/`Right` before cancelling prior
/// in-flight work and dispatching an uncached check, when there is something to lose by asking at
/// once (`step_waits`). Visual tab selection, cached results, and promoting an already-running
/// check remain 0 ms.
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
///
/// Every answer is paced from the end of a hold (`shown`, `commit_ready`). On top of that, an
/// answer with a long way to go shows its first whole words early (`early`,
/// `INITIAL_FIRST_WORDS_SECS`) instead of sitting out the hold behind the bud; a short answer, or
/// one nearly written, waits for its finish. The early words never touch the pacing under them,
/// so the panel shows at least what it would have shown without them at every moment.
pub(crate) struct RevealGate {
    enabled: bool,
    epoch: u64,
    ask_started_t: f64,
    /// The draft's length in bytes: about how long the answer will be (0: not known).
    expected_len: usize,
    latest_raw: String,
    shown: String,
    last_commit_t: f64,
    /// Words on the panel ahead of `shown`, put there before the hold ended, and when the last
    /// of them went out. Cleared once `shown` has more to show.
    early: String,
    early_t: f64,
    timer_scheduled: bool,
}

impl RevealGate {
    fn new(enabled: bool) -> Self {
        Self {
            enabled,
            epoch: 0,
            ask_started_t: 0.0,
            expected_len: 0,
            latest_raw: String::new(),
            shown: String::new(),
            last_commit_t: 0.0,
            early: String::new(),
            early_t: 0.0,
            timer_scheduled: false,
        }
    }

    fn reset(&mut self, t: f64, expected_len: usize) {
        self.epoch = self.epoch.wrapping_add(1);
        self.ask_started_t = t;
        self.expected_len = expected_len;
        self.latest_raw.clear();
        self.shown.clear();
        self.last_commit_t = t;
        self.early.clear();
        self.early_t = t;
        self.timer_scheduled = false;
    }

    /// Attaches to an already-accumulated partial (e.g. when promoting a parked or prefetched
    /// in-flight check) so existing progress renders immediately without re-holding.
    fn attach_existing(&mut self, text: String, t: f64) {
        self.epoch = self.epoch.wrapping_add(1);
        self.ask_started_t = t;
        self.last_commit_t = t;
        self.early.clear();
        self.early_t = t;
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
        self.early.clear();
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
            self.early.clear();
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
        let (_, whole) = self.hold_window(already_bloomed);
        if self.shown.is_empty() && t < whole {
            return self.before_hold_ends(t, already_bloomed);
        }
        match self.commit_ready(t, false) {
            Some(text) => self.surface(text),
            // A slow PC's first piece lands after the hold with its word still being written:
            // there is nothing left to wait for, so it shows as it is. It doesn't count as
            // shown, so the words after it keep their pace.
            None if self.shown.is_empty() && self.latest_raw.len() > self.early.len() => {
                RevealAction::Update(self.latest_raw.clone())
            }
            None => RevealAction::NoChange,
        }
    }

    /// The hold is still on and nothing is shown: wait, or show the first words early.
    fn before_hold_ends(&mut self, t: f64, already_bloomed: bool) -> RevealAction {
        let (first_words, whole) = self.hold_window(already_bloomed);
        if t + 1e-4 < first_words {
            return RevealAction::HoldUntil(first_words);
        }
        if self.nearly_done() {
            return RevealAction::HoldUntil(whole);
        }
        // A long way to go: whole words only, at the pace words keep after the hold. With no
        // whole word yet the next partial shows one, and the end of the hold shows what there is.
        std::mem::swap(&mut self.shown, &mut self.early);
        std::mem::swap(&mut self.last_commit_t, &mut self.early_t);
        let words = self.commit_ready(t, false);
        std::mem::swap(&mut self.shown, &mut self.early);
        std::mem::swap(&mut self.last_commit_t, &mut self.early_t);
        match words {
            Some(text) => RevealAction::Update(text),
            None => RevealAction::HoldUntil(whole),
        }
    }

    /// The pacing has `text` to show: put it on the panel unless the early words already say more.
    fn surface(&mut self, text: String) -> RevealAction {
        if self.early.starts_with(&text) {
            if self.early.len() == text.len() {
                self.early.clear();
            }
            return RevealAction::NoChange;
        }
        self.early.clear();
        RevealAction::Update(text)
    }

    /// First words went out early, so the end of the hold (`flush_hold`) is still owed: when.
    fn catch_up_at(&self, already_bloomed: bool) -> Option<f64> {
        (self.enabled && self.shown.is_empty() && !self.early.is_empty()).then(|| self.hold_window(already_bloomed).1)
    }

    /// When the first words may show, and when the hold ends whatever the answer is doing.
    fn hold_window(&self, already_bloomed: bool) -> (f64, f64) {
        let (first_words, whole) = if already_bloomed {
            (TAB_FIRST_WORDS_SECS, TAB_SWITCH_HOLD_SECS)
        } else {
            (INITIAL_FIRST_WORDS_SECS, INITIAL_BLOOM_HOLD_SECS)
        };
        (self.ask_started_t + first_words, self.ask_started_t + whole)
    }

    /// The answer so far is within a few words of its draft's length (or past it): the finish
    /// is moments away. With no draft length to go by, every answer counts as nearly done and
    /// waits out the whole hold.
    fn nearly_done(&self) -> bool {
        self.latest_raw.len() + NEARLY_DONE_BYTES >= self.expected_len
    }

    /// The hold's timer fired at `t`: show the first words, or say when to look again.
    fn flush_hold(&mut self, t: f64, already_bloomed: bool) -> RevealAction {
        self.timer_scheduled = false;
        if !self.enabled || self.latest_raw.is_empty() || !self.shown.is_empty() {
            return RevealAction::NoChange;
        }
        let (_, whole) = self.hold_window(already_bloomed);
        if t + 1e-4 < whole {
            return self.before_hold_ends(t, already_bloomed);
        }
        match self.commit_ready(t, true) {
            Some(text) => self.surface(text),
            None => RevealAction::NoChange,
        }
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
    /// Asked for with Try again, past the answer kept from before.
    pub(crate) retry: bool,
    pub(crate) prev_retry_text: Option<String>,
    /// The second go, after the first was stopped for a newer check (`ask_when_free`).
    pub(crate) second_go: bool,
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
    /// (direct click or number key, or a key with nothing to lose: `step_waits`).
    ImmediateDispatch,
}

/// Whether a tone reached by a key (`Tab`, `Shift-Tab`, an arrow) waits `TAB_DEBOUNCE_MS` before
/// it's asked for. Only when asking at once could throw something away:
/// - `held`: the key is held down, so the tone is only passed by;
/// - `since_last`: a key changed the tone moments ago, so this one may be passed by too. The first
///   of several quick steps is asked for, never one in the middle: one check more at most;
/// - `writing`: a check somebody asked for is still running, and stepping back must find it going.
///   One read ahead isn't: it was only a guess, and a click stops it as well;
/// - `quick_fix`: a Quick Fix is running, which a new check stops.
pub(crate) fn step_waits(held: bool, since_last: Option<Duration>, writing: bool, quick_fix: bool) -> bool {
    held || writing || quick_fix || since_last.is_some_and(|t| t < Duration::from_millis(TAB_DEBOUNCE_MS))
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

/// Pure, window-free clock tracking the waking footer (`Phase::Preparing`) and its calm 150 ms
/// exit dissolve when handing off directly into `Phase::Generating(_)`.
///
/// Crucially, `exit` only arms when the immediately preceding rendered frame actually painted
/// `Note::Waking` (`painted_waking == true`) — so cached-tone detours, failed checks, ultra-fast
/// wakes before the footer unrolls, and instant non-paced mocks never play a ghost exit dissolve.
#[derive(Default)]
pub(crate) struct WakingClock {
    since: Option<Instant>,
    last_t: Option<f32>,
    painted_waking: bool,
    exit: Option<(f32, Instant)>,
    /// Seconds the model had been loading at this frame (none: not yet, or not any more).
    pub(crate) loading: Option<f32>,
    /// When, on this clock, the words about a long load begin. Settled as the note comes up and kept
    /// to its end, so the model turning ready never takes the words back.
    pub(crate) late_from: Option<f32>,
}

impl WakingClock {
    pub(crate) fn step(
        &mut self,
        now: Instant,
        phase: &Phase,
        note_is_waking: bool,
        footer_visible: bool,
        engine_ready: bool,
        closed: bool,
        slow: f32,
    ) -> (Option<f32>, Option<(f32, f32)>) {
        if closed {
            // Freeze the painted waking pose across the ~180 ms fold-away so pressing Esc mid-wake
            // never hard-cuts kettle/mug back to Beat 0 beans while the panel is still visible.
            self.exit = None;
            return if note_is_waking {
                let frozen = if self.painted_waking { self.last_t.unwrap_or(0.0) } else { 0.0 };
                (Some(frozen), None)
            } else {
                (None, None)
            };
        }
        if note_is_waking {
            self.exit = None;
            if footer_visible {
                if self.since.is_none() {
                    self.late_from = Some((crate::loading_note::LATE_FROM - self.loading.unwrap_or(0.0)) / slow);
                }
                let since = *self.since.get_or_insert(now);
                let elapsed = now.saturating_duration_since(since).as_secs_f32() / slow;
                self.last_t = Some(elapsed);
                self.painted_waking = true;
                (Some(elapsed), None)
            } else {
                self.painted_waking = false;
                (Some(0.0), None)
            }
        } else if matches!(phase, Phase::Generating(_)) {
            if self.painted_waking {
                let frozen = self.last_t.unwrap_or(0.0);
                self.exit = Some((frozen, now));
            }
            self.since = None;
            self.last_t = None;
            self.painted_waking = false;
            let exit = match self.exit {
                Some((frozen_t, at)) => {
                    let e = now.saturating_duration_since(at).as_secs_f32() / slow;
                    if e < crate::loading_note::EXIT_DUR {
                        Some((frozen_t, e))
                    } else {
                        self.exit = None;
                        None
                    }
                }
                None => None,
            };
            (None, exit)
        } else {
            self.exit = None;
            self.painted_waking = false;
            // Clear the waking clock once the model is ready or the check failed; keep it only
            // across temporary detours to a cached tone while the model is still loading.
            if engine_ready || matches!(phase, Phase::Failed(_)) {
                self.since = None;
                self.last_t = None;
            }
            (None, None)
        }
    }
}

/// Tracks whether this panel opened while the chosen model was cold (resting / loading) so the
/// waking footer (`Phase::Preparing`) stays alive across lazy-mmap `Engine::Ready` events,
/// prewarm-vs-capture races, and mid-wake Tab switches until the model actually emits its first
/// revealed partial, finishes, or fails.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ColdWake {
    latched: bool,
}

impl ColdWake {
    pub(crate) fn new(cold_at_press: bool) -> Self {
        Self { latched: cold_at_press }
    }

    /// True if a check without visible output yet should sit in `Phase::Preparing`.
    /// Also latches `true` if the model was unloaded or switched away while the panel stayed open.
    pub(crate) fn check_preparing(&mut self, engine_ready: bool) -> bool {
        if self.latched || !engine_ready {
            self.latched = true;
            true
        } else {
            false
        }
    }

    /// True when the engine is genuinely warm (both `Engine::Ready` and no cold wake still pending).
    pub(crate) fn is_warm(&self, engine_ready: bool) -> bool {
        !self.latched && engine_ready
    }

    /// Clears the cold latch once the engine produces real output (first revealed partial,
    /// background partial, finished answer, or failure).
    pub(crate) fn clear(&mut self) {
        self.latched = false;
    }
}

/// True when `brain` is already `Engine::Ready` for the currently chosen model.
pub fn engine_ready_for_chosen(brain: &Entity<crate::brain::Brain>, cx: &App) -> bool {
    let s_model = crate::app::with_settings(|s| s.model.clone());
    let b = brain.read(cx);
    let model_id = resolved_model_id(s_model, Some(b));
    matches!(&b.engine, crate::brain::Engine::Ready(m) if model_id.is_empty() || m == &model_id)
}

/// Whether the panel has had the keyboard to itself since it opened. Spotlight, Raycast or the like
/// opened over it takes the keyboard and keeps it when Replace is clicked, so the app doesn't get it
/// back by itself then (`paste::hand_back`). In every other Replace the panel has had it all along.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct KeysHeld {
    had: bool,
    taken: bool,
}

impl KeysHeld {
    /// `has`: whether the panel has the keyboard now. `leaving`: it's on its way out, and lets go itself.
    fn now(&mut self, has: bool, leaving: bool) {
        self.taken |= self.had && !has && !leaving;
        self.had |= has;
    }

    /// Something took it, even if the panel has it again since: clicking Replace gives it back to the panel.
    pub(crate) fn taken(self) -> bool {
        self.taken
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
    /// The Copy under way.
    pub(crate) copying: Option<Rc<Copying>>,
    /// Holds a letter back while someone may still be typing.
    pub(crate) typing: Typing,
    /// When the answer, or the note that there isn't one, was put on the open paper: none while Iris is
    /// still writing.
    pub(crate) answered: Option<Instant>,
    pub focus: FocusHandle,
    /// Whether anything has taken the keyboard from the panel since it opened.
    pub(crate) keys_held: KeysHeld,
    pub paper_h: Rc<Cell<f32>>,
    pub feed: RigFeed,
    /// Active check under way with the brain (foreground, parked in background while viewing a
    /// cached tone, or speculative prefetch for the next tone).
    pub(crate) in_flight: Option<InFlightCheck>,
    /// Monotonic token distinguishing each spawned check callback.
    pub(crate) check_token: u64,
    /// Generation counter for 150 ms keyboard Tab debounce timers.
    pub(crate) tab_debounce_gen: u64,
    /// When a key last changed the tone, onto a tone with an answer too (`step_waits`).
    pub(crate) stepped_at: Option<Instant>,
    /// Generation counter for 250 ms idle-time speculative prefetch timers.
    pub(crate) prefetch_gen: u64,
    /// The text box the panel is for (none: the stand-in draft).
    pub captured: Option<crate::textbridge::Captured>,
    /// Its controls' hover and press, as they move.
    pub anim: Rc<std::cell::RefCell<crate::interact::Anim>>,
    /// How far across its window the drawing sits: moved when the window was kept on the screen.
    pub shift: f32,
    /// How far down its window the scene starts (`opening::Stand`).
    pub above: f32,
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
    /// The window this one has been asked to grow into (it grows for a long answer, never
    /// shrinks): drawn for once it's there.
    pub growing: Option<opening::Stand>,
    /// Whether an 8 Hz waiting tick is already scheduled (prevents 60 FPS spin while streaming).
    pub tick_scheduled: bool,
    /// Target `t` for a one-shot wake timer while the panel is folded waiting for `unfold_at`.
    pub(crate) unfold_timer_target: Option<f64>,
    /// Coalescing timestamp & flag so high-rate macOS streaming partials stay capped at <=60 Hz.
    pub(crate) last_partial_notify: Option<Instant>,
    pub(crate) partial_flush_scheduled: bool,
    /// Bloom-first hold & clause-burst reveal gate for Windows streaming.
    pub(crate) reveal: RevealGate,
    /// Waking footer clock and 150 ms exit-dissolve state (persists across cached-tone detours
    /// while the model is still waking, clears cleanly once ready/failed/closed).
    pub(crate) waking: WakingClock,
    /// Monotonic `(generation, next_beat_idx)` armed with an exact one-shot wake timer (`1, 2, 3,
    /// ...`) so 125 ms / 33 ms paced ticks never miss a beat swap or clear a newer timer.
    pub(crate) waking_beat_timer: Option<(u64, usize)>,
    pub(crate) waking_beat_gen: u64,
    /// Cached `(window.bounds(), origin, visible_frame)` so `room()` avoids 60fps `NSScreen` queries.
    pub cached_screen: Option<(Bounds<Pixels>, (f64, f64), [f64; 4])>,
    pub(crate) _watch_updates: Subscription,
    pub(crate) _watch_install: Subscription,
    /// Cold-wake latch sampled at keypress before `prewarm_for`; cleared on first output or finish.
    pub(crate) cold_wake: ColdWake,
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

/// Drops all remembered cross-panel answers (called when Keep answers ready leaves Recent ones).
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
    // Sealed on the test display it never plays by chance: two pictures of one moment have to agree.
    let roll = if crate::driven::on() { 1 } else { fastrand::u32(0..opening::ARRIVAL_NOW_AND_THEN) };
    opening::arrival_is_full(count, first_today, roll)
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

/// A key pressed in the open panel (tab, shift-tab, 1…5, return, escape, r: `panel_keys::named`), as
/// tests send it. False when there's no panel to take it, or no such key.
pub fn key(name: &str, cx: &mut App) -> bool {
    let (Some(h), Some(k)) = (open_panel(), crate::panel_keys::named(name)) else { return false };
    h.update(cx, |v, window, cx| v.press(Some(k), false, window, cx)).is_ok()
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
        if let Some(brain) = crate::brain::get(cx) {
            v.cold_wake = ColdWake::new(!engine_ready_for_chosen(&brain, cx));
            v.ask(0, false, cx);
        } else {
            v.bloomed = Some(opening::FULL.bloom);
        }
        v
    }

    /// Notices anything that takes the keyboard from the panel while it's open.
    pub(crate) fn watch_the_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keys_held.now(window.is_window_active(), false);
        cx.observe_window_activation(window, |v, window, _| {
            let before = v.keys_held.taken();
            v.keys_held.now(window.is_window_active(), v.went.is_some());
            if v.keys_held.taken() && !before {
                news("panel lost the keyboard");
            }
        })
        .detach();
    }

    fn new_blank(cx: &mut Context<Self>) -> OpeningView {
        crate::panel::scroll_from_the_top();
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
        // Changed in Settings while this is open: its keys are the new ones at once. Nothing else draws
        // a panel again, and Return went on pasting after Replace had been given another key.
        let settings = crate::app::settings_signal(cx);
        cx.observe(&settings, |v, _, cx| {
            v.panel.keys = Keymap::now();
            cx.notify();
        })
        .detach();
        OpeningView {
            start: Instant::now(),
            panel: model::Panel { keys: Keymap::now(), ..opening::panel_state() },
            went: None,
            due: None,
            results: HashMap::new(),
            modes: vec![crate::brain::Mode::fix()],
            copied_gen: 0,
            copying: None,
            typing: Typing::default(),
            answered: None,
            focus: cx.focus_handle(),
            keys_held: KeysHeld::default(),
            paper_h: Rc::new(Cell::new(173.0)),
            feed,
            in_flight: None,
            check_token: 0,
            tab_debounce_gen: 0,
            stepped_at: None,
            prefetch_gen: 0,
            captured: None,
            anim: Default::default(),
            shift: 0.0,
            above: 0.0,
            pressed: PRESSED.with(|p| p.take()),
            full: true,
            bloomed: None,
            readable: None,
            growing: None,
            tick_scheduled: false,
            unfold_timer_target: None,
            last_partial_notify: None,
            partial_flush_scheduled: false,
            reveal: RevealGate::new(cfg!(windows) && !crate::mock::on()),
            waking: WakingClock::default(),
            waking_beat_timer: None,
            waking_beat_gen: 0,
            cached_screen: None,
            _watch_updates: {
                let st = crate::update_watch::state(cx);
                cx.observe(&st, |_, _, cx| cx.notify())
            },
            _watch_install: {
                let st = crate::update_install::state(cx);
                cx.observe(&st, |_, _, cx| cx.notify())
            },
            cold_wake: ColdWake::default(),
        }
    }

    /// The panel for a text box that was read: its words, its app, the tone it starts on.
    #[allow(dead_code)]
    pub fn for_captured(captured: crate::textbridge::Captured, starting: usize, cx: &mut Context<Self>) -> OpeningView {
        let cold = crate::brain::get(cx).is_some_and(|b| !engine_ready_for_chosen(&b, cx));
        Self::for_captured_with_early(captured, starting, None, cold, cx)
    }

    /// Same as `for_captured`, attaching an in-flight `EarlyCheck` dispatched before OS window
    /// creation so LLM prefill overlaps GPUI window/swapchain startup. `cold_wake` is sampled at
    /// keypress before `prewarm_for`.
    pub fn for_captured_with_early(
        captured: crate::textbridge::Captured,
        starting: usize,
        early: Option<crate::brain::EarlyCheck>,
        cold_wake: bool,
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
        v.cold_wake = ColdWake::new(cold_wake);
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
        v.panel.phase = Phase::Failed(problem.into()); // told: brain_record::heard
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
        engine_ready_for_chosen(brain, cx)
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
            self.reveal.reset(now, self.panel.original.len());
            self.panel.phase = if self.cold_wake.check_preparing(ready_for_chosen) {
                Phase::Preparing
            } else {
                Phase::Generating(String::new())
            };
            if matches!(self.panel.phase, Phase::Preparing) {
                self.read_immediately();
            }
        } else {
            self.cold_wake.clear();
            self.reveal.attach_existing(partial.clone(), now);
            if self.bloomed.is_none() {
                self.read_now();
            }
            self.panel.phase = Phase::Generating(partial);
        }
    }

    /// Looks again at the held first words at `until` (`RevealGate::flush_hold`): shows them, or
    /// waits for the end of the hold when the answer is nearly written. One timer at a time; a new
    /// ask (`reveal.epoch`) leaves an old one with nothing to do.
    fn arm_reveal_timer(&mut self, until: f64, cx: &mut Context<Self>) {
        if self.reveal.timer_scheduled {
            return;
        }
        self.reveal.timer_scheduled = true;
        let expected_epoch = self.reveal.epoch;
        let wait = Duration::from_secs_f64((until - self.t()).max(0.01));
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
                match v.reveal.flush_hold(t_now, bloomed) {
                    RevealAction::Update(text) => {
                        if !text.is_empty() {
                            v.cold_wake.clear();
                        }
                        if v.bloomed.is_none() {
                            v.read_now();
                        }
                        v.panel.streaming_patch = false;
                        v.panel.phase = Phase::Generating(text);
                        cx.notify();
                        if let Some(at) = v.reveal.catch_up_at(bloomed) {
                            v.arm_reveal_timer(at, cx);
                        }
                    }
                    RevealAction::HoldUntil(again) => v.arm_reveal_timer(again, cx),
                    RevealAction::NoChange => {}
                }
            });
        })
        .detach();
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
                                v.cold_wake.clear();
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
                            // Stopped for a Quick Fix (or read ahead while one ran), and wanted: the
                            // panel goes on waiting and asks again, after each Quick Fix pressed, and
                            // once when it was anything else. One nobody is looking at is forgotten
                            // below, and asked for afresh when its tone is.
                            crate::brain::Event::Stopped(_)
                                if is_visible && (crate::flow::is_busy() || !v.in_flight.as_ref().is_some_and(|f| f.second_go)) =>
                            {
                                news("panel's check stopped: asking again");
                                if let Some(stopped) = v.in_flight.take() {
                                    v.ask_when_free(stopped, cx);
                                }
                            }
                            crate::brain::Event::Failed(p) | crate::brain::Event::Stopped(p) => {
                                v.cold_wake.clear();
                                let _ = v.in_flight.take();
                                if is_visible {
                                    v.reveal.clear_pending();
                                    v.panel.streaming_patch = false;
                                    v.panel.phase = Phase::Failed(p.into()); // told: brain_record::heard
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
                        if !p.is_empty() {
                            v.cold_wake.clear();
                        }
                        return;
                    }
                    notify = true;
                    let now = v.t();
                    let already_bloomed = v.bloomed.is_some();
                    match v.reveal.on_partial(p, now, already_bloomed, is_patch) {
                        RevealAction::HoldUntil(until) => {
                            notify = false;
                            v.arm_reveal_timer(until, cx);
                        }
                        RevealAction::Update(text) => {
                            let was_readable = v.readable.is_some();
                            if !text.is_empty() {
                                v.cold_wake.clear();
                                if v.bloomed.is_none() {
                                    // First revealed clause (or immediate on macOS/mock): open the
                                    // panel after `bud_moment` instead of waiting to UNFOLD_ANYWAY.
                                    v.read_now();
                                }
                            }
                            v.panel.streaming_patch = is_patch;
                            v.panel.phase = Phase::Generating(text);
                            if let Some(at) = v.reveal.catch_up_at(already_bloomed) {
                                v.arm_reveal_timer(at, cx);
                            }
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

    /// Asks again for the tone on screen, whose check was `stopped` for a newer one, as soon as no
    /// Quick Fix is running: the newest check stops the one before, so asked at once it would stop
    /// the Quick Fix the person has just pressed. Unless they've moved on by then.
    fn ask_when_free(&mut self, stopped: InFlightCheck, cx: &mut Context<Self>) {
        let (token, tone) = (self.check_token, self.panel.selected);
        cx.spawn(async move |this, cx| {
            loop {
                let busy = this.update(cx, |v, cx| {
                    if v.went.is_some() || v.check_token != token || v.panel.selected != tone || v.in_flight.is_some() {
                        return false;
                    }
                    if crate::flow::is_busy() {
                        return true;
                    }
                    v.ask(tone, stopped.retry, cx);
                    if let Some(f) = v.in_flight.as_mut() {
                        f.second_go = true;
                        f.prev_retry_text = stopped.prev_retry_text.clone();
                    }
                    cx.notify();
                    false
                });
                if !matches!(busy, Ok(true)) {
                    return;
                }
                cx.background_executor().timer(Duration::from_millis(50)).await;
            }
        })
        .detach();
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
                    retry: false,
                    prev_retry_text: None,
                    second_go: false,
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
        self.panel.copied = Copied::No;
        self.panel.retry_note = None;
        self.panel.picked = None;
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
            // told: brain::start, when the helper didn't
            self.panel.phase = Phase::Failed(model::Failure {
                note: "iris isn't running. reopen iris and try again.".into(),
                can_retry: false,
                report: false,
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

        self.reveal.reset(self.t(), self.panel.original.len());
        self.last_partial_notify = None;
        self.partial_flush_scheduled = false;
        self.panel.streaming_patch = false;
        self.panel.phase = if self.cold_wake.check_preparing(ready_for_chosen) {
            Phase::Preparing
        } else {
            Phase::Generating(String::new())
        };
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
            retry,
            prev_retry_text,
            second_go: false,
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
        self.pick_with_debounce(tone, None, cx);
    }

    /// `key_held`: none for a click or a number key, which are always asked for at once; for a key
    /// that steps from tone to tone, whether it was already down.
    fn pick_with_debounce(&mut self, tone: usize, key_held: Option<bool>, cx: &mut Context<Self>) {
        if !self.open() || tone >= self.panel.tones.len().max(1) || (tone == self.panel.selected && self.due.is_none()) {
            return;
        }
        let waits = key_held.is_some_and(|held| {
            let now = cx.background_executor().now();
            let since_last = self.stepped_at.replace(now).map(|at| now.saturating_duration_since(at));
            let writing = self.in_flight.as_ref().is_some_and(|f| !f.is_prefetch);
            step_waits(held, since_last, writing, crate::flow::is_busy())
        });
        self.panel.selected = tone;
        self.panel.picked = None;
        self.tab_debounce_gen = self.tab_debounce_gen.wrapping_add(1);
        self.prefetch_gen = self.prefetch_gen.wrapping_add(1);
        if let Some(brain) = crate::brain::get(cx) {
            let mode = self.modes.get(tone).cloned().unwrap_or_else(crate::brain::Mode::fix);
            let (_, _, cached) = self.lookup_cached(&mode, cx);
            let decision = plan_tone_switch(
                cached.is_some(),
                self.in_flight.as_ref().map(|f| f.mode_id.as_str()),
                &mode.id,
                waits,
            );
            match decision {
                ToneSwitchDecision::UseCached | ToneSwitchDecision::PromoteInFlight | ToneSwitchDecision::ImmediateDispatch => {
                    self.ask(tone, false, cx);
                }
                ToneSwitchDecision::DebounceDispatch => {
                    // Keyboard Tab/arrow onto an uncached tone: show waiting state immediately
                    // while delaying cancellation of prior work & new check dispatch by 150 ms so
                    // multi-Tab jumps never waste LLM calls or destroy in-flight work.
                    self.panel.copied = Copied::No;
                    self.panel.retry_note = None;
                    self.panel.streaming_patch = false;
                    // The held-back words (Windows) are the tone's just left: never under this one.
                    self.reveal.clear_pending();
                    let ready = self.engine_ready_for_chosen(&brain, cx);
                    self.panel.phase = if self.cold_wake.check_preparing(ready) {
                        Phase::Preparing
                    } else {
                        Phase::Generating(String::new())
                    };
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
        if replaced && let Some(copy) = self.copying.take() {
            copy.quiet.set(true);
        }
        // Clear the active-panel slot as soon as closing starts so a quick follow-up ⌃⌥G
        // opens a fresh panel instead of trying to dismiss this wilting window.
        if open_panel().is_some_and(|h| h.window_id() == window.window_handle().window_id()) {
            set_open_panel(None);
        }
        self.tab_debounce_gen = self.tab_debounce_gen.wrapping_add(1);
        self.prefetch_gen = self.prefetch_gen.wrapping_add(1);
        self.cancel_in_flight();
        if replaced
            && let (Some(captured), Some(text)) = (self.captured.clone(), self.panel.text())
        {
            // The text as it's shown, the fixes turned off left out of it.
            let (text, kept) = (text.into_owned(), self.panel.kept_words());
            crate::flow::replace_and_say(captured, text, self.panel.keep(), kept, crate::flow::Said::Replaced { keys_taken: self.keys_held.taken() }, cx);
        }
        news(if replaced { "panel replaced" } else { "panel put away" });
        // Replaced: the paste's keys must reach the app, not the panel (`close(immediately:)`).
        // Swift's panel leaves at once and its bud wilts in a window of its own; GPUI draws both
        // in one window, so that window lets go of the keyboard instead (taken off screen and
        // straight back, without it) and the flower wilts on in it.
        if replaced {
            crate::give_up_keys(window);
        } else {
            // Put away: once the key that did it is up, or a held Esc or Return would go on
            // repeating into the app. Looked up, since macOS never tells this panel of a key-up.
            #[cfg(windows)]
            let captured = self.captured.clone();
            let button = self.panel.keys.key(Does::Replace).and_then(crate::hotkey::key_number);
            cx.spawn_in(window, async move |_, cx| {
                while crate::textbridge::closing_key_down(button) {
                    cx.background_executor().timer(Duration::from_millis(8)).await;
                }
                let handed = cx.update(|window, _| crate::hand_back_keys(window)).unwrap_or(false);
                // The Alt in the shortcut can leave the app's menu bar with the keyboard.
                #[cfg(windows)]
                if handed && let Some(captured) = captured {
                    cx.background_executor().spawn(async move { crate::textbridge::leave_menu(&captured) }).await;
                }
                #[cfg(not(windows))]
                let _ = handed;
            })
            .detach();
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
            model::Action::Done => {
                let kept = self.panel.kept_words();
                let frame = self.captured.as_ref().and_then(|c| c.field_frame);
                self.go(false, window, cx);
                // Nothing is said when every fix was turned off, so the question can come at once.
                crate::learn_words::offer(kept, frame, false, cx);
            }
            model::Action::Copy => {
                self.copy_out(true, window, cx);
            }
            model::Action::TryAgain => {
                let tone = self.panel.selected;
                self.ask(tone, true, cx);
                cx.notify();
            }
            model::Action::Report => {
                self.go(false, window, cx);
                crate::live_settings::report(cx);
            }
            _ => {}
        }
    }

    /// The Copy key (`PanelModel.copy`): the answer on the clipboard, "copied" in the footer for a moment.
    fn copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.went.is_some() || !self.open() {
            return;
        }
        self.copy_out(false, window, cx);
    }

    /// The answer onto the clipboard, and what's said once it's known whether it got there. `leaves`: the
    /// footer's button, with which the panel goes. It stays until the answer is safe: when the copy
    /// fails, the panel is the only place it still is.
    fn copy_out(&mut self, leaves: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = self.panel.text().map(|t| t.into_owned()) else { return };
        if let Some(under_way) = &self.copying {
            // The same words are on their way already: pressing again is still one Copy.
            if under_way.words == text {
                under_way.leaves.set(under_way.leaves.get() || leaves);
                return;
            }
            under_way.quiet.set(true);
        }
        // What was said about the last Copy stays until this one has something to say.
        self.copied_gen = self.copied_gen.wrapping_add(1);
        let copy = Rc::new(Copying { words: text.clone(), leaves: Cell::new(leaves), quiet: Cell::new(false), picked: self.panel.picked });
        self.copying = Some(copy.clone());
        let (view, window) = (cx.weak_entity(), window.window_handle());
        let frame = self.captured.as_ref().and_then(|c| c.field_frame);
        let done = copy.clone();
        put_on_clipboard_then(text, cx, move |landed, cx| {
            if done.quiet.get() {
                return;
            }
            // The panel may be gone by now, or be about something else.
            let here = window.update(cx, |_, window, cx| {
                view.update(cx, |v, cx| v.copy_went(landed.is_ok(), &done, window, cx)).unwrap_or(false)
            });
            if !here.unwrap_or(false) {
                let m = landed.map_or_else(crate::toast::Message::not_copied, |()| crate::toast::Message::copied());
                crate::notes_live::show(m, None, frame, cx);
            }
        });
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(COPY_BLINK).await;
            let _ = this.update(cx, |v, cx| {
                let still = v.went.is_none() && v.copying.as_ref().is_some_and(|c| Rc::ptr_eq(c, &copy));
                // Not over another tone's words, nor over the hint for a fix gone to since.
                if still && v.panel.picked == copy.picked && v.panel.text().as_deref() == Some(&*copy.words) {
                    news("panel copying");
                    v.panel.copied = Copied::Going;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Says how the copy went, in the panel. False when it's no longer there to say it.
    fn copy_went(&mut self, landed: bool, copy: &Copying, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // It's over, whatever is said about it: its own timer has no "copying…" left to say.
        self.copying = None;
        self.copied_gen = self.copied_gen.wrapping_add(1);
        if self.went.is_some() {
            return false;
        }
        news(if landed { "panel copied" } else { "panel copy failed" });
        let same = self.panel.text().as_deref() == Some(&*copy.words);
        // With another tone picked meanwhile the panel stays.
        if landed && copy.leaves.get() && same {
            let kept = self.panel.kept_words();
            let frame = self.captured.as_ref().and_then(|c| c.field_frame);
            self.go(false, window, cx);
            crate::notes_live::show(crate::toast::Message::copied(), None, frame, cx);
            crate::learn_words::offer(kept, frame, true, cx);
            return true;
        }
        self.panel.copied = Copied::ended(landed, same);
        cx.notify();
        let gen_id = self.copied_gen;
        let stays = if landed { 1.2 } else { 6.0 };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs_f64(stays)).await;
            let _ = this.update(cx, |v, cx| {
                if v.copied_gen == gen_id {
                    v.panel.copied = Copied::No;
                    cx.notify();
                }
            });
        })
        .detach();
        true
    }

    /// Turns fix `i` off, or on again: its mark clicked, or Space on it.
    fn toggle_fix(&mut self, i: usize, cx: &mut Context<Self>) {
        if self.went.is_some() || !self.open() || !crate::panel::undoable(&self.panel) {
            return;
        }
        if let Some(off) = self.panel.toggle(i) {
            news(&format!("fix {} {}", i + 1, if off { "off" } else { "on" }));
            cx.notify();
        }
    }

    /// ↓ and ↑: to the next fix in view or the one before, else a line up or down a long answer,
    /// which brings the next one into view.
    fn step(&mut self, down: bool, cx: &mut Context<Self>) {
        match crate::panel::step_fix(&self.panel, down) {
            Some(to) => {
                if self.panel.picked != to {
                    // The keyboard's hint takes the note's place.
                    self.panel.copied = Copied::No;
                    self.panel.retry_note = None;
                    self.panel.picked = to;
                    news(&to.map_or("no fix picked".into(), |i| format!("fix {} picked", i + 1)));
                }
            }
            None => crate::panel::scroll_answer(&self.panel, if down { 22.0 } else { -22.0 }),
        }
        cx.notify();
    }

    /// A key pressed in the panel, `held` when it's one that was already down. None for a key Iris has no
    /// name for. True when it's one of the panel's (`panel_keys`), also when it was held back because
    /// someone may still be typing.
    pub fn press(&mut self, k: Option<KeyCombo>, held: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.went.is_some() {
            return false;
        }
        let does = k.and_then(|k| crate::panel::does(&self.panel, k));
        let now = |at: Instant| at.saturating_duration_since(self.start).as_secs_f64();
        let (at, answered) = (now(Instant::now()), self.answered.map(now));
        if !self.typing.lets(k, does.map(|(action, _)| action), held, at, answered) {
            return k.is_some_and(|k| self.panel.keys.find(k).is_some());
        }
        if let Some((action, tone)) = does {
            self.act(action, tone, held, window, cx);
        }
        true
    }

    /// What each key does (`PanelController.handle`). `tone`: which one, for a number. `held`: the key
    /// was already down.
    fn act(&mut self, action: Does, tone: Option<usize>, held: bool, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.panel.tones.len().max(1);
        match action {
            Does::Replace => self.accept(window, cx),
            Does::NextTone => self.pick_with_debounce((self.panel.selected + 1) % n, Some(held), cx),
            Does::PreviousTone => self.pick_with_debounce((self.panel.selected + n - 1) % n, Some(held), cx),
            Does::NextFix => self.step(true, cx),
            Does::PreviousFix => self.step(false, cx),
            Does::UndoFix => {
                if let Some(i) = self.panel.picked {
                    self.toggle_fix(i, cx);
                }
            }
            Does::Copy => self.copy(window, cx),
            Does::TryAgain => {
                if self.open() {
                    let tone = self.panel.selected;
                    self.ask(tone, true, cx);
                    cx.notify();
                }
            }
            Does::JumpToTone => {
                if let Some(tone) = tone.filter(|t| *t < n) {
                    self.pick(tone, cx);
                }
            }
            Does::Close => self.go(false, window, cx),
        }
    }

    /// Puts it away, as Esc does. False when it's already on its way out.
    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let here = self.went.is_none();
        self.go(false, window, cx);
        here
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
        // Turned off in Settings while the keyboard was on a change: Space does nothing there now.
        if !crate::panel::undoable(&self.panel) {
            self.panel.picked = None;
        }
        self.panel.keys = Keymap::now();
        self.answered = match self.panel.phase {
            Phase::Done(_) | Phase::Failed(_) if self.open() => self.answered.or(Some(Instant::now())),
            _ => None,
        };
        let t = self.t();
        let script = self.script();
        let scale = window.scale_factor();
        let unfold_t = opening::unfold_at(&script);
        let reduce = crate::live_slip::reduce_motion();
        let quiet = reduce || crate::app::with_settings(|s| s.light_mode_active());
        let working = matches!(self.panel.phase, Phase::Preparing | Phase::Generating(_));
        let slow = crate::parts::slow().max(1e-3);
        // Hold the waking note's clock until the downward unrolling paper reveals the footer
        // (`~180 ms`), so the 3-pass Sky Brush paint-in plays right as the eye meets the footer
        // and ultra-short wakes never flash a half-painted note.
        let footer_visible = quiet || t >= unfold_t + 0.18;
        let engine_ready = crate::brain::get(cx)
            .is_some_and(|b| self.cold_wake.is_warm(self.engine_ready_for_chosen(&b, cx)));
        let note_is_waking = self.panel.footer().note == crate::model::Note::Waking;
        self.waking.loading = crate::brain::get(cx).and_then(|b| b.read(cx).loading_for());
        let (preparing_elapsed, waking_exit) = self.waking.step(
            Instant::now(),
            &self.panel.phase,
            note_is_waking,
            footer_visible,
            engine_ready,
            self.went.is_some(),
            slow,
        );
        if !note_is_waking || self.went.is_some() {
            self.waking_beat_timer = None;
        }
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
        let fix_fn = {
            let e = entity.clone();
            move |i: usize| -> crate::interact::Act {
                let e = e.clone();
                crate::interact::act(move |_, cx| {
                    e.update(cx, |v, cx| {
                        // The pointer has it now, not the keyboard.
                        v.panel.picked = None;
                        v.toggle_fix(i, cx);
                    })
                })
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
        let look = crate::panel::Look { scale, icon: &crate::app_icon, pick: Some(&pick_fn), fix: Some(&fix_fn), act: Some(act), update_strip, preparing_elapsed, late_from: self.waking.late_from, waking_exit };
        let body = crate::interact::build(&self.anim, reduce, window, cx, || {
            opening::scene(t, &script, &self.panel, &look, self.paper_h.get(), self.paper_h.clone(), rig.as_ref())
        });

        // Drive only genuine panel spring transitions (`actively_unrolling`, fold-away) at display
        // refresh rate. Flower frames are wake-driven by `RigFeed` (capped <=60 Hz during active
        // transitions and 8/30 Hz while waiting), and still-frame completion wakes once via `RigFeed`
        // — never spinning 120 Hz RAF waiting for a background worker or while folded.
        let folded_waiting = !script.replace.is_finite() && t < unfold_t;
        let actively_unrolling = !script.replace.is_finite() && t >= unfold_t && t < unfold_t + 0.75;
        let folding_away = self.went.is_some_and(|(at, replaced)| !replaced && t < at + 0.25);
        let waking_max_w = crate::panel::beside_working(133.0).1;
        let waking_transition = self.went.is_none()
            && ((footer_visible && preparing_elapsed.is_some_and(|pt| crate::loading_note::transition_active_for(pt, quiet, waking_max_w)))
                || waking_exit.is_some());
        // Schedule an exact one-shot wake right at the next waking beat boundary (`2.25 / 4.50 /
        // 6.75 / 9.00 s ...`) even when `has_pulse_timer()` is active, so 125 ms / 33 ms paced
        // ticks never land late and turn beat handoffs into hard cuts.
        if self.went.is_none()
            && footer_visible
            && note_is_waking
            && let Some(pt) = preparing_elapsed
            && let Some((next_beat, rem)) = crate::loading_note::time_until_next_beat_for(pt, quiet, waking_max_w, self.waking.late_from)
        {
            if !matches!(self.waking_beat_timer, Some((_, b)) if b == next_beat) {
                self.waking_beat_gen = self.waking_beat_gen.wrapping_add(1);
                let token = (self.waking_beat_gen, next_beat);
                self.waking_beat_timer = Some(token);
                let wait = Duration::from_secs_f32((rem * slow + 0.004).max(0.004));
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(wait).await;
                    let _ = this.update(cx, |v, cx| {
                        if v.waking_beat_timer == Some(token) {
                            v.waking_beat_timer = None;
                            if v.panel.footer().note == crate::model::Note::Waking && v.went.is_none() {
                                cx.notify();
                            }
                        }
                    });
                })
                .detach();
            }
        }
        if actively_unrolling || folding_away || waking_transition {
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
        let waking_tick = matches!(self.panel.phase, Phase::Preparing) && crate::loading_note::needs_waiting_tick(quiet);
        if !actively_unrolling
            && !folding_away
            && !waking_transition
            && (show_flower || waking_tick)
            && working
            && !quiet
            && self.went.is_none()
            && (!show_flower || !opening::rig_active(t, &script))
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
                // Handled: said so, or GPUI hands the same press on by its other routes (macOS
                // delivers a key more than one way) and it counts two or three times.
                if v.press(crate::hotkey::pressed(e), crate::hotkey::still_held(e), window, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(div().relative().left(px(self.shift)).child(body))
            .child(done)
    }
}

impl OpeningView {
    /// The room this window gives the paper, read from its size now (so the drawing always
    /// matches the window it's in), and, when the answer is about to outgrow it, a taller window
    /// (`Stand::grown_for`), once per need.
    fn room(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = window.bounds();
        let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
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
        // Grown as asked (to the nearest pixel): from this frame on the scene starts further down.
        if let Some(g) = self.growing.take_if(|g| h >= g.h - 1.5) {
            self.above = g.above;
        }
        let stand = opening::Stand { y: oy, h, above: self.above };
        crate::panel::set_width(crate::panel::width_for_screen(vw));
        crate::opening::set_show_flower(vw >= 740.0);
        crate::panel::set_max_body(crate::panel::max_body(vh));
        opening::set_room(stand.room(vy, vh));
        if self.went.is_some() || self.growing.is_some() {
            return;
        }
        let chrome = self.anim.borrow().panel_chrome_h.unwrap_or(crate::panel::CHROME);
        let paper = chrome + crate::panel::body_height(&self.panel);
        if stand.grown_for(paper, vy, vh).is_none() {
            return;
        }
        // Once a streamed answer outgrows the initial window, grow directly to the screen-capped
        // maximum paper height in ONE OS window resize instead of resizing every 2 lines.
        let max_paper = chrome + crate::panel::max_body(vh);
        let Some(want) = stand.grown_for(max_paper.max(paper), vy, vh) else { return };
        self.growing = Some(want);
        let up = want.above - stand.above;
        let down = want.h - stand.h - up;
        news(&format!("panel window grows {up:.0} up, {down:.0} down"));
        crate::grow_window(window, up as f64, down as f64, cx);
    }
}

/// The person's clipboard gets `text` (`TextBridge.copyToClipboard`); under test a clipboard of
/// the test's own, never the Mac's.
///
/// Never on the main thread: when the app that last filled the clipboard has stopped answering, Windows
/// waits about 5 seconds for it, and Iris's own windows stood dead that long. `then` hears whether the
/// words are really there; that they aren't is in the record by then. One at a time, and in turn with a Replace (`paste::in_turn`).
pub fn put_on_clipboard_then(text: String, cx: &mut App, then: impl FnOnce(Result<(), crate::record::Told>, &mut App) + 'static) {
    crate::paste::in_turn(cx, move |cx| {
        let test = crate::textbridge::under_test();
        let fails = COPY_FAILS.with(|f| f.get());
        cx.spawn(async move |cx| {
            while COPY_HELD.with(|h| h.get()) {
                cx.background_executor().timer(Duration::from_millis(50)).await;
            }
            let landed = if !test {
                cx.background_executor().spawn(async move { crate::textbridge::put_on_clipboard(&text, false).is_some() }).await
            } else {
                if !fails {
                    crate::text_field::set_test_clipboard(&text);
                }
                !fails
            };
            let _ = cx.update(|cx| {
                then(if landed { Ok(()) } else { Err(crate::record::told(crate::record::Line::NotCopied)) }, cx);
                crate::paste::done(cx);
            });
        })
        .detach();
    });
}

/// A Copy under way. Its job may outlive the panel it was pressed in.
pub(crate) struct Copying {
    words: String,
    /// Whether the panel goes once it has landed.
    leaves: Cell<bool>,
    /// Something pressed since says how it went: a Copy of other words, or a Replace.
    quiet: Cell<bool>,
    /// The fix the keyboard was on when it was pressed.
    picked: Option<usize>,
}

/// How long a Copy may take before the panel says it's still at it.
const COPY_BLINK: Duration = Duration::from_millis(250);

thread_local! {
    /// Under test: whether a copy is held up, and whether it fails (`pretend copy-held|copy-fails|copy-off`).
    static COPY_HELD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static COPY_FAILS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `pretend copy-held`: the app that last filled the clipboard has stopped answering, so a copy waits,
/// till `copy-off` lets it land. `copy-fails`: it never lands. `copy-off`: as ever.
pub fn pretend_copy(what: &str) -> bool {
    let (held, fails) = match what {
        "copy-held" => (true, false),
        "copy-fails" => (false, true),
        "copy-off" => (false, false),
        _ => return false,
    };
    COPY_HELD.with(|h| h.set(held));
    COPY_FAILS.with(|f| f.set(fails));
    true
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{
        AnswerMemo, ColdWake, INITIAL_BLOOM_HOLD_SECS, INITIAL_FIRST_WORDS_SECS, KeysHeld, MEMO_LIMIT, MEMO_LIMIT_LIGHT, NEARLY_DONE_BYTES,
        RevealAction, RevealGate, TAB_FIRST_WORDS_SECS, TAB_SWITCH_HOLD_SECS, ToneSwitchDecision, WakingClock, memo_key, memo_limit,
        next_prefetch_target, plan_tone_switch, step_waits,
    };
    use crate::brain::Mode;
    use crate::model::{Answer, Phase, TIMED_OUT};

    #[test]
    fn only_something_else_taking_the_keyboard_counts_as_taken() {
        let after = |looks: &[(bool, bool)]| {
            let mut keys = KeysHeld::default();
            looks.iter().for_each(|&(has, leaving)| keys.now(has, leaving));
            keys.taken()
        };
        // An ordinary Replace: it comes a moment after the window, and the panel lets go of it itself.
        assert!(!after(&[(false, false), (true, false), (false, true)]));
        // Never had it at all, as under test.
        assert!(!after(&[(false, false), (false, false)]));
        // Spotlight, and the click that brings it back to the panel.
        assert!(after(&[(false, false), (true, false), (false, false)]));
        assert!(after(&[(true, false), (false, false), (true, false), (false, true)]));
    }

    #[test]
    fn reveal_gate_disabled_passes_every_partial_immediately() {
        let mut gate = RevealGate::new(false);
        gate.reset(0.0, 400);
        assert_eq!(gate.on_partial("Hey".into(), 0.05, false, false), RevealAction::Update("Hey".into()));
        assert_eq!(gate.on_partial("Hey,".into(), 0.07, false, false), RevealAction::Update("Hey,".into()));
    }

    #[test]
    fn reveal_gate_holds_a_nearly_written_answer_behind_bud_then_flushes_clean_clause() {
        let mut gate = RevealGate::new(true);
        // A draft about as long as its answer: nearly written from the first words on.
        gate.reset(0.10, 67);
        // Before the first words may show: never snaps the panel open on token #1.
        assert_eq!(
            gate.on_partial("Hey".into(), 0.25, false, false),
            RevealAction::HoldUntil(0.10 + INITIAL_FIRST_WORDS_SECS)
        );
        // The timer fires: the finish is moments away, so the bud keeps the rest of the hold.
        assert_eq!(gate.flush_hold(0.50, false), RevealAction::HoldUntil(0.10 + INITIAL_BLOOM_HOLD_SECS));
        // More tokens arrive while still inside hold.
        assert_eq!(
            gate.on_partial("Hey, I checked the PR and it looks good. Just one".into(), 0.70, false, false),
            RevealAction::HoldUntil(0.10 + INITIAL_BLOOM_HOLD_SECS)
        );
        // When the hold window elapses, flush commits up to the clean sentence boundary (never mid-clause).
        assert_eq!(
            gate.flush_hold(0.95, false),
            RevealAction::Update("Hey, I checked the PR and it looks good.".into())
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
    fn reveal_gate_shows_a_long_answers_first_words_early() {
        // A 600-byte draft on a slow PC: the answer has a long way to go, so its first whole
        // words show at 0.30 s instead of sitting out the 0.80 s hold.
        let mut gate = RevealGate::new(true);
        gate.reset(0.0, 600);
        assert_eq!(
            gate.on_partial("Hey, I che".into(), 0.22, false, false),
            RevealAction::HoldUntil(INITIAL_FIRST_WORDS_SECS)
        );
        assert_eq!(gate.flush_hold(0.30, false), RevealAction::Update("Hey, I".into()));
        // Words went out early, so the end of the hold is still owed a look.
        assert_eq!(gate.catch_up_at(false), Some(INITIAL_BLOOM_HOLD_SECS));
        // Between words the pace is calm: a few more letters don't repaint.
        assert_eq!(
            gate.on_partial("Hey, I checked the PR and".into(), 0.50, false, false),
            RevealAction::HoldUntil(INITIAL_BLOOM_HOLD_SECS)
        );
        assert_eq!(gate.flush_hold(0.60, false), RevealAction::HoldUntil(INITIAL_BLOOM_HOLD_SECS));
        // At the end of the hold the panel shows what an answer held all along would show there,
        // never less for having started early.
        assert_eq!(
            gate.on_partial("Hey, I checked the PR and it looks fi".into(), 0.62, false, false),
            RevealAction::HoldUntil(INITIAL_BLOOM_HOLD_SECS)
        );
        assert_eq!(gate.flush_hold(0.80, false), RevealAction::Update("Hey, I checked the PR and it looks".into()));
        let mut held = RevealGate::new(true);
        held.reset(0.0, 0);
        let _ = held.on_partial("Hey, I checked the PR and it looks fi".into(), 0.78, false, false);
        assert_eq!(held.flush_hold(0.80, false), RevealAction::Update("Hey, I checked the PR and it looks".into()));
        // Once caught up, a stale timer has nothing to do.
        assert_eq!(gate.catch_up_at(false), None);
        assert_eq!(gate.flush_hold(0.90, false), RevealAction::NoChange);

        // No whole word by 0.30 s: wait, and the next partial with one shows it at once.
        let mut gate = RevealGate::new(true);
        gate.reset(0.0, 600);
        assert_eq!(gate.on_partial("Unfortun".into(), 0.28, false, false), RevealAction::HoldUntil(INITIAL_FIRST_WORDS_SECS));
        assert_eq!(gate.flush_hold(0.30, false), RevealAction::HoldUntil(INITIAL_BLOOM_HOLD_SECS));
        assert_eq!(
            gate.on_partial("Unfortunately the".into(), 0.41, false, false),
            RevealAction::Update("Unfortunately".into())
        );

        // A first partial that only arrives after 0.30 s (a slow read of the draft) shows at once.
        let mut gate = RevealGate::new(true);
        gate.reset(0.0, 600);
        assert_eq!(gate.on_partial("Hey, I che".into(), 0.55, false, false), RevealAction::Update("Hey, I".into()));
        // The catch-up never takes words back: with nothing new to show it leaves the panel alone,
        // and the next words are paced from the end of the hold, as a whole hold's would be.
        assert_eq!(gate.flush_hold(0.80, false), RevealAction::NoChange);
        assert_eq!(gate.on_partial("Hey, I checked the".into(), 0.95, false, false), RevealAction::NoChange);
        assert_eq!(gate.on_partial("Hey, I checked the".into(), 1.16, false, false), RevealAction::Update("Hey, I checked".into()));

        // The first piece arrives after 0.30 s and is a word still being written ("Hi", no space
        // yet): the end of the hold still shows it, exactly when the whole hold used to.
        let mut gate = RevealGate::new(true);
        gate.reset(0.0, 600);
        assert_eq!(
            gate.on_partial("Unfortun".into(), 0.55, false, false),
            RevealAction::HoldUntil(INITIAL_BLOOM_HOLD_SECS)
        );
        assert_eq!(gate.flush_hold(0.80, false), RevealAction::Update("Unfortun".into()));
        // ...and a word that completes before then shows at once.
        let mut gate = RevealGate::new(true);
        gate.reset(0.0, 600);
        let _ = gate.on_partial("Hi".into(), 0.55, false, false);
        assert_eq!(gate.on_partial("Hi team".into(), 0.66, false, false), RevealAction::Update("Hi".into()));
        assert_eq!(gate.catch_up_at(false), Some(INITIAL_BLOOM_HOLD_SECS));

        // First words at or after the end of the hold owe no catch-up.
        let mut gate = RevealGate::new(true);
        gate.reset(0.0, 600);
        assert_eq!(gate.on_partial("Hey, I che".into(), 0.90, false, false), RevealAction::Update("Hey, I".into()));
        assert_eq!(gate.catch_up_at(false), None);

        // A slow PC's first piece lands after the hold with its word still being written: it
        // shows at once instead of waiting a token more, for a long draft and a short one alike.
        for draft in [600, 20] {
            let mut gate = RevealGate::new(true);
            gate.reset(0.0, draft);
            assert_eq!(gate.on_partial("Hi".into(), 0.95, false, false), RevealAction::Update("Hi".into()));
            assert_eq!(gate.catch_up_at(false), None);
            assert_eq!(gate.on_partial("Hi team, I".into(), 1.05, false, false), RevealAction::Update("Hi team,".into()));
        }

        // A timer that fires a hair early looks again instead of dropping the words.
        let mut gate = RevealGate::new(true);
        gate.reset(0.0, 600);
        let _ = gate.on_partial("Hey, I che".into(), 0.10, false, false);
        assert_eq!(gate.flush_hold(0.20, false), RevealAction::HoldUntil(INITIAL_FIRST_WORDS_SECS));

        // The stream never gets to a word boundary: the end of the hold shows what there is.
        let mut gate = RevealGate::new(true);
        gate.reset(0.0, 600);
        let _ = gate.on_partial("Unfortun".into(), 0.28, false, false);
        assert_eq!(gate.flush_hold(0.80, false), RevealAction::Update("Unfortun".into()));
    }

    /// Plays a stream through the gate as the panel does (partials, and the timers the gate asks
    /// for), and returns what the panel shows after each event, with the time.
    fn play_reveal(expected_len: usize, stream: &[(f64, &str)]) -> (Vec<(f64, String)>, RevealGate) {
        fn fire(gate: &mut RevealGate, timer: &mut Option<f64>, before: f64, showing: &mut String, out: &mut Vec<(f64, String)>) {
            while let Some(at) = *timer {
                if at > before {
                    break;
                }
                *timer = None;
                match gate.flush_hold(at, false) {
                    RevealAction::Update(text) => {
                        *showing = text;
                        *timer = gate.catch_up_at(false);
                    }
                    RevealAction::HoldUntil(again) => *timer = Some(again),
                    RevealAction::NoChange => {}
                }
                out.push((at, showing.clone()));
            }
        }
        let mut gate = RevealGate::new(true);
        gate.reset(0.0, expected_len);
        let (mut timer, mut showing, mut out) = (None, String::new(), Vec::new());
        for &(t, raw) in stream {
            fire(&mut gate, &mut timer, t, &mut showing, &mut out);
            match gate.on_partial(raw.into(), t, false, false) {
                RevealAction::Update(text) => {
                    showing = text;
                    if let Some(at) = gate.catch_up_at(false) {
                        timer.get_or_insert(at);
                    }
                }
                RevealAction::HoldUntil(until) => {
                    timer.get_or_insert(until);
                }
                RevealAction::NoChange => {}
            }
            out.push((t, showing.clone()));
        }
        fire(&mut gate, &mut timer, f64::MAX, &mut showing, &mut out);
        (out, gate)
    }

    /// The panel with early words is never behind the panel without them (every answer sitting
    /// out the whole hold, as a draft of unknown length still does: its `shown` is that panel),
    /// and once the hold is over the two gates are in step, pace included.
    fn assert_never_behind_the_whole_hold(name: &str, stream: &[(f64, &str)]) {
        let (early, early_gate) = play_reveal(600, stream);
        let (_, held_gate) = play_reveal(0, stream);
        for (t, showing) in &early {
            // The held panel at this moment: replay it up to here.
            let mut held = RevealGate::new(true);
            held.reset(0.0, 0);
            let mut timer: Option<f64> = None;
            for &(at, raw) in stream.iter().filter(|(at, _)| at <= t) {
                if let Some(due) = timer.filter(|due| *due <= at) {
                    let _ = held.flush_hold(due, false);
                    timer = None;
                }
                if let RevealAction::HoldUntil(until) = held.on_partial(raw.into(), at, false, false) {
                    timer.get_or_insert(until);
                }
            }
            if let Some(due) = timer.filter(|due| due <= t) {
                let _ = held.flush_hold(due, false);
            }
            assert!(
                showing.len() >= held.shown.len() && showing.starts_with(&held.shown),
                "{name} at {t}: early shows {showing:?}, the whole hold shows {:?}",
                held.shown
            );
        }
        assert_eq!(early_gate.shown, held_gate.shown, "{name}: in step at the end");
        assert_eq!(early_gate.last_commit_t, held_gate.last_commit_t, "{name}: same pace at the end");
        for pair in early.windows(2) {
            assert!(pair[1].1.starts_with(&pair[0].1), "{name}: words are never taken back: {pair:?}");
        }
    }

    #[test]
    fn reveal_gate_showing_early_never_shows_less_than_the_whole_hold() {
        const FULL: &str = "Hi team, I have checked PR 40 and it looks fine, but we should wait for tomorrow.";
        // A slow PC, as traced in the 2-core Windows VM: the first piece lands after the hold.
        let slow = [(1.009, 2), (1.100, 8), (1.222, 23), (1.437, 26), (1.699, 48), (1.960, 81)];
        // A quicker one: the first pieces land inside the hold, some mid-word.
        let quick = [(0.22, 2), (0.34, 8), (0.41, 12), (0.52, 23), (0.63, 26), (0.74, 37), (0.86, 48), (1.02, 60), (1.20, 81)];
        // The stream stalls on a part-word across the end of the hold.
        let stall = [(0.55, 1), (0.70, 2), (1.30, 12), (1.70, 48), (2.10, 81)];
        for (name, pieces) in [("slow", &slow[..]), ("quick", &quick[..]), ("stall", &stall[..])] {
            let stream: Vec<(f64, &str)> = pieces.iter().map(|&(t, len)| (t, &FULL[..len])).collect();
            assert_never_behind_the_whole_hold(name, &stream);
            let (early, _) = play_reveal(600, &stream);
            assert_eq!(early.last().map(|(_, s)| s.as_str()), Some(FULL), "{name}: the whole answer shows");
        }
        // The slow PC's panel opens on the first piece, a token before the whole hold's would,
        // and the words after it land when they always did.
        let stream: Vec<(f64, &str)> = slow.iter().map(|&(t, len)| (t, &FULL[..len])).collect();
        let (early, _) = play_reveal(600, &stream);
        assert_eq!(early[0], (1.009, "Hi".to_string()));
        assert_eq!(early[4], (1.699, FULL[..42].to_string()));
        // The quick one shows words while the whole hold shows none.
        let stream: Vec<(f64, &str)> = quick.iter().map(|&(t, len)| (t, &FULL[..len])).collect();
        let (early, _) = play_reveal(600, &stream);
        assert_eq!(early.iter().find(|(_, s)| !s.is_empty()).map(|(t, s)| (*t, s.as_str())), Some((0.34, "Hi")));

        // And for streams nobody thought of: pieces of any size at any pace, from any start.
        const LONG: &str = "Hi team, I have checked PR 40 and it looks fine, but we should wait for tomorrow. \
            The release branch is still frozen; nobody from QA has signed off yet. Can you ping me when it is done? \
            Thanks, and sorry for the delay - it was a long week.";
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut next = |below: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % below
        };
        for round in 0..400 {
            let (mut t, mut len, mut stream) = (0.02 + next(120) as f64 / 100.0, 0usize, Vec::new());
            let (most, pause) = (1 + next(18) as usize, 2 + next(30));
            while len < LONG.len() {
                len = (len + 1 + next(most as u64) as usize).min(LONG.len());
                stream.push((t, &LONG[..len]));
                t += (1 + next(pause)) as f64 / 100.0;
            }
            assert_never_behind_the_whole_hold(&format!("round {round}"), &stream);
        }
    }

    #[test]
    fn reveal_gate_short_or_unknown_drafts_wait_for_the_finished_answer() {
        // "hi hello listem nice": four words are written in moments, so the finished fix blooms
        // whole instead of typing itself in.
        let mut gate = RevealGate::new(true);
        gate.reset(0.0, 20);
        assert_eq!(gate.on_partial("hi".into(), 0.35, false, false), RevealAction::HoldUntil(INITIAL_BLOOM_HOLD_SECS));
        assert_eq!(gate.flush_hold(0.30, false), RevealAction::HoldUntil(INITIAL_BLOOM_HOLD_SECS));
        // A long answer in its last few words waits the same way.
        let mut gate = RevealGate::new(true);
        gate.reset(0.0, 100);
        assert_eq!(
            gate.on_partial("x".repeat(100 - NEARLY_DONE_BYTES), 0.40, false, false),
            RevealAction::HoldUntil(INITIAL_BLOOM_HOLD_SECS)
        );
        // With no draft length to go by, the whole hold stands.
        let mut gate = RevealGate::new(true);
        gate.reset(0.0, 0);
        assert_eq!(
            gate.on_partial("Hey, I checked".into(), 0.40, false, false),
            RevealAction::HoldUntil(INITIAL_BLOOM_HOLD_SECS)
        );
    }

    #[test]
    fn reveal_gate_tab_switch_hold_and_unicode_word_boundaries() {
        let mut gate = RevealGate::new(true);
        let hindi = "नमस्ते दुनिया, यह परीक्षण है। आगे का भाग";
        gate.reset(2.0, hindi.len());
        // Tab switch uses the shorter holds: 0.20 s to the first words, 0.45 s in all.
        assert_eq!(
            gate.on_partial(hindi.into(), 2.10, true, false),
            RevealAction::HoldUntil(2.0 + TAB_FIRST_WORDS_SECS)
        );
        assert_eq!(gate.flush_hold(2.20, true), RevealAction::HoldUntil(2.0 + TAB_SWITCH_HOLD_SECS));
        // UTF-8 Devanagari danda (।) commits safely on a char boundary without panicking.
        assert_eq!(gate.flush_hold(2.50, true), RevealAction::Update("नमस्ते दुनिया, यह परीक्षण है।".into()));
        // A long tone rewrite shows its first words 0.20 s after the Tab.
        let mut gate = RevealGate::new(true);
        gate.reset(2.0, 600);
        let _ = gate.on_partial("Hi team, quick".into(), 2.15, true, false);
        assert_eq!(gate.flush_hold(2.20, true), RevealAction::Update("Hi team,".into()));
    }

    #[test]
    fn reveal_gate_hybrid_edit_full_doc_patch_commits_immediately_without_hold_or_rescan() {
        let mut gate = RevealGate::new(true);
        gate.reset(0.0, 97);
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
    fn a_step_by_key_waits_only_when_asking_at_once_could_lose_something() {
        let (ms, long_ago) = (Duration::from_millis, Some(Duration::from_secs(2)));
        // The panel's first step, or one long after the last, with nothing running.
        assert!(!step_waits(false, None, false, false));
        assert!(!step_waits(false, long_ago, false, false));
        assert!(!step_waits(false, Some(ms(TAB_DEBOUNCE_MS)), false, false));
        // Any one of these is enough to wait.
        assert!(step_waits(false, Some(ms(TAB_DEBOUNCE_MS - 1)), false, false), "the last step was moments ago");
        assert!(step_waits(true, long_ago, false, false), "the key is held down");
        assert!(step_waits(false, None, true, false), "a check is running");
        assert!(step_waits(false, None, false, true), "a Quick Fix is running");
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

    #[test]
    fn the_words_about_a_long_load_count_from_its_start_and_never_go_back() {
        use crate::loading_note::LATE_FROM;
        let t0 = Instant::now();
        // Opened 7 s into the load: 3 s to go, on the note's own clock.
        let mut c = WakingClock { loading: Some(7.0), ..Default::default() };
        let _ = c.step(t0, &Phase::Preparing, true, true, false, false, 1.0);
        assert_eq!(c.late_from, Some(LATE_FROM - 7.0));
        // Ready right at the change, the answer still on its way: the words stay changed, and the
        // note goes with them as it dissolves.
        c.loading = None;
        let _ = c.step(t0 + Duration::from_secs(4), &Phase::Preparing, true, true, false, false, 1.0);
        assert_eq!(c.late_from, Some(LATE_FROM - 7.0));
        let (_, exit) = c.step(t0 + Duration::from_millis(4050), &Phase::Generating(String::new()), false, true, true, false, 1.0);
        assert!(exit.is_some());
        assert_eq!(c.late_from, Some(LATE_FROM - 7.0));
        // The next wait is timed afresh. Not loading yet as the note comes up: from now.
        let _ = c.step(t0 + Duration::from_secs(9), &Phase::Preparing, true, true, false, false, 1.0);
        assert_eq!(c.late_from, Some(LATE_FROM));
    }

    #[test]
    fn waking_clock_dissolves_only_after_painted_waking_and_never_ghosts() {
        let t0 = Instant::now();
        let done = Phase::Done(Answer::tone("a", "b", false));
        let fail = Phase::Failed(TIMED_OUT);

        // 1. Normal Preparing (visible) → Generating arms 150 ms exit dissolve frozen at last t.
        let mut c = WakingClock::default();
        let (pt, ex) = c.step(t0, &Phase::Preparing, true, true, false, false, 1.0);
        assert_eq!(pt, Some(0.0));
        assert!(ex.is_none());
        let (pt, ex) = c.step(t0 + Duration::from_millis(3200), &Phase::Preparing, true, true, false, false, 1.0);
        assert!((pt.unwrap() - 3.2).abs() < 0.01);
        assert!(ex.is_none());
        let (pt, ex) = c.step(t0 + Duration::from_millis(3250), &Phase::Generating(String::new()), false, true, true, false, 1.0);
        assert!(pt.is_none());
        assert!((ex.unwrap().0 - 3.2).abs() < 0.01 && ex.unwrap().1 < 0.01);
        let (_, ex_end) = c.step(t0 + Duration::from_millis(3450), &Phase::Generating("hi".into()), false, true, true, false, 1.0);
        assert!(ex_end.is_none());

        // 2. Ultra-fast wake before footer unrolls (`footer_visible == false`) never ghosts.
        let mut c = WakingClock::default();
        let _ = c.step(t0, &Phase::Preparing, true, false, false, false, 1.0);
        let (_, ex) = c.step(t0 + Duration::from_millis(50), &Phase::Generating(String::new()), false, true, true, false, 1.0);
        assert!(ex.is_none());

        // 3. Cached-tone detour while still waking resumes smoothly, and never ghosts if ready.
        let mut c = WakingClock::default();
        let _ = c.step(t0, &Phase::Preparing, true, true, false, false, 1.0);
        let _ = c.step(t0 + Duration::from_millis(1000), &done, false, true, false, false, 1.0);
        let (pt, _) = c.step(t0 + Duration::from_millis(1800), &Phase::Preparing, true, true, false, false, 1.0);
        assert!((pt.unwrap() - 1.8).abs() < 0.01);
        // Detour to cached tone, engine finishes loading, then Tab to uncached tone (`Generating`):
        let _ = c.step(t0 + Duration::from_millis(2000), &done, false, true, true, false, 1.0);
        let (_, ex) = c.step(t0 + Duration::from_millis(2050), &Phase::Generating(String::new()), false, true, true, false, 1.0);
        assert!(ex.is_none(), "cached-tone detour must not ghost exit dissolve");

        // 4. Preparing → Failed → ⌘R (`Generating`) must not ghost.
        let mut c = WakingClock::default();
        let _ = c.step(t0, &Phase::Preparing, true, true, false, false, 1.0);
        let _ = c.step(t0 + Duration::from_millis(500), &fail, false, true, true, false, 1.0);
        let (_, ex) = c.step(t0 + Duration::from_millis(600), &Phase::Generating(String::new()), false, true, true, false, 1.0);
        assert!(ex.is_none(), "failed check must not ghost exit dissolve on retry");

        // 5. Instant mock (`Preparing → Done` with `engine_ready = true`, skipping Generating) must
        //    not leave stale state for the next Tab.
        let mut c = WakingClock::default();
        let _ = c.step(t0, &Phase::Preparing, true, true, false, false, 1.0);
        let _ = c.step(t0 + Duration::from_millis(400), &done, false, true, true, false, 1.0);
        let (_, ex) = c.step(t0 + Duration::from_millis(800), &Phase::Generating(String::new()), false, true, true, false, 1.0);
        assert!(ex.is_none(), "instant mock finish must not ghost on next Tab");

        // 6. Pressing Esc (`closed = true`) mid-wake freezes the exact painted pose while the
        //    panel folds away (~180 ms), never snapping back to `None` (Beat 0 rest).
        let mut c = WakingClock::default();
        let _ = c.step(t0, &Phase::Preparing, true, true, false, false, 1.0);
        let _ = c.step(t0 + Duration::from_millis(4900), &Phase::Preparing, true, true, false, false, 1.0);
        let (pt_fold1, ex1) = c.step(t0 + Duration::from_millis(4950), &Phase::Preparing, true, true, false, true, 1.0);
        let (pt_fold2, ex2) = c.step(t0 + Duration::from_millis(5050), &Phase::Preparing, true, true, false, true, 1.0);
        assert!((pt_fold1.unwrap() - 4.9).abs() < 0.01 && ex1.is_none());
        assert!((pt_fold2.unwrap() - 4.9).abs() < 0.01 && ex2.is_none());
        // Closing before the footer was even revealed holds `0.0` (not Beat 0 rest).
        let mut c = WakingClock::default();
        let _ = c.step(t0, &Phase::Preparing, true, false, false, false, 1.0);
        let (pt_early, _) = c.step(t0 + Duration::from_millis(40), &Phase::Preparing, true, false, false, true, 1.0);
        assert_eq!(pt_early, Some(0.0));
        // Closing once Done returns `(None, None)`.
        let (pt_done, ex_done) = c.step(t0 + Duration::from_millis(100), &done, false, true, true, true, 1.0);
        assert!(pt_done.is_none() && ex_done.is_none());
    }

    #[test]
    fn cold_wake_latch_survives_early_ready_and_clears_on_output() {
        let t0 = Instant::now();
        let done = Phase::Done(Answer::tone("a", "b", false));

        // 1. Cold at press (`cold_at_press = true`), lazy mmap fires `Engine::Ready` BEFORE the
        //    panel even builds: `check_preparing(true)` stays in `Preparing`, survives Tab switches
        //    and cached-tone detours (keeping `WakingClock` continuous), then clears on first token.
        let mut wake = ColdWake::new(true);
        assert!(wake.check_preparing(true), "lazy-mmap Ready before view build must still enter Preparing");
        assert!(!wake.is_warm(true), "WakingClock must stay warm=false while cold latch is held");

        let mut clock = WakingClock::default();
        let (pt0, _) = clock.step(t0, &Phase::Preparing, true, true, wake.is_warm(true), false, 1.0);
        assert_eq!(pt0, Some(0.0));
        // Detour to cached tone while Engine::Ready is already true but no token arrived yet:
        let _ = clock.step(t0 + Duration::from_millis(1200), &done, false, true, wake.is_warm(true), false, 1.0);
        assert!(wake.check_preparing(true), "Tab back while still cold stays in Preparing");
        let (pt_back, _) = clock.step(t0 + Duration::from_millis(2000), &Phase::Preparing, true, true, wake.is_warm(true), false, 1.0);
        assert!((pt_back.unwrap() - 2.0).abs() < 0.01, "cached-tone detour must not reset waking clock");

        // First streamed token arrives -> latch clears -> calm 150 ms exit dissolve arms!
        wake.clear();
        assert!(wake.is_warm(true));
        assert!(!wake.check_preparing(true), "subsequent Tab switches use Generating, not Preparing");
        let (pt_gen, ex_gen) = clock.step(t0 + Duration::from_millis(2050), &Phase::Generating("the".into()), false, true, wake.is_warm(true), false, 1.0);
        assert!(pt_gen.is_none());
        assert!(ex_gen.is_some_and(|(frozen, e)| (frozen - 2.0).abs() < 0.01 && e < 0.01));

        // 2. Warm at press (`cold_at_press = false`, `engine_ready = true`): skips Preparing entirely.
        let mut warm = ColdWake::new(false);
        assert!(!warm.check_preparing(true));
        assert!(warm.is_warm(true));

        // 3. Model unloaded while panel stays open: `!engine_ready` re-latches Preparing.
        assert!(warm.check_preparing(false));
        assert!(warm.check_preparing(true), "re-latched cold wake holds across lazy-mmap Ready");
        warm.clear();
        assert!(!warm.check_preparing(true));
    }

    // MARK: - A check stopped for a newer one (`Event::Stopped`)

    use crate::brain::stand_in::{self, Helper, captured, failed, finished, hear, stopped};
    use super::{Does, Keymap, OpeningView, PREFETCH_DELAY_MS, TAB_DEBOUNCE_MS};
    use gpui::{AppContext as _, Entity, TestAppContext};

    /// A panel on Fix, its check asked for.
    fn panel(cx: &mut TestAppContext) -> (std::sync::Arc<Helper>, Entity<OpeningView>) {
        let helper = cx.update(stand_in::start);
        let view = cx.new(|cx| {
            let mut v = OpeningView::new_blank(cx);
            v.modes = crate::mock::tones();
            v.panel.tones = v.modes.iter().map(|m| m.label.clone()).collect();
            v.panel.original = "i has a apple.".into();
            v.captured = Some(captured("i has a apple."));
            v.ask(0, false, cx);
            v
        });
        (helper, view)
    }

    fn phase(view: &Entity<OpeningView>, cx: &mut TestAppContext) -> &'static str {
        view.read_with(cx, |v, _| match v.panel.phase {
            Phase::Done(_) => "done",
            Phase::Failed(_) => "failed",
            _ => "waiting",
        })
    }

    fn pass(ms: u64, cx: &mut TestAppContext) {
        cx.executor().advance_clock(Duration::from_millis(ms));
        cx.run_until_parked();
    }

    /// The panel and Settings can stand side by side, and nothing else draws the panel again.
    #[gpui::test]
    fn a_key_changed_in_settings_is_the_open_panels_at_once(cx: &mut TestAppContext) {
        let key = |name: &str| crate::panel_keys::named(name).expect("a key");
        let (_helper, view) = panel(cx);
        let does = |name: &str, cx: &mut TestAppContext| view.read_with(cx, |v, _| crate::panel::does(&v.panel, key(name)).map(|(a, _)| a));
        assert_eq!((does("return", cx), does("f5", cx)), (Some(Does::Replace), None));
        let had = Keymap::now();
        crate::app::set_for_tests(|s| s.panel_keys.choose(&had, Does::Replace, key("f5")));
        cx.update(|cx| crate::app::settings_signal(cx).update(cx, |_, cx| cx.notify()));
        cx.run_until_parked();
        assert_eq!((does("return", cx), does("f5", cx)), (None, Some(Does::Replace)), "Return would still paste");
    }

    #[gpui::test]
    fn the_panels_check_stopped_by_a_quick_fix_is_asked_for_again_after_it(cx: &mut TestAppContext) {
        let (helper, view) = panel(cx);
        crate::flow::pretend_quick_fix(true);
        cx.update(|cx| hear(stopped(helper.newest()), cx));
        pass(2_000, cx);
        assert_eq!(phase(&view, cx), "waiting");
        assert_eq!(helper.checks().len(), 1, "asked now, it would stop the Quick Fix");
        crate::flow::pretend_quick_fix(false);
        pass(100, cx);
        assert_eq!(helper.checks().len(), 2);
        // Quick Fix pressed again while the panel has its second go: it waits for that one too.
        crate::flow::pretend_quick_fix(true);
        cx.update(|cx| hear(stopped(helper.newest()), cx));
        pass(2_000, cx);
        assert_eq!((helper.checks().len(), phase(&view, cx)), (2, "waiting"));
        crate::flow::pretend_quick_fix(false);
        pass(100, cx);
        assert_eq!(helper.checks().len(), 3);
        cx.update(|cx| hear(finished(helper.newest(), "fix", "I have an apple."), cx));
        assert_eq!(phase(&view, cx), "done");
    }

    #[gpui::test]
    fn stopped_a_second_time_it_says_so(cx: &mut TestAppContext) {
        let (helper, view) = panel(cx);
        cx.update(|cx| hear(stopped(helper.newest()), cx));
        pass(100, cx);
        assert_eq!((helper.checks().len(), phase(&view, cx)), (2, "waiting"));
        cx.update(|cx| hear(stopped(helper.newest()), cx));
        pass(2_000, cx);
        assert_eq!((helper.checks().len(), phase(&view, cx)), (2, "failed"));
        // Try again is a fresh start, with a second go of its own.
        view.update(cx, |v, cx| v.ask(0, true, cx));
        cx.update(|cx| hear(stopped(helper.newest()), cx));
        pass(100, cx);
        assert_eq!((helper.checks().len(), phase(&view, cx)), (4, "waiting"));
    }

    #[gpui::test]
    fn a_check_that_failed_still_says_so_at_once(cx: &mut TestAppContext) {
        let (helper, view) = panel(cx);
        cx.update(|cx| hear(failed(helper.newest()), cx));
        pass(2_000, cx);
        assert_eq!((helper.checks().len(), phase(&view, cx)), (1, "failed"));
    }

    #[gpui::test]
    fn a_tone_read_ahead_and_stopped_is_asked_for_when_its_turn_comes(cx: &mut TestAppContext) {
        let (helper, view) = panel(cx);
        cx.update(|cx| hear(finished(helper.newest(), "fix", "I have an apple."), cx));
        pass(PREFETCH_DELAY_MS + 10, cx);
        assert_eq!(helper.checks()[1].1, "professional", "read ahead");
        cx.update(|cx| hear(stopped(helper.newest()), cx));
        pass(2_000, cx);
        assert_eq!((helper.checks().len(), phase(&view, cx)), (2, "done"), "nothing to see, nothing asked");
        view.update(cx, |v, cx| {
            v.panel.selected = 1;
            v.ask(1, false, cx);
        });
        assert_eq!((helper.checks().len(), phase(&view, cx)), (3, "waiting"));
        assert_eq!(helper.checks()[2].1, "professional");
    }

    /// Somebody lands on a tone read ahead just before the helper says it was refused.
    #[gpui::test]
    fn a_tone_landed_on_just_before_it_was_stopped_is_asked_for_again(cx: &mut TestAppContext) {
        let (helper, view) = panel(cx);
        cx.update(|cx| hear(finished(helper.newest(), "fix", "I have an apple."), cx));
        pass(PREFETCH_DELAY_MS + 10, cx);
        view.update(cx, |v, cx| {
            v.panel.selected = 1;
            v.ask(1, false, cx);
        });
        assert_eq!(helper.checks().len(), 2, "the one read ahead is taken up");
        cx.update(|cx| hear(stopped(helper.newest()), cx));
        pass(100, cx);
        assert_eq!((helper.checks().len(), phase(&view, cx)), (3, "waiting"));
        // Moved on before the second go: nothing more is asked for the tone left behind.
        crate::flow::pretend_quick_fix(true);
        view.update(cx, |v, cx| v.ask(1, true, cx));
        cx.update(|cx| hear(stopped(helper.newest()), cx));
        view.update(cx, |v, cx| {
            v.panel.selected = 0;
            v.ask(0, false, cx);
        });
        crate::flow::pretend_quick_fix(false);
        pass(100, cx);
        assert!(helper.checks().iter().skip(4).all(|(_, tone)| tone != "professional"));
        assert_eq!(phase(&view, cx), "done");
    }

    // MARK: - Stepping from tone to tone by key (`step_waits`)

    /// `panel`, long since open, with nothing read ahead (`light`: as on a Mac with 8 GB).
    fn open_panel_on_fix(light: bool, cx: &mut TestAppContext) -> (std::sync::Arc<Helper>, Entity<OpeningView>) {
        crate::app::set_for_tests(|s| s.light_mode = Some(light));
        let (helper, view) = panel(cx);
        view.update(cx, |v, _| v.start -= Duration::from_secs(5));
        assert!(view.read_with(cx, |v, _| v.open()), "a step is only taken once the panel is open");
        (helper, view)
    }

    fn answer(helper: &Helper, tone: &str, cx: &mut TestAppContext) {
        let (id, asked) = helper.checks().last().cloned().expect("a check");
        assert_eq!(asked, tone);
        cx.update(|cx| hear(finished(id, tone, "I have an apple."), cx));
    }

    /// Tab (`by` 1) or Shift-Tab (-1), pressed or held.
    fn tab(view: &Entity<OpeningView>, by: isize, held: bool, cx: &mut TestAppContext) {
        view.update(cx, |v, cx| {
            let to = (v.panel.selected as isize + by).rem_euclid(v.modes.len() as isize);
            v.pick_with_debounce(to as usize, Some(held), cx);
        });
    }

    fn asked(helper: &Helper) -> Vec<String> {
        helper.checks().into_iter().map(|(_, tone)| tone).collect()
    }

    /// The tone whose check is running now, as the panel has it.
    fn running(view: &Entity<OpeningView>, cx: &mut TestAppContext) -> Option<String> {
        view.read_with(cx, |v, _| v.in_flight.as_ref().map(|f| f.mode_id.clone()))
    }

    #[gpui::test]
    fn one_tab_from_a_finished_answer_is_asked_for_at_once(cx: &mut TestAppContext) {
        let (helper, view) = open_panel_on_fix(true, cx);
        answer(&helper, "fix", cx);
        tab(&view, 1, false, cx);
        assert_eq!((asked(&helper), phase(&view, cx)), (vec!["fix".into(), "professional".into()], "waiting"));
        pass(1_000, cx);
        assert_eq!(asked(&helper).len(), 2, "and only once");
        // From its answer to the next tone, the same.
        answer(&helper, "professional", cx);
        tab(&view, 1, false, cx);
        assert_eq!(asked(&helper), ["fix", "professional", "friendly"]);
    }

    #[gpui::test]
    fn quick_steps_ask_for_the_first_and_the_last_alone(cx: &mut TestAppContext) {
        let (helper, view) = open_panel_on_fix(true, cx);
        answer(&helper, "fix", cx);
        for _ in 0..4 {
            tab(&view, 1, false, cx);
            pass(100, cx);
        }
        assert_eq!(asked(&helper), ["fix", "professional"], "none of those passed by");
        assert_eq!(running(&view, cx).as_deref(), Some("professional"), "still there to step back to");
        pass(TAB_DEBOUNCE_MS, cx);
        assert_eq!(asked(&helper), ["fix", "professional", "clearer"]);
        assert_eq!(running(&view, cx).as_deref(), Some("clearer"), "the first one was stopped");
    }

    #[gpui::test]
    fn tab_tab_and_back_finds_the_first_still_going(cx: &mut TestAppContext) {
        let (helper, view) = open_panel_on_fix(true, cx);
        answer(&helper, "fix", cx);
        tab(&view, 1, false, cx);
        pass(80, cx);
        tab(&view, 1, false, cx);
        pass(80, cx);
        tab(&view, -1, false, cx);
        pass(1_000, cx);
        assert_eq!(asked(&helper), ["fix", "professional"], "never stopped, never asked for again");
        answer(&helper, "professional", cx);
        assert_eq!(phase(&view, cx), "done");
    }

    #[gpui::test]
    fn a_fix_still_being_written_outlives_a_tab_passing_through(cx: &mut TestAppContext) {
        let (helper, view) = open_panel_on_fix(true, cx);
        tab(&view, 1, false, cx);
        pass(100, cx);
        tab(&view, -1, false, cx);
        pass(1_000, cx);
        assert_eq!((asked(&helper), running(&view, cx).as_deref()), (vec!["fix".to_string()], Some("fix")));
        // Staying there does ask, once the pause is over.
        tab(&view, 1, false, cx);
        pass(TAB_DEBOUNCE_MS - 1, cx);
        assert_eq!(asked(&helper), ["fix"]);
        pass(1, cx);
        assert_eq!(asked(&helper), ["fix", "professional"]);
    }

    /// A key held down goes on after its first press by itself, at any pace the person has set.
    #[gpui::test]
    fn a_held_tab_asks_for_the_first_tone_and_the_one_it_stops_on(cx: &mut TestAppContext) {
        let (helper, view) = open_panel_on_fix(true, cx);
        answer(&helper, "fix", cx);
        tab(&view, 1, false, cx);
        pass(400, cx);
        answer(&helper, "professional", cx);
        for _ in 0..3 {
            tab(&view, 1, true, cx);
            pass(40, cx);
        }
        assert_eq!(asked(&helper), ["fix", "professional"]);
        pass(TAB_DEBOUNCE_MS, cx);
        assert_eq!(asked(&helper), ["fix", "professional", "clearer"]);
    }

    #[gpui::test]
    fn a_tone_with_an_answer_shows_at_once_and_stepping_on_from_it_is_passing_by(cx: &mut TestAppContext) {
        let (helper, view) = open_panel_on_fix(true, cx);
        answer(&helper, "fix", cx);
        tab(&view, 1, false, cx);
        answer(&helper, "professional", cx);
        tab(&view, -1, false, cx);
        assert_eq!((asked(&helper).len(), phase(&view, cx)), (2, "done"));
        pass(1_000, cx);
        tab(&view, 1, false, cx);
        assert_eq!((asked(&helper).len(), phase(&view, cx)), (2, "done"));
        pass(80, cx);
        tab(&view, 1, false, cx);
        assert_eq!(asked(&helper).len(), 2);
        pass(TAB_DEBOUNCE_MS, cx);
        assert_eq!(asked(&helper), ["fix", "professional", "friendly"]);
    }

    #[gpui::test]
    fn a_click_or_a_number_key_never_waits(cx: &mut TestAppContext) {
        let (helper, view) = open_panel_on_fix(true, cx);
        view.update(cx, |v, cx| v.pick(2, cx));
        view.update(cx, |v, cx| v.pick(3, cx));
        assert_eq!(asked(&helper), ["fix", "friendly", "concise"]);
        assert!(view.read_with(cx, |v, _| v.stepped_at.is_none()));
    }

    /// Only a guess: a step elsewhere stops it, as a click does.
    #[gpui::test]
    fn a_tone_read_ahead_holds_up_no_other(cx: &mut TestAppContext) {
        let (helper, view) = open_panel_on_fix(false, cx);
        answer(&helper, "fix", cx);
        pass(PREFETCH_DELAY_MS + 10, cx);
        assert_eq!(asked(&helper), ["fix", "professional"], "read ahead");
        tab(&view, -1, false, cx);
        assert_eq!(asked(&helper), ["fix", "professional", "clearer"]);
        assert_eq!(running(&view, cx).as_deref(), Some("clearer"));
    }

    #[gpui::test]
    fn a_tone_read_ahead_and_landed_on_is_worth_keeping(cx: &mut TestAppContext) {
        let (helper, view) = open_panel_on_fix(false, cx);
        answer(&helper, "fix", cx);
        pass(PREFETCH_DELAY_MS + 10, cx);
        tab(&view, 1, false, cx);
        assert_eq!(asked(&helper), ["fix", "professional"], "taken up where it is");
        pass(1_000, cx);
        tab(&view, 1, false, cx);
        assert_eq!(asked(&helper).len(), 2, "being written for somebody now");
        pass(TAB_DEBOUNCE_MS, cx);
        assert_eq!(asked(&helper), ["fix", "professional", "friendly"]);
    }

    #[gpui::test]
    fn a_tab_with_the_model_asleep_wakes_it_at_once(cx: &mut TestAppContext) {
        let (helper, view) = open_panel_on_fix(true, cx);
        answer(&helper, "fix", cx);
        cx.update(|cx| crate::brain::get(cx).expect("a helper").update(cx, |b, cx| b.set_engine(crate::brain::Engine::Idle, cx)));
        tab(&view, 1, false, cx);
        assert_eq!(asked(&helper), ["fix", "professional"]);
        assert!(view.read_with(cx, |v, _| matches!(v.panel.phase, Phase::Preparing)));
        // Still loading at the next step: that check waits for the model, and is worth keeping.
        cx.update(|cx| {
            let brain = crate::brain::get(cx).expect("a helper");
            brain.update(cx, |b, cx| b.set_engine(crate::brain::Engine::Loading("fast".into()), cx));
        });
        pass(1_000, cx);
        tab(&view, 1, false, cx);
        assert_eq!(asked(&helper).len(), 2);
        pass(TAB_DEBOUNCE_MS, cx);
        assert_eq!(asked(&helper), ["fix", "professional", "friendly"]);
        assert!(view.read_with(cx, |v, _| matches!(v.panel.phase, Phase::Preparing)));
    }

    #[gpui::test]
    fn a_tab_while_the_panel_opens_does_nothing(cx: &mut TestAppContext) {
        let (helper, view) = panel(cx);
        tab(&view, 1, false, cx);
        pass(1_000, cx);
        assert_eq!(asked(&helper), ["fix"]);
        assert!(view.read_with(cx, |v, _| v.panel.selected == 0 && v.stepped_at.is_none()));
    }

    #[gpui::test]
    fn a_tab_never_throws_away_a_try_again_it_only_passes(cx: &mut TestAppContext) {
        let (helper, view) = open_panel_on_fix(true, cx);
        answer(&helper, "fix", cx);
        view.update(cx, |v, cx| v.ask(0, true, cx));
        tab(&view, 1, false, cx);
        pass(100, cx);
        tab(&view, -1, false, cx);
        pass(1_000, cx);
        assert_eq!((asked(&helper), phase(&view, cx)), (vec!["fix".into(), "fix".into()], "waiting"));
        // Try again right after a Tab: one new check, not another once the pause would have ended.
        answer(&helper, "fix", cx);
        tab(&view, 1, false, cx);
        view.update(cx, |v, cx| v.ask(1, true, cx));
        pass(1_000, cx);
        assert_eq!(asked(&helper)[2..], ["professional", "professional"]);
    }

    /// Any new check stops a Quick Fix: a Tab leaves it the time it always had to finish.
    #[gpui::test]
    fn a_tab_during_a_quick_fix_waits(cx: &mut TestAppContext) {
        let (helper, view) = open_panel_on_fix(true, cx);
        answer(&helper, "fix", cx);
        crate::flow::pretend_quick_fix(true);
        tab(&view, 1, false, cx);
        pass(TAB_DEBOUNCE_MS - 1, cx);
        assert_eq!(asked(&helper), ["fix"]);
        crate::flow::pretend_quick_fix(false);
        pass(1, cx);
        assert_eq!(asked(&helper), ["fix", "professional"]);
    }

    #[gpui::test]
    fn a_key_changed_in_settings_during_the_pause_changes_nothing_asked(cx: &mut TestAppContext) {
        let (helper, view) = open_panel_on_fix(true, cx);
        tab(&view, 1, false, cx);
        let (had, key) = (Keymap::now(), crate::panel_keys::named("f5").expect("a key"));
        crate::app::set_for_tests(|s| s.panel_keys.choose(&had, Does::NextTone, key));
        cx.update(|cx| crate::app::settings_signal(cx).update(cx, |_, cx| cx.notify()));
        pass(TAB_DEBOUNCE_MS, cx);
        assert_eq!(asked(&helper), ["fix", "professional"]);
        // Its new key steps as the old one did.
        answer(&helper, "professional", cx);
        assert_eq!(view.read_with(cx, |v, _| crate::panel::does(&v.panel, key).map(|(a, _)| a)), Some(Does::NextTone));
        tab(&view, 1, false, cx);
        assert_eq!(asked(&helper), ["fix", "professional", "friendly"]);
    }

    #[gpui::test]
    fn a_panel_closed_during_the_pause_asks_for_nothing(cx: &mut TestAppContext) {
        let (helper, view) = open_panel_on_fix(true, cx);
        tab(&view, 1, false, cx);
        pass(100, cx);
        view.update(cx, |v, _| v.went = Some((v.t(), false)));
        pass(1_000, cx);
        assert_eq!(asked(&helper), ["fix"]);
    }

    /// On Windows the first words are held back a moment (`RevealGate`). The end of that moment, met
    /// in the pause before the next tone is asked for, showed them under that tone's name.
    #[gpui::test]
    fn words_held_back_for_one_tone_never_show_under_the_next(cx: &mut TestAppContext) {
        let (helper, view) = open_panel_on_fix(true, cx);
        answer(&helper, "fix", cx);
        view.update(cx, |v, _| {
            v.reveal = RevealGate::new(true);
            v.panel.original = "x".repeat(600);
        });
        tab(&view, 1, false, cx);
        let words = serde_json::json!({"event": "partial_delta", "id": helper.newest(), "offset": 0, "text": "Hi team, quick", "kind": "stream"});
        cx.update(|cx| hear(words, cx));
        pass(120, cx);
        tab(&view, 1, false, cx);
        // Time for the hold to end, on the panel's own clock and on the timers', but not the pause.
        view.update(cx, |v, _| v.start -= Duration::from_millis(250));
        pass(100, cx);
        assert_eq!(asked(&helper), ["fix", "professional"], "still in the pause");
        assert!(view.read_with(cx, |v, _| matches!(&v.panel.phase, Phase::Generating(shown) if shown.is_empty())));
    }
}
