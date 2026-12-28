//! `iris --mock-answers`: canned answers instead of the model (`MockAnswers.swift`, ported), so
//! the whole panel and Quick Fix can be driven (`scripts/verify`, see `driven.rs`) without the
//! brain, the same every time. Iris still reads the real text box and writes the answer back;
//! only the writing is made up.
//!
//! What you type decides the answer:
//! - mistakes from `FIXES` ("i have", "its look", "need to", "colour", "give to Sam the notes",
//!   "New Yrok", "1000000 , pay by 1030"): Fix corrects them (a small fix);
//! - more than one blank line in a row: Fix leaves one, as the model does;
//! - "rewrite all of this": Fix comes back as a different sentence (a big rewrite);
//! - text with none of those: Fix finds nothing to change ("looks good");
//! - a draft mostly in another language: it comes back marked as translated, with no verdict;
//! - one letter: the check fails as the model's does on it ("just one letter? give me a
//!   sentence", no Try again), and a draft with "take too long" in it runs out of time ("ran
//!   out of time. one more go?", with Try again), so a failed check can be driven too;
//! - any tone: the fixed text with the tone's name in front, so every tone has something to paste;
//! - "lose most of my list" in a list: every tone of Iris's own but Fix and Shorter answers with the last line alone,
//!   and says most of the list is missing.
//!
//! The brain is never started (`brain::start`): its entity is seeded as a Mac that has finished
//! setup (the five built-in tones, a model on disk), and each check (`brain::check`) is answered
//! here after `DELAY`.
//!
//! `--mock-pace <ms>`: a slow computer. The answer streams in a word every `<ms>` milliseconds
//! (`Event::Partial`, as the model's does) before it finishes, and a check that runs out of time
//! streams half the draft first, so the panel's streaming can be watched and driven.

use std::cell::RefCell;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use gpui::*;

use crate::record::CheckWhy;
use crate::brain::{self, Brain, Engine, Event, Mode, ModelInfo};
use crate::model::{Answer, Seg, Verdict};

/// How long an answer takes, so the panel goes through its working state first.
pub const DELAY: Duration = Duration::from_millis(350);

pub const FIXES: [(&str, &str); 10] = [("i have", "I have"), ("its look", "it looks"), ("need to", "needs to"), ("teh ", "the "), ("recieve", "receive"), MOVED, PLACE, OWN, FIGURES, SPACES];
/// Words the stand-in puts in another place: two marks on the paper, one fix (`moves.rs`).
const MOVED: (&str, &str) = ("give to Sam the notes", "give the notes to Sam");
/// Half a place, which on its own could be somebody's name (`names.rs` knows it by the word before).
const PLACE: (&str, &str) = ("Yrok", "York");
/// A spelling Iris takes for a mistake: the stand-in's one word to offer to keep (`Answer::keep`).
const OWN: (&str, &str) = ("colour", "color");
/// Numbers Iris writes its own way, each one fix: undone by halves, a million was "1" (`model::words`).
const FIGURES: (&str, &str) = ("1000000 , pay by 1030", "1,000,000. Pay by 10:30");
/// A fix with nothing in it but a space moved.
const SPACES: (&str, &str) = ("Sam ,thanks", "Sam, thanks");
/// A name the stand-in changes, as the model sometimes does. It never reaches the panel or Quick
/// Fix: `names.rs` puts it back, as it does in the model's own answers.
const NAME: (&str, &str) = ("Abhijyan", "Abhijeet");
pub const REWRITE_CUE: &str = "rewrite all of this";
pub const LOSES_LIST_CUE: &str = "lose most of my list";
/// A tone hands back the first and the last line alone.
pub const LOSES_TEXT_CUE: &str = "skip most of this";
pub const TIMEOUT_CUE: &str = "take too long";
const REWRITTEN: &str = "Here is a completely different sentence that says the same thing in other words.";
/// Drafts in another language the stand-in can "translate", so a translated answer reads as one.
const TRANSLATIONS: [(&str, &str); 1] = [("bhai order kal tak aa jayega, customer ko bol do", "The order will arrive by tomorrow, please tell the customer.")];

