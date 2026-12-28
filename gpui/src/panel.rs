//! The answer panel (`PanelView`): a slip of paper over the text box. The tone row, the
//! answer with Iris's words printed on a pink marker and removals crossed out in blue pencil, and the
//! bottom row: what you need to know, the app Replace types into, and the one button.

use std::borrow::Cow;
use std::cell::{OnceCell, RefCell};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use gpui::{AnyElement, Bounds, BoxShadow, Div, HighlightStyle, InteractiveElement, IntoElement, ParentElement, Pixels, Point, Role, ScrollHandle, StatefulInteractiveElement,
           Styled, StyledText, canvas, div, point, px, size};
use unicode_segmentation::UnicodeSegmentation;

use crate::model::{Action, AppLabel, Note, One, Panel, Phase, Seg, TONES};
use crate::panel_keys::{About, Action as Does, Keymap};
use crate::store::KeyCombo;
use crate::parts::*;
use crate::riso::{self, Img, Plate, Rgb8, col, hue, ink, over};

pub const WIDTH: f32 = 620.0;
pub const MIN_WIDTH: f32 = 280.0;
/// The paper's shadow (`paperShadow`): a sheet pulled in at the sides, dropped, and blurred.
const SHADOW_PULL: f32 = 16.0;
const SHADOW_DROP: f32 = 18.0;
const SHADOW_BLUR: f32 = 18.0;
/// Room around the paper for its shadow (`PanelView.margin`): at the sides, over it and under it. GPUI
/// draws a blur three times its size out, and all of that has to fit: what doesn't is cut in a straight
/// line, which showed across the text box under the panel. The window still stops at the screen's end,
/// where the shadow runs off it (a tall paper stands 8 points above that end).
pub const MARGIN: (f32, f32, f32) = (3.0 * SHADOW_BLUR - SHADOW_PULL, 3.0 * SHADOW_BLUR - SHADOW_DROP, 3.0 * SHADOW_BLUR + SHADOW_DROP);
const SUB: f32 = 13.5;
/// Room round the answer's words where they'd be cut (scrolling, or the paper changing height),
/// for the pen ring on a fix at their edge.
const EDGE: f32 = 5.0;
pub const LINE: f32 = 17.0;
pub const LINE_GAP: f32 = 5.0;
/// The paper without its answer: the tones, the rules and the bottom row (measured live as
/// `panel_chrome_h`; this is its usual height).
pub const CHROME: f32 = 137.0;
/// Share of usable display height the paper may occupy before scrolling internally (`DESIGN.md`).
pub const MAX_HEIGHT_SCREEN_FRACTION: f32 = 0.5;
/// Small-screen floor so 768p / 200%-DPI displays still show at least seven readable lines.
pub const MIN_PAPER_HEIGHT: f32 = 308.0;
/// Tall-monitor ceiling so giant 4K / portrait displays never open an unwieldy wall of paper
/// (matches `1440 pt * 0.5`, leaving normal laptops and 1080p/1440p screens untouched).
pub const MAX_PAPER_HEIGHT: f32 = 720.0;
/// How far the words fade into the paper at a scrolling answer's edge.
const FADE: f32 = 26.0;
/// The paper under the answer, above the rule over the bottom row.
const BELOW_ANSWER: f32 = 12.0;
/// Cap on rendered draft characters (`Rewriter.maxInputCharacters`) so an oversized capture
/// waiting on `TOO_LONG` never builds hundreds of unvirtualized rows on the main thread.
const MAX_DRAFT_GRAPHEMES: usize = 6_000;
/// Clamped line count for the `"You wrote:"` caption on translated answers.
const MAX_YOU_WROTE_LINES: usize = 3;

thread_local! {
    /// Current panel paper width: `WIDTH` (620 pt) on normal screens, shrunk smoothly on narrow
    /// or 200%-scaled displays so the paper and `Replace` stay fully on screen.
    static PANEL_W: std::cell::Cell<f32> = const { std::cell::Cell::new(WIDTH) };
    /// The most of the answer the paper shows before it scrolls (`set_max_body`): unlimited
    /// until a live panel says how much of the screen it may take.
    static MAX_BODY: std::cell::Cell<f32> = const { std::cell::Cell::new(f32::INFINITY) };
}

/// Active paper width in points (`WIDTH` by default).
pub fn width() -> f32 {
    PANEL_W.get()
}

/// Sets the paper width for subsequent panel layouts, clamped to `[MIN_WIDTH, WIDTH]`.
pub fn set_width(w: f32) {
    PANEL_W.set(w.clamp(MIN_WIDTH, WIDTH));
}

/// Paper width suited for a screen `visible_w` points wide: full `620 pt` when the flower and
/// paper fit side by side (`>= 740 pt`), otherwise shrunk to fit the viewport cleanly.
pub fn width_for_screen(visible_w: f32) -> f32 {
    if visible_w < 740.0 {
        (visible_w - 16.0).clamp(MIN_WIDTH, WIDTH)
    } else {
        WIDTH
    }
}

/// The paper's margin either side of its words.
const SIDE: f32 = 16.0;

/// Horizontal room for body text and footer content inside the paper's side margins.
fn text_w() -> f32 {
    (width() - 2.0 * SIDE).max(120.0)
}

/// How far the answer's lines may run: to where the pen rule under them ends, a little short of
/// the paper's margin, so a line that fills its room (and the pink on its last word) doesn't look
/// as if it's running off the paper.
fn words_w() -> f32 {
    text_w() - 6.0
}

/// The most the answer's lines may be drawn wider than the paper while it unrolls: into its
/// margin, never past its edge.
fn words_room() -> f32 {
    1.0 + (SIDE - 4.0) / text_w()
}

/// A scrolling answer's window onto its words: its room and the paper under it, so the words
/// run on to the rule over the bottom row and fade into the paper there, with no blank strip.
fn viewport() -> f32 {
    MAX_BODY.get() + BELOW_ANSWER
}

/// How tall an answer `whole` points tall is to scroll through: past its last line there's room
/// for the box round a fix there, as `EDGE` leaves at the other sides.
fn scroll_height(whole: f32) -> f32 {
    if whole > viewport() { whole + EDGE } else { whole }
}

/// The answer's room on a screen `screen_h` points tall: the paper grows with the answer to
/// about half the screen (never less than the panel's own window holds), and a longer answer
/// scrolls inside it.
pub fn max_body(screen_h: f32) -> f32 {
    // Always ending halfway through a line, so the cut line says there's more on any screen.
    let room = (screen_h * MAX_HEIGHT_SCREEN_FRACTION).clamp(MIN_PAPER_HEIGHT, MAX_PAPER_HEIGHT) - CHROME;
    let lines = ((room - LINE / 2.0) / (LINE + LINE_GAP)).floor().max(1.0);
    lines * (LINE + LINE_GAP) + LINE / 2.0
}

/// The room the next panels' answers get (`max_body`).
pub fn set_max_body(h: f32) {
    MAX_BODY.set(h);
}

/// What a view needs from the app besides the panel: the scale, the app icons, and what a
/// click on a tone does (none in a snapshot).
pub struct Look<'a> {
    pub scale: f32,
    pub icon: &'a dyn Fn(&str) -> Option<(Vec<u8>, u32)>,
    pub pick: Option<&'a dyn Fn(usize) -> crate::interact::Act>,
    /// What a click on fix `i`'s mark does: turns it off, or on again (`marks`).
    pub fix: Option<&'a dyn Fn(usize) -> crate::interact::Act>,
    /// What a click on the button does (live only).
    pub act: Option<crate::interact::Act>,
    /// Optional quiet update strip below the footer: `(lead_text, action_label, on_click)`.
    pub update_strip: Option<(String, String, crate::interact::Act)>,
    /// Seconds since entering `Phase::Preparing` (`None` in static snapshots → beat 0 at rest).
    pub preparing_elapsed: Option<f32>,
    /// When, on that clock, the words about a long load begin (`loading_note::LATE_FROM`).
    pub late_from: Option<f32>,
    /// Leaving `Phase::Preparing` into `Phase::Generating(_)`: `(frozen_t, exit_elapsed_s)` for
    /// a calm `150 ms` exit dissolve.
    pub waking_exit: Option<(f32, f32)>,
}

#[cfg(feature = "tooling")]
pub fn panel(p: &Panel, look: &Look) -> Div {
    panel_with_body_h(p, look, None)
}

/// Fits tone tab labels inside `avail` points: uses the standard 18 pt gap when all tabs fit,
/// tightens gap gently to 12 pt if that's enough, otherwise distributes remaining width fairly
/// (keeping short tabs intact and grapheme-truncating only the longest labels with `…`).
fn fit_tones(raw_labels: &[&str], avail: f32) -> (Vec<String>, f32) {
    let n = raw_labels.len();
    if n == 0 {
        return (vec![], 18.0);
    }
    let nat: Vec<f32> = raw_labels.iter().map(|l| crate::parts::tone_tab_size(l).0).collect();
    let total: f32 = nat.iter().sum();
    let gaps = (n.saturating_sub(1)) as f32;
    if total + 18.0 * gaps <= avail + 0.5 {
        return (raw_labels.iter().map(|s| (*s).to_string()).collect(), 18.0);
    }
    if total + 12.0 * gaps <= avail + 0.5 {
        return (raw_labels.iter().map(|s| (*s).to_string()).collect(), 12.0);
    }
    let gap = if avail < 360.0 { 8.0 } else { 10.0 };
    let budget = (avail - gap * gaps).max(n as f32 * 24.0);
    // Water-filling allocation: short tabs keep their natural width; wide tabs share what's left.
    let mut alloc = vec![0.0f32; n];
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| nat[a].total_cmp(&nat[b]));
    let mut remaining = budget;
    let mut left = n;
    for idx in order {
        let fair = remaining / left as f32;
        let give = nat[idx].min(fair);
        alloc[idx] = give;
        remaining = (remaining - give).max(0.0);
        left -= 1;
    }
    let shown = raw_labels
        .iter()
        .enumerate()
        .map(|(i, label)| {
            if nat[i] <= alloc[i] + 0.5 {
                (*label).to_string()
            } else {
                cut_tab_label(label, alloc[i])
            }
        })
        .collect();
    (shown, gap)
}

/// Cuts a tone tab's name in the middle on grapheme boundaries ("Pro…l", "Prof…al") until
/// `tone_tab_size(cand).0 <= max_w`, so it keeps its ending as well as its start. The start keeps
/// about two thirds of the letters; with fewer than 3 letters left it keeps only the start.
fn cut_tab_label(label: &str, max_w: f32) -> String {
    if crate::parts::tone_tab_size(label).0 <= max_w {
        return label.to_string();
    }
    let gs: Vec<&str> = label.graphemes(true).collect();
    let mut best = String::from("…");
    for kept in 1..gs.len() {
        let tail = if kept >= 3 { kept / 3 } else { 0 };
        let head: String = gs[..kept - tail].concat();
        let end: String = gs[gs.len() - tail..].concat();
        let cand = format!("{}…{}", head.trim_end(), end.trim_start());
        if crate::parts::tone_tab_size(&cand).0 <= max_w {
            best = cand;
        } else {
            break;
        }
    }
    best
}

/// Builds the answer panel, optionally using a pre-evaluated animated `(body_h, height_moving)`
/// from `opening::scene` so the paper's height and bottom-anchored placement stay in lockstep on
/// the exact same frame with zero frame lag.
pub fn panel_with_body_h(p: &Panel, look: &Look, body_h_override: Option<(f32, bool)>) -> Div {
    let scale = look.scale;
    let pw = width();
    let tw = text_w();
    // Each tab a button of the shared kit (`ToneTabs`): it darkens under the pointer, squeezes to
    // 0.97 while held, cross-fades between mono and brush in lockstep with the fresh painted pink
    // brushstroke (`210 ms` ease-out, or `150 ms` cross-fade under Reduce Motion).
    let l = crate::interact::get().unwrap_or_else(crate::interact::Live::still);
    let raw_labels: Vec<&str> = {
        let cleaned: Vec<&str> = p.tones.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
        if cleaned.is_empty() { TONES.to_vec() } else { cleaned }
    };
    let (shown_labels, tab_gap) = fit_tones(&raw_labels, tw);
    let shown_refs: Vec<&str> = shown_labels.iter().map(String::as_str).collect();
    let selected = p.selected.min(shown_refs.len().saturating_sub(1));
    let marker = tone_marker_live_gap(&l, "panel-tones", &shown_refs, selected, tab_gap, Side::Left, scale);
    let mut tabs = div().id("tones").role(Role::TabList).aria_label("Tone")
        .relative().w(z(tw)).flex().flex_row().gap(z(tab_gap)).child(marker);
    let label_curve = if l.reduce_motion { crate::interact::Curve::FAST } else { crate::interact::Curve::Ease(0.21) };
    for (i, label) in shown_refs.iter().enumerate() {
        let chosen = i == selected;
        let full_label = raw_labels[i];
        let (w, h) = crate::parts::tone_tab_size(label);
        let chosen_k = l.track(&format!("panel-tone-sel-{i}"), chosen as u8 as f32, label_curve);
        let label_s = (*label).to_string();
        let tab = crate::interact::pressable(&l, &format!("tone-{i}"), w, h, 0.97, look.pick.map(|pick| pick(i)),
            move |hover| crate::parts::tone_tab_blend(&label_s, chosen_k, hover).into_any_element());
        // Buttons, as Swift's `ToneTabs` are (each a `Button`, the chosen one selected).
        let mut tab = tab.role(Role::Button).aria_label(full_label).aria_selected(chosen);
        if *label != full_label {
            let full = full_label.to_string();
            tab = tab.tooltip(move |_, cx| crate::parts::tooltip_view(full.clone(), cx));
        }
        tabs = tabs.child(tab);
    }

    // Critically damped body height (`240 ms`, `0.0` bounce — never wobbles reading text) paired
    // with a calm in-place simultaneous dissolve (`95 ms` out / `160 ms` in, `0 ms` queue).
    let nat_h = natural_height(p);
    let (cur_h, height_moving) = match body_h_override {
        Some(v) => v,
        None if l.view.is_some() => l.spring("panel-body-h", nat_h.min(MAX_BODY.get()), body_spring(p), 0.0),
        None => (nat_h.min(MAX_BODY.get()), false),
    };
    let swap_key = body_swap_key(p, selected);
    let swap_dur = if l.reduce_motion { 0.14 } else { 0.16 };
    let swap = if l.view.is_some() {
        l.body_swap(p, swap_key.clone(), swap_dur)
    } else {
        None
    };
    let scrolls = !(height_moving || swap.is_some()) && nat_h > MAX_BODY.get() + 0.5;
    let body = if height_moving || swap.is_some() {
        // Cut a little outside the words, so the ring round a fix at their edge stays whole, and
        // at the paper's own edge on the right (`content_view`).
        let mut stage = sized(tw, cur_h.max(0.0));
        let vis_in = Some((0.0, cur_h.max(0.0) + 44.0));
        let (in_alpha, in_dy) = match swap {
            Some((out_panel, elapsed)) => {
                let out_scroll = scrolled(&out_panel);
                let out_y = (-out_scroll).max(0.0);
                let vis_out = Some((out_y, out_y + cur_h.max(0.0) + 44.0));
                if l.reduce_motion {
                    let a = ds_curve((elapsed / 0.14).clamp(0.0, 1.0));
                    if a < 0.996 {
                        stage = stage.child(at(content_view(&out_panel, scale, vis_out, None).opacity(1.0 - a), 0.0, out_scroll));
                    }
                    (a, 0.0)
                } else {
                    let out_k = ds_curve((elapsed / 0.095).clamp(0.0, 1.0));
                    let in_k = ds_curve((elapsed / 0.16).clamp(0.0, 1.0));
                    if out_k < 0.996 {
                        stage = stage.child(at(content_view(&out_panel, scale, vis_out, None).opacity(1.0 - out_k), 0.0, out_scroll - 1.5 * out_k));
                    }
                    (in_k, 2.5 * (1.0 - in_k))
                }
            }
            None => (1.0, 0.0),
        };
        let incoming = if in_alpha < 0.996 {
            content_view(p, scale, vis_in, look.fix).opacity(in_alpha)
        } else {
            content_view(p, scale, vis_in, look.fix)
        };
        let stage = stage.child(at(incoming, 0.0, in_dy));
        sized(tw, cur_h.max(0.0))
            .child(at(div().w(z(EDGE + tw + SIDE)).h(z(EDGE + cur_h.max(0.0) + HANG)).overflow_hidden().child(at(stage, EDGE, EDGE)), -EDGE, -EDGE))
            .into_any_element()
    } else if scrolls {
        let handle = answer_scroll(p, &swap_key, nat_h, &l);
        let room = viewport();
        // The words fade into the paper at an edge with more past it: the bottom while there's
        // more below, the top once some has scrolled up out of view; each fades in over its
        // first line of travel. Paper over the words, so the grain printed over the paper keeps
        // its tooth through it.
        let travel = (scroll_height(nat_h) - room).max(0.0);
        let y = (-f32::from(handle.offset().y) / zoom()).clamp(0.0, travel);
        let fade = |a: f32, down: bool| {
            let (clear, paper) = (gpui::Rgba { a: 0.0, ..col(ink::PAPER) }, gpui::Rgba { a: 0.95 * a, ..col(ink::PAPER) });
            let (from, to) = if down { (clear, paper) } else { (paper, clear) };
            // As wide as the clip, and from its top: a mark at the edge reaches past the words.
            div().absolute().left(z(-EDGE)).w(z(EDGE + tw + SIDE)).h(z(if down { FADE } else { FADE + EDGE }))
                .bg(gpui::linear_gradient(180.0, gpui::linear_color_stop(from, 0.0), gpui::linear_color_stop(to, 1.0)))
        };
        div().relative().w(z(tw)).h(z(room))
            .child(at(div().id("answer-scroll").w(z(EDGE + tw + SIDE)).h(z(room + EDGE)).pl(z(EDGE)).pt(z(EDGE))
                .pb(z(scroll_height(nat_h) - nat_h)).overflow_y_scroll().track_scroll(&handle)
                .child(content_view(p, scale, Some((y, y + room)), look.fix)), -EDGE, -EDGE))
            .child(fade((y / (LINE + LINE_GAP)).min(1.0), false).top(z(-EDGE)))
            .child(fade(((travel - y) / (LINE + LINE_GAP)).min(1.0), true).bottom_0())
            .into_any_element()
    } else {
        content_view(p, scale, None, look.fix).into_any_element()
    };

    let paper = div().relative().flex().flex_col().w(z(pw)).overflow_hidden().bg(col(ink::PAPER))
        .shadow(vec![BoxShadow { color: gpui::black().opacity(0.10), offset: point(z(0.0), z(1.0)), blur_radius: z(1.2), spread_radius: z(0.0), inset: false }])
        .child(div().pl(z(16.0)).pr(z(16.0)).pt(z(14.0)).pb(z(10.0)).child(tabs))
        .child(div().pl(z(6.0)).child(pen_rule(11, pw - 12.0, over(hue::I12, 0.85, ink::PAPER), 1.2)))
        .child(div().relative().pl(z(16.0)).pr(z(16.0)).pt(z(14.0)).pb(z(if scrolls { 0.0 } else { BELOW_ANSWER })).child(div().id("answer").role(Role::Label).aria_label(spoken(p)).child(body))
            .children(scrollbar(&swap_key, scroll_height(nat_h), &l, scale).map(|bar| at(bar, 16.0 + tw + 3.0, 14.0))))
        .child(div().pl(z(16.0)).child(pen_rule(29, tw, over(hue::I12, 0.3, ink::PAPER), 1.0)))
        .child(footer(p, look))
        .children(look.update_strip.as_ref().map(|(lead, action, on_click)| {
            update_strip_row(lead, action, on_click.clone(), pw, tw, scale, &l)
        }))
        // The paper's tooth over everything on it, tiled from one cached 256×256 grain plate.
        .child(riso::grain_layer(scale, 0.22));
    // `paperShadow(spread: 16, drop: 18, opacity: 0.24)`: a black sheet pulled in at the sides,
    // dropped and blurred (`SHADOW_BLUR` is its sigma, which is what GPUI's blur radius is), so the
    // shadow pools below. The sheet itself is clear: only its shadow is drawn, in `MARGIN`'s room.
    let sheet = div().absolute().top(z(SHADOW_DROP)).bottom(z(-SHADOW_DROP)).left(z(SHADOW_PULL)).right(z(SHADOW_PULL))
        .shadow(vec![BoxShadow { color: gpui::black().opacity(0.24), offset: point(z(0.0), z(0.0)), blur_radius: z(SHADOW_BLUR), spread_radius: z(0.0), inset: false }]);
    div().relative().w(z(pw)).child(sheet).child(paper)
}

/// How long the paper takes to reach a new height (critically damped, no bounce). While an
/// answer streams in it keeps up with the words (160 ms): the newest line is laid out at once and
/// only shows as the paper opens to it. A new tone or the finished answer eases over 240 ms.
pub fn body_spring(p: &Panel) -> f32 {
    if matches!(p.phase, Phase::Generating(_)) { 0.16 } else { 0.24 }
}

struct ScrollState {
    handle: ScrollHandle,
    key: String,
    /// True once the user manually scrolls up during streaming (disengages auto-follow until they
    /// scroll back near the bottom or switch tone/phase).
    user_detached: bool,
    /// Last programmatic scroll-down offset (points >= 0), used to detect user wheel/drag scroll-up.
    last_auto_y: f32,
}

impl ScrollState {
    fn new() -> Self {
        Self {
            handle: ScrollHandle::new(),
            key: String::new(),
            user_detached: false,
            last_auto_y: 0.0,
        }
    }
}

thread_local! {
    /// The answer's scroll position, and what it was showing (`answer_scroll`).
    static SCROLL: std::cell::RefCell<ScrollState> = std::cell::RefCell::new(ScrollState::new());
}

