//! Iris, the app: the flower in the menu bar, the slip hanging from it, Settings and the panel,
//! with the settings saved on this Mac. `iris` with no arguments runs it.
//!
//! Tests drive it without touching anyone's screen through a control socket, opened only when
//! `IRIS_CONTROL=1` is set (`<home>/control.sock`): one command a line, one answer a line.
//! - `slip`: hang the slip from the flower (or `IRIS_SLIP_ANCHOR`), or put it away.
//! - `settings [page]`: open Settings.
//! - `panel`: the panel over a stand-in draft.
//! - `open-panel <pid>`: the open shortcut, reading the text box of the app with this pid.
//! - `quick-fix <pid>`: the Quick Fix shortcut, the same way.
//! - `key <name>`: a key in the open panel (tab, shift-tab, 1…5, return, escape, r).
//! - `state`: the settings as saved, as JSON.
//! - `quit`.

use std::cell::RefCell;
use std::io::{BufRead, BufReader, Write};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use gpui::*;

use crate::store::{self, Settings};

/// Reactive signal bumped whenever `app::change` or `notify_settings` changes shared app state,
/// so Settings, the menu bar slip, and the tray tooltip stay live-synced across windows.
pub struct SettingsSignal(pub u64);
struct SettingsSignalHandle(Entity<SettingsSignal>);
impl Global for SettingsSignalHandle {}

thread_local! {
    /// The settings as they stand (saved on every change).
    static SETTINGS: RefCell<Settings> = RefCell::new(Settings::default());
    /// Main-thread notifier bridge so `app::change` / `notify_settings` can wake GPUI observers
    /// without requiring `&mut App` at every call site or re-entering an active `cx` borrow.
    static SETTINGS_NOTIFY: RefCell<Option<(AsyncApp, Entity<SettingsSignal>)>> = const { RefCell::new(None) };
}

pub fn settings_signal(cx: &mut App) -> Entity<SettingsSignal> {
    if let Some(h) = cx.try_global::<SettingsSignalHandle>() {
        return h.0.clone();
    }
    let e = cx.new(|_| SettingsSignal(0));
    cx.set_global(SettingsSignalHandle(e.clone()));
    let acx = cx.to_async();
    let e2 = e.clone();
    SETTINGS_NOTIFY.with(|n| *n.borrow_mut() = Some((acx, e2)));
    e
}

fn bump_settings_signal() {
    SETTINGS_NOTIFY.with(|n| {
        if let Some((acx, entity)) = n.borrow().as_ref() {
            let acx = acx.clone();
            let entity = entity.clone();
            acx.clone()
                .foreground_executor()
                .spawn(async move {
                    let _ = acx.update(|cx| {
                        entity.update(cx, |s, cx| {
                            s.0 = s.0.wrapping_add(1);
                            cx.notify();
                        });
                    });
                })
                .detach();
        }
    });
}

/// Opens the right window when the user reopens Iris (macOS Spotlight/Dock reopen, Windows tray
/// "Open Iris", or second-instance launch): unfinished Setup first, pending Updates next, else
/// Settings › General.
pub fn reopen_default_window(cx: &mut App) {
    if !crate::live_setup::progress(cx).is_complete() {
        crate::live_setup::show(cx);
    } else if crate::update_watch::has_pending_update(cx)
        || matches!(crate::updater::phase(cx), crate::updater::Phase::Updating(_))
        || crate::update_install::phase(cx).is_user_visible_progress()
    {
        crate::open_settings(crate::settings::Page::Updates, cx);
    } else {
        crate::open_settings(crate::settings::Page::General, cx);
    }
}

/// Wakes Settings and the menu bar slip when shared non-persisted state (such as global shortcut
/// listener readiness) changes.
pub fn notify_settings() {
    bump_settings_signal();
}

/// Something else answers to the Open shortcut (`openShortcutTaken`): setup's last step.
pub fn shortcut_taken() -> bool {
    crate::hotkey::conflicts()[0].is_some()
}

/// Says under the menu bar flower that something else answers to Iris's shortcuts.
pub fn tell_conflict(cx: &mut App) {
    let hidden = cfg!(target_os = "macos") && !crate::menubar::is_visible();
    if let Some(news) = crate::slip::conflict_hint(crate::hotkey::conflicts(), hidden) {
        crate::live_hint::show(vec![], Some("shortcut taken".into()), Some(crate::words::ws(news)), cx);
    }
}