/// The model the seeded brain has on disk (the one a new Mac gets).
pub const MODEL: &str = "mlx-community/gemma-4-E4B-it-assistant-bf16";

/// `--mock-answers` was asked for.
pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::args().any(|a| a == "--mock-answers"))
}

/// The built-in tones a new Mac shows, Fix first (`Mode.builtInTones`' first four).
pub fn tones() -> Vec<Mode> {
    [("fix", "Fix"), ("professional", "Professional"), ("friendly", "Friendly"), ("concise", "Shorter"), ("clearer", "Clearer")]
        .iter()
        .map(|(id, label)| Mode { id: (*id).into(), label: (*label).into(), instruction: String::new() })
        .collect()
}

thread_local! {
    static APP: RefCell<Option<AsyncApp>> = const { RefCell::new(None) };
}

/// Time between streamed words, `--mock-pace <ms>`: none streams the answer whole.
pub fn pace() -> Option<Duration> {
    static PACE: OnceLock<u64> = OnceLock::new();
    let ms = *PACE.get_or_init(|| {
        let args: Vec<String> = std::env::args().collect();
        args.iter().position(|a| a == "--mock-pace").and_then(|i| args.get(i + 1)).and_then(|v| v.parse().ok()).unwrap_or(0)
    });
    (ms > 0).then(|| Duration::from_millis(ms))
}

/// Time to hold `Engine::Idle` (`Phase::Preparing`) on the first mock check before marking the
/// model loaded, `--mock-wake <ms>`: defaults to `DELAY` (350 ms).
pub fn wake_delay() -> Duration {
    static WAKE: OnceLock<u64> = OnceLock::new();
    let ms = *WAKE.get_or_init(|| {
        let args: Vec<String> = std::env::args().collect();
        args.iter().position(|a| a == "--mock-wake").and_then(|i| args.get(i + 1)).and_then(|v| v.parse().ok()).unwrap_or(0)
    });
    if ms > 0 { Duration::from_millis(ms) } else { DELAY }
}

/// `text` as it streams in a word at a time: each prefix ending at the end of a word.
pub fn word_prefixes(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_word = false;
    for (i, c) in text.char_indices() {
        if c.is_whitespace() && in_word {
            out.push(text[..i].to_string());
        }
        in_word = !c.is_whitespace();
    }
    if in_word {
        out.push(text.to_string());
    }
    out
}

static WAKE_READY_AT: Mutex<Option<Instant>> = Mutex::new(None);

/// Seeds the brain's entity as a set-up Mac's, and keeps a handle for answering later.
pub fn start(brain: &Entity<Brain>, cx: &mut App) {
    if let Ok(mut w) = WAKE_READY_AT.lock() {
        *w = None;
    }
    APP.with(|a| *a.borrow_mut() = Some(cx.to_async()));
    brain.update(cx, |b, cx| {
        b.alive = true;
        b.models = vec![model(true)];
        b.recommended = Some(MODEL.into());
        b.chosen = Some(MODEL.into());
        b.set_engine(Engine::Idle, cx);
    });
    // The stand-in model's file, in the stand-in's usual folder, so moving it to another folder
    // can be driven for real. A chosen folder already in the settings is used as it is.
    if crate::app::with_settings(|s| s.model_folder.is_none()) {
        let file = usual_folder().join(MODEL_FILE);
        if std::fs::metadata(&file).map(|m| m.len()).ok() != Some(MODEL_FILE_BYTES) {
            let _ = std::fs::create_dir_all(usual_folder());
            let _ = std::fs::write(&file, vec![b'i'; MODEL_FILE_BYTES as usize]);
        }
    }
    configured(1, cx);
}

/// The stand-in model's one file, as a Windows model is one file.
pub const MODEL_FILE: &str = "iris-stand-in.gguf";
const MODEL_FILE_BYTES: u64 = 1 << 20;

/// Where the stand-in keeps its model unless another folder is chosen.
pub fn usual_folder() -> std::path::PathBuf {
    crate::store::home().join("stand-in-models")
}

