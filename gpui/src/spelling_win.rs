//! Windows: the English dictionaries Fix and the language check lean on, from Windows' own
//! spell checker (ISpellChecker, Windows 8 and later): American English always, British English
//! too when Windows has it (Indian English spells the British way, as on the Mac).
//!
//! The Mac computes these in the brain (NSSpellChecker, NLLanguageRecognizer); on Windows the
//! app does, and sends them with each check (`brain::check`).

use windows::core::HSTRING;
use windows::Win32::Globalization::{ISpellChecker, ISpellCheckerFactory, SpellCheckerFactory};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};

pub struct Dictionaries {
    american: Option<ISpellChecker>,
    british: Option<ISpellChecker>,
    com_init: bool,
}

impl Drop for Dictionaries {
    fn drop(&mut self) {
        // Release COM interfaces before uninitializing COM on this thread.
        self.american = None;
        self.british = None;
        if self.com_init {
            unsafe { CoUninitialize() };
        }
    }
}

impl Dictionaries {
    pub fn open() -> Dictionaries {
        unsafe {
            let com_init = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let Ok(f) = CoCreateInstance::<_, ISpellCheckerFactory>(&SpellCheckerFactory, None, CLSCTX_INPROC_SERVER) else {
                return Dictionaries { american: None, british: None, com_init };
            };
            let make = |tag: &str| {
                let tag = HSTRING::from(tag);
                if f.IsSupported(&tag).map(|b| b.as_bool()).unwrap_or(false) { f.CreateSpellChecker(&tag).ok() } else { None }
            };
            Dictionaries { american: make("en-US"), british: make("en-GB"), com_init }
        }
    }

    pub fn available(&self) -> bool {
        self.american.is_some() || self.british.is_some()
    }

    fn flags(checker: &ISpellChecker, text: &str) -> Vec<(usize, usize)> {
        let mut out = vec![];
        unsafe {
            let Ok(errors) = checker.Check(&HSTRING::from(text)) else { return out };
            loop {
                let mut e = None;
                if errors.Next(&mut e).is_err() {
                    break;
                }
                let Some(e) = e else { break };
                if let (Ok(start), Ok(len)) = (e.StartIndex(), e.Length()) {
                    out.push((start as usize, len as usize));
                }
            }
        }
        out
    }

    /// Whether either dictionary knows the word.
    #[allow(dead_code)]
    pub fn knows(&self, word: &str) -> bool {
        let checkers: Vec<&ISpellChecker> = [&self.american, &self.british].into_iter().flatten().collect();
        checkers.is_empty() || checkers.iter().any(|c| Self::flags(c, word).is_empty())
    }

    /// Whether every dictionary Windows has knows the word (so also when it has none).
    pub fn all_know(&self, word: &str) -> bool {
        [&self.american, &self.british].into_iter().flatten().all(|c| Self::flags(c, word).is_empty())
    }

    /// Counts how many word occurrences in `words` are unknown to BOTH `en-US` and `en-GB`,
    /// batching all unique words into at most ONE `ISpellChecker::Check` COM call per dictionary
    /// instead of `2 × N` per-word COM round-trips.
    pub fn unknown_occurrences(&self, words: &[String]) -> usize {
        if !self.available() || words.is_empty() {
            return 0;
        }
        let mut counts: std::collections::HashMap<&str, usize> = std::collections::HashMap::with_capacity(words.len());
        let mut unique: Vec<&str> = Vec::with_capacity(words.len());
        for w in words {
            let entry = counts.entry(w.as_str()).or_insert_with(|| {
                unique.push(w.as_str());
                0
            });
            *entry += 1;
        }
        let flagged_in = |checker: &ISpellChecker, list: &[&str]| -> Vec<bool> {
            let (joined, spans) = join_with_utf16_spans(list);
            let errs = Self::flags(checker, &joined);
            mark_flagged_words(&spans, &errs)
        };
        let mut unknown_words: Vec<&str> = match &self.american {
            Some(us) => {
                let flags = flagged_in(us, &unique);
                unique.iter().zip(flags).filter_map(|(&w, bad)| bad.then_some(w)).collect()
            }
            None => unique,
        };
        if !unknown_words.is_empty()
            && let Some(gb) = &self.british
        {
            let flags = flagged_in(gb, &unknown_words);
            unknown_words = unknown_words.into_iter().zip(flags).filter_map(|(w, bad)| bad.then_some(w)).collect();
        }
        unknown_words.into_iter().map(|w| counts.get(w).copied().unwrap_or(0)).sum()
    }
}

