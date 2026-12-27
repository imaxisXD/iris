//! Settings' controls as the pages use them: each one draws static when there's no live window
//! (`interact::get()` is none), and in the live window works and moves as its Swift counterpart.

use std::ops::Range;
use std::rc::Rc;

use gpui::{AnyElement, App, AvailableSpace, Bounds, Div, InteractiveElement, IntoElement, ParentElement, Pixels, Role, StatefulInteractiveElement, Styled, Toggled, accesskit, canvas, div, point, px, size};

use crate::parts::{self as kit, *};
use crate::pen::Pen;
use crate::riso::{self, Img, Rgb8, col, hue, ink};
use crate::interact::{self as live, Act, Curve, Interaction, Live, alpha, mix, pressable};

fn name(el: gpui::Stateful<Div>, role: Role, label: &str) -> gpui::Stateful<Div> {
    el.role(role).aria_label(label.to_string())
}

// MARK: - Switch

/// `TactileSwitch`: the snapshot's `kit::switch`, or live: a click flips it (`act`), the knob
/// slides on `DS.Motion.knob`, the slot takes the pink plate as it goes, squeezed to 0.96 while
/// held. `enabled` false: faded to 0.6 and does nothing (Swift's `.disabled`).
pub fn toggle(on: bool, title: &str, scale: f32, act: Act) -> AnyElement {
    toggle_if(on, title, scale, true, act)
}

/// Single canonical visual for Iris's `TactileSwitch` (`50 × 26` pt) at any knob position `k`
/// (`0.0` off … `1.0` on, may slightly overshoot on springs). Reused by both live `toggle_if`
/// switches and Setup's Accessibility spotlight so every switch across Iris prints identically.
pub fn toggle_visual(k: f32, scale: f32) -> Div {
    let (w, h) = (50.0, 26.0);
    let fade = k.clamp(0.0, 1.0);
    let mut knob = sized(20.0, 16.0)
        .child(at(hand_fill(65, 0.3, 20.0, 16.0, drop(0.22)), 0.0, 1.0));
    if fade < 0.999 {
        let crema = hand_printed(66, 0.35, 20.0, 16.0, ink::CREMA, 66, scale);
        knob = knob.child(at(if fade <= 0.001 { crema } else { faded(crema, 1.0 - fade).into_any_element() }, 0.0, 0.0));
    }
    if fade > 0.001 {
        let ink_k = hand_printed(66, 0.35, 20.0, 16.0, ink::INK, 66, scale);
        knob = knob.child(at(if fade >= 0.999 { ink_k } else { faded(ink_k, fade).into_any_element() }, 0.0, 0.0));
    }
    let knob = knob.child(at(hand_outline(67, 0.35, 1.5, 20.0, 16.0, col(hue::I12), 1.2), 0.0, 0.0));
    let mut box_ = sized(w, h);
    if fade < 0.999 {
        let off = hand_fill(61, 0.4, w, h, col(hue::I3));
        box_ = box_.child(at(if fade <= 0.001 { off } else { faded(off, 1.0 - fade).into_any_element() }, -0.8, -0.5));
    }
    if fade > 0.001 {
        let on = hand_printed(61, 0.4, w, h, ink::PINK, 61, scale);
        box_ = box_.child(at(if fade >= 0.999 { on } else { faded(on, fade).into_any_element() }, -0.8, -0.5));
    }
    box_.child(at(hand_outline(63, 0.45, 2.0, w, h, col(hue::I12), 1.2), 0.0, 0.0))
        .child(at(knob, 4.0 + (w - 28.0) * k, 5.0))
}

pub fn toggle_if(on: bool, title: &str, scale: f32, enabled: bool, act: Act) -> AnyElement {
    let l = live::get().unwrap_or_else(Live::still);
    let id = format!("switch-{title}");
    let k = l.track(&format!("{id}-knob"), on as u8 as f32, Curve::KNOB);
    let (w, h) = (50.0, 26.0);
    let el = pressable(&l, &id, w, h, 0.96, enabled.then_some(act), move |_| {
        toggle_visual(k, scale).into_any_element()
    });
    let el = name(el, Role::Switch, title).aria_toggled(if on { Toggled::True } else { Toggled::False });
    faded(el, if enabled { 1.0 } else { 0.6 }).into_any_element()
}

// MARK: - Ink choice

/// `InkChoice`: the snapshot's `kit::ink_choice`, or live: each tab a button (squeezed to 0.97),
/// the pink brushstroke lifting from the old tab and painting itself across the chosen one in
/// lockstep with the brush/mono label cross-fade; a tab under the pointer darkens to i12.
///
/// `side`: where it stands on its page. At the right edge (`Side::Right`) its last word ends on the line
/// the rules, switches and dropdowns end on.
pub fn choice(labels: &[&str], selected: usize, title: &str, side: Side, scale: f32, pick: impl Fn(usize) -> Act) -> AnyElement {
    let l = live::get().unwrap_or_else(Live::still);
    let tab_h = line_box(23.0, BRUSH_LINE).max(line_box(12.5, MONO_LINE) + 4.0);
    let id = format!("choice-{title}");
    let marker = tone_marker_live_gap(&l, &id, labels, selected, 18.0, side, scale);
    let mut tabs = row().gap(z(18.0));
    for (i, label) in labels.iter().enumerate() {
        let tw_ = brush_w(label, 23.0).max(mono_w(label, 12.5, -0.12));
        let chosen = i == selected;
        let tab_id = format!("{title}-{i}");
        let curve = if l.reduce_motion { Curve::FAST } else { Curve::Ease(0.21) };
        let chosen_k = l.track(&format!("choice-sel-{title}-{i}"), chosen as u8 as f32, curve);
        let label_s = label.to_string();
        let el = pressable(&l, &tab_id, tw_, tab_h, 0.97, Some(pick(i)), move |hover| {
            tone_tab_blend_at(&label_s, chosen_k, hover, side).into_any_element()
        });
        tabs = tabs.child(el.role(Role::Tab).aria_label(label.to_string()).aria_selected(chosen));
    }
    let c = sized(kit::ink_choice_w(labels), tab_h)
        .child(marker)
        .child(at(tabs, 0.0, 0.0));
    kit::named(c, title, Role::TabList, title).into_any_element()
}

/// The pen circle in front of each choice of `choice_marked`, and the room after it.
const MARK: (f32, f32) = (17.0, 8.0);
const MARKED_GAP: f32 = 24.0;

/// How wide `choice_marked` is.
pub fn choice_marked_w(labels: &[&str]) -> f32 {
    labels.iter().map(|l| MARK.0 + MARK.1 + tone_tab_size(l).0).sum::<f32>() + MARKED_GAP * labels.len().saturating_sub(1) as f32
}

/// `choice` where it has to be plain at a glance that both can be pressed: a pen circle in front
/// of each, pink with a tick in the chosen one, empty in the others. Pointed at, the circle
/// grows a little and the tick starts to draw itself.
pub fn choice_marked(labels: &[&str], selected: usize, title: &str, scale: f32, pick: impl Fn(usize) -> Act) -> AnyElement {
    let l = live::get().unwrap_or_else(Live::still);
    let id = format!("choice-{title}");
    let before = MARK.0 + MARK.1;
    let marker = tone_marker_live_gap(&l, &id, labels, selected, MARKED_GAP + before, Side::Left, scale);
    let tab_h = tone_tab_size(labels.first().copied().unwrap_or("")).1;
    let mut tabs = row().gap(z(MARKED_GAP));
    for (i, label) in labels.iter().enumerate() {
        let chosen = i == selected;
        let curve = if l.reduce_motion { Curve::FAST } else { Curve::Ease(0.21) };
        let k = l.track(&format!("choice-sel-{title}-{i}"), chosen as u8 as f32, curve);
        let (words, still) = (label.to_string(), l.reduce_motion);
        let el = pressable(&l, &format!("{title}-{i}"), before + tone_tab_size(label).0, tab_h, 0.97, Some(pick(i)), move |hover| {
            sized(before, tab_h)
                .child({
                    let grown = 1.0 + if still { 0.0 } else { 0.14 * hover };
                    let off = MARK.0 * (grown - 1.0) / 2.0;
                    at(with_zoom(zoom() * grown, || choice_mark(i as i64, k, hover, still, scale)), -off, tab_h - MARK.0 - 4.5 - off)
                })
                .child(at(tone_tab_blend(&words, k, hover), before, 0.0))
                .into_any_element()
        });
        tabs = tabs.child(el.cursor_pointer().role(Role::Tab).aria_label(label.to_string()).aria_selected(chosen));
    }
    let c = sized(choice_marked_w(labels), tab_h).child(at(marker, before, 0.0)).child(at(tabs, 0.0, 0.0));
    kit::named(c, title, Role::TabList, title).into_any_element()
}

