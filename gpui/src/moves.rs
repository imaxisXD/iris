//! Words a Fix moved: "send to me $100" → "send $100 to me". On the paper that's two marks, the
//! words taken out here and put in there, but it's one fix: with only one of them undone the words
//! would be lost ("send to me") or there twice. So the marks that share moved words are one
//! `model::Change`, pointed at, counted, undone and explained together.
//!
//! **Each mark is a fix of its own unless it's plain that words moved.** Two marks tied by mistake
//! take away a choice; a move that's missed shows on the paper, and its other mark can be undone too.
//!
//! **What has moved** is a word that only went from one mark and only came in another:
//! - A word on both sides of a mark stayed. Between those, as many words as were put in are
//!   replacements, and only what's over can have left ("your" → "you're" sent nothing anywhere).
//! - It has one place to have gone to, within reach (`reach`): a word of its own ("yesterday")
//!   anywhere in its clause, a little one ("to", "is") only close by, and a phrase further.
//!
//! Two stretches that changed places, one of them a phrase, are told by their shape (`exchanged`):
//! "to the teacher the homework" → "the homework to the teacher", where "the" stayed and the marks
//! fall between. Two single words never are: "their and there" → "there and their" can as well be two
//! mistakes, each put right where it stands.
//!
//! **Left as two on purpose** (`left_as_two_on_purpose`): two words that changed places ("salt and
//! pepper"), a word that changed as it moved ("left" → "leave"), one that could have gone to several
//! places, a little word that went far, one replaced where it stood, and two whole sentences that
//! changed places.
//!
//! Chinese and Japanese, which have no spaces, are told by the letter.
//!
//! A space goes over a comma the same way ("said ,hello" → "said, hello"): with only the one put in
//! undone, the words would run into each other (`spaces`).

use std::collections::HashMap;
use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::model::{Change, Seg, spaceless};
use crate::reasons;

/// How many words a little word on its own can go over, not counting articles. Any further and the same
/// one is as likely to be missing there.
const NEAR: usize = 2;
/// These go over who or what they're about, one word ("what you are"), and further only in what's
/// asked (`asking`): "where is the nearest bus station" ↔ "where the nearest bus station is".
const VERBS: &[&str] = &[
    "am", "is", "are", "was", "were", "will", "would", "can", "could", "shall", "should", "may", "might", "must", "have", "has", "had", "do", "does", "did",
];
/// Words another clause starts with, and who one is about: "I am agree I wrong".
const JOINING: &[&str] = &[
    "but", "so", "because", "as", "while", "when", "whenever", "if", "unless", "that", "who", "which", "what", "where", "wherever", "how", "why",
    "whether", "than", "then", "until", "till", "before", "after", "once", "though", "although", "since", "whereas", "yet", "nor",
];
const ABOUT: &[&str] = &["i", "we", "he", "she", "they"];
/// Rows aren't counted further than this, nor more places held against each other, nor a word looked for
/// over more of them: the same word hundreds of times over would take seconds.
const ROW: usize = 8;

/// The marks that belong together: for each, the first of its set.
struct Sets(Vec<usize>);

impl Sets {
    fn first(&self, i: usize) -> usize {
        self.0[i]
    }
    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.0[a].min(self.0[b]), self.0[a].max(self.0[b]));
        if a != b { self.0.iter_mut().filter(|x| **x == b).for_each(|x| *x = a) }
    }
}

/// A word of one mark, taken out or put in.
struct Word {
    mark: usize,
    /// In small letters, without the marks round it or whose it is: "Sam's" is Sam.
    plain: String,
    /// Its place among the mark's words without the articles, to tell which stand side by side.
    place: usize,
    /// Where it is in the mark's words (`Change::from` or `to`), in bytes.
    at: Range<usize>,
    /// Which part of its mark it's in, between what stayed (`loose`). None for a word that did.
    part: Option<usize>,
    /// For one taken out, where that part is in what the mark puts in.
    stands: Range<usize>,
}

/// `marks` (one for each run of changed words in `segments`, in reading order) with the ones that
/// share moved words, or a moved space, made one.
pub fn together(segments: &[Seg], marks: Vec<Change>) -> Vec<Change> {
    spaces(segments, by_words(segments, marks))
}

/// `changes` with the two ends of a space Iris moved over a comma, a full stop or a bracket made
/// one. The end it was taken from has nothing to point at when nothing else changed there, so it
/// wasn't in any of them.
fn spaces(segments: &[Seg], changes: Vec<Change>) -> Vec<Change> {
    let mut runs: Vec<Range<usize>> = Vec::new();
    let mut i = 0;
    while i < segments.len() {
        let start = i;
        while segments.get(i).is_some_and(|s| !matches!(s, Seg::Same(_))) { i += 1 }
        if i > start { runs.push(start..i) }
        i += 1;
    }
    let over: Vec<usize> = (1..runs.len()).filter(|&k| space_moved(segments, &runs[k - 1], &runs[k])).collect();
    if over.is_empty() || changes.is_empty() {
        return changes;
    }
    let run_of = |r: &Range<usize>| runs.partition_point(|x| x.start < r.start);
    let mut sets = Sets((0..runs.len()).collect());
    changes.iter().for_each(|c| c.segs.iter().for_each(|r| sets.join(run_of(&c.segs[0]), run_of(r))));
    over.iter().for_each(|&k| sets.join(k - 1, k));
    let mut whole: Vec<Change> = Vec::with_capacity(changes.len());
    let mut at: HashMap<usize, usize> = HashMap::new();
    for c in changes {
        match at.get(&sets.first(run_of(&c.segs[0]))) {
            Some(&n) => take_in(&mut whole[n], c),
            None => {
                at.insert(sets.first(run_of(&c.segs[0])), whole.len());
                whole.push(c);
            }
        }
    }
    for &k in &over {
        let Some(&n) = at.get(&sets.first(k)) else { continue };
        let segs = &mut whole[n].segs;
        for r in [&runs[k - 1], &runs[k]] {
            if !segs.contains(r) { segs.push(r.clone()) }
        }
        segs.sort_unstable_by_key(|r| r.start);
    }
    whole
}

/// Whether a space went over what's between two runs of changes, to the right or to the left:
/// out of one, into the other, and only commas and the like between them.
fn space_moved(segments: &[Seg], a: &Range<usize>, b: &Range<usize>) -> bool {
    let between = &segments[a.end..b.start];
    if segments[a.clone()].iter().chain(&segments[b.clone()]).any(|s| s.text().contains(['\n', '\r'])) {
        return false;
    }
    if !between.iter().all(|s| s.text().chars().all(|c| !c.is_alphanumeric() && !c.is_whitespace())) {
        return false;
    }
    // Whether the writer's text, and Iris's, have a space next to the comma on this side of it.
    let blank = |i: Option<usize>, end: bool| {
        i.and_then(|i| segments.get(i)).is_some_and(|s| if end { s.text().ends_with(char::is_whitespace) } else { s.text().starts_with(char::is_whitespace) })
    };
    let faces = |r: &Range<usize>, end: bool| {
        // The words that were there, or what stands beyond them when there were none.
        let has = |added: bool| {
            let mut own = r.clone().filter(|&i| matches!(segments[i], Seg::Added(_)) == added && !segments[i].text().is_empty());
            let (own, beyond) = if end { (own.next_back(), r.start.checked_sub(1)) } else { (own.next(), Some(r.end)) };
            blank(own.or(beyond), end)
        };
        (has(false), has(true))
    };
    matches!((faces(a, true), faces(b, false)), ((true, false), (false, true)) | ((false, true), (true, false)))
}

/// Makes `more` part of `c`, which comes before it.
fn take_in(c: &mut Change, more: Change) {
    c.segs.extend(more.segs);
    c.also.push(more.at);
    c.also.extend(more.also);
    c.moved.extend(more.moved);
    for (all, more) in [(&mut c.from, more.from), (&mut c.to, more.to)] {
        // A space that went says nothing beside words.
        if more.trim().is_empty() {
            continue;
        }
        if !all.trim().is_empty() {
            all.push_str(" … ");
        }
        all.push_str(&more);
    }
}

/// `together`, for words.
fn by_words(segments: &[Seg], marks: Vec<Change>) -> Vec<Change> {
    if marks.len() < 2 {
        return marks;
    }
    let text = Text::of(segments);
    let mut sets = Sets((0..marks.len()).collect());
    // What moved, for the first mark of each set.
    let mut moved: Vec<Vec<String>> = vec![vec![]; marks.len()];
    let told = swapped(segments, &text, &marks, &mut sets, &mut moved);

    let (out, put, sizes) = loose(segments, &marks, &told);
    let pairs = matched(&text, &marks, &out, &put, &sizes);
    pairs.iter().for_each(|&(n, k)| sets.join(out[n].mark, put[k].mark));
    // Those that stood side by side, and still do, are said together.
    let mut stretches: Vec<Vec<(usize, usize)>> = Vec::new();
    for &(n, k) in &pairs {
        match stretches.last_mut() {
            Some(s) if follows(&out, &put, s, (n, k)) => s.push((n, k)),
            _ => stretches.push(vec![(n, k)]),
        }
    }
    for s in stretches {
        let (from, to): (Vec<&Word>, Vec<&Word>) = s.iter().map(|&(n, k)| (&out[n], &put[k])).unzip();
        moved[sets.first(from[0].mark)].push(quoted(&marks[from[0].mark].from, &from, &marks[to[0].mark].to, &to));
    }
    amounts(&marks, &mut sets, &mut moved);
    if (0..marks.len()).all(|i| sets.first(i) == i) {
        return marks;
    }
    let mut whole: Vec<Change> = Vec::with_capacity(marks.len());
    let mut at: HashMap<usize, usize> = HashMap::new();
    for (i, mark) in marks.into_iter().enumerate() {
        let first = sets.first(i);
        if first == i {
            at.insert(i, whole.len());
            whole.push(Change { moved: std::mem::take(&mut moved[i]), ..mark });
        } else {
            take_in(&mut whole[at[&first]], mark);
        }
    }
    whole
}

/// Ties the mark a number went out of to the one it came in at, however each of them writes it: "Sam
/// 1000" → "1,000 to Sam". Undone at one end only, the amount was gone, or there twice. No other word
/// is tied on so little, but a wrong amount costs more than a choice does.
fn amounts(marks: &[Change], sets: &mut Sets, moved: &mut [Vec<String>]) {
    // The numbers with more of them on one side of a mark than on the other: gone, and come.
    let mut left: [Vec<(usize, Figure)>; 2] = Default::default();
    for (i, mark) in marks.iter().enumerate() {
        let (mut gone, mut came) = (figures(&mark.from), figures(&mark.to));
        for same in Figure::SAME {
            gone.retain(|n| came.iter().position(|other| same(n) == same(other)).map(|k| came.remove(k)).is_none());
        }
        for (side, some) in [gone, came].into_iter().enumerate() {
            left[side].extend(some.into_iter().filter(|n| !n.word).map(|n| (i, n)));
        }
    }
    let mut pairs: Vec<(usize, usize, String)> = Vec::new();
    for same in Figure::SAME {
        let mut all: HashMap<String, [Vec<(usize, Figure)>; 2]> = HashMap::new();
        for (side, some) in left.iter_mut().enumerate() {
            some.drain(..).for_each(|(i, n)| all.entry(same(&n).to_string()).or_default()[side].push((i, n)));
        }
        for [gone, came] in all.into_values() {
            let (mut gone, mut came) = (gone.into_iter(), came.into_iter());
            let both = gone.len().min(came.len());
            pairs.extend(gone.by_ref().take(both).zip(came.by_ref().take(both)).map(|((a, n), (b, _))| (a, b, n.written)));
            left[0].extend(gone);
            left[1].extend(came);
        }
        left.iter_mut().for_each(|some| some.sort_unstable_by_key(|&(i, _)| i));
    }
    pairs.sort_unstable();
    for (a, b, written) in pairs {
        let (first, other) = (sets.first(a).min(sets.first(b)), sets.first(a).max(sets.first(b)));
        if first == other {
            continue;
        }
        sets.join(a, b);
        let more = std::mem::take(&mut moved[other]);
        moved[first].extend(more);
        moved[first].push(written);
    }
}

/// These stand right against a number, and aren't part of a name: "USD1000" → "USD 1,000".
const MONEY: &[&str] = &[
    "usd", "eur", "gbp", "inr", "aud", "cad", "nzd", "sgd", "hkd", "jpy", "cny", "rmb", "krw", "twd", "thb", "chf", "sek", "nok", "dkk", "pln", "aed",
    "sar", "zar", "brl", "mxn", "php", "idr", "myr", "vnd", "try", "rs", "rm", "rp", "kr",
];
/// In one mark, "2" → "two" is the same number.
const WORDS: &[&str] = &["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve"];

/// A number in a text, and what it's told by.
struct Figure {
    written: String,
    /// How much it is: "1250.5" for "1,250.50" and "1 250,5", "10:30" for "10:30".
    amount: String,
    /// Its figures alone: "1000" for "10:00".
    all: String,
    /// "3" for "3:00".
    hour: String,
    /// Written out: "two".
    word: bool,
}

