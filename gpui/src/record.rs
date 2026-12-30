//! What Iris did, kept on this computer for 7 days so a problem can be reported (`report.rs`).
//!
//! **Nobody's text can get in here, by the types.** The record is a list of `Line`, a fixed set of
//! kinds. They hold numbers, choices from lists written in this file, and a few names, each with a
//! strict shape of its own (`Spot`, `Part`, `AppName`, `Version`, `Model`). There is no line that takes
//! a sentence, so an error's own words can't be passed on: they can hold a path, a name or a piece of
//! somebody's text. Never add a `String` field here; a test reads this file and fails if one is there.
//!
//! **Something new that can fail gets its line here:**
//! - Every list of reasons in Iris turns into one of these with a `match` that names each case, so a
//!   new reason doesn't build until it has its words.
//! - A message about a failure (`toast::Message`) can only be made with `Told`, which `told` gives for
//!   a line.
//! - A failure nobody foresaw is `unexpected(error)`: the place in the code and the system's number.
//! - What takes time is a `Job`: it says when it starts, and what it came to. Dropped without an
//!   ending, it says that too.
//! - Throwing an error away needs a reason beside it (`record_check.rs`).
//!
//! Before `open` (tests, snapshots, tools) nothing touches the disk.

use std::collections::VecDeque;
use std::io::Write;
use std::panic::Location;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// How long a line is kept.
pub const DAYS: u64 = 7;
const KEPT_FOR: u64 = DAYS * 24 * 60 * 60;
/// How big the file may get, and what it's cut back to then.
const MOST_BYTES: usize = 256 * 1024;
const CUT_TO: usize = 192 * 1024;
/// More lines than this in a minute are counted, not kept: a loop mustn't push out what came before.
const A_MINUTE: u32 = 120;

// MARK: - Names with a shape

/// The most letters in any name here.
const NAME: usize = 60;

fn is_code_letter(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')
}

/// A place in the code: a source file's name (never its folders, which can hold a person's name) and
/// a line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Spot(String);

impl Spot {
    pub fn new(path: &str, line: u32) -> Option<Spot> {
        let file = path.rsplit(['/', '\\']).next()?;
        let source = file.rsplit_once('.').is_some_and(|(name, ext)| {
            !name.is_empty() && matches!(ext, "rs" | "swift" | "c" | "cc" | "cpp" | "h" | "hpp" | "m" | "mm" | "metal" | "comp")
        });
        (source && file.len() <= NAME && file.chars().all(is_code_letter)).then(|| Spot(format!("{file}:{line}")))
    }

    fn here(at: &Location) -> Spot {
        Spot::new(at.file(), at.line()).unwrap_or_else(|| Spot("unknown.rs:0".into()))
    }

    pub fn read(s: &str) -> Option<Spot> {
        let (file, line) = s.rsplit_once(':')?;
        Spot::new(file, line.parse().ok()?)
    }
}

/// The part of a model a load didn't find ("language_model.model.tailGateIdx").
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Part(String);

impl Part {
    /// Only a dotted name of several parts, as models have: never one word that could be anybody's.
    pub fn read(s: &str) -> Option<Part> {
        let dotted = s.split('.').count() >= 2 && s.split('.').all(|p| !p.is_empty());
        (dotted && s.len() <= NAME && s.chars().all(is_code_letter)).then(|| Part(s.into()))
    }
}

/// The name of the app reading or replacing failed in, as the computer gives it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct AppName(String);

impl AppName {
    /// A name with an address, a path or a line break in it isn't an app's.
    pub fn read(s: &str) -> Option<AppName> {
        let s = s.trim();
        let odd = |c: char| c.is_control() || matches!(c, '@' | '/' | '\\' | ':' | '|' | '<' | '>' | '\u{2028}' | '\u{2029}');
        (!s.is_empty() && s.chars().count() <= 40 && !s.chars().any(odd)).then(|| AppName(s.into()))
    }

    pub fn of(name: Option<&str>) -> Option<AppName> {
        name.and_then(AppName::read)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// An Iris version ("0.17.0"); anything else is a test copy.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Version(String);

impl Version {
    pub fn read(s: &str) -> Option<Version> {
        let s = s.trim_start_matches('v');
        let whole = !s.is_empty() && s.len() <= 16 && s.split('.').all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        whole.then(|| Version(s.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

macro_rules! shaped {
    ($($t:ident),*) => {$(
        impl TryFrom<String> for $t {
            type Error = &'static str;
            fn try_from(s: String) -> Result<Self, Self::Error> {
                $t::read(&s).ok_or("not a name of this kind")
            }
        }
        impl From<$t> for String {
            fn from(x: $t) -> String {
                x.0
            }
        }
        impl std::fmt::Display for $t {
            fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str(&self.0)
            }
        }
    )*};
}
shaped!(Spot, Part, AppName, Version);

/// One of the models Iris knows, by its place in the list of them; any other is "another model".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub struct Model(Option<usize>);

impl Model {
    pub fn of(id: &str) -> Model {
        Model(crate::model_compare::catalog().iter().position(|m| m.id == id))
    }

    pub fn name(self) -> &'static str {
        self.0.map_or("another model", |i| crate::model_compare::catalog()[i].name)
    }
}

impl From<String> for Model {
    fn from(s: String) -> Model {
        Model::of(&s)
    }
}

impl From<Model> for String {
    fn from(m: Model) -> String {
        m.0.map_or("another", |i| crate::model_compare::catalog()[i].id).into()
    }
}

/// A tone Iris came with; one somebody made is only ever "own tone".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tone {
    Fix,
    Professional,
    Friendly,
    Shorter,
    Clearer,
    Funny,
    Own,
}

impl Tone {
    pub fn of(id: &str) -> Tone {
        match id {
            "fix" => Tone::Fix,
            "professional" => Tone::Professional,
            "friendly" => Tone::Friendly,
            "concise" => Tone::Shorter,
            "clearer" => Tone::Clearer,
            "funny" => Tone::Funny,
            _ => Tone::Own,
        }
    }
}

// MARK: - The lists of reasons

/// How the Iris before this one ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Before {
    /// There was none in the record.
    First,
    Closed,
    /// The computer was restarted or shut down with Iris open.
    WithTheComputer,
    /// Neither: it crashed, or something ended it.
    NotClosed,
}

/// Why nothing could be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReadWhy {
    /// Iris isn't allowed to read other apps yet.
    NotAllowed,
    /// Allowed, but not in this app (macOS 27.3 and later).
    NotInThisApp,
    /// The Mac is asking about this app now.
    BeingAsked,
    /// A password box. The app is never named.
    Password,
    /// An app Iris is turned off in. Never named.
    TurnedOff,
    Nothing(Nothing),
}

/// Which way "nothing to read" came about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Nothing {
    /// No app in front.
    NoApp,
    /// The box in use belongs to another app than the one in front.
    OtherApp,
    /// A terminal, with nothing selected in it.
    Terminal,
    /// It can't be told from a terminal, where copying could stop a program.
    MaybeTerminal,
    /// The app shows no text, and copying isn't tried there.
    NoText,
    /// The app shows no text, and copying brought none.
    NothingCopied,
    /// Asking the app to copy would risk losing the previous clipboard item.
    ClipboardHeld,
    /// Copying brought a whole line that nobody had selected.
    WholeLine,
    /// A menu had the keyboard.
    MenuOpen,
}

