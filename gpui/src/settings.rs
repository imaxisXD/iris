//! Settings (`SettingsView`): one printed page. The rail of pages and the chosen page share the
//! paper with a faint pen line between them; each page has a running head, a stepped headline,
//! its lettering in the corner (a ghost word behind, a hand word across it), numbered sections
//! of rows, and ends on a pink foot with its folio.
//!
//! The Rune copy's Settings in GPUI. What Rune sets in Martian Mono at a weight or width GPUI
//! has no cut for (the headline and folio at width 75, the sign-off at 600, the section folios
//! at 300, the words up the rule at 600 and width 100) is printed from the variable font's
//! outlines (`parts::martian_line`). What is turned (the Report a bug arrow, the words up
//! the rule) is printed whole, turned.

use std::rc::Rc;

use gpui::{App, ClickEvent, Div, HoverListenerMode, InteractiveElement, IntoElement, ParentElement, Role, StatefulInteractiveElement, Styled, Window, WindowControlArea, div};
use tiny_skia::{FillRule, PathBuilder, Rect, Transform};

use crate::icon_moves;
use crate::icons::Icon;
use crate::interact::Live;
use crate::letters::{self, Ghost};
use crate::parts::*;
use crate::pen;
use crate::raster::Sheet;
use crate::riso::{self, Plate, col, hue, ink, over};

pub const WIDTH: f32 = 940.0;
pub const MIN_WIDTH: f32 = 680.0;
pub const MIN_HEIGHT: f32 = 420.0;
pub const RAIL: f32 = 214.0;
const PAGE_MAX: f32 = 700.0;
const LETTERING_INSET: f32 = 87.0;
const GHOST_SIZE: f32 = 124.0;
const FOOT_H: f32 = 114.0;
/// The live window's height under its title band.
pub const LIVE_H: f32 = 740.0;
/// The paper band the live window drags by.
pub const TITLE_BAR: f32 = 28.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    General,
    Shortcuts,
    Tones,
    Words,
    Apps,
    Model,
    Privacy,
    Updates,
    About,
}

pub const PAGES: [Page; 9] = [Page::General, Page::Shortcuts, Page::Tones, Page::Words, Page::Apps, Page::Model, Page::Privacy, Page::Updates, Page::About];

impl Page {
    pub fn index(self) -> usize {
        PAGES.iter().position(|p| *p == self).unwrap()
    }
    pub fn title(self) -> &'static str {
        ["General", "Shortcuts", "Tones", "Words", "Apps", "Model & memory", "Privacy", "Updates", "About"][self.index()]
    }
    /// The scene name the snapshots know the page by (`settings-general`, …).
    pub fn slug(self) -> &'static str {
        ["general", "shortcuts", "tones", "words", "apps", "model", "privacy", "updates", "about"][self.index()]
    }
    pub fn from_slug(s: &str) -> Option<Page> {
        PAGES.iter().copied().find(|p| p.slug() == s)
    }
    /// The Swift picture's height in points (a snapshot draws the page whole), for a snapshot
    /// that doesn't give its size. These move with the pages (Updates with every changelog entry).
    #[cfg(feature = "tooling")]
    pub fn snapshot_height(self) -> f32 {
        let general = if crate::keys::is_mac() { 1798.0 } else { 1715.0 };
        [general, 1380.0, 1111.0, 729.0, 829.0, 1252.0, 627.0, 1630.0, 1350.0][self.index()]
    }
    fn icon(self) -> Icon {
        [Icon::General, Icon::Shortcuts, Icon::Tones, Icon::Words, Icon::Apps, Icon::Model, Icon::Privacy, Icon::Updates, Icon::About][self.index()]
    }
    fn heading(self) -> [&'static str; 2] {
        [["How Iris", "behaves"], ["Keys for", "your hands"], ["Tones based", "on your words"], ["Words to", "never change"],
         ["Where Iris", "works"], ["The model", crate::words::w("on this Mac")], ["Nothing", "leaves here"], ["What's new", "in Iris"], ["Who made", "Iris"]][self.index()]
    }
    fn running_head(self) -> [String; 3] {
        let n = format!("{:02} of {:02}", self.index() + 1, PAGES.len());
        let [a, b] = [["When and where Iris shows up", "Changes save right away"], ["The keys that call Iris", "And the keys in its panel"],
                      ["How each rewrite sounds", "Names and links stay as written"], ["Names and terms to keep", "Iris never changes them"],
                      ["Where Iris reads text", "Turn it off in any app"], [crate::words::w("What runs on this Mac"), "Downloaded once"],
                      ["What Iris can see", "Your text stays here"], ["New versions and what changed", "Straight from GitHub"],
                      ["Who made Iris and why", "Free and open source"]][self.index()];
        [n, a.into(), b.into()]
    }
    /// The corner's two words. Lettering, never a status: they have to be true whatever the page says
    /// ("Latest" stood over "Update Iris needed").
    fn lettering(self) -> (&'static str, &'static str, Ghost) {
        [("Habits", "Basics", Ghost::Khaki), ("Touch", "Press", Ghost::Sky), ("Sound", "Tones", Ghost::Pink), ("Words", "Keep", Ghost::Tan),
         ("Places", "Where", Ghost::Sky), ("Own", "Model", Ghost::Khaki), ("Yours", "Private", Ghost::Pink), ("New", "Things", Ghost::Sky),
         ("Story", "Thanks", Ghost::Tan)][self.index()]
    }
}

