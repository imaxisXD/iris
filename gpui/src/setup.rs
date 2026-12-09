//! First-time setup: Iris's editorial risograph poster (`hero.jpg` & `setup.jpg`) brought to life.
//!
//! Architecture ("The Living Plate"):
//! - One full-bleed riso sky plate across the top whose height smoothly springs per act
//!   (336 → 204 → 180 → 300 → 144 → 300 pt), ending in a seeded hand-drawn organic contour edge
//!   (never a machine line) with giant Londrina ghost lettering cropped by that edge.
//! - Warm oat paper below (`40%–58%` warm paper at every size from `580×440` to `1440×860+`), with
//!   the zine's running head as the step progress indicator.
//! - One living hero flower per view:
//!   - Act 0 (`0-hello`): `hero.jpg` alive — monumental ~230pt pointer-reactive `rig` bloom that
//!     leans toward your cursor and bursts spinning riso petals + startled butterflies on click,
//!     paired with a live interactive `Fix · Friendly · Shorter` marker-swipe tone demo.
//!   - Act 1 (`1-allow`): bud perched above a live-animated pen-drawn Accessibility spotlight
//!     where a pen cursor glides to Iris's switch and toggles it ON; blooms live when macOS grants.
//!   - Act 2a (`2-model`): open bloom + butterfly above three pen-divided brewer columns (sized
//!     riso chips, stacked figures, pips, starburst seal) and a live "same sentence" feel strip.
//!   - Act 2b (`2-downloading` / `2-loading`): hero living raining/warming garden (`220pt+`) above
//!     `MAKE IT ✻ YOURS` (spring-stamped ink `BrushCross` quiet apps, dropped `InkLabel` words, and
//!     a live spring-animated `above / below` mini panel preview).
//!   - Act 3 (`3-try`): quiet sky band (no flower) while the ONE rig bud stands right beside the
//!     live `Practice text` box, gazing toward you as real Iris does in use.
//!   - Act 4 (`done`): full Ready garden + 52pt `ALL ✻ SET` crowned over three taped paper scraps
//!     overlapping the plate's edge by 24pt, linked to the menu bar mark by an orange butterfly's
//!     dotted pen flight path.

use std::borrow::Cow;
use std::cell::RefCell;

use gpui::{
    AnyElement, Div, InteractiveElement, IntoElement, MouseButton, ParentElement, Role,
    StatefulInteractiveElement, Styled, div,
};
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Stroke, Transform};

use crate::garden::Stage;
use crate::letters;
use crate::parts::*;
use crate::pen::{self, Pen};
use crate::raster::Sheet;
use crate::rig::{self, RigClock, curve};
use crate::riso::{self, Img, Plate, Rgb8, col, hue, ink, over, str_seed};
use crate::setup_sky;
use crate::setup_storyboard as sb;

/// Default setup desk content size (plus `settings::TITLE_BAR` = 28pt on top → `960 × 628`).
pub const WIDTH: f32 = 960.0;
pub const HEIGHT: f32 = 600.0;
pub const MIN_WIDTH: f32 = 580.0;
pub const MIN_HEIGHT: f32 = 440.0;

/// Warm well fill (`DESIGN.md`).
const I3: Rgb8 = hue::I3;

/// Deterministic rest moment for snapshots, `--setup-preview`, and Reduce Motion.
pub const GARDEN_T: f64 = 1000.0;

// MARK: - The rules (IrisCore `SetupProgress`, `SetupWords`, `ModelFailure`, `ProblemNote`)

/// Why getting the model failed (`ModelFailure`).
#[derive(Clone, PartialEq, Debug)]
pub enum Failure {
    NoRoom { needed: Cow<'static, str>, free: Cow<'static, str> },
    Offline,
    NotDownloaded,
    /// `iris-brain` tripped its crash-loop limit (`can_retry == false`): user must reopen Iris.
    Stopped,
    Other,
}

impl Failure {
    /// What to do, after a lead that already says what happened.
    pub fn next_step(&self) -> String {
        match self {
            Failure::NoRoom { needed, free } => crate::words::ws(format!(
                "The model needs {needed} free, and this Mac has {free}. Free up some space."
            )),
            Failure::Offline => {
                "The model downloads once and needs the internet for that. It picks up where it stopped.".into()
            }
            Failure::NotDownloaded => {
                crate::words::w("Open the menu bar flower and finish setup to download it.").into()
            }
            Failure::Stopped => "Iris keeps stopping. Quit and reopen Iris.".into(),
            Failure::Other => {
                "Something got in the way. Try again in a moment; it picks up where it stopped.".into()
            }
        }
    }

    /// `ProblemNote(failure).lead`: the short brush lead.
    pub fn lead(&self) -> &'static str {
        match self {
            Failure::NotDownloaded => "i need my model first",
            Failure::NoRoom { .. } => "no room for my model",
            Failure::Offline => "no internet",
            Failure::Stopped => "iris stopped",
            Failure::Other => "couldn't get the model",
        }
    }
}

/// What the chosen model is doing.
#[derive(Clone, PartialEq, Debug)]
pub enum Activity {
    None,
    Downloading(f64),
    Loading,
    Ready,
    Failed(Failure),
}

/// What setup reads from the Mac.
#[derive(Clone, Debug)]
pub struct Facts {
    pub trusted: bool,
    pub model_on_disk: bool,
    pub activity: Activity,
    pub tried: bool,
    pub finished_before: bool,
    pub back_from_settings_untrusted: bool,
}

impl Facts {
    const fn new(trusted: bool, model_on_disk: bool) -> Facts {
        Facts {
            trusted,
            model_on_disk,
            activity: Activity::None,
            tried: false,
            finished_before: false,
            back_from_settings_untrusted: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Step {
    Allow = 1,
    Model = 2,
    TryIt = 3,
}

pub const STEPS: [Step; 3] = [Step::Allow, Step::Model, Step::TryIt];

/// The steps this computer's setup has: Windows asks no permission to read text, so it has no
/// Allow step (it's always done there, and never shown).
pub fn steps() -> &'static [Step] {
    if crate::keys::is_mac() { &STEPS } else { &STEPS[1..] }
}

impl Step {
    /// The step's number as setup shows it: 1 to 3 on the Mac, 1 to 2 on Windows.
    pub fn number(self) -> i32 {
        if crate::keys::is_mac() { self as i32 } else { self as i32 - 1 }
    }

    pub fn title(self) -> &'static str {
        match self {
            Step::Allow => "Allow",
            Step::Model => "Get the model",
            Step::TryIt => "Try it",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Status {
    Done,
    Now,
    Stuck,
    Later,
}

/// How far the garden has grown (`GardenStage`).
#[derive(Clone, Copy, PartialEq, PartialOrd, Debug)]
pub enum GardenStage {
    Bud,
    Allowed,
    Watering,
    Warming,
    Ready,
    Tried,
}

/// `SetupProgress`: where setup stands, from the facts.
#[derive(Clone, Debug)]
pub struct Progress(pub Facts);

impl Progress {
    pub fn current(&self) -> Option<Step> {
        let f = &self.0;
        if !f.trusted {
            return Some(Step::Allow);
        }
        if !f.model_on_disk {
            return Some(Step::Model);
        }
        if !(f.tried || f.finished_before) {
            return Some(Step::TryIt);
        }
        None
    }

    pub fn is_complete(&self) -> bool {
        self.current().is_none()
    }

    pub fn is_returning(&self) -> bool {
        self.0.finished_before && !self.is_complete()
    }

    pub fn satisfied(&self, step: Step) -> bool {
        let f = &self.0;
        match step {
            Step::Allow => f.trusted,
            Step::Model => f.model_on_disk,
            Step::TryIt => f.tried || f.finished_before,
        }
    }

    pub fn status(&self, step: Step) -> Status {
        if self.satisfied(step) && Some(step) != self.current() {
            return Status::Done;
        }
        let Some(current) = self.current() else { return Status::Done };
        if step > current {
            return Status::Later;
        }
        match step {
            Step::Allow => if self.0.back_from_settings_untrusted { Status::Stuck } else { Status::Now },
            Step::Model => if matches!(self.0.activity, Activity::Failed(_)) { Status::Stuck } else { Status::Now },
            Step::TryIt => Status::Now,
        }
    }

    /// The garden follows setup, never ahead of it.
    pub fn garden(&self) -> GardenStage {
        let f = &self.0;
        if f.tried || (self.is_complete() && f.finished_before) {
            return GardenStage::Tried;
        }
        if !f.trusted {
            return GardenStage::Bud;
        }
        match f.activity {
            Activity::Downloading(_) => GardenStage::Watering,
            Activity::Loading => GardenStage::Warming,
            Activity::Ready => GardenStage::Ready,
            Activity::None | Activity::Failed(_) => {
                if f.model_on_disk { GardenStage::Ready } else { GardenStage::Allowed }
            }
        }
    }
}

/// The garden's drawing for a stage of setup (tried draws ready, with more butterflies).
pub fn garden_stage(g: GardenStage) -> Stage {
    match g {
        GardenStage::Bud => Stage::Bud,
        GardenStage::Allowed => Stage::Allowed,
        GardenStage::Watering => Stage::Watering,
        GardenStage::Warming => Stage::Warming,
        GardenStage::Ready | GardenStage::Tried => Stage::Ready,
    }
}

// MARK: - States, Live model, and Actions

pub struct SetupState {
    pub id: &'static str,
    pub facts: Facts,
    pub shortcut_taken: bool,
    /// The practice box's text, when Iris has replaced it.
    pub practice: Option<String>,
    /// The live window's own news (`None` in static snapshots / previews).
    pub live: Option<Live>,
}

/// What the live window reads from the Mac and settings, plus Living Plate choreography state.
#[derive(Clone)]
pub struct Live {
    pub chosen: usize,
    pub recommended: usize,
    pub on_disk: [bool; 3],
    /// Live `(model_bytes, download_bytes)` per current model from `iris-brain`, `(0, 0)` for fallback.
    pub model_sizes: [(u64, u64); 3],
    pub open_trigger: crate::store::Trigger,
    pub quick_trigger: Option<crate::store::Trigger>,
    pub launch_at_login: bool,
    pub practice: Option<crate::text_field::Field>,
    // Living Plate choreography & interactive moments:
    pub intro_done: bool,
    pub allow_just_granted: bool,
    /// Elapsed seconds since permission was granted (drives the live `bloomed` rig choreography!).
    pub grant_elapsed: Option<f64>,
    /// Pointer gaze vector `(gx, gy)` in `-1..1` toward the cursor, critically damped.
    pub gaze: (f64, f64),
    /// Seconds since the user clicked the Welcome hero flower (petal burst + butterfly startle).
    pub burst_elapsed: Option<f64>,
    /// Smoothly sprung Living Plate height (`None` → rest height for current station).
    pub plate_h: Option<f32>,
    /// Seconds since current act entered (drives subtle staggered paper entrance).
    pub act_elapsed: f64,
    /// Active Welcome tone demo tab (`0 = Fix`, `1 = Friendly`, `2 = Shorter`) and elapsed secs.
    pub demo_tone: usize,
    pub demo_elapsed: f64,
    /// Hovered model index on Act 2a (drives live "same sentence" preview & hover lift).
    pub hovered_model: Option<usize>,
    /// Seconds since the user hovered or clicked a model (re-swipes the live "same sentence" strip!).
    pub model_pick_elapsed: f64,
    /// Seconds since Act 4 (Done) entered (staggered scrap rise + butterfly flight onto mark).
    pub finale_elapsed: Option<f64>,
    /// Live `MAKE IT ✻ YOURS` feature-highlight tour state.
    pub yours_elapsed: f64,
    pub yours_manual: Option<(usize, Option<usize>, f64)>,
    pub yours_tone: Option<(usize, f64)>,
    /// True when Reduce Motion or driven snapshot mode pins everything to rest pose.
    pub rest_pose: bool,
    /// Previous sky station (drives `PLATE_SPRING` sun/beam transitions and the live torn-paper peel!).
    pub prev_sky_station: Option<sb::SkyStation>,
    /// True while pointer hovers `Start setup` on Welcome (anticipation: petals loosen 0 -> 0.15).
    pub hover_start_cta: bool,
    pub hover_cta_elapsed: f64,
    /// Highest `iris_open` reached in this session (monotonic bloom growth).
    pub session_max_open: f32,
    /// Light mode flag (15fps, dust & petals off, beams frozen at mean).
    pub light_mode: bool,
}

/// What a button or interactive tile in the live setup window asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    FinishIntro,
    HoverStartCta(bool),
    PokeFlower,
    PickDemoTone(usize),
    OpenSystemSettings,
    Relaunch,
    Download,
    StopDownload,
    TryAgain,
    OpenStorage,
    Use(usize),
    HoverModel(Option<usize>),
    ReplayAct,
    PickYoursFeature(usize),
    ToggleYoursTour,
    PickYoursTone(usize),
    ChangeShortcut,
    Done,
    Later,
    LaunchAtLogin,
}

type OnAct = std::rc::Rc<dyn Fn(Act, &mut gpui::Window, &mut gpui::App)>;

thread_local! {
    static ON_ACT: std::cell::RefCell<Option<OnAct>> = const { std::cell::RefCell::new(None) };
    static PRACTICE_BOUNDS: std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>> = const { std::cell::Cell::new(None) };
}

/// Where the live window hears its buttons (`None` for static snapshots).
pub fn set_on_act(f: Option<OnAct>) {
    ON_ACT.with(|h| *h.borrow_mut() = f);
}

/// Where the practice box was last drawn, in its window.
pub fn practice_bounds() -> Option<gpui::Bounds<gpui::Pixels>> {
    PRACTICE_BOUNDS.get()
}

fn dispatch(a: Act, window: &mut gpui::Window, cx: &mut gpui::App) {
    if let Some(f) = ON_ACT.with(|h| h.borrow().clone()) {
        f(a, window, cx);
    }
}

fn on(a: Act) -> crate::interact::Act {
    std::rc::Rc::new(move |window, cx| dispatch(a.clone(), window, cx))
}

fn clickable(e: impl IntoElement, id: &str, a: Act) -> AnyElement {
    div()
        .id(gpui::SharedString::from(format!("act-{id}")))
        .cursor_pointer()
        .child(e)
        .on_click(move |_, window, cx| dispatch(a.clone(), window, cx))
        .into_any_element()
}

const FIXED: &str = "hey, I have checked the PR and it looks fine, but one thing needs to change before merge";
const PRACTICE: &str = "hey, i have checked the PR and its look fine but one thing need to change before merge";

/// The sample the practice box starts with (`OnboardingModel.practiceSample`).
pub const PRACTICE_SAMPLE: &str = PRACTICE;

pub fn states() -> Vec<SetupState> {
    let f = Facts::new;
    let s = |id, facts| SetupState { id, facts, shortcut_taken: false, practice: None, live: None };
    vec![
        s("0-hello", f(false, false)),
        s("1-allow", f(false, false)),
        s("1-allow-stuck", Facts { back_from_settings_untrusted: true, ..f(false, false) }),
        s("1-allow-returning", Facts { finished_before: true, ..f(false, true) }),
        s("2-model", f(true, false)),
        s("2-downloading", Facts { activity: Activity::Downloading(0.37), ..f(true, false) }),
        s("2-loading", Facts { activity: Activity::Loading, ..f(true, false) }),
        s("2-no-room", Facts { activity: Activity::Failed(Failure::NoRoom { needed: Cow::Borrowed("6.2 GB"), free: Cow::Borrowed("3.1 GB") }), ..f(true, false) }),
        s("2-offline", Facts { activity: Activity::Failed(Failure::Offline), ..f(true, false) }),
        s("2-returning", Facts { finished_before: true, ..f(true, false) }),
        s("3-try", Facts { activity: Activity::Ready, ..f(true, true) }),
        SetupState {
            id: "3-try-shortcut-taken",
            facts: Facts { activity: Activity::Ready, ..f(true, true) },
            shortcut_taken: true,
            practice: None,
            live: None,
        },
        SetupState {
            id: "done",
            facts: Facts { activity: Activity::Ready, tried: true, ..f(true, true) },
            shortcut_taken: false,
            practice: Some(FIXED.into()),
            live: None,
        },
    ]
}

/// The headless scene for the state named `id` (`setup-<id>`).
#[cfg(feature = "tooling")]
pub fn scene(id: &str, scale: f32) -> Option<Div> {
    let state = states().into_iter().find(|s| s.id == id)?;
    Some(window(&state, crate::settings::asked_height(), scale))
}

// MARK: - Models & Triggers

fn models() -> &'static [crate::model_compare::ModelSpec] {
    crate::model_compare::current_models()
}

fn default_model() -> usize {
    model_index(crate::model_compare::recommended(crate::model_compare::mac_memory_gb())).unwrap_or(0)
}

pub fn model_index(id: &str) -> Option<usize> {
    models().iter().position(|m| m.id == id)
}

pub fn model_id(i: usize) -> &'static str {
    models()[i.min(models().len() - 1)].id
}

fn model_bytes_for(state: &SetupState, i: usize) -> (u64, u64) {
    let idx = i.min(models().len() - 1);
    let spec = &models()[idx];
    let (mb, db) = state.live.as_ref().map_or((0, 0), |l| l.model_sizes[idx]);
    crate::model_compare::resolve_bytes(spec, mb, db)
}

fn open_trigger(state: &SetupState) -> crate::store::Trigger {
    match &state.live {
        Some(l) => l.open_trigger,
        None => crate::slip::told_triggers()
            .map(|(open, _)| open)
            .unwrap_or_else(|| crate::store::Trigger::Keys(crate::keys::open_default())),
    }
}

fn quick_trigger(state: &SetupState) -> Option<crate::store::Trigger> {
    match &state.live {
        Some(l) => l.quick_trigger,
        None => match crate::slip::told_triggers() {
            Some((_, quick)) => quick,
            None => Some(crate::keys::quick_fix_default_trigger()),
        },
    }
}

fn chosen(state: &SetupState) -> usize {
    state.live.as_ref().map_or_else(default_model, |l| l.chosen)
}

// MARK: - Active Station & Living Plate Geometry

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Station {
    Hello,
    Allow,
    Model,
    Downloading,
    TryIt,
    Done,
}

/// Which setup act a given state resolves to.
pub(crate) fn station_of(state: &SetupState) -> Station {
    if state.id == "0-hello" {
        return Station::Hello;
    }
    let p = Progress(state.facts.clone());
    if let Some(live) = &state.live {
        if !live.intro_done && !p.is_returning() && !p.is_complete() {
            let at_start = if crate::keys::is_mac() {
                p.current() == Some(Step::Allow) && !state.facts.back_from_settings_untrusted
            } else {
                p.current() == Some(Step::Model) && state.facts.activity == Activity::None
            };
            if at_start {
                return Station::Hello;
            }
        }
        if live.allow_just_granted && crate::keys::is_mac() {
            return Station::Allow;
        }
    }
    match p.current() {
        Some(Step::Allow) => Station::Allow,
        Some(Step::Model) => match state.facts.activity {
            Activity::Downloading(_) | Activity::Loading => Station::Downloading,
            _ => Station::Model,
        },
        Some(Step::TryIt) => Station::TryIt,
        None => Station::Done,
    }
}

/// Fine-grained Meadow Plate station (splits `Downloading` vs `Loading`).
pub(crate) fn sky_station_of(state: &SetupState) -> sb::SkyStation {
    match station_of(state) {
        Station::Hello => sb::SkyStation::Hello,
        Station::Allow => sb::SkyStation::Allow,
        Station::Model => sb::SkyStation::Model,
        Station::Downloading => match state.facts.activity {
            Activity::Loading => sb::SkyStation::Loading,
            _ => sb::SkyStation::Downloading,
        },
        Station::TryIt => sb::SkyStation::TryIt,
        Station::Done => sb::SkyStation::Done,
    }
}

/// Builds a deterministic scrubbed `Live` state at `at` seconds into an act's Interface Craft storyboard
/// (used by `--scene setup-story-<id> --at <seconds>` to inspect any storyboard beat frame-by-frame).
#[cfg(feature = "tooling")]
pub fn storyboard_scrub_live(id: &str, at: f64) -> Live {
    let at = at.max(0.0);
    let is_grant = id == "1-allow-grant";
    let is_hover = id == "0-hello-hover";
    Live {
        chosen: 0,
        recommended: 0,
        on_disk: [false; 3],
        model_sizes: [(0, 0); 3],
        open_trigger: crate::store::Trigger::Keys(crate::store::KeyCombo {
            key_code: 5,
            modifiers: crate::store::carbon::CONTROL | crate::store::carbon::OPTION,
        }),
        quick_trigger: crate::store::Settings::default().quick_fix_shortcut,
        launch_at_login: false,
        practice: None,
        intro_done: !matches!(id, "0-hello" | "0-hello-hover"),
        allow_just_granted: is_grant,
        grant_elapsed: is_grant.then_some(at),
        gaze: if id.starts_with("0-hello") { (0.45, -0.15) } else { (0.30, 0.12) },
        burst_elapsed: if id == "0-hello" && at >= 1.5 { Some(at - 1.5) } else { None },
        plate_h: None,
        act_elapsed: if is_hover { at.max(1.4) } else { at },
        demo_tone: 0,
        demo_elapsed: (if is_hover { at.max(1.4) } else { at } - 0.33).max(0.0),
        hovered_model: if id == "2-model" && at >= 0.9 { Some(1) } else { None },
        model_pick_elapsed: if id == "2-model" && at >= 0.9 { at - 0.9 } else { at },
        finale_elapsed: if id == "done" { Some(at) } else { None },
        yours_elapsed: at,
        yours_manual: None,
        yours_tone: None,
        rest_pose: false,
        prev_sky_station: match id {
            "1-allow" => Some(sb::SkyStation::Hello),
            "2-model" => Some(sb::SkyStation::Allow),
            "2-downloading" => Some(sb::SkyStation::Model),
            "2-loading" => Some(sb::SkyStation::Downloading),
            "3-try" => Some(sb::SkyStation::Loading),
            "done" => Some(sb::SkyStation::TryIt),
            _ => None,
        },
        hover_start_cta: is_hover,
        hover_cta_elapsed: if is_hover { at.max(0.4) } else { 10.0 },
        session_max_open: 0.0,
        light_mode: false,
    }
}

/// Target Living Plate height for each act, clamped so paper-share stays ≥ 40% across all sizes.
pub(crate) fn target_plate_h(st: Station, desk_h: f32) -> f32 {
    let compact = desk_h < 480.0;
    let (ratio, lo, hi) = match st {
        Station::Hello => if compact { (0.44, 174.0, 194.0) } else { (0.54, 210.0, 450.0) },
        Station::Allow => if compact { (0.26, 102.0, 118.0) } else { (0.34, 136.0, 316.0) },
        Station::Model => if compact { (0.26, 104.0, 122.0) } else { (0.30, 120.0, 276.0) },
        Station::Downloading => if compact { (0.41, 162.0, 184.0) } else { (0.46, 188.0, 420.0) },
        Station::TryIt => if compact { (0.22, 88.0, 104.0) } else { (0.24, 100.0, 228.0) },
        Station::Done => if compact { (0.40, 160.0, 176.0) } else { (0.52, 196.0, 460.0) },
    };
    (desk_h * ratio).clamp(lo, hi).round()
}

/// Static snapshot / `--setup-preview` window: includes the 28pt paper title band at the top so
/// traffic lights on macOS sit cleanly on warm paper and live previews match offscreen snapshots.
pub fn window(state: &SetupState, height: Option<f32>, scale: f32) -> Div {
    let bar = crate::settings::TITLE_BAR;
    let total_h = height.unwrap_or(bar + HEIGHT);
    let desk_h = (total_h - bar).max(200.0);
    let page = render_page(state, WIDTH, desk_h, GARDEN_T, scale, None);
    let title_band = sized(WIDTH, bar)
        .bg(col(ink::PAPER))
        .child(at(
            t("Set up Iris", caption(), hue::I10),
            (WIDTH - mono_w("Set up Iris", 11.0, 0.0)) / 2.0,
            (bar - 11.0 * MONO_LINE) / 2.0,
        ));
    sized(WIDTH, total_h)
        .bg(col(ink::PAPER))
        .overflow_hidden()
        .child(at(title_band, 0.0, 0.0))
        .child(at(page, 0.0, bar))
        .child(at(printed(WIDTH, total_h, &riso::grain(WIDTH, total_h, scale, 0.14)), 0.0, 0.0))
}

/// Live resizable setup window fitted cleanly to any viewport (`580×440` → `1440×860+`).
pub fn live_window(state: &SetupState, viewport: (f32, f32), time: f64, scale: f32, scroll: &gpui::ScrollHandle) -> Div {
    let win_w = viewport.0.max(320.0);
    let win_h = viewport.1.max(240.0);
    let bar = crate::settings::TITLE_BAR;
    let desk_h = (win_h - bar).max(200.0);
    let page = render_page(state, win_w, desk_h, time, scale, Some(scroll));

    let drag = div()
        .id("setup-title-band")
        .w(z(win_w))
        .h(z(bar))
        .bg(col(ink::PAPER))
        .window_control_area(gpui::WindowControlArea::Drag);
    #[cfg(not(windows))]
    let drag = drag.on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move());