/// Why a Quick Fix pasted nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LeftWhy {
    /// Another app or window is in front.
    OtherWindow,
    /// The same window, another box in it.
    OtherBox,
    /// The box didn't say what it holds.
    NoAnswer,
    /// It holds something else now.
    Changed,
    /// The box can't be looked at again, and too long had gone by: the panel showed the answer.
    TooLate,
    /// The person had typed or clicked since, and the box can't be looked at again, or the answer was one
    /// for the panel.
    WentOn,
    /// The same, but Iris couldn't start looking out for typing.
    NotWatched,
}

/// Why an answer didn't get into the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReplaceWhy {
    /// The Mac keeps Iris out of this app now.
    KeptOut,
    /// Another app was holding the clipboard.
    ClipboardHeld,
    /// The app never came back to the front.
    NotInFront,
    MenuOpen,
    /// The app lost the keyboard on the way.
    LostFocus,
    /// Not everything in the box was selected, or nothing could tell, so a paste would have left the
    /// old text beside the new.
    NotSelected,
    /// The editor holds more than it drew (a long note, a link's address), and the answer couldn't be put
    /// in without losing it.
    NotAllShown,
    /// The app would have given a list in it other numbers (Obsidian).
    ListNumbers,
    /// The box holds other words than the answer was made from: somebody wrote on with the panel open.
    Changed,
    /// What the answer was made from isn't selected any more.
    NoLongerSelected,
    /// The app's own copy came late, and pasting again didn't work.
    LateCopy,
    /// The box still held the old text afterwards.
    Untouched,
    /// Another box of the same app had the keyboard.
    OtherBox,
    /// The box didn't take it (setup's practice box, or a test's).
    BoxRefused,
}

/// Why a check gave no answer. Those the helper says come by their code (`from_code`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CheckWhy {
    Empty,
    TooLong,
    /// The answer dropped a name or a link.
    LostNames,
    /// The answer stopped before its end, or left something out.
    Incomplete,
    EmptyAnswer,
    TimedOut,
    /// It answered something other than the message.
    OffTask,
    /// The model is being moved.
    Moving,
    /// The helper stopped while it ran.
    HelperStopped,
    /// The drive the model is on went away.
    DriveAway,
    /// The model couldn't be got ready.
    Model(ModelWhy),
    /// The engine failed while writing.
    Engine,
    #[default]
    Unknown,
}

/// Why a model couldn't be got ready.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ModelWhy {
    NoRoom,
    /// The chosen drive isn't connected.
    Away,
    /// Its format can't hold a file this big.
    CantHold,
    NoAccess,
    Offline,
    NotDownloaded,
    /// What came down isn't the whole file.
    BadDownload,
    /// Something else is writing the same download.
    Busy,
    /// The download program isn't there or stopped.
    Download,
    /// The engine isn't in this copy, or didn't start.
    NoEngine,
    /// The model's file didn't load.
    LoadFailed,
    /// The engine stopped writing.
    Engine,
    /// The helper stopped meanwhile.
    HelperStopped,
    /// The helper keeps stopping, so it isn't started again.
    KeepsStopping,
    #[default]
    Unknown,
}

impl ModelWhy {
    pub fn from_code(code: &str) -> ModelWhy {
        match code {
            "noRoom" => ModelWhy::NoRoom,
            "away" => ModelWhy::Away,
            "cantHold" => ModelWhy::CantHold,
            "noAccess" => ModelWhy::NoAccess,
            "offline" => ModelWhy::Offline,
            "notDownloaded" => ModelWhy::NotDownloaded,
            "badDownload" => ModelWhy::BadDownload,
            "busy" => ModelWhy::Busy,
            "download" => ModelWhy::Download,
            "noEngine" => ModelWhy::NoEngine,
            "loadFailed" => ModelWhy::LoadFailed,
            "engine" => ModelWhy::Engine,
            _ => ModelWhy::Unknown,
        }
    }
}

impl CheckWhy {
    pub fn from_code(code: &str) -> CheckWhy {
        match code {
            "emptyInput" => CheckWhy::Empty,
            "tooLong" => CheckWhy::TooLong,
            "lostNames" => CheckWhy::LostNames,
            "incomplete" => CheckWhy::Incomplete,
            "emptyOutput" => CheckWhy::EmptyAnswer,
            "timedOut" => CheckWhy::TimedOut,
            "offTask" => CheckWhy::OffTask,
            "moving" => CheckWhy::Moving,
            "engine" => CheckWhy::Engine,
            other => match ModelWhy::from_code(other) {
                ModelWhy::Unknown => CheckWhy::Unknown,
                why => CheckWhy::Model(why),
            },
        }
    }
}

/// What happens after the helper stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Next {
    Again,
    /// Started again, on the processor this time.
    WithoutTheCard,
    /// It keeps stopping: not started again until Iris is reopened.
    NotAgain,
}

/// What does the model's work.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Runs {
    /// A Mac's own chip.
    Chip,
    Card,
    Processor,
    Unknown,
}

impl Runs {
    pub fn on(backend: &str) -> Runs {
        match backend {
            "mlx" => Runs::Chip,
            "vulkan" => Runs::Card,
            "cpu" => Runs::Processor,
            _ => Runs::Unknown,
        }
    }
}

/// What became of the small extra file some models have, which makes Fix better (`FixAddon`). Nobody is
/// shown any of it: without the file Iris works as it did before there was one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AddonWhat {
    /// Its download began, ended, or broke off.
    Coming,
    Here,
    NotHere,
    /// Not the file Iris was tested with.
    Damaged,
    /// Left out of one load, because the last one with it never finished.
    LeftOut,
    /// That happened too often: it isn't tried any more.
    GivenUp,
    /// It couldn't be read or added.
    Refused,
    /// The model has it.
    InUse,
}