impl Figure {
    /// What makes two the same number, the surest first: "12.5" is never "125" while there's a "12.50",
    /// nor "300" three o'clock while there's a "300.00", or a "3".
    const SAME: [fn(&Figure) -> &str; 3] = [|n| &n.amount, |n| &n.hour, |n| &n.all];
}

/// How much `written`, a number, is: "1250.5" for "1,250.50". A time, a date or a phone number is as
/// it's written.
fn amount(written: &str) -> String {
    let all: String = written.chars().filter(|c| c.is_numeric()).collect();
    // One figure or two after the last mark are cents, more are a thousand's.
    let cents = written.rfind(['.', ',']).map_or(0, |at| written.len() - at - 1);
    if written.contains([':', '/', '-', '–', '\u{2010}', '\u{2011}']) {
        written.replace(['–', '\u{2010}', '\u{2011}'], "-")
    } else if matches!(cents, 1 | 2) {
        let (whole, cents) = all.split_at(all.len() - cents);
        format!("{whole}.{cents}").trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        all
    }
}

/// The numbers in `text`. Not one that's part of a name ("Q3", "draft2"), nor "1st", which is as
/// likely to be somebody's "first".
fn figures(text: &str) -> Vec<Figure> {
    let named = |before: &str| {
        // Only where words have spaces round them: "把1,000元" is an amount.
        let word = &before[before.trim_end_matches(|c: char| c.is_lowercase() || c.is_uppercase()).len()..];
        !word.is_empty() && !MONEY.contains(&word.to_lowercase().as_str())
    };
    let written_out = text.unicode_words().filter_map(|w| WORDS.iter().position(|n| w.eq_ignore_ascii_case(n))).map(|n| {
        let n = n.to_string();
        Figure { written: String::new(), amount: n.clone(), all: n.clone(), hour: n, word: true }
    });
    crate::model::numbers(text)
        .into_iter()
        .filter(|r| !named(&text[..r.start]) && !["st", "nd", "rd", "th"].iter().any(|th| text[r.end..].starts_with(th)))
        .map(|r| {
            let written = text[r].to_string();
            let all: String = written.chars().filter(|c| c.is_numeric()).collect();
            let amount = amount(&written);
            let hour = written.strip_suffix(":00").unwrap_or(&amount).to_string();
            Figure { written, amount, all, hour, word: false }
        })
        .chain(written_out)
        .collect()
}

/// Iris's text, and where each of `Answer::segments` starts in it.
struct Text {
    answer: String,
    starts: Vec<usize>,
    /// Where the answer's sentences end.
    ends: Vec<usize>,
    /// Whether the mark that starts with each segment changes a line break.
    lines: Vec<bool>,
}

impl Text {
    fn of(segments: &[Seg]) -> Text {
        let (mut answer, mut starts) = (String::new(), Vec::with_capacity(segments.len() + 1));
        for s in segments {
            starts.push(answer.len());
            if !matches!(s, Seg::Removed(_)) { answer.push_str(s.text()) }
        }
        starts.push(answer.len());
        let ends = sentence_ends(&answer);
        let mut lines = vec![false; segments.len()];
        for i in (0..segments.len()).rev() {
            lines[i] = !matches!(segments[i], Seg::Same(_)) && (segments[i].text().contains(['\n', '\r']) || lines.get(i + 1).is_some_and(|l| *l));
        }
        Text { answer, starts, ends, lines }
    }
    /// Whether no sentence ends in this stretch of the answer.
    fn goes_on(&self, stretch: &Range<usize>) -> bool {
        self.ends.get(self.ends.partition_point(|&e| e < stretch.start)).is_none_or(|&e| e >= stretch.end)
    }
}

/// Two stretches that changed places. Which marks those are.
fn swapped(segments: &[Seg], text: &Text, marks: &[Change], sets: &mut Sets, moved: &mut [Vec<String>]) -> Vec<bool> {
    let mut told = vec![false; marks.len()];
    // Not one that only changed a capital or a comma beside them: "On Monday IS the meeting".
    let small = |s: &str| written(s).iter().map(|w| w.1.to_lowercase()).collect::<Vec<_>>();
    let other: Vec<bool> = marks.iter().map(|m| small(&m.from) != small(&m.to)).collect();
    for i in (0..marks.len()).filter(|&i| other[i]) {
        for j in i + 1..marks.len().min(i + ROW) {
            let all = marks[i].segs[0].start..marks[j].segs[0].end;
            let (start, end) = (text.starts[all.start], text.starts[all.end]);
            let way = start..start + text.answer[start..end].trim_end_matches(|c: char| !c.is_alphanumeric()).len();
            // Longer than any two phrases are.
            if told[i] || told[j] || !text.goes_on(&way) || segments[all.clone()].iter().map(|s| s.text().len()).sum::<usize>() > 600 {
                break;
            }
            let changed: Vec<&Change> = (i..=j).filter(|&m| other[m]).map(|m| &marks[m]).collect();
            let Some(both) = exchanged(&segments[all], &changed) else { continue };
            (i + 1..=j).filter(|&m| other[m]).for_each(|m| sets.join(i, m));
            told[i..=j].fill(true);
            moved[i] = both.into();
            break;
        }
    }
    told
}

/// The two stretches of `segments`, from the first of these marks to the last, that changed places when
/// nothing else changed there: side by side, or over one word ("On Monday is the meeting"), in one
/// clause. No two mistakes come to that when one is a phrase, with a word of its own in each, and it
/// isn't the same one ("I must checkout, the check out is slow").
fn exchanged(segments: &[Seg], marks: &[&Change]) -> Option<[String; 2]> {
    // Taken out here and put in there: it's plain which of them moved, and `matched` says so.
    if matches!(marks, [a, b] if a.to.is_empty() && b.from.is_empty() || a.from.is_empty() && b.to.is_empty()) {
        return None;
    }
    let read = |not: fn(&Seg) -> bool| segments.iter().filter(|s| !not(s)).map(Seg::text).collect::<String>();
    let (from, to) = (read(|s| matches!(s, Seg::Added(_))), read(|s| matches!(s, Seg::Removed(_))));
    let all = |text: &str| words(text, 0).into_iter().filter(|w| !sign(&w.plain)).collect::<Vec<_>>();
    let (was, is) = (all(&from), all(&to));
    // "100$, $100" → "$100, $100" is in the order it was.
    if was.len() != is.len() || was.iter().map(|w| &w.plain).eq(is.iter().map(|w| &w.plain)) {
        return None;
    }
    // "send to Sam" → "Send EUR": a word that stayed, beside those that didn't, is no part of either.
    let same = |(a, b): &(&Word, &Word)| a.plain == b.plain;
    let (start, end) = (was.iter().zip(&is).take_while(same).count(), was.iter().rev().zip(is.iter().rev()).take_while(same).count());
    let (was, is) = (&was[start..was.len() - end], &is[start..is.len() - end]);
    // They're in the swap's own first mark, or its last. A mark with nothing but such words is a
    // mistake of its own: "2000 bags, black pepper and salt" → "2,000 bags, salt and black pepper".
    let long = |run: &mut dyn Iterator<Item = &Seg>, not: fn(&Seg) -> bool| run.take_while(|s| !matches!(s, Seg::Same(_))).filter(|s| !not(s)).map(|s| s.text().len()).sum::<usize>();
    let (added, removed): (fn(&Seg) -> bool, fn(&Seg) -> bool) = (|s| matches!(s, Seg::Added(_)), |s| matches!(s, Seg::Removed(_)));
    let first = was[0].at.start < long(&mut segments.iter(), added) || is[0].at.start < long(&mut segments.iter(), removed);
    let last = was[was.len() - 1].at.end + long(&mut segments.iter().rev(), added) > from.len() || is[is.len() - 1].at.end + long(&mut segments.iter().rev(), removed) > to.len();
    if start > 0 && !first || end > 0 && !last {
        return None;
    }
    let own = |all: &[Word]| all.iter().any(|w| !little(&w.plain));
    // `was[..n]` and `was[m..]`, and what's between them.
    let turned = |&(n, m): &(usize, usize)| {
        let (a, over, b) = (&was[..n], &was[n..m], &was[m..]);
        let apart = |all: &[Word]| all.iter().map(|w| &w.plain[..]).collect::<String>();
        let between = &from[a[n - 1].at.end..b[0].at.start];
        a.len() + b.len() > 2 && b.iter().chain(over).chain(a).map(|w| &w.plain).eq(is.iter().map(|w| &w.plain))
            && own(a) && own(b) && apart(a) != apart(b)
            && !clause_ends(between) && over.iter().all(|w| !JOINING.contains(&w.plain.as_str()) && ![a[n - 1].at.end..w.at.start, w.at.end..b[0].at.start].iter().any(|r| from[r.clone()].contains(',')))
    };
    let (n, m) = (1..was.len()).flat_map(|n| [(n, n), (n, n + 1)]).filter(|&(_, m)| m < was.len()).find(turned)?;
    // Each with its article, and both halves of what stands round it.
    let starts = |after: usize| written(&from).into_iter().find(|w| w.0 >= after && !sign(w.1)).map(|w| w.0);
    let read = |start: usize, end: usize| { let (start, end) = with_brackets(&from, start, end); from[start..end].to_string() };
    Some([read(starts(was[0].at.start)?, was[n - 1].at.end), read(starts(was[m - 1].at.end)?, was[was.len() - 1].at.end)])
}

/// The words that are on one side only of their mark: gone, or new. And how many of each there are in
/// every part of a mark, between what stayed: a word, a full stop or a comma ("report. Both they" →
/// "report yesterday. They" is a word put in before the full stop, and one gone after it).
fn loose(segments: &[Seg], marks: &[Change], told: &[bool]) -> (Vec<Word>, Vec<Word>, Vec<[usize; 2]>) {
    let (mut out, mut put, mut sizes) = (Vec::new(), Vec::new(), Vec::new());
    for (i, mark) in marks.iter().enumerate().filter(|(i, _)| !told[*i]) {
        let (mut from, mut to) = (words(&mark.from, i), words(&mark.to, i));
        if mark.to.is_empty() && from.iter().all(|w| little(&w.plain)) && twice(segments, &mark.segs[0]) {
            continue;
        }
        let (was, is) = (pieces(&mark.from, &from), pieces(&mark.to, &to));
        let mut places: HashMap<&str, Vec<usize>> = HashMap::new();
        is.iter().enumerate().for_each(|(k, p)| places.entry(&p.plain).or_default().push(k));
        // From one that stayed to the next, in the order they're in there.
        let (mut n, mut k, mut start) = (0, 0, 0);
        for x in 0..=was.len() {
            let y = match was.get(x) {
                Some(p) => places.get(p.plain.as_str()).and_then(|all| all.get(all.partition_point(|&y| y < k)).copied()),
                None => Some(is.len()),
            };
            let Some(y) = y else { continue };
            let stands = start..is.get(y).map_or(mark.to.len(), |p| p.at.start);
            let mut size = [0; 2];
            for (side, all, words) in [(0, &was[n..x], &mut from), (1, &is[k..y], &mut to)] {
                for w in all.iter().filter_map(|p| p.word) {
                    words[w].part = Some(sizes.len());
                    if side == 0 { words[w].stands = stands.clone() }
                    size[side] += 1;
                }
            }
            sizes.push(size);
            (n, k, start) = (x + 1, y + 1, is.get(y).map_or(0, |p| p.at.end));
        }
        out.extend(from.into_iter().filter(|w| w.part.is_some()));
        put.extend(to.into_iter().filter(|w| w.part.is_some()));
    }
    (out, put, sizes)
}

/// A word of a mark, or what ends or parts a sentence between two of them.
struct Piece {
    plain: String,
    at: Range<usize>,
    /// Which of the mark's `words` it is.
    word: Option<usize>,
}

fn pieces(text: &str, words: &[Word]) -> Vec<Piece> {
    let (mut all, mut end) = (Vec::new(), 0);
    for (word, at) in words.iter().map(|w| w.at.clone()).chain([text.len()..text.len()]).enumerate() {
        let parting = |c: char| matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | '\n' | '。' | '，' | '、' | '；' | '：' | '！' | '？');
        all.extend(text[end..at.start].match_indices(parting).map(|(i, c)| Piece { plain: c.into(), at: end + i..end + i + c.len(), word: None }));
        end = at.end;
        all.extend(words.get(word).map(|w| Piece { plain: w.plain.clone(), at, word: Some(word) }));
    }
    all
}

