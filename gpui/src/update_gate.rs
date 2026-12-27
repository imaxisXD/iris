//! The non-hijacking Hard Update gate (`GateView`): a hand-inked paper slip that opens only when
//! the user actively calls Iris (never ambushing them mid-typing or mid-meeting), never steals
//! application activation on macOS, closes cleanly on Escape or a second shortcut press, and
//! always keeps Settings, Manual Download, and Quit Iris reachable.
//!
//! For Quick Fix (whose default double-tap Control trigger can fire by accident), shows a brief
//! warning paper note by the text instead of opening a larger sheet.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::*;

use crate::controls::{self as c, Button};
use crate::icons::Icon;
use crate::interact::{self, Act, Anim};
use crate::parts::*;
use crate::pen;
use crate::riso::{col, hue, ink, over};
use crate::toast;
use crate::update_feed;
use crate::update_install::{self, InstallPhase};
use crate::update_policy::{self, BypassReason, GatePolicy, SemVer, Verdict};

pub const WIDTH: f32 = 468.0;
const PAD: f32 = 22.0;

/// Compact actionable Update Card (`UpdateCardView`): distinct width (`428 pt` outer) from the
/// centered Hard Update gate (`512 pt` outer), non-activating, clickable on macOS and Windows.
pub const CARD_WIDTH: f32 = 396.0;
/// The card's bottom row: the room at its sides and between its two groups of buttons.
const CARD_ROW_LEFT: f32 = 6.0;
const CARD_ROW_RIGHT: f32 = 14.0;
const CARD_ROW_GAP: f32 = 8.0;
const CARD_PAD: f32 = 16.0;
const CARD_HOLD_SECS: f32 = 20.0;
const CARD_FAILURE_HOLD_SECS: f32 = 45.0;
const QUICK_FIX_ESCALATE_SECS: u64 = 5;

thread_local! {
    static OPEN: RefCell<Option<WindowHandle<GateView>>> = const { RefCell::new(None) };
    static CARD_OPEN: RefCell<Option<(WindowHandle<UpdateCardView>, u64)>> = const { RefCell::new(None) };
    static GATE_OPENING: crate::winopen::Slot = const { crate::winopen::Slot::new() };
    static CARD_OPENING: crate::winopen::Slot = const { crate::winopen::Slot::new() };
    static NEXT_CARD_ID: Cell<u64> = const { Cell::new(0) };
    static LAST_QUICK_FIX_BLOCK: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Pure view model for the Hard Update paper slip (shared between live window and `--snap` scenes).
#[derive(Clone, Debug)]
pub struct GateModel {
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
    pub checking: bool,
    /// What Check again found, when the window is still needed after it.
    pub check_note: Option<String>,
    /// Iris looks for updates by itself. With that off, only Check again finds out that this update isn't
    /// needed any more, so the window always has it.
    pub looks_by_itself: bool,
    /// The button Tab has gone to.
    pub on: Option<Press>,
}

/// One of the update window's buttons. Pressed with a click, or from the keyboard: Return presses the
/// main one, and Tab goes to the others.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Press {
    /// Update & reopen, Install & reopen or Try again: they all do the update.
    Update,
    Download,
    Cancel,
    CheckAgain,
    UseAnyway,
    /// The sheet a report is written on, once an update didn't install.
    Report,
    Quit,
}

impl Press {
    fn id(self) -> &'static str {
        match self {
            Press::Update => "gate-update",
            Press::Download => "gate-download",
            Press::Cancel => "gate-cancel",
            Press::CheckAgain => "gate-check-again",
            Press::UseAnyway => "gate-bypass",
            Press::Report => "gate-report",
            Press::Quit => "gate-quit",
        }
    }
}

impl GateModel {
    /// The bottom row's buttons as they stand, from the left: the ones at its left end, then the ones at
    /// its right, the main one last. What's drawn and where Tab goes both come from here.
    fn row(&self) -> (Vec<Press>, Vec<Press>) {
        let mut left = vec![Press::Quit];
        if self.install_phase.is_user_visible_progress() {
            return (left, if self.install_phase.is_cancellable() { vec![Press::Cancel] } else { vec![] });
        }
        if self.failure().is_some() {
            left.push(Press::Report);
        }
        if !self.looks_by_itself && self.target.is_some() {
            left.push(Press::CheckAgain);
        }
        if self.allow_bypass {
            left.push(Press::UseAnyway);
        }
        let right = if self.can_install() {
            match self.failure() {
                Some(message) => {
                    let way = |label| if label == "Download" { Press::Download } else { Press::Update };
                    let (main, other) = update_install::ways_on(message);
                    vec![way(other), way(main)]
                }
                None => vec![Press::Update],
            }
        } else if self.target.is_some() {
            vec![Press::Download]
        } else {
            vec![Press::CheckAgain]
        };
        (left, right)
    }

    /// The main button, the one Return presses until Tab goes to another. None while it updates: a
    /// second Return would call it off.
    fn main(&self) -> Option<Press> {
        if self.install_phase.is_user_visible_progress() { None } else { self.row().1.last().copied() }
    }

    /// Every button in the order Tab goes through them: from the main one along the row to Quit Iris,
    /// so the other way on is one Tab away and quitting is the furthest.
    fn order(&self) -> Vec<Press> {
        let (left, right) = self.row();
        right.into_iter().rev().chain(left.into_iter().rev()).collect()
    }

    /// The button after `on` (none: the keyboard is on the main one), or before it going `back`.
    fn next(&self, on: Option<Press>, back: bool) -> Option<Press> {
        interact::next_button(&self.order(), on, self.main(), back)
    }

    pub fn from_live(cx: &App) -> Option<Self> {
        let verdict = crate::update_watch::verdict(cx);
        let posture = crate::update_watch::posture(cx);
        let GatePolicy::Block { allow_bypass, bypass_reason } = posture.gate else {
            return None;
        };
        let target = verdict.target().cloned();
        let staged = target.as_ref().is_some_and(|t| update_install::is_staged_for(t, cx));
        Some(Self {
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
            install_phase: update_install::phase_on_page(cx),
            checking: crate::update_watch::state_checking(cx),
            check_note: None,
            looks_by_itself: crate::app::with_settings(|s| s.auto_check_updates),
            on: None,
        })
    }

