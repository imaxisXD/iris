//! Single-flight, idempotent, cancellable release downloader, stager, and atomic installer for
//! both macOS and Windows.
//!
//! Solves the Phase 0 stranding bugs before any hard update can ever send users through this path:
//! - Idempotent state machine: rapid double-clicks attach to the active download instead of
//!   wiping the download folder (`remove_dir_all`).
//! - Version-scoped staging (`<cache>/v-<ver>/`) with `.verified` marker and pre-launch re-verify.
//! - Real byte progress + working Cancel (kills `curl` cleanly).
//! - Free disk space pre-check before downloading; distinct messages for space vs network errors.
//! - macOS: detects App Translocation & read-only folders, checks `LSMinimumSystemVersion`, stages
//!   beside `Iris.app` on the same filesystem, aborts cleanly if Iris didn't quit in 25 s, retains
//!   `previous.app` until the new version confirms boot health, writes `last-update-result.json`,
//!   and reopens quietly with `open -g` (retried against LaunchServices `-600`).
//! - Windows: delegates to hardened `update_win` (PowerShell `started.flag` handshake before quit,
//!   Inno Setup exit-code retry & `last-update-result.json`, elevation check, manifest version match).
//! - Safe-to-quit gate: never quits mid-capture, mid-paste (clipboard lease), mid-panel, during
//!   shortcut recording, or while a model download is in flight.
//! - Post-relaunch reconciliation: detects failed silent installs, tracks 2-strike loop breaker,
//!   and detects crash loops (2 consecutive early deaths before 15 s boot confirmation).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui::*;

use crate::record::{self, Doing, Job, Line, UpdateStep, UpdateWhy, Version};
use crate::textbridge::under_test;
use crate::update_feed::{self, LastUpdateResult, LocalUpdateState, PendingUpdate};
use crate::update_policy::{self, SemVer};

#[derive(Clone, Debug, PartialEq)]
pub enum InstallPhase {
    Idle,
    Downloading {
        target: String,
        downloaded: u64,
        total: Option<u64>,
        staged_only: bool,
    },
    Verifying {
        target: String,
        staged_only: bool,
    },
    Staged {
        target: String,
        artifact: PathBuf,
    },
    WaitingSafeToQuit {
        target: String,
        reason: String,
    },
    Launching {
        target: String,
    },
    Failed {
        target: String,
        message: String,
        manual_url: String,
    },
}

impl InstallPhase {
    pub fn is_busy(&self) -> bool {
        matches!(
            self,
            Self::Downloading { .. } | Self::Verifying { .. } | Self::WaitingSafeToQuit { .. } | Self::Launching { .. }
        )
    }

    pub fn is_user_visible_progress(&self) -> bool {
        match self {
            Self::Downloading { staged_only, .. } | Self::Verifying { staged_only, .. } => !staged_only,
            Self::WaitingSafeToQuit { .. } | Self::Launching { .. } => true,
            _ => false,
        }
    }

    pub fn is_cancellable(&self) -> bool {
        match self {
            Self::Downloading { staged_only, .. } | Self::Verifying { staged_only, .. } => !staged_only,
            Self::WaitingSafeToQuit { .. } => true,
            _ => false,
        }
    }

    pub fn progress_fraction(&self) -> Option<f64> {
        match self {
            Self::Downloading { downloaded, total: Some(t), .. } if *t > 0 => {
                Some((*downloaded as f64 / *t as f64).clamp(0.02, 0.96))
            }
            Self::Downloading { downloaded: 0, .. } => Some(0.02),
            Self::Downloading { .. } => Some(0.08),
            Self::Verifying { .. } => Some(0.97),
            Self::WaitingSafeToQuit { .. } | Self::Launching { .. } => Some(0.99),
            _ => None,
        }
    }

    pub fn progress_caption(&self) -> Option<String> {
        match self {
            Self::Downloading { downloaded, total: Some(t), .. } if *t > 0 => {
                if *t >= 1_000_000_000 {
                    Some(format!("{:.2} of {:.2} GB", *downloaded as f64 / 1_000_000_000.0, *t as f64 / 1_000_000_000.0))
                } else {
                    Some(format!("{:.1} of {:.1} MB", *downloaded as f64 / 1_000_000.0, *t as f64 / 1_000_000.0))
                }
            }
            Self::Downloading { downloaded, .. } if *downloaded > 0 => {
                if *downloaded >= 1_000_000_000 {
                    Some(format!("{:.2} GB downloaded", *downloaded as f64 / 1_000_000_000.0))
                } else {
                    Some(format!("{:.1} MB downloaded", *downloaded as f64 / 1_000_000.0))
                }
            }
            Self::Downloading { .. } => Some("Starting download…".into()),
            Self::Verifying { .. } => Some("Checking signature…".into()),
            Self::WaitingSafeToQuit { reason, .. } => Some(reason.clone()),
            Self::Launching { .. } => Some("Installing and reopening Iris…".into()),
            _ => None,
        }
    }
}

static NEXT_JOB_ID: AtomicU64 = AtomicU64::new(1);

struct ActiveJob {
    id: u64,
    target: String,
    child_pid: Arc<AtomicU32>,
    cancelled: Arc<AtomicBool>,
    install_when_ready: Arc<AtomicBool>,
}

pub struct InstallState {
    pub phase: InstallPhase,
    job: Option<ActiveJob>,
    /// The failure (`InstallPhase::Failed`) that a quiet go at the download came after: still said
    /// (`phase_on_page`) unless that one works.
    kept: Option<InstallPhase>,
}

struct Handle(Entity<InstallState>);
impl Global for Handle {}

pub fn state(cx: &mut App) -> Entity<InstallState> {
    if let Some(h) = cx.try_global::<Handle>() {
        return h.0.clone();
    }
    let e = cx.new(|_| InstallState { phase: InstallPhase::Idle, job: None, kept: None });
    cx.set_global(Handle(e.clone()));
    e
}

pub fn phase(cx: &App) -> InstallPhase {
    cx.try_global::<Handle>().map_or(InstallPhase::Idle, |h| h.0.read(cx).phase.clone())
}

static STAGED_DISK_CACHE: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, Option<PathBuf>>>> =
    std::sync::LazyLock::new(Default::default);

fn invalidate_staged_cache() {
    if let Ok(mut map) = STAGED_DISK_CACHE.lock() {
        map.clear();
    }
}

/// Returns `true` when `target` already has a verified staged artifact on disk in memory or cache.
pub fn is_staged_for(target: &SemVer, cx: &App) -> bool {
    let want = target.to_string();
    if matches!(phase(cx), InstallPhase::Staged { ref target, .. } if target == &want) {
        return true;
    }
    if !under_test()
        && let Ok(map) = STAGED_DISK_CACHE.lock()
        && let Some(hit) = map.get(&want)
    {
        return hit.is_some();
    }
    let found = staged_artifact_on_disk(&want);
    if !under_test()
        && let Ok(mut map) = STAGED_DISK_CACHE.lock()
    {
        if map.len() >= 16 {
            map.clear();
        }
        map.insert(want, found.clone());
    }
    found.is_some()
}

/// Where the download of `version` is kept.
fn staged_dir(version: &str) -> PathBuf {
    update_feed::cache_root().join(format!("v-{version}"))
}

/// Checks disk for a previously verified staged artifact for `version`.
pub fn staged_artifact_on_disk(version: &str) -> Option<PathBuf> {
    staged_in(&staged_dir(version))
}

fn staged_in(dir: &Path) -> Option<PathBuf> {
    if !dir.join(".verified").exists() {
        return None;
    }
    #[cfg(windows)]
    {
        let p = dir.join(crate::update_win::SETUP);
        p.exists().then_some(p)
    }
    #[cfg(not(windows))]
    {
        let unpacked = dir.join("unpacked");
        let app = std::fs::read_dir(&unpacked)
            .ok()?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .find(|p| p.extension().is_some_and(|x| x == "app"))?;
        app.exists().then_some(app)
    }
}

/// Why an update stopped: the words for the person, and the reason for the record (`record.rs`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Halt {
    /// None: the person called it off.
    pub why: Option<UpdateWhy>,
    /// The download program's, the installer's or the system's number for it.
    pub number: Option<i32>,
    /// Free space where it ran out.
    pub free: Option<u64>,
    pub words: String,
}

impl Halt {
    pub fn new(why: UpdateWhy, words: impl Into<String>) -> Halt {
        Halt { why: Some(why), number: None, free: None, words: words.into() }
    }

    fn called_off() -> Halt {
        Halt { why: None, number: None, free: None, words: "Update cancelled.".into() }
    }

    pub fn numbered(self, number: Option<i32>) -> Halt {
        Halt { number, ..self }
    }

    pub fn with_free(self, free: Option<u64>) -> Halt {
        Halt { free, ..self }
    }

    /// Its line, for the update to `target`.
    pub fn line(&self, target: &str, step: UpdateStep) -> Line {
        let Some(why) = self.why else { return Line::Dropped };
        let free_gb = self.free.map(|b| (b / 1_000_000_000) as u32);
        Line::UpdateFailed { to: Version::read(target), step, why, number: self.number, free_gb }
    }
}

/// Why a download can't be installed.
#[derive(Debug, PartialEq)]
pub(crate) enum Unfit {
    /// It isn't a whole Iris, or not one of ours.
    Bad(Halt),
    /// Nothing is known to be wrong with it: Iris couldn't look (a virus checker has the file, Iris was
    /// moved while it's open), or it needs a newer Mac.
    CantUse(Halt),
}

impl Unfit {
    #[cfg(not(windows))]
    fn why(self) -> Halt {
        match self {
            Self::Bad(why) | Self::CantUse(why) => why,
        }
    }
}

/// The saved download failed its last check before installing. A bad one is thrown away, so another go
/// downloads a fresh one: kept, it was picked up again and failed the same way at every Try again. The
/// mark that says it's good goes first: with that gone the next go checks the rest again, should Windows
/// hold the file.
fn throw_away_staged(dir: &Path, unfit: Unfit) -> Halt {
    let halt = match unfit {
        Unfit::Bad(halt) => halt,
        Unfit::CantUse(halt) => return halt,
    };
    crate::live::news(&format!("updates: the saved download isn't good any more: {}", halt.words));
    let _ = std::fs::remove_file(dir.join(".verified"));
    #[cfg(windows)]
    let _ = std::fs::remove_file(dir.join(crate::update_win::SETUP));
    #[cfg(not(windows))]
    let _ = std::fs::remove_dir_all(dir.join("unpacked"));
    invalidate_staged_cache();
    Halt { words: DAMAGED.into(), ..halt }
}

// MARK: - Platform environment diagnostics

