//! Unified onboarding error band (`10D-6` rose-wash torn strip + `S8`/`S0` Shy Bud & Oops sticker).
//!
//! Used identically across every onboarding step (`setup.rs`):
//! - Step 1 (`Allow` stuck: macOS kept an old Accessibility permission)
//! - Step 2 (`Get the model`: pick-time drive refusals after `Change` AND download/drive failures)
//! - Step 3 (`Try it`: shortcut already taken by another app)
//!
//! Everything here is drawn natively through Iris's riso renderer (`riso::cached`, width-bucketed
//! to 64 pt increments so live resizes stay fast and bounded in memory) with zero external raster
//! assets and zero per-frame redraw cost at rest.
//!
//! It opens like a tear in the page and closes the same way (`setup_storyboard::Band` says when
//! and how far): the same prints, clipped and faded, never drawn again for a frame.

use std::f32::consts::{FRAC_1_SQRT_2, PI};

use gpui::{AnyElement, Div, InteractiveElement, IntoElement, ParentElement, Role, StatefulInteractiveElement, Styled, div};
use tiny_skia::{
    FillRule, FilterQuality, LineCap, LineJoin, Mask, Paint, PathBuilder, Pixmap, PixmapPaint,
    Stroke, Transform,
};

use crate::letters;
use crate::parts::{at, body, brush, brush_w, caption, mono_w, printed, sized, t, z, MONO_ADVANCE};
use crate::raster;
use crate::rig::{self, RigClock};
use crate::riso::{self, Plate, Rgb8, hue, ink};
use crate::setup_storyboard::{BandFrame, mix};

/// Extra vertical bleed above and below `band_h` so torn-paper shadows, white fibre lips and
/// deckle edge hairlines sit organically on the surrounding warm paper page.
pub const TEAR_PAD: f32 = 12.0;
/// How much of the sheet's foot rides down with the lower lip while the band opens: deeper than
/// the tear's deepest bite.
const TEAR_LIP: f32 = 10.0;

/// Warm pale rose base for `riso::screen_on` (run at point size with `grid = 0.5, specks = 0.0`
/// over `ink::PAPER`, then overprinted with 45° 4 pt halftone dots in `ROSE_DOT` at 38% alpha).
/// Measured post-grain average lands near `#F5D8CF` (`I10` ghost link contrast >= 4.55,
/// `RED_TEXT` lead contrast >= 5.25, `I12` espresso body contrast >= 12.2).
const ROSE_BASE: Rgb8 = (251, 228, 220);
const ROSE_DOT: Rgb8 = (214, 84, 62);
/// Vermilion riso red used on the alternating `o` and `s` letters of `Oops` (`S0` color theme).
const OOPS_RED: Rgb8 = (214, 72, 46);
/// Cut-paper sticker stock.
const STICKER_PAPER: Rgb8 = (255, 253, 251);
/// Warm dark umber for grounded cut-paper shadows.
const SHADOW_RGB: Rgb8 = (42, 10, 6);

/// One onboarding error band's copy and controls, at one moment of its opening or closing.
pub struct BandSpec<'a> {
    pub lead: &'a str,
    pub sentence: &'a str,
    /// The main button and its width; `None` in place of the button when the page draws it itself
    /// at `BandLaid::primary_at` (step 2, where the same Download button never leaves the page).
    pub primary: (Option<AnyElement>, f32),
    pub links: Vec<(AnyElement, f32)>,
    pub frame: BandFrame,
    /// Height of the problem said just before, while the band glides from it to this one.
    pub before_h: Option<f32>,
    /// Closing: the words fade with the paper and nothing is read out any more.
    pub alive: bool,
}

/// The band as drawn now.
pub struct BandLaid {
    pub el: Div,
    /// The strip of page being torn off it, to draw over everything else on the page.
    pub strip: Option<Div>,
    /// How much of its height shows now (`h` × how far it's open).
    pub shown_h: f32,
    /// Where the main button belongs, from the band's top left.
    pub primary_at: (f32, f32),
}

/// Where everything in the band goes, for its words, its buttons and the window's width.
#[derive(Clone, Copy, Debug)]
struct BandPlan {
    h: f32,
    sticker_h: f32,
    sticker_at: (f32, f32),
    text_at: (f32, f32),
    text_w: f32,
    lead_size: f32,
    /// Between the lead and the sentence.
    lead_gap: f32,
    primary_at: (f32, f32),
    links_at: (f32, f32),
    /// The quieter dots behind the words, left and right.
    words_x: (f32, f32),
}

/// Compact ghost buttons already carry 12 pt internal padding on each side, so a tight 6 pt
/// layout gap gives crisp ~30 pt visual separation without pulling links far left of the CTA.
const LINK_GAP: f32 = 6.0;

fn plan(lead: &str, sentence: &str, prim_w: f32, links: &[f32], col_x: f32, col_w: f32, compact: bool) -> BandPlan {
    let links_w: f32 = links.iter().sum::<f32>() + LINK_GAP * links.len().saturating_sub(1) as f32;
    if !compact {
        let sticker_h = 74.0f32;
        let sticker_w = sticker_w(sticker_h);
        let right_w = prim_w.max(links_w).max(120.0);
        let sticker_x = col_x + 2.0;
        let mid_x = (sticker_x + sticker_w + 16.0).max(col_x + 158.0);
        let mid_w = col_x + col_w - right_w - 22.0 - mid_x;
        // Too narrow for three columns: the stacked layout below.
        if mid_w >= 240.0 {
            // Lead font size adapts gently when a lead is long so it stays on a single crisp brush line.
            let lead_size = if brush_w(lead, 24.0) + 32.0 <= mid_w {
                24.0
            } else if brush_w(lead, 21.0) + 30.0 <= mid_w {
                21.0
            } else {
                19.0
            };
            let lead_gap = 4.0;
            let text_h = ringed_lead_h(lead_size) + lead_gap + body_h(sentence, mid_w);
            let right_h = if links.is_empty() { 34.0 } else { 34.0 + 10.0 + 26.0 };
            let h = (text_h + 14.0).max(right_h + 14.0).max(sticker_h + 12.0).max(92.0).ceil();
            let right_y = ((h - right_h) * 0.5).max(11.0);
            let right_edge = col_x + col_w;
            return BandPlan {
                h,
                sticker_h,
                sticker_at: (sticker_x, (h - sticker_h) * 0.5),
                text_at: (mid_x, ((h - text_h) * 0.5).max(8.0)),
                text_w: mid_w,
                lead_size,
                lead_gap,
                primary_at: (right_edge - prim_w, right_y),
                links_at: (right_edge - links_w, right_y + 34.0 + 10.0),
                words_x: (mid_x - 8.0, mid_x + mid_w + 8.0),
            };
        }
    }
    let sticker_h = 52.0f32;
    let text_x = col_x + sticker_w(sticker_h) + 12.0;
    let text_w = (col_x + col_w - text_x).max(160.0);
    let lead_size = if brush_w(lead, 20.0) + 28.0 <= text_w { 20.0 } else { 17.5 };
    let lead_gap = 3.0;
    let row1_h = (ringed_lead_h(lead_size) + lead_gap + body_h(sentence, text_w)).max(sticker_h);
    let same_row = prim_w + 10.0 + links_w <= col_w + 0.5;
    let row2_h = if links.is_empty() || same_row { 34.0 } else { 64.0 };
    let pad_y = 10.0f32;
    let btn_y = pad_y + row1_h + 10.0;
    BandPlan {
        h: (pad_y + row1_h + 10.0 + row2_h + pad_y).ceil(),
        sticker_h,
        sticker_at: (col_x, pad_y + (row1_h - sticker_h) * 0.5),
        text_at: (text_x, pad_y),
        text_w,
        lead_size,
        lead_gap,
        primary_at: (col_x, btn_y),
        // Primary button is 34 pt tall, compact ghost button is 26 pt tall: +3 pt aligns their baselines.
        links_at: if same_row { (col_x + prim_w + 10.0, btn_y + 3.0) } else { (col_x, btn_y + 38.0) },
        words_x: (text_x - 6.0, text_x + text_w + 6.0),
    }
}

/// How tall the band is once it's open.
pub fn band_h(lead: &str, sentence: &str, prim_w: f32, links: &[f32], col_x: f32, col_w: f32, compact: bool) -> f32 {
    plan(lead, sentence, prim_w, links, col_x, col_w, compact).h
}

