//! Setup, live (`OnboardingModel` and the window `showOnboarding` opens): reads facts from the Mac
//! (permission polled every 0.8s while open; model as the brain reports it), turns them into
//! `Progress`, and drives the Living Plate choreography (`setup::live_window`):
//! - smooth spring transitions of the Living Plate height per act,
//! - pointer-reactive flower gaze & click petal burst on Welcome,
//! - live interactive `Fix · Friendly · Shorter` marker-swipe tone demo,
//! - real `rig` bloom celebration when macOS grants Accessibility,
//! - spring-stamped `BrushCross` quiet apps & `above / below` mini-panel spring during download,
//! - staggered 3-scrap bento rise + orange butterfly dotted-path flight on Done.
//!
//! Under test (`IRIS_CONTROL`) nothing leaves the test display, and rest pose holds cleanly
//! whenever Reduce Motion or `--setup-preview` / `driven::on()` is active.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::*;

use crate::brain;
use crate::rig::curve;
use crate::setup::{self, Act, Activity, Facts, Failure, Live, Progress, SetupState, Station, Step};
use crate::textbridge::{self, under_test};

thread_local! {
    static OPEN: RefCell<Option<(WindowHandle<SetupLive>, WeakEntity<SetupLive>)>> = const { RefCell::new(None) };
    static OPENING: crate::winopen::Slot = const { crate::winopen::Slot::new() };
    static PRETEND_UNTRUSTED: Cell<bool> = const { Cell::new(false) };
    static PRETEND_HELLO: Cell<bool> = const { Cell::new(false) };
    static PRETEND_HELLO_EPOCH: Cell<u64> = const { Cell::new(0) };
    static PRETEND_DOWNLOAD: Cell<Option<f64>> = const { Cell::new(None) };
    static PRETEND_READ_ONLY: Cell<bool> = const { Cell::new(false) };
    static PRETEND_LOGIN: Cell<Option<bool>> = const { Cell::new(None) };
    static PRETEND_NO_MODEL: Cell<bool> = const { Cell::new(false) };
}

/// `pretend untrusted|trusted|no-model|downloading|hello|off` (control socket, under test only).
pub fn pretend(what: &str) -> bool {
    match what {
        "hello" => {
            PRETEND_HELLO.set(true);
            PRETEND_HELLO_EPOCH.set(PRETEND_HELLO_EPOCH.get().wrapping_add(1));
            PRETEND_UNTRUSTED.set(true);
            PRETEND_NO_MODEL.set(false);
            PRETEND_DOWNLOAD.set(None);
        }
        "untrusted" => {
            PRETEND_HELLO.set(false);
            PRETEND_UNTRUSTED.set(true);
        }
        "trusted" => {
            PRETEND_HELLO.set(false);
            PRETEND_UNTRUSTED.set(false);
        }
        "no-model" => {
            PRETEND_HELLO.set(false);
            PRETEND_NO_MODEL.set(true);
            PRETEND_DOWNLOAD.set(None);
        }
        "downloading" => {
            PRETEND_HELLO.set(false);
            PRETEND_NO_MODEL.set(true);
            PRETEND_DOWNLOAD.set(Some(0.37));
        }
        "read-only" => PRETEND_READ_ONLY.set(true),
        "off" => {
            PRETEND_HELLO.set(false);
            PRETEND_READ_ONLY.set(false);
            PRETEND_UNTRUSTED.set(false);
            PRETEND_NO_MODEL.set(false);
            PRETEND_DOWNLOAD.set(None);
        }
        _ => return false,
    }
    true
}

/// Under test: whether what's read should count as read-only (`pretend read-only`).
pub fn pretend_read_only() -> bool {
    under_test() && PRETEND_READ_ONLY.get()
}

/// Iris may read other apps' text boxes (`TextBridge.isTrusted`).
pub fn trusted() -> bool {
    !(under_test() && PRETEND_UNTRUSTED.get()) && textbridge::is_trusted()
}

/// The model the brain will load: chosen in Settings, else the one it starts on.
pub fn chosen_id(cx: &App) -> Option<String> {
    crate::app::with_settings(|s| s.model.clone())
        .or_else(|| brain::get(cx).and_then(|b| b.read(cx).chosen.clone()))
}

fn failure_of(f: &brain::ModelFailure) -> Failure {
    match f.kind.as_str() {
        "noRoom" => Failure::NoRoom { needed: Cow::Owned(f.needed.clone()), free: Cow::Owned(f.free.clone()) },
        "offline" => Failure::Offline,
        "notDownloaded" => Failure::NotDownloaded,
        "stopped" => Failure::Stopped,
        _ => Failure::Other,
    }
}

/// What the Mac says now (`SetupProgress.Facts.now`); the window adds what happened in it.
pub fn facts_now(tried: bool, back_from_settings_untrusted: bool, cx: &App) -> Facts {
    facts_with_trusted(trusted(), tried, back_from_settings_untrusted, cx)
}

/// True when the currently chosen model is on disk (or before `iris-brain` finishes its initial
/// `hello` on an already-onboarded copy, so boot doesn't falsely report the model missing).
pub fn chosen_on_disk(cx: &App) -> bool {
    if under_test() && PRETEND_NO_MODEL.get() {
        return false;
    }
    let chosen = chosen_id(cx);
    let onboarded = crate::app::with_settings(|s| s.onboarded);
    match brain::get(cx) {
        Some(b) => {
            let b = b.read(cx);
            if b.models.is_empty() {
                return onboarded && b.alive;
            }
            let chosen_ref = chosen.as_deref();
            let downloading_chosen = chosen_ref.is_some_and(|c| b.engine.is_downloading_model(c));
            let missing_chosen = chosen_ref.is_some_and(|c| b.engine.is_missing_model(c));
            !downloading_chosen
                && !missing_chosen
                && b.models.iter().any(|m| Some(&m.id) == chosen.as_ref() && m.downloaded)
        }
        None => false,
    }
}

