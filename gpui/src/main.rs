// On Windows Iris is a windowed app: no console beside it.
#![cfg_attr(windows, windows_subsystem = "windows")]
//! Iris in GPUI: macOS and Windows desktop app.
//!
//! - `iris` (no arguments) runs Iris.
//! - With the `tooling` feature (on by default): `--snap <dir|png>`, `--list-states`,
//!   `--live-panel`, `--live-slip`, `--live-setup`, `--live-settings`.

mod app;
mod app_access;
mod appicon;
mod brain;
mod brain_record;
#[cfg(feature = "tooling")]
mod components;
mod computer;
mod confirm;
mod flow;
mod garden;
mod helper_exit;
mod host_level;
mod hotkey;
mod keycap;
mod keys;
mod went_on;
#[cfg(any(windows, test))]
mod page_lines;
#[cfg(any(windows, test))]
mod whole_box;
mod still_same;
mod words;
mod icon_moves;
mod icons;
mod language;
mod learn_words;
mod letters;
mod live;
mod live_settings;
mod live_guide;
mod live_hint;
mod live_place;
mod live_setup;
mod live_slip;
mod loading_note;
mod login_item;
mod marks;
#[allow(dead_code)]
mod meadow_kit;
mod menubar;
mod menu_panel;
mod mock;
mod names;
mod model;
mod model_compare;
mod model_move;
mod move_in;
mod moves;
mod place;
mod monitor;
mod notes_live;
mod opening;
mod page;
mod pages;
mod panel;
mod panel_keys;
mod paste;
mod parts;
mod pen;
mod raster;
mod reasons;
mod record;
#[cfg(test)]
mod record_check;
mod report;
mod report_sheet;
mod rich;
mod riso;
mod rig;
#[cfg(feature = "tooling")]
mod scenes;
mod settings;
mod controls;
mod driven;
mod terminals;
mod text_field;
mod interact;
mod setup;
mod setup_error;
mod setup_proof;
mod setup_sky;
mod setup_storyboard;
mod slip;
mod source;
mod star;
mod stay_awake;
mod store;
mod textbridge;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod spelling_win;
#[cfg(windows)]
mod apps_win;
#[cfg(windows)]
mod update_win;
mod tones;
mod toast;
mod update_feed;
mod update_gate;
mod update_install;
mod update_policy;
mod update_watch;
mod updater;
mod veil;
mod winopen;
#[cfg(test)]
mod property_tests;
#[cfg(test)]
mod invariant_tests;
#[cfg(test)]
mod tear_props;

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::OnceLock;

use gpui::*;

use crate::riso::{col, hue};

/// Whether `IRIS_TRACE` frame timing logs are enabled (read once per process).
pub fn trace_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("IRIS_TRACE").is_ok())
}

fn fonts() -> Vec<std::borrow::Cow<'static, [u8]>> {
    vec![parts::MONO_430.into(), parts::MONO_450.into(), parts::MONO_560.into(), parts::CAVEAT.into()]
}

// MARK: - App icons

/// The app icons found so far, by bundle ID (shared, so a background thread can find one early).
static ICONS: std::sync::LazyLock<std::sync::Mutex<HashMap<String, Option<(Vec<u8>, u32)>>>> =
    std::sync::LazyLock::new(Default::default);

/// Non-blocking background warmup of `ICONS` for `bundle_id` on macOS (no-op on Windows).
/// Called during `textbridge::capture` so the panel's first frame hits memory instead of IPC.
#[cfg(target_os = "macos")]
pub fn warm_app_icon(bundle_id: String) {
    if bundle_id.is_empty() {
        return;
    }
    if let Ok(cache) = ICONS.lock()
        && cache.contains_key(&bundle_id)
    {
        return;
    }
    let _ = std::thread::Builder::new().name("iris-icon-warm".into()).spawn(move || {
        let _ = app_icon(&bundle_id);
    });
}

#[cfg(not(target_os = "macos"))]
pub fn warm_app_icon(_bundle_id: String) {}

/// The app's real icon, 44 pixels square (RGBA), found by its bundle ID.
pub fn app_icon(bundle: &str) -> Option<(Vec<u8>, u32)> {
    if let Some(hit) = ICONS.lock().unwrap().get(bundle).cloned() {
        return hit;
    }
    let found = load_icon(bundle);
    let mut cache = ICONS.lock().unwrap();
    if cache.len() >= 128 {
        cache.clear();
    }
    cache.insert(bundle.to_string(), found.clone());
    found
}

/// An app's icon from its path, `n` pixels square (RGBA), as the Mac draws it.
#[cfg(target_os = "macos")]
pub fn icon_of_app(app: &str, n: u32) -> Option<Vec<u8>> {
    appicon::of_app(app, n)
}

#[cfg(not(target_os = "macos"))]
pub fn icon_of_app(_app: &str, _n: u32) -> Option<Vec<u8>> {
    None
}

#[cfg(target_os = "macos")]
fn load_icon(bundle: &str) -> Option<(Vec<u8>, u32)> {
    let app = appicon::path_of(bundle)?;
    Some((appicon::of_app(&app, 44)?, 44))
}

#[cfg(not(target_os = "macos"))]
fn load_icon(_bundle: &str) -> Option<(Vec<u8>, u32)> {
    None
}

// MARK: - Snapshots

#[cfg(feature = "tooling")]
struct PanelView {
    panel: model::Panel,
}

#[cfg(feature = "tooling")]
impl Render for PanelView {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let look = panel::Look { scale: window.scale_factor(), icon: &app_icon, pick: None, fix: None, act: None, update_strip: None, preparing_elapsed: None, late_from: None, waking_exit: None };
        let body = panel::panel(&self.panel, &look);
        div()
            .size_full()
            .bg(col(hue::GROUND))
            .child(div().pl(px(panel::MARGIN.0)).pt(px(panel::MARGIN.1)).pr(px(panel::MARGIN.0)).pb(px(panel::MARGIN.2)).child(body))
    }
}

#[cfg(feature = "tooling")]
fn snap(dir: &str, scale: f32) -> anyhow::Result<()> {
    let _ = scale; // GPUI's test window draws at 2x.
    std::fs::create_dir_all(dir)?;
    let text = gpui_platform::current_platform(true).text_system();
    let mut cx = HeadlessAppContext::with_platform(text, std::sync::Arc::new(()), gpui_platform::current_headless_renderer);
    cx.update(|cx| {
        cx.text_system().add_fonts(fonts())?;
        parts::set_text_system(cx.text_system().clone());
        Ok::<(), anyhow::Error>(())
    })?;
    for (i, st) in model::states().into_iter().enumerate() {
        let room = panel::MARGIN;
        let win = cx.open_window(size(px(panel::WIDTH + 2.0 * room.0), px(284.0 + room.1 + room.2)), |_, cx| {
            cx.new(|_| PanelView { panel: st.panel })
        })?;
        cx.run_until_parked();
        let shot = cx.capture_screenshot(win.into())?;
        let out = format!("{dir}/s{:02}.png", i + 1);
        shot.save(&out)?;
        println!("{out}\t{}x{}\t{}", shot.width(), shot.height(), st.caption);
    }
    Ok(())
}

