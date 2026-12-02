//! Dev-only `/break-ui` worst-case fixtures and toggle workbench for the Iris menu bar slip
//! (`slip.rs`) and its Updates sub-page (`page.rs`).
//!
//! Feeds realistic worst-case data (from `CATALOG.md` and Iris's real updater/shortcut limits)
//! through the untouched `slip::slip_live_with` boundary (`slip::Slip`, `page::Page`). Never
//! compiled into shipped builds (`#[cfg(feature = "tooling")]`).
//!
//! Run interactively:
//!   `(cd gpui && cargo run --features tooling -- --slip-break [--data demo|worst|empty|one|max])`
//!
//! Render headless snapshots:
//!   `(cd gpui && cargo run --features tooling -- --snap out.png --scene slip-break-<slug> --size WxH)`

use std::borrow::Cow;
use std::path::PathBuf;

use gpui::*;

use crate::icons::Icon;
use crate::page::{Outcome, Page};
use crate::riso::{col, hue};
use crate::slip::{self, Command, Engine, Slip, Tail, TailEdge};

/// Top-level datasets exposed in the dev-only bottom-center toggle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dataset {
    Demo,
    Worst,
    Empty,
    One,
    Max,
}

impl Dataset {
    pub const ALL: [Dataset; 5] = [Dataset::Demo, Dataset::Worst, Dataset::Empty, Dataset::One, Dataset::Max];

    pub fn slug(self) -> &'static str {
        match self {
            Dataset::Demo => "demo",
            Dataset::Worst => "worst",
            Dataset::Empty => "empty",
            Dataset::One => "one",
            Dataset::Max => "max",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Dataset::Demo => "Demo data",
            Dataset::Worst => "Worst case",
            Dataset::Empty => "Empty",
            Dataset::One => "One",
            Dataset::Max => "Max",
        }
    }

    pub fn from_slug(s: &str) -> Option<Dataset> {
        match s {
            "demo" => Some(Dataset::Demo),
            "worst" => Some(Dataset::Worst),
            "empty" => Some(Dataset::Empty),
            "one" => Some(Dataset::One),
            "max" => Some(Dataset::Max),
            _ => None,
        }
    }
}

fn cmd(id: &'static str, title: impl Into<Cow<'static, str>>, keys: Vec<String>, key_prefix: Option<&'static str>, icon: Option<Icon>) -> Command {
    Command { id, title: title.into(), keys, key_prefix, icon }
}

fn base_slip(engine: Engine, groups: Vec<Vec<Command>>, highlighted: Option<&'static str>) -> Slip {
    Slip {
        engine,
        groups,
        highlighted,
        busy: vec![],
        setup_line: None,
        setup_garden: None,
        update_line: None,
        problem_line: None,
        updating: None,
        page: None,
    }
}

// MARK: - Demo baselines (zero-regression)

fn demo_slip() -> Slip {
    base_slip(Engine::Ready, slip::rows(false, true, true), Some("check"))
}

fn demo_updates_uptodate() -> Slip {
    Slip {
        page: Some(Page {
            title: "Up to date".into(),
            lead: "You have the latest Iris.".into(),
            outcome: Outcome::UpToDate,
            changes: vec![],
            button: None,
            warning: false,
        }),
        ..demo_slip()
    }
}

fn demo_updates_behind() -> Slip {
    Slip {
        page: Some(Page {
            title: "2 new changes".into(),
            lead: "Ready to install.".into(),
            outcome: Outcome::Changes(2),
            changes: vec![
                "The menu bar flower in pen, with the pink plate".into(),
                "Names each fix in the margin".into(),
            ],
            button: None,
            warning: false,
        }),
        ..demo_slip()
    }
}

// MARK: - Worst-case main slip fixtures

/// Long update command title (with `keys: []`, testing `width_for` ignoring key-less rows!) plus
/// emoji/CJK/accented command title on a default-width macOS slip.
fn worst_rows_long_titles_slip() -> Slip {
    let groups = vec![
        vec![
            cmd("check", "Check text", vec!["⌃".into(), "⌥".into(), "G".into()], None, Some(Icon::Tones)),
            cmd("quick", "Quick Fix", vec!["⌃".into(), "⌃".into()], None, Some(Icon::Wand)),
        ],
        vec![cmd("model", "Free model memory — 👩🏽‍💻 Đặng Thị Ngọc Hân (中文模型)", vec![], None, Some(Icon::Model))],
        vec![
            cmd("settings", "Settings…", vec!["⌘".into(), ",".into()], None, Some(Icon::General)),
            cmd("update", "Get Iris 0.12.0-beta.12 (Apple Silicon)…", vec![], None, Some(Icon::Updates)),
        ],
        vec![cmd("quit", "Quit Iris", vec!["⌘".into(), "Q".into()], None, None)],
    ];
    base_slip(Engine::Ready, groups, Some("update"))
}

