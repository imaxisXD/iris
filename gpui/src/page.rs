//! The slip turned to another page (Updates): Back at the top left, the wordmark at the right,
//! the title in brush, and the letter from GitHub beside it (`UpdateCheckScene`, compact),
//! drawn at one settled moment as the Swift snapshot draws it.
//!
//! The letter's scene leans its letter and sways its flower, so it's printed whole as one
//! picture (GPUI can't turn a box); the Rune copy's drawing, composed on the CPU.

use gpui::{AnyElement, Div, ElementId, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, div};
use tiny_skia::Transform;
use unicode_segmentation::UnicodeSegmentation;

use crate::garden;
use crate::letters;
use crate::parts::*;
use crate::pen;
use crate::raster::{self, Sheet};
use crate::riso::{self, Img, Plate, Rgb8, col, hue, ink, over};

/// What the letter came back with.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    UpToDate,
    Changes(usize),
    /// A new Iris is out: its ✻ on the letter. How many changes are in it isn't known here, and a lone
    /// "1" beside the words meant nothing to anybody.
    NewIris,
    /// Looked and couldn't find out: the butterfly's back empty-handed, a red "?" where the letter would be.
    Failed,
    /// There's a new Iris, and it didn't go in: a red "!", and nobody flying.
    NotInstalled,
    /// Still looking: the letter hasn't come yet (drawn blank, the flower closed).
    Looking,
    /// Installing an update: resting open flower + perched butterfly, no letter.
    Updating,
}

#[derive(Clone, Debug)]
pub struct Page {
    pub title: String,
    pub lead: String,
    pub outcome: Outcome,
    /// What's new, ticked off (`UpdateChanges`), with Update & reopen under them.
    pub changes: Vec<String>,
    /// The answer's own button, when it has one ("Download", "Try again", "Cancel").
    pub button: Option<&'static str>,
    /// A second way on, beside it: after an update that didn't install, Try again and Download both.
    pub other: Option<&'static str>,
    /// A warning (red title).
    pub warning: bool,
    /// Live install progress (0.0..=1.0), rendered as `ProgressTrack` on the slip's Updates page.
    pub progress: Option<f64>,
}

/// `PenArrow`'s strokes as a mask's printed ink: (straight RGBA) at `scale`.
fn arrow_rgba(w: f32, h: f32, weight: f32, seed: i64, right: bool, scale: f32) -> Img {
    let plate = Plate { w, h, scale };
    riso::cached(format!("arrow-{w}-{h}-{weight}-{seed}-{right}"), &plate, || {
        let strokes = [
            pen::pen_stroke(&[[0.97, 0.56], [0.6, 0.5], [0.3, 0.52], [0.05, 0.5]], w, h, weight, 0.7, 0.8, seed),
            pen::pen_stroke(&[[0.04, 0.5], [0.2, 0.28], [0.36, 0.08]], w, h, weight, 0.9, 0.35, seed + 1),
            pen::pen_stroke(&[[0.04, 0.5], [0.21, 0.72], [0.38, 0.93]], w, h, weight, 0.9, 0.35, seed + 2),
        ];
        let mut mask = plate.mask();
        // Pointing right: the strokes mirrored across the box (the ink isn't).
        let flip = if right { Transform::from_row(-1.0, 0.0, 0.0, 1.0, w, 0.0) } else { Transform::identity() };
        for s in &strokes {
            mask.fill_path(&s.skia().unwrap(), tiny_skia::FillRule::Winding, true, plate.transform().pre_concat(flip));
        }
        riso::print(&plate, ink::INK, seed, &mask, 1.0)
    })
}

/// `PenArrow`: the shaft pressed in and lifted off, two barbs flicked from the tip, printed.
pub fn pen_arrow(w: f32, h: f32, weight: f32, seed: i64, scale: f32) -> Div {
    sized(w, h).child(printed(w, h, &arrow_rgba(w, h, weight, seed, false, scale)))
}

/// The arrow pointing right (`PenArrow(right: true)`), as a link out has it.
pub fn pen_arrow_right(w: f32, h: f32, weight: f32, seed: i64, scale: f32) -> Div {
    sized(w, h).child(printed(w, h, &arrow_rgba(w, h, weight, seed, true, scale)))
}

/// `BackButton`: a pen arrow, "back" in brush and the esc key, on one centre line,
/// with Iris's grey ink wash on hover and a small press squeeze.
fn back_button(press: Press, scale: f32) -> AnyElement {
    let back_h = line_box(24.0, BRUSH_LINE);
    let esc_label = crate::keys::key("esc");
    let word_w = brush_w("back", 24.0);
    let esc_w = crate::keycap::chip_size(&esc_label).0 * 0.85;
    let w = (6.0 + 30.0 + 6.0 + word_w + 6.0 + esc_w + 8.0).ceil();
    let h = (back_h + 4.0).ceil();
    let l = crate::interact::get().unwrap_or_else(|| crate::interact::Live::still_at(scale));
    let act = press.is_some().then(|| crate::interact::act(|_, _| {}));
    let el = crate::interact::pressable(&l, "slip-back", w, h, 0.96, act, move |hover| {
        // The esc key at 85% of the current zoom: laid out smaller, as GPUI can't scale a box.
        let esc = with_zoom(zoom() * 0.85, || keycap(&esc_label, scale));
        let content = div()
            .flex().flex_row().gap(z(6.0)).items_center().w(z(w)).h(z(h)).pl(z(6.0)).pr(z(8.0)).py(z(2.0))
            .child(pen_arrow(30.0, 16.0, 2.6, 3, scale))
            .child(div().relative().top(z(-3.0)).h(z(back_h)).child(t("back", brush(24.0), hue::I12)))
            .child(esc);
        let mut box_ = sized(w, h);
        if hover > 0.001 {
            box_ = box_.child(at(hand_fill(19, 0.5, w, h, crate::interact::alpha(col(hue::I3), hover)), 0.0, 0.0));
        }
        box_.child(at(content, 0.0, 0.0)).into_any_element()
    });
    match press {
        Some(p) => div()
            .id("back")
            .role(gpui::Role::Button)
            .aria_label("Back")
            .cursor_pointer()
            .on_click(p("back"))
            .child(el)
            .into_any_element(),
        None => el.into_any_element(),
    }
}

pub fn header_live(press: Press, scale: f32) -> Div {
    let (logo, _, _) = letters::iris_logo(18.0, scale);
    div().flex().flex_row().items_center().px(z(16.0)).pb(z(10.0))
        .child(div().relative().left(z(-6.0)).top(z(3.0)).child(back_button(press, scale)))
        .child(div().flex_grow_1())
        .child(logo)
}

fn measure_text(ts: Ts, s: &str) -> f32 {
    if s.is_empty() {
        return 0.0;
    }
    if !ts.mono && ts.family == "Caveat Brush" {
        brush_w(s, ts.size)
    } else {
        measured_w(ts, s)
    }
}

fn truncate_line_with_ellipsis(line: &str, ts: Ts, max_w: f32) -> String {
    let trimmed = line.trim_end().trim_end_matches('…').trim_end();
    let cand = format!("{trimmed}…");
    if measure_text(ts, &cand) <= max_w + 0.5 {
        return cand;
    }
    let gs: Vec<&str> = trimmed.graphemes(true).collect();
    for n in (1..gs.len()).rev() {
        let prefix: String = gs[..n].concat();
        let c = format!("{}…", prefix.trim_end());
        if measure_text(ts, &c) <= max_w + 0.5 {
            return c;
        }
    }
    "…".to_string()
}

/// Wraps `s` into lines fitting `max_w` points in `ts` on grapheme boundaries so CJK, RTL Arabic,
/// ZWJ emoji, and unbreakable URLs/paths wrap cleanly. When `max_lines` is set and text remains
/// past the limit, clamps to `max_lines` with a guaranteed trailing `…` and `truncated = true`.
pub(crate) fn wrap_text(s: &str, ts: Ts, max_w: f32, max_lines: Option<usize>) -> (Vec<String>, bool) {
    let max_w = max_w.max(16.0);
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return (vec![], false);
    }
    let limit = max_lines.unwrap_or(usize::MAX);
    if limit == 0 {
        return (vec![], true);
    }
    let mut gs: Vec<&str> = Vec::new();
    for g in trimmed.graphemes(true) {
        if g == "\r\n" || g == "\r" || g == "\n" {
            gs.push("\n");
        } else if g == "\t" {
            gs.push(" ");
        } else {
            gs.push(g);
        }
    }

    let mut lines: Vec<String> = Vec::new();
    let mut start = 0usize;
    let mut truncated = false;

    while start < gs.len() {
        while start < gs.len() && (gs[start] == "\n" || is_ws_grapheme(gs[start])) {
            start += 1;
        }
        if start >= gs.len() {
            break;
        }
        if lines.len() >= limit {
            truncated = true;
            break;
        }

        let mut i = start;
        let mut buf = String::new();
        let mut last_break: Option<usize> = None;
        let mut last_fit_end = start;

        while i < gs.len() {
            let g = gs[i];
            if g == "\n" {
                break;
            }
            let ws = is_ws_grapheme(g);
            buf.push_str(g);
            let check = if ws { buf.trim_end() } else { buf.as_str() };
            if measure_text(ts, check) > max_w + 0.5 {
                if i == start {
                    last_fit_end = i + 1;
                    i += 1;
                }
                break;
            }
            last_fit_end = i + 1;
            let slash_break = g == "/" && gs.get(i + 1).copied() != Some("/");
            let hyphen_break = g == "-"
                && i > start
                && !is_ws_grapheme(gs[i - 1])
                && gs.get(i + 1).is_some_and(|n| !is_ws_grapheme(n));
            if ws || is_cjk_grapheme(g) || slash_break || hyphen_break {
                last_break = Some(i + 1);
            }
            i += 1;
        }

        let end = if i >= gs.len() || gs[i] == "\n" {
            i
        } else if let Some(b) = last_break.filter(|&b| b > start) {
            b
        } else {
            last_fit_end.max(start + 1)
        };

        let line: String = gs[start..end].concat().trim_end().to_string();
        if !line.is_empty() {
            lines.push(line);
        }
        start = if end < gs.len() && gs[end] == "\n" { end + 1 } else { end };
    }

    if truncated && let Some(last) = lines.last_mut() {
        *last = truncate_line_with_ellipsis(last, ts, max_w);
    }
    (lines, truncated)
}