/// Renders the unified full-width torn rose-wash band (`0..win_w`) with the centered Shy Bud +
/// `S0` Oops sticker on the left, ringed `?` + red-pen lead + espresso body text in the middle,
/// and the primary espresso dry-brush CTA + secondary ghost links on the right.
///
/// The caller places it at `x = 0, y = band_y`; the visual tear lips bleed `TEAR_PAD` above and
/// below. Everything on the sheet stays where it is while the band opens and closes: the page's
/// lower half makes room and a strip of it is torn off over it (`spec.frame`, played by
/// `setup_storyboard::Band`), so the only things that move are the strip, the lower lip with the
/// page under it, and the sticker settling.
pub fn error_band(spec: BandSpec<'_>, win_w: f32, col_x: f32, col_w: f32, compact: bool, scale: f32) -> BandLaid {
    let BandSpec { lead, sentence, primary: (prim_el, prim_w), links, frame, before_h, alive } = spec;
    let link_ws: Vec<f32> = links.iter().map(|(_, w)| *w).collect();
    let p = plan(lead, sentence, prim_w, &link_ws, col_x, col_w, compact);
    let still = frame == BandFrame::SHOWN;
    let full_h = mix(before_h.unwrap_or(p.h), p.h, frame.swap);
    // Whole pixels, so the lip and the page under it move as one piece.
    let shown_h = if still { p.h } else { (full_h * frame.open * scale).round() / scale };

    let faded = |e: AnyElement, a: f32| if a >= 1.0 { e } else { div().opacity(a).child(e).into_any_element() };
    let (lead_el, lead_h) = ringed_lead(lead, p.lead_size, scale);
    let (body_el, body_h) = wrapped_body(sentence, p.text_w);
    // The ring, and the last line's tails, are drawn a hair outside their box: room inside the clip.
    const RING_BLEED: f32 = 4.0;
    let msg_box = sized(p.text_w + RING_BLEED, lead_h + p.lead_gap + body_h + RING_BLEED)
        .overflow_hidden()
        .child(at(lead_el, RING_BLEED, 0.0))
        .child(at(body_el, RING_BLEED, lead_h + p.lead_gap));
    let msg_box = if alive {
        msg_box.id("setup-error-band").role(Role::Label).aria_label(format!("Oops. {lead}. {sentence}")).into_any_element()
    } else {
        msg_box.into_any_element()
    };

    let mut on_sheet: Vec<(AnyElement, f32, f32)> = Vec::with_capacity(4);
    let (sticker_el, pad_l, pad_t) = shy_bud_oops_sticker(p.sticker_h, frame.sticker_scale(), frame.sticker_turn(), scale);
    on_sheet.push((faded(sticker_el, frame.sticker_shows()), p.sticker_at.0 - pad_l, p.sticker_at.1 - pad_t));
    on_sheet.push((faded(msg_box, frame.words()), p.text_at.0 - RING_BLEED, p.text_at.1));
    if let Some(prim_el) = prim_el {
        on_sheet.push((faded(prim_el, frame.ink), p.primary_at.0, p.primary_at.1));
    }
    let (mut lx, ly) = p.links_at;
    for (el, w) in links {
        on_sheet.push((faded(el, frame.ink), lx, ly));
        lx += w + LINK_GAP;
    }

    let mut el = sized(win_w, shown_h);
    let mut strip = None;
    if still {
        el = el.child(at(torn_rose_band(win_w, p.h, p.words_x, scale), 0.0, -TEAR_PAD));
        for (e, x, y) in on_sheet {
            el = el.child(at(e, x, y));
        }
    } else {
        // The same printed sheet, never another one: as tall as the taller of the two problems
        // while one gives way to the other.
        let sheet_h = p.h.max(before_h.unwrap_or(0.0));
        let sheet = torn_rose_band_showing(win_w, sheet_h, shown_h, p.words_x, scale);
        // Uncovered as far as the rip has come: past it the page is still whole.
        let torn_w = if frame.rip >= 1.0 { win_w } else { (rip_x(frame.rip, win_w) * scale).round() / scale }.clamp(0.0, win_w);
        let sheet = sized(torn_w, shown_h + 2.0 * TEAR_PAD).overflow_hidden().child(at(sheet, 0.0, 0.0)).into_any_element();
        el = el.child(at(faded(sheet, frame.lips()), 0.0, -TEAR_PAD));
        // Clear of the lower lip's ragged edge.
        let clear = (shown_h - 4.0).max(0.0);
        let mut window = sized(torn_w, clear).overflow_hidden();
        for (e, x, y) in on_sheet {
            window = window.child(at(e, x, y));
        }
        el = el.child(at(window, 0.0, 0.0));
        if frame.open <= 0.0 {
            print_sticker_turns(p.sticker_h, scale);
            strip_prints(sheet_h, win_w, scale);
        }
        if frame.rip > 0.0 && frame.rip < 1.0 && shown_h > 1.0 {
            strip = Some(torn_strip(sheet_h, shown_h, frame.rip, frame.lips().min(frame.ink), win_w, scale));
        }
    }
    BandLaid { el, strip, shown_h, primary_at: p.primary_at }
}

/// Lead line height for `ringed_lead` at `size`.
fn ringed_lead_h(size: f32) -> f32 {
    brush(size).line.max(ring_d(size))
}

fn ring_d(size: f32) -> f32 {
    (size * 1.02).clamp(20.0, 25.0)
}

fn ringed_lead(words: &str, size: f32, scale: f32) -> (Div, f32) {
    let ts = brush(size);
    let lh = ts.line;
    let ring_d = ring_d(size);
    let q_size = (size * 0.84).clamp(16.0, 21.0);
    let q_ts = brush(q_size);
    let qw = brush_w("?", q_size);
    let mark = sized(ring_d, ring_d)
        .child(at(t("?", q_ts, hue::RED_TEXT), (ring_d - qw) * 0.5, (ring_d - q_ts.line) * 0.5))
        .child(at(crate::toast::brush_ring(ink::RED, 9, ring_d, ring_d, 1.0, scale), 0.0, 0.0));
    let h = lh.max(ring_d);
    let el = sized(0.0, h)
        .child(at(mark, 0.0, (h - ring_d) * 0.5))
        .child(at(t(words, ts, hue::RED_TEXT), ring_d + 7.0, (h - lh) * 0.5));
    (el, h)
}

const BODY_PITCH: f32 = 17.0;

/// Height of `wrapped_body` at `w`.
fn body_h(s: &str, w: f32) -> f32 {
    lines_h(wrap_lines(s, 12.5 * MONO_ADVANCE, w).len())
}

fn lines_h(n: usize) -> f32 {
    if n == 0 { 0.0 } else { (n - 1) as f32 * BODY_PITCH + body().line }
}

fn wrapped_body(s: &str, w: f32) -> (Div, f32) {
    let ts = body();
    let lines = wrap_lines(s, 12.5 * MONO_ADVANCE, w);
    let mut box_el = sized(w, 0.0);
    let mut y = 0.0;
    for line in &lines {
        box_el = box_el.child(at(t(line.clone(), ts, hue::I12), 0.0, y));
        y += BODY_PITCH;
    }
    let h = lines_h(lines.len());
    (box_el.h(z(h)), h)
}

fn is_unit_token(tok: &str) -> bool {
    let clean = tok.trim_end_matches(['.', ',', ';', ':', ')', ']']);
    matches!(clean, "B" | "KB" | "MB" | "GB" | "TB" | "ms" | "s" | "%")
}

fn ends_with_digit(tok: &str) -> bool {
    tok.chars().last().is_some_and(|c| c.is_ascii_digit())
}

/// Word-wraps `s` by visual monospace display columns (`parts::str_display_cols`, weighting
/// CJK/fullwidth/emoji at 2 columns and combining marks/ZWJ at 0), binds numbers to their units
/// (`3.1 GB.`, `5.3 GB`, `2 TB)`), and breaks overly long spaceless tokens cleanly on `/` or `\`
/// boundaries so nothing overflows into adjacent buttons.
fn wrap_lines(s: &str, advance: f32, w: f32) -> Vec<String> {
    use crate::parts::str_display_cols;
    let raw: Vec<&str> = s.split_whitespace().collect();
    if raw.is_empty() {
        return vec![];
    }
    let limit = (w / advance).floor().max(8.0) as usize;
    let mut words: Vec<String> = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        let tok = if i + 1 < raw.len() && ends_with_digit(raw[i]) && is_unit_token(raw[i + 1]) {
            let joined = format!("{} {}", raw[i], raw[i + 1]);
            i += 2;
            joined
        } else {
            let single = raw[i].to_string();
            i += 1;
            single
        };
        if str_display_cols(&tok) <= limit {
            words.push(tok);
        } else {
            split_long_token(&tok, limit, &mut words);
        }
    }

    let mut lines: Vec<String> = vec![];
    let mut cur = String::new();
    let mut cur_cols = 0usize;
    for word in &words {
        let w_cols = str_display_cols(word);
        let next = if cur.is_empty() { w_cols } else { cur_cols + 1 + w_cols };
        if !cur.is_empty() && next > limit {
            lines.push(std::mem::take(&mut cur));
            cur_cols = 0;
        }
        if !cur.is_empty() {
            cur.push(' ');
            cur_cols += 1;
        }
        cur.push_str(word);
        cur_cols += w_cols;
    }
    if !cur.is_empty() {
        lines.push(cur);
    }

    // Avoid a lone trailing word on the last line when pulling one word down still fits.
    if lines.len() >= 2
        && let Some(last) = lines.last()
        && !last.contains(' ')
        && let Some(prev) = lines.get(lines.len() - 2)
        && let Some((head, tail)) = prev.rsplit_once(' ')
    {
        // Don't split a bound number+unit pair (`3.1 GB.`) when pulling from the previous line.
        let prev_keeps_unit = head.split_whitespace().last().is_some_and(ends_with_digit) && is_unit_token(tail);
        if !prev_keeps_unit && str_display_cols(tail) + 1 + str_display_cols(last) <= limit {
            let merged = format!("{tail} {last}");
            let head = head.to_string();
            let n = lines.len();
            lines[n - 2] = head;
            lines[n - 1] = merged;
        }
    }
    lines
}

/// Splits a spaceless token wider than `limit` display columns into chunks `<= limit`, preferring
/// to break right after `/`, `\`, or `-` inside the latter half of the chunk without splitting
/// combining marks or ZWJ emoji sequences.
fn split_long_token(tok: &str, limit: usize, out: &mut Vec<String>) {
    let chars: Vec<char> = tok.chars().collect();
    let mut start = 0;
    while start < chars.len() {
        let mut end = start;
        let mut cols = 0usize;
        let mut after_zwj = false;
        while end < chars.len() {
            let c = chars[end];
            let cw = if c == '\u{200D}' {
                after_zwj = true;
                0
            } else if after_zwj {
                after_zwj = false;
                0
            } else {
                crate::parts::char_display_cols(c)
            };
            if cols + cw > limit && cols > 0 && cw > 0 {
                break;
            }
            cols += cw;
            end += 1;
        }
        if end >= chars.len() {
            out.push(chars[start..].iter().collect());
            break;
        }
        let min_sep = start + ((end - start) / 2).max(1);
        let cut = (min_sep..end)
            .rev()
            .find(|&idx| matches!(chars[idx], '/' | '\\' | '-'))
            .map(|idx| idx + 1)
            .unwrap_or(end);
        out.push(chars[start..cut].iter().collect());
        start = cut;
    }
}