/// A scene drawn headlessly at one moment (`--snap <png> --scene <name> --size WxH --at <t>`).
#[cfg(feature = "tooling")]
struct SceneView {
    scene: String,
    at: f64,
    paper_h: std::rc::Rc<std::cell::Cell<f32>>,
}

#[cfg(feature = "tooling")]
impl Render for SceneView {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let scene = scenes::build(&self.scene, self.at, scale, &self.paper_h).unwrap_or_else(|| {
            eprintln!("no scene called {}", self.scene);
            std::process::exit(2)
        });
        div().size_full().child(scene)
    }
}

#[cfg(feature = "tooling")]
fn snap_scene(out: &str, scene: &str, w: f32, h: f32, at: f64, scale: f32) -> anyhow::Result<()> {
    let text = gpui_platform::current_platform(true).text_system();
    let mut cx = HeadlessAppContext::with_platform(text, std::sync::Arc::new(()), gpui_platform::current_headless_renderer);
    cx.update(|cx| {
        cx.text_system().add_fonts(fonts())?;
        parts::set_text_system(cx.text_system().clone());
        Ok::<(), anyhow::Error>(())
    })?;
    let scene = scene.to_string();
    let win = cx.open_window(size(px(w), px(h)), move |_, cx| {
        cx.new(|_| SceneView { scene, at, paper_h: std::rc::Rc::new(std::cell::Cell::new(173.0)) })
    })?;
    if (scale - 2.0).abs() > 0.01 {
        cx.simulate_window_scale_factor_change(win.into(), scale);
    }
    cx.run_until_parked();
    // The first frame measures the paper; the second places it.
    let _ = cx.capture_screenshot(win.into())?;
    cx.update_window(win.into(), |_, window, _| window.refresh())?;
    cx.run_until_parked();
    let shot = cx.capture_screenshot(win.into())?;
    shot.save(out)?;
    Ok(())
}

// MARK: - Live

/// Under test: no Iris window may take the keyboard.
#[cfg(target_os = "macos")]
static NO_KEYS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Its address marks a window nobody types in (`never_takes_keys`).
#[cfg(target_os = "macos")]
static NOT_TYPED_IN: u8 = 0;

