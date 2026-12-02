//! Dev-only `/break-ui` worst-case fixtures and toggle workbench for the Iris panel (`panel.rs`).
//!
//! Feeds realistic worst-case data (from `CATALOG.md` and Iris's real backend limits) through the
//! untouched `panel::panel` boundary (`model::Panel`). Never compiled into shipped builds
//! (`#[cfg(feature = "tooling")]`).
//!
//! Run interactively:
//!   `(cd gpui && cargo run --features tooling -- --panel-break [--data demo|worst|empty|one|max6k])`
//!
//! Render headless snapshots:
//!   `(cd gpui && cargo run --features tooling -- --snap out.png --scene panel-break-<id> --size WxH)`

use std::path::PathBuf;

use gpui::*;

use crate::model::{self, Answer, Failure, Panel, Phase, Verdict};
use crate::panel;
use crate::riso::{col, hue};

/// Top-level datasets exposed in the dev-only bottom-center toggle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dataset {
    Demo,
    Worst,
    Empty,
    One,
    Max6k,
}

impl Dataset {
    pub const ALL: [Dataset; 5] = [Dataset::Demo, Dataset::Worst, Dataset::Empty, Dataset::One, Dataset::Max6k];

    pub fn slug(self) -> &'static str {
        match self {
            Dataset::Demo => "demo",
            Dataset::Worst => "worst",
            Dataset::Empty => "empty",
            Dataset::One => "one",
            Dataset::Max6k => "max6k",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Dataset::Demo => "Demo data",
            Dataset::Worst => "Worst case",
            Dataset::Empty => "Empty",
            Dataset::One => "One",
            Dataset::Max6k => "Max 6k",
        }
    }

    pub fn from_slug(s: &str) -> Option<Dataset> {
        match s {
            "demo" => Some(Dataset::Demo),
            "worst" => Some(Dataset::Worst),
            "empty" => Some(Dataset::Empty),
            "one" => Some(Dataset::One),
            "max6k" => Some(Dataset::Max6k),
            _ => None,
        }
    }
}

/// Six realistic custom tones hitting `ToneList::PANEL_ROOM` (6): long English labels (like the
/// example "Customer update" in Settings › Tones), a 30-char German compound, an emoji-first tab,
/// and a CJK tab.
fn worst_tones() -> Vec<String> {
    vec![
        "Fix".into(),
        "Customer update".into(),
        "Executive summary".into(),
        "Benachrichtigungseinstellungen".into(),
        "🦊 Casual".into(),
        "中文回复".into(),
    ]
}

/// Realistic multi-paragraph draft with Polish, Vietnamese stacked diacritics, ZWJ emoji, CJK,
/// Arabic RTL, an unbreakable email, an unbreakable URL, raw HTML/Markdown literals, and `\n\n`
/// paragraph breaks — with changes landing after emoji, CJK, and blank lines.
fn worst_diff_panel() -> Panel {
    let original = concat!(
        "Hi Aleksandra Wiśniewska-Kowalczyk and Đặng Thị Ngọc Hân, 👩🏽‍💻 Priya and 王秀英 its look fine for Q3.\n\n",
        "Please cc bartholomew.fitzgerald@northwind-industries-holdings.example.com and نور الهدى عبد الرحمن on https://example.com/workspaces/acme/projects/q3-launch/docs/9f8e7d6c5b4a?tab=comments&filter=unresolved before merge.\n\n",
        "Keep literal <script>alert(1)</script>, &amp;, and **bold** intact; one thing need to change today."
    );
    let fixed = concat!(
        "Hi Aleksandra Wiśniewska-Kowalczyk and Đặng Thị Ngọc Hân, 👩🏽‍💻 Priya and 王秀英 — it looks great for Q3!\n\n",
        "Please copy bartholomew.fitzgerald@northwind-industries-holdings.example.com and نور الهدى عبد الرحمن on https://example.com/workspaces/acme/projects/q3-launch/docs/9f8e7d6c5b4a?tab=comments&filter=unresolved prior to merging.\n\n",
        "Keep literal <script>alert(1)</script>, &amp;, and **bold** intact; one item needs to change today."
    );
    Panel {
        original: original.into(),
        tones: worst_tones(),
        selected: 0,
        phase: Phase::Done(Answer::fix(original, fixed, Some(Verdict::Heavy), false)),
        app_name: Some("Microsoft Visual Studio Code - Insiders".into()),
        app_bundle: Some("com.example.missing-app-bundle".into()),
        can_replace: true,
        copied: false,
        retry_note: None,
    }
}