/// Text that wraps in `w` points on grapheme boundaries (handling CJK, RTL, ZWJ emoji, and
/// unbreakable URLs/paths cleanly).
pub fn para(s: impl Into<String>, ts: Ts, c: Rgb8, w: f32) -> Div {
    let s = s.into();
    let (lines, _) = wrap_text(&s, ts, w, None);
    let mut box_ = div().flex().flex_col().w(z(w.max(16.0))).overflow_hidden();
    for line in lines {
        box_ = box_.child(styled(ts, c).child(line));
    }
    box_
}

/// Wrapped text clamped to `max_lines` with a guaranteed trailing `…` and warm-paper hover tooltip
/// when truncated. Returns `None` for blank/whitespace-only strings.
pub(crate) fn para_clamped(id: impl Into<ElementId>, s: &str, ts: Ts, c: Rgb8, w: f32, max_lines: usize) -> Option<AnyElement> {
    let full = s.trim();
    if full.is_empty() {
        return None;
    }
    let (lines, truncated) = wrap_text(full, ts, w, Some(max_lines));
    let mut box_ = div().flex().flex_col().w(z(w.max(16.0))).overflow_hidden();
    for line in lines {
        box_ = box_.child(styled(ts, c).child(line));
    }
    if truncated {
        let tip = full.to_string();
        Some(box_.id(id).tooltip(move |_, cx| tooltip_view(tip.clone(), cx)).into_any_element())
    } else {
        Some(box_.into_any_element())
    }
}

/// Fits a page title inside `max_w` points: keeps normal short titles at exact `26 pt`, steps down
/// Caveat Brush (`26 → 22 → 19 pt`) or wraps cleanly to at most 2 lines with trailing `…` if still over.
pub(crate) fn fit_title(title: &str, max_w: f32) -> (f32, Vec<String>, bool) {
    let clean = title.trim();
    if clean.is_empty() {
        return (26.0, vec![], false);
    }
    let max_w = max_w.max(48.0);
    let has_nl = clean.contains('\n') || clean.contains('\r');
    if !has_nl {
        for size in [26.0f32, 22.0, 19.0] {
            if brush_w(clean, size) <= max_w + 0.5 {
                return (size, vec![clean.to_string()], false);
            }
        }
    }
    let (lines_22, trunc_22) = wrap_text(clean, brush(22.0), max_w, Some(2));
    if !trunc_22 && !lines_22.is_empty() {
        return (22.0, lines_22, false);
    }
    let (lines_19, trunc_19) = wrap_text(clean, brush(19.0), max_w, Some(2));
    (19.0, lines_19, trunc_19)
}

/// Non-empty trimmed change entries from `p.changes`.
fn clean_changes(lines: &[String]) -> Vec<&str> {
    lines.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect()
}

/// Resolves the page's action button `(title, primary)` honoring explicit `p.button` over the
/// default `"Update & reopen"` when changes are present.
fn page_button_spec(p: &Page, has_changes: bool) -> Option<(&'static str, bool)> {
    let title = if has_changes {
        p.button.unwrap_or("Update & reopen")
    } else {
        p.button?
    };
    // Beside another one it's the main button, whatever it says.
    let primary = p.other.is_some() || !matches!(title, "Try again" | "Cancel" | "Check again");
    Some((title, primary))
}

/// The page's buttons, the main one first: what each does and what it says.
pub fn buttons(p: &Page) -> Vec<(&'static str, &'static str)> {
    let has_changes = !clean_changes(&p.changes).is_empty();
    let main = page_button_spec(p, has_changes).map(|(title, _)| ("page-action", title));
    // The second one is only ever drawn beside the first.
    let other = main.and(p.other).map(|title| ("page-other", title));
    // An update that didn't go in is the one that keeps people where they are.
    let report = (p.outcome == Outcome::NotInstalled).then_some(("page-report", "Report this"));
    main.into_iter().chain(other).chain(report).collect()
}

/// The page's button Return presses until Tab goes to another. None when all there is to press is
/// Cancel: a second Return on "Update & reopen" would call the update off.
pub fn main_button(p: &Page) -> Option<&'static str> {
    buttons(p).first().map(|(_, title)| *title).filter(|title| *title != "Cancel")
}

/// What the kit knows a page's button by.
pub fn button_id(title: &str) -> String {
    format!("page-{title}")
}

/// What a press on the page's buttons does (`"page-action"`, `"page-other"`, `"page-report"`), when the slip is live.
pub type Press<'a> = Option<&'a dyn Fn(&'static str) -> Box<dyn Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App)>>;

/// How many lines the page's lead may take beside the letter before it ends in `…`: every message
/// Iris writes there (the longest, a 120-character failure, wraps to 10 in the 130 pt column) shows
/// whole; only a runaway one is cut.
pub(crate) const LEAD_MAX_LINES: usize = 12;

/// How far a title may run past the text column beside the letter: across the 8 pt gap and the
/// sliver of clear paper before the envelope's ink, never onto it. "Iris 0.9.0 is out",
/// "Update needed" and "Couldn't check" keep their 26 pt there.
pub(crate) const TITLE_SPILL: f32 = 10.0;

/// The narrowest the page's words may get beside the letter, about twelve letters to a line.
const WORDS_MIN: f32 = 100.0;

/// The most lines a lead takes beside the letter.
const LEAD_LINES_BESIDE: usize = 4;

/// Whether `lead` is too long for the words' column beside the letter, `beside` wide.
pub(crate) fn lead_goes_under(lead: &str, beside: f32) -> bool {
    !lead.trim().is_empty() && wrap_text(lead.trim(), body(), beside, Some(LEAD_MAX_LINES)).0.len() > LEAD_LINES_BESIDE
}

/// The width a page title may take. The letter art sits at the bottom of the row; once the lead
/// below the title is as tall as the art (6 pt gap + its lines ≥ the art's 76 pt), the art is
/// wholly below the title and the title may run the slip's full inner width, as it always did.
/// Otherwise it stops `TITLE_SPILL` past the text column, short of the art.
pub(crate) fn title_room(text_col_w: f32, inner: f32, lead_lines: usize) -> f32 {
    if 6.0 + lead_lines as f32 * body().line >= SIZE.1 { inner } else { text_col_w + TITLE_SPILL }
}

pub fn view_live_w(p: &Page, press: Press, slip_w: f32, t_clock: f64, scale: f32) -> Div {
    let inner = (slip_w - 32.0).max(160.0);
    // The answer's button: the shared kit's (hover, press), the slip hearing the press.
    let one = |act: &'static str, title: &'static str, primary: bool| -> AnyElement {
        use crate::controls::{self, Button};
        let b = if primary { Button::primary(title) } else { Button::secondary(title) }.compact().id(button_id(title));
        let (el, _) = controls::button(&b, scale, crate::interact::act(|_, _| {}));
        let wrap = div().id(act).child(el);
        match press {
            Some(p) => wrap.on_click(p(act)).into_any_element(),
            None => wrap.into_any_element(),
        }
    };
    let button = |title: &'static str, primary: bool| -> Div {
        let row = div().flex().flex_row().flex_wrap().gap(z(8.0)).child(one("page-action", title, primary));
        row.children(buttons(p).into_iter().skip(1).map(|(id, title)| one(id, title, false)))
    };

    // During an active update or download, show the same live raining-lily sky band as the menu
    // bar slip header and Settings › Updates instead of a frozen resting bloom.
    if matches!(p.outcome, Outcome::Updating) || p.progress.is_some() {
        let band_w = (slip_w - 20.0).max(40.0);
        let ghost = if p.title.eq_ignore_ascii_case("The new Iris is ready") { "Ready" } else { "Updating" };
        let default_frac = if ghost == "Ready" { 1.0 } else { 0.0 };
        let frac = p.progress.map(crate::slip::sanitize_progress).unwrap_or(default_frac);
        let g_scale = crate::slip::GARDEN_SCALE;
        let band_h = crate::slip::BAND_H;
        let (g, side) = garden::garden(garden::Stage::Watering, frac, Some(frac), t_clock, g_scale * zoom(), scale);
        let side = side / zoom();
        let pad = garden::PAD * g_scale;
        let spoken = format!("{}. {}", p.title, p.lead);
        let band = sized(band_w, band_h + 12.0)
            .child(at(
                div().id("status").role(gpui::Role::Label).aria_label(spoken).child(crate::slip::status_band_view(ghost, band_w, t_clock, scale)),
                0.0,
                0.0,
            ))
            .child(at(
                printed(side, side, &g),
                band_w - garden::SIZE * g_scale - pad,
                band_h + 16.0 - garden::SIZE * g_scale - pad,
            ));
        let mut details = div().flex().flex_col().gap(z(10.0)).px(z(16.0));
        if let Some(lead_el) = para_clamped("page-lead", &p.lead, body(), hue::I11, inner, LEAD_MAX_LINES) {
            details = details.child(lead_el);
        }
        if let Some(frac) = p.progress {
            details = details.child(crate::slip::progress_track(frac, inner, scale));
        }
        if let Some((title, primary)) = page_button_spec(p, false) {
            details = details.child(button(title, primary));
        }
        return div()
            .flex()
            .flex_col()
            .gap(z(8.0))
            .pt(z(20.0))
            .pb(z(10.0))
            .child(div().px(z(10.0)).child(band))
            .child(details);
    }

    // On the narrowest slip the words need the letter's room: beside it they'd go one to a line.
    let beside = inner - SIZE.0 - 8.0;
    let with_art = beside >= WORDS_MIN;
    // Too much to say beside the letter goes under it, the slip's width: five or six short lines there
    // read as a column of scraps. The title keeps its place.
    let under = with_art && lead_goes_under(&p.lead, beside);
    let text_col_w = if with_art { beside } else { inner };
    let title_color = if p.warning { hue::RED_TEXT } else { hue::I12 };
    let mut words = div().flex().flex_col().flex_none().gap(z(6.0)).w(z(text_col_w));
    let lead_lines = if p.lead.trim().is_empty() || under { 0 } else { wrap_text(p.lead.trim(), body(), text_col_w, Some(LEAD_MAX_LINES)).0.len() };
    let title_w = if with_art { title_room(text_col_w, inner, lead_lines) } else { inner };
    let (title_size, title_lines, title_truncated) = fit_title(&p.title, title_w);
    if !title_lines.is_empty() {
        let cave_ok = raster::has_all_glyphs(CAVEAT, &p.title);
        let title_ts = if title_lines.len() > 1 && cave_ok {
            brush(title_size).line(line_box(title_size, BRUSH_LINE) - 2.0)
        } else {
            brush(title_size)
        };
        if title_lines.len() == 1 && !title_truncated {
            words = words.child(t(title_lines.into_iter().next().unwrap(), title_ts, title_color));
        } else {
            let mut title_box = div().flex().flex_col().w(z(title_w)).overflow_hidden();
            for line in title_lines {
                title_box = title_box.child(t(line, title_ts, title_color));
            }
            if title_truncated {
                let full = p.title.trim().to_string();
                words = words.child(title_box.id("page-title").tooltip(move |_, cx| tooltip_view(full.clone(), cx)));
            } else {
                words = words.child(title_box);
            }
        }
    }
    let lead = para_clamped("page-lead", &p.lead, body(), hue::I11, if under { inner } else { text_col_w }, LEAD_MAX_LINES);
    let (beside_it, under_it) = if under { (None, lead) } else { (lead, None) };
    let words = words.children(beside_it);
    let top = div().flex().flex_row().gap(z(8.0));
    // A title alone sits level with the letter: at its foot it left a hole under the running head.
    let top = if under { top.items_center() } else { top.items_end() };
    let top = top.child(words).children(with_art.then(|| compact_scene(&p.outcome, scale)));
    let mut v = div().flex().flex_col().gap(z(10.0)).px(z(16.0)).pt(z(14.0)).pb(z(10.0)).child(top).children(under_it);
    let items = clean_changes(&p.changes);
    let btn_spec = page_button_spec(p, !items.is_empty());
    if !items.is_empty() {
        let mut block = changes(&items, inner);
        if let Some((title, primary)) = btn_spec {
            block = block.child(button(title, primary).pt(z(2.0)));
        }
        v = v.child(block);
    } else if let Some((title, primary)) = btn_spec {
        v = v.child(button(title, primary));
    }
    v
}