/// The answer's scrollbar, in the paper's right margin, when the answer scrolls: a faint pen
/// line for the track and a short printed ink stroke for the part in view, as long as that part
/// is of the whole, where it is. Always there while the answer scrolls (you read the panel once:
/// the sign of more can't wait to be found). The grey pen wash under the pointer; drag the stroke,
/// or press the line to jump there. Drawn the same on the Mac and on Windows.
fn scrollbar(swap_key: &str, whole: f32, _l: &crate::interact::Live, scale: f32) -> Option<AnyElement> {
    let room = viewport();
    if !room.is_finite() || whole <= room + 0.5 {
        return None;
    }
    let travel = whole - room;
    // Where it is: the answer's own scroll while it shows this answer, the top otherwise (a
    // new answer coming in).
    let (handle, shown) = SCROLL.with(|s| {
        let s = s.borrow();
        let shown = (s.key == swap_key).then(|| (-f32::from(s.handle.offset().y) / zoom()).clamp(0.0, travel)).unwrap_or(0.0);
        (s.handle.clone(), shown)
    });
    ink_scrollbar_at("answer-scrollbar", "Scroll the answer", &handle, room, travel, shown, false, scale)
}

/// The next panel's answer starts at the top, even one just like the last.
pub fn scroll_from_the_top() {
    SCROLL.with(|s| s.borrow_mut().key.clear());
}

/// Scrolls the answer `dy` points (down when positive), when it scrolls (↑ ↓ in the panel).
pub fn scroll_answer(p: &Panel, dy: f32) {
    let travel = scroll_height(natural_height(p)) - viewport();
    if !(travel > 0.0) {
        return;
    }
    SCROLL.with(|s| {
        let mut s = s.borrow_mut();
        let y = (-f32::from(s.handle.offset().y) / zoom() + dy).clamp(0.0, travel);
        if dy < 0.0 {
            s.user_detached = true;
        } else if y + 24.0 >= travel {
            s.user_detached = false;
        }
        s.handle.set_offset(point(z(0.0), z(-y)));
    });
}

/// Where ↓ or ↑ goes from the fix the keyboard is on: `Some` with the next one in view (none:
/// ↑ off the first), or `None` when there's none in view that way, so a long answer scrolls.
pub fn step_fix(p: &Panel, down: bool) -> Option<Option<usize>> {
    if p.changes().is_empty() || !undoable(p) {
        return None;
    }
    let tops: Vec<f32> = {
        let wrapped = cached_wrap(&runs(p), words_w(), subtitle());
        let pieces = mark_pieces(&wrapped, 0..wrapped.lines.len(), words_w());
        pieces.iter().filter(|m| m.part == 0).map(|m| m.y).collect()
    };
    let (whole, room) = (natural_height(p), viewport());
    let travel = if whole > MAX_BODY.get() + 0.5 { (scroll_height(whole) - room).max(0.0) } else { 0.0 };
    // An answer that's only just come in hasn't been drawn yet, and starts at the top: the scroll
    // is still the last one's.
    let y = SCROLL.with(|s| {
        let s = s.borrow();
        if s.key == body_swap_key(p, p.selected) { (-f32::from(s.handle.offset().y) / zoom()).clamp(0.0, travel) } else { 0.0 }
    });
    // The words fade into the paper over the last line shown, until the end is reached.
    let bottom = if y >= travel - 0.5 { f32::INFINITY } else { y + MAX_BODY.get() };
    step_among(&tops, p.picked, down, y, bottom)
}

/// `step_fix`'s rule, given the top of each fix's first line and the part of the answer in view.
fn step_among(tops: &[f32], picked: Option<usize>, down: bool, top: f32, bottom: f32) -> Option<Option<usize>> {
    let seen = |i: usize| tops.get(i).is_some_and(|&y| y + 1.0 >= top && y + LINE <= bottom + 1.0);
    match (picked.filter(|&i| seen(i)), down) {
        // On its last fix ↓ stays put, unless there's more to scroll to.
        (Some(i), true) if i + 1 == tops.len() && bottom.is_infinite() => Some(Some(i)),
        (Some(i), true) => seen(i + 1).then_some(Some(i + 1)),
        (Some(0), false) => Some(None),
        (Some(i), false) => seen(i - 1).then_some(Some(i - 1)),
        // Not on one, or it was scrolled away: the nearest in view, from the way you're going.
        (None, true) => (0..tops.len()).find(|&i| seen(i)).map(Some),
        (None, false) if picked.is_some() => (0..tops.len()).rev().find(|&i| seen(i)).map(Some),
        (None, false) => None,
    }
}

/// How far the answer `p` was scrolled, in points (0 when it fit), so its copy fading out as the
/// next one comes in stays where it was being read.
fn scrolled(p: &Panel) -> f32 {
    if natural_height(p) <= MAX_BODY.get() + 0.5 {
        return 0.0;
    }
    SCROLL.with(|s| f32::from(s.borrow().handle.offset().y) / zoom())
}

/// The answer's scroll position, kept while the panel shows the same thing: while a prefix stream
/// grows (or the model wakes) the newest line stays in sight unless the user manually scrolled up;
/// full-document EditFix patches (`streaming_patch`) never yank scroll to the bottom; a new tone
/// or finished answer starts at the top.
fn answer_scroll(p: &Panel, swap_key: &str, nat_h: f32, l: &crate::interact::Live) -> ScrollHandle {
    SCROLL.with(|s| {
        let mut s = s.borrow_mut();
        if s.key != swap_key {
            s.key.clear();
            s.key.push_str(swap_key);
            s.user_detached = false;
            s.last_auto_y = 0.0;
            s.handle.set_offset(point(z(0.0), z(0.0)));
            // A new answer follows from the top, at rest.
            l.spring_reset("panel-scroll");
            if l.view.is_some() {
                l.spring("panel-scroll", 0.0, 0.16, 0.0);
            }
        }
        // Full-document EditFix patches update sentences in place: keep scroll anchored where the
        // user is reading (y = 0 initially) instead of rocketing to the bottom on chunk #1.
        if p.streaming_patch {
            return s.handle.clone();
        }
        // Down to the last streamed line (not the bottom of the draft holding the height).
        // `Phase::Preparing` stays at the top (`0.0`) so long drafts never scroll away from line 1
        // while the model wakes up only to snap back when generation starts.
        let shown = match &p.phase {
            Phase::Generating(partial) => para_height(&[(partial.as_str(), Ink::Plain)]),
            _ => 0.0,
        };
        let room = viewport();
        if shown > room {
            let cur_y = (-f32::from(s.handle.offset().y) / zoom()).max(0.0);
            if s.last_auto_y > 0.5 && cur_y + 12.0 < s.last_auto_y {
                // User manually scrolled up (wheel / trackpad / scrollbar drag): stop fighting them.
                s.user_detached = true;
            } else if s.user_detached && cur_y + 24.0 >= (shown - room).max(0.0) {
                s.user_detached = false;
            }
            if !s.user_detached {
                let target = room - shown;
                // Under Reduce Motion or light mode (8 GB / low-end PCs), snap scroll per commit
                // instead of spinning 60–144 Hz RAF while local inference needs CPU cores.
                let snap_scroll = l.reduce_motion || crate::app::with_settings(|st| st.light_mode_active());
                let y = if l.view.is_some() && !snap_scroll {
                    l.spring("panel-scroll", target, 0.16, 0.0).0
                } else {
                    target
                };
                s.last_auto_y = (-y).max(0.0);
                s.handle.set_offset(point(z(0.0), z(y)));
            }
        }
        s.handle.clone()
    })
}

/// Caps oversized raw drafts to `MAX_DRAFT_GRAPHEMES` graphemes so a huge document waiting on
/// `TOO_LONG` never renders hundreds of unvirtualized rows on the main thread.
fn display_draft(s: &str) -> Cow<'_, str> {
    // Check UTF-8 byte length first (O(1)), then char count (zero-alloc) so 2k–6k char
    // Hindi/CJK/Arabic drafts (>6 KB UTF-8) never allocate & discard a String on every frame.
    if s.len() <= MAX_DRAFT_GRAPHEMES || s.chars().nth(MAX_DRAFT_GRAPHEMES).is_none() {
        return Cow::Borrowed(s);
    }
    let mut it = s.graphemes(true);
    let kept: String = it.by_ref().take(MAX_DRAFT_GRAPHEMES).collect();
    if it.next().is_none() {
        Cow::Borrowed(s)
    } else {
        Cow::Owned(format!("{}…", kept.trim_end()))
    }
}

/// How tall the paper for a draft of `text` is likely to stand on a screen `screen_h` points
/// tall: as tall as the draft and a line (an answer often runs a line longer), within what the
/// answer may take (`max_body`), for choosing above or below its box.
/// Stops wrapping early once the draft already exceeds `max_body` so opening a 6,000-char
/// non-ASCII draft never shapes off-screen lines 25..150 synchronously before window creation.
pub fn paper_guess(text: &str, screen_h: f32) -> f32 {
    let cap = max_body(screen_h);
    let draft = display_draft(text);
    let max_lines = if cap.is_finite() {
        ((cap / (LINE + LINE_GAP)).ceil().max(1.0) as usize) + 2
    } else {
        usize::MAX
    };
    let n = count_plain_lines_capped(draft.as_ref(), words_w(), subtitle(), max_lines);
    let h = if n == 0 {
        0.0
    } else {
        n as f32 * LINE + (n - 1) as f32 * LINE_GAP
    };
    CHROME + (h + LINE + LINE_GAP).min(cap)
}

/// Deterministic height of the answer's room (`content`, up to where it scrolls) in points,
/// used to drive the critically damped body height spring synchronously before layout so
/// `opening::scene` keeps the paper's bottom edge anchored `10 pt` above the text box with zero
/// frame lag.
pub fn body_height(p: &Panel) -> f32 {
    natural_height(p).min(MAX_BODY.get())
}

/// Clamped lines (max `MAX_YOU_WROTE_LINES`) for the `"You wrote: ..."` caption on translations,
/// measured accurately for any script (CJK, Arabic, Vietnamese, URLs).
fn you_wrote_lines(original: &str) -> (Vec<String>, bool) {
    let draft = display_draft(original);
    let wrote = format!("You wrote: {draft}");
    let tw = words_w();
    let wrapped = cached_wrap(&[(wrote.as_str(), Ink::Plain)], tw, caption());
    let mut lines: Vec<String> = wrapped.lines.iter().map(|line| line.text.clone()).collect();
    if lines.is_empty() {
        lines.push(String::new());
    }
    if lines.len() <= MAX_YOU_WROTE_LINES {
        return (lines, false);
    }
    let mut kept = lines[..MAX_YOU_WROTE_LINES].to_vec();
    let last = kept[MAX_YOU_WROTE_LINES - 1].trim_end().to_string();
    // Always append a visible "…" on line 3, shrinking by graphemes until it fits inside `tw`.
    let gs: Vec<&str> = last.graphemes(true).collect();
    let mut trimmed = String::from("…");
    for k in (0..=gs.len()).rev() {
        let prefix: String = gs[..k].concat();
        let cand = format!("{}…", prefix.trim_end());
        if measured_w(caption(), &cand) <= tw {
            trimmed = cand;
            break;
        }
    }
    kept[MAX_YOU_WROTE_LINES - 1] = trimmed;
    (kept, true)
}

/// Returns the untouched trailing paragraphs of `draft` below the paragraph currently being
/// streamed in `partial`, handling both LF (`\n\n`) and Windows CRLF (`\r\n\r\n`) breaks.
/// Returns `None` for single-paragraph drafts or once `partial` reaches the final paragraph.
fn remaining_draft_tail<'a>(draft: &'a str, partial: &str) -> Option<&'a str> {
    if partial.is_empty() {
        return None;
    }
    let para_starts = |s: &str| -> Vec<usize> {
        let bytes = s.as_bytes();
        let mut starts = Vec::new();
        let mut i = 0;
        while i < bytes.len() {
            if i + 3 < bytes.len() && &bytes[i..i + 4] == b"\r\n\r\n" {
                i += 4;
                while i < bytes.len() && (bytes[i] == b'\r' || bytes[i] == b'\n') {
                    i += 1;
                }
                if i < bytes.len() {
                    starts.push(i);
                }
            } else if i + 1 < bytes.len() && &bytes[i..i + 2] == b"\n\n" {
                i += 2;
                while i < bytes.len() && (bytes[i] == b'\r' || bytes[i] == b'\n') {
                    i += 1;
                }
                if i < bytes.len() {
                    starts.push(i);
                }
            } else {
                i += 1;
            }
        }
        starts
    };
    let draft_breaks = para_starts(draft);
    if draft_breaks.is_empty() {
        return None;
    }
    let done_breaks = para_starts(partial).len();
    let start = *draft_breaks.get(done_breaks)?;
    let tail = draft[start..].trim_start_matches(['\r', '\n']);
    (!tail.is_empty()).then_some(tail)
}

/// Gap between live streamed paragraphs and dimmed untouched paragraphs on long scrolling drafts.
const STREAM_TAIL_GAP: f32 = 10.0;

/// How tall `content(p, ...)` lays out, all of it.
fn natural_height(p: &Panel) -> f32 {
    match &p.phase {
        Phase::Preparing => {
            let draft = display_draft(&p.original);
            para_height(&[(draft.as_ref(), Ink::Plain)])
        }
        // The draft holds the height while the answer streams in; an answer that runs past it
        // grows the paper a line at a time (Swift's `ZStack` is as tall as the taller of the two).
        // While `partial` is empty (`WaitingText`), `content_view` renders the full draft — report
        // its unclamped height so long drafts (`> MAX_BODY`) stay inside the scroll viewport
        // instead of falling out of `scrolls` and exploding the paper height.
        Phase::Generating(partial) => {
            let draft = display_draft(&p.original);
            let draft_h = para_height(&[(draft.as_ref(), Ink::Plain)]);
            if partial.is_empty() {
                draft_h
            } else {
                let partial_h = para_height(&[(partial.as_str(), Ink::Plain)]);
                let tail_h = if !p.streaming_patch && draft_h > MAX_BODY.get() {
                    remaining_draft_tail(draft.as_ref(), partial)
                        .map_or(0.0, |tail| STREAM_TAIL_GAP + para_height(&[(tail, Ink::Plain)]))
                } else {
                    0.0
                };
                draft_h.min(MAX_BODY.get()).max(partial_h + tail_h)
            }
        }
        Phase::Failed(_) => {
            let draft = display_draft(&p.original);
            para_height(&[(draft.as_ref(), Ink::Plain)])
        }
        Phase::Done(a) => {
            let mut h = para_height(&runs(p));
            if a.translated {
                let (lines, _) = you_wrote_lines(&p.original);
                h += 12.0 + lines.len().max(1) as f32 * (11.0 * MONO_LINE);
            }
            h
        }
    }
}

fn para_height(runs: &[(&str, Ink)]) -> f32 {
    let n = cached_wrap(runs, words_w(), subtitle()).lines.len();
    if n == 0 {
        0.0
    } else {
        n as f32 * LINE + (n - 1) as f32 * LINE_GAP
    }
}

/// Key for body cross-fade: changes on tone switch or phase boundary, never per streamed token.
/// Hashes `Done` text instead of cloning a 5 KB string into the key on every render frame.
fn body_swap_key(p: &Panel, selected: usize) -> String {
    match &p.phase {
        // Preparing and Generating both render the draft at the exact same height (the wait note
        // lives in the footer), so sharing the key prevents a fake vertical jiggle when streaming begins.
        Phase::Preparing | Phase::Generating(_) => format!("{selected}:gen"),
        Phase::Done(a) => {
            let mut h = DefaultHasher::new();
            a.text.hash(&mut h);
            a.fix.hash(&mut h);
            a.translated.hash(&mut h);
            a.segments.len().hash(&mut h);
            format!("{selected}:done:{}:{:016x}:{}", a.translated as u8, h.finish(), a.text.len())
        }
        Phase::Failed(f) => format!("{selected}:fail:{}", f.note),
    }
}

// MARK: - The answer

/// What a run of the answer is printed as. All but plain words belong to a fix, by its place in
/// `Answer::changes` (`UNMARKED` when there's no mark to touch: a line break, or spaces taken out).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Ink {
    Plain,
    /// The writer's words, crossed out: a fix that's on.
    Struck(u32),
    /// The space Iris sets between the writer's words and its own.
    Between(u32),
    Added(u32),
    /// The writer's own words, back again: a fix turned off.
    Kept(u32),
    /// Iris's words, crossed out in their turn: a fix turned off.
    Refused(u32),
    /// Room for the sign that blank lines were taken out here (`marks`), or are back when `off`.
    Lines { fix: u32, off: bool },
}

const UNMARKED: u32 = u32::MAX;

impl Ink {
    /// The fix this run belongs to, if it has a mark to touch.
    fn fix(self) -> Option<u32> {
        match self {
            Ink::Plain => None,
            Ink::Struck(i) | Ink::Between(i) | Ink::Added(i) | Ink::Kept(i) | Ink::Refused(i) | Ink::Lines { fix: i, .. } => (i != UNMARKED).then_some(i),
        }
    }
}

/// Whether an answer's changes are marked (`resultText`): not when there's nothing to mark, for a
/// translation, or when Settings › General › Show what changed is off.
fn shows_marks(a: &crate::model::Answer) -> bool {
    a.verdict != Some(crate::model::Verdict::Unchanged) && !a.translated && crate::app::with_settings(|s| s.show_changes)
}

/// Whether the changes can be undone one by one (Settings › General › Choose what to fix).
/// Turned off with one already undone, they still can while one is: what's crossed out isn't pasted,
/// so there has to be a way to have it back.
pub fn undoable(p: &Panel) -> bool {
    !p.skipped.is_empty() || crate::app::with_settings(|s| s.undo_one)
}

/// What a key would do just now, and which tone for a number. Space with no fix picked, and a number past
/// the last tone, would do nothing: they're only somebody writing (`panel_keys::Typing`).
pub fn does(p: &Panel, k: KeyCombo) -> Option<(Does, Option<usize>)> {
    p.keys.find(k).filter(|(action, tone)| match action {
        Does::UndoFix => p.picked.is_some(),
        Does::JumpToTone => tone.is_some_and(|t| t < p.tones.len()),
        _ => true,
    })
}

/// `resultText`: the diff inline, Iris's words marked, removed words struck, as borrowed runs. A
/// fix the writer turned off is the other way round: their own words, and Iris's struck. So nothing
/// moves on the paper when one is turned off. Without the struck words and the spaces set beside
/// them, and the room for the blank lines' sign, it reads as `Panel::text`, letter for letter: what
/// isn't crossed out is what's pasted.
fn runs<'a>(p: &'a Panel) -> Vec<(&'a str, Ink)> {
    let Some(a) = p.answer() else { return vec![] };
    let marked = shows_marks(a);
    let changes = if p.skipped.is_empty() { vec![] } else { p.changes() };
    let off = p.skips(&changes);
    let any_off = off.contains(&true);
    if !marked && !any_off {
        return vec![(a.text.as_str(), Ink::Plain)];
    }
    let all_off = any_off && !off.contains(&false);
    let mut out = Vec::with_capacity(a.segments.len() + 4);
    // Every mark, and the fix it's part of.
    let mut spans: Vec<_> = a.changes().iter().enumerate().flat_map(|(n, c)| c.segs.iter().map(move |r| (n, r))).collect();
    spans.sort_unstable_by_key(|(_, r)| r.start);
    let mut spans = spans.into_iter().peekable();
    let mut i = 0;
    while i < a.segments.len() {
        if let Seg::Same(s) = &a.segments[i] {
            out.push((s.as_str(), Ink::Plain));
            i += 1;
            continue;
        }
        // This run of changes, and the fix it is.
        let (n, end) = match spans.next_if(|(_, r)| r.start == i) {
            Some((n, r)) => (n as u32, r.end),
            None => (UNMARKED, (i..a.segments.len()).find(|&j| matches!(a.segments[j], Seg::Same(_))).unwrap_or(a.segments.len())),
        };
        let kept = if n == UNMARKED { all_off } else { off.get(n as usize).copied().unwrap_or(false) };
        // A line break in what's crossed out isn't there any more, so it doesn't part the lines on the
        // paper: it's a space like the others.
        let cross_out = |out: &mut Vec<_>, s: &'a str, ink: Ink| {
            for (k, line) in crate::model::lines_and_breaks(s).0.into_iter().enumerate() {
                out.extend([(" ", ink)].into_iter().filter(|_| k > 0).chain([(line, ink)]).filter(|(s, _)| !s.is_empty()));
            }
        };
        let blank = |s: &str| s.chars().all(char::is_whitespace);
        let drawn = |s: &str| s.contains(|c| !matches!(c, '\n' | '\r'));
        // Only blank lines went: no word to mark, so their sign ends the line above them.
        let lines = marked && n != UNMARKED && a.segments[i..end].iter().any(|seg| crate::model::breaks(seg.text()) > 0)
            && a.segments[i..end].iter().all(|seg| match seg {
                Seg::Added(s) => !drawn(s),
                s => s.text().trim().is_empty(),
            });
        if lines {
            if out.last().is_some_and(|(s, _): &(&str, Ink)| !s.ends_with(['\n', '\r'])) {
                out.push((" ", Ink::Between(UNMARKED)));
            }
            out.push(("  ", Ink::Lines { fix: n, off: kept }));
        }
        for (j, seg) in a.segments[i..end].iter().enumerate() {
            // Both words are only there when one of them is crossed out.
            let crossed = marked && !lines && n != UNMARKED;
            match seg {
                Seg::Removed(s) if kept => out.push((s.as_str(), if crossed { Ink::Kept(n) } else { Ink::Plain })),
                Seg::Removed(s) if marked && !blank(s) => cross_out(&mut out, s, Ink::Struck(n)),
                Seg::Added(s) if !kept => out.push((s.as_str(), if marked { Ink::Added(n) } else { Ink::Plain })),
                // A space Iris only put in too: its place stays, crossed out.
                Seg::Added(s) if crossed && drawn(s) => cross_out(&mut out, s, Ink::Refused(n)),
                _ => continue,
            }
            // One space between the two: the writer's words often bring their own.
            if crossed && let (Seg::Removed(s), Some(Seg::Added(t))) = (seg, a.segments[i..end].get(j + 1))
                && !s.ends_with(char::is_whitespace) && !t.starts_with(char::is_whitespace)
            {
                out.push((" ", Ink::Between(n)));
            }
        }
        i = end;
    }
    out
}

