//! Iris's own printed paper dropdown menu (`MenuList` + `MenuPanel`, Same-Drum Pink):
//! `ink::PINK` (`#F086B0`) printed through the toggle's riso screen weave over opaque paper, with
//! a clean neutral shadow (no colored offset), a lighter 55% 1pt pen edge, borderless riso pink
//! hover/keyboard swipes, crisp `i12` labels, and the chosen row lettered in Caveat Brush over a
//! full pink `MarkerSwipe`. Replaces OS native popup menus on both macOS and Windows.
//!
//! A window shows it by putting `layer(window, cx)` near the end of its render tree (right before
//! `confirm::layer`), and cleans up via `forget_window(id)` when closed.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Instant;

use gpui::*;

use crate::interact::{self as live, Live};
use crate::parts::*;
use crate::riso::{self, Plate, col, hue, ink, over};

/// Row height (`DS.Size.control`), gap, paper inset, and max scroll height (~11 rows).
pub const ROW_H: f32 = 32.0;
pub const ROW_GAP: f32 = 2.0;
pub const INSET: f32 = 5.0;
pub const MAX_H: f32 = 372.0;
/// The folio number before each row ("01", "02"), in pink like Settings' section numbers.
const NUMBER_W: f32 = 18.0;
const GAP: f32 = 6.0;
const MARGIN: f32 = 12.0;
const TOP_SAFE: f32 = 40.0;
const ENTER: f32 = 0.14;
const EXIT: f32 = 0.09;

/// A menu row's icon: none, an installed app's own icon (by path), or Iris's riso apps icon.
#[derive(Clone, Debug)]
pub enum Picture {
    None,
    App(String),
    AppsIcon,
}

/// One choice in a `MenuList`.
#[derive(Clone, Debug)]
pub struct Item {
    pub title: String,
    pub picture: Picture,
}

impl Item {
    pub fn plain(title: impl Into<String>) -> Item {
        Item { title: title.into(), picture: Picture::None }
    }
}

/// Computed screen placement inside the hosting window, in window points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    pub flip_above: bool,
    pub scrollable: bool,
}

/// Pure placement calculator: aligns left edges below `anchor` with a 6pt gap, clamps right-aligned
/// triggers cleanly inside `[MARGIN, vw - MARGIN]`, and flips upward when there isn't room below.
pub fn compute_placement(
    anchor_left: f32,
    anchor_top: f32,
    anchor_w: f32,
    anchor_h: f32,
    desired_w: f32,
    raw_h: f32,
    vw: f32,
    vh: f32,
) -> Placement {
    let max_w = (vw - 2.0 * MARGIN).max(120.0);
    let width = desired_w.max(anchor_w).min(320.0).min(max_w);
    let anchor_right = anchor_left + anchor_w;
    let mut left = anchor_left;
    if left + width > vw - MARGIN {
        left = (anchor_right - width).clamp(MARGIN, (vw - width - MARGIN).max(MARGIN));
    } else {
        left = left.max(MARGIN);
    }

    let anchor_bottom = anchor_top + anchor_h;
    let below_y = anchor_bottom + GAP;
    let avail_below = (vh - below_y - MARGIN).max(0.0);
    let avail_above = (anchor_top - GAP - TOP_SAFE).max(0.0);
    let min_h = ROW_H + INSET * 2.0;
    let capped = raw_h.min(MAX_H);

    let (flip_above, height, top) = if capped <= avail_below {
        (false, capped, below_y)
    } else if avail_above >= capped || avail_above > avail_below {
        let h = capped.min(avail_above.max(min_h));
        (true, h, (anchor_top - GAP - h).max(TOP_SAFE))
    } else {
        let h = capped.min(avail_below.max(min_h));
        (false, h, below_y)
    };

    Placement { left, top, width, height, flip_above, scrollable: raw_h > height + 0.5 }
}

