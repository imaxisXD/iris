//! Keeping bold, links and lists through a Replace.
//!
//! Iris reads and answers in plain text, so pasting the answer alone would flatten a box that has
//! formatting. Instead, when a Replace starts, the box is asked for its own copy of the text
//! (`textbridge::rich_copy`), and the answer's changes are made inside that: only the words that
//! changed are touched, each new word takes the look of the one it replaces, and everything goes
//! back in one paste, so one undo still undoes it all.
//!
//! Careful by design: the copy must hold exactly the text Iris read. When it doesn't (the box
//! changed, an app writes something else on the clipboard), when a change crosses a line break,
//! or when there's no formatting to lose, `None`, and the answer is pasted plain as ever.

use crate::model::{diff, Seg};

/// The answer in the forms the box itself wrote on the clipboard: what goes beside its plain
/// text for the paste. The app takes the richest it knows.
#[derive(Default, PartialEq)]
pub struct Rich {
    pub html: Option<String>,
    /// Mac apps' own rich text, with and without pictures in it.
    #[cfg(target_os = "macos")]
    pub rtf: Option<Vec<u8>>,
    #[cfg(target_os = "macos")]
    pub rtfd: Option<Vec<u8>>,
}

impl Rich {
    /// The box's own copy with the answer's changes made in it. `None` when no form of it both
    /// has formatting and holds exactly `was`.
    pub fn carry(&self, was: &str, now: &str) -> Option<Rich> {
        let html = self.html.as_deref().and_then(|h| carry_html(h, was, now));
        #[cfg(target_os = "macos")]
        {
            let rtf = self.rtf.as_deref().and_then(|d| mac::carry(d, false, was, now));
            let rtfd = self.rtfd.as_deref().and_then(|d| mac::carry(d, true, was, now));
            (html.is_some() || rtf.is_some() || rtfd.is_some()).then_some(Rich { html, rtf, rtfd })
        }
        #[cfg(not(target_os = "macos"))]
        html.map(|html| Rich { html: Some(html) })
    }
}

/// More than any message; past it the plain paste is the safe one.
const MAX_HTML: usize = 4 * 1024 * 1024;

/// One character of the box's text as its rich copy holds it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub ch: char,
    /// How much formatting it stands in: 0 for plain text. New words that replace several looks
    /// at once take the plainest.
    pub depth: u16,
    /// A picture of a character (an emoji drawn as an image): it can stay, never be edited.
    pub fixed: bool,
}

/// One change to make to the spots.
#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    /// Spots to take out, in order.
    pub remove: Vec<usize>,
    /// The words to put in, before or after this spot.
    pub at: usize,
    pub after: bool,
    /// Outside the look of that spot: the first or last words of a line that ends in bold or a
    /// link ("ask **Sam**" to "ask **Sam** today").
    pub outside: bool,
    pub text: String,
}

pub fn is_space(c: char) -> bool {
    c.is_whitespace() || c == '\u{A0}'
}

/// Characters one side may have and the other not: marks of width and attachments, never words.
pub fn is_nothing(c: char) -> bool {
    matches!(c, '\u{200B}' | '\u{2060}' | '\u{FEFF}' | '\u{FFFC}' | '\u{AD}')
}

/// Where each character of `was` is in the copy, and the spot after the last. Spaces and
/// line breaks are matched loosely (a new paragraph has no character of its own), everything else one for
/// one.
fn align(spots: &[Spot], chars: &[char]) -> Option<(Vec<Vec<usize>>, usize)> {
    let mut place: Vec<Vec<usize>> = vec![vec![]; chars.len()];
    let (mut s, mut i) = (0, 0);
    while i < chars.len() {
        if is_nothing(chars[i]) {
            i += 1;
            continue;
        }
        if is_space(chars[i]) {
            let start = i;
            while i < chars.len() && (is_space(chars[i]) || is_nothing(chars[i])) {
                i += 1;
            }
            let from = s;
            while s < spots.len() && (is_space(spots[s].ch) || is_nothing(spots[s].ch)) {
                s += 1;
            }
            // As many on both sides are one for one, so one of two can go.
            if s - from == i - start {
                (start..i).for_each(|i| place[i].push(from + i - start));
            } else {
                place[start].extend(from..s);
            }
            continue;
        }
        while s < spots.len() && spots[s].ch != chars[i] {
            if !is_space(spots[s].ch) && !is_nothing(spots[s].ch) {
                break;
            }
            s += 1;
        }
        // A list's own marker, which the box reads out and its copy leaves to the list.
        if spots.get(s).is_none_or(|spot| spot.ch != chars[i]) {
            i = list_marker(chars, i)?;
            continue;
        }
        place[i].push(s);
        s += 1;
        i += 1;
    }
    Some((place, s))
}

/// The changes that turn `was` into `now`, placed on the spots of the rich copy. `None` when the
/// copy isn't `was`, or a change can't be made inside it.
pub fn plan(spots: &[Spot], was: &str, now: &str) -> Option<Vec<Edit>> {
    plan_lines(spots, was, now, Breaks::Paragraphs)
}

/// What a line break is in the copy, for a change that puts one in or takes one out.
#[derive(Clone, Copy, PartialEq)]
enum Breaks {
    /// Joining or splitting lines would mean making or closing paragraphs, so no line may come or go.
    Paragraphs,
    /// The same, but empty lines that were to go may stay: a plain paste would lose them all.
    EmptyOnesStay,
}

fn plan_lines(spots: &[Spot], was: &str, now: &str, breaks: Breaks) -> Option<Vec<Edit>> {
    let chars: Vec<char> = was.chars().collect();
    let (place, s) = align(spots, &chars)?;
    if spots[s..].iter().any(|spot| !is_space(spot.ch) && !is_nothing(spot.ch)) {
        return None;
    }
    let mut edits = vec![];
    let mut at = 0;
    let segments = diff(was, now);
    let mut index = 0;
    while index < segments.len() {
        if let Seg::Same(text) = &segments[index] {
            at += text.chars().count();
            index += 1;
            continue;
        }
        let (mut out, mut new) = (String::new(), String::new());
        while let Some(seg) = segments.get(index) {
            match seg {
                Seg::Removed(text) => out.push_str(text),
                Seg::Added(text) => new.push_str(text),
                Seg::Same(_) => break,
            }
            index += 1;
        }
        let from = at;
        at += out.chars().count();
        let new: Vec<char> = new.chars().collect();
        // Two changes on two sides of a line's end are two changes.
        let (old_lines, new_lines) = (ends_of_lines(&chars[from..at]), ends_of_lines(&new));
        if old_lines.len() != new_lines.len() {
            let gone = new.is_empty() && old_lines.len() == 1 && old_lines[0].len() == at - from;
            let still_apart = chars[..from].last() == Some(&'\n') || chars.get(at) == Some(&'\n');
            if gone && still_apart && breaks == Breaks::EmptyOnesStay {
                continue;
            }
            return None;
        }
        let (mut a, mut b) = (from, 0);
        for (old_end, new_end) in old_lines.into_iter().zip(new_lines) {
            let (had, want) = (&chars[from + old_end.start..from + old_end.end], &new[new_end.clone()]);
            let lines = |t: &[char]| t.iter().filter(|c| **c == '\n').count();
            if lines(want) != lines(had) && (breaks == Breaks::Paragraphs || lines(want) > lines(had)) {
                return None;
            }
            change(spots, &chars, &place, a..from + old_end.start, &new[b..new_end.start], &mut edits)?;
            (a, b) = (from + old_end.end, new_end.end);
        }
        change(spots, &chars, &place, a..at, &new[b..], &mut edits)?;
    }
    Some(edits)
}