/// A fix's stretch of one line, in bytes.
#[derive(Clone, Debug)]
struct LineMark {
    fix: u32,
    bytes: std::ops::Range<usize>,
    off: bool,
    /// The blank lines' sign, not words.
    lines: bool,
}

#[derive(Clone)]
struct WrappedLine {
    text: String,
    struck: Vec<std::ops::Range<usize>>,
    markers: Vec<(f32, f32)>,
    /// Non-ASCII `Ink::Added` byte ranges deferred until this line enters the visible viewport.
    lazy_added: Vec<(usize, usize)>,
    lazy_markers: OnceCell<Vec<(f32, f32)>>,
    /// The fixes on this line, in reading order.
    marks: Vec<LineMark>,
    /// Where each of `marks` is, worked out once the line is in view. More than one place for a mark
    /// whose words other words came between (`spans_of`).
    mark_spans: OnceCell<Vec<Vec<Place>>>,
}

/// Where one stretch of a mark is on its line: (x, width), what it stands on, and whether letters
/// stand right against it, to its left and to its right.
#[derive(Clone, Copy, Debug)]
struct Place {
    x: f32,
    w: f32,
    on: crate::marks::On,
    tight: (bool, bool),
}

impl WrappedLine {
    fn plain(text: String) -> Self {
        Self {
            text,
            struck: Vec::new(),
            markers: Vec::new(),
            lazy_added: Vec::new(),
            lazy_markers: OnceCell::new(),
            marks: Vec::new(),
            mark_spans: OnceCell::new(),
        }
    }

    /// Where each of the line's fixes is.
    fn fix_spans(&self, max_w: f32) -> &[Vec<Place>] {
        use crate::marks::On;
        self.mark_spans.get_or_init(|| {
            self.marks.iter().map(|m| {
                let on = if m.lines { On::Lines } else { On::Words };
                let places = spans_of(&self.text, &m.bytes, max_w);
                if places.len() > 1 {
                    return places.into_iter().map(|(x, w)| Place { x, w, on, tight: (false, false) }).collect();
                }
                // A blank that's crossed out is there to see, so the box goes round it too.
                let blank = |r: &&std::ops::Range<usize>| m.bytes.start <= r.start && r.end <= m.bytes.end && self.text[(*r).clone()].trim().is_empty();
                let ink = self.struck.iter().filter(blank).fold(inked(&self.text, &m.bytes), |ink, r| ink.start.min(r.start)..ink.end.max(r.end));
                let tight = letters_against(&self.text, &ink);
                [span_at(&self.text, &ink, max_w)].into_iter().map(|(x, w)| Place { x, w, on, tight }).collect()
            }).collect()
        })
    }

    /// How many places mark `k` has on the line: worked out only where it can be more than one, so
    /// a long answer's lines out of view cost nothing.
    fn places(&self, k: usize, max_w: f32) -> usize {
        if self.text.chars().any(is_rtl_char) { self.fix_spans(max_w)[k].len() } else { 1 }
    }

    fn marker_spans(&self, max_w: f32) -> &[(f32, f32)] {
        if self.lazy_added.is_empty() {
            &self.markers
        } else {
            self.lazy_markers
                .get_or_init(|| shaped_marker_spans(&self.text, &self.lazy_added, max_w + SUB * MONO_ADVANCE))
        }
    }
}

struct WrappedPara {
    lines: Vec<WrappedLine>,
}

struct WrapCacheEntry {
    hash: u64,
    max_w_bits: u32,
    size_bits: u32,
    mono: bool,
    runs: Vec<(String, Ink)>,
    wrapped: Rc<WrappedPara>,
}

struct SingleParaCacheEntry {
    hash: u64,
    max_w_bits: u32,
    size_bits: u32,
    mono: bool,
    text: String,
    lines: Rc<Vec<WrappedLine>>,
    /// Byte offset inside `text` where each line in `lines` starts, enabling O(1) prefix append.
    line_starts: Vec<usize>,
}

const PARA_CACHE_LIMIT: usize = 256;

thread_local! {
    static PARA_CACHE: RefCell<Vec<SingleParaCacheEntry>> = const { RefCell::new(Vec::new()) };
}

/// Drops cached per-paragraph wrap entries once the panel closes so idle RSS stays minimal on
/// constrained 4–8 GB machines.
pub fn clear_para_cache() {
    PARA_CACHE.with(|c| c.borrow_mut().clear());
}

/// Splits `s` into newline-free paragraphs matching `wrap_lines_raw`'s exact `\r\n` / `\r` / `\n`
/// semantics (including empty lines and trailing newlines).
fn split_paragraphs_exact(s: &str) -> Vec<&str> {
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    let mut start = 0usize;
    let n = bytes.len();
    while start < n {
        if bytes[start] == b'\n' {
            out.push("");
            start += 1;
            continue;
        }
        if bytes[start] == b'\r' {
            out.push("");
            start += if start + 1 < n && bytes[start + 1] == b'\n' { 2 } else { 1 };
            continue;
        }
        let mut end = start;
        while end < n && bytes[end] != b'\n' && bytes[end] != b'\r' {
            end += 1;
        }
        out.push(&s[start..end]);
        if end < n {
            start = if bytes[end] == b'\r' && end + 1 < n && bytes[end + 1] == b'\n' {
                end + 2
            } else {
                end + 1
            };
        } else {
            start = n;
        }
    }
    out
}

/// Wraps a single newline-free plain paragraph with per-paragraph MRU caching and O(1) incremental
/// tail re-wrapping when `para` is a prefix extension of a recently wrapped streaming paragraph.
fn cached_wrap_plain_para(para: &str, max_w: f32, ts: Ts) -> Rc<Vec<WrappedLine>> {
    if para.is_empty() {
        return Rc::new(vec![WrappedLine::plain(String::new())]);
    }
    let max_w_bits = max_w.to_bits();
    let size_bits = ts.size.to_bits();
    let mut h = DefaultHasher::new();
    max_w_bits.hash(&mut h);
    size_bits.hash(&mut h);
    ts.mono.hash(&mut h);
    para.hash(&mut h);
    let hash = h.finish();

    // 1) Exact cache hit + check recent entries for incremental prefix-append reuse.
    // When a prefix seed matches, capture its index so we replace that obsolete prefix snapshot in
    // place instead of filling PARA_CACHE with 100+ superseded streaming frames.
    let prefix_seed: Option<(Vec<WrappedLine>, Vec<usize>, usize, usize)> = PARA_CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if let Some(pos) = c.iter().position(|e| {
            e.hash == hash
                && e.max_w_bits == max_w_bits
                && e.size_bits == size_bits
                && e.mono == ts.mono
                && e.text == para
        }) {
            if pos > 0 {
                let entry = c.remove(pos);
                c.insert(0, entry);
            }
            return Some((Vec::new(), Vec::new(), usize::MAX, usize::MAX)); // sentinel for exact hit
        }
        // Check top 4 MRU entries for a streaming prefix match (single long paragraph growing).
        for (idx, e) in c.iter().take(4).enumerate() {
            if e.max_w_bits == max_w_bits
                && e.size_bits == size_bits
                && e.mono == ts.mono
                && e.lines.len() >= 3
                && para.len() > e.text.len()
                && para.starts_with(&e.text)
            {
                let keep = e.lines.len() - 2;
                let tail_byte = e.line_starts[keep];
                return Some((e.lines[..keep].to_vec(), e.line_starts[..keep].to_vec(), tail_byte, idx));
            }
        }
        None
    });

    if let Some((_, _, usize::MAX, _)) = prefix_seed {
        return PARA_CACHE.with(|c| c.borrow()[0].lines.clone());
    }

    let replace_idx = prefix_seed.as_ref().map(|s| s.3);
    let rtl = reads_rtl(para).unwrap_or(false);
    let shown = |text: String| WrappedLine::plain(match lead(&text, rtl) { "" => text, lead => format!("{lead}{text}") });
    let (mut lines, mut line_starts) = if let Some((kept_lines, kept_starts, tail_byte, _)) = prefix_seed {
        let tail_runs = [(&para[tail_byte..], Ink::Plain)];
        let raw_tail = wrap_lines_raw(&tail_runs, max_w, ts);
        let mut lines = kept_lines;
        let mut starts = kept_starts;
        let mut byte_off = tail_byte;
        for (line, _) in &raw_tail {
            starts.push(byte_off);
            let cap: usize = line.iter().map(|(g, _)| g.len()).sum();
            let mut text = String::with_capacity(cap);
            for &(g, _) in line {
                text.push_str(g);
            }
            byte_off += text.len();
            lines.push(shown(text));
        }
        (lines, starts)
    } else {
        let para_runs = [(para, Ink::Plain)];
        let raw_lines = wrap_lines_raw(&para_runs, max_w, ts);
        let mut lines = Vec::with_capacity(raw_lines.len());
        let mut starts = Vec::with_capacity(raw_lines.len());
        let mut byte_off = 0usize;
        for (line, _) in &raw_lines {
            starts.push(byte_off);
            let cap: usize = line.iter().map(|(g, _)| g.len()).sum();
            let mut text = String::with_capacity(cap);
            for &(g, _) in line {
                text.push_str(g);
            }
            byte_off += text.len();
            lines.push(shown(text));
        }
        (lines, starts)
    };
    if lines.is_empty() {
        lines.push(WrappedLine::plain(String::new()));
        line_starts.push(0);
    }
    let wrapped = Rc::new(lines);
    let entry = SingleParaCacheEntry {
        hash,
        max_w_bits,
        size_bits,
        mono: ts.mono,
        text: para.to_string(),
        lines: wrapped.clone(),
        line_starts,
    };
    PARA_CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if let Some(idx) = replace_idx
            && idx < c.len()
        {
            c.remove(idx);
        }
        c.insert(0, entry);
        if c.len() > PARA_CACHE_LIMIT {
            c.truncate(PARA_CACHE_LIMIT);
        }
    });
    wrapped
}

/// Counts wrapped lines for a plain text string, stopping early once `max_lines` is reached.
fn count_plain_lines_capped(s: &str, max_w: f32, ts: Ts, max_lines: usize) -> usize {
    let mut total = 0usize;
    for para in split_paragraphs_exact(s) {
        total += cached_wrap_plain_para(para, max_w, ts).len();
        if total >= max_lines {
            return total;
        }
    }
    total
}

fn is_printable_ascii_grapheme(g: &str) -> bool {
    g.len() == 1 && (0x20..=0x7E).contains(&g.as_bytes()[0])
}

pub(crate) fn is_rtl_char(c: char) -> bool {
    let cp = c as u32;
    (0x0590..=0x08FF).contains(&cp) || (0xFB1D..=0xFDFF).contains(&cp) || (0xFE70..=0xFEFF).contains(&cp)
}

/// Whether `text` reads right to left, by its first letter. None for one without letters.
pub(crate) fn reads_rtl(text: &str) -> Option<bool> {
    text.chars().find(|c| c.is_alphabetic()).map(is_rtl_char)
}

/// What to start `line` with so it reads the way its paragraph does (`rtl`): nothing, or a mark
/// with no width. Each line is drawn on its own, and the Mac takes the way it reads from its first
/// letter: the end of an Arabic name that wrapped in an English sentence went to the far end of its
/// line, with the English before it. Windows reads every line from the left.
pub(crate) fn lead(line: &str, rtl: bool) -> &'static str {
    if !cfg!(target_os = "macos") || !line.chars().any(is_rtl_char) {
        return "";
    }
    match reads_rtl(line) {
        Some(own) if own != rtl => if rtl { RLM } else { LRM },
        _ => "",
    }
}
const LRM: &str = "\u{200E}";
const RLM: &str = "\u{200F}";

