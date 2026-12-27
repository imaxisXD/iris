//! Settings › Shortcuts, 02 **In the panel**: every key the panel answers to, from the one list
//! (`panel_keys`), each on a row that's clicked to change it. A paper slip is laid over the row then
//! (`key_slip`), so nothing under it moves, with a sheet over the rest of the page (`veil`).

use gpui::{AccessibleAction, Div, InteractiveElement, IntoElement, ParentElement, Role, StatefulInteractiveElement, Styled, anchored, deferred, div, px};

use crate::controls::{self as c, Button};
use crate::interact::{self as live, Live, act, alpha};
use crate::keycap::{self, Face};
use crate::keys::Problem;
use crate::pages::key_slip;
use crate::pages::shortcuts::{self, Slot};
use crate::panel_keys::{Action, Keymap, Keys, rows};
use crate::parts::*;
use crate::riso::{col, hue};
use crate::settings::{Ctx, Values};
use crate::store::KeyCombo;

/// How far the slip that changes a key reaches over the top of its row.
const LAP: f32 = 6.0;
/// From the keys to the words.
const GAP: f32 = 12.0;
/// The keys' column, as wide as the widest key that comes with Iris.
const KEYS_W: f32 = 56.0;
const CLICK: &str = "Click to change";
/// What a row's own edge keeps clear at each side (`table_row`).
const EDGE: f32 = 12.0;

/// How tall the list is.
pub fn height() -> f32 {
    rows().count() as f32 * ROW_H
}

pub fn content(v: &Values, w: f32, cx: &Ctx) -> Div {
    // Room for the button is kept while there's nothing to restore, so the words above the list never
    // wrap differently, and the list never moves, when the first key changes.
    let restore = {
        let put_back = act(|window, _| {
            shortcuts::stop(None);
            crate::app::change(|s| s.panel_keys.restore());
            window.refresh();
        });
        let (b, bw) = c::button(&Button::secondary("Restore defaults").compact().label("Restore defaults for the keys in the panel").id("panel-keys-restore"), cx.scale, put_back);
        let brush_box = line_box(24.0, BRUSH_LINE);
        let title_base = (brush_box - 24.0 * BRUSH_LINE) / 2.0 + 24.0 * BRUSH_ASCENT;
        let button_base = (26.0 - 12.5 * MONO_LINE) / 2.0 + 12.5;
        let place = div().flex_none().w(z(bw)).mt(z(title_base - button_base));
        (if v.panel_keys.any_chosen() { place.child(b) } else { place }.into_any_element(), bw)
    };
    let detail = "They work only while the panel is open. Click one to change its key.";
    section(Some(2), "In the panel", Some(detail), Some(restore), Some(table(v, w, cx.scale)), w, cx.scale)
}

/// The width of a key's caps.
fn caps_w(map: &Keymap, a: Action) -> f32 {
    keycaps_w(&map.chip(a))
}

/// What has to be at a row's right whatever else gives way, the fullest words first.
fn must_say(map: &Keymap, a: Action) -> &'static [&'static str] {
    match a.spec().keys {
        Keys::Fixed { note, .. } => note,
        Keys::Changeable { .. } if map.key(a).is_none() => &["Click to give it a key", "needs a key"],
        Keys::Changeable { .. } => &[],
    }
}

/// The keys' column: wider for a long one somebody chose, but always leaving every row its short words
/// and what's at its right.
fn column_w(map: &Keymap, w: f32, restore_w: f32) -> f32 {
    let widest = rows().map(|a| caps_w(map, a)).fold(0.0, f32::max);
    let beside = rows().map(|a| {
        let right = if map.is_chosen(a) { restore_w } else { must_say(map, a).last().map_or(0.0, |s| mono_w(s, 11.0, 0.0)) };
        GAP + mono_w(a.spec().name, 12.5, 0.0) + GAP + right
    });
    widest.min(w - 2.0 * EDGE - beside.fold(0.0, f32::max)).max(KEYS_W)
}

/// A row's words and what's said at its right, as full as fits `room` points: its short name before the
/// right's short words, since those only say what the row already shows.
fn fitted(what: &'static str, name: &'static str, right: &'static [&'static str], room: f32) -> (&'static str, Option<&'static str>) {
    let fits = |words: &str, say: &str| mono_w(words, 12.5, 0.0) + GAP + mono_w(say, 11.0, 0.0) <= room;
    if right.is_empty() {
        return (if mono_w(what, 12.5, 0.0) <= room { what } else { name }, None);
    }
    for words in [what, name] {
        if let Some(say) = right.iter().find(|say| fits(words, say)) {
            return (words, Some(say));
        }
    }
    (name, None)
}

