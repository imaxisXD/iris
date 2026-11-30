//! Settings, live: the window the slip's Settings… opens (`--live-settings [x y] [page]` opens it
//! alone). The rail turns the page; each page scrolls; every control works, saves at once and
//! moves as the Swift one does (`settings_live`, `settings_controls`). Opened without taking the
//! keyboard from the app in front unless `IRIS_TAKE_KEYS` is set.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::*;

use crate::settings::{self, Ctx, Fields, Page, Turn, Values};
use crate::interact::{self, Anim};
use crate::text_field::{Field, TextField};

pub struct SettingsView {
    pub page: Page,
    pub values: Values,
    pub anim: Rc<RefCell<Anim>>,
    shown: Page,
    reduce_motion: bool,
    start: Instant,
    scroll: ScrollHandle,
    rail_scroll: ScrollHandle,
    last_max_scroll: Rc<Cell<f32>>,
    focus: FocusHandle,
    fields: [Entity<TextField>; 4],
    /// The recorders' keyboard: where keys go while one listens.
    keys: [FocusHandle; 2],
}

/// What the window keeps between frames that isn't saved: the recorder listening, the Delete
/// under the pointer, the update check's answer.
#[derive(Default)]
pub struct Moment {
    pub recording: Option<crate::pages::shortcuts::Recording>,
    pub crossing: Option<String>,
    pub update_check: Option<crate::pages::updates::Check>,
    /// The version whose notes Updates shows (none: the newest).
    pub picked_version: Option<String>,
}

thread_local! {
    pub static MOMENT: RefCell<Moment> = RefCell::new(Moment::default());
    /// The Settings window, for the control socket.
    static WINDOW: RefCell<Option<WindowHandle<SettingsView>>> = const { RefCell::new(None) };
}

impl SettingsView {
    pub fn new(page: Page, window: &mut Window, cx: &mut Context<Self>) -> SettingsView {
        crate::text_field::init(cx);
        let fields: [Entity<TextField>; 4] = std::array::from_fn(|_| TextField::new(cx));
        // What's typed decides what the page shows (Add lights up): draw again as it changes.
        for f in &fields {
            cx.observe(f, |_, _, cx| cx.notify()).detach();
        }
        let keys: [FocusHandle; 2] = std::array::from_fn(|_| cx.focus_handle());
        // Clicking away (or the window going to the back) ends the listening, or the shortcuts
        // would stay let go of until someone came back.
        for (i, k) in keys.iter().enumerate() {
            cx.on_blur(k, window, move |_, _, cx| {
                crate::pages::shortcuts::stop(Some(i as i64 + 1));
                cx.notify();
            }).detach();
        }
        // About starts playing again, its phrases at their first catch.
        crate::pages::about::reset();
        let reduce_motion = crate::live_slip::reduce_motion();
        // Animate Settings › Model & memory's garden (and ticker) smoothly at a steady cadence;
        // in light mode, stay quiet at rest but still animate active downloads and wake-ups.
        if !reduce_motion && !crate::driven::on() {
            cx.spawn(async move |this, cx| {
                loop {
                    let active = this.read_with(cx, |v, cx| {
                        if v.page != Page::Model {
                            return None;
                        }
                        let light = crate::app::settings().light_mode_active();
                        let working = crate::brain::get(cx).is_some_and(|b| {
                            matches!(b.read(cx).engine, crate::brain::Engine::Downloading(_) | crate::brain::Engine::Loading)
                        });
                        if working || !light {
                            Some(crate::garden::frame_interval(light))
                        } else {
                            None
                        }
                    });
                    match active {
                        Ok(Some(interval)) => {
                            cx.background_executor().timer(interval).await;
                            if this.update(cx, |_, cx| cx.notify()).is_err() {
                                return;
                            }
                        }
                        Ok(None) => {
                            cx.background_executor().timer(Duration::from_millis(200)).await;
                        }
                        Err(_) => return,
                    }
                }
            })
            .detach();
        }
        SettingsView {
            page,
            values: Values::default(),
            anim: Rc::default(),
            shown: page,
            reduce_motion,
            start: Instant::now(),
            scroll: ScrollHandle::new(),
            rail_scroll: ScrollHandle::new(),
            last_max_scroll: Rc::new(Cell::new(-1.0)),
            focus: cx.focus_handle(),
            fields,
            keys,
        }
    }
}

