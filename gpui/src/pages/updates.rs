//! Settings › Updates (`UpdatesPage`): Your copy, set as an inverted riso poster (three-step
//! condensed caps with the key word knocked out in warm paper on a printed ink strip beside the
//! version figure, or the unified raining update garden band while downloading/installing), and
//! What's new: one version's changes printed beside its zine cover, the other versions as
//! small covers under them. The changelog is the one that ships inside Iris (Changelog.md).
//!
//! Snapshot switches: `IRIS_SAMPLE_CHANGELOG=1` reads the made-up versions,
//! `IRIS_UPDATE_CHECK=<state>` draws the check answered: idle, looking, updating, up-to-date,
//! new, release, required, recalled, failed, cant. `IRIS_UPDATES_START=<v>` opens another
//! version's notes and `IRIS_UPDATES_INSTALLED=<v>` says which one you have.
//!
//! The covers (masthead, version and title set in Martian at widths and weights GPUI has no cut
//! for, the big one turned 3°) and the poster's condensed type and inverted ink strip are printed
//! whole and cached.

use gpui::{Div, InteractiveElement, IntoElement, ParentElement, Role, StatefulInteractiveElement, Styled, div};
use tiny_skia::{FillRule, PathBuilder, Rect, Transform};

use crate::parts::*;
use crate::pen;
use crate::raster::{self, Sheet};
use crate::riso::{self, Plate, Rgb8, col, hue, ink};
use crate::settings::{Ctx, Values};

/// The version this copy is (`Updater.version`: a build without one says "dev").
fn installed() -> String {
    crate::updater::version()
}

fn shipped_issues() -> &'static [Issue] {
    static SHIPPED_ISSUES: std::sync::OnceLock<Vec<Issue>> = std::sync::OnceLock::new();
    SHIPPED_ISSUES.get_or_init(|| parse(SHIPPED))
}

thread_local! {
    /// What the live check came back with, for the words and figure (none in a snapshot:
    /// uses the preview defaults).
    static FACTS: std::cell::RefCell<Option<crate::updater::Status>> = const { std::cell::RefCell::new(None) };
    /// Where the live check stands, with its clocks, for the poster's staggered rise-in.
    static PHASE: std::cell::RefCell<Option<crate::updater::Phase>> = const { std::cell::RefCell::new(None) };
    /// Last non-looking poster state, kept dimmed in place while `Check::Looking` runs so nothing jumps.
    static LAST_SHOWN: std::cell::Cell<Check> = const { std::cell::Cell::new(Check::Idle) };
}

/// Duration of the 3-step poster entrance animation (90 ms max stagger + 240 ms rise + margin).
const POSTER_ANIM_SECS: f64 = 0.36;

/// True while a freshly arrived check answer is playing its 3-step rise-in animation.
pub fn is_animating(phase: &crate::updater::Phase) -> bool {
    matches!(phase, crate::updater::Phase::Answered(_, since) if since.elapsed().as_secs_f64() < POSTER_ANIM_SECS)
}

/// Where the live check stands, as this page draws it.
pub fn from_phase(phase: &crate::updater::Phase) -> Check {
    use crate::updater::Phase;
    let (check, facts) = match phase {
        Phase::Idle => (Check::Idle, None),
        Phase::Looking(_) => (Check::Looking, None),
        Phase::Updating(_) => (Check::Updating, None),
        Phase::Answered(st, _) => (check_of_status(st), Some(st.clone())),
    };
    if !matches!(check, Check::Looking | Check::Updating) {
        LAST_SHOWN.with(|c| c.set(check));
    }
    FACTS.with(|f| *f.borrow_mut() = facts);
    PHASE.with(|p| *p.borrow_mut() = Some(phase.clone()));
    check
}

/// Seeds this page from a background signed-feed verdict without replaying the rise-in.
pub fn from_watch_status(st: crate::updater::Status) -> Check {
    let check = check_of_status(&st);
    if !matches!(check, Check::Looking | Check::Updating) {
        LAST_SHOWN.with(|c| c.set(check));
    }
    FACTS.with(|f| *f.borrow_mut() = Some(st));
    PHASE.with(|p| *p.borrow_mut() = None);
    check
}

fn check_of_status(st: &crate::updater::Status) -> Check {
    use crate::updater::Status;
    match st {
        Status::UpToDate => Check::UpToDate,
        Status::Behind(..) => Check::New,
        Status::NewRelease(..) => Check::Release,
        Status::RequiredRelease(..) => Check::Required,
        Status::Recalled(..) => Check::Recalled,
        Status::Failed(_) => Check::Failed,
        Status::NoCheckout | Status::NoRemote => Check::Cant,
    }
}

/// The buttons after an update that didn't install: the one beside what went wrong, then the line for
/// the other and its button. A message that sends people to the download ("Download the installer
/// instead.") stands beside Download, and one that already offers both isn't said twice.
fn after_a_failure(message: &str) -> (&'static str, &'static str, &'static str) {
    let (first, other) = crate::update_install::ways_on(message);
    let words = if first == "Download" {
        "Or try once more from here. Your settings stay."
    } else if message.contains("yourself") {
        "Your settings stay either way."
    } else {
        "Or download it from GitHub yourself. Your settings stay."
    };
    (first, words, other)
}

/// Under an update that didn't install: telling us about it.
fn report_row(w: f32, scale: f32) -> Div {
    let (btn, btn_w) = crate::controls::button(&crate::controls::Button::secondary("Report this").compact().id("update-report"), scale, crate::interact::act(|_, cx| crate::live_settings::report(cx)));
    row()
        .w(z(w))
        .gap(z(12.0))
        .justify_between()
        .items_center()
        .child(para_floor("Keeps happening? Tell us, and see what we get before it goes.", caption(), hue::I10, (w - btn_w - 12.0).max(120.0)))
        .child(btn)
}

/// Where the new Iris can be downloaded by hand.
fn release_page() -> String {
    match facts() {
        Some(crate::updater::Status::NewRelease(_, page, _)) | Some(crate::updater::Status::RequiredRelease(_, page, _, _)) => page,
        _ => crate::updater::RELEASES.to_string(),
    }
}

fn facts() -> Option<crate::updater::Status> {
    FACTS.with(|f| f.borrow().clone())
}

/// The page's sections, `w` points wide.
pub fn content(v: &Values, w: f32, cx: &Ctx) -> Vec<Div> {
    let s = cx.scale;
    let check = v.update_check.unwrap_or_else(Check::from_env);
    let sample = if crate::textbridge::under_test() {
        std::env::var("IRIS_SAMPLE_CHANGELOG").is_ok_and(|v| v == "1")
    } else {
        static SAMPLE_FLAG: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *SAMPLE_FLAG.get_or_init(|| std::env::var("IRIS_SAMPLE_CHANGELOG").is_ok_and(|v| v == "1"))
    };
    // Read once: the live page draws every frame it scrolls.
    static SAMPLE_ISSUES: std::sync::OnceLock<Vec<Issue>> = std::sync::OnceLock::new();
    let changelog: &[Issue] = if sample { SAMPLE_ISSUES.get_or_init(|| parse(SAMPLE)) } else { shipped_issues() };
    let installed = if crate::textbridge::under_test() {
        std::env::var("IRIS_UPDATES_INSTALLED").unwrap_or_else(|_| installed())
    } else {
        static INSTALLED_VER: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        INSTALLED_VER.get_or_init(|| std::env::var("IRIS_UPDATES_INSTALLED").unwrap_or_else(|_| installed())).clone()
    };
    // The version picked from the shelf, live; else the one the snapshot asks for.
    let start = crate::live_settings::MOMENT.with(|m| m.borrow().picked_version.clone()).or_else(|| {
        if crate::textbridge::under_test() {
            std::env::var("IRIS_UPDATES_START").ok()
        } else {
            static START_VER: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
            START_VER.get_or_init(|| std::env::var("IRIS_UPDATES_START").ok()).clone()
        }
    });
    // Both sections in one stack: the page puts 30 between what it's given, Updates has 34.
    vec![column().w(z(w)).gap(z(34.0))
        .child(section(Some(1), "Your copy", None, None, Some(your_copy(v, &check, &installed, w, s)), w, s))
        .child(section(Some(2), "What's new", None, None, Some(version_notes(changelog, &installed, start.as_deref(), w, s)), w, s))]
}

// MARK: - The changelog (IrisCore's `Changelog`)

const SHIPPED: &str = include_str!("../../../Sources/Iris/Resources/Changelog.md");

/// `SampleChangelog.text`: made-up versions for trying the shelf with many.
const SAMPLE: &str = "# 0.5.0 · Night shift
date: 2027-04-02
## Dark paper
Iris prints on dark paper when your Mac is in dark mode.
- Faster first fix after waking.