/// Desired width of a `MenuList` for `items` and a minimum width (usually the trigger's width).
pub fn menu_width(items: &[Item], min_w: f32, chosen: Option<usize>) -> f32 {
    let has_icons = items.iter().any(|it| !matches!(it.picture, Picture::None));
    let icon_room = if has_icons { 18.0 + 9.0 } else { 0.0 } + NUMBER_W + 9.0;
    let longest = items
        .iter()
        .enumerate()
        .map(|(i, it)| {
            let mono = mono_w(&it.title, 12.5, -0.12);
            if chosen == Some(i) { mono.max(brush_w(&it.title, 20.0) + 6.0) } else { mono }
        })
        .fold(0.0f32, f32::max);
    let need = longest + icon_room + 20.0 + INSET * 2.0 + 8.0;
    min_w.max(need).min(320.0)
}

pub fn content_height(count: usize) -> f32 {
    if count == 0 {
        return ROW_H + INSET * 2.0;
    }
    count as f32 * ROW_H + (count - 1) as f32 * ROW_GAP + INSET * 2.0
}

/// Arrow-key navigation step matching `IrisCore.ListKeys.step`.
pub fn step_index(current: Option<usize>, count: usize, down: bool) -> Option<usize> {
    if count == 0 {
        return None;
    }
    Some(match current {
        None => if down { 0 } else { count - 1 },
        Some(i) => if down { (i + 1) % count } else { (i + count - 1) % count },
    })
}

struct Shown {
    trigger_id: String,
    live: Live,
    items: Rc<Vec<Item>>,
    chosen: Option<usize>,
    highlighted: Option<usize>,
    anchor: Bounds<Pixels>,
    min_width: f32,
    on_pick: Rc<dyn Fn(usize, &mut App)>,
    focus: Option<FocusHandle>,
    scroll: ScrollHandle,
    since: Instant,
    leaving: Option<Instant>,
    typed: String,
    typed_at: Instant,
}

thread_local! {
    static SHOWN: RefCell<HashMap<WindowId, Shown>> = RefCell::new(HashMap::new());
}

/// Opens a printed `MenuList` anchored to `trigger_id` inside `window`, or closes it if already
/// open for that same trigger (second click closes cleanly).
#[allow(clippy::too_many_arguments)]
pub fn open(
    l: &Live,
    trigger_id: &str,
    items: Vec<Item>,
    chosen: Option<usize>,
    min_width: f32,
    window: &mut Window,
    cx: &mut App,
    on_pick: impl Fn(usize, &mut App) + 'static,
) {
    if items.is_empty() {
        return;
    }
    let wid = window.window_handle().window_id();
    // Toggle off if already actively open for this same trigger (e.g. via keyboard/accessibility).
    let same_open = SHOWN.with(|s| {
        s.borrow().get(&wid).is_some_and(|x| x.leaving.is_none() && x.trigger_id == trigger_id)
    });
    if same_open {
        dismiss(window, cx);
        return;
    }
    // Clear any previously open trigger's open-flag on this window.
    let prev = SHOWN.with(|s| s.borrow().get(&wid).map(|x| (x.live.clone(), x.trigger_id.clone())));
    if let Some((pl, pid)) = prev {
        pl.set_open(&pid, false);
    }

    let anchor = l.bounds(trigger_id).unwrap_or_else(|| {
        let p = window.mouse_position();
        Bounds { origin: p, size: size(px(min_width), px(32.0)) }
    });
    l.set_open(trigger_id, true);
    let highlighted = chosen;
    let shown = Shown {
        trigger_id: trigger_id.to_string(),
        live: l.clone(),
        items: Rc::new(items),
        chosen,
        highlighted,
        anchor,
        min_width,
        on_pick: Rc::new(on_pick),
        focus: None,
        scroll: ScrollHandle::new(),
        since: Instant::now(),
        leaving: None,
        typed: String::new(),
        typed_at: Instant::now(),
    };
    SHOWN.with(|s| {
        s.borrow_mut().insert(wid, shown);
    });
    l.notify(cx);
    window.refresh();
}