impl Drop for SettingsView {
    fn drop(&mut self) {
        // Ensure global shortcuts are restored if Settings closes while a recorder is active,
        // and stop the About meadow painter thread / release its buffers.
        crate::pages::shortcuts::stop(None);
        crate::pages::about::shutdown();
    }
}

/// The values the page draws, from the settings saved on this Mac and the brain.
fn values(anim: &Anim, reduce_motion: bool, page: Page, garden_t: f64, cx: &App) -> Values {
    let brain = crate::brain::get(cx).map(|b| b.read(cx));
    use crate::pages::notes::{self, NOTES};
    let s = crate::app::settings();
    let mut v = Values::default();
    v.placement = match s.placement {
        crate::store::Placement::AboveField => 0,
        crate::store::Placement::BelowField => 1,
        crate::store::Placement::NearPointer => 2,
    };
    let tones = crate::tones::ToneList::from_settings(&s);
    v.modes = tones.shown().iter().map(|m| (m.id.clone(), m.label.clone())).collect();
    v.starts_in = v.modes.iter().position(|m| m.0 == tones.default_id).unwrap_or(0);
    v.show_changes = s.show_changes;
    v.panel_when_clean = s.show_panel_when_clean;
    v.answer_cache = match s.answer_cache {
        crate::store::AnswerCache::Off => 0,
        crate::store::AnswerCache::WhileOpen => 1,
        crate::store::AnswerCache::Recent => 2,
    };
    v.notes = std::array::from_fn(|i| s.shows(settings::NOTE_NAMES[i]));
    // Asking macOS whether Iris opens at login takes about 20 ms: only General shows it, and
    // About and Updates draw every frame while they move.
    v.open_at_login = page == Page::General && crate::login_item::enabled();
    v.login_problem = crate::login_item::problem();
    let landed = |i: usize| notes::landed(NOTES[i]);
    let quiet = reduce_motion || s.light_mode_active();
    let (i, t) = anim.demo.playing(Instant::now(), notes::LENGTH, NOTES.len(), if quiet { Some(&landed) } else { None });
    v.demo = Some((NOTES[i], t));
    v.demo_keys = crate::tones::caps(s.quick_fix_shortcut.unwrap_or(s.open_shortcut));
    v.open_shortcut = s.open_shortcut;
    v.quick_fix = s.quick_fix_shortcut;
    v.tones = settings::tone_rows(&s);
    v.style_rules = s.style_rules.clone();
    v.glossary = s.glossary.clone();
    v.excluded = s.excluded_apps.iter().map(|a| (a.bundle_id.clone(), a.name.clone())).collect();
    v.per_app = tones.per_app.clone();
    v.idle_minutes = s.idle_minutes;
    v.load_at_launch = s.load_at_launch;
    v.light_mode = s.light_mode_active();
    MOMENT.with(|m| {
        let m = m.borrow();
        v.recording = m.recording.clone();
        // Check for Updates, as the app's one check has it (the slip shows the same).
        v.update_check = m.update_check.or_else(|| Some(crate::pages::updates::from_phase(&crate::updater::phase(cx))));
        let dynamic_rec = crate::model_compare::recommended(crate::model_compare::mac_memory_gb());
        v.model = brain.map(|b| crate::pages::model::Live {
            engine: b.engine.clone(),
            chosen: s.model.clone().or_else(|| b.chosen.clone()).unwrap_or_else(|| b.recommended.clone().unwrap_or_else(|| dynamic_rec.into())),
            models: b.models.iter().map(|m| (m.id.clone(), m.download_size.clone(), m.downloaded)).collect(),
            recommended: b.recommended.clone().unwrap_or_else(|| dynamic_rec.into()),
            crossing: m.crossing.clone(),
            garden_t,
        });
    });
    v
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let began = Instant::now();
        crate::riso::let_go_of_last_frame(window);
        crate::pages::about::let_go(window);
        // A page turned to starts at rest: nothing on it replays.
        if self.shown != self.page {
            // A recorder on the page left stops listening (Swift's `onDisappear`).
            crate::pages::shortcuts::stop(None);
            self.anim.borrow_mut().reset();
            crate::pages::about::reset();
            self.scroll.set_offset(point(px(0.0), px(0.0)));
            self.last_max_scroll.set(-1.0);
            // Unmounted fields stop blinking instead of waking Settings every 530 ms.
            for f in &self.fields {
                f.update(cx, |f, _| f.clear_focus_state());
            }
            self.shown = self.page;
        }
        let light = crate::app::settings().light_mode_active();
        let model_working = crate::brain::get(cx).is_some_and(|b| {
            matches!(b.read(cx).engine, crate::brain::Engine::Downloading(_) | crate::brain::Engine::Loading)
        });
        let garden_t = if self.reduce_motion || crate::driven::on() || (light && !model_working) {
            1000.0
        } else {
            1000.0 + self.start.elapsed().as_secs_f64()
        };
        self.values = values(&self.anim.borrow(), self.reduce_motion, self.page, garden_t, cx);
        let t_values = began.elapsed().as_secs_f64() * 1000.0;
        let [word, tone_name, tone_how, rule] = &self.fields;
        let field = |e: &Entity<TextField>| Field::of(e, window, cx);
        self.values.fields = Some(Fields { keys: self.keys.clone(), word: field(word), tone_name: field(tone_name), tone_how: field(tone_how), rule: field(rule) });
        let entity = cx.entity();
        let press = move |p: Page| -> Box<dyn Fn(&ClickEvent, &mut Window, &mut App)> {
            let e = entity.clone();
            Box::new(move |_, _, cx| e.update(cx, |v, cx| { v.page = p; cx.notify() }))
        };
        let turn = Turn { press: &press };
        let scale = window.scale_factor();
        let vp = window.viewport_size();
        let viewport = (f32::from(vp.width), f32::from(vp.height));
        let (anim, values, page_) = (self.anim.clone(), &self.values, self.page);
        let scroll = &self.scroll;
        let rail_scroll = &self.rail_scroll;
        let page = interact::build(&anim, self.reduce_motion, window, cx, || {
            settings::window_live(page_, values, &turn, viewport, Some(scroll), Some(rail_scroll), &Ctx { scale })
        });
        let t_build = began.elapsed().as_secs_f64() * 1000.0;
        // The note demo plays: draw the next frame too (held still under Reduce Motion or light mode).
        if self.page == Page::General && !self.reduce_motion && !light {
            window.request_animation_frame();
        }
        // After layout, refresh once if the scroll travel changed (first frame, page turn, or
        // resize) so the ink scrollbar reflects the new page height immediately.
        let scroll_ref = self.scroll.clone();
        let seen = self.last_max_scroll.clone();
        let sync_scroll = canvas(|_, _, _| (), move |_, _, window, _| {
            let now = f32::from(scroll_ref.max_offset().y).max(0.0);
            if (now - seen.get()).abs() > 1.0 {
                seen.set(now);
                window.refresh();
            }
        }).absolute().size_0();
        // `IRIS_TRACE`: the main thread's time for this frame, building to painting.
        let trace = std::env::var("IRIS_TRACE").is_ok().then(|| canvas(|_, _, _| (), move |_, _, _, _| {
            eprintln!("settings frame cpu_ms={:.3} values={t_values:.2} built={t_build:.2}", began.elapsed().as_secs_f64() * 1000.0);
        }).absolute().size_0());
        let scroll_step = (viewport.1 - settings::TITLE_BAR).max(160.0);
        div().size_full().track_focus(&self.focus)
            .on_key_down(cx.listener(move |v, e: &KeyDownEvent, window, cx| {
                let typing = v.fields.iter().any(|f| f.read(cx).focus_handle().is_focused(window))
                    || v.keys.iter().any(|k| k.is_focused(window));
                if typing || e.keystroke.modifiers.platform || e.keystroke.modifiers.control || e.keystroke.modifiers.alt {
                    return;
                }
                if crate::settings_kit::scroll_key(e.keystroke.key.as_str(), &v.scroll, scroll_step) {
                    cx.notify();
                }
            }))
            .child(page).children(crate::windows_chrome(scale, window.is_maximized())).child(crate::confirm::layer(window, cx)).child(sync_scroll).children(trace)
    }
}