/// Borrows the settings without cloning (preferred on render and hot paths).
pub fn with_settings<R>(f: impl FnOnce(&Settings) -> R) -> R {
    SETTINGS.with(|s| f(&s.borrow()))
}

/// The settings as they stand.
pub fn settings() -> Settings {
    with_settings(Settings::clone)
}

/// Changes the settings and saves them (coalesced off the UI thread in live runs).
pub fn change(f: impl FnOnce(&mut Settings)) {
    SETTINGS.with(|s| {
        let mut s = s.borrow_mut();
        f(&mut s);
        s.save_async();
    });
    tell_keys();
    bump_settings_signal();
}

/// Changes this test's own settings: nothing is saved, and no other test sees it.
#[cfg(test)]
pub fn set_for_tests(f: impl FnOnce(&mut Settings)) {
    SETTINGS.with(|s| f(&mut s.borrow_mut()));
}

/// Switching the model folder commits a move. Drain older saves first, and only publish
/// the new folder after the one synchronous write succeeded. A queued save here could
/// overwrite the rollback or race the same temporary file.
pub fn save_model_folder(folder: Option<crate::place::ModelFolder>) -> std::io::Result<()> {
    let mut next = settings();
    next.model_folder = folder;
    store::flush_saves();
    next.save()?;
    SETTINGS.with(|s| *s.borrow_mut() = next);
    bump_settings_signal();
    Ok(())
}

/// Tells the slip which keys the shortcuts are, as the settings have them: on every load and
/// change, so the slip, setup and Settings never show different keys.
pub fn tell_keys() {
    with_settings(|s| crate::slip::set_triggers(s.open_shortcut, s.quick_fix_shortcut));
}