/// Translated non-English draft (CJK + Vietnamese + Arabic + unbreakable URL + long filename in
/// `"You wrote: ..."`), paired with a CJK app name on the masking tape.
fn worst_translated_panel() -> Panel {
    let original = concat!(
        "明天下午三点半在会议室开会讨论第三季度产品路线图和客户反馈，请通知王秀英、Đặng Thị Ngọc Hân 和 نور الهدى，",
        "查看 https://example.com/workspaces/acme/projects/q3-launch/docs/9f8e7d6c5b4a?tab=comments&filter=unresolved ",
        "以及附件 Q3 Board Deck — FINAL (revised) v12 [approved by legal].pdf，确认 1,284 位用户的迁移计划。"
    );
    let english = concat!(
        "The meeting to discuss the Q3 product roadmap and customer feedback is tomorrow at 3:30 PM in the conference room. ",
        "Please notify Wang Xiuying, Đặng Thị Ngọc Hân, and Noor Al-Huda, review https://example.com/workspaces/acme/projects/q3-launch/docs/9f8e7d6c5b4a?tab=comments&filter=unresolved ",
        "and Q3 Board Deck — FINAL (revised) v12 [approved by legal].pdf, and confirm the migration plan for 1,284 users."
    );
    Panel {
        original: original.into(),
        tones: worst_tones(),
        selected: 1,
        phase: Phase::Done(Answer::fix(original, english, None, true)),
        app_name: Some("微信 (WeChat Desktop)".into()),
        app_bundle: Some("com.tencent.xinWeChat".into()),
        can_replace: true,
        copied: false,
        retry_note: None,
    }
}

/// Real Windows `ProblemNote` string (`ProblemNote.swift:67,72`) with `can_retry: false`, plus
/// tabs, Windows `\r\n`, repeated spaces, camera filename, and plus-addressed email in draft.
fn worst_problem_win_panel() -> Panel {
    let original = "  Sam   Lee\t\tsent\r\nIMG_20250914_183022_HDR_portrait_edited_edited.HEIC to first.last+billing-notifications@example.com";
    Panel {
        original: original.into(),
        tones: worst_tones(),
        selected: 2,
        phase: Phase::Failed(Failure {
            note: "i need my model first. open setup from the iris icon by the clock".into(),
            can_retry: false,
        }),
        app_name: Some("Slack".into()),
        app_bundle: Some("com.tinyspeck.slackmacgap".into()),
        can_replace: true,
        copied: false,
        retry_note: None,
    }
}

/// Real Mac `NOT_DOWNLOADED` (`model::NOT_DOWNLOADED`) with `can_retry: false` (shows Next tone).
fn worst_problem_mac_panel() -> Panel {
    Panel {
        original: "Christopher Alexander Montgomery III asked about the Q3 launch timeline.".into(),
        tones: worst_tones(),
        selected: 3,
        phase: Phase::Failed(model::NOT_DOWNLOADED),
        app_name: Some("Slack".into()),
        app_bundle: Some("com.tinyspeck.slackmacgap".into()),
        can_replace: true,
        copied: false,
        retry_note: None,
    }
}

/// Real retryable failure (`ProblemNote.swift:49`) — tests `problem_note` + `Try again` button width
/// on Mac (`⌘R`) and Windows (`Ctrl+R`).
fn worst_problem_retry_panel() -> Panel {
    Panel {
        original: "Konstantin Oberhauser-Wettstein sent an update on Paramètres de confidentialité et de sécurité.".into(),
        tones: model::default_tones(),
        selected: 0,
        phase: Phase::Failed(Failure {
            note: "couldn't make sense of this. one more go?".into(),
            can_retry: true,
        }),
        app_name: Some("Slack".into()),
        app_bundle: Some("com.tinyspeck.slackmacgap".into()),
        can_replace: true,
        copied: false,
        retry_note: None,
    }
}

