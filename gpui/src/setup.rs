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

use gpui::{
    AnyElement, Div, InteractiveElement, IntoElement, MouseButton, ParentElement, Role,
    StatefulInteractiveElement, Styled, div,
};
use skrifa::{FontRef, MetadataProvider};
use skrifa::prelude::{LocationRef, Size};
use tiny_skia::{FillRule, Mask, Paint, PathBuilder, Pixmap, Stroke, Transform};

use crate::garden::{self, Stage};
use crate::letters;
use crate::parts::*;
use crate::pen::{self, Pen};
use crate::raster::Sheet;
use crate::rig::{self, RigClock, curve};
use crate::riso::{self, Img, Plate, Rgb8, col, hue, ink, over, str_seed};
use crate::settings_kit::{dry_brush_x_rgba, ink_label, martian_line};
use crate::setup_storyboard as sb;
use crate::store::{AppRef, Placement};

/// Default setup desk content size (plus `settings::TITLE_BAR` = 28pt on top → `960 × 628`).
pub const WIDTH: f32 = 960.0;
pub const HEIGHT: f32 = 600.0;
pub const MIN_WIDTH: f32 = 580.0;
pub const MIN_HEIGHT: f32 = 440.0;

/// Riso inks & warm wells (`DESIGN.md`).
const SKY: Rgb8 = (120, 162, 220);
const TAN: Rgb8 = (195, 156, 122);
const I3: Rgb8 = hue::I3;

/// Deterministic rest moment for snapshots, `--setup-preview`, and Reduce Motion.
pub const GARDEN_T: f64 = 1000.0;

// MARK: - The rules (IrisCore `SetupProgress`, `SetupWords`, `ModelFailure`, `ProblemNote`)

/// Why getting the model failed (`ModelFailure`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Failure {
    NoRoom { needed: &'static str, free: &'static str },
    Offline,
    NotDownloaded,
    Other,
}

impl Failure {
    /// What to do, after a lead that already says what happened.
    pub fn next_step(self) -> String {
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
            Failure::Other => {
                "Something got in the way. Try again in a moment; it picks up where it stopped.".into()
            }
        }
    }

    /// `ProblemNote(failure).lead`: the short brush lead.
    pub fn lead(self) -> &'static str {
        match self {
            Failure::NotDownloaded => "i need my model first",
            Failure::NoRoom { .. } => "no room for my model",
            Failure::Offline => "no internet",
            Failure::Other => "couldn't get the model",
        }
    }
}

/// What the chosen model is doing.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Activity {
    None,
    Downloading(f64),
    Loading,
    Ready,
    Failed(Failure),
}

/// What setup reads from the Mac.
#[derive(Clone, Copy, Debug)]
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
#[derive(Clone, Copy, Debug)]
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

    /// A way to leave unfinished only on a stuck step.
    #[allow(dead_code)]
    pub fn offers_set_up_later(&self) -> bool {
        self.current().is_some_and(|c| self.status(c) == Status::Stuck)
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
    /// Seconds since each Make-It-Yours app was stamped (spring stamp animation).
    pub stamped_elapsed: [Option<f64>; 5],
    /// Live animated placement transition progress (`0.0 = above`, `1.0 = below`).
    pub placement_pos: f32,
    /// Seconds since Act 4 (Done) entered (staggered scrap rise + butterfly flight onto mark).
    pub finale_elapsed: Option<f64>,
    /// Live Make-It-Yours settings values.
    pub excluded_apps: Vec<AppRef>,
    pub glossary: Vec<String>,
    pub placement: Placement,
    pub word_field: Option<crate::text_field::Field>,
    /// True when Reduce Motion or driven snapshot mode pins everything to rest pose.
    pub rest_pose: bool,
}

/// What a button or interactive tile in the live setup window asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    FinishIntro,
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
    ToggleQuietApp(&'static str, &'static str, usize),
    AddKeptWord,
    RemoveKeptWord(String),
    SetPlacement(Placement),
    ChangeShortcut,
    OpenSettings,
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
        s("2-no-room", Facts { activity: Activity::Failed(Failure::NoRoom { needed: "6.2 GB", free: "3.1 GB" }), ..f(true, false) }),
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
pub fn scene(id: &str, scale: f32) -> Option<Div> {
    let state = states().into_iter().find(|s| s.id == id)?;
    Some(window(&state, crate::settings::asked_height(), scale))
}

// MARK: - Models & Triggers

struct Model {
    id: &'static str,
    name: &'static str,
    #[allow(dead_code)]
    best_for: &'static str,
    model_bytes: f64,
    download_bytes: f64,
}

const MODELS: [Model; 3] = [
    Model { id: "best", name: "Best quality", best_for: "16 GB+ Macs", model_bytes: 4.58e9, download_bytes: 4.78e9 },
    Model { id: "fast", name: "Fast", best_for: "8 GB Macs", model_bytes: 1.08e9, download_bytes: 1.08e9 },
    Model { id: "tiny", name: "Tiny", best_for: "Lightest memory", model_bytes: 4.44e8, download_bytes: 4.44e8 },
];

const WINDOWS_MODELS: [Model; 3] = [
    Model { id: "best", name: "Best quality", best_for: "16 GB+ PCs", model_bytes: 4.58e9, download_bytes: 4.58e9 },
    Model { id: "fast", name: "Fast", best_for: "8 GB+ PCs", model_bytes: 1.25e9, download_bytes: 1.25e9 },
    Model { id: "tiny", name: "Tiny", best_for: "4 GB PCs", model_bytes: 5.05e8, download_bytes: 5.05e8 },
];

fn models() -> &'static [Model; 3] {
    if crate::keys::is_mac() { &MODELS } else { &WINDOWS_MODELS }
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

impl Model {
    fn figure_and_unit(&self) -> (String, &'static str) {
        if self.download_bytes < 1e9 {
            (format!("{:.0}", self.download_bytes / 1e6), "MB")
        } else {
            (format!("{:.1}", self.download_bytes / 1e9), "GB")
        }
    }

    fn download_size(&self) -> String {
        let (v, u) = self.figure_and_unit();
        format!("{v} {u}")
    }

