//! What the panel shows, without any drawing: the word diff (`WordDiff`), the footer's rules
//! (`PanelFooter`) and the made-up states the Swift app draws for its design check
//! (`PanelStates`), ported from IrisCore so both apps draw the same states from the same rules.

use std::borrow::Cow;
use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

/// A piece of the answer against the draft.
#[derive(Clone, Debug, PartialEq)]
pub enum Seg {
    Same(String),
    Removed(String),
    Added(String),
}

impl Seg {
    pub fn text(&self) -> &str {
        match self {
            Seg::Same(s) | Seg::Removed(s) | Seg::Added(s) => s,
        }
    }
}

fn is_word_cluster(g: &str) -> bool {
    g.chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_')
}

fn is_space_cluster(g: &str) -> bool {
    !g.is_empty() && g.chars().all(char::is_whitespace)
}

/// `WordDiff.tokenize`: whitespace runs, words (keeping apostrophes: "it's", "don’t" and Unicode
/// combining marks / Devanagari matras), `{{n}}` placeholders, and single extended grapheme clusters.
pub fn tokenize(text: &str) -> Vec<String> {
    let clusters: Vec<&str> = text.graphemes(true).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < clusters.len() {
        let g = clusters[i];
        let start = i;
        if is_space_cluster(g) {
            while i < clusters.len() && is_space_cluster(clusters[i]) {
                i += 1;
            }
        } else if is_word_cluster(g) {
            loop {
                while i < clusters.len() && is_word_cluster(clusters[i]) {
                    i += 1;
                }
                if i + 1 < clusters.len()
                    && (clusters[i] == "'" || clusters[i] == "’")
                    && is_word_cluster(clusters[i + 1])
                {
                    i += 1;
                    continue;
                }
                break;
            }
        } else if g == "{" && placeholder_len(&clusters[i..]).is_some() {
            i += placeholder_len(&clusters[i..]).unwrap();
        } else {
            i += 1;
        }
        out.push(clusters[start..i].concat());
    }
    out
}

/// `text` as the pieces a fix is made of: `tokenize`, with a number in one piece. Cut at its comma, the
/// comma of "1,000,000" was taken for the one the writer had after "1000000 ,", and putting back
/// half of that fix pasted 1.
fn words(text: &str) -> Vec<String> {
    whole_numbers(tokenize(text))
}

/// `pieces` with those of a number, a time, a date or a phone number made one: figures either side of
/// a mark, with no space between them.
fn whole_numbers(pieces: Vec<String>) -> Vec<String> {
    let joins = |s: &str| matches!(s, "," | "." | ":" | "/" | "-" | "\u{2010}" | "\u{2011}" | "–" | "·" | "٫" | "٬" | "，" | "．" | "：" | "\u{a0}" | "\u{2009}" | "\u{202f}");
    let mut out: Vec<String> = Vec::with_capacity(pieces.len());
    let mut rest = pieces.into_iter().peekable();
    while let Some(piece) = rest.next() {
        let inside = joins(&piece)
            && out.last().is_some_and(|before| before.ends_with(char::is_numeric))
            && rest.peek().is_some_and(|after| after.starts_with(char::is_numeric));
        match (inside, out.last_mut()) {
            (true, Some(number)) => {
                number.push_str(&piece);
                number.push_str(&rest.next().unwrap_or_default());
            }
            _ => out.push(piece),
        }
    }
    out
}

fn placeholder_len(c: &[&str]) -> Option<usize> {
    if c.len() < 5 || c[0] != "{" || c[1] != "{" {
        return None;
    }
    let mut i = 2;
    while i < c.len() && c[i].len() == 1 && c[i].as_bytes()[0].is_ascii_digit() {
        i += 1;
    }
    (i > 2 && i + 1 < c.len() && c[i] == "}" && c[i + 1] == "}").then_some(i + 2)
}

/// Bounded Myers `O(ND)` diff used when the full LCS table exceeds `MAX_DP_CELLS`, so long drafts
/// with few edits still produce exact minimal word diffs instead of falling back to replace-all.
fn myers_diff(a: &[String], b: &[String], max_d: usize) -> Option<Vec<Seg>> {
    let (n, m) = (a.len(), b.len());
    let limit = max_d.min(n + m);
    let offset = limit as isize;
    let width = 2 * limit + 1;
    let mut v = vec![0usize; width];
    let mut trace: Vec<Vec<usize>> = Vec::new();
    let mut found_d: Option<usize> = None;

    'outer: for d in 0..=limit {
        trace.push(v.clone());
        let d_i = d as isize;
        let mut k = -d_i;
        while k <= d_i {
            let idx = (k + offset) as usize;
            let mut x = if k == -d_i || (k != d_i && v[idx - 1] < v[idx + 1]) {
                v[idx + 1]
            } else {
                v[idx - 1] + 1
            };
            let mut y = (x as isize - k) as usize;
            while x < n && y < m && a[x] == b[y] {
                x += 1;
                y += 1;
            }
            v[idx] = x;
            if x == n && y == m {
                found_d = Some(d);
                break 'outer;
            }
            k += 2;
        }
    }

    let d_final = found_d?;
    let mut out = Vec::with_capacity(n + m);
    let (mut x, mut y) = (n, m);
    for d in (1..=d_final).rev() {
        let prev = &trace[d];
        let k = x as isize - y as isize;
        let d_i = d as isize;
        let prev_k = if k == -d_i || (k != d_i && prev[(k - 1 + offset) as usize] < prev[(k + 1 + offset) as usize]) {
            k + 1
        } else {
            k - 1
        };
        let prev_x = prev[(prev_k + offset) as usize];
        let prev_y = (prev_x as isize - prev_k) as usize;
        while x > prev_x && y > prev_y {
            x -= 1;
            y -= 1;
            out.push(Seg::Same(a[x].clone()));
        }
        if x == prev_x {
            y -= 1;
            out.push(Seg::Added(b[y].clone()));
        } else {
            x -= 1;
            out.push(Seg::Removed(a[x].clone()));
        }
    }
    while x > 0 && y > 0 {
        x -= 1;
        y -= 1;
        out.push(Seg::Same(a[x].clone()));
    }
    out.reverse();
    Some(out)
}

/// `WordDiff.diff`, but for numbers (`words`): the longest common run of words, a lone space between
/// two changes folded into the change, removals before additions, neighbours merged. Strips unchanged prefix/suffix
/// and caps DP table cells (matching Swift's `WordDiff.maxDPTableCells`) so long drafts stay fast.
pub fn diff(old: &str, new: &str) -> Vec<Seg> {
    if old == new {
        return if old.is_empty() { vec![] } else { vec![Seg::Same(old.into())] };
    }
    diff_tokens(&words(old), &words(new))
}

