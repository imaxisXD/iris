//! Windows: whether all of a box's text is really selected before an answer is pasted over it.
//!
//! Some boxes don't answer Ctrl+A (an old-style box with several lines never did). A paste there
//! goes in where the caret is, and leaves the old text beside the new. So the box is asked what's
//! selected in it, and, when that isn't everything, to select it itself. A box that can't say is
//! told by a copy: it holds the words that were read, or it doesn't. One that does say is believed,
//! whatever a copy holds: many editors copy the whole line when nothing is selected. Without either,
//! nothing is pasted (`paste.rs`), and a second paste is made as sure of as the first.

use crate::rich::{is_nothing, list_marker};

/// What a box says is selected in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selected {
    All,
    /// Some of it, or only where the caret is.
    NotAll,
    /// Another box has the keyboard, or none has yet.
    Elsewhere,
    /// It names no selection at all, not even a caret: nothing is selected, or it never tells.
    Nothing,
    /// It doesn't say.
    Unknown,
}

pub trait TextBox {
    fn ctrl_a(&self);
    fn selected(&self) -> Selected;
    /// The box asked to select all its text, with no key.
    fn select_all(&self);
    /// Ctrl+C, and whether it brought every word of the box.
    fn copies_all(&self) -> bool;
    fn wait(&self, ms: u64);
    /// Milliseconds since some moment before.
    fn clock(&self) -> u64;
}

/// How long a box is given to show what Ctrl+A did, in looks (150 ms). Most have by the first.
const AFTER_KEYS_MS: [u64; 6] = [0, 10, 20, 30, 40, 50];
/// The same once it was asked to do it itself (75 ms).
const AFTER_ASKING_MS: [u64; 4] = [0, 10, 25, 40];
/// An app that's stuck takes seconds over each look: it gets no other after this.
const LONGEST_MS: u64 = 400;

/// What's selected once Ctrl+A has been sent: `All` only when the box says so, and `Unknown` for one
/// that doesn't say. That one is asked to select everything all the same, for a copy to tell.
pub fn after_ctrl_a(text: &impl TextBox) -> Selected {
    let since = text.clock();
    let mut seen = settled(text, &AFTER_KEYS_MS, since);
    if !matches!(seen, Selected::All | Selected::Elsewhere) && text.clock() - since < LONGEST_MS {
        text.select_all();
        seen = settled(text, &AFTER_ASKING_MS, text.clock());
    }
    if seen == Selected::Nothing { Selected::Unknown } else { seen }
}

fn settled(text: &impl TextBox, looks_ms: &[u64], since: u64) -> Selected {
    let mut seen = Selected::Unknown;
    for &ms in looks_ms {
        text.wait(ms);
        seen = text.selected();
        if matches!(seen, Selected::All | Selected::Unknown) || text.clock() - since >= LONGEST_MS {
            break;
        }
    }
    seen
}

/// Ctrl+A again, for a second paste, and whether everything is surely selected.
pub fn all_again(text: &impl TextBox) -> bool {
    text.ctrl_a();
    match after_ctrl_a(text) {
        Selected::All => true,
        Selected::Unknown => text.copies_all(),
        _ => false,
    }
}

/// Whether a copy holds all of a box's text, mark for mark. What belongs to the page and not to the
/// text may differ: spaces and the ends of lines, a list's own bullets and numbers, and a picture,
/// which is one odd character in the box and its description in the copy.
pub fn holds_all(text: &str, copy: &str) -> bool {
    // An editor that copies the line when nothing is selected brings the line's end along.
    if !text.trim_end().contains('\n') && !text.ends_with('\n') && copy.ends_with('\n') {
        return false;
    }
    let text: Vec<char> = text.chars().collect();
    let copy: Vec<char> = copy.chars().collect();
    text.iter().any(|&c| !is_blank(c)) && matches_from(&text, &copy, 0, 0, &mut 200_000)
}

/// Whether what a box has before or after what's selected in it is nothing anybody wrote: a list draws its
/// own dot or number, and a page may have a mark or an empty line there.
#[cfg(any(windows, test))]
pub fn nothing_written(t: &str) -> bool {
    let t: Vec<char> = t.chars().filter(|c| !is_blank(*c) && *c != PICTURE).collect();
    t.is_empty() || list_marker(&t, 0) == Some(t.len()) && !t.iter().any(|c| c.is_alphabetic())
}

const PICTURE: char = '\u{FFFC}';
/// The longest description of a picture that's looked past.
const LONGEST_DESCRIPTION: usize = 300;

