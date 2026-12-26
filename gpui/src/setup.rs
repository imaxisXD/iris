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

use crate::hotkey::ListenerStatus;
use crate::letters;
use crate::move_in::{Stage, There, Why};
use crate::parts::*;
use crate::pen::{self, Pen};
use crate::raster::Sheet;
use crate::rig::{self, RigClock, curve};
use crate::riso::{self, Img, Plate, Rgb8, col, hue, ink, over, str_seed};
use crate::setup_sky;
use crate::setup_storyboard as sb;

#[path = "setup_allow_apps.rs"]
pub mod allow_apps;
#[path = "setup_move.rs"]
mod move_page;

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
    /// The same as `NoRoom`, on the drive the person chose for the model.
    NoRoomOn { drive: String, needed: String, free: String },
    /// The chosen drive isn't connected.
    Away { drive: String },
    /// Its format can't hold a file as big as the model.
    CantHold { drive: String },
    /// Iris can't write to it.
    NotAllowed { drive: String },
    Other,
}

impl Failure {
    /// It's about the drive the person chose: the way past it is another place.
    pub fn about_the_drive(&self) -> bool {
        matches!(self, Failure::NoRoomOn { .. } | Failure::Away { .. } | Failure::CantHold { .. } | Failure::NotAllowed { .. })
    }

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
            Failure::NoRoomOn { drive, needed, free } if needed.is_empty() || free.is_empty() => {
                format!(
                    "There isn't enough room on {} for the model. Free up some space there, or choose another place.",
                    crate::place::display_name(drive)
                )
            }
            Failure::NoRoomOn { drive, needed, free } => {
                format!(
                    "The model needs {needed} free, and {} has {free}. Free up some space there, or choose another place.",
                    crate::place::display_name(drive)
                )
            }
            Failure::Away { drive } => crate::place::away_sentence(drive),
            Failure::CantHold { drive } => {
                format!("{} Choose another place, or a smaller model.", crate::place::Refusal::CantHold { drive: drive.clone() }.sentence())
            }
            Failure::NotAllowed { drive } => {
                format!("Iris isn't allowed to save to {} Choose another place.", crate::place::with_period(&crate::place::display_name(drive)))
            }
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
            Failure::NoRoomOn { .. } => "no room for my model",
            Failure::Away { .. } => crate::place::AWAY_LEAD,
            Failure::CantHold { .. } => "that drive can't hold my model",
            Failure::NotAllowed { .. } => "not allowed on that drive",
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
    /// Seconds the model has been loading.
    pub loading_for: Option<f32>,
    pub tried: bool,
    pub finished_before: bool,
    pub back_from_settings_untrusted: bool,
    /// This Mac asks app by app (`app_access`): the Allow step is the page for that.
    pub app_by_app: bool,
    /// Iris runs from its download: moving it to Applications comes before any step.
    pub move_in: Option<crate::move_in::Stage>,
}

