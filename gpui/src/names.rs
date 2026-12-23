//! People's names stay as they were typed. The model sometimes takes a name for a mistake: it
//! writes the commoner spelling ("Niel" → "Neil", "Issac" → "Isaac"), or something that isn't a
//! name at all ("Aoifes laptop" → "Aofe's laptop"). Fix puts the writer's spelling back and keeps
//! the rest, before the panel or Quick Fix sees the answer.
//!
//! A misspelt word is told from a name by the computer's own dictionaries (measured on 296 drafts
//! through the real model): a typo is a word no dictionary has, and its fix is one they do. So a
//! change is to a name when the writer's word was a proper name already, when Iris's isn't a word,
//! or when Iris's is a proper name itself. Days, months, places and well-known products are proper
//! names too, and people do mistype those, so `EVERYDAY` lets them be fixed.
//!
//! What it can't tell: a name you mistyped (it stays as typed), and a name changed into a plain
//! word ("Ducs" → "Dude's"). It's here and not in the brain because the Windows brain has no
//! dictionary. Tones are left alone: they rewrite, so words don't line up.

use std::cell::OnceCell;

use crate::model::{edits, Seg};

/// `segments` with the names put back, and which ones; none when no name was changed. `knows`:
/// whether an English dictionary has the word, written that way ("Paris" yes, "paris" no).
pub fn keep(segments: &[Seg], knows: &dyn Fn(&str) -> bool) -> Option<(Vec<Seg>, Vec<String>)> {
    let mut kept = Vec::new();
    let mut out: Vec<Seg> = Vec::with_capacity(segments.len());
    let original: String = segments.iter().filter_map(|s| if let Seg::Added(_) = s { None } else { Some(s.text()) }).collect();
    let (mut at, mut i) = (0, 0);
    while i < segments.len() {
        if let Seg::Same(s) = &segments[i] {
            at += s.len();
            out.push(segments[i].clone());
            i += 1;
            continue;
        }
        let (mut removed, mut added) = (String::new(), String::new());
        while let Some(seg) = segments.get(i).filter(|s| !matches!(s, Seg::Same(_))) {
            if let Seg::Removed(s) = seg { removed.push_str(s) } else { added.push_str(seg.text()) }
            i += 1;
        }
        let was = kept.len();
        let fixed = put_back(&original, at, &removed, &added, knows, &mut kept);
        at += removed.len();
        if kept.len() > was && fixed == removed {
            out.push(Seg::Same(removed));
            continue;
        }
        out.extend([Seg::Removed(removed), Seg::Added(fixed)].into_iter().filter(|s| !s.text().is_empty()));
    }
    (!kept.is_empty()).then(|| (crate::model::merge(out), kept))
}

/// `added` with the writer's names in it, for one run of changed words. `at`: where `removed`
/// starts in the `original`.
fn put_back(original: &str, at: usize, removed: &str, added: &str, knows: &dyn Fn(&str) -> bool, kept: &mut Vec<String>) -> String {
    let (old, new) = (words(removed), words(added));
    let has = |list: &[(usize, &str)], w: &str| list.iter().any(|(_, x)| same(x, w));
    let mut lost: Vec<(usize, &str)> = old.iter().filter(|(_, w)| !has(&new, w)).copied().collect();
    let mut out = String::with_capacity(added.len());
    let mut copied = 0;
    for &(start, theirs) in &new {
        if has(&old, theirs) {
            continue;
        }
        let (name, ending) = owner(theirs);
        // The nearest of the writer's words that's gone: the one this was.
        let Some((k, mine, far)) = lost.iter().enumerate()
            .map(|(k, (_, w))| { let w = without_ending(w, name, ending); (k, w, edits(w, name)) })
            .min_by_key(|(_, _, far)| *far)
        else { continue };
        let long = mine.chars().count().max(name.chars().count());
        let alike = far <= long / 2 && (far <= 2 || same(&mine[..first(mine)], &name[..first(name)]));
        // Both spellings are the writer's own ("Michael is late, tell Micheal"): one was a slip.
        let both = words(original).iter().any(|(_, w)| same(owner(w).0, name));
        let shouted = is_shouted(mine) && is_shouted(removed) || original.chars().all(|c| !c.is_lowercase());
        let starts = shouted || starts_sentence(&original[..at + lost[k].0]);
        if !alike || both || !is_name(mine, name, starts, knows) {
            continue;
        }
        let mine = if name.starts_with(char::is_uppercase) { capital(mine) } else { mine.to_string() };
        out.push_str(&added[copied..start]);
        out.push_str(&mine);
        out.push_str(ending);
        copied = start + theirs.len();
        kept.push(mine);
        lost.remove(k);
    }
    out.push_str(&added[copied..]);
    out
}