fn choice_mark(seed: i64, chosen: f32, hover: f32, still: bool, scale: f32) -> Div {
    let s = MARK.0;
    let ring = move || {
        let points: Vec<[f32; 2]> = (0..9).map(|i| {
            let a = i as f32 / 9.0 * std::f32::consts::TAU;
            let r = s / 2.0 - 1.0 + ((seed * 5 + i) as f32 * 2.3).sin() * 0.28;
            [s / 2.0 + a.cos() * r, s / 2.0 + a.sin() * r]
        }).collect();
        let mut p = Pen::catmull_rom(&points, true);
        p.z();
        p
    };
    let mut e = sized(s, s);
    // Pointed at but not chosen: a light wash of the pink, and the tick begun.
    let wash = chosen.max(hover * 0.34);
    let begun = chosen.max(hover * 0.42);
    if wash > 0.001 {
        let plate = riso::Plate { w: s, h: s, scale };
        let pink = riso::cached(format!("choice-mark-{seed}"), &plate, || riso::print(&plate, ink::PINK, 31 + seed, &plate.fill(&ring().skia().unwrap()), 1.0));
        e = e.child(at(div().opacity(wash).child(printed(s, s, &pink)), -1.0, -0.6));
    }
    e = e.child(at(drawn(s, s, ring(), Some(1.5), col(live::mix(hue::I10, hue::I12, chosen.max(hover)))), 0.0, 0.0));
    if begun > 0.001 {
        let tick = drawn(13.0, 11.0, tick_trim(13.0, 11.0, if still { 1.0 } else { begun }), Some(2.2), col(hue::I12));
        e = e.child(at(faded(tick, if still { begun } else { begun.max(hover * 0.55) }), 4.5, 0.5));
    }
    e
}

// MARK: - Dropdown

/// The dropdown's hand chevron, turned `turn` of a half turn about its middle (it flips while
/// its menu is open, on `DS.Motion.fast`).
fn chevron(turn: f32) -> Pen {
    let (cx, cy) = (4.5, 2.5);
    let a = turn * std::f32::consts::PI;
    let (s, c) = a.sin_cos();
    let r = |x: f32, y: f32| (cx + (x - cx) * c - (y - cy) * s, cy + (x - cx) * s + (y - cy) * c);
    let mut p = Pen::new();
    let (x0, y0) = r(0.0, 0.0);
    let (qx, qy) = r(4.5 * 0.9, 2.5 * 1.2);
    let (x1, y1) = r(4.5, 5.0);
    let (x2, y2) = r(9.0, 0.5);
    p.m(x0, y0);
    p.q(qx, qy, x1, y1);
    p.l(x2, y2);
    p
}

/// `Dropdown`: a value in a field, so it wears the text field's grey well (`WellField`), with
/// pink only on the small printed cap that holds its chevron; a click opens Iris's own printed
/// `MenuList` (`menu_panel`) under it with the current choice in Caveat Brush over a pink marker.
/// Hover or open deepens the well and slides the cap's pink further off register; pressed snaps
/// it back into register.
pub fn menu(options: Vec<String>, selected: usize, icon: Option<&Img>, w: f32, pick: impl Fn(usize, &mut App) + 'static) -> AnyElement {
    let id = format!("dropdown-{}", options.join("|"));
    menu_id(&id, options, selected, icon, w, pick)
}

/// `menu` with its own id, for dropdowns that offer the same choices (one per app).
pub fn menu_id(id: &str, options: Vec<String>, selected: usize, icon: Option<&Img>, w: f32, pick: impl Fn(usize, &mut App) + 'static) -> AnyElement {
    let w = menu_fit_w(&options, icon.is_some(), w);
    let label = options.get(selected).cloned().unwrap_or_default();
    let l = live::get().unwrap_or_else(Live::still);
    let scale = l.scale;
    let id = id.to_string();
    let open = l.is_open(&id);
    let turn = l.track(&format!("{id}-chev"), open as u8 as f32, Curve::FAST);
    let press = l.press(&id);
    let h = 32.0;
    let icon = icon.cloned();
    let lb = label.clone();
    let pick = Rc::new(pick);
    let act = {
        let (l, id, options) = (l.clone(), id.clone(), options.clone());
        live::act(move |window, cx| {
            let pick = pick.clone();
            let items = options.iter().map(crate::menu_panel::Item::plain).collect();
            crate::menu_panel::open(&l, &id, items, Some(selected), w + 4.0, window, cx, move |i, cx| pick(i, cx));
        })
    };
    let el = pressable(&l, &id, w, h, 0.97, Some(act), move |hover| {
        oat_dropdown_face(&lb, icon.as_ref(), w, h, hover, press, open, turn, l.reduce_motion, scale).into_any_element()
    });
    let el = el.child(live::bounds_marker(&l, &id));
    name(el, Role::ComboBox, &label).into_any_element()
}

/// How wide a dropdown draws: `min_w`, or wider so its longest choice (a tone named to the
/// 20-character cap, say) fits whole between the well's left edge and the pink cap, never under it.
pub fn menu_fit_w(options: &[String], icon: bool, min_w: f32) -> f32 {
    let cap = 32.0 - 8.0;
    // `oat_dropdown_face`: left pad, the icon and its gap, the value, a gap, then the pink cap
    // (the chevron sits on it) and the paper right of it.
    let chrome = 10.0 + if icon { 20.0 - 2.0 + 8.0 } else { 0.0 } + 8.0 + cap + 4.0;
    let longest = options.iter().map(|o| kit::mono_w(o, 12.5, -0.12)).fold(0.0, f32::max);
    min_w.max((longest + chrome).ceil())
}

/// Draws the dropdown's trigger (used by live `menu_id` and static `--scene dropdowns`): the text
/// field's grey well (i3, i4 hovered or open), the value in ink, and at the right a small pink cap
/// printed off register under its own pen edge, holding the hand chevron.
#[allow(clippy::too_many_arguments)]
pub fn oat_dropdown_face(
    label: &str,
    icon: Option<&Img>,
    w: f32,
    h: f32,
    hover: f32,
    pressed: f32,
    open: bool,
    turn: f32,
    reduce_motion: bool,
    scale: f32,
) -> Div {
    let active = if open || (reduce_motion && pressed > 0.5) { 1.0 } else { hover };
    let cap = h - 8.0;
    let (cx, cy) = (w - cap - 4.0, 4.0);
    // The cap's pink lands up and left of its pen edge; further when hovered or open, back in
    // register while pressed (Reduce Motion: it stays where it is, the well deepens instead).
    let lift = if reduce_motion { 1.0 } else { 1.0 - pressed };
    let off = (0.8 + 0.5 * active) * lift;

    let mut inner = row().w(z(w)).h(z(h)).pl(z(10.0)).pr(z(4.0 + (cap - 9.0) / 2.0)).gap(z(8.0)).items_center();
    if let Some(i) = icon {
        inner = inner.child(div().flex_none().ml(z(-2.0)).child(printed(20.0, 20.0, i)));
    }
    inner = inner
        .child(t(label.to_string(), body().tracked(-0.12), hue::I12))
        .child(grow())
        .child(drawn(9.0, 5.0, chevron(turn), Some(1.6), col(hue::I12)));

    sized(w, h)
        .child(at(hand_fill(81, 0.4, w, h, col(mix(hue::I3, hue::I4, active))), 0.0, 0.0))
        .child(at(hand_printed(91, 0.35, cap, cap, ink::PINK, 91, scale), cx - off, cy - off * 0.6))
        .child(at(hand_outline(93, 0.35, 1.5, cap, cap, col(hue::I12), 1.2), cx, cy))
        .child(at(inner, 0.0, 0.0))
}

