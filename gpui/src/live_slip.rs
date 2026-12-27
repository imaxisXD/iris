//! The menu bar slip, live: hanging from the flower in the menu bar, or on its own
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
    /// Maximum window height in points (below the menu bar / above the Dock) before the slip scrolls.
    #[cfg(not(windows))]
    pub max_height: Option<f32>,
    #[cfg(windows)]
    pub physical_anchor: Option<PhysicalAnchor>,
}

#[cfg(feature = "tooling")]
impl Placement {
    pub fn top_at(origin: Point<Pixels>) -> Self {
        Self {
            origin,
            size: size(px(slip::WIDTH + 36.0), px(480.0)),
            tail: slip::Tail::default(),
            display_id: None,
            #[cfg(not(windows))]
            max_height: None,
            #[cfg(windows)]
            physical_anchor: None,
        }
    }
}

/// Pure macOS placement under a menu bar flower `anchor = [ax, ay, aw, ah]` inside the screen's
/// usable visible frame `visible = [vx, vy, vw, vh]` (both in screen points, top-left origin).
/// Clamps the slip paper inside `[vx + 8, vx + vw - 8]` and shifts `Tail { edge: Top, offset }`
/// so the hand-cut tail keeps pointing straight at the menu bar flower even at screen edges, while
/// capping height to the available vertical room below the menu bar.
pub fn place_under_menubar(anchor: [f64; 4], visible: [f64; 4], slip_w: f32) -> Placement {
    const SIDE_PAD: f64 = 18.0;
    const MARGIN: f64 = 8.0;
    const TOP_GAP: f64 = 2.0;
    const DEFAULT_INIT_H: f32 = 480.0;
    const MIN_HEIGHT: f32 = 160.0;

    let [ax, ay, aw, ah] = anchor;
    let [vx, vy, vw, vh] = visible;
    let screen_cap = slip::max_width_for_screen(vw as f32);
    let slip_w_f64 = (slip_w.min(screen_cap) as f64).max(120.0);
    let win_w = slip_w_f64 + SIDE_PAD * 2.0;
    let anchor_cx = ax + aw / 2.0;
    let ideal_win_x = anchor_cx - win_w / 2.0;

    // Keep the paper (`win_x + SIDE_PAD .. win_x + win_w - SIDE_PAD`) inside `[vx + MARGIN, vx + vw - MARGIN]`.
    let min_win_x = vx + MARGIN - SIDE_PAD;
    let max_win_x = vx + vw - MARGIN - win_w + SIDE_PAD;
    let win_x = if max_win_x >= min_win_x {
        ideal_win_x.clamp(min_win_x, max_win_x)
    } else {
        // Very narrow display: centre the paper horizontally inside the visible frame.
        vx + (vw - win_w) / 2.0
    };

    let max_tail_off = ((slip_w_f64 / 2.0) - 22.0).max(0.0);
    let tail_offset = (ideal_win_x - win_x).clamp(-max_tail_off, max_tail_off) as f32;

    let win_y = (ay + ah + TOP_GAP).max(vy);
    let avail_h = ((vy + vh - win_y - MARGIN) as f32)
        .max(MIN_HEIGHT)
        .min((vh as f32).max(MIN_HEIGHT));
    let init_h = DEFAULT_INIT_H.min(avail_h);

    Placement {
        origin: point(px(win_x as f32), px(win_y as f32)),
        size: size(px(win_w as f32), px(init_h)),
        tail: slip::Tail { edge: slip::TailEdge::Top, offset: tail_offset },
        display_id: None,
        #[cfg(not(windows))]
        max_height: Some(avail_h),
        #[cfg(windows)]
        physical_anchor: None,
    }
}

/// Width of the slip for the app's current state (used before opening so screen clamping matches).
pub fn current_slip_width(cx: &App) -> f32 {
    let setup_complete = crate::live_setup::progress(cx).is_complete();
    let chosen = crate::live_setup::chosen_id(cx);
    let chosen_on_disk = crate::live_setup::chosen_on_disk(cx);
    let engine = crate::brain::get(cx).map_or(Engine::Idle, |b| {
        with_away(project_brain_engine(&b.read(cx).engine, chosen.as_deref(), chosen_on_disk), crate::live_place::away(cx)).0
    });
    let posture = crate::update_watch::posture(cx);
    let listener_blocked = setup_complete
        && !crate::hotkey::tap_listener_ready()
        && crate::app::with_settings(|s| slip::listener_blocked_line(s.open_shortcut, s.quick_fix_shortcut).is_some());
    let groups = slip::rows_for_engine_with_listener(
        crate::hotkey::any_conflict(),
        listener_blocked,
        setup_complete,
        engine,
        posture.slip_command.as_deref(),
    );
    let probe = Slip {
        engine,
        groups,
        highlighted: None,
        busy: vec![],
        setup_line: None,
        setup_garden: None,
        update_line: posture.slip_header_line,
        problem_line: None,
        updating: None,
        page: None,
    };
    slip::width_for(&probe)
}

/// Computes the next highlighted row ID for ↑/↓ navigation; returns `None` safely when `ids` is empty.
fn step_highlight(ids: &[&'static str], current: Option<&'static str>, down: bool) -> Option<&'static str> {
    if ids.is_empty() {
        return None;
    }
    let at = current.and_then(|h| ids.iter().position(|i| *i == h));
    let n = ids.len();
    let next = match (at, down) {
        (None, true) => 0,
        (None, false) => n - 1,
        (Some(i), true) => (i + 1).min(n - 1),
        (Some(i), false) => i.saturating_sub(1),
    };
    Some(ids[next])
}

pub struct SlipView {
    pub start: Instant,
    /// When it opened, for its grow out of the flower.
    pub opened: Instant,
    pub engine: Engine,
    pub highlighted: Option<&'static str>,
    /// The page's button Tab has gone to, by what it says (the same place holds another a moment
    /// later): Return and Space press it. None: they press the main one.
    on: Option<&'static str>,
    pub page: bool,
    pub busy: Vec<&'static str>,
    pub focus: FocusHandle,
    pub reduce_motion: bool,
    /// What Settings… does (opens the Settings window, when there is one).
    pub on_settings: Option<std::rc::Rc<dyn Fn(&mut Window, &mut App)>>,
    /// Which edge the paper's tail sits on and its offset from centre.
    pub tail: slip::Tail,
    /// Vertical scroll state when the slip exceeds the available screen height (short/200%-zoomed screens).
    scroll: ScrollHandle,
    /// Last measured natural wrapper height (points) from the `fit` canvas.
    content_h: std::rc::Rc<std::cell::Cell<f32>>,
    /// Whether natural height exceeds the viewport cap and needs vertical scrolling.
    needs_scroll: std::rc::Rc<std::cell::Cell<bool>>,
    /// Non-Windows: maximum window height in points from `Placement`.
    #[cfg(not(windows))]
    pub max_height: Option<f32>,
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
    /// Report this has a row.
    keeps_stopping: bool,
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
    /// True when the available release is already verified and staged on disk (`Install & reopen`).
    pub update_staged: bool,
    /// The page's buttons' hover and press, as they move.
    pub anim: std::rc::Rc<std::cell::RefCell<crate::interact::Anim>>,
    _watch: Option<Subscription>,
    _watch_settings: Subscription,
    _watch_update: Subscription,
    _watch_policy: Subscription,
    _watch_install: Subscription,
    #[cfg(windows)]
    _watch_active: Option<Subscription>,
    /// macOS: global click monitor that dismisses the slip on an outside click; stopped in `Drop`.
    #[cfg(target_os = "macos")]
    monitor_id: Option<u64>,
    /// Periodic garden/progress timer (strictly `None` when static under Reduce Motion or light mode).
    tick_task: Option<Task<()>>,
    tick_interval_ms: u64,
    /// It arrived as the slip wanted (`arrived`), not one put away while it was on its way: only
    /// then does its going count as the slip closing.
    counted: bool,
}