/// The runs of spaces a text's lines end and begin with.
fn ends_of_lines(t: &[char]) -> Vec<std::ops::Range<usize>> {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        let start = i;
        while i < t.len() && is_space(t[i]) {
            i += 1;
        }
        if t[start..i].contains(&'\n') {
            out.push(start..i);
        }
        i = i.max(start + 1);
    }
    out
}

/// `old` of what was read made `new`, in one line.
fn change(spots: &[Spot], chars: &[char], place: &[Vec<usize>], old: std::ops::Range<usize>, new: &[char], edits: &mut Vec<Edit>) -> Option<()> {
    let (mut from, mut to, mut new) = (old.start, old.end, new.to_vec());
    // Only what differs: "teh, " to "the, " is one word.
    while from < to && new.first() == Some(&chars[from]) && !chars[from].is_alphanumeric() {
        from += 1;
        new.remove(0);
    }
    while from < to && new.last() == Some(&chars[to - 1]) && !chars[to - 1].is_alphanumeric() {
        to -= 1;
        new.pop();
    }
    if from == to && new.is_empty() {
        return Some(());
    }
    // More or fewer spaces before the first word of it.
    let had = chars[from..to].iter().take_while(|c| is_space(**c)).count();
    let want = new.iter().take_while(|c| is_space(**c)).count();
    if had > 0 && want > 0 && had < to - from && want < new.len() && chars[from..from + had] != new[..want] {
        edits.push(edit(spots, chars, place, from, from + had, new[..want].iter().collect())?);
        from += had;
        new.drain(..want);
    }
    for (from, to, text) in word_by_word(chars, from, to, &new) {
        edits.push(edit(spots, chars, place, from, to, text)?);
    }
    Some(())
}

/// One change cut into changes of single words, so in "i <b>realy</b>" each new word lands on
/// its own old one and the bold stays on "really". Words are paired in order, likest first.
fn word_by_word(chars: &[char], from: usize, to: usize, new: &[char]) -> Vec<(usize, usize, String)> {
    let words = |text: &[char], base: usize| -> Vec<(usize, usize)> {
        let mut out = vec![];
        let mut i = 0;
        while i < text.len() {
            if is_space(text[i]) {
                i += 1;
                continue;
            }
            let start = i;
            while i < text.len() && !is_space(text[i]) {
                i += 1;
            }
            out.push((base + start, base + i));
        }
        out
    };
    let whole = || vec![(from, to, new.iter().collect::<String>())];
    let (old, neu) = (words(&chars[from..to], from), words(new, 0));
    if old.is_empty() || neu.is_empty() || old.len() * neu.len() > 40_000 {
        return whole();
    }
    // Spaces at the ends of the change that only one side has: left to the plain way.
    if (old[0].0 > from) != (neu[0].0 > 0) || (old[old.len() - 1].1 < to) != (neu[neu.len() - 1].1 < new.len()) {
        return whole();
    }
    const GAP: f32 = 0.6;
    let (n, m) = (old.len(), neu.len());
    let mut cost = vec![vec![0f32; m + 1]; n + 1];
    let unlike = |i: usize, j: usize| unlike(&chars[old[i].0..old[i].1], &new[neu[j].0..neu[j].1]);
    for i in (0..=n).rev() {
        for j in (0..=m).rev() {
            cost[i][j] = match (i < n, j < m) {
                (false, false) => 0.0,
                (true, false) => cost[i + 1][j] + GAP,
                (false, true) => cost[i][j + 1] + GAP,
                (true, true) => (cost[i + 1][j + 1] + unlike(i, j)).min(cost[i + 1][j] + GAP).min(cost[i][j + 1] + GAP),
            };
        }
    }
    let (mut out, mut both) = (vec![], false);
    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        let word = |j: usize| new[neu[j].0..neu[j].1].iter().collect::<String>();
        if i < n && j < m && cost[i][j] == cost[i + 1][j + 1] + unlike(i, j) {
            // The space before it, when both words before were a pair too.
            if both && chars[old[i - 1].1..old[i].0] != new[neu[j - 1].1..neu[j].0] {
                out.push((old[i - 1].1, old[i].0, new[neu[j - 1].1..neu[j].0].iter().collect()));
            }
            both = true;
            if chars[old[i].0..old[i].1] != new[neu[j].0..neu[j].1] {
                out.push((old[i].0, old[i].1, word(j)));
            }
            i += 1;
            j += 1;
            continue;
        }
        both = false;
        if i < n && (j == m || cost[i][j] == cost[i + 1][j] + GAP) {
            // With the space on one side of it, and never one that another word took.
            out.push(if j > 0 { (old[i - 1].1, old[i].1, String::new()) } else { (old[i].0, old.get(i + 1).map_or(old[i].1, |w| w.0), String::new()) });
            i += 1;
        } else {
            out.push(if i > 0 { (old[i - 1].1, old[i - 1].1, format!(" {}", word(j))) } else { (old[0].0, old[0].0, format!("{} ", word(j))) });
            j += 1;
        }
    }
    out
}

/// How unlike two words are, 0 to 1 (edit distance over length, in small letters).
pub fn unlike(a: &[char], b: &[char]) -> f32 {
    let low = |w: &[char]| w.iter().flat_map(|c| c.to_lowercase()).collect::<Vec<_>>();
    let (a, b) = (low(a), low(b));
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut last = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let cell = (row[j + 1] + 1).min(row[j] + 1).min(last + (x != y) as usize);
            last = row[j + 1];
            row[j + 1] = cell;
        }
    }
    row[b.len()] as f32 / a.len().max(b.len()).max(1) as f32
}