/// GPUI says all its windows can have the keyboard, and when Iris's panel goes, macOS hands it to
/// any other floating one on screen: a note took what people typed after a Replace, ⌘Z too.
/// Which ones really can is decided here instead.
#[cfg(target_os = "macos")]
fn decide_who_takes_keys() {
    use objc2::ffi::{class_replaceMethod, objc_getAssociatedObject};
    use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
    use objc2::sel;
    extern "C-unwind" fn can(window: &AnyObject, _: Sel) -> Bool {
        let marked = unsafe { !objc_getAssociatedObject(window, (&raw const NOT_TYPED_IN).cast()).is_null() };
        Bool::new(!marked && !NO_KEYS.load(std::sync::atomic::Ordering::Relaxed))
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    // The panels and the slip (`GPUIPanel`), and Settings (`GPUIWindow`).
    ONCE.call_once(|| {
        for name in [c"GPUIPanel", c"GPUIWindow"] {
            let Some(class) = AnyClass::get(name) else { continue };
            unsafe {
                let imp: Imp = std::mem::transmute(can as extern "C-unwind" fn(&AnyObject, Sel) -> Bool);
                class_replaceMethod(class as *const AnyClass as *mut AnyClass, sel!(canBecomeKeyWindow), imp, c"c@:".as_ptr());
            }
        }
    });
}

/// Under test no Iris window ever takes the keyboard: it's opened beside someone's work. The real
/// panel takes keys on purpose (Tab, Return), as a test one does with `IRIS_TAKE_KEYS`.
#[cfg(target_os = "macos")]
pub fn refuse_keys() {
    NO_KEYS.store(true, std::sync::atomic::Ordering::Relaxed);
    decide_who_takes_keys();
}

#[cfg(not(target_os = "macos"))]
pub fn refuse_keys() {}

/// For a window nobody types in (a note, the keep-word question, the menu bar hint, the update
/// card): macOS never gives it the keyboard. Clicks work all the same.
pub fn never_takes_keys(window: &Window) {
    #[cfg(target_os = "macos")]
    if let Some(w) = ns_window(window) {
        use objc2::ffi::{objc_setAssociatedObject, OBJC_ASSOCIATION_ASSIGN};
        decide_who_takes_keys();
        // Any value but none is the mark: the window itself, not retained.
        unsafe { objc_setAssociatedObject(w, (&raw const NOT_TYPED_IN).cast(), w, OBJC_ASSOCIATION_ASSIGN) };
    }
    // Windows opens these without activating them.
    #[cfg(not(target_os = "macos"))]
    let _ = window;
}

/// Starts the app the way every live mode does: no Dock icon and the fonts registered before any
/// window needs them. System/secondary font resolution is deferred lazily until first window open
/// so cold startup doesn't pay CoreText/DirectWrite lookups before hotkeys are armed.
pub fn start(cx: &mut App) {
    cx.set_activation_policy(ActivationPolicy::Accessory);
    always_light();
    cx.text_system().add_fonts(fonts()).unwrap();
    parts::set_text_system(cx.text_system().clone());
    cx.on_window_closed(|cx, id| {
        riso::forget_window(id);
        confirm::forget_window(id);
        menu_panel::forget_window(id);
        schedule_idle_cache_trim(cx, id);
    })
    .detach();
}

static IDLE_TRIM_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// When the last Iris window closes, waits 20 s of idle quiet and trims heavy Setup/Settings
/// plates (`setup-*`, `meadow-*`, `sky-*`, `menu-icon-*`, `about-*`) and caps `riso::PRINTS`
/// at 6 MiB so Iris sits light in RAM while idle in the menu bar / tray.
fn schedule_idle_cache_trim(cx: &mut App, closing_id: WindowId) {
    let any_other_open = cx.windows().iter().any(|w| w.window_id() != closing_id);
    if any_other_open {
        return;
    }
    let epoch = IDLE_TRIM_GEN.fetch_add(1, std::sync::atomic::Ordering::AcqRel) + 1;
    cx.spawn(async move |cx| {
        cx.background_executor().timer(std::time::Duration::from_secs(20)).await;
        if IDLE_TRIM_GEN.load(std::sync::atomic::Ordering::Acquire) != epoch {
            return;
        }
        let _ = cx.update(|cx| {
            if !cx.windows().is_empty() {
                return;
            }
            riso::evict_prefixes(&["setup-", "meadow-", "sky-", "menu-icon-", "about-"]);
            riso::trim_to(6 * 1024 * 1024);
            if let Ok(mut icons) = ICONS.lock() {
                icons.clear();
            }
        });
    })
    .detach();
}

/// Iris is paper in Dark Mode too: its windows' title bar buttons and menus draw light, as the
/// Swift app's do (`NSApp.appearance = .aqua`).
fn always_light() {
    #[cfg(target_os = "macos")]
    unsafe {
        use objc2::msg_send;
        use objc2::runtime::{AnyClass, AnyObject};
        use objc2_foundation::NSString;
        let (Some(app_class), Some(appearance_class)) = (AnyClass::get(c"NSApplication"), AnyClass::get(c"NSAppearance")) else { return };
        let app: *mut AnyObject = msg_send![app_class, sharedApplication];
        let name = NSString::from_str("NSAppearanceNameAqua");
        let aqua: *mut AnyObject = msg_send![appearance_class, appearanceNamed: &*name];
        if !app.is_null() && !aqua.is_null() {
            let _: () = msg_send![app, setAppearance: aqua];
        }
    }
}

/// `--live-slip [x y]`: the slip on its own at `x, y` (screen points); the app quits when it goes.
#[cfg(feature = "tooling")]
fn live_slip(origin: Option<(f32, f32)>) {
    if std::env::var("IRIS_TAKE_KEYS").is_err() {
        refuse_keys();
    }
    gpui_platform::application().run(move |cx: &mut App| {
        start(cx);
        let (x, y) = origin.unwrap_or((200.0, 200.0));
        live_slip::open(point(px(x), px(y)), None, cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
    });
}

/// A setup state, live: the page whole, the window fitted to it.
pub(crate) struct SetupView {
    pub(crate) state: setup::SetupState,
}

impl Render for SetupView {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        riso::let_go_of_last_frame(window);
        let page = setup::window(&self.state, None, window.scale_factor());
        let fit = canvas(|_, _, _| (), |b, _, window, _| {
            if (window.bounds().size.height - b.size.height).abs() > px(0.5) {
                window.resize(size(b.size.width, b.size.height));
            }
        }).absolute().top_0().left_0().size_full();
        div().size_full().child(div().relative().child(page).child(fit))
    }
}

thread_local! {
    /// The slip hanging from the menu bar flower, while it's up.
    static SLIP: RefCell<Option<WindowHandle<live_slip::SlipView>>> = const { RefCell::new(None) };
    /// The slip asked for and not open yet.
    static SLIP_OPENING: winopen::Slot = const { winopen::Slot::new() };
}

/// Presses a key in the slip for a test, where a real one would go to the person's own app.
pub fn slip_key(name: &str, cx: &mut App) -> bool {
    let Some(h) = SLIP.with(|s| *s.borrow()) else { return false };
    // The window alone: its view takes the key itself, and can't while it's held here.
    AnyWindowHandle::from(h).update(cx, |_, window, cx| text_field::key_into(window, name, cx)).unwrap_or(false)
}

/// Settings at `page`: on the test display when `IRIS_TEST_DISPLAY` says where it is (tests
/// never put a window on someone's screen), else fitted and centred inside the main screen's
/// usable work area.
pub fn open_settings(page: settings::Page, cx: &mut App) {
    live_settings::open_or_focus(
        page,
        |cx| {
            let (x, y, w, h) = test_display()
                .map(|(dx, dy)| (dx as f32 + 40.0, dy as f32 + 40.0, settings::WIDTH, settings::TITLE_BAR + settings::LIVE_H))
                .unwrap_or_else(|| {
                    fit_window_bounds(
                        primary_work_area(cx),
                        settings::WIDTH,
                        settings::TITLE_BAR + settings::LIVE_H,
                        settings::MIN_WIDTH,
                        settings::MIN_HEIGHT,
                        0.45,
                    )
                });
            Bounds { origin: point(px(x), px(y)), size: size(px(w), px(h)) }
        },
        cx,
    );
    // Settings is a window you work in: Iris comes to the front with it (never under test).
    if !textbridge::under_test() {
        cx.activate(true);
    }
}

/// The main screen's usable work area (excluding menu bar / Dock / taskbar), in screen points:
/// `[x, y, w, h]`. Uses GPUI's `visible_bounds` (DPI-scaled on macOS and Windows) with a
/// fallback to `visible_frame_at`.
pub fn primary_work_area(cx: &App) -> [f64; 4] {
    if let Some(d) = cx.primary_display() {
        let b = d.visible_bounds();
        let (x, y, w, h): (f32, f32, f32, f32) = (b.origin.x.into(), b.origin.y.into(), b.size.width.into(), b.size.height.into());
        if w > 100.0 && h > 100.0 {
            return [x as f64, y as f64, w as f64, h as f64];
        }
    }
    visible_frame_at(0.0, 0.0)
}

/// Fits a window of preferred size `(pref_w, pref_h)` inside a display's usable work area
/// `[wx, wy, ww, wh]`, keeping a breathing margin when the screen has room, never overflowing
/// the work area, and centering horizontally with `y_bias` vertical placement.
pub fn fit_window_bounds(work: [f64; 4], pref_w: f32, pref_h: f32, min_w: f32, min_h: f32, y_bias: f32) -> (f32, f32, f32, f32) {
    let (wx, wy, ww, wh) = (work[0] as f32, work[1] as f32, (work[2] as f32).max(320.0), (work[3] as f32).max(240.0));
    let margin = 24.0;
    let max_w = if ww > min_w + margin * 2.0 { ww - margin * 2.0 } else { ww };
    let max_h = if wh > min_h + margin * 2.0 { wh - margin * 2.0 } else { wh };
    let w = pref_w.min(max_w).max(min_w.min(ww));
    let h = pref_h.min(max_h).max(min_h.min(wh));
    let x = (wx + (ww - w) / 2.0).clamp(wx, wx + (ww - w).max(0.0));
    let y = (wy + (wh - h) * y_bias.clamp(0.0, 1.0)).clamp(wy, wy + (wh - h).max(0.0));
    (x.round(), y.round(), w.round(), h.round())
}

/// Closes the open slip if there is one; returns whether one was open.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn close_slip(cx: &mut App) -> bool {
    // On its way: it's removed as it arrives (and on Windows, its going tells the tray).
    if SLIP_OPENING.with(winopen::Slot::cancel) {
        // It never showed: the tray hears it went (the one put away doesn't say so itself).
        #[cfg(windows)]
        tray::note_slip_closed();
        return true;
    }
    let closed = SLIP
        .with(|s| s.borrow_mut().take())
        .is_some_and(|h| h.update(cx, |_, window, _| window.remove_window()).is_ok());
    #[cfg(windows)]
    if !closed {
        tray::note_slip_closed();
    }
    closed
}

/// A click on the flower (its frame in screen points): hangs the slip from it, centred under
/// it with its tail pointing up, 2 points below the bar, clamped inside the visible display
/// with its tail shifted to stay under the flower; another click puts it away.
pub fn toggle_slip(frame: [f64; 4], cx: &mut App) {
    if close_slip(cx) {
        return;
    }
    // A chosen drive that came or went since it was last looked at.
    live_place::refresh(cx);
    let visible = visible_frame_at(frame[0] + frame[2] / 2.0, frame[1] + frame[3] / 2.0);
    slip::set_max_width(slip::max_width_for_screen(visible[2] as f32));
    let slip_w = live_slip::current_slip_width(cx);
    let placement = live_slip::place_under_menubar(frame, visible, slip_w);
    live_slip::open_placed(
        placement,
        Some(std::rc::Rc::new(|_: &mut Window, cx: &mut App| open_settings(settings::Page::General, cx))),
        None,
        Some(&SLIP_OPENING),
        cx,
        |h, _| SLIP.with(|s| *s.borrow_mut() = Some(h)),
    );
}

