//! Windows: the lines of a box in a page, as the page has them.
//!
//! Chromium (Edge, Chrome, Electron apps) reads out a box as one string, and gets its lines wrong
//! in two ways. An empty line that is a block of its own (`<div><br></div>`: what CodeMirror,
//! ProseMirror, Quill, Lexical and plain boxes make) says its own line break in place of the one
//! between two blocks, so each gap between two paragraphs is one line break short, and a gap of one
//! empty line isn't there at all. And a small part inside a line (a list's drawn bullet, a link) gets a
//! line break before and after it.
//!
//! The pieces the box is made of tell both, so the lines are put right by them. When the pieces
//! don't spell what the box says, it's left as it was said.

use crate::rich::is_nothing;

/// One piece of a box, in reading order: words, a line break, a picture.
#[derive(Clone, Debug, Default)]
pub struct Piece {
    pub text: String,
    /// Which of the box's own parts it's in (a paragraph, a line, a whole list).
    pub part: usize,
    /// All there is in its block, and it's a line break: an empty line.
    pub empty_line: bool,
    /// Nobody would call it anything: a picture with no words of its own, an arrow, a bullet.
    pub unnamed: bool,
    /// Left, top, right, bottom on screen, when it shows.
    pub place: Option<[i32; 4]>,
}

/// The box's text with its lines put right, and for each character where in `said` it comes from.
pub struct Lines {
    chars: Vec<(char, usize)>,
}

impl Lines {
    pub fn text(&self) -> String {
        self.chars.iter().map(|c| c.0).collect()
    }

    /// The part of it that's `from..to` of what the box said, counted in characters.
    pub fn part(&self, from: usize, to: usize) -> String {
        self.chars.iter().filter(|c| (from..to).contains(&c.1)).map(|c| c.0).collect()
    }
}

/// `None`: the pieces aren't what the box said.
pub fn lines(said: &str, pieces: &[Piece]) -> Option<Lines> {
    let said: Vec<char> = said.chars().collect();
    // Where each piece is in what was said, with only line breaks between them.
    let mut found: Vec<(&Piece, usize, usize)> = vec![];
    let mut at = 0;
    for p in pieces.iter().filter(|p| !p.text.is_empty()) {
        let text: Vec<char> = p.text.chars().collect();
        let mut start = at;
        while !said[start.min(said.len())..].starts_with(&text) {
            // A picture may not be said at all.
            if said.get(start) != Some(&'\n') {
                break;
            }
            start += 1;
        }
        if !said[start.min(said.len())..].starts_with(&text) {
            if p.text == PICTURE {
                continue;
            }
            return None;
        }
        at = start + text.len();
        found.push((p, start, at));
    }
    if said[at..].iter().any(|c| *c != '\n') {
        return None;
    }

    let mut out: Vec<(char, usize)> = vec![];
    // The last piece with something to see, and the breaks said since.
    let mut last: Option<&Piece> = None;
    let mut breaks: Vec<usize> = vec![];
    let mut nothing_between = false;
    let mut end = 0;
    for (i, &(p, start, stop)) in found.iter().enumerate() {
        breaks.extend(end..start);
        end = stop;
        if is_a_mark(p) {
            nothing_between = true;
            continue;
        }
        match last {
            // Around what nobody sees at the start there's no line.
            None if nothing_between => {}
            None => out.extend(breaks.iter().map(|&b| ('\n', b))),
            Some(before) if !breaks.is_empty() && in_one_line(before, p, nothing_between) => {}
            // After an empty line the line is a new one already.
            Some(before) if nothing_between && before.text.ends_with('\n') => {}
            Some(_) if nothing_between => out.extend(breaks.first().map(|&b| ('\n', b))),
            Some(before) => {
                out.extend(breaks.iter().map(|&b| ('\n', b)));
                // The break between two blocks, which this empty line said its own in place of.
                let more = found[i..].iter().any(|(later, ..)| !later.empty_line && !is_a_mark(later));
                // A Chromium that says both says one after the last of the empty lines.
                let short = found[i..].windows(2).find(|two| !two[1].0.empty_line).is_some_and(|two| two[0].2 == two[1].1);
                if short && p.empty_line && breaks.is_empty() && !before.text.ends_with('\n') && more {
                    out.push(('\n', start));
                }
            }
        }
        breaks.clear();
        nothing_between = false;
        out.extend((start..stop).map(|i| (said[i], i)));
        last = Some(p);
    }
    if !nothing_between {
        out.extend((end..said.len()).map(|i| (said[i], i)));
    }
    Some(Lines { chars: out })
}

/// What Chromium says for a picture, a tick box or a button.
pub const PICTURE: &str = "\u{FFFC}";

/// Drawn or put there by the page, and no part of the text.
fn is_a_mark(p: &Piece) -> bool {
    p.text.chars().all(is_nothing) && (p.unnamed || p.text != PICTURE)
}