/// Unchanged (`LooksGood`) with emoji + Vietnamese app name on tape and `Done` button.
fn worst_looks_good_panel() -> Panel {
    let clean = "Ólafur Darri Ólafsson & Seán O'Brien-Ó Súilleabháin confirmed 1,284 seats ($12,345,678.90) for María José de la Cruz y Fernández.";
    Panel {
        original: clean.into(),
        tones: worst_tones(),
        selected: 4,
        phase: Phase::Done(Answer::fix(clean, clean, Some(Verdict::Unchanged), false)),
        app_name: Some("🦊 Firefox Nightly — Đặng".into()),
        app_bundle: Some("org.mozilla.nightly".into()),
        can_replace: true,
        copied: false,
        retry_note: None,
    }
}

/// Long `retry_note` starting with non-ASCII capital (`Ó`) beside a long app name + Replace button.
fn worst_retry_note_panel() -> Panel {
    let orig = "hey, i have checked the PR and its look fine";
    let fixed = "Hey, I have checked the PR and it looks fine.";
    Panel {
        original: orig.into(),
        tones: worst_tones(),
        selected: 5,
        phase: Phase::Done(Answer::fix(orig, fixed, Some(Verdict::Minor), false)),
        app_name: Some("T3 Code (Nightly) Preview Edition".into()),
        app_bundle: Some("com.t3tools.t3code".into()),
        can_replace: true,
        copied: false,
        retry_note: Some("Ólafur's rewrite came out the same twice in a row".into()),
    }
}

/// Two long apps sharing a common prefix + `BigRewrite` badge (tests tight footer + tape icon cache collision).
fn worst_tight_footer_panel() -> Panel {
    let orig = "hey, i have checked the PR and its look fine but one thing need to change before merge";
    let rewrite = "Hi team, I've reviewed the pull request thoroughly and one issue must be resolved before merging.";
    Panel {
        original: orig.into(),
        tones: model::default_tones(),
        selected: 0,
        phase: Phase::Done(Answer::fix(orig, rewrite, Some(Verdict::Heavy), false)),
        app_name: Some("Microsoft Visual Studio Code - Insiders (Workspace)".into()),
        app_bundle: Some("com.microsoft.VSCodeInsiders".into()),
        can_replace: true,
        copied: false,
        retry_note: None,
    }
}

/// Pure CJK paragraph with inline diff (tests `wrap()` column width overflow & pink marker drift).
fn worst_cjk_diff_panel() -> Panel {
    let orig = "明天下午三点半在会议室开会讨论第三季度产品路线图和客户反馈，请通知王秀英、李明、张伟和赵敏准时参加并提前阅读文档，如果有任何问题请发邮件联系。";
    let fixed = "明天下午三点半在会议室开会讨论第三季度产品路线图和客户反馈，请通知王秀英、李明、张伟和陈敏准时参加并提前审阅设计文档，如有任何疑问请发邮件联系。";
    Panel {
        original: orig.into(),
        tones: model::default_tones(),
        selected: 0,
        phase: Phase::Done(Answer::fix(orig, fixed, Some(Verdict::Minor), false)),
        app_name: Some("Slack".into()),
        app_bundle: Some("com.tinyspeck.slackmacgap".into()),
        can_replace: true,
        copied: false,
        retry_note: None,
    }
}

/// Pure RTL Arabic paragraph with punctuation & inline diff.
fn worst_rtl_panel() -> Panel {
    let orig = "مرحباً نور الهدى عبد الرحمن، لقد راجعت التقرير النهائي للربع الثالث (النسخة 12) ويبدو جيداً جداً قبل الإرسال.";
    let fixed = "مرحباً نور الهدى عبد الرحمن، لقد راجعت التقرير النهائي للربع الثالث (النسخة 12)، ويبدو ممتازاً قبل الإرسال!";
    Panel {
        original: orig.into(),
        tones: vec!["Fix".into(), "رسمي".into(), "ودّي".into(), "أقصر".into(), "أوضح".into()],
        selected: 1,
        phase: Phase::Done(Answer::tone(orig, fixed, false)),
        app_name: Some("رسائل".into()),
        app_bundle: Some("com.apple.MobileSMS".into()),
        can_replace: true,
        copied: false,
        retry_note: None,
    }
}

