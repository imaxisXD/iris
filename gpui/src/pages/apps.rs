//! Settings › Apps (`AppsPage` in SettingsView.swift): the apps Iris is turned off in, drawn
//! like the zine's brewing methods (each app big, its name on an ink label, a brush X over it,
//! the lot set a few degrees off straight, so printed whole), and the apps that start in a tone
//! of their own (none yet: the empty state).

use std::cell::RefCell;
use std::collections::HashMap;

use gpui::{Div, InteractiveElement, ParentElement, Role, StatefulInteractiveElement, Styled};

use crate::controls::{self as c, Button};
use crate::interact::act;
use crate::menu_panel::{Item, Picture};
use crate::riso::hue;
use crate::store::AppRef;

use crate::icons::Icon;
use crate::parts::*;
use crate::riso::{self, Plate, ink};
use crate::settings::{Ctx, Values};

/// The page's sections, `w` points wide.
pub fn content(v: &Values, w: f32, cx: &Ctx) -> Vec<Div> {
    let s = cx.scale;
    let grid = if v.excluded.is_empty() {
        empty_state(&["Iris runs in every app.", "Turn it off in an app if you want Iris to ignore it."], w)
    } else {
        // `LazyVGrid`: four flexible columns 12 apart, rows 22 apart.
        let cell_w = (w - 3.0 * 12.0) / 4.0;
        let mut grid = column().w(z(w)).gap(z(22.0)).pt(z(6.0));
        for (r, chunk) in v.excluded.chunks(4).enumerate() {
            let mut line = row().w(z(w)).gap(z(12.0)).items_start();
            for (k, (bundle, name)) in chunk.iter().enumerate() {
                line = line.child(turned_off(r * 4 + k, bundle, name, cell_w, s));
            }
            grid = grid.child(line);
        }
        grid
    };
    let tone = if v.per_app.is_empty() {
        empty_state(&["Every app opens in the same tone.", "Pick an app to give it its own."], w)
    } else {
        let mut table = column().w(z(w));
        let n = v.per_app.len();
        for (i, (bundle, tone)) in v.per_app.iter().enumerate() {
            table = table.child(per_app_row(v, i, n, bundle, tone, w, s));
        }
        table
    };
    let (off, off_w) = c::menu_button(&Button::secondary("Turn off in an app").icon("plus"), s, app_items_unexcluded, |i, cx| {
        pick_app_filtered(i, excluded_bundles(), cx, |bundle, name| {
            crate::app::change(|s| {
                if !s.excluded_apps.iter().any(|a| a.bundle_id == bundle) {
                    s.excluded_apps.push(AppRef { bundle_id: bundle.clone(), name: name.clone() });
                }
            });
        });
    });
    let (pick, pick_w) = c::menu_button(&Button::secondary("Pick an app").icon("plus"), s, app_items_unassigned, |i, cx| {
        pick_app_filtered(i, per_app_bundles(), cx, |bundle, _| {
            crate::tones::change(|l| {
                if !l.per_app.iter().any(|(b, _)| *b == bundle) {
                    l.per_app.push((bundle.clone(), "fix".into()));
                    l.per_app.sort();
                }
            });
        });
    });
    vec![
        section_wrapped(1, "Turned off in", Some("Iris won't read text in these apps. Password managers are on the list from the start."),
            Some((off, off_w)), grid, w, s),
        section_wrapped(2, "Start in a tone", Some("For example Professional in Mail. Other apps open in the tone from General."),
            Some((pick, pick_w)), tone, w, s),
    ]
}

fn excluded_bundles() -> Vec<String> {
    crate::app::with_settings(|s| s.excluded_apps.iter().map(|a| a.bundle_id.clone()).collect())
}

fn per_app_bundles() -> Vec<String> {
    crate::app::with_settings(|s| {
        crate::tones::ToneList::from_settings(s).per_app.into_iter().map(|(b, _)| b).collect()
    })
}

fn filtered_apps(skip: &[String]) -> Vec<(String, String, String)> {
    installed_apps().iter().filter(|(id, _, _)| !skip.iter().any(|s| s == id)).cloned().collect()
}