fn facts_with_trusted(trusted: bool, tried: bool, back_from_settings_untrusted: bool, cx: &App) -> Facts {
    let chosen = chosen_id(cx);
    let finished_before = crate::app::with_settings(|s| s.onboarded);
    let (on_disk, activity) = match brain::get(cx) {
        Some(b) => {
            let b = b.read(cx);
            let chosen_ref = chosen.as_deref();
            let downloading_chosen = chosen_ref.is_some_and(|c| b.engine.is_downloading_model(c));
            let missing_chosen = chosen_ref.is_some_and(|c| b.engine.is_missing_model(c));
            let chosen_present = !downloading_chosen
                && !missing_chosen
                && b.models.iter().any(|m| Some(&m.id) == chosen.as_ref() && m.downloaded);
            let any_present = b.models.iter().any(|m| {
                m.downloaded
                    && !b.engine.is_downloading_model(&m.id)
                    && !b.engine.is_missing_model(&m.id)
            });
            // After setup has already completed, switching in Settings › Model & memory to a model
            // that isn't downloaded yet while another model stays on disk should NOT reset the menu
            // bar slip into "Setting up / The model isn't on this Mac any more."
            let on_disk = chosen_present || (finished_before && any_present) || (finished_before && b.alive && b.models.is_empty());
            let activity = match &b.engine {
                brain::Engine::Failed { failure, .. } if b.engine.applies_to(chosen_ref) => Activity::Failed(failure_of(failure)),
                brain::Engine::Downloading { fraction, .. } if b.engine.applies_to(chosen_ref) => Activity::Downloading(*fraction),
                brain::Engine::Loading(_) if b.engine.applies_to(chosen_ref) => Activity::Loading,
                brain::Engine::Ready(_) if b.engine.applies_to(chosen_ref) => Activity::Ready,
                _ => Activity::None,
            };
            (on_disk, activity)
        }
        None => (false, Activity::None),
    };
    let on_disk = on_disk && !(under_test() && PRETEND_NO_MODEL.get());
    let activity = match PRETEND_DOWNLOAD.get() {
        Some(f) if under_test() => Activity::Downloading(f),
        _ => activity,
    };
    Facts {
        trusted,
        model_on_disk: on_disk,
        activity,
        tried,
        finished_before,
        back_from_settings_untrusted,
    }
}

/// Where setup stands, from outside its window.
pub fn progress(cx: &App) -> Progress {
    Progress(facts_now(false, false, cx))
}

/// The shortcut and Quick Fix may check (`canCheck`): allowed, setup complete (or already onboarded
/// while `iris-brain` is starting), and the chosen model ready to run.
pub fn can_check(cx: &App) -> bool {
    let onboarded = crate::app::with_settings(|s| s.onboarded);
    let Some(b) = brain::get(cx) else {
        return onboarded && trusted();
    };
    let br = b.read(cx);
    if !br.alive || br.models.is_empty() {
        return onboarded && trusted();
    }
    let f = facts_now(false, false, cx);
    f.trusted && f.model_on_disk
}

/// The slip's line under SETTING UP (`slipLine`); nil once setup is complete.
pub fn slip_line(cx: &App) -> Option<String> {
    slip_line_for(&progress(cx), cx)
}

/// Same as `slip_line`, reusing an already-computed `Progress`.
pub fn slip_line_for(p: &Progress, cx: &App) -> Option<String> {
    let step = p.current()?;
    let numbered = |what: &str| format!("Step {} of {}: {what}.", step.number(), crate::setup::steps().len());
    Some(match step {
        Step::Allow if p.is_returning() => "Iris lost its permission to read text. Allow it again.".into(),
        Step::Allow => numbered("allow Iris to read the box you type in"),
        Step::Model => match &p.0.activity {
            Activity::Failed(f) => {
                let chosen = chosen_id(cx);
                brain::get(cx)
                    .and_then(|b| {
                        let b = b.read(cx);
                        match &b.engine {
                            brain::Engine::Failed { failure, .. } if b.engine.applies_to(chosen.as_deref()) => {
                                Some(failure.sentence.clone())
                            }
                            _ => None,
                        }
                    })
                    .unwrap_or_else(|| f.next_step())
            }
            Activity::Downloading(_) => numbered("getting the model"),
            _ if p.is_returning() => crate::words::w("The model isn't on this Mac any more. Download it again.").into(),
            _ => numbered("get the model"),
        },
        Step::TryIt => numbered("try it once"),
    })
}