/// Which of the words that went came back where, in the order they went.
fn matched(text: &Text, marks: &[Change], out: &[Word], put: &[Word], sizes: &[[usize; 2]]) -> Vec<(usize, usize)> {
    let mut places: HashMap<&str, Vec<usize>> = HashMap::new();
    put.iter().enumerate().for_each(|(k, w)| places.entry(&w.plain).or_default().push(k));
    // How many more words a part of a mark has on this side than on the other: in "made … did" →
    // "took … made" each stands where another stood.
    let part = |w: &Word| w.part.expect("loose");
    let over = |p: usize, side: usize| sizes[p][side].saturating_sub(sizes[p][1 - side]);
    let fits = |row: &[Word], w: &Word, side: usize| row.iter().filter(|r| r.part == w.part).count() <= over(part(w), side);
    // The best place for each, and how many words in a row go there. None when there are two as good.
    let mut best: [HashMap<usize, (usize, Option<usize>)>; 2] = Default::default();
    let mut known = Known::new();
    // "and" and "or" only stand between what did: "salt and pepper".
    for (n, w) in out.iter().enumerate().filter(|(_, w)| !matches!(w.plain.as_str(), "and" | "or")) {
        let all = places.get(w.plain.as_str()).map_or(&[][..], |p| p);
        let here = all.partition_point(|&k| put[k].mark < w.mark);
        for &k in &all[here.saturating_sub(ROW)..(here + ROW).min(all.len())] {
            let row = in_a_row(out, put, n, k);
            let came = k + row.start - n..k + row.end - n;
            if put[k].mark == w.mark || !fits(&out[row.clone()], w, 0) || !fits(&put[came.clone()], &put[k], 1) || !reach(text, marks, &out[row.clone()], &put[came], &mut known) {
                continue;
            }
            for (side, one, other) in [(0, n, k), (1, k, n)] {
                let most = best[side].entry(one).or_insert((0, None));
                if row.len() > most.0 { *most = (row.len(), Some(other)) } else if row.len() == most.0 { most.1 = None }
            }
        }
    }
    let is_best = |side: usize, one: usize, other: usize| best[side].get(&one).is_some_and(|b| b.1 == Some(other));
    (0..out.len()).filter_map(|n| best[0].get(&n)?.1.map(|k| (n, k))).filter(|&(n, k)| is_best(1, k, n)).collect()
}

/// Whether the words of `row` are a phrase nobody would write twice by chance: two at least, and not
/// only little ones.
fn phrase(row: &[Word]) -> bool {
    row.len() > 1 && row.iter().any(|w| !little(&w.plain))
}

/// Whether words like that (a row of them, little, a verb) can have gone over a stretch, once it's
/// worked out: a thousand of them can go from one mark.
type Known = HashMap<(Range<usize>, Range<usize>, [bool; 3]), bool>;

/// Whether a `row` of words side by side can have gone from where they were to where they `came`. A
/// phrase can go anywhere. A word of its own that's gone from one place in a clause and new in another
/// has moved, and so have two little ones ("to her"). A little one says less, as every sentence has
/// some, and so does "he is".
fn reach(text: &Text, marks: &[Change], row: &[Word], came: &[Word], known: &mut Known) -> bool {
    if phrase(row) {
        return true;
    }
    let ends = |all: &[Word]| (all[0].mark, all[0].at.start, all[all.len() - 1].at.end);
    // Where a stretch of what a mark puts in is in the answer: its words are without the spaces round
    // them, which go with the ones at its edge.
    let place = |mark: usize, start: usize, end: usize| {
        let run = &marks[mark].segs[0];
        let all = text.starts[run.start]..text.starts[run.end];
        let words = all.start + text.answer[all.clone()].len() - text.answer[all.clone()].trim_start().len();
        (if start == 0 { all.start } else { words + start })..words + end
    };
    let (from, (to, start, end)) = (row[0].mark, ends(came));
    let (gone, come) = (place(from, row[0].stands.start, row[row.len() - 1].stands.end), place(to, start, end));
    // What's put in where the word was could be on either side of it, so it counts as on the way. In
    // telling how far that is it doesn't.
    let (way, over) = if gone.start < come.start { (gone.start..come.start, gone.end..come.start) } else { (come.end..gone.start, come.end..gone.start) };
    if !text.goes_on(&way) {
        return false;
    }
    let is = |all: &dyn Fn(&str) -> bool| row.iter().all(|w| all(&w.plain));
    let verb = !is(&|w| !VERBS.contains(&w));
    let near = is(&little) && (row.len() == 1 || verb);
    let letters = is(&spaceless);
    *known.entry((way.clone(), over.clone(), [near, verb, letters || row.len() == 1])).or_insert_with(|| {
        let on_the_way = &text.answer[over.start.min(over.end)..over.end];
        // The line break next to a word of its own can be put right with it. "to her" can be on the
        // next line of a sentence broken by hand, and Chinese isn't.
        let lines = near && [from, to].iter().any(|&m| text.lines[marks[m].segs[0].start])
            || (letters || row.len() == 1) && on_the_way.contains(['\n', '\r']);
        !lines && !clause_ends(&text.answer[way.clone()]) && one_clause(on_the_way, verb)
            && (!near || close(on_the_way, verb, || asking(&text.answer[..gone.start.min(come.start)])))
    })
}

/// Whether something is asked where `before` ends: "where", "how long", "what time". Not "who" or
/// "which", which say more of a word as often: "people who are work at night tired".
fn asking(before: &str) -> bool {
    // No two words are longer.
    let start = (before.len().saturating_sub(80)..=before.len()).find(|&i| before.is_char_boundary(i)).unwrap_or(0);
    let last: Vec<String> = written(&before[start..]).into_iter().rev().take(2).map(|w| w.1.to_lowercase()).collect();
    let who = |w: &str| ABOUT.contains(&w) || matches!(w, "it" | "you");
    match last.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [last, ..] if matches!(last, "what" | "where" | "when" | "why" | "how") => true,
        ["time", "what"] => true,
        [last, "how"] => !who(last),
        _ => false,
    }
}

/// Whether something in `text` ends a clause for sure. A comma can be in one, and so can a bracket.
fn clause_ends(text: &str) -> bool {
    text.contains([';', ':', '–', '—', '…', '；', '：']) || text.split_whitespace().any(|w| w == "-")
}

/// Whether no other clause starts in `text`, as far as its words tell. Who one is about does ("agree
/// I"), but goes first in what a word went over: "always he is" → "he is always". So does "that" for a
/// `verb`: "where is that shop" → "where that shop is".
fn one_clause(text: &str, verb: bool) -> bool {
    let starts = |(i, w): (usize, &Word)| JOINING.contains(&w.plain.as_str()) && !(verb && i == 0 && w.plain == "that") || i > 0 && ABOUT.contains(&w.plain.as_str());
    !clause_ends(text) && !text.contains(['(', ')']) && !words(text, 0).iter().enumerate().any(starts)
}

/// Whether a little word can have gone over `text`: a word or two, or for a verb in what's `asked`, all
/// of that. Never over a comma or "and".
fn close(text: &str, verb: bool, asked: impl Fn() -> bool) -> bool {
    if text.contains([',', '，', '、']) {
        return false;
    }
    let all: Vec<String> = words(text, 0).into_iter().map(|w| w.plain).filter(|w| !sign(w)).collect();
    let most = if !verb { NEAR } else if asked() { ROW } else { 1 };
    // "what he is", but not "what he wants for dinner is".
    let alone = |w: &String| verb && (ABOUT.contains(&w.as_str()) || matches!(w.as_str(), "it" | "you"));
    all.len() <= most && !all.iter().any(|w| matches!(w.as_str(), "and" | "or") || all.len() > 1 && alone(w))
}

/// The words round `out[n]` that went from its mark to the one of `put[k]`, side by side in both.
fn in_a_row(out: &[Word], put: &[Word], n: usize, k: usize) -> Range<usize> {
    let one = |a: Option<&Word>, b: Option<&Word>, d: usize| a.zip(b).is_some_and(|(a, b)| {
        a.mark == out[n].mark && b.mark == put[k].mark && a.place.abs_diff(out[n].place) == d && b.place.abs_diff(put[k].place) == d && a.plain == b.plain
    });
    let before = (1..=n.min(k).min(ROW)).take_while(|&d| one(out.get(n - d), put.get(k - d), d)).count();
    let after = (1..=ROW).take_while(|&d| one(out.get(n + d), put.get(k + d), d)).count();
    n - before..n + after + 1
}

/// Whether a word goes on from the `stretch` before it, in both texts. "50€" → "€50" is still the one
/// amount, and the sign is that number's alone ("50€ 12" → "12 €50").
fn follows(out: &[Word], put: &[Word], stretch: &[(usize, usize)], (n, k): (usize, usize)) -> bool {
    let (last, went) = stretch.last().map(|&(n, k)| (&out[n], &put[k])).expect("one at least");
    let (w, to) = (&out[n], &put[k]);
    if last.mark != w.mark || went.mark != to.mark || last.place + 1 != w.place {
        return false;
    }
    let end = stretch.iter().map(|&(_, k)| put[k].place).max();
    let amount = |a: &Word, b: &Word| a.plain.starts_with(|c: char| c.is_numeric()) && sign(&b.plain);
    end.is_some_and(|end| end + 1 == to.place) || to.place + 1 == went.place && end == Some(went.place) && (amount(last, w) || amount(w, last))
}

/// Words that moved, as they stand in the draft: "to her". With an article that isn't there any more
/// ("at the night" → "at night"), as they stand in Iris's text.
fn quoted(from: &str, was: &[&Word], to: &str, is: &[&Word]) -> String {
    let edges = |all: &[&Word]| (all.iter().map(|w| w.at.start).min().unwrap_or(0), all.iter().map(|w| w.at.end).max().unwrap_or(0));
    // The article before them, when it went with them: "a lot".
    let article = |text: &str, all: &[&Word]| written(&text[..edges(all).0]).last().filter(|w| matches!(&w.1.to_lowercase()[..], "a" | "an" | "the")).map(|w| (w.0, w.1.to_lowercase()));
    let with = article(from, was).zip(article(to, is)).filter(|(a, b)| a.1 == b.1);
    let stands = |text: &str, all: &[&Word], article: Option<usize>| {
        let (start, end) = edges(all);
        let (start, end) = with_brackets(text, article.unwrap_or(start), end);
        (text[start..end].to_string(), written(&text[start..end]).len())
    };
    let ((was_said, n), (is_said, k)) = (stands(from, was, with.as_ref().map(|w| w.0.0)), stands(to, is, with.as_ref().map(|w| w.1.0)));
    let own = |w: &str| ["'s", "'S", "’s", "’S"].iter().find_map(|s| w.strip_suffix(s)).map(String::from);
    match (own(&was_said), own(&is_said)) {
        // Without whose it is, when that changed: "Sam's laptop" → "the laptop of Sam".
        (Some(word), None) => word,
        _ if n > k => is_said,
        _ => was_said,
    }
}

/// `start..end` with the bracket or quotation mark at its edge when its other half is inside.
fn with_brackets(text: &str, mut start: usize, mut end: usize) -> (usize, usize) {
    for (open, close) in [('(', ')'), ('[', ']'), ('“', '”'), ('"', '"')] {
        let inside = &text[start..end];
        let (o, c) = if open == close { let n = inside.matches(open).count(); (n % 2, 0) } else { (inside.matches(open).count(), inside.matches(close).count()) };
        if o > c && text[end..].starts_with(close) { end += close.len_utf8() } else if (c > o || open == close && o == 1) && text[..start].ends_with(open) { start -= open.len_utf8() }
    }
    (start, end)
}

/// The words a fix that moved some took out besides those, and the ones it put in, as written.
pub fn besides(c: &Change) -> (String, String) {
    let only = |text: &str, other: &str| {
        let mut there: HashMap<String, usize> = HashMap::new();
        written(other).iter().for_each(|w| *there.entry(plain(w.1)).or_default() += 1);
        let own = written(text).into_iter().filter(|w| match there.get_mut(&plain(w.1)) {
            Some(n) if *n > 0 => { *n -= 1; false }
            _ => true,
        });
        said(text, own)
    };
    (only(&c.from, &c.to), only(&c.to, &c.from))
}

/// What an amount is in. It can change sides on its own: "50€" → "€50".
fn sign(w: &str) -> bool {
    matches!(w, "$" | "€" | "£" | "₹" | "%")
}

/// Whether `g` always stands between two words, even with no space there: "yesterday(12th)".
fn parts_words(g: &str) -> bool {
    g.contains([';', '!', '?', '(', ')', '[', ']', '"', '“', '”', '—', '–', '，', '、', '；', '：', '！', '？', '。', '（', '）'])
}

/// The words of `text` as they're written, without the marks round them, and where each starts.
/// Chinese and Japanese by the letter, and what an amount is in on its own. "Sam,he" is two, "e-mail",
/// "a.m.", "1,000", "1 000" and "10:30" are one.
fn written(text: &str) -> Vec<(usize, &str)> {
    let mut out: Vec<(usize, &str)> = Vec::new();
    let sums: Vec<Range<usize>> = crate::model::numbers(text).into_iter().filter(|r| text[r.clone()].contains(' ')).collect();
    // From its first letter to its last so far.
    let mut word: Option<Range<usize>> = None;
    let whole = |word: &mut Option<Range<usize>>| word.take().map(|w| (w.start, &text[w])).filter(|w| w.1.contains(char::is_alphanumeric));
    for (i, g) in text.grapheme_indices(true) {
        // Most letters are plain ones, always part of a word: asked first, for a long answer's sake.
        let plain = matches!(g.as_bytes(), [b] if b.is_ascii_alphanumeric());
        if plain || sums.get(sums.partition_point(|r| r.end <= i)).is_some_and(|r| r.start <= i) {
            word = Some(word.map_or(i, |w| w.start)..i + g.len());
        } else if spaceless(g) || sign(g) {
            out.extend(whole(&mut word));
            out.push((i, g));
        } else if g.contains(char::is_whitespace) || parts_words(g) || matches!(g, "," | ":") && !(text[..i].ends_with(|c: char| c.is_numeric()) && text[i + g.len()..].starts_with(|c: char| c.is_numeric())) {
            out.extend(whole(&mut word));
        } else if g.contains(char::is_alphanumeric) || matches!(g, "#" | "@") {
            word = Some(word.map_or(i, |w| w.start)..i + g.len());
        }
    }
    out.extend(whole(&mut word));
    out
}

