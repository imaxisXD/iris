//! Settings › Shortcuts: **Try Bench** — a live, interactive desktop stage where you feel your
//! keys land and see Iris answer, paired with two taped `"you press"` scraps that record
//! **Keys together**, **Tap twice**, or **Hold** triggers; followed by the keys inside the panel.

use std::rc::Rc;
use std::time::Instant;

use gpui::{Div, InteractiveElement, IntoElement, ParentElement, Role, StatefulInteractiveElement, Styled, div};

use crate::controls::{self as c, Button};
use crate::hotkey::{Action, RecorderSignal};
use crate::interact::{self as live, Act, Live, act};
use crate::live_settings::MOMENT;
use crate::pages::in_the_panel;
use crate::pages::notes::{self, Cap};
use crate::panel_keys;
use crate::keycap::{Face as KeyFace, labeled as labeled_keycap_face, labeled_w};
use crate::parts::*;
use crate::pen::{self, Pen};
use crate::rig::{self, RigClock};
use crate::riso::{self, Plate, col, hue, ink, over};
use crate::settings::{Ctx, Values};
use crate::store::{KeyCombo, Trigger, carbon};
use crate::toast::{self, Message, faint_line, paper_shadow};
use crate::keys::Problem;

/// `HotkeyCenter.Action` raw values.
pub const ACTION_OPEN: i64 = 1;
pub const ACTION_QUICK_FIX: i64 = 2;

/// Default practice text in Try Bench's app window (short and distinct from setup's draft).
pub const BENCH_DRAFT: &str = "lets meet tommorow at 3";
pub const BENCH_FIXED: &str = "Let's meet tomorrow at 3.";

/// Fixed height of every `"you press"` scrap across all states (rest, listening, error, warn,
/// nudge, off) so switching states never shifts the scraps or pushes Section 02.
const SCRAP_H: f32 = 148.0;
/// Where a scrap's buttons stand, Change at the left and Try at the right.
const BUTTONS_Y: f32 = 110.0;

/// Which key is being recorded: one of the two shortcuts for everywhere (`ACTION_OPEN`,
/// `ACTION_QUICK_FIX`), or a key inside the panel (`pages::in_the_panel`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Everywhere(i64),
    Panel(panel_keys::Action),
}

/// `Fields::keys`: a keyboard each for the two scraps, and one for the panel's list, where only one row
/// listens at a time.
pub const PANEL_KEYBOARD: usize = 2;

/// The recorder's live state: which key is listening, currently held modifiers,
/// the keys last attempted (so error & warning states show the keys they're talking about),
/// any validation problem, and a warned trigger awaiting `Use anyway` or `Swap`.
#[derive(Clone, Debug, PartialEq)]
pub struct Recording {
    pub slot: Slot,
    pub listening: bool,
    pub held_mods: u32,
    pub attempted: Option<Trigger>,
    pub problem: Option<Problem>,
    pub pending: Option<Trigger>,
    /// The new key of one of the panel's actions, saved already and shown for a moment (`land`).
    pub landed: Option<Landed>,
    /// Since when it's as it is: waiting for a key, refusing one, or showing the new one.
    pub at: Instant,
}

/// A key somebody just gave one of the panel's actions, and the one it had.
#[derive(Clone, Debug, PartialEq)]
pub struct Landed {
    pub key: KeyCombo,
    pub was: Option<KeyCombo>,
}

impl Recording {
    /// Waiting for a key, nothing pressed yet.
    pub fn of(slot: Slot) -> Recording {
        Recording { slot, listening: true, held_mods: 0, attempted: None, problem: None, pending: None, landed: None, at: Instant::now() }
    }

    /// The key last pressed, when it was one and not a tap or a hold.
    pub fn tried(&self) -> Option<KeyCombo> {
        match self.attempted {
            Some(Trigger::Keys(k)) => Some(k),
            _ => None,
        }
    }

    /// Whether the slip shows an empty key, with a line blinking in it as in a box to type in.
    pub fn blinks(&self) -> bool {
        matches!(self.slot, Slot::Panel(_)) && self.held_mods == 0 && self.problem.is_none() && self.landed.is_none()
    }

    pub fn caret_is_on(&self, now: Instant) -> bool {
        (now.duration_since(self.at).as_millis() as u64 / crate::text_field::BLINK_MS).is_multiple_of(2)
    }
}

/// Try Bench's interactive stage state (kept in `MOMENT.bench`, never persisted to disk).
#[derive(Clone, Debug)]
pub struct BenchState {
    pub panel_open: bool,
    pub fixed: bool,
    pub toast: bool,
    pub custom_fixed: Option<String>,
    pub fixed_words: usize,
    pub note_text: String,
    pub note_red: bool,
    pub fumble_count: u8,
    pub fumble_nudge: bool,
    pub flower_started: Option<Instant>,
    pub flower_replaced: Option<Instant>,
    /// Deterministic flower timestamp for headless snapshots (none when live).
    pub flower_snap_t: Option<f64>,
    pub flower_snap_replaced: bool,
}

impl Default for BenchState {
    fn default() -> Self {
        Self {
            panel_open: false,
            fixed: false,
            toast: false,
            custom_fixed: None,
            fixed_words: 2,
            note_text: "try it here".into(),
            note_red: false,
            fumble_count: 0,
            fumble_nudge: false,
            flower_started: None,
            flower_replaced: None,
            flower_snap_t: None,
            flower_snap_replaced: false,
        }
    }
}

impl BenchState {
    /// True while the stage's flower rig is mid-bloom or mid-stamp (stops once settled).
    pub fn flower_active(&self) -> bool {
        if self.flower_snap_t.is_some() {
            return false;
        }
        if let Some(rep) = self.flower_replaced {
            return rep.elapsed().as_secs_f64() < 1.25;
        }
        if let Some(start) = self.flower_started {
            return start.elapsed().as_secs_f64() < 2.2;
        }
        false
    }

    fn flower_visible(&self) -> bool {
        self.panel_open || self.toast || self.flower_snap_t.is_some()
            || self.flower_replaced.is_some_and(|r| r.elapsed().as_secs_f64() < 1.15)
    }

    fn rig_clock(&self, reduce_motion: bool) -> RigClock {
        if let Some(t) = self.flower_snap_t {
            return RigClock {
                now: 1000.0 + t,
                arrived: Some(1000.0),
                bloomed: Some(1000.2),
                wilted: self.flower_snap_replaced.then_some(1000.0 + (t - 0.15).max(0.0)),
                full: false,
                replaced: true,
                bloom_open: None,
            };
        }
        let elapsed = if reduce_motion {
            1.4
        } else {
            self.flower_started.map_or(1.4, |s| s.elapsed().as_secs_f64())
        };
        let wilted = self.flower_replaced.map(|r| {
            let since_start = self.flower_started.map_or(1.0, |s| r.saturating_duration_since(s).as_secs_f64());
            1000.0 + since_start
        });
        RigClock {
            now: 1000.0 + elapsed,
            arrived: Some(1000.0),
            bloomed: Some(1000.22),
            wilted,
            full: false,
            replaced: true,
            bloom_open: None,
        }
    }
}

/// Whether a scrap or a key of the panel's is actively listening (blocks stage routing).
pub fn is_recording() -> bool {
    MOMENT.with(|m| m.borrow().recording.as_ref().is_some_and(|r| r.listening))
}

/// Fixes either the default sample or custom text typed into Try Bench's practice box, returning
/// `(fixed_text, is_default, changed_words)` with newlines collapsed so single-line wells stay neat.
fn fix_sample(raw: &str) -> (String, bool, usize) {
    let flat: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = flat.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case(BENCH_DRAFT) || trimmed == BENCH_FIXED {
        return (BENCH_FIXED.into(), true, 2);
    }
    // Replace only whole words (preserving leading/trailing punctuation) so substrings inside
    // words like "him" or "vacant" are never corrupted into "hI'm" or "vacan't".
    let words: Vec<String> = trimmed
        .split(' ')
        .map(|tok| {
            let lead_end = tok.find(|c: char| c.is_alphanumeric()).unwrap_or(tok.len());
            let tail_start = tok.rfind(|c: char| c.is_alphanumeric()).map_or(lead_end, |i| i + tok[i..].chars().next().map_or(0, char::len_utf8));
            if lead_end >= tail_start {
                return tok.to_string();
            }
            let (lead, core, tail) = (&tok[..lead_end], &tok[lead_end..tail_start], &tok[tail_start..]);
            let fixed = match core {
                "lets" | "Lets" => "Let's",
                "tommorow" => "tomorrow",
                "Tommorow" => "Tomorrow",
                "teh" => "the",
                "Teh" => "The",
                "dont" => "don't",
                "Dont" => "Don't",
                "cant" => "can't",
                "Cant" => "Can't",
                "im" | "Im" => "I'm",
                "i" => "I",
                _ => core,
            };
            format!("{lead}{fixed}{tail}")
        })
        .collect();
    let mut out = words.join(" ");
    if let Some(first) = out.chars().next()
        && first.is_ascii_lowercase()
    {
        let mut chars = out.chars();
        if let Some(c) = chars.next() {
            out = format!("{}{}", c.to_ascii_uppercase(), chars.as_str());
        }
    }
    if !out.ends_with(['.', '!', '?']) {
        out.push('.');
    }
    let changed = trimmed
        .split_whitespace()
        .zip(out.split_whitespace())
        .filter(|(a, b)| a != b)
        .count()
        .max(1);
    (out, false, changed)
}

