//! `Keycap`: every key Iris draws, one look at every size. A paper cap sits on a printed crema
//! base, and the base's rim (the strip below and round the cap, where a real key's sides show)
//! carries the key's own letter, huge and cropped, like the type on a poster. Pink when it's a
//! shortcut that's set or a key held down. DESIGN.md, Components, "A key to press, anywhere".
//!
//! One component, three sizes, all from the same parts:
//! - **chip** (19 pt): a key in a line of words (`parts::keycap`, footer hints, notes, slips).
//! - **labeled** (32 pt): a key with its symbol and its word, like a Mac key (`labeled_keycap`,
//!   Settings › Shortcuts, setup).
//! - **demo** (37 pt): the keys under Settings' "you press" demo, which go down one at a time
//!   (`drawn_keycap`).
//!
//! `down` (0 … 1) is how far the key is held: the cap sinks into its rim and prints pink. It
//! changes every frame in the demo, so it only moves the cached prints and fades between them;
//! it's never part of a print's cache key.

use gpui::{Div, FontWeight, ParentElement, Styled, div};
use tiny_skia::Mask;

use crate::parts::*;
use crate::pen::Pen;
use crate::riso::{self, Plate, Rgb8, col, hue, ink, over};

/// What the key is printed as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    /// Crema base, paper cap: a key to press.
    Rest,
    /// Rose base, pink cap: a shortcut that's set.
    Chosen,
    /// Bare paper and a pen line, nothing printed: a key that's waiting, crossed out or off.
    Bare,
}

/// What's written on the key.
#[derive(Clone, Copy, Debug)]
pub enum Label<'a> {
    /// One thing in the middle of the cap: a chip's key (`⌘`, `esc`, `1–9`) or a lone letter.
    Centre(&'a str),
    /// A symbol at the top left and a word along the bottom (`⌃` / `control`); no symbol for a
    /// named key (`space`) or Windows' `Ctrl`.
    Key(Option<&'a str>, &'a str),
}

/// The base's rim round the cap: (left, top, right, bottom). The bottom is the deepest, like a
/// key seen from a little above.
fn rim(h: f32) -> (f32, f32, f32, f32) {
    let side = (h * 0.07).max(1.5);
    (side, (h * 0.052).max(1.0), side, (h * 0.16).max(3.5))
}

fn radius(h: f32) -> f32 {
    (h * 0.21).clamp(5.0, 12.0)
}

/// How far the cap sinks when the key is all the way down.
fn travel(h: f32) -> f32 {
    let (_, t, _, b) = rim(h);
    (b - t) * 0.6
}

/// A rounded rectangle with a little hand in its lines (the same wobble for the same seed).
fn rounded(seed: i64, w: f32, h: f32, r: f32) -> Pen {
    let j = |k: i64| ((seed * 31 + k * 17).rem_euclid(13)) as f32 / 13.0 * 0.6 - 0.3;
    let r = r.min(w / 2.0).min(h / 2.0);
    let mut p = Pen::new();
    p.m(r, j(1));
    p.l(w - r, j(2));
    p.q(w, 0.0, w + j(3), r);
    p.l(w + j(4), h - r);
    p.q(w, h, w - r, h + j(5));
    p.l(r, h + j(6));
    p.q(0.0, h, j(7), h - r);
    p.l(j(8), r);
    p.q(0.0, 0.0, r, j(1));
    p.z();
    p
}

fn shape_mask(plate: &Plate, p: &Pen) -> Mask {
    plate.fill(&p.skia().expect("a closed key outline"))
}

/// A printed shape, cached by everything that changes its pixels.
fn print_shape(key: String, p: &Pen, w: f32, h: f32, rgb: Rgb8, seed: i64, scale: f32) -> gpui::AnyElement {
    let plate = Plate { w, h, scale };
    let img = riso::cached(format!("keycap-{key}-{rgb:?}"), &plate, || riso::print(&plate, rgb, seed, &shape_mask(&plate, p), 1.0));
    printed(w, h, &img)
}

/// The key's letter for the rim: the first letter or digit of its word, upper case. Keys with
/// none (`⌘`, `…`, `↵`) have no letter in the rim.
fn rim_letter(label: Label) -> Option<String> {
    let s = match label {
        Label::Centre(s) | Label::Key(_, s) => s,
    };
    s.chars().find(|c| c.is_alphanumeric() && c.is_ascii()).map(|c| c.to_ascii_uppercase().to_string())
}