fn diff_tokens(a: &[String], b: &[String]) -> Vec<Seg> {
    const MAX_DP_CELLS: usize = 4_000_000;
    let min_len = a.len().min(b.len());
    let mut prefix = 0;
    while prefix < min_len && a[prefix] == b[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < (min_len - prefix) && a[a.len() - 1 - suffix] == b[b.len() - 1 - suffix] {
        suffix += 1;
    }
    let a_mid = &a[prefix..a.len() - suffix];
    let b_mid = &b[prefix..b.len() - suffix];
    let (n, m) = (a_mid.len(), b_mid.len());

    let mut raw = Vec::with_capacity(a.len() + b.len());
    raw.extend(a[..prefix].iter().map(|s| Seg::Same(s.clone())));
    if n == 0 {
        raw.extend(b_mid.iter().map(|s| Seg::Added(s.clone())));
    } else if m == 0 {
        raw.extend(a_mid.iter().map(|s| Seg::Removed(s.clone())));
    } else if (n + 1) > MAX_DP_CELLS / (m + 1) {
        if let Some(myers) = myers_diff(a_mid, b_mid, 256) {
            raw.extend(myers);
        } else {
            raw.extend(a_mid.iter().map(|s| Seg::Removed(s.clone())));
            raw.extend(b_mid.iter().map(|s| Seg::Added(s.clone())));
        }
    } else {
        let stride = m + 1;
        let mut lcs = vec![0u32; (n + 1) * stride];
        for i in (0..n).rev() {
            let row = i * stride;
            let next = row + stride;
            for j in (0..m).rev() {
                lcs[row + j] = if a_mid[i] == b_mid[j] {
                    lcs[next + j + 1] + 1
                } else {
                    lcs[next + j].max(lcs[row + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < n && j < m {
            if a_mid[i] == b_mid[j] {
                raw.push(Seg::Same(a_mid[i].clone()));
                i += 1;
                j += 1;
            } else if lcs[(i + 1) * stride + j] >= lcs[i * stride + j + 1] {
                raw.push(Seg::Removed(a_mid[i].clone()));
                i += 1;
            } else {
                raw.push(Seg::Added(b_mid[j].clone()));
                j += 1;
            }
        }
        raw.extend(a_mid[i..].iter().map(|s| Seg::Removed(s.clone())));
        raw.extend(b_mid[j..].iter().map(|s| Seg::Added(s.clone())));
    }
    raw.extend(a[a.len() - suffix..].iter().map(|s| Seg::Same(s.clone())));
    merge(absorbing_spaces(raw))
}

fn is_change(s: &Seg) -> bool {
    !matches!(s, Seg::Same(_))
}

fn absorbing_spaces(segments: Vec<Seg>) -> Vec<Seg> {
    let mut out = Vec::new();
    for (index, seg) in segments.iter().enumerate() {
        match seg {
            Seg::Same(s) if s.chars().all(char::is_whitespace) && index > 0 && index < segments.len() - 1
                && is_change(&segments[index - 1]) && is_change(&segments[index + 1]) => {
                out.push(Seg::Removed(s.clone()));
                out.push(Seg::Added(s.clone()));
            }
            _ => out.push(seg.clone()),
        }
    }
    let mut grouped = Vec::new();
    let mut removed = Vec::new();
    let mut added = Vec::new();
    for seg in out {
        match seg {
            Seg::Removed(_) => removed.push(seg),
            Seg::Added(_) => added.push(seg),
            Seg::Same(_) => {
                grouped.append(&mut removed);
                grouped.append(&mut added);
                grouped.push(seg);
            }
        }
    }
    grouped.append(&mut removed);
    grouped.append(&mut added);
    grouped
}

pub fn merge(segments: Vec<Seg>) -> Vec<Seg> {
    let mut out: Vec<Seg> = Vec::new();
    for seg in segments {
        match (out.last_mut(), &seg) {
            (Some(Seg::Same(x)), Seg::Same(y)) | (Some(Seg::Removed(x)), Seg::Removed(y)) | (Some(Seg::Added(x)), Seg::Added(y)) => {
                x.push_str(y)
            }
            _ => out.push(seg),
        }
    }
    out
}

// MARK: - One mark for each fix

/// Splits a run of neighbouring fixes into one change each, so a name can be kept without also
/// keeping the typo beside it: "i recieve teh" → "I receive the" is three. `diff` folds the
/// lone spaces between changed words into one run (as Swift's does) because some fixes really are
/// one ("its look" → "it looks"); those stay whole. Blank lines taken out are a fix of their own,
/// so an old word and its new one never end up lines apart, and Chinese and Japanese, which have
/// no spaces to cut at, are cut by the letter. The text either side reads the same.
pub fn one_mark_each(segments: Vec<Seg>) -> Vec<Seg> {
    let mut out: Vec<Seg> = Vec::with_capacity(segments.len());
    let mut rest = segments.into_iter().peekable();
    while let Some(seg) = rest.next() {
        match (seg, rest.peek()) {
            (Seg::Removed(from), Some(Seg::Added(to))) => {
                let to = to.clone();
                rest.next();
                closed_up(&from, &to, &mut out);
            }
            (seg, _) => out.push(seg),
        }
    }
    merge(out)
}

/// `from` → `to` with the blank lines Iris took out set apart from the words round them. Only
/// blank lines: a line break added, or two lines run into one, stays with its words.
fn closed_up(from: &str, to: &str, out: &mut Vec<Seg>) {
    let ((old, gaps), (new, new_gaps)) = (lines_and_breaks(from), lines_and_breaks(to));
    let fewer = |g: &str, n: &str| breaks(n) > 0 && breaks(g) > breaks(n) && (g.ends_with(n) || g.starts_with(n));
    if gaps.len() != new_gaps.len() {
        return words_apart(from, to, out);
    }
    // The lines since the last blank ones that went.
    let (mut was, mut is) = (old[0].to_string(), new[0].to_string());
    for (k, (&gap, &left)) in gaps.iter().zip(&new_gaps).enumerate() {
        if fewer(gap, left) {
            words_apart(&was, &is, out);
            let (before, after) = (was != is, old[k + 1] != new[k + 1]);
            out.extend(take_out_lines(gap, left, before, after));
            was.clear();
            is.clear();
        } else {
            was.push_str(gap);
            is.push_str(left);
        }
        was.push_str(old[k + 1]);
        is.push_str(new[k + 1]);
    }
    words_apart(&was, &is, out);
}

/// The blank lines that went from `gap`, and the line breaks `left`: the ones left stand between
/// what went and a word that was fixed `before` or `after` it, so each is a change of its own.
fn take_out_lines(gap: &str, left: &str, before: bool, after: bool) -> Vec<Seg> {
    let went_first = || gap.strip_suffix(left).map(|went| vec![Seg::Removed(went.into()), Seg::Same(left.into())]);
    let went_last = || gap.strip_prefix(left).map(|went| vec![Seg::Same(left.into()), Seg::Removed(went.into())]);
    let went_between = || {
        let one = left.find('\n').map(|i| i + 1).filter(|&i| i < left.len())?;
        let went = gap.strip_prefix(&left[..one])?.strip_suffix(&left[one..])?;
        Some(vec![Seg::Same(left[..one].into()), Seg::Removed(went.into()), Seg::Same(left[one..].into())])
    };
    let apart = match (before, after) {
        (true, true) => went_between(),
        (true, false) => went_last(),
        _ => went_first(),
    };
    apart.or_else(went_first).or_else(went_last).unwrap_or_default()
}

/// Line breaks in `s`, however an app writes them: "\r\n" is one.
pub fn breaks(s: &str) -> usize {
    s.matches('\n').count() + s.replace("\r\n", "").matches('\r').count()
}

/// `s` as its lines, and the spaces with a line break in them between those (one fewer).
fn lines_and_breaks(s: &str) -> (Vec<&str>, Vec<&str>) {
    let (mut lines, mut gaps) = (Vec::new(), Vec::new());
    let (mut line, mut at) = (0, 0);
    while let Some(i) = s[at..].find(char::is_whitespace).map(|i| i + at) {
        let end = s[i..].find(|c: char| !c.is_whitespace()).map_or(s.len(), |n| i + n);
        if s[i..end].contains(['\n', '\r']) {
            lines.push(&s[line..i]);
            gaps.push(&s[i..end]);
            line = end;
        }
        at = end;
    }
    lines.push(&s[line..]);
    (lines, gaps)
}

/// `from` → `to`, cut into the fixes that stand on their own.
fn words_apart(from: &str, to: &str, out: &mut Vec<Seg>) {
    if from == to {
        if !from.is_empty() { out.push(Seg::Same(from.into())); }
        return;
    }
    let mut pieces = split_run(from, to).unwrap_or_else(|| vec![Seg::Removed(from.into()), Seg::Added(to.into())]).into_iter().peekable();
    while let Some(piece) = pieces.next() {
        let letters = match (&piece, pieces.peek()) {
            (Seg::Removed(from), Some(Seg::Added(to))) => by_letter(from, to),
            _ => None,
        };
        match letters {
            Some(apart) => {
                pieces.next();
                out.extend(apart);
            }
            None if piece.text().is_empty() => {}
            None => out.push(piece),
        }
    }
}

/// Chinese and Japanese have no spaces, so a whole sentence is one word to `tokenize`: cut by the
/// letter instead, when most of them stayed. None for other scripts, and for a sentence written
/// over, which is one fix.
fn by_letter(from: &str, to: &str) -> Option<Vec<Seg>> {
    if ![from, to].iter().all(|s| s.graphemes(true).any(spaceless)) {
        return None;
    }
    let letters = |s: &str| words(s).iter().flat_map(|word| letters(word)).map(String::from).collect::<Vec<String>>();
    let apart = diff_tokens(&letters(from), &letters(to));
    let stayed: usize = apart.iter().map(|s| if let Seg::Same(s) = s { s.graphemes(true).count() } else { 0 }).sum();
    (stayed * 2 >= from.graphemes(true).count().max(to.graphemes(true).count())).then_some(apart)
}

/// Whether `g` is a letter of a script written without spaces: Chinese or Japanese.
pub fn spaceless(g: &str) -> bool {
    g.chars().next().is_some_and(|c| matches!(c as u32, 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2FA1F))
}

/// `word` cut before and after each Chinese or Japanese letter; whole when it has none.
pub fn letters(word: &str) -> Vec<&str> {
    let (mut out, mut start, mut joins) = (Vec::new(), 0, true);
    for (i, g) in word.grapheme_indices(true) {
        let alone = spaceless(g);
        if i > 0 && (alone || !joins) {
            out.push(&word[start..i]);
            start = i;
        }
        joins = !alone;
    }
    out.push(&word[start..]);
    out
}

/// `s` as its words, and the spaces before, between and after them (one more than the words).
fn words_and_gaps(s: &str) -> (Vec<&str>, Vec<&str>) {
    let (mut words, mut gaps) = (Vec::new(), Vec::new());
    let mut rest = s;
    loop {
        let word_at = rest.find(|c: char| !c.is_whitespace()).unwrap_or(rest.len());
        gaps.push(&rest[..word_at]);
        rest = &rest[word_at..];
        if rest.is_empty() {
            return (words, gaps);
        }
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        words.push(&rest[..end]);
        rest = &rest[end..];
    }
}

/// `from` → `to` cut between the words that were fixed on their own, or none when it's one fix.
fn split_run(from: &str, to: &str) -> Option<Vec<Seg>> {
    let ((old, gaps), (new, new_gaps)) = (words_and_gaps(from), words_and_gaps(to));
    if old.len() < 2 || old.len() != new.len() || gaps != new_gaps {
        return None;
    }
    let cuts: Vec<bool> = (1..old.len()).map(|k| own_fixes((old[k - 1], new[k - 1]), (old[k], new[k]))).collect();
    if !cuts.contains(&true) {
        return None;
    }
    let mut out = Vec::new();
    let (mut removed, mut added) = (gaps[0].to_string(), gaps[0].to_string());
    for k in 0..old.len() {
        removed.push_str(old[k]);
        added.push_str(new[k]);
        if k + 1 < old.len() && !cuts[k] {
            removed.push_str(gaps[k + 1]);
            added.push_str(gaps[k + 1]);
            continue;
        }
        if k + 1 == old.len() {
            removed.push_str(gaps[k + 1]);
            added.push_str(gaps[k + 1]);
        }
        if removed == added {
            out.push(Seg::Same(std::mem::take(&mut removed)));
            added.clear();
        } else {
            out.extend([Seg::Removed(std::mem::take(&mut removed)), Seg::Added(std::mem::take(&mut added))]);
        }
        if k + 1 < old.len() {
            out.push(Seg::Same(gaps[k + 1].to_string()));
        }
    }
    Some(out)
}

/// Whether two neighbouring words, each (the writer's, Iris's), were fixed for reasons of their
/// own: one is a plain typo or a name, or both are respellings. Not when a letter only moved over
/// the space ("its look" → "it looks"), nor when both words changed into others ("was went" →
/// "had gone"): half of such a fix is a new mistake.
fn own_fixes(a: (&str, &str), b: (&str, &str)) -> bool {
    let letters = |s: &str| {
        let mut l: Vec<char> = s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
        l.sort_unstable();
        l
    };
    let typo = |(old, new): (&str, &str)| letters(old) == letters(new);
    if typo(a) || typo(b) {
        return true;
    }
    if letters(&[a.0, b.0].concat()) == letters(&[a.1, b.1].concat()) {
        return false;
    }
    let respelled = |(old, new): (&str, &str)| {
        let shorter = old.chars().count().min(new.chars().count());
        edits(old, new) <= (shorter / 3).max(1)
    };
    // Capitals say a name, except on the words that start a sentence and agree with the next.
    let name = |(old, new): (&str, &str)| {
        let capital = |s: &str| s.chars().next().is_some_and(char::is_uppercase);
        const AGREES: [&str; 12] = ["this", "that", "these", "those", "there", "they", "he", "she", "it", "we", "you", "i"];
        capital(old) && capital(new) && !AGREES.contains(&old.to_lowercase().as_str())
    };
    name(a) || name(b) || (respelled(a) && respelled(b))
}

/// How many letters to add, drop or swap to turn `a` into `b`, whatever their case. More than a
/// hundred that differ are no word somebody misspelt, and counting them would take a while: then it's
/// all of them.
pub fn edits(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.to_lowercase().chars().collect(), b.to_lowercase().chars().collect());
    let start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let end = a[start..].iter().rev().zip(b[start..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[start..a.len() - end], &b[start..b.len() - end]);
    if a.len().max(b.len()) > 100 {
        return a.len().max(b.len());
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (above + 1).min(row[j] + 1).min(diagonal + usize::from(x != y));
            diagonal = above;
        }
    }
    row[b.len()]
}

// MARK: - Skipping a fix

/// One change Iris made: one thing to point at, skip, or give a reason for. It's one mark on the
/// paper, or the marks that go together because Iris moved words from one to the other (`moves`).
/// Its place in `Answer::changes` is the number it's known by everywhere.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// Its pieces in `Answer::segments`, a stretch for each mark.
    pub segs: Vec<Range<usize>>,
    /// Where it starts in the writer's text, in bytes.
    pub at: usize,
    /// Where its other marks do, when it has more than one: the same words moved to another place
    /// are another change.
    pub also: Vec<usize>,
    /// The writer's words, without the spaces round them (empty when Iris only added some).
    pub from: String,
    /// Iris's words, the same way (empty when Iris only took some out).
    pub to: String,
    /// The words Iris moved, each stretch of them as the writer had it. Empty when none were.
    pub moved: Vec<String>,
}

/// The changes in `segments`, in reading order, as their pieces and where each starts in the
/// writer's text: each run of removed and added words between two that stayed, if it leaves ink on
/// the paper, or takes blank lines out from between them (`panel.rs` draws a sign for those). A run
/// that only adds a line break, or only takes out spaces, has nothing to point at, so it isn't one:
/// it goes along with Iris's version.
pub fn change_spans(segments: &[Seg]) -> impl Iterator<Item = (Range<usize>, usize)> {
    let (mut at, mut i) = (0usize, 0usize);
    std::iter::from_fn(move || {
        while i < segments.len() {
            let (start, starts_at, mut drawn, mut lines) = (i, at, false, 0isize);
            while let Some(seg) = segments.get(i) {
                match seg {
                    Seg::Same(_) => break,
                    Seg::Removed(s) => {
                        at += s.len();
                        drawn |= s.contains(|c: char| !c.is_whitespace());
                        lines += breaks(s) as isize;
                    }
                    Seg::Added(s) => {
                        drawn |= s.contains(|c| !matches!(c, '\n' | '\r'));
                        lines -= breaks(s) as isize;
                    }
                }
                i += 1;
            }
            let words = |segs: &[Seg]| segs.iter().any(|s| s.text().contains(|c: char| !c.is_whitespace()));
            if drawn || (lines > 0 && words(&segments[i..]) && words(&segments[..start])) {
                return Some((start..i, starts_at));
            }
            if let Some(Seg::Same(s)) = segments.get(i) {
                at += s.len();
                i += 1;
            }
        }
        None
    })
}

/// The changes in `segments`, in reading order: `marks`, with the ones that moved words between
/// them made one.
pub fn changes(segments: &[Seg]) -> Vec<Change> {
    crate::moves::together(segments, marks(segments))
}

/// `change_spans`, with the words.
fn marks(segments: &[Seg]) -> Vec<Change> {
    change_spans(segments)
        .map(|(segs, at)| {
            let (mut from, mut to) = (String::new(), String::new());
            for seg in &segments[segs.clone()] {
                match seg {
                    Seg::Removed(s) => from.push_str(s),
                    Seg::Added(s) => to.push_str(s),
                    Seg::Same(_) => {}
                }
            }
            // Two spaces made one: the spaces are the words.
            let only_spaces = from.trim().is_empty() && to.trim().is_empty();
            let shown = |s: String| if only_spaces { s } else { s.trim().to_string() };
            Change { segs: vec![segs], at, also: vec![], from: shown(from), to: shown(to), moved: vec![] }
        })
        .collect()
}

/// What `segments` say Iris's text is.
pub fn answer_text(segments: &[Seg]) -> String {
    segments.iter().filter(|s| !matches!(s, Seg::Removed(_))).map(Seg::text).collect()
}

/// The writer's `original` with Iris's changes in it, except the skipped ones (`skipped[i]` for
/// `changes[i]`): what Replace pastes, and exactly what the panel shows. Nothing skipped is
/// Iris's `answer` to the letter, and everything skipped is the `original` to the letter, so
/// skipping it all can't leave behind a space Iris tidied.
pub fn final_text<'a>(original: &'a str, answer: &'a str, segments: &[Seg], changes: &[Change], skipped: &[bool]) -> Cow<'a, str> {
    let off = |i: usize| skipped.get(i).copied().unwrap_or(false);
    let skips = (0..changes.len()).filter(|&i| off(i)).count();
    if skips == 0 {
        return Cow::Borrowed(answer);
    }
    if skips == changes.len() {
        return Cow::Borrowed(original);
    }
    let mut kept = vec![false; segments.len()];
    for (_, c) in changes.iter().enumerate().filter(|(i, _)| off(*i)) {
        c.segs.iter().for_each(|r| kept[r.clone()].fill(true));
    }
    let mut out = String::with_capacity(answer.len().max(original.len()));
    for (seg, kept) in segments.iter().zip(kept) {
        match seg {
            Seg::Same(s) => out.push_str(s),
            Seg::Removed(s) if kept => out.push_str(s),
            Seg::Added(s) if !kept => out.push_str(s),
            _ => {}
        }
    }
    Cow::Owned(out)
}

/// Whether `segments` really are the way from `original` to `answer`. When they aren't (a letter
/// written two ways in Unicode, say), putting a word back could change others, so nothing can be
/// skipped and Replace pastes the answer as it came.
fn adds_up(original: &str, answer: &str, segments: &[Seg]) -> bool {
    fn eats<'a>(rest: &mut &'a str, s: &str) -> bool {
        rest.strip_prefix(s).map(|r| *rest = r).is_some()
    }
    let (mut old, mut new) = (original, answer);
    segments.iter().all(|seg| match seg {
        Seg::Same(s) => eats(&mut old, s) && eats(&mut new, s),
        Seg::Removed(s) => eats(&mut old, s),
        Seg::Added(s) => eats(&mut new, s),
    }) && old.is_empty()
        && new.is_empty()
}

// MARK: - The answer

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Verdict {
    Minor,
    Heavy,
    Unchanged,
}

#[derive(Clone, Debug)]
pub struct Answer {
    pub fix: bool,
    pub text: String,
    pub segments: Vec<Seg>,
    /// Fix's verdict on how much changed; none for a tone.
    pub verdict: Option<Verdict>,
    pub translated: bool,
    /// Words Iris changed that the writer might put back (`reasons::could_be_meant`): (from, to).
    pub keep: Vec<(String, String)>,
    /// What changed (`changes`) and why (`Panel::reasons`), each kept once it's been worked out: the
    /// panel is drawn many times a second while something on it moves.
    changes: std::cell::OnceCell<Vec<Change>>,
    whys: std::cell::OnceCell<Vec<Option<crate::reasons::Reason>>>,
}

/// The words a Fix changed that could be names or spellings the writer meant (`Answer::keep`).
pub fn could_be_meant(segments: &[Seg]) -> Vec<(String, String)> {
    let draft: String = segments.iter().filter_map(|s| match s {
        Seg::Same(t) | Seg::Removed(t) => Some(t.as_str()),
        Seg::Added(_) => None,
    }).collect();
    changes(segments)
        .into_iter()
        .filter(|c| c.moved.is_empty() && crate::reasons::could_be_meant(&c.from, &c.to, crate::reasons::just_before(&draft, c.at)))
        .filter_map(|c| word_alone(&c))
        .collect()
}

/// A change to one word, from and to, without whose it is: "colour's" → "color's" is about "colour",
/// and that's the word to leave alone everywhere. None when nothing else changed.
fn word_alone(c: &Change) -> Option<(String, String)> {
    let alone = |w: &str| w.strip_suffix("'s").or_else(|| w.strip_suffix("’s")).filter(|w| !w.is_empty()).unwrap_or(w).to_string();
    Some((alone(&c.from), alone(&c.to))).filter(|(from, to)| from != to)
}

impl Answer {
    /// An answer from its parts, wherever it came from. Anything worked out from them later on is
    /// set up here, so only this knows about it.
    pub fn with(fix: bool, text: String, segments: Vec<Seg>, verdict: Option<Verdict>, translated: bool, keep: Vec<(String, String)>) -> Answer {
        Answer { fix, text, segments, verdict, translated, keep, changes: Default::default(), whys: Default::default() }
    }
    pub fn fix(from: &str, to: &str, verdict: Option<Verdict>, translated: bool) -> Answer {
        let segments = one_mark_each(diff(from, to));
        let keep = if translated { vec![] } else { could_be_meant(&segments) };
        Answer::with(true, to.into(), segments, verdict, translated, keep)
    }
    pub fn tone(from: &str, to: &str, translated: bool) -> Answer {
        Answer::with(false, to.into(), one_mark_each(diff(from, to)), None, translated, vec![])
    }
    /// What Iris changed, in reading order.
    pub fn changes(&self) -> &[Change] {
        self.changes.get_or_init(|| changes(&self.segments))
    }
    /// What one of its changes is called.
    pub fn one(&self) -> One {
        if self.fix { One::Fix } else { One::Change }
    }
    /// Words changed across diff segments, matching `FixGuard.changedWords(in:)`: each contiguous
    /// run of changes counts `max(removed_words, added_words)`.
    pub fn changed_words(&self) -> usize {
        fn count_words(s: &str) -> usize {
            let mut count = 0usize;
            let mut in_word = false;
            let mut has_alnum = false;
            let chars: Vec<char> = s.chars().collect();
            for (i, &c) in chars.iter().enumerate() {
                if c.is_alphanumeric() {
                    in_word = true;
                    has_alnum = true;
                } else if (c == '\'' || c == '\u{2019}') && in_word && chars.get(i + 1).is_some_and(|n| n.is_alphanumeric()) {
                    continue;
                } else {
                    if in_word && has_alnum {
                        count += 1;
                    }
                    in_word = false;
                    has_alnum = false;
                }
            }
            if in_word && has_alnum {
                count += 1;
            }
            count
        }
        let (mut changed, mut removed, mut added) = (0usize, 0usize, 0usize);
        for seg in &self.segments {
            match seg {
                Seg::Removed(s) => removed += count_words(s),
                Seg::Added(s) => added += count_words(s),
                Seg::Same(_) => {
                    changed += removed.max(added);
                    removed = 0;
                    added = 0;
                }
            }
        }
        changed + removed.max(added)
    }
}

/// What one mark is called where people read or hear it: Fix puts a mistake right, a tone changes
/// how something is said.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum One {
    Fix,
    Change,
}

impl One {
    pub fn word(self) -> &'static str {
        match self { One::Fix => "fix", One::Change => "change" }
    }
    pub fn many(self) -> &'static str {
        match self { One::Fix => "fixes", One::Change => "changes" }
    }
    /// What Space or a click does to one that's on, and the short way to say it.
    pub fn undo(self) -> [&'static str; 2] {
        match self { One::Fix => ["Undo this fix", "Undo"], One::Change => ["Undo this change", "Undo"] }
    }
    /// The same, for one that's off.
    pub fn again(self) -> [&'static str; 2] {
        match self { One::Fix => ["Redo this fix", "Redo"], One::Change => ["Redo this change", "Redo"] }
    }
}

