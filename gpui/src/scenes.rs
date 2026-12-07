//! The scenes drawn headlessly to set beside the Swift app's design pictures
//! (`--snap <png> --scene <name> --size WxH [--at t]`), named as the Rune copy names them.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{AnyElement, IntoElement, ParentElement, Styled, div, px};

use crate::opening;
use crate::page::{Outcome, Page};
use crate::panel;
use crate::parts::printed;
use crate::riso::{self, Plate};
use crate::slip::{self, Engine, Slip, rows};

/// The scene `name` at moment `at`, or `None` for a name it doesn't know.
pub fn build(name: &str, at: f64, scale: f32, paper_h: &Rc<Cell<f32>>) -> Option<AnyElement> {
    Some(match name {
        "opening-full" | "opening-quick" | "opening-away" => {
            let look = panel::Look { scale, icon: &crate::app_icon, pick: None, act: None, update_strip: None };
            let script = match name { "opening-quick" => opening::QUICK, "opening-away" => opening::AWAY, _ => opening::FULL };
            let (w, h, rgba) = opening::rig_rgba(at, &script, scale);
            let rig = riso::image(w, h, rgba);
            let shown = opening::panel_state();
            opening::scene(at, &script, &shown, &look, paper_h.get(), paper_h.clone(), Some(&rig)).into_any_element()
        }
        "slips" => slips_sheet(scale).into_any_element(),
        "toasts" => crate::toast::sheet(scale).into_any_element(),
        // One message alone on paper (`toast-<id>`), for comparing with Swift's `--toast-states`.
        _ if name.starts_with("toast-") => {
            let (_, m) = crate::toast::states().into_iter().find(|(id, _)| *id == &name["toast-".len()..])?;
            div().p(px(14.0)).child(crate::toast::toast(&m, scale)).into_any_element()
        }
        "note-demos" => crate::pages::notes::demos_sheet(scale).into_any_element(),
        "note-demo-keys" => crate::pages::notes::keys_sheet(scale).into_any_element(),
        // Every riso icon at 72 and at 24 points (Swift's `after-icons`).
        #[cfg(feature = "tooling")]
        "icons" => crate::icons::sheet(scale).into_any_element(),
        // One row of every icon at `<pt>` points, 24 in and `pt + 26` apart.
        #[cfg(feature = "tooling")]
        _ if name.starts_with("icons-") => {
            let pt: f32 = name["icons-".len()..].parse().ok()?;
            let mut r = div().flex().flex_row().gap(px(26.0)).p(px(24.0)).bg(crate::riso::col(crate::riso::hue::I1));
            for (_, img) in crate::icons::every(pt, scale) {
                r = r.child(crate::parts::printed(pt, pt, &img));
            }
            r.into_any_element()
        }
        // Every control in every state (Swift's `after-buttons`).
        "components" => crate::components::sheet(scale).into_any_element(),
        // Closed and open Oat Press dropdowns side by side (Swift's `after-dropdowns`).
        "dropdowns" => dropdowns_sheet(scale).into_any_element(),
        // App picker menu with real app icons + riso apps icon (Swift's `after-app-menu`).
        "app-menu" => app_menu_sheet(scale).into_any_element(),
        "menubar-hint" => crate::toast::hint_sheet(scale).into_any_element(),
        "live-slip" => div().pl(px(18.0)).pr(px(18.0)).pb(px(26.0))
            .child(slip::slip(&live_slip_state(), 1000.0 + at, scale)).into_any_element(),
        // Compact clickable Update Card states (`update-card-recommended`, `-soft`, `-quickfix`,
        // `-downloading`, `-failed`).
        #[cfg(feature = "tooling")]
        _ if name.starts_with("update-card-") => {
            let kind = &name["update-card-".len()..];
            let model = crate::update_gate::CardModel::sample(kind)?;
            div()
                .size_full()
                .bg(crate::riso::col(crate::riso::hue::GROUND))
                .flex()
                .items_center()
                .justify_center()
                .p(px(24.0))
                .child(crate::update_gate::update_card_view(&model, None, scale))
                .into_any_element()
        }
        // Hard-update paper slip gate states (`update-gate-required`, `-unsafe`, `-offline`,
        // `-downloading`, `-recalled`).
        #[cfg(feature = "tooling")]
        _ if name.starts_with("update-gate-") => {
            let kind = &name["update-gate-".len()..];
            let model = crate::update_gate::GateModel::sample(kind)?;
            div()
                .size_full()
                .bg(crate::riso::col(crate::riso::hue::GROUND))
                .flex()
                .items_center()
                .justify_center()
                .p(px(24.0))
                .child(crate::update_gate::gate_card(&model, None, scale))
                .into_any_element()
        }
        // Menu bar slip showing a quiet Soft update (`Get the new Iris…`) or Hard update header.
        "slip-update-soft" => {
            let st = Slip {
                engine: Engine::Ready,
                groups: slip::rows_with_update(false, true, true, Some("Get the new Iris…")),
                highlighted: Some("update"),
                busy: vec![],
                setup_line: None,
                setup_garden: None,
                update_line: None,
                problem_line: None,
                updating: None,
                page: None,
            };
            div().size_full().bg(crate::riso::col(crate::riso::hue::GROUND))
                .flex().items_center().justify_center().p(px(20.0))
                .child(slip::slip(&st, 1000.0, scale)).into_any_element()
        }
        "slip-update-hard" => {
            let st = Slip {
                engine: Engine::Ready,
                groups: slip::rows_with_update(false, true, true, Some("Update Iris…")),
                highlighted: Some("update"),
                busy: vec![],
                setup_line: None,
                setup_garden: None,
                update_line: Some("A new Iris fixes an issue. Update when you can.".into()),
                problem_line: None,
                updating: None,
                page: None,
            };
            div().size_full().bg(crate::riso::col(crate::riso::hue::GROUND))
                .flex().items_center().justify_center().p(px(20.0))
                .child(slip::slip(&st, 1000.0, scale)).into_any_element()
        }
        "slip-updates-updating" => {
            let st = Slip {
                engine: Engine::Ready,
                groups: slip::rows_for_engine(false, true, Engine::Ready, None),
                highlighted: None,
                busy: vec![],
                setup_line: None,
                setup_garden: None,
                update_line: None,
                problem_line: None,
                updating: Some(0.54),
                page: Some(Page {
                    title: "Updating".into(),
                    lead: "Iris quits and reopens when the new version is ready. About a minute.".into(),
                    outcome: Outcome::Updating,
                    changes: vec![],
                    button: None,
                    warning: false,
                    progress: Some(0.54),
                }),
            };
            div().size_full().bg(crate::riso::col(crate::riso::hue::GROUND))
                .flex().items_center().justify_center().p(px(20.0))
                .child(slip::slip(&st, 1000.0, scale)).into_any_element()
        }
        "slip-updates-failed" => {
            let st = Slip {
                engine: Engine::Ready,
                groups: slip::rows_for_engine(false, true, Engine::Ready, None),
                highlighted: None,
                busy: vec![],
                setup_line: None,
                setup_garden: None,
                update_line: None,
                problem_line: Some("Couldn't reach GitHub. Check your connection and try again.".into()),
                updating: None,
                page: Some(Page {
                    title: "Update failed".into(),
                    lead: "Couldn't reach GitHub. Check your connection and try again.".into(),
                    outcome: Outcome::Failed,
                    changes: vec![],
                    button: Some("Download"),
                    warning: true,
                    progress: None,
                }),
            };
            div().size_full().bg(crate::riso::col(crate::riso::hue::GROUND))
                .flex().items_center().justify_center().p(px(20.0))
                .child(slip::slip(&st, 1000.0, scale)).into_any_element()
        }
        "slip-model-not-downloaded" => {
            let st = Slip {
                engine: Engine::NotDownloaded,
                groups: slip::rows_for_engine(false, true, Engine::NotDownloaded, None),
                highlighted: Some("model"),
                busy: vec![],
                setup_line: None,
                setup_garden: None,
                update_line: None,
                problem_line: Some("Fast isn't on this Mac yet. Download it below or in Settings.".into()),
                updating: None,
                page: None,
            };
            div().size_full().bg(crate::riso::col(crate::riso::hue::GROUND))
                .flex().items_center().justify_center().p(px(20.0))
                .child(slip::slip(&st, 1000.0, scale)).into_any_element()
        }
        "settings-updates-updating" => {
            let page = crate::settings::Page::Updates;
            let height = crate::settings::asked_height().unwrap_or(page.snapshot_height());
            let mut v = crate::settings::Values::default();
            v.update_check = Some(crate::pages::updates::Check::Updating);
            v.update_progress = Some(0.54);
            crate::settings::window(page, &v, height, &crate::settings::Ctx { scale }).into_any_element()
        }
        "settings-updates-failed" => {
            let page = crate::settings::Page::Updates;
            let height = crate::settings::asked_height().unwrap_or(page.snapshot_height());
            let mut v = crate::settings::Values::default();
            v.update_check = Some(crate::pages::updates::Check::Release);
            v.last_install_error = Some("Couldn't replace Iris in Applications. Download the new copy instead.".into());
            crate::settings::window(page, &v, height, &crate::settings::Ctx { scale }).into_any_element()
        }
        "settings-shortcuts-taken" => {
            let page = crate::settings::Page::Shortcuts;
            let height = crate::settings::asked_height().unwrap_or(page.snapshot_height());
            let mut v = crate::settings::Values::default();
            v.shortcut_taken = true;
            crate::settings::window(page, &v, height, &crate::settings::Ctx { scale }).into_any_element()
        }
        "settings-updates-downloading" => {
            let page = crate::settings::Page::Updates;
            let height = crate::settings::asked_height().unwrap_or(page.snapshot_height());
            let mut v = crate::settings::Values::default();
            v.install_phase = Some(crate::update_install::InstallPhase::Downloading {
                target: "0.9.0".into(),
                downloaded: 26_400_000,
                total: Some(48_200_000),
                staged_only: false,
            });
            crate::settings::window(page, &v, height, &crate::settings::Ctx { scale }).into_any_element()
        }
        // The live window (`settings::window_live`) as it opens, its page scrolled to the top:
        // `--size 940x768` (or any resized viewport, optionally `settings-live-<page>`).
        "settings-live" => {
            let press = |_: crate::settings::Page| -> Box<dyn Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App)> { Box::new(|_, _, _| {}) };
            let turn = crate::settings::Turn { press: &press };
            let viewport = crate::settings::asked_size().unwrap_or((crate::settings::WIDTH, crate::settings::TITLE_BAR + crate::settings::LIVE_H));
            crate::settings::window_live(crate::settings::Page::General, &crate::settings::Values::default(), &turn, viewport, None, None, &crate::settings::Ctx { scale }).into_any_element()
        }
        _ if name.strip_prefix("settings-live-").and_then(crate::settings::Page::from_slug).is_some() => {
            let page = crate::settings::Page::from_slug(&name["settings-live-".len()..])?;
            let press = |_: crate::settings::Page| -> Box<dyn Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App)> { Box::new(|_, _, _| {}) };
            let turn = crate::settings::Turn { press: &press };
            let viewport = crate::settings::asked_size().unwrap_or((crate::settings::WIDTH, crate::settings::TITLE_BAR + crate::settings::LIVE_H));
            let scroll = gpui::ScrollHandle::new();
            crate::settings::window_live(page, &crate::settings::Values::default(), &turn, viewport, Some(&scroll), None, &crate::settings::Ctx { scale }).into_any_element()
        }
        // Setup live at any viewport size and garden time (`--scene setup-live-2-downloading --size 580x500 --at 1.5`).
        _ if name.starts_with("setup-live-") => {
            let id = &name["setup-live-".len()..];
            let state = crate::setup::states().into_iter().find(|s| s.id == id)?;
            let viewport = crate::settings::asked_size().unwrap_or((crate::setup::WIDTH, crate::settings::TITLE_BAR + crate::setup::HEIGHT));
            let scroll = gpui::ScrollHandle::new();
            crate::setup::live_window(&state, viewport, crate::setup::GARDEN_T + at, scale, &scroll).into_any_element()
        }
        // Scrubbable Interface Craft Storyboard frame at any moment `--at <seconds>`
        // (`--scene setup-story-0-hello --at 0.25`, `setup-story-1-allow-grant`, `setup-story-0-hello-hover`).
        #[cfg(feature = "tooling")]
        _ if name.starts_with("setup-story-") => {
            let id = &name["setup-story-".len()..];
            let base_id = match id {
                "1-allow-grant" => "1-allow",
                "0-hello-hover" => "0-hello",
                other => other,
            };
            let mut state = crate::setup::states().into_iter().find(|s| s.id == base_id)?;
            state.live = Some(crate::setup::storyboard_scrub_live(id, at));
            let viewport = crate::settings::asked_size().unwrap_or((crate::setup::WIDTH, crate::settings::TITLE_BAR + crate::setup::HEIGHT));
            let scroll = gpui::ScrollHandle::new();
            crate::setup::live_window(&state, viewport, crate::setup::GARDEN_T + at.max(0.001), scale, &scroll).into_any_element()
        }
        // The README's picture of Words (`ReadmeImages`): the page with sample words in it.
        "readme-words" => {
            let page = crate::settings::Page::Words;
            let height = crate::settings::asked_height().unwrap_or(page.snapshot_height());
            let mut v = crate::settings::Values::default();
            v.glossary = ["Northwind", "OKR", "Kubernetes", "ACME-2041"].map(String::from).to_vec();
            crate::settings::window(page, &v, height, &crate::settings::Ctx { scale }).into_any_element()
        }
        // Try Bench interactive states (`try-bench-open`, `try-bench-quick`, `try-bench-listening`,
        // `try-bench-error`, `try-bench-warn`, `try-bench-tap`, `try-bench-hold`, `try-bench-off`).
        _ if name.starts_with("try-bench-") => {
            use crate::pages::shortcuts::{ACTION_OPEN, BenchState, Recording};
            use crate::store::{KeyCombo, SingleKey, Trigger, carbon};
            use crate::keys::Problem;
            let state = &name["try-bench-".len()..];
            let page = crate::settings::Page::Shortcuts;
            let height = crate::settings::asked_height().unwrap_or(page.snapshot_height());
            let mut v = crate::settings::Values::default();
            match state {
                "open" => {
                    v.bench = BenchState { panel_open: true, flower_snap_t: Some(1.6), ..Default::default() };
                }
                "quick" => {
                    v.bench = BenchState { fixed: true, toast: true, note_text: "fixed right in place".into(), flower_snap_t: Some(1.6), ..Default::default() };
                }
                "listening" => {
                    v.recording = Some(Recording {
                        action: ACTION_OPEN,
                        listening: true,
                        held_mods: carbon::CONTROL | carbon::OPTION,
                        attempted: None,
                        problem: None,
                        pending: None,
                    });
                }
                "listening-quick" => {
                    v.recording = Some(Recording {
                        action: crate::pages::shortcuts::ACTION_QUICK_FIX,
                        listening: true,
                        held_mods: 0,
                        attempted: None,
                        problem: None,
                        pending: None,
                    });
                }
                "error" => {
                    let cmd_c = KeyCombo { key_code: 8, modifiers: if crate::keys::is_mac() { carbon::CMD } else { carbon::CONTROL } };
                    v.recording = Some(Recording {
                        action: ACTION_OPEN,
                        listening: true,
                        held_mods: 0,
                        attempted: Some(Trigger::Keys(cmd_c)),
                        problem: Some(Problem::ReservedBySystem("Copy")),
                        pending: None,
                    });
                }
                "warn" => {
                    let warn_k = if crate::keys::is_mac() {
                        (KeyCombo { key_code: 40, modifiers: carbon::CMD }, "Slack's quick switcher")
                    } else {
                        (KeyCombo { key_code: 11, modifiers: carbon::CONTROL }, "Bold in most editors")
                    };
                    v.recording = Some(Recording {
                        action: ACTION_OPEN,
                        listening: false,
                        held_mods: 0,
                        attempted: Some(Trigger::Keys(warn_k.0)),
                        problem: Some(Problem::CommonConflict(warn_k.1)),
                        pending: Some(Trigger::Keys(warn_k.0)),
                    });
                }
                "tap" => {
                    let easy = crate::keys::easy_tap_twice();
                    let hold_key = if crate::keys::is_mac() { SingleKey::LeftOption } else { SingleKey::LeftControl };
                    v.open_shortcut = Trigger::TapTwice(easy);
                    v.quick_fix = Some(Trigger::Hold(hold_key));
                    v.bench.note_text = "now try it".into();
                }
                "nudge" => {
                    v.bench = BenchState {
                        fumble_count: 2,
                        fumble_nudge: true,
                        ..Default::default()
                    };
                }
                "off" => {
                    v.quick_fix = None;
                }
                _ => return None,
            }
            let viewport = crate::settings::asked_size().unwrap_or((crate::settings::WIDTH, height));
            if (viewport.0 - crate::settings::WIDTH).abs() > 1.0 {
                let press = |_: crate::settings::Page| -> Box<dyn Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App)> { Box::new(|_, _, _| {}) };
                let turn = crate::settings::Turn { press: &press };
                let scroll = gpui::ScrollHandle::new();
                crate::settings::window_live(page, &v, &turn, viewport, Some(&scroll), None, &crate::settings::Ctx { scale }).into_any_element()
            } else {
                crate::settings::window(page, &v, height, &crate::settings::Ctx { scale }).into_any_element()
            }
        }
        // Each Settings page whole, as tall as `--size` asks (the Swift picture's height when it
        // doesn't say: `settings::Page::snapshot_height`).
        _ if name.strip_prefix("settings-").and_then(crate::settings::Page::from_slug).is_some() => {
            let page = crate::settings::Page::from_slug(&name["settings-".len()..])?;
            let height = crate::settings::asked_height().unwrap_or(page.snapshot_height());
            let mut v = crate::settings::Values::default();
            if page == crate::settings::Page::Model && at.abs() > 1e-6 {
                v.model = Some(crate::pages::model::Live {
                    engine: crate::brain::Engine::Idle,
                    chosen: crate::model_compare::recommended(crate::model_compare::mac_memory_gb()).into(),
                    models: vec![],
                    recommended: crate::model_compare::recommended(crate::model_compare::mac_memory_gb()).into(),
                    crossing: None,
                    garden_t: 1000.0 + at,
                });
            }
            crate::settings::window(page, &v, height, &crate::settings::Ctx { scale }).into_any_element()
        }
        // Each first-time setup state whole (`setup-1-allow`, …), as tall as `--size` asks.
        _ if name.starts_with("setup-") => crate::setup::scene(&name["setup-".len()..], scale)?.into_any_element(),
        _ => return None,
    })
}

