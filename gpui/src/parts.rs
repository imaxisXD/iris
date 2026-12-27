//! Iris's parts in GPUI: type, pen rules, keycaps, buttons, the tone row, tape, notes.
//! Each follows its Swift namesake (DESIGN.md, "Components"); sizes are the Swift ones.
//!
//! Layout and type are GPUI's (flex boxes, its text). Pen lines are GPUI vector paths. Printed
//! ink is baked on the CPU through the riso screen and shown as GPUI images. What Iris sets a
//! degree off straight is printed whole into one picture (`raster`): GPUI can't turn a box.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use gpui::{AnyElement, AppContext, Div, Font, FontFallbacks, Hsla, InteractiveElement, IntoElement, ParentElement, Pixels, Rgba, Role, SharedString, ShapedLine, Stateful, StatefulInteractiveElement, Styled, TextRun, TextSystem, WindowTextSystem, canvas, div, px};
use skrifa::outline::DrawSettings;
use skrifa::{FontRef, MetadataProvider, instance::{LocationRef, Size}};
use tiny_skia::{FillRule, PathBuilder, Transform};
use unicode_segmentation::UnicodeSegmentation;


use crate::pen::{self, Pen};
use crate::raster::{self, Sheet};
use crate::riso::{self, Img, Plate, Rgb8, Rng, col, hue, ink, over};

pub const MONO_430: &[u8] = include_bytes!("../fonts/IrisMono-430.ttf");
pub const MONO_450: &[u8] = include_bytes!("../fonts/IrisMono-450.ttf");
pub const MONO_560: &[u8] = include_bytes!("../fonts/IrisMono-560.ttf");
pub const MARTIAN: &[u8] = include_bytes!("../../Sources/Iris/Resources/Fonts/MartianMono-Variable.ttf");
pub const CAVEAT: &[u8] = include_bytes!("../../Sources/Iris/Resources/Fonts/CaveatBrush-Regular.ttf");

// MARK: - Zoom

thread_local! {
    /// How big the panel is laid out: 1 normally; less while it unrolls out of the flower.
    static ZOOM: std::cell::Cell<f32> = const { std::cell::Cell::new(1.0) };
}

/// The current zoom.
pub fn zoom() -> f32 {
    ZOOM.with(|z| z.get())
}

/// `v` points at the current zoom. Every size in the panel goes through this, so the panel can
/// be laid out smaller while it unrolls: GPUI can't scale a box once it's laid out.
pub fn z(v: f32) -> Pixels {
    px(v * zoom())
}

/// Builds with everything `k` times its size (quantised, so text and pictures come in a few
/// sizes rather than a new one every frame).
pub fn with_zoom<R>(k: f32, f: impl FnOnce() -> R) -> R {
    let k = ((k * 256.0).round() / 256.0).max(1.0 / 256.0);
    let was = ZOOM.with(|z| z.replace(k));
    let out = f();
    ZOOM.with(|z| z.set(was));
    out
}

/// The size text of `size` is really drawn at at the current zoom: snapped to half points unless
/// it's at rest, so the glyph atlas isn't thrashed by 30+ sizes while the panel unrolls or a
/// button is pressed in.
pub fn drawn_size(size: f32) -> f32 {
    let k = zoom();
    if (k - 1.0).abs() <= 1e-4 { size } else { ((size * k * 2.0).round() / 2.0).max(1.0) }
}

/// The zoom to lay lines of `ts` out at so they and what's marked on them stay together: the one
/// their letters are drawn at (`drawn_size`), up to 2% off the paper's. Laid out at the paper's,
/// a line that fills its room lost its last letters while the panel unrolled, and the pink slid
/// off its words. `room` is how much wider than the paper's own zoom they may be (1.02: 2%); past
/// that they go a half point down.
pub fn zoom_for(ts: Ts, room: f32) -> f32 {
    let at = drawn_size(ts.size) / ts.size;
    if at > zoom() * room { at - 0.5 / ts.size } else { at }
}

/// `with_zoom` at `zoom_for`, as it is: it takes few sizes already.
pub fn with_zoom_for<R>(ts: Ts, room: f32, f: impl FnOnce() -> R) -> R {
    let was = ZOOM.with(|z| z.replace(zoom_for(ts, room)));
    let out = f();
    ZOOM.with(|z| z.set(was));
    out
}

// MARK: - Type

/// Martian Mono's advance at width 87.5, as a share of the size: every glyph the same.
pub const MONO_ADVANCE: f32 = 0.650;
/// Line heights as a share of the size (ascent + descent, no leading).
pub const MONO_LINE: f32 = 1.2;
pub const BRUSH_LINE: f32 = 1.26;
pub const BRUSH_ASCENT: f32 = 0.96;
/// Caveat Brush's x-height (`OS/2.sxHeight`, 420 of 1000 units).
pub const BRUSH_X_HEIGHT: f32 = 0.42;

/// How far below the middle of a row brush words of `size` stand, for the middle of their small
/// letters to be on it. Printed capitals have theirs there, so words and keys side by side read as
/// one line. In the middle of its own line box, as text is set, brush hangs lower (`brush_raise`).
pub fn brush_foot(size: f32) -> f32 {
    size * BRUSH_X_HEIGHT / 2.0
}

/// How far up a brush line's box goes to stand on `brush_foot`.
pub fn brush_raise(size: f32) -> f32 {
    size * (BRUSH_ASCENT - BRUSH_LINE / 2.0) - brush_foot(size)
}

/// A note's lean at the panel's foot, for one `w` wide: two degrees, less for a long one, which
/// climbs no more than 3 points from its first word to its last. At two degrees a long error started
/// below its row and ended above it.
fn note_lean(w: f32) -> f32 {
    -(3.0 / w.max(1.0)).atan().to_degrees().min(2.0)
}

/// A line's box: SwiftUI lays a line out on whole points (13.5 pt Martian takes 17, not 16.2).
pub fn line_box(size: f32, share: f32) -> f32 {
    (size * share - 0.01).ceil()
}

/// A text style: GPUI has no letter spacing, so tracked mono is set a cell a letter.
#[derive(Clone, Copy)]
pub struct Ts {
    pub family: &'static str,
    pub bytes: &'static [u8],
    pub size: f32,
    pub line: f32,
    pub tracking: f32,
    pub mono: bool,
}

impl Ts {
    pub fn tracked(self, tracking: f32) -> Ts {
        Ts { tracking, ..self }
    }
    pub fn line(self, line: f32) -> Ts {
        Ts { line, ..self }
    }
}

/// `DS.Font.martian(size, weight:)`: one face at width 87.5. GPUI can't set a variable font's
/// axes, so each weight is a fixed cut of Martian Mono (`tools/mono_cuts.py`).
pub fn martian(size: f32, weight: u16) -> Ts {
    let (family, bytes) = match weight {
        430 => ("Iris Mono 430", MONO_430),
        560 => ("Iris Mono 560", MONO_560),
        _ => ("Iris Mono 450", MONO_450),
    };
    Ts { family, bytes, size, line: size * MONO_LINE, tracking: 0.0, mono: true }
}
pub fn caption() -> Ts { martian(11.0, 450) }
pub fn body() -> Ts { martian(12.5, 450) }
pub fn subtitle() -> Ts { martian(13.5, 450) }
pub fn key_font() -> Ts { martian(10.5, 560) }

/// A key's face: Martian Mono has no ⌘ ⇥ ↵ ⌥ ⌃ ⇧, and Core Text sets them in Menlo in the Swift
/// app, so they're set in Menlo here (Windows has them in Segoe UI Symbol).
pub fn key_face(key: &str) -> Ts {
    if key == "⌫" && !cfg!(target_os = "windows") {
        Ts { family: ".SystemUIFont", size: 12.5, line: 15.0, ..key_font() }
    } else if key.chars().all(|c| "⌘⇥↵⌥⌃⇧⌫⎋".contains(c)) {
        let family = if cfg!(target_os = "windows") { "Segoe UI Symbol" } else { "Menlo" };
        Ts { family, ..key_font() }
    } else {
        key_font()
    }
}

/// `DS.Font.brush(size)`: Caveat Brush, for Iris's own words.
pub fn brush(size: f32) -> Ts {
    Ts { family: "Caveat Brush", bytes: CAVEAT, size, line: line_box(size, BRUSH_LINE), tracking: 0.0, mono: false }
}

thread_local! {
    /// GPUI's fallback-capable text shaper, registered once at app/snapshot startup so layout
    /// measurement and diff markers handle CJK, Arabic RTL, Vietnamese, and emoji accurately.
    static TEXT_SYS: RefCell<Option<(Arc<TextSystem>, WindowTextSystem, usize)>> = const { RefCell::new(None) };
}

/// Registers GPUI's `TextSystem` for accurate non-ASCII / fallback shaping and measurement.
pub fn set_text_system(ts: Arc<TextSystem>) {
    let wts = WindowTextSystem::new(ts.clone());
    TEXT_SYS.with(|slot| *slot.borrow_mut() = Some((ts, wts, 0)));
}

fn caveat_font() -> &'static FontRef<'static> {
    static FONT: OnceLock<FontRef<'static>> = OnceLock::new();
    FONT.get_or_init(|| FontRef::new(CAVEAT).expect("embedded Caveat Brush font"))
}

fn martian_font() -> &'static FontRef<'static> {
    static FONT: OnceLock<FontRef<'static>> = OnceLock::new();
    FONT.get_or_init(|| FontRef::new(MARTIAN).expect("embedded Martian Mono font"))
}

fn fallbacks() -> FontFallbacks {
    thread_local! {
        static FB: FontFallbacks = FontFallbacks::from_fonts(vec!["Menlo".into(), "Segoe UI Symbol".into()]);
    }
    FB.with(Clone::clone)
}

/// Resets GPUI's standalone shaping cache cleanly between frames once it grows large, rather
/// than nuking it mid-frame every 512 shapes.
pub fn maybe_reset_text_cache() {
    TEXT_SYS.with(|slot| {
        if let Some((arc, wts, uses)) = slot.borrow_mut().as_mut()
            && *uses >= 2048
        {
            *wts = WindowTextSystem::new(arc.clone());
            *uses = 0;
        }
    });
}

/// Shapes a single line (`\n`-free) using GPUI's platform text system with Iris's exact fallbacks.
pub fn shape_line(ts: Ts, s: &str) -> Option<ShapedLine> {
    if s.is_empty() || s.contains('\n') {
        return None;
    }
    TEXT_SYS.with(|slot| {
        let mut guard = slot.borrow_mut();
        let (arc, wts, uses) = guard.as_mut()?;
        *uses += 1;
        if *uses >= 4096 {
            *wts = WindowTextSystem::new(arc.clone());
            *uses = 0;
        }
        let font = Font {
            family: ts.family.into(),
            fallbacks: Some(fallbacks()),
            ..Default::default()
        };
        let run = TextRun { len: s.len(), font, color: Hsla::black(), background_color: None, underline: None, strikethrough: None };
        Some(wts.shape_line(SharedString::from(s.to_string()), px(ts.size), &[run], None))
    })
}

/// Fallback visual width estimate for non-ASCII graphemes when no GPUI `TextSystem` is active (unit tests).
pub fn fallback_grapheme_w(g: &str, adv: f32) -> f32 {
    if g == "\t" {
        return adv * 4.0;
    }
    if g.is_ascii() {
        return adv;
    }
    let Some(first) = g.chars().next() else { return 0.0 };
    let cp = first as u32;
    let wide = (0x1100..=0x115F).contains(&cp)
        || (0x2E80..=0xA4CF).contains(&cp)
        || (0xAC00..=0xD7A3).contains(&cp)
        || (0xF900..=0xFAFF).contains(&cp)
        || (0xFE10..=0xFE6F).contains(&cp)
        || (0xFF00..=0xFF60).contains(&cp)
        || (0x1F300..=0x1FAFF).contains(&cp)
        || (0x20000..=0x3FFFD).contains(&cp);
    if wide { adv * 1.65 } else { adv }
}

/// True when `g` is a CJK/ideographic grapheme that can wrap without surrounding spaces.
pub fn is_cjk_grapheme(g: &str) -> bool {
    let Some(c) = g.chars().next() else { return false };
    let cp = c as u32;
    (0x3040..=0x30FF).contains(&cp)
        || (0x3400..=0x4DBF).contains(&cp)
        || (0x4E00..=0x9FFF).contains(&cp)
        || (0xAC00..=0xD7A3).contains(&cp)
        || (0xF900..=0xFAFF).contains(&cp)
        || (0x20000..=0x2FA1F).contains(&cp)
}

pub fn is_ws_grapheme(g: &str) -> bool {
    !g.is_empty() && g.chars().all(char::is_whitespace)
}

/// Visual width of one line of text in `ts`, using GPUI's fallback-capable shaper for non-ASCII/tabs
/// and preserving exact `mono_w` for printable ASCII mono.
pub fn measured_w(ts: Ts, s: &str) -> f32 {
    if s.is_empty() {
        return 0.0;
    }
    if ts.mono && s.bytes().all(|b| (0x20..=0x7E).contains(&b)) {
        return mono_w(s, ts.size, ts.tracking);
    }
    thread_local! {
        static MEASURED_W: RefCell<HashMap<(&'static str, u32, String), f32>> = RefCell::new(HashMap::new());
    }
    let key = (ts.family, ts.size.to_bits(), s.to_string());
    if let Some(w) = MEASURED_W.with(|m| m.borrow().get(&key).copied()) {
        return w;
    }
    let w = if let Some(line) = shape_line(ts, s) {
        f32::from(line.width())
    } else {
        let adv = ts.size * MONO_ADVANCE;
        s.graphemes(true).map(|g| fallback_grapheme_w(g, adv)).sum()
    };
    MEASURED_W.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() >= 1024 {
            m.clear();
        }
        m.insert(key, w);
    });
    w
}

/// Display column width of a single Unicode scalar in a monospace font:
/// 0 for combining marks, variation selectors, ZWJ, and emoji skin-tone modifiers;
/// 2 for East Asian Wide / Fullwidth scripts (CJK, Kana, Hangul) and Emoji-presentation blocks;
/// 1 otherwise (keeping Iris's text symbols like `✓`, `✻`, `→`, `⌘` at 1 column).
pub fn char_display_cols(c: char) -> usize {
    let u = c as u32;
    if matches!(
        u,
        0x0300..=0x036F
            | 0x1AB0..=0x1AFF
            | 0x1DC0..=0x1DFF
            | 0x200B..=0x200F
            | 0x20D0..=0x20FF
            | 0xFE00..=0xFE0F
            | 0xFE20..=0xFE2F
            | 0x1F3FB..=0x1F3FF
            | 0xE0100..=0xE01EF
    ) {
        return 0;
    }
    if is_wide_emoji(c)
        || matches!(
            u,
            0x1100..=0x115F
                | 0x2329..=0x232A
                | 0x2E80..=0x303E
                | 0x3041..=0x33FF
                | 0x3400..=0x4DBF
                | 0x4E00..=0xA4CF
                | 0xAC00..=0xD7A3
                | 0xF900..=0xFAFF
                | 0xFE10..=0xFE19
                | 0xFE30..=0xFE6F
                | 0xFF00..=0xFF60
                | 0xFFE0..=0xFFE6
                | 0x20000..=0x3FFFD
        )
    {
        return 2;
    }
    1
}

