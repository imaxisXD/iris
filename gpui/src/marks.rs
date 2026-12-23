//! A single mark on the panel's paper: one fix (`model::Change`), which can be pointed at, clicked
//! off and on again, and reached from the keyboard (↓ ↑ to it, Space to turn it off). `panel.rs`
//! prints Iris's words and the writer's; this draws what says a mark can be touched, and hears it.
//!
//! What each state looks like (DESIGN.md, "Turning one fix off"):
//! - **On:** as the panel has always drawn it: the writer's word struck, Iris's on the pink plate.
//! - **Off:** the writer's own words, not struck, with a row of pen dots under them: the dots a
//!   proofreader puts under a word to say "leave this as it was". Words Iris only wanted to add
//!   have nothing to put back, so a small pen caret stands where they would have gone.
//! - **Blank lines Iris took out** leave no word either way: the Return key's bent arrow at the end
//!   of the line above, struck while they're gone, over the dots when they're back.
//! - **Pointed at:** the grey pen wash every control has. **On the keyboard's fix:** the pen ring.
//!
//! **For anything that hangs off a mark** (a word on why the fix was made): `pointed` says which
//! fix the pointer or the keyboard is on, by its place in `Panel::changes`, and `bounds` says where
//! its mark was last drawn, in the window. `help` is the line shown and read aloud for it.

use gpui::{AnyElement, AnyView, App, AppContext, Bounds, Context, Div, InteractiveElement, IntoElement, ParentElement, Pixels, Render, Role, SharedString, StatefulInteractiveElement, Styled, Toggled, Window, div, px};

use crate::interact::{Act, Live};
use crate::model::{Change, Panel};
use crate::parts::*;
use crate::pen::Pen;
use crate::riso::{self, Plate, col, hue, ink, over};

/// The least room a mark gives the pointer: a comma is 8 points wide.
const REACH: f32 = 20.0;

/// What a mark stands on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum On {
    Words,
    /// The blank where Iris's words were left out. The number is where the caret points.
    Gap(f32),
    /// The room kept for the blank lines' sign.
    Lines,
}

/// One line's part of a mark: a fix that wraps has one on each line, and one that moved words has
/// one where they were and one where they are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    /// Which fix, by its place in `Panel::changes`.
    pub index: usize,
    /// Its place among that fix's own pieces, and how many of them there are: 0 is the one
    /// VoiceOver finds.
    pub part: usize,
    pub parts: usize,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    /// Turned off by the writer.
    pub off: bool,
    pub on: On,
}

/// The name a fix's mark goes by in `Live` (hover, press, where it was drawn).
fn id(index: usize, part: usize) -> String {
    if part == 0 { format!("fix-{index}") } else { format!("fix-{index}-{part}") }
}

/// The fix the pointer is on, or else the one the keyboard is on: its place in `Panel::changes`.
#[allow(dead_code)]
pub fn pointed(p: &Panel, live: &Live) -> Option<usize> {
    (0..p.changes().len()).find(|&i| (0..MOST_PARTS).any(|part| live.is_hovered(&id(i, part)))).or(p.picked)
}

/// Where fix `index`'s mark was last drawn, in the window: one for each of its parts, the first
/// one first. Empty when it isn't drawn (scrolled well out of view).
#[allow(dead_code)]
pub fn bounds(live: &Live, index: usize) -> Vec<Bounds<Pixels>> {
    (0..MOST_PARTS).map_while(|part| live.bounds(&id(index, part))).collect()
}

/// Lines a mark is looked for on: a fix longer than this is a rewritten paragraph.
#[allow(dead_code)]
const MOST_PARTS: usize = 8;

