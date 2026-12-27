//! Check for Updates (`Updater`, `UpdateCheck` in the Swift app). Iris is built from a git
//! checkout on each Mac, so an update means pulling from GitHub and rebuilding; a commit made in
//! the checkout counts too, until this copy is rebuilt with it. scripts/build-app.sh records the
//! checkout's path in Info.plist (`IrisSourcePath`) with the commit it was built from. A copy
//! downloaded as a release (`IrisChannel` = release) asks GitHub's latest release instead, and
//! installs it itself, as Zed's updater does: it downloads the release's Iris.zip, checks it's
//! Iris, that version, signed by whoever signed this copy, then quits while a small script puts
//! it in this copy's place and opens it (`install_release`). Nobody needs Rust or Xcode.
//!
//! One check at a time, for everyone who shows it (the slip's Updates page, Settings › Updates):
//! `start` looks, `phase` says where it stands, and `State` (a global entity) tells them when it
//! changes. Under test it never asks GitHub: the answer is `IRIS_UPDATE_ANSWER` (up-to-date,
//! behind, release, failed, no-checkout, no-remote; up-to-date when unset), as the Swift app's
//! check on the test display is always up to date.

use crate::record::{UpdateStep, UpdateWhy};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use gpui::*;

use crate::textbridge::under_test;

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    UpToDate,
    /// How many commits this copy is missing, and their subjects (newest first, at most 5).
    Behind(usize, Vec<String>),
    NoCheckout,
    /// A downloaded copy: a newer release (its tag), its page, and its downloadable package URL
    /// when this copy can install it itself (none: download it from the page).
    NewRelease(String, String, Option<String>),
    /// A required / unsafe release: tag, page, downloadable package URL, and plain-English reason.
    RequiredRelease(String, String, Option<String>, String),
    /// Current version has been recalled and no fix is ready yet for this OS/platform.
    Recalled(String),
    NoRemote,
    Failed(String),
}

