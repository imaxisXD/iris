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
    let plate = Plate { w, h, scale };
    let img = riso::try_cached(format!("keycap-rim-{letter}-{seed}-{rgb:?}"), &plate, || {
        let size = h * 1.5;
        let path = martian_path(letter, size, 800.0, 100.0, 0.0, -size * 0.18, h * 1.12)?;
        let m = riso::intersect(&plate.fill(&path), &shape_mask(&plate, base));
        Some(riso::print(&plate, rgb, seed + 2, &m, 0.85))
    })?;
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
    let chip = h < 24.0;
    let letter = if chip { None } else { rim_letter(label) };
    let dy = if chip { 1.0 } else { 1.5 };

    // Fast path for static keys (`down == 0.0` or `down == 1.0`): bake drop shadow + riso base +
    // rim letter + paper/pink cap + ink outline into ONE cached BGRA plate so footer chips and
    // shortcut caps emit 0 vector paths and 1 GPU quad instead of 3 Slug paths + 1–2 images.
    if down <= 0.001 || down >= 0.999 {
        let pressed_down = down >= 0.999;
        let pad = 2.0f32;
        let pad_b = dy + 2.0;
        let plate = Plate { w: w + 2.0 * pad, h: h + pad + pad_b, scale };
        let letter_key = letter.as_deref().unwrap_or("");
        let pressed_tag = u8::from(pressed_down);
        let img = riso::cached_bgra(
            format!("keycap-whole-{face:?}-{pressed_tag}-{seed}-{w}-{h}-{letter_key}"),
            &plate,
            || {
                let mut sheet = crate::raster::Sheet::new(Plate { w: plate.w, h: plate.h, scale }, 0.0, 0.0, 0.0);
                sheet.turn = sheet.turn.pre_translate(pad, pad);
                let drop_p = rounded(seed + 9, w, h, r).translated(0.0, dy);
                if let Some(sp) = drop_p.skia() {
                    sheet.fill(&sp, (8, 6, 5), 0.2);
                }
                let base = rounded(seed, w, h, r);
                let cap = rounded(seed + 3, fw, fh, r * 0.8);
                let base_skia = base.skia().expect("a closed key outline");
                let cap_skia = cap.skia().expect("a closed key outline");
                let cap_y = t_ + sink;
                if face == Face::Bare {
                    sheet.fill(&base_skia, ink::PAPER, 1.0);
                    let m = |a: u8, b: u8| (a as f32 * 0.35 + b as f32 * 0.65).round() as u8;
                    let faint = (m(hue::I12.0, ink::PAPER.0), m(hue::I12.1, ink::PAPER.1), m(hue::I12.2, ink::PAPER.2));
                    let cap_t = cap.translated(l, cap_y).skia().expect("a closed key outline");
                    sheet.stroke(&cap_t, 0.8, faint);
                } else {
                    let pink = face == Face::Chosen || pressed_down;
                    let base_plate = Plate { w, h, scale };
                    let base_mask = shape_mask(&base_plate, &base);
                    let base_rgb = if pink { ink::ROSE } else { ink::CREMA };
                    let base_rgba = riso::print(&base_plate, base_rgb, seed + 1, &base_mask, 1.0);
                    sheet.picture(&base_rgba, w, h, 0.0, 0.0);
                    if let Some(s) = letter.as_deref() {
                        let size = h * 1.5;
                        if let Some(path) = martian_path(s, size, 800.0, 100.0, 0.0, -size * 0.18, h * 1.12) {
                            let m = riso::intersect(&base_plate.fill(&path), &base_mask);
                            let rim_rgb = if pink { ink::PINK_TEXT } else { hue::I9 };
                            let rim_rgba = riso::print(&base_plate, rim_rgb, seed + 2, &m, 0.85);
                            sheet.picture(&rim_rgba, w, h, 0.0, 0.0);
                        }
                    }
                    if pink {
                        let cap_plate = Plate { w: fw, h: fh, scale };
                        let cap_rgba = riso::print(&cap_plate, ink::PINK, seed + 3, &shape_mask(&cap_plate, &cap), 1.0);
                        sheet.picture(&cap_rgba, fw, fh, l, cap_y);
                    } else {
                        let cap_t = cap.translated(l, cap_y).skia().expect("a closed key outline");
                        sheet.fill(&cap_t, ink::PAPER, 1.0);
                    }
                }
                sheet.stroke(&base_skia, 1.0, hue::I12);
                let _ = cap_skia;
                sheet.into_bgra()
            },
        );
        return sized(w, h)
            .child(at(printed(plate.w, plate.h, &img), -pad, -pad))
            .child(at(writing(label, fw, fh, h, hue::I12), l, t_ + sink));
    }

    let base = rounded(seed, w, h, r);
    let cap = rounded(seed + 3, fw, fh, r * 0.8);
    let id = format!("{seed}-{w}-{h}");
    let mut d = sized(w, h).child(at(drawn(w, h, rounded(seed + 9, w, h, r), None, drop(0.2)), 0.0, dy));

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
    labeled_down(key, sym, seed, face, 0.0, scale)
}