    /// Sample models for headless `--snap --scene update-gate-<state>` visual inspection.
    #[cfg(feature = "tooling")]
    pub fn sample(kind: &str) -> Option<Self> {
        let target = SemVer::parse("0.9.0")?;
        let base = Self {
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
            checking: false,
            check_note: None,
            looks_by_itself: true,
            on: None,
        };
        let failed = |message: &str| InstallPhase::Failed {
            target: "0.9.0".into(),
            message: message.into(),
            manual_url: crate::updater::RELEASES.into(),
        };
        Some(match kind {
            "required" => base,
            "failed" => Self { staged: false, install_phase: failed(update_install::NOT_READY), ..base },
            "blocked" => Self { install_phase: failed(update_install::BLOCKED), ..base },
            // Tab has gone to the other way on, and Return with it.
            "other-way" => Self { install_phase: failed(update_install::BLOCKED), on: Some(Press::Update), ..base },
            // Somewhere it can't put a new Iris in its own place.
            "by-hand" => Self {
                can_replace: false,
                allow_bypass: true,
                bypass_reason: Some(BypassReason::ReadOnlyInstall),
                staged: false,
                install_phase: InstallPhase::Idle,
                ..base
            },
            // Looking again, with the keyboard still on the button that asked.
            "looking" => Self { looks_by_itself: false, checking: true, on: Some(Press::CheckAgain), ..base },
            // The fullest its bottom row gets: it keeps failing, so `ANYWAY` is there too.
            "keeps-failing" => Self {
                allow_bypass: true,
                bypass_reason: Some(BypassReason::RepeatedInstallFailure),
                install_phase: failed(update_install::TOO_SLOW),
                ..base
            },
            // Every button there is at once: that, and automatic checks are off.
            "fullest" => Self {
                allow_bypass: true,
                bypass_reason: Some(BypassReason::RepeatedInstallFailure),
                looks_by_itself: false,
                install_phase: failed(update_install::TOO_SLOW),
                ..base
            },
            // Automatic checks are off, and only an update this urgent still stops Iris then.
            "unsafe-asks" | "unsafe-asks-failed" => Self {
                is_unsafe: true,
                looks_by_itself: false,
                staged: false,
                install_phase: if kind == "unsafe-asks" { InstallPhase::Idle } else { failed(update_install::NOT_READY) },
                check_note: (kind == "unsafe-asks").then(|| STILL_NEEDED.into()),
                ..base
            },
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

    /// What went wrong with the update, when it didn't install.
    fn failure(&self) -> Option<&str> {
        match &self.install_phase {
            InstallPhase::Failed { message, .. } => Some(message),
            _ => None,
        }
    }

    /// Update & reopen (or Try again) can work from here.
    fn can_install(&self) -> bool {
        self.target.is_some() && self.can_replace && !self.app_translocated
    }

    fn recovery_note(&self) -> Option<String> {
        let by_hand = by_hand(self.app_translocated, self.can_replace, self.target.is_some());
        if let Some(note) = &self.check_note {
            return Some(by_hand.map_or_else(|| note.clone(), |by_hand| format!("{note} {by_hand}")));
        }
        if let Some(message) = self.failure().or(by_hand) {
            return Some(message.into());
        }
        // Not once it's downloading: it's plainly connected again.
        if self.bypass_reason == Some(BypassReason::Offline) && !self.install_phase.is_user_visible_progress() {
            return Some("You're offline right now. Connect to update.".into());
        }
        None
    }

    /// What `ANYWAY` does, whenever it's there.
    fn anyway_note(&self) -> Option<&'static str> {
        self.row().0.contains(&Press::UseAnyway).then_some(ANYWAY_NOTE)
    }
}

/// Where the new Iris goes, when this copy can't put it there itself.
pub(crate) fn by_hand(app_translocated: bool, can_replace: bool, there_is_one: bool) -> Option<&'static str> {
    if app_translocated {
        Some("Move Iris into Applications so it can update itself, or download the new copy.")
    } else if !can_replace && there_is_one {
        Some(crate::words::w("Iris can't update itself from this folder. Download the new one and put it in Applications, in place of this one. Your settings stay."))
    } else {
        None
    }
}

/// The way on without the update, in the window and on the card over a Quick Fix. It says what people get:
/// beside "Not now", "Use anyway" didn't say which of the two still fixes their text.
pub(crate) const ANYWAY: &str = "Fix my text";
/// The line that goes with it.
const ANYWAY_NOTE: &str = "The Iris you have can still fix your text.";

/// Check again found the same thing.
const STILL_NEEDED: &str = "Iris just checked, and it still needs this update.";

/// The red ring that opens an update notice Iris needs you to see. "!", since it's telling: the "?" of
/// Iris's other red notes stood beside "update needed" as if Iris were asking.
fn notice_mark(size: f32, side: f32, seed: i64, scale: f32) -> Div {
    let (w, h) = (brush_w("!", size), line_box(size, BRUSH_LINE));
    sized(side, side)
        .child(at(t("!", brush(size), hue::RED_TEXT), (side - w) / 2.0, (side - h) / 2.0))
        .child(at(toast::brush_ring(ink::RED, seed, side, side, 1.0, scale), 0.0, 0.0))
}

/// The card for a picture (`--scene update-gate-<state>`), with the ring where the keyboard is.
#[cfg(feature = "tooling")]
pub fn gate_picture(m: &GateModel, scale: f32) -> Div {
    let still = interact::Live::still_at(scale);
    still.anim.borrow_mut().keyed = m.on.map(|p| p.id().into());
    interact::with(still, || gate_card(m, None, scale))
}

/// Pure riso paper slip rendering of the Hard Update gate (shared by live window & snapshots, which
/// have no `press`).
pub fn gate_card(m: &GateModel, press: Option<&dyn Fn(Press) -> Act>, scale: f32) -> Div {
    let inner = WIDTH - 44.0;
    let headline_ink = if m.is_unsafe || m.recalled { hue::RED_TEXT } else { hue::I12 };

    // Header: warning mark (red brush ring "!" for unsafe/recalled; Updates riso sprout for required)
    // + Caveat Brush title. No version numbers: people need to know an update is ready, not its number.
    let mark = if m.is_unsafe || m.recalled {
        notice_mark(20.0, 26.0, 19, scale)
    } else {
        sized(26.0, 26.0).child(printed(26.0, 26.0, &Icon::Updates.image_at(26.0, scale)))
    };

    let lead_text = m.headline();
    let lw = brush_w(lead_text, 25.0);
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
        .child(grow());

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
        let note_ink = if m.check_note.is_none() && m.failure().is_some() {
            hue::RED_TEXT
        } else {
            hue::WARN_TEXT
        };
        content = content.child(styled(caption(), note_ink).w(z(inner)).whitespace_normal().child(note));
    }
    if let Some(note) = m.anyway_note() {
        content = content.child(styled(caption(), hue::I10).w(z(inner)).whitespace_normal().child(note));
    }

    if m.install_phase.is_user_visible_progress() {
        let frac = m.install_phase.progress_fraction().unwrap_or(0.05);
        let mut prog = column().w(z(inner)).gap(z(4.0)).pt(z(4.0)).child(crate::slip::progress_track(frac, inner, scale));
        if let Some(cap) = m.install_phase.progress_caption() {
            prog = prog.child(t(cap, caption(), hue::I10));
        }
        content = content.child(prog);
    }