/// Windows: toggles the slip from a computed tray placement (anchored above/beside the taskbar).
#[cfg(windows)]
pub fn toggle_slip_placed(placement: live_slip::Placement, return_target: Option<isize>, cx: &mut App) {
    if close_slip(cx) {
        return;
    }
    live_slip::open_placed(
        placement,
        Some(std::rc::Rc::new(|_: &mut Window, cx: &mut App| open_settings(settings::Page::General, cx))),
        return_target,
        Some(&SLIP_OPENING),
        cx,
        |h, _| SLIP.with(|s| *s.borrow_mut() = Some(h)),
    );
}

/// Calls the panel as the shortcut does: the text box's corner at the pointer (on the test
/// display, `IRIS_TEST_DISPLAY` + (220, 360) points, when a test says where it is).
pub fn call_panel(cx: &mut App) {
    let (x, y) = test_display().map(|(x, y)| (x + 220.0, y + 360.0)).unwrap_or_else(menubar::pointer);
    let (bx, by) = opening::BOX_AT;
    open_opening_with(point(px((x - bx as f64) as f32), px((y - by as f64) as f32)), cx, live::OpeningView::new);
}

/// The live moment's window at `origin`, its view made by `make`.
pub fn open_opening_with(origin: Point<Pixels>, cx: &mut App, make: impl FnOnce(&mut Context<live::OpeningView>) -> live::OpeningView + 'static) {
    open_opening_keys(origin, takes_keys(), cx, make)
}

/// The moment's window, taking the keyboard or not (the flower wilting after a Replace never
/// does: the paste's keys must reach the app).
pub fn open_opening_keys(origin: Point<Pixels>, keys: bool, cx: &mut App, make: impl FnOnce(&mut Context<live::OpeningView>) -> live::OpeningView + 'static) {
    open_opening_sized(origin, opening::SCENE.1, keys, None, |_| {}, cx, make, |_, _| {})
}

/// The moment's window pre-sized to `height` (so `flow.rs` can size from `paper_guess` up front
/// without an extra frame-1 resize), taking the keyboard or not. `dress` sees the window before
/// its first frame; `then` gets it once it's open (a `slot` keeps it the only one).
#[allow(clippy::too_many_arguments)]
pub fn open_opening_sized(
    origin: Point<Pixels>,
    height: f32,
    keys: bool,
    slot: Option<&'static std::thread::LocalKey<winopen::Slot>>,
    dress: impl FnOnce(&mut Window) + 'static,
    cx: &mut App,
    make: impl FnOnce(&mut Context<live::OpeningView>) -> live::OpeningView + 'static,
    then: impl FnOnce(WindowHandle<live::OpeningView>, &mut App) + 'static,
) {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds { origin, size: size(px(opening::SCENE.0), px(height)) })),
        titlebar: None,
        focus: keys,
        show: true,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        inactive_frame_interval: None,
        ..Default::default()
    };
    let build = move |window: &mut Window, cx: &mut App| {
        no_system_shadow(window);
        dress(window);
        let view = cx.new(make);
        if keys {
            let focus = view.read(cx).focus.clone();
            window.focus(&focus, cx);
            // Windows gives the keyboard to one window at a time, and the paste brings the app's back.
            if cfg!(target_os = "macos") {
                view.update(cx, |v, cx| v.watch_the_keyboard(window, cx));
            }
            // Once it's on screen: a window not shown yet can't take the keyboard.
            #[cfg(windows)]
            window.on_next_frame(|window, _| take_keyboard(window));
        }
        view
    };
    winopen::open(cx, slot, options, build, then);
}

/// macOS: the `NSView` backing `window`.
#[cfg(target_os = "macos")]
pub(crate) fn ns_view(window: &Window) -> Option<*mut objc2::runtime::AnyObject> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::AppKit(a) => Some(a.ns_view.as_ptr() as *mut objc2::runtime::AnyObject),
        _ => None,
    }
}

/// macOS: the `NSWindow` hosting `window`.
#[cfg(target_os = "macos")]
pub(crate) fn ns_window(window: &Window) -> Option<*mut objc2::runtime::AnyObject> {
    let view = ns_view(window)?;
    let w: *mut objc2::runtime::AnyObject = unsafe { objc2::msg_send![view, window] };
    (!w.is_null()).then_some(w)
}

/// macOS: height in points of the primary display (Cocoa bottom-left → top-left flip reference).
#[cfg(target_os = "macos")]
pub(crate) fn primary_screen_height() -> Option<f64> {
    let mtm = objc2::MainThreadMarker::new()?;
    objc2_app_kit::NSScreen::screens(mtm).firstObject().map(|s| s.frame().size.height)
}

/// Tags the window's Metal layer as sRGB, so macOS converts Iris's colours for the screen
/// they're on, as it does for the Swift app. GPUI leaves the layer untagged (unless asked for
/// Display P3), and an untagged layer's values go to the screen as they are: on a wide-colour
/// screen (every recent Mac's own) sRGB pinks and blues would show more saturated than Iris's.
pub fn color_managed(window: &Window) {
    #[cfg(target_os = "macos")]
    {
        use objc2::msg_send;
        use objc2::runtime::AnyObject;
        use objc2_core_graphics::{CGColorSpace, kCGColorSpaceSRGB};
        let Some(view) = ns_view(window) else { return };
        let Some(srgb) = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB })) else { return };
        unsafe {
            let layer: *mut AnyObject = msg_send![view, layer];
            if !layer.is_null() {
                let _: () = msg_send![layer, setColorspace: &*srgb];
                if std::env::var("IRIS_DEBUG").is_ok() {
                    let now: *const CGColorSpace = msg_send![layer, colorspace];
                    let name = if now.is_null() { None } else { CGColorSpace::name(Some(&*now)) };
                    eprintln!("colour: the layer's colour space is {:?}", name.map(|n| n.to_string()));
                }
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = window;
}

/// Turns off the shadow and edge macOS draws round a window. Iris's see-through windows (the
/// panel, the slip, the messages) draw their paper's own shadow; macOS's would outline the whole
/// window's rectangle, a dark frame round the paper.
pub fn no_system_shadow(window: &Window) {
    color_managed(window);
    #[cfg(target_os = "macos")]
    if let Some(w) = ns_window(window) {
        use objc2::msg_send;
        unsafe {
            let _: () = msg_send![w, setHasShadow: false];
            // GPUI makes every window titled, even one without a title bar, and macOS
            // draws a titled window's light top edge: a hairline across the top of the
            // see-through window. Borderless, as Swift's floating notes are (still a
            // panel that never activates Iris; GPUI's panel can still take the keys).
            const BORDERLESS_NONACTIVATING: usize = 1 << 7;
            let _: () = msg_send![w, setStyleMask: BORDERLESS_NONACTIVATING];
        }
    }
    // Windows 11 draws a thin border round every window, even a see-through one, and a frame
    // of its own (a light veil, a top edge and a shadow) round the whole window, most of which
    // is see-through room for the flower and the fold: a grey box round the panel. Neither here.
    #[cfg(windows)]
    if let Some(hwnd) = win32_handle(window) {
        use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMNCRP_DISABLED, DWMWA_BORDER_COLOR, DWMWA_NCRENDERING_POLICY};
        let none: u32 = 0xFFFF_FFFE; // DWMWA_COLOR_NONE
        let no_frame = DWMNCRP_DISABLED.0;
        unsafe {
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &none as *const u32 as *const _, 4);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_NCRENDERING_POLICY, &no_frame as *const i32 as *const _, 4);
        }
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    let _ = window;
}