/// The giant letter, cropped to the base: printed at `alpha`, or nothing when the font has no
/// outline for it.
fn rim_art(letter: &str, base: &Pen, w: f32, h: f32, rgb: Rgb8, seed: i64, scale: f32) -> Option<gpui::AnyElement> {
    let size = h * 1.5;
    let path = martian_path(letter, size, 800.0, 100.0, 0.0, -size * 0.18, h * 1.12)?;
    let plate = Plate { w, h, scale };
    let img = riso::cached(format!("keycap-rim-{letter}-{seed}-{rgb:?}"), &plate, || {
        let m = riso::intersect(&plate.fill(&path), &shape_mask(&plate, base));
        riso::print(&plate, rgb, seed + 2, &m, 0.85)
    });
    Some(printed(w, h, &img))
}

fn symbol(s: &str, size: f32, c: Rgb8) -> Div {
    let family = if cfg!(target_os = "windows") { "Segoe UI Symbol" } else { ".SystemUIFont" };
    div().flex_none().font_family(family).font_weight(FontWeight::SEMIBOLD).text_size(z(size))
        .line_height(z((size * 1.2).ceil())).text_color(col(c)).whitespace_nowrap().child(s.to_string())
}

/// What's written on the cap, laid out in its `fw`×`fh` face.
fn writing(label: Label, fw: f32, fh: f32, h: f32, c: Rgb8) -> Div {
    let centred = |e: Div| div().absolute().left_0().top_0().w(z(fw)).h(z(fh)).flex().items_center().justify_center().child(e);
    let face = sized(fw, fh);
    if h < 24.0 {
        // A chip: the key in the middle, in the key face (Menlo for ⌘ ⇥ ↵, as today).
        let s = match label {
            Label::Centre(s) => s,
            Label::Key(Some(sym), _) => sym,
            Label::Key(None, w) => w,
        };
        return face.child(centred(t(s, key_face(s), c)));
    }
    // Sizes grow with the key: 32 pt is Shortcuts' key, 58 pt the biggest drawn.
    let k = h - 32.0;
    let pad = 4.0 + k * 0.115;
    let (sym_size, word_size, letter_size) = (11.0 + k * 0.17, 8.5 + k * 0.083, 13.0 + k * 0.42);
    match label {
        Label::Centre(s) => face.child(centred(t(s, martian(letter_size, 600), c))),
        Label::Key(sym, word) => {
            // A long word on a narrow key sets smaller rather than running off it.
            let fits = (fw - 2.0 * pad) / (word.chars().count().max(1) as f32 * MONO_ADVANCE);
            let word_size = word_size.min(fits).max(6.5);
            // On a small key the symbol rides the top edge and the word the bottom, so the two
            // never touch; a big key has room to inset both.
            let (top, bottom) = if h < 44.0 { (0.0, 2.5) } else { (pad - 2.0, pad) };
            let mut f = face.child(at(t(word, martian(word_size, 560), c), pad, fh - bottom - word_size * MONO_LINE));
            if let Some(sym) = sym {
                f = f.child(at(symbol(sym, sym_size, c), pad, top));
            }
            f
        }
    }
}

/// One key `w`×`h` in `face`, held `down` (0 … 1).
pub fn keycap(label: Label, w: f32, h: f32, face: Face, down: f32, seed: i64, scale: f32) -> Div {
    let down = down.clamp(0.0, 1.0);
    let r = radius(h);
    let (l, t_, rr, b) = rim(h);
    let (fw, fh) = (w - l - rr, h - t_ - b);
    let sink = travel(h) * down;
    let base = rounded(seed, w, h, r);
    let cap = rounded(seed + 3, fw, fh, r * 0.8);
    let id = format!("{seed}-{w}-{h}");
    let chip = h < 24.0;
    let letter = if chip { None } else { rim_letter(label) };
    let mut d = sized(w, h).child(at(drawn(w, h, rounded(seed + 9, w, h, r), None, drop(0.2)), 0.0, if chip { 1.0 } else { 1.5 }));

    if face == Face::Bare {
        // Nothing printed: paper, the cap's edge in a faint pen, the key's in ink.
        d = d.child(at(drawn(w, h, base.clone(), None, col(ink::PAPER)), 0.0, 0.0))
            .child(at(drawn(fw, fh, cap, Some(0.8), over(hue::I12, 0.35, ink::PAPER)), l, t_ + sink))
            .child(at(drawn(w, h, base, Some(1.0), col(hue::I12)), 0.0, 0.0));
        return d.child(at(writing(label, fw, fh, h, hue::I12), l, t_ + sink));
    }

    // How pink it is: a set shortcut all the way, a key going down as it goes.
    let pink = if face == Face::Chosen { 1.0 } else { down };
    let layer = |e: gpui::AnyElement, a: f32| div().opacity(a).child(e);
    if pink < 1.0 {
        d = d.child(at(print_shape(format!("base-{id}"), &base, w, h, ink::CREMA, seed + 1, scale), 0.0, 0.0));
        if let Some(art) = letter.as_deref().and_then(|s| rim_art(s, &base, w, h, hue::I9, seed, scale)) {
            d = d.child(at(art, 0.0, 0.0));
        }
    }
    if pink > 0.0 {
        let a = pink;
        d = d.child(at(layer(print_shape(format!("base-{id}"), &base, w, h, ink::ROSE, seed + 1, scale), a), 0.0, 0.0));
        if let Some(art) = letter.as_deref().and_then(|s| rim_art(s, &base, w, h, ink::PINK_TEXT, seed, scale)) {
            d = d.child(at(layer(art, a), 0.0, 0.0));
        }
    }
    if pink < 1.0 {
        d = d.child(at(drawn(fw, fh, cap.clone(), None, col(ink::PAPER)), l, t_ + sink));
    }
    if pink > 0.0 {
        d = d.child(at(layer(print_shape(format!("cap-{id}"), &cap, fw, fh, ink::PINK, seed + 3, scale), pink), l, t_ + sink));
    }
    d.child(at(drawn(w, h, base, Some(1.0), col(hue::I12)), 0.0, 0.0))
        .child(at(writing(label, fw, fh, h, hue::I12), l, t_ + sink))
}

