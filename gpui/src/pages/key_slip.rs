//! The slip that changes one of the panel's keys (`in_the_panel`), laid out like a spread of a zine: the
//! key as it is on the pink page, and on the white one an empty key to record the new one in. A footer
//! runs under both, as the panel's own does: the way out at the left, the button at the right.
//!
//! **The pink page never changes** while the slip is up, whatever is pressed: it's what people compare
//! with. All that's said about a key stands on the white page, as a whole sentence: "R is taken by Try
//! again". The slip is the same size in every state, so nothing under the pointer moves.
//!
//! A key that's free goes down and comes up in its place, then the slip closes (`shortcuts::land`).

use std::cell::RefCell;

use gpui::{AccessibleAction, AnyElement, Div, InteractiveElement, IntoElement, ParentElement, Role, StatefulInteractiveElement, Styled, div};

use crate::controls::{self as c, Button};
use crate::interact::{self as live, Curve, Live, act, ease_out, mix};
use crate::keycap::{self, Face, Label};
use crate::keys::{self, Problem};
use crate::pages::shortcuts::{self, Recording, Slot};
use crate::panel_keys::{self, Action, Keymap};
use crate::parts::*;
use crate::pen;
use crate::riso::{self, Plate, col, hue, ink};
use crate::settings::Values;
use crate::store::KeyCombo;
use crate::toast::{self, paper_shadow};

/// The page it was drawn for, as wide as Settings opens. Narrower, all but the footer gets smaller together.
const WHOLE: f32 = 612.0;
const FOOT_H: f32 = 40.0;
/// The row of keys on both pages, tall enough for four lines beside them.
const KEYS_H: f32 = 54.0;
/// What the words beside the new key always have, however long the key: "Previous tone gets".
const NOTE_W: f32 = 130.0;
/// "and one more key" beside the keys that are held, in two lines.
const MORE_W: f32 = 66.0;
/// From the new key to the words.
const GAP: f32 = 14.0;
/// How many times the size of a key in Settings (`keycap::labeled`): the old one, and the new one.
const OLD: f32 = 1.45;
const NEW: f32 = 1.7;
/// How fast the slip comes, and goes. The new key's way down and up, and the red cross's two strokes.
const COMES: f32 = 0.18;
const GOES: f32 = 0.12;
const PRESS: f32 = 0.2;
const CROSS: f32 = 0.2;

/// Where everything is on a slip `w` wide.
struct Plan {
    w: f32,
    /// How big the headlines are, next to the slip as it was drawn.
    k: f32,
    /// How wide the pink page is.
    pink: f32,
    /// Both pages, without the footer.
    page_h: f32,
    margin: f32,
    keys_y: f32,
}

impl Plan {
    fn of(w: f32) -> Plan {
        let k = (w / WHOLE).clamp(0.62, 1.0);
        let keys_y = (77.0 * k).round();
        Plan { w, k, pink: (222.0 * k).round(), page_h: keys_y + KEYS_H + 19.0, margin: (18.0 * k).round(), keys_y }
    }

    fn h(&self) -> f32 {
        self.page_h + FOOT_H
    }

    /// Where the white page's words begin, and how much room they have.
    fn white(&self) -> (f32, f32) {
        let x = self.pink + (24.0 * self.k).round();
        (x, self.w - x - self.margin)
    }
}

/// A headline: capitals in two lines, the second a step in, as a zine sets them.
struct Headline {
    size: f32,
    step: f32,
}

impl Headline {
    fn old(p: &Plan) -> Headline {
        Headline { size: 18.0 * p.k, step: 13.0 * p.k }
    }
    fn new(p: &Plan) -> Headline {
        Headline { size: 26.0 * p.k, step: 20.0 * p.k }
    }

    fn line_w(&self, words: &str) -> f32 {
        martian_w(words, self.size, 400.0, 75.0, -0.033 * self.size)
    }

    fn width(&self, halves: &[String; 2]) -> f32 {
        self.line_w(&halves[0]).max(self.step + self.line_w(&halves[1]))
    }

    fn draw(&self, halves: &[String; 2], scale: f32) -> Div {
        let line_h = (self.size * MONO_LINE).ceil();
        let mut d = div().relative();
        for (i, half) in halves.iter().filter(|h| !h.is_empty()).enumerate() {
            let (line, _) = martian_line(&half.to_uppercase(), self.size, 400.0, 75.0, -0.033 * self.size, line_h, hue::I12, scale);
            d = d.child(at(line, i as f32 * self.step, i as f32 * self.size * 0.97));
        }
        d
    }
}