/// Windows 4-key chord (`Ctrl+Alt+Shift+G`), `hold` prefix + `"Right Control"`, and a maximal
/// 5-key chord + German compound label stressing `width_for` width calculation and max bounds.
fn worst_rows_chords_slip() -> Slip {
    let groups = vec![
        vec![
            cmd("shortcut", "Change shortcut…", vec![], None, Some(Icon::Shortcuts)),
            cmd("check", "Check text", vec!["Ctrl".into(), "Alt".into(), "Shift".into(), "G".into()], None, Some(Icon::Tones)),
            cmd("quick", "Quick Fix", vec!["Right Control".into()], Some("hold"), Some(Icon::Wand)),
        ],
        vec![cmd(
            "model",
            "Benachrichtigungseinstellungen",
            vec!["Ctrl".into(), "Alt".into(), "Shift".into(), "Win".into(), "Backspace".into()],
            None,
            Some(Icon::Model),
        )],
        vec![
            cmd("settings", "Settings…", vec!["Ctrl".into(), ",".into()], None, Some(Icon::General)),
            cmd("update", "Get Iris 0.12.0-beta.12 (Apple Silicon)…", vec![], None, Some(Icon::Updates)),
        ],
        vec![cmd("quit", "Quit Iris", vec!["Ctrl".into(), "Q".into()], None, None)],
    ];
    base_slip(Engine::Ready, groups, Some("check"))
}

/// Long unbreakable `problem_line` with unbreakable email + file path + URL + CJK + multi-line error.
fn worst_header_problem_slip() -> Slip {
    Slip {
        problem_line: Some(concat!(
            "Couldn't load model for bartholomew.fitzgerald@northwind-industries-holdings.example.com at /Users/aleksandra.wisniewska-kowalczyk/Library/Application Support/Iris/models/qwen3.5-4b-instruct-q4_k_m.gguf\n",
            "See https://example.com/workspaces/acme/projects/q3-launch/docs/9f8e7d6c5b4a?tab=comments&filter=unresolved\n",
            "王秀英：无法读取本地模型缓存目录，请检查磁盘权限或释放空间后再试。"
        ).into()),
        ..base_slip(Engine::Idle, slip::rows(false, true, false), None)
    }
}

/// Standard-width Windows slip for right-clamped bottom taskbar tail testing (`offset: 140.0`).
fn win_bottom_tail_slip() -> Slip {
    let groups = vec![
        vec![
            cmd("check", "Check text", vec!["Ctrl".into(), "Alt".into(), "G".into()], None, Some(Icon::Tones)),
            cmd("quick", "Quick Fix", vec!["Ctrl".into(), "Ctrl".into()], None, Some(Icon::Wand)),
        ],
        vec![cmd("model", "Free model memory", vec![], None, Some(Icon::Model))],
        vec![
            cmd("settings", "Settings…", vec!["Ctrl".into(), ",".into()], None, Some(Icon::General)),
            cmd("update", "Check for Updates…", vec![], None, Some(Icon::Updates)),
        ],
        vec![cmd("quit", "Quit Iris", vec!["Ctrl".into(), "Q".into()], None, None)],
    ];
    base_slip(Engine::Ready, groups, Some("check"))
}

/// `shortcut_taken` long detail with wide Windows trigger & URL, plus `Change shortcut…` row.
fn worst_header_shortcut_taken_slip() -> Slip {
    Slip {
        problem_line: Some(
            "Another app uses Ctrl+Alt+Shift+Win+Backspace, so it does nothing in Iris. Change it here or check https://example.com/iris/docs/shortcut-conflicts-windows-accessibility-guide.".into(),
        ),
        ..base_slip(Engine::Ready, slip::rows(true, true, true), Some("shortcut"))
    }
}

/// `Downloading(f)` edge cases: 100% tip overflow (`1.0`), over-bound (`1.4`), negative (`-0.2`),
/// and `NaN` (`f64::NAN`).
fn worst_progress_slip(f: f64) -> Slip {
    Slip {
        busy: vec!["model"],
        ..base_slip(Engine::Downloading(f), slip::rows(false, true, false), None)
    }
}