/// The settings people can change here. `Default` is what the Swift app's snapshots set (every
/// snapshot draws it); the live window fills it from the settings saved on this Mac (`live`).
#[derive(Clone, Debug)]
pub struct Values {
    pub placement: usize,
    /// The tones the panel shows (id, name): what Starts in offers.
    pub modes: Vec<(String, String)>,
    /// Which of `modes` the panel starts in.
    pub starts_in: usize,
    pub show_changes: bool,
    /// Each change can be undone on its own; it needs `show_changes`, since a mark is what's clicked.
    pub undo_one: bool,
    pub panel_when_clean: bool,
    /// Remember checked answers: 0 = Off, 1 = While open, 2 = Recent ones.
    pub answer_cache: usize,
    pub notes: [bool; 5],
    pub open_at_login: bool,
    /// What macOS still needs before Iris opens at login.
    pub login_problem: Option<String>,
    /// macOS: hide the flower from the menu bar (open Iris from Spotlight or Applications to reach Settings).
    pub hide_menu_bar_icon: bool,
    /// True when a Hard update temporarily overrides `hide_menu_bar_icon` to keep the flower visible.
    pub flower_forced_visible: bool,
    /// The shortcuts another app or macOS answers to (`hotkey::conflicts()`).
    pub conflicts: crate::hotkey::Conflicts,
    /// Whether Tap twice / Hold listening is active or blocked on macOS permissions.
    pub listener_status: crate::hotkey::ListenerStatus,
    /// The note demo live: the clip on the stage and how far into it (none: held as the
    /// snapshot holds it).
    pub demo: Option<(crate::pages::notes::Note, f64)>,
    /// The keys the demo shows (Quick Fix's, or Open Iris's when Quick Fix is off).
    pub demo_keys: Vec<crate::pages::notes::Cap>,
    /// Gesture kind shown in NoteDemo's "you press" scrap.
    pub demo_gesture: crate::pages::notes::DemoGesture,
    /// Shortcuts: Open Iris, Quick Fix (none: off), the active scrap recorder, and Try Bench stage.
    pub open_shortcut: crate::store::Trigger,
    pub quick_fix: Option<crate::store::Trigger>,
    pub panel_keys: crate::panel_keys::Keymap,
    pub recording: Option<crate::pages::shortcuts::Recording>,
    pub bench: crate::pages::shortcuts::BenchState,
    /// Every tone in order, hidden ones included, with the key that picks it in the panel.
    pub tones: Vec<ToneRow>,
    pub style_rules: Vec<String>,
    pub glossary: Rc<[String]>,
    /// The apps Iris is off in (bundle ID, name), and the apps with a tone of their own
    /// (bundle ID, tone ID).
    pub excluded: Vec<(String, String)>,
    pub per_app: Vec<(String, String)>,
    /// The model page (none: as the Swift snapshot finds this Mac).
    pub model: Option<crate::pages::model::Live>,
    pub idle_minutes: u32,
    pub load_at_launch: bool,
    pub light_mode: bool,
    /// The text fields, live (none in a snapshot: an empty well).
    pub fields: Option<Fields>,
    /// What Check for Updates came back with, live.
    pub update_check: Option<crate::pages::updates::Check>,
    /// Checkout build progress (`Phase::Updating`), 0.0..=1.0 when building a new Iris.
    pub update_progress: Option<f64>,
    /// True when the available release is already verified and staged on disk (`Install & reopen`).
    pub update_staged: bool,
    /// Automatic background update check toggle (default on; opt-out in Settings › Updates).
    pub auto_check_updates: bool,
    /// Single-flight release installer progress (downloads, verifying, safe-to-quit, failed).
    pub install_phase: Option<crate::update_install::InstallPhase>,
    /// Last install failure recovered after relaunch (shown with manual Download fallback).
    pub last_install_error: Option<String>,
    /// How many seconds ago GitHub last answered whether there's a new Iris.
    pub last_checked: Option<u64>,
    /// Whether an update is waiting (shows a subtle printed riso dot on the Updates nav row).
    pub has_pending_update: bool,
    /// Shared animation clock (`1000.0` when held still) for live gardens in Settings (Model & Updates).
    pub garden_t: f64,
}

/// A tone's row on Tones.
#[derive(Clone, Debug)]
pub struct ToneRow {
    pub id: String,
    pub label: String,
    pub instruction: String,
    pub shown: bool,
    pub custom: bool,
    pub key: Option<usize>,
}

/// The fields Settings types into.
#[derive(Clone, Debug)]
pub struct Fields {
    /// The recorders' keyboard (Open Iris, Quick Fix, the panel's keys).
    pub keys: [gpui::FocusHandle; 3],
    /// Try Bench's interactive practice box on Settings › Shortcuts.
    pub bench: crate::text_field::Field,
    pub word: crate::text_field::Field,
    pub tone_name: crate::text_field::Field,
    pub tone_how: crate::text_field::Field,
    pub rule: crate::text_field::Field,
}

/// The tone rows built from an already-parsed `ToneList` (single O(N) pass).
pub fn tone_rows_from(list: &crate::tones::ToneList) -> Vec<ToneRow> {
    let shown = list.shown();
    list.all().into_iter().map(|m| {
        let key = shown.iter().position(|x| x.id == m.id).map(|i| i + 1);
        ToneRow {
            shown: !list.hidden.contains(&m.id),
            custom: m.id.starts_with(crate::tones::CUSTOM),
            key,
            id: m.id,
            label: m.label,
            instruction: m.instruction,
        }
    }).collect()
}

/// The tone rows a set of settings gives.
pub fn tone_rows(s: &crate::store::Settings) -> Vec<ToneRow> {
    tone_rows_from(&crate::tones::ToneList::from_settings(s))
}

impl Values {
    /// Whether one of the panel's keys is waiting for a new one (Shortcuts › In the panel).
    pub fn changes_a_panel_key(&self) -> bool {
        self.recording.as_ref().is_some_and(|r| matches!(r.slot, crate::pages::shortcuts::Slot::Panel(_)))
    }
}

impl Default for Values {
    fn default() -> Self {
        let s = crate::store::Settings::default();
        let qf = crate::keys::quick_fix_default_trigger();
        Values {
            placement: 0, modes: vec![("fix".into(), "Fix".into())], starts_in: 0, show_changes: true, undo_one: true, panel_when_clean: true, answer_cache: 2,
            notes: [true; 5], open_at_login: false, login_problem: None, hide_menu_bar_icon: false, flower_forced_visible: false, conflicts: [None; 2], listener_status: crate::hotkey::ListenerStatus::Ready, demo: None,
            demo_keys: crate::keys::labelled_trigger_caps(qf),
            demo_gesture: crate::pages::notes::DemoGesture::TapTwice,
            // The snapshots draw the installed Iris's shortcuts.
            open_shortcut: crate::store::Trigger::Keys(crate::keys::open_default()),
            quick_fix: Some(qf),
            panel_keys: Default::default(),
            recording: None,
            bench: crate::pages::shortcuts::BenchState::default(),
            tones: tone_rows(&s), style_rules: vec![], glossary: Rc::default(),
            excluded: s.excluded_apps.iter().map(|a| (a.bundle_id.clone(), a.name.clone())).collect(), per_app: vec![],
            model: None, idle_minutes: 30, load_at_launch: true, light_mode: false, fields: None, update_check: None,
            update_progress: None, update_staged: false,
            auto_check_updates: true, install_phase: None, last_install_error: None, last_checked: Some(12 * 60), has_pending_update: false,
            garden_t: 1000.0,
        }
    }
}

