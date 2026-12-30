//! The report somebody can send about a problem: what they type, this copy of Iris, this computer,
//! and what Iris did (`record.rs`), in plain words. `text` is all of it, and the only thing that is
//! ever shown, copied or handed to GitHub, so what goes out is what was on the screen.

use crate::record::*;

/// The most the whole address may be. Measured 2026-12-27: signed out, GitHub's sign-in kept 4,000
/// characters of report and failed at 4,600; signed in, an address of 7,543 arrived whole. Windows
/// opened 8,000 whole.
pub const LONGEST: usize = 3_000;
/// The most each box may take, in the address's letters (a Hindi letter is nine of them), so that
/// a long story still leaves room for what Iris did.
pub const WHAT_FITS: usize = 1_100;
pub const EXAMPLE_FITS: usize = 420;
/// The most steps, however short they are.
const MOST_STEPS: usize = 24;

/// This copy of Iris and this computer. No names, no folders, nothing of the person's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    /// "Iris 0.17.0 on macOS 27.3".
    pub iris: String,
    pub computer: String,
    /// "GeForce RTX 3060, 12 GB, driver 566.36, in use".
    pub graphics: Option<String>,
    pub model: String,
    /// What Iris isn't allowed to do yet, when that's so.
    pub allowed: Option<String>,
    /// For whoever fixes it: the build and what it runs on.
    pub build: String,
}

/// One thing Iris did, in words, and the bit only a developer reads.
#[derive(Clone, Debug, PartialEq)]
struct Step {
    at: u64,
    says: String,
    code: Option<String>,
    app: Option<String>,
    times: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub what: String,
    pub example: String,
    pub facts: Facts,
    steps: Vec<Step>,
    now: u64,
    pub without_app: bool,
}

impl Report {
    pub fn new(facts: Facts, entries: &[Entry], now: u64) -> Report {
        Report { facts, steps: steps(entries), now, ..Default::default() }
    }

    /// The longest names real parts, apps and steps have, for a scene.
    #[cfg(feature = "tooling")]
    pub fn worst(&mut self) {
        self.facts = Facts {
            iris: "Iris 0.17.0 on Windows 11 26H2 (build 26300)".into(),
            computer: "AMD Ryzen 7 PRO 6850U with Radeon Graphics, 16 threads, 32 GB memory, 3 GB free".into(),
            graphics: Some("NVIDIA GeForce RTX 4070 Laptop GPU, 8 GB, driver 32.0.15.6636, in use; AMD Radeon Graphics, driver 31.0.21921.1000, not in use".into()),
            model: "Best quality (Iris recommends Fast), kept in a chosen folder".into(),
            allowed: Some("Iris isn't allowed to read text yet".into()),
            build: "build a1b2c3d, x86_64, vulkan".into(),
        };
        let names = ["Microsoft Visual Studio Code - Insiders", "Microsoft Teams (work or school)", "Adobe Acrobat Reader DC (64-bit)", "Slack"];
        let failed = |i: usize, app: &str| Entry { at: self.now - 400_000 + i as u64 * 90_000, job: None,
            line: Line::NotReplaced { why: ReplaceWhy::NotInFront, app: AppName::read(app), copied: i % 2 == 0 } };
        self.steps = steps(&names.iter().enumerate().map(|(i, a)| failed(i, a)).collect::<Vec<_>>()).into_iter().chain(std::mem::take(&mut self.steps)).collect();
    }

    /// As if nothing went wrong in any app, for a scene.
    #[cfg(feature = "tooling")]
    pub fn name_no_apps(&mut self) {
        self.steps.iter_mut().for_each(|s| s.app = None);
    }

    /// The apps named in it, when there are any that could be left out.
    pub fn apps(&self) -> Vec<&str> {
        self.apps_in(self.first_step())
    }

    fn apps_in(&self, from: usize) -> Vec<&str> {
        let mut apps: Vec<&str> = vec![];
        for a in self.steps[from..].iter().filter_map(|s| s.app.as_deref()) {
            if !apps.contains(&a) {
                apps.push(a);
            }
        }
        apps
    }

    /// The whole report, as shown and as sent.
    pub fn text(&self) -> String {
        self.with_steps(self.first_step())
    }

    /// The oldest step that still fits.
    fn first_step(&self) -> usize {
        let from = self.steps.len().saturating_sub(MOST_STEPS);
        (from..self.steps.len()).find(|&i| self.address(&self.with_steps(i)).len() <= LONGEST).unwrap_or(self.steps.len())
    }

    fn with_steps(&self, from: usize) -> String {
        let (what, example) = (self.what.trim(), self.example.trim());
        let mut out = vec![format!("What happened: {}", if what.is_empty() { "(not said)" } else { what })];
        if !example.is_empty() {
            out.push(format!("Example: {example}"));
        }
        out.push(self.facts.iris.clone());
        out.push(format!("Computer: {}", self.facts.computer));
        out.extend(self.facts.graphics.iter().map(|g| format!("Graphics: {g}")));
        out.push(format!("Model: {}", self.facts.model));
        out.extend(self.facts.allowed.clone());
        let apps = self.apps_in(from);
        if !self.without_app && !apps.is_empty() {
            out.push(format!("{}: {}", if apps.len() == 1 { "App" } else { "Apps" }, apps.join(", ")));
        }
        let steps = &self.steps[from..];
        if steps.is_empty() {
            out.push("What Iris did: nothing kept yet".into());
        } else {
            out.push("What Iris did, newest last:".into());
        }
        let mut codes: Vec<&str> = vec![&self.facts.build];
        for s in steps {
            let times = if s.times > 1 { format!(" (\u{d7}{})", s.times) } else { String::new() };
            out.push(format!("{}: {}{times}", before(self.now.saturating_sub(s.at)), s.says));
            if let Some(c) = s.code.as_deref().filter(|c| !codes.contains(c)) {
                codes.push(c);
            }
        }
        out.push(format!("For whoever fixes it: {}", codes.join(", ")));
        out.join("\n")
    }

    /// A new GitHub issue with exactly `text` in it, and the first of the person's own words as its
    /// title. Opening it hands the text over; the issue is made only by the person's own Submit.
    pub fn url(&self) -> String {
        self.address(&self.text())
    }

