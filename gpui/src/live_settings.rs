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
    fields: [Entity<TextField>; 5],
    /// The sheet a report is written on, up or not.
    report: Entity<crate::report_sheet::ReportSheet>,
    /// The recorders' keyboard: where keys go while one listens.
    keys: [FocusHandle; 3],
    /// The key a recorder just had may still be down: the page waits for the next one.
    not_ours: bool,
    /// Active periodic wakeup task (strictly `None` on quiet pages / unfocused windows).
    tick_task: Option<Task<()>>,
    tick_interval_ms: u64,
    /// Listener for async frames arriving from `pages::about`'s `iris-meadow` thread (only alive on About).
    about_wake_task: Option<Task<()>>,
}

/// What the window keeps between frames that isn't saved: the recorder listening, Try Bench's
/// live practice state, the Delete under the pointer, the update check's answer.
#[derive(Default)]
pub struct Moment {
    pub recording: Option<crate::pages::shortcuts::Recording>,
    pub bench: crate::pages::shortcuts::BenchState,
    pub crossing: Option<String>,
    pub update_check: Option<crate::pages::updates::Check>,
    /// The version whose notes Updates shows (none: the newest).
    pub picked_version: Option<String>,
}

thread_local! {
    pub static MOMENT: RefCell<Moment> = RefCell::new(Moment::default());
    /// The Settings window, for the control socket.
    static WINDOW: RefCell<Option<WindowHandle<SettingsView>>> = const { RefCell::new(None) };
    /// Active page when the Settings window is open (cleared in `Drop`).
    static OPEN_PAGE: Cell<Option<Page>> = const { Cell::new(None) };
    /// Settings asked for and not open yet, and the page last asked for meanwhile.
    static OPENING: crate::winopen::Slot = const { crate::winopen::Slot::new() };
    static PAGE_ON_ITS_WAY: Cell<Option<Page>> = const { Cell::new(None) };
    /// The sheet for a report is to be up when Settings opens.
    static REPORT_ON_ITS_WAY: Cell<bool> = const { Cell::new(false) };
}

/// True when the Settings window is open and showing `page`.
pub fn is_open_on(page: Page) -> bool {
    OPEN_PAGE.with(|p| p.get() == Some(page))
}

impl SettingsView {
    pub fn new(page: Page, window: &mut Window, cx: &mut Context<Self>) -> SettingsView {
        crate::text_field::init(cx);
        let fields: [Entity<TextField>; 5] = std::array::from_fn(|_| TextField::new(cx));
        // Try Bench's practice box starts with the short practice typo.
        fields[4].update(cx, |f, cx| f.set(crate::pages::shortcuts::BENCH_DRAFT, cx));
        // What's typed decides what the page shows (Add lights up): draw again as it changes.
        for f in &fields {
            cx.observe(f, |_, _, cx| cx.notify()).detach();
        }
        let keys: [FocusHandle; 3] = std::array::from_fn(|_| cx.focus_handle());
        // Clicking away (or the window going to the back) ends the listening, or the shortcuts
        // would stay let go of until someone came back.
        for (i, k) in keys.iter().enumerate() {
            cx.on_blur(k, window, move |_, _, cx| {
                use crate::pages::shortcuts::{PANEL_KEYBOARD, Slot, recording_slot, stop};
                let slot = if i == PANEL_KEYBOARD { recording_slot().filter(|s| matches!(s, Slot::Panel(_))) } else { Some(Slot::Everywhere(i as i64 + 1)) };
                if slot.is_some() {
                    stop(slot);
                }
                cx.notify();
            }).detach();
        }
        // Route real shortcuts into Try Bench while Settings is frontmost on Shortcuts and not recording.
        let bench_field = fields[4].clone();
        let me = cx.entity().downgrade();
        crate::hotkey::set_stage_router(Some(Box::new(move |action, cx| {
            let active_win = WINDOW.with(|w| *w.borrow());
            let Some(h) = active_win else { return false };
            let is_front = h.update(cx, |_, window, _| window.is_window_active()).unwrap_or(false);
            if !is_front {
                return false;
            }
            let on_shortcuts = me.read_with(cx, |v, _| v.page == Page::Shortcuts).unwrap_or(false);
            if !on_shortcuts || crate::pages::shortcuts::is_recording() {
                return false;
            }
            crate::pages::shortcuts::trigger_bench(action, Some(&bench_field), cx);
            let _ = me.update(cx, |_, cx| cx.notify());
            true
        })));
        // About starts playing again, its phrases at their first catch.
        crate::pages::about::reset();
        if page == Page::Apps {
            crate::appicon::warm_installed_async(None);
        }
        let reduce_motion = crate::live_slip::reduce_motion();
        OPEN_PAGE.with(|p| p.set(Some(page)));
        let focus = cx.focus_handle();
        let report = cx.new(|cx| crate::report_sheet::ReportSheet::new(focus.clone(), cx));
        if REPORT_ON_ITS_WAY.take() {
            report.update(cx, |r, cx| r.show(window, cx));
        }
        let mut view = SettingsView {
            page,
            values: Values::default(),
            anim: Rc::default(),
            shown: page,
            reduce_motion,
            start: Instant::now(),
            scroll: ScrollHandle::new(),
            rail_scroll: ScrollHandle::new(),
            last_max_scroll: Rc::new(Cell::new(-1.0)),
            focus,
            fields,
            report,
            keys,
            not_ours: false,
            tick_task: None,
            tick_interval_ms: 0,
            about_wake_task: None,
        };
        if page == Page::About {
            view.start_about_waker(cx);
        }
        view
    }