/// Whether changing `mine` to `theirs` changed a name. `starts`: it's the first word of a sentence
/// (or everything is in capitals), where a capital says nothing.
fn is_name(mine: &str, theirs: &str, starts: bool, knows: &dyn Fn(&str) -> bool) -> bool {
    let letters = |s: &str| s.chars().filter(|c| c.is_alphabetic()).flat_map(char::to_lowercase).collect::<String>();
    if !theirs.starts_with(char::is_uppercase) || mine.chars().count() < 2 || theirs.chars().count() < 2 || letters(mine) == letters(theirs) {
        return false;
    }
    let (plain_mine, plain) = (mine.to_lowercase(), theirs.to_lowercase());
    let word = OnceCell::new();
    let mine_is_a_word = || *word.get_or_init(|| knows(&plain_mine));
    // "make sure" → "Mark sure": a word, not a name, unless it's written as one.
    if (starts || mine.starts_with(char::is_lowercase)) && mine_is_a_word() {
        return false;
    }
    let (as_word, often_a_name) = (knows(&plain), NAMES_AND_WORDS.contains(&plain.as_str()));
    // The writer's was a proper name ("Marc", "Browne"). At the start of a sentence one can also be
    // a slip for a plain word ("Wen are you coming"), so there Iris's must be a name as well.
    if !mine_is_a_word() && knows(&titled(mine)) {
        return !starts || !as_word || often_a_name;
    }
    if EVERYDAY.contains(&plain.as_str()) {
        return false;
    }
    if as_word {
        return often_a_name && (!starts || matches!(plain.as_str(), "john" | "smith" | "martin" | "peter"));
    }
    true
}

/// Each word in `s` with where it starts: letters, with apostrophes inside.
fn words(s: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start = None;
    let letter = |c: char| c.is_alphanumeric() || matches!(c, '\'' | '’' | '\u{300}'..='\u{36f}');
    for (i, c) in s.char_indices().chain([(s.len(), ' ')]) {
        match (start, letter(c)) {
            (None, true) if c.is_alphanumeric() => start = Some(i),
            (Some(from), false) => {
                let w = s[from..i].trim_end_matches(['\'', '’']);
                if w.chars().any(char::is_alphabetic) && !w.chars().any(char::is_numeric) {
                    out.push((from, w));
                }
                start = None;
            }
            _ => {}
        }
    }
    out
}

/// "Sam's" as whose it is, and the "'s".
fn owner(w: &str) -> (&str, &str) {
    let base = w.strip_suffix("'s").or_else(|| w.strip_suffix("’s")).filter(|b| !b.is_empty()).unwrap_or(w);
    (base, &w[base.len()..])
}

/// The writer's word without its own "'s", or without the bare s they typed for one ("Shauns
/// laptop" → "Shawn's laptop").
fn without_ending<'a>(w: &'a str, name: &str, ending: &str) -> &'a str {
    let (base, own) = owner(w);
    match base.strip_suffix(['s', 'S']) {
        Some(short) if own.is_empty() && !ending.is_empty() && !short.is_empty() && edits(short, name) <= edits(base, name) => short,
        _ => base,
    }
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

fn first(s: &str) -> usize {
    s.chars().next().map_or(0, char::len_utf8)
}

fn capital(s: &str) -> String {
    let rest = first(s);
    s[..rest].to_uppercase() + &s[rest..]
}

/// "MICHEAL" as "Micheal", which is how a dictionary has it.
fn titled(s: &str) -> String {
    capital(&if is_shouted(s) { s.to_lowercase() } else { s.to_string() })
}

fn is_shouted(s: &str) -> bool {
    s.chars().filter(|c| c.is_alphabetic()).count() > 1 && !s.chars().any(char::is_lowercase)
}

/// Whether what comes after `before` is the first word of a sentence, a line or a list item.
fn starts_sentence(before: &str) -> bool {
    let before = before.trim_end_matches(|c: char| c != '\n' && (c.is_whitespace() || "\"'“”‘’(*-–•>".contains(c)));
    before.is_empty() || before.ends_with(['\n', '.', '!', '?', ':', ';', '…'])
}