    // The bottom row (`GateModel::row`): Quit Iris, always reachable, and what else can be done instead
    // at the left; what gets the new Iris at the right, the one its words send people to last.
    let act = |p: Press| press.map_or_else(|| interact::act(|_, _| {}), |press| press(p));
    let main = m.main();
    let button = |p: Press| {
        let b = match p {
            Press::Quit => Button::ghost("Quit Iris"),
            Press::Report => Button::secondary("Report this"),
            Press::UseAnyway => Button::secondary(ANYWAY),
            Press::Cancel => Button::secondary("Cancel"),
            Press::CheckAgain if m.checking => Button::secondary("Checking…").loading(true).enabled(false).reserve("Check again"),
            Press::CheckAgain => Button::secondary("Check again"),
            Press::Download if main == Some(p) => Button::primary("Download"),
            Press::Download => Button::secondary("Download"),
            Press::Update if m.failure().is_some() => if main == Some(p) { Button::primary("Try again") } else { Button::secondary("Try again") },
            Press::Update => Button::primary(if m.staged { "Install & reopen" } else { "Update & reopen" }),
        };
        // The main one says Return presses it, until Tab goes to another. Looking again isn't the way on,
        // only what's left to do, and doesn't say it.
        let b = if main == Some(p) && p != Press::CheckAgain {
            b.key_chip(crate::keys::key("↩")).key_waits(m.on.is_some_and(|on| on != p))
        } else {
            b
        };
        c::button(&b.compact().id(p.id()), scale, act(p)).0
    };
    let (left, right) = m.row();
    let left_actions = left.into_iter().fold(row().flex_wrap().gap(z(8.0)).items_center(), |r, p| r.child(button(p)));
    let right_actions = (!right.is_empty()).then(|| right.into_iter().fold(row().gap(z(8.0)).items_center(), |r, p| r.child(button(p))));

    let mut actions = row()
        .w(z(WIDTH))
        .px(z(16.0))
        .py(z(12.0))
        .gap(z(10.0))
        .items_center()
        // Four of them (it keeps failing, on Windows' wider keys) take a second line.
        .flex_wrap()
        .child(left_actions.max_w_full());
    if let Some(right) = right_actions {
        actions = actions.child(div().flex_none().ml_auto().child(right));
    }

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

    div()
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
        .child(edge)
}

// MARK: - Live gate window

pub struct GateView {
    focus: FocusHandle,
    anim: Rc<RefCell<Anim>>,
    born: Instant,
    on_bypass: Option<Rc<dyn Fn(&mut App)>>,
    check_note: Option<String>,
    /// The button Tab has gone to: Return and Space press it. None: Return presses the main one.
    on: Option<Press>,
    /// It's closing, as soon as the key that asked for it is up.
    leaving: Option<Leaving>,
    _watch_policy: Subscription,
    _watch_install: Subscription,
}

/// What the window closes for.
#[derive(Clone, Copy, PartialEq)]
enum Leaving {
    /// Esc: only this window.
    Away,
    UseAnyway,
    /// The sheet is over Settings, which this window would cover. The next check brings it back.
    Report,
    Quit,
}

impl Drop for GateView {
    fn drop(&mut self) {
        OPEN.with(|o| *o.borrow_mut() = None);
    }
}

impl GateView {
    /// Presses one of the window's buttons, from the pointer or the keyboard.
    fn press(&mut self, p: Press, window: &mut Window, cx: &mut Context<Self>) {
        match p {
            _ if self.leaving.is_some() => {}
            Press::Update => self.install(cx),
            Press::Download => {
                let target = crate::update_watch::verdict(cx).target().map(update_policy::release_page_url);
                c::open_url(&target.unwrap_or_else(|| crate::updater::RELEASES.into()));
            }
            Press::Cancel => update_install::cancel(cx),
            Press::CheckAgain if crate::update_watch::state_checking(cx) => {}
            Press::CheckAgain => Self::look_again(&cx.entity(), cx),
            Press::UseAnyway => self.leave(Leaving::UseAnyway, window, cx),
            Press::Report => self.leave(Leaving::Report, window, cx),
            Press::Quit => self.leave(Leaving::Quit, window, cx),
        }
    }

    /// Closes the window once the key that asked for it is up: the app underneath has the keyboard next,
    /// and a Return still held would go on into the message there. Esc before that calls the rest off.
    fn leave(&mut self, how: Leaving, window: &mut Window, cx: &mut Context<Self>) {
        if self.leaving.is_some() {
            if how == Leaving::Away {
                self.leaving = Some(how);
            }
            return;
        }
        self.leaving = Some(how);
        cx.spawn_in(window, async move |view, cx| {
            while crate::textbridge::pressing_key_down() {
                cx.background_executor().timer(Duration::from_millis(8)).await;
            }
            let _ = view.update_in(cx, |v, window, cx| match v.leaving {
                Some(Leaving::Quit) => cx.quit(),
                how => {
                    let asked_for = v.on_bypass.take().filter(|_| how == Some(Leaving::UseAnyway));
                    window.remove_window();
                    if how == Some(Leaving::Report) {
                        crate::live_settings::report(cx);
                    }
                    carry_on(asked_for, cx);
                }
            });
        })
        .detach();
    }

    /// The window's own keys. False: it doesn't use this one.
    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let k = &e.keystroke;
        let cmd = if crate::keys::is_mac() { k.modifiers.platform } else { k.modifiers.control };
        let Some(m) = GateModel::from_live(cx) else { return false };
        let order = m.order();
        let (enter, space) = (interact::pressed_button(&order, self.on, m.main()), interact::pressed_button(&order, self.on, None));
        self.on = self.on.filter(|p| order.contains(p));
        match k.key.as_str() {
            "escape" => self.leave(Leaving::Away, window, cx),
            "tab" => self.on = m.next(self.on, k.modifiers.shift),
            "left" => self.on = m.next(self.on, false),
            "right" => self.on = m.next(self.on, true),
            // Held down, it would open the download page over and over, or go on to press what comes next.
            "enter" | "return" | "space" if e.is_held => {}
            "enter" | "return" => if let Some(p) = enter { self.press(p, window, cx) },
            "space" => if let Some(p) = space { self.press(p, window, cx) },
            "q" if cmd => cx.quit(),
            _ => return false,
        }
        cx.notify();
        true
    }

    /// Check again: what it found, when the window is still needed, is said in it.
    fn look_again(view: &Entity<Self>, cx: &mut App) {
        // Never what keeps the window's view alive: closed meanwhile, it would go on counting as open.
        let view = view.downgrade();
        crate::update_watch::check_background_then(5, true, false, cx, move |outcome, cx| {
            let _ = view.update(cx, |v, cx| {
                v.check_note = if !outcome.online_reachable {
                    Some("Couldn't reach GitHub. Check your connection and try again.".into())
                } else if matches!(outcome.verdict, Verdict::Recalled { .. }) {
                    Some("No fix is out yet. Check again later.".into())
                } else if outcome.verdict.is_hard() {
                    Some(STILL_NEEDED.into())
                } else {
                    None
                };
                cx.notify();
            });
        });
    }

    fn install(&mut self, cx: &mut App) {
        let Some(m) = GateModel::from_live(cx) else { return };
        if m.install_phase.is_user_visible_progress() {
            return;
        }
        self.check_note = None;
        let can_install = m.can_install();
        if let Some(target) = m.target {
            let manual = update_policy::release_page_url(&target);
            if can_install {
                let local_base = update_feed::local_asset_base();
                if let Some(url) = update_policy::download_url(&target, update_policy::current_platform(), local_base.as_deref()) {
                    update_install::install(target, url, manual, cx);
                    return;
                }
            }
            c::open_url(&manual);
        }
    }
}