/// `w` (one of `written`) in small letters, without whose it is: "Sam's" is Sam. "it's" is "it is".
/// A number is how much it is: "1250" and "1,250" are the same word.
fn plain(w: &str) -> String {
    if w.starts_with(char::is_numeric) && crate::model::numbers(w).first().is_some_and(|r| r.len() == w.len()) {
        return amount(w);
    }
    let w = w.replace('’', "'").to_lowercase();
    match w.strip_suffix("'s") {
        Some(whose) if !reasons::little(whose) && whose != "let" => whose.into(),
        _ => w,
    }
}

/// Some of the `words` of `text`, with what's between them if that's only a hyphen or the like, and
/// a space if it's more.
fn said<'a>(text: &str, words: impl Iterator<Item = (usize, &'a str)>) -> String {
    let (mut out, mut end) = (String::new(), None);
    for (at, w) in words {
        if let Some(end) = end {
            let gap = &text[end..at];
            out.push_str(if gap.contains(|c: char| c.is_whitespace() || c.is_alphanumeric()) { " " } else { gap });
        }
        out.push_str(w);
        end = Some(at + w.len());
    }
    out
}

/// The words of `text`, for `mark`, without the articles: most words have one of their own ("in
/// the last week I went to office").
fn words(text: &str, mark: usize) -> Vec<Word> {
    written(text)
        .into_iter()
        .map(|(at, w)| (at..at + w.len(), plain(w)))
        .filter(|(_, w)| !matches!(w.as_str(), "a" | "an" | "the"))
        .enumerate()
        .map(|(place, (at, plain))| Word { mark, plain, place, at, part: None, stands: 0..0 })
        .collect()
}

/// Whether nearly every sentence has a word like it ("to", "is", "it's", "是"), so the same one in
/// two of them says nothing. Any one letter could be that in Chinese and Japanese.
fn little(plain: &str) -> bool {
    let start = plain.split('\'').next().unwrap_or_default();
    const OFTEN: [&str; 22] = [
        "up", "down", "out", "off", "back", "after", "before", "without", "against", "again", "also", "too", "just", "very", "really",
        "still", "only", "get", "go", "make", "please", "let",
    ];
    reasons::little(start) || OFTEN.contains(&start) || plain.ends_with("n't") || spaceless(plain)
}

/// What a mark takes out, with the spaces and line breaks round it.
fn taken_out(segments: &[Seg], mark: &Range<usize>) -> String {
    segments[mark.clone()].iter().filter(|s| matches!(s, Seg::Removed(_))).map(Seg::text).collect()
}

/// Whether something in `text` keeps the words on both sides of it apart: a comma, a line break.
fn parts(text: &str) -> bool {
    text.contains(|c: char| matches!(c, '\n' | '\r') || !c.is_alphanumeric() && !c.is_whitespace())
}

/// Whether the words a mark takes out stand right next to the same words, which stay: "go to to the
/// shop". Not with a comma or the like anywhere in them, where they're another part's ("I asked
/// you, you are").
fn twice(segments: &[Seg], mark: &Range<usize>) -> bool {
    let plain = |text: &str| -> Vec<(usize, usize, String)> {
        written(text).into_iter().map(|(at, w)| (at, at + w.len(), plain(w))).collect()
    };
    let gone = taken_out(segments, mark);
    let out = plain(&gone);
    let (Some(first), Some(last)) = (out.first(), out.last()) else { return false };
    let beside = |s: Option<&Seg>, before: bool| {
        let Some(Seg::Same(s)) = s else { return false };
        let mut near = plain(s);
        if near.len() < out.len() {
            return false;
        }
        let near = if before { near.split_off(near.len() - out.len()) } else { near.truncate(out.len()); near };
        let between = if before { [&s[near[near.len() - 1].1..], &gone[..first.0]] } else { [&gone[last.1..], &s[..near[0].0]] };
        let inside = |text: &str, all: &[(usize, usize, String)]| all.windows(2).any(|w| parts(&text[w[0].1..w[1].0]));
        near.iter().map(|w| &w.2).eq(out.iter().map(|w| &w.2)) && !between.into_iter().any(parts) && !inside(s, &near) && !inside(&gone, &out)
    };
    beside(mark.start.checked_sub(1).and_then(|i| segments.get(i)), true) || beside(segments.get(mark.end), false)
}

/// What a name comes after, so its full stop never ends the sentence. Not "St.": "on Main St. He".
const TITLES: &[&str] = &["mr", "mrs", "ms", "dr", "prof"];

/// Where the sentences of `text` end, or could. A full stop always could, but after "Mr.": "5 p.m. He".
fn sentence_ends(text: &str) -> Vec<usize> {
    let small = |text: &str| text.trim_start().starts_with(char::is_lowercase);
    // A line that starts with a capital, or an item of a list ("2.", "2)", "-"). Any other could be
    // the same sentence, broken by hand.
    let starts = |line: &str| {
        let line = line.trim_start_matches(['"', '“', '\'', '‘', '(', '[']);
        let first = line.split_whitespace().next().unwrap_or_default();
        line.starts_with(char::is_uppercase) || matches!(first, "-" | "–" | "*" | "•")
            || first.starts_with(|c: char| c.is_ascii_digit()) && first.ends_with(['.', ')', ':'])
    };
    let (mut ends, mut line) = (Vec::new(), 0);
    for (i, c) in text.char_indices() {
        if i < line {
            continue;
        }
        let (before, rest) = (&text[..i], &text[i + c.len_utf8()..]);
        let after = rest.trim_start_matches(['"', '”', '’', '\'', ')', ']', '»', '」', '』', '）']);
        let quoted = after.len() < rest.len();
        let ended = match c {
            // 「元気？」と: what was said ends, the sentence goes on.
            '。' | '！' | '？' | '।' => !quoted || after.is_empty() || after.starts_with(char::is_whitespace),
            '\n' | '\r' => {
                // All the line breaks and spaces in a row are read once. A blank line ends a sentence.
                line = text.len() - rest.trim_start().len();
                crate::model::breaks(&text[i..line]) > 1 || starts(&text[line..])
            }
            '!' | '?' | '…' | '.' => {
                let word = before.rsplit(|c: char| !c.is_alphanumeric()).next().unwrap_or_default().to_lowercase();
                (after.is_empty() || after.starts_with(char::is_whitespace)) && !(quoted && small(after)) && !(c == '.' && TITLES.contains(&word.as_str()))
            }
            _ => false,
        };
        if ended { ends.push(i) }
    }
    ends
}

#[cfg(test)]
mod tests {
    use crate::model::{Answer, Change, final_text};

    /// Everyday moves: undone in one go, or not at all.
    const MOVED: &[(&str, &str)] = &[
        ("I sent yesterday the quarterly sales report.", "I sent the quarterly sales report yesterday."), ("He speaks very well English.", "He speaks English very well."),
        ("I have never seen before this film.", "I have never seen this film before."), ("Do you know where is the nearest bus station?", "Do you know where the nearest bus station is?"),
        ("Can you tell me what time is it?", "Can you tell me what time it is?"), ("I don't know what should I do.", "I don't know what I should do."), ("I every day go to work.", "I go to work every day."),
        ("We will tomorrow discuss the budget.", "We will discuss the budget tomorrow."), ("She opened slowly the big wooden door.", "She slowly opened the big wooden door."),
        ("He gave to his old friend a very expensive watch.", "He gave a very expensive watch to his old friend."),
        ("What you are doing?", "What are you doing?"), ("Where you have been?", "Where have you been?"), ("How I can help?", "How can I help?"), ("I called already the manager.", "I already called the manager."),
        ("He is enough tall to reach it.", "He is tall enough to reach it."), ("It is a car red.", "It is a red car."), ("I saw a film interesting last night.", "I saw an interesting film last night."), ("Both they are happy.", "They are both happy."),
        ("We always are on time.", "We are always on time."), ("I met at the party my old boss from London.", "I met my old boss from London at the party."), ("Can you pick up me at five?", "Can you pick me up at five?"), ("Please turn off it.", "Please turn it off."),
        ("I look forward to next week seeing you.", "I look forward to seeing you next week."), ("Also I want to add a point.", "I also want to add a point."), ("Is ready the report?", "Is the report ready?"), ("I ask you what is your name.", "I ask you what your name is."),
        ("Could you tell me how much is the ticket?", "Could you tell me how much the ticket is?"), ("I wonder where are my keys.", "I wonder where my keys are."), ("I wonder where are my new car keys.", "I wonder where my new car keys are."),
        ("I don't know when will the next train arrive.", "I don't know when the next train will arrive."), ("Tell me what time is the next team meeting.", "Tell me what time the next team meeting is."),
        ("Please tell me when is the next team meeting.", "Please tell me when the next team meeting is."), ("I gave to her all of the old books.", "I gave all of the old books to her."), ("I sent to him the final version of the plan.", "I sent the final version of the plan to him."),
        ("他开会在北京。", "他在北京开会。"), ("Let's meet on 5 January.", "Let's meet on January 5."), ("I only yesterday saw the new office kitchen.", "I saw the new office kitchen only yesterday."),
        ("Never I have seen this.", "I have never seen this."), ("I like a lot this new song.", "I like this new song a lot."),
        ("I gave to the teacher the homework.", "I gave the homework to the teacher."), ("She explained to the class the problem.", "She explained the problem to the class."), ("I sent to my boss my report.", "I sent my report to my boss."),
        ("I saw on the table the keys.", "I saw the keys on the table."), ("They offered to our team our old office.", "They offered our old office to our team."), ("Can you show to the client the new design?", "Can you show the new design to the client?"),
        ("On Monday is the meeting.", "The meeting is on Monday."), ("In the box are the keys.", "The keys are in the box."), ("Under the tree sleeps the cat.", "The cat sleeps under the tree."),
        ("I gave to teacher the homework.", "I gave the homework to the teacher."), ("Please send to the whole team the final report.", "Please send the final report to the whole team."),
        ("I wonder where is that shop.", "I wonder where that shop is."), ("I wonder why was that train late.", "I wonder why that train was late."), ("I bought yesterday milk, bread and eggs.", "I bought milk, bread and eggs yesterday."),
        ("What your name is?", "What is your name?"), ("Where my keys are?", "Where are my keys?"), ("When the next train will arrive?", "When will the next train arrive?"), ("Where that shop is?", "Where is that shop?"),
        ("Do you know how long is the next flight?", "Do you know how long the next flight is?"), ("On Monday is the meeting", "The meeting is on Monday."),
    ];
    /// One little word too many and the same one missing, close together: two mistakes.
    const ONE_TOO_MANY: &[(&str, &str)] = &[
        ("go to to listen music", "go to listen to music"), ("I am agree that I late", "I agree that I am late"), ("she told to me that she listens music", "she told me that she listens to music"), ("he is works where she working", "he works where she is working"),
        ("we discussed about it and asked the price", "we discussed it and asked about the price"), ("they are agree but we not ready", "they agree but we are not ready"), ("I must to go because I want sleep", "I must go because I want to sleep"),
        ("let me to know if you want come", "let me know if you want to come"), ("it made me to cry so I need rest", "it made me cry so I need to rest"), ("she can to swim and wants dive", "she can swim and wants to dive"), ("we are go when they coming", "we go when they are coming"),
        ("he is runs and late", "he runs and is late"), ("she is can sing and tall", "she can sing and is tall"), ("he is lives here while she away", "he lives here while she is away"), ("I will to call then you need answer", "I will call then you need to answer"),
        ("we was lived in there and stayed Paris", "we lived there and stayed in Paris"), ("you should to rest as you have work", "you should rest as you have to work"), ("she is likes tea but he tired", "she likes tea but he is tired"), ("I can to help if he wants go", "I can help if he wants to go"),
        ("he did is happy because he here", "he is happy because he is here"), ("they do not to know what we want do", "they do not know what we want to do"), ("the man is who came late", "the man who came is late"),
        ("answer to me and listen her", "answer me and listen to her"), ("I need of help or a cup tea", "I need help or a cup of tea"), ("please enter in the room and stay it", "please enter the room and stay in it"),
        ("she said me it was late and gave a pen", "she said it was late and gave me a pen"), ("we are met him and we happy", "we met him and we are happy"), ("he not is here but does know", "he is here but does not know"),
        ("I discussed about it before we spoke money", "I discussed it before we spoke about money"), ("I am agree I wrong", "I agree I am wrong"), ("we to eat once they want go", "we eat once they want to go"),
        ("she is stays home unless he sick", "she stays home unless he is sick"), ("I can to go they want stay", "I can go they want to stay"), ("he is likes it we happy", "he likes it we are happy"),
        ("many of people want a cup tea", "many people want a cup of tea"), ("people who are work at night tired", "people who work at night are tired"), ("I know what is he does and Tom happy", "I know what he does and Tom is happy"),
        ("Tom happy - it is rains today", "Tom is happy - it rains today"), ("the bag it is new - is late now", "the bag is new - it is late now"), ("I need of help (one them left)", "I need help (one of them left)"),
        ("I know what is she needs for her trip ready", "I know what she needs for her trip is ready"),
        ("he is says it fine", "he says it is fine"), ("you are think you right", "you think you are right"), ("he is says Tom fine", "he says Tom is fine"), ("I know what is it costs at the shop fair", "I know what it costs at the shop is fair"),
        ("the PIN number changed because a large of calls came", "the PIN changed because a large number of calls came"), ("I wake at 6 am in the morning, and I eat breakfast every before work", "I wake at 6 am, and I eat breakfast every morning before work"),
        ("I said NO and NO", "I said no and no"), ("I was their and there car was gone", "I was there and their car was gone"), ("come hear to here the band", "come here to hear the band"), ("I took a deep breathe, breath slowly", "I took a deep breath, breathe slowly"),
        ("I tried to login and the log in failed", "I tried to log in and the login failed"), ("I must checkout, the check out is slow", "I must check out, the checkout is slow"),
        ("the PIN number changed\na large of calls came", "the PIN changed\na large number of calls came"), ("she is a woman doctor woman that the was kind", "she is a woman doctor that the woman was kind"),
        ("answer to me, listen her", "answer me, listen to her"),
        ("I reset my PIN number, a large of calls came", "I reset my PIN; a large number of calls came"), ("the PIN number changed; a large of calls came", "the PIN changed; a large number of calls came"),
        ("I know what is you need for the trip ready", "I know what you need for the trip is ready"), ("last time is the manager said the new report ready", "last time the manager said the new report is ready"),
        ("I run daily because the every day routine works", "I run every day because the daily routine works"), ("I run daily, and the every day walk helps", "I run every day, and the daily walk helps"),
        ("my boss he is works hard, and very kind", "my boss works hard, and he is very kind"), ("the train it is arrives at noon, and cold outside", "the train arrives at noon, and it is cold outside"),
        ("他可以会说英语\n我们现在进去", "他会说英语\n我们现在可以进去"),
        ("I know how he is plays on the big stage good", "I know how he plays on the big stage is good"), ("I like the daily; the every day one is bad", "I like the every day; the daily one is bad"),
    ];
    /// Everyday mistakes, each right or wrong on its own whatever stands beside it.
    const SLIPS: &[(&str, &str)] = &[
        ("your late", "you're late"), ("take you're bag", "take your bag"), ("its raining", "it's raining"), ("the dog wagged it's tail", "the dog wagged its tail"),
        ("their at home", "they're at home"), ("we met there parents", "we met their parents"), ("put it over their", "put it over there"), ("she is taller then me", "she is taller than me"),
        ("first we ate, than we left", "first we ate, then we left"), ("it was quiet good", "it was quite good"), ("the room was quite", "the room was quiet"), ("i took a deep breathe", "i took a deep breath"),
        ("please breath slowly", "please breathe slowly"), ("thanks for the advise", "thanks for the advice"), ("they advice us", "they advise us"), ("don't loose it", "don't lose it"), ("the screw is lose", "the screw is loose"),
        ("i made a walk", "i took a walk"), ("he did a decision", "he made a decision"), ("she took a mistake", "she made a mistake"), ("please say me the truth", "please tell me the truth"), ("as you tell, it works", "as you say, it works"),
        ("he told that it rained", "he said that it rained"), ("she said me a story", "she told me a story"), ("we do a party", "we have a party"), ("i have homework done", "i did homework"),
        ("listen music", "listen to music"), ("we discussed about it", "we discussed it"), ("i arrived to school", "i arrived at school"), ("she is good in math", "she is good at math"), ("he is works here", "he works here"),
        ("tom happy", "tom is happy"), ("we look forward meet you", "we look forward to meet you"), ("they told to us", "they told us"), ("i am agree", "i agree"), ("she not coming", "she is not coming"),
        ("he go home", "he goes home"), ("they goes out", "they go out"), ("i want went out", "i want to go out"), ("he has did it", "he has done it"), ("she done it", "she did it"), ("we was there", "we were there"), ("i were ill", "i was ill"),
        ("she have a car", "she has a car"), ("they has time", "they have time"), ("much people came", "many people came"), ("many water fell", "much water fell"), ("less cars passed", "fewer cars passed"),
        ("i gave it to he", "i gave it to him"), ("him is here", "he is here"), ("we depend of you", "we depend on you"), ("a cup on tea", "a cup of tea"), ("on the morning", "in the morning"), ("in monday", "on monday"),
        ("since two years", "for two years"), ("for last june", "since last june"), ("i recieve teh mail", "i receive the mail"), ("wich one", "which one"), ("a hour ago", "an hour ago"), ("an useful tool", "a useful tool"),
        ("i could of gone", "i could have gone"), ("it had an affect", "it had an effect"), ("i except that", "i accept that"), ("all accept sam", "all except sam"),
        ("i can't login", "i can't log in"), ("my log in expired", "my login expired"), ("i run everyday", "i run every day"), ("my every day routine", "my everyday routine"), ("my every day run", "my daily run"), ("i setup the desk", "i set up the desk"), ("the set up is done", "the setup is done"),
        ("i went their", "i went there"), ("there dog barked", "their dog barked"), ("i got hear", "i got here"), ("here me out", "hear me out"), ("we need to backup", "we need to back up"), ("the back up is safe", "the backup is safe"),
    ];

