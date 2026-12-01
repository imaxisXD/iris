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
    self, Ambient, GatePolicy, Posture, PostureInput, SemVer, Verdict,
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
    pub last_install_error: Option<String>,
    pub checking: bool,
    pub crash_loop: bool,
    pub just_updated: bool,
    pub bundle_replaced_externally: bool,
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
        let sub = cx.observe(&install_st, |v: &mut WatchState, _, cx| {
            v.recompute(cx);
            cx.notify();
        });
        WatchState {
            verdict: Verdict::Unknown,
            posture: Posture::quiet(),
            online_reachable: true,
            feed_cached_at_epoch: None,
            last_install_error: None,
            checking: false,
            crash_loop: false,
            just_updated: false,
            bundle_replaced_externally: false,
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

pub fn has_pending_update(cx: &App) -> bool {
    let v = verdict(cx);
    v.target().is_some() || v.is_hard()
}

pub fn is_crash_loop(cx: &App) -> bool {
    cx.try_global::<Handle>().is_some_and(|h| h.0.read(cx).crash_loop)
}

impl WatchState {
    fn recompute(&mut self, cx: &App) {
        let s = crate::app::settings();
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
            auto_check_enabled: s.auto_check_updates,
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
        v.last_install_error = report.failed_message.clone().or(local.last_install_error.clone());
        v.crash_loop = report.crash_loop;
        v.just_updated = report.just_updated;
        v.recompute(cx);
        cx.notify();
    });
    sync_flower_visibility(cx);

    // Surface any post-relaunch install failure once so the user isn't silently stuck on the old copy.
    if let Some(msg) = report.failed_message.clone() {
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = cx.update(|cx| {
                if !is_fullscreen_or_presenting() {
                    crate::live_hint::show(vec![], Some("couldn't update".into()), Some(msg), cx);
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

    install_wake_observer();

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

        // Heartbeat every 10 minutes against wall-clock `SystemTime` (macOS `Instant` pauses during sleep)
        // plus immediate wakeup check when `NSWorkspaceDidWakeNotification` fires.
        loop {
            cx.background_executor().timer(Duration::from_secs(60)).await;
            let woke = WOKE_FROM_SLEEP.swap(false, Ordering::SeqCst);
            let _ = cx.update(|cx| {
                // Multi-user Mac check: notice if another account updated `/Applications/Iris.app`.
                if update_install::bundle_replaced_on_disk() {
                    let st = state(cx);
                    st.update(cx, |v, cx| {
                        v.bundle_replaced_externally = true;
                        cx.notify();
                    });
                }
                if woke {
                    maybe_check_if_due(true, cx);
                } else {
                    maybe_check_if_due(false, cx);
                }
            });
        }
    })
    .detach();

    report
}

/// Checks the policy feed if wall-clock schedule says it's due (or immediately on wake/first boot).
fn maybe_check_if_due(allow_immediate_boot: bool, cx: &mut App) {
    if !crate::app::settings().auto_check_updates {
        return;
    }
    if !crate::live_setup::progress(cx).is_complete() && !is_crash_loop(cx) {
        return;
    }
    let st = state(cx);
    if st.read(cx).checking || st.read(cx).test_override.is_some() {
        return;
    }
    let local = LocalUpdateState::load();
    let now = update_feed::now_epoch();
    let jitter = fastrand::f64();
    let delay = update_policy::next_check_delay(local.last_check_epoch, now, local.consecutive_failures, jitter);
    if delay == 0 || (allow_immediate_boot && (local.just_updated || local.cached_at_epoch.is_none())) {
        check_background(15, false, true, cx);
    }
}

/// Runs a silent background feed check off the main thread, updating `WatchState`, pre-staging a
/// Hard fix when appropriate, and showing at most one passive daily hard hint.
pub fn check_background(timeout_secs: u64, force_fresh: bool, allow_ambient_hint: bool, cx: &mut App) {
    let st = state(cx);
    if st.read(cx).checking {
        return;
    }
    st.update(cx, |v, _| v.checking = true);
    cx.spawn(async move |cx| {
        let outcome = cx
            .background_executor()
            .spawn(async move { update_feed::check_feed(timeout_secs, force_fresh) })
            .await;
        let _ = cx.update(|cx| apply_outcome(outcome, allow_ambient_hint, cx));
    })
    .detach();
}

/// Fast pre-gate re-check (2 s budget) right before blocking an invocation, so a retracted or
/// mistakenly flipped hard update clears within seconds instead of waiting 4 hours.
pub fn pre_gate_recheck(cx: &mut App, then: impl FnOnce(Verdict, Posture, &mut App) + 'static) {
    let st = state(cx);
    if st.read(cx).test_override.is_some() || update_feed::mock_verdict_from_env().is_some() {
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

/// Applies a verified feed check result (used by both background watcher and manual Settings/slip check).
pub fn apply_outcome(outcome: CheckOutcome, allow_ambient_hint: bool, cx: &mut App) {
    let st = state(cx);
    let local = LocalUpdateState::load();
    st.update(cx, |v, cx| {
        v.checking = false;
        if v.test_override.is_none() {
            if outcome.verdict != Verdict::Unknown || v.verdict == Verdict::Unknown {
                v.verdict = outcome.verdict.clone();
            }
            v.online_reachable = outcome.online_reachable;
            v.feed_cached_at_epoch = local.cached_at_epoch;
        }
        v.recompute(cx);
        cx.notify();
    });

    sync_flower_visibility(cx);
    maybe_start_staging(cx);

    if allow_ambient_hint {
        let p = posture(cx);
        if p.ambient == Ambient::HardNudge {
            show_ambient_nudge(true, cx);
        }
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
    let p = posture(cx);
    let hard = match p.ambient {
        Ambient::SoftNudge => false,
        Ambient::HardNudge => true,
        _ => return,
    };
    cx.spawn(async move |cx| {
        // Let the 2.4 s undo toast fade cleanly before showing an ambient update note.
        cx.background_executor().timer(Duration::from_secs_f32(3.2 * crate::parts::slow())).await;
        let _ = cx.update(|cx| {
            // Skip if the user opened the panel or entered fullscreen meanwhile.
            if crate::live::open_panel().is_none() && !crate::flow::is_busy() {
                show_ambient_nudge(hard, cx);
            }
        });
    })
    .detach();
}

/// Setup's Download click hook (`DESIGN.md:135`): before downloading a 4.5 GB model, checks the
/// policy feed once (2 s budget) so someone on a recalled build can update first.
pub fn check_before_setup_download(cx: &mut App, proceed: impl FnOnce(&mut App) + 'static) {
    if !update_feed::is_release_build() || !crate::app::settings().auto_check_updates || under_test() && update_feed::local_feed_url().is_none() {
        return proceed(cx);
    }
    cx.spawn(async move |cx| {
        let outcome = cx
            .background_executor()
            .spawn(async move { update_feed::check_feed(3, false) })
            .await;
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

fn maybe_start_staging(cx: &mut App) {
    let p = posture(cx);
    if !p.should_stage {
        return;
    }
    // Never compete with an active model download.
    if crate::brain::get(cx).is_some_and(|b| matches!(b.read(cx).engine, crate::brain::Engine::Downloading(_))) {
        return;
    }
    let v = verdict(cx);
    let Some(target) = v.target().cloned() else { return };
    let local_base = update_feed::local_asset_base();
    let Some(url) = update_policy::download_url(&target, update_policy::current_platform(), local_base.as_deref()) else {
        return;
    };
    let manual = update_policy::release_page_url(&target);
    update_install::stage_quietly(target, url, manual, cx);
}

fn show_ambient_nudge(hard: bool, cx: &mut App) {
    if is_fullscreen_or_presenting() {
        return;
    }
    let v = verdict(cx);
    let (lead, detail) = match &v {
        Verdict::Available { target, .. } => (
            format!("iris {target} is out"),
            crate::words::w("Open the menu bar flower to update when you have a minute.").to_string(),
        ),
        Verdict::Required { target, .. } | Verdict::Unsafe { target, .. } => (
            "update needed".into(),
            crate::words::ws(format!("Iris {target} fixes an issue. Open the menu bar flower to update.")),
        ),
        Verdict::Recalled { .. } => (
            "update needed".into(),
            "This copy of Iris has a known issue. A fix is on the way.".into(),
        ),
        _ => return,
    };

    // Record cooldown timestamp in machine-local state before showing.
    let mut local = LocalUpdateState::load();
    let now = update_feed::now_epoch();
    if hard {
        local.last_hard_nudge_epoch = Some(now);
    } else {
        local.last_soft_nudge_epoch = Some(now);
    }
    let _ = local.save();
    recompute_now(cx);

    crate::live_hint::show(vec![], Some(lead), Some(detail), cx);
}

/// Ensures the macOS menu bar flower temporarily reappears during a Hard update even if
/// `hide_menu_bar_icon` is enabled, and returns to the user's preference otherwise.
pub fn sync_flower_visibility(cx: &App) {
    #[cfg(target_os = "macos")]
    {
        let hide = crate::app::settings().hide_menu_bar_icon;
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
    let target = SemVer::parse("0.9.0").unwrap();
    let next = match kind {
        "soft" | "available" => Some(Verdict::Available {
            target,
            notes: vec!["Faster fixes when waking from sleep.".into(), "Cleaner menu bar slip on Windows.".into()],
        }),
        "required" | "hard" => Some(Verdict::Required {
            target,
            why: "This version can paste the wrong text in some chat apps. Updating takes about a minute.".into(),
            notes: vec!["Fixes Replace pasting the wrong line.".into()],
        }),
        "unsafe" => Some(Verdict::Unsafe {
            target,
            why: "This copy of Iris has a serious text-handling bug and needs an update before checking text.".into(),
            notes: vec!["Fixes text replacement safety.".into()],
        }),
        "recalled" => Some(Verdict::Recalled {
            is_unsafe: false,
            why: "This copy of Iris has a known issue. A fix is on the way.".into(),
        }),
        "up-to-date" => Some(Verdict::UpToDate),
        "clear" | "off" => None,
        _ => return false,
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
        use objc2::runtime::{AnyClass, Bool};
        // When any app is in native macOS full-screen (or Keynote presentation), the menu bar is hidden.
        let Some(cls) = AnyClass::get(c"NSMenu") else { return false };
        let visible: Bool = msg_send![cls, menuBarVisible];
        !visible.as_bool()
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    false
}

/// Subscribes to macOS `NSWorkspaceDidWakeNotification` so a laptop waking after days checks soon.
fn install_wake_observer() {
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
        let block = block2::RcBlock::new(|_note: *mut AnyObject| {
            WOKE_FROM_SLEEP.store(true, Ordering::SeqCst);
        });
        let null_obj: *mut AnyObject = std::ptr::null_mut();
        let _token: *mut AnyObject = msg_send![
            nc,
            addObserverForName: &*name,
            object: null_obj,
            queue: null_obj,
            usingBlock: &*block
        ];
        // Intentionally retained for the lifetime of the process.
        std::mem::forget(block);
    }
}
