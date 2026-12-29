//! The answer inside an editor's own copy, for editors whose text is its own source (CodeMirror:
//! Obsidian, many notes and code apps).
//!
//! Such an editor draws what it holds in its own way: only the lines near the screen, bold without its
//! `**`, a link without its address. So what Iris read is never put in place of what's there; only the
//! words that changed are, and the rest of the copy stays as it is.
//!
//! Careful by design: what was read has to be found in one place only, from the start of a line to the
//! end of one, and what comes out is read again and has to be the answer, with every hidden mark where it
//! was (`proven`). Anything else is `None`, and then nothing is pasted.

use crate::rich::{is_nothing, is_space, unlike};
use std::ops::Range;

/// More than any note; past it nothing is pasted.
const MAX_COPY: usize = 4 * 1024 * 1024;

/// What to paste over `copy`: the answer inside it, or the answer alone when the copy is just what
/// was read. `None` when that would take out or change something that was never read.
pub fn over_source(copy: &str, was: &str, now: &str) -> Option<String> {
    let copy = copy.replace("\r\n", "\n");
    carry_source(&copy, was, now).or_else(|| {
        let (was, now) = (was.replace("\r\n", "\n"), now.trim_end());
        let same = copy.trim_end() == was.trim_end() && addresses(&copy) == addresses(now);
        same.then(|| format!("{now}{}", &copy[copy.trim_end().len()..]))
    })
}

/// Whether what was read is still in the copy.
pub fn finds(copy: &str, was: &str) -> bool {
    let (copy, was) = (chars(&copy.replace("\r\n", "\n")), seen(was));
    !was.is_empty() && locate(&copy, &was).is_some()
}

fn carry_source(copy: &str, was: &str, now: &str) -> Option<String> {
    if copy.len() > MAX_COPY {
        return None;
    }
    let (copy, was, now) = (chars(copy), seen(was), seen(now));
    if was.is_empty() || now.is_empty() {
        return None;
    }
    let (placed, was, now) = put_right(locate(&copy, &was)?, &copy, was, now)?;
    let out = Making::new(&copy, &was, &now, &placed).make()?;
    proven(&copy, &was, &placed, &chars(&out), &now).then_some(out)
}

fn chars(t: &str) -> Vec<char> {
    t.chars().collect()
}

/// Marks an editor keeps in its text for itself (`textbridge::clean` takes the private ones out).
pub fn unseen(c: char) -> bool {
    is_nothing(c) || c != '\u{F8FF}' && matches!(c, '\u{E000}'..='\u{F8FE}' | '\u{F0000}'..)
}

/// A text as people see it: no marks of width, nothing blank round it.
fn seen(t: &str) -> Vec<char> {
    let t: Vec<char> = t.replace("\r\n", "\n").chars().filter(|c| !unseen(*c)).collect();
    let from = t.iter().position(|c| !is_space(*c)).unwrap_or(t.len());
    let to = t.iter().rposition(|c| !is_space(*c)).map_or(from, |i| i + 1);
    t[from..to].to_vec()
}

/// The words of a text: whatever stands between spaces.
fn words(t: &[char]) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = vec![];
    for i in (0..t.len()).filter(|i| !is_space(t[*i])) {
        match out.last_mut() {
            Some(w) if w.end == i => w.end = i + 1,
            _ => out.push(i..i + 1),
        }
    }
    out
}

fn lines_in(t: &[char]) -> usize {
    t.iter().filter(|c| **c == '\n').count()
}

// MARK: - Where it is

/// What such an editor draws that the copy hasn't.
#[derive(Clone, Debug, PartialEq)]
enum Drawn {
    /// A line of its own: the language over a piece of code, the name of a callout that has none.
    Label(Range<usize>),
    /// Two cells of a table with nothing between them: where the second begins.
    Joined(usize),
}

/// Where each part of a text is in the copy.
struct Placed {
    drawn: Vec<Drawn>,
    /// Each character's place; a space has none.
    at: Vec<usize>,
    /// The spaces before each word (none before the first).
    gaps: Vec<Range<usize>>,
    /// What the copy holds between them that isn't shown, in order, to the end of the last line.
    hidden: Vec<Range<usize>>,
    /// From the start of a line to the end of one.
    start: usize,
    end: usize,
}

/// The one place the text is in. Not a part of a line: "teh cat" isn't in "teh catfish".
fn locate(copy: &[char], text: &[char]) -> Option<Placed> {
    let mut found: Option<Placed> = None;
    let starts = std::iter::once(0).chain(copy.iter().enumerate().filter(|(_, c)| **c == '\n').map(|(i, _)| i + 1));
    for start in starts {
        let Some(here) = place(copy, start, text).and_then(|p| to_line_end(copy, p)) else { continue };
        match &found {
            // One that has all of it is it, not one that would leave out words Iris read.
            Some(f) if f.drawn.is_empty() != here.drawn.is_empty() => {
                if here.drawn.is_empty() {
                    found = Some(here);
                }
                continue;
            }
            // From an empty line or a hidden one before it, it's the same place.
            Some(f) if f.at == here.at => {}
            Some(_) => return None,
            None => {}
        }
        found = Some(here);
    }
    found
}