/// Opens setup at its current step, or brings the open one forward.
pub fn show(cx: &mut App) {
    let open = OPEN.with(|o| o.borrow().clone());
    let on_its_way = OPENING.with(crate::winopen::Slot::waiting);
    if on_its_way
        || open.is_some_and(|(h, _)| h.update(cx, |_, window, _| window.activate_window()).is_ok())
    {
        if !under_test() {
            cx.activate(true);
        }
        return;
    }
    let (x, y, w, h) = crate::test_display()
        .map(|(dx, dy)| (dx as f32 + 60.0, dy as f32 + 24.0, setup::WIDTH, crate::settings::TITLE_BAR + setup::HEIGHT))
        .unwrap_or_else(|| {
            crate::fit_window_bounds(
                crate::primary_work_area(cx),
                setup::WIDTH,
                crate::settings::TITLE_BAR + setup::HEIGHT,
                setup::MIN_WIDTH,
                setup::MIN_HEIGHT,
                1.0 / 3.0,
            )
        });
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds { origin: point(px(x), px(y)), size: size(px(w), px(h)) })),
        titlebar: Some(TitlebarOptions { title: Some("Set up Iris".into()), appears_transparent: true, traffic_light_position: None }),
        focus: crate::takes_keys(),
        show: true,
        kind: WindowKind::Normal,
        is_resizable: true,
        is_minimizable: true,
        window_min_size: Some(size(px(setup::MIN_WIDTH.min(w)), px(setup::MIN_HEIGHT.min(h)))),
        ..Default::default()
    };
    let build = |window: &mut Window, cx: &mut App| {
        crate::color_managed(window);
        cx.new(|cx| SetupLive::new(window, cx))
    };
    crate::winopen::open(cx, Some(&OPENING), options, build, |h, cx| {
        let weak = h.update(cx, |_, _, cx| cx.entity().downgrade()).ok();
        if let Some(weak) = weak {
            OPEN.with(|o| *o.borrow_mut() = Some((h, weak)));
        }
        setup::set_on_act(Some(Rc::new(|a, window, cx| {
            let Some(view) = OPEN.with(|o| o.borrow().as_ref().and_then(|(_, w)| w.upgrade())) else { return };
            view.update(cx, |v, cx| v.act(a, window, cx));
        })));
        news("setup open");
        // Iris comes forward with the window, now that it's there.
        if !under_test() {
            cx.activate(true);
        }
    });
}

/// As if Iris came to the front again (back from System Settings), for a test.
pub fn came_back(cx: &mut App) -> bool {
    let Some(view) = OPEN.with(|o| o.borrow().as_ref().and_then(|(_, w)| w.upgrade())) else { return false };
    view.update(cx, |v, cx| v.came_back(cx));
    true
}

/// The practice box as the shortcut reads it (`TextBridge.capture` of Iris's own window).
pub fn own_capture(target: Option<i32>, cx: &mut App) -> Option<crate::textbridge::Captured> {
    let (h, view) = OPEN.with(|o| o.borrow().clone())?;
    let view = view.upgrade()?;
    let me = std::process::id() as i32;
    let named = target == Some(me);
    let (focused, origin) = h.update(cx, |v, window, cx| {
        let origin = crate::window_origin(window).unwrap_or_default();
        (v.practice.read(cx).focus_handle().is_focused(window) && window.is_window_active(), origin)
    }).ok()?;
    if !(named || (target.is_none() && focused)) {
        return None;
    }
    let text = view.read(cx).practice.read(cx).content.clone();
    let field_frame = setup::practice_bounds().map(|b| {
        let (x, y): (f32, f32) = (b.origin.x.into(), b.origin.y.into());
        let (w, hh): (f32, f32) = (b.size.width.into(), b.size.height.into());
        [origin.0 + x as f64, origin.1 + y as f64, w as f64, hh as f64]
    });
    news(&format!("setup: reading the practice box at {field_frame:?}"));
    Some(crate::textbridge::Captured {
        pid: me,
        app_name: Some("Iris".into()),
        bundle_id: Some(crate::store::bundle_id().to_string()),
        #[cfg(any(target_os = "macos", windows))]
        element: None,
        #[cfg(windows)]
        window: 0,
        text,
        scope: crate::textbridge::Scope::WholeField,
        field_frame,
        can_replace: true,
        own: true,
    })
}

/// Iris replaced the practice text (`irisPastedIntoIris`): counts it tried and advances to Done!
pub fn write_practice(text: &str, cx: &mut App) -> bool {
    let Some((h, _)) = OPEN.with(|o| o.borrow().clone()) else { return false };
    let text = text.to_string();
    h.update(cx, |v, window, cx| {
        v.practice.update(cx, |f, cx| f.set(&text, cx));
        v.tried = true;
        news("setup: tried");
        if !under_test() {
            window.activate_window();
            let focus = v.practice.read(cx).focus_handle().clone();
            window.focus(&focus, cx);
        }
        cx.notify();
    }).is_ok()
}

pub fn type_text(text: &str, cx: &mut App) -> bool {
    let Some((h, _)) = OPEN.with(|o| o.borrow().clone()) else { return false };
    cx.update_window(h.into(), |_, window, cx| crate::text_field::type_into(window, text, cx)).unwrap_or(false)
}

pub fn key(keystroke: &str, cx: &mut App) -> bool {
    let Some((h, _)) = OPEN.with(|o| o.borrow().clone()) else { return false };
    cx.update_window(h.into(), |_, window, cx| crate::text_field::key_into(window, keystroke, cx)).unwrap_or(false)
}

pub fn practice_text(cx: &App) -> Option<String> {
    let (_, v) = OPEN.with(|o| o.borrow().clone())?;
    Some(v.upgrade()?.read(cx).practice.read(cx).content.clone())
}

/// True while setup is asked for and not open yet.
pub fn on_its_way() -> bool {
    OPENING.with(crate::winopen::Slot::waiting)
}

pub fn is_open() -> bool {
    OPEN.with(|o| o.borrow().as_ref().is_some_and(|(_, w)| w.upgrade().is_some()))
}

fn news(what: &str) {
    if under_test() {
        eprintln!("iris: {what}");
    }
}

fn open_url(url: &str) {
    if under_test() {
        return news(&format!("would open {url}"));
    }
    crate::controls::open_url(url);
}