/// How the copy reads as `text`: in how many places one has a space and the other hasn't, and the list
/// markers only the text has. Line breaks belong to the paragraphs, so they may differ. `None` when the
/// characters aren't the same.
fn misses(spots: &[Spot], text: &str) -> Option<(usize, Vec<String>)> {
    let have: Vec<char> = spots.iter().map(|s| s.ch).filter(|c| !is_nothing(*c)).collect();
    let text: Vec<char> = text.chars().filter(|c| !is_nothing(*c)).collect();
    let (mut h, mut i) = (0, 0);
    let mut new_line = true;
    let (mut spaces, mut markers) = (0, vec![]);
    loop {
        let (at, from) = (i, h);
        while i < text.len() && is_space(text[i]) {
            new_line |= text[i] == '\n';
            i += 1;
        }
        while h < have.len() && is_space(have[h]) {
            h += 1;
        }
        if i == text.len() || h == have.len() {
            return (i == text.len() && h == have.len()).then_some((spaces, markers));
        }
        if have[h] != text[i] {
            let end = list_marker(&text, i).filter(|_| new_line)?;
            markers.push(text[i..end].iter().collect());
            i = end;
            continue;
        }
        spaces += (!new_line && (i > at) != (h > from)) as usize;
        new_line = false;
        h += 1;
        i += 1;
    }
}

/// Whether what was made of the copy reads as the answer, as surely as the copy read as the text: no
/// character, no space and no list marker is missing that wasn't before.
fn reads_as(made: &[Spot], now: &str, copy: &[Spot], was: &str) -> bool {
    let (Some(before), Some(after)) = (misses(copy, was), misses(made, now)) else { return false };
    after.0 <= before.0 && after.1 == before.1
}

/// The end of "• ", "- " or "1. " at the start of a line of `was`.
pub fn list_marker(chars: &[char], i: usize) -> Option<usize> {
    let line_start = chars[..i].iter().rev().take_while(|c| **c != '\n').all(|c| is_space(*c));
    if !line_start {
        return None;
    }
    let mut end = i;
    if matches!(chars[i], '•' | '◦' | '▪' | '‣' | '●' | '○' | '■' | '-' | '*' | '–') {
        end += 1;
    } else {
        while end < chars.len() && end - i < 5 && chars[end].is_ascii_alphanumeric() {
            end += 1;
        }
        // "12." and "b)" and "iv.", never "No.".
        let sign: String = chars[i..end].iter().collect::<String>().to_ascii_lowercase();
        const ROMAN: [&str; 14] = ["ii", "iii", "iv", "vi", "vii", "viii", "ix", "xi", "xii", "xiii", "xiv", "xv", "xvi", "xx"];
        let counts = sign.len() == 1 || (2..5).contains(&sign.len()) && sign.bytes().all(|b| b.is_ascii_digit()) || ROMAN.contains(&sign.as_str());
        if !counts || !matches!(chars.get(end), Some('.') | Some(')')) {
            return None;
        }
        end += 1;
    }
    (chars.get(end).is_none_or(|c| is_space(*c))).then_some(end)
}

fn edit(spots: &[Spot], chars: &[char], place: &[Vec<usize>], from: usize, to: usize, text: String) -> Option<Edit> {
    let covered: Vec<usize> = place[from..to].iter().flatten().copied().collect();
    if covered.iter().any(|&s| spots[s].fixed) {
        return None;
    }
    // Something to replace: every word of it has to be there to take out.
    if from < to {
        for i in from..to {
            if !is_space(chars[i]) && !is_nothing(chars[i]) && place[i].is_empty() {
                return None;
            }
        }
    }
    let words: Vec<usize> = covered.iter().copied().filter(|&s| !is_space(spots[s].ch)).collect();
    if let Some(&first) = words.first() {
        // The look of the words replaced, or the plainest of them when they differ.
        let at = words.iter().copied().min_by_key(|&s| (spots[s].depth, s)).unwrap_or(first);
        return Some(Edit { remove: covered, at, after: false, outside: false, text });
    }
    if text.is_empty() {
        // Only spaces go ("word  ,"); if they aren't in the copy, there's nothing to take out.
        return Some(Edit { at: covered.first().copied().unwrap_or(0), remove: covered, after: false, outside: false, text });
    }
    // Put in between two characters: beside the plainer of the two, so a comma after a link
    // isn't part of the link; the one before when they're alike.
    let before = place[..from].iter().rposition(|p| !p.is_empty())
        .filter(|&i| !chars[i..from].contains(&'\n')).and_then(|i| place[i].last().copied());
    let behind = place[to..].iter().position(|p| !p.is_empty())
        .filter(|&i| !chars[to..=to + i].contains(&'\n')).and_then(|i| place[to + i].first().copied());
    let (at, after) = match (before.filter(|&s| !spots[s].fixed), behind.filter(|&s| !spots[s].fixed)) {
        (Some(b), Some(n)) if spots[n].depth < spots[b].depth => (n, false),
        (Some(b), _) => (b, true),
        (None, Some(n)) => (n, false),
        (None, None) => return None,
    };
    // Only one neighbour, and it's dressed up while other words aren't: the new ones are plain.
    let alone = before.is_none() || behind.is_none();
    let outside = alone && spots.iter().any(|s| s.depth < spots[at].depth && !is_space(s.ch));
    Some(Edit { remove: covered, at, after, outside, text })
}

// MARK: - HTML (browsers, Slack, Teams, most apps)

/// Where a character is in the HTML: the bytes that write it ("&amp;" is five).
struct HtmlText {
    spots: Vec<Spot>,
    bytes: Vec<std::ops::Range<usize>>,
    /// The same with the tags that dress it, where it's the first or last inside them.
    outer: Vec<std::ops::Range<usize>>,
    /// Has something a plain paste would lose.
    formatted: bool,
    /// Has empty lines between its words.
    empty_lines: bool,
    /// Which only its own copy would keep: ProseMirror takes any number of line breaks in a plain paste for one.
    own: bool,
}

/// `html` with the changes that turn `was` into `now` made inside it. `None` when there's nothing
/// to keep, or it can't be done surely.
pub fn carry_html(html: &str, was: &str, now: &str) -> Option<String> {
    if html.len() > MAX_HTML {
        return None;
    }
    let text = read_html(html)?;
    // Or that weren't read, so the answer hasn't got them (Chrome on a Mac, in a box made of lines).
    let kept = text.empty_lines && (text.own || !has_empty_line(was));
    if !text.formatted && !kept {
        return None;
    }
    let edits = plan_lines(&text.spots, was, now, if kept { Breaks::EmptyOnesStay } else { Breaks::Paragraphs })?;
    // From the end, so earlier places stay where they are.
    let mut changes: Vec<(std::ops::Range<usize>, String)> = vec![];
    for e in &edits {
        let mut put = Some(escape(&e.text));
        for &s in &e.remove {
            let new = if s == e.at { put.take().unwrap_or_default() } else { String::new() };
            changes.push((text.bytes[s].clone(), new));
        }
        if let Some(new) = put.filter(|t| !t.is_empty()) {
            let b = if e.outside { &text.outer[e.at] } else { &text.bytes[e.at] };
            let point = if e.after { b.end } else { b.start };
            changes.push((point..point, new));
        }
    }
    changes.sort_by_key(|(range, _)| (range.start, range.end));
    let mut out = String::with_capacity(html.len() + 64);
    let mut at = 0;
    for (range, new) in changes {
        // `None`: two changes to one place.
        out.push_str(html.get(at..range.start)?);
        out.push_str(&new);
        at = range.end;
    }
    out.push_str(&html[at..]);
    // The last word: what will be pasted has to read exactly as the answer the person was shown.
    // (A box whose copy never matched to the space, a table say, may miss the same ones.)
    reads_as(&read_html(&out)?.spots, now, &text.spots, was).then(|| without_hidden_copies(&out)).flatten()
}