/// True when running from macOS App Translocation (e.g., opened straight from Downloads).
pub fn is_app_translocated() -> bool {
    #[cfg(target_os = "macos")]
    {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.to_str().map(|s| s.contains("/AppTranslocation/")))
            .unwrap_or(false)
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// Cached result of `can_self_update`: `0 = unset`, `1 = false`, `2 = true`, `3 = pretended`.
static CAN_SELF_UPDATE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

fn compute_can_self_update() -> bool {
    if is_app_translocated() {
        return false;
    }
    #[cfg(windows)]
    {
        if !crate::update_win::can_verify() || crate::update_win::is_elevated() {
            return false;
        }
    }
    crate::updater::can_replace_current()
}

/// Whether this copy can replace itself where it stands (cached so renders never probe disk).
pub fn can_self_update() -> bool {
    match CAN_SELF_UPDATE.load(Ordering::Acquire) {
        1 => return false,
        2 | 3 => return true,
        _ => {}
    }
    can_self_update_fresh()
}

/// The scenes, and an Iris under test told to (`pretend can-update`), are one that can replace itself,
/// whatever folder this build runs from.
#[cfg(feature = "tooling")]
pub fn pretend_can_self_update() {
    CAN_SELF_UPDATE.store(3, Ordering::Release);
}

/// Re-probes install-folder writability live (called only when the user actually initiates an
/// update/install, never inside UI `render()`).
pub fn can_self_update_fresh() -> bool {
    if CAN_SELF_UPDATE.load(Ordering::Acquire) == 3 {
        return true;
    }
    let ok = compute_can_self_update();
    CAN_SELF_UPDATE.store(if ok { 2 } else { 1 }, Ordering::Release);
    ok
}

/// Fast boot check: true when persisted early-boot strikes already reached crash-loop threshold
/// (`>= 2` on the current version), without touching update cache directories or spawning tools.
pub fn looks_like_crash_loop() -> bool {
    if !update_feed::is_release_build() || under_test() && update_feed::local_feed_url().is_none() {
        return false;
    }
    let state = LocalUpdateState::load();
    let current = crate::updater::version();
    state.boot_version.as_deref() == Some(current.as_str()) && state.boot_strikes >= 2
}

// MARK: - Safe-to-quit gate

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuitBlocker {
    ModelDownloading,
    ActiveInteraction,
}

impl QuitBlocker {
    pub fn reason(self) -> &'static str {
        match self {
            Self::ModelDownloading => "Finish or stop the model download first.",
            Self::ActiveInteraction => "Finishing your current check before reopening…",
        }
    }
}

/// Single safe-to-quit invariant: never quit while a capture/paste clipboard lease is held, an
/// answer panel is open, a shortcut recorder is listening, or a model download is running.
pub fn safe_to_quit(cx: &App) -> Result<(), QuitBlocker> {
    if crate::flow::is_busy() || crate::live::panel_up() || crate::pages::shortcuts::is_recording() {
        return Err(QuitBlocker::ActiveInteraction);
    }
    if crate::brain::get(cx).is_some_and(|b| b.read(cx).engine.is_downloading()) {
        return Err(QuitBlocker::ModelDownloading);
    }
    Ok(())
}

// MARK: - Startup reconciliation & crash-loop detection

#[derive(Clone, Debug, Default)]
pub struct StartupReport {
    /// True if Iris died twice in a row before confirming boot health on this version.
    pub crash_loop: bool,
    /// True if this is the first launch after a successful update (triggers immediate 0 s check).
    pub just_updated: bool,
    /// Non-empty if the previous update attempt reopened the old version after failing.
    pub failed_message: Option<String>,
}

/// Runs once at release startup: reconciles any `pending_update` + `last-update-result.json`,
/// updates the crash-loop counter, and cleans stale version folders from the cache.
pub fn reconcile_on_startup() -> StartupReport {
    if !update_feed::is_release_build() || under_test() && update_feed::local_feed_url().is_none() {
        return StartupReport::default();
    }
    let mut state = LocalUpdateState::load();
    let current = crate::updater::version();
    let mut report = StartupReport::default();

    // Clean up stale staging dirs on a background thread so cold startup never blocks on disk I/O.
    invalidate_staged_cache();
    let current_for_clean = current.clone();
    let _ = std::thread::Builder::new().name("iris-update-clean".into()).spawn(move || {
        clean_stale_cache_dirs(&current_for_clean);
    });

    if let Some(pending) = state.pending_update.take() {
        let result: Option<LastUpdateResult> = std::fs::read(update_feed::result_path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok());
        let _ = std::fs::remove_file(update_feed::result_path());

        let succeeded = match (SemVer::parse(&current), SemVer::parse(&pending.target_version)) {
            (Some(cur), Some(tgt)) => cur >= tgt,
            _ => current == pending.target_version,
        };
        if succeeded {
            state.failed_install_version = None;
            state.failed_install_attempts = 0;
            state.last_install_error = None;
            state.just_updated = true;
            state.boot_strikes = 0;
            state.boot_version = Some(current.clone());
            report.just_updated = true;
            record::say(Line::Updated);
            // Re-store previous_backup path inside a marker file so boot confirmation cleans it up.
            if let Some(prev) = pending.previous_backup {
                let _ = std::fs::write(update_feed::cache_root().join("previous-backup.path"), prev);
            }
        } else {
            // Reopened on the OLD version: increment failure counter to prevent infinite hard loops.
            let target = pending.target_version.clone();
            if state.failed_install_version.as_deref() == Some(target.as_str()) {
                state.failed_install_attempts = state.failed_install_attempts.saturating_add(1);
            } else {
                state.failed_install_version = Some(target.clone());
                state.failed_install_attempts = 1;
            }
            let halt = why_it_failed(result);
            record::say(halt.line(&target, UpdateStep::Installing));
            let detail = halt.words;
            state.last_install_error = Some(detail.clone());
            report.failed_message = Some(detail);
        }
    }

    // It didn't install, and then this copy was put here by hand: nothing failed any more.
    if state.failed_install_version.as_deref().is_some_and(|failed| is_here(failed, &current)) {
        state.failed_install_version = None;
        state.failed_install_attempts = 0;
        state.last_install_error = None;
    }

    // Track early-boot crash strikes on the current version.
    if state.boot_version.as_deref() == Some(current.as_str()) {
        if state.boot_strikes >= 2 {
            report.crash_loop = true;
        }
        state.boot_strikes = state.boot_strikes.saturating_add(1);
    } else {
        state.boot_version = Some(current);
        state.boot_strikes = 1;
    }

    if state.just_updated {
        report.just_updated = true;
    }
    let _ = state.save();
    report
}

/// Called once Iris has stayed alive for ~15 s: clears crash-loop strikes and deletes any retained
/// `previous-*.app` backup from the last successful macOS update.
pub fn confirm_boot_health() {
    if !update_feed::is_release_build() {
        return;
    }
    let mut state = LocalUpdateState::load();
    state.boot_strikes = 0;
    state.just_updated = false;
    let _ = state.save();

    let marker = update_feed::cache_root().join("previous-backup.path");
    if let Ok(prev) = std::fs::read_to_string(&marker) {
        let p = PathBuf::from(prev.trim());
        let safe_name = p
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with(".Iris-previous-") || n.starts_with("previous-"));
        let safe_parent = p.starts_with(update_feed::cache_root())
            || crate::updater::current_app_path()
                .and_then(|cur| cur.parent().map(|par| p.parent() == Some(par)))
                .unwrap_or(false);
        if p.exists() && safe_name && safe_parent {
            let _ = std::fs::remove_dir_all(&p);
        }
        let _ = std::fs::remove_file(&marker);
    }
}

fn clean_stale_cache_dirs(current_version: &str) {
    let root = update_feed::cache_root();
    let Ok(entries) = std::fs::read_dir(&root) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if let Some(ver) = name.strip_prefix("v-") {
            // Drop staging dirs for this version or older (already installed!).
            if !update_policy::is_newer_strict(ver, current_version) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        } else if name.starts_with("probe-") {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

// MARK: - Public actions: install, stage_quietly, cancel

/// Cancels any active download/verification/wait and returns to `Idle`.
/// Once `Launching` has begun, cancellation is ignored because the external installer swap is already running.
pub fn cancel(cx: &mut App) {
    let st = state(cx);
    st.update(cx, |s, cx| {
        if matches!(s.phase, InstallPhase::Launching { .. }) {
            return;
        }
        if let Some(job) = s.job.take() {
            job.cancelled.store(true, Ordering::SeqCst);
            let pid = job.child_pid.load(Ordering::SeqCst);
            if pid != 0 {
                kill_pid(pid);
            }
        }
        s.phase = InstallPhase::Idle;
        cx.notify();
    });
}

/// This Iris (`current`) is the version that `failed` to install, or a later one.
fn is_here(failed: &str, current: &str) -> bool {
    matches!((SemVer::parse(failed), SemVer::parse(current)), (Some(failed), Some(current)) if current >= failed)
}

/// Why the update that ran while Iris was closed didn't finish, for the person using Iris. The
/// script's own words ("Could not move the current Iris aside.") are in the log it keeps.
fn why_it_failed(result: Option<LastUpdateResult>) -> Halt {
    let Some(r) = result else { return Halt::new(UpdateWhy::Unfinished, UNFINISHED) };
    if let Some(error) = &r.error {
        crate::live::news(&format!("updates: the last one failed ({}): {error}", r.stage));
    }
    match r.stage.as_str() {
        "quit-timeout" => Halt::new(UpdateWhy::StillOpen, "Iris took too long to close, so the update didn't finish. Try again or download it yourself."),
        "inno" => {
            let code = r.exit_code.map_or_else(|| "unknown".into(), |c| c.to_string());
            Halt::new(UpdateWhy::Installer, format!("The installer didn't finish (code {code}). Try again, or download the new Iris yourself.")).numbered(r.exit_code)
        }
        "swap" => Halt::new(UpdateWhy::NotSwapped, "Iris couldn't replace itself with the new version, so nothing changed. Try again or download it yourself."),
        _ => Halt::new(UpdateWhy::Unfinished, UNFINISHED),
    }
}

const UNFINISHED: &str = "The update didn't finish installing, so nothing changed. Try again or download it yourself.";

/// Windows wouldn't start the updater at all: trying again can't help, so these words end by sending
/// people to the download (`sends_to_download`).
#[cfg_attr(not(windows), allow(dead_code))]
pub const BLOCKED: &str = "Windows blocked the update. Download the installer instead.";
/// Windows didn't get the updater going in time: another go may, and so does the download.
#[cfg_attr(not(windows), allow(dead_code))]
pub const TOO_SLOW: &str = "Windows took too long to start the update, so nothing changed. Try again or download it yourself.";
/// Iris couldn't write what it needs to install (the file is held by a virus checker, the disk is
/// full): Windows' own words for it ("os error 32") help nobody.
#[cfg_attr(not(windows), allow(dead_code))]
pub const NOT_READY: &str = "Iris couldn't get the update ready, so nothing changed. Try again or download it yourself.";

/// The download Iris had kept went bad on the disk before it was installed (`throw_away_staged`).
const DAMAGED: &str = "The saved update was damaged, so nothing changed. Try again to download a fresh one.";

/// Where the update stands, for everything that shows it (Settings, the menu bar's page and what it
/// says when pointed at, the update window and card): a failure of another version than the one on
/// offer isn't theirs to tell, whenever it comes. One Iris closed for, and one it's quietly trying
/// again, are said as much as one that just happened.
pub fn phase_on_page(cx: &App) -> InstallPhase {
    let kept = cx.try_global::<Handle>().and_then(|h| h.0.read(cx).kept.clone());
    said_on_page(phase(cx), kept.or_else(|| crate::update_watch::failure_before_this_start(cx)), crate::updater::on_offer(cx).as_ref())
}

fn said_on_page(now: InstallPhase, before: Option<InstallPhase>, offered: Option<&SemVer>) -> InstallPhase {
    let is_theirs = now.is_user_visible_progress() || matches!(now, InstallPhase::Failed { .. });
    match before {
        Some(before) if !is_theirs => said_on_page(before, None, offered),
        _ => match now {
            InstallPhase::Failed { target, .. } if is_old_news(Some(&target), offered) => InstallPhase::Idle,
            now => now,
        },
    }
}

/// A failure whose words send people to the download ("Download the installer instead."): Download is
/// the main button beside it (`ways_on`).
pub fn sends_to_download(message: &str) -> bool {
    message.ends_with(" instead.")
}

/// The two ways on after an update that didn't install, for every place that shows one (Settings, the
/// menu bar's page, the update window and its card): the main button, then the other. The main one is
/// what the message says to do. A copy that can't replace itself has only the download.
pub fn ways_on(message: &str) -> (&'static str, &'static str) {
    if sends_to_download(message) { ("Download", "Try again") } else { ("Try again", "Download") }
}

/// Whether what's kept about an update that didn't install (`failed`, its version) is about another
/// one than the new Iris on offer: said beside this one, it would be a failure that never happened.
pub fn is_old_news(failed: Option<&str>, offered: Option<&SemVer>) -> bool {
    match (failed.and_then(SemVer::parse), offered) {
        (Some(failed), Some(offered)) => failed != *offered,
        _ => false,
    }
}

/// Clears a prior `InstallPhase::Failed` error (e.g. when starting a fresh manual update check).
pub fn clear_failed(cx: &mut App) {
    let st = state(cx);
    st.update(cx, |s, cx| {
        let kept = s.kept.take().is_some();
        if matches!(s.phase, InstallPhase::Failed { .. }) {
            s.phase = InstallPhase::Idle;
        } else if !kept {
            return;
        }
        cx.notify();
    });
}

/// Control-socket test helper (`install-phase <kind>`). Never active outside `under_test()`.
pub fn set_test_phase(kind: &str, cx: &mut App) -> bool {
    if !under_test() {
        return false;
    }
    let next = match kind {
        "idle" => InstallPhase::Idle,
        "downloading" => InstallPhase::Downloading {
            target: "0.9.9".into(),
            downloaded: 26_400_000,
            total: Some(48_200_000),
            staged_only: false,
        },
        "verifying" => InstallPhase::Verifying { target: "0.9.9".into(), staged_only: false },
        "waiting" => InstallPhase::WaitingSafeToQuit {
            target: "0.9.9".into(),
            reason: QuitBlocker::ModelDownloading.reason().into(),
        },
        "launching" => InstallPhase::Launching { target: "0.9.9".into() },
        // One another go may put right, one only the download will, and one about a version before the one on offer.
        // told: made up for a test
        "failed" | "blocked" | "failed-older" => InstallPhase::Failed {
            target: if kind == "failed-older" { "0.9.8" } else { "0.9.9" }.into(),
            message: if kind == "blocked" { BLOCKED } else { "Couldn't reach GitHub. Check your connection and try again." }.into(),
            manual_url: crate::updater::RELEASES.into(),
        },
        _ => return false,
    };
    let st = state(cx);
    st.update(cx, |s, cx| {
        s.job = None;
        s.kept = None;
        s.phase = next;
        cx.notify();
    });
    true
}

fn kill_pid(pid: u32) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill")
            .args(["/F", "/PID", &pid.to_string()])
            .creation_flags(0x0800_0000)
            .output();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("/bin/kill").args(["-TERM", &pid.to_string()]).output();
    }
}