/// `Keycap(size: .labeled)`, 32 pt, held `down` (0 … 1): sinks into its rim and prints pink.
pub fn labeled_down(key: &str, sym: Option<&str>, seed: i64, face: Face, down: f32, scale: f32) -> Div {
    let label = if lone_letter(key, sym) { Label::Centre(key) } else { Label::Key(sym, key) };
    keycap(label, labeled_w(key, sym), 32.0, face, down, seed, scale)
}

const DEMO_H: f32 = 37.0;

fn demo_lone(key: (Option<&str>, &str)) -> bool {
    key.0.is_none() && key.1.chars().count() <= 3 && key.1 != "esc"
}

/// Size of a 37 pt demo key (`DrawnKeycap`).
pub fn demo_size(key: (Option<&str>, &str)) -> (f32, f32) {
    let (symbol, word) = key;
    if symbol.is_some() {
        if word.chars().count() > 7 {
            return ((16.0 + word.chars().count() as f32 * 6.8).max(46.0), DEMO_H);
        }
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

/// Hand-drawn open 270° pen arc with an endpoint dot — Iris's single canonical hold mark
/// (never reusing `BrushRing`, which DESIGN reserves for "chosen"). `frac` sweeps 0 … 1.
pub fn hold_arc_progress(size: f32, frac: f32, rgb: Rgb8) -> Div {
    let frac = frac.clamp(0.0, 1.0);
    let steps = ((20.0 * frac).ceil() as usize).max(2);
    let mut pts = Vec::with_capacity(steps + 1);
    let r = size * 0.36;
    let cx = size / 2.0;
    let cy = size / 2.0;
    for i in 0..=steps {
        let t = (i as f32 / steps as f32) * frac;
        let a = -std::f32::consts::FRAC_PI_2 + t * std::f32::consts::PI * 1.55;
        pts.push([cx + r * a.cos(), cy + r * a.sin()]);
    }
    let dot = crate::pen::hand_ellipse(77, 0.2, 4.0, 4.0);
    let mut d = sized(size, size);
    if frac > 0.04 {
        let arc = Pen::catmull_rom(&pts, false);
        d = d.child(at(drawn(size, size, arc, Some(1.6), col(rgb)), 0.0, 0.0));
    }
    d.child(at(drawn(4.0, 4.0, dot, None, col(rgb)), cx - 2.0, cy - 2.0))
}

/// Complete open 270° pen hold arc with center dot.
pub fn hold_arc(size: f32, rgb: Rgb8) -> Div {
    hold_arc_progress(size, 1.0, rgb)
}

/// Measures a `Trigger`'s rendered 32 pt labeled cap strip width in points.
pub fn trigger_row_width(trigger: crate::store::Trigger) -> f32 {
    match trigger {
        crate::store::Trigger::Keys(combo) => {
            let caps = crate::keys::labelled_caps(combo);
            caps.iter().map(|(s, w)| labeled_w(w, *s)).sum::<f32>() + 5.0 * caps.len().saturating_sub(1) as f32
        }
        crate::store::Trigger::TapTwice(key) => {
            let (sym, _) = crate::keys::labelled_single_key_cap(key);
            let label = crate::keys::single_key_side_word(key);
            labeled_w(&label, sym) + 8.0 + brush_w("×2", 19.0)
        }
        crate::store::Trigger::Hold(key) => {
            let (sym, _) = crate::keys::labelled_single_key_cap(key);
            let label = crate::keys::single_key_side_word(key);
            labeled_w(&label, sym) + 8.0 + 18.0 + 5.0 + brush_w("hold", 18.0)
        }
    }
}

/// Canonical 32 pt labeled `Trigger` visual used everywhere Iris shows shortcuts (Settings ›
/// Shortcuts, Setup `04 · SHORTCUTS`, Setup `3-try`, Setup `done`):
/// - `Keys`: one labeled cap per key.
/// - `TapTwice`: ONE side-labeled cap (`"left control"`, `"right Ctrl"`) + `"×2"` in brush.
/// - `Hold`: ONE side-labeled cap + `hold_arc` + `"hold"` in brush.
/// `down` optionally presses individual caps (`0.0 … 1.0`) for animated demos.
pub fn trigger_row_down(
    trigger: crate::store::Trigger,
    action_seed: i64,
    face: Face,
    down: &[f32],
    scale: f32,
) -> Div {
    let at_down = |i: usize| down.get(i).copied().unwrap_or(0.0);
    match trigger {
        crate::store::Trigger::Keys(combo) => {
            let caps = crate::keys::labelled_caps(combo);
            caps.iter().enumerate().fold(row().gap(z(5.0)).items_center().h(z(32.0)), |r, (i, (sym, word))| {
                r.child(labeled_down(word, *sym, 11 + i as i64 * 13 + action_seed * 5, face, at_down(i), scale))
            })
        }
        crate::store::Trigger::TapTwice(key) => {
            let (sym, _) = crate::keys::labelled_single_key_cap(key);
            let label = crate::keys::single_key_side_word(key);
            let x2_h = line_box(19.0, BRUSH_LINE);
            let d0 = at_down(0);
            let x2_col = if matches!(face, Face::Chosen) || d0 > 0.3 { ink::PINK_TEXT } else { hue::I11 };
            row().gap(z(8.0)).items_center().h(z(32.0))
                .child(labeled_down(&label, sym, 21 + action_seed * 5, face, d0, scale))
                .child(t("×2", crate::toast::brush_line(19.0, x2_h), x2_col))
        }
        crate::store::Trigger::Hold(key) => {
            let (sym, _) = crate::keys::labelled_single_key_cap(key);
            let label = crate::keys::single_key_side_word(key);
            let hold_h = line_box(18.0, BRUSH_LINE);
            let d0 = at_down(0);
            let mark_col = if d0 > 0.3 { ink::PINK_TEXT } else { hue::I12 };
            row().gap(z(8.0)).items_center().h(z(32.0))
                .child(labeled_down(&label, sym, 41 + action_seed * 5, face, d0, scale))
                .child(row().gap(z(5.0)).items_center()
                    .child(hold_arc(18.0, mark_col))
                    .child(t("hold", crate::toast::brush_line(18.0, hold_h), mark_col)))
        }
    }
}

/// Scales `trigger_row_down` down cleanly to fit within `max_w` without wrapping or overflowing.
/// Returns `(element, rendered_width)`.
pub fn trigger_row_fit(
    trigger: crate::store::Trigger,
    action_seed: i64,
    max_w: f32,
    face: Face,
    down: &[f32],
    scale: f32,
) -> (Div, f32) {
    let raw_w = trigger_row_width(trigger);
    let k = if raw_w > max_w && max_w > 0.0 { (max_w / raw_w).clamp(0.66, 1.0) } else { 1.0 };
    let el = with_zoom(zoom() * k, || trigger_row_down(trigger, action_seed, face, down, scale));
    (el, raw_w * k)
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

    /// Guardrail matching `star::tests::single_star_source_of_truth`: every keycap and hold-arc
    /// drawn anywhere in Iris must delegate to `gpui/src/keycap.rs`, preventing private outdated
    /// keycap clones (like Setup's former `mini_key` or `NoteDemo`'s `brush_ring` Hold mark).
    #[test]
    fn single_keycap_source_of_truth() {
        use std::path::{Path, PathBuf};
        fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let p = entry.unwrap().path();
                if p.is_dir() {
                    collect(&p, out);
                } else if p.extension().is_some_and(|e| e == "rs") {
                    out.push(p);
                }
            }
        }
        fn strip_comments(src: &str) -> String {
            src.lines()
                .map(|line| match line.find("//") {
                    Some(i) => &line[..i],
                    None => line,
                })
                .collect::<Vec<_>>()
                .join("\n")
        }
        let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        collect(&src_dir, &mut files);
        for path in &files {
            let rel = path.strip_prefix(&src_dir).unwrap().to_string_lossy().replace('\\', "/");
            if rel == "keycap.rs" {
                continue;
            }
            let raw = std::fs::read_to_string(path).unwrap();
            let code = strip_comments(&raw);
            for (idx, line) in code.lines().enumerate() {
                for banned in ["mini_key", "fn drawn_keycap(", "fn labeled_keycap(", "fn draw_keycap(", "fn hold_arc("] {
                    assert!(
                        !line.contains(banned),
                        "{rel}:{} defines or calls bespoke keycap/hold helper `{banned}` — use crate::keycap instead",
                        idx + 1
                    );
                }
            }
        }
        for surface in ["setup.rs", "pages/shortcuts.rs", "pages/notes.rs", "parts.rs"] {
            let text = std::fs::read_to_string(src_dir.join(surface)).unwrap();
            assert!(
                text.contains("crate::keycap::"),
                "{surface} must render keys through crate::keycap::"
            );
        }
        // `NoteDemo`'s Hold gesture must use `keycap::hold_arc_progress`, never `brush_ring`
        // (DESIGN reserves `BrushRing` for "chosen").
        let notes = std::fs::read_to_string(src_dir.join("pages/notes.rs")).unwrap();
        let key_card_fn = notes.split("fn key_card(").nth(1).expect("fn key_card in notes.rs");
        let hold_section = key_card_fn.split("DemoGesture::Hold => {").nth(1).expect("Hold branch in key_card");
        let hold_body = hold_section.split("let k = d.tape_on()").next().unwrap_or(hold_section);
        assert!(hold_body.contains("keycap::hold_arc_progress"), "notes.rs Hold must use keycap::hold_arc_progress");
        assert!(!hold_body.contains("brush_ring"), "notes.rs Hold must not misuse BrushRing");
    }
}