/// Empty dataset: empty original, empty tones (tests fallback), empty app name, empty failure.
fn empty_panel() -> Panel {
    Panel {
        original: String::new(),
        tones: vec![],
        selected: 0,
        phase: Phase::Failed(Failure { note: "nothing here to rewrite".into(), can_retry: false }),
        app_name: Some(String::new()),
        app_bundle: None,
        can_replace: true,
        copied: false,
        retry_note: None,
    }
}

/// Empty app name on a `Done` state (shows empty masking tape beside Replace).
fn empty_app_done_panel() -> Panel {
    let orig = "hey, its look fine";
    let fixed = "Hey, it looks fine.";
    Panel {
        original: orig.into(),
        tones: vec!["".into(), "Fix".into()],
        selected: 0,
        phase: Phase::Done(Answer::fix(orig, fixed, Some(Verdict::Minor), false)),
        app_name: Some(String::new()),
        app_bundle: None,
        can_replace: true,
        copied: false,
        retry_note: None,
    }
}

/// One dataset: single tone (`["Fix"]` — exposes hardcoded `TONES.len()` showing `⇥ NEXT TONE`!),
/// 1-letter draft (`"J"`), 1-letter app name (`"X"`).
fn one_panel() -> Panel {
    Panel {
        original: "J".into(),
        tones: vec!["Fix".into()],
        selected: 0,
        phase: Phase::Done(Answer::fix("J", "J.", Some(Verdict::Minor), false)),
        app_name: Some("X".into()),
        app_bundle: None,
        can_replace: true,
        copied: false,
        retry_note: None,
    }
}

/// One-tone failed check: should NOT show `⇥ NEXT TONE` when only 1 tone exists.
fn one_failed_panel() -> Panel {
    Panel {
        original: "J".into(),
        tones: vec!["Fix".into()],
        selected: 0,
        phase: Phase::Failed(Failure { note: "just one letter? give me a sentence".into(), can_retry: false }),
        app_name: Some("X".into()),
        app_bundle: None,
        can_replace: true,
        copied: false,
        retry_note: None,
    }
}

/// Realistic ~5,950-character draft (just under `Rewriter.maxInputCharacters = 6000`) with minor
/// edits across paragraphs, testing scrolling, scrollbar, top/bottom fades, and marker count.
fn max6k_panel() -> Panel {
    let para_orig = concat!(
        "Hi Aleksandra Wiśniewska-Kowalczyk, i have reviewed the Q3 rollout memo for our 1,284 workspace accounts ",
        "and its look mostly solid, but one thing need to change before we send it to bartholomew.fitzgerald@northwind-industries-holdings.example.com. ",
        "Please make sure the migration checklist links directly to https://example.com/workspaces/acme/projects/q3-launch/docs/9f8e7d6c5b4a?tab=comments ",
        "and notes that Q3 Board Deck — FINAL (revised) v12 [approved by legal].pdf replaces last month's draft.\n\n"
    );
    let para_fixed = concat!(
        "Hi Aleksandra Wiśniewska-Kowalczyk, I have reviewed the Q3 rollout memo for our 1,284 workspace accounts ",
        "and it looks mostly solid, but one thing needs to change before we send it to bartholomew.fitzgerald@northwind-industries-holdings.example.com. ",
        "Please make sure the migration checklist links directly to https://example.com/workspaces/acme/projects/q3-launch/docs/9f8e7d6c5b4a?tab=comments ",
        "and notes that Q3 Board Deck — FINAL (revised) v12 [approved by legal].pdf replaces last month's draft.\n\n"
    );
    // 11 paragraphs ≈ 5,450 chars (under 6,000-char Rewriter limit).
    let mut orig = String::new();
    let mut fixed = String::new();
    for i in 1..=11 {
        orig.push_str(&format!("Section {i:02} — "));
        orig.push_str(para_orig);
        fixed.push_str(&format!("Section {i:02} — "));
        fixed.push_str(para_fixed);
    }
    let orig = orig.trim_end().to_string();
    let fixed = fixed.trim_end().to_string();
    // Build segments without invoking O(N*M) LCS on 5.5k chars: match how Swift's WordDiff produces
    // per-paragraph diffs when edits are localized.
    let mut segs = Vec::new();
    for i in 1..=11 {
        let mut p_segs = model::diff(&format!("Section {i:02} — {para_orig}"), &format!("Section {i:02} — {para_fixed}"));
        if i == 11 {
            if let Some(model::Seg::Same(last)) = p_segs.last_mut() {
                *last = last.trim_end().to_string();
            }
        }
        segs.extend(p_segs);
    }
    Panel {
        original: orig,
        tones: model::default_tones(),
        selected: 0,
        phase: Phase::Done(Answer {
            fix: true,
            text: fixed,
            segments: segs,
            verdict: Some(Verdict::Minor),
            translated: false,
            keep: vec![],
        }),
        app_name: Some("Slack".into()),
        app_bundle: Some("com.tinyspeck.slackmacgap".into()),
        can_replace: true,
        copied: false,
        retry_note: None,
    }
}

