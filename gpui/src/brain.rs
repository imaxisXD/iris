//! Talking to the brain: the helper program that runs the model and the rewriter
//! (`brain/`, the Swift app's own engine and rules). One JSON object a line each way.
//!
//! The brain is started once and kept; its news (the model's state, answers as they stream)
//! comes back on a reader thread and is handed to the main thread, where `Brain` (a GPUI
//! entity the slip, Settings and setup watch) holds the model's state, and each check's
//! answers go to the callback that asked for them.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Poll, Waker};
use std::time::{Duration, Instant};

/// Race-free one-bit wakeup signal so a blocking background worker wakes a GPUI foreground
/// task immediately with zero polling and zero idle wakeups.
pub(crate) struct WakeSignal {
    ready: AtomicBool,
    waker: Mutex<Option<Waker>>,
}

impl WakeSignal {
    pub(crate) fn new() -> Self {
        Self { ready: AtomicBool::new(false), waker: Mutex::new(None) }
    }

    pub(crate) fn notify(&self) {
        self.ready.store(true, Ordering::Release);
        if let Some(w) = self.waker.lock().ok().and_then(|mut g| g.take()) {
            w.wake();
        }
    }

    pub(crate) async fn wait(&self) {
        std::future::poll_fn(|cx| {
            if self.ready.swap(false, Ordering::AcqRel) {
                return Poll::Ready(());
            }
            if let Ok(mut g) = self.waker.lock() {
                *g = Some(cx.waker().clone());
            }
            if self.ready.swap(false, Ordering::AcqRel) {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
    }
}

use gpui::*;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::helper_exit::{Ended, Untold};
use crate::model::{Answer, Seg, Verdict};
use crate::record::{self, CheckWhy, Line, ModelWhy, Part};

/// The model's state, as the engine reports it (`EngineState`), explicitly scoped to the
/// model it describes so a failure, load, or download never bleeds onto another choice.
#[derive(Clone, Debug, PartialEq)]
pub enum Engine {
    Idle,
    Downloading { model: String, fraction: f64 },
    Loading(String),
    Ready(String),
    Failed { model: String, failure: ModelFailure },
}

impl Engine {
    /// The model stopped again and again and isn't started any more: reopening Iris is all that's
    /// left, and **Report this** stands beside it.
    pub fn keeps_stopping(&self) -> bool {
        matches!(self, Engine::Failed { failure, .. } if failure.why == ModelWhy::KeepsStopping)
    }

    /// True if this engine state describes `chosen` (`Ready` always requires an exact model
    /// match; other non-idle states match exact model or unscoped legacy events with an empty id).
    pub fn applies_to(&self, chosen: Option<&str>) -> bool {
        match self {
            Engine::Idle => true,
            Engine::Ready(m) => chosen.is_some_and(|c| c == m),
            Engine::Downloading { model, .. }
            | Engine::Loading(model)
            | Engine::Failed { model, .. } => model.is_empty() || chosen.is_some_and(|c| c == model),
        }
    }

    /// True while a download for `model_id` is actively in flight.
    pub fn is_downloading_model(&self, model_id: &str) -> bool {
        matches!(self, Engine::Downloading { model, .. } if model == model_id)
    }

    /// True if `model_id` just failed with `notDownloaded` (even before the next `hello` arrives).
    pub fn is_missing_model(&self, model_id: &str) -> bool {
        matches!(self, Engine::Failed { model, failure } if (model.is_empty() || model == model_id) && failure.kind == "notDownloaded")
    }

    /// True when any model download is running.
    pub fn is_downloading(&self) -> bool {
        matches!(self, Engine::Downloading { .. })
    }

    /// True when any model download or load is running.
    pub fn is_working(&self) -> bool {
        matches!(self, Engine::Downloading { .. } | Engine::Loading(_))
    }
}

impl Engine {
    /// Waking `model` up (the control socket's `engine loading`).
    pub fn loading(model: String) -> Self {
        Engine::Loading(model)
    }
}

/// How long the load in hand has taken, however late somebody looks. The same model said to be
/// loading again is the same load.
#[derive(Default)]
pub struct LoadClock(Option<(String, Instant)>);

impl LoadClock {
    /// A word on the model's state, at `now`. True when a load begins with it.
    fn hear(&mut self, engine: &Engine, now: Instant) -> bool {
        let Engine::Loading(model) = engine else {
            self.0 = None;
            return false;
        };
        let begins = self.0.as_ref().is_none_or(|(m, _)| m != model);
        if begins {
            self.0 = Some((model.clone(), now));
        }
        begins
    }

    /// Seconds since it began (none: nothing is loading).
    fn age(&self, now: Instant) -> Option<f32> {
        self.0.as_ref().map(|(_, since)| now.saturating_duration_since(*since).as_secs_f32())
    }
}

/// Why getting the model failed (`ModelFailure`), in the engine's words.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelFailure {
    pub kind: String,
    pub sentence: String,
    pub can_retry: bool,
    /// No room: how much the model needs and how much is free ("6.2 GB").
    pub needed: String,
    pub free: String,
    /// The chosen drive it's about ("Samsung T7"); empty for this Mac's own.
    pub drive: String,
    /// The same for the record, which keeps none of the words above.
    pub why: ModelWhy,
    pub number: Option<i32>,
    pub part: Option<Part>,
}

/// What a check that failed says (`ProblemNote`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Problem {
    pub note: String,
    pub lead: String,
    pub detail: String,
    pub can_retry: bool,
    pub circled: bool,
    /// The check itself failed (rather than getting the model).
    pub check_failed: bool,
    /// The same for the record, which keeps none of the words above.
    pub why: CheckWhy,
    pub number: Option<i32>,
}

/// A tone as the rewriter takes it (`Mode`).
#[derive(Clone, Debug, PartialEq)]
pub struct Mode {
    pub id: String,
    pub label: String,
    pub instruction: String,
}

impl Mode {
    pub fn fix() -> Mode {
        Mode { id: "fix".into(), label: "Fix".into(), instruction: String::new() }
    }
    fn json(&self) -> Value {
        json!({"id": self.id, "label": self.label, "instruction": self.instruction})
    }
}

/// One of the models this computer can run (`ModelChoice` / `LlamaModel`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelInfo {
    pub id: String,
    pub download_size: String,
    /// Total bytes put on disk (including any background drafter or add-on) and freed on Delete.
    pub download_bytes: u64,
    /// The part of that which only comes where there's room to spare (the add-on), so no folder is
    /// too small for want of it.
    pub addon_bytes: u64,
    /// Which of `moved_paths` are the add-on's.
    pub addon_paths: Vec<String>,
    /// Primary download bytes (what progress `fraction` 0..1 scales against).
    pub model_bytes: u64,
    pub downloaded: bool,
    /// Something of this model's is being written now (a download, its drafter's included).
    pub busy: bool,
    /// What moving it to another folder takes along, and what the old folder is cleared of
    /// after, as paths inside the models folder (`model_move.rs`).
    pub moved_paths: Vec<String>,
    pub own_paths: Vec<String>,
    /// The biggest single file it puts on a drive.
    pub largest_file_bytes: u64,
    /// Its files where the helper knows them: (path inside the folder, bytes, SHA-256).
    pub files: Vec<(String, u64, Option<String>)>,
}

/// What a check sends back.
#[derive(Clone, Debug)]
pub enum Event {
    /// Monotonic prefix stream (`kind == "stream"`, or legacy `"partial"`).
    Partial(String),
    /// Full-document in-place patch (`kind == "patch"`, e.g. Hybrid/Windowed EditFix).
    PartialPatch(String),
    /// The answer, and how many words it changed (`changedWords`).
    Finished(Answer, usize),
    Failed(Problem),
    /// Nothing went wrong: the helper stopped it for a newer check, or refused a tone read ahead
    /// while a check ran (`stopped: true`). The words are for a panel that gives up on it.
    Stopped(Problem),
}

/// Plug-and-play transport between GPUI and the inference brain (currently JSON-lines over
/// child stdio; future Windows in-process FFI swaps cleanly behind this single trait).
pub trait BrainTransport: Send + Sync {
    fn send(&self, line: &str) -> bool;
    fn close(&self);
    /// How the helper ended, once its pipe has closed by itself. None when nobody can say: it's
    /// still going, or `close` ended it. Not for the main thread: it may wait up to a second.
    fn ended(&self) -> Option<Ended> {
        None
    }
}

/// Child-process JSON-lines stdio transport (`iris-brain` stdin + process lifecycle).
pub struct StdioBrainTransport {
    stdin: Mutex<Option<ChildStdin>>,
    child: Mutex<Option<Child>>,
}

impl StdioBrainTransport {
    pub fn new(stdin: Option<ChildStdin>, child: Child) -> Self {
        Self {
            stdin: Mutex::new(stdin),
            child: Mutex::new(Some(child)),
        }
    }
}

impl BrainTransport for StdioBrainTransport {
    fn send(&self, line: &str) -> bool {
        let mut slot = self.stdin.lock().unwrap_or_else(|e| e.into_inner());
        let Some(stdin) = slot.as_mut() else { return false };
        let mut buf = Vec::with_capacity(line.len() + 1);
        buf.extend_from_slice(line.as_bytes());
        if !line.ends_with('\n') {
            buf.push(b'\n');
        }
        if stdin.write_all(&buf).is_err() || stdin.flush().is_err() {
            *slot = None;
            return false;
        }
        true
    }