/// Measures a compact ghost link width cleanly (for right-aligning ghost links inside the band).
pub fn ghost_link_w(label: &str) -> f32 {
    mono_w(label, caption().size, 0.0) + 24.0
}

// MARK: - Procedural Torn Rose-Wash Band (10D-6)

/// Cached full-width horizontal torn rose-wash band (`win_w × (band_h + 2*TEAR_PAD)`).
/// Width and word-zone bounds are quantized to 64 pt buckets (matching `setup_sky.rs`) and clipped
/// to `win_w`, so dragging the window edge never stalls the UI thread or fills the 64 MiB cache.
fn torn_rose_band(win_w: f32, band_h: f32, words_x: (f32, f32), scale: f32) -> AnyElement {
    let (img, bucket_w, total_h) = rose_print(win_w, band_h, words_x, scale);
    sized(win_w, total_h).overflow_hidden().child(at(printed(bucket_w, total_h, &img), 0.0, 0.0)).into_any_element()
}

/// The same print with only `shown_h` of it open: the sheet stays put under its upper lip, and
/// its last few points, with the lower lip, ride down with the page.
fn torn_rose_band_showing(win_w: f32, band_h: f32, shown_h: f32, words_x: (f32, f32), scale: f32) -> AnyElement {
    let (img, bucket_w, total_h) = rose_print(win_w, band_h, words_x, scale);
    // Deep enough for the tear's deepest bite; half each while there's less than that open.
    let lip = TEAR_LIP.min(shown_h * 0.5);
    let cut = ((TEAR_PAD + shown_h - lip) * scale).round() / scale;
    let bottom = shown_h + 2.0 * TEAR_PAD;
    sized(win_w, bottom)
        .child(at(sized(win_w, cut).overflow_hidden().child(at(printed(bucket_w, total_h, &img), 0.0, 0.0)), 0.0, 0.0))
        .child(at(
            sized(win_w, bottom - cut).overflow_hidden().child(at(printed(bucket_w, total_h, &img), 0.0, bottom - cut - total_h)),
            0.0,
            cut,
        ))
        .into_any_element()
}

/// The printed sheet, its width and its height: one print for each open height, however many
/// frames it takes to show it.
fn rose_print(win_w: f32, band_h: f32, words_x: (f32, f32), scale: f32) -> (riso::Img, f32, f32) {
    let total_h = band_h + 2.0 * TEAR_PAD;
    let bucket_w = ((win_w / 64.0).ceil() * 64.0).max(320.0);
    let wx0 = (words_x.0 / 64.0).floor().max(0.0) * 64.0;
    let wx1 = ((words_x.1 / 64.0).ceil() * 64.0).min(bucket_w);
    let plate = Plate { w: bucket_w, h: total_h, scale };
    let key = format!(
        "setup-err-rose-v3-{}-{}-{}-{}-{}",
        bucket_w as i32,
        band_h.round() as i32,
        wx0 as i32,
        wx1 as i32,
        (scale * 100.0).round() as i32
    );
    let img = riso::cached(key, &plate, || draw_torn_rose_band(&plate, bucket_w, band_h, (wx0, wx1), scale));
    (img, bucket_w, total_h)
}

fn smooth_noise(x: f32, cell: f32, seed: i64) -> f32 {
    let p = x / cell;
    let i = p.floor() as i64;
    let f = p - i as f32;
    let s = f * f * (3.0 - 2.0 * f);
    let n0 = rig::curve::noise(seed + i * 37) as f32;
    let n1 = rig::curve::noise(seed + (i + 1) * 37) as f32;
    n0 + (n1 - n0) * s
}

/// Organic hand-torn paper edge: long calm stretches mixed with occasional deeper bites and
/// fine cotton roughness (never an even sawtooth).
fn tear_y(x: f32, base_y: f32, seed: i64) -> f32 {
    let calm = smooth_noise(x, 42.0, seed) * 1.9 + smooth_noise(x, 89.0, seed + 101) * 1.3;
    let mid = smooth_noise(x, 15.0, seed + 307) * 0.95;
    // Occasional deeper bites only where a slow noise wave crosses a threshold.
    let bite_n = smooth_noise(x, 26.0, seed + 613);
    let bite = if bite_n.abs() > 0.44 {
        let excess = (bite_n.abs() - 0.44) / 0.56;
        bite_n.signum() * excess * excess * 4.4
    } else {
        0.0
    };
    let fibre = smooth_noise(x, 5.2, seed + 997) * 0.42;
    base_y + calm + mid + bite + fibre
}

