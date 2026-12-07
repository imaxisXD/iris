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
    pub fn knows(&self, word: &str) -> bool {
        let checkers: Vec<&ISpellChecker> = [&self.american, &self.british].into_iter().flatten().collect();
        checkers.is_empty() || checkers.iter().any(|c| Self::flags(c, word).is_empty())
    }
}

/// Fast non-COM pre-check for `looks_foreign`: returns `Ok(true)` for non-Latin scripts,
/// `Ok(false)` when too short or when Hinglish density is below the minimum threshold (0.08),
/// or `Err((words, hinglish))` only when English dictionaries are needed to decide.
fn precheck_foreign(text: &str) -> Result<bool, (Vec<String>, f64)> {
    let letters: Vec<char> = text.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.len() < 8 {
        return Ok(false);
    }
    let latin = letters.iter().filter(|c| (**c as u32) < 0x250).count();
    if (latin as f64) / (letters.len() as f64) < 0.6 {
        return Ok(true);
    }
    let words: Vec<String> = text.split(|c: char| !c.is_alphabetic() && c != '\'' && c != '\u{2019}')
        .filter(|w| w.chars().count() > 1 && !w.chars().next().is_some_and(char::is_uppercase))
        .map(|w| w.replace('\u{2019}', "'"))
        .collect();
    if words.len() < 4 {
        return Ok(false);
    }
    let hinglish = words.iter().filter(|w| {
        let lower = w.to_lowercase();
        HINGLISH.binary_search(&lower.as_str()).is_ok()
    }).count() as f64 / words.len() as f64;
    // Neither threshold in `finish_foreign` can be met when hinglish < 0.08; skip all
    // per-word COM dictionary calls on plain English drafts.
    if hinglish < 0.08 {
        return Ok(false);
    }
    Err((words, hinglish))
}

fn finish_foreign(words: &[String], hinglish: f64, dict: &Dictionaries) -> bool {
    if !dict.available() {
        return false;
    }
    // Deduplicate COM dictionary queries on repeated words while counting all word occurrences.
    let mut cache = std::collections::HashMap::<&str, bool>::with_capacity(words.len());
    let unknown = words.iter().filter(|w| {
        let known = *cache.entry(w.as_str()).or_insert_with(|| dict.knows(w));
        !known
    }).count() as f64 / words.len() as f64;
    // Tuned on 3,214 drafts against the Mac's own answers: 99.7% the same. Of the 11 others, six
    // are the Mac's misses (Hinglish it took for English, "fyi im wfh tmrw" taken for Hindi);
    // five are Windows', mostly English with a Hinglish word or two ("accha, so the demo is at
    // 3 tomorrow na?").
    (hinglish >= 0.2 && unknown >= 0.25) || (hinglish >= 0.08 && unknown >= 0.5)
}

/// `LanguageCheck.looksNonEnglish` for Windows, without the Mac's language recognizer: a
/// non-Latin script, or (romanized Hindi) enough Hinglish words and words no English dictionary
/// knows. The thresholds are tuned against the Mac's own answers.
#[cfg(feature = "tooling")]
pub fn looks_foreign(text: &str, dict: &Dictionaries) -> bool {
    match precheck_foreign(text) {
        Ok(result) => result,
        Err((words, hinglish)) => finish_foreign(&words, hinglish, dict),
    }
}

/// Like `looks_foreign`, but invokes `with_dict` only when Hinglish density is >= 0.08 so plain
/// English and non-Latin drafts never pay COM / `ISpellChecker` initialization or lookup costs.
pub fn looks_foreign_lazy<F>(text: &str, with_dict: F) -> bool
where
    F: FnOnce(&dyn Fn(&Dictionaries) -> bool) -> bool,
{
    match precheck_foreign(text) {
        Ok(result) => result,
        Err((words, hinglish)) => with_dict(&|dict| finish_foreign(&words, hinglish, dict)),
    }
}