/// True for Emoji-presentation scalars (excluding text-default dingbats like `✓` U+2713 and `✻` U+273B).
pub fn is_wide_emoji(c: char) -> bool {
    matches!(
        c as u32,
        0x231A..=0x231B
            | 0x23E9..=0x23F3
            | 0x23F8..=0x23FA
            | 0x2614..=0x2615
            | 0x2648..=0x2653
            | 0x267F
            | 0x2693
            | 0x26A1
            | 0x26AA..=0x26AB
            | 0x26BD..=0x26BE
            | 0x26C4..=0x26C5
            | 0x26CE
            | 0x26D4
            | 0x26EA
            | 0x26F2..=0x26F3
            | 0x26F5
            | 0x26FA
            | 0x26FD
            | 0x2705
            | 0x270A..=0x270B
            | 0x2728
            | 0x274C
            | 0x274E
            | 0x2753..=0x2755
            | 0x2757
            | 0x2795..=0x2797
            | 0x27B0
            | 0x27BF
            | 0x2B1B..=0x2B1C
            | 0x2B50
            | 0x2B55
            | 0x1F300..=0x1FAFF
    )
}

/// Visual monospace column count of `s`, treating ZWJ emoji sequences and Regional Indicator flag
/// pairs (`🇮🇳`) as single 2-column glyphs while preserving Indic ZWJ conjunct widths.
pub fn str_display_cols(s: &str) -> usize {
    let mut cols = 0usize;
    let mut after_zwj = false;
    let mut in_flag = false;
    for c in s.chars() {
        if c == '\u{200D}' {
            after_zwj = true;
            in_flag = false;
            continue;
        }
        let u = c as u32;
        if (0x1F1E6..=0x1F1FF).contains(&u) {
            if in_flag {
                in_flag = false; // second half of a flag pair shares the same 2-col glyph
            } else {
                cols += 2;
                in_flag = true;
            }
            after_zwj = false;
            continue;
        }
        in_flag = false;
        let w = char_display_cols(c);
        if after_zwj {
            after_zwj = false;
            if is_wide_emoji(c) {
                continue;
            }
        }
        cols += w;
    }
    cols
}

/// The width of a line of mono text: every display column is one advance, plus the tracking.
pub fn mono_w(s: &str, size: f32, tracking: f32) -> f32 {
    str_display_cols(s) as f32 * (size * MONO_ADVANCE + tracking)
}

/// The width of brush words as SwiftUI sizes them: their advances, widened to take in ink that
/// overhangs either end (Caveat's letters reach past their advance). Uses GPUI's fallback-capable
/// shaper directly whenever `s` contains characters outside Caveat Brush (CJK, Arabic, emoji, Vietnamese).
pub fn brush_w(s: &str, size: f32) -> f32 {
    if s.is_empty() {
        return 0.0;
    }
    thread_local! {
        static BW: RefCell<HashMap<(String, u32), f32>> = RefCell::new(HashMap::new());
    }
    let key = (s.to_string(), size.to_bits());
    if let Some(w) = BW.with(|m| m.borrow().get(&key).copied()) {
        return w;
    }
    let w = if crate::raster::has_all_glyphs(CAVEAT, s) {
        brush_box(s, size).1
    } else {
        measured_w(brush(size), s)
    };
    BW.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() >= 512 {
            m.clear();
        }
        m.insert(key, w);
    });
    w
}

/// (lead, width): the ink overhanging the start, and the width with both overhangs.
pub fn brush_box(s: &str, size: f32) -> (f32, f32) {
    thread_local! { static W: RefCell<HashMap<(String, u32), (f32, f32)>> = RefCell::new(HashMap::new()); }
    let key = (s.to_string(), size.to_bits());
    if let Some(w) = W.with(|m| m.borrow().get(&key).copied()) {
        return w;
    }
    let font = caveat_font();
    let gm = font.glyph_metrics(Size::new(size), LocationRef::default());
    let (mut pen, mut left, mut right) = (0.0f32, 0.0f32, 0.0f32);
    for (g, adv) in crate::raster::shape(CAVEAT, s, size) {
        if let Some(b) = gm.bounds(g) {
            left = left.min(pen + b.x_min);
            right = right.max(pen + b.x_max);
        }
        pen += adv;
    }
    let lead = (-left).max(0.0);
    let w = (lead, pen.max(right) + lead);
    W.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() >= 512 {
            m.clear();
        }
        m.insert(key, w);
    });
    w
}

/// A text box in a style: one line, its line box `ts.line` tall.
pub fn styled(ts: Ts, c: Rgb8) -> Div {
    let mut d = div().flex_none().font_family(ts.family).text_size(px(drawn_size(ts.size))).line_height(z(ts.line))
        .text_color(col(c)).whitespace_nowrap();
    // The keycaps' ⌘ ⇥ ↵ aren't in Martian Mono: Core Text falls back to Menlo for them in the
    // Swift app; Windows has them in Segoe UI Symbol.
    d.text_style().font_fallbacks = Some(fallbacks());
    let _ = ts.mono;
    d
}

/// One line of text. Tracked ASCII mono is set a cell a letter, each cell one advance plus
/// tracking; non-ASCII strings (CJK, Arabic RTL, emoji, combining marks) render as one shaped run
/// so ligatures, bidi ordering, and wide glyphs never collide or reverse.
pub fn t(s: impl Into<String>, ts: Ts, c: Rgb8) -> Div {
    let s: String = s.into();
    if ts.tracking == 0.0 || !ts.mono || !s.is_ascii() {
        return styled(ts, c).child(s);
    }
    let cell = ts.size * MONO_ADVANCE + ts.tracking;
    let mut r = styled(ts, c).flex().flex_row();
    for ch in s.chars() {
        r = r.child(div().flex_none().w(z(cell)).child(ch.to_string()));
    }
    r
}

// MARK: - Building blocks


/// A box of fixed size that holds children placed with `at`.
pub fn sized(w: f32, h: f32) -> Div {
    div().flex_none().relative().w(z(w)).h(z(h))
}

/// `e` at (`x`, `y`) inside its parent, out of flow.
pub fn at(e: impl IntoElement, x: f32, y: f32) -> Div {
    div().absolute().left(z(x)).top(z(y)).child(e)
}

/// A pen path in a `w`×`h` box: stroked `width` wide, or filled when `width` is `None`.
pub fn drawn(w: f32, h: f32, path: Pen, width: Option<f32>, color: Rgba) -> AnyElement {
    if color.a <= 0.001 || w <= 0.0 || h <= 0.0 {
        return div().flex_none().w(z(w.max(0.0))).h(z(h.max(0.0))).into_any_element();
    }
    let k = zoom();
    canvas(|_, _, _| (), move |b, _, window, _| {
        if let Some(p) = path.gpui(b.origin, width, k) {
            window.paint_path(p, color);
        }
    })
    .flex_none().w(z(w)).h(z(h)).into_any_element()
}

fn rgba_key(c: Rgba) -> u32 {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    (b(c.r) << 24) | (b(c.g) << 16) | (b(c.b) << 8) | b(c.a)
}

fn pixmap_into_bgra(pm: tiny_skia::Pixmap) -> Vec<u8> {
    let mut out = pm.take();
    for px in out.chunks_exact_mut(4) {
        let a = px[3];
        if a == 0 {
            continue;
        }
        if a == 255 {
            px.swap(0, 2);
            continue;
        }
        let a32 = a as u32;
        let half = a32 / 2;
        let r = ((px[0] as u32 * 255 + half) / a32).min(255) as u8;
        let g = ((px[1] as u32 * 255 + half) / a32).min(255) as u8;
        let b = ((px[2] as u32 * 255 + half) / a32).min(255) as u8;
        px[0] = b;
        px[1] = g;
        px[2] = r;
    }
    out
}

pub fn stroke_plate_bgra(plate: &Plate, path: &Pen, width: f32, color: Rgba) -> Vec<u8> {
    let (pw, ph) = plate.px();
    let mut pm = tiny_skia::Pixmap::new(pw, ph).unwrap();
    if let Some(p) = path.skia() {
        let mut paint = tiny_skia::Paint::default();
        paint.set_color(tiny_skia::Color::from_rgba(color.r.clamp(0.0, 1.0), color.g.clamp(0.0, 1.0), color.b.clamp(0.0, 1.0), color.a.clamp(0.0, 1.0)).unwrap());
        paint.anti_alias = true;
        let st = tiny_skia::Stroke {
            width,
            line_cap: tiny_skia::LineCap::Round,
            line_join: tiny_skia::LineJoin::Round,
            ..Default::default()
        };
        pm.stroke_path(&p, &paint, &st, plate.transform(), None);
    }
    pixmap_into_bgra(pm)
}

pub fn fill_plate_bgra(plate: &Plate, path: &Pen, color: Rgba) -> Vec<u8> {
    let (pw, ph) = plate.px();
    let mut pm = tiny_skia::Pixmap::new(pw, ph).unwrap();
    if let Some(p) = path.skia() {
        let mut paint = tiny_skia::Paint::default();
        paint.set_color(tiny_skia::Color::from_rgba(color.r.clamp(0.0, 1.0), color.g.clamp(0.0, 1.0), color.b.clamp(0.0, 1.0), color.a.clamp(0.0, 1.0)).unwrap());
        paint.anti_alias = true;
        pm.fill_path(&p, &paint, FillRule::Winding, plate.transform(), None);
    }
    pixmap_into_bgra(pm)
}

/// A printed picture in a `w`×`h` box, one image pixel a device pixel.
pub fn printed(w: f32, h: f32, img: &Img) -> AnyElement {
    let img = img.clone();
    canvas(|_, _, _| (), move |b, _, window, _| {
        let _ = window.paint_image(b, b, Default::default(), img, 0, false);
    })
    .flex_none().w(z(w)).h(z(h)).into_any_element()
}

/// A printed picture filling its box (stretched if the box changes size).
pub fn printed_fill(img: &Img) -> AnyElement {
    let img = img.clone();
    canvas(|_, _, _| (), move |b, _, window, _| {
        let _ = window.paint_image(b, b, Default::default(), img, 0, false);
    })
    .size_full().into_any_element()
}

/// `PenRule`: a divider drawn with the pen, `length` long, 3 points tall. Cached in `riso::PRINTS`
/// so static dividers draw as a single textured quad instead of re-tessellating ~80 cubics/frame.
pub fn pen_rule(seed: i64, length: f32, color: Rgba, width: f32) -> AnyElement {
    if color.a <= 0.001 || length <= 0.0 {
        return sized(length.max(0.0), 3.0).into_any_element();
    }
    let scale = crate::interact::get().map_or(2.0, |l| l.scale);
    let pad_x = 2.0f32;
    let pad_y = 1.0f32;
    let plate = Plate { w: length + 2.0 * pad_x, h: 3.0 + 2.0 * pad_y, scale };
    let ck = rgba_key(color);
    let img = riso::cached_bgra(format!("pen-rule-{seed}-{length}-{ck:08x}-{width}"), &plate, || {
        stroke_plate_bgra(&plate, &pen::hand_line(seed, 0.5, pad_x, 1.5 + pad_y, length), width, color)
    });
    sized(length, 3.0).child(at(printed(plate.w, plate.h, &img), -pad_x, -pad_y)).into_any_element()
}

/// `HandRect` filled flat (a key's drop, a wash).
pub fn hand_fill(seed: i64, wobble: f32, w: f32, h: f32, color: Rgba) -> AnyElement {
    if color.a <= 0.001 || w <= 0.0 || h <= 0.0 {
        return div().flex_none().w(z(w.max(0.0))).h(z(h.max(0.0))).into_any_element();
    }
    drawn(w, h, pen::hand_rect(seed, wobble, 0.0, true, 0.0, 0.0, w, h), None, color)
}

/// `HandRect` stroked with the pen. Small static controls (switches, checkboxes, dropdown caps,
/// badges) are cached as tiny BGRA plates to avoid per-frame Slug tessellation; large dynamic
/// borders stay crisp vector paths so they never bloat the GPU atlas with hollow transparent tiles.
pub fn hand_outline(seed: i64, wobble: f32, overshoot: f32, w: f32, h: f32, color: Rgba, width: f32) -> AnyElement {
    if color.a <= 0.001 || w <= 0.0 || h <= 0.0 {
        return div().flex_none().w(z(w.max(0.0))).h(z(h.max(0.0))).into_any_element();
    }
    if w <= 120.0 && h <= 60.0 {
        let scale = crate::interact::get().map_or(2.0, |l| l.scale);
        let pad = (wobble + width + 2.0).ceil();
        let plate = Plate { w: w + 2.0 * pad, h: h + 2.0 * pad, scale };
        let ck = rgba_key(color);
        let img = riso::cached_bgra(format!("hand-out-{seed}-{wobble}-{overshoot}-{w}-{h}-{ck:08x}-{width}"), &plate, || {
            stroke_plate_bgra(&plate, &pen::hand_rect(seed, wobble, overshoot, false, pad, pad, w, h), width, color)
        });
        return sized(w, h).child(at(printed(plate.w, plate.h, &img), -pad, -pad)).into_any_element();
    }
    drawn(w, h, pen::hand_rect(seed, wobble, overshoot, false, 0.0, 0.0, w, h), Some(width), color)
}

/// `HandRect(closed: true).printedInk(rgb, seed:)`.
pub fn hand_printed(seed: i64, wobble: f32, w: f32, h: f32, rgb: Rgb8, ink_seed: i64, scale: f32) -> AnyElement {
    let plate = Plate { w, h, scale };
    let px_ = riso::cached(format!("handrect-{seed}-{wobble}-{rgb:?}-{ink_seed}"), &plate, || {
        let mask = plate.fill(&pen::hand_rect(seed, wobble, 0.0, true, 0.0, 0.0, w, h).skia().unwrap());
        riso::print(&plate, rgb, ink_seed, &mask, 1.0)
    });
    printed(w, h, &px_)
}

/// Same as `hand_printed`, for widths that change continuously (progress bars) so intermediate
/// frames are released on the next frame instead of populating `riso::PRINTS`.
pub fn hand_printed_frame(seed: i64, wobble: f32, w: f32, h: f32, rgb: Rgb8, ink_seed: i64, scale: f32) -> AnyElement {
    let plate = Plate { w, h, scale };
    let (pw, ph) = plate.px();
    let mask = plate.fill(&pen::hand_rect(seed, wobble, 0.0, true, 0.0, 0.0, w, h).skia().unwrap());
    let px_ = riso::frame_image(pw, ph, riso::print(&plate, rgb, ink_seed, &mask, 1.0));
    printed(w, h, &px_)
}

/// Vertical padding needed above and below a `w`-wide marker rotated by `degrees`.
fn marker_pad(w: f32, degrees: f32) -> f32 {
    (w * degrees.to_radians().sin().abs() / 2.0).ceil() + 1.0
}

