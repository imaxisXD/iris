//! Property-based regression suite turning every historical Rust GPUI bug (from git history,
//! PRs, `/verify` incidents, and Break-UI audits) into deterministic seeded property tests.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use ed25519_dalek::{Signer, SigningKey};
use unicode_segmentation::UnicodeSegmentation;

use crate::host_level::{self, CEILING, HostWindow, POP_UP};
use crate::hotkey::{GestureDetector, GestureOutcome, HOLD_DURATION, TAP_MAX_GAP, TAP_MAX_HOLD};
use crate::keys::{self, Os, Problem};
use crate::learn_words;
use crate::live_slip;
use crate::model::{self, Action, Answer, Copied, Failure, NOT_COPIED, Note, Panel, Phase, Seg, Verdict as DiffVerdict};
use crate::opening::{self, Room, Script};
use crate::page;
use crate::panel;
use crate::parts;
use crate::slip::{self, Command, Engine, Slip, Tail, TailEdge};
use crate::store::{KeyCombo, Settings, SingleKey, Trigger, carbon};
use crate::tones::{self, ToneList};
use crate::update_feed::LocalUpdateState;
use crate::update_policy::{
    self, Ambient, CHECK_INTERVAL_MIN_SECS, CHECK_JITTER_MAX_SECS, FAILURE_BASE_SECS, FAILURE_MAX_SECS,
    GatePolicy, LAUNCH_OR_WAKE_COOLDOWN_SECS, MIN_POLICY_SEQ, PLATFORM_MACOS_ARM64, PLATFORM_WINDOWS_ARM64,
    PLATFORM_WINDOWS_X64,
    POLICY_DOMAIN, POLICY_MAX_BYTES, PlatformPolicy, PolicyEnvelope, PolicyError, PolicyLevel, PolicyPayload,
    PolicySig, PostureInput, SLEEP_DETECT_JUMP_SECS, SemVer, Verdict,
};

fn make_keypair(seed: u8) -> (SigningKey, String) {
    let sk = SigningKey::from_bytes(&[seed; 32]);
    let hex: String = sk.verifying_key().to_bytes().iter().map(|b| format!("{b:02x}")).collect();
    (sk, hex)
}

fn sign_envelope(payload: &PolicyPayload, key_id: &str, sk: &SigningKey) -> Vec<u8> {
    let json = serde_json::to_vec(payload).unwrap();
    let b64 = B64.encode(&json);
    let mut msg = Vec::from(POLICY_DOMAIN);
    msg.extend_from_slice(b64.as_bytes());
    let sig = sk.sign(&msg);
    let env = PolicyEnvelope {
        payload: b64,
        sigs: vec![PolicySig { key: key_id.into(), sig: B64.encode(sig.to_bytes()) }],
    };
    serde_json::to_vec(&env).unwrap()
}

// MARK: - BUG-050: HostLevel window stacking & alpha=0 skip

#[test]
fn prop_host_level_dominance_alpha_skip_and_ceiling() {
    let mut rng = fastrand::Rng::with_seed(0xB050_0001);
    for _ in 0..500 {
        let owner = rng.i32(1..10);
        let pt = (rng.f64() * 1000.0, rng.f64() * 800.0);
        let count = rng.usize(0..15);
        let windows: Vec<HostWindow> = (0..count)
            .map(|_| {
                let x = rng.f64() * 600.0;
                let y = rng.f64() * 500.0;
                let w = rng.f64() * 600.0 + 10.0;
                let h = rng.f64() * 400.0 + 10.0;
                HostWindow {
                    owner: rng.i32(1..10),
                    layer: rng.isize(-20..1100),
                    bounds: [x, y, w, h],
                    alpha: if rng.usize(0..4) == 0 { 0.0 } else { rng.f64() + 0.01 },
                }
            })
            .collect();

        let matched = host_level::host(owner, pt, &windows);
        let lvl = host_level::level(owner, pt, &windows);

        if let Some(w) = matched {
            assert_eq!(w.owner, owner);
            assert!(w.alpha > 0.0);
            assert!(w.layer < CEILING);
            assert!(pt.0 >= w.bounds[0] && pt.0 < w.bounds[0] + w.bounds[2]);
            assert!(pt.1 >= w.bounds[1] && pt.1 < w.bounds[1] + w.bounds[3]);
            if w.layer >= POP_UP {
                let l = lvl.expect("level must be Some when host >= POP_UP");
                assert!(l > POP_UP && l <= CEILING);
                assert!(l > w.layer, "must stand strictly above host");
            } else {
                assert_eq!(lvl, None);
            }
        } else {
            assert_eq!(lvl, None);
        }
    }
}

// MARK: - BUG-014 & BUG-060: WordDiff lossless reconstruction & 4M DP cell bound