#[cfg(windows)]
pub(crate) fn win32_handle(window: &Window) -> Option<windows::Win32::Foundation::HWND> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(windows::Win32::Foundation::HWND(h.hwnd.get() as _)),
        _ => None,
    }
}

/// Windows: brings Iris's window to the front with the keyboard. In a Windows 11 VM the panel
/// opened straight after the shortcut already was in front; this is for when it isn't (an app
/// slow to read). Windows refuses a plain SetForegroundWindow from a program in the background,
/// so Iris joins the front window's input queue for the call, the documented way to pass focus
/// between programs. GPUI's own activation isn't used: it taps
/// Alt to get the same right, and that Alt would reach the app you're writing in.
#[cfg(windows)]
pub fn take_keyboard(window: &Window) {
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows::Win32::UI::Input::KeyboardAndMouse::{SetActiveWindow, SetFocus};
    use windows::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, SetForegroundWindow,
    };
    let Some(hwnd) = win32_handle(window) else { return };
    unsafe {
        let front = GetForegroundWindow();
        let theirs = GetWindowThreadProcessId(front, None);
        let ours = GetCurrentThreadId();
        let joined = theirs != 0 && theirs != ours && AttachThreadInput(ours, theirs, true).as_bool();
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetActiveWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
        if joined {
            let _ = AttachThreadInput(ours, theirs, false);
        }
    }
}

/// Whether Iris's windows take the keyboard: in the app itself yes, never under test (unless
/// `IRIS_TAKE_KEYS` says so).
pub fn takes_keys() -> bool {
    std::env::var("IRIS_TAKE_KEYS").is_ok() || (!textbridge::under_test() && is_the_app(std::env::args().skip(1)))
}

/// Whether Iris was started as the app, and not for one of its tools (`--snap`, `--live-panel`…):
/// with nothing after its name, or only the word it gets from the Iris that moved it to Applications.
fn is_the_app(words: impl Iterator<Item = String>) -> bool {
    words.into_iter().all(|w| w == move_in::MOVED)
}

/// Makes `window` let go of the keyboard while staying on screen: taken off screen (which
/// resigns its key status, and Iris isn't the active app, so the keyboard goes back to the app
/// in front) and straight back, in front but without the keyboard.
pub fn give_up_keys(window: &Window) {
    #[cfg(target_os = "macos")]
    if let Some(w) = ns_window(window) {
        use objc2::msg_send;
        use objc2::runtime::{AnyObject, Bool};
        unsafe {
            let key: Bool = msg_send![w, isKeyWindow];
            if key.as_bool() {
                never_takes_keys(window); // it only wilts from here on
                let _: () = msg_send![w, orderOut: std::ptr::null_mut::<AnyObject>()];
                let _: () = msg_send![w, orderFront: std::ptr::null_mut::<AnyObject>()];
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = window;
}

/// `give_up_keys` for a panel put away with nothing to paste. After a Replace on Windows the paste
/// brings the app to the front itself; here nothing else would until the window goes. Whether it
/// did so here.
pub fn hand_back_keys(window: &Window) -> bool {
    give_up_keys(window);
    #[cfg(windows)]
    if win32_handle(window) == Some(unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }) {
        textbridge::activate(0); // the window Iris read, whatever the number
        return true;
    }
    false
}

/// Grows `window` by `up` points at its top and `down` at its bottom, in one step from its frame
/// as it is then, just after this frame (a frame change inside one would re-enter GPUI). GPUI's
/// own `resize` keeps a different corner on each platform.
pub fn grow_window<V: 'static>(window: &Window, up: f64, down: f64, cx: &mut Context<V>) {
    #[cfg(target_os = "macos")]
    {
        let handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            if this.upgrade().is_none() {
                return;
            }
            use objc2::msg_send;
            use objc2::rc::Retained;
            use objc2::runtime::AnyObject;
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            // Resolve & retain the live NSWindow/NSView via GPUI's handle, then exit `cx.update`
            // BEFORE calling `setFrame:` so macOS's synchronous `windowDidResize:` callback can
            // re-enter GPUI cleanly without colliding on the window borrow.
            let pair: Option<(Retained<AnyObject>, Retained<AnyObject>)> = cx.update(|cx| {
                handle
                    .update(cx, |_, window, _| {
                        let Ok(h) = HasWindowHandle::window_handle(window) else { return None };
                        let RawWindowHandle::AppKit(a) = h.as_raw() else { return None };
                        let view_ptr = a.ns_view.as_ptr() as *mut AnyObject;
                        let view = unsafe { Retained::retain(view_ptr)? };
                        let ns_window: Option<Retained<AnyObject>> = unsafe { msg_send![&*view, window] };
                        Some((ns_window?, view))
                    })
                    .ok()
                    .flatten()
            });
            let Some((ns_window, view)) = pair else { return };
            unsafe {
                // Cocoa's frame counts up from the bottom: the bottom edge goes down by `down`.
                let mut r: objc2_foundation::NSRect = msg_send![&*ns_window, frame];
                r.origin.y -= down;
                r.size.height += up + down;
                let _: () = msg_send![&*ns_window, setFrame: r, display: objc2::runtime::Bool::NO];
                // Drawn for the new size before the screen shows it.
                let _: () = msg_send![&*view, displayIfNeeded];
            }
        })
        .detach();
    }
    #[cfg(windows)]
    {
        let handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            if this.upgrade().is_none() {
                return;
            }
            use windows::Win32::Foundation::{HWND, RECT};
            use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, SetWindowPos, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOZORDER};
            // Resolve the live HWND via GPUI's handle, then exit `cx.update` BEFORE calling
            // `SetWindowPos` so Win32's synchronous `WM_SIZE` callback can re-enter GPUI cleanly.
            let target: Option<(isize, f64)> = cx.update(|cx| {
                handle
                    .update(cx, |_, window, _| {
                        let hwnd = win32_handle(window)?;
                        Some((hwnd.0 as isize, window.scale_factor() as f64))
                    })
                    .ok()
                    .flatten()
            });
            let Some((raw_hwnd, k)) = target else { return };
            let hwnd = HWND(raw_hwnd as _);
            let mut r = RECT::default();
            unsafe {
                if GetWindowRect(hwnd, &mut r).is_err() {
                    return;
                }
                let (up_px, down_px) = ((up * k).round() as i32, (down * k).round() as i32);
                let _ = SetWindowPos(hwnd, None, r.left, r.top - up_px, r.right - r.left, r.bottom - r.top + up_px + down_px,
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
            }
        })
        .detach();
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    let _ = (window, up, down, cx);
}