/// `UpdateChanges`: each change ticked off in pink, what happens next, and the button.
fn changes(lines: &[&str], w: f32) -> Div {
    let mut list = div().flex().flex_col().gap(z(8.0));
    let item_w = (w - 20.0).max(40.0);
    // The tick's foot on the first line's baseline.
    let base = 12.5 * 1.0 + (line_box(12.5, MONO_LINE) - 12.5 * MONO_LINE) / 2.0;
    for (idx, line) in lines.iter().take(5).enumerate() {
        let tick = drawn(12.0, 9.0, pen::hand_tick(12.0, 9.0), Some(1.8), col(ink::PINK_TEXT));
        let id = SharedString::from(format!("page-change-{idx}"));
        if let Some(item_el) = para_clamped(id, line, body(), hue::I11, item_w, 2) {
            list = list.child(div().flex().flex_row().gap(z(8.0)).items_start()
                .child(sized(12.0, 9.0).mt(z(base - 9.0)).child(at(tick, 0.0, 0.0)))
                .child(item_el));
        }
    }
    let extra = lines.len().saturating_sub(5);
    if extra > 0 {
        list = list.child(div().pl(z(20.0)).child(t(format!("+{extra} more"), caption(), hue::I10)));
    }
    div().flex().flex_col().gap(z(10.0))
        .child(list)
        .child(div().py(z(2.0)).child(pen_rule(61, w, over(hue::I12, 0.3, ink::PAPER), 1.0)))
        .child(para("Iris installs it, then quits and reopens. About a minute.", caption(), hue::I10, w))
}

// MARK: - The letter from GitHub

/// `Date(timeIntervalSince1970: 3).timeIntervalSinceReferenceDate`, for the wings where nothing moves.
const NOW_REF: f64 = 3.0 - 978_307_200.0;

pub(crate) fn seg(t: f64, start: f64, length: f64) -> f64 {
    if length <= 0.0 { if t >= start { 1.0 } else { 0.0 } } else { ((t - start) / length).clamp(0.0, 1.0) }
}
pub(crate) fn ease_out(x: f64) -> f64 {
    1.0 - (1.0 - x).powi(3)
}
pub(crate) fn ease_in_out(x: f64) -> f64 {
    if x < 0.5 { 4.0 * x * x * x } else { 1.0 - (-2.0 * x + 2.0).powi(3) / 2.0 }
}

const SIZE: (f32, f32) = (116.0, 76.0);
const ROOT: (f64, f64) = (94.0, 76.0);
const BUD: f64 = 46.0;
const LETTER: (f32, f32) = (58.0, 42.0);
const BACK: [(f64, f64); 4] = [(166.0, 54.0), (114.0, 60.0), (70.0, 26.0), (38.0, 14.0)];
/// Its fade reaches nothing before the slip's paper ends, 16 past the picture.
const SKY: (f32, f32, f32, f32) = (62.0, 8.0, 68.0, 72.0);

fn along(pts: &[(f64, f64)], k: f64) -> (f64, f64) {
    let n = pts.len() - 1;
    let x = k.clamp(0.0, 1.0) * n as f64;
    let i = (x as usize).min(n - 1);
    let u = x - i as f64;
    let (p0, p1, p2, p3) = (pts[i.saturating_sub(1)], pts[i], pts[i + 1], pts[(i + 2).min(n)]);
    let f = |a: f64, b: f64, c: f64, d: f64| 0.5 * (2.0 * b + (-a + c) * u + (2.0 * a - 5.0 * b + 4.0 * c - d) * u * u + (-a + 3.0 * b - 3.0 * c + d) * u * u * u);
    (f(p0.0, p1.0, p2.0, p3.0), f(p0.1, p1.1, p2.1, p3.1))
}

/// The patch of sky: the plate, the sun coming up, the cloud drifting off, thinning into the
/// paper from round the flower (an elliptical fade, no edge). `gloom` 0 → 1 takes the blue out of it, for
/// bad news: only the cloud is left, on the bare paper (a grey sky there looked like a stain).
fn sky_patch(w: f32, h: f32, clears: f64, sun_up: f64, drift: f64, gloom: f64, scale: f32) -> Vec<u8> {
    let plate = Plate { w, h, scale };
    let (pw, ph) = plate.px();
    let dots = riso::screen(w as usize, h as usize, (120, 162, 220), 23, 1.0, 1.0);
    let mut out = vec![0u8; (pw * ph * 4) as usize];
    for y in 0..ph {
        for x in 0..pw {
            let c = dots[((y as f32 / scale) as usize).min(h as usize - 1) * w as usize + ((x as f32 / scale) as usize).min(w as usize - 1)];
            let o = ((y * pw + x) * 4) as usize;
            out[o..o + 4].copy_from_slice(&[c.0, c.1, c.2, 255]);
        }
    }
    let sun = (w.min(h) * 0.26) as f64;
    stamp(&mut out, pw, ph, scale, &garden::sun_rgba(), 44, (w as f64 * 0.42, h as f64 * 0.66 - sun_up * h as f64 * 0.32), sun, if sun_up > 0.0 { 1.0 } else { 0.0 });
    let cloud = |out: &mut [u8], opacity: f64| {
        let (centre, size) = ((w as f64 * 0.47 + drift + clears * w as f64 * 0.35, h as f64 * 0.32), (w.min(h) * 0.5) as f64);
        stamp(out, pw, ph, scale, &garden::mist_cloud_rgba(), 44, centre, size, opacity * (1.0 - clears));
    };
    cloud(&mut out, 1.0);
    // Fade out from (0.54, 0.5), reaching nothing at the frame's edge.
    let stops = [(0.0, 1.0), (0.3, 0.8), (0.62, 0.4), (0.85, 0.12), (1.0, 0.0)];
    for y in 0..ph {
        for x in 0..pw {
            let (px, py) = ((x as f32 + 0.5) / scale, (y as f32 + 0.5) / scale);
            let d = (((px - 0.54 * w) / (0.5 * w)).powi(2) + ((py - 0.5 * h) / (0.5 * h)).powi(2)).sqrt();
            let mut a = 0.0f32;
            for k in 0..stops.len() - 1 {
                let (t0, a0) = stops[k];
                let (t1, a1) = stops[k + 1];
                if d >= t0 && d <= t1 {
                    a = a0 + (a1 - a0) * (d - t0) / (t1 - t0);
                }
            }
            let o = ((y * pw + x) * 4 + 3) as usize;
            out[o] = (out[o] as f32 * a * (1.0 - gloom as f32)).round() as u8;
        }
    }
    cloud(&mut out, gloom);
    out
}

