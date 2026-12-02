//! The answer panel (`PanelView`): a slip of paper over the text box. The tone row, the
//! answer with Iris's words printed on a pink marker and removals struck through, and the
//! bottom row: what you need to know, the app Replace types into, and the one button.

use std::borrow::Cow;

use gpui::{Role, AnyElement, BoxShadow, Div, HighlightStyle, InteractiveElement, IntoElement, ParentElement, ScrollHandle, StatefulInteractiveElement,
           StrikethroughStyle, Styled, StyledText, canvas, div, point};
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
    let room = (screen_h * 0.5).max(308.0) - CHROME;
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
}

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
    let (cur_h, height_moving) = match body_h_override {
        Some(v) => v,
        None if l.view.is_some() => l.spring("panel-body-h", body_height(p), body_spring(p), 0.0),
        None => (body_height(p), false),
    };
    let swap_dur = if l.reduce_motion { 0.14 } else { 0.16 };
    let swap = if l.view.is_some() {
        l.body_swap(p, body_swap_key(p, selected), swap_dur)
    } else {
        None
    };
    let scrolls = !(height_moving || swap.is_some()) && natural_height(p) > MAX_BODY.get() + 0.5;
    let body = if height_moving || swap.is_some() {
        let mut stage = div().relative().w(z(tw)).h(z(cur_h.max(0.0))).overflow_hidden();
        let (in_alpha, in_dy) = match swap {
            Some((out_panel, elapsed)) => {
                if l.reduce_motion {
                    let a = ds_curve((elapsed / 0.14).clamp(0.0, 1.0));
                    if a < 0.996 {
                        stage = stage.child(at(content(&out_panel, scale).opacity(1.0 - a), 0.0, scrolled(&out_panel)));
                    }
                    (a, 0.0)
                } else {
                    let out_k = ds_curve((elapsed / 0.095).clamp(0.0, 1.0));
                    let in_k = ds_curve((elapsed / 0.16).clamp(0.0, 1.0));
                    if out_k < 0.996 {
                        stage = stage.child(at(content(&out_panel, scale).opacity(1.0 - out_k), 0.0, scrolled(&out_panel) - 1.5 * out_k));
                    }
                    (in_k, 2.5 * (1.0 - in_k))
                }
            }
            None => (1.0, 0.0),
        };
        let incoming = if in_alpha < 0.996 {
            content(p, scale).opacity(in_alpha)
        } else {
            content(p, scale)
        };
        stage.child(at(incoming, 0.0, in_dy)).into_any_element()
    } else if scrolls {
        let handle = answer_scroll(p, selected, &l);
        let room = viewport();
        // The words fade into the paper at an edge with more past it: the bottom while there's
        // more below, the top once some has scrolled up out of view; each fades in over its
        // first line of travel. Paper over the words, so the grain printed over the paper keeps
        // its tooth through it.
        let travel = (natural_height(p) - room).max(0.0);
        let y = (-f32::from(handle.offset().y) / zoom()).clamp(0.0, travel);
        let fade = |a: f32, down: bool| {
            let (clear, paper) = (gpui::Rgba { a: 0.0, ..col(ink::PAPER) }, gpui::Rgba { a: 0.95 * a, ..col(ink::PAPER) });
            let (from, to) = if down { (clear, paper) } else { (paper, clear) };
            div().absolute().left_0().w(z(tw)).h(z(FADE))
                .bg(gpui::linear_gradient(180.0, gpui::linear_color_stop(from, 0.0), gpui::linear_color_stop(to, 1.0)))
        };
        div().relative().w(z(tw)).h(z(room))
            .child(div().id("answer-scroll").w(z(tw)).h(z(room)).overflow_y_scroll().track_scroll(&handle).child(content(p, scale)))
            .child(fade((y / (LINE + LINE_GAP)).min(1.0), false).top_0())
            .child(fade(((travel - y) / (LINE + LINE_GAP)).min(1.0), true).bottom_0())
            .into_any_element()
    } else {
        content(p, scale).into_any_element()
    };

    let paper = div().relative().flex().flex_col().w(z(pw)).overflow_hidden().bg(col(ink::PAPER))
        .shadow(vec![BoxShadow { color: gpui::black().opacity(0.10), offset: point(z(0.0), z(1.0)), blur_radius: z(1.2), spread_radius: z(0.0), inset: false }])
        .child(div().pl(z(16.0)).pr(z(16.0)).pt(z(14.0)).pb(z(10.0)).child(tabs))
        .child(div().pl(z(6.0)).child(pen_rule(11, pw - 12.0, over(hue::I12, 0.85, ink::PAPER), 1.2)))
        .child(div().relative().pl(z(16.0)).pr(z(16.0)).pt(z(14.0)).pb(z(if scrolls { 0.0 } else { BELOW_ANSWER })).child(div().id("answer").role(Role::Label).aria_label(spoken(p)).child(body))
            .children(scrollbar(p, selected, &l, scale).map(|bar| at(bar, 16.0 + tw + 3.0, 14.0))))
        .child(div().pl(z(16.0)).child(pen_rule(29, tw, over(hue::I12, 0.3, ink::PAPER), 1.0)))
        .child(footer(p, look))
        // The paper's tooth over everything on it, sized at paint time to the paper.
        .child(div().absolute().top_0().left_0().size_full().child(grain_canvas(scale, height_moving)));
    // `paperShadow(spread: 16, drop: 18, opacity: 0.24)`: a black sheet pulled in 16 points at
    // the sides, dropped 18 and blurred (sigma 18, which is what GPUI's blur radius is), so the
    // shadow pools below. The sheet itself is clear: only its shadow is drawn.
    let sheet = div().absolute().top(z(18.0)).bottom(z(-18.0)).left(z(16.0)).right(z(16.0))
        .shadow(vec![BoxShadow { color: gpui::black().opacity(0.24), offset: point(z(0.0), z(0.0)), blur_radius: z(18.0), spread_radius: z(0.0), inset: false }]);
    div().relative().w(z(pw)).child(sheet).child(paper)
}

