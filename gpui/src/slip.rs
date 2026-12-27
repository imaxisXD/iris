//! The menu bar slip (`StatusMenuView`): a hand-cut note hanging from the menu bar flower.
//! The header is the status: a printed sky band with the status as a ghost word in paper, the
//! wordmark, and the garden standing on its edge. Under it, only what the band can't say. Then
//! the commands, with their riso icons and keycaps.
//!
//! The Rune copy's slip in GPUI. The garden is printed whole each frame (`garden.rs`); the
//! paper, its shadow and its tooth are printed for whatever size the slip comes out, at paint
//! time.

use std::borrow::Cow;
use std::collections::HashSet;

use gpui::{AnyElement, Div, InteractiveElement, IntoElement, ParentElement, Role, StatefulInteractiveElement, Styled, canvas, div};
use skrifa::outline::DrawSettings;
use skrifa::{FontRef, MetadataProvider, instance::{LocationRef, Size}};
use tiny_skia::{FillRule, Mask, Paint, PathBuilder, Pixmap};
use unicode_segmentation::UnicodeSegmentation;

use crate::garden::{self, Stage};
use crate::icons::Icon;
use crate::letters::{self, LONDRINA};
use crate::parts::*;
use crate::pen::{self, Pen};
use crate::riso::{self, Img as Pixels, Plate, Rgb8, Rng, col, hue, ink, over};

pub const WIDTH: f32 = 286.0;
pub const MIN_WIDTH: f32 = 220.0;
pub const MAX_WIDTH: f32 = 360.0;
const TAIL: f32 = 11.0;
pub(crate) const BAND_H: f32 = 76.0;
pub(crate) const GARDEN_SCALE: f32 = 0.56;
const PAPER_OPACITY: f32 = 0.9;
const MAX_DETAIL_LINES: usize = 3;

/// Which edge the slip's hand-cut tail sits on.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TailEdge {
    /// Pointing up toward the menu bar (macOS) or a top taskbar.
    #[default]
    Top,
    /// Pointing down toward a bottom taskbar (Windows).
    Bottom,
    /// No tail (e.g., a left or right taskbar).
    None,
}

/// Tail edge and horizontal offset from the slip's centre (points; positive shifts right).
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Tail {
    pub edge: TailEdge,
    pub offset: f32,
}

impl Tail {
    fn key(self) -> (u8, i32) {
        let e = match self.edge {
            TailEdge::Top => 0,
            TailEdge::Bottom => 1,
            TailEdge::None => 2,
        };
        let off = if self.offset.is_finite() {
            self.offset.round().clamp(-10_000.0, 10_000.0) as i32
        } else {
            0
        };
        (e, off)
    }
}

thread_local! {
    /// The live slip's paper is solid. Swift's live slip lays its 90% paper over the system's
    /// frosted glass (a blur of the desktop, clipped to the cut shape), which GPUI can't do: it
    /// blurs only a whole window's rectangle. Solid paper reads as the frosted one does, and
    /// never shows the words behind it. Snapshots keep the 90% the Swift snapshots draw.
    static SOLID: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Upper bound on slip paper width (`MAX_WIDTH` by default; lowered on narrow / 200%-scaled
    /// screens via `set_max_width` so the slip always stays within the display).
    static MAX_W: std::cell::Cell<f32> = const { std::cell::Cell::new(MAX_WIDTH) };
}

pub fn set_solid_paper(solid: bool) {
    SOLID.with(|s| s.set(solid));
}

/// Active maximum slip paper width in points (`MAX_WIDTH` by default).
pub fn max_width() -> f32 {
    MAX_W.with(|m| m.get())
}

/// Constrains subsequent slip layouts to at most `w` points, clamped to `[MIN_WIDTH, MAX_WIDTH]`.
#[allow(dead_code)]
pub fn set_max_width(w: f32) {
    let w = if w.is_finite() { w.clamp(MIN_WIDTH, MAX_WIDTH) } else { MAX_WIDTH };
    MAX_W.with(|m| m.set(w));
}

/// Maximum slip paper width suited for a screen `visible_w` points wide (reserving 16 pt outer
/// screen margins so the slip stays fully on screen even at 200% zoom).
#[allow(dead_code)]
pub fn max_width_for_screen(visible_w: f32) -> f32 {
    if !visible_w.is_finite() {
        return MAX_WIDTH;
    }
    (visible_w - 16.0).clamp(MIN_WIDTH, MAX_WIDTH)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Engine {
    Idle,
    /// Chosen model isn't downloaded on this Mac/PC yet (matches Settings › Model & memory).
    NotDownloaded,
    Downloading(f64),
    /// Waking up: the model loading into memory.
    Loading,
    Ready,
}

impl Engine {
    fn title(self) -> &'static str {
        match self {
            Engine::Idle => "Resting",
            Engine::NotDownloaded => "Not downloaded",
            Engine::Downloading(_) => "Downloading",
            Engine::Loading => "Waking up",
            Engine::Ready => "Ready",
        }
    }
    fn stage(self) -> Stage {
        match self {
            Engine::Idle | Engine::NotDownloaded => Stage::Bud,
            Engine::Downloading(_) => Stage::Watering,
            Engine::Loading => Stage::Warming,
            Engine::Ready => Stage::Ready,
        }
    }
    pub fn model_command_title(self) -> &'static str {
        match self {
            Engine::Ready => "Free model memory",
            Engine::Downloading(_) => "Stop download",
            Engine::NotDownloaded => "Download model",
            Engine::Idle | Engine::Loading => "Wake Iris up",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Command {
    pub id: &'static str,
    pub title: std::borrow::Cow<'static, str>,
    pub keys: Vec<String>,
    pub key_prefix: Option<&'static str>,
    pub key_suffix: Option<&'static str>,
    pub icon: Option<Icon>,
}

/// What the slip shows (`StatusMenu.Model`).
#[derive(Clone, Debug)]
pub struct Slip {
    pub engine: Engine,
    pub groups: Vec<Vec<Command>>,
    pub highlighted: Option<&'static str>,
    pub busy: Vec<&'static str>,
    pub setup_line: Option<String>,
    /// While setting up, the garden tells setup's story (`setupGarden`), never ahead of it.
    pub setup_garden: Option<Stage>,
    /// Hard-update / recalled detail shown in the header's one detail line (never in a row).
    pub update_line: Option<String>,
    pub problem_line: Option<String>,
    pub updating: Option<f64>,
    /// A page the slip has turned to (Updates).
    pub page: Option<crate::page::Page>,
}

/// The default shortcuts as triggers (⌃⌥G and tap left Control twice on the Mac), for a slip no settings told.
fn default_open_trigger() -> crate::store::Trigger {
    crate::store::Trigger::Keys(crate::keys::open_default())
}

fn default_quick_trigger() -> crate::store::Trigger {
    crate::keys::quick_fix_default_trigger()
}

thread_local! {
    /// The shortcuts as Settings has them, once the app has said (the snapshots keep ⌃⌥G).
    static TRIGGERS: std::cell::RefCell<Option<(crate::store::Trigger, Option<crate::store::Trigger>)>> = const { std::cell::RefCell::new(None) };
}

/// Tells the slip which shortcuts are saved now.
pub fn set_triggers(open: crate::store::Trigger, quick: Option<crate::store::Trigger>) {
    TRIGGERS.with(|k| *k.borrow_mut() = Some((open, quick)));
}

/// The triggers the app has told (none: never told, as in a snapshot).
pub fn told_triggers() -> Option<(crate::store::Trigger, Option<crate::store::Trigger>)> {
    TRIGGERS.with(|k| *k.borrow())
}

fn open_trigger() -> crate::store::Trigger {
    TRIGGERS.with(|k| k.borrow().map(|t| t.0)).unwrap_or_else(default_open_trigger)
}

fn quick_trigger() -> Option<crate::store::Trigger> {
    TRIGGERS.with(|k| k.borrow().map(|t| t.1)).unwrap_or_else(|| Some(default_quick_trigger()))
}

/// Formats any `Trigger` for a slip command row:
/// - `Keys`: one chip per key (`[⌃][⌥][G]`)
/// - `TapTwice`: side prefix + single chip + `×2` (`left [⌃] ×2`, matching Settings › Shortcuts)
/// - `Hold`: `hold` (+ side) prefix + single chip (`hold left [⌥]`)
fn trigger_row_parts(t: crate::store::Trigger) -> (Vec<String>, Option<&'static str>, Option<&'static str>) {
    match t {
        crate::store::Trigger::Keys(k) => (crate::keys::caps(k), None, None),
        crate::store::Trigger::TapTwice(k) => {
            (vec![crate::keys::single_key_cap(k).to_string()], k.side(), Some("×2"))
        }
        crate::store::Trigger::Hold(k) => {
            let pre = match k.side() {
                Some("left") => Some("hold left"),
                Some("right") => Some("hold right"),
                _ => Some("hold"),
            };
            (vec![crate::keys::single_key_cap(k).to_string()], pre, None)
        }
    }
}

/// `SlipRows.build`: the rows for where Iris stands.
#[cfg(any(test, feature = "tooling"))]
pub fn rows(shortcut_taken: bool, setup_complete: bool, model_ready: bool) -> Vec<Vec<Command>> {
    rows_with_update(shortcut_taken, setup_complete, model_ready, None)
}

/// `SlipRows.build` with an optional morphed Updates command title (e.g. `"Get the new Iris…"`).
/// Respects DESIGN.md Rule 2: rows are commands, never status notes.
#[cfg(any(test, feature = "tooling"))]
pub fn rows_with_update(shortcut_taken: bool, setup_complete: bool, model_ready: bool, update_label: Option<&str>) -> Vec<Vec<Command>> {
    let engine = if model_ready { Engine::Ready } else { Engine::Idle };
    rows_for_engine(shortcut_taken, setup_complete, engine, update_label)
}

/// `SlipRows.build` using the exact `Engine` state so the model row matches Settings › Model & memory
/// (`Download model`, `Stop download`, `Free model memory`, or `Wake Iris up`).
#[cfg(any(test, feature = "tooling"))]
pub fn rows_for_engine(shortcut_taken: bool, setup_complete: bool, engine: Engine, update_label: Option<&str>) -> Vec<Vec<Command>> {
    rows_for_engine_with_listener(shortcut_taken, false, setup_complete, engine, update_label)
}

/// Same as `rows_for_engine`, also inserting a `Fix shortcut…` jump to Settings › Shortcuts when
/// a configured double-tap/hold shortcut isn't reaching Iris yet.
pub fn rows_for_engine_with_listener(
    shortcut_taken: bool,
    listener_blocked: bool,
    setup_complete: bool,
    engine: Engine,
    update_label: Option<&str>,
) -> Vec<Vec<Command>> {
    use std::borrow::Cow;
    let c = |id, title: &'static str, keys: Vec<String>, key_prefix, key_suffix, icon| Command {
        id,
        title: Cow::Borrowed(title),
        keys,
        key_prefix,
        key_suffix,
        icon,
    };
    let settings = c("settings", "Settings…", crate::keys::command(","), None, None, Some(Icon::General));
    let update = Command {
        id: "update",
        title: match update_label.map(str::trim).filter(|s| !s.is_empty()) {
            Some(label) => Cow::Owned(label.to_string()),
            None => Cow::Borrowed("Check for Updates…"),
        },
        keys: vec![],
        key_prefix: None,
        key_suffix: None,
        icon: Some(Icon::Updates),
    };
    let quit = vec![c("quit", "Quit Iris", crate::keys::command("Q"), None, None, None)];
    if !setup_complete {
        return vec![vec![c("setup", "Finish setup…", vec![], None, None, Some(Icon::Tray))], vec![settings, update], quit];
    }
    let (ok, op, os) = trigger_row_parts(open_trigger());
    let mut check = vec![c("check", "Check text", ok, op, os, Some(Icon::Tones))];
    if shortcut_taken {
        check.insert(0, c("shortcut", "Change shortcut…", vec![], None, None, Some(Icon::Shortcuts)));
    } else if listener_blocked {
        check.insert(0, c("shortcut", "Fix shortcut…", vec![], None, None, Some(Icon::Shortcuts)));
    }
    let (qk, qp, qs) = match quick_trigger() {
        Some(q) => trigger_row_parts(q),
        None => (vec![], None, None),
    };
    check.push(c("quick", "Quick Fix", qk, qp, qs, Some(Icon::Wand)));
    let model = c("model", engine.model_command_title(), vec![], None, None, Some(Icon::Model));
    vec![check, vec![model], vec![settings, update], quit]
}

/// The rows with Report this under the model's, there only while Iris `keeps_stopping`: the header says
/// what's wrong, and the row is what can be done about it.
pub fn with_report(mut groups: Vec<Vec<Command>>, keeps_stopping: bool) -> Vec<Vec<Command>> {
    if keeps_stopping && let Some(group) = groups.iter_mut().find(|g| g.iter().any(|c| c.id == "model")) {
        group.push(Command { id: "report", title: "Report this…".into(), keys: vec![], key_prefix: None, key_suffix: None, icon: Some(Icon::PaperPlane) });
    }
    groups
}

/// The slip's notice when something else answers to Iris's shortcuts.
pub fn conflict_line(conflicts: crate::hotkey::Conflicts) -> Option<String> {
    use crate::hotkey::Holder;
    let c = match conflicts {
        [Some(a), Some(b)] => {
            return Some(if a.by == Holder::App && b.by == Holder::App {
                "Other apps use both your shortcuts, so they do nothing in Iris. Change them here.".into()
            } else {
                "Both your shortcuts are used for something else. Change them here.".into()
            });
        }
        [a, b] => a.or(b)?,
    };
    let keys = crate::keys::spoken_trigger(c.trigger);
    Some(match c.by {
        Holder::App => format!("Another app uses {keys}, so it does nothing in Iris. Change it here."),
        Holder::System => format!("macOS uses {keys} for something else. Change it here."),
    })
}

/// The same news from the menu bar flower, when it has just happened. With the flower `hidden`,
/// there's nothing in the menu bar to open: Iris itself is.
pub fn conflict_hint(conflicts: crate::hotkey::Conflicts, hidden: bool) -> Option<String> {
    let (news, them) = match conflicts {
        [Some(_), Some(_)] => ("Both your shortcuts are used for something else.".into(), "them"),
        [a, b] => {
            let c = a.or(b)?;
            let who = match c.by {
                crate::hotkey::Holder::App => "Another app",
                crate::hotkey::Holder::System => "macOS",
            };
            (format!("{who} uses {}.", crate::keys::trigger_inline(c.trigger)), "it")
        }
    };
    Some(format!("{news} Open {} to change {them}.", if hidden { "Iris from Applications" } else { "me" }))
}

/// Slip notice when macOS isn't delivering global modifier/key events for a configured Tap twice
/// or Hold shortcut (covers both Open Iris and Quick Fix).
pub fn listener_blocked_line(open: crate::store::Trigger, quick: Option<crate::store::Trigger>) -> Option<String> {
    let trig = if open.needs_tap_listener() {
        Some(open)
    } else {
        quick.filter(|q| q.needs_tap_listener())
    }?;
    Some(format!("{} doesn't reach Iris yet. Fix it in Settings.", crate::keys::trigger_inline(trig)))
}

fn non_blank(opt: &Option<String>) -> Option<&str> {
    opt.as_deref().map(str::trim).filter(|s| !s.is_empty())
}

fn single_line_clean(s: &str) -> Cow<'_, str> {
    let trimmed = s.trim();
    if !trimmed.contains(['\n', '\r', '\t']) {
        return Cow::Borrowed(trimmed);
    }
    Cow::Owned(trimmed.split_whitespace().collect::<Vec<_>>().join(" "))
}

pub(crate) fn sanitize_progress(f: f64) -> f64 {
    if f.is_finite() { f.clamp(0.0, 1.0) } else { 0.0 }
}

impl Slip {
    fn status_title(&self) -> &'static str {
        if self.updating.is_some() {
            "Updating"
        } else if non_blank(&self.setup_line).is_some() || self.setup_garden.is_some() {
            "Setting up"
        } else if non_blank(&self.update_line).is_some() {
            "Update needed"
        } else if non_blank(&self.problem_line).is_some() {
            if matches!(self.engine, Engine::NotDownloaded) {
                self.engine.title()
            } else {
                "Something's off"
            }
        } else {
            self.engine.title()
        }
    }
    fn status_detail(&self) -> Option<&str> {
        if self.updating.is_some() {
            return None;
        }
        non_blank(&self.setup_line)
            .or_else(|| non_blank(&self.update_line))
            .or_else(|| non_blank(&self.problem_line))
    }
}