/// Keys as people have them in front of them, `times` the size of a key in Settings or as big as fits
/// `room`; only their signs when they'd be too small to read then.
struct BigKeys {
    caps: Vec<keys::Cap>,
    signs: Vec<String>,
    k: f32,
    w: f32,
    labelled: bool,
}

impl BigKeys {
    fn fit(caps: Vec<keys::Cap>, signs: Vec<String>, times: f32, room: f32) -> BigKeys {
        let gaps = |n: usize, gap: f32| gap * n.saturating_sub(1) as f32;
        let full = caps.iter().map(|(s, w)| keycap::labeled_w(w, *s)).sum::<f32>() + gaps(caps.len(), 4.0);
        let labelled = full * 0.75 <= room;
        let full = if labelled { full } else { signs.iter().map(|s| keycap::chip_size(s).0).sum::<f32>() + gaps(signs.len(), 3.0) };
        let times = if labelled { times } else { times * 1.25 };
        let k = times.min(room / full);
        BigKeys { caps, signs, k, w: full * k, labelled }
    }

    fn combo(k: KeyCombo, times: f32, room: f32) -> BigKeys {
        // As the Mac's keys are marked: "space", like "tab" and "command".
        let marked = |(sign, word)| (sign, if word == "Space" && keys::is_mac() { "space" } else { word });
        BigKeys::fit(keys::labelled_caps(k).into_iter().map(marked).collect(), split_keys(&panel_keys::chip(k)), times, room)
    }

    fn h(&self) -> f32 {
        self.k * if self.labelled { 32.0 } else { 19.0 }
    }

    /// Printed at the size they're shown, not enlarged from a small print.
    fn draw(&self, face: Face, down: f32, scale: f32) -> Div {
        let scale = scale * self.k;
        with_zoom(zoom() * self.k, || {
            if !self.labelled {
                return self.signs.iter().fold(row().gap(z(3.0)), |r, s| r.child(keycap::chip(s, face, scale)));
            }
            let caps = self.caps.iter().enumerate();
            caps.fold(row().gap(z(4.0)), |r, (i, (sym, word))| r.child(keycap::labeled_down(word, *sym, 36 + i as i64 * 13, face, down, scale)))
        })
    }
}

/// A key that's waited for: only a pen line on paper, nothing printed yet, and the blinking line of a box
/// to type in when it's the new one.
fn empty_key(times: f32, caret: Option<bool>, scale: f32) -> (Div, f32) {
    let (w, h) = (34.0, 32.0);
    let key = with_zoom(zoom() * times, || {
        let key = keycap::keycap(Label::Centre(""), w, h, Face::Bare, 0.0, 97, scale * times);
        match caret {
            Some(true) => key.child(at(drawn(4.0, 17.0, pen::hand_line_vertical(8, 0.3, 2.0, 0.0, 19.0), Some(1.4), col(ink::PINK_TEXT)), w / 2.0 - 2.0, 6.0)),
            _ => key,
        }
    });
    (key, w * times)
}

/// What's said about the key that was pressed: its headline in two halves, and the line beside it.
fn about(p: &Problem, tried: Option<KeyCombo>, plan: &Plan) -> ([String; 2], String) {
    let says = |key: &str| p.on_the_slip(key);
    // The key by name when that fits, and it's one people would say: not "Control Option Shift Delete".
    let named = tried.filter(|k| keys::caps(*k).len() <= 2).map(|k| says(&panel_keys::said(k)));
    named.filter(|(head, _)| Headline::new(plan).width(head) <= plan.white().1).unwrap_or_else(|| says("that key"))
}

/// The slip as it's read aloud: what's on the white page, and what the keys do.
fn said(map: &Keymap, a: Action, r: &Recording, plan: &Plan) -> String {
    let name = a.spec().name;
    if let Some(l) = &r.landed {
        return format!("{name} is {} now.", panel_keys::said(l.key));
    }
    let Some(p) = &r.problem else {
        return format!("Press the new key for {name}. {} keeps {}.", map.said(Action::Close), map.said(a));
    };
    let (head, line) = about(p, r.tried(), plan);
    match p {
        Problem::PanelSwap(other) => format!("{name}: {}. Swap them, and {} gets {}.", head.join(" "), other.spec().name, map.said(a)),
        _ => format!("{name}: {}. {line}", head.join(" ")),
    }
}

