//! Whether the box still holds what the panel's answer was made from. With the panel open somebody can
//! click back into the box and write on, and a Replace would paste over what they wrote, or put the
//! answer where their cursor is.
//!
//! Asked before every Replace from the panel. Whether the panel lost the keyboard (`Asked::taken`) doesn't
//! tell: Windows' panel doesn't look out for it, and a Mac's isn't told of a click back into the app it
//! stands over (seen in TextEdit). A wrong "it changed" keeps the answer out of the text of somebody who did
//! nothing, so both readings are asked for the same way, spaces, line ends and marks nobody sees don't
//! count, a "changed" is looked at again, and a box that can't tell is pasted into as before.

use crate::record::ReplaceWhy;
use crate::source::unseen;
use crate::textbridge::Scope;
use std::time::{Duration, Instant};

/// What the box Iris read says now: only what the scope asks for. `None`: it doesn't say.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Now {
    pub all: Option<String>,
    /// Empty when nothing is selected.
    pub selected: Option<String>,
    /// Another box of the app has the keyboard.
    pub elsewhere: bool,
}

/// How long a box is given to say the same again, in looks (300 ms): an app just back in front may take
/// a moment to name what's selected in it.
const LOOKS_MS: [u64; 4] = [0, 50, 100, 150];
/// A box that takes this long over its looks gets no other.
const LONGEST: Duration = Duration::from_millis(600);

/// Why nothing may be pasted, if so. `drawn`: the box says only what it draws of its text
/// (`textbridge::holds_source`), which is another part once it was scrolled.
pub fn why_not(scope: Scope, read: &str, drawn: bool, mut look: impl FnMut() -> Now, wait: impl Fn(u64)) -> Option<ReplaceWhy> {
    let since = Instant::now();
    let mut why = None;
    for ms in LOOKS_MS {
        wait(ms);
        match judged(scope, read, drawn, &look()) {
            Judged::Same => return None,
            Judged::No(no) => why = Some(no),
            // Once it was sure, only "the same" takes that back.
            Judged::Cant => {}
        }
        if why.is_none() || since.elapsed() > LONGEST {
            break;
        }
    }
    why
}

enum Judged {
    Same,
    No(ReplaceWhy),
    /// It doesn't say, so nobody can tell.
    Cant,
}

fn judged(scope: Scope, read: &str, drawn: bool, now: &Now) -> Judged {
    if now.elsewhere {
        return Judged::No(ReplaceWhy::OtherBox);
    }
    let (said, why) = match scope {
        // Its own copy tells, a moment later (`source::over_source`).
        Scope::WholeField if drawn => return Judged::Cant,
        // An empty box may be one that doesn't say, and there's nothing in it to paste over.
        Scope::WholeField => (now.all.as_deref().filter(|t| !is_blank(t)), ReplaceWhy::Changed),
        Scope::Selection => (now.selected.as_deref(), ReplaceWhy::NoLongerSelected),
    };
    match said {
        None => Judged::Cant,
        Some(t) if if drawn { !is_blank(t) } else { same_words(t, read) } => Judged::Same,
        Some(_) => Judged::No(why),
    }
}

/// A text (in UTF-16, as the Mac counts) without the words from `at` to the end of that line, and those
/// words. `None` when there are none, or nothing stands before them in the line.
pub fn without_end_of_line(units: &[u16], at: usize) -> Option<(String, String)> {
    let ends = |u: &u16| matches!(*u, 0x0A | 0x0D);
    if at == 0 || at >= units.len() || ends(&units[at - 1]) {
        return None;
    }
    let to = units[at..].iter().position(ends).map_or(units.len(), |n| at + n);
    let words = String::from_utf16(&units[at..to]).ok()?;
    let own = String::from_utf16(&[&units[..at], &units[to..]].concat()).ok()?;
    (!is_blank(&words)).then_some((own, words))
}

/// For a selection Iris can only read by copying: `copy` is what the app copies now, none when it copied
/// nothing or a whole line, which is what's done with nothing selected.
pub fn copies_the_same(read: &str, copy: Option<&str>) -> bool {
    // The line's end comes along when it's the line that's copied.
    copy.is_some_and(|copy| same_words(copy, read) && (read.ends_with('\n') || !copy.ends_with('\n')))
}