/// Coverage mask for `MarkerSwipe`: a rough paintbrush stroke inside `0..w × 0..bh` with subtle
/// dry-brush streaks cut near the trailing right bristles (matching `BrushSlab` DNA), rotated by
/// `degrees` about its centre.
fn marker_mask(plate: &Plate, w: f32, bh: f32, pad: f32, seed: i64, degrees: f32) -> tiny_skia::Mask {
    let path = pen::paintbrush_stroke(seed, w, bh);
    let turn = tiny_skia::Transform::from_rotate_at(degrees, w / 2.0, pad + bh / 2.0);
    let stroke = path.translated(0.0, pad).skia().unwrap().transform(turn).unwrap();
    let shape = plate.fill(&stroke);
    let mut pm = riso::opaque(plate, 10.0);
    let mut rng = riso::Rng::new(seed.wrapping_mul(31).wrapping_add(7));
    let inset_l = 2.8f32.min(w * 0.14);
    let inset_r = 4.8f32.min(w * 0.22);
    let body_w = (w - inset_l - inset_r).max(4.0);
    let xf = plate.transform().pre_concat(turn);
    for _ in 0..5 {
        let edge = rng.f() < 0.75;
        let sy = pad + if edge {
            if rng.f() < 0.5 { bh * (0.14 + rng.f() * 0.16) } else { bh * (0.72 + rng.f() * 0.16) }
        } else {
            bh * (0.38 + rng.f() * 0.24)
        };
        let slen = (body_w * 0.45).min(10.0 + rng.f() * 20.0);
        let sx = (w - inset_r * 0.7 - slen - rng.f() * (body_w * 0.25).min(16.0)).max(inset_l + 2.0);
        let mut p = Pen::new();
        p.m(sx, sy);
        p.l((sx + slen).min(w - 0.5), sy + (rng.f() - 0.5) * 0.5);
        if let Some(sp) = p.skia() {
            let mut paint = tiny_skia::Paint::default();
            let alpha = 0.42 + rng.f() * 0.42;
            paint.set_color(tiny_skia::Color::from_rgba(0.0, 0.0, 0.0, alpha).unwrap());
            paint.blend_mode = tiny_skia::BlendMode::DestinationOut;
            paint.anti_alias = true;
            let st = tiny_skia::Stroke {
                width: 0.5 + rng.f() * 0.5,
                line_cap: tiny_skia::LineCap::Round,
                ..Default::default()
            };
            pm.stroke_path(&sp, &paint, &st, xf, None);
        }
    }
    riso::intersect(&shape, &riso::alpha_mask(&pm))
}

/// The way an editor's hand takes a pencil through `words`, `w` points long at `size`: points from
/// where the words start, on the line their letters stand on. Through the middle of the letters and
/// never quite straight. The same words are always crossed out the same way.
///
/// A mark or a blank on its own gets the same line, leaning more, or it would run along a dash instead
/// of through it. It says little by itself over a full stop: the patch under one (`worn_screen_tile`
/// in `panel.rs`) says what it goes through.
fn pencil_path(words: &str, w: f32, size: f32) -> Vec<[f32; 2]> {
    let mut rng = riso::Rng::new(pencil_seed(words));
    let marks = only_marks(words);
    // Half a small letter's height, or half a capital's.
    let small = marks || words.chars().any(|c| c.is_alphabetic() && !c.is_uppercase());
    let mid = -size * if small { 0.315 } else { 0.4 };
    // Letters often stand right against a mark, and the line mustn't start on one of them.
    let ends = if marks { [-1.0, w + 1.0] } else { [-1.2 - rng.f() * 1.3, w + 1.0 + rng.f() * 1.5] };
    // One word is one or two bends of the wrist; a long line drifts, each bend its own length and
    // depth, and now and then two the same way.
    let bends = ((w / 26.0).round() as usize).clamp(1, 40);
    let (mut side, lean) = (if rng.f() < 0.5 { 1.0f32 } else { -1.0 }, if marks { size * 0.32 } else { (0.4 + rng.f() * 0.7).min(w / 30.0) });
    let gaps: Vec<f32> = (0..=bends).map(|_| 0.55 + rng.f()).collect();
    let whole: f32 = gaps.iter().sum();
    let mut points = vec![[ends[0], mid + lean * 0.5 - side * 0.3]];
    let mut t = 0.0;
    for gap in &gaps[..bends] {
        t += gap / whole;
        points.push([ends[0] + (ends[1] - ends[0]) * t, mid + side * (0.45 + rng.f() * 0.95) + lean * (0.5 - t)]);
        if rng.f() < 0.78 {
            side = -side;
        }
    }
    points.push([ends[1], mid + side * (0.2 + rng.f() * 0.6) - lean * 0.5]);
    points
}

/// Whether `words` are marks or blanks, with no letter, figure or picture among them: "," or "?!".
pub fn only_marks(words: &str) -> bool {
    let picture = |c: char| matches!(c as u32, 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0xFE0F | 0x1F000..=0x1FAFF);
    !words.chars().any(|c| c.is_alphanumeric() || picture(c))
}

fn pencil_seed(words: &str) -> i64 {
    riso::str_seed(words, 7).rem_euclid(1009)
}

/// The line through words that go, in an editor's blue pencil (`pencil_path`): thin, and pressed
/// harder here than there. Put it where the words start, on the line their letters stand on.
/// `shown`: how much of it is drawn yet, from the left.
pub fn pencil_line(words: &str, w: f32, size: f32, shown: f32, scale: f32) -> Div {
    const PAD: f32 = 4.0;
    let (pw, ph) = ((w + 2.0 * PAD).ceil(), (size * 1.5).ceil());
    let base = (size * 1.1).ceil();
    let seed = pencil_seed(words);
    let plate = Plate { w: pw, h: ph, scale };
    // Two words can share a seed, and be crossed out through other middles.
    let kind = pencil_path(words, w, size)[0][1];
    let img = riso::cached(format!("pencil-{seed}-{w:.1}-{size}-{kind:.2}"), &plate, || {
        let points: Vec<[f32; 2]> = pencil_path(words, w, size).iter().map(|p| [p[0] + PAD, p[1] + base]).collect();
        let mut rng = riso::Rng::new(seed + 1);
        let mut mask = plate.mask();
        let mut at_ = points[0];
        let mut press = 0.5 + rng.f() * 0.3;
        for i in 0..points.len() - 1 {
            // Catmull-Rom, in short strokes, each with its own weight.
            let p = |k: isize| points[(i as isize + k).clamp(0, points.len() as isize - 1) as usize];
            let (a, b, c, d) = (p(-1), p(0), p(1), p(2));
            let n = (((c[0] - b[0]).hypot(c[1] - b[1])) / 1.6).ceil().max(2.0) as usize;
            for k in 1..=n {
                let t = k as f32 / n as f32;
                let on = |j: usize| 0.5 * (2.0 * b[j] + (c[j] - a[j]) * t + (2.0 * a[j] - 5.0 * b[j] + 4.0 * c[j] - d[j]) * t * t + (3.0 * b[j] - a[j] - 3.0 * c[j] + d[j]) * t * t * t);
                let to = [on(0), on(1)];
                press = (press + (rng.f() - 0.5) * 0.22).clamp(0.35, 1.0);
                let mut dab = Pen::new();
                dab.m(at_[0], at_[1]);
                dab.l(to[0], to[1]);
                let width = size * (0.062 + 0.034 * press);
                if let Some(path) = dab.skia().and_then(|s| s.stroke(&tiny_skia::Stroke { width, line_cap: tiny_skia::LineCap::Round, ..Default::default() }, scale)) {
                    mask.fill_path(&path, tiny_skia::FillRule::Winding, true, plate.transform());
                }
                at_ = to;
            }
        }
        riso::print_with(&plate, ink::PENCIL, seed + 5, 0.6, 0.6, &mask, 0.92, |c| c)
    });
    let line = printed(pw, ph, &img);
    let line = if shown >= 1.0 { line } else { sized((pw * shown).max(0.5), ph).overflow_hidden().child(at(line, 0.0, 0.0)).into_any_element() };
    sized(w, 0.0).child(at(line, -PAD, -base))
}

/// `MarkerSwipe` as straight RGBA: the pink marker under a brush word, a rough paintbrush swipe
/// with frayed bristles and dry-brush streaks printed through the screen and multiplied onto the
/// paper. `h` is the stroke's height; its box is 2 taller, turned `degrees` about its middle,
/// with `pad` points above and below for the turn.
pub fn marker_rgba(w: f32, h: f32, seed: i64, degrees: f32, scale: f32) -> (Plate, f32, Vec<u8>) {
    let bh = h + 2.0;
    let pad = marker_pad(w, degrees);
    let plate = Plate { w, h: bh + 2.0 * pad, scale };
    let mask = marker_mask(&plate, w, bh, pad, seed, degrees);
    let (grid, specks) = riso::ink_screen(ink::PINK);
    let rgba = riso::print_with(&plate, ink::PINK, seed + 20, grid, specks, &mask, 1.0, |c| riso::multiply(c, ink::PAPER));
    (plate, pad, rgba)
}

/// `MarkerSwipe` placed: the pink marker `w` wide, its stroke `h` tall, turned `degrees`; returns
/// it and the room it keeps above and below for the turn.
pub fn marker_swipe(w: f32, h: f32, seed: i64, degrees: f32, scale: f32) -> (Div, f32) {
    let pad = marker_pad(w, degrees);
    let plate = Plate { w, h: h + 2.0 + 2.0 * pad, scale };
    let img = riso::cached(format!("marker-{seed}-{h}-{w}-{degrees}"), &plate, || marker_rgba(w, h, seed, degrees, scale).2);
    (sized(w, plate.h).child(printed(w, plate.h, &img)), pad)
}

/// The drop under a key or button: `DS.drop(alpha)`.
pub fn drop(alpha: f32) -> Rgba {
    Rgba { a: alpha, ..col((8, 6, 5)) }
}

// MARK: - Keycaps

/// `Keycap.split`: one cap per key, like a real keyboard.
pub fn split_keys(combo: &str) -> Vec<String> {
    // Windows writes "Ctrl+C" (`panel_keys::chip`): one cap per word; trailing "++" is the `+` key.
    if combo.len() > 1 && combo.contains('+') && !combo.contains(['⌘', '⌥', '⌃', '⇧']) {
        let mut out = Vec::new();
        let mut rest = combo;
        while let Some(idx) = rest.find('+') {
            let head = &rest[..idx];
            let tail = &rest[idx + 1..];
            if !head.is_empty() {
                out.push(head.to_string());
            }
            if tail == "+" {
                out.push("+".to_string());
                return out;
            }
            rest = tail;
        }
        if !rest.is_empty() {
            out.push(rest.to_string());
        }
        return out;
    }
    let mut caps = Vec::new();
    let mut rest = String::new();
    for c in combo.chars() {
        if "⌘⌥⌃⇧".contains(c) && rest.is_empty() { caps.push(c.to_string()) } else { rest.push(c) }
    }
    if !rest.is_empty() {
        caps.push(rest);
    }
    caps
}

/// `Keycap` (chip): one key in a line of words, 19 pt tall (`keycap::chip`).
pub fn keycap(key: &str, scale: f32) -> Div {
    crate::keycap::chip(key, crate::keycap::Face::Rest, scale)
}

pub fn keycaps_w(combo: &str) -> f32 {
    let caps = split_keys(combo);
    if caps.is_empty() {
        return 0.0;
    }
    caps.iter().map(|k| crate::keycap::chip_size(k).0).sum::<f32>() + 3.0 * (caps.len() - 1) as f32
}

/// `KeyHint`: keycaps and what they do, in small caps.
pub fn key_hint(key: &str, label: &str, scale: f32) -> Div {
    key_hint_in(key, label, hue::I10, scale)
}

/// The same with its words in `c`: a hint that can be clicked darkens under the pointer.
pub fn key_hint_in(key: &str, label: &str, c: Rgb8, scale: f32) -> Div {
    let caps = split_keys(key).into_iter().fold(div().flex().flex_row().gap(z(3.0)), |r, k| r.child(keycap(&k, scale)));
    div().flex().flex_row().flex_none().gap(z(6.0)).items_center().py(z(4.0))
        .child(caps)
        .child(t(label.to_uppercase(), caption().tracked(0.4), c))
}

pub fn key_hint_w(key: &str, label: &str) -> f32 {
    keycaps_w(key) + 6.0 + mono_w(label, 11.0, 0.4)
}

// MARK: - Buttons

/// `TactileButton`'s keys: chip `Keycap`s at rest, one per key, 3 apart, the same key as
/// every hint beside the button.
pub fn button_chips(combo: &str, scale: f32) -> (Div, f32) {
    let mut r = div().flex().flex_row().gap(z(3.0)).items_center();
    let mut w = 0.0;
    for (i, k) in split_keys(combo).iter().enumerate() {
        r = r.child(crate::keycap::chip(k, crate::keycap::Face::Rest, scale));
        w += crate::keycap::chip_size(k).0 + if i > 0 { 3.0 } else { 0.0 };
    }
    (r, w)
}

/// Mask for `BrushSlab`: its shape, with the dry streaks and pits cut out.
pub fn slab_mask(plate: &Plate, seed: i64, dry: f32) -> tiny_skia::Mask {
    let (w, h) = (plate.w, plate.h);
    let shape = plate.fill(&pen::slab(seed, w, h).skia().unwrap());
    if dry <= 0.0 {
        return shape;
    }
    let mut pm = riso::opaque(plate, 20.0);
    let mut rng = riso::Rng::new(seed.wrapping_mul(29).wrapping_add(3));
    let cut = |pm: &mut tiny_skia::Pixmap, path: &tiny_skia::Path, alpha: f32, width: Option<f32>| {
        let mut paint = tiny_skia::Paint::default();
        paint.set_color(tiny_skia::Color::from_rgba(0.0, 0.0, 0.0, alpha.clamp(0.0, 1.0)).unwrap());
        paint.blend_mode = tiny_skia::BlendMode::DestinationOut;
        paint.anti_alias = true;
        match width {
            Some(width) => {
                let st = tiny_skia::Stroke { width, line_cap: tiny_skia::LineCap::Round, ..Default::default() };
                pm.stroke_path(path, &paint, &st, plate.transform(), None);
            }
            None => pm.fill_path(path, &paint, tiny_skia::FillRule::Winding, plate.transform(), None),
        }
    };
    let reach = w.min(130.0);
    for k in 0..(16.0 * dry) as i32 {
        let from_left = k % 5 == 4;
        let edge = rng.f() < 0.8;
        let y = if edge {
            if rng.f() < 0.5 { h * (0.05 + rng.f() * 0.15) } else { h * (0.8 + rng.f() * 0.15) }
        } else {
            h * (0.25 + rng.f() * 0.5)
        };
        let len = reach * (0.08 + rng.f() * 0.3);
        let start = if from_left { 4.0 + rng.f() * 30.0 } else { w + 4.0 - len - rng.f() * reach * 0.45 };
        let mut p = Pen::new();
        p.m(start.max(0.0), y);
        p.l((w + 4.0).min(start + len), y + (rng.f() - 0.5) * 1.2);
        let open = edge && rng.f() < 0.3 * dry.min(1.6);
        let alpha = if open { 0.9 } else if edge { 0.2 + rng.f() * 0.3 * dry } else { 0.1 + rng.f() * 0.12 };
        let width = (if open { 0.9 } else { 0.5 + rng.f() * 0.5 }) * if dry > 1.0 { 1.3 } else { 1.0 };
        if let Some(path) = p.skia() {
            cut(&mut pm, &path, alpha, Some(width));
        }
    }
    for k in 0..(22.0 * dry) as i32 {
        let along = rng.f() * 60.0;
        let x = if k % 3 == 0 { 4.0 + along * 0.6 } else { w - 4.0 - along };
        let cy = if rng.f() < 0.5 { h * rng.f() * 0.25 } else { h * (0.75 + rng.f() * 0.25) };
        let r = 0.3 + rng.f() * 0.6;
        let alpha = 0.4 + rng.f() * 0.5;
        if let Some(path) = tiny_skia::PathBuilder::from_circle(x, cy, r) {
            cut(&mut pm, &path, alpha, None);
        }
    }
    riso::intersect(&shape, &riso::alpha_mask(&pm))
}