/// A sprite of `px` pixels laid at `centre` (points), `size` points square, without smoothing.
#[allow(clippy::too_many_arguments)]
fn stamp(out: &mut [u8], pw: u32, ph: u32, scale: f32, rgba: &[u8], px: u32, centre: (f64, f64), size: f64, opacity: f64) {
    if opacity <= 0.0 {
        return;
    }
    let x0 = ((centre.0 - size / 2.0) * scale as f64) as i64;
    let y0 = ((centre.1 - size / 2.0) * scale as f64) as i64;
    let n = (size * scale as f64) as i64;
    for dy in 0..n {
        for dx in 0..n {
            let (x, y) = (x0 + dx, y0 + dy);
            if x < 0 || y < 0 || x >= pw as i64 || y >= ph as i64 { continue }
            let sx = (dx * px as i64 / n) as usize;
            let sy = (dy * px as i64 / n) as usize;
            let s = &rgba[(sy * px as usize + sx) * 4..][..4];
            let a = s[3] as f64 / 255.0 * opacity;
            if a <= 0.0 { continue }
            let o = ((y as u32 * pw + x as u32) * 4) as usize;
            // What's under it shows through as much as it's there itself.
            let under = out[o + 3] as f64 / 255.0 * (1.0 - a);
            for k in 0..3 {
                out[o + k] = ((s[k] as f64 * a + out[o + k] as f64 * under) / (a + under)).round() as u8;
            }
            out[o + 3] = ((a + under) * 255.0).round() as u8;
        }
    }
}

/// A half of the letter's paper, `seed`'s, with its crema shadow printed off register.
fn half_sheet(sh: &mut Sheet, at: Transform, seed: i64, scale: f32) {
    let (w, h) = LETTER;
    let half = h / 2.0;
    let t = at.pre_translate(0.0, 0.0);
    let plate = Plate { w, h: half, scale };
    let mask = plate.fill(&pen::hand_rect(seed, 0.35, 0.0, true, 0.0, 0.0, w, half).skia().unwrap());
    let crema = riso::print(&plate, ink::CREMA, seed, &mask, 1.0);
    let (pw, ph) = plate.px();
    sh.picture_at(&crema, pw, ph, w, half, t.pre_translate(1.5, 1.5), 1.0);
    sh.fill_at(&pen::hand_rect(seed, 0.35, 0.0, true, 0.0, 0.0, w, half).skia().unwrap(), t, ink::PAPER, 1.0);
}

fn half_outline(sh: &mut Sheet, at: Transform, seed: i64) {
    let (w, h) = LETTER;
    sh.stroke_at(&pen::hand_rect(seed + 9, 0.35, 2.5, false, 0.0, 0.0, w, h / 2.0).skia().unwrap(), at.pre_translate(0.0, 0.0), 1.1, hue::I12);
}

/// Formats and sizes `Outcome::Changes(n)` so it always fits inside the `58×21` letter bottom
/// half (`LETTER.0 - 12.0` = 46 pt) with padding; `0..=99` stays verbatim at exact `17.0 pt`.
pub(crate) fn letter_count_fit(n: usize) -> (String, f32) {
    let s = if n > 99 { "99+".to_string() } else { n.to_string() };
    let max_w = LETTER.0 - 12.0;
    for size in [17.0f32, 15.0, 13.0, 11.0] {
        if brush_box(&s, size).1 <= max_w {
            return (s, size);
        }
    }
    (s, 11.0)
}

/// How far the ✻ of a new Iris reaches from its middle on the letter: about as tall as a count.
const NEW_IRIS_STAR: f32 = 7.5;

/// The bottom half, drawn through `bottom` (its own top left): the count or the ✻, when there is one
/// (the scene draws the tick in itself).
fn letter_bottom(sh: &mut Sheet, bottom: Transform, outcome: &Outcome, scale: f32) {
    let (w, h) = LETTER;
    let half = h / 2.0;
    half_sheet(sh, bottom, 61, scale);
    if let Outcome::Changes(n) = outcome {
        let (s, size) = letter_count_fit(*n);
        let (lead, bw) = brush_box(&s, size);
        let lh = line_box(size, BRUSH_LINE);
        if let Some(p) = raster::text_path(CAVEAT, size, &s, (w - bw) / 2.0 + lead, (half - lh) / 2.0 + size * BRUSH_ASCENT + (lh - size * 1.26) / 2.0, 0.0) {
            sh.fill_at(&p, bottom, ink::PINK_TEXT, 1.0);
        }
    }
    if *outcome == Outcome::NewIris {
        crate::star::fill_sheet(sh, bottom, w / 2.0, half / 2.0, NEW_IRIS_STAR, ink::PINK_TEXT, 1.0);
    }
    half_outline(sh, bottom, 61);
}

/// The top half, drawn through `at`: lines where the writing would be.
fn letter_top(sh: &mut Sheet, at: Transform, scale: f32) {
    let w = LETTER.0;
    half_sheet(sh, at, 62, scale);
    let i8: Rgb8 = (0xA3, 0x95, 0x8B);
    sh.stroke_at(&pen::hand_line(70, 0.5, 0.0, 0.5, w * 0.6).skia().unwrap(), at.pre_translate(8.0, 7.0), 1.0, i8);
    sh.stroke_at(&pen::hand_line(71, 0.5, 0.0, 0.5, w * 0.42).skia().unwrap(), at.pre_translate(8.0, 13.0), 1.0, i8);
    half_outline(sh, at, 62);
}

// MARK: - The letter from GitHub, live (`UpdateCheckScene`), for the slip and Settings

/// Where things go in the scene (`UpdateCheckScene.Stage`), in points.
pub struct Stage {
    pub size: (f32, f32),
    /// The bud's root, on the ground, and its size.
    pub root: (f64, f64),
    pub bud: f64,
    /// The letter where it lands (centre), how big it opens, how small it is while carried.
    pub letter_at: (f64, f64),
    pub letter: (f32, f32),
    pub carried: f64,
    /// How far past the frame's right edge the butterfly goes.
    pub reach: f32,
    /// Out to GitHub, then back with the answer; the last point is where the letter drops.
    pub out: &'static [(f64, f64)],
    pub back: &'static [(f64, f64)],
    pub out_dots: usize,
    pub back_dots: usize,
    /// The printed sky round the flower.
    pub sky: (f32, f32, f32, f32),
    pub butterfly: f32,
    pub wide: bool,
}

pub const COMPACT: Stage = Stage {
    size: SIZE, root: ROOT, bud: BUD, letter_at: (36.0, 46.0), letter: LETTER, carried: 0.5, reach: 50.0,
    out: &[(98.0, 30.0), (70.0, 10.0), (38.0, 6.0), (52.0, -8.0), (104.0, -8.0), (166.0, 4.0)],
    back: &BACK, out_dots: 22, back_dots: 14, sky: SKY, butterfly: 20.0, wide: false,
};

#[allow(dead_code)]
pub const WIDE: Stage = Stage {
    size: (222.0, 100.0), root: (188.0, 100.0), bud: 50.0, letter_at: (78.0, 54.0), letter: (156.0, 80.0), carried: 0.3, reach: 230.0,
    out: &[(194.0, 50.0), (150.0, 24.0), (96.0, 10.0), (122.0, -10.0), (206.0, -6.0), (290.0, -16.0), (444.0, -2.0)],
    back: &[(444.0, 70.0), (340.0, 86.0), (250.0, 66.0), (146.0, 20.0), (80.0, 8.0)],
    out_dots: 46, back_dots: 30, sky: (116.0, 6.0, 134.0, 100.0), butterfly: 22.0, wide: true,
};

/// The looking loop, and how long the ending plays after the answer.
pub const LOOP: f64 = 1.4;
pub const ENDING: f64 = 1.7;
/// Every beat of the ending is over by then.
const SETTLED: f64 = 2.0;

/// Where the check stands, as the scene plays it: seconds since the click and since the
/// answer (if it has come), and whether that was bad news.
#[derive(Clone, Copy, Debug)]
pub struct Moment {
    pub t: f64,
    pub a: Option<f64>,
    pub failed: bool,
    pub reduce: bool,
}

impl Moment {
    /// The moment `phase` is at now (none when the scene stands still: idle, updating).
    fn of(phase: &crate::updater::Phase, failed: bool, reduce: bool) -> Option<Moment> {
        use crate::updater::Phase;
        let slow = crate::parts::slow() as f64;
        match phase {
            Phase::Looking(since) => Some(Moment { t: since.elapsed().as_secs_f64() / slow, a: None, failed: false, reduce }),
            Phase::Answered(_, at) => {
                let a = at.elapsed().as_secs_f64() / slow;
                // The answer waits for at least one loop, so the click was more than a second ago.
                Some(Moment { t: 10.0 + a, a: Some(a), failed, reduce })
            }
            _ => None,
        }
    }

