//! Talking to the brain: the helper program that runs the model and the rewriter
//! (`brain/`, the Swift app's own engine and rules). One JSON object a line each way.
//!
//! The brain is started once and kept; its news (the model's state, answers as they stream)
//! comes back on a reader thread and is handed to the main thread, where `Brain` (a GPUI
//! entity the slip, Settings and setup watch) holds the model's state, and each check's
//! answers go to the callback that asked for them.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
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
use serde_json::{Value, json};

use crate::model::{Answer, Seg, Verdict};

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

/// Why getting the model failed (`ModelFailure`), in the engine's words.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelFailure {
    pub kind: String,
    pub sentence: String,
    pub can_retry: bool,
    /// No room: how much the model needs and how much is free ("6.2 GB").
    pub needed: String,
    pub free: String,
}

/// What a check that failed says (`ProblemNote`).
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub note: String,
    pub lead: String,
    pub detail: String,
    pub can_retry: bool,
    pub circled: bool,
    /// The check itself failed (rather than getting the model).
    pub check_failed: bool,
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
    /// Total bytes put on disk (including any background drafter) and freed on Delete.
    pub download_bytes: u64,
    /// Primary download bytes (what progress `fraction` 0..1 scales against).
    pub model_bytes: u64,
    pub downloaded: bool,
}

/// What a check sends back.
#[derive(Clone, Debug)]
pub enum Event {
    Partial(String),
    /// The answer, and how many words it changed (`changedWords`).
    Finished(Answer, usize),
    Failed(Problem),
}

/// The brain as the app sees it.
pub struct Brain {
    pub engine: Engine,
    pub models: Vec<ModelInfo>,
    pub recommended: Option<String>,
    /// The model the brain will load: the one chosen in Settings, or the one it starts on.
    pub chosen: Option<String>,
    /// The brain is running (false if it couldn't be started).
    pub alive: bool,
}

/// The `Brain` entity, for anything that wants to watch it.
pub struct BrainHandle(pub Entity<Brain>);
impl Global for BrainHandle {}

type OnEvent = Box<dyn FnMut(Event, &mut App)>;

thread_local! {
    static APP: RefCell<Option<AsyncApp>> = const { RefCell::new(None) };
    static STDIN: RefCell<Option<ChildStdin>> = const { RefCell::new(None) };
    static CHILD: RefCell<Option<Child>> = const { RefCell::new(None) };
    static CHECKS: RefCell<HashMap<i64, OnEvent>> = RefCell::new(HashMap::new());
    static NEXT: RefCell<i64> = const { RefCell::new(1) };
    /// Tracks a check id currently inside `deliver()` so a re-entrant `cancel(id)` stops it
    /// from being re-inserted after a `Partial` callback returns.
    static DELIVERING: RefCell<Option<(i64, bool)>> = const { RefCell::new(None) };
    /// When the brain may be started again after it stops (`RespawnPolicy`).
    static RESPAWN: RefCell<RespawnPolicy> = const { RefCell::new(RespawnPolicy::new()) };
    /// Which start of the brain is the running one (1, 2, 3…), so news that an earlier one has
    /// gone never takes the newer one down.
    static LAUNCHED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// The last settings handed to the brain (`configure`), handed again to one started afresh.
    static LAST_CONFIGURE: RefCell<Option<Value>> = const { RefCell::new(None) };
}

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
}