/// Quietly downloads and verifies `target` in the background (for `Required` / `Unsafe` updates),
/// stopping at `InstallPhase::Staged` without quitting Iris or showing errors.
pub fn stage_quietly(target: SemVer, url: String, manual_url: String, cx: &mut App) {
    start_flow(target, url, manual_url, true, cx);
}

/// User clicked **Update & reopen**: downloads (or reuses staged artifact), verifies, waits for
/// `safe_to_quit`, launches the swap/installer, and quits Iris.
pub fn install(target: SemVer, url: String, manual_url: String, cx: &mut App) {
    let _ = can_self_update_fresh();
    invalidate_staged_cache();
    state(cx).update(cx, |s, _| s.kept = None);
    start_flow(target, url, manual_url, false, cx);
}

fn start_flow(target: SemVer, url: String, manual_url: String, staged_only: bool, cx: &mut App) {
    if under_test() && !(update_feed::local_feed_url().is_some() || std::env::var("IRIS_RELEASES_API").is_ok()) {
        crate::live::news(&format!("updates: would {} Iris {target}", if staged_only { "stage" } else { "install" }));
        return;
    }
    let target_s = target.to_string();
    let st = state(cx);

    // Idempotency & upgrade from background staging -> interactive install.
    let existing = st.update(cx, |s, cx| {
        if let Some(job) = &s.job
            && job.target == target_s
        {
            if !staged_only {
                job.install_when_ready.store(true, Ordering::SeqCst);
                if let InstallPhase::Downloading { staged_only: so, .. } | InstallPhase::Verifying { staged_only: so, .. } = &mut s.phase {
                    *so = false;
                }
                cx.notify();
            }
            return Some(None);
        }
        // If an invisible background staging job for an *older* version is running and the user
        // explicitly clicked Update & reopen for a newer version, preempt the stale background job
        // instead of silently dropping the user's click.
        if !staged_only
            && s.job.as_ref().is_some_and(|j| !j.install_when_ready.load(Ordering::SeqCst))
        {
            if let Some(old_job) = s.job.take() {
                old_job.cancelled.store(true, Ordering::SeqCst);
                let pid = old_job.child_pid.load(Ordering::SeqCst);
                if pid != 0 {
                    kill_pid(pid);
                }
            }
            s.phase = InstallPhase::Idle;
        }
        if let InstallPhase::Staged { target: ref t, ref artifact } = s.phase
            && t == &target_s
            && artifact.exists()
        {
            return Some(Some(artifact.clone()));
        }
        if s.phase.is_busy() {
            return Some(None);
        }
        if staged_only && matches!(&s.phase, InstallPhase::Failed { target, .. } if target == &target_s) {
            s.kept = Some(s.phase.clone());
        }
        None
    });

    if let Some(maybe_staged) = existing {
        if let Some(artifact) = maybe_staged
            && !staged_only
        {
            proceed_to_launch(target_s, artifact, manual_url, cx);
        }
        return;
    }

    // Already verified on disk from an earlier session?
    if let Some(artifact) = staged_artifact_on_disk(&target_s) {
        st.update(cx, |s, cx| {
            s.phase = InstallPhase::Staged { target: target_s.clone(), artifact: artifact.clone() };
            cx.notify();
        });
        if !staged_only {
            proceed_to_launch(target_s, artifact, manual_url, cx);
        }
        return;
    }

    // Fresh single-flight download + verify job.
    let job_id = NEXT_JOB_ID.fetch_add(1, Ordering::Relaxed);
    let downloaded = Arc::new(AtomicU64::new(0));
    let total = Arc::new(AtomicU64::new(0));
    let verifying = Arc::new(AtomicBool::new(false));
    let child_pid = Arc::new(AtomicU32::new(0));
    let cancelled = Arc::new(AtomicBool::new(false));
    let install_when_ready = Arc::new(AtomicBool::new(!staged_only));

    st.update(cx, |s, cx| {
        s.job = Some(ActiveJob {
            id: job_id,
            target: target_s.clone(),
            child_pid: child_pid.clone(),
            cancelled: cancelled.clone(),
            install_when_ready: install_when_ready.clone(),
        });
        s.phase = InstallPhase::Downloading { target: target_s.clone(), downloaded: 0, total: None, staged_only };
        cx.notify();
    });

    // Progress ticker: reflects real bytes and signature verification onto `InstallState` every 150 ms.
    let st_tick = st.clone();
    let (dl_t, tot_t, ver_t, can_t, iwr_t, tgt_t) = (
        downloaded.clone(),
        total.clone(),
        verifying.clone(),
        cancelled.clone(),
        install_when_ready.clone(),
        target_s.clone(),
    );
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(Duration::from_millis(150)).await;
            let keep = cx.update(|cx| {
                if can_t.load(Ordering::SeqCst) {
                    return false;
                }
                let mut alive = false;
                st_tick.update(cx, |s, cx| {
                    if s.job.as_ref().is_none_or(|j| j.id != job_id) {
                        return;
                    }
                    let is_ver = ver_t.load(Ordering::SeqCst);
                    let so_now = !iwr_t.load(Ordering::SeqCst);
                    match &mut s.phase {
                        InstallPhase::Downloading { target, downloaded, total, staged_only } if target == &tgt_t => {
                            if is_ver {
                                s.phase = InstallPhase::Verifying { target: tgt_t.clone(), staged_only: so_now };
                            } else {
                                *downloaded = dl_t.load(Ordering::SeqCst);
                                let tv = tot_t.load(Ordering::SeqCst);
                                *total = (tv > 0).then_some(tv);
                                *staged_only = so_now;
                            }
                            cx.notify();
                            alive = true;
                        }
                        InstallPhase::Verifying { target, staged_only } if target == &tgt_t => {
                            *staged_only = so_now;
                            cx.notify();
                            alive = true;
                        }
                        _ => {}
                    }
                });
                alive
            });
            if !keep {
                break;
            }
        }
    })
    .detach();

    let installed = crate::updater::version();
    let st_done = st.clone();
    let job = Job::start(Doing::Update(UpdateStep::Downloading));
    cx.spawn(async move |cx| {
        let tries = Arc::new(AtomicU32::new(0));
        let ctrl = DownloadControl { downloaded, total, verifying: verifying.clone(), child_pid, cancelled: cancelled.clone(), tries: tries.clone() };
        let tgt_bg = target_s.clone();
        let url_bg = url.clone();
        let inst_bg = installed.clone();

        let fetched = cx
            .background_executor()
            .spawn(async move {
                fetch_and_verify_platform(&url_bg, &tgt_bg, &inst_bg, ctrl)
            })
            .await;
        job.end(match &fetched {
            _ if cancelled.load(Ordering::SeqCst) => Line::Dropped,
            Ok(_) => Line::UpdateDownloaded { tries: tries.load(Ordering::SeqCst).max(1) },
            Err(halt) => halt.line(&target_s, if verifying.load(Ordering::SeqCst) { UpdateStep::Checking } else { UpdateStep::Downloading }),
        });

        let _ = cx.update(|cx| {
            let was_cancelled = cancelled.load(Ordering::SeqCst);
            let should_install = install_when_ready.load(Ordering::SeqCst);
            let mut owns_job = false;
            st_done.update(cx, |s, cx| {
                // If this job was cancelled and replaced by a newer job, do not clobber the new job's state.
                if s.job.as_ref().is_none_or(|j| j.id != job_id) {
                    return;
                }
                owns_job = true;
                s.job = None;
                if was_cancelled {
                    s.phase = InstallPhase::Idle;
                } else {
                    match &fetched {
                        Ok(artifact) => {
                            invalidate_staged_cache();
                            s.kept = None;
                            s.phase = InstallPhase::Staged { target: target_s.clone(), artifact: artifact.clone() };
                        }
                        Err(halt) => {
                            // Quiet background staging failures stay silent (never pop red UI).
                            s.phase = if should_install {
                                InstallPhase::Failed { target: target_s.clone(), message: halt.words.clone(), manual_url: manual_url.clone() }
                            } else {
                                InstallPhase::Idle
                            };
                        }
                    }
                }
                cx.notify();
            });
            if owns_job && !was_cancelled && should_install
                && let Ok(artifact) = fetched
            {
                proceed_to_launch(target_s, artifact, manual_url, cx);
            }
        });
    })
    .detach();
}