fn place(copy: &[char], start: usize, text: &[char]) -> Option<Placed> {
    let mut p = Placed { drawn: vec![], at: vec![], gaps: vec![], hidden: vec![], start, end: start };
    let (mut s, mut i) = (start, 0);
    while i < text.len() {
        if is_space(text[i]) {
            while i < text.len() && is_space(text[i]) {
                i += 1;
            }
            // Right here, or behind the marks that close before it ("**one** two").
            let (mut to, mut marks) = (s, vec![]);
            while copy.get(to).is_some_and(|c| !is_space(*c)) {
                let end = if unseen(copy[to]) { to + 1 } else if let Some(end) = hidden(copy, to, &text[i..]) { end } else { break };
                marks.push(to..end);
                to = end;
            }
            if copy.get(to).is_some_and(|c| is_space(*c)) {
                p.hidden.extend(marks);
                s = to;
                while copy.get(to).is_some_and(|c| is_space(*c) || unseen(*c)) {
                    to += 1;
                }
                p.gaps.push(s..to);
                s = to;
            } else if marks.iter().any(|m| is_an_edge(&copy[m.clone()])) {
                p.gaps.push(s..s);
            } else {
                // "can not" isn't "cannot": they wrote on since, and "will not" would come out as "willnot".
                return None;
            }
            continue;
        }
        let begins = i == 0 || is_space(text[i - 1]);
        if begins && p.gaps.is_empty() {
            p.gaps.push(s..s);
        }
        while *copy.get(s)? != text[i] {
            if unseen(copy[s]) || begins && is_space(copy[s]) {
                s += 1;
            } else if let Some(next) = (!begins).then(|| next_cell(copy, s)).flatten() {
                p.drawn.push(Drawn::Joined(i));
                s = next;
            } else {
                let end = hidden(copy, s, &text[i..])?;
                p.hidden.push(s..end);
                if let Some(words) = label(copy, s..end, &text[i..]) {
                    p.drawn.push(Drawn::Label(i..i + words));
                    i += words;
                }
                s = end;
            }
        }
        p.at.resize(i, 0);
        p.at.push(s);
        s += 1;
        i += 1;
    }
    p.at.resize(text.len(), 0);
    p.end = s;
    Some(p)
}

/// What is drawn as a space or the end of a line with none in the copy: the edge of a table's cell, `<br>`.
fn is_an_edge(mark: &[char]) -> bool {
    mark == ['|'] || mark.starts_with(&['<', 'b', 'r'])
}

/// The place and both texts without what the copy hasn't (`Drawn`), in the answer as well. `None` when the
/// answer changed any of it: there's nowhere to change it.
fn put_right(placed: Placed, copy: &[char], was: Vec<char>, now: Vec<char>) -> Option<(Placed, Vec<char>, Vec<char>)> {
    if placed.drawn.is_empty() {
        return Some((placed, was, now));
    }
    let lines = |t: &[char]| t.split(|c| *c == '\n').map(|l| l.iter().collect::<String>().trim().to_string()).collect::<Vec<_>>();
    let (mut right, mut now) = (was.clone(), now);
    for drawn in placed.drawn.iter().rev() {
        match drawn {
            Drawn::Label(at) => {
                right.drain(at.clone());
                let name: String = was[at.clone()].iter().collect::<String>().trim().into();
                let same = |t: &[char]| lines(t).iter().filter(|l| **l == name).count();
                let nth = same(&was[..at.start]);
                if same(&was) != same(&now) {
                    return None;
                }
                let line = lines(&now).iter().enumerate().filter(|(_, l)| **l == name).nth(nth)?.0;
                let from = std::iter::once(0).chain(now.iter().enumerate().filter(|(_, c)| **c == '\n').map(|(i, _)| i + 1)).nth(line)?;
                let to = now[from..].iter().position(|c| *c == '\n').map_or(now.len(), |n| from + n);
                now.drain(from..now[to..].iter().position(|c| !is_space(*c)).map_or(now.len(), |n| to + n));
            }
            Drawn::Joined(at) => right.insert(*at, ' '),
        }
    }
    // Its cells stand apart in the answer too, and each has to be in it as it was.
    for word in words(&was) {
        let mut apart: Vec<char> = was[word.clone()].to_vec();
        for drawn in placed.drawn.iter().rev() {
            if let Drawn::Joined(at) = drawn && word.contains(at) {
                apart.insert(at - word.start, ' ');
            }
        }
        if apart.len() == word.len() {
            continue;
        }
        for w in words(&now).into_iter().rev().filter(|w| now[w.clone()] == was[word.clone()]).collect::<Vec<_>>() {
            now.splice(w, apart.iter().copied());
        }
        let cells = |t: &[char]| {
            let (all, cells) = (words(t), words(&apart));
            all.windows(cells.len()).filter(|some| some.iter().zip(&cells).all(|(a, b)| t[a.clone()] == apart[b.clone()])).count()
        };
        if cells(&now) != cells(&right) {
            return None;
        }
    }
    let placed = place(copy, placed.start, &right).and_then(|p| to_line_end(copy, p)).filter(|p| p.drawn.is_empty())?;
    Some((placed, right, now))
}

/// Where the next cell of a table's row begins, from the end of one.
fn next_cell(copy: &[char], s: usize) -> Option<usize> {
    let line = copy[..s].iter().rposition(|c| *c == '\n').map_or(0, |i| i + 1);
    let blank = |c: char| c != '\n' && is_space(c);
    if copy[line..s].iter().find(|c| !blank(**c)) != Some(&'|') {
        return None;
    }
    let next = copy[s..].iter().position(|c| *c != '|' && !blank(*c)).map(|n| s + n)?;
    copy[s..next].contains(&'|').then_some(next)
}