/// Opens Settings at `page`, its top left at `origin` (screen points) at the preferred size.
pub fn open(origin: Point<Pixels>, page: Page, cx: &mut App) -> Option<WindowHandle<SettingsView>> {
    open_bounds(Bounds { origin, size: size(px(settings::WIDTH), px(settings::TITLE_BAR + settings::LIVE_H)) }, page, cx)
}

/// Opens Settings at `page` inside `bounds` (screen points), resizable with minimum bounds.
pub fn open_bounds(bounds: Bounds<Pixels>, page: Page, cx: &mut App) -> Option<WindowHandle<SettingsView>> {
    let w: f32 = bounds.size.width.into();
    let h: f32 = bounds.size.height.into();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        // A see-through title bar over the page's own paper band, with the window's buttons on it.
        titlebar: Some(TitlebarOptions { title: Some("Iris Settings".into()), appears_transparent: true, traffic_light_position: None }),
        focus: crate::takes_keys(),
        show: true,
        kind: WindowKind::Normal,
        is_resizable: true,
        is_minimizable: true,
        window_min_size: Some(size(px(settings::MIN_WIDTH.min(w)), px(settings::MIN_HEIGHT.min(h)))),
        ..Default::default()
    };
    let h = cx.open_window(options, |window, cx| {
        crate::color_managed(window);
        cx.new(|cx| {
            // Back to Settings: Open at login may have changed in System Settings meanwhile.
            cx.observe_window_activation(window, |_, window, cx| {
                if window.is_window_active() {
                    crate::login_item::forget();
                    cx.notify();
                }
            }).detach();
            // The model's state, as the brain tells it, redraws the page; so does the update check.
            if let Some(b) = crate::brain::get(cx) {
                cx.observe(&b, |_, _, cx| cx.notify()).detach();
            }
            let st = crate::updater::state(cx);
            cx.observe(&st, |_, _, cx| cx.notify()).detach();
            SettingsView::new(page, window, cx)
        })
    }).ok();
    WINDOW.with(|w| *w.borrow_mut() = h);
    h
}