/// Splits borrowed runs into grapheme slices (normalizing `\r\n` and `\r` to `\n`) and wraps them
/// to `max_w` points in `ts`: per-line O(1) fixed-column math for printable ASCII (even when other
/// lines contain em-dashes, smart quotes, or emoji), and 1-shape `closest_index_for_x` (with
/// bidi-safe binary search for RTL) + CJK/grapheme boundaries for non-ASCII and tabs.
/// With each line, whether its paragraph reads right to left.
fn wrap_lines_raw<'a>(runs: &'a [(&'a str, Ink)], max_w: f32, ts: Ts) -> Vec<(Vec<(&'a str, Ink)>, bool)> {
    let cap: usize = runs.iter().map(|(s, _)| s.len()).sum::<usize>().min(8192);
    let mut gs: Vec<(&'a str, Ink)> = Vec::with_capacity(cap);
    for &(s, ink) in runs {
        for g in s.graphemes(true) {
            if g == "\r\n" || g == "\r" || g == "\n" {
                gs.push(("\n", ink));
            } else {
                gs.push((g, ink));
            }
        }
    }
    if gs.is_empty() {
        return vec![];
    }

    let adv = ts.size * MONO_ADVANCE;
    let columns = (max_w / adv).floor().max(1.0) as usize;
    let probe_step = ((max_w / (adv * 0.35)).ceil() as usize).max(48);
    let mut lines: Vec<(Vec<(&'a str, Ink)>, bool)> = Vec::new();
    let mut start = 0usize;
    // The way the paragraph being wrapped reads, once it's known; none at the start of one.
    let mut rtl: Option<bool> = None;
    let mut buf = String::new();
    let mut byte_ends: Vec<usize> = Vec::new();

    while start < gs.len() {
        if gs[start].0 == "\n" {
            lines.push((Vec::new(), false));
            start += 1;
            rtl = None;
            continue;
        }
        let mut para_end = start;
        while para_end < gs.len() && gs[para_end].0 != "\n" {
            para_end += 1;
        }
        let reads = *rtl.get_or_insert_with(|| gs[start..para_end].iter().find_map(|(g, _)| reads_rtl(g)).unwrap_or(false));
        let mut next = |end: usize| if end == para_end && end < gs.len() { rtl = None; end + 1 } else { end };

        // Per-line ASCII mono fast path: if the next `columns + 2` graphemes are printable ASCII,
        // fixed-column math is exact without touching the platform text shaper.
        if ts.mono {
            let win_end = (start + columns + 2).min(para_end);
            if gs[start..win_end].iter().all(|(g, _)| is_printable_ascii_grapheme(g)) {
                let mut last_break = None;
                let mut i = start;
                while i < para_end {
                    let g = gs[i].0;
                    let ws = g == " ";
                    // Allow a single trailing space to hang past the edge (matching Core Text),
                    // but break long space-only runs so 80+ consecutive spaces never overflow.
                    if (!ws && i - start + 1 > columns) || (ws && i - start >= columns + 1) {
                        break;
                    }
                    if ws && (i + 1 == para_end || !is_ws_grapheme(gs[i + 1].0)) {
                        last_break = Some(i + 1);
                    }
                    i += 1;
                }
                let end = if i >= para_end {
                    para_end
                } else if let Some(b) = last_break {
                    b
                } else {
                    i.max(start + 1)
                };
                lines.push((gs[start..end].to_vec(), reads));
                start = next(end);
                continue;
            }
        }

        // Shaped / grapheme-safe wrapper for non-ASCII, CJK, Arabic RTL, emoji ZWJ, and tabs.
        let mut probe_end = (start + probe_step).min(para_end);
        let end = loop {
            buf.clear();
            byte_ends.clear();
            let mut has_rtl = false;
            for &(g, _) in &gs[start..probe_end] {
                if !has_rtl && !g.is_ascii() && g.chars().any(is_rtl_char) {
                    has_rtl = true;
                }
                buf.push_str(g);
                byte_ends.push(buf.len());
            }
            if let Some(shaped) = shape_line(ts, &buf) {
                if f32::from(shaped.width()) <= max_w + 0.5 {
                    if probe_end < para_end {
                        probe_end = (probe_end + probe_step).min(para_end);
                        continue;
                    }
                    break para_end;
                }
                let fit_count = if !has_rtl {
                    let cut_byte = shaped.closest_index_for_x(px(max_w + 0.5));
                    let mut k = byte_ends.partition_point(|&b| b <= cut_byte);
                    while k > 0 && f32::from(shaped.x_for_index(byte_ends[k - 1])) > max_w + 0.5 {
                        k -= 1;
                    }
                    while k < byte_ends.len() && f32::from(shaped.x_for_index(byte_ends[k])) <= max_w + 0.5 {
                        k += 1;
                    }
                    k
                } else {
                    let (mut lo, mut hi) = (0usize, byte_ends.len());
                    while lo < hi {
                        let mid = (lo + hi + 1) / 2;
                        if measured_w(ts, &buf[..byte_ends[mid - 1]]) <= max_w + 0.5 {
                            lo = mid;
                        } else {
                            hi = mid - 1;
                        }
                    }
                    lo
                };
                let mut i = start + fit_count;
                // Allow a single trailing space at the end of a wrapped line.
                if i < para_end && i > start && is_ws_grapheme(gs[i].0) && !is_ws_grapheme(gs[i - 1].0) {
                    i += 1;
                }
                if i >= para_end {
                    break para_end;
                }
                let mut last_break: Option<usize> = None;
                for j in start..i {
                    let g = gs[j].0;
                    if is_ws_grapheme(g) && (j + 1 == para_end || !is_ws_grapheme(gs[j + 1].0)) {
                        last_break = Some(j + 1);
                    } else if is_cjk_grapheme(g) {
                        last_break = Some(j + 1);
                    }
                }
                break last_break.unwrap_or_else(|| i.max(start + 1));
            } else {
                // Fallback for unit tests with no active GPUI `TextSystem`.
                let mut last_break: Option<usize> = None;
                let mut i = start;
                let mut est_w = 0.0f32;
                while i < para_end {
                    let g = gs[i].0;
                    let ws = is_ws_grapheme(g);
                    est_w += fallback_grapheme_w(g, adv);
                    if est_w > max_w + 0.5 && (!ws || i - start >= 1) {
                        if ws && i > start && !is_ws_grapheme(gs[i - 1].0) {
                            i += 1;
                            continue;
                        }
                        break;
                    }
                    if ws && (i + 1 == para_end || !is_ws_grapheme(gs[i + 1].0)) {
                        last_break = Some(i + 1);
                    } else if is_cjk_grapheme(g) {
                        last_break = Some(i + 1);
                    }
                    i += 1;
                }
                break if i >= para_end {
                    para_end
                } else if let Some(b) = last_break {
                    b
                } else {
                    i.max(start + 1)
                };
            }
        };
        lines.push((gs[start..end].to_vec(), reads));
        start = next(end);
    }
    lines
}

#[cfg(test)]
fn wrap_runs(runs: &[(String, Ink)], max_w: f32, ts: Ts) -> Vec<Vec<(String, Ink)>> {
    let borrowed: Vec<(&str, Ink)> = runs.iter().map(|(s, i)| (s.as_str(), *i)).collect();
    wrap_lines_raw(&borrowed, max_w, ts)
        .into_iter()
        .map(|(l, _)| l.into_iter().map(|(g, i)| (g.to_string(), i)).collect())
        .collect()
}

/// Memoizes wrapped lines, struck byte ranges, and marker spans across the 6–10 height/scroll/render
/// calls made on every panel frame (8-entry MRU cache, zero allocations on hit).
fn cached_wrap(runs: &[(&str, Ink)], max_w: f32, ts: Ts) -> Rc<WrappedPara> {
    thread_local! {
        static CACHE: RefCell<Vec<WrapCacheEntry>> = const { RefCell::new(Vec::new()) };
    }
    let max_w_bits = max_w.to_bits();
    let size_bits = ts.size.to_bits();
    let mut h = DefaultHasher::new();
    max_w_bits.hash(&mut h);
    size_bits.hash(&mut h);
    ts.mono.hash(&mut h);
    runs.len().hash(&mut h);
    for &(s, ink) in runs {
        s.hash(&mut h);
        ink.hash(&mut h);
    }
    let hash = h.finish();

    if let Some(hit) = CACHE.with(|c| {
        let mut c = c.borrow_mut();
        let pos = c.iter().position(|e| {
            e.hash == hash
                && e.max_w_bits == max_w_bits
                && e.size_bits == size_bits
                && e.mono == ts.mono
                && e.runs.len() == runs.len()
                && e.runs.iter().zip(runs).all(|((es, ei), (rs, ri))| ei == ri && es.as_str() == *rs)
        })?;
        if pos > 0 {
            let entry = c.remove(pos);
            c.insert(0, entry);
        }
        Some(c[0].wrapped.clone())
    }) {
        return hit;
    }

    let lines = if runs.len() == 1 && runs[0].1 == Ink::Plain {
        // Plain-text fast path: wrap paragraph-by-paragraph through `PARA_CACHE` so prefix
        // streaming and EditFix single-paragraph patches only wrap the changed trailing/edited
        // paragraph (`O(1)` per frame) instead of re-wrapping the entire 6,000-char document.
        let paras = split_paragraphs_exact(runs[0].0);
        let mut out = Vec::with_capacity(paras.len() * 2);
        for para in paras {
            let wrapped_para = cached_wrap_plain_para(para, max_w, ts);
            out.extend(wrapped_para.iter().cloned());
        }
        out
    } else {
        let raw_lines = wrap_lines_raw(runs, max_w, ts);
        let adv = ts.size * MONO_ADVANCE;
        let mut lines = Vec::with_capacity(raw_lines.len());
        for (n, (line, rtl)) in raw_lines.iter().enumerate() {
            let cap: usize = line.iter().map(|(g, _)| g.len()).sum();
            let mut text = String::with_capacity(cap);
            for &(g, _) in line {
                text.push_str(g);
            }
            let lead = lead(&text, *rtl);
            text.insert_str(0, lead);
            let ascii_fast = text.bytes().all(|b| (0x20..=0x7E).contains(&b));
            let mut struck = Vec::new();
            let mut markers = Vec::new();
            let mut lazy_added = Vec::new();
            let mut marks: Vec<LineMark> = Vec::new();
            let mut byte = lead.len();
            let mut i = 0usize;
            while i < line.len() {
                let kind = line[i].1;
                let start_byte = byte;
                while i < line.len() && line[i].1 == kind {
                    byte += line[i].0.len();
                    i += 1;
                }
                // Words that go on to the next line can leave only the space before them on this one,
                // hanging off its end: nothing to cross out or to point at.
                let goes_on = i == line.len() && raw_lines.get(n + 1).is_some_and(|(next, _)| next.first().is_some_and(|g| g.1 == kind));
                if goes_on && text[start_byte..byte].trim().is_empty() {
                    continue;
                }
                match kind {
                    Ink::Struck(_) | Ink::Refused(_) => struck.push(start_byte..byte),
                    Ink::Added(_) => {
                        let ink = inked(&text, &(start_byte..byte));
                        // A column a byte on an ASCII line.
                        if ascii_fast {
                            markers.push((ink.start as f32 * adv, ink.end as f32 * adv));
                        } else {
                            lazy_added.push((ink.start, ink.end));
                        }
                    }
                    Ink::Plain | Ink::Between(_) | Ink::Kept(_) | Ink::Lines { .. } => {}
                }
                if let Some(fix) = kind.fix() {
                    // Two ends of a fix with only a comma between them ("said ,hello" put back) are
                    // one stretch, or the rings round them would land on each other and the comma.
                    let off = matches!(kind, Ink::Kept(_) | Ink::Refused(_) | Ink::Lines { off: true, .. });
                    let only_marks = |s: &str| s.chars().all(|c| !c.is_alphanumeric() && !c.is_whitespace());
                    match marks.last_mut() {
                        Some(m) if m.fix == fix && only_marks(&text[m.bytes.end..start_byte]) => {
                            m.bytes.end = byte;
                            m.off |= off;
                        }
                        _ => marks.push(LineMark {
                            fix,
                            bytes: start_byte..byte,
                            off,
                            lines: matches!(kind, Ink::Lines { .. }),
                        }),
                    }
                }
            }
            lines.push(WrappedLine {
                text,
                struck,
                markers,
                lazy_added,
                lazy_markers: OnceCell::new(),
                marks,
                mark_spans: OnceCell::new(),
            });
        }
        lines
    };
    let wrapped = Rc::new(WrappedPara { lines });
    let entry = WrapCacheEntry {
        hash,
        max_w_bits,
        size_bits,
        mono: ts.mono,
        runs: runs.iter().map(|&(s, i)| (s.to_string(), i)).collect(),
        wrapped: wrapped.clone(),
    };
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        c.insert(0, entry);
        if c.len() > 8 {
            c.truncate(8);
        }
    });
    wrapped
}

/// The part of `bytes` of `line` that has ink: a word taken out or put in brings a space with it,
/// and a strike, a pink plate or a ring drawn over that one runs into the next word. All of it when
/// spaces are all there is.
fn inked(line: &str, bytes: &std::ops::Range<usize>) -> std::ops::Range<usize> {
    let words = &line[bytes.clone()];
    let start = bytes.start + (words.len() - words.trim_start().len());
    let end = bytes.start + words.trim_end().len();
    if start < end { start..end } else { bytes.clone() }
}

/// Whether letters stand right against `ink` of `line`, to its left and to its right: "yes," has one
/// against its comma, and Chinese has them on both sides.
fn letters_against(line: &str, ink: &std::ops::Range<usize>) -> (bool, bool) {
    let letter = |g: Option<&str>| g.is_some_and(|g| !is_ws_grapheme(g) && !matches!(g, LRM | RLM));
    let before = letter(line[..ink.start].graphemes(true).next_back());
    let after = letter(line[ink.end..].graphemes(true).next());
    if reads_rtl(&line[ink.clone()]).or_else(|| reads_rtl(line)).unwrap_or(false) { (after, before) } else { (before, after) }
}

/// Where the ink of `bytes` of `line` stands (`inked`): (x, width).
fn span_of(line: &str, bytes: &std::ops::Range<usize>, max_w: f32) -> (f32, f32) {
    span_at(line, &inked(line, bytes), max_w)
}

/// Where `bytes` of `line` stand, the blanks at their ends too: (x, width).
fn span_at(line: &str, bytes: &std::ops::Range<usize>, max_w: f32) -> (f32, f32) {
    let adv = SUB * MONO_ADVANCE;
    // Letters end where the paper does, but a space can hang off the line's end.
    let max_w = if line[bytes.clone()].trim().is_empty() { max_w + adv } else { max_w };
    if line.bytes().all(|b| (0x20..=0x7E).contains(&b)) {
        let x = (bytes.start as f32 * adv).min(max_w);
        return (x, (bytes.end as f32 * adv).min(max_w) - x);
    }
    let spans = shaped_marker_spans(line, &[(bytes.start, bytes.end)], max_w);
    let x0 = spans.iter().map(|s| s.0).fold(f32::INFINITY, f32::min);
    let x1 = spans.iter().map(|s| s.1).fold(0.0, f32::max);
    if x0.is_finite() { (x0, (x1 - x0).max(0.0)) } else { (0.0, 0.0) }
}

/// Where the words of a fix's stretch of `line` stand, from the left: (x, width). One place, but in
/// a line with Arabic or Hebrew, where the words between the writer's word and Iris's can be
/// somebody else's: "محمد بكرة" with the second word turned into "tomorrow" has the first between
/// them, and a press on that one mustn't undo the change.
fn spans_of(line: &str, bytes: &std::ops::Range<usize>, max_w: f32) -> Vec<(f32, f32)> {
    let words: Vec<(usize, usize)> = line[bytes.clone()]
        .split_word_bound_indices()
        .filter(|(_, w)| !w.trim().is_empty())
        .map(|(i, w)| (bytes.start + i, bytes.start + i + w.len()))
        .collect();
    if words.is_empty() || !line.chars().any(is_rtl_char) {
        return vec![span_of(line, bytes, max_w)];
    }
    let places = a_space_apart(shaped_marker_spans(line, &words, max_w));
    if places.is_empty() { vec![span_of(line, bytes, max_w)] } else { places }
}

/// The stretches (x, end), from the left, with those a space or less apart made one: (x, width).
fn a_space_apart(spans: Vec<(f32, f32)>) -> Vec<(f32, f32)> {
    let mut out: Vec<(f32, f32)> = Vec::new();
    for (x0, x1) in spans {
        match out.last_mut() {
            Some((x, w)) if x0 - (*x + *w) <= SUB * MONO_ADVANCE + 0.5 => *w = x1 - *x,
            _ => out.push((x0, x1 - x0)),
        }
    }
    out
}

/// Computes visual horizontal `(x0, x1)` spans for `added_ranges` on one line using GPUI's shaped
/// glyph positions, handling CJK wide glyphs, ZWJ emoji, combining marks, and RTL bidi order.
fn shaped_marker_spans(line: &str, added_ranges: &[(usize, usize)], max_w: f32) -> Vec<(f32, f32)> {
    if added_ranges.is_empty() || line.is_empty() {
        return vec![];
    }
    let Some(shaped) = shape_line(subtitle(), line) else {
        // Fallback for unit tests with no platform `TextSystem`.
        let adv = SUB * MONO_ADVANCE;
        let mut out = Vec::new();
        let mut x = 0.0f32;
        let mut byte = 0usize;
        for g in line.graphemes(true) {
            let gw = fallback_grapheme_w(g, adv);
            let next_byte = byte + g.len();
            if added_ranges.iter().any(|&(s, e)| byte >= s && byte < e) {
                if let Some((_, last_x1)) = out.last_mut().filter(|(_, x1): &&mut (f32, f32)| (x - *x1).abs() < 0.5) {
                    *last_x1 = (x + gw).min(max_w);
                } else {
                    out.push((x, (x + gw).min(max_w)));
                }
            }
            x += gw;
            byte = next_byte;
        }
        return out;
    };

    let glyphs: Vec<(f32, usize)> = shaped
        .runs
        .iter()
        .flat_map(|r| r.glyphs.iter().map(|g| (f32::from(g.position.x), g.index)))
        .collect();
    // A line that reads right to left hangs its last space off the left of the paper, so that much
    // less of its width is to the right.
    let hung = glyphs.iter().map(|g| g.0).fold(0.0f32, f32::min);
    glyph_spans(glyphs, added_ranges, (f32::from(shaped.width()) + hung).min(max_w), max_w)
}

/// The stretches of a line `line_w` wide that `ranges` take up, from where its glyphs stand
/// (x, byte).
fn glyph_spans(mut glyphs: Vec<(f32, usize)>, ranges: &[(usize, usize)], line_w: f32, max_w: f32) -> Vec<(f32, f32)> {
    if glyphs.is_empty() {
        return vec![];
    }
    glyphs.sort_by(|a, b| a.0.total_cmp(&b.0));

    // Glyphs sharing the same visual x (a letter and its accent) make one column. A vowel sign
    // with no width of its own (Hindi's "मै") stands where the next letter or space starts: that
    // column is the later glyph's, or a mark would run on over the space.
    let mut cols: Vec<(f32, bool)> = Vec::new();
    let mut k = 0;
    while k < glyphs.len() {
        let (x0, mut owner) = glyphs[k];
        while k < glyphs.len() && (glyphs[k].0 - x0).abs() < 0.05 {
            owner = owner.max(glyphs[k].1);
            k += 1;
        }
        cols.push((x0, ranges.iter().any(|&(s, e)| owner >= s && owner < e)));
    }

    let mut spans: Vec<(f32, f32)> = Vec::new();
    for i in 0..cols.len() {
        let (x0, marked) = cols[i];
        if !marked {
            continue;
        }
        let x1 = cols.get(i + 1).map(|(nx, _)| *nx).unwrap_or(line_w).min(max_w);
        if x1 <= x0 + 0.1 {
            continue;
        }
        if let Some((_, last_x1)) = spans.last_mut().filter(|(_, prev_x1)| (x0 - *prev_x1).abs() <= 1.0) {
            *last_x1 = x1;
        } else {
            spans.push((x0, x1));
        }
    }
    spans
}

/// A paragraph of the panel's text at 13.5 with 5 points between lines, the pink marker
/// printed behind Iris's words (`PrintedMarker`) and removals crossed out in blue pencil (`pencil_line`).
/// Virtualizes long scrolling paragraphs (`> 20` lines) to the visible viewport + 2-line overscan
/// and paints all markers in a single `canvas` using ONE shared 96×96 pink screen texture.
fn paragraph_view(runs: &[(&str, Ink)], color: Rgb8, scale: f32, visible: Option<(f32, f32)>) -> Div {
    paragraph_with_marks(runs, color, scale, visible, |_| None)
}

/// `paragraph_view`, with `mark` drawing each fix in view under the words (`marks::piece`).
fn paragraph_with_marks(
    runs: &[(&str, Ink)],
    color: Rgb8,
    scale: f32,
    visible: Option<(f32, f32)>,
    mark: impl Fn(crate::marks::Piece) -> Option<AnyElement>,
) -> Div {
    let tw = words_w();
    let wrapped = cached_wrap(runs, tw, subtitle());
    let total_lines = wrapped.lines.len();
    let pitch = LINE + LINE_GAP;
    let total_h = if total_lines == 0 {
        0.0
    } else {
        total_lines as f32 * LINE + (total_lines - 1) as f32 * LINE_GAP
    };
    let (first, last) = match visible {
        Some((vis_top, vis_bot)) if total_lines > 20 => {
            let f = ((vis_top / pitch).floor() as isize - 2).max(0) as usize;
            let l = (((vis_bot / pitch).ceil() as isize) + 2).clamp(0, total_lines as isize) as usize;
            let f = f.min(total_lines);
            (f, l.max(f))
        }
        _ => (0, total_lines),
    };
    // Cut below the last line and above the first, not at them: Arabic and Thai hang lower than Iris's
    // own letters, and lost their tails.
    let mut para = div().flex().flex_col().gap(z(LINE_GAP)).w(z(tw)).py(z(HANG)).my(z(-HANG)).overflow_hidden();
    let mut marker_rects: Vec<(f32, f32, f32, f32)> = Vec::new();
    let mut worn_rects: Vec<(f32, f32, f32, f32)> = Vec::new();
    let mut strikes: Vec<(f32, f32, f32, String)> = Vec::new();
    for (n, line) in wrapped.lines[first..last].iter().enumerate() {
        let line_idx = first + n;
        // GPUI's own strike is a ruler's line: ours is a pencil's, from where the words stand.
        for r in &line.struck {
            let words = &line.text[inked(&line.text, r)];
            let y = line_idx as f32 * pitch;
            let places = spans_of(&line.text, r, tw);
            if only_marks(words) {
                worn_rects.extend(places.iter().map(|&(x, w)| (x - 0.5, y + 1.0, w + 1.0, LINE - 2.0)));
            }
            strikes.extend(places.into_iter().map(|(x, w)| (x, y, w, words.to_string())));
        }
        for &(x0, x1) in line.marker_spans(tw) {
            let x = x0 - 1.5;
            let y = line_idx as f32 * pitch + 1.0;
            let w = (x1 - x0) + 3.0;
            let h = LINE - 2.0;
            if w > 0.5 {
                marker_rects.push((x, y, w, h));
            }
        }
        // Lines spaced out (`lineSpacing(5)`) sit on whole-point lines in SwiftUI: 17, not 16.2.
        para = para.child(letters(line, color, tw));
    }
    // The markers go first, behind the words.
    let mut with_markers = div().relative().w(z(tw));
    if first > 0 || last < total_lines {
        with_markers = with_markers.h(z(total_h));
    }
    // What says a fix can be touched goes under its pink, which is printed over everything.
    for piece in mark_pieces(&wrapped, first..last, tw) {
        with_markers = with_markers.children(mark(piece));
    }
    for (rects, tile) in [(marker_rects, marker_screen_tile(scale)), (worn_rects, worn_screen_tile(scale))] {
        if rects.is_empty() {
            continue;
        }
        let k = zoom();
        let plates = canvas(|_, _, _| (), move |b, _, window, _| {
            for &(x, y, w, h) in &rects {
                paint_marker_rect(window, b.origin, x, y, w, h, k, &tile);
            }
        });
        with_markers = with_markers.child(plates.absolute().top_0().left_0().w(z(tw)).h(z(total_h)));
    }
    let with_words = if first > 0 {
        with_markers.child(at(para, 0.0, first as f32 * pitch))
    } else {
        with_markers.child(para)
    };
    with_words.children(strikes.into_iter().map(|(x, y, w, words)| {
        at(pencil_line(&words, w, SUB, 1.0, scale), x, y + BASE)
    }))
}

/// Room above and below a line for what hangs out of it. Less than `LINE_GAP`, or the next line shows.
const HANG: f32 = 4.0;

/// How a stretch of a line is printed.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Wear {
    No,
    /// Crossed out: letters in light ink (`ink::WORN`).
    Letters,
    /// An emoji crossed out. It has colours of its own, so it's printed faint instead.
    Picture,
}
/// About as light on the paper as `ink::WORN` is beside `ink::INK`.
const FAINT: f32 = 0.45;

/// One line's letters, the crossed-out ones worn. GPUI colours a line from its left with the colours
/// in reading order, so Arabic or Hebrew would wear the word beside the crossed-out one instead, and
/// no colour changes an emoji: a line with those is printed a stretch at a time, each its own way.
fn letters(line: &WrappedLine, color: Rgb8, tw: f32) -> Div {
    let pictures = if line.struck.is_empty() || line.text.is_ascii() { vec![] } else { emoji_in(&line.text) };
    let crossed = |at: &usize| line.struck.iter().any(|r| r.contains(at));
    if line.struck.is_empty() || !(line.text.chars().any(is_rtl_char) || pictures.iter().any(crossed)) {
        let worn = |r| (inked(&line.text, r), HighlightStyle { color: Some(col(ink::WORN).into()), ..Default::default() });
        return styled(subtitle().line(LINE), color).child(StyledText::new(line.text.clone()).with_highlights(line.struck.iter().map(worn)));
    }
    let stretch = |(x, w, wear): (f32, f32, Wear)| {
        let words = styled(subtitle().line(LINE), if wear == Wear::Letters { ink::WORN } else { color }).w(z(tw)).child(line.text.clone());
        let cut = div().relative().w(z(w)).h(z(LINE + 2.0 * HANG)).overflow_hidden().child(at(words, -x, HANG));
        at(if wear == Wear::Picture { cut.opacity(FAINT) } else { cut }, x, -HANG)
    };
    let struck = line.struck.iter()
        .flat_map(|r| by_wear(&line.text, r, &pictures))
        .flat_map(|(r, wear)| spans_of(&line.text, &r, tw).into_iter().map(move |(x, w)| (x, w, wear)))
        .collect();
    div().relative().w(z(tw)).h(z(LINE)).children(stretches(struck, tw).into_iter().map(stretch))
}

/// Where in `line` the system draws a picture, not a letter: an emoji's first byte.
fn emoji_in(line: &str) -> Vec<usize> {
    let Some(shaped) = shape_line(subtitle(), line) else { return vec![] };
    shaped.runs.iter().flat_map(|r| r.glyphs.iter().filter(|g| g.is_emoji).map(|g| g.index)).collect()
}

/// The crossed-out `bytes` of `line` cut between its letters and its pictures.
fn by_wear(line: &str, bytes: &std::ops::Range<usize>, pictures: &[usize]) -> Vec<(std::ops::Range<usize>, Wear)> {
    let mut out: Vec<(std::ops::Range<usize>, Wear)> = Vec::new();
    for (i, g) in line[bytes.clone()].grapheme_indices(true) {
        let at = bytes.start + i..bytes.start + i + g.len();
        let wear = if pictures.iter().any(|p| at.contains(p)) { Wear::Picture } else { Wear::Letters };
        match out.last_mut() {
            Some((r, w)) if *w == wear => r.end = at.end,
            _ => out.push((at, wear)),
        }
    }
    out
}

/// A line `tw` wide cut where its crossed-out words (x, width) start and end: (x, width, how it's
/// printed), from the left. One that starts off the paper is only as wide as what's on it.
fn stretches(mut struck: Vec<(f32, f32, Wear)>, tw: f32) -> Vec<(f32, f32, Wear)> {
    struck.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut out, mut x) = (Vec::new(), 0.0);
    for (from, w, wear) in struck {
        let (from, end) = (from.max(x), (from + w).max(x));
        out.push((x, from - x, Wear::No));
        out.push((from, end - from, wear));
        x = end;
    }
    out.push((x, tw - x, Wear::No));
    out.retain(|(_, w, _)| *w > 0.0);
    out
}

/// Where the letters stand on a line of the panel's text, down from its top.
const BASE: f32 = 14.0;

/// The marks on `lines` of the wrapped answer. A fix's first line is its part 0 wherever it is, so
/// a mark scrolled half out of view keeps its name. A fix that moved words has other fixes' marks
/// between its own.
fn mark_pieces(wrapped: &WrappedPara, lines: std::ops::Range<usize>, tw: f32) -> Vec<crate::marks::Piece> {
    let mut out = Vec::new();
    // How many parts of each fix have been met so far.
    let mut met: Vec<usize> = Vec::new();
    for (n, line) in wrapped.lines[..lines.end].iter().enumerate() {
        for (k, m) in line.marks.iter().enumerate() {
            let fix = m.fix as usize;
            met.resize(met.len().max(fix + 1), 0);
            if n >= lines.start {
                for (at, &Place { x, w, on, tight }) in line.fix_spans(tw)[k].iter().enumerate() {
                    out.push(crate::marks::Piece { index: fix, part: met[fix] + at, parts: 0, x, y: n as f32 * (LINE + LINE_GAP), w, off: m.off, on, tight });
                }
            }
            met[fix] += line.places(k, tw);
        }
    }
    out.iter_mut().for_each(|p| p.parts = met[p.index]);
    out
}

/// One shared 96×96 pt pink riso screen tile (at 62% opacity, straight BGRA), reused across every
/// diff marker in the panel and Setup previews via GPUI's native sub-tile UV cropping.
fn marker_screen_tile(scale: f32) -> Img {
    screen_tile(ink::PINK, 0.62, scale)
}

/// The patch under a mark or a blank that's crossed out, in the ink its letters are worn to. A word
/// is enough to see a line through. A full stop isn't: with a line over it, it read as a comma or a
/// dash, and a blank is only paper. Not pink: pink is what gets pasted.
fn worn_screen_tile(scale: f32) -> Img {
    screen_tile(ink::WORN, 0.24, scale)
}

fn screen_tile(color: Rgb8, strength: f32, scale: f32) -> Img {
    let plate = Plate { w: 96.0, h: 96.0, scale };
    riso::cached_bgra(format!("marker-screen-96-{color:?}"), &plate, || {
        let tile = riso::screen(96, 96, color, 31, 0.55, 0.6);
        let (pw, ph) = plate.px();
        let a = (strength * 255.0).round() as u8;
        let mut out = vec![0u8; (pw * ph * 4) as usize];
        for py in 0..ph {
            let ty = (((py as f32 + 0.5) / scale).floor() as i64).rem_euclid(96) as usize;
            for px_ in 0..pw {
                let tx = (((px_ as f32 + 0.5) / scale).floor() as i64).rem_euclid(96) as usize;
                let c = tile[ty * 96 + tx];
                let o = ((py * pw + px_) * 4) as usize;
                out[o] = c.2;
                out[o + 1] = c.1;
                out[o + 2] = c.0;
                out[o + 3] = a;
            }
        }
        out
    })
}