// MARK: - Washes

/// `penWash`: the rail's hover wash (i3), fading in place; `current` holds it two steps up (i4).
pub fn wash(seed: i64, w: f32, h: f32, hover: f32, current: bool) -> AnyElement {
    if current {
        hand_fill(seed, 0.5, w, h, col(hue::I4))
    } else if hover > 0.001 {
        hand_fill(seed, 0.5, w, h, alpha(col(hue::I3), hover))
    } else {
        sized(w, h).into_any_element()
    }
}

/// `TableRow`: the snapshot's `kit::table_row`, or live: its own hover wash (`penWash`, seed
/// `211 + seed × 37`) fading in under the pointer on `DS.easeOut`, at `dim` (a hidden tone's
/// row is at half).
pub fn table_row(id: &str, content: Div, last: bool, seed: i64, w: f32, dim: f32) -> AnyElement {
    let r = kit::table_row(content, last, seed, w);
    let Some(l) = live::get() else { return r.into_any_element() };
    let hv = l.hover(id);
    let mut row_el = div().flex_none().relative().w(z(w)).h(z(kit::ROW_H));
    if hv * dim > 0.001 {
        row_el = row_el.child(at(hand_fill(211 + seed * 37, 0.5, w, kit::ROW_H, alpha(col(hue::I3), hv * dim)), 0.0, 0.0));
    }
    row_el
        .child(at(r, 0.0, 0.0))
        .id(gpui::SharedString::from(format!("row-{id}")))
        .on_hover(l.hover_handler(id, None))
        .into_any_element()
}

/// Rows drawn past each edge of the window, so one is there before it comes into view.
const ROWS_AROUND: usize = 2;

/// Which of `n` rows, `pitch` tall from `top` down, have something between `from` and `to`, when
/// what a row holds can hang `hang` out of it both ways.
fn rows_in_view(n: usize, top: f32, pitch: f32, from: f32, to: f32, hang: f32) -> Range<usize> {
    if to <= from || pitch <= 0.0 {
        return 0..0;
    }
    let row = |y: f32| ((y - top) / pitch).clamp(0.0, n as f32);
    let first = (row(from - hang).floor() as usize).saturating_sub(ROWS_AROUND);
    let last = (row(to + hang).ceil() as usize + ROWS_AROUND).min(n);
    first..last
}

/// A list of `n` `table_row`s as long as anyone cares to make it: only the rows in the window are
/// built, so a redraw costs the same however many there are. It picks them once the page is laid
/// out and it knows where it stands, so no first frame, scroll or resize can catch it out. `hang`:
/// how far a row's words can stand out of it above and below. `heard`: a row's button as VoiceOver
/// reads it, for the rows that aren't drawn.
#[allow(clippy::too_many_arguments)]
pub fn table_rows(id: &'static str, n: usize, w: f32, hang: f32, scale: f32, row: impl Fn(usize) -> AnyElement + 'static, heard: impl Fn(usize) -> String + 'static) -> AnyElement {
    let (live, k) = (live::get(), zoom());
    // A row's height on whole pixels, as GPUI lays it out (37.6 points at 125%), or they'd drift.
    let pitch = ((kit::ROW_H * k * scale - 0.5).ceil() / scale).max(1.0);
    let heard = Rc::new(heard);
    canvas(move |b, window, cx| {
        let view = window.content_mask().bounds;
        let drawn = rows_in_view(n, b.top().into(), pitch, view.top().into(), view.bottom().into(), hang * k);
        let build = || with_zoom(k, || drawn.clone().map(&row).collect::<Vec<_>>());
        let rows = match &live {
            Some(l) => live::build_later(l, id, window, build),
            None => build(),
        };
        let unseen = |side: &str, rows: Range<usize>| (window.is_a11y_active() && !rows.is_empty())
            .then(|| unseen_rows(format!("{id}-{side}"), rows, b, pitch, scale, heard.clone()));
        let mut list = column().w(b.size.width)
            .children(unseen("above", 0..drawn.start)).children(rows).children(unseen("below", drawn.end..n))
            .into_any_element();
        let top = b.top() + px(pitch * drawn.start as f32);
        list.prepaint_as_root(point(b.left(), top), size(AvailableSpace::Definite(b.size.width), AvailableSpace::MaxContent), window, cx);
        list
    }, |_, mut list, window, cx| list.paint(window, cx))
    .flex_none().w(z(w)).h(px(pitch * n as f32)).into_any_element()
}

/// Rows of a `table_rows` that aren't drawn, as VoiceOver hears them: each its button's name, where
/// it would be. `all`: the whole list's place in the window.
fn unseen_rows(id: String, rows: Range<usize>, all: Bounds<Pixels>, pitch: f32, scale: f32, heard: Rc<dyn Fn(usize) -> String>) -> AnyElement {
    let on_screen = move |v: f32| f64::from(v * scale);
    let (left, right) = (on_screen(all.left().into()), on_screen(all.right().into()));
    div().flex_none().h(px(0.0)).id(gpui::SharedString::from(id)).role(Role::Group)
        .a11y_synthetic_children(move |tree| for i in rows {
            let top = f32::from(all.top()) + pitch * i as f32;
            let mut button = accesskit::Node::new(Role::Button);
            button.set_label(heard(i));
            button.set_bounds(accesskit::Rect { x0: left, y0: on_screen(top), x1: right, y1: on_screen(top + pitch) });
            tree.push_child(tree.synthetic_node_id(i), button);
        })
        .into_any_element()
}

// MARK: - Buttons

fn seed_of(title: &str) -> i64 {
    riso::str_seed(title, 17)
}

/// `TactileButton(role: .secondary)`, as Settings uses it (`plus`: led by a pen plus).
pub fn secondary(title: &str, plus: bool, h: f32, enabled: bool, scale: f32, act: Act) -> (AnyElement, f32) {
    let mut b = Button::secondary(title).enabled(enabled);
    if plus {
        b = b.icon("plus");
    }
    if h < 30.0 {
        b = b.compact();
    }
    button(&b, scale, act)
}

/// `TactileButton(role: .primary)`, as Settings uses it.
pub fn primary(title: &str, plus: bool, enabled: bool, scale: f32, act: Act) -> (AnyElement, f32) {
    let mut b = Button::primary(title).enabled(enabled);
    if plus {
        b = b.icon("plus");
    }
    button(&b, scale, act)
}

/// `ActionMenuButton`: a button that opens Iris's printed `MenuList` of `items()` under it
/// (asked for when pressed, so the list is fresh) and hands the pick to `pick`. Returns it with
/// its width.
pub fn menu_button(b: &Button, scale: f32, items: impl Fn() -> Vec<crate::menu_panel::Item> + 'static, pick: impl Fn(usize, &mut App) + 'static) -> (AnyElement, f32) {
    let l = live::get().unwrap_or_else(Live::still);
    let id = format!("menu-{}", b.key());
    let (items, pick) = (Rc::new(items), Rc::new(pick));
    let mut b = b.clone();
    b.open = l.is_open(&id);
    let act = {
        let (l, id) = (l.clone(), id.clone());
        live::act(move |window, cx| {
            let pick = pick.clone();
            crate::menu_panel::open(&l, &id, items(), None, 240.0, window, cx, move |i, cx| pick(i, cx));
        })
    };
    let (el, w) = button(&b, scale, act);
    let el = div().flex_none().relative().child(el).child(live::bounds_marker(&l, &id)).into_any_element();
    (el, w)
}