impl Status {
    /// Converts a signed policy `Verdict` into a `Status` for Settings › Updates and the slip.
    pub fn from_verdict(verdict: &crate::update_policy::Verdict) -> Option<Status> {
        use crate::update_policy::{self, Verdict};
        match verdict {
            Verdict::UpToDate => Some(Status::UpToDate),
            Verdict::Available { target, .. } | Verdict::Recommended { target, .. } => {
                let can_install = crate::update_install::can_self_update();
                let local_base = crate::update_feed::local_asset_base();
                let platform = update_policy::current_platform();
                let page = update_policy::release_page_url(target);
                let url = can_install
                    .then(|| update_policy::download_url(target, platform, local_base.as_deref()))
                    .flatten();
                Some(Status::NewRelease(target.tag(), page, url))
            }
            Verdict::Required { target, why, .. } | Verdict::Unsafe { target, why, .. } => {
                let can_install = crate::update_install::can_self_update();
                let local_base = crate::update_feed::local_asset_base();
                let platform = update_policy::current_platform();
                let page = update_policy::release_page_url(target);
                let url = can_install
                    .then(|| update_policy::download_url(target, platform, local_base.as_deref()))
                    .flatten();
                Some(Status::RequiredRelease(target.tag(), page, url, why.clone()))
            }
            Verdict::Recalled { why, .. } => Some(Status::Recalled(why.clone())),
            Verdict::Unknown => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Idle,
    Looking(Instant),
    Answered(Status, Instant),
    /// Update & reopen: a new Iris building since then.
    Updating(Instant),
}

/// Where the check stands, for anything that wants to watch it.
pub struct State {
    pub phase: Phase,
    /// The answer came from the list of releases Iris reads by itself (the signed feed), not from a
    /// checkout or a test's stand-in for GitHub.
    from_feed: bool,
}

struct Handle(Entity<State>);
impl Global for Handle {}

/// The check's state (made the first time it's asked for).
pub fn state(cx: &mut App) -> Entity<State> {
    if let Some(h) = cx.try_global::<Handle>() {
        return h.0.clone();
    }
    let e = cx.new(|_| State { phase: Phase::Idle, from_feed: false });
    cx.set_global(Handle(e.clone()));
    e
}

pub fn phase(cx: &App) -> Phase {
    cx.try_global::<Handle>().map_or(Phase::Idle, |h| h.0.read(cx).phase.clone())
}

/// The new Iris the Updates pages are about: the one the last check found, or a quiet look since.
pub fn on_offer(cx: &App) -> Option<crate::update_policy::SemVer> {
    let checked = match phase(cx) {
        Phase::Answered(Status::NewRelease(tag, ..) | Status::RequiredRelease(tag, ..), _) => crate::update_policy::SemVer::parse(&tag),
        _ => None,
    };
    checked.or_else(|| crate::update_watch::verdict(cx).target().cloned())
}

/// Whether a check's answer has been overtaken: a quiet look has since found an Iris it doesn't name,
/// that the one it names is urgent, that this copy has a known fault, or that what it named has been
/// taken back. Only the list that named a release can take it back (`from_feed`).
fn is_overtaken(answer: &Status, found: &crate::update_policy::Verdict, from_feed: bool) -> bool {
    use crate::update_policy::Verdict;
    match found {
        Verdict::Unknown => false,
        Verdict::UpToDate => from_feed && matches!(answer, Status::NewRelease(..) | Status::RequiredRelease(..) | Status::Recalled(_)),
        _ => {
            !matches!(answer, Status::Behind(..) | Status::NoCheckout | Status::NoRemote)
                && Status::from_verdict(found).is_some_and(|now| now != *answer)
        }
    }
}

/// "Your Iris is the latest", it said for as long as Iris ran after a check, whatever came out since.
/// With that answer gone, the pages show what's been found. A release being installed keeps its answer
/// (if that fails, the pages still have its buttons) until it's called off.
pub fn forget_an_older_answer(cx: &mut App) {
    let found = crate::update_watch::verdict(cx);
    let st = state(cx);
    let from_feed = st.read(cx).from_feed && !crate::update_install::phase(cx).is_user_visible_progress();
    if matches!(phase(cx), Phase::Answered(answer, _) if is_overtaken(&answer, &found, from_feed)) {
        st.update(cx, |s, cx| {
            s.phase = Phase::Idle;
            cx.notify();
        });
    }
}

// MARK: - This copy

#[cfg(target_os = "macos")]
fn info(key: &str) -> Option<String> {
    use std::collections::HashMap;
    use std::sync::OnceLock;
    static PLIST: OnceLock<HashMap<String, String>> = OnceLock::new();
    let map = PLIST.get_or_init(|| {
        use objc2::rc::autoreleasepool;
        use objc2_foundation::{NSBundle, NSString};
        let mut out = HashMap::new();
        autoreleasepool(|_| {
            let Some(dict) = NSBundle::mainBundle().infoDictionary() else { return };
            for &k in &["CFBundleName", "CFBundleShortVersionString", "IrisCommit", "IrisSourcePath", "IrisChannel"] {
                let ns_k = NSString::from_str(k);
                if let Some(obj) = dict.objectForKey(&ns_k) {
                    let s = match obj.downcast::<NSString>() {
                        Ok(ns) => ns.to_string(),
                        Err(o) => {
                            let desc: objc2::rc::Retained<NSString> = unsafe { objc2::msg_send![&*o, description] };
                            desc.to_string()
                        }
                    };
                    let trimmed = s.trim();
                    if !trimmed.is_empty() {
                        out.insert(k.to_string(), trimmed.to_string());
                    }
                }
            }
        });
        out
    });
    map.get(key).cloned()
}

#[cfg(not(target_os = "macos"))]
fn info(_key: &str) -> Option<String> {
    None
}

/// What this copy is called in Applications ("Iris").
pub fn app_name() -> Option<String> {
    info("CFBundleName")
}

/// "0.1.0", or "dev" for a build without one.
pub fn version() -> String {
    // Windows: built in by the build that made the installer (`IRIS_VERSION`).
    #[cfg(windows)]
    return option_env!("IRIS_VERSION").unwrap_or("dev").to_string();
    #[cfg(not(windows))]
    {
        static V: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        V.get_or_init(|| info("CFBundleShortVersionString").unwrap_or_else(|| "dev".into())).clone()
    }
}

/// This copy as people read it: "Iris 0.9.2", or "A test copy of Iris" for a build with no
/// version (never the code word "dev"). About's colophon and Settings › Updates.
pub fn this_iris() -> String {
    let v = version();
    if crate::update_policy::SemVer::parse(&v).is_some() { format!("Iris {v}") } else { "A test copy of Iris".into() }
}

/// The commit this copy was built from, short.
pub fn commit() -> Option<String> {
    #[cfg(windows)]
    return option_env!("IRIS_COMMIT").map(str::to_string);
    #[cfg(not(windows))]
    {
        static C: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
        C.get_or_init(|| info("IrisCommit").filter(|c| c != "unknown")).clone()
    }
}

/// The checkout this copy was built from, if it's still there.
pub fn source_path() -> Option<String> {
    static RAW: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    let path = RAW.get_or_init(|| info("IrisSourcePath")).as_ref()?;
    std::path::Path::new(path).join("scripts/update.sh").exists().then(|| path.clone())
}

/// True on macOS builds produced by `scripts/release.sh` (`IrisChannel = release`).
#[cfg(not(windows))]
pub fn is_release_channel() -> bool {
    static REL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *REL.get_or_init(|| info("IrisChannel").as_deref() == Some("release"))
}

/// This copy's app bundle (…/Iris.app) on macOS or install directory on Windows.
pub fn current_app_path() -> Option<std::path::PathBuf> {
    app_path()
}

/// Whether this copy's install folder is writable so it can replace itself in place.
pub fn can_replace_current() -> bool {
    app_path().is_some_and(|a| can_replace(&a))
}

// MARK: - The check

fn check_with_outcome() -> (Status, Option<crate::update_feed::CheckOutcome>) {
    // Under test, a local stand-in for GitHub's release API (`IRIS_RELEASES_API`) or signed feed
    // (`IRIS_UPDATE_FEED_URL`) is asked for real.
    if under_test() && let Some(url) = local_releases() {
        return (check_releases_legacy_api(&url), None);
    }
    if under_test() && (crate::update_feed::local_feed_url().is_some() || std::env::var("IRIS_UPDATE_POLICY").is_ok()) {
        return check_signed_feed();
    }
    if under_test() {
        let dl = crate::update_policy::DOWNLOADS_BASE;
        let st = match std::env::var("IRIS_UPDATE_ANSWER").as_deref() {
            Ok("behind") => Status::Behind(2, vec!["The menu bar flower in pen".into(), "Names each fix in the margin".into()]),
            Ok("release") => Status::NewRelease("v0.2.0".into(), RELEASES.into(), Some(format!("{dl}v0.2.0/Iris.zip"))),
            Ok("required") => Status::RequiredRelease(
                "v0.9.0".into(),
                RELEASES.into(),
                Some(format!("{dl}v0.9.0/Iris.zip")),
                "This version can paste the wrong text in some chat apps.".into(),
            ),
            Ok("recalled") => Status::Recalled("This copy of Iris has a known issue. A fix is on the way.".into()),
            Ok("failed") => Status::Failed(OFFLINE.into()),
            Ok("no-checkout") => Status::NoCheckout,
            Ok("no-remote") => Status::NoRemote,
            _ => Status::UpToDate,
        };
        return (st, None);
    }
    match source_path() {
        Some(path) => (status_of(&path, commit().as_deref()), None),
        None => check_signed_feed(),
    }
}

fn check_signed_feed() -> (Status, Option<crate::update_feed::CheckOutcome>) {
    if !crate::update_feed::is_release_build() {
        return (Status::NoCheckout, None);
    }
    let outcome = crate::update_feed::check_feed(15, true);
    let status = if !outcome.online_reachable && !outcome.used_cache {
        Status::Failed(outcome.error.clone().unwrap_or_else(|| OFFLINE.into()))
    } else if let Some(st) = Status::from_verdict(&outcome.verdict) {
        st
    } else if let Some(err) = &outcome.error {
        Status::Failed(err.clone())
    } else {
        Status::UpToDate
    };
    (status, Some(outcome))
}

/// Where releases live on GitHub.
pub const RELEASES: &str = "https://github.com/imaxisXD/iris/releases/latest";

/// For a test: `IRIS_RELEASES_API` on this Mac (`http://127.0.0.1:<port>/…` only) stands in for
/// GitHub, and its files may come from there too.
fn local_releases() -> Option<String> {
    std::env::var("IRIS_RELEASES_API").ok().filter(|u| u.starts_with("http://127.0.0.1:"))
}
const OFFLINE: &str = "Couldn't reach GitHub. Check your connection and try again.";

/// Legacy release-API check kept strictly for `IRIS_RELEASES_API` local VM test harnesses.
fn check_releases_legacy_api(api_url: &str) -> Status {
    let mut cmd = crate::update_install::curl_cmd();
    cmd.args(["--silent", "--max-time", "15", "--header", "Accept: application/vnd.github+json", "--write-out", "\n%{http_code}"])
        .arg(api_url);
    let out = cmd.output();
    let Ok(out) = out else { return Status::Failed(OFFLINE.into()) };
    let body = String::from_utf8_lossy(&out.stdout);
    let (json, code) = body.rsplit_once('\n').unwrap_or((&body, ""));
    if code == "404" {
        return Status::UpToDate;
    }
    if !out.status.success() || code != "200" {
        return Status::Failed(OFFLINE.into());
    }
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
        return Status::Failed("GitHub sent an answer Iris couldn't read. Try again later.".into());
    };
    let Some(tag) = v["tag_name"].as_str() else {
        return Status::Failed("GitHub sent an answer Iris couldn't read. Try again later.".into());
    };
    let page = v["html_url"].as_str().filter(|u| u.starts_with("https://github.com/")).unwrap_or(RELEASES).to_string();
    if !is_newer(tag, &version()) {
        return Status::UpToDate;
    }
    #[cfg(windows)]
    let package = crate::update_win::SETUP;
    #[cfg(not(windows))]
    let package = "Iris.zip";
    #[cfg(windows)]
    if !crate::update_win::can_verify() {
        return Status::NewRelease(tag.into(), page, None);
    }
    let zip = v["assets"].as_array().into_iter().flatten()
        .find(|a| a["name"].as_str() == Some(package))
        .and_then(|a| a["browser_download_url"].as_str())
        .filter(|u| u.starts_with(crate::update_policy::DOWNLOADS_BASE) || u.starts_with("http://127.0.0.1:"))
        .map(String::from)
        .filter(|_| app_path().is_some_and(|a| can_replace(&a)));
    Status::NewRelease(tag.into(), page, zip)
}

/// Strict SemVer comparison (`ReleaseVersion.isNewer`): unreadable versions like `"dev"` return false.
pub fn is_newer(tag: &str, installed: &str) -> bool {
    crate::update_policy::is_newer_strict(tag, installed)
}

/// The branch updates follow (`iris_followed_branch` in scripts/lib.sh): GitHub's default, or
/// main if the checkout doesn't say.
fn followed_branch(path: &str) -> String {
    let (code, out) = git(&["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"], path, None);
    match out.trim().strip_prefix("origin/") {
        Some(b) if code == 0 && !b.is_empty() => b.to_string(),
        _ => "main".into(),
    }
}

fn status_of(path: &str, built_from: Option<&str>) -> Status {
    if git(&["remote", "get-url", "origin"], path, None).0 != 0 {
        return Status::NoRemote;
    }
    // A stalled connection gives up instead of looking forever: git itself after 15 seconds
    // below 1 KB/s, and the process is stopped at 30 whatever it's doing.
    if git(&["-c", "http.lowSpeedLimit=1000", "-c", "http.lowSpeedTime=15", "fetch", "--quiet", "origin"], path, Some(30)).0 != 0 {
        return Status::Failed(OFFLINE.into());
    }
    // What this copy is missing: new commits on GitHub's main, and commits made on main in the
    // checkout since it was built. Main, never the branch the checkout has out: it's what
    // update.sh installs (`iris_update_target` in scripts/lib.sh).
    let branch = followed_branch(path);
    let (ours, theirs) = (format!("refs/heads/{branch}"), format!("refs/remotes/origin/{branch}"));
    let has_ours = git(&["rev-parse", "--verify", "--quiet", &ours], path, None).0 == 0;
    let mut missing: Vec<String> = vec![format!("{}..{theirs}", if has_ours { &ours } else { "HEAD" })];
    if let Some(b) = built_from
        && git(&["cat-file", "-e", &format!("{b}^{{commit}}")], path, None).0 == 0
    {
        missing = vec![format!("^{b}"), theirs];
        if has_ours {
            missing.push(ours);
        }
    }
    let refs: Vec<&str> = missing.iter().map(String::as_str).collect();
    let (code, count) = git(&[&["rev-list", "--count"][..], &refs].concat(), path, None);
    let Some(behind) = (code == 0).then(|| count.trim().parse::<usize>().ok()).flatten() else {
        return Status::Failed("Iris doesn't know which version to follow on GitHub yet.".into());
    };
    if behind == 0 {
        return Status::UpToDate;
    }
    let (code, log) = git(&[&["log", "--format=%s", "--max-count=5"][..], &refs].concat(), path, None);
    let subjects = if code == 0 {
        log.lines().map(|l| l.strip_prefix("Iris: ").unwrap_or(l).to_string()).collect()
    } else {
        vec![]
    };
    Status::Behind(behind, subjects)
}

/// git in `path`, never waiting on a password prompt, stopped after `timeout` seconds.
fn git(args: &[&str], path: &str, timeout: Option<u64>) -> (i32, String) {
    let child = Command::new("/usr/bin/git").arg("-C").arg(path).args(args)
        .env("GIT_TERMINAL_PROMPT", "0").env_remove("GIT_DIR").env_remove("GIT_WORK_TREE")
        .stdout(Stdio::piped()).stderr(Stdio::piped()).spawn();
    let Ok(mut child) = child else { return (-1, String::new()) };
    if let Some(t) = timeout {
        let start = Instant::now();
        loop {
            if let Ok(Some(_)) = child.try_wait() {
                break;
            }
            if start.elapsed() > Duration::from_secs(t) {
                let _ = child.kill();
                let _ = child.wait();
                return (-1, String::new());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    match child.wait_with_output() {
        Ok(o) => (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into_owned()),
        Err(_) => (-1, String::new()),
    }
}

// MARK: - Looking

/// One loop of the looking scene (`UpdateCheckScene.loop`): an answer lands as a loop ends.
const LOOP: f64 = 1.4;

/// Starts a look (one at a time); the slip and Settings follow `State`.
pub fn start(cx: &mut App) {
    let st = state(cx);
    if matches!(st.read(cx).phase, Phase::Looking(_) | Phase::Updating(_)) {
        return;
    }
    crate::update_install::clear_failed(cx);
    crate::update_watch::clear_install_error(cx);
    let began = Instant::now();
    st.update(cx, |s, cx| {
        s.phase = Phase::Looking(began);
        cx.notify();
    });
    crate::live::news("updates: looking");
    cx.spawn(async move |cx| {
        let (status, outcome) = cx.background_executor().spawn(async { check_with_outcome() }).await;
        // The scene's loop comes round before the answer shows (`UpdateCheckScene.wait`).
        let elapsed = began.elapsed().as_secs_f64();
        let wait = (elapsed / LOOP).ceil().max(1.0) * LOOP - elapsed;
        cx.background_executor().timer(Duration::from_secs_f64(wait * crate::parts::slow() as f64)).await;
        let _ = cx.update(|cx| {
            crate::live::news(&format!("updates: {status:?}"));
            let from_feed = outcome.is_some();
            // The feed has written its own.
            if matches!(status, Status::Failed(_)) && !from_feed {
                not_updated(UpdateStep::Looking, UpdateWhy::NoDownload, None);
            }
            if let Some(out) = outcome {
                crate::update_watch::apply_outcome(out, false, cx);
            } else if !matches!(status, Status::Failed(_) | Status::NoCheckout | Status::NoRemote) {
                crate::update_watch::answered(cx);
            }
            st.update(cx, |s, cx| {
                s.phase = Phase::Answered(status, Instant::now());
                s.from_feed = from_feed;
                cx.notify();
            });
        });
    })
    .detach();
}

/// What an answer says, the same in the slip and in Settings (`UpdateCheck.Words`): the title,
/// the lead, whether it's a warning.
pub fn words(status: &Status) -> (String, String, bool) {
    match status {
        Status::UpToDate => ("Up to date".into(), "You have the latest Iris.".into(), false),
        Status::Behind(n, _) => (if *n == 1 { "1 new change".into() } else { format!("{n} new changes") }, "Ready to install.".into(), false),
        Status::NewRelease(_, _, Some(_)) => ("A new Iris is out".into(), "Ready to install. Your settings stay.".into(), false),
        Status::NewRelease(_, _, None) if crate::move_in::loose() => ("A new Iris is out".into(), "Move this one to Applications first. From there it updates itself.".into(), false),
        Status::NewRelease(_, _, None) => ("A new Iris is out".into(), crate::words::w("Download it, then replace Iris in Applications. Your settings stay.").into(), false),
        Status::RequiredRelease(_, _, _, why) => ("Update Iris".into(), why.clone(), true),
        Status::Recalled(why) => ("Update needed".into(), why.clone(), true),
        Status::NoCheckout => ("Can't update".into(), "This copy of Iris wasn't installed from its project folder, so it can't update itself.".into(), true),
        Status::NoRemote => ("Can't update".into(), "Iris doesn't know where to get updates yet: its project folder isn't linked to GitHub.".into(), true),
        Status::Failed(m) => ("Couldn't check".into(), m.chars().take(120).collect(), true),
    }
}

#[cfg(test)]
mod tests {
    use super::is_newer;

    /// Checked in the morning ("the latest"), and a new Iris came out at noon: Settings and the menu
    /// bar said "the latest" until Iris was opened again.
    #[test]
    fn a_check_gives_way_to_what_came_out_since() {
        use super::{Status, is_overtaken};
        use crate::update_policy::{SemVer, Verdict};
        let v = |s: &str| SemVer::parse(s).unwrap();
        let soft = |s: &str| Verdict::Available { target: v(s), notes: vec![] };
        let urgent = |s: &str| Verdict::Required { target: v(s), why: "It can lose words.".into(), notes: vec![] };
        let said = |verdict: &Verdict| Status::from_verdict(verdict).unwrap();
        assert!(is_overtaken(&Status::UpToDate, &soft("0.16.0"), true));
        assert!(is_overtaken(&said(&soft("0.15.0")), &soft("0.16.0"), true));
        assert!(is_overtaken(&said(&soft("0.16.0")), &urgent("0.16.0"), true), "the same one, now urgent");
        assert!(is_overtaken(&Status::UpToDate, &Verdict::Recalled { is_unsafe: false, why: "A fix is on the way.".into() }, true));
        assert!(is_overtaken(&Status::Failed("Couldn't reach GitHub.".into()), &soft("0.16.0"), true));
        assert!(!is_overtaken(&said(&soft("0.16.0")), &soft("0.16.0"), true), "still what the check said");
        assert!(!is_overtaken(&Status::UpToDate, &Verdict::UpToDate, true));
        assert!(!is_overtaken(&Status::UpToDate, &Verdict::Unknown, true), "offline: what the check said stays");
        assert!(!is_overtaken(&Status::NoCheckout, &soft("0.16.0"), true), "a copy built here has its own way");
    }

    /// 0.16.0 was found in the morning and taken back at noon: Settings kept offering it until the next
    /// check or a restart. Only the list that named it can take it back: "nothing new" there says nothing
    /// about what a checkout or a test's own GitHub found.
    #[test]
    fn a_new_iris_taken_back_stops_being_offered() {
        use super::{Status, is_overtaken};
        use crate::update_policy::{SemVer, Verdict};
        let target = SemVer::parse("0.16.0").unwrap();
        for found in [
            Verdict::Available { target: target.clone(), notes: vec![] },
            Verdict::Required { target, why: "It can lose words.".into(), notes: vec![] },
            Verdict::Recalled { is_unsafe: false, why: "A fix is on the way.".into() },
        ] {
            let said = Status::from_verdict(&found).unwrap();
            assert!(is_overtaken(&said, &Verdict::UpToDate, true), "{said:?}");
            assert!(!is_overtaken(&said, &Verdict::UpToDate, false), "found another way: {said:?}");
            assert!(!is_overtaken(&said, &Verdict::Unknown, true), "offline takes nothing back: {said:?}");
        }
        assert!(!is_overtaken(&Status::Behind(2, vec![]), &Verdict::UpToDate, true), "a checkout counts its own");
    }

    #[test]
    fn versions_compare_number_by_number() {
        assert!(is_newer("v0.2.0", "0.1.9"));
        assert!(is_newer("0.10.0", "0.9.3"));
        assert!(!is_newer("v0.2.0", "0.2.0"));
        assert!(!is_newer("0.1.0", "0.2.0"));
        assert!(is_newer("1.0", "0.9.9"));
    }

    /// A checkout with another branch out still counts what's new on GitHub's main, which is what
    /// update.sh installs, not what's new on that branch's own upstream.
    #[test]
    #[cfg(not(windows))]
    fn checks_follow_main_whatever_branch_is_out() {
        use super::{Status, status_of};
        use std::process::Command;
        let dir = std::env::temp_dir().join(format!("iris-updater-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sh = |script: &str| {
            let ok = Command::new("/bin/sh").arg("-c").arg(script).current_dir(&dir)
                .env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_AUTHOR_NAME", "t").env("GIT_AUTHOR_EMAIL", "t@t")
                .env("GIT_COMMITTER_NAME", "t").env("GIT_COMMITTER_EMAIL", "t@t")
                .status().unwrap().success();
            assert!(ok, "{script}");
        };
        // GitHub's main has one, feature another; the checkout has feature out, rebased since
        // its push (as when Check for Updates failed).
        sh("git init -q --bare -b main o.git && git clone -q o.git seed 2>/dev/null && cd seed \
            && git commit -q --allow-empty -m one && git push -q origin main \
            && git checkout -q -b feature && git commit -q --allow-empty -m feat && git push -q -u origin feature \
            && cd .. && git clone -q o.git c && cd c && git checkout -q feature \
            && git commit -q --allow-empty --amend -m feat-rebased");
        let c = dir.join("c");
        let c = c.to_str().unwrap();
        let built = String::from_utf8(Command::new("git").args(["-C", c, "rev-parse", "main"]).output().unwrap().stdout).unwrap();
        assert_eq!(status_of(c, Some(built.trim())), Status::UpToDate);
        sh("cd seed && git checkout -q main && git commit -q --allow-empty -m 'Iris: two' && git push -q origin main");
        assert_eq!(status_of(c, Some(built.trim())), Status::Behind(1, vec!["two".into()]));
        assert_eq!(status_of(c, None), Status::Behind(1, vec!["two".into()]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn classify_update_failure_maps_lock_offline_and_generic_errors() {
        use super::classify_update_failure;
        assert!(classify_update_failure(3, "Another update is running").contains("Another update"));
        assert!(classify_update_failure(1, "fatal: Could not resolve host: github.com").contains("GitHub"));
        assert!(classify_update_failure(1, "cargo build failed").contains("Iris is unchanged"));
    }

    /// `updater::install` strips the same build variables and writes to the same log path as `scripts/lib.sh`.
    #[test]
    #[cfg(not(windows))]
    fn install_env_and_log_match_scripts_lib() {
        let lib = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/lib.sh");
        let text = std::fs::read_to_string(&lib).expect("read scripts/lib.sh");
        assert!(text.contains("IRIS_BUILD_VARS=(IRIS_COMMIT IRIS_SOURCE_PATH SIGN_IDENTITY)"));
        assert!(text.contains("IRIS_UPDATE_LOG=\"$HOME/Library/Logs/Iris-update.log\""));
    }
}

// MARK: - Installing

/// Classifies a failed `scripts/update.sh` exit code + appended log lines into plain copy.
pub(crate) fn classify_update_failure(exit_code: i32, log_tail: &str) -> String {
    if exit_code == 3 || log_tail.contains("Another update is running") {
        "Another update is already running. Wait a moment and try again.".into()
    } else if exit_code == 2 && log_tail.contains("No GitHub remote") {
        "Iris doesn't know where to get updates yet: its project folder isn't linked to GitHub.".into()
    } else if log_tail.contains("Could not resolve host")
        || log_tail.contains("Failed to connect")
        || log_tail.contains("Operation timed out")
        || log_tail.contains("unable to access")
    {
        OFFLINE.into()
    } else {
        "The update couldn't finish. Iris is unchanged.".into()
    }
}

/// Control-socket test helper (`update-phase <kind>`). Never active outside `under_test()`.
pub fn set_test_phase(kind: &str, cx: &mut App) -> bool {
    if !under_test() {
        return false;
    }
    let dl = crate::update_policy::DOWNLOADS_BASE;
    let next = match kind {
        "idle" => Phase::Idle,
        "looking" => Phase::Looking(Instant::now()),
        "updating" => Phase::Updating(Instant::now()),
        "up-to-date" => Phase::Answered(Status::UpToDate, Instant::now()),
        "behind" => Phase::Answered(
            Status::Behind(2, vec!["The menu bar flower in pen".into(), "Names each fix in the margin".into()]),
            Instant::now(),
        ),
        "release" => Phase::Answered(
            Status::NewRelease("v0.9.9".into(), RELEASES.into(), Some(format!("{dl}v0.9.9/Iris.zip"))),
            Instant::now(),
        ),
        "required" => Phase::Answered(
            Status::RequiredRelease(
                "v0.9.9".into(),
                RELEASES.into(),
                Some(format!("{dl}v0.9.9/Iris.zip")),
                "This version can paste the wrong text in some chat apps.".into(),
            ),
            Instant::now(),
        ),
        "recalled" => Phase::Answered(
            Status::Recalled("This copy of Iris has a known issue. A fix is on the way.".into()),
            Instant::now(),
        ),
        "failed" => Phase::Answered(Status::Failed(OFFLINE.into()), Instant::now()),
        _ => return false,
    };
    let st = state(cx);
    st.update(cx, |s, cx| {
        s.phase = next;
        s.from_feed = false;
        cx.notify();
    });
    true
}

/// Update & reopen (`Updater.install`): the checkout's update script (`scripts/update.sh`) fetches,
/// builds and reopens Iris, detached (it quits this one), its lines added to the update log.
/// Never runs `scripts/update.sh` under test (would replace the app), but still enters
/// `Phase::Updating` so Settings and the slip can be verified end to end.
pub fn install(cx: &mut App) {
    let st = state(cx);
    if matches!(st.read(cx).phase, Phase::Updating(_)) {
        return;
    }
    if under_test() {
        crate::live::news("updates: an update would have been installed");
        st.update(cx, |s, cx| {
            s.phase = Phase::Updating(Instant::now());
            cx.notify();
        });
        return;
    }
    let Some(path) = source_path() else {
        st.update(cx, |s, cx| {
            s.phase = Phase::Answered(Status::NoCheckout, Instant::now());
            cx.notify();
        });
        return;
    };
    let script = std::path::Path::new(&path).join("scripts/update.sh");
    let log = std::env::var("HOME").map(std::path::PathBuf::from).unwrap_or_default().join("Library/Logs/Iris-update.log");
    let log_offset = std::fs::metadata(&log).map(|m| m.len()).unwrap_or(0);
    static RUN_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let seq = RUN_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let status_file = std::env::temp_dir().join(format!("iris-update-{}-{seq}.exit", std::process::id()));
    let _ = std::fs::remove_file(&status_file);
    // Detached so `scripts/update.sh` survives `iris_quit`, while still recording its exit code if
    // it fails before quitting Iris (preventing permanent stuck-at-97% Updating states).
    // Not Iris's own build settings (`UpdateEnvironment.cleaned`): one left over would rebuild
    // the version already installed.
    let started = Command::new("/bin/zsh")
        .arg("-c")
        .arg("nohup /bin/zsh -c '\"$1\" >> \"$2\" 2>&1; echo $? > \"$3\"' _ \"$0\" \"$1\" \"$2\" >/dev/null 2>&1 &")
        .arg(&script)
        .arg(&log)
        .arg(&status_file)
        .current_dir(&path)
        .env_remove("IRIS_COMMIT").env_remove("IRIS_SOURCE_PATH").env_remove("SIGN_IDENTITY")
        .env_remove("GIT_DIR").env_remove("GIT_WORK_TREE")
        .spawn();
    match started {
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        Err(e) => {
            not_updated(UpdateStep::Installing, UpdateWhy::HelperBlocked, e.raw_os_error());
            crate::live::news("updates: the update couldn't start");
            st.update(cx, |s, cx| {
                s.phase = Phase::Answered(Status::Failed("Couldn't start the update. Iris is unchanged.".into()), Instant::now());
                cx.notify();
            });
            return;
        }
    }
    // Both the slip's header and Settings › Updates show Updating while the new Iris builds;
    // on success the script quits and reopens Iris, and on failure the watcher reads `status_file`.
    let began = Instant::now();
    st.update(cx, |s, cx| {
        s.phase = Phase::Updating(began);
        cx.notify();
    });
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let still_same = cx.update(|cx| matches!(st.read(cx).phase, Phase::Updating(t) if t == began));
            if !still_same {
                let _ = std::fs::remove_file(&status_file);
                return;
            }
            if let Ok(code_text) = std::fs::read_to_string(&status_file) {
                let code = code_text.trim().parse::<i32>().unwrap_or(1);
                let _ = std::fs::remove_file(&status_file);
                let tail = read_log_tail(&log, log_offset);
                let msg = classify_update_failure(code, &tail);
                not_updated(UpdateStep::Installing, UpdateWhy::Installer, Some(code));
                let _ = cx.update(|cx| {
                    st.update(cx, |s, cx| {
                        if matches!(s.phase, Phase::Updating(t) if t == began) {
                            s.phase = Phase::Answered(Status::Failed(msg), Instant::now());
                            cx.notify();
                        }
                    });
                });
                return;
            }
        }
    })
    .detach();
}

/// For a copy built from a checkout, which does not go through `update_install`.
fn not_updated(step: UpdateStep, why: UpdateWhy, number: Option<i32>) {
    crate::record::say(crate::record::Line::UpdateFailed { to: None, step, why, number, free_gb: None });
}

fn read_log_tail(path: &std::path::Path, offset: u64) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(path) else { return String::new() };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let start = if offset <= len { offset } else { len.saturating_sub(4096) };
    if f.seek(SeekFrom::Start(start)).is_err() {
        return String::new();
    }
    let mut buf = Vec::new();
    let _ = f.take(16 * 1024).read_to_end(&mut buf);
    String::from_utf8_lossy(&buf).into_owned()
}

/// How far along an update is after `elapsed` seconds (`UpdateRun.progress`): about a minute
/// and a quarter usually, never quite done until Iris reopens.
pub fn progress(elapsed: f64) -> f64 {
    0.97 * (1.0 - (-2.0 * elapsed.max(0.0) / 75.0).exp())
}

// MARK: - Installing a release (a downloaded copy)

/// This copy's app bundle (…/Iris.app), from the running program. Windows: its folder.
#[cfg(windows)]
fn app_path() -> Option<std::path::PathBuf> {
    std::env::current_exe().ok()?.parent().map(|p| p.to_path_buf())
}

#[cfg(not(windows))]
fn app_path() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    let app = exe.parent()?.parent()?.parent()?.to_path_buf();
    (app.extension()? == "app").then_some(app)
}

/// Whether this copy may be swapped for another where it stands (its folder takes new files).
fn can_replace(app: &std::path::Path) -> bool {
    // Windows: the folder Iris runs from is the one the installer writes into.
    let Some(dir) = (if cfg!(windows) { Some(app) } else { app.parent() }) else { return false };
    let probe = dir.join(format!(".iris-update-probe-{}", std::process::id()));
    let ok = std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

/// Update & reopen for a downloaded copy: delegates to the hardened, idempotent, cancellable
/// `update_install` state machine (real byte progress, atomic swap / PowerShell handshake).
pub fn install_release(tag: String, url: String, cx: &mut App) {
    if under_test() && !((local_releases().is_some() || crate::update_feed::local_feed_url().is_some()) && url.starts_with("http://127.0.0.1:")) {
        return crate::live::news("updates: a release would have been installed");
    }
    let Some(ver) = crate::update_policy::SemVer::parse(&tag) else {
        not_updated(UpdateStep::Looking, UpdateWhy::NotWhole, None);
        let st = state(cx);
        st.update(cx, |s, cx| {
            s.phase = Phase::Answered(
                Status::Failed("The release version couldn't be read, so nothing changed.".into()),
                Instant::now(),
            );
            cx.notify();
        });
        return;
    };
    let manual = crate::update_policy::release_page_url(&ver);
    crate::update_install::install(ver, url, manual, cx);
}