/// Starts Iris.
pub fn run() {
    // Windows: Iris opened again while it runs (the Start menu): the running one shows Settings.
    #[cfg(windows)]
    if crate::hotkey::already_running() {
        return;
    }
    // Iris's panel and slip take the keyboard (Tab, Return, ↑ ↓) without bringing Iris to the
    // front, as the Swift app's do; under test they never do (someone may be typing).
    if crate::textbridge::under_test() && std::env::var("IRIS_TAKE_KEYS").is_err() {
        crate::refuse_keys();
    }
    let app = gpui_platform::application();
    // macOS: reopening Iris from Spotlight or Applications brings Settings (or unfinished Setup)
    // to the front — especially important when the user hid the menu bar icon. When an update is
    // waiting, land straight on Updates.
    #[cfg(target_os = "macos")]
    app.on_reopen(|cx: &mut App| {
        if crate::textbridge::under_test() {
            return;
        }
        reopen_default_window(cx);
    });
    app.run(move |cx: &mut App| {
        // First of all, so that whatever goes wrong from here on is kept.
        crate::record::open(cx);
        let _ = settings_signal(cx);
        SETTINGS.with(|s| *s.borrow_mut() = Settings::load());
        tell_keys();
        // The first start writes the defaults down synchronously so `iris-brain` reads the same settings.
        if !store::file().exists() {
            SETTINGS.with(|s| {
                if let Err(e) = s.borrow().save() {
                    eprintln!("settings: couldn't save defaults: {e}");
                }
            });
        }
        crate::start(cx);
        // Once the brain has said which models are on disk: recompute cached update posture now
        // that setup completeness is known, then open setup if incomplete or load the model.
        let finish_boot = |cx: &mut App| {
            crate::update_watch::on_brain_ready(cx);
            if !crate::live_setup::progress(cx).is_complete() {
                crate::live_setup::show(cx);
                return;
            }
            // Someone set up already sees no window: say where Iris went, once the flower the note
            // hangs from has its place (until then macOS says it's at the screen's left edge).
            if crate::move_in::just_moved() {
                cx.spawn(async move |cx| {
                    for _ in 0..25 {
                        cx.background_executor().timer(Duration::from_millis(200)).await;
                        if !crate::menubar::is_visible() || crate::menubar::anchor()[0] > 0.0 {
                            break;
                        }
                    }
                    let _ = cx.update(|cx| crate::live_hint::show(vec![], Some("moved in".into()), Some("Iris is in Applications now. You can delete the download.".into()), cx));
                })
                .detach();
            }
            if with_settings(|s| s.load_at_launch) {
                crate::brain::load(false);
            }
        };
        let watch_brain_boot = move |cx: &mut App| {
            if let Some(brain) = crate::brain::get(cx) {
                let ready_now = {
                    let b = brain.read(cx);
                    !b.models.is_empty() || !b.alive
                };
                if ready_now {
                    finish_boot(cx);
                } else {
                    let booted = std::rc::Rc::new(std::cell::Cell::new(false));
                    cx.observe(&brain, move |b, cx| {
                        if booted.get() {
                            return;
                        }
                        let br = b.read(cx);
                        if !br.models.is_empty() || !br.alive {
                            booted.set(true);
                            finish_boot(cx);
                        }
                    })
                    .detach();
                }
            } else {
                finish_boot(cx);
            }
        };
        // Arm hotkeys and install tray / menu bar immediately after settings + font registration
        // so Iris is interactive right away before update reconciliation or window warmup runs.
        crate::hotkey::start(cx);
        #[cfg(windows)]
        crate::hotkey::listen();
        // Both mouse buttons open Iris's paper menu from the Windows tray.
        #[cfg(windows)]
        crate::tray::install(cx);
        let acx = cx.to_async();
        crate::menubar::install(Box::new(move |frame| {
            let acx = acx.clone();
            acx.foreground_executor().spawn({
                let acx = acx.clone();
                async move {
                    let _ = acx.update(|cx| crate::toggle_slip(frame, cx));
                }
            }).detach();
        }));

        // Start the brain immediately unless persisted crash-loop strikes (>= 2) need the
        // urgent policy check first.
        let crash_loop = crate::update_install::looks_like_crash_loop();
        if !crash_loop {
            crate::brain::start(cx);
            watch_brain_boot(cx);
        }

        let update_report = crate::update_watch::init(cx);
        if crash_loop || update_report.crash_loop {
            // Two consecutive early crashes before 15 s boot confirmation: hold brain/model
            // startup briefly so the immediate policy check can offer an urgent fix before a
            // crashing model loop takes Iris down again.
            if !crash_loop {
                // Already started above only if `!crash_loop`; normally both agree.
            } else {
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(Duration::from_secs(2)).await;
                    let _ = cx.update(|cx| {
                        if !crate::update_watch::verdict(cx).is_unsafe() {
                            crate::brain::start(cx);
                            watch_brain_boot(cx);
                        } else {
                            crate::open_settings(crate::settings::Page::Updates, cx);
                        }
                    });
                })
                .detach();
            }
        }
        cx.on_app_quit(|_| async {
            crate::store::flush_saves();
            crate::brain::stop();
            crate::record::close();
        })
        .detach();
        if std::env::var("IRIS_OPEN_SETTINGS").is_ok() {
            crate::open_settings(crate::settings::Page::General, cx);
        }
        if std::env::var("IRIS_OPEN_PANEL").is_ok() {
            crate::call_panel(cx);
        }
        // Another app holds the shortcut: said under the menu bar flower, where Iris lives, a
        // moment after launch once the flower has its place (and kept in the slip after).
        // Not for one of macOS's own: that may well work, and the slip and Settings say it.
        if crate::hotkey::conflicts().iter().flatten().any(|c| c.by == crate::hotkey::Holder::App) {
            cx.spawn(async move |cx| {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let _ = cx.update(tell_conflict);
            })
            .detach();
        }
        // The model came in while setup's window was closed: say so from the flower, instead of
        // opening a window that would take the keyboard from whatever you're in.
        if let Some(brain) = crate::brain::get(cx) {
            let downloaded = std::rc::Rc::new(std::cell::Cell::new(false));
            cx.observe(&brain, move |b, cx| {
                match &b.read(cx).engine {
                    crate::brain::Engine::Downloading { .. } => downloaded.set(true),
                    crate::brain::Engine::Ready(_) if downloaded.get() && !crate::live_setup::is_open()
                        && !crate::live_setup::progress(cx).is_complete() => {
                        downloaded.set(false);
                        crate::live_hint::show(vec![], Some("model's in".into()), Some(crate::words::w("Open the menu bar flower to finish setup.").into()), cx);
                    }
                    crate::brain::Engine::Idle | crate::brain::Engine::Failed { .. } => downloaded.set(false),
                    _ => {}
                }
            })
            .detach();
        }
        #[cfg(target_os = "macos")]
        {
            crate::update_watch::sync_flower_visibility(cx);
            crate::menubar::watch_tooltip(cx);
        }
        if std::env::var("IRIS_CONTROL").is_ok() {
            listen(cx);
        }
    });
}