    /// The fixes in `from` → `to`, and what's pasted with each turned off on its own.
    fn undone(from: &str, to: &str) -> (Vec<Change>, Vec<String>) {
        let a = Answer::fix(from, to, None, false);
        let all = a.changes().to_vec();
        // What's said to have moved can be read in one of the texts.
        for m in all.iter().flat_map(|c| &c.moved) {
            assert!(from.contains(m.as_str()) || to.contains(m.as_str()), "{m:?} in {from:?} → {to:?}");
        }
        let texts = (0..all.len()).map(|i| {
            let off: Vec<bool> = (0..all.len()).map(|j| i == j).collect();
            final_text(from, to, &a.segments, &all, &off).into_owned()
        }).collect();
        (all, texts)
    }

    /// Found by a review: with one mark of a moved phrase undone, its words were lost or doubled.
    #[test]
    fn words_that_moved_are_undone_together() {
        for (from, to, moved) in [
            ("Please send to me $100.", "Please send $100 to me.", "$100"),
            ("I want to not go.", "I do not want to go.", "not"),
            ("I sent to her the file.", "I sent the file to her.", "to her"),
            ("Meet on 12 March.", "Meet on March 12.", "12"),
            ("Can you tell me what is the time?", "Can you tell me what the time is?", "is"),
            ("Why you are late?", "Why are you late?", "you"),
            ("do you know where is the key", "do you know where the key is", "is"),
            ("Always he is late", "He is always late", "Always"),
            ("I like very much this song.", "I like this song very much.", "very much"),
            ("We go from 12 March to 13 March.", "We go from March 12 to March 13.", "12, 13"),
            ("add black pepper and salt to it", "add salt and black pepper to it", "black pepper, salt"),
            ("the laptop of Sam is here", "Sam's laptop is here", "Sam"),
            ("我昨天去了商店", "昨天我去了商店", "我"),
        ] {
            let (all, texts) = undone(from, to);
            assert_eq!(all.len(), 1, "{from:?} → {to:?}: {all:?}");
            assert_eq!(all[0].moved.join(", "), moved, "{from:?} → {to:?}");
            assert_eq!(texts, [from], "all of it or none of it");
        }
        for (from, to) in MOVED {
            let (all, texts) = undone(from, to);
            assert_eq!((all.len(), texts), (1, vec![from.to_string()]), "{from:?} → {to:?}: {all:?}");
        }
    }

    #[test]
    fn other_fixes_beside_a_move_are_their_own() {
        let (all, texts) = undone("I yesterday go there and will went again", "I went there yesterday and will go again");
        assert_eq!(all.iter().map(|c| c.moved.join(", ")).collect::<Vec<_>>(), ["yesterday", ""]);
        assert_eq!(texts, ["I yesterday go there and will go again", "I went there yesterday and will went again"]);
        // A capital between two that changed places.
        let (all, texts) = undone("On Monday IS the meeting.", "The meeting is on Monday.");
        assert_eq!((all.len(), &texts[..]), (2, &["On Monday is the meeting.".to_string(), "The meeting IS on Monday.".into()][..]), "{all:?}");
        let (all, texts) = undone("THE big dog and the small cat.", "The small cat and the big dog.");
        assert_eq!((all.len(), &texts[..]), (2, &["THE small cat and the big dog.".to_string(), "The big dog and the small cat.".into()][..]), "{all:?}");
        // Between the two halves of a move, and after it.
        let (all, texts) = undone("i like very much this bigg song today adn left", "i like this big song very much today and left");
        assert_eq!(all.len(), 3, "{all:?}");
        assert_eq!(texts, ["i like very much this big song today and left", "i like this bigg song very much today and left", "i like this big song very much today adn left"]);
        // A mark that moves a word and fixes the one beside it goes with the move.
        let (all, texts) = undone("tell me what is teh time", "tell me what the time is");
        assert_eq!((all.len(), &texts[0][..]), (1, "tell me what is teh time"), "{all:?}");
    }

    /// Found by a review: with the space put in after the comma undone, and another fix not, the
    /// writer's own space before it was gone too.
    #[test]
    fn a_space_that_went_over_a_comma_comes_back() {
        for (from, to, off, count) in [
            ("i said ,hello", "I said, hello", "I said ,hello", 2),
            ("i said hello .bye", "I said hello. bye", "I said hello .bye", 2),
            ("i said hello .bye", "I said hello. Bye", "I said hello .bye", 2),
            ("i said hello( you know )", "I said hello (you know)", "I said hello( you know)", 2),
            ("i said \"no \",then left", "I said \"no\", then left", "I said \"no \",then left", 2),
            // Fixed at both ends: one fix, or one of them would take the space with it.
            ("i saw teh ,dog", "I saw the, dog", "I saw teh ,dog", 2),
        ] {
            let (all, texts) = undone(from, to);
            assert_eq!((all.len(), texts[count - 1].as_str()), (count, off), "{from:?} → {to:?}: {all:?}");
        }
        // Only taken out, or only put in: nothing to bring back with it.
        for (from, to, n) in [("i said , hello", "I said, hello", 1), ("i said,hello", "I said, hello", 2), ("i said ,", "I said,", 1)] {
            let (all, _) = undone(from, to);
            assert_eq!((all.len(), all.iter().all(|c| c.segs.len() == 1)), (n, true), "{from:?} → {to:?}: {all:?}");
        }
        // A review's own sentence, with a phrase that moved in it as well.
        let (all, texts) = undone("send to me $100 ,please adn thanks", "send $100 to me, please and thanks");
        assert_eq!((all.len(), texts[0].as_str()), (2, "send to me $100 ,please and thanks"), "{all:?}");
    }