/// For a test, which can't type into a window that isn't in front: presses `keystroke` (`a`,
/// `cmd-a`, `enter`, `escape`…) in Settings through its own key handling, as if typed. True if
/// something took it.
pub fn key(keystroke: &str, cx: &mut App) -> bool {
    let Some(h) = WINDOW.with(|w| *w.borrow()) else { return false };
    // Through the window, not the view: the keys' handlers update the view themselves.
    cx.update_window(h.into(), |_, window, cx| crate::text_field::key_into(window, keystroke, cx)).unwrap_or(false)
}

/// For a test: types `text` into Settings, a key at a time, through its own key handling.
pub fn type_text(text: &str, cx: &mut App) -> bool {
    let Some(h) = WINDOW.with(|w| *w.borrow()) else { return false };
    cx.update_window(h.into(), |_, window, cx| {
        let mut took = true;
        for ch in text.chars() {
            let key = if ch == ' ' { "space".to_string() } else { ch.to_lowercase().to_string() };
            let k = Keystroke { modifiers: Modifiers { shift: ch.is_uppercase(), ..Default::default() }, key, key_char: Some(ch.to_string()) };
            took &= window.dispatch_keystroke(k, cx);
        }
        took
    }).unwrap_or(false)
}

/// A page by the name the scenes use (`general`, `model`…).
pub fn page_named(name: &str) -> Option<Page> {
    Page::from_slug(name)
}

/// Open setup (`irisShowOnboarding`): the setup window, at the step that isn't done.
pub fn open_setup(cx: &mut App) {
    crate::live_setup::show(cx);
}