thread_local! {
    static SLIP_OPEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// True while the menu bar / tray paper slip window is currently open.
pub fn is_open() -> bool {
    SLIP_OPEN.with(|o| o.get())
}

impl Drop for SlipView {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        if let Some(id) = self.monitor_id.take() {
            crate::monitor::stop(id);
        }
        // One put away on its way never counted as open: its going mustn't close the slip that
        // was asked for after it.
        if !self.counted {
            return;
        }
        SLIP_OPEN.with(|o| o.set(false));
        #[cfg(windows)]
        crate::tray::note_slip_closed();
    }
}

/// Puts the slip away once the window its row asked for is there (`coming` says it's still on
/// its way, for up to a second): on Windows the foreground then passes from the slip to that
/// window, never to the app behind for a moment.
fn leave_when_there(window: &mut Window, cx: &mut Context<SlipView>, coming: fn() -> bool) {
    if !coming() {
        window.remove_window();
        return;
    }
    let me = window.window_handle();
    cx.spawn(async move |_, cx| {
        for _ in 0..60 {
            if !coming() {
                break;
            }
            cx.background_executor().timer(Duration::from_millis(16)).await;
        }
        let _ = cx.update_window(me, |_, window, _| window.remove_window());
    })
    .detach();
}

/// Projects the brain's model-scoped engine state onto the menu bar slip for `chosen`,
/// ignoring failures, downloads, loads, or ready states that belonged to a different model.
fn project_brain_engine(engine: &crate::brain::Engine, chosen: Option<&str>, chosen_on_disk: bool) -> (Engine, Option<String>) {
    if !engine.applies_to(chosen) {
        return if chosen_on_disk {
            (Engine::Idle, None)
        } else {
            let name = chosen.map(|id| crate::model_compare::spec(id).name).unwrap_or("This model");
            (Engine::NotDownloaded, Some(crate::words::ws(format!("{name} isn't on this Mac yet. Download it below or in Settings."))))
        };
    }
    match engine {
        crate::brain::Engine::Idle if !chosen_on_disk => {
            let name = chosen.map(|id| crate::model_compare::spec(id).name).unwrap_or("This model");
            (Engine::NotDownloaded, Some(crate::words::ws(format!("{name} isn't on this Mac yet. Download it below or in Settings."))))
        }
        crate::brain::Engine::Idle => (Engine::Idle, None),
        crate::brain::Engine::Downloading { fraction, .. } => (Engine::Downloading(*fraction), None),
        crate::brain::Engine::Loading(_) => (Engine::Loading, None),
        crate::brain::Engine::Ready(_) => (Engine::Ready, None),
        crate::brain::Engine::Failed { failure, .. } => {
            if !chosen_on_disk && failure.kind == "notDownloaded" {
                (Engine::NotDownloaded, Some(failure.sentence.clone()))
            } else {
                (Engine::Idle, Some(failure.sentence.clone()))
            }
        }
    }
}

/// The chosen drive isn't connected (`away`: its name): Something's off, with the one sentence
/// that says which drive and what to do. Never "Not downloaded", and no Download row. A model
/// already in memory keeps its own state (it still answers until it's let go of).
fn with_away(projected: (Engine, Option<String>), away: Option<String>) -> (Engine, Option<String>) {
    match (away, projected.0) {
        (Some(_), Engine::Ready | Engine::Loading) => projected,
        (Some(drive), _) => (Engine::Idle, Some(crate::place::away_sentence(&drive))),
        (None, _) => projected,
    }
}