    sized(win_w, win_h)
        .bg(col(ink::PAPER))
        .overflow_hidden()
        .child(at(drag, 0.0, 0.0))
        .child(at(page, 0.0, bar))
        .child(riso::grain_layer(scale, 0.13))
}

// MARK: - The Living Plate + Paper Page System

fn is_rest_pose(state: &SetupState, time: f64) -> bool {
    state.live.as_ref().map_or(true, |l| l.rest_pose) || (time - GARDEN_T).abs() < 1e-6
}

fn render_page(
    state: &SetupState,
    win_w: f32,
    desk_h: f32,
    time: f64,
    scale: f32,
    scroll: Option<&gpui::ScrollHandle>,
) -> Div {
    let p = Progress(state.facts.clone());
    let st = station_of(state);
    let compact = win_w < 780.0 || desk_h < 480.0;
    let rest = is_rest_pose(state, time);
    let col_w = if compact { (win_w - 40.0).max(280.0) } else { (win_w - 88.0).clamp(640.0, 872.0) };
    let col_x = ((win_w - col_w) / 2.0).max(16.0);
    let mut target_h = target_plate_h(st, desk_h);
    if st == Station::Model && matches!(state.facts.activity, Activity::Failed(_)) && !compact {
        target_h = (target_h - 36.0).max(128.0);
    }
    let plate_h = if rest {
        target_h
    } else {
        state.live.as_ref().and_then(|l| l.plate_h).unwrap_or(target_h)
    };

    // Build Meadow Plate diorama facts & sample the pure 6-act sky storyboard + live torn-paper peel!
    let sky_st = sky_station_of(state);
    let live = state.live.as_ref();
    let sky_facts = sb::SkyFacts {
        station: sky_st,
        prev_station: live.and_then(|l| l.prev_sky_station),
        download_frac: match state.facts.activity {
            Activity::Downloading(f) => f as f32,
            _ => 0.0,
        },
        granted: live.is_some_and(|l| l.allow_just_granted),
        stuck: state.facts.back_from_settings_untrusted,
        returning: p.is_returning(),
        loading_failed: state.facts.model_on_disk && matches!(state.facts.activity, Activity::Failed(_)),
        tried: state.facts.tried,
        hover_start_cta: live.is_some_and(|l| l.hover_start_cta),
        hover_cta_elapsed: live.map_or(10.0, |l| l.hover_cta_elapsed),
        session_max_open: live.map_or(0.0, |l| l.session_max_open),
    };
    let act_elapsed = live.map_or(10.0, |l| l.act_elapsed);
    let sub_elapsed = live.filter(|l| l.allow_just_granted).and_then(|l| l.grant_elapsed);
    let live_t = if rest { 0.0 } else { (time - GARDEN_T).max(0.0) };
    let sky = sb::sky(&sky_facts, act_elapsed, sub_elapsed, live_t, rest);
    let peel = sb::peel(act_elapsed, sky_facts.prev_station.is_some(), rest);
    let iris_x = col_x + col_w - if compact { 58.0 } else { 92.0 };
    let gaze = if rest { (0.0, 0.0) } else { live.map_or((0.0, 0.0), |l| l.gaze) };

    // Paper body & act-specific overlays rendered over the Meadow Plate (all acts share `sky`!).
    let act = render_act(st, &p, state, &sky, iris_x, win_w, col_x, col_w, plate_h, desk_h, time, scale, compact, rest);
    let body_el = act.body;
    let body_h = act.body_h;
    let front_overlay = act.front_overlay;

    // Wordmark on its own clear top row (clicking replays act + peel in live window!).
    let logo_sz = if compact { 18.0 } else if plate_h >= 260.0 { 23.0 } else { 21.0 };
    let (logo, logo_w, logo_h) = letters::iris_logo(logo_sz, scale);
    let logo_y = if compact { 10.0 } else { 16.0 };
    let logo_el: AnyElement = if state.live.is_some() && !rest {
        clickable(logo, "setup-replay-logo", Act::ReplayAct)
    } else {
        logo.into_any_element()
    };

    let plate_layout = setup_sky::PlateLayout {
        win_w,
        col_x,
        col_w,
        plate_h,
        compact,
        light_mode: live.is_some_and(|l| l.light_mode),
        station: sky_st,
        returning: p.is_returning(),
        iris_x,
        logo: setup_sky::Reserve::new(col_x, logo_y, logo_w, logo_h),
        headline: act.headline_reserve,
        done_scrap_cols: if st == Station::Done && !compact { Some((col_x, col_x + col_w)) } else { None },
    };
    let meadow = setup_sky::build(&plate_layout, &sky, &peel, gaze, time, scale, rest, logo_el);

    // Combine P3 subject layer: act's headlines & Iris rig FIRST, then sharp butterflies + burst ON TOP
    // so perched/orbiting butterflies are never clipped behind Iris's opaque petals!
    let mut combined_plate_over = sized(win_w, plate_h + 80.0);
    if let Some(po) = act.plate_overlay {
        combined_plate_over = combined_plate_over.child(at(po, 0.0, 0.0));
    }
    combined_plate_over = combined_plate_over.child(at(meadow.subject_flies, 0.0, 0.0));

    let total_h = desk_h.max(plate_h + body_h);
    let spray_el = crate::setup_proof::plate_spray_layer(win_w, col_x, col_w, scale);
    let make_proof = |sheet_bottom, content_bottom, y_origin| {
        crate::setup_proof::paper_layer(
            &crate::setup_proof::ProofSpec {
                win_w,
                col_x,
                col_w,
                plate_h,
                sheet_bottom,
                content_bottom,
                keep_outs: act.keep_outs,
                allow_left_rise: st != Station::TryIt,
                left_keep_out_pad: if st == Station::TryIt { 64.0 } else { 48.0 },
            },
            y_origin,
            scale,
        )
    };
    let attach_overlays = |mut base: Div| {
        base = base
            .child(at(meadow.living_plate, 0.0, 0.0))
            .child(at(combined_plate_over, 0.0, 0.0));
        if let Some(lens) = meadow.lens_overlay {
            base = base.child(at(lens, 0.0, 0.0));
        }
        if let Some(fo) = front_overlay {
            base = base.child(at(fo, 0.0, 0.0));
        }
        if let Some(peel_el) = meadow.peel_overlay {
            base = base.child(at(peel_el, 0.0, 0.0));
        }
        base
    };

    if total_h > desk_h + 2.0
        && let Some(sh) = scroll
    {
        // DESIGN.md: "the plate stays put while the page scrolls under it" — so the ink
        // scrollbar lives strictly inside the warm paper area below `plate_h`!
        let view_h = (desk_h - plate_h).max(120.0);
        let scroll_h = body_h.max(act.content_bottom_in_body + 32.0);
        let proof_el = make_proof(plate_h + scroll_h, plate_h + act.content_bottom_in_body, plate_h);
        let scroll_sheet = sized(win_w, scroll_h)
            .child(at(proof_el, 0.0, 0.0))
            .child(at(body_el, 0.0, 0.0));
        let scroller = div()
            .id("setup-page")
            .absolute()
            .left_0()
            .top(z(plate_h))
            .w(z(win_w))
            .h(z(view_h))
            .overflow_y_scroll()
            .track_scroll(sh)
            .child(scroll_sheet.flex_none());
        let travel = (scroll_h - view_h).max(0.0);
        let mut wrap = attach_overlays(
            sized(win_w, desk_h)
                .bg(col(ink::PAPER))
                .overflow_hidden()
                .child(at(spray_el, 0.0, plate_h))
                .child(scroller),
        );
        let room = (view_h - 16.0).max(0.0);
        let shown = (-f32::from(sh.offset().y) / zoom()).clamp(0.0, travel);
        let thumb_ratio = if room + travel > 0.0 { room / (room + travel) } else { 1.0 };
        if travel > 0.5
            && (thumb_ratio <= 0.75 || shown > 1.5)
            && let Some(sb_el) = crate::parts::ink_scrollbar("setup-scrollbar", "Scroll setup", sh, room, travel, scale)
        {
            wrap = wrap.child(at(sb_el, win_w - 12.0, plate_h + 8.0));
        }
        return wrap;
    }

    // S2 (refined): Gently settle the editorial block on tall wide sheets, capped at 32pt so no dead
    // gap opens between the Meadow Plate and the step tabs while taller plates balance the window.
    let free_slack = desk_h - plate_h - act.content_bottom_in_body;
    let body_push = if !compact && st != Station::Done && free_slack > 160.0 {
        (free_slack * 0.22).min(32.0).round()
    } else {
        0.0
    };
    let proof_el = make_proof(total_h, plate_h + body_push + act.content_bottom_in_body, 0.0);
    let content = attach_overlays(
        sized(win_w, total_h)
            .bg(col(ink::PAPER))
            .child(at(proof_el, 0.0, 0.0))
            .child(at(spray_el, 0.0, plate_h))
            .child(at(body_el, 0.0, plate_h + body_push)),
    );
    sized(win_w, desk_h).overflow_hidden().child(at(content, 0.0, 0.0))
}

/// Renders the ONE living Iris rig on the Meadow Plate at `(foot_x, foot_y)` using direct
/// `bloom_open` hold sampling (`0.0` sleeping bud → `0.15` hover → `0.70` → `0.70+0.25f` → `0.95` → `1.0`).
#[allow(clippy::too_many_arguments)]
fn plate_iris_rig(
    cache_tag: &str,
    bloom_open: f32,
    rig_size: f32,
    foot_x: f32,
    foot_y: f32,
    arrived_age: f64,
    gaze: (f64, f64),
    burst_elapsed: Option<f64>,
    breeze: bool,
    time: f64,
    scale: f32,
    rest: bool,
) -> (Img, f32, f32, f32, f32) {
    let k = rig_size / 92.0;
    let rw = (rig::CANVAS.0 as f32 * k).round();
    let rh = (rig::CANVAS.1 as f32 * k).round();
    let flower_x = foot_x - rig::BASE.0 as f32 * k;
    let flower_y = foot_y - rig::BASE.1 as f32 * k;
    let clock = RigClock {
        now: time,
        arrived: Some(time - arrived_age),
        bloomed: None,
        wilted: None,
        full: false,
        replaced: true,
        bloom_open: Some(bloom_open),
    };
    let img = if rest {
        let plate = Plate { w: rw, h: rh, scale };
        let (pw, ph) = plate.px();
        let open_q = (bloom_open * 100.0).round() as i32;
        riso::cached(format!("meadow-iris-ground-{cache_tag}-o{open_q}-{}-{}", rw as i32, rh as i32), &plate, || {
            rig::draw_rig_meadow_at(&clock, (0.0, 0.0), None, None, rig_size, scale, pw, ph)
        })
    } else if burst_elapsed.is_none() && arrived_age >= 1.5 {
        // Cache live rig frames across redundant renders: hold-state blooms quantize at 8 Hz
        // pen-boil; Done's continuous `breeze` quantizes at 24 Hz so 60–120 Hz frames never
        // re-rasterize the full rig from scratch.
        type LiveRigKey = (i32, i32, i32, i32, i32, u32, bool, i64);
        thread_local! {
            static LAST: RefCell<Option<(LiveRigKey, Img)>> = const { RefCell::new(None) };
        }
        let bucket = if breeze {
            (time * 24.0).floor() as i64
        } else {
            ((time * 8.0).floor() as i64).min(8016)
        };
        let key: LiveRigKey = (
            (bloom_open * 1000.0).round() as i32,
            (rig_size * 10.0).round() as i32,
            (gaze.0 * 100.0).round() as i32,
            (gaze.1 * 100.0).round() as i32,
            rw as i32,
            scale.to_bits(),
            breeze,
            bucket,
        );
        LAST.with(|slot| {
            if let Some((prev, img)) = slot.borrow().as_ref()
                && *prev == key
            {
                return img.clone();
            }
            let breeze_t = breeze.then(|| bucket as f64 / 24.0);
            let (pw, ph, rgba) = rig::draw_rig_meadow(&clock, gaze, None, breeze_t, rig_size, scale);
            let img = riso::frame_image(pw, ph, rgba);
            *slot.borrow_mut() = Some((key, img.clone()));
            img
        })
    } else {
        let (pw, ph, rgba) = rig::draw_rig_meadow(&clock, gaze, burst_elapsed, breeze.then_some(time), rig_size, scale);
        riso::frame_image(pw, ph, rgba)
    };
    (img, flower_x, flower_y, rw, rh)
}

/// Renders one cached `marker_swipe` at `full_w` and clip-reveals it horizontally while animating
/// (`reveal < 0.999`) so sweeps never thrash `riso::PRINTS`, bypassing `.overflow_hidden()` at rest.
fn marker_swipe_reveal(full_w: f32, h: f32, seed: i64, reveal: f32, scale: f32) -> (Div, f32) {
    let (m, mpad) = marker_swipe(full_w, h, seed, 0.0, scale);
    if reveal >= 0.999 {
        (m, mpad)
    } else {
        let vis_w = (full_w * reveal.clamp(0.0, 1.0)).max(2.0);
        let box_h = h + 2.0 + 2.0 * mpad;
        (sized(vis_w, box_h).overflow_hidden().child(at(m, 0.0, 0.0)), mpad)
    }
}

/// Zine running head across the top of the paper: `01 Allow · 02 Get the model · 03 Try it`.
/// M2: `AFTER n` tags are strictly all-or-none per width (compact drops every `AFTER n`).
fn running_head(p: &Progress, col_w: f32, compact: bool, scale: f32) -> (Div, f32) {
    let items = steps();
    let n = items.len() as f32;
    let gap = 18.0;
    let item_w = ((col_w - gap * (n - 1.0)) / n).max(100.0);
    let show_after = !compact
        && items.iter().all(|&s| {
            let tw = mono_w(s.title(), 11.0, 0.0);
            22.0 + tw + 60.0 <= item_w
        });
    let h = 34.0;
    let mut row = sized(col_w, h);
    for (idx, &step) in items.iter().enumerate() {
        let x = idx as f32 * (item_w + gap);
        let st = p.status(step);
        let num = format!("{:02}", step.number());
        let mut cell = sized(item_w, h)
            .child(at(pen_rule(210 + idx as i64, item_w, over(hue::I12, 0.22, ink::PAPER), 1.0), 0.0, h - 1.0));
        match st {
            Status::Now => {
                let title = step.title();
                let bw = brush_w(title, 18.0);
                let (swipe, spad) = marker_swipe(bw + 6.0, 6.0, 220 + idx as i64, 0.0, scale);
                cell = cell
                    .child(at(t(num, martian(10.5, 560), ink::PINK_TEXT), 0.0, 7.0))
                    .child(at(swipe, 22.0, 18.0 - spad))
                    .child(at(t(title, brush_px(18.0, scale), hue::I12), 24.0, 1.0))
                    .child(at(t("now", martian(9.5, 560), ink::PINK_TEXT), 24.0 + bw + 10.0, 8.0));
            }
            Status::Stuck => {
                let title = step.title();
                cell = cell
                    .child(at(t(num, martian(10.5, 560), hue::RED_TEXT), 0.0, 7.0))
                    .child(at(t(title, brush_px(18.0, scale), hue::RED_TEXT), 24.0, 1.0));
            }
            Status::Done => {
                let tick = drawn(11.0, 9.0, pen::hand_tick(11.0, 9.0), Some(1.9), col(ink::PINK_TEXT));
                cell = cell
                    .child(at(tick, 1.0, 9.0))
                    .child(at(t(step.title(), martian(11.0, 450), hue::I10), 20.0, 6.5));
            }
            Status::Later => {
                let after = format!("AFTER {}", step.number() - 1);
                let title = step.title();
                let tw = mono_w(title, 11.0, 0.0);
                cell = cell
                    .child(at(t(num, martian(10.5, 450), hue::I9), 0.0, 7.0))
                    .child(at(t(title, martian(11.0, 450), hue::I10), 22.0, 6.5));
                if show_after {
                    cell = cell.child(at(t(after, martian(9.0, 450), hue::I9), 22.0 + tw + 10.0, 8.5));
                }
            }
        }
        row = row.child(at(cell, x, 0.0));
    }
    (row, h)
}

/// Editorial metadata running head on Welcome (`Setup · About five minutes · Everything runs on this Mac`).
fn welcome_running_head(col_w: f32) -> (Div, f32) {
    let items = [
        "Setup",
        "About five minutes",
        crate::words::w("Everything runs on this Mac"),
    ];
    let h = 24.0;
    let mut row = sized(col_w, h);
    let xs = [0.0, col_w * 0.30, col_w * 0.62];
    for (i, label) in items.iter().enumerate() {
        let lw = mono_w(label, 10.5, 0.0);
        let x = xs[i].min((col_w - lw).max(0.0));
        row = row
            .child(at(t(*label, martian(10.5, 450), hue::I10), x, 2.0))
            .child(at(pen_rule(190 + i as i64, lw.min(col_w * 0.34), over(hue::I12, 0.22, ink::PAPER), 1.0), x, 19.0));
    }
    (row, h)
}

// MARK: - Act Dispatcher

struct ActOutput {
    body: Div,
    body_h: f32,
    /// True bottom of all UI elements in body-local coordinates (`y = 0` at `plate_h`).
    content_bottom_in_body: f32,
    /// Flower / bud / garden bounds in page coordinates (`y = 0` at top of Living Plate).
    keep_outs: Vec<crate::setup_proof::KeepOut>,
    /// Plate-local headline + subtitle reserve (`+16pt` padding enforced for sky clouds, ghost word,
    /// beams, dust, petals, and butterfly keep-out per §2.6).
    headline_reserve: Option<setup_sky::Reserve>,
    plate_overlay: Option<Div>,
    front_overlay: Option<Div>,
}

#[allow(clippy::too_many_arguments)]
fn render_act(
    st: Station,
    p: &Progress,
    state: &SetupState,
    sky: &sb::SkyFrame,
    iris_x: f32,
    win_w: f32,
    col_x: f32,
    col_w: f32,
    plate_h: f32,
    desk_h: f32,
    time: f64,
    scale: f32,
    compact: bool,
    rest: bool,
) -> ActOutput {
    match st {
        Station::Hello => act_welcome(state, sky, iris_x, win_w, col_x, col_w, plate_h, desk_h, time, scale, compact, rest),
        Station::Allow => act_allow(p, state, sky, iris_x, win_w, col_x, col_w, plate_h, desk_h, time, scale, compact, rest),
        Station::Model => act_model(p, state, sky, iris_x, win_w, col_x, col_w, plate_h, desk_h, time, scale, compact, rest),
        Station::Downloading => act_downloading(p, state, sky, iris_x, win_w, col_x, col_w, plate_h, desk_h, time, scale, compact, rest),
        Station::TryIt => act_try(p, state, win_w, col_x, col_w, plate_h, desk_h, time, scale, compact, rest),
        Station::Done => act_done(state, sky, iris_x, win_w, col_x, col_w, plate_h, desk_h, time, scale, compact, rest),
    }
}

// MARK: - Act 0: Welcome Ceremony (`hero.jpg`, alive!)

pub const WELCOME_TONES: [&str; 4] = ["Fix", "Professional", "Friendly", "Shorter"];

/// Canned Welcome tone demo segments matching real `panel.rs` diff output: `(text, is_added, is_struck)`.
fn welcome_demo_segments(tone: usize) -> Vec<(&'static str, bool, bool)> {
    match tone {
        1 => vec![
            ("I reviewed the PR. It looks good overall, with one item to address", true, false),
            (" before merge.", false, false),
        ],
        2 => vec![
            ("Hey,", true, false),
            (" I checked the PR and it ", false, false),
            ("looks great", true, false),
            (", just ", false, false),
            ("one quick thing", true, false),
            (" to tweak before we merge.", false, false),
        ],
        3 => vec![
            ("PR looks good. One change", true, false),
            (" needed ", false, false),
            ("before merge.", true, false),
        ],
        _ => vec![
            ("hey, ", false, false),
            ("i", false, true),
            (" ", false, false),
            ("I", true, false),
            (" have checked the PR and ", false, false),
            ("its look", false, true),
            (" ", false, false),
            ("it looks", true, false),
            (" fine", false, false),
            (",", true, false),
            (" but one thing ", false, false),
            ("need", false, true),
            (" ", false, false),
            ("needs", true, false),
            (" to change before merge", false, false),
        ],
    }
}