/// How much of what's `ahead` is a label over what follows the hidden mark, with the end of its line.
fn label(copy: &[char], mark: Range<usize>, ahead: &[char]) -> Option<usize> {
    const LONGEST: usize = 30;
    let end = ahead.iter().take(LONGEST + 1).position(|c| *c == '\n')?;
    let next = ahead[end..].iter().position(|c| !is_space(*c)).map(|n| end + n)?;
    let (said, own) = (&ahead[..end], &copy[mark.clone()]);
    let line = |t: &[char]| t.iter().skip_while(|c| is_space(**c)).take_while(|c| **c != '\n').copied().collect::<Vec<_>>();
    let is_one = if own.starts_with(&['`'; 3]) || own.starts_with(&['~'; 3]) {
        // The code itself comes after it, or what was read of its first line.
        let (code, after) = (line(&copy[mark.end..]), line(&ahead[next..]));
        own.iter().any(|c| c.is_alphabetic()) && code != said && !after.is_empty()
            && (after == code || next + after.len() == ahead.len() && code.starts_with(&after))
    } else {
        let kind: String = own.iter().filter(|c| !matches!(c, '[' | '!' | ']' | '+' | '-')).collect();
        own.starts_with(&['[', '!']) && line(&copy[mark.end..]) != said && copy.get(mark.end) == Some(&'\n')
            && said.iter().collect::<String>().trim().to_lowercase() == kind.to_lowercase()
    };
    is_one.then_some(next)
}

/// Whether what's hidden there is a whole line, which may be drawn as an empty one: `---`.
fn is_a_line(copy: &[char], h: &Range<usize>) -> bool {
    copy.get(h.end).is_none_or(|c| *c == '\n') && copy[..h.start].iter().rev().take_while(|c| **c != '\n').all(|c| is_space(*c))
}

/// The same, when nothing but hidden marks follows it in its last line.
fn to_line_end(copy: &[char], mut p: Placed) -> Option<Placed> {
    while p.end < copy.len() && copy[p.end] != '\n' {
        if is_space(copy[p.end]) || unseen(copy[p.end]) {
            p.end += 1;
        } else {
            let end = hidden(copy, p.end, &[])?;
            p.hidden.push(p.end..end);
            p.end = end;
        }
    }
    Some(p)
}

/// The end of what such an editor holds at `s` and may not show: Markdown's marks, a link's address.
/// `ahead`: what was read from here on.
fn hidden(copy: &[char], s: usize, ahead: &[char]) -> Option<usize> {
    let ch = |i: usize| copy.get(i).copied();
    let is = |i: usize, mark: &str| mark.chars().enumerate().all(|(n, c)| ch(i + n) == Some(c));
    let len = |mark: &str| mark.chars().count();
    let line_end = copy[s..].iter().position(|c| *c == '\n').map_or(copy.len(), |n| s + n);
    let past = |from: usize, to: usize, mark: &str| (from..to).find(|&i| is(i, mark)).map(|i| i + len(mark));
    let line = copy[..s].iter().rposition(|c| *c == '\n').map_or(0, |i| i + 1);
    let first = copy[line..s].iter().all(|c| is_space(*c) || unseen(*c) || *c == '>');
    let rest = &copy[s..line_end];
    let c = ch(s)?;
    if first {
        // Properties at the top of a note.
        if s == 0 && rest == ['-', '-', '-'] {
            let mut at = line_end;
            while at < copy.len() {
                let end = copy[at + 1..].iter().position(|c| *c == '\n').map_or(copy.len(), |n| at + 1 + n);
                if copy[at + 1..end] == ['-', '-', '-'] {
                    return Some(end);
                }
                at = end;
            }
        }
        // A line drawn across, and the line under a table's head.
        let rule = |c: char| rest.iter().filter(|x| **x == c).count() >= 3 && rest.iter().all(|x| *x == c || is_space(*x));
        if rule('-') || rule('*') || rule('_') || c == '|' && rest.contains(&'-') && rest.iter().all(|x| matches!(x, '|' | ':' | '-') || is_space(*x)) {
            return Some(line_end);
        }
        // The fences round code, with the code's language, which may be shown.
        if is(s, "```") || is(s, "~~~") {
            let marks = rest.iter().take_while(|x| **x == c).count();
            let name: Vec<char> = rest[marks..].iter().copied().filter(|x| !is_space(*x)).collect();
            return Some(if !name.is_empty() && ahead.starts_with(&name) { s + marks } else { line_end });
        }
        if c == '#' {
            let marks = rest.iter().take_while(|x| **x == '#').count();
            return (marks <= 6 && ch(s + marks).is_none_or(is_space)).then_some(s + marks);
        }
        if matches!(c, '-' | '+') && ch(s + 1).is_none_or(is_space) {
            return Some(s + 1);
        }
        if c.is_ascii_digit() {
            let end = (s..=line_end).find(|&i| !ch(i).is_some_and(|c| c.is_ascii_digit()))?;
            return (matches!(ch(end), Some('.' | ')')) && ch(end + 1).is_none_or(is_space)).then_some(end + 1);
        }
        // A callout's kind.
        if is(s, "[!") {
            let end = past(s, line_end, "]")?;
            return Some(if matches!(ch(end), Some('+' | '-')) { end + 1 } else { end });
        }
    }
    match c {
        // ![[picture.png]] and ![words](address)
        '!' if ch(s + 1) == Some('[') => past(s, line_end, if ch(s + 2) == Some('[') { "]]" } else { ")" }),
        '[' if is(s, "[[") => {
            let close = past(s, line_end, "]]")?;
            Some(past(s, close, "|").unwrap_or(s + 2))
        }
        // A task's box: "[ ] " and "[x] ".
        '[' if ch(s + 2) == Some(']') && ch(s + 3).is_none_or(is_space) => Some(s + 3),
        // A footnote's sign.
        '^' if s > 0 && ch(s - 1) == Some('[') => Some(s + 1),
        ']' if is(s, "]]") => Some(s + 2),
        ']' if ch(s + 1) == Some('(') => address_end(copy, s + 1, line_end),
        // "[^1]: " at the start of the footnote itself.
        ':' if s > 0 && ch(s - 1) == Some(']') && is(line, "[^") => Some(s + 1),
        '%' if is(s, "%%") => past(s + 2, copy.len(), "%%"),
        '$' if is(s, "$$") => past(s + 2, copy.len(), "$$"),
        '$' if ch(s + 1).is_some_and(|c| !is_space(c)) => past(s + 1, line_end, "$"),
        '<' if is(s, "<!--") => past(s, copy.len(), "-->"),
        '<' if ch(s + 1).is_some_and(|c| c.is_ascii_alphabetic() || c == '/') => past(s, line_end, ">"),
        '*' | '_' | '~' | '=' | '`' | '[' | ']' | '\\' | '|' => Some(s + 1),
        '>' if first => Some(folded(copy, line, ahead).unwrap_or(s + 1)),
        _ => None,
    }
}