/// The primary button's one brush (`TactileButton.Face.brush`): every primary is this stroke.
pub const BRUSH: i64 = 4242;

/// `InkDots`: three pen dots darkening in turn, in place of a spinner: `0.25 + 0.75 × wave`,
/// the wave `sin(5t − 0.9 i)`. Drawn at one moment (`t` seconds); the live panel animates it.
/// Each dot shape is baked once into `riso::PRINTS` and faded via GPU opacity so waiting frames
/// emit zero vector paths.
pub fn ink_dots_at(c: Rgb8, dot: f32, time: f32) -> Div {
    let scale = crate::interact::get().map_or(2.0, |l| l.scale);
    let pad = 2.0f32;
    let plate = Plate { w: dot + 2.0 * pad, h: dot + 2.0 * pad, scale };
    let mut r = div().flex().flex_row().flex_none().gap(z(dot * 0.8)).items_center();
    for i in 0..3 {
        let wave = 0.5 + 0.5 * (5.0 * time - 0.9 * i as f32).sin();
        let a = 0.25 + 0.75 * wave;
        let img = riso::cached_bgra(format!("ink-dot-{i}-{dot}-{c:?}"), &plate, || {
            fill_plate_bgra(&plate, &pen::hand_ellipse(30 + i, 0.6, dot, dot).translated(pad, pad), col(c))
        });
        r = r.child(sized(dot, dot).opacity(a).child(at(printed(plate.w, plate.h, &img), -pad, -pad)));
    }
    r
}

pub fn ink_dots(c: Rgb8, dot: f32) -> Div {
    let time = crate::interact::get()
        .filter(|l| l.view.is_some() && !l.reduce_motion && !crate::app::with_settings(|s| s.light_mode_active()))
        .map_or(0.0, |l| l.pulse_elapsed());
    ink_dots_at(c, dot, time)
}

// MARK: - Tone tabs

/// One tone tab: the chosen one in brush, another in mono, darkening from i10 to i12 as the
/// pointer comes onto it (`hover`, 0 → 1).
#[cfg(feature = "tooling")]
pub fn tone_tab(label: &str, chosen: bool, hover: f32) -> Div {
    tone_tab_blend(label, if chosen { 1.0 } else { 0.0 }, hover)
}

/// One tone tab at blend `chosen` (0 = mono, 1 = Caveat Brush): cross-fades between faces while
/// switching tones, matching SwiftUI's `ToneTabs` transition, and renders only the resting face
/// once settled.
pub fn tone_tab_blend(label: &str, chosen: f32, hover: f32) -> Div {
    tone_tab_blend_at(label, chosen, hover, Side::Left)
}

/// Which side of its tab a label stands at. A tab is as wide as the wider of its two faces, so the
/// narrower one leaves room beside it: at the page's right edge that room goes on the left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// How far into its tab a face `face_w` wide starts.
fn from_left(label: &str, face_w: f32, side: Side) -> f32 {
    if side == Side::Right { tab_w(label) - face_w } else { 0.0 }
}

pub fn tone_tab_blend_at(label: &str, chosen: f32, hover: f32, side: Side) -> Div {
    let tab_h = tab_height();
    let tab = sized(tab_w(label), tab_h);
    let (brush_x, mono_x) = (from_left(label, brush_w(label, 23.0), side), from_left(label, tab_mono_w(label), side));
    let c = chosen.clamp(0.0, 1.0);
    let ink_ = if hover > 0.0 { crate::interact::mix(hue::I10, hue::I12, hover) } else { hue::I10 };
    if c >= 0.996 {
        tab.child(at(t(label, brush(23.0), hue::I12), brush_x, tab_h - line_box(23.0, BRUSH_LINE)))
    } else if c <= 0.004 {
        tab.child(at(t(label, body().tracked(-0.12), ink_), mono_x, tab_h - 4.0 - line_box(12.5, MONO_LINE)))
    } else {
        tab.child(at(t(label, body().tracked(-0.12), ink_).opacity(1.0 - c), mono_x, tab_h - 4.0 - line_box(12.5, MONO_LINE)))
            .child(at(t(label, brush(23.0), hue::I12).opacity(c), brush_x, tab_h - line_box(23.0, BRUSH_LINE)))
    }
}

/// A tone tab's size: as wide as both its faces, as tall as the taller.
pub fn tone_tab_size(label: &str) -> (f32, f32) {
    (tab_w(label), tab_height())
}

fn tab_height() -> f32 {
    line_box(23.0, BRUSH_LINE).max(line_box(12.5, MONO_LINE) + 4.0)
}

fn tab_w(label: &str) -> f32 {
    brush_w(label, 23.0).max(tab_mono_w(label))
}

fn tab_mono_w(label: &str) -> f32 {
    if label.is_ascii() { mono_w(label, 12.5, -0.12) } else { measured_w(body(), label) }
}

/// Where the marker sits under tone `i` in the row (with `gap` between tabs): (x, y, width, height, picture).
pub fn tone_marker_gap(labels: &[&str], i: usize, gap: f32, side: Side, scale: f32) -> (f32, f32, f32, f32, Img) {
    let i = i.min(labels.len().saturating_sub(1));
    let label = labels.get(i).copied().unwrap_or("Fix");
    let bw = brush_w(label, 23.0);
    let mut x: f32 = labels[..i].iter().map(|l| tab_w(l) + gap).sum();
    x += from_left(label, bw, side);
    // It runs a little past the word at both ends, but not past the page's right edge.
    let past = if side == Side::Right && i + 1 == labels.len() { 0.0 } else { 5.0 };
    let (w, h, seed, degrees) = ((bw + 4.0 + past).max(16.0), 6.5, i as i64 + 3, -1.1);
    let pad = marker_pad(w, degrees);
    let plate = Plate { w, h: h + 2.0 + 2.0 * pad, scale };
    let img = riso::cached(format!("marker-{seed}-{h}-{w}-{degrees}"), &plate, || marker_rgba(w, h, seed, degrees, scale).2);
    (x - 4.0, tab_height() - 8.0 + 0.75 - pad, w, plate.h, img)
}

/// The pink brushstroke under the chosen tab, animated via `Live`: the old mark lifts/fades out
/// quickly (`105 ms`) while a fresh loaded-to-dry brushstroke paints itself across the new tab
/// in the travel direction (`210 ms`, `DS.Motion` ease-out) using a pure GPU `overflow_hidden`
/// clip over the cached brush image (zero per-frame CPU rasterization). Under Reduce Motion it
/// cross-fades in place (`150 ms`) with no wipe travel.
pub fn tone_marker_live_gap(l: &crate::interact::Live, id: &str, labels: &[&str], selected: usize, gap: f32, side: Side, scale: f32) -> AnyElement {
    const BRUSH_IN: f32 = 0.21;
    const BRUSH_OUT: f32 = 0.105;
    const REDUCE_FADE: f32 = 0.15;
    let (tx, ty, tw, th, to_img) = tone_marker_gap(labels, selected, gap, side, scale);
    if l.view.is_none() {
        return div().absolute().top(z(ty)).left(z(tx)).w(z(tw)).h(z(th)).child(printed_fill(&to_img)).into_any_element();
    }
    if l.reduce_motion {
        let (from, to, elapsed) = l.flight_elapsed(id, selected, REDUCE_FADE);
        if from != to && elapsed < REDUCE_FADE {
            let a = ds_curve((elapsed / REDUCE_FADE).clamp(0.0, 1.0));
            let (fx, fy, fw, fh, from_img) = tone_marker_gap(labels, from, gap, side, scale);
            return div().absolute().top_0().left_0().size_full()
                .child(div().absolute().top(z(fy)).left(z(fx)).w(z(fw)).h(z(fh)).opacity(1.0 - a).child(printed_fill(&from_img)))
                .child(div().absolute().top(z(ty)).left(z(tx)).w(z(tw)).h(z(th)).opacity(a).child(printed_fill(&to_img)))
                .into_any_element();
        }
        return div().absolute().top(z(ty)).left(z(tx)).w(z(tw)).h(z(th)).child(printed_fill(&to_img)).into_any_element();
    }
    let (from, to, elapsed) = l.flight_elapsed(id, selected, BRUSH_IN);
    if from != to && elapsed < BRUSH_IN {
        let out_k = ds_curve((elapsed / BRUSH_OUT).clamp(0.0, 1.0));
        let in_k = ds_curve((elapsed / BRUSH_IN).clamp(0.0, 1.0));
        let forward = to >= from;
        let reveal = (0.06 + 0.94 * in_k).clamp(0.06, 1.0);
        let clip_w = tw * reveal;
        let (clip_x, img_x) = if forward { (tx, 0.0) } else { (tx + tw - clip_w, -(tw - clip_w)) };
        let mut layer = div().absolute().top_0().left_0().size_full();
        if out_k < 0.996 {
            let (fx, fy, fw, fh, from_img) = tone_marker_gap(labels, from, gap, side, scale);
            layer = layer.child(
                div().absolute().top(z(fy)).left(z(fx)).w(z(fw)).h(z(fh))
                    .opacity(1.0 - out_k)
                    .child(printed_fill(&from_img)),
            );
        }
        let paint_in = div().absolute().top(z(ty)).left(z(clip_x)).w(z(clip_w)).h(z(th)).overflow_hidden()
            .child(div().absolute().top_0().left(z(img_x)).w(z(tw)).h(z(th)).child(printed_fill(&to_img)));
        return layer.child(paint_in).into_any_element();
    }
    div().absolute().top(z(ty)).left(z(tx)).w(z(tw)).h(z(th)).child(printed_fill(&to_img)).into_any_element()
}

/// `IRIS_SLOW=n` plays the app's motion n times slower, to look at it frame by frame.
pub fn slow() -> f32 {
    static SLOW: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *SLOW.get_or_init(|| std::env::var("IRIS_SLOW").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0))
}

/// SwiftUI's `.spring(duration:bounce:)`: where it is `t` seconds in, from 0 to 1.
pub fn swift_spring(t: f32, duration: f32, bounce: f32) -> f32 {
    if t <= 0.0 {
        return 0.0;
    }
    let omega = std::f32::consts::TAU / duration;
    let zeta: f32 = 1.0 - bounce;
    let wd = omega * (1.0 - zeta * zeta).max(1e-6).sqrt();
    1.0 - (-zeta * omega * t).exp() * ((wd * t).cos() + zeta * omega / wd * (wd * t).sin())
}

/// `DS.Motion`'s curve, `.timingCurve(0.23, 1, 0.32, 1)`: `x` of the way through, how far.
pub fn ds_curve(x: f32) -> f32 {
    timing_curve(x, [0.23, 1.0, 0.32, 1.0])
}

/// SwiftUI's `.timingCurve(x1, y1, x2, y2)` (CSS's `cubic-bezier`): `x` of the way through, how far.
pub fn timing_curve(x: f32, [x1, y1, x2, y2]: [f32; 4]) -> f32 {
    let x = x.clamp(0.0, 1.0);
    let bez = |t: f32, a: f32, b: f32| 3.0 * (1.0 - t) * (1.0 - t) * t * a + 3.0 * (1.0 - t) * t * t * b + t * t * t;
    // Solve the curve's x for t by bisection, then read y.
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if bez(mid, x1, x2) < x { lo = mid } else { hi = mid }
    }
    bez((lo + hi) / 2.0, y1, y2)
}

// MARK: - Notes (set a degree or two off straight, so printed whole)

/// A word in a face, filled into a sheet at (`x`, `base`).
pub fn word_into(sheet: &mut Sheet, ts: Ts, s: &str, x: f32, base: f32, c: Rgb8) {
    if let Some(p) = raster::text_path(ts.bytes, ts.size, s, x, base, ts.tracking) {
        sheet.fill(&p, c, 1.0);
    }
}

/// A picture `w`×`h` points, with `pad` room all round, turned `degrees` about its middle and
/// drawn by `draw` (in the unpadded box's points). Placed so the box sits where it would unturned.
pub fn turned(key: String, w: f32, h: f32, pad: f32, degrees: f32, scale: f32, draw: impl FnOnce(&mut Sheet)) -> Div {
    let plate = Plate { w: w + 2.0 * pad, h: h + 2.0 * pad, scale };
    let img = riso::cached_bgra(key, &plate, || {
        let mut sheet = Sheet::new(Plate { w: plate.w, h: plate.h, scale }, degrees, plate.w / 2.0, plate.h / 2.0);
        sheet.turn = sheet.turn.pre_translate(pad, pad);
        draw(&mut sheet);
        sheet.into_bgra()
    });
    sized(w, h).child(at(printed(plate.w, plate.h, &img), -pad, -pad))
}

/// Truncates `s` on grapheme boundaries so `brush_w(out, size) <= max_w`.
fn cut_brush(s: &str, size: f32, max_w: f32) -> (String, bool) {
    if brush_w(s, size) <= max_w {
        return (s.to_string(), false);
    }
    let graphemes: Vec<&str> = s.graphemes(true).collect();
    let mut best = String::from("…");
    for n in 1..=graphemes.len() {
        let prefix: String = graphemes[..n].concat();
        let cand = format!("{}…", prefix.trim_end_matches(|c: char| c.is_whitespace() || matches!(c, '.' | ',' | ';' | ':')));
        if brush_w(&cand, size) <= max_w {
            best = cand;
        } else {
            break;
        }
    }
    (best, true)
}

/// `s` in brush at `size`, no wider than `max_w`: a longer one loses its middle, so how it starts
/// and how it ends can both still be told.
pub fn brush_middle(s: &str, size: f32, max_w: f32) -> String {
    if brush_w(s, size) <= max_w {
        return s.to_string();
    }
    let g: Vec<&str> = s.graphemes(true).collect();
    (2..g.len()).rev()
        .map(|keep| format!("{}…{}", g[..keep.div_ceil(2)].concat(), g[g.len() - keep / 2..].concat()))
        .find(|cut| brush_w(cut, size) <= max_w)
        .unwrap_or_else(|| "…".into())
}

/// How wide `done_note` is.
pub fn done_note_w(word: &str, size: f32) -> f32 {
    size * 0.72 + 6.0 + brush_w(word, size)
}