/// Truncates `text` on grapheme boundaries to fit within `max_w` points at `font_size` (Martian Mono),
/// accounting for wide emoji/CJK glyphs so long user text or URLs never escape the mini panel or practice well.
fn fit_single_line(text: &str, max_w: f32, font_size: f32) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    let adv = mono_w("M", font_size, 0.0).max(font_size * 0.6);
    let grapheme_w = |g: &str| -> f32 {
        let Some(first) = g.chars().next() else { return 0.0 };
        let u = first as u32;
        if g.len() == 1 && first.is_ascii() {
            adv
        } else if u >= 0x1F000 || ('\u{2E80}'..='\u{9FFF}').contains(&first) || g.contains('\u{200D}') || g.contains('\u{FE0F}') {
            adv * 1.85
        } else {
            adv * 1.1
        }
    };
    let total: f32 = text.graphemes(true).map(grapheme_w).sum();
    if total <= max_w {
        return text.to_string();
    }
    let budget = (max_w - adv * 1.3).max(adv * 2.0);
    let mut out = String::new();
    let mut w = 0.0;
    for g in text.graphemes(true) {
        let gw = grapheme_w(g);
        if w + gw > budget {
            break;
        }
        out.push_str(g);
        w += gw;
    }
    let trimmed = out.trim_end();
    format!("{trimmed}…")
}

/// Runs Open Iris or Quick Fix directly on Try Bench's stage (called by the global stage router
/// or the scrap's `Try` button).
pub fn trigger_bench(action: Action, field: Option<&gpui::Entity<crate::text_field::TextField>>, cx: &mut gpui::App) {
    let current_text = field.map(|f| f.read(cx).content.clone()).unwrap_or_else(|| BENCH_DRAFT.into());
    let (fixed_text, is_default, fixed_words) = fix_sample(&current_text);
    match action {
        Action::Open => {
            MOMENT.with(|m| {
                let b = &mut m.borrow_mut().bench;
                b.panel_open = true;
                b.toast = false;
                b.fixed = false;
                b.custom_fixed = (!is_default).then_some(fixed_text);
                b.fixed_words = fixed_words;
                b.note_red = false;
                b.fumble_count = 0;
                b.fumble_nudge = false;
                b.flower_started = Some(Instant::now());
                b.flower_replaced = None;
                b.flower_snap_t = None;
            });
        }
        Action::QuickFix => {
            if let Some(f) = field {
                crate::text_field::set_text(f, &fixed_text, cx);
            }
            MOMENT.with(|m| {
                let b = &mut m.borrow_mut().bench;
                b.panel_open = false;
                b.fixed = true;
                b.toast = true;
                b.custom_fixed = (!is_default).then_some(fixed_text);
                b.fixed_words = fixed_words;
                b.note_red = false;
                b.fumble_count = 0;
                b.fumble_nudge = false;
                b.flower_started = Some(Instant::now());
                b.flower_replaced = None;
                b.flower_snap_t = None;
            });
        }
    }
}

/// Accepts the mini panel's Replace action on Try Bench.
pub fn replace_bench(field: Option<&gpui::Entity<crate::text_field::TextField>>, cx: &mut gpui::App) {
    let target = MOMENT.with(|m| m.borrow().bench.custom_fixed.clone()).unwrap_or_else(|| BENCH_FIXED.into());
    if let Some(f) = field {
        crate::text_field::set_text(f, &target, cx);
    }
    MOMENT.with(|m| {
        let b = &mut m.borrow_mut().bench;
        b.panel_open = false;
        b.fixed = true;
        b.toast = false;
        b.note_text = "replaced. feels good".into();
        b.note_red = false;
        b.flower_replaced = Some(Instant::now());
        b.flower_snap_t = None;
    });
}

/// Resets Try Bench's practice box back to `"lets meet tommorow at 3"`.
pub fn reset_bench(field: Option<&gpui::Entity<crate::text_field::TextField>>, cx: &mut gpui::App) {
    if let Some(f) = field {
        crate::text_field::set_text(f, BENCH_DRAFT, cx);
    }
    MOMENT.with(|m| {
        m.borrow_mut().bench = BenchState::default();
    });
}

/// The page's sections, `w` points wide.
pub fn content(v: &Values, w: f32, cx: &Ctx) -> Vec<Div> {
    let s = cx.scale;

    // 01: Shortcuts — Try Bench + two scraps, then how to undo a Replace and Restore shortcuts.
    let d = crate::store::Settings::default();
    let changed = v.open_shortcut != d.open_shortcut || v.quick_fix != d.quick_fix_shortcut;
    let bench_entity = v.fields.as_ref().map(|f| f.bench.entity.clone());
    let restore = act(move |window, cx| {
        let d = crate::store::Settings::default();
        crate::app::change(|st| {
            st.open_shortcut = d.open_shortcut;
            st.quick_fix_shortcut = d.quick_fix_shortcut;
        });
        stop(None);
        MOMENT.with(|m| m.borrow_mut().recording = None);
        reset_bench(bench_entity.as_ref(), cx);
        crate::hotkey::refresh();
        window.refresh();
    });
    // Under the two it restores, and only once one of them isn't as it came: beside the title it was
    // printed over the corner's ghost word. "Restore defaults" is the next section's, just below.
    let restore = changed.then(|| c::button(&Button::secondary("Restore shortcuts").compact(), s, restore).0);

    let bench_body = try_bench(v, w, restore, s);

    vec![
        section(
            Some(1),
            "Shortcuts",
            Some("They work in any app."),
            None,
            Some(bench_body),
            w,
            s,
        ),
        in_the_panel::content(v, w, cx),
    ]
}

// MARK: - Try Bench

fn try_bench(v: &Values, w: f32, restore: Option<gpui::AnyElement>, scale: f32) -> Div {
    let narrow = w < 520.0;
    let stage_h: f32 = if narrow { 286.0 } else { 318.0 };
    let overlap: f32 = 16.0;

    let stage = bench_stage(v, w, stage_h, narrow, scale);

    // Two overlapping "you press" paper scraps below the sky stage, always fixed at SCRAP_H so
    // switching between rest, listening, error, warn, or nudge never shifts the page.
    let scrap_w = if narrow { w } else { (w - 16.0) / 2.0 };
    let open_scrap = scrap(v, ACTION_OPEN, "open iris", scrap_w, 711, scale);
    let quick_scrap = scrap(v, ACTION_QUICK_FIX, "quick fix", scrap_w, 733, scale);

    let (scraps_el, scraps_h) = if narrow {
        let gap = 18.0;
        let el = column().w(z(w)).gap(z(gap)).child(open_scrap).child(quick_scrap);
        (el, SCRAP_H * 2.0 + gap)
    } else {
        let el = row().w(z(w)).gap(z(16.0)).items_start().child(open_scrap).child(quick_scrap);
        (el, SCRAP_H)
    };

    let total_h = stage_h - overlap + scraps_h;
    let deck = sized(w, total_h)
        .child(at(stage, 0.0, 0.0))
        .child(at(scraps_el, 0.0, stage_h - overlap));

    // Footer below the scraps: ⌘ Z undoes a Replace, and Restore shortcuts at the right.
    let foot = row().w(z(w)).h(z(26.0)).items_center().justify_between();
    let undo_caps = crate::keys::command("Z");
    let undo_line = undo_caps.iter().fold(row().gap(z(4.0)).items_center(), |r, k| r.child(keycap(k, scale)))
        .child(t("undoes a Replace.", caption(), hue::I10))
        .id("settings-undo-keys")
        .aria_label(format!("{} Z undoes a Replace.", crate::keys::spoken_cap(&undo_caps[0])));
    let foot = foot.child(undo_line).children(restore);

    let mut page = column().w(z(w)).gap(z(12.0));
    // If something else answers to a shortcut (matches the menu bar slip's "Change shortcut…"
    // warning), put the explanation right above Try Bench so it is visible immediately without
    // scrolling. The shortcut's own card says it too (`trouble_with`), for whoever has scrolled.
    for c in v.conflicts.into_iter().flatten() {
        let keys = crate::keys::trigger_inline(c.trigger);
        let card = if c.action == Action::Open { "open iris" } else { "quick fix" };
        let msg = match c.by {
            crate::hotkey::Holder::App => format!("Another app uses {keys}, so it does nothing in Iris. Click {card} below to pick another."),
            crate::hotkey::Holder::System => format!("macOS uses {keys} for something else, so it may not reach Iris. Click {card} below to pick another."),
        };
        page = page.child(
            para_out(&msg, caption(), hue::RED_TEXT, w)
                .id(format!("settings-shortcut-taken-{card}"))
                .role(Role::Label)
                .aria_label(msg.clone()),
        );
    }
    // If Tap twice or Hold is chosen (for either Open Iris or Quick Fix) and macOS isn't
    // delivering global modifier/key events yet, explain clearly above Try Bench with the exact
    // next step right beside it.
    if [ACTION_OPEN, ACTION_QUICK_FIX].into_iter().any(|a| not_listening(v, a)) {
        let (msg, action_btn): (&str, Option<(&str, &str, Act)>) = match v.listener_status {
            // Any Mac. 27.3 lets them through at once, though it says Iris has to quit first; older
            // ones aren't known to, so reopening stays as the last resort.
            crate::hotkey::ListenerStatus::NeedsInputMonitoring => (
                "Tapping twice and holding don't reach Iris yet. Turn on Iris under Input Monitoring in System Settings. If Iris isn't listed, press + and choose it from Applications. If this message stays after that, quit and reopen Iris.",
                Some(("Open System Settings", "shortcuts-open-input-monitoring", act(|_, _| crate::hotkey::open_input_monitoring()))),
            ),
            crate::hotkey::ListenerStatus::NeedsRelaunch => (
                "Tapping twice and holding need Iris to reopen before macOS lets them through.",
                Some(("Reopen Iris", "shortcuts-reopen-iris", act(|_, cx| crate::live_setup::relaunch(cx)))),
            ),
            // Windows only, where Iris tries again every few seconds (`hotkey::win`).
            crate::hotkey::ListenerStatus::Unavailable => (
                "Tapping twice and holding don't reach Iris yet. Iris keeps trying. If this message stays, quit and reopen Iris, or pick keys pressed together instead.",
                None,
            ),
            crate::hotkey::ListenerStatus::NeedsAccessibility | crate::hotkey::ListenerStatus::Ready => (
                "Tap twice and hold need Iris's permission from setup.",
                Some(("Open setup", "shortcuts-open-setup", act(|_, cx| crate::live_setup::show(cx)))),
            ),
        };
        let perm = if let Some((btn_label, btn_id, on_click)) = action_btn {
            let (btn, btn_w) = c::button(&Button::secondary(btn_label).compact().id(btn_id), scale, on_click);
            let text_w = (w - btn_w - 12.0).max(160.0);
            row().w(z(w)).gap(z(12.0)).items_center().justify_between()
                .id("settings-listener-blocked")
                .child(para_out(msg, caption(), hue::WARN_TEXT, text_w).id("settings-listener-blocked-msg").role(Role::Label).aria_label(msg))
                .child(div().flex_none().child(btn))
        } else {
            row().w(z(w))
                .id("settings-listener-blocked")
                .child(para_out(msg, caption(), hue::WARN_TEXT, w).id("settings-listener-blocked-msg").role(Role::Label).aria_label(msg))
        };
        page = page.child(perm);
    }
    page.child(deck).child(foot)
}

