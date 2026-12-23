//! Why Iris changed something, in a few plain words, the way an editor writes in the margin:
//! "names need a capital letter", "“fewer” is for things you can count".
//!
//! Worked out from the change itself by simple rules, never by the model, so a reason is never a
//! guess dressed up as fact. When no rule is sure, there is no reason: a wrong one is worse than
//! none. The one place this is decided, for the panel and for the words Iris offers to keep.

/// What kind of change it was, with the words needed to say so.
#[derive(Clone, Debug, PartialEq)]
pub enum Reason {
    CapitalI,
    SentenceStart,
    NameCapital,
    AllCapitals,
    NoCapital,
    Apostrophe,
    NoApostrophe,
    ApostropheMoved,
    Comma,
    NoComma,
    Question,
    FullStop,
    NotAQuestion,
    Hyphen,
    OneWord,
    SeparateWords,
    An,
    A,
    Missing(String),
    NotNeeded(String),
    Twice(String),
    UsualWord(String),
    Order,
    /// A word taken out in one place and put back in another.
    Moved(String),
    /// "need" -> "needs", "is" -> "are", "this" -> "these".
    Matches,
    /// "its look" -> "it looks": the ending was on the word before.
    EndingGoesOn(String),
    NeverPlural(String),
    MoreThanOne,
    /// Another form of the same word; its plain form when one of the two is it.
    FormOf(Option<String>),
    /// What the right word means, for words people mix up.
    Means(&'static str),
    /// Words that sound alike, where a short meaning wouldn't be exact.
    SoundsTheSame,
    Spelling,
}

impl Reason {
    /// The reason as the reader sees it.
    pub fn words(&self) -> String {
        use Reason::*;
        match self {
            CapitalI => "“I” is always a capital".into(),
            SentenceStart => "sentences start with a capital".into(),
            NameCapital => "names need a capital letter".into(),
            AllCapitals => "always written in capitals".into(),
            NoCapital => "no capital needed here".into(),
            Apostrophe => "needs an apostrophe".into(),
            NoApostrophe => "no apostrophe needed".into(),
            ApostropheMoved => "the apostrophe was in the wrong place".into(),
            Comma => "a comma was missing".into(),
            NoComma => "no comma needed here".into(),
            Question => "it’s a question".into(),
            FullStop => "the sentence ends here".into(),
            NotAQuestion => "it isn’t a question".into(),
            Hyphen => "a hyphen joins these words".into(),
            OneWord => "written as one word".into(),
            SeparateWords => "written as separate words".into(),
            An => "“an” goes before a vowel sound".into(),
            A => "“a”, because no vowel sound follows".into(),
            Missing(w) => format!("“{w}” was missing"),
            NotNeeded(w) => format!("“{w}” isn’t needed"),
            Twice(w) => format!("“{w}” was there twice"),
            UsualWord(w) => format!("“{w}” is the usual word here"),
            Order => "these words go in another order".into(),
            Moved(w) => format!("“{w}” goes in another place"),
            Matches => "has to match the words around it".into(),
            EndingGoesOn(w) => format!("the “s” goes on “{w}”"),
            NeverPlural(w) => format!("“{w}” is never plural"),
            MoreThanOne => "there’s more than one".into(),
            FormOf(Some(w)) => format!("the right form of “{w}”"),
            FormOf(None) => "the right form of the word".into(),
            Means(s) => (*s).into(),
            SoundsTheSame => "sounds the same, but a different word".into(),
            Spelling => "spelling".into(),
        }
    }
}

const ARTICLES: &[&str] = &["a", "an", "the"];
const PREPOSITIONS: &[&str] = &[
    "about", "at", "by", "for", "from", "in", "into", "of", "on", "onto", "to", "with", "since", "till", "until", "over", "under",
    "between", "during", "among", "through", "than", "as",
];
/// Little words that can be missing, or one too many, without the message meaning something else.
const SMALL: &[&str] = &[
    "is", "are", "am", "was", "were", "be", "been", "being", "have", "has", "had", "do", "does", "did", "will", "would", "that", "it", "and",
    "more", "most",
];
/// Two words people write as one, that never are.
const RUN_TOGETHER: &[&str] = &[
    "alot", "noone", "atleast", "aswell", "infact", "eachother", "incase", "eventhough", "ofcourse", "inspite", "upto", "moreso",
    "thankyou", "abit", "aslong", "everytime", "highschool", "nevermind",
];
/// Where either is right, so changing one into the other mends nothing.
const EITHER: &[&[&str]] = &[&["round", "around"], &["toward", "towards"], &["till", "until"], &["while", "whilst"], &["among", "amongst"], &["home", "hone"]];
/// Words that are never a typo for a near neighbour: "him" -> "his" isn't spelling.
const COMMON: &[&str] = &[
    "i", "me", "my", "mine", "myself", "you", "your", "yours", "he", "him", "his", "she", "her", "hers", "it", "its", "we", "us", "our",
    "ours", "they", "them", "their", "theirs", "this", "that", "these", "those", "who", "whom", "whose", "which", "what", "when", "where",
    "why", "how", "and", "or", "but", "not", "no", "none", "any", "some", "can", "could", "may", "might", "must", "shall", "should", "one",
    "there", "here", "then", "now", "so", "if", "every", "each", "all", "more", "most",
];
const NEVER_PLURAL: &[&str] = &[
    "advice", "baggage", "clothing", "equipment", "evidence", "feedback", "furniture", "homework", "information", "knowledge", "luggage",
    "machinery", "music", "software", "stationery", "traffic",
];
/// Words that only come before more than one thing.
const COUNTERS: &[&str] = &[
    "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "both", "few", "many", "several", "these", "those",
];
const NAMED_BASES: &[(&str, &[&str])] = &[
    ("be", &["am", "is", "are", "was", "were", "be", "been", "being"]),
    ("have", &["have", "has", "had", "having"]),
    ("do", &["do", "does", "did", "done", "doing"]),
    ("go", &["go", "goes", "went", "gone", "going"]),
    ("become", &["become", "became"]),
    ("begin", &["begin", "began", "begun"]),
    ("bend", &["bend", "bent"]),
    ("bite", &["bite", "bit", "bitten"]),
    ("blow", &["blow", "blew", "blown"]),
    ("break", &["break", "broke", "broken"]),
    ("bring", &["bring", "brought", "brung", "brang"]),
    ("build", &["build", "built", "builded"]),
    ("buy", &["buy", "bought", "buyed"]),
    ("catch", &["catch", "caught", "catched"]),
    ("choose", &["choose", "chose", "chosen", "choosed"]),
    ("come", &["come", "came", "comes", "coming"]),
    ("draw", &["draw", "drew", "drawn"]),
    ("drink", &["drink", "drank", "drunk"]),
    ("drive", &["drive", "drove", "driven", "drived"]),
    ("eat", &["eat", "ate", "eaten", "eated"]),
    ("fall", &["fall", "fell", "fallen", "falled"]),
    ("feel", &["feel", "felt", "feeled"]),
    ("find", &["find", "found", "finded"]),
    ("fly", &["fly", "flew", "flown"]),
    ("forget", &["forget", "forgot", "forgotten"]),
    ("freeze", &["freeze", "froze", "frozen"]),
    ("get", &["get", "got", "gotten"]),
    ("give", &["give", "gave", "given", "gived"]),
    ("grow", &["grow", "grew", "grown", "growed"]),
    ("hide", &["hide", "hid", "hidden"]),
    ("hold", &["hold", "held"]),
    ("keep", &["keep", "kept", "keeped"]),
    ("know", &["know", "knew", "known", "knowed"]),
    ("leave", &["leave", "left", "leaved"]),
    ("lie", &["lie", "lain", "lying"]),
    ("lay", &["lay", "laid"]),
    ("make", &["make", "made", "maked"]),
    ("meet", &["meet", "met"]),
    ("pay", &["pay", "paid", "payed"]),
    ("ride", &["ride", "rode", "ridden"]),
    ("ring", &["ring", "rang", "rung"]),
    ("rise", &["rise", "rose", "risen"]),
    ("say", &["say", "said", "sayed"]),
    ("bad", &["worse", "worst", "worser", "baddest", "worstest"]),
    ("good", &["better", "best", "gooder", "bestest"]),
    ("run", &["run", "ran", "runned"]),
    ("see", &["see", "saw", "seen"]),
    ("sell", &["sell", "sold", "selled"]),
    ("send", &["send", "sent", "sended"]),
    ("shake", &["shake", "shook", "shaken"]),
    ("shrink", &["shrink", "shrank", "shrunk"]),
    ("sing", &["sing", "sang", "sung"]),
    ("sit", &["sit", "sat"]),
    ("sleep", &["sleep", "slept", "sleeped"]),
    ("speak", &["speak", "spoke", "spoken"]),
    ("spend", &["spend", "spent", "spended"]),
    ("steal", &["steal", "stole", "stolen"]),
    ("swim", &["swim", "swam", "swum"]),
    ("take", &["take", "took", "taken", "taked"]),
    ("teach", &["teach", "taught", "teached"]),
    ("tear", &["tear", "tore", "torn"]),
    ("tell", &["tell", "told", "telled"]),
    ("think", &["think", "thought", "thinked"]),
    ("throw", &["throw", "threw", "thrown", "throwed"]),
    ("wake", &["wake", "woke", "woken"]),
    ("wear", &["wear", "wore", "worn"]),
    ("win", &["win", "won"]),
    ("write", &["write", "wrote", "written", "writed"]),
];
/// "is" for "are" and so on: the same moment, matched to someone else.
const MATCHING: &[&[&str]] = &[&["am", "is", "are"], &["was", "were"], &["have", "has"], &["do", "does"], &["don't", "doesn't"], &["go", "goes"], &["say", "says"]];

/// Words that sound or look alike, and what each means. "" when no short meaning is exact.
const MIXED_UP: &[&[(&str, &str)]] = &[
    &[("it's", "“it’s” means “it is” or “it has”"), ("its", "“its” means belonging to it")],
    &[("you're", "“you’re” means “you are”"), ("your", "“your” means belonging to you")],
    &[("they're", "“they’re” means “they are”"), ("their", "“their” means belonging to them"), ("there", "")],
    &[("who's", "“who’s” means “who is” or “who has”"), ("whose", "“whose” is about who it belongs to")],
    &[("let's", "“let’s” means “let us”"), ("lets", "“lets” means “allows”")],
    &[("we're", "“we’re” means “we are”"), ("were", ""), ("where", "“where” is about a place")],
    &[("then", "“then” is about when, or what’s next"), ("than", "“than” is for comparing")],
    &[("to", ""), ("too", "“too” means “also” or “more than enough”"), ("two", "“two” is the number")],
    &[("here", "“here” means this place"), ("hear", "“hear” is what ears do")],
    &[("lose", "“lose” means not win, or not keep"), ("loose", "“loose” means not tight")],
    &[("affect", "“affect” means to change something"), ("effect", "“effect” means the result")],
    &[("accept", "“accept” means say yes to, or take"), ("except", "“except” means “but not”")],
    &[("advice", "“advice” is what you give someone"), ("advise", "“advise” means give advice")],
    &[("weather", "“weather” is sun, rain and wind"), ("whether", "“whether” means “if”")],
    &[("quite", ""), ("quiet", "“quiet” means not loud")],
    &[("passed", "“passed” is from the word “pass”"), ("past", "“past” means before now, or beyond")],
    &[("principle", "“principle” means a rule or belief"), ("principal", "“principal” means main, or a head")],
    &[("complement", "“complement” means go well with"), ("compliment", "“compliment” means kind words")],
    &[("discreet", "“discreet” means careful, not showy"), ("discrete", "“discrete” means separate")],
    &[("stationary", "“stationary” means not moving"), ("stationery", "“stationery” is paper and pens")],
    &[("breathe", "“breathe” is the doing word"), ("breath", "“breath” is the air you take in")],
    &[("led", "“led” is the past of “lead”"), ("lead", "")],
    &[("buy", "“buy” means pay for"), ("by", ""), ("bye", "")],
    &[("know", ""), ("no", ""), ("now", "“now” means at this moment")],
    &[("knew", "“knew” is the past of “know”"), ("new", "“new” means not old")],
    &[("threw", "“threw” is the past of “throw”"), ("through", "")],
    &[("our", "“our” means belonging to us"), ("are", ""), ("hour", "“hour” means sixty minutes")],
    &[("cite", ""), ("site", ""), ("sight", "")],
    &[("meet", ""), ("meat", "“meat” is food")],
    &[("see", ""), ("sea", "“sea” is the water")],
    &[("soul", ""), ("sole", "")],
    &[("piece", ""), ("peace", "")],
    &[("break", ""), ("brake", "")],
    &[("write", ""), ("right", "")],
    &[("whole", ""), ("hole", "")],
    &[("wait", ""), ("weight", "")],
    &[("one", ""), ("won", "")],
    &[("do", ""), ("due", "")],
    &[("rein", ""), ("reign", ""), ("rain", "")],
    &[("peak", ""), ("peek", "“peek” means a quick look"), ("pique", "")],
    &[("piqued", ""), ("peaked", "")],
    &[("allowed", ""), ("aloud", "“aloud” means out loud")],
    &[("role", ""), ("roll", "")],
    &[("seated", ""), ("seeded", "")],
    &[("bated", ""), ("baited", "")],
];
const LIE: &str = "“lie” means rest, “lay” means put down";
const LAY: &str = "“lay” means put down, “lie” means rest";
const RISE: &str = "“rise” means go up, “raise” means lift";
const RAISE: &str = "“raise” means lift, “rise” means go up";
/// Whose it is, from the word for the person.
const BELONGING: &[(&str, &[&str], &str)] = &[
    ("my", &["i", "me"], "“my” means belonging to me"),
    ("your", &["you"], "“your” means belonging to you"),
    ("his", &["he", "him"], "“his” means belonging to him"),
    ("our", &["we", "us"], "“our” means belonging to us"),
    ("their", &["they", "them"], "“their” means belonging to them"),
];
/// One word swapped for another, told by which way it went.
const SWAPS: &[(&str, &str, &str)] = &[
    ("much", "many", "“many” is for things you can count"),
    ("many", "much", "“much” is for things you can’t count"),
    ("less", "fewer", "“fewer” is for things you can count"),
    ("fewer", "less", "“less” is for things you can’t count"),
    ("which", "who", "“who” is for people"),
    ("who", "which", "“which” is for things"),
    ("since", "for", "“for” is for how long"),
    ("for", "since", "“since” is for when it started"),
    ("of", "have", "“have” can sound like “of”"),
    ("borrow", "lend", "“lend” means give for a while"),
    ("lend", "borrow", "“borrow” means take for a while"),
    ("good", "well", "“well” is for how something is done"),
    ("no", "any", "one “no” is enough"),
    ("nothing", "anything", "one “no” is enough"),
    ("nobody", "anybody", "one “no” is enough"),
    ("no one", "anyone", "one “no” is enough"),
    ("nowhere", "anywhere", "one “no” is enough"),
    ("neither", "either", "one “no” is enough"),
    ("never", "ever", "one “no” is enough"),
    ("nobody's", "anybody's", "one “no” is enough"),
    ("more", "most", "“most” is for three or more"),
    ("most", "more", "“more” is for comparing two"),
    ("lay", "lie", LIE),
    ("laid", "lay", LIE),
    ("laying", "lying", LIE),
    ("lays", "lies", LIE),
    ("lie", "lay", LAY),
    ("lying", "laying", LAY),
    ("lies", "lays", LAY),
    ("raise", "rise", RISE),
    ("raises", "rises", RISE),
    ("raising", "rising", RISE),
    ("raised", "rose", RISE),
    ("raised", "risen", RISE),
    ("rise", "raise", RAISE),
    ("rises", "raises", RAISE),
    ("rising", "raising", RAISE),
    ("rose", "raised", RAISE),
    ("none", "any", "one “no” is enough"),
    ("myself", "me", "“me” is enough here"),
    ("me", "I", "“I” when you’re the one doing it"),
    ("him", "he", "“he” when he’s the one doing it"),
    ("her", "she", "“she” when she’s the one doing it"),
    ("us", "we", "“we” when we’re the ones doing it"),
    ("them", "they", "“they” when they’re the ones doing it"),
    ("whom", "who", "“who” when they’re the one doing it"),
    ("I", "me", "“me” when you’re not the one doing it"),
    ("he", "him", "“him” when he’s not the one doing it"),
    ("she", "her", "“her” when she’s not the one doing it"),
    ("we", "us", "“us” when we’re not the ones doing it"),
    ("they", "them", "“them” when they’re not the ones doing it"),
    ("who", "whom", "“whom” when they’re not the one doing it"),
];

fn plain(s: &str) -> String {
    s.replace('’', "'").to_lowercase()
}

fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric() && c != '\'').map(|w| w.trim_matches('\'')).filter(|w| !w.is_empty()).map(String::from).collect()
}