/// `updating: Some(f64::NAN)` edge case (exercises `garden::garden_rgba` `growth: Some(NaN)`).
fn worst_updating_nan_slip() -> Slip {
    Slip {
        updating: Some(f64::NAN),
        ..base_slip(Engine::Ready, slip::rows(false, true, true), None)
    }
}

/// Empty groups (orphan pen divider rules) + blank whitespace-only `problem_line`.
fn worst_empty_groups_slip() -> Slip {
    Slip {
        problem_line: Some("   ".into()),
        ..base_slip(Engine::Idle, vec![vec![], vec![], vec![]], None)
    }
}

/// All rows busy + blank/whitespace command titles.
fn worst_all_busy_slip() -> Slip {
    let groups = vec![
        vec![
            cmd("check", "", vec!["⌃".into(), "⌥".into(), "G".into()], None, Some(Icon::Tones)),
            cmd("quick", "   ", vec!["⌃".into(), "⌃".into()], None, Some(Icon::Wand)),
        ],
        vec![],
        vec![
            cmd("model", "Load model now", vec![], None, Some(Icon::Model)),
            cmd("settings", "Settings…", vec!["⌘".into(), ",".into()], None, Some(Icon::General)),
            cmd("update", "Check for Updates…", vec![], None, Some(Icon::Updates)),
            cmd("quit", "Quit Iris", vec!["⌘".into(), "Q".into()], None, None),
        ],
    ];
    Slip {
        busy: vec!["check", "quick", "model", "settings", "update", "quit"],
        ..base_slip(Engine::Loading, groups, Some("check"))
    }
}

/// One dataset: minimal single-letter title, 1% progress, 1 group, 1 item.
fn one_slip() -> Slip {
    base_slip(
        Engine::Downloading(0.01),
        vec![vec![cmd("check", "J", vec!["G".into()], None, None)]],
        Some("check"),
    )
}

/// Maximal tall slip with shortcut taken, long error, active download, and many rows.
fn max_tall_slip() -> Slip {
    let groups = vec![
        vec![
            cmd("shortcut", "Change shortcut…", vec![], None, Some(Icon::Shortcuts)),
            cmd("check", "Check text", vec!["Ctrl".into(), "Alt".into(), "Shift".into(), "G".into()], None, Some(Icon::Tones)),
            cmd("quick", "Quick Fix", vec!["Right Control".into()], Some("hold"), Some(Icon::Wand)),
        ],
        vec![cmd("model", "Free model memory", vec![], None, Some(Icon::Model))],
        vec![
            cmd("settings", "Settings…", vec!["Ctrl".into(), ",".into()], None, Some(Icon::General)),
            cmd("update", "Get Iris 0.12.0-beta.12 (Apple Silicon)…", vec![], None, Some(Icon::Updates)),
        ],
        vec![cmd("quit", "Quit Iris", vec!["Ctrl".into(), "Q".into()], None, None)],
    ];
    Slip {
        busy: vec!["model"],
        problem_line: Some(
            "Another app uses Ctrl+Alt+Shift+G, so it does nothing in Iris. Change it here — see https://example.com/iris/shortcuts/conflicts.".into(),
        ),
        ..base_slip(Engine::Downloading(0.68), groups, Some("update"))
    }
}

// MARK: - Worst-case Updates sub-page fixtures (`page.rs`)

/// Long/unbreakable title + long URL/CJK `lead` inside the narrow 130pt column beside the letter.
fn worst_page_title_slip() -> Slip {
    Slip {
        page: Some(Page {
            title: "Update required — v0.12.0-rc.4".into(),
            lead: concat!(
                "Visit https://example.com/workspaces/acme/projects/q3-launch/docs/9f8e7d6c5b4a?tab=comments ",
                "for 王秀英's rollout checklist and Q3_Board_Deck_FINAL_v12.pdf before installing this required security update."
            ).into(),
            outcome: Outcome::Changes(3),
            changes: vec![],
            button: Some("Download"),
            warning: true,
        }),
        ..demo_slip()
    }
}