/// What a press on the mark does, in the words the footer uses, and Iris's word once it's off
/// (it's no longer on the paper to read).
pub fn help(c: &Change, off: bool) -> String {
    if let Some(lines) = blank_lines(c) {
        return if off { format!("Fix it again: take out {lines}") } else { format!("Undo this fix: put {lines} back") };
    }
    if !off {
        return "Undo this fix".into();
    }
    if !c.moved.is_empty() {
        return match crate::reasons::moved(&c.moved) {
            crate::reasons::Reason::Moved(w) => format!("Fix it again: move “{w}”"),
            _ => "Fix it again: change the order".into(),
        };
    }
    match (c.to.trim(), c.from.trim()) {
        ("", "") => "Fix it again".into(),
        ("", from) => format!("Fix it again: take out “{from}”"),
        (to, _) => format!("Fix it again: “{to}”"),
    }
}

/// "a blank line" or "2 blank lines", when taking them out is all the fix does.
fn blank_lines(c: &Change) -> Option<String> {
    let only_spaces = c.from.trim().is_empty() && c.to.trim().is_empty();
    match crate::model::breaks(&c.from).saturating_sub(crate::model::breaks(&c.to)) {
        0 => None,
        _ if !only_spaces || c.to.contains(' ') => None,
        1 => Some("a blank line".into()),
        n => Some(format!("{n} blank lines")),
    }
}

/// The fix read aloud: what it changes and why, as a tick box that's ticked while the fix is on.
pub fn spoken(c: &Change, why: Option<&str>) -> String {
    let what = match (blank_lines(c), c.from.trim(), c.to.trim()) {
        _ if !c.moved.is_empty() => format!("Fix: {}", moved(c)),
        (Some(lines), ..) => format!("Fix: take out {lines}"),
        (_, "", "") => "Fix: spaces".into(),
        (_, "", to) => format!("Fix: add {}", said(to)),
        (_, from, "") => format!("Fix: take out {}", said(from)),
        (_, from, to) => format!("Fix: {} to {}", said(from), said(to)),
    };
    match why {
        Some(why) => format!("{what}. Why: {why}"),
        None => what,
    }
}

/// What a fix that moved words does: "move “not”, add “do”".
fn moved(c: &Change) -> String {
    let (gone, new) = crate::moves::besides(c);
    let mut says = match &c.moved[..] {
        [w] => format!("move “{w}”"),
        all => format!("change the order of {}", all.iter().map(|w| format!("“{w}”")).collect::<Vec<_>>().join(" and ")),
    };
    for (does, words) in [("take out", gone), ("add", new)] {
        if !words.is_empty() {
            says += &format!(", {does} “{words}”");
        }
    }
    says
}

/// An editor's note on a fix: `why` it was made, in brush, over what a click does, on the paper
/// every tooltip is on.
pub fn note(why: &str, then: &str) -> Div {
    div()
        .max_w(z(340.0))
        .flex()
        .flex_col()
        .gap(z(1.0))
        .px(z(9.0))
        .py(z(4.0))
        .rounded(z(4.0))
        .bg(col(ink::PAPER))
        .border_1()
        .border_color(over(hue::I12, 0.35, ink::PAPER))
        .child(styled(brush(16.0), hue::I12).child(why.to_string()))
        .child(styled(caption(), hue::I11).child(then.to_string()))
}

/// What pointing at a mark shows after a moment: the note when a rule is sure why, else just what
/// a click does. Under the line, so it never covers the words it's about.
fn tip(why: Option<String>, then: String, cx: &mut App) -> AnyView {
    let drop = 0.7 * LINE * zoom();
    let Some(why) = why else { return tooltip_below(then, drop, cx) };
    struct Note(String, String, f32);
    impl Render for Note {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().pt(px(self.2)).child(note(&self.0, &self.1))
        }
    }
    cx.new(|_| Note(why, then, drop)).into()
}

/// A mark on its own says nothing aloud, so the common ones go by name.
fn said(s: &str) -> String {
    match s {
        "," => "a comma".into(),
        "." => "a full stop".into(),
        "?" => "a question mark".into(),
        "!" => "an exclamation mark".into(),
        ":" => "a colon".into(),
        ";" => "a semicolon".into(),
        "'" | "’" => "an apostrophe".into(),
        "-" => "a hyphen".into(),
        _ => s.to_string(),
    }
}