/// The sky desktop stage: printed sky plate, pale icons/Dock (or Windows taskbar), pen-drawn
/// Messages window with practice box, the page's ONE blooming FlowerRig, mini Iris panel or real
/// ToastView, HandNote, and paper-chip `Start over`.
fn bench_stage(v: &Values, w: f32, h: f32, narrow: bool, scale: f32) -> Div {
    // Only draw side desktop icons when there's comfortable sky outside the 392pt Messages window
    // (icons span 14..76pt from each edge; w >= 580 gives >= 94pt margins on both sides).
    let icons = w >= 580.0;
    let win_taskbar = !crate::keys::is_mac();
    let live = live::get();
    let still = v.light_mode || live.as_ref().is_some_and(|l| l.reduce_motion) || crate::live_slip::reduce_motion();

    // Interruptible continuous transitions (Iris's DS.easeOut = cubic-bezier(0.23, 1, 0.32, 1)).
    // Keyboard capture stays 100% instantaneous; only occasional stage feedback animates.
    let track = |id: &str, on: bool, enter_s: f32| -> f32 {
        let target = if on { 1.0 } else { 0.0 };
        match &live {
            Some(l) => {
                let curve = if still || !on { crate::interact::Curve::FAST } else { crate::interact::Curve::Ease(enter_s) };
                l.track(id, target, curve)
            }
            None => target,
        }
    };
    let panel_p = track("bench-panel", v.bench.panel_open, 0.20);
    let toast_p = track("bench-toast", v.bench.toast, 0.22);
    let show_reset = v.bench.panel_open || v.bench.fixed || v.bench.toast;
    let reset_p = track("bench-reset-btn", show_reset, 0.15);
    let mark0_p = track("bench-mark-0", v.bench.fixed, 0.18);
    // On DS.easeOut (0.23, 1, 0.32, 1) over 180ms, 0.72 lands at ~45ms (center of 30–80ms stagger).
    let mark1_target = v.bench.fixed && (still || mark0_p > 0.72);
    let mark1_p = track("bench-mark-1", mark1_target, 0.18);

    let mut stage = sized(w, h)
        .child(at(printed(w, h, &notes::desk_plate(w, h, icons, true, win_taskbar, scale)), 0.0, 0.0))
        .child(at(notes::backdrop_words_at(w, h, icons, true, win_taskbar), 0.0, 0.0));

    // App window placement: centered symmetrically at both 612 and 423, room above for HandNote/panel and left for the iris.
    let win_w: f32 = if narrow { 342.0 } else { 392.0 };
    let win_h: f32 = 128.0;
    let win_x: f32 = (w - win_w) / 2.0;
    let win_y: f32 = if narrow { 86.0 } else { 98.0 };

    // HandNote + curved arrow above the window (fades cleanly out while panel/toast occupies stage).
    let note_vis = (1.0 - panel_p.max(toast_p)).clamp(0.0, 1.0);
    if note_vis > 0.01 {
        let note_col = if v.bench.note_red { hue::RED_TEXT } else { hue::I12 };
        let note_size = if narrow { 16.5 } else { 18.0 };
        let note_h = line_box(note_size, BRUSH_LINE);
        let note_x = if narrow { 16.0 } else { win_x + 4.0 };
        let note_y = if narrow { 16.0 } else { 22.0 };
        let max_note_w = (w - note_x - 36.0).max(160.0);
        let note_label = if brush_w(&v.bench.note_text, note_size) > max_note_w {
            "that's not it — try the keys below".to_string()
        } else {
            v.bench.note_text.clone()
        };
        let arrow = sized(22.0, 16.0).child(drawn(22.0, 16.0, pen::hand_arrow_down(22.0, 16.0), Some(1.6), col(hue::I12)));
        let note_row = row().gap(z(6.0)).items_center()
            .child(t(note_label, toast::brush_line(note_size, note_h), note_col))
            .child(div().mt(z(4.0)).child(arrow))
            .opacity(note_vis);
        stage = stage.child(at(note_row, note_x, note_y));
    }

    // Printed paper-chip "Start over" reset button right above the panel/window (no arrow so it never reads as BackButton).
    if reset_p > 0.01 {
        let bench_entity = v.fields.as_ref().map(|f| f.bench.entity.clone());
        let again_act = if show_reset {
            act(move |window, cx| {
                reset_bench(bench_entity.as_ref(), cx);
                window.refresh();
            })
        } else {
            act(|_, _| {})
        };
        let (again_el, again_w) = c::button(&Button::secondary("Start over").compact().id("bench-again"), scale, again_act);
        let y_rest = win_y - 34.0;
        let y_panel = if narrow { 22.0 } else { 32.0 };
        let again_y = if still {
            if v.bench.panel_open { y_panel } else { y_rest }
        } else {
            y_rest + (y_panel - y_rest) * panel_p
        };
        stage = stage.child(at(div().opacity(reset_p).child(again_el), win_x + win_w - again_w, again_y));
    }

    // Pen-drawn app window with the practice text box.
    let (win_el, box_rel_x, box_rel_y, box_w) = bench_window(v, win_w, win_h, (1.0 - toast_p).clamp(0.0, 1.0), mark0_p, mark1_p, scale);
    stage = stage.child(at(win_el, win_x, win_y));

    let box_stage_x = win_x + box_rel_x;
    let box_stage_y = win_y + box_rel_y;

    // The page's ONE flower (`FlowerRig` drawn via `rig::draw_rig_at`) standing on the practice box's left edge.
    if v.bench.flower_visible() {
        let flower = bench_flower(&v.bench, still, scale);
        let fk = BENCH_FLOWER_SIZE / 92.0;
        let foot_x = box_stage_x - if narrow { 20.0 } else { 32.0 };
        let foot_y = box_stage_y + 4.0;
        stage = stage.child(at(flower, foot_x - 90.0 * fk, foot_y - 166.0 * fk));
    }

    // Mini Iris answer panel floating right above the practice box (rises 10pt from the box on enter,
    // returns symmetrically on exit; opacity-only under Reduce Motion / Light Mode).
    if panel_p > 0.01 {
        let panel_w = box_w;
        let panel_h = 80.0;
        let panel_y = (box_stage_y - 8.0 - panel_h).max(46.0);
        let dy = if still { 0.0 } else { (1.0 - panel_p) * 10.0 };
        let answer_text = v.bench.custom_fixed.as_deref().unwrap_or(BENCH_FIXED);
        let bench_entity = v.fields.as_ref().map(|f| f.bench.entity.clone());
        let replace_act = if v.bench.panel_open {
            act(move |window, cx| {
                replace_bench(bench_entity.as_ref(), cx);
                window.refresh();
            })
        } else {
            act(|_, _| {})
        };
        stage = stage.child(at(mini_panel(answer_text, v.bench.fixed_words, &v.panel_keys.chip(panel_keys::Action::Replace), panel_w, panel_h, scale, replace_act).opacity(panel_p), box_stage_x, panel_y + dy));
    }

    // Real ToastView landing cleanly right above the text box INSIDE the Messages window (rises 8pt
    // from the text box on enter, returns symmetrically on exit; opacity-only under Reduce Motion).
    if toast_p > 0.01 {
        let msg = Message::fixed(v.bench.fixed_words, v.notes[1]);
        let (sw, sh) = toast::size(&msg);
        let k = if narrow { 0.66 } else { 0.72 };
        let slip = with_zoom(k, || sized(sw, sh).child(at(toast::toast(&msg, scale), 0.0, 0.0)));
        let tx = (box_stage_x + box_w - sw * k).max(box_stage_x);
        let ty = (box_stage_y - sh * k - 5.0).max(win_y + 27.0);
        let dy = if still { 0.0 } else { (1.0 - toast_p) * 8.0 };
        stage = stage.child(at(slip.opacity(toast_p), tx, ty + dy));
    }

    // Hand-drawn outer border of the sky stage.
    stage.child(at(faint_line("bench-stage-edge", &pen::hand_rect(64, 0.5, 2.0, false, 0.0, 0.0, w, h), w, h, 1.2, hue::I12, 0.7, scale), 0.0, 0.0))
}