pub struct SetupLive {
    tried: bool,
    back_untrusted: bool,
    sent_to_settings: bool,
    /// Raw OS trust cached by the 800ms `poll` / `came_back` so 60fps renders avoid `AXIsProcessTrusted`;
    /// read through `is_trusted()` so `pretend untrusted|trusted` takes effect immediately.
    os_trusted: bool,
    /// Last effective `is_trusted()` seen by `poll`, for rising-edge grant celebration detection.
    trusted: bool,
    preloaded: bool,
    practice: Entity<crate::text_field::TextField>,
    intro_done: bool,
    hello_epoch: u64,
    allow_granted_at: Option<Instant>,
    shown_step: Option<Option<Step>>,
    shown_station: Option<Station>,
    shown_sky_station: Option<crate::setup_storyboard::SkyStation>,
    prev_sky_station: Option<crate::setup_storyboard::SkyStation>,
    hover_start_cta: bool,
    hover_cta_at: Instant,
    session_max_open: f32,
    // Living Plate height spring & act choreography:
    plate_from: f32,
    plate_current: f32,
    act_changed_at: Instant,
    // Pointer gaze & Welcome flower burst:
    gaze: (f64, f64),
    gaze_target: (f64, f64),
    last_gaze_notify: Instant,
    burst_at: Option<Instant>,
    // Welcome interactive tone demo:
    demo_tone: usize,
    demo_at: Instant,
    demo_manual: bool,
    demo_hovered: bool,
    // Model specimen rack hover/pick storyboard:
    hovered_model: Option<usize>,
    model_pick_at: Instant,
    // Make-It-Yours feature-highlight tour:
    yours_tour_at: Instant,
    yours_manual_idx: Option<usize>,
    yours_prev_idx: Option<usize>,
    yours_switch_at: Instant,
    yours_tone: Option<(usize, Instant)>,
    // Done finale:
    finale_at: Option<Instant>,
    scroll: ScrollHandle,
    focus: FocusHandle,
    start: Instant,
    anim: Rc<RefCell<crate::interact::Anim>>,
    reduce_motion: bool,
    raf_active: bool,
    window_active: bool,
    _watch: Vec<Subscription>,
}

const GRANT_BLOOM_MS: u64 = 1600;

impl SetupLive {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut watch = vec![];
        if let Some(b) = brain::get(cx) {
            watch.push(cx.observe(&b, |v, _, cx| {
                v.preload_if_ready(cx);
                cx.notify();
            }));
        }
        watch.push(cx.observe_window_activation(window, |v, window, cx| {
            v.window_active = window.is_window_active();
            if v.window_active {
                v.came_back(cx);
            } else {
                cx.notify();
            }
        }));
        // Poll macOS Accessibility trust at 800 ms ONLY while permission is not yet granted (exits
        // immediately on Windows or once granted so Steps 2/3/Done do zero AXIsProcessTrusted IPC).
        if cfg!(target_os = "macos") {
            cx.spawn(async move |this, cx| {
                loop {
                    let need_poll = this
                        .read_with(cx, |v, _| !v.is_trusted() || under_test())
                        .unwrap_or(false);
                    if !need_poll {
                        return;
                    }
                    cx.background_executor().timer(Duration::from_millis(800)).await;
                    if this.update(cx, |v, cx| v.poll(cx)).is_err() {
                        return;
                    }
                }
            })
            .detach();
        }
        let reduce_motion = crate::live_slip::reduce_motion();
        if !reduce_motion && !crate::driven::on() {
            cx.spawn(async move |this, cx| {
                loop {
                    let light = crate::app::with_settings(|s| s.light_mode_active());
                    // Pace ambient Setup loops (Allow spotlight, Done flock/breeze, Sky butterflies,
                    // Download rain) at ~24–30 Hz (15 Hz in light mode), skipping redundant wakes
                    // while 60 Hz transition RAF is active or when the window is unfocused & idle.
                    let interval = crate::garden::frame_interval(light);
                    cx.background_executor().timer(interval).await;
                    let ok = this.update(cx, |v, cx| {
                        if v.raf_active {
                            return;
                        }
                        let downloading = matches!(v.shown_station, Some(Station::Downloading));
                        if v.window_active || downloading || under_test() {
                            cx.notify();
                        }
                    });
                    if ok.is_err() {
                        return;
                    }
                }
            })
            .detach();
        }
        crate::text_field::init(cx);
        let practice = crate::text_field::TextField::new_multiline(setup::PRACTICE_SAMPLE, cx);