/// `.grain(0.22)` over the paper, printed for whatever size the paper comes out.
fn grain_canvas(scale: f32, height_moving: bool) -> AnyElement {
    // Printed for the paper at full size; while it unrolls or smoothly resizes, reuse the last
    // full-size grain texture so intermediate heights never allocate and cache temporary plates.
    // Kept as its size and asked for again through the print cache, so this window still hears
    // when the cache lets go of it (a plate held here would be painted, and kept, after that).
    thread_local! { static LAST: std::cell::Cell<Option<(f32, f32, f32)>> = const { std::cell::Cell::new(None) }; }
    let k = zoom();
    canvas(|_, _, _| (), move |b, _, window, _| {
        let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
        let img: Img = match LAST.with(|l| l.get()) {
            Some((lw, lh, ls)) if k != 1.0 || height_moving => riso::grain(lw, lh, ls, 0.22),
            _ => {
                let size = ((w / k).round(), (h / k).round(), scale);
                LAST.with(|l| l.set(Some(size)));
                riso::grain(size.0, size.1, size.2, 0.22)
            }
        };
        let _ = window.paint_image(b, b, Default::default(), img, 0, false);
    })
    .size_full().into_any_element()
}

/// How long the paper takes to reach a new height (critically damped, no bounce). While an
/// answer streams in it keeps up with the words (160 ms): the newest line is laid out at once and
/// only shows as the paper opens to it. A new tone or the finished answer eases over 240 ms.
pub fn body_spring(p: &Panel) -> f32 {
    if matches!(p.phase, Phase::Generating(_)) { 0.16 } else { 0.24 }
}