#[allow(clippy::too_many_arguments)]
fn act_welcome(
    state: &SetupState,
    sky: &sb::SkyFrame,
    iris_x: f32,
    win_w: f32,
    col_x: f32,
    col_w: f32,
    plate_h: f32,
    desk_h: f32,
    time: f64,
    scale: f32,
    compact: bool,
    rest: bool,
) -> ActOutput {
    let live = state.live.as_ref();
    let act_elapsed = live.map_or(10.0, |l| l.act_elapsed);
    let story = sb::welcome(act_elapsed, rest);
    let gaze = if rest { (0.0, 0.0) } else { live.map_or((0.0, 0.0), |l| l.gaze) };
    let burst_elapsed = if rest { None } else { live.and_then(|l| l.burst_elapsed) };

    // Plate overlay: monumental `hero.jpg` typography + monumental sleeping Iris bud standing in
    // the meadow crest (`bloom_open = 0.0`, loosening 15% when `Start setup` is hovered!).
    let mut plate_over = sized(win_w, plate_h + 70.0);
    let head_sz = if compact { 23.0 } else { 38.0 };
    let (h1, h1_w) = riso_display("FIX YOUR GRAMMAR.", head_sz, story.line1, scale);
    let (h2, h2_w) = riso_display("KEEP YOUR VOICE.", head_sz, story.line2, scale);
    let (st_ink, sm) = crate::star::headline(head_sz, hue::I12, scale);
    let head_y = if compact { 46.0 } else { (plate_h * 0.22).clamp(72.0, 92.0) };
    let stair = if compact { 14.0 } else { 30.0 };
    let line_step = head_sz * 1.12;
    plate_over = plate_over.child(at(h1, col_x, head_y));
    if story.line2.reg_alpha > 0.01 {
        let (st_pink, _) = crate::star::headline(head_sz, ink::PINK, scale);
        plate_over = plate_over.child(at(
            div().opacity(story.line2.reg_alpha).child(st_pink),
            col_x + stair + story.line2.reg_dx,
            head_y + line_step + sm.top + story.line2.dy + story.line2.reg_dy,
        ));
    }
    plate_over = plate_over
        .child(at(
            div().opacity(story.line2.opacity).child(st_ink),
            col_x + stair,
            head_y + line_step + sm.top + story.line2.dy,
        ))
        .child(at(h2, col_x + stair + sm.width + sm.gap, head_y + line_step));

    let sub = crate::words::w("Grammar and tone in every app on your Mac.");
    let sub_sz = if compact { 10.5 } else { 13.0 };
    let sub_y = head_y + line_step * 2.0 + if compact { 5.0 } else { 9.0 };
    plate_over = plate_over.child(at(
        enter_wrap(t(sub, martian(sub_sz, 450), hue::I12), story.subtitle),
        col_x,
        sub_y,
    ));

    let hl_w = h1_w
        .max(stair + sm.width + sm.gap + h2_w)
        .max(mono_w(sub, sub_sz, 0.0));
    let hl_bottom = sub_y + sub_sz * MONO_LINE;
    let headline_reserve = Some(setup_sky::Reserve::new(col_x - 8.0, head_y - 8.0, hl_w + 20.0, (hl_bottom - head_y) + 18.0));

    // Monumental sleeping bud (`bloom_open = sky.iris_open`: 0.0 rest, 0.15 on CTA hover) rooted
    // cleanly inside the meadow ground band so its foot/soil stays ≥ 10pt clear of every body line!
    let rig_size = if compact { 92.0 } else { (plate_h * 0.44).clamp(124.0, 152.0) };
    let k = rig_size / 92.0;
    let foot_x = iris_x;
    let foot_y = plate_h - if compact { 3.0 } else { 4.0 };
    let mut keep_outs = Vec::new();
    if let Some(arr_age) = story.flower_arrived_age {
        let (flower_img, flower_x, flower_y, rw, rh) = plate_iris_rig(
            "welcome-bud",
            sky.iris_open,
            rig_size,
            foot_x,
            foot_y,
            arr_age,
            gaze,
            burst_elapsed,
            false,
            time,
            scale,
            rest,
        );
        keep_outs.push(crate::setup_proof::KeepOut::new(flower_x, flower_y, rw, rh));
        let flower_el = clickable(printed(rw, rh, &flower_img), "hero-flower", Act::PokeFlower);
        plate_over = plate_over.child(at(flower_el, flower_x, flower_y));

        // Click burst: 11 spinning riso petals fanning wide across the sky when user pokes Iris!
        if let Some(bt) = burst_elapsed
            && bt >= 0.0
            && bt < 1.25
        {
            let burst_w = 340.0;
            let burst_h = 270.0;
            let burst_img = petal_burst_img(bt, burst_w, burst_h, scale);
            plate_over = plate_over.child(at(
                printed(burst_w, burst_h, &burst_img),
                foot_x - burst_w * 0.56,
                foot_y - (rig::STEM as f32 * k) - burst_h * 0.56,
            ));
        }
    }

    // Paper below (`plate_h → desk_h`): running head + interactive Tone Demo (left) + Start setup (right)!
    let body_min_h = (desk_h - plate_h).max(200.0);
    let (rhead, rhead_h) = welcome_running_head(col_w);
    let demo_tone = live.map_or(0, |l| l.demo_tone.min(WELCOME_TONES.len() - 1));
    let demo_elapsed = if rest { 10.0 } else { live.map_or(10.0, |l| l.demo_elapsed) };

    let mut body = sized(win_w, body_min_h)
        .child(at(enter_wrap(rhead, story.subtitle), col_x, if compact { 10.0 } else { 16.0 }));

    let y_content = if compact { 10.0 + rhead_h + 10.0 } else { 16.0 + rhead_h + 18.0 };
    let demo_w = if compact { col_w } else { (col_w - 292.0).max(400.0) };
    let (demo_el, demo_h) = welcome_tone_demo(demo_tone, demo_elapsed, demo_w, scale, rest);

    let (start_raw, start_w) = primary("Start setup", None, Act::FinishIntro, scale);
    let start_btn = div()
        .id("setup-start-hover")
        .on_hover(|&entered, window, cx| dispatch(Act::HoverStartCta(entered), window, cx))
        .child(start_raw);
    let step_note = if crate::keys::is_mac() {
        "Three small steps. Nothing to sign up for."
    } else {
        "Two small steps. Nothing to sign up for."
    };
    if compact {
        let note_el = t(step_note, caption(), hue::I10);
        let cta_row = sized(col_w, 38.0)
            .child(at(start_btn, 0.0, 0.0))
            .child(at(note_el, start_w + 14.0, 10.0));
        body = body
            .child(at(enter_wrap(demo_el, story.demo), col_x, y_content))
            .child(at(enter_wrap(cta_row, story.cta), col_x, y_content + demo_h + 10.0));
        let content_bottom = y_content + demo_h + 48.0;
        return ActOutput {
            body,
            body_h: (content_bottom + 8.0).max(body_min_h),
            content_bottom_in_body: content_bottom,
            keep_outs,
            headline_reserve,
            plate_overlay: Some(plate_over),
            front_overlay: None,
        };
    }

    let cta_w = 256.0;
    let (note_el, note_h) = caption_para(step_note, hue::I10, cta_w, true);
    let cta_h = 42.0 + note_h;
    let cta_block = sized(cta_w, cta_h + 6.0)
        .child(at(start_btn, 0.0, 0.0))
        .child(at(note_el, 0.0, 42.0));

    body = body
        .child(at(enter_wrap(demo_el, story.demo), col_x, y_content))
        .child(at(enter_wrap(cta_block, story.cta), col_x + demo_w + 36.0, y_content + 34.0));
    let content_bottom = (y_content + demo_h).max(y_content + 34.0 + cta_h);
    ActOutput {
        body,
        body_h: (content_bottom + 22.0).max(body_min_h),
        content_bottom_in_body: content_bottom,
        keep_outs,
        headline_reserve,
        plate_overlay: Some(plate_over),
        front_overlay: None,
    }
}

/// Interactive Welcome panel preview (`Fix · Professional · Friendly · Shorter`), styled like the
/// real Iris panel (`panel.rs`): warm paper slip with `paperShadow`, tone tabs over a heading pen
/// rule, and real `PrintedMarker` riso screen highlights + espresso strikethroughs.
fn welcome_tone_demo(tone: usize, elapsed: f64, w: f32, scale: f32, rest: bool) -> (Div, f32) {
    let pad_x = 16.0;
    let inner_w = (w - pad_x * 2.0).max(200.0);
    let tab_h = 28.0;
    let mut tabs = sized(inner_w, tab_h);
    let mut tx = 0.0;
    for (i, &name) in WELCOME_TONES.iter().enumerate() {
        let active = i == tone;
        let tw = if active { brush_w(name, 20.0) + 6.0 } else { mono_w(name, 12.0, 0.0) + 6.0 };
        let tab = if active {
            let swipe_p = if rest { 1.0 } else { curve::ease_out(elapsed / 0.22) as f32 };
            let (m, mpad) = marker_swipe_reveal((tw - 2.0).max(10.0), 6.0, 310 + i as i64, swipe_p, scale);
            sized(tw, tab_h)
                .child(at(m, 0.0, 17.0 - mpad))
                .child(at(t(name, brush_px(20.0, scale), hue::I12), 2.0, 0.0))
        } else {
            sized(tw, tab_h).child(at(t(name, martian(12.0, 450), hue::I10), 3.0, 6.0))
        };
        tabs = tabs.child(at(clickable(tab, &format!("demo-tone-{i}"), Act::PickDemoTone(i)), tx, 0.0));
        tx += tw + 14.0;
    }

    let rule_y = 10.0 + tab_h + 6.0;
    let text_y = rule_y + 12.0;
    let segs = welcome_demo_segments(tone);
    let (rich_el, rich_h) = swiped_sentence(&segs, inner_w, elapsed, 320 + tone as i64 * 17, scale, rest);
    let slip_h = (text_y + rich_h + 14.0).max(102.0);

    let paper = sized(w, slip_h)
        .bg(col(ink::PAPER))
        .overflow_hidden()
        .child(at(tabs, pad_x, 10.0))
        .child(at(pen_rule(331, w - 12.0, over(hue::I12, 0.85, ink::PAPER), 1.2), 6.0, rule_y))
        .child(at(rich_el, pad_x, text_y))
        .child(at(printed(w, slip_h, &riso::grain(w, slip_h, scale, 0.22)), 0.0, 0.0));
    let slip = crate::toast::paper_shadow(sized(w, slip_h), w, slip_h, 12.0, 10.0, 0.20)
        .child(at(paper, 0.0, 0.0));

    let caption_y = slip_h + 12.0;
    let cap = t("Try each tone. Iris keeps your meaning.", caption(), hue::I10);
    let total_h = caption_y + 14.0;
    let d = sized(w, total_h)
        .child(at(slip, 0.0, 0.0))
        .child(at(cap, 2.0, caption_y));
    (d, total_h)
}

/// Lays out word segments using the real Iris panel's `PrintedMarker` (62% pink riso screen tile)
/// behind added/changed words and straight `ink::ESPRESSO` strikethroughs on removed words.
/// Adjacent highlighted pieces on the same line coalesce into one continuous marker span with
/// leading/trailing spaces trimmed so tiles never overlap into darker seams or bleed onto spaces.
fn swiped_sentence(
    segs: &[(&str, bool, bool)],
    max_w: f32,
    elapsed: f64,
    _seed: i64,
    scale: f32,
    rest: bool,
) -> (Div, f32) {
    let adv = 12.5 * MONO_ADVANCE;
    let lh = 22.0;
    let mut x = 0.0_f32;
    let mut y = 0.0_f32;
    let mut nodes: Vec<(f32, f32, f32, &str, bool, bool)> = vec![];
    for &(seg, swiped, struck) in segs {
        if struck {
            let pw = seg.chars().count() as f32 * adv;
            if x > 0.0 && x + pw > max_w + 1.0 {
                x = 0.0;
                y += lh;
            }
            nodes.push((x, y, pw, seg, false, true));
            x += pw;
        } else {
            for piece in seg.split_inclusive(' ') {
                let pw = piece.chars().count() as f32 * adv;
                if x > 0.0 && x + pw > max_w + 1.0 {
                    x = 0.0;
                    y += lh;
                }
                nodes.push((x, y, pw, piece, swiped, false));
                x += pw;
            }
        }
    }
    let total_h = y + body().line;
    let mut d = sized(max_w, total_h);
    let mark_h = (body().line - 1.0).max(14.0);

    // Coalesce contiguous swiped runs on the same visual line into single non-overlapping spans,
    // trimming leading/trailing whitespace so markers never extend past the visible word glyphs.
    let mut spans: Vec<(f32, f32, f32)> = vec![]; // (x0, x1, line_y)
    let mut in_run = false;
    for &(nx, ny, _nw, text, swiped, _struck) in &nodes {
        if !swiped {
            in_run = false;
            continue;
        }
        let lead_chars = text.chars().take_while(|c| c.is_whitespace()).count();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        let x0 = nx + lead_chars as f32 * adv;
        let x1 = x0 + trimmed.chars().count() as f32 * adv;
        if in_run
            && let Some(last) = spans.last_mut()
            && (last.2 - ny).abs() < 0.5
        {
            last.1 = last.1.max(x1);
        } else {
            spans.push((x0, x1, ny));
        }
        in_run = true;
    }

    // Draw all pink markers behind the text first (just like `panel.rs:800`).
    for (s_idx, (x0, x1, ny)) in spans.into_iter().enumerate() {
        let reveal = if rest {
            1.0
        } else {
            let dt = elapsed - sb::swipe_delay_secs(s_idx);
            curve::ease_out(dt / 0.24) as f32
        };
        if reveal > 0.02 {
            let mx = x0 - 1.5;
            let full_w = (x1 - x0) + 3.0;
            let vis_w = (full_w * reveal.clamp(0.0, 1.0)).max(2.0);
            let tile = crate::panel::printed_marker(mx, ny + 0.5, full_w, mark_h, scale);
            let el = if reveal >= 0.999 {
                sized(full_w, mark_h).child(at(tile, 0.0, 0.0))
            } else {
                sized(vis_w, mark_h).overflow_hidden().child(at(tile, 0.0, 0.0))
            };
            d = d.child(at(el, mx, ny + 0.5));
        }
    }

    for (nx, ny, nw, text, _swiped, struck) in nodes {
        let color = if struck { ink::ESPRESSO } else { hue::I12 };
        d = d.child(at(t(text, body(), color), nx, ny));
        if struck {
            let strike_p = if rest { 1.0 } else { curve::ease_out(elapsed / 0.16) as f32 };
            if strike_p > 0.02 {
                let mut sp = Pen::new();
                sp.m(0.0, 8.2);
                sp.l(nw * strike_p, 8.2);
                d = d.child(at(drawn(nw.max(4.0), 14.0, sp, Some(1.0), col(ink::ESPRESSO)), nx, ny));
            }
        }
    }
    (d, total_h)
}

/// 11 spinning riso petals (paper-white + pink tips + espresso ink outline) fanning wide across the sky!
fn petal_burst_img(bt: f64, w: f32, h: f32, scale: f32) -> Img {
    let plate = Plate { w, h, scale };
    let (pw, ph) = plate.px();
    let mut pm = Pixmap::new(pw, ph).unwrap();
    let t = plate.transform();
    let colors: [(u8, u8, u8); 3] = [ink::PAPER, (250, 198, 220), ink::PINK];
    let cx = w * 0.56;
    let cy = h * 0.58;
    let fade = (1.0 - curve::ease_in((bt - 0.68) / 0.55)).clamp(0.0, 1.0) as f32;
    for i in 0..11i64 {
        // Fan wide to upper-left, overhead, and right so petals clear the bloom dramatically!
        let ang = -std::f64::consts::PI * 0.96 + (i as f64 / 10.0) * std::f64::consts::PI * 0.92
            + curve::noise(i * 17 + 3) * 0.10;
        let speed = 185.0 + (curve::noise(i * 31 + 5) * 0.5 + 0.5) * 115.0;
        let r0 = 42.0; // start right at the petal crown rim
        let vx = ang.cos() * speed;
        let vy = ang.sin() * speed - 60.0;
        let x = cx + (ang.cos() * r0 + vx * bt) as f32;
        let y = cy + (ang.sin() * r0 + vy * bt + 145.0 * bt * bt) as f32;
        let spin = (bt * (220.0 + i as f64 * 26.0) * if i % 2 == 0 { 1.0 } else { -1.0 }) as f32;
        let s = (0.95 + (i % 3) as f32 * 0.14) * (1.0 - 0.15 * bt.min(1.0) as f32);
        let c = colors[(i as usize) % colors.len()];
        let mut pb = PathBuilder::new();
        pb.move_to(0.0, -10.5 * s);
        pb.quad_to(7.5 * s, -2.5 * s, 0.0, 10.5 * s);
        pb.quad_to(-7.5 * s, -2.5 * s, 0.0, -10.5 * s);
        pb.close();
        if let Some(path) = pb.finish() {
            let local = t.pre_translate(x, y).pre_rotate(spin);
            let mut paint = Paint::default();
            paint.set_color_rgba8(c.0, c.1, c.2, (fade * 245.0) as u8);
            paint.anti_alias = true;
            pm.fill_path(&path, &paint, FillRule::Winding, local, None);
            // Pink heart blush on paper-white petals so they match Iris's actual petals!
            if i % 3 == 0 {
                let mut tip = PathBuilder::new();
                tip.push_circle(0.0, 3.0 * s, 3.8 * s);
                if let Some(tp) = tip.finish() {
                    let mut pp = Paint::default();
                    pp.set_color_rgba8(ink::PINK.0, ink::PINK.1, ink::PINK.2, (fade * 220.0) as u8);
                    pp.anti_alias = true;
                    pm.fill_path(&tp, &pp, FillRule::Winding, local, None);
                }
            }
            let mut ink_p = Paint::default();
            ink_p.set_color_rgba8(ink::ESPRESSO.0, ink::ESPRESSO.1, ink::ESPRESSO.2, (fade * 235.0) as u8);
            ink_p.anti_alias = true;
            let st = Stroke { width: 1.4, ..Default::default() };
            pm.stroke_path(&path, &ink_p, &st, local, None);
        }
    }
    riso::frame_image(pw, ph, crate::meadow_kit::straight(&pm))
}

// MARK: - Act 1: Allow Iris (Editorial split + animated Accessibility spotlight + live grant bloom!)