/// Real production `updater::words(&Status::RequiredRelease("v0.12.0-rc.4", ...))` strings:
/// proves real shipped copy collides with the letter art at 26pt Caveat Brush.
fn worst_page_real_required_slip() -> Slip {
    Slip {
        page: Some(Page {
            title: "Update to Iris 0.12.0-rc.4".into(),
            lead: "This version can paste the wrong text in Microsoft Visual Studio Code - Insiders. Update now to keep your drafts safe.".into(),
            outcome: Outcome::Changes(1),
            changes: vec![],
            button: Some("Update & reopen"),
            warning: true,
        }),
        ..demo_slip()
    }
}

/// `Outcome::Changes(1284)` (4-digit count inside 58×21 letter envelope!) + 8 changes including
/// blank strings, unbreakable URL, unbreakable email, multi-line entry, CJK, and `button: Some("Cancel")`.
fn worst_page_changes_slip() -> Slip {
    Slip {
        page: Some(Page {
            title: "1284 new changes".into(),
            lead: "Ready to install.".into(),
            outcome: Outcome::Changes(1284),
            changes: vec![
                "".into(),
                "   ".into(),
                "Fix crash opening https://example.com/workspaces/acme/projects/q3-launch/docs/9f8e7d6c5b4a?tab=comments&filter=unresolved in Electron apps".into(),
                "Support Aleksandra Wiśniewska-Kowalczyk & bartholomew.fitzgerald@northwind-industries-holdings.example.com in glossary sync".into(),
                "Line one: improved paste reliability\nLine two: fixed clipboard restore on Windows 11\nLine three: extra detail that shouldn't spill".into(),
                "支持中文标点与全角空格自动排版修正，避免在微信和飞书里错位".into(),
                "Faster startup after macOS wake from sleep (silently dropped item #7)".into(),
                "Keep literal <script>alert(1)</script> &amp; **bold** untouched (dropped item #8)".into(),
            ],
            button: Some("Cancel"),
            warning: false,
        }),
        ..demo_slip()
    }
}

/// 5-digit `Outcome::Changes(99999)` + 6 non-empty changes + default `button: None`.
fn worst_page_changes_max_slip() -> Slip {
    Slip {
        page: Some(Page {
            title: "99999 new changes".into(),
            lead: "Ready to install. Your settings stay.".into(),
            outcome: Outcome::Changes(99_999),
            changes: vec![
                "Benachrichtigungseinstellungen & Paramètres de confidentialité et de sécurité copy tightened".into(),
                "Fixed https://example.com/workspaces/acme/projects/q3-launch/docs/9f8e7d6c5b4a?tab=comments wrapping".into(),
                "Đặng Thị Ngọc Hân: fixed stacked Vietnamese diacritics clipping at tight line heights".into(),
                "👩🏽‍💻 Priya & 🦊 Fox: grapheme-safe truncation prevents broken emoji sequences".into(),
                "نور الهدى عبد الرحمن: Arabic RTL punctuation stays anchored inside the slip".into(),
                "Sixth change: verifying +1 more overflow indicator instead of silent drop".into(),
            ],
            button: None,
            warning: false,
        }),
        ..demo_slip()
    }
}

/// RTL Arabic + ZWJ emoji Updates sub-page.
fn worst_page_rtl_slip() -> Slip {
    Slip {
        page: Some(Page {
            title: "تحديث إيريس 👩🏽‍💻".into(),
            lead: "مرحباً نور الهدى عبد الرحمن، يتوفر إصدار جديد جاهز للتثبيت مع تحسينات للأداء.".into(),
            outcome: Outcome::UpToDate,
            changes: vec![
                "نور الهدى عبد الرحمن: تحسين دعم الكتابة من اليمين إلى اليسار (RTL) وعلامات الترقيم.".into(),
                "👩🏽‍💻 Priya & 🦊 Fox: fixed ZWJ emoji slicing in diff markers.".into(),
            ],
            button: Some("Update & reopen"),
            warning: false,
        }),
        ..demo_slip()
    }
}

/// CJK + Vietnamese stacked diacritics Updates sub-page.
fn worst_page_cjk_vi_slip() -> Slip {
    Slip {
        page: Some(Page {
            title: "发现新版本 Đặng Thị".into(),
            lead: "王秀英：请更新到最新版本以修复 Đặng Thị Ngọc Hân 报告的剪贴板问题。".into(),
            outcome: Outcome::Changes(42),
            changes: vec![
                "Đặng Thị Ngọc Hân：修复越南语叠加变音符号在紧凑行高下被裁剪的问题。".into(),
                "王秀英：优化中文长段落自动换行与标点对齐，支持 Q3 Board Deck — FINAL (revised) v12.pdf。".into(),
            ],
            button: None,
            warning: false,
        }),
        ..demo_slip()
    }
}