/// Gives `window` the size of what it shows, from its top left corner, and leaves the keyboard
/// where it is. On Windows GPUI's own `resize` also brings the window to the front with the
/// keyboard: the update card took it from an open check just by growing a button.
pub fn fit_without_keys(window: &mut Window, want: Size<Pixels>, cx: &App) {
    #[cfg(not(windows))]
    {
        let _ = cx;
        window.resize(want);
    }
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::{HWND, RECT};
        use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, GetWindowRect, SetWindowPos, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOZORDER};
        let Some(hwnd) = win32_handle(window) else { return };
        let raw_hwnd = hwnd.0 as isize;
        let k = window.scale_factor();
        let (w, h) = ((f32::from(want.width) * k).round() as i32, (f32::from(want.height) * k).round() as i32);
        // Just after this frame: `SetWindowPos` calls back into GPUI at once (`WM_SIZE`).
        cx.spawn(async move |_| {
            let hwnd = HWND(raw_hwnd as _);
            let (mut outer, mut inner) = (RECT::default(), RECT::default());
            unsafe {
                if GetWindowRect(hwnd, &mut outer).is_err() || GetClientRect(hwnd, &mut inner).is_err() {
                    return;
                }
                let (frame_w, frame_h) = (outer.right - outer.left - inner.right, outer.bottom - outer.top - inner.bottom);
                let _ = SetWindowPos(hwnd, None, 0, 0, w + frame_w, h + frame_h,
                    SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
            }
        })
        .detach();
    }
}

/// Where `window`'s top left is, in screen points from the top left of the first screen (GPUI
/// only gives a window's place on its own display).
pub fn window_origin(window: &Window) -> Option<(f64, f64)> {
    #[cfg(target_os = "macos")]
    {
        let w = ns_window(window)?;
        let frame: objc2_foundation::NSRect = unsafe { objc2::msg_send![w, frame] };
        let top = primary_screen_height()?;
        Some((frame.origin.x, top - (frame.origin.y + frame.size.height)))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let b = window.bounds();
        Some((f32::from(b.origin.x) as f64, f32::from(b.origin.y) as f64))
    }
}

/// The room on the screen holding a point (its visible frame: no menu bar, no Dock), in screen
/// points from the top left of the first screen: (x, y, w, h).
pub fn visible_frame_at(x: f64, y: f64) -> [f64; 4] {
    #[cfg(target_os = "macos")]
    {
        use objc2::MainThreadMarker;
        use objc2_app_kit::NSScreen;
        if let Some(mtm) = MainThreadMarker::new() {
            let screens = NSScreen::screens(mtm);
            let top = screens.firstObject().map_or(0.0, |s| s.frame().size.height);
            let flip = |r: objc2_foundation::NSRect| [r.origin.x, top - (r.origin.y + r.size.height), r.size.width, r.size.height];
            let mut first = None;
            for s in screens.iter() {
                let f = flip(s.frame());
                first.get_or_insert(flip(s.visibleFrame()));
                if x >= f[0] && x < f[0] + f[2] && y >= f[1] && y < f[1] + f[3] {
                    return flip(s.visibleFrame());
                }
            }
            if let Some(f) = first {
                return f;
            }
        }
    }
    // Windows: the work area (the screen less the taskbar) of the monitor at the point.
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST};
        unsafe {
            let m = MonitorFromPoint(POINT { x: x as i32, y: y as i32 }, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            if GetMonitorInfoW(m, &mut info).as_bool() {
                let r = info.rcWork;
                let s = screen_scale_at(r.left, r.top);
                return [r.left as f64 / s, r.top as f64 / s, (r.right - r.left) as f64 / s, (r.bottom - r.top) as f64 / s];
            }
        }
    }
    let _ = (x, y);
    [0.0, 0.0, 1920.0, 1080.0]
}

/// Windows: the scale (DPI / 96) of the monitor at a screen pixel.
#[cfg(windows)]
pub fn screen_scale_at(x: i32, y: i32) -> f64 {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONEAREST};
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    unsafe {
        let m = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        dx.max(96) as f64 / 96.0
    }
}

/// Whether a point (screen points) is on the test display (`IRIS_TEST_DISPLAY`, 1920×1080).
pub fn on_test_display(x: f64, y: f64) -> bool {
    test_display().is_some_and(|(dx, dy)| x >= dx && y >= dy && x < dx + 1920.0 && y < dy + 1080.0)
}

/// `IRIS_TEST_DISPLAY=x,y` (physical pixels, as the Rune copy takes it), in points.
pub fn test_display() -> Option<(f64, f64)> {
    let v = std::env::var("IRIS_TEST_DISPLAY").ok()?;
    let n: Vec<f64> = v.split(',').filter_map(|x| x.parse().ok()).collect();
    (n.len() == 2).then(|| (n[0] / 2.0, n[1] / 2.0))
}