#[allow(clippy::too_many_arguments)]
fn act_allow(
    p: &Progress,
    state: &SetupState,
    sky: &sb::SkyFrame,
    iris_x: f32,
    win_w: f32,
    col_x: f32,
    col_w: f32,
    plate_h: f32,
    desk_h: f32,
    time: f64,
    scale: f32,
    compact: bool,
    rest: bool,
) -> ActOutput {
    let stuck = p.0.back_from_settings_untrusted;
    let returning = p.is_returning();
    let live = state.live.as_ref();
    let act_elapsed = live.map_or(10.0, |l| l.act_elapsed);
    let granted = live.is_some_and(|l| l.allow_just_granted);
    let grant_t = live.and_then(|l| l.grant_elapsed);
    let story = sb::allow(act_elapsed, (time - GARDEN_T).max(0.0), granted, stuck, grant_t, rest);

    // Plate overlay: ONE flower — curious bud perched above the Accessibility spotlight (`bloom_open = 0.0`
    // first-time, `0.70` returning, blooming smoothly `0 -> 0.70` on Grant!).
    let mut plate_over = sized(win_w, plate_h + 64.0);
    let rig_size = if compact { 76.0 } else { 112.0 };
    let raw_gaze = if rest { (0.0, 0.0) } else { live.map_or((0.0, 0.0), |l| l.gaze) };
    let gaze = (
        (raw_gaze.0 * 0.65 + story.bud_peek_bias.0).clamp(-1.0, 1.0),
        (raw_gaze.1 * 0.65 + story.bud_peek_bias.1).clamp(-1.0, 1.0),
    );
    let foot_y = plate_h - if compact { 3.0 } else { 4.0 };
    let (flower_img, flower_x, flower_y, rw, rh) = plate_iris_rig(
        "allow",
        sky.iris_open,
        rig_size,
        iris_x,
        foot_y,
        10.0,
        gaze,
        None,
        false,
        time,
        scale,
        rest && grant_t.is_none(),
    );
    let keep_outs = vec![crate::setup_proof::KeepOut::new(flower_x, flower_y, rw, rh)];
    plate_over = plate_over.child(at(printed(rw, rh, &flower_img), flower_x, flower_y));

    // Breathable editorial split (`better-layout`): crisp short message group, ≥2× space before the
    // single primary action, generous gutter before the Accessibility spotlight.
    // Decide compact spotlight by true fit, not a hardcoded height cutoff (M2/M3 at both 580×440 and 600×520):
    // if the stacked full Accessibility mockup's Iris row would land below `desk_h - 12`, switch to the
    // crisp single-row spotlight so the Iris switch is ALWAYS visible above the fold!
    let use_mini_spotlight = compact && (plate_h + 10.0 + 34.0 + 10.0 + 210.0 + 20.0 + 126.0 > desk_h - 12.0);
    let tight_compact = compact && desk_h < 480.0;
    let body_min_h = (desk_h - plate_h).max(240.0);
    let (rhead, rhead_h) = running_head(p, col_w, compact, scale);
    let y0 = if tight_compact {
        6.0 + rhead_h + 6.0
    } else if compact {
        10.0 + rhead_h + 10.0
    } else {
        16.0 + rhead_h + 26.0
    };

    let left_w = if compact { col_w } else { (col_w * 0.49).min(420.0) };
    let mut left = Stack::new(left_w, if tight_compact { 8.0 } else if compact { 12.0 } else { 16.0 });
    let (hl1, hl2) = if returning { ("ALLOW", "IRIS AGAIN") } else { ("LET IRIS", "IN") };
    left.push(riso_stacked_headline(hl1, hl2, if tight_compact { 26.0 } else if compact { 28.0 } else { 40.0 }, story.headline, scale));

    let (copy_el, copy_h) = if stuck {
        let mut copy_stack = Stack::new(left_w, if compact { 9.0 } else { 11.0 });
        copy_stack.push(problem_line("the switch is on, but I can't see it", scale));
        copy_stack.push(body_para(
            "macOS kept an old permission. Re-add Iris in Accessibility:",
            hue::I11,
            left_w,
            true,
        ));
        copy_stack.push(numbered_steps(
            &[
                "Select Iris and press −.",
                "Press +, then choose Iris in Applications.",
                "Quit and reopen Iris.",
            ],
            left_w,
        ));
        let (open, ow) = primary("Open System Settings", None, Act::OpenSystemSettings, scale);
        let (quit, qw) = secondary_button("Quit and reopen Iris", 32.0, Act::Relaunch, "relaunch", scale);
        let (later, _) = crate::controls::button(
            &crate::controls::Button::ghost("Set up later").compact().id("setup-later"),
            scale,
            on(Act::Later),
        );
        if ow + 10.0 + qw <= left_w + 0.5 {
            copy_stack.push((
                sized(left_w, 66.0)
                    .child(at(open, 0.0, 0.0))
                    .child(at(quit, ow + 10.0, 0.0))
                    .child(at(later, -4.0, 38.0)),
                66.0,
            ));
        } else {
            copy_stack.push((
                sized(left_w, 72.0)
                    .child(at(open, 0.0, 0.0))
                    .child(at(quit, 0.0, 40.0))
                    .child(at(later, qw + 10.0, 40.0)),
                72.0,
            ));
        }
        copy_stack.done()
    } else {
        // Group 1 (message + trust): tight 10pt internal rhythm; Group 2 (action + path): separated by 26pt (≥2×).
        let words = if returning {
            "macOS reset permission. Turn Iris back on."
        } else {
            "Allow Iris once to fix text in any app."
        };
        let (para_el, para_h) = body_para(words, hue::I11, left_w, true);
        let (priv_lbl, _) = ink_label(crate::words::w("Nothing leaves this Mac."), 10.5, scale);
        let (open, _) = primary("Open System Settings", None, Act::OpenSystemSettings, scale);
        let (path_el, path_h) = caption_para(
            "Privacy & Security › Accessibility › Iris",
            hue::I10,
            left_w,
            false,
        );
        let y_priv = para_h + if tight_compact { 6.0 } else { 10.0 };
        let y_btn = y_priv + 22.0 + if tight_compact { 10.0 } else if compact { 18.0 } else { 24.0 };
        let y_path = y_btn + 34.0 + if tight_compact { 6.0 } else { 10.0 };
        let total_h = y_path + path_h;
        let block = sized(left_w, total_h)
            .child(at(para_el, 0.0, 0.0))
            .child(at(priv_lbl, 0.0, y_priv))
            .child(at(open, 0.0, y_btn))
            .child(at(path_el, 0.0, y_path));
        (block, total_h)
    };
    left.push((enter_wrap(copy_el, story.copy), copy_h));
    let (left_el, left_h) = left.done();

    let mut body = sized(win_w, body_min_h)
        .child(at(rhead, col_x, if compact { 10.0 } else { 16.0 }))
        .child(at(left_el, col_x, y0));

    if !compact {
        let div_x = col_x + left_w + 30.0;
        let spot_x = div_x + 28.0;
        let spot_w = (col_x + col_w - spot_x).clamp(304.0, 384.0);
        let (spot, spot_content_h) = allow_spotlight(spot_w, granted, stuck, &story, scale, rest);
        let spot_y = (y0 - 4.0).max(8.0);
        let rule_h = left_h.max(spot_content_h - 4.0);
        body = body
            .child(at(vertical_pen_rule(451, rule_h, over(hue::I12, 0.16, ink::PAPER)), div_x, y0 + 4.0))
            .child(at(enter_wrap(spot, story.spotlight), spot_x, spot_y));
        let content_bottom = (y0 + left_h).max(spot_y + spot_content_h);
        return ActOutput {
            body,
            body_h: (content_bottom + 24.0).max(body_min_h),
            content_bottom_in_body: content_bottom,
            keep_outs,
            headline_reserve: None,
            plate_overlay: Some(plate_over),
            front_overlay: None,
        };
    }

    let full_iris_row_bottom = plate_h + y0 + left_h + 20.0 + 168.0;
    if !use_mini_spotlight && full_iris_row_bottom <= desk_h - 12.0 {
        let (spot, spot_content_h) = allow_spotlight(col_w.min(368.0), granted, stuck, &story, scale, rest);
        let spot_y = y0 + left_h + 18.0;
        body = body.child(at(enter_wrap(spot, story.spotlight), col_x, spot_y));
        let content_bottom = spot_y + spot_content_h;
        return ActOutput {
            body,
            body_h: (content_bottom + 20.0).max(body_min_h),
            content_bottom_in_body: content_bottom,
            keep_outs,
            headline_reserve: None,
            plate_overlay: Some(plate_over),
            front_overlay: None,
        };
    }
    // M2/M3: Compact layouts (`580×440`, `600×520`) keep a sleek single-row macOS Accessibility cue
    // on a mini torn green poster strip right under the breadcrumb cleanly above the fold!
    let row_w = col_w.min(368.0);
    let (mini_row, mini_h) = compact_allow_spotlight(row_w, granted, stuck, &story, scale, rest);
    let spot_y = y0 + left_h + if tight_compact { 5.0 } else { 10.0 };
    body = body.child(at(enter_wrap(mini_row, story.spotlight), col_x, spot_y));
    let content_bottom = spot_y + mini_h;
    ActOutput {
        body,
        body_h: (content_bottom + 8.0).max(body_min_h),
        content_bottom_in_body: content_bottom,
        keep_outs,
        headline_reserve: None,
        plate_overlay: Some(plate_over),
        front_overlay: None,
    }
}

/// Compact single-row Accessibility cue for `580×440` & `600×520` (M2/M3): top-left corner of
/// the MacBook bezel on a torn blush print mat revealing the green desktop wallpaper and the
/// rounded `Iris` System Settings row with `Caveat Brush` `"this one"` + curved arrow + switch.
fn compact_allow_spotlight(w: f32, granted: bool, stuck: bool, story: &sb::AllowFrame, scale: f32, rest: bool) -> (Div, f32) {
    let h = 58.0;
    let (stage, stage_w, stage_h, sx, sy, _) = crate::setup_proof::mac_settings_stage_img(w, h, true, 463, scale);
    let card_x = sx + 7.0;
    let card_y = sy + 4.0;
    let card_w = (w - card_x - 9.0).max(220.0);
    let card_h = 36.0;
    let (shell, tw, th, sx_pad, sy_pad) = crate::setup_proof::mac_window_card_img(card_w, card_h, false, scale);

    let sw_on = granted || stuck || story.switch_t >= 0.5;
    let sw_t = if rest { sw_on as u8 as f32 } else { story.switch_t };
    let iris_icon = crate::appicon::iris_icon_img(22.0, scale);
    let sw_x = card_w - 58.0;
    let sw_el = crate::controls::toggle_visual(sw_t, scale);
    let mut inner = sized(card_w, card_h)
        .child(at(hand_fill(465, 0.35, card_w - 8.0, card_h - 6.0, col(hue::BLUSH_MENU)), 4.0, 3.0))
        .child(at(printed(22.0, 22.0, &iris_icon), 10.0, 7.0))
        .child(at(t("Iris", martian(12.5, 560), hue::I12), 36.0, 10.0))
        .child(at(sw_el, sw_x, 5.0));
    if !granted && !stuck {
        let (note, nw, nh) = hand_note_curl_styled("this one", 15.0, 7, pen::ArrowCurl::Right, (22.0, 13.0), true, scale);
        let note_x = (sw_x - nw - 7.0).max(74.0);
        inner = inner.child(at(note, note_x, (card_h - nh) * 0.5));
    }
    let wrap = sized(w, h)
        .child(at(printed(stage_w, stage_h, &stage), 0.0, 0.0))
        .child(at(printed(tw, th, &shell), card_x - sx_pad, card_y - sy_pad))
        .child(at(inner, card_x, card_y));
    (wrap, h)
}

/// Live-animated Accessibility spotlight framed inside the **ONE ✻ SHORTCUT** MacBook screen
/// bezel (`Desk.tsx` + `#moment` from `iris.imabhishek.fyi`):
/// - Hand-torn blush riso backing print peeking top-left,
/// - Dark charcoal rounded MacBook screen bezel with subtle 1px studio rim highlight,
/// - Frosted translucent macOS menu bar (`System Settings   File   Edit   View`),
/// - Green botanical riso desktop wallpaper with cropped poster blooms,
/// - Crisp floating macOS `Accessibility` window with traffic lights, pen rules, blush `Iris` row
///   wearing Iris's real white/paper `assets/icon.png` app icon, `Caveat Brush` `"this one"` callout,
///   and the single canonical `controls::toggle_visual` riso switch in both live and static poses!
fn allow_spotlight(w: f32, granted: bool, stuck: bool, story: &sb::AllowFrame, scale: f32, rest: bool) -> (Div, f32) {
    let stage_h = 256.0;
    let sw_on = granted || stuck || story.switch_t >= 0.5;
    let sw_t = if rest { sw_on as u8 as f32 } else { story.switch_t };

    let (stage_img, stage_w_r, stage_h_r, sx, sy, bar_h) =
        crate::setup_proof::mac_settings_stage_img(w, stage_h, false, 459, scale);
    let win_x = sx + 14.0;
    let win_y = sy + bar_h + 10.0;
    let win_w = (w - win_x - 14.0).max(244.0);
    let win_h = 180.0;
    let (shell_img, shell_tw, shell_th, sh_pad_x, sh_pad_top) =
        crate::setup_proof::mac_window_card_img(win_w, win_h, true, scale);

    // Floating macOS window interior (clean System Settings › Accessibility look with pen rules).
    let title = "Accessibility";
    let title_w = mono_w(title, 10.5, 0.0);
    let rule_col = over(hue::I12, 0.14, (252, 250, 247));
    let sw_x = win_w - 64.0;
    let mut pane = sized(win_w, win_h)
        .child(at(
            t(title, martian(10.5, 560), hue::I11),
            ((win_w - title_w) * 0.5).max(56.0),
            6.5,
        ));

    // Row 1: Raycast (quiet dimmed on)
    pane = pane
        .child(at(t("Raycast", body(), hue::I9), 18.0, 40.0))
        .child(at(div().opacity(0.42).child(crate::controls::toggle_visual(1.0, scale)), sw_x, 35.0))
        .child(at(pen_rule(461, win_w - 32.0, rule_col, 1.0), 16.0, 68.0));

    // Row 2: Iris (pen-drawn blush wash + real white/paper AppIcon + `"this one"` + canonical riso toggle!)
    let iris_icon = crate::appicon::iris_icon_img(24.0, scale);
    let mut iris_row = sized(win_w - 18.0, 46.0)
        .child(at(hand_fill(466, 0.35, win_w - 18.0, 46.0, col(hue::BLUSH_MENU)), 0.0, 0.0))
        .child(at(printed(24.0, 24.0, &iris_icon), 8.0, 11.0))
        .child(at(t("Iris", martian(12.5, 560), hue::I12), 38.0, 14.5))
        .child(at(crate::controls::toggle_visual(sw_t, scale), sw_x - 9.0, 10.0));
    if !granted && !stuck {
        let (note, nw, nh) = hand_note_curl_styled("this one", 16.0, 7, pen::ArrowCurl::Right, (24.0, 14.0), true, scale);
        let note_x = (sw_x - 9.0 - nw - 7.0).max(74.0);
        iris_row = iris_row.child(at(note, note_x, (46.0 - nh) * 0.5));
    }
    pane = pane.child(at(iris_row, 9.0, 74.0));

    // Row 3: Magnet (quiet dimmed off)
    pane = pane
        .child(at(pen_rule(462, win_w - 32.0, rule_col, 1.0), 16.0, 126.0))
        .child(at(t("Magnet", body(), hue::I9), 18.0, 139.0))
        .child(at(div().opacity(0.42).child(crate::controls::toggle_visual(0.0, scale)), sw_x, 134.0));

    // Printed pink brush ring tap ripple expanding right as the pen cursor clicks Iris's switch!
    if !granted && !stuck && !rest && story.tap_ripple > 0.01 && story.tap_ripple < 0.99 {
        let side = (26.0 + story.tap_ripple * 32.0).round();
        let alpha = (1.0 - story.tap_ripple).powf(1.25) * 0.85;
        let ring = crate::pages::model::ring_scaled(460, 58.0, 58.0, side / 58.0, side * 0.5, side * 0.5, scale);
        let cx = sw_x + 25.0;
        let cy = 97.0;
        pane = pane.child(at(div().opacity(alpha).child(ring), cx - side * 0.5, cy - side * 0.5));
    }

    // Animated pen pointer gliding to Iris's switch, squeezing on click, holding, gliding back!
    if !granted && !stuck && !rest && story.cursor_progress > 0.01 {
        let px = 86.0 + (sw_x + 18.0 - 86.0) * story.cursor_progress;
        let py = 154.0 + (102.0 - 154.0) * story.cursor_progress + story.cursor_press * 2.0;
        let alpha = (story.cursor_progress * 2.5).clamp(0.0, 1.0);
        pane = pane.child(at(div().opacity(alpha).child(pen_cursor(scale)), px, py));
    }

    // Translucent macOS menu bar items (`System Settings   File   Edit   View   Window`).
    let mut wrap = sized(w, stage_h + if granted { 34.0 } else { 4.0 })
        .child(at(printed(stage_w_r, stage_h_r, &stage_img), 0.0, 0.0));
    let app_title = "System Settings";
    let app_w = mono_w(app_title, 9.2, 0.0);
    let bar_y = sy + 4.5;
    wrap = wrap.child(at(t(app_title, martian(9.2, 660), hue::I12), sx + 14.0, bar_y));
    let mut mx = sx + 14.0 + app_w + 16.0;
    for item in ["File", "Edit", "View", "Window"] {
        let iw = mono_w(item, 8.8, 0.0);
        if mx + iw > w - 12.0 {
            break;
        }
        wrap = wrap.child(at(
            div().opacity(0.74).child(t(item, martian(8.8, 430), hue::I12)),
            mx,
            bar_y + 0.5,
        ));
        mx += iw + 13.0;
    }
    wrap = wrap
        .child(at(printed(shell_tw, shell_th, &shell_img), win_x - sh_pad_x, win_y - sh_pad_top))
        .child(at(pane, win_x, win_y));

    let used_h = if granted {
        let tick = drawn(13.0, 11.0, pen::hand_tick(13.0, 11.0), Some(2.1), col(ink::PINK_TEXT));
        wrap = wrap
            .child(at(tick, 4.0, stage_h + 12.0))
            .child(at(t("allowed", brush_px(21.0, scale), ink::PINK_TEXT), 22.0, stage_h + 5.0));
        stage_h + 32.0
    } else {
        stage_h + 2.0
    };
    (wrap, used_h)
}

fn pen_cursor(scale: f32) -> Div {
    let plate = Plate { w: 20.0, h: 24.0, scale };
    let img = riso::cached("setup-pen-cursor".to_string(), &plate, || {
        let mut sh = Sheet::new(plate, 0.0, 0.0, 0.0);
        let mut pb = PathBuilder::new();
        pb.move_to(2.0, 2.0);
        pb.line_to(2.0, 18.0);
        pb.line_to(6.5, 14.0);
        pb.line_to(10.0, 21.0);
        pb.line_to(12.5, 19.5);
        pb.line_to(9.0, 13.0);
        pb.line_to(15.0, 12.5);
        pb.close();
        if let Some(p) = pb.finish() {
            sh.fill(&p, ink::PAPER, 1.0);
            sh.stroke(&p, 1.5, hue::I12);
        }
        sh.rgba()
    });
    sized(20.0, 24.0).child(at(printed(20.0, 24.0, &img), 0.0, 0.0))
}

// MARK: - Act 2a: Model (Pen-divided editorial brewer columns + live "same sentence" feel strip!)

#[allow(clippy::too_many_arguments)]
fn act_model(
    p: &Progress,
    state: &SetupState,
    sky: &sb::SkyFrame,
    iris_x: f32,
    win_w: f32,
    col_x: f32,
    col_w: f32,
    plate_h: f32,
    desk_h: f32,
    time: f64,
    scale: f32,
    compact: bool,
    rest: bool,
) -> ActOutput {
    let sel = chosen(state);
    let rec = state.live.as_ref().map_or_else(default_model, |l| l.recommended);
    let hovered = if rest { None } else { state.live.as_ref().and_then(|l| l.hovered_model) };
    let preview_idx = hovered.unwrap_or(sel);
    let act_elapsed = state.live.as_ref().map_or(10.0, |l| l.act_elapsed);
    let pick_elapsed = state.live.as_ref().map_or(10.0, |l| l.model_pick_elapsed);
    let story = sb::model(act_elapsed, pick_elapsed, rest);
    let m_sel = &models()[sel];
    let has_failure = matches!(p.0.activity, Activity::Failed(_));
    let gaze = if rest { (0.0, 0.0) } else { state.live.as_ref().map_or((0.0, 0.0), |l| l.gaze) };

    // Plate overlay: opening Iris bloom (`bloom_open = 0.70`) standing in the meadow crest!
    let mut plate_over = sized(win_w, plate_h + 44.0);
    let rig_size = if compact { 72.0 } else { (plate_h * 0.60).clamp(96.0, 118.0) };
    let foot_y = plate_h - if compact { 3.0 } else { 4.0 };
    let (flower_img, flower_x, flower_y, rw, rh) = plate_iris_rig(
        "model",
        sky.iris_open,
        rig_size,
        iris_x,
        foot_y,
        10.0,
        gaze,
        None,
        false,
        time,
        scale,
        rest,
    );
    let keep_outs = vec![crate::setup_proof::KeepOut::new(flower_x, flower_y, rw, rh)];
    plate_over = plate_over.child(at(printed(rw, rh, &flower_img), flower_x, flower_y));

    let body_min_h = (desk_h - plate_h).max(340.0);
    let (rhead, rhead_h) = running_head(p, col_w, compact, scale);
    let y_head = if has_failure { 10.0 + rhead_h + 8.0 } else { 14.0 + rhead_h + 12.0 };

    // Header row: `GET ✻ THE MODEL` left, primary Download CTA (or error recovery) right!
    let (headline_el, headline_h) = riso_inline_headline("GET", "THE MODEL", if compact { 24.0 } else { 30.0 }, story.headline, scale);
    let mut body = sized(win_w, body_min_h)
        .child(at(rhead, col_x, if has_failure { 10.0 } else { 14.0 }))
        .child(at(headline_el, col_x, y_head));

    let y_cols;
    match &p.0.activity {
        Activity::Failed(reported) => {
            let failure = if *reported == Failure::NotDownloaded { &Failure::Other } else { reported };
            let (prob, prob_h) = problem_line(failure.lead(), scale);
            let next = if let Failure::NoRoom { .. } = failure {
                format!("{} Iris tries again by itself once there's room.", failure.next_step())
            } else {
                failure.next_step()
            };
            let (msg, msg_h) = body_para(&next, hue::I11, col_w, true);
            let (btn, bw) = match failure {
                Failure::NoRoom { .. } => primary("Open Storage Settings", None, Act::OpenStorage, scale),
                Failure::Stopped => primary("Quit and reopen Iris", None, Act::Relaunch, scale),
                _ => primary("Try again", None, Act::TryAgain, scale),
            };
            let (later, _) = crate::controls::button(
                &crate::controls::Button::ghost("Set up later").compact().id("setup-later"),
                scale,
                on(Act::Later),
            );
            let y_p = y_head + headline_h + 4.0;
            body = body
                .child(at(prob, col_x, y_p))
                .child(at(msg, col_x, y_p + prob_h + 3.0))
                .child(at(btn, col_x, y_p + prob_h + msg_h + 8.0))
                .child(at(later, col_x + bw + 12.0, y_p + prob_h + msg_h + 10.0));
            y_cols = y_p + prob_h + msg_h + 46.0;
        }
        _ => {
            let intro = if p.is_returning() {
                crate::words::w("Model missing on this Mac. Pick one to download.")
            } else {
                crate::words::w("Downloads once. Stays on this Mac.")
            };
            let title = format!("Download {}", m_sel.name.to_lowercase());
            let (btn, bw) = primary(&title, Some("arrow.down"), Act::Download, scale);
            if !compact {
                body = body
                    .child(at(t(intro, caption(), hue::I10), col_x, y_head + headline_h + 4.0))
                    .child(at(btn, col_x + col_w - bw, y_head + 4.0));
                y_cols = y_head + headline_h + 18.0;
            } else {
                let (intro_el, ih) = caption_para(intro, hue::I10, col_w, true);
                body = body
                    .child(at(intro_el, col_x, y_head + headline_h + 4.0))
                    .child(at(btn, col_x, y_head + headline_h + ih + 10.0));
                y_cols = y_head + headline_h + ih + 48.0;
            }
        }
    }

    // Pen-divided editorial brewer columns across `col_w` (shrinking wave + live hover lift!)
    let tile_h = if has_failure { 184.0 } else { 188.0 };
    let n_models = models().len().max(1) as f32;
    let cw = col_w / n_models;
    body = body.child(at(pen_rule(510, col_w, over(hue::I12, 0.16, ink::PAPER), 1.0), col_x, y_cols));
    for (i, m) in models().iter().enumerate() {
        let is_sel = i == sel;
        let is_hov = hovered == Some(i);
        let is_rec = i == rec;
        let on_disk = state.live.as_ref().is_some_and(|l| l.on_disk[i]);
        let chip_sz = match i { 0 => 58, 1 => 46, _ => 34 };
        let chip_ang = match i { 0 => -5.0, 1 => 4.5, _ => -3.5 };
        let sz_f = chip_sz as f32;
        let mut fig = sized(76.0, 66.0)
            .child(at(crate::pages::model::chip(chip_sz, chip_ang, scale), (76.0 - sz_f) / 2.0, (66.0 - sz_f) / 2.0));
        if is_sel {
            let ring_el = crate::pages::model::ring_scaled(13 + i as i64, 72.0, 64.0, story.ring_scale, 38.0, 33.0, scale);
            fig = fig.child(ring_el);
        }
        let (lbl, lbl_w) = ink_label(m.name, 10.5, scale);
        let (_, download_bytes) = model_bytes_for(state, i);
        let (fig_v, unit) = crate::model_compare::figure_and_unit(download_bytes);
        let fig_el = crate::pages::model::stacked_figure_sized(
            &fig_v,
            unit,
            if on_disk { "on disk" } else { "" },
            15.5,
            scale,
        );
        let fit_el = with_zoom(zoom() * 0.86, || crate::pages::model::system_fit_strip(m.best_for, 800 + i as i64, scale));
        let lift_y = if is_hov { -sb::MODEL_HOVER_LIFT_Y } else { 0.0 };
        let mut cell = sized(cw, tile_h);
        if is_hov {
            // DESIGN.md: hover uses a hand-drawn pen grey wash — never a flat rounded box, never pink!
            cell = cell.child(at(
                hand_fill(515 + i as i64, 0.45, cw - 12.0, tile_h - 8.0, over(hue::I3, 0.55, ink::PAPER)),
                6.0,
                4.0,
            ));
        }
        cell = cell
            .child(at(fig, (cw - 76.0) / 2.0, 2.0 + lift_y))
            .child(at(lbl, (cw - lbl_w) / 2.0, 68.0 + lift_y))
            .child(at(fig_el, (cw - 72.0).max(0.0) / 2.0, 88.0 + lift_y))
            .child(at(
                div().w(z(cw - 12.0)).flex().justify_center().child(fit_el),
                6.0,
                109.0 + lift_y,
            ));

        // Real English & Hindi pips + answer speed (same metrics as Settings › Model & memory).
        if let Some(st) = crate::model_compare::Strengths::of(m.id) {
            let spd = if st.seconds < 0.25 {
                format!("{:.2}s", st.seconds)
            } else {
                format!("{:.1}s", st.seconds)
            };
            let pip_row = div()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .gap(z(5.0))
                .w(z(cw - 8.0))
                .child(t("En", martian(9.0, 450), hue::I10))
                .child(with_zoom(zoom() * 0.84, || crate::model_compare::pip_row(crate::model_compare::dots_share(st.english), 501 + i as i64 * 10, scale)))
                .child(t("Hi", martian(9.0, 450), hue::I10))
                .child(with_zoom(zoom() * 0.84, || crate::model_compare::pip_row(crate::model_compare::dots_share(st.hindi), 505 + i as i64 * 10, scale)))
                .child(t(format!("· {spd}"), martian(9.0, 500), hue::I11));
            cell = cell.child(at(pip_row, 4.0, 130.0 + lift_y));
        }
        if is_rec {
            cell = cell.child(at(
                div()
                    .w(z(cw))
                    .flex()
                    .justify_center()
                    .child(with_zoom(zoom() * 0.64, || crate::pages::model::recommended_mark(scale))),
                0.0,
                if has_failure { 139.0 } else { 142.0 } + lift_y,
            ));
        }
        let col_enter = story.cols[i];
        let hit = div()
            .id(gpui::ElementId::Name(format!("act-model-{}", m.id).into()))
            .cursor_pointer()
            .on_click(move |_, window, cx| dispatch(Act::Use(i), window, cx))
            .on_hover(move |&entered, window, cx| {
                dispatch(Act::HoverModel(if entered { Some(i) } else { None }), window, cx);
            })
            .child(enter_wrap(cell, col_enter));
        body = body.child(at(hit, col_x + i as f32 * cw, y_cols + 4.0));
        if i > 0 {
            body = body.child(at(
                vertical_pen_rule(520 + i as i64, tile_h - 14.0, over(hue::I12, 0.14, ink::PAPER)),
                col_x + i as f32 * cw,
                y_cols + 10.0,
            ));
        }
    }

    // Live "same sentence" feel strip right below the 3 columns (re-swipes live on hover/pick!)
    let y_strip = y_cols + tile_h + 4.0;
    let (strip_el, strip_h) = model_feel_strip(preview_idx, story.feel_swipe_elapsed, col_w, scale, rest);
    body = body
        .child(at(pen_rule(530, col_w, over(hue::I12, 0.16, ink::PAPER), 1.0), col_x, y_strip))
        .child(at(enter_wrap(strip_el, story.feel_strip), col_x, y_strip + 6.0));

    let content_bottom = y_strip + 6.0 + strip_h;
    let total_h = (content_bottom + 12.0).max(body_min_h);
    ActOutput {
        body,
        body_h: total_h,
        content_bottom_in_body: content_bottom,
        keep_outs,
        headline_reserve: None,
        plate_overlay: Some(plate_over),
        front_overlay: None,
    }
}