/// The notes people can turn off (`AppSettings.Note`), in the rows' order, by their stored names.
pub const NOTE_NAMES: [&str; 5] = ["undo", "undoKeys", "checking", "clean", "excluded"];

/// The size a headless snapshot asked for (`--size WxH`), if given.
#[cfg(feature = "tooling")]
pub fn asked_size() -> Option<(f32, f32)> {
    let args: Vec<String> = std::env::args().collect();
    let i = args.iter().position(|a| a == "--size")?;
    let (w, h) = args.get(i + 1)?.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

/// The height a headless snapshot asked for (`--size WxH`), so the page is laid out as tall as
/// the picture it's drawn into.
#[cfg(feature = "tooling")]
pub fn asked_height() -> Option<f32> {
    asked_size().map(|(_, h)| h)
}

pub struct Ctx {
    pub scale: f32,
}

/// What the live window's rail does: a row pressed turns to its page (`slip::Acts`' style).
pub struct Turn<'a> {
    pub press: &'a dyn Fn(Page) -> Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
}

/// Horizontal geometry for the Settings page pane at a given window width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageLayout {
    /// Full width of the scrollable right pane beside the rail and vertical rule.
    pub content_w: f32,
    /// Width of the printed zine sheet, capped at `PAGE_MAX` and centered inside `content_w`.
    pub page_w: f32,
    /// Symmetric warm-paper margin on each side of the centered sheet.
    pub inset_x: f32,
    /// Horizontal inner margin of the page sheet.
    pub pad_x: f32,
    /// Content width passed to each page's sections.
    pub inner_w: f32,
}

/// Computes the responsive Settings page layout for window width `win_w`: shrinks gracefully on
/// narrow viewports and centers the `PAGE_MAX` zine sheet with balanced margins on wide/maximized
/// displays.
pub fn page_layout(win_w: f32) -> PageLayout {
    let win_w = win_w.max(320.0);
    let content_w = (win_w - RAIL - 3.0).max(240.0);
    let page_w = content_w.min(PAGE_MAX);
    let inset_x = ((content_w - page_w) / 2.0).max(0.0);
    let pad_x = if page_w >= 640.0 { 44.0 } else { (page_w - 552.0).clamp(20.0, 44.0) };
    let inner_w = (page_w - 2.0 * pad_x).max(200.0);
    PageLayout { content_w, page_w, inset_x, pad_x, inner_w }
}

/// The whole window as the snapshots draw it: rail, rule, page, `height` tall (the page whole).
#[cfg(feature = "tooling")]
pub fn window(page: Page, v: &Values, height: f32, cx: &Ctx) -> Div {
    let l = crate::interact::get().unwrap_or_else(|| crate::interact::Live::still_at(cx.scale));
    crate::interact::with(l, || {
        let layout = page_layout(WIDTH);
        let content_w = layout.content_w;
        let body = page_body(page, v, layout, cx);
        let grain = printed(WIDTH, height, &riso::grain(WIDTH, height, cx.scale, 0.22));
        let page_col = column().w(z(content_w)).h(z(height)).items_center()
            .child(body).child(grow()).child(page_foot(page, content_w, layout.page_w, cx.scale));
        let body = row().w(z(WIDTH)).h(z(height)).items_start()
            .child(rail(page, height, v, None, None, cx))
            .child(divider(height, cx))
            .child(page_col);
        sized(WIDTH, height).bg(col(ink::PAPER))
            // The paper's tooth, under everything: wells and washes print over it, flat.
            .child(at(grain, 0.0, 0.0))
            .child(at(body, 0.0, 0.0))
            .children(sheet(v, WIDTH, height, cx))
    })
}

/// The sheet over the page while a key is being changed on it (`in_the_panel`'s slip lies above).
fn sheet(v: &Values, w: f32, h: f32, cx: &Ctx) -> Option<Div> {
    let l = crate::interact::get().unwrap_or_else(|| crate::interact::Live::still_at(cx.scale));
    let away = crate::interact::act(|window, _| {
        crate::pages::shortcuts::stop(None);
        window.refresh();
    });
    crate::veil::over(&l, "settings-sheet", v.changes_a_panel_key(), w, h, cx.scale, away).map(|sheet| at(sheet, 0.0, 0.0))
}

/// The Settings window live: a paper title band the window drags by, then the rail and the
/// page, adapting to its live viewport `(win_w, win_h)` so the user can resize it freely and
/// scroll cleanly on any screen size.
pub fn window_live(
    page: Page,
    v: &Values,
    turn: &Turn,
    viewport: (f32, f32),
    scroll: Option<&gpui::ScrollHandle>,
    rail_scroll: Option<&gpui::ScrollHandle>,
    cx: &Ctx,
) -> Div {
    let win_w = viewport.0.max(320.0);
    let win_h = viewport.1.max(200.0);
    let height = (win_h - TITLE_BAR).max(160.0);
    let layout = page_layout(win_w);
    let content_w = layout.content_w;
    let body = page_body(page, v, layout, cx);
    let page_col = column().w(z(content_w)).min_h(z(height)).items_center()
        .child(body).child(grow()).child(page_foot(page, content_w, layout.page_w, cx.scale));
    // A scroll view per page, keyed by the page, so a page you turn to opens at its top.
    let mut scroller = div().id(gpui::SharedString::from(format!("settings-page-{}", page.index())))
        .flex_none().w(z(content_w)).h(z(height)).overflow_y_scroll().child(page_col);
    if let Some(s) = scroll {
        scroller = scroller.track_scroll(s);
    }
    let scrollbar = scroll.and_then(|s| {
        let travel = (f32::from(s.max_offset().y) / zoom()).max(0.0);
        ink_scrollbar("settings-scrollbar", "Scroll settings", s, (height - 16.0).max(0.0), travel, cx.scale)
    });
    let mut page_area = sized(content_w, height).child(at(scroller, 0.0, 0.0));
    if let Some(sb) = scrollbar {
        page_area = page_area.child(at(sb, content_w - 15.0, 8.0));
    }
    let body = row().w(z(win_w)).h(z(height)).items_start()
        .child(rail(page, height, v, Some(turn), rail_scroll, cx))
        .child(divider(height, cx))
        .child(page_area);
    let drag = div().id("settings-title-band").w(z(win_w)).h(z(TITLE_BAR)).window_control_area(WindowControlArea::Drag);
    // On Windows, `WindowControlArea::Drag` already handles drag, Aero Snap, and double-click
    // maximize; hooking mouse-down here would intercept double-click-to-maximize.
    #[cfg(not(windows))]
    let drag = drag.on_mouse_down(gpui::MouseButton::Left, |_, window, _| window.start_window_move());
    sized(win_w, win_h).bg(col(ink::PAPER)).overflow_hidden()
        .child(riso::grain_layer(cx.scale, 0.22))
        .child(at(drag, 0.0, 0.0))
        .child(at(body, 0.0, TITLE_BAR))
        .children(sheet(v, win_w, win_h, cx))
}