/// The end of a folded callout ("> [!note]- Its name"), from its second line: only its name is drawn.
fn folded(copy: &[char], line: usize, ahead: &[char]) -> Option<usize> {
    let quoted = |from: usize| copy.get(from) == Some(&'>');
    let end_of = |from: usize| copy[from..].iter().position(|c| *c == '\n').map_or(copy.len(), |n| from + n);
    let words = |from: usize, to: usize| copy[from..to].iter().copied().skip_while(|c| *c == '>' || is_space(*c)).collect::<Vec<_>>();
    if !quoted(line) || line == 0 {
        return None;
    }
    let mut top = line;
    while top > 0 {
        let before = copy[..top - 1].iter().rposition(|c| *c == '\n').map_or(0, |i| i + 1);
        if !quoted(before) {
            break;
        }
        top = before;
    }
    let name = words(top, end_of(top));
    let kind = name.iter().position(|c| *c == ']')?;
    // Open, its first words are drawn.
    let own: Vec<char> = words(line, end_of(line)).into_iter().take_while(|c| c.is_alphanumeric()).collect();
    if top == line || !name.starts_with(&['[', '!']) || name.get(kind + 1) != Some(&'-') || own.is_empty() || ahead.starts_with(&own) {
        return None;
    }
    let mut end = end_of(line);
    while quoted(end + 1) {
        end = end_of(end + 1);
    }
    Some(end)
}

/// Past the `)` that closes the `(` at `open`.
fn address_end(copy: &[char], open: usize, line_end: usize) -> Option<usize> {
    let mut deep = 0;
    (open..line_end).find(|&i| {
        deep += match copy[i] { '(' => 1, ')' => -1, _ => 0 };
        deep == 0
    }).map(|i| i + 1)
}

/// The parts of a source that say where a link goes: the name of a note in `[[ ]]`, what's in `( )` after a
/// link's words. Another word there is another page, so they're never changed, shown or not.
fn address_ranges(t: &[char]) -> Vec<Range<usize>> {
    let mut out = vec![];
    let mut i = 0;
    let mut line_end = None;
    while i + 1 < t.len() {
        // Looked for once a line: a note may hold one of millions of characters.
        let line_end = match line_end {
            Some(end) if end >= i => end,
            _ => *line_end.insert(t[i..].iter().position(|c| *c == '\n').map_or(t.len(), |n| i + n)),
        };
        if t[i] == '[' && t[i + 1] == '['
            && let Some(close) = (i + 2..line_end).find(|&k| t[k] == ']' && t.get(k + 1) == Some(&']'))
        {
            let end = (i + 2..close).find(|&k| t[k] == '|').unwrap_or(close);
            out.push(i + 2..end);
            i = end;
        } else if t[i] == ']' && t[i + 1] == '('
            && let Some(end) = address_end(t, i + 1, line_end)
        {
            out.push(i + 2..end - 1);
            i = end;
        } else {
            i += 1;
        }
    }
    out
}

fn addresses(t: &str) -> Vec<String> {
    let t = chars(t);
    address_ranges(&t).into_iter().map(|r| t[r].iter().collect()).collect()
}

// MARK: - What the hidden marks do

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mark {
    Opens,
    Closes,
    /// Belongs to the character after it: `\*`.
    Escapes,
    /// Stands by itself: a list's sign, an edge of a table, a picture.
    Alone,
}

/// Each hidden mark (neighbours of one kind as one), and whether it opens a look or closes one. Marks
/// that are no pair in their line do nothing, and neither do those with a space on their inner side.
fn marks(copy: &[char], hidden: &[Range<usize>]) -> Vec<(Range<usize>, Mark)> {
    let pairs = |c: char| matches!(c, '*' | '_' | '~' | '=' | '`');
    let mut out: Vec<(Range<usize>, Mark)> = vec![];
    for h in hidden {
        let c = copy[h.start];
        let one = h.len() == 1 && pairs(c);
        match out.last_mut() {
            Some((last, _)) if one && last.end == h.start && copy[last.clone()].iter().all(|x| *x == c) => last.end = h.end,
            _ => out.push((h.clone(), Mark::Alone)),
        }
    }
    // Open ones: which mark, how many signs of it are still open, which entry of `out`.
    let mut open: Vec<(char, usize, usize)> = vec![];
    let mut last_end = 0;
    for i in 0..out.len() {
        let r = out[i].0.clone();
        if i == 0 || copy[last_end..r.start].contains(&'\n') {
            for (_, _, k) in open.drain(..) {
                out[k].1 = Mark::Alone;
            }
        }
        last_end = r.end;
        let c = copy[r.start];
        let text = &copy[r.clone()];
        let solid = |c: Option<&char>| c.is_some_and(|c| !is_space(*c));
        out[i].1 = if text.iter().all(|x| pairs(*x)) {
            let before = open.clone();
            let mut left = r.len();
            if solid(r.start.checked_sub(1).and_then(|k| copy.get(k))) {
                while let Some(top) = open.last_mut().filter(|t| t.0 == c && left > 0) {
                    let n = top.1.min(left);
                    top.1 -= n;
                    left -= n;
                    if top.1 == 0 {
                        open.pop();
                    }
                }
            }
            if left == 0 {
                Mark::Closes
            } else {
                open = before;
                if solid(copy.get(r.end)) {
                    open.push((c, r.len(), i));
                    Mark::Opens
                } else {
                    Mark::Alone
                }
            }
        } else if text == ['['] || text.starts_with(&['[', '[']) {
            open.push(('[', 1, i));
            Mark::Opens
        } else if c == ']' {
            match open.iter().rposition(|o| o.0 == '[') {
                Some(k) => {
                    for (_, _, k) in open.drain(k..).skip(1) {
                        out[k].1 = Mark::Alone;
                    }
                    Mark::Closes
                }
                None => Mark::Alone,
            }
        } else if c == '\\' {
            Mark::Escapes
        } else {
            Mark::Alone
        };
    }
    for (_, _, k) in open {
        out[k].1 = Mark::Alone;
    }
    out
}