const BENCH_FLOWER_SIZE: f32 = 54.0;

/// Renders Iris's real `FlowerRig` (`rig.rs`) at mini-stage size (`54pt`), caching snapshots and
/// streaming live bloom/stamp frames through `riso::frame_image`.
fn bench_flower(bench: &BenchState, still: bool, scale: f32) -> Div {
    let fk = BENCH_FLOWER_SIZE / 92.0;
    let (w, h) = (180.0 * fk, 200.0 * fk);
    let clock = bench.rig_clock(still);
    let img = if bench.flower_snap_t.is_some() || still || !bench.flower_active() {
        let plate = Plate { w, h, scale };
        let key = format!("bench-flower-{:.2}-{}", clock.now - 1000.0, clock.wilted.is_some());
        riso::cached(key, &plate, || {
            let (pw, ph) = plate.px();
            rig::draw_rig_at(&clock, BENCH_FLOWER_SIZE, scale, pw, ph, 0.0, 0.0)
        })
    } else {
        let (pw, ph) = ((w * scale).ceil() as u32, (h * scale).ceil() as u32);
        riso::frame_image(pw, ph, rig::draw_rig_at(&clock, BENCH_FLOWER_SIZE, scale, pw, ph, 0.0, 0.0))
    };
    sized(w, h).child(printed(w, h, &img))
}

/// The pen-drawn app window inside the sky stage, returning `(element, box_x, box_y, box_w)`.
fn bench_window(v: &Values, w: f32, h: f32, bubble_opacity: f32, mark0_p: f32, mark1_p: f32, scale: f32) -> (Div, f32, f32, f32) {
    let mut win = paper_shadow(sized(w, h), w, h, 14.0, 8.0, 0.17)
        .child(at(hand_fill(51, 0.5, w, h, col(hue::I1)), 0.0, 0.0));

    let title = "Messages";
    if crate::keys::is_mac() {
        for i in 0..3 {
            win = win.child(at(
                drawn(9.0, 9.0, pen::hand_ellipse(30 + i, 0.3, 9.0, 9.0), Some(1.1), over(hue::I12, 0.6, hue::I1)),
                10.0 + i as f32 * 14.0,
                7.5,
            ));
        }
        win = win.child(at(t(title, caption(), hue::I10), 58.0, (24.0 - 11.0 * MONO_LINE) / 2.0));
    } else {
        win = win.child(at(t(title, caption(), hue::I10), 10.0, (24.0 - 11.0 * MONO_LINE) / 2.0));
        // Minimal pen-drawn Windows title-bar controls on the right.
        let chrome_col = over(hue::I12, 0.55, hue::I1);
        let mut min_p = Pen::new();
        min_p.m(0.5, 4.5);
        min_p.l(7.5, 4.5);
        let max_p = Pen::poly(&[[0.5, 0.5], [7.5, 0.5], [7.5, 7.5], [0.5, 7.5]]);
        let mut x_p = Pen::new();
        x_p.m(1.0, 1.0);
        x_p.l(7.0, 7.0);
        x_p.m(7.0, 1.0);
        x_p.l(1.0, 7.0);
        win = win
            .child(at(drawn(8.0, 8.0, min_p, Some(1.1), chrome_col), w - 46.0, 8.0))
            .child(at(drawn(8.0, 8.0, max_p, Some(1.1), chrome_col), w - 32.0, 8.0))
            .child(at(drawn(8.0, 8.0, x_p, Some(1.1), chrome_col), w - 18.0, 8.0));
    }
    win = win.child(at(pen_rule(8, w, over(hue::I12, 0.3, hue::I1), 1.0), 0.0, 24.0));

    // Incoming chat message bubble (fades smoothly out while Quick Fix's toast occupies that spot).
    let by = 33.0;
    let bh_bubble = 25.0;
    if bubble_opacity > 0.01 {
        let bubble_text = "Sam: Still on for tomorrow?";
        let bubble_w = (mono_w(bubble_text, 11.0, 0.0) + 18.0).min(w - 20.0);
        let bubble = sized(bubble_w, bh_bubble)
            .child(at(hand_fill(9, 0.5, bubble_w, bh_bubble, col(hue::GROUND)), 0.0, 0.0))
            .child(at(t(bubble_text, caption(), hue::I11), 9.0, (bh_bubble - 11.0 * MONO_LINE) / 2.0))
            .opacity(bubble_opacity);
        win = win.child(at(bubble, 10.0, by));
    }

    // Practice text well.
    let (bx, boxy, bw, bh) = (10.0, by + bh_bubble + 10.0, w - 20.0, 42.0);
    let focused = v.fields.as_ref().is_some_and(|f| f.bench.focused);
    let mut well = sized(bw, bh)
        .child(at(hand_fill(41, 0.5, bw, bh, col(ink::PAPER)), 0.0, 0.0))
        .child(at(
            faint_line("bench-well", &pen::hand_rect(43, 0.5, 2.0, false, 0.0, 0.0, bw, bh), bw, bh, if focused { 1.3 } else { 1.05 }, hue::I12, if focused { 0.85 } else { 0.62 }, scale),
            0.0,
            0.0,
        ));

    if v.bench.fixed {
        let max_text_w = bw - 20.0;
        let fixed_el = if let Some(custom) = &v.bench.custom_fixed {
            let shown = fit_single_line(custom, max_text_w, 13.5);
            let sw = mono_w(&shown, 13.5, 0.0).min(max_text_w);
            let (mk, pad) = marker_swipe(sw + 4.0, 7.0, 11, -0.8, scale);
            sized(max_text_w, 22.0).overflow_hidden()
                .child(at(mk.opacity(mark0_p), -2.0, 13.0 - pad))
                .child(at(t(shown, subtitle(), hue::I12), 0.0, (22.0 - 13.5 * MONO_LINE) / 2.0))
        } else {
            let mark_word = |word: &str, seed: i64, mp: f32| {
                let ww = mono_w(word, 13.5, 0.0);
                let (mk, pad) = marker_swipe(ww + 4.0, 7.0, seed, -0.8, scale);
                sized(ww, 22.0)
                    .child(at(mk.opacity(mp), -2.0, 13.0 - pad))
                    .child(at(t(word, subtitle(), hue::I12), 0.0, (22.0 - 13.5 * MONO_LINE) / 2.0))
            };
            row().items_center()
                .child(mark_word("Let's", 11, mark0_p))
                .child(t(" meet ", subtitle(), hue::I11))
                .child(mark_word("tomorrow", 17, mark1_p))
                .child(t(" at 3.", subtitle(), hue::I11))
        };
        let bench_entity = v.fields.as_ref().map(|f| f.bench.entity.clone());
        let fixed_row = div()
            .id("try-bench-fixed")
            .role(Role::Label)
            .aria_label("Practice text fixed. Click to edit again.")
            .on_click(move |_, window, cx| {
                reset_bench(bench_entity.as_ref(), cx);
                window.refresh();
            })
            .child(fixed_el);
        well = well.child(at(fixed_row, 10.0, (bh - 22.0) / 2.0));
    } else if let Some(fields) = &v.fields {
        let bench_ent_submit = fields.bench.entity.clone();
        let bench_ent_key = fields.bench.entity.clone();
        let submit = act(move |window, cx| {
            let panel_open = MOMENT.with(|m| m.borrow().bench.panel_open);
            if panel_open {
                replace_bench(Some(&bench_ent_submit), cx);
                window.refresh();
            }
        });
        let cancel = act(|window, cx| {
            let was_open = MOMENT.with(|m| {
                let b = &mut m.borrow_mut().bench;
                let was = b.panel_open;
                b.panel_open = false;
                was
            });
            if was_open {
                window.refresh();
            } else {
                window.blur(cx);
            }
        });
        let on_key: Rc<dyn Fn(&gpui::KeyDownEvent, &mut gpui::Window, &mut gpui::App)> = Rc::new(move |e, window, cx| {
            // The mini panel's button, by the key it shows, a letter too: with the real panel open, the keys
            // are the panel's. Return goes on working here (`submit`).
            let open = MOMENT.with(|m| m.borrow().bench.panel_open);
            if open && crate::hotkey::pressed(e).and_then(|k| panel_keys::Keymap::now().find(k)).is_some_and(|(a, _)| a == panel_keys::Action::Replace) {
                cx.stop_propagation();
                replace_bench(Some(&bench_ent_key), cx);
                window.refresh();
                return;
            }
            let k = &e.keystroke;
            let m = k.modifiers;
            let has_shortcut_mod = m.control || m.alt || m.platform;
            if !has_shortcut_mod {
                return;
            }
            let cmd_only = (crate::keys::is_mac() && m.platform && !m.control && !m.alt)
                || (!crate::keys::is_mac() && m.control && !m.alt && !m.platform);
            let standard_edit = (cmd_only
                && matches!(k.key.as_str(), "a" | "c" | "v" | "x" | "z" | "w" | "q" | "left" | "right" | "backspace"))
                || (crate::keys::is_mac()
                    && m.alt
                    && !m.platform
                    && !m.control
                    && matches!(k.key.as_str(), "left" | "right" | "backspace" | "delete"));
            if standard_edit {
                return;
            }
            let Some(code) = crate::keys::key_code(&k.key) else { return };
            let mods = mods_from_gpui(m);
            let pressed = Trigger::Keys(KeyCombo { key_code: code, modifiers: mods });
            let settings = crate::app::settings();
            if pressed == settings.open_shortcut {
                cx.stop_propagation();
                trigger_bench(Action::Open, Some(&bench_ent_key), cx);
                window.refresh();
            } else if settings.quick_fix_shortcut == Some(pressed) {
                cx.stop_propagation();
                trigger_bench(Action::QuickFix, Some(&bench_ent_key), cx);
                window.refresh();
            } else {
                cx.stop_propagation();
                let open_str = crate::keys::trigger_inline(settings.open_shortcut);
                let is_chord = matches!(settings.open_shortcut, Trigger::Keys(_));
                MOMENT.with(|mm| {
                    let b = &mut mm.borrow_mut().bench;
                    b.fumble_count = b.fumble_count.saturating_add(1);
                    if b.fumble_count >= 2 && is_chord {
                        b.note_text = "try it here".into();
                        b.note_red = false;
                        b.fumble_nudge = true;
                    } else {
                        b.note_text = format!("that's not it. yours is {open_str}");
                        b.note_red = true;
                    }
                });
                window.refresh();
            }
        });
        well = well.child(at(crate::text_field::bench_input(&fields.bench, "Try your keys here", bw, bh, submit, cancel, on_key), 0.0, 0.0));
    } else {
        let shown = if v.bench.fixed { BENCH_FIXED } else { BENCH_DRAFT };
        well = well.child(at(t(shown, subtitle(), hue::I11), 10.0, (bh - 13.5 * MONO_LINE) / 2.0));
    }

    win = win
        .child(at(well, bx, boxy))
        .child(at(faint_line("bench-window", &pen::hand_rect(52, 0.5, 2.0, false, 0.0, 0.0, w, h), w, h, 1.2, hue::I12, 0.72, scale), 0.0, 0.0));
    (win, bx, boxy, bw)
}