impl RespawnPolicy {
    pub(crate) const fn new() -> Self {
        Self { stops: Vec::new(), tripped: false, stopping: false, epoch: 0, waiting: None }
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

    /// Iris is stopping the brain itself: nothing starts it again.
    pub(crate) fn shut_down(&mut self) {
        self.stopping = true;
        self.waiting = None;
    }

    pub(crate) fn is_tripped(&self) -> bool {
        self.tripped
    }
}

/// What a check hears when the brain isn't there. `keeps_stopping`: it won't be started again
/// until Iris is reopened, so Try again isn't offered.
fn gone_problem(keeps_stopping: bool) -> Problem {
    if keeps_stopping {
        return Problem {
            note: "i keep stopping. quit and reopen me".into(),
            lead: "Iris keeps stopping.".into(),
            detail: "Quit and reopen Iris.".into(),
            can_retry: false,
            circled: false,
            check_failed: true,
        };
    }
    Problem {
        note: "iris couldn't keep running. try again?".into(),
        lead: "Iris stopped.".into(),
        detail: "Try again, or reopen Iris.".into(),
        can_retry: true,
        circled: false,
        check_failed: true,
    }
}

fn brain_gone_problem() -> Problem {
    gone_problem(RESPAWN.with(|p| p.borrow().is_tripped()))
}

/// The model's state once the brain keeps stopping: the slip and Settings say so, and what to do.
fn keeps_stopping_failure() -> ModelFailure {
    ModelFailure {
        kind: "stopped".into(),
        sentence: "Iris keeps stopping. Quit and reopen Iris.".into(),
        can_retry: false,
        needed: String::new(),
        free: String::new(),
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

/// Sends a request; returns false if the brain isn't running or the pipe broke.
fn send(v: Value) -> bool {
    STDIN.with(|s| {
        let mut slot = s.borrow_mut();
        let Some(stdin) = slot.as_mut() else { return false };
        if writeln!(stdin, "{v}").is_err() || stdin.flush().is_err() {
            *slot = None;
            return false;
        }
        true
    })
}

/// Starts the brain and listens to it. The `Brain` entity goes in a global.
pub fn start(cx: &mut App) {
    APP.with(|a| *a.borrow_mut() = Some(cx.to_async()));
    let brain = cx.new(|_| Brain { engine: Engine::Idle, models: vec![], recommended: None, chosen: None, alive: false });
    cx.set_global(BrainHandle(brain.clone()));
    // `--mock-answers`: no brain, canned answers (`mock.rs`).
    if crate::mock::on() {
        return crate::mock::start(&brain, cx);
    }
    RESPAWN.with(|p| *p.borrow_mut() = RespawnPolicy::new());
    if !launch(&brain, false, cx) {
        after_stop(&brain, cx);
    }
}

/// Starts the brain's program and listens to it: its pipes, its reader thread and the task that
/// hands its news to the main thread, then `hello` and the settings. False if it couldn't be
/// started. `again`: it stopped and is being started afresh, for the same `Brain` entity (so
/// everything watching it carries on), with the settings it last had.
fn launch(brain: &Entity<Brain>, again: bool, cx: &mut App) -> bool {
    let Some(path) = path() else {
        eprintln!("brain: not found (build it with gpui/brain/build.sh)");
        return false;
    };
    let mut cmd = Command::new(&path);
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit());
    // MLX finds its Metal shaders beside the brain (the bundle's Resources, or its build folder).
    if let Some(dir) = path.parent() {
        cmd.current_dir(dir);
    }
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
            return false;
        }
    };
    #[cfg(windows)]
    windows_job::hold(&child);
    let stdout = child.stdout.take().unwrap();
    STDIN.with(|s| *s.borrow_mut() = child.stdin.take());
    CHILD.with(|c| *c.borrow_mut() = Some(child));
    let generation = LAUNCHED.with(|g| {
        g.set(g.get() + 1);
        g.get()
    });
    brain.update(cx, |b, cx| {
        b.alive = true;
        cx.notify();
    });
    let (tx, rx) = channel::<Value>();
    let signal = Arc::new(WakeSignal::new());
    let signal_reader = signal.clone();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            match serde_json::from_str::<Value>(&line) {
                Ok(v) => {
                    if tx.send(v).is_err() {
                        return;
                    }
                    signal_reader.notify();
                }
                Err(_) => eprintln!("brain: not JSON: {line}"),
            }
        }
        let _ = tx.send(json!({"event": "gone"}));
        signal_reader.notify();
    });
    // Event-driven wakeup on the main thread: 0ms polling delay and zero idle wakeups.
    let brain_for_pump = brain.clone();
    cx.spawn(async move |cx| {
        loop {
            signal.wait().await;
            let mut news = vec![];
            while let Ok(v) = rx.try_recv() {
                news.push(v);
            }
            if !news.is_empty() {
                let mut gone = false;
                let mut stale = false;
                let _ = cx.update(|cx| {
                    if LAUNCHED.with(|g| g.get()) != generation {
                        stale = true;
                        return;
                    }
                    for v in news {
                        gone |= handle(v, &brain_for_pump, cx);
                    }
                    if gone {
                        stopped(generation, &brain_for_pump, cx);
                    }
                });
                if gone || stale {
                    return;
                }
            }
        }
    })
    .detach();
    send(json!({"op": "hello"}));
    // Started again: the model, when to free memory, setup and light mode as it last had them
    // (the model itself loads when it's next needed, as after resting).
    match LAST_CONFIGURE.with(|c| c.borrow().clone()) {
        Some(last) if again => {
            send(last);
        }
        _ => configure(cx),
    }
    true
}