/// `IconButton` live: a pen glyph, its wash (seed 23) and ink (i10 → i12) under the pointer,
/// squeezed to 0.92 while held; faded to 0.4 and inert when it can't act.
pub fn icon_button(symbol: &str, enabled: bool, label: &str, act: Act) -> AnyElement {
    let l = live::get().unwrap_or_else(Live::still);
    let id = format!("icon-{label}");
    let sym = symbol.to_string();
    let el = pressable(&l, &id, 22.0, 22.0, 0.92, enabled.then_some(act), move |hover| {
        let hover = if enabled { hover } else { 0.0 };
        let mut b = sized(22.0, 22.0);
        if hover > 0.001 {
            b = b.child(at(hand_fill(23, 0.5, 22.0, 22.0, alpha(col(hue::I3), hover)), 0.0, 0.0));
        }
        b.child(at(drawn(11.0, 11.0, kit::pen_glyph(&sym, 11.0), Some(1.6), col(mix(hue::I10, hue::I12, hover))), 5.5, 5.5))
            .into_any_element()
    });
    faded(name(el, Role::Button, label), if enabled { 1.0 } else { 0.4 }).into_any_element()
}

/// The tick drawn `frac` of its length (SwiftUI's `.trim(from: 0, to:)`).
fn tick_trim(w: f32, h: f32, frac: f32) -> Pen {
    let quad = |a: (f32, f32), c: (f32, f32), b: (f32, f32), t: f32| {
        let u = 1.0 - t;
        (u * u * a.0 + 2.0 * u * t * c.0 + t * t * b.0, u * u * a.1 + 2.0 * u * t * c.1 + t * t * b.1)
    };
    let (p0, c0, p1) = ((0.0, h * 0.55), (w * 0.2, h * 0.75), (w * 0.36, h));
    let (c1, p2) = ((w * 0.55, h * 0.35), (w, 0.0));
    let mut pts: Vec<(f32, f32)> = (0..=16).map(|i| quad(p0, c0, p1, i as f32 / 16.0)).collect();
    pts.extend((1..=16).map(|i| quad(p1, c1, p2, i as f32 / 16.0)));
    let lens: Vec<f32> = pts.windows(2).map(|s| (s[1].0 - s[0].0).hypot(s[1].1 - s[0].1)).collect();
    let total: f32 = lens.iter().sum();
    let mut left = total * frac.clamp(0.0, 1.0);
    let mut p = Pen::new();
    p.m(pts[0].0, pts[0].1);
    for (i, len) in lens.iter().enumerate() {
        if left <= 0.0 {
            break;
        }
        let k = (left / len).min(1.0);
        let (a, b) = (pts[i], pts[i + 1]);
        p.l(a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k);
        left -= len;
    }
    p
}

/// `TactileCheckbox` live: a click flips it; the tick draws itself in and pops from 0.9 on
/// `DS.easeOut`, the pink plate swapping with it; squeezed to 0.92 while held. `alpha` fades a
/// disabled or hidden row's box, each layer on its own, as the snapshot does.
pub fn checkbox(on: bool, a: f32, label: &str, scale: f32, act: Option<Act>) -> AnyElement {
    let l = live::get().unwrap_or_else(Live::still);
    let id = format!("check-{label}");
    let k = l.track(&format!("{id}-tick"), on as u8 as f32, Curve::FAST);
    let still = l.reduce_motion;
    let s = 18.0;
    let el = pressable(&l, &id, s, s, 0.92, act, move |_| {
        let face = if on { hand_printed(23, 0.35, s, s, ink::PINK, 23, scale) } else { hand_fill(23, 0.35, s, s, col(hue::I3)) };
        let mut b = sized(s, s)
            .child(at(faded(face, a), -0.8, -0.5))
            .child(at(faded(hand_outline(24, 0.4, 2.0, s, s, col(hue::I12), 1.2), a), 0.0, 0.0));
        if k > 0.001 {
            let trim = if still { 1.0 } else { k };
            let pop = if still { 1.0 } else { 0.9 + 0.1 * k };
            let (tw, th) = (15.0 * pop, 14.0 * pop);
            let tick = with_zoom(zoom() * pop, || drawn(15.0, 14.0, tick_trim(15.0, 14.0, trim), Some(2.2), col(hue::I12)));
            b = b.child(at(faded(tick, a * k), 4.0 + (15.0 - tw) / 2.0, -0.5 + (14.0 - th) / 2.0));
        }
        b.into_any_element()
    });
    name(el, Role::CheckBox, label).aria_toggled(if on { Toggled::True } else { Toggled::False }).into_any_element()
}

/// `CrossOutButton` live: the small red brush X and the word in the red pen, its wash fading in
/// under the pointer (and `on_hover` told, so the page can cross out what would go); squeezed
/// to 0.97 while held. Always asks first (`act` opens the confirm).
pub fn cross_out(title: &str, id: &str, scale: f32, on_hover: Rc<dyn Fn(bool, &mut App)>, act: Act) -> AnyElement {
    let l = live::get().unwrap_or_else(Live::still);
    let w = 6.0 + 15.0 + 7.0 + mono_w(title, 12.5, -0.12) + 6.0;
    let h = 25.0;
    let x = crate::toast::dry_brush_x_img(ink::RED, 2, 0.17, 0.0, 15.0, 15.0, scale);
    let ts = title.to_string();
    let seed = title.chars().count() as i64 * 5 + 1;
    let el = live::pressable_hearing(&l, id, w, h, 0.97, Some(act), Some(on_hover), move |hover| {
        let mut b = sized(w, h);
        if hover > 0.001 {
            b = b.child(at(hand_fill(seed, 0.5, w, h, alpha(col(hue::I3), hover)), 0.0, 0.0));
        }
        b.child(at(row().h(z(h)).px(z(6.0)).gap(z(7.0)).items_center().child(printed(15.0, 15.0, &x))
                .child(t(ts.clone(), body().tracked(-0.12), hue::RED_TEXT)), 0.0, 0.0))
            .into_any_element()
    });
    name(el, Role::Button, title).into_any_element()
}

/// `open_url`, and then `then` with whether the browser took it. Windows never tells, so there only
/// a program that couldn't start counts as no.
pub fn open_url_then(url: &str, cx: &mut App, then: impl FnOnce(bool, &mut App) + 'static) {
    let on_its_way = hand_to_browser(url);
    let taken = cx.background_executor().spawn(async move { on_its_way.taken() });
    cx.spawn(async move |cx| {
        let taken = taken.await;
        cx.update(|cx| then(taken, cx));
    })
    .detach();
}

/// Opens `url` in the browser (`NSWorkspace.open`). Under test (`IRIS_CONTROL`) nothing opens on
/// anyone's screen: the address is written to `<home>/opened.log` instead.
pub fn open_url(url: &str) {
    let on_its_way = hand_to_browser(url);
    if let OnItsWay::Asked(_) = on_its_way {
        std::thread::spawn(move || on_its_way.taken());
    }
}

/// The program that takes an address to the browser, started.
enum OnItsWay {
    Asked(std::process::Child),
    /// A test's: nothing was started.
    Done(bool),
}

impl OnItsWay {
    fn taken(self) -> bool {
        let error = match self {
            OnItsWay::Done(taken) => return taken,
            OnItsWay::Asked(mut child) => match child.wait() {
                Ok(ended) if ended.success() || cfg!(windows) => return true,
                Ok(ended) => ended.code(),
                Err(e) => e.raw_os_error(),
            },
        };
        crate::record::say(crate::record::Line::PageNotOpened { error });
        false
    }
}

fn hand_to_browser(url: &str) -> OnItsWay {
    #[cfg(test)]
    return OnItsWay::Done(opened_in_tests(url));
    #[cfg(not(test))]
    {
        if crate::textbridge::under_test() {
            use std::io::Write;
            eprintln!("open: {url}");
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(crate::store::home().join("opened.log")) {
                writeln!(f, "{url}").ok(); // dropped: a test's own list, which the test then finds short
            }
            return OnItsWay::Done(true);
        }
        match start_browser(url) {
            Ok(child) => OnItsWay::Asked(child),
            Err(e) => {
                crate::record::say(crate::record::Line::PageNotOpened { error: e.raw_os_error() });
                OnItsWay::Done(false)
            }
        }
    }
}

