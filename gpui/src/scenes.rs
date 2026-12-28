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
            let look = panel::Look { scale, icon: &crate::app_icon, pick: None, fix: None, act: None, update_strip: None, preparing_elapsed: None, late_from: None, waking_exit: None };
            let script = match name { "opening-quick" => opening::QUICK, "opening-away" => opening::AWAY, _ => opening::FULL };
            let (w, h, rgba) = opening::rig_rgba(at, &script, scale);
            let rig = riso::image(w, h, rgba);
            let shown = opening::panel_state();
            opening::scene(at, &script, &shown, &look, paper_h.get(), paper_h.clone(), Some(&rig)).into_any_element()
        }
        // `answer-break-opening`: the panel opening (at `--at`) on a line that fills the paper, and from
        // 3 s folding away as Esc puts it. `-note`: with the translated note and a Chinese app's name.
        #[cfg(feature = "tooling")]
        "answer-break-opening" | "answer-break-opening-note" => {
            let look = panel::Look { scale, icon: &crate::app_icon, pick: None, fix: None, act: None, update_strip: None, preparing_elapsed: None, late_from: None, waking_exit: None };
            let (w, h, rgba) = opening::rig_rgba(at, &opening::AWAY, scale);
            let shown = answer_break(if name.ends_with("note") { "note" } else { "worst" })?.swap_remove(0).2;
            opening::scene(at, &opening::AWAY, &shown, &look, paper_h.get(), paper_h.clone(), Some(&riso::image(w, h, rgba))).into_any_element()
        }
        // `loading-beats-<width>`: all 4 waking beats stacked on one sheet at `<width>` pt
        // (`--at 9`: the next round of them, where a long load says so).
        #[cfg(feature = "tooling")]
        _ if name.starts_with("loading-beats-") => {
            let pw: f32 = name["loading-beats-".len()..].parse().ok()?;
            panel::set_width(pw);
            let mut c = div().flex().flex_col().gap(px(22.0)).p(px(26.0)).size_full().bg(crate::riso::col(crate::riso::hue::GROUND));
            for b in 0..4 {
                // Settled mid-beat hold (`b * BEAT_DUR + 1.35`, past the 0.90 s handoff) shows
                // each beat cleanly at rest; beat 0 uses `None` for the exact snapshot rest frame.
                let t = if b == 0 && at < 0.1 { None } else { Some(at as f32 + b as f32 * crate::loading_note::BEAT_DUR + 1.35) };
                let look = panel::Look { scale, icon: &crate::app_icon, pick: None, fix: None, act: None, update_strip: None, preparing_elapsed: t, late_from: Some(crate::loading_note::LATE_FROM), waking_exit: None };
                let mut p = opening::panel_state();
                p.original = "hey, i have checked the PR and its look fine but one thing need to change before merge @lead".into();
                p.phase = crate::model::Phase::Preparing;
                c = c.child(panel::panel(&p, &look));
            }
            c.into_any_element()
        }
        // `loading-at`: live animated frame at `--at <seconds>` (use `loading-at-<width>` to override width).
        #[cfg(feature = "tooling")]
        _ if name == "loading-at" || name.starts_with("loading-at-") => {
            let pw: f32 = name.strip_prefix("loading-at-").and_then(|s| s.parse().ok()).unwrap_or(panel::WIDTH);
            panel::set_width(pw);
            let look = panel::Look { scale, icon: &crate::app_icon, pick: None, fix: None, act: None, update_strip: None, preparing_elapsed: Some(at as f32), late_from: Some(crate::loading_note::LATE_FROM), waking_exit: None };
            let mut p = opening::panel_state();
            p.original = "hey, i have checked the PR and its look fine but one thing need to change before merge @lead".into();
            p.phase = crate::model::Phase::Preparing;
            div().p(px(26.0)).size_full().bg(crate::riso::col(crate::riso::hue::GROUND)).child(panel::panel(&p, &look)).into_any_element()
        }
        // `note-break-<demo|worst|empty|one>`: the failed-check note (red "?" and brush words)
        // fed through the panel model as the brain sends it. `worst` is the longest real notes
        // (Windows wording) on the narrow panels Windows scaling makes, beside Try again or Next
        // tone; `empty` is the wire's default when a note is missing; `one` has a single tone,
        // so no Next tone hint. Run with `IRIS_PLATFORM=windows` for Ctrl+R.
        #[cfg(feature = "tooling")]
        _ if name.starts_with("note-break-") => {
            let need_first = "i need my model first. open setup from the iris icon by the clock";
            let rows: Vec<(f32, &str, bool, usize)> = match &name["note-break-".len()..] {
                "demo" => vec![
                    (panel::WIDTH, "ran out of time. one more go?", true, 5),
                    (panel::WIDTH, "too short. give me a sentence", false, 5),
                    (panel::WIDTH, "no room for my model on this mac", false, 5),
                ],
                "worst" => vec![
                    (panel::WIDTH, need_first, false, 5),
                    (590.0, "couldn't make sense of this. one more go?", true, 5),
                    (440.0, "that's a lot. select a part and call me again", false, 5),
                    (panel::MIN_WIDTH, "no room for my model on this pc", false, 5),
                    (590.0, "i keep stopping. quit and reopen me", false, 5),
                    (panel::MIN_WIDTH, "i keep stopping. quit and reopen me", false, 5),
                    (panel::MIN_WIDTH, "dropped a name or link. one more go?", true, 5),
                ],
                "empty" => vec![(panel::WIDTH, "", true, 5), (panel::WIDTH, "", false, 5)],
                "one" => vec![(590.0, need_first, false, 1), (panel::MIN_WIDTH, "too short. give me a sentence", false, 1)],
                _ => return None,
            };
            let mut col = div().flex().flex_col().gap(px(16.0)).p(px(24.0)).size_full().bg(crate::riso::col(crate::riso::hue::GROUND));
            for (w, note, can_retry, tones) in rows {
                panel::set_width(w);
                let p = crate::model::Panel {
                    tones: crate::model::TONES.iter().take(tones).map(|t| t.to_string()).collect(),
                    // Through the wire's reading, as the brain's notes come.
                    phase: crate::model::Phase::Failed(crate::model::Failure { note: crate::brain::note_or_catch_all(Some(note.to_string()), can_retry).into(), can_retry, report: note.starts_with("i keep stopping") }),
                    ..opening::panel_state()
                };
                let look = panel::Look { scale, icon: &crate::app_icon, pick: None, fix: None, act: None, update_strip: None, preparing_elapsed: None, late_from: None, waking_exit: None };
                col = col.child(panel::panel(&p, &look));
            }
            panel::set_width(panel::WIDTH);
            col.into_any_element()
        }
        // `answer-break-<demo|worst|narrow|one|undone|all-undone|crossed|marks|scripts|note|empty|long>`: a tone's answer with the hardest text
        // and names people really have, on the widest and the narrowest paper.
        #[cfg(feature = "tooling")]
        _ if name.starts_with("answer-break-") => {
            let rows = answer_break(&name["answer-break-".len()..])?;
            let mut col = div().flex().flex_col().gap(px(20.0)).p(px(24.0)).size_full().bg(crate::riso::col(crate::riso::hue::GROUND));
            for (w, room, p) in rows {
                panel::set_width(w);
                panel::set_max_body(room);
                let look = panel::Look { scale, icon: &crate::app_icon, pick: None, fix: None, act: None, update_strip: None, preparing_elapsed: None, late_from: None, waking_exit: None };
                col = col.child(panel::panel(&p, &look));
            }
            panel::set_width(panel::WIDTH);
            panel::set_max_body(f32::INFINITY);
            col.into_any_element()
        }
        // `update-failed-break`: Settings › Updates' "Your copy" after an update that didn't install, with
        // every kind of message that can reach it, at the widths Settings really gives it.
        #[cfg(feature = "tooling")]
        "update-failed-break" => {
            let mut col = div().flex().flex_col().gap(px(26.0)).p(px(24.0)).size_full().bg(crate::riso::col(crate::riso::ink::PAPER));
            for (label, w, v) in update_failed_break() {
                let first = crate::pages::updates::content(&v(), w, &crate::settings::Ctx { scale }).into_iter().next()?;
                col = col.child(div().flex().flex_col().gap(px(6.0))
                    .child(div().text_size(px(11.0)).text_color(gpui::rgb(0x3355CC)).child(format!("{label} · {w} points")))
                    // The issue list under it isn't what's tried here.
                    .child(div().w(px(w)).h(px(if w < 400.0 { 640.0 } else if w < 612.0 || label.starts_with("Urgent") { 520.0 } else { 440.0 })).overflow_hidden().child(first)));
            }
            col.into_any_element()
        }
        // `rewrite-break-<demo|worst|scripts|empty|one|narrow>`: a big rewrite's bottom row beside the names
        // apps really have; `list-break-…` and `text-break-…`: the same for a tone
        // that left most of a list, or part of the text, out.
        // `IRIS_PLATFORM=windows` for Windows' wider keys.
        #[cfg(feature = "tooling")]
        _ if name.starts_with("rewrite-break-") || name.starts_with("list-break-") || name.starts_with("text-break-") => {
            let mut col = div().flex().flex_col().gap(px(14.0)).p(px(24.0)).size_full().bg(crate::riso::col(crate::riso::hue::GROUND));
            let (what, kind) = name.split_once("-break-")?;
            for (label, w, p) in warning_break(what, kind)? {
                panel::set_width(w);
                let look = panel::Look { scale, icon: &crate::app_icon, pick: None, fix: None, act: None, update_strip: None, preparing_elapsed: None, late_from: None, waking_exit: None };
                col = col.child(div().flex().flex_col().gap(px(4.0))
                    .child(div().text_size(px(11.0)).text_color(gpui::rgb(0x3355CC)).child(format!("{label} · {w} points")))
                    .child(div().w(px(w)).bg(crate::riso::col(crate::riso::ink::PAPER)).child(panel::footer(&p, &look))));
            }
            panel::set_width(panel::WIDTH);
            col.into_any_element()
        }
        // `footers`: the panel's bottom row in every state it has, `FOOTER_PITCH` apart, to hold a
        // ruler to: whatever stands in it, its words stand on one line. `footers-changed`: with keys people
        // are likely to pick; `-long`: the longest there are; `-waiting`: some that have none. Any with
        // `-narrow`: on the narrowest paper.
        #[cfg(feature = "tooling")]
        _ if name == "footers" || name.starts_with("footers-") => {
            use crate::panel_keys::{Action, Keymap, Saved, named};
            let chosen: &[(Action, &str)] = if name.contains("-changed") {
                &[(Action::Replace, "cmd-enter"), (Action::NextTone, "right"), (Action::TryAgain, "f5"), (Action::UndoFix, "x")]
            } else if name.contains("-long") {
                &[(Action::Replace, "ctrl-alt-shift-backspace"), (Action::NextTone, "ctrl-alt-shift-f12"), (Action::TryAgain, "ctrl-alt-shift-f11"), (Action::NextFix, "ctrl-alt-shift-down"), (Action::UndoFix, "ctrl-alt-shift-space")]
            } else {
                &[]
            };
            let mut saved = Saved::default();
            for (a, key) in chosen {
                saved.choose(&Keymap::of(&saved, [None, None]), *a, named(key)?);
            }
            if name.contains("-waiting") {
                let taken = format!(r#"{{"nextFix":{},"copy":{}}}"#, serde_json::to_string(&named("space")?).ok()?, serde_json::to_string(&named("tab")?).ok()?);
                saved = serde_json::from_str(&taken).ok()?;
            }
            let keys = Keymap::of(&saved, [None, None]);
            if name.ends_with("-narrow") {
                panel::set_width(panel::MIN_WIDTH);
            }
            let mut col = div().flex().flex_col().size_full().bg(crate::riso::col(crate::riso::ink::PAPER));
            for (p, waited) in footers() {
                let p = crate::model::Panel { keys: keys.clone(), ..p };
                let look = panel::Look { scale, icon: &crate::app_icon, pick: None, fix: None, act: None, update_strip: None, preparing_elapsed: waited, late_from: None, waking_exit: None };
                col = col.child(div().flex().flex_col().flex_none().justify_center().h(px(FOOTER_PITCH)).child(panel::footer(&p, &look)));
            }
            col.into_any_element()
        }
        // `loading-break-ui`: worst-case stress sheet for the waking footer across widths, tones,
        // update strip, scripts, empty/1-char/long scrolling drafts, and exit dissolve.
        #[cfg(feature = "tooling")]
        "loading-break-ui" => {
            let noop = crate::interact::act(|_, _| {});
            let mut col = div().flex().flex_col().gap(px(20.0)).p(px(24.0)).size_full().bg(crate::riso::col(crate::riso::hue::GROUND));

            // 1. 620 pt · multi-script + unbreakable URL + 6 long custom tones + update strip + Beat 3
            panel::set_width(panel::WIDTH);
            panel::set_max_body(138.0);
            let p1 = crate::model::Panel {
                original: "Đặng Thị Ngọc Hân 👩🏽‍💻 نور الهدى عبد الرحمن 王秀英 bartholomew.fitzgerald@northwind-industries-holdings.example.com https://example.com/workspaces/acme/projects/q3-launch/docs/9f8e7d6c5b4a?tab=comments&filter=unresolved\n\n".repeat(4),
                tones: vec![
                    "Fix".into(),
                    "Senior Product Design Engineer".into(),
                    "Benachrichtigungseinstellungen".into(),
                    "Paramètres de confidentialité".into(),
                    "Friendly".into(),
                    "Clearer".into(),
                ],
                selected: 1,
                phase: crate::model::Phase::Preparing,
                ..opening::panel_state()
            };
            let t_panel = if at > 0.0 { at as f32 } else { 7.4 };
            let l1 = panel::Look {
                scale,
                icon: &crate::app_icon,
                pick: None, fix: None,
                act: None,
                update_strip: Some(("Update needed".into(), "Install".into(), noop.clone())),
                preparing_elapsed: Some(t_panel),
                late_from: None,
                waking_exit: None,
            };
            col = col.child(panel::panel(&p1, &l1));
            panel::set_max_body(f32::INFINITY);

            // 2. 340 pt borderline narrow (Beat 3 falls back cleanly to HONEST/earlier beat) + Writing…
            panel::set_width(340.0);
            let p2 = crate::model::Panel {
                original: "J".into(),
                selected: 1,
                phase: crate::model::Phase::Preparing,
                ..opening::panel_state()
            };
            let l2 = panel::Look {
                scale,
                icon: &crate::app_icon,
                pick: None, fix: None,
                act: None,
                update_strip: Some(("Update ready".into(), "Install".into(), noop.clone())),
                preparing_elapsed: Some(7.4),
                late_from: None,
                waking_exit: None,
            };
            col = col.child(panel::panel(&p2, &l2));

            // 3. 280 pt minimum width + empty draft "" + Writing… + update strip
            panel::set_width(panel::MIN_WIDTH);
            let p3 = crate::model::Panel {
                original: String::new(),
                selected: 1,
                phase: crate::model::Phase::Preparing,
                ..opening::panel_state()
            };
            let l3 = panel::Look {
                scale,
                icon: &crate::app_icon,
                pick: None, fix: None,
                act: None,
                update_strip: Some(("Update needed".into(), "Install".into(), noop)),
                preparing_elapsed: Some(7.4),
                late_from: None,
                waking_exit: None,
            };
            col = col.child(panel::panel(&p3, &l3));

            // 4. 620 pt · waking exit dissolve mid-fade (Phase::Generating("") with waking_exit at 65 ms)
            panel::set_width(panel::WIDTH);
            let p4 = crate::model::Panel {
                original: "hey, i have checked the PR and its look fine".into(),
                phase: crate::model::Phase::Generating(String::new()),
                ..opening::panel_state()
            };
            let l4 = panel::Look {
                scale,
                icon: &crate::app_icon,
                pick: None, fix: None,
                act: None,
                update_strip: None,
                preparing_elapsed: None,
                late_from: None,
                waking_exit: Some((7.4, 0.065)),
            };
            col = col.child(panel::panel(&p4, &l4));
            col.into_any_element()
        }
        "slips" => slips_sheet(scale).into_any_element(),
        // The menu bar's page once a check has found a new Iris (`slip-new-iris`), in an Iris that can't put
        // it in by itself (`-download`), in one opened from its download (`-move`), and when it's needed
        // (`-needed`).
        "slip-new-iris" | "slip-new-iris-download" | "slip-new-iris-move" | "slip-new-iris-needed" => {
            use crate::updater::{Phase, Status};
            let (tag, page, zip) = ("v0.16.0".to_string(), crate::updater::RELEASES.to_string(), Some("https://example.invalid/Iris.zip".to_string()));
            let status = match name {
                "slip-new-iris" => Status::NewRelease(tag, page, zip),
                "slip-new-iris-needed" => Status::RequiredRelease(tag, page, zip, "This version can paste the wrong text in some chat apps. Updating takes about a minute.".into()),
                _ => Status::NewRelease(tag, page, None),
            };
            let found = Phase::Answered(status, std::time::Instant::now());
            if name == "slip-new-iris-move" {
                crate::move_in::pretend("download");
            }
            let page = crate::live_slip::update_page(&found, &crate::update_policy::Verdict::Unknown, &crate::update_install::InstallPhase::Idle, false);
            crate::move_in::pretend("download-off");
            let st = Slip { page: Some(page), engine: Engine::Ready, groups: rows(false, true, true), highlighted: None, busy: vec![], setup_line: None, setup_garden: None, update_line: None, problem_line: None, updating: None };
            div().size_full().bg(crate::riso::col(crate::riso::hue::GROUND)).flex().items_center().justify_center().p(px(20.0))
                .child(slip::slip(&st, 1000.0, scale)).into_any_element()
        }
        "toasts" => crate::toast::sheet(scale).into_any_element(),
        // The note beside System Settings (`guide`, `guide-some`, `guide-add`, `guide-stop`).
        "guide" | "guide-some" | "guide-add" | "guide-stop" => {
            let help = match name {
                "guide" => crate::app_access::Help::Every,
                "guide-some" => crate::app_access::Help::Some,
                "guide-add" => crate::app_access::Help::Add("Notes".into()),
                _ => crate::app_access::Help::StopAsking("TextEdit".into()),
            };
            div().size_full().bg(crate::riso::col(crate::riso::hue::I3)).child(crate::setup::allow_apps::note(&help, -1.0, (at > 0.0).then_some(at), crate::interact::act(|_, _| {}), scale)).into_any_element()
        }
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
        // Every icon that moves, still and at each tenth of its move.
        #[cfg(feature = "tooling")]
        "icon-moves" => crate::icon_moves::sheet(scale).into_any_element(),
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
        // `-by-hand`, `-downloading`, `-failed`).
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
                .child(crate::update_gate::gate_picture(&model, scale))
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
                    other: None, warning: false,
                    progress: Some(0.54),
                }),
            };
            let t = if at > 0.0 { 1000.001 + at } else { 1000.0 };
            div().size_full().bg(crate::riso::col(crate::riso::hue::GROUND))
                .flex().items_center().justify_center().p(px(20.0))
                .child(slip::slip(&st, t, scale)).into_any_element()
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
                    title: "Couldn't update".into(),
                    lead: "Couldn't reach GitHub. Check your connection and try again.".into(),
                    outcome: Outcome::NotInstalled,
                    changes: vec![],
                    button: Some("Download"),
                    other: None, warning: true,
                    progress: None,
                }),
            };
            div().size_full().bg(crate::riso::col(crate::riso::hue::GROUND))
                .flex().items_center().justify_center().p(px(20.0))
                .child(slip::slip(&st, 1000.0, scale)).into_any_element()
        }
        // Iris has stopped too often to be started again: the only time the slip has Report this.
        "slip-keeps-stopping" => {
            let st = Slip {
                engine: Engine::Idle,
                groups: slip::with_report(slip::rows_for_engine(false, true, Engine::Idle, None), true),
                highlighted: Some("report"),
                busy: vec![],
                setup_line: None,
                setup_garden: None,
                update_line: None,
                problem_line: Some("Iris keeps stopping. Quit and reopen Iris.".into()),
                updating: None,
                page: None,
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
            if at > 0.0 {
                v.garden_t = 1000.001 + at;
            }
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
        // Settings › Updates and the menu bar's Updates page as the app itself draws them when an
        // update didn't install, on an Iris that can put a new one in its own place.
        #[cfg(feature = "tooling")]
        "settings-updates-install-failed" | "settings-updates-required-failed" | "settings-updates-install-failed-narrow" | "settings-updates-install-blocked" | "settings-updates-auto-off" => {
            let page = crate::settings::Page::Updates;
            let height = crate::settings::asked_height().unwrap_or(page.snapshot_height());
            let mut v = crate::settings::Values::default();
            if name.ends_with("auto-off") {
                v.auto_check_updates = false;
            } else {
                let found = if name.contains("required") {
                    crate::updater::Status::RequiredRelease("v0.15.0".into(), crate::updater::RELEASES.into(), Some("https://example.com/Iris.zip".into()), "This version can paste the wrong text in some chat apps.".into())
                } else {
                    found_release()
                };
                v.update_check = Some(crate::pages::updates::from_watch_status(found));
                v.install_phase = Some(install_failed(OFFLINE));
                if name.ends_with("blocked") {
                    v.install_phase = None;
                    v.last_install_error = Some(crate::update_install::BLOCKED.into());
                }
            }
            // The narrowest Settings goes.
            if name.ends_with("narrow") {
                let press = |_: crate::settings::Page| -> Box<dyn Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App)> { Box::new(|_, _, _| {}) };
                let turn = crate::settings::Turn { press: &press };
                let window = crate::settings::window_live(page, &v, &turn, (680.0, height), Some(&gpui::ScrollHandle::new()), None, &crate::settings::Ctx { scale });
                return Some(div().w(px(680.0)).h(px(height)).overflow_hidden().child(window).into_any_element());
            }
            crate::settings::window(page, &v, height, &crate::settings::Ctx { scale }).into_any_element()
        }
        // `progress-line`: the line every download and update draws, from its first figures to its last,
        // at the width of the menu bar's page and of Settings.
        #[cfg(feature = "tooling")]
        "progress-line" => {
            let mut col = div().flex().flex_col().size_full().p(px(20.0)).gap(px(22.0)).bg(crate::riso::col(crate::riso::ink::PAPER));
            for f in [0.02, 0.09, 0.54, 0.97, 1.0] {
                col = col.child(div().flex().flex_row().gap(px(40.0))
                    .child(slip::progress_track(f, 250.0, scale)).child(slip::progress_track(f, 420.0, scale)));
            }
            col.into_any_element()
        }
        #[cfg(feature = "tooling")]
        // An update that didn't install, on the menu bar's page: one another go may put right, at the
        // slip's usual width, and one only the download will, at its narrowest.
        "slip-updates-install-failed" | "slip-updates-install-blocked" => {
            crate::update_install::pretend_can_self_update();
            let blocked = name.ends_with("blocked");
            let failed = if blocked { install_failed(crate::update_install::BLOCKED) } else { install_failed(OFFLINE) };
            let page = crate::live_slip::update_page(&crate::updater::Phase::Idle, &crate::update_policy::Verdict::Unknown, &failed, false);
            let st = Slip {
                engine: Engine::Ready,
                groups: slip::rows_for_engine(false, true, Engine::Ready, None),
                highlighted: None,
                busy: vec![],
                setup_line: None,
                setup_garden: None,
                update_line: None,
                problem_line: None,
                updating: None,
                page: Some(page),
            };
            slip::set_max_width(if blocked { slip::MIN_WIDTH } else { slip::MAX_WIDTH });
            let el = slip::slip(&st, 1000.0, scale);
            slip::set_max_width(slip::MAX_WIDTH);
            div().size_full().bg(crate::riso::col(crate::riso::hue::GROUND))
                .flex().items_center().justify_center().p(px(20.0))
                .child(el).into_any_element()
        }
        "settings-shortcuts-taken" | "settings-shortcuts-taken-by-macos" | "settings-shortcuts-taken-both" => {
            let page = crate::settings::Page::Shortcuts;
            let height = crate::settings::asked_height().unwrap_or(page.snapshot_height());
            let mut v = crate::settings::Values::default();
            let by = if name.ends_with("macos") { crate::hotkey::Holder::System } else { crate::hotkey::Holder::App };
            let taken = |action, trigger| Some(crate::hotkey::Conflict { action, trigger, by });
            v.conflicts[0] = taken(crate::hotkey::Action::Open, v.open_shortcut);
            if name.ends_with("both") {
                // The widest keys there are: control option shift command F12.
                let wide = crate::store::Trigger::Keys(crate::store::KeyCombo { key_code: 111, modifiers: 0x1B00 });
                v.quick_fix = Some(wide);
                v.conflicts[1] = taken(crate::hotkey::Action::QuickFix, wide);
            }
            crate::settings::window(page, &v, height, &crate::settings::Ctx { scale }).into_any_element()
        }
        // Dev-only `$break-ui` stress scenes for the unified update garden across Settings › Updates
        // (`window_live` at 680/940/1440) and the Menu Bar `← back` updating sub-page (220/286 pt).
        #[cfg(feature = "tooling")]
        "updates-break-ui-settings" => {
            let press = |_: crate::settings::Page| -> Box<dyn Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App)> { Box::new(|_, _, _| {}) };
            let turn = crate::settings::Turn { press: &press };
            let scroll = gpui::ScrollHandle::new();
            let make_win = |vw: f32, v: crate::settings::Values| {
                div().w(px(vw)).h(px(470.0)).overflow_hidden().child(
                    crate::settings::window_live(crate::settings::Page::Updates, &v, &turn, (vw, 470.0), Some(&scroll), None, &crate::settings::Ctx { scale }),
                )
            };
            // 1. 680 pt minimum width · 0% download (total: None) + Cancel button + live t
            let mut v1 = crate::settings::Values::default();
            v1.install_phase = Some(crate::update_install::InstallPhase::Downloading {
                target: "0.9.16".into(),
                downloaded: 0,
                total: None,
                staged_only: false,
            });
            v1.garden_t = 1001.4;
            // 2. 680 pt minimum width · 99% WaitingSafeToQuit with long multi-script + URL reason (full bloom + 6 butterflies)
            let mut v2 = crate::settings::Values::default();
            v2.install_phase = Some(crate::update_install::InstallPhase::WaitingSafeToQuit {
                target: "0.9.16".into(),
                reason: "Waiting until Aleksandra Wiśniewska-Kowalczyk finishes editing https://example.com/workspaces/northwind-holdings/docs/9f8e7d6c5b4a?tab=comments&filter=unresolved (Đặng Thị Ngọc Hân 👩🏽‍💻 نور الهدى 王秀英)".into(),
            });
            v2.garden_t = 1002.6;
            // 3. 680 pt minimum width · huge 999.9 of 1024.0 MB (98%) + Cancel + live ticker
            let mut v3 = crate::settings::Values::default();
            v3.install_phase = Some(crate::update_install::InstallPhase::Downloading {
                target: "0.9.16".into(),
                downloaded: 999_900_000,
                total: Some(1_024_000_000),
                staged_only: false,
            });
            v3.garden_t = 1003.2;
            // 4. 940 pt · Check::Updating with NaN progress (adversarial non-finite progress test!)
            let mut v4 = crate::settings::Values::default();
            v4.update_check = Some(crate::pages::updates::Check::Updating);
            v4.update_progress = Some(f64::NAN);
            v4.garden_t = 1002.0;

            div()
                .flex()
                .flex_col()
                .gap(px(20.0))
                .p(px(20.0))
                .size_full()
                .bg(crate::riso::col(crate::riso::hue::GROUND))
                .child(div().flex().flex_row().gap(px(20.0)).child(make_win(680.0, v1)).child(make_win(680.0, v2)))
                .child(div().flex().flex_row().gap(px(20.0)).child(make_win(680.0, v3)).child(make_win(940.0, v4)))
                .into_any_element()
        }
        #[cfg(feature = "tooling")]
        "updates-break-ui-slip" => {
            let make_slip = |max_w: f32, page: Page, t: f64| {
                crate::slip::set_max_width(max_w);
                let st = Slip {
                    engine: Engine::Ready,
                    groups: slip::rows_for_engine(false, true, Engine::Ready, None),
                    highlighted: None,
                    busy: vec![],
                    setup_line: None,
                    setup_garden: None,
                    update_line: None,
                    problem_line: None,
                    updating: page.progress,
                    page: Some(page),
                };
                let el = slip::slip(&st, t, scale);
                crate::slip::set_max_width(crate::slip::MAX_WIDTH);
                el
            };
            // 1. 220 pt minimum slip width · 0% download + Cancel button
            let s1 = make_slip(220.0, Page {
                title: "Updating".into(),
                lead: "Starting download…".into(),
                outcome: Outcome::Updating,
                changes: vec![],
                button: Some("Cancel"),
                other: None, warning: false,
                progress: Some(0.02),
            }, 1001.4);
            // 2. 220 pt minimum slip width · 99% full-bloom + 6 butterflies + long unbreakable URL / CJK / RTL lead
            let s2 = make_slip(220.0, Page {
                title: "Updating".into(),
                lead: "Waiting until Đặng Thị Ngọc Hân finishes https://example.com/workspaces/northwind-industries-holdings/docs/9f8e7d6c5b4a?tab=comments نور الهدى 王秀英".into(),
                outcome: Outcome::Updating,
                changes: vec![],
                button: None,
                other: None, warning: false,
                progress: Some(0.99),
            }, 1002.6);
            // 3. 286 pt default width · empty lead "" + 100% progress + Cancel button
            let s3 = make_slip(286.0, Page {
                title: "Updating".into(),
                lead: "".into(),
                outcome: Outcome::Updating,
                changes: vec![],
                button: Some("Cancel"),
                other: None, warning: false,
                progress: Some(1.0),
            }, 1002.0);
            // 4. 286 pt default width · NaN progress + indeterminate None progress
            let s4 = make_slip(286.0, Page {
                title: "Updating".into(),
                lead: "999.9 of 1024.0 MB".into(),
                outcome: Outcome::Updating,
                changes: vec![],
                button: Some("Cancel"),
                other: None, warning: false,
                progress: Some(f64::NAN),
            }, 1003.1);
            let s5 = make_slip(286.0, Page {
                title: "The new Iris is ready".into(),
                lead: "Finish your current message, then Iris will reopen.".into(),
                outcome: Outcome::Updating,
                changes: vec![],
                button: None,
                other: None, warning: false,
                progress: None,
            }, 1002.0);
            div()
                .flex()
                .flex_col()
                .gap(px(24.0))
                .p(px(24.0))
                .size_full()
                .bg(crate::riso::col(crate::riso::hue::GROUND))
                .child(div().flex().flex_row().gap(px(24.0)).items_start().child(s1).child(s2).child(s3))
                .child(div().flex().flex_row().gap(px(24.0)).items_start().child(s4).child(s5))
                .into_any_element()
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
            if at > 0.0 {
                v.garden_t = 1000.001 + at;
            }
            crate::settings::window(page, &v, height, &crate::settings::Ctx { scale }).into_any_element()
        }
        // General with the worst realistic values (`general_worst_case`), beside the demo's
        // `settings-general` / `settings-live-general`: the whole page, or the live window at
        // any `--size` (680 wide is the narrowest Settings goes).
        "settings-general-worst" => {
            let page = crate::settings::Page::General;
            let height = crate::settings::asked_height().unwrap_or(page.snapshot_height() + 120.0);
            crate::settings::window(page, &general_worst_case(), height, &crate::settings::Ctx { scale }).into_any_element()
        }
        "settings-live-general-worst" => {
            let press = |_: crate::settings::Page| -> Box<dyn Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App)> { Box::new(|_, _, _| {}) };
            let turn = crate::settings::Turn { press: &press };
            let viewport = crate::settings::asked_size().unwrap_or((crate::settings::WIDTH, crate::settings::TITLE_BAR + crate::settings::LIVE_H));
            let scroll = gpui::ScrollHandle::new();
            crate::settings::window_live(crate::settings::Page::General, &general_worst_case(), &turn, viewport, Some(&scroll), None, &crate::settings::Ctx { scale }).into_any_element()
        }
        // The live window (`settings::window_live`) as it opens, its page scrolled to the top:
        // `--size 940x768` (or any resized viewport, optionally `settings-live-<page>`).
        "settings-live" => {
            let press = |_: crate::settings::Page| -> Box<dyn Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App)> { Box::new(|_, _, _| {}) };
            let turn = crate::settings::Turn { press: &press };
            let viewport = crate::settings::asked_size().unwrap_or((crate::settings::WIDTH, crate::settings::TITLE_BAR + crate::settings::LIVE_H));
            crate::settings::window_live(crate::settings::Page::General, &crate::settings::Values::default(), &turn, viewport, None, None, &crate::settings::Ctx { scale }).into_any_element()
        }
        // The sheet a report is written on, over the live window (`report-<empty|written|hindi|full|
        // copied|opened|failed|no-app|no-names|newer>`, `--size 680x420` for the narrowest).
        #[cfg(feature = "tooling")]
        _ if name.starts_with("report-") => {
            let viewport = crate::settings::asked_size().unwrap_or((crate::settings::WIDTH, crate::settings::TITLE_BAR + crate::settings::LIVE_H));
            let under = build("settings-live", at, scale, paper_h)?;
            let shown = crate::report_sheet::sample(&name["report-".len()..])?;
            div().size_full().relative().child(under).child(crate::report_sheet::picture(&shown, viewport.0, viewport.1, scale)).into_any_element()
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
                "1-allow-apps-grant" => "1-allow-apps",
                "1-allow-apps-some-grant" => "1-allow-apps-some",
                "0-hello-hover" => "0-hello",
                other => other,
            };
            let mut state = crate::setup::states().into_iter().find(|s| s.id == base_id)?;
            state.live = Some(crate::setup::storyboard_scrub_live(id, at));
            let viewport = crate::settings::asked_size().unwrap_or((crate::setup::WIDTH, crate::settings::TITLE_BAR + crate::setup::HEIGHT));
            let scroll = gpui::ScrollHandle::new();
            crate::setup::live_window(&state, viewport, crate::setup::GARDEN_T + at.max(0.001), scale, &scroll).into_any_element()
        }
        // Setup's error band part-way open or closed, `--at <seconds>` after it starts
        // (`--scene setup-tear-1-allow-stuck --at 0.08`, `setup-untear-3-try-shortcut-taken --at 0.05`).
        #[cfg(feature = "tooling")]
        _ if name.starts_with("setup-tear-") || name.starts_with("setup-untear-") => {
            let opening = name.starts_with("setup-tear-");
            let id = name.trim_start_matches("setup-tear-").trim_start_matches("setup-untear-");
            let state = crate::setup::tear_scrub(id, opening, at)?;
            let viewport = crate::settings::asked_size().unwrap_or((crate::setup::WIDTH, crate::settings::TITLE_BAR + crate::setup::HEIGHT));
            let scroll = gpui::ScrollHandle::new();
            crate::setup::live_window(&state, viewport, crate::setup::GARDEN_T + 10.0, scale, &scroll).into_any_element()
        }
        // The README's picture of Words (`ReadmeImages`): the page with sample words in it.
        "readme-words" => {
            let page = crate::settings::Page::Words;
            let height = crate::settings::asked_height().unwrap_or(page.snapshot_height());
            let mut v = crate::settings::Values::default();
            v.glossary = ["Northwind", "OKR", "Kubernetes", "ACME-2041"].map(String::from).into();
            crate::settings::window(page, &v, height, &crate::settings::Ctx { scale }).into_any_element()
        }
        // Try Bench interactive states (`try-bench-open`, `try-bench-quick`, `try-bench-listening`,
        // `try-bench-error`, `try-bench-warn`, `try-bench-tap`, `try-bench-hold`, `try-bench-off`).
        _ if name.starts_with("try-bench-") => {
            use crate::pages::shortcuts::{ACTION_OPEN, BenchState, Recording, Slot};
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
                    v.recording = Some(Recording { held_mods: carbon::CONTROL | carbon::OPTION, ..Recording::of(Slot::Everywhere(ACTION_OPEN)) });
                }
                "listening-quick" => {
                    v.recording = Some(Recording::of(Slot::Everywhere(crate::pages::shortcuts::ACTION_QUICK_FIX)));
                }
                "error" => {
                    let cmd_c = KeyCombo { key_code: 8, modifiers: if crate::keys::is_mac() { carbon::CMD } else { carbon::CONTROL } };
                    v.recording = Some(Recording {
                        attempted: Some(Trigger::Keys(cmd_c)),
                        problem: Some(Problem::ReservedBySystem("Copy")),
                        ..Recording::of(Slot::Everywhere(ACTION_OPEN))
                    });
                }
                "warn" => {
                    let warn_k = if crate::keys::is_mac() {
                        (KeyCombo { key_code: 40, modifiers: carbon::CMD }, "Slack's quick switcher")
                    } else {
                        (KeyCombo { key_code: 11, modifiers: carbon::CONTROL }, "Bold in most editors")
                    };
                    v.recording = Some(Recording {
                        listening: false,
                        attempted: Some(Trigger::Keys(warn_k.0)),
                        problem: Some(Problem::CommonConflict(warn_k.1)),
                        pending: Some(Trigger::Keys(warn_k.0)),
                        ..Recording::of(Slot::Everywhere(ACTION_OPEN))
                    });
                }
                "tap" => {
                    let easy = crate::keys::easy_tap_twice();
                    let hold_key = if crate::keys::is_mac() { SingleKey::LeftOption } else { SingleKey::LeftControl };
                    v.open_shortcut = Trigger::TapTwice(easy);
                    v.quick_fix = Some(Trigger::Hold(hold_key));
                    v.bench.note_text = "now try it".into();
                }
                "blocked" => {
                    let easy = crate::keys::easy_tap_twice();
                    v.open_shortcut = Trigger::TapTwice(easy);
                    v.listener_status = crate::hotkey::ListenerStatus::NeedsInputMonitoring;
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
        // Settings › Shortcuts › In the panel, at a moment (`panel-keys-listening`, `-held`, `-swap`, `-swap-long-name`,
        // `-taken`, `-numbers`, `-cant`, `-landed`, `-changed`, `-long`, `-long-swap`, `-no-key`,
        // `-no-key-yet`), the page whole.
        _ if name.starts_with("panel-keys-") => {
            use crate::pages::shortcuts::{Landed, Recording, Slot};
            use crate::panel_keys::{Action, Keymap, Saved, named};
            use crate::store::{Trigger, carbon};
            let page = crate::settings::Page::Shortcuts;
            let height = crate::settings::asked_height().unwrap_or(page.snapshot_height());
            let mut v = crate::settings::Values::default();
            let everywhere = [Some(v.open_shortcut), v.quick_fix];
            let mut saved = Saved::default();
            let mut choose = |a, key: &str| {
                let map = Keymap::of(&saved, everywhere);
                saved.choose(&map, a, named(key).unwrap());
            };
            let long = "ctrl-alt-shift-backspace";
            // `-window`: in the window as it opens, scrolled to the list.
            let state = &name["panel-keys-".len()..];
            let (state, in_window) = state.strip_suffix("-window").map_or((state, false), |s| (s, true));
            // The key being changed, what's held, and what was pressed.
            let (mut on, mut held, mut tried) = (None, 0, None);
            match state {
                "rest" => {}
                "listening" => on = Some(Action::NextTone),
                "held" => (on, held) = (Some(Action::NextTone), carbon::CONTROL | carbon::OPTION),
                "swap" => (on, tried) = (Some(Action::Copy), Some("r")),
                "swap-long-name" => (on, tried) = (Some(Action::UndoFix), Some("down")),
                "taken" => (on, tried) = (Some(Action::Copy), Some(if crate::keys::is_mac() { "cmd-tab" } else { "alt-tab" })),
                "numbers" => (on, tried) = (Some(Action::TryAgain), Some("3")),
                "cant" => on = Some(Action::PreviousFix),
                "landed" => {
                    on = Some(Action::NextTone);
                    choose(Action::NextTone, "g");
                }
                "changed" => {
                    choose(Action::NextTone, "right");
                    choose(Action::TryAgain, "f5");
                    choose(Action::Copy, "r");
                }
                "long" => {
                    choose(Action::NextTone, long);
                    choose(Action::Replace, "cmd-enter");
                }
                "long-swap" => {
                    choose(Action::NextTone, long);
                    (on, tried) = (Some(Action::PreviousTone), Some(long));
                }
                "long-back" => {
                    choose(Action::NextTone, long);
                    (on, tried) = (Some(Action::NextTone), Some("shift-tab"));
                }
                "no-key" | "no-key-yet" => {
                    on = (state == "no-key-yet").then_some(Action::UndoFix);
                    let file = format!(r#"{{"nextTone":{}}}"#, serde_json::to_string(&named("space")?).ok()?);
                    saved = serde_json::from_str(&file).ok()?;
                }
                _ => return None,
            }
            v.panel_keys = Keymap::of(&saved, everywhere);
            let key = tried.and_then(named);
            let problem = on.and_then(|a| key.and_then(|k| v.panel_keys.problem(a, k, everywhere)));
            let problem = if state == "cant" { Some(crate::keys::Problem::NotAPanelKey) } else { problem };
            v.recording = on.map(|a| Recording {
                held_mods: held,
                attempted: key.map(Trigger::Keys),
                pending: key.filter(|_| problem.as_ref().is_some_and(|p| !p.is_blocking())).map(Trigger::Keys),
                problem,
                landed: (state == "landed").then(|| Landed { key: named("g").unwrap(), was: a.default_key() }),
                ..Recording::of(Slot::Panel(a))
            });
            let viewport = crate::settings::asked_size().unwrap_or((crate::settings::WIDTH, height));
            if in_window || (viewport.0 - crate::settings::WIDTH).abs() > 1.0 {
                let press = |_: crate::settings::Page| -> Box<dyn Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App)> { Box::new(|_, _, _| {}) };
                let turn = crate::settings::Turn { press: &press };
                let scroll = gpui::ScrollHandle::new();
                if in_window {
                    scroll.set_offset(gpui::point(px(0.0), px(-624.0)));
                }
                crate::settings::window_live(page, &v, &turn, viewport, Some(&scroll), None, &crate::settings::Ctx { scale }).into_any_element()
            } else {
                crate::settings::window(page, &v, height, &crate::settings::Ctx { scale }).into_any_element()
            }
        }
        // About's journal at a view (`settings-about-journal-0` closed … `-2`; `-1-flap` with the
        // flap out), the page whole.
        _ if name.starts_with("settings-about-journal-") => {
            let rest = &name["settings-about-journal-".len()..];
            // `turn-<from>-<to>-<percent>[-flap]`: a page caught partway through turning (with the flap out).
            if let Some(t) = rest.strip_prefix("turn-") {
                let n: Vec<usize> = t.split('-').filter_map(|x| x.parse().ok()).collect();
                let [from, to, pct] = n[..] else { return None };
                crate::pages::journal::show_turn(from, to, pct as f32 / 100.0, t.ends_with("-flap"));
                let page = crate::settings::Page::About;
                let height = crate::settings::asked_height().unwrap_or(page.snapshot_height());
                return Some(crate::settings::window(page, &crate::settings::Values::default(), height, &crate::settings::Ctx { scale }).into_any_element());
            }
            // `swap-<percent>`: 02 with IRIS partway through being cut anew by a click.
            if let Some(f) = rest.strip_prefix("swap-") {
                crate::pages::journal::show_swap(f.parse::<f32>().ok()? / 100.0);
                let page = crate::settings::Page::About;
                let height = crate::settings::asked_height().unwrap_or(page.snapshot_height());
                return Some(crate::settings::window(page, &crate::settings::Values::default(), height, &crate::settings::Ctx { scale }).into_any_element());
            }
            // `roll-<n>`: 02 with IRIS cut its `n`th way (as `n` clicks on it leave it).
            if let Some(f) = rest.strip_prefix("roll-") {
                crate::pages::journal::show_roll(f.parse().ok()?);
                let page = crate::settings::Page::About;
                let height = crate::settings::asked_height().unwrap_or(page.snapshot_height());
                return Some(crate::settings::window(page, &crate::settings::Values::default(), height, &crate::settings::Ctx { scale }).into_any_element());
            }
            // `shine-<x>-<y>`: 02 with the pointer holding the light at x%, y% of its sticker.
            if let Some(f) = rest.strip_prefix("shine-") {
                let n: Vec<f32> = f.split('-').filter_map(|x| x.parse().ok()).collect();
                let [x, y] = n[..] else { return None };
                crate::pages::journal::show_shine(x / 100.0, y / 100.0);
                let page = crate::settings::Page::About;
                let height = crate::settings::asked_height().unwrap_or(page.snapshot_height());
                return Some(crate::settings::window(page, &crate::settings::Values::default(), height, &crate::settings::Ctx { scale }).into_any_element());
            }
            // `sweep-<percent>`: 02 with the light partway over its foil sticker.
            if let Some(f) = rest.strip_prefix("sweep-") {
                crate::pages::journal::show_sweep(f.parse::<f32>().ok()? / 100.0);
                let page = crate::settings::Page::About;
                let height = crate::settings::asked_height().unwrap_or(page.snapshot_height());
                return Some(crate::settings::window(page, &crate::settings::Values::default(), height, &crate::settings::Ctx { scale }).into_any_element());
            }
            // `fold-<view>-<percent>-<out|in>`: the flap caught partway through folding.
            if let Some(f) = rest.strip_prefix("fold-") {
                let n: Vec<usize> = f.split('-').filter_map(|x| x.parse().ok()).collect();
                let [view, pct] = n[..] else { return None };
                crate::pages::journal::show_fold(view, pct as f32 / 100.0, f.ends_with("-out"));
                let page = crate::settings::Page::About;
                let height = crate::settings::asked_height().unwrap_or(page.snapshot_height());
                return Some(crate::settings::window(page, &crate::settings::Values::default(), height, &crate::settings::Ctx { scale }).into_any_element());
            }
            let flap = rest.ends_with("-flap");
            let view: usize = rest.trim_end_matches("-flap").parse().ok()?;
            crate::pages::journal::show(view, flap);
            let page = crate::settings::Page::About;
            let height = crate::settings::asked_height().unwrap_or(page.snapshot_height());
            crate::settings::window(page, &crate::settings::Values::default(), height, &crate::settings::Ctx { scale }).into_any_element()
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
                    loading_for: None,
                    chosen: crate::model_compare::recommended(crate::model_compare::mac_memory_gb()).into(),
                    models: vec![],
                    recommended: crate::model_compare::recommended(crate::model_compare::mac_memory_gb()).into(),
                    crossing: None,
                    garden_t: 1000.0 + at,
                    place: crate::live_place::Shown::usual(),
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
    let taken = Slip { problem_line: slip::conflict_line([Some(crate::hotkey::Conflict { action: crate::hotkey::Action::Open, trigger: crate::store::Trigger::Keys(crate::store::KeyCombo::OPEN), by: crate::hotkey::Holder::App }), None]), ..base(Engine::Ready, rows(true, true, true), Some("check")) };
    let setup = Slip { setup_line: Some("Step 2 of 3: get the model.".into()), ..base(Engine::Idle, rows(false, false, false), Some("check")) };
    let updating = Slip { updating: Some(0.8), ..base(Engine::Ready, rows(false, true, true), None) };
    let t = 1000.0;
    let row = || div().flex().flex_row().gap(px(40.0)).items_start().ml(px(-293.0)).flex_none();
    let mut first = row();
    for st in [resting, downloading, taken, setup] {
        first = first.child(slip::slip(&st, t, scale));
    }
    let up_to_date = Slip { page: Some(Page { title: "Up to date".into(), lead: "You have the latest Iris.".into(), outcome: Outcome::UpToDate, changes: vec![], button: None, other: None, warning: false, progress: None }),
        ..base(Engine::Ready, rows(false, true, true), None) };
    let changes = Slip { page: Some(Page { title: "2 new changes".into(), lead: "Ready to install.".into(), outcome: Outcome::Changes(2),
        changes: vec!["The menu bar flower in pen, with the pink plate".into(), "Names each fix in the margin".into()], button: None, other: None, warning: false, progress: None }),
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

/// Settings › General with the worst values a real person meets at once: starting in a custom
/// tone at the 20-character cap (`ToneList::MAX_LABEL_CHARS`), Open at login refused with the
/// longest message it can show, the menu bar icon hidden but held up by an urgent update, and
/// the replace message off (so the undo-keys row fades).
fn general_worst_case() -> crate::settings::Values {
    let mut v = crate::settings::Values::default();
    v.modes = vec![
        ("fix".into(), "Fix".into()),
        ("professional".into(), "Professional".into()),
        ("custom-1".into(), "Weekly investor memo".into()),
    ];
    v.starts_in = 2;
    v.placement = 2;
    v.panel_when_clean = false;
    v.answer_cache = 1;
    v.notes = [false, true, true, false, true];
    v.open_at_login = true;
    v.login_problem = Some(crate::login_item::refused().into());
    v.hide_menu_bar_icon = true;
    v.flower_forced_visible = true;
    v
}

#[cfg(feature = "tooling")]
const FOOTER_PITCH: f32 = 60.0;

/// A new Iris that this copy can install itself.
#[cfg(feature = "tooling")]
fn found_release() -> crate::updater::Status {
    crate::updater::Status::NewRelease("v0.15.0".into(), crate::updater::RELEASES.into(), Some("https://example.com/Iris.zip".into()))
}

/// An update that couldn't download.
#[cfg(feature = "tooling")]
fn install_failed(message: &str) -> crate::update_install::InstallPhase {
    crate::update_install::InstallPhase::Failed {
        target: "0.15.0".into(),
        message: message.into(),
        manual_url: crate::updater::RELEASES.into(),
    }
}

#[cfg(feature = "tooling")]
const OFFLINE: &str = "Couldn't reach GitHub. Check your connection and try again.";

/// The panels whose bottom rows `footers` shows, and how long the model has been waking: every
/// state, each thing said while it wakes, a reason of each length, and an app whose name Iris's own
/// letters can't write.
#[cfg(feature = "tooling")]
fn footers() -> Vec<(crate::model::Panel, Option<f32>)> {
    use crate::model::{Answer, Panel, Phase, Verdict};
    let mut out: Vec<(Panel, Option<f32>)> = crate::model::states().into_iter().map(|s| (s.panel, None)).collect();
    let (fixed, waking) = (out[1].0.clone(), out[12].0.clone());
    out.extend([1.6, 3.9, 6.1, 8.4].map(|t| (waking.clone(), Some(t))));
    let (from, to) = ("i recieve alot of mail and its look fine but one thing need to change , its a apple", "I receive a lot of mail and it looks fine, but one thing needs to change, it's an apple");
    let picked = Panel { original: from.into(), phase: Phase::Done(Answer::fix(from, to, Some(Verdict::Minor), false)), ..fixed.clone() };
    out.extend((0..picked.changes().len()).map(|i| (Panel { picked: Some(i), ..picked.clone() }, None)));
    out.push((Panel { app_name: Some("微信".into()), ..fixed }, None));
    out
}

/// `update-failed-break`: what each one tries, how wide the page's words are, and the page.
#[cfg(feature = "tooling")]
#[allow(clippy::type_complexity)]
fn update_failed_break() -> Vec<(&'static str, f32, Box<dyn Fn() -> crate::settings::Values>)> {
    use crate::updater::Status;
    // Settings at its usual size and wider, at its narrowest, and narrower than it goes.
    let [usual, least, tiny] = [612.0f32, 423.0, 320.0];
    const ADMIN: &str = "Iris is running as administrator, so it can't update itself here. Download the installer instead.";
    // As long as a reason may be (`MAX_WHY_CHARS`, 160).
    const WHY: &str = "Version 0.15.0 can paste a fix over the wrong message when you switch chats quickly in Slack, Microsoft Teams or WhatsApp. Please update before you use it again.";
    let page = |tag: &'static str, why: Option<&'static str>, message: &'static str, staged: bool| -> Box<dyn Fn() -> crate::settings::Values> {
        Box::new(move || {
            let zip = Some("https://example.com/Iris.zip".to_string());
            let found = match why {
                Some(why) => Status::RequiredRelease(tag.into(), crate::updater::RELEASES.into(), zip, why.into()),
                None => Status::NewRelease(tag.into(), crate::updater::RELEASES.into(), zip),
            };
            crate::settings::Values {
                update_check: Some(crate::pages::updates::from_watch_status(found)),
                last_install_error: Some(message.into()),
                update_staged: staged,
                ..Default::default()
            }
        })
    };
    let offline = "Couldn't reach GitHub. Check your connection and try again.";
    vec![
        ("Typical", usual, page("v0.16.0", None, offline, false)),
        ("The shortest message", usual, page("v0.16.0", None, "Iris couldn't find its own app folder.", false)),
        ("A Mac that didn't let Iris replace itself", usual, page("v0.16.0", None, "Iris couldn't replace itself with the new version, so nothing changed. Try again or download it yourself.", false)),
        ("A Windows PC whose virus checker holds the file", usual, page("v0.16.0", None, crate::update_install::NOT_READY, false)),
        ("Iris's longest message, sends to the download", usual, page("v0.16.0", None, ADMIN, false)),
        ("Offers both itself", usual, page("v0.16.0", None, "The installer didn't finish (code -1073741819). Try again, or download the new Iris yourself.", false)),
        ("No message at all", usual, page("v0.16.0", None, "", false)),
        ("The widest version number", usual, page("v10.24.128", None, offline, false)),
        ("Already downloaded", usual, page("v0.16.0", None, offline, true)),
        ("Urgent, the longest reason there can be", usual, page("v0.16.0", Some(WHY), offline, false)),
        ("Narrowest Settings: typical", least, page("v0.16.0", None, offline, false)),
        ("Narrowest Settings: urgent, wide number, longest message", least, page("v10.24.128", Some(WHY), ADMIN, false)),
        ("Narrower than Settings goes", tiny, page("v10.24.128", Some(WHY), ADMIN, false)),
    ]
}

/// The rows of `rewrite-break-<kind>`, `list-break-<kind>` and `text-break-<kind>`: what each one tries, how wide the paper is, and the panel.
#[cfg(feature = "tooling")]
fn warning_break(what: &str, kind: &str) -> Option<Vec<(String, f32, crate::model::Panel)>> {
    use crate::model::{Note, Panel};
    let note = match what { "list" => Note::ListMissing, "text" => Note::TextMissing, _ => Note::BigRewrite };
    let big = crate::model::states().into_iter().map(|s| s.panel).find(|p| p.footer().note == note)?;
    let beside = |app: &str| Panel { app_name: Some(app.into()), ..big.clone() };
    let named = |apps: &[&str]| apps.iter().map(|a| (format!("“{a}”"), panel::WIDTH, beside(a))).collect::<Vec<_>>();
    Some(match kind {
        "demo" => named(&["Slack", "Notes", "Notepad"]),
        "worst" => named(&["T3 Code (Nightly)", "Microsoft Outlook", "Visual Studio Code - Insiders", "Google Chrome Canary",
            "Benachrichtigungseinstellungen", "Q3 Board Deck — FINAL (revised) v12"]),
        "scripts" => named(&["微信", "واتساب للأعمال", "Đặng Thị Ngọc Hân", "Заметки и напоминания", "🦊 Fox Notes", "👩🏽‍💻 Priya's Terminal"]),
        "empty" => {
            let mut rows = vec![("No name".to_string(), panel::WIDTH, Panel { app_name: None, ..big.clone() })];
            rows.extend(named(&["", "   ", "X"]));
            rows
        }
        "one" => {
            let one = |app: &str| Panel { tones: vec!["Fix".into()], selected: 0, ..beside(app) };
            let mut rows = vec![("One tone, “Slack”".to_string(), panel::WIDTH, one("Slack")), ("One tone, “T3 Code (Nightly)”".into(), panel::WIDTH, one("T3 Code (Nightly)"))];
            rows.push(("Can't paste there: Copy, “Warp”".into(), panel::WIDTH, Panel { can_replace: false, ..beside("Warp") }));
            rows.push(("Can't paste there: Copy, “Visual Studio Code - Insiders”".into(), panel::WIDTH, Panel { can_replace: false, ..beside("Visual Studio Code - Insiders") }));
            rows
        }
        "narrow" => [560.0, 500.0, 440.0, 380.0, 320.0, panel::MIN_WIDTH].into_iter()
            .flat_map(|w| ["Slack", "T3 Code (Nightly)"].map(|a| (format!("“{a}”"), w, beside(a)))).collect(),
        _ => return None,
    })
}

/// The panels of `answer-break-<kind>`: how wide the paper is, the answer's room, and the panel.
#[cfg(feature = "tooling")]
fn answer_break(kind: &str) -> Option<Vec<(f32, f32, crate::model::Panel)>> {
    use crate::model::{Answer, Panel, Phase, Verdict};
    let tone = |draft: &str, answer: &str, app: &str| Panel {
        original: draft.into(),
        selected: 1,
        phase: Phase::Done(Answer::tone(draft, answer, false)),
        app_name: Some(app.into()),
        ..opening::panel_state()
    };
    // A first line that fills the paper to its last letter, a change at the end of it.
    const FULL: (&str, &str) = (
        "Your own Mac already has 0.12.2, so you won't see the card. I've removed the temporary files and test machines I made for this release, and there's nothing left for you to do.",
        "Your own Mac already has 0.12.2, so you won't see the card. I have removed the temporary files and the test machines I made for this release, and there is nothing left for you to do.",
    );
    // Words with nowhere to break: an address, a link, a file, a German compound.
    const UNBREAKABLE: (&str, &str) = (
        "ask bartholomew.fitzgerald@northwind-industries-holdings.example.com about https://example.com/workspaces/acme/projects/q3-launch/docs/9f8e7d6c5b4a?tab=comments&filter=unresolved, he dont have IMG_20250914_183022_HDR_portrait_edited_edited.HEIC or the Benachrichtigungseinstellungen",
        "Please ask bartholomew.fitzgerald@northwind-industries-holdings.example.com about https://example.com/workspaces/acme/projects/q3-launch/docs/9f8e7d6c5b4a?tab=comments&filter=unresolved. He does not have IMG_20250914_183022_HDR_portrait_edited_edited.HEIC or the Benachrichtigungseinstellungen.",
    );
    // Letters wider than Iris's own, in the middle of its lines.
    const SCRIPTS: (&str, &str) = (
        "hey Đặng Thị Ngọc Hân 👩🏽‍💻, can you and 王秀英 check the “Paramètres de confidentialité” page — نور الهدى عبد الرحمن said its broken 🎉🎉, and Seán O'Brien-Ó Súilleabháin wants it fixed by friday…",
        "Hello Đặng Thị Ngọc Hân 👩🏽‍💻, could you and 王秀英 please check the “Paramètres de confidentialité” page? نور الهدى عبد الرحمن said it is broken 🎉🎉, and Seán O'Brien-Ó Súilleabháin would like it fixed by Friday…",
    );
    // A change whose old word and new one have somebody's name between them, once the Mac turns the
    // Arabic round.
    const TURNED: (&str, &str) = (
        "Please send the final pricing and the updated contract directly to محمد بكرة.",
        "Please send the final pricing and the updated contract directly to محمد tomorrow.",
    );
    let free = f32::INFINITY;
    Some(match kind {
        "demo" => vec![(panel::WIDTH, free, Panel { selected: 1, phase: Phase::Done(opening::answer(1)), ..opening::panel_state() })],
        "worst" => {
            let mut named = tone(SCRIPTS.0, SCRIPTS.1, "Visual Studio Code - Insiders");
            named.tones = ["Fix", "Senior Product Design Engineer", "Benachrichtigungseinstellungen", "Paramètres de confidentialité", "Clearer"].map(String::from).to_vec();
            vec![
                (panel::WIDTH, free, tone(FULL.0, FULL.1, "T3 Code (Nightly)")),
                (panel::WIDTH, free, tone(UNBREAKABLE.0, UNBREAKABLE.1, "Microsoft Outlook")),
                (panel::WIDTH, free, named),
                // The keyboard's rings, with a name that isn't part of the change between them.
                (panel::WIDTH, free, Panel { picked: Some(0), ..tone(TURNED.0, TURNED.1, "Slack") }),
            ]
        }
        "narrow" => vec![
            (420.0, free, tone(FULL.0, FULL.1, "Microsoft Outlook")),
            (panel::MIN_WIDTH, free, tone(UNBREAKABLE.0, UNBREAKABLE.1, "Slack")),
            (panel::MIN_WIDTH, free, tone(SCRIPTS.0, SCRIPTS.1, "T3 Code (Nightly)")),
        ],
        "one" => vec![
            (panel::WIDTH, free, tone("ok", "Okay.", "Slack")),
            (panel::WIDTH, free, Panel { original: "i agree".into(), selected: 0, phase: Phase::Done(Answer::fix("i agree", "I agree", Some(Verdict::Minor), false)), ..opening::panel_state() }),
        ],
        // One change undone with the mouse (the row stays as it was), one with the keyboard, then every
        // one, when ↓ is the way to have one back.
        "undone" => {
            let undone = |app: &str, every: bool, picked: Option<usize>| {
                let mut p = tone(FULL.0, FULL.1, app);
                let all = p.changes().len();
                for i in if every { 0..all } else { 1..2 } {
                    p.toggle(i);
                }
                p.picked = picked;
                (panel::WIDTH, free, p)
            };
            vec![
                undone("Notepad", false, None),
                undone("Notepad", false, Some(1)),
                undone("Slack", true, None),
                undone("Notepad", true, Some(1)),
                undone("T3 Code (Nightly)", true, Some(1)),
            ]
        }
        // Every change undone in the longest words and the narrowest paper: as full as a panel gets.
        "all-undone" => {
            let undone = |w: f32, (from, to): (&str, &str), app: &str| {
                let mut p = tone(from, to, app);
                (0..p.changes().len()).for_each(|i| { p.toggle(i); });
                (w, free, p)
            };
            vec![undone(panel::WIDTH, UNBREAKABLE, "Slack"), undone(panel::WIDTH, SCRIPTS, "Slack"), undone(panel::WIDTH, TURNED, "Slack"), undone(panel::MIN_WIDTH, SCRIPTS, "Slack")]
        }
        // The pencil through words that go, on what's hard to cross out: most of a sentence, a comma,
        // one letter, Arabic, Hindi, blank lines; then the same with all but one put back.
        "crossed" => {
            let long = tone(
                "so basically what i wanted to say is that the thing with the invoices is still not fixed, and nobody told محمد بكرة about it, he keep asking me every day — the teams' files too. मै कल आउंगा, ok",
                "The problem with the invoices has not been fixed yet, and nobody told محمد غدا about it. He keeps asking me every day; the team files too. मैं कल आऊँगा. Okay",
                "Slack",
            );
            let (from, to) = ("Hi Sam,\n\n\ni will recieve the parcel tomorow , then send you the bill.\n\nThanks", "Hi Sam,\nI will receive the parcel tomorrow, then send you the bill, as we agreed.\n\nThanks");
            let lines = || Panel { selected: 0, phase: Phase::Done(Answer::fix(from, to, Some(Verdict::Minor), false)), ..tone(from, to, "Slack") };
            let mut back = lines();
            (0..back.changes().len()).filter(|i| *i != 1).for_each(|i| { back.toggle(i); });
            vec![(panel::WIDTH, free, long), (panel::WIDTH, free, lines()), (panel::WIDTH, free, back)]
        }
        // What's smallest to cross out: figures, spaces, one mark at a time, an emoji. As answered, one put
        // back with the keyboard on it, then every one.
        "marks" => {
            let every = |w: f32, p: Panel| {
                let mut q = p.clone();
                (0..p.changes().len()).for_each(|i| { q.toggle(i); });
                (w, free, q)
            };
            let spaces = tone("Hi Sam ,thanks  for the file .I will  look at it to morrow", "Hi Sam, thanks for the file. I will look at it tomorrow", "Slack");
            let mut one = spaces.clone();
            one.toggle(0);
            one.picked = Some(0);
            let figures = tone("the total is $12345678.9 for 1284 user, from 1000000 , pay by 1030 or call 5551234 - thanks", "The total is $12,345,678.90 for 1,284 users, from 1,000,000. Pay by 10:30 or call 555-1234. Thanks", "Microsoft Excel");
            let put_in = tone("well lets go now yes ok wait no the teams plan is good end", "Well, lets go: now; yes! ok? wait… no - the team's plan is \"good\" end.", "Slack");
            let taken_out = tone("We should , maybe go now. or - later ; ok ? \"yes\" he said... and stop.", "We should maybe go now or later ok yes he said and stop", "Slack");
            let amounts = tone("the fee is $1000000 , send to Sam 1000 today or call +1 415 555 0198", "The fee is $1,000,000. Send 1,000 to Sam today or call +1 (415) 555-0198.", "Slack");
            let mut parted = tone("Hi Ben, thanks for your help. see you tomorrow.", "Hi Ben,\n\nThank you for your help. See you tomorrow.", "Slack");
            let whole = parted.clone();
            parted.toggle(0);
            parted.picked = Some(0);
            let joined = tone("Hi Ben\n\nthanks for that\n\nbye", "Hi Ben, thank you. Bye", "Slack");
            let emoji = tone("🎉 great job team 👩🏽‍💻👩🏽‍💻 lets go 🚀🚀🚀 see u 🫶", "Great job, team 👩🏽‍💻. Let's go 🚀! See you soon 🙂", "Slack");
            vec![
                every(panel::WIDTH, figures),
                (panel::WIDTH, free, spaces.clone()),
                (panel::WIDTH, free, one),
                every(panel::WIDTH, spaces),
                every(panel::WIDTH, put_in),
                (panel::WIDTH, free, taken_out),
                every(panel::WIDTH, emoji),
                (panel::WIDTH, free, amounts.clone()),
                every(panel::WIDTH, amounts),
                (panel::WIDTH, free, whole),
                (panel::WIDTH, free, parted),
                (panel::WIDTH, free, joined.clone()),
                every(panel::WIDTH, joined),
            ]
        }
        // Letters that hang low, wide marks that fill a corner of their square, and lines read from the
        // right: as answered, then every change undone.
        "scripts" => [
            ("انا ذهبت الى السوق امس و اشتريت الخبز من Tesco Express ثم رجعت الي البيت", "أنا ذهبت إلى السوق أمس واشتريت الخبز من Tesco Express ثم رجعت إلى البيت."),
            ("שלום דנה, תשלחי לי את הקובץ Q3-report.pdf עד מחר בבוקר תודה", "שלום דנה, אשמח אם תשלחי לי את הקובץ Q3-report.pdf עד מחר בבוקר. תודה רבה!"),
            ("你好很高兴认识你 你叫什么名字 太好了我买了苹果香蕉", "你好，很高兴认识你。你叫什么名字？太好了！我买了苹果、香蕉"),
            ("chào Đặng Thị Ngọc Hân, em gửi anh báo cáo nhé. ขอบคุณมากครับที่ช่วย मै कल आउंगा", "Kính chào Đặng Thị Ngọc Hân, em xin gửi anh báo cáo ạ. ขอบพระคุณอย่างสูงที่ช่วยเหลือ मैं कल आऊँगा।"),
        ].into_iter().flat_map(|(from, to)| {
            let p = tone(from, to, "Slack");
            let mut undone = p.clone();
            (0..p.changes().len()).for_each(|i| { undone.toggle(i); });
            [(panel::WIDTH, free, p), (panel::WIDTH, free, undone)]
        }).collect(),
        // The bottom row's words the system draws, not Iris's own pictures: the note, and a name in
        // letters Iris's font hasn't got.
        "note" => {
            let (draft, answer) = ("bhai order kal tak aa jayega, customer ko bol do", "The order will arrive by tomorrow, tell the customer.");
            let translated = |app: &str| Panel { phase: Phase::Done(Answer::tone(draft, answer, true)), ..tone(draft, answer, app) };
            vec![(panel::WIDTH, free, translated("微信")), (panel::WIDTH, free, translated("Microsoft Outlook")), (480.0, free, translated("微信"))]
        }
        "empty" => vec![
            (panel::WIDTH, free, tone("Sounds good.", "Sounds good.", "Slack")),
            (panel::WIDTH, free, Panel { app_name: None, app_bundle: None, ..tone("ok", "Okay.", "") }),
        ],
        "long" => {
            let (draft, answer) = (vec![UNBREAKABLE.0, FULL.0, SCRIPTS.0].join("\n\n"), vec![UNBREAKABLE.1, FULL.1, SCRIPTS.1].join("\n\n"));
            vec![(panel::WIDTH, panel::max_body(900.0), tone(&[draft.as_str(); 4].join("\n\n"), &[answer.as_str(); 4].join("\n\n"), "Slack"))]
        }
        _ => return None,
    })
}
