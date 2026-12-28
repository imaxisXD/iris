//! Background update policy watcher, sleep/wake scheduler, crash-loop boot confirmation,
//! pre-staging trigger, hidden-flower override for Hard updates, and fullscreen-safe ambient
//! notifications.
//!
//! Deliberately separate from `updater::State` (which drives the manual butterfly animation and
//! slip auto-turn): a background check never flashes "Looking…", never interrupts an active
//! download, and never turns the slip's page.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui::*;

use crate::textbridge::under_test;
use crate::update_feed::{self, CheckOutcome, LocalUpdateState};
use crate::update_install::{self, StartupReport};
use crate::update_policy::{
    self, Ambient, GatePolicy, Posture, PostureInput, Verdict,
};

/// Set by the macOS `NSWorkspaceDidWakeNotification` observer; polled by the scheduler heartbeat.
static WOKE_FROM_SLEEP: AtomicBool = AtomicBool::new(false);
/// Single-flight guard for `pre_gate_recheck` so rapid double-presses never stack overlapping fetches.
static PRE_GATE_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

/// Background watcher state observed by the slip, Settings, tray tooltip, and invocation gate.
pub struct WatchState {
    pub verdict: Verdict,
    pub posture: Posture,
    pub online_reachable: bool,
    pub feed_cached_at_epoch: Option<u64>,
    /// When GitHub last answered, for Settings to say.
    last_answer: Option<u64>,
    pub last_install_error: Option<String>,
    /// The version `last_install_error` is about.
    failed_version: Option<String>,
    pub checking: bool,
    pub crash_loop: bool,
    pub just_updated: bool,
    /// Set when a launch/wake check came while setup was incomplete (or `brain` hadn't said which
    /// models are on disk yet): still owed, and run by `on_brain_ready` or the first heartbeat
    /// after setup completes.
    pub deferred_boot_check: bool,
    /// The check under way is an hourly one, not one at a start, a wake or a press.
    hourly: bool,
    /// The version last downloaded ahead of time, or tried, and when.
    quiet_try: Option<(update_policy::SemVer, u64)>,
    /// Under test: overrides the verdict via control socket (`update-policy <mode>`).
    pub test_override: Option<Verdict>,
    /// Under test: pretends offline for bypass testing (`update-offline on|off`).
    pub test_offline: bool,
    _watch_install: Subscription,
}

struct Handle(Entity<WatchState>);
impl Global for Handle {}

pub fn state(cx: &mut App) -> Entity<WatchState> {
    if let Some(h) = cx.try_global::<Handle>() {
        return h.0.clone();
    }
    let install_st = update_install::state(cx);
    let e = cx.new(|cx| {
        let sub = cx.observe(&install_st, |v: &mut WatchState, inst, cx| {
            v.recompute(cx);
            // Taken back while it was being installed: the answer that named it was kept until now.
            if matches!(inst.read(cx).phase, update_install::InstallPhase::Idle) {
                cx.defer(crate::updater::forget_an_older_answer);
            }
            // Safety net: if a user-initiated install fails while no update surface is visible
            // (for example, started from the menu bar slip that later closed), show the actionable
            // Update Card instead of swallowing the failure silently.
            if let update_install::InstallPhase::Failed { target, message, manual_url } = inst.read(cx).phase.clone()
                && !crate::update_gate::is_open()
                && !crate::update_gate::is_card_open()
                && !crate::live_slip::is_open()
                && !crate::live_settings::is_open_on(crate::settings::Page::Updates)
            {
                let parsed = update_policy::SemVer::parse(&target);
                cx.defer(move |cx| {
                    // A newer Iris came out meanwhile: it isn't the one that failed.
                    let theirs = matches!(update_install::phase_on_page(cx), update_install::InstallPhase::Failed { .. });
                    if theirs && !is_fullscreen_or_presenting() && !is_locked_or_asleep() {
                        crate::update_gate::open_failure_card(parsed, message, manual_url, cx);
                    }
                });
            }
            cx.notify();
        });
        WatchState {
            verdict: Verdict::Unknown,
            posture: Posture::quiet(),
            online_reachable: true,
            feed_cached_at_epoch: None,
            last_answer: None,
            last_install_error: None,
            failed_version: None,
            checking: false,
            crash_loop: false,
            just_updated: false,
            deferred_boot_check: false,
            hourly: false,
            quiet_try: None,
            test_override: None,
            test_offline: false,
            _watch_install: sub,
        }
    });
    cx.set_global(Handle(e.clone()));
    e
}