thread_local! {
    /// The answer's scroll position, and what it was showing (`answer_scroll`).
    static SCROLL: std::cell::RefCell<(ScrollHandle, String)> = std::cell::RefCell::new((ScrollHandle::new(), String::new()));
}

/// The answer's scrollbar, in the paper's right margin, when the answer scrolls: a faint pen
/// line for the track and a short printed ink stroke for the part in view, as long as that part
/// is of the whole, where it is. Always there while the answer scrolls (you read the panel once:
/// the sign of more can't wait to be found). The grey pen wash under the pointer; drag the stroke,
/// or press the line to jump there. Drawn the same on the Mac and on Windows.
fn scrollbar(p: &Panel, selected: usize, l: &crate::interact::Live, scale: f32) -> Option<AnyElement> {
    let room = viewport();
    let whole = natural_height(p);
    if !room.is_finite() || whole <= room + 0.5 {
        return None;
    }
    const W: f32 = 10.0;
    let travel = whole - room;
    // Where it is: the answer's own scroll while it shows this answer, the top otherwise (a
    // new answer coming in).
    let shown = SCROLL.with(|s| {
        let s = s.borrow();
        (s.1 == body_swap_key(p, selected)).then(|| (-f32::from(s.0.offset().y) / zoom()).clamp(0.0, travel)).unwrap_or(0.0)
    });
    let len = (room * room / whole).max(28.0).min(room);
    let top = shown / travel * (room - len);
    let hv = if l.view.is_some() { l.hover("answer-scrollbar") } else { 0.0 };
    let track = drawn(W, room, crate::pen::hand_line_vertical(53, 0.5, W / 2.0, 0.0, room), Some(1.0), over(hue::I12, 0.3, ink::PAPER));
    let stroke = scroll_stroke(len, scale);
    let mut bar = div().id("answer-scrollbar").relative().w(z(W)).h(z(room))
        .child(at(crate::controls::wash(59, W, room, hv, false), 0.0, 0.0))
        .child(at(track, 0.0, 0.0))
        .child(at(stroke, W / 2.0 - 3.0, top));
    if l.view.is_some() {
        bar = bar.on_hover(l.hover_handler("answer-scrollbar", None));
    }
    // Press, drag and let go, followed wherever the pointer goes once pressed.
    let (grab_len, grab_travel) = (len, travel);
    let drag = gpui::canvas(|_, _, _| (), move |b, _, window, _| {
        let k = zoom();
        let (y0, h) = (f32::from(b.origin.y) / k, f32::from(b.size.height) / k);
        let to = move |y: f32, grab: f32| {
            let t = ((y - y0 - grab) / (h - grab_len)).clamp(0.0, 1.0);
            SCROLL.with(|s| s.borrow().0.set_offset(point(z(0.0), z(-t * grab_travel))));
        };
        window.on_mouse_event(move |e: &gpui::MouseDownEvent, phase, window, _| {
            if phase != gpui::DispatchPhase::Bubble || e.button != gpui::MouseButton::Left || !b.contains(&e.position) {
                return;
            }
            let y = f32::from(e.position.y) / k;
            // On the stroke: hold it where it was taken; on the line: its middle jumps there.
            let grab = if y >= y0 + top && y <= y0 + top + grab_len { y - y0 - top } else { grab_len / 2.0 };
            DRAG.set(Some(grab));
            to(y, grab);
            window.refresh();
        });
        window.on_mouse_event(move |e: &gpui::MouseMoveEvent, _, window, _| {
            if let (Some(grab), true) = (DRAG.get(), e.dragging()) {
                to(f32::from(e.position.y) / k, grab);
                window.refresh();
            }
        });
        window.on_mouse_event(|_: &gpui::MouseUpEvent, _, _, _| DRAG.set(None));
    }).absolute().top_0().left_0().size_full();
    Some(bar.role(Role::ScrollBar).aria_label("Scroll the answer").child(drag).into_any_element())
}