    fn address(&self, text: &str) -> String {
        format!("{}/issues/new?title={}&body={}", crate::pages::about::REPO, encoded(&self.title()), encoded(text))
    }

    fn title(&self) -> String {
        let line = self.what.trim().lines().next().unwrap_or("").trim();
        if line.is_empty() {
            return "A problem with Iris".into();
        }
        let short: String = fitting(&line.chars().take(60).collect::<String>(), 180).into();
        if short.len() < line.len() { format!("{}…", short.trim_end()) } else { short }
    }
}

pub fn encoded(s: &str) -> String {
    let mut q = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            q.push(b as char);
        } else {
            q.push_str(&format!("%{b:02X}"));
        }
    }
    q
}

/// As much of `s` as takes `most` letters of an address, cut between letters.
pub fn fitting(s: &str, most: usize) -> &str {
    use unicode_segmentation::UnicodeSegmentation;
    let mut used = 0;
    for (at, letter) in s.grapheme_indices(true) {
        used += encoded(letter).len();
        if used > most {
            return &s[..at];
        }
    }
    s
}

fn before(seconds: u64) -> String {
    match seconds {
        0..60 => "just before".into(),
        60..3_600 => format!("{} min before", seconds / 60),
        3_600..172_800 => format!("{} h before", seconds / 3_600),
        _ => format!("{} days before", seconds / 86_400),
    }
}

// MARK: - The record in words

/// The steps to tell: a job's start and its end are one, and the same thing over and over is said once.
fn steps(entries: &[Entry]) -> Vec<Step> {
    // Job numbers begin again with each start of Iris.
    let run_ends = |from: usize| entries[from + 1..].iter().position(|e| matches!(e.line, Line::Opened { .. })).map_or(entries.len(), |n| from + 1 + n);
    let mut out: Vec<Step> = vec![];
    for (i, e) in entries.iter().enumerate() {
        let (says, code) = match &e.line {
            Line::Started(doing) => {
                let over = match e.job {
                    Some(_) => entries[i + 1..run_ends(i)].iter().any(|x| x.job == e.job && !matches!(x.line, Line::Started(_))),
                    // An update goes on after this Iris has closed: the next one says how it went.
                    None => entries[i + 1..].iter().any(|x| {
                        matches!(x.line, Line::Updated | Line::UpdateFailed { step: UpdateStep::Installing, .. } | Line::Started(Doing::Update(UpdateStep::Installing)))
                    }),
                };
                // Its end tells it all.
                if over {
                    continue;
                }
                (format!("{}, no end to it", doing_words(doing)), None)
            }
            // Of no use to anyone reading a problem, one by one.
            Line::ReadDone { .. } | Line::CheckStopped { .. } | Line::HelperStarted { card_off: false } => continue,
            // Said once as it stopped answering, and once more, longer, as it answered again.
            Line::Froze { seconds, .. }
                if entries[i + 1..run_ends(i)].iter().any(|x| matches!(x.line, Line::Froze { seconds: s, .. } if x.at.saturating_sub(s as u64) <= e.at.saturating_sub(*seconds as u64) + 1)) =>
            {
                continue;
            }
            line => {
                let doing = entries[..i].iter().rev().take_while(|x| !matches!(x.line, Line::Opened { .. })).find_map(|x| match x.line {
                    Line::Started(d) if x.job == e.job && e.job.is_some() => Some(d),
                    _ => None,
                });
                words(line, doing.as_ref())
            }
        };
        let app = e.line.app().map(|a| a.as_str().to_string());
        match out.last_mut() {
            Some(last) if last.says == says && last.code == code && last.app == app => {
                last.times += 1;
                last.at = e.at;
            }
            _ => out.push(Step { at: e.at, says, code, app, times: 1 }),
        }
    }
    out
}

fn seconds(ms: u32) -> String {
    if ms < 9_950 { format!("{:.1} s", ms as f32 / 1000.0) } else { format!("{} s", (ms as f32 / 1000.0).round()) }
}

fn many(n: u32, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

fn tone_name(t: Tone) -> &'static str {
    match t {
        Tone::Fix => "Fix",
        Tone::Professional => "Professional",
        Tone::Friendly => "Friendly",
        Tone::Shorter => "Shorter",
        Tone::Clearer => "Clearer",
        Tone::Funny => "Funny",
        Tone::Own => "Own tone",
    }
}

fn doing_words(d: &Doing) -> String {
    match d {
        Doing::Check { tone, chars, lines } => {
            let lines = if *lines > 1 { format!(" in {lines} lines") } else { String::new() };
            format!("{}, {}{lines}", tone_name(*tone), many(*chars, "character"))
        }
        Doing::Load(m) => format!("loading {}", m.name()),
        Doing::Download(m) => format!("downloading {}", m.name()),
        Doing::Read => "reading the text".into(),
        Doing::Replace => "replacing the text".into(),
        Doing::MoveModel => "moving the model".into(),
        Doing::Update(step) => format!("update: {}", step_words(*step)),
    }
}

fn step_words(s: UpdateStep) -> &'static str {
    match s {
        UpdateStep::Looking => "looking for one",
        UpdateStep::Downloading => "downloading",
        UpdateStep::Checking => "checking the download",
        UpdateStep::Installing => "installing",
    }
}

fn error(n: &Option<i32>) -> Option<String> {
    n.map(|n| format!("error {n}"))
}