/// Whether `window` currently has an active (non-closing) menu up.
pub fn is_up(window: &Window) -> bool {
    let wid = window.window_handle().window_id();
    SHOWN.with(|s| s.borrow().get(&wid).is_some_and(|x| x.leaving.is_none()))
}

/// Starts the quick fade-out and resets the trigger's open state (chevron flips back).
pub fn dismiss(window: &mut Window, cx: &mut App) {
    let wid = window.window_handle().window_id();
    let trigger = SHOWN.with(|s| {
        let mut s = s.borrow_mut();
        let x = s.get_mut(&wid)?;
        if x.leaving.is_none() {
            x.leaving = Some(Instant::now());
            return Some((x.live.clone(), x.trigger_id.clone()));
        }
        None
    });
    if let Some((l, id)) = trigger {
        l.set_open(&id, false);
        l.notify(cx);
        window.refresh();
    }
}

/// Closes immediately (page turn, window deactivation).
pub fn close_now(window: &mut Window, cx: &mut App) {
    let wid = window.window_handle().window_id();
    let prev = SHOWN.with(|s| s.borrow_mut().remove(&wid));
    if let Some(x) = prev {
        x.live.set_open(&x.trigger_id, false);
        x.live.notify(cx);
        window.refresh();
    }
}

/// Releases state when a window closes.
pub fn forget_window(id: WindowId) {
    SHOWN.with(|s| {
        s.borrow_mut().remove(&id);
    });
}

fn pick_row(wid: WindowId, idx: usize, window: &mut Window, cx: &mut App) {
    let picked = SHOWN.with(|s| {
        let mut s = s.borrow_mut();
        let x = s.get_mut(&wid)?;
        if x.leaving.is_some() || idx >= x.items.len() {
            return None;
        }
        x.leaving = Some(Instant::now());
        Some((x.live.clone(), x.trigger_id.clone(), x.on_pick.clone()))
    });
    if let Some((l, id, on_pick)) = picked {
        l.set_open(&id, false);
        on_pick(idx, cx);
        l.notify(cx);
        window.refresh();
    }
}

fn set_highlighted(wid: WindowId, idx: Option<usize>, keep_visible: bool, window: &mut Window) {
    SHOWN.with(|s| {
        let mut s = s.borrow_mut();
        let Some(x) = s.get_mut(&wid) else { return };
        if x.highlighted == idx && !keep_visible {
            return;
        }
        x.highlighted = idx;
        if keep_visible && let Some(i) = idx {
            scroll_row_into_view(&x.scroll, i);
        }
        window.refresh();
    });
}

fn scroll_row_into_view(scroll: &ScrollHandle, idx: usize) {
    let max_y = f32::from(scroll.max_offset().y).max(0.0);
    if max_y <= 0.5 {
        return;
    }
    let bounds_h = f32::from(scroll.bounds().size.height);
    if bounds_h <= 1.0 {
        return;
    }
    let cur = (-f32::from(scroll.offset().y)).clamp(0.0, max_y);
    let row_top = idx as f32 * (ROW_H + ROW_GAP);
    let row_bot = row_top + ROW_H;
    let next = if row_top < cur {
        row_top
    } else if row_bot > cur + bounds_h {
        (row_bot - bounds_h).min(max_y)
    } else {
        return;
    };
    scroll.set_offset(point(px(0.0), px(-next.clamp(0.0, max_y))));
}