/// `PanelModel.Failure`, from `ProblemNote`.
#[derive(Clone, Debug)]
pub struct Failure {
    pub note: std::borrow::Cow<'static, str>,
    pub can_retry: bool,
}

#[cfg(any(test, feature = "tooling"))]
pub const TIMED_OUT: Failure = Failure { note: std::borrow::Cow::Borrowed("ran out of time. one more go?"), can_retry: true };
#[cfg(any(test, feature = "tooling"))]
pub const TOO_LONG: Failure = Failure { note: std::borrow::Cow::Borrowed("that's a lot. select a part and call me again"), can_retry: false };
#[cfg(any(test, feature = "tooling"))]
pub const NOT_DOWNLOADED: Failure = Failure { note: std::borrow::Cow::Borrowed("i need my model first. open setup from the menu bar"), can_retry: false };

#[derive(Clone, Debug)]
pub enum Phase {
    /// The model isn't ready: waking up (`loading`) or not on this Mac.
    Preparing,
    Generating(String),
    Done(Answer),
    Failed(Failure),
}

pub const TONES: [&str; 5] = ["Fix", "Professional", "Friendly", "Shorter", "Clearer"];

pub fn default_tones() -> Vec<String> {
    TONES.iter().map(|s| (*s).to_string()).collect()
}