// MARK: - Making it

struct Making<'a> {
    copy: &'a [char],
    was: &'a [char],
    now: &'a [char],
    placed: &'a Placed,
    old: Vec<Range<usize>>,
    new: Vec<Range<usize>>,
    marks: Vec<(Range<usize>, Mark)>,
    address: Vec<bool>,
    /// What goes in before each character of the copy, and at its end.
    put: Vec<String>,
    gone: Vec<bool>,
}

impl<'a> Making<'a> {
    fn new(copy: &'a [char], was: &'a [char], now: &'a [char], placed: &'a Placed) -> Self {
        let mut address = vec![false; copy.len()];
        address_ranges(copy).into_iter().for_each(|r| address[r].fill(true));
        Making { copy, was, now, placed, old: words(was), new: words(now), marks: marks(copy, &placed.hidden), address,
            put: vec![String::new(); copy.len() + 1], gone: vec![false; copy.len()] }
    }

    fn make(mut self) -> Option<String> {
        let pairs = pair_up(self.was, &self.old, self.now, &self.new)?;
        let mut last: Option<(usize, usize)> = None;
        for pair in pairs.into_iter().map(Some).chain([None]) {
            self.between(last, pair)?;
            if let Some((i, j)) = pair {
                self.word(i, j)?;
            }
            last = pair;
        }
        let mut out = String::with_capacity(self.copy.len() + 64);
        for (i, c) in self.copy.iter().enumerate() {
            out.push_str(&self.put[i]);
            if !self.gone[i] {
                out.push(*c);
            }
        }
        out.push_str(&self.put[self.copy.len()]);
        Some(out)
    }