/// A line in plain words, and what goes with it for whoever fixes it. `doing`: what its job was.
fn words(line: &Line, doing: Option<&Doing>) -> (String, Option<String>) {
    let w = crate::words::w;
    let plain = |s: &'static str| (w(s).to_string(), None);
    let job = |rest: String| match doing {
        Some(d) => format!("{}, {rest}", doing_words(d)),
        None => rest,
    };
    match line {
        Line::Opened { version, before } => {
            let v = version.as_ref().map_or("a test copy".into(), |v| format!("Iris {}", v.as_str()));
            let how = match before {
                Before::First | Before::Closed => "",
                Before::WithTheComputer => "; last time the computer was shut down",
                Before::NotClosed => "; last time it ended without closing",
            };
            (format!("opened {v}{how}"), None)
        }
        Line::Closed => plain("closed"),
        Line::Fault { at } => ("something in Iris itself went wrong".into(), Some(at.to_string())),
        Line::Froze { seconds, during } => {
            let during = during.as_ref().map_or(String::new(), |d| format!(" ({})", doing_words(d)));
            (format!("the window stopped answering for {}{during}", many(*seconds, "second")), None)
        }
        Line::Slept { minutes } => (format!("the computer slept for {}", many(*minutes, "minute")), None),
        Line::Unexpected { at, error: e } => {
            ("something unexpected went wrong".into(), Some([Some(at.to_string()), error(e)].into_iter().flatten().collect::<Vec<_>>().join(" ")))
        }
        Line::LeftOut { lines } => (format!("{} more, too many to keep", many(*lines, "step")), None),
        Line::Started(d) => (doing_words(d), None),
        Line::Unfinished => (job("ended without saying how".into()), None),
        Line::Dropped => (job("stopped, not wanted any more".into()), None),
        Line::Setup(step) => plain(match step {
            SetupStep::Allow => "setup: at the permission",
            SetupStep::Model => "setup: at the model",
            SetupStep::TryIt => "setup: at trying it",
            SetupStep::Done => "setup: finished",
        }),
        Line::Settings { why, error: e } => (match why {
            SettingsWhy::NotRead => "the settings couldn't be read".into(),
            SettingsWhy::Damaged => "the settings were damaged, so Iris began with new ones".into(),
            SettingsWhy::SomeNotUnderstood(n) => format!("{} went back to how Iris starts", many(*n, "setting")),
            SettingsWhy::NotSaved => "the settings couldn't be saved".into(),
        }, error(e)),
        Line::Keys(why) => plain(match why {
            KeysWhy::OpenTaken => "something else has the shortcut that opens Iris",
            KeysWhy::QuickFixTaken => "something else has the Quick Fix shortcut",
            KeysWhy::NeedsAccessibility => "the shortcut can't work: Accessibility is off",
            KeysWhy::NeedsInputMonitoring => "the shortcut can't work: Input Monitoring is off",
            KeysWhy::NeedsReopening => "the shortcut can't work until Iris is reopened",
            KeysWhy::NoListener => "the shortcut can't work: listening for it didn't start",
            KeysWhy::Listening => "the shortcut works again",
        }),
        Line::LoginNotSet { error: e } => ("opening at login couldn't be changed".into(), error(e)),
        Line::MoveIn(why) => plain(match why {
            MoveInWhy::NotAllowed => "Iris couldn't move to Applications: not allowed",
            MoveInWhy::NoRoom => "Iris couldn't move to Applications: no room",
            MoveInWhy::OtherApp => "Iris couldn't move to Applications: another app has its name",
            MoveInWhy::StillOpen => "Iris couldn't move to Applications: the one there was open",
            MoveInWhy::Failed => "Iris couldn't move to Applications",
        }),
        Line::PageNotOpened { error: e } => ("a web page couldn't be opened".into(), error(e)),

        Line::HelperStarted { card_off } => {
            plain(if *card_off { "model started again without the graphics card" } else { "model's helper started" })
        }
        Line::HelperNotStarted { error: e } => ("model's helper couldn't be started".into(), error(e)),
        Line::HelperStopped { exit, at, next } => {
            let then = match next {
                Next::Again => "",
                Next::WithoutTheCard => "; next try without the graphics card",
                Next::NotAgain => "; it keeps stopping, so Iris left it stopped",
            };
            let code: Vec<String> = [exit.map(|x| format!("exit 0x{x:08X}")), at.as_ref().map(|s| s.to_string())].into_iter().flatten().collect();
            (format!("Iris's model stopped{then}"), (!code.is_empty()).then(|| code.join(" ")))
        }
        Line::HelperGarbled { bytes } => ("Iris and its model's helper didn't understand each other".into(), Some(format!("{} not read", many(*bytes, "byte")))),
        Line::ModelReady { model, ms, runs } => {
            let on = match runs {
                Runs::Card => ", on the graphics card",
                Runs::Processor => ", on the processor",
                Runs::Chip | Runs::Unknown => "",
            };
            (format!("{} ready in {}{on}", model.name(), seconds(*ms)), None)
        }
        Line::ModelFailed { model, why, number, part } => {
            let missing = part.as_ref().map_or(String::new(), |p| format!(": missing part {p}"));
            (format!("{} isn't ready: {}{missing}", model.name(), model_why(*why)), error(number))
        }
        Line::Downloaded { model, seconds } => (format!("downloaded {} in {}", model.name(), many((seconds / 60).max(1), "minute")), None),
        Line::Addon { model, what, why, number } => {
            let it = format!("{}'s extra file for Fix", model.name());
            let why = why.map_or(String::new(), |w| format!(": {}", model_why(w)));
            (match what {
                AddonWhat::Coming => format!("downloading {it}"),
                AddonWhat::Here => format!("{it} is here, for the next time {} starts", model.name()),
                AddonWhat::NotHere => format!("{it} didn't come{why}"),
                AddonWhat::Damaged => format!("{it} wasn't the right one, so it was removed"),
                AddonWhat::LeftOut => format!("{it} left out: the last start with it didn't finish"),
                AddonWhat::GivenUp => format!("{it} isn't used any more: it went wrong twice"),
                AddonWhat::Refused => format!("{it} couldn't be used{why}"),
                AddonWhat::InUse => format!("{it} is in use"),
            }, error(number))
        }
        Line::Card(what) => (match what {
            CardWhat::LeftAlone { days, times } => format!("the graphics card is left alone for {}: it went wrong {}", many(*days, "day"), many(*times, "time")),
            CardWhat::AnotherTry => "the graphics card gets another try".into(),
            CardWhat::DidNotFinish => "the last start on the graphics card didn't finish; using it again".into(),
        }, None),
        Line::ModelPlace(end) => plain(match end {
            MoveEnd::Moved => "moved the model to another folder",
            MoveEnd::Unconfirmed => "moved the model, but it isn't found there yet",
            MoveEnd::Stopped => "moving the model was stopped",
            MoveEnd::DriveGone => "moving the model failed: the drive went away",
            MoveEnd::DriveFull => "moving the model failed: the drive is full",
            MoveEnd::CantHold => "moving the model failed: that drive can't hold it",
            MoveEnd::NotAllowed => "moving the model failed: not allowed to save there",
            MoveEnd::NotThere => "moving the model failed: the folder couldn't be opened",
            MoveEnd::SyncedOnline => "moving the model failed: that folder syncs online",
            MoveEnd::NoLetter => "moving the model failed: a shared folder with no drive letter",
            MoveEnd::NotTaken => "moving the model failed: Iris couldn't let go of it",
            MoveEnd::Failed => "moving the model failed",
        }),

        Line::CheckDone { first_ms, ms, chars, lines, list_lost, text_lost } => {
            let first = first_ms.map_or(String::new(), |f| format!("first words {}, ", seconds(f)));
            let lost = match doing {
                Some(Doing::Check { lines: before, .. }) if lines < before => format!(", {} out", many(*lines, "line")),
                _ => String::new(),
            };
            let list = if *list_lost { ", a list left out" } else if *text_lost { ", part of the text left out" } else { "" };
            (job(format!("{first}done {}, {} out{lost}{list}", seconds(*ms), chars)), None)
        }
        Line::CheckFailed { why, number, ms } => (job(format!("{} ({})", check_why(*why), seconds(*ms))), error(number)),
        Line::CheckStopped { ms } => (job(format!("stopped after {}", seconds(*ms))), None),

        Line::ReadDone { ms, by_copying } => (format!("read the text in {}{}", seconds(*ms), if *by_copying { ", by copying" } else { "" }), None),
        Line::ReadFailed { why, ms, app: _ } => (format!("{} ({})", read_why(*why), seconds(*ms)), None),
        Line::LeftAlone { why, app: _ } => plain(match why {
            LeftWhy::OtherWindow => "Quick Fix pasted nothing: another window was in front",
            LeftWhy::OtherBox => "Quick Fix pasted nothing: another text box was in use",
            LeftWhy::NoAnswer => "Quick Fix pasted nothing: the app didn't say what the box holds",
            LeftWhy::Changed => "Quick Fix pasted nothing: the text had changed",
            LeftWhy::TooLate => "Quick Fix didn't paste by itself: it took over 4 seconds and the box couldn't be checked",
            LeftWhy::WentOn => "Quick Fix pasted nothing: a key or a click came before its answer",
            LeftWhy::NotWatched => "Quick Fix pasted nothing: watching for typing didn't start",
        }),
        Line::Replaced { ms, seen } => (format!("replaced the text in {}{}", seconds(*ms), if *seen { ", and saw it change" } else { "" }), None),
        Line::NotReplaced { why, app: _, copied } => {
            let why = match why {
                ReplaceWhy::KeptOut => w("this Mac keeps Iris out of the app"),
                ReplaceWhy::ClipboardHeld => "another app held the clipboard",
                ReplaceWhy::NotInFront => "the app didn't come back to the front",
                ReplaceWhy::MenuOpen => "a menu was open",
                ReplaceWhy::LostFocus => "the app stopped taking keys",
                ReplaceWhy::NotSelected => "the old text couldn't all be selected",
                ReplaceWhy::NotAllShown => "the app held more text than it showed",
                ReplaceWhy::ListNumbers => "the app would have numbered a list anew",
                ReplaceWhy::Changed => "the text had changed since",
                ReplaceWhy::NoLongerSelected => "the text wasn't selected any more",
                ReplaceWhy::LateCopy => "the app's own copy came late",
                ReplaceWhy::Untouched => "the box didn't change",
                ReplaceWhy::OtherBox => "another box had the keyboard",
                ReplaceWhy::BoxRefused => "the box didn't take it",
            };
            (format!("couldn't replace the text: {why}; the answer {}", if *copied { "was copied instead" } else { "wasn't copied either" }), None)
        }
        Line::NotCopied => plain("couldn't copy: another app held the clipboard"),

        Line::UpdateDownloaded { tries } => (format!("update downloaded in {}", if *tries == 1 { "1 try".into() } else { format!("{tries} tries") }), None),
        Line::UpdateTry { number, answer, tries } => {
            let code: Vec<String> = [error(number), answer.map(|a| format!("answer {a}"))].into_iter().flatten().collect();
            (format!("update: download broke off, try {tries}"), (!code.is_empty()).then(|| format!("download {}", code.join(" "))))
        }
        Line::UpdateFailed { to, step, why, number, free_gb } => {
            let to = to.as_ref().map_or(String::new(), |v| format!(" to {v}"));
            let free = free_gb.map_or(String::new(), |g| format!(", {g} GB free"));
            let why = match why {
                UpdateWhy::NoDownload => "the download didn't come",
                UpdateWhy::NoRoom => "no room",
                UpdateWhy::NoFolder => "couldn't make its folder",
                UpdateWhy::NotWhole => "the download wasn't whole",
                UpdateWhy::NotSigned => "the download wasn't signed as Iris",
                UpdateWhy::NotNewer => "it wasn't newer",
                UpdateWhy::NeedsNewerSystem => "it needs a newer system",
                UpdateWhy::AsAdministrator => "Iris runs as administrator",
                UpdateWhy::NotInApplications => "Iris isn't in Applications",
                UpdateWhy::HelperBlocked => "the installer was kept from starting",
                UpdateWhy::HelperSlow => "the installer didn't start in time",
                UpdateWhy::Busy => "Iris was still busy",
                UpdateWhy::HelperNotReady => "the installer couldn't be got ready",
                UpdateWhy::StillOpen => "Iris hadn't finished closing",
                UpdateWhy::NotSwapped => "the old Iris couldn't be changed for the new one",
                UpdateWhy::Installer => "the installer gave up",
                UpdateWhy::Unfinished => "it never finished",
            };
            (format!("update{to}, {}: {why}{free}", step_words(*step)), error(number))
        }
        Line::Updated => plain("updated"),
    }
}