/// Paints a single marker rectangle `(x, y, w, h)` aligned to the paragraph origin `origin`
/// by tiling the single cached 96×96 pink screen via `window.paint_image`'s sub-tile cropping.
#[allow(clippy::too_many_arguments)]
fn paint_marker_rect(
    window: &mut gpui::Window,
    origin: Point<Pixels>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    k: f32,
    tile: &Img,
) {
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let tile_span = 96.0 * k;
    let marker_bounds = Bounds {
        origin: point(origin.x + px(x * k), origin.y + px(y * k)),
        size: size(px(w * k), px(h * k)),
    };
    let tx0 = (x / 96.0).floor() as i32;
    let tx1 = ((x + w) / 96.0).ceil() as i32;
    let ty0 = (y / 96.0).floor() as i32;
    let ty1 = ((y + h) / 96.0).ceil() as i32;
    for ty in ty0..ty1 {
        for tx in tx0..tx1 {
            let tile_bounds = Bounds {
                origin: point(origin.x + px(tx as f32 * tile_span), origin.y + px(ty as f32 * tile_span)),
                size: size(px(tile_span), px(tile_span)),
            };
            let _ = window.paint_image(marker_bounds, tile_bounds, Default::default(), tile.clone(), 0, false);
        }
    }
}

/// Shared `PrintedMarker` tile (the 62% pink riso screen printed behind Iris's added/changed words)
/// used by both the live panel and Setup's interactive rewrite previews.
pub(crate) fn printed_marker(x: f32, y: f32, w: f32, h: f32, scale: f32) -> gpui::AnyElement {
    let tile = marker_screen_tile(scale);
    let k = zoom();
    canvas(|_, _, _| (), move |b, _, window, _| {
        let origin = point(b.origin.x - px(x * k), b.origin.y - px(y * k));
        paint_marker_rect(window, origin, x, y, w, h, k, &tile);
    })
    .flex_none()
    .w(z(w))
    .h(z(h))
    .into_any_element()
}

/// The answer's words alone, for the component sheet.
#[cfg(feature = "tooling")]
pub fn answer(p: &Panel, scale: f32) -> Div {
    content_view(p, scale, None, None)
}

/// What turns fix `i` off or on (`Look::fix`); none while the answer is only leaving.
type FixAct<'a> = Option<&'a dyn Fn(usize) -> crate::interact::Act>;

/// The answer's words, laid out at the zoom their letters are drawn at (`zoom_for`) in a box of
/// the paper's own, so the paper round them is the same size whatever that is.
fn content_view(p: &Panel, scale: f32, visible: Option<(f32, f32)>, fix: FixAct) -> Div {
    let words = || words_view(p, scale, visible, fix);
    if zoom_for(subtitle(), words_room()) == zoom() {
        return words();
    }
    sized(text_w(), natural_height(p)).child(with_zoom_for(subtitle(), words_room(), words))
}

fn words_view(p: &Panel, scale: f32, visible: Option<(f32, f32)>, fix: FixAct) -> Div {
    let tw = words_w();
    match &p.phase {
        Phase::Preparing => {
            let draft = display_draft(&p.original);
            paragraph_view(&[(draft.as_ref(), Ink::Plain)], hue::I9, scale, visible)
        }
        Phase::Generating(partial) => {
            let draft = display_draft(&p.original);
            let draft_h = para_height(&[(draft.as_ref(), Ink::Plain)]);
            // The draft's height is held while the answer streams in (up to what the paper shows,
            // so a long draft leaves nothing blank to scroll into); once the answer runs past it,
            // the answer so far holds it (as `body_height` says).
            let held = draft_h.min(MAX_BODY.get());
            let shown = if partial.is_empty() {
                // `WaitingText`: breathe gently (1.0 ↔ 0.45 over 0.8 s each way) while waiting
                // for the first word; still in snapshots and under Reduce Motion.
                let waiting = paragraph_view(&[(draft.as_ref(), Ink::Plain)], hue::I9, scale, visible);
                if let Some(l) = crate::interact::get().filter(|l| l.view.is_some() && !l.reduce_motion && !crate::app::with_settings(|s| s.light_mode_active())) {
                    let t = l.waiting_text_elapsed();
                    let wave = 0.5 + 0.5 * (std::f32::consts::PI * t / 0.8).cos();
                    waiting.opacity(0.45 + 0.55 * wave)
                } else {
                    waiting
                }
            } else if !p.streaming_patch
                && draft_h > MAX_BODY.get()
                && let Some(tail) = remaining_draft_tail(draft.as_ref(), partial)
            {
                // Multi-paragraph long draft streaming a tone: keep untouched trailing paragraphs
                // visible in calm muted ink below the live rewrite instead of wiping the sheet blank.
                let partial_h = para_height(&[(partial.as_str(), Ink::Plain)]);
                let tail_y = partial_h + STREAM_TAIL_GAP;
                let tail_vis = visible.map(|(v0, v1)| ((v0 - tail_y).max(0.0), (v1 - tail_y).max(0.0)));
                div().flex().flex_col().gap(z(STREAM_TAIL_GAP))
                    .child(paragraph_view(&[(partial.as_str(), Ink::Plain)], hue::I12, scale, visible))
                    .child(paragraph_view(&[(tail, Ink::Plain)], hue::I9, scale, tail_vis).opacity(0.45))
            } else {
                paragraph_view(&[(partial.as_str(), Ink::Plain)], hue::I12, scale, visible)
            };
            div().w(z(tw)).min_h(z(held)).child(shown)
        }
        Phase::Done(a) => {
            let changes = p.changes();
            let live = crate::interact::get().unwrap_or_else(crate::interact::Live::still);
            let why = p.reasons(&changes);
            let undoable = undoable(p);
            let words = paragraph_with_marks(&runs(p), hue::I12, scale, visible, |piece| {
                let c = changes.get(piece.index)?;
                let does = match fix {
                    None => crate::marks::Does::Nothing,
                    Some(_) if !undoable => crate::marks::Does::SaysWhy,
                    Some(f) => crate::marks::Does::Undoes(f(piece.index)),
                };
                Some(crate::marks::piece(&live, piece, c, a.one(), p.picked == Some(piece.index), why.get(piece.index)?.as_ref().map(|r| r.words()), does, scale))
            });
            let mut c = div().flex().flex_col().gap(z(12.0)).child(words);
            if a.translated {
                let wrote_full = format!("You wrote: {}", p.original);
                let (lines, truncated) = you_wrote_lines(&p.original);
                let block = with_zoom_for(caption(), 1.0, || {
                    let mut block = div().flex().flex_col().w(z(tw)).overflow_hidden();
                    for line in lines {
                        block = block.child(styled(caption(), hue::I10).child(line));
                    }
                    block
                });
                // On its way out it's only a picture, as the marks are (`marks::piece`).
                if fix.is_none() && live.view.is_some() {
                    return c.child(block);
                }
                let mut block = block.id("you-wrote").role(Role::Label).aria_label(wrote_full.clone());
                if truncated {
                    let tip = wrote_full;
                    block = block.tooltip(move |_, cx| crate::parts::tooltip_view(tip.clone(), cx));
                }
                c = c.child(block);
            }
            c
        }
        // The draft in grey, untouched: what went wrong is the red pen at the bottom left.
        Phase::Failed(_) => {
            let draft = display_draft(&p.original);
            paragraph_view(&[(draft.as_ref(), Ink::Plain)], hue::I9, scale, visible)
        }
    }
}

// MARK: - The bottom row

/// Cuts `s` to `room` points in `ts` on grapheme boundaries, ending in `"…"`.
fn cut_end(s: &str, ts: Ts, room: f32) -> String {
    let room = room.max(0.0);
    if measured_w(ts, s) <= room + 0.5 {
        return s.to_string();
    }
    let gs: Vec<&str> = s.graphemes(true).collect();
    let mut best = String::from("…");
    for k in 1..=gs.len() {
        let prefix: String = gs[..k].concat();
        let cand = format!("{}…", prefix.trim_end());
        if measured_w(ts, &cand) <= room + 0.5 {
            best = cand;
        } else {
            break;
        }
    }
    best
}

/// An app's name cut to `room` points at its end, as people say it for short: "T3 Code…",
/// "Microsoft Out…". What's left of a word that only just began goes with it, and so does a bracket
/// or a dash with nothing after it: "T3 Code (N…" reads as a mistake.
fn cut_name(s: &str, ts: Ts, room: f32) -> String {
    let cut = cut_end(s, ts, room);
    if cut == s {
        return cut;
    }
    let tidy = |s: &str| s.trim_end_matches(|c: char| c.is_whitespace() || "([{<-–—:;,.&+/|\"“'‘".contains(c)).to_string();
    let kept = tidy(cut.trim_end_matches('…'));
    let whole_words = kept.rsplit_once(char::is_whitespace).map(|(words, begun)| (tidy(words), begun.chars().filter(|c| c.is_alphanumeric()).count()));
    // Cut right after a word, `kept` ends whole: "Visual Studio…".
    let mid_word = s[kept.len()..].starts_with(char::is_alphanumeric);
    match whole_words {
        _ if kept.is_empty() => cut,
        Some((words, begun)) if mid_word && begun <= 2 && words.graphemes(true).count() >= 5 => format!("{words}…"),
        _ => format!("{kept}…"),
    }
}

/// The bottom row's rules (`Panel::footer`), less the hint to pick a fix when none is marked:
/// there'd be nothing to see it on. Nor when nothing on the keyboard could undo the one picked: the
/// hint says that's what it's for.
fn foot(p: &Panel) -> crate::model::Footer {
    let mut f = p.footer();
    if let Note::Keys { fixes, .. } = &mut f.note {
        *fixes &= p.answer().is_some_and(shows_marks);
        *fixes &= undoable(p);
        *fixes &= p.keys.key(Does::UndoFix).is_some();
    }
    f
}

/// How long an answer takes before the panel says how to stop it: most are there sooner.
const STOP_AFTER: f32 = 1.2;

/// Esc's hint beside the button while Iris works, if the waking note still has room for its words: how
/// wide the hint is, and the room the note has.
pub(crate) fn beside_working(button_w: f32) -> (Option<f32>, f32) {
    const NOTE_LEAST: f32 = 250.0;
    let room = (text_w() - button_w - 24.0).max(0.0);
    let stop = key_hint_w(&crate::keys::key("esc"), STOP);
    let left = room - stop - 12.0;
    if left >= NOTE_LEAST { (Some(stop), left) } else { (None, room) }
}

const STOP: &str = "Cancel";

pub(crate) fn footer(p: &Panel, look: &Look) -> Div {
    let scale = look.scale;
    let pw = width();
    let tw = text_w();
    let f = foot(p);
    let answered = p.answer().is_some();
    let working = matches!(p.phase, Phase::Preparing | Phase::Generating(_));

    // The button, fixed: the shared kit's `TactileButton`, pressing which does `look.act`.
    use crate::controls::{self, Button};
    let act = look.act.clone().unwrap_or_else(|| crate::interact::act(|_, _| {}));
    let keys = &p.keys;
    let its_key = if matches!(f.action, Action::TryAgain) { Does::TryAgain } else { Does::Replace };
    let build = |with_key: bool| {
        let b = match f.action {
            Action::None => return None,
            Action::TryAgain => Button::secondary("Try again"),
            Action::Report => Button::secondary("Report this"),
            a => {
                let title = match a {
                    Action::Checking => "Checking…",
                    Action::Writing => "Writing…",
                    Action::Done => "Done",
                    Action::Copy => "Copy",
                    _ => "Replace",
                };
                Button::primary(title).loading(working).reserve("Checking…").enabled(answered)
            }
        };
        let mut b = b.id("panel-action");
        let chip = keys.chip(its_key);
        if with_key && !chip.is_empty() && (answered || its_key == Does::TryAgain) {
            b = b.key_chip(&chip);
        }
        Some(controls::button(&b, scale, act.clone()))
    };
    let mut button: Option<(gpui::AnyElement, f32)> = build(true);

    // The next tone's hint at the right when a failed check offers no Try again.
    let one = p.answer().map_or(One::Fix, crate::model::Answer::one);
    let plain = About { one, again: false };
    let tone_hint = key_and_words(keys, Does::NextTone, plain, Some(0));
    let hint_w = tone_hint.as_ref().map_or(0.0, |(key, label)| key_hint_w(key, label));
    let mut hint = f.next_tone && button.is_none() && tone_hint.is_some();
    let right_of = |button: &Option<(gpui::AnyElement, f32)>, hint: bool| {
        button.as_ref().map_or(0.0, |(_, w)| *w) + if hint { hint_w } else { 0.0 }
    };
    let badge_words = match &f.note {
        Note::Translated => Some("Translated, check it reads right"),
        Note::BigRewrite => Some("Big rewrite, read it first"),
        Note::ListMissing => Some(LIST_MISSING),
        Note::TextMissing => Some(TEXT_MISSING),
        _ => None,
    };
    // A failed check's note is what says what went wrong, so it keeps its words: when it can't
    // fit whole, the hint gives way first (its key still works), then the button's key (it still
    // works, and VoiceOver still says it).
    let short = |a: Does, again: bool| key_and_words(keys, a, About { one, again }, Some(1)).map_or(0.0, |(key, label)| key_hint_w(&key, label));
    let need = match &f.note {
        Note::Problem(words) => problem_note_w(words),
        // The row is measured for the keys Iris comes with. A longer one somebody chose goes from the
        // button before it costs the row a warning, or how to undo a fix.
        Note::Keys { fixes: true, .. } => short(Does::NextFix, none_on(f.left)),
        Note::Picked { off, .. } => short(Does::UndoFix, *off),
        Note::Copied => done_note_w("copied", 20.0),
        Note::Copying => brush_w(COPYING, 20.0),
        Note::LooksGood => looks_good_w(),
        Note::Retry(_) => LEAST_RETRY,
        _ => badge_words.map_or(0.0, |words| badge_w(words) + BESIDE_BADGE_GAP + short(Does::TryAgain, false)),
    };
    let problem = matches!(f.note, Note::Problem(_));
    // Never cut, so they'd push the button off the paper.
    let whole = matches!(f.note, Note::Copied | Note::Copying | Note::LooksGood | Note::Retry(_));
    if problem && hint && need > tw - right_of(&button, hint) - 20.0 {
        hint = false;
    }
    if (whole || problem && its_key == Does::TryAgain || keys.is_chosen(its_key)) && need > tw - right_of(&button, hint) - 20.0 {
        button = build(false);
    }
    let right_w = right_of(&button, hint);
    let (stop_w, waking_w) = if working { beside_working(right_w) } else { (None, (tw - right_w - 24.0).max(0.0)) };

    // The app: "into" (or "nothing to change in") and its name on tape.
    let app = f.app.as_ref().map(|label| {
        let (lead, name) = match label {
            AppLabel::PastesInto(n) => ("into", n.as_str()),
            AppLabel::NothingToChange(n) => ("nothing to change in", n.as_str()),
        };
        (lead, name, p.app_bundle.is_some())
    });

    // The note, fixed unless it's a badge; constrained so long problem/retry notes never push
    // right-hand actions off the paper or crush the app tape into "…".
    let mut note_tooltip: Option<String> = None;
    let fixed_note: Option<(Div, f32)> = match &f.note.clone() {
        Note::Copied => Some(done_note("copied", 20.0, scale)),
        Note::Copying => Some(brush_note(COPYING, 20.0, hue::I11, scale)),
        Note::Waking => {
            let still = match crate::interact::get() {
                Some(l) if l.view.is_some() => l.reduce_motion || crate::app::with_settings(|s| s.light_mode_active()),
                _ => look.preparing_elapsed.is_none(),
            };
            let (e, w) = crate::loading_note::note(look.preparing_elapsed, still, look.late_from, waking_w, scale);
            (w > 0.0).then_some((e, w))
        }
        Note::None => {
            if let Some((frozen_t, exit_elapsed)) = look.waking_exit {
                let still = match crate::interact::get() {
                    Some(l) if l.view.is_some() => l.reduce_motion || crate::app::with_settings(|s| s.light_mode_active()),
                    _ => false,
                };
                crate::loading_note::exit_note(frozen_t, exit_elapsed, still, look.late_from, waking_w, scale)
            } else {
                None
            }
        }
        Note::Retry(r) => {
            let mut chars = r.chars();
            let lower = match chars.next() {
                Some(first) => format!("{}{}", first.to_lowercase(), chars.as_str()),
                None => String::new(),
            };
            let reserve_for_app = if app.is_some() && tw >= 440.0 { 112.0 } else { 0.0 };
            let max_w = (tw - right_w - 20.0 - reserve_for_app).max(LEAST_RETRY);
            let (e, w, was_cut) = done_note_fit(&lower, 20.0, max_w, scale);
            if was_cut {
                note_tooltip = Some(r.clone());
            }
            Some((e, w))
        }
        Note::LooksGood => Some(looks_good(scale)),
        Note::Problem(words) => {
            let max_w = (tw - right_w - 20.0).max(0.0);
            let (e, w, was_cut) = problem_note_fit(words, max_w, scale);
            if was_cut {
                note_tooltip = Some(words.clone());
            }
            Some((e, w))
        }
        Note::Keys { next_tone, try_again, fixes } => {
            let app_w = app.as_ref().map_or((0.0, 0.0), |(_, name, icon)| tape_sizes(name, *icon));
            let hints = key_hints(keys, *next_tone, *try_again, fixes.then_some(none_on(f.left)), app_w, tw - right_w - 20.0);
            let w = hints_w(&hints);
            let r = hints.iter().fold(div().flex().flex_row().flex_none().gap(z(12.0)), |r, (key, label)| r.child(key_hint(key, label, scale)));
            (w > 0.0).then_some((r, w))
        }
        Note::Picked { off, why } => {
            const GAP: f32 = 14.0;
            let (mut r, mut w) = (div().flex().flex_row().flex_none().items_center().gap(z(GAP)), 0.0);
            let avail = (tw - right_w - 20.0).max(0.0);
            let key = keys.chip(Does::UndoFix);
            let labels = if key.is_empty() { &[] } else { Does::UndoFix.hint(About { one, again: *off }) };
            let label_ws: Vec<f32> = labels.iter().map(|l| key_hint_w(&key, l)).collect();
            // Why the keyboard's fix was made, when it fits whole beside what the key to undo it does
            // (by itself when that has no key).
            let reason = why.as_ref().and_then(|why| {
                let ww = brush_w(why, WHY);
                let label = label_ws.iter().position(|label| ww + GAP + label <= avail);
                (label.is_some() || label_ws.is_empty() && ww <= avail).then_some((why, ww, label))
            });
            if let Some((why, ww, label)) = reason {
                r = r.child(div().flex_none().relative().top(z(-brush_raise(WHY))).child(styled(brush(WHY), hue::I12).child(why.clone())));
                w += ww + if label.is_some() { GAP } else { 0.0 };
            }
            if let Some(i) = reason.map_or_else(|| label_ws.iter().position(|w| *w <= avail), |(_, _, label)| label) {
                r = r.child(key_hint(&key, labels[i], scale));
                w += label_ws[i];
            }
            (w > 0.0).then_some((r, w))
        }
        _ => None,
    };

    // Beside a warning: what to press if it reads wrong. The warning is never cut for it.
    let beside_badge = badge_words.map_or(vec![], |words| {
        let tape = app.as_ref().map_or(0.0, |(_, name, icon)| tape_sizes(name, *icon).0);
        badge_hints(
            keys,
            p.tones.iter().filter(|t| !t.trim().is_empty()).count() != 1,
            tape,
            matches!(f.note, Note::BigRewrite | Note::ListMissing | Note::TextMissing),
            tw - right_w - badge_w(words) - BESIDE_BADGE_GAP * 2.0,
        )
    });

    // Priority footer budget: fixed controls first, then keep warning badges readable while
    // cutting (or hiding if < 4 chars fit) the app tape. Never produces negative widths.
    // With keys beside a warning the row is full, so there's no spacer with a gap on either side of
    // it (the keys take the room that's over) and nothing kept back: on Windows those 26 points are
    // the app's name.
    let (gap, spare) = if beside_badge.is_empty() { (12.0f32, 8.0f32) } else { (BESIDE_BADGE_GAP, 0.0) };
    let mut fixed = 0.0f32;
    let mut fixed_count = usize::from(beside_badge.is_empty()); // spacer
    if let Some((_, w)) = &fixed_note { fixed += w; fixed_count += 1; }
    if let Some((_, w)) = &button { fixed += w; fixed_count += 1; }
    if hint { fixed += hint_w; fixed_count += 1; }
    if !beside_badge.is_empty() { fixed += hints_w(&beside_badge); fixed_count += 1; }

    let tape_ts = martian(10.5, 430);
    let badge_nat = badge_words.map(badge_w);
    let says_why = matches!(&f.note, Note::Picked { why: Some(_), .. });
    let app_metrics = app.as_ref().map(|(_, name, has_icon)| {
        let fixed_part = tape_w(0.0, *has_icon);
        let (nat, least) = tape_sizes(name, *has_icon);
        // Beside why a fix was made it's whole or not there: ↓ through the fixes would cut the
        // name shorter and longer again.
        let min_w = if says_why { nat } else if beside_badge.is_empty() { least } else { nat.min(LEAST_BESIDE_BADGE) };
        (fixed_part, nat, min_w)
    });

    let mut badge_given: Option<f32> = None;
    let mut app_given: Option<f32> = None;

    match (badge_nat, app_metrics) {
        (Some(bn), Some((_, an, amin))) => {
            let gaps_both = gap * (fixed_count + 1) as f32;
            let room_both = (tw - fixed - gaps_both - spare).max(0.0);
            if bn + an <= room_both {
                badge_given = Some(bn);
                app_given = Some(an);
            } else if bn + amin <= room_both + 0.5 {
                // Keep the warning badge 100% untruncated; let the app tape be cut.
                badge_given = Some(bn);
                app_given = Some((room_both - bn).min(an));
            } else {
                // Not enough room for a readable tape: omit the tape and reclaim its gap for the badge.
                let gaps_one = gap * fixed_count as f32;
                let room_one = (tw - fixed - gaps_one - spare).max(0.0);
                if room_one >= 40.0 {
                    badge_given = Some(bn.min(room_one));
                }
            }
        }
        (Some(bn), None) => {
            let gaps = gap * fixed_count as f32;
            let room = (tw - fixed - gaps - spare).max(0.0);
            if room >= 40.0 {
                badge_given = Some(bn.min(room));
            }
        }
        (None, Some((_, an, amin))) => {
            let gaps = gap * fixed_count as f32;
            let room = (tw - fixed - gaps - spare).max(0.0);
            if room >= amin {
                app_given = Some(an.min(room));
            }
        }
        (None, None) => {}
    }

    let mut r = div().flex().flex_row().items_center().gap(z(gap)).px(z(16.0)).py(z(10.0)).w(z(pw));
    if let Some((e, _)) = fixed_note {
        let mut el = if matches!(f.note, Note::None) {
            div().id("note-exit").child(e)
        } else {
            let late = look.preparing_elapsed.zip(look.late_from).is_some_and(|(t, l)| t >= l);
            let words = if late && f.note == Note::Waking { crate::loading_note::voiceover(true).into() } else { note_words(keys, &f.note, f.left, one) };
            div().id("note").role(Role::Label).aria_label(words).child(e)
        };
        if let Some(tip) = note_tooltip {
            el = el.tooltip(move |_, cx| crate::parts::tooltip_view(tip.clone(), cx));
        }
        r = r.child(el);
    }
    if let (Some(words), Some(w)) = (badge_words, badge_given) {
        let shown = cut_end(words, caption(), (w - 16.0).max(8.0));
        let final_w = (16.0 + measured_w(caption(), &shown)).min(w).max(24.0);
        // Heard whole, as Swift's `Badge` text is, even when the line cuts it.
        let heard = left_words(f.left, one).map_or(words.to_string(), |left| format!("{left}. {words}"));
        let mut el = div().id("badge").role(Role::Label).aria_label(heard).child(badge(&shown, final_w));
        if shown != words {
            let tip = words.to_string();
            el = el.tooltip(move |_, cx| crate::parts::tooltip_view(tip.clone(), cx));
        }
        r = r.child(el);
    }
    if beside_badge.is_empty() {
        r = r.child(div().flex_grow_1());
    } else {
        let heard = keys_words(keys, beside_badge.len() > 1, true);
        let hints = div().id("badge-keys").role(Role::Label).aria_label(heard.join(", "))
            .child(beside_badge.iter().fold(div().flex().flex_row().flex_none().gap(z(12.0)), |r, (key, label)| r.child(key_hint(key, label, scale))));
        r = r.child(div().flex().flex_row().flex_grow_1().child(hints));
    }
    if let (Some((lead, name, has_icon)), Some(w)) = (app, app_given) {
        let fixed_part = tape_w(0.0, has_icon);
        let shown = cut_name(name, tape_ts, (w - fixed_part).max(8.0));
        let shown_w = measured_w(tape_ts, &shown);
        let icon_key = p.app_bundle.as_deref().unwrap_or(name);
        let bundle = p.app_bundle.as_deref();
        let tape = tape_label_lazy(
            &shown,
            icon_key,
            has_icon,
            || match bundle.and_then(|b| (look.icon)(b)) {
                Some(px_) => (px_, false),
                None => (riso::apps_icon_cached().clone(), true),
            },
            shown_w,
            scale,
        );
        // VoiceOver says what the tape means.
        let spoken = if lead == "into" { format!("Replaces your text in {name}") } else { format!("Nothing to change in {name}") };
        let mut el = div().flex().flex_row().flex_none().items_center().child(tape)
            .id("app").role(Role::Label).aria_label(spoken);
        if shown != name {
            let tip = name.to_string();
            el = el.tooltip(move |_, cx| crate::parts::tooltip_view(tip.clone(), cx));
        }
        r = r.child(el);
    }
    if hint && let Some((key, label)) = tone_hint {
        let heard = keys.heard(Does::NextTone, plain).unwrap_or_default();
        r = r.child(div().id("next-tone").role(Role::Label).aria_label(heard).child(key_hint(&key, label, scale)));
    }
    if stop_w.is_some() {
        let shown = match crate::interact::get() {
            Some(l) if l.view.is_some() && !crate::driven::on() => l.busy_for(STOP_AFTER),
            _ => 1.0,
        };
        r = r.child(div().id("stop").role(Role::Label).aria_label("Escape to cancel").opacity(shown).child(key_hint(&crate::keys::key("esc"), STOP, scale)));
    }
    if let Some((b, _)) = button {
        let heard = match f.action {
            Action::Checking | Action::Writing => String::new(),
            _ => keys.shortcut(its_key),
        };
        r = r.child(div().id("action").aria_keyshortcuts(heard).child(b));
    }
    r
}