impl AddonWhat {
    /// The helper's words (`HelperNews.Addon`).
    pub fn from_code(code: &str) -> Option<AddonWhat> {
        Some(match code {
            "coming" => AddonWhat::Coming,
            "here" => AddonWhat::Here,
            "notHere" => AddonWhat::NotHere,
            "damaged" => AddonWhat::Damaged,
            "leftOut" => AddonWhat::LeftOut,
            "givenUp" => AddonWhat::GivenUp,
            "refused" => AddonWhat::Refused,
            "inUse" => AddonWhat::InUse,
            _ => return None,
        })
    }
}

/// What Iris made of the graphics card, when a load on it went wrong before (Windows).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CardWhat {
    /// Given up on, for this many days: the model runs on the processor meanwhile.
    LeftAlone { days: u32, times: u32 },
    /// Those days are over.
    AnotherTry,
    /// Nobody knows why the last load didn't finish, so the card is used again.
    DidNotFinish,
}

/// How moving the model to another folder went.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MoveEnd {
    Moved,
    /// Moved, but the helper hasn't found it (or all of it) there yet.
    Unconfirmed,
    Stopped,
    DriveGone,
    /// The folder picked isn't on a drive Iris can use.
    NotThere,
    /// A folder a sync service keeps online.
    SyncedOnline,
    /// A shared folder with no drive letter.
    NoLetter,
    DriveFull,
    CantHold,
    NotAllowed,
    /// The helper couldn't let go of it.
    NotTaken,
    Failed,
}

/// Which step of an update.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UpdateStep {
    Looking,
    Downloading,
    Checking,
    Installing,
}

/// Why an update didn't happen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UpdateWhy {
    /// The download stopped, never came or was refused; the number says how.
    NoDownload,
    NoRoom,
    /// Couldn't make its folder.
    NoFolder,
    /// What came isn't a whole Iris.
    NotWhole,
    /// It isn't signed as Iris is.
    NotSigned,
    NotNewer,
    NeedsNewerSystem,
    /// Iris runs as administrator.
    AsAdministrator,
    /// Iris runs from the download's own folder.
    NotInApplications,
    /// The helper that installs it was held up or blocked.
    HelperBlocked,
    /// It never got going, and nothing says why.
    HelperSlow,
    HelperNotReady,
    /// Iris was in the middle of something it couldn't close on.
    Busy,
    /// Iris was still closing.
    StillOpen,
    /// The old Iris couldn't be moved aside, or the new one put there.
    NotSwapped,
    /// Windows' installer said no; the number is its own.
    Installer,
    /// It ended without saying how.
    Unfinished,
}

/// What went wrong with the settings' file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SettingsWhy {
    NotRead,
    /// It couldn't be understood: kept aside, and the defaults used.
    Damaged,
    /// This many settings went back to their defaults.
    SomeNotUnderstood(u32),
    NotSaved,
}

/// What keeps the shortcuts from working.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeysWhy {
    /// The shortcut couldn't be taken: another app or the system has it.
    OpenTaken,
    QuickFixTaken,
    /// Listening to the keyboard isn't allowed or didn't start.
    NeedsAccessibility,
    NeedsInputMonitoring,
    NeedsReopening,
    NoListener,
    /// It works again.
    Listening,
}

/// A page of setup.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SetupStep {
    Allow,
    Model,
    TryIt,
    Done,
}

/// Why Iris couldn't move itself to Applications.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MoveInWhy {
    NotAllowed,
    NoRoom,
    OtherApp,
    StillOpen,
    Failed,
}

/// What takes time, and so has a start and an end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Doing {
    /// How many characters and lines went in, never which.
    Check { tone: Tone, chars: u32, lines: u32 },
    Load(Model),
    Download(Model),
    Read,
    Replace,
    MoveModel,
    Update(UpdateStep),
}

// MARK: - A line

/// Everything the record can say. See the top of this file before adding to it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Line {
    Opened { version: Option<Version>, before: Before },
    Closed,
    /// Iris's own code stopped here.
    Fault { at: Spot },
    /// The window didn't answer for this long.
    Froze { seconds: u32, during: Option<Doing> },
    Slept { minutes: u32 },
    /// A failure with no line of its own.
    Unexpected { at: Spot, error: Option<i32> },
    /// More came in a minute than is kept.
    LeftOut { lines: u32 },
    Started(Doing),
    /// A job ended without saying how.
    Unfinished,
    /// A job ended because it wasn't wanted any more.
    Dropped,
    Setup(SetupStep),
    Settings { why: SettingsWhy, error: Option<i32> },
    Keys(KeysWhy),
    /// Opening at login couldn't be changed.
    LoginNotSet { error: Option<i32> },
    MoveIn(MoveInWhy),
    /// A web page couldn't be opened.
    PageNotOpened { error: Option<i32> },

    HelperStarted { card_off: bool },
    HelperNotStarted { error: Option<i32> },
    /// It went by itself. `exit` and `at` when somebody could tell.
    HelperStopped { exit: Option<u32>, at: Option<Spot>, next: Next },
    /// It said something that made no sense: this many bytes of it.
    HelperGarbled { bytes: u32 },
    ModelReady { model: Model, ms: u32, runs: Runs },
    ModelFailed { model: Model, why: ModelWhy, number: Option<i32>, part: Option<Part> },
    Downloaded { model: Model, seconds: u32 },
    Addon { model: Model, what: AddonWhat, why: Option<ModelWhy>, number: Option<i32> },
    Card(CardWhat),
    ModelPlace(MoveEnd),

    /// `list_lost`: most of the writer's list isn't in the answer, and Iris said so. `text_lost`: the
    /// same of a good part of the sentences.
    CheckDone { first_ms: Option<u32>, ms: u32, chars: u32, lines: u32, list_lost: bool, #[serde(default)] text_lost: bool },
    CheckFailed { why: CheckWhy, number: Option<i32>, ms: u32 },
    /// Something newer took its place, or it was closed.
    CheckStopped { ms: u32 },

    ReadDone { ms: u32, by_copying: bool },
    ReadFailed { why: ReadWhy, ms: u32, app: Option<AppName> },
    LeftAlone { why: LeftWhy, app: Option<AppName> },
    /// `seen`: Iris saw the box change.
    Replaced { ms: u32, seen: bool },
    NotReplaced { why: ReplaceWhy, app: Option<AppName>, copied: bool },
    NotCopied,

    UpdateDownloaded { tries: u32 },
    /// One go at a download that broke off: the download program's number, and the site's answer.
    UpdateTry { number: Option<i32>, answer: Option<u16>, tries: u32 },
    UpdateFailed { to: Option<Version>, step: UpdateStep, why: UpdateWhy, number: Option<i32>, free_gb: Option<u32> },
    Updated,
}