/// The mini paper Iris panel floating above the practice box when Open Iris fires on Try Bench.
fn mini_panel(answer: &str, words: usize, key: &str, w: f32, h: f32, scale: f32, on_replace: Act) -> Div {
    let (btn, _) = c::button(&Button::primary("Replace").key_chip(key).compact().id("bench-replace"), scale, on_replace);
    let max_text_w = w - 24.0;
    let shown = fit_single_line(answer, max_text_w, 13.5);
    let count_line = if words == 1 { "Fix · 1 word".to_string() } else { format!("Fix · {words} words") };
    let inner = column().w(z(max_text_w)).h(z(h - 18.0)).justify_between()
        .child(div().w(z(max_text_w)).overflow_hidden().child(t(shown, subtitle(), hue::I12)))
        .child(
            row().w(z(max_text_w)).items_center().justify_between()
                .child(t(count_line, caption(), hue::I10))
                .child(btn),
        );
    paper_shadow(sized(w, h), w, h, 8.0, 7.0, 0.2)
        .child(at(sized(w, h).bg(col(ink::PAPER)), 0.0, 0.0))
        .child(at(printed(w, h, &riso::grain(w, h, scale, 0.22)), 0.0, 0.0))
        .child(at(hand_outline(627, 0.45, 2.0, w, h, col(hue::I12), 1.2), 0.0, 0.0))
        .child(at(inner, 12.0, 9.0))
}

// MARK: - The two "you press" scraps

/// Why a saved shortcut isn't reaching Iris, as its own card says it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Trouble {
    /// Another app keeps the keys: they're crossed out.
    Taken,
    /// macOS lists the keys as its own: they may still work.
    MacosToo,
    /// It's tapped or held, and the listener isn't running.
    NotListening,
}

impl Trouble {
    fn lead(self) -> &'static str {
        match self {
            Trouble::Taken => "another app uses that",
            Trouble::MacosToo => "macOS uses that too",
            Trouble::NotListening => "not reaching Iris yet",
        }
    }

    fn detail(self) -> &'static str {
        match self {
            Trouble::Taken => "It does nothing in Iris.",
            Trouble::MacosToo => "It may not reach Iris.",
            Trouble::NotListening => "See the top of this page.",
        }
    }
}

fn saved_trigger(v: &Values, action: i64) -> Option<Trigger> {
    if action == ACTION_OPEN { Some(v.open_shortcut) } else { v.quick_fix }
}

fn not_listening(v: &Values, action: i64) -> bool {
    v.listener_status != crate::hotkey::ListenerStatus::Ready && saved_trigger(v, action).is_some_and(Trigger::needs_tap_listener)
}

fn trouble_with(v: &Values, action: i64) -> Option<Trouble> {
    match v.conflicts[(action - 1) as usize].map(|c| c.by) {
        Some(crate::hotkey::Holder::App) => Some(Trouble::Taken),
        Some(crate::hotkey::Holder::System) => Some(Trouble::MacosToo),
        None => not_listening(v, action).then_some(Trouble::NotListening),
    }
}

/// Whether the rail marks this page: one of the shortcuts isn't reaching Iris.
pub fn needs_a_look(v: &Values) -> bool {
    [ACTION_OPEN, ACTION_QUICK_FIX].into_iter().any(|a| trouble_with(v, a).is_some())
}

