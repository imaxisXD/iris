//! Tear properties (tear-pbt) for window-free rules: settings persistence, tone lists, versions,
//! the word diff and the word watch. Each states a contract from the code's own doc comments.

use tear_pbt::prelude::*;
use unicode_segmentation::UnicodeSegmentation;

use crate::learn_words;
use crate::model::{self, Answer, Seg};
use crate::store::{AnswerCache, AppRef, KeyCombo, Placement, Settings, SingleKey, Trigger};
use crate::tones::ToneList;
use crate::update_policy::SemVer;

fn text_of(alphabet: &'static [&'static str], max: usize) -> Gen<String> {
    r#gen::vec(r#gen::constant_from(alphabet.to_vec()), 0..=max).map(|v| v.concat())
}

// MARK: - Settings: what's saved is what's loaded

fn trigger() -> Gen<Trigger> {
    let key = r#gen::constant_from(vec![SingleKey::LeftOption, SingleKey::RightControl, SingleKey::Fn, SingleKey::LeftShift]);
    r#gen::one_of([
        r#gen::tuple((r#gen::u32_range(0..=128), r#gen::u32_range(0..=0x1F00)))
            .map(|(key_code, modifiers)| Trigger::Keys(KeyCombo { key_code, modifiers })),
        key.clone().map(Trigger::TapTwice),
        key.map(Trigger::Hold),
    ])
}

const WORDS: &[&str] = &["Iris", "a", "", " ", "é", "\"", "\\", "\n", "👍🏽", "\u{0}"];

fn settings() -> Gen<Settings> {
    let a = r#gen::tuple((
        r#gen::constant_from(vec![Placement::AboveField, Placement::BelowField, Placement::NearPointer]),
        r#gen::constant_from(vec![AnswerCache::Off, AnswerCache::WhileOpen, AnswerCache::Recent]),
        trigger(),
        r#gen::option(trigger()),
        r#gen::vec(text_of(WORDS, 3), 0..=3),
        r#gen::option(r#gen::u32_range(0..=5)),
        r#gen::option(r#gen::i64_range(0..=2_000_000_000).map(|n| n as f64)),
        r#gen::u32_range(0..=120),
    ));
    let b = r#gen::tuple((
        r#gen::bool(),
        r#gen::bool(),
        r#gen::bool(),
        r#gen::option(r#gen::bool()),
        r#gen::option(text_of(WORDS, 2)),
        r#gen::vec(r#gen::tuple((text_of(WORDS, 2), text_of(WORDS, 2))), 0..=2),
        r#gen::option(r#gen::vec(text_of(WORDS, 2), 0..=3)),
    ));
    r#gen::tuple((a, b)).map(|((placement, cache, open, quick, glossary, bud, day, idle), (onboarded, migrated, auto, light, model, apps, order))| {
        let mut s = Settings::default();
        s.placement = placement;
        s.answer_cache = cache;
        s.open_shortcut = open;
        s.quick_fix_shortcut = quick;
        s.glossary = glossary;
        s.bud_arrivals = bud;
        s.bud_last_day = day;
        s.idle_minutes = idle;
        s.onboarded = onboarded;
        s.migrated_win_ctrl_alt = migrated;
        s.auto_check_updates = auto;
        s.light_mode = light;
        s.model = model;
        s.excluded_apps = apps.into_iter().map(|(bundle_id, name)| AppRef { bundle_id, name }).collect();
        s.tone_order = order;
        s
    })
}

#[tear_pbt::test]
fn tear_settings_saved_are_settings_loaded() {
    property(settings(), |_cx, s| {
        let bytes = serde_json::to_vec_pretty(&s).unwrap();
        let back: Settings = serde_json::from_slice(&bytes).unwrap();
        prop_assert_eq!(back, s);
    })
    .check();
}