    fn downloaded(&self, f: f64) -> String {
        if self.download_bytes < 1e9 {
            format!("{:.0} of {:.0} MB", self.model_bytes * f / 1e6, self.download_bytes / 1e6)
        } else {
            format!("{:.1} of {:.1} GB", self.model_bytes * f / 1e9, self.download_bytes / 1e9)
        }
    }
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

fn trigger_labeled_keys(t: crate::store::Trigger) -> Vec<(Option<String>, String)> {
    crate::app::shortcut_caps(t).into_iter().map(crate::keys::labelled).collect()
}

fn key_refs(v: &[(Option<String>, String)]) -> Vec<(Option<&str>, &str)> {
    v.iter().map(|(s, w)| (s.as_deref(), w.as_str())).collect()
}

fn return_key() -> Vec<(Option<&'static str>, &'static str)> {
    if crate::keys::is_mac() { vec![(Some("↩"), "return")] } else { vec![(None, "Enter")] }
}

/// Plain-words side caption after keycaps (never repeating "twice" next to two caps or printing `^`).
fn keycap_side_caption(t: crate::store::Trigger) -> Option<String> {
    match t {
        crate::store::Trigger::Keys(_) => None,
        crate::store::Trigger::TapTwice(k) => k.side().map(|side| format!("{side} side")),
        crate::store::Trigger::Hold(k) => Some(match k.side() {
            Some(side) => format!("hold, {side} side"),
            None => "hold".into(),
        }),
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
    let p = Progress(state.facts);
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

/// Builds a deterministic scrubbed `Live` state at `at` seconds into an act's Interface Craft storyboard
/// (used by `--scene setup-story-<id> --at <seconds>` to inspect any storyboard beat frame-by-frame).
#[allow(dead_code)]
pub fn storyboard_scrub_live(id: &str, at: f64) -> Live {
    let at = at.max(0.0);
    Live {
        chosen: 0,
        recommended: 0,
        on_disk: [false; 3],
        open_trigger: crate::store::Trigger::Keys(crate::store::KeyCombo {
            key_code: 5,
            modifiers: crate::store::carbon::CONTROL | crate::store::carbon::OPTION,
        }),
        quick_trigger: crate::store::Settings::default().quick_fix_shortcut,
        launch_at_login: false,
        practice: None,
        intro_done: id != "0-hello",
        allow_just_granted: false,
        grant_elapsed: None,
        gaze: if id == "0-hello" { (0.45, -0.15) } else { (0.30, 0.12) },
        burst_elapsed: if id == "0-hello" && at >= 1.5 { Some(at - 1.5) } else { None },
        plate_h: None,
        act_elapsed: at,
        demo_tone: 0,
        demo_elapsed: (at - 0.33).max(0.0),
        hovered_model: if id == "2-model" && at >= 0.9 { Some(1) } else { None },
        model_pick_elapsed: if id == "2-model" && at >= 0.9 { at - 0.9 } else { at },
        stamped_elapsed: [None; 5],
        placement_pos: 1.0,
        finale_elapsed: if id == "done" { Some(at) } else { None },
        excluded_apps: vec![AppRef {
            bundle_id: quiet_apps_catalog()[0].0.into(),
            name: quiet_apps_catalog()[0].1.into(),
        }],
        glossary: vec!["Northwind".into(), "Figma".into()],
        placement: Placement::BelowField,
        word_field: None,
        rest_pose: false,
    }
}

/// Target Living Plate height for each act, clamped so paper-share stays ≥ 40% across all sizes.
pub(crate) fn target_plate_h(st: Station, desk_h: f32) -> f32 {
    let compact = desk_h < 480.0;
    let (ratio, lo, hi) = match st {
        Station::Hello => if compact { (0.44, 174.0, 194.0) } else { (0.54, 210.0, 410.0) },
        Station::Allow => if compact { (0.29, 114.0, 132.0) } else { (0.33, 136.0, 268.0) },
        Station::Model => if compact { (0.26, 104.0, 122.0) } else { (0.28, 120.0, 236.0) },
        Station::Downloading => if compact { (0.41, 162.0, 184.0) } else { (0.46, 188.0, 388.0) },
        Station::TryIt => if compact { (0.22, 88.0, 104.0) } else { (0.23, 100.0, 192.0) },
        Station::Done => if compact { (0.40, 160.0, 176.0) } else { (0.48, 196.0, 392.0) },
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
    let p = Progress(state.facts);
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

    // Paper body & act-specific overlays rendered over the Living Plate.
    let (body_el, body_h, plate_overlay, front_overlay) =
        render_act(st, &p, state, win_w, col_x, col_w, plate_h, desk_h, time, scale, compact, rest);

    let total_h = desk_h.max(plate_h + body_h);
    let plate_el = living_plate(st, state, win_w, col_x, col_w, plate_h, time, scale, compact, rest);

    if total_h > desk_h + 2.0 {
        if let Some(sh) = scroll {
            // DESIGN.md: "the plate stays put while the page scrolls under it" — so the ink
            // scrollbar lives strictly inside the warm paper area below `plate_h`!
            let view_h = (desk_h - plate_h).max(120.0);
            let scroller = div()
                .id("setup-page")
                .absolute()
                .left_0()
                .top(z(plate_h))
                .w(z(win_w))
                .h(z(view_h))
                .overflow_y_scroll()
                .track_scroll(sh)
                .child(body_el.flex_none());
            let travel = (body_h - view_h).max(0.0);
            let mut wrap = sized(win_w, desk_h)
                .bg(col(ink::PAPER))
                .overflow_hidden()
                .child(scroller)
                .child(at(plate_el, 0.0, 0.0));
            if let Some(po) = plate_overlay {
                wrap = wrap.child(at(po, 0.0, 0.0));
            }
            if let Some(fo) = front_overlay {
                wrap = wrap.child(at(fo, 0.0, 0.0));
            }
            if travel > 2.0
                && let Some(sb_el) = crate::settings_kit::ink_scrollbar(
                    "setup-scrollbar",
                    "Scroll setup",
                    sh,
                    (view_h - 16.0).max(0.0),
                    travel,
                    scale,
                )
            {
                wrap = wrap.child(at(sb_el, win_w - 14.0, plate_h + 8.0));
            }
            return wrap;
        }
    }

    let mut content = sized(win_w, total_h)
        .bg(col(ink::PAPER))
        .child(at(plate_el, 0.0, 0.0))
        .child(at(body_el, 0.0, plate_h));
    if let Some(po) = plate_overlay {
        content = content.child(at(po, 0.0, 0.0));
    }
    if let Some(fo) = front_overlay {
        content = content.child(at(fo, 0.0, 0.0));
    }
    sized(win_w, desk_h).overflow_hidden().child(at(content, 0.0, 0.0))
}

/// Full-bleed sky plate across the top with a seeded hand-drawn organic contour bottom edge,
/// giant cropped Londrina ghost typography, Iris wordmark, and act-specific sky atmosphere.
fn living_plate(
    st: Station,
    state: &SetupState,
    win_w: f32,
    col_x: f32,
    col_w: f32,
    plate_h: f32,
    time: f64,
    scale: f32,
    compact: bool,
    rest: bool,
) -> Div {
    let sky_img = sky_plate_img(win_w, plate_h, scale);
    let mut d = sized(win_w, plate_h + 6.0)
        .overflow_hidden()
        .child(at(printed(win_w, plate_h + 4.0, &sky_img), 0.0, 0.0));

    // Giant Londrina ghost lettering in warm paper (~24% opacity), cropped cleanly by the plate!
    let (ghost_word, scrolls) = match st {
        Station::Hello => ("FIX|WRITE|TONE", true),
        Station::Allow => (if Progress(state.facts).is_returning() { "AGAIN" } else { "HELLO" }, false),
        Station::Model => ("MODEL", false),
        Station::Downloading => match state.facts.activity {
            Activity::Loading => ("WAKING UP", true),
            _ => ("SETTING UP", true),
        },
        Station::TryIt => ("TRY", false),
        Station::Done => ("ALL SET", false),
    };
    let ghost_sz = (plate_h * if st == Station::Hello { 0.40 } else { 0.58 }).clamp(74.0, 174.0);
    let elapsed = if rest { 0.0 } else { (time - GARDEN_T).max(0.0) };
    let ghost = ghost_ticker(ghost_word, ghost_sz, win_w, plate_h, elapsed, scrolls, scale);
    d = d.child(at(ghost, 0.0, 0.0));

    // Iris logo gets its own clear top row (DESIGN.md: never sits directly on a headline!).
    let logo_sz = if compact { 18.0 } else if plate_h >= 260.0 { 23.0 } else { 21.0 };
    let (logo, _, _) = letters::iris_logo(logo_sz, scale);
    let logo_el: AnyElement = if state.live.is_some() && !rest {
        clickable(logo, "setup-replay-logo", Act::ReplayAct)
    } else {
        logo.into_any_element()
    };
    d = d.child(at(logo_el, col_x, if compact { 10.0 } else { 16.0 }));

    // Quiet sky atmosphere on Try (sun + clouds only, NO flower because the bud stands by the box).
    if st == Station::TryIt && !compact {
        let zoom = (plate_h / 185.0).clamp(0.55, 0.86);
        let (sky_l, side) = garden::sky_layer(Stage::Warming, 0.0, time, 0.0, true, zoom, scale);
        d = d.child(at(printed(side, side, &sky_l), col_x + col_w - side + 12.0, -14.0));
    }
    d
}

/// Printed riso sky plate with a hand-cut organic bottom contour (±1.5pt wobble, never flat).
fn sky_plate_img(w: f32, h: f32, scale: f32) -> Img {
    let rw = ((w / 4.0).ceil() * 4.0).max(320.0);
    let rh = ((h / 4.0).ceil() * 4.0).max(88.0);
    let total_h = rh + 4.0;
    let plate = Plate { w: rw, h: total_h, scale };
    riso::cached(format!("living-plate-{}-{}", rw as i32, rh as i32), &plate, || {
        let mut pb = PathBuilder::new();
        pb.move_to(0.0, 0.0);
        pb.line_to(rw, 0.0);
        pb.line_to(rw, rh);
        let steps = ((rw / 28.0).ceil() as usize).max(10);
        for i in (0..steps).rev() {
            let fx = i as f32 / steps as f32;
            let x = rw * fx;
            let wob = ((fx * 23.0 + 0.7).sin() * 0.9 + (fx * 53.0 + 1.4).cos() * 0.6).clamp(-1.5, 1.5);
            pb.line_to(x, rh + wob);
        }
        pb.close();
        let mut mask = plate.mask();
        if let Some(path) = pb.finish() {
            mask.fill_path(&path, FillRule::Winding, true, plate.transform());
        }
        riso::print_with(&plate, SKY, 13, 1.0, 1.0, &mask, 1.0, |c| c)
    })
}

/// Monumental Londrina ghost lettering printed in warm paper (~24% opacity), cropped at the plate bottom.
/// Separates `|`-delimited tokens with printed `✻` stars (e.g. `FIX|WRITE|TONE` → `FIX ✻ WRITE ✻ TONE ✻`).
fn ghost_ticker(word: &str, size: f32, win_w: f32, plate_h: f32, elapsed: f64, scrolls: bool, scale: f32) -> Div {
    let font = FontRef::new(letters::LONDRINA).unwrap();
    let size_i = (size / 4.0).round() as i32 * 4;
    let sz = size_i as f32;
    let rh = ((plate_h / 4.0).ceil() * 4.0).max(88.0);
    let parts: Vec<&str> = word.split('|').collect();
    let gap = sz * 0.48;
    let total_w: f32 = parts.iter().map(|p| londrina_advance(&font, p, sz)).sum::<f32>()
        + if parts.len() > 1 { (parts.len() - 1) as f32 * gap } else { 0.0 };

    if !scrolls {
        let tw = (total_w + 24.0).min(win_w + 40.0).max(160.0);
        let plate = Plate { w: tw, h: rh, scale };
        let tile = riso::cached(format!("setup-ghost-{word}-{size_i}-{}", rh as i32), &plate, || {
            render_ghost_tile(&font, &parts, sz, rh, false, &plate)
        });
        return sized(win_w, plate_h)
            .overflow_hidden()
            .child(at(printed(tw, rh, &tile), -6.0, 0.0));
    }

    let cycle = (total_w + gap).max(1.0);
    let speed = 15.0_f64;
    let period = cycle as f64 / speed;
    let travelled = (elapsed.rem_euclid(period) * speed) as f32;
    let copies = ((win_w + 40.0) / cycle).ceil().max(1.0) as usize + 1;
    let pad = 12.0;
    let tile_w = (cycle + pad * 2.0).ceil();
    let plate = Plate { w: tile_w, h: rh, scale };
    let tile = riso::cached(format!("setup-ghost-scroll-{word}-{size_i}-{}", rh as i32), &plate, || {
        render_ghost_tile(&font, &parts, sz, rh, true, &plate)
    });
    let mut strip = sized(win_w, plate_h).overflow_hidden();
    for k in 0..copies {
        let x = travelled - cycle + k as f32 * cycle - pad;
        strip = strip.child(at(printed(tile_w, rh, &tile), x, 0.0));
    }
    strip
}

fn render_ghost_tile(font: &FontRef, parts: &[&str], size: f32, h: f32, trailing_star: bool, plate: &Plate) -> Vec<u8> {
    let m = font.metrics(Size::new(size), LocationRef::default());
    let baseline = h + size * 0.14 + m.descent;
    let pad = if trailing_star { 12.0 } else { 0.0 };
    let gap = size * 0.48;
    let mut glyphs = Mask::new(plate.px().0, plate.px().1).unwrap();
    let mut cursor = pad;
    let mut outline = GhostOutline { b: PathBuilder::new(), x: cursor, y: baseline };
    for (idx, part) in parts.iter().enumerate() {
        outline.x = cursor;
        draw_londrina(font, part, size, &mut outline);
        let w = londrina_advance(font, part, size);
        cursor += w;
        if idx + 1 < parts.len() || trailing_star {
            letters::star_into(&mut glyphs, plate, cursor + gap * 0.5, baseline - size * 0.34, size * 0.15);
            cursor += gap;
        }
    }
    if let Some(p) = outline.b.finish() {
        glyphs.fill_path(&p, FillRule::Winding, true, plate.transform());
    }
    let paper = ink::PAPER;
    let mut rgba = vec![0u8; (plate.px().0 * plate.px().1 * 4) as usize];
    for (c, &g) in rgba.chunks_exact_mut(4).zip(glyphs.data()) {
        let a = (g as f32 * 0.25).round().min(255.0) as u8;
        if a > 0 {
            c[0] = paper.0;
            c[1] = paper.1;
            c[2] = paper.2;
            c[3] = a;
        }
    }
    rgba
}

struct GhostOutline {
    b: PathBuilder,
    x: f32,
    y: f32,
}

impl skrifa::outline::OutlinePen for GhostOutline {
    fn move_to(&mut self, x: f32, y: f32) { self.b.move_to(self.x + x, self.y - y); }
    fn line_to(&mut self, x: f32, y: f32) { self.b.line_to(self.x + x, self.y - y); }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) { self.b.quad_to(self.x + cx, self.y - cy, self.x + x, self.y - y); }
    fn curve_to(&mut self, c1x: f32, c1y: f32, c2x: f32, c2y: f32, x: f32, y: f32) {
        self.b.cubic_to(self.x + c1x, self.y - c1y, self.x + c2x, self.y - c2y, self.x + x, self.y - y);
    }
    fn close(&mut self) { self.b.close(); }
}

fn londrina_advance(font: &FontRef, s: &str, size: f32) -> f32 {
    use skrifa::MetadataProvider;
    let cm = font.charmap();
    let gm = font.glyph_metrics(Size::new(size), LocationRef::default());
    s.chars().filter_map(|c| cm.map(c)).map(|g| gm.advance_width(g).unwrap_or(0.0)).sum()
}

fn draw_londrina(font: &FontRef, s: &str, size: f32, pen: &mut GhostOutline) {
    use skrifa::MetadataProvider;
    use skrifa::outline::DrawSettings;
    let cm = font.charmap();
    let outlines = font.outline_glyphs();
    let gm = font.glyph_metrics(Size::new(size), LocationRef::default());
    for c in s.chars() {
        let Some(gid) = cm.map(c) else { continue };
        if let Some(g) = outlines.get(gid) {
            let _ = g.draw(DrawSettings::unhinted(Size::new(size), LocationRef::default()), &mut *pen);
        }
        pen.x += gm.advance_width(gid).unwrap_or(0.0);
    }
}

/// Zine running head across the top of the paper: `01 Allow · 02 Get the model · 03 Try it`.
fn running_head(p: &Progress, col_w: f32, scale: f32) -> (Div, f32) {
    let items = steps();
    let n = items.len() as f32;
    let gap = 18.0;
    let item_w = ((col_w - gap * (n - 1.0)) / n).max(100.0);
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
                if 22.0 + tw + 56.0 <= item_w {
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

#[allow(clippy::too_many_arguments)]
fn render_act(
    st: Station,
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
) -> (Div, f32, Option<Div>, Option<Div>) {
    match st {
        Station::Hello => act_welcome(state, win_w, col_x, col_w, plate_h, desk_h, time, scale, compact, rest),
        Station::Allow => act_allow(p, state, win_w, col_x, col_w, plate_h, desk_h, time, scale, compact, rest),
        Station::Model => act_model(p, state, win_w, col_x, col_w, plate_h, desk_h, time, scale, compact, rest),
        Station::Downloading => act_downloading(p, state, win_w, col_x, col_w, plate_h, desk_h, time, scale, compact, rest),
        Station::TryIt => act_try(p, state, win_w, col_x, col_w, plate_h, desk_h, time, scale, compact, rest),
        Station::Done => act_done(state, win_w, col_x, col_w, plate_h, desk_h, time, scale, compact, rest),
    }
}

// MARK: - Act 0: Welcome Ceremony (`hero.jpg`, alive!)

const WELCOME_TONES: [&str; 3] = ["Fix", "Friendly", "Shorter"];

/// Canned Welcome tone demo segments: `(text, is_swiped, is_struck)`.
fn welcome_demo_segments(tone: usize) -> Vec<(&'static str, bool, bool)> {
    match tone {
        1 => vec![
            ("Hey, ", true, false),
            ("I checked the PR and it ", false, false),
            ("looks great", true, false),
            (", just ", false, false),
            ("one quick thing", true, false),
            (" to tweak before we merge.", false, false),
        ],
        2 => vec![
            ("PR looks good. ", true, false),
            ("One change", true, false),
            (" needed ", false, false),
            ("before merge.", true, false),
        ],
        _ => vec![
            ("hey, ", false, false),
            ("I", true, false),
            (" have checked the PR and ", false, false),
            ("its look", false, true),
            (" ", false, false),
            ("it looks", true, false),
            (" fine, ", true, false),
            ("but one thing ", false, false),
            ("needs", true, false),
            (" to change before merge", false, false),
        ],
    }
}

#[allow(clippy::too_many_arguments)]
fn act_welcome(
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
) -> (Div, f32, Option<Div>, Option<Div>) {
    let live = state.live.as_ref();
    let act_elapsed = live.map_or(10.0, |l| l.act_elapsed);
    let story = sb::welcome(act_elapsed, rest);
    let gaze = if rest { (0.0, 0.0) } else { live.map_or((0.0, 0.0), |l| l.gaze) };
    let burst_elapsed = if rest { None } else { live.and_then(|l| l.burst_elapsed) };
    let startle = burst_elapsed
        .map(|bt| if bt < 0.6 { (1.0 - bt / 0.6).clamp(0.0, 1.0) } else { 0.0 })
        .unwrap_or(0.0);

    // Plate overlay: monumental `hero.jpg` typography lifted cleanly above the cropped ghost marquee
    // + living sky & pointer-reactive ~230pt Iris bloom that literally sprouts & unfolds on launch!
    let mut plate_over = sized(win_w, plate_h + 70.0);
    let head_sz = if compact { 23.0 } else { 38.0 };
    let (h1, _) = riso_display("FIX YOUR GRAMMAR.", head_sz, story.line1, scale);
    let (h2, _) = riso_display("KEEP YOUR VOICE.", head_sz, story.line2, scale);
    // Clear air between logo row (`y=16..46` standard, `y=10..33` compact) and headline!
    let head_y = if compact { 48.0 } else { (plate_h * 0.23).clamp(74.0, 94.0) };
    let stair = if compact { 14.0 } else { 30.0 };
    let line_step = head_sz * 1.12;
    plate_over = plate_over
        .child(at(h1, col_x, head_y))
        .child(at(
            div().opacity(story.line2.opacity).child(star(head_sz, scale)),
            col_x + stair,
            head_y + line_step + head_sz * 0.24 + story.line2.dy,
        ))
        .child(at(h2, col_x + stair + STAR_ADVANCE * head_sz + 8.0, head_y + line_step));

    let sub = crate::words::w("Grammar and tone in every app on your Mac.");
    plate_over = plate_over.child(at(
        enter_wrap(t(sub, martian(if compact { 10.5 } else { 13.0 }, 450), hue::I12), story.subtitle),
        col_x,
        head_y + line_step * 2.0 + if compact { 5.0 } else { 9.0 },
    ));

    // Hero sky atmosphere (sun + drifting clouds + orbiting orange butterflies) + monumental living `rig` bloom!
    let hero_zoom = if compact { 0.68 } else { (plate_h / 290.0).clamp(0.95, 1.28) };
    let (sky_l, sky_side) = garden::sky_layer(Stage::Ready, 0.0, time, startle, true, hero_zoom, scale);
    let hero_cx = col_x + col_w - if compact { 64.0 } else { 108.0 };
    plate_over = plate_over.child(at(
        printed(sky_side, sky_side, &sky_l),
        hero_cx - sky_side * 0.54,
        (plate_h - sky_side * 0.88).max(-16.0),
    ));

    // Giant pointer-reactive open Iris bloom (`rig::draw_rig_gazed`), rising from horizon via storyboard!
    let rig_size = if compact { 94.0 } else { (plate_h * 0.44).clamp(124.0, 152.0) };
    let k = rig_size / 92.0;
    let rw = (rig::CANVAS.0 as f32 * k).round();
    let rh = (rig::CANVAS.1 as f32 * k).round();
    if let Some(arr_age) = story.flower_arrived_age {
        let clock = RigClock {
            now: time,
            arrived: Some(time - arr_age),
            bloomed: story.flower_bloomed_age.map(|ba| time - ba),
            wilted: None,
            full: false,
            replaced: true,
        };
        let flower_img = if rest {
            let plate = Plate { w: rw, h: rh, scale };
            let (pw, ph) = plate.px();
            riso::cached(format!("welcome-hero-flower-{}-{}", rw as i32, rh as i32), &plate, || {
                rig::draw_rig_gazed_at(&clock, (0.0, 0.0), None, rig_size, scale, pw, ph)
            })
        } else {
            let (pw, ph, rgba) = rig::draw_rig_gazed(&clock, gaze, burst_elapsed, rig_size, scale);
            riso::frame_image(pw, ph, rgba)
        };
        let foot_x = hero_cx;
        let foot_y = plate_h + if compact { 8.0 } else { 16.0 };
        let flower_x = foot_x - (rig::BASE.0 as f32 * k);
        let flower_y = foot_y - (rig::BASE.1 as f32 * k);
        let flower_el = clickable(printed(rw, rh, &flower_img), "hero-flower", Act::PokeFlower);
        plate_over = plate_over.child(at(flower_el, flower_x, flower_y));

        // Click burst: 11 spinning riso petals fanning wide across the sky like `hero.jpg`!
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
    let demo_tone = live.map_or(0, |l| l.demo_tone.min(2));
    let demo_elapsed = if rest { 10.0 } else { live.map_or(10.0, |l| l.demo_elapsed) };

    let mut body = sized(win_w, body_min_h)
        .bg(col(ink::PAPER))
        .child(at(enter_wrap(rhead, story.subtitle), col_x, if compact { 10.0 } else { 16.0 }));

    let y_content = if compact { 10.0 + rhead_h + 10.0 } else { 16.0 + rhead_h + 18.0 };
    let demo_w = if compact { col_w } else { (col_w - 292.0).max(400.0) };
    let (demo_el, demo_h) = welcome_tone_demo(demo_tone, demo_elapsed, demo_w, scale, rest);

    let (start_btn, start_w) = primary("Start setup", None, Act::FinishIntro, scale);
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
        return (body, (y_content + demo_h + 56.0).max(body_min_h), Some(plate_over), None);
    }

    let cta_w = 256.0;
    let (note_el, note_h) = caption_para(step_note, hue::I10, cta_w, true);
    let cta_block = sized(cta_w, 40.0 + note_h + 8.0)
        .child(at(start_btn, 0.0, 0.0))
        .child(at(note_el, 0.0, 42.0));

    body = body
        .child(at(enter_wrap(demo_el, story.demo), col_x, y_content))
        .child(at(enter_wrap(cta_block, story.cta), col_x + demo_w + 36.0, y_content + 34.0));
    (body, (y_content + demo_h + 22.0).max(body_min_h), Some(plate_over), None)
}

/// Interactive `Fix · Friendly · Shorter` tone demo with staggered pink `marker_swipe`s & espresso strikes.
fn welcome_tone_demo(tone: usize, elapsed: f64, w: f32, scale: f32, rest: bool) -> (Div, f32) {
    let tab_h = 28.0;
    let mut tabs = sized(w, tab_h);
    let mut tx = 0.0;
    for (i, &name) in WELCOME_TONES.iter().enumerate() {
        let active = i == tone;
        let tw = if active { brush_w(name, 20.0) + 8.0 } else { mono_w(name, 12.0, 0.0) + 8.0 };
        let tab = if active {
            let swipe_p = if rest { 1.0 } else { curve::ease_out(elapsed / 0.22) as f32 };
            let (m, mpad) = marker_swipe(((tw - 2.0) * swipe_p).max(10.0), 6.5, 310 + i as i64, 0.0, scale);
            sized(tw, tab_h)
                .child(at(m, 0.0, 17.0 - mpad))
                .child(at(t(name, brush_px(20.0, scale), hue::I12), 2.0, 0.0))
        } else {
            sized(tw, tab_h).child(at(t(name, martian(12.0, 450), hue::I10), 4.0, 6.0))
        };
        tabs = tabs.child(at(clickable(tab, &format!("demo-tone-{i}"), Act::PickDemoTone(i)), tx, 0.0));
        tx += tw + 16.0;
    }

    let box_y = tab_h + 6.0;
    let pad_x = 16.0;
    let pad_y = 12.0;
    let inner_w = (w - pad_x * 2.0).max(200.0);
    let segs = welcome_demo_segments(tone);
    let (rich_el, rich_h) = swiped_sentence(&segs, inner_w, elapsed, 320 + tone as i64 * 17, scale, rest);
    let box_h = (rich_h + pad_y * 2.0).max(70.0);

    let well = sized(w, box_h)
        .child(at(hand_fill(330, 0.45, w, box_h, col(I3)), 0.0, 0.0))
        .child(at(hand_outline(331, 0.45, 0.0, w, box_h, col(hue::I12), 1.25), 0.0, 0.0))
        .child(at(rich_el, pad_x, pad_y));

    let caption_y = box_y + box_h + 7.0;
    let cap = t("Try each tone. Iris keeps your meaning.", caption(), hue::I10);
    let total_h = caption_y + 14.0;
    let d = sized(w, total_h)
        .child(at(tabs, 0.0, 0.0))
        .child(at(well, 0.0, box_y))
        .child(at(cap, 2.0, caption_y));
    (d, total_h)
}

/// Lays out word segments with shrinking-wave pink `marker_swipe`s & self-drawing espresso strikes.
fn swiped_sentence(
    segs: &[(&str, bool, bool)],
    max_w: f32,
    elapsed: f64,
    seed: i64,
    scale: f32,
    rest: bool,
) -> (Div, f32) {
    let adv = 12.5 * MONO_ADVANCE;
    let lh = 22.0;
    let mut x = 0.0_f32;
    let mut y = 0.0_f32;
    let mut swipe_idx = 0usize;
    let mut nodes: Vec<(f32, f32, f32, &str, bool, bool, usize)> = vec![];
    for &(seg, swiped, struck) in segs {
        if !swiped && !struck {
            for piece in seg.split_inclusive(' ') {
                let pw = piece.chars().count() as f32 * adv;
                if x > 0.0 && x + pw > max_w + 1.0 {
                    x = 0.0;
                    y += lh;
                }
                nodes.push((x, y, pw, piece, false, false, 0));
                x += pw;
            }
        } else {
            let pw = seg.chars().count() as f32 * adv;
            if x > 0.0 && x + pw > max_w + 1.0 {
                x = 0.0;
                y += lh;
            }
            let idx = swipe_idx;
            if swiped {
                swipe_idx += 1;
            }
            nodes.push((x, y, pw, seg, swiped, struck, idx));
            x += pw;
        }
    }
    let total_h = y + body().line;
    let mut d = sized(max_w, total_h);
    for (i, (nx, ny, nw, text, swiped, struck, s_idx)) in nodes.into_iter().enumerate() {
        if swiped {
            let reveal = if rest {
                1.0
            } else {
                let dt = elapsed - sb::swipe_delay_secs(s_idx);
                curve::ease_out(dt / 0.24) as f32
            };
            if reveal > 0.02 {
                let sw = (nw + 3.0) * reveal;
                let (m, mpad) = marker_swipe(sw.max(8.0), 11.5, seed + i as i64, 0.0, scale);
                d = d.child(at(m, nx - 1.5, ny + 4.0 - mpad));
            }
        }
        let color = if struck { hue::I9 } else { hue::I12 };
        d = d.child(at(t(text, body(), color), nx, ny));
        if struck {
            let strike_p = if rest { 1.0 } else { curve::ease_out(elapsed / 0.16) as f32 };
            if strike_p > 0.02 {
                let mut sp = Pen::new();
                sp.m(0.0, 9.0);
                sp.l(nw * strike_p, 9.0 - 1.5 * strike_p);
                d = d.child(at(drawn(nw.max(4.0), 14.0, sp, Some(1.4), col(ink::ESPRESSO)), nx, ny));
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
    let mut out = pm.take();
    for px in out.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a > 0 && a < 255 {
            for ch in &mut px[..3] {
                *ch = ((*ch as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    riso::frame_image(pw, ph, out)
}

// MARK: - Act 1: Allow Iris (Editorial split + animated Accessibility spotlight + live grant bloom!)

#[allow(clippy::too_many_arguments)]
fn act_allow(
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
) -> (Div, f32, Option<Div>, Option<Div>) {
    let stuck = p.0.back_from_settings_untrusted;
    let returning = p.is_returning();
    let live = state.live.as_ref();
    let act_elapsed = live.map_or(10.0, |l| l.act_elapsed);
    let granted = live.is_some_and(|l| l.allow_just_granted);
    let grant_t = live.and_then(|l| l.grant_elapsed);
    let story = sb::allow(act_elapsed, (time - GARDEN_T).max(0.0), granted, stuck, grant_t, rest);

    // Plate overlay: ONE flower — bud perched right above the Accessibility spotlight, blooming live on grant!
    let mut plate_over = sized(win_w, plate_h + 64.0);
    let rig_size = if compact { 76.0 } else { 112.0 };
    let k = rig_size / 92.0;
    let rw = (rig::CANVAS.0 as f32 * k).round();
    let rh = (rig::CANVAS.1 as f32 * k).round();
    let clock = RigClock {
        now: time,
        arrived: Some(time - 10.0),
        bloomed: story.grant_bloom_age.map(|gt| time - gt),
        wilted: None,
        full: story.grant_bloom_age.is_some(),
        replaced: true,
    };
    let raw_gaze = if rest { (0.0, 0.0) } else { live.map_or((0.0, 0.0), |l| l.gaze) };
    let gaze = (
        (raw_gaze.0 * 0.65 + story.bud_peek_bias.0).clamp(-1.0, 1.0),
        (raw_gaze.1 * 0.65 + story.bud_peek_bias.1).clamp(-1.0, 1.0),
    );
    let flower_img = if rest && grant_t.is_none() {
        let plate = Plate { w: rw, h: rh, scale };
        let (pw, ph) = plate.px();
        riso::cached(format!("allow-bud-{}-{}", rw as i32, rh as i32), &plate, || {
            rig::draw_rig_gazed_at(&clock, (0.0, 0.0), None, rig_size, scale, pw, ph)
        })
    } else {
        let (pw, ph, rgba) = rig::draw_rig_gazed(&clock, gaze, None, rig_size, scale);
        riso::frame_image(pw, ph, rgba)
    };
    let foot_x = col_x + col_w - if compact { 58.0 } else { 118.0 };
    let foot_y = plate_h + if compact { 10.0 } else { 14.0 };
    // When granted, bring the first butterfly in beside the blooming flower!
    if story.grant_butterfly_started {
        let (sky_l, side) = garden::sky_layer(Stage::Allowed, 0.0, time, 0.0, false, 0.78, scale);
        plate_over = plate_over.child(at(printed(side, side, &sky_l), foot_x - side * 0.5, (plate_h - side * 0.85).max(-10.0)));
    }
    plate_over = plate_over.child(at(
        printed(rw, rh, &flower_img),
        foot_x - rig::BASE.0 as f32 * k,
        foot_y - rig::BASE.1 as f32 * k,
    ));

    // Paper below: running head + 2 editorial columns split by a vertical pen rule
    let body_min_h = (desk_h - plate_h).max(240.0);
    let (rhead, rhead_h) = running_head(p, col_w, scale);
    let y0 = if compact { 10.0 + rhead_h + 12.0 } else { 16.0 + rhead_h + 20.0 };

    let left_w = if compact { col_w } else { (col_w * 0.54).min(468.0) };
    let mut left = Stack::new(left_w, if compact { 9.0 } else { 11.0 });
    let (hl1, hl2) = if returning { ("ALLOW", "IRIS AGAIN") } else { ("LET IRIS", "IN") };
    left.push(riso_stacked_headline(hl1, hl2, if compact { 28.0 } else { 40.0 }, story.headline, scale));

    let mut copy_stack = Stack::new(left_w, if compact { 9.0 } else { 11.0 });
    if stuck {
        copy_stack.push(problem_line("the switch is on, but I can't see it", scale));
        copy_stack.push(body_para(
            "macOS sometimes keeps an old copy of the permission. Clear it and add Iris again:",
            hue::I11,
            left_w,
            true,
        ));
        copy_stack.push(numbered_steps(
            &[
                "In Accessibility, select Iris and press −.",
                "Press +, and choose Iris in Applications.",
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
    } else {
        let words = if returning {
            "macOS turned off Iris's permission, often after an update. Everything else is as you left it."
        } else {
            "Iris reads the text box you're typing in and pastes the fix back. macOS asks you to allow that once."
        };
        copy_stack.push(body_para(words, hue::I11, left_w, true));
        // "Nothing leaves this Mac." — said ONCE in all of Setup, as InkLabel under body and ABOVE button!
        let (priv_lbl, _) = ink_label(crate::words::w("Nothing leaves this Mac."), 10.5, scale);
        copy_stack.push((priv_lbl, 22.0));
        let (open, _) = primary("Open System Settings", None, Act::OpenSystemSettings, scale);
        copy_stack.push((open, 34.0));
        copy_stack.push(caption_para(
            "Privacy & Security › Accessibility › Iris. Iris moves on by itself. On a company Mac, IT may need to allow it.",
            hue::I10,
            left_w,
            false,
        ));
    }
    let (copy_el, copy_h) = copy_stack.done();
    left.push((enter_wrap(copy_el, story.copy), copy_h));
    let (left_el, left_h) = left.done();

    let mut body = sized(win_w, body_min_h)
        .bg(col(ink::PAPER))
        .child(at(rhead, col_x, if compact { 10.0 } else { 16.0 }))
        .child(at(left_el, col_x, y0));

    if !compact {
        let div_x = col_x + left_w + 26.0;
        let spot_x = div_x + 28.0;
        let spot_w = (col_x + col_w - spot_x).clamp(280.0, 344.0);
        let spot = allow_spotlight(spot_w, granted, stuck, &story, scale, rest);
        let rule_h = left_h.max(220.0);
        body = body
            .child(at(vertical_pen_rule(451, rule_h, over(hue::I12, 0.18, ink::PAPER)), div_x, y0 + 6.0))
            .child(at(enter_wrap(spot, story.spotlight), spot_x, y0 + 14.0));
        return (body, (y0 + rule_h + 24.0).max(body_min_h), Some(plate_over), None);
    }

    if desk_h >= 480.0 {
        let spot = allow_spotlight(col_w.min(340.0), granted, stuck, &story, scale, rest);
        body = body.child(at(enter_wrap(spot, story.spotlight), col_x, y0 + left_h + 18.0));
        return (body, y0 + left_h + 236.0, Some(plate_over), None);
    }
    (body, (y0 + left_h + 16.0).max(body_min_h), Some(plate_over), None)
}

/// Live-animated Accessibility spotlight pane with pen-drawn dots, blush Iris row, spring toggle,
/// printed pink ink tap ripple, and gliding hand-drawn pen cursor.
fn allow_spotlight(w: f32, granted: bool, stuck: bool, story: &sb::AllowFrame, scale: f32, rest: bool) -> Div {
    let h = 192.0;
    let sw_on = granted || stuck || story.switch_t >= 0.5;

    // Pen-drawn top bar with printed ink dots (never flat circles!)
    let mut pane = sized(w, h)
        .bg(col(ink::PAPER))
        .child(at(sized(w, 24.0).bg(col(hue::I1)), 0.0, 0.0))
        .child(at(pen_dots(452, scale), 10.0, 7.0))
        .child(at(t("Accessibility", martian(10.5, 560), hue::I12), 46.0, 5.5))
        .child(at(pen_rule(453, w, over(hue::I12, 0.16, ink::PAPER), 1.0), 0.0, 24.0));

    // Row 1: Raycast (dimmed on)
    pane = pane
        .child(at(t("Raycast", body(), hue::I9), 18.0, 42.0))
        .child(at(
            div().opacity(0.42).child(crate::controls::toggle_if(true, "Raycast", scale, false, on(Act::OpenSystemSettings))),
            w - 66.0,
            37.0,
        ))
        .child(at(pen_rule(454, w - 32.0, over(hue::I12, 0.12, ink::PAPER), 1.0), 16.0, 72.0));

    // Row 2: Iris (same-drum blush tint + crayon mark + live spring switch!)
    let iris_mark = crate::menubar::mark_img(false, scale);
    let sw_x = w - 74.0;
    let sw_el: AnyElement = if rest {
        crate::controls::toggle_if(sw_on, "Iris in Accessibility", scale, false, on(Act::OpenSystemSettings))
    } else {
        spring_spotlight_toggle(story.switch_t, scale).into_any_element()
    };
    let iris_row = sized(w - 20.0, 48.0)
        .child(at(hand_printed(455, 0.25, w - 20.0, 48.0, hue::BLUSH_MENU, 456, scale), 0.0, 0.0))
        .child(at(printed(17.0, 17.0, &iris_mark), 10.0, 15.5))
        .child(at(t("Iris", martian(13.0, 560), hue::I12), 34.0, 15.5))
        .child(at(sw_el, sw_x - 10.0, 11.0));
    pane = pane.child(at(iris_row, 10.0, 78.0));

    // Row 3: Magnet (dimmed off)
    pane = pane
        .child(at(pen_rule(457, w - 32.0, over(hue::I12, 0.12, ink::PAPER), 1.0), 16.0, 132.0))
        .child(at(t("Magnet", body(), hue::I9), 18.0, 147.0))
        .child(at(
            div().opacity(0.42).child(crate::controls::toggle_if(false, "Magnet", scale, false, on(Act::OpenSystemSettings))),
            w - 66.0,
            142.0,
        ))
        .child(at(hand_outline(458, 0.5, 0.0, w, h, col(hue::I12), 1.3), 0.0, 0.0));

    // Printed pink brush ring tap ripple expanding right as the pen cursor clicks Iris's switch!
    if !granted && !stuck && !rest && story.tap_ripple > 0.01 && story.tap_ripple < 0.99 {
        let side = (26.0 + story.tap_ripple * 32.0).round();
        let alpha = (1.0 - story.tap_ripple).powf(1.25) * 0.85;
        let ring = crate::pages::model::ring(460, side, side, side * 0.5, side * 0.5, scale);
        let cx = sw_x + 22.0;
        let cy = 102.0;
        pane = pane.child(at(div().opacity(alpha).child(ring), cx - side * 0.5, cy - side * 0.5));
    }

    // Animated pen pointer gliding to Iris's switch, squeezing on click, holding, gliding back!
    if !granted && !stuck && !rest && story.cursor_progress > 0.01 {
        let px = 88.0 + (sw_x + 18.0 - 88.0) * story.cursor_progress;
        let py = 166.0 + (108.0 - 166.0) * story.cursor_progress + story.cursor_press * 2.0;
        let alpha = (story.cursor_progress * 2.5).clamp(0.0, 1.0);
        pane = pane.child(at(div().opacity(alpha).child(pen_cursor(scale)), px, py));
    }

    let mut wrap = sized(w, h + 30.0).child(at(pane, 0.0, 0.0));
    if granted {
        let tick = drawn(13.0, 11.0, pen::hand_tick(13.0, 11.0), Some(2.1), col(ink::PINK_TEXT));
        wrap = wrap
            .child(at(tick, 4.0, h + 11.0))
            .child(at(t("allowed", brush_px(21.0, scale), ink::PINK_TEXT), 22.0, h + 4.0));
    } else if !stuck {
        let (note, nw, _) = hand_note("this one", 17.0, 7, false, (20.0, 13.0), true, scale);
        wrap = wrap.child(at(note, (w - nw - 6.0).max(0.0), h + 4.0));
    }
    wrap
}

/// Smooth spring-driven toggle rendered inside the live Accessibility spotlight loop.
fn spring_spotlight_toggle(t_on: f32, scale: f32) -> Div {
    let w = 46.0;
    let h = 26.0;
    let knob = 18.0;
    let clamped = t_on.clamp(0.0, 1.0);
    let track_rgb = (
        (hue::I1.0 as f32 + (hue::BLUSH.0 as f32 - hue::I1.0 as f32) * clamped).round() as u8,
        (hue::I1.1 as f32 + (hue::BLUSH.1 as f32 - hue::I1.1 as f32) * clamped).round() as u8,
        (hue::I1.2 as f32 + (hue::BLUSH.2 as f32 - hue::I1.2 as f32) * clamped).round() as u8,
    );
    let knob_rgb = (
        (hue::I3.0 as f32 + (ink::ESPRESSO.0 as f32 - hue::I3.0 as f32) * clamped).round() as u8,
        (hue::I3.1 as f32 + (ink::ESPRESSO.1 as f32 - hue::I3.1 as f32) * clamped).round() as u8,
        (hue::I3.2 as f32 + (ink::ESPRESSO.2 as f32 - hue::I3.2 as f32) * clamped).round() as u8,
    );
    let kx = (4.0 + (w - knob - 8.0) * t_on).clamp(3.0, w - knob - 3.0);
    sized(w, h)
        .child(at(hand_fill(461, 0.35, w, h, col(track_rgb)), 0.0, 0.0))
        .child(at(hand_outline(462, 0.35, 0.0, w, h, col(hue::I12), 1.2), 0.0, 0.0))
        .child(at(hand_fill(463, 0.3, knob, knob, col(knob_rgb)), kx, 4.0))
        .child(at(hand_outline(464, 0.3, 0.0, knob, knob, col(hue::I12), 1.0), kx, 4.0))
        .child(at(div().opacity(0.0).w(z(scale.min(1.0))), 0.0, 0.0))
}

fn pen_dots(seed: i64, scale: f32) -> Div {
    let w = 32.0;
    let h = 10.0;
    let plate = Plate { w, h, scale };
    let img = riso::cached(format!("setup-pen-dots-{seed}"), &plate, || {
        let mut sh = Sheet::new(plate, 0.0, 0.0, 0.0);
        let cols = [hue::RED_TEXT, (214, 156, 62), (96, 152, 92)];
        for (i, c) in cols.into_iter().enumerate() {
            let cx = 5.0 + i as f32 * 11.0;
            let p = pen::hand_ellipse(seed + i as i64 * 7, 0.0, 7.2, 7.2).translated(cx - 3.6, 1.4);
            if let Some(sk) = p.skia() {
                sh.fill(&sk, c, 0.85);
                sh.stroke(&sk, 0.9, hue::I12);
            }
        }
        sh.rgba()
    });
    sized(w, h).child(at(printed(w, h, &img), 0.0, 0.0))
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
    win_w: f32,
    col_x: f32,
    col_w: f32,
    plate_h: f32,
    desk_h: f32,
    time: f64,
    scale: f32,
    compact: bool,
    rest: bool,
) -> (Div, f32, Option<Div>, Option<Div>) {
    let sel = chosen(state);
    let rec = state.live.as_ref().map_or_else(default_model, |l| l.recommended);
    let hovered = if rest { None } else { state.live.as_ref().and_then(|l| l.hovered_model) };
    let preview_idx = hovered.unwrap_or(sel);
    let act_elapsed = state.live.as_ref().map_or(10.0, |l| l.act_elapsed);
    let pick_elapsed = state.live.as_ref().map_or(10.0, |l| l.model_pick_elapsed);
    let story = sb::model(act_elapsed, pick_elapsed, rest);
    let m_sel = &models()[sel];
    let has_failure = matches!(p.0.activity, Activity::Failed(_));

    // Plate overlay: open Iris bloom + 1 butterfly (Allowed) on the plate's right edge!
    let mut plate_over = sized(win_w, plate_h + 44.0);
    let g_zoom = if compact { 0.60 } else { (plate_h / 195.0).clamp(0.68, 0.94) };
    let (g_img, g_side) = garden::garden(Stage::Allowed, 0.0, None, time, g_zoom, scale);
    plate_over = plate_over.child(at(
        printed(g_side, g_side, &g_img),
        col_x + col_w - g_side + 12.0,
        plate_h - g_side + 26.0,
    ));

    let body_min_h = (desk_h - plate_h).max(340.0);
    let (rhead, rhead_h) = running_head(p, col_w, scale);
    let y_head = if has_failure { 10.0 + rhead_h + 8.0 } else { 14.0 + rhead_h + 12.0 };

    // Header row: `GET ✻ THE MODEL` left, primary Download CTA (or error recovery) right!
    let (headline_el, headline_h) = riso_inline_headline("GET", "THE MODEL", if compact { 24.0 } else { 30.0 }, story.headline, scale);
    let mut body = sized(win_w, body_min_h)
        .bg(col(ink::PAPER))
        .child(at(rhead, col_x, if has_failure { 10.0 } else { 14.0 }))
        .child(at(headline_el, col_x, y_head));

    let y_cols;
    match p.0.activity {
        Activity::Failed(reported) => {
            let failure = if reported == Failure::NotDownloaded { Failure::Other } else { reported };
            let (prob, prob_h) = problem_line(failure.lead(), scale);
            let next = if let Failure::NoRoom { .. } = failure {
                format!("{} Iris tries again by itself once there's room.", failure.next_step())
            } else {
                failure.next_step()
            };
            let (msg, msg_h) = body_para(&next, hue::I11, col_w, true);
            let (btn, bw) = if let Failure::NoRoom { .. } = failure {
                primary("Open Storage Settings", None, Act::OpenStorage, scale)
            } else {
                primary("Try again", None, Act::TryAgain, scale)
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
                crate::words::w("The model isn't on this Mac any more. Pick one to download it again.")
            } else {
                crate::words::w("Iris writes with a model that lives on this Mac. It downloads once.")
            };
            let title = format!("Download {}", m_sel.name.to_lowercase());
            let (btn, bw) = primary(&title, Some("arrow.down"), Act::Download, scale);
            let note = format!("One time, {}.", m_sel.download_size());
            if !compact {
                let nw = mono_w(&note, 11.0, 0.0);
                body = body
                    .child(at(t(intro, caption(), hue::I10), col_x, y_head + headline_h + 3.0))
                    .child(at(btn, col_x + col_w - bw, y_head + 2.0))
                    .child(at(t(note, caption(), hue::I10), col_x + col_w - nw, y_head + 38.0));
                y_cols = y_head + headline_h + 24.0;
            } else {
                let (intro_el, ih) = caption_para(intro, hue::I10, col_w, true);
                body = body
                    .child(at(intro_el, col_x, y_head + headline_h + 4.0))
                    .child(at(btn, col_x, y_head + headline_h + ih + 10.0))
                    .child(at(t(note, caption(), hue::I10), col_x + bw + 12.0, y_head + headline_h + ih + 18.0));
                y_cols = y_head + headline_h + ih + 50.0;
            }
        }
    }

    // Three pen-divided editorial brewer columns across `col_w` (shrinking wave + live hover lift!)
    let tile_h = if has_failure { 176.0 } else { 190.0 };
    let cw = col_w / 3.0;
    body = body.child(at(pen_rule(510, col_w, over(hue::I12, 0.16, ink::PAPER), 1.0), col_x, y_cols));
    for (i, m) in models().iter().enumerate() {
        let is_sel = i == sel;
        let is_hov = hovered == Some(i);
        let is_rec = i == rec;
        let on_disk = state.live.as_ref().is_some_and(|l| l.on_disk[i]);
        let chip_sz = match i { 0 => 62, 1 => 48, _ => 36 };
        let chip_ang = match i { 0 => -5.0, 1 => 4.5, _ => -3.5 };
        let sz_f = chip_sz as f32;
        let mut fig = sized(80.0, 70.0)
            .child(at(crate::pages::model::chip(chip_sz, chip_ang, scale), (80.0 - sz_f) / 2.0, (70.0 - sz_f) / 2.0));
        if is_sel {
            let rw = (76.0 * story.ring_scale).round();
            let rh = (68.0 * story.ring_scale).round();
            let ring_el = crate::pages::model::ring(13 + i as i64, rw, rh, rw * 0.5, rh * 0.5, scale);
            fig = fig.child(at(ring_el, (80.0 - rw) * 0.5, (70.0 - rh) * 0.5));
        }
        let (lbl, lbl_w) = ink_label(m.name, 10.5, scale);
        let (fig_v, unit) = m.figure_and_unit();
        let fig_el = crate::pages::model::stacked_figure_sized(
            &fig_v,
            unit,
            if on_disk { "on disk" } else { "to download" },
            16.0,
            scale,
        );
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
            .child(at(fig, (cw - 80.0) / 2.0, 8.0 + lift_y))
            .child(at(lbl, (cw - lbl_w) / 2.0, 82.0 + lift_y))
            .child(at(fig_el, (cw - 104.0).max(0.0) / 2.0, 104.0 + lift_y));

        // Measured pips + Memory compactly inside each brewer column!
        if let Some(st) = crate::model_compare::Strengths::of(m.id) {
            let pip_row = div()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .gap(z(8.0))
                .w(z(cw - 12.0))
                .child(
                    div().flex().flex_row().items_center().gap(z(4.0))
                        .child(t("En", martian(9.5, 450), hue::I10))
                        .child(crate::model_compare::pip_row(crate::model_compare::dots_share(st.english), 501 + i as i64 * 10, scale)),
                )
                .child(t(format!("{:.1} GB RAM", st.memory_gb), martian(9.5, 560), hue::I11));
            cell = cell.child(at(pip_row, 6.0, 134.0 + lift_y));
        }
        if is_rec {
            cell = cell.child(at(
                with_zoom(zoom() * 0.50, || crate::pages::model::recommended_mark(scale)),
                (cw - 104.0).max(0.0) / 2.0,
                if has_failure { 150.0 } else { 154.0 } + lift_y,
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
    let y_strip = y_cols + tile_h + 6.0;
    let (strip_el, strip_h) = model_feel_strip(preview_idx, story.feel_swipe_elapsed, col_w, scale, rest);
    body = body
        .child(at(pen_rule(530, col_w, over(hue::I12, 0.16, ink::PAPER), 1.0), col_x, y_strip))
        .child(at(enter_wrap(strip_el, story.feel_strip), col_x, y_strip + 8.0));

    let total_h = (y_strip + 8.0 + strip_h + 12.0).max(body_min_h);
    (body, total_h, Some(plate_over), None)
}

/// Honest "same sentence" strip under the model columns: re-swipes live per hovered/selected model!
fn model_feel_strip(model_idx: usize, swipe_elapsed: f64, w: f32, scale: f32, rest: bool) -> (Div, f32) {
    let m = &models()[model_idx.min(2)];
    let pace = crate::model_compare::Strengths::of(m.id)
        .map(|s| {
            if s.seconds < 0.1 {
                format!("about {:.2} s", s.seconds)
            } else {
                format!("about {:.1} s", s.seconds)
            }
        })
        .unwrap_or_else(|| "about 1.0 s".into());
    let segs: Vec<(&str, bool, bool)> = match model_idx {
        0 => vec![
            ("Hey, ", true, false),
            ("I", true, false),
            (" checked the PR and ", false, false),
            ("it looks", true, false),
            (" fine, ", true, false),
            ("but one thing ", false, false),
            ("needs", true, false),
            (" to change before merge.", false, false),
        ],
        1 => vec![
            ("Hey, ", true, false),
            ("I", true, false),
            (" checked the PR and ", false, false),
            ("it looks", true, false),
            (" fine but one thing ", false, false),
            ("needs", true, false),
            (" to change before merge", false, false),
        ],
        _ => vec![
            ("Hey, ", true, false),
            ("I", true, false),
            (" checked the PR and ", false, false),
            ("it looks", true, false),
            (" fine but one thing need to change before merge", false, false),
        ],
    };
    let head = format!("{} · {} · how it fixes the same sentence:", m.name, pace);
    let (sent, sh) = swiped_sentence(&segs, w, swipe_elapsed, 540 + model_idx as i64 * 9, scale, rest);
    let h = 18.0 + sh + 4.0;
    let d = sized(w, h)
        .child(at(t(head, caption(), hue::I10), 0.0, 0.0))
        .child(at(sent, 0.0, 17.0));
    (d, h)
}

// MARK: - Act 2b: Downloading & Loading (Big living garden hero + `MAKE IT ✻ YOURS` studio!)

const MAC_QUIET_APPS: [(&str, &str, &str, Rgb8); 5] = [
    ("com.1password.1password", "1Password", "1P", SKY),
    ("com.apple.Terminal", "Terminal", ">_", ink::INK),
    ("com.apple.Notes", "Notes", "Nt", TAN),
    ("com.tinyspeck.slackmacgap", "Slack", "Sl", ink::PINK_TEXT),
    ("com.apple.Safari", "Safari", "Sf", SKY),
];

const WIN_QUIET_APPS: [(&str, &str, &str, Rgb8); 5] = [
    ("1password.exe", "1Password", "1P", SKY),
    ("windowsterminal.exe", "Terminal", ">_", ink::INK),
    ("notepad.exe", "Notepad", "Np", TAN),
    ("slack.exe", "Slack", "Sl", ink::PINK_TEXT),
    ("msedge.exe", "Edge", "Ed", SKY),
];

fn quiet_apps_catalog() -> &'static [(&'static str, &'static str, &'static str, Rgb8); 5] {
    if crate::keys::is_mac() { &MAC_QUIET_APPS } else { &WIN_QUIET_APPS }
}

#[allow(clippy::too_many_arguments)]
fn act_downloading(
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
) -> (Div, f32, Option<Div>, Option<Div>) {
    let m = &models()[chosen(state)];
    let act_elapsed = state.live.as_ref().map_or(10.0, |l| l.act_elapsed);
    let story = sb::download(act_elapsed, rest);
    let (stage, prog) = match state.facts.activity {
        Activity::Downloading(f) => (Stage::Watering, f),
        Activity::Loading => (Stage::Warming, 1.0),
        _ => (Stage::Ready, 1.0),
    };

    // HERO LIVING GARDEN on the Living Plate (~230pt+ tall!)
    let mut plate_over = sized(win_w, plate_h + 52.0);
    let g_zoom = if compact { 0.74 } else { (plate_h / 236.0).clamp(1.02, 1.32) };
    let (g_img, g_side) = garden::garden(stage, prog, None, time, g_zoom, scale);
    let g_x = col_x + col_w * if compact { 0.62 } else { 0.66 } - g_side * 0.42;
    let g_y = plate_h - g_side + if compact { 26.0 } else { 36.0 };
    plate_over = plate_over.child(at(printed(g_side, g_side, &g_img), g_x, g_y));

    // Left of sky plate: bold display status title with generous clear air below the wordmark row!
    let lead_line = match state.facts.activity {
        Activity::Loading => ("WAKING", "IT UP"),
        _ => ("GETTING", "THE MODEL"),
    };
    let (pl_head, _) = riso_stacked_headline(lead_line.0, lead_line.1, if compact { 24.0 } else { 36.0 }, story.headline, scale);
    plate_over = plate_over.child(at(pl_head, col_x, if compact { 52.0 } else { 78.0 }));

    // Paper below: Row 1 = progress strip on warm paper; Row 2 = `MAKE IT ✻ YOURS` 3-column studio!
    let body_min_h = (desk_h - plate_h).max(290.0);
    let mut body = sized(win_w, body_min_h).bg(col(ink::PAPER));

    // Paper Row 1: progress bar / loading dots + Stop download
    let y_prog = 14.0;
    let mut prog_row = sized(col_w, 34.0);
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
            let fig = m.downloaded(prog);
            let fw = mono_w(&fig, 11.0, 0.0);
            let track_w = (col_w - lw - fw - sw - 48.0).clamp(110.0, 340.0);
            prog_row = prog_row
                .child(at(label, 0.0, 1.0))
                .child(at(crate::slip::progress_track(prog, track_w, scale), lw + 16.0, 5.0))
                .child(at(t(fig, caption(), hue::I10), lw + 16.0 + track_w + 14.0, 8.0))
                .child(at(stop, col_w - sw, 0.0));
        }
    }
    body = body.child(at(enter_wrap(prog_row, story.progress_row), col_x, y_prog));

    let y_rule = y_prog + 40.0;
    body = body.child(at(pen_rule(601, col_w, over(hue::I12, 0.16, ink::PAPER), 1.0), col_x, y_rule));

    // Studio header: `MAKE IT ✻ YOURS` (wraps cleanly on narrow!)
    let y_studio = y_rule + 12.0;
    let (sh_el, sh_h) = riso_inline_headline("MAKE IT", "YOURS", 22.0, sb::HeadlineSample::REST, scale);
    let studio_note = crate::words::w("Saved to Settings right away. Close anytime; the menu bar flower says when it's ready.");
    let mut studio_hdr_h = sh_h;
    if compact {
        let (cap_el, cap_h) = caption_para(studio_note, hue::I10, col_w, true);
        body = body
            .child(at(sh_el, col_x, y_studio))
            .child(at(cap_el, col_x, y_studio + sh_h + 3.0));
        studio_hdr_h = sh_h + 3.0 + cap_h;
    } else {
        body = body
            .child(at(sh_el, col_x, y_studio))
            .child(at(t(studio_note, caption(), hue::I10), col_x + 228.0, y_studio + 6.0));
    }

    // Live Make-It-Yours settings values
    let excluded: Vec<String> = match &state.live {
        Some(l) => l.excluded_apps.iter().map(|a| a.bundle_id.clone()).collect(),
        None => vec![quiet_apps_catalog()[0].0.to_string()],
    };
    let glossary: Vec<String> = match &state.live {
        Some(l) => l.glossary.clone(),
        None => vec!["Northwind".into(), "Figma".into()],
    };
    let placement = state.live.as_ref().map_or(Placement::BelowField, |l| l.placement);
    let place_pos = if rest {
        if placement == Placement::AboveField { 0.0 } else { 1.0 }
    } else {
        state.live.as_ref().map_or(1.0, |l| l.placement_pos)
    };
    let stamped = state.live.as_ref().map_or([None; 5], |l| l.stamped_elapsed);

    let y_cols = y_studio + studio_hdr_h + 12.0;
    let col_h = 166.0;

    // Column 1: Quiet apps (with spring-stamped authentic ink `BrushCross`!)
    let w1 = if compact { col_w } else { (col_w * 0.42).round() };
    let w2 = if compact { col_w } else { (col_w * 0.30).round() };
    let w3 = if compact { col_w } else { col_w - w1 - w2 - 36.0 };

    let mut c1 = sized(w1, col_h)
        .child(at(t("01", martian(10.0, 560), ink::PINK_TEXT), 0.0, 5.0))
        .child(at(t("where I stay quiet", brush_px(18.0, scale), hue::I12), 20.0, 0.0));
    let app_step = (w1 / 5.0).min(72.0);
    for (idx, &(bundle, name, abbr, color)) in quiet_apps_catalog().iter().enumerate() {
        let is_off = excluded.iter().any(|b| b == bundle);
        let seed = 610 + idx as i64 * 11;
        let bs = 38.0;
        let mut icon = sized(bs, bs)
            .child(at(hand_printed(seed, 0.35, bs, bs, color, seed + 2, scale), 0.0, 0.0))
            .child(at(hand_outline(seed + 1, 0.35, 0.0, bs, bs, col(hue::I12), 1.25), 0.0, 0.0));
        if is_off {
            let bounce = sb::stamp_scale(stamped[idx], rest);
            let xs = (bs * bounce).round();
            let plate = Plate { w: bs, h: bs, scale };
            let x_img = riso::cached(format!("setup-brushcross-{seed}"), &plate, || {
                dry_brush_x_rgba(ink::INK, seed, 0.14, &plate, Transform::identity())
            });
            icon = icon.child(at(printed(xs, xs, &x_img), (bs - xs) / 2.0, (bs - xs) / 2.0));
        } else {
            let aw = mono_w(abbr, 12.5, 0.0);
            icon = icon.child(at(t(abbr, martian(12.5, 560), ink::PAPER), (bs - aw) / 2.0, (bs - 12.5 * MONO_LINE) / 2.0));
        }
        let nw = mono_w(name, 9.5, 0.0);
        let mut tile = sized(app_step, 84.0)
            .child(at(icon, (app_step - bs) / 2.0, 0.0))
            .child(at(t(name, martian(9.5, 450), hue::I12), (app_step - nw) / 2.0, 42.0));
        if is_off {
            let (tag, tw) = ink_label("off", 8.5, scale);
            tile = tile.child(at(tag, (app_step - tw) / 2.0, 58.0));
        }
        c1 = c1.child(at(
            clickable(tile, &format!("quiet-{bundle}"), Act::ToggleQuietApp(bundle, name, idx)),
            idx as f32 * app_step,
            38.0,
        ));
    }
    c1 = c1.child(at(t("Click an app to turn Iris off there.", caption(), hue::I10), 0.0, 128.0));

    // Column 2: Words I keep as written (WellField + tilted InkLabel stickers!)
    let add_btn = secondary_button("Add", 28.0, Act::AddKeptWord, "add-word", scale);
    let well_w = (w2 - add_btn.1 - 8.0).max(110.0);
    let well: AnyElement = match state.live.as_ref().and_then(|l| l.word_field.as_ref()) {
        Some(f) => crate::text_field::view(f, "e.g. your name, Figma", well_w, on(Act::AddKeptWord)),
        None => crate::settings_kit::well_field("e.g. your name, Figma", well_w).into_any_element(),
    };
    let mut pills = div().flex().flex_row().flex_wrap().gap(z(6.0));
    for (i, w_str) in glossary.iter().take(5).enumerate() {
        let (lbl, _) = ink_label(&format!("{w_str} ×"), 9.5, scale);
        pills = pills.child(clickable(lbl, &format!("rm-word-{i}"), Act::RemoveKeptWord(w_str.clone())));
    }
    let c2 = sized(w2, col_h)
        .child(at(t("02", martian(10.0, 560), ink::PINK_TEXT), 0.0, 5.0))
        .child(at(t("words I keep", brush_px(18.0, scale), hue::I12), 20.0, 0.0))
        .child(at(well, 0.0, 38.0))
        .child(at(add_btn.0, well_w + 8.0, 39.0))
        .child(at(pills.w(z(w2)), 0.0, 80.0));

    // Column 3: Where it opens (`above · below` + LIVE ANIMATED MINI PANEL PREVIEW!)
    let is_above = placement == Placement::AboveField;
    let choice = |label: &str, selected: bool, seed: i64, id: &str, pl: Placement| -> AnyElement {
        let el = if selected {
            let bw = brush_w(label, 18.0);
            let (m, mpad) = marker_swipe(bw + 6.0, 6.0, seed, 0.0, scale);
            sized(bw + 10.0, 24.0)
                .child(at(m, 0.0, 15.0 - mpad))
                .child(at(t(label, brush_px(18.0, scale), hue::I12), 2.0, 0.0))
        } else {
            let tw = mono_w(label, 11.5, 0.0);
            sized(tw + 6.0, 24.0).child(at(t(label, martian(11.5, 450), hue::I10), 2.0, 4.0))
        };
        clickable(el, id, Act::SetPlacement(pl))
    };
    let preview = placement_mini_preview(w3.min(200.0), place_pos, scale);
    let c3 = sized(w3, col_h)
        .child(at(t("03", martian(10.0, 560), ink::PINK_TEXT), 0.0, 5.0))
        .child(at(t("open the panel", brush_px(18.0, scale), hue::I12), 20.0, 0.0))
        .child(at(choice("above", is_above, 631, "place-above", Placement::AboveField), 0.0, 34.0))
        .child(at(choice("below", !is_above, 632, "place-below", Placement::BelowField), 76.0, 34.0))
        .child(at(preview, 0.0, 64.0));

    if compact {
        body = body
            .child(at(enter_wrap(c1, story.studio_cols[0]), col_x, y_cols))
            .child(at(enter_wrap(c2, story.studio_cols[1]), col_x, y_cols + 150.0))
            .child(at(enter_wrap(c3, story.studio_cols[2]), col_x, y_cols + 290.0));
        return (body, y_cols + 468.0, Some(plate_over), None);
    }

    let x2 = col_x + w1 + 18.0;
    let x3 = x2 + w2 + 18.0;
    let _ = p;
    body = body
        .child(at(enter_wrap(c1, story.studio_cols[0]), col_x, y_cols))
        .child(at(vertical_pen_rule(641, col_h - 14.0, over(hue::I12, 0.14, ink::PAPER)), x2 - 9.0, y_cols + 6.0))
        .child(at(enter_wrap(c2, story.studio_cols[1]), x2, y_cols))
        .child(at(vertical_pen_rule(642, col_h - 14.0, over(hue::I12, 0.14, ink::PAPER)), x3 - 9.0, y_cols + 6.0))
        .child(at(enter_wrap(c3, story.studio_cols[2]), x3, y_cols));

    (body, (y_cols + col_h + 12.0).max(body_min_h), Some(plate_over), None)
}

/// Live spring-animated mini Iris panel popping above vs below a pen-drawn text box (`pos`: 0 = above, 1 = below).
fn placement_mini_preview(w: f32, pos: f32, scale: f32) -> Div {
    let h = 92.0;
    let box_y = 36.0;
    let box_h = 22.0;
    let panel_h = 28.0;
    let panel_y = 3.0 + pos * (box_y + box_h + 5.0 - 3.0);

    let text_well = sized(w - 12.0, box_h)
        .child(at(hand_fill(660, 0.35, w - 12.0, box_h, col(I3)), 0.0, 0.0))
        .child(at(hand_outline(661, 0.35, 0.0, w - 12.0, box_h, over(hue::I12, 0.45, ink::PAPER), 1.0), 0.0, 0.0))
        .child(at(t("hey, its look fine...", martian(9.0, 450), hue::I10), 7.0, 5.0));

    let (sw, spad) = marker_swipe(38.0, 6.0, 662, 0.0, scale);
    let mini_panel = sized(w - 20.0, panel_h)
        .bg(col(ink::PAPER))
        .child(at(sw, 6.0, 12.0 - spad))
        .child(at(t("it looks fine.", martian(9.5, 560), hue::I12), 7.0, 7.0))
        .child(at(hand_outline(663, 0.4, 0.0, w - 20.0, panel_h, col(ink::PINK_TEXT), 1.25), 0.0, 0.0));

    sized(w, h)
        .child(at(text_well, 6.0, box_y))
        .child(at(mini_panel, 10.0, panel_y))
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
) -> (Div, f32, Option<Div>, Option<Div>) {
    let act_elapsed = state.live.as_ref().map_or(10.0, |l| l.act_elapsed);
    let story = sb::try_act(act_elapsed, (time - GARDEN_T).max(0.0), rest);
    let body_min_h = (desk_h - plate_h).max(290.0);
    let (rhead, rhead_h) = running_head(p, col_w, scale);
    let y_head = if compact { 8.0 + rhead_h + 8.0 } else { 16.0 + rhead_h + 16.0 };

    let open_t = open_trigger(state);
    let open = trigger_labeled_keys(open_t);
    let (headline_el, headline_h) = riso_inline_headline("TRY", "IT ONCE", if compact { 24.0 } else { 36.0 }, story.headline, scale);

    let mut body = sized(win_w, body_min_h)
        .bg(col(ink::PAPER))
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
        let (open_before, open_after) = match open_t {
            crate::store::Trigger::Keys(_) => ("Click in the box and press", None),
            crate::store::Trigger::TapTwice(k) => ("Click in the box and tap", k.side().map(|s| format!("{s} side."))),
            crate::store::Trigger::Hold(k) => ("Click in the box and hold", k.side().map(|s| format!("{s} side."))),
        };
        let (k1, k1_h) = key_line(open_before, &key_refs(&open), open_after.as_deref(), false, col_w, scale);
        body = body.child(at(k1, col_x, y_head + headline_h + if compact { 6.0 } else { 10.0 }));
        y_box = y_head + headline_h + if compact { 6.0 + k1_h + 6.0 } else { 10.0 + k1_h + 14.0 };
    }

    body = body.child(at(enter_wrap(pbox, story.practice_box), box_x, y_box));

    // THE ONE LIVING FLOWER: Iris's rig bud sprouts right beside the practice box's bottom-left corner,
    // gazing toward the text box — teaching the real product gesture!
    if !compact
        && let Some(bud_age) = story.bud_arrived_age
    {
        let rig_size = 76.0;
        let k = rig_size / 92.0;
        let rw = (rig::CANVAS.0 as f32 * k).round();
        let rh = (rig::CANVAS.1 as f32 * k).round();
        let clock = RigClock {
            now: time,
            arrived: Some(time - bud_age),
            bloomed: None,
            wilted: None,
            full: false,
            replaced: true,
        };
        let gaze = if rest { (0.35, 0.1) } else { state.live.as_ref().map_or((0.35, 0.1), |l| l.gaze) };
        let bud_img = if rest {
            let plate = Plate { w: rw, h: rh, scale };
            let (pw, ph) = plate.px();
            riso::cached("setup-try-bud".to_string(), &plate, || {
                rig::draw_rig_gazed_at(&clock, (0.35, 0.1), None, rig_size, scale, pw, ph)
            })
        } else {
            let (pw, ph, rgba) = rig::draw_rig_gazed(&clock, gaze, None, rig_size, scale);
            riso::frame_image(pw, ph, rgba)
        };
        let foot_x = col_x + 26.0;
        let foot_y = y_box + pbox_h - 6.0;
        body = body.child(at(
            printed(rw, rh, &bud_img),
            foot_x - rig::BASE.0 as f32 * k,
            foot_y - rig::BASE.1 as f32 * k,
        ));
    }

    let mut y_after = y_box + pbox_h + if compact { 8.0 } else { 16.0 };
    if !state.shortcut_taken {
        let mut hints = Stack::new(box_w, if compact { 6.0 } else { 10.0 });
        hints.push(key_line("Tab tries each tone. Press", &return_key(), Some("to replace it."), false, box_w, scale));
        if let Some(quick_t) = quick_trigger(state) {
            let quick = trigger_labeled_keys(quick_t);
            let quick_after = keycap_side_caption(quick_t);
            hints.push(key_line("Skip the panel with Quick Fix:", &key_refs(&quick), quick_after.as_deref(), true, box_w, scale));
        }
        let (hints_el, hints_h) = hints.done();
        body = body.child(at(enter_wrap(hints_el, story.hints), box_x, y_after));
        y_after += hints_h + 10.0;
    }

    (body, (y_after + 10.0).max(body_min_h), None, None)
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

// MARK: - Act 4: Done — The 3-Scrap Taped Bento Finale + Butterfly Dotted Flight Path!

#[allow(clippy::too_many_arguments)]
fn act_done(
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
) -> (Div, f32, Option<Div>, Option<Div>) {
    let finale_t = if rest {
        10.0
    } else {
        state.live.as_ref().and_then(|l| l.finale_elapsed).unwrap_or(10.0)
    };
    let story = sb::finale(finale_t, rest);

    // Plate overlay: monumental `ALL ✻ SET` with clear air below the wordmark + full Ready garden right!
    let mut plate_over = sized(win_w, plate_h + 60.0);
    let head_sz = if compact { 28.0 } else { 52.0 };
    let (all_set, head_h) = riso_inline_headline("ALL", "SET", head_sz, story.headline, scale);
    let head_y = if compact { 52.0 } else { (plate_h * 0.27).clamp(78.0, 108.0) };
    let folio = format!("/{:02}", steps().len());
    plate_over = plate_over
        .child(at(all_set, col_x, head_y))
        .child(at(
            div().opacity(story.headline.opacity).child(t(folio, martian(if compact { 14.0 } else { 16.0 }, 560), hue::I12)),
            col_x + 2.0,
            head_y + head_h + if compact { 5.0 } else { 8.0 },
        ))
        .child(at(
            div().opacity(story.headline.opacity).child(t("Iris is ready whenever you write.", martian(if compact { 11.5 } else { 12.5 }, 450), hue::I12)),
            col_x + if compact { 38.0 } else { 44.0 },
            head_y + head_h + if compact { 7.0 } else { 11.0 },
        ));

    // Hero Ready garden (sun + full bloom + orbiting butterflies!)
    let g_zoom = if compact { 0.64 } else { (plate_h / 236.0).clamp(0.95, 1.25) };
    let (g_img, g_side) = garden::garden(Stage::Ready, 0.0, None, time, g_zoom, scale);
    let g_x = col_x + col_w - g_side + if compact { 12.0 } else { 4.0 };
    let g_y = plate_h - g_side + if compact { 20.0 } else { 28.0 };
    plate_over = plate_over.child(at(printed(g_side, g_side, &g_img), g_x, g_y));

    // Three taped paper scraps overlapping the plate's bottom edge by 24pt on desktop/wide;
    // on narrow (`compact`), Scrap 3 (Done + Open at login + Open Settings) leads FIRST in the
    // scrollable paper area right below the pinned sky plate so Done is 100% above the fold!
    let overlap = if compact { 0.0 } else { 24.0 };
    let gap = 18.0;
    let scrap_h = if compact { 196.0 } else { 268.0 };
    let (w1, w2, w3) = if compact {
        (col_w, col_w, col_w)
    } else {
        let rem = col_w - gap * 2.0;
        let a = (rem * 0.36).round();
        let b = (rem * 0.32).round();
        (a, b, rem - a - b)
    };

    // Scrap 1: "you wrote" — blush sent bubble + same keys in any app + Change keys ghost
    let sent_text = state.practice.as_deref().unwrap_or(FIXED);
    let s1_inner_w = w1 - 28.0;
    let (bubble, bh) = blush_bubble(sent_text, s1_inner_w, 751, scale);
    let open_t = open_trigger(state);
    let open = trigger_labeled_keys(open_t);
    let (krow, _) = key_row(&key_refs(&open), scale);
    let (chg, _) = crate::controls::button(
        &crate::controls::Button::ghost("Change keys").compact().id("setup-done-change-keys"),
        scale,
        on(Act::ChangeShortcut),
    );
    let s1_inner = sized(w1, scrap_h)
        .child(at(bubble, 14.0, 22.0))
        .child(at(t("Same keys in any app:", caption(), hue::I10), 14.0, (22.0 + bh + 18.0).min(scrap_h - 94.0)))
        .child(at(krow, 14.0, (22.0 + bh + 36.0).min(scrap_h - 74.0)))
        .child(at(chg, 10.0, scrap_h - 36.0));
    let scrap1 = taped_scrap(w1, scrap_h, 761, "you wrote", scale, s1_inner);

    // Scrap 2: "find me up here" — clean pen-drawn menu bar strip (NO 9:41, NO Wi-Fi text!) + pink BrushRing
    let s2_inner_w = w2 - 28.0;
    let is_mac = crate::keys::is_mac();
    let bar_diagram = menu_bar_diagram(s2_inner_w, is_mac, story.ring_p, scale);
    let tip_text = if is_mac {
        "Click the flower in your menu bar anytime to check text or open Settings."
    } else {
        "Iris lives by the clock. Drag the flower out of the ^ tray to keep it in view."
    };
    let (tip_el, _) = caption_para(tip_text, hue::I10, s2_inner_w, true);
    let s2_inner = sized(w2, scrap_h)
        .child(at(t(if is_mac { "in your menu bar" } else { "by your clock" }, brush_px(21.0, scale), hue::I12), 14.0, 22.0))
        .child(at(bar_diagram, 14.0, 62.0))
        .child(at(tip_el, 14.0, 140.0));
    let scrap2 = taped_scrap(w2, scrap_h, 762, if is_mac { "find me up here" } else { "find me here" }, scale, s2_inner);

    // Scrap 3: Open at login + Open Settings + brushed Done!
    let login_on = state.live.as_ref().is_some_and(|l| l.launch_at_login);
    let sw = crate::controls::toggle(login_on, "Open at login", scale, on(Act::LaunchAtLogin));
    let (settings_btn, _) = secondary_button("Open Settings", 30.0, Act::OpenSettings, "open-settings", scale);
    let (done_btn, done_w) = primary("Done", None, Act::Done, scale);
    let s3_inner = if compact {
        sized(w3, scrap_h)
            .child(at(t("all yours", brush_px(21.0, scale), hue::I12), 14.0, 20.0))
            .child(at(sw, 14.0, 62.0))
            .child(at(t("Open at login", body(), hue::I11), 74.0, 67.0))
            .child(at(pen_rule(765, w3 - 28.0, over(hue::I12, 0.14, ink::PAPER), 1.0), 14.0, 106.0))
            .child(at(done_btn, 14.0, 124.0))
            .child(at(settings_btn, 14.0 + done_w + 14.0, 126.0))
    } else {
        sized(w3, scrap_h)
            .child(at(t("all yours", brush_px(21.0, scale), hue::I12), 14.0, 22.0))
            .child(at(sw, 14.0, 68.0))
            .child(at(t("Open at login", body(), hue::I11), 74.0, 73.0))
            .child(at(pen_rule(765, w3 - 28.0, over(hue::I12, 0.14, ink::PAPER), 1.0), 14.0, 114.0))
            .child(at(settings_btn, 14.0, 132.0))
            .child(at(done_btn, 14.0, scrap_h - 52.0))
    };
    let scrap3 = taped_scrap(w3, scrap_h, 763, "ready to go", scale, s3_inner);

    if compact {
        // DESIGN.md: Done button in view when it opens; page scrolls cleanly below pinned plate!
        let y3 = 12.0;
        let y1 = y3 + scrap_h + 22.0;
        let y2 = y1 + scrap_h + 22.0;
        let total_body_h = (y2 + scrap_h + 26.0).max(desk_h - plate_h);
        let body = sized(win_w, total_body_h)
            .bg(col(ink::PAPER))
            .child(at(enter_wrap(scrap3, story.scraps[0]), col_x, y3))
            .child(at(enter_wrap(scrap1, story.scraps[1]), col_x, y1))
            .child(at(enter_wrap(scrap2, story.scraps[2]), col_x, y2));
        return (body, total_body_h, Some(plate_over), None);
    }

    let body_min_h = (desk_h - plate_h).max(scrap_h + 24.0);
    let body = sized(win_w, body_min_h).bg(col(ink::PAPER));

    // Front overlay places the 3 taped scraps OVER the Living Plate's bottom edge by 24pt + the butterfly flight arc!
    let mut front = sized(win_w, plate_h + body_min_h + 20.0);
    let x1 = col_x;
    let x2 = col_x + w1 + gap;
    let x3 = x2 + w2 + gap;
    let sy = plate_h - overlap;
    front = front
        .child(at(enter_wrap(scrap1, story.scraps[0]), x1, sy))
        .child(at(enter_wrap(scrap2, story.scraps[1]), x2, sy))
        .child(at(enter_wrap(scrap3, story.scraps[2]), x3, sy));

    // Dotted butterfly flight path departing cleanly from beside the bloom onto Scrap 2's flower mark!
    if story.butterfly_airborne {
        let start_pt = (g_x + g_side * 0.56, g_y + g_side * 0.44);
        let end_pt = (x2 + 14.0 + s2_inner_w - 30.0, sy + 76.0);
        let flight = butterfly_flight_overlay(win_w, plate_h + scrap_h, start_pt, end_pt, story.flight_t, time, scale, rest);
        front = front.child(at(flight, 0.0, 0.0));
    }

    (body, (scrap_h - overlap + 26.0).max(body_min_h), Some(plate_over), Some(front))
}

/// Clean pen-drawn menu bar (Mac) or taskbar tray (Windows) diagram inside Done Scrap 2 with pink BrushRing!
/// Zero `9:41` fake clock & zero `Wi-Fi` text — pure pen-inked status marks & Iris's ringed flower!
fn menu_bar_diagram(w: f32, is_mac: bool, ring_p: f32, scale: f32) -> Div {
    let h = 58.0;
    let mark = crate::menubar::mark_img(false, scale);
    let mark_x = w - 42.0;
    let mut bar = sized(w, 34.0)
        .child(at(hand_fill(770, 0.35, w, 34.0, col(hue::I1)), 0.0, 0.0))
        .child(at(hand_outline(771, 0.4, 0.0, w, 34.0, col(hue::I12), 1.2), 0.0, 0.0));
    if is_mac {
        // Three pen-inked signal arcs on the left + minimal battery outline on right (zero fake text/clock!)
        let mut wifi = Pen::new();
        wifi.m(2.0, 7.0);
        wifi.q(7.5, 1.5, 13.0, 7.0);
        wifi.m(4.5, 10.0);
        wifi.q(7.5, 6.8, 10.5, 10.0);
        bar = bar
            .child(at(drawn(16.0, 14.0, wifi, Some(1.1), col(hue::I9)), 12.0, 10.0))
            .child(at(hand_outline(773, 0.2, 0.0, 14.0, 8.0, col(hue::I9), 1.0), w - 21.0, 13.0));
    } else {
        bar = bar
            .child(at(t("^", martian(10.5, 560), hue::I10), 14.0, 10.0))
            .child(at(hand_outline(773, 0.2, 0.0, 14.0, 8.0, col(hue::I9), 1.0), w - 21.0, 13.0));
    }
    bar = bar.child(at(printed(18.0, 18.0, &mark), mark_x, 8.0));
    if ring_p > 0.05 {
        bar = bar.child(at(
            div().opacity(ring_p).child(crate::pages::model::ring(772, 34.0, 32.0, 17.0, 16.0, scale)),
            mark_x - 8.0,
            1.0,
        ));
    }
    let cap_str = if is_mac { "click here" } else { "by the clock" };
    let cap_w = mono_w(cap_str, 11.0, 0.0);
    sized(w, h)
        .child(at(bar, 0.0, 12.0))
        .child(at(
            t(cap_str, caption(), ink::PINK_TEXT),
            (w - cap_w - 4.0).max(2.0),
            48.0,
        ))
}

/// Dotted pen flight path from the Done garden down onto Scrap 2's flower mark, with one orange butterfly!
fn butterfly_flight_overlay(
    w: f32,
    h: f32,
    start: (f32, f32),
    end: (f32, f32),
    flight_t: f64,
    time: f64,
    scale: f32,
    rest: bool,
) -> Div {
    let ctrl = ((start.0 + end.0) * 0.52, start.1.min(end.1) - 34.0);
    let pt = |u: f32| -> (f32, f32) {
        let v = 1.0 - u;
        (
            v * v * start.0 + 2.0 * v * u * ctrl.0 + u * u * end.0,
            v * v * start.1 + 2.0 * v * u * ctrl.1 + u * u * end.1,
        )
    };
    let plate = Plate { w, h, scale };
    let make = || {
        let mut sh = Sheet::new(plate, 0.0, 0.0, 0.0);
        // Dotted pen path drawn up to `flight_t`
        let dots = 22usize;
        for i in 0..=dots {
            let u = i as f32 / dots as f32;
            if u > flight_t as f32 {
                break;
            }
            let (px, py) = pt(u);
            let mut pb = PathBuilder::new();
            pb.push_circle(px, py, 1.5);
            if let Some(c) = pb.finish() {
                sh.fill(&c, hue::I12, 0.55);
            }
        }
        // Single orange butterfly perched or mid-flight at `flight_t`
        let u = flight_t.clamp(0.0, 1.0) as f32;
        let (bx, by) = pt(u);
        let (nx, ny) = pt((u + 0.03).min(1.0));
        let heading = if u >= 0.99 { -22.0 } else { (ny - by).atan2(nx - bx).to_degrees() + 90.0 };
        let flap = if rest || u >= 0.99 { 0.88_f32 } else { (0.32 + 0.68 * (time * 16.0).sin().abs()) as f32 };
        let b = garden::butterfly_raw();
        let s = 28.0_f32;
        let local = Transform::from_translate(bx, by)
            .pre_rotate(heading)
            .pre_translate(-s * flap * 0.5, -s * 0.5);
        sh.sprite_at(&b.1, b.0, b.0, s * flap, s, local, 1.0);
        sh.rgba()
    };
    let img = if rest {
        riso::cached(
            format!("done-flight-{}-{}-{}-{}", w as i32, h as i32, start.0 as i32, end.0 as i32),
            &plate,
            make,
        )
    } else {
        let (pw, ph) = plate.px();
        riso::frame_image(pw, ph, make())
    };
    sized(w, h).child(at(printed(w, h, &img), 0.0, 0.0))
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

fn blush_bubble(text: &str, max_w: f32, seed: i64, scale: f32) -> (Div, f32) {
    let pad_x = 12.0;
    let pad_y = 9.0;
    let inner_w = (max_w - pad_x * 2.0).max(120.0);
    let (para_el, ph) = body_para(text, hue::I12, inner_w, false);
    let h = ph + pad_y * 2.0;
    let bubble = sized(max_w, h)
        .child(at(hand_printed(seed, 0.35, max_w, h, hue::BLUSH, seed + 3, scale), 0.0, 0.0))
        .child(at(hand_outline(seed + 1, 0.35, 0.0, max_w, h, over(ink::PINK_TEXT, 0.25, ink::PAPER), 1.0), 0.0, 0.0))
        .child(at(para_el, pad_x, pad_y));
    (bubble, h)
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
/// registration snap (pink echo settles `(+4.5pt, +2.0pt) → 0pt` onto espresso ink!).
fn riso_stacked_headline(top: &str, bottom: &str, sz: f32, snap: sb::HeadlineSample, scale: f32) -> (AnyElement, f32) {
    let up_top = top.to_uppercase();
    let up_bot = bottom.to_uppercase();
    let (t_el, tw) = display_col(&up_top, sz, hue::I12, scale);
    let (b_el, bw) = display_col(&up_bot, sz, hue::I12, scale);
    let stair = sz * 0.65;
    let star_w = STAR_ADVANCE * sz;
    let step = sz * 1.14;
    let total_w = tw.max(stair + star_w + 8.0 + bw);
    let total_h = step + line_box(sz, MONO_LINE);
    let mut e = sized(total_w + 8.0, total_h + 12.0);
    if snap.reg_alpha > 0.01 {
        let (pt, _) = display_col(&up_top, sz, ink::PINK, scale);
        let (pb, _) = display_col(&up_bot, sz, ink::PINK, scale);
        e = e
            .child(at(div().opacity(snap.reg_alpha).child(pt), snap.reg_dx, snap.dy + snap.reg_dy))
            .child(at(div().opacity(snap.reg_alpha).child(pb), stair + star_w + 8.0 + snap.reg_dx, step + snap.dy + snap.reg_dy));
    }
    e = e
        .child(at(div().opacity(snap.opacity).child(t_el), 0.0, snap.dy))
        .child(at(div().opacity(snap.opacity).child(star(sz, scale)), stair, step + sz * 0.24 + snap.dy))
        .child(at(div().opacity(snap.opacity).child(b_el), stair + star_w + 8.0, step + snap.dy));
    let label = format!("{top} {bottom}");
    (labelled(e, format!("setup-headline-{label}"), Role::Heading, label), total_h)
}

/// Single-line display headline `FIRST ✻ SECOND` with optional 2-drum Risograph registration snap.
fn riso_inline_headline(left: &str, right: &str, sz: f32, snap: sb::HeadlineSample, scale: f32) -> (AnyElement, f32) {
    let up_l = left.to_uppercase();
    let up_r = right.to_uppercase();
    let lh = line_box(sz, MONO_LINE);
    let (l_el, lw) = display_col(&up_l, sz, hue::I12, scale);
    let star_w = STAR_ADVANCE * sz;
    let (r_el, rw) = display_col(&up_r, sz, hue::I12, scale);
    let total_w = lw + 8.0 + star_w + 8.0 + rw;
    let mut e = sized(total_w + 8.0, lh + 10.0);
    if snap.reg_alpha > 0.01 {
        let (pl, _) = display_col(&up_l, sz, ink::PINK, scale);
        let (pr, _) = display_col(&up_r, sz, ink::PINK, scale);
        e = e
            .child(at(div().opacity(snap.reg_alpha).child(pl), snap.reg_dx, snap.dy + snap.reg_dy))
            .child(at(div().opacity(snap.reg_alpha).child(pr), lw + 8.0 + star_w + 8.0 + snap.reg_dx, snap.dy + snap.reg_dy));
    }
    e = e
        .child(at(div().opacity(snap.opacity).child(l_el), 0.0, snap.dy))
        .child(at(div().opacity(snap.opacity).child(star(sz, scale)), lw + 8.0, sz * 0.24 + snap.dy))
        .child(at(div().opacity(snap.opacity).child(r_el), lw + 8.0 + star_w + 8.0, snap.dy));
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

const STAR_ADVANCE: f32 = 0.579;

fn star(size: f32, scale: f32) -> Div {
    let k = size / 38.0;
    let side = 24.0 * k;
    let plate = Plate { w: side, h: side, scale };
    let img = riso::cached(format!("setup-star-{}", size as i32), &plate, || {
        let mut mask = plate.mask();
        letters::star_into(&mut mask, &plate, 12.0 * k, 12.0 * k, 12.0 * k);
        riso::flat(&plate, hue::I12, &mask, 1.0)
    });
    sized(side, side).child(at(printed(side, side, &img), (1.0 - 1.5) * k, 0.0))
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

fn arrow_left(w: f32, h: f32) -> Pen {
    let mut p = Pen::new();
    let (a, b) = ([0.0, h - 2.0], [w, h * 0.45]);
    p.m(a[0], a[1]);
    p.q(w / 2.0, -4.0, b[0], b[1]);
    p.m(b[0] - 7.0, b[1] - 5.0);
    p.l(b[0], b[1]);
    p.l(b[0] - 6.0, b[1] + 5.0);
    p
}

fn rgba_of(img: &Img) -> Vec<u8> {
    let mut v = img.as_bytes(0).map(|b| b.to_vec()).unwrap_or_default();
    for px in v.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    v
}

fn hand_note(word: &str, size: f32, seed: i64, down: bool, reach: (f32, f32), flipped: bool, scale: f32) -> (Div, f32, f32) {
    let (px, ww, wh) = letters::hand_word(word, size, seed, &[], 1.0, scale);
    let w = ww + 3.0 + reach.0;
    let h = wh.max(reach.1);
    let mut arrow = if down { pen::hand_arrow_down(reach.0, reach.1) } else { arrow_left(reach.0, reach.1) };
    if flipped {
        arrow = mirror(&arrow, reach.0);
    }
    let arrow = drawn(reach.0, reach.1, arrow, Some(1.6), col(hue::I12));
    let ay = (h - reach.1) / 2.0 + if down { reach.1 / 2.0 } else { 0.0 };
    let pad = (ww.max(wh) * 0.06).ceil() + 2.0;
    let word_el = turned(format!("setup-note-{word}-{size}-{seed}"), ww, wh, pad, -4.0, scale, move |sh| {
        sh.picture(&rgba_of(&px), ww, wh, 0.0, 0.0);
    });
    let wy = (h - wh) / 2.0;
    let e = if flipped {
        sized(w, h).child(at(arrow, 0.0, ay)).child(at(word_el, reach.0 + 3.0, wy))
    } else {
        sized(w, h).child(at(word_el, 0.0, wy)).child(at(arrow, ww + 3.0, ay))
    };
    (e, w, h)
}

fn mirror(p: &Pen, w: f32) -> Pen {
    use pen::Cmd;
    let f = |q: [f32; 2]| [w - q[0], q[1]];
    Pen(p.0.iter().map(|c| match *c {
        Cmd::M(q) => Cmd::M(f(q)),
        Cmd::L(q) => Cmd::L(f(q)),
        Cmd::Q(a, q) => Cmd::Q(f(a), f(q)),
        Cmd::C(a, b, q) => Cmd::C(f(a), f(b), f(q)),
        Cmd::Z => Cmd::Z,
    }).collect())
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

fn key_row(keys: &[(Option<&str>, &str)], scale: f32) -> (AnyElement, f32) {
    use crate::pages::shortcuts::{labeled_keycap, labeled_w};
    let mut r = div();
    let mut x = 0.0;
    for (i, (symbol, word)) in keys.iter().enumerate() {
        if i > 0 {
            x += 5.0;
        }
        r = r.child(at(labeled_keycap(word, *symbol, str_seed(word, 7), false, scale), x, 0.0));
        x += labeled_w(word, *symbol);
    }
    let spoken = keys.iter().map(|(_, w)| *w).collect::<Vec<_>>().join(" ");
    let e = r.relative().flex_none().w(z(x)).h(z(32.0));
    (labelled(e, format!("setup-keys-{spoken}"), Role::Group, spoken), x)
}

fn key_line(before: &str, keys: &[(Option<&str>, &str)], after: Option<&str>, meta: bool, w: f32, scale: f32) -> (Div, f32) {
    let (style, size, ink_c) = if meta { (caption(), 11.0, hue::I10) } else { (body(), 12.5, hue::I11) };
    let lh = size * MONO_LINE;
    let (keys_el, kw) = key_row(keys, scale);
    let bw = mono_w(before, size, 0.0);
    let aw = after.map_or(0.0, |a| 8.0 + mono_w(a, size, 0.0));
    let one = bw + 8.0 + kw + aw;
    if one <= w + 0.01 {
        let h = 32.0f32.max(lh);
        let mut e = sized(one, h)
            .child(at(t(before, style, ink_c), 0.0, (h - lh) / 2.0))
            .child(at(keys_el, bw + 8.0, (h - 32.0) / 2.0));
        if let Some(a) = after {
            e = e.child(at(t(a, style, ink_c), bw + 8.0 + kw + 8.0, (h - lh) / 2.0));
        }
        (e, h)
    } else {
        let (words, wh) = para(before, style, ink_c, w, if meta { CAPTION_PITCH } else { BODY_PITCH }, true);
        let h = wh + 6.0 + 32.0;
        let mut e = sized(w, h).child(at(words, 0.0, 0.0)).child(at(keys_el, 0.0, wh + 6.0));
        if let Some(a) = after {
            e = e.child(at(t(a, style, ink_c), kw + 8.0, wh + 6.0 + (32.0 - lh) / 2.0));
        }
        (e, h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{KeyCombo, SingleKey, Trigger};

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
    fn keycap_side_caption_uses_plain_words() {
        assert_eq!(keycap_side_caption(Trigger::Keys(KeyCombo::OPEN)), None);
        assert_eq!(
            keycap_side_caption(Trigger::TapTwice(SingleKey::LeftControl)),
            Some("left side".to_string())
        );
        assert_eq!(
            keycap_side_caption(Trigger::Hold(SingleKey::RightOption)),
            Some("hold, right side".to_string())
        );
        assert_eq!(
            keycap_side_caption(Trigger::Hold(SingleKey::Fn)),
            Some("hold".to_string())
        );
    }

    #[test]
    fn live_hello_only_shows_for_brand_new_users() {
        let base_live = Live {
            chosen: 0,
            recommended: 0,
            on_disk: [false; 3],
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
            stamped_elapsed: [None; 5],
            placement_pos: 1.0,
            finale_elapsed: None,
            excluded_apps: vec![],
            glossary: vec![],
            placement: Placement::BelowField,
            word_field: None,
            rest_pose: false,
        };
        let fresh = SetupState {
            id: "live",
            facts: Facts::new(false, false),
            shortcut_taken: false,
            practice: None,
            live: Some(base_live.clone()),
        };
        assert_eq!(station_of(&fresh), Station::Hello);

        let returning = SetupState {
            id: "live",
            facts: Facts { finished_before: true, ..Facts::new(false, true) },
            shortcut_taken: false,
            practice: None,
            live: Some(base_live.clone()),
        };
        assert_eq!(station_of(&returning), Station::Allow);

        let granted_beat = SetupState {
            id: "live",
            facts: Facts::new(true, false),
            shortcut_taken: false,
            practice: None,
            live: Some(Live { intro_done: true, allow_just_granted: true, ..base_live }),
        };
        assert_eq!(station_of(&granted_beat), Station::Allow);
    }
}