    /// Starts the coalesced waker bridge from `iris-meadow` to this `SettingsView` while on About.
    fn start_about_waker(&mut self, cx: &mut Context<Self>) {
        if self.about_wake_task.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::sync_channel::<()>(1);
        crate::pages::about::set_waker(Some(tx));
        let rx = std::sync::Arc::new(std::sync::Mutex::new(rx));
        self.about_wake_task = Some(cx.spawn(async move |this, cx| {
            loop {
                let rx_bg = rx.clone();
                let ok = cx
                    .background_executor()
                    .spawn(async move { rx_bg.lock().ok().and_then(|r| r.recv().ok()).is_some() })
                    .await;
                if !ok {
                    return;
                }
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        }));
    }

    fn stop_about_waker(&mut self) {
        crate::pages::about::set_waker(None);
        self.about_wake_task = None;
    }

    /// Arms a timer ONLY when the currently visible page has active periodic motion or progress;
    /// cancels the timer completely (0 wakeups) on quiet pages, static holds, or unfocused windows.
    fn sync_tick(&mut self, want_ms: Option<u64>, one_shot: bool, cx: &mut Context<Self>) {
        match want_ms {
            None => {
                self.tick_task = None;
                self.tick_interval_ms = 0;
            }
            Some(ms) => {
                let tag = if one_shot { ms | (1u64 << 63) } else { ms };
                if self.tick_task.is_some() && self.tick_interval_ms == tag {
                    return;
                }
                self.tick_interval_ms = tag;
                let dur = Duration::from_millis(ms.max(16));
                self.tick_task = Some(cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor().timer(dur).await;
                        if this.update(cx, |v, cx| {
                            if one_shot {
                                v.tick_task = None;
                                v.tick_interval_ms = 0;
                            }
                            cx.notify();
                        }).is_err() {
                            return;
                        }
                        if one_shot {
                            return;
                        }
                    }
                }));
            }
        }
    }
}

impl Drop for SettingsView {
    fn drop(&mut self) {
        OPEN_PAGE.with(|p| p.set(None));
        // Ensure global shortcuts are restored and stage router cleared if Settings closes,
        // and stop the About meadow painter thread / release its buffers.
        crate::pages::shortcuts::stop(None);
        crate::hotkey::set_stage_router(None);
        crate::pages::about::set_waker(None);
        crate::pages::about::shutdown();
    }
}

/// Pure clock rule for live gardens inside Settings (Model & Updates): freezes at `1000.0` under
/// Reduce Motion, sealed verification (`driven`), or idle Light Mode, and advances smoothly while
/// active download/update work is underway or when motion is enabled.
pub(crate) fn settings_garden_t(
    reduce_motion: bool,
    driven: bool,
    light: bool,
    active_work: bool,
    elapsed_secs: f64,
) -> f64 {
    if reduce_motion || driven || (light && !active_work) {
        1000.0
    } else {
        1000.001 + elapsed_secs.max(0.0)
    }
}