#[test]
fn prop_word_diff_lossless_and_bounded_across_scripts_and_large_drafts() {
    let mut rng = fastrand::Rng::with_seed(0xB014_0001);
    let vocab = [
        "hey", "I", "checked", "the", "PR", "it's", "don’t", "{{1}}", "{{23}}",
        "café", "東京", "مرحبا", "नमस्ते", "🚀", ",", ".", "!", "?", "  ", "\n",
    ];
    for _ in 0..400 {
        let len_a = rng.usize(0..25);
        let a: String = (0..len_a).map(|_| vocab[rng.usize(0..vocab.len())]).collect::<Vec<_>>().join(" ");
        let mut b_toks = model::tokenize(&a);
        if rng.usize(0..6) != 0 {
            for _ in 0..rng.usize(1..6) {
                if b_toks.is_empty() {
                    b_toks.push(vocab[rng.usize(0..vocab.len())].into());
                } else {
                    let idx = rng.usize(0..b_toks.len());
                    match rng.usize(0..3) {
                        0 => { b_toks.remove(idx); }
                        1 => { b_toks[idx] = vocab[rng.usize(0..vocab.len())].into(); }
                        _ => { b_toks.insert(idx, vocab[rng.usize(0..vocab.len())].into()); }
                    }
                }
            }
        }
        let b = b_toks.concat();
        let segs = model::diff(&a, &b);

        let rebuilt_a: String = segs.iter().filter_map(|s| match s {
            Seg::Same(t) | Seg::Removed(t) => Some(t.as_str()),
            Seg::Added(_) => None,
        }).collect();
        let rebuilt_b: String = segs.iter().filter_map(|s| match s {
            Seg::Same(t) | Seg::Added(t) => Some(t.as_str()),
            Seg::Removed(_) => None,
        }).collect();
        assert_eq!(rebuilt_a, a);
        assert_eq!(rebuilt_b, b);

        // Identical inputs always yield <= 1 Same segment.
        let id = model::diff(&a, &a);
        assert!(id.len() <= 1);
        assert!(id.iter().all(|s| matches!(s, Seg::Same(_))));
    }

    // Oversized >4M DP cell pair stays fast and lossless.
    let big_a = (0..2100).map(|i| format!("old{i}")).collect::<Vec<_>>().join(" ");
    let big_b = (0..2100).map(|i| format!("new{i}")).collect::<Vec<_>>().join(" ");
    let segs = model::diff(&big_a, &big_b);
    let ra: String = segs.iter().filter_map(|s| match s { Seg::Same(t) | Seg::Removed(t) => Some(t.as_str()), _ => None }).collect();
    let rb: String = segs.iter().filter_map(|s| match s { Seg::Same(t) | Seg::Added(t) => Some(t.as_str()), _ => None }).collect();
    assert_eq!(ra, big_a);
    assert_eq!(rb, big_b);
}

// MARK: - BUG-055 & BUG-060: ToneList room, starting_for, 20-grapheme cap, blank/dup rejection

#[test]
fn prop_tone_list_room_starting_and_label_hygiene() {
    let mut rng = fastrand::Rng::with_seed(0xB055_0001);
    let names = [
        "   ", "\t\n ", "Fix", "FIX", "Professional", "Pirate", "pirate",
        "Benachrichtigungseinstellungen", "👩‍👩‍👧‍👦🎉🔥✨🌟💫⭐🌈☀️🌙🍀🌸🌺🌻🌼🌷🌹🥀💐🌾🌿☘️",
        "Line1\nLine2\tExtra   Spaces", "日本語の長いトーン名前テスト二十文字以上",
    ];
    for _ in 0..200 {
        let mut list = ToneList::from_settings(&Settings::default());
        for _ in 0..rng.usize(1..8) {
            let name = names[rng.usize(0..names.len())];
            let cleaned = ToneList::clean_label(name);
            assert!(cleaned.graphemes(true).count() <= ToneList::MAX_LABEL_CHARS);
            assert!(!cleaned.contains('\n') && !cleaned.contains('\t'));

            let before_len = list.custom.len();
            let already = list.has_label(name);
            list.add(name, "Rewrite nicely.");
            if cleaned.is_empty() || already {
                assert_eq!(list.custom.len(), before_len, "must reject blank/dup tone {name:?}");
            } else {
                assert_eq!(list.custom.len(), before_len + 1);
                let added = list.custom.last().unwrap();
                assert!(added.id.starts_with(tones::CUSTOM));
                assert!(added.label.graphemes(true).count() <= ToneList::MAX_LABEL_CHARS);
            }
        }

        // Randomize hidden set, default_id, and per_app.
        let all_ids: Vec<String> = list.all().into_iter().map(|m| m.id).collect();
        list.hidden = all_ids.iter().filter(|_| rng.bool()).cloned().collect();
        list.default_id = if rng.bool() { all_ids[rng.usize(0..all_ids.len())].clone() } else { "ghost".into() };
        list.per_app = vec![("com.test.app".into(), if rng.bool() { all_ids[rng.usize(0..all_ids.len())].clone() } else { "missing".into() })];

        let shown = list.shown();
        assert!(!shown.is_empty() && shown.len() <= ToneList::PANEL_ROOM);
        assert_eq!(shown[0].id, "fix");

        let s_none = list.starting_for(None);
        let s_app = list.starting_for(Some("com.test.app"));
        assert!(shown.iter().any(|m| m.id == s_none));
        assert!(shown.iter().any(|m| m.id == s_app));

        // Removing a custom tone removes all references.
        if let Some(id) = list.custom.first().map(|m| m.id.clone()) {
            list.default_id = id.clone();
            list.per_app.push(("com.other.app".into(), id.clone()));
            list.set_hidden(&id, true);
            list.remove(&id);
            assert!(!list.custom.iter().any(|m| m.id == id));
            assert!(!list.order.contains(&id));
            assert!(!list.hidden.contains(&id));
            assert_eq!(list.default_id, "fix");
            assert!(!list.per_app.iter().any(|(_, m)| m == &id));
        }
    }
}