    fn close(&self) {
        self.stdin.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(mut child) = self.child.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    // The pipe closes a moment before Windows has the exit code. The lock is let go between looks,
    // so `close` never waits for this.
    fn ended(&self) -> Option<Ended> {
        for _ in 0..100 {
            {
                let mut slot = self.child.lock().unwrap_or_else(|e| e.into_inner());
                let child = slot.as_mut()?;
                match child.try_wait() {
                    Ok(Some(status)) => return Some(Ended { pid: child.id(), code: status.code()? as u32 }),
                    Ok(None) => {}
                    Err(_) => return None, // dropped: `HelperStopped` is written without its number
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        None
    }
}

/// Runtime capabilities reported by the active brain in `hello`, with backward-compatible
/// fallbacks before the first `hello` arrives or when speaking to an older brain binary.
#[derive(Clone, Debug, PartialEq)]
pub struct Capabilities {
    pub backend_id: String,
    pub supports_fast_prefetch: bool,
    pub recommended_partial_interval_ms: u64,
    pub recommended_prewarm_slots: usize,
    pub time_limit_scale: f64,
    pub supports_selftest: bool,
}

impl Capabilities {
    /// OS-appropriate defaults used before `hello` arrives (or if `capabilities` is omitted).
    pub fn os_defaults(light_mode: bool) -> Self {
        if cfg!(windows) {
            Self {
                backend_id: String::new(),
                supports_fast_prefetch: false,
                recommended_partial_interval_ms: if light_mode { 120 } else { 90 },
                recommended_prewarm_slots: if light_mode { 2 } else { 6 },
                time_limit_scale: 2.0,
                supports_selftest: true,
            }
        } else {
            Self {
                backend_id: String::new(),
                supports_fast_prefetch: false,
                recommended_partial_interval_ms: 16,
                recommended_prewarm_slots: if light_mode { 1 } else { 6 },
                time_limit_scale: 1.0,
                supports_selftest: false,
            }
        }
    }
}

/// The brain as the app sees it.
pub struct Brain {
    pub engine: Engine,
    load: LoadClock,
    pub models: Vec<ModelInfo>,
    pub recommended: Option<String>,
    /// The model the brain will load: the one chosen in Settings, or the one it starts on.
    pub chosen: Option<String>,
    /// The brain is running (false if it couldn't be started).
    pub alive: bool,
    /// True when the brain reports a fast backend suitable for idle speculative tone prefetch
    /// (Apple Silicon MLX outside light mode, or Windows discrete Vulkan GPU).
    pub fast_prefetch: bool,
    /// Inference backend reported in `hello` ("mlx", "vulkan", "cpu", or empty if legacy).
    pub backend: String,
    /// Full self-reported backend capabilities from `hello` (with OS defaults pre-`hello`).
    pub capabilities: Capabilities,
    /// Where the helper keeps the models, as its last `hello` said.
    pub place: FolderNews,
}

impl Brain {
    /// The one way the model's state changes, so a load is always timed from its start. Whoever
    /// watches is told, and told once more when the words about a long load change.
    pub fn set_engine(&mut self, engine: Engine, cx: &mut Context<Self>) {
        if self.load.hear(&engine, Instant::now()) {
            self.tell_when_late(cx);
        }
        crate::brain_record::model(&self.engine, &engine, &self.backend);
        self.engine = engine;
        cx.notify();
    }

    fn tell_when_late(&self, cx: &mut Context<Self>) {
        let left = crate::loading_note::LATE_FROM - self.loading_for().unwrap_or(0.0);
        if left > 0.0 {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs_f32(left + 0.02)).await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
    }

    /// Seconds the model has been loading (none: it isn't).
    pub fn loading_for(&self) -> Option<f32> {
        self.load.age(Instant::now())
    }

    /// Under test: as if the load in hand had begun `seconds` ago.
    pub fn loading_since(&mut self, seconds: f32, cx: &mut Context<Self>) {
        if let Some((_, since)) = &mut self.load.0 {
            *since = Instant::now().checked_sub(Duration::from_secs_f32(seconds.max(0.0))).unwrap_or(*since);
        }
        self.tell_when_late(cx);
    }
}

/// The `Brain` entity, for anything that wants to watch it.
pub struct BrainHandle(pub Entity<Brain>);
impl Global for BrainHandle {}

type OnEvent = Box<dyn FnMut(Event, &mut App)>;

thread_local! {
    static APP: RefCell<Option<AsyncApp>> = const { RefCell::new(None) };
    static TRANSPORT: RefCell<Option<Arc<dyn BrainTransport>>> = const { RefCell::new(None) };
    static CAPABILITIES: RefCell<Option<Capabilities>> = const { RefCell::new(None) };
    static CHECKS: RefCell<HashMap<i64, OnEvent>> = RefCell::new(HashMap::new());
    static NEXT: RefCell<i64> = const { RefCell::new(1) };
    /// Tracks a check id currently inside `deliver()` so a re-entrant `cancel(id)` stops it
    /// from being re-inserted after a `Partial` callback returns.
    static DELIVERING: RefCell<Option<(i64, bool)>> = const { RefCell::new(None) };
    /// When the brain may be started again after it stops (`RespawnPolicy`).
    static RESPAWN: RefCell<RespawnPolicy> = const { RefCell::new(RespawnPolicy::new()) };
    /// A crash of the helper the next one has yet to hear about.
    static UNTOLD: RefCell<Untold> = const { RefCell::new(Untold::new()) };
    /// Which start of the brain is the running one (1, 2, 3…), so news that an earlier one has
    /// gone never takes the newer one down.
    static LAUNCHED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// The last settings handed to the brain (`configure`), handed again to one started afresh.
    static LAST_CONFIGURE: RefCell<Option<Value>> = const { RefCell::new(None) };
    /// Check IDs whose buffered `EarlyCheck` events are waiting for a `cx.defer` replay turn.
    static PENDING_REPLAY: RefCell<HashSet<i64>> = RefCell::new(HashSet::new());
    /// Model ID currently reported `Engine::Ready`, plus hashed `(mode, glossary, style_rules)`
    /// keys already prewarmed for it so per-hotkey `prewarm` skips redundant IPCs when warm.
    static READY_MODEL: RefCell<Option<String>> = const { RefCell::new(None) };
    static WARMED_KEYS: RefCell<HashSet<u64>> = RefCell::new(HashSet::new());
    /// Which `configure` names the folder in use: bumped each time the folder is handed over
    /// anew, so the `hello` that answers it can be told from an earlier one.
    static FOLDER_TOKEN: std::cell::Cell<i64> = const { std::cell::Cell::new(1) };
    /// Waiting for the helper to say it holds (or has let go), for a `hello` with a token, and
    /// for a file's SHA-256.
    static HOLDS: RefCell<Vec<(bool, OnHeld)>> = const { RefCell::new(Vec::new()) };
    static HELLOS: RefCell<Vec<(i64, OnHello)>> = const { RefCell::new(Vec::new()) };
    static HASHES: RefCell<HashMap<i64, OnHash>> = RefCell::new(HashMap::new());
}

type OnHeld = Box<dyn FnOnce(bool, &mut App)>;
type OnHello = Box<dyn FnOnce(Option<Vec<String>>, &mut App)>;
type OnHash = Box<dyn FnOnce(Option<String>, &mut App)>;

// MARK: - Starting again after the brain stops

/// How long the brain stays down before it's started again: after its first, second and third
/// stop inside `RESPAWN_WINDOW`. A fourth stop inside the window isn't followed by a start.
const RESPAWN_BACKOFF: [Duration; 3] = [Duration::from_secs(1), Duration::from_secs(5), Duration::from_secs(30)];
/// Stops older than this are forgotten.
const RESPAWN_WINDOW: Duration = Duration::from_secs(10 * 60);

/// What to do now that the brain has stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RespawnDecision {
    /// Start it again once this long has passed.
    RetryAfter(Duration),
    /// It keeps stopping: leave it stopped until Iris is opened again.
    Tripped,
    /// Iris stopped it itself (it's quitting): never start it again.
    Stopping,
}

/// When the brain is started again after it stops on its own. The model runs inside the brain
/// (llama.cpp in its process), so a model that aborts takes the brain with it, and without this
/// Iris would answer nothing until it's reopened.
///
/// The rule, counting stops in the last `RESPAWN_WINDOW` (10 minutes, this one included):
///
/// | stop | what happens                  |
/// |------|-------------------------------|
/// | 1st  | started again after 1 second  |
/// | 2nd  | started again after 5 seconds |
/// | 3rd  | started again after 30 seconds|
/// | 4th  | `Tripped`: not started again  |
///
/// So three starts are allowed, one per wait in `RESPAWN_BACKOFF`, and the fourth stop trips.
/// A stop exactly 10 minutes old still counts; one older is forgotten, so a brain that then runs
/// well is back to the 1 second wait. Once tripped it stays tripped (nothing is running to stop
/// again). After `shut_down` (Iris quitting) every stop is `Stopping` and no timer may start it.
///
/// From the 2nd stop on, the brain is started without the graphics card (`on_processor`), until
/// Iris is opened again: a fault only the card brings on would otherwise stop it the same way each
/// time, all the way to `Tripped`, on a PC whose processor answers fine (0.9.12 to 0.15.1 did).
/// One stop alone doesn't: that can be a PC waking up, or someone ending the helper by hand.
///
/// Each wait has a number (`epoch`): only the timer holding the current one may start the brain,
/// once, so two timers never start two brains.
#[derive(Debug)]
pub(crate) struct RespawnPolicy {
    /// When it stopped, oldest first, inside the window as of the last stop.
    stops: Vec<Instant>,
    tripped: bool,
    stopping: bool,
    /// Counts the waits: the number of the last one started.
    epoch: u64,
    /// The wait whose timer may still start the brain, if there is one.
    waiting: Option<u64>,
    /// It stopped twice in the window: started without the graphics card from now on.
    on_processor: bool,
}

impl RespawnPolicy {
    pub(crate) const fn new() -> Self {
        Self { stops: Vec::new(), tripped: false, stopping: false, epoch: 0, waiting: None, on_processor: false }
    }

    /// The brain stopped at `now` (or couldn't be started): what to do about it.
    pub(crate) fn crashed(&mut self, now: Instant) -> RespawnDecision {
        if self.stopping {
            return RespawnDecision::Stopping;
        }
        if self.tripped {
            return RespawnDecision::Tripped;
        }
        self.stops.retain(|t| now.saturating_duration_since(*t) <= RESPAWN_WINDOW);
        // Whatever was waiting to start it is void: this stop decides afresh.
        self.waiting = None;
        let Some(delay) = RESPAWN_BACKOFF.get(self.stops.len()).copied() else {
            self.tripped = true;
            return RespawnDecision::Tripped;
        };
        self.stops.push(now);
        self.on_processor |= self.stops.len() >= 2;
        self.epoch += 1;
        self.waiting = Some(self.epoch);
        RespawnDecision::RetryAfter(delay)
    }

    /// The number of the wait `crashed` just started, for the timer to hand back to `timer_fired`.
    pub(crate) fn epoch(&self) -> u64 {
        self.epoch
    }

    /// A wait is over: true when its timer may start the brain (it's the current wait, it hasn't
    /// started one already, the limit hasn't tripped and Iris isn't quitting).
    pub(crate) fn timer_fired(&mut self, epoch: u64) -> bool {
        if self.stopping || self.tripped || self.waiting != Some(epoch) {
            return false;
        }
        self.waiting = None;
        true
    }

    /// The brain stopped because the chosen drive was pulled from under it: started again after
    /// the first wait, and not counted towards "keeps stopping".
    pub(crate) fn stopped_for_drive(&mut self) -> RespawnDecision {
        if self.stopping {
            return RespawnDecision::Stopping;
        }
        if self.tripped {
            return RespawnDecision::Tripped;
        }
        self.epoch += 1;
        self.waiting = Some(self.epoch);
        RespawnDecision::RetryAfter(RESPAWN_BACKOFF[0])
    }

    /// Iris is stopping the brain itself: nothing starts it again.
    pub(crate) fn shut_down(&mut self) {
        self.stopping = true;
        self.waiting = None;
    }

    /// Whether the next start must leave the graphics card alone.
    pub(crate) fn on_processor(&self) -> bool {
        self.on_processor
    }

    pub(crate) fn is_tripped(&self) -> bool {
        self.tripped
    }
}

/// What a check hears when the brain isn't there. `keeps_stopping`: it won't be started again
/// until Iris is reopened, so Try again isn't offered.
pub(crate) fn gone_problem(keeps_stopping: bool) -> Problem {
    if keeps_stopping {
        return Problem {
            note: "i keep stopping. quit and reopen me".into(),
            lead: "Iris keeps stopping.".into(),
            detail: "Quit and reopen Iris.".into(),
            can_retry: false,
            circled: false,
            check_failed: true,
            why: CheckWhy::Model(ModelWhy::KeepsStopping),
            number: None,
        };
    }
    Problem {
        note: "iris couldn't keep running. try again?".into(),
        lead: "Iris stopped.".into(),
        detail: "Try again, or reopen Iris.".into(),
        can_retry: true,
        circled: false,
        check_failed: true,
        why: CheckWhy::HelperStopped,
        number: None,
    }
}

/// What a check hears when the chosen drive isn't connected (`ProblemNote(.away)`'s words).
pub fn away_problem(drive: &str) -> Problem {
    Problem {
        note: "i can't find my model's drive. plug it in?".into(),
        lead: crate::place::AWAY_LEAD.into(),
        detail: crate::place::away_sentence(drive),
        can_retry: false,
        circled: false,
        check_failed: true,
        why: CheckWhy::DriveAway,
        number: None,
    }
}

fn brain_gone_problem() -> Problem {
    gone_problem(RESPAWN.with(|p| p.borrow().is_tripped()))
}

/// The model's state once the brain keeps stopping: the slip and Settings say so, and what to do.
pub(crate) fn keeps_stopping_failure() -> ModelFailure {
    ModelFailure {
        kind: "stopped".into(),
        sentence: "Iris keeps stopping. Quit and reopen Iris.".into(),
        can_retry: false,
        why: ModelWhy::KeepsStopping,
        ..Default::default()
    }
}

/// Where the brain is: beside the app's own program in a bundle (`Contents/MacOS/iris-brain`),
/// `IRIS_BRAIN`, or the development build in `brain/`.
fn path() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("IRIS_BRAIN") {
        return Some(PathBuf::from(p));
    }
    let beside = std::env::current_exe().ok()?.with_file_name(format!("iris-brain{}", std::env::consts::EXE_SUFFIX));
    if beside.exists() {
        return Some(beside);
    }
    // A development run from the checkout (`cargo run`): the brain built in `brain/`. Only in
    // debug builds, so an app built for others names no folder on this Mac.
    #[cfg(debug_assertions)]
    {
        let dev = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("brain/.build/xcode/Build/Products/Release/iris-brain");
        if dev.exists() {
            return Some(dev);
        }
    }
    None
}

/// Sends a request over the active `BrainTransport`; returns false if the brain isn't running
/// or the transport failed.
fn send(v: Value) -> bool {
    let Ok(line) = serde_json::to_string(&v) else { return false };
    let transport = TRANSPORT.with(|t| t.borrow().clone());
    let Some(transport) = transport else { return false };
    transport.send(&line)
}

#[derive(Debug, Default, Deserialize)]
struct WireModelFailure {
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    sentence: Option<String>,
    #[serde(default, rename = "canRetry")]
    can_retry: Option<bool>,
    #[serde(default)]
    needed: Option<String>,
    #[serde(default)]
    free: Option<String>,
    #[serde(default)]
    drive: Option<String>,
    #[serde(default)]
    why: Option<String>,
    #[serde(default)]
    number: Option<i32>,
    #[serde(default)]
    part: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct WireModelInfo {
    #[serde(default)]
    id: Option<String>,
    #[serde(default, rename = "downloadSize")]
    download_size: Option<String>,
    #[serde(default, rename = "downloadBytes")]
    download_bytes: Option<u64>,
    #[serde(default, rename = "addonBytes")]
    addon_bytes: Option<u64>,
    #[serde(default, rename = "addonPaths")]
    addon_paths: Vec<String>,
    #[serde(default, rename = "modelBytes")]
    model_bytes: Option<u64>,
    #[serde(default)]
    downloaded: Option<bool>,
    #[serde(default)]
    busy: Option<bool>,
    #[serde(default, rename = "movedPaths")]
    moved_paths: Vec<String>,
    #[serde(default, rename = "ownPaths")]
    own_paths: Vec<String>,
    #[serde(default, rename = "largestFileBytes")]
    largest_file_bytes: Option<u64>,
    #[serde(default)]
    files: Vec<WireFile>,
}

#[derive(Debug, Default, Deserialize)]
struct WireFile {
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    bytes: Option<u64>,
    #[serde(default)]
    sha256: Option<String>,
}

/// Where the helper keeps the models, as its `hello` says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FolderNews {
    /// The `folderToken` of the `configure` this `hello` answers; none from an older helper.
    pub token: Option<i64>,
    /// The folder it uses is there (false: the chosen drive isn't connected).
    pub there: bool,
    pub folder: String,
    pub usual: String,
    /// It has let go of every file and refuses work (`hold`).
    pub held: bool,
}

#[derive(Debug, Default, Deserialize)]
struct WireResult {
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    segments: Vec<Vec<String>>,
    #[serde(default)]
    verdict: Option<String>,
    #[serde(default)]
    translated: Option<bool>,
    /// The draft's list lines that aren't in this tone's answer. Only sent when that's most of them.
    #[serde(default, rename = "lostLines")]
    lost_lines: Option<crate::model::LostLines>,
    #[serde(default, rename = "changedWords")]
    changed_words: Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
struct WireProblem {
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    lead: Option<String>,
    #[serde(default)]
    detail: Option<String>,
    #[serde(default, rename = "canRetry")]
    can_retry: Option<bool>,
    #[serde(default)]
    circled: Option<bool>,
    #[serde(default)]
    why: Option<String>,
    #[serde(default)]
    number: Option<i32>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
struct WireCapabilities {
    #[serde(default)]
    backend_id: Option<String>,
    #[serde(default)]
    supports_fast_prefetch: Option<bool>,
    #[serde(default)]
    recommended_partial_interval_ms: Option<u64>,
    #[serde(default)]
    recommended_prewarm_slots: Option<usize>,
    #[serde(default)]
    time_limit_scale: Option<f64>,
    #[serde(default)]
    supports_selftest: Option<bool>,
}

fn resolve_hello_capabilities(
    wire: Option<WireCapabilities>,
    legacy_backend: Option<String>,
    legacy_fast_prefetch: Option<bool>,
    light_mode: bool,
) -> Capabilities {
    let defaults = Capabilities::os_defaults(light_mode);
    let backend_id = wire
        .as_ref()
        .and_then(|c| c.backend_id.clone())
        .or(legacy_backend)
        .unwrap_or(defaults.backend_id);
    let supports_fast_prefetch = wire
        .as_ref()
        .and_then(|c| c.supports_fast_prefetch)
        .or(legacy_fast_prefetch)
        .unwrap_or(defaults.supports_fast_prefetch);
    let is_mlx = backend_id == "mlx";
    let is_llama = backend_id == "cpu" || backend_id == "vulkan";
    let fallback_interval = if is_mlx {
        16
    } else if is_llama {
        if light_mode { 120 } else { 90 }
    } else {
        defaults.recommended_partial_interval_ms
    };
    let fallback_slots = if !light_mode {
        6
    } else if is_mlx {
        1
    } else if is_llama {
        2
    } else {
        defaults.recommended_prewarm_slots
    };
    let fallback_scale = if is_mlx {
        1.0
    } else if is_llama {
        2.0
    } else {
        defaults.time_limit_scale
    };
    let fallback_selftest = if is_mlx {
        false
    } else if is_llama {
        true
    } else {
        defaults.supports_selftest
    };
    Capabilities {
        backend_id,
        supports_fast_prefetch,
        recommended_partial_interval_ms: wire
            .as_ref()
            .and_then(|c| c.recommended_partial_interval_ms)
            .unwrap_or(fallback_interval),
        recommended_prewarm_slots: wire
            .as_ref()
            .and_then(|c| c.recommended_prewarm_slots)
            .unwrap_or(fallback_slots),
        time_limit_scale: wire
            .as_ref()
            .and_then(|c| c.time_limit_scale)
            .unwrap_or(fallback_scale),
        supports_selftest: wire
            .as_ref()
            .and_then(|c| c.supports_selftest)
            .unwrap_or(fallback_selftest),
    }
}

fn active_capabilities(light_mode: bool) -> Capabilities {
    CAPABILITIES.with(|c| c.borrow().clone().unwrap_or_else(|| Capabilities::os_defaults(light_mode)))
}

/// Computes the partial-emit interval (ms) for a draft of `text_len` bytes from backend
/// capabilities, stepping fast backends (<33 ms) up to 33 ms on long (>800 B) drafts.
pub(crate) fn partial_interval_for_draft(caps: &Capabilities, text_len: usize) -> u64 {
    let base = caps.recommended_partial_interval_ms;
    if text_len > 800 && base < 33 { 33 } else { base }
}

/// Number of secondary tones to prewarm ahead of the starting tone for `caps`.
pub(crate) fn secondary_prewarm_count(caps: &Capabilities) -> usize {
    caps.recommended_prewarm_slots.saturating_sub(1)
}

#[derive(Debug, Deserialize)]
#[serde(tag = "event")]
enum WireEvent {
    #[serde(rename = "state")]
    State {
        #[serde(default)]
        state: Option<String>,
        #[serde(default)]
        model: Option<String>,
        #[serde(default)]
        fraction: Option<f64>,
        #[serde(default)]
        failure: Option<WireModelFailure>,
    },
    #[serde(rename = "hello")]
    Hello {
        #[serde(default)]
        models: Vec<WireModelInfo>,
        #[serde(default)]
        recommended: Option<String>,
        #[serde(default)]
        chosen: Option<String>,
        #[serde(default, alias = "fastPrefetch")]
        fast_prefetch: Option<bool>,
        #[serde(default)]
        backend: Option<String>,
        #[serde(default)]
        capabilities: Option<WireCapabilities>,
        #[serde(default, rename = "folderToken")]
        folder_token: Option<i64>,
        #[serde(default, rename = "folderThere")]
        folder_there: Option<bool>,
        #[serde(default)]
        folder: Option<String>,
        #[serde(default, rename = "usualFolder")]
        usual_folder: Option<String>,
        #[serde(default)]
        held: Option<bool>,
    },
    #[serde(rename = "held")]
    Held {
        #[serde(default)]
        on: Option<bool>,
    },
    #[serde(rename = "hashed")]
    Hashed {
        id: i64,
        #[serde(default)]
        sha256: Option<String>,
    },
    #[serde(rename = "partial")]
    Partial {
        id: i64,
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        kind: Option<String>,
    },
    #[serde(rename = "partial_delta")]
    PartialDelta {
        id: i64,
        #[serde(default)]
        offset: usize,
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        kind: Option<String>,
    },
    #[serde(rename = "finished")]
    Finished {
        id: i64,
        #[serde(default)]
        result: WireResult,
    },
    #[serde(rename = "failed")]
    Failed {
        id: i64,
        #[serde(default)]
        problem: WireProblem,
        #[serde(default, rename = "checkFailed")]
        check_failed: Option<bool>,
        /// Stopped for a newer check, not failed (`Event::Stopped`).
        #[serde(default)]
        stopped: Option<bool>,
    },
    /// What became of a model's extra file, for the record alone.
    #[serde(rename = "addon")]
    Addon {
        #[serde(default)]
        what: String,
        #[serde(default)]
        model: String,
        #[serde(default)]
        why: Option<String>,
        #[serde(default)]
        number: Option<i32>,
    },
    /// What Iris made of the graphics card, for the record alone.
    #[serde(rename = "card")]
    Card {
        #[serde(default)]
        what: String,
        #[serde(default)]
        days: u32,
        #[serde(default)]
        times: u32,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Debug)]
enum NewsEvent {
    State(Engine),
    Hello {
        models: Vec<ModelInfo>,
        recommended: Option<String>,
        chosen: Option<String>,
        fast_prefetch: bool,
        backend: String,
        capabilities: Option<WireCapabilities>,
        place: FolderNews,
    },
    Held(bool),
    /// What the helper did by itself, for the record: in line with the rest, so the record has it in the
    /// order it happened.
    Addon {
        what: String,
        model: String,
        why: Option<String>,
        number: Option<i32>,
    },
    Card {
        what: String,
        days: u32,
        times: u32,
    },
    Hashed {
        id: i64,
        sha256: Option<String>,
    },
    Partial {
        id: i64,
        text: String,
        is_patch: bool,
    },
    Finished {
        id: i64,
        answer: Answer,
        changed_words: usize,
    },
    Failed {
        id: i64,
        problem: Problem,
        stopped: bool,
    },
    /// Its pipe closed. On Windows, how it ended, if that could be read.
    Gone(Option<Ended>),
}

/// Applies a `partial_delta` `(offset, text)` onto `buf` at a valid UTF-8 char boundary,
/// clamping out-of-range or mid-codepoint offsets safely without ever panicking.
pub(crate) fn apply_partial_delta(buf: &mut String, offset: usize, text: &str) {
    let mut cut = offset.min(buf.len());
    while cut > 0 && !buf.is_char_boundary(cut) {
        cut -= 1;
    }
    buf.truncate(cut);
    buf.push_str(text);
}

/// Pushes a decoded event into `queue`, coalescing any unread earlier partial for the same check
/// `id` in place (and dropping earlier partials superseded by `Finished` or `Failed`).
fn push_news_coalesced(queue: &mut Vec<NewsEvent>, event: NewsEvent) {
    match event {
        NewsEvent::Partial { id, text, is_patch } => {
            if let Some(NewsEvent::Partial { text: prev, is_patch: prev_patch, .. }) =
                queue.iter_mut().rev().find(|e| matches!(e, NewsEvent::Partial { id: qid, .. } if *qid == id))
            {
                *prev = text;
                *prev_patch = is_patch;
                return;
            }
            queue.push(NewsEvent::Partial { id, text, is_patch });
        }
        NewsEvent::Finished { id, .. } | NewsEvent::Failed { id, .. } => {
            queue.retain(|e| !matches!(e, NewsEvent::Partial { id: qid, .. } if *qid == id));
            queue.push(event);
        }
        other => queue.push(other),
    }
}

/// Converts a single parsed `WireEvent` into a coalesced `NewsEvent`, maintaining per-check
/// delta reconstruction buffers on the reader thread.
/// A failed check always says something: a missing or blank note becomes `ProblemNote.unknown`'s
/// words, without "one more go?" when there's no Try again.
pub(crate) fn note_or_catch_all(note: Option<String>, can_retry: bool) -> String {
    match note {
        Some(n) if !n.trim().is_empty() => n,
        _ if can_retry => "couldn't finish that. one more go?".into(),
        _ => "couldn't finish that".into(),
    }
}

fn decode_wire_event(wire: WireEvent, accum: &mut HashMap<i64, String>, queue: &mut Vec<NewsEvent>) {
    match wire {
        WireEvent::State { state, model, fraction, failure } => {
            let model = model.unwrap_or_default();
            let engine = match state.as_deref().unwrap_or("") {
                "downloading" => Engine::Downloading { model, fraction: fraction.unwrap_or(0.0) },
                "loading" => Engine::Loading(model),
                "ready" => Engine::Ready(model),
                "failed" => {
                    let f = failure.unwrap_or_default();
                    Engine::Failed {
                        model,
                        failure: ModelFailure {
                            why: ModelWhy::from_code(f.why.as_deref().or(f.kind.as_deref()).unwrap_or("")),
                            number: f.number,
                            part: f.part.as_deref().and_then(Part::read),
                            kind: f.kind.unwrap_or_else(|| "other".into()),
                            sentence: f.sentence.unwrap_or_default(),
                            can_retry: f.can_retry.unwrap_or(true),
                            needed: f.needed.unwrap_or_default(),
                            free: f.free.unwrap_or_default(),
                            drive: f.drive.unwrap_or_default(),
                        },
                    }
                }
                _ => Engine::Idle,
            };
            push_news_coalesced(queue, NewsEvent::State(engine));
        }
        WireEvent::Hello { models, recommended, chosen, fast_prefetch, backend, capabilities, folder_token, folder_there, folder, usual_folder, held } => {
            let models = models
                .into_iter()
                .map(|m| ModelInfo {
                    id: m.id.unwrap_or_default(),
                    download_size: m.download_size.unwrap_or_default(),
                    download_bytes: m.download_bytes.unwrap_or(0),
                    addon_bytes: m.addon_bytes.unwrap_or(0),
                    addon_paths: m.addon_paths,
                    model_bytes: m.model_bytes.unwrap_or(0),
                    downloaded: m.downloaded.unwrap_or(false),
                    busy: m.busy.unwrap_or(false),
                    moved_paths: m.moved_paths,
                    own_paths: m.own_paths,
                    largest_file_bytes: m.largest_file_bytes.unwrap_or(0),
                    files: m.files.into_iter().filter_map(|f| Some((f.path?, f.bytes.unwrap_or(0), f.sha256))).collect(),
                })
                .collect();
            let place = FolderNews {
                token: folder_token,
                there: folder_there.unwrap_or(true),
                folder: folder.unwrap_or_default(),
                usual: usual_folder.unwrap_or_default(),
                held: held.unwrap_or(false),
            };
            let resolved_fast = capabilities
                .as_ref()
                .and_then(|c| c.supports_fast_prefetch)
                .or(fast_prefetch)
                .unwrap_or(false);
            let resolved_backend = capabilities
                .as_ref()
                .and_then(|c| c.backend_id.clone())
                .or(backend)
                .unwrap_or_default();
            push_news_coalesced(
                queue,
                NewsEvent::Hello {
                    models,
                    recommended,
                    chosen,
                    fast_prefetch: resolved_fast,
                    backend: resolved_backend,
                    capabilities,
                    place,
                },
            );
        }
        WireEvent::Partial { id, text, kind } => {
            let text = text.unwrap_or_default();
            let is_patch = kind.as_deref() == Some("patch");
            if accum.len() >= 16 && !accum.contains_key(&id) {
                accum.retain(|&k, _| k + 16 > id);
            }
            let buf = accum.entry(id).or_default();
            buf.clear();
            buf.push_str(&text);
            push_news_coalesced(queue, NewsEvent::Partial { id, text, is_patch });
        }
        WireEvent::PartialDelta { id, offset, text, kind } => {
            let delta = text.unwrap_or_default();
            let is_patch = kind.as_deref() == Some("patch");
            if accum.len() >= 16 && !accum.contains_key(&id) {
                accum.retain(|&k, _| k + 16 > id);
            }
            let buf = accum.entry(id).or_default();
            apply_partial_delta(buf, offset, &delta);
            // Reuse queued String buffer in-place if a partial for `id` is already unread.
            if let Some(NewsEvent::Partial { text: prev, is_patch: prev_patch, .. }) =
                queue.iter_mut().rev().find(|e| matches!(e, NewsEvent::Partial { id: qid, .. } if *qid == id))
            {
                prev.clear();
                prev.push_str(buf);
                *prev_patch = is_patch;
            } else {
                queue.push(NewsEvent::Partial { id, text: buf.clone(), is_patch });
            }
        }
        WireEvent::Finished { id, result } => {
            accum.remove(&id);
            let changed_words = result.changed_words.unwrap_or(0) as usize;
            let answer = answer_from_wire(result);
            push_news_coalesced(queue, NewsEvent::Finished { id, answer, changed_words });
        }
        WireEvent::Failed { id, problem, check_failed, stopped } => {
            accum.remove(&id);
            let can_retry = problem.can_retry.unwrap_or(false);
            let p = Problem {
                note: note_or_catch_all(problem.note, can_retry),
                lead: problem.lead.unwrap_or_default(),
                detail: problem.detail.unwrap_or_default(),
                can_retry,
                circled: problem.circled.unwrap_or(false),
                check_failed: check_failed.unwrap_or(false),
                why: CheckWhy::from_code(problem.why.as_deref().unwrap_or("")),
                number: problem.number,
            };
            push_news_coalesced(queue, NewsEvent::Failed { id, problem: p, stopped: stopped.unwrap_or(false) });
        }
        WireEvent::Held { on } => queue.push(NewsEvent::Held(on.unwrap_or(true))),
        WireEvent::Addon { what, model, why, number } => queue.push(NewsEvent::Addon { what, model, why, number }),
        WireEvent::Card { what, days, times } => queue.push(NewsEvent::Card { what, days, times }),
        WireEvent::Hashed { id, sha256 } => queue.push(NewsEvent::Hashed { id, sha256 }),
        WireEvent::Unknown => {}
    }
}

/// Starts the brain and listens to it. The `Brain` entity goes in a global.
pub fn start(cx: &mut App) {
    APP.with(|a| *a.borrow_mut() = Some(cx.to_async()));
    // Where the models are kept, found before the helper is told (`configure`).
    crate::live_place::start(cx);
    let light_mode = crate::app::with_settings(|s| s.light_mode_active());
    let brain = cx.new(|_| Brain {
        engine: Engine::Idle,
        load: LoadClock::default(),
        models: vec![],
        recommended: None,
        chosen: None,
        alive: false,
        fast_prefetch: false,
        backend: String::new(),
        capabilities: Capabilities::os_defaults(light_mode),
        place: FolderNews { there: true, ..Default::default() },
    });
    cx.set_global(BrainHandle(brain.clone()));
    // `--mock-answers`: no brain, canned answers (`mock.rs`).
    if crate::mock::on() {
        return crate::mock::start(&brain, cx);
    }
    crate::stay_awake::watch(&brain, cx);
    RESPAWN.with(|p| *p.borrow_mut() = RespawnPolicy::new());
    if !launch(&brain, false, cx) {
        after_stop(None, &brain, cx);
    }
}

/// Starts the brain's program and listens to it: its pipes, its reader thread and the task that
/// hands its news to the main thread, then `hello` and the settings. False if it couldn't be
/// started. `again`: it stopped and is being started afresh, for the same `Brain` entity (so
/// everything watching it carries on), with the settings it last had.
fn launch(brain: &Entity<Brain>, again: bool, cx: &mut App) -> bool {
    let Some(path) = path() else {
        eprintln!("brain: not found (build it with gpui/brain/build.sh)");
        record::say(Line::HelperNotStarted { error: None });
        return false;
    };
    let mut cmd = Command::new(&path);
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit());
    // MLX finds its Metal shaders beside the brain (the bundle's Resources, or its build folder).
    if let Some(dir) = path.parent() {
        cmd.current_dir(dir);
    }
    // Only the Windows engine reads this; the Mac's has no processor-only way.
    if RESPAWN.with(|p| p.borrow().on_processor()) {
        eprintln!("brain: it stopped twice; starting it without the graphics card");
        cmd.env("IRIS_LLAMA_GPU", "off");
    }
    UNTOLD.with(|u| u.borrow().tell(&mut cmd));
    // Windows: no console window for the brain (or the llama.cpp server it starts), and its log
    // in a file (brain.log beside the settings), since a windowed app has no stderr to share.
    // A brain started again adds to the log: what the one before it said as it stopped is the
    // part worth reading.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let home = crate::store::home();
        let _ = std::fs::create_dir_all(&home);
        let mut open = std::fs::OpenOptions::new();
        open.create(true);
        if again {
            open.append(true);
        } else {
            open.write(true).truncate(true);
        }
        if let Ok(log) = open.open(home.join("brain.log")) {
            cmd.stderr(log);
        }
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("brain: can't start {}: {e}", path.display());
            record::say(Line::HelperNotStarted { error: e.raw_os_error() });
            return false;
        }
    };
    record::say(Line::HelperStarted { card_off: cfg!(windows) && RESPAWN.with(|p| p.borrow().on_processor()) });
    UNTOLD.with(|u| u.borrow_mut().told());
    #[cfg(windows)]
    windows_job::hold(&child);
    let stdout = child.stdout.take().unwrap();
    let stdin = child.stdin.take();
    let transport: Arc<dyn BrainTransport> = Arc::new(StdioBrainTransport::new(stdin, child));
    // Weak: the reader must not keep the pipe to the helper open.
    let ending = Arc::downgrade(&transport);
    TRANSPORT.with(|t| *t.borrow_mut() = Some(transport));
    let generation = LAUNCHED.with(|g| {
        g.set(g.get() + 1);
        g.get()
    });
    brain.update(cx, |b, cx| {
        b.alive = true;
        cx.notify();
    });
    let queue: Arc<Mutex<Vec<NewsEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let queue_reader = queue.clone();
    let signal = Arc::new(WakeSignal::new());
    let signal_reader = signal.clone();
    std::thread::spawn(move || {
        let mut accum: HashMap<i64, String> = HashMap::new();
        let dictionary = crate::names::Dictionary::default();
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let trimmed = line.trim_end_matches(['\r', '\n']);
                    if trimmed.is_empty() {
                        continue;
                    }
                    match serde_json::from_str::<WireEvent>(trimmed) {
                        Ok(mut wire) => {
                            // Before the queue is locked: a dictionary takes a moment to open.
                            if let WireEvent::Finished { result, .. } = &mut wire {
                                keep_names(result, &|word| dictionary.knows(word));
                            }
                            let mut q = queue_reader.lock().unwrap_or_else(|e| e.into_inner());
                            decode_wire_event(wire, &mut accum, &mut q);
                            drop(q);
                            signal_reader.notify();
                        }
                        // How much, never what: it can hold somebody's text.
                        Err(_) => {
                            eprintln!("brain: not JSON: {} bytes", trimmed.len());
                            record::say(Line::HelperGarbled { bytes: trimmed.len() as u32 });
                        }
                    }
                }
            }
        }
        // Read here, before `stopped` ends whatever is left of it. Only Windows' codes are known.
        let ended = if cfg!(windows) { ending.upgrade().and_then(|t| t.ended()) } else { None };
        queue_reader.lock().unwrap_or_else(|e| e.into_inner()).push(NewsEvent::Gone(ended));
        signal_reader.notify();
    });
    // Event-driven wakeup on the main thread: 0ms polling delay and zero idle wakeups.
    let brain_for_pump = brain.clone();
    cx.spawn(async move |cx| {
        loop {
            signal.wait().await;
            let news = {
                let mut q = queue.lock().unwrap_or_else(|e| e.into_inner());
                std::mem::take(&mut *q)
            };
            if !news.is_empty() {
                let mut gone = false;
                let mut ended = None;
                let mut stale = false;
                let _ = cx.update(|cx| {
                    if LAUNCHED.with(|g| g.get()) != generation {
                        stale = true;
                        return;
                    }
                    for ev in news {
                        if let NewsEvent::Gone(how) = &ev {
                            ended = *how;
                        }
                        gone |= handle_news(ev, &brain_for_pump, cx);
                    }
                    if gone {
                        stopped(generation, ended, &brain_for_pump, cx);
                    }
                });
                if gone || stale {
                    return;
                }
            }
        }
    })
    .detach();
    // `configure` immediately replies with `hello`, so sending a separate `hello` beforehand
    // would only double-scan model files on disk and fire `watch_brain_boot` before `configure`
    // applies the user's chosen model and settings.
    match LAST_CONFIGURE.with(|c| c.borrow().clone()) {
        Some(last) if again => {
            send(last);
        }
        _ => configure(cx),
    }
    true
}