/// A newer Iris may write a value this one doesn't know (a new placement, a new cache choice, a
/// new key). Reading the file (`Settings::parse`) resets only that value: one unknown value
/// shouldn't make every other setting unreadable.
#[tear_pbt::test]
fn tear_one_unknown_value_keeps_the_rest() {
    let field = r#gen::constant_from(vec![
        ("placement", serde_json::json!("besideField")),
        ("answerCache", serde_json::json!("forever")),
        ("quickFixShortcut", serde_json::json!({"kind": "tapTwice", "key": "capsLock"})),
        ("idleMinutes", serde_json::json!(-1)),
    ]);
    property(r#gen::tuple((settings(), field)), |cx, (s, (name, value))| {
        cx.collect(name);
        let mut json = serde_json::to_value(&s).unwrap();
        json[name] = value;
        let back = Settings::parse(&serde_json::to_vec(&json).unwrap());
        prop_assert!(back.as_ref().is_ok_and(|b| b.glossary == s.glossary && b.excluded_apps == s.excluded_apps),
            "one unknown {name} loses every setting: {:?}", back.err());
    })
    .check();
}

// MARK: - ToneList: sequences of changes

#[derive(Clone, Debug)]
enum ToneOp {
    Add(&'static str),
    Remove(usize),
    Move(usize, isize),
    Hide(usize, bool),
    Default(usize),
    PerApp(&'static str, usize),
}

const TONE_NAMES: &[&str] = &["Pirate", "pirate", " Pirate ", "Shorter", "fix", "Haiku", "", "Benachrichtigungseinstellungen", "Ünïcödé"];

#[tear_pbt::test]
fn tear_tone_list_stays_whole_through_changes() {
    let op = r#gen::one_of([
        r#gen::constant_from(TONE_NAMES.to_vec()).map(ToneOp::Add),
        r#gen::usize_range(0..=9).map(ToneOp::Remove),
        r#gen::tuple((r#gen::usize_range(0..=9), r#gen::constant_from(vec![-1isize, 1]))).map(|(i, b)| ToneOp::Move(i, b)),
        r#gen::tuple((r#gen::usize_range(0..=9), r#gen::bool())).map(|(i, h)| ToneOp::Hide(i, h)),
        r#gen::usize_range(0..=9).map(ToneOp::Default),
        r#gen::tuple((r#gen::constant_from(vec!["com.a", "com.b"]), r#gen::usize_range(0..=9))).map(|(a, i)| ToneOp::PerApp(a, i)),
    ]);
    property(r#gen::vec(op, 0..=14), |cx, ops| {
        let mut l = ToneList::from_settings(&Settings::default());
        let pick = |l: &ToneList, i: usize| {
            let ids: Vec<String> = std::iter::once("fix".to_string()).chain(l.all().into_iter().map(|m| m.id)).collect();
            ids[i % ids.len()].clone()
        };
        for op in &ops {
            match op.clone() {
                ToneOp::Add(name) => {
                    // A person can't add two tones in the same microsecond (ids come from the clock).
                    std::thread::sleep(std::time::Duration::from_micros(3));
                    l.add(name, "do it");
                }
                ToneOp::Remove(i) => { let id = pick(&l, i); l.remove(&id) }
                ToneOp::Move(i, by) => { let id = pick(&l, i); l.move_by(&id, by) }
                ToneOp::Hide(i, h) => { let id = pick(&l, i); l.set_hidden(&id, h) }
                ToneOp::Default(i) => l.default_id = pick(&l, i),
                ToneOp::PerApp(app, i) => {
                    let id = pick(&l, i);
                    l.per_app.retain(|(a, _)| a != app);
                    l.per_app.push((app.into(), id));
                    l.per_app.sort();
                }
            }
            let all = l.all();
            let ids: Vec<&str> = all.iter().map(|m| m.id.as_str()).collect();
            let mut unique = ids.clone();
            unique.sort();
            unique.dedup();
            prop_assert_eq!(unique.len(), ids.len(), "duplicate tone ids after {:?}: {:?}", op, ids);
            prop_assert_eq!(all.len(), 5 + l.custom.len(), "a tone went missing after {:?}", op);
            let labels: Vec<String> = all.iter().map(|m| m.label.to_lowercase()).collect();
            let mut ul = labels.clone();
            ul.sort();
            ul.dedup();
            prop_assert_eq!(ul.len(), labels.len(), "two tones share a name: {:?}", labels);
            let shown = l.shown();
            prop_assert!(shown[0].id == "fix" && shown.len() <= ToneList::PANEL_ROOM);
            prop_assert!(shown.iter().skip(1).all(|m| !l.hidden.contains(&m.id)), "a hidden tone shows: {shown:?}");
            for app in [None, Some("com.a"), Some("com.b")] {
                let start = l.starting_for(app);
                prop_assert!(shown.iter().any(|m| m.id == start), "starts on {start}, not shown");
            }
            // Saved and loaded again (Settings › Tones survives a restart).
            let mut s = Settings::default();
            l.store(&mut s);
            let json = serde_json::to_vec(&s).unwrap();
            let s2: Settings = serde_json::from_slice(&json).unwrap();
            let back = ToneList::from_settings(&s2);
            prop_assert_eq!(&back, &l, "tones differ after a restart, after {:?}", op);
        }
        cx.collect(if l.custom.is_empty() { "no custom" } else { "custom" });
    })
    .check();
}