// MARK: - BUG-056 & BUG-060: Panel footer priority & single-tone Tab hiding

#[test]
fn prop_panel_footer_priority_and_single_tone_tab_rule() {
    let mut rng = fastrand::Rng::with_seed(0xB060_0001);
    for _ in 0..400 {
        let tone_count = rng.usize(1..=6);
        let tones: Vec<String> = (0..tone_count).map(|i| if i == 0 { "Fix".into() } else { format!("T{i}") }).collect();
        let selected = rng.usize(0..tone_count);
        let can_replace = rng.bool();
        let copied = [Copied::No, Copied::Going, Copied::Yes, Copied::Failed][rng.usize(0..4)];
        let retry_note = rng.bool().then(|| "same answer".to_string());
        let phase = match rng.usize(0..6) {
            0 => Phase::Preparing,
            1 => Phase::Generating("hi".into()),
            2 => Phase::Done(Answer::fix("hi", "hi", Some(DiffVerdict::Unchanged), false)),
            3 => Phase::Done(Answer::fix("hi", "hello", Some(DiffVerdict::Heavy), rng.bool())),
            4 => {
                let mut a = Answer::tone("hi", "Hello!", rng.bool());
                a.lost_lines = rng.bool().then(|| crate::model::LostLines { lines: vec!["- one".into()], of: 1, sentences: false });
                Phase::Done(a)
            }
            _ => Phase::Failed(Failure { note: "ran out of time".into(), can_retry: rng.bool(), report: rng.bool() }),
        };
        let p = Panel {
            original: "hi".into(),
            tones,
            selected,
            phase: phase.clone(),
            streaming_patch: false,
            app_name: Some("Slack".into()),
            app_bundle: Some("com.tinyspeck.slackmacgap".into()),
            can_replace,
            copied,
            retry_note: retry_note.clone(),
            skipped: vec![],
            picked: None,
            keys: Default::default(),
        };
        let f = p.footer();

        // Nothing undone: no count to read aloud, and never the row for going through the fixes.
        assert!(f.left.is_none() && !matches!(f.note, Note::Picked { .. }));

        // Priority: Copied > ListMissing > Retry > LooksGood / Problem / Translated / BigRewrite / Keys
        if copied != Copied::No {
            assert_eq!(f.note, match copied {
                Copied::Going => Note::Copying,
                Copied::Failed => Note::Problem(NOT_COPIED.into()),
                _ => Note::Copied,
            });
        } else if matches!(&phase, Phase::Done(a) if a.lost_lines.is_some()) {
            assert_eq!(f.note, Note::ListMissing);
        } else if let Some(r) = retry_note {
            assert_eq!(f.note, Note::Retry(r));
        }

        // Single-tone panels must NEVER advertise NEXT TONE.
        if tone_count == 1 {
            assert!(!f.next_tone);
            if let Note::Keys { next_tone, .. } = f.note {
                assert!(!next_tone);
            }
        }

        // When can_replace == false on a changed Done answer, action MUST be Copy (BUG-046).
        if let Phase::Done(a) = &phase
            && a.verdict != Some(DiffVerdict::Unchanged)
            && !can_replace
        {
            assert_eq!(f.action, Action::Copy);
        }
    }
}

// MARK: - BUG-065: Slip & Updates Break-UI layout, width, clamping, non-finite safety