        let first_step = setup::steps()[0];
        let os_trusted = textbridge::is_trusted();
        let start_facts = facts_with_trusted(!(under_test() && PRETEND_UNTRUSTED.get()) && os_trusted, false, false, cx);
        let start_prog = Progress(start_facts.clone());
        let intro_done = if under_test() {
            !PRETEND_HELLO.get()
        } else {
            crate::driven::on()
                || start_facts.finished_before
                || start_prog.current() != Some(first_step)
                || start_facts.activity != Activity::None
                || start_facts.back_from_settings_untrusted
        };
        let now = Instant::now();
        let mut v = SetupLive {
            tried: false,
            back_untrusted: false,
            sent_to_settings: false,
            os_trusted,
            trusted: start_facts.trusted,
            preloaded: false,
            practice,
            intro_done,
            hello_epoch: PRETEND_HELLO_EPOCH.get(),
            allow_granted_at: None,
            shown_step: None,
            shown_station: None,
            shown_sky_station: None,
            prev_sky_station: None,
            hover_start_cta: false,
            hover_cta_at: now,
            session_max_open: 0.0,
            plate_from: setup::target_plate_h(if intro_done { Station::Allow } else { Station::Hello }, setup::HEIGHT),
            plate_current: setup::target_plate_h(if intro_done { Station::Allow } else { Station::Hello }, setup::HEIGHT),
            act_changed_at: now,
            gaze: (0.0, 0.0),
            gaze_target: (0.0, 0.0),
            last_gaze_notify: now,
            burst_at: None,
            demo_tone: 0,
            demo_at: now,
            demo_manual: false,
            demo_hovered: false,
            hovered_model: None,
            model_pick_at: now,
            yours_tour_at: now,
            yours_manual_idx: None,
            yours_prev_idx: None,
            yours_switch_at: now,
            yours_tone: None,
            finale_at: None,
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            start: now,
            anim: Rc::new(RefCell::new(crate::interact::Anim::default())),
            reduce_motion,
            raf_active: false,
            window_active: true,
            _watch: watch,
        };
        v.preload_if_ready(cx);
        v
    }

    fn launch_at_login(&self) -> bool {
        PRETEND_LOGIN.get().unwrap_or_else(|| !under_test() && crate::login_item::enabled())
    }

    fn is_trusted(&self) -> bool {
        !(under_test() && PRETEND_UNTRUSTED.get()) && self.os_trusted
    }

    fn facts(&self, cx: &App) -> Facts {
        facts_with_trusted(self.is_trusted(), self.tried, self.back_untrusted, cx)
    }

    fn poll(&mut self, cx: &mut Context<Self>) {
        self.os_trusted = textbridge::is_trusted();
        let now = self.is_trusted();
        if now != self.trusted {
            let was = self.trusted;
            self.trusted = now;
            news(if now { "setup: allowed" } else { "setup: not allowed" });
            if now && !was {
                // Accessibility was just granted: re-register global hotkeys & CGEventTap so
                // Quick Fix (TapTwice / Hold) works immediately on Step 3 and the whole first session.
                crate::hotkey::refresh();
            }
            if now && !was && !under_test() && !crate::driven::on() && !self.reduce_motion && crate::keys::is_mac() {
                self.allow_granted_at = Some(Instant::now());
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_millis(GRANT_BLOOM_MS + 40)).await;
                    let _ = this.update(cx, |v, cx| {
                        v.allow_granted_at = None;
                        cx.notify();
                    });
                })
                .detach();
            }
            cx.notify();
        }
        if now && self.back_untrusted {
            self.back_untrusted = false;
            cx.notify();
        }
        self.preload_if_ready(cx);
    }

    fn came_back(&mut self, cx: &mut Context<Self>) {
        self.poll(cx);
        if self.sent_to_settings && !self.trusted {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(1500)).await;
                let _ = this.update(cx, |v, cx| {
                    if !trusted() {
                        v.back_untrusted = true;
                        news("setup: back from System Settings, still not allowed");
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        if matches!(self.facts(cx).activity, Activity::Failed(Failure::NoRoom { .. })) {
            brain::load(true);
        }
    }

    fn preload_if_ready(&mut self, cx: &mut Context<Self>) {
        let p = Progress(self.facts(cx));
        if p.current() == Some(Step::TryIt) && p.0.activity == Activity::None {
            if !self.preloaded {
                self.preloaded = true;
                brain::load(false);
            }
        } else {
            self.preloaded = false;
        }
    }

    fn current_yours_idx(&self) -> usize {
        let count = crate::setup_storyboard::YOURS_FEATURES.len();
        if let Some(idx) = self.yours_manual_idx {
            return idx % count;
        }
        let ch_ms = crate::setup_storyboard::timing::yours::CHAPTER_MS;
        let step = ((self.yours_tour_at.elapsed().as_secs_f64() * 1000.0) / ch_ms).floor() as usize;
        step % count
    }

    fn act(&mut self, a: Act, window: &mut Window, cx: &mut Context<Self>) {
        news(&format!("setup: pressed {a:?}"));
        match a {
            Act::FinishIntro => {
                self.intro_done = true;
                self.hover_start_cta = false;
            }
            Act::HoverStartCta(entered) => {
                if self.hover_start_cta != entered {
                    self.hover_start_cta = entered;
                    self.hover_cta_at = Instant::now();
                }
            }
            Act::PokeFlower => {
                let can_burst = self.burst_at.is_none_or(|t0| t0.elapsed() >= Duration::from_millis(1200));
                if can_burst && !self.reduce_motion {
                    self.burst_at = Some(Instant::now());
                }
            }
            Act::PickDemoTone(i) => {
                self.demo_tone = i.min(crate::setup::WELCOME_TONES.len() - 1);
                self.demo_at = Instant::now();
                self.demo_manual = true;
            }
            Act::OpenSystemSettings => {
                self.sent_to_settings = true;
                if !under_test() {
                    textbridge::request_trust();
                }
                open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility");
            }
            Act::Relaunch => relaunch(cx),
            Act::Download | Act::TryAgain => {
                PRETEND_NO_MODEL.set(false);
                crate::update_watch::check_before_setup_download(cx, |_| brain::load(true));
            }
            Act::StopDownload => crate::confirm::ask(
                window,
                "Stop downloading the model?",
                crate::words::w("What's downloaded so far stays on this Mac, and the download picks up where it stopped the next time."),
                "Stop download",
                |_, _| {
                    news("setup: download stopped");
                    PRETEND_DOWNLOAD.set(None);
                    brain::unload();
                },
            ),
            Act::OpenStorage => open_url(if crate::keys::is_mac() {
                "x-apple.systempreferences:com.apple.settings.Storage"
            } else {
                "ms-settings:storagesense"
            }),
            Act::Use(i) => {
                crate::app::change(|s| s.model = Some(setup::model_id(i).to_string()));
                self.model_pick_at = Instant::now();
                brain::configure(cx);
            }
            Act::HoverModel(hovered) => {
                if self.hovered_model != hovered {
                    self.hovered_model = hovered;
                    self.model_pick_at = Instant::now();
                }
            }
            Act::ReplayAct => {
                self.prev_sky_station = self.shown_sky_station;
                self.act_changed_at = Instant::now();
                self.demo_at = Instant::now();
                self.model_pick_at = Instant::now();
                self.yours_tour_at = Instant::now();
                self.yours_manual_idx = None;
                self.yours_prev_idx = None;
                self.yours_tone = None;
                if self.shown_station == Some(Station::Done) {
                    self.finale_at = Some(Instant::now());
                }
            }
            Act::PickYoursFeature(idx) => {
                let count = crate::setup_storyboard::YOURS_FEATURES.len();
                let next = idx % count;
                let prev = self.current_yours_idx();
                self.yours_prev_idx = (prev != next).then_some(prev);
                self.yours_manual_idx = Some(next);
                self.yours_switch_at = Instant::now();
            }
            Act::ToggleYoursTour => {
                let cur = self.current_yours_idx();
                if self.yours_manual_idx.is_some() {
                    // Resume auto-tour cleanly from the currently visible feature!
                    let ch_ms = crate::setup_storyboard::timing::yours::CHAPTER_MS;
                    let offset = Duration::from_secs_f64((cur as f64 * ch_ms) / 1000.0);
                    self.yours_tour_at = Instant::now().checked_sub(offset).unwrap_or_else(Instant::now);
                    self.yours_manual_idx = None;
                    self.yours_prev_idx = None;
                } else {
                    self.yours_manual_idx = Some(cur);
                    self.yours_prev_idx = None;
                    self.yours_switch_at = Instant::now()
                        .checked_sub(Duration::from_secs(2))
                        .unwrap_or_else(Instant::now);
                }
            }
            Act::PickYoursTone(ti) => {
                self.yours_manual_idx = Some(0);
                self.yours_prev_idx = None;
                self.yours_tone = Some((ti.min(3), Instant::now()));
            }
            Act::ChangeShortcut => crate::open_settings(crate::settings::Page::Shortcuts, cx),
            Act::Done => {
                if !crate::app::settings().onboarded {
                    crate::app::change(|s| s.onboarded = true);
                }
                crate::update_watch::recompute_now(cx);
                window.remove_window();
                crate::live_hint::find_me(cx);
            }
            Act::Later => window.remove_window(),
            Act::LaunchAtLogin => {
                let on = !self.launch_at_login();
                if under_test() {
                    PRETEND_LOGIN.set(Some(on));
                    news(&format!("setup: open at login {}", if on { "on" } else { "off" }));
                } else {
                    crate::login_item::set(on);
                }
            }
        }
        cx.notify();
    }

    fn state(&self, window: &Window, cx: &App) -> SetupState {
        let s = crate::app::settings();
        let fallback_rec = setup::model_index(crate::model_compare::recommended(crate::model_compare::mac_memory_gb())).unwrap_or(0);
        let (recommended, on_disk, model_sizes) = match brain::get(cx) {
            Some(b) => {
                let b = b.read(cx);
                let mut on_disk = [false; 3];
                let mut model_sizes = [(0u64, 0u64); 3];
                for m in &b.models {
                    if let Some(i) = setup::model_index(&m.id) {
                        let active_download = b.engine.is_downloading_model(&m.id);
                        let missing = b.engine.is_missing_model(&m.id);
                        on_disk[i] = m.downloaded && !active_download && !missing && !(under_test() && PRETEND_NO_MODEL.get());
                        model_sizes[i] = (m.model_bytes, m.download_bytes);
                    }
                }
                (b.recommended.as_deref().and_then(setup::model_index).unwrap_or(fallback_rec), on_disk, model_sizes)
            }
            None => (fallback_rec, [false; 3], [(0, 0); 3]),
        };
        let chosen = chosen_id(cx).as_deref().and_then(setup::model_index).unwrap_or(recommended);
        let rest_pose = self.reduce_motion || crate::driven::on();
        let grant_elapsed = self.allow_granted_at.and_then(|t0| {
            let dt = t0.elapsed().as_secs_f64();
            (dt < GRANT_BLOOM_MS as f64 / 1000.0).then_some(dt)
        });
        let burst_elapsed = self.burst_at.and_then(|t0| {
            let dt = t0.elapsed().as_secs_f64();
            (dt < 1.15).then_some(dt)
        });
        let light_mode = s.light_mode_active();
        SetupState {
            id: "live",
            facts: self.facts(cx),
            shortcut_taken: crate::app::shortcut_taken(),
            practice: self.tried.then(|| self.practice.read(cx).content.clone()),
            live: Some(Live {
                chosen,
                recommended,
                on_disk,
                model_sizes,
                open_trigger: s.open_shortcut,
                quick_trigger: s.quick_fix_shortcut,
                launch_at_login: self.launch_at_login(),
                practice: Some(crate::text_field::Field::of(&self.practice, window, cx)),
                intro_done: self.intro_done,
                allow_just_granted: grant_elapsed.is_some(),
                grant_elapsed,
                gaze: self.gaze,
                burst_elapsed,
                plate_h: Some(self.plate_current),
                act_elapsed: self.act_changed_at.elapsed().as_secs_f64(),
                demo_tone: self.demo_tone,
                demo_elapsed: self.demo_at.elapsed().as_secs_f64(),
                hovered_model: self.hovered_model,
                model_pick_elapsed: self.model_pick_at.elapsed().as_secs_f64(),
                finale_elapsed: self.finale_at.map(|t0| t0.elapsed().as_secs_f64()),
                yours_elapsed: self.yours_tour_at.elapsed().as_secs_f64(),
                yours_manual: self.yours_manual_idx.map(|idx| (idx, self.yours_prev_idx, self.yours_switch_at.elapsed().as_secs_f64())),
                yours_tone: self.yours_tone.map(|(ti, t0)| (ti, t0.elapsed().as_secs_f64())),
                rest_pose,
                prev_sky_station: self.prev_sky_station,
                hover_start_cta: self.hover_start_cta,
                hover_cta_elapsed: self.hover_cta_at.elapsed().as_secs_f64(),
                session_max_open: self.session_max_open,
                light_mode,
            }),
        }
    }
}

fn relaunch(cx: &mut App) {
    let bundle = std::env::current_exe().ok().and_then(|exe| exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app")).map(|p| p.to_path_buf()));
    let Some(bundle) = bundle else {
        news("setup: not in an app bundle, can't reopen");
        crate::live_hint::show(vec![], Some("reopen iris".into()), Some("Quit Iris and open it again from Applications.".into()), cx);
        return;
    };
    if under_test() {
        return news(&format!("would reopen {}", bundle.display()));
    }
    match std::process::Command::new("open").arg("-n").arg(&bundle).status() {
        Ok(s) if s.success() => cx.quit(),
        _ => {
            news("setup: couldn't reopen");
            crate::live_hint::show(vec![], Some("couldn't reopen".into()), Some("Quit Iris and open it again from Applications.".into()), cx);
        }
    }
}

impl Drop for SetupLive {
    fn drop(&mut self) {
        setup::set_on_act(None);
        OPEN.with(|o| *o.borrow_mut() = None);
    }
}

impl Render for SetupLive {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::riso::let_go_of_last_frame(window);
        // Support `pretend hello` sent after SetupLive is already open (for tests & recordings).
        let ep = PRETEND_HELLO_EPOCH.get();
        if under_test() && PRETEND_HELLO.get() && ep != self.hello_epoch {
            self.hello_epoch = ep;
            self.intro_done = false;
            self.act_changed_at = Instant::now();
            self.demo_tone = 0;
            self.demo_at = Instant::now();
            self.demo_manual = false;
        }
        if self.allow_granted_at.is_some_and(|t0| t0.elapsed() >= Duration::from_millis(GRANT_BLOOM_MS)) {
            self.allow_granted_at = None;
        }

        let scale = window.scale_factor();
        let vp = window.viewport_size();
        let viewport = (f32::from(vp.width), f32::from(vp.height));
        let desk_h = (viewport.1 - crate::settings::TITLE_BAR).max(200.0);

        let mut state = self.state(window, cx);
        let prog = Progress(state.facts.clone());
        let step = prog.current();
        if self.shown_step.is_some_and(|s| s != step) {
            self.scroll.set_offset(point(px(0.0), px(0.0)));
            self.anim.borrow_mut().reset();
            news(&format!("setup: step {}", step.map_or("done".into(), |s| format!("{}", s as i32))));
        }
        self.shown_step = Some(step);

        // Living Plate spring height + Meadow Plate station tracking + Done finale timestamp!
        let st = setup::station_of(&state);
        let sky_st = setup::sky_station_of(&state);
        let target_h = setup::target_plate_h(st, desk_h);
        let rest_pose = self.reduce_motion || crate::driven::on();
        if let Some(prev_sky) = self.shown_sky_station {
            if prev_sky != sky_st {
                self.prev_sky_station = Some(prev_sky);
                self.plate_from = self.plate_current;
                self.act_changed_at = Instant::now();
                if st == Station::Downloading && self.shown_station != Some(Station::Downloading) {
                    self.yours_tour_at = Instant::now();
                    self.yours_manual_idx = None;
                    self.yours_prev_idx = None;
                }
                if st == Station::Done {
                    self.finale_at = Some(Instant::now());
                }
            }
        } else {
            self.plate_from = target_h;
            self.plate_current = target_h;
            if st == Station::Done {
                self.finale_at = Some(Instant::now());
            }
        }
        self.shown_station = Some(st);
        self.shown_sky_station = Some(sky_st);

        // Track monotonic session max bloom openness (`iris_open` never decreases within a session).
        let open_now = match sky_st {
            crate::setup_storyboard::SkyStation::Hello => 0.0,
            crate::setup_storyboard::SkyStation::Allow => if self.allow_granted_at.is_some() || prog.is_returning() { 0.70 } else { 0.0 },
            crate::setup_storyboard::SkyStation::Model => 0.70,
            crate::setup_storyboard::SkyStation::Downloading => match state.facts.activity {
                Activity::Downloading(f) => (0.70 + 0.25 * f as f32).clamp(0.70, 0.95),
                _ => 0.70,
            },
            crate::setup_storyboard::SkyStation::Loading | crate::setup_storyboard::SkyStation::TryIt => 0.95,
            crate::setup_storyboard::SkyStation::Done => 1.0,
        };
        if open_now > self.session_max_open {
            self.session_max_open = open_now;
        }

        let plate_cfg = crate::setup_storyboard::PLATE_SPRING;
        let plate_anim = !rest_pose && self.act_changed_at.elapsed() < Duration::from_millis(620);
        if rest_pose {
            self.plate_current = target_h;
        } else if plate_anim {
            let s = curve::spring(self.act_changed_at.elapsed().as_secs_f64(), plate_cfg.visual_duration, plate_cfg.bounce) as f32;
            self.plate_current = (self.plate_from + (target_h - self.plate_from) * s).clamp(88.0, 420.0);
        } else {
            self.plate_current = target_h;
        }

        // Smooth critically damped pointer gaze step
        let gaze_active = !rest_pose
            && ((self.gaze.0 - self.gaze_target.0).abs() > 0.008 || (self.gaze.1 - self.gaze_target.1).abs() > 0.008);
        if rest_pose {
            self.gaze = (0.0, 0.0);
        } else {
            self.gaze.0 += (self.gaze_target.0 - self.gaze.0) * 0.18;
            self.gaze.1 += (self.gaze_target.1 - self.gaze.1) * 0.18;
        }

        // Welcome tone demo auto-cycle every 3.2s when not hovered/manually pinned
        if !rest_pose && st == Station::Hello && !self.demo_manual && !self.demo_hovered
            && self.demo_at.elapsed() >= Duration::from_millis(3200)
        {
            self.demo_tone = (self.demo_tone + 1) % crate::setup::WELCOME_TONES.len();
            self.demo_at = Instant::now();
        }

        if let Some(live) = state.live.as_mut() {
            live.plate_h = Some(self.plate_current);
            live.gaze = self.gaze;
            live.demo_tone = self.demo_tone;
            live.demo_elapsed = self.demo_at.elapsed().as_secs_f64();
            live.hovered_model = self.hovered_model;
            live.model_pick_elapsed = self.model_pick_at.elapsed().as_secs_f64();
            live.finale_elapsed = self.finale_at.map(|t0| t0.elapsed().as_secs_f64());
            live.prev_sky_station = self.prev_sky_station;
            live.hover_start_cta = self.hover_start_cta;
            live.hover_cta_elapsed = self.hover_cta_at.elapsed().as_secs_f64();
            live.session_max_open = self.session_max_open;
        }

        // Drive 60fps animation frames ONLY during short springs / act storyboards / peel / bursts /
        // swipes / Done's opening arrival; continuous ambient loops (Allow spotlight, Done flock &
        // breeze, sky butterflies) run cleanly on the 24 Hz timer so Setup never pegs 60–120 Hz forever.
        let act_story_live = !rest_pose && self.act_changed_at.elapsed() < Duration::from_millis(1450);
        let sky_transition_live = !rest_pose
            && self.prev_sky_station.is_some()
            && self.act_changed_at.elapsed()
                < Duration::from_millis(if sky_st == crate::setup_storyboard::SkyStation::Loading { 2450 } else { 1500 });
        let fly_arrival_live = !rest_pose
            && matches!(sky_st, crate::setup_storyboard::SkyStation::Loading | crate::setup_storyboard::SkyStation::TryIt)
            && self.act_changed_at.elapsed() < Duration::from_millis(1650);
        let cta_hover_live = !rest_pose && st == Station::Hello && self.hover_cta_at.elapsed() < Duration::from_millis(480);
        let burst_live = !rest_pose && self.burst_at.is_some_and(|t0| t0.elapsed() < Duration::from_millis(1180));
        let demo_swipe_live = !rest_pose && st == Station::Hello && self.demo_at.elapsed() < Duration::from_millis(750);
        let model_pick_live = !rest_pose && st == Station::Model && self.model_pick_at.elapsed() < Duration::from_millis(750);
        let grant_live = !rest_pose && self.allow_granted_at.is_some();
        let finale_intro_live = !rest_pose
            && st == Station::Done
            && self.finale_at.is_some_and(|t0| t0.elapsed() < Duration::from_millis(3600));
        let need_raf = plate_anim
            || act_story_live
            || sky_transition_live
            || fly_arrival_live
            || cta_hover_live
            || gaze_active
            || burst_live
            || demo_swipe_live
            || model_pick_live
            || grant_live
            || finale_intro_live;
        self.raf_active = need_raf;
        if need_raf {
            window.request_animation_frame();
        }

        if step.is_none() && self.tried && !crate::app::with_settings(|s| s.onboarded) {
            crate::app::change(|s| s.onboarded = true);
        }
        let t = if rest_pose {
            setup::GARDEN_T
        } else {
            setup::GARDEN_T + self.start.elapsed().as_secs_f64()
        };
        let anim = self.anim.clone();
        let page = crate::interact::build(&anim, self.reduce_motion, window, cx, || {
            setup::live_window(&state, viewport, t, scale, &self.scroll)
        });
        let scroll_step = (viewport.1 - crate::settings::TITLE_BAR - 190.0).max(160.0);
        div().size_full().track_focus(&self.focus)
            .on_mouse_move(cx.listener(move |v, e: &MouseMoveEvent, _, cx| {
                if v.reduce_motion || crate::driven::on() {
                    return;
                }
                let (mx, my) = (f32::from(e.position.x), f32::from(e.position.y));
                let gx = (((mx / viewport.0.max(1.0)) - 0.5) * 2.0).clamp(-1.0, 1.0) as f64;
                let gy = (((my / viewport.1.max(1.0)) - 0.5) * 2.0).clamp(-1.0, 1.0) as f64;
                let moved = (gx - v.gaze_target.0).abs() > 0.025 || (gy - v.gaze_target.1).abs() > 0.025;
                v.gaze_target = (gx, gy);
                // Pause Welcome tone demo auto-cycle while hovering the demo area
                let now_hovered = my > crate::settings::TITLE_BAR + v.plate_current && mx < viewport.0 * 0.68;
                let hover_changed = now_hovered != v.demo_hovered;
                v.demo_hovered = now_hovered;
                if hover_changed || (moved && v.last_gaze_notify.elapsed() >= Duration::from_millis(33)) {
                    v.last_gaze_notify = Instant::now();
                    cx.notify();
                }
            }))
            .on_key_down(cx.listener(move |v, e: &KeyDownEvent, window, cx| {
                if v.practice.read(cx).focus_handle().is_focused(window)
                    || e.keystroke.modifiers.platform || e.keystroke.modifiers.control || e.keystroke.modifiers.alt
                {
                    return;
                }
                if crate::parts::scroll_key(e.keystroke.key.as_str(), &v.scroll, scroll_step) {
                    cx.notify();
                }
            }))
            .child(page)
            .children(crate::windows_chrome(scale, window.is_maximized()))
            .child(crate::confirm::layer(window, cx))
    }
}