impl Render for GateView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::riso::let_go_of_last_frame(window);
        let Some(mut model) = GateModel::from_live(cx) else {
            // Verdict cleared (e.g. retracted flip or user toggled auto-check off): close cleanly.
            // Already closing, it does that itself, with what was asked for.
            if self.leaving.is_none() {
                cx.spawn_in(window, async move |_, cx| {
                    let _ = cx.update(|window, _| window.remove_window());
                })
                .detach();
            }
            return div().size_0().into_any_element();
        };
        model.check_note = self.check_note.clone();
        model.on = self.on.filter(|p| model.order().contains(p));
        self.anim.borrow_mut().keyed = model.on.map(|p| p.id().into());

        let reduce = crate::live_slip::reduce_motion();
        let slow = crate::parts::slow();
        let since = self.born.elapsed().as_secs_f32() / slow;
        let alpha = crate::parts::ds_curve(since / 0.16);
        let rise = if reduce { 0.0 } else { 10.0 * (1.0 - alpha) };
        if since < 0.22 {
            window.request_animation_frame();
        }

        let entity = cx.entity();
        let press = move |p: Press| {
            let e = entity.clone();
            interact::act(move |window, cx| {
                e.update(cx, |v, cx| {
                    // The pointer has it now, not the keyboard.
                    v.on = None;
                    v.press(p, window, cx);
                })
            })
        };

        let scale = window.scale_factor();
        let anim = self.anim.clone();
        let headline = model.headline();
        let card = interact::build(&anim, reduce, window, cx, || gate_card(&model, Some(&press), scale));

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

        div()
            // Named, so a screen reader hears which button Tab has gone to.
            .id("update-gate")
            .role(Role::Group)
            .aria_label(headline)
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|v, e: &KeyDownEvent, window, cx| {
                if v.key(e, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .opacity(alpha)
            .child(div().relative().top(px(rise)).p(px(PAD)).child(card).child(fit))
            .into_any_element()
    }
}

/// `ANYWAY`: what was asked for goes ahead, once the keyboard is back in the person's own app, before
/// Iris reads its text box.
fn carry_on(asked_for: Option<Rc<dyn Fn(&mut App)>>, cx: &mut App) {
    let Some(f) = asked_for else { return };
    let delay = if cfg!(windows) { 150 } else { 120 };
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_millis(delay)).await;
        let _ = cx.update(|cx| f(cx));
    })
    .detach();
}

/// Presses a key in the update window for a test, where a real one would go to the person's own app.
pub fn key(name: &str, cx: &mut App) -> bool {
    let Some(h) = OPEN.with(|o| *o.borrow()) else { return false };
    // The window alone: its view takes the key itself, and can't while it's held here.
    AnyWindowHandle::from(h).update(cx, |_, window, cx| crate::text_field::key_into(window, name, cx)).unwrap_or(false)
}

/// Open, or on its way.
pub fn is_open() -> bool {
    GATE_OPENING.with(crate::winopen::Slot::waiting) || OPEN.with(|o| o.borrow().is_some())
}

pub fn close(cx: &mut App) -> bool {
    let was_coming = GATE_OPENING.with(crate::winopen::Slot::cancel);
    let closed = OPEN.with(|o| o.borrow_mut().take())
        .is_some_and(|h| h.update(cx, |_, window, _| window.remove_window()).is_ok());
    was_coming || closed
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
    close_card(cx);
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

    let build = move |window: &mut Window, cx: &mut App| {
        crate::no_system_shadow(window);
        let view = cx.new(|cx| {
            let watch_st = crate::update_watch::state(cx);
            let install_st = update_install::state(cx);
            GateView {
                focus: cx.focus_handle(),
                anim: Rc::default(),
                born: Instant::now(),
                on_bypass,
                check_note: None,
                on: None,
                leaving: None,
                _watch_policy: cx.observe(&watch_st, |_, _, cx| cx.notify()),
                _watch_install: cx.observe(&install_st, |v: &mut GateView, inst, cx| {
                    // An update started and failed since, from here or from Settings: that's the news now.
                    if matches!(inst.read(cx).phase, InstallPhase::Failed { .. }) {
                        v.check_note = None;
                    }
                    cx.notify();
                }),
            }
        });
        if crate::takes_keys() {
            let f = view.read(cx).focus.clone();
            window.focus(&f, cx);
            #[cfg(windows)]
            window.on_next_frame(|window, _| crate::take_keyboard(window));
        }
        view
    };
    crate::winopen::open(cx, Some(&GATE_OPENING), options, build, |h, _| {
        crate::live::news("update gate open");
        OPEN.with(|o| *o.borrow_mut() = Some(h));
    });
}

// MARK: - Actionable Update Card (Soft / Recommended / Hard / Quick Fix / Install failure)

#[derive(Clone, Debug)]
pub enum CardMode {
    Proactive,
    QuickFixBlocked,
    InstallFailed {
        target: Option<SemVer>,
        message: String,
        manual_url: String,
    },
}

/// Pure view model for the compact, non-activating clickable Update Card (shared by live & snapshots).
#[derive(Clone, Debug)]
pub struct CardModel {
    pub mode: CardMode,
    pub target: Option<SemVer>,
    pub is_unsafe: bool,
    pub recalled: bool,
    pub headline: String,
    pub body: String,
    pub allow_bypass: bool,
    pub can_replace: bool,
    pub app_translocated: bool,
    pub staged: bool,
    pub install_phase: InstallPhase,
}