fn has_empty_line(t: &str) -> bool {
    let mut lines = t.trim().lines().map(|l| l.chars().all(|c| is_space(c) || is_nothing(c)));
    lines.any(|empty| empty)
}

/// Some editors hide a second copy of the text, or a mark that says "this is mine", in the HTML
/// they put on the clipboard (Slate, which Discord uses: `data-slate-fragment`; Draft.js:
/// `data-editor`). Pasting, they go by that and not by the words, and would put the unfixed text
/// straight back. No mark or comment is formatting, so they go.
fn without_hidden_copies(html: &str) -> Option<String> {
    let mut out = String::with_capacity(html.len());
    let mut i = 0;
    while let Some(found) = html[i..].find('<') {
        let at = i + found;
        out.push_str(&html[i..at]);
        if html[at..].starts_with("<!--") {
            i = at + html[at..].find("-->")? + 3;
            continue;
        }
        if !html.as_bytes().get(at + 1).is_some_and(|b| b.is_ascii_alphabetic()) {
            out.push('<');
            i = at + 1;
            continue;
        }
        let end = tag_end(html, at)?;
        let mut kept = at;
        for (name, range) in attributes(&html[at..end]) {
            let hidden = matches!(name.as_str(), "data-editor" | "data-offset-key" | "data-slate-fragment" | "data-buffer" | "data-metadata")
                || name.starts_with("data-") && range.len() > name.len() + LONG_MARK;
            if hidden {
                out.push_str(html[kept..at + range.start].trim_end());
                kept = at + range.end;
            }
        }
        out.push_str(&html[kept..end]);
        i = end;
    }
    out.push_str(&html[i..]);
    Some(out)
}

/// A `data-…` value longer than this holds text, not a setting ("bullet", "checked", an id).
const LONG_MARK: usize = 160;

/// A tag's attributes: each one's name (small letters) and where it's written.
fn attributes(tag: &str) -> Vec<(String, std::ops::Range<usize>)> {
    let b = tag.as_bytes();
    let mut out = vec![];
    let mut i = tag.find(|c: char| c.is_whitespace()).unwrap_or(b.len());
    while i < b.len() {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/' || b[i] == b'>') {
            i += 1;
        }
        let start = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'=' | b'>' | b'/') {
            i += 1;
        }
        if i == start {
            i += 1;
            continue;
        }
        let name = tag[start..i].to_ascii_lowercase();
        let mut end = i;
        let mut j = i;
        while j < b.len() && b[j].is_ascii_whitespace() {
            j += 1;
        }
        if b.get(j) == Some(&b'=') {
            j += 1;
            while j < b.len() && b[j].is_ascii_whitespace() {
                j += 1;
            }
            end = match b.get(j) {
                Some(&q @ (b'"' | b'\'')) => b[j + 1..].iter().position(|c| *c == q).map_or(b.len(), |n| j + n + 2),
                _ => b[j..].iter().position(|c| c.is_ascii_whitespace() || *c == b'>').map_or(b.len(), |n| j + n),
            };
        }
        out.push((name, start..end));
        i = end;
    }
    out
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Tags whose look a plain paste would lose.
fn formats(tag: &str) -> bool {
    matches!(
        tag,
        "b" | "strong" | "i" | "em" | "u" | "ins" | "s" | "strike" | "del" | "a" | "code" | "pre" | "kbd" | "blockquote"
            | "ul" | "ol" | "li" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "mark" | "sub" | "sup" | "table" | "img"
    )
}

/// Tags that wrap words rather than lines: these add to how much formatting a word stands in.
fn inline(tag: &str) -> bool {
    matches!(tag, "b" | "strong" | "i" | "em" | "u" | "ins" | "s" | "strike" | "del" | "a" | "code" | "kbd" | "mark" | "sub" | "sup")
}

/// Never closed, so they hold no text.
fn is_void(tag: &str) -> bool {
    matches!(tag, "br" | "img" | "hr" | "meta" | "link" | "input" | "wbr" | "col" | "base" | "area" | "source" | "embed" | "track")
}

/// A `style` that makes words look different. Browsers write every style out in full on a copy
/// ("font-weight: 400"), so only the values that show count.
fn styled(style: &str) -> bool {
    style.to_ascii_lowercase().split(';').any(|rule| {
        let Some((name, value)) = rule.split_once(':') else { return false };
        let value = value.trim();
        match name.trim() {
            "font-weight" => value.starts_with("bold") || value.parse::<f32>().is_ok_and(|w| w >= 600.0),
            "font-style" => value.starts_with("italic") || value.starts_with("oblique"),
            "text-decoration" | "text-decoration-line" => value.contains("underline") || value.contains("line-through"),
            _ => false,
        }
    })
}