/// Handles keyboard events while a menu is open: ↑/↓, Return/Space, Escape, and 1 s type-ahead.
pub fn handle_key(e: &KeyDownEvent, window: &mut Window, cx: &mut App) -> bool {
    let wid = window.window_handle().window_id();
    if !is_up(window) {
        return false;
    }
    let k = &e.keystroke;
    match k.key.as_str() {
        "escape" => {
            dismiss(window, cx);
            return true;
        }
        "down" | "up" => {
            let next = SHOWN.with(|s| {
                let s = s.borrow();
                let x = s.get(&wid)?;
                step_index(x.highlighted, x.items.len(), k.key.as_str() == "down")
            });
            set_highlighted(wid, next, true, window);
            return true;
        }
        "enter" | "space" => {
            let hi = SHOWN.with(|s| s.borrow().get(&wid).and_then(|x| x.highlighted));
            if let Some(i) = hi {
                pick_row(wid, i, window, cx);
            } else {
                dismiss(window, cx);
            }
            return true;
        }
        _ => {}
    }
    if !k.modifiers.platform && !k.modifiers.control && !k.modifiers.alt
        && let Some(ch) = &k.key_char
        && ch.chars().count() == 1
        && ch.chars().next().is_some_and(|c| c.is_alphanumeric())
    {
        let matched = SHOWN.with(|s| {
            let mut s = s.borrow_mut();
            let x = s.get_mut(&wid)?;
            let now = Instant::now();
            if now.duration_since(x.typed_at).as_secs_f32() > 1.0 {
                x.typed.clear();
            }
            x.typed.push_str(&ch.to_lowercase());
            x.typed_at = now;
            x.items.iter().position(|it| it.title.to_lowercase().starts_with(&x.typed))
        });
        if matched.is_some() {
            set_highlighted(wid, matched, true, window);
        }
        return true;
    }
    false
}

/// Overlay layer for any open menu in `window`; place right before `confirm::layer` in the view.
pub fn layer<V: 'static>(window: &mut Window, cx: &mut Context<V>) -> AnyElement {
    let wid = window.window_handle().window_id();
    let now = Instant::now();
    let slow = crate::parts::slow();

    let snap = SHOWN.with(|s| {
        let mut s = s.borrow_mut();
        let x = s.get(&wid)?;
        if let Some(l) = x.leaving && now.duration_since(l).as_secs_f32() > EXIT * slow {
            s.remove(&wid);
            return None;
        }
        Some((
            x.items.clone(),
            x.chosen,
            x.highlighted,
            x.anchor,
            x.min_width,
            x.scroll.clone(),
            x.since,
            x.leaving,
            x.focus.clone(),
        ))
    });
    let Some((items, chosen, highlighted, anchor, min_w, scroll, since, leaving, focus)) = snap else {
        return div().into_any_element();
    };
    let reduce = crate::live_slip::reduce_motion();

    let focus = focus.unwrap_or_else(|| {
        let f = cx.focus_handle();
        SHOWN.with(|s| if let Some(x) = s.borrow_mut().get_mut(&wid) { x.focus = Some(f.clone()) });
        window.focus(&f, cx);
        f
    });

    let k = match leaving {
        None => live::ease_out(now.duration_since(since).as_secs_f32() / (ENTER * slow)),
        Some(l) => 1.0 - live::ease_out(now.duration_since(l).as_secs_f32() / (EXIT * slow)),
    };
    let settled = leaving.is_none() && now.duration_since(since).as_secs_f32() >= ENTER * slow;
    if !settled {
        window.request_animation_frame();
    }

    let vp = window.viewport_size();
    let (vw, vh) = (f32::from(vp.width), f32::from(vp.height));
    let desired_w = menu_width(&items, min_w, chosen);
    let raw_h = content_height(items.len());
    let pl = compute_placement(
        f32::from(anchor.origin.x),
        f32::from(anchor.origin.y),
        f32::from(anchor.size.width),
        f32::from(anchor.size.height),
        desired_w,
        raw_h,
        vw,
        vh,
    );

    let slide = if leaving.is_none() && !reduce {
        let dist = 4.0 * (1.0 - k);
        if pl.flip_above { dist } else { -dist }
    } else {
        0.0
    };

    let scale = window.scale_factor();
    let list = menu_list_interactive(&items, chosen, highlighted, pl.width, pl.height, pl.scrollable, Some(&scroll), scale, Some(wid));

    // Transparent full-window catcher: a click anywhere outside the slip (including a second click
    // on the trigger!) closes the menu and stops propagation so the trigger doesn't reopen it.
    let backdrop = div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .id("menu-panel-backdrop")
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            dismiss(window, cx);
            cx.stop_propagation();
        })
        .on_mouse_down(MouseButton::Right, |_, window, cx| {
            dismiss(window, cx);
            cx.stop_propagation();
        })
        .on_scroll(|_, window, cx| {
            dismiss(window, cx);
        });

    let card = div()
        .absolute()
        .left(px(pl.left))
        .top(px(pl.top + slide))
        .opacity(k)
        .id("menu-panel-card")
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll(|_, window, cx| {
            window.refresh();
            cx.stop_propagation();
        })
        .child(list);

    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .track_focus(&focus)
        .on_key_down(|e, window, cx| {
            if handle_key(e, window, cx) {
                cx.stop_propagation();
            }
        })
        .child(backdrop)
        .child(card)
        .into_any_element()
}