/// Long CJK translated draft (`translated: true`) inside `max_body(1080.0)` to test `"You wrote:"`
/// height underestimation & bottom clipping / broken scroll travel.
fn max6k_translated_cjk_panel() -> Panel {
    let block = "明天下午三点半在会议室开会讨论第三季度产品路线图和客户反馈，请通知王秀英、李明、张伟和陈敏准时参加并提前阅读完整设计文档。";
    let orig = std::iter::repeat_n(block, 22).collect::<Vec<_>>().join("\n");
    let english = "Tomorrow at 3:30 PM we will meet in the conference room to review the Q3 product roadmap and customer feedback. Please notify Wang Xiuying, Li Ming, Zhang Wei, and Chen Min to join on time and read the full design doc beforehand.";
    Panel {
        original: orig.clone(),
        tones: model::default_tones(),
        selected: 0,
        phase: Phase::Done(Answer::fix(&orig, english, None, true)),
        app_name: Some("Slack".into()),
        app_bundle: Some("com.tinyspeck.slackmacgap".into()),
        can_replace: true,
        copied: false,
        retry_note: None,
    }
}

/// Tests ZWJ emoji (`👩🏽‍💻`) right at column 67 (unbreakable line wrap boundary) + `cut()` slicing
/// a ZWJ emoji in a long app name + `Phase::Preparing` loading row.
fn worst_emoji_wrap_panel() -> Panel {
    // 65 ASCII chars + ZWJ emoji (4 chars: U+1F469 U+1F3FD U+200D U+1F4BB) -> straddles column 67!
    let orig = "https://example.com/team/platform-infra/onboarding-checklist-v12/👩🏽‍💻priya-notes and its look fine";
    let fixed = "https://example.com/team/platform-infra/onboarding-checklist-v12/👩🏽‍💻priya-notes and it looks fine";
    Panel {
        original: orig.into(),
        tones: model::default_tones(),
        selected: 0,
        phase: Phase::Done(Answer::fix(orig, fixed, Some(Verdict::Minor), false)),
        app_name: Some("Workspace Builder 👩🏽‍💻 Studio".into()),
        app_bundle: Some("com.example.studio".into()),
        can_replace: true,
        copied: false,
        retry_note: None,
    }
}

/// Tests `Phase::Preparing` (waking model) on a draft with CJK/emoji + long text.
fn worst_preparing_panel() -> Panel {
    let orig = "明天下午三点半在会议室开会讨论第三季度产品路线图和客户反馈，请通知王秀英、李明、张伟和陈敏准时参加并提前阅读完整设计文档。";
    Panel {
        original: orig.into(),
        tones: model::default_tones(),
        selected: 0,
        phase: Phase::Preparing,
        app_name: Some("Slack".into()),
        app_bundle: Some("com.tinyspeck.slackmacgap".into()),
        can_replace: true,
        copied: false,
        retry_note: None,
    }
}

/// Panel for a given dataset and tab index.
pub fn panel_for(dataset: Dataset, tab: usize) -> Panel {
    match dataset {
        Dataset::Demo => {
            let mut p = crate::opening::panel_state();
            let t = tab.min(p.tones.len().saturating_sub(1));
            p.selected = t;
            p.phase = Phase::Done(crate::opening::answer(t));
            p
        }
        Dataset::Worst => match tab {
            0 => worst_diff_panel(),
            1 => worst_translated_panel(),
            2 => worst_problem_win_panel(),
            3 => worst_problem_mac_panel(),
            4 => worst_looks_good_panel(),
            _ => worst_retry_note_panel(),
        },
        Dataset::Empty => empty_panel(),
        Dataset::One => one_panel(),
        Dataset::Max6k => max6k_panel(),
    }
}