/// Joins `words` with single spaces and returns `(joined, utf16_spans)` where each span is
/// `(start_utf16, len_utf16)` matching `ISpellChecker::Check`'s `StartIndex`/`Length` units.
fn join_with_utf16_spans(words: &[&str]) -> (String, Vec<(usize, usize)>) {
    let cap: usize = words.iter().map(|w| w.len() + 1).sum();
    let mut joined = String::with_capacity(cap);
    let mut spans = Vec::with_capacity(words.len());
    let mut utf16_pos = 0usize;
    for (i, &w) in words.iter().enumerate() {
        if i > 0 {
            joined.push(' ');
            utf16_pos += 1;
        }
        let len16 = w.encode_utf16().count();
        spans.push((utf16_pos, len16));
        joined.push_str(w);
        utf16_pos += len16;
    }
    (joined, spans)
}

/// Marks each word span as flagged if any error `(start, len)` overlaps `[word_start, word_end)`.
fn mark_flagged_words(spans: &[(usize, usize)], errors: &[(usize, usize)]) -> Vec<bool> {
    let mut out = vec![false; spans.len()];
    if spans.is_empty() || errors.is_empty() {
        return out;
    }
    for &(es, el) in errors {
        let ee = es.saturating_add(el.max(1));
        // Binary search for the first word whose end > es.
        let mut lo = spans.partition_point(|&(ws, wl)| ws.saturating_add(wl) <= es);
        while lo < spans.len() {
            let (ws, wl) = spans[lo];
            if ws >= ee {
                break;
            }
            if ws.saturating_add(wl) > es {
                out[lo] = true;
            }
            lo += 1;
        }
    }
    out
}

fn finish_foreign(words: &[String], hinglish: f64, dict: &Dictionaries) -> bool {
    if !dict.available() {
        return false;
    }
    let unknown = dict.unknown_occurrences(words) as f64 / words.len() as f64;
    crate::language::reads_as_hindi(hinglish, unknown)
}

/// Fast pure-Rust pre-check: returns `Some(bool)` for plain English, short drafts, and non-Latin
/// scripts (<0.05 ms, zero COM), or `None` only when Hinglish density >= 0.08 requires COM
/// `ISpellChecker` lookup.
pub fn precheck_foreign_fast(text: &str) -> Option<bool> {
    crate::language::precheck(text).ok()
}

/// Runs the COM `ISpellChecker` foreign-language check on a dedicated MTA worker thread
/// (`iris-spell`), never calling `CoInitializeEx(COINIT_MULTITHREADED)` on GPUI's STA main thread.
pub fn check_foreign_mta(text: String) -> bool {
    let (words, hinglish) = match crate::language::precheck(&text) {
        Ok(result) => return result,
        Err(pair) => pair,
    };
    type SpellJob = Box<dyn FnOnce(&Dictionaries) + Send>;
    static TX: std::sync::OnceLock<std::sync::mpsc::Sender<SpellJob>> = std::sync::OnceLock::new();
    let tx = TX.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<SpellJob>();
        let _ = std::thread::Builder::new().name("iris-spell".into()).spawn(move || {
            let dict = Dictionaries::open();
            while let Ok(job) = rx.recv() {
                job(&dict);
            }
            drop(dict);
        });
        tx
    });
    let (reply_tx, reply_rx) = std::sync::mpsc::sync_channel(1);
    if tx
        .send(Box::new(move |dict| {
            let _ = reply_tx.send(finish_foreign(&words, hinglish, dict));
        }))
        .is_err()
    {
        return false;
    }
    reply_rx.recv().unwrap_or(false)
}

/// `LanguageCheck.looksNonEnglish` for Windows, without the Mac's language recognizer: a
/// non-Latin script, or (romanized Hindi) enough Hinglish words and words no English dictionary
/// knows. The thresholds are tuned against the Mac's own answers.
#[cfg(feature = "tooling")]
pub fn looks_foreign(text: &str, dict: &Dictionaries) -> bool {
    match crate::language::precheck(text) {
        Ok(result) => result,
        Err((words, hinglish)) => finish_foreign(&words, hinglish, dict),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batched_utf16_spans_and_error_overlap_mapping() {
        let words = ["hello", "didn't", "🚀x", "yaar", "bhai"];
        let (joined, spans) = join_with_utf16_spans(&words);
        assert_eq!(joined, "hello didn't 🚀x yaar bhai");
        // UTF-16 lengths: "hello"=5 (0..5), "didn't"=6 (6..12), "🚀x"=3 (13..16),
        // "yaar"=4 (17..21), "bhai"=4 (22..26).
        assert_eq!(spans, vec![(0, 5), (6, 12 - 6), (13, 3), (17, 4), (22, 4)]);

        // Flag "yaar" (17, 4) and a multi-word span covering "didn't 🚀x" (6, 10).
        let flagged = mark_flagged_words(&spans, &[(6, 10), (17, 4)]);
        assert_eq!(flagged, vec![false, true, true, true, false]);

        // Error on only the separating space (5, 1) must not flag either neighbor.
        assert_eq!(mark_flagged_words(&spans, &[(5, 1)]), vec![false; 5]);
        assert_eq!(mark_flagged_words(&spans, &[]), vec![false; 5]);
    }
}