/// The same characters in the same order. More or fewer spaces are nothing, and neither are the ends of
/// lines and marks nobody sees; a space gone from between two words, or new inside one, is a change.
pub fn same_words(a: &str, b: &str) -> bool {
    let (mut a, mut b) = (Words::of(a), Words::of(b));
    let mut last = None;
    loop {
        match (a.next(), b.next()) {
            (None, None) => return true,
            (Some((x, before_x)), Some((y, before_y))) if x == y => {
                let apart = matches!((before_x, before_y), (Before::Space, Before::Nothing) | (Before::Nothing, Before::Space));
                if apart && last.is_some_and(is_letter) && x.is_alphanumeric() {
                    return false;
                }
                last = Some(x);
            }
            _ => return false,
        }
    }
}

/// Or a mark that belongs to one, as Hindi's do.
fn is_letter(c: char) -> bool {
    c.is_alphanumeric() || !c.is_ascii() && !matches!(c, '\u{A1}'..='\u{BF}' | '\u{2000}'..='\u{206F}' | '\u{3000}'..='\u{303F}')
}

/// What stands before a character: the end of a line counts for more than a space.
#[derive(Clone, Copy, PartialEq)]
enum Before {
    Nothing,
    Space,
    Line,
}

/// Each character people see, with what's before it.
struct Words<'a>(std::str::Chars<'a>);

impl Words<'_> {
    fn of(t: &str) -> Words<'_> {
        Words(t.chars())
    }

    fn next(&mut self) -> Option<(char, Before)> {
        let mut before = Before::Nothing;
        for c in self.0.by_ref() {
            match c {
                '\n' | '\r' | '\u{2028}' | '\u{2029}' => before = Before::Line,
                c if c.is_whitespace() => before = if before == Before::Line { before } else { Before::Space },
                // One in place of a picture, which may be read or not.
                '\u{FFFC}' => before = Before::Line,
                c if unseen(c) || c == '\0' => {}
                c => return Some((c, before)),
            }
        }
        None
    }
}

fn is_blank(t: &str) -> bool {
    Words::of(t).next().is_none()
}

#[cfg(test)]
mod tests {
    use super::{copies_the_same, why_not, Now};
    use crate::record::ReplaceWhy::{self, Changed, NoLongerSelected, OtherBox};
    use crate::textbridge::Scope::{self, Selection, WholeField};
    use std::cell::Cell;

    fn all(t: &str) -> Now {
        Now { all: Some(t.into()), selected: Some(String::new()), elsewhere: false }
    }

    fn picked(t: &str) -> Now {
        Now { selected: Some(t.into()), ..all("one teh cat two") }
    }

    fn asked(scope: Scope, read: &str, now: Now) -> Option<ReplaceWhy> {
        why_not(scope, read, false, || now.clone(), |_| {})
    }

    #[test]
    fn words_after_the_caret_come_off_their_line() {
        let off = |t: &str, at| super::without_end_of_line(&t.encode_utf16().collect::<Vec<_>>(), at);
        assert_eq!(off("hi 👋 sam as soon\nana", 9), Some(("hi 👋 sam\nana".into(), " as soon".into())));
        assert_eq!(off("hi sam\nana x", 11), Some(("hi sam\nana ".into(), "x".into())));
        // Nothing after it, a line of its own, or in the middle of a character.
        for (t, at) in [("hi sam\nana", 6), ("hi sam\nana", 10), ("hi\nsam", 3), ("hi", 0), ("hi 👋", 4), ("hi", 9)] {
            assert_eq!(off(t, at), None, "{t:?} {at}");
        }
    }

    #[test]
    fn newer_words_in_the_box_are_never_pasted_over() {
        for now in ["i saw teh cat and", "And i saw teh cat", "i saw teh cap", "i saw teh cat!", "something else"] {
            assert_eq!(asked(WholeField, "i saw teh cat", all(now)), Some(Changed), "{now}");
        }
        // Words in any script, and a picture character that's written.
        assert_eq!(asked(WholeField, "मैं घर गया", all("मैं घर गयी")), Some(Changed));
        assert_eq!(asked(WholeField, "see you", all("see you 👋")), Some(Changed));
        // A space gone, or a new one in a word.
        assert_eq!(asked(WholeField, "I saw teh black bird", all("I saw teh blackbird")), Some(Changed));
        assert_eq!(asked(WholeField, "teh notebook", all("teh note book")), Some(Changed));
        assert_eq!(asked(WholeField, "मैं घर गया", all("मैं घरगया")), Some(Changed));
    }

    #[test]
    fn once_sure_it_changed_not_saying_is_no_way_back() {
        let answers = |says: &[Now]| {
            let n = Cell::new(0);
            why_not(WholeField, "one", false, || { n.set(n.get() + 1); says[(n.get() - 1).min(says.len() - 1)].clone() }, |_| {})
        };
        assert_eq!(answers(&[all("one two"), Now::default()]), Some(Changed));
        assert_eq!(answers(&[all("one two"), Now::default(), all("one")]), None, "it says the same after all");
        assert_eq!(answers(&[Now::default(), all("one two")]), None, "it doesn't say, as ever");
    }