# 0.4.0 · Many hands
date: 2027-02-14
## Tones you share
Send a tone to a friend as a link.

# 0.3.0 · Small print
date: 2027-01-09
## Quick Fix in more apps
Works in Figma comments and Linear.
## Fewer surprises
Big rewrites always ask first.
- The flower sways less under Reduce Motion.

# 0.2.0 · Second print
date: 2026-12-01
## Faster fixes
Fix comes back sooner on long messages.
- Settings remembers its page.

# 0.1.0 · First print
date: 2026-11-07
## Fix and four tones
Fix corrects grammar and spelling and keeps your words.
## Quick Fix
Fixes the text box you're in and replaces it straight away.
- The flower in the menu bar shows what Iris is doing.
";

#[derive(Clone, Debug)]
struct Issue {
    version: String,
    title: String,
    date: Option<String>,
    chapters: Vec<(String, String)>,
    also: Vec<String>,
    /// 1 for the first version ever: the number on its cover.
    number: usize,
}

/// The name of the issue this copy of Iris is (`"Fits the page"`), from the changelog it ships
/// with, for About's colophon. None for a version the changelog doesn't have.
pub fn installed_issue_title() -> Option<String> {
    let v = installed();
    shipped_issues().iter().find(|i| same(&i.version, &v)).map(|i| i.title.clone())
}

fn semver_core(v: &str) -> Option<(u64, u64, u64)> {
    let s = crate::update_policy::SemVer::parse(v)?;
    Some((s.major, s.minor, s.patch))
}

fn same(a: &str, b: &str) -> bool {
    matches!((semver_core(a), semver_core(b)), (Some(x), Some(y)) if x == y)
}

/// `Changelog.parse`, line for line.
fn parse(text: &str) -> Vec<Issue> {
    let mut issues: Vec<Issue> = Vec::new();
    let mut detail: Vec<String> = Vec::new();
    let mut in_chapter = false;
    let mut skipping = false;
    fn close(issues: &mut [Issue], detail: &mut Vec<String>, in_chapter: &mut bool) {
        if *in_chapter
            && let Some(last) = issues.last_mut()
            && let Some(ch) = last.chapters.last_mut()
        {
            ch.1 = detail.join(" ");
        }
        detail.clear();
        *in_chapter = false;
    }
    for raw in text.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix("## ") {
            close(&mut issues, &mut detail, &mut in_chapter);
            if issues.is_empty() || skipping {
                continue;
            }
            issues.last_mut().unwrap().chapters.push((rest.trim().to_string(), String::new()));
            in_chapter = true;
        } else if let Some(rest) = line.strip_prefix("# ") {
            close(&mut issues, &mut detail, &mut in_chapter);
            let head = rest.replace(" - ", " · ");
            let cut = head.find(['·', '—', '–', ':']).unwrap_or(head.len());
            let mut version = head[..cut].trim().to_string();
            if version.to_lowercase().starts_with('v') {
                version.remove(0);
            }
            let title = if cut < head.len() { head[cut..].chars().skip(1).collect::<String>().trim().to_string() } else { String::new() };
            skipping = semver_core(&version).is_none() || issues.iter().any(|i| same(&i.version, &version));
            if skipping {
                continue;
            }
            issues.push(Issue { version, title, date: None, chapters: vec![], also: vec![], number: 1 });
        } else if line.to_lowercase().starts_with("date:") {
            if issues.is_empty() || skipping {
                continue;
            }
            let d = line[5..].trim();
            issues.last_mut().unwrap().date = if d.is_empty() { None } else { Some(d.to_string()) };
        } else if let Some(rest) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            close(&mut issues, &mut detail, &mut in_chapter);
            if issues.is_empty() || skipping {
                continue;
            }
            issues.last_mut().unwrap().also.push(rest.trim().to_string());
        } else if line.is_empty() || line.starts_with("<!--") {
            continue;
        } else if in_chapter {
            detail.push(line.to_string());
        }
    }
    close(&mut issues, &mut detail, &mut in_chapter);
    let n = issues.len();
    for (i, issue) in issues.iter_mut().enumerate() {
        issue.number = n - i;
    }
    issues
}

/// "2026-11-17" as "17 Nov 2026".
fn day(iso: &str) -> String {
    let p: Vec<&str> = iso.split('-').collect();
    let months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    match (p.first(), p.get(1).and_then(|m| m.parse::<usize>().ok()), p.get(2).and_then(|d| d.parse::<u32>().ok())) {
        (Some(y), Some(m), Some(d)) if (1..=12).contains(&m) && p.len() == 3 => format!("{d} {} {y}", months[m - 1]),
        _ => iso.to_string(),
    }
}

// MARK: - What's new (`VersionNotes`)

fn version_notes(issues: &[Issue], installed: &str, start: Option<&str>, w: f32, s: f32) -> Div {
    let Some(newest) = issues.first() else {
        return column().child(t("No notes for this version yet.", caption(), hue::I10));
    };
    let shown = start.and_then(|v| issues.iter().find(|i| same(&i.version, v))).unwrap_or(newest);
    let others: Vec<&Issue> = issues.iter().filter(|i| i.version != shown.version).collect();
    let cover_w = 118.0;
    let notes_w = (w - cover_w - 28.0).max(140.0);
    let mut c = column().w(z(w)).gap(z(12.0))
        .child(row().gap(z(28.0)).items_start()
            .child(div().flex_none().pt(z(14.0)).child(issue_cover(shown, cover_w, same(&shown.version, installed), -3.0, s)))
            .child(issue_notes(shown, notes_w)));
    if !others.is_empty() {
        c = c.child(div().flex_none().pt(z(6.0)).child(hairline(901, w))).child(other_versions(&others, installed, s));
    }
    c
}

/// `IssueNotes`: the version's name in brush and its day, each headline change with its line,
/// then the small ones ticked off in pink.
fn issue_notes(issue: &Issue, w: f32) -> Div {
    let brush_box = line_box(26.0, BRUSH_LINE);
    let brush_base = (brush_box - 26.0 * BRUSH_LINE) / 2.0 + 26.0 * BRUSH_ASCENT;
    let cap_box = line_box(11.0, MONO_LINE);
    let cap_base = (cap_box - 11.0 * MONO_LINE) / 2.0 + 11.0;
    let mut head = row().gap(z(10.0)).items_start().child(t(issue.title.clone(), brush(26.0), hue::I12));
    if let Some(d) = &issue.date {
        head = head.child(t(day(d), caption(), hue::I10).mt(z(brush_base - cap_base)));
    }
    let mut c = column().w(z(w)).gap(z(12.0))
        .child(head.id(gpui::SharedString::from(format!("settings-issue-{}", issue.version))).role(Role::Heading).aria_label(issue.title.clone()));
    for (title, detail) in &issue.chapters {
        let mut ch = column().gap(z(3.0)).child(para_out(title, body(), hue::I12, w));
        if !detail.is_empty() {
            ch = ch.child(para_floor(detail, caption(), hue::I10, w));
        }
        c = c.child(ch);
    }
    for line in &issue.also {
        c = c.child(row().gap(z(8.0)).items_start()
            .child(sized(12.0, 9.0).mt(z(cap_base - 9.0)).child(drawn(12.0, 9.0, pen::hand_tick(12.0, 9.0), Some(1.8), col(ink::PINK_TEXT))))
            .child(para_floor(line, caption(), hue::I11, w - 20.0)));
    }
    c
}

/// `OtherVersions`: small covers in rows of eight, each with its number under it.
fn other_versions(issues: &[&Issue], installed: &str, s: f32) -> Div {
    let micro = martian(9.5, 450);
    let label = column().pt(z(4.0))
        .child(t("OTHER", micro.tracked(1.0), hue::I10))
        .child(t("VERSIONS", micro.tracked(1.0), hue::I10));
    let mut rows = column().gap(z(14.0));
    for chunk in issues.chunks(8) {
        let mut r = row().gap(z(14.0)).items_start();
        for issue in chunk {
            let yours = same(&issue.version, installed);
            r = r.child(cover_button(issue, yours, micro, s));
        }
        rows = rows.child(r);
    }
    row().gap(z(18.0)).items_start().child(label).child(rows)
}

