//! A single mark on the panel's paper: one fix, or one change of a tone's (`model::Change`; "fix" is
//! both below, and `model::One` is what people read), which can be pointed at, clicked
//! off and on again, and reached from the keyboard (↓ ↑ to it, Space to turn it off). `panel.rs`
//! prints Iris's words and the writer's; this draws what says a mark can be touched, and hears it.
//!
//! What each state looks like (DESIGN.md, "Turning one fix off"):
//! - **On:** the writer's word crossed out in blue pencil (`parts::pencil_line`), Iris's on the pink
//!   plate.
//! - **Off:** the other way round: the writer's own words as they were, and Iris's crossed out. One
//!   rule, so nothing to learn: what's crossed out isn't pasted. A word Iris only took out has
//!   nothing beside it to cross out, so back again it's a word like any other. Under a mark or a
//!   space that's crossed out, a patch of the worn ink (`worn_screen_tile` in `panel.rs`).
//! - **Blank lines Iris took out** leave no word either way: the Return key's bent arrow at the end
//!   of the line above, crossed out while they're gone, whole when they're back.
//! - **Pointed at:** the grey pen wash every control has. **On the keyboard's fix:** a box
//!   round it, the same blue pencil pressed lightly.
//!
//! **For anything that hangs off a mark** (a word on why the fix was made): `pointed` says which
//! fix the pointer or the keyboard is on, by its place in `Panel::changes`, and `bounds` says where
//! its mark was last drawn, in the window. `help` is the line shown and read aloud for it.

use gpui::{AnyElement, AnyView, App, AppContext, Bounds, Context, Div, InteractiveElement, IntoElement, ParentElement, Pixels, Render, Role, SharedString, StatefulInteractiveElement, Styled, Toggled, Window, div, px};

use crate::interact::{Act, Live};
use crate::model::{Change, One, Panel};
use crate::parts::*;
use crate::pen::Pen;
use crate::riso::{self, Plate, col, hue, ink, over};

/// The least room a mark gives the pointer: a comma is 8 points wide.
const REACH: f32 = 20.0;

/// What a mark stands on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum On {
    Words,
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
    /// Letters stand right against it, to its left and to its right.
    pub tight: (bool, bool),
}