fn table(v: &Values, w: f32, scale: f32) -> Div {
    let map = &v.panel_keys;
    let restore_w = c::button(&Button::ghost("Restore").compact(), scale, act(|_, _| {})).1;
    let keys_w = column_w(map, w, restore_w);
    let mut list = sized(w, height());
    let count = rows().count();
    for (i, a) in rows().enumerate() {
        list = list.child(at(line(v, a, i, i + 1 == count, w, keys_w, scale), 0.0, i as f32 * ROW_H));
    }
    if let Some((a, slip)) = key_slip::over(v, w, LAP + ROW_H / 2.0, scale) {
        let i = rows().position(|x| x == a).unwrap_or(0);
        // Over the sheet that covers the rest of the page, and always whole: it can't be scrolled to.
        let slip = anchored().snap_to_window_with_margin(px(12.0)).child(slip);
        list = list.child(at(deferred(slip), 0.0, i as f32 * ROW_H - LAP));
    }
    list
}

/// One key and what it does. All of it is the button.
fn line(v: &Values, a: Action, i: usize, last: bool, w: f32, keys_w: f32, scale: f32) -> gpui::AnyElement {
    let map = &v.panel_keys;
    let spec = a.spec();
    let chosen = map.is_chosen(a);
    let l = live::get().unwrap_or_else(Live::still);
    let id = format!("panel-key-{}", spec.id);
    let hover = l.hover(&id);

    let caps = split_keys(&map.chip(a));
    let keys_el = if caps.is_empty() {
        row().child(t("no key", caption(), hue::WARN_TEXT))
    } else {
        let face = if chosen { Face::Chosen } else { Face::Rest };
        let k = (keys_w / caps_w(map, a)).min(1.0);
        with_zoom(zoom() * k, || caps.iter().fold(row().gap(z(3.0)), |r, cap| r.child(keycap::chip(cap, face, scale))))
    };

    // At the right: the way back from a changed key, what stays, or (under the pointer) that it can change.
    let under_sheet = v.changes_a_panel_key();
    let mut over_row = None;
    let mut room = w - 2.0 * EDGE - keys_w - GAP;
    if chosen {
        let back = act(move |window, _| {
            put_back(a);
            window.refresh();
        });
        let restore = Button::ghost("Restore").compact().label(format!("Restore the key for {}", spec.name)).id(format!("panel-key-back-{}", spec.id));
        let (b, bw) = if under_sheet { (c::button_seen(&restore, scale).into_any_element(), restore.width()) } else { c::button(&restore, scale, back) };
        over_row = Some((b, w - bw, (ROW_H - 26.0) / 2.0));
        room -= bw;
    }
    let (words, say) = fitted(spec.what, spec.name, must_say(map, a), room);
    let mut right = row().items_center();
    if let Some(say) = say {
        right = right.child(t(say, caption(), hue::I10));
    } else if a.is_changeable() && mono_w(words, 12.5, 0.0) + GAP + mono_w(CLICK, 11.0, 0.0) <= room {
        right = right.child(t(CLICK, caption(), hue::I10).opacity(hover)).pr(z(w - 2.0 * EDGE - keys_w - GAP - room));
    }
    let content = row().gap(z(GAP)).items_center()
        .child(div().flex_none().w(z(keys_w)).child(keys_el))
        .child(t(words, body(), hue::I11))
        .child(grow())
        .child(right);

    if !a.is_changeable() {
        return table_row(content, last, i as i64, w)
            .id(gpui::SharedString::from(id))
            .role(Role::Label)
            .aria_label(format!("{}, {}. This key stays as it is.", spec.what, map.said(a)))
            .into_any_element();
    }
    // Under the sheet it's only seen: what can be pressed or read out then is the slip.
    if under_sheet {
        return table_row(content, last, i as i64, w).children(over_row.map(|(b, x, y)| at(b, x, y))).id(gpui::SharedString::from(id)).into_any_element();
    }
    let spoken = format!("{}, {}. Click to change.", spec.what, map.said(a));
    let focus = v.fields.as_ref().map(|f| f.keys[shortcuts::PANEL_KEYBOARD].clone());
    let press = act(move |window, cx| {
        if let Some(f) = &focus {
            shortcuts::start(Slot::Panel(a), f, window, cx);
        }
        window.refresh();
    });
    let pressed = press.clone();
    let mut button = live::pressable(&l, &id, w, ROW_H, 1.0, Some(press), |hv| {
        let mut face = sized(w, ROW_H);
        if hv > 0.001 {
            face = face.child(at(hand_fill(211 + i as i64 * 37, 0.5, w, ROW_H, alpha(col(hue::I3), hv)), 0.0, 0.0));
        }
        face.child(at(table_row(content, last, i as i64, w), 0.0, 0.0)).into_any_element()
    })
    .role(Role::Button)
    .aria_label(spoken)
    .on_a11y_action(AccessibleAction::Click, move |_, window, cx| pressed(window, cx));
    if let Some((b, x, y)) = over_row {
        // Beside the row's own button, not in it: pressing Restore must not start listening.
        button = button.child(at(div().occlude().child(b), x, y));
    }
    button.into_any_element()
}