pub fn verdict(cx: &App) -> Verdict {
    cx.try_global::<Handle>()
        .map_or(Verdict::Unknown, |h| h.0.read(cx).verdict.clone())
}

pub fn posture(cx: &App) -> Posture {
    cx.try_global::<Handle>()
        .map_or_else(Posture::quiet, |h| h.0.read(cx).posture.clone())
}

pub fn last_install_error(cx: &App) -> Option<String> {
    cx.try_global::<Handle>()
        .and_then(|h| h.0.read(cx).last_install_error.clone())
}

/// The update Iris closed for, when it came back without it (`last_install_error`), as the failure it is.
pub fn failure_before_this_start(cx: &App) -> Option<update_install::InstallPhase> {
    let v = cx.try_global::<Handle>()?.0.read(cx);
    let target = v.failed_version.clone().or_else(|| v.verdict.target().map(ToString::to_string))?;
    let manual_url = update_policy::SemVer::parse(&target).map_or_else(|| crate::updater::RELEASES.into(), |t| update_policy::release_page_url(&t));
    Some(update_install::InstallPhase::Failed { target, message: v.last_install_error.clone()?, manual_url })
}

/// Clears any stale in-memory post-relaunch install error (e.g. when starting a fresh manual check
/// or once the feed confirms Iris is up to date).
pub fn clear_install_error(cx: &mut App) {
    let st = state(cx);
    st.update(cx, |v, cx| {
        if v.last_install_error.take().is_some() {
            cx.notify();
        }
    });
}

pub fn has_pending_update(cx: &App) -> bool {
    let v = verdict(cx);
    v.target().is_some() || v.is_hard()
}

pub fn is_crash_loop(cx: &App) -> bool {
    cx.try_global::<Handle>().is_some_and(|h| h.0.read(cx).crash_loop)
}

pub fn state_checking(cx: &App) -> bool {
    cx.try_global::<Handle>().is_some_and(|h| h.0.read(cx).checking)
}

impl WatchState {
    fn recompute(&mut self, cx: &App) {
        let auto_check_enabled = crate::app::with_settings(|s| s.auto_check_updates);
        let local = LocalUpdateState::load();
        let setup_complete = crate::live_setup::progress(cx).is_complete();
        let is_release = update_feed::is_release_build() || self.test_override.is_some();
        let can_replace = update_install::can_self_update();
        let translocated = update_install::is_app_translocated();
        let staged = self.verdict.target().is_some_and(|t| update_install::is_staged_for(t, cx));
        let failures = self.verdict.target().map_or(0, |t| local.failures_for(t));
        let online_known_offline = self.test_offline || !self.online_reachable;

        self.posture = update_policy::decide_posture(&PostureInput {
            verdict: &self.verdict,
            auto_check_enabled,
            setup_complete,
            is_release_build: is_release,
            can_replace,
            app_translocated: translocated,
            staged_for_target: staged,
            online_known_offline,
            failed_install_attempts: failures,
            feed_cached_at_epoch: self.feed_cached_at_epoch,
            now_epoch: update_feed::now_epoch(),
            last_soft_nudge_epoch: local.last_soft_nudge_epoch,
            last_hard_nudge_epoch: local.last_hard_nudge_epoch,
            last_nudged_version: local.last_nudged_version.as_deref(),
            snoozed_version: local.snoozed_version.as_deref(),
            snoozed_until_epoch: local.snoozed_until_epoch,
        });
    }
}

