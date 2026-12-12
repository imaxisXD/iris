//! The answer panel (`PanelView`): a slip of paper over the text box. The tone row, the
//! answer with Iris's words printed on a pink marker and removals struck through, and the
//! bottom row: what you need to know, the app Replace types into, and the one button.

use std::borrow::Cow;
use std::cell::{OnceCell, RefCell};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use gpui::{AnyElement, Bounds, BoxShadow, Div, HighlightStyle, InteractiveElement, IntoElement, ParentElement, Pixels, Point, Role, ScrollHandle, StatefulInteractiveElement,
           StrikethroughStyle, Styled, StyledText, canvas, div, point, px, size};
use unicode_segmentation::UnicodeSegmentation;

use crate::model::{Action, AppLabel, Note, Panel, Phase, Seg, TONES};
use crate::parts::*;
use crate::riso::{self, Img, Plate, Rgb8, col, hue, ink, over};

pub const WIDTH: f32 = 620.0;
pub const MIN_WIDTH: f32 = 280.0;
/// Room around the paper for its shadow (`PanelView.margin`).
pub const MARGIN: (f32, f32, f32) = (26.0, 12.0, 44.0);
const SUB: f32 = 13.5;
const LINE: f32 = 17.0;
const LINE_GAP: f32 = 5.0;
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

/// Horizontal room for body text and footer content inside the paper's 16 pt side margins.
fn text_w() -> f32 {
    (width() - 32.0).max(120.0)
}