/// One taped `"you press"` paper scrap overlapping Try Bench's bottom edge, fixed at `SCRAP_H`.
fn scrap(v: &Values, action: i64, tape_title: &'static str, w: f32, seed: i64, scale: f32) -> Div {
    let saved = saved_trigger(v, action);
    let trouble = trouble_with(v, action);
    let slot = Slot::Everywhere(action);
    let rec = v.recording.as_ref().filter(|r| r.slot == slot);
    let is_listening = rec.is_some_and(|r| r.listening);
    let held_mods = rec.map_or(0, |r| r.held_mods);
    let problem = rec.and_then(|r| r.problem.clone());
    let pending = rec.and_then(|r| r.pending);
    let attempted = rec.and_then(|r| r.attempted);
    let is_off = action == ACTION_QUICK_FIX && saved.is_none();
    let show_nudge = action == ACTION_OPEN && v.bench.fumble_nudge && problem.is_none() && !is_listening;

    let h = SCRAP_H;
    let inner_w = w - 28.0;

    // Top visual band (`y = 20..58`): shows the keys this state is actually talking about.
    let center: Div = if let Some(p) = &problem {
        let shown_trig = pending.or(attempted);
        if let Some(trig) = shown_trig {
            if p.is_blocking() {
                crossed_trigger_row(trig, action, inner_w, ink::RED, scale)
            } else {
                trigger_visual(trig, action, inner_w, KeyFace::Rest, scale)
            }
        } else {
            let lh = line_box(20.0, BRUSH_LINE);
            row().h(z(38.0)).items_center().child(t("press your new keys", toast::brush_line(20.0, lh), hue::I12))
        }
    } else if is_listening {
        if held_mods != 0 {
            held_mods_row(held_mods, inner_w, scale)
        } else {
            let lh = line_box(20.0, BRUSH_LINE);
            row().h(z(38.0)).items_center().child(t("press your new keys", toast::brush_line(20.0, lh), hue::I12))
        }
    } else if is_off {
        off_trigger_row(inner_w, scale)
    } else if let Some(trig) = saved {
        if trouble == Some(Trouble::Taken) {
            crossed_trigger_row(trig, action, inner_w, ink::RED, scale)
        } else {
            trigger_visual(trig, action, inner_w, KeyFace::Chosen, scale)
        }
    } else {
        off_trigger_row(inner_w, scale)
    };

    // Optional inner action button overlaid as a sibling above `card` (never nested inside the
    // scrap's `pressable` button, so clicks never bubble into recording mode or nest AXButtons).
    let mut overlay_btn: Option<(gpui::AnyElement, f32, f32)> = None;
    let mut change: Option<Button> = None;

    // Bottom slot (`y = 58..136`, 78pt tall) — every state fits cleanly without resizing the scrap.
    let bottom: Div = if let Some(p) = &problem {
        let blocking = p.is_blocking();
        let lead = p.lead();
        let detail = p.detail();
        let lead_size = 16.5;
        let lead_h = line_box(lead_size, BRUSH_LINE);
        let lead_col = if blocking { hue::RED_TEXT } else { hue::WARN_TEXT };
        let mut head_left = row().gap(z(6.0)).items_center();
        if blocking {
            let q = brush(16.0);
            let qh = line_box(16.0, BRUSH_LINE);
            let qw = brush_w("?", 16.0);
            let mark = sized(19.0, 19.0)
                .child(at(t("?", q, hue::RED_TEXT), (19.0 - qw) / 2.0, (19.0 - qh) / 2.0))
                .child(at(toast::brush_ring(ink::RED, 9 + action, 19.0, 19.0, 1.0, scale), 0.0, 0.0));
            head_left = head_left.child(mark);
        }
        head_left = head_left.child(t(lead, toast::brush_line(lead_size, lead_h), lead_col));
        let mut head = row().w(z(inner_w)).h(z(if !blocking && pending.is_some() { 26.0 } else { lead_h })).items_center().justify_between().child(head_left);
        if !blocking && pending.is_some() {
            let ua = act(move |window, _| {
                let p_trig = MOMENT.with(|m| m.borrow().recording.as_ref().and_then(|r| r.pending));
                if let Some(t) = p_trig {
                    MOMENT.with(|m| m.borrow_mut().recording = None);
                    if save_trigger(action, Some(t)) {
                        MOMENT.with(|m| {
                            let b = &mut m.borrow_mut().bench;
                            b.note_text = "now try it".into();
                            b.note_red = false;
                            b.fumble_nudge = false;
                        });
                    }
                }
                window.refresh();
            });
            let (btn, btn_w) = c::button(&Button::secondary("Use anyway").compact().id(format!("use-anyway-{action}")), scale, ua);
            overlay_btn = Some((btn, w - 14.0 - btn_w, 58.0));
            let _ = &mut head;
        }
        let mut col_ = column().w(z(inner_w)).gap(z(3.0))
            .child(head)
            .child(para_out(&detail, caption(), hue::I11, inner_w));
        let esc = crate::keys::key("esc");
        if blocking {
            // While still listening, [esc] keeps old; if blurred/rejected outside listening, tell the user to click.
            if is_listening {
                let esc_row = row().gap(z(4.0)).items_center()
                    .child(keycap(&esc, scale))
                    .child(t("keeps old", caption(), hue::I10));
                col_ = col_.child(div().mt(z(2.0)).child(esc_row));
            } else {
                col_ = col_.child(div().mt(z(2.0)).child(t("Click to try another", caption(), hue::I10)));
            }
        } else {
            // Warning card shows real keycaps for the saved shortcut next to [esc] keeps when
            // they fit inside `inner_w`, falling back cleanly to `[esc] keeps old` for very wide combos.
            let esc_w = (10.0 + esc.chars().count() as f32 * 7.0).max(20.0);
            let keeps_w = mono_w("keeps", 11.0, 0.0);
            let cap_w = |c: &str| (10.0 + c.chars().count() as f32 * 7.0).max(20.0);
            let mut keep_row = row().gap(z(4.0)).items_center()
                .child(keycap(&esc, scale));
            match saved {
                Some(Trigger::Keys(k)) => {
                    let caps = crate::keys::caps(k);
                    let total_w = esc_w + 4.0 + keeps_w + caps.iter().map(|c| 4.0 + cap_w(c)).sum::<f32>();
                    if total_w <= inner_w {
                        keep_row = keep_row.child(t("keeps", caption(), hue::I10));
                        for cap in caps {
                            keep_row = keep_row.child(keycap(&cap, scale));
                        }
                    } else {
                        keep_row = keep_row.child(t("keeps old", caption(), hue::I10));
                    }
                }
                Some(sv) => {
                    let inline = crate::keys::trigger_inline(sv);
                    let total_w = esc_w + 4.0 + keeps_w + 4.0 + mono_w(&inline, 11.0, 0.0);
                    if total_w <= inner_w {
                        keep_row = keep_row
                            .child(t("keeps", caption(), hue::I10))
                            .child(t(inline, caption(), hue::I11));
                    } else {
                        keep_row = keep_row.child(t("keeps old", caption(), hue::I10));
                    }
                }
                None => {
                    keep_row = keep_row
                        .child(t("keeps", caption(), hue::I10))
                        .child(t("off", caption(), hue::I10));
                }
            }
            col_ = col_.child(div().mt(z(2.0)).child(keep_row));
        }
        col_
    } else if is_listening {
        // Two clean lines with real Keycaps for esc and ⌫ (never written as plain words).
        let esc = crate::keys::key("esc");
        let mut keys_line = row().gap(z(4.0)).items_center()
            .child(keycap(&esc, scale))
            .child(t("keeps old", caption(), hue::I10));
        if action == ACTION_QUICK_FIX {
            let del = crate::keys::key("⌫");
            keys_line = keys_line
                .child(t("·", caption(), hue::I9))
                .child(keycap(&del, scale))
                .child(t("off", caption(), hue::I10));
        }
        column().w(z(inner_w)).gap(z(8.0))
            .child(t("Press keys, tap twice, or hold", caption(), hue::I10))
            .child(keys_line)
    } else if show_nudge {
        // Warm brown fumble nudge lives right inside Open Iris's scrap (never floating loose on the stage).
        let easy = crate::keys::easy_tap_twice();
        let side_word = crate::keys::single_key_side_word(easy);
        let btn_label = format!("Use {side_word} twice");
        let switch = act(move |window, _| {
            stop(None);
            let candidate = Trigger::TapTwice(easy);
            let other = crate::app::with_settings(|s| s.quick_fix_shortcut);
            if let Some(problem) = Problem::check_trigger(candidate, other, false) {
                let blocking = problem.is_blocking();
                MOMENT.with(|m| {
                    let mut mm = m.borrow_mut();
                    mm.bench.fumble_nudge = false;
                    mm.recording = Some(Recording {
                        listening: false,
                        attempted: Some(candidate),
                        problem: Some(problem),
                        pending: (!blocking).then_some(candidate),
                        ..Recording::of(Slot::Everywhere(ACTION_OPEN))
                    });
                });
            } else if save_trigger(ACTION_OPEN, Some(candidate)) {
                MOMENT.with(|m| {
                    let b = &mut m.borrow_mut().bench;
                    b.fumble_nudge = false;
                    b.fumble_count = 0;
                    b.note_red = false;
                    b.note_text = "now try it".into();
                });
            }
            window.refresh();
        });
        let (btn, _) = c::button(&Button::secondary(btn_label).compact().id("bench-nudge-switch"), scale, switch);
        let lead_h = line_box(16.5, BRUSH_LINE);
        let btn_y = 58.0 + lead_h + 3.0 + (11.0 * MONO_LINE).ceil() + 5.0;
        overlay_btn = Some((btn, 14.0, btn_y));
        column().w(z(inner_w)).gap(z(3.0))
            .child(t("hard to reach in one go", toast::brush_line(16.5, lead_h), hue::WARN_TEXT))
            .child(t("Tapping one key twice does the same.", caption(), hue::I11))
    } else {
        // Rest: clear description of what this shortcut does, plus Change + Try on the bottom row.
        let desc = if action == ACTION_OPEN {
            "Checks the box you're typing in."
        } else {
            match saved {
                Some(Trigger::Hold(_)) => "Holding it fixes straight away, with no panel to check first.",
                Some(Trigger::TapTwice(_)) => "Tapping twice fixes straight away, with no panel to check first.",
                Some(Trigger::Keys(_)) => "Fixes and replaces at once.",
                None => "Turned off. Only the panel opens.",
            }
        };
        change = Some(Button::secondary(if is_off { "Set keys" } else { "Change" }).compact());
        // No Try for a shortcut that isn't getting through: it would play as if it worked.
        if !is_off && !matches!(trouble, Some(Trouble::Taken | Trouble::NotListening)) {
            let act_kind = if action == ACTION_OPEN { Action::Open } else { Action::QuickFix };
            let bench_entity = v.fields.as_ref().map(|f| f.bench.entity.clone());
            let test_act = act(move |window, cx| {
                stop(None);
                trigger_bench(act_kind, bench_entity.as_ref(), cx);
                window.refresh();
            });
            let (try_btn, try_w) = c::button(&Button::secondary("Try").compact().id(format!("bench-try-{action}")), scale, test_act);
            overlay_btn = Some((try_btn, w - 14.0 - try_w, BUTTONS_Y));
        }
        let says = match trouble {
            Some(tr) => {
                let lead_h = line_box(16.5, BRUSH_LINE);
                let color = if tr == Trouble::Taken { hue::RED_TEXT } else { hue::WARN_TEXT };
                column().w(z(inner_w)).gap(z(3.0))
                    .child(t(tr.lead(), toast::brush_line(16.5, lead_h), color))
                    .child(t(tr.detail(), caption(), hue::I11))
            }
            None => para_out(desc, caption(), hue::I11, inner_w),
        };
        column().w(z(inner_w)).child(says)
    };

    let l = live::get().unwrap_or_else(Live::still);
    let scrap_id = format!("scrap-{action}");
    let spoken = match saved {
        Some(t) => {
            let trouble = trouble.map_or(String::new(), |tr| format!(" {}. {}", tr.lead(), tr.detail()));
            format!("{tape_title}, {}.{trouble} Click to change.", crate::keys::spoken_trigger(t))
        }
        None => format!("{tape_title}, off. Click to set."),
    };
    let focus_handle = v.fields.as_ref().map(|f| f.keys[(action - 1) as usize].clone());
    let click_focus = focus_handle.clone();
    let press_act = act(move |window, cx| {
        if listening(slot) {
            stop(Some(slot));
        } else if let Some(fh) = &click_focus {
            start(slot, fh, window, cx);
        }
        window.refresh();
    });

    let active_focus = is_listening || problem.is_some();
    let center_cell = std::cell::Cell::new(Some(center));
    let bottom_cell = std::cell::Cell::new(Some(bottom));
    let mut card = live::pressable(&l, &scrap_id, w, h, 0.99, Some(press_act), move |hover| {
        let mut s = paper_shadow(sized(w, h), w, h, 8.0, 6.0, 0.16)
            .child(at(sized(w, h).bg(col(ink::PAPER)), 0.0, 0.0))
            .child(at(printed(w, h, &riso::grain(w, h, scale, 0.22)), 0.0, 0.0));
        if hover > 0.01 && !active_focus {
            s = s.child(at(div().opacity(hover).child(hand_fill(seed + 19, 0.4, w - 4.0, h - 4.0, col(hue::I3))), 2.0, 2.0));
        }
        let border_col = if active_focus { col(hue::I12) } else { over(hue::I12, 0.76, ink::PAPER) };
        let border_w = if active_focus { 1.55 } else { 1.15 };
        s = s.child(at(hand_outline(seed, 0.5, 2.0, w, h, border_col, border_w), 0.0, 0.0));
        if active_focus {
            // Inset double pen outline stays strictly inside the scrap's bounds (aligned with the stage & rule above)
            // and reads consistently across listening, error, and warning states.
            s = s.child(at(
                hand_outline(seed + 41, 0.4, 1.5, w - 7.0, h - 7.0, over(hue::I12, 0.72, ink::PAPER), 1.05),
                3.5,
                3.5,
            ));
        }
        if let Some(c) = center_cell.take() {
            s = s.child(at(c, 14.0, 18.0));
        }
        if let Some(b) = bottom_cell.take() {
            s = s.child(at(b, 14.0, 58.0));
        }
        // The whole scrap is the button. This is where it says so, warming up with the rest of it.
        if let Some(b) = &change {
            s = s.child(at(c::button_face(b, live::Interaction { hover, ..Default::default() }, false, scale), 14.0, BUTTONS_Y));
        }
        s.into_any_element()
    })
    .role(Role::Button)
    .aria_label(spoken);

    if let Some(fh) = focus_handle {
        card = hear(card, slot, &fh);
    }

    // Tilted masking tape stuck over the scrap's top-left corner, bridging sky & paper.
    let (tape, _, _) = notes::tape_strip(tape_title, -5.0, ink::PAPER, scale);
    let mut wrap = sized(w, h)
        .child(at(card, 0.0, 0.0))
        .child(at(tape, -5.0, -13.0));
    if let Some((btn, bx, by)) = overlay_btn {
        wrap = wrap.child(at(div().occlude().child(btn), bx, by));
    }
    wrap
}