/// Initializes the update watcher at app startup: reconciles post-update state & crash-loop
/// strikes, loads any verified cached policy, installs wake hooks, schedules the 15 s boot-health
/// confirmation, and starts the background wall-clock scheduler (release builds only).
pub fn init(cx: &mut App) -> StartupReport {
    let report = update_install::reconcile_on_startup();
    let st = state(cx);
    let local = LocalUpdateState::load();

    // Seed from last verified cached policy (or sealed mock) immediately on launch.
    let initial_verdict = update_feed::mock_verdict_from_env().unwrap_or_else(|| {
        if update_feed::is_release_build() {
            local
                .verified_cached_policy()
                .map(|p| {
                    update_policy::evaluate(
                        &p,
                        update_policy::current_platform(),
                        &crate::updater::version(),
                        update_feed::current_os_version(),
                    )
                })
                .unwrap_or(Verdict::Unknown)
        } else {
            Verdict::Unknown
        }
    });

    st.update(cx, |v, cx| {
        v.verdict = initial_verdict;
        v.feed_cached_at_epoch = local.cached_at_epoch;
        v.last_answer = local.last_answer();
        v.failed_version = local.failed_install_version.clone();
        v.last_install_error = report.failed_message.clone().or(local.last_install_error.clone())
            .filter(|_| !update_install::is_old_news(v.failed_version.as_deref(), v.verdict.target()));
        v.crash_loop = report.crash_loop;
        v.just_updated = report.just_updated;
        v.recompute(cx);
        cx.notify();
    });
    sync_flower_visibility(cx);

    // Surface any post-relaunch install failure once as an actionable Update Card so the user isn't
    // silently stuck on the old copy (and isn't relying on a 1-click-vanishing hint).
    if let Some(msg) = report.failed_message.clone() {
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = cx.update(|cx| {
                let target = verdict(cx).target().cloned();
                // A newer Iris came out meanwhile: it isn't the one that failed.
                let old_news = update_install::is_old_news(state(cx).read(cx).failed_version.as_deref(), target.as_ref());
                if !old_news && !is_fullscreen_or_presenting() && !is_locked_or_asleep() {
                    let manual = target
                        .as_ref()
                        .map(update_policy::release_page_url)
                        .unwrap_or_else(|| crate::updater::RELEASES.into());
                    crate::update_gate::open_failure_card(target, msg, manual, cx);
                }
            });
        })
        .detach();
    }

    // Confirm boot health after 15 s alive (clears crash-loop strikes and Mac previous-*.app backup).
    if update_feed::is_release_build() {
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_secs(15)).await;
            cx.background_executor()
                .spawn(async { update_install::confirm_boot_health() })
                .await;
            let _ = cx.update(|cx| {
                st.update(cx, |v, cx| {
                    v.crash_loop = false;
                    v.just_updated = false;
                    cx.notify();
                });
            });
        })
        .detach();
    }

    // Under test, keep the scheduler completely off unless a local 127.0.0.1 feed is configured
    // (`journeys.py:507` asserts a sealed Iris never contacts GitHub).
    let allow_scheduler = update_feed::is_release_build()
        && (!under_test() || update_feed::local_feed_url().is_some());
    if !allow_scheduler {
        return report;
    }

    install_wake_observer(cx.to_async());

    // Startup delay: 0 s right after an update or crash loop, else 20..45 s jitter so launch stays snappy.
    let initial_delay = if report.just_updated || report.crash_loop || update_feed::local_feed_url().is_some() {
        Duration::from_secs(0)
    } else {
        Duration::from_secs(20 + fastrand::u64(0..=25))
    };

    cx.spawn(async move |cx| {
        if !initial_delay.is_zero() {
            cx.background_executor().timer(initial_delay).await;
        }
        let _ = cx.update(|cx| maybe_check_if_due(true, cx));

        // Sleep until the actual next scheduled update check instead of polling every 60 s forever.
        // On macOS `NSWorkspaceDidWakeNotification` triggers `maybe_check_if_due(true, cx)` directly
        // on lid-open; on Windows we cap the sleep at 30 min as a coarse sleep/wake fallback.
        let mut last_tick_wall = update_feed::now_epoch();
        loop {
            let local = LocalUpdateState::load();
            let now = update_feed::now_epoch();
            let delay_secs = update_policy::next_check_delay(
                local.last_check_epoch,
                now,
                local.consecutive_failures,
                fastrand::f64(),
            );
            let sleep_secs = update_policy::watcher_sleep(delay_secs, cfg!(target_os = "macos"));
            cx.background_executor().timer(Duration::from_secs(sleep_secs)).await;
            let now_wall = update_feed::now_epoch();
            let wall_woke = update_policy::sleep_wake_detected(last_tick_wall.saturating_add(sleep_secs), now_wall);
            last_tick_wall = now_wall;
            let woke = WOKE_FROM_SLEEP.swap(false, Ordering::SeqCst) || wall_woke;
            let _ = cx.update(|cx| maybe_check_if_due(woke, cx));
        }
    })
    .detach();

    report
}

