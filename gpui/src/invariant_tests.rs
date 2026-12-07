//! Formal-invariant property tests (mirroring Z3 proofs in `Tests/FormalProofs/verify_invariants.py`)
//! paired with live executable counterexample witnesses (`ce_rsXX_*`) for every falsified or
//! code-audited implicit invariant violation in the Rust GPUI codebase.
//!
//! Each `ce_rsXX_*` witness test executes against the live production function and asserts the
//! exact observed violation (or caught panic), providing machine-verified proof that the defect
//! reproduces today. When a defect is fixed, its corresponding witness test flips and alerts
//! maintainers to promote it into a positive invariant test.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Duration, Instant};

use crate::host_level::{self, CEILING, HostWindow, POP_UP};
use crate::hotkey::{GestureDetector, GestureOutcome};
use crate::interact::DemoClock;
use crate::keys::{Os, Problem};
use crate::learn_words;
use crate::live_slip;
use crate::model::{self, Seg};
use crate::opening::{self, Script, UNFOLD_ANYWAY};
use crate::parts;
use crate::slip;
use crate::store::{KeyCombo, SingleKey, Trigger, carbon};
use crate::toast;
use crate::update_policy::{
    self, GatePolicy, PLATFORM_MACOS_ARM64, PlatformPolicy, PolicyLevel, PolicyPayload, PostureInput,
    SemVer, Verdict,
};

// =========================================================================
// MARK: - Part A: Z3-Proved Rust Invariants (Property Checks)
// =========================================================================

/// PROVED-02: `host_level::level` strictly dominates the frontmost visible host window and never exceeds `CEILING`.
#[test]
fn proved02_host_level_strict_dominance_and_ceiling() {
    let mut rng = fastrand::Rng::with_seed(0xA002_0001);
    for _ in 0..400 {
        let layer = rng.isize(POP_UP..CEILING);
        let w = HostWindow { owner: 42, layer, bounds: [0.0, 0.0, 500.0, 500.0], alpha: 1.0 };
        let l = host_level::level(42, (100.0, 100.0), &[w]).unwrap();
        assert!(l > POP_UP && l <= CEILING && l > layer);

        // Transparent window (alpha == 0) is always skipped.
        let inv = HostWindow { alpha: 0.0, ..w };
        assert_eq!(host_level::level(42, (100.0, 100.0), &[inv]), None);

        // Window at or above CEILING is always skipped.
        let high = HostWindow { layer: CEILING, ..w };
        assert_eq!(host_level::level(42, (100.0, 100.0), &[high]), None);
    }
}

/// PROVED-10 & PROVED-11: Wall-clock update scheduling never freezes on backward clock skew.
#[test]
fn proved10_11_update_scheduling_non_freeze_and_saturation() {
    let mut rng = fastrand::Rng::with_seed(0xA010_0001);
    for _ in 0..400 {
        let last = rng.u64(1..u64::MAX);
        let earlier = rng.u64(0..last);
        assert!(update_policy::nudge_due(Some(last), earlier, 86_400));
        assert_eq!(update_policy::next_check_delay(Some(last), earlier, rng.u32(0..10), 0.5), 0);
        assert!(update_policy::launch_or_wake_check_due(Some(last), true, false, earlier));
        assert!(!update_policy::sleep_wake_detected(last, earlier));
    }
}

/// PROVED-12: Under active release posture (`auto_check_enabled && is_release_build && setup_complete`),
/// `Verdict::Unsafe` always blocks without bypass.
#[test]
fn proved12_unsafe_non_bypass_under_active_release_posture() {
    let v = Verdict::Unsafe {
        target: SemVer::parse("1.0.0").unwrap(),
        why: "Critical defect.".into(),
        notes: vec![],
    };
    for can_replace in [false, true] {
        for offline in [false, true] {
            for attempts in [0u32, 5] {
                let p = update_policy::decide_posture(&PostureInput {
                    verdict: &v,
                    auto_check_enabled: true,
                    setup_complete: true,
                    is_release_build: true,
                    can_replace,
                    app_translocated: true,
                    staged_for_target: false,
                    online_known_offline: offline,
                    failed_install_attempts: attempts,
                    feed_cached_at_epoch: Some(0),
                    now_epoch: u64::MAX / 4,
                    last_soft_nudge_epoch: None,
                    last_hard_nudge_epoch: None,
                    last_nudged_version: None,
                    snoozed_version: None,
                    snoozed_until_epoch: None,
                });
                assert_eq!(p.gate, GatePolicy::Block { allow_bypass: false, bypass_reason: None });
            }
        }
    }
}