fn has(list: &[&str], w: &str) -> bool {
    list.contains(&w)
}

/// The reason for one change, or none when no rule is sure. `before`: the draft up to the change.
pub fn reason(from: &str, to: &str, before: &str) -> Option<Reason> {
    let (from, to) = (from.trim(), to.trim());
    let (a, b) = (plain(from), plain(to));
    if a.is_empty() && b.is_empty() {
        return None;
    }
    if a == b {
        return if from == to { None } else { capital(from, to, before) };
    }
    // "Thomas' car" and "Thomas's car" are both right.
    if [(&a, &b), (&b, &a)].iter().any(|(x, y)| x.ends_with("s'") && y.strip_suffix('s') == Some(x.as_str())) {
        return None;
    }
    let (wa, wb) = (words(&a), words(&b));
    if wa == wb {
        return punctuation(&a, &b);
    }
    // The rest is about words: a mark changed in the same place would go unsaid.
    let marks = |s: &str| s.chars().filter(|c| matches!(c, ',' | '.' | '?' | '!' | ';' | ':' | '-' | '"' | '“' | '”')).collect::<String>();
    if marks(&a) != marks(&b) {
        return None;
    }
    if let Some(says) = swap(&a, &b) {
        return Some(says);
    }
    let joined = |w: &[String]| w.concat();
    if wa.len() != wb.len() && joined(&wa) == joined(&wb) {
        // "alot", never "stepladder": a word that's only sometimes two is the writer's choice.
        return if wb.len() < wa.len() { Some(Reason::OneWord) } else { has(RUN_TOGETHER, &a).then_some(Reason::SeparateWords) };
    }
    match (wa.as_slice(), wb.as_slice()) {
        ([], [w]) => (has(ARTICLES, w) || has(PREPOSITIONS, w) || has(SMALL, w)).then(|| Reason::Missing(to_word(to))),
        ([w], []) => {
            if words(&plain(before)).last() == Some(w) {
                return Some(Reason::Twice(w.clone()));
            }
            (has(ARTICLES, w) || has(PREPOSITIONS, w) || has(SMALL, w)).then(|| Reason::NotNeeded(w.clone()))
        }
        ([x], [y]) => word(x, y, before),
        (xs, ys) if xs.len() == ys.len() && !xs.is_empty() => {
            let (mut p, mut q) = (xs.to_vec(), ys.to_vec());
            p.sort();
            q.sort();
            if p == q {
                return Some(Reason::Order);
            }
            if let ([a, x], [b, y]) = (xs, ys) && a == "its" && b == "it" && one_or_many(x, y) {
                return Some(Reason::EndingGoesOn(y.clone()));
            }
            // Several words at once: said only when one reason covers them all.
            let mut all = xs.iter().zip(ys).filter(|(x, y)| x != y).map(|(x, y)| word(x, y, ""));
            let first = all.next()??;
            all.all(|r| r.as_ref() == Some(&first)).then_some(first)
        }
        _ => None,
    }
}