/// What a mark does when it's touched.
pub enum Does {
    /// A click turns the fix off, or on again.
    Undoes(Act),
    /// Settings › General › Choose what to fix is off: only why the fix was made, when pointed at.
    SaysWhy,
    /// Only a picture: a snapshot, or an answer on its way out.
    Nothing,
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

/// What a press on the mark does, in the words the footer uses, and which word comes back once it's
/// off.
pub fn help(c: &Change, one: One, off: bool) -> String {
    let ([undo, _], [again, _]) = (*one.undo(), *one.again());
    if let Some(lines) = blank_lines(c) {
        return if off { format!("{again}: take out {lines}") } else { format!("{undo}: put {lines} back") };
    }
    if !off {
        return undo.into();
    }
    if !c.moved.is_empty() {
        return match crate::reasons::moved(&c.moved) {
            crate::reasons::Reason::Moved(w) => format!("{again}: move “{w}”"),
            _ => format!("{again}: change the order"),
        };
    }
    match (c.to.trim(), c.from.trim()) {
        ("", "") => again.into(),
        ("", from) => format!("{again}: take out “{from}”"),
        (to, _) => format!("{again}: “{to}”"),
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
pub fn spoken(c: &Change, one: One, why: Option<&str>) -> String {
    let does = match (blank_lines(c), c.from.trim(), c.to.trim()) {
        _ if !c.moved.is_empty() => moved(c),
        (Some(lines), ..) => format!("take out {lines}"),
        (_, "", "") => "spaces".into(),
        (_, "", to) => format!("add {}", said(to)),
        (_, from, "") => format!("take out {}", said(from)),
        (_, from, to) => format!("{} to {}", said(from), said(to)),
    };
    let what = match one { One::Fix => "Fix", One::Change => "Change" };
    match why {
        Some(why) => format!("{what}: {does}. Why: {why}"),
        None => format!("{what}: {does}"),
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

/// An editor's note on a fix: `why` it was made, in brush, over what a click does (when it does
/// anything), on the paper every tooltip is on.
pub fn note(why: &str, then: Option<&str>) -> Div {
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
        .children(then.map(|then| styled(caption(), hue::I11).child(then.to_string())))
}

/// What pointing at a mark shows after a moment: the note when a rule is sure why, else just what
/// a click does. Under the line, so it never covers the words it's about.
fn tip(why: Option<String>, then: Option<String>, cx: &mut App) -> AnyView {
    let drop = 0.7 * LINE * zoom();
    let Some(why) = why else { return tooltip_below(then.unwrap_or_default(), drop, cx) };
    struct Note(String, Option<String>, f32);
    impl Render for Note {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().pt(px(self.2)).child(note(&self.0, self.1.as_deref()))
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
/// blank lines' sign, the keyboard's ring, and what it hears. `why`: the reason for the fix, shown
/// on a note beside the pointer (the keyboard's is in the footer, `Note::Picked`).
#[allow(clippy::too_many_arguments)]
pub fn piece(live: &Live, p: Piece, c: &Change, one: One, picked: bool, why: Option<String>, does: Does, scale: f32) -> AnyElement {
    // The words' line is `LINE` tall in a `LINE + LINE_GAP` pitch: the whole pitch is the mark's,
    // so there's no dead strip between two lines.
    let pitch = LINE + LINE_GAP;
    let pad = 2.0;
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
        let x = inset + pad + (p.w - SIGN.0) / 2.0;
        face = face.child(at(lines_sign(!p.off, scale), x, 1.0));
        if !p.off {
            face = face.child(at(pencil_line("↵", SIGN.0, 13.5, 1.0, scale), x, 1.0 + 13.0));
        }
    }
    if picked {
        // A word has a blank either side to take the ring. A comma has letters right against it: there the
        // ring stops between the two, and is drawn steadier, so it never runs through one.
        let out = |tight: bool| if tight { 0.2 } else { pad + 1.5 };
        let (left, right) = (out(p.tight.0), out(p.tight.1));
        let (jitter, pen) = if p.tight == (false, false) { (0.6, 1.6) } else { (0.25, 1.4) };
        let ring = hand_outline(61, jitter, 3.0, p.w + left + right, pitch + 1.0, col(ink::PENCIL_SOFT), pen);
        face = face.child(at(ring, inset + pad - left, -0.5));
    }

    let name = id(p.index, p.part);
    let el = div().absolute().left(z(x - inset)).top(z(p.y - 1.0)).w(z(reach)).h(z(pitch)).child(face);
    // An answer on its way out is only a picture: the one fading in over it has the tick boxes.
    if matches!(does, Does::Nothing) && live.view.is_some() {
        return el.into_any_element();
    }
    // Nothing to press, so no hand and no wash: a mark that lights up says it can be clicked.
    if matches!(does, Does::SaysWhy) {
        let el = el.id(SharedString::from(name));
        let el = if p.part == 0 { el.role(Role::Label).aria_label(spoken(c, one, why.as_deref())) } else { el };
        return match why {
            Some(why) => el.tooltip(move |_: &mut Window, cx: &mut App| tip(Some(why.clone()), None, cx)).into_any_element(),
            None => el.into_any_element(),
        };
    }
    let mut el = el
        .child(crate::interact::bounds_marker(live, &name))
        .id(SharedString::from(name.clone()));
    // One tick box a fix, on its first line, however many lines it takes.
    if p.part == 0 {
        el = el.role(Role::CheckBox).aria_label(spoken(c, one, why.as_deref())).aria_toggled(if p.off { Toggled::False } else { Toggled::True });
    }
    let (Does::Undoes(act), true) = (does, live.view.is_some()) else { return el.into_any_element() };
    let then = help(c, one, p.off);
    el.cursor_pointer()
        .on_hover(live.hover_handler(&name, None))
        .tooltip(move |_: &mut Window, cx: &mut App| tip(why.clone(), Some(then.clone()), cx))
        .on_click(move |_, window, cx| act(window, cx))
        .into_any_element()
}

/// The words' line height and the room between lines, as `panel.rs` sets them.
const LINE: f32 = crate::panel::LINE;
const LINE_GAP: f32 = crate::panel::LINE_GAP;

const SIGN: (f32, f32) = (17.0, 17.0);

/// The Return key's bent arrow, for blank lines: `struck` while Iris has them out, its ink worn
/// light as the writer's words are.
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
        stroke_plate_bgra(&plate, &path, 1.3, col(if struck { ink::WORN } else { ink::INK }))
    });
    printed(w, h, &img)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_lines_are_named_in_words() {
        let c = |from: &str, to: &str| Change { segs: vec![0..1], at: 0, also: vec![], from: from.into(), to: to.into(), moved: vec![] };
        let (fix, tone) = (One::Fix, One::Change);
        assert_eq!(spoken(&c("\n\n", ""), fix, None), "Fix: take out 2 blank lines");
        assert_eq!(help(&c("\r\n", ""), fix, false), "Undo this fix: put a blank line back");
        assert_eq!(help(&c("\n", ""), fix, true), "Redo this fix: take out a blank line");
        // Spaces, and two lines run into one, aren't blank lines.
        assert_eq!(spoken(&c("  ", " "), fix, None), "Fix: spaces");
        assert_eq!(spoken(&c("\n", " "), fix, None), "Fix: spaces");
        assert_eq!(help(&c("teh", "the"), fix, false), "Undo this fix");
        // A tone changes how it's said: nothing in it is a mistake.
        assert_eq!(spoken(&c("I've", "I have"), tone, None), "Change: I've to I have");
        assert_eq!(help(&c("I've", "I have"), tone, false), "Undo this change");
        assert_eq!(help(&c("I've", "I have"), tone, true), "Redo this change: “I have”");
        assert_eq!(help(&c("\n", ""), tone, true), "Redo this change: take out a blank line");
    }
}