#[cfg(all(not(test), not(windows)))]
fn start_browser(url: &str) -> std::io::Result<std::process::Child> {
    std::process::Command::new("/usr/bin/open").arg(url).spawn()
}

#[cfg(all(not(test), windows))]
fn start_browser(url: &str) -> std::io::Result<std::process::Child> {
    use std::os::windows::process::CommandExt;
    // Only pass http(s) URLs to ShellExecute/FileProtocolHandler so unexpected schemes can't launch executables.
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    std::process::Command::new("rundll32.exe").args(["url.dll,FileProtocolHandler", url]).creation_flags(0x0800_0000).spawn()
}

#[cfg(test)]
thread_local! {
    /// The addresses a test opened, and whether the next one fails.
    pub static OPENED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(vec![]) };
    pub static OPENING_FAILS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
fn opened_in_tests(url: &str) -> bool {
    if OPENING_FAILS.with(|f| f.get()) {
        return false;
    }
    OPENED.with(|o| o.borrow_mut().push(url.into()));
    true
}

// MARK: - TactileButton, one for every surface

/// Which button (`ButtonRole`): one primary per surface, everything else secondary, ghost for
/// tertiary actions inside a form, the red final yes only in a confirm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Primary,
    Secondary,
    Ghost,
    #[cfg(feature = "tooling")]
    DestructiveConfirm,
}

/// A `TactileButton`: its words and what it carries besides.
#[derive(Clone, Debug)]
pub struct Button {
    pub title: String,
    pub kind: Kind,
    /// A pen glyph before the words ("plus", "arrow.down").
    pub icon: Option<&'static str>,
    /// Keys drawn in the button's own ink ("↵", "⌘C").
    pub key_chip: Option<String>,
    /// Those keys do something else for now (Tab has gone to another button): they fade back, and
    /// the button keeps its width.
    pub key_waits: bool,
    /// 26 points tall instead of 32.
    pub compact: bool,
    pub enabled: bool,
    /// The label swaps to ink dots and an "-ing…" verb.
    pub loading: bool,
    /// The widest label it shows, so it keeps one width as its label swaps.
    pub reserve: Option<String>,
    /// What VoiceOver says, when it isn't the title ("Use lighter").
    pub label: Option<String>,
    /// Tells two buttons with the same words apart (their hover and press are their own).
    pub id: Option<String>,
    /// Placed over a sky-blue `ScreenPlate` (Settings › Model & memory): deepens the drop shadow.
    pub on_sky: bool,
    /// Action menu attached to this button is currently open (holds the hovered stroke).
    pub open: bool,
}

impl Button {
    pub fn new(title: impl Into<String>, kind: Kind) -> Button {
        Button {
            title: title.into(),
            kind,
            icon: None,
            key_chip: None,
            key_waits: false,
            compact: false,
            enabled: true,
            loading: false,
            reserve: None,
            label: None,
            id: None,
            on_sky: false,
            open: false,
        }
    }
    pub fn primary(title: impl Into<String>) -> Button {
        Button::new(title, Kind::Primary)
    }
    pub fn secondary(title: impl Into<String>) -> Button {
        Button::new(title, Kind::Secondary)
    }
    pub fn ghost(title: impl Into<String>) -> Button {
        Button::new(title, Kind::Ghost)
    }
    pub fn on_sky(mut self) -> Self {
        self.on_sky = true;
        self
    }
    pub fn icon(mut self, name: &'static str) -> Button {
        self.icon = Some(name);
        self
    }
    pub fn key_chip(mut self, keys: impl Into<String>) -> Button {
        self.key_chip = Some(keys.into());
        self
    }
    pub fn key_waits(mut self, waits: bool) -> Button {
        self.key_waits = waits;
        self
    }
    pub fn compact(mut self) -> Button {
        self.compact = true;
        self
    }
    pub fn enabled(mut self, on: bool) -> Button {
        self.enabled = on;
        self
    }
    pub fn loading(mut self, on: bool) -> Button {
        self.loading = on;
        self
    }
    pub fn reserve(mut self, widest: impl Into<String>) -> Button {
        self.reserve = Some(widest.into());
        self
    }
    pub fn label(mut self, label: impl Into<String>) -> Button {
        self.label = Some(label.into());
        self
    }
    pub fn id(mut self, id: impl Into<String>) -> Button {
        self.id = Some(id.into());
        self
    }

    fn key(&self) -> String {
        self.id.clone().unwrap_or_else(|| format!("{:?}-{}", self.kind, self.title))
    }
    pub fn height(&self) -> f32 {
        if self.compact { 26.0 } else { 32.0 }
    }
    /// Brushed buttons (primary and secondary) keep 6 more points each side for the stroke's
    /// blunt landing and ragged lift.
    fn brushed(&self) -> bool {
        matches!(self.kind, Kind::Primary | Kind::Secondary)
    }
    fn lead(&self) -> f32 {
        (if self.icon.is_some() { 10.0 } else { 12.0 }) + if self.brushed() { 6.0 } else { 0.0 }
    }
    fn trail(&self) -> f32 {
        12.0 + if self.brushed() { 6.0 } else { 0.0 }
    }
    /// SwiftUI gives fixed-size words whole pixels (at 2×, half points).
    fn title_w(&self) -> f32 {
        let w = mono_w(&self.title, 12.5, -0.12).max(self.reserve.as_deref().map_or(0.0, |r| mono_w(r, 12.5, -0.12)));
        (w * 2.0 - 0.01).ceil() / 2.0
    }
    fn chips_w(&self) -> f32 {
        self.key_chip.as_deref().map_or(0.0, |k| 6.0 + keycaps_w(k))
    }
    /// Its width, in points.
    pub fn width(&self) -> f32 {
        let glyph = if self.loading { 4.0 * 3.0 + 3.2 * 2.0 + 6.0 } else if self.icon.is_some() { 10.0 + 6.0 } else { 0.0 };
        self.lead() + glyph + self.title_w() + self.chips_w() + self.trail()
    }

    /// It can't be pressed because Iris is busy with it ("Checking…"), and its words are what says so:
    /// the brush under them pales, they don't.
    fn waits(&self) -> bool {
        self.loading && !self.enabled
    }

    fn text(&self, hover: f32) -> Rgb8 {
        match self.kind {
            Kind::Primary => hue::I1,
            Kind::Secondary => if self.enabled { hue::I12 } else if self.waits() { hue::I11 } else { hue::I10 },
            Kind::Ghost => mix(hue::I10, hue::I12, hover),
            #[cfg(feature = "tooling")]
            Kind::DestructiveConfirm => (255, 255, 255),
        }
    }
}

/// The secondary's pale pink: the brand pink 42% of the way to paper, a real ink of its own so
/// its specks and dry streaks read (the pink faded to a quarter left them invisible).
const SECONDARY_PINK: Rgb8 = (246, 184, 207);
/// Hovered or open: 25% of the way to paper.
const SECONDARY_PINK_HOT: Rgb8 = (244, 164, 194);