/// What the panel is showing: `PanelModel` after `preview(...)`.
#[derive(Clone, Debug)]
pub struct Panel {
    pub original: String,
    pub tones: Vec<String>,
    pub selected: usize,
    pub phase: Phase,
    /// True while `Phase::Generating` holds a full-document EditFix patch (not a growing prefix),
    /// so the panel keeps scroll anchored where the user is reading instead of jumping to the bottom.
    pub streaming_patch: bool,
    pub app_name: Option<String>,
    pub app_bundle: Option<String>,
    pub can_replace: bool,
    pub copied: bool,
    pub retry_note: Option<String>,
    /// The fixes turned off, by what they are (`Skip`), for as long as the panel is open.
    pub skipped: Vec<Skip>,
    /// The fix the keyboard is on (↓ ↑), by its place in `changes`.
    pub picked: Option<usize>,
}

/// A fix (or a tone's change) the writer turned off: where it is in their text, their words and
/// Iris's, and the tone it was in.
///
/// Skips are kept on the open panel, by what the fix is, not in the answer or by its number:
/// - **Another tone and back:** each comes back as it was left, even with answers not remembered.
///   One turned off in a tone says nothing about the others: they come in whole.
/// - **Try again:** a fix that comes back the same, in the same place, stays off: the writer has
///   already said no to it, and turning it on again would paste it with Return. A different fix
///   for the same word is a new suggestion, so it comes in on.
/// - **Remembered answers and Quick Fix** (`live::MEMO`) never see a skip: it was about this one
///   message. Opening Iris again starts with every fix on; a word to leave alone for good
///   belongs in Words to never change, which Iris offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skip {
    /// `Panel::selected` when it was turned off.
    tone: usize,
    at: usize,
    also: Vec<usize>,
    from: String,
    to: String,
}

impl Skip {
    fn of(c: &Change, tone: usize, original: &str) -> Skip {
        let at = |at: usize| next_word(original, at);
        Skip { tone, at: at(c.at), also: c.also.iter().copied().map(at).collect(), from: c.from.clone(), to: c.to.clone() }
    }
    fn is(&self, c: &Change, tone: usize, original: &str) -> bool {
        *self == Skip::of(c, tone, original)
    }
}

/// Where the word at or after byte `at` of `original` starts. Words put in land either side of the
/// space there ("the| budget", "the |budget"), as the rest of the answer has it: one place.
fn next_word(original: &str, at: usize) -> usize {
    original.get(at..).map_or(at, |rest| original.len() - rest.trim_start().len())
}

// MARK: - The footer's rules (`PanelFooter`)

#[derive(Clone, Debug, PartialEq)]
pub enum Note {
    Copied,
    Retry(String),
    LooksGood,
    /// A failed check, in the red pen where "looks good" sits (`ProblemNote.note`).
    Problem(String),
    Translated,
    BigRewrite,
    /// The keys at hand. `fixes`: ↓ goes to the first fix (or a tone's change), to turn it off, or
    /// back on once they're all off (`Footer::left`).
    Keys { next_tone: bool, try_again: bool, fixes: bool },
    /// The keyboard is on a fix: whether that one is off (what Space does to it), and why it was made.
    Picked { off: bool, why: Option<String> },
    /// Model waking up, bottom left beside the disabled Checking… / Writing… button.
    Waking,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Checking,
    Writing,
    Replace,
    Copy,
    Done,
    TryAgain,
    None,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AppLabel {
    PastesInto(String),
    NothingToChange(String),
}

pub struct Footer {
    pub note: Note,
    /// How many fixes are still on, of how many, once one is off. Only ever read aloud: on the
    /// paper the marks show it, and a number says nothing about what to do next.
    pub left: Option<(usize, usize)>,
    pub app: Option<AppLabel>,
    pub action: Action,
    /// Tab's hint at the right: a failed check's note has the left.
    pub next_tone: bool,
}

impl Panel {
    pub fn fix_selected(&self) -> bool {
        self.selected == 0
    }

    pub fn answer(&self) -> Option<&Answer> {
        if let Phase::Done(a) = &self.phase { Some(a) } else { None }
    }

    /// The fixes, or a tone's changes, that can be turned off, in reading order. None for a
    /// translation (it isn't marked), or while an answer is still coming in.
    pub fn changes(&self) -> Vec<Change> {
        match self.answer() {
            Some(a) if !a.translated && a.verdict != Some(Verdict::Unchanged)
                && adds_up(&self.original, &a.text, &a.segments) => a.changes().to_vec(),
            _ => vec![],
        }
    }