fn model(downloaded: bool) -> ModelInfo {
    ModelInfo {
        id: MODEL.into(),
        download_size: "3.4 GB".into(),
        downloaded,
        moved_paths: vec![MODEL_FILE.into(), format!("{MODEL_FILE}.part")],
        own_paths: vec![MODEL_FILE.into(), format!("{MODEL_FILE}.part")],
        largest_file_bytes: MODEL_FILE_BYTES,
        files: vec![(MODEL_FILE.into(), MODEL_FILE_BYTES, None)],
        ..Default::default()
    }
}

/// The stand-in's `hello` after a `configure` (or a `refresh`) with `token`: the folder in use,
/// whether it's there, and whether the model's file is in it.
pub fn configured(token: i64, cx: &mut App) {
    let chosen = crate::live_place::wire();
    let folder = chosen.get("path").and_then(|p| p.as_str()).map(std::path::PathBuf::from).unwrap_or_else(usual_folder);
    let there = folder.is_dir();
    let downloaded = there && std::fs::metadata(folder.join(MODEL_FILE)).map(|m| m.len()).ok() == Some(MODEL_FILE_BYTES);
    let place = brain::FolderNews {
        token: Some(token),
        there,
        folder: folder.to_string_lossy().into_owned(),
        usual: usual_folder().to_string_lossy().into_owned(),
        held: false,
    };
    // As the helper's does, it arrives a turn later, never inside the call that asked.
    cx.defer(move |cx| brain::stand_in_hello(vec![model(downloaded)], place, cx));
}

/// The stand-in lets go of its file at once (it never has it open).
pub fn hold(on: bool, done: Box<dyn FnOnce(bool, &mut App)>, cx: &mut App) {
    cx.defer(move |cx| {
        if let Some(b) = brain::get(cx) {
            b.update(cx, |b, cx| {
                b.place.held = on;
                if on {
                    b.set_engine(Engine::Idle, cx);
                }
                cx.notify();
            });
        }
        done(true, cx);
    });
}

/// The model as loaded (`Engine::Ready`), as the real brain says once a check has woken it: from
/// then on a new tone writes at once instead of saying it's loading the model.
fn loaded(cx: &mut App) {
    let Some(b) = brain::get(cx) else { return };
    let model = crate::app::settings().model.unwrap_or_else(|| MODEL.into());
    if matches!(&b.read(cx).engine, Engine::Ready(m) if *m == model) {
        return;
    }
    b.update(cx, |b, cx| b.set_engine(Engine::Ready(model), cx));
    cx.refresh_windows();
}

/// Answers check `id` after `DELAY` (unless it's cancelled first: `brain::deliver` finds no one),
/// a word at a time at `pace()` when that's set.
pub fn answer_later(id: i64, text: &str, mode: &Mode) {
    let Some(acx) = APP.with(|a| a.borrow().clone()) else { return };
    let (text, mode) = (text.to_string(), mode.clone());
    let pace = pace();
    let wake = wake_delay();
    acx.clone().foreground_executor().spawn(async move {
        let already_ready = acx.update(|cx| {
            brain::get(cx).is_some_and(|b| matches!(b.read(cx).engine, Engine::Ready(_)))
        });
        let wait = if already_ready {
            DELAY
        } else {
            // Share one wake deadline across overlapping checks while the mock model is booting
            // so switching tones mid-wake finishes when the model is ready instead of restarting.
            let now = Instant::now();
            let target = WAKE_READY_AT
                .lock()
                .map(|mut g| *g.get_or_insert_with(|| now + wake))
                .unwrap_or(now + wake);
            target.saturating_duration_since(now).max(DELAY)
        };
        acx.background_executor().timer(wait).await;
        // `engine stopped`: nothing is left to answer, and the panel says so.
        if acx.update(|cx| brain::get(cx).is_some_and(|b| b.read(cx).engine.keeps_stopping())) {
            acx.update(|cx| brain::deliver(id, Event::Failed(brain::gone_problem(true)), cx));
            return;
        }
        // The model answered, so it's loaded now, as the real brain's is after its first check.
        acx.update(loaded);
        let failed = failure(&text);
        let foreign = looks_non_english(&text);
        let (a, changed) = answer(&text, &mode, foreign);
        if let Some(pace) = pace {
            // A check that runs out of time has written some of it first.
            let streamed = match &failed {
                Some(p) if p.can_retry => {
                    let words = word_prefixes(&text);
                    words[..words.len() / 2].to_vec()
                }
                Some(_) => vec![],
                None => word_prefixes(&a.text),
            };
            for partial in streamed {
                let gone = acx.update(|cx| {
                    brain::deliver(id, Event::Partial(partial), cx);
                    !brain::waiting(id)
                });
                if gone {
                    return;
                }
                acx.background_executor().timer(pace).await;
            }
        }
        let event = match failed {
            Some(p) => Event::Failed(p),
            None => Event::Finished(a, changed),
        };
        let _ = acx.update(|cx| brain::deliver(id, event, cx));
    }).detach();
}