thread_local! {
    /// Where the scrollbar's stroke was taken, from its top, while it's held.
    static DRAG: std::cell::Cell<Option<f32>> = const { std::cell::Cell::new(None) };
}

/// The scrollbar's stroke, `len` points: an ink ribbon pressed in at the top and lifted off,
/// frayed, at the bottom, printed through the riso screen.
fn scroll_stroke(len: f32, scale: f32) -> AnyElement {
    let (w, len) = (6.0, len.round());
    let plate = Plate { w, h: len, scale };
    let img = riso::cached(format!("scroll-stroke-{len}"), &plate, || {
        let line: Vec<[f32; 2]> = (0..=12).map(|i| {
            let t = i as f32 / 12.0;
            [w / 2.0 + 0.35 * (t * 5.0).sin(), 1.5 + t * (len - 5.0)]
        }).collect();
        let mask = plate.fill(&crate::settings_kit::ribbon(&line, 3.4, 0.55, 0.35, true).skia().unwrap());
        riso::print(&plate, ink::INK, 61, &mask, 0.85)
    });
    printed(w, len, &img)
}

/// Scrolls the answer `dy` points (down when positive), when it scrolls (↑ ↓ in the panel).
pub fn scroll_answer(p: &Panel, dy: f32) {
    let travel = natural_height(p) - viewport();
    if !(travel > 0.0) {
        return;
    }
    SCROLL.with(|s| {
        let s = s.borrow();
        let y = (-f32::from(s.0.offset().y) / zoom() + dy).clamp(0.0, travel);
        s.0.set_offset(point(z(0.0), z(-y)));
    });
}

/// How far the answer `p` was scrolled, in points (0 when it fit), so its copy fading out as the
/// next one comes in stays where it was being read.
fn scrolled(p: &Panel) -> f32 {
    if natural_height(p) <= MAX_BODY.get() + 0.5 {
        return 0.0;
    }
    SCROLL.with(|s| f32::from(s.borrow().0.offset().y) / zoom())
}

/// The answer's scroll position, kept while the panel shows the same thing: while it streams
/// (or the model wakes) the newest line stays in sight; a new tone or a finished answer starts
/// at the top.
fn answer_scroll(p: &Panel, selected: usize, l: &crate::interact::Live) -> ScrollHandle {
    SCROLL.with(|s| {
        let mut s = s.borrow_mut();
        let key = body_swap_key(p, selected);
        if s.1 != key {
            s.1 = key;
            s.0.set_offset(point(z(0.0), z(0.0)));
            // A new answer follows from the top, at rest.
            l.spring_reset("panel-scroll");
            if l.view.is_some() {
                l.spring("panel-scroll", 0.0, 0.16, 0.0);
            }
        }
        // Down to the last streamed line (not the bottom of the draft holding the height).
        let shown = match &p.phase {
            Phase::Generating(partial) => para_height(&plain(partial)),
            Phase::Preparing => natural_height(p),
            _ => 0.0,
        };
        let room = viewport();
        if shown > room {
            // Eased up a line at a time as the words arrive (snapped under Reduce Motion).
            let target = room - shown;
            let y = if l.view.is_some() {
                l.spring("panel-scroll", target, 0.16, 0.0).0
            } else {
                target
            };
            s.0.set_offset(point(z(0.0), z(y)));
        }
        s.0.clone()
    })
}