/// `CoverButton`: a small cover to pick; it lifts a little under the pointer, like taking it off
/// the pile (3 points up and turned 3°, on `DS.easeOut`); a click shows what changed in it.
fn cover_button(issue: &Issue, yours: bool, micro: Ts, s: f32) -> gpui::AnyElement {
    let l = crate::interact::get();
    let id = format!("cover-{}", issue.version);
    let hover = l.as_ref().map_or(0.0, |l| l.hover(&id));
    // The turn is printed whole, so it comes in at once, halfway through the lift.
    let degrees = if hover > 0.5 { -3.0 } else { 0.0 };
    let el = column().gap(z(6.0))
        .child(div().flex_none().relative().top(z(-3.0 * hover)).child(issue_cover(issue, 44.0, yours, degrees, s)))
        .child(t(issue.version.clone(), micro, hue::I11))
        .id(gpui::SharedString::from(format!("settings-version-{}", issue.version))).role(Role::Button)
        .aria_label(format!("Version {}, {}{}", issue.version, issue.title, if yours { ", the one you have" } else { "" }));
    match l {
        Some(l) if l.view.is_some() => {
            let v = issue.version.clone();
            el.cursor_pointer().on_hover(l.hover_handler(&id, None)).on_click(move |_, window, _| {
                crate::live_settings::MOMENT.with(|m| m.borrow_mut().picked_version = Some(v.clone()));
                window.refresh();
            }).into_any_element()
        }
        _ => el.into_any_element(),
    }
}

/// `IssueCover`: a zine cover printed in one riso ink: the masthead, the issue number, the
/// version big and the title in brush, under a pen edge, with a deeper spine down its left;
/// turned `degrees`, printed whole.
fn issue_cover(issue: &Issue, width: f32, yours: bool, degrees: f32, scale: f32) -> Div {
    let h = width * 330.0 / 244.0;
    // Room round it for the turn and the tape across its top.
    let pad = if yours { 26.0 } else { (width.max(h) * 0.06).ceil() + 2.0 };
    let issue = issue.clone();
    turned(format!("settings-cover-{}-{}-{width}-{yours}-{degrees}", issue.number, issue.title), width, h, pad, degrees, scale, move |sh| {
        cover_into(sh, &issue, width, yours, scale);
    })
}

const COVER_INKS: [Rgb8; 4] = [(236, 110, 176), (120, 162, 220), (196, 157, 122), (226, 200, 185)];

/// A rectangle as a path.
fn rect(x: f32, y: f32, w: f32, h: f32) -> tiny_skia::Path {
    PathBuilder::from_rect(Rect::from_xywh(x, y, w, h).unwrap())
}

/// The cover drawn into `sh`, its top left at the sheet's origin.
fn cover_into(sh: &mut Sheet, issue: &Issue, width: f32, yours: bool, scale: f32) {
    let ink_c = COVER_INKS[(issue.number + 399) % 4];
    let s = width / 98.0;
    let h = width * 330.0 / 244.0;
    let n = issue.number as i64;
    let inner = width - 18.0 * s;
    let id = Transform::identity();

    // The paper, printed in its ink.
    let plate = Plate { w: width, h, scale };
    let mut m = plate.mask();
    m.fill_path(&rect(0.0, 0.0, width, h), FillRule::Winding, false, plate.transform());
    sh.picture(&riso::print(&plate, ink_c, n * 13, &m, 1.0), width, h, 0.0, 0.0);

    // The masthead: "IRIS" tracked wide, the number at the right (Martian 600, printed).
    let ms = 9.0 * s;
    let mline = ms * MONO_LINE;
    let (mx, my) = (9.0 * s, 9.0 * s);
    let base = my + mono_base(ms, mline);
    if let Some(p) = martian_path("IRIS", ms, 600.0, 87.5, 1.6 * s, mx, base) {
        sh.fill_at(&p, id, hue::I12, 1.0);
    }
    let no = format!("No.{:02}", issue.number);
    let no_w = martian_w(&no, ms, 600.0, 87.5, 0.0);
    if let Some(p) = martian_path(&no, ms, 600.0, 87.5, 0.0, mx + inner - no_w, base) {
        sh.fill_at(&p, id, hue::I12, 1.0);
    }
    // The pen line under it.
    let rule_y = my + mline + 2.0 * s;
    let line_c = riso_over(hue::I12, 0.7, ink_c);
    sh.stroke_at(&pen::hand_line(n * 5 + 1, 0.5, 0.0, 1.5, inner).skia().unwrap(), Transform::from_translate(mx, rule_y), 1.2 * s, line_c);

    // From the foot up: the title in brush, then the version big (as big as fits,
    // `minimumScaleFactor(0.6)`), in Martian at width 75.
    let size = 30.0 * s;
    let natural = issue.version.chars().count() as f32 * (mono_adv(size, 400.0, 75.0) - 0.8 * s);
    let fit = (inner / natural).clamp(0.6, 1.0);
    let vsize = size * fit;
    let tsize = 17.0 * s;
    let tnatural = tsize * BRUSH_LINE;
    // `lineSpacing(-4 × s)`: the lines on whole points, the first at its own height.
    let pitch = tnatural;
    // SwiftUI breaks these lines a little short of the frame.
    let title_lines = brush_lines(&issue.title, tsize, inner - 4.4 * s, 2);
    let title_h = tnatural + pitch * (title_lines.len() as f32 - 1.0);
    let title_y = h - 9.0 * s - title_h;
    let vbox = line_box(vsize, MONO_LINE);
    let vy = title_y - vbox;
    if let Some(p) = martian_path(&issue.version, vsize, 400.0, 75.0, -0.8 * s * fit, mx, vy + mono_base(vsize, vsize * MONO_LINE)) {
        sh.fill_at(&p, id, hue::I12, 1.0);
    }
    for (i, l) in title_lines.iter().enumerate() {
        let top = title_y + (tnatural - pitch) / 2.0 + i as f32 * pitch;
        let b = top + (pitch - tsize * BRUSH_LINE) / 2.0 + tsize * BRUSH_ASCENT;
        if let Some(p) = raster::text_path(CAVEAT, tsize, l, mx, b, 0.0) {
            sh.fill_at(&p, id, hue::I12, 1.0);
        }
    }

    // The pen edge, the deeper spine, and the fold line down it.
    sh.stroke_at(&pen::hand_rect(n * 7 + 2, 0.5 * s, 2.5, false, 0.0, 0.0, width, h).skia().unwrap(), id, 1.4 * s, hue::I12);
    let spine = Plate { w: 9.0 * s, h, scale };
    let mut sm = spine.mask();
    sm.fill_path(&rect(0.0, 0.0, 9.0 * s, h), FillRule::Winding, false, spine.transform());
    sh.picture(&riso::print(&spine, ink::INK, n * 3, &sm, 0.16), 9.0 * s, h, 0.0, 0.0);
    sh.stroke_at(&pen::hand_line_vertical(n * 11, 0.4 * s, 0.5, 0.0, h).skia().unwrap(), Transform::from_translate(9.0 * s, 0.0), 1.0 * s, riso_over(hue::I12, 0.55, ink_c));

    // The one you have wears a strip of tape across the top: the big cover's off to the right
    // and higher, a small one's centred.
    if yours {
        let big = width > 60.0;
        let tsz = if big { 9.0 * s } else { 8.0 };
        let pad_x = tsz * 0.62 + 4.0;
        let pad_y = tsz * 0.26;
        let (tw, th) = (mono_w("yours", tsz, 0.0) + 2.0 * pad_x, tsz * MONO_LINE + 2.0 * pad_y);
        let (dx, dy) = if big { (12.0 * s, -15.0 * s) } else { (0.0, -9.0) };
        let at_ = Transform::from_translate((width - tw) / 2.0 + dx, dy)
            .pre_concat(Transform::from_rotate_at(-7.0, tw / 2.0, th / 2.0))
            .pre_concat(Transform::from_rotate_at(-1.5, tw / 2.0, th / 2.0));
        sh.fill_at(&pen::tape(tw, th).skia().unwrap(), at_, riso::multiply(hue::TAPE, ink::PAPER), 1.0);
        let ts = martian(tsz, 430);
        if let Some(p) = raster::text_path(ts.bytes, tsz, "yours", pad_x, pad_y + mono_base(tsz, tsz * MONO_LINE), 0.0) {
            sh.fill_at(&p, at_, hue::I12, 1.0);
        }
    }
}

/// `c` at `alpha` over `under`, as bytes.
fn riso_over(c: Rgb8, alpha: f32, under: Rgb8) -> Rgb8 {
    let m = |a: u8, b: u8| (a as f32 * alpha + b as f32 * (1.0 - alpha)).round() as u8;
    (m(c.0, under.0), m(c.1, under.1), m(c.2, under.2))
}