impl SlipView {
    pub fn new(cx: &mut Context<Self>) -> SlipView {
        if !crate::hotkey::tap_listener_ready() && !crate::pages::shortcuts::is_recording() {
            crate::hotkey::refresh();
        } else {
            crate::hotkey::recheck(false, cx);
        }
        let mut v = SlipView {
            start: Instant::now(),
            opened: Instant::now(),
            engine: Engine::Idle,
            highlighted: None,
            on: None,
            page: false,
            busy: vec![],
            focus: cx.focus_handle(),
            reduce_motion: reduce_motion(),
            on_settings: None,
            tail: slip::Tail::default(),
            scroll: ScrollHandle::new(),
            content_h: std::rc::Rc::new(std::cell::Cell::new(0.0)),
            needs_scroll: std::rc::Rc::new(std::cell::Cell::new(false)),
            #[cfg(not(windows))]
            max_height: None,
            #[cfg(windows)]
            physical_anchor: None,
            #[cfg(windows)]
            return_target: None,
            #[cfg(windows)]
            seen_active: false,
            #[cfg(windows)]
            last_applied_px: std::rc::Rc::new(std::cell::Cell::new((0, 0))),
            problem: None,
            keeps_stopping: false,
            setup_complete: true,
            setup_line: None,
            setup_garden: None,
            update: crate::updater::phase(cx),
            watch_verdict: crate::update_watch::verdict(cx),
            update_posture: crate::update_watch::posture(cx),
            install_phase: crate::update_install::phase_on_page(cx),
            update_staged: crate::update_watch::verdict(cx)
                .target()
                .is_some_and(|t| crate::update_install::is_staged_for(t, cx)),
            anim: Default::default(),
            _watch_settings: {
                let sig = crate::app::settings_signal(cx);
                cx.observe(&sig, |v, _, cx| {
                    v.sync(cx);
                    cx.notify();
                })
            },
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
                                    v.scroll.set_offset(point(px(0.0), px(0.0)));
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
                    v.update_staged = v
                        .watch_verdict
                        .target()
                        .is_some_and(|t| crate::update_install::is_staged_for(t, cx));
                    cx.notify();
                })
            },
            _watch_install: {
                let st = crate::update_install::state(cx);
                cx.observe(&st, |v, _, cx| {
                    v.install_phase = crate::update_install::phase_on_page(cx);
                    v.update_staged = v
                        .watch_verdict
                        .target()
                        .is_some_and(|t| crate::update_install::is_staged_for(t, cx));
                    cx.notify();
                })
            },
            // The model's state changes: draw the slip again.
            _watch: crate::brain::get(cx).map(|b| cx.observe(&b, |v, _, cx| { v.sync(cx); cx.notify() })),
            #[cfg(windows)]
            _watch_active: None,
            #[cfg(target_os = "macos")]
            monitor_id: None,
            tick_task: None,
            tick_interval_ms: 0,
            counted: false,
        };
        v.sync(cx);
        v
    }

    /// Arms the Slip's periodic garden/progress timer strictly when the garden or an update/model
    /// progress bar is actually animating; drops it completely (0 wakeups) when static.
    fn sync_tick(&mut self, cx: &mut Context<Self>) {
        let driven = crate::driven::on();
        let light = crate::app::with_settings(|s| s.light_mode_active());
        let updating = matches!(self.update, crate::updater::Phase::Updating(_))
            || self.install_phase.is_user_visible_progress();
        let active = updating || (!driven && matches!(self.engine, Engine::Downloading(_) | Engine::Loading));
        let want_ms = if active || (!driven && !self.reduce_motion && !light) {
            let dur = if driven { Duration::from_millis(200) } else { crate::garden::frame_interval(light) };
            Some(dur.as_millis() as u64)
        } else {
            None
        };
        match want_ms {
            None => {
                self.tick_task = None;
                self.tick_interval_ms = 0;
            }
            Some(ms) => {
                if self.tick_task.is_some() && self.tick_interval_ms == ms {
                    return;
                }
                self.tick_interval_ms = ms;
                let interval = Duration::from_millis(ms.max(16));
                self.tick_task = Some(cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor().timer(interval).await;
                        if this.update(cx, |_, cx| cx.notify()).is_err() {
                            return;
                        }
                    }
                }));
            }
        }
    }

    /// The model's state from the brain, when it's running (the made-up one otherwise).
    fn sync(&mut self, cx: &App) {
        let Some(brain) = crate::brain::get(cx) else { return };
        let p = crate::live_setup::progress(cx);
        self.setup_complete = p.is_complete();
        self.setup_line = crate::live_setup::slip_line_for(&p, cx);
        self.setup_garden = (!self.setup_complete).then(|| crate::setup::garden_stage(p.garden()));
        let chosen = crate::live_setup::chosen_id(cx);
        let chosen_on_disk = crate::live_setup::chosen_on_disk(cx);
        let away = crate::live_place::away(cx);
        let b = brain.read(cx);
        let problem_is_stopping = away.is_none() && b.engine.keeps_stopping();
        let (engine, problem) = with_away(project_brain_engine(&b.engine, chosen.as_deref(), chosen_on_disk), away);
        self.engine = engine;
        self.problem = problem;
        self.keeps_stopping = problem_is_stopping;
        // Loading dims its row; Downloading exposes "Stop download" as a live command (parity with Settings › Model).
        self.busy = if matches!(self.engine, Engine::Loading) { vec!["model"] } else { vec![] };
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

    /// The rows as they stand, for drawing them and for the arrow keys.
    fn rows(&self, listener_blocked: bool) -> Vec<Vec<slip::Command>> {
        let rows = slip::rows_for_engine_with_listener(
            crate::hotkey::any_conflict(),
            listener_blocked,
            self.setup_complete,
            self.engine,
            self.update_posture.slip_command.as_deref(),
        );
        slip::with_report(rows, self.keeps_stopping)
    }

    fn shown(&self) -> Slip {
        let page = self.page.then(|| self.page_now());
        let updating = if self.install_phase.is_user_visible_progress() {
            self.install_phase.progress_fraction()
        } else if let crate::updater::Phase::Updating(since) = self.update {
            Some(crate::updater::progress(since.elapsed().as_secs_f64()))
        } else {
            None
        };
        let install_error = match &self.install_phase {
            crate::update_install::InstallPhase::Failed { message, .. } => Some(message.clone()),
            _ => None,
        };
        let listener_line = (self.setup_complete && !crate::hotkey::tap_listener_ready())
            .then(|| crate::app::with_settings(|s| slip::listener_blocked_line(s.open_shortcut, s.quick_fix_shortcut)))
            .flatten();
        let listener_blocked = listener_line.is_some();
        let problem_line = self
            .problem
            .clone()
            .or(install_error)
            .or_else(|| self.setup_complete.then(|| slip::conflict_line(crate::hotkey::conflicts())).flatten())
            .or(listener_line);
        Slip {
            engine: self.engine,
            groups: self.rows(listener_blocked),
            highlighted: self.highlighted,
            busy: self.busy.clone(),
            setup_line: self.setup_line.clone(),
            setup_garden: self.setup_garden,
            update_line: self.update_posture.slip_header_line.clone(),
            problem_line,
            updating,
            page,
        }
    }

    /// The Updates page as it stands.
    fn page_now(&self) -> Page {
        update_page(&self.update, &self.watch_verdict, &self.install_phase, self.update_staged)
    }

    /// A row (or Back) pressed: what the Swift slip does, with made-up answers.
    fn press(&mut self, id: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        match id {
            "quit" => cx.quit(),
            "back" => {
                self.page = false;
                self.on = None;
                self.anim.borrow_mut().reset();
                self.scroll.set_offset(point(px(0.0), px(0.0)));
            }
            // Check for Updates turns the page; when an update is already running, failed, or
            // known from the signed feed, show that state right away instead of clobbering it.
            "update" => {
                self.page = true;
                self.scroll.set_offset(point(px(0.0), px(0.0)));
                let keep_state = self.install_phase.is_user_visible_progress()
                    || matches!(self.install_phase, crate::update_install::InstallPhase::Failed { .. })
                    || matches!(self.update, crate::updater::Phase::Updating(_))
                    || self.known_watch_status().is_some();
                if !keep_state {
                    crate::updater::start(cx);
                }
            }
            // An update that didn't install: the button does what it says, Try again or Download.
            "page-action" | "page-other" if matches!(self.install_phase, crate::update_install::InstallPhase::Failed { .. }) => {
                let page = self.page_now();
                let pressed = if id == "page-action" { page.button } else { page.other };
                let crate::update_install::InstallPhase::Failed { target, manual_url, .. } = &self.install_phase else { return };
                match (pressed, self.effective_status()) {
                    (
                        Some("Try again"),
                        Some(crate::updater::Status::NewRelease(tag, _, Some(zip)) | crate::updater::Status::RequiredRelease(tag, _, Some(zip), _)),
                    ) => crate::updater::install_release(tag, zip, cx),
                    (Some("Try again"), _) => {
                        let ver = crate::update_policy::SemVer::parse(target);
                        let url = ver.as_ref().and_then(|ver| {
                            crate::update_policy::download_url(ver, crate::update_policy::current_platform(), crate::update_feed::local_asset_base().as_deref())
                        });
                        match ver.zip(url) {
                            Some((ver, url)) => crate::update_install::install(ver, url, manual_url.clone(), cx),
                            None => crate::controls::open_url(manual_url),
                        }
                    }
                    _ => crate::controls::open_url(manual_url),
                }
            }
            // The answer's own button: Update & reopen, Install & reopen, Download, Check again, Cancel.
            "page-action" => {
                if self.install_phase.is_cancellable() {
                    crate::update_install::cancel(cx);
                } else if let Some(status) = self.effective_status() {
                    match status {
                        // Keep the slip open on the live Updating progress page (never vanish silently!).
                        crate::updater::Status::NewRelease(tag, _, Some(zip))
                        | crate::updater::Status::RequiredRelease(tag, _, Some(zip), _) => {
                            crate::updater::install_release(tag, zip, cx);
                        }
                        // From the download it can't: it moves to Applications first.
                        crate::updater::Status::NewRelease(_, _, None) | crate::updater::Status::RequiredRelease(_, _, None, _) if crate::move_in::loose() => {
                            crate::move_in::ask_again();
                            crate::live_setup::show(cx);
                            leave_when_there(window, cx, crate::live_setup::on_its_way);
                        }
                        crate::updater::Status::NewRelease(_, page, None)
                        | crate::updater::Status::RequiredRelease(_, page, None, _) => crate::controls::open_url(&page),
                        crate::updater::Status::Failed(_)
                        | crate::updater::Status::Recalled(_)
                        | crate::updater::Status::UpToDate => crate::updater::start(cx),
                        crate::updater::Status::Behind(..) => {
                            window.remove_window();
                            crate::updater::install(cx);
                        }
                        _ => {}
                    }
                }
            }
            // With the brain: Free / Stop download unloads; Download model downloads; Wake Iris up loads.
            // The slip stays open and follows the model's state.
            // The drive is away: look for it again, and load if it's back; the header says what's off meanwhile.
            "model" if crate::live_place::away(cx).is_some() => {
                crate::live_place::look_now(cx);
                // Connected since: the press does what it says.
                if crate::live_place::away(cx).is_none() && !crate::mock::on() {
                    crate::brain::load(false);
                }
            }
            "model" if crate::brain::get(cx).is_some() => match self.engine {
                Engine::Ready | Engine::Downloading(_) => crate::brain::unload(),
                Engine::NotDownloaded => crate::brain::load(true),
                Engine::Idle => crate::brain::load(false),
                Engine::Loading => {}
            },
            // Wake Iris up keeps the slip open: the row dims, the header wakes up, then it's ready.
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
            "report" | "page-report" => {
                crate::live_settings::report(cx);
                leave_when_there(window, cx, crate::live_settings::on_its_way);
            }
            "shortcut" => {
                crate::open_settings(crate::settings::Page::Shortcuts, cx);
                leave_when_there(window, cx, crate::live_settings::on_its_way);
            }
            "setup" if crate::brain::get(cx).is_some() => {
                crate::live_setup::show(cx);
                leave_when_there(window, cx, crate::live_setup::on_its_way);
            }
            "settings" => {
                if let Some(open) = self.on_settings.clone() {
                    open(window, cx);
                }
                leave_when_there(window, cx, crate::live_settings::on_its_way);
            }
            _ => window.remove_window(),
        }
        cx.notify();
    }

    fn effective_max_height(&self) -> Option<f32> {
        #[cfg(windows)]
        {
            self.physical_anchor.map(|anchor| {
                let avail_px = match self.tail.edge {
                    slip::TailEdge::Bottom => (anchor.y_px - anchor.mon_top_px).max(160),
                    slip::TailEdge::Top => (anchor.mon_bottom_px - anchor.y_px).max(160),
                    slip::TailEdge::None => (anchor.mon_bottom_px - anchor.mon_top_px - (16.0 * anchor.scale).round() as i32).max(160),
                };
                (avail_px as f32 / anchor.scale).max(160.0)
            })
        }
        #[cfg(not(windows))]
        {
            self.max_height
        }
    }

    fn scroll_by(&self, dy: f32) {
        let Some(cap_h) = self.effective_max_height() else { return };
        let travel = (self.content_h.get() - cap_h).max(0.0);
        if travel <= 0.0 {
            return;
        }
        let cur = -f32::from(self.scroll.offset().y);
        let next = (cur + dy).clamp(0.0, travel);
        self.scroll.set_offset(point(px(0.0), px(-next)));
    }

    fn scroll_row_into_view(&self, idx: usize, total: usize) {
        if !self.needs_scroll.get() {
            return;
        }
        let Some(cap_h) = self.effective_max_height() else { return };
        let travel = (self.content_h.get() - cap_h).max(0.0);
        if travel <= 0.0 || total == 0 {
            return;
        }
        let cur = -f32::from(self.scroll.offset().y);
        let next = if idx == 0 {
            0.0
        } else if idx + 1 >= total {
            travel
        } else {
            let row_top = 120.0 + idx as f32 * 36.0;
            let row_bot = row_top + 48.0;
            if row_bot > cur + cap_h {
                (row_bot - cap_h).min(travel)
            } else if row_top < cur {
                row_top.max(0.0)
            } else {
                cur
            }
        };
        self.scroll.set_offset(point(px(0.0), px(-next)));
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        let cmd = if crate::keys::is_mac() { k.modifiers.platform } else { k.modifiers.control };
        let listener_blocked = self.setup_complete
            && !crate::hotkey::tap_listener_ready()
            && crate::app::with_settings(|s| slip::listener_blocked_line(s.open_shortcut, s.quick_fix_shortcut).is_some());
        let ids: Vec<&'static str> = self.rows(listener_blocked)
        .into_iter()
        .flatten()
        .map(|c| c.id)
        .filter(|id| !self.busy.contains(id))
        .collect();
        match k.key.as_str() {
            "escape" if self.page => {
                self.page = false;
                self.on = None;
                self.anim.borrow_mut().reset();
                self.scroll.set_offset(point(px(0.0), px(0.0)));
            }
            "escape" => window.remove_window(),
            "down" | "up" if !self.page => {
                let down = k.key == "down";
                let next = step_highlight(&ids, self.highlighted, down);
                self.highlighted = next;
                if let Some(id) = next
                    && let Some(idx) = ids.iter().position(|i| *i == id)
                {
                    self.scroll_row_into_view(idx, ids.len());
                } else if self.needs_scroll.get() {
                    self.scroll_by(if down { 36.0 } else { -36.0 });
                }
            }
            "down" | "up" if self.page => {
                if self.needs_scroll.get() {
                    self.scroll_by(if k.key == "down" { 36.0 } else { -36.0 });
                } else {
                    return;
                }
            }
            // Tab and the arrows go from button to button on the page, round and round.
            "tab" | "left" | "right" if self.page => {
                let page = self.page_now();
                let titles: Vec<_> = crate::page::buttons(&page).into_iter().map(|(_, title)| title).collect();
                let back = k.key == "left" || k.modifiers.shift;
                let on = self.on.filter(|on| titles.contains(on));
                self.on = crate::interact::next_button(&titles, on, crate::page::main_button(&page), back);
            }
            // Held down from the row that opened the page, it would go on to press what's on it.
            "enter" | "space" if self.page && e.is_held => return,
            "enter" | "space" if self.page => {
                let page = self.page_now();
                let buttons = crate::page::buttons(&page);
                let titles: Vec<_> = buttons.iter().map(|(_, title)| *title).collect();
                let pressed = crate::interact::pressed_button(&titles, self.on, crate::page::main_button(&page));
                self.on = self.on.filter(|on| titles.contains(on));
                if let Some((id, _)) = buttons.into_iter().find(|(_, title)| Some(*title) == pressed) {
                    self.press(id, window, cx);
                }
            }
            "enter" | "space" if !self.page => {
                if let Some(id) = self.highlighted
                    && ids.contains(&id)
                {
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
        let quiet = self.reduce_motion || crate::driven::on() || (crate::app::with_settings(|s| s.light_mode_active()) && !active);
        let t = if quiet { 1000.0 } else { 1000.001 + self.start.elapsed().as_secs_f64() };
        let entity = cx.entity();
        let hover = {
            let e = entity.clone();
            move |id: &'static str| -> Box<dyn Fn(&bool, &mut Window, &mut App)> {
                let e = e.clone();
                Box::new(move |inside, _, cx| {
                    e.update(cx, |v, cx| {
                        if *inside {
                            if v.highlighted != Some(id) {
                                v.highlighted = Some(id);
                                cx.notify();
                            }
                        } else if v.highlighted == Some(id) {
                            v.highlighted = None;
                            cx.notify();
                        }
                    });
                })
            }
        };
        let press = {
            let e = entity.clone();
            move |id: &'static str| -> Box<dyn Fn(&ClickEvent, &mut Window, &mut App)> {
                let e = e.clone();
                Box::new(move |_, window, cx| {
                    e.update(cx, |v, cx| {
                        // The pointer has it now, not the keyboard.
                        v.on = None;
                        v.press(id, window, cx);
                    })
                })
            }
        };
        let acts = slip::Acts { hover: &hover, press: &press };
        self.sync_tick(cx);
        // Opens from the tail: a small grow out of the flower (0.94 → 1 on SwiftUI's
        // `.spring(duration: 0.28, bounce: 0.18)`), fading in over `DS.Motion.fast.enter`.
        let since = self.opened.elapsed().as_secs_f32() / crate::parts::slow();
        let (k, alpha) = if self.reduce_motion { (1.0, crate::parts::ds_curve(since / 0.15)) } else {
            (0.94 + 0.06 * crate::parts::swift_spring(since, 0.28, 0.18), crate::parts::ds_curve(since / 0.15))
        };
        let anim_end = if self.reduce_motion { 0.18 } else { 0.6 };
        if since < anim_end {
            window.request_animation_frame();
        }
        let shown = self.shown();
        let slip_w = slip::width_for(&shown);
        let tail = self.tail;
        // The Updates page's letter plays from the check's clocks.
        crate::page::set_phase(&self.update);
        let on = self.on.filter(|_| self.page).filter(|on| crate::page::buttons(&self.page_now()).iter().any(|(_, title)| title == on));
        let anim = self.anim.clone();
        anim.borrow_mut().keyed = on.map(crate::page::button_id);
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
        let trace = crate::trace_enabled();
        let (pad_t, pad_b) = match tail.edge {
            slip::TailEdge::Top => (0.0f32, 26.0f32),
            slip::TailEdge::Bottom => (16.0, 0.0),
            slip::TailEdge::None => (14.0, 26.0),
        };
        #[cfg(windows)]
        let physical_anchor = self.physical_anchor;
        #[cfg(windows)]
        let last_applied_px = self.last_applied_px.clone();
        let max_h = self.effective_max_height();
        let content_h_cell = self.content_h.clone();
        let needs_scroll_cell = self.needs_scroll.clone();
        // The window fits the slip: measure it and resize, capping height to the available
        // viewport so short/200%-zoomed screens scroll instead of clipping Quit / Update.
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
                let natural_h = if (k - 1.0).abs() > 0.002 {
                    ((f32::from(b.size.height) - pad_v) / k + pad_v).ceil() + 4.0
                } else {
                    f32::from(b.size.height).ceil()
                };
                content_h_cell.set(natural_h);
                let now_scroll = max_h.is_some_and(|cap| natural_h > cap + 0.5);
                if needs_scroll_cell.get() != now_scroll {
                    needs_scroll_cell.set(now_scroll);
                    window.refresh();
                }
                let want_h = match max_h {
                    Some(cap) => natural_h.min(cap).ceil(),
                    None => natural_h,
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
            // Keep one steady window size across the short opening spring (matching Windows's `/ k`
            // normalization) so macOS doesn't call `NSWindow setFrame:` and reallocate CAMetalLayer
            // 36–72 times during a single slip open.
            let pad_v = pad_t + pad_b;
            let springing = (k - 1.0).abs() > 0.002;
            let natural_h = if springing {
                ((f32::from(b.size.height) - pad_v) / k + pad_v).ceil() + 4.0
            } else {
                f32::from(b.size.height).ceil()
            };
            content_h_cell.set(natural_h);
            let now_scroll = max_h.is_some_and(|cap| natural_h > cap + 0.5);
            if needs_scroll_cell.get() != now_scroll {
                needs_scroll_cell.set(now_scroll);
                window.refresh();
            }
            let clamped_h = match max_h {
                Some(cap) => natural_h.min(cap),
                None => natural_h,
            };
            let want_w = if springing { px((slip_w + 36.0).ceil()) } else { px(f32::from(b.size.width).ceil()) };
            let want = size(want_w, px(clamped_h));
            let tol = if springing { px(3.0) } else { px(0.5) };
            if (window.bounds().size.height - want.height).abs() > tol
                || (window.bounds().size.width - want.width).abs() > tol
            {
                window.resize(want);
            }
        }).absolute().top_0().left_0().size_full();
        // Room round the paper for its shadow (none on the tail's edge so the window never
        // steals clicks from the menu bar or taskbar). `.flex_none()` keeps flexbox from ever
        // compressing the slip when the window resizes.
        let content = div()
            .relative()
            .flex_none()
            .pl(px(18.0))
            .pr(px(18.0))
            .pt(px(pad_t))
            .pb(px(pad_b))
            .child(body)
            .child(fit);
        // The window's root fills the window; when bottom-tailed (above a Windows taskbar) and not
        // scrolling, align to the bottom so the slip sits glued to the taskbar from frame 1.
        let scrolls = self.needs_scroll.get() && max_h.is_some();
        // Named, so a screen reader hears which of the page's buttons Tab has gone to.
        let mut root = div().id("slip").role(Role::Group).aria_label("Iris").relative().size_full().track_focus(&self.focus)
            // The slip's keys are its own: handled once (see the panel's).
            .on_key_down(cx.listener(|v, e: &KeyDownEvent, window, cx| {
                v.key(e, window, cx);
                cx.stop_propagation();
            }));
        if scrolls {
            let cap_h = max_h.unwrap_or(480.0);
            let total_h = self.content_h.get().max(cap_h);
            let scroll_box = div()
                .id("slip-scroll")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .child(content);
            root = root.child(scroll_box);
            if let Some(bar) = slip_scrollbar(slip_w, cap_h, total_h, pad_t, &self.scroll) {
                root = root.child(bar);
            }
        } else {
            if tail.edge == slip::TailEdge::Bottom {
                root = root.flex().flex_col().justify_end();
            }
            root = root.child(content);
        }
        root
    }
}