/// The slip as it was last drawn, for the moment it takes to go.
struct Shown {
    action: Action,
    recording: Recording,
    map: Keymap,
}

thread_local! {
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
}

/// Whose key the slip is about, and the slip `w` wide: while a key is being changed, and for a moment after.
/// `from` is where the row that was clicked is on it: it grows out of there.
pub fn over(v: &Values, w: f32, from: f32, scale: f32) -> Option<(Action, AnyElement)> {
    let l = live::get().unwrap_or_else(|| Live::still_at(scale));
    let up = v.recording.as_ref().and_then(|r| match r.slot {
        Slot::Panel(a) => Some((a, r)),
        Slot::Everywhere(_) => None,
    });
    let k = l.track("panel-key-slip", if up.is_some() { 1.0 } else { 0.0 }, Curve::Ease(if up.is_some() { COMES } else { GOES }));
    if let Some((action, r)) = up {
        SHOWN.with(|s| *s.borrow_mut() = Some(Shown { action, recording: r.clone(), map: v.panel_keys.clone() }));
    } else if k <= 0.001 {
        SHOWN.with(|s| *s.borrow_mut() = None);
    }
    SHOWN.with(|s| {
        let s = s.borrow();
        let Shown { action, recording, map } = s.as_ref()?;
        let plan = Plan::of(w);
        let grown = if up.is_none() || l.reduce_motion { 1.0 } else { 0.97 + 0.03 * k };
        let mut paper = with_zoom(zoom() * grown, || draw(map, *action, recording, &plan, up.is_some(), &l, scale));
        // Going, it's only a picture: what's under it can be used already.
        if up.is_some() {
            paper = heard(paper, v, said(map, *action, recording, &plan), *action);
        }
        let el = sized(w, plan.h()).opacity(k).child(at(paper, w * (1.0 - grown) / 2.0, from * (1.0 - grown)));
        Some((*action, el.into_any_element()))
    })
}

/// Gives the slip the keyboard, and its words to a screen reader, which presses it for the swap it was just
/// told about, or else to leave things as they were, as it does the two shortcuts' cards.
fn heard(paper: gpui::Stateful<Div>, v: &Values, words: String, a: Action) -> gpui::Stateful<Div> {
    let el = paper.occlude().role(Role::Button).aria_label(words).on_a11y_action(AccessibleAction::Click, |_, window, _| {
        shortcuts::take_pending();
        shortcuts::stop(None);
        window.refresh();
    });
    match v.fields.as_ref().map(|f| f.keys[shortcuts::PANEL_KEYBOARD].clone()) {
        Some(f) => shortcuts::hear(el, Slot::Panel(a), &f),
        None => el,
    }
}

fn draw(map: &Keymap, a: Action, r: &Recording, p: &Plan, up: bool, l: &Live, scale: f32) -> gpui::Stateful<Div> {
    let (w, h) = (p.w, p.h());
    let pink = Plate { w: p.pink - 1.0, h: p.page_h - 1.0, scale };
    // Seed 146: a print whose dry patch is in the empty corner, not behind the headline.
    let pink_page = riso::cached("key-slip-pink".into(), &pink, || {
        riso::print_with(&pink, (236, 110, 176), 146, 1.0, 1.0, &all_of(&pink), 1.0, |c| c)
    });
    // A pen line stops a little short, wherever it likes. These two run from edge to edge, so they're drawn
    // longer and cut off there.
    let between = drawn(4.0, p.page_h, pen::hand_line_vertical(52, 0.5, 2.0, -3.0, p.page_h + 12.0), Some(1.2), col(hue::I12));
    let between = sized(4.0, p.page_h).overflow_hidden().child(between);
    let under = sized(w - 1.0, 3.0).overflow_hidden().child(at(pen_rule(91, w + 11.0, col(hue::I12), 1.2), -3.0, 0.0));
    paper_shadow(sized(w, h), w, h, 8.0, 6.0, 0.18)
        .child(at(sized(w, h).bg(col(ink::PAPER)), 0.0, 0.0))
        .child(at(printed(w, h, &riso::grain(w, h, scale, 0.12)), 0.0, 0.0))
        .child(at(printed(pink.w, pink.h, &pink_page), 1.0, 1.0))
        .child(at(between, p.pink - 2.0, 0.0))
        .child(at(under, 0.5, p.page_h - 1.5))
        .child(at(hand_outline(733, 0.5, 2.0, w, h, col(hue::I12), 1.6), 0.0, 0.0))
        .child(old_page(map, a, r, p, scale))
        .child(new_page(map, a, r, p, l, scale))
        .child(footer(map, r, p, up, l, scale))
        .id("panel-key-slip")
}