    /// Why Iris made each of `changes` (this panel's own), where a rule is sure (`reasons`). A
    /// tone's are to sound a certain way, not to put a mistake right, so no rule speaks for them.
    pub fn reasons(&self, changes: &[Change]) -> &[Option<crate::reasons::Reason>] {
        let Some(a) = self.answer() else { return &[] };
        a.whys.get_or_init(|| {
            if !a.fix {
                return changes.iter().map(|_| None).collect();
            }
            // Each mark is read with the ones round it. Words that moved have one reason for them all.
            let marks = marks(&a.segments);
            // With the spaces and line breaks that changed too: a line can start there.
            let whole = |c: &Change| {
                let of = |ours: bool| a.segments[c.segs[0].clone()].iter().filter(|s| matches!(s, Seg::Added(_)) == ours).map(Seg::text).collect::<String>();
                (of(false), of(true), c.at)
            };
            let list: Vec<(String, String, usize)> = marks.iter().map(whole).collect();
            let list: Vec<(&str, &str, usize)> = list.iter().map(|(from, to, at)| (from.as_str(), to.as_str(), *at)).collect();
            let mut whys = crate::reasons::each(&list, &self.original);
            changes.iter().map(|c| {
                if !c.moved.is_empty() {
                    return Some(crate::reasons::moved(&c.moved));
                }
                // Two marks that are one fix without a word moving (`moves::spaces`) have a reason
                // each, and neither is the whole of it.
                let mut own = c.segs.iter().filter_map(|r| marks.binary_search_by_key(&r.start, |m| m.segs[0].start).ok());
                let only = own.next().filter(|_| own.next().is_none())?;
                whys[only].take()
            }).collect()
        })
    }

    /// Whether each of `changes` is turned off.
    pub fn skips(&self, changes: &[Change]) -> Vec<bool> {
        changes.iter().map(|c| self.skipped.iter().any(|s| s.is(c, self.selected, &self.original))).collect()
    }

    /// Turns fix `i` off, or back on. Whether it's off now; none when there's no such fix.
    pub fn toggle(&mut self, i: usize) -> Option<bool> {
        let changes = self.changes();
        let c = changes.get(i)?;
        // What "copied" and "came out the same" were about has changed.
        self.copied = false;
        self.retry_note = None;
        if let Some(at) = self.skipped.iter().position(|s| s.is(c, self.selected, &self.original)) {
            self.skipped.remove(at);
            Some(false)
        } else {
            self.skipped.push(Skip::of(c, self.selected, &self.original));
            Some(true)
        }
    }

    /// The answer as it's shown, the skipped fixes left as the writer had them: what Replace
    /// pastes, Copy copies and VoiceOver reads.
    pub fn text(&self) -> Option<Cow<'_, str>> {
        let a = self.answer()?;
        if self.skipped.is_empty() {
            return Some(Cow::Borrowed(&a.text));
        }
        let changes = self.changes();
        Some(final_text(&self.original, &a.text, &a.segments, &changes, &self.skips(&changes)))
    }

    /// The words Iris would watch for being put back (`Answer::keep`), without the ones whose fix
    /// was turned off: those are back already, and would read as "you changed it back".
    pub fn keep(&self) -> Vec<(String, String)> {
        let Some(a) = self.answer() else { return vec![] };
        let off = self.kept_words();
        a.keep.iter().filter(|k| !off.contains(k)).cloned().collect()
    }

    /// The words the writer could have meant (`Answer::keep`) and whose fix was turned off, in
    /// reading order. `learn_words::offer` asks about a name or an unusual spelling among them.
    pub fn kept_words(&self) -> Vec<(String, String)> {
        let Some(a) = self.answer() else { return vec![] };
        let changes = self.changes();
        let off = self.skips(&changes);
        changes.iter().zip(off).filter(|(_, off)| *off).filter_map(|(c, _)| word_alone(c))
            .filter(|pair| a.keep.contains(pair))
            .collect()
    }

    pub fn footer(&self) -> Footer {
        let fix = self.fix_selected();
        let changes = self.changes();
        let off = self.skips(&changes);
        let on = off.iter().filter(|o| !**o).count();
        let picked = self.picked.and_then(|i| off.get(i).copied());
        // Every fix turned off: the text is as it was, so there's nothing to replace it with.
        let as_it_was = !changes.is_empty() && on == 0;
        let (action, clean, done) = match &self.phase {
            Phase::Preparing | Phase::Generating(_) => (if fix { Action::Checking } else { Action::Writing }, false, None),
            Phase::Failed(f) => (if f.can_retry { Action::TryAgain } else { Action::None }, false, None),
            Phase::Done(a) => {
                let action = if a.verdict == Some(Verdict::Unchanged) || as_it_was {
                    Action::Done
                } else if self.can_replace {
                    Action::Replace
                } else {
                    Action::Copy
                };
                (action, a.fix && a.verdict == Some(Verdict::Unchanged), Some(a))
            }
        };
        let app_name = self.app_name.as_deref().map(str::trim).filter(|n| !n.is_empty());
        let app = match (action, app_name) {
            (Action::Replace, Some(n)) => Some(AppLabel::PastesInto(n.to_string())),
            (Action::Done, Some(n)) => Some(AppLabel::NothingToChange(n.to_string())),
            _ => None,
        };
        let tones = if self.tones.is_empty() {
            TONES.len()
        } else {
            self.tones.iter().filter(|t| !t.trim().is_empty()).count().max(1)
        };
        let note = if self.copied {
            Note::Copied
        } else if let Some(r) = &self.retry_note {
            Note::Retry(r.clone())
        } else if clean {
            Note::LooksGood
        } else if let Some(off) = picked {
            let why = self.picked.and_then(|i| self.reasons(&changes).get(i)?.as_ref()).map(|r| r.words());
            Note::Picked { off, why }
        } else if let Some(a) = done {
            if a.translated {
                Note::Translated
            } else if a.fix && a.verdict == Some(Verdict::Heavy) && !as_it_was {
                Note::BigRewrite
            } else {
                Note::Keys { next_tone: tones > 1, try_again: true, fixes: !changes.is_empty() }
            }
        } else if let Phase::Failed(f) = &self.phase {
            Note::Problem(f.note.to_string())
        } else if matches!(self.phase, Phase::Preparing) {
            Note::Waking
        } else {
            Note::None
        };
        let next_tone = matches!(note, Note::Problem(_)) && tones > 1;
        let left = (on < changes.len()).then_some((on, changes.len()));
        Footer { note, left, app, action, next_tone }
    }
}

// MARK: - The design check's states (`PanelStates.run`)

#[cfg(any(test, feature = "tooling"))]
pub const SLACK: (&str, &str) = ("Slack", "com.tinyspeck.slackmacgap");
#[cfg(any(test, feature = "tooling"))]
pub const LONG: (&str, &str) = ("T3 Code (Nightly) Preview Edition", "com.t3tools.t3code");

#[cfg(any(test, feature = "tooling"))]
pub struct State {
    #[cfg_attr(not(feature = "tooling"), allow(dead_code))]
    pub caption: String,
    pub panel: Panel,
}