/// What the slip's rows do when it's live: the row under the pointer, and a row (or Back) pressed.
pub struct Acts<'a> {
    pub hover: &'a dyn Fn(&'static str) -> Box<dyn Fn(&bool, &mut gpui::Window, &mut gpui::App)>,
    pub press: &'a dyn Fn(&'static str) -> Box<dyn Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App)>,
}

fn keycap_w(key: &str) -> f32 {
    let base = (10.0 + key.chars().count() as f32 * 7.0).max(20.0);
    let shaped = measured_w(key_face(key), key) + 10.0;
    base.max(shaped)
}

fn keys_block_w(c: &Command) -> f32 {
    let mut count = 0usize;
    let mut caps_w = 0.0f32;
    for k in &c.keys {
        if !k.trim().is_empty() {
            caps_w += keycap_w(k);
            count += 1;
        }
    }
    if count == 0 {
        return 0.0;
    }
    let prefix_w = c.key_prefix
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map_or(0.0, |p| measured_w(caption(), p) + 4.0);
    let suffix_w = c.key_suffix
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or(0.0, |s| measured_w(caption(), s) + 4.0);
    let caps_gaps = 3.0 * count.saturating_sub(1) as f32;
    prefix_w + caps_w + caps_gaps + suffix_w
}

/// Width needed by `s` so rows with longer titles or Windows keycap chords (e.g. Ctrl+Alt+Shift+G)
/// widen cleanly without clipping, while keeping macOS and default Windows slips at `WIDTH` (286 pt)
/// and capping within `[MIN_WIDTH, max_width()]` so no extreme chord or title blows off-screen.
pub fn width_for(s: &Slip) -> f32 {
    let cap = max_width();
    let base = WIDTH.min(cap);
    let icon_room = if s.groups.iter().flatten().any(|c| !single_line_clean(&c.title).is_empty() && c.icon.is_some()) {
        30.0
    } else {
        0.0
    };
    let mut need = base;
    for c in s.groups.iter().flatten() {
        let title = single_line_clean(&c.title);
        if title.is_empty() {
            continue;
        }
        let title_w = measured_w(body(), &title);
        let keys_w = keys_block_w(c);
        let row_w = if keys_w > 0.0 {
            12.0 + 20.0 + icon_room + title_w + 24.0 + keys_w
        } else {
            12.0 + 20.0 + icon_room + title_w
        };
        if row_w > need {
            need = row_w.ceil();
        }
    }
    need.clamp(MIN_WIDTH.min(cap), cap)
}

/// Truncates `s` on Unicode grapheme boundaries so `measured_w(ts, &out) <= max_w + 0.5`,
/// returning `(shown, was_truncated)`. Never splits a ZWJ emoji or combining sequence.
fn cut_end(s: &str, ts: Ts, max_w: f32) -> (String, bool) {
    let max_w = if max_w.is_finite() { max_w.max(0.0) } else { 0.0 };
    if measured_w(ts, s) <= max_w + 0.5 {
        return (s.to_string(), false);
    }
    let gs: Vec<&str> = s.graphemes(true).collect();
    let mut best = String::from("…");
    let mut lo = 1usize;
    let mut hi = gs.len();
    while lo <= hi {
        let mid = (lo + hi) / 2;
        let prefix: String = gs[..mid].concat();
        let trimmed = prefix.trim_end_matches(|c: char| c.is_whitespace() || c == '…');
        let cand = format!("{trimmed}…");
        if measured_w(ts, &cand) <= max_w + 0.5 {
            best = cand;
            lo = mid + 1;
        } else {
            if mid == 0 {
                break;
            }
            hi = mid - 1;
        }
    }
    (best, true)
}