/// Static snapshot view of a `MenuList` (`--scene dropdowns`, `--scene app-menu`), drawn through
/// the exact same code as the live popup.
#[allow(dead_code)]
pub fn snapshot_list(items: &[Item], chosen: Option<usize>, highlighted: Option<usize>, width: f32, scale: f32) -> Stateful<Div> {
    let raw_h = content_height(items.len());
    let h = raw_h.min(MAX_H);
    menu_list_interactive(items, chosen, highlighted, width, h, raw_h > h + 0.5, None, scale, None)
}

#[allow(clippy::too_many_arguments)]
fn menu_list_interactive(
    items: &[Item],
    chosen: Option<usize>,
    highlighted: Option<usize>,
    width: f32,
    height: f32,
    scrollable: bool,
    scroll: Option<&ScrollHandle>,
    scale: f32,
    wid: Option<WindowId>,
) -> Stateful<Div> {
    let has_icons = items.iter().any(|it| !matches!(it.picture, Picture::None));
    let track_w = width - INSET * 2.0;
    let row_w = if scrollable { (track_w - 8.0).max(40.0) } else { track_w };
    let inner_h = (height - INSET * 2.0).max(ROW_H);
    let pitch = ROW_H + ROW_GAP;
    let total_rows_h = if items.is_empty() {
        0.0
    } else {
        items.len() as f32 * ROW_H + (items.len() - 1) as f32 * ROW_GAP
    };
    let (first, last) = match scroll {
        Some(handle) if scrollable && items.len() > 15 => {
            let y = (-f32::from(handle.offset().y)).max(0.0);
            let f = ((y / pitch).floor() as isize - 3).max(0) as usize;
            let l = (((y + inner_h) / pitch).ceil() as isize + 3).clamp(0, items.len() as isize) as usize;
            let f = f.min(items.len());
            (f, l.max(f))
        }
        _ => (0, items.len()),
    };

    let mut rows_col = column().w(z(row_w)).gap(z(ROW_GAP));
    for (i, item) in items[first..last].iter().enumerate().map(|(k, it)| (first + k, it)) {
        let is_chosen = chosen == Some(i);
        let is_hi = highlighted == Some(i);
        let seed = item.title.chars().count() as i64 * 7 + (i as i64) * 3 + 5;

        let mut inner = row().w(z(row_w)).h(z(ROW_H)).px(z(10.0)).gap(z(9.0)).items_center()
            .child(div().flex_none().w(z(NUMBER_W)).child(t(format!("{:02}", i + 1), caption(), ink::PINK_TEXT)));
        if has_icons {
            inner = inner.child(row_icon(&item.picture, scale));
        }

        if is_chosen {
            let avail_w = (row_w - 20.0 - NUMBER_W - 9.0 - if has_icons { 18.0 + 9.0 } else { 0.0 }).max(40.0);
            let tw = brush_w(&item.title, 20.0).min(avail_w);
            let lh = line_box(20.0, BRUSH_LINE);
            let (mk, pad) = marker_swipe(tw + 3.0, 6.0, item.title.chars().count() as i64 * 5 + 11, -1.8, scale);
            let word = sized(tw.max(1.0), lh)
                .overflow_hidden()
                .child(at(mk, -1.0, lh - 8.0 - pad))
                .child(at(styled(brush(20.0), hue::I12).max_w(z(avail_w)).overflow_hidden().text_ellipsis().child(item.title.clone()), 0.0, 0.0));
            inner = inner.child(div().flex_1().min_w_0().overflow_hidden().child(word));
        } else {
            inner = inner.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .child(styled(body().tracked(-0.12), hue::I12).overflow_hidden().text_ellipsis().child(item.title.clone())),
            );
        }

        let mut r = sized(row_w, ROW_H);
        if is_hi && !is_chosen {
            // The one hover in Iris: the grey pen wash (`penWash`), never pink (pink is chosen).
            r = r.child(at(crate::controls::wash(seed, row_w, ROW_H, 1.0, false), 0.0, 0.0));
        }
        r = r.child(at(inner, 0.0, 0.0));

        let mut row_el = r
            .id(SharedString::from(format!("menu-row-{i}-{}", item.title)))
            .role(Role::MenuItem)
            .aria_label(item.title.clone())
            .aria_selected(is_chosen)
            .cursor_pointer();

        if let Some(wid) = wid {
            row_el = row_el
                .on_hover(move |on, window, _| {
                    if *on {
                        set_highlighted(wid, Some(i), false, window);
                    }
                })
                .on_click(move |_, window, cx| {
                    pick_row(wid, i, window, cx);
                });
        }
        rows_col = rows_col.child(row_el);
    }

    let rows_box: AnyElement = if first > 0 || last < items.len() {
        sized(row_w, total_rows_h).child(at(rows_col, 0.0, first as f32 * pitch)).into_any_element()
    } else {
        rows_col.into_any_element()
    };
    let content: AnyElement = if scrollable {
        let mut sc = div()
            .id("menu-list-scroll")
            .w(z(row_w))
            .h(z(inner_h))
            .overflow_y_scroll()
            .child(rows_box);
        if let Some(handle) = scroll {
            sc = sc.track_scroll(handle);
        }
        let mut wrap = sized(track_w, inner_h).child(sc);
        if let Some(handle) = scroll {
            let max_y = f32::from(handle.max_offset().y).max(0.0);
            if max_y > 1.0 {
                let total = inner_h + max_y;
                let thumb_h = ((inner_h / total) * inner_h).clamp(24.0, inner_h - 6.0);
                let frac = (-f32::from(handle.offset().y)).clamp(0.0, max_y) / max_y;
                let thumb_y = frac * (inner_h - thumb_h);
                wrap = wrap.child(at(
                    hand_fill(107, 0.2, 3.0, thumb_h, Rgba { a: 0.32, ..col(hue::I12) }),
                    track_w - 4.0,
                    thumb_y,
                ));
            }
        }
        wrap.into_any_element()
    } else {
        rows_box
    };

    // A paper card like the rest of Iris: paper on the hand-drawn drop every key and card has,
    // edged with a faint pen (i9 at half, 0.9 pt) so it sits as lightly as the grey well that
    // opened it. No pink sheet (pink is for what's chosen) and no soft shadow.
    let face = sized(width, height)
        .child(at(hand_fill(95, 0.3, width, height, drop(0.18)), 0.0, 1.6))
        .child(at(hand_fill(92, 0.45, width, height, col(ink::PAPER)), 0.0, 0.0))
        .child(at(content, INSET, INSET))
        .child(at(hand_outline(91, 0.45, 2.0, width, height, over(hue::I9, 0.5, ink::PAPER), 0.9), 0.0, 0.0));

    div()
        .flex_none()
        .id("menu-list")
        .role(Role::Menu)
        .child(face)
}