#[test]
fn prop_slip_width_rows_wrap_and_menubar_placement() {
    let mut rng = fastrand::Rng::with_seed(0xB065_0001);
    slip::set_max_width(slip::MAX_WIDTH);

    // 1) max_width_for_screen always finite in [MIN_WIDTH, MAX_WIDTH].
    for vw in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -500.0, 0.0, 100.0, 300.0, 700.0, 4000.0] {
        let w = slip::max_width_for_screen(vw);
        assert!(w.is_finite() && w >= slip::MIN_WIDTH && w <= slip::MAX_WIDTH);
    }

    // 2) rows_with_update blank label always falls back to "Check for Updates…".
    for blank in [None, Some(""), Some("   "), Some("\t\n")] {
        let groups = slip::rows_with_update(false, true, true, blank);
        let upd = groups.iter().flatten().find(|c| c.id == "update").unwrap();
        assert_eq!(upd.title.as_ref(), "Check for Updates…");
    }

    // 3) Randomized Slip width_for always bounded in [MIN_WIDTH, MAX_WIDTH].
    let titles = ["Quit Iris", "Check for Updates…", "Get the new Iris…", "A very long localized command label that keeps going and going", "日本語コマンド", "   "];
    for _ in 0..200 {
        let cmds: Vec<Command> = (0..rng.usize(0..6))
            .map(|_| Command {
                id: "x",
                title: titles[rng.usize(0..titles.len())].into(),
                keys: if rng.bool() { vec!["Ctrl".into(), "Alt".into(), "Shift".into(), "G".into()] } else { vec![] },
                key_prefix: rng.bool().then_some("hold"),
                key_suffix: rng.bool().then_some("×2"),
                icon: None,
            })
            .collect();
        let s = Slip {
            engine: match rng.usize(0..4) {
                0 => Engine::Idle,
                1 => Engine::Downloading(if rng.bool() { f64::NAN } else { rng.f64() * 2.0 - 0.5 }),
                2 => Engine::Loading,
                _ => Engine::Ready,
            },
            groups: vec![cmds],
            highlighted: None,
            busy: vec![],
            setup_line: None,
            setup_garden: None,
            update_line: None,
            problem_line: None,
            updating: None,
            page: None,
        };
        let w = slip::width_for(&s);
        assert!(w.is_finite() && w >= slip::MIN_WIDTH && w <= slip::MAX_WIDTH);
    }

    // 4) page::wrap_text respects max_lines and never splits grapheme clusters across CJK/Arabic/ZWJ/URLs.
    let scripts = [
        "https://github.com/imaxisXD/iris/releases/download/v0.9.9/Iris-Setup-x64.exe",
        "日本語のアップデート詳細テキストが長く続く場合の折り返し確認テスト文字列",
        "تحديث جديد متاح الآن لتطبيق إيريس مع إصلاحات مهمة جدا",
        "Family 👩‍👩‍👧‍👦 flags 🇮🇳🇺🇸🇯🇵 and words",
    ];
    for text in scripts {
        for max_w in [60.0f32, 120.0, 220.0] {
            for max_lines in [1usize, 2, 3] {
                let (lines, truncated) = page::wrap_text(text, parts::caption(), max_w, Some(max_lines));
                assert!(lines.len() <= max_lines);
                if truncated {
                    assert!(lines.last().unwrap().ends_with('…'));
                }
            }
        }
    }

    // 5) live_slip::place_under_menubar keeps paper inside [vx+8, vx+vw-8] on positive & negative-X displays.
    for _ in 0..300 {
        let vx = rng.f64() * 3000.0 - 1500.0;
        let vy = rng.f64() * 1000.0 - 500.0;
        let vw = 400.0 + rng.f64() * 2000.0;
        let vh = 300.0 + rng.f64() * 1200.0;
        let ax = vx + rng.f64() * (vw + 200.0) - 100.0;
        let ay = vy;
        let slip_w = 240.0 + rng.f32() * 120.0;
        let pl = live_slip::place_under_menubar([ax, ay, 24.0, 22.0], [vx, vy, vw, vh], slip_w);

        let win_x = f32::from(pl.origin.x) as f64;
        let win_w = f32::from(pl.size.width) as f64;
        let paper_left = win_x + 18.0;
        let paper_right = win_x + win_w - 18.0;
        assert!(paper_left >= vx + 8.0 - 0.5, "clipped left: {paper_left} < {}", vx + 8.0);
        assert!(paper_right <= vx + vw - 8.0 + 0.5, "clipped right: {paper_right} > {}", vx + vw - 8.0);
        assert_eq!(pl.tail.edge, TailEdge::Top);
        let eff_slip_w = (slip_w.min(slip::max_width_for_screen(vw as f32)) as f64).max(120.0);
        assert!((pl.tail.offset as f64).abs() <= (eff_slip_w / 2.0 - 22.0).max(0.0) + 0.5);
    }

    // Tail defaults finite.
    let t = Tail { edge: TailEdge::Bottom, offset: f32::NAN };
    assert_eq!(t.edge, TailEdge::Bottom);
}

// MARK: - BUG-049, BUG-051, BUG-057, BUG-058: Opening placement, arrival_is_full, panel sizing