impl Line {
    /// Kept longest: what went wrong, and what frames it.
    pub fn is_trouble(&self) -> bool {
        match self {
            Line::Opened { before, .. } => *before == Before::NotClosed,
            Line::Settings { .. }
            | Line::Fault { .. }
            | Line::Froze { .. }
            | Line::Unexpected { .. }
            | Line::Unfinished
            | Line::LoginNotSet { .. }
            | Line::MoveIn(_)
            | Line::PageNotOpened { .. }
            | Line::HelperNotStarted { .. }
            | Line::HelperStopped { .. }
            | Line::HelperGarbled { .. }
            | Line::ModelFailed { .. }
            | Line::CheckFailed { .. }
            | Line::ReadFailed { .. }
            | Line::LeftAlone { .. }
            | Line::NotReplaced { .. }
            | Line::NotCopied
            | Line::Card(_)
            | Line::UpdateTry { .. }
            | Line::UpdateFailed { .. } => true,
            Line::Keys(why) => *why != KeysWhy::Listening,
            Line::Addon { what, .. } => !matches!(what, AddonWhat::Coming | AddonWhat::Here | AddonWhat::InUse),
            Line::ModelPlace(end) => *end != MoveEnd::Moved && *end != MoveEnd::Stopped,
            Line::CheckDone { list_lost, text_lost, .. } => *list_lost || *text_lost,
            Line::Closed
            | Line::Slept { .. }
            | Line::LeftOut { .. }
            | Line::Started(_)
            | Line::Dropped
            | Line::Setup(_)
            | Line::HelperStarted { .. }
            | Line::ModelReady { .. }
            | Line::Downloaded { .. }
            | Line::CheckStopped { .. }
            | Line::ReadDone { .. }
            | Line::Replaced { .. }
            | Line::UpdateDownloaded { .. }
            | Line::Updated => false,
        }
    }

    /// The app it went wrong in. Never one somebody typed a password in, or turned Iris off in.
    pub fn app(&self) -> Option<&AppName> {
        match self {
            Line::ReadFailed { why: ReadWhy::Password | ReadWhy::TurnedOff, .. } => None,
            Line::ReadFailed { app, .. } | Line::LeftAlone { app, .. } | Line::NotReplaced { app, .. } => app.as_ref(),
            _ => None,
        }
    }
}

/// A line, when it was written, and the job it belongs to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Seconds since 1970.
    pub at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job: Option<u32>,
    pub line: Line,
}

// MARK: - Keeping them

/// The lines that stay, oldest first: none older than `DAYS`, and when there are too many, ordinary
/// ones go before the troubles.
pub fn prune(entries: Vec<Entry>, now: u64) -> Vec<Entry> {
    // A clock put back leaves lines from the future: they'd never get old.
    let mut kept: Vec<Entry> = entries.into_iter().filter(|e| e.at <= now + 86_400 && now.saturating_sub(e.at) < KEPT_FOR).collect();
    let sizes: Vec<usize> = kept.iter().map(|e| written(e).len()).collect();
    let mut over = sizes.iter().sum::<usize>();
    if over <= MOST_BYTES {
        return kept;
    }
    let mut drop = vec![false; kept.len()];
    for troubles_too in [false, true] {
        for (i, e) in kept.iter().enumerate() {
            if over > CUT_TO && !drop[i] && (troubles_too || !e.line.is_trouble()) {
                drop[i] = true;
                over -= sizes[i];
            }
        }
    }
    let mut at = 0;
    kept.retain(|_| {
        at += 1;
        !drop[at - 1]
    });
    kept
}

fn written(e: &Entry) -> String {
    serde_json::to_string(e).map(|s| s + "\n").unwrap_or_default()
}