fn draw_torn_rose_band(
    plate: &Plate,
    win_w: f32,
    band_h: f32,
    words_x: (f32, f32),
    scale: f32,
) -> Vec<u8> {
    let (pw, ph) = plate.px();
    let step_pt = 2.0f32;
    let n = (win_w / step_pt).ceil() as usize + 1;
    let mut top = Vec::with_capacity(n);
    let mut bot = Vec::with_capacity(n);
    for i in 0..n {
        let x = (i as f32 * step_pt).min(win_w);
        top.push((x, tear_y(x, TEAR_PAD, 911)));
        bot.push((x, tear_y(x, TEAR_PAD + band_h, 1373)));
    }

    // Lookup tear y at any point x cleanly for edge-density modulation.
    let sample_edge = |pts: &[(f32, f32)], x_pt: f32| -> f32 {
        let fi = (x_pt / step_pt).clamp(0.0, (pts.len() - 1) as f32);
        let i0 = fi.floor() as usize;
        let i1 = (i0 + 1).min(pts.len() - 1);
        let f = fi - i0 as f32;
        pts[i0].1 + (pts[i1].1 - pts[i0].1) * f
    };

    let mut pb = PathBuilder::new();
    pb.move_to(top[0].0, top[0].1);
    for &(x, y) in &top[1..] {
        pb.line_to(x, y);
    }
    for &(x, y) in bot.iter().rev() {
        pb.line_to(x, y);
    }
    pb.close();
    let band_path = pb.finish().unwrap();
    let band_mask = plate.fill(&band_path);

    // 1. Base riso wash: `screen_on` run at point size with ink `ROSE_BASE`, grid 0.5, specks 0,
    // scaled up onto device pixels so the screen grid stays visibly printed (never airbrushed).
    let pt_w = win_w.ceil().max(1.0) as usize;
    let pt_h = (band_h + 2.0 * TEAR_PAD).ceil().max(1.0) as usize;
    let base_screen = riso::screen_on(pt_w, pt_h, ROSE_BASE, 709, 0.5, 0.0, ink::PAPER);

    // Precompute per-column tear bounds in points for fast dot coverage calculation.
    let mut top_col = vec![TEAR_PAD; pw as usize];
    let mut bot_col = vec![TEAR_PAD + band_h; pw as usize];
    let inv_scale = 1.0 / scale.max(0.5);
    for x in 0..pw as usize {
        let x_pt = (x as f32 + 0.5) * inv_scale;
        top_col[x] = sample_edge(&top, x_pt);
        bot_col[x] = sample_edge(&bot, x_pt);
    }

    // 2. 45° riso halftone dots (4 pt pitch, `ROSE_DOT` at 38% alpha):
    //    - 18% dot coverage by default
    //    - 13% dot coverage behind the words (`words_x.0..words_x.1`)
    //    - gently raised toward the top and bottom torn edges (+5% within 11 pt)
    let pitch = 4.0f32;
    let mut out = vec![0u8; (pw * ph * 4) as usize];
    for y in 0..ph as usize {
        let y_pt = (y as f32 + 0.5) * inv_scale;
        let sy = (y_pt.floor() as usize).min(pt_h - 1);
        for x in 0..pw as usize {
            let idx = y * pw as usize + x;
            let cov = band_mask.data()[idx];
            if cov == 0 {
                continue;
            }
            let x_pt = (x as f32 + 0.5) * inv_scale;
            let sx = (x_pt.floor() as usize).min(pt_w - 1);
            let base = base_screen[sy * pt_w + sx];

            // Smoothstep word-zone factor (0 outside words, 1 inside words).
            let wl = ((x_pt - (words_x.0 - 16.0)) / 18.0).clamp(0.0, 1.0);
            let wr = (((words_x.1 + 16.0) - x_pt) / 18.0).clamp(0.0, 1.0);
            let s_in = wl * wl * (3.0 - 2.0 * wl) * wr * wr * (3.0 - 2.0 * wr);

            // Distance to nearest torn edge for subtle deckle-edge dot density lift.
            let d_edge = (y_pt - top_col[x]).min(bot_col[x] - y_pt).max(0.0);
            let edge_boost = ((1.0 - d_edge / 11.0).clamp(0.0, 1.0)).powi(2) * 0.055;

            let dot_cov = (0.18 - 0.05 * s_in + edge_boost).clamp(0.11, 0.25);
            let dot_r = pitch * (dot_cov / PI).sqrt();

            // 45° halftone lattice distance in points.
            let u = (x_pt + y_pt) * FRAC_1_SQRT_2;
            let v = (y_pt - x_pt) * FRAC_1_SQRT_2;
            let cu = (u / pitch).round() * pitch;
            let cv = (v / pitch).round() * pitch;
            let dist = (u - cu).hypot(v - cv);
            let aa = ((dot_r - dist) / 0.34 + 0.5).clamp(0.0, 1.0);

            let dot_a = 0.38 * aa;
            let r = (base.0 as f32 * (1.0 - dot_a) + ROSE_DOT.0 as f32 * dot_a).round() as u8;
            let g = (base.1 as f32 * (1.0 - dot_a) + ROSE_DOT.1 as f32 * dot_a).round() as u8;
            let b = (base.2 as f32 * (1.0 - dot_a) + ROSE_DOT.2 as f32 * dot_a).round() as u8;

            out[idx * 4] = r;
            out[idx * 4 + 1] = g;
            out[idx * 4 + 2] = b;
            out[idx * 4 + 3] = cov;
        }
    }

    // 3. Soft recessed inner shadow right under the top torn edge (plus whisper-light bottom rim),
    // clipped strictly inside `band_mask`.
    let mut sh_pm = Pixmap::new(pw, ph).unwrap();
    let tf = plate.transform();
    let mut top_sh = PathBuilder::new();
    top_sh.move_to(top[0].0, top[0].1 - 5.0);
    for &(x, y) in &top[1..] {
        top_sh.line_to(x, y - 5.0);
    }
    for &(x, y) in top.iter().rev() {
        top_sh.line_to(x, y + 3.2);
    }
    top_sh.close();
    if let Some(p) = top_sh.finish() {
        let mut paint = Paint::default();
        paint.set_color_rgba8(78, 34, 22, 54);
        paint.anti_alias = true;
        sh_pm.fill_path(&p, &paint, FillRule::Winding, tf, None);
    }
    let mut bot_sh = PathBuilder::new();
    bot_sh.move_to(bot[0].0, bot[0].1 - 1.8);
    for &(x, y) in &bot[1..] {
        bot_sh.line_to(x, y - 1.8);
    }
    for &(x, y) in bot.iter().rev() {
        bot_sh.line_to(x, y + 3.5);
    }
    bot_sh.close();
    if let Some(p) = bot_sh.finish() {
        let mut paint = Paint::default();
        paint.set_color_rgba8(78, 34, 22, 26);
        paint.anti_alias = true;
        sh_pm.fill_path(&p, &paint, FillRule::Winding, tf, None);
    }
    box_blur_rgba(sh_pm.data_mut(), pw as usize, ph as usize, (2.0 * scale).round().max(1.0) as usize);
    let mut sh_straight = unpremultiply(sh_pm.data());
    for (i, &cov) in band_mask.data().iter().enumerate() {
        let a = (sh_straight[i * 4 + 3] as u32 * cov as u32) / 255;
        sh_straight[i * 4 + 3] = a as u8;
    }
    riso::lay(&mut out, &sh_straight);

    // 4. Hand-torn cotton paper fibre lip + faint warm-grey outer ridge 2–3 pt outside the tear
    // so the white deckle edge reads visibly against warm paper `#FBF8F5`.
    let mut outer_pm = Pixmap::new(pw, ph).unwrap();
    let mut lip_pm = Pixmap::new(pw, ph).unwrap();
    for (pts, dir, seed_off) in [(&top, -1.0f32, 0i64), (&bot, 1.0f32, 701i64)] {
        let mut outer_stroke = PathBuilder::new();
        let mut lp = PathBuilder::new();
        lp.move_to(pts[0].0, pts[0].1);
        for &(x, y) in &pts[1..] {
            lp.line_to(x, y);
        }
        for &(x, y) in pts.iter().rev() {
            let fibre = 1.9 + (smooth_noise(x, 9.0, 1601 + seed_off) + 1.0) * 0.55;
            lp.line_to(x, y + dir * fibre);
        }
        lp.close();

        for (i, &(x, y)) in pts.iter().enumerate() {
            let ridge = 2.4 + (smooth_noise(x, 9.0, 1601 + seed_off) + 1.0) * 0.55;
            let ry = y + dir * ridge;
            if i == 0 {
                outer_stroke.move_to(x, ry);
            } else {
                outer_stroke.line_to(x, ry);
            }
        }
        if let Some(p) = outer_stroke.finish() {
            let mut paint = Paint::default();
            paint.set_color_rgba8(142, 128, 120, 62);
            paint.anti_alias = true;
            let st = Stroke { width: 1.0, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
            outer_pm.stroke_path(&p, &paint, &st, tf, None);
        }
        if let Some(p) = lp.finish() {
            let mut paint = Paint::default();
            paint.set_color_rgba8(255, 253, 250, 244);
            paint.anti_alias = true;
            lip_pm.fill_path(&p, &paint, FillRule::Winding, tf, None);
        }
    }
    riso::lay(&mut out, &unpremultiply(outer_pm.data()));
    riso::lay(&mut out, &unpremultiply(lip_pm.data()));

    out
}

// MARK: - The strip being torn off

/// Room round the strip's prints for its lift and its shadow.
const STRIP_PAD: f32 = 30.0;
/// The fold's print: the roll is `FOLD_AT` in from its left, over the edge of what's uncovered.
const FOLD_W: f32 = 64.0;
const FOLD_AT: f32 = 26.0;
/// How far the loose end climbs over its length: the hand pulls up and away.
const STRIP_CLIMB: f32 = 0.085;

/// Where the rip is (pt from the left) with `rip` of the strip off; past the right edge at 1.
fn rip_x(rip: f32, win_w: f32) -> f32 {
    rip * (win_w + FOLD_AT + 8.0)
}

/// The loose end at its longest.
fn strip_len(win_w: f32) -> f32 {
    if win_w < 760.0 { 132.0 } else { 196.0 }
}

/// The strip at one moment: its loose end folded over to the right of the rip, its shadow on the
/// page, and the roll where it's coming off. Three prints (made before anything moves), only slid
/// along, uncovered and drawn as tall as the band is so far.
fn torn_strip(band_h: f32, shown_h: f32, rip: f32, shows: f32, win_w: f32, scale: f32) -> Div {
    let (tail, fold, shade) = strip_prints(band_h, win_w, scale);
    let x = (rip_x(rip, win_w) * scale).round() / scale;
    let k = shown_h / band_h;
    let (h, pad) = ((band_h + 2.0 * STRIP_PAD) * k, STRIP_PAD * k);
    let long = strip_len(win_w);
    let len = x.min(long);
    // The loose end leaves from under the roll, so it starts level with the band however short.
    let from = 8.0;
    let tail_w = long + STRIP_PAD;
    let shown = (len + STRIP_PAD - from).max(0.0);
    let tail = sized(shown, h + 24.0)
        .overflow_hidden()
        .child(at(printed(tail_w, h, &tail), shown - tail_w, 12.0 + (long - len) * STRIP_CLIMB * k));
    sized(win_w, shown_h)
        .opacity(shows)
        // Soft enough to stretch with the loose end as it grows.
        .child(at(printed(tail_w * len / long, h, &shade), x + from, -pad))
        .child(at(tail, x + from, -pad - 12.0))
        .child(at(printed(FOLD_W, h, &fold), x - FOLD_AT, -pad))
}

fn strip_prints(band_h: f32, win_w: f32, scale: f32) -> (riso::Img, riso::Img, riso::Img) {
    let (h, long) = (band_h + 2.0 * STRIP_PAD, strip_len(win_w));
    let key = |part: &str| format!("setup-err-strip-{part}-v4-{}-{}-{}", band_h.round() as i32, long as i32, (scale * 100.0).round() as i32);
    let tail = Plate { w: long + STRIP_PAD, h, scale };
    let fold = Plate { w: FOLD_W, h, scale };
    (
        riso::cached(key("tail"), &tail, || draw_strip_tail(&tail, long, band_h, scale)),
        riso::cached(key("fold"), &fold, || draw_strip_fold(&fold, band_h, scale)),
        riso::cached(key("shade"), &tail, || draw_strip_shade(&tail, long, band_h, scale)),
    )
}

/// The back of the page: warmer than its face, in the same printed screen.
const PAPER_BACK: Rgb8 = (246, 234, 220);

fn closed_path(a: &[(f32, f32)], b: &[(f32, f32)]) -> Option<tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    pb.move_to(a[0].0, a[0].1);
    for &(x, y) in a[1..].iter().chain(b.iter().rev()) {
        pb.line_to(x, y);
    }
    pb.close();
    pb.finish()
}

/// A soft shadow of `path`'s shape, `a` dark, laid straight on `out`.
fn lay_shadow(out: &mut Vec<u8>, plate: &Plate, path: &tiny_skia::Path, a: u8, blur_pt: f32, scale: f32) {
    let (pw, ph) = plate.px();
    let mut pm = Pixmap::new(pw, ph).unwrap();
    let mut paint = Paint::default();
    paint.set_color_rgba8(SHADOW_RGB.0, SHADOW_RGB.1, SHADOW_RGB.2, a);
    paint.anti_alias = true;
    pm.fill_path(path, &paint, FillRule::Winding, plate.transform(), None);
    for _ in 0..2 {
        box_blur_rgba(pm.data_mut(), pw as usize, ph as usize, (blur_pt * scale).round().max(1.0) as usize);
    }
    riso::lay(out, &unpremultiply(pm.data()));
}