fn is_token_break_grapheme(g: &str) -> bool {
    matches!(g, "/" | "\\" | "-" | "_" | "?" | "&" | ":" | ".")
}

/// Wraps `text` into at most `max_lines` lines within `max_w` points using real shaped widths and
/// grapheme-safe breaking for unbreakable tokens (URLs, file paths, CJK, Arabic RTL, ZWJ emoji).
/// When clamped, guarantees the final line ends with `'…'` and fits inside `max_w`.
fn wrap_detail_lines(text: &str, max_w: f32, ts: Ts, max_lines: usize) -> (Vec<String>, bool) {
    let trimmed = text.trim();
    if trimmed.is_empty() || max_lines == 0 {
        return (vec![], false);
    }
    let max_w = if max_w.is_finite() { max_w.max(16.0) } else { 16.0 };
    let mut gs: Vec<&str> = Vec::new();
    let mut ascii_mono = ts.mono;
    for g in trimmed.graphemes(true) {
        if g == "\r\n" || g == "\r" || g == "\n" {
            gs.push("\n");
        } else {
            if ascii_mono && (!g.is_ascii() || g == "\t") {
                ascii_mono = false;
            }
            gs.push(g);
        }
    }
    if gs.is_empty() {
        return (vec![], false);
    }

    let adv = ts.size * MONO_ADVANCE;
    let columns = (max_w / adv).floor().max(1.0) as usize;
    let mut lines: Vec<String> = Vec::with_capacity(max_lines);
    let mut start = 0usize;
    let mut truncated = false;
    let mut buf = String::new();

    while start < gs.len() && lines.len() < max_lines {
        let on_last = lines.len() + 1 == max_lines;
        let mut last_break: Option<usize> = None;
        let mut soft_break: Option<usize> = None;
        let mut i = start;

        if ascii_mono {
            while i < gs.len() {
                let g = gs[i];
                if g == "\n" {
                    break;
                }
                let ws = is_ws_grapheme(g);
                let len = i - start;
                // Allow a single trailing space past the edge (matching Core Text), while breaking
                // long space runs so excessive spaces never overflow.
                if (!ws && len + 1 > columns) || (ws && (len >= columns + 1 || (len >= columns && i > start && is_ws_grapheme(gs[i - 1])))) {
                    break;
                }
                if ws && (i + 1 == gs.len() || !is_ws_grapheme(gs[i + 1])) {
                    last_break = Some(i + 1);
                } else if is_token_break_grapheme(g) && i > start {
                    soft_break = Some(i + 1);
                }
                i += 1;
            }
        } else {
            buf.clear();
            let mut est_w = 0.0f32;
            while i < gs.len() {
                let g = gs[i];
                if g == "\n" {
                    break;
                }
                let ws = is_ws_grapheme(g);
                buf.push_str(g);
                est_w += fallback_grapheme_w(g, adv);
                let over = if est_w > max_w * 0.5 || !g.is_ascii() || g == "\t" {
                    measured_w(ts, &buf) > max_w + 0.5
                } else {
                    false
                };
                if over {
                    if ws && i > start && !is_ws_grapheme(gs[i - 1]) {
                        last_break = Some(i + 1);
                        i += 1;
                        continue;
                    }
                    break;
                }
                if ws && (i + 1 == gs.len() || !is_ws_grapheme(gs[i + 1])) {
                    last_break = Some(i + 1);
                } else if is_cjk_grapheme(g) {
                    last_break = Some(i + 1);
                } else if is_token_break_grapheme(g) && i > start {
                    soft_break = Some(i + 1);
                }
                i += 1;
            }
        }

        if on_last {
            let overflowed_line = i < gs.len() && gs[i] != "\n";
            let more_after_nl = i < gs.len()
                && gs[i] == "\n"
                && gs[i + 1..].iter().any(|&g| g != "\n" && !is_ws_grapheme(g));
            if overflowed_line || more_after_nl {
                truncated = true;
                let end = i.max(start + 1).min(gs.len());
                let raw: String = gs[start..end].concat();
                let raw = raw.trim_end();
                let raw_gs: Vec<&str> = raw.graphemes(true).collect();
                let mut fitted = String::from("…");
                for k in (0..=raw_gs.len()).rev() {
                    let prefix: String = raw_gs[..k].concat();
                    let cleaned = prefix.trim_end_matches(|c: char| c.is_whitespace() || c == '…');
                    let cand = format!("{cleaned}…");
                    if measured_w(ts, &cand) <= max_w + 0.5 {
                        fitted = cand;
                        break;
                    }
                }
                lines.push(fitted);
                break;
            }
        }

        let end = if i >= gs.len() {
            gs.len()
        } else if gs[i] == "\n" {
            i
        } else if let Some(b) = last_break {
            b
        } else if let Some(b) = soft_break {
            b
        } else {
            i.max(start + 1)
        };
        let line: String = gs[start..end].concat();
        lines.push(line.trim_end().to_string());
        start = if end < gs.len() && gs[end] == "\n" { end + 1 } else { end };
    }

    (lines, truncated)
}

fn detail_block(detail: &str, detail_w: f32) -> gpui::Stateful<Div> {
    let (lines, truncated) = wrap_detail_lines(detail, detail_w, caption(), MAX_DETAIL_LINES);
    let mut block = div()
        .id("status-detail")
        .role(Role::Label)
        .aria_label(detail.to_string())
        .flex()
        .flex_col()
        .w(z(detail_w))
        .overflow_hidden();
    for line in lines {
        block = block.child(styled(caption(), hue::I10).child(line));
    }
    if truncated {
        let tip = detail.to_string();
        block = block.tooltip(move |_, cx| tooltip_view(tip.clone(), cx));
    }
    block
}

/// The slip at moment `t` (the Swift snapshots draw t = 1000).
#[cfg(any(test, feature = "tooling"))]
pub fn slip(s: &Slip, t: f64, scale: f32) -> Div {
    slip_live(s, t, None, scale)
}

/// The slip, its rows answering the pointer and clicks with `acts` (top tail, centred).
#[cfg(any(test, feature = "tooling"))]
pub fn slip_live(s: &Slip, t: f64, acts: Option<&Acts>, scale: f32) -> Div {
    slip_live_with(s, t, acts, Tail::default(), scale)
}

/// The slip with an explicit tail edge and offset (top on macOS / top taskbar, bottom above a
/// Windows taskbar, none beside a side taskbar).
pub fn slip_live_with(s: &Slip, t: f64, acts: Option<&Acts>, tail: Tail, scale: f32) -> Div {
    let w = width_for(s);
    let rule = || div().pl(z(10.0)).child(pen_rule(5, (w - 20.0).max(16.0), over(hue::I12, 0.85, ink::PAPER), 1.2));
    let (pt, pb) = match tail.edge {
        TailEdge::Top => (12.0 + TAIL, 8.0),
        TailEdge::Bottom => (12.0, 8.0 + TAIL),
        TailEdge::None => (12.0, 8.0),
    };
    let mut body = div().flex().flex_col().w(z(w)).pt(z(pt)).pb(z(pb));
    if let Some(page) = &s.page {
        let press = acts.map(|a| a.press);
        let head = crate::page::header_live(press, scale);
        body = body.child(head).child(rule()).child(crate::page::view_live_w(page, press, w, t, scale));
        return paper(body, w, tail, scale);
    }
    let visible_groups: Vec<Vec<&Command>> = s
        .groups
        .iter()
        .map(|group| group.iter().filter(|c| !single_line_clean(&c.title).is_empty()).collect::<Vec<_>>())
        .filter(|group| !group.is_empty())
        .collect();
    body = body.child(header(s, w, t, scale));
    if !visible_groups.is_empty() {
        body = body.child(rule());
    }
    let icon_room = visible_groups.iter().flatten().any(|c| c.icon.is_some());
    let mut seen_ids: HashSet<&'static str> = HashSet::new();
    let mut row_idx = 0usize;
    for (index, group) in visible_groups.into_iter().enumerate() {
        if index > 0 {
            body = body.child(div().pl(z(14.0)).py(z(3.0)).child(pen_rule(40 + index as i64, (w - 28.0).max(16.0), over(hue::I12, 0.3, ink::PAPER), 1.0)));
        }
        let mut g = div().flex().flex_col().px(z(6.0));
        for command in group {
            let (row_el, tip) = slip_row(s, command, w, icon_room, scale);
            let busy = s.busy.contains(&command.id);
            let full_title = single_line_clean(&command.title).into_owned();
            let mut r = if seen_ids.insert(command.id) {
                div().id(command.id)
            } else {
                div().id((command.id, row_idx))
            }
            .role(Role::MenuItem)
            .aria_label(full_title)
            .child(row_el);
            row_idx += 1;
            if let Some(tip) = tip {
                r = r.tooltip(move |_, cx| tooltip_view(tip.clone(), cx));
            }
            g = g.child(match acts {
                Some(a) if !busy => r.on_hover((a.hover)(command.id)).on_click((a.press)(command.id)).into_any_element(),
                _ => r.into_any_element(),
            });
        }
        body = body.child(g);
    }
    paper(body, w, tail, scale)
}