    #[test]
    fn a_box_thats_stuck_isnt_asked_four_times() {
        let looks = Cell::new(0);
        let stuck = || { looks.set(looks.get() + 1); std::thread::sleep(super::LONGEST + super::Duration::from_millis(10)); all("one two") };
        assert_eq!(why_not(WholeField, "one", false, stuck, |_| {}), Some(Changed));
        assert_eq!(looks.get(), 1);
    }

    #[test]
    fn another_box_of_the_app_is_never_pasted_into() {
        for scope in [WholeField, Selection] {
            for drawn in [false, true] {
                let now = Now { elsewhere: true, ..picked("teh cat") };
                assert_eq!(why_not(scope, "teh cat", drawn, || now.clone(), |_| {}), Some(OtherBox));
            }
        }
    }

    #[test]
    fn the_same_text_read_another_way_is_still_the_same() {
        let read = "teh one\n\n- two\nthree";
        for now in [read, "teh one\r\n\r\n- two\r\nthree\r\n", "teh one\n- two\nthree", "\u{200B}teh one\n\u{FFFC}\n- two\u{A0}\nthree\u{FEFF}", "teh   one - two three", "teh one-\ntwo\nthree", "teh one\n-\ntwo\nthree", "teh one\r\r- two\rthree\0"] {
            assert_eq!(asked(WholeField, read, all(now)), None, "{now:?}");
        }
        // Something is selected in it now, or the cursor stands elsewhere: it's the whole box that counts.
        assert_eq!(asked(WholeField, read, Now { selected: Some("two".into()), ..all(read) }), None);
    }

    #[test]
    fn a_box_that_doesnt_say_is_pasted_into_as_before() {
        for scope in [WholeField, Selection] {
            assert_eq!(asked(scope, "teh cat", Now::default()), None);
        }
        assert_eq!(asked(WholeField, "teh cat", all(" \n")), None, "nothing in it to lose");
        // CodeMirror, scrolled: other lines are drawn, and its own copy is what tells.
        assert_eq!(why_not(WholeField, "line one", true, || all("line ninety"), |_| {}), None);
    }

    #[test]
    fn an_answer_for_selected_words_goes_only_over_them() {
        assert_eq!(asked(Selection, "teh cat", picked("teh cat")), None);
        assert_eq!(asked(Selection, "teh cat", picked("teh cat\r\n")), None);
        assert_eq!(asked(Selection, "teh cat", picked("")), Some(NoLongerSelected), "clicked, or typed over");
        assert_eq!(asked(Selection, "teh cat", picked("two")), Some(NoLongerSelected));
        assert_eq!(asked(Selection, "teh cat", Now { elsewhere: true, ..picked("teh cat") }), Some(OtherBox));
        // Only part of a long selection is drawn: which part doesn't matter, that there is one does.
        assert_eq!(why_not(Selection, "line one", true, || picked("line ninety"), |_| {}), None);
        assert_eq!(why_not(Selection, "line one", true, || picked(""), |_| {}), Some(NoLongerSelected));
    }

    #[test]
    fn a_box_slow_to_say_is_looked_at_again() {
        let (looks, waited) = (Cell::new(0), Cell::new(0));
        let look = || { looks.set(looks.get() + 1); if looks.get() < 3 { picked("") } else { picked("teh cat") } };
        assert_eq!(why_not(Selection, "teh cat", false, look, |ms| waited.set(waited.get() + ms)), None);
        assert_eq!((looks.get(), waited.get()), (3, 150));
        // The same at the first look, which is nearly everybody's: no wait at all.
        let waited = Cell::new(0);
        assert_eq!(why_not(WholeField, "teh cat", false, || all("teh cat"), |ms| waited.set(waited.get() + ms)), None);
        assert_eq!(waited.get(), 0);
    }

    #[test]
    fn a_selection_read_by_copying_is_told_by_a_copy() {
        assert!(copies_the_same("teh cat", Some("teh cat")) && copies_the_same("teh\ncat\n", Some("teh\r\ncat\r\n")));
        assert!(!copies_the_same("teh cat", Some("teh cat\r\n")), "nothing is selected, so the line was copied");
        assert!(!copies_the_same("teh cat", Some("one teh cat two\n")));
        assert!(!copies_the_same("teh cat", None));
        // Slack's own mark, taken out when the text was read.
        assert!(copies_the_same("teh cat", Some("\u{E506}teh cat")));
    }
}