fn read_html(html: &str) -> Option<HtmlText> {
    let bytes = html.as_bytes();
    let mut out = HtmlText { spots: vec![], bytes: vec![], outer: vec![], formatted: false, empty_lines: false, own: html.contains("data-pm-slice") };
    // Open tags: (name, adds to depth).
    let mut open: Vec<(String, bool)> = vec![];
    let mut depth: u16 = 0;
    // Where a run of opening tags like <b><a …> began, while nothing has come after it.
    let mut dressing: Option<usize> = None;
    // Where the paragraph that's open began, and where one ended that has no words.
    let (mut paragraph, mut empty): (Option<usize>, Option<usize>) = (None, None);
    let mut i = 0;
    while i < html.len() {
        if bytes[i] == b'<' {
            if html[i..].starts_with("<!--") {
                i += html[i..].find("-->")? + 3;
                continue;
            }
            let next = bytes.get(i + 1).copied().unwrap_or(0);
            if next == b'!' || next == b'?' {
                i += html[i..].find('>')? + 1;
                continue;
            }
            if next == b'/' || next.is_ascii_alphabetic() {
                let end = tag_end(html, i)?;
                let tag = &html[i..end];
                let closing = next == b'/';
                let name: String = tag[if closing { 2 } else { 1 }..]
                    .chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == ':').collect::<String>().to_ascii_lowercase();
                i = end;
                let start = end - tag.len();
                if closing {
                    dressing = None;
                    if matches!(name.as_str(), "p" | "div")
                        && let Some(from) = paragraph.take()
                        && out.spots[from..].iter().all(|s| is_space(s.ch) || is_nothing(s.ch))
                        && out.spots[..from].iter().any(|s| !is_space(s.ch))
                    {
                        empty.get_or_insert(out.spots.len());
                    }
                    if let Some(at) = open.iter().rposition(|(n, _)| *n == name) {
                        let dress = open[at..].iter().all(|(_, deep)| *deep);
                        for (_, deep) in open.drain(at..) {
                            depth -= deep as u16;
                        }
                        if let Some(last) = out.outer.last_mut().filter(|o| dress && o.end == start) {
                            last.end = end;
                        }
                    }
                    continue;
                }
                // Not text: skipped whole.
                if matches!(name.as_str(), "style" | "script" | "title" | "template" | "noscript") && !tag.ends_with("/>") {
                    let close = format!("</{name}");
                    let rest = html[i..].to_ascii_lowercase();
                    let at = i + rest.find(&close)?;
                    i = tag_end(html, at)?;
                    continue;
                }
                if matches!(name.as_str(), "p" | "div") {
                    paragraph = Some(out.spots.len());
                }
                if name == "img" {
                    paragraph = None;
                    out.formatted = true;
                    for ch in attribute(tag, "alt").map(|a| decode(&a)).unwrap_or_default().chars() {
                        out.spots.push(Spot { ch, depth, fixed: true });
                        out.bytes.push(i..i);
                        out.outer.push(i..i);
                    }
                    continue;
                }
                let shows = attribute(tag, "style").is_some_and(|s| styled(&s));
                out.formatted |= shows || formats(&name) && (name != "a" || attribute(tag, "href").is_some());
                if !is_void(&name) && !tag.ends_with("/>") {
                    let deep = shows || inline(&name);
                    dressing = if deep { dressing.or(Some(start)) } else { None };
                    depth += deep as u16;
                    open.push((name, deep));
                }
                continue;
            }
        }
        let (ch, len) = if bytes[i] == b'&' { entity(&html[i..])? } else {
            let ch = html[i..].chars().next()?;
            (ch, ch.len_utf8())
        };
        out.spots.push(Spot { ch, depth, fixed: false });
        out.bytes.push(i..i + len);
        out.outer.push(dressing.take().unwrap_or(i)..i + len);
        i += len;
    }
    out.empty_lines = empty.is_some_and(|at| out.spots[at..].iter().any(|s| !is_space(s.ch)));
    Some(out)
}

/// Past the `>` that ends the tag at `start`; one inside quotes doesn't.
fn tag_end(html: &str, start: usize) -> Option<usize> {
    let mut quote = None;
    for (i, b) in html.as_bytes()[start..].iter().enumerate() {
        match (quote, *b) {
            (Some(q), b) if b == q => quote = None,
            (None, b'"') | (None, b'\'') => quote = Some(*b),
            (None, b'>') => return Some(start + i + 1),
            _ => {}
        }
    }
    None
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lower[from..].find(name) {
        let at = from + found;
        from = at + name.len();
        if !lower.as_bytes()[at.checked_sub(1)?].is_ascii_whitespace() {
            continue;
        }
        let rest = tag[from..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else { continue };
        let rest = rest.trim_start();
        return Some(match rest.chars().next() {
            Some(q @ ('"' | '\'')) => rest[1..].split(q).next()?.to_string(),
            _ => rest.split(|c: char| c.is_whitespace() || c == '>').next()?.to_string(),
        });
    }
    None
}

/// The character `&…;` at the start of `s` stands for, and how long it's written. A bare `&` is
/// itself. `None` for a name not known here: then nothing is sure, and the answer goes plain.
fn entity(s: &str) -> Option<(char, usize)> {
    let end = s.as_bytes().iter().take(12).position(|b| *b == b';');
    let Some(end) = end else { return Some(('&', 1)) };
    let name = &s[1..end];
    let ch = if let Some(num) = name.strip_prefix('#') {
        let code = match num.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => num.parse().ok()?,
        };
        char::from_u32(code)?
    } else if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Some(('&', 1));
    } else {
        match name {
            "amp" => '&', "lt" => '<', "gt" => '>', "quot" => '"', "apos" => '\'', "nbsp" => '\u{A0}',
            "ndash" => '–', "mdash" => '—', "hellip" => '…', "bull" => '•', "middot" => '·',
            "lsquo" => '‘', "rsquo" => '’', "ldquo" => '“', "rdquo" => '”', "laquo" => '«', "raquo" => '»',
            "copy" => '©', "reg" => '®', "trade" => '™', "deg" => '°', "euro" => '€', "pound" => '£', "yen" => '¥',
            "times" => '×', "shy" => '\u{AD}', "zwj" => '\u{200D}', "zwnj" => '\u{200C}',
            "ensp" => '\u{2002}', "emsp" => '\u{2003}', "thinsp" => '\u{2009}', "rarr" => '→', "larr" => '←',
            _ => return None,
        }
    };
    Some((ch, end + 1))
}

fn decode(s: &str) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < s.len() {
        let (ch, len) = if s.as_bytes()[i] == b'&' { entity(&s[i..]).unwrap_or(('&', 1)) } else {
            let ch = s[i..].chars().next().unwrap();
            (ch, ch.len_utf8())
        };
        out.push(ch);
        i += len;
    }
    out
}

// MARK: - Mac apps' rich text (TextEdit, Notes, Mail)

#[cfg(target_os = "macos")]
pub mod mac {
    use super::{plan, reads_as, Spot};
    use objc2::rc::{autoreleasepool, Retained};
    use objc2::AnyThread;
    use objc2_app_kit::{NSAttributedStringAppKitDocumentFormats, NSFont, NSFontDescriptorSymbolicTraits};
    use objc2_foundation::{NSAttributedString, NSData, NSDictionary, NSMutableAttributedString, NSRange, NSString};