    /// Where it ends up for `outcome`, with nothing moving.
    fn at_rest(outcome: &Outcome, failed: bool) -> Moment {
        let a = (!matches!(outcome, Outcome::Looking)).then_some(20.0);
        Moment { t: 30.0, a, failed, reduce: true }
    }

    /// Landed and at rest: only the wings' slow beat is left (the sun is the last up, 1.95 s
    /// after the answer).
    pub fn settled(&self) -> bool {
        self.a.is_some_and(|a| a > SETTLED) || (self.reduce && self.a.is_some_and(|a| a > 0.3))
    }
}

/// The parts each layout draws its own way.
pub struct Art<'a> {
    /// A name for what the letter says, for keeping its halves.
    pub key: String,
    /// The sky patch for (clears, sun up, drift, gloom): straight RGBA at the plate's scale.
    pub sky: &'a dyn Fn(f64, f64, f64, f64) -> Vec<u8>,
    /// The letter's bottom half without its tick, and its top half, each drawn through a
    /// transform from the half's own points (`letter.0` × `letter.1 / 2`).
    pub bottom: &'a dyn Fn(&mut Sheet, Transform),
    pub top: &'a dyn Fn(&mut Sheet, Transform),
    /// The tick in the bottom half (x, y, w, h), when the letter has one.
    pub tick: Option<(f32, f32, f32, f32)>,
    /// Bad news: the red ring (drawn 0 → 1) round its mark (its opacity), through a transform.
    pub ring: &'a dyn Fn(&mut Sheet, Transform, f64, f64),
    /// Whether anybody flew to GitHub for this.
    pub butterfly: bool,
}

fn ease_in(x: f64) -> f64 {
    x * x * x
}

/// `Ease.spring`: a damped spring from 0 to 1 over normalised time `x`.
fn ease_spring(x: f64, bounce: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let zeta = 1.0 - bounce;
    let w = 9.0;
    let wd = w * (1.0 - zeta * zeta).sqrt();
    let v = 1.0 - (-zeta * w * x).exp() * ((wd * x).cos() + zeta * w / wd * (wd * x).sin());
    v + (1.0 - (1.0 - (-zeta * w).exp() * (wd.cos() + zeta * w / wd * wd.sin()))) * x
}

fn lerp(a: f64, b: f64, k: f64) -> f64 {
    a + (b - a) * k
}

/// The butterfly's sprite faces up: turn it to face along its path (radians).
fn facing(from: (f64, f64), to: (f64, f64)) -> f64 {
    (to.1 - from.1).atan2(to.0 - from.0) + std::f64::consts::FRAC_PI_2
}

/// Swift's reference clock now, for the wings' beat.
fn now_ref() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64()) - 978_307_200.0
}

/// The picture's room round the stage: the flight goes up past its top and out past its right.
const ROOM: (f32, f32) = (10.0, 30.0);

/// A half of the letter, printed once and kept (LRU-bounded): `draw` through a transform from
/// the half's own points, with 4 points of room round it.
fn half_picture(key: String, w: f32, h: f32, scale: f32, draw: &dyn Fn(&mut Sheet, Transform)) -> std::rc::Rc<(u32, u32, Vec<u8>)> {
    const HALVES_MAX: usize = 16;
    type Half = std::rc::Rc<(u32, u32, Vec<u8>)>;
    thread_local! {
        static HALVES: std::cell::RefCell<(std::collections::HashMap<String, (Half, u64)>, u64)> = Default::default();
    }
    let key = format!("{key}@{scale}");
    if let Some(h) = HALVES.with(|m| {
        let mut guard = m.borrow_mut();
        guard.1 = guard.1.wrapping_add(1);
        let tick = guard.1;
        let entry = guard.0.get_mut(&key)?;
        entry.1 = tick;
        Some(entry.0.clone())
    }) {
        return h;
    }
    let plate = Plate { w: w + 8.0, h: h + 8.0, scale };
    let (pw, ph) = plate.px();
    let mut sh = Sheet::new(plate, 0.0, 0.0, 0.0);
    draw(&mut sh, Transform::from_translate(4.0, 4.0));
    let out = std::rc::Rc::new((pw, ph, sh.rgba()));
    HALVES.with(|m| {
        let mut guard = m.borrow_mut();
        guard.1 = guard.1.wrapping_add(1);
        let tick = guard.1;
        guard.0.insert(key, (out.clone(), tick));
        while guard.0.len() > HALVES_MAX {
            if let Some(oldest) = guard.0.iter().min_by_key(|(_, (_, t))| *t).map(|(k, _)| k.clone()) {
                guard.0.remove(&oldest);
            } else {
                break;
            }
        }
    });
    out
}

/// The tick drawn in `k` of the way (`HandTick().trim(to:)`), as a polyline along its curves.
fn tick_drawn(w: f32, h: f32, k: f64) -> Option<tiny_skia::Path> {
    if k >= 1.0 {
        return pen::hand_tick(w, h).skia();
    }
    let q = |p0: (f32, f32), c: (f32, f32), p1: (f32, f32), u: f32| {
        let v = 1.0 - u;
        (v * v * p0.0 + 2.0 * v * u * c.0 + u * u * p1.0, v * v * p0.1 + 2.0 * v * u * c.1 + u * u * p1.1)
    };
    let mut pts = vec![];
    let (a, b, c) = ((0.0, h * 0.55), (w * 0.36, h), (w, 0.0));
    for i in 0..=20 {
        pts.push(q(a, (w * 0.2, h * 0.75), b, i as f32 / 20.0));
    }
    for i in 1..=20 {
        pts.push(q(b, (w * 0.55, h * 0.35), c, i as f32 / 20.0));
    }
    let lens: Vec<f32> = pts.windows(2).map(|p| (p[1].0 - p[0].0).hypot(p[1].1 - p[0].1)).collect();
    let total: f32 = lens.iter().sum();
    let mut left = total * k as f32;
    if left <= 0.0 {
        return None;
    }
    let mut pb = tiny_skia::PathBuilder::new();
    pb.move_to(pts[0].0, pts[0].1);
    for (i, l) in lens.iter().enumerate() {
        if left >= *l {
            pb.line_to(pts[i + 1].0, pts[i + 1].1);
            left -= l;
        } else {
            let u = left / l;
            pb.line_to(pts[i].0 + (pts[i + 1].0 - pts[i].0) * u, pts[i].1 + (pts[i + 1].1 - pts[i].1) * u);
            break;
        }
    }
    pb.finish()
}

/// The seal on the back of the letter's top half: a printed pink sticker with a ✻ holding the
/// fold shut, turned −4°, in the middle of the half (`w` × `h` points).
fn seal_into(sh: &mut Sheet, at_: Transform, w: f32, h: f32, wide: bool, scale: f32) {
    let (sw, shh) = if wide { (22.0, 17.0) } else { (13.0, 10.0) };
    let turn = at_.pre_translate((w - sw) / 2.0, (h - shh) / 2.0).pre_concat(Transform::from_rotate_at(-4.0, sw / 2.0, shh / 2.0));
    let plate = Plate { w: sw, h: shh, scale };
    let mask = plate.fill(&pen::hand_rect(65, 0.5, 0.0, true, 0.0, 0.0, sw, shh).skia().unwrap());
    let pink = riso::print(&plate, ink::PINK, 65, &mask, 1.0);
    let (pw, ph) = plate.px();
    sh.picture_at(&pink, pw, ph, sw, shh, turn, 1.0);
    // The one canonical brand star (`crate::star::fill_sheet`), upright on the tilted seal.
    crate::star::fill_sheet(sh, turn, sw / 2.0, shh / 2.0, crate::star::seal_radius(wide), ink::PAPER, 1.0);
}

/// The scene at moment `m`: a picture `ROOM` bigger round the stage (the flight goes past
/// it), and whether the butterfly is left out (settled: it beats its wings on its own).
pub fn scene_live(st: &Stage, m: &Moment, art: &Art, scale: f32) -> (Img, bool) {
    let settled = m.settled();
    let plate = Plate { w: st.size.0 + ROOM.0 * 2.0 + st.reach, h: st.size.1 + ROOM.1 + ROOM.0, scale };
    if settled {
        // Under Reduce Motion the butterfly sits still on the bud, part of the picture; else
        // it beats its wings on its own (`resting_butterfly`).
        let key = format!("letter-live-{}-{}-{}-{}", st.wide, m.failed, m.reduce, art.key);
        // Drawn at a moment well after every beat, whichever frame first gets here.
        let rest = Moment { t: 30.0, a: Some(20.0), ..*m };
        let img = riso::cached(key, &plate, || scene_rgba(st, &rest, art, &plate, m.reduce && art.butterfly));
        return (img, true);
    }
    let (pw, ph) = plate.px();
    (riso::frame_image(pw, ph, scene_rgba(st, m, art, &plate, art.butterfly)), false)
}

/// The resting wings over a settled scene: (picture, where in the stage, wide, tall).
pub fn resting_butterfly(st: &Stage, failed: bool, scale: f32) -> (Img, f32, f32, f32, f32) {
    let b = st.butterfly;
    let raw = garden::butterfly_raw();
    let img = riso::cached_crisp("letter-butterfly".into(), raw.0, || raw.1.clone(), b, scale);
    let wings = (0.45 + 0.2 * (now_ref() * 2.4).sin().max(0.0)) as f32;
    // On the bloom, lifted 4 as it opened; on the shut bud when the answer was a failure.
    let perch = (st.root.0 as f32 + 4.0, st.root.1 as f32 - st.bud as f32 - if failed { 0.0 } else { 4.0 });
    (img, perch.0 - b * wings / 2.0, perch.1 - b / 2.0, b * wings, b)
}