/// Checks the policy feed if wall-clock schedule says it's due (or on launch/wake after the short
/// ETag cooldown so newly pushed hard updates don't wait for the next hour).
fn maybe_check_if_due(allow_immediate_boot: bool, cx: &mut App) {
    if !crate::app::with_settings(|s| s.auto_check_updates) {
        return;
    }
    let st = state(cx);
    let setup_complete = crate::live_setup::progress(cx).is_complete();
    if !setup_complete && allow_immediate_boot {
        // Owed even when a crash loop lets the check through now: posture is quiet until setup is
        // known complete, so that check can't show its notice.
        st.update(cx, |v, _| v.deferred_boot_check = true);
    }
    if !setup_complete && !is_crash_loop(cx) {
        return;
    }
    if st.read(cx).checking || st.read(cx).test_override.is_some() {
        return;
    }
    let allow_immediate_boot = allow_immediate_boot || st.read(cx).deferred_boot_check;
    if setup_complete {
        st.update(cx, |v, _| v.deferred_boot_check = false);
    }
    let local = LocalUpdateState::load();
    let now = update_feed::now_epoch();
    let jitter = fastrand::f64();
    let delay = update_policy::next_check_delay(local.last_check_epoch, now, local.consecutive_failures, jitter);
    let just_updated = local.just_updated || st.read(cx).just_updated;
    let launch_or_wake_due = allow_immediate_boot
        && update_policy::launch_or_wake_check_due(
            local.last_check_epoch,
            local.cached_at_epoch.is_some(),
            just_updated,
            now,
        );
    if delay == 0 || launch_or_wake_due {
        st.update(cx, |v, _| v.hourly = !launch_or_wake_due);
        check_background(15, false, true, cx);
    } else if allow_immediate_boot {
        // Recent check (< 5 min): keep cached posture active and still deliver any due update card
        // (soft, recommended, or hard) if it hasn't been shown yet for this version.
        recompute_now(cx);
        maybe_start_staging(false, cx);
        if let Some(hard) = ambient_is_due(posture(cx).ambient) {
            show_ambient_nudge(hard, cx);
        }
    }
}

/// Runs a silent background feed check off the main thread, updating `WatchState`, pre-staging a
/// Hard fix when appropriate, and showing at most one passive daily hard hint.
pub fn check_background(timeout_secs: u64, force_fresh: bool, allow_ambient_hint: bool, cx: &mut App) {
    check_background_then(timeout_secs, force_fresh, allow_ambient_hint, cx, |_, _| {});
}

/// Like `check_background`, notifying observers while in flight and invoking `then` with the
/// outcome so callers like the Hard Update gate can show checking/offline/still-recalled feedback.
pub fn check_background_then(
    timeout_secs: u64,
    force_fresh: bool,
    allow_ambient_hint: bool,
    cx: &mut App,
    then: impl FnOnce(&CheckOutcome, &mut App) + 'static,
) {
    let st = state(cx);
    if st.read(cx).checking {
        return;
    }
    st.update(cx, |v, cx| {
        v.checking = true;
        cx.notify();
    });
    cx.spawn(async move |cx| {
        let outcome = cx
            .background_executor()
            .spawn(async move { update_feed::check_feed(timeout_secs, force_fresh) })
            .await;
        let _ = cx.update(|cx| {
            apply_outcome(outcome.clone(), allow_ambient_hint, cx);
            then(&outcome, cx);
        });
    })
    .detach();
}

/// Fast pre-gate re-check (2 s budget) right before blocking an invocation, so a retracted or
/// mistakenly flipped hard update clears within seconds instead of waiting for the next hour. With automatic
/// checks off it asks nobody ("it looks only when you ask"): the window it opens has Check again.
pub fn pre_gate_recheck(cx: &mut App, then: impl FnOnce(Verdict, Posture, &mut App) + 'static) {
    let st = state(cx);
    let looks_by_itself = crate::app::with_settings(|s| s.auto_check_updates);
    if !looks_by_itself || st.read(cx).test_override.is_some() || update_feed::mock_verdict_from_env().is_some() {
        recompute_now(cx);
        let (v, p) = (verdict(cx), posture(cx));
        return then(v, p, cx);
    }
    if PRE_GATE_IN_FLIGHT.swap(true, Ordering::SeqCst) {
        return;
    }
    cx.spawn(async move |cx| {
        let outcome = cx
            .background_executor()
            .spawn(async move { update_feed::check_feed(2, false) })
            .await;
        PRE_GATE_IN_FLIGHT.store(false, Ordering::SeqCst);
        let _ = cx.update(|cx| {
            apply_outcome(outcome, false, cx);
            let (v, p) = (verdict(cx), posture(cx));
            then(v, p, cx);
        });
    })
    .detach();
}