    /// `data` (RTF, or RTFD with its pictures) with the changes that turn `was` into `now`.
    pub fn carry(data: &[u8], pictures: bool, was: &str, now: &str) -> Option<Vec<u8>> {
        autoreleasepool(|_| unsafe {
            let data = NSData::with_bytes(data);
            let read = if pictures {
                NSAttributedString::initWithRTFD_documentAttributes(NSAttributedString::alloc(), &data, None)?
            } else {
                NSAttributedString::initWithRTF_documentAttributes(NSAttributedString::alloc(), &data, None)?
            };
            let text = NSMutableAttributedString::initWithAttributedString(NSMutableAttributedString::alloc(), &read);
            let (spots, units, formatted) = spots(&text);
            if !formatted {
                return None;
            }
            let mut edits = plan(&spots, was, now)?;
            // (where, how many UTF-16 units go, what comes, dressed as which spot)
            let mut changes: Vec<(usize, usize, String, usize)> = vec![];
            for e in edits.drain(..) {
                let mut put = Some(e.text);
                for &s in &e.remove {
                    changes.push((units[s], spots[s].ch.len_utf16(), if s == e.at { put.take().unwrap_or_default() } else { String::new() }, s));
                }
                if let Some(new) = put.filter(|t| !t.is_empty()) {
                    let at = units[e.at] + if e.after { spots[e.at].ch.len_utf16() } else { 0 };
                    // Outside the bold it stands beside: dressed as the nearest plainer word.
                    let like = if e.outside {
                        (0..spots.len()).filter(|&s| spots[s].depth < spots[e.at].depth && !spots[s].ch.is_whitespace())
                            .min_by_key(|&s| s.abs_diff(e.at)).unwrap_or(e.at)
                    } else { e.at };
                    changes.push((at, 0, new, like));
                }
            }
            // Dressed before anything moves, then made from the end back.
            changes.sort_by_key(|c| (c.0, c.1));
            let dressed: Vec<(NSRange, Retained<NSAttributedString>)> = changes.iter().map(|(at, len, new, like)| {
                let look = text.attributesAtIndex_effectiveRange(units[*like], std::ptr::null_mut());
                let new = NSAttributedString::initWithString_attributes(NSAttributedString::alloc(), &NSString::from_str(new), Some(&look));
                (NSRange::new(*at, *len), new)
            }).collect();
            for (range, new) in dressed.iter().rev() {
                text.replaceCharactersInRange_withAttributedString(*range, new);
            }
            if !reads_as(&self::spots(&text).0, now, &spots, was) {
                return None;
            }
            let all = NSRange::new(0, text.length());
            let none = NSDictionary::new();
            let out = if pictures { text.RTFDFromRange_documentAttributes(all, &none) } else { text.RTFFromRange_documentAttributes(all, &none) };
            out.map(|d| d.to_vec())
        })
    }

    /// Every character, where it starts in UTF-16, and whether the text has more than one look.
    fn spots(text: &NSAttributedString) -> (Vec<Spot>, Vec<usize>, bool) {
        let string = text.string().to_string();
        let (mut out, mut units) = (vec![], vec![]);
        let (mut at, mut run_end, mut depth, mut runs) = (0usize, 0usize, 0u16, 0);
        let mut dressed = false;
        for ch in string.chars() {
            if at >= run_end {
                let mut range = NSRange::new(0, 0);
                let look = unsafe { text.attributesAtIndex_effectiveRange(at, &mut range) };
                let has = |name: &str| look.objectForKey(&NSString::from_str(name));
                let on = |name: &str| has(name).and_then(|v| v.downcast::<objc2_foundation::NSNumber>().ok()).is_some_and(|n| n.integerValue() != 0);
                let traits = has("NSFont").and_then(|f| f.downcast::<NSFont>().ok()).map(|f| f.fontDescriptor().symbolicTraits());
                let bold = traits.is_some_and(|t| t.contains(NSFontDescriptorSymbolicTraits::TraitBold));
                let italic = traits.is_some_and(|t| t.contains(NSFontDescriptorSymbolicTraits::TraitItalic));
                depth = [bold, italic, has("NSLink").is_some(), on("NSUnderline"), on("NSStrikethrough"), has("NSBackgroundColor").is_some()]
                    .into_iter().filter(|x| *x).count() as u16;
                dressed |= depth > 0 || has("NSAttachment").is_some();
                run_end = (range.location + range.length).max(at + 1);
                runs += 1;
            }
            out.push(Spot { ch, depth, fixed: false });
            units.push(at);
            at += ch.len_utf16();
        }
        (out, units, dressed || runs > 1)
    }

    #[cfg(test)]
    mod tests {
        use super::carry;
        use objc2::rc::autoreleasepool;

        const DOC: &str = r"{\rtf1\ansi{\fonttbl\f0\fswiss Helvetica;\f1\fswiss Helvetica-Bold;}\f0\fs24 i \f1\b realy\f0\b0  like \i this\i0  one alot}";

        fn words(rtf: &[u8]) -> String {
            String::from_utf8_lossy(rtf).replace("\\\n", " ").replace('\n', " ")
        }

        #[test]
        fn mac_rich_text_keeps_its_bold() {
            autoreleasepool(|_| {
                let out = carry(DOC.as_bytes(), false, "i realy like this one alot", "I really like this one a lot").unwrap();
                let out = words(&out);
                let bold = out.find("\\b ").expect("still bold");
                let end = out[bold..].find("\\b0").expect("and only there") + bold;
                assert!(out[bold..end].contains("really"), "{out}");
                assert!(!out[bold..end].contains("like"), "{out}");
                // What Iris pasted is read back by the same way in.
                assert!(carry(out.as_bytes(), false, "I really like this one a lot", "I really like that one a lot").is_some());
            });
        }

        #[test]
        fn plain_or_different_mac_text_goes_plain() {
            let plain = r"{\rtf1\ansi{\fonttbl\f0\fswiss Helvetica;}\f0\fs24 helo there}";
            assert!(carry(plain.as_bytes(), false, "helo there", "hello there").is_none());
            assert!(carry(DOC.as_bytes(), false, "something else", "something").is_none());
            assert!(carry(b"not rtf", false, "a", "b").is_none());
        }
    }
}

// MARK: - Windows' "HTML Format"

/// The HTML in a `CF_HTML` clipboard entry: what lies between its fragment marks.
#[cfg(any(windows, test))]
pub fn from_cf_html(data: &[u8]) -> Option<String> {
    let head = String::from_utf8_lossy(&data[..data.len().min(512)]).into_owned();
    let offset = |key: &str| -> Option<usize> {
        let at = head.find(key)? + key.len();
        head[at..].chars().take_while(char::is_ascii_digit).collect::<String>().parse().ok()
    };
    let (start, end) = (offset("StartFragment:")?, offset("EndFragment:")?);
    String::from_utf8(data.get(start..end)?.to_vec()).ok()
}

/// `fragment` as a `CF_HTML` clipboard entry, its offsets counted in bytes.
#[cfg(any(windows, test))]
pub fn to_cf_html(fragment: &str) -> Vec<u8> {
    const OPEN: &str = "<html><body>\r\n<!--StartFragment-->";
    const CLOSE: &str = "<!--EndFragment-->\r\n</body></html>";
    let head = |a: usize, b: usize, c: usize, d: usize| {
        format!("Version:0.9\r\nStartHTML:{a:010}\r\nEndHTML:{b:010}\r\nStartFragment:{c:010}\r\nEndFragment:{d:010}\r\n")
    };
    let start = head(0, 0, 0, 0).len();
    let (from, to) = (start + OPEN.len(), start + OPEN.len() + fragment.len());
    let mut out = head(start, to + CLOSE.len(), from, to).into_bytes();
    out.extend_from_slice(OPEN.as_bytes());
    out.extend_from_slice(fragment.as_bytes());
    out.extend_from_slice(CLOSE.as_bytes());
    out.push(0);
    out
}