/// The secondary's stroke, `w`×`h`: the primary's own brush (`Face.brush`), one pass in pale pink
/// instead of two in espresso: same blunt landing, ragged lift and dry streaks, less ink. No paper
/// backing under it, so dry bristle gaps and specks are transparent and show the surface behind
/// (paper or sky band) straight through. `active` (hovered, its menu open): the stroke runs drier
/// and deeper. Can't act: the same stroke in warm grey. Any button that stands second to the
/// primary wears it (Settings' plate buttons on Model & memory too).
pub fn secondary_stroke(w: f32, h: f32, active: f32, enabled: bool, scale: f32) -> Div {
    let plate = riso::Plate { w, h, scale };
    let print = |key: &str, rgb: Rgb8, dry: f32| riso::cached(format!("sec-slab-clear-{key}-{w}-{h}"), &plate, || {
        let mut rgba = riso::print_on(&plate, rgb, BRUSH + 11, 0.7, 1.0, ink::PAPER, &slab_mask(&plate, BRUSH, dry), 1.0, |c| c);
        // Punch dry-drum paper specks through to transparent so no stark white holes sit on blue bands.
        for px in rgba.chunks_exact_mut(4) {
            if px[3] > 0 && (px[0], px[1], px[2]) == ink::PAPER {
                px[3] = 0;
            }
        }
        rgba
    });
    let mut face = sized(w, h);
    if !enabled {
        return face.child(at(printed(w, h, &print("off", SECONDARY_GREY, 1.9)), 0.0, 0.0));
    }
    if active < 0.999 {
        let rest = printed(w, h, &print("rest", SECONDARY_PINK, 1.9));
        face = face.child(at(if active <= 0.001 { rest } else { faded(rest, 1.0 - active).into_any_element() }, 0.0, 0.0));
    }
    if active > 0.001 {
        let hot = printed(w, h, &print("hot", SECONDARY_PINK_HOT, 2.6));
        face = face.child(at(if active >= 0.999 { hot } else { faded(hot, active).into_any_element() }, 0.0, 0.0));
    }
    face
}

/// A secondary that can't act: warm grey between the off switch's i3 and i9, so the stroke still
/// reads under the button's 0.6 fade.
const SECONDARY_GREY: Rgb8 = (0xD6, 0xCC, 0xC4);

/// How much of a waiting button's brush is left: paler than one that can be pressed, dark enough that
/// its words read at once (over 6 to 1).
const WAITING_BRUSH: f32 = 0.74;

/// `focusRing`: a pen ring 4 points outside the control, in i10.
pub fn focus_ring(w: f32, h: f32) -> AnyElement {
    at(hand_outline(61, 0.6, 4.0, w + 8.0, h + 8.0, col(hue::I10), 2.0), -4.0, -4.0).into_any_element()
}

/// The button's face in `st` (`TactileButton.Face`): the one drawing for every state, used by
/// live windows and the component sheet alike.
pub fn button_face(b: &Button, st: Interaction, reduce_motion: bool, scale: f32) -> Div {
    let (w, h) = (b.width(), b.height());
    let seed = seed_of(&b.title);
    let hover = if b.enabled { st.hover } else { 0.0 };
    let pressed = if b.enabled { st.pressed } else { 0.0 };
    let text = b.text(hover);
    let mut face = sized(w, h);
    match b.kind {
        Kind::Primary => {
            // Two passes of one brush: a rose-tinted espresso stroke printed up and left, then
            // the espresso stroke over it. Hover: the rose comes up through a drier stroke.
            // Reduce Motion: pressing brings the rose through fully instead of squeezing.
            let plate = riso::Plate { w, h, scale };
            let still = reduce_motion && pressed > 0.5;
            let rose = if still { 1.0 } else { 0.35 + 0.5 * hover };
            if b.enabled {
                let under_ink = riso::cached(format!("slab-under-ink-{w}-{h}"), &plate, || riso::print(&plate, ink::INK, BRUSH + 7, &slab_mask(&plate, BRUSH + 7, 0.0), 1.0));
                let under_rose = riso::cached(format!("slab-under-rose-{w}-{h}"), &plate, || riso::print(&plate, ink::ROSE, BRUSH + 7, &slab_mask(&plate, BRUSH + 7, 0.0), 1.0));
                face = face
                    .child(at(printed(w, h, &under_ink), -2.5, -2.0))
                    .child(at(faded(printed(w, h, &under_rose), rose), -2.5, -2.0));
            }
            if hover < 0.999 {
                let top = riso::cached(format!("slab-top-{w}-{h}"), &plate, || riso::print(&plate, ink::INK, BRUSH, &slab_mask(&plate, BRUSH, 1.9), 1.0));
                let el = printed(w, h, &top);
                let shown = if b.waits() { WAITING_BRUSH } else { 1.0 - hover };
                face = face.child(at(if shown >= 0.999 { el } else { faded(el, shown).into_any_element() }, 0.0, 0.0));
            }
            if hover > 0.001 {
                let drier = riso::cached(format!("slab-top-dry-{w}-{h}"), &plate, || riso::print(&plate, ink::INK, BRUSH, &slab_mask(&plate, BRUSH, 2.6), 1.0));
                let el = printed(w, h, &drier);
                face = face.child(at(if hover >= 0.999 { el } else { faded(el, hover).into_any_element() }, 0.0, 0.0));
            }
        }
        Kind::Secondary => {
            // The primary's own brush (`Face.brush`), one pass in pale pink instead of two in
            // espresso: same blunt landing, ragged lift and dry streaks, less ink. Transparent
            // gaps let paper or the sky band show straight through. Hover or an open menu: the
            // stroke runs drier and deeper. Can't act: the same stroke in warm grey.
            let active = if b.open || (reduce_motion && pressed > 0.5) { 1.0 } else { hover };
            face = face.child(at(secondary_stroke(w, h, active, b.enabled, scale), 0.0, 0.0));
        }
        Kind::Ghost => {
            // The one hover in Iris: a pen-drawn grey ink wash.
            if hover > 0.001 {
                face = face.child(at(hand_fill(seed, 0.5, w, h, alpha(col(hue::I3), hover)), 0.0, 0.0));
            }
        }
        #[cfg(feature = "tooling")]
        Kind::DestructiveConfirm => {
            face = face.child(at(hand_printed(seed, 0.45, w, h, ink::RED, seed, scale), 0.0, 0.0));
            if hover > 0.001 {
                face = face.child(at(hand_fill(seed, 0.45, w, h, gpui::Rgba { a: 0.05 * hover, ..col((0, 0, 0)) }), 0.0, 0.0));
            }
        }
    }
    let mut words = row().h(z(h)).pl(z(b.lead())).gap(z(6.0)).items_center();
    if b.loading {
        words = words.child(ink_dots(text, 4.0));
    } else if let Some(icon) = b.icon {
        let ink_c = if b.kind == Kind::Secondary { if b.enabled { hue::I11 } else { hue::I10 } } else { text };
        words = words.child(drawn(10.0, 10.0, kit::pen_glyph(icon, 10.0), Some(1.5), col(ink_c)));
    }
    // Tracked mono is set a letter a cell, and GPUI rounds each cell to whole pixels, so a 3%
    // squeeze would leave the words their full size: squeezed, they're set untracked (the
    // 0.12 points a letter is less than the squeeze takes off).
    let ts = if crate::parts::zoom() < 0.999 { body() } else { body().tracked(-0.12) };
    words = words.child(div().flex_none().w(z(b.title_w())).child(t(b.title.clone(), ts, text)));
    if let Some(k) = &b.key_chip {
        words = words.child(faded(button_chips(k, scale).0, if b.key_waits { 0.3 } else { 1.0 }));
    }
    face = face.child(at(words, 0.0, 0.0));
    if st.focused {
        face = face.child(focus_ring(w, h));
    }
    face
}

/// How `b` is drawn. One that's waiting keeps the keyboard's ring, or there'd be no telling where Tab is
/// until it's done.
fn state_of(b: &Button, l: &Live) -> Interaction {
    let id = b.key();
    let st = l.state(&id, b.enabled);
    Interaction { focused: st.focused || (b.waits() && l.keyed(&id)), ..st }
}