// MARK: - The rail

/// A row of the rail.
const ROW_W: f32 = RAIL - 20.0;
const ROW_H: f32 = 32.0;
/// From a page's row to the next. The gap is the row's own, so there's nothing to point at between two.
const ROW_PITCH: f32 = ROW_H + 1.0;
const REPORT_BUG: &str = "report-bug";
/// The least height the rail holds its logo in, with everything under it.
const LOGO_FITS: f32 = 447.0;
/// GPUI takes the pointer for gone at any key, and it's back at its next move: a key that scrolls
/// the page would send the wash home and out again.
const WHATEVER_KEYS: HoverListenerMode = HoverListenerMode::InputModalityIndependent;

/// What a page's row goes by in the window (`interact`).
pub fn row_id(p: Page) -> String {
    format!("rail-{}", p.slug())
}

/// Whether `id` is on the rail, which stays as the page beside it turns (`Anim::turn_page`).
pub fn on_the_rail(id: &str) -> bool {
    id == REPORT_BUG || id.starts_with("rail-")
}

/// Whether the rail keeps still: a row's wash fades in where it is and its icon doesn't stir.
fn rail_keeps_still(l: &Live, v: &Values) -> bool {
    l.reduce_motion || v.light_mode
}

fn rail(current: Page, height: f32, v: &Values, turn: Option<&Turn>, rail_scroll: Option<&gpui::ScrollHandle>, cx: &Ctx) -> gpui::AnyElement {
    // A short window has everything closer together, and the shortest does without the logo: the
    // pages and Report a bug are what people come for. A snapshot draws the page whole.
    let room = if turn.is_some() { height } else { f32::INFINITY };
    let (top, logo_bot, foot_bot) = if room < 474.0 { (18.0, 12.0, 14.0) } else { (40.0, 18.0, 26.0) };
    let mut r = column().w(z(RAIL)).min_h(z(height)).px(z(10.0)).pt(z(top)).gap(z(1.0));
    if room >= LOGO_FITS {
        let (logo, _, _) = letters::iris_logo(26.0, cx.scale);
        r = r.child(div().flex_none().pl(z(8.0)).pb(z(logo_bot)).child(logo));
    }
    let r = r.child(rail_rows(current, v, turn, cx));
    let col_el = r.child(grow().min_h(z(11.0))).child(div().flex_none().pb(z(foot_bot)).child(report_bug(v, cx.scale)));
    if turn.is_some() {
        // On a screen too small for even the smallest window, it scrolls.
        let mut s = div().id("settings-rail-scroll").flex_none().w(z(RAIL)).h(z(height)).overflow_y_scroll().child(col_el);
        if let Some(h) = rail_scroll {
            s = s.track_scroll(h);
        }
        s.into_any_element()
    } else {
        col_el.h(z(height)).into_any_element()
    }
}

/// The pages' rows, and under them the one wash that goes to whichever is pointed at: out from the
/// current page's row, on to the next, and home again after (`Live::roam`).
fn rail_rows(current: Page, v: &Values, turn: Option<&Turn>, cx: &Ctx) -> Div {
    let mut rows = column().relative().w(z(ROW_W));
    let lively = crate::interact::get().filter(|l| !rail_keeps_still(l, v));
    if let Some(l) = &lively {
        // Where the window has it: rows come to whole pixels, so at 125 % they aren't quite as far
        // apart as they're drawn here.
        let drawn = |p: Page| l.bounds(&row_id(p)).map(|b| f32::from(b.origin.y) / zoom());
        let top = |p: Page| drawn(p).zip(drawn(PAGES[0])).map_or(p.index() as f32 * ROW_PITCH, |(y, first)| y - first);
        let pointed_at = PAGES.into_iter().find(|p| l.is_hovered(&row_id(*p)));
        if let Some(y) = l.roam("rail-wash", top(current), pointed_at.map(top), 0.42, 0.24) {
            rows = rows.child(at(hand_fill(41, 0.5, ROW_W, ROW_H, col(hue::I3)), 0.0, y).debug_selector(|| "rail-wash".into()));
        }
    }
    for p in PAGES {
        rows = rows.child(rail_row(p, p == current, v, turn, lively.is_some(), cx));
    }
    rows
}

/// `RailRow`: the current page on two steps of wash, the one under the pointer on one (its own,
/// fading in place, unless it's `lively`: then `rail_rows`' comes to it, and its icon plays); its
/// words darken; squeezed to 0.99 while held.
fn rail_row(p: Page, here: bool, v: &Values, turn: Option<&Turn>, lively: bool, cx: &Ctx) -> gpui::Stateful<Div> {
    // The page to go to: a new Iris is waiting, or a shortcut isn't reaching Iris.
    let shortcut_trouble = p == Page::Shortcuts && crate::pages::shortcuts::needs_a_look(v);
    let show_dot = shortcut_trouble || (p == Page::Updates && v.has_pending_update);
    let face = |hover: f32| {
        let mut words = row().w(z(ROW_W)).h(z(ROW_H)).px(z(10.0)).gap(z(10.0)).items_center()
            .child(rail_icon(&row_id(p), p.icon(), lively, cx.scale))
            .child(t(p.title(), body(), if here { hue::I12 } else { crate::interact::mix(hue::I11, hue::I12, hover) }));
        if show_dot {
            words = words.child(grow()).child(printed(8.0, 8.0, &update_nav_dot(cx.scale)));
        }
        let own_wash = if lively { 0.0 } else { hover };
        sized(ROW_W, ROW_H)
            .child(at(crate::controls::wash(p.title().len() as i64 * 5 + 1, ROW_W, ROW_H, own_wash, here), 0.0, 0.0))
            .child(at(words, 0.0, 0.0))
            .into_any_element()
    };
    let still = |face: gpui::AnyElement| div().flex_none().h(z(ROW_PITCH)).id(gpui::SharedString::from(format!("settings-rail-{}", p.slug()))).child(face);
    let item = match (crate::interact::get(), turn) {
        (Some(l), Some(tn)) if l.view.is_some() => crate::interact::pressable(&l, &row_id(p), ROW_W, ROW_PITCH, 0.99,
            Some(crate::interact::act(|_, _| {})), face).hover_listener_mode(WHATEVER_KEYS).on_click((tn.press)(p)),
        (_, Some(tn)) => still(face(0.0)).on_click((tn.press)(p)),
        _ => still(face(0.0)),
    };
    let spoken = if shortcut_trouble { format!("{}, needs a look", p.title()) } else { p.title().to_string() };
    item.role(Role::Tab).aria_label(spoken).aria_selected(here)
}