/// Closes the active `BrainTransport` (its pipe and child process, if any).
fn release() {
    if let Some(transport) = TRANSPORT.with(|t| t.borrow_mut().take()) {
        transport.close();
    }
}

/// The brain started as number `generation` has gone: it crashed, was ended, or Iris stopped it.
fn stopped(generation: u64, ended: Option<Ended>, brain: &Entity<Brain>, cx: &mut App) {
    // An earlier one's news, arriving after a newer one started: the newer one stays.
    if LAUNCHED.with(|g| g.get()) != generation {
        return;
    }
    match ended {
        Some(e) => eprintln!("brain: gone, exit code {:#010X} (process {})", e.code, e.pid),
        None => eprintln!("brain: gone"),
    }
    release();
    let next = after_stop(ended, brain, cx);
    // Where in the engine it ended isn't known.
    crate::brain_record::helper_stopped(next, RESPAWN.with(|p| p.borrow().on_processor()), ended.map(|e| e.code), None);
}

/// The brain isn't running (it went, or couldn't be started again): everything waiting on it
/// hears so at once, and `RespawnPolicy` says whether and when it's started again. `ended`: how it
/// went, when Windows says.
fn after_stop(ended: Option<Ended>, brain: &Entity<Brain>, cx: &mut App) -> RespawnDecision {
    PREWARM_PENDING.with(|p| p.set(false));
    READY_MODEL.with(|m| *m.borrow_mut() = None);
    WARMED_KEYS.with(|w| w.borrow_mut().clear());
    CAPABILITIES.with(|c| *c.borrow_mut() = None);
    // Decided before the checks hear: the stop that trips the limit says to reopen Iris, not to
    // try again.
    // The chosen drive was pulled with the model in use: that takes the helper with it, and
    // isn't Iris "stopping". Asked of the drive itself, now, not of the last time it was looked at.
    let drive_gone = crate::live_place::drive_gone_now(cx);
    UNTOLD.with(|u| u.borrow_mut().hear(ended, drive_gone.is_some()));
    let decision = RESPAWN.with(|p| {
        let mut p = p.borrow_mut();
        if drive_gone.is_some() { p.stopped_for_drive() } else { p.crashed(Instant::now()) }
    });
    brain.update(cx, |b, cx| {
        b.alive = false;
        let downloading_model = match &b.engine {
            Engine::Downloading { model, .. } => Some(model.clone()),
            _ => None,
        };
        // The model went with the brain: one started again has nothing loaded, and says so itself
        // (`state`) when it loads, which is also what fills the prompt in ahead again. If a
        // download was interrupted by a crash, tell the user instead of silently resetting.
        let engine = match decision {
            // told: brain_record::model, on every new state
            RespawnDecision::Tripped => Engine::Failed { model: String::new(), failure: keeps_stopping_failure() },
            _ if drive_gone.is_some() => Engine::Idle,
            // told: brain_record::model, on every new state
            _ if downloading_model.is_some() => Engine::Failed {
                model: downloading_model.unwrap_or_default(),
                failure: ModelFailure {
                    kind: "other".into(),
                    sentence: "Iris stopped while downloading. Try again; it picks up where it stopped.".into(),
                    can_retry: true,
                    why: ModelWhy::HelperStopped,
                    ..Default::default()
                },
            },
            _ => Engine::Idle,
        };
        b.set_engine(engine, cx);
    });
    // Fail any in-flight checks so panels don't spin forever and Quick Fix doesn't wedge.
    let pending: Vec<(i64, OnEvent)> = CHECKS.with(|c| c.borrow_mut().drain().collect());
    let problem = match &drive_gone {
        Some(drive) => away_problem(drive),
        None => brain_gone_problem(),
    };
    fail_waiters(cx);
    for (id, mut cb) in pending {
        let event = Event::Failed(problem.clone());
        crate::brain_record::heard(id, &event);
        cb(event, cx);
    }
    match decision {
        RespawnDecision::RetryAfter(delay) => {
            eprintln!("brain: starting it again in {} s", delay.as_secs());
            respawn_after(delay, brain, cx);
        }
        RespawnDecision::Tripped => eprintln!("brain: it keeps stopping; not starting it again until Iris is reopened"),
        RespawnDecision::Stopping => {}
    }
    decision
}