/// GitHub answered a check that didn't go through the feed.
pub fn answered(cx: &mut App) {
    let mut local = LocalUpdateState::load();
    local.last_other_answer_epoch = Some(update_feed::now_epoch());
    let _ = local.save();
    state(cx).update(cx, |v, cx| {
        v.last_answer = local.last_answer();
        cx.notify();
    });
}

/// How many seconds ago GitHub last answered. None if it never has, or if the clock has been set back
/// since and there's no telling.
pub fn last_answered(cx: &App) -> Option<u64> {
    let at = cx.try_global::<Handle>()?.0.read(cx).last_answer?;
    update_feed::now_epoch().checked_sub(at)
}

/// Applies a verified feed check result (used by both background watcher and manual Settings/slip check).
pub fn apply_outcome(outcome: CheckOutcome, allow_ambient_hint: bool, cx: &mut App) {
    let st = state(cx);
    let local = LocalUpdateState::load();
    st.update(cx, |v, cx| {
        v.checking = false;
        v.last_answer = local.last_answer();
        if v.test_override.is_none() {
            if outcome.verdict != Verdict::Unknown || v.verdict == Verdict::Unknown {
                v.verdict = outcome.verdict.clone();
            }
            v.online_reachable = outcome.online_reachable;
            v.feed_cached_at_epoch = local.cached_at_epoch;
            if matches!(v.verdict, Verdict::UpToDate) || update_install::is_old_news(v.failed_version.as_deref(), v.verdict.target()) {
                v.last_install_error = None;
            }
        }
        v.recompute(cx);
        cx.notify();
    });
    let failed = match update_install::phase(cx) {
        update_install::InstallPhase::Failed { target, .. } => Some(target),
        _ => None,
    };
    if matches!(verdict(cx), Verdict::UpToDate) || update_install::is_old_news(failed.as_deref(), verdict(cx).target()) {
        update_install::clear_failed(cx);
    }
    crate::updater::forget_an_older_answer(cx);

    sync_flower_visibility(cx);
    let hourly = st.update(cx, |v, _| std::mem::take(&mut v.hourly));
    maybe_start_staging(hourly, cx);

    if allow_ambient_hint {
        let p = posture(cx);
        if let Some(hard) = ambient_is_due(p.ambient) {
            show_ambient_nudge(hard, cx);
        }
    }
}

fn ambient_is_due(ambient: Ambient) -> Option<bool> {
    match ambient {
        Ambient::SoftNudge | Ambient::RecommendedNudge => Some(false),
        Ambient::HardNudge => Some(true),
        Ambient::Quiet | Ambient::Passive => None,
    }
}

/// Recomputes posture right now (e.g. after setup completes or a setting changes).
pub fn recompute_now(cx: &mut App) {
    let st = state(cx);
    st.update(cx, |v, cx| {
        v.recompute(cx);
        cx.notify();
    });
    sync_flower_visibility(cx);
}

/// Called once `iris-brain` answers `hello` with models on disk: recomputes cached update posture
/// (which `init` had to leave quiet before `brain` started), starts background staging if a cached
/// hard update needs it, and runs any immediate boot check that arrived before `brain` was ready.
pub fn on_brain_ready(cx: &mut App) {
    recompute_now(cx);
    maybe_start_staging(false, cx);
    if state(cx).read(cx).deferred_boot_check {
        maybe_check_if_due(true, cx);
    }
}

/// Called when the user toggles Settings › Updates › "Check for updates automatically".
/// Turning it OFF immediately silences all background behavior (including hard updates), cancels
/// any background staging, closes any active gate, and restores the user's menu bar icon preference.
pub fn on_auto_check_toggled(enabled: bool, cx: &mut App) {
    if !enabled {
        // Cancel background-only staging (leave user-initiated downloads alone).
        if matches!(
            update_install::phase(cx),
            update_install::InstallPhase::Downloading { staged_only: true, .. }
                | update_install::InstallPhase::Verifying { staged_only: true, .. }
        ) {
            update_install::cancel(cx);
        }
        crate::update_gate::close(cx);
        crate::update_gate::close_card(cx);
    }
    recompute_now(cx);
    if enabled && update_feed::is_release_build() {
        check_background(15, false, false, cx);
    }
}