    /// Whatever is undone, two words with a space between them both before and after keep one.
    #[test]
    fn words_never_run_into_each_other() {
        let mut rng = fastrand::Rng::with_seed(0x5_9ACE);
        let mut tried = 0;
        for _ in 0..3000 {
            let n = rng.usize(3..9);
            let words: Vec<String> = (0..n).map(|k| ["sam", "teh", "report", "adn", "blue", "i", "late"][rng.usize(0..7)].to_string() + &"x".repeat(k)).collect();
            let gaps: Vec<(&str, &str)> = (1..n).map(|_| [(" ", " "), (" ,", ", "), (" .", ". "), (", ", ", "), ("( ", " ("), (" \",", "\", ")][rng.usize(0..6)]).collect();
            let (mut from, mut to) = (words[0].clone(), words[0].replace("teh", "the"));
            for (w, (a, b)) in words[1..].iter().zip(&gaps) {
                let fixed = w.replace("teh", "the").replace("adn", "and");
                let fixed = if rng.bool() { fixed } else { fixed[..1].to_uppercase() + &fixed[1..] };
                (from, to) = (from + a + w, to + b + &fixed);
            }
            let a = Answer::fix(&from, &to, None, false);
            let all = a.changes().to_vec();
            for _ in 0..4 {
                let off: Vec<bool> = all.iter().map(|_| rng.bool()).collect();
                let text = final_text(&from, &to, &a.segments, &all, &off);
                let run_on = text.split_whitespace().find(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).contains(|c: char| !c.is_alphanumeric()));
                assert_eq!(run_on, None, "{text:?}\n{from:?}\n{to:?}\n{off:?}\n{all:?}");
                tried += 1;
            }
        }
        assert!(tried > 9000, "{tried}");
    }

    /// The same word goes in one place and comes in another, but nothing moved.
    #[test]
    fn two_mistakes_that_share_a_word_stay_two() {
        for (from, to) in [
            ("your late, is this you're bag", "you're late, is this your bag"),
            ("he is taller then me and than he left", "he is taller than me and then he left"),
            ("i go there and want to went again", "i went there and want to go again"),
            ("She is works here. He happy.", "She works here. He is happy."),
            ("she is works here\nHe happy", "she works here\nHe is happy"),
            ("in the last week I went to office", "in last week I went to the office"),
            ("go to to the shop and listen music", "go to the shop and listen to music"),
            ("him went and he saw he", "he went and he saw him"),
            ("I am good in math and arrive Paris today", "I am good at math and arrive in Paris today"),
            ("\"She is works here.\" He happy.", "\"She works here.\" He is happy."),
            ("she is works here\r\nHe happy", "she works here\r\nHe is happy"),
            ("she is works here\n\nhe happy", "she works here\n\nhe is happy"),
            ("1. she is works here\n2. he happy", "1. she works here\n2. he is happy"),
            // After what could be the end of one, or could be a short form.
            ("Please send to me report.pdf. I look forward hearing from you.", "Please send me report.pdf. I look forward to hearing from you."),
            ("She is works until 5 p.m. He happy to cover.", "She works until 5 p.m. He is happy to cover."),
            ("He told to me the answer was no. I need check again.", "He told me the answer was no. I need to check again."),
            ("We discussed about pricing, taxes, etc. Tell me more the timeline.", "We discussed pricing, taxes, etc. Tell me more about the timeline."),
            // A blank line that changed along with the word before it.
            ("Please reply to\n\ni look forward hearing from you.", "Please reply\n\nI look forward to hearing from you."),
            ("Things we discussed about\n\nwe need to talk the budget.", "Things we discussed\n\nWe need to talk about the budget."),
            ("She works here is, Tom happy.", "She works here. Tom is happy."),
            // Each put right, with no more than a comma or a full stop between them.
            ("Take a deep breathe. Breath slowly now.", "Take a deep breath. Breathe slowly now."),
            ("Thanks for the advise. Advice me on this.", "Thanks for the advice. Advise me on this."),
            ("It was quiet good. Quite down, please!", "It was quite good. Quiet down, please!"),
            ("He's taller then me, than he left.", "He's taller than me, then he left."),
            ("Take you're bag, your late.", "Take your bag, you're late."),
            ("Check it's cover; its torn.", "Check its cover; it's torn."),
            // One word or two, each written as the other should be.
            ("I can't login. My log in expired.", "I can't log in. My login expired."),
            ("I run everyday. It is my every day routine.", "I run every day. It is my everyday routine."),
            ("I run daily. It is my every day routine.", "I run every day. It is my daily routine."),
            // Two little words say no more than one in another sentence.
            ("I told to her yes. We then listened yesterday.", "I told yes. We then listened to her yesterday."),
            // Each swapped where it stands, in one phrase or in another sentence.
            ("Your forgetting you're keys.", "You're forgetting your keys."),
            ("Its wagging it's tail.", "It's wagging its tail."),
            ("We arrived their after there meeting.", "We arrived there after their meeting."),
            ("I made a walk in the park. Later, he did a decision quickly.", "I took a walk in the park. Later, he made a decision quickly."),
            ("Please say me the truth. As you always tell, it works.", "Please tell me the truth. As you always say, it works."),
            ("She is works on Main St. He happy.", "She works on Main St. He is happy."),
            // A real answer: "think so" and a sentence that ran on.
            ("I don't think so it will rain, let's keep the picnic.", "I don't think it will rain, so let's keep the picnic."),
            // The mark puts the end of the sentence in, and the word after it.
            ("She is works here, he happy?", "She works here. Is he happy?"),
            ("They was in math and arrive Paris today.", "They were at math and arrive in Paris today."),
        ] {
            let (all, _) = undone(from, to);
            assert_eq!(all.len(), 2, "{from:?} → {to:?}: {all:?}");
            assert!(all.iter().all(|c| c.moved.is_empty()), "{all:?}");
        }
        for (from, to) in ONE_TOO_MANY {
            assert!(undone(from, to).0.iter().all(|c| c.segs.len() == 1), "{from:?} → {to:?}");
        }
    }

    /// A sentence broken by hand goes on, "Mr." doesn't end one, and a phrase is the same one wherever
    /// it went.
    #[test]
    fn a_move_is_found_across_lines_and_sentences() {
        for (from, to) in [
            ("I sent to her Mr. Smith.", "I sent Mr. Smith to her."),
            ("I gave to him\n$100 yesterday", "I gave\n$100 to him yesterday"),
            // "dr" is in the mark itself, its full stop after it.
            ("I sent to her dr. Smith.", "I sent Dr. Smith to her."),
            // The end of a sentence goes where the word was: it was in the one before.
            ("I met on Monday Sam he was happy", "I met Sam on Monday. He was happy"),
        ] {
            let (all, texts) = undone(from, to);
            assert_eq!((all.len(), texts), (1, vec![from.to_string()]), "{from:?} → {to:?}: {all:?}");
        }
    }

    /// Found by reviews, each with a word lost or doubled when one of its two marks was undone alone.
    #[test]
    fn a_move_among_other_changes_is_one() {
        for (from, to) in [
            // Iris puts something else where a word was, beside its twin.
            ("I met on Monday Sam Sam told me.", "I met Sam on Monday. Sam told me."),
            ("I met on Monday Sam Sam told me.", "I met Sam on Monday Sam told me."),
            ("I asked you you are ready?", "I asked you, are you ready?"),
            ("Please explain group group rules.", "Please explain the group rules to the group."),
            ("I paid $100 $100 for lunch and owed.", "I paid $100 for lunch and owed $100."),
            // The end of a sentence, put in right where the word was.
            ("I met on Monday, Sam he was happy", "I met Sam on Monday. He was happy"),
            ("I finished work on Monday, I met Sam", "I finished work. I met Sam on Monday"),
            // A whole sentence, with a word put right on the way.
            ("I saw teh cat yesterday. Call me tomorrow morning very soon please. Bye.", "Call me tomorrow morning very soon please. I saw the cat yesterday. Bye."),
            // The sign changes sides.
            ("I paid 100$ yesterday.", "I paid $100 yesterday."),
            ("Please send to me 100$.", "Please send $100 to me."),
            // No space after the comma.
            ("I met on Monday Sam,he was happy.", "I met Sam on Monday. He was happy."),
            ("I sent yesterday(Monday) the quarterly sales report.", "I sent the quarterly sales report yesterday (Monday)."),
            ("He speaks very fluently and clearly French,Spanish.", "He speaks French, Spanish very fluently and clearly."),
            ("I sent yesterday(12th) the quarterly sales report.", "I sent the quarterly sales report yesterday (12th)."),
            ("I met yesterday,teh new project manager.", "I met the new project manager yesterday."),
            // Two that meet at a full stop: the mark over it is half of each.
            ("I sent yesterday the quarterly sales report. Both they are happy.", "I sent the quarterly sales report yesterday. They are both happy."),
            // Two phrases that changed places, whatever is round them.
            ("Pick “dark red” or “blue”.", "Pick “blue” or “dark red”."),
            ("Add black pepper and sea salt.", "Add sea salt and black pepper."),
        ] {
            let (all, texts) = undone(from, to);
            assert_eq!((all.len(), texts), (1, vec![from.to_string()]), "{from:?} → {to:?}: {all:?}");
        }
    }

    /// Found by a review: marks next to a move were tied to it across the end of a sentence.
    #[test]
    fn a_move_says_nothing_of_the_sentence_next_to_it() {
        for (from, to, moved) in [
            ("A couple days ago, we met. The laptop of Sam was on the desk.", "A couple of days ago, we met. Sam's laptop was on the desk.", "Sam"),
            ("I want to not bother you. Yesterday I do called him.", "I do not want to bother you. Yesterday I called him.", "not"),
            ("Please reply to, I sent Sam the report.", "Please reply. I sent the report to Sam.", "Sam"),
        ] {
            let (all, _) = undone(from, to);
            assert_eq!(all.iter().map(|c| c.moved.join("|")).filter(|m| !m.is_empty()).collect::<Vec<_>>(), [moved], "{from:?}: {all:?}");
            assert_eq!(all.len(), 2, "{from:?}: {all:?}");
        }
        // A line break Iris put in isn't a space that went over the full stop.
        assert!(undone("1. First iteme .2. Second item", "1. First item.\n2. Second item").0.iter().all(|c| c.segs.len() == 1));
    }

    /// Found by a review of a version that guessed which words had moved and changed in one go: it
    /// tied everyday fixes that had nothing to do with each other, and said a word had moved that
    /// was gone.
    #[test]
    fn a_word_that_changed_is_not_guessed_at() {
        for (from, to) in [
            ("Why left Sam early?", "Why did Sam leave early?"),
            ("Please keep up-to-date the spreadsheet.", "Please keep the spreadsheet up to date."),
            ("He repeated the same point again. In the final, we played with France.", "He repeated the same point. In the final, we played against France."),
            ("It was really really good. By noon we were almost done.", "It was really good. By noon we were nearly done."),
            ("You don't need to make homework tonight. Still, he has did progress.", "You don't need to do homework tonight. Still, he has made progress."),
            ("Please say me the truth. As you told yesterday, it works.", "Please tell me the truth. As you said yesterday, it works."),
            ("I woke at seven and returned back home.", "I woke up at seven and returned home."),
            ("Please reply back soon, and don't do a mistake.", "Please reply soon, and don't make a mistake."),
            ("I looked after my keys, and he left with saying goodbye.", "I looked for my keys, and he left without saying goodbye."),
            ("I will followup tomorrow, and please revert back.", "I will follow up tomorrow, and please revert."),
            ("I know it's value, and saw on the desk.", "I know its value, and saw it on the desk."),
            ("Tell me who's bag this is, and came first.", "Tell me whose bag this is, and who came first."),
            ("I took 1 apple. Later, he won first place.", "I took one apple. Later, he won 1st place."),
            ("The shop opens at 9 a.m. today. Another branch closes at 5pm sharp.", "The shop opens at 9 am today. Another branch closes at 5 p.m. sharp."),
            ("Meet me at 5 p.m. today. Ask Smith about the file.", "Meet me at 5 pm today. Ask Mr. Smith about the file."),
            ("In the 1990's, people dressed differently. In the 1980s, music changed.", "In the 1990s, people dressed differently. In the 1980's, music changed."),
            ("I wo to work, and Sam join us.", "I go to work, and Sam will join us."),
            ("He returned back home. Please come at five.", "He returned home. Please come back at five."),
            ("Send me an e-mail. Our ecommerce shop is open.", "Send me an email. Our e-commerce shop is open."),
        ] {
            let (all, _) = undone(from, to);
            assert!(all.len() > 1 && all.iter().all(|c| c.segs.len() == 1 && c.moved.is_empty()), "{from:?} → {to:?}: {all:?}");
        }
    }

    /// Found by a review: a moved word that landed by its twin across a comma or a full stop was
    /// taken for a word written twice, and one beside another fix for a part of that.
    #[test]
    fn a_move_beside_its_twin_or_another_fix_is_one() {
        for (from, to) in [
            ("I met on Monday Sam. Sam told me.", "I met Sam on Monday. Sam told me."),
            ("I met on Monday Sam. Sam's sister came.", "I met Sam on Monday. Sam's sister came."),
            ("I asked you, you are ready?", "I asked you, are you ready?"),
            ("I met on Monday Sam \nSam told me.", "I met Sam on Monday\nSam told me."),
            ("Please explain group the group rules.", "Please explain the group rules to the group."),
            ("Do you know what is on English this word?", "Do you know what in English this word is?"),
            ("我跟小李明天在去公司开会", "我明天跟小李再去公司开会"),
        ] {
            let (all, texts) = undone(from, to);
            assert_eq!((all.len(), texts), (1, vec![from.to_string()]), "{from:?} → {to:?}: {all:?}");
        }
        // A word put right where it stands isn't one that went.
        for (from, to, n) in [
            ("no i cant join the call, its my birthday", "no, I can't join the call because it's my birthday", 2),
            ("no, we cant give a discount, that is all finance has", "no, we cannot give a discount, as that is all the money finance has", 3),
        ] {
            assert_eq!(undone(from, to).0.len(), n, "{from:?}");
        }
        assert_eq!(undone("我跟小李明天在去公司开会", "我明天跟小李再去公司开会").0[0].moved, ["明天"], "said without a space");
    }

    /// What it leaves as two fixes, as each could be: nothing here is a bug.
    #[test]
    fn left_as_two_on_purpose() {
        for (from, to) in [
            // Two words that changed places could each be put right where it stands.
            ("add pepper and salt to it", "add salt and pepper to it"),
            ("Never lend or borrow money.", "Never borrow or lend money."),
            // A word of its own, to another clause.
            ("I told yesterday him that we won.", "I told him that we won yesterday."),
            // A little word that went to another line, or far.
            ("can you tell me what is\nthe time", "can you tell me what\nthe time is"),
            ("I asked you\n  you are ready?", "I asked you\nare you ready?"),
            ("he asked \"are you ok?\" twice me", "he asked me \"are you ok?\" twice"),
            ("Do you know where is the very first big old stone railway bridge in London?", "Do you know where the very first big old stone railway bridge in London is?"),
            ("I wonder where are Sam and Max.", "I wonder where Sam and Max are."),
            // One that could have gone to two places.
            ("I saw Sam at work and at home.", "I saw at work Sam and at home Sam."),
            // Replaced where it stood, and there in another place.
            ("在昨天去了北京他开会", "他昨天去了北京开会"),
            ("Tell me please when you arrive.", "Please tell me when you arrive."),
            // Whole sentences.
            ("Call me tomorrow please. I am at home. Bye.", "I am at home. Call me tomorrow please. Bye."),
            ("Where are you? I am here.", "I am here. Where are you?"),
            // On its own in another sentence.
            ("See you Friday. I am busy.", "See you. I am busy Friday."),
        ] {
            let (all, _) = undone(from, to);
            assert!(all.len() > 1 && all.iter().all(|c| c.moved.is_empty()), "{from:?} → {to:?}: {all:?}");
        }
    }

    /// A number written another way where it went to is still that number: undone at one end only, the
    /// amount was gone ("send to Sam today"), or there twice.
    #[test]
    fn an_amount_goes_with_where_it_went() {
        for (from, to, n, moved) in [
            ("please send to Sam 1000 today", "Please send 1,000 to Sam today.", 3, "1000"),
            ("it costs 1000 USD now", "It costs USD 1,000 now.", 3, "1000"),
            ("please send to Sam 1250.5 today", "Please send 1,250.50 to Sam today.", 3, "1250.5"),
            ("please send to Sam 1000 (2500 for Jo) today", "Please send 1,000 to Sam (2500 for Jo) today.", 3, "1000"),
            // Its sign went over it twice, once each way.
            ("Prices: 100$, $100, 100$.", "Prices: $100, $100, $100.", 2, "100"),
        ] {
            let (all, _) = undone(from, to);
            assert_eq!(all.len(), n, "{from:?}: {all:?}");
            assert!(all.iter().any(|c| c.segs.len() > 1 && c.moved.iter().any(|m| m.contains(moved))), "{from:?}: {all:?}");
        }
        // As much as was written, not the same figures; and never two amounts that aren't the same one.
        for (from, to, alone) in [
            ("please send to Sam and Jo 12.5 for lunch. please send to Max and Ben 1,250 for the hotel.", "Please send 12.50 to Sam and Jo for lunch. Please send 1,250.00 to Max and Ben for the hotel.",
                ["12.50 to Sam and Jo for lunch. please send to Max and Ben 1,250 for the hotel.", "please send to Sam and Jo 12.5 for lunch. Please send 1,250.00 to Max and Ben for the hotel."]),
            ("we only need 2 people for the booth. later we can meet at two pm or so.", "We only need two people for the booth. Later we can meet at 2:00 pm or so.",
                ["need two people for the booth. later we can meet at two pm", "need 2 people for the booth. Later we can meet at 2:00 pm"]),
            // A mistake put right before the swap, and one after it.
            ("we bought 2000 bags, and added black pepper and salt to it", "We bought 2,000 bags, and added salt and black pepper to it",
                ["bought 2000 bags, and added salt and black pepper", "bought 2,000 bags, and added black pepper and salt"]),
            ("in kitchen, add black pepper and salt to it", "In the kitchen, add salt and black pepper to it", ["in kitchen, add salt and black pepper", "In the kitchen, add black pepper and salt"]),
            ("add black pepper and salt to 2000 bags", "Add salt and black pepper to 2,000 bags", ["black pepper and salt to 2,000 bags", "salt and black pepper to 2000 bags"]),
            ("i have 1 question about the list. see item one in it", "I have one question about the list. See item 1 in it", ["one question about the list. see item one in it", "1 question about the list. See item 1 in it"]),
        ] {
            let a = Answer::fix(from, to, None, false);
            let all = a.changes();
            for want in alone {
                assert!((0..1_u32 << all.len()).any(|turn| {
                    let off: Vec<bool> = (0..all.len()).map(|i| turn >> i & 1 == 1).collect();
                    final_text(from, to, &a.segments, all, &off).contains(want)
                }), "{want:?} can't be had: {all:?}");
            }
        }
        // What went over an amount goes back with it, however Iris wrote the amount.
        for (from, to, wants) in [
            ("please send to Sam 1250 EUR today", "Please send EUR 1,250 to Sam today.", &["Please send to Sam 1250 EUR today."][..]),
            ("please send to Sam 1 250,50 EUR today", "Please send EUR 1,250.50 to Sam today.", &["Please send to Sam 1 250,50 EUR today."]),
            ("send to Sam 2 500 EUR before friday", "Send EUR 2,500 to Sam before Friday.", &["send to Sam 2 500 EUR before Friday."]),
            ("transfer to Sam 2 500 EUR before friday , not 2 000", "Transfer EUR 2,500 to Sam before Friday, not 2,000.", &["transfer to Sam 2 500 EUR before friday , not 2,000."]),
            ("send to Sam 2500 EUR before friday, not 2000", "Send EUR 2,500 to Sam before Friday, not 2,000.", &["Send to Sam 2500 EUR before Friday, not 2,000."]),
            ("we invited 300 guests. lets meet with Sam 3 at the cafe.", "We invited three hundred guests. Let's meet 3:00 with Sam at the cafe.",
                &["We invited 300 guests. Let's meet 3:00 with Sam at the cafe.", "We invited three hundred guests. Let's meet with Sam 3 at the cafe."]),
            ("we received 1250 EUR on May 5 but 3400 EUR is still open", "We received EUR 1250 on May 5, but EUR 3400 is still open.",
                &["We received 1250 EUR on May 5, but EUR 3400 is still open.", "We received EUR 1250 on May 5, but 3400 EUR is still open."]),
            ("we received 1 250,00 EUR on May 5 but 3 400,75 EUR is still open", "We received EUR 1 250,00 on May 5, but EUR 3 400,75 is still open.",
                &["We received 1 250,00 EUR on May 5, but EUR 3 400,75 is still open.", "We received EUR 1 250,00 on May 5, but 3 400,75 EUR is still open."]),
        ] {
            let a = Answer::fix(from, to, None, false);
            let all = a.changes();
            let alone: Vec<String> = (0..all.len()).map(|i| final_text(from, to, &a.segments, all, &(0..all.len()).map(|k| k == i).collect::<Vec<_>>()).into_owned()).collect();
            for want in wants {
                assert!(alone.iter().any(|t| t == want), "{want:?} can't be had by undoing one: {alone:#?}");
            }
            for t in &alone {
                assert_eq!((t.matches("EUR").count(), t.matches("Sam").count()), (from.matches("EUR").count(), from.matches("Sam").count()), "{t:?}");
            }
        }
        // Part of a name, or a place in a row.
        for (from, to) in [("see draft2 , its for Sam", "See it, draft 2, for Sam"), ("I took 1 apple. Later, he won first place.", "I took one apple. Later, he won 1st place.")] {
            assert!(undone(from, to).0.iter().all(|c| !c.moved.iter().any(|m| m.contains(['1', '2']))), "{from:?}");
        }
    }

    /// The words of each mark on the paper, before any are made one.
    fn marks(from: &str, to: &str) -> Vec<String> {
        let segments = Answer::fix(from, to, None, false).segments;
        let read = |s: &crate::model::Seg| if let crate::model::Seg::Added(w) = s { format!("+{} ", w.trim()) } else { format!("-{} ", s.text().trim()) };
        crate::model::change_spans(&segments).map(|(r, _)| segments[r].iter().map(read).collect()).collect()
    }

    /// Whether both can be had alone: `texts` with only the first of two mistakes fixed, and only the
    /// second.
    fn each_alone(from: &str, to: &str, texts: [&str; 2]) -> bool {
        let a = Answer::fix(from, to, None, false);
        let all = a.changes();
        let can = |want: &str| (0..1_u32 << all.len()).any(|turn| {
            let off: Vec<bool> = (0..all.len()).map(|i| turn >> i & 1 == 1).collect();
            final_text(from, to, &a.segments, all, &off) == want
        });
        texts.into_iter().all(can)
    }

    /// Any two mistakes that have nothing to do with each other can be fixed one without the other,
    /// whatever words they share.
    #[test]
    fn two_mistakes_are_never_one_fix() {
        let tied = |from: &str, to: &str| Answer::fix(from, to, None, false).changes().iter().filter(|c| c.segs.len() > 1).count();
        let mut tried = 0;
        for (i, (a, fixed_a)) in SLIPS.iter().enumerate() {
            for (b, fixed_b) in SLIPS.iter().skip(i % 2).step_by(2) {
                if a == b { continue }
                for join in [" and ", ", ", ". ", " because ", " - ", " to "] {
                    let text = |a: &str, b: &str| format!("{a}{join}{b}.");
                    let (from, to) = (text(a, b), text(fixed_a, fixed_b));
                    assert!(each_alone(&from, &to, [&text(fixed_a, b), &text(a, fixed_b)]), "{from:?} → {to:?}: {:?}", undone(&from, &to).0);
                    tried += 1;
                }
                // Neighbouring lines can be one mark, whatever moved.
                assert_eq!(tied(&format!("{a}\n{b}"), &format!("{fixed_a}\n{fixed_b}")), 0, "{a:?} {b:?}");
            }
        }
        // Every two swaps Iris has a reason for that share a word.
        let swaps = crate::reasons::swaps();
        for (x, y) in &swaps {
            for (u, v) in swaps.iter().filter(|(u, v)| x == v || y == u) {
                for join in [" forgetting ", " and ", " to ", ", ", " or ", ". Now ", ", but "] {
                    if [x, y, u, v].iter().any(|w| **w == join.trim()) { continue }
                    let text = |a: &str, b: &str| format!("We saw {a}{join}{b} here.");
                    let (from, to) = (text(x, u), text(y, v));
                    assert!(each_alone(&from, &to, [&text(y, u), &text(x, v)]), "{from:?} → {to:?}: {:?}", undone(&from, &to).0);
                    tried += 1;
                }
            }
        }
        assert!(tried > 9000, "{tried}");
    }

    /// Words that moved, with mistakes round them and other sentences: each move goes back in one go to
    /// exactly what was written, and so does each mistake, whatever else is undone.
    #[test]
    fn a_move_goes_back_as_it_was() {
        let own = ["sam", "report", "yesterday", "kitchen", "blue", "garden", "river", "money", "quickly", "monday", "window", "coffee", "seven", "train", "letter", "music", "priya", "12", "$100", "doctor", "lemon", "paper", "bridge", "winter", "orange", "sister", "ticket", "yellow", "summer", "basket"];
        let little = ["to", "up", "you", "in", "not", "we", "at", "of"];
        let typos = [("recieve", "receive"), ("bigg", "big"), ("tommorow", "tomorrow"), ("freind", "friend"), ("adress", "address"), ("beleive", "believe")];
        let mut rng = fastrand::Rng::with_seed(0x4D0_7ED);
        let (mut tried, mut moves) = (0, 0);
        for _ in 0..4000 {
            let (mut words, mut slips) = (own.to_vec(), typos.to_vec());
            rng.shuffle(&mut words);
            rng.shuffle(&mut slips);
            // Each sentence as it was, and with its words moved. A mistake is written as its number.
            let mut sentences: Vec<[Vec<String>; 2]> = Vec::new();
            let mut used = 0;
            for _ in 0..rng.usize(1..4) {
                let mut was: Vec<String> = words.split_off(words.len() - rng.usize(7..10)).into_iter().map(String::from).collect();
                let (n, over) = match rng.usize(0..3) { 0 => (1, rng.usize(1..6)), 1 => (rng.usize(2..4), rng.usize(1..5)), _ => (1, rng.usize(1..5)) };
                let at = rng.usize(0..=was.len() - n - over);
                if n == 1 && rng.bool() && over <= 2 { was[at] = little[rng.usize(0..little.len())].into() }
                let mut is = was.clone();
                let stretch: Vec<String> = is.drain(at..at + n).collect();
                is.splice(at + over..at + over, stretch);
                let (mut was, mut is) = if rng.bool() { (was, is) } else { (is, was) };
                // Out of the way of what moved: next to it, the two would be one mark.
                if used < slips.len() && rng.bool() {
                    if at >= 2 && rng.bool() { [&mut was, &mut is].into_iter().for_each(|s| s.insert(0, format!("#{used}"))) } else { [&mut was, &mut is].into_iter().for_each(|s| { s.push("stays".into()); s.push(format!("#{used}")) }) }
                    used += 1;
                }
                sentences.push([was, is]);
            }
            let write = |moved: &[bool], fixed: &[bool]| sentences.iter().zip(moved).map(|(s, moved)| {
                let words = s[*moved as usize].iter().map(|w| w.strip_prefix('#').map_or(w.as_str(), |n| { let n: usize = n.parse().unwrap(); if fixed[n] { slips[n].1 } else { slips[n].0 } }));
                words.collect::<Vec<_>>().join(" ") + "."
            }).collect::<Vec<_>>().join(" ");
            let (all_moved, all_fixed) = (vec![true; sentences.len()], vec![true; used]);
            let (from, to) = (write(&vec![false; sentences.len()], &vec![false; used]), write(&all_moved, &all_fixed));
            let (all, texts) = undone(&from, &to);
            // Two that meet at a full stop can share the mark over it, and one mark goes back whole.
            let apart = from.split_inclusive(". ").zip(to.split_inclusive(". ")).flat_map(|(a, b)| marks(a.trim(), b.trim())).collect::<Vec<_>>();
            if marks(&from, &to) != apart { continue }
            assert_eq!(all.len(), sentences.len() + used, "{from:?}\n{to:?}\n{all:?}");
            // Which of them each fix is.
            let less = |n: usize| {
                let (mut moved, mut fixed) = (all_moved.clone(), all_fixed.clone());
                if n < moved.len() { moved[n] = false } else { fixed[n - moved.len()] = false }
                write(&moved, &fixed)
            };
            let is: Vec<usize> = texts.iter().map(|t| (0..all.len()).find(|&n| less(n) == *t).unwrap_or_else(|| panic!("{t:?}\n{from:?}\n{to:?}\n{all:?}"))).collect();
            let a = Answer::fix(&from, &to, None, false);
            for _ in 0..4 {
                let off: Vec<bool> = all.iter().map(|_| rng.bool()).collect();
                let (mut moved, mut fixed) = (all_moved.clone(), all_fixed.clone());
                for (&n, _) in is.iter().zip(&off).filter(|(_, off)| **off) {
                    if n < moved.len() { moved[n] = false } else { fixed[n - moved.len()] = false }
                }
                assert_eq!(final_text(&from, &to, &a.segments, &all, &off), write(&moved, &fixed), "{from:?}\n{to:?}\n{all:?}");
                tried += 1;
            }
            moves += all.iter().filter(|c| c.segs.len() > 1).count();
        }
        assert!(tried > 10_000 && moves > 6000, "{tried} {moves}");
    }

    /// Another sentence changes nothing in the one before it, or after.
    #[test]
    fn a_sentence_keeps_its_fixes_beside_any_other() {
        let of = |from: &str, to: &str| undone(from, to).0.into_iter().map(|c| (c.from, c.to, c.moved)).collect::<Vec<_>>();
        let whole = |s: &str| if s.ends_with(['.', '?', '!', '。']) { s.to_string() } else { format!("{s}.") };
        let all: Vec<(String, String)> = MOVED.iter().chain(ONE_TOO_MANY).chain(SLIPS).map(|(from, to)| (whole(from), whole(to))).collect();
        let alone: Vec<_> = all.iter().map(|(from, to)| of(from, to)).collect();
        let mut tried = 0;
        for (i, (a, fixed_a)) in all.iter().enumerate() {
            for (k, (b, fixed_b)) in all.iter().enumerate() {
                if i == k { continue }
                let (from, to) = (format!("{a} {b}"), format!("{fixed_a} {fixed_b}"));
                // The end of one and the start of the other can be one mark.
                if marks(&from, &to) != [marks(a, fixed_a), marks(b, fixed_b)].concat() { continue }
                assert_eq!(of(&from, &to), [&alone[i][..], &alone[k][..]].concat(), "{a:?} {b:?}");
                tried += 1;
            }
        }
        assert!(tried > 15_000, "{tried}");
    }

    /// How long this thread has worked, in seconds. By the clock on the wall the same code took twice as
    /// long on a busy Mac, only from waiting its turn.
    #[cfg(target_os = "macos")]
    fn worked() -> f64 {
        unsafe extern "C" {
            fn clock_gettime_nsec_np(clock: u32) -> u64;
        }
        const THREAD_CPU: u32 = 16;
        unsafe { clock_gettime_nsec_np(THREAD_CPU) as f64 / 1e9 }
    }
    #[cfg(not(target_os = "macos"))]
    fn worked() -> f64 {
        static START: std::sync::LazyLock<std::time::Instant> = std::sync::LazyLock::new(std::time::Instant::now);
        START.elapsed().as_secs_f64()
    }

    /// Found by reviews: texts that stopped the panel for a second or more. Each is worked out from
    /// the start, as when an answer comes in.
    #[test]
    fn a_long_answer_is_read_quickly() {
        let word = |k: usize, tail: &str| format!("{}{}{}{tail}", (b'a' + (k % 26) as u8) as char, (b'a' + (k / 26 % 26) as u8) as char, (b'a' + (k / 676) as u8) as char);
        // A paragraph all written over: every word that went was held against every word that came.
        let over = |small: &str, tail: &str| (0..400).map(|k| if k == 200 { small.into() } else { word(k, tail) }).collect::<Vec<String>>().join(" ");
        // Two hundred fixes of six words, where a little word leaves one for the next.
        let many = |turn: usize, tail: &str| (0..200).map(|m| {
            let six = (0..6).map(|k| if k == turn && m % 2 == turn { ["to", "in", "is"][(m / 2 + turn) % 3].into() } else { word(m * 6 + k, tail) });
            format!("{} stays{m} here{m}", six.collect::<Vec<String>>().join(" "))
        }).collect::<Vec<String>>().join(" ");
        // Two long paragraphs with some words in common, never two of them in a row.
        let shared = |tail: &str, shift: usize| (0..1500).map(|k| if k % 3 == 0 { format!("shared{}", (k * 7 + shift) % 1500) } else { word((k + shift) % 9000, tail) }).collect::<Vec<String>>().join(" ");
        let lines = "\r\n".repeat(8000);
        // Every other gap has a word that went, or one that came, and none of them alike.
        let loose = |turn: usize| (0..800).map(|k| if k % 2 == turn { format!("stays{k} {}", word(k * 11, "zq")) } else { format!("stays{k}") }).collect::<Vec<String>>().join(" ");
        let every = |a: &str, b: &str, c: &str, d: &str| (0..800).map(|i| format!("A{i} {a}{i}\n")).chain([format!("Stay1 {b}\n")]).chain((0..800).map(|i| format!("B{i} {c}{i}\n"))).chain([format!("Stay2 {d}")]).collect::<String>().replace("to#", "to #");
        let every_other = |w: &str, turn: usize| (0..4000).map(|k| if k % 2 == turn { format!("stays{k} {w}") } else { format!("stays{k}") }).collect::<Vec<String>>().join(" ");
        let letters = |from: u32| (0..5000).filter_map(|k| char::from_u32(from + k % 2000)).collect::<String>();
        for (what, from, to) in [
            ("little words one after the other", every("to #", "AnchorWord", "qq", "last"), every("zz", "first", "to #", "AnchorWord")),
            ("a long Chinese text", format!("苹果 stay {}", letters(0x4E00)), format!("stay {} 苹果", letters(0x6000))),
            ("a paragraph written over", format!("go shop stays here {}", over("to", "old")), format!("go to shop stays here {}", over("too", "fresh"))),
            ("many fixes", many(0, "old"), many(1, "fresh")),
            ("two paragraphs", format!("{}\n\n\n{}", shared("old", 0), shared("more", 7)), format!("{}\n{}", shared("fresh", 13), shared("new", 29))),
            ("line breaks", format!("send to me $100{lines}teh end"), format!("send $100 to me{lines}the end")),
            ("words without a space", format!("teh x{}y", "a".repeat(15_000)), format!("the p{}q", "b".repeat(15_000))),
            ("one word without a space", format!("so x{}y", "a".repeat(15_000)), format!("so p{}q", "b".repeat(15_000))),
            ("the same word over and over", format!("{} {}", vec!["TBD"; 1400].join(" "), over("to", "old")), format!("{} {}", over("to", "old"), vec!["TBD"; 1400].join(" "))),
            ("the same little word over and over", format!("{} {}", vec!["to"; 1400].join(" "), over("so", "old")), format!("{} {}", over("so", "old"), vec!["to"; 1400].join(" "))),
            ("many words that went and others that came", loose(0), loose(1)),
            ("a word that comes and goes", every_other("yesterday", 0), every_other("yesterday", 1)),
            ("the same word from one mark", format!("{} stays", (0..450).map(|k| format!("yesterday {}", word(k, "old"))).collect::<Vec<_>>().join(" ")), (0..40).map(|k| format!("{} stays yesterday", word(k, "new"))).collect::<Vec<_>>().join(" ")),
            ("a letter that comes and goes", every_other("我", 0), every_other("我", 1)),
            ("a letter over a hundred signs", format!("{} {} end", "我".repeat(5800), "1$".repeat(50)), format!("{} {} end", "1$".repeat(50), "我来".repeat(8))),
            ("a letter over a long text", format!("{} {} end", "我".repeat(1800), "山".repeat(3000)), format!("{} {} end", "山".repeat(3000), "我来".repeat(8))),
        ] {
            let mut p = crate::opening::panel_state();
            p.original = from;
            let mut read = || {
                let started = worked();
                p.phase = crate::model::Phase::Done(Answer::fix(&p.original, &to, None, false));
                let all = p.changes();
                p.reasons(&all);
                all.iter().for_each(|c| { crate::marks::spoken(c, crate::model::One::Fix, None); });
                (worked() - started, all.len())
            };
            // The other tests run at the same time: once in three is enough.
            let tried: Vec<(f64, usize)> = (0..3).map(|_| read()).scan(false, |done, t| (!std::mem::replace(done, t.0 < 1.0)).then_some(t)).collect();
            assert!(tried.iter().any(|t| t.0 < 1.0 && t.1 > 0), "{what}: {tried:?} (seconds, fixes)");
        }
    }

    #[test]
    fn a_move_is_said_as_one() {
        let says = |from: &str, to: &str| {
            let mut p = crate::opening::panel_state();
            p.original = from.into();
            p.phase = crate::model::Phase::Done(Answer::fix(from, to, None, false));
            let all = p.changes();
            let why = p.reasons(&all)[0].as_ref().map(|r| r.words());
            (crate::marks::spoken(&all[0], crate::model::One::Fix, None), why.unwrap_or_default(), crate::marks::help(&all[0], crate::model::One::Fix, true))
        };
        let s = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());
        assert_eq!(says("I sent to her the file.", "I sent the file to her."),
            s("Fix: move “to her”", "“to her” goes in another place", "Redo this fix: move “to her”"));
        assert_eq!(says("I want to not go.", "I do not want to go."),
            s("Fix: move “not”, add “do”", "“not” goes in another place", "Redo this fix: move “not”"));
        assert_eq!(says("add black pepper and salt to it", "add salt and black pepper to it"),
            s("Fix: change the order of “black pepper” and “salt”", "these words go in another order", "Redo this fix: change the order"));
        assert_eq!(says("I gave to the teacher the homework.", "I gave the homework to the teacher."),
            s("Fix: change the order of “to the teacher” and “the homework”", "these words go in another order", "Redo this fix: change the order"));
        assert_eq!(says("I gave to teacher (Ann) the homework.", "I gave the homework to the teacher (Ann).").0, "Fix: change the order of “to teacher (Ann)” and “the homework”, add “the”");
        // Side by side in the draft, and not in Iris's text.
        assert_eq!(says("He put carefully down the cup.", "He put the cup down carefully."),
            s("Fix: change the order of “carefully” and “down”", "these words go in another order", "Redo this fix: change the order"));
        // Only what's in both texts.
        for (from, to, want) in [
            ("I work at the night in the hospital.", "I work in the hospital at night.", "Fix: move “at night”, take out “the”"),
            ("I heard on a radio the breaking news.", "I heard the breaking news on the radio.", "Fix: move “on a radio”, take out “a”, add “the”"),
            ("The report's summary is ready.", "The summary of the report is ready.", "Fix: move “report”, add “of the”"),
        ] {
            assert_eq!(says(from, to).0, want, "{from:?}");
        }
        // With its article when that went too, without whose it was, and never "and".
        assert_eq!(says("I like a lot this new song.", "I like this new song a lot.").1, "“a lot” goes in another place");
        assert_eq!(says("New York's weather is cold.", "The weather of New York is cold.").1, "“New York” goes in another place");
        assert_eq!(says("Add salt and the black pepper.", "Add the black pepper and salt.").0, "Fix: move “salt”");
        // A space that went over a comma says nothing beside a word.
        let c = &undone("i saw teh ,dog", "I saw the, dog").0[1];
        assert_eq!((crate::marks::spoken(c, crate::model::One::Fix, None), crate::marks::help(c, crate::model::One::Fix, true)), ("Fix: teh to the".into(), "Redo this fix: “the”".into()));
        assert_eq!(says("I read a report in the big garden.", "I read in the big garden the report.").0, "Fix: move “report”, take out “a”, add “the”");
        let moved = |from: &str, to: &str| undone(from, to).0.into_iter().flat_map(|c| c.moved).collect::<Vec<_>>();
        assert_eq!(moved("Give 50€ 12 to Sam on Monday evening.", "Give to Sam on Monday evening 12 €50."), ["50€", "12"]);
        // With what stands between the words, and both halves of a bracket.
        assert_eq!(moved("I sent yesterday (Monday) the quarterly sales report.", "I sent the quarterly sales report yesterday (Monday)."), ["yesterday (Monday)"]);
        assert_eq!(moved("I sent yesterday(12th) the quarterly sales report.", "I sent the quarterly sales report yesterday (12th)."), ["yesterday(12th)"]);
        assert_eq!(moved("I spoke with Sam, the manager, at the annual company sales conference.", "I spoke at the annual company sales conference with Sam, the manager."), ["with Sam, the manager"]);
        assert_eq!(says("I paid 100$ yesterday.", "I paid $100 yesterday.").0, "Fix: move “100”");
        assert_eq!(says("Please send to me 100$.", "Please send $100 to me.").0, "Fix: move “100$”");
        assert_eq!(says("私か\u{3099}昨日行った", "昨日私か\u{3099}行った").0, "Fix: move “私か\u{3099}”");
        assert_eq!(says("the laptop of Sam is here", "Sam's laptop is here"),
            s("Fix: move “Sam”, take out “the of”", "“Sam” goes in another place", "Redo this fix: move “Sam”"));
    }
}