impl Facts {
    const fn new(trusted: bool, model_on_disk: bool) -> Facts {
        Facts {
            trusted,
            model_on_disk,
            activity: Activity::None,
            loading_for: None,
            tried: false,
            finished_before: false,
            back_from_settings_untrusted: false,
            app_by_app: false,
            move_in: None,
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
        self.current().is_none() && self.0.move_in.is_none()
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
pub fn garden_stage(g: GardenStage) -> crate::garden::Stage {
    use crate::garden::Stage;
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
    /// Whether macOS lets a tap twice or a hold through to Iris.
    pub listener: ListenerStatus,
    /// The practice box's text, when Iris has replaced it.
    pub practice: Option<String>,
    /// On the Allow page for Macs that ask app by app: `Only some apps` is chosen. It decides what
    /// Iris explains, never what the Mac was told: that's only known from the Mac.
    pub only_some: bool,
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
    /// Seconds since `Every app` or `Only some apps` was chosen.
    pub reach_elapsed: f64,
    /// Seconds since `Move to Applications` was pressed.
    pub move_elapsed: Option<f64>,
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
    /// The error band as it opens, stands or closes (`None`: nothing wrong and nothing closing).
    pub band: Option<sb::BandNow<BandSays>>,
}

/// What a button or interactive tile in the live setup window asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    FinishIntro,
    HoverStartCta(bool),
    PokeFlower,
    PickDemoTone(usize),
    /// Move Iris to Applications and open it there (or open the newer one that's there).
    MoveIn,
    /// Carry on from the download, until Iris is next opened.
    NotNow,
    OpenSystemSettings,
    /// `Every app` (false) or `Only some apps` (true).
    PickReach(bool),
    Relaunch,
    Download,
    StopDownload,
    TryAgain,
    OpenStorage,
    /// Change where the model is kept (the folder picker).
    ChangePlace,
    Use(usize),
    HoverModel(Option<usize>),
    ReplayAct,
    PickYoursFeature(usize),
    ToggleYoursTour,
    PickYoursTone(usize),
    ChangeShortcut,
    /// System Settings, at the switch that lets a tap twice or a hold through.
    OpenInputMonitoring,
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
    let s = |id, facts| SetupState { id, facts, shortcut_taken: false, listener: ListenerStatus::Ready, practice: None, only_some: false, live: None };
    vec![
        s("0-hello", f(false, false)),
        // Opened from the download, before anything else.
        s("0-move", Facts { move_in: Some(Stage::Asking(There::Room)), ..f(false, false) }),
        s("0-move-older", Facts { move_in: Some(Stage::Asking(There::Older)), ..f(false, false) }),
        s("0-move-newer", Facts { move_in: Some(Stage::Asking(There::Newer)), ..f(false, false) }),
        s("0-move-moving", Facts { move_in: Some(Stage::Moving(There::Room)), ..f(false, false) }),
        s("0-move-not-allowed", Facts { move_in: Some(Stage::Stuck(There::Room, Why::NotAllowed)), ..f(false, false) }),
        s("0-move-no-room", Facts { move_in: Some(Stage::Stuck(There::Room, Why::NoRoom)), ..f(false, false) }),
        s("0-move-other-app", Facts { move_in: Some(Stage::Stuck(There::Room, Why::OtherApp)), ..f(false, false) }),
        s("0-move-still-open", Facts { move_in: Some(Stage::Stuck(There::Older, Why::StillOpen)), ..f(false, false) }),
        s("0-move-failed", Facts { move_in: Some(Stage::Stuck(There::Room, Why::Failed)), ..f(false, false) }),
        s("1-allow", f(false, false)),
        s("1-allow-stuck", Facts { back_from_settings_untrusted: true, ..f(false, false) }),
        s("1-allow-returning", Facts { finished_before: true, ..f(false, true) }),
        // Macs that ask app by app.
        s("1-allow-apps", Facts { app_by_app: true, ..f(false, false) }),
        SetupState { only_some: true, ..s("1-allow-apps-some", Facts { app_by_app: true, ..f(false, false) }) },
        s("1-allow-apps-stuck", Facts { app_by_app: true, back_from_settings_untrusted: true, ..f(false, false) }),
        SetupState { only_some: true, ..s("1-allow-apps-some-stuck", Facts { app_by_app: true, back_from_settings_untrusted: true, ..f(false, false) }) },
        s("1-allow-apps-returning", Facts { app_by_app: true, finished_before: true, ..f(false, true) }),
        s("2-model", f(true, false)),
        s("2-downloading", Facts { activity: Activity::Downloading(0.37), ..f(true, false) }),
        s("2-loading", Facts { activity: Activity::Loading, ..f(true, false) }),
        s("2-loading-late", Facts { activity: Activity::Loading, loading_for: Some(30.0), ..f(true, false) }),
        s("2-no-room", Facts { activity: Activity::Failed(Failure::NoRoom { needed: Cow::Borrowed("6.2 GB"), free: Cow::Borrowed("3.1 GB") }), ..f(true, false) }),
        s("2-offline", Facts { activity: Activity::Failed(Failure::Offline), ..f(true, false) }),
        // The model kept on another drive: the line under the headline names it, and what's wrong
        // with that drive is said with the way past it (another place).
        s("2-model-drive", f(true, false)),
        s("2-away", Facts { activity: Activity::Failed(Failure::Away { drive: "Samsung T7".into() }), ..f(true, false) }),
        s("2-no-room-drive", Facts { activity: Activity::Failed(Failure::NoRoomOn { drive: "Samsung T7".into(), needed: "5.3 GB".into(), free: "3.1 GB".into() }), ..f(true, false) }),
        s("2-cant-hold", Facts { activity: Activity::Failed(Failure::CantHold { drive: "Samsung T7".into() }), ..f(true, false) }),
        s("2-not-allowed", Facts { activity: Activity::Failed(Failure::NotAllowed { drive: "Samsung T7".into() }), ..f(true, false) }),
        s("2-returning", Facts { finished_before: true, ..f(true, false) }),
        s("3-try", Facts { activity: Activity::Ready, ..f(true, true) }),
        SetupState {
            id: "3-try-shortcut-taken",
            facts: Facts { activity: Activity::Ready, ..f(true, true) },
            shortcut_taken: true,
            listener: ListenerStatus::Ready,
            practice: None,
            only_some: false,
            live: None,
        },
        // The keys that open Iris work; Quick Fix, tapped twice, waits for Input Monitoring.
        SetupState {
            listener: ListenerStatus::NeedsInputMonitoring,
            ..s("3-try-input-monitoring", Facts { activity: Activity::Ready, ..f(true, true) })
        },
        SetupState {
            id: "done",
            facts: Facts { activity: Activity::Ready, tried: true, ..f(true, true) },
            shortcut_taken: false,
            listener: ListenerStatus::Ready,
            practice: Some(FIXED.into()),
            only_some: false,
            live: None,
        },
    ]
}

/// Extra tooling-only snapshot states (e.g., download stopped, long accented drive name, and
/// `/break-ui` worst-case fixtures) that aren't in the canonical `states()` vector.
#[cfg(feature = "tooling")]
fn extra_scene_state(id: &str) -> Option<SetupState> {
    let f = Facts::new;
    let s = |id, facts| SetupState { id, facts, shortcut_taken: false, listener: ListenerStatus::Ready, practice: None, only_some: false, live: None };
    match id {
        "2-stopped" => Some(s("2-stopped", Facts { activity: Activity::Failed(Failure::Stopped), ..f(true, false) })),
        "2-long-drive" => Some(s(
            "2-long-drive",
            Facts {
                activity: Activity::Failed(Failure::NoRoomOn {
                    drive: "Mélanie’s Extreme SSD (2 TB)".into(),
                    needed: "5.3 GB".into(),
                    free: "3.1 GB".into(),
                }),
                ..f(true, false)
            },
        )),
        "break-long-drive" => Some(s(
            "break-long-drive",
            Facts {
                activity: Activity::Failed(Failure::NoRoomOn {
                    drive: "Aleksandra Wiśniewska-Kowalczyk’s External NVMe SSD".into(),
                    needed: "12,840.5 GB".into(),
                    free: "1,024.8 GB".into(),
                }),
                ..f(true, false)
            },
        )),
        "break-unbreakable-path" => Some(s(
            "break-unbreakable-path",
            Facts {
                activity: Activity::Failed(Failure::NotAllowed {
                    drive: "~/Documents/Projects/northwind-industries-holdings/Q3_Board_Deck_FINAL_v12/Iris Models".into(),
                }),
                ..f(true, false)
            },
        )),
        "break-cjk-viet-emoji" => Some(s(
            "break-cjk-viet-emoji",
            Facts {
                activity: Activity::Failed(Failure::NoRoomOn {
                    drive: "👩🏽‍💻 Đặng Thị Ngọc Hân — 王秀英のバックアップドライブ (2 TB)".into(),
                    needed: "5.3 GB".into(),
                    free: "3.1 GB".into(),
                }),
                ..f(true, false)
            },
        )),
        "break-tiny-one-char" => Some(s(
            "break-tiny-one-char",
            Facts { activity: Activity::Failed(Failure::CantHold { drive: "D".into() }), ..f(true, false) },
        )),
        "break-special-chars" => Some(s(
            "break-special-chars",
            Facts { activity: Activity::Failed(Failure::Away { drive: "<Backup> & **Models**".into() }), ..f(true, false) },
        )),
        "break-empty-figures" => Some(s(
            "break-empty-figures",
            Facts {
                activity: Activity::Failed(Failure::NoRoomOn { drive: "Samsung T7".into(), needed: "".into(), free: "".into() }),
                ..f(true, false)
            },
        )),
        "break-max-shortcut" => Some(SetupState {
            id: "break-max-shortcut",
            facts: Facts { activity: Activity::Ready, ..f(true, true) },
            shortcut_taken: true,
            listener: ListenerStatus::Ready,
            practice: None,
            only_some: false,
            live: None,
        }),
        // Both shortcuts are tapped or held, so the page's own keys don't work either.
        "3-try-input-monitoring-both" => Some(SetupState {
            listener: ListenerStatus::NeedsInputMonitoring,
            ..s("3-try-input-monitoring-both", Facts { activity: Activity::Ready, ..f(true, true) })
        }),
        "3-try-reopen" => Some(SetupState {
            listener: ListenerStatus::NeedsRelaunch,
            ..s("3-try-reopen", Facts { activity: Activity::Ready, ..f(true, true) })
        }),
        _ => None,
    }
}

/// The headless scene for the state named `id` (`setup-<id>`).
#[cfg(feature = "tooling")]
pub fn scene(id: &str, scale: f32) -> Option<Div> {
    let state = states().into_iter().find(|s| s.id == id).or_else(|| extra_scene_state(id))?;
    Some(window_sized(&state, crate::settings::asked_size(), scale))
}

thread_local! {
    /// Where the model is kept, as the live window last read it (`live_place::shown`).
    static PLACE: std::cell::RefCell<Option<crate::live_place::Shown>> = const { std::cell::RefCell::new(None) };
}

/// The live window says where the model is kept, before it draws.
pub fn set_place(place: crate::live_place::Shown) {
    PLACE.with(|p| *p.borrow_mut() = Some(place));
}

/// Where the model is kept, for `state`: the live window's, or a snapshot's by its name.
fn place_for(state: &SetupState) -> crate::live_place::Shown {
    use crate::live_place::Shown;
    match state.id {
        "live" => PLACE.with(|p| p.borrow().clone()).unwrap_or_else(Shown::usual),
        "2-model-drive" | "2-away" | "2-no-room-drive" | "2-cant-hold" | "2-not-allowed" => Shown::scene("drive").unwrap_or_else(Shown::usual),
        "2-long-drive" => Shown {
            label: "Mélanie’s Extreme SSD (2 TB)".into(),
            usual: false,
            free: Some("3.1 GB free".into()),
            state: crate::live_place::State::Normal,
        },
        #[cfg(feature = "tooling")]
        "break-long-drive" => Shown {
            label: "Aleksandra Wiśniewska-Kowalczyk’s External NVMe SSD".into(),
            usual: false,
            free: Some("1,024.8 GB free".into()),
            state: crate::live_place::State::Normal,
        },
        #[cfg(feature = "tooling")]
        "break-unbreakable-path" => Shown {
            label: "~/Documents/Projects/northwind-industries-holdings/Q3_Board_Deck_FINAL_v12/Iris Models".into(),
            usual: false,
            free: Some("48 GB free".into()),
            state: crate::live_place::State::Normal,
        },
        #[cfg(feature = "tooling")]
        "break-cjk-viet-emoji" => Shown {
            label: "👩🏽‍💻 Đặng Thị Ngọc Hân — 王秀英のバックアップドライブ (2 TB)".into(),
            usual: false,
            free: Some("3.1 GB free".into()),
            state: crate::live_place::State::Normal,
        },
        #[cfg(feature = "tooling")]
        "break-tiny-one-char" => Shown {
            label: "D".into(),
            usual: false,
            free: Some("0 MB free".into()),
            state: crate::live_place::State::Normal,
        },
        #[cfg(feature = "tooling")]
        "break-special-chars" => Shown {
            label: "<Backup> & **Models**".into(),
            usual: false,
            free: None,
            state: crate::live_place::State::Normal,
        },
        _ => std::env::var("IRIS_PLACE_STATE")
            .ok()
            .and_then(|n| Shown::scene(&n))
            .unwrap_or_else(Shown::usual),
    }
}

/// The model step's one line: it downloads once, and where it's kept.
pub fn intro_line(returning: bool, place: &crate::live_place::Shown) -> String {
    if place.is_moving() {
        return place.line();
    }
    let label = crate::place::display_name(&place.label);
    if returning {
        format!("Model missing on {} Pick one to download.", crate::place::with_period(&label))
    } else {
        format!("Downloads once. Kept on {}", crate::place::with_period(&label))
    }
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
    #[cfg(feature = "tooling")]
    if state.id == "break-max-shortcut" {
        use crate::store::{KeyCombo, Trigger, carbon};
        return Trigger::Keys(KeyCombo {
            key_code: 0x31, // Space
            modifiers: carbon::CONTROL | carbon::OPTION | carbon::SHIFT | carbon::CMD,
        });
    }
    #[cfg(feature = "tooling")]
    if state.id == "3-try-input-monitoring-both" {
        return crate::store::Trigger::TapTwice(crate::store::SingleKey::RightOption);
    }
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

// MARK: - What's wrong now (the error band's words and buttons, `setup_error.rs`)

/// Which problem the band is about, which says what the page under it changes to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Trouble {
    /// Before setup: Iris couldn't be moved to Applications.
    Move,
    /// Step 1: the switch is on and Iris still can't read text.
    Stuck,
    /// Step 2: the folder just picked can't be used; the page's own Download still can.
    Refused,
    /// Step 2: the download or the chosen drive failed.
    Failed,
    /// Step 3: another app has the shortcut.
    Keys,
    /// Step 3: macOS isn't letting a tap twice or a hold through.
    Listener,
}

/// A button in the band: its words, its id, a pen glyph before them, what it does.
#[derive(Clone, PartialEq, Debug)]
pub struct BandButton {
    pub title: Cow<'static, str>,
    pub id: Cow<'static, str>,
    pub icon: Option<&'static str>,
    pub act: Act,
}

/// Everything the band says, kept as plain words so it can go on being drawn while it closes.
#[derive(Clone, PartialEq, Debug)]
pub struct BandSays {
    pub trouble: Trouble,
    pub lead: String,
    pub sentence: String,
    pub primary: BandButton,
    pub links: Vec<BandButton>,
}

type BandNow = sb::BandNow<BandSays>;

impl sb::SameProblem for BandSays {
    fn same_problem(&self, other: &Self) -> bool {
        self.trouble == other.trouble && self.lead == other.lead
    }
}

/// The problem to show on this step, if there is one.
pub fn band_says(state: &SetupState) -> Option<BandSays> {
    let primary = |title: Cow<'static, str>, icon: Option<&'static str>, act: Act| BandButton { id: format!("setup-{title}").into(), title, icon, act };
    let link = |title: &'static str, id: &'static str, act: Act| BandButton { title: title.into(), id: id.into(), icon: None, act };
    match station_of(state) {
        Station::Move => {
            let Some(Stage::Stuck(_, why)) = state.facts.move_in else { return None };
            let (lead, sentence) = move_page::trouble(why);
            Some(BandSays {
                trouble: Trouble::Move,
                lead: lead.into(),
                sentence: sentence.into(),
                primary: primary("Try again".into(), None, Act::MoveIn),
                links: vec![link("Not now", "setup-not-now", Act::NotNow)],
            })
        }
        Station::Allow if state.facts.back_from_settings_untrusted && state.facts.app_by_app => Some(BandSays {
            trouble: Trouble::Stuck,
            lead: "i'm not allowed in yet".into(),
            sentence: "Your Mac still says no. There are three things to press in System Settings, and all three count.".into(),
            primary: primary("Open System Settings".into(), None, Act::OpenSystemSettings),
            links: vec![link("Set up later", "setup-later", Act::Later)],
        }),
        Station::Allow if state.facts.back_from_settings_untrusted => Some(BandSays {
            trouble: Trouble::Stuck,
            lead: "the switch is on, but I can't see it".into(),
            sentence: "macOS kept an old permission, so turning the switch on isn't enough. The three steps below fix it.".into(),
            primary: primary("Open System Settings".into(), None, Act::OpenSystemSettings),
            links: vec![link("Set up later", "setup-later", Act::Later)],
        }),
        Station::Model => {
            let place = place_for(state);
            if let Activity::Failed(reported) = &state.facts.activity {
                let failure = if *reported == Failure::NotDownloaded { &Failure::Other } else { reported };
                let (lead, sentence) = match &place.state {
                    crate::live_place::State::Bad { lead, sentence, refused_pick: true } => (
                        lead.clone(),
                        format!(
                            "{sentence} Nothing changed. It still goes on {}",
                            crate::place::with_period(&crate::place::display_name(&place.label))
                        ),
                    ),
                    _ => {
                        let s = if let Failure::NoRoom { .. } = failure {
                            format!("{} Iris tries again by itself once there's room.", failure.next_step())
                        } else {
                            failure.next_step()
                        };
                        (failure.lead().into(), s)
                    }
                };
                let (main, other) = match failure {
                    Failure::NoRoom { .. } => (
                        primary("Open Storage Settings".into(), None, Act::OpenStorage),
                        Some(link("Choose another place", "setup-place", Act::ChangePlace)),
                    ),
                    Failure::Stopped => (primary("Quit and reopen Iris".into(), None, Act::Relaunch), None),
                    f if f.about_the_drive() => (
                        primary("Choose another place".into(), None, Act::ChangePlace),
                        Some(link("Try again", "setup-drive-again", Act::TryAgain)),
                    ),
                    _ => (primary("Try again".into(), None, Act::TryAgain), None),
                };
                return Some(BandSays {
                    trouble: Trouble::Failed,
                    lead,
                    sentence,
                    primary: main,
                    links: other.into_iter().chain([link("Set up later", "setup-later", Act::Later)]).collect(),
                });
            }
            let crate::live_place::State::Bad { lead, sentence, refused_pick } = &place.state else { return None };
            Some(BandSays {
                trouble: Trouble::Refused,
                lead: lead.clone(),
                sentence: if *refused_pick {
                    format!(
                        "{sentence} Nothing changed. It still goes on {}",
                        crate::place::with_period(&crate::place::display_name(&place.label))
                    )
                } else {
                    sentence.clone()
                },
                primary: primary(download_title(chosen(state)).into(), Some("arrow.down"), Act::Download),
                links: vec![link("Choose another place", "setup-place", Act::ChangePlace)],
            })
        }
        Station::TryIt if state.shortcut_taken => Some(BandSays {
            trouble: Trouble::Keys,
            lead: if macos_has_keys() { "macOS uses these keys" } else { "another app took these keys" }.into(),
            sentence: format!(
                "{} is in use by {}. Pick other keys, then come back.",
                spoken_trigger(open_trigger(state)),
                if macos_has_keys() { "macOS, so it may not open Iris" } else { "another app, so it can't open Iris" }
            ),
            primary: primary("Change shortcut".into(), None, Act::ChangeShortcut),
            links: vec![link("Set up later", "setup-later", Act::Later)],
        }),
        // Keys something else has come first: nothing here can be tried until they're changed.
        Station::TryIt => {
            let out = not_reaching(open_trigger(state), quick_trigger(state))?;
            let (sentence, main) = match state.listener {
                ListenerStatus::NeedsInputMonitoring => (
                    format!(
                        "{} Iris turned on under Input Monitoring. Not listed? Press + and choose Iris. It notices when keys are pressed, never what you type.",
                        out.needs()
                    ),
                    primary("Open System Settings".into(), None, Act::OpenInputMonitoring),
                ),
                ListenerStatus::NeedsRelaunch => (
                    format!("{} Iris to reopen before your Mac lets it through. Setup carries on from here.", out.needs()),
                    primary("Quit and reopen Iris".into(), None, Act::Relaunch),
                ),
                // Without the permission from step 1 this step isn't showing, and Windows brings
                // its own listener back.
                ListenerStatus::Ready | ListenerStatus::NeedsAccessibility | ListenerStatus::Unavailable => return None,
            };
            let mut links = vec![link("Change shortcut", "setup-change-shortcut", Act::ChangeShortcut)];
            // With only Quick Fix out, the step can still be done: no way out is offered.
            if out.open.is_some() {
                links.push(link("Set up later", "setup-later", Act::Later));
            }
            Some(BandSays { trouble: Trouble::Listener, lead: out.lead().into(), sentence, primary: main, links })
        }
        _ => None,
    }
}

/// The shortcuts that need macOS to let a tap twice or a hold through.
struct NotReaching {
    open: Option<crate::store::Trigger>,
    quick: Option<crate::store::Trigger>,
}

fn not_reaching(open: crate::store::Trigger, quick: Option<crate::store::Trigger>) -> Option<NotReaching> {
    let out = NotReaching { open: Some(open).filter(|t| t.needs_tap_listener()), quick: quick.filter(|t| t.needs_tap_listener()) };
    (out.open.is_some() || out.quick.is_some()).then_some(out)
}

impl NotReaching {
    fn lead(&self) -> &'static str {
        match (self.open, self.quick) {
            (Some(_), Some(_)) => "your shortcuts don't reach me yet",
            (Some(_), None) => "your shortcut doesn't reach me yet",
            _ => "quick fix doesn't reach me yet",
        }
    }

    /// Who needs what comes next: "Quick Fix (left control twice) needs".
    fn needs(&self) -> String {
        let spoken = |t| {
            let s = spoken_trigger(t);
            s.strip_prefix("Hold ").map_or(s.clone(), |k| format!("hold {k}"))
        };
        match (self.open, self.quick) {
            (Some(_), Some(_)) => "Both your shortcuts need".into(),
            (Some(o), None) => format!("Opening Iris ({}) needs", spoken(o)),
            (None, Some(q)) => format!("Quick Fix ({}) needs", spoken(q)),
            (None, None) => String::new(),
        }
    }
}

/// Whether it's macOS itself, not an app, that answers to the Open shortcut.
fn macos_has_keys() -> bool {
    crate::hotkey::conflicts()[0].is_some_and(|c| c.by == crate::hotkey::Holder::System)
}

fn download_title(model: usize) -> String {
    format!("Download {}", models()[model].name.to_lowercase())
}

/// The band as it stands: where the live window has it, else open and still.
fn band_now(state: &SetupState) -> Option<BandNow> {
    match state.live.as_ref().and_then(|l| l.band.clone()) {
        Some(b) => Some(b),
        None => band_says(state).map(BandNow::shown),
    }
}

/// Whether `st`'s own page makes room for this problem (a band still closing over a step that has
/// already changed is drawn by `render_page` instead).
fn hosts(st: Station, trouble: Trouble) -> bool {
    matches!(
        (st, trouble),
        (Station::Move, Trouble::Move) | (Station::Allow, Trouble::Stuck) | (Station::Model, Trouble::Refused | Trouble::Failed) | (Station::TryIt, Trouble::Keys | Trouble::Listener)
    )
}

/// The band this step's page makes room for, and how far open it is (0 when there's none).
fn hosted_band(state: &SetupState, st: Station) -> (Option<BandNow>, f32) {
    let b = band_now(state).filter(|b| hosts(st, b.says.trouble));
    let open = b.as_ref().map_or(0.0, |b| b.frame.open);
    (b, open)
}

/// A button as it's drawn, with nothing behind it: on a band that's closing, or on the version of
/// the page that's on its way out. It keeps its look and can't be pressed or read out twice.
fn still_button(b: &crate::controls::Button, scale: f32) -> (AnyElement, f32) {
    let w = b.width();
    (crate::controls::button_face(b, crate::interact::Interaction::default(), false, scale).into_any_element(), w)
}

fn button_or_still(b: &crate::controls::Button, alive: bool, a: Act, scale: f32) -> (AnyElement, f32) {
    if alive { crate::controls::button(b, scale, on(a)) } else { still_button(b, scale) }
}

impl BandButton {
    fn primary(&self, alive: bool, scale: f32) -> (AnyElement, f32) {
        let mut b = crate::controls::Button::primary(self.title.as_ref()).id(self.id.as_ref());
        if let Some(i) = self.icon {
            b = b.icon(i);
        }
        button_or_still(&b, alive, self.act.clone(), scale)
    }
    fn link(&self, alive: bool, scale: f32) -> (AnyElement, f32) {
        let b = crate::controls::Button::ghost(self.title.as_ref()).compact().id(self.id.as_ref());
        let (el, w) = button_or_still(&b, alive, self.act.clone(), scale);
        (el, w.max(crate::setup_error::ghost_link_w(&self.title)))
    }
}

/// How tall the band is once it's open, gliding from the problem said before it.
fn band_full_h(b: &BandNow, col_x: f32, col_w: f32, compact: bool) -> f32 {
    let h = |s: &BandSays| {
        let prim = crate::controls::Button::primary(s.primary.title.as_ref());
        let prim = s.primary.icon.map_or(prim.clone(), |i| prim.icon(i)).width();
        let links: Vec<f32> = s
            .links
            .iter()
            .map(|l| crate::controls::Button::ghost(l.title.as_ref()).compact().width().max(crate::setup_error::ghost_link_w(&l.title)))
            .collect();
        crate::setup_error::band_h(&s.lead, &s.sentence, prim, &links, col_x, col_w, compact)
    };
    sb::mix(b.before.as_ref().map_or(0.0, |s| h(s)), h(&b.says), if b.before.is_some() { b.frame.swap } else { 1.0 })
}

/// The band drawn at this moment. `keeps_primary`: the page draws the main button itself.
#[allow(clippy::too_many_arguments)]
fn draw_band(b: &BandNow, keeps_primary: bool, win_w: f32, col_x: f32, col_w: f32, compact: bool, scale: f32) -> crate::setup_error::BandLaid {
    let s = &b.says;
    let (prim, prim_w) = s.primary.primary(b.alive, scale);
    let before_h = b.before.as_ref().map(|s| band_full_h(&BandNow::shown(s.clone()), col_x, col_w, compact));
    crate::setup_error::error_band(
        crate::setup_error::BandSpec {
            lead: &s.lead,
            sentence: &s.sentence,
            primary: ((!keeps_primary).then_some(prim), prim_w),
            links: s.links.iter().map(|l| l.link(b.alive, scale)).collect(),
            frame: b.frame,
            before_h,
            alive: b.alive,
        },
        win_w,
        col_x,
        col_w,
        compact,
        scale,
    )
}

/// A headline between two sizes: the bigger one's own print scaled down, so its star and pink
/// echo are never printed again for every size on the way.
fn headline_between(a: f32, b: f32, k: f32, draw: impl Fn(f32) -> (AnyElement, f32)) -> AnyElement {
    let sz = sb::mix(a, b, k);
    if k <= 0.0 || k >= 1.0 || a == b {
        return draw(sz).0;
    }
    let big = a.max(b);
    with_zoom(zoom() * sz / big, || draw(big)).0
}

/// Height of `riso_stacked_headline` at `sz`.
fn stacked_h(sz: f32) -> f32 {
    sz * 1.14 + line_box(sz, MONO_LINE)
}

/// Two versions of one part of the page (`before` without the band, `after` with it), the first
/// gone before the second comes; only the one that shows is there at either end.
fn traded(f: Option<&sb::BandFrame>, before: impl FnOnce() -> AnyElement, after: impl FnOnce() -> AnyElement) -> Vec<AnyElement> {
    let Some(f) = f.filter(|f| f.open > 0.0) else { return vec![before()] };
    if f.open >= 1.0 {
        return vec![after()];
    }
    let mut out = vec![];
    if f.page_before() > 0.0 {
        out.push(faded(before(), f.page_before()).into_any_element());
    }
    if f.page_after() > 0.0 {
        out.push(faded(after(), f.page_after()).into_any_element());
    }
    out
}

/// How red the step's own name is with this band on its page. A refused folder isn't the step's
/// trouble: its name stays as it was.
fn red_step(band: &Option<BandNow>) -> Option<f32> {
    band.as_ref().filter(|b| b.says.trouble != Trouble::Refused).map(|b| b.frame.open)
}

/// One ink on its way to another.
fn turning(a: riso::Rgb8, b: riso::Rgb8, k: f32) -> riso::Rgb8 {
    let m = |a: u8, b: u8| sb::mix(a as f32, b as f32, k).round() as u8;
    (m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

/// Whole pixels while something moves, so the page under the band moves as one piece.
fn on_pixel(y: f32, k: f32, scale: f32) -> f32 {
    if k <= 0.0 || k >= 1.0 { y } else { (y * scale).round() / scale }
}

// MARK: - Active Station & Living Plate Geometry

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Station {
    /// Opened from the download: Applications first.
    Move,
    Hello,
    Allow,
    Model,
    Downloading,
    TryIt,
    Done,
}

/// Which setup act a given state resolves to.
pub(crate) fn station_of(state: &SetupState) -> Station {
    if state.facts.move_in.is_some() {
        return Station::Move;
    }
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
        // The same early sky, bud and all: nothing has begun.
        Station::Move | Station::Hello => sb::SkyStation::Hello,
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
    let is_grant = id.ends_with("-grant");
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
        reach_elapsed: if is_grant { 10.0 } else { at },
        move_elapsed: (id == "0-move-moving").then_some(at),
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
            "1-allow" | "1-allow-apps" | "1-allow-apps-some" => Some(sb::SkyStation::Hello),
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
        band: None,
    }
}

/// An error state with its band `at` seconds into opening or closing, played at 60 frames a second
/// through the same `Band` the live window uses.
#[cfg(feature = "tooling")]
pub fn tear_scrub(id: &str, opening: bool, at: f64) -> Option<SetupState> {
    let find = |id: &str| states().into_iter().find(|s| s.id == id);
    let wrong = find(id)?;
    let says = band_says(&wrong)?;
    let mut band = sb::Band::default();
    band.say((!opening).then(|| says.clone()), 0.0, false);
    let frames = (at.max(0.0) * 60.0).ceil() as usize;
    for i in 0..=frames {
        // The first frame only prints the pictures; the movement starts with the second.
        band.say(opening.then(|| says.clone()), 1.0 + i as f64 / 60.0, false);
    }
    let mut state = if opening {
        wrong
    } else {
        find(match says.trouble {
            Trouble::Move => "0-move",
            Trouble::Stuck if wrong.facts.app_by_app => if wrong.only_some { "1-allow-apps-some" } else { "1-allow-apps" },
            Trouble::Stuck => "1-allow",
            Trouble::Refused | Trouble::Failed => "2-model",
            Trouble::Keys | Trouble::Listener => "3-try",
        })?
    };
    state.live = Some(Live { band: band.now(1.0 + frames as f64 / 60.0), gaze: (0.0, 0.0), prev_sky_station: None, ..storyboard_scrub_live(state.id, 10.0) });
    Some(state)
}

/// Target Living Plate height for each act, clamped so paper-share stays ≥ 40% across all sizes.
pub(crate) fn target_plate_h(st: Station, desk_h: f32) -> f32 {
    let compact = desk_h < 480.0;
    let (ratio, lo, hi) = match st {
        Station::Hello => if compact { (0.44, 174.0, 194.0) } else { (0.54, 210.0, 450.0) },
        Station::Move => if compact { (0.30, 120.0, 134.0) } else { (0.36, 150.0, 316.0) },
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
    window_sized(state, height.map(|h| (WIDTH, h)), scale)
}

/// Static snapshot window at an explicit `(width, height)` viewport (used by `--snap --size WxH`
/// so compact layouts can be snapshotted alongside the default 960pt width).
pub fn window_sized(state: &SetupState, size: Option<(f32, f32)>, scale: f32) -> Div {
    let bar = crate::settings::TITLE_BAR;
    let (win_w, total_h) = size.unwrap_or((WIDTH, bar + HEIGHT));
    let desk_h = (total_h - bar).max(200.0);
    let page = render_page(state, win_w, desk_h, GARDEN_T, scale, None);
    let title_band = sized(win_w, bar)
        .bg(col(ink::PAPER))
        .child(at(
            t("Set up Iris", caption(), hue::I10),
            (win_w - mono_w("Set up Iris", 11.0, 0.0)) / 2.0,
            (bar - 11.0 * MONO_LINE) / 2.0,
        ));
    sized(win_w, total_h)
        .bg(col(ink::PAPER))
        .overflow_hidden()
        .child(at(title_band, 0.0, 0.0))
        .child(at(page, 0.0, bar))
        .child(at(printed(win_w, total_h, &riso::grain(win_w, total_h, scale, 0.14)), 0.0, 0.0))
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
    let target_h = target_plate_h(st, desk_h);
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

    // A band still closing over a step that has already changed: it finishes at the top of the new
    // page, which slides up after it.
    let mut body_el = body_el;
    let mut body_h = body_h;
    let mut content_bottom_in_body = act.content_bottom_in_body;
    if let Some(b) = band_now(state).filter(|b| !hosts(st, b.says.trouble)) {
        let band = draw_band(&b, false, win_w, col_x, col_w, compact, scale);
        let y = on_pixel(46.0 * b.frame.open, b.frame.open, scale);
        let leaving_h = y + band.shown_h;
        body_h += leaving_h;
        content_bottom_in_body += leaving_h;
        body_el = sized(win_w, body_h).child(at(body_el, 0.0, leaving_h)).child(at(band.el, 0.0, y)).children(band.strip.map(|s| at(s, 0.0, y)));
    }

    let total_h = desk_h.max(plate_h + body_h);
    let open = act.open;
    let moving = act.content_ends.filter(|_| open > 0.0 && open < 1.0);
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
            moving.map(|(a, b)| (content_bottom + a - content_bottom_in_body, content_bottom + b - content_bottom_in_body, open)),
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

    // S2 (refined): Gently settle the editorial block on tall wide sheets, capped at 32pt so no dead
    // gap opens between the Meadow Plate and the step tabs while taller plates balance the window.
    let push_for = |content_bottom: f32| {
        let free_slack = desk_h - plate_h - content_bottom;
        if !compact && st != Station::Done && free_slack > 160.0 {
            (free_slack * 0.22).min(32.0).round()
        } else {
            0.0
        }
    };
    // While the error band opens, from one page's settling to the other's: never across the rule's
    // edge in one frame.
    let body_push = match moving {
        Some((a, b)) => on_pixel(sb::mix(push_for(a), push_for(b), open), open, scale),
        None => push_for(act.content_bottom_in_body),
    };

    if total_h > desk_h + 2.0
        && let Some(sh) = scroll
    {
        // DESIGN.md: "the plate stays put while the page scrolls under it" — so the ink
        // scrollbar lives strictly inside the warm paper area below `plate_h`!
        let view_h = (desk_h - plate_h).max(120.0);
        let scroll_h = body_h.max(act.content_bottom_in_body + 32.0) + body_push;
        let proof_el = make_proof(plate_h + scroll_h, plate_h + body_push + act.content_bottom_in_body, plate_h);
        let scroll_sheet = sized(win_w, scroll_h)
            .child(at(proof_el, 0.0, 0.0))
            .child(at(body_el, 0.0, body_push));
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
            && (thumb_ratio <= 0.88 || travel > 16.0 || shown > 1.5)
            && let Some(sb_el) = (room > 32.0)
                .then(|| crate::parts::ink_scrollbar_at("setup-scrollbar", "Scroll setup", sh, room, travel, shown, moving.is_some() || (open <= 0.0 && band_now(state).is_some()), scale))
                .flatten()
        {
            // It comes with the band, when it's the band that makes the page long enough to scroll.
            let shows = match moving {
                Some((a, _)) if plate_h + a + 24.0 <= desk_h => open,
                _ => 1.0,
            };
            wrap = wrap.child(at(if shows < 1.0 { faded(sb_el, shows).into_any_element() } else { sb_el }, win_w - 12.0, plate_h + 8.0));
        }
        return wrap;
    }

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
/// `red`: how far the step in hand has turned from its pink swipe to the red pen, with its band
/// (none: as its status says).
fn running_head(p: &Progress, red: Option<f32>, col_w: f32, compact: bool, scale: f32) -> (Div, f32) {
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
        let st = match (p.status(step), red) {
            (Status::Now | Status::Stuck, Some(k)) if k >= 1.0 => Status::Stuck,
            (Status::Now | Status::Stuck, Some(_)) => Status::Now,
            (other, _) => other,
        };
        let num = format!("{:02}", step.number());
        let mut cell = sized(item_w, h)
            .child(at(pen_rule(210 + idx as i64, item_w, over(hue::I12, 0.22, ink::PAPER), 1.0), 0.0, h - 1.0));
        match st {
            Status::Now => {
                let title = step.title();
                let bw = brush_w(title, 18.0);
                let (swipe, spad) = marker_swipe(bw + 6.0, 6.0, 220 + idx as i64, 0.0, scale);
                let now = t("now", martian(9.5, 560), ink::PINK_TEXT);
                match red.filter(|&k| k > 0.0) {
                    None => {
                        cell = cell
                            .child(at(t(num, martian(10.5, 560), ink::PINK_TEXT), 0.0, 7.0))
                            .child(at(swipe, 22.0, 18.0 - spad))
                            .child(at(t(title, brush_px(18.0, scale), hue::I12), 24.0, 1.0))
                            .child(at(now, 24.0 + bw + 10.0, 8.0));
                    }
                    // Same words in the same place: only their ink turns, and the pink lifts off.
                    Some(k) => {
                        cell = cell
                            .child(at(t(num, martian(10.5, 560), turning(ink::PINK_TEXT, hue::RED_TEXT, k)), 0.0, 7.0))
                            .child(at(faded(swipe, 1.0 - k), 22.0, 18.0 - spad))
                            .child(at(t(title, brush_px(18.0, scale), turning(hue::I12, hue::RED_TEXT, k)), 24.0, 1.0))
                            .child(at(faded(now, 1.0 - k), 24.0 + bw + 10.0, 8.0));
                    }
                }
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
    /// The same without the error band and with it open, while it's somewhere in between.
    content_ends: Option<(f32, f32)>,
    /// How far the error band this page makes room for is open.
    open: f32,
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
        Station::Move => move_page::act(state, sky, iris_x, win_w, col_x, col_w, plate_h, desk_h, time, scale, compact, rest),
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
            content_ends: None,
            open: 0.0,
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
        content_ends: None,
        open: 0.0,
        keep_outs,
        headline_reserve,
        plate_overlay: Some(plate_over),
        front_overlay: None,
    }
}

/// Interactive Welcome panel preview (`Fix · Professional · Friendly · Shorter`), styled like the
/// real Iris panel (`panel.rs`): warm paper slip with `paperShadow`, tone tabs over a heading pen
/// rule, and real `PrintedMarker` riso screen highlights + blue pencil through the words that go.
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
/// behind added/changed words and the panel's blue pencil (`pencil_line`) through removed words.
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

    for (nx, ny, _nw, text, _swiped, struck) in nodes {
        let color = if struck { ink::WORN } else { hue::I12 };
        d = d.child(at(t(text, body(), color), nx, ny));
        if struck {
            let strike_p = if rest { 1.0 } else { curve::ease_out(elapsed / 0.16) as f32 };
            if strike_p > 0.02 {
                let word = text.trim_end();
                let word_w = word.chars().count() as f32 * adv;
                d = d.child(at(pencil_line(word, word_w, 12.5, strike_p, scale), nx, ny + 12.0));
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
    let (band, open) = hosted_band(state, Station::Allow);
    let frame = band.as_ref().map(|b| b.frame);
    // Which version of the page answers to a press while one gives way to the other.
    let alive = band.as_ref().is_some_and(|b| b.alive);
    let returning = p.is_returning();
    let live = state.live.as_ref();
    let act_elapsed = live.map_or(10.0, |l| l.act_elapsed);
    let granted = live.is_some_and(|l| l.allow_just_granted);
    let grant_t = live.and_then(|l| l.grant_elapsed);
    let story = sb::allow(act_elapsed, (time - GARDEN_T).max(0.0), granted, open, grant_t, rest);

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
    let (rhead, rhead_h) = running_head(p, red_step(&band), col_w, compact, scale);
    let between = |a: f32, b: f32| on_pixel(sb::mix(a, b, open), open, scale);
    let rhead_y = between(if tight_compact { 6.0 } else if compact { 10.0 } else { 16.0 }, 6.0);

    let mut body = sized(win_w, body_min_h).child(at(rhead, col_x, rhead_y));
    let y_band = rhead_y + rhead_h + 6.0;
    // From the step bar to the words: without the band, and from its foot.
    let mut y0 = y_band + between(if tight_compact { 0.0 } else if compact { 4.0 } else { 20.0 }, if compact { 10.0 } else { 12.0 });
    let mut band_full = 0.0;
    let mut strip = None;
    if let Some(b) = &band {
        let laid = draw_band(b, false, win_w, col_x, col_w, compact, scale);
        body = body.child(at(laid.el, 0.0, y_band));
        strip = laid.strip.map(|s| (s, y_band));
        y0 += laid.shown_h;
        band_full = band_full_h(b, col_x, col_w, compact);
    }

    if state.facts.app_by_app {
        let f = sb::allow_apps(state.only_some, live.map_or(10.0, |l| l.reach_elapsed), grant_t, rest);
        let (body, bottom) = allow_apps::paper(
            allow_apps::Page { body, frame: frame.as_ref(), open, alive, returning, some: state.only_some, f, col_x, col_w, y0, compact, tight: tight_compact, clock: time - GARDEN_T, rest },
            &story,
            scale,
        );
        if let Some(flies) = allow_apps::flock(&f, state.only_some, col_x, col_w, plate_h, time - GARDEN_T, rest, scale) {
            plate_over = plate_over.child(at(flies, 0.0, 0.0));
        }
        return ActOutput {
            // The strip coming off goes over everything it crosses.
            body: body.children(strip.map(|(s, y)| at(s, 0.0, y))),
            body_h: (bottom + 24.0).max(body_min_h),
            content_bottom_in_body: bottom,
            content_ends: None,
            open,
            keep_outs,
            headline_reserve: None,
            plate_overlay: Some(plate_over),
            front_overlay: None,
        };
    }

    let left_w = if compact { col_w } else { (col_w * 0.49).min(420.0) };
    let gap_without = if tight_compact { 8.0 } else if compact { 11.0 } else { 16.0 };
    let gap_with = if tight_compact { 8.0 } else { 11.0 };
    let (hl1, hl2) = if returning { ("ALLOW", "IRIS AGAIN") } else { ("LET IRIS", "IN") };
    let hl_without = if tight_compact { 26.0 } else if compact { 28.0 } else { 40.0 };
    let hl_with = if compact { hl_without } else { 32.0 };

    let steps_copy = || {
        let mut copy_stack = Stack::new(left_w, if compact { 8.0 } else { 10.0 });
        copy_stack.push(caption_para("Re-add Iris in Accessibility:", hue::I11, left_w, true));
        copy_stack.push(numbered_steps(
            &[
                "Select Iris and press −.",
                "Press +, then choose Iris in Applications.",
                "Quit and reopen Iris.",
            ],
            left_w,
        ));
        let quit = crate::controls::Button::secondary("Quit and reopen Iris").id("setup-relaunch");
        let (quit, _) = button_or_still(&quit, alive, Act::Relaunch, scale);
        copy_stack.push((quit, 32.0));
        copy_stack.done()
    };
    let first_copy = || {
        // Group 1 (message + trust): tight 10pt internal rhythm; Group 2 (action + path): separated by 26pt (≥2×).
        let words = if returning {
            "macOS reset permission. Turn Iris back on."
        } else {
            "Allow Iris once to fix text in any app."
        };
        let (para_el, para_h) = body_para(words, hue::I11, left_w, true);
        let (priv_lbl, _) = ink_label(crate::words::w("Nothing leaves this Mac."), 10.5, scale);
        let open = crate::controls::Button::primary("Open System Settings").id("setup-Open System Settings");
        let (open, _) = button_or_still(&open, !alive, Act::OpenSystemSettings, scale);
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
    // Heights of the whole left column, without the band and with it (only what's needed is made).
    let left_without = stacked_h(hl_without) + gap_without + if open < 1.0 { first_copy().1 } else { 0.0 };
    let left_with = stacked_h(hl_with) + gap_with + if open > 0.0 { steps_copy().1 } else { 0.0 };
    let left_h = sb::mix(left_without, left_with, open);
    let y_copy = between(stacked_h(hl_without) + gap_without, stacked_h(hl_with) + gap_with);
    let headline = headline_between(hl_without, hl_with, open, |sz| riso_stacked_headline(hl1, hl2, sz, story.headline, scale));
    let mut left_el = sized(left_w, left_h).child(at(headline, 0.0, 0.0));
    for copy in traded(frame.as_ref(), || first_copy().0.into_any_element(), || steps_copy().0.into_any_element()) {
        left_el = left_el.child(at(enter_wrap(copy, story.copy), 0.0, y_copy));
    }

    body = body.child(at(left_el, col_x, y0));
    // Where the words start at either end, for what depends on the whole page's height.
    let y0_ends = (
        (if tight_compact { 6.0 } else if compact { 10.0 } else { 16.0 }) + rhead_h + if tight_compact { 6.0 } else if compact { 10.0 } else { 26.0 },
        6.0 + rhead_h + 6.0 + band_full + if compact { 10.0 } else { 12.0 },
    );
    let ends = |f: &dyn Fn(f32, f32) -> f32| Some((f(y0_ends.0, left_without), f(y0_ends.1, left_with)));

    if !compact {
        let div_x = col_x + left_w + 30.0;
        let spot_x = div_x + 28.0;
        let spot_w = (col_x + col_w - spot_x).clamp(304.0, 384.0);
        let (spot, spot_content_h) = allow_spotlight(spot_w, granted, open >= 1.0, &story, scale, rest);
        let spot_y = (y0 - between(4.0, 8.0)).max(8.0);
        let rule_h = left_h.max(spot_content_h - 4.0);
        body = body
            .child(at(vertical_pen_rule(451, rule_h, over(hue::I12, 0.16, ink::PAPER)), div_x, y0 + 4.0))
            .child(at(enter_wrap(spot, story.spotlight), spot_x, spot_y));
        let content_bottom = (y0 + left_h).max(spot_y + spot_content_h);
        // The strip coming off goes over everything it crosses.
        let body = body.children(strip.map(|(s, y)| at(s, 0.0, y)));
        return ActOutput {
            body,
            body_h: (content_bottom + 24.0).max(body_min_h),
            content_bottom_in_body: content_bottom,
            content_ends: ends(&|y0, left_h| (y0 + left_h).max((y0 - 8.0).max(8.0) + spot_content_h)),
            open,
            keep_outs,
            headline_reserve: None,
            plate_overlay: Some(plate_over),
            front_overlay: None,
        };
    }

    // The whole mockup where there's room under the words, else its one row (M2/M3: `580×440`,
    // `600×520`), so the Iris switch is always above the fold. Where the band takes that room, one
    // gives way to the other as it opens.
    let fits = |(y0, left_h): (f32, f32)| !use_mini_spotlight && plate_h + y0 + left_h + 20.0 + 168.0 <= desk_h - 12.0;
    let (fits_without, fits_with) = (fits((y0_ends.0, left_without)), fits((y0_ends.1, left_with)));
    let spotlight = |whole: bool| -> (AnyElement, f32, f32) {
        if whole {
            let (spot, h) = allow_spotlight(col_w.min(368.0), granted, open >= 1.0, &story, scale, rest);
            (spot.into_any_element(), h, 18.0)
        } else {
            let (row, h) = compact_allow_spotlight(col_w.min(368.0), granted, open >= 1.0, &story, scale, rest);
            (row.into_any_element(), h, if tight_compact { 5.0 } else { 10.0 })
        }
    };
    let y_under = y0 + left_h;
    let bottoms: Vec<f32> = [fits_without, fits_with].iter().map(|&w| { let (_, h, gap) = spotlight(w); gap + h }).collect();
    let spots = if fits_without == fits_with {
        let (el, _, gap) = spotlight(fits_with);
        vec![(el, gap)]
    } else {
        // Each at its own distance from the words.
        let gap = |w: bool| if w { 18.0 } else if tight_compact { 5.0 } else { 10.0 };
        let f = frame.unwrap_or(sb::BandFrame::HIDDEN);
        let mut v = vec![];
        if f.page_before() > 0.0 { v.push((faded(spotlight(fits_without).0, f.page_before()).into_any_element(), gap(fits_without))); }
        if f.page_after() > 0.0 { v.push((faded(spotlight(fits_with).0, f.page_after()).into_any_element(), gap(fits_with))); }
        v
    };
    for (el, gap) in spots {
        body = body.child(at(enter_wrap(el, story.spotlight), col_x, y_under + gap));
    }
    let content_bottom = y_under + sb::mix(bottoms[0], bottoms[1], open);
    let foot = |whole: bool| if whole { 20.0 } else { 8.0 };
    // The strip coming off goes over everything it crosses.
    let body = body.children(strip.map(|(s, y)| at(s, 0.0, y)));
    ActOutput {
        body,
        body_h: (content_bottom + sb::mix(foot(fits_without), foot(fits_with), open)).max(body_min_h),
        content_bottom_in_body: content_bottom,
        content_ends: Some((y0_ends.0 + left_without + bottoms[0], y0_ends.1 + left_with + bottoms[1])),
        open,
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
        let note = if story.cue < 1.0 { faded(note, story.cue).into_any_element() } else { note.into_any_element() };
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
        let note = if story.cue < 1.0 { faded(note, story.cue).into_any_element() } else { note.into_any_element() };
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
        let alpha = (1.0 - story.tap_ripple).powf(1.25) * 0.85 * story.cue;
        let ring = crate::pages::model::ring_scaled(460, 58.0, 58.0, side / 58.0, side * 0.5, side * 0.5, scale);
        let cx = sw_x + 25.0;
        let cy = 97.0;
        pane = pane.child(at(div().opacity(alpha).child(ring), cx - side * 0.5, cy - side * 0.5));
    }

    // Animated pen pointer gliding to Iris's switch, squeezing on click, holding, gliding back!
    if !granted && !stuck && !rest && story.cursor_progress > 0.01 {
        let px = 86.0 + (sw_x + 18.0 - 86.0) * story.cursor_progress;
        let py = 154.0 + (102.0 - 154.0) * story.cursor_progress + story.cursor_press * 2.0;
        let alpha = (story.cursor_progress * 2.5).clamp(0.0, 1.0) * story.cue;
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
    let (band, open) = hosted_band(state, Station::Model);
    // The folder was refused, so the page's own Download is still what to press: it's one button
    // that stays under the hand while the paper opens behind it. A failure has its own way on.
    let refused = band.as_ref().is_some_and(|b| b.says.trouble == Trouble::Refused);
    // Only where nothing stands between: in a narrow window the headline is in the way, so there it
    // goes from the page and comes with the band, as a failure's does.
    let stays = refused && !compact;
    let frame = band.as_ref().map(|b| b.frame);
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

    let place = place_for(state);
    let between = |a: f32, b: f32| on_pixel(sb::mix(a, b, open), open, scale);

    let body_min_h = (desk_h - plate_h).max(340.0);
    let (rhead, rhead_h) = running_head(p, red_step(&band), col_w, compact, scale);
    let rhead_y = between(14.0, 6.0);
    let mut body = sized(win_w, body_min_h).child(at(rhead, col_x, rhead_y));

    let y_band = rhead_y + rhead_h + 6.0;
    let mut y_head = y_band + between(6.0, if compact { 10.0 } else { 12.0 });
    let mut band_full = 0.0;
    let mut strip = None;
    let mut primary_in_band = None;
    if let Some(b) = &band {
        let laid = draw_band(b, stays, win_w, col_x, col_w, compact, scale);
        body = body.child(at(laid.el, 0.0, y_band));
        strip = laid.strip.map(|s| (s, y_band));
        y_head += laid.shown_h;
        band_full = band_full_h(b, col_x, col_w, compact);
        primary_in_band = Some((laid.primary_at.0, y_band + laid.primary_at.1));
    }

    // Header row: `GET ✻ THE MODEL` left; when healthy, Download CTA sits on the right.
    let (hl_without, hl_with) = (if compact { 24.0 } else { 30.0 }, 24.0);
    let headline_el = headline_between(hl_without, hl_with, open, |sz| riso_inline_headline("GET", "THE MODEL", sz, story.headline, scale));
    let headline_h = sb::mix(line_box(hl_without, MONO_LINE), line_box(hl_with, MONO_LINE), open);
    body = body.child(at(headline_el, col_x, y_head));

    let intro_owned = intro_line(p.is_returning(), &place);
    let intro = intro_owned.as_str();
    let change = |alive: bool| {
        let b = crate::controls::Button::ghost("Change").compact().id("setup-change-place").label("Change where the model is kept").enabled(!place.is_moving());
        button_or_still(&b, alive, Act::ChangePlace, scale)
    };
    // `Change` goes with a failure (its band has its own `Choose another place`).
    let failed = band.is_some() && !refused;
    let failing = failed && band.as_ref().is_some_and(|b| b.alive);
    let download = BandButton { title: download_title(sel).into(), id: format!("setup-{}", download_title(sel)).into(), icon: Some("arrow.down"), act: Act::Download };
    let (btn, btn_w) = download.primary(stays || !band.as_ref().is_some_and(|b| b.alive), scale);
    let y_line = y_head + headline_h;
    let (under_without, under_with);
    if compact {
        let change_w = change(false).1;
        let narrow_w = col_w - change_w - 8.0;
        let words = |w: f32| caption_para(intro, hue::I10, w, true);
        let h_without = words(narrow_w).1;
        let h_with = if failed { words(col_w).1 } else { words(narrow_w.max(120.0)).1 };
        under_without = h_without + 48.0;
        under_with = if failed { h_with + 6.0 } else { h_with.max(22.0) + 6.0 };
        let y_words = y_line + between(4.0, if failed { 2.0 } else { 3.0 });
        // Only when they break into lines differently is there anything to trade.
        if failed && mono_w(intro, caption().size, 0.0) > narrow_w {
            for el in traded(frame.as_ref(), || words(narrow_w).0.into_any_element(), || words(col_w).0.into_any_element()) {
                body = body.child(at(el, col_x, y_words));
            }
        } else {
            body = body.child(at(words(if open >= 1.0 { narrow_w.max(120.0) } else { narrow_w }).0, col_x, y_words));
        }
        if !failed {
            body = body.child(at(change(true).0, col_x + col_w - change_w, y_line + between(0.0, -1.0)));
        } else if open < 1.0 {
            let shows = frame.map_or(1.0, |f| f.page_before());
            body = body.child(at(faded(change(!failing).0, shows), col_x + col_w - change_w, y_line));
        }
        let at_page = y_line + h_without + 10.0;
        body = place_download(body, btn, (col_x, at_page), primary_in_band, stays, open, frame, scale);
    } else {
        under_without = 22.0;
        under_with = 18.0;
        if failed && open >= 1.0 {
            body = body.child(at(t(intro.to_string(), caption(), hue::I10), col_x, y_line + 2.0));
        } else {
            let mut line = row().gap(z(6.0)).items_center().h(z(18.0)).child(t(intro.to_string(), caption(), hue::I10));
            let shows = if failed { frame.map_or(1.0, |f| f.page_before()) } else { 1.0 };
            let change = div().flex_none().child(change(!failing).0);
            line = line.child(if shows < 1.0 { change.opacity(shows) } else { change });
            // Its words sit in the middle of an 18 pt row; on their own they'd stand 2 pt under the headline.
            let y_with = if failed { 2.0 - (18.0 - caption().line) * 0.5 } else { 1.0 };
            body = body.child(at(line, col_x, y_line + between(2.0, y_with)));
        }
        // A failure's page carries its Download down with it; a refusal's leaves from where it stood.
        let at_page = 4.0 + if stays { 14.0 + rhead_h + 12.0 } else { y_head };
        body = place_download(body, btn, (col_x + col_w - btn_w, at_page), primary_in_band, stays, open, frame, scale);
    }
    let y_cols = y_line + between(under_without, under_with);

    // Pen-divided editorial brewer columns across `col_w` (shrinking wave + live hover lift!)
    let tile_h = between(188.0, 166.0);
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
        let dy_lbl = between(68.0, 62.0);
        let dy_fig = between(88.0, 81.0);
        let dy_fit = between(109.0, 101.0);
        let dy_pip = between(130.0, 121.0);
        let dy_rec = between(142.0, 131.0);
        cell = cell
            .child(at(fig, (cw - 76.0) / 2.0, between(2.0, 0.0) + lift_y))
            .child(at(lbl, (cw - lbl_w) / 2.0, dy_lbl + lift_y))
            .child(at(fig_el, (cw - 72.0).max(0.0) / 2.0, dy_fig + lift_y))
            .child(at(
                div().w(z(cw - 12.0)).flex().justify_center().child(fit_el),
                6.0,
                dy_fit + lift_y,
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
            cell = cell.child(at(pip_row, 4.0, dy_pip + lift_y));
        }
        if is_rec {
            cell = cell.child(at(
                div()
                    .w(z(cw))
                    .flex()
                    .justify_center()
                    .child(with_zoom(zoom() * 0.64, || crate::pages::model::recommended_mark(scale))),
                0.0,
                dy_rec + lift_y,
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
    // The strip coming off goes over everything it crosses.
    let body = body.children(strip.map(|(s, y)| at(s, 0.0, y)));
    ActOutput {
        body,
        body_h: total_h,
        content_bottom_in_body: content_bottom,
        content_ends: Some({
            let under = |tile: f32| tile + 4.0 + 6.0 + strip_h;
            (
                14.0 + rhead_h + 12.0 + line_box(hl_without, MONO_LINE) + under_without + under(188.0),
                6.0 + rhead_h + 6.0 + band_full + if compact { 10.0 } else { 12.0 } + line_box(hl_with, MONO_LINE) + under_with + under(166.0),
            )
        }),
        open,
        keep_outs,
        headline_reserve: None,
        plate_overlay: Some(plate_over),
        front_overlay: None,
    }
}

/// Step 2's Download button. A refused folder leaves it the page's one button, and in a wide window
/// it only glides to its place in the band (`stays`). A failure has a button of its own there, so this one goes first.
#[allow(clippy::too_many_arguments)]
fn place_download(
    body: Div,
    btn: AnyElement,
    page: (f32, f32),
    band: Option<(f32, f32)>,
    stays: bool,
    open: f32,
    frame: Option<sb::BandFrame>,
    scale: f32,
) -> Div {
    match (band, frame) {
        (Some(b), Some(_)) if stays => {
            body.child(at(btn, sb::mix(page.0, b.0, open), on_pixel(sb::mix(page.1, b.1, open), open, scale)))
        }
        (Some(_), Some(f)) if f.page_before() > 0.0 => body.child(at(if open > 0.0 { faded(btn, f.page_before()).into_any_element() } else { btn }, page.0, page.1)),
        (Some(_), Some(_)) => body,
        _ => body.child(at(btn, page.0, page.1)),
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
            let how_long = crate::loading_note::how_long(state.facts.loading_for);
            let words = sized(col_w, 32.0)
                .child(at(t("getting ready", brush_px(20.0, scale), hue::I12), 0.0, 1.0))
                .child(at(ink_dots_at(hue::I11, 4.0, dot_t), 132.0, 11.0))
                .child(at(t(how_long, crate::parts::body(), hue::I11), 158.0, 5.0));
            prog_row = prog_row.child(labelled(words, "setup-loading".into(), Role::Label, format!("Getting ready. {how_long}")));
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
            content_ends: None,
            open: 0.0,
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
        content_ends: None,
        open: 0.0,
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
    let (band, open) = hosted_band(state, Station::TryIt);
    let (rhead, rhead_h) = running_head(p, red_step(&band), col_w, compact, scale);
    let between = |a: f32, b: f32| on_pixel(sb::mix(a, b, open), open, scale);
    let rhead_y = between(if compact { 8.0 } else { 16.0 }, if compact { 8.0 } else { 10.0 });

    let open_t = open_trigger(state);
    let mut body = sized(win_w, body_min_h).child(at(rhead, col_x, rhead_y));

    let (above, below) = if compact { (8.0, 12.0) } else { (10.0, 16.0) };
    let y_band = rhead_y + rhead_h + above;
    let mut y_head = y_band + between(if compact { 0.0 } else { 6.0 }, below);
    let mut band_full = 0.0;
    let mut strip = None;
    if let Some(b) = &band {
        let laid = draw_band(b, false, win_w, col_x, col_w, compact, scale);
        body = body.child(at(laid.el, 0.0, y_band));
        strip = laid.strip.map(|s| (s, y_band));
        y_head += laid.shown_h;
        band_full = band_full_h(b, col_x, col_w, compact);
    }

    let (hl_without, hl_with) = if compact { (24.0, 24.0) } else { (36.0, 28.0) };
    let headline_el = headline_between(hl_without, hl_with, open, |sz| riso_inline_headline("TRY", "IT ONCE", sz, story.headline, scale));
    let headline_h = between(line_box(hl_without, MONO_LINE), line_box(hl_with, MONO_LINE));
    body = body.child(at(headline_el, col_x, y_head));

    let bud_gutter = if compact { 0.0 } else { 62.0 };
    let box_x = col_x + bud_gutter;
    let box_w = (col_w - bud_gutter).max(260.0);
    let (pbox, pbox_h) = practice_box(box_w, state.live.as_ref().and_then(|l| l.practice.as_ref()), story.note_bob_y, scale);

    let open_before = match open_t {
        crate::store::Trigger::Keys(_) => "Click in the box and press",
        crate::store::Trigger::TapTwice(_) => "Click in the box and tap",
        crate::store::Trigger::Hold(_) => "Click in the box and hold",
    };
    // The brush pulls across the taken keys once the band has said why; it fades with the band.
    // Reserve horizontal room on the right for the practice box's `"fix me"` brush callout so
    // maximum 5-key chords wrap cleanly onto line 2 instead of colliding at 580×440.
    // Keys nobody has taken are never crossed out.
    let strike = band.as_ref().filter(|b| b.says.trouble == Trouble::Keys).map(|b| (b.frame.strike, b.frame.ink));
    let trig_w = (col_w - 76.0).max(200.0);
    let (k1, k1_h) = trigger_line_struck(open_before, open_t, false, state.shortcut_taken, strike, trig_w, 0, scale);
    let y_trig = y_head + headline_h + if compact { 6.0 } else { 10.0 };
    body = body.child(at(k1, col_x, y_trig));
    let y_box = y_trig + k1_h + if compact { 6.0 } else { 12.0 };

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

    let mut y_after = y_box + pbox_h + if compact { 8.0 } else { 14.0 };
    {
        let mut hints = Stack::new(box_w, if compact { 6.0 } else { 10.0 });
        hints.push(tab_return_hint_line(box_w, scale));
        if let Some(quick_t) = quick_trigger(state) {
            hints.push(trigger_line("Quick Fix:", quick_t, true, box_w, 1, scale));
        }
        let (hints_el, hints_h) = hints.done();
        body = body.child(at(enter_wrap(hints_el, story.hints), box_x, y_after));
        y_after += hints_h;
    }

    // The strip coming off goes over everything it crosses.
    let body = body.children(strip.map(|(s, y)| at(s, 0.0, y)));
    ActOutput {
        body,
        body_h: (y_after + 20.0).max(body_min_h),
        content_bottom_in_body: y_after,
        content_ends: Some({
            let under = y_after - y_head - headline_h;
            (
                (if compact { 8.0 } else { 16.0 }) + rhead_h + above + (if compact { 0.0 } else { 6.0 }) + line_box(hl_without, MONO_LINE) + under,
                (if compact { 8.0 } else { 10.0 }) + rhead_h + above + band_full + below + line_box(hl_with, MONO_LINE) + under,
            )
        }),
        open,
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
            content_ends: None,
            open: 0.0,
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
        content_ends: None,
        open: 0.0,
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
    trigger_line_struck(before, trigger, meta, false, None, w, seed, scale)
}

/// `struck`: another app has these keys, which is said with them. `strike`: how much of the red
/// brush is across them and how strongly it shows, coming or going.
#[allow(clippy::too_many_arguments)]
fn trigger_line_struck(
    before: &str,
    trigger: crate::store::Trigger,
    meta: bool,
    struck: bool,
    strike: Option<(f32, f32)>,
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
        let mut keys = sized(kw, 32.0).child(at(el, 0.0, 0.0));
        if let Some((pulled, shows)) = strike.filter(|s| s.0 > 0.0 && s.1 > 0.0) {
            let strike_w = (kw + 10.0).max(28.0);
            let brush = crate::setup_error::red_brush_strike(strike_w, 16.0, 733, pulled, scale);
            keys = keys.child(at(
                if shows < 1.0 { faded(brush, shows).into_any_element() } else { brush },
                -5.0,
                (32.0 - 16.0) * 0.5,
            ));
        }
        let a11y = if struck { format!("{spoken}, in use by another app") } else { spoken.clone() };
        labelled(keys, format!("setup-keys-{seed}-{spoken}"), Role::Group, a11y)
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
    fn a_drive_that_cant_take_the_model_is_said_with_its_name_and_the_way_past_it() {
        let drive = || "Samsung T7".to_string();
        let all = [
            Failure::Away { drive: drive() },
            Failure::NoRoomOn { drive: drive(), needed: "5.3 GB".into(), free: "3.1 GB".into() },
            Failure::NoRoomOn { drive: drive(), needed: String::new(), free: String::new() },
            Failure::CantHold { drive: drive() },
            Failure::NotAllowed { drive: drive() },
        ];
        for f in &all {
            let words = f.next_step();
            assert!(f.about_the_drive());
            assert!(words.contains("Samsung T7"), "{words}");
            // Setup has Choose another place right there: never "in Settings", never a made-up figure.
            for banned in ["Settings", "0.0 GB", "this Mac", "!", "\u{2014}"] {
                assert!(!words.contains(banned), "{words:?} has {banned:?}");
            }
            assert_eq!(f.lead(), f.lead().to_lowercase());
        }
        assert_eq!(all[0].next_step(), "Iris keeps its model on Samsung T7, which isn't connected. Connect it and Iris carries on.");
        assert_eq!(all[1].next_step(), "The model needs 5.3 GB free, and Samsung T7 has 3.1 GB. Free up some space there, or choose another place.");
        assert_eq!(all[3].next_step(), "Samsung T7 can't hold a file as big as this model. Choose another place, or a smaller model.");
        assert!(!Failure::NoRoom { needed: "6.2 GB".into(), free: "3.1 GB".into() }.about_the_drive());
        // Each has a picture.
        for id in ["2-model-drive", "2-away", "2-no-room-drive", "2-cant-hold", "2-not-allowed"] {
            let st = states().into_iter().find(|s| s.id == id).expect(id);
            assert_eq!(station_of(&st), Station::Model, "{id}");
            assert_eq!(place_for(&st).label, "Samsung T7", "{id}");
        }
    }

    #[test]
    fn the_model_step_says_where_the_model_is_kept() {
        use crate::live_place::Shown;
        assert_eq!(intro_line(false, &Shown::usual()), crate::words::ws("Downloads once. Kept on this Mac.".into()));
        assert_eq!(intro_line(false, &Shown::scene("drive").unwrap()), "Downloads once. Kept on Samsung T7.");
        assert_eq!(intro_line(true, &Shown::scene("drive").unwrap()), "Model missing on Samsung T7. Pick one to download.");
        assert_eq!(intro_line(false, &Shown::scene("moving").unwrap()), "Moving to Samsung T7.");
    }

    #[test]
    fn canonical_states_cover_all_stations() {
        let all = states();
        assert_eq!(all.len(), 34);
        let station_for = |id: &str| {
            let st = all.iter().find(|s| s.id == id).expect(id);
            station_of(st)
        };
        assert_eq!(station_for("0-hello"), Station::Hello);
        for s in all.iter().filter(|s| s.id.starts_with("0-move")) {
            assert_eq!(station_of(s), Station::Move, "{}", s.id);
        }
        assert_eq!(station_for("1-allow"), Station::Allow);
        assert_eq!(station_for("1-allow-stuck"), Station::Allow);
        assert_eq!(station_for("1-allow-returning"), Station::Allow);
        for id in ["1-allow-apps", "1-allow-apps-some", "1-allow-apps-stuck", "1-allow-apps-some-stuck", "1-allow-apps-returning"] {
            assert_eq!(station_for(id), Station::Allow, "{id}");
        }
        assert_eq!(station_for("2-model"), Station::Model);
        assert_eq!(station_for("2-downloading"), Station::Downloading);
        assert_eq!(station_for("2-loading"), Station::Downloading);
        assert_eq!(station_for("2-loading-late"), Station::Downloading);
        assert_eq!(station_for("2-no-room"), Station::Model);
        assert_eq!(station_for("2-offline"), Station::Model);
        assert_eq!(station_for("2-returning"), Station::Model);
        assert_eq!(station_for("3-try"), Station::TryIt);
        assert_eq!(station_for("3-try-shortcut-taken"), Station::TryIt);
        assert_eq!(station_for("3-try-input-monitoring"), Station::TryIt);
        assert_eq!(station_for("done"), Station::Done);
    }

    #[test]
    fn a_tap_twice_macos_keeps_back_is_said_on_the_try_it_page_and_only_there() {
        use crate::store::SingleKey;
        let keys = Trigger::Keys(KeyCombo::OPEN);
        let tap = Trigger::TapTwice(SingleKey::LeftControl);
        let hold = Trigger::Hold(SingleKey::RightOption);
        let at = |open, quick, listener| {
            let mut st = states().into_iter().find(|s| s.id == "3-try").unwrap();
            st.live = Some(Live { open_trigger: open, quick_trigger: quick, ..storyboard_scrub_live("3-try", 10.0) });
            st.listener = listener;
            st
        };
        let off = ListenerStatus::NeedsInputMonitoring;

        // Keys pressed together never need the switch, and nothing is said once it's on.
        assert!(band_says(&at(keys, None, off)).is_none());
        assert!(band_says(&at(keys, Some(Trigger::Keys(KeyCombo::QUICK_FIX)), off)).is_none());
        assert!(band_says(&at(tap, Some(hold), ListenerStatus::Ready)).is_none());

        // The shortcuts a new person has: only Quick Fix is out, so the step can still be done.
        let says = band_says(&at(keys, Some(tap), off)).unwrap();
        assert_eq!((says.trouble, says.lead.as_str()), (Trouble::Listener, "quick fix doesn't reach me yet"));
        assert!(says.sentence.starts_with("Quick Fix (left control twice) needs Iris turned on under Input Monitoring. Not listed? Press + and choose Iris."), "{}", says.sentence);
        assert_eq!(says.primary.act, Act::OpenInputMonitoring);
        assert_eq!(says.links.iter().map(|l| l.act.clone()).collect::<Vec<_>>(), [Act::ChangeShortcut]);

        // The keys this page asks for are out too: there's a way to leave.
        let says = band_says(&at(hold, None, off)).unwrap();
        assert!(says.sentence.starts_with("Opening Iris (hold right option) needs"), "{}", says.sentence);
        assert!(says.links.iter().any(|l| l.act == Act::Later));
        assert!(band_says(&at(tap, Some(hold), off)).unwrap().sentence.starts_with("Both your shortcuts need"));

        // Switched on, and macOS still wants Iris reopened: the same trouble, another button.
        let reopen = band_says(&at(keys, Some(tap), ListenerStatus::NeedsRelaunch)).unwrap();
        assert_eq!((reopen.trouble, reopen.primary.act), (Trouble::Listener, Act::Relaunch));

        // Keys another app has are said first; before this step nothing is.
        let mut taken = at(keys, Some(tap), off);
        taken.shortcut_taken = true;
        assert_eq!(band_says(&taken).unwrap().trouble, Trouble::Keys);
        let mut model = at(keys, Some(tap), off);
        model.facts = Facts::new(true, false);
        assert!(band_says(&model).is_none());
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
            reach_elapsed: 10.0,
            move_elapsed: None,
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
            band: None,
        };
        let fresh = SetupState {
            id: "live",
            facts: if crate::keys::is_mac() { Facts::new(false, false) } else { Facts::new(true, false) },
            shortcut_taken: false,
            listener: ListenerStatus::Ready,
            practice: None,
            only_some: false,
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
            listener: ListenerStatus::Ready,
            practice: None,
            only_some: false,
            live: Some(base_live.clone()),
        };
        assert_eq!(station_of(&returning), if crate::keys::is_mac() { Station::Allow } else { Station::Model });

        let granted_beat = SetupState {
            id: "live",
            facts: Facts::new(true, false),
            shortcut_taken: false,
            listener: ListenerStatus::Ready,
            practice: None,
            only_some: false,
            live: Some(Live { intro_done: true, allow_just_granted: true, ..base_live }),
        };
        assert_eq!(station_of(&granted_beat), if crate::keys::is_mac() { Station::Allow } else { Station::Model });
    }

    /// Coming back without being let in: today's words are about a switch, which only the older
    /// Macs have.
    #[test]
    fn each_kind_of_mac_is_told_its_own_way_in() {
        let band = |id: &str| band_says(&states().into_iter().find(|s| s.id == id).unwrap());
        if !crate::keys::is_mac() {
            return;
        }
        assert!(band("1-allow-stuck").unwrap().lead.contains("switch"));
        for id in ["1-allow-apps-stuck", "1-allow-apps-some-stuck"] {
            let b = band(id).unwrap();
            assert!(!b.lead.contains("switch") && !b.sentence.contains("switch"));
            assert_eq!(b.primary.act, Act::OpenSystemSettings);
        }
        assert!(band("1-allow-apps").is_none() && band("1-allow-apps-some").is_none());
    }
}