fn proceed_to_launch(target: String, artifact: PathBuf, manual_url: String, cx: &mut App) {
    let st = state(cx);
    if let Err(blocker) = safe_to_quit(cx) {
        st.update(cx, |s, cx| {
            s.phase = InstallPhase::WaitingSafeToQuit { target: target.clone(), reason: blocker.reason().into() };
            cx.notify();
        });
        cx.spawn(async move |cx| {
            let deadline = Instant::now() + Duration::from_secs(30);
            loop {
                cx.background_executor().timer(Duration::from_millis(250)).await;
                let step = cx.update(|cx| {
                    if !matches!(phase(cx), InstallPhase::WaitingSafeToQuit { target: ref t, .. } if t == &target) {
                        return Some(false);
                    }
                    match safe_to_quit(cx) {
                        Ok(()) => return Some(true),
                        Err(blocker) => {
                            let next_reason = blocker.reason();
                            st.update(cx, |s, cx| {
                                if let InstallPhase::WaitingSafeToQuit { reason, .. } = &mut s.phase
                                    && reason != next_reason
                                {
                                    *reason = next_reason.into();
                                    cx.notify();
                                }
                            });
                        }
                    }
                    if Instant::now() >= deadline {
                        let halt = Halt::new(UpdateWhy::Busy, "Finish your current download or check first, then try again.");
                        record::say(halt.line(&target, UpdateStep::Installing));
                        st.update(cx, |s, cx| {
                            // told: just above
                            s.phase = InstallPhase::Failed {
                                target: target.clone(),
                                message: halt.words,
                                manual_url: manual_url.clone(),
                            };
                            cx.notify();
                        });
                        return Some(false);
                    }
                    None
                });
                if let Some(go) = step {
                    if go {
                        let _ = cx.update(|cx| launch_now(target, artifact, manual_url, cx));
                    }
                    return;
                }
            }
        })
        .detach();
        return;
    }
    launch_now(target, artifact, manual_url, cx);
}

/// How the Windows launcher's start went (`update_win::launch`).
#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HelperStart {
    Started,
    /// It ended without starting: Group Policy or an antivirus stopped it.
    Blocked,
    /// It's still running but has shown no sign of life for `HELPER_PATIENCE`.
    TooSlow,
}

/// How long a launcher that's still running gets to start. On a starved PC Windows took 27 s to
/// start one; a blocked one ends by itself, so only one that hangs waits this long.
#[cfg(any(windows, test))]
pub(crate) const HELPER_PATIENCE: Duration = Duration::from_secs(120);

/// Whether the wait for the Windows launcher is over, and how it ended.
#[cfg(any(windows, test))]
pub(crate) fn helper_start(started: bool, running: bool, waited: Duration) -> Option<HelperStart> {
    if started {
        Some(HelperStart::Started)
    } else if !running {
        Some(HelperStart::Blocked)
    } else if waited >= HELPER_PATIENCE {
        Some(HelperStart::TooSlow)
    } else {
        None
    }
}

/// Forgets the update that was about to install, when Iris isn't quitting for it after all.
fn forget_pending_update() {
    let mut local = LocalUpdateState::load();
    local.pending_update = None;
    let _ = local.save();
}

fn launch_now(target: String, artifact: PathBuf, manual_url: String, cx: &mut App) {
    let st = state(cx);
    st.update(cx, |s, cx| {
        s.phase = InstallPhase::Launching { target: target.clone() };
        cx.notify();
    });

    // Its end is the next Iris's to say (`reconcile_on_startup`).
    record::say(Line::Started(Doing::Update(UpdateStep::Installing)));
    let from_version = crate::updater::version();
    let target_bg = target.clone();
    let artifact_bg = artifact.clone();
    let from_bg = from_version.clone();

    cx.spawn(async move |cx| {
        let launched = cx
            .background_executor()
            .spawn(async move { launch_platform(&target_bg, &from_bg, &artifact_bg) })
            .await;

        let _ = cx.update(|cx| match launched {
            Ok(_launcher) => {
                // Windows can take a while to start the launcher, and the person may have opened a
                // check meanwhile: never close on top of it. Wait for it, then start again.
                #[cfg(windows)]
                if safe_to_quit(cx).is_err() {
                    crate::update_win::call_off(_launcher);
                    forget_pending_update();
                    proceed_to_launch(target, artifact, manual_url, cx);
                    return;
                }
                crate::live::news(&format!("updates: quitting to install Iris {target}"));
                cx.quit();
            }
            Err(halt) => {
                record::say(halt.line(&target, UpdateStep::Installing));
                // Clear pending marker if launcher never started.
                forget_pending_update();
                st.update(cx, |s, cx| {
                    s.phase = InstallPhase::Failed { target, message: halt.words, manual_url }; // told: just above
                    cx.notify();
                });
            }
        });
    })
    .detach();
}

// MARK: - Shared curl download helpers (macOS & Windows)

/// Progress and cancellation handles shared across macOS and Windows tracked downloads.
pub(crate) struct DownloadControl {
    pub downloaded: Arc<AtomicU64>,
    pub total: Arc<AtomicU64>,
    pub verifying: Arc<AtomicBool>,
    pub child_pid: Arc<AtomicU32>,
    pub cancelled: Arc<AtomicBool>,
    /// How many times curl was started for the file.
    pub tries: Arc<AtomicU32>,
}

/// Builds a `curl` command with `CREATE_NO_WINDOW` on Windows so background fetches never flash a console.
pub(crate) fn curl_cmd() -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(if cfg!(windows) { "curl.exe" } else { "/usr/bin/curl" });
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

/// What the server says it has.
#[derive(Clone, Debug, Default, PartialEq)]
struct Offered {
    len: Option<u64>,
    /// Its ETag: another one means the file isn't the one it was.
    tag: Option<String>,
}

impl Offered {
    /// From the answer to a `--head`, after any redirects: only the last answer is about the file.
    fn read(head: &str) -> Self {
        let last = head.rfind("HTTP/").map_or("", |at| &head[at..]);
        let of = |name: &str| {
            last.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().to_string()))
        };
        Self { len: of("content-length").and_then(|v| v.parse().ok()).filter(|&n| n > 0), tag: of("etag").filter(|t| !t.is_empty()) }
    }
}

/// Asks what's at `url` before fetching it. `Err`: nobody answered at that address (or Cancel), with curl's
/// number for it.
/// A server that answers but won't say gives an empty `Offered`; the download goes ahead without.
fn curl_offered(url: &str, ctrl: Option<&DownloadControl>) -> Result<Offered, Option<i32>> {
    let mut child = curl_cmd()
        .args(["--head", "--location", "--fail", "--silent", "--max-time", "15", "--write-out", "\nconnected %{time_connect}", url])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| not_started(&e))?;
    if let Some(c) = ctrl {
        c.child_pid.store(child.id(), Ordering::SeqCst);
    }
    let ended = loop {
        if ctrl.is_some_and(|c| c.cancelled.load(Ordering::SeqCst)) {
            let _ = child.kill();
            let _ = child.wait();
            break false;
        }
        match child.try_wait() {
            Ok(Some(_)) => break true,
            Ok(None) => std::thread::sleep(Duration::from_millis(40)),
            Err(_) => break false,
        }
    };
    if let Some(c) = ctrl {
        c.child_pid.store(0, Ordering::SeqCst);
    }
    if !ended {
        return Err(None);
    }
    let out = child.wait_with_output().map_err(|e| e.raw_os_error())?;
    let text = String::from_utf8_lossy(&out.stdout);
    if out.status.success() {
        return Ok(Offered::read(&text));
    }
    // "connected 0.000000" (or "0,000000"): it never got as far as a connection.
    let connected = text.rsplit("connected ").next().is_some_and(|t| t.contains(|c: char| ('1'..='9').contains(&c)));
    if connected { Ok(Offered::default()) } else { Err(out.status.code()) }
}

/// The download program itself couldn't be started (it's missing, or something blocks it), which is
/// another thing than a download that didn't come.
#[track_caller]
pub(crate) fn not_started(e: &std::io::Error) -> Option<i32> {
    record::unexpected(e);
    e.raw_os_error()
}

/// How one run of curl ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ended {
    Whole,
    /// The connection stalled, dropped or never came, or the server is busy: worth another try.
    Dropped,
    /// The server won't carry on from the middle of this file.
    FromTheStart,
    NoSpace,
    /// Asking again would get the same answer.
    Refused,
}

/// The site's answer ("503"). Exit 22, or 56 over HTTP/2 (the Mac's curl 8.7 from GitHub): the number is
/// only in the words.
fn site_answer(stderr: &str) -> Option<&str> {
    stderr.split("returned error: ").nth(1).and_then(|n| n.get(..3))
}

fn how_it_ended(code: Option<i32>, stderr: &str) -> Ended {
    match (code, site_answer(stderr)) {
        (Some(0), _) => Ended::Whole,
        (Some(33), _) | (_, Some("416")) => Ended::FromTheStart,
        // The answers curl's own --retry calls passing.
        (_, Some("408" | "429" | "500" | "502" | "503" | "504")) => Ended::Dropped,
        (_, Some(_)) => Ended::Refused,
        // Write error (commonly disk full).
        (Some(23), _) => Ended::NoSpace,
        // No such host, no connection, cut short, timed out, TLS broke off, empty answer, send and receive, HTTP/2.
        (Some(6 | 7 | 16 | 18 | 28 | 35 | 52 | 55 | 56 | 92), _) => Ended::Dropped,
        _ => Ended::Refused,
    }
}

/// A download that was coming in and has gone quiet this long is dropped and carried on over a new
/// connection. (A try's first byte gets curl's 25 s: some networks check a file first.)
const QUIET: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 10 });
/// How long one download may take, tries and waits together.
const LONGEST_DOWNLOAD: Duration = Duration::from_secs(45 * 60);
/// A try got somewhere when the file is this much longer than it has ever been.
const FURTHER: u64 = 10_000;

/// How long Iris goes on without getting further, once it has tried twice.
const PATIENCE: Duration = Duration::from_secs(75);