/// Words of romanized Hindi that are never English words, the ones a Hinglish draft can't do
/// without. Ambiguous ones ("main", "do", "to", "me", "the") are left out.
pub const HINGLISH: &[&str] = &[
    "aa", "aaj", "aana", "aap", "aapka", "aapki", "aata", "aate", "aati", "aaya", "aaye", "aayi", "abe",
    "abhi", "accha", "acha", "achha", "agle", "agli", "apna", "apne", "apni", "arre", "aur", "baad", "baar",
    "bahut", "baje", "bas", "bata", "batao", "bataya", "bhai", "bhej", "bheja", "bhejo", "bhi", "bohot", "bol",
    "bola", "bolo", "chahiye", "chalo", "de", "dedo", "dekh", "dekha", "dekho", "dena", "di", "dijiye", "din",
    "diya", "dunga", "dungi", "ek", "fir", "gaya", "gaye", "gayi", "ghar", "h", "haan", "haanji", "hafte",
    "hai", "hain", "hamara", "hamare", "hi", "ho", "hoga", "hogi", "hona", "hoon", "hota", "hote", "hoti",
    "hu", "hua", "hui", "hum", "humare", "humein", "humse", "hun", "isko", "itna", "itni", "jaata", "jaate",
    "jaati", "jaega", "jaldi", "jana", "jao", "jayega", "jayegi", "ji", "ka", "kaafi", "kaam", "kab", "kahan",
    "kaise", "kal", "kam", "kar", "karenge", "karke", "karna", "karo", "karta", "karte", "karti", "karunga",
    "karungi", "kaun", "kb", "ke", "ki", "kijiye", "kitna", "kitne", "kiya", "kiye", "ko", "koi", "kuch",
    "kya", "kyon", "kyu", "kyuki", "kyun", "le", "lekin", "lena", "lijiye", "liya", "liye", "lo", "log",
    "lunga", "lungi", "magar", "mai", "mat", "matlab", "mein", "mera", "mere", "meri", "mil", "mila", "mili",
    "mujhe", "mushkil", "na", "nahi", "nahin", "nai", "nhi", "par", "pata", "paunga", "payega", "pe", "pehle",
    "phir", "raat", "raha", "rahe", "rahi", "ruko", "saath", "sab", "sakta", "sakte", "sakti", "samajh", "se",
    "shaam", "shuru", "sirf", "subah", "suno", "teen", "tera", "tere", "teri", "tha", "theek", "thi", "thik",
    "thoda", "tk", "toh", "tu", "tujhe", "tum", "tumhara", "tumhe", "tumko", "unka", "unki", "unko", "usko",
    "utna", "voh", "wala", "wale", "wali", "wapas", "waqt", "wo", "woh", "ya", "yaar", "ye", "yeh", "zyada",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn precheck_skips_com_for_english_short_and_non_latin() {
        assert_eq!(precheck_foreign("hi there"), Ok(false));
        assert_eq!(
            precheck_foreign("Please send the updated deck before Friday afternoon."),
            Ok(false)
        );
        assert_eq!(precheck_foreign("कल सुबह मीटिंग का समय बदल गया है।"), Ok(true));
        assert!(
            precheck_foreign("kal subah meeting ka time badal gaya hai yaar").is_err(),
            "Hinglish with density >= 0.08 must defer to dictionary check"
        );
        // Single stray Hinglish token in a long English paragraph stays below 0.08 -> no COM.
        assert_eq!(
            precheck_foreign(
                "Please review the quarterly roadmap document and share comments with engineering product design legal finance operations marketing yaar"
            ),
            Ok(false)
        );
        // Curly apostrophes from Word/Teams/Outlook stay intact and normalize to ASCII `'`.
        let Err((words, _)) = precheck_foreign("yaar didn\u{2019}t isn\u{2019}t working bhai") else {
            panic!("expected dictionary defer");
        };
        assert!(words.iter().any(|w| w == "didn't"));
        assert!(words.iter().any(|w| w == "isn't"));
        // HINGLISH must stay sorted for binary_search.
        assert!(HINGLISH.windows(2).all(|w| w[0] < w[1]));
    }
}