/// A check that fails, in the words the model's failures have (`ProblemNote`), or none.
pub fn failure(text: &str) -> Option<brain::Problem> {
    let read = text.trim();
    let (note, lead, detail, can_retry, circled, why) = if read.chars().count() == 1 {
        ("just one letter? give me a sentence", "too short to rewrite",
         format!("Iris read \u{201C}{read}\u{201D}, which is too short to rewrite. Your text wasn't changed."), false, true, CheckWhy::Empty)
    } else if read.to_lowercase().contains(TIMEOUT_CUE) {
        ("ran out of time. one more go?", "ran out of time", "Iris stopped and left your text alone. Try again.".into(), true, false, CheckWhy::TimedOut)
    } else {
        return None;
    };
    Some(brain::Problem { note: note.into(), lead: lead.into(), detail, can_retry, circled, check_failed: true, why, number: None })
}

/// The canned answer for `text` in `mode` (`MockAnswers.answer`), and how many words it changed.
pub fn answer(text: &str, mode: &Mode, translated: bool) -> (Answer, usize) {
    let mut fixed = text.to_string();
    for (wrong, right) in FIXES {
        fixed = fixed.replace(wrong, right);
    }
    if text.to_lowercase().contains(REWRITE_CUE) {
        fixed = REWRITTEN.into();
    }
    if translated && let Some((_, english)) = TRANSLATIONS.iter().find(|(from, _)| text.trim() == *from) {
        fixed = english.to_string();
    }
    let is_fix = mode.id == "fix";
    if is_fix && !translated {
        fixed = fixed.replace(NAME.0, NAME.1);
        while fixed.contains("\n\n\n") {
            fixed = fixed.replace("\n\n\n", "\n\n");
        }
        let mut segments = crate::model::diff(text, &fixed);
        let dictionary = crate::names::Dictionary::default();
        if let Some((kept, _)) = crate::names::keep(&segments, &|word| dictionary.knows(word)) {
            segments = kept;
            fixed = crate::model::answer_text(&segments);
        }
        let segments = crate::model::one_mark_each(segments);
        let verdict = verdict(text, &fixed, &segments);
        let changed = changed_words(&segments);
        let keep = if text.contains(OWN.0) { vec![(OWN.0.into(), OWN.1.into())] } else { vec![] };
        return (Answer::with(true, fixed, segments, Some(verdict), false, keep), changed);
    }
    let keeps_everything = !is_fix && mode.id != "concise" && !mode.id.starts_with("custom-");
    let loses_list = keeps_everything && text.to_lowercase().contains(LOSES_LIST_CUE);
    let loses_text = keeps_everything && text.to_lowercase().contains(LOSES_TEXT_CUE);
    if loses_list {
        fixed = fixed.trim_end().lines().last().unwrap_or_default().into();
    }
    if loses_text {
        let lines: Vec<&str> = fixed.trim_end().lines().collect();
        fixed = format!("{}\n{}", lines[0], lines[lines.len() - 1]);
    }
    let lost = if loses_list {
        Some(crate::model::LostLines::all_of(text))
    } else {
        loses_text.then(|| crate::model::LostLines::sentences_of(text, &fixed))
    };
    let toned = if is_fix { fixed } else { format!("{}: {fixed}", mode.label) };
    let segments = crate::model::one_mark_each(crate::model::diff(text, &toned));
    let changed = changed_words(&segments);
    let mut answer = Answer::with(is_fix, toned, segments, None, translated, vec![]);
    answer.lost_lines = lost;
    (answer, changed)
}