/// Empty Updates sub-page: blank title, whitespace lead, blank change rows.
fn empty_updates_slip() -> Slip {
    Slip {
        page: Some(Page {
            title: "".into(),
            lead: "   ".into(),
            outcome: Outcome::Looking,
            changes: vec!["".into(), "   ".into()],
            button: None,
            warning: false,
        }),
        ..demo_slip()
    }
}

/// One Updates sub-page: singular `"1 new change"`, 1-letter change `"J"`.
fn one_updates_slip() -> Slip {
    Slip {
        page: Some(Page {
            title: "1 new change".into(),
            lead: "Ready to install.".into(),
            outcome: Outcome::Changes(1),
            changes: vec!["J".into()],
            button: Some("Download"),
            warning: false,
        }),
        ..demo_slip()
    }
}

// MARK: - Dataset lookup for the interactive workbench

const WORST_VARIANTS: usize = 6;

pub fn slip_for(dataset: Dataset, updates_page: bool, variant: usize) -> (Slip, Tail) {
    let tail_top = Tail::default();
    if updates_page {
        let s = match dataset {
            Dataset::Demo => demo_updates_behind(),
            Dataset::Worst => match variant % 4 {
                0 => worst_page_title_slip(),
                1 => worst_page_changes_slip(),
                2 => worst_page_rtl_slip(),
                _ => worst_page_cjk_vi_slip(),
            },
            Dataset::Empty => empty_updates_slip(),
            Dataset::One => one_updates_slip(),
            Dataset::Max => worst_page_changes_max_slip(),
        };
        return (s, tail_top);
    }
    match dataset {
        Dataset::Demo => (demo_slip(), tail_top),
        Dataset::Worst => match variant % WORST_VARIANTS {
            0 => (worst_rows_long_titles_slip(), tail_top),
            1 => (worst_rows_chords_slip(), tail_top),
            2 => (worst_header_problem_slip(), tail_top),
            3 => (worst_progress_slip(1.0), tail_top),
            4 => (worst_header_shortcut_taken_slip(), Tail { edge: TailEdge::Top, offset: -140.0 }),
            _ => (worst_rows_chords_slip(), Tail { edge: TailEdge::Bottom, offset: 140.0 }),
        },
        Dataset::Empty => (worst_empty_groups_slip(), tail_top),
        Dataset::One => (one_slip(), tail_top),
        Dataset::Max => (max_tall_slip(), tail_top),
    }
}

// MARK: - Headless scene builder (`--scene slip-break-<slug>`)

fn stage(children: Vec<AnyElement>) -> AnyElement {
    let mut row = div().flex().flex_row().items_start().justify_center().gap(px(36.0));
    for c in children {
        row = row.child(c);
    }
    div()
        .size_full()
        .bg(col(hue::GROUND))
        .flex()
        .items_start()
        .justify_center()
        .pt(px(28.0))
        .px(px(28.0))
        .pb(px(32.0))
        .child(row)
        .into_any_element()
}

/// Framed viewport simulating a short/tight screen at `zoom_k` (red hairline shows the screen edge
/// so overflow and pushed-off actions like `Quit Iris` or `Update & reopen` are unmistakable).
fn clipped_viewport(s: &Slip, w: f32, h: f32, zoom_k: f32, scale: f32) -> AnyElement {
    let prev = slip::max_width();
    slip::set_max_width(slip::max_width_for_screen(w / zoom_k));
    let built = crate::parts::with_zoom(zoom_k, || slip::slip_live_with(s, 1000.0, None, Tail::default(), scale));
    slip::set_max_width(prev);
    div()
        .w(px(w))
        .h(px(h))
        .overflow_hidden()
        .bg(col(hue::GROUND))
        .border_1()
        .border_color(gpui::rgba(0xB02A1E99))
        .flex()
        .items_start()
        .justify_center()
        .pt(px(12.0))
        .child(built)
        .into_any_element()
}