/// `DoneNote`: a pink pen tick and Iris's word in brush, a little off straight (`note_lean`).
pub fn done_note(word: &str, size: f32, scale: f32) -> (Div, f32) {
    let (tw, th) = (size * 0.72, size * 0.58);
    let ww = brush_w(word, size);
    let lh = line_box(size, BRUSH_LINE);
    let base = lh / 2.0 + brush_foot(size);
    let w = tw + 6.0 + ww;
    let word_s = word.to_string();
    if raster::has_all_glyphs(CAVEAT, word) {
        let (lead, _) = brush_box(word, size);
        let e = turned(format!("done-{word}-{size}"), w, lh, 8.0, note_lean(w), scale, move |s| {
            s.stroke(&pen::hand_tick(tw, th).translated(0.0, base - th).skia().unwrap(), 2.0, ink::PINK_TEXT);
            word_into(s, brush(size), &word_s, tw + 6.0 + lead, base, ink::PINK_TEXT);
        });
        (e, w)
    } else {
        let tick = turned(format!("done-tick-{size}"), tw, lh, 6.0, -2.0, scale, move |s| {
            s.stroke(&pen::hand_tick(tw, th).translated(0.0, base - th).skia().unwrap(), 2.0, ink::PINK_TEXT);
        });
        let e = sized(w, lh)
            .child(at(tick, 0.0, 0.0))
            .child(at(t(word_s, brush(size), ink::PINK_TEXT), tw + 6.0, -brush_raise(size)));
        (e, w)
    }
}

/// `done_note` bounded to `max_w`: steps down brush size gently before truncating on a grapheme
/// boundary, returning `(element, width, was_truncated)`.
pub fn done_note_fit(word: &str, size: f32, max_w: f32, scale: f32) -> (Div, f32, bool) {
    let fits = |sz: f32| done_note_w(word, sz) <= max_w;
    if fits(size) {
        let (e, w) = done_note(word, size, scale);
        return (e, w, false);
    }
    let small = (size - 2.5).max(16.0);
    if fits(small) {
        let (e, w) = done_note(word, small, scale);
        return (e, w, false);
    }
    let text_max = (max_w - small * 0.72 - 6.0).max(24.0);
    let (shown, cut_) = cut_brush(word, small, text_max);
    let (e, w) = done_note(&shown, small, scale);
    (e, w, cut_)
}

const LOOKS_GOOD: f32 = 26.0;

/// How wide `looks_good` is: its tick, a gap and the word.
pub fn looks_good_w() -> f32 {
    19.0 + 7.0 + brush_w("looks good", LOOKS_GOOD)
}

/// "looks good": a green pen tick, the one green in Iris, and the brush word over the marker.
pub fn looks_good(scale: f32) -> (Div, f32) {
    let size = LOOKS_GOOD;
    let ww = brush_w("looks good", size);
    let (lead, _) = brush_box("looks good", size);
    let lh = line_box(size, BRUSH_LINE);
    let base = lh / 2.0 + brush_foot(size);
    let w = looks_good_w();
    let e = turned(format!("looks-good-{scale}"), w, lh, 10.0, note_lean(w), scale, move |s| {
        s.stroke(&pen::hand_tick(19.0, 15.0).translated(0.0, base - 15.0).skia().unwrap(), 2.4, hue::GREEN);
        let (mp, pad, rgba) = marker_rgba(ww + 8.0, 7.0, 8, -1.2, scale);
        s.picture(&rgba, mp.w, mp.h, 26.0 - 4.0, base - 4.0 - pad);
        word_into(s, brush(size), "looks good", 26.0 + lead, base, hue::I12);
    });
    (e, w)
}

/// The red pen's note in brush.
fn red_note(note: &str, size: f32, scale: f32) -> (Div, f32) {
    brush_note(note, size, hue::RED_TEXT, scale)
}

/// Words in brush, a little off straight (`note_lean`).
pub fn brush_note(note: &str, size: f32, ink: Rgb8, scale: f32) -> (Div, f32) {
    let w = brush_w(note, size);
    let lh = line_box(size, BRUSH_LINE);
    let base = lh / 2.0 + brush_foot(size);
    let n = note.to_string();
    if raster::has_all_glyphs(CAVEAT, note) {
        let (lead, _) = brush_box(note, size);
        let e = turned(format!("note-{note}-{size}-{ink:?}"), w, lh, 12.0, note_lean(w), scale, move |s| {
            word_into(s, brush(size), &n, lead, base, ink);
        });
        (e, w)
    } else {
        (sized(w, lh).child(at(t(n, brush(size), ink), 0.0, -brush_raise(size))), w)
    }
}

/// A failed check at the panel's bottom left, on one line within `max_w`: 24 pt when it fits,
/// then 21, then 19.5, and past that cut with "…" (the `bool`), so the panel can show the whole
/// note on hover. VoiceOver always hears the whole note.
pub fn problem_note_fit(note: &str, max_w: f32, scale: f32) -> (Div, f32, bool) {
    let text_max = (max_w - 32.0).max(0.0);
    let qh = line_box(20.0, BRUSH_LINE);
    let qw = brush_w("?", 20.0);
    let mark = sized(24.0, 24.0)
        .child(at(t("?", brush(20.0).line(qh), hue::RED_TEXT), (24.0 - qw) / 2.0, (24.0 - qh) / 2.0))
        .child(at(crate::toast::brush_ring(ink::RED, 9, 24.0, 24.0, 1.0, scale), 0.0, 0.0));

    let size = [24.0f32, 21.0, 19.5].into_iter().find(|s| brush_w(note, *s) <= text_max).unwrap_or(19.5);
    let (shown, was_cut) = cut_brush(note, size, text_max);
    let (words, ww) = red_note(&shown, size, scale);
    let lh = line_box(size, BRUSH_LINE);
    let h = lh.max(24.0);
    let w = 24.0 + 8.0 + ww;
    (sized(w, h).child(at(mark, 0.0, (h - 24.0) / 2.0)).child(at(words, 32.0, (h - lh) / 2.0)), w, was_cut)
}

/// The least room `problem_note_fit` needs to show `note` whole: the mark, then the words at
/// their smallest size.
pub fn problem_note_w(note: &str) -> f32 {
    24.0 + 8.0 + brush_w(note, 19.5)
}

/// `Badge(tone: .warn)`: a tinted label with a pen outline (being phased out in Swift; drawn
/// as Swift draws it). `w` is the width it was given. The words have the paper up to the outline to
/// run into: they're drawn a little bigger than their room at some sizes the panel opens through
/// (`drawn_size`).
pub fn badge(words: &str, w: f32) -> Div {
    let w = w.max(24.0);
    let seed = riso::str_seed(words, 13);
    let h = 20.0;
    sized(w, h)
        .child(at(hand_fill(seed + 3, 0.35, w, h, col(hue::WARN_TINT)), 0.0, 0.0))
        .child(at(hand_outline(seed, 0.4, 2.0, w, h, over(hue::WARN_TEXT, 0.45, hue::WARN_TINT), 1.0), 0.0, 0.0))
        .child(at(div().w(z((w - 10.0).max(0.0))).h(z(h)).overflow_hidden().flex().items_center().child(t(words, caption(), hue::WARN_TEXT)), 8.0, 0.0))
}

pub fn badge_w(words: &str) -> f32 {
    16.0 + measured_w(caption(), words)
}

// MARK: - Tape

/// `TapeLabel` with an explicit `icon_key` (e.g. `bundle_id`) so two apps that truncate to the
/// same display prefix never share each other's cached icon, and GPUI text fallback for scripts
/// (`CJK`, Arabic, emoji, Vietnamese) outside `IrisMono-430.ttf`.
#[allow(dead_code)]
pub fn tape_label_keyed(name: &str, icon_key: &str, icon: Option<&(Vec<u8>, u32)>, faded_icon: bool, text_w: f32, scale: f32) -> Div {
    let has_icon = icon.is_some();
    let cache_tag = if faded_icon { "true" } else { "false" };
    tape_label_lazy_tagged(name, icon_key, cache_tag, has_icon, move || (icon.cloned().expect("checked"), faded_icon), text_w, scale)
}

/// Same as `tape_label_keyed`, computing the icon pixels and fade flag lazily only on a
/// `riso::PRINTS` cache miss so hot panel frames never look up or clone app icon buffers.
pub fn tape_label_lazy(
    name: &str,
    icon_key: &str,
    has_icon: bool,
    make_icon: impl FnOnce() -> ((Vec<u8>, u32), bool),
    text_w: f32,
    scale: f32,
) -> Div {
    tape_label_lazy_tagged(name, icon_key, "auto", has_icon, make_icon, text_w, scale)
}

fn tape_label_lazy_tagged(
    name: &str,
    icon_key: &str,
    cache_tag: &str,
    has_icon: bool,
    make_icon: impl FnOnce() -> ((Vec<u8>, u32), bool),
    text_w: f32,
    scale: f32,
) -> Div {
    let pad_x = 10.5 * 0.62 + 4.0;
    let pad_y = 10.5 * 0.26;
    let text_w = text_w.max(4.0);
    let tw = text_w + 2.0 * pad_x;
    let th = line_box(10.5, MONO_LINE) + 2.0 * pad_y;
    let lead = if has_icon { 16.0 } else { 0.0 };
    let name_s = name.to_string();
    let strip = if raster::has_all_glyphs(MONO_430, name) {
        turned(format!("tape-{name}-{tw}"), tw, th, 4.0, -1.5, scale, move |s| {
            s.fill(&pen::tape(tw, th).skia().unwrap(), riso::multiply(hue::TAPE, ink::PAPER), 1.0);
            let ts = martian(10.5, 430);
            word_into(s, ts, &name_s, pad_x, pad_y + (th - 2.0 * pad_y - ts.size * 1.2) / 2.0 + ts.size, hue::I12);
        })
    } else {
        let blank = turned(format!("tape-blank-{tw}"), tw, th, 4.0, -1.5, scale, move |s| {
            s.fill(&pen::tape(tw, th).skia().unwrap(), riso::multiply(hue::TAPE, ink::PAPER), 1.0);
        });
        // Up to the tape's torn end, for the sizes its letters are drawn a little too big at.
        let label = div()
            .w(z(text_w + pad_x - 2.0))
            .h(z(th))
            .overflow_hidden()
            .flex()
            .items_center()
            .child(styled(martian(10.5, 430), hue::I12).child(name_s));
        sized(tw, th)
            .child(at(blank, 0.0, 0.0))
            .child(at(label, pad_x, 0.0))
    };
    let mut e = sized(lead + tw, th).child(at(strip, lead, 0.0));
    if has_icon {
        let icon_pic = turned(format!("icon-{}-{cache_tag}", riso::str_seed(icon_key, 3)), 22.0, 22.0, 4.0, -9.0, scale, move |s| {
            let ((mut px_, n), faded_icon) = make_icon();
            if faded_icon {
                for a in px_.iter_mut().skip(3).step_by(4) {
                    *a = (*a as f32 * 0.45).round() as u8;
                }
            }
            // The icon arrives at `n` pixels square; laid at 22 points.
            s.picture(&scale_to(&px_, n, (22.0 * s.plate.scale).round() as u32), 22.0, 22.0, 0.0, 0.0);
        });
        e = e.child(at(icon_pic, 0.0, (th - 22.0) / 2.0 - 5.0));
    }
    e
}

/// RGBA `n`×`n` scaled to `m`×`m` (bilinear).
fn scale_to(rgba: &[u8], n: u32, m: u32) -> Vec<u8> {
    let img = image::RgbaImage::from_raw(n, n, rgba.to_vec()).unwrap();
    image::imageops::resize(&img, m, m, image::imageops::FilterType::Triangle).into_raw()
}

/// A small warm-paper tooltip showing full text for a truncated label on hover.
pub fn tooltip_view(text: impl Into<String>, cx: &mut gpui::App) -> gpui::AnyView {
    tooltip_below(text, 0.0, cx)
}

/// `tooltip_view`, `drop` points under the pointer: for words, which it would otherwise cover.
pub fn tooltip_below(text: impl Into<String>, drop: f32, cx: &mut gpui::App) -> gpui::AnyView {
    struct PaperTooltip(String, f32);
    impl gpui::Render for PaperTooltip {
        fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div().pt(px(self.1)).child(div()
                .max_w(px(380.0))
                .px(px(8.0))
                .py(px(5.0))
                .rounded(px(4.0))
                .bg(col(ink::PAPER))
                .border_1()
                .border_color(over(hue::I12, 0.35, ink::PAPER))
                .font_family(caption().family)
                .text_size(px(11.0))
                .line_height(px(15.0))
                .text_color(col(hue::I12))
                .child(self.0.clone()))
        }
    }
    let text = text.into();
    cx.new(|_| PaperTooltip(text, drop)).into()
}

pub fn tape_w(text_w: f32, icon: bool) -> f32 {
    text_w + 2.0 * (10.5 * 0.62 + 4.0) + if icon { 16.0 } else { 0.0 }
}

/// Layout for a left-to-right `GhostTicker`: `(cycle, travelled, copies)`.
/// Returns a seamless tile cycle (`word_w + size * 0.55`), left-to-right travel in `[0, cycle)`
/// at 26 pt/s, and enough copies so tiles placed at `travelled - cycle + k * cycle` span `0..w`
/// with no gap for any word length or band width.
pub fn ticker_layout(w: f32, word_w: f32, size: f32, elapsed_secs: f64) -> (f32, f32, usize) {
    let gap = size * 0.55;
    let cycle = (word_w + gap).max(1.0);
    let period = (cycle / 26.0) as f64;
    let travelled = (elapsed_secs.rem_euclid(period) * 26.0) as f32;
    let copies = ((w + 4.0) / cycle).ceil().max(1.0) as usize + 1;
    (cycle, travelled, copies)
}

// MARK: - Layout, paragraphs, Martian Mono, sections, tables, ribbons & scrollbars

/// `DS.Ink.i2`: the empty states' wash.
pub const I2: Rgb8 = (0xF0, 0xEB, 0xE6);
/// `DS.Size.row`: a table row's least height.
pub const ROW_H: f32 = 38.0;

/// A flex column.
pub fn column() -> Div {
    div().flex().flex_col().flex_none()
}

/// A flex row.
pub fn row() -> Div {
    div().flex().flex_row().flex_none()
}

/// Room that takes what's left of a row.
pub fn grow() -> Div {
    div().flex_grow_1()
}

/// An element at `a` opacity (GPUI fades images, paths and text with their box).
pub fn faded(e: impl IntoElement, a: f32) -> Div {
    div().flex_none().opacity(a).child(e)
}

/// Lines of text one under another, `pitch` apart (each line's box `pitch` tall).
pub fn lines(ls: &[String], ts: Ts, c: Rgb8, pitch: f32) -> Div {
    let mut d = column();
    for l in ls {
        d = d.child(t(l.clone(), ts.line(pitch), c));
    }
    d
}