/// Called after the user finishes a Replace / Quick Fix paste: the one surface every user sees
/// (even with hidden menu bar flower or Windows tray overflow). Shows at most 1 gentle soft note
/// per 7 days (or 1 hard hint per day), after the undo toast clears, never in fullscreen.
pub fn on_replace_finished(cx: &mut App) {
    let Some(hard) = ambient_is_due(posture(cx).ambient) else {
        return;
    };
    cx.spawn(async move |cx| {
        // Let the 2.4 s undo toast fade cleanly before showing an update card.
        cx.background_executor().timer(Duration::from_secs_f32(3.2 * crate::parts::slow())).await;
        let _ = cx.update(|cx| {
            // Skip if the user opened the panel or entered fullscreen meanwhile.
            if !crate::live::panel_up() && !crate::flow::is_busy() {
                show_ambient_nudge(hard, cx);
            }
        });
    })
    .detach();
}

/// Setup's Download click hook (`DESIGN.md:135`): before downloading a 4.5 GB model, checks the
/// policy feed once (3 s budget) so someone on a recalled build can update first. Single-flight
/// guarded so rapid clicks never stack duplicate feed checks or duplicate downloads.
pub fn check_before_setup_download(cx: &mut App, proceed: impl FnOnce(&mut App) + 'static) {
    static IN_FLIGHT: AtomicBool = AtomicBool::new(false);
    if !update_feed::is_release_build() || !crate::app::settings().auto_check_updates || under_test() && update_feed::local_feed_url().is_none() {
        return proceed(cx);
    }
    if IN_FLIGHT.swap(true, Ordering::SeqCst) {
        return;
    }
    cx.spawn(async move |cx| {
        let outcome = cx
            .background_executor()
            .spawn(async move { update_feed::check_feed(3, false) })
            .await;
        IN_FLIGHT.store(false, Ordering::SeqCst);
        let _ = cx.update(|cx| {
            let hard = outcome.verdict.is_hard();
            apply_outcome(outcome, false, cx);
            if hard {
                crate::open_settings(crate::settings::Page::Updates, cx);
            } else {
                proceed(cx);
            }
        });
    })
    .detach();
}

fn maybe_start_staging(hourly: bool, cx: &mut App) {
    let p = posture(cx);
    if !p.should_stage {
        return;
    }
    // Never compete with an active model download.
    if crate::brain::get(cx).is_some_and(|b| b.read(cx).engine.is_downloading()) {
        return;
    }
    let v = verdict(cx);
    let Some(target) = v.target().cloned() else { return };
    let st = state(cx);
    let now = update_feed::now_epoch();
    if !update_policy::quiet_download_due(st.read(cx).quiet_try.as_ref().map(|(v, at)| (v, *at)), &target, now, hourly) {
        return;
    }
    let local_base = update_feed::local_asset_base();
    let Some(url) = update_policy::download_url(&target, update_policy::current_platform(), local_base.as_deref()) else {
        return;
    };
    let manual = update_policy::release_page_url(&target);
    st.update(cx, |v, _| v.quiet_try = Some((target.clone(), now)));
    update_install::stage_quietly(target, url, manual, cx);
}

fn show_ambient_nudge(hard: bool, cx: &mut App) {
    // Nobody would see it (or a gate/card is already up): keep today's notice for the next wake or Replace.
    if is_fullscreen_or_presenting() || is_locked_or_asleep() || crate::update_gate::is_open() || crate::update_gate::is_card_open() {
        return;
    }
    let v = verdict(cx);
    if v.target().is_none() && !v.is_hard() {
        return;
    }

    let version = v.target().map(ToString::to_string);
    // Record version-scoped nudge timestamp only after the card actually opened.
    crate::update_gate::open_card_then(crate::update_gate::CardMode::Proactive, None, cx, move |cx| {
        let mut local = LocalUpdateState::load();
        let now = update_feed::now_epoch();
        local.last_nudged_version = version;
        if hard {
            local.last_hard_nudge_epoch = Some(now);
        } else {
            local.last_soft_nudge_epoch = Some(now);
        }
        let _ = local.save();
        recompute_now(cx);
    });
}