/// The menu for "Turn off in an app", excluding apps already on the list.
fn app_items_unexcluded() -> Vec<Item> {
    let skip = excluded_bundles();
    let mut items: Vec<Item> = filtered_apps(&skip).into_iter().map(|(_, name, path)| Item { title: name, picture: Picture::App(path) }).collect();
    items.push(Item { title: "Choose another app…".into(), picture: Picture::AppsIcon });
    items
}

/// The menu for "Pick an app", excluding apps that already have a per-app tone.
fn app_items_unassigned() -> Vec<Item> {
    let skip = per_app_bundles();
    let mut items: Vec<Item> = filtered_apps(&skip).into_iter().map(|(_, name, path)| Item { title: name, picture: Picture::App(path) }).collect();
    items.push(Item { title: "Choose another app…".into(), picture: Picture::AppsIcon });
    items
}

/// The apps the menu listed, read once a window (the folders don't change while it's open).
fn installed_apps() -> std::rc::Rc<Vec<(String, String, String)>> {
    thread_local! { static APPS: RefCell<Option<(std::time::Instant, std::rc::Rc<Vec<(String, String, String)>>)>> = const { RefCell::new(None) }; }
    APPS.with(|a| {
        let mut a = a.borrow_mut();
        if let Some((at, list)) = a.as_ref() && at.elapsed().as_secs() < 30 {
            return list.clone();
        }
        let list = std::rc::Rc::new(crate::appicon::installed());
        *a = Some((std::time::Instant::now(), list.clone()));
        list
    })
}

/// Applies the `i`th item in the filtered app menu; the last row opens the OS file dialog outside
/// any GPUI event handler borrow so modal panels never re-enter `App`.
fn pick_app_filtered(i: usize, skip: Vec<String>, cx: &mut gpui::App, apply: impl Fn(String, String) + 'static) {
    let apps = filtered_apps(&skip);
    if let Some((id, name, _)) = apps.get(i) {
        apply(id.clone(), name.clone());
        return;
    }
    cx.spawn(async move |cx| {
        if let Some((id, name)) = crate::appicon::choose_app() {
            apply(id, name);
            let _ = cx.update(|cx| crate::live_settings::notify(cx));
        }
    })
    .detach();
}

/// A row of Start in a tone: the app's icon and name, the tone it opens in, Remove.
fn per_app_row(v: &Values, i: usize, n: usize, bundle: &str, tone: &str, w: f32, s: f32) -> gpui::AnyElement {
    let mut labels: Vec<String> = v.modes.iter().map(|m| m.1.clone()).collect();
    let mut ids: Vec<String> = v.modes.iter().map(|m| m.0.clone()).collect();
    let hidden_assigned = !ids.iter().any(|x| x == tone);
    if hidden_assigned {
        let label = v.tones.iter().find(|t| t.id == tone).map(|t| t.label.as_str()).unwrap_or("Saved tone");
        labels.push(format!("{label} (hidden)"));
        ids.push(tone.to_string());
    }
    let selected = ids.iter().position(|x| x == tone).unwrap_or(0);
    let b = bundle.to_string();
    let menu = c::menu_id(&format!("app-tone-{bundle}"), labels, selected, None, 150.0, move |k, _| {
        let id = ids[k].clone();
        let b = b.clone();
        crate::tones::change(|l| {
            if let Some(e) = l.per_app.iter_mut().find(|(x, _)| *x == b) {
                e.1 = id.clone();
            }
        });
    });
    let name = crate::appicon::name_of(bundle);
    let gone = bundle.to_string();
    let (remove, _) = c::button(&Button::ghost("Remove").compact().label(format!("Remove {name}")).id(format!("remove-app-tone-{bundle}")), s,
        act(move |_, _| crate::tones::change(|l| l.per_app.retain(|(x, _)| *x != gone))));
    let r = row().gap(z(12.0)).items_center()
        .child(small_icon(bundle, s))
        .child(t(name, body(), hue::I12))
        .child(grow())
        .child(menu)
        .child(remove);
    let content = if hidden_assigned {
        column().w(z(w)).gap(z(4.0))
            .child(r)
            .child(para_out("This tone is hidden in Tones, so this app opens in Fix until you turn it back on.", caption(), hue::WARN_TEXT, w))
    } else {
        r
    };
    c::table_row(&format!("app-tone-{bundle}"), content, i == n - 1, i as i64, w, 1.0)
}