/// Mono words broken into lines `w` wide as Core Text breaks them: greedily, then, when the last
/// line would be one word alone, the word before it comes down to keep it company.
pub fn push_out(s: &str, w: f32, size: f32) -> Vec<String> {
    let fits = |line: &[String]| mono_w(&line.join(" "), size, 0.0) <= w + 0.01;
    let col_limit = (w / (size * MONO_ADVANCE)).floor().max(6.0) as usize;
    let mut tokens: Vec<String> = Vec::new();
    for raw in s.split(' ') {
        if str_display_cols(raw) <= col_limit {
            tokens.push(raw.to_string());
        } else {
            let mut chunk = String::new();
            let mut cols = 0usize;
            let mut after_zwj = false;
            for c in raw.chars() {
                let cw = if c == '\u{200D}' {
                    after_zwj = true;
                    0
                } else if after_zwj {
                    after_zwj = false;
                    0
                } else {
                    char_display_cols(c)
                };
                if !chunk.is_empty() && cols + cw > col_limit && cw > 0 {
                    tokens.push(std::mem::take(&mut chunk));
                    cols = 0;
                }
                chunk.push(c);
                cols += cw;
            }
            if !chunk.is_empty() {
                tokens.push(chunk);
            }
        }
    }
    let mut ls: Vec<Vec<String>> = vec![];
    for word in tokens {
        let mut try_line = ls.last().cloned().unwrap_or_default();
        try_line.push(word.clone());
        match ls.last_mut() {
            Some(line) if fits(&try_line) => line.push(word),
            _ => ls.push(vec![word]),
        }
    }
    let n = ls.len();
    if n >= 2 && ls[n - 1].len() == 1 && ls[n - 2].len() > 2 {
        let moved = ls[n - 2].pop().unwrap();
        let mut candidate = Vec::with_capacity(ls[n - 1].len() + 1);
        candidate.push(moved.clone());
        candidate.extend(ls[n - 1].iter().cloned());
        if fits(&candidate) {
            ls[n - 1].insert(0, moved);
        } else {
            ls[n - 2].push(moved);
        }
    }
    ls.iter().map(|l| l.join(" ")).collect()
}

/// A paragraph broken with `push_out`, its lines the style's own height apart.
pub fn para_out(s: &str, ts: Ts, c: Rgb8, w: f32) -> Div {
    lines(&push_out(s, w, ts.size), ts, c, ts.line).w(z(w))
}

/// The same, its lines on whole points (SwiftUI sets 11-point captions 13 apart).
pub fn para_floor(s: &str, ts: Ts, c: Rgb8, w: f32) -> Div {
    lines(&push_out(s, w, ts.size), ts, c, ts.line.floor()).w(z(w))
}

/// Mono words wrapped `w` wide the way AppKit wraps them: at spaces and after hyphens, and
/// never leaving one word alone on the last line (it takes the word before it along).
pub fn wrap_mono(s: &str, advance: f32, w: f32) -> Vec<String> {
    let mut pieces: Vec<String> = Vec::new();
    let mut cur = String::new();
    for c in s.chars() {
        cur.push(c);
        if c == ' ' || c == '-' {
            pieces.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        pieces.push(cur);
    }
    let fits = |line: &str| line.trim_end().chars().count() as f32 * advance <= w + 0.01;
    let mut ls: Vec<Vec<String>> = vec![vec![]];
    for p in pieces {
        let last = ls.last_mut().unwrap();
        let trial: String = last.concat() + &p;
        if last.is_empty() || fits(&trial) {
            last.push(p);
        } else {
            ls.push(vec![p]);
        }
    }
    let n = ls.len();
    if n > 1 && ls[n - 1].len() == 1 && ls[n - 2].len() > 1 {
        let moved = ls[n - 2].pop().unwrap();
        let candidate = format!("{moved}{}", ls[n - 1].concat());
        if fits(&candidate) {
            ls[n - 1].insert(0, moved);
        } else {
            ls[n - 2].push(moved);
        }
    }
    ls.into_iter().map(|l| l.concat().trim_end().to_string()).collect()
}

/// A paragraph of mono lines (`wrap_mono`), one under another `pitch` apart, the whole on the
/// half point as SwiftUI lays it out.
pub fn mono_paragraph(s: &str, ts: Ts, c: Rgb8, w: f32, pitch: f32) -> Div {
    let ls = wrap_mono(s, ts.size * MONO_ADVANCE + ts.tracking, w);
    let h = (ls.len() as f32 * pitch * 2.0).round() / 2.0;
    let mut p = sized(w, h);
    for (i, l) in ls.into_iter().enumerate() {
        p = p.child(at(t(l, ts, c), 0.0, i as f32 * pitch));
    }
    p
}

/// Martian Mono's advance at a weight and width.
pub fn mono_adv(size: f32, wght: f32, wdth: f32) -> f32 {
    crate::letters::martian_advance(size, wght, wdth)
}

/// Martian Mono's ascent and descent at `size` (the same at every weight and width).
pub fn mono_metrics(size: f32) -> (f32, f32) {
    let m = martian_font().metrics(Size::new(size), LocationRef::default());
    (m.ascent, -m.descent)
}

/// The baseline of a line of Martian `size` in a box `line_h` tall, centred as text is set.
pub fn mono_base(size: f32, line_h: f32) -> f32 {
    let (a, d) = mono_metrics(size);
    (line_h - a - d) / 2.0 + a
}

/// A line of Martian Mono at `wght` and `wdth` as one path, its baseline at (`x`, `base`), each
/// glyph one advance plus `tracking` along.
pub fn martian_path(s: &str, size: f32, wght: f32, wdth: f32, tracking: f32, x: f32, base: f32) -> Option<tiny_skia::Path> {
    let font = martian_font();
    let loc = font.axes().location([("wght", wght), ("wdth", wdth)]);
    let adv = mono_adv(size, wght, wdth);
    let glyphs = font.outline_glyphs();
    let cm = font.charmap();
    let mut pen = raster::GlyphOutline { b: PathBuilder::new(), x, y: base };
    for c in s.chars() {
        if let Some(g) = cm.map(c).and_then(|gid| glyphs.get(gid)) {
            let _ = g.draw(DrawSettings::unhinted(Size::new(size), LocationRef::from(&loc)), &mut pen);
        }
        pen.x += adv + tracking;
    }
    pen.b.finish()
}

/// The width of a line of Martian at `wght` and `wdth`.
pub fn martian_w(s: &str, size: f32, wght: f32, wdth: f32, tracking: f32) -> f32 {
    s.chars().count() as f32 * (mono_adv(size, wght, wdth) + tracking)
}

/// A line of Martian Mono at a weight and width GPUI has no cut for, printed flat in `c` from
/// the variable font's outlines, in a box `line_h` tall. Returns it with its width.
#[allow(clippy::too_many_arguments)]
pub fn martian_line(s: &str, size: f32, wght: f32, wdth: f32, tracking: f32, line_h: f32, c: Rgb8, scale: f32) -> (Div, f32) {
    let w = martian_w(s, size, wght, wdth, tracking).max(1.0);
    let plate = Plate { w, h: line_h, scale };
    let img = riso::cached(format!("settings-martian-{s}-{size}-{wght}-{wdth}-{tracking}-{line_h}-{c:?}"), &plate, || {
        let mut mask = plate.mask();
        if let Some(p) = martian_path(s, size, wght, wdth, tracking, 0.0, mono_base(size, line_h)) {
            mask.fill_path(&p, FillRule::Winding, true, plate.transform());
        }
        riso::flat(&plate, c, &mask, 1.0)
    });
    (sized(w, line_h).child(at(printed(w, line_h, &img), 0.0, 0.0)), w)
}

/// `PenArrow`'s three strokes (shaft and two barbs) in a `w`×`h` box, pointing left (or right).
pub fn arrow_strokes(w: f32, h: f32, weight: f32, seed: i64, right: bool) -> Vec<tiny_skia::Path> {
    let strokes = [
        pen::pen_stroke(&[[0.97, 0.56], [0.6, 0.5], [0.3, 0.52], [0.05, 0.5]], w, h, weight, 0.7, 0.8, seed),
        pen::pen_stroke(&[[0.04, 0.5], [0.2, 0.28], [0.36, 0.08]], w, h, weight, 0.9, 0.35, seed + 1),
        pen::pen_stroke(&[[0.04, 0.5], [0.21, 0.72], [0.38, 0.93]], w, h, weight, 0.9, 0.35, seed + 2),
    ];
    let flip = if right { Transform::from_row(-1.0, 0.0, 0.0, 1.0, w, 0.0) } else { Transform::identity() };
    strokes.iter().filter_map(|s| s.skia()?.transform(flip)).collect()
}

/// `PenArrow(right: true)` turned `degrees` about its middle, printed whole (GPUI can't turn a
/// box): a `w`×`h` box, the picture spilling past it.
pub fn arrow_turned(w: f32, h: f32, weight: f32, seed: i64, degrees: f32, scale: f32) -> Div {
    let pad = (w.max(h) / 2.0).ceil();
    let plate = Plate { w: w + 2.0 * pad, h: h + 2.0 * pad, scale };
    let img = riso::cached(format!("settings-arrow-{w}-{h}-{weight}-{seed}-{degrees}"), &plate, || {
        let turn = Transform::from_translate(pad, pad).pre_concat(Transform::from_rotate_at(degrees, w / 2.0, h / 2.0));
        let mut mask = plate.mask();
        for p in arrow_strokes(w, h, weight, seed, true) {
            mask.fill_path(&p, FillRule::Winding, true, plate.transform().pre_concat(turn));
        }
        riso::print(&plate, ink::INK, seed, &mask, 1.0)
    });
    sized(w, h).child(at(printed(plate.w, plate.h, &img), -pad, -pad))
}

/// `Section` as Settings draws it (General, Shortcuts, Tones, Words, Updates, About): a pink
/// folio, the heading in brush, its description broken as Core Text breaks it, actions at the
/// right, an ink rule, the content padded 2 from it.
pub fn section(number: Option<usize>, title: &str, detail: Option<&str>, actions: Option<(AnyElement, f32)>, content: Option<Div>, w: f32, scale: f32) -> Div {
    let brush_box = (24.0 * BRUSH_LINE * scale - 0.01).ceil() / scale;
    let title_base = (brush_box - 24.0 * BRUSH_LINE) / 2.0 + 24.0 * BRUSH_ASCENT;
    let folio_box = line_box(13.5, MONO_LINE);
    let folio_base = (folio_box - 13.5 * MONO_LINE) / 2.0 + 13.5;
    let mut head = row().w(z(w)).gap(z(12.0)).items_start();
    let mut text_w = (w - 16.0).max(80.0);
    if let Some(n) = number {
        head = head.child(folio(n, scale).mt(z(title_base - folio_base)));
        text_w -= 12.0 + 3.0 * 13.5 * MONO_ADVANCE;
    }
    if let Some((_, aw)) = &actions {
        text_w -= 24.0 + aw;
    }
    let text_w = text_w.max(80.0);
    let mut words = column().gap(z(4.0))
        .child(div().id(SharedString::from(format!("heading-{title}"))).role(Role::Heading).aria_label(title.to_string())
            .child(t(title, brush(24.0).line(brush_box), hue::I12)));
    if let Some(d) = detail {
        words = words.child(para_out(d, body(), hue::I11, text_w));
    }
    head = head.child(words);
    match actions {
        Some((a, _)) => head = head.child(grow().min_w(z(16.0))).child(div().flex_none().child(a)),
        None => head = head.child(grow()),
    }
    let mut s = column().w(z(w)).gap(z(12.0)).child(head);
    if let Some(c) = content {
        let seed = title.chars().count() as i64 * 7 + number.unwrap_or(0) as i64;
        s = s.child(pen_rule(seed, w, over(hue::I12, 0.85, ink::PAPER), 1.2)).child(column().pt(z(2.0)).child(c));
    }
    s
}

/// The section's folio: "01" in Martian at weight 300, a cut GPUI doesn't have, so printed.
pub fn folio(n: usize, scale: f32) -> Div {
    martian_line(&format!("{n:02}"), 13.5, 300.0, 87.5, 0.0, line_box(13.5, MONO_LINE), ink::PINK_TEXT, scale).0
}

/// `Section` as Apps, Model & memory and Privacy draw it: heading box 30.5 tall, AppKit-wrapped
/// description, and actions aligned on the heading's baseline.
pub fn section_wrapped(number: usize, title: &str, detail: Option<&str>, actions: Option<(AnyElement, f32)>, content: Div, w: f32, scale: f32) -> Div {
    const HEADING_H: f32 = 30.5;
    let title_base = (line_box(24.0, BRUSH_LINE) - 24.0 * BRUSH_LINE) / 2.0 + 24.0 * BRUSH_ASCENT;
    let folio_base = (line_box(13.5, MONO_LINE) - 13.5 * MONO_LINE) / 2.0 + 13.5;
    let label = format!("{number:02}");
    let actions_w = actions.as_ref().map_or(0.0, |a| 12.0 + a.1);
    let text_w = (w - mono_w(&label, 13.5, 0.0) - 12.0 - 12.0 - 16.0 - actions_w).max(80.0);
    let mut words = column().gap(z(4.0))
        .child(div().id(SharedString::from(format!("heading-{title}"))).role(Role::Heading).aria_label(title.to_string())
            .h(z(HEADING_H)).child(t(title, brush(24.0), hue::I12)));
    if let Some(d) = detail {
        words = words.child(mono_paragraph(d, body(), hue::I11, text_w, 12.5 * MONO_LINE));
    }
    let mut head = row().w(z(w)).gap(z(12.0)).items_start()
        .child(folio(number, scale).mt(z(title_base - folio_base)))
        .child(words)
        .child(grow());
    if let Some((a, _)) = actions {
        let words_base = (32.0 - 12.5 * MONO_LINE) / 2.0 + 12.5;
        head = head.child(div().flex_none().mt(z(title_base - words_base)).child(a));
    }
    let seed = title.chars().count() as i64 * 7 + number as i64;
    column().w(z(w)).gap(z(12.0)).child(head)
        .child(pen_rule(seed, w, over(hue::I12, 0.85, ink::PAPER), 1.2))
        .child(column().pt(z(2.0)).child(content))
}

/// `SettingRow`: words on the left, the control at the right.
pub fn setting_row(title: &str, detail: Option<&str>, control: impl IntoElement, control_w: f32, w: f32) -> Div {
    let words_w = (w - control_w - 16.0).max(80.0);
    let mut words = column().gap(z(3.0)).w(z(words_w)).child(t(title, body(), hue::I12));
    if let Some(d) = detail {
        words = words.child(spoken_detail(title, d, para_out(d, caption(), hue::I10, words_w)));
    }
    row().w(z(w)).gap(z(16.0)).items_center().child(words).child(control)
}

/// A row's explanation as VoiceOver reads it: printed text has no voice of its own, so the hint
/// under a setting's name is a label carrying its words, read after the control the name labels.
fn spoken_detail(title: &str, detail: &str, printed: impl IntoElement) -> Stateful<Div> {
    div().id(SharedString::from(format!("detail-{title}"))).role(Role::Label).aria_label(detail.to_string()).child(printed)
}

/// The most a Gutter row's words take: a name and a short hint, never running up to the control.
pub const GUTTER_WORDS_MAX: f32 = 300.0;
/// The least paper between a Gutter row's words and its control column.
pub const GUTTER_GAP: f32 = 24.0;
/// Narrower than this, a Gutter row's words can't sit beside the controls: the control folds under them.
pub const GUTTER_WORDS_MIN: f32 = 220.0;
/// Room between the words and a folded control.
const GUTTER_FOLD_GAP: f32 = 8.0;

/// Where a Gutter row's parts go on a page `w` wide whose controls share one column `ctl_w` wide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gutter {
    /// How wide the name and hint wrap.
    pub words_w: f32,
    /// The control sits under the words instead of in the column at the right.
    pub folded: bool,
}