    fn old_gap(&self, i: usize) -> &'a [char] {
        &self.was[self.old[i - 1].end..self.old[i].start]
    }

    fn new_gap(&self, j: usize) -> &'a [char] {
        &self.now[self.new[j - 1].end..self.new[j].start]
    }

    /// Everything between two words that stay, or before the first or after the last of them: the spaces,
    /// and words that come or go.
    fn between(&mut self, last: Option<(usize, usize)>, next: Option<(usize, usize)>) -> Option<()> {
        let old = last.map_or(0, |l| l.0 + 1)..next.map_or(self.old.len(), |n| n.0);
        let new = last.map_or(0, |l| l.1 + 1)..next.map_or(self.new.len(), |n| n.1);
        match (old.is_empty(), new.is_empty()) {
            (true, true) => match (last, next) {
                (Some(_), Some((i, j))) => self.gap(i, self.new_gap(j)),
                _ => Some(()),
            },
            (true, false) => {
                let text: String = self.now[self.new[new.start].start..self.new[new.end - 1].end].iter().collect();
                let end = last.map(|(i, _)| self.placed.at[self.old[i].end - 1]);
                let begin = next.map(|(i, _)| self.placed.at[self.old[i].start]);
                let before = last.map(|_| self.new_gap(new.start));
                let after = next.map(|(_, j)| self.new_gap(j));
                let string = |g: &[char]| g.iter().collect::<String>();
                match (last, next) {
                    (None, None) => None,
                    (Some(_), None) => self.put_after(end?, &(string(before?) + &text)),
                    (None, Some(_)) => self.put_before(begin?, &(text + &string(after?))),
                    (Some(_), Some((i, _))) => {
                        let (before, after) = (before?, after?);
                        let lines = lines_in(self.old_gap(i));
                        if lines_in(after) == 0 && lines_in(before) == lines && lines > 0 {
                            // The first words of a line.
                            self.gap(i, before)?;
                            return self.put_before(begin?, &(text + &string(after)));
                        }
                        if lines > 0 && lines_in(before) > 0 {
                            // A line of its own: where the one before it ends.
                            let end = self.after(end?)?;
                            if self.placed.gaps[i].start != end || lines_in(&self.copy[self.placed.gaps[i].clone()]) == 0 {
                                return None;
                            }
                        }
                        self.put_after(end?, &(string(before) + &text))?;
                        self.gap(i, after)
                    }
                }
            }
            (false, true) => self.take_out(old, last, next),
            // Words that go and words that come are pairs.
            (false, false) => None,
        }
    }

    fn take_out(&mut self, old: Range<usize>, last: Option<(usize, usize)>, next: Option<(usize, usize)>) -> Option<()> {
        for i in old.clone() {
            for k in self.old[i].clone() {
                self.remove(self.placed.at[k])?;
            }
        }
        // The spaces round them and between them.
        let gaps: Vec<usize> = (old.start.max(1)..(old.end + 1).min(self.old.len())).collect();
        let whole_lines = gaps.iter().any(|&i| lines_in(self.old_gap(i)) > 0);
        let from = last.map_or(self.placed.start, |(i, _)| self.placed.at[self.old[i].end - 1]);
        let to = next.map_or(self.placed.end, |(i, _)| self.placed.at[self.old[i].start]);
        if whole_lines && self.hides_in(from..to) {
            // A list's sign or a heading's would be left with no words, or with others'.
            return None;
        }
        let (Some(_), Some((n, j))) = (last, next) else {
            gaps.iter().for_each(|&i| self.clear(self.placed.gaps[i].clone()));
            return Some(());
        };
        let new = self.new_gap(j);
        let (a, b) = (old.start, n);
        let (first, second) = (lines_in(self.old_gap(a)), lines_in(self.old_gap(b)));
        let keep = if first == second {
            // The spaces that stand outside the marks the words stood in.
            let beside_first = self.placed.gaps[a].end == self.placed.at[self.old[old.start].start];
            let beside_second = self.placed.gaps[b].start == self.placed.at[self.old[old.end - 1].end - 1] + 1;
            if !beside_first && beside_second { a } else { b }
        } else if lines_in(new) == second || second > first && lines_in(new) != first { b } else { a };
        gaps.iter().filter(|i| **i != keep).for_each(|&i| self.clear(self.placed.gaps[i].clone()));
        self.gap(keep, new)
    }

    /// The spaces before word `i` made what the answer has there. The copy's own may be others than were
    /// read (an empty line more, an indent), and those stay.
    fn gap(&mut self, i: usize, new: &[char]) -> Option<()> {
        let old = self.old_gap(i);
        if old == new {
            return Some(());
        }
        let range = self.placed.gaps[i].clone();
        let (from, to) = (self.placed.at[self.old[i - 1].end - 1], self.placed.at[self.old[i].start]);
        if lines_in(old) > 0 && lines_in(new) > 0 && self.placed.hidden.iter().any(|h| h.start > from && h.end <= to && is_a_line(self.copy, h)) {
            // The line that isn't drawn has its own ends round it.
            return Some(());
        }
        let own = &self.copy[range.clone()];
        let (had, want, has) = (lines_in(old), lines_in(new), lines_in(own));
        let edge = |g: &[char], end: bool| -> String {
            let line = |c: &&char| **c != '\n';
            if end { let mut t: Vec<char> = g.iter().rev().take_while(line).copied().collect(); t.reverse(); t.into_iter().collect() } else { g.iter().take_while(line).collect() }
        };
        let text = if own == old {
            new.iter().collect()
        } else if had == want && has == 0 {
            if want == 0 && !own.is_empty() { new.iter().collect() } else { return Some(()) }
        } else if want == 0 || had == 0 {
            if (want == 0) != (has > 0) || has > 0 && had == 0 {
                return None;
            }
            new.iter().collect()
        } else if has == 0 {
            return None;
        } else {
            let of = |end: bool| if edge(old, end) == edge(new, end) { edge(own, end) } else { edge(new, end) };
            let middle: String = if had == want {
                let from = own.iter().position(|c| *c == '\n')?;
                own[from..=own.iter().rposition(|c| *c == '\n')?].iter().collect()
            } else {
                "\n".repeat((has + want).saturating_sub(had).max(1))
            };
            of(false) + &middle + &of(true)
        };
        // Lines put together or cut in two: not when something hidden belongs to one of them.
        if (want == 0) != (had == 0) {
            if self.hides_in(from..to) || want > 0 && self.placed.hidden.iter().any(|h| self.copy[h.clone()] == ['|']) {
                return None;
            }
        }
        self.clear(range.clone());
        self.put[range.start].push_str(&text);
        Some(())
    }

    /// One word made another. Its marks stay round it; signs that come at its ends ("big," for "big")
    /// stand outside them.
    fn word(&mut self, i: usize, j: usize) -> Option<()> {
        let (old, new) = (self.old[i].clone(), self.new[j].clone());
        let (was, now) = (&self.was[old.clone()], &self.now[new]);
        if was == now {
            return Some(());
        }
        let inner = |w: &[char]| Some(w.iter().position(|c| c.is_alphanumeric())?..w.iter().rposition(|c| c.is_alphanumeric())? + 1);
        let (Some(a), Some(b)) = (inner(was), inner(now)) else { return self.part(old.clone(), now, old, Beside::Inside) };
        let at = |r: Range<usize>| old.start + r.start..old.start + r.end;
        let core = at(a.clone());
        self.part(at(0..a.start), &now[..b.start], old.clone(), Beside::Next)?;
        self.part(core.clone(), &now[b.clone()], core, Beside::Inside)?;
        self.part(at(a.end..was.len()), &now[b.end..], old, Beside::Last)
    }

    /// `old` of what was read made `new`, touching only what differs. `of`: the word it's in.
    fn part(&mut self, old: Range<usize>, new: &[char], of: Range<usize>, beside: Beside) -> Option<()> {
        let was = &self.was[old.clone()];
        let same = was.iter().zip(new).take_while(|(a, b)| a == b).count();
        let end = was[same..].iter().rev().zip(new[same..].iter().rev()).take_while(|(a, b)| a == b).count();
        let (old, new) = (old.start + same..old.end - end, &new[same..new.len() - end]);
        let text: String = new.iter().collect();
        if !old.is_empty() {
            for k in old.clone() {
                self.remove(self.placed.at[k])?;
            }
            self.put[self.placed.at[old.start]].push_str(&text);
            return Some(());
        }
        if text.is_empty() {
            return Some(());
        }
        let last = (old.start > of.start).then(|| self.placed.at[old.start - 1]);
        let next = (old.start < of.end).then(|| self.placed.at[old.start]);
        match (beside, last, next) {
            (Beside::Next, _, Some(next)) => self.put_before(next, &text),
            (Beside::Last, Some(last), _) => self.put_after(last, &text),
            // Inside the word's own marks, unless it's an address: then beside it.
            (_, Some(last), _) if self.address[last] => self.put_after(last, &text),
            (_, Some(last), _) => {
                self.put[last + 1].push_str(&text);
                Some(())
            }
            (_, None, Some(next)) if self.address[next] => self.put_before(next, &text),
            (_, None, Some(next)) => {
                self.put[next].push_str(&text);
                Some(())
            }
            _ => None,
        }
    }

    fn remove(&mut self, s: usize) -> Option<()> {
        self.gone[s] = true;
        (!self.address[s]).then_some(())
    }

    fn clear(&mut self, r: Range<usize>) {
        self.gone[r].fill(true);
    }

    /// Behind the character at `s`, and behind the marks that close there. `None`: in an address.
    fn after(&self, s: usize) -> Option<usize> {
        let mut p = s + 1;
        while let Some((r, _)) = self.marks.iter().find(|(r, m)| r.start == p && *m == Mark::Closes) {
            p = r.end;
        }
        (!self.address[s] || p > s + 1).then_some(p)
    }

    fn put_after(&mut self, s: usize, text: &str) -> Option<()> {
        let p = self.after(s)?;
        self.put[p].push_str(text);
        Some(())
    }

    /// The same before it, and before the marks that open there.
    fn put_before(&mut self, s: usize, text: &str) -> Option<()> {
        let mut p = s;
        while let Some((r, _)) = self.marks.iter().find(|(r, m)| r.end == p && matches!(m, Mark::Opens | Mark::Escapes)) {
            p = r.start;
        }
        if self.address[s] && p == s {
            return None;
        }
        self.put[p].push_str(text);
        Some(())
    }

    fn hides_in(&self, r: Range<usize>) -> bool {
        self.placed.hidden.iter().any(|h| h.start >= r.start && h.end <= r.end && !unseen(self.copy[h.start]))
    }
}