fn scene_rgba(st: &Stage, m: &Moment, art: &Art, plate: &Plate, with_butterfly: bool) -> Vec<u8> {
    let scale = plate.scale;
    let mut sh = Sheet::new(Plate { w: plate.w, h: plate.h, scale }, 0.0, 0.0, 0.0);
    sh.turn = Transform::from_translate(ROOM.0, ROOM.1);
    let id = Transform::identity();
    let (t, a, failed, reduce) = (m.t, m.a, m.failed, m.reduce);
    let still = reduce;
    let p = (t / LOOP).rem_euclid(1.0);
    let now = if still { NOW_REF } else { now_ref() };

    // The bud grows up on the click, then opens on a good answer.
    let grow = if still || a.is_some() && t > 1.0 { 1.0 } else { ease_spring(seg(t, 0.0, 0.5), 0.2) };
    let open = a.map_or(0.0, |a| if failed { 0.0 } else if reduce { (a / 0.3).clamp(0.0, 1.0) } else { ease_out(seg(a, 1.15, 0.45)) });
    let sway = if still { 0.0 } else { a.map_or((p * 2.0 * std::f64::consts::PI).sin() * 3.0, |a| (seg(a, 1.15, 0.45) * std::f64::consts::PI).sin() * 2.0) };

    // The butterfly.
    let flapping = 0.3 + 0.7 * (now * 2.0 * std::f64::consts::PI * 7.0).sin().abs();
    let resting_wings = 0.45 + 0.2 * (now * 2.4).sin().max(0.0);
    let perch = (st.root.0 + 4.0, st.root.1 - st.bud - open * 4.0);
    let (mut fly, mut heading, mut flap, mut shown) = (perch, 0.0, resting_wings, 1.0);
    if !still {
        if let Some(a) = a {
            if a < 0.65 {
                let k = ease_out(seg(a, 0.0, 0.65));
                fly = along(st.back, k);
                heading = facing(fly, along(st.back, k + 0.01)) * (1.0 - k * 0.6);
                flap = flapping;
                shown = seg(k, 0.0, 0.08);
            } else {
                let k = ease_in_out(seg(a, 0.65, 0.5));
                let from = st.back[st.back.len() - 1];
                fly = (lerp(from.0, perch.0, k), lerp(from.1, perch.1, k) - (k * std::f64::consts::PI).sin() * 14.0);
                heading = if k < 1.0 { 20.0 * (1.0 - k) } else { 0.0 };
                flap = if k < 1.0 { flapping } else { resting_wings };
            }
        } else if t > 0.25 {
            let k = ease_in_out(seg(t, 0.25, 0.9));
            fly = along(st.out, k);
            heading = facing(fly, along(st.out, k + 0.01));
            flap = flapping;
            shown = 1.0 - seg(k, 0.86, 0.14);
        }
    }

    // The sky rises with the bud; a good answer sends the cloud off and brings the sun up.
    let good = a.is_some() && !failed;
    let clears = a.map_or(0.0, |a| if good { if reduce { 1.0 } else { ease_in_out(seg(a, 1.15 - 0.35, 0.9)) } } else { 0.0 });
    let sun_up = a.map_or(0.0, |a| if good { if reduce { 1.0 } else { ease_out(seg(a, 1.15, 0.8)) } } else { 0.0 });
    let drift = if still { 0.0 } else { (now * 0.7).sin() * 3.0 };
    let (sx, sy, sw, shh) = st.sky;
    let gloom = a.map_or(0.0, |a| if !failed { 0.0 } else if reduce { 1.0 } else { ease_in_out(seg(a, 0.8, 0.9)) });
    let sky_rgba = (art.sky)(clears, sun_up, drift, gloom);
    let (spw, sph) = Plate { w: sw, h: shh, scale }.px();
    let rise = grow as f32;
    let sky_at = id.pre_translate(sx + sw / 2.0, sy + shh).pre_scale(rise, rise).pre_translate(-sw / 2.0, -shh);
    sh.picture_at(&sky_rgba, spw, sph, sw, shh, sky_at, 1.0);

    // The dotted path: drawn behind it on the way out, pulsing while it's away, gone on the answer.
    let out_drawn = if still { 0.0 } else if a.is_none() { ease_in_out(seg(t, 0.25, 0.9)) } else { 1.0 };
    let out_fade = a.map_or(1.0, |a| 1.0 - seg(a, 0.0, 0.5));
    let pulsing = a.is_none() && t > 0.25 + 0.9;
    let back_drawn = if still { 0.0 } else { a.map_or(0.0, |a| ease_out(seg(a, 0.0, 0.65)) * (1.0 - seg(a, ENDING, 0.0))) };
    for i in 0..st.out_dots {
        let k = (i as f64 + 0.5) / st.out_dots as f64;
        if k >= out_drawn {
            break;
        }
        let wave = if pulsing { 0.25 + 0.75 * ((1.0 + ((k - p) * 4.0 * std::f64::consts::PI).sin()) / 2.0).powi(2) } else { 0.75 };
        let q = along(st.out, k);
        sh.fill_at(&crate::icons::circle(q.0 as f32, q.1 as f32, 1.2), id, hue::I12, (wave * out_fade * 0.75) as f32);
    }
    for i in 0..st.back_dots {
        let k = (i as f64 + 0.5) / st.back_dots as f64;
        if k >= back_drawn {
            break;
        }
        let q = along(st.back, k);
        let o = 0.3 * a.map_or(1.0, |a| 1.0 - seg(a, 1.2, 0.5));
        sh.fill_at(&crate::icons::circle(q.0 as f32, q.1 as f32, 1.0), id, hue::I12, o as f32);
    }

    // The flower: a bud swaying from the root, opening when the answer is good.
    let bud = st.bud as f32;
    let plant = id.pre_translate((st.root.0 - st.bud / 2.0) as f32, (st.root.1 - st.bud) as f32)
        .pre_concat(Transform::from_rotate_at(sway as f32, bud / 2.0, bud))
        .pre_translate(bud / 2.0, bud).pre_scale(grow as f32, grow as f32).pre_translate(-bud / 2.0, -bud);
    if open < 1.0 {
        let closed = garden::flower_raw(false, scale);
        sh.picture_at(&closed.1, closed.0, closed.0, bud, bud, plant, (1.0 - open) as f32);
    }
    if open > 0.0 {
        let opened = garden::flower_raw(true, scale);
        let overshoot = if open >= 1.0 { 1.0 } else { open + (open * std::f64::consts::PI).sin() * 0.12 };
        let pop = (0.85 + 0.15 * overshoot) as f32;
        let popped = plant.pre_translate(bud / 2.0, bud).pre_scale(pop, pop).pre_translate(-bud / 2.0, -bud);
        sh.picture_at(&opened.1, opened.0, opened.0, bud, bud, popped, open as f32);
    }

    // Bad news: the red ring round its mark.
    if failed && let Some(a) = a {
        let drawn = if reduce { 1.0 } else { ease_out(seg(a, 0.9, 0.4)) };
        let q = if reduce { 1.0 } else { seg(a, 0.9 + 0.25, 0.2) };
        (art.ring)(&mut sh, id, drawn, q);
    }

    // The letter: hanging under the butterfly, folded; dropped by the heading; opened.
    if let (Some(a), false) = (a, failed) {
        let (w, h) = st.letter;
        let half = h / 2.0;
        let landed = st.back[st.back.len() - 1];
        let (centre, k_scale, tilt) = if reduce {
            (st.letter_at, 1.0, -3.0)
        } else if a < 0.65 {
            ((fly.0, fly.1 + 15.0), st.carried, (a * 11.0).sin() * 6.0)
        } else {
            let k = seg(a, 0.65, 0.3);
            ((lerp(landed.0, st.letter_at.0, k), lerp(landed.1 + 15.0, st.letter_at.1, ease_in(k))), lerp(st.carried, 1.0, ease_out(k)),
             lerp(10.0, -3.0, ease_spring(seg(a, 0.65, 0.6), 0.35)))
        };
        let unfold = if reduce { 1.0 } else if a < 0.95 { 0.0 } else { ease_spring(seg(a, 0.95, 0.52), 0.22) };
        let fold = 180.0 * (1.0 - unfold);
        let lift = (1.0 - unfold.min(1.0)) * -(h as f64) / 4.0 * k_scale;
        let fade = if reduce { (a / 0.3).clamp(0.0, 1.0) } else { 1.0 };
        let tick = if reduce { 1.0 } else { ease_out(seg(a, 0.95 + 0.3, 0.3)) };
        let at_ = id.pre_translate(centre.0 as f32, (centre.1 + lift) as f32).pre_rotate(tilt as f32)
            .pre_scale(k_scale as f32, k_scale as f32).pre_translate(-w / 2.0, -h / 2.0);
        // Drawn on its own when it fades in (Reduce Motion), else straight on.
        let mut layer = (fade < 1.0).then(|| {
            let mut l = Sheet::new(Plate { w: plate.w, h: plate.h, scale }, 0.0, 0.0, 0.0);
            l.turn = sh.turn;
            l
        });
        let target = layer.as_mut().unwrap_or(&mut sh);
        let bottom = half_picture(format!("{}-bottom-{}", art.key, st.wide), w, half, scale, art.bottom);
        target.picture_at(&bottom.2, bottom.0, bottom.1, w + 8.0, half + 8.0, at_.pre_translate(-4.0, half - 4.0), 1.0);
        if let Some((tx, ty, tw, th)) = art.tick
            && let Some(path) = tick_drawn(tw, th, tick)
        {
            target.stroke_at(&path, at_.pre_translate(tx, half + ty), 2.4, ink::PINK_TEXT);
        }
        // The top half swings on the crease (its bottom edge): its front while open past
        // halfway, the seal on its back while folded down.
        let c = (fold.to_radians().cos()) as f32;
        let swing = at_.pre_translate(0.0, half).pre_scale(1.0, c).pre_translate(0.0, -half);
        if fold < 90.0 {
            let top = half_picture(format!("{}-top-{}", art.key, st.wide), w, half, scale, art.top);
            target.picture_at(&top.2, top.0, top.1, w + 8.0, half + 8.0, swing.pre_translate(-4.0, -4.0), 1.0);
        } else {
            let wide = st.wide;
            let back = half_picture(format!("seal-{}", st.wide), w, half, scale, &|sh: &mut Sheet, tf: Transform| {
                let sheet_seed = 63;
                let plate = Plate { w, h: half, scale };
                let mask = plate.fill(&pen::hand_rect(sheet_seed, 0.35, 0.0, true, 0.0, 0.0, w, half).skia().unwrap());
                let crema = riso::print(&plate, ink::CREMA, sheet_seed, &mask, 1.0);
                let (pw, ph) = plate.px();
                sh.picture_at(&crema, pw, ph, w, half, tf.pre_translate(1.5, 1.5), 1.0);
                sh.fill_at(&pen::hand_rect(sheet_seed, 0.35, 0.0, true, 0.0, 0.0, w, half).skia().unwrap(), tf, ink::PAPER, 1.0);
                // Upside down, so it reads the right way up once folded over.
                seal_into(sh, tf.pre_translate(0.0, half).pre_scale(1.0, -1.0), w, half, wide, scale);
                sh.stroke_at(&pen::hand_rect(sheet_seed + 9, 0.35, 2.5, false, 0.0, 0.0, w, half).skia().unwrap(), tf, 1.1, hue::I12);
            });
            target.picture_at(&back.2, back.0, back.1, w + 8.0, half + 8.0, swing.pre_translate(-4.0, -4.0), 1.0);
        }
        if let Some(l) = layer {
            let (pw, ph) = plate.px();
            let rgba = l.rgba();
            sh.turn = Transform::identity();
            sh.picture_at(&rgba, pw, ph, plate.w, plate.h, id, fade as f32);
            sh.turn = Transform::from_translate(ROOM.0, ROOM.1);
        }
    }

    if with_butterfly && shown > 0.0 {
        let b = st.butterfly;
        let wings = garden::butterfly_raw();
        let grow_b = if still || a.is_some() { 1.0 } else if t < 0.25 { grow as f32 } else { 1.0 };
        let at_ = id.pre_translate(fly.0 as f32, fly.1 as f32).pre_rotate(heading.to_degrees() as f32)
            .pre_translate(0.0, b / 2.0).pre_scale(grow_b, grow_b).pre_translate(0.0, -b / 2.0)
            .pre_scale(flap as f32, 1.0).pre_translate(-b / 2.0, -b / 2.0);
        sh.sprite_at(&wings.1, wings.0, wings.0, b, b, at_, shown as f32);
    }
    sh.rgba()
}