/// The lines in a file. One that isn't one of ours (damaged, written by hand, or a newer Iris's) is
/// left out, never kept as it is.
pub fn read_lines(text: &str) -> Vec<Entry> {
    text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

struct Book {
    entries: VecDeque<Entry>,
    bytes: usize,
    to: Option<Sender<Write_>>,
    minute: u64,
    in_minute: u32,
    left_out: u32,
}

enum Write_ {
    Add(String),
    /// The whole file anew.
    All(String),
    /// No file at all; whether it's gone.
    Clear(Sender<bool>),
    Flush(Sender<()>),
}

static BOOK: Mutex<Book> = Mutex::new(Book { entries: VecDeque::new(), bytes: 0, to: None, minute: 0, in_minute: 0, left_out: 0 });
static FILE: OnceLock<PathBuf> = OnceLock::new();
static JOBS: AtomicU32 = AtomicU32::new(1);

pub fn now() -> u64 {
    crate::update_feed::now_epoch()
}

impl Book {
    fn add(&mut self, entry: Entry) {
        let minute = entry.at / 60;
        if minute != self.minute {
            let left_out = std::mem::take(&mut self.left_out);
            (self.minute, self.in_minute) = (minute, 0);
            if left_out > 0 {
                self.keep(Entry { at: entry.at, job: None, line: Line::LeftOut { lines: left_out } });
            }
        }
        self.in_minute += 1;
        if self.in_minute > A_MINUTE {
            self.left_out += 1;
            return;
        }
        self.keep(entry);
    }

    fn keep(&mut self, entry: Entry) {
        let text = written(&entry);
        let at = entry.at;
        self.bytes += text.len();
        self.entries.push_back(entry);
        let old = self.entries.front().is_some_and(|e| at.saturating_sub(e.at) >= KEPT_FOR);
        if old || self.bytes > MOST_BYTES {
            self.tidy(at);
        } else if let Some(to) = &self.to {
            // The writer only ends with Iris.
            to.send(Write_::Add(text)).ok(); // dropped: the line is still in memory
        }
    }

    fn tidy(&mut self, now: u64) {
        let kept = prune(std::mem::take(&mut self.entries).into(), now);
        let all: String = kept.iter().map(written).collect();
        self.bytes = all.len();
        self.entries = kept.into();
        if let Some(to) = &self.to {
            to.send(Write_::All(all)).ok(); // dropped: the lines are still in memory
        }
    }
}

fn book<R>(f: impl FnOnce(&mut Book) -> R) -> R {
    f(&mut BOOK.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Where the record is: with the Mac's other logs, or in this PC's own folder on Windows (never the
/// settings' one, which a company can copy to its server as somebody signs out). A test build and a
/// run with its own `IRIS_HOME` each have their own.
pub fn file() -> PathBuf {
    let own_home = std::env::var_os("IRIS_HOME").is_some();
    if cfg!(target_os = "macos")
        && !own_home
        && let Some(home) = std::env::var_os("HOME")
    {
        let name = if crate::store::is_installed_iris() { "Iris".into() } else { crate::store::bundle_id() };
        return PathBuf::from(home).join("Library/Logs").join(name).join("record.log");
    }
    if cfg!(windows)
        && !own_home
        && let Some(local) = std::env::var_os("LOCALAPPDATA")
    {
        return PathBuf::from(local).join(if crate::store::is_installed_iris() { "Iris" } else { "Iris (development)" }).join("record.log");
    }
    crate::store::home().join("record.log")
}

fn append(path: &Path, text: &str) -> std::io::Result<()> {
    let mut open = std::fs::OpenOptions::new();
    open.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    open.open(path)?.write_all(text.as_bytes())
}

fn write_all(path: &Path, text: &str) -> std::io::Result<()> {
    let new = path.with_extension("new");
    // One left by an Iris that was ended halfway.
    std::fs::remove_file(&new).ok(); // dropped: there usually is none
    append(&new, text)?;
    std::fs::rename(&new, path)
}

/// Takes the file away, and one left by an Iris that was ended halfway. False when one is still there.
fn clear(path: &Path) -> bool {
    [path.to_path_buf(), path.with_extension("new")].iter().all(|p| match std::fs::remove_file(p) {
        Ok(()) => true,
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    })
}

fn writer(path: PathBuf, from: Receiver<Write_>) {
    for what in from {
        // It can't be said in the record that the record can't be written. The lines stay in memory,
        // and a report made from this Iris still has them.
        match what {
            Write_::Add(text) => append(&path, &text).ok(), // dropped: see above
            Write_::All(text) => write_all(&path, &text).ok(), // dropped: see above
            Write_::Clear(done) => done.send(clear(&path)).ok(), // dropped: whoever asked stopped waiting
            Write_::Flush(done) => done.send(()).ok(), // dropped: whoever asked stopped waiting
        };
    }
}

/// Starts keeping the record on disk, with what's there from before. Once, as the app starts.
pub fn open(cx: &gpui::App) {
    #[cfg(not(test))]
    freeze::ready(cx);
    #[cfg(test)]
    let _ = cx;
    let path = file();
    if FILE.set(path.clone()).is_err() {
        return;
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).ok(); // dropped: writing then fails, and memory keeps the lines
    }
    let earlier = read_lines(&String::from_utf8_lossy(&std::fs::read(&path).unwrap_or_default()));
    let before = how_it_ended(&earlier, now(), up_for());
    let (tx, rx) = channel();
    let started = std::thread::Builder::new().name("iris-record".into()).spawn(move || writer(path, rx)).is_ok();
    book(|b| {
        let since: Vec<Entry> = std::mem::take(&mut b.entries).into();
        b.entries = earlier.into_iter().chain(since).collect();
        b.to = started.then_some(tx);
        b.tidy(now());
    });
    watch_for_faults();
    say(Line::Opened { version: Version::read(&crate::updater::version()), before });
}

/// Iris is closing: says so, and waits a moment for the disk.
pub fn close() {
    // Nothing since it was deleted: then the file stays away.
    if !book(|b| b.entries.is_empty()) {
        say(Line::Closed);
    }
    flush();
    // Whatever ends with the app from here on (a job, dropped) mustn't come after that line: the
    // next start reads the last one to know how this Iris ended.
    book(|b| b.to = None);
}

fn flush() {
    let (tx, rx) = channel();
    if book(|b| b.to.as_ref().is_some_and(|to| to.send(Write_::Flush(tx)).is_ok())) {
        rx.recv_timeout(Duration::from_millis(400)).ok(); // dropped: a slow disk doesn't keep Iris open
    }
}

/// Settings › Privacy's Delete: everything, on disk and in memory. False when a file is still there.
pub fn delete() -> bool {
    let (tx, rx) = channel();
    // Asked for while the book is held: what another thread writes from here on comes after it.
    let asked = book(|b| {
        b.entries.clear();
        (b.bytes, b.left_out) = (0, 0);
        b.to.as_ref().is_some_and(|to| to.send(Write_::Clear(tx)).is_ok())
    });
    if asked { rx.recv_timeout(Duration::from_secs(2)).unwrap_or(false) } else { FILE.get().is_none_or(|p| clear(p)) }
}

/// Every line kept, oldest first.
pub fn entries() -> Vec<Entry> {
    #[cfg(test)]
    return TESTED.with(|t| t.borrow().clone());
    #[cfg(not(test))]
    book(|b| {
        // A computer left alone for days: nothing was written meanwhile, so nothing was dropped.
        if b.entries.front().is_some_and(|e| now().saturating_sub(e.at) >= KEPT_FOR) {
            b.tidy(now());
        }
        b.entries.iter().cloned().collect()
    })
}

/// How the Iris before this one ended. `up_for`: how long the computer has been on.
fn how_it_ended(earlier: &[Entry], now: u64, up_for: Option<u64>) -> Before {
    let Some(last) = earlier.last() else { return Before::First };
    if last.line == Line::Closed {
        Before::Closed
    } else if matches!(last.line, Line::Fault { .. }) {
        // Whatever the computer did later, Iris had already gone wrong.
        Before::NotClosed
    } else if up_for.is_some_and(|up| now.saturating_sub(up) > last.at) {
        Before::WithTheComputer
    } else {
        Before::NotClosed
    }
}

#[cfg(target_os = "macos")]
fn up_for() -> Option<u64> {
    let mut since = libc_timeval { sec: 0, usec: 0 };
    let mut size = std::mem::size_of::<libc_timeval>();
    let ok = unsafe { sysctlbyname(c"kern.boottime".as_ptr(), &mut since as *mut _ as *mut _, &mut size, std::ptr::null_mut(), 0) } == 0;
    (ok && since.sec > 0).then(|| now().saturating_sub(since.sec as u64))
}

#[cfg(target_os = "macos")]
#[repr(C)]
#[allow(non_camel_case_types)]
struct libc_timeval {
    sec: i64,
    usec: i32,
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn sysctlbyname(name: *const std::ffi::c_char, old: *mut std::ffi::c_void, size: *mut usize, new: *mut std::ffi::c_void, new_size: usize) -> i32;
}

#[cfg(windows)]
fn up_for() -> Option<u64> {
    Some(unsafe { windows::Win32::System::SystemInformation::GetTickCount64() } / 1000)
}

#[cfg(not(any(target_os = "macos", windows)))]
fn up_for() -> Option<u64> {
    None
}

// MARK: - Saying something

#[cfg(test)]
thread_local! {
    /// Under test each thread has a record of its own.
    static TESTED: std::cell::RefCell<Vec<Entry>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Writes a line.
pub fn say(line: Line) {
    say_for(None, line);
}

fn say_for(job: Option<u32>, line: Line) {
    let entry = Entry { at: now(), job, line };
    if crate::trace_enabled() {
        eprintln!("record: {}", written(&entry).trim_end());
    }
    #[cfg(test)]
    // A job a test left behind can end as its thread does, when there's nothing left to write to.
    TESTED.try_with(|t| t.borrow_mut().push(entry)).ok(); // dropped: that test is over
    #[cfg(not(test))]
    book(|b| b.add(entry));
}

/// Shows that a failure is in the record. A message about one can't be made without it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Told(());

/// Writes a line about a failure someone is about to be told of.
pub fn told(line: Line) -> Told {
    say(line);
    Told(())
}

impl Told {
    /// The failure's line is written where it happened (named in a comment beside the call).
    pub fn already() -> Told {
        Told(())
    }
}

/// A failure nobody foresaw: where in the code, and the system's number for it. Never its words.
#[track_caller]
pub fn unexpected(error: &std::io::Error) -> Told {
    unexpected_number(error.raw_os_error())
}

#[track_caller]
pub fn unexpected_number(error: Option<i32>) -> Told {
    told(Line::Unexpected { at: Spot::here(Location::caller()), error })
}

/// Something that takes time: its start is written as it's made, its end by `end`.
#[derive(Debug)]
pub struct Job {
    number: u32,
    since: Instant,
    doing: Doing,
    ended: bool,
}

impl Job {
    pub fn start(doing: Doing) -> Job {
        let number = JOBS.fetch_add(1, Ordering::Relaxed);
        say_for(Some(number), Line::Started(doing));
        freeze::began(number, doing);
        Job { number, since: Instant::now(), doing, ended: false }
    }

    pub fn ms(&self) -> u32 {
        self.since.elapsed().as_millis().min(u32::MAX as u128) as u32
    }

    pub fn doing(&self) -> Doing {
        self.doing
    }

    /// What it came to.
    pub fn end(mut self, line: Line) -> Told {
        self.ended = true;
        say_for(Some(self.number), line);
        Told(())
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        freeze::ended(self.number);
        if !self.ended {
            say_for(Some(self.number), Line::Unfinished);
        }
    }
}

// MARK: - Faults in Iris's own code

/// A panic writes where it happened. Its message is never kept: it can quote what was being worked on.
fn watch_for_faults() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(at) = info.location().and_then(|l| Spot::new(l.file(), l.line())) {
            fault(at);
        }
        before(info);
    }));
}