/// The slip as the live slip opens on: resting, the model not loaded.
pub fn live_slip_state() -> Slip {
    Slip { engine: Engine::Idle, groups: rows(false, true, false), highlighted: None, busy: vec![], setup_line: None, setup_garden: None, update_line: None, problem_line: None, updating: None, page: None }
}

/// A desktop's gradient behind the slips, as the Swift snapshot paints it: three stops from top
/// left to bottom right of the whole sheet (1320 points wide, centred, so its ends overflow),
/// in SwiftUI's unit space. GPUI's gradients take two stops, so it's printed.
fn desktop(w: f32, h: f32, scale: f32) -> riso::Img {
    let plate = Plate { w, h, scale };
    riso::cached("desktop".into(), &plate, || {
        let (pw, ph) = plate.px();
        let stops = [(0x2B, 0x2A, 0x33), (0x6A, 0x4F, 0x8C), (0x1F, 0x6F, 0x78)];
        let (x0, full_w) = (-130.0, 1320.0);
        let mut out = Vec::with_capacity((pw * ph * 4) as usize);
        for y in 0..ph {
            for x in 0..pw {
                let (px_, py) = ((x as f32 + 0.5) / scale, (y as f32 + 0.5) / scale);
                let t = (((px_ - x0) / full_w + py / h) / 2.0).clamp(0.0, 1.0);
                let (a, b, k) = if t < 0.5 { (stops[0], stops[1], t / 0.5) } else { (stops[1], stops[2], (t - 0.5) / 0.5) };
                let m = |u: u8, v: u8| (u as f32 + (v as f32 - u as f32) * k).round() as u8;
                out.extend_from_slice(&[m(a.0, b.0), m(a.1, b.1), m(a.2, b.2), 255]);
            }
        }
        out
    })
}