/// Paper's back printed inside `path`, darkened by `shade(x, y)` (0 none, 1 black).
fn lay_paper_back(out: &mut Vec<u8>, plate: &Plate, path: &tiny_skia::Path, scale: f32, shade: impl Fn(f32, f32) -> f32) {
    let (pw, ph) = plate.px();
    let mask = plate.fill(path);
    let (w, h) = (plate.w.ceil() as usize, plate.h.ceil() as usize);
    let screen = riso::screen_on(w, h, PAPER_BACK, 733, 0.5, 0.0, ink::PAPER);
    let mut px = vec![0u8; (pw * ph * 4) as usize];
    for y in 0..ph as usize {
        for x in 0..pw as usize {
            let i = y * pw as usize + x;
            let cov = mask.data()[i];
            if cov == 0 {
                continue;
            }
            let (xp, yp) = ((x as f32 + 0.5) / scale, (y as f32 + 0.5) / scale);
            let c = screen[(yp as usize).min(h - 1) * w + (xp as usize).min(w - 1)];
            // Shade is ink too: 45° dots that swell where it's darker, over a light even tone.
            let dark = shade(xp, yp).clamp(0.0, 0.9);
            let (u, v) = ((xp + yp) * FRAC_1_SQRT_2 / 3.0, (yp - xp) * FRAC_1_SQRT_2 / 3.0);
            let d = (u - u.round()).hypot(v - v.round());
            let dot = (((dark * 0.9 / PI).sqrt() - d) * 3.0 / 0.4 + 0.5).clamp(0.0, 1.0);
            let k = (dark * 0.42 + dot * 0.30 * dark.sqrt()).min(1.0);
            let to = |c: u8, ink: u8| (c as f32 * (1.0 - k) + ink as f32 * k).round() as u8;
            px[i * 4] = to(c.0, 132);
            px[i * 4 + 1] = to(c.1, 76);
            px[i * 4 + 2] = to(c.2, 48);
            px[i * 4 + 3] = cov;
        }
    }
    riso::lay(out, &px);
}