/// Honest "same sentence" strip under the model columns: re-swipes live per hovered/selected model!
fn model_feel_strip(model_idx: usize, swipe_elapsed: f64, w: f32, scale: f32, rest: bool) -> (Div, f32) {
    let m = &models()[model_idx.min(models().len().saturating_sub(1))];
    let pace = crate::model_compare::Strengths::of(m.id)
        .map(|s| {
            if s.seconds < 0.1 {
                format!("~{:.2} s", s.seconds)
            } else {
                format!("~{:.1} s", s.seconds)
            }
        })
        .unwrap_or_else(|| "~1.0 s".into());
    let segs: Vec<(&str, bool, bool)> = match model_idx {
        0 => vec![
            ("Hey, I", true, false),
            (" checked the PR and ", false, false),
            ("it looks fine,", true, false),
            (" but one thing ", false, false),
            ("needs", true, false),
            (" to change before merge.", false, false),
        ],
        1 => vec![
            ("Hey, I", true, false),
            (" checked the PR and ", false, false),
            ("it looks", true, false),
            (" fine but one thing ", false, false),
            ("needs", true, false),
            (" to change before merge", false, false),
        ],
        _ => vec![
            ("Hey, I", true, false),
            (" checked the PR and ", false, false),
            ("it looks", true, false),
            (" fine but one thing need to change before merge", false, false),
        ],
    };
    let head = format!("{} · {}", m.name, pace);
    let (sent, sh) = swiped_sentence(&segs, w, swipe_elapsed, 540 + model_idx as i64 * 9, scale, rest);
    let h = 16.0 + sh + 2.0;
    let d = sized(w, h)
        .child(at(t(head, caption(), hue::I10), 0.0, 0.0))
        .child(at(sent, 0.0, 15.0));
    (d, h)
}

// MARK: - Act 2b: Downloading & Loading (Big living garden hero + `MAKE IT ✻ YOURS` studio!)

#[allow(clippy::too_many_arguments)]
fn act_downloading(
    p: &Progress,
    state: &SetupState,
    sky: &sb::SkyFrame,
    iris_x: f32,
    win_w: f32,
    col_x: f32,
    col_w: f32,
    plate_h: f32,
    desk_h: f32,
    time: f64,
    scale: f32,
    compact: bool,
    rest: bool,
) -> ActOutput {
    let act_elapsed = state.live.as_ref().map_or(10.0, |l| l.act_elapsed);
    let story = sb::download(act_elapsed, rest);
    let prog = match state.facts.activity {
        Activity::Downloading(f) => f,
        _ => 1.0,
    };

    // HERO LIVING IRIS on the Meadow Plate: drinks rain & literally unfurls (`0.70 + 0.25*f` -> `0.95`)!
    // Foot planted squarely in the meadow ground band (`plate_h - 4pt`) so stem/leaf/soil stay
    // ≥ 12pt clear above the `Stop download` button and progress strip on EVERY viewport size!
    let mut plate_over = sized(win_w, plate_h + 52.0);
    let rig_size = if compact { 86.0 } else { (plate_h * 0.45).clamp(116.0, 146.0) };
    let foot_y = plate_h - if compact { 3.0 } else { 5.0 };
    let live_t = if rest { 0.0 } else { (time - GARDEN_T).max(0.0) };
    let rain_wind = if !rest && sky.rain > 0.2 {
        (((live_t * 2.1).sin() * 0.42 + 0.18) * sky.rain as f64, 0.08 * sky.rain as f64)
    } else {
        (0.0, 0.0)
    };
    let raw_gaze = if rest { (0.0, 0.0) } else { state.live.as_ref().map_or((0.0, 0.0), |l| l.gaze) };
    let gaze = ((raw_gaze.0 * 0.5 + rain_wind.0).clamp(-1.0, 1.0), (raw_gaze.1 * 0.5 + rain_wind.1).clamp(-1.0, 1.0));
    let (flower_img, flower_x, flower_y, rw, rh) = plate_iris_rig(
        "download",
        sky.iris_open,
        rig_size,
        iris_x,
        foot_y,
        10.0,
        gaze,
        None,
        false,
        time,
        scale,
        rest,
    );
    let keep_outs = vec![crate::setup_proof::KeepOut::new(flower_x, flower_y, rw, rh)];
    plate_over = plate_over.child(at(printed(rw, rh, &flower_img), flower_x, flower_y));

    // Left of sky plate: bold display status title with generous clear air below the wordmark row!
    let lead_line = match state.facts.activity {
        Activity::Loading => ("WAKING", "IT UP"),
        _ => ("GETTING", "THE MODEL"),
    };
    let head_sz = if compact { 24.0 } else { 36.0 };
    let head_y = if compact { 50.0 } else { 72.0 };
    let (pl_head, pl_head_h) = riso_stacked_headline(lead_line.0, lead_line.1, head_sz, story.headline, scale);
    plate_over = plate_over.child(at(pl_head, col_x, head_y));
    let sm = crate::star::headline_metrics(head_sz);
    let est_w = head_sz * 0.65 + sm.width + sm.gap + mono_w(lead_line.1, head_sz * 0.85, 0.0);
    let headline_reserve = Some(setup_sky::Reserve::new(col_x - 8.0, head_y - 8.0, est_w.max(240.0) + 20.0, pl_head_h + 18.0));

    // Paper below: Row 1 = progress strip on warm paper;
    // Row 2 = `MAKE IT ✻ YOURS` framed Iris Settings showcase (matching `iris.imabhishek.fyi` `#yours`!).
    let body_min_h = (desk_h - plate_h).max(260.0);
    let mut body = sized(win_w, body_min_h);

    // Paper Row 1: progress bar / loading dots + Stop download (clear below meadow contour).
    let y_prog = if compact { 6.0 } else { 12.0 };
    let mut prog_row = sized(col_w, 32.0);
    match state.facts.activity {
        Activity::Loading => {
            let dot_t = if rest { 5.86 / 5.0 } else { (time - GARDEN_T) as f32 };
            prog_row = prog_row
                .child(at(t("getting ready", brush_px(20.0, scale), hue::I12), 0.0, 1.0))
                .child(at(ink_dots_at(hue::I11, 4.0, dot_t), 132.0, 11.0))
                .child(at(t("A few seconds.", crate::parts::body(), hue::I11), 158.0, 5.0));
        }
        _ => {
            let (stop, sw) = secondary_button("Stop download", 30.0, Act::StopDownload, "stop", scale);
            let label = t("getting the model", brush_px(20.0, scale), hue::I12);
            let lw = brush_w("getting the model", 20.0);
            let (mb, db) = model_bytes_for(state, chosen(state));
            let fig = crate::model_compare::format_downloaded(mb, db, prog);
            let fw = mono_w(&fig, 11.0, 0.0);
            let track_w = (col_w - lw - fw - sw - 48.0).clamp(96.0, 340.0);
            prog_row = prog_row
                .child(at(label, 0.0, 1.0))
                .child(at(crate::slip::progress_track(prog, track_w, scale), lw + 16.0, 5.0))
                .child(at(t(fig, caption(), hue::I10), lw + 16.0 + track_w + 14.0, 8.0))
                .child(at(stop, col_w - sw, 0.0));
        }
    }
    body = body.child(at(enter_wrap(prog_row, story.progress_row), col_x, y_prog));

    let y_rule = y_prog + if compact { 32.0 } else { 34.0 };
    body = body.child(at(pen_rule(601, col_w, over(hue::I12, 0.16, ink::PAPER), 1.0), col_x, y_rule));

    let yours_elapsed = state.live.as_ref().map_or(0.0, |l| l.yours_elapsed);
    let yours_manual = state.live.as_ref().and_then(|l| l.yours_manual);
    let yours_tone = state.live.as_ref().and_then(|l| l.yours_tone);
    let yours = sb::yours_tour(yours_elapsed, yours_manual, yours_tone, rest);
    let _ = p;

    if compact {
        // Compact (`580×440`): inline `MAKE IT ✻ YOURS` + 4 horizontal chapter tabs + framed green Settings card!
        let y_hdr = y_rule + 4.0;
        let (sh_el, sh_h) = riso_inline_headline("MAKE IT", "YOURS", 18.0, sb::HeadlineSample::REST, scale);
        body = body.child(at(sh_el, col_x, y_hdr));

        let y_tabs = y_hdr + sh_h + 2.0;
        let tab_h = 22.0;
        let tab_w = (col_w / 4.0).floor();
        let mut tabs = sized(col_w, tab_h);
        for (idx, meta) in sb::YOURS_FEATURES.iter().enumerate() {
            let active = idx == yours.active_idx;
            let track_w = (tab_w - 12.0).max(40.0);
            let mut tab = sized(tab_w, tab_h);
            if active {
                let bw = brush_w(meta.compact_title, 15.5);
                let (mk, mpad) = marker_swipe(bw + 6.0, 5.0, 670 + idx as i64, 0.0, scale);
                let (prog_el, prog_pad) = marker_swipe_reveal(track_w, 2.5, 670 + idx as i64, yours.progress.max(0.05), scale);
                tab = tab
                    .child(at(mk, 0.0, 12.0 - mpad))
                    .child(at(t(meta.compact_title, brush_px(15.5, scale), hue::I12), 2.0, -1.0))
                    .child(at(pen_rule(671 + idx as i64, track_w, over(hue::I12, 0.16, ink::PAPER), 1.0), 0.0, tab_h - 3.0))
                    .child(at(prog_el, 0.0, tab_h - 4.0 - prog_pad));
            } else {
                tab = tab
                    .child(at(t(meta.compact_title, martian(10.5, 450), hue::I10), 2.0, 2.0))
                    .child(at(pen_rule(671 + idx as i64, track_w, over(hue::I12, 0.16, ink::PAPER), 1.0), 0.0, tab_h - 2.0));
            }
            tabs = tabs.child(at(
                clickable(tab, &format!("yours-tab-{idx}"), Act::PickYoursFeature(idx)),
                idx as f32 * tab_w,
                0.0,
            ));
        }

        let y_stage = y_tabs + tab_h + 4.0;
        let stage_h = 136.0;
        let (green_img, gw, gh) = crate::setup_proof::green_yours_stage_img(col_w, stage_h, 643, scale);
        let win_x = 8.0;
        let win_y = 8.0;
        let win_w = (col_w - 16.0).max(260.0);
        let win_h = stage_h - 16.0;
        let (win_shell, sw_tot, sh_tot, sw_px, sw_py) =
            crate::setup_proof::iris_settings_window_img(win_w, win_h, false, scale);

        let page_w = win_w - 22.0;
        let page_h = win_h - 12.0;
        let page_host = yours_settings_transition_host(state, page_w, page_h, true, &yours, scale, rest);

        let framed = sized(col_w, stage_h)
            .child(at(printed(gw, gh, &green_img), 0.0, 0.0))
            .child(at(printed(sw_tot, sh_tot, &win_shell), win_x - sw_px, win_y - sw_py))
            .child(at(page_host, win_x + 11.0, win_y + 6.0));

        body = body
            .child(at(enter_wrap(tabs, story.studio_cols[0]), col_x, y_tabs))
            .child(at(enter_wrap(framed, story.studio_cols[1]), col_x, y_stage));

        let content_bottom = y_stage + stage_h;
        return ActOutput {
            body,
            body_h: (content_bottom + 8.0).max(body_min_h),
            content_bottom_in_body: content_bottom,
            keep_outs,
            headline_reserve,
            plate_overlay: Some(plate_over),
            front_overlay: None,
        };
    }

    // Desktop (`960 / 1440 / 1920`): `MAKE IT ✻ YOURS` framed Iris Settings showcase —
    // Left stacked `MAKE IT / ✻ YOURS` + 4 clickable chapters with printed pink marker progress;
    // Right torn-green riso poster sheet with `"Inside Settings ⤵"` + authentic miniature Iris Settings!
    let y_show = y_rule + 8.0;
    let rail_w = 240.0;
    let stage_x = col_x + rail_w + 32.0;
    let stage_w = (col_w - rail_w - 32.0).max(400.0);
    let stage_h = 220.0;

    // Left column: stacked `MAKE IT / ✻ YOURS` + 4 clean clickable chapters with printed pink track.
    let (sh_el, sh_h) = riso_stacked_headline("MAKE IT", "YOURS", 24.0, sb::HeadlineSample::REST, scale);
    let mut left_col = sized(rail_w, stage_h).child(at(sh_el, 0.0, 0.0));
    let mut ry = sh_h + 8.0;
    let track_w = rail_w - 14.0;
    for (idx, meta) in sb::YOURS_FEATURES.iter().enumerate() {
        let active = idx == yours.active_idx;
        let row_h = if active { 40.0 } else { 28.0 };
        let mut row = sized(rail_w, row_h);
        if active {
            let bw = brush_w(meta.rail_title, 19.0);
            let (mk, mpad) = marker_swipe(bw + 6.0, 5.0, 675 + idx as i64, 0.0, scale);
            let (prog_el, prog_pad) = marker_swipe_reveal(track_w, 2.8, 678 + idx as i64, yours.progress.max(0.05), scale);
            row = row
                .child(at(mk, 0.0, 15.0 - mpad))
                .child(at(t(meta.rail_title, brush_px(19.0, scale), hue::I12), 2.0, -1.0))
                .child(at(t(meta.cue, caption(), hue::I11), 2.0, 21.0))
                .child(at(pen_rule(681 + idx as i64, track_w, over(hue::I12, 0.16, ink::PAPER), 1.0), 0.0, row_h - 3.0))
                .child(at(prog_el, 0.0, row_h - 4.0 - prog_pad));
        } else {
            row = row
                .child(at(t(meta.rail_title, martian(11.5, 450), hue::I10), 2.0, 5.0))
                .child(at(pen_rule(681 + idx as i64, track_w, over(hue::I12, 0.16, ink::PAPER), 1.0), 0.0, row_h - 3.0));
        }
        left_col = left_col.child(at(
            clickable(row, &format!("yours-rail-{idx}"), Act::PickYoursFeature(idx)),
            0.0,
            ry,
        ));
        ry += row_h + 3.0;
    }
    if !rest {
        let ctrl_lbl = if yours.playing { "Pause" } else { "Auto" };
        let ctrl_w = mono_w(ctrl_lbl, 10.0, 0.0);
        let ctrl = sized(ctrl_w + 4.0, 16.0)
            .child(at(t(ctrl_lbl, martian(10.0, 450), hue::I10), 0.0, 0.0))
            .child(at(pen_rule(689, ctrl_w, over(hue::I10, 0.45, ink::PAPER), 1.0), 0.0, 13.0));
        left_col = left_col.child(at(clickable(ctrl, "yours-tour-toggle", Act::ToggleYoursTour), 2.0, (ry + 2.0).min(stage_h - 16.0)));
    }

    // Right column: Hand-torn green botanical riso poster sheet + `"Inside Settings ⤵"` + authentic Iris Settings miniature!
    let (green_img, gw, gh) = crate::setup_proof::green_yours_stage_img(stage_w, stage_h, 643, scale);
    let win_x = 16.0;
    let win_y = 30.0;
    let win_w = (stage_w - win_x * 2.0).max(340.0);
    let win_h = stage_h - win_y - 12.0;
    let (win_shell, sw_tot, sh_tot, sw_px, sw_py) =
        crate::setup_proof::iris_settings_window_img(win_w, win_h, crate::keys::is_mac(), scale);

    // Paper-white `Caveat Brush` callout on the torn green top margin: `"Inside Settings ⤵"`
    let note_txt = "Inside Settings";
    let note_sz = 17.5;
    let note_w = brush_w(note_txt, note_sz);
    let note_arrow = drawn(
        24.0,
        16.0,
        pen::hand_arrow(pen::ArrowCurl::DownRight, 24.0, 16.0),
        Some(1.45),
        col(ink::PAPER),
    );

    // Miniature Iris Settings window interior: real sidebar order (`Shortcuts`, `Tones`, `Words`,
    // `Apps`), real `penWash` (`hue::I4`), real vertical pen rule, and real miniature pages!
    let side_w = 122.0;
    let (mini_logo, _, _) = letters::iris_logo(13.0, scale);
    let mut win_inner = sized(win_w, win_h)
        .child(at(mini_logo, 12.0, 23.0))
        .child(at(
            vertical_pen_rule(651, win_h - 24.0, over(hue::I12, 0.22, (250, 247, 244))),
            side_w - 1.0,
            12.0,
        ));

    // Real Settings rail order (`Shortcuts` → `Tones` → `Words` → `Apps`), mapped to `YOURS_FEATURES` indices.
    const SIDE_ROWS: [(usize, crate::icons::Icon); 4] = [
        (3, crate::icons::Icon::Shortcuts),
        (0, crate::icons::Icon::Tones),
        (1, crate::icons::Icon::Words),
        (2, crate::icons::Icon::Apps),
    ];
    for (row_i, &(feat_idx, icon)) in SIDE_ROWS.iter().enumerate() {
        let meta = &sb::YOURS_FEATURES[feat_idx];
        let active = feat_idx == yours.active_idx;
        let sy = 56.0 + row_i as f32 * 26.0;
        let ic = icon.image_at(15.0, scale);
        let mut srow = sized(side_w - 16.0, 23.0);
        if active {
            srow = srow.child(at(
                hand_fill(660 + row_i as i64, 0.45, side_w - 16.0, 23.0, col(hue::I4)),
                0.0,
                0.0,
            ));
        }
        srow = srow
            .child(at(printed(15.0, 15.0, &ic), 7.0, 4.0))
            .child(at(
                t(meta.rail_title, martian(10.0, if active { 600 } else { 430 }), if active { hue::I12 } else { hue::I10 }),
                27.0,
                5.5,
            ));
        win_inner = win_inner.child(at(
            clickable(srow, &format!("yours-side-{feat_idx}"), Act::PickYoursFeature(feat_idx)),
            8.0,
            sy,
        ));
    }

    let page_x = side_w + 14.0;
    let page_w = (win_w - page_x - 14.0).max(200.0);
    let page_h = win_h - 16.0;
    let page_host = yours_settings_transition_host(state, page_w, page_h, false, &yours, scale, rest);
    win_inner = win_inner.child(at(page_host, page_x, 8.0));

    let framed = sized(stage_w, stage_h)
        .child(at(printed(gw, gh, &green_img), 0.0, 0.0))
        .child(at(t(note_txt, brush_px(note_sz, scale), ink::PAPER), 20.0, 5.0))
        .child(at(note_arrow, 20.0 + note_w + 5.0, 13.0))
        .child(at(printed(sw_tot, sh_tot, &win_shell), win_x - sw_px, win_y - sw_py))
        .child(at(win_inner, win_x, win_y));

    body = body
        .child(at(enter_wrap(left_col, story.studio_cols[0]), col_x, y_show))
        .child(at(enter_wrap(framed, story.studio_cols[1]), stage_x, y_show));

    let content_bottom = y_show + stage_h;
    ActOutput {
        body,
        body_h: (content_bottom + 12.0).max(body_min_h),
        content_bottom_in_body: content_bottom,
        keep_outs,
        headline_reserve,
        plate_overlay: Some(plate_over),
        front_overlay: None,
    }
}

/// Hosts the sequenced exit (`0–135ms`) → enter (`140ms+`) transition between miniature Iris
/// Settings showcase pages with zero ghost-text collision.
fn yours_settings_transition_host(
    state: &SetupState,
    w: f32,
    h: f32,
    compact: bool,
    yours: &sb::YoursFrame,
    scale: f32,
    rest: bool,
) -> Div {
    let mut wrap = sized(w, h).overflow_hidden();
    if let Some(prev) = yours.prev_idx
        && yours.exit.opacity > 0.01
    {
        let settled_out = sb::YoursFrame {
            items: [sb::EnterSample::REST; 5],
            demo_tone_swipe: 10.0,
            shield_draw: 1.0,
            quiet_demo_stamp: 1.0,
            key_press: [0.0; 3],
            ..*yours
        };
        let out_el = yours_settings_page(state, prev, w, h, compact, &settled_out, scale, true);
        wrap = wrap.child(at(enter_wrap(out_el, yours.exit), 0.0, 0.0));
    }
    if yours.enter.opacity > 0.01 {
        let in_el = yours_settings_page(state, yours.active_idx, w, h, compact, yours, scale, rest);
        wrap = wrap.child(at(enter_wrap(in_el, yours.enter), 0.0, 0.0));
    }
    wrap
}