/// The menu bar slip in each state the Swift snapshot draws (`after-status-menu`), laid out as
/// it lays them out: two rows over a desktop gradient, 1060 points wide, overflowing at the sides.
fn slips_sheet(scale: f32) -> gpui::Div {
    let base = |engine, groups, highlighted| Slip { engine, groups, highlighted, busy: vec![], setup_line: None, setup_garden: None, update_line: None, problem_line: None, updating: None, page: None };
    let resting = base(Engine::Idle, rows(false, true, false), Some("check"));
    let downloading = Slip { busy: vec!["model"], ..base(Engine::Downloading(0.42), rows(false, true, false), None) };
    let taken = Slip { problem_line: Some(slip::shortcut_taken_line()), ..base(Engine::Ready, rows(true, true, true), Some("check")) };
    let setup = Slip { setup_line: Some("Step 2 of 3: get the model.".into()), ..base(Engine::Idle, rows(false, false, false), Some("check")) };
    let updating = Slip { updating: Some(0.8), ..base(Engine::Ready, rows(false, true, true), None) };
    let t = 1000.0;
    let row = || div().flex().flex_row().gap(px(40.0)).items_start().ml(px(-293.0)).flex_none();
    let mut first = row();
    for st in [resting, downloading, taken, setup] {
        first = first.child(slip::slip(&st, t, scale));
    }
    let up_to_date = Slip { page: Some(Page { title: "Up to date".into(), lead: "You have the latest Iris.".into(), outcome: Outcome::UpToDate, changes: vec![], button: None, warning: false, progress: None }),
        ..base(Engine::Ready, rows(false, true, true), None) };
    let changes = Slip { page: Some(Page { title: "2 new changes".into(), lead: "Ready to install.".into(), outcome: Outcome::Changes(2),
        changes: vec!["The menu bar flower in pen, with the pink plate".into(), "Names each fix in the margin".into()], button: None, warning: false, progress: None }),
        ..base(Engine::Ready, rows(false, true, true), None) };
    let second = row()
        .child(slip::slip(&up_to_date, t, scale))
        .child(slip::slip(&changes, t, scale))
        .child(slip::slip(&updating, t, scale));
    div().relative().w(px(1060.0)).h_full().overflow_hidden()
        .child(div().absolute().top_0().left_0().child(printed(1060.0, 958.0, &desktop(1060.0, 958.0, scale))))
        .child(div().flex().flex_col().pt(px(28.0)).px(px(28.0)).gap(px(40.0)).child(first).child(second))
}