/// The icon of the rail's row `id`, playing its move while the row's pointed at if it's `lively`.
fn rail_icon(id: &str, icon: Icon, lively: bool, scale: f32) -> gpui::AnyElement {
    match crate::interact::get() {
        Some(l) => icon_moves::lively(&l, id, icon, lively && l.is_hovered(id), 24.0),
        None => printed(24.0, 24.0, &icon.image_at(24.0, scale)),
    }
}

/// Small printed riso ink dab on a navigation row with something waiting: a new Iris under Updates,
/// a shortcut that isn't reaching Iris under Shortcuts.
fn update_nav_dot(scale: f32) -> riso::Img {
    let plate = Plate { w: 8.0, h: 8.0, scale };
    riso::cached("settings-update-nav-dot".into(), &plate, || {
        let mut mask = plate.mask();
        let mut pb = PathBuilder::new();
        pb.push_circle(4.0, 4.0, 3.0);
        if let Some(p) = pb.finish() {
            mask.fill_path(&p, FillRule::Winding, true, plate.transform());
        }
        riso::print(&plate, ink::PINK, 97, &mask, 1.0)
    })
}

/// Report a bug, at the rail's foot under a short pen line (`ReportBugRow`): live, the rail's
/// hover wash comes in under it and its words darken (`DS.easeOut`), squeezed to 0.99 while
/// held; it opens a new GitHub issue with this copy's versions filled in.
fn report_bug(v: &Values, scale: f32) -> Div {
    let l = crate::interact::get();
    let lively = l.as_ref().is_some_and(|l| !rail_keeps_still(l, v));
    let w = 10.0 + 24.0 + 10.0 + mono_w("Report a bug", 12.5, 0.0) + 4.0 + 22.0 * 0.8 + 8.0;
    let face = move |hover: f32| {
        let arrow = arrow_turned(22.0 * 0.8, 12.0 * 0.8, 2.3 * 0.9, 31, -35.0, scale);
        // Its icon walks off the row and back on: out of sight past the row's edge.
        let icon = sized(24.0, ROW_H).overflow_hidden().child(at(rail_icon(REPORT_BUG, Icon::Bug, lively, scale), 0.0, (ROW_H - 24.0) / 2.0));
        let mut f = sized(w, ROW_H);
        if hover > 0.001 {
            f = f.child(at(hand_fill(41, 0.5, w, ROW_H, crate::interact::alpha(col(hue::I3), hover)), 0.0, 0.0));
        }
        f.child(at(row().h(z(ROW_H)).pl(z(10.0)).pr(z(8.0)).gap(z(10.0)).items_center()
            .child(icon)
            .child(row().gap(z(4.0)).items_center().child(t("Report a bug", body(), crate::interact::mix(hue::I11, hue::I12, hover))).child(arrow)), 0.0, 0.0))
            .into_any_element()
    };
    let button = match l {
        Some(l) if l.view.is_some() => crate::interact::pressable(&l, REPORT_BUG, w, ROW_H, 0.99,
            Some(crate::interact::act(|_, _| crate::controls::open_url(&crate::pages::about::problem_report_url()))), face)
            .hover_listener_mode(WHATEVER_KEYS)
            .role(Role::Link).aria_label("Report a bug").into_any_element(),
        _ => div().flex_none().id("settings-report-bug").role(Role::Link).aria_label("Report a bug").child(face(0.0)).into_any_element(),
    };
    column().w(z(ROW_W)).gap(z(10.0))
        .child(div().flex_none().pl(z(10.0)).child(pen_rule(777, 150.0, over(hue::I12, 0.3, ink::PAPER), 1.0)))
        .child(button)
}

/// The faint pen line between rail and page, with the words up it.
fn divider(height: f32, cx: &Ctx) -> Div {
    let ink_ = over(hue::I12, 0.3, ink::PAPER);
    // A length of the rule from `top` to `bottom` (window points).
    let rule = |seed: i64, top: f32, bottom: f32| {
        let h = bottom - top;
        at(drawn(3.0, h, pen::hand_line_vertical(seed, 0.6, 1.5, 0.0, h), Some(1.0), ink_), 0.0, top)
    };
    let (top, bottom) = (24.0, height - 24.0);
    let centre = height - FOOT_H - 24.0 - 101.0;
    if centre - 101.0 < 399.0 {
        return sized(3.0, height).child(rule(3, top, bottom));
    }
    // The words turned up the rule, centred `centre` down the window (measured against the
    // Swift drawing on every page). The rule stops short of them and starts again past them,
    // so the window's own paper shows round the words: no strip of paper of their own.
    let (sw, sh, words) = edge_strip("Iris ✻ grammar and tone", cx.scale);
    let (from, to) = (centre - sh / 2.0, centre + sh / 2.0);
    sized(3.0, height)
        .child(rule(3, top, from))
        .child(rule(4, to, bottom))
        .child(at(printed(sw, sh, &words), 1.5 - sw / 2.0, from))
}