/// The Gutter rule (Settings › General): the words stop well short of the page's widest control,
/// so a hint never reads into the choice beside it; controls stay at the row's right edge. When
/// the window is too narrow for both, the control folds under its words.
pub fn gutter(w: f32, ctl_w: f32) -> Gutter {
    let room = w - ctl_w - GUTTER_GAP;
    if room < GUTTER_WORDS_MIN {
        Gutter { words_w: w, folded: true }
    } else {
        Gutter { words_w: room.min(GUTTER_WORDS_MAX), folded: false }
    }
}

/// A Gutter row: name and hint at the left, kept short of a control column `ctl_w` wide (the
/// page's widest control); the control at the right edge (or under the words, folded).
pub fn gutter_row(title: &str, detail: Option<&str>, control: impl IntoElement, ctl_w: f32, w: f32) -> Div {
    let g = gutter(w, ctl_w);
    let mut words = column().gap(z(3.0)).w(z(g.words_w)).child(t(title, body(), hue::I12));
    if let Some(d) = detail {
        words = words.child(spoken_detail(title, d, para_out(d, caption(), hue::I10, g.words_w)));
    }
    if g.folded {
        column().w(z(w)).gap(z(GUTTER_FOLD_GAP)).child(words).child(row().child(control))
    } else {
        row().w(z(w)).items_center().child(words).child(grow()).child(control)
    }
}

/// How much taller a Gutter row stands than a one-line hint beside a control `ctl_h` tall.
pub fn gutter_extra_h(detail: &str, ctl_w: f32, ctl_h: f32, w: f32) -> f32 {
    let g = gutter(w, ctl_w);
    let extra_lines = push_out(detail, g.words_w, caption().size).len().saturating_sub(1) as f32;
    extra_lines * caption().line + if g.folded { GUTTER_FOLD_GAP + ctl_h } else { 0.0 }
}

/// The faint rule between rows.
pub fn hairline(seed: i64, w: f32) -> AnyElement {
    pen_rule(seed, w, over(hue::I12, 0.3, ink::PAPER), 1.0)
}

/// A control named for VoiceOver by its row's title.
pub fn named(control: Div, id: &str, role: Role, title: &str) -> Stateful<Div> {
    control.id(SharedString::from(format!("control-{id}"))).role(role).aria_label(title.to_string())
}

pub fn ink_choice_w(labels: &[&str]) -> f32 {
    if labels.is_empty() {
        return 0.0;
    }
    labels.iter().map(|l| brush_w(l, 23.0).max(mono_w(l, 12.5, -0.12))).sum::<f32>() + 18.0 * (labels.len() - 1) as f32
}

/// `PenRule()`'s seed in `TableHeader`: its line in Components.swift.
const HEADER_RULE_SEED: i64 = 761;

/// `TableHeader`: small tracked caps over a pen rule; a column without a width takes the rest.
pub fn table_header(columns: &[(&str, Option<f32>)], w: f32) -> Div {
    let style = caption().tracked(0.5);
    let mut r = row().w(z(w)).h(z(30.0)).px(z(12.0)).gap(z(12.0)).items_center();
    for (label, width) in columns {
        let cell = t(label.to_uppercase(), style, hue::I10);
        match width {
            Some(cw) => r = r.child(div().flex_none().w(z(*cw)).child(cell)),
            None => r = r.child(cell).child(grow()),
        }
    }
    sized(w, 30.0).child(at(r, 0.0, 0.0)).child(at(hairline(HEADER_RULE_SEED, w), 0.0, 30.0 - 3.0 + 1.5))
}

/// `TableRow`: the row's items 12 apart, a row tall, and a pen rule under it unless it's the
/// last. (A dimmed row fades its items itself, each on its own; the rule never dims.)
pub fn table_row(content: Div, last: bool, seed: i64, w: f32) -> Div {
    let inner = row().w(z(w)).h(z(ROW_H)).px(z(12.0)).items_center().child(content.flex_grow_1());
    let mut r = sized(w, ROW_H).child(at(inner, 0.0, 0.0));
    if !last {
        r = r.child(at(hairline(211 + seed * 37, w), 0.0, ROW_H - 3.0 + 1.5));
    }
    r
}

fn ink_label_strip(label: &str, size: f32, w: f32, h: f32, y: f32, alpha: f32, scale: f32) -> Div {
    let px_ = size * 0.62;
    let seed = label.chars().count() as i64 + 3;
    let plate = Plate { w, h, scale };
    let strip = riso::cached(format!("settings-inklabel-{seed}-{w}-{h}"), &plate, || {
        let mut m = plate.mask();
        m.fill_path(&PathBuilder::from_rect(tiny_skia::Rect::from_xywh(0.0, 0.0, w, h).unwrap()), FillRule::Winding, false, plate.transform());
        riso::print(&plate, ink::INK, seed, &m, 1.0)
    });
    let pic = printed(w, h, &strip);
    let words = t(label, martian(size, 430), ink::PAPER);
    if (alpha - 1.0).abs() < 1e-4 {
        sized(w, h).child(at(pic, 0.0, 0.0)).child(at(words, px_, y))
    } else {
        sized(w, h).child(at(faded(pic, alpha), 0.0, 0.0)).child(at(faded(words, alpha), px_, y))
    }
}

/// `InkLabel` as the Tones table draws it: a name knocked out of a strip of espresso printed
/// through the screen, the strip and the words each at `alpha` in a faded row.
pub fn ink_label_faded(label: &str, size: f32, alpha: f32, scale: f32) -> Div {
    let (px_, py_) = (size * 0.62, size * 0.26);
    let w = mono_w(label, size, 0.0) + 2.0 * px_;
    let h = size * MONO_LINE + 2.0 * py_;
    ink_label_strip(label, size, w, h, py_, alpha, scale)
}

/// `InkLabel` as Apps and Model & memory draw it: the strip's height to the nearest half point
/// (measured: 10.5 pt is 18.5 tall, 12 pt 20.5). Returns it and its width.
pub fn ink_label(words: &str, size: f32, scale: f32) -> (Div, f32) {
    let (px_, py_) = (size * 0.62, size * 0.26);
    let w = mono_w(words, size, 0.0) + 2.0 * px_;
    let line = (size * MONO_LINE * 2.0).ceil() / 2.0;
    let h = ((line + 2.0 * py_) * 2.0).round() / 2.0;
    (ink_label_strip(words, size, w, h, (h - size * MONO_LINE) / 2.0, 1.0, scale), w)
}

/// `WellField` at rest, empty: a sunk grey well with its placeholder.
pub fn well_field(placeholder: &str, w: f32) -> Stateful<Div> {
    let h = 32.0;
    let f = sized(w, h)
        .child(at(hand_fill(81, 0.4, w, h, col(hue::I3)), 0.0, 0.0))
        .child(at(row().w(z(w)).h(z(h)).px(z(10.0)).items_center().child(t(placeholder, body(), hue::I10)), 0.0, 0.0));
    named(f, &format!("field-{placeholder}"), Role::TextInput, placeholder)
}

/// `PenGlyph`: plus, chevrons, a bin, arrow down, drawn in a `size` box.
pub fn pen_glyph(name: &str, size: f32) -> Pen {
    let pt = |x: f32, y: f32| (x * size, y * size);
    let mut p = Pen::new();
    let poly = |p: &mut Pen, pts: &[(f32, f32)]| {
        let (x, y) = pt(pts[0].0, pts[0].1);
        p.m(x, y);
        for &(a, b) in &pts[1..] {
            let (x, y) = pt(a, b);
            p.l(x, y);
        }
    };
    match name {
        "arrow.down" => {
            let (a, b, c) = (pt(0.5, 0.04), pt(0.46, 0.5), pt(0.52, 0.9));
            p.m(a.0, a.1);
            p.q(b.0, b.1, c.0, c.1);
            poly(&mut p, &[(0.16, 0.58), (0.52, 0.94), (0.86, 0.56)]);
        }
        "plus" => {
            let (a, b, c) = (pt(0.5, 0.06), pt(0.47, 0.5), pt(0.53, 0.95));
            p.m(a.0, a.1);
            p.q(b.0, b.1, c.0, c.1);
            let (a, b, c) = (pt(0.05, 0.52), pt(0.5, 0.55), pt(0.96, 0.47));
            p.m(a.0, a.1);
            p.q(b.0, b.1, c.0, c.1);
        }
        "chevron.up" => poly(&mut p, &[(0.1, 0.72), (0.5, 0.28), (0.92, 0.7)]),
        "chevron.down" => poly(&mut p, &[(0.1, 0.3), (0.5, 0.74), (0.92, 0.32)]),
        "trash" => {
            poly(&mut p, &[(0.06, 0.22), (0.95, 0.2)]);
            poly(&mut p, &[(0.36, 0.2), (0.38, 0.05), (0.63, 0.05), (0.64, 0.2)]);
            poly(&mut p, &[(0.17, 0.3), (0.25, 0.96), (0.76, 0.95), (0.84, 0.29)]);
            poly(&mut p, &[(0.42, 0.42), (0.43, 0.82)]);
            poly(&mut p, &[(0.6, 0.42), (0.59, 0.82)]);
        }
        _ => {
            let (a, b, c, d) = (pt(0.06, 0.55), pt(0.38, 0.88), pt(0.6, 0.4), pt(0.98, 0.08));
            p.m(a.0, a.1);
            p.l(b.0, b.1);
            p.q(c.0, c.1, d.0, d.1);
        }
    }
    p
}

/// `EmptyState`: the flower's bloom over its lines, centred on a pen-edged wash.
pub fn empty_state(lines_: &[&str], w: f32) -> Div {
    let h = 32.0 + 28.0 + 4.0 + lines_.len() as f32 * (4.0 + 12.5 * MONO_LINE) + 32.0;
    let plate = Plate { w: 28.0, h: 28.0, scale: 3.0 };
    let bloom = riso::cached("settings-empty-bloom".into(), &plate, || crate::rig::flower(28.0, crate::rig::Crop::Bloom, true, 3.0).2);
    let mut stack = column().w(z(w)).items_center().gap(z(4.0)).pt(z(32.0)).child(div().flex_none().pb(z(4.0)).child(printed(28.0, 28.0, &bloom)));
    for l in lines_ {
        stack = stack.child(t(*l, body(), hue::I11));
    }
    sized(w, h)
        .child(at(hand_fill(91, 0.6, w, h, col(I2)), 0.0, 0.0))
        .child(at(stack, 0.0, 0.0))
}

/// `InkRibbon.path`: the centre line widened, pressing in fast and lifting slowly, its end
/// frayed into bristle tips when `fray`.
pub fn ribbon(c: &[[f32; 2]], width: f32, start_taper: f32, end_taper: f32, fray: bool) -> Pen {
    if c.is_empty() {
        return Pen::new();
    }
    let mut rng = Rng::new(c.len() as i64 * 7);
    let (mut left, mut right) = (Vec::new(), Vec::new());
    let denom = (c.len() - 1).max(1) as f32;
    for i in 0..c.len() {
        let a = c[i.saturating_sub(1)];
        let b = c[(i + 1).min(c.len() - 1)];
        let len = ((b[0] - a[0]).hypot(b[1] - a[1])).max(0.001);
        let n = [-(b[1] - a[1]) / len, (b[0] - a[0]) / len];
        let t = i as f32 / denom;
        let press = (t / 0.12).min(1.0) * (1.0 - start_taper) + start_taper;
        let lift = ((1.0 - t) / 0.3).min(1.0) * (1.0 - end_taper) + end_taper;
        let half = width / 2.0 * press.min(lift) * (1.0 + (rng.f() - 0.5) * 0.14);
        left.push([c[i][0] + n[0] * half, c[i][1] + n[1] * half]);
        right.push([c[i][0] - n[0] * half, c[i][1] - n[1] * half]);
    }
    let mut p = Pen::new();
    p.m(left[0][0], left[0][1]);
    for q in &left[1..] {
        p.l(q[0], q[1]);
    }
    if fray && c.len() > 1 {
        let e = c.len() - 1;
        let (a, b) = (c[e - 1], c[e]);
        let len = (b[0] - a[0]).hypot(b[1] - a[1]).max(0.001);
        let d = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
        for k in 0..=8 {
            let u = k as f32 / 8.0;
            let base = [left[e][0] + (right[e][0] - left[e][0]) * u, left[e][1] + (right[e][1] - left[e][1]) * u];
            let out = if k % 2 == 1 { width * (0.3 + rng.f() * 0.7) } else { 0.0 };
            p.l(base[0] + d[0] * out, base[1] + d[1] * out);
        }
    }
    for q in right.iter().rev() {
        p.l(q[0], q[1]);
    }
    p.z();
    p
}

/// `InkRibbon(line: .loop(seed:))`'s centre line in a `w`×`h` frame: `HandEllipse`'s loop a
/// little past full, growing as it goes round.
pub fn loop_line(seed: i64, w: f32, h: f32, width: f32) -> Vec<[f32; 2]> {
    let (ix, iy) = (w * 0.05 + width, h * 0.05 + width);
    let (rw, rh) = (w - 2.0 * ix, h - 2.0 * iy);
    let mut rng = Rng::new(seed);
    let start = -2.5 + rng.f() * 0.3;
    let sweep = 2.0 * std::f32::consts::PI + 0.55;
    let phase = rng.f() * 6.3;
    (0..=60).map(|i| {
        let t = i as f32 / 60.0;
        let a = start + sweep * t;
        let grow = 1.0 + 0.1 * t;
        let o = (a * 3.0 + phase).sin();
        [ix + rw / 2.0 + (rw / 2.0 * grow + o) * a.cos(), iy + rh / 2.0 + (rh / 2.0 * grow + o) * a.sin()]
    }).collect()
}

/// Draggable riso ink scrollbar (faint pen track + frayed printed ink thumb), shared by
/// Settings, Setup, and the panel. Returns `None` when the content fits (`travel <= 0.5`).
pub fn ink_scrollbar(
    id: &'static str,
    aria: &'static str,
    handle: &gpui::ScrollHandle,
    room: f32,
    travel: f32,
    scale: f32,
) -> Option<AnyElement> {
    if !(room > 32.0 && travel > 0.5) {
        return None;
    }
    let shown = (-f32::from(handle.offset().y) / zoom()).clamp(0.0, travel);
    ink_scrollbar_at(id, aria, handle, room, travel, shown, false, scale)
}