/// A chip: one key in a line of words, 19 pt tall, as wide as its label needs.
pub fn chip(key: &str, face: Face, scale: f32) -> Div {
    let (w, h) = chip_size(key);
    keycap(Label::Centre(key), w, h, face, 0.0, riso::str_seed(key, 7), scale)
}

pub fn chip_size(key: &str) -> (f32, f32) {
    ((10.0 + key.chars().count() as f32 * 7.0).max(20.0), 19.0)
}

fn lone_letter(key: &str, symbol: Option<&str>) -> bool {
    symbol.is_none() && key.chars().count() <= 2
}

/// Width of a 32 pt labeled key (`Keycap(size: .labeled)`).
pub fn labeled_w(key: &str, symbol: Option<&str>) -> f32 {
    if lone_letter(key, symbol) { 30.0 } else { (14.0 + key.chars().count() as f32 * 6.6).max(40.0) }
}

/// `Keycap(size: .labeled)`, 32 pt: the symbol small at the top left and the word along the
/// bottom; a lone letter sits large in the middle.
pub fn labeled(key: &str, sym: Option<&str>, seed: i64, face: Face, scale: f32) -> Div {
    let label = if lone_letter(key, sym) { Label::Centre(key) } else { Label::Key(sym, key) };
    keycap(label, labeled_w(key, sym), 32.0, face, 0.0, seed, scale)
}

const DEMO_H: f32 = 37.0;

fn demo_lone(key: (Option<&str>, &str)) -> bool {
    key.0.is_none() && key.1.chars().count() <= 3 && key.1 != "esc"
}

/// Size of a 37 pt demo key (`DrawnKeycap`).
pub fn demo_size(key: (Option<&str>, &str)) -> (f32, f32) {
    let (symbol, word) = key;
    if symbol.is_some() {
        return (46.0, DEMO_H);
    }
    if demo_lone(key) {
        return (DEMO_H, DEMO_H);
    }
    ((22.0 + word.chars().count() as f32 * 7.5).max(46.0), DEMO_H)
}

/// `DrawnKeycap`: the demo's key, 37 pt. `down` 0 up … 1 all the way down: the cap sinks into
/// its rim and prints pink.
pub fn demo(key: (Option<&str>, &str), down: f32, seed: i64, scale: f32) -> Div {
    let (w, h) = demo_size(key);
    let (symbol, word) = key;
    let lower = word.to_lowercase();
    // A letter or an F-key sits large in the middle; a key with a name (ctrl, Alt, space) has
    // its name along the bottom, like the modifiers beside it.
    let f_key = word.len() > 1 && word.starts_with('F') && word[1..].chars().all(|c| c.is_ascii_digit());
    let label = match symbol {
        Some(sym) => Label::Key(Some(sym), word),
        None if demo_lone(key) && (word.chars().count() == 1 || f_key) => Label::Centre(word),
        None => Label::Key(None, &lower),
    };
    keycap(label, w, h, Face::Rest, down, seed, scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_with_no_letter_has_no_rim_letter() {
        for s in ["⌘", "…", "↵", "⌫", "⇥"] {
            assert_eq!(rim_letter(Label::Centre(s)), None, "{s}");
        }
        assert_eq!(rim_letter(Label::Key(Some("⌃"), "control")).as_deref(), Some("C"));
        assert_eq!(rim_letter(Label::Centre("1–9")).as_deref(), Some("1"));
    }

    #[test]
    fn going_down_moves_the_cap_but_keeps_its_size() {
        for h in [19.0, 32.0, 37.0, 58.0] {
            let (_, t, _, b) = rim(h);
            assert!(travel(h) > 0.0 && travel(h) < b - t, "{h}");
        }
    }
}