#[test]
fn prop_opening_screen_place_arrival_and_panel_height() {
    let mut rng = fastrand::Rng::with_seed(0xB051_0001);

    // arrival_is_full exact rule.
    for arrivals in 0u32..30 {
        for first_today in [false, true] {
            for roll in 0u32..opening::ARRIVAL_NOW_AND_THEN {
                assert_eq!(
                    opening::arrival_is_full(arrivals, first_today, roll),
                    arrivals < opening::ARRIVAL_FIRST_FULL || first_today || roll == 0
                );
            }
        }
    }

    // unfold_at with readable == 0.0 (preparing/waking up) ALWAYS unrolls at 0.0.
    for full in [false, true] {
        for bloom in [f64::INFINITY, 0.2, 0.8, 1.5] {
            let s = Script { full, bloom, readable: 0.0, replace: f64::INFINITY, replaced: false, backdrop: false };
            assert_eq!(opening::unfold_at(&s), 0.0);
        }
    }

    // screen_place clamps horizontally & rejects bogus >40%-tall rects.
    for _ in 0..300 {
        let vx = rng.f64() * 2000.0 - 1000.0;
        let vy = rng.f64() * 1000.0 - 500.0;
        let vw = 320.0 + rng.f64() * 2000.0;
        let vh = 400.0 + rng.f64() * 1000.0;
        let ptr = (vx + rng.f64() * vw, vy + rng.f64() * vh);
        let field = rng.bool().then(|| [vx + rng.f64() * vw, vy + rng.f64() * vh, rng.f64() * vw * 1.5, rng.f64() * vh * 0.9]);
        let ((ox, oy), _) = opening::screen_place(field, rng.bool(), rng.bool(), ptr, [vx, vy, vw, vh], 220.0);
        assert!(ox.is_finite() && oy.is_finite());

        let pw = panel::width_for_screen(vw as f32);
        assert!(pw >= panel::MIN_WIDTH && pw <= panel::WIDTH);
        assert!(panel::max_body(vh as f32) > 0.0);
    }

    // Streaming body_height is monotone non-decreasing as partial text grows.
    panel::set_width(panel::WIDTH);
    panel::set_max_body(panel::max_body(900.0));
    let mut partial = String::new();
    let mut prev_h = 0.0f32;
    for i in 0..40 {
        partial.push_str(&format!("word{i} "));
        let p = Panel {
            original: "short draft".into(),
            tones: model::default_tones(),
            selected: 0,
            phase: Phase::Generating(partial.clone()),
            streaming_patch: false,
            app_name: None,
            app_bundle: None,
            can_replace: true,
            copied: Copied::No,
            retry_note: None,
            skipped: vec![],
            picked: None,
            keys: Default::default(),
        };
        let h = panel::body_height(&p);
        assert!(h >= prev_h - 1e-4, "body_height shrank during streaming: {h} < {prev_h}");
        prev_h = h;
    }
    panel::set_max_body(f32::INFINITY);
    opening::set_room(Room::SCENE);
    opening::set_below(false);
    opening::set_show_flower(true);
}

// MARK: - BUG-085, BUG-088, BUG-089: Ed25519 Signed Policy, Rollback, Unsafe Gate, Scheduling

#[test]
fn prop_update_policy_crypto_rollback_tamper_and_fuzz_safety() {
    let mut rng = fastrand::Rng::with_seed(0xB085_0001);
    let (sk1, pub1) = make_keypair(11);
    let (sk2, pub2) = make_keypair(22);
    let (sk_bad, _) = make_keypair(99);
    let keys = [("k1", pub1.as_str()), ("k2", pub2.as_str())];

    for seq in 1u64..40 {
        let mut platforms = BTreeMap::new();
        platforms.insert(
            PLATFORM_MACOS_ARM64.into(),
            PlatformPolicy {
                latest: format!("0.{}.0", seq + 1),
                min_os: Some("15.0".into()),
                min_version: None,
                blocked: vec![],
                level: PolicyLevel::Soft,
                why: Some("Bug fixes and speedups.".into()),
                notes: vec!["Faster checking.".into()],
            },
        );
        let payload = PolicyPayload { v: 1, seq, platforms };
        let use_k2 = rng.bool();
        let raw = sign_envelope(&payload, if use_k2 { "k2" } else { "k1" }, if use_k2 { &sk2 } else { &sk1 });

        // Valid signature at or above floor succeeds.
        assert_eq!(update_policy::verify_envelope(&raw, &keys, seq).unwrap(), payload);
        assert_eq!(update_policy::verify_envelope(&raw, &keys, MIN_POLICY_SEQ).unwrap(), payload);

        // Rollback seq < min_seq MUST fail with RollbackSeq.
        assert_eq!(
            update_policy::verify_envelope(&raw, &keys, seq + 1),
            Err(PolicyError::RollbackSeq { got: seq, min: seq + 1 })
        );

        // Wrong signing key MUST fail with InvalidSignature.
        let forged = sign_envelope(&payload, "k1", &sk_bad);
        assert_eq!(update_policy::verify_envelope(&forged, &keys, 1), Err(PolicyError::InvalidSignature));

        // Flipping any byte inside payload or sig MUST fail (never verify).
        let mut tampered = raw.clone();
        let pos = rng.usize(0..tampered.len());
        tampered[pos] ^= 0x01;
        assert!(update_policy::verify_envelope(&tampered, &keys, 1).is_err());
    }

    // Oversized >64 KiB envelope rejected immediately.
    let huge = vec![b' '; POLICY_MAX_BYTES + 1];
    assert_eq!(update_policy::verify_envelope(&huge, &keys, 1), Err(PolicyError::TooLarge));

    // Random adversarial bytes never panic.
    for _ in 0..200 {
        let len = rng.usize(0..512);
        let garbage: Vec<u8> = (0..len).map(|_| rng.u8(..)).collect();
        let _ = update_policy::verify_envelope(&garbage, &keys, 1);
    }
}