/// `EdgeText` on its strip of paper, turned up the rule, printed whole: (width, height, picture),
/// as it stands (the strip's height across, its length up).
fn edge_strip(s: &str, scale: f32) -> (f32, f32, riso::Img) {
    let size = 8.0;
    let tracking = 2.4;
    let upper = s.to_uppercase();
    // The star stands out from the words: bigger and heavier than the caps, with room round it
    // (Iris's single canonical brand star, `crate::star::fill_mask`).
    let star_r = 5.4;
    let adv = |c: char| if c == '✻' { star_r * 2.0 + 2.0 } else { mono_adv(size, 600.0, 100.0) };
    let w: f32 = upper.chars().map(|c| adv(c) + tracking).sum();
    let h = (size * MONO_LINE).ceil().max((star_r * 2.0 + 2.0f32).ceil());
    let (sw, sh) = (h, w + 12.0);
    let plate = Plate { w: sw, h: sh, scale };
    let img = riso::cached(format!("settings-edge-{s}"), &plate, || {
        // The words, small tracked caps in the sky ink through the screen, a heavy ✻ between.
        // Clear round them: the window's paper and grain show through.
        let words = Plate { w, h, scale };
        let mut mask = words.mask();
        let mut x = 0.0;
        let base = h - (h - size * 1.2) / 2.0 - size * 0.2;
        for c in upper.chars() {
            if c == '✻' {
                crate::star::fill_mask(&mut mask, &words, x + star_r + 1.0, h / 2.0, star_r);
            } else if c != ' ' {
                letters::martian_glyph_into(&mut mask, &words, c, size, 600.0, 100.0, x, base);
            }
            x += adv(c) + tracking;
        }
        let rgba = riso::print(&words, (120, 162, 220), s.len() as i64 * 3, &mask, 1.0);
        let (pw, ph) = words.px();
        let mut sheet = Sheet::new(plate, 0.0, 0.0, 0.0);
        let up = Transform::from_translate(sw / 2.0, sh / 2.0).pre_rotate(-90.0).pre_translate(-(w + 12.0) / 2.0, -h / 2.0);
        sheet.picture_at(&rgba, pw, ph, w, h, up.pre_translate(6.0, 0.0), 1.0);
        sheet.rgba()
    });
    (sw, sh, img)
}

// MARK: - The page

fn page_body(page: Page, v: &Values, layout: PageLayout, cx: &Ctx) -> Div {
    let page_w = layout.page_w;
    let pad_x = layout.pad_x;
    let inner = layout.inner_w;
    let head = running_head(&page.running_head(), (inner - 150.0).max(160.0));
    let title = page_title(&page.heading(), cx.scale);
    let mut stack = column().w(z(page_w)).px(z(pad_x)).pt(z(44.0)).pb(z(52.0)).gap(z(30.0))
        .child(column().gap(z(26.0)).child(head).child(title));
    for section in page_content(page, v, inner, cx) {
        stack = stack.child(section);
    }
    // The corner: the ghost word behind, the hand word across its middle, centred on one line.
    let (ghost, word, ink_) = page.lettering();
    let (gpx, gw, gh) = letters::ghost_word(ghost, GHOST_SIZE, ink_, cx.scale);
    let size = if word.len() > 5 { 41.0 } else { 50.0 };
    let (hpx, hw, hh) = letters::hand_word(word, size, page.index() as i64 * 7, &[], 1.0, cx.scale);
    let centre = page_w - LETTERING_INSET.min(page_w * 0.16);
    let hand_x = if page_w < PAGE_MAX - 0.5 {
        (centre - hw / 2.0).min(page_w - hw - 12.0)
    } else {
        centre - hw / 2.0
    };
    let ghost_x = if page_w < PAGE_MAX - 0.5 {
        (hand_x + hw / 2.0) - gw / 2.0
    } else {
        centre - gw / 2.0
    };
    let ghost_y = if ghost.len() < 4 { 57.0 } else { 14.0 };
    div().flex_none().relative().w(z(page_w))
        .child(at(printed(gw, gh, &gpx), ghost_x, ghost_y))
        .child(stack)
        .child(at(printed(hw, hh, &hpx), hand_x, 102.0))
}

/// `RunningHead`: small columns over short pen rules.
fn running_head(items: &[String; 3], w: f32) -> Div {
    let cw = (w - 36.0) / 3.0;
    let mut r = row().gap(z(18.0)).items_start();
    for (i, item) in items.iter().enumerate() {
        r = r.child(column().w(z(cw)).gap(z(5.0))
            .child(para_out(item, martian(9.5, 450), hue::I10, cw))
            .child(pen_rule(40 + i as i64 * 7, cw.min(64.0), over(hue::I12, 0.35, ink::PAPER), 1.0)));
    }
    r
}

/// `PageTitle`: condensed caps that step right, almost touching (Martian at width 75, printed).
fn page_title(lines_: &[&str; 2], scale: f32) -> gpui::Stateful<Div> {
    let lh = (30.0f32 * MONO_LINE).ceil();
    let mut c = column();
    for (i, line) in lines_.iter().enumerate() {
        let (l, _) = martian_line(&line.to_uppercase(), 30.0, 400.0, 75.0, -0.8, lh, hue::I12, scale);
        c = c.child(div().flex_none().pl(z(i as f32 * 36.0)).mt(z(if i > 0 { -8.0 } else { 0.0 })).child(l));
    }
    c.id("settings-page-title").role(Role::Heading).aria_label(lines_.join(" "))
}

/// `PageFoot`: printed solid pink full-bleed across `band_w`, with the stepped sign-off and big
/// folio aligned to the centered `inner_w` sheet so wide/maximized viewports keep footer and body
/// lined up cleanly.
fn page_foot(page: Page, band_w: f32, inner_w: f32, scale: f32) -> Div {
    let folio = format!("/{:02}", page.index() + 1);
    let w_q = band_w.round().max(120.0);
    let plate = Plate { w: w_q, h: FOOT_H, scale };
    let pink = riso::cached(format!("settings-foot-{folio}-{}", w_q as i32), &plate, || {
        let mut m = plate.mask();
        m.fill_path(&PathBuilder::from_rect(Rect::from_xywh(0.0, 0.0, w_q, FOOT_H).unwrap()), FillRule::Winding, false, plate.transform());
        riso::print_with(&plate, (236, 110, 176), folio.len() as i64 * 5 + 3, 1.0, 1.0, &m, 1.0, |c| c)
    });
    let light = (255, 251, 247);
    let mut sign = column();
    for (i, line) in ["your words", "— stay on", crate::words::w("this Mac")].iter().enumerate() {
        let (l, _) = martian_line(line, 11.5, 600.0, 87.5, 0.0, 11.5 * MONO_LINE, light, scale);
        sign = sign.child(div().flex_none().pl(z(i as f32 * 18.0)).mt(z(if i > 0 { 1.0 } else { 0.0 })).child(l));
    }
    let (big, _) = martian_line(&folio, 58.0, 400.0, 75.0, -1.5, (58.0f32 * MONO_LINE).ceil(), light, scale);
    let inner_w = inner_w.min(band_w).max(120.0);
    let inset_x = ((band_w - inner_w) / 2.0).max(0.0);
    sized(band_w, FOOT_H)
        .child(at(printed(band_w, FOOT_H, &pink), 0.0, 0.0))
        .child(at(
            row().w(z(inner_w)).h(z(FOOT_H)).px(z(32.0)).pt(z(26.0)).pb(z(18.0)).items_end()
                .child(sign).child(grow()).child(big),
            inset_x,
            0.0,
        ))
}