/// The reasons for all the changes in one answer: (from, to, where it starts in the draft).
/// Together, because a word taken out here and put in there has moved: it was neither missing
/// nor one too many.
pub fn each(changes: &[(&str, &str, usize)], draft: &str) -> Vec<Option<Reason>> {
    let mut out: Vec<Option<Reason>> = (0..changes.len())
        .map(|i| {
            let (from, to, at) = changes[i];
            let fixed = i.checked_sub(1).and_then(|i| fixed_before(changes[i], at, draft));
            reason(from, to, fixed.as_deref().unwrap_or(just_before(draft, at)))
        })
        .collect();
    for i in 0..out.len() {
        let Some(Reason::NotNeeded(w)) = out[i].clone() else { continue };
        let missing = |r: &Option<Reason>| matches!(r, Some(Reason::Missing(m)) if m.to_lowercase() == w);
        let near = |j: &usize| changes[i].2.abs_diff(changes[*j].2) < 120;
        if let Some(j) = (0..out.len()).filter(near).find(|&j| missing(&out[j])) {
            out[i] = Some(Reason::Moved(w.clone()));
            out[j] = Some(Reason::Moved(w));
        }
    }
    out
}

/// What stands before `at` once the fix right in front of it is made: in "at nine, he left" the
/// comma becomes a full stop, so "He" starts a sentence. None when no fix touches it.
fn fixed_before((from, to, start): (&str, &str, usize), at: usize, draft: &str) -> Option<String> {
    let rest = draft.get(start..at)?;
    let gap = if from.is_empty() { "" } else { &rest[..rest.len() - rest.trim_start().len()] };
    let between = rest[gap.len()..].strip_prefix(from)?;
    between.trim().is_empty().then(|| format!("{}{gap}{to}{between}", just_before(draft, start)))
}