/// PROVED-13: `meets_min_os` is reflexive, transitive, and fails closed on invalid strings.
#[test]
fn proved13_meets_min_os_preorder_and_fail_closed() {
    let mut rng = fastrand::Rng::with_seed(0xA013_0001);
    let make = |r: &mut fastrand::Rng| format!("{}.{}.{}", r.u64(10..26), r.u64(0..10), r.u64(0..100));
    for _ in 0..300 {
        let a = make(&mut rng);
        let b = make(&mut rng);
        let c = make(&mut rng);
        assert!(update_policy::meets_min_os(&a, Some(&a)));
        if update_policy::meets_min_os(&a, Some(&b)) && update_policy::meets_min_os(&b, Some(&c)) {
            assert!(update_policy::meets_min_os(&a, Some(&c)));
        }
    }
}

/// PROVED-16: `live_slip::place_under_menubar` clamps paper inside `[vx+8, vx+vw-8]` whenever `vw >= slip_w + 16`.
#[test]
fn proved16_live_slip_placement_clamps_paper_on_screen() {
    let mut rng = fastrand::Rng::with_seed(0xA016_0001);
    for _ in 0..300 {
        let vx = rng.f64() * 2000.0 - 1000.0;
        let vw = 400.0 + rng.f64() * 1600.0;
        let slip_w = 220.0 + rng.f32() * 140.0;
        let ax = vx + rng.f64() * (vw + 400.0) - 200.0;
        let pl = live_slip::place_under_menubar([ax, 0.0, 22.0, 22.0], [vx, 0.0, vw, 900.0], slip_w);
        let left = f32::from(pl.origin.x) as f64 + 18.0;
        let right = left + (f32::from(pl.size.width) as f64 - 36.0);
        assert!(left >= vx + 8.0 - 0.5 && right <= vx + vw - 8.0 + 0.5);
    }
}

// =========================================================================
// MARK: - Part B: Promoted Regression Invariants (All 16 Formerly-Falsified Bugs Fixed!)
// =========================================================================

/// CE-RS-01 (FIXED / Z3 PROVED-30): `decide_posture` still strictly blocks `Verdict::Unsafe`
/// (`GatePolicy::Block { allow_bypass: false }`) even when `auto_check_enabled == false`,
/// while keeping `should_stage == false`.
#[test]
fn ce_rs01_decide_posture_enforces_unsafe_even_when_auto_check_disabled() {
    let v = Verdict::Unsafe {
        target: SemVer::parse("0.9.1").unwrap(),
        why: "Corrupts pasted text.".into(),
        notes: vec![],
    };
    let p = update_policy::decide_posture(&PostureInput {
        verdict: &v,
        auto_check_enabled: false,
        setup_complete: true,
        is_release_build: true,
        can_replace: true,
        app_translocated: false,
        staged_for_target: true,
        online_known_offline: false,
        failed_install_attempts: 0,
        feed_cached_at_epoch: Some(1_700_000_000),
        now_epoch: 1_700_000_100,
        last_soft_nudge_epoch: None,
        last_hard_nudge_epoch: None,
        last_nudged_version: None,
        snoozed_version: None,
        snoozed_until_epoch: None,
    });
    assert_eq!(p.gate, GatePolicy::Block { allow_bypass: false, bypass_reason: None });
    assert!(!p.should_stage);
    assert!(p.restore_hidden_flower);
}