/// The white core showing along a torn edge: a ragged ribbon, `into` the paper, with the faintest
/// line outside it so it stands off a page of nearly the same white.
fn lay_fibre(out: &mut Vec<u8>, plate: &Plate, edge: &[(f32, f32)], into: (f32, f32), seed: i64) {
    let (pw, ph) = plate.px();
    let mut pm = Pixmap::new(pw, ph).unwrap();
    let mut paint = Paint::default();
    paint.anti_alias = true;
    let mut pb = PathBuilder::new();
    pb.move_to(edge[0].0, edge[0].1);
    for &(x, y) in &edge[1..] {
        pb.line_to(x, y);
    }
    if let Some(p) = pb.finish() {
        paint.set_color_rgba8(120, 96, 82, 96);
        let st = Stroke { width: 1.5, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
        pm.stroke_path(&p, &paint, &st, plate.transform(), None);
    }
    let inner: Vec<_> = edge
        .iter()
        .map(|&(x, y)| {
            let along = x + y;
            let deep = 2.4 + smooth_noise(along, 11.0, seed) * 1.3 + smooth_noise(along, 3.6, seed + 77) * 0.7;
            (x + into.0 * deep, y + into.1 * deep)
        })
        .collect();
    if let Some(p) = closed_path(edge, &inner) {
        paint.set_color_rgba8(255, 253, 250, 250);
        pm.fill_path(&p, &paint, FillRule::Winding, plate.transform(), None);
    }
    riso::lay(out, &unpremultiply(pm.data()));
}

/// The loose end, face down, from the roll (left) to where it first came away (right).
fn draw_strip_tail(plate: &Plate, long: f32, band_h: f32, scale: f32) -> Vec<u8> {
    let (pw, ph) = plate.px();
    let mut out = vec![0u8; (pw * ph * 4) as usize];
    let climb = |x: f32| -x * STRIP_CLIMB;
    let n = (long / 2.0) as usize;
    let xs = |i: usize| i as f32 * long / n as f32;
    // It comes nearer as it lifts: a touch taller at the far end.
    let top: Vec<_> = (0..=n).map(|i| (xs(i), tear_y(xs(i), STRIP_PAD + climb(xs(i)) - xs(i) * 0.012, 421))).collect();
    let bot: Vec<_> = (0..=n).map(|i| (xs(i), tear_y(xs(i), STRIP_PAD + band_h + climb(xs(i)) + xs(i) * 0.018, 557))).collect();
    let (a, b) = (top[n].1, bot[n].1);
    let m = ((b - a) / 2.0) as usize;
    let end: Vec<_> = (0..=m)
        .map(|i| {
            let k = i as f32 / m as f32;
            let y = a + (b - a) * k;
            (long - 5.0 + (tear_y(y * 1.7, 0.0, 283) * 1.9 - k * 11.0).clamp(-19.0, 5.0), y)
        })
        .collect();
    // The long edges stop where the end was torn across.
    let top: Vec<_> = top.into_iter().filter(|p| p.0 < end[0].0).chain([end[0]]).collect();
    let bot: Vec<_> = bot.into_iter().filter(|p| p.0 < end[m].0).chain([end[m]]).collect();
    let mut lower: Vec<_> = bot.clone();
    lower.extend(end.iter().rev().copied());
    let Some(path) = closed_path(&top, &lower) else { return out };
    lay_paper_back(&mut out, plate, &path, scale, |x, _| {
        // Two slow bends in it, and darker where it goes back under the roll.
        0.10 + 0.13 * (x * 0.045 + 0.5).sin().max(0.0) + 0.34 * (1.0 - x / 34.0).clamp(0.0, 1.0)
    });
    lay_fibre(&mut out, plate, &top, (0.0, 1.0), 1811);
    lay_fibre(&mut out, plate, &bot, (0.0, -1.0), 1907);
    lay_fibre(&mut out, plate, &end, (-1.6, 0.0), 2011);
    out
}

/// The loose end's shadow, flat on the page: nothing at the roll, and further out from under the
/// paper the higher that's lifted.
fn draw_strip_shade(plate: &Plate, long: f32, band_h: f32, scale: f32) -> Vec<u8> {
    let (pw, ph) = plate.px();
    let mut out = vec![0u8; (pw * ph * 4) as usize];
    let (y0, y1) = (STRIP_PAD + 5.0, STRIP_PAD + band_h + 4.0);
    let n = 24;
    // Torn across like the end that throws it, a little behind and below.
    let end: Vec<_> = (0..=n)
        .map(|i| {
            let k = i as f32 / n as f32;
            let y = y0 + (y1 - y0) * k;
            (long + 1.0 + (tear_y(y * 1.7, 0.0, 283) * 1.9 - k * 11.0).clamp(-19.0, 5.0), y)
        })
        .collect();
    let mut lower = vec![(0.0, STRIP_PAD + band_h - 5.0)];
    lower.extend(end.iter().rev().copied());
    if let Some(p) = closed_path(&[(0.0, STRIP_PAD + 8.0), end[0]], &lower) {
        lay_shadow(&mut out, plate, &p, 58, 3.4, scale);
    }
    out
}

/// The roll where the strip is coming off the page, with its shadow on what it has uncovered.
fn draw_strip_fold(plate: &Plate, band_h: f32, scale: f32) -> Vec<u8> {
    let (pw, ph) = plate.px();
    let mut out = vec![0u8; (pw * ph * 4) as usize];
    const ROLL: f32 = 24.0;
    let (y0, y1) = (STRIP_PAD - 1.0, STRIP_PAD + band_h + 1.0);
    let n = ((y1 - y0) / 2.0) as usize;
    let at_y = |i: usize| y0 + (y1 - y0) * i as f32 / n as f32;
    // Paper under a pull leans and bows; it's never a ruled line.
    let lean = |y: f32| (y - y0) / (y1 - y0) * -7.0 + ((y - y0) / (y1 - y0) * PI).sin() * 3.0 + smooth_noise(y, 21.0, 67) * 1.2;
    let left: Vec<_> = (0..=n).map(|i| (FOLD_AT - 5.0 + lean(at_y(i)), at_y(i))).collect();
    let right: Vec<_> = (0..=n).map(|i| (FOLD_AT - 5.0 + ROLL + lean(at_y(i)) * 0.6 + smooth_noise(at_y(i), 13.0, 71), at_y(i) - 2.0)).collect();
    let Some(path) = closed_path(&left, &right) else { return out };
    if let Some(p) = closed_path(&left.iter().map(|p| (p.0 - 8.0, p.1 + 1.5)).collect::<Vec<_>>(), &left.iter().map(|p| (p.0 + 6.0, p.1 + 1.5)).collect::<Vec<_>>()) {
        lay_shadow(&mut out, plate, &p, 96, 2.8, scale);
    }
    // Its far side, over the loose end.
    if let Some(p) = closed_path(&right.iter().map(|p| (p.0 - 4.0, p.1)).collect::<Vec<_>>(), &right.iter().map(|p| (p.0 + 3.5, p.1 + 1.0)).collect::<Vec<_>>()) {
        lay_shadow(&mut out, plate, &p, 70, 1.6, scale);
    }
    lay_paper_back(&mut out, plate, &path, scale, |x, y| {
        // A cylinder lit from above left: bright a third of the way round, dark as it tucks under.
        let u = ((x - (FOLD_AT - 5.0 + lean(y))) / ROLL).clamp(0.0, 1.0);
        if u < 0.34 { 0.30 * (1.0 - u / 0.34) } else { 0.62 * ((u - 0.34) / 0.66).powf(1.5) }
    });
    let ends = |i: usize| vec![left[i], ((left[i].0 + right[i].0) * 0.5, (left[i].1 + right[i].1) * 0.5 - if i == 0 { 2.5 } else { -2.5 }), right[i]];
    lay_fibre(&mut out, plate, &ends(0), (0.0, 0.8), 2203);
    lay_fibre(&mut out, plate, &ends(n), (0.0, -0.8), 2309);
    out
}

// MARK: - Shy Bud + S0 Oops Cut-Paper Sticker

/// Cached `S8` (Shy Bud, 11° lean) + `S0` (espresso + vermilion-red-with-espresso-outline +
/// off-register pink `Oops`) die-cut paper sticker.
///
/// Renders into a generously padded plate (`+5 pt` top/left/right, `+12 pt` bottom) so the
/// grounded dual-layer drop shadow NEVER clips against the plate border. Returns
/// `(el, pad_left, pad_top)`, the logical sticker being `sticker_w(h)` × `h`.
///
/// `k` and `turn` (degrees) are the sticker on its way down onto the sheet: the same print drawn
/// a little bigger, about its own middle, from one of the `STICKER_TURNS` prints of it turned.
fn shy_bud_oops_sticker(target_h: f32, k: f32, turn: f32, scale: f32) -> (AnyElement, f32, f32) {
    let step = turn_step(turn);
    if k == 1.0 && step == 0 {
        let (img, full_w, full_h, pad_l, pad_t) = sticker_print(target_h, scale);
        return (printed(full_w, full_h, &img), pad_l, pad_t);
    }
    let (_, _, _, pad_l, pad_t) = sticker_print(target_h, scale);
    let (img, w, h) = sticker_turned(target_h, step, scale);
    // Grown about its middle, inside a box that stays the same size.
    let grown = at(printed(w * k, h * k, &img), (w - w * k) * 0.5, (h - h * k) * 0.5);
    (sized(w, h).child(grown).into_any_element(), pad_l + TURN_PAD, pad_t + TURN_PAD)
}

fn sticker_w(target_h: f32) -> f32 {
    (156.0 * (target_h / 74.0)).round()
}

fn sticker_print(target_h: f32, scale: f32) -> (riso::Img, f32, f32, f32, f32) {
    let k = target_h / 74.0;
    let h = target_h.round();
    let pad_l = (5.0 * k).ceil();
    let pad_r = (5.0 * k).ceil();
    let pad_t = (5.0 * k).ceil();
    let pad_b = (12.0 * k).ceil();
    let full_w = sticker_w(target_h) + pad_l + pad_r;
    let full_h = h + pad_t + pad_b;
    let plate = Plate { w: full_w, h: full_h, scale };
    let key = format!("setup-err-sticker-s8s0-v2-{}-{}", h as i32, (scale * 100.0).round() as i32);
    let img = riso::cached(key, &plate, || {
        draw_shy_bud_oops_sticker(&plate, h, k, pad_l, pad_t, scale)
    });
    (img, full_w, full_h, pad_l, pad_t)
}

/// GPUI can't turn a picture, so the sticker's few degrees of settling are eight prints made once
/// (half a degree apart: under a pixel at its edge), all before the band starts to move.
const STICKER_TURNS: i32 = 8;
/// Room around a turned print for its corners.
const TURN_PAD: f32 = 7.0;

fn turn_step(turn: f32) -> i32 {
    let full = crate::setup_storyboard::STICKER_TURN_DEG;
    ((turn / full * STICKER_TURNS as f32).round() as i32).clamp(0, STICKER_TURNS)
}

fn print_sticker_turns(target_h: f32, scale: f32) {
    for step in 0..=STICKER_TURNS {
        sticker_turned(target_h, step, scale);
    }
}

fn sticker_turned(target_h: f32, step: i32, scale: f32) -> (riso::Img, f32, f32) {
    let (flat, full_w, full_h, _, _) = sticker_print(target_h, scale);
    let (w, h) = (full_w + 2.0 * TURN_PAD, full_h + 2.0 * TURN_PAD);
    let plate = Plate { w, h, scale };
    let key = format!("setup-err-sticker-turn-{}-{step}-{}", target_h.round() as i32, (scale * 100.0).round() as i32);
    let img = riso::cached_bgra(key, &plate, || {
        let (pw, ph) = plate.px();
        let size = flat.size(0);
        let (fw, fh) = (size.width.0 as u32, size.height.0 as u32);
        let mut src = Pixmap::new(fw, fh).unwrap();
        for (d, s) in src.data_mut().chunks_exact_mut(4).zip(flat.as_bytes(0).unwrap_or_default().chunks_exact(4)) {
            let a = s[3] as u32;
            for i in 0..3 {
                d[i] = ((s[i] as u32 * a + 127) / 255) as u8;
            }
            d[3] = s[3];
        }
        let deg = crate::setup_storyboard::STICKER_TURN_DEG * step as f32 / STICKER_TURNS as f32;
        let pad = (TURN_PAD * scale).round();
        let turn = Transform::from_rotate_at(deg, pw as f32 * 0.5, ph as f32 * 0.5).pre_translate(pad, pad);
        let paint = PixmapPaint { quality: FilterQuality::Bicubic, ..PixmapPaint::default() };
        let mut out = Pixmap::new(pw, ph).unwrap();
        out.draw_pixmap(0, 0, src.as_ref(), &paint, turn, None);
        unpremultiply(out.data())
    });
    (img, w, h)
}

fn draw_shy_bud_oops_sticker(
    plate: &Plate,
    logical_h: f32,
    k: f32,
    pad_l: f32,
    pad_t: f32,
    scale: f32,
) -> Vec<u8> {
    let (pw, ph) = plate.px();
    let mut art = vec![0u8; (pw * ph * 4) as usize];

    // 1. Left: Iris's native closed bud (`rig::draw_rig_gazed_at`), ground earth trimmed with a
    // soft rounded taper at the stem/leaf foot so no flat cut shows, leaning shyly (+11°) toward Oops.
    let rig_sz = 64.0 * k;
    let rig_k = rig_sz / 92.0;
    let rw = (rig::CANVAS.0 as f32 * rig_k).ceil().max(1.0);
    let rh = (rig::CANVAS.1 as f32 * rig_k).ceil().max(1.0);
    let bud_plate = Plate { w: rw, h: rh, scale };
    let (bpw, bph) = bud_plate.px();
    let clock = RigClock {
        now: 1000.0,
        arrived: Some(995.0),
        bloomed: None,
        wilted: None,
        full: false,
        replaced: false,
        bloom_open: Some(0.0),
    };
    let mut bud_rgba = rig::draw_rig_gazed_at(&clock, (0.72, 0.12), None, rig_sz, scale, bpw, bph);

    // Trim the ground puddle below `rig::BASE.1 - 3.5` and round off the cut bottom of stem/leaf.
    let foot_px = ((rig::BASE.1 as f32 - 3.5) * rig_k * scale).round().clamp(0.0, bph as f32) as usize;
    for y in foot_px..bph as usize {
        for x in 0..bpw as usize {
            bud_rgba[(y * bpw as usize + x) * 4 + 3] = 0;
        }
    }
    let round_band = (3.5 * k * scale).round().max(2.0) as usize;
    let y0_round = foot_px.saturating_sub(round_band);
    for y in y0_round..foot_px {
        // Shrink opaque horizontal runs slightly near the very bottom row to round off flat ends.
        let t = (y - y0_round) as f32 / round_band.max(1) as f32; // 0..1 toward bottom
        let inset = (t * t * 2.2 * k * scale).round() as usize;
        if inset == 0 {
            continue;
        }
        let mut runs: Vec<(usize, usize)> = Vec::new();
        let mut x = 0usize;
        while x < bpw as usize {
            if bud_rgba[(y * bpw as usize + x) * 4 + 3] >= 24 {
                let s = x;
                while x < bpw as usize && bud_rgba[(y * bpw as usize + x) * 4 + 3] >= 24 {
                    x += 1;
                }
                runs.push((s, x));
            } else {
                x += 1;
            }
        }
        for (s, e) in runs {
            let cut = inset.min((e - s) / 2);
            for cx in s..(s + cut) {
                bud_rgba[(y * bpw as usize + cx) * 4 + 3] = 0;
            }
            for cx in (e - cut)..e {
                bud_rgba[(y * bpw as usize + cx) * 4 + 3] = 0;
            }
        }
    }

    if let Some((min_x, min_y, max_x, max_y)) = alpha_bounds(&bud_rgba, bpw as usize, bph as usize) {
        let cw = (max_x - min_x + 1) as u32;
        let ch = (max_y - min_y + 1) as u32;
        let mut bud_crop = Pixmap::new(cw, ch).unwrap();
        let dst = bud_crop.data_mut();
        for y in 0..ch as usize {
            for x in 0..cw as usize {
                let si = ((min_y + y) * bpw as usize + (min_x + x)) * 4;
                let di = (y * cw as usize + x) * 4;
                let a = bud_rgba[si + 3] as u32;
                dst[di] = ((bud_rgba[si] as u32 * a + 127) / 255) as u8;
                dst[di + 1] = ((bud_rgba[si + 1] as u32 * a + 127) / 255) as u8;
                dst[di + 2] = ((bud_rgba[si + 2] as u32 * a + 127) / 255) as u8;
                dst[di + 3] = a as u8;
            }
        }
        let target_bud_h = 54.0 * k * scale;
        let s = target_bud_h / ch.max(1) as f32;
        let mut bud_layer = Pixmap::new(pw, ph).unwrap();
        let cx = cw as f32 * 0.5;
        let cy = ch as f32 * 0.5;
        let dest_x = (pad_l + 27.5 * k) * scale;
        let dest_y = (pad_t + logical_h * 0.50) * scale;
        let xform = Transform::from_translate(dest_x, dest_y)
            .pre_rotate(11.0)
            .pre_scale(s, s)
            .pre_translate(-cx, -cy);
        bud_layer.draw_pixmap(
            0,
            0,
            bud_crop.as_ref(),
            &PixmapPaint { quality: FilterQuality::Bilinear, ..Default::default() },
            xform,
            None,
        );
        riso::lay(&mut art, &unpremultiply(bud_layer.data()));
    }

    // 2. Right: "Oops" in bundled Knewave with S0's exact alternating color theme:
    //    - Off-register pink plate behind all 4 letters
    //    - 'O' & 'p': riso-printed espresso
    //    - 'o' & 's': riso-printed vermilion red + crisp espresso outline
    let font_size = 41.5 * k;
    let chars: [(&str, f32, f32, bool); 4] = [
        ("O", -5.5, 0.0, false),
        ("o", 3.0, 2.0 * k, true),
        ("p", -4.5, -0.5 * k, false),
        ("s", 5.0, 1.0 * k, true),
    ];
    let base_y = pad_t + logical_h * 0.67;
    let mut cursor_x = pad_l + 48.0 * k;
    let mut glyphs: Vec<(tiny_skia::Path, bool)> = Vec::with_capacity(4);
    for (ch, tilt_deg, dy, is_red) in chars {
        if let Some(raw) = raster::text_path(letters::KNEWAVE, font_size, ch, cursor_x, base_y + dy, 0.0) {
            let b = raw.bounds();
            let cx = (b.left() + b.right()) * 0.5;
            let cy = (b.top() + b.bottom()) * 0.5;
            let rot = Transform::from_rotate_at(tilt_deg, cx, cy);
            let path = raw.clone().transform(rot).unwrap_or(raw);
            let adv = (b.width() * 0.87).max(16.0 * k);
            cursor_x += adv;
            glyphs.push((path, is_red));
        }
    }

    // 2a. Off-register Pink plate shifted up-left behind all letters.
    let mut pink_mask = Mask::new(pw, ph).unwrap();
    let pink_tf = plate.transform().pre_translate(-2.9 * k, -1.7 * k);
    for (path, _) in &glyphs {
        pink_mask.fill_path(path, FillRule::Winding, true, pink_tf);
    }
    let pink_layer = riso::print(plate, ink::PINK, 311, &pink_mask, 0.96);
    riso::lay(&mut art, &pink_layer);

    // 2b. Alternating letter fills + espresso outline on the red letters.
    let tf = plate.transform();
    let stroke = Stroke {
        width: 2.3 * k,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    };
    for (idx, (path, is_red)) in glyphs.iter().enumerate() {
        let mut m = Mask::new(pw, ph).unwrap();
        m.fill_path(path, FillRule::Winding, true, tf);
        let fill_rgb = if *is_red { OOPS_RED } else { ink::INK };
        let printed_letter = riso::print(plate, fill_rgb, 419 + idx as i64 * 17, &m, 0.98);
        riso::lay(&mut art, &printed_letter);
        if *is_red {
            let mut rim = Pixmap::new(pw, ph).unwrap();
            let mut paint = Paint::default();
            paint.set_color_rgba8(ink::INK.0, ink::INK.1, ink::INK.2, 248);
            paint.anti_alias = true;
            rim.stroke_path(path, &paint, &stroke, tf, None);
            riso::lay(&mut art, &unpremultiply(rim.data()));
        }
    }

    // 3. Unified smooth cut-paper die-cut halo around (bud + Oops), plus grounded drop shadows.
    let halo_r = (4.8 * k * scale).round().max(3.0) as i32;
    let sticker_alpha = dilate_alpha(&art, pw as usize, ph as usize, halo_r);
    let mut out = vec![0u8; (pw * ph * 4) as usize];

    for (dy_pt, blur_pt, op) in [(1.0f32, 1.1f32, 0.36f32), (4.2f32, 4.0f32, 0.21f32)] {
        let mut sh = vec![0u8; (pw * ph * 4) as usize];
        let dy_px = (dy_pt * k * scale).round() as i32;
        for y in 0..ph as i32 {
            let sy = y - dy_px;
            if sy < 0 || sy >= ph as i32 {
                continue;
            }
            for x in 0..pw as usize {
                let a = sticker_alpha[sy as usize * pw as usize + x];
                if a == 0 {
                    continue;
                }
                let di = (y as usize * pw as usize + x) * 4;
                let pa = ((a as f32 * op).round().clamp(0.0, 255.0)) as u8;
                sh[di] = ((SHADOW_RGB.0 as u32 * pa as u32 + 127) / 255) as u8;
                sh[di + 1] = ((SHADOW_RGB.1 as u32 * pa as u32 + 127) / 255) as u8;
                sh[di + 2] = ((SHADOW_RGB.2 as u32 * pa as u32 + 127) / 255) as u8;
                sh[di + 3] = pa;
            }
        }
        box_blur_rgba(&mut sh, pw as usize, ph as usize, (blur_pt * k * scale).round().max(1.0) as usize);
        riso::lay(&mut out, &unpremultiply(&sh));
    }

    let mut paper = vec![0u8; (pw * ph * 4) as usize];
    for i in 0..(pw as usize * ph as usize) {
        let a = sticker_alpha[i];
        if a == 0 {
            continue;
        }
        let edge = a < 215;
        let rgb = if edge { (222, 212, 206) } else { STICKER_PAPER };
        paper[i * 4] = rgb.0;
        paper[i * 4 + 1] = rgb.1;
        paper[i * 4 + 2] = rgb.2;
        paper[i * 4 + 3] = a;
    }
    riso::lay(&mut out, &paper);
    riso::lay(&mut out, &art);
    out
}

// MARK: - Red Dry-Brush Strike (Step 3 Shortcut Taken)

/// Frayed dry-brush red strike-through printed through Iris's riso screen (`toast::dry_brush_stroke_rgba`),
/// tilted ~1.5° across taken shortcut keycaps on Step 3 ("every cross a dry brush").
/// `shown`: how much of it the brush has pulled across so far, from the left.
pub fn red_brush_strike(w: f32, h: f32, seed: i64, shown: f32, scale: f32) -> AnyElement {
    let plate = Plate { w, h, scale };
    let key = format!("setup-err-dry-strike-v2-{}-{}-{}", w.round() as i32, h.round() as i32, seed);
    let img = riso::cached(key, &plate, || {
        // ~1.5° gentle upward-right tilt across the keycaps with frayed ends and bristle streaks.
        let pad = 4.0f32.min(h * 0.4);
        let lo = pad;
        let hi = (h - pad).max(lo);
        let tilt_dy = (w * 0.026).clamp(1.6, 3.8);
        let a = [2.0, (h * 0.5 + tilt_dy * 0.5).clamp(lo, hi)];
        let b = [(w - 2.0).max(8.0), (h * 0.5 - tilt_dy * 0.5).clamp(lo, hi)];
        crate::toast::dry_brush_stroke_rgba(ink::RED, seed, a, b, 4.6, 0.38, &plate)
    });
    if shown >= 1.0 {
        return printed(w, h, &img);
    }
    sized((w * shown).max(0.5), h).overflow_hidden().child(at(printed(w, h, &img), 0.0, 0.0)).into_any_element()
}

// MARK: - Pixel Utilities

fn unpremultiply(premul: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; premul.len()];
    for (src, dst) in premul.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
        let a = src[3] as u32;
        if a == 0 {
            continue;
        }
        dst[0] = ((src[0] as u32 * 255 + a / 2) / a).min(255) as u8;
        dst[1] = ((src[1] as u32 * 255 + a / 2) / a).min(255) as u8;
        dst[2] = ((src[2] as u32 * 255 + a / 2) / a).min(255) as u8;
        dst[3] = a as u8;
    }
    out
}