/// The last stretch of the draft before byte `at`: enough for the word and the sentence it's in, so
/// a long letter costs no more than a short one.
pub fn just_before(draft: &str, at: usize) -> &str {
    let Some(before) = draft.get(..at) else { return "" };
    let from = (at.saturating_sub(120)..=at).find(|&i| before.is_char_boundary(i)).unwrap_or(at);
    // Cut into the middle of the draft: from the next whole word, so nothing looks like its start.
    if from == 0 { before } else { before[from..].find(char::is_whitespace).map_or("", |i| &before[from + i..]) }
}

fn to_word(to: &str) -> String {
    let w = to.trim_matches(|c: char| !c.is_alphanumeric());
    if w == "I" { w.into() } else { w.to_lowercase() }
}

fn capital(from: &str, to: &str, before: &str) -> Option<Reason> {
    if from.replace('’', "'") == to.replace('’', "'") {
        return None;
    }
    if has(&["i", "i'm", "i'll", "i've", "i'd"], &plain(from)) {
        return Some(Reason::CapitalI);
    }
    let first = |s: &str| s.chars().find(|c| c.is_alphabetic());
    let upper = |s: &str| s.chars().filter(|c| c.is_uppercase()).count();
    let letters = to.chars().filter(|c| c.is_alphabetic()).count();
    if upper(to) < upper(from) {
        return Some(Reason::NoCapital);
    }
    if letters > 1 && upper(to) == letters {
        return Some(Reason::AllCapitals);
    }
    // "iphone" -> "iPhone": how the name is spelt, not a rule to teach.
    if !first(to)?.is_uppercase() {
        return None;
    }
    let lead = before.trim_end_matches([' ', '\t', '"', '“', '‘', '\'', '(', '*', '-', '•']);
    // "e.e. cummings", "Dr. patel": a full stop that doesn't end a sentence.
    let short = lead.ends_with('.') && {
        let w = plain(lead.rsplit(char::is_whitespace).next().unwrap_or_default());
        w.trim_end_matches('.').contains('.') || w.chars().count() <= 2 || has(&["mr.", "mrs.", "dr.", "st.", "vs.", "etc.", "prof.", "approx."], &w)
    };
    let starts = lead.is_empty() || lead.ends_with(['.', '!', '?', '…', '\n', '\r']);
    match (short, starts) {
        (true, _) => None,
        (_, true) => (words(to).len() == 1).then_some(Reason::SentenceStart),
        _ => Some(Reason::NameCapital),
    }
}