/// Calm single-line update prompt beneath the panel footer when a non-blocking update is pending.
/// Never shifts the writing flow or steals keyboard focus; one click opens the live Update Card.
fn update_strip_row(
    lead: &str,
    action_label: &str,
    on_click: crate::interact::Act,
    pw: f32,
    tw: f32,
    scale: f32,
    l: &crate::interact::Live,
) -> Div {
    let label_s = action_label.to_string();
    let ts = caption();
    let act_w = measured_w(ts, action_label) + 14.0;
    let act_h = 20.0;
    let btn = crate::interact::pressable(
        l,
        "panel-update-action",
        act_w,
        act_h,
        0.97,
        Some(on_click),
        move |hover| {
            let mut box_ = sized(act_w, act_h);
            if hover > 0.001 {
                box_ = box_.child(at(
                    hand_fill(47, 0.45, act_w, act_h, crate::interact::alpha(col(hue::I3), hover)),
                    0.0,
                    0.0,
                ));
            }
            box_.child(at(
                row()
                    .w(z(act_w))
                    .h(z(act_h))
                    .items_center()
                    .justify_center()
                    .child(t(&label_s, ts, ink::PINK_TEXT)),
                0.0,
                0.0,
            ))
            .into_any_element()
        },
    )
    .role(Role::Button)
    .aria_label(format!("{lead}. {action_label}"));

    column()
        .w(z(pw))
        .child(div().pl(z(16.0)).child(pen_rule(37, tw, over(hue::I12, 0.22, ink::PAPER), 0.9)))
        .child(
            row()
                .id("panel-update-strip")
                .w(z(pw))
                .px(z(16.0))
                .py(z(5.0))
                .gap(z(8.0))
                .items_center()
                .child(sized(15.0, 15.0).child(printed(15.0, 15.0, &crate::icons::Icon::Updates.image_at(15.0, scale))))
                .child(t(lead, caption(), hue::I10))
                .child(grow())
                .child(btn),
        )
}


/// What VoiceOver reads for the answer: the completed answer, a concise working status while
/// streaming (avoiding 5 KB Accessibility/UIA tree mutations 60×/sec), or the draft on failure.
fn spoken(p: &Panel) -> String {
    match &p.phase {
        Phase::Done(_) => p.text().unwrap_or_default().into_owned(),
        Phase::Generating(_) => if p.fix_selected() { "Checking…".into() } else { "Writing…".into() },
        Phase::Preparing => p.original.clone(),
        Phase::Failed(_) => p.original.clone(),
    }
}

/// The size of the brush line on why the keyboard's fix was made.
const WHY: f32 = 18.0;

/// How long the tape with an app's `name` is, and the shortest it can be cut to and still be read
/// (~4 letters); below that there's no tape, rather than one with "…" on it.
fn tape_sizes(name: &str, has_icon: bool) -> (f32, f32) {
    let nat = tape_w(measured_w(martian(10.5, 430), name), has_icon);
    (nat, tape_w(28.0, has_icon).min(nat))
}

/// A key and the words beside it, `words` of `Does::hint`'s (0 the fullest). None when it isn't said, or
/// has no key.
fn key_and_words(keys: &Keymap, a: Does, about: About, words: Option<usize>) -> Option<(String, &'static str)> {
    let label = *a.hint(about).get(words?)?;
    let key = keys.chip(a);
    (!key.is_empty()).then_some((key, label))
}

/// The keys' hints that fit in `avail` points, beside a tape with the app's name: `app` is how long
/// it is, and the shortest it can be cut to and still be read.
///
/// ↓ is always told while there's something to undo: the marks say they can be clicked once they're
/// pointed at, and nothing else on the panel says there's a key. It used to wait for the whole name
/// and two longer hints to have their room, so beside most apps nobody ever saw it. So the others
/// are said in fewer words first, then ↓ is, then the name is cut, and Try again goes before the next
/// tone. Last of all, beside a long key somebody chose for ↓, one of the others is said without it.
/// `fixes`: there are some to go to, and whether every one is off, so ↓ is the way to have one back.
fn key_hints(keys: &Keymap, next_tone: bool, try_again: bool, fixes: Option<bool>, app: (f32, f32), avail: f32) -> Vec<(String, &'static str)> {
    // The tape has more air round it than two hints have between them.
    let [whole, least] = [app.0, app.1].map(|w| if w > 0.0 { w + 24.0 } else { 0.0 });
    let cut = whole.min(CUT_TAPE + 24.0);
    const FULL: Option<usize> = Some(0);
    const SHORT: Option<usize> = Some(1);
    // How each is said: the next tone, another go, the next fix, and the app's room.
    let says: &[(Option<usize>, Option<usize>, Option<usize>, f32)] = if fixes.is_some() {
        &[
            (FULL, FULL, FULL, whole),
            (SHORT, FULL, FULL, whole),
            (SHORT, SHORT, FULL, whole),
            (SHORT, SHORT, SHORT, whole),
            (SHORT, SHORT, FULL, cut),
            (SHORT, SHORT, SHORT, cut),
            (SHORT, None, FULL, cut),
            (SHORT, None, SHORT, cut),
            (SHORT, None, FULL, least),
            (SHORT, None, SHORT, least),
            (SHORT, None, FULL, 0.0),
            (None, None, FULL, 0.0),
            (None, None, SHORT, 0.0),
            (SHORT, None, None, 0.0),
            (None, SHORT, None, 0.0),
        ]
    } else {
        &[(FULL, FULL, None, 0.0), (FULL, None, None, 0.0), (SHORT, None, None, 0.0), (None, SHORT, None, 0.0)]
    };
    let about = About { one: One::Fix, again: fixes == Some(true) };
    says.iter().find_map(|&(tab, again, down, app)| {
        let hints: Vec<(String, &'static str)> = [
            (next_tone, Does::NextTone, tab),
            (try_again, Does::TryAgain, again),
            (fixes.is_some(), Does::NextFix, down),
        ].into_iter().filter(|(on, ..)| *on).filter_map(|(_, a, words)| key_and_words(keys, a, about, words)).collect();
        (hints_w(&hints) + app <= avail).then_some(hints)
    }).unwrap_or_default()
}

/// Under a tone's answer that left most of the writer's list out.
const LIST_MISSING: &str = "Most of your list is missing";
/// Under one that skipped a good part of the sentences.
const TEXT_MISSING: &str = "Part of your text is missing";

/// The keys beside "read it first" and "check it reads right" that fit in `room` points with the
/// app's tape, `tape` long whole. Another go comes before another tone here: it's what someone wants
/// when the answer isn't what they meant. For it alone a long name is cut, as it is for Try again
/// elsewhere, to `LEAST_BESIDE_BADGE` at the shortest. `always`: a big rewrite says it even where that
/// leaves no name (a narrow panel). "Check it reads right" has it only where the name stays whole: its
/// words are longer, and which app the translation goes to is worth more there.
fn badge_hints(keys: &Keymap, next_tone: bool, tape: f32, always: bool, room: f32) -> Vec<(String, &'static str)> {
    let [whole, cut] = [tape, tape.min(LEAST_BESIDE_BADGE)].map(|w| if w > 0.0 { w + BESIDE_BADGE_GAP } else { 0.0 });
    const FULL: Option<usize> = Some(0);
    const SHORT: Option<usize> = Some(1);
    let about = About { one: One::Fix, again: false };
    [(FULL, FULL, whole), (SHORT, SHORT, whole), (FULL, None, whole), (SHORT, None, whole), (FULL, None, cut), (SHORT, None, cut), (FULL, None, 0.0), (SHORT, None, 0.0)]
        .into_iter().filter(|(_, _, left)| always || *left == whole).find_map(|(again, tab, tape)| {
        let hints: Vec<(String, &'static str)> = [(true, Does::TryAgain, again), (next_tone, Does::NextTone, tab)]
            .into_iter().filter(|(on, ..)| *on).filter_map(|(_, a, words)| key_and_words(keys, a, about, words)).collect();
        (hints_w(&hints) + tape <= room).then_some(hints)
    }).unwrap_or_default()
}

/// The shortest an app's name is cut to for the key beside a warning: "T3 Code…", eight letters.
/// It's all the room Windows has there, where the keys say Ctrl and Enter.
const LEAST_BESIDE_BADGE: f32 = 91.7;

/// The least room "came out the same" is cut to.
const LEAST_RETRY: f32 = 120.0;

/// The room between the parts of a row with keys beside a warning.
const BESIDE_BADGE_GAP: f32 = 10.0;

/// The shortest an app's name is cut to for Try again beside it, or for longer words: about ten letters.
const CUT_TAPE: f32 = 110.0;

/// How long a row of hints is.
fn hints_w(hints: &[(String, &str)]) -> f32 {
    hints.iter().map(|(key, label)| key_hint_w(key, label) + 12.0).sum::<f32>() - if hints.is_empty() { 0.0 } else { 12.0 }
}

/// 1284 as "1,284".
fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 { out.push(','); }
        out.push(d);
    }
    out
}

/// The note while the answer is still on its way to the clipboard.
const COPYING: &str = "copying…";

/// How many fixes (or a tone's changes) are still on, once one is off. Only read aloud: with the
/// marks on the paper to see, a number there said nothing about what to do next.
fn left_words(left: Option<(usize, usize)>, one: One) -> Option<String> {
    left.map(|(on, of)| if on == 0 { "just as you wrote it".into() } else { format!("{} of {} {}", grouped(on), grouped(of), one.many()) })
}

/// Every fix is off: the text is just as the writer had it.
fn none_on(left: Option<(usize, usize)>) -> bool {
    left.is_some_and(|(on, _)| on == 0)
}

/// What VoiceOver reads for the note at the bottom left.
fn note_words(keys: &Keymap, n: &Note, left: Option<(usize, usize)>, one: One) -> String {
    let (left, all_off) = (left_words(left, one), none_on(left));
    match n {
        Note::Copied => "copied".into(),
        Note::Copying => COPYING.into(),
        Note::Waking => crate::loading_note::voiceover(false).into(),
        Note::Retry(r) => r.clone(),
        Note::LooksGood => "Looks good, nothing to fix".into(),
        Note::Problem(words) => format!("{words}. Your text wasn't changed."),
        Note::Picked { off, why } => {
            let mut v: Vec<String> = left.into_iter().chain(why.clone()).collect();
            v.extend(keys.heard(Does::UndoFix, About { one, again: *off }));
            v.join(", ")
        }
        Note::Keys { next_tone, try_again, fixes } => {
            let mut v: Vec<String> = left.into_iter().collect();
            v.extend(keys_words(keys, *next_tone, *try_again));
            if *fixes { v.extend(keys.heard(Does::NextFix, About { one, again: all_off })); }
            v.join(", ")
        }
        _ => String::new(),
    }
}

/// The hints for the next tone and another go as VoiceOver reads them.
fn keys_words(keys: &Keymap, next_tone: bool, try_again: bool) -> Vec<String> {
    let about = About { one: One::Fix, again: false };
    [(next_tone, Does::NextTone), (try_again, Does::TryAgain)].into_iter().filter(|(on, _)| *on).filter_map(|(_, a)| keys.heard(a, about)).collect()
}

#[cfg(test)]
mod tests {
    use super::{LINE, LINE_GAP, body_height, body_swap_key};
    use crate::model::{Answer, One, Phase, Verdict};
    use crate::panel_keys::Keymap;

    /// The space bar with no fix picked, and a number past the last tone, are somebody writing: nothing in
    /// the panel would come of them, and a letter right after waits (`panel_keys::Typing`).
    #[test]
    fn a_key_that_would_do_nothing_is_somebody_writing() {
        use crate::panel_keys::{Action, Typing, named};
        let k = |name: &str| named(name).unwrap();
        let mut p = crate::opening::panel_state();
        assert_eq!((p.picked, super::does(&p, k("space"))), (None, None));
        let mut typing = Typing::default();
        for (key, at) in [("space", 5.0), ("r", 5.3)] {
            let does = super::does(&p, k(key)).map(|(a, _)| a);
            assert!(!typing.lets(Some(k(key)), does, false, at, Some(1.0)), "{key}");
        }
        p.picked = Some(0);
        assert_eq!(super::does(&p, k("space")), Some((Action::UndoFix, None)));
        p.tones.truncate(3);
        assert_eq!(super::does(&p, k("3")), Some((Action::JumpToTone, Some(2))));
        assert_eq!(super::does(&p, k("4")), None);
    }

    /// How to stop an answer never costs the waking note its words: a narrow panel says only those.
    #[test]
    fn how_to_stop_gives_way_to_the_waking_note() {
        let at = |w| {
            super::set_width(w);
            super::beside_working(133.0)
        };
        let (stop, note) = at(super::WIDTH);
        assert!(stop.is_some_and(|stop| stop + note + 12.0 <= super::WIDTH - 32.0 - 133.0 - 24.0));
        assert_eq!(at(440.0), (None, 251.0));
        assert_eq!(at(super::MIN_WIDTH).0, None);
        super::set_width(super::WIDTH);
    }

    /// Settings › Show what changed off: nothing is marked, so there's no fix to point ↓ at.
    #[test]
    fn no_hint_to_pick_a_fix_when_none_is_marked() {
        let p = crate::opening::panel_state();
        let picks = |p: &crate::model::Panel| matches!(super::foot(p).note, crate::model::Note::Keys { fixes: true, .. });
        assert!(picks(&p) && super::step_fix(&p, true) == Some(Some(0)));
        crate::app::set_for_tests(|s| s.show_changes = false);
        assert!(!picks(&p) && super::step_fix(&p, true).is_none());
        assert!(super::note_words(&p.keys, &super::foot(&p).note, None, One::Fix).contains("Tab"), "the other keys keep their hints");
        crate::app::set_for_tests(|s| s.show_changes = true);
    }

    /// "Big rewrite, read it before replacing" filled the row, so nothing on it said how to ask for
    /// another go. Then the hint took the app's name away on Windows, where Replace says Enter (25
    /// points more) and the hint Ctrl (18), though there was room for "Slack" and "Notepad".
    #[test]
    fn a_big_rewrite_says_how_to_try_again_and_where_it_goes() {
        use super::{BESIDE_BADGE_GAP, LEAST_BESIDE_BADGE};
        for (button, ctrl) in [(134.5, 0.0), (134.5 + 25.0, 18.0)] {
            let row = super::text_w() - button - BESIDE_BADGE_GAP * 2.0;
            for app in ["", "Slack", "Notepad", "Google Chrome", "T3 Code (Nightly) Preview Edition"] {
                let tape = if app.is_empty() { 0.0 } else { super::tape_sizes(app, true).0 };
                // The other platform's wider key, taken off the room, since the keys here are this one's.
                let ctrl = if crate::keys::is_mac() { ctrl } else { 0.0 };
                let room = row - super::badge_w("Big rewrite, read it first") - ctrl;
                let hints = super::badge_hints(&Keymap::default(), true, tape, true, room);
                assert!(hints.iter().any(|(_, l)| matches!(*l, "Try again" | "Retry")), "“{app}”, {button}: {hints:?}");
                let left = room - super::hints_w(&hints) - BESIDE_BADGE_GAP;
                assert!(app.is_empty() || left >= tape.min(LEAST_BESIDE_BADGE), "“{app}”, {button}: only {left} for its name");
                assert!(!matches!(app, "Slack" | "Notepad") || left >= tape, "“{app}” is whole, {button}: {left}");
                // A list left out: the way out is the same key, and the app's name still says where it goes.
                let room = row - super::badge_w(super::LIST_MISSING) - ctrl;
                let hints = super::badge_hints(&Keymap::default(), true, tape, true, room);
                assert!(hints.iter().any(|(_, l)| matches!(*l, "Try again" | "Retry")), "a list, “{app}”, {button}: {hints:?}");
                let left = room - super::hints_w(&hints) - BESIDE_BADGE_GAP;
                assert!(app.is_empty() || left >= tape.min(LEAST_BESIDE_BADGE), "a list, “{app}”, {button}: only {left} for its name");
                // A translated answer keeps the app's name whole: its words are longer, and there's a key only in room to spare.
                let room = row - super::badge_w("Translated, check it reads right") - ctrl;
                let hints = super::badge_hints(&Keymap::default(), true, tape, false, room);
                assert!(hints.is_empty() || app.is_empty() || room - super::hints_w(&hints) - BESIDE_BADGE_GAP >= tape, "“{app}” was cut for a key");
            }
        }
        assert!(super::badge_hints(&Keymap::default(), true, 80.0, true, 40.0).is_empty(), "no room: no keys, never a cut warning");
        assert_eq!(super::badge_hints(&Keymap::default(), false, 0.0, true, 400.0).len(), 1, "one tone: no key to the next");
    }