/// A `TactileButton` that does `act` when pressed: hovered, pressed (squeezed to 0.97) and
/// focused as the window's dispatcher says, or as a forced state says; faded to 0.6 and inert
/// when not enabled (one that's waiting keeps its words whole). Returns it with its width.
pub fn button(b: &Button, scale: f32, act: Act) -> (AnyElement, f32) {
    let l = live::get().unwrap_or_else(Live::still);
    let (w, h) = (b.width(), b.height());
    let id = b.key();
    let st = state_of(b, &l);
    let k = if l.reduce_motion || !b.enabled { 1.0 } else { 1.0 - 0.03 * st.pressed };
    let face = if (1.0 - k).abs() > 1e-4 {
        let outer = crate::parts::zoom();
        let inner = crate::parts::with_zoom(outer * k, || button_face(b, st, l.reduce_motion, scale));
        at(inner, (w - w * k) / 2.0, (h - h * k) / 2.0).into_any_element()
    } else {
        at(button_face(b, st, l.reduce_motion, scale), 0.0, 0.0).into_any_element()
    };
    let mut el = sized(w, h).child(face).child(live::bounds_marker(&l, &id)).id(gpui::SharedString::from(format!("button-{id}")));
    if l.view.is_some() {
        el = el.on_hover(l.hover_handler(&id, None));
        if b.enabled {
            let (l1, l2, l3, l4) = (l.clone(), l.clone(), l.clone(), l.clone());
            let (i1, i2, i3, i4) = (id.clone(), id.clone(), id.clone(), id.clone());
            el = el
                .cursor_pointer()
                .on_mouse_down(gpui::MouseButton::Left, move |_, _, cx| l1.set_pressed(&i1, true, cx))
                .on_mouse_up(gpui::MouseButton::Left, move |_, _, cx| l2.set_pressed(&i2, false, cx))
                .on_mouse_up_out(gpui::MouseButton::Left, move |_, _, cx| l3.set_pressed(&i3, false, cx))
                .on_click(move |_, window, cx| {
                    l4.set_pressed(&i4, false, cx);
                    act(window, cx);
                    l4.notify(cx);
                });
        }
    }
    // Heard as SwiftUI hears `TactileButton`: its title and its key chip together ("Replace, ↵").
    let label = b.label.clone().unwrap_or_else(|| match &b.key_chip {
        Some(k) if !b.key_waits => format!("{}, {k}", b.title),
        _ => b.title.clone(),
    });
    let mut el = name(el, Role::Button, &label);
    // Where Tab is, in a window that keeps the keyboard itself: a screen reader says it as it moves.
    if st.focused && l.view.is_some() {
        el = el.aria_active_descendant();
    }
    (faded(el, if b.enabled || b.waits() { 1.0 } else { 0.6 }).into_any_element(), w)
}

/// A button under a sheet: seen as it stands, and neither pressed nor read out.
pub fn button_seen(b: &Button, scale: f32) -> Div {
    let l = Live::still_at(scale);
    sized(b.width(), b.height()).child(at(button_face(b, l.state(&b.key(), b.enabled), true, scale), 0.0, 0.0))
}

// MARK: - Links

/// `PenLink`: the words with a quick pen stroke printed in pink under them (deepening to the
/// pink text ink under the pointer, on `DS.easeOut`) and a pen arrow turned up; squeezed to 0.98
/// while held; opens `url` in the browser.
pub fn pen_link(title: &str, url: &'static str, s: f32) -> AnyElement {
    use std::f32::consts::PI;
    let l = live::get().unwrap_or_else(Live::still);
    let n = title.chars().count() as i64;
    let tw = mono_w(title, 12.5, 0.0);
    let lh = line_box(12.5, MONO_LINE);
    let plate = riso::Plate { w: tw, h: 5.0, scale: s };
    let under = |ink_: Rgb8, key: &str| riso::cached(format!("settings-pen-link-{key}{title}"), &plate, || {
        let mut rng = riso::Rng::new(n);
        let h = 5.0;
        let bend = (rng.f() - 0.3) * h * 0.8;
        let pts: Vec<[f32; 2]> = (0..=24).map(|i| {
            let t = i as f32 / 24.0;
            let sag = (t * PI).sin() * bend;
            let rise = t * h * 0.25;
            let jitter = (rng.f() - 0.5) * 0.3;
            [tw * t, h / 2.0 + sag - rise + jitter]
        }).collect();
        let mask = plate.fill(&kit::ribbon(&pts, 2.6, 0.6, 0.2, false).skia().unwrap());
        riso::print(&plate, ink_, n, &mask, 1.0)
    });
    let pink = under(ink::PINK, "");
    let arrow_w = 22.0 * 0.8;
    let (w, h) = (tw + 4.0 + arrow_w, lh);
    let ts = title.to_string();
    let id = format!("link-{title}");
    let el = pressable(&l, &id, w, h, 0.98, Some(live::act(move |_, _| open_url(url))), move |hover| {
        let mut words = sized(tw, lh).child(at(printed(tw, 5.0, &pink), 0.0, lh - 5.0 + 4.0));
        if hover > 0.001 {
            let deep = under(ink::PINK_TEXT, "deep-");
            words = words.child(at(faded(printed(tw, 5.0, &deep), hover), 0.0, lh - 5.0 + 4.0));
        }
        let words = words.child(at(t(ts.clone(), body(), hue::I12), 0.0, 0.0));
        let arrow = kit::arrow_turned(22.0 * 0.8, 12.0 * 0.8, 2.3 * 0.9, n + 9, -35.0, s);
        row().gap(z(4.0)).items_center().child(words).child(arrow).into_any_element()
    });
    name(el, Role::Link, title).into_any_element()
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    /// The ring stays on the button that's looking; one that can't be pressed at all never has it.
    #[test]
    fn a_waiting_button_keeps_the_ring() {
        let l = super::Live::still();
        let ring = |b: super::Button| super::state_of(&b.id("it"), &l).focused;
        let waiting = || super::Button::secondary("Checking…").loading(true).enabled(false);
        assert!(!ring(waiting()));
        l.anim.borrow_mut().keyed = Some("it".into());
        assert!(ring(waiting()) && ring(super::Button::secondary("Check again")));
        assert!(!ring(super::Button::secondary("Check again").enabled(false)));
    }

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

    /// Rust replacement for the retired Swift `DesignRuleTests`: locks down single-source-of-truth
    /// controls (`controls::toggle_visual`, `appicon::iris_icon_img`, `parts::ink_scrollbar`),
    /// real Iris tone vocabulary (no invented `"Formal"` tone), and `DESIGN.md` "No rounded cards,
    /// no flat machine lines" across Setup and Settings pages.
    #[test]
    fn single_toggle_and_design_rules() {
        let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        collect(&src_dir, &mut files);
        for path in &files {
            let rel = path.strip_prefix(&src_dir).unwrap().to_string_lossy().replace('\\', "/");
            if rel == "controls.rs" {
                continue;
            }
            let raw = std::fs::read_to_string(path).unwrap();
            let code = strip_comments(&raw);
            for (idx, line) in code.lines().enumerate() {
                for banned in ["spring_spotlight_toggle", "fn draw_toggle(", "fn mini_toggle(", "iris_app_tile", "fn setup_scrollbar("] {
                    assert!(
                        !line.contains(banned),
                        "{rel}:{} defines or calls bespoke control `{banned}` — reuse shared controls/appicon/parts instead",
                        idx + 1
                    );
                }
                if !rel.ends_with("_tests.rs") {
                    assert!(
                        !line.contains("\"Formal\""),
                        "{rel}:{} references non-existent tone \"Formal\" — Iris's built-in tone is \"Professional\"",
                        idx + 1
                    );
                }
            }
            if rel == "setup.rs" || rel.starts_with("pages/") {
                for (idx, line) in code.lines().enumerate() {
                    assert!(
                        !line.contains(".rounded("),
                        "{rel}:{} uses `.rounded(...)` — DESIGN.md forbids rounded boxes/pills; use hand_fill/penWash",
                        idx + 1
                    );
                }
            }
        }

        // `setup.rs` must never draw flat 1px/2px `.bg(...)` dividers or progress bars (only paper
        // surfaces, dark bar fill, and the tiny battery-terminal nub are allowed).
        let setup_raw = std::fs::read_to_string(src_dir.join("setup.rs")).unwrap();
        let setup_code = strip_comments(&setup_raw);
        for (idx, line) in setup_code.lines().enumerate() {
            if line.contains("sized(") && line.contains(".bg(") {
                let allowed = line.contains("ink::PAPER") || line.contains("1.6, 3.5");
                assert!(
                    allowed,
                    "setup.rs:{} draws a flat `sized(...).bg(...)` rect (`{}`): use pen_rule, marker_swipe, or hand_fill",
                    idx + 1,
                    line.trim()
                );
            }
        }
        assert!(setup_code.contains("controls::toggle_visual"), "setup.rs must use controls::toggle_visual");
        assert!(setup_code.contains("appicon::iris_icon_img"), "setup.rs must use Iris's real white appicon::iris_icon_img");
        assert!(setup_code.contains("panel::printed_marker"), "setup.rs must use panel::printed_marker for rewrite diffs");
        assert!(setup_code.contains("parts::ink_scrollbar"), "setup.rs must use parts::ink_scrollbar");
    }
}