/// The words are the same and only the marks around them changed.
fn punctuation(a: &str, b: &str) -> Option<Reason> {
    let marks = |s: &str| s.chars().filter(|c| !c.is_alphanumeric() && !c.is_whitespace() && *c != '\'').collect::<String>();
    let (x, y) = (marks(a), marks(b));
    match (x.as_str(), y.as_str()) {
        ("", ",") => Some(Reason::Comma),
        (",", "") => Some(Reason::NoComma),
        ("" | "." | "," | "!", "?") => Some(Reason::Question),
        ("" | ",", ".") => Some(Reason::FullStop),
        ("?", ".") => Some(Reason::NotAQuestion),
        ("", m) if m.chars().all(|c| c == '-') => Some(Reason::Hyphen),
        _ => None,
    }
}

fn swap(x: &str, y: &str) -> Option<Reason> {
    SWAPS
        .iter()
        .find(|(f, t, _)| f.to_lowercase() == x && t.to_lowercase() == y)
        .map(|(_, _, says)| *says)
        .or_else(|| BELONGING.iter().find(|(t, from, _)| *t == y && has(from, x)).map(|(_, _, says)| *says))
        .map(Reason::Means)
}

/// One word for another. Both in lower case, with straight apostrophes.
fn word(x: &str, y: &str, before: &str) -> Option<Reason> {
    let last = words(&plain(before)).last().cloned().unwrap_or_default();
    for group in MIXED_UP {
        if group.iter().any(|(w, _)| *w == x) && let Some((_, means)) = group.iter().find(|(w, _)| *w == y) {
            return Some(if means.is_empty() { Reason::SoundsTheSame } else { Reason::Means(means) });
        }
    }
    if let Some(says) = swap(x, y) {
        return Some(says);
    }
    if EITHER.iter().any(|g| has(g, x) && has(g, y)) {
        return None;
    }
    let bare = |s: &str| s.replace('\'', "");
    if bare(x) == bare(y) {
        return Some(match (x.contains('\''), y.contains('\'')) {
            (false, _) => Reason::Apostrophe,
            (true, false) => Reason::NoApostrophe,
            _ => Reason::ApostropheMoved,
        });
    }
    match (x, y) {
        ("a", "an") => return Some(Reason::An),
        ("an", "a") => return Some(Reason::A),
        ("this", "these") | ("that", "those") => return Some(Reason::MoreThanOne),
        ("these", "this") | ("those", "that") => return Some(Reason::Matches),
        _ => {}
    }
    if has(PREPOSITIONS, x) && has(PREPOSITIONS, y) {
        return Some(Reason::UsualWord(y.into()));
    }
    if MATCHING.iter().any(|g| has(g, x) && has(g, y)) {
        return Some(Reason::Matches);
    }
    if let Some((base, _)) = NAMED_BASES.iter().find(|(base, forms)| {
        let of = |w: &str| has(forms, w) || base.len() > 2 && (made_from(base, w) || one_or_many(base, w));
        of(x) && of(y) && (has(&forms[1..], x) || has(&forms[1..], y))
    }) {
        return Some(Reason::FormOf(Some((*base).into())));
    }
    if has(NEVER_PLURAL, y) && one_or_many(y, x) {
        return Some(Reason::NeverPlural(y.into()));
    }
    if has(COMMON, x) || has(COMMON, y) || has(ARTICLES, x) || has(ARTICLES, y) || has(PREPOSITIONS, x) || has(PREPOSITIONS, y) {
        return typo_of_common(x, y).then_some(Reason::Spelling);
    }
    if x.chars().chain(y.chars()).any(|c| c.is_ascii_digit()) {
        return None;
    }
    if let Some(form) = same_word(x, y) {
        return Some(match form {
            Form::OneOrMany => {
                if y.ends_with('s') && (has(COUNTERS, &last) || last.parse::<f64>().is_ok_and(|n| n > 1.0)) {
                    Reason::MoreThanOne
                } else {
                    Reason::Matches
                }
            }
            Form::Other(base) => Reason::FormOf(base),
        });
    }
    // "dependent" -> "independent" changes what was said; it isn't a slip of the fingers.
    if ["in", "un", "im", "ir", "dis", "non", "re", "mis"].iter().any(|p| y.strip_prefix(p) == Some(x) || x.strip_prefix(p) == Some(y)) {
        return None;
    }
    if one_spelling(x) == one_spelling(y) {
        return None;
    }
    // "my sister car" -> "my sister's car", and the other way.
    if y.strip_suffix("'s") == Some(x) {
        return Some(Reason::Apostrophe);
    }
    if x.strip_suffix("'s") == Some(y) {
        return Some(Reason::NoApostrophe);
    }
    let (n, m) = (x.chars().count(), y.chars().count());
    (n >= 4 && m >= 4 && (swapped(x, y) || distance(x, y) <= (n.min(m) / 3).max(1))).then_some(Reason::Spelling)
}