/// Headless scene builder for `--snap <png> --scene slip-break-<slug>`.
pub fn scene(slug: &str, scale: f32) -> Option<AnyElement> {
    let t = 1000.0;
    let one = |s: &Slip, tail: Tail| slip::slip_live_with(s, t, None, tail, scale).into_any_element();
    Some(match slug {
        "demo" => stage(vec![one(&demo_slip(), Tail::default())]),
        "demo-updates" => stage(vec![
            one(&demo_updates_uptodate(), Tail::default()),
            one(&demo_updates_behind(), Tail::default()),
        ]),
        "worst-rows" => stage(vec![
            one(&worst_rows_long_titles_slip(), Tail::default()),
            one(&worst_rows_chords_slip(), Tail::default()),
        ]),
        "worst-header-detail" => stage(vec![
            one(&worst_header_problem_slip(), Tail::default()),
            one(&worst_header_shortcut_taken_slip(), Tail::default()),
        ]),
        "worst-progress" => stage(vec![
            one(&worst_progress_slip(1.0), Tail::default()),
            one(&worst_progress_slip(1.4), Tail::default()),
            one(&worst_progress_slip(-0.2), Tail::default()),
            one(&worst_progress_slip(f64::NAN), Tail::default()),
        ]),
        "worst-progress-100" => stage(vec![one(&worst_progress_slip(1.0), Tail::default())]),
        "worst-progress-nan" => stage(vec![
            one(&worst_progress_slip(f64::NAN), Tail::default()),
            one(&worst_updating_nan_slip(), Tail::default()),
        ]),
        "worst-tail-edge" => stage(vec![
            one(&demo_slip(), Tail { edge: TailEdge::Top, offset: -140.0 }),
            one(&win_bottom_tail_slip(), Tail { edge: TailEdge::Bottom, offset: 140.0 }),
            one(&demo_slip(), Tail { edge: TailEdge::None, offset: 0.0 }),
        ]),
        "worst-empty" => stage(vec![
            one(&worst_empty_groups_slip(), Tail::default()),
            one(&worst_all_busy_slip(), Tail::default()),
            one(&empty_updates_slip(), Tail::default()),
        ]),
        "worst-page-title" => stage(vec![
            one(&worst_page_title_slip(), Tail::default()),
            one(&worst_page_real_required_slip(), Tail::default()),
        ]),
        "worst-page-changes" => stage(vec![
            one(&worst_page_changes_slip(), Tail::default()),
            one(&worst_page_changes_max_slip(), Tail::default()),
        ]),
        "worst-page-rtl-cjk" => stage(vec![
            one(&worst_page_rtl_slip(), Tail::default()),
            one(&worst_page_cjk_vi_slip(), Tail::default()),
        ]),
        "worst-tall" => stage(vec![
            clipped_viewport(&max_tall_slip(), 640.0, 560.0, 2.0, scale),
            clipped_viewport(&worst_page_changes_slip(), 640.0, 560.0, 2.0, scale),
        ]),
        "one" => stage(vec![
            one(&one_slip(), Tail::default()),
            one(&one_updates_slip(), Tail::default()),
        ]),
        "toggle-demo" => workbench_frame(Dataset::Demo, false, 0, 1.0, scale).into_any_element(),
        "toggle-worst" => workbench_frame(Dataset::Worst, false, 0, 1.0, scale).into_any_element(),
        _ => return None,
    })
}

// MARK: - Dev-only persistence (reload keeps selection)

fn state_file() -> PathBuf {
    std::env::temp_dir().join("iris-slip-break-state.txt")
}

fn load_saved_dataset() -> Dataset {
    std::fs::read_to_string(state_file())
        .ok()
        .and_then(|s| Dataset::from_slug(s.trim()))
        .unwrap_or(Dataset::Demo)
}

fn save_dataset(d: Dataset) {
    let _ = std::fs::write(state_file(), d.slug());
}

// MARK: - Interactive dev-only workbench (`--slip-break`)

fn workbench_frame(dataset: Dataset, updates_page: bool, variant: usize, zoom_k: f32, scale: f32) -> Div {
    let (s, tail) = slip_for(dataset, updates_page, variant);
    let built = crate::parts::with_zoom(zoom_k, || slip::slip_live_with(&s, 1000.0, None, tail, scale));
    div()
        .relative()
        .size_full()
        .bg(col(hue::GROUND))
        .flex()
        .flex_col()
        .items_center()
        .pt(px(28.0))
        .child(built)
        .child(toggle_bar_static(dataset, updates_page, (zoom_k - 2.0).abs() < 0.01))
}