fn read_why(why: ReadWhy) -> String {
    let w = crate::words::w;
    match why {
        ReadWhy::NotAllowed => "couldn't read: Accessibility is off".into(),
        ReadWhy::NotInThisApp => w("couldn't read: this Mac hasn't let Iris into the app").into(),
        ReadWhy::BeingAsked => w("couldn't read: this Mac was asking about the app").into(),
        ReadWhy::Password => "read nothing: a password box".into(),
        ReadWhy::TurnedOff => "read nothing: Iris is turned off in that app".into(),
        ReadWhy::Nothing(n) => format!("nothing to read: {}", match n {
            Nothing::NoApp => "no app in front",
            Nothing::OtherApp => "the text box belongs to another app",
            Nothing::Terminal => "a terminal with nothing selected",
            Nothing::MaybeTerminal => "it may be a terminal, so Iris didn't copy",
            Nothing::NoText => "the app shows no text, and Iris didn't copy there",
            Nothing::ClipboardHeld => "another app held the clipboard",
            Nothing::NothingCopied => "the app shows no text, and copying brought none",
            Nothing::WholeLine => "nothing was selected",
            Nothing::MenuOpen => "a menu was open",
        }),
    }
}

fn model_why(why: ModelWhy) -> &'static str {
    match why {
        ModelWhy::NoRoom => "no room for it",
        ModelWhy::Away => "its drive isn't connected",
        ModelWhy::CantHold => "that drive can't hold it",
        ModelWhy::NoAccess => "not allowed to save there",
        ModelWhy::Offline => "no internet",
        ModelWhy::NotDownloaded => "not downloaded",
        ModelWhy::BadDownload => "the download wasn't whole",
        ModelWhy::Busy => "already being downloaded",
        ModelWhy::Download => "the download broke off",
        ModelWhy::NoEngine => "what runs it didn't start",
        ModelWhy::LoadFailed => "its file didn't load",
        ModelWhy::Engine => "it stopped working",
        ModelWhy::HelperStopped => "its helper stopped meanwhile",
        ModelWhy::KeepsStopping => "it keeps stopping",
        ModelWhy::Unknown => "something else",
    }
}