/// Brush words broken into at most `max` lines as SwiftUI breaks them: a word goes down when
/// its ink would pass `w`.
fn brush_lines(s: &str, size: f32, w: f32, max: usize) -> Vec<String> {
    let mut ls: Vec<String> = Vec::new();
    for word in s.split(' ') {
        let full = ls.len() >= max;
        match ls.last_mut() {
            Some(last) if brush_w(&format!("{last} {word}"), size) <= w || full => {
                last.push(' ');
                last.push_str(word);
            }
            _ => ls.push(word.to_string()),
        }
    }
    // Apple's line breaking pushes a word down rather than leave one alone on the last line,
    // when the line it leaves still holds most of the width.
    let n = ls.len();
    if n >= 2 && !ls[n - 1].contains(' ') && ls[n - 2].contains(' ') {
        let (keep, moved) = ls[n - 2].rsplit_once(' ').map(|(a, b)| (a.to_string(), b.to_string())).unwrap();
        let last = format!("{moved} {}", ls[n - 1]);
        if brush_w(&keep, size) >= w * 0.5 && brush_w(&last, size) <= w {
            ls[n - 2] = keep;
            ls[n - 1] = last;
        }
    }
    ls
}

// MARK: - Your copy (`UpdateStatus`)

/// Where the update check stands, as the Swift snapshots preview it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Check {
    Idle,
    /// Looking on GitHub: the button waits, the words say so.
    Looking,
    /// Installing a checkout update (`Phase::Updating`): raining update garden band + progress track.
    Updating,
    UpToDate,
    New,
    Release,
    Required,
    Recalled,
    Failed,
    Cant,
}

impl Check {
    fn from_env() -> Check {
        match std::env::var("IRIS_UPDATE_CHECK").as_deref() {
            Ok("looking") => Check::Looking,
            Ok("updating") => Check::Updating,
            Ok("up-to-date") => Check::UpToDate,
            Ok("new") => Check::New,
            Ok("release") => Check::Release,
            Ok("required") => Check::Required,
            Ok("recalled") => Check::Recalled,
            Ok("failed") => Check::Failed,
            Ok("cant") => Check::Cant,
            _ => Check::Idle,
        }
    }

    /// (title, lead, warning): `UpdateCheck.Words`.
    pub(crate) fn words(self) -> (String, String, bool) {
        if let (Some(st), Check::UpToDate | Check::New | Check::Release | Check::Required | Check::Recalled | Check::Failed | Check::Cant) = (facts(), self) {
            return crate::updater::words(&st);
        }
        match self {
            Check::Idle => (crate::updater::this_iris(), crate::words::w("The version on this Mac.").to_string(), false),
            Check::Looking => ("Looking…".into(), "Looking for a new Iris…".into(), false),
            Check::Updating => ("Updating".into(), "Iris quits and reopens when the new version is ready. About a minute.".into(), false),
            Check::UpToDate => ("Up to date".into(), "You have the latest Iris.".into(), false),
            Check::New => ("2 new changes".into(), "Ready to install.".into(), false),
            Check::Release => ("A new Iris is out".into(), "Download it, then replace Iris in Applications. Your settings stay.".into(), false),
            Check::Required => ("Update Iris".into(), "This version can paste the wrong text in some chat apps. Updating takes about a minute.".into(), true),
            Check::Recalled => ("Update needed".into(), "This copy of Iris has a known issue. A fix is on the way.".into(), true),
            Check::Failed => ("Couldn't check".into(), "Couldn't reach GitHub. Check your connection and try again.".into(), true),
            Check::Cant => ("Can't update".into(), "This copy of Iris wasn't installed from its project folder, so it can't update itself.".into(), true),
        }
    }
}

/// Ink tone for the right-hand big figure on the Updates poster.
#[derive(Clone, Copy, PartialEq, Debug)]
enum FigTone {
    Ink,
    Pink,
    Red,
}

impl FigTone {
    fn rgb(self) -> Rgb8 {
        match self {
            FigTone::Ink => hue::I12,
            FigTone::Pink => ink::PINK_TEXT,
            FigTone::Red => hue::RED_TEXT,
        }
    }
}

/// Pure content & visual spec for the inverted Updates poster across every `Check` state.
#[derive(Clone, Debug, PartialEq)]
struct PosterSpec {
    /// Three staggered uppercase lines: (line 1, line 2 before star, line 3 inverted key word).
    lines: (String, String, String),
    /// Right-hand big figure (e.g. "0.10.0", "2", "?", "!").
    figure: String,
    /// Stacked uppercase micro-label lines beside the figure.
    unit: Vec<String>,
    /// Ink tone for `figure`.
    fig_tone: FigTone,
    /// Foot caption on the left beside the action button.
    foot: String,
    /// Error / urgent warning styling (red stair, red star, red printed inverted strip, red foot).
    warning: bool,
    /// The foot says what went wrong, in red, though the answer above it isn't a warning.
    foot_red: bool,
    /// Full accessible announcement for VoiceOver and `/verify`.
    spoken: String,
}

impl PosterSpec {
    fn of(
        check: Check,
        last_shown: Check,
        installed_ver: &str,
        facts: Option<&crate::updater::Status>,
        last_checked: Option<u64>,
        can_self_install: bool,
    ) -> Self {
        let effective = if check == Check::Looking {
            if matches!(last_shown, Check::Looking | Check::Updating) { Check::Idle } else { last_shown }
        } else {
            check
        };
        let (_, lead, _) = effective.words();
        let mac_word = if crate::keys::is_mac() { "MAC" } else { "PC" };
        let (count, tag) = match facts {
            Some(crate::updater::Status::Behind(n, _)) => (*n, "0.10.0".to_string()),
            Some(crate::updater::Status::NewRelease(t, _, _)) => (2, t.trim_start_matches('v').to_string()),
            Some(crate::updater::Status::RequiredRelease(t, _, _, _)) => (2, t.trim_start_matches('v').to_string()),
            _ => (2, if effective == Check::Required { "0.11.0" } else { "0.11.0" }.to_string()),
        };

        let mut spec = match effective {
            Check::Idle | Check::Looking | Check::Updating => {
                let foot = last_checked.map_or_else(|| crate::words::w("The version on this Mac.").to_string(), last_checked_words);
                PosterSpec {
                    lines: ("IRIS".into(), "ON THIS".into(), mac_word.into()),
                    figure: installed_ver.into(),
                    unit: vec!["YOUR".into(), "COPY".into()],
                    fig_tone: FigTone::Ink,
                    spoken: format!("Iris {installed_ver}. {foot}"),
                    foot,
                    warning: false,
                    foot_red: false,
                }
            }
            Check::UpToDate => PosterSpec {
                lines: ("YOUR IRIS".into(), "IS THE".into(), "LATEST".into()),
                figure: installed_ver.into(),
                unit: vec!["YOURS".into(), "& LATEST".into()],
                fig_tone: FigTone::Ink,
                foot: last_checked_words(last_checked.unwrap_or(0)),
                warning: false,
                foot_red: false,
                spoken: format!("Your Iris is the latest. Up to date, version {installed_ver}. {}", last_checked_words(last_checked.unwrap_or(0))),
            },
            Check::New => {
                let noun = if count == 1 { "CHANGE" } else { "CHANGES" };
                let noun_l = if count == 1 { "change" } else { "changes" };
                let foot = "Iris installs it, then quits and reopens. About a minute.".to_string();
                PosterSpec {
                    lines: ("A NEW".into(), "IRIS IS".into(), "OUT".into()),
                    figure: count.to_string(),
                    unit: vec![noun.into(), "SINCE YOURS,".into(), installed_ver.to_uppercase()],
                    fig_tone: FigTone::Pink,
                    spoken: format!("A new Iris is out. {count} new {noun_l}. Ready to install."),
                    foot,
                    warning: false,
                    foot_red: false,
                }
            }
            Check::Release => {
                let foot = if can_self_install {
                    "Update & reopen to get it. Your settings stay.".to_string()
                } else {
                    crate::words::ws(lead)
                };
                PosterSpec {
                    lines: ("A NEW".into(), "IRIS IS".into(), "OUT".into()),
                    figure: tag.clone(),
                    unit: vec!["LATEST".into(), format!("YOURS {}", installed_ver.to_uppercase())],
                    fig_tone: FigTone::Pink,
                    spoken: format!("A new Iris is out, version {tag}. {foot}"),
                    foot,
                    warning: false,
                    foot_red: false,
                }
            }
            Check::Required => PosterSpec {
                lines: ("UPDATE".into(), "IRIS".into(), "NEEDED".into()),
                figure: tag.clone(),
                unit: vec!["LATEST".into(), format!("YOURS {}", installed_ver.to_uppercase())],
                fig_tone: FigTone::Red,
                spoken: format!("Update Iris needed, version {tag}. {lead}"),
                foot: lead,
                warning: true,
                foot_red: false,
            },
            Check::Recalled => PosterSpec {
                lines: ("UPDATE".into(), "IRIS".into(), "NEEDED".into()),
                figure: "!".into(),
                unit: vec!["FIX ON".into(), "THE WAY".into()],
                fig_tone: FigTone::Red,
                spoken: format!("Update needed. {lead}"),
                foot: lead,
                warning: true,
                foot_red: false,
            },
            Check::Failed => {
                let clean_lead = lead
                    .strip_prefix("Couldn't reach GitHub. ")
                    .or_else(|| lead.strip_prefix("Couldn’t reach GitHub. "))
                    .unwrap_or(&lead)
                    .to_string();
                PosterSpec {
                    lines: ("COULDN'T".into(), "REACH".into(), "GITHUB".into()),
                    figure: "?".into(),
                    unit: vec!["LATEST".into(), "UNKNOWN".into()],
                    fig_tone: FigTone::Red,
                    spoken: format!("Couldn't reach GitHub. {clean_lead}"),
                    foot: clean_lead,
                    warning: true,
                    foot_red: false,
                }
            }
            Check::Cant => PosterSpec {
                lines: ("CAN'T".into(), "UPDATE".into(), "ITSELF".into()),
                figure: installed_ver.into(),
                unit: vec!["ON THIS".into(), mac_word.into()],
                fig_tone: FigTone::Ink,
                spoken: format!("Can't update. {lead}"),
                foot: lead,
                warning: true,
                foot_red: false,
            },
        };

        if check == Check::Looking {
            spec.foot = "Looking on GitHub…".into();
            spec.spoken = "Looking on GitHub for a new Iris.".into();
            spec.warning = false;
        }
        spec
    }
}