/// Headless scene builder for `--snap <png> --scene panel-break-<id>`.
pub fn scene(id: &str, scale: f32) -> Option<AnyElement> {
    let look = panel::Look { scale, icon: &crate::app_icon, pick: None, act: None };
    let (p, max_body_screen, zoom_k, clip_w): (Panel, Option<f32>, f32, Option<f32>) = match id {
        "demo" => (panel_for(Dataset::Demo, 0), None, 1.0, None),
        "worst-0" | "worst" => (worst_diff_panel(), Some(1080.0), 1.0, None),
        "worst-1" => (worst_translated_panel(), Some(1080.0), 1.0, None),
        "worst-2" => (worst_problem_win_panel(), None, 1.0, None),
        "worst-2b" => (worst_problem_retry_panel(), None, 1.0, None),
        "worst-3" => (worst_problem_mac_panel(), None, 1.0, None),
        "worst-4" => (worst_looks_good_panel(), None, 1.0, None),
        "worst-5" => (worst_retry_note_panel(), None, 1.0, None),
        "worst-tight" => (worst_tight_footer_panel(), None, 1.0, None),
        "worst-cjk" => (worst_cjk_diff_panel(), None, 1.0, None),
        "worst-rtl" => (worst_rtl_panel(), None, 1.0, None),
        "empty" => (empty_panel(), None, 1.0, None),
        "empty-done" => (empty_app_done_panel(), None, 1.0, None),
        "one" => (one_panel(), None, 1.0, None),
        "one-failed" => (one_failed_panel(), None, 1.0, None),
        "max6k" => (max6k_panel(), Some(1080.0), 1.0, None),
        "max6k-cjk-translated" => (max6k_translated_cjk_panel(), Some(1080.0), 1.0, None),
        "worst-emoji-wrap" => (worst_emoji_wrap_panel(), None, 1.0, None),
        "worst-preparing" => (worst_preparing_panel(), None, 1.0, None),
        "worst-narrow-320" => (worst_diff_panel(), Some(1080.0), 1.0, Some(320.0)),
        "worst-zoom-200" => (worst_diff_panel(), Some(1080.0), 2.0, None),
        "toggle-demo" => {
            return Some(workbench_frame(Dataset::Demo, 0, 1.0, scale).into_any_element());
        }
        "toggle-worst" => {
            return Some(workbench_frame(Dataset::Worst, 0, 1.0, scale).into_any_element());
        }
        _ => return None,
    };

    panel::set_max_body(max_body_screen.map(panel::max_body).unwrap_or(f32::INFINITY));
    if let Some(cw) = clip_w {
        panel::set_width(panel::width_for_screen(cw));
    } else if (zoom_k - 2.0).abs() < 0.01 {
        // 200% zoom inside a 980pt window = 490pt effective horizontal room.
        panel::set_width(panel::width_for_screen(490.0));
    }
    let built = crate::parts::with_zoom(zoom_k, || panel::panel(&p, &look));
    panel::set_width(panel::WIDTH);
    panel::set_max_body(f32::INFINITY);

    let mut frame = div()
        .size_full()
        .bg(col(hue::GROUND))
        .p(px(if clip_w.is_some() { 8.0 } else { panel::MARGIN.0 }))
        .child(built);
    if let Some(cw) = clip_w {
        frame = div()
            .size_full()
            .bg(col(hue::GROUND))
            .flex()
            .items_start()
            .justify_center()
            .pt(px(16.0))
            .child(
                div()
                    .w(px(cw))
                    .overflow_hidden()
                    .border_1()
                    .border_color(gpui::rgba(0x99333388))
                    .child(frame),
            );
    }
    Some(frame.into_any_element())
}

// MARK: - Dev-only persistence (reload keeps selection)