/// The wait before the next try, after `idle` tries in a row that got nowhere, `stuck` since it last got
/// further. `None`: give up. Once some of the file has come, the connection is known to work, so it gets
/// more tries to come back.
fn wait_before_next(idle: u32, came: bool, stuck: Duration, so_far: Duration) -> Option<Duration> {
    let tries = if came { 5 } else { 3 };
    let enough = idle >= tries || (idle >= 2 && stuck >= PATIENCE) || so_far >= LONGEST_DOWNLOAD;
    (!enough).then(|| Duration::from_secs(1 << idle.saturating_sub(1)))
}

fn length_of(file: &Path) -> u64 {
    std::fs::metadata(file).map_or(0, |m| m.len())
}

/// Waits before the next try, or until Cancel.
fn pause(wait: Duration, cancelled: &dyn Fn() -> bool) {
    let from = Instant::now();
    while from.elapsed() < wait && !cancelled() {
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// curl's number for how it ended, and the site's answer.
type Numbers = (Option<i32>, Option<u16>);

/// Runs curl once, adding to what's in `to` (`carry_on`) or writing it from the start.
fn curl_once(url: &str, to: &Path, carry_on: bool, left: Duration, ctrl: Option<&DownloadControl>) -> (Ended, Numbers) {
    let mut cmd = curl_cmd();
    cmd.args(["--location", "--fail", "--silent", "--show-error"]);
    if carry_on {
        cmd.args(["--continue-at", "-"]);
    }
    // Every flag here is in the curl.exe of Windows 10's oldest builds (7.55): one it didn't know would fail them all.
    let child = cmd
        .args(["--connect-timeout", "15", "--speed-limit", "1000", "--speed-time", "25", "--max-time"])
        .arg(left.as_secs().max(1).to_string())
        .arg("--output")
        .arg(to)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(e) => return (Ended::Refused, (not_started(&e), None)),
    };
    if let Some(c) = ctrl {
        c.child_pid.store(child.id(), Ordering::SeqCst);
    }
    let mut len = length_of(to);
    let mut grew: Option<Instant> = None;
    let ended = loop {
        let done = child.try_wait();
        let now = length_of(to);
        if now != len {
            (len, grew) = (now, Some(Instant::now()));
        }
        if let Some(c) = ctrl {
            // Never backwards, even when the server makes Iris start again.
            c.downloaded.fetch_max(now, Ordering::SeqCst);
        }
        match done {
            Ok(Some(status)) => {
                let mut said = String::new();
                if let Some(mut err) = child.stderr.take() {
                    use std::io::Read;
                    let _ = err.read_to_string(&mut said);
                }
                break (how_it_ended(status.code(), &said), (status.code(), site_answer(&said).and_then(|a| a.parse().ok())));
            }
            Ok(None) => {}
            Err(e) => break (Ended::Refused, (e.raw_os_error(), None)),
        }
        let quiet = grew.is_some_and(|t| t.elapsed() >= QUIET);
        if quiet || ctrl.is_some_and(|c| c.cancelled.load(Ordering::SeqCst)) {
            let _ = child.kill();
            let _ = child.wait();
            break (Ended::Dropped, (None, None));
        }
        std::thread::sleep(Duration::from_millis(120));
    };
    if let Some(c) = ctrl {
        c.child_pid.store(0, Ordering::SeqCst);
    }
    ended
}

/// Cancellable `curl` download with free-disk pre-check and real byte progress. One that stalls or drops
/// carries on from where it stopped, in this go and in the next: curl's own `--retry` starts from byte 0
/// again, so Iris does the retrying. Whether what came is good is not decided here but by the caller, on
/// the whole file (`find_verified_mac_app`, `update_win::fetch`).
pub(crate) fn curl_download_tracked(
    url: &str,
    to: &Path,
    free_disk: Option<u64>,
    ctrl: Option<&DownloadControl>,
    no_space_msg: &str,
) -> Result<(), Halt> {
    download_with_wait(url, to, free_disk, ctrl, no_space_msg, pause)
}

// Exercise real curl requests in tests without sleeping through the retry schedule.
fn download_with_wait(
    url: &str,
    to: &Path,
    mut free_disk: Option<u64>,
    ctrl: Option<&DownloadControl>,
    no_space_msg: &str,
    mut wait_for_retry: impl FnMut(Duration, &dyn Fn() -> bool),
) -> Result<(), Halt> {
    const OFFLINE: &str = "Couldn't reach GitHub. Check your connection and try again.";
    let cancelled = || ctrl.is_some_and(|c| c.cancelled.load(Ordering::SeqCst));
    // Which file the part on disk is of, kept beside it for the next go.
    let tag_file = to.with_extension("tag");
    let started = Instant::now();
    // The longest the file has been, once it's known what was left of an earlier go.
    let mut longest: Option<u64> = None;
    let (mut idle, mut came, mut can_carry_on, mut further) = (0, false, true, started);
    let mut began_again = false;
    let mut tries = 0;
    // The last go's numbers, for a download that's given up.
    let mut last: Numbers;
    loop {
        if cancelled() {
            return Err(Halt::called_off());
        }
        // Asked before every try: GitHub's storage ignores `If-Range`, so only its tag tells whether the
        // rest is still the rest of the same file.
        let offered = curl_offered(url, ctrl);
        if cancelled() {
            return Err(Halt::called_off());
        }
        if let Ok(offered) = &offered {
            if let Some(free) = free_disk.take() {
                let need = offered.len.map_or(250 * 1024 * 1024, |t| t.saturating_mul(3).max(250 * 1024 * 1024));
                if free < need {
                    return Err(Halt::new(UpdateWhy::NoRoom, no_space_msg).with_free(Some(free)));
                }
            }
            let kept = std::fs::read_to_string(&tag_file).ok();
            let another = matches!((&kept, &offered.tag), (Some(a), Some(b)) if a != b);
            let start_over = another || offered.len.is_some_and(|len| length_of(to) > len);
            if start_over {
                let _ = std::fs::remove_file(to);
                longest = None;
            }
            if let Some(tag) = offered.tag.as_ref().filter(|t| kept.as_ref() != Some(t)) {
                let _ = std::fs::write(&tag_file, tag);
            }
            let have = length_of(to);
            let best = *longest.get_or_insert(have);
            if let Some(c) = ctrl {
                // A length that's only learned after a while mustn't pull the bar back from the 8% it stands at
                // without one (`progress_fraction`).
                let shown = c.downloaded.load(Ordering::SeqCst);
                if let Some(len) = offered.len
                    && (c.total.load(Ordering::SeqCst) > 0 || shown == 0 || shown * 12 >= len)
                {
                    c.total.store(len, Ordering::SeqCst);
                    c.downloaded.fetch_min(len, Ordering::SeqCst);
                }
                c.downloaded.fetch_max(have, Ordering::SeqCst);
            }
            // `start_over` again: Windows keeps a file that a virus checker is reading.
            let carry_on = can_carry_on && have > 0 && !start_over;
            let whole = |len: u64| offered.len.is_none_or(|all| all == len);
            let (ended, numbers) = if carry_on && offered.len == Some(have) {
                (Ended::Whole, (None, None))
            } else {
                tries += 1;
                if let Some(c) = ctrl {
                    c.tries.store(tries, Ordering::SeqCst);
                }
                curl_once(url, to, carry_on, LONGEST_DOWNLOAD.saturating_sub(started.elapsed()), ctrl)
            };
            if cancelled() {
                return Err(Halt::called_off());
            }
            last = numbers;
            if ended != Ended::Whole {
                record::say(Line::UpdateTry { number: numbers.0, answer: numbers.1, tries });
            }
            match ended {
                // One from the start has had its length checked by curl. One pieced together hasn't: curl
                // also says it's done when the server has no more to send.
                Ended::Whole if !carry_on || whole(length_of(to)) => return Ok(()),
                Ended::Whole | Ended::FromTheStart if carry_on => {
                    can_carry_on = false;
                    let _ = std::fs::remove_file(to);
                    // Measured from nothing again, so what comes now counts. Once: with a server that never
                    // sends just the rest, a line that always breaks would look like getting further for ever.
                    if !std::mem::replace(&mut began_again, true) {
                        longest = Some(0);
                    }
                    continue;
                }
                Ended::NoSpace => return Err(Halt::new(UpdateWhy::NoRoom, no_space_msg).numbered(numbers.0)),
                // What's there now came from the start, so the next try can ask for the rest of it.
                Ended::Dropped => can_carry_on = true,
                _ => return Err(Halt::new(UpdateWhy::NoDownload, OFFLINE).numbered(numbers.0)),
            }
            let now = length_of(to);
            if now >= best + FURTHER {
                (longest, idle, came, further) = (Some(now), 0, true, Instant::now());
            } else {
                idle += 1;
            }
        } else {
            last = (offered.err().flatten(), None);
            idle += 1;
        }
        let Some(wait) = wait_before_next(idle, came, further.elapsed(), started.elapsed()) else {
            return Err(Halt::new(UpdateWhy::NoDownload, OFFLINE).numbered(last.0));
        };
        wait_for_retry(wait, &cancelled);
    }
}

// MARK: - Platform fetch, verify, and atomic handoff

#[cfg(windows)]
fn fetch_and_verify_platform(
    url: &str,
    target: &str,
    installed: &str,
    ctrl: DownloadControl,
) -> Result<PathBuf, Halt> {
    let (setup, _ver) = crate::update_win::fetch(url, installed, Some(target), Some(&ctrl))?;
    Ok(setup)
}

#[cfg(windows)]
fn launch_platform(target: &str, from_version: &str, setup: &Path) -> Result<std::process::Child, Halt> {
    crate::update_win::reverify_staged(setup, target, from_version).map_err(|unfit| throw_away_staged(&staged_dir(target), unfit))?;
    let mut local = LocalUpdateState::load();
    local.pending_update = Some(PendingUpdate {
        from_version: from_version.into(),
        target_version: target.into(),
        started_epoch: update_feed::now_epoch(),
        previous_backup: None,
    });
    let _ = local.save();
    crate::update_win::launch(setup, std::process::id(), &update_feed::result_path())
}

#[cfg(not(windows))]
fn fetch_and_verify_platform(
    url: &str,
    target: &str,
    _installed: &str,
    ctrl: DownloadControl,
) -> Result<PathBuf, Halt> {
    const BROKEN: &str = "The download wasn't a whole Iris, so nothing changed.";
    const NO_SPACE: &str = "Not enough free space on this Mac to download the update.";

    if is_app_translocated() {
        return Err(Halt::new(UpdateWhy::NotInApplications, "Move Iris to Applications first so it can update itself, or download the new copy."));
    }
    let current = crate::updater::current_app_path().ok_or_else(|| Halt::new(UpdateWhy::NotInApplications, "Iris couldn't find its own app folder."))?;
    let ver_dir = update_feed::cache_root().join(format!("v-{target}"));
    std::fs::create_dir_all(&ver_dir).map_err(|e| Halt::new(UpdateWhy::NoFolder, "Iris couldn't make room for the download.").numbered(e.raw_os_error()))?;
    let zip = ver_dir.join("Iris.zip");
    let unpacked = ver_dir.join("unpacked");
    let verified_marker = ver_dir.join(".verified");

    // Reuse already verified unpacked app if present.
    if verified_marker.exists()
        && let Ok(new_app) = find_verified_mac_app(&unpacked, target, &current)
    {
        return Ok(new_app);
    }

    let _ = std::fs::remove_file(&verified_marker);
    let _ = std::fs::remove_dir_all(&unpacked);

    curl_download_tracked(url, &zip, mac_free_disk_bytes(&ver_dir), Some(&ctrl), NO_SPACE)?;
    if ctrl.cancelled.load(Ordering::SeqCst) {
        return Err(Halt::called_off());
    }

    ctrl.verifying.store(true, Ordering::SeqCst);
    run_cmd_cancellable("/usr/bin/ditto", &["-x", "-k", zip.to_str().unwrap_or_default(), unpacked.to_str().unwrap_or_default()], Some(&ctrl))
        .map_err(|halt| if halt.why.is_none() { halt } else { not_whole(&zip, &unpacked, Halt { words: BROKEN.into(), ..halt }) })?;
    if ctrl.cancelled.load(Ordering::SeqCst) {
        let _ = std::fs::remove_dir_all(&unpacked);
        return Err(Halt::called_off());
    }
    let new_app = find_verified_mac_app(&unpacked, target, &current).map_err(|unfit| match unfit {
        Unfit::Bad(why) => not_whole(&zip, &unpacked, why),
        fine => fine.why(),
    })?;
    if ctrl.cancelled.load(Ordering::SeqCst) {
        let _ = std::fs::remove_dir_all(&unpacked);
        return Err(Halt::called_off());
    }
    let _ = run_cmd("/usr/bin/xattr", &["-dr", "com.apple.quarantine", new_app.to_str().unwrap_or_default()]);
    let _ = std::fs::write(&verified_marker, format!("{target}\n"));
    let _ = std::fs::remove_file(&zip);
    Ok(new_app)
}

#[cfg(not(windows))]
fn run_cmd_cancellable(bin: &str, args: &[&str], ctrl: Option<&DownloadControl>) -> Result<String, Halt> {
    if ctrl.is_some_and(|c| c.cancelled.load(Ordering::SeqCst)) {
        return Err(Halt::called_off());
    }
    let failed = |number| Halt::new(UpdateWhy::NotWhole, "").numbered(number);
    let mut child = Command::new(bin)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| failed(e.raw_os_error()))?;
    if let Some(c) = ctrl {
        c.child_pid.store(child.id(), Ordering::SeqCst);
    }
    let out = loop {
        if ctrl.is_some_and(|c| c.cancelled.load(Ordering::SeqCst)) {
            let _ = child.kill();
            let _ = child.wait();
            if let Some(c) = ctrl {
                c.child_pid.store(0, Ordering::SeqCst);
            }
            return Err(Halt::called_off());
        }
        match child.try_wait() {
            Ok(Some(_)) => {
                if let Some(c) = ctrl {
                    c.child_pid.store(0, Ordering::SeqCst);
                }
                break child.wait_with_output().map_err(|e| failed(e.raw_os_error()))?;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(40)),
            Err(e) => {
                if let Some(c) = ctrl {
                    c.child_pid.store(0, Ordering::SeqCst);
                }
                return Err(failed(e.raw_os_error()));
            }
        }
    };
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(failed(out.status.code()))
    }
}