/// When GitHub last answered, `ago` seconds back.
fn last_checked_words(ago: u64) -> String {
    let (n, unit) = match ago {
        0..60 => return "Checked just now.".into(),
        60..3600 => (ago / 60, "minute"),
        3600..86400 => (ago / 3600, "hour"),
        _ => (ago / 86400, "day"),
    };
    format!("Last checked {n} {unit}{} ago.", if n == 1 { "" } else { "s" })
}

/// How big the small words beside a figure `fig` points tall are.
fn unit_size(fig: f32) -> f32 {
    11.0 * (fig / 62.0).clamp(0.9, 1.0)
}

/// Responsive layout metrics for the inverted poster inside a column `w` points wide.
#[derive(Clone, Copy, Debug)]
struct PosterLayout {
    stair_size: f32,
    fig_size: f32,
    step_indent: f32,
    stacked: bool,
}

/// Computes poster type sizes and whether the figure stacks below the stair on narrow windows
/// (such as Settings at its 680 pt minimum width) so text never clips or collides.
fn poster_layout(spec: &PosterSpec, w: f32) -> PosterLayout {
    let base_stair = 44.0f32;
    let base_fig = 62.0f32;
    let measure = |sz: f32, fsz: f32| -> (f32, f32) {
        let tr = -0.005 * sz;
        let indent = sz;
        let pad_x = (sz * 0.25).round().max(8.0);
        let sm = crate::star::headline_metrics(sz * 0.88);
        let l1 = martian_w(&spec.lines.0, sz, 600.0, 75.0, tr);
        let l2 = indent + martian_w(&spec.lines.1, sz, 600.0, 75.0, tr) + (sz * 0.24).round() + sm.width;
        let l3 = indent * 2.0 + martian_w(&spec.lines.2, sz, 600.0, 75.0, tr) + pad_x;
        let stair_w = l1.max(l2).max(l3);

        let num_w = martian_w(&spec.figure, fsz, 500.0, 75.0, -0.01 * fsz);
        let unit_sz = unit_size(fsz);
        let unit_w = spec
            .unit
            .iter()
            .map(|u| martian_w(u, unit_sz, 450.0, 100.0, 0.4))
            .fold(0.0f32, f32::max);
        let fig_w = num_w + 8.0 + unit_w;
        (stair_w, fig_w)
    };

    let (sw0, fw0) = measure(base_stair, base_fig);
    let gap = 22.0f32;
    let total0 = sw0 + gap + fw0;
    if total0 <= w {
        return PosterLayout { stair_size: base_stair, fig_size: base_fig, step_indent: base_stair, stacked: false };
    }
    let ratio = ((w - gap) / (sw0 + fw0)).clamp(0.55, 1.0);
    if ratio >= 0.72 {
        let sz = (base_stair * ratio).floor();
        let fsz = (base_fig * ratio).floor();
        return PosterLayout { stair_size: sz, fig_size: fsz, step_indent: sz, stacked: false };
    }
    // Very narrow pane: fit the stair generously and place the figure cleanly underneath.
    let stair_ratio = ((w - 4.0) / sw0).clamp(0.62, 0.90);
    let sz = (base_stair * stair_ratio).floor();
    let fig_ratio = ((w - 4.0) / fw0).clamp(0.68, 0.85);
    let fsz = (base_fig * fig_ratio).floor();
    PosterLayout { stair_size: sz, fig_size: fsz, step_indent: (sz * 0.90).round(), stacked: true }
}

/// Condensed bold Martian Mono word knocked out in warm paper (`ink::PAPER`) on a riso-printed
/// dark ink strip (`ink::INK`, or `ink::RED` on warning states), matching #9 Inverted.
/// Returns `(element, total_box_width, pad_x)` so callers can overhang `pad_x` left of the
/// stair diagonal while the first glyph stays dead on the `2 * step_indent` line.
fn inverted_word(word: &str, size: f32, strip_ink: Rgb8, scale: f32) -> (Div, f32, f32) {
    let tracking = -0.005 * size;
    let pad_x = (size * 0.25).round().max(8.0);
    let pad_y = (size * 0.14).round().max(4.0);
    let raw = martian_path(word, size, 600.0, 75.0, tracking, 0.0, 0.0);
    let (glyph_w, glyph_h, left, top) = match &raw {
        Some(p) => {
            let b = p.bounds();
            (b.width().max(1.0), b.height().max(1.0), b.left(), b.top())
        }
        None => (martian_w(word, size, 600.0, 75.0, tracking).max(1.0), (size * 0.73).round(), 0.0, -(size * 0.73).round()),
    };
    let box_w = (glyph_w + 2.0 * pad_x).ceil();
    let box_h = (glyph_h + 2.0 * pad_y).ceil();
    let dx = (box_w - glyph_w) / 2.0 - left;
    let dy = (box_h - glyph_h) / 2.0 - top;

    let plate = Plate { w: box_w, h: box_h, scale };
    let key = format!(
        "updates-inv2-{word}-{}-{:02x}{:02x}{:02x}",
        (size * 10.0).round() as i32,
        strip_ink.0,
        strip_ink.1,
        strip_ink.2
    );
    let img = riso::cached(key, &plate, || {
        // Printed riso strip — never a flat fill (DESIGN.md, "Printed, never flat").
        let rect = Rect::from_xywh(0.0, 0.0, box_w, box_h)
            .map(PathBuilder::from_rect)
            .expect("non-empty inverted strip rect");
        let clip = plate.fill(&rect);
        let mut rgba = riso::print(&plate, strip_ink, 913, &clip, 1.0);

        // Knock out the condensed uppercase letters in warm paper white (`ink::PAPER`),
        // optically centered from the measured glyph bounds so top/bottom & left/right margins match.
        if let Some(text_p) = raw.as_ref().and_then(|p| p.clone().transform(Transform::from_translate(dx, dy))) {
            let mut gmask = plate.mask();
            gmask.fill_path(&text_p, FillRule::Winding, true, plate.transform());
            let paper = ink::PAPER;
            for (px, &g) in rgba.chunks_exact_mut(4).zip(gmask.data()) {
                if g == 0 {
                    continue;
                }
                let a = g as f32 / 255.0;
                px[0] = (px[0] as f32 * (1.0 - a) + paper.0 as f32 * a).round() as u8;
                px[1] = (px[1] as f32 * (1.0 - a) + paper.1 as f32 * a).round() as u8;
                px[2] = (px[2] as f32 * (1.0 - a) + paper.2 as f32 * a).round() as u8;
                px[3] = 255;
            }
        }
        rgba
    });
    (sized(box_w, box_h).child(at(printed(box_w, box_h, &img), 0.0, 0.0)), box_w, pad_x)
}

/// One step of the staggered poster entrance (`idx` in 0..3): returns `(opacity, y_offset_pt)`.
fn step_entrance(elapsed: Option<f64>, idx: usize) -> (f32, f32) {
    let Some(t) = elapsed else {
        return (1.0, 0.0);
    };
    let delay = idx as f64 * 0.045;
    let u = ((t - delay) / 0.24).clamp(0.0, 1.0);
    let e = crate::page::ease_out(u) as f32;
    (e, (1.0 - e) * 6.0)
}