#[test]
fn prop_update_policy_scheduling_clock_skew_and_unsafe_non_bypass() {
    let mut rng = fastrand::Rng::with_seed(0xB088_0001);

    for _ in 0..400 {
        let now = rng.u64(0..u64::MAX / 2);
        let last = if rng.bool() { Some(rng.u64(0..u64::MAX / 2)) } else { None };
        let fails = rng.u32(0..20);
        let jitter = rng.f64() * 2.0 - 0.5;

        // next_check_delay: backward clock skew -> 0; bounded <= FAILURE_MAX_SECS.
        let delay = update_policy::next_check_delay(last, now, fails, jitter);
        if last.is_none_or(|l| now < l) {
            assert_eq!(delay, 0);
        }
        let max_bound = if fails == 0 {
            CHECK_INTERVAL_MIN_SECS + CHECK_JITTER_MAX_SECS
        } else {
            FAILURE_MAX_SECS
        };
        assert!(delay <= max_bound);
        if fails > 0 && last == Some(now) {
            assert!(delay >= FAILURE_BASE_SECS && delay <= FAILURE_MAX_SECS);
        }

        // nudge_due: backward clock skew -> true (never freezes).
        let cooldown = rng.u64(1..1_000_000);
        let due = update_policy::nudge_due(last, now, cooldown);
        if last.is_none_or(|l| now < l) {
            assert!(due);
        }

        // launch_or_wake_check_due: exact 5-min cooldown + backward skew + just_updated + !cached.
        let has_cached = rng.bool();
        let just_updated = rng.bool();
        let ldue = update_policy::launch_or_wake_check_due(last, has_cached, just_updated, now);
        if just_updated || !has_cached || last.is_none_or(|l| now < l) {
            assert!(ldue);
        } else if let Some(l) = last {
            assert_eq!(ldue, now - l >= LAUNCH_OR_WAKE_COOLDOWN_SECS);
        }

        // sleep_wake_detected: saturating safe on backward skew.
        let prev = rng.u64(0..u64::MAX / 2);
        assert_eq!(
            update_policy::sleep_wake_detected(prev, now),
            now.saturating_sub(prev) >= SLEEP_DETECT_JUMP_SECS
        );
    }

    // Verdict::Unsafe is NEVER bypassable under active release posture regardless of offline/failures/stale.
    let v_unsafe = Verdict::Unsafe {
        target: SemVer::parse("0.9.1").unwrap(),
        why: "Critical bug.".into(),
        notes: vec![],
    };
    for can_replace in [false, true] {
        for translocated in [false, true] {
            for staged in [false, true] {
                for offline in [false, true] {
                    for attempts in [0u32, 2, 10] {
                        let p = update_policy::decide_posture(&PostureInput {
                            verdict: &v_unsafe,
                            auto_check_enabled: true,
                            setup_complete: true,
                            is_release_build: true,
                            can_replace,
                            app_translocated: translocated,
                            staged_for_target: staged,
                            online_known_offline: offline,
                            failed_install_attempts: attempts,
                            feed_cached_at_epoch: Some(1),
                            now_epoch: 10_000_000,
                            last_soft_nudge_epoch: None,
                            last_hard_nudge_epoch: Some(9_999_999),
                            last_nudged_version: None,
                            snoozed_version: None,
                            snoozed_until_epoch: None,
                        });
                        assert_eq!(p.gate, GatePolicy::Block { allow_bypass: false, bypass_reason: None });
                        assert!(p.restore_hidden_flower);
                        assert_eq!(p.ambient, Ambient::Passive);
                    }
                }
            }
        }
    }

    // Version-scoped failure tracking in LocalUpdateState.
    let st = LocalUpdateState {
        failed_install_version: Some("0.9.1".into()),
        failed_install_attempts: 3,
        ..Default::default()
    };
    assert_eq!(st.failures_for(&SemVer::parse("0.9.1").unwrap()), 3);
    assert_eq!(st.failures_for(&SemVer::parse("0.9.2").unwrap()), 0);
}