fn toggle_bar_static(active: Dataset, updates_page: bool, zoom_2x: bool) -> Div {
    let mut track = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(2.0))
        .p(px(3.0))
        .rounded(px(9.0))
        .bg(gpui::rgb(0xE2E2E6))
        .border_1()
        .border_color(gpui::rgba(0x00000018));
    for d in Dataset::ALL {
        let on = d == active;
        let mut pill = div()
            .px(px(10.0))
            .py(px(5.0))
            .rounded(px(6.5))
            .font_family(".SystemUIFont")
            .text_size(px(12.0))
            .line_height(px(14.0))
            .text_color(if on { gpui::rgb(0x111111) } else { gpui::rgb(0x555558) })
            .child(d.label());
        if on {
            pill = pill.bg(gpui::rgb(0xFFFFFF));
        }
        track = track.child(pill);
    }
    let page_pill = div()
        .ml(px(8.0))
        .px(px(9.0))
        .py(px(5.0))
        .rounded(px(8.0))
        .font_family(".SystemUIFont")
        .text_size(px(11.5))
        .bg(if updates_page { gpui::rgb(0xFFFFFF) } else { gpui::rgb(0xE2E2E6) })
        .border_1()
        .border_color(gpui::rgba(0x00000018))
        .text_color(gpui::rgb(0x222224))
        .child(if updates_page { "View: Updates" } else { "View: Slip" });
    let zoom_pill = div()
        .ml(px(6.0))
        .px(px(9.0))
        .py(px(5.0))
        .rounded(px(8.0))
        .font_family(".SystemUIFont")
        .text_size(px(11.5))
        .bg(if zoom_2x { gpui::rgb(0xFFFFFF) } else { gpui::rgb(0xE2E2E6) })
        .border_1()
        .border_color(gpui::rgba(0x00000018))
        .text_color(gpui::rgb(0x222224))
        .child(if zoom_2x { "Zoom: 200%" } else { "Zoom: 100%" });
    div()
        .absolute()
        .bottom(px(16.0))
        .left_0()
        .right_0()
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .child(track)
        .child(page_pill)
        .child(zoom_pill)
}

struct SlipBreakView {
    dataset: Dataset,
    updates_page: bool,
    variant: usize,
    highlighted: Option<&'static str>,
    zoom_k: f32,
    focus: FocusHandle,
}

impl SlipBreakView {
    fn set_dataset(&mut self, d: Dataset, cx: &mut Context<Self>) {
        self.dataset = d;
        self.variant = 0;
        self.highlighted = None;
        save_dataset(d);
        cx.notify();
    }
}