/// `stretching`: the page is changing height right now, so the thumb is cut from one long print
/// instead of being printed again for every length on the way.
#[allow(clippy::too_many_arguments)]
pub fn ink_scrollbar_at(
    id: &'static str,
    aria: &'static str,
    handle: &gpui::ScrollHandle,
    room: f32,
    travel: f32,
    shown: f32,
    stretching: bool,
    scale: f32,
) -> Option<AnyElement> {
    use gpui::{DispatchPhase, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, point};
    if !room.is_finite() || !(room > 0.0 && travel > 0.5) {
        return None;
    }
    thread_local! {
        static DRAG: RefCell<Option<(&'static str, f32)>> = const { RefCell::new(None) };
    }
    const W: f32 = 10.0;
    let whole = room + travel;
    let len = (room * room / whole).max(28.0).min(room);
    let top = if travel > 0.0 { shown / travel * (room - len) } else { 0.0 };
    let live = crate::interact::get();
    let hv = live.as_ref().filter(|l| l.view.is_some()).map_or(0.0, |l| l.hover(id));
    let track = drawn(W, room, pen::hand_line_vertical(53, 0.5, W / 2.0, 0.0, room), Some(1.0), over(hue::I12, 0.3, ink::PAPER));
    let stroke = if stretching { scroll_thumb_cut(len, room, scale) } else { scroll_thumb(len, scale) };
    let mut bar = div().id(id).relative().w(z(W)).h(z(room)).cursor_pointer()
        .child(at(crate::controls::wash(59, W, room, hv, false), 0.0, 0.0))
        .child(at(track, 0.0, 0.0))
        .child(at(stroke, W / 2.0 - 3.0, top));
    if let Some(l) = live.filter(|l| l.view.is_some()) {
        bar = bar.on_hover(l.hover_handler(id, None));
    }
    let handle_down = handle.clone();
    let handle_move = handle.clone();
    let drag = canvas(|_, _, _| (), move |b, _, window, _| {
        let k = zoom();
        let (y0, h) = (f32::from(b.origin.y) / k, f32::from(b.size.height) / k);
        let span = (h - len).max(1.0);
        let set_to = move |hdl: &gpui::ScrollHandle, y: f32, grab: f32| {
            let t = ((y - y0 - grab) / span).clamp(0.0, 1.0);
            hdl.set_offset(point(z(0.0), z(-t * travel)));
        };
        let hd = handle_down.clone();
        window.on_mouse_event(move |e: &MouseDownEvent, phase, window, _| {
            if phase != DispatchPhase::Bubble || e.button != MouseButton::Left || !b.contains(&e.position) {
                return;
            }
            let y = f32::from(e.position.y) / k;
            let grab = if y >= y0 + top && y <= y0 + top + len { y - y0 - top } else { len / 2.0 };
            DRAG.with(|d| *d.borrow_mut() = Some((id, grab)));
            set_to(&hd, y, grab);
            window.refresh();
        });
        let hm = handle_move.clone();
        window.on_mouse_event(move |e: &MouseMoveEvent, _, window, _| {
            let active = DRAG.with(|d| d.borrow().and_then(|(who, g)| (who == id).then_some(g)));
            if let (Some(grab), true) = (active, e.dragging()) {
                set_to(&hm, f32::from(e.position.y) / k, grab);
                window.refresh();
            }
        });
        window.on_mouse_event(move |_: &MouseUpEvent, _, _, _| {
            DRAG.with(|d| {
                if d.borrow().is_some_and(|(who, _)| who == id) {
                    *d.borrow_mut() = None;
                }
            });
        });
    }).absolute().top_0().left_0().size_full();
    Some(bar.role(Role::ScrollBar).aria_label(aria).child(drag).into_any_element())
}

fn scroll_thumb(len: f32, scale: f32) -> AnyElement {
    let (w, len) = (6.0, len.round().max(12.0));
    let plate = Plate { w, h: len, scale };
    let img = riso::cached(format!("scroll-stroke-{len}"), &plate, || {
        let line: Vec<[f32; 2]> = (0..=12).map(|i| {
            let t = i as f32 / 12.0;
            [w / 2.0 + 0.35 * (t * 5.0).sin(), 1.5 + t * (len - 5.0)]
        }).collect();
        let mask = plate.fill(&ribbon(&line, 3.4, 0.55, 0.35, true).skia().unwrap());
        riso::print(&plate, ink::INK, 61, &mask, 0.85)
    });
    printed(w, len, &img)
}

/// The thumb at `len` from the two ends of the longest one there can be (`room`).
pub fn scroll_thumb_cut(len: f32, room: f32, scale: f32) -> AnyElement {
    let (len, whole) = (len.round().max(12.0), room.round().max(12.0));
    if len >= whole {
        return scroll_thumb(len, scale);
    }
    let top = (len / 2.0).round();
    let end = |h: f32, y: f32| sized(6.0, h).overflow_hidden().child(at(scroll_thumb(whole, scale), 0.0, y));
    sized(6.0, len)
        .child(at(end(top, 0.0), 0.0, 0.0))
        .child(at(end(len - top, len - top - whole), 0.0, top))
        .into_any_element()
}

/// Scrolls a `ScrollHandle` by keyboard navigation keys (`pagedown`, `pageup`, `home`, `end`,
/// `down`, `up`). Returns true if the key scrolled the view.
pub fn scroll_key(key: &str, handle: &gpui::ScrollHandle, page_step: f32) -> bool {
    let max_y = f32::from(handle.max_offset().y).max(0.0);
    if max_y <= 0.5 {
        return false;
    }
    let cur = (-f32::from(handle.offset().y)).clamp(0.0, max_y);
    let next = match key {
        "pagedown" | "space" => (cur + page_step * 0.85).min(max_y),
        "pageup" => (cur - page_step * 0.85).max(0.0),
        "down" => (cur + 48.0).min(max_y),
        "up" => (cur - 48.0).max(0.0),
        "home" => 0.0,
        "end" => max_y,
        _ => return false,
    };
    handle.set_offset(gpui::point(px(0.0), px(-next)));
    true
}

#[cfg(test)]
mod tests {
    /// The brush notes at the panel's foot hung 2 to 4 points under the keys and buttons beside them,
    /// and a long error climbed 15 points from its first word to its last.
    #[test]
    fn a_brush_note_stays_in_its_row() {
        use super::{BRUSH_ASCENT, BRUSH_LINE, BRUSH_X_HEIGHT, brush_foot, brush_raise, note_lean};
        for size in [14.0, 18.0, 19.5, 20.0, 23.0, 24.0, 26.0] {
            // The middle of the small letters is on the row's, however the words are drawn.
            let set = size * BRUSH_ASCENT - size * BRUSH_LINE / 2.0 - brush_raise(size);
            assert!((set - brush_foot(size)).abs() < 0.001 && (set - size * BRUSH_X_HEIGHT / 2.0).abs() < 0.001, "{size}");
        }
        for w in [1.0f32, 60.0, 88.0, 130.0, 245.0, 470.0] {
            let climb = w * note_lean(w).to_radians().tan();
            assert!((-3.001..0.0).contains(&climb) && (-2.0..0.0).contains(&note_lean(w)), "{w} wide: {climb}");
        }
        assert_eq!(note_lean(60.0), -2.0, "a short one keeps its two degrees");
    }

    /// "Not straight, in the middle": the line through a word that goes was a ruler's.
    #[test]
    fn the_pencil_is_never_straight_and_never_off_the_middle() {
        for words in ["he", "I've", "just", "friday", "recieve", "so basically what i wanted to say is that the thing"] {
            let w = words.chars().count() as f32 * 13.5 * super::MONO_ADVANCE;
            let path = super::pencil_path(words, w, 13.5);
            assert_eq!(path, super::pencil_path(words, w, 13.5), "the same word, the same line");
            let mid = -0.315 * 13.5;
            assert!(path.iter().all(|p| (p[1] - mid).abs() < 2.2), "{words}: through the middle: {path:?}");
            let (a, b) = (path[0], path[path.len() - 1]);
            assert!(a[0] < 0.0 && b[0] > w && b[0] < w + 3.0, "{words}: from end to end, and no further");
            let off = |p: &[f32; 2]| (p[1] - (a[1] + (b[1] - a[1]) * (p[0] - a[0]) / (b[0] - a[0]))).abs();
            assert!(path.iter().map(off).fold(0.0, f32::max) > 0.4, "{words}: it bends");
            assert!(path.windows(2).all(|p| p[0][0] < p[1][0]), "{words}: left to right");
        }
        // Capitals and numbers stand taller, so their middle is higher.
        assert!(super::pencil_path("PR", 17.5, 13.5)[0][1] < super::pencil_path("pr", 17.5, 13.5)[0][1]);
    }

    /// "it." with its full stop crossed out read "it,": a stroke hung from the dot. A mark gets a word's
    /// line through the middle, kept off the letters beside it, and leaning, so it crosses a dash.
    #[test]
    fn a_mark_on_its_own_gets_the_same_line_as_a_word() {
        for (mark, w) in [(".", 8.8), (",", 8.8), ("—", 8.8), (" ", 8.8), ("...", 26.4), ("。", 13.5), ("？", 13.5)] {
            let p = super::pencil_path(mark, w, 13.5);
            let (a, b) = (p[0], p[p.len() - 1]);
            assert!(a[0] >= -1.0 && b[0] <= w + 1.0, "{mark}: on its own patch: {p:?}");
            assert!(p.windows(2).all(|p| p[0][0] < p[1][0]), "{mark}: left to right: {p:?}");
            assert!(p.iter().all(|p| (p[1] + 0.315 * 13.5).abs() < 3.8), "{mark}: through the middle: {p:?}");
            assert!(a[1] - b[1] > 2.5, "{mark}: leaning: {p:?}");
        }
        assert!(super::only_marks("?!") && super::only_marks(" ") && super::only_marks("。"));
        assert!(!super::only_marks("ok") && !super::only_marks("5") && !super::only_marks("🚀"));
    }

    use super::marker_rgba;

    #[test]
    fn gutter_keeps_words_short_of_the_controls_and_folds_when_narrow() {
        use super::{GUTTER_GAP, GUTTER_WORDS_MAX, GUTTER_WORDS_MIN, gutter};
        // The default window: words capped, a wide gap before the shared control column.
        let g = gutter(612.0, 236.0);
        assert!(!g.folded);
        assert_eq!(g.words_w, GUTTER_WORDS_MAX);
        assert!(612.0 - 236.0 - g.words_w >= GUTTER_GAP + 40.0, "the hint stops well short of the choice");
        // A little narrower: the words give up room, never the gap.
        let g = gutter(540.0, 236.0);
        assert!(!g.folded);
        assert_eq!(g.words_w, 540.0 - 236.0 - GUTTER_GAP);
        // The narrowest window (680pt, about 423 of content): the control folds under its words.
        let g = gutter(423.0, 236.0);
        assert!(g.folded);
        assert_eq!(g.words_w, 423.0);
        // Never a words column thinner than the least that still reads.
        for w in (300..900).step_by(7) {
            let g = gutter(w as f32, 236.0);
            assert!(g.folded || g.words_w >= GUTTER_WORDS_MIN);
        }
    }

    #[test]
    fn marker_paintbrush_stays_in_bounds_with_frayed_bristles() {
        // Every tone seed stays inside its 0..w × 0..bh strip at 0 degrees (no banana bulge)
        // while keeping ragged, unclipped bristle tips on the trailing right end.
        for (seed, w) in [(3, 35.0), (4, 118.0), (5, 83.0), (6, 78.0), (7, 74.0)] {
            let (plate, pad, rgba) = marker_rgba(w, 6.5, seed, 0.0, 2.0);
            let (pw, ph) = plate.px();
            let top = (pad * 2.0) as u32;
            let bot = ((pad + 8.5) * 2.0) as u32;
            for y in 0..ph {
                if y < top || y >= bot {
                    for x in 0..pw {
                        assert_eq!(rgba[((y * pw + x) * 4 + 3) as usize], 0, "seed {seed} leaked at y={y}");
                    }
                }
            }
            // Trailing right bristle region (last ~4 pt = 8 px at 2×) should contain both painted
            // bristle tips and paper gaps (ragged tips, not a flat vertical rectangle).
            let mut tip_hits = 0u32;
            let mut tip_gaps = 0u32;
            let x_start = pw.saturating_sub(8);
            for y in (top + 2)..bot.saturating_sub(2) {
                for x in x_start..(pw.saturating_sub(1)) {
                    let a = rgba[((y * pw + x) * 4 + 3) as usize];
                    if a > 100 { tip_hits += 1; } else if a == 0 { tip_gaps += 1; }
                }
            }
            assert!(tip_hits > 0 && tip_gaps > 0, "seed {seed} right end lacked frayed bristles: hits={tip_hits}, gaps={tip_gaps}");
        }
    }

    #[test]
    fn tone_marker_handles_six_tones_and_clamps_bounds() {
        let six = ["Fix", "Professional", "Friendly", "Shorter", "Clearer", "Funny"];
        let (x0, _, w0, _, _) = super::tone_marker_gap(&six, 0, 18.0, super::Side::Left, 2.0);
        let (x5, _, w5, _, _) = super::tone_marker_gap(&six, 5, 18.0, super::Side::Left, 2.0);
        assert!(x5 > x0 && w0 > 0.0 && w5 > 0.0);
        // Out-of-range indices clamp to the last tone instead of panicking.
        let (x_clamped, _, w_clamped, _, _) = super::tone_marker_gap(&six, 99, 18.0, super::Side::Left, 2.0);
        assert_eq!(x_clamped, x5);
        assert_eq!(w_clamped, w5);
        // Empty label slice also never panics.
        let (_, _, w_empty, _, _) = super::tone_marker_gap(&[], 0, 18.0, super::Side::Left, 2.0);
        assert!(w_empty > 0.0);
    }

    /// "By the mouse" stopped 12 points short of the switch under it and "Recent ones" ran 3 past it.
    #[test]
    fn a_choice_at_the_right_edge_ends_on_it_whichever_is_chosen() {
        use super::{Side, brush_w, ink_choice_w, mono_w, tone_marker_gap};
        for labels in [&["Above", "Below", "By the mouse"][..], &["Panel", "Message"], &["Off", "While open", "Recent ones"]] {
            let (edge, last) = (ink_choice_w(labels), labels.len() - 1);
            for i in 0..labels.len() {
                let (x, _, w, _, _) = tone_marker_gap(labels, i, 18.0, Side::Right, 2.0);
                assert!(x + w <= edge + 0.01, "{:?}: its brushstroke runs to {} of {edge}", labels[i], x + w);
            }
            let (x, _, w, _, _) = tone_marker_gap(labels, last, 18.0, Side::Right, 2.0);
            assert!((x + w - edge).abs() < 0.01, "{:?} ends at {} of {edge}", labels[last], x + w);
            // The room a word doesn't fill goes before it, never after.
            let tab = brush_w(labels[last], 23.0).max(mono_w(labels[last], 12.5, -0.12));
            assert_eq!(super::from_left(labels[last], mono_w(labels[last], 12.5, -0.12), Side::Right), tab - mono_w(labels[last], 12.5, -0.12));
            assert_eq!(super::from_left(labels[last], 10.0, Side::Left), 0.0);
        }
    }

    #[test]
    fn ghost_ticker_covers_wide_and_narrow_bands_without_gaps() {
        for (w, word_w, size) in [(604.0, 190.0, 84.0), (604.0, 520.0, 84.0), (260.0, 150.0, 72.0), (260.0, 440.0, 72.0)] {
            for step in 0..10 {
                let elapsed = step as f64 * 1.37;
                let (cycle, travelled, copies) = super::ticker_layout(w, word_w, size, elapsed);
                assert!(travelled >= 0.0 && travelled < cycle);
                let first_x = travelled - cycle;
                let last_end = first_x + copies as f32 * cycle;
                assert!(first_x <= 0.0, "left gap at w={w} word_w={word_w} first_x={first_x}");
                assert!(last_end >= w, "right gap at w={w} word_w={word_w} last_end={last_end}");
            }
            let (_, t0, _) = super::ticker_layout(w, word_w, size, 0.0);
            let (_, t1, _) = super::ticker_layout(w, word_w, size, 1.0);
            assert!((t1 - t0 - 26.0).abs() < 0.05, "ticker should advance 26 pt/s left-to-right");
        }
    }
}