/// Where words that come in at a word's edge go.
#[derive(Clone, Copy)]
enum Beside {
    Inside,
    /// Outside the marks of the character before them, or after them.
    Last,
    Next,
}

/// Which old word each new one is, in order: the same ones first, the likest between them.
/// `None`: too much of it to tell.
fn pair_up(was: &[char], old: &[Range<usize>], now: &[char], new: &[Range<usize>]) -> Option<Vec<(usize, usize)>> {
    let same = |i: usize, j: usize| was[old[i].clone()] == now[new[j].clone()];
    let least = old.len().min(new.len());
    let head = (0..least).take_while(|&i| same(i, i)).count();
    let tail = (0..least - head).take_while(|&k| same(old.len() - 1 - k, new.len() - 1 - k)).count();
    let (n, m) = (old.len() - head - tail, new.len() - head - tail);
    if (n + 1) * (m + 1) > 9_000_000 || n > 60_000 || m > 60_000 {
        return None;
    }
    let mut common = vec![0u16; (n + 1) * (m + 1)];
    let at = |i: usize, j: usize| i * (m + 1) + j;
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            common[at(i, j)] = if same(head + i, head + j) { common[at(i + 1, j + 1)] + 1 } else { common[at(i + 1, j)].max(common[at(i, j + 1)]) };
        }
    }
    let mut out: Vec<(usize, usize)> = (0..head).map(|i| (i, i)).collect();
    let (mut i, mut j, mut from) = (0, 0, (0, 0));
    loop {
        let done = i == n || j == m;
        if done || same(head + i, head + j) && common[at(i, j)] == common[at(i + 1, j + 1)] + 1 {
            let to = if done { (n, m) } else { (i, j) };
            out.extend(likest(&|a, b| unlike(&was[old[a].clone()], &now[new[b].clone()]), head + from.0..head + to.0, head + from.1..head + to.1)?);
            if done {
                break;
            }
            out.push((head + i, head + j));
            (i, j) = (i + 1, j + 1);
            from = (i, j);
        } else if common[at(i + 1, j)] >= common[at(i, j + 1)] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out.extend((0..tail).rev().map(|k| (old.len() - 1 - k, new.len() - 1 - k)));
    Some(out)
}