/// Lets go of the brain's pipe and ends its program, if it's still there.
fn release() {
    STDIN.with(|s| s.borrow_mut().take());
    CHILD.with(|c| {
        if let Some(mut child) = c.borrow_mut().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    });
}

/// The brain started as number `generation` has gone: it crashed, was ended, or Iris stopped it.
fn stopped(generation: u64, brain: &Entity<Brain>, cx: &mut App) {
    // An earlier one's news, arriving after a newer one started: the newer one stays.
    if LAUNCHED.with(|g| g.get()) != generation {
        return;
    }
    eprintln!("brain: gone");
    release();
    after_stop(brain, cx);
}

/// The brain isn't running (it went, or couldn't be started again): everything waiting on it
/// hears so at once, and `RespawnPolicy` says whether and when it's started again.
fn after_stop(brain: &Entity<Brain>, cx: &mut App) {
    PREWARM_PENDING.with(|p| p.set(false));
    // Decided before the checks hear: the stop that trips the limit says to reopen Iris, not to
    // try again.
    let decision = RESPAWN.with(|p| p.borrow_mut().crashed(Instant::now()));
    brain.update(cx, |b, cx| {
        b.alive = false;
        let downloading_model = match &b.engine {
            Engine::Downloading { model, .. } => Some(model.clone()),
            _ => None,
        };
        // The model went with the brain: one started again has nothing loaded, and says so itself
        // (`state`) when it loads, which is also what fills the prompt in ahead again. If a
        // download was interrupted by a crash, tell the user instead of silently resetting.
        b.engine = match decision {
            RespawnDecision::Tripped => Engine::Failed { model: String::new(), failure: keeps_stopping_failure() },
            _ if downloading_model.is_some() => Engine::Failed {
                model: downloading_model.unwrap_or_default(),
                failure: ModelFailure {
                    kind: "other".into(),
                    sentence: "Iris stopped while downloading. Try again; it picks up where it stopped.".into(),
                    needed: String::new(),
                    free: String::new(),
                    can_retry: true,
                },
            },
            _ => Engine::Idle,
        };
        cx.notify();
    });
    // Fail any in-flight checks so panels don't spin forever and Quick Fix doesn't wedge.
    let pending: Vec<OnEvent> = CHECKS.with(|c| c.borrow_mut().drain().map(|(_, cb)| cb).collect());
    let problem = brain_gone_problem();
    for mut cb in pending {
        cb(Event::Failed(problem.clone()), cx);
    }
    match decision {
        RespawnDecision::RetryAfter(delay) => {
            eprintln!("brain: starting it again in {} s", delay.as_secs());
            respawn_after(delay, brain, cx);
        }
        RespawnDecision::Tripped => eprintln!("brain: it keeps stopping; not starting it again until Iris is reopened"),
        RespawnDecision::Stopping => {}
    }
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
                after_stop(&brain, cx);
            }
        });
    })
    .detach();
}