/// Straight to the disk: the process may be about to end, and the thread that failed may hold the book.
fn fault(at: Spot) {
    let entry = Entry { at: now(), job: None, line: Line::Fault { at } };
    if let Some(path) = FILE.get() {
        append(path, &written(&entry)).ok(); // dropped: there's nowhere left to say it
    }
    if let Ok(mut b) = BOOK.try_lock() {
        b.bytes += written(&entry).len();
        b.entries.push_back(entry);
    }
}

// MARK: - Freezes

/// Notices when the window stops answering while Iris is doing something. Nothing runs otherwise.
pub mod freeze {
    use super::*;
    #[cfg(not(test))]
    use std::sync::atomic::AtomicU64;

    /// Shorter than this is a slow moment, not a freeze.
    const FROZEN: Duration = Duration::from_secs(3);
    #[cfg(not(test))]
    const LOOK: Duration = Duration::from_millis(500);

    /// What Iris is doing, and who watches it. One lock for both: a job that starts as a watch ends
    /// is seen by it, or gets one of its own.
    #[derive(Default)]
    pub(super) struct Busy {
        pub(super) jobs: Vec<(u32, Doing)>,
        watched: bool,
        /// Which watch this is, so one that's over never goes on beside the next.
        watch: u64,
    }

    impl Busy {
        /// A new watch's number, when there's something to watch and nobody does.
        pub(super) fn needs_watch(&mut self) -> Option<u64> {
            if self.watched || self.jobs.is_empty() {
                return None;
            }
            self.watched = true;
            self.watch += 1;
            Some(self.watch)
        }

        pub(super) fn is_on(&self, watch: u64) -> bool {
            self.watched && self.watch == watch
        }

        /// Ends the watch when nothing is left to do.
        pub(super) fn may_rest(&mut self) -> bool {
            self.watched &= !self.jobs.is_empty();
            !self.watched
        }
    }

    static DOING: Mutex<Busy> = Mutex::new(Busy { jobs: Vec::new(), watched: false, watch: 0 });
    #[cfg(not(test))]
    static BEAT: AtomicU64 = AtomicU64::new(0);

    fn doing() -> std::sync::MutexGuard<'static, Busy> {
        DOING.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn began(number: u32, what: Doing) {
        #[cfg(not(test))]
        {
            doing().jobs.push((number, what));
            watch();
        }
        #[cfg(test)]
        let _ = (number, what);
    }

    pub(super) fn ended(number: u32) {
        doing().jobs.retain(|(n, _)| *n != number);
    }

    /// What a look finds. `quiet`: since the window last answered; `watch_gap`: since the watcher
    /// itself last looked, long when the whole computer slept.
    pub(super) fn is_frozen(quiet: Duration, watch_gap: Duration) -> bool {
        quiet >= FROZEN && watch_gap < FROZEN
    }

    #[cfg(not(test))]
    thread_local! {
        /// The main thread, once Iris runs: the one that has to go on answering.
        static MAIN: std::cell::RefCell<Option<gpui::AsyncApp>> = const { std::cell::RefCell::new(None) };
    }

