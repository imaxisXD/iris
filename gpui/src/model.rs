//! What the panel shows, without any drawing: the word diff (`WordDiff`), the footer's rules
//! (`PanelFooter`) and the made-up states the Swift app draws for its design check
//! (`PanelStates`), ported from IrisCore so both apps draw the same states from the same rules.

use unicode_segmentation::UnicodeSegmentation;

/// A piece of the answer against the draft.
#[derive(Clone, Debug, PartialEq)]
pub enum Seg {
    Same(String),
    Removed(String),
    Added(String),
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

/// `WordDiff.diff`: the longest common run of words, a lone space between two changes folded
/// into the change, removals before additions, neighbours merged. Strips unchanged prefix/suffix
/// and caps DP table cells (matching Swift's `WordDiff.maxDPTableCells`) so long drafts stay fast.
pub fn diff(old: &str, new: &str) -> Vec<Seg> {
    const MAX_DP_CELLS: usize = 4_000_000;
    if old == new {
        return if old.is_empty() { vec![] } else { vec![Seg::Same(old.into())] };
    }
    let a = tokenize(old);
    let b = tokenize(new);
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

fn merge(segments: Vec<Seg>) -> Vec<Seg> {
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
    /// Words Iris changed that the writer might put back (`WordWatch.candidates`): (from, to).
    pub keep: Vec<(String, String)>,
}

impl Answer {
    pub fn fix(from: &str, to: &str, verdict: Option<Verdict>, translated: bool) -> Answer {
        Answer { fix: true, text: to.into(), segments: diff(from, to), verdict, translated, keep: vec![] }
    }
    pub fn tone(from: &str, to: &str, translated: bool) -> Answer {
        Answer { fix: false, text: to.into(), segments: diff(from, to), verdict: None, translated, keep: vec![] }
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
    Keys { next_tone: bool, try_again: bool },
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

    pub fn footer(&self) -> Footer {
        let fix = self.fix_selected();
        let (action, clean, done) = match &self.phase {
            Phase::Preparing | Phase::Generating(_) => (if fix { Action::Checking } else { Action::Writing }, false, None),
            Phase::Failed(f) => (if f.can_retry { Action::TryAgain } else { Action::None }, false, None),
            Phase::Done(a) => {
                let action = if a.verdict == Some(Verdict::Unchanged) {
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
        } else if let Some(a) = done {
            if a.translated {
                Note::Translated
            } else if a.fix && a.verdict == Some(Verdict::Heavy) {
                Note::BigRewrite
            } else {
                Note::Keys { next_tone: tones > 1, try_again: true }
            }
        } else if let Phase::Failed(f) = &self.phase {
            Note::Problem(f.note.to_string())
        } else {
            Note::None
        };
        let next_tone = matches!(note, Note::Problem(_)) && tones > 1;
        Footer { note, app, action, next_tone }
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
    };
    let s = |caption: &str, panel: Panel| State { caption: caption.into(), panel };
    let long = |mut p: Panel| {
        p.app_name = Some(LONG.0.into());
        p.app_bundle = Some(LONG.1.into());
        p
    };
    let toned = |p: Panel| Panel { selected: 1, ..p };
    let minor = || fix(original, fixed, Some(Verdict::Minor));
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
        s("Fix · waking the model", base(original, Phase::Preparing)),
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
        let s = states();
        assert_eq!(s.len(), 32);
        let f = s[8].panel.footer();
        assert_eq!((f.note, f.action), (Note::LooksGood, Action::Done));
        assert_eq!(f.app, Some(AppLabel::NothingToChange("Slack".into())));
        let f = s[11].panel.footer();
        assert_eq!((f.note, f.action, f.next_tone), (Note::Problem("ran out of time. one more go?".into()), Action::TryAgain, true));
        let f = s[22].panel.footer();
        assert_eq!((f.note, f.action, f.app), (Note::Problem("too short. give me a sentence".into()), Action::None, None));
        assert_eq!(s[5].panel.footer().note, Note::BigRewrite);
        assert_eq!(s[4].panel.footer().action, Action::Copy);
    }

    #[test]
    fn single_tone_hides_next_tone_and_blank_app_hides_tape() {
        let mut p = states()[1].panel.clone();
        p.tones = vec!["Fix".into()];
        p.app_name = Some("   ".into());
        let f = p.footer();
        assert_eq!(f.note, Note::Keys { next_tone: false, try_again: true });
        assert_eq!(f.app, None);

        p.phase = Phase::Failed(TIMED_OUT);
        assert!(!p.footer().next_tone);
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