/// `--live-panel [x y]`: the ⌃G moment live, the scene's top left at `x, y` (screen points).
#[cfg(feature = "tooling")]
fn live_opening(origin: Option<(f32, f32)>) {
    if std::env::var("IRIS_TAKE_KEYS").is_err() {
        refuse_keys();
    }
    gpui_platform::application().run(move |cx: &mut App| {
        start(cx);
        let (x, y) = origin.unwrap_or((200.0, 200.0));
        open_opening_with(point(px(x), px(y)), cx, live::OpeningView::new);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
    });
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg = |name: &str| args.iter().position(|a| a == name);
    // `scripts/verify`'s modes, sealed on the test display (`driven.rs`).
    if driven::on() {
        if arg("--practice-box").is_some() {
            return driven::practice_box();
        }
        if let Some(i) = arg("--setup-preview") {
            return driven::setup_preview(args.get(i + 1).cloned().unwrap_or("1-allow".into()));
        }
        return driven::run();
    }
    // Windows tooling: what the language check sees in each draft of a JSON list (the script's
    // share, each word and whether Windows' dictionaries know it), to tune it against the Mac's.
    #[cfg(all(windows, feature = "tooling"))]
    if let Some(i) = arg("--language-features") {
        let drafts: Vec<String> = serde_json::from_str(&std::fs::read_to_string(&args[i + 1]).unwrap()).unwrap();
        let dict = spelling_win::Dictionaries::open();
        let out: Vec<serde_json::Value> = drafts.iter().map(|t| {
            let letters: Vec<char> = t.chars().filter(|c| c.is_alphabetic()).collect();
            let latin = letters.iter().filter(|c| (**c as u32) < 0x250).count();
            let words: Vec<serde_json::Value> = t.split(|c: char| !c.is_alphabetic() && c != '\'')
                .filter(|w| w.chars().count() > 1)
                .map(|w| serde_json::json!([w, dict.knows(w)])).collect();
            serde_json::json!({"letters": letters.len(), "latin": latin, "words": words, "windows": spelling_win::looks_foreign(t, &dict)})
        }).collect();
        std::fs::write(&args[i + 2], serde_json::to_string(&out).unwrap()).unwrap();
        return;
    }
    if let Some(i) = arg("--verify-policy") {
        let Some(path) = args.get(i + 1) else {
            eprintln!("usage: iris --verify-policy <policy.json> [--test-keys] [--eval <platform> <installed> <os>]");
            std::process::exit(2);
        };
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("verify-policy: cannot read {path}: {e}");
                std::process::exit(1);
            }
        };
        #[allow(unused_mut)]
        let mut keys: Vec<(&str, &str)> = update_policy::POLICY_KEYS.to_vec();
        #[cfg(any(test, feature = "tooling"))]
        if arg("--test-keys").is_some() {
            keys.push((update_feed::TEST_POLICY_KEY_ID, update_feed::TEST_POLICY_PUB_HEX));
        }
        let policy = match update_policy::verify_envelope(&bytes, &keys, update_policy::MIN_POLICY_SEQ) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("verify-policy: INVALID: {e}");
                std::process::exit(1);
            }
        };
        if let Some(ei) = arg("--eval") {
            let (Some(plat), Some(inst), Some(os_raw)) = (args.get(ei + 1), args.get(ei + 2), args.get(ei + 3)) else {
                eprintln!("usage: --eval <platform> <installed> <os>");
                std::process::exit(2);
            };
            let verdict = update_policy::evaluate(&policy, plat, inst, os_raw);
            match verdict {
                update_policy::Verdict::Unknown => println!("unknown\t-\t-"),
                update_policy::Verdict::UpToDate => println!("up-to-date\t-\t-"),
                update_policy::Verdict::Available { target, .. } => println!("available\t{target}\t-"),
                update_policy::Verdict::Recommended { target, why, .. } => {
                    println!("recommended\t{target}\t{}", why.as_deref().unwrap_or("-"));
                }
                update_policy::Verdict::Required { target, why, .. } => println!("required\t{target}\t{why}"),
                update_policy::Verdict::Unsafe { target, why, .. } => println!("unsafe\t{target}\t{why}"),
                update_policy::Verdict::Recalled { is_unsafe, why } => {
                    println!("{}\t-\t{why}", if is_unsafe { "recalled-unsafe" } else { "recalled" });
                }
            }
        } else {
            println!("ok\tv={}\tseq={}\tplatforms={}", policy.v, policy.seq, policy.platforms.len());
        }
        return;
    }
    #[cfg(feature = "tooling")]
    {
        if arg("--list-states").is_some() {
            for (i, st) in model::states().iter().enumerate() {
                println!("s{:02}\t{}", i + 1, st.caption);
            }
            return;
        }
        if let Some(at) = arg("--snap") {
            if args.get(at + 1).is_some_and(|a| a.ends_with(".png")) {
                let val = |name: &str| arg(name).and_then(|i| args.get(i + 1)).cloned();
                let (w, h) = val("--size").and_then(|s| { let (a, b) = s.split_once('x')?; Some((a.parse().ok()?, b.parse().ok()?)) }).unwrap_or((900.0, 460.0));
                let t = val("--at").and_then(|v| v.parse().ok()).unwrap_or(0.0);
                let scale = val("--scale").and_then(|v| v.parse().ok()).unwrap_or(2.0);
                snap_scene(&args[at + 1], &val("--scene").unwrap_or("opening-full".into()), w, h, t, scale).unwrap();
                return;
            }
            let dir = args.get(at + 1).cloned().unwrap_or("/tmp/iris-gpui/gpui".into());
            snap(&dir, 2.0).unwrap();
            return;
        }
        if let Some(i) = arg("--live-settings") {
            let origin = (|| Some((args.get(i + 1)?.parse::<f32>().ok()?, args.get(i + 2)?.parse::<f32>().ok()?)))();
            let page = args.get(i + 3).and_then(|n| settings::Page::from_slug(n)).unwrap_or(settings::Page::General);
            if std::env::var("IRIS_TAKE_KEYS").is_err() {
                refuse_keys();
            }
            gpui_platform::application().run(move |cx: &mut App| {
                start(cx);
                // The settings saved in `IRIS_HOME`, the brain told of changes, the control socket.
                app::serve_settings(cx);
                if let Some((x, y)) = origin {
                    live_settings::open(point(px(x), px(y)), page, cx);
                } else {
                    let (x, y, w, h) = fit_window_bounds(
                        primary_work_area(cx),
                        settings::WIDTH,
                        settings::TITLE_BAR + settings::LIVE_H,
                        settings::MIN_WIDTH,
                        settings::MIN_HEIGHT,
                        0.45,
                    );
                    live_settings::open_bounds(Bounds { origin: point(px(x), px(y)), size: size(px(w), px(h)) }, page, cx);
                }
                // With its last window: a message or a note going away leaves the rest up.
                cx.on_window_closed(|cx, _| {
                    if cx.windows().is_empty() {
                        cx.quit();
                    }
                }).detach();
            });
            return;
        }
        if let Some(i) = arg("--live-setup") {
            // `--live-setup <state> [x y]`: a setup state in a window of its own (as `Iris
            // --setup-preview` opens one), its height fitted to the page.
            let id = args.get(i + 1).cloned().unwrap_or("1-allow".into());
            let origin = (|| Some((args.get(i + 2)?.parse::<f32>().ok()?, args.get(i + 3)?.parse::<f32>().ok()?)))().unwrap_or((240.0, 120.0));
            if std::env::var("IRIS_TAKE_KEYS").is_err() {
                refuse_keys();
            }
            gpui_platform::application().run(move |cx: &mut App| {
                start(cx);
                let Some(state) = setup::states().into_iter().find(|s| s.id == id) else { cx.quit(); return };
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds { origin: point(px(origin.0), px(origin.1)), size: size(px(setup::WIDTH), px(settings::TITLE_BAR + setup::HEIGHT)) })),
                    titlebar: Some(TitlebarOptions { title: Some("Set up Iris".into()), appears_transparent: true, traffic_light_position: None }),
                    focus: std::env::var("IRIS_TAKE_KEYS").is_ok(),
                    show: true,
                    is_resizable: false,
                    ..Default::default()
                };
                let build = move |window: &mut Window, cx: &mut App| {
                    color_managed(window);
                    cx.new(|_| SetupView { state })
                };
                winopen::open(cx, None, options, build, |_, _| {});
                cx.on_window_closed(|cx, _| cx.quit()).detach();
            });
            return;
        }
        if let Some(i) = arg("--live-slip") {
            let origin = (|| Some((args.get(i + 1)?.parse().ok()?, args.get(i + 2)?.parse().ok()?)))();
            live_slip(origin);
            return;
        }
        if let Some(i) = arg("--live-panel") {
            let origin = (|| Some((args.get(i + 1)?.parse().ok()?, args.get(i + 2)?.parse().ok()?)))();
            live_opening(origin);
            return;
        }
    }
    #[cfg(not(feature = "tooling"))]
    if arg("--snap").is_some() {
        eprintln!("--snap needs the tooling feature");
        std::process::exit(2);
    }
    // No mode: Iris itself.
    app::run();
}