impl CardModel {
    pub fn from_live(mode: &CardMode, cx: &App) -> Option<Self> {
        let can_replace = update_install::can_self_update();
        let app_translocated = update_install::is_app_translocated();
        let install_phase = update_install::phase_on_page(cx);

        if let CardMode::InstallFailed { target, message, .. } = mode {
            let staged = target.as_ref().is_some_and(|t| update_install::is_staged_for(t, cx));
            return Some(Self {
                mode: mode.clone(),
                target: target.clone(),
                is_unsafe: true,
                recalled: false,
                headline: "couldn't update".into(),
                body: message.clone(),
                allow_bypass: false,
                can_replace,
                app_translocated,
                staged,
                install_phase,
            });
        }

        let verdict = crate::update_watch::verdict(cx);
        let posture = crate::update_watch::posture(cx);
        let auto_on = crate::app::with_settings(|s| s.auto_check_updates);
        if matches!(mode, CardMode::QuickFixBlocked) {
            if !matches!(posture.gate, GatePolicy::Block { .. }) {
                return None;
            }
        } else {
            // With automatic checks off a card stays for the update it's installing, or that just failed.
            let theirs = install_phase.is_user_visible_progress() || matches!(install_phase, InstallPhase::Failed { .. });
            if (!auto_on && !verdict.is_unsafe() && !theirs) || (verdict.target().is_none() && !verdict.is_hard()) {
                return None;
            }
        }

        let target = verdict.target().cloned();
        let staged = target.as_ref().is_some_and(|t| update_install::is_staged_for(t, cx));
        let (headline, body) = match &verdict {
            Verdict::Available { notes, .. } => (
                "a new iris is out".to_string(),
                notes
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "Ready to install when you have a minute. Your settings stay.".into()),
            ),
            Verdict::Recommended { why, notes, .. } => (
                "a new iris is out".to_string(),
                why.clone()
                    .or_else(|| notes.first().cloned())
                    .unwrap_or_else(|| "A new Iris is ready to install. Your settings stay.".into()),
            ),
            Verdict::Required { why, .. } | Verdict::Unsafe { why, .. } | Verdict::Recalled { why, .. } => {
                ("update needed".to_string(), why.clone())
            }
            _ => return None,
        };
        let headline = match (&install_phase, mode) {
            (InstallPhase::Failed { .. }, CardMode::Proactive) => "couldn't update".into(),
            _ => headline,
        };
        let allow_bypass = matches!(mode, CardMode::QuickFixBlocked)
            && matches!(posture.gate, GatePolicy::Block { allow_bypass: true, .. });

        Some(Self {
            mode: mode.clone(),
            target,
            is_unsafe: verdict.is_unsafe(),
            recalled: matches!(verdict, Verdict::Recalled { .. }),
            headline,
            body,
            allow_bypass,
            can_replace,
            app_translocated,
            staged,
            install_phase,
        })
    }

    #[cfg(feature = "tooling")]
    pub fn sample(kind: &str) -> Option<Self> {
        let target = SemVer::parse("0.9.6")?;
        let base = Self {
            mode: CardMode::Proactive,
            target: Some(target.clone()),
            is_unsafe: false,
            recalled: false,
            headline: "a new iris is out".into(),
            body: "Smoother flower, faster answers, and lighter writing. Your settings stay.".into(),
            allow_bypass: false,
            can_replace: true,
            app_translocated: false,
            staged: true,
            install_phase: InstallPhase::Staged { target: "0.9.6".into(), artifact: std::path::PathBuf::new() },
        };
        Some(match kind {
            "recommended" => base,
            "soft" => Self {
                staged: false,
                install_phase: InstallPhase::Idle,
                body: "A new Iris is ready when you have a minute. Your settings stay.".into(),
                ..base
            },
            "quickfix" => Self {
                mode: CardMode::QuickFixBlocked,
                headline: "update needed".into(),
                body: "This version can paste the wrong text in some chat apps. Updating takes about a minute.".into(),
                allow_bypass: false,
                ..base
            },
            "quickfix-anyway" => Self {
                mode: CardMode::QuickFixBlocked,
                headline: "update needed".into(),
                body: "This version can paste the wrong text in some chat apps. Updating takes about a minute.".into(),
                allow_bypass: true,
                staged: false,
                install_phase: InstallPhase::Idle,
                ..base
            },
            // It has failed twice with the new Iris already here, and just now: these take a second line.
            "quickfix-ready" => Self { allow_bypass: true, ..Self::sample("quickfix")? },
            "quickfix-failed" => Self { mode: CardMode::QuickFixBlocked, allow_bypass: true, is_unsafe: false, ..Self::sample("failed")? },
            // Somewhere it can't put a new Iris in its own place: its fullest, with `ANYWAY` there too.
            "by-hand" => Self {
                mode: CardMode::QuickFixBlocked,
                headline: "update needed".into(),
                body: "This version can paste the wrong text in some chat apps. Updating takes about a minute.".into(),
                allow_bypass: true,
                can_replace: false,
                staged: false,
                install_phase: InstallPhase::Idle,
                ..base
            },
            "downloading" => Self {
                staged: false,
                install_phase: InstallPhase::Downloading {
                    target: "0.9.6".into(),
                    downloaded: 26_400_000,
                    total: Some(48_200_000),
                    staged_only: false,
                },
                ..base
            },
            "failed" | "blocked" => {
                let message = if kind == "blocked" { update_install::BLOCKED } else { "Couldn't reach GitHub. Check your connection and try again." };
                Self {
                    mode: CardMode::InstallFailed {
                        target: Some(target),
                        message: message.into(),
                        manual_url: crate::updater::RELEASES.into(),
                    },
                    is_unsafe: true,
                    headline: "couldn't update".into(),
                    body: message.into(),
                    staged: false,
                    install_phase: InstallPhase::Failed {
                        target: "0.9.6".into(),
                        message: message.into(),
                        manual_url: crate::updater::RELEASES.into(),
                    },
                    ..base
                }
            }
            _ => return None,
        })
    }

    fn failed_message(&self) -> Option<&str> {
        if let InstallPhase::Failed { message, .. } = &self.install_phase {
            return Some(message.as_str());
        }
        if let CardMode::InstallFailed { message, .. } = &self.mode {
            return Some(message.as_str());
        }
        None
    }

    fn manual_url(&self) -> String {
        if let InstallPhase::Failed { manual_url, .. } = &self.install_phase {
            return manual_url.clone();
        }
        if let CardMode::InstallFailed { manual_url, .. } = &self.mode {
            return manual_url.clone();
        }
        self.target
            .as_ref()
            .map(update_policy::release_page_url)
            .unwrap_or_else(|| crate::updater::RELEASES.into())
    }
}

pub struct CardActs {
    pub primary: Act,
    pub cancel: Act,
    pub later: Act,
    pub bypass: Act,
    pub manual_download: Act,
    pub check_again: Act,
}