/// `FixGuard.evaluate`'s verdict: nothing changed, a real proofread, or a rewrite (more than
/// 40% of the words changed, on a draft of six words or more).
fn verdict(original: &str, corrected: &str, segments: &[Seg]) -> Verdict {
    let total = words(original).max(1);
    if corrected == original || segments.iter().all(|s| matches!(s, Seg::Same(_))) {
        Verdict::Unchanged
    } else if total >= 6 && changed_words(segments) as f64 / total as f64 > 0.4 {
        Verdict::Heavy
    } else {
        Verdict::Minor
    }
}

fn words(s: &str) -> usize {
    s.split_whitespace().count()
}

/// `FixGuard.changedWords`: each run of changes counts the larger of what it removed and added.
pub fn changed_words(segments: &[Seg]) -> usize {
    let (mut changed, mut removed, mut added) = (0, 0, 0);
    for s in segments {
        match s {
            Seg::Removed(t) => removed += words(t),
            Seg::Added(t) => added += words(t),
            Seg::Same(_) => {
                changed += removed.max(added);
                removed = 0;
                added = 0;
            }
        }
    }
    changed + removed.max(added)
}

/// `LanguageCheck.looksNonEnglish`: mostly non-Latin letters, or (four lowercase words or more)
/// the Mac's language recognizer gives English under 0.3. (Swift also asks the spell checker how
/// many words it doesn't know; the canned drafts don't need it.)
pub fn looks_non_english(text: &str) -> bool {
    let letters: Vec<char> = text.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.len() < 8 {
        return false;
    }
    let latin = letters.iter().filter(|c| (**c as u32) < 0x250).count();
    if (latin as f64) / (letters.len() as f64) < 0.6 {
        return true;
    }
    let lower = text.split(|c: char| !c.is_alphabetic() && c != '\'')
        .filter(|w| w.chars().count() > 1 && !w.chars().next().is_some_and(char::is_uppercase))
        .count();
    if lower < 4 {
        return false;
    }
    english_share(text) < 0.3
}

/// How English `NLLanguageRecognizer` thinks `text` is, 0 to 1.
#[cfg(target_os = "macos")]
fn english_share(text: &str) -> f64 {
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2_foundation::NSString;
    #[link(name = "NaturalLanguage", kind = "framework")]
    unsafe extern "C" {}
    let Some(class) = AnyClass::get(c"NLLanguageRecognizer") else { return 1.0 };
    unsafe {
        let r: Option<Retained<AnyObject>> = msg_send![class, new];
        let Some(r) = r else { return 1.0 };
        let s = NSString::from_str(text);
        let _: () = msg_send![&*r, processString: &*s];
        let hyp: *mut AnyObject = msg_send![&*r, languageHypothesesWithMaximum: 3usize];
        if hyp.is_null() {
            return 0.0;
        }
        let en = NSString::from_str("en");
        let n: *mut AnyObject = msg_send![hyp, objectForKey: &*en];
        if n.is_null() { 0.0 } else { msg_send![n, doubleValue] }
    }
}

#[cfg(not(target_os = "macos"))]
fn english_share(_text: &str) -> f64 {
    1.0
}

#[cfg(test)]
mod tests {
    use super::{REWRITTEN, answer, looks_non_english, tones, word_prefixes};
    use crate::brain::Mode;
    use crate::model::Verdict;