/// `--live-settings`: Settings on its own, working as in the app. The settings saved on this Mac
/// (`IRIS_HOME`), the brain started so a change reaches it (the model is never loaded at start
/// here), and the control socket when `IRIS_CONTROL` is set.
#[cfg(feature = "tooling")]
pub fn serve_settings(cx: &mut App) {
    let _ = settings_signal(cx);
    SETTINGS.with(|s| *s.borrow_mut() = Settings::load());
    tell_keys();
    crate::brain::start(cx);
    cx.on_app_quit(|_| async { crate::brain::stop() }).detach();
    if std::env::var("IRIS_CONTROL").is_ok() {
        listen(cx);
    }
}

/// A command from the control socket, and where its answer goes.
type Command = (String, Sender<String>);

/// The control socket is a Unix socket: none on Windows yet (tests drive the Mac build).
#[cfg(not(unix))]
fn listen(_cx: &mut App) {
    eprintln!("control: not on this system");
}

/// Opens the control socket and answers its commands on the main thread.
#[cfg(unix)]
fn listen(cx: &mut App) {
    let path = store::home().join("control.sock");
    let _ = std::fs::create_dir_all(store::home());
    let _ = std::fs::remove_file(&path);
    let listener = match std::os::unix::net::UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("control: can't listen at {}: {e}", path.display());
            return;
        }
    };
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    let (tx, rx): (Sender<Command>, Receiver<Command>) = channel();
    let wake = std::sync::Arc::new(crate::brain::WakeSignal::new());
    let wake_accept = wake.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (tx, wake) = (tx.clone(), wake_accept.clone());
            std::thread::spawn(move || {
                let Ok(mut out) = stream.try_clone() else { return };
                for line in BufReader::new(stream).lines().map_while(Result::ok) {
                    let (atx, arx) = channel();
                    if tx.send((line, atx)).is_err() {
                        return;
                    }
                    wake.notify();
                    let answer = arx.recv_timeout(Duration::from_secs(10)).unwrap_or_else(|_| "timeout".into());
                    if writeln!(out, "{answer}").is_err() {
                        return;
                    }
                }
            });
        }
    });
    eprintln!("control: listening at {}", path.display());
    cx.spawn(async move |cx| {
        loop {
            wake.wait().await;
            while let Ok((line, answer)) = rx.try_recv() {
                let reply = cx.update(|cx| command(&line, cx));
                let _ = answer.send(reply);
            }
        }
    })
    .detach();
}