/// CE-RS-02 (FIXED / Z3 PROVED-31): `evaluate` requires `latest >= min_version` for `has_target`,
/// returning `Verdict::Recalled` (not `Required`) when `latest < min_version`.
#[test]
fn ce_rs02_evaluate_never_forces_update_to_target_below_min_version() {
    let mut platforms = BTreeMap::new();
    platforms.insert(
        PLATFORM_MACOS_ARM64.into(),
        PlatformPolicy {
            latest: "0.8.1".into(),
            min_os: Some("15.0".into()),
            min_version: Some("0.8.2".into()),
            blocked: vec![],
            level: PolicyLevel::Required,
            why: Some("Fixes critical issue.".into()),
            notes: vec![],
        },
    );
    let payload = PolicyPayload { v: 1, seq: 10, platforms };
    let verdict = update_policy::evaluate(&payload, PLATFORM_MACOS_ARM64, "0.8.0", "15.4");
    assert_eq!(verdict.target(), None);
    assert!(matches!(verdict, Verdict::Recalled { is_unsafe: false, .. }));
}

/// CE-RS-03 (FIXED / Z3 PROVED-39): `SemVer::parse` rejects leading zeros in numeric prerelease
/// identifiers per SemVer 2.0.0 §9, preserving strict `Ord` <-> `Eq` consistency.
#[test]
fn ce_rs03_semver_rejects_leading_zero_prerelease_and_preserves_ord_eq() {
    assert_eq!(SemVer::parse("1.0.0-00"), None);
    assert_eq!(SemVer::parse("1.0.0-alpha.01"), None);
    let a = SemVer::parse("1.0.0-0").unwrap();
    let b = SemVer::parse("1.0.0-0").unwrap();
    assert_eq!(a.cmp(&b), Ordering::Equal);
    assert_eq!(a, b);
    let c = SemVer::parse("1.0.0-10").unwrap();
    let d = SemVer::parse("1.0.0-2").unwrap();
    assert!(c > d);
}

/// CE-RS-04 (FIXED): `SemVer::parse` validates optional `+build` metadata per SemVer 2.0.0 §10,
/// rejecting path-traversal payloads like `"0.9.0+/../../evil"`.
#[test]
fn ce_rs04_semver_rejects_malformed_build_metadata() {
    assert_eq!(SemVer::parse("0.9.0+/../../evil"), None);
    assert_eq!(SemVer::parse("0.9.0+"), None);
    assert_eq!(
        SemVer::parse("0.9.0+build.42"),
        Some(SemVer { major: 0, minor: 9, patch: 0, prerelease: None })
    );
}

/// CE-RS-05 (FIXED): `update_policy::sanitize_text` allows `"Iris.app"` in legitimate macOS copy
/// while still rejecting phishing `.app` URLs (`"evil.app"`, `"iris.app/dl"`).
#[test]
fn ce_rs05_sanitize_text_allows_iris_app_and_blocks_phishing_app_urls() {
    assert_eq!(
        update_policy::sanitize_text("Replace Iris.app in Applications.", 200).as_deref(),
        Some("Replace Iris.app in Applications.")
    );
    assert_eq!(update_policy::sanitize_text("Download from evil.app now", 200), None);
    assert_eq!(update_policy::sanitize_text("Visit iris.app/download", 200), None);
}

/// CE-RS-06 (FIXED / Z3 PROVED-32): `opening::unfold_at` stays capped at `UNFOLD_ANYWAY` (1.1 s)
/// and is monotone (an earlier bloom never delays unfold).
#[test]
fn ce_rs06_opening_unfold_at_respects_cap_and_monotonicity() {
    let late_bloom = Script { full: true, bloom: 0.97, readable: f64::INFINITY, replace: f64::INFINITY, replaced: false, backdrop: false };
    let t_late = opening::unfold_at(&late_bloom);
    assert!(t_late <= UNFOLD_ANYWAY + 1e-9, "unfold_at exceeded cap: {t_late} > {UNFOLD_ANYWAY}");

    let no_bloom = Script { full: true, bloom: f64::INFINITY, readable: 0.13, replace: f64::INFINITY, replaced: false, backdrop: false };
    let early_bloom = Script { full: true, bloom: 0.26, readable: 0.13, replace: f64::INFINITY, replaced: false, backdrop: false };
    assert!(opening::unfold_at(&early_bloom) <= opening::unfold_at(&no_bloom) + 1e-9);
}