/// Renders the three-step condensed caps stair with the canonical brand star on line 2 and the
/// riso-printed inverted ink strip on line 3.
fn poster_stair(spec: &PosterSpec, layout: PosterLayout, elapsed: Option<f64>, dimmed: bool, scale: f32) -> Div {
    let sz = layout.stair_size;
    let tr = -0.005 * sz;
    let line_h = (sz * 0.98).round();
    let text_ink = if spec.warning { hue::RED_TEXT } else { hue::I12 };
    let star_ink = if spec.warning { hue::RED_TEXT } else { ink::PINK_TEXT };
    let strip_ink = if spec.warning { ink::RED } else { ink::INK };

    // Line 1: left-aligned condensed bold caps.
    let (l1_el, _) = martian_line(&spec.lines.0, sz, 600.0, 75.0, tr, line_h, text_ink, scale);
    let (op0, dy0) = step_entrance(elapsed, 0);
    let row0 = div().relative().top(z(dy0)).opacity(op0).child(l1_el);

    // Line 2: indented one step, with Iris's single canonical brand star optically centered on cap height.
    let (l2_el, _) = martian_line(&spec.lines.1, sz, 600.0, 75.0, tr, line_h, text_ink, scale);
    let (star_el, star_m) = crate::star::headline(sz * 0.88, star_ink, scale);
    let base = mono_base(sz, line_h);
    let cap_mid = base - sz * 0.365;
    let star_top = (cap_mid - star_m.side / 2.0).max(0.0);
    let (op1, dy1) = step_entrance(elapsed, 1);
    let row1 = row()
        .relative()
        .top(z(dy1))
        .opacity(op1)
        .pl(z(layout.step_indent))
        .gap(z((sz * 0.24).round()))
        .items_start()
        .child(l2_el)
        .child(div().pt(z(star_top)).child(star_el));

    // Line 3: indented two steps, with the riso-printed inverted strip overhanging `pad_x` to the left
    // so the knocked-out letters themselves align strictly with the `2 * step_indent` diagonal.
    let (inv_el, _, pad_x) = inverted_word(&spec.lines.2, sz, strip_ink, scale);
    let (op2, dy2) = step_entrance(elapsed, 2);
    let row2 = div()
        .relative()
        .top(z(dy2))
        .opacity(op2)
        .pt(z(3.0))
        .pl(z((layout.step_indent * 2.0 - pad_x).max(0.0)))
        .child(inv_el);

    let stair = column().child(row0).child(row1).child(row2);
    if dimmed { stair.opacity(0.30) } else { stair }
}

/// Renders the right-hand big condensed figure (`0.10.0`, `3`, `?`, `!`) beside its stacked
/// uppercase micro-label (`YOURS & LATEST`, etc.).
fn poster_figure(spec: &PosterSpec, layout: PosterLayout, dimmed: bool, scale: f32) -> Div {
    let fsz = layout.fig_size;
    let fig_h = (fsz * 0.88).round();
    let (num_el, _) = martian_line(&spec.figure, fsz, 500.0, 75.0, -0.01 * fsz, fig_h, spec.fig_tone.rgb(), scale);
    let unit_ts = martian(unit_size(fsz), 450).tracked(0.4);
    let mut unit_col = column().pt(z(4.0));
    for line in &spec.unit {
        unit_col = unit_col.child(t(line.clone(), unit_ts, hue::I11));
    }
    let fig = row().gap(z(8.0)).items_start().child(num_el).child(unit_col);
    if dimmed { fig.opacity(0.30) } else { fig }
}

const UPDATES_BAND: crate::slip::StatusBandSpec = crate::slip::StatusBandSpec {
    tag: "settings-updates",
    band_h: 112.0,
    font_size: 84.0,
    ghost_drop: 22.0,
    ghost_lower: -0.5,
    static_scroll: false,
};

/// Unified raining-lily sky band for both GitHub release installs (`install_active`) and checkout
/// builds (`Check::Updating`), matching the menu bar slip header's `Stage::Watering` update garden.
fn updating_band(
    title: &str,
    caption_text: &str,
    progress_frac: Option<f64>,
    cancel: Option<crate::interact::Act>,
    garden_t: f64,
    w: f32,
    s: f32,
) -> Div {
    let default_frac = if title.eq_ignore_ascii_case("Ready") { 1.0 } else { 0.0 };
    let frac = progress_frac.map(crate::slip::sanitize_progress).unwrap_or(default_frac);
    let action = cancel.map(|act| ("Cancel", "update-cancel", act));
    let band = div().pt(z(6.0)).child(crate::pages::model::state_band(
        &UPDATES_BAND,
        title,
        format!("{title}. {caption_text}"),
        crate::garden::Stage::Watering,
        frac,
        Some(frac),
        garden_t,
        action,
        "update-answer",
        Role::Label,
        w,
        s,
    ));
    let mut col = column()
        .w(z(w))
        .gap(z(8.0))
        .child(band);
    if let Some(cap) = crate::page::para_clamped("update-caption", caption_text, caption(), hue::I10, w, 4) {
        // The garden's stem foot extends ~16 pt past the sky band's bottom; give the caption clear
        // breathing room below it so long lines at 680 pt never touch the flower's base.
        col = col.child(div().pt(z(10.0)).child(cap));
    }
    if let Some(f) = progress_frac {
        // Clear of the rule under it, which would read as a second track.
        col = col.child(div().pb(z(12.0)).child(crate::slip::progress_track(f, w, s)));
    }
    col
}