/// Gives `el` the keyboard and the recorder's ears while `slot` listens.
pub fn hear(el: gpui::Stateful<Div>, slot: Slot, focus: &gpui::FocusHandle) -> gpui::Stateful<Div> {
    el.track_focus(focus)
        .on_key_down(move |e, window, cx| {
            // A new key being shown: the next one only puts the slip away.
            if MOMENT.with(|m| m.borrow().recording.as_ref().is_some_and(|r| r.slot == slot && r.landed.is_some())) {
                cx.stop_propagation();
                if !crate::hotkey::still_held(e) {
                    stop(None);
                    window.refresh();
                }
                return;
            }
            let has_problem = MOMENT.with(|m| {
                m.borrow().recording.as_ref().is_some_and(|r| r.slot == slot && !r.listening && r.problem.is_some())
            });
            if has_problem && e.keystroke.key == "escape" {
                cx.stop_propagation();
                MOMENT.with(|m| m.borrow_mut().recording = None);
                window.refresh();
                return;
            }
            if listening(slot) {
                cx.stop_propagation();
                heard_key(slot, e, window, cx);
            }
        })
        .on_modifiers_changed(move |e, window, _| {
            if listening(slot) {
                let mods = mods_from_gpui(e.modifiers);
                MOMENT.with(|m| {
                    if let Some(r) = m.borrow_mut().recording.as_mut()
                        && r.slot == slot
                        && r.listening
                    {
                        r.held_mods = mods;
                    }
                });
                window.refresh();
            }
        })
}

pub fn held_caps(mods: u32) -> Vec<Cap> {
    let mut caps: Vec<Cap> = vec![];
    let order = if crate::keys::is_mac() {
        [(carbon::CONTROL, Some("⌃"), "control"), (carbon::OPTION, Some("⌥"), "option"), (carbon::SHIFT, Some("⇧"), "shift"), (carbon::CMD, Some("⌘"), "command")]
    } else {
        [(carbon::CONTROL, None, "Ctrl"), (carbon::OPTION, None, "Alt"), (carbon::SHIFT, None, "Shift"), (carbon::CMD, None, "Win")]
    };
    for (bit, sym, word) in order {
        if mods & bit != 0 {
            caps.push((sym, word));
        }
    }
    caps
}

fn held_mods_w(mods: u32) -> f32 {
    let caps = held_caps(mods);
    caps.iter().map(|(s, w)| labeled_w(w, *s)).sum::<f32>() + 30.0 + 5.0 * caps.len() as f32
}

/// Renders currently held modifier caps + bare paper `"…"` cap immediately (zero transition frame).
fn held_mods_row(mods: u32, max_w: f32, scale: f32) -> Div {
    let (caps, total_w) = (held_caps(mods), held_mods_w(mods));
    let k = if total_w > max_w { (max_w / total_w).clamp(0.7, 1.0) } else { 1.0 };
    with_zoom(zoom() * k, || {
        let mut r = row().gap(z(5.0)).items_center().h(z(38.0));
        for (i, (sym, word)) in caps.iter().enumerate() {
            r = r.child(labeled_keycap_face(word, *sym, 70 + i as i64 * 7, KeyFace::Chosen, scale));
        }
        r.child(labeled_keycap_face("…", None, 97, KeyFace::Bare, scale))
    })
}

/// Renders an attempted blocked trigger on bare paper with a crisp, steeper dry-brush cross so
/// every key name (`command`, `Ctrl`, `C`, etc.) stays clearly readable through the mark.
fn crossed_trigger_row(trigger: Trigger, action: i64, max_w: f32, rgb: crate::riso::Rgb8, scale: f32) -> Div {
    let raw_w = crate::keycap::trigger_row_width(trigger);
    let k = if raw_w > max_w - 16.0 { ((max_w - 16.0) / raw_w).clamp(0.72, 1.0) } else { 1.0 };
    let drawn_w = raw_w * k;
    let keys_el = with_zoom(zoom() * k, || crate::keycap::trigger_row_down(trigger, action, KeyFace::Bare, &[], scale));
    let x_w = drawn_w + 14.0;
    let x_h = 44.0;
    let stroke_w = (3.3 / x_w.hypot(x_h)).clamp(0.015, 0.042);
    let cross = div().opacity(0.76).child(toast::dry_brush_x(rgb, 91 + action, stroke_w, 0.56, x_w, x_h, scale));
    sized(drawn_w + 14.0, 38.0)
        .child(at(keys_el, 7.0, 3.0))
        .child(at(cross, 0.0, -3.0))
}

/// Renders Quick Fix's off state: bare paper default trigger crossed end-to-end by a thin,
/// steeper dry-brush ink X so the key name stays legible + `"off"`.
fn off_trigger_row(max_w: f32, scale: f32) -> Div {
    let trig = crate::keys::quick_fix_default_trigger();
    let off_h = line_box(20.0, BRUSH_LINE);
    let off_w = brush_w("off", 20.0);
    let avail = (max_w - off_w - 16.0).max(140.0);
    let raw_w = crate::keycap::trigger_row_width(trig);
    let k = (avail / raw_w).min(0.86);
    let drawn_w = raw_w * k;
    let caps_el = with_zoom(zoom() * k, || crate::keycap::trigger_row_down(trig, ACTION_QUICK_FIX, KeyFace::Bare, &[], scale));
    let x_w = drawn_w + 14.0;
    let x_h = 44.0;
    let stroke_w = (2.9 / x_w.hypot(x_h)).clamp(0.012, 0.025);
    let cross = div().opacity(0.68).child(toast::dry_brush_x(ink::INK, 91, stroke_w, 0.58, x_w, x_h, scale));
    let crossed = sized(drawn_w + 14.0, 38.0)
        .child(at(caps_el, 7.0, 3.0))
        .child(at(cross, 0.0, -3.0));
    row().gap(z(8.0)).items_center().h(z(38.0))
        .child(crossed)
        .child(t("off", toast::brush_line(20.0, off_h), hue::I12))
}

/// Renders a saved or pending `Trigger` inside a scrap, scaling cleanly so it never wraps.
fn trigger_visual(trigger: Trigger, action: i64, max_w: f32, face: KeyFace, scale: f32) -> Div {
    let (el, _) = crate::keycap::trigger_row_fit(trigger, action, max_w, face, &[], scale);
    row().h(z(38.0)).items_center().child(el)
}

// MARK: - Listening & saving

pub fn mods_from_gpui(m: gpui::Modifiers) -> u32 {
    let mut mods = 0u32;
    for (on, bit) in [
        (m.platform, carbon::CMD),
        (m.shift, carbon::SHIFT),
        (m.alt, carbon::OPTION),
        (m.control, carbon::CONTROL),
    ] {
        if on {
            mods |= bit;
        }
    }
    mods
}

pub fn recording_slot() -> Option<Slot> {
    MOMENT.with(|m| m.borrow().recording.as_ref().map(|r| r.slot))
}

fn listening(slot: Slot) -> bool {
    MOMENT.with(|m| m.borrow().recording.as_ref().is_some_and(|r| r.slot == slot && r.listening))
}

/// Starts listening on a scrap or a key of the panel's: pauses global hotkeys, takes keyboard focus, and installs the
/// recorder for side-specific Tap twice, Hold, and live held modifiers.
pub fn start(slot: Slot, focus: &gpui::FocusHandle, window: &mut gpui::Window, cx: &mut gpui::App) {
    MOMENT.with(|m| {
        m.borrow_mut().recording = Some(Recording::of(slot));
    });
    crate::hotkey::set_paused(true);
    let acx = cx.to_async();
    crate::hotkey::start_local_recorder(
        Rc::new(move |sig| match sig {
            RecorderSignal::HeldMods(mods) => {
                let changed = MOMENT.with(|m| {
                    let mut m = m.borrow_mut();
                    if let Some(r) = m.recording.as_mut()
                        && r.slot == slot
                        && r.listening
                        && r.held_mods != mods
                    {
                        r.held_mods = mods;
                        true
                    } else {
                        false
                    }
                });
                if changed {
                    let acx2 = acx.clone();
                    acx.foreground_executor()
                        .spawn(async move {
                            let _ = acx2.update(crate::live_settings::notify);
                        })
                        .detach();
                }
            }
            RecorderSignal::Gesture(trigger) => {
                // Tapping twice and holding are for the shortcuts that work everywhere.
                let Slot::Everywhere(action) = slot else { return };
                if !listening(slot) {
                    return;
                }
                commit_trigger(action, trigger);
                let acx2 = acx.clone();
                acx.foreground_executor()
                    .spawn(async move {
                        let _ = acx2.update(crate::live_settings::notify);
                    })
                    .detach();
            }
        }),
        window,
        cx,
    );
    window.focus(focus, cx);
}