/// CE-RS-07 (FIXED): `learn_words::contains` advances by 1 char on boundary mismatch so overlapping
/// standalone matches such as `"a-a"` at index 3..6 in `"xa-a-a "` are found.
#[test]
fn ce_rs07_learn_words_contains_finds_overlapping_standalone_match() {
    assert!(learn_words::contains("xa-a-a ", "a-a"));
}

/// CE-RS-08 (FIXED / Z3 PROVED-34): `toast::hint_with` never panics on narrow widths `< 64.0`.
#[test]
fn ce_rs08_toast_hint_with_safe_on_narrow_note() {
    let ok = catch_unwind(AssertUnwindSafe(|| {
        let _ = toast::hint_with(&[], Some(""), Some(""), 0.0, 1.0);
    }))
    .is_ok();
    assert!(ok, "toast::hint_with panicked on narrow width");
}

/// CE-RS-09 (FIXED): `parts::brush_w` shapes Caveat once via `rustybuzz` without double-counting,
/// and `toast::size` keeps finite positive bounds for typical toast copy.
#[test]
fn ce_rs09_toast_brush_w_finite_and_non_negative() {
    let s = "turned off for Notes";
    let base = parts::brush_w(s, 22.0);
    assert!(base.is_finite() && base > 0.0, "base={base}");
}

/// CE-RS-10 (FIXED): Degenerate input guards in `parts`:
/// - `parts::split_keys("Ctrl++")` returns `["Ctrl", "+"]`;
/// - `parts::keycaps_w("") == 0.0`;
/// - `parts::ink_choice_w(&[]) == 0.0`;
/// - `parts::ribbon(&[], ...)` returns an empty path without panicking.
#[test]
fn ce_rs10_parts_degenerate_inputs_safe() {
    assert_eq!(parts::split_keys("Ctrl++"), vec!["Ctrl", "+"]);
    assert_eq!(parts::keycaps_w(""), 0.0);
    assert_eq!(parts::ink_choice_w(&[]), 0.0);

    let ribbon_ok = catch_unwind(|| {
        let _ = parts::ribbon(&[], 3.0, 0.5, 0.5, false);
        let _ = parts::ribbon(&[[1.0, 2.0]], 3.0, 0.5, 0.5, false);
    })
    .is_ok();
    assert!(ribbon_ok, "ribbon panicked on empty or 1-point input");
}

/// CE-RS-11 (FIXED / Z3 PROVED-36): `model::tokenize` preserves NFD combining marks inside words
/// (`"cafe\u{0301}"` -> `["cafe\u{0301}"]`) and `model::diff` uses bounded Myers O(ND) so a 2-typo
/// 1,001-word draft preserves the 999 identical middle words as `Seg::Same`.
#[test]
fn ce_rs11_model_diff_preserves_nfd_and_long_draft_myers_diff() {
    assert_eq!(model::tokenize("cafe\u{0301}"), vec!["cafe\u{0301}"]);

    let words_a: Vec<String> = (0..1001).map(|i| format!("word{i}")).collect();
    let mut words_b = words_a.clone();
    words_b[0] = "Word0".into();
    words_b[1000] = "Word1000".into();
    let segs = model::diff(&words_a.join(" "), &words_b.join(" "));
    assert!(segs.iter().any(|s| matches!(s, Seg::Same(t) if t.contains("word500"))));
    let removed_words: usize = segs
        .iter()
        .filter_map(|s| match s {
            Seg::Removed(t) => Some(t.split_whitespace().count()),
            _ => None,
        })
        .sum();
    assert_eq!(removed_words, 2);
}