fn state_file() -> PathBuf {
    std::env::temp_dir().join("iris-panel-break-state.txt")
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

// MARK: - Interactive dev-only workbench (`--panel-break`)

/// Static preview of the workbench (panel + plain bottom-center segmented toggle) for snapshots.
fn workbench_frame(dataset: Dataset, tab: usize, zoom_k: f32, scale: f32) -> Div {
    let p = panel_for(dataset, tab);
    let look = panel::Look { scale, icon: &crate::app_icon, pick: None, act: None };
    panel::set_max_body(panel::max_body(1080.0));
    let built = crate::parts::with_zoom(zoom_k, || panel::panel(&p, &look));
    panel::set_max_body(f32::INFINITY);

    div()
        .relative()
        .size_full()
        .bg(col(hue::GROUND))
        .flex()
        .flex_col()
        .items_center()
        .pt(px(28.0))
        .child(built)
        .child(toggle_bar_static(dataset))
}

fn toggle_bar_static(active: Dataset) -> Div {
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
    div()
        .absolute()
        .bottom(px(16.0))
        .left_0()
        .right_0()
        .flex()
        .justify_center()
        .child(track)
}

struct BreakView {
    dataset: Dataset,
    tab: usize,
    zoom_k: f32,
    focus: FocusHandle,
}

impl BreakView {
    fn set_dataset(&mut self, d: Dataset, cx: &mut Context<Self>) {
        self.dataset = d;
        self.tab = 0;
        save_dataset(d);
        cx.notify();
    }

    fn set_tab(&mut self, i: usize, cx: &mut Context<Self>) {
        self.tab = i;
        cx.notify();
    }
}

impl Render for BreakView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::riso::let_go_of_last_frame(window);
        let scale = window.scale_factor();
        let p = panel_for(self.dataset, self.tab);
        let entity = cx.entity();
        let pick_fn = {
            let e = entity.clone();
            move |i: usize| -> crate::interact::Act {
                let e = e.clone();
                crate::interact::act(move |_, cx| e.update(cx, |v, cx| v.set_tab(i, cx)))
            }
        };
        let look = panel::Look { scale, icon: &crate::app_icon, pick: Some(&pick_fn), act: None };
        panel::set_max_body(panel::max_body(1080.0));
        let win_w = f32::from(window.bounds().size.width);
        let eff_w = (win_w / self.zoom_k).max(panel::MIN_WIDTH + 16.0);
        panel::set_width(panel::width_for_screen(eff_w));
        let built = crate::parts::with_zoom(self.zoom_k, || panel::panel(&p, &look));
        panel::set_width(panel::WIDTH);
        panel::set_max_body(f32::INFINITY);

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
                .id(SharedString::from(format!("break-seg-{}", d.slug())))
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

        // Neutral zoom toggle right beside the dataset toggle (100% / 200%).
        let zoom_2x = (self.zoom_k - 2.0).abs() < 0.01;
        let zoom_btn = div()
            .id("break-zoom")
            .cursor_pointer()
            .ml(px(8.0))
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
                let p = panel_for(v.dataset, v.tab);
                let n = p.tones.len().max(1);
                match e.keystroke.key.as_str() {
                    "tab" => {
                        let next = if e.keystroke.modifiers.shift { (v.tab + n - 1) % n } else { (v.tab + 1) % n };
                        v.set_tab(next, cx);
                    }
                    "1" | "2" | "3" | "4" | "5" | "6" => {
                        let idx = e.keystroke.key.parse::<usize>().unwrap() - 1;
                        if idx < n {
                            v.set_tab(idx, cx);
                        }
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
                    .child(zoom_btn),
            )
    }
}

/// Launches the dev-only interactive Demo / Worst-case panel workbench window.
pub fn run(initial: Option<Dataset>) {
    let start_dataset = initial.unwrap_or_else(load_saved_dataset);
    save_dataset(start_dataset);
    gpui_platform::application().run(move |cx: &mut App| {
        crate::start(cx);
        let bounds = Bounds { origin: point(px(160.0), px(120.0)), size: size(px(860.0), px(620.0)) };
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions { title: Some("Iris Panel — Break UI".into()), appears_transparent: false, traffic_light_position: None }),
            focus: true,
            show: true,
            is_resizable: true,
            ..Default::default()
        };
        cx.open_window(options, |window, cx| {
            let view = cx.new(|cx| BreakView { dataset: start_dataset, tab: 0, zoom_k: 1.0, focus: cx.focus_handle() });
            let focus = view.read(cx).focus.clone();
            window.focus(&focus, cx);
            view
        })
        .unwrap();
        cx.on_window_closed(|cx, _| cx.quit()).detach();
    });
}