/// Windows: Settings and setup have no title bar (their paper runs to the top edge, as on the
/// Mac), so a strip along the top drags the window (and double-clicks to maximize/restore) and
/// hand-drawn ink controls at the top right minimize, maximize/restore, and close it. All use
/// Windows' own window control areas (Snap Layouts, Aero Snap, Alt+F4 all behave natively).
/// Nothing on the Mac, where the traffic lights are.
pub fn windows_chrome(scale: f32, maximized: bool) -> Option<AnyElement> {
    if keys::is_mac() {
        return None;
    }
    let ink = col(hue::I12);
    let mut min_p = pen::Pen::new();
    min_p.m(1.5, 7.6);
    min_p.q(6.0, 7.2, 10.5, 7.7);
    let min_icon = parts::drawn(12.0, 12.0, min_p, Some(1.6), ink);
    let max_icon = if maximized {
        // Restore: two overlapping hand-drawn ink squares.
        let mut p = pen::Pen::new();
        p.m(1.2, 3.6);
        p.q(5.0, 3.3, 8.6, 3.6);
        p.q(8.9, 7.2, 8.5, 10.8);
        p.q(4.8, 11.1, 1.3, 10.7);
        p.q(1.0, 7.2, 1.2, 3.6);
        p.m(3.4, 3.4);
        p.l(3.5, 1.4);
        p.q(7.2, 1.1, 10.8, 1.5);
        p.q(11.1, 5.2, 10.7, 8.8);
        p.l(8.8, 8.7);
        parts::drawn(12.0, 12.0, p, Some(1.4), ink)
    } else {
        let mut p = pen::Pen::new();
        p.m(1.6, 1.8);
        p.q(6.0, 1.4, 10.4, 1.7);
        p.q(10.7, 6.0, 10.3, 10.4);
        p.q(6.0, 10.7, 1.7, 10.3);
        p.q(1.4, 6.0, 1.6, 1.8);
        parts::drawn(12.0, 12.0, p, Some(1.5), ink)
    };
    let cross = crate::toast::brush_cross(31, 12.0, 12.0, scale);
    let wash = col(hue::I3);
    let close_wash = riso::over(riso::ink::RED, 0.14, riso::ink::PAPER);
    Some(div().absolute().top_0().left_0().w_full().h(px(settings::TITLE_BAR))
        .child(div().id("window-drag").absolute().top_0().left_0().right(px(116.0)).h(px(settings::TITLE_BAR))
            .window_control_area(WindowControlArea::Drag))
        .child(div().id("window-minimize").role(Role::Button).aria_label("Minimize")
            .absolute().top(px(2.0)).right(px(78.0)).w(px(32.0)).h(px(24.0)).rounded(px(5.0))
            .flex().items_center().justify_center().cursor_pointer()
            .hover(move |s| s.bg(wash))
            .occlude()
            .window_control_area(WindowControlArea::Min).child(min_icon))
        .child(div().id("window-maximize").role(Role::Button).aria_label(if maximized { "Restore" } else { "Maximize" })
            .absolute().top(px(2.0)).right(px(42.0)).w(px(32.0)).h(px(24.0)).rounded(px(5.0))
            .flex().items_center().justify_center().cursor_pointer()
            .hover(move |s| s.bg(wash))
            .occlude()
            .window_control_area(WindowControlArea::Max).child(max_icon))
        .child(div().id("window-close").role(Role::Button).aria_label("Close")
            .absolute().top(px(2.0)).right(px(6.0)).w(px(32.0)).h(px(24.0)).rounded(px(5.0))
            .flex().items_center().justify_center().cursor_pointer()
            .hover(move |s| s.bg(close_wash))
            .occlude()
            .window_control_area(WindowControlArea::Close).child(cross))
        .into_any_element())
}

#[cfg(test)]
mod tests {
    use super::{fit_window_bounds, is_the_app, move_in};

    #[test]
    fn an_iris_that_just_moved_in_still_takes_the_keyboard() {
        let app = |words: &[&str]| is_the_app(words.iter().map(|w| w.to_string()));
        assert!(app(&[]));
        assert!(app(&[move_in::MOVED]));
        assert!(!app(&["--live-panel"]));
        assert!(!app(&[move_in::MOVED, "--snap"]));
    }

    #[test]
    fn fit_window_bounds_keeps_preferred_size_on_large_display() {
        let (x, y, w, h) = fit_window_bounds([0.0, 0.0, 1920.0, 1040.0], 940.0, 768.0, 680.0, 420.0, 0.45);
        assert_eq!((w, h), (940.0, 768.0));
        assert!(x >= 0.0 && x + w <= 1920.0);
        assert!(y >= 0.0 && y + h <= 1040.0);
    }

    #[test]
    fn fit_window_bounds_clamps_on_small_laptop_and_scaled_windows_screens() {
        // 1366x768 laptop minus 40px taskbar -> 1366x728 work area.
        let (x, y, w, h) = fit_window_bounds([0.0, 0.0, 1366.0, 728.0], 940.0, 768.0, 680.0, 420.0, 0.45);
        assert_eq!(w, 940.0);
        assert!(h <= 728.0 && h >= 420.0);
        assert!(x >= 0.0 && x + w <= 1366.0);
        assert!(y >= 0.0 && y + h <= 728.0);

        // 1920x1080 at 150% DPI scaling minus 48pt taskbar -> 1280x672 work area (Setup & Settings).
        for (pw, ph, mw, mh) in [(940.0, 768.0, 680.0, 420.0), (720.0, 748.0, 580.0, 440.0)] {
            let (x, y, w, h) = fit_window_bounds([0.0, 0.0, 1280.0, 672.0], pw, ph, mw, mh, 1.0 / 3.0);
            assert!(x >= 0.0 && x + w <= 1280.0, "x={x} w={w}");
            assert!(y >= 0.0 && y + h <= 672.0, "y={y} h={h}");
            assert!(h <= 672.0 && h >= mh);
        }
    }

    #[test]
    fn fit_window_bounds_handles_tiny_and_offset_displays() {
        // Smaller than preferred and even smaller than min width/height.
        let (x, y, w, h) = fit_window_bounds([-800.0, 25.0, 640.0, 440.0], 940.0, 768.0, 680.0, 420.0, 0.5);
        assert_eq!((w, h), (640.0, 440.0));
        assert_eq!((x, y), (-800.0, 25.0));

        // 800x560 netbook / 200% scaled display.
        let (x, y, w, h) = fit_window_bounds([0.0, 0.0, 800.0, 560.0], 940.0, 768.0, 680.0, 420.0, 0.45);
        assert!(w <= 800.0 && w >= 680.0);
        assert!(h <= 560.0 && h >= 420.0);
        assert!(x >= 0.0 && x + w <= 800.0);
        assert!(y >= 0.0 && y + h <= 560.0);
    }
}