fn your_copy(v: &Values, check: &Check, installed_ver: &str, w: f32, s: f32) -> Div {
    use crate::controls::{self as c, Button};
    let live = crate::interact::get().filter(|l| l.view.is_some());
    let install_active = v.install_phase.as_ref().filter(|p| p.is_user_visible_progress());

    let mut c_col = if let Some(ip) = install_active {
        let cancel = ip.is_cancellable().then(|| crate::interact::act(|_, cx| crate::update_install::cancel(cx)));
        let title = match ip {
            crate::update_install::InstallPhase::WaitingSafeToQuit { .. } => "Ready",
            _ => "Updating",
        };
        let caption_text = match ip {
            crate::update_install::InstallPhase::WaitingSafeToQuit { .. } => ip
                .progress_caption()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "The new Iris is ready to install.".into()),
            _ => ip
                .progress_caption()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "Downloading Iris…".into()),
        };
        updating_band(title, &caption_text, ip.progress_fraction(), cancel, v.garden_t, w, s)
    } else if *check == Check::Updating {
        let (title, lead, _) = Check::Updating.words();
        let frac = v.update_progress.unwrap_or_else(|| {
            PHASE.with(|p| match p.borrow().as_ref() {
                Some(crate::updater::Phase::Updating(since)) => crate::updater::progress(since.elapsed().as_secs_f64()),
                _ => 0.48,
            })
        });
        updating_band(&title, &lead, Some(frac), None, v.garden_t, w, s)
    } else {
        let current_facts = facts();
        let can_self_install = matches!(
            current_facts,
            Some(crate::updater::Status::NewRelease(_, _, Some(_)))
                | Some(crate::updater::Status::RequiredRelease(_, _, Some(_), _))
        );
        let last_shown = LAST_SHOWN.with(|c| c.get());
        let mut spec = PosterSpec::of(*check, last_shown, installed_ver, current_facts.as_ref(), v.last_checked, can_self_install);
        // An update that didn't install, on a copy that can have another go: what went wrong takes the
        // foot, beside the button that tries again, and getting it by hand is the line under them.
        let didnt_install = if matches!(check, Check::Release | Check::Required) && can_self_install {
            match &v.install_phase {
                Some(crate::update_install::InstallPhase::Failed { message, manual_url, .. }) => Some((message.clone(), manual_url.clone())),
                _ => v.last_install_error.clone().map(|e| (e, release_page())),
            }
        } else {
            None
        };
        // Why Iris needs an update stays, on a line of its own; "Update & reopen to get it" goes, since
        // that's what just failed.
        let mut why = None;
        if let Some((message, _)) = &didnt_install {
            let foot = std::mem::replace(&mut spec.foot, message.clone());
            spec.foot_red = true;
            if *check == Check::Required {
                spec.spoken = format!("{} {message}", spec.spoken);
                why = Some(foot);
            } else {
                spec.spoken = spec.spoken.replace(&foot, message);
            }
        }
        let layout = poster_layout(&spec, w);
        let dimmed = *check == Check::Looking;
        let elapsed = live.as_ref().and_then(|l| {
            if l.reduce_motion || v.light_mode || crate::driven::on() {
                return None;
            }
            PHASE.with(|p| match p.borrow().as_ref() {
                Some(crate::updater::Phase::Answered(_, since)) => {
                    let e = since.elapsed().as_secs_f64();
                    (e < POSTER_ANIM_SECS).then_some(e)
                }
                _ => None,
            })
        });

        let ask = crate::interact::act(|window, cx| {
            crate::updater::start(cx);
            window.refresh();
        });
        // The line under a failed update: the other way to get the new Iris, and its button.
        let mut other_way = None;
        // Where the new Iris goes, beside a Download this copy can't do better than.
        let mut where_to = None;
        let button: Option<(gpui::AnyElement, f32)> = match check {
            Check::Idle => Some(c::button(&Button::primary("Check for updates").id("update-check"), s, ask)),
            Check::Looking => {
                let reserve = if last_shown == Check::Idle { "Check for updates" } else { "Check again" };
                let btn = if last_shown == Check::Idle {
                    Button::primary("Looking…").loading(true).enabled(false).reserve(reserve).id("update-check")
                } else {
                    Button::secondary("Looking…").loading(true).enabled(false).reserve(reserve).id("update-check")
                };
                Some(c::button(&btn, s, ask))
            }
            Check::Updating => None,
            Check::New => Some(c::button(
                &Button::primary("Update & reopen").id("update-install"),
                s,
                crate::interact::act(|_, cx| crate::updater::install(cx)),
            )),
            Check::Release | Check::Required => match current_facts.clone() {
                Some(crate::updater::Status::NewRelease(tag, _, Some(zip)))
                | Some(crate::updater::Status::RequiredRelease(tag, _, Some(zip), _)) => {
                    let install = crate::interact::act(move |_, cx| crate::updater::install_release(tag.clone(), zip.clone(), cx));
                    let label = if v.update_staged { "Install & reopen" } else { "Update & reopen" };
                    match &didnt_install {
                        None => Some(c::button(&Button::primary(label).id("update-install"), s, install)),
                        Some((message, url)) => {
                            let url = url.clone();
                            let download = crate::interact::act(move |_, _| c::open_url(&url));
                            let (first, words, second) = after_a_failure(message);
                            let (first_act, second_act) = if first == "Try again" { (install, download) } else { (download, install) };
                            let id = |label| if label == "Try again" { "update-install" } else { "update-manual-download" };
                            other_way = Some((words, c::button(&Button::secondary(second).compact().id(id(second)), s, second_act)));
                            Some(c::button(&Button::primary(first).id(id(first)), s, first_act))
                        }
                    }
                }
                _ if crate::move_in::loose() => Some(c::button(
                    &Button::primary("Move to Applications").id("update-move"),
                    s,
                    crate::interact::act(|_, cx| {
                        crate::move_in::ask_again();
                        crate::live_setup::show(cx);
                    }),
                )),
                other => {
                    let page = match other {
                        Some(crate::updater::Status::NewRelease(_, page, None))
                        | Some(crate::updater::Status::RequiredRelease(_, page, None, _)) => page,
                        _ => crate::updater::RELEASES.to_string(),
                    };
                    where_to = crate::update_gate::by_hand(crate::update_install::is_app_translocated(), crate::update_install::can_self_update(), true);
                    Some(c::button(
                        &Button::primary("Download").id("update-download"),
                        s,
                        crate::interact::act(move |_, _| c::open_url(&page)),
                    ))
                }
            },
            Check::UpToDate | Check::Recalled => Some(c::button(&Button::secondary("Check again").id("update-again"), s, ask)),
            Check::Failed => Some(c::button(&Button::secondary("Try again").id("update-retry"), s, ask)),
            Check::Cant => None,
        };

        let stair_el = poster_stair(&spec, layout, elapsed, dimmed, s);
        let fig_el = poster_figure(&spec, layout, dimmed, s);
        let top = if layout.stacked {
            column().w(z(w)).gap(z(12.0)).child(stair_el).child(fig_el)
        } else {
            row().w(z(w)).justify_between().items_end().gap(z(20.0)).child(stair_el).child(fig_el)
        };
        let top = top.id("update-answer").role(Role::Label).aria_label(spec.spoken.clone());

        let foot_ink = if spec.warning || spec.foot_red { hue::RED_TEXT } else { hue::I10 };
        let foot = match button {
            Some((btn_el, btn_w)) => {
                let avail = w - btn_w - 16.0;
                if avail >= 140.0 {
                    row()
                        .w(z(w))
                        .pt(z(16.0))
                        .justify_between()
                        .items_center()
                        .gap(z(16.0))
                        .child(para_floor(&spec.foot, caption(), foot_ink, avail))
                        .child(btn_el)
                } else {
                    column()
                        .w(z(w))
                        .pt(z(14.0))
                        .gap(z(10.0))
                        .child(para_floor(&spec.foot, caption(), foot_ink, w))
                        .child(div().flex_none().child(btn_el))
                }
            }
            None => div().w(z(w)).pt(z(16.0)).child(para_floor(&spec.foot, caption(), foot_ink, w)),
        };

        let mut col = column()
            .w(z(w))
            .gap(z(12.0))
            .child(column().w(z(w)).pt(z(16.0)).pb(z(8.0)).child(top)
                .children(why.map(|why| div().w(z(w)).pt(z(16.0)).child(para_floor(&why, caption(), hue::RED_TEXT, w))))
                .child(foot)
                .children(where_to.map(|words| div().w(z(w)).pt(z(10.0)).child(para_floor(words, caption(), hue::I10, w)))));

        if *check == Check::New {
            col = col.child(
                column()
                    .w(z(w))
                    .gap(z(12.0))
                    .pt(z(2.0))
                    .child(hairline(311, w))
                    .child(update_changes_list(
                        &match current_facts {
                            Some(crate::updater::Status::Behind(_, subjects)) => subjects,
                            _ => vec!["The menu bar flower in pen".into(), "Names each fix in the margin".into()],
                        },
                        w,
                    )),
            );
        }

        if let Some((words, (btn_el, btn_w))) = other_way {
            col = col.child(
                row()
                    .w(z(w))
                    .gap(z(12.0))
                    .justify_between()
                    .items_center()
                    .child(para_floor(words, caption(), hue::I10, (w - btn_w - 12.0).max(120.0)))
                    .child(btn_el),
            );
            col = col.child(report_row(w, s));
        } else if !matches!(check, Check::Looking | Check::UpToDate) {
            if let Some(crate::update_install::InstallPhase::Failed { message, manual_url, .. }) = &v.install_phase {
                let url = manual_url.clone();
                let (dl, dl_w) = c::button(
                    &Button::secondary("Download").compact().id("update-manual-download"),
                    s,
                    crate::interact::act(move |_, _| c::open_url(&url)),
                );
                col = col.child(
                    row()
                        .w(z(w))
                        .gap(z(12.0))
                        .items_center()
                        .child(para_floor(message, caption(), hue::RED_TEXT, (w - dl_w - 12.0).max(120.0)))
                        .child(dl),
                );
                col = col.child(report_row(w, s));
            } else if let Some(err) = &v.last_install_error
                && !matches!(check, Check::Failed)
            {
                let primary_is_download = matches!(check, Check::Release | Check::Required) && !can_self_install;
                if primary_is_download {
                    col = col.child(para_floor(err, caption(), hue::RED_TEXT, w)).child(report_row(w, s));
                } else {
                    let url = release_page();
                    let (dl, dl_w) = c::button(
                        &Button::secondary("Download").compact().id("update-manual-download"),
                        s,
                        crate::interact::act(move |_, _| c::open_url(&url)),
                    );
                    col = col.child(
                        row()
                            .w(z(w))
                            .gap(z(12.0))
                            .items_center()
                            .child(para_floor(err, caption(), hue::RED_TEXT, (w - dl_w - 12.0).max(120.0)))
                            .child(dl),
                    )
                    .child(report_row(w, s));
                }
            }
        }
        col
    };

    let auto_toggle = c::toggle(
        v.auto_check_updates,
        "Check for updates automatically",
        s,
        crate::interact::act(|_, cx| {
            let mut next = true;
            crate::app::change(|st| {
                st.auto_check_updates = !st.auto_check_updates;
                next = st.auto_check_updates;
            });
            crate::update_watch::on_auto_check_toggled(next, cx);
        }),
    );
    c_col = c_col
        .child(hairline(319, w))
        .child(setting_row(
            "Check for updates automatically",
            Some("Iris looks on GitHub quietly and tells you when a new one is out, urgent fixes too. With this off, it looks only when you ask."),
            auto_toggle,
            50.0,
            w,
        ));
    c_col
}

/// Each change waiting in a local git checkout, ticked off in pink.
fn update_changes_list(lines_: &[String], w: f32) -> Div {
    let base = 12.5 + (line_box(12.5, MONO_LINE) - 12.5 * MONO_LINE) / 2.0;
    let mut list = column().gap(z(8.0));
    for line in lines_.iter().take(5) {
        let mut ls = push_out(line, w - 20.0, 12.5);
        ls.truncate(2);
        list = list.child(row().gap(z(8.0)).items_start()
            .child(sized(12.0, 9.0).mt(z(base - 9.0)).child(drawn(12.0, 9.0, pen::hand_tick(12.0, 9.0), Some(1.8), col(ink::PINK_TEXT))))
            .child(lines(&ls, body(), hue::I11, body().line)));
    }
    list
}