fn alpha_bounds(rgba: &[u8], w: usize, h: usize) -> Option<(usize, usize, usize, usize)> {
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (w, h, 0usize, 0usize);
    let mut any = false;
    for y in 0..h {
        for x in 0..w {
            if rgba[(y * w + x) * 4 + 3] >= 16 {
                any = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    any.then_some((min_x, min_y, max_x, max_y))
}

/// Circular-disk dilation of straight RGBA alpha channel, followed by a 1px soften pass so the
/// cut-paper silhouette wraps thin stems and bold letters uniformly without jagged stairsteps.
fn dilate_alpha(rgba: &[u8], w: usize, h: usize, radius: i32) -> Vec<u8> {
    let mut offsets: Vec<(i32, i32)> = Vec::new();
    let r2 = radius * radius;
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            if dx * dx + dy * dy <= r2 {
                offsets.push((dx, dy));
            }
        }
    }
    let mut dil = vec![0u8; w * h];
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let a = rgba[(y as usize * w + x as usize) * 4 + 3];
            if a < 28 {
                continue;
            }
            for &(dx, dy) in &offsets {
                let nx = x + dx;
                let ny = y + dy;
                if nx >= 0 && nx < w as i32 && ny >= 0 && ny < h as i32 {
                    let slot = &mut dil[ny as usize * w + nx as usize];
                    if a > *slot {
                        *slot = a;
                    }
                }
            }
        }
    }
    let mut smooth = vec![0u8; w * h];
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let mut sum = 0u32;
            let mut cnt = 0u32;
            for dy in -1..=1 {
                let ny = y + dy;
                if ny < 0 || ny >= h as i32 {
                    continue;
                }
                for dx in -1..=1 {
                    let nx = x + dx;
                    if nx < 0 || nx >= w as i32 {
                        continue;
                    }
                    sum += dil[ny as usize * w + nx as usize] as u32;
                    cnt += 1;
                }
            }
            smooth[y as usize * w + x as usize] = (sum / cnt.max(1)) as u8;
        }
    }
    smooth
}