/// "teh" -> "the", "adn" -> "and": the same letters in another order, and not a word itself.
fn typo_of_common(x: &str, y: &str) -> bool {
    let known = |w: &str| has(COMMON, w) || has(ARTICLES, w) || has(PREPOSITIONS, w) || has(SMALL, w);
    let sorted = |w: &str| {
        let mut c: Vec<char> = w.chars().collect();
        c.sort();
        c
    };
    // Real words with the letters of a common one.
    let real = ["form", "won", "own", "saw", "tow", "sit", "ton", "how", "owt", "gin", "tub", "sith", "hist"];
    !known(x) && !real.contains(&x) && x.chars().count() > 1 && (sorted(x) == sorted(y) || y.chars().count() >= 5 && distance(x, y) == 1)
}

enum Form {
    OneOrMany,
    Other(Option<String>),
}

/// "need" -> "needs", "box" -> "boxes", "try" -> "tries".
fn one_or_many(one: &str, more: &str) -> bool {
    more == format!("{one}s") || more == format!("{one}es") || one.strip_suffix('y').is_some_and(|s| s.len() > 1 && more == format!("{s}ies"))
}

/// "use" -> "used", "stop" -> "stopping", "easy" -> "easier", "quick" -> "quickly".
fn made_from(base: &str, w: &str) -> bool {
    let short = base.strip_suffix('e').unwrap_or(base);
    let double = format!("{base}{}", base.chars().last().unwrap_or_default());
    let y_to_i = base.strip_suffix('y').map(|s| format!("{s}i"));
    let i = |e: &str| y_to_i.as_ref().is_some_and(|s| w == format!("{s}{e}"));
    ["ed", "ing", "er", "est"].iter().any(|e| {
        w == format!("{base}{e}") || base.ends_with('e') && w == format!("{short}{e}") || w == format!("{double}{e}") || *e != "ing" && i(e)
    }) || w == format!("{base}ly")
        || i("ly")
        || w == format!("{base}al")
        || w == format!("{base}ally")
}

/// Whether two words are forms of one: "need"/"needs", "use"/"used", "quick"/"quickly".
fn same_word(x: &str, y: &str) -> Option<Form> {
    if x.chars().count().min(y.chars().count()) < 3 {
        return None;
    }
    if one_or_many(x, y) || one_or_many(y, x) {
        return Some(Form::OneOrMany);
    }
    if made_from(x, y) {
        return Some(Form::Other(Some(x.into())));
    }
    if made_from(y, x) {
        return Some(Form::Other(Some(y.into())));
    }
    // "raises" -> "raised": the word both are made from is one of them without its "s".
    for (w, other) in [(x, y), (y, x)] {
        if let Some(base) = w.strip_suffix('s') && base.chars().count() >= 3 && made_from(base, other) {
            return Some(Form::Other(Some(base.into())));
        }
    }
    let stem = |w: &str| ["ing", "ed", "ier", "iest", "er", "est", "ly"].iter().find_map(|e| w.strip_suffix(e).map(String::from));
    match (stem(x), stem(y)) {
        (Some(p), Some(q)) if p.chars().count() >= 3 && p == q => Some(Form::Other(None)),
        _ => None,
    }
}