pub(crate) fn command(line: &str, cx: &mut App) -> String {
    let mut words = line.split_whitespace();
    match words.next() {
        Some("slip") => {
            crate::toggle_slip(crate::menubar::anchor(), cx);
            "ok".into()
        }
        Some("settings") => {
            let page = words.next().and_then(crate::settings::Page::from_slug).unwrap_or(crate::settings::Page::General);
            crate::open_settings(page, cx);
            "ok".into()
        }
        // `report`: the sheet a report is written on.
        Some("report") => {
            crate::live_settings::report(cx);
            "ok".into()
        }
        Some("setup") => {
            crate::live_setup::show(cx);
            "ok".into()
        }
        // `pretend untrusted|trusted|no-model|listener-blocked|listener-accessibility|listener-ok|
        // conflict-app|conflict-system|conflict-quick|conflict-both|conflict-off|layout-French|layout-off|off`:
        // what setup and shortcuts read, made up (never saved).
        Some("pretend") => {
            let what = words.next().unwrap_or("");
            // `pretend place-moving|place-away|place-no-room|place-cant-hold|place-not-allowed|
            // place-drive|place-moved|place-off`: where the model is kept, made up.
            let ok = if let Some(place) = what.strip_prefix("place-") {
                crate::live_place::pretend(place, cx)
            } else if what == "off" {
                let _ = crate::app_access::pretend("off");
                let _ = crate::move_in::pretend("download-off");
                let _ = crate::terminals::pretend("off");
                let _ = crate::live::pretend_copy("copy-off");
                let _ = crate::hotkey::pretend_listener_status("off");
                let _ = crate::hotkey::pretend_conflict("off");
                let _ = crate::hotkey::pretend_layout("off");
                crate::live_setup::pretend("off")
            } else if what.starts_with("download") && what != "downloading" {
                crate::move_in::pretend(what)
            } else if what.starts_with("conflict-") {
                crate::hotkey::pretend_conflict(what)
            } else if let Some(layout) = what.strip_prefix("layout-") {
                crate::hotkey::pretend_layout(layout)
            } else if what.starts_with("listener-") {
                crate::hotkey::pretend_listener_status(what)
            } else if what == "can-update" {
                // An Iris that can put a new one in its own place, as the installed one can (this build's
                // folder isn't one), so the update window and card have all their buttons.
                #[cfg(feature = "tooling")]
                crate::update_install::pretend_can_self_update();
                cfg!(feature = "tooling")
            } else if crate::terminals::pretend(what) || crate::live::pretend_copy(what) || crate::flow::pretend_quick(what) {
                true
            } else if crate::app_access::pretend(what) {
                crate::app::notify_settings();
                true
            } else {
                crate::live_setup::pretend(what)
            };
            if ok { cx.refresh_windows(); "ok".into() } else { "error: pretend untrusted|trusted|no-model|downloading|read-only|read-by-copying|moved-on|typed-on|read-as-usual|in-terminal|listener-blocked|listener-accessibility|listener-ok|can-update|copy-<held|fails|off>|conflict-<who>|layout-<name>|app-by-app|app-closed|app-asking|app-open|reach-<every|some>|granted|off|download|download-<state>|place-<state>".into() }
        }
        // `pick-folder <path>`: what the next Change (where the model is kept) picks, in place of
        // the folder picker, which never opens under test.
        Some("pick-folder") => {
            crate::live_place::pick_next(line.splitn(2, ' ').nth(1).unwrap_or("").trim());
            "ok".into()
        }
        // `place`: where the model is kept now, and what's being said about it.
        Some("place") => format!("{:?}", crate::live_place::shown(cx)),
        // `hover|press <control> on|off`: as if the pointer were on (or pressing) a control, in
        // every live window; `controls` lists their names.
        Some(what @ ("hover" | "press")) => {
            // Names can have spaces ("Where Iris can help-1").
            let rest = line.trim_start()[what.len()..].trim();
            let (id, on) = match rest.rsplit_once(' ') {
                Some((id, "on")) => (id, true),
                Some((id, "off")) => (id, false),
                _ => (rest, true),
            };
            let id = id.to_string();
            if crate::interact::poke(what, &id, on, cx) { "ok".into() } else { format!("no control {id:?} (yet: it shows once drawn)") }
        }
        // The component workbench (every control, every state), on the test display.
        #[cfg(feature = "tooling")]
        Some("components") => {
            let (x, y) = crate::test_display().map(|(x, y)| (x + 900.0, y + 30.0)).unwrap_or((200.0, 120.0));
            crate::components::open(gpui::point(gpui::px(x as f32), gpui::px(y as f32)), cx);
            "ok".into()
        }
        Some("controls") => crate::interact::names().join(" | "),
        // `type <text>` / `press-key <keystroke>`: typed into Settings, as if at the keyboard.
        Some("type") => {
            let text = line.splitn(2, ' ').nth(1).unwrap_or("");
            if crate::live_settings::type_text(text, cx) || crate::live_setup::type_text(text, cx) { "ok".into() } else { "error: nothing took it".into() }
        }
        Some("press-key") => {
            let k = words.next().unwrap_or("");
            if crate::live_settings::key(k, cx) || crate::live_setup::key(k, cx) { "ok".into() } else { "not taken".into() }
        }
        Some("clipboard") => crate::text_field::test_clipboard().unwrap_or_default(),
        // `set-clipboard <text>`: the test clipboard holds this (`\n` for a line break).
        Some("set-clipboard") => {
            crate::text_field::set_test_clipboard(&line.splitn(2, ' ').nth(1).unwrap_or("").replace("\\n", "\n"));
            "ok".into()
        }
        Some("setup-came-back") => {
            if crate::live_setup::came_back(cx) { "ok".into() } else { "error: setup isn't open".into() }
        }
        Some("practice") => crate::live_setup::practice_text(cx).unwrap_or_else(|| "error: setup isn't open".into()),
        Some("setup-state") => {
            let p = crate::live_setup::progress(cx);
            format!("step {:?} activity {:?} open {} line {:?}", p.current(), p.0.activity, crate::live_setup::is_open(), crate::live_setup::slip_line(cx))
        }
        Some("panel") => {
            crate::call_panel(cx);
            "ok".into()
        }
        Some("open-panel") => match words.next().and_then(|p| p.parse().ok()) {
            Some(pid) => {
                crate::flow::open_panel(Some(pid), cx);
                "ok".into()
            }
            None => "error: open-panel <pid>".into(),
        },
        Some("quick-fix") => match words.next().and_then(|p| p.parse().ok()) {
            Some(pid) => {
                crate::flow::quick_fix(Some(pid), cx);
                "ok".into()
            }
            None => "error: quick-fix <pid>".into(),
        },
        // `select-box <pid>`: everything in that app's text box selected, as a person drags over it.
        #[cfg(target_os = "macos")]
        Some("select-box") => match words.next().and_then(|p| p.parse().ok()) {
            Some(pid) if crate::textbridge::select_box_for_test(pid) => "ok".into(),
            _ => "error: select-box <pid>, an app with a text box".into(),
        },
        Some("key") => {
            let name = words.next().unwrap_or("");
            if crate::live::key(name, cx) { "ok".into() } else { "error: no panel to take it".into() }
        }
        Some("bench") => {
            let arg = words.next().unwrap_or("");
            if crate::live_settings::bench_command(arg, cx) { "ok".into() } else { format!("error: bench {arg}") }
        }
        // `update-policy soft|recommended|required|unsafe|recalled|up-to-date|clear` (test display only).
        Some("update-policy") => {
            let arg = words.next().unwrap_or("");
            if crate::update_watch::set_test_policy(arg, cx) {
                cx.refresh_windows();
                "ok".into()
            } else {
                "error: update-policy soft|recommended|required|unsafe|recalled|up-to-date|clear".into()
            }
        }
        Some("update-offline") => {
            let on = words.next() != Some("off");
            if crate::update_watch::set_test_offline(on, cx) {
                cx.refresh_windows();
                "ok".into()
            } else {
                "error: update-offline on|off".into()
            }
        }
        Some("update-gate") => {
            crate::update_gate::show(None, cx);
            "ok".into()
        }
        // `update-key tab|shift-tab|enter|space|…`: a key in the update window, as if it had the keyboard.
        Some("update-key") => {
            if crate::update_gate::key(words.next().unwrap_or(""), cx) { "ok".into() } else { "error: no update window to take it".into() }
        }
        // `slip-key tab|down|enter|…`: the same, in the menu bar slip.
        Some("slip-key") => {
            if crate::slip_key(words.next().unwrap_or(""), cx) { "ok".into() } else { "error: no slip to take it".into() }
        }
        Some("update-card") => {
            if crate::update_gate::is_card_open() {
                crate::update_gate::close_card(cx);
            } else {
                let _ = crate::update_gate::open_card(crate::update_gate::CardMode::Proactive, None, cx);
            }
            "ok".into()
        }
        Some("update-phase") => {
            let arg = words.next().unwrap_or("");
            if crate::updater::set_test_phase(arg, cx) {
                cx.refresh_windows();
                "ok".into()
            } else {
                "error: update-phase idle|looking|updating|behind|release|required|recalled|failed|up-to-date".into()
            }
        }
        Some("install-phase") => {
            let arg = words.next().unwrap_or("");
            if crate::update_install::set_test_phase(arg, cx) {
                cx.refresh_windows();
                "ok".into()
            } else {
                "error: install-phase idle|downloading|verifying|waiting|launching|failed|failed-older|blocked".into()
            }
        }
        Some("update-state") => {
            let v = crate::update_watch::verdict(cx);
            let p = crate::update_watch::posture(cx);
            let ip = crate::update_install::phase(cx);
            let up = crate::updater::phase(cx);
            format!(
                "verdict={v:?} gate={:?} ambient={:?} slip={:?} header={:?} panel={:?} updater={up:?} install={ip:?} gate_open={} card_open={}",
                p.gate, p.ambient, p.slip_command, p.slip_header_line, p.panel_strip, crate::update_gate::is_open(), crate::update_gate::is_card_open()
            )
        }
        Some("state") => with_settings(|s| serde_json::to_string(s).unwrap_or_default()),
        // What the brain last said: the model's state, the models, the panel's tones.
        Some("brain") => match crate::brain::get(cx) {
            Some(b) => {
                let b = b.read(cx);
                let list = with_settings(crate::tones::ToneList::from_settings);
                let shown = list.shown();
                format!("engine {:?} chosen {:?} models {:?} tones {:?} starting {}", b.engine, b.chosen,
                        b.models.iter().map(|m| (m.id.as_str(), m.downloaded)).collect::<Vec<_>>(),
                        shown.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), list.starting_for(None))
            }
            None => "no brain".into(),
        },
        Some("quit") => {
            cx.quit();
            "ok".into()
        }
        _ => format!("unknown: {line}"),
    }
}