#[cfg(test)]
mod tests {
    use super::{carry_html, from_cf_html, to_cf_html};

    fn carried(html: &str, was: &str, now: &str) -> String {
        carry_html(html, was, now).unwrap_or_else(|| "PLAIN".into())
    }

    #[test]
    fn changes_on_two_sides_of_a_gap_are_two() {
        let pm = "<p data-pm-slice=\"0 0 []\">teh</p><p></p><p>teh</p>";
        assert_eq!(carry_html(pm, "teh\n\nteh", "the\n\nthe"), Some(pm.replace("teh", "the")));
        assert_eq!(carried("<p><b>teh</b></p><p>teh</p>", "teh\nteh", "the\nthe"), "<p><b>the</b></p><p>the</p>");
        // Lines that come or go are paragraphs to make or close.
        assert_eq!(carry_html(pm, "teh\n\nteh", "the\n\none\n\nthe"), None);
        assert_eq!(carry_html(pm, "teh\n\nteh", "the the"), None);
        assert_eq!(carry_html(pm, "teh\n\nteh", "the\n\n\nthe"), None);
    }

    #[test]
    fn words_put_in_before_a_changed_one_stay() {
        assert_eq!(carried("<b>Send</b> it", "Send it", "Do not send it"), "Do not <b>send</b> it");
        assert_eq!(carried("i <b>saw</b> teh cat", "i saw teh cat", "Yesterday I saw the cat"), "Yesterday I <b>saw</b> the cat");
        // "No." is a word, not the number of a list.
        assert_eq!(carry_html("<b>I</b> saw teh cat", "No. I saw teh cat", "No. I saw the cat"), None);
        assert_eq!(carried("<b>I</b> saw teh cat", "I saw teh cat", "No. I saw the cat"), "No. <b>I</b> saw the cat");
        // One of two spaces.
        assert_eq!(carried("a&nbsp; <b>teh</b>", "a\u{A0} teh", "a the"), "a <b>the</b>");
    }

    /// Made-up boxes and made-up answers: what comes out says the answer, and has the tags it had.
    #[test]
    fn made_up_boxes_say_the_answer_and_keep_their_tags() {
        const WORDS: [&str; 12] = ["teh", "cat", "saw", "Sam,", "it's", "R&D", "a", "No.", "घर", "end.", "(so)", "1)"];
        let mut rng = fastrand::Rng::with_seed(0x0172_0006);
        let mut went_in = 0;
        for _ in 0..20_000 {
            let own = rng.bool();
            let (mut html, mut was) = (String::new(), String::new());
            for line in 0..rng.usize(1..4) {
                if line > 0 {
                    let empty = if own { rng.usize(0..3) } else { 0 };
                    html += &"<p></p>".repeat(empty);
                    was += &"\n".repeat(empty + 1);
                }
                html += if own && line == 0 { "<p data-pm-slice=\"0 0 []\">" } else { "<p>" };
                for w in 0..rng.usize(1..6) {
                    let word = WORDS[rng.usize(0..WORDS.len())];
                    let (open, close) = [("", ""), ("", ""), ("<b>", "</b>"), ("<i><a href=\"x\">", "</a></i>")][rng.usize(0..4)];
                    let space = if w > 0 { " " } else { "" };
                    html += &format!("{space}{open}{}{close}", super::escape(word));
                    was += &format!("{space}{word}");
                }
                html += "</p>";
            }
            let now: Vec<String> = was.split('\n').map(|line| {
                let mut words: Vec<&str> = line.split(' ').filter(|w| !w.is_empty()).collect();
                for _ in 0..if words.is_empty() { 0 } else { rng.usize(0..4) } {
                    let at = rng.usize(0..=words.len());
                    let word = WORDS[rng.usize(0..WORDS.len())];
                    match rng.usize(0..3) {
                        0 => words.insert(at, word),
                        1 if at < words.len() && words.len() > 1 => { words.remove(at); }
                        _ if at < words.len() => words[at] = word,
                        _ => {}
                    }
                }
                words.join(" ")
            }).collect();
            let now = now.join("\n");
            let Some(out) = carry_html(&html, &was, &now) else { continue };
            went_in += 1;
            let tags = |h: &str| h.split('<').skip(1).map(|t| t.split('>').next().unwrap().to_string()).collect::<Vec<_>>();
            assert_eq!(tags(&out), tags(&html), "{html}\n{was:?}\n{now:?}\n{out}");
            let mut text = out.replace("</p>", "\n");
            while let Some(at) = text.find('<') {
                let end = at + text[at..].find('>').unwrap();
                text.replace_range(at..=end, "");
            }
            assert_eq!(text.trim_end_matches('\n').replace("&amp;", "&"), now, "{html}\n{was:?}\n{out}");
        }
        println!("{went_in} of 20000 went in");
        assert!(went_in > 10_000, "{went_in}");
    }

    #[test]
    fn prosemirror_keeps_its_empty_lines() {
        let html = "<p data-pm-slice=\"0 0 []\">saw teh cat</p><p></p><p>and left</p>";
        assert_eq!(carry_html(html, "saw teh cat\n\nand left", "Saw the cat\n\nand left").as_deref(), Some("<p data-pm-slice=\"0 0 []\">Saw the cat</p><p></p><p>and left</p>"));
        // Two of them, one to go: both stay.
        let two = html.replace("<p></p>", "<p></p><p></p>");
        assert_eq!(carry_html(&two, "saw teh cat\n\n\nand left", "saw the cat\n\nand left"), Some(two.replace("teh", "the")));
        // Nothing to lose without one, or in a box that keeps them from plain text.
        assert_eq!(carry_html("<p data-pm-slice=\"0 0 []\">teh cat</p>", "teh cat", "the cat"), None);
        assert_eq!(carry_html("<p>teh cat</p><p></p><p>end</p>", "teh cat\n\nend", "the cat\n\nend"), None);
    }