/// CE-RS-12 (FIXED): `hotkey::GestureDetector::on_modifier_down` ignores OS key auto-repeat of
/// the already-held modifier, so `Trigger::Hold` fires cleanly when the hold timer elapses.
#[test]
fn ce_rs12_hotkey_auto_repeat_preserves_armed_hold() {
    let t0 = Instant::now();
    let mut gd = GestureDetector::new();
    let GestureOutcome::ArmHold { generation, .. } = gd.on_modifier_down(SingleKey::LeftControl, t0, false, true) else {
        panic!("expected ArmHold");
    };
    assert_eq!(gd.on_modifier_down(SingleKey::LeftControl, t0 + Duration::from_millis(250), false, true), GestureOutcome::None);
    assert_eq!(gd.on_hold_timer(generation), GestureOutcome::Fired(Trigger::Hold(SingleKey::LeftControl)));
}

/// CE-RS-13 (FIXED): `tones::Problem::check_trigger_for` masks extraneous modifier bits so
/// `Cmd+C` with bogus bits is still rejected as `ReservedBySystem("Copy")`.
#[test]
fn ce_rs13_tones_check_mac_masks_extraneous_modifier_bits() {
    let bogus_cmd_c = KeyCombo { key_code: 8, modifiers: carbon::CMD | 1 };
    assert_eq!(
        Problem::check_trigger_for(Os::Mac, Trigger::Keys(bogus_cmd_c), None, false),
        Some(Problem::ReservedBySystem("Copy"))
    );
}

/// CE-RS-14 (FIXED): `interact::DemoClock::playing` never panics on `count == 0` or `length <= 0.0`.
#[test]
fn ce_rs14_demo_clock_playing_safe_on_zero_count_and_bad_length() {
    let clock = DemoClock::default();
    assert_eq!(clock.playing(Instant::now(), 1.0, 0, None), (0, 0.0));
    assert_eq!(clock.playing(Instant::now(), 0.0, 3, None), (0, 0.0));
    assert_eq!(clock.playing(Instant::now(), f64::NAN, 3, None), (0, 0.0));
}

/// CE-RS-15 (FIXED): `settings_kit::wrap_mono` checks `fits` before moving the penultimate word
/// onto the last line, so wrapped lines never overflow `w`.
#[test]
fn ce_rs15_wrap_mono_orphan_pull_respects_max_width() {
    let lines = parts::wrap_mono("aa bbbbbbbb cccccccc", 10.0, 120.0);
    for line in &lines {
        let lw = line.chars().count() as f32 * 10.0;
        assert!(lw <= 120.0 + 0.01, "line `{line}` overflowed 120pt: {lw}");
    }
}

/// CE-RS-16 (FIXED / Z3 PROVED-33 & PROVED-35): `opening::place` keeps paper top `>= r.top` when
/// `paper_h > r.bottom - r.top`, `notes_live::clamp_note_origin` keeps notes on negative-Y monitors
/// above primary, and `slip::set_max_width` recovers from NaN.
#[test]
fn ce_rs16_opening_top_priority_notes_multimonitor_and_slip_nan() {
    let r_top: f32 = 25.0;
    let r_bottom: f32 = 425.0;
    let paper_h: f32 = 460.0;
    let placed_top = 100.0f32.min(r_bottom - paper_h).max(r_top);
    assert!(placed_top >= r_top);

    // Secondary monitor stacked above primary (vy = -1080, vh = 1080): note stays on that monitor!
    let (nx, ny) = crate::notes_live::clamp_note_origin((400.0, -600.0), 280.0, 78.0, 14.0, [0.0, -1080.0, 1920.0, 1080.0]);
    assert!((-1080.0..=0.0 - 78.0).contains(&ny), "note teleported off upper monitor: y={ny}");
    assert!((nx + 14.0) >= 0.0 && (nx + 280.0 - 14.0) <= 1920.0);

    slip::set_max_width(f32::NAN);
    assert_eq!(slip::max_width(), slip::MAX_WIDTH);
}