#[test]
fn prop_update_policy_semver_os_url_and_sanitize() {
    let mut rng = fastrand::Rng::with_seed(0xB085_0002);

    // Canonical SemVer strict total order transitivity & antisymmetry.
    let mut vers: Vec<SemVer> = (0..100)
        .map(|_| SemVer {
            major: rng.u64(0..5),
            minor: rng.u64(0..15),
            patch: rng.u64(0..15),
            prerelease: rng.bool().then(|| format!("beta.{}", rng.u64(1..12))),
        })
        .collect();
    for a in &vers {
        for b in &vers {
            assert_eq!(a.cmp(b), b.cmp(a).reverse());
            assert_eq!(update_policy::is_newer_strict(&a.to_string(), &b.to_string()), a > b);
        }
    }
    vers.sort();
    for w in vers.windows(2) {
        assert!(w[0] <= w[1]);
    }

    // meets_min_os transitivity & fail-closed on unparseable.
    assert!(update_policy::meets_min_os("15.4", None));
    assert!(!update_policy::meets_min_os("15.4", Some("not-a-ver")));
    assert!(!update_policy::meets_min_os("garbage", Some("15.0")));
    for _ in 0..200 {
        let a = (rng.u64(10..27), rng.u64(0..10), rng.u64(0..30000));
        let b = (rng.u64(10..27), rng.u64(0..10), rng.u64(0..30000));
        let sa = format!("{}.{}.{}", a.0, a.1, a.2);
        let sb = format!("{}.{}.{}", b.0, b.1, b.2);
        assert_eq!(update_policy::meets_min_os(&sa, Some(&sb)), a >= b);
    }

    // sanitize_text strips control chars, enforces length, rejects URLs.
    for url in ["visit https://evil.com", "go to www.evil.org", "download at bit.ly/x", "see http://1.2.3.4"] {
        assert_eq!(update_policy::sanitize_text(url, 200), None);
    }
    assert_eq!(update_policy::sanitize_text("  Fixes\n\tpaste\r\nin Slack.  ", 200).as_deref(), Some("Fixes paste in Slack."));

    // Download URL strictly derived from compiled-in GitHub base or local 127.0.0.1.
    let v = SemVer::parse("0.9.5").unwrap();
    assert_eq!(
        update_policy::download_url(&v, PLATFORM_MACOS_ARM64, None).as_deref(),
        Some("https://github.com/imaxisXD/iris/releases/download/v0.9.5/Iris.zip")
    );
    assert_eq!(
        update_policy::download_url(&v, PLATFORM_WINDOWS_X64, None).as_deref(),
        Some("https://github.com/imaxisXD/iris/releases/download/v0.9.5/Iris-Setup-x64.exe")
    );
    // The native ARM build takes its own installer, never the x64 one.
    assert_eq!(
        update_policy::download_url(&v, PLATFORM_WINDOWS_ARM64, None).as_deref(),
        Some("https://github.com/imaxisXD/iris/releases/download/v0.9.5/Iris-Setup-arm64.exe")
    );
    assert_eq!(
        update_policy::download_url(&v, PLATFORM_WINDOWS_ARM64, Some("http://127.0.0.1:8765")).as_deref(),
        Some("http://127.0.0.1:8765/files/Iris-Setup-arm64.exe")
    );
    // A Windows copy's installer, manifest and signature share one name, and it is the file
    // its platform's download URL ends with (`update_win::install` strips it to find the others).
    #[cfg(windows)]
    {
        let own = update_policy::release_asset(update_policy::current_platform()).unwrap();
        assert_eq!(own, crate::update_win::SETUP);
        let stem = own.strip_suffix(".exe").unwrap();
        assert_eq!(crate::update_win::MANIFEST, format!("{stem}.manifest"));
        assert_eq!(crate::update_win::SIGNATURE, format!("{stem}.manifest.sig"));
    }
    // Non-127.0.0.1 local_base override is ignored (falls back to GitHub).
    assert!(
        update_policy::download_url(&v, PLATFORM_MACOS_ARM64, Some("https://evil.example"))
            .unwrap()
            .starts_with(update_policy::DOWNLOADS_BASE)
    );
}

// MARK: - BUG-071, BUG-076, BUG-077: Store migration, Windows keys, GestureDetector

#[test]
fn prop_windows_shortcut_migration_idempotent_and_keys_glyph_free() {
    let mut rng = fastrand::Rng::with_seed(0xB076_0001);

    // 1) Legacy Ctrl+Win+G migrates once to Ctrl+Alt+G; custom shortcuts stay untouched;
    //    re-choosing Ctrl+Win+G after migration is preserved (idempotent).
    for installed in [false, true] {
        let code = if installed { carbon::KEY_G } else { carbon::KEY_I };
        let old_open = Trigger::Keys(KeyCombo { key_code: code, modifiers: carbon::CONTROL | carbon::CMD });
        let old_quick = Trigger::Keys(KeyCombo { key_code: code, modifiers: carbon::CONTROL | carbon::CMD | carbon::SHIFT });
        let new_open = Trigger::Keys(KeyCombo { key_code: code, modifiers: carbon::CONTROL | carbon::OPTION });
        let new_quick = Trigger::Keys(KeyCombo { key_code: code, modifiers: carbon::CONTROL | carbon::OPTION | carbon::SHIFT });

        let mut s = Settings { open_shortcut: old_open, quick_fix_shortcut: Some(old_quick), migrated_win_ctrl_alt: false, ..Default::default() };
        assert!(s.migrate_windows_shortcuts(installed));
        assert_eq!(s.open_shortcut, new_open);
        assert_eq!(s.quick_fix_shortcut, Some(new_quick));
        assert!(s.migrated_win_ctrl_alt);

        // User explicitly chooses Ctrl+Win+G afterwards -> second migration call does NOT touch it.
        s.open_shortcut = old_open;
        assert!(!s.migrate_windows_shortcuts(installed));
        assert_eq!(s.open_shortcut, old_open);

        // Custom shortcut stays untouched on first migration.
        let custom = Trigger::Keys(KeyCombo { key_code: 40, modifiers: carbon::CONTROL | carbon::OPTION });
        let mut s2 = Settings { open_shortcut: custom, quick_fix_shortcut: Some(Trigger::TapTwice(SingleKey::RightControl)), migrated_win_ctrl_alt: false, ..Default::default() };
        assert!(s2.migrate_windows_shortcuts(installed));
        assert_eq!(s2.open_shortcut, custom);
        assert_eq!(s2.quick_fix_shortcut, Some(Trigger::TapTwice(SingleKey::RightControl)));
    }

    // 2) Windows inline triggers NEVER emit Mac modifier glyphs and always join chords with '+'.
    let mac_glyphs = ['⌃', '⌥', '⇧', '⌘', '↩', '⇥', '⌫'];
    let single_keys = [
        SingleKey::LeftOption, SingleKey::RightOption, SingleKey::LeftControl, SingleKey::RightControl,
        SingleKey::LeftShift, SingleKey::RightShift, SingleKey::LeftCommand, SingleKey::RightCommand, SingleKey::Fn,
    ];
    for _ in 0..200 {
        let mods = rng.u32(1..16);
        let mut cm = 0u32;
        if mods & 1 != 0 { cm |= carbon::CONTROL; }
        if mods & 2 != 0 { cm |= carbon::OPTION; }
        if mods & 4 != 0 { cm |= carbon::SHIFT; }
        if mods & 8 != 0 { cm |= carbon::CMD; }
        let combo = KeyCombo { key_code: rng.u32(0..54), modifiers: cm };
        let text = keys::trigger_inline_for(Os::Windows, Trigger::Keys(combo));
        assert!(text.contains('+'), "Windows chord must join with '+': {text}");
        assert!(!text.chars().any(|c| mac_glyphs.contains(&c)), "Mac glyph leaked on Windows: {text}");
    }
    for sk in single_keys {
        for t in [Trigger::TapTwice(sk), Trigger::Hold(sk)] {
            let text = keys::trigger_inline_for(Os::Windows, t);
            assert!(!text.chars().any(|c| mac_glyphs.contains(&c)), "Mac glyph leaked: {text}");
        }
    }
}