/// The paper, its cut edge and shadow behind; its tooth over everything, printed at paint time
/// for the size the slip came out.
fn paper(body: Div, slip_w: f32, tail: Tail, scale: f32) -> Div {
    // Reuse recent plates during opening spring zoom (`k != 1.0`) when height jitters by ±1–3 pt
    // due to child pixel rounding so spring frames don't multiply cached ~4 MB plates. Updated on
    // miss too so the very first opening spring (and state height changes) seed the reference.
    // Only the size is kept, and the plate is asked for again at it: through the print cache,
    // which records this window as using it, so its drops still reach this window's atlas.
    thread_local! {
        static LAST_PAPER: std::cell::Cell<Option<(f32, f32, f32, bool, (u8, i32))>> = const { std::cell::Cell::new(None) };
        static LAST_GRAIN: std::cell::Cell<Option<(f32, f32, f32, (u8, i32))>> = const { std::cell::Cell::new(None) };
    }
    let k = zoom();
    let solid = SOLID.with(|s| s.get());
    let tk = tail.key();
    let back = canvas(|_, _, _| (), move |b, _, window, _| {
        let (w, h) = ((f32::from(b.size.width) / k).round(), (f32::from(b.size.height) / k).round());
        if w < 1.0 || h < 1.0 {
            return;
        }
        let (img, pad) = LAST_PAPER.with(|l| {
            if (k - 1.0).abs() > 1e-4
                && let Some((lw, lh, ls, lsolid, ltk)) = l.get()
                && (w - lw).abs() <= 3.0 && (h - lh).abs() <= 3.0 && ls == scale && lsolid == solid && ltk == tk
            {
                return note_paper(lw, lh, tail, scale);
            }
            l.set(Some((w, h, scale, solid, tk)));
            note_paper(w, h, tail, scale)
        });
        let p = gpui::px(pad * k);
        let at = gpui::Bounds { origin: gpui::point(b.origin.x - p, b.origin.y - p), size: gpui::size(b.size.width + p * 2.0, b.size.height + p * 2.0) };
        let _ = window.paint_image(at, at, Default::default(), img, 0, false);
    }).absolute().top_0().left_0().size_full();
    let tooth = canvas(|_, _, _| (), move |b, _, window, _| {
        let (w, h) = ((f32::from(b.size.width) / k).round(), (f32::from(b.size.height) / k).round());
        if w < 1.0 || h < 1.0 {
            return;
        }
        let img = LAST_GRAIN.with(|l| {
            if (k - 1.0).abs() > 1e-4
                && let Some((lw, lh, ls, ltk)) = l.get()
                && (w - lw).abs() <= 3.0 && (h - lh).abs() <= 3.0 && ls == scale && ltk == tk
            {
                return note_grain(lw, lh, tail, scale);
            }
            l.set(Some((w, h, scale, tk)));
            note_grain(w, h, tail, scale)
        });
        let _ = window.paint_image(b, b, Default::default(), img, 0, false);
    }).absolute().top_0().left_0().size_full();
    div().relative().w(z(slip_w)).child(back).child(body).child(tooth)
}

fn slip_row(s: &Slip, c: &Command, slip_w: f32, icon_room: bool, scale: f32) -> (AnyElement, Option<String>) {
    let busy = s.busy.contains(&c.id);
    let lit = s.highlighted == Some(c.id) && !busy;
    let w = (slip_w - 12.0).max(40.0);
    let inner_w = (w - 20.0).max(20.0);
    let icon_w = if icon_room { 30.0 } else { 0.0 };
    let clean_title = single_line_clean(&c.title);
    let visible_keys: Vec<&str> = c.keys.iter().map(String::as_str).filter(|k| !k.trim().is_empty()).collect();
    let keys_w = keys_block_w(c);
    let max_keys_w = (inner_w - icon_w - 48.0).max(40.0);
    let keys_clipped = keys_w > max_keys_w;
    let used_keys_w = keys_w.min(max_keys_w);
    let title_budget = if !visible_keys.is_empty() {
        (inner_w - icon_w - used_keys_w - 16.0).max(16.0)
    } else {
        (inner_w - icon_w).max(16.0)
    };
    let (shown_title, title_cut) = cut_end(&clean_title, body(), title_budget);
    let tip = if title_cut || keys_clipped {
        if keys_clipped {
            let mut chord = match c.key_prefix.map(str::trim).filter(|p| !p.is_empty()) {
                Some(p) => format!("{p} {}", visible_keys.join(" ")),
                None => visible_keys.join(" "),
            };
            if let Some(s) = c.key_suffix.map(str::trim).filter(|s| !s.is_empty()) {
                chord.push(' ');
                chord.push_str(s);
            }
            Some(format!("{clean_title} ({chord})"))
        } else {
            Some(clean_title.into_owned())
        }
    } else {
        None
    };

    let mut r = div().flex().flex_row().w(z(w)).h(z(32.0)).px(z(10.0)).gap(z(8.0)).items_center();
    if let Some(icon) = c.icon {
        r = r.child(printed(22.0, 22.0, &icon.image_at(22.0, scale)));
    } else if icon_room {
        r = r.child(sized(22.0, 22.0));
    }
    let label_cell = div()
        .flex_1()
        .min_w(z(0.0))
        .h(z(32.0))
        .flex()
        .items_center()
        .overflow_hidden()
        .child(t(shown_title, body(), if lit { hue::I12 } else { hue::I11 }));
    r = r.child(label_cell);
    if !visible_keys.is_empty() {
        let mut ks = div().flex().flex_row().flex_none().gap(z(3.0)).items_center();
        if let Some(prefix) = c.key_prefix.map(str::trim).filter(|p| !p.is_empty()) {
            ks = ks.child(t(prefix, caption(), hue::I10));
        }
        for key in visible_keys {
            ks = ks.child(keycap(key, scale));
        }
        if let Some(suffix) = c.key_suffix.map(str::trim).filter(|s| !s.is_empty()) {
            let col_s = if suffix == "×2" { ink::PINK_TEXT } else { hue::I10 };
            ks = ks.child(t(suffix, caption(), col_s));
        }
        if keys_clipped {
            ks = ks.max_w(z(max_keys_w)).overflow_hidden();
        }
        r = r.child(ks);
    }
    let mut e = sized(w, 32.0);
    if lit {
        e = e.child(at(hand_fill(c.id.len() as i64 * 7, 0.6, w, 32.0, col(hue::I3)), 0.0, 0.0));
    }
    e = e.child(at(r, 0.0, 0.0));
    let el = if busy { e.opacity(0.4).into_any_element() } else { e.into_any_element() };
    (el, tip)
}

// MARK: - Header

fn header(s: &Slip, slip_w: f32, t: f64, scale: f32) -> Div {
    let band_w = (slip_w - 20.0).max(40.0);
    let (logo, _, logo_h) = letters::iris_logo(22.0, scale);
    let updating = s.updating.map(sanitize_progress);
    let stage = if updating.is_some() { Stage::Watering } else { s.setup_garden.unwrap_or(s.engine.stage()) };
    let progress = updating.unwrap_or(match s.engine { Engine::Downloading(f) => sanitize_progress(f), _ => 0.0 });
    // The garden at 56%, its bottom right on the band's edge, spilling 16 over.
    let (g, side) = garden::garden(stage, progress, updating, t, GARDEN_SCALE * zoom(), scale);
    let side = side / zoom();
    let pad = garden::PAD * GARDEN_SCALE;
    let title = s.status_title();
    let band = sized(band_w, BAND_H + 12.0)
        .child(at(div().id("status").role(Role::Label).aria_label(title).child(status_band_view(title, band_w, t, scale)), 0.0, 0.0))
        .child(at(logo, 12.0, BAND_H - 12.0 - logo_h))
        .child(at(printed(side, side, &g), band_w - garden::SIZE * GARDEN_SCALE - pad, BAND_H + 16.0 - garden::SIZE * GARDEN_SCALE - pad));
    let mut h = div().flex().flex_col().pl(z(10.0)).pr(z(10.0)).pb(z(12.0)).gap(z(8.0)).child(band);
    if let Some(detail) = s.status_detail() {
        let detail_w = (band_w - 12.0).max(24.0);
        h = h.child(div().pl(z(6.0)).pr(z(6.0)).child(detail_block(detail, detail_w)));
    }
    let fraction = updating.or(match s.engine { Engine::Downloading(f) => Some(sanitize_progress(f)), _ => None });
    if let Some(f) = fraction {
        h = h.child(div().pl(z(6.0)).child(progress_track(f, (band_w - 12.0).max(24.0), scale)));
    }
    h
}

/// Pure layout math for `progress_track`: returns `(bar_w, label_x, label_text)` with
/// `bar_w` capped so `label_x + brush_w(&label_text, 17.0) <= width` even at `100%` or on
/// narrow tracks, while staying identical to `(width - 44.0) * f` on normal states.
fn progress_layout(f: f64, width: f32) -> (f32, f32, String) {
    let width = if width.is_finite() { width.max(24.0) } else { 24.0 };
    let f = sanitize_progress(f) as f32;
    let label = format!("{}%", (f * 100.0) as i32);
    let label_w = brush_w(&label, 17.0).max(measured_w(brush(17.0), &label)).ceil();
    let max_bar = (width - 6.0 - label_w).max(4.0);
    let raw_w = ((width - 44.0).max(0.0) * f).max(16.0);
    let bar_w = raw_w.min(max_bar);
    let label_x = (bar_w + 6.0).min((width - label_w).max(0.0));
    (bar_w, label_x, label)
}

/// The air between the pen line and the share it stops for.
const TRACK_AIR: f32 = 6.0;

/// The two stretches of the pen line, `(from, to)`: up to the share, then on from its other side.
/// Nothing is ever drawn through the figure, or it reads as crossed out.
fn track_line(width: f32, label_x: f32, label_w: f32) -> [(f32, f32); 2] {
    let width = width.max(0.0);
    let stop = (label_x - TRACK_AIR).clamp(0.0, width);
    let on = (label_x + label_w + TRACK_AIR).clamp(stop, width);
    [(0.0, stop), (on, width)]
}

/// `ProgressTrack`: a pink marker swipe across a faint pen line, the share in brush at its tip,
/// in a gap the line leaves for it.
pub fn progress_track(f: f64, width: f32, scale: f32) -> Div {
    let width = if width.is_finite() { width.max(24.0) } else { 24.0 };
    let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    let (w, label_x, label) = progress_layout(f, width);
    // SwiftUI centres the line and the swipe in the box the brush figure makes (21.5 points,
    // its line rounded to a pixel), though the track keeps 18 of layout.
    let mid = (17.0 * BRUSH_LINE * scale).ceil() / scale / 2.0;
    let label_w = brush_w(&label, 17.0).max(measured_w(brush(17.0), &label));
    // One line seen through two windows, so it never wriggles as the figure moves along it.
    let line = track_line(width, label_x, label_w).into_iter().filter(|(from, to)| to - from > 0.5).map(|(from, to)| {
        let rule = pen_rule(91, width, over(hue::I12, 0.18, ink::PAPER), 1.0);
        at(sized(to - from, 5.0).overflow_hidden().child(at(rule, -from, 1.0)), from, mid - 2.5)
    });
    sized(width, 18.0)
        .children(line)
        .child(at(div().opacity(0.45).child(hand_printed_frame(92, 0.7, w, 12.0, ink::PINK, 92, scale)), 0.0, mid - 6.0))
        .child(at(t(label, brush(17.0), ink::PINK_TEXT), label_x, mid - line_box(17.0, BRUSH_LINE) / 2.0))
}