    /// "T3 Co…tly)" said neither which app it was nor that its name was cut.
    #[test]
    fn a_long_app_name_is_cut_at_its_end() {
        let ts = crate::parts::martian(10.5, 430);
        // `n` letters' room.
        let cut = |s: &str, n: usize| super::cut_name(s, ts, crate::parts::measured_w(ts, &"n".repeat(n)));
        for (name, n, is) in [
            ("Slack", 8, "Slack"),
            ("T3 Code (Nightly)", 8, "T3 Code…"),
            ("T3 Code (Nightly)", 10, "T3 Code…"),
            ("T3 Code (Nightly)", 11, "T3 Code…"),
            ("T3 Code (Nightly)", 13, "T3 Code (Nig…"),
            ("T3 Code (Nightly)", 6, "T3 Co…"),
            ("Microsoft Outlook", 8, "Microso…"),
            ("Microsoft Outlook", 12, "Microsoft…"),
            ("Microsoft Outlook", 14, "Microsoft Out…"),
            ("Visual Studio Code - Insiders", 15, "Visual Studio…"),
            ("Visual Studio Code - Insiders", 21, "Visual Studio Code…"),
            ("Affinity Go Pro", 12, "Affinity Go…"),
            ("Adobe XD: Beta", 10, "Adobe XD…"),
            ("Benachrichtigungen", 8, "Benachr…"),
        ] {
            assert_eq!(cut(name, n), is, "{name}, room for {n}");
        }
        // Joined letters go whole or stay whole.
        assert!(cut("👩🏽‍💻👩🏽‍💻👩🏽‍💻👩🏽‍💻👩🏽‍💻 Terminal", 8).trim_end_matches('…').chars().count() % 4 == 0);
    }

    /// Settings › Choose what to fix, off: the marks stay, and nothing offers to undo one.
    #[test]
    fn undoing_one_by_one_can_be_turned_off() {
        let mut p = crate::opening::panel_state();
        let offers = |p: &crate::model::Panel| matches!(super::foot(p).note, crate::model::Note::Keys { fixes: true, .. });
        let marked = |p: &crate::model::Panel| super::runs(p).iter().any(|(_, ink)| matches!(ink, super::Ink::Struck(_)));
        crate::app::set_for_tests(|s| s.undo_one = false);
        assert!(marked(&p), "what changed still shows");
        assert!(!offers(&p));
        assert_eq!(super::step_fix(&p, true), None, "↓ scrolls a long answer, as it does with nothing marked");
        assert!(super::note_words(&p.keys, &super::foot(&p).note, None, One::Fix).contains("Tab"), "the other keys keep their hints");
        // Turned off with one undone: it stays undone, with a way to have it back.
        crate::app::set_for_tests(|s| s.undo_one = true);
        p.toggle(0);
        let shown = p.text().unwrap().into_owned();
        crate::app::set_for_tests(|s| s.undo_one = false);
        assert_eq!(p.text().unwrap(), shown);
        assert!(offers(&p) && super::step_fix(&p, true) == Some(Some(0)));
        crate::app::set_for_tests(|s| s.undo_one = true);
    }

    /// Found by a review: ↓ pressed before a new answer was drawn went by where the last one had
    /// been scrolled to, and picked a fix nobody could see.
    #[test]
    fn a_new_answer_is_gone_through_from_its_top() {
        let mut p = crate::opening::panel_state();
        p.original = (0..60).map(|i| format!("line {i} has teh typo in it")).collect::<Vec<_>>().join("\n");
        p.phase = Phase::Done(Answer::fix(&p.original, &p.original.replace("teh", "the"), None, false));
        super::set_max_body(300.0);
        super::SCROLL.with(|s| {
            let mut s = s.borrow_mut();
            s.key = body_swap_key(&p, p.selected);
            s.handle.set_offset(gpui::point(crate::parts::z(0.0), crate::parts::z(-400.0)));
        });
        let here = super::step_fix(&p, true).flatten().unwrap();
        assert!(here > 5, "the answer being read is gone on from where it is: {here}");
        super::SCROLL.with(|s| s.borrow_mut().key = "another answer".into());
        assert_eq!(super::step_fix(&p, true), Some(Some(0)));
        super::SCROLL.with(|s| s.borrow_mut().key = body_swap_key(&p, p.selected));
        super::scroll_from_the_top();
        assert_eq!(super::step_fix(&p, true), Some(Some(0)), "opened again on the same text");
        super::set_max_body(f32::INFINITY);
    }

    /// Found by the person who asked for undoing: "the text starts getting hidden on the right side".
    /// A line that fills its room lost its last letters, and the pink slid off its words, while the
    /// panel unrolled: the letters go up and down in half points, and nothing else did.
    #[test]
    fn words_stay_on_the_paper_at_every_size_it_unrolls_through() {
        use crate::parts::{caption, subtitle, with_zoom, with_zoom_for, zoom, zoom_for};
        for paper in [super::MIN_WIDTH, 420.0, super::WIDTH] {
            super::set_width(paper);
            for k in (50..=270).map(|n| n as f32 / 256.0) {
                with_zoom(k, || {
                    let line = super::words_w() * zoom_for(subtitle(), super::words_room());
                    let edge = (paper - super::SIDE) * zoom();
                    assert!(line <= edge, "{paper} wide at {k}: a full line is {line}, the paper's edge {edge}");
                    with_zoom_for(subtitle(), super::words_room(), || {
                        let drawn = crate::parts::drawn_size(super::SUB);
                        assert!((drawn - super::SUB * zoom()).abs() < 0.01, "at {k} the letters are {drawn}, laid out for {}", super::SUB * zoom());
                        assert!(zoom_for(caption(), 1.0) <= zoom() + 1e-4, "what they wrote is cut at {k}");
                    });
                });
            }
        }
        super::set_width(super::WIDTH);
        assert_eq!(zoom_for(subtitle(), super::words_room()), 1.0, "at rest nothing is off its size");
    }