/// British and American spellings of a word come out the same: "practise" and "practice", "colour"
/// and "color". Neither is a mistake.
fn one_spelling(w: &str) -> String {
    let w = w.replace('z', "s").replace('c', "s").replace("our", "or").replace("ogue", "og").replace("lled", "led").replace("lling", "ling").replace("ller", "ler");
    w.strip_suffix("re").map(|s| format!("{s}er")).unwrap_or(w)
}

/// Two neighbouring letters the wrong way round: "wierd".
fn swapped(x: &str, y: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (x.chars().collect(), y.chars().collect());
    let off: Vec<usize> = (0..a.len().min(b.len())).filter(|&i| a[i] != b[i]).collect();
    a.len() == b.len() && matches!(off[..], [i, j] if j == i + 1 && a[i] == b[j] && a[j] == b[i])
}

/// How many letters have to change, once the matching ends are set aside.
fn distance(x: &str, y: &str) -> usize {
    let (mut a, mut b): (Vec<char>, Vec<char>) = (x.chars().collect(), y.chars().collect());
    let head = a.iter().zip(&b).take_while(|(p, q)| p == q).count();
    a.drain(..head);
    b.drain(..head);
    let tail = a.iter().rev().zip(b.iter().rev()).take_while(|(p, q)| p == q).count();
    a.truncate(a.len() - tail);
    b.truncate(b.len() - tail);
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, p) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, q) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (above + 1).min(row[j] + 1).min(diagonal + usize::from(p != q));
            diagonal = above;
        }
    }
    row[b.len()]
}

/// Whether the writer might want their own word back after this change: a name or a spelling Iris
/// "fixed", never grammar like "need" -> "needs".
pub fn could_be_meant(from: &str, to: &str, before: &str) -> bool {
    let (from, to) = (from.trim(), to.trim());
    !to.is_empty()
        && from.chars().count() >= 2
        && from.chars().all(|c| c.is_alphabetic() || matches!(c, '\'' | '’' | '-'))
        && matches!(reason(from, to, before), None | Some(Reason::Spelling | Reason::SentenceStart | Reason::NameCapital | Reason::AllCapitals | Reason::NoCapital))
}