/// O(1)-per-pixel 2-pass separable running-sum box blur over premultiplied RGBA buffers.
fn box_blur_rgba(buf: &mut [u8], w: usize, h: usize, r: usize) {
    if r == 0 || w == 0 || h == 0 {
        return;
    }
    let mut tmp = vec![0u8; buf.len()];
    let ri = r as isize;
    let wi = w as isize;
    let hi = h as isize;
    let win = (2 * r + 1) as u32;
    for _ in 0..2 {
        // Horizontal sliding-sum pass.
        for y in 0..h {
            let row = y * w;
            let mut acc = [0u32; 4];
            for dx in -ri..=ri {
                let sx = dx.clamp(0, wi - 1) as usize;
                let idx = (row + sx) * 4;
                for c in 0..4 {
                    acc[c] += buf[idx + c] as u32;
                }
            }
            for x in 0..w {
                let out = (row + x) * 4;
                for c in 0..4 {
                    tmp[out + c] = (acc[c] / win) as u8;
                }
                let old_x = (x as isize - ri).clamp(0, wi - 1) as usize;
                let new_x = (x as isize + ri + 1).clamp(0, wi - 1) as usize;
                let old_i = (row + old_x) * 4;
                let new_i = (row + new_x) * 4;
                for c in 0..4 {
                    acc[c] = acc[c] + buf[new_i + c] as u32 - buf[old_i + c] as u32;
                }
            }
        }
        // Vertical sliding-sum pass.
        for x in 0..w {
            let mut acc = [0u32; 4];
            for dy in -ri..=ri {
                let sy = dy.clamp(0, hi - 1) as usize;
                let idx = (sy * w + x) * 4;
                for c in 0..4 {
                    acc[c] += tmp[idx + c] as u32;
                }
            }
            for y in 0..h {
                let out = (y * w + x) * 4;
                for c in 0..4 {
                    buf[out + c] = (acc[c] / win) as u8;
                }
                let old_y = (y as isize - ri).clamp(0, hi - 1) as usize;
                let new_y = (y as isize + ri + 1).clamp(0, hi - 1) as usize;
                let old_i = (old_y * w + x) * 4;
                let new_i = (new_y * w + x) * 4;
                for c in 0..4 {
                    acc[c] = acc[c] + tmp[new_i + c] as u32 - tmp[old_i + c] as u32;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_lines_keeps_numbers_and_units_together() {
        let msg = "The model needs 5.3 GB free, and Samsung T7 has 3.1 GB. Free up some space there, or choose another place.";
        for width in [320.0f32, 360.0, 410.0, 440.0, 480.0] {
            let lines = wrap_lines(msg, 12.5 * MONO_ADVANCE, width);
            for line in &lines {
                assert!(
                    !line.ends_with("3.1") && !line.ends_with("5.3"),
                    "width {width} split figure from unit: {lines:?}"
                );
                assert!(
                    !line.starts_with("GB"),
                    "width {width} orphaned unit onto next line: {lines:?}"
                );
            }
        }
    }

    #[test]
    fn wrap_lines_counts_chars_not_utf8_bytes() {
        let ascii = "Model saved on Melanies Extreme SSD right here.";
        let accented = "Model saved on Mélanié’s Extrême SSD right here.";
        // Both strings have nearly identical character counts despite multibyte UTF-8 glyphs.
        let a_lines = wrap_lines(ascii, 12.5 * MONO_ADVANCE, 380.0);
        let u_lines = wrap_lines(accented, 12.5 * MONO_ADVANCE, 380.0);
        assert_eq!(a_lines.len(), u_lines.len(), "accented={u_lines:?} ascii={a_lines:?}");
    }

    #[test]
    fn sticker_shadow_is_never_clipped_at_plate_borders() {
        for h in [74.0f32, 52.0] {
            let k = h / 74.0;
            let w = (156.0 * k).round();
            let pad_l = (5.0 * k).ceil();
            let pad_r = (5.0 * k).ceil();
            let pad_t = (5.0 * k).ceil();
            let pad_b = (12.0 * k).ceil();
            let plate = Plate { w: w + pad_l + pad_r, h: h + pad_t + pad_b, scale: 2.0 };
            let rgba = draw_shy_bud_oops_sticker(&plate, h, k, pad_l, pad_t, 2.0);
            let (pw, ph) = plate.px();
            let (pw, ph) = (pw as usize, ph as usize);
            // Bottom edge must be completely clear (shadow fades to near-zero before hitting border).
            let max_bot = (0..pw).map(|x| rgba[((ph - 1) * pw + x) * 4 + 3]).max().unwrap_or(0);
            let max_top = (0..pw).map(|x| rgba[x * 4 + 3]).max().unwrap_or(0);
            let max_left = (0..ph).map(|y| rgba[(y * pw) * 4 + 3]).max().unwrap_or(0);
            let max_right = (0..ph).map(|y| rgba[(y * pw + pw - 1) * 4 + 3]).max().unwrap_or(0);
            assert!(max_bot <= 4, "h={h} bottom shadow clipped: alpha={max_bot}");
            assert!(max_top <= 4, "h={h} top shadow clipped: alpha={max_top}");
            assert!(max_left <= 4, "h={h} left shadow clipped: alpha={max_left}");
            assert!(max_right <= 4, "h={h} right shadow clipped: alpha={max_right}");
        }
    }

    #[test]
    fn rose_band_has_visible_halftone_dot_contrast() {
        let plate = Plate { w: 960.0, h: 120.0, scale: 2.0 };
        let rgba = draw_torn_rose_band(&plate, 960.0, 96.0, (220.0, 620.0), 2.0);
        let (pw, ph) = plate.px();
        let (pw, ph) = (pw as usize, ph as usize);
        // Sample middle horizontal strip (well inside tear edges) and confirm halftone dots create
        // crisp green/blue channel spread (> 25 levels between dot centers and rose base).
        let y = ph / 2;
        let (mut min_g, mut max_g) = (255u8, 0u8);
        for x in (pw / 8)..(pw / 4) {
            let i = (y * pw + x) * 4;
            if rgba[i + 3] == 255 {
                min_g = min_g.min(rgba[i + 1]);
                max_g = max_g.max(rgba[i + 1]);
            }
        }
        assert!(max_g - min_g >= 28, "halftone dots too faint: min_g={min_g}, max_g={max_g}");
    }

    #[test]
    fn wrap_lines_breaks_long_path_tokens_within_limit() {
        let msg = "Iris isn't allowed to save to ~/Documents/Projects/VeryLongNestedWorkspaceName/IrisModelsFolder/Iris Models.";
        let advance = 12.5 * MONO_ADVANCE;
        let width = 300.0;
        let limit = (width / advance).floor().max(8.0) as usize;
        let lines = wrap_lines(msg, advance, width);
        assert!(lines.len() >= 3, "expected path to wrap: {lines:?}");
        for line in &lines {
            assert!(crate::parts::str_display_cols(line) <= limit, "line exceeded limit {limit}: {line:?} ({lines:?})");
        }
    }

    #[test]
    fn wrap_lines_accounts_for_double_width_cjk() {
        let msg = "The model needs 5.3 GB free, and 王秀英のバックアップドライブ (2 TB) has 3.1 GB. Free up some space there, or choose another place.";
        let advance = 12.5 * MONO_ADVANCE;
        let width = 380.0;
        let limit = (width / advance).floor().max(8.0) as usize;
        let lines = wrap_lines(msg, advance, width);
        for line in &lines {
            assert!(
                crate::parts::str_display_cols(line) <= limit,
                "CJK line exceeded {limit} display cols: {line:?} ({} cols)",
                crate::parts::str_display_cols(line)
            );
        }
    }

    #[test]
    fn place_display_name_caps_paths_and_drives_cleanly() {
        assert_eq!(crate::place::display_name("Samsung T7"), "Samsung T7");
        assert_eq!(crate::place::display_name("~/Models/Iris Models"), "~/Models/Iris Models");
        let long_path = "~/Documents/Projects/northwind-industries-holdings/Q3_Board_Deck_FINAL_v12/Iris Models";
        let short_p = crate::place::display_name(long_path);
        assert!(short_p.starts_with("~/…/"), "got {short_p:?}");
        assert!(short_p.contains("Q3_Board_Deck_FINAL_v12"), "should keep picked folder, got {short_p:?}");
        assert!(!short_p.ends_with("Iris Models"), "should drop constant Iris Models leaf, got {short_p:?}");
        assert!(crate::parts::str_display_cols(&short_p) <= 34, "got {short_p:?}");

        // Windows home path (`~\...`) is treated as a path too (L1)
        let win_home = r"~\Documents\Projects\northwind-industries-holdings\Q3_Board_Deck_FINAL_v12\Iris Models";
        let short_w = crate::place::display_name(win_home);
        assert!(short_w.starts_with(r"~\…\"), "got {short_w:?}");
        assert!(short_w.contains("Q3_Board_Deck_FINAL_v12"), "got {short_w:?}");

        // Regional indicator flag pairs never split mid-flag
        let flags = "🇮🇳🇮🇳🇮🇳🇮🇳🇮🇳🇮🇳🇮🇳🇮🇳🇮🇳🇮🇳🇮🇳🇮🇳🇮🇳🇮🇳🇮🇳🇮🇳🇮🇳🇮🇳";
        let short_f = crate::place::display_name(flags);
        let ri_count = short_f.chars().filter(|&c| (0x1F1E6..=0x1F1FF).contains(&(c as u32))).count();
        assert_eq!(ri_count % 2, 0, "split flag pair: {short_f:?}");
        assert!(crate::parts::str_display_cols(&short_f) <= 34, "got {short_f:?}");

        // Text symbols check (`✓`) and star (`U+273B`) remain 1 column, while `⭐` is 2 columns
        assert_eq!(crate::parts::char_display_cols('✓'), 1);
        assert_eq!(crate::parts::char_display_cols('\u{273B}'), 1);
        assert_eq!(crate::parts::char_display_cols('⭐'), 2);

        let long_drive = "Aleksandra Wiśniewska-Kowalczyk’s External NVMe SSD";
        let short_d = crate::place::display_name(long_drive);
        assert!(short_d.ends_with('…'), "got {short_d:?}");
        assert!(crate::parts::str_display_cols(&short_d) <= 34, "got {short_d:?}");

        let cjk = "👩🏽‍💻 Đặng Thị Ngọc Hân — 王秀英のバックアップドライブ (2 TB)";
        let short_c = crate::place::display_name(cjk);
        assert!(short_c.ends_with('…'), "got {short_c:?}");
        assert!(crate::parts::str_display_cols(&short_c) <= 34, "got {short_c:?}");
    }
}