    /// An Arabic name that wrapped in an English sentence: its last word stood at the far end of the
    /// next line, after the English. Every line reads the way its paragraph does.
    #[test]
    #[cfg(target_os = "macos")]
    fn a_wrapped_line_reads_the_way_its_paragraph_does() {
        use super::{Ink, LRM, RLM};
        let name = "\u{646}\u{648}\u{631} \u{627}\u{644}\u{647}\u{62f}\u{649}";
        let leads = |runs: &[(&str, Ink)], w: f32| -> Vec<&'static str> {
            super::cached_wrap(runs, w, crate::parts::subtitle()).lines.iter()
                .map(|l| if l.text.starts_with(LRM) { LRM } else if l.text.starts_with(RLM) { RLM } else { "" }).collect()
        };
        let english = format!("hello {name} {name} said it is broken");
        // The words of the name start lines of their own on narrow paper.
        for runs in [vec![(english.as_str(), Ink::Plain)], vec![("oh ", Ink::Struck(0)), (english.as_str(), Ink::Added(0))]] {
            let got = leads(&runs, 90.0);
            assert!(got.contains(&LRM) && !got.contains(&RLM), "{got:?}");
        }
        // An Arabic message with an English word at the start of a line; and a paragraph each.
        let arabic = format!("{name} Iris {name} Iris {name}");
        assert!(!leads(&[(&arabic, Ink::Plain)], 90.0).contains(&LRM));
        assert_eq!(leads(&[(&format!("{name}\n{name} ok\nok {name}"), Ink::Plain)], 600.0), ["", "", ""], "each starts its own");
        assert_eq!(leads(&[("only English here, over a few lines", Ink::Plain)], 90.0).concat(), "");
        // The mark is no letter: what's marked is still the same words.
        let line = |w: f32| super::cached_wrap(&[("hello there ", Ink::Plain), (name, Ink::Added(0))], w, crate::parts::subtitle());
        let wrapped = line(110.0);
        let last = wrapped.lines.last().unwrap();
        assert_eq!(&last.text[last.marks[0].bytes.clone()], name, "{:?}", last.text);
    }

    /// "I've  I have": the struck words brought their space, and got another.
    #[test]
    fn one_space_between_struck_words_and_the_new_ones() {
        let mut p = crate::opening::panel_state();
        for (from, to) in [("the card. I've removed it", "the card. I have removed it"), ("i agree", "I agree"), ("ok, he dont have it", "ok. He does not have it"), ("its look fine", "it looks fine")] {
            p.original = from.into();
            for a in [Answer::fix(from, to, None, false), Answer::tone(from, to, false)] {
                p.phase = Phase::Done(a);
                let shown: String = super::runs(&p).iter().map(|(s, _)| *s).collect();
                assert!(!shown.contains("  "), "{shown:?}");
            }
        }
    }

    /// Crossed out is what isn't pasted, whichever of the two words that is: people read that without
    /// being told, where a mark under a word put back had to be learned.
    #[test]
    fn a_fix_turned_off_crosses_out_iriss_word() {
        use super::Ink;
        let read = |from: &str, to: &str, off: bool| {
            let mut p = crate::opening::panel_state();
            p.original = from.into();
            p.phase = Phase::Done(Answer::tone(from, to, false));
            if off { assert_eq!(p.toggle(0), Some(true), "{from:?}"); }
            let runs = super::runs(&p);
            let words = |of: fn(&Ink) -> bool| runs.iter().filter(|(_, ink)| of(ink)).map(|(s, _)| s.trim()).collect::<String>();
            (runs.iter().map(|(s, _)| *s).collect::<String>(), words(|i| matches!(i, Ink::Struck(_))), words(|i| matches!(i, Ink::Refused(_))))
        };
        let of = |all: &str, theirs: &str, iriss: &str| (all.to_string(), theirs.to_string(), iriss.to_string());
        // Nothing moves: the same letters in the same places, and the line goes from one to the other.
        assert_eq!(read("the colour is", "the color is", false), of("the colour color is", "colour", ""));
        assert_eq!(read("the colour is", "the color is", true), of("the colour color is", "", "color"));
        // Words Iris only put in stay to see, crossed out; ones it only took out are words like any other.
        assert_eq!(read("files and tests", "files and the tests", true).2, "the");
        assert_eq!(read("well yes", "well, yes", true), of("well, yes", "", ","));
        assert_eq!(read("it is very late", "it is late", true), of("it is very late", "", ""));
        // A space too: nothing showed that putting one in had been undone.
        let undone = |from: &str, to: &str| {
            let mut p = crate::opening::panel_state();
            p.original = from.into();
            p.phase = Phase::Done(Answer::tone(from, to, false));
            p.toggle(0);
            super::runs(&p).into_iter().filter(|(_, ink)| matches!(ink, Ink::Refused(_))).map(|(s, _)| s.to_string()).collect::<Vec<_>>()
        };
        assert_eq!(undone("Hi Sam ,thanks", "Hi Sam, thanks"), [" "]);
        assert_eq!(undone("the  file", "the file"), [" "]);
    }

    /// Found by the person who asked for undoing: "can't see". The hint waited for room that was only
    /// there beside the shortest names, and VoiceOver was told of it whether it was drawn or not.
    #[test]
    fn the_key_to_undo_one_is_told_beside_any_app() {
        let replace = crate::controls::button(&crate::controls::Button::primary("Replace").reserve("Checking…").key_chip(&crate::keys::key("↵")), 2.0, crate::interact::act(|_, _| {})).1;
        let tape = |name: &str| super::tape_sizes(name, true);
        let says = |app: (f32, f32), panel: f32| -> Vec<&'static str> {
            super::key_hints(&Keymap::default(), true, true, Some(false), app, panel - 32.0 - replace - 20.0).into_iter().map(|(_, label)| label).collect()
        };
        for name in ["Mail", "Slack", "TextEdit", "Messages", "Google Chrome", "T3 Code (Nightly)", "Microsoft Outlook", "Visual Studio Code", "T3 Code (Nightly) Preview Edition"] {
            let here = says(tape(name), super::WIDTH);
            assert_eq!(here.len(), 3, "all three keys beside {name}: {here:?}");
            // Smaller, ↓ stays; and the name isn't dropped for the longer of two ways to say it.
            for panel in [super::MIN_WIDTH, 420.0, 480.0, 540.0] {
                assert!(says(tape(name), panel).last().is_some_and(|l| l.starts_with("Undo")), "beside {name}, {panel} wide");
            }
        }
        assert_eq!(says(tape("Slack"), super::WIDTH)[0], if crate::keys::is_mac() { "Next tone" } else { "Tone" }, "in full where there's room");
        if crate::keys::is_mac() {
            assert_eq!(says(tape("Slack"), 420.0), ["Tone", "Undo"]);
            // More of its name is worth more than one more word about the key.
            assert_eq!(says(tape("Microsoft Outlook"), 420.0), ["Tone", "Undo"]);
        }
        // Nothing to undo: the others keep their words, as they always had.
        let rest: Vec<_> = super::key_hints(&Keymap::default(), true, true, None, (400.0, 65.0), 260.0).into_iter().map(|(_, label)| label).collect();
        assert_eq!(rest, ["Next tone", "Try again"]);
    }

    /// The bent arrow is for blank lines taken out, by Fix or a tone: without it ↓ would stop where
    /// there's nothing to see. A space put back beside a comma has none.
    #[test]
    fn only_lines_taken_out_have_their_sign() {
        use super::Ink;
        let mut p = crate::opening::panel_state();
        let signs = |p: &crate::model::Panel| super::runs(p).iter().filter(|(_, ink)| matches!(ink, Ink::Lines { .. })).count();
        let (from, to) = ("hey Sam,\n\n\n\nsee you", "hey Sam,\n\nsee you");
        p.original = from.into();
        p.phase = Phase::Done(Answer::fix(from, to, None, false));
        assert_eq!(signs(&p), 1);
        p.phase = Phase::Done(Answer::tone(from, to, false));
        assert_eq!((signs(&p), p.changes().len()), (1, 1));
        p.original = "i said ,hello".into();
        p.phase = Phase::Done(Answer::fix(&p.original, "I said, hello", None, false));
        p.toggle(1);
        assert_eq!((signs(&p), p.text().unwrap().into_owned()), (0, "I said ,hello".to_string()));
        // The comma between the two ends of it is there to point at, with Iris's space crossed out after
        // it: "I said , hello" has them nine columns in.
        let pieces = |p: &crate::model::Panel| -> Vec<(usize, usize, i32, i32)> {
            let wrapped = super::cached_wrap(&super::runs(p), super::words_w(), crate::parts::subtitle());
            let column = |x: f32| (x / (super::SUB * super::MONO_ADVANCE)).round() as i32;
            super::mark_pieces(&wrapped, 0..wrapped.lines.len(), super::words_w()).iter().map(|m| (m.index, m.parts, column(m.x), column(m.w))).collect()
        };
        assert_eq!(pieces(&p)[1..], [(1, 1, 9, 2)], "{:?}", super::runs(&p));
    }

    #[test]
    fn every_reason_fits_beside_what_space_does() {
        // What's left of the full panel's bottom row by Replace, as `footer` works it out.
        let replace = crate::controls::button(&crate::controls::Button::primary("Replace").reserve("Checking…").key_chip("↵"), 2.0, crate::interact::act(|_, _| {})).1;
        let room = super::text_w() - replace - 20.0 - super::key_hint_w(&crate::keys::key("space"), "Undo this fix") - 14.0;
        for why in crate::reasons::written_out() {
            let w = super::brush_w(why, super::WHY);
            assert!(w <= room, "{why}: {w} points, and there's room for {room}");
        }
    }

    #[test]
    fn body_height_matches_line_count_and_phases() {
        let mut p = crate::opening::panel_state();
        // Short 1-line unchanged answer (no struck words) -> exact 1 line height.
        p.phase = Phase::Done(Answer::fix(&p.original, "PR looks good — one change needed.", Some(Verdict::Unchanged), false));
        assert!((body_height(&p) - LINE).abs() < 1e-3);

        // Diff against a longer original adds struck words, growing past 1 line as `content` renders.
        p.phase = Phase::Done(Answer::tone(&p.original, "PR looks good — one change needed.", false));
        assert!(body_height(&p) >= 2.0 * LINE + LINE_GAP - 1e-3);

        // Long 3+ line answer -> multiple lines with gaps.
        let three = "Hi, I've reviewed the PR and it looks great overall. There is just one thing that needs to be updated before we merge this change into main today.";
        p.phase = Phase::Done(Answer::tone(&p.original, three, false));
        let h3 = body_height(&p);
        assert!(h3 >= 3.0 * LINE + 2.0 * LINE_GAP - 1e-3, "expected 3+ line height, got {h3}");

        // Streaming: the draft's height until the answer runs past it, then the answer's.
        let short = crate::model::Panel { original: "can u send teh invoice for order 4471 before friday".into(), ..p.clone() };
        let mut s = short.clone();
        s.phase = Phase::Generating("Could you".into());
        assert!((body_height(&s) - LINE).abs() < 1e-3, "a short stream keeps the draft's one line");
        s.phase = Phase::Generating(three.into());
        assert!(body_height(&s) >= 3.0 * LINE + 2.0 * LINE_GAP - 1e-3, "a stream past the draft grows the paper");

        // A long answer grows the paper to about half the screen, then scrolls inside it.
        let long = "the two combi boilers left our warehouse this morning and i have checked the tracking. ".repeat(20);
        s.phase = Phase::Generating(long.clone());
        assert!(body_height(&s) > 8.0 * (LINE + LINE_GAP), "unlimited until a live panel says");
        let room = super::max_body(1080.0);
        assert!(room <= 540.0 - super::CHROME && room > 540.0 - super::CHROME - (LINE + LINE_GAP));
        // Ending halfway through a line on any screen, so the cut line says there's more.
        for screen in [700.0, 900.0, 1000.0, 1080.0, 1117.0, 1440.0] {
            let r = super::max_body(screen);
            assert!(((r - LINE / 2.0) / (LINE + LINE_GAP)).fract().abs() < 1e-3, "{screen}: {r}");
        }
        assert!(super::max_body(400.0) >= 7.0 * (LINE + LINE_GAP), "never less than seven lines");
        assert!((super::max_body(2160.0) - super::max_body(1440.0)).abs() < 1e-3, "tall 4K/portrait screens clamp at MAX_PAPER_HEIGHT");
        super::set_max_body(room);
        assert!((body_height(&s) - room).abs() < 1e-3);
        s.phase = Phase::Done(Answer::tone(&s.original, &long, false));
        assert!((body_height(&s) - room).abs() < 1e-3);
        assert!(super::paper_guess(&long, 1080.0) <= 540.0 + 1e-3);
        super::set_max_body(f32::INFINITY);

        // Preparing is as tall as its draft: the wait is told in the footer.
        p.phase = Phase::Failed(crate::model::Failure { note: "oops".into(), can_retry: true, report: false });
        let h_draft = body_height(&p);
        p.phase = Phase::Preparing;
        assert!((body_height(&p) - h_draft).abs() < 1e-3);

        // Translated Done adds the "You wrote:" caption below the plain answer.
        p.phase = Phase::Done(Answer::fix(&p.original, "Looks good.", Some(Verdict::Unchanged), false));
        let h_plain = body_height(&p);
        p.phase = Phase::Done(Answer::fix(&p.original, "Looks good.", Some(Verdict::Minor), true));
        assert!(body_height(&p) > h_plain + 20.0);
    }

    /// What's shown is what's pasted, whichever fixes are off: the runs without the struck words
    /// (and the space set beside them) are `Panel::text`, on made-up drafts and edits.
    #[test]
    fn the_paper_reads_as_what_replace_pastes() {
        use super::Ink;
        let vocab = ["i", "I", "teh", "the", "recieve", "receive", "its", "it", "look", "looks", "Abhijyan", "Abhijeet", "fine", "fine,",
                     "👩🏽‍💻", "नमस्ते", "東京", "東京に", "it’s", ",", ".", "", "\n", "\r\n", "\n\n\n"];
        let mut rng = fastrand::Rng::with_seed(0x51C1_F1E5);
        let mut tried = 0;
        for _ in 0..600 {
            let draft: Vec<&str> = (0..rng.usize(1..14)).map(|_| vocab[rng.usize(0..vocab.len())]).collect();
            let mut fixed = draft.clone();
            for _ in 0..rng.usize(1..6) {
                let i = rng.usize(0..fixed.len().max(1));
                match rng.usize(0..3) {
                    0 if fixed.len() > 1 => { fixed.remove(i.min(fixed.len() - 1)); }
                    1 => fixed.insert(i, vocab[rng.usize(0..vocab.len())]),
                    _ => fixed[i] = vocab[rng.usize(0..vocab.len())],
                }
            }
            let (from, to) = (draft.join(" "), fixed.join(" "));
            let mut p = crate::opening::panel_state();
            p.original = from.clone();
            // A tone's answer is gone through the same way.
            p.phase = Phase::Done(if rng.bool() { Answer::fix(&from, &to, Some(Verdict::Minor), false) } else { Answer::tone(&from, &to, false) });
            let n = p.changes().len();
            let shown = |p: &crate::model::Panel| -> String {
                super::runs(p).iter().filter(|(_, ink)| !matches!(ink, Ink::Struck(_) | Ink::Refused(_) | Ink::Between(_) | Ink::Lines { .. })).map(|(s, _)| *s).collect()
            };
            // A line break in what's crossed out would part the lines, and it isn't pasted.
            let parted = |p: &crate::model::Panel| super::runs(p).iter().any(|(s, ink)| matches!(ink, Ink::Struck(_) | Ink::Refused(_)) && s.contains(['\n', '\r']));
            assert_eq!(shown(&p), to, "{from:?} → {to:?}");
            assert!(!parted(&p), "{from:?} → {to:?}");
            for _ in 0..4 {
                if n == 0 { break; }
                p.toggle(rng.usize(0..n));
                assert_eq!(shown(&p), p.text().unwrap(), "{from:?} → {to:?}, off {:?}", p.skipped);
                assert!(!parted(&p), "{from:?} → {to:?}, off {:?}", p.skipped);
                tried += 1;
            }
            // All of them off is the draft, whatever order they went in, and every one has a mark.
            for i in 0..n {
                if !p.skips(&p.changes())[i] { p.toggle(i); }
            }
            if n > 0 {
                assert_eq!(p.text().unwrap(), from);
                assert_eq!(shown(&p), from);
            }
            let wrapped = super::cached_wrap(&super::runs(&p), super::words_w(), crate::parts::subtitle());
            let pieces = super::mark_pieces(&wrapped, 0..wrapped.lines.len(), super::words_w());
            let firsts: Vec<usize> = pieces.iter().filter(|m| m.part == 0).map(|m| m.index).collect();
            assert_eq!(firsts, (0..n).collect::<Vec<_>>(), "a tick box each, in reading order: {from:?} → {to:?}");
            for i in 0..n {
                let parts: Vec<(usize, usize)> = pieces.iter().filter(|m| m.index == i).map(|m| (m.part, m.parts)).collect();
                assert_eq!(parts, (0..parts.len()).map(|k| (k, parts.len())).collect::<Vec<_>>(), "{from:?} → {to:?}");
                let c = &p.changes()[i];
                assert!(c.moved.is_empty() || parts.len() >= c.segs.len(), "a mark for each end of a move: {from:?} → {to:?}");
            }
        }
        assert!(tried > 1000, "{tried}");
    }

    /// Hindi's vowel signs have no width of their own: "मै" ends where the space starts.
    #[test]
    fn a_mark_ends_with_its_last_letter() {
        // म at 0, ै with no width at 8, the space at 8, क at 16; the word is bytes 0 to 6.
        let glyphs = vec![(0.0, 0), (8.0, 3), (8.0, 6), (16.0, 7)];
        assert_eq!(super::glyph_spans(glyphs.clone(), &[(0, 6)], 24.0, 588.0), vec![(0.0, 8.0)]);
        assert_eq!(super::glyph_spans(glyphs, &[(7, 10)], 24.0, 588.0), vec![(16.0, 24.0)]);
        // A letter and its accent share a place, and both are the word's.
        assert_eq!(super::glyph_spans(vec![(0.0, 0), (0.0, 1), (8.0, 3)], &[(0, 3)], 16.0, 588.0), vec![(0.0, 8.0)]);
        // Right to left, the first letters stand last.
        assert_eq!(super::glyph_spans(vec![(16.0, 0), (8.0, 2), (0.0, 3)], &[(0, 2)], 24.0, 588.0), vec![(16.0, 24.0)]);
    }

    /// "محمد بكرة" with its second word turned into "tomorrow": the first stands between the two, and
    /// isn't part of the change. Where the Mac puts each: the old word, the name, the new word.
    #[test]
    fn somebody_elses_word_inside_a_change_is_not_its_to_press() {
        let adv = super::SUB * super::MONO_ADVANCE;
        assert_eq!(super::a_space_apart(vec![(0.0, 32.0), (82.0, 152.0)]), vec![(0.0, 32.0), (82.0, 70.0)]);
        // Its own words, a space apart, are one place.
        assert_eq!(super::a_space_apart(vec![(0.0, 32.0), (32.0 + adv, 60.0), (90.0, 99.0)]), vec![(0.0, 60.0), (90.0, 9.0)]);
        assert_eq!(super::a_space_apart(vec![]), vec![]);
        // Without Arabic or Hebrew a mark is one place, its inner spaces with it.
        let line = "give to Sam  now";
        assert_eq!(super::spans_of(line, &(5..16), 588.0), vec![super::span_of(line, &(5..16), 588.0)]);
        assert_eq!(super::spans_of("שלום  ", &(8..10), 588.0).len(), 1, "a stretch of only spaces");
    }

    /// "محمد بكرة" with only the second word crossed out: the name beside it was faded with it.
    #[test]
    fn only_the_crossed_out_word_is_worn() {
        use super::Wear::{Letters, No, Picture};
        let cut = |struck: &[(f32, f32)]| super::stretches(struck.iter().map(|&(x, w)| (x, w, Letters)).collect(), 100.0);
        assert_eq!(cut(&[(0.0, 20.0)]), [(0.0, 20.0, Letters), (20.0, 80.0, No)]);
        // In any order, and the whole line is there once.
        assert_eq!(cut(&[(60.0, 40.0), (10.0, 20.0)]), [(0.0, 10.0, No), (10.0, 20.0, Letters), (30.0, 30.0, No), (60.0, 40.0, Letters)]);
        assert_eq!(cut(&[]), [(0.0, 100.0, No)]);
        // A space hanging off the left of a Hebrew line faded the letter beside it.
        assert_eq!(cut(&[(-8.8, 8.8)]), [(0.0, 100.0, No)]);
        assert_eq!(cut(&[(-8.0, 18.0)]), [(0.0, 10.0, Letters), (10.0, 90.0, No)]);
        // An emoji has colours of its own, so it's cut apart from the letters beside it.
        let line = "go 🚀🚀 see 👩🏽‍💻";
        let at = |s: &str| line.find(s).unwrap();
        let cut = super::by_wear(line, &(3..line.len()), &[3, 7, at("👩")]);
        assert_eq!(cut, [(3..11, Picture), (11..at("👩"), Letters), (at("👩")..line.len(), Picture)]);
    }

    /// Words that wrap can leave the space before them on the line above: it was crossed out on its
    /// own there, a stray stroke after the last word, or a pink blank.
    #[test]
    fn a_space_left_hanging_has_no_mark() {
        let (from, to) = (format!("{}ends", "word ".repeat(12)), format!("{}ends with a few more words after it", "word ".repeat(12)));
        let mut p = crate::opening::panel_state();
        p.original = from.clone();
        p.phase = Phase::Done(Answer::tone(&from, &to, false));
        for off in [false, true] {
            if off { p.toggle(0); }
            let wrapped = super::cached_wrap(&super::runs(&p), 580.0, crate::parts::subtitle());
            assert_eq!(wrapped.lines.len(), 2);
            let above = &wrapped.lines[0];
            assert!(above.text.ends_with("ends ") && above.struck.is_empty() && above.marker_spans(580.0).is_empty() && above.marks.is_empty(), "{:?}", above.text);
            assert_eq!(wrapped.lines[1].marks.len(), 1);
        }
    }

    /// The box round the picked fix ran through the letter beside a comma.
    #[test]
    fn the_box_knows_where_letters_stand_against_it() {
        let against = |line: &str, mark: &str| { let at = line.find(mark).unwrap(); super::letters_against(line, &super::inked(line, &(at..at + mark.len()))) };
        assert_eq!(against("well, yes", ","), (true, false));
        assert_eq!(against("Hi Sam ,thanks", " ,"), (false, true));
        assert_eq!(against("Hi Sam , thanks", ", "), (false, false), "the space it brings is room enough");
        assert_eq!(against("the end", "end"), (false, false));
        assert_eq!(against("王秀英你好", "你"), (true, true));
        // The first letter of a Hebrew word is at its right.
        assert_eq!(against("שלום, דנה", ","), (false, true));
    }

    /// "Hi Sam ,thanks" put back leaves Iris's space crossed out after the comma. The box stopped at the
    /// comma, in the middle of the line through that space.
    #[test]
    fn the_box_goes_round_a_crossed_out_space() {
        let adv = super::SUB * super::MONO_ADVANCE;
        let (from, to) = ("Hi Sam ,thanks for it", "Hi Sam, thanks for it");
        let mut p = crate::opening::panel_state();
        p.original = from.into();
        p.phase = Phase::Done(Answer::tone(from, to, false));
        p.toggle(0);
        let line = &super::cached_wrap(&super::runs(&p), 588.0, crate::parts::subtitle()).lines[0];
        assert_eq!(line.text, "Hi Sam , thanks for it");
        let boxes = line.fix_spans(588.0);
        assert_eq!(boxes.len(), 1);
        let place = boxes[0][0];
        assert!((place.x - 7.0 * adv).abs() < 0.01 && (place.w - 2.0 * adv).abs() < 0.01 && place.tight == (false, true), "{place:?}");
    }

    /// The count left the paper, never what VoiceOver says.
    #[test]
    fn how_many_are_left_is_read_aloud() {
        use crate::model::Note;
        assert_eq!([0, 999, 1000, 12345, 1234567].map(super::grouped), ["0", "999", "1,000", "12,345", "1,234,567"]);
        let left = |on, of, one| super::left_words(Some((on, of)), one).unwrap();
        assert_eq!(left(1283, 1284, One::Fix), "1,283 of 1,284 fixes");
        assert_eq!(left(3, 4, One::Change), "3 of 4 changes");
        assert_eq!(left(0, 1, One::Fix), "just as you wrote it");
        let keys = Note::Keys { next_tone: true, try_again: false, fixes: true };
        assert_eq!(super::note_words(&Keymap::default(), &keys, Some((3, 4)), One::Fix), "3 of 4 fixes, Tab for the next tone, Down arrow to undo one fix");
        assert_eq!(super::note_words(&Keymap::default(), &keys, Some((0, 4)), One::Change), "just as you wrote it, Tab for the next tone, Down arrow to redo one change");
        let on = Note::Picked { off: true, why: Some("spelling".into()) };
        assert_eq!(super::note_words(&Keymap::default(), &on, Some((3, 4)), One::Fix), "3 of 4 fixes, spelling, Space to redo this fix");
    }

    /// ↓ goes from fix to fix, and scrolls when the next one is out of sight.
    #[test]
    fn down_and_up_go_through_the_fixes_in_view() {
        let pitch = LINE + LINE_GAP;
        let tops = [0.0, 0.0, 2.0 * pitch, 9.0 * pitch];
        let short = |picked, down| super::step_among(&tops, picked, down, 0.0, f32::INFINITY);
        assert_eq!(short(None, true), Some(Some(0)));
        assert_eq!(short(Some(0), true), Some(Some(1)));
        assert_eq!(short(Some(3), true), Some(Some(3)), "the last one stays");
        assert_eq!(short(Some(0), false), Some(None), "off the first");
        assert_eq!(short(None, false), None);
        // Five lines in view: the last fix is below, so ↓ scrolls until it comes in.
        let long = |picked, down, y: f32| super::step_among(&tops, picked, down, y, y + 5.0 * pitch);
        assert_eq!(long(Some(1), true, 0.0), Some(Some(2)));
        assert_eq!(long(Some(2), true, 0.0), None);
        assert_eq!(long(Some(2), true, 5.0 * pitch), Some(Some(3)), "scrolled past it: the next in view");
        assert_eq!(long(None, true, 3.0 * pitch), None);
        assert_eq!(long(Some(3), false, 5.0 * pitch), None, "up scrolls back to the one before");
    }

    #[test]
    fn body_swap_key_is_stable_across_streamed_tokens() {
        let mut p = crate::opening::panel_state();
        p.selected = 1;
        p.phase = Phase::Generating(String::new());
        let k0 = body_swap_key(&p, 1);
        p.phase = Phase::Generating("Hi, I've reviewed".into());
        let k1 = body_swap_key(&p, 1);
        assert_eq!(k0, k1, "streaming tokens in the same tone must not trigger body cross-fade");

        // Switching tone or finishing to Done changes the key.
        assert_ne!(k1, body_swap_key(&p, 2));
        // Leaving Preparing into Generating("") keeps the same key so the draft never jiggles.
        p.phase = Phase::Preparing;
        assert_eq!(body_swap_key(&p, 1), k0);
        p.phase = Phase::Done(Answer::tone(&p.original, "Hi, I've reviewed the PR.", false));
        assert_ne!(k1, body_swap_key(&p, 1));

        // Turning a fix off is the same answer: no cross-fade, and a long one keeps its place.
        let mut p = crate::model::states()[1].panel.clone();
        let k = body_swap_key(&p, 0);
        p.toggle(1);
        assert_eq!(k, body_swap_key(&p, 0));
    }

    #[test]
    fn preparing_footer_precedence_and_voiceover() {
        let mut p = crate::opening::panel_state();
        p.phase = Phase::Preparing;
        assert_eq!(p.footer().note, crate::model::Note::Waking);
        assert_eq!(super::spoken(&p), p.original);
        assert_eq!(super::note_words(&Keymap::default(), &crate::model::Note::Waking, None, One::Fix), crate::loading_note::voiceover(false));

        // Copied and Retry retain priority over Waking.
        p.retry_note = Some("Came out the same".into());
        assert_eq!(p.footer().note, crate::model::Note::Retry("Came out the same".into()));
        p.copied = crate::model::Copied::Yes;
        assert_eq!(p.footer().note, crate::model::Note::Copied);

        // Empty and 1-char drafts stay finite and non-negative in Preparing.
        p.copied = crate::model::Copied::No;
        p.retry_note = None;
        for draft in ["", "J", "👩🏽‍💻 Đặng Thị Ngọc Hân نور الهدى 王秀英"] {
            p.original = draft.into();
            let h = body_height(&p);
            assert!(h.is_finite() && h >= 0.0, "draft={draft:?} -> h={h}");
        }
    }

    /// "to Sam " taken out and " to Sam" put in: the space each brings with it stays bare paper.
    #[test]
    fn ink_stops_at_its_words() {
        let ink = |line: &str, bytes: std::ops::Range<usize>| line[super::inked(line, &bytes)].to_string();
        assert_eq!(ink("give to Sam the notes", 5..12), "to Sam");
        assert_eq!(ink("the notes to Sam before", 9..16), "to Sam");
        assert_eq!(ink("the PR and its ", 11..15), "its", "a space hanging past the end of the line");
        assert_eq!(ink("मै ", 0.."मै ".len()), "मै");
        assert_eq!(super::inked("done ", &(4..5)), 4..5, "a space that's the whole fix keeps its ink");
        assert_eq!(super::inked("done", &(4..4)), 4..4, "nor does a place with nothing in it move");
        let adv = super::SUB * super::MONO_ADVANCE;
        assert_eq!(super::span_of("give to Sam the notes", &(5..12), 588.0), (5.0 * adv, 11.0 * adv - 5.0 * adv));
        let runs = [("the notes".to_string(), super::Ink::Plain), (" to Sam ".into(), super::Ink::Added(0)), ("before".into(), super::Ink::Plain)];
        let refs: Vec<(&str, super::Ink)> = runs.iter().map(|(s, i)| (s.as_str(), *i)).collect();
        let line = &super::cached_wrap(&refs, super::words_w(), crate::parts::subtitle()).lines[0];
        assert_eq!(line.marker_spans(588.0), [(10.0 * adv, 16.0 * adv)]);
    }

    #[test]
    fn break_ui_edge_cases_hold() {
        // Grapheme wrapping never bisects a ZWJ emoji straddling the wrap column.
        let zwj_url = "https://example.com/team/platform-infra/onboarding-checklist-v12/👩🏽‍💻priya-notes";
        let lines = super::wrap_runs(&[(zwj_url.into(), super::Ink::Plain)], super::text_w(), crate::parts::subtitle());
        let joined: Vec<String> = lines.iter().map(|l| l.iter().map(|(g, _)| g.as_str()).collect()).collect();
        assert!(joined.iter().any(|l| l.contains("👩🏽‍💻")), "ZWJ emoji must stay intact on one line: {joined:?}");

        // Pure CJK wraps into multiple lines instead of overflowing on 1 line.
        let cjk = "明天下午三点半在会议室开会讨论第三季度产品路线图和客户反馈，请通知王秀英、李明、张伟和陈敏准时参加并提前阅读完整设计文档。";
        let cjk_lines = super::wrap_runs(&[(cjk.into(), super::Ink::Plain)], super::text_w(), crate::parts::subtitle());
        assert!(cjk_lines.len() >= 2, "CJK line must wrap inside panel width, got {}", cjk_lines.len());

        // Long space-only runs wrap instead of running unbounded past the edge.
        let spaces = " ".repeat(180);
        let sp_lines = super::wrap_runs(&[(spaces, super::Ink::Plain)], super::text_w(), crate::parts::subtitle());
        assert!(sp_lines.len() >= 2, "excessive spaces must wrap");

        // Translated "You wrote:" clamps to at most 3 lines with a trailing ellipsis.
        let long_cjk = std::iter::repeat_n(cjk, 12).collect::<Vec<_>>().join("\n");
        let (yw, cut) = super::you_wrote_lines(&long_cjk);
        assert!(cut && yw.len() == super::MAX_YOU_WROTE_LINES);
        assert!(yw.last().unwrap().ends_with('…'), "clamped line 3 must end with ellipsis: {:?}", yw.last());

        // Tone fitting keeps 6 overlong custom tones inside text_w.
        let long_tones = ["Fix", "Customer update", "Executive summary", "Benachrichtigungseinstellungen", "🦊 Casual", "中文回复"];
        let (fitted, gap) = super::fit_tones(&long_tones, super::text_w());
        let total: f32 = fitted.iter().map(|l| crate::parts::tone_tab_size(l).0).sum::<f32>() + gap * 5.0;
        assert!(total <= super::text_w() + 1.0, "fitted tabs overflowed: {total} > {}", super::text_w());

        // Huge captured draft preview is bounded to MAX_DRAFT_GRAPHEMES.
        let huge = "a".repeat(20_000);
        let capped = super::display_draft(&huge);
        assert!(capped.ends_with('…') && capped.len() < 7_000);
    }

    #[test]
    fn per_paragraph_and_incremental_wrap_cache_matches_raw_wrapper() {
        let tw = super::text_w();
        let ts = crate::parts::subtitle();
        let raw_texts = |s: &str| -> Vec<String> {
            super::wrap_lines_raw(&[(s, super::Ink::Plain)], tw, ts)
                .into_iter()
                .map(|(line, _)| line.into_iter().map(|(g, _)| g).collect())
                .collect()
        };
        let cached_texts = |s: &str| -> Vec<String> {
            super::cached_wrap(&[(s, super::Ink::Plain)], tw, ts)
                .lines
                .iter()
                .map(|l| l.text.clone())
                .collect()
        };

        // Multi-paragraph edge cases (\n, \r\n, \r, empty lines, trailing newline, smart quotes, Hindi/CJK).
        for sample in [
            "",
            "\n",
            "\n\n",
            "hello\n",
            "hello\n\n",
            "first para\r\n\r\nsecond para with “smart quotes” and it’s fine\rthird",
            "नमस्ते दुनिया यह एक लंबा परीक्षण वाक्य है जो कई पंक्तियों में टूटेगा।\n\n第二段中文测试文本继续在这里换行显示。",
        ] {
            assert_eq!(cached_texts(sample), raw_texts(sample), "mismatch for {sample:?}");
        }

        // Incremental prefix-append on a long single paragraph (no newlines) matches raw wrap at every step.
        let mut growing = String::new();
        for i in 0..35 {
            growing.push_str(&format!("sentence number {i} keeps growing smoothly across multiple wrapped lines, "));
            assert_eq!(cached_texts(&growing), raw_texts(&growing), "incremental mismatch at step {i}");
        }
    }

    #[test]
    fn display_draft_avoids_allocation_on_multibyte_within_limit_and_patch_scroll_stays_at_top() {
        // 3,000 Devanagari chars = 9,000 UTF-8 bytes (> 6,000 bytes, <= 6,000 graphemes): must borrow!
        let hindi = "नमस्ते ".repeat(400);
        assert!(hindi.len() > super::MAX_DRAFT_GRAPHEMES);
        assert!(matches!(super::display_draft(&hindi), std::borrow::Cow::Borrowed(_)));

        // `body_swap_key` stays compact even on a 6,000-char Done answer.
        let mut p = crate::opening::panel_state();
        let long = "word ".repeat(1200);
        p.phase = Phase::Done(Answer::tone(&long, &long, false));
        let key = body_swap_key(&p, 1);
        assert!(key.len() < 64, "body_swap_key should hash text, got len {}", key.len());

        // `streaming_patch = true` keeps scroll at 0 even when full doc exceeds viewport.
        let room = super::max_body(900.0);
        super::set_max_body(room);
        p.original = long.clone();
        p.streaming_patch = false;

        // Long draft in `Generating("")` must report unclamped `natural_height > MAX_BODY + 0.5`
        // so `scrolls` stays true (no height explosion), while `body_height` stays clamped to `room`.
        p.phase = Phase::Generating(String::new());
        assert!(super::natural_height(&p) > room + 0.5, "empty Generating on long draft must stay scrollable");
        assert!((body_height(&p) - room).abs() < 1e-3, "empty Generating body_height must stay clamped to room");
        // Short prefix on a long single-paragraph draft holds `room` without creating blank scroll room below it.
        p.phase = Phase::Generating("First sentence.".into());
        assert!((super::natural_height(&p) - room).abs() < 1e-3);
        // Multi-paragraph long draft keeps untouched trailing paragraphs dimmed below live stream
        // (both LF and Windows CRLF) while staying scrollable with zero height shift.
        assert_eq!(super::remaining_draft_tail("single para", "Hi"), None);
        let multi_crlf = "Para one.\r\n\r\nPara two.\r\n\r\nPara three.";
        assert_eq!(super::remaining_draft_tail(multi_crlf, "Rewritten one"), Some("Para two.\r\n\r\nPara three."));
        assert_eq!(super::remaining_draft_tail(multi_crlf, "Rewritten one\n\nRewritten two"), Some("Para three."));
        assert_eq!(super::remaining_draft_tail(multi_crlf, "One\n\nTwo\n\nThree"), None);
        let long_multi = format!("{0}\r\n\r\n{0}\r\n\r\n{0}\r\n\r\n{0}", "word ".repeat(140));
        p.original = long_multi;
        p.phase = Phase::Generating("Opening words".into());
        assert!(super::natural_height(&p) > room + 0.5, "multi-paragraph long stream with dimmed tail stays inside scroll viewport");
        assert!((body_height(&p) - room).abs() < 1e-3);
        p.original = long.clone();
        // `Phase::Preparing` on a long draft stays anchored at top (y = 0), never scrolling down.
        p.phase = Phase::Preparing;
        let prep_nat = super::natural_height(&p);
        let live = crate::interact::Live::still();
        let prep_handle = super::answer_scroll(&p, "0:prep-test", prep_nat, &live);
        assert_eq!(f32::from(prep_handle.offset().y), 0.0, "Preparing on long draft must stay scrolled to top");

        p.streaming_patch = true;
        p.phase = Phase::Generating(long.clone());
        let nat = super::natural_height(&p);
        let handle = super::answer_scroll(&p, "0:patch-test", nat, &live);
        assert_eq!(f32::from(handle.offset().y), 0.0, "EditFix patch must never auto-scroll to bottom");
        super::set_max_body(f32::INFINITY);
    }
}