/// Subtle Iris pen scrollbar shown along the paper's right margin only when a tall slip exceeds
/// the available screen height (short or 200%-zoomed displays).
fn slip_scrollbar(slip_w: f32, cap_h: f32, total_h: f32, pad_t: f32, scroll: &ScrollHandle) -> Option<AnyElement> {
    if total_h <= cap_h + 0.5 {
        return None;
    }
    let top_y = pad_t + 18.0;
    let room = (cap_h - top_y - 14.0).max(40.0);
    let travel = (total_h - cap_h).max(1.0);
    let scrolled = (-f32::from(scroll.offset().y)).clamp(0.0, travel);
    let thumb_h = (room * (cap_h / total_h)).max(24.0).min(room);
    let thumb_y = (scrolled / travel) * (room - thumb_h);
    let track = crate::parts::drawn(
        6.0,
        room,
        crate::pen::hand_line_vertical(53, 0.4, 3.0, 0.0, room),
        Some(1.0),
        crate::riso::over(crate::riso::hue::I12, 0.25, crate::riso::ink::PAPER),
    );
    let thumb = crate::parts::drawn(
        6.0,
        thumb_h,
        crate::pen::hand_line_vertical(57, 0.45, 3.0, 0.0, thumb_h),
        Some(2.6),
        crate::riso::over(crate::riso::hue::I12, 0.58, crate::riso::ink::PAPER),
    );
    Some(
        div()
            .absolute()
            .left(px(18.0 + slip_w - 8.0))
            .top(px(top_y))
            .w(px(6.0))
            .h(px(room))
            .child(crate::parts::at(track, 0.0, 0.0))
            .child(crate::parts::at(thumb, 0.0, thumb_y))
            .into_any_element(),
    )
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

#[cfg(test)]
thread_local! {
    /// What a test has Reduce Motion set to, whatever the computer it runs on has.
    pub static REDUCE_MOTION_IN_TEST: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Whether Reduce Motion is on (`IRIS_REDUCE_MOTION=1` says so for tests).
/// Cached with a 1 s TTL so hot `render()` paths avoid per-frame env + ObjC/Win32 syscalls.
pub fn reduce_motion() -> bool {
    #[cfg(test)]
    if let Some(on) = REDUCE_MOTION_IN_TEST.get() {
        return on;
    }
    if crate::textbridge::under_test() {
        if let Ok(v) = std::env::var("IRIS_REDUCE_MOTION") {
            return v == "1";
        }
    } else {
        static ENV_OVERRIDE: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();
        if let Some(ov) = *ENV_OVERRIDE.get_or_init(|| std::env::var("IRIS_REDUCE_MOTION").ok().map(|v| v == "1")) {
            return ov;
        }
    }
    static OS_CACHE: std::sync::LazyLock<std::sync::Mutex<Option<(Instant, bool)>>> =
        std::sync::LazyLock::new(Default::default);
    if let Ok(guard) = OS_CACHE.lock()
        && let Some((at, val)) = *guard
        && at.elapsed() < Duration::from_secs(1)
    {
        return val;
    }
    let val = query_os_reduce_motion();
    if let Ok(mut guard) = OS_CACHE.lock() {
        *guard = Some((Instant::now(), val));
    }
    val
}

fn query_os_reduce_motion() -> bool {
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

/// Opens the slip at `origin` (top-anchored, as under the Mac menu bar).
#[cfg(feature = "tooling")]
pub fn open(origin: Point<Pixels>, on_settings: Option<std::rc::Rc<dyn Fn(&mut Window, &mut App)>>, cx: &mut App) {
    open_placed(Placement::top_at(origin), on_settings, None, None, cx, |_, _| {})
}

/// Opens the slip at `placement`. Clicking outside closes it: on macOS via global mouse monitor
/// (keeping the front app active), on Windows via window deactivation (`WM_ACTIVATE`, avoiding
/// low-level hooks). Never under test on macOS, where clicks belong to the user. `then` gets the
/// slip once it's open; a `slot` keeps it the only one.
pub fn open_placed(
    placement: Placement,
    on_settings: Option<std::rc::Rc<dyn Fn(&mut Window, &mut App)>>,
    return_target: Option<isize>,
    slot: Option<&'static std::thread::LocalKey<crate::winopen::Slot>>,
    cx: &mut App,
    then: impl FnOnce(WindowHandle<SlipView>, &mut App) + 'static,
) {
    #[cfg(not(windows))]
    let _ = return_target;
    crate::slip::set_solid_paper(true);
    #[cfg(windows)]
    crate::tray::note_slip_opened();
    #[cfg(windows)]
    let opened_raw = std::rc::Rc::new(std::cell::Cell::new(None::<isize>));
    #[cfg(windows)]
    let opened_raw_cb = opened_raw.clone();
    let build = move |window: &mut Window, cx: &mut App| {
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
            #[cfg(not(windows))]
            {
                v.max_height = placement.max_height;
            }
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
    };
    let failed = |_: &mut App| {
        eprintln!("slip: open_window failed");
        #[cfg(windows)]
        crate::tray::note_slip_closed();
    };
    #[cfg(not(windows))]
    let opened_raw = ();
    crate::winopen::open_or(cx, slot, options_for(placement), build, move |handle, cx| arrived(handle, placement, opened_raw, then, cx), failed);
}

/// The slip is open: placed and shown on Windows, and watched for a click outside on macOS.
#[cfg_attr(not(windows), allow(unused_variables))]
fn arrived(
    handle: WindowHandle<SlipView>,
    placement: Placement,
    #[cfg(windows)] opened_raw: std::rc::Rc<std::cell::Cell<Option<isize>>>,
    #[cfg(not(windows))] opened_raw: (),
    then: impl FnOnce(WindowHandle<SlipView>, &mut App),
    cx: &mut App,
) {
    let _ = handle.update(cx, |v, _, _| v.counted = true);
    SLIP_OPEN.with(|o| o.set(true));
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
        let id = crate::monitor::watch_once(crate::monitor::Watch::Clicks, cx, move |cx| {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        });
        let _ = handle.update(cx, |v, _, _| v.monitor_id = Some(id));
    }
    then(handle, cx);
}

/// Whether an update that didn't install can be tried again from here: the new Iris this copy knows of is
/// one it can put in its own place.
fn can_try_again(known: Option<&crate::updater::Status>) -> bool {
    use crate::updater::Status;
    matches!(known, Some(Status::NewRelease(_, _, Some(_)) | Status::RequiredRelease(_, _, Some(_), _)))
        || (crate::update_install::can_self_update() && !crate::update_install::is_app_translocated())
}

/// The Updates page for where the check stands (`UpdateCheck.Words`, the slip's page).
pub(crate) fn update_page(
    phase: &crate::updater::Phase,
    watch_verdict: &crate::update_policy::Verdict,
    install_phase: &crate::update_install::InstallPhase,
    staged: bool,
) -> Page {
    use crate::updater::{Phase, Status};
    if install_phase.is_user_visible_progress() {
        let title = if matches!(install_phase, crate::update_install::InstallPhase::WaitingSafeToQuit { .. }) {
            "The new Iris is ready"
        } else {
            "Updating"
        };
        let fallback = if matches!(install_phase, crate::update_install::InstallPhase::WaitingSafeToQuit { .. }) {
            "The new Iris is ready to install."
        } else {
            "Downloading Iris…"
        };
        return Page {
            title: title.into(),
            lead: install_phase
                .progress_caption()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| fallback.into()),
            outcome: Outcome::Updating,
            changes: vec![],
            button: install_phase.is_cancellable().then_some("Cancel"),
            other: None, warning: false,
            progress: install_phase.progress_fraction(),
        };
    }
    if let crate::update_install::InstallPhase::Failed { message, .. } = install_phase {
        let known = match phase {
            Phase::Answered(status, _) => Some(status.clone()),
            _ => Status::from_verdict(watch_verdict),
        };
        let (button, other) = if can_try_again(known.as_ref()) {
            let (first, other) = crate::update_install::ways_on(message);
            (first, Some(other))
        } else {
            ("Download", None)
        };
        return Page {
            title: "Couldn't update".into(),
            lead: message.chars().take(120).collect(),
            outcome: Outcome::NotInstalled,
            changes: vec![],
            button: Some(button),
            other,
            warning: true,
            progress: None,
        };
    }
    let page_for_status = |status: &Status| {
        let (title, lead, warning) = crate::updater::words(status);
        let outcome = match status {
            Status::UpToDate => Outcome::UpToDate,
            Status::Behind(n, _) => Outcome::Changes(*n),
            Status::NewRelease(..) | Status::RequiredRelease(..) => Outcome::NewIris,
            _ => Outcome::Failed,
        };
        let changes = if let Status::Behind(_, s) = status { s.clone() } else { vec![] };
        let button = match status {
            Status::NewRelease(_, _, Some(_)) | Status::RequiredRelease(_, _, Some(_), _) => {
                Some(if staged { "Install & reopen" } else { "Update & reopen" })
            }
            Status::NewRelease(_, _, None) | Status::RequiredRelease(_, _, None, _) if crate::move_in::loose() => Some("Move to Applications"),
            Status::NewRelease(_, _, None) | Status::RequiredRelease(_, _, None, _) => Some("Download"),
            Status::Failed(_) => Some("Try again"),
            Status::Recalled(_) => Some("Check again"),
            _ => None,
        };
        Page { title, lead, outcome, changes, button, other: None, warning, progress: None }
    };
    match phase {
        Phase::Idle => {
            if let Some(status) = Status::from_verdict(watch_verdict)
                && !matches!(status, Status::UpToDate)
            {
                return page_for_status(&status);
            }
            // The new Iris this page was offering has been taken back: nobody is looking for one.
            if matches!(watch_verdict, crate::update_policy::Verdict::UpToDate) {
                return page_for_status(&Status::UpToDate);
            }
            Page { title: "Updates".into(), lead: "Looking for a new Iris…".into(), outcome: Outcome::Looking, changes: vec![], button: None, other: None, warning: false, progress: None }
        }
        Phase::Looking(_) => Page {
            title: "Updates".into(),
            lead: "Looking for a new Iris…".into(),
            outcome: Outcome::Looking,
            changes: vec![],
            button: None,
            other: None, warning: false,
            progress: None,
        },
        Phase::Updating(since) => Page {
            title: "Updating".into(),
            lead: "Iris quits and reopens when the new version is ready. About a minute.".into(),
            outcome: Outcome::Updating,
            changes: vec![],
            button: None,
            other: None, warning: false,
            progress: Some(crate::updater::progress(since.elapsed().as_secs_f64())),
        },
        Phase::Answered(status, _) => page_for_status(status),
    }
}

#[cfg(test)]
mod tests {
    use super::{place_under_menubar, slip, step_highlight};

    #[test]
    fn a_drive_that_is_away_is_something_off_never_not_downloaded() {
        use super::{Engine, with_away};
        let away = || Some("Samsung T7".to_string());
        let not_downloaded = (Engine::NotDownloaded, Some("Fast isn't here yet.".to_string()));
        let (engine, line) = with_away(not_downloaded.clone(), away());
        assert_eq!(engine, Engine::Idle, "no Download row");
        assert_eq!(line.as_deref(), Some("Iris keeps its model on Samsung T7, which isn't connected. Connect it and Iris carries on."));
        // A model still in memory answers, and says so.
        assert_eq!(with_away((Engine::Ready, None), away()), (Engine::Ready, None));
        assert_eq!(with_away(not_downloaded.clone(), None), not_downloaded);
    }

    #[test]
    fn place_under_menubar_center_stays_centered_with_zero_tail_offset() {
        let anchor = [708.0, 0.0, 24.0, 24.0]; // centre x = 720
        let visible = [0.0, 25.0, 1440.0, 875.0];
        let p = place_under_menubar(anchor, visible, slip::WIDTH);
        let win_x = f32::from(p.origin.x);
        let win_y = f32::from(p.origin.y);
        let win_w = f32::from(p.size.width);
        let paper_cx = win_x + win_w / 2.0;
        assert!((paper_cx - 720.0).abs() < 0.1, "expected paper centred at 720, got {paper_cx}");
        assert_eq!(win_y, 26.0);
        assert_eq!(p.tail.edge, slip::TailEdge::Top);
        assert!(p.tail.offset.abs() < 0.01, "expected 0 tail offset, got {}", p.tail.offset);
        assert_eq!(f32::from(p.size.height), 480.0);
    }

    #[test]
    fn place_under_menubar_right_edge_near_clock_clamps_and_shifts_tail() {
        let visible = [0.0, 25.0, 1440.0, 875.0];
        // Flower beside the macOS clock: centre x = 1380.
        let p = place_under_menubar([1368.0, 0.0, 24.0, 24.0], visible, slip::WIDTH);
        let paper_left = f32::from(p.origin.x) + 18.0;
        let paper_right = paper_left + slip::WIDTH;
        assert!(paper_right <= 1440.0 - 8.0 + 0.01, "paper_right {paper_right} overflowed right margin");
        assert!(paper_left >= 8.0 - 0.01);
        assert_eq!(p.tail.edge, slip::TailEdge::Top);
        let tail_screen_x = paper_left + slip::WIDTH / 2.0 + p.tail.offset;
        assert!((tail_screen_x - 1380.0).abs() < 0.5, "tail tip {tail_screen_x} missed flower 1380");

        // Extreme right corner: tail offset stays safely inside the top edge (`slip_w / 2 - 22`).
        let p_ext = place_under_menubar([1416.0, 0.0, 24.0, 24.0], visible, slip::WIDTH);
        let max_off = slip::WIDTH / 2.0 - 22.0;
        assert!(p_ext.tail.offset > 0.0 && p_ext.tail.offset <= max_off + 0.01);
    }

    #[test]
    fn place_under_menubar_left_edge_and_negative_secondary_display() {
        let visible = [0.0, 25.0, 1440.0, 875.0];
        let p = place_under_menubar([12.0, 0.0, 24.0, 24.0], visible, slip::WIDTH);
        let paper_left = f32::from(p.origin.x) + 18.0;
        assert!((paper_left - 8.0).abs() < 0.01, "expected paper_left at 8, got {paper_left}");
        assert_eq!(p.tail.edge, slip::TailEdge::Top);
        assert!(p.tail.offset < 0.0, "left-clamped tail should shift left, got {}", p.tail.offset);

        // Secondary display to the left of primary (negative X).
        let left_disp = [-1440.0, 25.0, 1440.0, 875.0];
        let p2 = place_under_menubar([-50.0, 0.0, 24.0, 24.0], left_disp, slip::WIDTH);
        let paper_right = f32::from(p2.origin.x) + 18.0 + slip::WIDTH;
        assert!(paper_right <= -8.0 + 0.01, "secondary right edge overflow: {paper_right}");
        assert!(p2.tail.offset > 0.0);
    }

    #[test]
    fn place_under_menubar_narrow_and_short_200pct_display() {
        // 200%-zoomed narrow & short screen: 290x340 usable area below a 25pt menu bar.
        let visible = [0.0, 25.0, 290.0, 340.0];
        let p = place_under_menubar([250.0, 0.0, 24.0, 24.0], visible, slip::WIDTH);
        let paper_left = f32::from(p.origin.x) + 18.0;
        let paper_w = f32::from(p.size.width) - 36.0;
        let paper_right = paper_left + paper_w;
        assert!(paper_w <= 290.0 - 16.0 + 0.01, "expected clamped paper width, got {paper_w}");
        assert!(paper_left >= 8.0 - 0.01 && paper_right <= 290.0 - 8.0 + 0.01, "narrow display paper [{paper_left}, {paper_right}]");
        let win_h = f32::from(p.size.height);
        let win_y = f32::from(p.origin.y);
        assert!(win_y + win_h <= 25.0 + 340.0 + 0.01, "short display bottom {} exceeded 365", win_y + win_h);
        #[cfg(not(windows))]
        assert_eq!(p.max_height, Some(331.0));
    }

    #[test]
    fn step_highlight_empty_ids_never_panics_and_navigates_cleanly() {
        // Empty ids (e.g. all rows busy) must never panic on `n - 1`.
        assert_eq!(step_highlight(&[], None, true), None);
        assert_eq!(step_highlight(&[], None, false), None);
        assert_eq!(step_highlight(&[], Some("check"), true), None);
        assert_eq!(step_highlight(&[], Some("check"), false), None);

        let ids = ["check", "quick", "quit"];
        assert_eq!(step_highlight(&ids, None, true), Some("check"));
        assert_eq!(step_highlight(&ids, None, false), Some("quit"));
        assert_eq!(step_highlight(&ids, Some("check"), true), Some("quick"));
        assert_eq!(step_highlight(&ids, Some("quit"), true), Some("quit"));
        assert_eq!(step_highlight(&ids, Some("quick"), false), Some("check"));
        assert_eq!(step_highlight(&ids, Some("check"), false), Some("check"));
        // Stale highlighted id (row became busy) resets cleanly.
        assert_eq!(step_highlight(&ids, Some("model"), true), Some("check"));
        assert_eq!(step_highlight(&ids, Some("model"), false), Some("quit"));
    }

    #[test]
    fn project_brain_engine_scopes_state_to_chosen_model() {
        use super::{Engine, project_brain_engine};
        use crate::brain::{Engine as BrainEngine, ModelFailure};

        let fail_fast = BrainEngine::Failed {
            model: "fast".into(),
            failure: ModelFailure {
                kind: "other".into(),
                sentence: "Couldn't get the model ready. Try again in a moment.".into(),
                can_retry: true,
                ..Default::default()
            },
        };
        // A failure on Fast must not bleed into the menu bar slip once Best is chosen.
        assert_eq!(project_brain_engine(&fail_fast, Some("best"), true), (Engine::Idle, None));
        assert_eq!(
            project_brain_engine(&fail_fast, Some("fast"), true),
            (Engine::Idle, Some("Couldn't get the model ready. Try again in a moment.".into()))
        );

        // Downloads, loads, and ready states are scoped the same way.
        let dl_fast = BrainEngine::Downloading { model: "fast".into(), fraction: 0.4 };
        assert_eq!(project_brain_engine(&dl_fast, Some("best"), true), (Engine::Idle, None));
        assert_eq!(project_brain_engine(&dl_fast, Some("fast"), false), (Engine::Downloading(0.4), None));

        let ready_best = BrainEngine::Ready("best".into());
        assert_eq!(project_brain_engine(&ready_best, Some("fast"), true), (Engine::Idle, None));
        assert_eq!(project_brain_engine(&ready_best, Some("best"), true), (Engine::Ready, None));

        // Undownloaded chosen model surfaces NotDownloaded with plain guidance, matching Settings › Model.
        let (eng, msg) = project_brain_engine(&ready_best, Some("fast"), false);
        assert_eq!(eng, Engine::NotDownloaded);
        assert!(msg.as_deref().is_some_and(|s| s.contains("Fast") && s.contains("isn't on this")));
    }

    #[test]
    fn update_page_handles_updating_failed_and_staged_states_matching_settings() {
        use super::update_page;
        use crate::page::Outcome;
        use crate::update_install::InstallPhase;
        use crate::update_policy::Verdict;
        use crate::updater::{Phase, Status};
        use std::time::Instant;

        // Checkout update (`Phase::Updating`) must show Updating + progress bar, never Looking.
        let p = update_page(&Phase::Updating(Instant::now()), &Verdict::Unknown, &InstallPhase::Idle, false);
        assert_eq!(p.title, "Updating");
        assert_eq!(p.outcome, Outcome::Updating);
        assert!(p.progress.is_some());
        assert_eq!(p.button, None);

        // Release install failure must surface in the slip rather than falling back silently.
        let failed = InstallPhase::Failed {
            target: "0.9.9".into(),
            message: "Couldn't reach GitHub.".into(),
            manual_url: "https://github.com/imaxisXD/iris/releases/latest".into(),
        };
        let pf = update_page(&Phase::Idle, &Verdict::Unknown, &failed, false);
        assert_eq!(pf.title, "Couldn't update");
        assert_eq!(pf.outcome, Outcome::NotInstalled);
        assert!(pf.warning);
        // This build can't replace itself, and nothing says there's one it can install: only the download.
        assert_eq!((pf.button, pf.other), (Some("Download"), None));
        assert_eq!(crate::page::buttons(&pf), [("page-action", "Download"), ("page-report", "Report this")]);
        // The Iris it was offering has been taken back while the page is open: not "Looking…" for good.
        let gone = update_page(&Phase::Idle, &Verdict::UpToDate, &InstallPhase::Idle, false);
        assert_eq!((gone.outcome, gone.button), (Outcome::UpToDate, None));
        // The words said "try again" over a lone Download: both ways are there, the one they name first.
        let offered = Phase::Answered(Status::NewRelease("v0.9.9".into(), String::new(), Some("https://example.com/Iris.zip".into())), Instant::now());
        let pf = update_page(&offered, &Verdict::Unknown, &failed, false);
        assert_eq!((pf.button, pf.other), (Some("Try again"), Some("Download")));
        let blocked = InstallPhase::Failed { target: "0.9.9".into(), message: crate::update_install::BLOCKED.into(), manual_url: String::new() };
        let pb = update_page(&offered, &Verdict::Unknown, &blocked, false);
        assert_eq!((pb.button, pb.other), (Some("Download"), Some("Try again")));
        // Return presses the main one; Tab goes from it to the other and round again.
        assert_eq!(crate::page::buttons(&pb), [("page-action", "Download"), ("page-other", "Try again"), ("page-report", "Report this")]);
        assert_eq!(crate::page::main_button(&pb), Some("Download"));
        let next = |on, back| crate::interact::next_button(&["Download", "Try again"], on, Some("Download"), back);
        assert_eq!(next(None, false), Some("Try again"));
        assert_eq!(next(Some("Try again"), false), Some("Download"));
        assert_eq!(next(None, true), Some("Try again"));
        assert_eq!(crate::interact::next_button::<&str>(&[], None, None, false), None);

        // WaitingSafeToQuit allows Cancel; Launching hides Cancel.
        let waiting = InstallPhase::WaitingSafeToQuit { target: "0.9.9".into(), reason: "Wait".into() };
        let pw = update_page(&Phase::Idle, &Verdict::Unknown, &waiting, false);
        assert_eq!(pw.button, Some("Cancel"));
        assert!(pw.progress.is_some());
        // A second Return on the button that started it doesn't call it off: Tab goes to Cancel first.
        assert_eq!(crate::page::main_button(&pw), None);
        assert_eq!(crate::interact::pressed_button(&["Cancel"], Some("Try again"), None), None);
        assert_eq!(crate::interact::next_button(&["Cancel"], None, None, false), Some("Cancel"));

        let launching = InstallPhase::Launching { target: "0.9.9".into() };
        let pl = update_page(&Phase::Idle, &Verdict::Unknown, &launching, false);
        assert_eq!(pl.button, None);
        assert!(pl.progress.is_some());

        // Staged release uses "Install & reopen" matching the Update Gate.
        let rel = Phase::Answered(
            Status::NewRelease("v0.9.9".into(), "https://github.com/imaxisXD/iris/releases/latest".into(), Some("https://example.com/Iris.zip".into())),
            Instant::now(),
        );
        let ps = update_page(&rel, &Verdict::Unknown, &InstallPhase::Idle, true);
        assert_eq!(ps.button, Some("Install & reopen"));
        let pu = update_page(&rel, &Verdict::Unknown, &InstallPhase::Idle, false);
        assert_eq!(pu.button, Some("Update & reopen"));
    }

    /// From the download there's nothing to replace: it moves in first, and updates itself from there.
    #[test]
    fn a_new_iris_found_from_the_download_offers_the_move() {
        use crate::updater::{Phase, Status};
        let page = || {
            let found = Phase::Answered(Status::NewRelease("v0.15.0".into(), "https://github.com/imaxisXD/iris/releases/latest".into(), None), std::time::Instant::now());
            super::update_page(&found, &crate::update_policy::Verdict::Unknown, &crate::update_install::InstallPhase::Idle, false)
        };
        assert_eq!(page().button, Some("Download"));
        crate::move_in::pretend("download");
        let p = page();
        crate::move_in::pretend("download-off");
        assert_eq!(p.button, Some("Move to Applications"));
        assert!(p.lead.starts_with("Move this one to Applications first."), "{}", p.lead);
        // The letter had a pink "1" on it for every new Iris, however much was in it.
        assert_eq!(p.outcome, crate::page::Outcome::NewIris);
    }
}