impl Render for SlipBreakView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::riso::let_go_of_last_frame(window);
        let scale = window.scale_factor();
        let (mut s, tail) = slip_for(self.dataset, self.updates_page, self.variant);
        if let Some(h) = self.highlighted {
            s.highlighted = Some(h);
        }
        let entity = cx.entity();
        let hover = {
            let e = entity.clone();
            move |id: &'static str| -> Box<dyn Fn(&bool, &mut Window, &mut App)> {
                let e = e.clone();
                Box::new(move |inside, _, cx| {
                    e.update(cx, |v, cx| {
                        if *inside {
                            v.highlighted = Some(id);
                            cx.notify();
                        } else if v.highlighted == Some(id) {
                            v.highlighted = None;
                            cx.notify();
                        }
                    });
                })
            }
        };
        let press = {
            let e = entity.clone();
            move |id: &'static str| -> Box<dyn Fn(&ClickEvent, &mut Window, &mut App)> {
                let e = e.clone();
                Box::new(move |_, _, cx| {
                    e.update(cx, |v, cx| match id {
                        "update" => {
                            v.updates_page = true;
                            cx.notify();
                        }
                        "back" => {
                            v.updates_page = false;
                            cx.notify();
                        }
                        _ => {}
                    });
                })
            }
        };
        let acts = slip::Acts { hover: &hover, press: &press };
        let built = crate::parts::with_zoom(self.zoom_k, || slip::slip_live_with(&s, 1000.0, Some(&acts), tail, scale));

        let mut track = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(2.0))
            .p(px(3.0))
            .rounded(px(9.0))
            .bg(gpui::rgb(0xE2E2E6))
            .border_1()
            .border_color(gpui::rgba(0x00000018));
        for d in Dataset::ALL {
            let on = d == self.dataset;
            let mut pill = div()
                .id(SharedString::from(format!("slip-break-seg-{}", d.slug())))
                .cursor_pointer()
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(6.5))
                .font_family(".SystemUIFont")
                .text_size(px(12.0))
                .line_height(px(14.0))
                .text_color(if on { gpui::rgb(0x111111) } else { gpui::rgb(0x555558) })
                .on_click(cx.listener(move |v, _, _, cx| v.set_dataset(d, cx)))
                .child(d.label());
            if on {
                pill = pill.bg(gpui::rgb(0xFFFFFF));
            }
            track = track.child(pill);
        }

        let page_btn = div()
            .id("slip-break-page")
            .cursor_pointer()
            .ml(px(8.0))
            .px(px(9.0))
            .py(px(5.0))
            .rounded(px(8.0))
            .font_family(".SystemUIFont")
            .text_size(px(11.5))
            .bg(if self.updates_page { gpui::rgb(0xFFFFFF) } else { gpui::rgb(0xE2E2E6) })
            .border_1()
            .border_color(gpui::rgba(0x00000018))
            .text_color(gpui::rgb(0x222224))
            .on_click(cx.listener(|v, _, _, cx| {
                v.updates_page = !v.updates_page;
                v.variant = 0;
                cx.notify();
            }))
            .child(if self.updates_page { "View: Updates" } else { "View: Slip" });

        let zoom_2x = (self.zoom_k - 2.0).abs() < 0.01;
        let zoom_btn = div()
            .id("slip-break-zoom")
            .cursor_pointer()
            .ml(px(6.0))
            .px(px(9.0))
            .py(px(5.0))
            .rounded(px(8.0))
            .font_family(".SystemUIFont")
            .text_size(px(11.5))
            .bg(if zoom_2x { gpui::rgb(0xFFFFFF) } else { gpui::rgb(0xE2E2E6) })
            .border_1()
            .border_color(gpui::rgba(0x00000018))
            .text_color(gpui::rgb(0x222224))
            .on_click(cx.listener(|v, _, _, cx| {
                v.zoom_k = if (v.zoom_k - 2.0).abs() < 0.01 { 1.0 } else { 2.0 };
                cx.notify();
            }))
            .child(if zoom_2x { "Zoom: 200%" } else { "Zoom: 100%" });

        div()
            .relative()
            .size_full()
            .track_focus(&self.focus)
            .bg(col(hue::GROUND))
            .flex()
            .flex_col()
            .items_center()
            .pt(px(28.0))
            .on_key_down(cx.listener(|v, e: &KeyDownEvent, _, cx| {
                let count = if v.updates_page { 4 } else { WORST_VARIANTS };
                match e.keystroke.key.as_str() {
                    "escape" if v.updates_page => {
                        v.updates_page = false;
                        cx.notify();
                    }
                    "u" => {
                        v.updates_page = !v.updates_page;
                        v.variant = 0;
                        cx.notify();
                    }
                    "tab" => {
                        v.variant = if e.keystroke.modifiers.shift {
                            (v.variant + count - 1) % count
                        } else {
                            (v.variant + 1) % count
                        };
                        cx.notify();
                    }
                    "1" | "2" | "3" | "4" | "5" | "6" => {
                        let idx = e.keystroke.key.parse::<usize>().unwrap() - 1;
                        v.variant = idx % count;
                        cx.notify();
                    }
                    _ => {}
                }
            }))
            .child(built)
            .child(
                div()
                    .absolute()
                    .bottom(px(16.0))
                    .left_0()
                    .right_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .child(track)
                    .child(page_btn)
                    .child(zoom_btn),
            )
    }
}

/// Launches the dev-only interactive Demo / Worst-case menu bar slip workbench window.
pub fn run(initial: Option<Dataset>) {
    let start_dataset = initial.unwrap_or_else(load_saved_dataset);
    save_dataset(start_dataset);
    gpui_platform::application().run(move |cx: &mut App| {
        crate::start(cx);
        let bounds = Bounds { origin: point(px(180.0), px(100.0)), size: size(px(860.0), px(680.0)) };
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("Iris Slip — Break UI".into()),
                appears_transparent: false,
                traffic_light_position: None,
            }),
            focus: true,
            show: true,
            is_resizable: true,
            ..Default::default()
        };
        cx.open_window(options, |window, cx| {
            let view = cx.new(|cx| SlipBreakView {
                dataset: start_dataset,
                updates_page: false,
                variant: 0,
                highlighted: None,
                zoom_k: 1.0,
                focus: cx.focus_handle(),
            });
            let focus = view.read(cx).focus.clone();
            window.focus(&focus, cx);
            view
        })
        .unwrap();
        cx.on_window_closed(|cx, _| cx.quit()).detach();
    });
}