/// One mark's part on a line, to lay under the words at the paragraph's origin: the wash, the
/// dots or caret, the keyboard's ring, and what it hears. `act` turns the fix off or on; none in
/// a snapshot and on an answer that's leaving. `why`: the reason for the fix, shown on a note
/// beside the pointer (the keyboard's is in the footer, `Note::Fixes`).
pub fn piece(live: &Live, p: Piece, c: &Change, picked: bool, why: Option<String>, act: Option<Act>, scale: f32) -> AnyElement {
    // The words' line is `LINE` tall in a `LINE + LINE_GAP` pitch: the whole pitch is the mark's,
    // so there's no dead strip between two lines.
    let pitch = LINE + LINE_GAP;
    // A word has a blank either side to take the ring and the wash. A left-out mark's own blank is
    // all it has, with letters right against it: its ring stays inside, and is drawn steadier.
    let gap = matches!(p.on, On::Gap(_));
    let (pad, ring_out) = if gap { (0.0, -0.4) } else { (2.0, 1.5) };
    let w = p.w + 2.0 * pad;
    let x = p.x - pad;
    let reach = w.max(REACH);
    // Any of its lines pointed at lights them all.
    let hover = (0..p.parts).map(|part| live.hover(&id(p.index, part))).fold(0.0, f32::max);

    let mut face = sized(reach, pitch);
    let inset = (reach - w) / 2.0;
    if hover > 0.001 {
        face = face.child(at(crate::controls::wash(83 + p.index as i64, w, pitch - 1.0, hover, false), inset, 0.0));
    }
    if p.on == On::Lines {
        face = face.child(at(lines_sign(!p.off, scale), inset + pad + (p.w - SIGN.0) / 2.0, 1.0));
    }
    if p.off {
        face = face.child(match p.on {
            On::Gap(tip) => at(caret(p.index as i64, scale), inset + (tip - x) - CARET.0 / 2.0, LINE - 1.5),
            On::Words | On::Lines => at(dots(p.index as i64, p.w, scale), inset + pad, LINE - 0.5),
        });
    }
    if picked {
        let (jitter, pen) = if gap { (0.25, 1.4) } else { (0.6, 1.6) };
        let ring = hand_outline(61, jitter, 3.0, w + 2.0 * ring_out, pitch + 1.0, col(hue::I10), pen);
        face = face.child(at(ring, inset - ring_out, -0.5));
    }

    let name = id(p.index, p.part);
    let mut el = div().absolute().left(z(x - inset)).top(z(p.y - 1.0)).w(z(reach)).h(z(pitch))
        .child(face)
        .child(crate::interact::bounds_marker(live, &name))
        .id(SharedString::from(name.clone()));
    // One tick box a fix, on its first line, however many lines it takes.
    if p.part == 0 {
        el = el.role(Role::CheckBox).aria_label(spoken(c, why.as_deref())).aria_toggled(if p.off { Toggled::False } else { Toggled::True });
    }
    let (Some(act), true) = (act, live.view.is_some()) else { return el.into_any_element() };
    let then = help(c, p.off);
    el.cursor_pointer()
        .on_hover(live.hover_handler(&name, None))
        .tooltip(move |_: &mut Window, cx: &mut App| tip(why.clone(), then.clone(), cx))
        .on_click(move |_, window, cx| act(window, cx))
        .into_any_element()
}

/// The words' line height and the room between lines, as `panel.rs` sets them.
const LINE: f32 = crate::panel::LINE;
const LINE_GAP: f32 = crate::panel::LINE_GAP;

/// A round pen dot, a touch out of true.
fn dot(p: &mut Pen, x: f32, y: f32, r: f32) {
    // A quadratic a corner: near enough a circle at a point across.
    p.m(x - r, y);
    p.q(x - r, y - r, x, y - r);
    p.q(x + r, y - r, x + r, y);
    p.q(x + r, y + r, x, y + r);
    p.q(x - r, y + r, x - r, y);
    p.z();
}