fn is_blank(c: char) -> bool {
    c != PICTURE && (c.is_whitespace() || is_nothing(c) || matches!(c, '\u{200C}'..='\u{200F}' | '\u{FE0E}' | '\u{FE0F}' | '\0'))
}

/// `looks`: how many more characters may be compared after a picture, so odd texts can't take long.
fn matches_from(text: &[char], copy: &[char], mut t: usize, mut c: usize, looks: &mut usize) -> bool {
    loop {
        while text.get(t).is_some_and(|&x| is_blank(x)) {
            t += 1;
        }
        while copy.get(c).is_some_and(|&x| is_blank(x)) {
            c += 1;
        }
        match (text.get(t), copy.get(c)) {
            (None, None) => return true,
            (Some(x), Some(y)) if x == y => {
                t += 1;
                c += 1;
            }
            (Some(&PICTURE), _) => {
                // Whatever the copy has for it, up to where the text goes on.
                return (c..=copy.len().min(c + LONGEST_DESCRIPTION)).any(|c| {
                    *looks = looks.saturating_sub(1);
                    *looks > 0 && matches_from(text, copy, t + 1, c, looks)
                });
            }
            (x, y) => {
                if let Some(end) = x.and_then(|_| list_marker(text, t)) {
                    t = end;
                } else if let Some(end) = y.and_then(|_| list_marker(copy, c)) {
                    c = end;
                } else {
                    return false;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{after_ctrl_a, all_again, holds_all, Selected, TextBox};
    use std::cell::{Cell, RefCell};

    /// A box with its caret at the start.
    struct Fake {
        text: RefCell<String>,
        all: Cell<bool>,
        /// When Ctrl+A shows, in ms. `None`: never.
        answers_keys: Option<u64>,
        selects_itself: bool,
        says: Option<Selected>,
        /// Ctrl+C with nothing selected brings the whole line.
        copies_the_line: bool,
        /// How long a look takes.
        look_ms: u64,
        looks: Cell<usize>,
        asked: Cell<bool>,
        clock: Cell<u64>,
    }

    fn a_box(answers_keys: Option<u64>) -> Fake {
        Fake {
            text: RefCell::new("i will send teh report".into()),
            all: Cell::new(false),
            answers_keys,
            selects_itself: true,
            says: None,
            copies_the_line: false,
            look_ms: 0,
            looks: Cell::new(0),
            asked: Cell::new(false),
            clock: Cell::new(0),
        }
    }

    impl TextBox for Fake {
        fn ctrl_a(&self) {}
        fn selected(&self) -> Selected {
            self.looks.set(self.looks.get() + 1);
            self.clock.set(self.clock.get() + self.look_ms);
            if self.answers_keys.is_some_and(|ms| self.clock.get() >= ms) {
                self.all.set(true);
            }
            self.says.unwrap_or(if self.all.get() { Selected::All } else { Selected::NotAll })
        }
        fn select_all(&self) {
            self.asked.set(true);
            self.all.set(self.all.get() || self.selects_itself);
        }
        fn copies_all(&self) -> bool {
            self.all.get() || self.copies_the_line
        }
        fn wait(&self, ms: u64) {
            self.clock.set(self.clock.get() + ms);
        }
        fn clock(&self) -> u64 {
            self.clock.get()
        }
    }

    /// What the box holds after a paste, if it was sure enough to make one.
    fn pasted(b: &Fake) -> String {
        if all_again(b) {
            let old = if b.all.get() { String::new() } else { b.text.borrow().clone() };
            *b.text.borrow_mut() = format!("I will send the report{old}");
        }
        b.text.borrow().clone()
    }

    #[test]
    fn a_box_that_ignores_ctrl_a_never_holds_both_texts() {
        let b = a_box(None);
        assert_eq!(pasted(&b), "I will send the report");
        assert!(b.asked.get());
        let stubborn = Fake { selects_itself: false, ..a_box(None) };
        assert_eq!(pasted(&stubborn), "i will send teh report");
    }

    #[test]
    fn a_second_paste_is_as_sure_as_the_first() {
        for says in [Selected::Unknown, Selected::Nothing] {
            // The first paste didn't land, and nothing is selected any more.
            let silent = Fake { says: Some(says), ..a_box(None) };
            assert_eq!(pasted(&silent), "I will send the report");
            assert!(silent.asked.get(), "it has to be asked again");
            let stubborn = Fake { says: Some(says), selects_itself: false, ..a_box(None) };
            assert_eq!(pasted(&stubborn), "i will send teh report");
        }
    }

    #[test]
    fn a_copy_never_overrules_a_box_that_says_no() {
        for says in [Selected::NotAll, Selected::Elsewhere] {
            let editor = Fake { says: Some(says), selects_itself: false, copies_the_line: true, ..a_box(None) };
            assert_eq!(pasted(&editor), "i will send teh report");
        }
        let other = Fake { says: Some(Selected::Elsewhere), ..a_box(None) };
        assert_eq!(after_ctrl_a(&other), Selected::Elsewhere);
        assert!(!other.asked.get(), "the keys go to another box");
    }

    #[test]
    fn a_box_that_answers_ctrl_a_is_neither_asked_nor_waited_for() {
        let b = a_box(Some(0));
        assert_eq!(pasted(&b), "I will send the report");
        assert!(!b.asked.get() && b.clock.get() == 0);
    }

    #[test]
    fn a_box_that_answers_ctrl_a_late_is_waited_for() {
        let b = a_box(Some(100));
        assert_eq!(pasted(&b), "I will send the report");
        assert!(!b.asked.get());
    }

    #[test]
    fn a_box_that_doesnt_say_isnt_waited_for() {
        let silent = Fake { says: Some(Selected::Unknown), ..a_box(None) };
        assert_eq!(after_ctrl_a(&silent), Selected::Unknown);
        assert_eq!(silent.clock.get(), 0, "waiting tells nothing more");
        assert!(silent.asked.get());
    }

    #[test]
    fn a_stuck_app_gets_one_look() {
        for says in [Selected::Elsewhere, Selected::NotAll, Selected::Unknown] {
            let stuck = Fake { says: Some(says), look_ms: 20_000, ..a_box(None) };
            assert_eq!(after_ctrl_a(&stuck), says);
            assert_eq!(stuck.looks.get(), 1);
            assert!(!stuck.asked.get());
        }
    }

    #[test]
    fn a_copy_holds_all_only_with_every_mark() {
        assert!(holds_all("One\n\u{A0}two", "One\r\n\r\ntwo\r\n"));
        assert!(holds_all("👍!", "👍!"));
        for (text, part) in [("One two", "One"), ("One", "One two"), ("Hello!", "Hello"), ("Hello 👍", "Hello"), ("“Hi”", "Hi”"), ("👍", ""), ("", ""), ("👍", "👎")] {
            assert!(!holds_all(text, part), "{text:?} {part:?}");
        }
        // Invisible marks one side has and the other hasn't.
        assert!(holds_all("❤ \u{200F}שלום", "❤\u{FE0F} שלום") && holds_all("co\u{AD}op\u{200B}", "coop"));
    }

    #[test]
    fn a_list_and_its_copy_are_the_same_text() {
        assert!(holds_all("Two things:\n1. One\n2. Two.", "Two things:\r\nOne\r\nTwo."));
        assert!(holds_all("• one\n• two", "one\ntwo") && holds_all("one\ntwo", "- one\n- two"));
        assert!(holds_all("a. One\nb) Two", "One\nTwo"));
        assert!(!holds_all("1. One\n2. Two.", "One\nTwo"), "the last mark is missing");
        assert!(!holds_all("1. One\n2. Two", "Two"));
        assert!(!holds_all("No. I saw teh cat", "I saw teh cat"), "a word, not a list's number");
    }

    #[test]
    fn only_a_lists_own_sign_may_stand_outside_whats_selected() {
        for t in ["", "\n", "\u{200B}\n\u{FFFC}\n", "• ", "1. ", "\n12) "] {
            assert!(super::nothing_written(t), "{t:?}");
        }
        for t in ["No. ", "a. ", "1. I", ".", "so "] {
            assert!(!super::nothing_written(t), "{t:?}");
        }
    }

    #[test]
    fn a_picture_may_be_copied_as_its_description() {
        for copy in ["see  now", "see a cat, asleep now", "see :cat: now", "see \u{FFFC} now"] {
            assert!(holds_all("see \u{FFFC} now", copy), "{copy}");
        }
        assert!(holds_all("nice \u{FFFC}", "nice :+1:") && holds_all("\u{FFFC}\u{FFFC} ok", "one two ok"));
        assert!(!holds_all("see \u{FFFC} now", "see a cat") && !holds_all("see \u{FFFC} now", "a cat now"));
        // Many of them, and no end that fits: it gives up soon.
        assert!(!holds_all(&("\u{FFFC}a".repeat(60) + "!"), &"a".repeat(400)));
    }

    #[test]
    fn a_line_copied_with_its_end_proves_nothing() {
        assert!(!holds_all("i will send teh report", "i will send teh report\r\n"));
        assert!(holds_all("one\ntwo", "one\r\ntwo\r\n"));
    }
}