    /// Called on the main thread as Iris starts.
    #[cfg(not(test))]
    pub(super) fn ready(cx: &gpui::App) {
        MAIN.with(|m| *m.borrow_mut() = Some(cx.to_async()));
    }

    /// Watches until Iris has nothing left to do. Only from the main thread: a job made on another
    /// one is watched while something else is.
    #[cfg(not(test))]
    fn watch() {
        let Some(main) = MAIN.with(|m| m.borrow().clone()) else { return };
        let Some(mine) = doing().needs_watch() else { return };
        BEAT.fetch_add(1, Ordering::SeqCst);
        let clock = main.background_executor().clone();
        main.foreground_executor()
            .spawn(async move {
                while doing().is_on(mine) {
                    BEAT.fetch_add(1, Ordering::SeqCst);
                    clock.timer(LOOK).await;
                }
            })
            .detach();
        let started = std::thread::Builder::new().name("iris-answers".into()).spawn(look_on);
        if started.is_err() {
            doing().watched = false;
        }
    }

    #[cfg(not(test))]
    fn look_on() {
        let (mut beat, mut answered, mut looked) = (0, Instant::now(), std::time::SystemTime::now());
        let mut frozen: Option<Option<Doing>> = None;
        loop {
            std::thread::sleep(LOOK);
            // By the clock on the wall: the other one stands still while a Mac sleeps.
            let gap = looked.elapsed().unwrap_or_default();
            looked = std::time::SystemTime::now();
            if gap >= Duration::from_secs(60) {
                say(Line::Slept { minutes: (gap.as_secs() / 60) as u32 });
            }
            let now = BEAT.load(Ordering::SeqCst);
            if now != beat || gap >= FROZEN {
                if let Some(during) = frozen.take() {
                    say(Line::Froze { seconds: answered.elapsed().as_secs() as u32, during });
                }
                (beat, answered) = (now, Instant::now());
            } else if frozen.is_none() && is_frozen(answered.elapsed(), gap) {
                // Said now too: it may never answer again.
                let during = doing().jobs.last().map(|(_, d)| *d);
                say(Line::Froze { seconds: answered.elapsed().as_secs() as u32, during });
                frozen = Some(during);
            }
            if frozen.is_none() && doing().may_rest() {
                return;
            }
        }
    }
}