/// `AppIconView` at 18 points: the app's own icon, or Iris's apps icon faded when it isn't on
/// this Mac.
fn small_icon(bundle: &str, scale: f32) -> gpui::AnyElement {
    let side = (18.0 * scale).round() as u32;
    let plate = Plate { w: 18.0, h: 18.0, scale };
    let img = riso::cached(format!("settings-apps-small-{bundle}-{side}"), &plate, || {
        crate::appicon::path_of(bundle).and_then(|p| crate::appicon::of_app(&p, side)).unwrap_or_else(|| {
            let mut rgba = faded_apps_icon(side);
            for a in rgba.iter_mut().skip(3).step_by(4) {
                *a = (*a as f32 * 0.45).round() as u8;
            }
            rgba
        })
    });
    printed(18.0, 18.0, &img)
}

/// One app Iris is off in: its icon big under a brush X (turned a few degrees, printed whole),
/// its name on an ink label, Remove.
fn turned_off(i: usize, bundle: &str, name: &str, w: f32, scale: f32) -> gpui::Stateful<Div> {
    let seed = i as i64 * 5 + 2;
    let degrees = if i % 2 == 0 { -4.0 } else { 3.0 };
    let side = (46.0 * scale).round() as u32;
    let icon = app_icon(bundle, side);
    let crossed = turned(format!("settings-apps-crossed-{bundle}-{seed}"), 56.0, 56.0, 6.0, degrees, scale, |sh| {
        match &icon {
            Some(rgba) => sh.picture(rgba, 46.0, 46.0, 5.0, 5.0),
            // An app that isn't on this Mac: Iris's own apps icon, faded.
            None => {
                let mut rgba = faded_apps_icon(side);
                for a in rgba.iter_mut().skip(3).step_by(4) {
                    *a = (*a as f32 * 0.45).round() as u8;
                }
                sh.picture(&rgba, 46.0, 46.0, 5.0, 5.0);
            }
        }
        let plate = Plate { w: 56.0, h: 56.0, scale };
        sh.picture(&crate::toast::dry_brush_x_rgba(ink::INK, seed, 0.12, 0.0, &plate, tiny_skia::Transform::identity()), 56.0, 56.0, 0.0, 0.0);
    });
    let (label, _) = ink_label(name, 10.5, scale);
    column().w(z(w)).gap(z(9.0)).items_center()
        .child(sized(56.0, 60.0).child(at(crossed, 0.0, 2.0)))
        .child(label)
        .child(c::button(&Button::ghost("Remove").compact().label(format!("Remove {name}")).id(format!("remove-app-{bundle}")), scale, {
            let gone = bundle.to_string();
            act(move |_, _| crate::app::change(|s| s.excluded_apps.retain(|a| a.bundle_id != gone)))
        }).0)
        .id(gpui::SharedString::from(format!("settings-app-{bundle}"))).role(Role::Group).aria_label(name.to_string())
}

/// `RisoIcon.apps` (44 pixels) blown up to `side` pixels without smoothing
/// (`.interpolation(.none)`), for an app that isn't on this Mac or "Choose another app…".
pub(crate) fn faded_apps_icon(side: u32) -> Vec<u8> {
    let small = Icon::Apps.print_rgba(44, (2, 2), (-1, -1));
    let mut out = vec![0u8; (side * side * 4) as usize];
    for y in 0..side {
        for x in 0..side {
            let (sx, sy) = (x * 44 / side, y * 44 / side);
            let s = ((sy * 44 + sx) * 4) as usize;
            let d = ((y * side + x) * 4) as usize;
            out[d..d + 4].copy_from_slice(&small[s..s + 4]);
        }
    }
    out
}

/// The real icon of an app on this Mac (`AppIconView`), `side` pixels square, found once.
fn app_icon(bundle: &str, side: u32) -> Option<Vec<u8>> {
    thread_local! { static ICONS: RefCell<HashMap<String, Option<Vec<u8>>>> = RefCell::new(HashMap::new()); }
    let key = format!("{bundle}@{side}");
    if let Some(hit) = ICONS.with(|m| m.borrow().get(&key).cloned()) {
        return hit;
    }
    // As the Mac draws it (`NSWorkspace.icon(forFile:)`, what Swift shows).
    let found = crate::appicon::path_of(bundle).and_then(|p| crate::appicon::of_app(&p, side));
    ICONS.with(|m| m.borrow_mut().insert(key, found.clone()));
    found
}