fn all_of(plate: &Plate) -> tiny_skia::Mask {
    let mut all = plate.mask();
    all.data_mut().fill(255);
    all
}

/// The pink page: the key there is, or was until just now.
fn old_page(map: &Keymap, a: Action, r: &Recording, p: &Plan, scale: f32) -> Div {
    let key = r.landed.as_ref().map_or(map.key(a), |l| l.was);
    let says = [if key.is_some() { "this is the key" } else { "there's no key" }.into(), a.key_is().into()];
    let drawn = match key {
        Some(k) => BigKeys::combo(k, OLD, p.pink - 2.0 * p.margin + 4.0).draw(Face::Rest, 0.0, scale),
        None => empty_key(OLD, None, scale).0,
    };
    sized(p.pink, p.page_h).absolute().left_0().top_0()
        .child(at(Headline::old(p).draw(&says, scale), p.margin, (17.0 * p.k).round()))
        .child(at(row().h(z(KEYS_H)).items_center().child(drawn), p.margin, p.keys_y))
}

/// The white page: the key that's waited for, held, or was just pressed, and what there is to say about it.
fn new_page(map: &Keymap, a: Action, r: &Recording, p: &Plan, l: &Live, scale: f32) -> Div {
    let (x, room) = p.white();
    let keys_room = room - GAP - NOTE_W;
    let (key, key_w) = if let Some(landed) = &r.landed {
        let u = l.since(r.at, PRESS);
        let down = if u < 0.35 { ease_out(u / 0.35) } else { 1.0 - ease_out((u - 0.35) / 0.65) };
        let k = BigKeys::combo(landed.key, NEW, room);
        (k.draw(Face::Chosen, down, scale), k.w)
    } else if let Some(tried) = r.tried() {
        let k = BigKeys::combo(tried, NEW, keys_room);
        if r.problem.as_ref().is_some_and(Problem::is_blocking) {
            let (xw, xh) = (k.w + 14.0, k.h() + 7.0);
            let stroke = (3.3 / xw.hypot(xh)).clamp(0.015, 0.042);
            let cross = toast::dry_brush_x_drawn(ink::RED, 91, stroke, 0.56, xw, xh, ease_out(l.since(r.at, CROSS)), scale);
            let el = row().h(z(KEYS_H)).items_center().child(k.draw(Face::Bare, 0.0, scale)).child(at(cross.opacity(0.8), -7.0, (KEYS_H - xh) / 2.0));
            (el, k.w)
        } else {
            (k.draw(Face::Chosen, 0.0, scale), k.w)
        }
    } else if r.held_mods != 0 {
        let held = shortcuts::held_caps(r.held_mods);
        let signs = held.iter().map(|(s, w)| s.unwrap_or(w).to_string()).collect();
        let k = BigKeys::fit(held, signs, NEW, room - GAP - MORE_W);
        (k.draw(Face::Chosen, 0.0, scale), k.w)
    } else {
        empty_key(NEW, Some(r.problem.is_none() && (l.reduce_motion || r.caret_is_on(l.now))), scale)
    };
    let head = match (&r.problem, &r.landed) {
        (Some(problem), None) => about(problem, r.tried(), p).0,
        _ => ["record".into(), "a new hotkey".into()],
    };
    let mut page = sized(p.w - p.pink, p.page_h).absolute().left_0().top_0()
        .child(at(Headline::new(p).draw(&head, scale), x, (12.0 * p.k).round()))
        .child(at(row().h(z(KEYS_H)).items_center().child(key), x, p.keys_y));
    if let Some(note) = note(map, a, r, p, room - key_w - GAP, scale) {
        page = page.child(at(sized(note.w, note.h).child(note.el), x + key_w + GAP, p.keys_y + (KEYS_H - note.h) / 2.0));
    }
    page
}

/// The words beside the new key, and how much room they take.
struct Note {
    el: Div,
    w: f32,
    h: f32,
}