/// Every reason written out in the lists above: what the panel has to have room for.
#[cfg(test)]
pub fn written_out() -> Vec<&'static str> {
    let mixed = MIXED_UP.iter().flat_map(|set| set.iter().map(|w| w.1));
    mixed.chain(SWAPS.iter().map(|w| w.2)).chain(BELONGING.iter().map(|w| w.2)).filter(|s| !s.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn says(from: &str, to: &str, before: &str) -> Option<String> {
        reason(from, to, before).map(|r| r.words())
    }

    #[test]
    fn names_the_everyday_fixes() {
        for (from, to, before, want) in [
            ("i", "I", "hey, ", "“I” is always a capital"),
            ("i’m", "I’m", "", "“I” is always a capital"),
            ("the", "The", "It rained. ", "sentences start with a capital"),
            ("monday", "Monday", "see you ", "names need a capital letter"),
            ("Meeting", "meeting", "the ", "no capital needed here"),
            ("dont", "don't", "", "needs an apostrophe"),
            ("banana's", "bananas", "", "no apostrophe needed"),
            ("", ",", "However", "a comma was missing"),
            (".", "?", "are you in", "it’s a question"),
            (", he", ". He", "The man came at nine", "the sentence ends here"),
            ("a", "an", "in ", "“an” goes before a vowel sound"),
            ("", "the", "to ", "“the” was missing"),
            ("about", "", "discuss ", "“about” isn’t needed"),
            ("the", "", "in the ", "“the” was there twice"),
            ("of", "on", "depends ", "“on” is the usual word here"),
            ("recieve", "receive", "", "spelling"),
            ("sister", "sister's", "my ", "needs an apostrophe"),
            ("Thomas", "Thomas’s", "cousin ", "needs an apostrophe"),
            ("Monday's", "Monday", "on ", "no apostrophe needed"),
            ("noone", "no one", "so ", "written as separate words"),
            ("Alot", "A lot", "", "written as separate words"),
            ("wierd", "weird", "", "spelling"),
            ("teh", "the", "", "spelling"),
            ("need", "needs", "one thing ", "has to match the words around it"),
            ("went", "gone", "have ", "the right form of “go”"),
            ("breaked", "broke", "", "the right form of “break”"),
            ("raises", "raised", "", "the right form of “raise”"),
            ("informations", "information", "", "“information” is never plural"),
            ("alot", "a lot", "", "written as separate words"),
            ("this", "these", "", "there’s more than one"),
            ("its look", "it looks", "", "the “s” goes on “looks”"),
            ("apple", "apples", "three ", "there’s more than one"),
        ] {
            assert_eq!(says(from, to, before).as_deref(), Some(want), "{from} -> {to}");
        }
    }

    /// Words people mix up say what the right one means, in either direction.
    #[test]
    fn says_what_the_right_word_means() {
        for (from, to, want) in [
            ("your", "you're", "“you’re” means “you are”"),
            ("you’re", "your", "“your” means belonging to you"),
            ("then", "than", "“than” is for comparing"),
            ("its", "it's", "“it’s” means “it is” or “it has”"),
            ("of", "have", "“have” can sound like “of”"),
            ("much", "many", "“many” is for things you can count"),
            ("laying", "lying", "“lie” means rest, “lay” means put down"),
            ("sole", "soul", "sounds the same, but a different word"),
            ("me", "I", "“I” when you’re the one doing it"),
            ("I", "me", "“me” when you’re not the one doing it"),
        ] {
            assert_eq!(says(from, to, "").as_deref(), Some(want), "{from} -> {to}");
        }
    }

    /// Real answers a hasty rule would explain wrongly. No reason beats a wrong one.
    #[test]
    fn stays_quiet_when_not_sure() {
        for (from, to, before) in [
            ("form", "from", ""),
            ("can't", "can", ""),
            ("hers", "his", ""),
            ("he", "she", ""),
            ("dependent", "independent", ""),
            ("practises", "practices", "she "),
            ("colour", "color", ""),
            ("travelling", "traveling", ""),
            ("centre", "center", ""),
            ("26", "16", ""),
            ("cummings", "Cummings", "e.e. "),
            ("patel", "Patel", "Dr. "),
            ("years", "-year-", "a 16"),
            ("iphone", "iPhone", "my "),
            ("Howver", "However,", ""),
            ("not", "", "do "),
            ("tomorrow", "", "see you "),
            ("the big red", "that", ""),
            ("wont never", "won't ever", ""),
            ("", "", ""),
            // Blank lines and spaces taken out, and Chinese marked by the letter.
            ("\n\n", "", "Hi Priya,"),
            ("\r\n", "", ""),
            ("  ", " ", "see"),
            ("在", "再", "我们"),
            ("的", "得", "跑"),
            ("Thomas'", "Thomas's", ""),
            ("James’s", "James’", ""),
            ("Chris'", "Chris's", "grab "),
            ("round", "around", "brittle "),
            ("home", "hone", "let's "),
            ("stepladder", "step ladder", "taller "),
            ("same", "same", ""),
        ] {
            assert_eq!(says(from, to, before), None, "{from} -> {to}");
        }
    }

    /// "where is the key" -> "where the key is": the word moved; it wasn't extra, then missing.
    #[test]
    fn a_moved_word_has_moved() {
        let draft = "do u know where is the key";
        let got = each(&[("is ", "", 16), ("", " is", 26)], draft);
        assert_eq!(got, vec![Some(Reason::Moved("is".into())), Some(Reason::Moved("is".into()))]);
        assert_eq!(got[0].as_ref().unwrap().words(), "“is” goes in another place");
    }

    /// "at nine, he left" -> "at nine. He left": two fixes side by side. The second is read with the
    /// first one made, so it says a sentence starts, not that "he" is a name.
    #[test]
    fn a_fix_beside_another_is_read_after_it() {
        let says = |changes: &[(&str, &str, usize)], draft: &str| -> Vec<String> {
            each(changes, draft).into_iter().map(|r| r.map_or("-".into(), |r| r.words())).collect()
        };
        let draft = "The plumber came at nine, he left at ten.";
        assert_eq!(says(&[(",", ".", 24), ("he", "He", 26)], draft), ["the sentence ends here", "sentences start with a capital"]);
        assert_eq!(says(&[(",", "?", 24), ("he", "He", 26)], draft)[1], "sentences start with a capital");
        // A full stop put in where there was nothing, and one in a line of its own before it.
        assert_eq!(says(&[("", ".", 5), ("we", "We", 6)], "I ran we sat")[1], "sentences start with a capital");
        // Words between them: the comma that went has nothing to do with the name.
        assert_eq!(says(&[(",", ".", 24), ("ten", "Ten", 37)], draft)[1], "names need a capital letter");
        // Places that don't add up are read as the writer wrote them.
        assert_eq!(says(&[("nine", ".", 3), ("priya", "Priya", 9)], "hi there priya")[1], "names need a capital letter");
    }

    /// A long draft is read from just before the change, never cut inside a word or a letter.
    #[test]
    fn looks_only_just_before() {
        assert_eq!(just_before("Hi. the", 4), "Hi. ");
        let long = format!("{} नमस्ते. ", "é".repeat(200));
        let near = just_before(&long, long.len());
        assert!(near.len() <= 124 && near.trim_start().starts_with("नमस्ते"), "{near}");
        assert_eq!(just_before("short", 99), "");
    }

    /// The label is a margin note, in words a reader who never studied grammar knows.
    #[test]
    fn reasons_are_short_and_plain() {
        let all: Vec<&str> =
            MIXED_UP.iter().flat_map(|g| g.iter().map(|w| w.1)).chain(SWAPS.iter().map(|s| s.2)).chain(BELONGING.iter().map(|b| b.2)).collect();
        for s in all.into_iter().filter(|s| !s.is_empty()) {
            assert!(s.chars().count() <= 44, "too long for the margin: {s}");
            assert!(!s.contains('\''), "straight apostrophe: {s}");
            for jargon in ["pronoun", "verb", "noun", "tense", "plural", "subject", "object", "article", "preposition", "clause", "agreement"] {
                assert!(!s.contains(jargon), "{jargon}: {s}");
            }
        }
    }

    /// Only a name or a spelling is offered back, never grammar.
    #[test]
    fn offers_back_names_not_grammar() {
        assert!(could_be_meant("Abhijyan", "Abhijeet", ""));
        assert!(could_be_meant("Kubernets", "Kubernetes", ""));
        for (from, to) in [("need", "needs"), ("went", "gone"), ("your", "you're"), ("i'm", "I'm"), ("word", ""), ("a", "an"), ("x1", "x2")] {
            assert!(!could_be_meant(from, to, ""), "{from} -> {to}");
        }
    }
}