/// A scrolling answer's window onto its words: its room and the paper under it, so the words
/// run on to the rule over the bottom row and fade into the paper there, with no blank strip.
fn viewport() -> f32 {
    MAX_BODY.get() + BELOW_ANSWER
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
    /// What a click on the button does (live only).
    pub act: Option<crate::interact::Act>,
    /// Optional quiet update strip below the footer: `(lead_text, action_label, on_click)`.
    pub update_strip: Option<(String, String, crate::interact::Act)>,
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

/// Truncates a single tone tab label on grapheme boundaries until `tone_tab_size(cand).0 <= max_w`.
fn cut_tab_label(label: &str, max_w: f32) -> String {
    if crate::parts::tone_tab_size(label).0 <= max_w {
        return label.to_string();
    }
    let gs: Vec<&str> = label.graphemes(true).collect();
    let mut best = String::from("…");
    for k in 1..=gs.len() {
        let prefix: String = gs[..k].concat();
        let cand = format!("{}…", prefix.trim_end());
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
    let marker = tone_marker_live_gap(&l, "panel-tones", &shown_refs, selected, tab_gap, scale);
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
        let mut stage = div().relative().w(z(tw)).h(z(cur_h.max(0.0))).overflow_hidden();
        let vis_in = Some((0.0, cur_h.max(0.0) + 44.0));
        let (in_alpha, in_dy) = match swap {
            Some((out_panel, elapsed)) => {
                let out_scroll = scrolled(&out_panel);
                let out_y = (-out_scroll).max(0.0);
                let vis_out = Some((out_y, out_y + cur_h.max(0.0) + 44.0));
                if l.reduce_motion {
                    let a = ds_curve((elapsed / 0.14).clamp(0.0, 1.0));
                    if a < 0.996 {
                        stage = stage.child(at(content_view(&out_panel, scale, vis_out).opacity(1.0 - a), 0.0, out_scroll));
                    }
                    (a, 0.0)
                } else {
                    let out_k = ds_curve((elapsed / 0.095).clamp(0.0, 1.0));
                    let in_k = ds_curve((elapsed / 0.16).clamp(0.0, 1.0));
                    if out_k < 0.996 {
                        stage = stage.child(at(content_view(&out_panel, scale, vis_out).opacity(1.0 - out_k), 0.0, out_scroll - 1.5 * out_k));
                    }
                    (in_k, 2.5 * (1.0 - in_k))
                }
            }
            None => (1.0, 0.0),
        };
        let incoming = if in_alpha < 0.996 {
            content_view(p, scale, vis_in).opacity(in_alpha)
        } else {
            content_view(p, scale, vis_in)
        };
        stage.child(at(incoming, 0.0, in_dy)).into_any_element()
    } else if scrolls {
        let handle = answer_scroll(p, &swap_key, nat_h, &l);
        let room = viewport();
        // The words fade into the paper at an edge with more past it: the bottom while there's
        // more below, the top once some has scrolled up out of view; each fades in over its
        // first line of travel. Paper over the words, so the grain printed over the paper keeps
        // its tooth through it.
        let travel = (nat_h - room).max(0.0);
        let y = (-f32::from(handle.offset().y) / zoom()).clamp(0.0, travel);
        let fade = |a: f32, down: bool| {
            let (clear, paper) = (gpui::Rgba { a: 0.0, ..col(ink::PAPER) }, gpui::Rgba { a: 0.95 * a, ..col(ink::PAPER) });
            let (from, to) = if down { (clear, paper) } else { (paper, clear) };
            div().absolute().left_0().w(z(tw)).h(z(FADE))
                .bg(gpui::linear_gradient(180.0, gpui::linear_color_stop(from, 0.0), gpui::linear_color_stop(to, 1.0)))
        };
        div().relative().w(z(tw)).h(z(room))
            .child(div().id("answer-scroll").w(z(tw)).h(z(room)).overflow_y_scroll().track_scroll(&handle).child(content_view(p, scale, Some((y, y + room)))))
            .child(fade((y / (LINE + LINE_GAP)).min(1.0), false).top_0())
            .child(fade(((travel - y) / (LINE + LINE_GAP)).min(1.0), true).bottom_0())
            .into_any_element()
    } else {
        content_view(p, scale, None).into_any_element()
    };

    let paper = div().relative().flex().flex_col().w(z(pw)).overflow_hidden().bg(col(ink::PAPER))
        .shadow(vec![BoxShadow { color: gpui::black().opacity(0.10), offset: point(z(0.0), z(1.0)), blur_radius: z(1.2), spread_radius: z(0.0), inset: false }])
        .child(div().pl(z(16.0)).pr(z(16.0)).pt(z(14.0)).pb(z(10.0)).child(tabs))
        .child(div().pl(z(6.0)).child(pen_rule(11, pw - 12.0, over(hue::I12, 0.85, ink::PAPER), 1.2)))
        .child(div().relative().pl(z(16.0)).pr(z(16.0)).pt(z(14.0)).pb(z(if scrolls { 0.0 } else { BELOW_ANSWER })).child(div().id("answer").role(Role::Label).aria_label(spoken(p)).child(body))
            .children(scrollbar(&swap_key, nat_h, &l, scale).map(|bar| at(bar, 16.0 + tw + 3.0, 14.0))))
        .child(div().pl(z(16.0)).child(pen_rule(29, tw, over(hue::I12, 0.3, ink::PAPER), 1.0)))
        .child(footer(p, look))
        .children(look.update_strip.as_ref().map(|(lead, action, on_click)| {
            update_strip_row(lead, action, on_click.clone(), pw, tw, scale, &l)
        }))
        // The paper's tooth over everything on it, tiled from one cached 256×256 grain plate.
        .child(riso::grain_layer(scale, 0.22));
    // `paperShadow(spread: 16, drop: 18, opacity: 0.24)`: a black sheet pulled in 16 points at
    // the sides, dropped 18 and blurred (sigma 18, which is what GPUI's blur radius is), so the
    // shadow pools below. The sheet itself is clear: only its shadow is drawn.
    let sheet = div().absolute().top(z(18.0)).bottom(z(-18.0)).left(z(16.0)).right(z(16.0))
        .shadow(vec![BoxShadow { color: gpui::black().opacity(0.24), offset: point(z(0.0), z(0.0)), blur_radius: z(18.0), spread_radius: z(0.0), inset: false }]);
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
    ink_scrollbar_at("answer-scrollbar", "Scroll the answer", &handle, room, travel, shown, scale)
}

/// Scrolls the answer `dy` points (down when positive), when it scrolls (↑ ↓ in the panel).
pub fn scroll_answer(p: &Panel, dy: f32) {
    let travel = natural_height(p) - viewport();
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
    let n = count_plain_lines_capped(draft.as_ref(), text_w(), subtitle(), max_lines);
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
    let tw = text_w();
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
            para_height(&[(draft.as_ref(), Ink::Plain)]) + 8.0 + 11.0 * MONO_LINE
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
    let n = cached_wrap(runs, text_w(), subtitle()).lines.len();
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
        Phase::Preparing => format!("{selected}:prep"),
        Phase::Generating(_) => format!("{selected}:gen"),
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

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Ink {
    Plain,
    Struck,
    Added,
}

/// `resultText`: the diff inline, Iris's words marked, removed words struck, as borrowed runs.
fn runs(p: &Panel) -> Vec<(&str, Ink)> {
    let Some(a) = p.answer() else { return vec![] };
    // `resultText`: plain when there's nothing to mark, for a translation, and when Settings ›
    // General › Show what changed is off.
    if a.verdict == Some(crate::model::Verdict::Unchanged) || a.translated || !crate::app::with_settings(|s| s.show_changes) {
        return vec![(a.text.as_str(), Ink::Plain)];
    }
    let mut out = Vec::with_capacity(a.segments.len() + 4);
    for (i, seg) in a.segments.iter().enumerate() {
        match seg {
            Seg::Same(s) => out.push((s.as_str(), Ink::Plain)),
            Seg::Removed(s) => {
                if s.chars().all(char::is_whitespace) {
                    continue;
                }
                out.push((s.as_str(), Ink::Struck));
                if matches!(a.segments.get(i + 1), Some(Seg::Added(_))) {
                    out.push((" ", Ink::Plain));
                }
            }
            Seg::Added(s) => out.push((s.as_str(), Ink::Added)),
        }
    }
    out
}

#[derive(Clone)]
struct WrappedLine {
    text: String,
    struck: Vec<std::ops::Range<usize>>,
    markers: Vec<(f32, f32)>,
    /// Non-ASCII `Ink::Added` byte ranges deferred until this line enters the visible viewport.
    lazy_added: Vec<(usize, usize)>,
    lazy_markers: OnceCell<Vec<(f32, f32)>>,
}

impl WrappedLine {
    fn plain(text: String) -> Self {
        Self {
            text,
            struck: Vec::new(),
            markers: Vec::new(),
            lazy_added: Vec::new(),
            lazy_markers: OnceCell::new(),
        }
    }

    fn marker_spans(&self, max_w: f32) -> &[(f32, f32)] {
        if self.lazy_added.is_empty() {
            &self.markers
        } else {
            self.lazy_markers
                .get_or_init(|| shaped_marker_spans(&self.text, &self.lazy_added, max_w))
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
    let (mut lines, mut line_starts) = if let Some((kept_lines, kept_starts, tail_byte, _)) = prefix_seed {
        let tail_runs = [(&para[tail_byte..], Ink::Plain)];
        let raw_tail = wrap_lines_raw(&tail_runs, max_w, ts);
        let mut lines = kept_lines;
        let mut starts = kept_starts;
        let mut byte_off = tail_byte;
        for line in &raw_tail {
            starts.push(byte_off);
            let cap: usize = line.iter().map(|(g, _)| g.len()).sum();
            let mut text = String::with_capacity(cap);
            for &(g, _) in line {
                text.push_str(g);
            }
            byte_off += text.len();
            lines.push(WrappedLine::plain(text));
        }
        (lines, starts)
    } else {
        let para_runs = [(para, Ink::Plain)];
        let raw_lines = wrap_lines_raw(&para_runs, max_w, ts);
        let mut lines = Vec::with_capacity(raw_lines.len());
        let mut starts = Vec::with_capacity(raw_lines.len());
        let mut byte_off = 0usize;
        for line in &raw_lines {
            starts.push(byte_off);
            let cap: usize = line.iter().map(|(g, _)| g.len()).sum();
            let mut text = String::with_capacity(cap);
            for &(g, _) in line {
                text.push_str(g);
            }
            byte_off += text.len();
            lines.push(WrappedLine::plain(text));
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

fn is_rtl_char(c: char) -> bool {
    let cp = c as u32;
    (0x0590..=0x08FF).contains(&cp) || (0xFB1D..=0xFDFF).contains(&cp) || (0xFE70..=0xFEFF).contains(&cp)
}

/// Splits borrowed runs into grapheme slices (normalizing `\r\n` and `\r` to `\n`) and wraps them
/// to `max_w` points in `ts`: per-line O(1) fixed-column math for printable ASCII (even when other
/// lines contain em-dashes, smart quotes, or emoji), and 1-shape `closest_index_for_x` (with
/// bidi-safe binary search for RTL) + CJK/grapheme boundaries for non-ASCII and tabs.
fn wrap_lines_raw<'a>(runs: &'a [(&'a str, Ink)], max_w: f32, ts: Ts) -> Vec<Vec<(&'a str, Ink)>> {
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
    let mut lines: Vec<Vec<(&'a str, Ink)>> = Vec::new();
    let mut start = 0usize;
    let mut buf = String::new();
    let mut byte_ends: Vec<usize> = Vec::new();

    while start < gs.len() {
        if gs[start].0 == "\n" {
            lines.push(Vec::new());
            start += 1;
            continue;
        }
        let mut para_end = start;
        while para_end < gs.len() && gs[para_end].0 != "\n" {
            para_end += 1;
        }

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
                lines.push(gs[start..end].to_vec());
                start = if end < gs.len() && gs[end].0 == "\n" { end + 1 } else { end };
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
        lines.push(gs[start..end].to_vec());
        start = if end < gs.len() && gs[end].0 == "\n" { end + 1 } else { end };
    }
    lines
}

#[cfg(test)]
fn wrap_runs(runs: &[(String, Ink)], max_w: f32, ts: Ts) -> Vec<Vec<(String, Ink)>> {
    let borrowed: Vec<(&str, Ink)> = runs.iter().map(|(s, i)| (s.as_str(), *i)).collect();
    wrap_lines_raw(&borrowed, max_w, ts)
        .into_iter()
        .map(|l| l.into_iter().map(|(g, i)| (g.to_string(), i)).collect())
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
        for line in &raw_lines {
            let cap: usize = line.iter().map(|(g, _)| g.len()).sum();
            let mut text = String::with_capacity(cap);
            for &(g, _) in line {
                text.push_str(g);
            }
            let ascii_fast = text.bytes().all(|b| (0x20..=0x7E).contains(&b));
            let mut struck = Vec::new();
            let mut markers = Vec::new();
            let mut lazy_added = Vec::new();
            let mut byte = 0usize;
            let mut i = 0usize;
            while i < line.len() {
                let kind = line[i].1;
                let (start_col, start_byte) = (i, byte);
                while i < line.len() && line[i].1 == kind {
                    byte += line[i].0.len();
                    i += 1;
                }
                match kind {
                    Ink::Struck => struck.push(start_byte..byte),
                    Ink::Added => {
                        if ascii_fast {
                            markers.push((start_col as f32 * adv, i as f32 * adv));
                        } else {
                            lazy_added.push((start_byte, byte));
                        }
                    }
                    Ink::Plain => {}
                }
            }
            lines.push(WrappedLine {
                text,
                struck,
                markers,
                lazy_added,
                lazy_markers: OnceCell::new(),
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

    let mut glyphs: Vec<(f32, usize)> = shaped
        .runs
        .iter()
        .flat_map(|r| r.glyphs.iter().map(|g| (f32::from(g.position.x), g.index)))
        .collect();
    if glyphs.is_empty() {
        return vec![];
    }
    glyphs.sort_by(|a, b| a.0.total_cmp(&b.0));

    // Group glyphs sharing the same visual x (e.g. base glyph + combining diacritic) into columns.
    let line_w = f32::from(shaped.width()).min(max_w);
    let mut cols: Vec<(f32, bool)> = Vec::new();
    let mut k = 0;
    while k < glyphs.len() {
        let x0 = glyphs[k].0;
        let mut marked = false;
        while k < glyphs.len() && (glyphs[k].0 - x0).abs() < 0.05 {
            let idx = glyphs[k].1;
            if added_ranges.iter().any(|&(s, e)| idx >= s && idx < e) {
                marked = true;
            }
            k += 1;
        }
        cols.push((x0, marked));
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
/// printed behind Iris's words (`PrintedMarker`) and removals struck in espresso.
/// Virtualizes long scrolling paragraphs (`> 20` lines) to the visible viewport + 2-line overscan
/// and paints all markers in a single `canvas` using ONE shared 96×96 pink screen texture.
fn paragraph_view(runs: &[(&str, Ink)], color: Rgb8, scale: f32, visible: Option<(f32, f32)>) -> Div {
    let tw = text_w();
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
    let mut para = div().flex().flex_col().gap(z(LINE_GAP)).w(z(tw)).overflow_hidden();
    let mut marker_rects: Vec<(f32, f32, f32, f32)> = Vec::new();
    for (n, line) in wrapped.lines[first..last].iter().enumerate() {
        let line_idx = first + n;
        let highlights: Vec<_> = line
            .struck
            .iter()
            .map(|r| {
                (
                    r.clone(),
                    HighlightStyle {
                        color: Some(col(ink::ESPRESSO).into()),
                        strikethrough: Some(StrikethroughStyle { thickness: z(1.0), color: Some(col(ink::ESPRESSO).into()) }),
                        ..Default::default()
                    },
                )
            })
            .collect();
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
        para = para.child(styled(subtitle().line(LINE), color).child(StyledText::new(line.text.clone()).with_highlights(highlights)));
    }
    // The markers go first, behind the words.
    let mut with_markers = div().relative().w(z(tw));
    if first > 0 || last < total_lines {
        with_markers = with_markers.h(z(total_h));
    }
    if !marker_rects.is_empty() {
        let tile = marker_screen_tile(scale);
        let k = zoom();
        let markers_layer = canvas(|_, _, _| (), move |b, _, window, _| {
            for &(x, y, w, h) in &marker_rects {
                paint_marker_rect(window, b.origin, x, y, w, h, k, &tile);
            }
        })
        .absolute()
        .top_0()
        .left_0()
        .w(z(tw))
        .h(z(total_h));
        with_markers = with_markers.child(markers_layer);
    }
    if first > 0 {
        with_markers.child(at(para, 0.0, first as f32 * pitch))
    } else {
        with_markers.child(para)
    }
}

/// One shared 96×96 pt pink riso screen tile (at 62% opacity, straight BGRA), reused across every
/// diff marker in the panel and Setup previews via GPUI's native sub-tile UV cropping.
fn marker_screen_tile(scale: f32) -> Img {
    let plate = Plate { w: 96.0, h: 96.0, scale };
    riso::cached_bgra("marker-screen-96".into(), &plate, || {
        let tile = riso::screen(96, 96, ink::PINK, 31, 0.55, 0.6);
        let (pw, ph) = plate.px();
        let a = (0.62f32 * 255.0).round() as u8;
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

fn content_view(p: &Panel, scale: f32, visible: Option<(f32, f32)>) -> Div {
    let tw = text_w();
    match &p.phase {
        Phase::Preparing => {
            let draft = display_draft(&p.original);
            div().flex().flex_col().gap(z(8.0))
                .child(paragraph_view(&[(draft.as_ref(), Ink::Plain)], hue::I9, scale, visible))
                .child(div().flex().flex_row().gap(z(6.0)).items_center().child(ink_dots(hue::I11, 4.0)).child(t("Loading the model…", caption(), hue::I11)))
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
                    let t = l.pulse_elapsed();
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
            let mut c = div().flex().flex_col().gap(z(12.0)).child(paragraph_view(&runs(p), hue::I12, scale, visible));
            if a.translated {
                let wrote_full = format!("You wrote: {}", p.original);
                let (lines, truncated) = you_wrote_lines(&p.original);
                let mut block = div()
                    .id("you-wrote")
                    .role(Role::Label)
                    .aria_label(wrote_full.clone())
                    .flex()
                    .flex_col()
                    .w(z(tw))
                    .overflow_hidden();
                for line in lines {
                    block = block.child(styled(caption(), hue::I10).child(line));
                }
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

/// Middle-truncates `s` on grapheme boundaries (`Microsoft…Insiders`) so distinguishing suffixes
/// stay visible in tight spaces. Falls back to end-truncation if too short for both halves.
fn cut_middle(s: &str, ts: Ts, room: f32) -> String {
    let room = room.max(0.0);
    if measured_w(ts, s) <= room + 0.5 {
        return s.to_string();
    }
    let gs: Vec<&str> = s.graphemes(true).collect();
    if gs.len() <= 4 {
        return cut_end(s, ts, room);
    }
    let mut best: Option<String> = None;
    let mut lo = 2usize;
    let mut hi = gs.len() - 1;
    while lo <= hi {
        let mid = (lo + hi) / 2;
        let head = (mid + 1) / 2;
        let tail = mid - head;
        if tail == 0 || head + tail >= gs.len() {
            break;
        }
        let left: String = gs[..head].concat();
        let right: String = gs[gs.len() - tail..].concat();
        let cand = format!("{}…{}", left.trim_end(), right.trim_start());
        if measured_w(ts, &cand) <= room + 0.5 {
            best = Some(cand);
            lo = mid + 1;
        } else {
            if mid == 0 {
                break;
            }
            hi = mid - 1;
        }
    }
    best.unwrap_or_else(|| cut_end(s, ts, room))
}

fn footer(p: &Panel, look: &Look) -> Div {
    let scale = look.scale;
    let pw = width();
    let tw = text_w();
    let f = p.footer();
    let answered = p.answer().is_some();
    let working = matches!(p.phase, Phase::Preparing | Phase::Generating(_));

    // The button, fixed: the shared kit's `TactileButton`, pressing which does `look.act`.
    use crate::controls::{self, Button};
    let act = look.act.clone().unwrap_or_else(|| crate::interact::act(|_, _| {}));
    let button: Option<(gpui::AnyElement, f32)> = match f.action {
        Action::TryAgain => Some(controls::button(&Button::secondary("Try again").key_chip(&crate::keys::command_chip("R")).id("panel-action"), scale, act)),
        Action::None => None,
        a => {
            let title = match a {
                Action::Checking => "Checking…",
                Action::Writing => "Writing…",
                Action::Done => "Done",
                Action::Copy => "Copy",
                _ => "Replace",
            };
            let mut b = Button::primary(title).loading(working).reserve("Checking…").enabled(answered).id("panel-action");
            if answered {
                b = b.key_chip(&crate::keys::key("↵"));
            }
            Some(controls::button(&b, scale, act))
        }
    };

    // Tab's hint at the right when a failed check offers no Try again.
    let hint_w = key_hint_w(&crate::keys::key("⇥"), "Next tone");
    let hint = f.next_tone && button.is_none();
    let right_w = button.as_ref().map_or(0.0, |(_, w)| *w) + if hint { hint_w } else { 0.0 };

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
    let badge_words = match &f.note {
        Note::Translated => Some("Translated to English, check it reads right"),
        Note::BigRewrite => Some("Big rewrite, read it before replacing"),
        _ => None,
    };
    let mut note_tooltip: Option<String> = None;
    let fixed_note: Option<(Div, f32)> = match &f.note.clone() {
        Note::Copied => Some(done_note("copied", 20.0, scale)),
        Note::Retry(r) => {
            let mut chars = r.chars();
            let lower = match chars.next() {
                Some(first) => format!("{}{}", first.to_lowercase(), chars.as_str()),
                None => String::new(),
            };
            let reserve_for_app = if app.is_some() && tw >= 440.0 { 112.0 } else { 0.0 };
            let max_w = (tw - right_w - 20.0 - reserve_for_app).max(120.0);
            let (e, w, was_cut) = done_note_fit(&lower, 20.0, max_w, scale);
            if was_cut {
                note_tooltip = Some(r.clone());
            }
            Some((e, w))
        }
        Note::LooksGood => Some(looks_good(scale)),
        Note::Problem(words) => {
            let max_w = (tw - right_w - 20.0).max(120.0);
            Some(problem_note_fit(words, max_w, scale))
        }
        Note::Keys { next_tone, try_again } => {
            let next_w = key_hint_w(&crate::keys::key("⇥"), "Next tone");
            let retry_w = key_hint_w(&crate::keys::command_chip("R"), "Try again");
            let avail = (tw - right_w - 20.0).max(0.0);
            let show_next = *next_tone && next_w <= avail;
            let show_retry = *try_again && (retry_w + if show_next { next_w + 12.0 } else { 0.0 }) <= avail;
            if !show_next && !show_retry {
                None
            } else {
                let mut r = div().flex().flex_row().flex_none().gap(z(12.0));
                let mut w = 0.0;
                if show_next {
                    r = r.child(key_hint(&crate::keys::key("⇥"), "Next tone", scale));
                    w += next_w;
                }
                if show_retry {
                    r = r.child(key_hint(&crate::keys::command_chip("R"), "Try again", scale));
                    w += retry_w + if show_next { 12.0 } else { 0.0 };
                }
                Some((r, w))
            }
        }
        _ => None,
    };

    // Priority footer budget: fixed controls first, then keep warning badges readable while
    // middle-truncating (or hiding if < 4 chars fit) the app tape. Never produces negative widths.
    let mut fixed = 0.0f32;
    let mut fixed_count = 1usize; // spacer
    if let Some((_, w)) = &fixed_note { fixed += w; fixed_count += 1; }
    if let Some((_, w)) = &button { fixed += w; fixed_count += 1; }
    if hint { fixed += hint_w; fixed_count += 1; }

    let tape_ts = martian(10.5, 430);
    let badge_nat = badge_words.map(badge_w);
    let app_metrics = app.as_ref().map(|(_, name, has_icon)| {
        let fixed_part = tape_w(0.0, *has_icon);
        let text_nat = measured_w(tape_ts, name);
        let nat = fixed_part + text_nat;
        // Minimum readable tape (~4 chars); below this we omit the tape rather than show "…".
        let min_w = (fixed_part + 28.0).min(nat);
        (fixed_part, nat, min_w)
    });

    let mut badge_given: Option<f32> = None;
    let mut app_given: Option<f32> = None;

    match (badge_nat, app_metrics) {
        (Some(bn), Some((_, an, amin))) => {
            let gaps_both = 12.0 * (fixed_count + 1) as f32;
            let room_both = (tw - fixed - gaps_both - 8.0).max(0.0);
            if bn + an <= room_both {
                badge_given = Some(bn);
                app_given = Some(an);
            } else if bn + amin <= room_both {
                // Keep the warning badge 100% untruncated; let the app tape middle-truncate.
                badge_given = Some(bn);
                app_given = Some((room_both - bn).min(an));
            } else if an <= 76.0 && room_both >= 240.0 + an {
                // Short app name (e.g. "Slack") beside a long Windows badge: keep app intact.
                app_given = Some(an);
                badge_given = Some((room_both - an).max(24.0));
            } else {
                // Not enough room for a readable tape: omit the tape and reclaim its gap for the badge.
                let gaps_one = 12.0 * fixed_count as f32;
                let room_one = (tw - fixed - gaps_one - 8.0).max(0.0);
                if room_one >= 40.0 {
                    badge_given = Some(bn.min(room_one));
                }
            }
        }
        (Some(bn), None) => {
            let gaps = 12.0 * fixed_count as f32;
            let room = (tw - fixed - gaps - 8.0).max(0.0);
            if room >= 40.0 {
                badge_given = Some(bn.min(room));
            }
        }
        (None, Some((_, an, amin))) => {
            let gaps = 12.0 * fixed_count as f32;
            let room = (tw - fixed - gaps - 8.0).max(0.0);
            if room >= amin {
                app_given = Some(an.min(room));
            }
        }
        (None, None) => {}
    }

    let mut r = div().flex().flex_row().items_center().gap(z(12.0)).px(z(16.0)).py(z(10.0)).w(z(pw));
    if let Some((e, _)) = fixed_note {
        let mut el = div().id("note").role(Role::Label).aria_label(note_words(&f.note)).child(e);
        if let Some(tip) = note_tooltip {
            el = el.tooltip(move |_, cx| crate::parts::tooltip_view(tip.clone(), cx));
        }
        r = r.child(el);
    }
    if let (Some(words), Some(w)) = (badge_words, badge_given) {
        let shown = cut_end(words, caption(), (w - 16.0).max(8.0));
        let final_w = (16.0 + measured_w(caption(), &shown)).min(w).max(24.0);
        // Heard whole, as Swift's `Badge` text is, even when the line cuts it.
        let mut el = div().id("badge").role(Role::Label).aria_label(words).child(badge(&shown, final_w));
        if shown != words {
            let tip = words.to_string();
            el = el.tooltip(move |_, cx| crate::parts::tooltip_view(tip.clone(), cx));
        }
        r = r.child(el);
    }
    r = r.child(div().flex_grow_1());
    if let (Some((lead, name, has_icon)), Some(w)) = (app, app_given) {
        let fixed_part = tape_w(0.0, has_icon);
        let shown = cut_middle(name, tape_ts, (w - fixed_part).max(8.0));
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
    if hint {
        r = r.child(div().id("next-tone").role(Role::Label).aria_label("Tab for the next tone").child(key_hint(&crate::keys::key("⇥"), "Next tone", scale)));
    }
    if let Some((b, _)) = button {
        let (title, keys) = match f.action {
            Action::TryAgain => ("Try again", if crate::keys::is_mac() { "Command+R" } else { "Control+R" }),
            Action::Checking => ("Checking…", ""),
            Action::Writing => ("Writing…", ""),
            Action::Done => ("Done", "Return"),
            Action::Copy => ("Copy", "Return"),
            _ => ("Replace", "Return"),
        };
        let _ = title;
        r = r.child(div().id("action").aria_keyshortcuts(keys).child(b));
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
        Phase::Done(a) => a.text.clone(),
        Phase::Generating(_) => if p.fix_selected() { "Checking…".into() } else { "Writing…".into() },
        Phase::Preparing => "Loading the model…".into(),
        Phase::Failed(_) => p.original.clone(),
    }
}

/// What VoiceOver reads for the note at the bottom left.
fn note_words(n: &Note) -> String {
    match n {
        Note::Copied => "copied".into(),
        Note::Retry(r) => r.clone(),
        Note::LooksGood => "Looks good, nothing to fix".into(),
        Note::Problem(words) => format!("{words}. Your text wasn't changed."),
        Note::Keys { next_tone, try_again } => {
            let mut v = Vec::new();
            if *next_tone { v.push("Tab for the next tone"); }
            if *try_again {
                v.push(if crate::keys::is_mac() { "Command R to try again" } else { "Control R to try again" });
            }
            v.join(", ")
        }
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::{LINE, LINE_GAP, body_height, body_swap_key};
    use crate::model::{Answer, Phase, Verdict};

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

        // Preparing adds the "Loading the model…" row below the draft.
        p.phase = Phase::Failed(crate::model::Failure { note: "oops".into(), can_retry: true });
        let h_draft = body_height(&p);
        p.phase = Phase::Preparing;
        assert!(body_height(&p) > h_draft + 15.0);

        // Translated Done adds the "You wrote:" caption below the plain answer.
        p.phase = Phase::Done(Answer::fix(&p.original, "Looks good.", Some(Verdict::Unchanged), false));
        let h_plain = body_height(&p);
        p.phase = Phase::Done(Answer::fix(&p.original, "Looks good.", Some(Verdict::Minor), true));
        assert!(body_height(&p) > h_plain + 20.0);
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
        p.phase = Phase::Done(Answer::tone(&p.original, "Hi, I've reviewed the PR.", false));
        assert_ne!(k1, body_swap_key(&p, 1));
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

        // Middle-truncation keeps prefix and suffix on grapheme boundaries.
        let mid = super::cut_middle("Microsoft Visual Studio Code - Insiders", crate::parts::martian(10.5, 430), 100.0);
        assert!(mid.contains('…') && mid.starts_with("Micro") && mid.ends_with("ders"), "unexpected middle cut: {mid}");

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
                .map(|line| line.into_iter().map(|(g, _)| g).collect())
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