/// What was just downloaded is no good: it's deleted. A whole-length `Iris.zip` left there is one curl
/// takes as finished (the server has no more of it to send), so every Try again unpacked the same one.
#[cfg(not(windows))]
fn not_whole(zip: &Path, unpacked: &Path, why: Halt) -> Halt {
    let _ = std::fs::remove_file(zip);
    let _ = std::fs::remove_dir_all(unpacked);
    why
}

#[cfg(not(windows))]
fn find_verified_mac_app(unpacked: &Path, target: &str, current: &Path) -> Result<PathBuf, Unfit> {
    const BROKEN: &str = "The download wasn't a whole Iris, so nothing changed.";
    const SIGNER: &str = "The download isn't signed like this Iris, so nothing changed.";
    let broken = || Unfit::Bad(Halt::new(UpdateWhy::NotWhole, BROKEN));

    let Some(ours) = plist_value(current, "CFBundleIdentifier") else {
        return Err(Unfit::CantUse(Halt::new(UpdateWhy::NotInApplications, "Iris couldn't find its own app folder.")));
    };
    let apps: Vec<_> = std::fs::read_dir(unpacked)
        .map_err(|_| broken())?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "app"))
        .collect();
    let [new] = apps.as_slice() else {
        return Err(broken());
    };
    let same_app = plist_value(new, "CFBundleIdentifier") == Some(ours);
    let version = plist_value(new, "CFBundleShortVersionString").unwrap_or_default();
    if !same_app || SemVer::parse(&version) != SemVer::parse(target) {
        return Err(broken());
    }
    // Never install a build requiring a newer macOS than this Mac runs.
    if let Some(min_os) = plist_value(new, "LSMinimumSystemVersion")
        && !update_policy::meets_min_os(update_feed::current_os_version(), Some(&min_os))
    {
        return Err(Unfit::CantUse(Halt::new(UpdateWhy::NeedsNewerSystem, format!("The new Iris needs macOS {min_os} or later, so nothing changed."))));
    }
    let new_s = new.to_str().unwrap_or_default();
    run_cmd("/usr/bin/codesign", &["--verify", "--deep", "--strict", new_s]).map_err(|_| broken())?;
    // From here to `req`, about this Iris: the download has done nothing wrong yet.
    let ours_unsigned = || Unfit::CantUse(Halt::new(UpdateWhy::NotSigned, SIGNER));
    let shown = run_cmd("/usr/bin/codesign", &["--display", "--requirements", "-", current.to_str().unwrap_or_default()])
        .map_err(|_| ours_unsigned())?;
    let req = shown
        .lines()
        .find_map(|l| l.strip_prefix("designated => "))
        .ok_or_else(ours_unsigned)?;
    if req.starts_with("cdhash") {
        return Err(ours_unsigned());
    }
    run_cmd("/usr/bin/codesign", &["--verify", &format!("-R={req}"), new_s]).map_err(|_| Unfit::Bad(Halt::new(UpdateWhy::NotSigned, SIGNER)))?;
    Ok(new.clone())
}

#[cfg(not(windows))]
fn launch_platform(target: &str, from_version: &str, new_app: &Path) -> Result<(), Halt> {
    let current = crate::updater::current_app_path().ok_or_else(|| Halt::new(UpdateWhy::NotInApplications, "Iris couldn't find its own app folder."))?;
    let parent = current.parent().ok_or_else(|| Halt::new(UpdateWhy::NotInApplications, "Iris couldn't find its Applications folder."))?;

    // Re-verify right before handoff.
    find_verified_mac_app(new_app.parent().unwrap_or(new_app), target, &current)
        .map_err(|unfit| throw_away_staged(&staged_dir(target), unfit))?;

    // Stage and back up beside `Iris.app` on the SAME filesystem so both directory swaps are atomic renames.
    let staged_beside = parent.join(format!(".Iris-update-stage-{}.app", std::process::id()));
    let _ = std::fs::remove_dir_all(&staged_beside);
    run_cmd("/usr/bin/ditto", &[new_app.to_str().unwrap_or_default(), staged_beside.to_str().unwrap_or_default()])
        .map_err(|_| Halt::new(UpdateWhy::HelperNotReady, "Iris couldn't prepare the new copy in Applications.").with_free(mac_free_disk_bytes(parent)))?;

    let backup = parent.join(format!(".Iris-previous-{from_version}.app"));
    let result_file = update_feed::result_path();
    let _ = std::fs::remove_file(&result_file);

    let mut local = LocalUpdateState::load();
    local.pending_update = Some(PendingUpdate {
        from_version: from_version.into(),
        target_version: target.into(),
        started_epoch: update_feed::now_epoch(),
        previous_backup: Some(backup.display().to_string()),
    });
    let _ = local.save();

    let log = std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
        .join("Library/Logs/Iris-update.log");

    let started = Command::new("/bin/zsh")
        .arg("-c")
        .arg(format!("nohup /bin/zsh -c {} iris-update \"$@\" >> \"$0\" 2>&1 &", shell_quote(swap_script_v2())))
        .arg(&log)
        .arg(std::process::id().to_string())
        .arg(&current)
        .arg(&staged_beside)
        .arg(&backup)
        .arg(&result_file)
        .spawn();

    match started {
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            Ok(())
        }
        Err(e) => {
            let _ = std::fs::remove_dir_all(&staged_beside);
            Err(Halt::new(UpdateWhy::HelperBlocked, "Iris couldn't start installing. Try again.").numbered(e.raw_os_error()))
        }
    }
}

/// Hardened macOS swap script:
/// 1. Waits up to 25 s for `pid` to exit; if still alive, writes `quit-timeout` result & aborts cleanly.
/// 2. Keeps `$previous` backup on disk (the new Iris deletes it once boot health confirms after 15 s).
/// 3. Restores `$previous` if moving `$staged` into `$old` fails.
/// 4. Reopens `$old` quietly in the background (`open -g`), retried up to 4 times against LaunchServices `-600`.
#[cfg(not(windows))]
pub fn swap_script_v2() -> &'static str {
    r#"pid=$1; old=$2; staged=$3; previous=$4; result=$5
mkdir -p "$(dirname "$result")"
exited=0
for i in {1..250}; do
  if ! kill -0 "$pid" 2>/dev/null; then exited=1; break; fi
  sleep 0.1
done
if [[ "$exited" != "1" ]]; then
  echo "── $(date '+%Y-%m-%d %H:%M:%S') update aborted: Iris pid $pid did not exit"
  rm -rf "$staged"
  printf '{"ok":false,"stage":"quit-timeout","error":"Iris did not finish closing in time."}\n' > "$result"
  exit 1
fi
echo "── $(date '+%Y-%m-%d %H:%M:%S') swapping $staged into $old"
rm -rf "$previous"
if mv "$old" "$previous"; then
  if mv "$staged" "$old"; then
    echo "Installed. Keeping backup at $previous until new build confirms boot."
    printf '{"ok":true,"stage":"swap"}\n' > "$result"
  else
    echo "Update failed: couldn't move new Iris in. Restoring previous copy."
    mv "$previous" "$old"
    rm -rf "$staged"
    printf '{"ok":false,"stage":"swap","error":"Could not place the new Iris in Applications."}\n' > "$result"
  fi
else
  echo "Update failed: couldn't move old Iris aside. Nothing changed."
  rm -rf "$staged"
  printf '{"ok":false,"stage":"swap","error":"Could not move the current Iris aside."}\n' > "$result"
fi
for try in 1 2 3 4; do
  env -u IRIS_COMMIT -u IRIS_SOURCE_PATH -u SIGN_IDENTITY open -g "$old" 2>/dev/null && exit 0
  sleep 1
done
env -u IRIS_COMMIT -u IRIS_SOURCE_PATH -u SIGN_IDENTITY open -g "$old""#
}

#[cfg(not(windows))]
fn mac_free_disk_bytes(dir: &Path) -> Option<u64> {
    let out = Command::new("/bin/df").arg("-k").arg(dir).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let line = String::from_utf8_lossy(&out.stdout).lines().nth(1)?.to_string();
    let avail_kb: u64 = line.split_whitespace().nth(3)?.parse().ok()?;
    Some(avail_kb.saturating_mul(1024))
}