/// Geometry and caching spec for a sky `StatusBand` (shared by the menu-bar slip and Settings › Model).
pub struct StatusBandSpec {
    pub tag: &'static str,
    pub band_h: f32,
    pub font_size: f32,
    pub ghost_drop: f32,
    pub ghost_lower: f32,
    pub static_scroll: bool,
}

const SLIP_BAND: StatusBandSpec = StatusBandSpec {
    tag: "slip",
    band_h: BAND_H,
    font_size: 72.0,
    ghost_drop: 20.0,
    ghost_lower: 9.0,
    static_scroll: true,
};

/// `StatusBand`: the sky plate, the status as a ghost word in paper along its bottom edge, cut by
/// hand. When live (`t != 1000.0`), every status word scrolls smoothly left-to-right by translating
/// a cached single-cycle tile on the GPU (zero per-frame CPU rasterization or texture upload); when
/// frozen (snapshots, Reduce Motion, light mode at rest), it draws a single cached composite.
pub(crate) fn status_band_view(word: &str, w: f32, t: f64, scale: f32) -> Div {
    status_band_view_with(&SLIP_BAND, word, w, t, scale)
}

pub(crate) fn status_band_view_with(spec: &StatusBandSpec, word: &str, w: f32, t: f64, scale: f32) -> Div {
    let w = if w.is_finite() { w.max(24.0) } else { 24.0 };
    let t = if t.is_finite() { t } else { 1000.0 };
    let word: String = word.trim().to_uppercase().chars().take(48).collect();
    let band_h = spec.band_h;
    let size = spec.font_size;
    let live = (t - 1000.0).abs() > 1e-6;
    if !live || word.is_empty() {
        return sized(w, band_h).child(at(printed(w, band_h, &status_band_static(spec, &word, w, t, scale)), 0.0, 0.0));
    }
    let plate = Plate { w, h: band_h, scale };
    let sky = riso::cached(format!("{}-sky-{w}", spec.tag), &plate, || {
        let clip = plate.fill(&pen::hand_rect(21, 0.5, 0.0, true, 0.0, 0.0, w, band_h).skia().unwrap());
        riso::print_with(&plate, (120, 162, 220), 13, 1.0, 1.0, &clip, 1.0, |c| c)
    });
    let word_w = shape(&word, size).1;
    if word_w <= 0.0 {
        return sized(w, band_h).child(at(printed(w, band_h, &sky), 0.0, 0.0));
    }
    let (cycle, travelled, copies) = crate::parts::ticker_layout(w, word_w, size, t - 1000.0);
    let pad = 2.0;
    let tile_w = cycle + pad * 2.0;
    let tile_plate = Plate { w: tile_w, h: band_h, scale };
    let tile = riso::cached(format!("{}-ticker-{word}", spec.tag), &tile_plate, || {
        let font = FontRef::new(LONDRINA).unwrap();
        let m = font.metrics(Size::new(size), LocationRef::default());
        let baseline = band_h + spec.ghost_drop + m.descent + spec.ghost_lower;
        let mut glyphs = Mask::new(tile_plate.px().0, tile_plate.px().1).unwrap();
        let mut pen = crate::raster::GlyphOutline { b: PathBuilder::new(), x: pad, y: baseline };
        draw_text(&font, &word, size, &mut pen);
        let mut star_x = pad + word_w + size * crate::star::TICKER_GAP_RATIO / 2.0;
        if let Some(p) = pen.b.finish() {
            let b = p.bounds();
            star_x = (b.right() + b.left() + cycle) / 2.0;
            glyphs.fill_path(&p, FillRule::Winding, true, tile_plate.transform());
        }
        crate::star::fill_mask(&mut glyphs, &tile_plate, star_x, baseline - size * 0.35, crate::star::ticker_radius(size));
        let paper = ink::PAPER;
        let mut rgba = Vec::with_capacity(glyphs.data().len() * 4);
        for &g in glyphs.data() {
            let a = (g as f32 * 0.32).round().clamp(0.0, 255.0) as u8;
            rgba.extend_from_slice(&[paper.0, paper.1, paper.2, a]);
        }
        rgba
    });
    let mut strip = div()
        .absolute()
        .left(z(1.0))
        .top(z(1.0))
        .w(z((w - 2.0).max(0.0)))
        .h(z((band_h - 2.0).max(0.0)))
        .overflow_hidden();
    for k in 0..copies {
        let x = travelled - cycle + k as f32 * cycle - pad - 1.0;
        strip = strip.child(at(printed(tile_w, band_h, &tile), x, -1.0));
    }
    sized(w, band_h)
        .child(at(printed(w, band_h, &sky), 0.0, 0.0))
        .child(strip)
}

fn status_band_static(spec: &StatusBandSpec, word: &str, w: f32, t: f64, scale: f32) -> Pixels {
    let w = if w.is_finite() { w.max(24.0) } else { 24.0 };
    let t = if t.is_finite() { t.max(0.0) } else { 1000.0 };
    let word: String = word.trim().chars().take(48).collect();
    let band_h = spec.band_h;
    let size = spec.font_size;
    let plate = Plate { w, h: band_h, scale };
    let word_w = if word.is_empty() { 0.0 } else { shape(&word, size).1 };
    let key = if spec.static_scroll && !word.is_empty() && word_w > w - 8.0 {
        format!("{}-band-{word}-{w}-{t:.3}", spec.tag)
    } else {
        format!("{}-band-{word}-{w}", spec.tag)
    };
    riso::cached(key, &plate, || {
        let clip = plate.fill(&pen::hand_rect(21, 0.5, 0.0, true, 0.0, 0.0, w, band_h).skia().unwrap());
        // `ScreenPlate`: the full screen (grid 1, specks 1), not printed ink's lighter touch.
        let mut out = riso::print_with(&plate, (120, 162, 220), 13, 1.0, 1.0, &clip, 1.0, |c| c);
        if word.is_empty() || word_w <= 0.0 {
            return out;
        }
        let font = FontRef::new(LONDRINA).unwrap();
        let m = font.metrics(Size::new(size), LocationRef::default());
        let baseline = band_h + spec.ghost_drop + m.descent + spec.ghost_lower;
        let mut glyphs = Mask::new(plate.px().0, plate.px().1).unwrap();
        let put = |glyphs: &mut Mask, s: &str, x: f32| -> Option<(f32, f32)> {
            let mut pen = crate::raster::GlyphOutline { b: PathBuilder::new(), x, y: baseline };
            draw_text(&font, s, size, &mut pen);
            if let Some(p) = pen.b.finish() {
                let b = p.bounds();
                glyphs.fill_path(&p, FillRule::Winding, true, plate.transform());
                Some((b.left(), b.right()))
            } else {
                None
            }
        };
        if word_w <= w - 8.0 {
            put(&mut glyphs, &word, -4.0);
        } else {
            let gap = size * crate::star::TICKER_GAP_RATIO;
            let cycle = word_w + gap;
            let travelled = if spec.static_scroll { (t as f32 % (cycle / 26.0)) * 26.0 } else { 0.0 };
            let mut x = travelled - cycle;
            for _ in 0..3 {
                let star_x = match put(&mut glyphs, &word, x) {
                    Some((l, r)) => (r + l + cycle) / 2.0,
                    None => x + word_w + gap / 2.0,
                };
                crate::star::fill_mask(&mut glyphs, &plate, star_x, baseline - size * 0.35, crate::star::ticker_radius(size));
                x += cycle;
            }
        }
        let paper = [ink::PAPER.0, ink::PAPER.1, ink::PAPER.2];
        for (i, (c, g)) in out.chunks_exact_mut(4).zip(glyphs.data()).enumerate() {
            let a = *g as f32 / 255.0 * 0.32 * (clip.data()[i] as f32 / 255.0);
            for k in 0..3 {
                c[k] = (c[k] as f32 * (1.0 - a) + paper[k] as f32 * a).round() as u8;
            }
        }
        out
    })
}

/// `s` shaped as Core Text sets it (kerning included): each glyph and where it starts, and the width.
/// Cached per `(string, size)` so animated status bands never re-parse `rustybuzz::Face` every frame.
fn shape(s: &str, size: f32) -> (Vec<(u32, f32, f32)>, f32) {
    thread_local! {
        static SHAPED: std::cell::RefCell<std::collections::HashMap<(String, u32), (Vec<(u32, f32, f32)>, f32)>> =
            std::cell::RefCell::new(std::collections::HashMap::new());
    }
    let key = (s.to_string(), size.to_bits());
    if let Some(hit) = SHAPED.with(|m| m.borrow().get(&key).cloned()) {
        return hit;
    }
    let face = rustybuzz::Face::from_slice(LONDRINA, 0).unwrap();
    let k = size / face.units_per_em() as f32;
    let mut buf = rustybuzz::UnicodeBuffer::new();
    buf.push_str(s);
    let out = rustybuzz::shape(&face, &[], buf);
    let mut x = 0.0;
    let mut glyphs = Vec::new();
    for (info, pos) in out.glyph_infos().iter().zip(out.glyph_positions()) {
        glyphs.push((info.glyph_id, x + pos.x_offset as f32 * k, pos.y_offset as f32 * k));
        x += pos.x_advance as f32 * k;
    }
    let res = (glyphs, x);
    SHAPED.with(|m| {
        let mut map = m.borrow_mut();
        if map.len() >= 64 {
            map.clear();
        }
        map.insert(key, res.clone());
    });
    res
}

fn draw_text(font: &FontRef, s: &str, size: f32, pen: &mut crate::raster::GlyphOutline) {
    let outlines = font.outline_glyphs();
    let start = pen.x;
    let (glyphs, _) = shape(s, size);
    for (gid, x, y) in glyphs {
        if let Some(o) = outlines.get(skrifa::GlyphId::new(gid)) {
            pen.x = start + x;
            let base = pen.y;
            pen.y = base - y;
            let _ = o.draw(DrawSettings::unhinted(Size::new(size), LocationRef::default()), &mut *pen);
            pen.y = base;
        }
    }
}