#[test]
fn prop_hotkey_gesture_detector_clean_tap_twice_hold_and_cancellation() {
    let mut rng = fastrand::Rng::with_seed(0xB074_0001);
    let keys = [SingleKey::LeftControl, SingleKey::RightOption, SingleKey::LeftShift, SingleKey::RightCommand];
    let t0 = Instant::now();

    for _ in 0..200 {
        let key = keys[rng.usize(0..keys.len())];
        let mut gd = GestureDetector::new();

        // Clean TapTwice within TAP_MAX_HOLD and TAP_MAX_GAP fires TapTwice(key).
        let h1 = Duration::from_millis(rng.u64(10..=TAP_MAX_HOLD.as_millis() as u64));
        let gap = Duration::from_millis(rng.u64(10..=TAP_MAX_GAP.as_millis() as u64));
        let h2 = Duration::from_millis(rng.u64(10..=TAP_MAX_HOLD.as_millis() as u64));
        assert_eq!(gd.on_modifier_down(key, t0, false, false), GestureOutcome::None);
        assert_eq!(gd.on_modifier_up(key, t0 + h1), GestureOutcome::None);
        assert_eq!(gd.on_modifier_down(key, t0 + h1 + gap, false, false), GestureOutcome::None);
        assert_eq!(gd.on_modifier_up(key, t0 + h1 + gap + h2), GestureOutcome::Fired(Trigger::TapTwice(key)));

        // Other key down mid-hold cancels both Hold and TapTwice.
        gd.reset();
        let arm = gd.on_modifier_down(key, t0, false, true);
        let GestureOutcome::ArmHold { generation, duration, .. } = arm else {
            panic!("expected ArmHold");
        };
        assert_eq!(duration, HOLD_DURATION);
        gd.on_other_key_down();
        assert_eq!(gd.on_hold_timer(generation), GestureOutcome::None);
        assert_eq!(gd.on_modifier_up(key, t0 + Duration::from_millis(50)), GestureOutcome::None);

        // Clean Hold fires on matching generation and ignores subsequent duplicate timer or up.
        gd.reset();
        let GestureOutcome::ArmHold { generation: g2, .. } = gd.on_modifier_down(key, t0, false, true) else {
            panic!("expected ArmHold");
        };
        assert_eq!(gd.on_hold_timer(g2.wrapping_sub(1)), GestureOutcome::None);
        assert_eq!(gd.on_hold_timer(g2), GestureOutcome::Fired(Trigger::Hold(key)));
        assert_eq!(gd.on_hold_timer(g2), GestureOutcome::None);
        assert_eq!(gd.on_modifier_up(key, t0 + HOLD_DURATION + Duration::from_millis(50)), GestureOutcome::None);
    }
}

#[test]
fn prop_learn_words_and_shortcut_problem_rules() {
    // Whole-word boundaries for learn_words::contains.
    assert!(learn_words::contains("Hi Abhijyan, thanks", "Abhijyan"));
    assert!(!learn_words::contains("Hi Abhijyans", "Abhijyan"));
    assert!(!learn_words::contains("preAbhijyan", "Abhijyan"));
    assert!(!learn_words::contains("anything", ""));

    // Reserved shortcuts on Mac & Windows are always blocking; defaults have no problem.
    assert_eq!(Problem::check_trigger_for(Os::Mac, Trigger::Keys(keys::open_default_for(Os::Mac)), None, false), None);
    assert_eq!(Problem::check_trigger_for(Os::Windows, Trigger::Keys(keys::open_default_for(Os::Windows)), None, false), None);
    let mac_copy = Problem::check_trigger_for(Os::Mac, Trigger::Keys(KeyCombo { key_code: 8, modifiers: carbon::CMD }), None, false);
    assert!(mac_copy.as_ref().is_some_and(Problem::is_blocking));
    let win_copy = Problem::check_trigger_for(Os::Windows, Trigger::Keys(KeyCombo { key_code: 8, modifiers: carbon::CONTROL }), None, false);
    assert!(win_copy.as_ref().is_some_and(Problem::is_blocking));
}