#[cfg(not(windows))]
fn run_cmd(cmd: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(cmd).args(args).output().map_err(|e| format!("{cmd}: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr))
    } else {
        Err(format!("{cmd}: {}", String::from_utf8_lossy(&out.stderr).trim()))
    }
}

#[cfg(not(windows))]
pub(crate) fn plist_value(app: &Path, key: &str) -> Option<String> {
    let plist = app.join("Contents/Info.plist");
    run_cmd("/usr/libexec/PlistBuddy", &["-c", &format!("Print :{key}"), plist.to_str()?])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

#[cfg(not(windows))]
fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::InstallPhase;
    #[cfg(not(windows))]
    use super::swap_script_v2;

    /// "Could not move the current Iris aside." was the script talking to itself.
    #[test]
    fn a_failed_update_is_told_in_plain_words() {
        for stage in ["swap", "quit-timeout", "inno", "", "something-new"] {
            let raw = "Could not move the current Iris aside.";
            let said = super::why_it_failed(serde_json::from_value(serde_json::json!({ "ok": false, "stage": stage, "error": raw })).ok()).words;
            assert!(!said.contains(raw) && said.contains("Try again") && said.contains("download"), "{stage}: {said}");
        }
        assert_eq!(super::why_it_failed(None).words, super::UNFINISHED);
        #[cfg(not(windows))]
        for stage in ["swap", "quit-timeout"] {
            assert!(super::swap_script_v2().contains(&format!("\"stage\":\"{stage}\"")), "the Mac's script still says {stage}");
        }
    }

    /// Iris closed to install an update, it failed, and once the first card about it had gone nothing but
    /// Settings said why. A quiet go at the download wiped one that had just happened, too.
    #[test]
    fn what_went_wrong_is_said_until_something_newer_happens() {
        use super::{InstallPhase, SemVer, said_on_page};
        let failed = |target: &str| InstallPhase::Failed { target: target.into(), message: super::TOO_SLOW.into(), manual_url: String::new() };
        let quiet = |staged_only| InstallPhase::Downloading { target: "0.16.0".into(), downloaded: 0, total: None, staged_only };
        let saved = InstallPhase::Staged { target: "0.16.0".into(), artifact: Default::default() };
        let offered = SemVer::parse("0.16.0");
        for now in [InstallPhase::Idle, quiet(true), saved] {
            assert_eq!(said_on_page(now.clone(), Some(failed("0.16.0")), offered.as_ref()), failed("0.16.0"), "{now:?}");
            assert_eq!(said_on_page(now.clone(), None, offered.as_ref()), now);
        }
        assert_eq!(said_on_page(quiet(false), Some(failed("0.16.0")), offered.as_ref()), quiet(false), "the person is trying again");
        assert_eq!(said_on_page(InstallPhase::Idle, Some(failed("0.15.0")), offered.as_ref()), InstallPhase::Idle, "of another version");
    }

    /// The main button is what the message says to do, and the other way is always there too.
    #[test]
    fn a_failed_update_leads_with_what_its_words_say() {
        assert_eq!(super::ways_on(super::BLOCKED), ("Download", "Try again"));
        for message in [super::TOO_SLOW, super::NOT_READY, super::UNFINISHED, super::DAMAGED, "Couldn't reach GitHub. Check your connection and try again."] {
            assert!(message.to_lowercase().contains("try again"), "{message}");
            assert_eq!(super::ways_on(message), ("Try again", "Download"), "{message}");
        }
    }

    /// A saved download that went bad on the disk was picked up again by every Try again. Thrown away, the
    /// next go downloads a new one. One the installer couldn't start is still good, and stays.
    #[test]
    fn a_damaged_download_is_not_picked_up_again() {
        let dir = std::env::temp_dir().join(format!("iris-staged-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        #[cfg(windows)]
        let saved = dir.join(crate::update_win::SETUP);
        #[cfg(not(windows))]
        let saved = dir.join("unpacked/Iris.app");
        std::fs::create_dir_all(saved.parent().unwrap()).unwrap();
        #[cfg(windows)]
        std::fs::write(&saved, "not an installer").unwrap();
        #[cfg(not(windows))]
        std::fs::create_dir_all(&saved).unwrap();
        std::fs::write(dir.join(".verified"), "0.16.0\n").unwrap();
        assert_eq!(super::staged_in(&dir), Some(saved.clone()));
        let busy = super::Unfit::CantUse(super::Halt::new(super::UpdateWhy::HelperNotReady, super::NOT_READY));
        assert_eq!(super::throw_away_staged(&dir, busy).words, super::NOT_READY, "Iris couldn't look at it");
        assert_eq!(super::staged_in(&dir), Some(saved.clone()), "so it stays");
        let said = super::throw_away_staged(&dir, super::Unfit::Bad(super::Halt::new(super::UpdateWhy::NotWhole, "test"))).words;
        assert_eq!(super::staged_in(&dir), None);
        assert!(!saved.exists(), "the damaged copy is gone, so the download doesn't carry on from it");
        assert_eq!(super::ways_on(&said).0, "Try again");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 0.15.0 didn't install, then 0.16.0 came out: its page said "Try again" about an update nobody had tried.
    #[test]
    fn a_failure_is_never_said_about_the_next_version() {
        let v = |s: &str| super::SemVer::parse(s).unwrap();
        assert!(super::is_old_news(Some("0.15.0"), Some(&v("0.16.0"))));
        assert!(super::is_old_news(Some("v0.15.0"), Some(&v("0.15.1"))));
        assert!(!super::is_old_news(Some("0.15.0"), Some(&v("0.15.0"))));
        assert!(!super::is_old_news(Some("0.15.0"), None), "offline: still what happened last");
        // Downloaded and put in place by hand after that: it's here, whatever failed.
        assert!(super::is_here("0.15.1", "0.15.1") && super::is_here("v0.15.1", "0.16.0"));
        assert!(!super::is_here("0.15.1", "0.15.0") && !super::is_here("0.15.1", "dev"));
        assert!(!super::is_old_news(None, Some(&v("0.15.0"))));
        assert!(super::sends_to_download(super::BLOCKED));
        assert!(!super::sends_to_download(super::TOO_SLOW));
        assert!(!super::sends_to_download(super::NOT_READY));
        assert!(!super::sends_to_download("Couldn't reach GitHub. Check your connection and try again."));
    }

    #[test]
    fn install_phase_progress_and_visibility() {
        let bg = InstallPhase::Downloading { target: "0.9.0".into(), downloaded: 10_000_000, total: Some(40_000_000), staged_only: true };
        assert!(!bg.is_user_visible_progress());
        assert!((bg.progress_fraction().unwrap() - 0.25).abs() < 0.01);

        let fg = InstallPhase::Downloading { target: "0.9.0".into(), downloaded: 20_000_000, total: Some(40_000_000), staged_only: false };
        assert!(fg.is_user_visible_progress());
        assert!(fg.is_cancellable());
        assert_eq!(fg.progress_caption().as_deref(), Some("20.0 of 40.0 MB"));

        // Monotonic progress start: 0 bytes before Content-Length doesn't jump backwards (0.02 -> 0.02).
        let start_unknown = InstallPhase::Downloading { target: "0.9.0".into(), downloaded: 0, total: None, staged_only: false };
        let start_known = InstallPhase::Downloading { target: "0.9.0".into(), downloaded: 0, total: Some(40_000_000), staged_only: false };
        assert!(start_unknown.progress_fraction().unwrap() <= start_known.progress_fraction().unwrap());

        // WaitingSafeToQuit is cancellable; Launching is NOT cancellable.
        let waiting = InstallPhase::WaitingSafeToQuit { target: "0.9.0".into(), reason: "Wait".into() };
        assert!(waiting.is_cancellable());
        let launching = InstallPhase::Launching { target: "0.9.0".into() };
        assert!(!launching.is_cancellable());
    }

    #[test]
    fn windows_launcher_gets_time_while_its_still_starting() {
        use super::{HELPER_PATIENCE, HelperStart, helper_start};
        use std::time::Duration;
        let s = Duration::from_secs;
        // Still starting: 27 s is what a starved PC took, well past the 6 s Iris used to give it.
        for waited in [s(0), s(7), s(27), s(60)] {
            assert_eq!(helper_start(false, true, waited), None, "{waited:?}");
        }
        // Started, however late, even if it has already ended or the wait is up.
        assert_eq!(helper_start(true, true, s(27)), Some(HelperStart::Started));
        assert_eq!(helper_start(true, false, s(1)), Some(HelperStart::Started));
        assert_eq!(helper_start(true, true, HELPER_PATIENCE), Some(HelperStart::Started));
        // Ended without starting: say so at once.
        assert_eq!(helper_start(false, false, s(0)), Some(HelperStart::Blocked));
        // Hangs: Iris gives up in the end.
        assert_eq!(helper_start(false, true, HELPER_PATIENCE), Some(HelperStart::TooSlow));
    }

    #[cfg(not(windows))]
    #[test]
    fn mac_swap_script_aborts_on_quit_timeout_and_uses_open_g() {
        let s = swap_script_v2();
        assert!(s.contains("quit-timeout"));
        assert!(s.contains("open -g"));
        assert!(!s.contains("rm -rf \"$previous\"\n    echo \"Installed"));
    }

    /// One connection each: what's asked goes to `asked`, and `answer` writes to it.
    fn server(answer: impl Fn(&str, Option<usize>, &mut std::net::TcpStream) + Send + 'static) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        use std::io::{BufRead, BufReader};
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/Iris.zip", port.local_addr().unwrap());
        let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = asked.clone();
        std::thread::spawn(move || {
            for mut to in port.incoming().flatten() {
                let head: Vec<String> = BufReader::new(&to).lines().map_while(Result::ok).take_while(|l| !l.is_empty()).collect();
                let Some(method) = head.first().and_then(|l| l.split(' ').next()) else { continue };
                let from = head.iter().find_map(|l| l.to_lowercase().strip_prefix("range: bytes=").and_then(|r| r.trim_end_matches('-').parse().ok()));
                log.lock().unwrap().push(from.map_or(method.to_string(), |n: usize| format!("{method} {n}")));
                answer(method, from, &mut to);
            }
        });
        (url, asked)
    }

    fn head(status: &str, len: usize, tag: &str) -> Vec<u8> {
        format!("HTTP/1.1 {status}\r\nContent-Length: {len}\r\nETag: \"{tag}\"\r\nConnection: close\r\n\r\n").into_bytes()
    }

    fn control() -> super::DownloadControl {
        super::DownloadControl {
            downloaded: Default::default(),
            total: Default::default(),
            verifying: Default::default(),
            tries: Default::default(),
            child_pid: Default::default(),
            cancelled: Default::default(),
        }
    }

    fn fetch(url: &str, name: &str, before: Option<(&[u8], &str)>, ctrl: &super::DownloadControl) -> (Result<(), super::Halt>, Vec<u8>) {
        fetch_with_wait(url, name, before, ctrl, |_, _| {})
    }

    fn fetch_with_wait(
        url: &str,
        name: &str,
        before: Option<(&[u8], &str)>,
        ctrl: &super::DownloadControl,
        wait: impl FnMut(std::time::Duration, &dyn Fn() -> bool),
    ) -> (Result<(), super::Halt>, Vec<u8>) {
        let dir = std::env::temp_dir().join(format!("iris-download-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("Iris.zip");
        if let Some((part, tag)) = before {
            std::fs::write(&file, part).unwrap();
            std::fs::write(dir.join("Iris.tag"), format!("\"{tag}\"")).unwrap();
        }
        let done = super::download_with_wait(url, &file, None, Some(ctrl), "no space", wait);
        let got = std::fs::read(&file).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&dir);
        (done, got)
    }

    fn some_file(seed: usize) -> Vec<u8> {
        (0..200_000).map(|i| (i * 7 + i / 256 + seed) as u8).collect()
    }

    /// A download that went quiet at 90% was fetched again from the first byte; one whose connection
    /// closed wasn't tried again at all.
    #[test]
    fn a_download_that_stops_carries_on_from_there() {
        use std::io::Write;
        for quiet in [false, true] {
            let file = some_file(0);
            let all = file.clone();
            let (url, asked) = server(move |method, from, to| {
                let from = from.unwrap_or(0);
                let part = format!("206 Partial Content\r\nContent-Range: bytes {from}-{}/{}", all.len() - 1, all.len());
                let _ = to.write_all(&head(if from > 0 { &part } else { "200 OK" }, all.len() - from, "a"));
                if method == "HEAD" {
                } else if from > 0 {
                    let _ = to.write_all(&all[from..]);
                } else {
                    let _ = to.write_all(&all[..180_000]);
                    if quiet {
                        // Held open and silent for longer than the test: only Iris can end it.
                        let held = to.try_clone().unwrap();
                        std::thread::spawn(move || (std::thread::sleep(std::time::Duration::from_secs(20)), drop(held)));
                    }
                }
            });
            let ctrl = control();
            let (done, got) = fetch(&url, if quiet { "quiet" } else { "closed" }, None, &ctrl);
            assert_eq!((done, got == file), (Ok(()), true), "quiet: {quiet}");
            // A curl that's stopped takes the few KB it hadn't written yet with it.
            let asked = asked.lock().unwrap();
            let from = asked.last().and_then(|l| l.strip_prefix("GET ")?.parse::<usize>().ok());
            assert!(asked.len() == 4 && from.is_some_and(|n| (170_000..=180_000).contains(&n)), "quiet: {quiet}, {asked:?}");
            assert_eq!(ctrl.downloaded.load(super::Ordering::SeqCst), 200_000);
        }
    }

    /// Bytes of two files are never put together: not when the file changed since the last go, not when
    /// the server sends all of it whatever it's asked for. One that's all here isn't fetched again.
    #[test]
    fn a_download_only_carries_on_with_the_same_file() {
        use std::io::Write;
        let (old, new) = (some_file(3), some_file(0));
        for (name, part, tag, expect) in [
            ("changed", &old[..150_000], "old", &["HEAD", "GET"][..]),
            ("no-ranges", &new[..150_000], "a", &["HEAD", "GET 150000", "HEAD", "GET"]),
            ("too-long", &[old.as_slice(), &old].concat(), "a", &["HEAD", "GET"]),
            ("all-here", &new[..], "a", &["HEAD"]),
        ] {
            let all = new.clone();
            let (url, asked) = server(move |method, _, to| {
                let _ = to.write_all(&head("200 OK", all.len(), "a"));
                if method == "GET" {
                    let _ = to.write_all(&all);
                }
            });
            let (done, got) = fetch(&url, name, Some((part, tag)), &control());
            assert_eq!((done, got == new), (Ok(()), true), "{name}");
            assert_eq!(*asked.lock().unwrap(), expect, "{name}");
        }
    }

    /// The server wouldn't carry on with what was left of an earlier go, so Iris began again. Coming in
    /// well on a line that keeps breaking, it was still given up: it hadn't got as far as that earlier go.
    #[test]
    fn beginning_again_counts_from_nothing() {
        use std::io::Write;
        let file = some_file(0);
        let all = file.clone();
        let (url, asked) = server(move |method, from, to| {
            // GitHub's storage says this of a part it can't make sense of.
            if from == Some(150_000) {
                let _ = to.write_all(&head("416 Range Not Satisfiable", 0, "a"));
                return;
            }
            let from = from.unwrap_or(0);
            let part = format!("206 Partial Content\r\nContent-Range: bytes {from}-{}/{}", all.len() - 1, all.len());
            let _ = to.write_all(&head(if from > 0 { &part } else { "200 OK" }, all.len() - from, "a"));
            if method == "GET" {
                let _ = to.write_all(&all[from..all.len().min(from + 45_000)]);
            }
        });
        let (done, got) = fetch(&url, "again", Some((&file[..150_000], "a")), &control());
        assert_eq!((done, got == file), (Ok(()), true), "{:?}", asked.lock().unwrap());
    }

    /// The other way round: a server that never sends just the rest, on a line that always breaks at the
    /// same place, gets nowhere, however much of it comes each time. That's given up, not tried for 45 minutes.
    #[test]
    fn beginning_again_and_again_is_given_up() {
        use std::io::Write;
        let ctrl = control();
        let (all, stop) = (some_file(0), ctrl.cancelled.clone());
        let begun = std::sync::atomic::AtomicUsize::new(0);
        let (url, asked) = server(move |method, from, to| {
            if from.is_some() {
                let _ = to.write_all(&head("416 Range Not Satisfiable", 0, "a"));
                return;
            }
            let _ = to.write_all(&head("200 OK", all.len(), "a"));
            if method == "GET" {
                let _ = to.write_all(&all[..60_000]);
                // Enough: it would go on.
                stop.store(begun.fetch_add(1, super::Ordering::SeqCst) >= 12, super::Ordering::SeqCst);
            }
        });
        let mut waits = Vec::new();
        let said = fetch_with_wait(&url, "for-ever", None, &ctrl, |wait, _| waits.push(wait.as_secs())).0.unwrap_err();
        assert_eq!(waits, [1, 1, 1, 2, 4, 8]);
        assert!(said.words.starts_with("Couldn't reach GitHub"), "{said:?} {:?}", asked.lock().unwrap());
    }

    /// "Couldn't reach GitHub" hid a page that was gone, a full disk and a blocked line alike.
    #[test]
    fn the_record_has_the_numbers_of_a_download_that_never_came() {
        use crate::record::{Line, UpdateStep, UpdateWhy, take_for_test};
        use std::io::Write;
        take_for_test();
        let (url, _) = server(move |_, _, to| {
            let _ = to.write_all(&head("404 Not Found", 0, "a"));
        });
        let halt = fetch(&url, "gone", None, &control()).0.unwrap_err();
        let lines: Vec<Line> = take_for_test().into_iter().map(|e| e.line).collect();
        assert!(matches!(lines[..], [Line::UpdateTry { number: Some(22 | 56), answer: Some(404), tries: 1 }]), "{lines:?}");
        assert!(matches!(halt.line("0.17.0", UpdateStep::Downloading), Line::UpdateFailed { why: UpdateWhy::NoDownload, number: Some(22 | 56), .. }));

        let halt = fetch("http://127.0.0.1:1/Iris.zip", "nobody", None, &control()).0.unwrap_err();
        assert_eq!((halt.why, halt.number), (Some(UpdateWhy::NoDownload), Some(7)), "no connection");
        assert_eq!(super::Halt::called_off().line("0.17.0", UpdateStep::Downloading), Line::Dropped, "Cancel is no failure");
    }

    #[test]
    fn cancel_is_heard_between_two_tries() {
        let ctrl = control();
        let mut waits = 0;
        let (result, _) = fetch_with_wait("http://127.0.0.1:1/Iris.zip", "cancel", None, &ctrl, |_, cancelled| {
            waits += 1;
            assert!(!cancelled());
            ctrl.cancelled.store(true, super::Ordering::SeqCst);
            assert!(cancelled());
        });
        assert_eq!(result, Err(super::Halt::called_off()));
        assert_eq!(waits, 1);

        // The real wait must check for Cancel again after sleeping.
        let polls = std::cell::Cell::new(0);
        super::pause(std::time::Duration::from_secs(1), &|| {
            polls.set(polls.get() + 1);
            polls.get() == 2
        });
        assert_eq!(polls.get(), 2);
    }

    #[test]
    fn only_a_lost_connection_or_a_busy_server_is_tried_again() {
        use super::{Ended, how_it_ended, wait_before_next};
        let said = |code: u16| format!("curl: (22) The requested URL returned error: {code}");
        for (code, stderr, expect) in [
            (Some(0), String::new(), Ended::Whole),
            (Some(6), String::new(), Ended::Dropped),
            (Some(18), String::new(), Ended::Dropped),
            (Some(28), String::new(), Ended::Dropped),
            (Some(22), said(503), Ended::Dropped),
            (Some(22), said(404), Ended::Refused),
            (Some(22), said(416), Ended::FromTheStart),
            (Some(56), said(404), Ended::Refused),
            (Some(56), said(416), Ended::FromTheStart),
            (Some(56), said(503), Ended::Dropped),
            (Some(56), "curl: (56) Recv failure: Connection reset by peer".into(), Ended::Dropped),
            (Some(33), String::new(), Ended::FromTheStart),
            (Some(23), String::new(), Ended::NoSpace),
            (Some(60), String::new(), Ended::Refused),
            (Some(2), String::new(), Ended::Refused),
            (None, String::new(), Ended::Refused),
        ] {
            assert_eq!(how_it_ended(code, &stderr), expect, "{code:?} {stderr}");
        }
        let s = std::time::Duration::from_secs;
        let waits = |came, each| (0..).map_while(|idle| wait_before_next(idle, came, s(each * idle as u64), s(0))).map(|w| w.as_secs()).collect::<Vec<_>>();
        assert_eq!((waits(false, 0), waits(true, 0)), (vec![1, 1, 2], vec![1, 1, 2, 4, 8]), "said no at once");
        assert_eq!((waits(false, 41), waits(true, 26)), (vec![1, 1], vec![1, 1, 2]), "not a word for a while each time");
        assert_eq!(wait_before_next(1, true, s(600), s(600)), Some(s(1)), "never after a single try");
        assert_eq!(wait_before_next(0, true, s(0), super::LONGEST_DOWNLOAD), None, "however well it's going");
    }

    /// GitHub sends people on to its storage: only the last answer is about the file.
    #[test]
    fn what_the_server_has_is_read_from_its_last_answer() {
        let moved = "HTTP/2 302 \r\ncontent-length: 7\r\netag: \"hop\"\r\n\r\n";
        let offered = |s: &str| (super::Offered::read(s).len, super::Offered::read(s).tag);
        assert_eq!(offered(&format!("{moved}HTTP/2 200 \r\nETag: \"0x8D\"\r\nContent-Length: 22018184\r\n\r\n")), (Some(22_018_184), Some("\"0x8D\"".into())));
        assert_eq!(offered(&format!("{moved}HTTP/2 200 \r\n\r\n")), (None, None));
    }
}