/// `clean_label` is applied when a tone is added and again when it's loaded, so it must give
/// the same label the second time (a label that changes on restart).
#[tear_pbt::test]
fn tear_tone_label_cleaning_is_stable() {
    property(text_of(&["a", "b", " ", "  ", "\n", "é", "👍🏽", "\t"], 30), |_cx, raw| {
        let once = ToneList::clean_label(&raw);
        prop_assert_eq!(ToneList::clean_label(&once), once.clone(), "{raw:?} cleans to {once:?}, then changes again");
    })
    .check();
}

// MARK: - Versions

#[tear_pbt::test]
fn tear_semver_reads_back_what_it_writes() {
    let num = r#gen::constant_from(vec!["0", "1", "01", "12"]);
    let ident = r#gen::constant_from(vec!["rc", "RC", "1", "01", "alpha", "x-y", "0a"]);
    let raw = r#gen::tuple((
        r#gen::constant_from(vec!["", "v", "V", " "]),
        r#gen::vec(num, 2..=3),
        r#gen::option(r#gen::vec(ident.clone(), 1..=3)),
        r#gen::option(r#gen::vec(ident, 1..=2)),
    ))
    .map(|(p, core, pre, build)| {
        let mut s = format!("{p}{}", core.join("."));
        if let Some(pre) = pre { s += &format!("-{}", pre.join(".")) }
        if let Some(b) = build { s += &format!("+{}", b.join(".")) }
        s
    });
    property(raw, |cx, raw| {
        let Some(v) = SemVer::parse(&raw) else { return };
        cx.collect(if v.is_prerelease() { "prerelease" } else { "release" });
        let again = SemVer::parse(&v.to_string());
        prop_assert_eq!(again.as_ref(), Some(&v), "{raw:?} → {v} doesn't read back");
        prop_assert_eq!(SemVer::parse(&v.tag()).as_ref(), Some(&v));
        prop_assert_eq!(v.cmp(&v), std::cmp::Ordering::Equal);
    })
    .check();
}

// MARK: - Word diff

const DIFF_WORDS: &[&str] = &["it's", "its", "cat", " ", "  ", "\n", ".", ",", "{{1}}", "{", "}", "é", "e\u{301}", "👍🏽", "don’t", "'", "न", "\u{93F}", "_"];

#[tear_pbt::test]
fn tear_diff_segments_are_clean() {
    property(r#gen::tuple((text_of(DIFF_WORDS, 10), text_of(DIFF_WORDS, 10))), |cx, (old, new)| {
        prop_assert_eq!(model::tokenize(&old).concat(), old.clone());
        let segs = model::diff(&old, &new);
        cx.collect(if old == new { "same" } else { "different" });
        let (mut a, mut b) = (String::new(), String::new());
        for s in &segs {
            match s {
                Seg::Same(t) => { a += t; b += t }
                Seg::Removed(t) => a += t,
                Seg::Added(t) => b += t,
            }
        }
        prop_assert_eq!(&a, &old);
        prop_assert_eq!(&b, &new);
        prop_assert!(segs.iter().all(|s| !matches!(s, Seg::Same(t) | Seg::Removed(t) | Seg::Added(t) if t.is_empty())), "empty segment {segs:?}");
        for w in segs.windows(2) {
            prop_assert!(std::mem::discriminant(&w[0]) != std::mem::discriminant(&w[1]), "neighbours not merged: {segs:?}");
        }
        if old != new {
            prop_assert!(segs.iter().any(|s| !matches!(s, Seg::Same(_))), "different texts, no change shown");
        }
        let ans = Answer::fix(&old, &new, None, false);
        if old == new {
            prop_assert_eq!(ans.changed_words(), 0);
        }
    })
    .check();
}