/// `table_rows`, laid out in GPUI's test window (needs the `tooling` feature's test support).
#[cfg(all(test, feature = "tooling"))]
mod long_list_tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use gpui::{Context, InteractiveElement, IntoElement, Modifiers, MouseButton, ParentElement, Render, ScrollHandle, StatefulInteractiveElement, Styled, TestAppContext, VisualTestContext, Window, div, point, px, size};

    use super::{rows_in_view, table_row, table_rows};
    use crate::interact::{Anim, build};
    use crate::parts::ROW_H;

    #[test]
    fn only_the_rows_in_the_window_are_drawn() {
        let rows = |n, top, hang| rows_in_view(n, top, 38.0, 32.0, 768.0, hang);
        assert_eq!(rows(5000, 232.0, 0.0), 0..17, "from the first to the window's foot, and two more");
        assert_eq!(rows(10, 232.0, 0.0), 0..10, "a short list is drawn whole");
        assert_eq!(rows(5000, 32.0 - 38.0 * 100.0, 0.0), 98..122);
        assert_eq!(rows(5000, 768.0 - 38.0 * 5000.0, 0.0), 4978..5000, "scrolled to its end, the last row is there");
        assert_eq!(rows(5000, 32.0 - 38.0 * 100.0, 380.0), 88..132, "a phrase of many lines reaches in from further off");
        assert_eq!(rows(0, 232.0, 0.0), 0..0);
        assert!(rows(5000, 2000.0, 0.0).len() <= 2 && rows(3, -9000.0, 0.0).len() <= 2, "a list out of the window");
        assert_eq!(rows_in_view(9, 0.0, 38.0, 50.0, 50.0, 0.0), 0..0, "nothing shows at all");
    }

    /// A page that scrolls: something above, then a list of `n` rows, each counted as it's built.
    struct Page {
        n: Rc<Cell<usize>>,
        scroll: ScrollHandle,
        anim: Rc<RefCell<Anim>>,
        built: Rc<RefCell<Vec<usize>>>,
    }

    impl Render for Page {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let (n, built, scale) = (self.n.get(), self.built.clone(), window.scale_factor());
            built.borrow_mut().clear();
            let list = build(&self.anim.clone(), false, window, cx, || {
                table_rows("test-list", n, 400.0, 0.0, scale, move |i| {
                    built.borrow_mut().push(i);
                    table_row(&format!("row-{i}"), div(), true, i as i64, 400.0, 1.0)
                }, |i| format!("Remove {i}"))
            });
            div().id("page").size_full().overflow_y_scroll().track_scroll(&self.scroll).child(div().h(px(100.0)).flex_none()).child(list)
        }
    }

    struct Open {
        cx: VisualTestContext,
        n: Rc<Cell<usize>>,
        scroll: ScrollHandle,
        anim: Rc<RefCell<Anim>>,
        built: Rc<RefCell<Vec<usize>>>,
    }

    fn open(n: usize, cx: &mut TestAppContext) -> Open {
        let (n, scroll, anim, built) = (Rc::new(Cell::new(n)), ScrollHandle::new(), Rc::default(), Rc::default());
        let page = Page { n: n.clone(), scroll: scroll.clone(), anim: Rc::clone(&anim), built: Rc::clone(&built) };
        let win = cx.open_window(size(px(400.0), px(480.0)), move |_, _| page);
        cx.run_until_parked();
        Open { cx: VisualTestContext::from_window(win.into(), cx), n, scroll, anim, built }
    }

    impl Open {
        fn drawn_at(&mut self, y: f32) -> (usize, usize, usize) {
            self.scroll.set_offset(point(px(0.0), px(-y)));
            self.cx.update(|w, _| w.refresh());
            self.cx.run_until_parked();
            let b = self.built.borrow();
            (b.len(), b.first().copied().unwrap_or(0), b.last().copied().unwrap_or(0))
        }
    }

    /// 5,000 kept words took 3.8 seconds of the main thread for every key typed: each redraw built
    /// a row for all of them.
    #[gpui::test]
    fn a_long_list_costs_what_a_short_one_does(cx: &mut TestAppContext) {
        let mut o = open(5000, cx);
        let first = o.built.borrow().len();
        assert!((10..=14).contains(&first), "the very first frame drew {first} rows");
        let end = f32::from(o.scroll.max_offset().y);
        assert!((end - (100.0 + 5000.0 * ROW_H - 480.0)).abs() < 1.0, "the page is as long as all of them: {end}");
        for y in [0.0, 1000.0, 95_000.3, end] {
            let (n, _, _) = o.drawn_at(y);
            assert!(n <= 18, "{n} rows drawn at {y}");
        }
        assert_eq!(o.drawn_at(end).2, 4999, "the last one is there at the end");
        // Most of them go while someone's at the end: the page comes back up to what's left.
        o.n.set(20);
        assert_eq!(o.drawn_at(end).2, 19);
        assert!((f32::from(o.scroll.offset().y) + 100.0 + 20.0 * ROW_H - 480.0).abs() < 1.0);
    }

    /// At 125% a row is 47 pixels tall, not 47.5: a list that counted in halves was 50 rows out by the end.
    #[gpui::test]
    fn rows_keep_their_places_at_any_scale(cx: &mut TestAppContext) {
        for scale in [1.0f32, 1.25, 1.5, 1.75, 2.0] {
            let mut o = open(5000, cx);
            o.cx.simulate_scale_factor_change(scale);
            o.drawn_at(0.0);
            let pitch = (ROW_H * scale - 0.5).ceil() / scale;
            let end = f32::from(o.scroll.max_offset().y);
            assert!((end - (100.0 + 5000.0 * pitch - 480.0)).abs() < 1.0, "at {scale}: {end}");
            assert_eq!(o.drawn_at(end).2, 4999, "at {scale}");
        }
    }

    /// GPUI never says the pointer left a row that's no longer drawn: scrolled back to, it was still lit.
    #[gpui::test]
    fn a_row_scrolled_away_doesnt_come_back_lit(cx: &mut TestAppContext) {
        let mut o = open(300, cx);
        // The third row: 100 above the list, then two rows.
        o.cx.simulate_mouse_move(point(px(50.0), px(100.0 + 2.5 * ROW_H)), None::<MouseButton>, Modifiers::default());
        o.drawn_at(0.0);
        assert!(o.anim.borrow().is_on("row-2"), "the pointer is on it");
        o.drawn_at(8000.0);
        assert!(!o.anim.borrow().is_on("row-2"), "it's gone, and so is the pointer");
        o.drawn_at(60.0);
        o.drawn_at(60.0);
        assert!(!o.anim.borrow().is_on("row-2") && o.anim.borrow().is_on("row-4"), "back, a little further up: another row is under the pointer");
    }

    /// VoiceOver still finds every row's button, in order, drawn or not.
    #[gpui::test]
    fn voiceover_has_every_row(cx: &mut TestAppContext) {
        let mut o = open(300, cx);
        o.cx.simulate_accessibility_activation();
        o.drawn_at(4000.0);
        let tree = o.cx.update(|w, _| w.debug_a11y_tree_json()).unwrap_or_default();
        let b = o.built.borrow();
        // The rows drawn here have no buttons of their own.
        for i in (0..300).filter(|i| !b.contains(i)) {
            assert!(tree.contains(&format!("\"Remove {i}\"")), "row {i} is missing");
        }
    }
}