/// The live scene as an element the size of the stage: the picture spills out round it and is
/// drawn over what's next to it (the flight crosses the button), the resting wings over that.
/// Asks a `live` window for the next frame while anything moves.
pub fn scene_element(st: &Stage, m: &Moment, art: &Art, live: Option<&crate::interact::Live>, scale: f32) -> Div {
    let (img, settled) = scene_live(st, m, art, scale);
    let plate_w = st.size.0 + ROOM.0 * 2.0 + st.reach;
    let plate_h = st.size.1 + ROOM.1 + ROOM.0;
    let mut el = sized(st.size.0, st.size.1).child(gpui::deferred(at(printed(plate_w, plate_h, &img), -ROOM.0, -ROOM.1)).with_priority(1));
    if settled && !m.reduce && art.butterfly {
        let (wings, x, y, w, h) = resting_butterfly(st, m.failed, scale);
        el = el.child(gpui::deferred(at(printed(w, h, &wings), x, y)).with_priority(2));
    }
    // Settled, the wings still beat (Swift draws them thirty times a second); under Reduce
    // Motion or light mode nothing keeps repainting once the letter is in and the words and
    // button have changed (1.25 s after the answer).
    let light = crate::app::with_settings(|s| s.light_mode_active());
    if let Some(live) = live
        && !(settled && (m.reduce || light) && m.a.is_some_and(|a| a > 1.3))
    {
        live.anim.borrow_mut().moving = true;
    }
    el
}

thread_local! {
    /// The slip's update check, as its live window last saw it (`set_phase`).
    static PHASE: std::cell::RefCell<Option<crate::updater::Phase>> = const { std::cell::RefCell::new(None) };
}

/// The live slip, before it draws: where the update check stands, for its page's scene.
pub fn set_phase(phase: &crate::updater::Phase) {
    PHASE.with(|p| *p.borrow_mut() = Some(phase.clone()));
}