    /// Chrome on a Mac says no empty line of a box made of lines (Gmail's): only the copy has them. Safari
    /// writes a look into every tag.
    #[test]
    fn empty_lines_that_werent_read_stay() {
        let mail = "<div style=\"color: red\">hi sam</div><div style=\"color: red\"><br></div><div>i will send teh report</div><div>ana</div>";
        let read = "hi sam\ni will send teh report\nana";
        assert_eq!(carry_html(mail, read, &read.replace("teh", "the")), Some(mail.replace("teh", "the")));
        // Read with them, a plain paste keeps them; and without one there's nothing to lose.
        let read = "hi sam\n\ni will send teh report\nana";
        assert_eq!(carry_html(mail, read, &read.replace("teh", "the")), None);
        assert_eq!(carry_html("<div>teh one</div><div>two</div><div><br></div>", "teh one\ntwo", "the one\ntwo"), None);
        assert_eq!(carry_html("<div>teh one</div><div><img src=\"a\"></div><div>two</div>", "teh one\ntwo", "the one\ntwo").as_deref(), Some("<div>the one</div><div><img src=\"a\"></div><div>two</div>"));
        let pm = "<p data-pm-slice=\"0 0 []\" style=\"color: red\">hi sam</p><p style=\"color: red\"></p><p style=\"color: red\">teh report</p>";
        assert_eq!(carry_html(pm, "hi sam\n\nteh report", "hi sam\n\nthe report"), Some(pm.replace("teh", "the")));
    }

    #[test]
    fn a_fixed_word_keeps_everything_round_it() {
        assert_eq!(
            carried("i <b>realy</b> like <a href=\"https://a.co\">this one</a> alot", "i realy like this one alot", "I really like this one a lot"),
            "I <b>really</b> like <a href=\"https://a.co\">this one</a> a lot"
        );
    }

    #[test]
    fn new_words_beside_a_link_are_not_the_links() {
        assert_eq!(
            carried("see <a href=\"x\">the doc</a> its done", "see the doc its done", "see the doc, it's done"),
            "see <a href=\"x\">the doc</a>, it's done"
        );
        assert_eq!(carried("ask <b>Sam</b>", "ask Sam", "please ask Sam today"), "please ask <b>Sam</b> today");
        assert_eq!(carried("<b>Sam</b> did it", "Sam did it", "Yes, Sam did it"), "Yes, <b>Sam</b> did it");
        // All of it bold: so is what's added.
        assert_eq!(carried("<b>ask Sam</b>", "ask Sam", "ask Sam today"), "<b>ask Sam today</b>");
        // A word written half in bold takes the plain when it changes.
        assert_eq!(carried("<b>re</b>cieve", "recieve", "receive"), "<b></b>receive");
        assert_eq!(carried("<i>so</i> <b>much</b> thing", "so much thing", "so many things"), "<i>so</i> <b>many</b> things");
    }

    #[test]
    fn a_new_tone_keeps_the_look_of_the_words_it_keeps() {
        assert_eq!(
            carried(
                "<p>hey can u send the <b>Q3 report</b> by <i>friday</i> pls, its on <a href=\"x\">this page</a></p>",
                "hey can u send the Q3 report by friday pls, its on this page",
                "Could you please send the Q3 report by Friday? It is on this page."
            ),
            "<p>Could you please send the <b>Q3 report</b> by <i>Friday?</i> It is on <a href=\"x\">this page</a>.</p>"
        );
    }

    #[test]
    fn paragraphs_and_lists_stay_where_they_are() {
        assert_eq!(
            carried("<div>hi <b>Sam</b></div><ul><li>frist</li><li>second one</li></ul>", "hi Sam\n• frist\n• second one", "Hi Sam\n• First\n• Second one"),
            "<div>Hi <b>Sam</b></div><ul><li>First</li><li>Second one</li></ul>"
        );
        assert_eq!(
            carried("<ol><li>go <b>their</b></li></ol>", "1. go their", "1. Go there"),
            "<ol><li>Go <b>there</b></li></ol>"
        );
    }

    #[test]
    fn written_out_characters_are_read_and_written() {
        assert_eq!(
            carried("<b>R&amp;D</b>&nbsp;are &lt;open&gt; &#x1F600;", "R&D are <open> 😀", "R&D is <open> & more 😀"),
            "<b>R&amp;D</b>&nbsp;is &lt;open&gt; &amp; more &#x1F600;"
        );
    }

    #[test]
    fn a_picture_of_an_emoji_stays_put() {
        let html = "<b>grate</b> job <img src=\"e.png\" alt=\"🎉\"> team";
        assert_eq!(carried(html, "grate job 🎉 team", "Great job 🎉 team"), "<b>Great</b> job <img src=\"e.png\" alt=\"🎉\"> team");
    }

    #[test]
    fn a_browsers_own_wrapping_is_no_formatting() {
        let html = "<meta charset='utf-8'><span style=\"color: rgb(0, 0, 0); font-weight: 400; text-decoration: none;\">helo there</span>";
        assert_eq!(carry_html(html, "helo there", "hello there"), None);
        assert!(carry_html(&html.replace("400", "700"), "helo there", "hello there").is_some());
    }

    #[test]
    fn anything_unsure_goes_plain() {
        // The box isn't what Iris read.
        assert_eq!(carry_html("<b>other</b> words", "helo there", "hello there"), None);
        assert_eq!(carry_html("<b>helo</b> there and more", "helo there", "hello there"), None);
        // Lines joined or split, a name for a character it doesn't know, a broken tag.
        assert_eq!(carry_html("<p><b>one</b></p><p>two</p>", "one\ntwo", "one two"), None);
        assert_eq!(carry_html("<b>a</b> &fancy; b", "a x b", "a x c"), None);
        assert_eq!(carry_html("<b>a</b> <i", "a", "b"), None);
        // An emoji drawn as a picture that the answer changes.
        assert_eq!(carry_html("<b>a</b> <img alt=\"🎉\">", "a 🎉", "a 🎊"), None);
    }

    /// Both were seen putting the old text back, in the real editors.
    #[test]
    fn an_editors_hidden_copy_of_the_old_text_goes() {
        let long = "x".repeat(200);
        let html = format!(
            "<!-- mine > yours --><ul data-list=\"bullet\" data-editor='abc12'><li><b data-offset-key=k-0-0 class=\"a\">helo</b> \
             <span data-slate-fragment=\"JTVC\" data-copy=\"{long}\" data-checked>there</span></li></ul>"
        );
        assert_eq!(
            carry_html(&html, "helo there", "hello there").unwrap(),
            "<ul data-list=\"bullet\"><li><b class=\"a\">hello</b> <span data-checked>there</span></li></ul>"
        );
    }

    #[test]
    fn windows_html_goes_there_and_back() {
        for fragment in ["<b>ñ</b> one", "", "a\r\nb"] {
            let data = to_cf_html(fragment);
            assert_eq!(from_cf_html(&data).as_deref(), Some(fragment));
        }
        let chrome = b"Version:0.9\r\nStartHTML:0000000105\r\nEndHTML:0000000160\r\nStartFragment:0000000141\r\nEndFragment:0000000149\r\n<html>\r\n<body>\r\n<!--StartFragment--><b>x</b><!--EndFragment-->";
        assert!(from_cf_html(chrome).is_some());
        assert_eq!(from_cf_html(b"nothing here"), None);
    }
}