/// Records an explicit "Later" snooze for the currently pending version so the Update Card stays
/// quiet until the snooze expires (or a newer version ships).
pub fn snooze_current(cx: &mut App) {
    let v = verdict(cx);
    let now = update_feed::now_epoch();
    let duration = match &v {
        Verdict::Available { .. } => update_policy::SOFT_NUDGE_COOLDOWN_SECS,
        Verdict::Recommended { .. } => update_policy::RECOMMENDED_SNOOZE_SECS,
        Verdict::Required { .. } | Verdict::Unsafe { .. } | Verdict::Recalled { .. } => update_policy::HARD_NUDGE_COOLDOWN_SECS,
        _ => return,
    };
    let mut local = LocalUpdateState::load();
    let ver_str = v.target().map(ToString::to_string);
    local.last_nudged_version = ver_str.clone();
    if v.is_hard() {
        local.last_hard_nudge_epoch = Some(now);
    } else {
        local.last_soft_nudge_epoch = Some(now);
    }
    if let Some(vs) = ver_str {
        local.snoozed_version = Some(vs);
        local.snoozed_until_epoch = Some(now.saturating_add(duration));
    }
    let _ = local.save();
    recompute_now(cx);
}

/// Ensures the macOS menu bar flower temporarily reappears during a Hard update even if
/// `hide_menu_bar_icon` is enabled, and returns to the user's preference otherwise.
pub fn sync_flower_visibility(cx: &App) {
    #[cfg(target_os = "macos")]
    {
        let hide = crate::app::with_settings(|s| s.hide_menu_bar_icon);
        let force_show = posture(cx).restore_hidden_flower;
        crate::menubar::set_visible(!hide || force_show);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = cx;
}

/// Control-socket test helper: overrides the verdict on the test display (`soft`, `required`,
/// `unsafe`, `recalled`, `up-to-date`, `clear`). Never active outside `under_test()`.
pub fn set_test_policy(kind: &str, cx: &mut App) -> bool {
    if !under_test() {
        return false;
    }
    let next = match kind {
        "clear" | "off" => None,
        other => match update_feed::mock_verdict(other) {
            Some(v) => Some(v),
            None => return false,
        },
    };
    let st = state(cx);
    st.update(cx, |v, cx| {
        v.test_override = next.clone();
        v.verdict = next.unwrap_or(Verdict::UpToDate);
        v.feed_cached_at_epoch = Some(update_feed::now_epoch());
        v.recompute(cx);
        cx.notify();
    });
    sync_flower_visibility(cx);
    true
}

/// Control-socket test helper: simulates offline/online state to verify the plane bypass rule.
pub fn set_test_offline(offline: bool, cx: &mut App) -> bool {
    if !under_test() {
        return false;
    }
    let st = state(cx);
    st.update(cx, |v, cx| {
        v.test_offline = offline;
        v.online_reachable = !offline;
        v.recompute(cx);
        cx.notify();
    });
    true
}

/// Returns whether a hard gate currently blocks invocation (with optional bypass info).
pub fn gate_policy(cx: &App) -> GatePolicy {
    posture(cx).gate
}

// MARK: - Fullscreen / presentation detection & sleep/wake hooks

/// True when the user is in a fullscreen app, presentation, or D3D game — ambient hints defer.
pub fn is_fullscreen_or_presenting() -> bool {
    if under_test() {
        return false;
    }
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::Shell::{
            QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState,
        };
        if let Ok(state) = SHQueryUserNotificationState() {
            return state == QUNS_BUSY || state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_PRESENTATION_MODE;
        }
        false
    }
    #[cfg(target_os = "macos")]
    unsafe {
        use objc2::msg_send;
        use objc2::runtime::{AnyClass, AnyObject, Bool};
        use objc2_foundation::NSString;
        // When the user enabled "Automatically hide and show the menu bar", `NSMenu.menuBarVisible`
        // is `NO` on the normal desktop too — ask what the app in front does to the screen instead
        // (full screen, a hidden menu bar, or a game that captured the display).
        let auto_hide_menu_bar = AnyClass::get(c"NSUserDefaults").is_some_and(|ud_cls| {
            let defaults: *mut AnyObject = msg_send![ud_cls, standardUserDefaults];
            if defaults.is_null() {
                return false;
            }
            let key = NSString::from_str("_HIHideMenuBar");
            let hidden: Bool = msg_send![defaults, boolForKey: &*key];
            hidden.as_bool()
        });
        if auto_hide_menu_bar {
            unsafe extern "C" {
                fn CGDisplayIsCaptured(display: u32) -> i32;
            }
            // NSApplicationPresentationHideMenuBar | NSApplicationPresentationFullScreen
            const COVERED: usize = 1 << 3 | 1 << 10;
            let options: usize = AnyClass::get(c"NSApplication").map_or(0, |cls| {
                let app: *mut AnyObject = msg_send![cls, sharedApplication];
                msg_send![app, currentSystemPresentationOptions]
            });
            return options & COVERED != 0 || CGDisplayIsCaptured(core_graphics::display::CGDisplay::main().id) != 0;
        }
        // When any app is in native macOS full-screen (or Keynote presentation), the menu bar is hidden.
        let Some(cls) = AnyClass::get(c"NSMenu") else { return false };
        let visible: Bool = msg_send![cls, menuBarVisible];
        !visible.as_bool()
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    false
}

/// True when the screen is locked or off, as when a computer wakes by itself in its bag.
fn is_locked_or_asleep() -> bool {
    if under_test() {
        return false;
    }
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::Shell::{QUNS_NOT_PRESENT, SHQueryUserNotificationState};
        SHQueryUserNotificationState().is_ok_and(|s| s == QUNS_NOT_PRESENT)
    }
    #[cfg(target_os = "macos")]
    unsafe {
        use core_foundation::base::{CFType, TCFType};
        use core_foundation::boolean::CFBoolean;
        use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
        use core_foundation::string::CFString;
        unsafe extern "C" {
            fn CGDisplayIsAsleep(display: u32) -> i32;
            fn CGSessionCopyCurrentDictionary() -> CFDictionaryRef;
        }
        if CGDisplayIsAsleep(core_graphics::display::CGDisplay::main().id) != 0 {
            return true;
        }
        let session = CGSessionCopyCurrentDictionary();
        if session.is_null() {
            return false;
        }
        let session: CFDictionary<CFString, CFType> = CFDictionary::wrap_under_create_rule(session);
        session
            .find(CFString::from_static_string("CGSSessionScreenIsLocked"))
            .and_then(|v| v.downcast::<CFBoolean>())
            .is_some_and(bool::from)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    false
}

/// Subscribes to macOS `NSWorkspaceDidWakeNotification` so a laptop waking after days checks soon.
fn install_wake_observer(acx: gpui::AsyncApp) {
    #[cfg(not(target_os = "macos"))]
    let _ = acx;
    #[cfg(target_os = "macos")]
    unsafe {
        use objc2::msg_send;
        use objc2::runtime::{AnyClass, AnyObject};
        use objc2_foundation::NSString;
        let Some(ws_cls) = AnyClass::get(c"NSWorkspace") else { return };
        let ws: *mut AnyObject = msg_send![ws_cls, sharedWorkspace];
        if ws.is_null() {
            return;
        }
        let nc: *mut AnyObject = msg_send![ws, notificationCenter];
        if nc.is_null() {
            return;
        }
        let name = NSString::from_str("NSWorkspaceDidWakeNotification");
        let block = block2::RcBlock::new(move |_note: *mut AnyObject| {
            WOKE_FROM_SLEEP.store(true, Ordering::SeqCst);
            let acx = acx.clone();
            acx.foreground_executor()
                .spawn({
                    let acx = acx.clone();
                    async move {
                        let _ = acx.update(|cx| maybe_check_if_due(true, cx));
                    }
                })
                .detach();
        });
        let null_obj: *mut AnyObject = std::ptr::null_mut();
        let main_queue: *mut AnyObject = AnyClass::get(c"NSOperationQueue")
            .map_or(null_obj, |cls| msg_send![cls, mainQueue]);
        let _token: *mut AnyObject = msg_send![
            nc,
            addObserverForName: &*name,
            object: null_obj,
            queue: main_queue,
            usingBlock: &*block
        ];
        // Intentionally retained for the lifetime of the process.
        std::mem::forget(block);
    }
}