impl Note {
    fn words(s: &str, ts: Ts, room: f32) -> Note {
        let ls = push_out(s, room, ts.size);
        let w = ls.iter().map(|l| mono_w(l, ts.size, 0.0)).fold(0.0, f32::max);
        Note { h: ls.len() as f32 * ts.line, w, el: lines(&ls, ts, hue::I11, ts.line) }
    }
}

fn note(map: &Keymap, a: Action, r: &Recording, p: &Plan, room: f32, scale: f32) -> Option<Note> {
    if r.landed.is_some() {
        return None;
    }
    Some(match &r.problem {
        None if r.held_mods != 0 => Note::words("and one more key", body(), MORE_W),
        None => Note::words("Press any key.", body(), room),
        // What the other one gets for it, drawn beside the words or under them.
        Some(Problem::PanelSwap(other)) => {
            let (gets, old) = (format!("{} gets", other.spec().name), map.chip(a));
            let (gets_w, old_w) = (mono_w(&gets, 11.0, 0.0), keycaps_w(&old));
            let small = (room / old_w).min(1.0);
            let caps = with_zoom(zoom() * small, || split_keys(&old).iter().fold(row().gap(z(3.0)), |r, cap| r.child(keycap(cap, scale))));
            let gets = t(gets, caption(), hue::I11);
            let el = column().gap(z(4.0));
            let beside = gets_w + 6.0 + old_w;
            if beside <= room {
                let or = "or press another";
                let el = el.child(row().gap(z(6.0)).items_center().child(gets).child(caps)).child(t(or, caption(), hue::I11));
                Note { el, w: beside.max(mono_w(or, 11.0, 0.0)), h: 19.0 + 4.0 + caption().line }
            } else {
                Note { el: el.child(gets).child(caps), w: gets_w.max(old_w * small), h: caption().line + 4.0 + 19.0 * small }
            }
        }
        Some(problem) => Note::words(&about(problem, r.tried(), p).1, caption(), room.min(200.0)),
    })
}