/// Real installed app icon (`appicon::of_app`) or faded riso `Icon::Apps` fallback, matching
/// Settings › Apps (`pages/apps.rs`) identically.
fn mini_app_icon_rgba(bundle: &str, side_px: u32) -> Vec<u8> {
    #[cfg(target_os = "macos")]
    if let Some(rgba) = crate::appicon::path_of(bundle).and_then(|p| crate::appicon::of_app(&p, side_px)) {
        return rgba;
    }
    #[cfg(not(target_os = "macos"))]
    let _ = bundle;
    let mut rgba = crate::pages::apps::faded_apps_icon(side_px);
    for a in rgba.iter_mut().skip(3).step_by(4) {
        *a = (*a as f32 * 0.55).round() as u8;
    }
    rgba
}

/// Authentic miniature Iris Settings pages inside `MAKE IT ✻ YOURS`:
/// `0 = Tones`, `1 = Words`, `2 = Apps`, `3 = Shortcuts`. Every control and label matches the real
/// Settings page (`pages/tones.rs`, `pages/words.rs`, `pages/apps.rs`, `pages/shortcuts.rs`).
fn yours_settings_page(
    state: &SetupState,
    idx: usize,
    w: f32,
    h: f32,
    compact: bool,
    yours: &sb::YoursFrame,
    scale: f32,
    rest: bool,
) -> Div {
    let mut page = sized(w, h);
    let rule_col = over(hue::I12, 0.22, (250, 247, 244));
    let head_rule_col = over(hue::I12, 0.72, (250, 247, 244));
    let section_hdr = |folio: &str, title: &str, seed: i64| -> Div {
        sized(w, 22.0)
            .child(at(t(folio, martian(9.5, 450), ink::PINK_TEXT), 0.0, 5.0))
            .child(at(t(title, brush_px(15.5, scale), hue::I12), 18.0, 0.0))
            .child(at(pen_rule(seed, w, head_rule_col, 1.1), 0.0, 20.5))
    };

    match idx {
        // 01: TONES — Mirrors real Settings › Tones (`pages/tones.rs`): numbered tone table with
        // real `InkLabel` names, descriptions, and `TactileCheckbox`es + `03 Your style` pink tick.
        0 => {
            let y0 = if compact {
                0.0
            } else {
                page = page.child(at(section_hdr("01", "Tones", 691), 0.0, 0.0));
                25.0
            };

            let built = crate::tones::built_in();
            let rows: [(&str, &str, &str, f32); 4] = [
                ("1", "Fix", "Corrects mistakes, keeps your words", 0.6),
                ("2", &built[0].label, "Clear and direct, like a colleague", 1.0),
                ("3", &built[1].label, "Warm and easygoing", 1.0),
                ("4", &built[2].label, "Cuts filler and repetition", 1.0),
            ];
            let active_ti = yours.demo_tone_idx.min(rows.len() - 1);
            let row_h = if compact { 23.0 } else { 24.0 };
            for (ti, &(key_num, name, desc, chk_a)) in rows.iter().enumerate() {
                let ry = y0 + ti as f32 * row_h;
                let active = ti == active_ti;
                let (lbl, _) = ink_label(name, 8.8, scale);
                let chk = with_zoom(zoom() * 0.74, || crate::controls::checkbox(true, chk_a, name, scale, None));
                let mut r = sized(w, row_h);
                if active {
                    let wash_a = if rest { 1.0 } else { curve::ease_out(yours.demo_tone_swipe / 0.22) as f32 };
                    r = r.child(at(
                        div().opacity(wash_a).child(hand_fill(692 + ti as i64, 0.35, w, row_h - 1.0, col(hue::I3))),
                        0.0,
                        0.0,
                    ));
                }
                let desc_x = 114.0;
                let desc_w = (w - desc_x - 24.0).max(40.0);
                let mut desc_el = styled(martian(8.8, 430), hue::I10).w(z(desc_w)).truncate().child(desc.to_string());
                if active {
                    desc_el = styled(martian(8.8, 450), hue::I11).w(z(desc_w)).truncate().child(desc.to_string());
                }
                r = r
                    .child(at(t(key_num, martian(8.8, 450), hue::I10), 4.0, 6.0))
                    .child(at(lbl, 18.0, 3.5))
                    .child(at(desc_el, desc_x, 6.0))
                    .child(at(chk, w - 18.0, 5.0));
                if ti < rows.len() - 1 {
                    r = r.child(at(pen_rule(696 + ti as i64, w, rule_col, 0.9), 0.0, row_h - 1.0));
                }
                page = page.child(at(
                    enter_wrap(clickable(r, &format!("yours-tone-{ti}"), Act::PickYoursTone(ti)), yours.items[ti]),
                    0.0,
                    ry,
                ));
            }

            if !compact {
                let style_y = y0 + rows.len() as f32 * row_h + 7.0;
                let tick = drawn(11.0, 9.0, pen::hand_tick(11.0, 9.0), Some(1.7), col(ink::PINK_TEXT));
                let rule_line = sized(w, 18.0)
                    .child(at(tick, 2.0, 4.5))
                    .child(at(t("Keep my lowercase, never \"kindly\"", martian(9.3, 450), hue::I11), 19.0, 3.0));
                page = page.child(at(enter_wrap(rule_line, yours.items[4]), 0.0, style_y));
            }
        }

        // 02: WORDS — Mirrors real Settings › Words (`pages/words.rs`): `Never change` well + plain
        // list with quiet `Remove` actions (no fake categories) + `Always protected` note.
        1 => {
            let mut y = if compact {
                2.0
            } else {
                page = page.child(at(section_hdr("01", "Never change", 701), 0.0, 0.0));
                27.0
            };

            if !compact {
                let (add_btn, raw_add_w) = crate::controls::button(
                    &crate::controls::Button::primary("Add").compact().enabled(false).id("yours-words-add"),
                    scale,
                    crate::interact::act(|_, _| {}),
                );
                let add_w = (raw_add_w * 0.80).ceil();
                let well_w = (w - add_w - 6.0).max(120.0);
                let field_row = sized(w, 24.0)
                    .child(at(hand_fill(702, 0.35, well_w, 22.0, col(I3)), 0.0, 1.0))
                    .child(at(t("Add a word or phrase", martian(9.2, 430), hue::I9), 8.0, 6.0))
                    .child(at(with_zoom(zoom() * 0.80, || add_btn), well_w + 6.0, 1.5));
                page = page.child(at(enter_wrap(field_row, yours.items[0]), 0.0, y));
                y += 28.0;
            }

            const SAMPLE_WORDS: [&str; 3] = ["Northwind", "Kubernetes", "ACME-2041"];
            let row_h = if compact { 22.0 } else { 23.0 };
            let rem_w = mono_w("Remove", 9.0, 0.0);
            for (i, &word) in SAMPLE_WORDS.iter().enumerate() {
                let ry = y + i as f32 * row_h;
                let row = sized(w, row_h)
                    .child(at(t(word, martian(10.5, 500), hue::I12), 2.0, 4.0))
                    .child(at(t("Remove", martian(9.0, 450), hue::I10), w - rem_w - 4.0, 5.0))
                    .child(at(pen_rule(704 + i as i64, w, rule_col, 0.9), 0.0, row_h - 1.0));
                page = page.child(at(enter_wrap(row, yours.items[(i + 1).min(4)]), 0.0, ry));
            }

            // Mirrors real Section `02 Always protected` (`pages/words.rs:61`), using a printed
            // pink marker swipe (never a flat 2px solid rectangle).
            let prot_y = y + SAMPLE_WORDS.len() as f32 * row_h + if compact { 6.0 } else { 9.0 };
            let lead = "Always protected";
            let lw = brush_w(lead, 13.5);
            let (mk, mpad) = marker_swipe_reveal(lw + 4.0, 4.5, 709, if rest { 1.0 } else { yours.shield_draw }, scale);
            let mut prot = sized(w, 32.0)
                .child(at(mk, 0.0, 10.5 - mpad))
                .child(at(t(lead, brush_px(13.5, scale), hue::I12), 2.0, 0.0));
            let detail = "@mentions, #channels, links, email and `code`";
            if compact {
                prot = prot.child(at(t(detail, martian(8.8, 430), hue::I10), lw + 12.0, 3.0));
            } else {
                prot = prot.child(at(t(detail, martian(8.8, 430), hue::I10), 2.0, 18.0));
            }
            page = page.child(at(enter_wrap(prot, yours.items[4]), 0.0, prot_y));
        }

        // 03: APPS — Mirrors real Settings › Apps (`pages/apps.rs`):
        // `01 Turned off in` (tilted app icons under ink `BrushCross` + app name in `InkLabel`)
        // + `02 Start in a tone` (rows with real Oat Press `Dropdown` showing `Friendly` / `Professional`).
        2 => {
            let built = crate::tones::built_in();
            let pro_label = built[0].label.as_str(); // "Professional" (never "Formal"!)
            let friendly_label = built[1].label.as_str(); // "Friendly"

            let off_tile = |i: usize, bundle: &str, name: &str, tile_w: f32, icon_s: f32| -> Div {
                let seed = 610 + i as i64 * 11;
                let bounce = if i == 0 { yours.quiet_demo_stamp } else { 1.0 };
                let side_px = (icon_s * scale).round() as u32;
                let plate = Plate { w: icon_s, h: icon_s, scale };
                let icon_img = riso::cached(format!("setup-yours-app-{bundle}-{side_px}"), &plate, || {
                    mini_app_icon_rgba(bundle, side_px)
                });
                let x_s = (icon_s * 1.15 * bounce).round().max(4.0);
                let x_plate = Plate { w: icon_s * 1.15, h: icon_s * 1.15, scale };
                let x_img = riso::cached(format!("setup-yours-x-{seed}-{}", icon_s as i32), &x_plate, || {
                    crate::toast::dry_brush_x_rgba(ink::INK, seed, 0.12, 0.0, &x_plate, Transform::identity())
                });
                let (lbl, lw) = ink_label(name, 8.2, scale);
                let box_s = icon_s + 6.0;
                let icon_el = sized(box_s, box_s)
                    .child(at(printed(icon_s, icon_s, &icon_img), 3.0, 3.0))
                    .child(at(printed(x_s, x_s, &x_img), (box_s - x_s) * 0.5, (box_s - x_s) * 0.5));
                sized(tile_w, box_s + 22.0)
                    .child(at(icon_el, (tile_w - box_s) * 0.5, 0.0))
                    .child(at(lbl, (tile_w - lw).max(0.0) * 0.5, box_s + 4.0))
            };

            let app_tone_row = |app_name: &str, tone_name: &str, rw: f32| -> Div {
                let dd_w = 162.0;
                let dd_h = 28.0;
                let dd_k = 0.72;
                let dd = with_zoom(zoom() * dd_k, || {
                    crate::controls::oat_dropdown_face(tone_name, None, dd_w, dd_h, 0.0, 0.0, false, 0.0, true, scale)
                });
                sized(rw, 22.0)
                    .child(at(t(app_name, martian(10.0, 500), hue::I12), 2.0, 4.0))
                    .child(at(dd, (rw - dd_w * dd_k).max(60.0), 1.0))
            };

            if compact {
                let left_w = (w * 0.50).floor();
                let right_x = left_w + 14.0;
                let right_w = (w - right_x).max(120.0);
                let t1 = off_tile(0, "com.1password.1password", "1Password", left_w * 0.5, 32.0);
                let t2 = off_tile(1, "com.apple.keychainaccess", "Keychain", left_w * 0.5, 32.0);
                let r1 = app_tone_row("Slack", friendly_label, right_w);
                let r2 = app_tone_row("Mail", pro_label, right_w);
                page = page
                    .child(at(t("Turned off in", brush_px(13.5, scale), hue::I12), 0.0, 2.0))
                    .child(at(enter_wrap(t1, yours.items[0]), 0.0, 24.0))
                    .child(at(enter_wrap(t2, yours.items[1]), left_w * 0.5, 24.0))
                    .child(at(vertical_pen_rule(619, h - 10.0, rule_col), left_w + 5.0, 4.0))
                    .child(at(t("Start in a tone", brush_px(13.5, scale), hue::I12), right_x, 2.0))
                    .child(at(enter_wrap(r1, yours.items[2]), right_x, 28.0))
                    .child(at(pen_rule(620, right_w, rule_col, 0.9), right_x, 54.0))
                    .child(at(enter_wrap(r2, yours.items[3]), right_x, 60.0));
            } else {
                page = page.child(at(section_hdr("01", "Turned off in", 611), 0.0, 0.0));
                let tile_w = (w / 3.0).floor();
                let t1 = off_tile(0, "com.1password.1password", "1Password", tile_w, 34.0);
                let t2 = off_tile(1, "com.apple.keychainaccess", "Keychain", tile_w, 34.0);
                let t3 = off_tile(2, "com.apple.Passwords", "Passwords", tile_w, 34.0);
                page = page
                    .child(at(enter_wrap(t1, yours.items[0]), 0.0, 25.0))
                    .child(at(enter_wrap(t2, yours.items[1]), tile_w, 25.0))
                    .child(at(enter_wrap(t3, yours.items[2]), tile_w * 2.0, 25.0))
                    .child(at(pen_rule(612, w, rule_col, 0.9), 0.0, 92.0))
                    .child(at(t("02", martian(9.0, 450), ink::PINK_TEXT), 0.0, 99.0))
                    .child(at(t("Start in a tone", brush_px(13.5, scale), hue::I12), 18.0, 95.0))
                    .child(at(enter_wrap(app_tone_row("Slack", friendly_label, w), yours.items[3]), 0.0, 113.0))
                    .child(at(enter_wrap(app_tone_row("Mail", pro_label, w), yours.items[4]), 0.0, 137.0));
            }
        }

        // 04: SHORTCUTS — Mirrors real Settings › Shortcuts (`pages/shortcuts.rs`): taped paper
        // scraps wearing Iris's single canonical `crate::keycap::trigger_row_fit` (`Face::Chosen`)
        // and the user's real triggers!
        _ => {
            let y0 = if compact {
                0.0
            } else {
                page = page.child(at(section_hdr("01", "Shortcuts", 710), 0.0, 0.0));
                26.0
            };

            let gap = 14.0;
            let cw = ((w - gap) * 0.5).floor();
            let ch = if compact { 86.0 } else { 102.0 };
            let key_y = if compact { 20.0 } else { 26.0 };
            let open_t = open_trigger(state);
            let quick_t = quick_trigger(state).unwrap_or_else(crate::keys::quick_fix_default_trigger);
            let inner_max_w = (cw - 20.0).max(80.0);

            // Card 1: Open Iris — real `keycap::trigger_row_fit` (pink `Face::Chosen`, animated sink!)
            let tape1 = tape_strip(68.0, 17.0, 710, Some("open iris"), scale);
            let (open_keys, open_kw) = crate::keycap::trigger_row_fit(
                open_t,
                0,
                inner_max_w,
                crate::keycap::Face::Chosen,
                &yours.key_press,
                scale,
            );
            let desc1 = "Checks the box you're typing in.";
            let card1 = sized(cw, ch)
                .child(at(hand_fill(717, 0.35, cw, ch, col(ink::PAPER)), 0.0, 0.0))
                .child(at(hand_outline(718, 0.35, 0.0, cw, ch, over(hue::I12, 0.45, (250, 247, 244)), 1.0), 0.0, 0.0))
                .child(at(tape1, 10.0, -8.0))
                .child(at(open_keys, ((cw - open_kw) * 0.5).max(10.0), key_y))
                .child(at(
                    styled(martian(8.4, 430), hue::I10).w(z(cw - 20.0)).truncate().child(desc1),
                    10.0,
                    ch - 21.0,
                ));

            // Card 2: Quick Fix — real `keycap::trigger_row_fit` (`Face::Chosen`, side-labelled + `×2`!)
            let tape2 = tape_strip(68.0, 17.0, 720, Some("quick fix"), scale);
            let (quick_keys, quick_kw) = crate::keycap::trigger_row_fit(
                quick_t,
                1,
                inner_max_w,
                crate::keycap::Face::Chosen,
                &[],
                scale,
            );
            let desc2 = "Fixes straight away, no panel.";
            let card2 = sized(cw, ch)
                .child(at(hand_fill(727, 0.35, cw, ch, col(ink::PAPER)), 0.0, 0.0))
                .child(at(hand_outline(728, 0.35, 0.0, cw, ch, over(hue::I12, 0.45, (250, 247, 244)), 1.0), 0.0, 0.0))
                .child(at(tape2, 10.0, -8.0))
                .child(at(quick_keys, ((cw - quick_kw) * 0.5).max(10.0), key_y))
                .child(at(
                    styled(martian(8.4, 430), hue::I10).w(z(cw - 20.0)).truncate().child(desc2),
                    10.0,
                    ch - 21.0,
                ));

            let cy = y0 + if compact { 12.0 } else { 14.0 };
            page = page
                .child(at(enter_wrap(card1, yours.items[0]), 0.0, cy))
                .child(at(enter_wrap(card2, yours.items[1]), cw + gap, cy));
        }
    }

    page
}

// MARK: - Act 3: Try It Once (Quiet plate + ONE watching rig bud perched right beside the practice box!)

#[allow(clippy::too_many_arguments)]
fn act_try(
    p: &Progress,
    state: &SetupState,
    win_w: f32,
    col_x: f32,
    col_w: f32,
    plate_h: f32,
    desk_h: f32,
    time: f64,
    scale: f32,
    compact: bool,
    rest: bool,
) -> ActOutput {
    let act_elapsed = state.live.as_ref().map_or(10.0, |l| l.act_elapsed);
    let story = sb::try_act(act_elapsed, (time - GARDEN_T).max(0.0), rest);
    let body_min_h = (desk_h - plate_h).max(290.0);
    let (rhead, rhead_h) = running_head(p, col_w, compact, scale);
    let y_head = if compact { 8.0 + rhead_h + 8.0 } else { 16.0 + rhead_h + 16.0 };

    let open_t = open_trigger(state);
    let (headline_el, headline_h) = riso_inline_headline("TRY", "IT ONCE", if compact { 24.0 } else { 36.0 }, story.headline, scale);

    let mut body = sized(win_w, body_min_h)
        .child(at(rhead, col_x, if compact { 8.0 } else { 16.0 }))
        .child(at(headline_el, col_x, y_head));

    let bud_gutter = if compact { 0.0 } else { 62.0 };
    let box_x = col_x + bud_gutter;
    let box_w = (col_w - bud_gutter).max(260.0);
    let (pbox, pbox_h) = practice_box(box_w, state.live.as_ref().and_then(|l| l.practice.as_ref()), story.note_bob_y, scale);

    let y_box;
    if state.shortcut_taken {
        let (prob, prob_h) = problem_line("another app took these keys", scale);
        let shown = spoken_trigger(open_t);
        let (msg, msg_h) = body_para(
            &format!("{shown} is in use by another app, so it can't open Iris. Pick other keys, then come back."),
            hue::I11,
            col_w,
            true,
        );
        let (btn, _) = primary("Change shortcut", None, Act::ChangeShortcut, scale);
        let y_p = y_head + headline_h + 10.0;
        body = body
            .child(at(prob, col_x, y_p))
            .child(at(msg, col_x, y_p + prob_h + 6.0))
            .child(at(btn, col_x, y_p + prob_h + msg_h + 12.0));
        y_box = y_p + prob_h + msg_h + 54.0;
    } else {
        let open_before = match open_t {
            crate::store::Trigger::Keys(_) => "Click in the box and press",
            crate::store::Trigger::TapTwice(_) => "Click in the box and tap",
            crate::store::Trigger::Hold(_) => "Click in the box and hold",
        };
        let (k1, k1_h) = trigger_line(open_before, open_t, false, col_w, 0, scale);
        body = body.child(at(k1, col_x, y_head + headline_h + if compact { 6.0 } else { 10.0 }));
        y_box = y_head + headline_h + if compact { 6.0 + k1_h + 6.0 } else { 10.0 + k1_h + 14.0 };
    }

    body = body.child(at(enter_wrap(pbox, story.practice_box), box_x, y_box));

    // THE ONE LIVING FLOWER: Iris's rig bud sprouts right beside the practice box's bottom-left corner,
    // gazing toward the text box — teaching the real product gesture!
    let mut keep_outs = Vec::new();
    if !compact {
        let rig_size = 76.0;
        let k = rig_size / 92.0;
        let rw = (rig::CANVAS.0 as f32 * k).round();
        let rh = (rig::CANVAS.1 as f32 * k).round();
        let foot_x = col_x + 26.0;
        let foot_y = y_box + pbox_h - 6.0;
        let bx = foot_x - rig::BASE.0 as f32 * k;
        let by = foot_y - rig::BASE.1 as f32 * k;
        keep_outs.push(crate::setup_proof::KeepOut::new(bx, plate_h + by, rw, rh));
        if let Some(bud_age) = story.bud_arrived_age {
            let clock = RigClock {
                now: time,
                arrived: Some(time - bud_age),
                bloomed: None,
                wilted: None,
                full: false,
                replaced: true,
                bloom_open: None,
            };
            let gaze = if rest { (0.35, 0.1) } else { state.live.as_ref().map_or((0.35, 0.1), |l| l.gaze) };
            let bud_img = if rest {
                let plate = Plate { w: rw, h: rh, scale };
                let (pw, ph) = plate.px();
                riso::cached("setup-try-bud".to_string(), &plate, || {
                    rig::draw_rig_gazed_at(&clock, (0.35, 0.1), None, rig_size, scale, pw, ph)
                })
            } else {
                // Cache live TryIt rig frames at 24 Hz during arrival or 8 Hz boil once settled.
                type TryRigKey = (i32, i32, i32, u32, i64);
                thread_local! {
                    static LAST_TRY: RefCell<Option<(TryRigKey, Img)>> = const { RefCell::new(None) };
                }
                let age_q = if bud_age < 1.5 { (bud_age * 24.0).floor() as i32 } else { 10_000 };
                let boil = ((time * 8.0).floor() as i64).min(8016);
                let key: TryRigKey = (
                    age_q,
                    (gaze.0 * 100.0).round() as i32,
                    (gaze.1 * 100.0).round() as i32,
                    scale.to_bits(),
                    boil,
                );
                LAST_TRY.with(|slot| {
                    if let Some((prev, img)) = slot.borrow().as_ref()
                        && *prev == key
                    {
                        return img.clone();
                    }
                    let (pw, ph, rgba) = rig::draw_rig_gazed(&clock, gaze, None, rig_size, scale);
                    let img = riso::frame_image(pw, ph, rgba);
                    *slot.borrow_mut() = Some((key, img.clone()));
                    img
                })
            };
            body = body.child(at(printed(rw, rh, &bud_img), bx, by));
        }
    }

    let mut y_after = y_box + pbox_h + if compact { 8.0 } else { 16.0 };
    if !state.shortcut_taken {
        let mut hints = Stack::new(box_w, if compact { 6.0 } else { 10.0 });
        hints.push(tab_return_hint_line(box_w, scale));
        if let Some(quick_t) = quick_trigger(state) {
            hints.push(trigger_line("Quick Fix:", quick_t, true, box_w, 1, scale));
        }
        let (hints_el, hints_h) = hints.done();
        body = body.child(at(enter_wrap(hints_el, story.hints), box_x, y_after));
        y_after += hints_h;
    }

    ActOutput {
        body,
        body_h: (y_after + 20.0).max(body_min_h),
        content_bottom_in_body: y_after,
        keep_outs,
        headline_reserve: None,
        plate_overlay: None,
        front_overlay: None,
    }
}