fn row_icon(pic: &Picture, scale: f32) -> AnyElement {
    let side = (18.0 * scale).round().max(18.0) as u32;
    let plate = Plate { w: 18.0, h: 18.0, scale };
    match pic {
        Picture::None => sized(18.0, 18.0).into_any_element(),
        Picture::AppsIcon => {
            let img = riso::cached(format!("menu-icon-apps-{side}"), &plate, || crate::pages::apps::faded_apps_icon(side));
            printed(18.0, 18.0, &img)
        }
        Picture::App(path) => {
            thread_local! {
                static MISSING: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
            }
            let cached_app = if MISSING.with(|m| m.borrow().contains(path)) {
                None
            } else {
                let res = riso::try_cached(format!("menu-icon-app-{path}-{side}"), &plate, || crate::appicon::of_app(path, side));
                if res.is_none() {
                    MISSING.with(|m| {
                        let mut m = m.borrow_mut();
                        if m.len() >= 256 {
                            m.clear();
                        }
                        m.insert(path.clone());
                    });
                }
                res
            };
            let img = cached_app.unwrap_or_else(|| {
                riso::cached(format!("menu-icon-fallback-{side}"), &plate, || {
                    let mut rgba = crate::pages::apps::faded_apps_icon(side);
                    for a in rgba.iter_mut().skip(3).step_by(4) {
                        *a = (*a as f32 * 0.45).round() as u8;
                    }
                    rgba
                })
            });
            // Subtle 14% hairline ring so light app icons separate cleanly on the I3 slip.
            sized(18.0, 18.0)
                .child(at(printed(18.0, 18.0, &img), 0.0, 0.0))
                .child(at(
                    div().w(z(18.0)).h(z(18.0)).rounded(z(4.0)).border_1().border_color(Rgba { a: 0.14, ..col(hue::I12) }),
                    0.0,
                    0.0,
                ))
                .into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_H, compute_placement, content_height, step_index};

    #[test]
    fn opens_below_when_room_exists_and_flips_above_near_bottom() {
        let raw = content_height(5); // 178pt
        let below = compute_placement(500.0, 200.0, 170.0, 32.0, 170.0, raw, 940.0, 740.0);
        assert!(!below.flip_above);
        assert!((below.top - 238.0).abs() < 0.01);
        assert!((below.left - 500.0).abs() < 0.01);
        assert!(!below.scrollable);

        // Near bottom of window: flips upward with a 6pt gap above the trigger.
        let above = compute_placement(500.0, 640.0, 170.0, 32.0, 170.0, raw, 940.0, 740.0);
        assert!(above.flip_above);
        assert!((above.top + above.height - (640.0 - 6.0)).abs() < 0.01);
    }

    #[test]
    fn right_aligned_trigger_clamps_inside_window_and_long_list_scrolls() {
        let raw = content_height(25);
        let p = compute_placement(740.0, 150.0, 180.0, 32.0, 240.0, raw, 940.0, 740.0);
        assert!(p.left + p.width <= 940.0 - 12.0 + 0.01);
        assert!(p.scrollable);
        assert!((p.height - MAX_H).abs() < 0.01);
    }

    #[test]
    fn arrow_step_wraps_both_ways() {
        assert_eq!(step_index(None, 3, true), Some(0));
        assert_eq!(step_index(None, 3, false), Some(2));
        assert_eq!(step_index(Some(2), 3, true), Some(0));
        assert_eq!(step_index(Some(0), 3, false), Some(2));
        assert_eq!(step_index(None, 0, true), None);
    }
}