/// Starts the brain again once `delay` has passed, unless by then Iris is quitting, a later stop
/// has its own timer, or a brain is already running.
fn respawn_after(delay: Duration, brain: &Entity<Brain>, cx: &mut App) {
    let epoch = RESPAWN.with(|p| p.borrow().epoch());
    let brain = brain.clone();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(delay).await;
        let _ = cx.update(|cx| {
            if !RESPAWN.with(|p| p.borrow_mut().timer_fired(epoch)) || brain.read(cx).alive {
                return;
            }
            // Couldn't be started: no news will ever come from it, so it counts as another stop
            // here, and the waits and the limit hold for this too.
            if !launch(&brain, true, cx) {
                after_stop(None, &brain, cx);
            }
        });
    })
    .detach();
}

// Queued background tone prewarms when `.ready` arrived while a cold check was already running.
thread_local! {
    static PREWARM_PENDING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn prewarm_key(mode: &Mode, glossary: &[String], style_rules: &[String]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |bytes: &[u8]| {
        for &b in bytes {
            h ^= b as u64;
            h = h.wrapping_mul(0x100_0000_01b3);
        }
        h ^= 0xFF;
        h = h.wrapping_mul(0x100_0000_01b3);
    };
    feed(mode.id.as_bytes());
    feed(mode.instruction.as_bytes());
    for g in glossary {
        feed(g.as_bytes());
    }
    feed(b"\x01");
    for r in style_rules {
        feed(r.as_bytes());
    }
    h
}

fn prewarm_shown_tones() {
    WARMED_KEYS.with(|w| w.borrow_mut().clear());
    let s = crate::app::settings();
    let list = crate::tones::ToneList::from_settings(&s);
    let tones = list.shown();
    let starting = list.starting_for(None);
    let first = tones.iter().find(|m| m.id == starting).cloned().unwrap_or_else(Mode::fix);
    // Prewarm secondary tones FIRST and `first` (Fix / starting tone) LAST so `first` is always
    // the most-recently-used resident prefix slot and is never LRU-evicted by later tones.
    // Slot budget comes from the active backend's reported `capabilities.recommended_prewarm_slots`.
    let caps = active_capabilities(s.light_mode_active());
    let secondary_slots = secondary_prewarm_count(&caps);
    for m in tones.iter().filter(|m| m.id != first.id).take(secondary_slots) {
        prewarm(m);
    }
    prewarm(&first);
}

fn flush_pending_prewarms(cx: &App) {
    let idle = CHECKS.with(|c| c.borrow().is_empty());
    if !idle || !PREWARM_PENDING.with(|p| p.get()) {
        return;
    }
    if let Some(brain) = get(cx)
        && matches!(brain.read(cx).engine, Engine::Ready(_))
    {
        PREWARM_PENDING.with(|p| p.set(false));
        prewarm_shown_tones();
    }
}

/// One piece of news. True when the brain has gone (its caller then calls `stopped`).
fn handle_news(ev: NewsEvent, brain: &Entity<Brain>, cx: &mut App) -> bool {
    match ev {
        NewsEvent::State(engine) => {
            // Ready: fill in the fixed part of the prompt for the tone the panel opens on, as the
            // Swift app does, so the first check doesn't pay for it. If a cold check is already
            // generating, defer until it finishes so Engine.prewarm doesn't bail on activeGenerations > 0.
            let became_ready = matches!(engine, Engine::Ready(_)) && !matches!(brain.read(cx).engine, Engine::Ready(_));
            match &engine {
                Engine::Ready(m) => {
                    let changed_model = READY_MODEL.with(|r| r.borrow().as_deref() != Some(m.as_str()));
                    if changed_model {
                        READY_MODEL.with(|r| *r.borrow_mut() = Some(m.clone()));
                        WARMED_KEYS.with(|w| w.borrow_mut().clear());
                    }
                }
                _ => {
                    PREWARM_PENDING.with(|p| p.set(false));
                    READY_MODEL.with(|r| *r.borrow_mut() = None);
                    WARMED_KEYS.with(|w| w.borrow_mut().clear());
                }
            }
            brain.update(cx, |b, cx| b.set_engine(engine, cx));
            if became_ready {
                if CHECKS.with(|c| c.borrow().is_empty()) {
                    prewarm_shown_tones();
                } else {
                    PREWARM_PENDING.with(|p| p.set(true));
                }
            }
        }
        NewsEvent::Hello { models, recommended, chosen, fast_prefetch, backend, capabilities, place } => {
            let light = crate::app::with_settings(|s| s.light_mode_active());
            let caps = resolve_hello_capabilities(
                capabilities,
                if backend.is_empty() { None } else { Some(backend) },
                Some(fast_prefetch),
                light,
            );
            CAPABILITIES.with(|c| *c.borrow_mut() = Some(caps.clone()));
            brain.update(cx, |b, cx| {
                b.models = models;
                b.recommended = recommended;
                b.chosen = chosen;
                b.fast_prefetch = caps.supports_fast_prefetch;
                b.backend = caps.backend_id.clone();
                b.capabilities = caps;
                b.place = place.clone();
                cx.notify();
            });
            heard_hello(&place, brain, cx);
            crate::live_place::heard_hello(cx);
        }
        NewsEvent::Held(on) => heard_held(on, brain, cx),
        NewsEvent::Addon { what, model, why, number } => crate::brain_record::addon(&what, &model, why.as_deref(), number),
        NewsEvent::Card { what, days, times } => crate::brain_record::card(&what, days, times),
        NewsEvent::Hashed { id, sha256 } => {
            if let Some(done) = HASHES.with(|h| h.borrow_mut().remove(&id)) {
                done(sha256, cx);
            }
        }
        NewsEvent::Partial { id, text, is_patch } => {
            let event = if is_patch { Event::PartialPatch(text) } else { Event::Partial(text) };
            deliver(id, event, cx);
        }
        NewsEvent::Finished { id, answer, changed_words } => {
            deliver(id, Event::Finished(answer, changed_words), cx);
        }
        NewsEvent::Failed { id, problem, stopped } => {
            deliver(id, if stopped { Event::Stopped(problem) } else { Event::Failed(problem) }, cx);
        }
        // Its reader thread's last word (the pipe closed): `stopped` takes it from there.
        NewsEvent::Gone(_) => return true,
    }
    false
}

/// Someone is still listening for check `id` (it hasn't finished or been cancelled).
pub fn waiting(id: i64) -> bool {
    CHECKS.with(|c| c.borrow().contains_key(&id)) || PENDING_REPLAY.with(|p| p.borrow().contains(&id))
}

/// Hands check `id`'s news to whoever asked (nobody, once it's finished or cancelled).
pub fn deliver(id: i64, event: Event, cx: &mut App) {
    crate::brain_record::heard(id, &event);
    let last = !matches!(event, Event::Partial(_) | Event::PartialPatch(_));
    let cb = CHECKS.with(|c| c.borrow_mut().remove(&id));
    if let Some(mut cb) = cb {
        let prev = DELIVERING.with(|d| d.replace(Some((id, false))));
        cb(event, cx);
        let cancelled = DELIVERING.with(|d| {
            let cur = d.replace(prev);
            cur.is_some_and(|(_, c)| c)
        });
        if !last && !cancelled {
            CHECKS.with(|c| c.borrow_mut().insert(id, cb));
        }
    }
    if last {
        flush_pending_prewarms(cx);
    }
}

/// Puts back people's names a Fix changed (`names.rs`), as if the model had left them alone.
fn keep_names(r: &mut WireResult, knows: &dyn Fn(&str) -> bool) {
    if r.mode.as_deref() != Some("fix") || r.translated == Some(true) {
        return;
    }
    let Some((segments, _)) = crate::names::keep(&segments_from_wire(&r.segments), knows) else { return };
    r.text = Some(crate::model::answer_text(&segments));
    r.changed_words = Some(crate::mock::changed_words(&segments) as u64);
    if segments.iter().all(|s| matches!(s, Seg::Same(_))) {
        r.verdict = Some("unchanged".into());
    }
    r.segments = segments
        .into_iter()
        .map(|seg| {
            let kind = match seg {
                Seg::Same(_) => "same",
                Seg::Removed(_) => "removed",
                Seg::Added(_) => "added",
            };
            vec![kind.to_string(), seg.text().to_string()]
        })
        .collect();
}

fn segments_from_wire(wire: &[Vec<String>]) -> Vec<Seg> {
    wire.iter()
        .filter_map(|pair| {
            let [kind, text, ..] = pair.as_slice() else { return None };
            Some(match kind.as_str() {
                "added" => Seg::Added(text.clone()),
                "removed" => Seg::Removed(text.clone()),
                _ => Seg::Same(text.clone()),
            })
        })
        .collect()
}

fn answer_from_wire(r: WireResult) -> Answer {
    let segments = segments_from_wire(&r.segments);
    // Neighbouring fixes a mark each, so each can be turned off on its own.
    let segments = crate::model::one_mark_each(segments);
    let verdict = match r.verdict.as_deref() {
        Some("unchanged") => Some(Verdict::Unchanged),
        Some("minor") => Some(Verdict::Minor),
        Some("heavy") => Some(Verdict::Heavy),
        _ => None,
    };
    let (fix, translated) = (r.mode.as_deref() == Some("fix"), r.translated.unwrap_or(false));
    // Only an English Fix leaves a word the writer might put back.
    let keep = if fix && !translated { crate::model::could_be_meant(&segments) } else { vec![] };
    let mut answer = Answer::with(fix, r.text.unwrap_or_default(), segments, verdict, translated, keep);
    answer.lost_lines = r.lost_lines;
    answer
}

// MARK: - Asking

/// Hands the settings the brain needs to it: the model, when to free memory, and light mode.
pub fn configure(cx: &mut App) {
    // A `configure` ends a hold, and a move's files are only safe to rename while the helper holds
    // off: a setting changed mid-move (a learned word, another model) is told once the move ends.
    let _ = cx;
    if waits_for_move(crate::live_place::running()) {
        return;
    }
    send_configure();
}

thread_local! {
    /// A `configure` asked for while the models were moving, still to send.
    static CONFIGURE_WAITS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether a `configure` asked for now must wait (`moving`: a move is under way), remembering
/// that it did.
fn waits_for_move(moving: bool) -> bool {
    if moving {
        CONFIGURE_WAITS.with(|w| w.set(true));
    }
    moving
}

/// The move ended: whatever changed meanwhile is told now.
pub fn move_ended(cx: &mut App) {
    if CONFIGURE_WAITS.with(|w| w.replace(false)) {
        configure(cx);
    }
}

fn send_configure() {
    CONFIGURE_WAITS.with(|w| w.set(false));
    WARMED_KEYS.with(|w| w.borrow_mut().clear());
    let s = crate::app::settings();
    let request = json!({
        "op": "configure", "model": s.model, "idleMinutes": s.idle_minutes, "onboarded": s.onboarded, "lightMode": s.light_mode_active(),
        // The folder the models are in (null: the usual place), and which `configure` this is,
        // so a `hello` can be told from one that answered an earlier folder.
        "modelFolder": crate::live_place::wire(), "folderToken": FOLDER_TOKEN.with(|t| t.get()),
    });
    // Kept whether or not it's heard now: a brain started again (`launch`) is handed the last
    // one, so a change made while it was down still reaches it.
    LAST_CONFIGURE.with(|c| *c.borrow_mut() = Some(request.clone()));
    send(request);
}

/// Surfaces a clear failure if a user-triggered model command couldn't reach a dead brain.
fn report_send_failed(detail: &'static str) {
    APP.with(|a| {
        if let Some(acx) = a.borrow().as_ref() {
            let acx = acx.clone();
            acx.clone()
                .foreground_executor()
                .spawn(async move {
                    let _ = acx.update(|cx| {
                        let tripped = RESPAWN.with(|p| p.borrow().is_tripped());
                        let failure = if tripped {
                            keeps_stopping_failure()
                        } else {
                            ModelFailure {
                                kind: "other".into(),
                                sentence: detail.into(),
                                can_retry: true,
                                why: ModelWhy::HelperStopped,
                                ..Default::default()
                            }
                        };
                        if let Some(brain) = get(cx) {
                            brain.update(cx, |b, cx| {
                                b.set_engine(Engine::Failed { model: String::new(), failure }, cx);
                            });
                        }
                    });
                })
                .detach();
        }
    });
}

/// Loads the model (downloading it only when `allow_download`).
pub fn load(allow_download: bool) {
    // Nothing downloads into a folder that's being left (the screens hide the buttons; this is
    // for a press that was already on its way).
    if allow_download && crate::live_place::running() {
        return;
    }
    if !send(json!({"op": "load", "allowDownload": allow_download})) {
        report_send_failed("Iris stopped. Try again in a moment, or reopen Iris.");
    }
}

/// Deletes the model `id` from disk (`ModelDialogs.delete`); the brain lets go of it first if
/// it's the chosen one, then says which models are on disk.
pub fn delete(id: &str) {
    // Nothing is deleted from under a move.
    if crate::live_place::running() {
        return;
    }
    if !send(json!({"op": "delete", "model": id})) {
        report_send_failed("Iris stopped before it could delete the model. Reopen Iris and try again.");
    }
}

pub fn unload() {
    send(json!({"op": "unload"}));
}

// MARK: - The folder the models are in

/// Hands the helper the folder as it stands now (`live_place::wire`) under a new token, and
/// calls `done` with the models whole in it once the `hello` for that token arrives (none: the
/// helper stopped first). A `configure` also ends a hold.
pub fn configure_folder(done: impl FnOnce(Option<Vec<String>>, &mut App) + 'static, cx: &mut App) {
    let token = FOLDER_TOKEN.with(|t| {
        t.set(t.get() + 1);
        t.get()
    });
    HELLOS.with(|h| h.borrow_mut().push((token, Box::new(done))));
    // The move's own: sent at once, carrying every setting as it is now.
    send_configure();
    if crate::mock::on() {
        crate::mock::configured(token, cx);
    } else if TRANSPORT.with(|t| t.borrow().is_none()) {
        fail_waiters(cx);
    }
}

/// Asks the helper to let go of every file and refuse work (`on`), or to carry on. `done` hears
/// whether it did.
pub fn hold(on: bool, done: impl FnOnce(bool, &mut App) + 'static, cx: &mut App) {
    if crate::mock::on() {
        return crate::mock::hold(on, Box::new(done), cx);
    }
    HOLDS.with(|h| h.borrow_mut().push((on, Box::new(done))));
    if !send(json!({"op": "hold", "on": on})) {
        fail_waiters(cx);
    }
}

/// Asks the helper to look at its folder again (a drive came or went) and say `hello`.
pub fn refresh(cx: &mut App) {
    if crate::mock::on() {
        return crate::mock::configured(FOLDER_TOKEN.with(|t| t.get()), cx);
    }
    send(json!({"op": "refresh"}));
}

/// A file's SHA-256, from the helper (none: it couldn't read it, or stopped).
pub fn hash(path: &std::path::Path, done: impl FnOnce(Option<String>, &mut App) + 'static, cx: &mut App) {
    if crate::mock::on() {
        let sum = crate::model_move::sha256_of(path);
        return done(sum, cx);
    }
    let id = NEXT.with(|n| {
        let mut n = n.borrow_mut();
        *n += 1;
        *n
    });
    HASHES.with(|h| h.borrow_mut().insert(id, Box::new(done)));
    if !send(json!({"op": "hash", "id": id, "path": path.to_string_lossy()})) {
        fail_waiters(cx);
    }
}

/// The stand-in helper's `hello` (`mock.rs`): the same news, heard the same way.
pub fn stand_in_hello(models: Vec<ModelInfo>, place: FolderNews, cx: &mut App) {
    let Some(brain) = get(cx) else { return };
    brain.update(cx, |b, cx| {
        b.models = models;
        b.place = place.clone();
        cx.notify();
    });
    heard_hello(&place, &brain, cx);
    crate::live_place::heard_hello(cx);
}

/// A `hello`: whoever waited for this folder's (or an earlier one's, now moot) hears.
fn heard_hello(place: &FolderNews, brain: &Entity<Brain>, cx: &mut App) {
    let Some(token) = place.token else { return };
    let ready: Vec<OnHello> = HELLOS.with(|h| {
        let mut h = h.borrow_mut();
        let (now, later): (Vec<_>, Vec<_>) = std::mem::take(&mut *h).into_iter().partition(|(t, _)| *t <= token);
        *h = later;
        now.into_iter().map(|(_, cb)| cb).collect()
    });
    if ready.is_empty() {
        return;
    }
    let whole: Vec<String> = brain.read(cx).models.iter().filter(|m| m.downloaded).map(|m| m.id.clone()).collect();
    for cb in ready {
        cb(Some(whole.clone()), cx);
    }
}

fn heard_held(on: bool, brain: &Entity<Brain>, cx: &mut App) {
    brain.update(cx, |b, cx| {
        b.place.held = on;
        cx.notify();
    });
    let ready: Vec<OnHeld> = HOLDS.with(|h| {
        let mut h = h.borrow_mut();
        let (now, later): (Vec<_>, Vec<_>) = std::mem::take(&mut *h).into_iter().partition(|(want, _)| *want == on);
        *h = later;
        now.into_iter().map(|(_, cb)| cb).collect()
    });
    for cb in ready {
        cb(true, cx);
    }
}

/// The helper stopped (or can't be reached): nobody waits on it for a hold or a hash. A `hello`
/// is still waited for: the helper started again is handed the same folder and answers.
fn fail_waiters(cx: &mut App) {
    for (_, cb) in HOLDS.with(|h| std::mem::take(&mut *h.borrow_mut())) {
        cb(false, cx);
    }
    for (_, cb) in HASHES.with(|h| std::mem::take(&mut *h.borrow_mut())) {
        cb(None, cx);
    }
    if TRANSPORT.with(|t| t.borrow().is_none()) && RESPAWN.with(|p| p.borrow().is_tripped()) {
        for (_, cb) in HELLOS.with(|h| std::mem::take(&mut *h.borrow_mut())) {
            cb(None, cx);
        }
    }
}

struct EarlyState {
    events: Vec<Event>,
}

/// An in-flight check dispatched BEFORE `cx.open_window` so LLM prefill overlaps OS window &
/// swapchain creation. Buffers any events arriving before `attach`, replays them strictly in
/// order via `cx.defer` (respecting `cancel`), and automatically cancels on `Drop` if never
/// attached.
pub struct EarlyCheck {
    id: Option<i64>,
    state: std::rc::Rc<RefCell<EarlyState>>,
}

impl EarlyCheck {
    /// Attaches the mounted view's callback to this in-flight check and replays any buffered
    /// early events on the next turn (safe to call inside `cx.new` before the entity is mounted).
    pub fn attach(mut self, on: impl FnMut(Event, &mut App) + 'static, cx: &mut App) -> i64 {
        let id = self.id.take().expect("EarlyCheck already attached");
        let has_buffered = !self.state.borrow().events.is_empty();
        if !has_buffered {
            CHECKS.with(|c| {
                c.borrow_mut().insert(id, Box::new(on));
            });
            return id;
        }
        // Keep the buffering closure in `CHECKS[id]` until the deferred replay runs so any live
        // event arriving between `attach()` and `cx.defer()` appends in strict order instead of
        // overtaking the buffered events.
        PENDING_REPLAY.with(|p| p.borrow_mut().insert(id));
        let state = self.state.clone();
        cx.defer(move |cx| {
            if !PENDING_REPLAY.with(|p| p.borrow_mut().remove(&id)) {
                return;
            }
            CHECKS.with(|c| {
                c.borrow_mut().insert(id, Box::new(on));
            });
            let buffered = std::mem::take(&mut state.borrow_mut().events);
            for ev in buffered {
                deliver(id, ev, cx);
            }
        });
        id
    }
}

impl Drop for EarlyCheck {
    fn drop(&mut self) {
        if let Some(id) = self.id.take() {
            cancel(id);
        }
    }
}

fn push_early_event(events: &mut Vec<Event>, event: Event) {
    match event {
        Event::Partial(_) | Event::PartialPatch(_) => {
            if matches!(events.last(), Some(Event::Partial(_) | Event::PartialPatch(_))) {
                *events.last_mut().unwrap() = event;
            } else {
                events.push(event);
            }
        }
        Event::Finished(..) | Event::Failed(_) | Event::Stopped(_) => {
            // Terminal event supersedes any buffered partial that was never rendered yet.
            events.retain(|e| !matches!(e, Event::Partial(_) | Event::PartialPatch(_)));
            events.push(event);
        }
    }
}

/// Starts a check immediately and returns an `EarlyCheck` handle to attach once the panel mounts.
pub fn check_early(text: &str, mode: &Mode, retry: bool) -> EarlyCheck {
    let state = std::rc::Rc::new(RefCell::new(EarlyState { events: Vec::new() }));
    let state_cb = state.clone();
    let id = check(text, mode, retry, move |event, _cx| {
        push_early_event(&mut state_cb.borrow_mut().events, event);
    });
    EarlyCheck { id: Some(id), state }
}

fn fail_check_async(id: i64) {
    if let Some(acx) = APP.with(|a| a.borrow().clone()) {
        let acx_inner = acx.clone();
        acx.foreground_executor()
            .spawn(async move {
                let _ = acx_inner.update(|cx| deliver(id, Event::Failed(brain_gone_problem()), cx));
            })
            .detach();
    } else {
        CHECKS.with(|c| c.borrow_mut().remove(&id));
    }
}

/// Checks `text` in `mode`; `on` hears its answers as they stream, then the end. Returns its
/// number, for `cancel`.
pub fn check(text: &str, mode: &Mode, retry: bool, on: impl FnMut(Event, &mut App) + 'static) -> i64 {
    check_inner(text, mode, retry, false, on)
}

/// Low-priority speculative background check (`background: true` on IPC). Preempted immediately by
/// `iris-brain` whenever any foreground check arrives.
pub fn check_background(text: &str, mode: &Mode, on: impl FnMut(Event, &mut App) + 'static) -> i64 {
    check_inner(text, mode, false, true, on)
}

fn check_inner(text: &str, mode: &Mode, retry: bool, background: bool, on: impl FnMut(Event, &mut App) + 'static) -> i64 {
    let id = NEXT.with(|n| {
        let mut n = n.borrow_mut();
        *n += 1;
        *n
    });
    CHECKS.with(|c| c.borrow_mut().insert(id, Box::new(on)));
    if !background {
        crate::brain_record::began(id, text, mode);
    }
    if crate::mock::on() {
        crate::mock::answer_later(id, text, mode);
        return id;
    }

    let s = crate::app::settings();
    let caps = active_capabilities(s.light_mode_active());
    let partial_interval_ms = partial_interval_for_draft(&caps, text.len());
    #[allow(unused_mut)]
    let mut req = json!({
        "op": "check",
        "id": id,
        "text": text,
        "mode": mode.json(),
        "retry": retry,
        "background": background,
        "glossary": s.glossary,
        "styleRules": s.style_rules,
        "partialIntervalMs": partial_interval_ms,
    });
    // Windows: run fast pure-Rust pre-check (<0.05 ms) first; never block GPUI's STA main thread
    // with COM `ISpellChecker`. Tone requests never wait on COM; Hinglish Fix drafts run COM
    // asynchronously on the dedicated `iris-spell` MTA thread before sending `req`.
    #[cfg(windows)]
    {
        match crate::spelling_win::precheck_foreign_fast(text) {
            Some(foreign) => {
                req["looksForeign"] = json!(foreign);
            }
            None if mode.id != "fix" => {
                // Tone writes English either way; never block Tone TTFT or main thread on COM.
            }
            None => {
                let text_owned = text.to_string();
                if let Some(acx) = APP.with(|a| a.borrow().clone()) {
                    let acx_inner = acx.clone();
                    acx.foreground_executor()
                        .spawn(async move {
                            let foreign = acx_inner
                                .background_executor()
                                .spawn(async move { crate::spelling_win::check_foreign_mta(text_owned) })
                                .await;
                            let _ = acx_inner.update(|_cx| {
                                if !waiting(id) {
                                    return;
                                }
                                req["looksForeign"] = json!(foreign);
                                if !send(req) {
                                    fail_check_async(id);
                                }
                            });
                        })
                        .detach();
                    return id;
                }
            }
        }
    }
    if !send(req) {
        fail_check_async(id);
    }
    id
}

/// Stops a check; its callback hears nothing more.
pub fn cancel(id: i64) {
    crate::brain_record::cancelled(id);
    CHECKS.with(|c| c.borrow_mut().remove(&id));
    PENDING_REPLAY.with(|p| p.borrow_mut().remove(&id));
    DELIVERING.with(|d| {
        if let Some((cur, cancelled)) = d.borrow_mut().as_mut()
            && *cur == id
        {
            *cancelled = true;
        }
    });
    send(json!({"op": "cancel", "id": id}));
    if CHECKS.with(|c| c.borrow().is_empty()) && PREWARM_PENDING.with(|p| p.get())
        && let Some(acx) = APP.with(|a| a.borrow().clone())
    {
        let acx_inner = acx.clone();
        acx.foreground_executor()
            .spawn(async move {
                let _ = acx_inner.update(|cx| flush_pending_prewarms(cx));
            })
            .detach();
    }
}

/// Fills in the fixed part of the prompt for `mode` ahead of time. Skips redundant IPCs when
/// the engine is already `Ready` and this exact `(mode, glossary, style_rules)` is already warm.
pub fn prewarm(mode: &Mode) {
    let (ready, key, req) = crate::app::with_settings(|s| {
        let ready = READY_MODEL.with(|r| r.borrow().is_some());
        let key = prewarm_key(mode, &s.glossary, &s.style_rules);
        if ready && WARMED_KEYS.with(|w| w.borrow().contains(&key)) {
            return (ready, key, None);
        }
        (
            ready,
            key,
            Some(json!({"op": "prewarm", "mode": mode.json(), "glossary": s.glossary, "styleRules": s.style_rules})),
        )
    });
    let Some(req) = req else { return };
    if send(req) && ready {
        WARMED_KEYS.with(|w| {
            let mut w = w.borrow_mut();
            if w.len() >= 64 {
                w.clear();
            }
            w.insert(key);
        });
    }
}

/// The brain, if it's running.
pub fn get(cx: &App) -> Option<Entity<Brain>> {
    cx.try_global::<BrainHandle>().map(|h| h.0.clone())
}

/// Stops the brain (when the app quits). First of all nothing may start it again: ending it is
/// heard as the brain going, like any other stop.
pub fn stop() {
    RESPAWN.with(|p| p.borrow_mut().shut_down());
    release();
}

/// Windows: the brain in a Job Object that ends with Iris. If Iris quits, crashes or is ended
/// in Task Manager, Windows ends the brain and the llama.cpp server it started (children join
/// their parent's job), so no 3 GB server is left running.
#[cfg(windows)]
mod windows_job {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    thread_local! {
        /// Kept open for Iris's whole life: closing it (Iris ending) ends everything in it.
        static JOB: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
    }

    pub fn hold(child: &std::process::Child) {
        unsafe {
            let existing = JOB.with(|j| j.get());
            let (job, created) = if existing != 0 {
                (HANDLE(existing as _), false)
            } else {
                let Ok(job) = CreateJobObjectW(None, None) else { return };
                let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let _ = SetInformationJobObject(job, JobObjectExtendedLimitInformation, &info as *const _ as *const _,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32);
                (job, true)
            };
            if AssignProcessToJobObject(job, HANDLE(child.as_raw_handle() as _)).is_ok() {
                if created {
                    JOB.with(|j| j.set(job.0 as isize));
                }
            } else {
                if created {
                    let _ = CloseHandle(job);
                }
                eprintln!("brain: couldn't put the brain in a job object");
            }
        }
    }
}

/// A stand-in helper for tests of what the app does with a check's news: it writes down what it's
/// asked and answers nothing by itself (`deliver` does).
#[cfg(test)]
pub(crate) mod stand_in {
    use super::*;

    #[derive(Default)]
    pub struct Helper(Mutex<Vec<Value>>);

    impl BrainTransport for Helper {
        fn send(&self, line: &str) -> bool {
            self.0.lock().unwrap().push(serde_json::from_str(line).unwrap());
            true
        }
        fn close(&self) {}
    }

    impl Helper {
        /// The checks asked for so far: their numbers and tones.
        pub fn checks(&self) -> Vec<(i64, String)> {
            let sent = self.0.lock().unwrap();
            let checks = sent.iter().filter(|v| v["op"] == "check");
            checks.map(|v| (v["id"].as_i64().unwrap(), v["mode"]["id"].as_str().unwrap().to_string())).collect()
        }
        /// The number of the newest check.
        pub fn newest(&self) -> i64 {
            self.checks().last().expect("no check was asked for").0
        }
    }

    /// What the app knows of a helper that has said nothing but its model's state.
    pub fn brain(engine: Engine) -> Brain {
        Brain {
            engine,
            load: LoadClock::default(),
            models: vec![],
            recommended: None,
            chosen: None,
            alive: true,
            fast_prefetch: false,
            backend: String::new(),
            capabilities: Capabilities::os_defaults(false),
            place: FolderNews::default(),
        }
    }

    /// The app with a helper that has its model loaded.
    pub fn start(cx: &mut App) -> Arc<Helper> {
        let helper = Arc::new(Helper::default());
        TRANSPORT.with(|t| *t.borrow_mut() = Some(helper.clone()));
        let brain = cx.new(|_| Brain {
            chosen: Some("fast".into()),
            fast_prefetch: true,
            backend: "mlx".into(),
            place: FolderNews { there: true, ..Default::default() },
            ..brain(Engine::Ready("fast".into()))
        });
        cx.set_global(BrainHandle(brain));
        helper
    }

    /// The helper's own line for a check, heard as the app hears it.
    pub fn hear(line: Value, cx: &mut App) {
        let mut queue = Vec::new();
        decode_wire_event(serde_json::from_value(line).unwrap(), &mut HashMap::new(), &mut queue);
        let brain = get(cx).unwrap();
        for news in queue {
            handle_news(news, &brain, cx);
        }
    }

    pub fn failed(id: i64) -> Value {
        json!({"event": "failed", "id": id, "checkFailed": true,
               "problem": {"note": "couldn't finish that. one more go?", "lead": "couldn't fix", "detail": "Try again.", "canRetry": true, "circled": false}})
    }

    /// What the helper says of a check that gave way to a newer one.
    pub fn stopped(id: i64) -> Value {
        let mut line = failed(id);
        line["stopped"] = json!(true);
        line
    }

    pub fn finished(id: i64, mode: &str, text: &str) -> Value {
        json!({"event": "finished", "id": id, "result": {"mode": mode, "original": text, "text": text, "segments": [["same", text]], "verdict": "unchanged"}})
    }

    /// A text box somebody is in.
    pub fn captured(text: &str) -> crate::textbridge::Captured {
        crate::textbridge::Captured {
            pid: 1,
            app_name: Some("Notes".into()),
            bundle_id: None,
            #[cfg(any(target_os = "macos", windows))]
            element: None,
            #[cfg(windows)]
            window: 0,
            text: text.into(),
            scope: crate::textbridge::Scope::WholeField,
            field_frame: None,
            can_replace: true,
            own: false,
            #[cfg(target_os = "macos")]
            named: None,
        }
    }
}

#[cfg(test)]
mod tests {
    // Named one by one: `super::*` would bring in GPUI's own `test` attribute over the standard one.
    use super::{
        BrainTransport, Capabilities, Engine, Event, Mode, NewsEvent, RESPAWN_BACKOFF, RESPAWN_WINDOW,
        RespawnDecision, RespawnPolicy, WireEvent, apply_partial_delta, decode_wire_event, gone_problem,
        keeps_stopping_failure, note_or_catch_all, partial_interval_for_draft, prewarm_key, push_early_event,
        resolve_hello_capabilities, secondary_prewarm_count,
    };
    use crate::model::Answer;
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    const S: Duration = Duration::from_secs(1);
    const MIN: Duration = Duration::from_secs(60);
    use RespawnDecision::{RetryAfter, Stopping, Tripped};

    /// The words about a long load go by this, wherever they're read and however late a window opens.
    #[test]
    fn a_load_is_timed_from_its_start() {
        let t0 = Instant::now();
        let after = |s: u64| t0 + Duration::from_secs(s);
        let loading = |m: &str| Engine::Loading(m.into());
        let mut c = super::LoadClock::default();
        assert_eq!(c.age(t0), None);
        c.hear(&Engine::Downloading { model: "fast".into(), fraction: 1.0 }, t0);
        assert_eq!(c.age(after(60)), None, "a download isn't a load");
        assert!(c.hear(&loading("fast"), after(60)));
        assert!(!c.hear(&loading("fast"), after(65)), "said again, it's the same load");
        assert_eq!(c.age(after(72)), Some(12.0));
        assert!(c.hear(&loading("best"), after(73)), "another model starts afresh");
        assert_eq!(c.age(after(75)), Some(2.0));
        for over in [Engine::Ready("best".into()), Engine::Idle, Engine::Failed { model: String::new(), failure: super::keeps_stopping_failure() }] {
            c.hear(&loading("best"), after(80));
            c.hear(&over, after(81));
            assert_eq!(c.age(after(99)), None);
        }
    }

    #[test]
    fn hello_says_where_the_models_are_and_older_helpers_say_nothing() {
        use super::FolderNews;
        let mut accum = HashMap::new();
        let mut q = Vec::new();
        let line = r#"{"event":"hello","models":[{"id":"best","downloaded":true,"busy":true,"movedPaths":["models--x/snapshots/r"],"ownPaths":["models--x"],"largestFileBytes":4537059014,"files":[{"path":"models--x/snapshots/r/model.safetensors","bytes":4537059014,"sha256":"ab"},{"path":"models--x/snapshots/r/config.json","bytes":2,"sha256":null}]}],"folderToken":7,"folderThere":false,"folder":"/Volumes/T7/Iris Models","usualFolder":"/Users/a/.cache/huggingface/hub","held":true}"#;
        decode_wire_event(serde_json::from_str(line).unwrap(), &mut accum, &mut q);
        let Some(NewsEvent::Hello { models, place, .. }) = q.pop() else { panic!() };
        assert_eq!(place, FolderNews { token: Some(7), there: false, folder: "/Volumes/T7/Iris Models".into(), usual: "/Users/a/.cache/huggingface/hub".into(), held: true });
        let m = &models[0];
        assert!(m.busy && m.downloaded);
        assert_eq!((m.moved_paths.len(), m.own_paths.len(), m.largest_file_bytes), (1, 1, 4_537_059_014));
        assert_eq!(m.files[0], ("models--x/snapshots/r/model.safetensors".to_string(), 4_537_059_014, Some("ab".to_string())));
        assert_eq!(m.files[1].2, None);
        // A helper from before this: its folder is there, nothing is held, nothing to move.
        decode_wire_event(serde_json::from_str(r#"{"event":"hello","models":[{"id":"best","downloaded":true}]}"#).unwrap(), &mut accum, &mut q);
        let Some(NewsEvent::Hello { models, place, .. }) = q.pop() else { panic!() };
        assert_eq!((place.token, place.there, place.held), (None, true, false));
        assert!(models[0].moved_paths.is_empty() && !models[0].busy);
    }

    #[test]
    fn held_hashed_and_the_drive_failures_are_heard() {
        let mut accum = HashMap::new();
        let mut q = Vec::new();
        for line in [r#"{"event":"held","on":true}"#, r#"{"event":"held","on":false}"#, r#"{"event":"hashed","id":3,"sha256":"ab"}"#, r#"{"event":"hashed","id":4,"sha256":null}"#] {
            decode_wire_event(serde_json::from_str(line).unwrap(), &mut accum, &mut q);
        }
        assert!(matches!(q[0], NewsEvent::Held(true)) && matches!(q[1], NewsEvent::Held(false)));
        assert!(matches!(&q[2], NewsEvent::Hashed { id: 3, sha256: Some(h) } if h == "ab"));
        assert!(matches!(&q[3], NewsEvent::Hashed { id: 4, sha256: None }));
        q.clear();
        let line = r#"{"event":"state","state":"failed","model":"best","failure":{"kind":"away","sentence":"Iris keeps its model on drive D:, which isn't connected. Connect it and Iris carries on.","canRetry":false,"drive":"drive D:"}}"#;
        decode_wire_event(serde_json::from_str(line).unwrap(), &mut accum, &mut q);
        let Some(NewsEvent::State(Engine::Failed { failure, .. })) = q.pop() else { panic!() };
        assert_eq!((failure.kind.as_str(), failure.drive.as_str(), failure.can_retry), ("away", "drive D:", false));
    }

    #[test]
    fn a_setting_changed_mid_move_waits_for_the_move() {
        use super::{CONFIGURE_WAITS, waits_for_move};
        assert!(!waits_for_move(false));
        assert!(!CONFIGURE_WAITS.with(|w| w.get()));
        assert!(waits_for_move(true), "a configure would end the hold the move relies on");
        assert!(CONFIGURE_WAITS.with(|w| w.replace(false)), "and it's remembered for when the move ends");
    }

    #[test]
    fn a_pulled_drive_never_counts_towards_keeps_stopping() {
        let mut p = RespawnPolicy::new();
        for _ in 0..10 {
            assert_eq!(p.stopped_for_drive(), RetryAfter(RESPAWN_BACKOFF[0]));
            assert!(p.timer_fired(p.epoch()), "and it's started again each time");
        }
        assert!(!p.is_tripped());
        p.shut_down();
        assert_eq!(p.stopped_for_drive(), Stopping);
        let away = super::away_problem("Samsung T7");
        assert!(!away.can_retry && away.detail.contains("Samsung T7"));
        assert_eq!(away.lead, "my model's drive is away");
    }

    #[test]
    fn a_check_stopped_for_a_newer_one_is_told_from_a_failed_one() {
        use super::stand_in::{failed, stopped};
        let (mut accum, mut q) = (HashMap::new(), Vec::new());
        for line in [stopped(5), failed(6)] {
            decode_wire_event(serde_json::from_value(line).unwrap(), &mut accum, &mut q);
        }
        assert!(matches!(&q[0], NewsEvent::Failed { id: 5, stopped: true, problem } if problem.can_retry));
        assert!(matches!(&q[1], NewsEvent::Failed { id: 6, stopped: false, .. }));
        // Stopped before the panel was up: it hears that and no words from before.
        let mut early = vec![Event::Partial("Hey".into())];
        push_early_event(&mut early, Event::Stopped(super::gone_problem(false)));
        assert!(matches!(&early[..], [Event::Stopped(_)]));
    }

    #[test]
    fn a_failed_check_without_a_note_still_says_something() {
        assert_eq!(note_or_catch_all(None, true), "couldn't finish that. one more go?");
        assert_eq!(note_or_catch_all(Some("  ".into()), false), "couldn't finish that");
        assert_eq!(note_or_catch_all(Some("ran out of time. one more go?".into()), true), "ran out of time. one more go?");
    }

    #[test]
    fn three_stops_wait_1_5_30_seconds_and_the_fourth_trips() {
        let t0 = Instant::now();
        let mut p = RespawnPolicy::new();
        assert_eq!(p.crashed(t0), RetryAfter(S));
        assert!(!p.is_tripped());
        assert_eq!(p.crashed(t0 + 2 * S), RetryAfter(5 * S));
        assert_eq!(p.crashed(t0 + 10 * S), RetryAfter(30 * S));
        assert!(!p.is_tripped(), "three stops are allowed; only the fourth trips");
        assert_eq!(p.crashed(t0 + 50 * S), Tripped);
        assert!(p.is_tripped());
    }

    #[test]
    fn the_waits_are_exactly_1_5_and_30_seconds() {
        assert_eq!(RESPAWN_BACKOFF, [Duration::from_secs(1), Duration::from_secs(5), Duration::from_secs(30)]);
        assert_eq!(RESPAWN_WINDOW, Duration::from_secs(600));
    }

    #[test]
    fn the_second_stop_leaves_the_graphics_card_out_until_iris_is_reopened() {
        let t0 = Instant::now();
        let mut p = RespawnPolicy::new();
        assert!(!p.on_processor());
        p.crashed(t0);
        assert!(!p.on_processor(), "one stop can be anything");
        p.crashed(t0 + MIN);
        assert!(p.on_processor());
        p.crashed(t0 + 60 * MIN);
        assert!(p.on_processor(), "it stays off the card however well it runs after");

        // Two stops further apart than the window aren't a pattern, and a pulled drive is no stop.
        let mut p = RespawnPolicy::new();
        p.crashed(t0);
        p.stopped_for_drive();
        assert!(!p.on_processor());
        p.crashed(t0 + 11 * MIN);
        assert!(!p.on_processor());
    }

    #[test]
    fn four_stops_at_the_same_instant_still_trip_on_the_fourth() {
        let t0 = Instant::now();
        let mut p = RespawnPolicy::new();
        assert_eq!([p.crashed(t0), p.crashed(t0), p.crashed(t0), p.crashed(t0)], [RetryAfter(S), RetryAfter(5 * S), RetryAfter(30 * S), Tripped]);
    }

    #[test]
    fn once_tripped_it_stays_tripped_even_after_the_window() {
        let t0 = Instant::now();
        let mut p = RespawnPolicy::new();
        for _ in 0..4 {
            p.crashed(t0);
        }
        assert!(p.is_tripped());
        assert_eq!(p.crashed(t0 + 60 * MIN), Tripped);
        assert!(p.is_tripped());
        let epoch = p.epoch();
        assert!(!p.timer_fired(epoch), "no timer starts a tripped brain");
    }

    #[test]
    fn a_stop_exactly_ten_minutes_old_counts_and_an_older_one_is_forgotten() {
        let t0 = Instant::now();
        // Exactly 10 minutes after the first: all three still count, so this fourth trips.
        let mut p = RespawnPolicy::new();
        assert_eq!(p.crashed(t0), RetryAfter(S));
        assert_eq!(p.crashed(t0 + MIN), RetryAfter(5 * S));
        assert_eq!(p.crashed(t0 + 2 * MIN), RetryAfter(30 * S));
        assert_eq!(p.crashed(t0 + 10 * MIN), Tripped);
        // A millisecond later the first is forgotten: two left, so it's the third again.
        let mut p = RespawnPolicy::new();
        assert_eq!(p.crashed(t0), RetryAfter(S));
        assert_eq!(p.crashed(t0 + MIN), RetryAfter(5 * S));
        assert_eq!(p.crashed(t0 + 2 * MIN), RetryAfter(30 * S));
        assert_eq!(p.crashed(t0 + 10 * MIN + Duration::from_millis(1)), RetryAfter(30 * S));
        assert!(!p.is_tripped());
    }

    #[test]
    fn the_window_rolls_one_stop_at_a_time() {
        let t0 = Instant::now();
        let mut p = RespawnPolicy::new();
        assert_eq!(p.crashed(t0), RetryAfter(S));
        assert_eq!(p.crashed(t0 + 4 * MIN), RetryAfter(5 * S));
        assert_eq!(p.crashed(t0 + 8 * MIN), RetryAfter(30 * S));
        // At 11 min the first (11 min old) is forgotten; the ones at 4 and 8 remain.
        assert_eq!(p.crashed(t0 + 11 * MIN), RetryAfter(30 * S));
        // At 12 min those at 4, 8 and 11 are all inside the window: the fourth of them trips.
        assert_eq!(p.crashed(t0 + 12 * MIN), Tripped);
    }

    #[test]
    fn a_brain_that_then_runs_past_the_window_starts_over_at_one_second() {
        let t0 = Instant::now();
        let mut p = RespawnPolicy::new();
        assert_eq!(p.crashed(t0), RetryAfter(S));
        assert_eq!(p.crashed(t0 + 5 * S), RetryAfter(5 * S));
        assert_eq!(p.crashed(t0 + 20 * S), RetryAfter(30 * S));
        // It ran well for more than 10 minutes after its third stop.
        let later = t0 + 20 * S + 10 * MIN + S;
        assert_eq!(p.crashed(later), RetryAfter(S));
        assert_eq!(p.crashed(later + S), RetryAfter(5 * S));
        assert_eq!(p.crashed(later + 2 * S), RetryAfter(30 * S));
        assert_eq!(p.crashed(later + 3 * S), Tripped);
    }

    #[test]
    fn a_clock_reading_before_an_earlier_stop_never_panics_or_forgets() {
        let t0 = Instant::now() + MIN;
        let mut p = RespawnPolicy::new();
        assert_eq!(p.crashed(t0), RetryAfter(S));
        assert_eq!(p.crashed(t0 - 30 * S), RetryAfter(5 * S));
    }

    #[test]
    fn shutting_down_never_starts_it_again() {
        let t0 = Instant::now();
        // Before any stop.
        let mut p = RespawnPolicy::new();
        p.shut_down();
        for i in 0..10 {
            assert_eq!(p.crashed(t0 + i * S), Stopping);
        }
        assert!(!p.is_tripped(), "Iris stopping it is never counted towards the limit");
        // While a wait is running: its timer may not start the brain.
        let mut p = RespawnPolicy::new();
        assert_eq!(p.crashed(t0), RetryAfter(S));
        let epoch = p.epoch();
        p.shut_down();
        assert!(!p.timer_fired(epoch));
        assert!(!p.timer_fired(p.epoch()), "not even with the newest number");
        assert_eq!(p.crashed(t0 + S), Stopping);
        // After the limit tripped: still stopping, nothing starts.
        let mut p = RespawnPolicy::new();
        for _ in 0..4 {
            p.crashed(t0);
        }
        p.shut_down();
        assert_eq!(p.crashed(t0), Stopping);
        assert!(!p.timer_fired(p.epoch()));
    }

    #[test]
    fn only_the_current_wait_starts_the_brain_and_only_once() {
        let t0 = Instant::now();
        let mut p = RespawnPolicy::new();
        assert!(!p.timer_fired(p.epoch()), "no stop, no wait: nothing to start");
        assert_eq!(p.crashed(t0), RetryAfter(S));
        let first = p.epoch();
        assert!(p.timer_fired(first));
        assert!(!p.timer_fired(first), "the same timer never starts a second brain");
        assert!(!p.timer_fired(p.epoch()), "nor does any number nobody was handed");
        // A stop while a wait is still running: the older timer is void, the newer one starts it.
        assert_eq!(p.crashed(t0 + S), RetryAfter(5 * S));
        let second = p.epoch();
        assert_eq!(p.crashed(t0 + 2 * S), RetryAfter(30 * S));
        let third = p.epoch();
        assert_ne!(second, third);
        assert!(!p.timer_fired(second));
        assert!(p.timer_fired(third));
        // The stop that trips voids the wait before it.
        let mut p = RespawnPolicy::new();
        p.crashed(t0);
        p.crashed(t0);
        assert_eq!(p.crashed(t0), RetryAfter(30 * S));
        let waiting = p.epoch();
        assert_eq!(p.crashed(t0), Tripped);
        assert!(!p.timer_fired(waiting));
    }

    #[test]
    fn a_brain_that_cannot_be_started_again_runs_out_the_same_limit() {
        // What `respawn_after` does when `launch` fails: each failure is another stop.
        let mut now = Instant::now();
        let mut p = RespawnPolicy::new();
        let mut waits = vec![];
        loop {
            match p.crashed(now) {
                RetryAfter(delay) => {
                    waits.push(delay);
                    now += delay;
                    assert!(p.timer_fired(p.epoch()));
                }
                other => {
                    assert_eq!(other, Tripped);
                    break;
                }
            }
        }
        assert_eq!(waits, RESPAWN_BACKOFF);
    }

    #[test]
    fn what_a_check_hears_offers_try_again_only_while_it_can_work() {
        let once = gone_problem(false);
        assert!(once.can_retry && once.check_failed);
        let keeps = gone_problem(true);
        assert!(!keeps.can_retry, "nothing starts it again, so Try again can't work");
        assert!(keeps.check_failed);
        assert!(keeps.detail.contains("Quit and reopen Iris"));
        assert!(keeps_stopping_failure().sentence.contains("Quit and reopen Iris"));
        assert!(!keeps_stopping_failure().can_retry);
        // An unscoped failure: it shows whichever model is chosen, and isn't "not downloaded".
        let engine = Engine::Failed { model: String::new(), failure: keeps_stopping_failure() };
        assert!(engine.applies_to(Some("best")) && engine.applies_to(None));
        assert!(!engine.is_missing_model("best"));
    }

    #[test]
    fn nothing_people_read_uses_our_words_for_it() {
        let failure = keeps_stopping_failure();
        let mut seen = vec![failure.sentence];
        for p in [gone_problem(false), gone_problem(true)] {
            seen.extend([p.note, p.lead, p.detail]);
        }
        for text in seen {
            let lower = text.to_lowercase();
            for word in ["brain", "engine", "helper", "crash", "ggml", "llama", "process", "respawn", "loop", "!", "\u{2014}"] {
                assert!(!lower.contains(word), "{text:?} says {word:?}");
            }
        }
    }

    /// The helper says so only when it's so, and an older one never does.
    #[test]
    fn a_missing_list_comes_in_with_the_answer() {
        let come_in = |extra: &str| {
            let line = format!(r#"{{"mode":"professional","text":"Call me.","segments":[["same","Call me."]],"translated":false{extra}}}"#);
            super::answer_from_wire(serde_json::from_str(&line).unwrap()).lost_lines
        };
        let lost = come_in(r#","lostLines":{"lines":["- oil filters","- coolant"],"of":3}"#).unwrap();
        assert_eq!((lost.lines, lost.of), (vec!["- oil filters".to_string(), "- coolant".into()], 3));
        assert!(come_in("").is_none());
    }

    /// A name the model changed is back before anyone sees the answer, in the panel or Quick Fix.
    #[test]
    fn a_fix_comes_in_with_its_names_put_back() {
        use super::{answer_from_wire, keep_names, WireResult};
        use crate::model::{Seg, Verdict};
        let come_in = |mode: &str, segments: serde_json::Value, text: &str| {
            let mut r: WireResult = serde_json::from_value(serde_json::json!({
                "mode": mode, "text": text, "segments": segments, "verdict": "minor", "changedWords": 2,
                "keep": [{"from": "Niel", "to": "Neil"}, {"from": "teh", "to": "the"}],
            })).unwrap();
            keep_names(&mut r, &|word| ["Neil", "ask", "the", "The"].contains(&word));
            let changed = r.changed_words;
            (answer_from_wire(r), changed)
        };
        let both = serde_json::json!([["same", "ask "], ["removed", "Niel teh"], ["added", "Neil the"], ["same", " time"]]);
        let (a, changed) = come_in("fix", both.clone(), "ask Neil the time");
        assert_eq!((a.text.as_str(), a.verdict), ("ask Niel the time", Some(Verdict::Minor)));
        assert_eq!(a.segments, vec![Seg::Same("ask Niel ".into()), Seg::Removed("teh".into()), Seg::Added("the".into()), Seg::Same(" time".into())]);
        assert_eq!((a.keep, changed), (vec![("teh".to_string(), "the".to_string())], Some(1)));

        // Nothing but the name: there's nothing to fix.
        let (a, changed) = come_in("fix", serde_json::json!([["same", "ask "], ["removed", "Niel"], ["added", "Neil"]]), "ask Neil");
        assert_eq!((a.text.as_str(), a.verdict, a.segments, changed), ("ask Niel", Some(Verdict::Unchanged), vec![Seg::Same("ask Niel".into())], Some(0)));

        // A tone writes the sentence over: left as it came.
        assert_eq!(come_in("friendly", both, "ask Neil the time").0.text, "ask Neil the time");
    }

    #[test]
    fn wire_decode_coalesces_partials_and_reconstructs_deltas_with_utf8_and_patch() {
        let lines = [
            r#"{"event":"partial","id":1,"text":"a"}"#,
            r#"{"event":"state","state":"ready","model":"fast"}"#,
            r#"{"event":"partial_delta","id":2,"offset":0,"text":"नमस्ते","kind":"stream"}"#,
            r#"{"event":"partial_delta","id":1,"offset":1,"text":"bc","kind":"stream"}"#,
            r#"{"event":"partial_delta","id":2,"offset":18,"text":" दुनिया","kind":"stream"}"#,
            r#"{"event":"finished","id":2,"result":{"text":"नमस्ते दुनिया","segments":[["same","नमस्ते दुनिया"]],"changedWords":0}}"#,
            r#"{"event":"partial_delta","id":1,"offset":3,"text":"d","kind":"stream"}"#,
            r#"{"event":"partial_delta","id":3,"offset":0,"text":"First sentence. Second bad.","kind":"patch"}"#,
            r#"{"event":"partial_delta","id":3,"offset":16,"text":"Second fixed.","kind":"patch"}"#,
            r#"{"event":"hello","models":[],"recommended":"fast","chosen":"fast","fast_prefetch":true,"backend":"mlx"}"#,
        ];
        let mut accum = HashMap::new();
        let mut queue = Vec::new();
        for line in lines {
            let wire: WireEvent = serde_json::from_str(line).unwrap();
            decode_wire_event(wire, &mut accum, &mut queue);
        }
        assert_eq!(queue.len(), 5);
        assert!(matches!(&queue[0], NewsEvent::Partial { id: 1, text, is_patch: false } if text == "abcd"));
        assert!(matches!(&queue[1], NewsEvent::State(Engine::Ready(m)) if m == "fast"));
        assert!(matches!(&queue[2], NewsEvent::Finished { id: 2, answer, .. } if answer.text == "नमस्ते दुनिया"));
        assert!(matches!(&queue[3], NewsEvent::Partial { id: 3, text, is_patch: true } if text == "First sentence. Second fixed."));
        assert!(matches!(&queue[4], NewsEvent::Hello { fast_prefetch: true, backend, .. } if backend == "mlx"));

        // Failed event supersedes earlier unread partials for the same id and cleans accum.
        let mut q2 = Vec::new();
        for line in [
            r#"{"event":"partial_delta","id":5,"offset":0,"text":"half"}"#,
            r#"{"event":"failed","id":5,"problem":{"note":"oops"}}"#,
        ] {
            decode_wire_event(serde_json::from_str(line).unwrap(), &mut accum, &mut q2);
        }
        assert_eq!(q2.len(), 1);
        assert!(matches!(&q2[0], NewsEvent::Failed { id: 5, stopped: false, .. }), "an older helper never says stopped");
        assert!(!accum.contains_key(&5));

        // Mid-UTF-8 and out-of-range offsets clamp safely without panicking.
        let mut buf = "aé🚀".to_string(); // 'a'(1) + 'é'(2) + '🚀'(4) = 7 bytes
        apply_partial_delta(&mut buf, 2, "!"); // byte 2 is inside 'é' -> clamps to byte 1
        assert_eq!(buf, "a!");
        apply_partial_delta(&mut buf, 999, "?"); // clamps to len
        assert_eq!(buf, "a!?");
    }

    #[test]
    fn prewarm_key_changes_when_mode_glossary_or_style_rules_change() {
        let fix = Mode::fix();
        let warm = Mode { id: "warm".into(), label: "Warm".into(), instruction: "Be warm".into() };
        let warm2 = Mode { id: "warm".into(), label: "Warm".into(), instruction: "Be warmer".into() };
        let k_base = prewarm_key(&fix, &[], &[]);
        assert_ne!(k_base, prewarm_key(&warm, &[], &[]));
        assert_ne!(prewarm_key(&warm, &[], &[]), prewarm_key(&warm2, &[], &[]));
        assert_ne!(k_base, prewarm_key(&fix, &["Iris".into()], &[]));
        assert_ne!(k_base, prewarm_key(&fix, &[], &["short sentences".into()]));
        // Glossary vs style_rules separation prevents accidental boundary collision.
        assert_ne!(
            prewarm_key(&fix, &["foo".into()], &[]),
            prewarm_key(&fix, &[], &["foo".into()])
        );
    }

    #[test]
    fn push_early_event_coalesces_partials_and_drops_partial_before_finished() {
        let mut buf = Vec::new();
        push_early_event(&mut buf, Event::Partial("a".into()));
        push_early_event(&mut buf, Event::Partial("ab".into()));
        assert_eq!(buf.len(), 1);
        assert!(matches!(&buf[0], Event::Partial(s) if s == "ab"));

        let ans = Answer::with(true, "abc".into(), vec![], None, false, vec![]);
        push_early_event(&mut buf, Event::Finished(ans, 1));
        assert_eq!(buf.len(), 1);
        assert!(matches!(&buf[0], Event::Finished(a, 1) if a.text == "abc"));
    }

    #[test]
    fn hello_capabilities_parse_and_drive_prewarm_slots_and_partial_interval() {
        let mut accum = HashMap::new();
        let mut queue = Vec::new();
        let line = r#"{"event":"hello","models":[],"recommended":"best","chosen":"best","backend":"mlx","fast_prefetch":true,"capabilities":{"backend_id":"mlx","supports_fast_prefetch":true,"recommended_partial_interval_ms":16,"recommended_prewarm_slots":6,"time_limit_scale":1.0,"supports_selftest":false}}"#;
        decode_wire_event(serde_json::from_str::<WireEvent>(line).unwrap(), &mut accum, &mut queue);
        assert_eq!(queue.len(), 1);
        let NewsEvent::Hello { fast_prefetch, backend, capabilities, .. } = queue.pop().unwrap() else {
            panic!("expected Hello");
        };
        assert!(fast_prefetch);
        assert_eq!(backend, "mlx");
        let caps = resolve_hello_capabilities(capabilities, Some(backend), Some(fast_prefetch), false);
        assert_eq!(caps.backend_id, "mlx");
        assert!(caps.supports_fast_prefetch);
        assert_eq!(caps.recommended_partial_interval_ms, 16);
        assert_eq!(caps.recommended_prewarm_slots, 6);
        assert_eq!(secondary_prewarm_count(&caps), 5);
        assert_eq!(partial_interval_for_draft(&caps, 120), 16);
        assert_eq!(partial_interval_for_draft(&caps, 1200), 33);

        // Windows light-mode capabilities (90/120 ms interval, 2 slots).
        let win_line = r#"{"event":"hello","models":[],"backend":"cpu","fast_prefetch":false,"capabilities":{"backend_id":"cpu","supports_fast_prefetch":false,"recommended_partial_interval_ms":120,"recommended_prewarm_slots":2,"time_limit_scale":2.0,"supports_selftest":true}}"#;
        decode_wire_event(serde_json::from_str::<WireEvent>(win_line).unwrap(), &mut accum, &mut queue);
        let NewsEvent::Hello { fast_prefetch, backend, capabilities, .. } = queue.pop().unwrap() else {
            panic!("expected Hello");
        };
        let win_caps = resolve_hello_capabilities(capabilities, Some(backend), Some(fast_prefetch), true);
        assert_eq!(win_caps.backend_id, "cpu");
        assert!(!win_caps.supports_fast_prefetch);
        assert_eq!(secondary_prewarm_count(&win_caps), 1);
        assert_eq!(partial_interval_for_draft(&win_caps, 120), 120);
        assert_eq!(partial_interval_for_draft(&win_caps, 1200), 120);

        // Legacy hello without `capabilities` falls back cleanly using flat `backend`/`fast_prefetch`.
        let legacy_caps = resolve_hello_capabilities(None, Some("vulkan".into()), Some(true), true);
        assert_eq!(legacy_caps.backend_id, "vulkan");
        assert!(legacy_caps.supports_fast_prefetch);
        assert_eq!(legacy_caps.recommended_partial_interval_ms, 120);
        assert_eq!(legacy_caps.recommended_prewarm_slots, 2);

        // Pre-hello defaults return sensible values.
        let def = Capabilities::os_defaults(false);
        assert!(def.recommended_prewarm_slots >= 1);
        assert!(def.recommended_partial_interval_ms >= 16);
    }

    /// A real program that ends: its code is read once its pipe has closed, and not after `close`.
    #[test]
    fn how_a_helper_ended_is_read_after_its_pipe_closes() {
        use super::StdioBrainTransport;
        use std::io::Read;
        use std::process::{Command, Stdio};
        let start = |program: &str, args: &[&str]| {
            let mut child = Command::new(program)
                .args(args)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let (stdin, stdout, pid) = (child.stdin.take(), child.stdout.take().unwrap(), child.id());
            (StdioBrainTransport::new(stdin, child), stdout, pid)
        };
        let (shell, flag) = if cfg!(windows) { ("cmd", "/C") } else { ("sh", "-c") };
        let (transport, mut pipe, pid) = start(shell, &[flag, "exit 5"]);
        pipe.read_to_end(&mut Vec::new()).unwrap();
        let ended = transport.ended().expect("it has ended");
        assert_eq!((ended.pid, ended.code), (pid, 5));
        assert_eq!(transport.ended(), Some(ended), "asking doesn't use it up");
        transport.close();

        // Iris ended it itself: there's nothing to read.
        let (transport, _pipe, _) = start(shell, &[flag, if cfg!(windows) { "pause" } else { "read x" }]);
        transport.close();
        assert_eq!(transport.ended(), None);
    }

    /// Still there though its pipe closed: `close` doesn't wait for whoever is reading the code.
    #[cfg(unix)]
    #[test]
    fn closing_does_not_wait_for_the_exit_code() {
        use super::StdioBrainTransport;
        use std::process::{Command, Stdio};
        let mut child = Command::new("sleep").arg("30").stdin(Stdio::piped()).spawn().unwrap();
        let stdin = child.stdin.take();
        let transport = std::sync::Arc::new(StdioBrainTransport::new(stdin, child));
        let reader = transport.clone();
        let ended = std::thread::spawn(move || reader.ended());
        std::thread::sleep(Duration::from_millis(60));
        let asked = Instant::now();
        transport.close();
        assert!(asked.elapsed() < Duration::from_millis(500), "{:?}", asked.elapsed());
        assert_eq!(ended.join().unwrap(), None);
    }

    #[test]
    fn custom_brain_transport_trait_is_send_sync_and_swappable() {
        struct MockTransport {
            lines: Mutex<Vec<String>>,
            closed: AtomicBool,
        }
        impl BrainTransport for MockTransport {
            fn send(&self, line: &str) -> bool {
                if self.closed.load(Ordering::SeqCst) {
                    return false;
                }
                self.lines.lock().unwrap().push(line.to_string());
                true
            }
            fn close(&self) {
                self.closed.store(true, Ordering::SeqCst);
            }
        }
        let mock = std::sync::Arc::new(MockTransport {
            lines: Mutex::new(Vec::new()),
            closed: AtomicBool::new(false),
        });
        let transport: std::sync::Arc<dyn BrainTransport> = mock.clone();
        assert!(transport.send(r#"{"op":"hello"}"#));
        assert_eq!(mock.lines.lock().unwrap().as_slice(), &[r#"{"op":"hello"}"#]);
        transport.close();
        assert!(!transport.send(r#"{"op":"hello"}"#));
    }
}