/// Whether either English dictionary on this computer has a word. Opened when first asked, which
/// is only once a capitalised word was changed. Ask off the main thread.
#[derive(Default)]
pub struct Dictionary {
    #[cfg(windows)]
    open: OnceCell<crate::spelling_win::Dictionaries>,
}

impl Dictionary {
    #[cfg(target_os = "macos")]
    pub fn knows(&self, word: &str) -> bool {
        crate::learn_words::in_dictionaries(word).contains(&true)
    }

    #[cfg(windows)]
    pub fn knows(&self, word: &str) -> bool {
        self.open.get_or_init(crate::spelling_win::Dictionaries::open).knows(word)
    }
}

/// Names that are plain words too. Mostly people when they have a capital in mid-sentence.
const NAMES_AND_WORDS: &[&str] = &[
    "amber", "baker", "bell", "bill", "bob", "brown", "bush", "carol", "carter", "cherry", "clay", "cliff", "cook", "cooper",
    "crystal", "daisy", "dale", "dawn", "dean", "drew", "earl", "faith", "fisher", "flora", "ford", "frank", "gene", "ginger", "glen",
    "grace", "grant", "gray", "hardy", "hazel", "heath", "heather", "holly", "hunter", "iris", "ivy", "jack", "jade", "jasmine",
    "jean", "jenny", "jerry", "jimmy", "john", "josh", "joy", "kit", "lance", "lily", "mark", "martin", "mason", "matt", "melody", "miles",
    "miller", "nick", "olive", "parker", "pat", "pearl", "penny", "pete", "peter", "poppy", "porter", "potter", "ray", "reed", "rob",
    "robin", "rod", "rose", "ruby", "sandy", "shepherd", "smith", "stewart", "sue", "taylor", "ted", "terry", "tom", "tony", "tucker",
    "turner", "victor", "violet", "wade", "walker", "ward", "warren",
];