fn check_why(why: CheckWhy) -> String {
    match why {
        CheckWhy::Empty => "the text was empty".into(),
        CheckWhy::TooLong => "the text was too long".into(),
        CheckWhy::LostNames => "the answer dropped a name or a link".into(),
        CheckWhy::Incomplete => "the answer wasn't whole".into(),
        CheckWhy::EmptyAnswer => "the answer was empty".into(),
        CheckWhy::TimedOut => "ran out of time".into(),
        CheckWhy::OffTask => "the answer was about something else".into(),
        CheckWhy::Moving => "the model was being moved".into(),
        CheckWhy::HelperStopped => "Iris's model stopped".into(),
        CheckWhy::DriveAway => "the model's drive went away".into(),
        CheckWhy::Model(why) => format!("the model wasn't ready: {}", model_why(why)),
        CheckWhy::Engine => "the model failed while writing".into(),
        CheckWhy::Unknown => "failed".into(),
    }
}

// MARK: - Examples

/// A made-up afternoon with a graphics card that stops the model, for scenes and stand-ins.
#[cfg(any(test, feature = "tooling"))]
pub fn sample() -> Report {
    let now = 1_800_000_000;
    let friendly = Doing::Check { tone: Tone::Friendly, chars: 180, lines: 2 };
    let stop = |next| Line::HelperStopped { exit: Some(0xC000_0409), at: Spot::new("llama-sampler.cpp", 1187), next };
    let e = |ago: u64, job: Option<u32>, line| Entry { at: now - ago, job, line };
    let model = Model::of("best");
    let entries = [
        e(190, None, Line::Opened { version: Version::read("0.17.0"), before: Before::Closed }),
        e(182, None, Line::ModelReady { model, ms: 9_000, runs: Runs::Card }),
        e(170, Some(1), Line::Started(Doing::Check { tone: Tone::Fix, chars: 180, lines: 2 })),
        e(168, Some(1), Line::CheckDone { first_ms: Some(400), ms: 1_400, chars: 176, lines: 2, list_lost: false, text_lost: false }),
        e(160, Some(2), Line::Started(friendly)),
        e(159, Some(2), Line::CheckFailed { why: CheckWhy::HelperStopped, number: None, ms: 600 }),
        e(159, None, stop(Next::Again)),
        e(120, None, Line::ReadFailed { why: ReadWhy::Nothing(Nothing::NothingCopied), ms: 420, app: AppName::read("Teams") }),
        e(90, Some(3), Line::Started(friendly)),
        e(89, Some(3), Line::CheckFailed { why: CheckWhy::HelperStopped, number: None, ms: 500 }),
        e(89, None, stop(Next::WithoutTheCard)),
        e(80, None, Line::HelperStarted { card_off: true }),
    ];
    let mac = crate::keys::is_mac();
    let facts = Facts {
        iris: if mac { "Iris 0.17.0 on macOS 27.3" } else { "Iris 0.17.0 on Windows 11 24H2" }.into(),
        computer: if mac { "Apple M5, 10 cores, 16 GB memory, 6 GB free" } else { "Intel Core i5-12400, 12 threads, 16 GB memory, 6 GB free" }.into(),
        graphics: (!mac).then(|| "NVIDIA GeForce RTX 3060, 12 GB, driver 32.0.15.6636, in use".into()),
        model: if mac { "Best quality (what Iris recommends), kept in the usual place" } else { "Best quality (Iris recommends Fast), kept in the usual place" }.into(),
        allowed: None,
        build: if mac { "build a1b2c3d, arm64, mlx" } else { "build a1b2c3d, x86_64, vulkan" }.into(),
    };
    Report { what: "Friendly never answers.".into(), ..Report::new(facts, &entries, now) }
}