/// Puts one key back to the one it came with. If something else has that key now, they swap.
fn put_back(a: Action) {
    let map = Keymap::now();
    shortcuts::stop(None);
    if let Some(k) = a.default_key() {
        crate::app::change(|s| s.panel_keys.choose(&map, a, k));
    }
}

/// What's wrong with a key pressed for `a`. Nobody else is asked whether it's theirs: another app's own
/// key, or one the computer keeps, never gets as far as this window, so one that did gets to the panel as
/// well. Windows would only cry wolf: it says F12 is taken, to everyone, though nothing has it.
pub fn problem_with(a: Action, k: KeyCombo) -> Option<Problem> {
    Keymap::now().problem(a, k, crate::panel_keys::everywhere())
}

pub fn save(a: Action, k: KeyCombo) {
    let map = Keymap::now();
    crate::app::change(|s| s.panel_keys.choose(&map, a, k));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel_keys::{Saved, named};

    /// A key that got here gets to the panel too, whoever says it's theirs: Windows tells everyone F12 is taken.
    #[test]
    fn nobody_else_is_asked_about_a_key_that_got_here() {
        for says in ["conflict-app", "conflict-system"] {
            assert!(crate::hotkey::pretend_conflict(says));
            for key in ["f12", "shift-f12", "g"] {
                assert_eq!(problem_with(Action::NextTone, named(key).unwrap()), None, "{key}, {says}");
            }
            assert_eq!(problem_with(Action::NextTone, named("r").unwrap()), Some(Problem::PanelSwap(Action::TryAgain)));
        }
        crate::hotkey::pretend_conflict("off");
    }

    /// The longest key there is, on the narrowest page Settings has, never runs into its words, nor the
    /// words into what's at the right.
    #[test]
    fn the_longest_key_never_reaches_the_words() {
        const RESTORE: f32 = 78.0;
        let mut saved = Saved::default();
        for (a, k) in [(Action::NextTone, "ctrl-alt-shift-backspace"), (Action::Replace, "ctrl-shift-enter"), (Action::Copy, "f12")] {
            let map = Keymap::of(&saved, [None, None]);
            saved.choose(&map, a, named(k).unwrap());
        }
        for map in [Keymap::of(&saved, [None, None]), Keymap::default()] {
            for w in [380.0, 423.0, 520.0, 612.0] {
                let col = column_w(&map, w, RESTORE);
                for a in rows() {
                    let spec = a.spec();
                    let room = w - 2.0 * EDGE - col - GAP - if map.is_chosen(a) { RESTORE } else { 0.0 };
                    let must = must_say(&map, a);
                    let (words, say) = fitted(spec.what, spec.name, must, room);
                    let right = say.map_or(0.0, |s| GAP + mono_w(s, 11.0, 0.0));
                    assert!(mono_w(words, 12.5, 0.0) + right <= room + 0.5, "{a:?} at {w}");
                    assert_eq!(say.is_some(), !must.is_empty(), "{a:?} at {w} says what it must");
                }
                // Smaller, never so small it can't be read.
                assert!(col / caps_w(&map, Action::NextTone) >= 0.7, "at {w}: {col}");
            }
        }
        // Nothing changed: the keys' column is as it was, and every row says all of it.
        assert_eq!(column_w(&Keymap::default(), 612.0, RESTORE), if crate::keys::is_mac() { KEYS_W } else { caps_w(&Keymap::default(), Action::PreviousTone) });
        for a in rows() {
            assert_eq!(fitted(a.spec().what, a.spec().name, &[], 612.0 - 2.0 * EDGE - KEYS_W - GAP).0, a.spec().what);
        }
    }
}