/// Proper names that aren't people, so a misspelling of one is still fixed.
const EVERYDAY: &[&str] = &[
    // Days, months, holidays.
    "monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday", "january", "february", "march", "april", "june",
    "july", "august", "september", "october", "november", "december", "christmas", "easter", "diwali", "holi", "ramadan", "eid",
    "hanukkah", "thanksgiving", "halloween", "valentine", "navratri", "onam", "pongal", "xmas",
    // Countries, and the people and languages from them.
    "africa", "african", "america", "american", "antarctica", "arabia", "arabic", "argentina", "asia", "asian", "australia",
    "australian", "austria", "austrian", "bangladesh", "bangladeshi", "belgian", "belgium", "bengali", "bhutan", "brazil",
    "brazilian", "britain", "british", "bulgaria", "cambodia", "canada", "canadian", "chile", "china", "chinese", "colombia",
    "croatia", "cuba", "cyprus", "czech", "danish", "denmark", "dutch", "ecuador", "egypt", "egyptian", "england", "english",
    "estonia", "ethiopia", "europe", "european", "filipino", "finland", "finnish", "france", "french", "german", "germany", "ghana",
    "greece", "greek", "gujarati", "hindi", "hungarian", "hungary", "iceland", "india", "indian", "indonesia", "indonesian", "iran",
    "iraq", "ireland", "irish", "israel", "israeli", "italian", "italy", "jamaica", "japan", "japanese", "kannada", "kenya", "korea",
    "korean", "kuwait", "latin", "latvia", "lebanon", "lithuania", "luxembourg", "malayalam", "malaysia", "malaysian", "maldives",
    "malta", "marathi", "mexican", "mexico", "morocco", "myanmar", "nepal", "nepali", "netherlands", "nigeria", "nigerian", "norway",
    "norwegian", "oman", "pakistan", "pakistani", "palestine", "panama", "peru", "philippines", "poland", "polish", "portugal",
    "portuguese", "punjabi", "qatar", "romania", "romanian", "russia", "russian", "sanskrit", "saudi", "scotland", "scottish",
    "serbia", "singapore", "slovakia", "slovenia", "spain", "spanish", "swahili", "sweden", "swedish", "swiss", "switzerland",
    "syria", "taiwan", "tamil", "telugu", "thai", "thailand", "turkey", "turkish", "uganda", "ukraine", "ukrainian", "urdu",
    "uruguay", "venezuela", "vietnam", "vietnamese", "wales", "welsh", "yemen", "zambia", "zimbabwe",
    // Cities, states, seas and mountains people write about.
    "ahmedabad", "alabama", "alaska", "alps", "amsterdam", "arizona", "arkansas", "athens", "atlanta", "atlantic", "auckland",
    "baltimore", "bangalore", "bangkok", "barcelona", "beijing", "belfast", "bengaluru", "berlin", "birmingham", "bombay", "boston",
    "bristol", "brisbane", "brooklyn", "brussels", "budapest", "cairo", "calcutta", "california", "cambridge", "caribbean",
    "chandigarh", "chennai", "chicago", "colorado", "connecticut", "copenhagen", "dallas", "delaware", "delhi", "denver", "detroit",
    "dhaka", "dubai", "dublin", "edinburgh", "florida", "frankfurt", "geneva", "glasgow", "goa", "gujarat", "gurgaon", "hamburg",
    "hawaii", "helsinki", "himalayas", "houston", "hyderabad", "illinois", "indiana", "iowa", "istanbul", "jaipur", "jakarta",
    "karachi", "karnataka", "kashmir", "kathmandu", "kentucky", "kerala", "kolkata", "kyiv", "lahore", "leeds", "lisbon", "liverpool",
    "london", "louisiana", "lucknow", "madrid", "maharashtra", "maine", "manchester", "manhattan", "manila", "maryland",
    "massachusetts", "mediterranean", "melbourne", "miami", "michigan", "milan", "minnesota", "mississippi", "missouri", "montana",
    "montreal", "moscow", "mumbai", "munich", "nairobi", "nebraska", "nevada", "newcastle", "noida", "ohio", "oklahoma", "ontario",
    "oregon", "oslo", "oxford", "pacific", "paris", "pennsylvania", "perth", "philadelphia", "phoenix", "pittsburgh", "portland",
    "prague", "pune", "punjab", "quebec", "rajasthan", "riyadh", "rome", "sacramento", "scotland", "seattle", "seoul", "shanghai",
    "shenzhen", "stockholm", "sydney", "tennessee", "texas", "tokyo", "toronto", "utah", "vancouver", "venice", "vermont", "vienna",
    "warsaw", "washington", "wisconsin", "wyoming", "zurich",
    // Religions and peoples.
    "buddhist", "catholic", "christian", "hindu", "islam", "islamic", "jewish", "muslim", "protestant", "sikh",
    // Products and companies.
    "adobe", "airbnb", "amazon", "android", "anthropic", "asana", "bluetooth", "chatgpt", "chromebook", "claude", "cloudflare",
    "discord", "docker", "dropbox", "ebay", "ethernet", "excel", "facebook", "figma", "firebase", "firefox", "flipkart", "gemini", "github",
    "gitlab", "gmail", "google", "grafana", "hubspot", "instagram", "internet", "iphone", "ipad", "itunes", "javascript", "jenkins",
    "jira", "kubernetes", "linkedin", "linux", "macbook", "mastercard", "microsoft", "mongodb", "mysql", "netflix", "nike", "nvidia",
    "openai", "oracle", "outlook", "paypal", "paytm", "photoshop", "pinterest", "postgres", "postgresql", "powerpoint", "python",
    "razorpay", "reddit", "redis", "salesforce", "samsung", "shopify", "skype", "snapchat", "sony", "spotify", "starbucks", "stripe",
    "swiggy", "telegram", "tesla", "tiktok", "toyota", "trello", "twitter", "typescript", "uber", "ubuntu", "vercel", "walmart",
    "whatsapp", "wikipedia", "wordpress", "xbox", "youtube", "zapier", "zendesk", "zomato",
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::diff;

    /// What the writer gets for `from` when the model wrote `to`.
    fn fixed_with(from: &str, to: &str, knows: &dyn Fn(&str) -> bool) -> String {
        let segments = diff(from, to);
        let out = keep(&segments, knows).map(|(s, _)| s).unwrap_or(segments);
        let read = |skip: fn(&Seg) -> bool| out.iter().filter(|s| !skip(s)).map(Seg::text).collect::<String>();
        assert_eq!(read(|s| matches!(s, Seg::Added(_))), from, "the writer's text is still all there");
        read(|s| matches!(s, Seg::Removed(_)))
    }

    /// A dictionary with only what the tests need: proper names as they're written, words both ways.
    fn tiny(word: &str) -> bool {
        const WORDS: &str = "a brown can dude file files hello i in is john late mark merry need report said see send sent smith the \
                             their they to today united untied we when will and are center centre";
        const PROPER: &str = "America Browne Colour Isaac Issac Jon Kubernetes Marc Mary Matthew Mathew Michael Micheal Neil Ned Paris \
                              Shaun Shawn Siobhan Smyth Wednesday Wen Ive";
        let lower = word.to_lowercase();
        WORDS.split_whitespace().any(|w| w == lower) || PROPER.split_whitespace().any(|w| w == word)
    }

    fn fixed(from: &str, to: &str) -> String {
        fixed_with(from, to, &tiny)
    }

    #[test]
    fn a_name_stays_and_the_rest_is_fixed() {
        assert_eq!(fixed("i asked Micheal about teh file", "I asked Michael about the file"), "I asked Micheal about the file");
        assert_eq!(fixed("hey Niel can you see", "hey Neil, can you see?"), "hey Niel, can you see?");
        assert_eq!(fixed("Marc is late", "Mark is late"), "Marc is late");
        assert_eq!(fixed("Sarah Browne sent it", "Sarah Brown sent it"), "Sarah Browne sent it");
        assert_eq!(fixed("can jhon send it", "Can John send it?"), "Can Jhon send it?");
        assert_eq!(fixed("i told micheal and Niel", "I told Michael and Neil"), "I told Micheal and Niel");
        assert_eq!(fixed("MICHEAL SENT TEH FILES", "MICHAEL SENT THE FILES"), "MICHEAL SENT THE FILES");
        // Not a name either: the model made it up.
        assert_eq!(fixed("Abhijyan, send it", "Abhijeet, send it"), "Abhijyan, send it");
    }

    #[test]
    fn whose_it_is_can_still_get_its_apostrophe() {
        assert_eq!(fixed("Shauns report is late", "Shawn's report is late"), "Shaun's report is late");
        assert_eq!(fixed("Aoifes files", "Aofe’s files"), "Aoife’s files");
        assert_eq!(fixed("Johns report", "John's report"), "John's report");
        assert_eq!(fixed("Ngozis file is late", "Ngogis file is late"), "Ngozis file is late");
    }

    #[test]
    fn a_typo_is_fixed_wherever_its_capital_is() {
        for (from, to) in [
            ("see you on Wensday", "see you on Wednesday"),
            ("we are in Amercia", "we are in America"),
            ("Thier file is late", "Their file is late"),
            ("he is in the Untied States", "he is in the United States"),
            ("we use Kubernets", "we use Kubernetes"),
            ("Ive sent it", "I've sent it"),
            ("Wen are you in", "When are you in"),
            ("Ned to see the file", "Need to see the file"),
            ("TEH FILE", "THE FILE"),
            ("wil you send it", "Will you send it"),
            ("Mrak the file", "Mark the file"),
            ("the Centre is late", "the Center is late"),
        ] {
            assert_eq!(fixed(from, to), to);
        }
    }

    #[test]
    fn a_capital_or_a_name_spelled_both_ways_is_fixed() {
        assert_eq!(fixed("ask priya and mary", "ask Priya and Mary"), "ask Priya and Mary");
        assert_eq!(fixed("Michael is late, tell Micheal", "Michael is late, tell Michael"), "Michael is late, tell Michael");
        // A name that only moved, and a new one with nothing like it before.
        assert_eq!(fixed("Marc and Niel said", "Niel and Marc said"), "Niel and Marc said");
        assert_eq!(fixed("the boss said", "Michael said"), "Michael said");
    }

    #[test]
    fn nothing_but_a_name_changed_is_nothing_to_fix() {
        let (segments, names) = keep(&diff("ask Niel today", "ask Neil today"), &tiny).unwrap();
        assert_eq!((segments, names), (vec![Seg::Same("ask Niel today".into())], vec!["Niel".to_string()]));
        assert_eq!(keep(&diff("see teh file", "see the file"), &tiny), None);
        assert_eq!(keep(&[], &tiny), None);
    }

    /// With no dictionary at all (Windows without English), typos still get fixed.
    #[test]
    fn without_a_dictionary_typos_are_still_fixed() {
        for (from, to) in [("on Wensday", "on Wednesday"), ("Thier file", "Their file"), ("the Setings page", "the Settings page")] {
            assert_eq!(fixed_with(from, to, &|_| true), to);
        }
    }

    #[test]
    fn the_lists_are_in_small_letters_and_say_a_thing_once() {
        for list in [NAMES_AND_WORDS, EVERYDAY] {
            assert!(list.iter().all(|w| *w == w.to_lowercase()));
        }
        assert!(NAMES_AND_WORDS.iter().all(|w| !EVERYDAY.contains(w)));
    }
}