// MARK: - Pages

fn page_content(page: Page, v: &Values, w: f32, cx: &Ctx) -> Vec<Div> {
    use crate::pages;
    match page {
        Page::General => general(v, w, cx),
        Page::Shortcuts => pages::shortcuts::content(v, w, cx),
        Page::Tones => pages::tones::content(v, w, cx),
        Page::Words => pages::words::content(v, w, cx),
        Page::Apps => pages::apps::content(v, w, cx),
        Page::Model => pages::model::content(v, w, cx),
        Page::Privacy => pages::privacy::content(v, w, cx),
        Page::Updates => pages::updates::content(v, w, cx),
        Page::About => pages::about::content(v, w, cx),
    }
}

/// The switch for undoing one change at a time, on General and read aloud. It's named for what people
/// get, not for the click that does it.
const CHOOSE: &str = "Choose what to fix";

fn general(v: &Values, w: f32, cx: &Ctx) -> Vec<Div> {
    use crate::controls as c;
    use crate::interact::{act, change};
    use crate::store::{AnswerCache, Placement};
    let s = cx.scale;
    let place = ["Above", "Below", "By the mouse"];
    let clean = ["Panel", "Message"];
    let cache = ["Off", "While open", "Recent ones"];
    let labels: Vec<String> = v.modes.iter().map(|m| m.1.clone()).collect();
    let ids: Vec<String> = v.modes.iter().map(|m| m.0.clone()).collect();
    let starts_w = c::menu_fit_w(&labels, false, 170.0);
    let starts = c::menu(labels, v.starts_in, None, 170.0, move |i, _| {
        let id = ids[i].clone();
        crate::app::change(|s| s.default_mode = Some(id.clone()));
    });
    let setup = c::secondary("Open setup", false, 32.0, true, s, act(|_, cx| crate::live_setup::show(cx)));
    // Gutter: every row's words stop short of the page's widest control.
    let ctl_col = [ink_choice_w(&place), ink_choice_w(&clean), ink_choice_w(&cache), starts_w, setup.1, 50.0].into_iter().fold(0.0, f32::max);
    let fits = gutter(w, ctl_col);
    let words_w = fits.words_w;
    // Under its words, on a narrow page, a choice starts where they do.
    let side = if fits.folded { Side::Left } else { Side::Right };
    let panel = column().gap(z(12.0)).w(z(w))
        .child(gutter_row("Where it opens", Some("Next to your text box. It moves to the other side when there's no room."),
            c::choice(&place, v.placement, "Where it opens", side, s, |i| change(move |s| s.placement = [Placement::AboveField, Placement::BelowField, Placement::NearPointer][i])),
            ctl_col, w))
        .child(hairline(536, w))
        .child(gutter_row("Starts in", Some("Fix keeps your words and only corrects mistakes."), starts, ctl_col, w))
        .child(hairline(541, w))
        .child(gutter_row("Show what changed", Some("New words in pink, removed ones crossed out."),
            c::toggle(v.show_changes, "Show what changed", s, change(|s| s.show_changes = !s.show_changes)), ctl_col, w))
        .child(hairline(543, w))
        // A mark is what's clicked: with none shown there's nothing to undo one by one.
        .child(faded(gutter_row(CHOOSE, Some("Click a marked word to keep your own. With this off, you get every fix."),
            c::toggle_if(v.undo_one, CHOOSE, s, v.show_changes, change(|s| s.undo_one = !s.undo_one)), ctl_col, w), if v.show_changes { 1.0 } else { 0.45 }))
        .child(hairline(545, w))
        .child(gutter_row("Nothing to fix", Some("Show the panel, or a small message that fades."),
            c::choice(&clean, if v.panel_when_clean { 0 } else { 1 }, "Nothing to fix", side, s, |i| change(move |s| s.show_panel_when_clean = i == 0)),
            ctl_col, w))
        .child(hairline(549, w))
        .child(gutter_row("Keep answers ready", Some("Go back to a tone and its answer is there at once. Never saved, and Try again still gets a new one."),
            c::choice(&cache, v.answer_cache, "Keep answers ready", side, s, |i| act(move |_, _| {
                let mode = [AnswerCache::Off, AnswerCache::WhileOpen, AnswerCache::Recent][i];
                crate::app::change(move |s| s.answer_cache = mode);
                if mode != AnswerCache::Recent {
                    crate::live::clear_memo();
                }
            })),
            ctl_col, w));

    let notes = [
        ("After replacing", "Says “fixed 4 words” or “replaced”."),
        ("With the undo keys", undo_line()),
        ("While Quick Fix works", "Says “checking…” while Iris reads your text."),
        ("When there's nothing to fix", "Says “looks good”."),
        ("Where Iris is off", "Says “turned off here” if you press the shortcut there."),
    ];
    let live = crate::interact::get();
    // The clip on the stage (live), or the first row's, as the snapshot holds it.
    let on_stage = v.demo.map(|(n, _)| crate::pages::notes::NOTES.iter().position(|x| *x == n).unwrap_or(0)).unwrap_or(0);
    let mut rows = column().gap(z(12.0)).w(z(w));
    for (i, (title, detail)) in notes.iter().enumerate() {
        let wash_h = 44.0 + gutter_extra_h(detail, ctl_col, 32.0, w);
        let r = match &live {
            None => {
                let r = column().w(z(w)).py(z(6.0)).child(gutter_row(title, Some(detail), c::toggle(v.notes[i], title, s, act(|_, _| {})), ctl_col, w));
                // The row on the stage (the first, in a snapshot) takes the rail's hover wash.
                if i == 0 {
                    div().flex_none().relative().w(z(w)).child(at(hand_fill(title.len() as i64 * 5 + 1, 0.5, w + 16.0, wash_h, col(hue::I3)), -8.0, 0.0)).child(r)
                } else { r }.into_any_element()
            }
            Some(l) => {
                // The keys ride on the replace message: with that off there's nothing to add them to.
                let enabled = i != 1 || v.notes[0];
                let name = NOTE_NAMES[i];
                let flip = change(move |s| {
                    if s.shows(name) { s.hidden_notes.push(name.into()) } else { s.hidden_notes.retain(|n| n != name) }
                });
                let row_ = column().w(z(w)).py(z(6.0)).child(gutter_row(title, Some(detail), c::toggle_if(v.notes[i], title, s, enabled, flip), ctl_col, w));
                let row_ = faded(row_, if enabled { 1.0 } else { 0.45 });
                // The row on the stage takes the rail's hover fill, fading in place; pointing at a
                // row holds its clip.
                let current = l.track(&format!("note-row-{i}"), (i == on_stage) as u8 as f32, crate::interact::Curve::FAST);
                let hold = {
                    let anim = l.anim.clone();
                    std::rc::Rc::new(move |on: bool, _: &mut App| anim.borrow_mut().demo.hold(if on { Some(i) } else { None }, i))
                };
                div().flex_none().relative().w(z(w))
                    .child(at(hand_fill(title.len() as i64 * 5 + 1, 0.5, w + 16.0, wash_h, crate::interact::alpha(col(hue::I3), current)), -8.0, 0.0))
                    .child(row_)
                    .id(gpui::SharedString::from(format!("note-row-{i}")))
                    .on_hover(l.hover_handler(&format!("note-row-{i}"), Some(hold)))
                    .into_any_element()
            }
        };
        rows = rows.child(r);
        if i < notes.len() - 1 {
            rows = rows.child(hairline(700 + i as i64, w));
        }
    }
    // The demo (`NoteDemo`): a message in use, held where the Swift snapshot holds it, or live.
    let demo = column().w(z(w)).pb(z(8.0)).child(crate::pages::notes::content(v, w, &Ctx { scale: s }));
    let speaks = column().gap(z(12.0)).w(z(w)).child(demo).child(rows);

    let login = c::toggle(v.open_at_login, "Open at login", s, act(|_, _| crate::login_item::set(!crate::login_item::enabled())));
    let mut mac = column().gap(z(12.0)).w(z(w))
        .child(gutter_row("Open at login", Some(crate::words::w("Start Iris in the menu bar when you log in.")), login, ctl_col, w));
    if let Some(p) = &v.login_problem {
        mac = mac.child(para_out(p, caption(), hue::WARN_TEXT, words_w));
    }
    if crate::keys::is_mac() {
        let hide_icon = c::toggle(v.hide_menu_bar_icon, "Hide menu bar icon", s, act(|_, cx| {
            let mut next = false;
            crate::app::change(|s| {
                s.hide_menu_bar_icon = !s.hide_menu_bar_icon;
                next = s.hide_menu_bar_icon;
            });
            crate::update_watch::sync_flower_visibility(cx);
            if next && !crate::update_watch::posture(cx).restore_hidden_flower {
                crate::close_slip(cx);
            }
        }));
        mac = mac
            .child(hairline(583, w))
            .child(gutter_row(
                "Hide menu bar icon",
                Some("Keep Iris out of the menu bar. Open Iris from Spotlight or Applications to reach Settings again."),
                hide_icon,
                ctl_col,
                w,
            ));
        if v.hide_menu_bar_icon && v.flower_forced_visible {
            mac = mac.child(para_out(
                "Shown temporarily until the urgent update is installed.",
                caption(),
                hue::WARN_TEXT,
                words_w,
            ));
        }
    }
    let mac = mac
        .child(hairline(584, w))
        .child(gutter_row("First-time setup", Some("Permission, model, and a practice box."), setup.0, ctl_col, w));

    vec![
        section(Some(1), "The panel", Some("What you see when you press the shortcut."), None, Some(panel), w, s),
        section(Some(2), "When Iris speaks up", Some("After you press the keys, Iris tells you what happened in a small message by your text. It fades on its own. Errors always show."), None, Some(speaks), w, s),
        section(Some(3), crate::words::w("Your Mac"), None, None, Some(mac), w, s),
    ]
}