/// The values the page draws, from the settings saved on this Mac and the brain.
fn values(anim: &Anim, reduce_motion: bool, page: Page, garden_t: f64, cx: &App) -> Values {
    let brain = crate::brain::get(cx).map(|b| b.read(cx));
    use crate::pages::notes::{self, NOTES};
    crate::app::with_settings(|s| {
        let placement = match s.placement {
            crate::store::Placement::AboveField => 0,
            crate::store::Placement::BelowField => 1,
            crate::store::Placement::NearPointer => 2,
        };
        let tones = crate::tones::ToneList::from_settings(s);
        let modes: Vec<(String, String)> = tones.shown().into_iter().map(|m| (m.id, m.label)).collect();
        let starts_in = modes.iter().position(|m| m.0 == tones.default_id).unwrap_or(0);
        let answer_cache = match s.answer_cache {
            crate::store::AnswerCache::Off => 0,
            crate::store::AnswerCache::WhileOpen => 1,
            crate::store::AnswerCache::Recent => 2,
        };
        let notes = std::array::from_fn(|i| s.shows(settings::NOTE_NAMES[i]));
        let light_mode = s.light_mode_active();
        let landed = |i: usize| notes::landed(NOTES[i]);
        let quiet = reduce_motion || light_mode;
        let (i, t) = anim.demo.playing(Instant::now(), notes::LENGTH, NOTES.len(), if quiet { Some(&landed) } else { None });
        let demo_trig = s.quick_fix_shortcut.unwrap_or(s.open_shortcut);
        let demo_gesture = match demo_trig {
            crate::store::Trigger::Keys(_) => notes::DemoGesture::Keys,
            crate::store::Trigger::TapTwice(_) => notes::DemoGesture::TapTwice,
            crate::store::Trigger::Hold(_) => notes::DemoGesture::Hold,
        };
        let tone_rows = if matches!(page, Page::Tones | Page::Apps) { settings::tone_rows_from(&tones) } else { vec![] };
        let (recording, bench, update_check, update_progress, model) = MOMENT.with(|m| {
            let m = m.borrow();
            let phase = crate::updater::phase(cx);
            let update_progress = match &phase {
                crate::updater::Phase::Updating(since) => Some(crate::updater::progress(since.elapsed().as_secs_f64())),
                _ => None,
            };
            // Check for Updates, as the app's one check has it (or a known background verdict when idle).
            let update_check = m.update_check.or_else(|| {
                if matches!(phase, crate::updater::Phase::Idle)
                    && let Some(st) = crate::updater::Status::from_verdict(&crate::update_watch::verdict(cx))
                    && !matches!(st, crate::updater::Status::UpToDate)
                {
                    Some(crate::pages::updates::from_watch_status(st))
                } else {
                    Some(crate::pages::updates::from_phase(&phase))
                }
            });
            let dynamic_rec = crate::model_compare::recommended(crate::model_compare::mac_memory_gb());
            let model = brain.map(|b| crate::pages::model::Live {
                engine: b.engine.clone(),
                loading_for: b.loading_for(),
                chosen: s.model.clone().or_else(|| b.chosen.clone()).unwrap_or_else(|| b.recommended.clone().unwrap_or_else(|| dynamic_rec.into())),
                models: b.models.clone(),
                recommended: b.recommended.clone().unwrap_or_else(|| dynamic_rec.into()),
                crossing: m.crossing.clone(),
                garden_t,
                place: crate::live_place::shown(cx),
            });
            (m.recording.clone(), m.bench.clone(), update_check, update_progress, model)
        });
        let update_staged = crate::update_watch::verdict(cx)
            .target()
            .is_some_and(|t| crate::update_install::is_staged_for(t, cx));
        let flower_forced_visible = crate::update_watch::posture(cx).restore_hidden_flower;
        let open_at_login = page == Page::General && crate::login_item::enabled();
        Values {
            placement,
            modes,
            starts_in,
            show_changes: s.show_changes,
            undo_one: s.undo_one,
            panel_when_clean: s.show_panel_when_clean,
            answer_cache,
            notes,
            // Asking macOS whether Iris opens at login takes about 20 ms: only General shows it, and
            // About and Updates draw every frame while they move.
            open_at_login,
            login_problem: crate::login_item::problem(),
            hide_menu_bar_icon: s.hide_menu_bar_icon,
            flower_forced_visible,
            conflicts: crate::hotkey::conflicts(),
            listener_status: crate::hotkey::listener_status(),
            demo: Some((NOTES[i], t)),
            demo_keys: crate::keys::labelled_trigger_caps(demo_trig),
            demo_gesture,
            open_shortcut: s.open_shortcut,
            quick_fix: s.quick_fix_shortcut,
            panel_keys: crate::panel_keys::Keymap::of(&s.panel_keys, [Some(s.open_shortcut), s.quick_fix_shortcut]),
            recording,
            bench,
            tones: tone_rows,
            style_rules: s.style_rules.clone(),
            glossary: s.glossary.as_slice().into(),
            excluded: s.excluded_apps.iter().map(|a| (a.bundle_id.clone(), a.name.clone())).collect(),
            per_app: tones.per_app,
            model,
            idle_minutes: s.idle_minutes,
            load_at_launch: s.load_at_launch,
            light_mode,
            fields: None,
            update_check,
            update_progress,
            update_staged,
            auto_check_updates: s.auto_check_updates,
            install_phase: Some(crate::update_install::phase_on_page(cx)),
            last_install_error: crate::update_watch::last_install_error(cx),
            last_checked: crate::update_watch::last_answered(cx),
            has_pending_update: crate::update_watch::posture(cx).show_settings_dot,
            garden_t,
        }
    })
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let began = Instant::now();
        OPEN_PAGE.with(|p| p.set(Some(self.page)));
        crate::riso::let_go_of_last_frame(window);
        crate::pages::about::let_go(window);
        // A page turned to starts at rest: nothing on it replays. The rail beside it carries on.
        if self.shown != self.page {
            // A recorder on the page left stops listening (Swift's `onDisappear`), and any open
            // dropdown closes so it never lingers on the next page.
            crate::pages::shortcuts::stop(None);
            crate::menu_panel::close_now(window, cx);
            self.anim.borrow_mut().turn_page(settings::on_the_rail);
            crate::pages::about::reset();
            crate::pages::journal::reset();
            self.scroll = ScrollHandle::new();
            self.last_max_scroll.set(-1.0);
            // Unmounted fields stop blinking instead of waking Settings every 530 ms.
            for f in &self.fields {
                f.update(cx, |f, _| f.clear_focus_state());
            }
            if self.page == Page::Apps {
                crate::appicon::warm_installed_async(None);
            }
            if self.page == Page::About {
                self.start_about_waker(cx);
            } else {
                self.stop_about_waker();
            }
            self.shown = self.page;
        }
        // A recorder holds the keyboard for as long as it listens, and the page has it back afterwards. The
        // slip is gone by then, and its next key would reach nobody; a shortcut's card would take Return or
        // the space bar for a click on it, and start again.
        if crate::pages::shortcuts::recording_slot().is_none() && self.keys.iter().any(|k| k.is_focused(window)) {
            window.focus(&self.focus, cx);
            self.not_ours = true;
        }
        self.reduce_motion = crate::live_slip::reduce_motion();
        let light = crate::app::with_settings(|s| s.light_mode_active());
        let model_working = crate::brain::get(cx).is_some_and(|b| b.read(cx).engine.is_working());
        let updating = matches!(crate::updater::phase(cx), crate::updater::Phase::Updating(_))
            || crate::update_install::phase(cx).is_user_visible_progress();
        let active_garden = (self.page == Page::Model && model_working)
            || (self.page == Page::Updates && updating);
        let garden_t = settings_garden_t(
            self.reduce_motion,
            crate::driven::on(),
            light,
            active_garden,
            self.start.elapsed().as_secs_f64(),
        );
        self.values = values(&self.anim.borrow(), self.reduce_motion, self.page, garden_t, cx);
        let t_values = began.elapsed().as_secs_f64() * 1000.0;
        let [word, tone_name, tone_how, rule, bench] = &self.fields;
        let field = |e: &Entity<TextField>| Field::of(e, window, cx);
        self.values.fields = Some(Fields { keys: self.keys.clone(), bench: field(bench), word: field(word), tone_name: field(tone_name), tone_how: field(tone_how), rule: field(rule) });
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
        // Gate animation wakeups strictly to active, visible motion windows so static pauses,
        // scrolled-away demos, quiet pages, and unfocused windows draw at 0 Hz.
        let driven = crate::driven::on();
        let active_win = window.is_window_active() || crate::textbridge::under_test();
        let mut want_raf = false;
        let mut tick_ms: Option<u64> = None;
        let mut one_shot = false;
        match self.page {
            Page::General if !driven && !self.reduce_motion && !light && active_win => {
                // NoteDemo sits in Section 2 (~y = 240..780 pt); skip RAF when scrolled completely past it.
                let scroll_y = (-f32::from(self.scroll.offset().y)).max(0.0);
                let view_h = (viewport.1 - settings::TITLE_BAR).max(200.0);
                let demo_visible = scroll_y < 820.0 && scroll_y + view_h > 220.0;
                if demo_visible
                    && let Some((note, t)) = self.values.demo
                {
                    if crate::pages::notes::is_moving(note, t) {
                        want_raf = true;
                    } else {
                        tick_ms = Some(crate::pages::notes::next_motion_ms(note, t));
                        one_shot = true;
                    }
                }
            }
            // Nothing moves under the sheet. On it, only the line in the empty key blinks.
            Page::Shortcuts if self.values.changes_a_panel_key() => {
                if !self.reduce_motion && active_win && self.values.recording.as_ref().is_some_and(|r| r.blinks()) {
                    tick_ms = Some(crate::text_field::BLINK_MS);
                }
            }
            Page::Shortcuts if !driven && self.values.bench.flower_active() => {
                if !self.reduce_motion && !light {
                    want_raf = true;
                } else {
                    tick_ms = Some(200);
                }
            }
            Page::Model if !driven => {
                if model_working || (!self.reduce_motion && !light && active_win) {
                    tick_ms = Some(crate::garden::frame_interval(light).as_millis() as u64);
                }
            }
            Page::Updates => {
                if updating {
                    tick_ms = Some(crate::garden::frame_interval(light).as_millis() as u64);
                } else if !driven && !self.reduce_motion && !light && crate::pages::updates::is_animating(&crate::updater::phase(cx)) {
                    want_raf = true;
                } else if !driven && self.values.last_checked.is_some() {
                    // "Last checked 12 minutes ago" keeps up, beside another app's window too.
                    tick_ms = Some(60_000);
                }
            }
            Page::About if crate::pages::journal::is_moving() => {
                // A page of the journal turning, its flap folding, or IRIS's stickers slapping down.
                want_raf = true;
            }
            Page::About => {
                // 02 lying open: wake when its next letter is cut anew, and not before.
                if let Some(secs) = crate::pages::journal::wake_in() {
                    tick_ms = Some(((secs * 1000.0).ceil() as u64).max(16));
                    one_shot = true;
                }
            }
            _ => {}
        }
        if want_raf {
            window.request_animation_frame();
        }
        self.sync_tick(tick_ms, one_shot, cx);
        // After layout, refresh once if the scroll travel changed (first frame, page turn, or
        // resize) so the ink scrollbar reflects the new page height immediately.
        let scroll_ref = self.scroll.clone();
        let seen = self.last_max_scroll.clone();
        let sync_scroll = canvas(|_, _, _| (), move |_, _, window, _| {
            let now = f32::from(scroll_ref.max_offset().y).max(0.0);
            if (now - seen.get()).abs() > 1.0 {
                seen.set(now);
                window.refresh();
                window.request_animation_frame();
            }
        }).absolute().size_0();
        // `IRIS_TRACE`: the main thread's time for this frame, building to painting.
        let trace = crate::trace_enabled().then(|| canvas(|_, _, _| (), move |_, _, _, _| {
            eprintln!("settings frame cpu_ms={:.3} values={t_values:.2} built={t_build:.2}", began.elapsed().as_secs_f64() * 1000.0);
        }).absolute().size_0());
        let scroll_step = (viewport.1 - settings::TITLE_BAR).max(160.0);
        div().size_full().track_focus(&self.focus)
            .on_key_down(cx.listener(move |v, e: &KeyDownEvent, window, cx| {
                v.not_ours &= crate::hotkey::still_held(e);
                if v.not_ours {
                    cx.stop_propagation();
                    return;
                }
                let k = &e.keystroke;
                let cmd = if cfg!(target_os = "macos") { k.modifiers.platform } else { k.modifiers.control };
                if cmd && !k.modifiers.alt && !crate::pages::shortcuts::is_recording() {
                    match k.key.as_str() {
                        "q" => {
                            cx.quit();
                            cx.stop_propagation();
                            return;
                        }
                        "w" => {
                            window.remove_window();
                            cx.stop_propagation();
                            return;
                        }
                        _ => {}
                    }
                }
                // Try Bench's mini panel answers to its own key and Escape, also when it was opened by "Try" or
                // the shortcut and nothing is being typed in.
                let does = crate::hotkey::pressed(e).and_then(|k| v.values.panel_keys.find(k)).map(|(a, _)| a);
                let typing = v.fields.iter().any(|f| f.read(cx).focus_handle().is_focused(window))
                    || crate::pages::shortcuts::is_recording();
                if typing || crate::menu_panel::is_up(window) || crate::confirm::is_up(window) || v.report.read(cx).is_up() {
                    return;
                }
                if v.page == Page::Shortcuts && v.values.bench.panel_open {
                    use crate::panel_keys::Action;
                    if matches!(does, Some(Action::Replace | Action::Close)) {
                        if does == Some(Action::Replace) {
                            crate::pages::shortcuts::replace_bench(Some(&v.fields[4].clone()), cx);
                        } else {
                            crate::pages::shortcuts::dismiss_bench();
                        }
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                }
                if k.modifiers.platform
                    || k.modifiers.control
                    || k.modifiers.alt
                {
                    return;
                }
                // About's journal: ← → turn its pages, Esc closes it.
                if v.page == Page::About {
                    let instant = v.reduce_motion || crate::driven::on() || crate::app::with_settings(|s| s.light_mode_active());
                    if crate::pages::journal::key(k.key.as_str(), instant) {
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                }
                if crate::parts::scroll_key(k.key.as_str(), &v.scroll, scroll_step) {
                    cx.notify();
                }
            }))
            .child(page)
            .children(crate::windows_chrome(scale, window.is_maximized()))
            .child(self.report.clone())
            .child(crate::menu_panel::layer(window, cx))
            .child(crate::confirm::layer(window, cx))
            .child(sync_scroll)
            .child(interact::pointer_exit())
            .children(trace)
    }
}

/// True while Settings is asked for and not open yet.
pub fn on_its_way() -> bool {
    OPENING.with(crate::winopen::Slot::waiting)
}

/// Brings the open Settings window forward at `page`, or opens one using `make_bounds` if none is open.
pub fn open_or_focus(page: Page, make_bounds: impl FnOnce(&mut App) -> Bounds<Pixels>, cx: &mut App) {
    let reused = WINDOW.with(|w| *w.borrow()).is_some_and(|h| {
        h.update(cx, |v, window, cx| {
            v.page = page;
            window.activate_window();
            cx.notify();
        })
        .is_ok()
    });
    if reused {
        return;
    }
    // On its way: it opens at this page instead.
    if OPENING.with(crate::winopen::Slot::waiting) {
        PAGE_ON_ITS_WAY.with(|p| p.set(Some(page)));
        return;
    }
    let bounds = make_bounds(cx);
    open_bounds(bounds, page, cx);
}

/// Brings up the sheet a report is written on, over Settings, opened for it if need be.
pub fn report(cx: &mut App) {
    // Later: the button that asked is Settings' own.
    cx.defer(|cx| {
        let show = |v: &mut SettingsView, window: &mut Window, cx: &mut Context<SettingsView>| {
            crate::pages::shortcuts::stop(None);
            crate::menu_panel::close_now(window, cx);
            // A question still open would lie over the sheet.
            crate::confirm::dismiss(window);
            v.report.update(cx, |r, cx| r.show(window, cx));
        };
        let open = WINDOW.with(|w| *w.borrow());
        if open.is_some_and(|h| h.update(cx, |v, window, cx| {
            show(v, window, cx);
            window.activate_window();
        }).is_ok()) {
            if !crate::textbridge::under_test() {
                cx.activate(true);
            }
            return;
        }
        REPORT_ON_ITS_WAY.set(true);
        crate::open_settings(Page::General, cx);
    });
}

/// Opens Settings at `page`, its top left at `origin` (screen points) at the preferred size.
#[cfg(feature = "tooling")]
pub fn open(origin: Point<Pixels>, page: Page, cx: &mut App) {
    open_bounds(Bounds { origin, size: size(px(settings::WIDTH), px(settings::TITLE_BAR + settings::LIVE_H)) }, page, cx)
}

/// A chosen drive that came or went since it was last looked at, and how much room there is now.
fn look_at_the_drive(cx: &mut App) {
    crate::live_place::refresh(cx);
    crate::live_place::usual_room(cx);
}

/// Opens Settings at `page` inside `bounds` (screen points), resizable with minimum bounds.
pub fn open_bounds(bounds: Bounds<Pixels>, page: Page, cx: &mut App) {
    look_at_the_drive(cx);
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
    let build = move |window: &mut Window, cx: &mut App| {
        crate::color_managed(window);
        cx.new(|cx| {
            // Back to Settings: Open at login or Accessibility permission may have changed in
            // System Settings meanwhile. Leaving Settings closes any open dropdown slip.
            cx.observe_window_activation(window, |_, window, cx| {
                if window.is_window_active() {
                    look_at_the_drive(cx);
                    let me = cx.entity().downgrade();
                    crate::login_item::refresh_async(cx, move |cx| {
                        let _ = me.update(cx, |_, cx| cx.notify());
                    });
                    if !crate::hotkey::tap_listener_ready() && !crate::pages::shortcuts::is_recording() {
                        crate::hotkey::refresh();
                    } else {
                        crate::hotkey::recheck(false, cx);
                    }
                    cx.notify();
                } else {
                    if crate::pages::shortcuts::is_recording() {
                        crate::pages::shortcuts::stop(None);
                    }
                    crate::menu_panel::close_now(window, cx);
                    cx.notify();
                }
            }).detach();
            // The model's state, settings changes from other windows, and update checks all redraw Settings.
            let sig = crate::app::settings_signal(cx);
            cx.observe(&sig, |_, _, cx| cx.notify()).detach();
            if let Some(b) = crate::brain::get(cx) {
                cx.observe(&b, |_, _, cx| cx.notify()).detach();
            }
            let st = crate::updater::state(cx);
            cx.observe(&st, |_, _, cx| cx.notify()).detach();
            let watch = crate::update_watch::state(cx);
            cx.observe(&watch, |_, _, cx| cx.notify()).detach();
            let inst = crate::update_install::state(cx);
            cx.observe(&inst, |_, _, cx| cx.notify()).detach();
            SettingsView::new(page, window, cx)
        })
    };
    PAGE_ON_ITS_WAY.with(|p| p.set(None));
    crate::winopen::open(cx, Some(&OPENING), options, build, |h, cx| {
        WINDOW.with(|w| *w.borrow_mut() = Some(h));
        // Iris comes forward with the window, now that it's there (as `open_settings` asked).
        if !crate::textbridge::under_test() {
            cx.activate(true);
        }
        if let Some(page) = PAGE_ON_ITS_WAY.with(Cell::take) {
            let _ = h.update(cx, |v, _, cx| {
                v.page = page;
                cx.notify();
            });
        }
    });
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
    cx.update_window(h.into(), |_, window, cx| crate::text_field::type_into(window, text, cx)).unwrap_or(false)
}

/// Refreshes the open Settings window (called by Try Bench's local modifier/gesture monitor).
pub fn notify(cx: &mut App) {
    let Some(h) = WINDOW.with(|w| *w.borrow()) else { return };
    let _ = h.update(cx, |_, _, cx| cx.notify());
}

/// Drives Try Bench from the control socket / verify harness (`bench open|quick|replace|reset|tap-twice|hold|listen-open|listen-quick|error`).
pub fn bench_command(arg: &str, cx: &mut App) -> bool {
    let Some(h) = WINDOW.with(|w| *w.borrow()) else { return false };
    h.update(cx, |v, window, cx| {
        use crate::pages::shortcuts::Slot;
        let bench_field = v.fields[4].clone();
        match arg {
            "open" => crate::pages::shortcuts::trigger_bench(crate::hotkey::Action::Open, Some(&bench_field), cx),
            "quick" => crate::pages::shortcuts::trigger_bench(crate::hotkey::Action::QuickFix, Some(&bench_field), cx),
            "replace" => crate::pages::shortcuts::replace_bench(Some(&bench_field), cx),
            "reset" => crate::pages::shortcuts::reset_bench(Some(&bench_field), cx),
            "listen-open" => crate::pages::shortcuts::start(Slot::Everywhere(1), &v.keys[0], window, cx),
            "listen-quick" => crate::pages::shortcuts::start(Slot::Everywhere(2), &v.keys[1], window, cx),
            "stop-listen" => crate::pages::shortcuts::stop(None),
            "tap-twice" => {
                crate::pages::shortcuts::save_trigger(1, Some(crate::store::Trigger::TapTwice(crate::keys::easy_tap_twice())));
                crate::pages::shortcuts::stop(None);
            }
            "hold" => {
                crate::pages::shortcuts::save_trigger(1, Some(crate::store::Trigger::Hold(crate::keys::easy_tap_twice())));
                crate::pages::shortcuts::stop(None);
            }
            "restore" => {
                let d = crate::store::Settings::default();
                crate::app::change(|s| {
                    s.open_shortcut = d.open_shortcut;
                    s.quick_fix_shortcut = d.quick_fix_shortcut;
                });
                crate::pages::shortcuts::stop(None);
                crate::pages::shortcuts::reset_bench(Some(&bench_field), cx);
                crate::hotkey::refresh();
            }
            _ => return false,
        }
        cx.notify();
        true
    }).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::settings_garden_t;

    #[test]
    fn settings_garden_clock_advances_while_updating_even_in_light_mode() {
        assert_eq!(settings_garden_t(true, false, false, true, 2.5), 1000.0);
        assert_eq!(settings_garden_t(false, true, false, true, 2.5), 1000.0);
        assert_eq!(settings_garden_t(false, false, true, false, 2.5), 1000.0);
        assert!((settings_garden_t(false, false, true, true, 2.5) - 1002.501).abs() < 1e-6);
        assert!((settings_garden_t(false, false, false, false, 1.25) - 1001.251).abs() < 1e-6);
    }
}

/// Settings' own window in GPUI's test app, with a pointer to move down its rail (needs the
/// `tooling` feature's test support).
#[cfg(all(test, feature = "tooling"))]
mod rail_tests {
    use super::SettingsView;
    use crate::interact::Anim;
    use crate::live_slip::REDUCE_MOTION_IN_TEST;
    use crate::settings::{MIN_HEIGHT, MIN_WIDTH, PAGES, Page, RAIL, TITLE_BAR, row_id};
    use gpui::{Modifiers, MouseButton, MouseExitEvent, Pixels, Point, TestAppContext, VisualTestContext, point, px, size};
    use std::cell::RefCell;
    use std::rc::Rc;

    const NONE: Modifiers = Modifiers { control: false, alt: false, shift: false, platform: false, function: false };
    const WASH: &str = "rail-wash";

    /// The window open on `page`, free to move whatever this computer is set to.
    fn window(page: Page, cx: &mut TestAppContext) -> (Rc<RefCell<Anim>>, &mut VisualTestContext) {
        REDUCE_MOTION_IN_TEST.set(Some(false));
        go_easy(false);
        let (view, cx) = cx.add_window_view(|window, cx| SettingsView::new(page, window, cx));
        (view.read_with(cx, |v, _| v.anim.clone()), cx)
    }

    fn go_easy(on: bool) {
        crate::app::set_for_tests(|s| s.light_mode = Some(on));
    }

    fn middle(anim: &Rc<RefCell<Anim>>, p: Page) -> Point<Pixels> {
        anim.borrow().bounds[&row_id(p)].center()
    }

    /// From the first row's top to the last one's foot, there's always one row pointed at and never
    /// two, or the wash would set off for home between them.
    #[gpui::test]
    fn down_the_rail_theres_always_a_row_pointed_at(cx: &mut TestAppContext) {
        let (anim, cx) = window(Page::Words, cx);
        let row = |p: Page| anim.borrow().bounds[&row_id(p)];
        let (top, foot) = (row(Page::General).top(), row(Page::About).bottom());
        let mut seen = vec![];
        let mut y = top;
        while y < foot {
            cx.simulate_mouse_move(point(px(RAIL / 2.0), y), None, NONE);
            let on: Vec<Page> = PAGES.into_iter().filter(|p| anim.borrow().is_on(&row_id(*p))).collect();
            assert_eq!(on.len(), 1, "{on:?} at {y:?}");
            if seen.last() != Some(&on[0]) {
                seen.push(on[0]);
            }
            y += px(0.5);
        }
        assert_eq!(seen, PAGES);
        // Off to the side, none is.
        cx.simulate_mouse_move(point(px(RAIL + 20.0), foot), None, NONE);
        assert!(PAGES.into_iter().all(|p| !anim.borrow().is_on(&row_id(p))));
    }

    /// The wash sets off from the current page's row for the one pointed at, and for home again when
    /// the pointer's gone. The page turned under it stays with it.
    #[gpui::test]
    fn the_wash_goes_to_the_row_pointed_at_and_home(cx: &mut TestAppContext) {
        let (anim, cx) = window(Page::Privacy, cx);
        let first = anim.borrow().bounds[&row_id(Page::General)].top();
        let place = |p: Page| f32::from(anim.borrow().bounds[&row_id(p)].top() - first);
        let (home, away) = (place(Page::Privacy), place(Page::Shortcuts));
        assert!(cx.debug_bounds(WASH).is_none(), "in, with nothing pointed at");
        cx.simulate_mouse_move(middle(&anim, Page::Shortcuts), None, NONE);
        assert_eq!(anim.borrow().journey(WASH), Some((home, away)));
        assert!(anim.borrow().is_playing(&row_id(Page::Shortcuts)));
        // However far it has got, it's somewhere between the two (or a touch past, where it lands).
        let y = f32::from(cx.debug_bounds(WASH).expect("out").top() - first);
        assert!((away - 10.0..=home).contains(&y), "at {y}, between {home} and {away}");
        // Clicked: the page turns, and the row's still pointed at, its icon still playing.
        cx.simulate_click(middle(&anim, Page::Shortcuts), NONE);
        assert!(anim.borrow().is_on(&row_id(Page::Shortcuts)) && anim.borrow().is_playing(&row_id(Page::Shortcuts)));
        cx.simulate_mouse_move(middle(&anim, Page::Tones), None, NONE);
        cx.simulate_mouse_move(point(px(RAIL + 20.0), px(0.0)), None, NONE);
        assert_eq!(anim.borrow().journey(WASH).map(|(_, to)| to), Some(away), "home is the page turned to");
    }

    /// With Go easy on, or Reduce Motion (turned on with the window open, too), a row pointed at lights
    /// up where it is.
    #[gpui::test]
    fn nothing_stirs_when_its_to_keep_still(cx: &mut TestAppContext) {
        let (anim, cx) = window(Page::Words, cx);
        let id = row_id(Page::Privacy);
        let quiets: [(&str, fn(bool)); 2] = [("Go easy", go_easy), ("Reduce Motion", |on| REDUCE_MOTION_IN_TEST.set(Some(on)))];
        for (which, set) in quiets {
            for quiet in [true, false] {
                set(quiet);
                cx.simulate_mouse_move(middle(&anim, Page::Privacy), None, NONE);
                assert!(anim.borrow().is_on(&id));
                assert_eq!(anim.borrow().is_playing(&id), !quiet, "{which} {quiet}");
                assert_eq!(cx.debug_bounds(WASH).is_some(), !quiet, "{which} {quiet}");
                cx.simulate_mouse_move(point(px(RAIL + 20.0), px(0.0)), None, NONE);
            }
        }
    }

    /// However short the window's made, the whole rail is in it, Report a bug too.
    #[gpui::test]
    fn the_whole_rail_is_always_in_sight(cx: &mut TestAppContext) {
        let (anim, cx) = window(Page::Words, cx);
        for h in (MIN_HEIGHT as u32..=700).rev().step_by(2) {
            cx.simulate_resize(size(px(MIN_WIDTH), px(h as f32)));
            let foot = anim.borrow().bounds["report-bug"].bottom();
            assert!(foot <= px(h as f32 - 8.0), "its foot is at {foot:?} of {h}");
            assert!(anim.borrow().bounds[&row_id(Page::General)].top() >= px(TITLE_BAR + 8.0));
        }
    }

    /// Straight from a row out of the window: it isn't pointed at, and is again when the pointer's
    /// back. Nor if the last thing they did there was press a key.
    #[gpui::test]
    fn a_row_left_by_the_windows_edge_is_left(cx: &mut TestAppContext) {
        let (anim, cx) = window(Page::Words, cx);
        let (id, at) = (row_id(Page::Privacy), middle(&anim, Page::Privacy));
        let on = || anim.borrow().is_on(&id);
        for key in [None, Some("down")] {
            cx.simulate_mouse_move(at, None, NONE);
            assert!(on(), "there, {key:?}");
            if let Some(key) = key {
                cx.simulate_keystrokes(key);
            }
            cx.simulate_event(MouseExitEvent { position: point(px(-9.0), at.y), pressed_button: None, modifiers: NONE });
            assert!(!on(), "gone, {key:?}");
        }
    }

    /// Nothing moves from the keyboard: a key that scrolls the page leaves the row pointed at.
    #[gpui::test]
    fn a_key_isnt_the_pointer_leaving(cx: &mut TestAppContext) {
        let (anim, cx) = window(Page::Words, cx);
        cx.simulate_mouse_move(middle(&anim, Page::Privacy), None, NONE);
        cx.simulate_keystrokes("down down");
        assert!(anim.borrow().is_on(&row_id(Page::Privacy)));
    }

    /// A hand that moves as it clicks hasn't left the row, or its icon would play again. One that
    /// takes the button off the row has, before it lets go.
    #[gpui::test]
    fn an_unsteady_click_is_one_visit(cx: &mut TestAppContext) {
        let (anim, cx) = window(Page::Words, cx);
        let (id, at) = (row_id(Page::Privacy), middle(&anim, Page::Privacy));
        let (near, away) = (at + point(px(3.0), px(1.0)), at + point(px(RAIL), px(0.0)));
        let left = MouseButton::Left;
        let on = || anim.borrow().is_on(&id);
        cx.simulate_mouse_move(at, None, NONE);
        cx.simulate_mouse_down(at, left, NONE);
        cx.simulate_mouse_move(near, left, NONE);
        assert!(on(), "held");
        cx.simulate_mouse_up(near, left, NONE);
        assert!(on(), "let go");
        cx.simulate_mouse_down(near, left, NONE);
        cx.simulate_mouse_move(at, left, NONE);
        cx.simulate_mouse_move(away, left, NONE);
        assert!(!on(), "dragged off it");
        cx.simulate_mouse_up(away, left, NONE);
        assert!(!on(), "let go off it");
    }
}