/// The compact letter: its sky, its halves (pen lines; the tick, the count or the ✻). In a live window it
/// plays from the update check's clocks.
fn compact_scene(outcome: &Outcome, scale: f32) -> Div {
    let failed = matches!(outcome, Outcome::Failed | Outcome::NotInstalled);
    let live = crate::interact::get().filter(|l| l.view.is_some());
    // An update that didn't go in isn't the check's answer: nothing to play.
    let playing = live.as_ref().filter(|_| *outcome != Outcome::NotInstalled);
    let m = playing
        .and_then(|l| PHASE.with(|ph| ph.borrow().as_ref().and_then(|ph| Moment::of(ph, failed, l.reduce_motion))))
        .unwrap_or_else(|| Moment::at_rest(outcome, failed));
    let outcome = outcome.clone();
    let key = format!("compact-{outcome:?}");
    let sky_ = move |clears: f64, sun_up: f64, drift: f64, gloom: f64| sky_patch(SKY.2, SKY.3, clears, sun_up, drift, gloom, scale);
    let o1 = outcome.clone();
    let bottom = move |sh: &mut Sheet, at_: Transform| letter_bottom(sh, at_, &o1, scale);
    let top = move |sh: &mut Sheet, at_: Transform| letter_top(sh, at_, scale);
    let (w, half) = (LETTER.0, LETTER.1 / 2.0);
    let tick = matches!(outcome, Outcome::UpToDate).then_some(((w - 18.0) / 2.0, (half - 13.0) / 2.0, 18.0, 13.0));
    let butterfly = outcome != Outcome::NotInstalled;
    let mark = if butterfly { "?" } else { "!" };
    let ring = move |sh: &mut Sheet, at_: Transform, drawn: f64, q: f64| crate::pages::updates::ring_drawn(sh, at_.pre_translate(COMPACT.letter_at.0 as f32 + 6.0 - 14.0, COMPACT.letter_at.1 as f32 - 4.0 - 14.0), 28.0, mark, drawn, q, scale);
    let art = Art { key, sky: &sky_, bottom: &bottom, top: &top, tick, ring: &ring, butterfly };
    scene_element(&COMPACT, &m, &art, live.as_ref(), scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_fit_keeps_short_titles_at_26pt_and_constrains_long_and_multiscript() {
        let col_w = 130.0;
        for short in ["Up to date", "Updates", "Iris 0.9.1", "2 new changes"] {
            let (sz, lines, trunc) = fit_title(short, col_w);
            assert_eq!(sz, 26.0, "short title {short:?} should keep 26pt (brush_w={})", brush_w(short, 26.0));
            assert_eq!(lines, vec![short]);
            assert!(!trunc);
        }

        for long in [
            "Update required",
            "Couldn't check",
            "Iris 0.12.0-rc.4",
            "1284 new changes",
            "Update to Iris 0.12.0-rc.4",
            "Update required — v0.12.0-rc.4",
            "发现新版本 Đặng Thị",
            "👩🏽‍💻 تحديث إيريس",
        ] {
            let (sz, lines, _trunc) = fit_title(long, col_w);
            assert!(!lines.is_empty() && lines.len() <= 2, "{long:?} produced {} lines", lines.len());
            assert!(sz <= 26.0 && sz >= 19.0);
            for line in &lines {
                assert!(
                    brush_w(line, sz) <= col_w + 1.0,
                    "title {long:?} line {line:?} at {sz}pt measured {:.1} > {col_w}",
                    brush_w(line, sz)
                );
            }
        }

        let huge = "Update required immediately for enterprise security compliance release v0.12.0-rc.4-hotfix.99";
        let (sz, lines, trunc) = fit_title(huge, col_w);
        assert_eq!(sz, 19.0);
        assert_eq!(lines.len(), 2);
        assert!(trunc);
        assert!(lines[1].ends_with('…'), "truncated title should end with ellipsis: {:?}", lines);

        let (_, empty_lines, empty_trunc) = fit_title("   \n\t ", col_w);
        assert!(empty_lines.is_empty() && !empty_trunc);
    }

    /// What Iris really writes on the page (updater.rs's titles and leads, both platforms' words),
    /// at the default slip's column: every title keeps its 26 pt on one line, every lead shows whole.
    #[test]
    fn real_update_pages_show_whole() {
        let inner = crate::slip::WIDTH - 32.0;
        let col_w = inner - 116.0 - 8.0;
        let failure: String = "The download from GitHub stopped halfway because the connection dropped; check your network and try again in a minute.".chars().take(120).collect::<String>();
        for lead in [
            "You have the latest Iris.",
            "Ready to install.",
            "Ready to install. Your settings stay.",
            "Download it, then replace Iris in Applications. Your settings stay.",
            "Download it and run the installer. Your settings stay.",
            "This copy of Iris wasn't installed from its project folder, so it can't update itself.",
            "Iris doesn't know where to get updates yet: its project folder isn't linked to GitHub.",
            failure.as_str(),
        ] {
            let (lines, trunc) = wrap_text(lead, body(), col_w, Some(LEAD_MAX_LINES));
            assert!(!trunc, "{lead:?} cut at {} lines: {lines:?}", lines.len());
        }
        let lines = |lead: &str| wrap_text(lead, body(), col_w, Some(LEAD_MAX_LINES)).0.len();
        for (title, lead) in [
            ("Up to date", "You have the latest Iris."),
            ("1 new change", "Ready to install."),
            ("Update needed", "Ready to install."),
            ("Iris 0.9.0 is out", "Ready to install. Your settings stay."),
            ("Iris 0.10.1 is out", "Download it, then replace Iris in Applications. Your settings stay."),
            ("Can't update", "This copy of Iris wasn't installed from its project folder, so it can't update itself."),
            ("Couldn't check", "The network is offline."),
            ("Couldn't update", failure.as_str()),
        ] {
            let (sz, out, trunc) = fit_title(title, title_room(col_w, inner, lines(lead)));
            assert_eq!((sz, out.len(), trunc), (26.0, 1, false), "{title:?} measured {:.1} at 26 pt", brush_w(title, 26.0));
        }
        // Beside the letter, a wider title steps down rather than run onto the envelope.
        let room = title_room(col_w, inner, lines("Ready to install."));
        let (sz, out, trunc) = fit_title("99 new changes", room);
        assert!(sz < 26.0 && out.len() == 1 && !trunc && brush_w("99 new changes", sz) <= room);
        // A short lead leaves the art beside the title: the title stops short of it.
        assert_eq!(title_room(col_w, inner, 1), col_w + TITLE_SPILL);
        assert_eq!(title_room(col_w, inner, 5), inner);
    }

    /// "Move this one to Applications first. From there it updates itself." stood in five lines of two
    /// words beside the letter.
    #[test]
    fn a_long_lead_goes_under_the_letter_and_a_short_one_stays_beside_it() {
        let beside = crate::slip::WIDTH - 32.0 - SIZE.0 - 8.0;
        for short in ["", "You have the latest Iris.", "Ready to install.", "Ready to install. Your settings stay.", "Couldn't reach GitHub. Check your connection and try again."] {
            assert!(!lead_goes_under(short, beside), "{short:?}");
        }
        for long in [
            "Move this one to Applications first. From there it updates itself.",
            "Download it, then replace Iris in Applications. Your settings stay.",
            "This version can paste the wrong text in some chat apps. Updating takes about a minute.",
        ] {
            assert!(lead_goes_under(long, beside), "{long:?}");
        }
    }

    #[test]
    fn letter_count_fit_keeps_small_counts_and_clamps_huge() {
        let max_w = LETTER.0 - 12.0;
        for n in [0usize, 1, 2, 9, 42, 99] {
            let (s, sz) = letter_count_fit(n);
            assert_eq!(s, n.to_string());
            assert_eq!(sz, 17.0);
            assert!(brush_box(&s, sz).1 <= max_w, "count {n} width {:.1} > {max_w}", brush_box(&s, sz).1);
        }
        for n in [100usize, 1284, 99999, usize::MAX] {
            let (s, sz) = letter_count_fit(n);
            assert_eq!(s, "99+");
            assert!(brush_box(&s, sz).1 <= max_w, "count {n} ('{s}' @ {sz}pt) width {:.1} > {max_w}", brush_box(&s, sz).1);
        }
    }

    #[test]
    fn changes_filtering_and_button_precedence() {
        let raw = vec![
            "".to_string(),
            "   ".to_string(),
            "  First real change  ".to_string(),
            "\n\t".to_string(),
            "Second".to_string(),
            "Third".to_string(),
            "Fourth".to_string(),
            "Fifth".to_string(),
            "Sixth".to_string(),
            "Seventh".to_string(),
        ];
        let clean = clean_changes(&raw);
        assert_eq!(clean.len(), 7);
        assert_eq!(clean[0], "First real change");
        assert_eq!(clean.len().saturating_sub(5), 2);

        // Blank-only changes must not trigger orphan button or ticks.
        let blank_only = Page {
            title: "Updates".into(),
            lead: "".into(),
            outcome: Outcome::Looking,
            changes: vec!["".into(), "   ".into()],
            button: None,
            other: None, warning: false,
            progress: None,
        };
        assert!(buttons(&blank_only).is_empty());

        // Explicit button overrides default "Update & reopen" even when changes are non-empty.
        let cancel_with_changes = Page {
            title: "Updating".into(),
            lead: "Downloading…".into(),
            outcome: Outcome::Changes(3),
            changes: vec!["Item 1".into()],
            button: Some("Cancel"),
            other: None, warning: false,
            progress: None,
        };
        assert_eq!(page_button_spec(&cancel_with_changes, true), Some(("Cancel", false)));
        assert_eq!(buttons(&cancel_with_changes), [("page-action", "Cancel")]);

        let dl_with_changes = Page { button: Some("Download"), ..cancel_with_changes.clone() };
        assert_eq!(page_button_spec(&dl_with_changes, true), Some(("Download", true)));

        let default_with_changes = Page { button: None, ..cancel_with_changes.clone() };
        assert_eq!(page_button_spec(&default_with_changes, true), Some(("Update & reopen", true)));

        let retry_only = Page { changes: vec![], button: Some("Try again"), ..cancel_with_changes };
        assert_eq!(page_button_spec(&retry_only, false), Some(("Try again", false)));
    }

    #[test]
    fn wrap_text_handles_urls_cjk_rtl_zwj_and_newlines() {
        let w = 130.0;
        // 1. Long unbreakable URL + path clamps to 4 lines with trailing ellipsis.
        let url = "Visit https://example.com/workspaces/acme/projects/q3-launch/docs/9f8e7d6c5b4a?tab=comments&mode=review for details";
        let (lines, trunc) = wrap_text(url, body(), w, Some(4));
        assert_eq!(lines.len(), 4);
        assert!(trunc);
        assert!(lines[3].ends_with('…'));
        for l in &lines {
            assert!(measured_w(body(), l) <= w + 1.0, "URL line {l:?} width {:.1} > {w}", measured_w(body(), l));
        }

        // 2. Explicit newlines clamp strictly to 2 lines with ellipsis.
        let multi = "Line one: improved paste reliability\nLine two: fixed clipboard restore\nLine three: extra detail";
        let (lines, trunc) = wrap_text(multi, body(), 234.0, Some(2));
        assert_eq!(lines.len(), 2, "expected 2 lines, got {:?}", lines);
        assert!(trunc);
        assert!(lines[1].ends_with('…'));

        // 3. CJK without spaces wraps cleanly inside narrow width (both fitting and clamping).
        let cjk_fit = "王秀英请更新到最新版本以修复剪贴板问题";
        let (lines, trunc) = wrap_text(cjk_fit, body(), w, Some(4));
        assert!(lines.len() >= 2 && lines.len() <= 4 && !trunc, "fitting CJK: {:?}", lines);
        for l in &lines {
            assert!(measured_w(body(), l) <= w + 1.0, "CJK line {l:?} width {:.1} > {w}", measured_w(body(), l));
        }
        let cjk_long = "王秀英请更新到最新版本以修复剪贴板和长段落自动换行与标点对齐以及多语言排版溢出问题请立即安装更新以确保稳定运行";
        let (lines, trunc) = wrap_text(cjk_long, body(), w, Some(4));
        assert_eq!(lines.len(), 4);
        assert!(trunc);
        assert!(lines[3].ends_with('…'));
        for l in &lines {
            assert!(measured_w(body(), l) <= w + 1.0, "CJK long line {l:?} width {:.1} > {w}", measured_w(body(), l));
        }

        // 4. RTL Arabic preserves logical top-to-bottom order and keeps start under clamping.
        let rtl = "مرحباً نور الهدى عبد الرحمن يتوفر إصدار جديد جاهز للتثبيت مع تحسينات للأداء";
        let (lines, trunc) = wrap_text(rtl, body(), w, Some(2));
        assert_eq!(lines.len(), 2);
        assert!(trunc);
        assert!(lines[0].starts_with("مرحباً"), "RTL line 1 should start with first logical word: {:?}", lines);
        assert!(lines[1].ends_with('…'));

        // 5. ZWJ emoji sequence is never broken mid-cluster.
        let zwj = "👩🏽‍💻 Priya & 🦊 Fox: grapheme-safe truncation prevents broken emoji sequences in long release notes";
        let (lines, trunc) = wrap_text(zwj, body(), 180.0, Some(2));
        assert_eq!(lines.len(), 2);
        assert!(trunc);
        assert!(lines[0].contains("👩🏽‍💻"), "ZWJ emoji should stay intact: {:?}", lines);
        assert!(lines[1].ends_with('…'));

        // 6. Blank/whitespace-only string yields empty lines without truncation.
        let (blank, btrunc) = wrap_text("   \n\t  ", body(), w, Some(4));
        assert!(blank.is_empty() && !btrunc);
    }
}