/// Stops listening (Escape, a second click, clicking away, page turn): resumes global hotkeys.
pub fn stop(slot: Option<Slot>) {
    let was = MOMENT.with(|m| {
        let mut m = m.borrow_mut();
        let Some(r) = m.recording.as_mut() else { return false };
        if slot.is_some_and(|s| s != r.slot) {
            return false;
        }
        let was_listening = r.listening;
        r.listening = false;
        r.held_mods = 0;
        // On page turn / window close (`slot.is_none()`), always clear stale errors and warnings.
        // On blur / second click (`slot.is_some()`), keep only a non-blocking warning waiting on
        // "Use anyway"; clear idle listening and blocking errors so nothing strands with a dead Esc.
        // The panel's list never keeps one: its slip lies over the rows somebody clicked away to.
        if slot.is_none() || r.pending.is_none() || matches!(r.slot, Slot::Panel(_)) {
            m.recording = None;
        }
        was_listening
    });
    if was {
        crate::hotkey::stop_local_recorder();
        crate::hotkey::set_paused(false);
    }
}

/// Dismisses Try Bench's open mini panel without losing the draft (used by `SettingsView` on Esc).
pub fn dismiss_bench() {
    MOMENT.with(|m| {
        m.borrow_mut().bench.panel_open = false;
    });
}

/// A `KeyDownEvent` while listening (Keys together, esc, or ⌫ for Quick Fix off).
fn heard_key(slot: Slot, e: &gpui::KeyDownEvent, window: &mut gpui::Window, cx: &mut gpui::App) {
    let k = &e.keystroke;
    let m = k.modifiers;
    let plain = !(m.platform || m.control || m.alt || m.shift);
    if plain && k.key == "escape" {
        stop(Some(slot));
        MOMENT.with(|mm| mm.borrow_mut().recording = None);
        window.refresh();
        return;
    }
    let action = match slot {
        Slot::Everywhere(action) => action,
        Slot::Panel(a) => {
            // Return, held a moment too long from pressing the row, isn't an answer.
            if !crate::hotkey::still_held(e) {
                commit_panel_key(a, crate::hotkey::pressed(e), cx);
                window.refresh();
            }
            return;
        }
    };
    if plain && action == ACTION_QUICK_FIX && (k.key == "backspace" || k.key == "delete") {
        stop(Some(slot));
        MOMENT.with(|mm| mm.borrow_mut().recording = None);
        save_trigger(action, None);
        window.refresh();
        return;
    }
    let combo = match crate::hotkey::take_pressed() {
        #[cfg(target_os = "macos")]
        Some(pressed) if !crate::keys::can_record(pressed.key_code) => return,
        Some(pressed) => pressed,
        None => {
            let Some(key_code) = crate::keys::key_code(&k.key) else { return };
            KeyCombo { key_code, modifiers: mods_from_gpui(m) }
        }
    };
    commit_trigger(action, Trigger::Keys(combo));
    window.refresh();
}

/// What to say about a shortcut that something else already answers to: another app keeps it, so
/// it's refused; macOS may, so it's a warning with "Use anyway".
fn held_problem(by: crate::hotkey::Holder) -> Problem {
    match by {
        crate::hotkey::Holder::System => Problem::CommonConflict("macOS"),
        crate::hotkey::Holder::App => Problem::TakenByAnotherApp,
    }
}

/// Saves a key pressed for one of the panel's actions, or says why it can't be. It goes on listening
/// then, for another one: a taken key is offered as a swap meanwhile. No key: one Iris has no name for.
fn commit_panel_key(a: panel_keys::Action, key: Option<KeyCombo>, cx: &mut gpui::App) {
    let was = panel_keys::Keymap::now().key(a);
    let problem = key.map_or(Some(Problem::NotAPanelKey), |k| in_the_panel::problem_with(a, k));
    let Some(p) = problem else {
        stop(None);
        if let Some(key) = key.filter(|k| Some(*k) != was) {
            in_the_panel::save(a, key);
            land(a, Landed { key, was }, cx);
        }
        return;
    };
    let tried = key.map(Trigger::Keys);
    MOMENT.with(|m| {
        if let Some(r) = m.borrow_mut().recording.as_mut() {
            r.pending = tried.filter(|_| !p.is_blocking());
            r.attempted = tried;
            r.problem = Some(p);
            r.held_mods = 0;
            r.at = Instant::now();
        }
    });
}

/// How long a new key is shown before the slip goes: long enough to see it go down and come up again.
const LANDING: std::time::Duration = std::time::Duration::from_millis(420);

/// Shows the new key for a moment, going down and coming up as it did under the finger. It's saved already,
/// and any key or click puts the slip away sooner. Under Reduce Motion there's nothing to show.
fn land(a: panel_keys::Action, landed: Landed, cx: &mut gpui::App) {
    if crate::live_slip::reduce_motion() {
        return;
    }
    let shown = Recording { listening: false, landed: Some(landed), ..Recording::of(Slot::Panel(a)) };
    let at = shown.at;
    MOMENT.with(|m| m.borrow_mut().recording = Some(shown));
    cx.spawn(async move |cx| {
        cx.background_executor().timer(LANDING.mul_f32(slow())).await;
        cx.update(|cx| {
            if MOMENT.with(|m| m.borrow().recording.as_ref().is_some_and(|r| r.at == at)) {
                stop(None);
                crate::live_settings::notify(cx);
            }
        });
    })
    .detach();
}

/// Swaps two of the panel's keys, as the slip offered.
pub fn take_pending() {
    let waiting = MOMENT.with(|m| m.borrow().recording.as_ref().map(|r| (r.slot, r.pending)));
    if let Some((Slot::Panel(a), Some(Trigger::Keys(k)))) = waiting {
        stop(None);
        in_the_panel::save(a, k);
    }
}

/// Validates and saves a captured `Trigger` (from `Keys`, `TapTwice`, or `Hold`).
fn commit_trigger(action: i64, trigger: Trigger) {
    let s = crate::app::settings();
    let (current, other) = if action == ACTION_OPEN { (Some(s.open_shortcut), s.quick_fix_shortcut) } else { (s.quick_fix_shortcut, Some(s.open_shortcut)) };
    let held = || if Some(trigger) == current { None } else { crate::hotkey::held_by(trigger).map(held_problem) };
    // Everywhere includes the panel, which would never hear this key again.
    let in_panel = || match trigger {
        Trigger::Keys(k) => panel_keys::Keymap::now().who_has(k).map(Problem::IsAPanelKey),
        _ => None,
    };
    if let Some(p) = Problem::check_trigger(trigger, other, action == ACTION_QUICK_FIX).or_else(in_panel).or_else(held) {
        // A blocking problem stays listening, so the user can press another combo or Esc.
        let blocking = p.is_blocking();
        MOMENT.with(|m| {
            if let Some(r) = m.borrow_mut().recording.as_mut() {
                r.attempted = Some(trigger);
                r.problem = Some(p);
                r.pending = (!blocking).then_some(trigger);
                r.held_mods = 0;
            }
        });
        if !blocking {
            stop(Some(Slot::Everywhere(action)));
        }
        return;
    }
    stop(Some(Slot::Everywhere(action)));
    MOMENT.with(|m| m.borrow_mut().recording = None);
    if save_trigger(action, Some(trigger)) {
        MOMENT.with(|m| {
            let b = &mut m.borrow_mut().bench;
            b.note_text = "now try it".into();
            b.note_red = false;
            b.fumble_nudge = false;
            b.fumble_count = 0;
        });
    }
}

/// Saves a trigger no other app holds and re-registers global hotkeys. Returns true if saved.
pub fn save_trigger(action: i64, trigger: Option<Trigger>) -> bool {
    let s = crate::app::settings();
    let current = if action == ACTION_OPEN { Some(s.open_shortcut) } else { s.quick_fix_shortcut };
    if let Some(t) = trigger
        && trigger != current
        && let Some(problem) = crate::hotkey::held_by(t).map(held_problem).filter(Problem::is_blocking)
    {
        stop(None);
        MOMENT.with(|m| {
            m.borrow_mut().recording = Some(Recording {
                listening: false,
                attempted: Some(t),
                problem: Some(problem),
                ..Recording::of(Slot::Everywhere(action))
            });
        });
        return false;
    }
    crate::app::change(|st| match (action, trigger) {
        (ACTION_OPEN, Some(t)) => st.open_shortcut = t,
        (ACTION_OPEN, None) => {}
        (_, t) => st.quick_fix_shortcut = t,
    });
    crate::hotkey::refresh();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_macos_shortcut_can_be_used_anyway_but_another_apps_cannot() {
        assert!(!held_problem(crate::hotkey::Holder::System).is_blocking());
        assert!(held_problem(crate::hotkey::Holder::App).is_blocking());
    }
}