// MARK: - The paper

/// `NoteShape`: a hand-cut slip with a tail at the top (macOS / top taskbar) or bottom
/// (Windows taskbar) pointing at the flower, or plain on a side taskbar.
fn note_shape(w: f32, h: f32, tail: Tail) -> Pen {
    note_shape_seeded(w, h, tail, true, 17)
}

pub(crate) fn note_shape_seeded(w: f32, h: f32, tail: Tail, draw_tail: bool, seed: i64) -> Pen {
    let w = if w.is_finite() { w.max(16.0) } else { 16.0 };
    let min_h = match tail.edge {
        TailEdge::Top | TailEdge::Bottom => TAIL + 16.0,
        TailEdge::None => 16.0,
    };
    let h = if h.is_finite() { h.max(min_h) } else { min_h };
    let mut rng = Rng::new(seed);
    let p1 = rng.f() * 6.3;
    let p2 = rng.f() * 6.3;
    let (bx, by, bw, bh) = match tail.edge {
        TailEdge::Top => (0.0, TAIL, w, h - TAIL),
        TailEdge::Bottom => (0.0, 0.0, w, h - TAIL),
        TailEdge::None => (0.0, 0.0, w, h),
    };
    let has_tail = draw_tail && tail.edge != TailEdge::None && bw >= 44.0;
    let offset = if tail.offset.is_finite() { tail.offset } else { 0.0 };
    let margin = 22.0f32.min(bw / 2.0);
    let cx = (bx + bw / 2.0 + offset).clamp(bx + margin, bx + bw - margin);
    let wob = |d: f32| 0.9 * ((d * 0.045 + p1).sin() * 0.6 + (d * 0.13 + p2).sin() * 0.4);
    let mut pts = Vec::new();
    let mut d = 0.0f32;
    let mut x = bx + 3.0;
    while x < bx + bw - 3.0 {
        if has_tail && tail.edge == TailEdge::Top && x > cx - 12.0 && x < cx + 12.0 {
            pts.push([cx - 11.0, by]);
            pts.push([cx - 2.0, 1.5]);
            pts.push([cx + 1.5, 0.5]);
            pts.push([cx + 11.0, by]);
            x = cx + 14.0;
            continue;
        }
        pts.push([x, by + wob(d)]);
        x += 7.0;
        d += 7.0;
    }
    let mut y = by + 3.0;
    while y < by + bh - 3.0 {
        pts.push([bx + bw + wob(d), y]);
        y += 7.0;
        d += 7.0;
    }
    x = bx + bw - 3.0;
    while x > bx + 3.0 {
        if has_tail && tail.edge == TailEdge::Bottom && x > cx - 12.0 && x < cx + 12.0 {
            pts.push([cx + 11.0, by + bh]);
            pts.push([cx + 1.5, h - 0.5]);
            pts.push([cx - 2.0, h - 1.5]);
            pts.push([cx - 11.0, by + bh]);
            x = cx - 14.0;
            continue;
        }
        pts.push([x, by + bh + wob(d)]);
        x -= 7.0;
        d += 7.0;
    }
    y = by + bh - 3.0;
    while y > by + 3.0 {
        pts.push([bx + wob(d), y]);
        y -= 7.0;
        d += 7.0;
    }
    Pen::catmull_rom(&pts, true)
}

/// Gaussian blur of a mask, `sigma` in pixels: three box blurs each way (Kovesi's method).
/// For wide soft drop shadows (`sigma >= 8.0` on plates `>= 64×64`), runs at 0.5× resolution and
/// bilinearly upsamples (4× fewer pixels & RAM, visually indistinguishable on soft shadows).
/// Vertical passes run on transposed row-major strips for L1 cache locality and SIMD vectorization.
pub fn blur(src: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    if w == 0 || h == 0 || src.len() < w.saturating_mul(h) || !sigma.is_finite() || sigma <= 0.0 {
        return src.to_vec();
    }
    if sigma >= 8.0 && w >= 64 && h >= 64 {
        let hw = w.div_ceil(2);
        let hh = h.div_ceil(2);
        let mut half = vec![0.0f32; hw * hh];
        for hy in 0..hh {
            let y0 = hy * 2;
            let y1 = (y0 + 1).min(h - 1);
            let r0 = &src[y0 * w..(y0 + 1) * w];
            let r1 = &src[y1 * w..(y1 + 1) * w];
            let dst = &mut half[hy * hw..(hy + 1) * hw];
            for hx in 0..hw {
                let x0 = hx * 2;
                let x1 = (x0 + 1).min(w - 1);
                dst[hx] = 0.25 * (r0[x0] + r0[x1] + r1[x0] + r1[x1]);
            }
        }
        let blurred = blur_exact(&half, hw, hh, sigma * 0.5);
        // Bilinear upsample back to full `(w, h)` aligning pixel centers `(x + 0.5) * 0.5 - 0.5`.
        let mut out = vec![0.0f32; w * h];
        for y in 0..h {
            let fy = ((y as f32 + 0.5) * 0.5 - 0.5).clamp(0.0, (hh - 1) as f32);
            let y0 = fy.floor() as usize;
            let y1 = (y0 + 1).min(hh - 1);
            let ty = fy - y0 as f32;
            let row0 = &blurred[y0 * hw..(y0 + 1) * hw];
            let row1 = &blurred[y1 * hw..(y1 + 1) * hw];
            let dst = &mut out[y * w..(y + 1) * w];
            for x in 0..w {
                let fx = ((x as f32 + 0.5) * 0.5 - 0.5).clamp(0.0, (hw - 1) as f32);
                let x0 = fx.floor() as usize;
                let x1 = (x0 + 1).min(hw - 1);
                let tx = fx - x0 as f32;
                let top = row0[x0] + (row0[x1] - row0[x0]) * tx;
                let bot = row1[x0] + (row1[x1] - row1[x0]) * tx;
                dst[x] = top + (bot - top) * ty;
            }
        }
        return out;
    }
    blur_exact(src, w, h, sigma)
}

fn blur_exact(src: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    // Box widths whose three passes give this sigma (Kovesi's method).
    let n = 3.0f32;
    let ideal = (12.0 * sigma * sigma / n + 1.0).sqrt();
    let mut wl = ideal.floor() as i32;
    if wl % 2 == 0 {
        wl -= 1;
    }
    let wu = wl + 2;
    let m = ((12.0 * sigma * sigma - n * (wl * wl) as f32 - 4.0 * n * wl as f32 - 3.0 * n) / (-4.0 * wl as f32 - 4.0)).round() as i32;
    let mut a = src.to_vec();
    let mut b = vec![0.0f32; w * h];
    let mut c = vec![0.0f32; w * h];
    for pass in 0..3 {
        let r = (((if pass < m { wl } else { wu }) - 1) / 2).max(0);
        // Horizontal rows -> transposed into `b` (`h` columns × `w` rows) so vertical pass is sequential.
        box_pass_rows_transpose(&a, &mut b, w, h, r);
        box_pass_rows_transpose(&b, &mut c, h, w, r);
        std::mem::swap(&mut a, &mut c);
    }
    a
}

/// One running-sum box blur of radius `r` along rows of a `w × h` buffer, writing transposed into
/// `out` (`h × w`) so the subsequent vertical pass also runs sequentially along contiguous rows.
fn box_pass_rows_transpose(src: &[f32], out: &mut [f32], w: usize, h: usize, r: i32) {
    let k = 1.0 / (2 * r + 1) as f32;
    let ru = r as usize;
    for y in 0..h {
        let row = &src[y * w..(y + 1) * w];
        let mut sum = 0.0f32;
        for &v in &row[..=ru.min(w - 1)] {
            sum += v;
        }
        for x in 0..w {
            out[x * h + y] = sum * k;
            let add = x + ru + 1;
            if add < w {
                sum += row[add];
            }
            if x >= ru {
                sum -= row[x - ru];
            }
        }
    }
}

/// The slip's paper, `pad` points of room round it for the shadow: the shadow cut away under
/// the note, the paper at 90% (the desktop shows through a little), the cut edge in a soft pen.
fn note_paper(w: f32, h: f32, tail: Tail, scale: f32) -> (Pixels, f32) {
    let w = if w.is_finite() { w.max(44.0) } else { 44.0 };
    let h = if h.is_finite() { h.max(TAIL + 16.0) } else { TAIL + 16.0 };
    let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    let pad = 40.0;
    let plate = Plate { w: w + 2.0 * pad, h: h + 2.0 * pad, scale };
    let opacity = if SOLID.with(|s| s.get()) { 1.0 } else { PAPER_OPACITY };
    let (te, toff) = tail.key();
    let px = riso::cached(format!("note-{w}-{h}-{opacity}-{te}-{toff}"), &plate, || {
        let (pw, ph) = plate.px();
        let (pwu, phu) = (pw as usize, ph as usize);
        let shape = note_shape(w, h, tail);
        let mask_at = |dx: f32, dy: f32, path: &Pen| {
            let mut m = Mask::new(pw, ph).unwrap();
            m.fill_path(&path.translated(pad + dx, pad + dy).skia().unwrap(), FillRule::Winding, true, plate.transform());
            m.data().iter().map(|v| *v as f32 / 255.0).collect::<Vec<f32>>()
        };
        let note = mask_at(0.0, 0.0, &shape);
        // The drop shadow: the note pulled in 10 at the sides, dropped 9, blurred; and a contact line.
        // Omit the tail notch on `narrow` when `tail.offset` clamps near an edge (where `narrow`'s
        // 10 pt inset would misalign its tail by 10 pt and cast a ghost shadow ear beside the real tail).
        let narrow_w = (w - 20.0).max(16.0);
        let off = if tail.offset.is_finite() { tail.offset } else { 0.0 };
        let narrow_tail_aligned = narrow_w >= 44.0 && off.abs() <= (w / 2.0 - 32.0).max(0.0);
        let narrow = note_shape_seeded(narrow_w, h, tail, narrow_tail_aligned, 17);
        let far = blur(&mask_at(10.0, 9.0, &narrow), pwu, phu, 9.0 * scale);
        let near = blur(&mask_at(0.0, 1.0, &shape), pwu, phu, 0.8 * scale);
        let path = shape.translated(pad, pad).skia().unwrap();
        let mut line = Pixmap::new(pw, ph).unwrap();
        let mut paint = Paint::default();
        paint.set_color_rgba8(0, 0, 0, 255);
        paint.anti_alias = true;
        line.stroke_path(&path, &paint, &tiny_skia::Stroke { width: 1.0, ..Default::default() }, plate.transform(), None);
        let mut out = vec![0u8; pwu * phu * 4];
        for i in 0..pwu * phu {
            let mut shadow = (1.0 - (1.0 - far[i] * 0.2) * (1.0 - near[i] * 0.12)) * (1.0 - note[i]);
            // Bottom-tailed slips sit right above the taskbar with zero bottom window padding
            // so the window never steals clicks from tray icons; feather the drop shadow cleanly
            // over the last 5 pt before the tail tip so there is never a hard clip line.
            if tail.edge == TailEdge::Bottom {
                let y_pt = (i / pwu) as f32 / scale - pad;
                if y_pt > h - 5.0 {
                    let f = ((h - y_pt) / 5.0).clamp(0.0, 1.0);
                    shadow *= f * f * (3.0 - 2.0 * f);
                }
            }
            // Shadow (black), then paper at 90%, then the edge in ink at 18%, source-over.
            let mut c = [0.0f32; 3];
            let mut a = shadow;
            let lay = |c: &mut [f32; 3], a: &mut f32, rgb: Rgb8, alpha: f32| {
                let oa = alpha + *a * (1.0 - alpha);
                if oa > 0.0 {
                    for (k, v) in [rgb.0, rgb.1, rgb.2].iter().enumerate() {
                        c[k] = (*v as f32 * alpha + c[k] * *a * (1.0 - alpha)) / oa;
                    }
                }
                *a = oa;
            };
            lay(&mut c, &mut a, ink::PAPER, note[i] * opacity);
            lay(&mut c, &mut a, ink::INK, line.pixels()[i].alpha() as f32 / 255.0 * 0.18);
            out[i * 4..i * 4 + 4].copy_from_slice(&[c[0].round() as u8, c[1].round() as u8, c[2].round() as u8, (a * 255.0).round() as u8]);
        }
        out
    });
    (px, pad)
}

