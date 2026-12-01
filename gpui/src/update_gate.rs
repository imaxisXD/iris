//! The non-hijacking Hard Update gate (`GateView`): a hand-inked paper slip that opens only when
//! the user actively calls Iris (never ambushing them mid-typing or mid-meeting), never steals
//! application activation on macOS, closes cleanly on Escape or a second shortcut press, and
//! always keeps Settings, Manual Download, and Quit Iris reachable.
//!
//! For Quick Fix (whose default double-tap Control trigger can fire by accident), shows a brief
//! warning paper note by the text instead of opening a larger sheet.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use gpui::*;

use crate::controls::{self as c, Button};
use crate::icons::Icon;
use crate::interact::{self, Act, Anim};
use crate::parts::*;
use crate::pen;
use crate::riso::{col, hue, ink, over};
use crate::settings_kit::{column, grow, row};
use crate::toast::{self, Message, paper_shadow};
use crate::update_feed;
use crate::update_install::{self, InstallPhase};
use crate::update_policy::{self, BypassReason, GatePolicy, SemVer, Verdict};

pub const WIDTH: f32 = 468.0;
const PAD: f32 = 22.0;

thread_local! {
    static OPEN: RefCell<Option<WindowHandle<GateView>>> = const { RefCell::new(None) };
}

/// Pure view model for the Hard Update paper slip (shared between live window and `--snap` scenes).
#[derive(Clone, Debug)]
pub struct GateModel {
    pub installed: String,
    pub target: Option<SemVer>,
    pub is_unsafe: bool,
    pub recalled: bool,
    pub why: String,
    pub notes: Vec<String>,
    pub allow_bypass: bool,
    pub bypass_reason: Option<BypassReason>,
    pub can_replace: bool,
    pub app_translocated: bool,
    pub staged: bool,
    pub install_phase: InstallPhase,
    pub last_install_error: Option<String>,
}

impl GateModel {
    pub fn from_live(cx: &App) -> Option<Self> {
        let verdict = crate::update_watch::verdict(cx);
        let posture = crate::update_watch::posture(cx);
        let GatePolicy::Block { allow_bypass, bypass_reason } = posture.gate else {
            return None;
        };
        let target = verdict.target().cloned();
        let staged = target.as_ref().is_some_and(|t| update_install::is_staged_for(t, cx));
        Some(Self {
            installed: crate::updater::version(),
            target,
            is_unsafe: verdict.is_unsafe(),
            recalled: matches!(verdict, Verdict::Recalled { .. }),
            why: verdict.why().unwrap_or(update_policy::DEFAULT_REQUIRED_WHY).to_string(),
            notes: verdict.notes().iter().take(2).cloned().collect(),
            allow_bypass,
            bypass_reason,
            can_replace: update_install::can_self_update(),
            app_translocated: update_install::is_app_translocated(),
            staged,
            install_phase: update_install::phase(cx),
            last_install_error: crate::update_watch::last_install_error(cx),
        })
    }

    /// Sample models for headless `--snap --scene update-gate-<state>` visual inspection.
    pub fn sample(kind: &str) -> Option<Self> {
        let target = SemVer::parse("0.9.0")?;
        let base = Self {
            installed: "0.8.0".into(),
            target: Some(target.clone()),
            is_unsafe: false,
            recalled: false,
            why: "This version can paste the wrong text in some chat apps. Updating takes about a minute, and your settings stay.".into(),
            notes: vec!["Fixes Replace pasting the wrong line in Slack.".into()],
            allow_bypass: false,
            bypass_reason: None,
            can_replace: true,
            app_translocated: false,
            staged: true,
            install_phase: InstallPhase::Staged { target: "0.9.0".into(), artifact: std::path::PathBuf::new() },
            last_install_error: None,
        };
        Some(match kind {
            "required" => base,
            "unsafe" => Self {
                is_unsafe: true,
                why: "This copy of Iris has a serious text-handling issue and needs an update before checking text.".into(),
                staged: false,
                install_phase: InstallPhase::Idle,
                ..base
            },
            "offline" => Self {
                allow_bypass: true,
                bypass_reason: Some(BypassReason::Offline),
                staged: false,
                install_phase: InstallPhase::Idle,
                ..base
            },
            "downloading" => Self {
                staged: false,
                install_phase: InstallPhase::Downloading {
                    target: "0.9.0".into(),
                    downloaded: 26_400_000,
                    total: Some(48_200_000),
                    staged_only: false,
                },
                ..base
            },
            "recalled" => Self {
                target: None,
                recalled: true,
                allow_bypass: true,
                bypass_reason: Some(BypassReason::RecalledNoFixYet),
                why: "This copy of Iris has a known issue. A fix is on the way.".into(),
                notes: vec![],
                staged: false,
                install_phase: InstallPhase::Idle,
                ..base
            },
            _ => return None,
        })
    }