/// Closed and open Oat Press dropdowns side by side (`after-dropdowns`), drawn through the same
/// trigger and `MenuList` code the live windows run.
fn dropdowns_sheet(scale: f32) -> gpui::Div {
    use crate::controls::oat_dropdown_face;
    use crate::menu_panel::{Item, snapshot_list};
    use crate::parts::{MONO_LINE, at, line_box, martian, sized, t, z};
    use crate::riso::{col, hue};

    let modes = ["Fix", "Professional", "Friendly", "Shorter", "Clearer"];
    let items: Vec<Item> = modes.iter().map(|m| Item::plain(*m)).collect();
    let caption = |s: &str| {
        div()
            .flex_none()
            .h(z(line_box(9.5, MONO_LINE)))
            .child(t(s.to_uppercase(), martian(9.5, 450).tracked(0.4), hue::I10))
    };

    let closed = div()
        .flex()
        .flex_col()
        .gap(z(8.0))
        .child(oat_dropdown_face("Fix", None, 170.0, 32.0, 0.0, 0.0, false, 0.0, false, scale))
        .child(caption("Closed"));

    let open = div()
        .flex()
        .flex_col()
        .gap(z(8.0))
        .child(
            sized(170.0, 224.0)
                .child(at(oat_dropdown_face("Fix", None, 170.0, 32.0, 0.0, 0.0, true, 1.0, false, scale), 0.0, 0.0))
                .child(at(snapshot_list(&items, Some(0), Some(1), 170.0, scale), 0.0, 38.0)),
        )
        .child(caption("Open"));

    div()
        .size_full()
        .p(z(24.0))
        .bg(col(hue::I1))
        .flex()
        .flex_row()
        .items_start()
        .gap(z(28.0))
        .child(closed)
        .child(open)
}

/// App picker menu (`after-app-menu`): installed apps with their own 18pt icons + Choose another app….
fn app_menu_sheet(scale: f32) -> gpui::Div {
    use crate::menu_panel::{Item, Picture, snapshot_list};
    use crate::parts::z;
    use crate::riso::{col, hue};

    let mut items: Vec<Item> = crate::appicon::installed()
        .into_iter()
        .take(9)
        .map(|(_, name, path)| Item { title: name, picture: Picture::App(path) })
        .collect();
    items.push(Item { title: "Choose another app…".into(), picture: Picture::AppsIcon });

    div()
        .size_full()
        .p(z(24.0))
        .bg(col(hue::I1))
        .flex()
        .items_start()
        .child(snapshot_list(&items, None, Some(2), 240.0, scale))
}