/// The paper's tooth over the note, clipped to it.
fn note_grain(w: f32, h: f32, tail: Tail, scale: f32) -> Pixels {
    let w = if w.is_finite() { w.max(44.0) } else { 44.0 };
    let h = if h.is_finite() { h.max(TAIL + 16.0) } else { TAIL + 16.0 };
    let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    let plate = Plate { w, h, scale };
    let (te, toff) = tail.key();
    riso::cached(format!("note-grain-{w}-{h}-{te}-{toff}"), &plate, || {
        let grain = riso::grain_rgba(w, h, scale, 0.22);
        let clip = plate.fill(&note_shape(w, h, tail).skia().unwrap());
        let mut out = grain;
        for (c, m) in out.chunks_exact_mut(4).zip(clip.data()) {
            c[3] = ((c[3] as u32 * *m as u32 + 127) / 255) as u8;
        }
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_slip(groups: Vec<Vec<Command>>) -> Slip {
        Slip {
            engine: Engine::Ready,
            groups,
            highlighted: None,
            busy: vec![],
            setup_line: None,
            setup_garden: None,
            update_line: None,
            problem_line: None,
            updating: None,
            page: None,
        }
    }

    fn cmd(id: &'static str, title: &'static str, keys: &[&str], key_prefix: Option<&'static str>, icon: Option<Icon>) -> Command {
        Command {
            id,
            title: Cow::Borrowed(title),
            keys: keys.iter().map(|s| (*s).to_string()).collect(),
            key_prefix,
            key_suffix: None,
            icon,
        }
    }

    #[test]
    fn report_this_is_a_row_only_while_iris_keeps_stopping() {
        let ids = |stopping| super::with_report(rows_for_engine(false, true, Engine::Idle, None), stopping).concat().into_iter().map(|c| c.id).collect::<Vec<_>>();
        assert!(!ids(false).contains(&"report"));
        assert_eq!(ids(true), ["check", "quick", "model", "report", "settings", "update", "quit"]);
    }

    #[test]
    fn setup_row_only_shows_while_setup_is_incomplete() {
        let incomplete: Vec<&str> = rows(false, false, false).into_iter().flatten().map(|c| c.id).collect();
        assert!(incomplete.contains(&"setup"), "unfinished setup must surface Finish setup…");

        let complete: Vec<&str> = rows(false, true, true).into_iter().flatten().map(|c| c.id).collect();
        assert!(!complete.contains(&"setup"), "completed slip should not show Setup…");
        assert!(complete.contains(&"settings"));
        assert!(complete.contains(&"update"));
        assert!(complete.contains(&"quit"));
    }

    #[test]
    fn width_for_preserves_demo_baseline_widens_long_rows_and_caps_max() {
        set_max_width(MAX_WIDTH);

        // Default macOS & Windows rows stay at exact WIDTH (286 pt) for zero regression.
        let mac = sample_slip(rows_with_update(false, true, true, Some("Get the new Iris…")));
        assert_eq!(width_for(&mac), WIDTH);

        let win_default = sample_slip(vec![vec![
            cmd("check", "Check text", &["Ctrl", "Alt", "G"], None, Some(Icon::Tones)),
            cmd("quick", "Quick Fix", &["Ctrl", "Ctrl"], None, Some(Icon::Wand)),
        ]]);
        assert_eq!(width_for(&win_default), WIDTH);

        // Windows 4-key chord widens smoothly past 286 without hitting MAX_WIDTH.
        let win_four = sample_slip(vec![vec![
            cmd("check", "Check text", &["Ctrl", "Alt", "Shift", "G"], None, Some(Icon::Tones)),
        ]]);
        let w4 = width_for(&win_four);
        assert!(w4 > WIDTH && w4 < MAX_WIDTH, "expected widened width in (286, 360), got {w4}");

        // Long key-less command title widens the slip (previously ignored!) up to MAX_WIDTH.
        let long_keyless = sample_slip(vec![vec![
            cmd("update", "Get Iris 0.12.0-beta.12 (Apple Silicon)…", &[], None, Some(Icon::Updates)),
        ]]);
        assert_eq!(width_for(&long_keyless), MAX_WIDTH);

        // Medium key-less title widens proportionally without capping prematurely.
        let med_keyless = sample_slip(vec![vec![
            cmd("update", "Get Iris 0.12.0-beta.12 (Arm64)…", &[], None, Some(Icon::Updates)),
        ]]);
        let wm = width_for(&med_keyless);
        assert!(wm > WIDTH && wm <= MAX_WIDTH, "expected medium keyless title to widen cleanly: {wm}");

        // Pathological chord + German compound title never blows past MAX_WIDTH.
        let huge_chord = sample_slip(vec![vec![
            cmd("custom", "Benachrichtigungseinstellungen", &["Ctrl", "Alt", "Shift", "Win", "Backspace"], None, Some(Icon::Model)),
        ]]);
        assert_eq!(width_for(&huge_chord), MAX_WIDTH);

        // Responsive screen width cap clamps below WIDTH on narrow / 200%-zoomed screens.
        set_max_width(max_width_for_screen(260.0));
        assert_eq!(width_for(&mac), 244.0);
        set_max_width(MAX_WIDTH);
    }

    #[test]
    fn the_pen_line_never_runs_through_the_share() {
        for width in [24.0f32, 60.0, 180.0, 286.0, 608.0, 1200.0] {
            for pct in 0..=100 {
                let (_, x, label) = progress_layout(pct as f64 / 100.0, width);
                let w = brush_w(&label, 17.0).max(measured_w(brush(17.0), &label));
                for (from, to) in track_line(width, x, w) {
                    assert!(from <= to && from >= 0.0 && to <= width, "{width} {pct}: {from}..{to}");
                    assert!(to <= from || to <= x || from >= x + w, "{width} {pct}: {from}..{to} runs through {x}..{}", x + w);
                }
            }
        }
    }

    #[test]
    fn progress_track_guards_non_finite_and_keeps_100_percent_in_bounds() {
        let width = 254.0;
        // Normal Demo states (0.42 and 0.8) stay bit-identical to `(width - 44.0) * f`.
        let (w42, x42, l42) = progress_layout(0.42, width);
        assert_eq!(l42, "42%");
        assert!((w42 - ((width - 44.0) * 0.42)).abs() < 1e-3);
        assert!((x42 - (w42 + 6.0)).abs() < 1e-3);

        let (w80, x80, l80) = progress_layout(0.8, width);
        assert_eq!(l80, "80%");
        assert!((w80 - ((width - 44.0) * 0.8)).abs() < 1e-3);
        assert!((x80 - (w80 + 6.0)).abs() < 1e-3);

        // 100% and >1.0 never overflow past `width`.
        for f in [1.0, 1.5] {
            let (w, x, label) = progress_layout(f, width);
            assert_eq!(label, "100%");
            let lw = brush_w(&label, 17.0);
            assert!(x + lw <= width + 0.5, "100% label overflowed: x={x}, lw={lw}, width={width}");
            assert!(w >= 4.0 && w.is_finite());
        }

        // NaN, +/-inf, and negative fractions safely clamp to 0%.
        for f in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.5, 0.0] {
            let (w, x, label) = progress_layout(f, width);
            assert_eq!(label, "0%", "bad label for f={f}");
            assert!(w >= 4.0 && w.is_finite() && x.is_finite());
            // Building the element itself must never panic Plate/Mask.
            let _ = progress_track(f, width, 2.0);
        }

        // Narrow track width still fits 100% without overflowing.
        let narrow = 96.0;
        let (wn, xn, ln) = progress_layout(1.0, narrow);
        assert_eq!(ln, "100%");
        assert!(wn >= 4.0 && xn + brush_w(&ln, 17.0) <= narrow + 0.5, "narrow overflow: wn={wn}, xn={xn}");
        let _ = progress_track(1.0, 12.0, 2.0);
        let _ = progress_track(f64::NAN, f32::NAN, 0.0);
    }

    #[test]
    fn detail_wrapping_clamps_three_lines_breaks_unbreakables_and_filters_blanks() {
        let w = 254.0;
        let ts = caption();

        // Demo detail strings fit cleanly without truncation.
        let (setup_lines, setup_cut) = wrap_detail_lines("Step 2 of 3: get the model.", w, ts, MAX_DETAIL_LINES);
        assert!(!setup_cut && setup_lines == vec!["Step 2 of 3: get the model."]);

        let (hard_lines, hard_cut) = wrap_detail_lines("A new Iris fixes an issue. Update when you can.", w, ts, MAX_DETAIL_LINES);
        assert!(!hard_cut && hard_lines.len() <= 2 && hard_lines.join(" ") == "A new Iris fixes an issue. Update when you can.", "{hard_lines:?}");

        // Blank / whitespace-only status details are filtered out cleanly.
        let mut s = sample_slip(vec![]);
        s.problem_line = Some("   \n\t  ".into());
        assert_eq!(s.status_detail(), None);
        assert_eq!(s.status_title(), "Ready");

        // Long unbreakable URL + path + CJK clamps to max 3 lines with guaranteed trailing ellipsis.
        let monster = "Couldn't load model for bartholomew.fitzgerald@northwind-industries-holdings.example.com at /Users/aleksandra/Library/Application Support/Iris/models/gemma-3-4b-instruct.gguf\nSee https://example.com/workspaces/acme/projects/q3-launch/docs/9f8e7d6c5b4a?tab=comments&filter=unresolved\n王秀英：无法读取本地模型缓存目录，请检查磁盘权限或释放空间后再试。";
        let (lines, cut) = wrap_detail_lines(monster, w, ts, MAX_DETAIL_LINES);
        assert!(cut && lines.len() == MAX_DETAIL_LINES, "expected 3 clamped lines, got {lines:?}");
        assert!(lines.last().unwrap().ends_with('…'), "line 3 must end with ellipsis: {:?}", lines.last());
        for line in &lines {
            assert!(measured_w(ts, line) <= w + 0.5, "line overflowed {w}: {line:?} ({})", measured_w(ts, line));
        }

        // Pure CJK without spaces wraps cleanly inside `w`.
        let cjk = "王秀英：无法读取本地模型缓存目录，请检查磁盘权限或释放空间后再试，如果问题持续存在请联系支持团队并附上诊断日志和完整错误详情。";
        let (cjk_lines, cjk_cut) = wrap_detail_lines(cjk, w, ts, MAX_DETAIL_LINES);
        assert!(cjk_lines.len() >= 2 && cjk_lines.len() <= MAX_DETAIL_LINES, "got {cjk_lines:?}");
        if cjk_cut {
            assert!(cjk_lines.last().unwrap().ends_with('…'));
        }
        for line in &cjk_lines {
            assert!(measured_w(ts, line) <= w + 0.5, "CJK line overflowed {w}: {line:?}");
        }

        // ZWJ emoji is never bisected across wrap or truncation boundaries.
        let zwj = "Error opening 👩🏽‍💻👩🏽‍💻👩🏽‍💻👩🏽‍💻👩🏽‍💻👩🏽‍💻👩🏽‍💻👩🏽‍💻👩🏽‍💻👩🏽‍💻👩🏽‍💻👩🏽‍💻👩🏽‍💻👩🏽‍💻👩🏽‍💻👩🏽‍💻👩🏽‍💻👩🏽‍💻👩🏽‍💻👩🏽‍💻👩🏽‍💻👩🏽‍💻👩🏽‍💻👩🏽‍💻👩🏽‍💻👩🏽‍💻👩🏽‍💻👩🏽‍💻👩🏽‍💻👩🏽‍💻";
        let (zwj_lines, _) = wrap_detail_lines(zwj, w, ts, MAX_DETAIL_LINES);
        assert!(!zwj_lines.is_empty() && zwj_lines.len() <= MAX_DETAIL_LINES);
        for line in &zwj_lines {
            // Every partial woman/laptop/ZWJ sequence must only appear as the complete cluster.
            let stripped = line.replace("👩🏽‍💻", "");
            assert!(!stripped.contains('\u{200d}') && !stripped.contains('💻') && !stripped.contains('👩'), "ZWJ split in {line:?}");
        }

        // Explicit 5-line string clamps to 3 lines with ellipsis on line 3.
        let (nl_lines, nl_cut) = wrap_detail_lines("Line 1\nLine 2\nLine 3\nLine 4\nLine 5", w, ts, MAX_DETAIL_LINES);
        assert!(nl_cut && nl_lines == vec!["Line 1", "Line 2", "Line 3…"]);
    }

    #[test]
    fn empty_groups_and_blank_titles_and_cut_end_behave_cleanly() {
        // Blank update_label falls back to default "Check for Updates…" instead of vanishing.
        let fallback_rows = rows_with_update(false, true, true, Some("   "));
        let update_cmd = fallback_rows.iter().flatten().find(|c| c.id == "update").unwrap();
        assert_eq!(update_cmd.title, "Check for Updates…");

        // Building a slip with empty groups, blank command titles, and duplicate IDs never panics.
        let weird = sample_slip(vec![
            vec![],
            vec![
                cmd("blank1", "", &["⌘", "A"], None, Some(Icon::Tones)),
                cmd("blank2", "   \n\t ", &[], None, None),
            ],
            vec![],
            vec![
                cmd("dup", "First command", &[], None, Some(Icon::General)),
                cmd("dup", "Second command with emoji 👩🏽‍💻 Đặng Thị Ngọc Hân (中文模型) and very long suffix", &[], None, Some(Icon::Model)),
            ],
            vec![],
        ]);
        let _ = slip(&weird, 1000.0, 2.0);
        let all_empty = sample_slip(vec![vec![], vec![]]);
        let _ = slip(&all_empty, 1000.0, 2.0);

        // `cut_end` preserves ZWJ clusters and avoids double ellipsis.
        let (cut, was_cut) = cut_end("Free model memory — 👩🏽‍💻 Đặng Thị Ngọc Hân (中文模型)…", body(), 180.0);
        assert!(was_cut && cut.ends_with('…') && !cut.ends_with("……"));
        assert!(measured_w(body(), &cut) <= 180.5);
    }

    #[test]
    fn note_shape_paper_and_status_band_handle_small_widths_and_extreme_tails() {
        for edge in [TailEdge::Top, TailEdge::Bottom, TailEdge::None] {
            for offset in [-10_000.0, -140.0, 0.0, 140.0, 10_000.0, f32::NAN, f32::INFINITY] {
                let tail = Tail { edge, offset };
                for (w, h) in [(0.0, 0.0), (-10.0, -5.0), (20.0, 20.0), (44.0, 40.0), (286.0, 320.0)] {
                    let p = note_shape(w, h, tail);
                    assert!(p.skia().is_some(), "degenerate note_shape for {edge:?} off={offset} {w}x{h}");
                }
                let _ = note_paper(30.0, 30.0, tail, 1.0);
                let _ = note_grain(30.0, 30.0, tail, 1.0);
            }
        }
        // Status band survives empty, overlong, and narrow inputs in both static and live modes.
        let _ = status_band_static(&SLIP_BAND, "", 0.0, f64::NAN, 1.0);
        let _ = status_band_static(&SLIP_BAND, &"W".repeat(200), 24.0, -5.0, 1.0);
        let _ = status_band_view("", 0.0, 1001.5, 1.0);
        let _ = status_band_view("Something's off", 266.0, 1001.5, 1.0);
        // Blur survives empty / zero-sigma inputs without panicking.
        assert!(blur(&[], 0, 0, 3.0).is_empty());
        assert_eq!(blur(&[1.0, 0.5], 2, 1, 0.0), vec![1.0, 0.5]);
        assert_eq!(blur(&[1.0, 0.5], 2, 1, f32::NAN), vec![1.0, 0.5]);
    }

    #[test]
    fn a_taken_shortcut_names_the_keys_and_who_has_them() {
        use crate::hotkey::{Action, Conflict, Holder};
        use crate::store::{KeyCombo, Trigger};
        let quick = Trigger::Keys(KeyCombo::QUICK_FIX);
        let c = |by| Some(Conflict { action: Action::QuickFix, trigger: quick, by });
        let line = |both| conflict_line(both).unwrap();
        let (app, mac) = (line([None, c(Holder::App)]), line([None, c(Holder::System)]));
        assert!(app.starts_with("Another app uses ") && mac.starts_with("macOS uses "), "{app} / {mac}");
        assert!(line([c(Holder::App); 2]).starts_with("Other apps use both"));
        assert!(line([c(Holder::App), c(Holder::System)]).starts_with("Both your shortcuts"));
        assert_eq!(conflict_line([None; 2]), None);
        let hint = |hidden| conflict_hint([None, c(Holder::App)], hidden).unwrap();
        assert!(hint(false).contains(&crate::keys::trigger_inline(quick)) && hint(false).ends_with("Open me to change it."));
        assert!(hint(true).ends_with("Open Iris from Applications to change it."), "no flower to open");
        assert!(conflict_hint([c(Holder::App); 2], false).unwrap().ends_with("Open me to change them."));
    }

    #[test]
    fn listener_blocked_line_covers_open_and_quick_fix_gestures() {
        use crate::store::{KeyCombo, SingleKey, Trigger};
        let keys = Trigger::Keys(KeyCombo::OPEN);
        let qf_tap = Trigger::TapTwice(SingleKey::LeftControl);
        let open_tap = Trigger::TapTwice(SingleKey::RightOption);
        // Keys-only shortcuts never show a gesture listener notice.
        assert_eq!(listener_blocked_line(keys, None), None);
        assert_eq!(listener_blocked_line(keys, Some(Trigger::Keys(KeyCombo::QUICK_FIX))), None);
        // Default Quick Fix gesture is surfaced when Open Iris is a chord.
        let qf_line = listener_blocked_line(keys, Some(qf_tap)).unwrap();
        assert!(qf_line.contains("doesn't reach Iris yet. Fix it in Settings."), "got: {qf_line}");
        // Open Iris gesture takes precedence when both are gestures.
        let open_line = listener_blocked_line(open_tap, Some(qf_tap)).unwrap();
        assert!(open_line.contains("right") && open_line.contains("twice"), "got: {open_line}");
    }
}