    // The drafts scripts/verify/journeys.py puts in the practice box.
    const FIXABLE: &str = "hey, i have checked the PR and its look fine but one thing need to change before merge";
    const FIXED: &str = "hey, I have checked the PR and it looks fine but one thing needs to change before merge";
    const CLEAN: &str = "Can you review this when you get a chance?";
    const REWRITE: &str = "please rewrite all of this, i have a draft that need to change";
    const FOREIGN: &str = "bhai order kal tak aa jayega, customer ko bol do";

    fn fix() -> Mode {
        Mode::fix()
    }

    #[test]
    fn a_slow_answer_streams_a_word_at_a_time() {
        assert_eq!(word_prefixes("Hey  there,\nlead "), vec!["Hey", "Hey  there,", "Hey  there,\nlead"]);
        assert!(word_prefixes("   ").is_empty());
        assert_eq!(word_prefixes(FIXED).last().map(String::as_str), Some(FIXED));
    }

    #[test]
    fn fixable_is_a_small_fix() {
        let (a, changed) = answer(FIXABLE, &fix(), looks_non_english(FIXABLE));
        assert_eq!(a.text, FIXED);
        assert_eq!(a.verdict, Some(Verdict::Minor));
        assert!(!a.translated);
        assert_eq!(changed, 4);
    }

    #[test]
    fn clean_is_unchanged() {
        let (a, _) = answer(CLEAN, &fix(), looks_non_english(CLEAN));
        assert_eq!(a.text, CLEAN);
        assert_eq!(a.verdict, Some(Verdict::Unchanged));
    }

    #[test]
    fn rewrite_is_heavy() {
        let (a, _) = answer(REWRITE, &fix(), looks_non_english(REWRITE));
        assert_eq!(a.text, REWRITTEN);
        assert_eq!(a.verdict, Some(Verdict::Heavy));
    }

    #[test]
    fn foreign_is_translated() {
        // Non-Latin scripts are detected on every OS; Romanized Hindi relies on macOS NLLanguageRecognizer.
        assert!(looks_non_english("कल ऑर्डर आ जाएगा, ग्राहक को बता दो"));
        #[cfg(target_os = "macos")]
        assert!(looks_non_english(FOREIGN));
        let (a, _) = answer(FOREIGN, &fix(), true);
        // Translated, so the panel's "Translated to English" reads true.
        assert_eq!(a.text, "The order will arrive by tomorrow, please tell the customer.");
        assert!(a.translated);
        assert_eq!(a.verdict, None);
    }

    #[test]
    fn a_tone_can_lose_a_list() {
        let list = "please lose most of my list\n- one\n- two\n- three\n- four\n- five\ncall me";
        for mode in &tones() {
            let (a, _) = answer(list, mode, false);
            let loses = mode.id != "fix" && mode.id != "concise";
            assert_eq!((a.lost_lines.is_some(), a.text.contains("three")), (loses, !loses), "{}", mode.id);
        }
        assert!(answer(FIXABLE, &tones()[1], false).0.lost_lines.is_none());
        let own = Mode { id: "custom-1".into(), label: "Summary".into(), instruction: String::new() };
        assert!(answer(list, &own, false).0.lost_lines.is_none(), "a tone of someone's own may be asked to cut");
        // journeys.py's LONG_LIST and LIST_LOST: one mark to click for the whole list.
        let long = "please lose most of my list\n- 4 brake pads\n- 2 oil filters\n- wiper blades\n- 1 fan belt\n- spark plugs x8\n- coolant 5l\ncall me if anything is missing";
        let (a, _) = answer(long, &tones()[1], false);
        assert_eq!(a.text, "Professional: call me if anything is missing");
        assert_eq!(answer(long, &tones()[0], false).0.text, long);
        let marks: Vec<_> = a.changes().iter().map(|c| crate::marks::spoken(c, crate::model::One::Change, None)).collect();
        assert!(marks.len() == 1 && marks[0].contains("brake pads"), "{marks:?}");
    }

    #[test]
    fn a_tone_names_itself() {
        let t = &tones()[1];
        let (a, _) = answer(FIXABLE, t, false);
        assert_eq!(a.text, format!("Professional: {FIXED}"));
        assert!(!a.fix);
    }
}