/// Pure riso paper slip rendering of the compact clickable Update Card (shared by live & snapshots).
pub fn update_card_view(m: &CardModel, acts: Option<&CardActs>, scale: f32) -> Div {
    let inner = CARD_WIDTH - 36.0;
    let is_failed = m.failed_message().is_some();
    let is_red = m.is_unsafe || m.recalled || is_failed;
    let headline_ink = if is_red { hue::RED_TEXT } else { hue::I12 };

    let mark = if is_red {
        notice_mark(18.0, 22.0, 23, scale)
    } else {
        sized(22.0, 22.0).child(printed(22.0, 22.0, &Icon::Updates.image_at(22.0, scale)))
    };

    let lw = brush_w(&m.headline, 22.0);
    let lh = line_box(22.0, BRUSH_LINE);
    let mut title_box = sized(lw, lh);
    if !is_red {
        let (marker, pad) = marker_swipe(lw + 6.0, 5.0, 17, -1.0, scale);
        title_box = title_box.child(at(marker, -3.0, lh - 8.0 - pad));
    }
    title_box = title_box.child(at(t(&m.headline, brush(22.0), headline_ink), 0.0, 0.0));

    let head = row()
        .w(z(inner))
        .gap(z(8.0))
        .items_center()
        .child(mark)
        .child(title_box)
        .child(grow());

    let body_text = m.failed_message().unwrap_or(&m.body);
    let body_ink = if is_failed { hue::RED_TEXT } else { hue::I11 };

    let mut content = column()
        .w(z(CARD_WIDTH))
        .pt(z(15.0))
        .px(z(18.0))
        .pb(z(12.0))
        .gap(z(8.0))
        .child(head.id("update-card-title").role(Role::Heading).aria_label(m.headline.clone()))
        .child(styled(caption(), body_ink).w(z(inner)).whitespace_normal().child(body_text.to_string()));
    if let Some(where_to) = by_hand(m.app_translocated, m.can_replace, m.target.is_some()).filter(|_| !is_failed && m.target.is_some()) {
        content = content.child(styled(caption(), hue::I11).w(z(inner)).whitespace_normal().child(where_to));
    }
    // What `ANYWAY` does, whenever it's there.
    if m.allow_bypass && !m.install_phase.is_user_visible_progress() {
        content = content.child(styled(caption(), hue::I10).w(z(inner)).whitespace_normal().child(ANYWAY_NOTE));
    }

    if m.install_phase.is_user_visible_progress() {
        let frac = m.install_phase.progress_fraction().unwrap_or(0.05);
        let mut prog = column().w(z(inner)).gap(z(4.0)).pt(z(2.0)).child(crate::slip::progress_track(frac, inner, scale));
        if let Some(cap) = m.install_phase.progress_caption() {
            prog = prog.child(t(cap, caption(), hue::I10));
        }
        content = content.child(prog);
    }

    let noop = || interact::act(|_, _| {});
    let later_act = acts.map_or_else(noop, |a| a.later.clone());
    // Over a Quick Fix it stops, "Later" read as if the fix would come later too.
    let put_away = if matches!(m.mode, CardMode::QuickFixBlocked) { "Not now" } else { "Later" };
    let (later_btn, _) = c::button(&Button::ghost(put_away).compact().id("card-later"), scale, later_act);

    let mut left_actions = row().gap(z(6.0)).items_center();
    if !m.install_phase.is_user_visible_progress() {
        left_actions = left_actions.child(later_btn);
        if m.allow_bypass {
            let bypass_act = acts.map_or_else(noop, |a| a.bypass.clone());
            let (b, _) = c::button(&Button::secondary(ANYWAY).compact().id("card-bypass"), scale, bypass_act);
            left_actions = left_actions.child(b);
        }
    }

    let mut right_actions = row().gap(z(6.0)).items_center();
    if m.install_phase.is_user_visible_progress() {
        if m.install_phase.is_cancellable() {
            let cancel_act = acts.map_or_else(noop, |a| a.cancel.clone());
            let (b, _) = c::button(&Button::secondary("Cancel").compact().id("card-cancel"), scale, cancel_act);
            right_actions = right_actions.child(b);
        }
    } else if is_failed {
        let dl_act = acts.map_or_else(noop, |a| a.manual_download.clone());
        if m.target.is_some() && m.can_replace && !m.app_translocated {
            let retry_act = acts.map_or_else(noop, |a| a.primary.clone());
            let way = |label: &'static str, main: bool| {
                let button = if main { Button::primary(label) } else { Button::secondary(label) };
                let (id, act) = if label == "Download" { ("card-download", dl_act.clone()) } else { ("card-retry", retry_act.clone()) };
                c::button(&button.compact().id(id), scale, act).0
            };
            // The main one, where the eye ends, is the one its words send people to.
            let (main, other) = update_install::ways_on(body_text);
            right_actions = right_actions.child(way(other, false)).child(way(main, true));
        } else {
            let (dl, _) = c::button(&Button::primary("Download").compact().id("card-download"), scale, dl_act);
            right_actions = right_actions.child(dl);
        }
    } else if m.target.is_some() && m.can_replace && !m.app_translocated {
        let label = if m.staged { "Install & reopen" } else { "Update & reopen" };
        let act = acts.map_or_else(noop, |a| a.primary.clone());
        let (b, _) = c::button(&Button::primary(label).compact().id("card-update"), scale, act);
        right_actions = right_actions.child(b);
    } else if m.target.is_some() {
        let act = acts.map_or_else(noop, |a| a.manual_download.clone());
        let (b, _) = c::button(&Button::primary("Download").compact().id("card-download"), scale, act);
        right_actions = right_actions.child(b);
    } else {
        let act = acts.map_or_else(noop, |a| a.check_again.clone());
        let (b, _) = c::button(&Button::secondary("Check again").compact().id("card-check-again"), scale, act);
        right_actions = right_actions.child(b);
    }

    let actions = row()
        .w(z(CARD_WIDTH))
        // "Not now" starts where the words above it do, which leaves room for the longest three.
        .pl(z(CARD_ROW_LEFT))
        .pr(z(CARD_ROW_RIGHT))
        .py(z(10.0))
        .gap(z(CARD_ROW_GAP))
        .items_center()
        // Four (it didn't install, over a Quick Fix) take a second line, as in the window.
        .flex_wrap()
        .child(left_actions.flex_none())
        .child(div().flex_none().ml_auto().child(right_actions));

    let sheet = column()
        .w(z(CARD_WIDTH))
        .bg(col(ink::PAPER))
        .child(content)
        .child(pen_rule(769, CARD_WIDTH, over(hue::I12, 0.3, ink::PAPER), 1.0))
        .child(actions);

    let edge = canvas(|_, _, _| (), move |b, _, window, _| {
        let (w, h) = (f32::from(b.size.width) / zoom(), f32::from(b.size.height) / zoom());
        if let Some(p) = pen::hand_rect(71, 0.45, 2.0, false, 0.0, 0.0, w, h).gpui(b.origin, Some(1.1), zoom()) {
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

    div()
        .relative()
        .w(z(CARD_WIDTH))
        .shadow(vec![
            BoxShadow {
                color: black().opacity(0.20),
                offset: point(px(0.0), z(8.0)),
                blur_radius: z(10.0),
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
        .child(edge)
}

pub struct UpdateCardView {
    mode: CardMode,
    anim: Rc<RefCell<Anim>>,
    born: Instant,
    hovered: Rc<Cell<bool>>,
    on_bypass: Option<Rc<dyn Fn(&mut App)>>,
    _watch_policy: Subscription,
    _watch_install: Subscription,
}

impl Drop for UpdateCardView {
    fn drop(&mut self) {
        CARD_OPEN.with(|o| *o.borrow_mut() = None);
    }
}

impl UpdateCardView {
    fn trigger_primary(&mut self, cx: &mut App) {
        let Some(m) = CardModel::from_live(&self.mode, cx) else { return };
        if m.install_phase.is_user_visible_progress() {
            return;
        }
        if let Some(target) = m.target {
            let manual = update_policy::release_page_url(&target);
            if m.can_replace && !m.app_translocated {
                let local_base = update_feed::local_asset_base();
                if let Some(url) = update_policy::download_url(&target, update_policy::current_platform(), local_base.as_deref()) {
                    if matches!(self.mode, CardMode::InstallFailed { .. }) {
                        self.mode = CardMode::Proactive;
                    }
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

impl Render for UpdateCardView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::riso::let_go_of_last_frame(window);
        let Some(model) = CardModel::from_live(&self.mode, cx) else {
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
        let rise = if reduce { 0.0 } else { 8.0 * (1.0 - alpha) };
        if since < 0.22 {
            window.request_animation_frame();
        }

        let entity = cx.entity();
        let on_bypass = self.on_bypass.clone();
        let manual_url = model.manual_url();
        let snooze_on_later = matches!(self.mode, CardMode::Proactive);
        let acts = CardActs {
            primary: interact::act({
                let e = entity.clone();
                move |_, cx| e.update(cx, |v, cx| v.trigger_primary(cx))
            }),
            cancel: interact::act(|_, cx| update_install::cancel(cx)),
            later: interact::act(move |window, cx| {
                if snooze_on_later {
                    crate::update_watch::snooze_current(cx);
                }
                window.remove_window();
            }),
            bypass: interact::act(move |window, cx| {
                window.remove_window();
                carry_on(on_bypass.clone(), cx);
            }),
            manual_download: interact::act(move |_, _| c::open_url(&manual_url)),
            check_again: interact::act(|_, cx| crate::update_watch::check_background(5, true, false, cx)),
        };

        let scale = window.scale_factor();
        let anim = self.anim.clone();
        let card = interact::build(&anim, reduce, window, cx, || update_card_view(&model, Some(&acts), scale));

        let fit = canvas(|_, _, _| (), move |b, _, window, cx| {
            let want = size(b.size.width, b.size.height);
            if (window.bounds().size.height - want.height).abs() > px(0.5)
                || (window.bounds().size.width - want.width).abs() > px(0.5)
            {
                crate::fit_without_keys(window, want, cx);
            }
        })
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        let hovered = self.hovered.clone();
        div()
            .id("update-card-root")
            .size_full()
            .on_hover(move |over, _, _| hovered.set(*over))
            .opacity(alpha)
            .child(div().relative().top(px(rise)).p(px(CARD_PAD)).child(card).child(fit))
            .into_any_element()
    }
}

/// Open, or on its way.
pub fn is_card_open() -> bool {
    CARD_OPENING.with(crate::winopen::Slot::waiting) || CARD_OPEN.with(|o| o.borrow().is_some())
}

pub fn close_card(cx: &mut App) -> bool {
    let was_coming = CARD_OPENING.with(crate::winopen::Slot::cancel);
    let closed = CARD_OPEN.with(|o| o.borrow_mut().take())
        .is_some_and(|(h, _)| h.update(cx, |_, window, _| window.remove_window()).is_ok());
    was_coming || closed
}

/// Opens the compact, non-activating clickable Update Card in the screen corner (top-right on macOS,
/// bottom-right above the taskbar on Windows). Never steals focus and never vanishes on clicks in other apps.
pub fn open_card(mode: CardMode, on_bypass: Option<Rc<dyn Fn(&mut App)>>, cx: &mut App) -> bool {
    open_card_then(mode, on_bypass, cx, |_| {})
}

/// [`open_card`], with `opened` run once the card is actually on screen (a card asked for can
/// still fail to open, or be put away before it arrives). False when it won't be asked for.
pub fn open_card_then(mode: CardMode, on_bypass: Option<Rc<dyn Fn(&mut App)>>, cx: &mut App, opened: impl FnOnce(&mut App) + 'static) -> bool {
    if is_open() {
        return false;
    }
    if CardModel::from_live(&mode, cx).is_none() {
        return false;
    }
    close_card(cx);

    let ww = CARD_WIDTH + 2.0 * CARD_PAD;
    let wh = 212.0 + 2.0 * CARD_PAD;
    let (x, y) = match crate::test_display() {
        Some((dx, dy)) if crate::textbridge::under_test() => (dx + 1920.0 - ww as f64 - 20.0, dy + 40.0),
        _ => {
            let [vx, vy, vw, vh] = crate::primary_work_area(cx);
            let x = (vx + vw - ww as f64 - 10.0).max(vx + 8.0);
            #[cfg(windows)]
            let y = (vy + vh - wh as f64 - 10.0).max(vy + 8.0);
            #[cfg(not(windows))]
            let y = (vy + 10.0).min((vy + vh - wh as f64 - 8.0).max(vy + 8.0));
            (x, y)
        }
    };

    let options = crate::notes_live::popup_options(point(px(x as f32), px(y as f32)), size(px(ww), px(wh)));
    let hovered = Rc::new(Cell::new(false));
    let hovered_view = hovered.clone();
    let is_failure = matches!(mode, CardMode::InstallFailed { .. });
    let build = move |window: &mut Window, cx: &mut App| {
        crate::no_system_shadow(window);
        crate::never_takes_keys(window);
        cx.new(|cx| {
            let watch_st = crate::update_watch::state(cx);
            let install_st = update_install::state(cx);
            UpdateCardView {
                mode,
                anim: Rc::default(),
                born: Instant::now(),
                hovered: hovered_view,
                on_bypass,
                _watch_policy: cx.observe(&watch_st, |_, _, cx| cx.notify()),
                _watch_install: cx.observe(&install_st, |_, _, cx| cx.notify()),
            }
        })
    };
    crate::winopen::open(cx, Some(&CARD_OPENING), options, build, move |handle, cx| {
        let id = NEXT_CARD_ID.with(|n| {
            let next = n.get().wrapping_add(1);
            n.set(next);
            next
        });
        crate::live::news("update card open");
        CARD_OPEN.with(|o| *o.borrow_mut() = Some((handle, id)));
        opened(cx);

        // Gently auto-hide after CARD_HOLD_SECS if ignored (never while hovered, downloading, or under test).
        if !crate::textbridge::under_test() {
            let hold_secs = if is_failure { CARD_FAILURE_HOLD_SECS } else { CARD_HOLD_SECS } * crate::parts::slow();
            cx.spawn(async move |cx| {
                let mut idle_secs = 0.0f32;
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    let done = cx.update(|cx| {
                        let still_mine = CARD_OPEN.with(|o| o.borrow().as_ref().map(|x| x.1)) == Some(id);
                        if !still_mine {
                            return true;
                        }
                        let phase = update_install::phase(cx);
                        if hovered.get() || phase.is_user_visible_progress() {
                            idle_secs = 0.0;
                            return false;
                        }
                        idle_secs += 1.0;
                        if idle_secs >= hold_secs {
                            close_card(cx);
                            return true;
                        }
                        false
                    });
                    if done {
                        break;
                    }
                }
            })
            .detach();
        }
    });
    true
}

/// Opens the compact Update Card and immediately starts installing the pending target (used when the
/// user clicks the quiet update strip in the Iris panel so progress and Cancel stay clearly visible).
pub fn open_card_and_install(cx: &mut App) {
    let verdict = crate::update_watch::verdict(cx);
    if let Some(target) = verdict.target().cloned() {
        let manual = update_policy::release_page_url(&target);
        if update_install::can_self_update_fresh() && !update_install::is_app_translocated() {
            let local_base = update_feed::local_asset_base();
            if let Some(url) = update_policy::download_url(&target, update_policy::current_platform(), local_base.as_deref()) {
                let _ = open_card(CardMode::Proactive, None, cx);
                update_install::install(target, url, manual, cx);
                return;
            }
        }
        c::open_url(&manual);
    } else {
        let _ = open_card(CardMode::Proactive, None, cx);
    }
}

/// Opens the compact Update Card in InstallFailed mode so errors are never swallowed silently.
pub fn open_failure_card(target: Option<SemVer>, message: String, manual_url: String, cx: &mut App) {
    let _ = open_card(CardMode::InstallFailed { target, message, manual_url }, None, cx);
}

/// Actionable non-activating warning card for Quick Fix when a Hard update is active:
/// - First press shows the clickable Update Card (never stealing focus on accidental Ctrl×2).
/// - A second Quick Fix press within 5 seconds while the card is open opens the centered GateView
///   so Quick Fix–only users can also update with a single Return press.
pub fn open_quick_fix_card(on_bypass: Option<Rc<dyn Fn(&mut App)>>, cx: &mut App) {
    let now = Instant::now();
    let recent = LAST_QUICK_FIX_BLOCK.with(|t| {
        t.get().is_some_and(|prev| now.saturating_duration_since(prev) <= Duration::from_secs(QUICK_FIX_ESCALATE_SECS))
    });
    if is_card_open() && recent {
        LAST_QUICK_FIX_BLOCK.with(|t| t.set(None));
        close_card(cx);
        open(on_bypass, cx);
        return;
    }
    LAST_QUICK_FIX_BLOCK.with(|t| t.set(Some(now)));
    let _ = open_card(CardMode::QuickFixBlocked, on_bypass, cx);
}

#[cfg(all(test, feature = "tooling"))]
mod tests {
    use super::{ANYWAY, Button, CARD_ROW_GAP, CARD_ROW_LEFT, CARD_ROW_RIGHT, CARD_WIDTH, GateModel, Press};

    /// Return does what the main button says: Download, once Windows has blocked the updater or this copy
    /// can't replace itself; the update otherwise.
    #[test]
    fn return_presses_the_main_button() {
        let window = |kind: &str| GateModel::sample(kind).unwrap();
        assert_eq!(window("blocked").main(), Some(Press::Download));
        for kind in ["required", "unsafe", "failed", "keeps-failing", "fullest", "unsafe-asks-failed"] {
            assert_eq!(window(kind).main(), Some(Press::Update), "{kind}");
        }
        assert_eq!(GateModel { can_replace: false, ..window("failed") }.main(), Some(Press::Download));
        assert_eq!(window("recalled").main(), Some(Press::CheckAgain), "nothing to download yet");
        assert_eq!(window("downloading").main(), None, "a second Return doesn't call it off");
    }

    /// "Fix my text" is a letter longer than what it was called before, and pushed "Update & reopen"
    /// against the card's edge.
    #[test]
    fn three_buttons_fit_the_cards_row() {
        let w = |b: Button| b.compact().width();
        for main in ["Update & reopen", "Download", "Check again"] {
            let left = w(Button::ghost("Not now")) + 6.0 + w(Button::secondary(ANYWAY));
            let row = CARD_ROW_LEFT + left + CARD_ROW_GAP + w(Button::primary(main)) + CARD_ROW_RIGHT;
            assert!(row <= CARD_WIDTH, "{main}: {row}");
        }
    }

    /// Only the main button answered the keyboard: with two ways on, the other needed the pointer. Every
    /// button in the row is reached, each once, whichever way Tab goes, and none that isn't there.
    #[test]
    fn tab_reaches_every_button() {
        for kind in ["required", "failed", "blocked", "looking", "keeps-failing", "fullest", "unsafe-asks", "unsafe-asks-failed", "unsafe", "offline", "by-hand", "downloading", "recalled"] {
            let m = GateModel::sample(kind).unwrap();
            let (left, right) = m.row();
            let drawn = left.len() + right.len();
            for back in [false, true] {
                let (mut on, mut seen) = (None, vec![]);
                for _ in 0..drawn {
                    on = m.next(on, back);
                    seen.push(on.expect(kind));
                }
                assert!(left.iter().chain(&right).all(|p| seen.contains(p)), "{kind}: {seen:?}");
            }
            assert_eq!(m.next(m.next(None, false), true), m.main().or(Some(Press::Quit)), "{kind}: there and back");
        }
        let first = |kind: &str| GateModel::sample(kind).unwrap().next(None, false);
        assert_eq!(first("failed"), Some(Press::Download), "the other way on is one Tab away");
        assert_eq!(first("blocked"), Some(Press::Update));
        assert_eq!(first("downloading"), Some(Press::Cancel));
        // Return twice on Cancel: the update is off, and the second one doesn't start it again.
        let press = |kind: &str, on| { let m = GateModel::sample(kind).unwrap(); crate::interact::pressed_button(&m.order(), on, m.main()) };
        assert_eq!(press("downloading", Some(Press::Cancel)), Some(Press::Cancel));
        assert_eq!(press("required", Some(Press::Cancel)), None);
        assert_eq!(press("required", None), Some(Press::Update));
        // The most urgent kind never offers it, by the keyboard either.
        assert!(!GateModel::sample("unsafe").unwrap().order().contains(&Press::UseAnyway));
    }

    /// The window people got stuck behind has Report this once its update failed, and never before.
    #[test]
    fn a_failed_update_can_be_reported() {
        for kind in ["failed", "blocked", "keeps-failing", "fullest", "unsafe-asks-failed"] {
            assert!(GateModel::sample(kind).unwrap().order().contains(&Press::Report), "{kind}");
        }
        for kind in ["required", "unsafe", "offline", "by-hand", "downloading", "recalled", "looking"] {
            assert!(!GateModel::sample(kind).unwrap().order().contains(&Press::Report), "{kind}");
        }
    }

    /// What went wrong is said, until Check again has something newer to say.
    #[test]
    fn the_window_says_what_went_wrong() {
        let failed = GateModel::sample("failed").unwrap();
        assert_eq!(failed.recovery_note().as_deref(), Some(crate::update_install::NOT_READY));
        let asked = GateModel { check_note: Some(super::STILL_NEEDED.into()), ..failed };
        assert_eq!(asked.recovery_note().as_deref(), Some(super::STILL_NEEDED));
        // Connected again and downloading, it no longer says to connect.
        let offline = GateModel::sample("offline").unwrap();
        assert!(offline.recovery_note().unwrap().contains("offline"));
        assert_eq!(GateModel { install_phase: GateModel::sample("downloading").unwrap().install_phase, ..offline }.recovery_note(), None);
        // A copy that can't replace itself still says what to do about it.
        let stuck = GateModel { can_replace: false, ..asked };
        let note = stuck.recovery_note().unwrap();
        assert!(note.starts_with(super::STILL_NEEDED) && note.contains("put it in Applications"), "{note}");
    }
}