// MARK: - Red brush ring round "?" or "!" (the menu bar slip's Updates page)

/// The ring `d` points across, drawn `drawn` of the way round, `mark` in it at `q` opacity.
pub fn ring_drawn(sh: &mut Sheet, at_: Transform, d: f32, mark: &str, drawn: f64, q: f64, scale: f32) {
    let weight = (d * 0.062).max(2.2);
    let b = (d + 2.0 * weight) / 0.9;
    let turn = at_.pre_concat(Transform::from_rotate_at(-6.0, d / 2.0, d / 2.0));
    let plate = Plate { w: b, h: b, scale };
    let mut points = loop_line(19, b, b, weight);
    if drawn < 1.0 {
        points.truncate(((points.len() as f64 * drawn).round() as usize).max(0));
    }
    if points.len() >= 2
        && let Some(path) = ribbon(&points, weight, 0.8, 0.5, true).skia()
    {
        let mask = plate.fill(&path);
        let red = riso::print(&plate, ink::RED, 19 + 3, &mask, 1.0);
        let (pw, ph) = plate.px();
        sh.picture_at(&red, pw, ph, b, b, turn.pre_translate((d - b) / 2.0, (d - b) / 2.0), 1.0);
    }
    if q <= 0.0 {
        return;
    }
    let qs = d * 0.62;
    let (lead, qw) = brush_box(mark, qs);
    let lh = line_box(qs, BRUSH_LINE);
    if let Some(p) = raster::text_path(CAVEAT, qs, mark, (d - qw) / 2.0 + lead, (d - lh) / 2.0 + (lh - qs * BRUSH_LINE) / 2.0 + qs * BRUSH_ASCENT, 0.0) {
        sh.fill_at(&p, turn, hue::RED_TEXT, q as f32);
    }
}

#[cfg(test)]
mod tests {
    use super::{SHIPPED, parse};

    #[test]
    fn the_button_beside_a_failed_update_does_what_its_words_say() {
        for (message, first, second) in [
            ("Couldn't reach GitHub. Check your connection and try again.", "Try again", "Download"),
            ("Iris took too long to close, so the update didn't finish. Try again or download it yourself.", "Try again", "Download"),
            ("The download wasn't a whole Iris, so nothing changed.", "Try again", "Download"),
            (crate::update_install::TOO_SLOW, "Try again", "Download"),
            (crate::update_install::BLOCKED, "Download", "Try again"),
        ] {
            let (beside, words, other) = super::after_a_failure(message);
            assert_eq!((beside, other), (first, second), "{message}");
            assert!(!(message.contains("yourself") && words.contains("yourself")), "said twice: {message} {words}");
        }
    }

    #[test]
    fn parses_issues_chapters_also_and_deduplicates_versions() {
        let md = "\
# v0.3.0 · Fresh print
date: 2026-11-20

## Headline one
First line of detail.
Second line of detail.

- Small fix one.
* Small fix two.

# 0.3.0 · Duplicate ignored
## Should not appear
Ignored.

# 0.2.0 — Earlier
## Older headline
Older detail.
";
        let issues = parse(md);
        assert_eq!(issues.len(), 2);
        assert_eq!(issues[0].version, "0.3.0");
        assert_eq!(issues[0].title, "Fresh print");
        assert_eq!(issues[0].date.as_deref(), Some("2026-11-20"));
        assert_eq!(issues[0].number, 2);
        assert_eq!(issues[0].chapters, vec![("Headline one".into(), "First line of detail. Second line of detail.".into())]);
        assert_eq!(issues[0].also, vec!["Small fix one.".to_string(), "Small fix two.".to_string()]);
        assert_eq!(issues[1].version, "0.2.0");
        assert_eq!(issues[1].number, 1);
    }

    #[test]
    fn from_phase_maps_updating_to_updating_never_looking() {
        use super::{Check, from_phase};
        use crate::updater::{Phase, Status};
        use std::time::Instant;

        assert_eq!(from_phase(&Phase::Idle), Check::Idle);
        assert_eq!(from_phase(&Phase::Looking(Instant::now())), Check::Looking);
        assert_eq!(from_phase(&Phase::Updating(Instant::now())), Check::Updating);
        let (title, lead, warn) = Check::Updating.words();
        assert_eq!(title, "Updating");
        assert!(lead.contains("quits and reopens"), "unexpected lead: {lead}");
        assert!(!warn);

        assert_eq!(from_phase(&Phase::Answered(Status::UpToDate, Instant::now())), Check::UpToDate);
        assert_eq!(from_phase(&Phase::Answered(Status::Behind(2, vec!["one".into()]), Instant::now())), Check::New);
        assert_eq!(from_phase(&Phase::Answered(Status::Failed("offline".into()), Instant::now())), Check::Failed);
    }

    #[test]
    fn shipped_changelog_has_valid_issues_and_chapter_details() {
        let issues = parse(SHIPPED);
        assert!(!issues.is_empty(), "shipped Changelog.md must contain at least one issue");
        for issue in &issues {
            assert!(!issue.version.is_empty());
            assert!(!issue.title.is_empty(), "issue {} missing title", issue.version);
            for (heading, detail) in &issue.chapters {
                assert!(!heading.is_empty(), "issue {} has blank chapter heading", issue.version);
                assert!(!detail.is_empty(), "issue {} chapter '{heading}' missing detail line", issue.version);
            }
        }
    }

    #[test]
    fn last_checked_is_said_in_everyday_words() {
        use super::{Check, PosterSpec, last_checked_words as said};
        for (ago, words) in [
            (0, "Checked just now."),
            (59, "Checked just now."),
            (60, "Last checked 1 minute ago."),
            (59 * 60 + 59, "Last checked 59 minutes ago."),
            (3600, "Last checked 1 hour ago."),
            (23 * 3600 + 3599, "Last checked 23 hours ago."),
            (86400, "Last checked 1 day ago."),
            (40 * 86400, "Last checked 40 days ago."),
        ] {
            assert_eq!(said(ago), words);
        }
        let idle = |ago| PosterSpec::of(Check::Idle, Check::Idle, "0.10.0", None, ago, false).foot;
        assert_eq!(idle(Some(7200)), "Last checked 2 hours ago.");
        assert_eq!(idle(None), crate::words::w("The version on this Mac."), "it never has");
    }

    #[test]
    fn inverted_poster_spec_covers_every_state_and_verify_accessibility() {
        use super::{Check, FigTone, PosterSpec, poster_layout};
        use crate::updater::Status;

        let up = PosterSpec::of(Check::UpToDate, Check::Idle, "0.10.0", Some(&Status::UpToDate), Some(12 * 60 + 5), false);
        assert_eq!(up.lines, ("YOUR IRIS".into(), "IS THE".into(), "LATEST".into()));
        assert_eq!(up.figure, "0.10.0");
        assert_eq!(up.unit, vec!["YOURS", "& LATEST"]);
        assert_eq!(up.foot, "Last checked 12 minutes ago.");
        assert!(!up.warning);
        assert!(up.spoken.to_lowercase().contains("up to date"));

        let looking = PosterSpec::of(Check::Looking, Check::UpToDate, "0.10.0", None, None, false);
        assert_eq!(looking.lines, up.lines, "Looking keeps the last poster dimmed in place");
        assert_eq!(looking.foot, "Looking on GitHub…");

        let rel = PosterSpec::of(
            Check::Release,
            Check::Idle,
            "0.10.0",
            Some(&Status::NewRelease("v0.11.0".into(), "https://example.invalid".into(), Some("https://example.invalid/Iris.zip".into()))),
            None,
            true,
        );
        assert_eq!(rel.lines, ("A NEW".into(), "IRIS IS".into(), "OUT".into()));
        assert_eq!(rel.figure, "0.11.0");
        assert_eq!(rel.fig_tone, FigTone::Pink);
        assert!(!rel.warning);

        let fail = PosterSpec::of(Check::Failed, Check::Idle, "0.10.0", Some(&Status::Failed("offline".into())), None, false);
        assert_eq!(fail.lines, ("COULDN'T".into(), "REACH".into(), "GITHUB".into()));
        assert_eq!(fail.figure, "?");
        assert_eq!(fail.fig_tone, FigTone::Red);
        assert!(fail.warning);

        // Wide desktop column fits side-by-side; 680 pt minimum window stacks cleanly without clipping.
        let wide = poster_layout(&up, 612.0);
        assert!(!wide.stacked);
        assert_eq!(wide.stair_size, 44.0);
        let narrow = poster_layout(&up, 340.0);
        assert!(narrow.stacked);
        assert!(narrow.stair_size >= 27.0);
    }
}