/// "Adds “Undo with ⌘ Z” to that message.", in this system's keys (Ctrl+Z on Windows).
fn undo_line() -> &'static str {
    static LINE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    LINE.get_or_init(|| {
        let keys = crate::keys::command("Z").join(if crate::keys::is_mac() { " " } else { "+" });
        format!("Adds “Undo with {keys}” to that message.")
    })
}

#[cfg(test)]
mod tests {
    use super::{MIN_WIDTH, PAGE_MAX, Page, RAIL, WIDTH, page_layout};

    /// The top of a page is printed whatever its switches say, so it can't say what one of them decides:
    /// "Checked quietly on GitHub" stood over "Check for updates automatically" turned off.
    #[test]
    fn the_top_of_updates_never_says_iris_checks() {
        for said in Page::Updates.running_head() {
            assert!(!said.to_lowercase().contains("check"), "{said}");
        }
    }

    #[test]
    fn page_layout_shrinks_narrow_and_centers_wide_symmetrically() {
        // Narrow floor: fills pane with compact 20pt padding and zero side inset.
        let narrow = page_layout(MIN_WIDTH);
        assert_eq!(narrow.content_w, MIN_WIDTH - RAIL - 3.0);
        assert_eq!(narrow.page_w, narrow.content_w);
        assert_eq!(narrow.inset_x, 0.0);
        assert_eq!(narrow.pad_x, 20.0);

        // Default 940pt: 700pt zine sheet centered inside 723pt pane (11.5pt each side).
        let def = page_layout(WIDTH);
        assert_eq!(def.content_w, 723.0);
        assert_eq!(def.page_w, PAGE_MAX);
        assert!((def.inset_x - 11.5).abs() < 0.01);
        assert_eq!(def.pad_x, 44.0);
        assert_eq!(def.inner_w, 612.0);

        // Wide & maximized: 700pt zine sheet stays symmetrically centered (left inset == right inset).
        for w in [1200.0, 1440.0, 1600.0, 2560.0] {
            let wide = page_layout(w);
            assert_eq!(wide.page_w, PAGE_MAX);
            assert_eq!(wide.inner_w, 612.0);
            let right_margin = wide.content_w - (wide.inset_x + wide.page_w);
            assert!((wide.inset_x - right_margin).abs() < 0.01, "w={w} left={} right={right_margin}", wide.inset_x);
        }
    }
}