#[cfg(any(test, feature = "tooling"))]
pub fn states() -> Vec<State> {
    let original = "hey, i have checked the PR and its look fine but one thing need to change before merge @lead";
    let fixed = "hey, I have checked the PR and it looks fine, but one thing needs to change before merge @lead";
    let rewrite = "Hi @lead, I've reviewed the PR. It looks good overall, but one change is needed before we merge.";
    let friendly = "Hey @lead! I checked the PR and it looks good. Just one small thing to change before we merge it.";
    let clean = "Can you review this when you get a chance? @lead";
    let hinglish = "bhai order kal tak aa jayega, customer ko bol do";
    let english = "The order will arrive by tomorrow, tell the customer.";
    let tone = TONES[1];

    let fix = |from: &str, to: &str, v: Option<Verdict>| Phase::Done(Answer::fix(from, to, v, false));
    let base = |original: &str, phase: Phase| Panel {
        original: original.into(),
        tones: default_tones(),
        selected: 0,
        phase,
        streaming_patch: false,
        app_name: Some(SLACK.0.into()),
        app_bundle: Some(SLACK.1.into()),
        can_replace: true,
        copied: false,
        retry_note: None,
        skipped: vec![],
        picked: None,
    };
    let s = |caption: &str, panel: Panel| State { caption: caption.into(), panel };
    let long = |mut p: Panel| {
        p.app_name = Some(LONG.0.into());
        p.app_bundle = Some(LONG.1.into());
        p
    };
    let toned = |p: Panel| Panel { selected: 1, ..p };
    let minor = || fix(original, fixed, Some(Verdict::Minor));
    // An answer with some of its changes turned off, and the keyboard on one.
    let turned_off = |mut p: Panel, off: &[usize], picked: Option<usize>| {
        for &i in off {
            p.toggle(i);
        }
        Panel { picked, ..p }
    };
    let undone = |off: &[usize], picked: Option<usize>| turned_off(base(original, minor()), off, picked);
    let friendly_done = || Phase::Done(Answer::tone(original, friendly, false));

    vec![
        s("Fix · checking", base(original, Phase::Generating("hey, I".into()))),
        s("Fix · fixed · Slack", base(original, minor())),
        s("Fix · fixed · long app name", long(base(original, minor()))),
        s("Fix · fixed · app unknown", Panel { app_name: None, app_bundle: None, ..base(original, minor()) }),
        s("Fix · fixed · can only copy", Panel { can_replace: false, ..base(original, minor()) }),
        s("Fix · big rewrite · Slack", base(original, fix(original, rewrite, Some(Verdict::Heavy)))),
        s("Fix · big rewrite · long app name", long(base(original, fix(original, rewrite, Some(Verdict::Heavy))))),
        s("Fix · translated · long app name",
          long(base(hinglish, Phase::Done(Answer::fix(hinglish, english, None, true))))),
        s("Fix · nothing to fix", base(clean, fix(clean, clean, Some(Verdict::Unchanged)))),
        s("Fix · after ⌘R, came out the same", Panel { retry_note: Some("Came out the same".into()), ..base(original, minor()) }),
        s("Fix · can only copy · copied", Panel { can_replace: false, copied: true, ..base(original, minor()) }),
        s("Fix · failed, can try again", base(original, Phase::Failed(TIMED_OUT))),
        s("Fix · waking up", base(original, Phase::Preparing)),
        s("Fix · the model isn't on this Mac", base(original, Phase::Failed(NOT_DOWNLOADED))),
        s("Fix · failed, too long", base(original, Phase::Failed(TOO_LONG))),
        s(&format!("{tone} · writing"), toned(base(original, Phase::Generating("Hey @lead!".into())))),
        s(&format!("{tone} · done · Slack"), toned(base(original, friendly_done()))),
        s(&format!("{tone} · done · long app name"), long(toned(base(original, friendly_done())))),
        s(&format!("{tone} · done · can only copy"), Panel { can_replace: false, ..toned(base(original, friendly_done())) }),
        s(&format!("{tone} · translated · Slack"),
          toned(base(hinglish, Phase::Done(Answer::tone(hinglish, english, true))))),
        s(&format!("{tone} · after ⌘R, came out the same"),
          Panel { retry_note: Some("Came out the same".into()), ..toned(base(original, friendly_done())) }),
        s(&format!("{tone} · failed, can try again"), toned(base(original, Phase::Failed(TIMED_OUT)))),
        // Every other way a check fails (`ProblemNote`), each in the red pen at the bottom left.
        s("Fix · too short", base("examples pls", failed("too short. give me a sentence", false))),
        s(&format!("{tone} · too short"), toned(base("examples pls", failed("too short. give me a sentence", false)))),
        s("Fix · one letter", base("k", failed("just one letter? give me a sentence", false))),
        s("Fix · nothing in the box", base("", failed("nothing here to rewrite", false))),
        s("Fix · couldn't make sense of it", base(original, failed("couldn't make sense of this. one more go?", true))),
        s("Fix · came back empty", base(original, failed("came back empty. one more go?", true))),
        s("Fix · dropped a name or link", base(original, failed("dropped a name or link. one more go?", true))),
        s("Fix · no room for the model", base(original, failed("no room for my model on this mac", false))),
        s("Fix · no internet for the model", base(original, failed("no internet for my model. one more go?", true))),
        s("Fix · couldn't finish", base(original, failed("couldn't finish that. one more go?", true))),
        // A fix turned off (`marks`): the words back, a comma left out, and all of it.
        s("Fix · the keyboard on a fix", undone(&[], Some(1))),
        s("Fix · one fix turned off", undone(&[1], None)),
        s("Fix · a comma left out, the keyboard on it", undone(&[1, 2], Some(2))),
        s("Fix · every fix turned off", undone(&[0, 1, 2, 3], None)),
        // The same on a tone.
        s(&format!("{tone} · the keyboard on a change · long app name"), turned_off(long(toned(base(original, friendly_done()))), &[], Some(1))),
        s(&format!("{tone} · one change turned off"), turned_off(toned(base(original, friendly_done())), &[1], None)),
    ]
}