/// The live practice box (`Role::TextInput`, `aria_label("Practice text")`).
/// Sized tall enough for the whole sample and its fixed version with zero scrollbar strip.
fn practice_box(w: f32, field: Option<&crate::text_field::Field>, note_bob_y: f32, scale: f32) -> (Div, f32) {
    let inset = 14.0 + 5.0;
    let tw = (w - 2.0 * inset).max(120.0);
    let advance = 12.5 * MONO_ADVANCE;
    let count_lines = |s: &str| -> usize {
        s.split('\n').map(|para| wrap(para, advance, tw, false).len().max(1)).sum::<usize>().max(1)
    };
    let text = field.map(|f| f.text.as_str()).unwrap_or(PRACTICE);
    let lines = wrap(text, advance, tw, false);
    let line_count = count_lines(text).max(count_lines(PRACTICE)).max(count_lines(FIXED)).max(2) as f32;
    let text_h = (line_count - 1.0) * 20.0 + body().line;
    let h = (24.0 + text_h + 12.0).max(80.0);
    let mut b = sized(w, h)
        .child(at(hand_fill(85, 0.5, w, h, col(I3)), 0.0, 0.0))
        .child(at(hand_outline(86, 0.45, 0.0, w, h, col(hue::I12), 1.25), 0.0, 0.0));
    match field {
        Some(f) => {
            b = b.child(at(
                crate::text_field::area(f, "Practice text", tw, h - 24.0 + 2.5, body(), 20.0),
                inset,
                12.0 + 0.5 - 2.5,
            ));
            b = b.child(
                div().absolute().top_0().left_0().size_full().child(
                    gpui::canvas(|bounds, _, _| PRACTICE_BOUNDS.set(Some(bounds)), |_, _, _, _| {}).size_full(),
                ),
            );
        }
        None => {
            for (i, l) in lines.iter().enumerate() {
                b = b.child(at(t(l.clone(), body(), hue::I12), inset, 12.0 + 0.5 + i as f32 * 20.0));
            }
        }
    }
    let (note, nw, _) = hand_note("fix me", 20.0, 9, true, (26.0, 24.0), true, scale);
    b = b.child(at(note, (w - nw + 4.0).min(w - nw), -30.0 + note_bob_y));
    let b = labelled(b, "setup-practice".into(), Role::TextInput, "Practice text");
    (sized(w, 18.0 + h).child(at(b, 0.0, 18.0)), 18.0 + h)
}

// MARK: - Act 4: Done — One Taped Sheet + The Flock Circling the Menu Bar Flower

#[allow(clippy::too_many_arguments)]
fn act_done(
    state: &SetupState,
    sky: &sb::SkyFrame,
    iris_x: f32,
    win_w: f32,
    col_x: f32,
    col_w: f32,
    plate_h: f32,
    desk_h: f32,
    time: f64,
    scale: f32,
    compact: bool,
    rest: bool,
) -> ActOutput {
    let finale_t = if rest {
        10.0
    } else {
        state.live.as_ref().and_then(|l| l.finale_elapsed).unwrap_or(10.0)
    };
    let story = sb::finale(finale_t, rest);
    let gaze = if rest { (0.0, 0.0) } else { state.live.as_ref().map_or((0.0, 0.0), |l| l.gaze) };

    // Plate overlay: monumental `ALL ✻ SET` + full radiant Iris bloom (`bloom_open = 1.0`, +1.06 pride spring!).
    let mut plate_over = sized(win_w, plate_h + 60.0);
    let head_sz = if compact { 28.0 } else if plate_h >= 300.0 { 62.0 } else { 52.0 };
    let (all_set, head_h) = riso_inline_headline("ALL", "SET", head_sz, story.headline, scale);
    let head_y = if compact { 48.0 } else { (plate_h * 0.25).clamp(74.0, 104.0) };
    // Congratulate the one thing they just did (their first fix), then say what's next.
    let sub_str = if state.practice.is_some() && !compact {
        "You fixed your first sentence. Iris is ready whenever you write."
    } else {
        "Iris is ready whenever you write."
    };
    let sub_sz = if compact { 11.5 } else { 12.5 };
    let sub_y = head_y + head_h + if compact { 6.0 } else { 10.0 };
    // M4: Delete code-style `/03` folio; align subtitle cleanly under `ALL ✻ SET`.
    plate_over = plate_over
        .child(at(all_set, col_x, head_y))
        .child(at(
            div().opacity(story.headline.opacity).child(t(sub_str, martian(sub_sz, 450), hue::I12)),
            col_x + 2.0,
            sub_y,
        ));

    let sm = crate::star::headline_metrics(head_sz);
    let hl_w = mono_w("ALL", head_sz * 0.85, 0.0) + sm.gap * 2.0 + sm.width + mono_w("SET", head_sz * 0.85, 0.0);
    let hl_w = hl_w.max(mono_w(sub_str, sub_sz, 0.0) + 4.0);
    let headline_reserve = Some(setup_sky::Reserve::new(
        col_x - 8.0,
        head_y - 8.0,
        hl_w + 20.0,
        (sub_y + sub_sz * MONO_LINE - head_y) + 18.0,
    ));

    // Full radiant bloom (`bloom_open = 1.0`) with subtle 1.06 pride spring on Done!
    // Plant Iris's foot cleanly 7pt ABOVE the overlapping scraps' top edge (`plate_h - overlap - 7`)
    // so the entire stem, leaf, and soil stand visibly on the meadow grass (never clipped behind `ready to go`!).
    let overlap = if compact { 0.0 } else { 24.0 };
    let rig_size = (if compact { 90.0 } else { (plate_h * 0.44).clamp(120.0, 148.0) }) * sky.iris_pride_scale;
    let foot_y = if compact { plate_h - 3.0 } else { plate_h - overlap - 7.0 };
    let (flower_img, flower_x, flower_y, rw, rh) = plate_iris_rig(
        "done",
        sky.iris_open,
        rig_size,
        iris_x,
        foot_y,
        10.0,
        gaze,
        None,
        true,
        time,
        scale,
        rest,
    );
    let keep_outs = vec![crate::setup_proof::KeepOut::new(flower_x, flower_y, rw, rh)];
    plate_over = plate_over.child(at(printed(rw, rh, &flower_img), flower_x, flower_y));

    // The gust: Iris lets go of its own petals (scribbled like its menu bar flower), first in a
    // handful with the pride spring, then one at a time for as long as Done is open. They ride
    // the breeze left across the sky and fade before the headline and the paper.
    let gust = sb::GustStage {
        bloom: (flower_x + rw * 0.52, foot_y - rig_size * 0.56),
        ground_y: if compact { plate_h - 10.0 } else { plate_h - 24.0 - 22.0 },
        fade_x: col_x + hl_w + 24.0,
        words_bottom: sub_y + sub_sz * MONO_LINE + 14.0,
        fade_x_low: col_x + 120.0,
    };
    // Far petals first, near ones last, so depth reads.
    let mut petals = sb::gust_petals(finale_t, &gust, rest);
    let depth = |p: sb::FlockPlane| match p {
        sb::FlockPlane::Back => 0,
        sb::FlockPlane::Mid => 1,
        sb::FlockPlane::Front => 2,
    };
    petals.sort_by_key(|p| depth(p.plane));
    for p in petals {
        let (img, side) = setup_sky::scribble_petal_img(p.shape, p.rot_idx, p.plane, scale);
        let shown = side * p.size;
        // Tumbling petals narrow as they turn edge-on (a flip in the air), keeping their height.
        let shown_w = (shown * p.tumble).max(2.0);
        plate_over = plate_over.child(at(
            div().opacity(p.alpha).child(printed(shown_w, shown, &img)),
            setup_sky::snap_px(p.x - shown_w * 0.5, scale),
            setup_sky::snap_px(p.y - shown * 0.5, scale),
        ));
    }

    // One taped sheet over the plate's bottom edge (24pt on desktop/wide): where Iris lives (the
    // menu bar, with the flock circling its flower), the keys that open it, and one closing row —
    // Open at login on the left, Done on the right. Nothing here leaves setup for another window.
    let is_mac = crate::keys::is_mac();
    let sheet_w = if compact { col_w } else { col_w.min(900.0) };
    let pad = if compact { 14.0 } else { 22.0 };
    let open_t = open_trigger(state);
    let open_verb = match open_t {
        crate::store::Trigger::Keys(_) => "In any text box, press",
        crate::store::Trigger::TapTwice(_) => "In any text box, tap",
        crate::store::Trigger::Hold(_) => "In any text box, hold",
    };
    let login_on = state.live.as_ref().is_some_and(|l| l.launch_at_login);
    let sw = crate::controls::toggle(login_on, "Open at login", scale, on(Act::LaunchAtLogin));
    let (done_btn, done_w) = primary("Done", None, Act::Done, scale);
    let tip_text = if is_mac {
        "Click the flower in your menu bar anytime to check text or open Settings."
    } else {
        "Iris lives by the clock. Drag the flower out of the ^ tray to keep it in view."
    };
    let heading = if is_mac { "in your menu bar" } else { "by your clock" };
    let tape = if is_mac { "find me up here" } else { "find me here" };

    // Left: the Mac's menu bar (the flock circles its flower). Right (wide) or under it (compact):
    // the keys and the tip.
    let (bar_w, bar_x, bar_y, bar_h) = if compact {
        (sheet_w - pad * 2.0, pad, 16.0, 84.0)
    } else {
        ((sheet_w * 0.5 - pad - 10.0).round(), pad, 26.0, 128.0)
    };
    let (bar_scene, flower_in_scene) = menu_bar_scene(bar_w, bar_h, is_mac, story.ring_p, scale);
    let (sheet_h, closing_y, mut inner) = if compact {
        let keys_y = bar_y + bar_h + 12.0;
        let (kline, kline_h) = trigger_line("Same keys in any app:", open_t, true, sheet_w - pad * 2.0, 0, scale);
        let rule_y = keys_y + kline_h + 12.0;
        let closing_y = rule_y + 14.0;
        let h = closing_y + 38.0 + 14.0;
        let inner = sized(sheet_w, h)
            .child(at(bar_scene, bar_x, bar_y))
            .child(at(kline, pad, keys_y))
            .child(at(pen_rule(765, sheet_w - pad * 2.0, over(hue::I12, 0.14, ink::PAPER), 1.0), pad, rule_y));
        (h, closing_y, inner)
    } else {
        let right_x = (sheet_w * 0.56).round();
        let right_w = sheet_w - right_x - pad;
        let (kline, kline_h) = trigger_line(open_verb, open_t, true, right_w, 0, scale);
        let (tip_el, tip_h) = caption_para(tip_text, hue::I10, right_w, true);
        let tip_y = (50.0 + kline_h + 14.0).max(100.0);
        let rule_y = (bar_y + bar_h + 14.0).max(tip_y + tip_h + 16.0);
        let closing_y = rule_y + 16.0;
        let h = closing_y + 40.0 + 18.0;
        let inner = sized(sheet_w, h)
            .child(at(bar_scene, bar_x, bar_y))
            .child(at(t(heading, brush_px(21.0, scale), hue::I12), right_x, 22.0))
            .child(at(kline, right_x, 50.0))
            .child(at(tip_el, right_x, tip_y))
            .child(at(pen_rule(765, sheet_w - pad * 2.0, over(hue::I12, 0.14, ink::PAPER), 1.0), pad, rule_y));
        (h, closing_y, inner)
    };
    inner = inner
        .child(at(sw, pad, closing_y + 6.0))
        .child(at(t("Open at login", body(), hue::I11), pad + 60.0, closing_y + 11.0))
        .child(at(done_btn, sheet_w - pad - done_w, closing_y));
    let sheet = taped_scrap(sheet_w, sheet_h, 762, tape, scale, inner);
    // Where the flower sits inside the sheet (`taped_scrap` puts the card 8pt under its tape).
    let flower_in_sheet = (bar_x + flower_in_scene.0, 8.0 + bar_y + flower_in_scene.1);

    if compact {
        // DESIGN.md: Done in view when it opens. The flock flies inside the paper area here,
        // coming in from its edges and from under the plate.
        let y = 12.0;
        let content_bottom = y + sheet_h + 10.0;
        let total_body_h = (content_bottom + 26.0).max(desk_h - plate_h);
        let flower = (col_x + flower_in_sheet.0, y + flower_in_sheet.1);
        let stage = sb::FlockStage {
            w: win_w,
            h: total_body_h,
            iris: (iris_x, -24.0),
            flower,
            loop_k: 0.62,
        };
        let body = sized(win_w, total_body_h)
            .child(at(enter_wrap(sheet, story.sheet), col_x, y))
            .child(at(flock_overlay(&stage, &sb::FLOCK_COMPACT, finale_t, scale, rest), 0.0, 0.0));
        return ActOutput {
            body,
            body_h: total_body_h,
            content_bottom_in_body: content_bottom,
            keep_outs,
            headline_reserve,
            plate_overlay: Some(plate_over),
            front_overlay: None,
        };
    }

    let body_min_h = (desk_h - plate_h).max(sheet_h - overlap + 24.0);
    let body = sized(win_w, body_min_h);

    // Front overlay: the sheet over the Living Plate's bottom edge, then the flock over both.
    let sy = plate_h - overlap;
    let stage_h = plate_h + body_min_h;
    let stage = sb::FlockStage {
        w: win_w,
        h: stage_h,
        iris: (iris_x, plate_h),
        flower: (col_x + flower_in_sheet.0, sy + flower_in_sheet.1),
        loop_k: 1.0,
    };
    let all: Vec<usize> = (0..sb::FLOCK.len()).collect();
    let front = sized(win_w, stage_h)
        .child(at(enter_wrap(sheet, story.sheet), col_x, sy))
        .child(at(flock_overlay(&stage, &all, finale_t, scale, rest), 0.0, 0.0));

    let content_bottom = sheet_h - overlap + 10.0;
    ActOutput {
        body,
        body_h: (content_bottom + 26.0).max(body_min_h),
        content_bottom_in_body: content_bottom,
        keep_outs,
        headline_reserve,
        plate_overlay: Some(plate_over),
        front_overlay: Some(front),
    }
}

/// Where Iris lives, drawn so you know the place at a glance. On a Mac: the top-right corner of a
/// MacBook (the Allow step's MacBook, mirrored: `mac_menu_bar_stage_img`) with its notch, the menu
/// names left of it, and the status items right of it — Iris's flower beside Wi-Fi and the
/// battery, ringed in pink once the first butterfly arrives. On Windows: a pen-drawn taskbar tray.
/// Returns the picture and the flower's centre inside it (the flock circles that point).
/// Ink on the Done MacBook's dark menu bar.
const BAR_INK: Rgb8 = (250, 247, 243);

fn menu_bar_scene(w: f32, h: f32, is_mac: bool, ring_p: f32, scale: f32) -> (Div, (f32, f32)) {
    let mark = crate::menubar::mark_img(scale);
    let ring = |cx: f32, cy: f32| -> Option<Div> {
        (ring_p > 0.05).then(|| {
            div()
                .opacity(ring_p)
                .child(crate::pages::model::ring(772, 34.0, 32.0, 17.0, 16.0, scale))
        })
        .map(|r| sized(34.0, 32.0).child(at(r, 0.0, 0.0)))
        .map(|r| sized(w, h).child(at(r, cx - 17.0, cy - 16.0)))
    };
    if !is_mac {
        let mark_x = w - 42.0;
        let bar = sized(w, 34.0)
            .child(at(hand_fill(770, 0.35, w, 34.0, col((34, 30, 30))), 0.0, 0.0))
            .child(at(hand_outline(771, 0.4, 0.0, w, 34.0, col(hue::I12), 1.2), 0.0, 0.0))
            .child(at(t("^", martian(10.5, 560), BAR_INK), 14.0, 10.0))
            .child(at(hand_outline(773, 0.2, 0.0, 14.0, 8.0, col(BAR_INK), 1.0), w - 21.0, 13.0))
            .child(at(printed(18.0, 18.0, &mark), mark_x, 8.0));
        let flower = (mark_x + 9.0, 12.0 + 17.0);
        let mut scene = sized(w, h).child(at(bar, 0.0, 12.0));
        if let Some(r) = ring(flower.0, flower.1) {
            scene = scene.child(at(r, 0.0, 0.0));
        }
        return (scene, flower);
    }

    let (stage, sw, sh, screen_r, sy, bar_h) = crate::setup_proof::mac_menu_bar_stage_img(w, h, 771, scale);
    let mut scene = sized(w, h).child(at(printed(sw, sh, &stage), 0.0, 0.0));
    let text_y = sy + (bar_h - 9.0 * MONO_LINE) * 0.5;
    // Menu names, left of the notch (the notch sits 40% across the screen).
    let notch_l = screen_r * 0.40 - 32.0;
    let mut mx = 12.0;
    for (i, item) in ["Finder", "File", "Edit", "View", "Go", "Window"].into_iter().enumerate() {
        let iw = mono_w(item, 8.8, 0.0);
        if mx + iw > notch_l - 8.0 {
            break;
        }
        let (weight, alpha) = if i == 0 { (660, 1.0) } else { (430, 0.86) };
        scene = scene.child(at(div().opacity(alpha).child(t(item, martian(8.8, weight), BAR_INK)), mx, text_y));
        mx += iw + 13.0;
    }
    // Status items, right of the notch: battery, Wi-Fi, then Iris's flower (white on the dark bar,
    // as people see it).
    let ink_c = col(BAR_INK);
    let mid = sy + bar_h * 0.5;
    let bat_x = screen_r - 30.0;
    scene = scene
        .child(at(hand_outline(773, 0.2, 1.5, 17.0, 8.5, ink_c, 1.0), bat_x, mid - 4.25))
        .child(at(sized(1.6, 3.5).bg(ink_c), bat_x + 17.6, mid - 1.75))
        .child(at(hand_fill(774, 0.1, 11.0, 4.5, col(BAR_INK)), bat_x + 2.5, mid - 2.25));
    let mut wifi = Pen::new();
    wifi.m(1.5, 6.5);
    wifi.q(7.0, 1.0, 12.5, 6.5);
    wifi.m(4.0, 9.0);
    wifi.q(7.0, 6.2, 10.0, 9.0);
    wifi.m(6.4, 11.4);
    wifi.q(7.0, 10.8, 7.6, 11.4);
    scene = scene.child(at(drawn(14.0, 13.0, wifi, Some(1.2), ink_c), screen_r - 56.0, mid - 6.5));
    let flower = (screen_r - 80.0, mid);
    scene = scene.child(at(printed(16.0, 16.0, &mark), flower.0 - 8.0, flower.1 - 8.0));
    if let Some(r) = ring(flower.0, flower.1) {
        scene = scene.child(at(r, 0.0, 0.0));
    }
    (scene, flower)
}

/// The Done flock (`sb::FLOCK`): each butterfly at its own depth, drawn back to front (and, within
/// a depth, far side of its loop first), so the front ones pass over everything and the back ones
/// sit behind the sharp ones. Decoration: no ids, no hit areas, so clicks go to the sheet under it.
fn flock_overlay(stage: &sb::FlockStage, which: &[usize], finale_t: f64, scale: f32, rest: bool) -> Div {
    let mut poses: Vec<(usize, sb::FlockPose)> = which.iter().map(|&i| (i, sb::flock_pose(i, stage, finale_t, rest))).collect();
    poses.sort_by(|a, b| {
        sb::FLOCK[a.0]
            .plane
            .cmp(&sb::FLOCK[b.0].plane)
            .then(a.1.depth_scale.partial_cmp(&b.1.depth_scale).unwrap_or(std::cmp::Ordering::Equal))
    });
    let mut layer = sized(stage.w, stage.h);
    for (i, pose) in poses {
        let spec = &sb::FLOCK[i];
        let (img, side) = setup_sky::flock_fly_img(spec.species, spec.plane, spec.size, pose.heading_idx, pose.flap_idx, scale);
        let shown = side * pose.depth_scale;
        let alpha = match spec.plane {
            sb::FlockPlane::Back => 0.80,
            sb::FlockPlane::Mid => 1.0,
            sb::FlockPlane::Front => 0.78,
        };
        layer = layer.child(at(
            div().opacity(alpha).child(printed(shown, shown, &img)),
            setup_sky::snap_px(pose.x - shown * 0.5, scale),
            setup_sky::snap_px(pose.y - shown * 0.5, scale),
        ));
    }
    layer
}

// MARK: - Shared Paper Scrap, Bubbles, Typography, Controls & Primitives

fn tape_strip(w: f32, h: f32, seed: i64, label: Option<&str>, scale: f32) -> Div {
    let mut d = sized(w, h)
        .child(at(hand_printed(seed, 0.4, w, h, hue::TAPE, seed + 5, scale), 0.0, 0.0));
    if let Some(words) = label {
        let bh = brush_line_h(13.0, scale);
        d = d.child(at(t(words, brush_px(13.0, scale), hue::I12), 8.0, (h - bh) / 2.0));
    }
    d
}

/// Taped paper scrap overlapping the Living Plate's bottom edge (no plastic shadow — pure printed paper & ink!).
fn taped_scrap(w: f32, h: f32, seed: i64, tape_label: &str, scale: f32, inner: Div) -> Div {
    let tape_w = (brush_w(tape_label, 13.0) + 20.0).max(68.0);
    let card = sized(w, h)
        .bg(col(ink::PAPER))
        .child(at(inner, 0.0, 0.0))
        .child(at(hand_outline(seed, 0.55, 0.0, w, h, col(hue::I12), 1.3), 0.0, 0.0));
    sized(w, h + 10.0)
        .child(at(card, 0.0, 8.0))
        .child(at(tape_strip(tape_w, 17.0, seed + 17, Some(tape_label), scale), 14.0, 0.0))
}