/// Lines for a scene or a test, in place of the real record.
#[cfg(test)]
pub fn take_for_test() -> Vec<Entry> {
    TESTED.with(|t| std::mem::take(&mut *t.borrow_mut()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(at: u64, line: Line) -> Entry {
        Entry { at, job: None, line }
    }

    /// What people write, and what the computer says about them: none of it is a name of any kind here.
    const SECRETS: [&str; 14] = [
        "i shuld of told anna about the surgery",
        "Dear Mr. Okafor,\nyour results are in",
        "/Users/anna.okafor/Documents/divorce.docx",
        "C:\\Users\\Anna\\Desktop\\plan.txt",
        "anna.okafor@example.com",
        "https://bank.example.com/account?id=8812",
        "मेरा नाम अन्ना है",
        "Inbox (3) - anna@example.com - Mail",
        "No such file or directory: /Users/anna/x.rs",
        "password hunter2",
        "error: \"salary is 90,000\"",
        "\u{202e}txt.exe",
        "",
        "   ",
    ];

    #[test]
    fn a_name_never_takes_a_sentence_a_path_or_an_address() {
        for s in SECRETS {
            assert_eq!(Part::read(s), None, "{s}");
            assert_eq!(Version::read(s), None, "{s}");
            assert_eq!(Spot::read(s), None, "{s}");
            assert_eq!(Model::of(s).name(), "another model", "{s}");
            assert_eq!(Tone::of(s), Tone::Own, "{s}");
            assert_eq!(CheckWhy::from_code(s), CheckWhy::Unknown, "{s}");
            assert_eq!(ModelWhy::from_code(s), ModelWhy::Unknown, "{s}");
        }
        for s in ["/Users/anna/x", "C:\\Users\\Anna", "anna@example.com", "one\ntwo", "https://x.example", "a | b", ""] {
            assert_eq!(AppName::read(s), None, "{s}");
        }
        assert_eq!(AppName::read(&"a".repeat(41)), None);
        assert_eq!(AppName::read(" Microsoft Teams ").unwrap().as_str(), "Microsoft Teams");
    }

    #[test]
    fn a_place_in_the_code_loses_its_folders() {
        for (path, says) in [
            ("src/flow.rs", "flow.rs:273"),
            ("/Users/anna/.cargo/registry/src/index-1/gpui-0.3.0/src/window.rs", "window.rs:273"),
            ("C:\\Users\\Anna\\llama\\src\\llama-sampler.cpp", "llama-sampler.cpp:273"),
        ] {
            assert_eq!(Spot::new(path, 273).unwrap().to_string(), says);
        }
        for path in ["/Users/anna", "anna", "my letter.rs", "notes.docx", ".rs", ""] {
            assert_eq!(Spot::new(path, 1), None, "{path}");
        }
    }

    /// A file someone changed by hand, or that broke, brings nothing in.
    #[test]
    fn a_damaged_file_brings_no_words_in() {
        let good = written(&at(5, Line::ReadFailed { why: ReadWhy::Nothing(Nothing::NoText), ms: 9, app: AppName::read("Teams") }));
        for secret in SECRETS.iter().filter(|s| !s.trim().is_empty()) {
            let quoted = serde_json::to_string(secret).unwrap();
            let bad = format!(
                "{secret}\n{{\"at\":5,\"line\":{{\"Fault\":{{\"at\":{quoted}}}}}}}\n{{\"at\":5,\"line\":{quoted}}}\n{{\"at\":5,\"line\":{{\"ModelFailed\":{{\"model\":{quoted},\"why\":\"Unknown\",\"number\":null,\"part\":{quoted}}}}}}}\n{good}"
            );
            assert_eq!(read_lines(&bad), read_lines(&good), "{secret}");
        }
        // Its model's name is the only word there: read as another model, not as it's written.
        let model = read_lines("{\"at\":5,\"line\":{\"Started\":{\"Load\":\"anna\"}}}");
        assert!(!written(&model[0]).contains("anna"));
    }

    #[test]
    fn every_line_comes_back_as_it_was_written() {
        for line in crate::report::every_line() {
            let e = Entry { at: 1_700_000_000, job: Some(3), line };
            assert_eq!(read_lines(&written(&e)), vec![e]);
        }
    }

    #[test]
    fn a_week_and_no_longer() {
        let now = 100 * 86_400;
        let kept = prune(vec![at(now - KEPT_FOR, Line::Closed), at(now - KEPT_FOR + 1, Line::Closed), at(now + 3 * 86_400, Line::Closed)], now);
        assert_eq!(kept, vec![at(now - KEPT_FOR + 1, Line::Closed)]);
    }

    #[test]
    fn a_full_record_drops_ordinary_lines_before_troubles() {
        let now = 1_000_000;
        let mut all = vec![at(now - 9000, Line::NotCopied)];
        all.extend((0..9000).map(|i| at(now - 9000 + i, Line::ReadDone { ms: 5, by_copying: false })));
        let size = |v: &[Entry]| v.iter().map(|e| written(e).len()).sum::<usize>();
        assert!(size(&all) > MOST_BYTES);
        let kept = prune(all, now);
        assert!(size(&kept) <= CUT_TO, "{}", size(&kept));
        assert_eq!(kept[0].line, Line::NotCopied);
        assert_eq!(kept.last().unwrap().at, now - 1, "the newest stay");
        // Only troubles, and still too many: the oldest go.
        let kept = prune((0..9000).map(|i| at(now - 9000 + i, Line::ReadFailed { why: ReadWhy::Password, ms: 5, app: None })).collect(), now);
        assert!(size(&kept) <= CUT_TO);
        assert_eq!(kept.last().unwrap().at, now - 1);
    }

    #[test]
    fn a_loop_is_counted_not_kept() {
        let mut b = Book { entries: VecDeque::new(), bytes: 0, to: None, minute: 0, in_minute: 0, left_out: 0 };
        for _ in 0..500 {
            b.add(at(600, Line::NotCopied));
        }
        assert_eq!(b.entries.len(), A_MINUTE as usize);
        b.add(at(660, Line::Closed));
        let last: Vec<_> = b.entries.iter().rev().take(2).map(|e| e.line.clone()).collect();
        assert_eq!(last, [Line::Closed, Line::LeftOut { lines: 380 }]);
    }

    #[test]
    fn how_the_last_one_ended() {
        let day = 86_400;
        assert_eq!(how_it_ended(&[], 9 * day, Some(day)), Before::First);
        assert_eq!(how_it_ended(&[at(8 * day, Line::Closed)], 9 * day, Some(10 * day)), Before::Closed);
        assert_eq!(how_it_ended(&[at(8 * day, Line::NotCopied)], 9 * day, Some(2 * day)), Before::NotClosed);
        assert_eq!(how_it_ended(&[at(8 * day, Line::NotCopied)], 9 * day, Some(3600)), Before::WithTheComputer);
        assert_eq!(how_it_ended(&[at(8 * day, Line::NotCopied)], 9 * day, None), Before::NotClosed);
        let fault = Line::Fault { at: Spot::new("panel.rs", 12).unwrap() };
        assert_eq!(how_it_ended(&[at(8 * day, fault)], 9 * day, Some(3600)), Before::NotClosed, "it had gone wrong before that");
    }

    #[test]
    fn delete_leaves_no_file_and_says_when_one_stays() {
        let dir = std::env::temp_dir().join(format!("iris-record-{}", std::process::id()));
        let path = dir.join("record.log");
        std::fs::create_dir_all(&dir).unwrap();
        append(&path, "{}\n").unwrap();
        append(&path.with_extension("new"), "half").unwrap();
        assert!(clear(&path));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        assert!(clear(&path), "there's none to take away");
        // What can't be taken away is still there, and said to be.
        std::fs::create_dir(&path).unwrap();
        assert!(!clear(&path));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A password or an app Iris is turned off in never has its app named, even from a file changed by hand.
    #[test]
    fn some_apps_are_never_named() {
        for (why, named) in [(ReadWhy::Password, false), (ReadWhy::TurnedOff, false), (ReadWhy::Nothing(Nothing::NoText), true)] {
            assert_eq!(Line::ReadFailed { why, ms: 1, app: AppName::read("Bank") }.app().is_some(), named, "{why:?}");
        }
    }

    #[test]
    fn one_watch_at_a_time_and_never_none_while_something_runs() {
        let mut b = freeze::Busy::default();
        assert_eq!(b.needs_watch(), None, "nothing to watch");
        b.jobs.push((1, Doing::Read));
        let first = b.needs_watch().unwrap();
        assert_eq!(b.needs_watch(), None, "it's watched");
        b.jobs.clear();
        // The next job starts before the watch has looked: it goes on.
        b.jobs.push((2, Doing::Replace));
        assert!(!b.may_rest() && b.is_on(first));
        b.jobs.clear();
        assert!(b.may_rest() && !b.is_on(first));
        // The next has a watch of its own, and the old one's timer stops for good.
        b.jobs.push((3, Doing::Read));
        let next = b.needs_watch().unwrap();
        assert!(b.is_on(next) && !b.is_on(first));
    }

    #[test]
    fn a_job_dropped_without_an_end_says_so() {
        take_for_test();
        drop(Job::start(Doing::Read));
        Job::start(Doing::Replace).end(Line::Replaced { ms: 4, seen: true });
        let lines = take_for_test();
        assert_eq!(lines.iter().map(|e| e.line.clone()).collect::<Vec<_>>(), [
            Line::Started(Doing::Read), Line::Unfinished, Line::Started(Doing::Replace), Line::Replaced { ms: 4, seen: true },
        ]);
        assert_eq!(lines[0].job, lines[1].job);
        assert_ne!(lines[1].job, lines[2].job);
    }

    /// An error's words can hold a path: only its number and the place it was met are written.
    #[test]
    fn an_unforeseen_failure_says_where_and_its_number() {
        take_for_test();
        let e = std::fs::read("/Users/anna/no such file").unwrap_err();
        unexpected(&e);
        let line = written(&take_for_test()[0]);
        assert!(line.contains("record.rs:") && line.contains(&e.raw_os_error().unwrap().to_string()), "{line}");
        assert!(!line.contains("anna") && !line.contains("such"), "{line}");
    }

    #[test]
    fn only_a_window_that_stopped_answering_is_frozen() {
        let s = Duration::from_secs;
        assert!(!freeze::is_frozen(s(2), s(0)));
        assert!(freeze::is_frozen(s(4), Duration::from_millis(510)));
        assert!(!freeze::is_frozen(s(3600), s(3600)), "the whole computer slept");
    }
}