/// One of every kind of line, with each reason there is, for tests that look at them all.
#[cfg(test)]
pub fn every_line() -> Vec<Line> {
    let (m, app, v) = (Model::of("fast"), AppName::read("Notes"), Version::read("0.17.0"));
    let mut all = vec![
        Line::Closed,
        Line::Fault { at: Spot::new("panel.rs", 12).unwrap() },
        Line::Froze { seconds: 5, during: Some(Doing::Replace) },
        Line::Froze { seconds: 5, during: None },
        Line::Slept { minutes: 40 },
        Line::Unexpected { at: Spot::new("flow.rs", 273).unwrap(), error: Some(5) },
        Line::LeftOut { lines: 380 },
        Line::Unfinished,
        Line::Dropped,
        Line::LoginNotSet { error: Some(22) },
        Line::PageNotOpened { error: Some(2) },
        Line::HelperStarted { card_off: false },
        Line::HelperStarted { card_off: true },
        Line::HelperNotStarted { error: Some(2) },
        Line::HelperGarbled { bytes: 80 },
        Line::Downloaded { model: m, seconds: 400 },
        Line::CheckDone { first_ms: Some(300), ms: 1200, chars: 90, lines: 3, list_lost: true, text_lost: false },
        Line::CheckDone { first_ms: Some(300), ms: 1200, chars: 900, lines: 3, list_lost: false, text_lost: true },
        Line::CheckStopped { ms: 90 },
        Line::ReadDone { ms: 12, by_copying: true },
        Line::Replaced { ms: 60, seen: true },
        Line::NotCopied,
        Line::UpdateDownloaded { tries: 2 },
        Line::UpdateTry { number: Some(28), answer: Some(503), tries: 3 },
        Line::Updated,
    ];
    all.extend([Before::First, Before::Closed, Before::WithTheComputer, Before::NotClosed].map(|before| Line::Opened { version: v.clone(), before }));
    all.extend([
        Doing::Check { tone: Tone::Own, chars: 900, lines: 9 }, Doing::Load(m), Doing::Download(m), Doing::Read, Doing::Replace, Doing::MoveModel,
        Doing::Update(UpdateStep::Looking),
    ].map(Line::Started));
    all.extend([SetupStep::Allow, SetupStep::Model, SetupStep::TryIt, SetupStep::Done].map(Line::Setup));
    all.extend([SettingsWhy::NotRead, SettingsWhy::Damaged, SettingsWhy::SomeNotUnderstood(2), SettingsWhy::NotSaved].map(|why| Line::Settings { why, error: Some(13) }));
    all.extend([KeysWhy::OpenTaken, KeysWhy::QuickFixTaken, KeysWhy::NeedsAccessibility, KeysWhy::NeedsInputMonitoring, KeysWhy::NeedsReopening, KeysWhy::NoListener, KeysWhy::Listening].map(Line::Keys));
    all.extend([MoveInWhy::NotAllowed, MoveInWhy::NoRoom, MoveInWhy::OtherApp, MoveInWhy::StillOpen, MoveInWhy::Failed].map(Line::MoveIn));
    all.extend([Next::Again, Next::WithoutTheCard, Next::NotAgain].map(|next| Line::HelperStopped { exit: Some(0xC000_0409), at: Spot::new("llama-sampler.cpp", 1187), next }));
    all.extend([Runs::Chip, Runs::Card, Runs::Processor, Runs::Unknown].map(|runs| Line::ModelReady { model: m, ms: 9000, runs }));
    let model_whys = [ModelWhy::NoRoom, ModelWhy::Away, ModelWhy::CantHold, ModelWhy::NoAccess, ModelWhy::Offline, ModelWhy::NotDownloaded, ModelWhy::BadDownload,
        ModelWhy::Busy, ModelWhy::Download, ModelWhy::NoEngine, ModelWhy::LoadFailed, ModelWhy::Engine, ModelWhy::HelperStopped, ModelWhy::KeepsStopping, ModelWhy::Unknown];
    all.extend(model_whys.map(|why| Line::ModelFailed { model: m, why, number: Some(-3), part: Part::read("language_model.model.tailGateIdx") }));
    all.extend([AddonWhat::Coming, AddonWhat::Here, AddonWhat::NotHere, AddonWhat::Damaged, AddonWhat::LeftOut, AddonWhat::GivenUp, AddonWhat::Refused, AddonWhat::InUse]
        .map(|what| Line::Addon { model: m, what, why: Some(ModelWhy::Offline), number: Some(6) }));
    all.extend([CardWhat::LeftAlone { days: 7, times: 2 }, CardWhat::AnotherTry, CardWhat::DidNotFinish].map(Line::Card));
    all.extend([MoveEnd::Moved, MoveEnd::Unconfirmed, MoveEnd::Stopped, MoveEnd::DriveGone, MoveEnd::DriveFull, MoveEnd::CantHold, MoveEnd::NotAllowed, MoveEnd::NotThere,
        MoveEnd::NotTaken, MoveEnd::Failed, MoveEnd::SyncedOnline, MoveEnd::NoLetter].map(Line::ModelPlace));
    let mut check_whys = vec![CheckWhy::Empty, CheckWhy::TooLong, CheckWhy::LostNames, CheckWhy::Incomplete, CheckWhy::EmptyAnswer, CheckWhy::TimedOut, CheckWhy::OffTask,
        CheckWhy::Moving, CheckWhy::HelperStopped, CheckWhy::DriveAway, CheckWhy::Engine, CheckWhy::Unknown];
    check_whys.extend(model_whys.map(CheckWhy::Model));
    all.extend(check_whys.into_iter().map(|why| Line::CheckFailed { why, number: Some(-1), ms: 700 }));
    let nothings = [Nothing::NoApp, Nothing::OtherApp, Nothing::Terminal, Nothing::MaybeTerminal, Nothing::NoText, Nothing::NothingCopied, Nothing::ClipboardHeld, Nothing::WholeLine, Nothing::MenuOpen];
    let mut reads = vec![ReadWhy::NotAllowed, ReadWhy::NotInThisApp, ReadWhy::BeingAsked, ReadWhy::Password, ReadWhy::TurnedOff];
    reads.extend(nothings.map(ReadWhy::Nothing));
    all.extend(reads.into_iter().map(|why| Line::ReadFailed { why, ms: 400, app: app.clone() }));
    all.extend([LeftWhy::OtherWindow, LeftWhy::OtherBox, LeftWhy::NoAnswer, LeftWhy::Changed, LeftWhy::TooLate, LeftWhy::WentOn, LeftWhy::NotWatched].map(|why| Line::LeftAlone { why, app: app.clone() }));
    all.extend([ReplaceWhy::KeptOut, ReplaceWhy::ClipboardHeld, ReplaceWhy::NotInFront, ReplaceWhy::MenuOpen, ReplaceWhy::LostFocus, ReplaceWhy::LateCopy, ReplaceWhy::Untouched,
        ReplaceWhy::OtherBox, ReplaceWhy::NotSelected, ReplaceWhy::NotAllShown, ReplaceWhy::ListNumbers, ReplaceWhy::Changed, ReplaceWhy::NoLongerSelected, ReplaceWhy::BoxRefused].map(|why| Line::NotReplaced { why, app: app.clone(), copied: true }));
    all.extend([UpdateWhy::NoDownload, UpdateWhy::NoRoom, UpdateWhy::NoFolder, UpdateWhy::NotWhole, UpdateWhy::NotSigned, UpdateWhy::NotNewer, UpdateWhy::NeedsNewerSystem,
        UpdateWhy::AsAdministrator, UpdateWhy::NotInApplications, UpdateWhy::HelperBlocked, UpdateWhy::HelperNotReady, UpdateWhy::StillOpen, UpdateWhy::NotSwapped,
        UpdateWhy::Installer, UpdateWhy::Unfinished, UpdateWhy::HelperSlow, UpdateWhy::Busy].map(|why| Line::UpdateFailed { to: v.clone(), step: UpdateStep::Installing, why, number: Some(5), free_gb: Some(41) }));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decoded(q: &str) -> String {
        let (b, mut out, mut i) = (q.as_bytes(), vec![], 0);
        while i < b.len() {
            if b[i] == b'%' {
                out.push(u8::from_str_radix(&q[i + 1..i + 3], 16).unwrap());
                i += 3;
            } else {
                out.push(b[i]);
                i += 1;
            }
        }
        String::from_utf8(out).unwrap()
    }

    fn entry(at: u64, job: Option<u32>, line: Line) -> Entry {
        Entry { at, job, line }
    }

    #[test]
    fn github_gets_exactly_what_is_shown() {
        for r in [sample(), Report { what: "नमस्ते & <b>\"x\"</b> 100% #1".into(), example: "a+b = c?".into(), ..sample() }] {
            let url = r.url();
            let body = url.split_once("&body=").unwrap().1;
            assert_eq!(decoded(body), r.text());
            assert!(url.starts_with("https://github.com/imaxisXD/iris/issues/new?title="));
            assert!(r.what.starts_with(&decoded(url.split_once("title=").unwrap().1.split_once('&').unwrap().0)), "{url}");
        }
    }

    #[test]
    fn it_always_fits_and_the_oldest_steps_go_first() {
        let long = |s: &str| s.repeat(3000);
        for (what, example) in [(long("a"), long("b")), (long("न"), long("ह")), (long("\n"), long("👩‍👩‍👧‍👦")), (String::new(), String::new())] {
            let entries: Vec<Entry> = (0..400).map(|i| entry(1_000_000 + i * 60, None, if i % 2 == 0 { Line::NotCopied } else { Line::ReadFailed { why: ReadWhy::Password, ms: i as u32 * 100, app: None } })).collect();
            let r = Report {
                what: fitting(&what, WHAT_FITS).into(),
                example: fitting(&example, EXAMPLE_FITS).into(),
                ..Report::new(sample().facts, &entries, 1_000_000 + 400 * 60)
            };
            assert!(r.url().len() <= LONGEST, "{}", r.url().len());
            let text = r.text();
            assert!(text.contains("1 min before: read nothing"), "the newest is there: {text}");
            assert!(!text.contains("days before"));
        }
    }

    #[test]
    fn a_letter_is_never_cut_in_two() {
        assert_eq!(fitting("aन", 8), "a");
        assert_eq!(fitting("aन", 10), "aन");
        assert_eq!(fitting("👩‍👩‍👧‍👦", 60), "");
    }

    #[test]
    fn leaving_the_app_out_takes_its_name_out() {
        let mut r = sample();
        assert_eq!(r.apps(), ["Teams"]);
        assert!(r.text().contains("\nApp: Teams\n"));
        r.without_app = true;
        assert!(!r.text().contains("Teams") && !r.url().contains("Teams"));
        assert!(r.text().contains("nothing to read"));
    }

    #[test]
    fn a_job_is_told_once_with_its_end_or_without_one() {
        let fix = Doing::Check { tone: Tone::Fix, chars: 40, lines: 1 };
        let open = || Line::Opened { version: None, before: Before::NotClosed };
        let r = Report::new(Facts::default(), &[
            entry(100, None, open()),
            entry(101, Some(1), Line::Started(fix)),
            // Iris ended there. The next one's first job has the same number.
            entry(200, None, open()),
            entry(201, Some(1), Line::Started(Doing::Load(Model::of("fast")))),
            entry(210, Some(1), Line::ModelReady { model: Model::of("fast"), ms: 9000, runs: Runs::Processor }),
        ], 220);
        let text = r.text();
        assert_eq!(text.matches("Fix, 40 characters, no end to it").count(), 1, "{text}");
        assert!(text.contains("Fast ready in 9.0 s, on the processor") && !text.contains("loading Fast"), "{text}");
    }

    #[test]
    fn an_update_that_never_said_how_it_went_shows() {
        let installing = |at| entry(at, None, Line::Started(Doing::Update(UpdateStep::Installing)));
        let open = |at| entry(at, None, Line::Opened { version: None, before: Before::Closed });
        let text = |lines: &[Entry]| Report::new(Facts::default(), lines, 300).text();
        let silent = text(&[installing(100), entry(101, None, Line::Closed), open(120), entry(130, None, Line::NotCopied)]);
        assert!(silent.contains("update: installing, no end to it"), "{silent}");
        for end in [Line::Updated, Line::UpdateFailed { to: None, step: UpdateStep::Installing, why: UpdateWhy::StillOpen, number: None, free_gb: None }] {
            let told = text(&[installing(100), entry(101, None, Line::Closed), open(120), entry(121, None, end)]);
            assert!(!told.contains("no end to it"), "{told}");
        }
        assert_eq!(text(&[installing(100), installing(110)]).matches("no end to it").count(), 1);
    }

    #[test]
    fn one_freeze_is_told_once() {
        let froze = |at, seconds| entry(at, None, Line::Froze { seconds, during: Some(Doing::Replace) });
        let text = |lines: &[Entry]| Report::new(Facts::default(), lines, 300).text();
        let one = text(&[froze(103, 3), froze(112, 12)]);
        assert_eq!(one.matches("stopped answering").count(), 1, "{one}");
        assert!(one.contains("for 12 seconds"), "{one}");
        assert_eq!(text(&[froze(103, 3), froze(112, 12), froze(150, 3)]).matches("stopped answering").count(), 2);
    }

    #[test]
    fn the_same_thing_over_and_over_is_said_once() {
        let r = Report::new(Facts::default(), &(0..40).map(|i| entry(i, None, Line::NotCopied)).collect::<Vec<_>>(), 60);
        assert!(r.text().contains("couldn't copy: another app held the clipboard (\u{d7}40)"), "{}", r.text());
    }

    /// Every line has words, and none has a word of ours that means nothing to anyone else.
    #[test]
    fn every_line_reads_as_plain_words() {
        for line in every_line() {
            let (says, _) = words(&line, None);
            assert!(!says.is_empty() && !says.contains("  "), "{line:?}: {says}");
            for code_word in ["None", "Some(", "_", "Err", "toast", "slip", "excluded", "idle", "engine"] {
                assert!(!says.replace("missing part language_model", "").contains(code_word), "{line:?}: {says}");
            }
        }
    }

    #[test]
    fn nothing_typed_still_makes_a_report() {
        let r = Report { what: " \n ".into(), ..sample() };
        assert!(r.text().starts_with("What happened: (not said)\nIris 0.17.0"));
        assert!(r.url().contains("title=A%20problem%20with%20Iris&"));
    }

    /// Somebody's text, names, folders and addresses, pushed in at every way into the record: what the
    /// helper says, what the system says, what a file says. None of it comes out, on disk or in a report.
    #[test]
    fn nobodys_words_get_in_by_any_way() {
        use crate::brain::{Engine, Event, Mode, ModelFailure, Problem};
        use crate::record::{Part, take_for_test, unexpected};
        const PRIVATE: [&str; 9] = [
            "hey Priya, the Zanzibar deal is off",
            "Zanzibar budget 2026.xlsx - Excel",
            "/Users/zanzibar/Documents/contract.pdf",
            "C:\\Users\\zanzibar\\contract.rs",
            "zanzibar@example.com",
            "https://zanzibar.example.com/?q=salary",
            "\"zanzibar\": \"line one\\nline two\"",
            "ज़ंज़ीबार का सौदा zanzibar",
            "zanzibar",
        ];
        take_for_test();
        let mut out = vec![];
        for (i, s) in PRIVATE.iter().enumerate() {
            let id = 9_000 + i as i64;
            let text = || s.to_string();
            let mode = Mode { id: text(), label: text(), instruction: text() };
            let problem = Problem { note: text().into(), lead: text().into(), detail: text().into(), can_retry: false, circled: false, check_failed: true, why: CheckWhy::from_code(s), number: Some(1) };
            crate::brain_record::began(id, s, &mode);
            crate::brain_record::heard(id, &Event::Partial(text()));
            crate::brain_record::heard(id, &Event::Failed(problem.clone()));
            crate::brain_record::began(id, s, &mode);
            crate::brain_record::heard(id, &Event::Finished(crate::model::Answer::with(false, text(), vec![], None, false, vec![]), 1));
            crate::brain_record::began(id, s, &mode);
            crate::brain_record::heard(id, &Event::Stopped(problem));
            // The helper's states, with its own words for what failed.
            let failure = ModelFailure { kind: text(), sentence: text(), drive: text(), why: ModelWhy::from_code(s), part: Part::read(s), ..Default::default() };
            let states = [Engine::Idle, Engine::Downloading { model: text(), fraction: 0.5 }, Engine::Loading(text()), Engine::Ready(text()), Engine::Failed { model: text(), failure }];
            for two in states.windows(2) {
                crate::brain_record::model(&two[0], &two[1], s);
            }
            // The system's own words for an error hold paths; an update's hold what a server said.
            unexpected(&std::io::Error::other(text()));
            crate::record::say(crate::update_install::Halt::new(UpdateWhy::NoDownload, text()).line(s, UpdateStep::Downloading));
            // A source file's name can come from a crash; its folders never do.
            assert_eq!(Spot::new(s, 3).map(|at| at.to_string()).filter(|at| at.contains("zanzibar")), None);
            // A window's title, a document or an address where an app's name should be.
            if *s != "zanzibar" && !s.starts_with("hey") && !s.contains(".xlsx") && !s.contains("ज़") {
                assert_eq!(AppName::read(s), None, "{s}");
            }
            // Written into the file by hand, or left by a damaged disk, wherever a name could go.
            let q = serde_json::to_string(s).unwrap();
            let file = [
                text(),
                q.clone(),
                format!("{{\"at\":1,\"line\":{q}}}"),
                format!("{{\"at\":1,\"line\":\"Closed\",\"note\":{q}}}"),
                format!("{{\"at\":1,\"line\":{{\"Fault\":{{\"at\":{q}}}}}}}"),
                format!("{{\"at\":1,\"line\":{{\"Opened\":{{\"version\":{q},\"before\":\"Closed\"}}}}}}"),
                format!("{{\"at\":1,\"line\":{{\"ModelFailed\":{{\"model\":{q},\"why\":\"Away\",\"number\":null,\"part\":null}}}}}}"),
                format!("{{\"at\":1,\"line\":{{\"ModelFailed\":{{\"model\":\"fast\",\"why\":\"Away\",\"number\":null,\"part\":{q}}}}}}}"),
            ].join("\n");
            out.extend(crate::record::read_lines(&file));
        }
        out.extend(take_for_test());
        assert!(out.len() > 100, "{}", out.len());
        let report = Report::new(sample().facts, &out, 1_800_000_000);
        for kept in [serde_json::to_string(&out).unwrap(), report.text(), report.url(), decoded(report.url().split_once("&body=").unwrap().1)] {
            let low = kept.to_lowercase();
            for bit in ["zanz", "priya", "salary", "xlsx", "contract", "example.com", "users", "ज़"] {
                assert!(!low.contains(bit), "{bit} in {kept}");
            }
        }
    }
}