// MARK: - Word watch

const WATCH: &[&str] = &["teh", "the", "a", " ", ".", "e", "\u{301}", "न", "\u{94D}", "\u{93F}", "_", "1", "Ünï"];

/// `contains`: `word` stands on its own in `text` (no letter or digit either side). A match that
/// ends partway into a character (a combining accent or a Devanagari sign after it) isn't the
/// word standing on its own.
#[tear_pbt::test]
fn tear_watch_matches_whole_characters() {
    property(r#gen::tuple((text_of(WATCH, 6), r#gen::constant_from(vec!["teh", "the", "a", "न", "e"]))), |cx, (text, word)| {
        if !learn_words::contains(&text, word) {
            return;
        }
        cx.collect("found");
        // Some occurrence starts and ends on character (grapheme) boundaries.
        let bounds: Vec<usize> = text.grapheme_indices(true).map(|(i, _)| i).chain([text.len()]).collect();
        let whole = text.match_indices(word).any(|(i, _)| bounds.contains(&i) && bounds.contains(&(i + word.len())));
        prop_assert!(whole, "{word:?} counted as its own word in {text:?}");
    })
    .check();
}

// MARK: - Shortcuts

/// A clash between Iris's two shortcuts is a clash whichever one you're recording, and every
/// shortcut prints and reads aloud as something.
#[tear_pbt::test]
fn tear_shortcut_clashes_are_symmetric_and_named() {
    use crate::keys::{self, Os, Problem};
    use crate::store::carbon;
    let mods = r#gen::vec(r#gen::constant_from(vec![carbon::CONTROL, carbon::OPTION, carbon::SHIFT, carbon::CMD]), 0..=3)
        .map(|v| v.into_iter().fold(0, |a, b| a | b));
    let key = r#gen::constant_from(vec![SingleKey::LeftOption, SingleKey::RightOption, SingleKey::LeftControl, SingleKey::LeftShift, SingleKey::RightCommand, SingleKey::Fn]);
    let trig = r#gen::one_of([
        r#gen::tuple((r#gen::constant_from(vec![5u32, 34, 49, 8, 40, 0, 122, 127]), mods)).map(|(key_code, modifiers)| Trigger::Keys(KeyCombo { key_code, modifiers })),
        key.clone().map(Trigger::TapTwice),
        key.map(Trigger::Hold),
    ]);
    property(r#gen::tuple((trig.clone(), trig, r#gen::constant_from(vec![Os::Mac, Os::Windows]))), |cx, (a, b, os)| {
        let ab = Problem::check_trigger_for(os, a, Some(b), true);
        let ba = Problem::check_trigger_for(os, b, Some(a), false);
        let clash = |p: &Option<Problem>| matches!(p, Some(Problem::UsedByOtherIrisShortcut));
        prop_assert_eq!(clash(&ab), clash(&ba), "{a:?} vs {b:?}: {ab:?} / {ba:?}");
        prop_assert_eq!(clash(&ab), a == b);
        if let Some(p) = &ab { cx.collect(format!("{p:?}").split('(').next().unwrap()); }
        let caps = keys::trigger_caps_for(os, a);
        prop_assert!(!caps.is_empty() && caps.iter().all(|c| !c.trim().is_empty()), "{a:?} caps {caps:?}");
        prop_assert!(!keys::trigger_inline_for(os, a).trim().is_empty());
        prop_assert!(!keys::spoken_trigger(a).trim().is_empty());
        if let Trigger::Keys(k) = a
            && let Some(code) = keys::key_code(&keys::key_name(k.key_code).to_lowercase())
        {
            prop_assert_eq!(code, k.key_code, "key {} reads back as {code}", keys::key_name(k.key_code));
        }
    })
    .check();
}