    fn headline(&self) -> &'static str {
        if self.is_unsafe || self.recalled {
            "update needed"
        } else {
            "time to update"
        }
    }

    fn recovery_note(&self) -> Option<String> {
        if let InstallPhase::Failed { message, .. } = &self.install_phase {
            return Some(message.clone());
        }
        if self.app_translocated {
            return Some("Move Iris into Applications so it can update itself, or download the new copy.".into());
        }
        if !self.can_replace && self.target.is_some() {
            return Some(crate::words::w("Iris can't replace itself in this folder. Download the new copy and replace it.").into());
        }
        if self.bypass_reason == Some(BypassReason::RepeatedInstallFailure)
            && let Some(err) = &self.last_install_error
        {
            return Some(err.clone());
        }
        if self.bypass_reason == Some(BypassReason::Offline) {
            return Some("You're offline right now. Connect to update, or keep using this copy for now.".into());
        }
        None
    }
}

/// Actions wired into `gate_card` when live (none in headless snapshots).
pub struct GateActs {
    pub primary: Act,
    pub cancel: Act,
    pub bypass: Act,
    pub manual_download: Act,
    pub check_again: Act,
    pub quit: Act,
    pub dismiss: Act,
}

/// Pure riso paper slip rendering of the Hard Update gate (shared by live window & snapshots).
pub fn gate_card(m: &GateModel, acts: Option<&GateActs>, scale: f32) -> Div {
    let inner = WIDTH - 44.0;
    let headline_ink = if m.is_unsafe || m.recalled { hue::RED_TEXT } else { hue::I12 };
    let version_str = match &m.target {
        Some(t) => format!("{}  →  {t}", m.installed),
        None => format!("Iris {}", m.installed),
    };

    // Header: warning mark (red brush ring "?" for unsafe/recalled; Updates riso sprout for required)
    // + Caveat Brush title + subtle mono version range at top right.
    let mark = if m.is_unsafe || m.recalled {
        let q = brush(20.0);
        let qh = line_box(20.0, BRUSH_LINE);
        let qw = brush_w("?", 20.0);
        sized(26.0, 26.0)
            .child(at(t("?", q, hue::RED_TEXT), (26.0 - qw) / 2.0, (26.0 - qh) / 2.0))
            .child(at(toast::brush_ring(ink::RED, 19, 26.0, 26.0, 1.0, scale), 0.0, 0.0))
    } else {
        sized(26.0, 26.0).child(printed(26.0, 26.0, &Icon::Updates.image_at(26.0, scale)))
    };

    let lead_text = m.headline();
    let lw = toast::shaped_brush_w(lead_text, 25.0);
    let lh = line_box(25.0, BRUSH_LINE);
    let mut title_box = sized(lw, lh);
    if !m.is_unsafe && !m.recalled {
        let (marker, pad) = marker_swipe(lw + 6.0, 6.0, 11, -1.0, scale);
        title_box = title_box.child(at(marker, -3.0, lh - 9.0 - pad));
    }
    title_box = title_box.child(at(t(lead_text, brush(25.0), headline_ink), 0.0, 0.0));

    let head = row()
        .w(z(inner))
        .gap(z(10.0))
        .items_center()
        .child(mark)
        .child(title_box)
        .child(grow())
        .child(t(version_str, caption(), hue::I10));

    let mut content = column()
        .w(z(WIDTH))
        .pt(z(20.0))
        .px(z(22.0))
        .pb(z(16.0))
        .gap(z(10.0))
        .child(head.id("update-gate-title").role(Role::Heading).aria_label(lead_text))
        .child(styled(body(), hue::I11).w(z(inner)).whitespace_normal().child(m.why.clone()));

    if !m.notes.is_empty() && !m.install_phase.is_user_visible_progress() {
        let base = 11.0 + (line_box(11.0, MONO_LINE) - 11.0 * MONO_LINE) / 2.0;
        let mut list = column().w(z(inner)).gap(z(6.0)).pt(z(2.0));
        for note in m.notes.iter().take(2) {
            list = list.child(
                row()
                    .gap(z(8.0))
                    .items_start()
                    .child(sized(12.0, 9.0).mt(z(base - 9.0)).child(drawn(12.0, 9.0, pen::hand_tick(12.0, 9.0), Some(1.8), col(ink::PINK_TEXT))))
                    .child(styled(caption(), hue::I10).w(z(inner - 20.0)).whitespace_normal().child(note.clone())),
            );
        }
        content = content.child(list);
    }

    if let Some(note) = m.recovery_note() {
        let note_ink = if matches!(m.install_phase, InstallPhase::Failed { .. }) || m.bypass_reason == Some(BypassReason::RepeatedInstallFailure) {
            hue::RED_TEXT
        } else {
            hue::WARN_TEXT
        };
        content = content.child(styled(caption(), note_ink).w(z(inner)).whitespace_normal().child(note));
    }

    if m.install_phase.is_user_visible_progress() {
        let frac = m.install_phase.progress_fraction().unwrap_or(0.05);
        let mut prog = column().w(z(inner)).gap(z(4.0)).pt(z(4.0)).child(crate::slip::progress_track(frac, inner, scale));
        if let Some(cap) = m.install_phase.progress_caption() {
            prog = prog.child(t(cap, caption(), hue::I10));
        }
        content = content.child(prog);
    }

    // Action row: Quit Iris (quiet ghost, always reachable) + optional Use anyway (when bypassable)
    // on the left, primary verb-first action (Update & reopen / Install & reopen / Download / Cancel) on the right.
    let noop = || interact::act(|_, _| {});
    let quit_act = acts.map_or_else(noop, |a| a.quit.clone());
    let (quit_btn, _) = c::button(&Button::ghost("Quit Iris").compact().id("gate-quit"), scale, quit_act);

    let mut left_actions = row().gap(z(8.0)).items_center().child(quit_btn);
    if m.allow_bypass && !m.install_phase.is_user_visible_progress() {
        let bypass_act = acts.map_or_else(noop, |a| a.bypass.clone());
        let (bypass_btn, _) = c::button(&Button::secondary("Use anyway").compact().id("gate-bypass"), scale, bypass_act);
        left_actions = left_actions.child(bypass_btn);
    }

    let right_btn = if m.install_phase.is_user_visible_progress() {
        let cancel_act = acts.map_or_else(noop, |a| a.cancel.clone());
        let (b, _) = c::button(&Button::secondary("Cancel").compact().id("gate-cancel"), scale, cancel_act);
        b
    } else if m.target.is_some() && m.can_replace && !m.app_translocated {
        let label = if m.staged { "Install & reopen" } else { "Update & reopen" };
        let act = acts.map_or_else(noop, |a| a.primary.clone());
        let (b, _) = c::button(&Button::primary(label).compact().key_chip(crate::keys::key("↩")).id("gate-update"), scale, act);
        b
    } else if m.target.is_some() {
        let act = acts.map_or_else(noop, |a| a.manual_download.clone());
        let (b, _) = c::button(&Button::primary("Download").compact().id("gate-download"), scale, act);
        b
    } else {
        let act = acts.map_or_else(noop, |a| a.check_again.clone());
        let (b, _) = c::button(&Button::secondary("Check again").compact().id("gate-check-again"), scale, act);
        b
    };

    let actions = row()
        .w(z(WIDTH))
        .px(z(16.0))
        .py(z(12.0))
        .gap(z(10.0))
        .items_center()
        .child(left_actions)
        .child(grow())
        .child(right_btn);

    let sheet = column()
        .w(z(WIDTH))
        .bg(col(ink::PAPER))
        .child(content)
        .child(pen_rule(763, WIDTH, over(hue::I12, 0.3, ink::PAPER), 1.0))
        .child(actions);

    let edge = canvas(|_, _, _| (), move |b, _, window, _| {
        let (w, h) = (f32::from(b.size.width) / zoom(), f32::from(b.size.height) / zoom());
        if let Some(p) = pen::hand_rect(67, 0.45, 2.0, false, 0.0, 0.0, w, h).gpui(b.origin, Some(1.1), zoom()) {
            window.paint_path(p, over(hue::I12, 0.6, ink::PAPER));
        }
    })
    .absolute()
    .top_0()
    .left_0()
    .size_full();

    let grain = canvas(|_, _, _| (), move |b, _, window, _| {
        let (w, h) = (f32::from(b.size.width) / zoom(), f32::from(b.size.height) / zoom());
        let img = crate::riso::grain(w.max(1.0), h.max(1.0), scale, 0.22);
        let _ = window.paint_image(b, b, Default::default(), img, 0, false);
    })
    .absolute()
    .top_0()
    .left_0()
    .size_full();

    let shadow_back = canvas(|_, _, _| (), move |b, _, window, _| {
        let _ = (b, window);
    })
    .absolute()
    .size_0();

    let _ = shadow_back;
    let card = div()
        .relative()
        .w(z(WIDTH))
        .shadow(vec![
            BoxShadow {
                color: black().opacity(0.22),
                offset: point(px(0.0), z(10.0)),
                blur_radius: z(12.0),
                spread_radius: px(0.0),
                inset: false,
            },
            BoxShadow {
                color: black().opacity(0.10),
                offset: point(px(0.0), z(1.0)),
                blur_radius: z(0.8),
                spread_radius: px(0.0),
                inset: false,
            },
        ])
        .child(sheet)
        .child(grain)
        .child(edge);

    // Keep `paper_shadow` imported & available for future card variants.
    let _ = paper_shadow;
    card
}