/// Whether `b` goes on in the line `a` is in, though a break was said between them.
fn in_one_line(a: &Piece, b: &Piece, nothing_between: bool) -> bool {
    let (Some([a_left, top, right, bottom]), Some([left, b_top, b_right, b_bottom])) = (a.place, b.place) else { return false };
    let beside = b_top < bottom - (bottom - top).min(b_bottom - b_top) / 2 && b_bottom > top;
    // Two cells of a table are beside each other too, with room between them; in Arabic the next is to the left.
    let spaced = a.text.ends_with(char::is_whitespace) || b.text.starts_with(char::is_whitespace);
    a.part == b.part && beside && (spaced || nothing_between || (left - right).max(a_left - b_right) <= 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines 20 high, each its own part of the box; "" is an empty line.
    fn blocks(lines: &[&str]) -> Vec<Piece> {
        lines.iter().enumerate().map(|(i, l)| match *l {
            "" => Piece { text: "\n".into(), part: i, empty_line: true, ..Default::default() },
            l => Piece { text: l.into(), part: i, place: Some([0, 20 * i as i32, 9 * l.len() as i32, 20 * i as i32 + 20]), ..Default::default() },
        }).collect()
    }

    /// As Chromium says it: measured in Edge and Obsidian.
    fn said(pieces: &[Piece]) -> String {
        let mut out = String::new();
        for p in pieces {
            if !out.is_empty() && !out.ends_with('\n') && !p.empty_line {
                out.push('\n');
            }
            out += &p.text;
        }
        out
    }

    fn read(lines_in: &[&str]) -> String {
        let pieces = blocks(lines_in);
        lines(&said(&pieces), &pieces).unwrap().text()
    }

    #[test]
    fn empty_lines_are_all_there() {
        assert_eq!(said(&blocks(&["one", "", "two"])), "one\ntwo");
        for text in ["one\ntwo", "one\n\ntwo", "one\n\n\ntwo", "one\n\n\n\ntwo", "\none", "\n\none\n\ntwo", "one\n", "one\n\ntwo\n", "one\n\ntwo\n\n", "one"] {
            assert_eq!(read(&text.split('\n').collect::<Vec<_>>()), text);
        }
    }

    #[test]
    fn breaks_written_inside_a_block_stay() {
        // <br> and <br><br> in one paragraph: said right already.
        let p = |t: &str| Piece { text: t.into(), ..Default::default() };
        assert_eq!(lines("one\n\ntwo", &[p("one"), p("\n"), p("\n"), p("two")]).unwrap().text(), "one\n\ntwo");
        assert_eq!(lines("one\n\ntwo", &[p("one\n\ntwo")]).unwrap().text(), "one\n\ntwo");
        // Should Chromium put this right one day, nothing is added.
        assert_eq!(lines("one\n\ntwo", &[p("one"), Piece { empty_line: true, ..p("\n") }, p("two")]).unwrap().text(), "one\n\ntwo");
    }

    #[test]
    fn a_part_drawn_in_a_line_doesnt_break_it() {
        let at = |t: &str, x: i32, w: i32, y: i32| Piece { text: t.into(), part: y as usize, place: Some([x, y, x + w, y + 20]), ..Default::default() };
        let mark = |t: &str, y: i32| Piece { text: t.into(), part: y as usize, unnamed: true, ..Default::default() };
        // Obsidian's heading and list, as measured.
        let pieces = [mark("\u{200B}", 0), mark(PICTURE, 0), at("# ", 0, 20, 0), at("Title", 20, 50, 0),
            mark("\u{200B}", 30), at("-", 10, 5, 30), mark("\u{200B}", 30), at(" ", 15, 4, 30), at("one", 24, 30, 30),
            at("see ", 0, 30, 60), at("this", 30, 30, 60), at(".", 60, 4, 60)];
        let text = "\u{200B}\n\u{FFFC}\n# Title\n\u{200B}\n-\n\u{200B} \none\nsee \nthis\n.";
        assert_eq!(lines(text, &pieces).unwrap().text(), "# Title\n- one\nsee this.");
        // After an empty line: a task's box, and a quote's edge.
        let empty = Piece { text: "\n".into(), part: 1, empty_line: true, ..Default::default() };
        let pieces = [at("one", 0, 30, 0), empty.clone(), mark(PICTURE, 40), at(" task", 20, 50, 40), empty, mark("\u{200B}", 80), at("> two", 0, 50, 80)];
        assert_eq!(lines("one\n\u{FFFC}\n task\n\u{200B}\n> two", &pieces).unwrap().text(), "one\n\n task\n\n> two");
        // Two cells, and two lines of one list, are still apart; a named picture stays.
        let cells = [at("a", 0, 10, 0), at("b", 20, 10, 0)];
        assert_eq!(lines("a\nb", &cells).unwrap().text(), "a\nb");
        // In Arabic the next cell is to the left.
        let cells = [at("a", 20, 10, 0), at("b", 0, 10, 0)];
        assert_eq!(lines("a\nb", &cells).unwrap().text(), "a\nb");
        let list = [at("a", 0, 10, 0), Piece { part: 0, ..at("b", 0, 10, 20) }];
        assert_eq!(lines("a\nb", &list).unwrap().text(), "a\nb");
        let cat = Piece { unnamed: false, ..mark(PICTURE, 0) };
        assert_eq!(lines("a\u{FFFC}", &[at("a", 0, 10, 0), cat]).unwrap().text(), "a\u{FFFC}");
    }

    #[test]
    fn a_part_of_it_has_its_empty_lines_too() {
        let pieces = blocks(&["one", "", "two", "", "three"]);
        let all = lines("one\ntwo\nthree", &pieces).unwrap();
        assert_eq!(all.part(0, 7), "one\n\ntwo");
        assert_eq!(all.part(1, 5), "ne\n\nt");
        assert_eq!(all.part(4, 7), "two");
    }

    #[test]
    fn pieces_that_dont_spell_it_change_nothing() {
        assert!(lines("one\ntwo", &blocks(&["one", "", "too"])).is_none());
        assert!(lines("one\ntwo and more", &blocks(&["one", "", "two"])).is_none());
        assert!(lines("", &blocks(&["one"])).is_none());
    }
}