fn likest(unlike: &impl Fn(usize, usize) -> f32, old: Range<usize>, new: Range<usize>) -> Option<Vec<(usize, usize)>> {
    // Two words that go and come cost more than any one that changes, so those are always pairs.
    const GAP: f32 = 0.6;
    let (n, m) = (old.len(), new.len());
    if n == 0 || m == 0 {
        return Some(vec![]);
    }
    if n * m > 200_000 {
        return None;
    }
    let mut unlikes = vec![0f32; n * m];
    (0..n * m).for_each(|k| unlikes[k] = unlike(old.start + k / m, new.start + k % m));
    let mut cost = vec![vec![0f32; m + 1]; n + 1];
    for i in (0..=n).rev() {
        for j in (0..=m).rev() {
            cost[i][j] = match (i < n, j < m) {
                (false, false) => 0.0,
                (true, false) => cost[i + 1][j] + GAP,
                (false, true) => cost[i][j + 1] + GAP,
                (true, true) => (cost[i + 1][j + 1] + unlikes[i * m + j]).min(cost[i + 1][j] + GAP).min(cost[i][j + 1] + GAP),
            };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, vec![]);
    while i < n && j < m {
        if cost[i][j] == cost[i + 1][j + 1] + unlikes[i * m + j] {
            out.push((old.start + i, new.start + j));
            (i, j) = (i + 1, j + 1);
        } else if cost[i][j] == cost[i + 1][j] + GAP {
            i += 1;
        } else {
            j += 1;
        }
    }
    Some(out)
}

// MARK: - The proof

/// Whether `out` is `copy` with the answer in it and nothing else changed: read again where it was read,
/// it says the answer, word for word and line for line; every hidden mark is still there and does what it
/// did, round some words if it was; every link goes where it went; and what's before and after is the same.
fn proven(copy: &[char], was: &[char], placed: &Placed, out: &[char], now: &[char]) -> bool {
    let rest = copy.len() - placed.end;
    if out.len() < placed.start + rest || out[..placed.start] != copy[..placed.start] || out[out.len() - rest..] != copy[placed.end..] {
        return false;
    }
    let Some(again) = place(out, placed.start, now).and_then(|p| to_line_end(out, p)) else { return false };
    let said = |t: &[char], p: &Placed| marks(t, &p.hidden).into_iter().map(|(r, m)| (t[r].to_vec(), m)).collect::<Vec<_>>();
    let links = |t: &[char]| address_ranges(t).into_iter().map(|r| t[r].to_vec()).collect::<Vec<_>>();
    let (before, after) = (off(copy, was, placed), off(out, now, &again));
    let empty = |t: &[char], p: &Placed| marks(t, &p.hidden).windows(2)
        .filter(|w| w[0].1 == Mark::Opens && w[1].1 == Mark::Closes && t[w[0].0.end..w[1].0.start].iter().all(|c| is_space(*c))).count();
    out.len() - again.end == rest && said(copy, placed) == said(out, &again) && empty(out, &again) <= empty(copy, placed) && links(copy) == links(out) && (0..3).all(|k| after[k] <= before[k])
}

/// In how many places the copy has no space where the text has one, no line break, or another number of
/// them. Some were read that way (a table's cells), and no more may be after.
fn off(copy: &[char], text: &[char], p: &Placed) -> [usize; 3] {
    let words = words(text);
    let mut out = [0; 3];
    for two in words.windows(2) {
        let between = p.at[two[0].end - 1] + 1..p.at[two[1].start];
        let line = p.hidden.iter().any(|h| between.contains(&h.start) && is_a_line(copy, h));
        let own: Vec<char> = between
            .filter(|s| !p.hidden.iter().any(|h| h.contains(s))).map(|s| copy[s]).collect();
        let (want, has) = (lines_in(&text[two[0].end..two[1].start]), lines_in(&own));
        out[0] += !own.iter().any(|c| is_space(*c)) as usize;
        out[1] += ((want > 0) != (has > 0)) as usize;
        out[2] += (want != has && !(line && want > 0)) as usize;
    }
    out
}

// MARK: - Numbers

/// Whether Obsidian would give a list in this text other numbers on the way in: it counts on from each
/// list's first number, across empty lines and quotes, in comments too, but not in code, and a heading,
/// a line across, a piece of code or other words after an empty line end a list (tried by hand in
/// Obsidian on Windows, 2026-12-29). Where it wasn't tried, a list goes on: that way nothing is pasted.
pub fn renumbered(t: &str) -> bool {
    struct Item {
        quotes: usize,
        /// Where its words begin.
        words: usize,
        number: Option<u64>,
    }
    let mut lists: Vec<Item> = vec![];
    let mut code: Option<String> = None;
    let mut empty = false;
    for line in t.lines() {
        let quotes = line.chars().take_while(|c| *c == '>' || is_space(*c)).filter(|c| *c == '>').count();
        let own = if quotes > 0 { let own = line.trim_start_matches(|c| c == '>' || is_space(c)); &line[line[..line.len() - own.len()].rfind('>').map_or(0, |i| i + 1)..] } else { line };
        let own = if quotes > 0 { own.strip_prefix(' ').unwrap_or(own) } else { own };
        let words = own.trim_start();
        let indent = own[..own.len() - words.len()].chars().map(|c| if c == '\t' { 4 } else { 1 }).sum::<usize>();
        let fence: String = words.chars().take_while(|c| words.starts_with(*c) && matches!(c, '`' | '~')).collect();
        if let Some(open) = &code {
            if fence.starts_with(open.as_str()) && fence.len() == words.trim_end().len() {
                code = None;
            }
            continue;
        }
        if words.is_empty() {
            empty = true;
            continue;
        }
        let after_empty = std::mem::take(&mut empty);
        let inside = |i: &Item| i.quotes < quotes || i.quotes == quotes && indent >= i.words;
        let across = ['-', '*', '_'].iter().any(|m| words.matches(*m).count() >= 3 && words.chars().all(|c| c == *m || is_space(c)));
        let hashes = words.chars().take_while(|c| *c == '#').count();
        if fence.len() >= 3 {
            lists.retain(inside);
            code = Some(fence);
        } else if across || (1..=6).contains(&hashes) && words[hashes..].chars().next().is_none_or(is_space) {
            lists.retain(inside);
        } else if let Some((number, sign)) = list_sign(words) {
            // The one before it in the same list, past everything that's deeper.
            let mut before = None;
            while lists.last().is_some_and(|i| !inside(i)) {
                before = lists.pop().filter(|i| i.quotes == quotes);
            }
            if let (Some(n), Some(Item { number: Some(last), .. })) = (number, &before) {
                if last.checked_add(1) != Some(n) {
                    return true;
                }
            }
            lists.push(Item { quotes, words: indent + sign, number });
        } else if after_empty {
            lists.retain(inside);
        }
    }
    false
}

/// The number of a list's line, if it has one, and how long its sign is with the space after it.
fn list_sign(words: &str) -> Option<(Option<u64>, usize)> {
    let digits = words.chars().take_while(char::is_ascii_digit).count();
    let mut rest = words[digits..].chars();
    let sign = rest.next()?;
    let signed = if digits > 0 { matches!(sign, '.' | ')') } else { matches!(sign, '-' | '*' | '+') };
    (signed && rest.next().is_none_or(is_space)).then(|| (words[..digits].parse().ok(), digits + 2)) // dropped: a bullet has no number
}

#[cfg(test)]
#[path = "source_tests.rs"]
mod tests;