/// The row of dots under a word left as it was, `w` points long.
fn dots(seed: i64, w: f32, scale: f32) -> AnyElement {
    const STEP: f32 = 5.0;
    let n = ((w - 1.0) / STEP).round().max(2.0) as usize;
    let step = (w - 3.0) / (n - 1).max(1) as f32;
    let (pw, ph) = (w.ceil() + 4.0, 6.0);
    let plate = Plate { w: pw, h: ph, scale };
    let img = riso::cached_bgra(format!("fix-dots-{}-{w:.1}", seed.rem_euclid(7)), &plate, || {
        let mut path = Pen::new();
        for i in 0..n {
            // The hand's own unevenness, the same every time it's drawn.
            let j = |k: i64| ((seed * 31 + i as i64 * 17 + k * 7).rem_euclid(13)) as f32 / 13.0 - 0.5;
            dot(&mut path, 2.0 + 1.5 + i as f32 * step + j(1) * 0.7, 3.0 + j(2) * 0.8, 1.05 + j(3) * 0.25);
        }
        fill_plate_bgra(&plate, &path, col(ink::ESPRESSO))
    });
    sized(w, 6.0).child(at(printed(pw, ph, &img), -2.0, -1.0)).into_any_element()
}

const SIGN: (f32, f32) = (17.0, 17.0);

/// The Return key's bent arrow, for blank lines: `struck` while Iris has them out, as the
/// writer's words are.
fn lines_sign(struck: bool, scale: f32) -> AnyElement {
    let (w, h) = SIGN;
    let plate = Plate { w, h, scale };
    let img = riso::cached_bgra(format!("fix-lines-{struck}"), &plate, || {
        let mut path = Pen::new();
        path.m(13.6, 3.0);
        path.q(13.9, 7.4, 13.5, 11.6);
        path.q(8.6, 12.0, 3.2, 11.7);
        path.m(6.3, 8.7);
        path.q(4.6, 10.3, 3.1, 11.7);
        path.q(4.9, 13.0, 6.5, 14.6);
        // As high as the strike through a word.
        if struck {
            path.m(0.6, 7.6);
            path.q(8.4, 7.0, 16.4, 7.3);
        }
        stroke_plate_bgra(&plate, &path, 1.3, col(ink::ESPRESSO))
    });
    printed(w, h, &img)
}

const CARET: (f32, f32) = (9.0, 7.0);

/// The caret where words Iris wanted to add were left out.
fn caret(seed: i64, scale: f32) -> AnyElement {
    let (w, h) = CARET;
    let plate = Plate { w, h, scale };
    let img = riso::cached_bgra(format!("fix-caret-{}", seed.rem_euclid(5)), &plate, || {
        let lean = (seed.rem_euclid(5) - 2) as f32 * 0.18;
        let mut path = Pen::new();
        path.m(1.8, h - 1.4);
        path.q(3.5, 3.6, w / 2.0 + lean, 1.2);
        path.q(5.7, 3.4, w - 1.7, h - 1.7);
        stroke_plate_bgra(&plate, &path, 1.5, col(ink::ESPRESSO))
    });
    printed(w, h, &img)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_lines_are_named_in_words() {
        let c = |from: &str, to: &str| Change { segs: vec![0..1], at: 0, from: from.into(), to: to.into(), moved: vec![] };
        assert_eq!(spoken(&c("\n\n", ""), None), "Fix: take out 2 blank lines");
        assert_eq!(help(&c("\r\n", ""), false), "Undo this fix: put a blank line back");
        assert_eq!(help(&c("\n", ""), true), "Fix it again: take out a blank line");
        // Spaces, and two lines run into one, aren't blank lines.
        assert_eq!(spoken(&c("  ", " "), None), "Fix: spaces");
        assert_eq!(spoken(&c("\n", " "), None), "Fix: spaces");
        assert_eq!(help(&c("teh", "the"), false), "Undo this fix");
    }
}