/// Under both pages: Esc closes, and it can be clicked as well. A key that's taken can be swapped.
fn footer(map: &Keymap, r: &Recording, p: &Plan, up: bool, l: &Live, scale: f32) -> Div {
    let esc = map.chip(Action::Close);
    let (w, h) = (key_hint_w(&esc, "Close") + 12.0, 30.0);
    let close = act(|window, _| {
        shortcuts::stop(None);
        window.refresh();
    });
    let pressed = close.clone();
    let hint = |hover: f32| row().h(z(h)).pl(z(6.0)).items_center().child(key_hint_in(&esc, "Close", mix(hue::I10, hue::I12, hover), scale)).into_any_element();
    let close = if up {
        live::pressable(l, "panel-key-close", w, h, 0.97, Some(close), hint).cursor_pointer()
            .role(Role::Button).aria_label("Close without changing anything")
            .on_a11y_action(AccessibleAction::Click, move |_, window, cx| pressed(window, cx)).into_any_element()
    } else {
        hint(0.0)
    };
    let mut foot = sized(p.w, FOOT_H).absolute().left_0().top(z(p.page_h)).child(at(close, p.margin - 6.0, (FOOT_H - h) / 2.0));
    if let Some(Problem::PanelSwap(_)) = r.problem {
        let swap = Button::primary("Swap them").compact().id("panel-key-swap");
        let (x, y) = (p.w - 16.0 - swap.width(), (FOOT_H - 26.0) / 2.0);
        let swap = if up {
            c::button(&swap, scale, act(|window, _| {
                shortcuts::take_pending();
                window.refresh();
            })).0
        } else {
            c::button_seen(&swap, scale).into_any_element()
        };
        foot = foot.child(at(swap, x, y).opacity(ease_out(l.since(r.at, GOES))));
    }
    foot
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel_keys::{Saved, named, rows};
    use crate::store::Trigger;

    const LONG: &str = "ctrl-alt-shift-backspace";
    /// Settings' narrowest page, two between, as it opens, and wider.
    const WIDTHS: [f32; 5] = [380.0, 423.0, 520.0, 612.0, 680.0];

    fn pressed(a: Action, key: &str, map: &Keymap) -> Recording {
        let k = named(key).unwrap();
        let problem = map.problem(a, k, [None, None]);
        Recording { attempted: Some(Trigger::Keys(k)), problem, ..Recording::of(Slot::Panel(a)) }
    }

    fn fits(r: &Recording, map: &Keymap, w: f32) {
        let Slot::Panel(a) = r.slot else { unreachable!() };
        let p = Plan::of(w);
        let (_, room) = p.white();
        let what = format!("{a:?} at {w}: {:?} {:?}", r.attempted, r.problem);
        let head = r.problem.as_ref().map_or(["record".into(), "a new hotkey".into()], |problem| about(problem, r.tried(), &p).0);
        assert!(Headline::new(&p).width(&head) <= room, "{what}: {head:?} is too long");
        // Smaller, never so small that it can't be read.
        let key_w = r.tried().map_or(34.0 * NEW, |k| {
            let k = BigKeys::combo(k, NEW, room - GAP - NOTE_W);
            assert!(k.h() >= if k.labelled { 22.0 } else { 13.0 }, "{what}: {} tall", k.h());
            k.w
        });
        let left = room - key_w - GAP;
        assert!(left >= NOTE_W - 0.01, "{what}: {left} for the words");
        let n = note(map, a, r, &p, left, 2.0).unwrap();
        assert!(n.w <= left + 0.01, "{what}: words {} wide in {left}", n.w);
        assert!(n.h <= KEYS_H + 8.0, "{what}: words {} tall", n.h);
    }

    /// Whatever is being changed and whatever is pressed for it, nothing runs into anything on any page
    /// Settings can be: the headlines, the keys and the words beside them.
    #[test]
    fn everything_the_slip_can_say_fits_it() {
        let mut saved = Saved::default();
        saved.choose(&Keymap::default(), Action::NextTone, named(LONG).unwrap());
        for map in [Keymap::default(), Keymap::of(&saved, [None, None])] {
            for w in WIDTHS {
                let p = Plan::of(w);
                for a in rows().filter(|a| a.is_changeable()) {
                    for first in ["this is the key", "there's no key"] {
                        let head = [first.into(), a.key_is().into()];
                        assert!(p.margin + Headline::old(&p).width(&head) <= p.pink - 4.0, "{a:?} at {w}: {head:?}");
                    }
                    fits(&Recording::of(Slot::Panel(a)), &map, w);
                    for other in rows().filter(|o| *o != a) {
                        let Some(k) = map.key(other) else { continue };
                        let problem = map.problem(a, k, [None, None]);
                        assert!(matches!(problem, Some(Problem::PanelSwap(o)) if o == other));
                        fits(&Recording { attempted: Some(Trigger::Keys(k)), problem, ..Recording::of(Slot::Panel(a)) }, &map, w);
                    }
                    for key in ["3", if keys::is_mac() { "ctrl-shift-down" } else { "alt-shift-tab" }] {
                        let r = pressed(a, key, &map);
                        assert!(r.problem.as_ref().is_some_and(Problem::is_blocking), "{key}");
                        fits(&r, &map, w);
                    }
                    for problem in [Problem::OpensIris, Problem::IsQuickFix, Problem::NotAPanelKey, Problem::ReservedBySystem("choosing where sound plays")] {
                        fits(&Recording { attempted: named(LONG).map(Trigger::Keys), problem: Some(problem), ..Recording::of(Slot::Panel(a)) }, &map, w);
                    }
                }
            }
        }
    }

    /// It says whose the key is by name, and "that key" for one nobody would say out loud.
    #[test]
    fn a_taken_key_is_named_the_way_people_say_it() {
        let p = Plan::of(WHOLE);
        let head = |a, key: &str, map: &Keymap| {
            let r = pressed(a, key, map);
            about(r.problem.as_ref().unwrap(), r.tried(), &p).0.join(" ")
        };
        assert_eq!(head(Action::Copy, "r", &Keymap::default()), "R is taken by Try again");
        assert_eq!(head(Action::Copy, "down", &Keymap::default()), "Down arrow is taken by Next fix");
        let mut saved = Saved::default();
        saved.choose(&Keymap::default(), Action::NextTone, named(LONG).unwrap());
        assert_eq!(head(Action::Copy, LONG, &Keymap::of(&saved, [None, None])), "that key is taken by Next tone");
    }

    /// The slip never changes its height with what it says.
    #[test]
    fn a_narrow_page_gets_a_smaller_slip_of_the_same_shape() {
        assert_eq!(Plan::of(WHOLE).h(), 190.0);
        assert_eq!(Plan::of(900.0).h(), 190.0);
        assert!(Plan::of(380.0).h() < 170.0 && Plan::of(380.0).pink < 140.0);
    }
}