fn vertical_pen_rule(seed: i64, h: f32, c: gpui::Rgba) -> Div {
    let mut p = Pen::new();
    let steps = ((h / 24.0).ceil() as usize).max(4);
    p.m(1.5, 0.0);
    for i in 1..=steps {
        let fy = i as f32 / steps as f32;
        let x = 1.5 + ((fy * 19.0 + seed as f32).sin() * 0.55);
        p.l(x, h * fy);
    }
    sized(3.0, h).child(at(drawn(3.0, h, p, Some(1.0), c), 0.0, 0.0))
}

/// Applies a storyboard `EnterSample` (opacity + vertical rise) without layout side-effects.
fn enter_wrap(e: impl IntoElement, s: sb::EnterSample) -> Div {
    let d = div().opacity(s.opacity).child(e);
    if s.dy.abs() > 0.05 { d.mt(z(s.dy)) } else { d }
}

/// Two-line stair-indented display headline (`LET IRIS` / `✻ IN`) with optional 2-drum Risograph
/// registration snap (pink echo settles `(+4.5pt, +2.0pt) → 0pt` onto espresso ink, star included!).
fn riso_stacked_headline(top: &str, bottom: &str, sz: f32, snap: sb::HeadlineSample, scale: f32) -> (AnyElement, f32) {
    let up_top = top.to_uppercase();
    let up_bot = bottom.to_uppercase();
    let (t_el, tw) = display_col(&up_top, sz, hue::I12, scale);
    let (b_el, bw) = display_col(&up_bot, sz, hue::I12, scale);
    let (st_ink, sm) = crate::star::headline(sz, hue::I12, scale);
    let stair = sz * 0.65;
    let step = sz * 1.14;
    let total_w = tw.max(stair + sm.width + sm.gap + bw);
    let total_h = step + line_box(sz, MONO_LINE);
    let mut e = sized(total_w + 8.0, total_h + 12.0);
    if snap.reg_alpha > 0.01 {
        let (pt, _) = display_col(&up_top, sz, ink::PINK, scale);
        let (pb, _) = display_col(&up_bot, sz, ink::PINK, scale);
        let (st_pink, _) = crate::star::headline(sz, ink::PINK, scale);
        e = e
            .child(at(div().opacity(snap.reg_alpha).child(pt), snap.reg_dx, snap.dy + snap.reg_dy))
            .child(at(div().opacity(snap.reg_alpha).child(st_pink), stair + snap.reg_dx, step + sm.top + snap.dy + snap.reg_dy))
            .child(at(div().opacity(snap.reg_alpha).child(pb), stair + sm.width + sm.gap + snap.reg_dx, step + snap.dy + snap.reg_dy));
    }
    e = e
        .child(at(div().opacity(snap.opacity).child(t_el), 0.0, snap.dy))
        .child(at(div().opacity(snap.opacity).child(st_ink), stair, step + sm.top + snap.dy))
        .child(at(div().opacity(snap.opacity).child(b_el), stair + sm.width + sm.gap, step + snap.dy));
    let label = format!("{top} {bottom}");
    (labelled(e, format!("setup-headline-{label}"), Role::Heading, label), total_h)
}

/// Single-line display headline `FIRST ✻ SECOND` with optional 2-drum Risograph registration snap.
fn riso_inline_headline(left: &str, right: &str, sz: f32, snap: sb::HeadlineSample, scale: f32) -> (AnyElement, f32) {
    let up_l = left.to_uppercase();
    let up_r = right.to_uppercase();
    let lh = line_box(sz, MONO_LINE);
    let (l_el, lw) = display_col(&up_l, sz, hue::I12, scale);
    let (st_ink, sm) = crate::star::headline(sz, hue::I12, scale);
    let (r_el, rw) = display_col(&up_r, sz, hue::I12, scale);
    let total_w = lw + sm.gap + sm.width + sm.gap + rw;
    let mut e = sized(total_w + 8.0, lh + 10.0);
    if snap.reg_alpha > 0.01 {
        let (pl, _) = display_col(&up_l, sz, ink::PINK, scale);
        let (pr, _) = display_col(&up_r, sz, ink::PINK, scale);
        let (st_pink, _) = crate::star::headline(sz, ink::PINK, scale);
        e = e
            .child(at(div().opacity(snap.reg_alpha).child(pl), snap.reg_dx, snap.dy + snap.reg_dy))
            .child(at(div().opacity(snap.reg_alpha).child(st_pink), lw + sm.gap + snap.reg_dx, sm.top + snap.dy + snap.reg_dy))
            .child(at(div().opacity(snap.reg_alpha).child(pr), lw + sm.gap + sm.width + sm.gap + snap.reg_dx, snap.dy + snap.reg_dy));
    }
    e = e
        .child(at(div().opacity(snap.opacity).child(l_el), 0.0, snap.dy))
        .child(at(div().opacity(snap.opacity).child(st_ink), lw + sm.gap, sm.top + snap.dy))
        .child(at(div().opacity(snap.opacity).child(r_el), lw + sm.gap + sm.width + sm.gap, snap.dy));
    let label = format!("{left} {right}");
    (labelled(e, format!("setup-headline-{label}"), Role::Heading, label), lh)
}

/// Single display line with optional 2-drum Risograph registration snap (used by Welcome hero lines).
fn riso_display(s: &str, sz: f32, snap: sb::HeadlineSample, scale: f32) -> (Div, f32) {
    let (ink_el, w) = display_col(s, sz, hue::I12, scale);
    let lh = line_box(sz, MONO_LINE);
    let mut d = sized(w + 8.0, lh + 10.0);
    if snap.reg_alpha > 0.01 {
        let (pink_el, _) = display_col(s, sz, ink::PINK, scale);
        d = d.child(at(div().opacity(snap.reg_alpha).child(pink_el), snap.reg_dx, snap.dy + snap.reg_dy));
    }
    d = d.child(at(div().opacity(snap.opacity).child(ink_el), 0.0, snap.dy));
    (d, w)
}

fn display_col(s: &str, size: f32, color: Rgb8, scale: f32) -> (Div, f32) {
    martian_line(s, size, 400.0, 75.0, 0.0, size * MONO_LINE, color, scale)
}

/// Formats a shortcut trigger in plain spoken words for prose ("Control + Option + G"), never raw glyphs.
fn spoken_trigger(t: crate::store::Trigger) -> String {
    match t {
        crate::store::Trigger::Keys(k) => crate::keys::caps(k)
            .into_iter()
            .map(|c| match c.as_str() {
                "⌃" => "Control".to_string(),
                "⌥" => "Option".to_string(),
                "⇧" => "Shift".to_string(),
                "⌘" => "Command".to_string(),
                other => other.to_string(),
            })
            .collect::<Vec<_>>()
            .join(" + "),
        crate::store::Trigger::TapTwice(k) => format!("{} twice", crate::keys::single_key_side_word(k)),
        crate::store::Trigger::Hold(k) => format!("Hold {}", crate::keys::single_key_side_word(k)),
    }
}

fn brush_line_h(size: f32, scale: f32) -> f32 {
    (size * BRUSH_LINE * scale - 0.01).ceil() / scale
}

fn brush_px(size: f32, scale: f32) -> Ts {
    brush(size).line(brush_line_h(size, scale))
}

fn wrap(s: &str, advance: f32, w: f32, company: bool) -> Vec<String> {
    let fits = |n: usize| n as f32 * advance <= w + 0.01;
    let mut lines: Vec<Vec<&str>> = vec![];
    for word in s.split(' ') {
        match lines.last_mut() {
            Some(l) if fits(l.iter().map(|x| x.chars().count() + 1).sum::<usize>() + word.chars().count()) => l.push(word),
            _ => lines.push(vec![word]),
        }
    }
    let n = lines.len();
    if company && n >= 2 && lines[n - 1].len() == 1 && lines[n - 2].len() > 2 {
        let moved = lines[n - 2].pop().unwrap();
        lines[n - 1].insert(0, moved);
    }
    lines.iter().map(|l| l.join(" ")).collect()
}

const BODY_PITCH: f32 = 16.0;
const CAPTION_PITCH: f32 = 13.5;

fn para(s: &str, style: Ts, c: Rgb8, w: f32, pitch: f32, company: bool) -> (Div, f32) {
    let lines = wrap(s, style.size * MONO_ADVANCE + style.tracking, w, company);
    let n = lines.len() as f32;
    let h = (n - 1.0) * pitch + style.line;
    let mut p = sized(w, h);
    for (i, l) in lines.into_iter().enumerate() {
        p = p.child(at(t(l, style, c), 0.0, i as f32 * pitch));
    }
    (p, h)
}

fn body_para(s: &str, c: Rgb8, w: f32, company: bool) -> (Div, f32) {
    para(s, body(), c, w, BODY_PITCH, company)
}

fn caption_para(s: &str, c: Rgb8, w: f32, company: bool) -> (Div, f32) {
    para(s, caption(), c, w, CAPTION_PITCH, company)
}

fn labelled(e: Div, id: String, role: Role, label: impl Into<gpui::SharedString>) -> AnyElement {
    e.id(gpui::SharedString::from(id)).role(role).aria_label(label).into_any_element()
}

struct Stack {
    e: Div,
    h: f32,
    gap: f32,
    first: bool,
}

impl Stack {
    fn new(w: f32, gap: f32) -> Stack {
        Stack { e: sized(w, 0.0), h: 0.0, gap, first: true }
    }
    fn push(&mut self, (child, h): (impl IntoElement, f32)) {
        if !self.first {
            self.h += self.gap;
        }
        self.first = false;
        let e = std::mem::replace(&mut self.e, div());
        self.e = e.child(at(child, 0.0, self.h));
        self.h += h;
    }
    fn done(self) -> (Div, f32) {
        let h = self.h;
        (self.e.h(z(h)), h)
    }
}

fn primary(title: &str, icon: Option<&'static str>, a: Act, scale: f32) -> (AnyElement, f32) {
    let mut b = crate::controls::Button::primary(title).id(format!("setup-{title}"));
    if let Some(i) = icon {
        b = b.icon(i);
    }
    crate::controls::button(&b, scale, on(a))
}

fn secondary_button(title: &str, h: f32, a: Act, id: &str, scale: f32) -> (AnyElement, f32) {
    let mut b = crate::controls::Button::secondary(title).id(format!("setup-{id}"));
    if h < 30.0 {
        b = b.compact();
    }
    crate::controls::button(&b, scale, on(a))
}

/// Editorial handwritten `Caveat Brush` margin note paired with the single authoritative
/// `pen::hand_arrow` component (barbs computed mathematically from the curve's arrival tangent),
/// matching `iris.imabhishek.fyi`'s modern editorial callouts (`click a tone to try it`, `Inside Settings`).
fn hand_note_curl_styled(
    word: &str,
    size: f32,
    _seed: i64,
    curl: pen::ArrowCurl,
    reach: (f32, f32),
    on_tinted_bg: bool,
    scale: f32,
) -> (Div, f32, f32) {
    let brush_sz = (size * 1.24).clamp(18.0, 23.5);
    let ww = brush_w(word, brush_sz) + 2.0;
    let wh = brush_line_h(brush_sz, scale);
    let gap = 5.0;
    let w = ww + gap + reach.0;
    let h = wh.max(reach.1);
    let ink_rgb = if on_tinted_bg { ink::PINK_TEXT } else { hue::I12 };
    let arrow = drawn(reach.0, reach.1, pen::hand_arrow(curl, reach.0, reach.1), Some(1.6), col(ink_rgb));
    let ay = match curl {
        pen::ArrowCurl::DownLeft | pen::ArrowCurl::DownRight => (h - reach.1) / 2.0 + reach.1 * 0.38,
        pen::ArrowCurl::UpLeft | pen::ArrowCurl::UpRight => (h - reach.1) / 2.0 - reach.1 * 0.30,
        pen::ArrowCurl::Left | pen::ArrowCurl::Right => (h - reach.1) / 2.0 + 1.0,
    };
    let word_el = t(word, brush_px(brush_sz, scale), ink_rgb);
    let wy = (h - wh) / 2.0;
    let arrow_on_left = matches!(
        curl,
        pen::ArrowCurl::Left | pen::ArrowCurl::DownLeft | pen::ArrowCurl::UpLeft
    );
    let e = if arrow_on_left {
        sized(w, h).child(at(arrow, 0.0, ay)).child(at(word_el, reach.0 + gap, wy))
    } else {
        sized(w, h).child(at(word_el, 0.0, wy)).child(at(arrow, ww + gap, ay))
    };
    (e, w, h)
}

fn hand_note_curl(word: &str, size: f32, seed: i64, curl: pen::ArrowCurl, reach: (f32, f32), scale: f32) -> (Div, f32, f32) {
    hand_note_curl_styled(word, size, seed, curl, reach, false, scale)
}

fn hand_note(word: &str, size: f32, seed: i64, down: bool, reach: (f32, f32), flipped: bool, scale: f32) -> (Div, f32, f32) {
    let curl = match (down, flipped) {
        (true, true) => pen::ArrowCurl::DownLeft,
        (true, false) => pen::ArrowCurl::DownRight,
        (false, true) => pen::ArrowCurl::Left,
        (false, false) => pen::ArrowCurl::Right,
    };
    hand_note_curl(word, size, seed, curl, reach, scale)
}

fn problem_line(words: &str, scale: f32) -> (AnyElement, f32) {
    let lh = brush_line_h(22.0, scale);
    let qh = brush_line_h(19.0, scale);
    let qw = brush_w("?", 19.0);
    let mark = sized(22.0, 22.0)
        .child(at(t("?", brush_px(19.0, scale), hue::RED_TEXT), (22.0 - qw) / 2.0, (22.0 - qh) / 2.0))
        .child(at(crate::toast::brush_ring(ink::RED, 9, 22.0, 22.0, 1.0, scale), 0.0, 0.0));
    let h = lh.max(22.0);
    let e = sized(0.0, h)
        .child(at(mark, 0.0, (h - 22.0) / 2.0))
        .child(at(t(words, brush_px(22.0, scale), hue::RED_TEXT), 30.0, (h - lh) / 2.0));
    (labelled(e, format!("setup-problem-{words}"), Role::Label, words.to_string()), h)
}

fn numbered_steps(items: &[&str], w: f32) -> (Div, f32) {
    let mut s = Stack::new(w, 3.0);
    let num_w = mono_w("01", 11.0, 0.0);
    for (i, item) in items.iter().enumerate() {
        let tw = w - num_w - 8.0;
        let (words, h) = caption_para(item, hue::I11, tw, true);
        let n = t(format!("{:02}", i + 1), caption(), ink::PINK_TEXT);
        let row = sized(w, h).child(at(n, 0.0, 0.0)).child(at(words, num_w + 8.0, 0.0));
        s.push((row, h));
    }
    s.done()
}

/// Renders a plain instruction label + Iris's single canonical `keycap::trigger_row_fit`
/// (`Keys`, `TapTwice` with side + `×2`, or `Hold` with side + `hold_arc`), wrapping cleanly
/// onto two lines whenever the chord would overflow `w`.
fn trigger_line(
    before: &str,
    trigger: crate::store::Trigger,
    meta: bool,
    w: f32,
    seed: i64,
    scale: f32,
) -> (Div, f32) {
    let (style, size, ink_c) = if meta { (caption(), 11.0, hue::I10) } else { (body(), 12.5, hue::I11) };
    let lh = size * MONO_LINE;
    let bw = mono_w(before, size, 0.0);
    let raw_kw = crate::keycap::trigger_row_width(trigger);
    let spoken = crate::keys::spoken_trigger(trigger);
    let wrap_keys = |el: Div, kw: f32| {
        labelled(
            sized(kw, 32.0).child(at(el, 0.0, 0.0)),
            format!("setup-keys-{seed}-{spoken}"),
            Role::Group,
            spoken.clone(),
        )
    };
    if bw + 8.0 + raw_kw <= w + 0.01 {
        let (keys_el, kw) = crate::keycap::trigger_row_fit(trigger, seed, (w - bw - 8.0).max(40.0), crate::keycap::Face::Rest, &[], scale);
        let h = 32.0f32.max(lh);
        let e = sized(bw + 8.0 + kw, h)
            .child(at(t(before, style, ink_c), 0.0, (h - lh) / 2.0))
            .child(at(wrap_keys(keys_el, kw), bw + 8.0, (h - 32.0) / 2.0));
        (e, h)
    } else {
        let (words, wh) = para(before, style, ink_c, w, if meta { CAPTION_PITCH } else { BODY_PITCH }, true);
        let (keys_el, kw) = crate::keycap::trigger_row_fit(trigger, seed, w, crate::keycap::Face::Rest, &[], scale);
        let h = wh + 6.0 + 32.0;
        let e = sized(w, h)
            .child(at(words, 0.0, 0.0))
            .child(at(wrap_keys(keys_el, kw), 0.0, wh + 6.0));
        (e, h)
    }
}

/// `[⇥ tab] tries each tone. Press [↩ return] to replace it.` — real labeled keycaps for both keys
/// (never plain-text "Tab" beside a drawn Return cap).
fn tab_return_hint_line(w: f32, scale: f32) -> (Div, f32) {
    use crate::keycap::{Face, labeled, labeled_w};
    let (tab_sym, tab_word) = if crate::keys::is_mac() { (Some("⇥"), "tab") } else { (None, "Tab") };
    let (ret_sym, ret_word) = if crate::keys::is_mac() { (Some("↩"), "return") } else { (None, "Enter") };
    let tab_w = labeled_w(tab_word, tab_sym);
    let ret_w = labeled_w(ret_word, ret_sym);
    let mid = "tries each tone. Press";
    let end = "to replace it.";
    let lh = 12.5 * MONO_LINE;
    let mid_w = mono_w(mid, 12.5, 0.0);
    let end_w = mono_w(end, 12.5, 0.0);
    let one = tab_w + 8.0 + mid_w + 8.0 + ret_w + 8.0 + end_w;
    let tab_cap = labeled(tab_word, tab_sym, str_seed(tab_word, 7), Face::Rest, scale);
    let ret_cap = labeled(ret_word, ret_sym, str_seed(ret_word, 7), Face::Rest, scale);
    if one <= w + 0.01 {
        let h = 32.0f32.max(lh);
        let y_txt = (h - lh) / 2.0;
        let mut x = 0.0;
        let e = sized(one, h)
            .child(at(tab_cap, x, 0.0))
            .child(at(t(mid, body(), hue::I11), { x += tab_w + 8.0; x }, y_txt))
            .child(at(ret_cap, { x += mid_w + 8.0; x }, 0.0))
            .child(at(t(end, body(), hue::I11), { x += ret_w + 8.0; x }, y_txt));
        (e, h)
    } else {
        let line1_txt = "tries each tone.";
        let line2_pre = "Press";
        let y_txt = (32.0 - lh) / 2.0;
        let pre_w = mono_w(line2_pre, 12.5, 0.0);
        let h = 32.0 + 6.0 + 32.0;
        let e = sized(w, h)
            .child(at(tab_cap, 0.0, 0.0))
            .child(at(t(line1_txt, body(), hue::I11), tab_w + 8.0, y_txt))
            .child(at(t(line2_pre, body(), hue::I11), 0.0, 38.0 + y_txt))
            .child(at(ret_cap, pre_w + 8.0, 38.0))
            .child(at(t(end, body(), hue::I11), pre_w + 8.0 + ret_w + 8.0, 38.0 + y_txt));
        (e, h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{KeyCombo, Trigger};

    #[test]
    fn canonical_states_cover_all_stations() {
        let all = states();
        assert_eq!(all.len(), 13);
        let station_for = |id: &str| {
            let st = all.iter().find(|s| s.id == id).expect(id);
            station_of(st)
        };
        assert_eq!(station_for("0-hello"), Station::Hello);
        assert_eq!(station_for("1-allow"), Station::Allow);
        assert_eq!(station_for("1-allow-stuck"), Station::Allow);
        assert_eq!(station_for("1-allow-returning"), Station::Allow);
        assert_eq!(station_for("2-model"), Station::Model);
        assert_eq!(station_for("2-downloading"), Station::Downloading);
        assert_eq!(station_for("2-loading"), Station::Downloading);
        assert_eq!(station_for("2-no-room"), Station::Model);
        assert_eq!(station_for("2-offline"), Station::Model);
        assert_eq!(station_for("2-returning"), Station::Model);
        assert_eq!(station_for("3-try"), Station::TryIt);
        assert_eq!(station_for("3-try-shortcut-taken"), Station::TryIt);
        assert_eq!(station_for("done"), Station::Done);
    }

    #[test]
    fn live_hello_only_shows_for_brand_new_users() {
        let base_live = Live {
            chosen: 0,
            recommended: 0,
            on_disk: [false; 3],
            model_sizes: [(0, 0); 3],
            open_trigger: Trigger::Keys(KeyCombo::OPEN),
            quick_trigger: None,
            launch_at_login: false,
            practice: None,
            intro_done: false,
            allow_just_granted: false,
            grant_elapsed: None,
            gaze: (0.0, 0.0),
            burst_elapsed: None,
            plate_h: None,
            act_elapsed: 0.0,
            demo_tone: 0,
            demo_elapsed: 0.0,
            hovered_model: None,
            model_pick_elapsed: 10.0,
            finale_elapsed: None,
            yours_elapsed: 0.0,
            yours_manual: None,
            yours_tone: None,
            rest_pose: false,
            prev_sky_station: None,
            hover_start_cta: false,
            hover_cta_elapsed: 10.0,
            session_max_open: 0.0,
            light_mode: false,
        };
        let fresh = SetupState {
            id: "live",
            facts: if crate::keys::is_mac() { Facts::new(false, false) } else { Facts::new(true, false) },
            shortcut_taken: false,
            practice: None,
            live: Some(base_live.clone()),
        };
        assert_eq!(station_of(&fresh), Station::Hello);

        let returning = SetupState {
            id: "live",
            facts: if crate::keys::is_mac() {
                Facts { finished_before: true, ..Facts::new(false, true) }
            } else {
                Facts { finished_before: true, ..Facts::new(true, false) }
            },
            shortcut_taken: false,
            practice: None,
            live: Some(base_live.clone()),
        };
        assert_eq!(station_of(&returning), if crate::keys::is_mac() { Station::Allow } else { Station::Model });

        let granted_beat = SetupState {
            id: "live",
            facts: Facts::new(true, false),
            shortcut_taken: false,
            practice: None,
            live: Some(Live { intro_done: true, allow_just_granted: true, ..base_live }),
        };
        assert_eq!(station_of(&granted_beat), if crate::keys::is_mac() { Station::Allow } else { Station::Model });
    }
}