// MARK: - Live gate window

pub struct GateView {
    focus: FocusHandle,
    anim: Rc<RefCell<Anim>>,
    born: Instant,
    on_bypass: Option<Rc<dyn Fn(&mut App)>>,
    _watch_policy: Subscription,
    _watch_install: Subscription,
}

impl Drop for GateView {
    fn drop(&mut self) {
        OPEN.with(|o| *o.borrow_mut() = None);
    }
}

impl GateView {
    fn trigger_primary(&self, cx: &mut App) {
        let Some(m) = GateModel::from_live(cx) else { return };
        if m.install_phase.is_user_visible_progress() {
            return;
        }
        if let Some(target) = m.target {
            let manual = update_policy::release_page_url(&target);
            if m.can_replace && !m.app_translocated {
                let local_base = update_feed::local_asset_base();
                if let Some(url) = update_policy::download_url(&target, update_policy::current_platform(), local_base.as_deref()) {
                    update_install::install(target, url, manual, cx);
                    return;
                }
            }
            c::open_url(&manual);
        } else {
            crate::update_watch::check_background(5, true, false, cx);
        }
    }
}

impl Render for GateView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::riso::let_go_of_last_frame(window);
        let Some(model) = GateModel::from_live(cx) else {
            // Verdict cleared (e.g. retracted flip or user toggled auto-check off): close cleanly.
            cx.spawn_in(window, async move |_, cx| {
                let _ = cx.update(|window, _| window.remove_window());
            })
            .detach();
            return div().size_0().into_any_element();
        };

        let reduce = crate::live_slip::reduce_motion();
        let slow = crate::parts::slow();
        let since = self.born.elapsed().as_secs_f32() / slow;
        let alpha = crate::parts::ds_curve(since / 0.16);
        let rise = if reduce { 0.0 } else { 10.0 * (1.0 - alpha) };
        if since < 0.22 {
            window.request_animation_frame();
        }

        let entity = cx.entity();
        let on_bypass = self.on_bypass.clone();
        let manual_url = model.target.as_ref().map(update_policy::release_page_url).unwrap_or_else(|| crate::updater::RELEASES.into());
        let acts = GateActs {
            primary: interact::act({
                let e = entity.clone();
                move |_, cx| e.update(cx, |v, cx| v.trigger_primary(cx))
            }),
            cancel: interact::act(|_, cx| update_install::cancel(cx)),
            bypass: interact::act(move |window, cx| {
                window.remove_window();
                if let Some(f) = &on_bypass {
                    f(cx);
                }
            }),
            manual_download: interact::act(move |_, _| c::open_url(&manual_url)),
            check_again: interact::act(|_, cx| crate::update_watch::check_background(5, true, false, cx)),
            quit: interact::act(|_, cx| cx.quit()),
            dismiss: interact::act(|window, _| window.remove_window()),
        };

        let scale = window.scale_factor();
        let anim = self.anim.clone();
        let card = interact::build(&anim, reduce, window, cx, || gate_card(&model, Some(&acts), scale));

        let fit = canvas(|_, _, _| (), move |b, _, window, _| {
            let want = size(b.size.width, b.size.height);
            if (window.bounds().size.height - want.height).abs() > px(0.5)
                || (window.bounds().size.width - want.width).abs() > px(0.5)
            {
                window.resize(want);
            }
        })
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        let _ = &acts.dismiss;
        div()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|v, e: &KeyDownEvent, window, cx| {
                let k = &e.keystroke;
                let cmd = if crate::keys::is_mac() { k.modifiers.platform } else { k.modifiers.control };
                match k.key.as_str() {
                    "escape" => {
                        window.remove_window();
                        cx.stop_propagation();
                    }
                    "enter" | "return" => {
                        v.trigger_primary(cx);
                        cx.stop_propagation();
                    }
                    "q" if cmd => {
                        cx.quit();
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .opacity(alpha)
            .child(div().relative().top(px(rise)).p(px(PAD)).child(card).child(fit))
            .into_any_element()
    }
}

pub fn is_open() -> bool {
    OPEN.with(|o| o.borrow().is_some())
}

pub fn close(cx: &mut App) -> bool {
    OPEN.with(|o| o.borrow_mut().take())
        .is_some_and(|h| h.update(cx, |_, window, _| window.remove_window()).is_ok())
}

/// Opens the non-activating Hard Update paper slip gate (idempotent: never closes an already-open
/// gate, so rapid double-presses racing a pre-gate re-check never flicker it closed).
pub fn open(on_bypass: Option<Rc<dyn Fn(&mut App)>>, cx: &mut App) {
    if is_open() {
        return;
    }
    show(on_bypass, cx);
}

/// Shows (or toggles closed) the non-activating Hard Update paper slip gate.
pub fn show(on_bypass: Option<Rc<dyn Fn(&mut App)>>, cx: &mut App) {
    if close(cx) {
        return;
    }
    if GateModel::from_live(cx).is_none() {
        return;
    }
    let ww = WIDTH + 2.0 * PAD;
    let wh = 260.0 + 2.0 * PAD;
    let (x, y) = match crate::test_display() {
        Some((dx, dy)) if crate::textbridge::under_test() => (dx + (1920.0 - ww as f64) / 2.0, dy + 280.0),
        _ => {
            let work = crate::primary_work_area(cx);
            let (fx, fy, _, _) = crate::fit_window_bounds(work, ww, wh, ww, wh, 0.36);
            (fx as f64, fy as f64)
        }
    };

    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds { origin: point(px(x as f32), px(y as f32)), size: size(px(ww), px(wh)) })),
        titlebar: None,
        focus: crate::takes_keys(),
        show: true,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        inactive_frame_interval: None,
        ..Default::default()
    };

    let opened = cx.open_window(options, move |window, cx| {
        crate::no_system_shadow(window);
        let view = cx.new(|cx| {
            let watch_st = crate::update_watch::state(cx);
            let install_st = update_install::state(cx);
            GateView {
                focus: cx.focus_handle(),
                anim: Rc::default(),
                born: Instant::now(),
                on_bypass,
                _watch_policy: cx.observe(&watch_st, |_, _, cx| cx.notify()),
                _watch_install: cx.observe(&install_st, |_, _, cx| cx.notify()),
            }
        });
        if crate::takes_keys() {
            let f = view.read(cx).focus.clone();
            window.focus(&f, cx);
            #[cfg(windows)]
            window.on_next_frame(|window, _| crate::take_keyboard(window));
        }
        view
    });

    if let Ok(h) = opened {
        crate::live::news("update gate open");
        OPEN.with(|o| *o.borrow_mut() = Some(h));
    }
}

/// Concise non-hijacking warning paper note for Quick Fix when a Hard update is active
/// (so accidental double-tap Control never pops a gate sheet).
pub fn show_quick_fix_notice(cx: &mut App) {
    let v = crate::update_watch::verdict(cx);
    let msg = match v {
        Verdict::Required { target, .. } | Verdict::Unsafe { target, .. } => {
            Message::problem("update needed", &format!("Iris {target} fixes an issue. Open Iris to update."))
        }
        Verdict::Recalled { .. } => {
            Message::problem("update needed", "This copy of Iris has a known issue. A fix is on the way.")
        }
        _ => return,
    };
    crate::notes_live::show(msg, None, None, cx);
}