// Queued background tone prewarms when `.ready` arrived while a cold check was already running.
thread_local! {
    static PREWARM_PENDING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn prewarm_shown_tones() {
    let s = crate::app::settings();
    let list = crate::tones::ToneList::from_settings(&s);
    let tones = list.shown();
    let starting = list.starting_for(None);
    let first = tones.iter().find(|m| m.id == starting).cloned().unwrap_or_else(Mode::fix);
    prewarm(&first);
    // Prewarm the remaining shown tones in the background (real checks preempt background
    // prewarms within one graph node on both MLX and in-process llama.cpp) so switching tones
    // with Tab hits a resident prefix slot instead of cold-prefilling the system prompt.
    // Under light mode on Windows, hydrate only the top secondary tone so 8 GB PCs keep Fix +
    // primary tone hot in their 2 resident RAM/iGPU slots without extra background work.
    if !s.light_mode_active() {
        for m in &tones {
            if m.id != first.id {
                prewarm(m);
            }
        }
    } else if cfg!(windows) {
        if let Some(second) = tones.iter().find(|m| m.id != first.id) {
            prewarm(second);
        }
    }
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
fn handle(v: Value, brain: &Entity<Brain>, cx: &mut App) -> bool {
    match v["event"].as_str().unwrap_or("") {
        "state" => {
            let model = v["model"].as_str().unwrap_or("").to_string();
            let engine = match v["state"].as_str().unwrap_or("") {
                "downloading" => Engine::Downloading { model, fraction: v["fraction"].as_f64().unwrap_or(0.0) },
                "loading" => Engine::Loading(model),
                "ready" => Engine::Ready(model),
                "failed" => Engine::Failed {
                    model,
                    failure: ModelFailure {
                        kind: v["failure"]["kind"].as_str().unwrap_or("other").into(),
                        sentence: v["failure"]["sentence"].as_str().unwrap_or("").into(),
                        can_retry: v["failure"]["canRetry"].as_bool().unwrap_or(true),
                        needed: v["failure"]["needed"].as_str().unwrap_or("").into(),
                        free: v["failure"]["free"].as_str().unwrap_or("").into(),
                    },
                },
                _ => Engine::Idle,
            };
            // Ready: fill in the fixed part of the prompt for the tone the panel opens on, as the
            // Swift app does, so the first check doesn't pay for it. If a cold check is already
            // generating, defer until it finishes so Engine.prewarm doesn't bail on activeGenerations > 0.
            let became_ready = matches!(engine, Engine::Ready(_)) && !matches!(brain.read(cx).engine, Engine::Ready(_));
            if !matches!(engine, Engine::Ready(_)) {
                PREWARM_PENDING.with(|p| p.set(false));
            }
            brain.update(cx, |b, cx| {
                b.engine = engine;
                cx.notify();
            });
            if became_ready {
                if CHECKS.with(|c| c.borrow().is_empty()) {
                    prewarm_shown_tones();
                } else {
                    PREWARM_PENDING.with(|p| p.set(true));
                }
            }
        }
        "hello" => {
            let models = v["models"].as_array().cloned().unwrap_or_default().iter().map(|m| ModelInfo {
                id: m["id"].as_str().unwrap_or("").into(),
                download_size: m["downloadSize"].as_str().unwrap_or("").into(),
                download_bytes: m["downloadBytes"].as_u64().unwrap_or(0),
                model_bytes: m["modelBytes"].as_u64().unwrap_or(0),
                downloaded: m["downloaded"].as_bool().unwrap_or(false),
            }).collect();
            brain.update(cx, |b, cx| {
                b.models = models;
                b.recommended = v["recommended"].as_str().map(Into::into);
                b.chosen = v["chosen"].as_str().map(Into::into);
                cx.notify();
            });
        }
        "partial" | "finished" | "failed" => {
            let Some(id) = v["id"].as_i64() else { return false };
            let event = match v["event"].as_str() {
                Some("partial") => Event::Partial(v["text"].as_str().unwrap_or("").into()),
                Some("finished") => Event::Finished(answer(&v["result"]), v["result"]["changedWords"].as_u64().unwrap_or(0) as usize),
                _ => Event::Failed(Problem { check_failed: v["checkFailed"].as_bool().unwrap_or(false), ..problem(&v["problem"]) }),
            };
            deliver(id, event, cx);
        }
        // Its reader thread's last word (the pipe closed): `stopped` takes it from there.
        "gone" => return true,
        _ => {}
    }
    false
}

/// Someone is still listening for check `id` (it hasn't finished or been cancelled).
pub fn waiting(id: i64) -> bool {
    CHECKS.with(|c| c.borrow().contains_key(&id))
}

/// Hands check `id`'s news to whoever asked (nobody, once it's finished or cancelled).
pub fn deliver(id: i64, event: Event, cx: &mut App) {
    let last = !matches!(event, Event::Partial(_));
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

fn answer(r: &Value) -> Answer {
    let segments = r["segments"].as_array().cloned().unwrap_or_default().iter().filter_map(|s| {
        let kind = s.get(0)?.as_str()?;
        let text = s.get(1)?.as_str()?.to_string();
        Some(match kind {
            "added" => Seg::Added(text),
            "removed" => Seg::Removed(text),
            _ => Seg::Same(text),
        })
    }).collect();
    let verdict = match r["verdict"].as_str() {
        Some("unchanged") => Some(Verdict::Unchanged),
        Some("minor") => Some(Verdict::Minor),
        Some("heavy") => Some(Verdict::Heavy),
        _ => None,
    };
    let keep = r["keep"].as_array().map(|a| a.iter().filter_map(|c| Some((c["from"].as_str()?.to_string(), c["to"].as_str()?.to_string()))).collect()).unwrap_or_default();
    Answer { fix: r["mode"].as_str() == Some("fix"), text: r["text"].as_str().unwrap_or("").into(), segments, verdict, translated: r["translated"].as_bool().unwrap_or(false), keep }
}

fn problem(p: &Value) -> Problem {
    Problem {
        note: p["note"].as_str().unwrap_or("").into(),
        lead: p["lead"].as_str().unwrap_or("").into(),
        detail: p["detail"].as_str().unwrap_or("").into(),
        can_retry: p["canRetry"].as_bool().unwrap_or(false),
        circled: p["circled"].as_bool().unwrap_or(false),
        check_failed: false,
    }
}

// MARK: - Asking

/// Hands the settings the brain needs to it: the model, when to free memory, and light mode.
pub fn configure(_cx: &mut App) {
    let s = crate::app::settings();
    let request = json!({"op": "configure", "model": s.model, "idleMinutes": s.idle_minutes, "onboarded": s.onboarded, "lightMode": s.light_mode_active()});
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
                                needed: String::new(),
                                free: String::new(),
                                can_retry: true,
                            }
                        };
                        if let Some(brain) = get(cx) {
                            brain.update(cx, |b, cx| {
                                b.engine = Engine::Failed { model: String::new(), failure };
                                cx.notify();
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
    if !send(json!({"op": "load", "allowDownload": allow_download})) {
        report_send_failed("Iris stopped. Try again in a moment, or reopen Iris.");
    }
}

/// Deletes the model `id` from disk (`ModelDialogs.delete`); the brain lets go of it first if
/// it's the chosen one, then says which models are on disk.
pub fn delete(id: &str) {
    if !send(json!({"op": "delete", "model": id})) {
        report_send_failed("Iris stopped before it could delete the model. Reopen Iris and try again.");
    }
}

pub fn unload() {
    send(json!({"op": "unload"}));
}

/// Checks `text` in `mode`; `on` hears its answers as they stream, then the end. Returns its
/// number, for `cancel`.
pub fn check(text: &str, mode: &Mode, retry: bool, on: impl FnMut(Event, &mut App) + 'static) -> i64 {
    let id = NEXT.with(|n| {
        let mut n = n.borrow_mut();
        *n += 1;
        *n
    });
    CHECKS.with(|c| c.borrow_mut().insert(id, Box::new(on)));
    if crate::mock::on() {
        crate::mock::answer_later(id, text, mode);
        return id;
    }
    let s = crate::app::settings();
    #[allow(unused_mut)]
    let mut req = json!({"op": "check", "id": id, "text": text, "mode": mode.json(), "retry": retry,
                "glossary": s.glossary, "styleRules": s.style_rules});
    // Windows: the language check is worked out here (the Mac's brain asks the Mac's own; on
    // Windows the brain has no OS spell checker). Trained Windows models never consume spelling
    // hints, so skip `ISpellChecker::Suggest` and only open COM dictionaries when Hinglish
    // density actually requires them.
    #[cfg(windows)]
    windows_language(&mut req, text);
    if !send(req) {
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
    id
}

#[cfg(windows)]
fn windows_language(req: &mut Value, text: &str) {
    thread_local! {
        static DICT: crate::spelling_win::Dictionaries = crate::spelling_win::Dictionaries::open();
    }
    let foreign = crate::spelling_win::looks_foreign_lazy(text, |check| DICT.with(|d| check(d)));
    req["looksForeign"] = json!(foreign);
}

/// Stops a check; its callback hears nothing more.
pub fn cancel(id: i64) {
    CHECKS.with(|c| c.borrow_mut().remove(&id));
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

/// Fills in the fixed part of the prompt for `mode` ahead of time.
pub fn prewarm(mode: &Mode) {
    let s = crate::app::settings();
    send(json!({"op": "prewarm", "mode": mode.json(), "glossary": s.glossary, "styleRules": s.style_rules}));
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

#[cfg(test)]
mod tests {
    // Named one by one: `super::*` would bring in GPUI's own `test` attribute over the standard one.
    use super::{Engine, RESPAWN_BACKOFF, RESPAWN_WINDOW, RespawnDecision, RespawnPolicy, gone_problem, keeps_stopping_failure};
    use std::time::{Duration, Instant};

    const S: Duration = Duration::from_secs(1);
    const MIN: Duration = Duration::from_secs(60);
    use RespawnDecision::{RetryAfter, Stopping, Tripped};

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
}