/// Caps oversized raw drafts to `MAX_DRAFT_GRAPHEMES` graphemes so a huge document waiting on
/// `TOO_LONG` never renders hundreds of unvirtualized rows on the main thread.
fn display_draft(s: &str) -> Cow<'_, str> {
    if s.len() <= MAX_DRAFT_GRAPHEMES {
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
pub fn paper_guess(text: &str, screen_h: f32) -> f32 {
    let draft = display_draft(text);
    CHROME + (para_height(&plain(&draft)) + LINE + LINE_GAP).min(max_body(screen_h))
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
    let wrapped = wrap_runs(&[(wrote, Ink::Plain)], tw, caption());
    let mut lines: Vec<String> = wrapped.into_iter().map(|line| line.into_iter().map(|(g, _)| g).collect()).collect();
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

/// How tall `content(p, ...)` lays out, all of it.
fn natural_height(p: &Panel) -> f32 {
    match &p.phase {
        Phase::Preparing => {
            let draft = display_draft(&p.original);
            para_height(&plain(&draft)) + 8.0 + 11.0 * MONO_LINE
        }
        // The draft holds the height while the answer streams in; an answer that runs past it
        // grows the paper a line at a time (Swift's `ZStack` is as tall as the taller of the two).
        Phase::Generating(partial) => {
            let draft = display_draft(&p.original);
            para_height(&plain(&draft)).min(MAX_BODY.get()).max(para_height(&plain(partial)))
        }
        Phase::Failed(_) => {
            let draft = display_draft(&p.original);
            para_height(&plain(&draft))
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

fn para_height(runs: &[(String, Ink)]) -> f32 {
    let n = wrap_runs(runs, text_w(), subtitle()).len();
    if n == 0 {
        0.0
    } else {
        n as f32 * LINE + (n - 1) as f32 * LINE_GAP
    }
}

/// Key for body cross-fade: changes on tone switch or phase boundary, never per streamed token.
fn body_swap_key(p: &Panel, selected: usize) -> String {
    match &p.phase {
        Phase::Preparing => format!("{selected}:prep"),
        Phase::Generating(_) => format!("{selected}:gen"),
        Phase::Done(a) => format!("{selected}:done:{}:{}", a.translated as u8, a.text),
        Phase::Failed(f) => format!("{selected}:fail:{}", f.note),
    }
}

// MARK: - The answer

#[derive(Clone, Copy, PartialEq)]
enum Ink {
    Plain,
    Struck,
    Added,
}

/// `resultText`: the diff inline, Iris's words marked, removed words struck, as runs.
fn runs(p: &Panel) -> Vec<(String, Ink)> {
    let Some(a) = p.answer() else { return vec![] };
    // `resultText`: plain when there's nothing to mark, for a translation, and when Settings ›
    // General › Show what changed is off.
    if a.verdict == Some(crate::model::Verdict::Unchanged) || a.translated || !crate::app::settings().show_changes {
        return vec![(a.text.clone(), Ink::Plain)];
    }
    let mut out = Vec::new();
    for (i, seg) in a.segments.iter().enumerate() {
        match seg {
            Seg::Same(s) => out.push((s.clone(), Ink::Plain)),
            Seg::Removed(s) => {
                if s.chars().all(char::is_whitespace) {
                    continue;
                }
                out.push((s.clone(), Ink::Struck));
                if matches!(a.segments.get(i + 1), Some(Seg::Added(_))) {
                    out.push((" ".into(), Ink::Plain));
                }
            }
            Seg::Added(s) => out.push((s.clone(), Ink::Added)),
        }
    }
    out
}

/// True when `g` is a CJK/ideographic grapheme that can wrap without surrounding spaces.
fn is_cjk_grapheme(g: &str) -> bool {
    let Some(c) = g.chars().next() else { return false };
    let cp = c as u32;
    (0x3040..=0x30FF).contains(&cp)
        || (0x3400..=0x4DBF).contains(&cp)
        || (0x4E00..=0x9FFF).contains(&cp)
        || (0xAC00..=0xD7A3).contains(&cp)
        || (0xF900..=0xFAFF).contains(&cp)
        || (0x20000..=0x2FA1F).contains(&cp)
}

fn is_ws_grapheme(g: &str) -> bool {
    !g.is_empty() && g.chars().all(char::is_whitespace)
}

/// Splits runs into grapheme clusters (normalizing `\r\n` and `\r` to `\n`) and wraps them to
/// `max_w` points in `ts`: fast fixed-column math for printable ASCII (preserving exact Core Text
/// mono line breaks while still bounding long space runs), and GPUI-shaped visual widths +
/// CJK/grapheme boundaries for non-ASCII, RTL, emoji ZWJ, and tabs.
fn wrap_runs(runs: &[(String, Ink)], max_w: f32, ts: Ts) -> Vec<Vec<(String, Ink)>> {
    let mut gs: Vec<(String, Ink)> = Vec::new();
    let mut ascii_mono = ts.mono;
    for (s, ink) in runs {
        for g in s.graphemes(true) {
            if g == "\r\n" || g == "\r" || g == "\n" {
                gs.push(("\n".into(), *ink));
            } else {
                if ascii_mono && (!g.is_ascii() || g == "\t") {
                    ascii_mono = false;
                }
                gs.push((g.to_string(), *ink));
            }
        }
    }
    if gs.is_empty() {
        return vec![];
    }

    if ascii_mono {
        let adv = ts.size * MONO_ADVANCE;
        let columns = (max_w / adv).floor().max(1.0) as usize;
        let mut lines = Vec::new();
        let mut start = 0;
        while start < gs.len() {
            let mut end = start;
            let mut last_break = None;
            let mut i = start;
            while i < gs.len() {
                if gs[i].0 == "\n" {
                    break;
                }
                let ws = is_ws_grapheme(&gs[i].0);
                // Allow a single trailing space to hang past the edge (matching Core Text),
                // but break long space-only runs so 80+ consecutive spaces never overflow.
                if (!ws && i - start + 1 > columns) || (ws && i - start >= columns + 1) {
                    break;
                }
                if ws && (i + 1 == gs.len() || !is_ws_grapheme(&gs[i + 1].0)) {
                    last_break = Some(i + 1);
                }
                i += 1;
            }
            if i >= gs.len() {
                end = gs.len();
            } else if gs[i].0 == "\n" {
                end = i;
            } else if let Some(b) = last_break {
                end = b;
            } else {
                end = end.max(i).max(start + 1);
            }
            lines.push(gs[start..end].to_vec());
            start = if end < gs.len() && gs[end].0 == "\n" { end + 1 } else { end };
        }
        return lines;
    }

    // Shaped / grapheme-safe wrapper for non-ASCII, CJK, Arabic RTL, emoji ZWJ, and tabs.
    let mut lines = Vec::new();
    let mut start = 0;
    let mut buf = String::new();
    while start < gs.len() {
        buf.clear();
        let mut last_break: Option<usize> = None;
        let mut i = start;
        let mut est_w = 0.0f32;
        let adv = ts.size * MONO_ADVANCE;
        while i < gs.len() {
            let g = gs[i].0.as_str();
            if g == "\n" {
                break;
            }
            let ws = is_ws_grapheme(g);
            buf.push_str(g);
            est_w += fallback_grapheme_w(g, adv);
            // Only invoke the platform shaper once the rough width approaches `max_w` (or on
            // wide/complex runs), keeping long multi-script lines fast and pixel-exact.
            let over = if est_w > max_w * 0.65 || g == "\t" {
                measured_w(ts, &buf) > max_w + 0.5
            } else {
                false
            };
            if over {
                if !ws || i - start >= 1 {
                    // Allow a single trailing space at the end of a wrapped line.
                    if ws && i > start && !is_ws_grapheme(&gs[i - 1].0) {
                        i += 1;
                        continue;
                    }
                    break;
                }
            }
            if ws && (i + 1 == gs.len() || !is_ws_grapheme(&gs[i + 1].0)) {
                last_break = Some(i + 1);
            } else if is_cjk_grapheme(g) {
                last_break = Some(i + 1);
            }
            i += 1;
        }
        let end = if i >= gs.len() {
            gs.len()
        } else if gs[i].0 == "\n" {
            i
        } else if let Some(b) = last_break {
            b
        } else {
            i.max(start + 1)
        };
        lines.push(gs[start..end].to_vec());
        start = if end < gs.len() && gs[end].0 == "\n" { end + 1 } else { end };
    }
    lines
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
fn paragraph(runs: &[(String, Ink)], color: Rgb8, scale: f32) -> Div {
    let tw = text_w();
    let adv = SUB * MONO_ADVANCE;
    let lines = wrap_runs(runs, tw, subtitle());
    let mut para = div().flex().flex_col().gap(z(LINE_GAP)).w(z(tw)).overflow_hidden();
    let mut markers: Vec<(usize, f32, f32)> = Vec::new();
    for (n, line) in lines.iter().enumerate() {
        let s: String = line.iter().map(|(g, _)| g.as_str()).collect();
        let ascii_fast = s.bytes().all(|b| (0x20..=0x7E).contains(&b));
        let mut highlights = Vec::new();
        let mut added_bytes = Vec::new();
        let mut byte = 0;
        let mut i = 0;
        while i < line.len() {
            let kind = line[i].1;
            let (start_col, start_byte) = (i, byte);
            while i < line.len() && line[i].1 == kind {
                byte += line[i].0.len();
                i += 1;
            }
            match kind {
                Ink::Struck => highlights.push((start_byte..byte, HighlightStyle {
                    color: Some(col(ink::ESPRESSO).into()),
                    strikethrough: Some(StrikethroughStyle { thickness: z(1.0), color: Some(col(ink::ESPRESSO).into()) }),
                    ..Default::default()
                })),
                Ink::Added => {
                    if ascii_fast {
                        let x0 = start_col as f32 * adv;
                        let x1 = i as f32 * adv;
                        markers.push((n, x0, x1));
                    } else {
                        added_bytes.push((start_byte, byte));
                    }
                }
                Ink::Plain => {}
            }
        }
        if !added_bytes.is_empty() {
            for (x0, x1) in shaped_marker_spans(&s, &added_bytes, tw) {
                markers.push((n, x0, x1));
            }
        }
        // Lines spaced out (`lineSpacing(5)`) sit on whole-point lines in SwiftUI: 17, not 16.2.
        para = para.child(styled(subtitle().line(LINE), color).child(StyledText::new(s).with_highlights(highlights)));
    }
    // The markers go first, behind the words.
    let mut with_markers = div().relative().w(z(tw));
    for (n, x0, x1) in markers {
        let x = x0 - 1.5;
        let y = n as f32 * (LINE + LINE_GAP) + 1.0;
        let (w, h) = ((x1 - x0) + 3.0, LINE - 2.0);
        if w > 0.5 {
            with_markers = with_markers.child(at(printed(w, h, &marker_tile(x, y, w, h, scale)), x, y));
        }
    }
    with_markers.child(para)
}

/// The pink behind Iris's words: a 96-point tile of the pink screen, laid from the text's
/// origin, at 62%.
fn marker_tile(x: f32, y: f32, w: f32, h: f32, scale: f32) -> Img {
    thread_local! { static TILE: Vec<Rgb8> = riso::screen(96, 96, ink::PINK, 31, 0.55, 0.6); }
    let plate = Plate { w, h, scale };
    // The screen repeats every 96 points vertically (`y` is always an integer line offset), so
    // reducing `y` modulo 96 yields identical pixels while keeping cache keys bounded across lines.
    let ym = y.rem_euclid(96.0);
    riso::cached(format!("mark-{x}-{ym}-{w}"), &plate, || {
        let (pw, ph) = plate.px();
        let mut out = vec![0u8; (pw * ph * 4) as usize];
        TILE.with(|tile| {
            for py in 0..ph {
                let ty = ((ym + (py as f32 + 0.5) / scale).floor() as i64).rem_euclid(96) as usize;
                for px_ in 0..pw {
                    let tx = ((x + (px_ as f32 + 0.5) / scale).floor() as i64).rem_euclid(96) as usize;
                    let c = tile[ty * 96 + tx];
                    let o = ((py * pw + px_) * 4) as usize;
                    out[o..o + 4].copy_from_slice(&[c.0, c.1, c.2, (0.62f32 * 255.0).round() as u8]);
                }
            }
        });
        out
    })
}

fn plain(s: &str) -> Vec<(String, Ink)> {
    vec![(s.to_string(), Ink::Plain)]
}

fn content(p: &Panel, scale: f32) -> Div {
    let tw = text_w();
    match &p.phase {
        Phase::Preparing => {
            let draft = display_draft(&p.original);
            div().flex().flex_col().gap(z(8.0))
                .child(paragraph(&plain(&draft), hue::I9, scale))
                .child(div().flex().flex_row().gap(z(6.0)).items_center().child(ink_dots(hue::I11, 4.0)).child(t("Loading the model…", caption(), hue::I11)))
        }
        Phase::Generating(partial) => {
            let draft = display_draft(&p.original);
            // The draft's height is held while the answer streams in (up to what the paper shows,
            // so a long draft leaves nothing blank to scroll into); once the answer runs past it,
            // the answer so far holds it (as `body_height` says).
            let held = para_height(&plain(&draft)).min(MAX_BODY.get());
            let shown = if partial.is_empty() {
                // `WaitingText`: breathe gently (1.0 ↔ 0.45 over 0.8 s each way) while waiting
                // for the first word; still in snapshots and under Reduce Motion.
                let waiting = paragraph(&plain(&draft), hue::I9, scale);
                if let Some(l) = crate::interact::get().filter(|l| l.view.is_some() && !l.reduce_motion && !crate::app::settings().light_mode_active()) {
                    let t = l.pulse_elapsed();
                    let wave = 0.5 + 0.5 * (std::f32::consts::PI * t / 0.8).cos();
                    waiting.opacity(0.45 + 0.55 * wave)
                } else {
                    waiting
                }
            } else {
                paragraph(&plain(partial), hue::I12, scale)
            };
            div().w(z(tw)).min_h(z(held)).child(shown)
        }
        Phase::Done(a) => {
            let mut c = div().flex().flex_col().gap(z(12.0)).child(paragraph(&runs(p), hue::I12, scale));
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
            paragraph(&plain(&draft), hue::I9, scale)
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
        // An app that isn't on this Mac gets Iris's own apps icon, faded (`AppIconView`).
        let icon = p.app_bundle.as_deref().map(|b| match (look.icon)(b) {
            Some(px_) => (px_, false),
            None => (riso::apps_icon(), true),
        });
        (lead, name, icon)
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
    let app_metrics = app.as_ref().map(|(_, name, icon)| {
        let fixed_part = tape_w(0.0, icon.is_some());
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
    if let (Some((lead, name, icon)), Some(w)) = (app, app_given) {
        let fixed_part = tape_w(0.0, icon.is_some());
        let shown = cut_middle(name, tape_ts, (w - fixed_part).max(8.0));
        let shown_w = measured_w(tape_ts, &shown);
        let icon_key = p.app_bundle.as_deref().unwrap_or(name);
        let tape = match &icon {
            Some((px_, faded)) => tape_label_keyed(&shown, icon_key, Some(px_), *faded, shown_w, scale),
            None => tape_label_keyed(&shown, icon_key, None, false, shown_w, scale),
        };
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


/// What VoiceOver reads for the answer: the text as it stands (or the draft and the note).
fn spoken(p: &Panel) -> String {
    match &p.phase {
        Phase::Done(a) => a.text.clone(),
        Phase::Generating(partial) if !partial.is_empty() => partial.clone(),
        _ => p.original.clone(),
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
            if *try_again { v.push("Command R to try again"); }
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
}