#[cfg(any(test, feature = "tooling"))]
fn failed(note: &'static str, can_retry: bool) -> Phase {
    Phase::Failed(Failure { note: std::borrow::Cow::Borrowed(note), can_retry })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fix_reads_as_the_swift_diff_does() {
        let d = diff("hey, i have checked the PR and its look fine but",
                     "hey, I have checked the PR and it looks fine, but");
        assert_eq!(d, vec![
            Seg::Same("hey, ".into()),
            Seg::Removed("i".into()),
            Seg::Added("I".into()),
            Seg::Same(" have checked the PR and ".into()),
            Seg::Removed("its look".into()),
            Seg::Added("it looks".into()),
            Seg::Same(" fine".into()),
            Seg::Added(",".into()),
            Seg::Same(" but".into()),
        ]);
    }

    #[test]
    fn every_state_shows_what_the_swift_check_expects() {
        let mut s = states();
        assert_eq!(s.len(), 38);
        let f = s[8].panel.footer();
        assert_eq!((f.note, f.action), (Note::LooksGood, Action::Done));
        assert_eq!(f.app, Some(AppLabel::NothingToChange("Slack".into())));
        let f = s[11].panel.footer();
        assert_eq!((f.note, f.action, f.next_tone), (Note::Problem("ran out of time. one more go?".into()), Action::TryAgain, true));
        let f = s[22].panel.footer();
        assert_eq!((f.note, f.action, f.app), (Note::Problem("too short. give me a sentence".into()), Action::None, None));
        assert_eq!(s[5].panel.footer().note, Note::BigRewrite);
        // "Read it before replacing" goes once there's nothing left to replace.
        let mut undone = s.swap_remove(5).panel;
        (0..undone.changes().len()).for_each(|i| { undone.toggle(i); });
        assert!(matches!(undone.footer(), Footer { note: Note::Keys { fixes: true, .. }, action: Action::Done, .. }));
        assert_eq!(s[4].panel.footer().action, Action::Copy);
    }

    #[test]
    fn single_tone_hides_next_tone_and_blank_app_hides_tape() {
        let mut p = states()[1].panel.clone();
        p.tones = vec!["Fix".into()];
        p.app_name = Some("   ".into());
        let f = p.footer();
        assert_eq!(f.note, Note::Keys { next_tone: false, try_again: true, fixes: true });
        assert_eq!(f.app, None);

        p.phase = Phase::Failed(TIMED_OUT);
        assert!(!p.footer().next_tone);
    }

    /// `text` with the fixes numbered in `off` turned off, as the panel would paste it.
    fn pasted(from: &str, to: &str, off: &[usize]) -> String {
        let mut p = panel(from, to);
        for &i in off {
            assert_eq!(p.toggle(i), Some(true), "fix {i} of {from:?} → {to:?}");
        }
        p.text().unwrap().into_owned()
    }

    fn panel(from: &str, to: &str) -> Panel {
        Panel { original: from.into(), phase: Phase::Done(Answer::fix(from, to, Some(Verdict::Minor), false)), ..states()[1].panel.clone() }
    }

    fn words(from: &str, to: &str) -> Vec<(String, String)> {
        panel(from, to).changes().into_iter().map(|c| (c.from, c.to)).collect()
    }

    fn pairs(v: &[(&str, &str)]) -> Vec<(String, String)> {
        v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn neighbours_fixed_on_their_own_are_a_mark_each() {
        assert_eq!(words("i recieve teh", "I receive the"), pairs(&[("i", "I"), ("recieve", "receive"), ("teh", "the")]));
        // The name can be kept without the typo beside it.
        assert_eq!(words("thanks Abhijyan recieved", "thanks Abhijeet received"), pairs(&[("Abhijyan", "Abhijeet"), ("recieved", "received")]));
        assert_eq!(words("ask Abhijyan pls", "ask Abhijeet please"), pairs(&[("Abhijyan", "Abhijeet"), ("pls", "please")]));
        // One fix over two words stays one: half of it would be a new mistake.
        assert_eq!(words("and its look fine", "and it looks fine"), pairs(&[("its look", "it looks")]));
        assert_eq!(words("she was went home", "she had gone home"), pairs(&[("was went", "had gone")]));
        assert_eq!(words("This thing are", "These things are"), pairs(&[("This thing", "These things")]));
        // One mark beside one that's cut from it.
        assert_eq!(words("its look recieved", "it looks received"), pairs(&[("its look", "it looks"), ("recieved", "received")]));
        // Not the same number of words, or not the same spaces: whole.
        assert_eq!(words("alot off", "a lot of"), pairs(&[("alot off", "a lot of")]));
        assert_eq!(words("teh\nfreind", "the friend").len(), 1);
    }

    #[test]
    fn blank_lines_taken_out_are_a_fix_of_their_own() {
        let (from, to) = ("Hi Sam,\n\n\n\nteh report is ready.\n\n\nThanks", "Hi Sam,\n\nthe report is ready.\n\nThanks");
        // The typo reads "teh the" on one line, whatever went above it.
        assert_eq!(words(from, to), pairs(&[("\n\n", ""), ("teh", "the"), ("\n", "")]));
        assert_eq!(pasted(from, to, &[]), to);
        assert_eq!(pasted(from, to, &[0]), "Hi Sam,\n\n\n\nthe report is ready.\n\nThanks");
        assert_eq!(pasted(from, to, &[1]), "Hi Sam,\n\nteh report is ready.\n\nThanks");
        assert_eq!(pasted(from, to, &[0, 2]), "Hi Sam,\n\n\n\nthe report is ready.\n\n\nThanks");
        assert_eq!(pasted(from, to, &[0, 1, 2]), from);
        // Fixed on both sides, and with Windows' line breaks: still three.
        for (n, from) in [("\n", "ok teh\n\n\n\nfreind"), ("\r\n", "ok teh\r\n\r\n\r\n\r\nfreind")] {
            let to = format!("ok the{n}{n}friend");
            assert_eq!(words(from, &to), pairs(&[("teh", "the"), (&n.repeat(2), ""), ("freind", "friend")]), "{from:?}");
            assert_eq!(pasted(from, &to, &[1]), format!("ok the{0}friend", n.repeat(4)));
        }
        // Words added before the break don't hold the typo after it.
        assert_eq!(words("Hi Sam\n\n\n\nteh report", "Hi Sam,\n\nthe report"), pairs(&[("", ","), ("\n\n", ""), ("teh", "the")]));
        // Two lines run into one is the space Iris put there, as it was; a break added has no mark;
        // and nothing is said of blank lines at the ends, where there's nothing to see.
        assert_eq!(words("one\ntwo", "one two").len(), 1);
        assert!(words("one two", "one\n\ntwo").is_empty());
        assert_eq!(words("teh cat\n\n\n", "the cat\n"), pairs(&[("teh", "the")]));
    }

    /// The numbers in `s`, each with the marks inside it: "10:30", "1,000,000", "555-1234".
    fn numbers(s: &str) -> Vec<String> {
        super::words(s).into_iter().filter(|w| w.contains(char::is_numeric)).collect()
    }

    /// Whatever is undone, every number pasted is the writer's or Iris's, never half of each: undoing
    /// "pay" in "from 1000000 , pay by" pasted "from 1, pay by".
    #[test]
    fn a_number_is_never_put_back_by_halves() {
        let none_made_up = |from: &str, to: &str, off: &[usize]| {
            let a = Answer::tone(from, to, false);
            let all = a.changes().to_vec();
            let skipped: Vec<bool> = (0..all.len()).map(|i| off.contains(&i)).collect();
            let text = final_text(from, to, &a.segments, &all, &skipped).into_owned();
            let known = [numbers(from), numbers(to)].concat();
            for n in numbers(&text) {
                assert!(known.contains(&n), "{n:?} is nobody's: {from:?} → {to:?}, {off:?} undone: {text:?}");
            }
            all.len()
        };
        for (from, to) in [
            ("down from 1000000 , pay by friday", "Down from 1,000,000. Pay by Friday."),
            ("meet at 1030 : bring 2,5 kg", "Meet at 10:30. Bring 2.5 kg"),
            ("call 5551234 - thanks", "Call 555-1234. Thanks"),
            ("due 12/31/2026 or 1 / 2", "Due 31/12/2026 or 1/2"),
            ("i paid 1,000 and left", "I paid 1000, and left"),
            ("价格1000元，请在1030：前付款", "价格1,000元。请在10:30前付款"),
            ("it costs 1000000 euros , ok", "It costs 1\u{202f}000\u{202f}000 euros, okay"),
        ] {
            let n = none_made_up(from, to, &[]);
            assert!(n > 0);
            (0..n).for_each(|i| { none_made_up(from, to, &[i]); });
            (0..n).for_each(|i| { none_made_up(from, to, &(0..n).filter(|k| *k != i).collect::<Vec<_>>()); });
        }
        let mut rng = fastrand::Rng::with_seed(0x1000000);
        let vocab = ["1000000", "1,000,000", "1000", "1,000", "10:30", "1030", "2.5", "2,5", "5", "12/31/2026", "31/12/2026", "555-1234", "5551234", ",", ".", ":", "-", "/", "pay", "Pay", "by", "at"];
        for _ in 0..4000 {
            let some = |rng: &mut fastrand::Rng| (0..rng.usize(1..8)).map(|_| vocab[rng.usize(0..vocab.len())]).collect::<Vec<_>>();
            // A mark sits against the word before it as often as not.
            let text = |rng: &mut fastrand::Rng, w: &[&str]| w.iter().enumerate().map(|(i, w)| if i == 0 || (w.len() == 1 && !w.contains(char::is_numeric) && rng.bool()) { w.to_string() } else { format!(" {w}") }).collect::<String>();
            let a = some(&mut rng);
            let mut b = a.clone();
            for _ in 0..rng.usize(1..4) {
                let i = rng.usize(0..b.len());
                if rng.bool() { b[i] = vocab[rng.usize(0..vocab.len())] } else { b.insert(i, vocab[rng.usize(0..vocab.len())]) }
            }
            let (from, to) = (text(&mut rng, &a), text(&mut rng, &b));
            let n = none_made_up(&from, &to, &[]);
            let off: Vec<usize> = (0..n).filter(|_| rng.bool()).collect();
            none_made_up(&from, &to, &off);
        }
    }

    #[test]
    fn chinese_and_japanese_are_marked_by_the_letter() {
        let (from, to) = ("我明天在去公司找王秀英开会", "我明天再去公司找王秀英开会");
        assert_eq!(words(from, to), pairs(&[("在", "再")]));
        assert_eq!(pasted(from, to, &[0]), from);
        assert_eq!(words("tell 我明天在去公司 to teh team", "tell 我明天再去公司 to the team"), pairs(&[("在", "再"), ("teh", "the")]));
        // An English word in the middle stays whole.
        assert_eq!(words("我用Slak发给你了", "我用Slack发给你了"), pairs(&[("Slak", "Slack")]));
        // Written over is one fix, not confetti; Korean has spaces, so its words stay whole.
        assert_eq!(words("我想说的是这件事情不好", "请大家注意时间安排").len(), 1);
        assert_eq!(words("저는 학교에 갔읍니다", "저는 학교에 갔습니다"), pairs(&[("갔읍니다", "갔습니다")]));
    }

    #[test]
    fn a_fix_turned_off_keeps_its_bold_and_its_link_when_its_pasted() {
        let html = "<b>Abhijyan</b> i recieved <a href=\"https://a.co\">teh doc</a>, and its <i>look</i> fine";
        let (from, to) = ("Abhijyan i recieved teh doc, and its look fine", "Abhijeet I received the doc, and it looks fine");
        let formatted = |off: &[usize]| crate::rich::carry_html(html, from, &pasted(from, to, off));
        assert_eq!(formatted(&[0, 3]).unwrap(), "<b>Abhijyan</b> I received <a href=\"https://a.co\">teh doc</a>, and it <i>looks</i> fine");
        // Any of them, in any mix, goes back with its formatting: never the words alone.
        let n = words(from, to).len();
        assert_eq!(n, 5);
        for mix in 0..1u32 << n {
            let off: Vec<usize> = (0..n).filter(|i| mix & (1 << i) != 0).collect();
            let got = formatted(&off).unwrap_or_else(|| panic!("{off:?} pasted plain"));
            assert!(got.contains("<b>Abhij") && got.contains("<a href=\"https://a.co\">t") && got.contains("<i>look"), "{off:?}: {got}");
        }
    }

    #[test]
    fn a_fix_turned_off_is_the_writers_words_and_the_rest_stay() {
        let (from, to) = ("hey, i have checked the PR and its look fine but ok", "hey, I have checked the PR and it looks fine, but ok");
        assert_eq!(pasted(from, to, &[]), to);
        assert_eq!(pasted(from, to, &[0]), "hey, i have checked the PR and it looks fine, but ok");
        assert_eq!(pasted(from, to, &[1]), "hey, I have checked the PR and its look fine, but ok");
        assert_eq!(pasted(from, to, &[2]), "hey, I have checked the PR and it looks fine but ok");
        assert_eq!(pasted(from, to, &[0, 1, 2]), from);
    }

    #[test]
    fn words_added_and_taken_out_keep_their_spaces() {
        assert_eq!(pasted("go to store now", "go to the store now", &[0]), "go to store now");
        let (from, to) = ("ok i do really really like it", "ok I do really like it.");
        assert_eq!(words(from, to), pairs(&[("i", "I"), ("really", ""), ("", ".")]));
        assert_eq!(pasted(from, to, &[1]), "ok I do really really like it.");
        assert_eq!(pasted(from, to, &[0, 2]), "ok i do really like it");
        // The same word twice: only the one that was turned off comes back.
        assert_eq!(pasted("teh cat and teh dog", "the cat and the dog", &[1]), "the cat and teh dog");
    }

    #[test]
    fn line_breaks_and_emoji_come_through() {
        let (from, to) = ("hi sam\n\ni recieve it 👩🏽‍💻\r\nteh end 🇮🇳", "hi Sam,\n\nI receive it 👩🏽‍💻\r\nthe end 🇮🇳");
        for i in 0..words(from, to).len() {
            let once = pasted(from, to, &[i]);
            assert!(once.contains("👩🏽‍💻\r\n") && once.ends_with("end 🇮🇳") && once.contains("\n\n"), "{once:?}");
        }
        assert_eq!(pasted(from, to, &[0]), "hi sam\n\nI receive it 👩🏽‍💻\r\nthe end 🇮🇳");
        // A line break Iris adds on its own has no mark; it goes along, and is gone when nothing is left on.
        let (from, to) = ("hi sam how are u", "hi sam\nhow are you");
        assert_eq!(words(from, to), pairs(&[("u", "you")]));
        assert_eq!(pasted(from, to, &[0]), from);
        // An emoji taken out can be put back.
        assert_eq!(pasted("done 🎉 ok teh", "done ok the", &[0]), "done 🎉 ok the");
    }

    #[test]
    fn two_spaces_made_one_can_be_put_back() {
        let (from, to) = ("one.  two teh", "one. two the");
        assert_eq!(words(from, to).len(), 2);
        assert_eq!(pasted(from, to, &[0]), "one.  two the");
        assert_eq!(pasted(from, to, &[1]), "one. two teh");
    }

    #[test]
    fn nothing_to_turn_off_where_it_makes_no_sense() {
        let mut p = panel("i recieve it", "I receive it");
        assert_eq!(p.changes().len(), 2);
        // Still coming in, a translation (Fix's or a tone's), nothing to fix.
        let done = p.phase.clone();
        p.phase = Phase::Generating("I rec".into());
        assert_eq!((p.changes().len(), p.toggle(0), p.text()), (0, None, None));
        for a in [Answer::tone(&p.original, "I receive it", true), Answer::fix(&p.original, "I receive it", None, true),
                  Answer::fix(&p.original, &p.original, Some(Verdict::Unchanged), false)] {
            p.phase = Phase::Done(a);
            assert_eq!((p.changes().len(), p.toggle(0)), (0, None));
        }
        // Pieces that don't make up the writer's text (or Iris's): it's pasted as it came.
        let Phase::Done(mut a) = done else { unreachable!() };
        a.segments.pop();
        p.phase = Phase::Done(a);
        assert_eq!((p.changes().len(), p.text().unwrap().as_ref()), (0, "I receive it"));
        assert_eq!(p.toggle(9), None);
    }

    #[test]
    fn the_footer_follows_the_fixes_left_on() {
        let mut p = panel("i recieve teh box", "I receive the box");
        assert_eq!(p.footer().note, Note::Keys { next_tone: true, try_again: true, fixes: true });
        p.copied = true;
        p.retry_note = Some("Came out the same".into());
        assert_eq!(p.toggle(1), Some(true));
        let f = p.footer();
        // Undone with the mouse, the row stays as it was: how many are left is only read aloud.
        assert_eq!((f.note, f.left, f.action), (Note::Keys { next_tone: true, try_again: true, fixes: true }, Some((2, 3)), Action::Replace));
        p.picked = Some(1);
        assert_eq!(p.footer().note, Note::Picked { off: true, why: Some("spelling".into()) });
        p.toggle(0);
        p.toggle(2);
        let f = p.footer();
        assert_eq!((f.action, f.app), (Action::Done, Some(AppLabel::NothingToChange("Slack".into()))));
        p.picked = None;
        // The person did it, and sees it: the keys stay, and ↓ is the way to have one back.
        let f = p.footer();
        assert_eq!((f.note, f.left), (Note::Keys { next_tone: true, try_again: true, fixes: true }, Some((0, 3))));
        assert_eq!(p.text().unwrap(), p.original.as_str());
        // And back on, all of them.
        for i in 0..3 {
            assert_eq!(p.toggle(i), Some(false));
        }
        assert_eq!((p.footer().action, p.footer().left, p.text().unwrap().as_ref()), (Action::Replace, None, "I receive the box"));
        assert!(p.skipped.is_empty());
        // A number left over from an answer with more fixes says nothing.
        p.picked = Some(7);
        assert_eq!(p.footer().note, Note::Keys { next_tone: true, try_again: true, fixes: true });
    }

    #[test]
    fn what_was_turned_off_outlives_a_tone_and_a_try_again() {
        let mut p = panel("ask Abhijyan about teh box", "ask Abhijeet about the box");
        p.toggle(0);
        let fix = p.phase.clone();
        // A tone in between is whole, even where it changes the same word the same way, and each
        // comes back as it was left.
        let tone = Phase::Done(Answer::tone(&p.original, "ask Abhijeet about the box, please", false));
        (p.selected, p.phase) = (1, tone.clone());
        assert_eq!(p.text().unwrap(), "ask Abhijeet about the box, please");
        assert_eq!(p.toggle(1), Some(true));
        assert_eq!(p.text().unwrap(), "ask Abhijeet about teh box, please");
        p.selected = 2;
        assert_eq!(p.text().unwrap(), "ask Abhijeet about the box, please");
        (p.selected, p.phase) = (0, fix);
        assert_eq!(p.text().unwrap(), "ask Abhijyan about the box");
        (p.selected, p.phase) = (1, tone);
        assert_eq!(p.text().unwrap(), "ask Abhijeet about teh box, please");
        p.selected = 0;
        // Try again: the same fix in the same place stays off; a new one for the word comes on.
        p.phase = Phase::Done(Answer::fix(&p.original, "please ask Abhijeet about the box", Some(Verdict::Minor), false));
        assert_eq!(p.text().unwrap(), "please ask Abhijyan about the box");
        p.phase = Phase::Done(Answer::fix(&p.original, "ask Abhishek about the box", Some(Verdict::Minor), false));
        assert_eq!(p.text().unwrap(), "ask Abhishek about the box");
        // The answer itself, which Quick Fix and the next panel may be given, never changed.
        assert_eq!(p.answer().unwrap().text, "ask Abhishek about the box");
    }

    /// Someone pressed ↓ on Professional and nothing happened: undoing was for Fix alone.
    #[test]
    fn a_tones_changes_are_undone_one_by_one() {
        let from = "I've been waiting on the design for the login page and there's no update since monday, can you check with priya";
        let to = "I have been waiting on the design for the login page, and there has been no update since Monday. Could you check with Priya?";
        let mut p = panel(from, to);
        (p.selected, p.phase) = (1, Phase::Done(Answer::tone(from, to, false)));
        assert_eq!(p.footer().note, Note::Keys { next_tone: true, try_again: true, fixes: true });
        let words: Vec<_> = p.changes().into_iter().map(|c| (c.from, c.to)).collect();
        assert_eq!(words[0], ("I've".into(), "I have".into()));
        assert_eq!(p.toggle(0), Some(true));
        assert_eq!(p.text().unwrap(), to.replace("I have", "I've"));
        p.picked = Some(1);
        // No rule says why: a tone's change isn't a mistake put right.
        assert_eq!(p.footer().note, Note::Picked { off: false, why: None });
        assert_eq!(p.footer().left, Some((words.len() - 1, words.len())));
        assert_eq!(p.reasons(&p.changes()).len(), words.len());
        for i in 1..words.len() {
            p.toggle(i);
        }
        assert_eq!((p.footer().action, p.text().unwrap().as_ref()), (Action::Done, from));
        assert_eq!(p.kept_words(), vec![], "a tone's words aren't offered as ones to never change");
        // Words a tone moved are one change, as Fix's are: half of it would say them twice.
        let (from, to) = ("i have explained this issue in this thread and still people are asking me the same questions",
                          "I have explained this issue in this thread, and people are still asking me the same questions.");
        (p.original, p.phase, p.skipped) = (from.into(), Phase::Done(Answer::tone(from, to, false)), vec![]);
        let i = p.changes().iter().position(|c| c.moved == ["still"]).expect("“still” moved");
        p.toggle(i);
        assert_eq!(p.text().unwrap(), "I have explained this issue in this thread, and still people are asking me the same questions.");
    }

    /// Found by a review: ⌘R put the word somewhere else, and it came in undone.
    #[test]
    fn a_word_moved_somewhere_else_is_a_new_change() {
        let from = "We will tomorrow discuss the budget with Sam.";
        let (first, then) = ("We will discuss the budget tomorrow with Sam.", "We will discuss the budget with Sam tomorrow.");
        let mut p = panel(from, first);
        assert_eq!((p.changes().len(), p.toggle(0)), (1, Some(true)));
        assert_eq!(p.text().unwrap(), from);
        p.phase = Phase::Done(Answer::fix(from, then, Some(Verdict::Minor), false));
        assert_eq!(p.changes()[0].moved, ["tomorrow"]);
        assert_eq!(p.text().unwrap(), then);
        p.phase = Phase::Done(Answer::fix(from, first, Some(Verdict::Minor), false));
        assert_eq!(p.text().unwrap(), from, "the one that was undone is still off");
    }

    #[test]
    fn trying_again_keeps_a_move_undone_whichever_side_its_space_is_on() {
        let from = "We will tomorrow discuss the budget with Sam.";
        let to = "We will discuss the budget tomorrow with Sam.";
        let mut p = panel(from, to);
        assert_eq!(p.toggle(0), Some(true));
        // The same move, and a full stop that became "!" elsewhere, which lands the words the
        // other side of the space.
        p.phase = Phase::Done(Answer::fix(from, &to.replace('.', "!"), Some(Verdict::Minor), false));
        assert_eq!(p.text().unwrap(), from.replace('.', "!"));
        // A word only added is the same.
        let (from, to) = ("I sent report to Sam.", "I sent the report to Sam.");
        for (first, then) in [(to.to_string(), to.replace('.', "!")), (to.replace('.', "!"), to.to_string())] {
            let mut p = panel(from, &first);
            assert_eq!(p.toggle(0), Some(true));
            p.phase = Phase::Done(Answer::fix(from, &then, Some(Verdict::Minor), false));
            assert!(!p.text().unwrap().contains("the report"), "{}", p.text().unwrap());
        }
    }

    #[test]
    fn a_word_whose_fix_was_turned_off_is_offered_not_watched() {
        let mut p = panel("ask Abhijyan or Colour about teh box", "ask Abhijeet or Color about the box");
        let Phase::Done(a) = &mut p.phase else { unreachable!() };
        a.keep = pairs(&[("Abhijyan", "Abhijeet"), ("Colour", "Color")]);
        assert_eq!((p.keep().len(), p.kept_words().len()), (2, 0));
        p.toggle(0);
        assert_eq!(p.keep(), pairs(&[("Colour", "Color")]));
        assert_eq!(p.kept_words(), pairs(&[("Abhijyan", "Abhijeet")]));
        // A plain typo turned off isn't a word to keep.
        p.toggle(2);
        assert_eq!(p.kept_words().len(), 1);

        // Whose it is isn't part of the word: "colour's" kept would leave "colour" to be fixed.
        for (from, to) in [("the colour's name", "the color's name"), ("the colour’s name", "the color’s name")] {
            let mut p = panel(from, to);
            assert_eq!(p.keep(), pairs(&[("colour", "color")]));
            p.toggle(0);
            assert_eq!((p.keep(), p.kept_words()), (vec![], pairs(&[("colour", "color")])));
        }
    }

    #[test]
    fn diff_handles_huge_inputs_without_blowing_up() {
        // 3,000 differing punctuation tokens each -> would exceed MAX_DP_CELLS (9M > 4M) and use fallback.
        let a = "a,".repeat(1500);
        let b = "b;".repeat(1500);
        let segs = diff(&a, &b);
        assert!(!segs.is_empty());
        assert_eq!(diff("same", "same"), vec![Seg::Same("same".into())]);
    }
}
