//! Settings › Model & memory (`ModelPage` in SettingsView.swift): the model's state as a ghost
//! word on a sky band with the garden standing on its edge, then the two models drawn like the
//! zine's brewers (the chosen one ringed in pink brush, the one that suits this Mac marked
//! "recommended"), then two rows on memory.
//!
//! The snapshot draws the model resting with Best quality chosen and both models on disk, as
//! the Swift `--snapshot` finds them on this Mac. `IRIS_MODEL_STATE=downloading` or
//! `delete-hover` draws the other two states the Swift snapshot draws.
//!
//! What Rune turns (the chips, the sticker, the "recommended" words) is printed whole, turned.
//! The big figure (Martian at width 75) and its unit (weight 500) are printed from the variable
//! font's outlines.

use gpui::{Div, InteractiveElement, IntoElement, ParentElement, Role, StatefulInteractiveElement, Styled, div};
use skrifa::outline::DrawSettings;
use skrifa::{FontRef, MetadataProvider, instance::{LocationRef, Size}};
use tiny_skia::{FillRule, Mask, PathBuilder, Transform};

use crate::garden::{self, Stage};
use crate::icons::{self, Draw, circle, ellipse, line, rounded};
use crate::letters::{self, LONDRINA};
use crate::parts::*;
use crate::pen::{self, Pen};
use crate::riso::{self, Img, Plate, Rgb8, Rng, hue, ink, over, str_seed};
use crate::settings::{Ctx, Values};
use crate::settings_kit::*;

const BAND_H: f32 = 112.0;
const GHOST_SIZE: f32 = 84.0;
const GHOST_DROP: f32 = 22.0;
const GARDEN_SCALE: f32 = 0.66;
const SKY: Rgb8 = (120, 162, 220);

/// The models (`ModelChoice` / `LlamaModel`): Iris's current three (Best quality, Fast, Tiny),
/// then earlier ones offered only while they're on disk.
struct Choice {
    id: &'static str,
    name: &'static str,
    /// Separate system-fit line shown on its own horizontal riso strip ("16 GB+ Macs · English & Hindi").
    best_for: &'static str,
    /// Short line on what the model does, kept separate from system requirements.
    line: &'static str,
    model_bytes: f64,
    download_bytes: f64,
    /// Shown to everyone; `false` appears under "Earlier models" only while on disk.
    current: bool,
}

const MAC_CHOICES: [Choice; 6] = [
    Choice { id: "best", name: "Best quality", best_for: "16 GB+ Macs", line: "Best in English and Hindi.", model_bytes: 4.58e9, download_bytes: 4.78e9, current: true },
    Choice { id: "fast", name: "Fast", best_for: "8 GB Macs", line: "Quick, light, and strong in English.", model_bytes: 1.08e9, download_bytes: 1.08e9, current: true },
    Choice { id: "tiny", name: "Tiny", best_for: "Lightest memory", line: "Smallest download and fastest replies.", model_bytes: 4.44e8, download_bytes: 4.44e8, current: true },
    Choice { id: "lighter", name: "Earlier lighter model", best_for: "Earlier 8 GB Mac model", line: "Replaced by Fast, which is smaller and quicker.", model_bytes: 3.77e9, download_bytes: 3.97e9, current: false },
    Choice { id: "e4b", name: "Earlier best quality", best_for: "Earlier 16 GB+ Mac model", line: "The model Iris used before.", model_bytes: 5.18e9, download_bytes: 5.38e9, current: false },
    Choice { id: "e2b", name: "Earlier faster model", best_for: "Earlier 8 GB Mac model", line: "The model Iris used before.", model_bytes: 4.36e9, download_bytes: 4.56e9, current: false },
];

const WIN_CHOICES: [Choice; 4] = [
    Choice { id: "best", name: "Best quality", best_for: "16 GB+ PCs", line: "Best in English and Hindi.", model_bytes: 4.58e9, download_bytes: 4.58e9, current: true },
    Choice { id: "fast", name: "Fast", best_for: "8 GB+ PCs", line: "Quick, light, and strong in English.", model_bytes: 1.25e9, download_bytes: 1.25e9, current: true },
    Choice { id: "tiny", name: "Tiny", best_for: "4 GB PCs", line: "Smallest download and fastest replies.", model_bytes: 5.05e8, download_bytes: 5.05e8, current: true },
    Choice { id: "lighter", name: "Earlier lighter model", best_for: "Earlier 8 GB PC model", line: "Replaced by Fast, which is smaller and quicker.", model_bytes: 2.81e9, download_bytes: 2.81e9, current: false },
];

fn choices() -> &'static [Choice] {
    if crate::keys::is_mac() { &MAC_CHOICES } else { &WIN_CHOICES }
}

impl Choice {
    fn of(id: &str) -> &'static Choice {
        let list = choices();
        list.iter().find(|c| c.id == id).unwrap_or(&list[0])
    }
    /// ("4.8", "GB") or ("444", "MB").
    fn figure_and_unit(&self) -> (String, &'static str) {
        if self.download_bytes < 1e9 {
            (format!("{:.0}", self.download_bytes / 1e6), "MB")
        } else {
            (format!("{:.1}", self.download_bytes / 1e9), "GB")
        }
    }
    fn size(&self) -> String {
        let (v, u) = self.figure_and_unit();
        format!("{v} {u}")
    }
    /// "2.7 of 4.8 GB" or "220 of 444 MB": how much is in, out of what the button promised.
    fn downloaded(&self, f: f64) -> String {
        if self.download_bytes < 1e9 {
            format!("{:.0} of {:.0} MB", self.model_bytes * f / 1e6, self.download_bytes / 1e6)
        } else {
            format!("{:.1} of {:.1} GB", self.model_bytes * f / 1e9, self.download_bytes / 1e9)
        }
    }
}

/// The model page live: the brain's state, the model chosen, which are on disk, and the
/// Delete the pointer is on.
#[derive(Clone, Debug)]
pub struct Live {
    pub engine: crate::brain::Engine,
    pub chosen: String,
    /// (id, size to download, on disk), as the brain lists them.
    pub models: Vec<(String, String, bool)>,
    pub recommended: String,
    pub crossing: Option<String>,
    /// Clock for the status band's garden (`1000.0` when held still).
    pub garden_t: f64,
}

#[derive(Clone, Debug, PartialEq)]
enum Engine {
    Resting,
    Downloading(f64),
    Loading,
    Ready,
    Failed(String),
}

/// What the page shows: the engine, the chosen model, the models offered and which are on
/// disk, which Delete the pointer is on, the one that suits this Mac.
struct Look {
    engine: Engine,
    chosen: String,
    offered: Vec<(&'static Choice, bool)>,
    crossing: Option<String>,
    previewing: Option<String>,
    recommended: String,
    garden_t: f64,
}

impl Look {
    /// Snapshot states for Settings › Model & memory: Iris's three current models (`Best quality`,
    /// `Fast`, `Tiny`). `IRIS_MODEL_STATE=downloading`, `delete-hover`, `use-hover`, `earlier` or
    /// `not-downloaded` draws the others.
    fn snapshot() -> Look {
        let list = choices();
        let three = |a: bool, b: bool, c: bool| vec![(&list[0], a), (&list[1], b), (&list[2], c)];
        let (engine, chosen, offered, crossing, previewing) = match std::env::var("IRIS_MODEL_STATE").as_deref() {
            Ok("downloading") => (Engine::Downloading(0.62), "fast", three(true, false, false), None, None),
            Ok("delete-hover") => (Engine::Ready, "best", three(true, true, false), Some("fast".to_string()), None),
            Ok("use-hover") => (Engine::Ready, "best", three(true, true, false), None, Some("fast".to_string())),
            // Someone who used Iris before the current models: an earlier model still on disk.
            Ok("earlier") => (Engine::Ready, "lighter", vec![(&list[0], false), (&list[1], false), (&list[2], false), (&list[3], true)], None, None),
            Ok("not-downloaded") => (Engine::Resting, "fast", three(true, false, false), None, None),
            _ => (Engine::Resting, "best", three(true, true, false), None, None),
        };
        let recommended = crate::model_compare::recommended(crate::model_compare::mac_memory_gb());
        Look { engine, chosen: chosen.into(), offered, crossing, previewing, recommended: recommended.into(), garden_t: 1000.0 }
    }

    fn live(l: &Live) -> Look {
        use crate::brain::Engine as E;
        // Iris's current three always; an earlier one only while it's on disk (`ModelChoice.offered`).
        let offered = choices().iter().filter_map(|c| {
            let on_disk = l.models.iter().any(|(id, _, d)| id == c.id && *d);
            (c.current || on_disk).then_some((c, on_disk))
        }).collect();
        let known = |id: &str| choices().iter().any(|c| c.id == id);
        let recommended = if known(&l.recommended) {
            l.recommended.clone()
        } else {
            crate::model_compare::recommended(crate::model_compare::mac_memory_gb()).into()
        };
        let chosen = if known(&l.chosen) { l.chosen.clone() } else { recommended.clone() };
        let engine = match &l.engine {
            E::Idle => Engine::Resting,
            E::Downloading(f) => Engine::Downloading(*f),
            E::Loading => Engine::Loading,
            // Only show Ready when the loaded model is the one chosen in Settings; otherwise
            // reflect the chosen model's own state so switching to an undownloaded model offers
            // Download right away instead of claiming Ready / Free model memory.
            E::Ready(loaded) if loaded == &chosen => Engine::Ready,
            E::Ready(_) => Engine::Resting,
            E::Failed(f) => Engine::Failed(f.sentence.clone()),
        };
        Look { engine, chosen, offered, crossing: l.crossing.clone(), previewing: None, recommended, garden_t: l.garden_t }
    }

    fn on_disk(&self, id: &str) -> bool {
        self.offered.iter().any(|(c, d)| c.id == id && *d)
    }
    fn needs_download(&self) -> bool {
        matches!(self.engine, Engine::Resting) && !self.on_disk(&self.chosen)
    }
    fn not_downloaded_note(&self) -> String {
        crate::words::ws(format!(
            "{} isn't on this Mac yet. Download it here before using your shortcut.",
            Choice::of(&self.chosen).name
        ))
    }
    fn title(&self) -> &'static str {
        match self.engine {
            Engine::Resting if !self.on_disk(&self.chosen) => "Not downloaded",
            Engine::Resting => "Resting",
            Engine::Downloading(_) => "Downloading",
            Engine::Loading => "Waking up",
            Engine::Ready => "Ready",
            Engine::Failed(_) => "Something's off",
        }
    }
    fn detail(&self) -> String {
        match &self.engine {
            Engine::Resting if !self.on_disk(&self.chosen) => self.not_downloaded_note(),
            Engine::Resting => "The model loads on your first check.".into(),
            Engine::Downloading(_) => "Getting the model. One time only.".into(),
            Engine::Loading => "Getting ready. A few seconds.".into(),
            Engine::Ready => crate::words::w("Runs on this Mac. Nothing leaves it.").into(),
            Engine::Failed(s) => s.clone(),
        }
    }
    /// The command that applies now, at the band's top left (none while it wakes up).
    fn action(&self) -> Option<String> {
        match self.engine {
            Engine::Resting | Engine::Failed(_) => Some(if self.on_disk(&self.chosen) { "Load model now".into() } else { format!("Download ({})", Choice::of(&self.chosen).size()) }),
            Engine::Downloading(_) => Some("Stop download".into()),
            Engine::Ready => Some("Free model memory".into()),
            Engine::Loading => None,
        }
    }
    fn stage(&self) -> Stage {
        match self.engine {
            Engine::Resting | Engine::Failed(_) => Stage::Bud,
            Engine::Downloading(_) => Stage::Watering,
            Engine::Loading => Stage::Warming,
            Engine::Ready => Stage::Ready,
        }
    }
    fn progress(&self) -> f64 {
        if let Engine::Downloading(f) = self.engine { f } else { 0.0 }
    }
}

/// The page's sections, `w` points wide.
pub fn content(v: &Values, w: f32, cx: &Ctx) -> Vec<Div> {
    let s = cx.scale;
    let look = v.model.as_ref().map(Look::live).unwrap_or_else(Look::snapshot);
    let mut out = vec![band(&look, w, s)];
    if let Engine::Downloading(f) = look.engine {
        out.push(column().w(z(w)).gap(z(6.0)).mt(z(-14.0))
            .child(progress_track(f, w, s))
            .child(t(Choice::of(&look.chosen).downloaded(f), caption(), hue::I10)));
    } else if let Engine::Failed(_) = look.engine {
        out.push(column().w(z(w)).mt(z(-14.0)).child(para_out(&look.detail(), caption(), hue::RED_TEXT, w)));
    } else if look.needs_download() {
        out.push(column().w(z(w)).mt(z(-14.0)).child(para_out(&look.not_downloaded_note(), caption(), hue::WARN_TEXT, w)));
    }
    let current: Vec<_> = look.offered.iter().filter(|(c, _)| c.current).collect();
    let earlier: Vec<_> = look.offered.iter().filter(|(c, _)| !c.current).collect();
    let mut models = column().w(z(w)).gap(z(8.0));
    for (i, (c, d)) in current.iter().enumerate() {
        if i > 0 {
            models = models.child(hairline(840 + i as i64, w));
        }
        models = models.child(model(&look, c, *d, i, true, w, s));
    }
    let mut which = column().w(z(w)).gap(z(18.0)).child(models);
    if !earlier.is_empty() {
        let mut list = column().w(z(w)).gap(z(12.0));
        for (i, (c, d)) in earlier.iter().enumerate() {
            if i > 0 {
                list = list.child(hairline(850 + i as i64, w));
            }
            list = list.child(model(&look, c, *d, i + 3, false, w, s));
        }
        which = which.child(column().w(z(w)).gap(z(10.0)).pt(z(8.0)).child(t(crate::words::w("Earlier models on this Mac"), brush(20.0), hue::I12)).child(list));
    }
    let idle = [5u32, 15, 30, 60, 240];
    let idle_label = |m: u32| if m < 60 { format!("{m} min") } else if m == 60 { "1 hour".into() } else { format!("{} hours", m / 60) };
    let idle_at = idle.iter().position(|m| *m == v.idle_minutes).unwrap_or(2);
    let free_after = crate::controls::menu(idle.iter().map(|m| idle_label(*m)).collect(), idle_at, Some(&clock(20.0, cx.scale)), 132.0, move |i, cx| {
        crate::app::change(|s| s.idle_minutes = idle[i]);
        crate::brain::configure(cx);
    });
    let load = crate::controls::toggle(v.load_at_launch, "Load when Iris starts", s, crate::interact::change(|s| s.load_at_launch = !s.load_at_launch));
    let light_title = crate::words::w("Go easy on this Mac");
    let light_detail = crate::words::w("Uses less memory and quieter motion, so this Mac stays responsive while Iris writes.");
    let light = crate::controls::toggle(v.light_mode, light_title, s, crate::interact::act(|window, cx| {
        crate::app::change(|s| s.light_mode = Some(!s.light_mode_active()));
        crate::brain::configure(cx);
        window.refresh();
    }));
    let memory = column().w(z(w)).gap(z(12.0))
        .child(setting_row("Load when Iris starts", None, load, 50.0, w))
        // `PenRule()` takes the line it's called on as its seed.
        .child(hairline(861, w))
        .child(setting_row("Free memory after", None, free_after, 132.0, w))
        .child(hairline(865, w))
        .child(setting_row(light_title, Some(light_detail), light, 50.0, w));
    out.push(section_wrapped(1, "Which model", Some(crate::words::w("Each runs on this Mac. Download a model here once before using it.")), None, which, w, s));
    out.push(section_wrapped(2, "Memory", None, None, memory, w, s));
    out
}

/// `ProgressTrack`: a pink marker swipe across a faint pen line, the share in brush at its tip.
/// Its frame is 18 tall, but the brush share is taller (21.5), so the ZStack inside is too and
/// centres the line and the swipe in it.
fn progress_track(f: f64, width: f32, scale: f32) -> Div {
    let f = f.clamp(0.0, 1.0) as f32;
    let w = ((width - 44.0) * f).max(16.0);
    let mid = (17.0 * BRUSH_LINE * 2.0).round() / 4.0;
    sized(width, 18.0)
        .child(at(pen_rule(91, width, over(hue::I12, 0.18, ink::PAPER), 1.0), 0.0, mid - 1.5))
        .child(at(faded(hand_printed_frame(92, 0.7, w, 12.0, ink::PINK, 92, scale), 0.45), 0.0, mid - 6.0))
        .child(at(t(format!("{}%", (f * 100.0) as i32), brush(17.0), ink::PINK_TEXT), w + 6.0, mid - line_box(17.0, BRUSH_LINE) / 2.0))
}

// MARK: - The band

/// The state as a ghost word in paper on the sky band, the command at its top left, the
/// garden standing on its bottom edge (`.offset(y: 22)`), 12 points of room under it.
fn band(look: &Look, w: f32, scale: f32) -> Div {
    let side = garden::SIZE * GARDEN_SCALE;
    let (g, g_side) = garden::garden(look.stage(), look.progress(), None, look.garden_t, GARDEN_SCALE * zoom(), scale);
    let g_side = g_side / zoom();
    let pad = garden::PAD * GARDEN_SCALE;
    // The garden's frame is taller than the band, so the ZStack is too, and `.frame(height: 112)`
    // centres it: everything in it rides up by half the difference, on a whole point.
    let lift = ((side - BAND_H) / 2.0).floor();
    let mut b = sized(w, BAND_H + 12.0)
        .child(at(status_band_view(look.title(), w, look.garden_t, scale), 0.0, -lift));
    if let Some(title) = look.action() {
        let act = band_action(look);
        let (action, _) = crate::controls::button(&crate::controls::Button::secondary(title).compact().on_sky().id("model-band-action"), scale, act);
        b = b.child(at(action, 14.0, 14.0 - lift));
    }
    let b = b
        .child(at(printed(g_side, g_side, &g), w - 6.0 - side - pad, 22.0 - lift - pad))
        .id("settings-model-state").role(Role::Image).aria_label(format!("{}. {}", look.title(), look.detail()));
    div().flex_none().child(b)
}

/// What the band's command does: frees the memory, loads (downloading when the model isn't on
/// disk, as Swift's button says it will), or asks before stopping a download.
fn band_action(look: &Look) -> crate::interact::Act {
    use crate::interact::act;
    match look.engine {
        Engine::Ready => act(|_, _| crate::brain::unload()),
        Engine::Downloading(_) => act(|window, _| crate::confirm::ask(window, "Stop downloading the model?",
            crate::words::w("What's downloaded so far stays on this Mac, and the download picks up where it stopped the next time."),
            "Stop download", |_, _| crate::brain::unload())),
        _ => act(|_, _| crate::brain::load(true)),
    }
}

/// `StatusBand(height: 112, size: 84, drop: 22)`: the sky plate, the state in paper at 32%
/// along its bottom edge, cut by hand. When live (`t != 1000.0`), every state scrolls smoothly
/// left-to-right by translating a cached single-cycle tile on the GPU (zero per-frame CPU
/// rasterization or texture upload); when frozen (snapshots, Reduce Motion, light mode at rest),
/// it draws a single cached composite.
fn status_band_view(word: &str, w: f32, t: f64, scale: f32) -> Div {
    let word = word.to_uppercase();
    let live = (t - 1000.0).abs() > 1e-6;
    if !live {
        return sized(w, BAND_H).child(at(printed(w, BAND_H, &status_band_static(&word, w, scale)), 0.0, 0.0));
    }
    let plate = Plate { w, h: BAND_H, scale };
    let sky = riso::cached(format!("settings-model-sky-{w}"), &plate, || {
        let clip = plate.fill(&pen::hand_rect(21, 0.5, 0.0, true, 0.0, 0.0, w, BAND_H).skia().unwrap());
        riso::print_with(&plate, SKY, 13, 1.0, 1.0, &clip, 1.0, |c| c)
    });
    let word_w = shape(&word, GHOST_SIZE).1;
    let (cycle, travelled, copies) = crate::parts::ticker_layout(w, word_w, GHOST_SIZE, t - 1000.0);
    let pad = 2.0;
    let tile_w = cycle + pad * 2.0;
    let tile_plate = Plate { w: tile_w, h: BAND_H, scale };
    let tile = riso::cached(format!("settings-model-ticker-{word}"), &tile_plate, || {
        let font = FontRef::new(LONDRINA).unwrap();
        let m = font.metrics(Size::new(GHOST_SIZE), LocationRef::default());
        let baseline = BAND_H + GHOST_DROP + m.descent + GHOST_LOWER;
        let mut glyphs = Mask::new(tile_plate.px().0, tile_plate.px().1).unwrap();
        let mut pen = Outline { b: PathBuilder::new(), x: pad, y: baseline };
        draw_text(&font, &word, GHOST_SIZE, &mut pen);
        let mut star_x = pad + word_w + GHOST_SIZE * 0.55 / 2.0;
        if let Some(p) = pen.b.finish() {
            let b = p.bounds();
            star_x = (b.right() + b.left() + cycle) / 2.0;
            glyphs.fill_path(&p, FillRule::Winding, true, tile_plate.transform());
        }
        letters::star_into(&mut glyphs, &tile_plate, star_x, baseline - GHOST_SIZE * 0.33, GHOST_SIZE * 0.42 * 0.42);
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
        .h(z((BAND_H - 2.0).max(0.0)))
        .overflow_hidden();
    for k in 0..copies {
        let x = travelled - cycle + k as f32 * cycle - pad - 1.0;
        strip = strip.child(at(printed(tile_w, BAND_H, &tile), x, -1.0));
    }
    sized(w, BAND_H)
        .child(at(printed(w, BAND_H, &sky), 0.0, 0.0))
        .child(strip)
}

fn status_band_static(word: &str, w: f32, scale: f32) -> Img {
    let plate = Plate { w, h: BAND_H, scale };
    let word_w = shape(word, GHOST_SIZE).1;
    riso::cached(format!("settings-model-band-{word}-{w}"), &plate, || {
        let clip = plate.fill(&pen::hand_rect(21, 0.5, 0.0, true, 0.0, 0.0, w, BAND_H).skia().unwrap());
        // `ScreenPlate`: the screen at full grid and specks (not `PrintedInk`'s lighter touch).
        let mut out = riso::print_with(&plate, SKY, 13, 1.0, 1.0, &clip, 1.0, |c| c);
        let font = FontRef::new(LONDRINA).unwrap();
        let m = font.metrics(Size::new(GHOST_SIZE), LocationRef::default());
        // The word's box hangs 22 points under the band, its baseline a descent above that.
        let baseline = BAND_H + GHOST_DROP + m.descent + GHOST_LOWER;
        let mut glyphs = Mask::new(plate.px().0, plate.px().1).unwrap();
        let put = |glyphs: &mut Mask, s: &str, x: f32| {
            let mut pen = Outline { b: PathBuilder::new(), x, y: baseline };
            draw_text(&font, s, GHOST_SIZE, &mut pen);
            if let Some(p) = pen.b.finish() {
                glyphs.fill_path(&p, FillRule::Winding, true, plate.transform());
            }
        };
        if word_w <= w - 8.0 {
            put(&mut glyphs, word, -4.0);
        } else {
            let gap = GHOST_SIZE * 0.55;
            let cycle = word_w + gap;
            let mut x = -cycle;
            for _ in 0..3 {
                put(&mut glyphs, word, x);
                x += word_w;
                letters::star_into(&mut glyphs, &plate, x + gap / 2.0, baseline - GHOST_SIZE * 0.33, GHOST_SIZE * 0.42 * 0.42);
                x += gap;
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

/// How much lower SwiftUI sets Londrina than its metrics put it, at 84 points (measured).
const GHOST_LOWER: f32 = -0.5;

struct Outline {
    b: PathBuilder,
    x: f32,
    y: f32,
}
impl skrifa::outline::OutlinePen for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.b.move_to(self.x + x, self.y - y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.b.line_to(self.x + x, self.y - y);
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.b.quad_to(self.x + a, self.y - b, self.x + x, self.y - y);
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.b.cubic_to(self.x + a, self.y - b, self.x + c, self.y - d, self.x + x, self.y - y);
    }
    fn close(&mut self) {
        self.b.close();
    }
}

/// `s` shaped as Core Text sets it (kerning included): each glyph and where it starts, and the width.
fn shape(s: &str, size: f32) -> (Vec<(u32, f32, f32)>, f32) {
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
    (glyphs, x)
}

fn draw_text(font: &FontRef, s: &str, size: f32, pen: &mut Outline) {
    let outlines = font.outline_glyphs();
    let start = pen.x;
    for (gid, x, y) in shape(s, size).0 {
        if let Some(o) = outlines.get(skrifa::GlyphId::new(gid)) {
            pen.x = start + x;
            let base = pen.y;
            pen.y = base - y;
            let _ = o.draw(DrawSettings::unhinted(Size::new(size), LocationRef::default()), &mut *pen);
            pen.y = base;
        }
    }
}

// MARK: - Which model

/// One model drawn as a horizontal band across `w` (`big` in Settings' current models, more
/// compact under Earlier models): the chip ringed in pink brush when chosen on the left, its
/// name (with the recommended sticker beside it), size, description and actions in the middle,
/// and its measured dots on the right. A click on the card chooses it too.
fn model(look: &Look, c: &'static Choice, on_disk: bool, i: usize, big: bool, w: f32, scale: f32) -> Div {
    use crate::controls::{self as ctl, Button};
    use crate::interact::{self as live, Curve};
    let l = live::get().unwrap_or_else(live::Live::still);
    let chosen = look.chosen == c.id;
    let first = i == 0;
    let wide = w >= 490.0;

    // The drawing: the chip (turned, printed whole), stepping down in size from Best to Fast to
    // Tiny, its ring if chosen (or a soft preview ring while pointing at "Use this one" or the
    // unchosen drawing), the red X while Delete is under the pointer, each fading in on `DS.easeOut`.
    let size = if big {
        match i { 0 => 68.0, 1 => 58.0, _ => 48.0 }
    } else if first {
        60.0
    } else {
        52.0
    };
    let angle = match i % 3 { 0 => -6.0, 1 => 5.0, _ => -4.0 };
    let (fw, fh) = if big { (96.0, 88.0) } else { (84.0, 76.0) };
    let mut figure = sized(fw, fh)
        .child(at(chip(size as u32, angle, scale), (fw - size) / 2.0, (fh - size) / 2.0));
    let use_id = format!("use-{}", c.id);
    let dl_id = format!("download-{}", c.id);
    let card_id = format!("model-card-{}", c.id);
    let crossed = look.crossing.as_deref() == Some(c.id);
    let previewed = !chosen && !crossed
        && (look.previewing.as_deref() == Some(c.id) || l.is_hovered(&use_id) || l.is_hovered(&dl_id) || l.is_hovered(&card_id));
    let ring_k = l.track(&format!("model-ring-{}", c.id), chosen as u8 as f32, Curve::FAST);
    let preview_k = l.track(&format!("model-preview-{}", c.id), previewed as u8 as f32, Curve::FAST);
    let (rw, rh) = if big { (92.0, 82.0) } else { (80.0, 72.0) };
    if ring_k > 0.001 {
        figure = figure.child(crate::settings_kit::faded(ring(13 + i as i64, rw, rh, fw / 2.0, fh / 2.0, scale), ring_k));
    } else if preview_k > 0.001 {
        // Soft preview of the chosen ring while pointing at "Use this one" or the drawing itself,
        // lighter than the chosen state so hover never reads as already selected.
        let k = if l.reduce_motion { 1.0 } else { 0.90 + 0.10 * preview_k };
        let preview = with_zoom(zoom() * k, || ring(13 + i as i64, rw, rh, fw / (2.0 * k), fh / (2.0 * k), scale));
        figure = figure.child(crate::settings_kit::faded(preview, 0.45 * preview_k));
    }
    let x_k = l.track(&format!("model-x-{}", c.id), crossed as u8 as f32, Curve::FAST);
    if x_k > 0.001 {
        let (xw, xh) = if first { (114.0, 100.0) } else { (100.0, 88.0) };
        // In from 0.8 of its size and faded (`.scale(0.8).combined(with: .opacity)`).
        let k = if l.reduce_motion { 1.0 } else { 0.8 + 0.2 * x_k };
        let x = with_zoom(zoom() * k, || printed(xw, xh, &dry_brush_x(ink::RED, 4 + i as i64, 0.1, 0.65, xw, xh, scale)));
        figure = figure.child(at(crate::settings_kit::faded(x, x_k), (fw - xw * k) / 2.0, (fh - xh * k) / 2.0));
    }

    let pips_w = if wide { 154.0 } else { 0.0 };
    let gap_x = 16.0;
    let mid_w = (w - fw - gap_x - if wide { pips_w + gap_x } else { 0.0 }).max(170.0);

    let name = if big { ink_label(c.name, 12.0, scale).0 } else { t(c.name, body(), hue::I12) };
    let mut title_row = row().gap(z(10.0)).items_center().child(name);
    if c.id == look.recommended {
        title_row = title_row.child(div().flex_none().my(z(-10.0)).child(with_zoom(zoom() * 0.64, || recommended_mark(scale))));
    }
    let (fig, unit) = c.figure_and_unit();
    let fig_el = stacked_figure_sized(&fig, unit, if on_disk { "on disk" } else { "to download" }, 21.0, scale);
    let fit_el = system_fit_strip(c.best_for, 800 + i as i64, scale);
    let mut details = column().w(z(mid_w)).gap(z(if big { 4.0 } else { 4.0 }))
        .child(title_row);
    if wide {
        details = details.child(row().gap(z(12.0)).items_center().child(fig_el).child(fit_el));
    } else {
        details = details.child(fig_el).child(fit_el);
    }
    if big {
        details = details.child(mono_paragraph(crate::words::w(c.line), caption(), hue::I10, mid_w, 11.0 * MONO_LINE));
    }

    let choose = {
        let id = c.id.to_string();
        live::act(move |window, cx| {
            crate::app::change(|s| s.model = Some(id.clone()));
            crate::brain::configure(cx);
            window.refresh();
        })
    };

    let download_this = {
        let id = c.id.to_string();
        live::act(move |window, cx| {
            crate::app::change(|s| s.model = Some(id.clone()));
            crate::brain::configure(cx);
            crate::brain::load(true);
            window.refresh();
        })
    };

    let downloading = matches!(look.engine, Engine::Downloading(_));
    let loading = matches!(look.engine, Engine::Loading);
    let mut buttons = row().gap(z(14.0)).items_center().min_h(z(26.0));
    if !chosen && on_disk {
        let forced = look.previewing.as_deref() == Some(c.id);
        let btn = use_model_button(&use_id, &format!("Use {}", c.name.to_lowercase()), forced, scale, choose.clone());
        buttons = buttons.child(btn);
    } else if !on_disk && !downloading && !loading {
        if chosen {
            let b = Button::primary(format!("Download ({})", c.size())).icon("arrow.down").compact().id(dl_id.clone())
                .label(format!("Download {} ({})", c.name.to_lowercase(), c.size()));
            buttons = buttons.child(ctl::button(&b, scale, live::act(|_, _| crate::brain::load(true))).0);
        } else {
            let forced = look.previewing.as_deref() == Some(c.id);
            let btn = download_model_button(
                &dl_id,
                &format!("Download ({})", c.size()),
                &format!("Download {} ({})", c.name.to_lowercase(), c.size()),
                forced,
                scale,
                download_this,
            );
            buttons = buttons.child(btn);
        }
    }
    if on_disk && !(chosen && downloading) {
        let id = c.id.to_string();
        let hover = {
            let id = id.clone();
            std::rc::Rc::new(move |on: bool, _: &mut gpui::App| {
                crate::live_settings::MOMENT.with(|m| {
                    let mut m = m.borrow_mut();
                    if on { m.crossing = Some(id.clone()) } else if m.crossing.as_deref() == Some(&id) { m.crossing = None }
                });
            })
        };
        let (name_l, size_) = (c.name.to_lowercase(), c.size());
        let ask = live::act(move |window, _| {
            let id = id.clone();
            crate::confirm::ask(window, &format!("Delete the {name_l} model from disk?"),
                &format!("This frees {size_} of disk space, not memory (Iris frees memory by itself when you're not using it). To use it again, download it from this page."),
                "Delete from disk", move |_, _| crate::brain::delete(&id));
        });
        if let Some(x) = ctl::cross_out("Delete", &format!("delete-{}", c.id), scale, hover, ask) {
            // Alone, its X lines up with the words above.
            buttons = buttons.child(div().flex_none().ml(z(if chosen { -6.0 } else { 0.0 })).child(x)
                .id(gpui::SharedString::from(format!("settings-delete-{}", c.id))).aria_label(format!("Delete {} from disk", c.name.to_lowercase())));
        }
    }

    let mut middle = column().w(z(mid_w)).gap(z(5.0)).child(details);
    if !wide {
        if let Some(st) = crate::model_compare::Strengths::of(c.id) {
            middle = middle.child(div().flex_none().py(z(2.0)).child(crate::model_compare::pips(&st, i as i64, scale)));
        }
    }
    middle = middle.child(buttons);

    let mut card = row().w(z(w)).gap(z(gap_x)).items_start()
        .child(figure)
        .child(middle);
    if wide {
        if let Some(st) = crate::model_compare::Strengths::of(c.id) {
            card = card.child(div().flex_none().w(z(pips_w)).pt(z(4.0)).child(crate::model_compare::pips(&st, i as i64, scale)));
        }
    }
    let mut option = card.relative().id(gpui::SharedString::from(format!("settings-model-{}", c.id))).role(Role::RadioButton)
        .aria_label(format!("{}, {}. {}", c.name, c.size(), crate::words::w(c.line))).aria_selected(chosen);
    if l.view.is_some() {
        option = option.cursor_pointer().on_click(move |_, window, cx| choose(window, cx));
        if !chosen {
            option = option.child(live::bounds_marker(&l, &card_id)).on_hover(l.hover_handler(&card_id, None));
        }
    }
    div().flex_none().w(z(w)).child(option)
}

/// `RisoDrawing(.model)`: the chip printed big, a dot a point, the pink plate landed a few dots
/// off the ink (`RisoIcon.poster`), upscaled without smoothing, then turned `degrees`.
pub fn chip(pixels: u32, degrees: f32, scale: f32) -> Div {
    let k = scale.round().max(1.0) as u32;
    let pt = pixels as f32;
    turned(format!("settings-model-chip-{pixels}-{degrees}"), pt, pt, (pt * 0.12).ceil(), degrees, scale, move |sh| {
        let off = (pixels as i32 / 28).max(2);
        let art: [fn(&mut Draw); 3] = [
            |d| d.fill(&rounded(21.0, 22.0, 40.0, 40.0, 6.0), 150),
            |d| {
                d.fill(&rounded(20.0, 20.0, 40.0, 40.0, 6.0), 170);
                d.fill(&rounded(30.0, 30.0, 20.0, 20.0, 3.0), 20);
            },
            |d| {
                d.pen(4.8);
                d.stroke(&rounded(20.0, 20.0, 40.0, 40.0, 6.0));
                d.pen(3.6);
                d.stroke(&rounded(30.0, 30.0, 20.0, 20.0, 3.0));
                d.pen(4.0);
                for i in 0..3 {
                    let c = 29.0 + i as f32 * 11.0;
                    d.stroke(&line(c, 11.0, c, 19.0));
                    d.stroke(&line(c, 61.0, c, 69.0));
                    d.stroke(&line(11.0, c, 19.0, c));
                    d.stroke(&line(61.0, c, 69.0, c));
                }
            },
        ];
        let small = icons::print(pixels, str_seed("model", 11),
            &[(ink::CREMA, off, off + 1, art[0]), (ink::PINK, off + 1, -off, art[1]), (ink::ESPRESSO, 0, 0, art[2])]);
        let big = nearest(&small, pixels, k);
        sh.picture_at(&big, pixels * k, pixels * k, pt, pt, Transform::identity(), 1.0);
    })
}

/// RGBA `n`×`n` blown up `k` times, each pixel a `k`×`k` block.
fn nearest(src: &[u8], n: u32, k: u32) -> Vec<u8> {
    let side = n * k;
    let mut out = vec![0u8; (side * side * 4) as usize];
    for y in 0..side {
        for x in 0..side {
            let s = (((y / k) * n + x / k) * 4) as usize;
            let d = ((y * side + x) * 4) as usize;
            out[d..d + 4].copy_from_slice(&src[s..s + 4]);
        }
    }
    out
}

/// `BrushRing` in a `w`×`h` frame centred on (`cx`, `cy`): one loop of a loaded brush a little
/// past full, heavy where it lands, frayed where it lifts, pink through the screen.
pub fn ring(seed: i64, w: f32, h: f32, cx: f32, cy: f32, scale: f32) -> Div {
    let weight = (w.min(h) * 0.062).max(2.2);
    let (bw, bh) = ((w + 2.0 * weight) / 0.9, (h + 2.0 * weight) / 0.9);
    let plate = Plate { w: bw, h: bh, scale };
    let px = riso::cached(format!("settings-model-ring-{seed}-{w}-{h}"), &plate, || {
        let mask = plate.fill(&ink_ribbon_loop(seed, weight, 0.8, 0.5, bw, bh).skia().unwrap());
        riso::print(&plate, ink::PINK, seed + 3, &mask, 1.0)
    });
    at(printed(bw, bh, &px), cx - bw / 2.0, cy - bh / 2.0)
}

/// `InkRibbon(line: .loop(seed:), fray: true)` in a `w`×`h` frame: a ribbon `width` wide round
/// `HandEllipse`'s loop, pressing in and lifting, its end frayed into bristle tips.
fn ink_ribbon_loop(seed: i64, width: f32, start_taper: f32, end_taper: f32, w: f32, h: f32) -> Pen {
    let (ix, iy) = (w * 0.05 + width, h * 0.05 + width);
    let (rw, rh) = (w - 2.0 * ix, h - 2.0 * iy);
    let mut rng = Rng::new(seed);
    let start = -2.5 + rng.f() * 0.3;
    let sweep = 2.0 * std::f32::consts::PI + 0.55;
    let phase = rng.f() * 6.3;
    let c: Vec<[f32; 2]> = (0..=60)
        .map(|i| {
            let t = i as f32 / 60.0;
            let a = start + sweep * t;
            let grow = 1.0 + 0.1 * t;
            let o = (a * 3.0 + phase).sin();
            let (rx, ry) = (rw / 2.0 * grow + o, rh / 2.0 * grow + o);
            [w / 2.0 + rx * a.cos(), h / 2.0 + ry * a.sin()]
        })
        .collect();
    let n = c.len();
    let mut rng = Rng::new(n as i64 * 7);
    let (mut left, mut right) = (Vec::new(), Vec::new());
    for i in 0..n {
        let a = c[i.saturating_sub(1)];
        let b = c[(i + 1).min(n - 1)];
        let len = (b[0] - a[0]).hypot(b[1] - a[1]).max(0.001);
        let nn = [-(b[1] - a[1]) / len, (b[0] - a[0]) / len];
        let t = i as f32 / (n - 1) as f32;
        let press = (t / 0.12).min(1.0) * (1.0 - start_taper) + start_taper;
        let lift = ((1.0 - t) / 0.3).min(1.0) * (1.0 - end_taper) + end_taper;
        let half = width / 2.0 * press.min(lift) * (1.0 + (rng.f() - 0.5) * 0.14);
        left.push([c[i][0] + nn[0] * half, c[i][1] + nn[1] * half]);
        right.push([c[i][0] - nn[0] * half, c[i][1] - nn[1] * half]);
    }
    let mut pts = left.clone();
    let e = n - 1;
    let (a, b) = (c[e - 1], c[e]);
    let len = (b[0] - a[0]).hypot(b[1] - a[1]).max(0.001);
    let d = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
    for k in 0..=8 {
        let u = k as f32 / 8.0;
        let base = [left[e][0] + (right[e][0] - left[e][0]) * u, left[e][1] + (right[e][1] - left[e][1]) * u];
        let out = if k % 2 == 1 { width * (0.3 + rng.f() * 0.7) } else { 0.0 };
        pts.push([base[0] + d[0] * out, base[1] + d[1] * out]);
    }
    pts.extend(right.into_iter().rev());
    Pen::poly(&pts)
}

/// Dedicated horizontal strip showing which computer a model suits best ("BEST FOR  16 GB+ Macs · English & Hindi"),
/// printed on a pale crema riso plate with a hand-ruled pen line so system fit stands apart from
/// the description copy without using a stock pill badge.
pub fn system_fit_strip(fit: &str, seed: i64, scale: f32) -> Div {
    let kicker = "BEST FOR";
    let kicker_w = mono_w(kicker, 8.5, 0.5);
    let fit_w = mono_w(fit, 10.5, 0.0);
    let pad_x = 8.0;
    let gap = 7.0;
    let w = pad_x + kicker_w + gap + fit_w + pad_x;
    let h = 21.0;
    let plate_fill = hand_printed(seed, 0.45, w, h, ink::CREMA, seed, scale);
    let accent = hand_printed(seed + 1, 0.35, 3.0, h - 4.0, ink::PINK, seed + 1, scale);
    let content = row().h(z(h)).pl(z(pad_x + 1.0)).gap(z(gap)).items_center()
        .child(t(kicker, martian(8.5, 500).tracked(0.5), ink::PINK_TEXT))
        .child(t(fit.to_string(), martian(10.5, 450), hue::I12));
    sized(w, h)
        .child(at(faded(plate_fill, 0.32), 0.0, 0.0))
        .child(at(accent, 0.0, 2.0))
        .child(at(content, 0.0, 0.0))
}

/// Riso-native "Use this one" button (only for models already downloaded on disk): off-register
/// crema riso plate under a hand-drawn pen outline, warming toward rose on hover with a pen
/// right-arrow and 97% tactile squeeze on press.
pub fn use_model_button(id: &str, aria: &str, forced_hover: bool, scale: f32, act: crate::interact::Act) -> gpui::AnyElement {
    riso_plate_button(id, "Use this one", PlateIcon::ArrowRight, aria, forced_hover, scale, act)
}

/// Riso-native "Download" button (for undownloaded models): same off-register crema/rose riso
/// plate system with a pen down-arrow so it stays clearly subordinate to the single espresso
/// dry-brush primary button on the surface.
pub fn download_model_button(id: &str, title: &str, aria: &str, forced_hover: bool, scale: f32, act: crate::interact::Act) -> gpui::AnyElement {
    riso_plate_button(id, title, PlateIcon::ArrowDown, aria, forced_hover, scale, act)
}

#[derive(Clone, Copy)]
enum PlateIcon {
    ArrowRight,
    ArrowDown,
}

fn riso_plate_button(
    id: &str,
    title: &str,
    icon: PlateIcon,
    aria: &str,
    forced_hover: bool,
    scale: f32,
    act: crate::interact::Act,
) -> gpui::AnyElement {
    use crate::interact::{self as live, Interaction};
    let l = live::get().unwrap_or_else(live::Live::still);
    let tw = mono_w(title, 12.0, -0.12);
    let (pad_l, pad_r, gap, icon_w) = match icon {
        PlateIcon::ArrowRight => (11.0, 10.0, 6.0, 16.0),
        PlateIcon::ArrowDown => (10.0, 11.0, 6.0, 10.0),
    };
    let w = (pad_l + tw + gap + icon_w + pad_r).ceil();
    let h = 26.0;
    let seed = str_seed(id, 31);
    let st = if forced_hover {
        Interaction::HOVER
    } else {
        l.state(id, true)
    };
    let k = if l.reduce_motion { 1.0 } else { 1.0 - 0.03 * st.pressed };
    let title_s = title.to_string();
    let draw_face = move |hover: f32, pressed: f32| {
        let drop_y = if pressed > 0.01 { 1.2 - 0.9 * pressed } else { 1.2 + 0.5 * hover };
        let drop_a = (0.20 + 0.06 * hover) * (1.0 - 0.4 * pressed);
        let px_ = (-0.8 - 0.4 * hover) * (1.0 - pressed);
        let py_ = (-0.5 - 0.3 * hover) * (1.0 - pressed);
        let words = match icon {
            PlateIcon::ArrowRight => {
                let arrow = crate::page::pen_arrow_right(icon_w, 9.0, 1.8, seed + 5, scale);
                row().h(z(h)).pl(z(pad_l)).gap(z(gap)).items_center()
                    .child(t(title_s.clone(), martian(12.0, 450).tracked(-0.12), hue::I12))
                    .child(div().flex_none().mt(z(0.5)).child(arrow))
            }
            PlateIcon::ArrowDown => {
                let arrow = drawn(10.0, 10.0, pen_glyph("arrow.down", 10.0), Some(1.6), riso::col(hue::I11));
                row().h(z(h)).pl(z(pad_l)).gap(z(gap)).items_center()
                    .child(div().flex_none().child(arrow))
                    .child(t(title_s.clone(), martian(12.0, 450).tracked(-0.12), hue::I12))
            }
        };
        let tint = 0.26 + 0.16 * hover;
        sized(w, h)
            .child(at(hand_fill(seed + 9, 0.3, w, h, drop(drop_a)), 0.0, drop_y))
            .child(at(hand_fill(seed + 3, 0.45, w, h, riso::col(ink::PAPER)), px_, py_))
            .child(at(
                faded(hand_printed_screen(seed + 3, 0.45, w, h, ink::PINK, seed + 3, 0.85, 0.85, ink::PAPER, scale), tint),
                px_,
                py_,
            ))
            .child(at(hand_outline(seed, 0.45, 2.0, w, h, riso::col(hue::I12), 1.2), 0.0, 0.0))
            .child(at(words, 0.0, 0.0))
    };
    let face = if (1.0 - k).abs() > 1e-4 {
        let outer = zoom();
        let inner = with_zoom(outer * k, || draw_face(st.hover, st.pressed));
        at(inner, (w - w * k) / 2.0, (h - h * k) / 2.0)
    } else {
        at(draw_face(st.hover, st.pressed), 0.0, 0.0)
    };
    let mut el = sized(w, h)
        .child(face)
        .child(live::bounds_marker(&l, id))
        .id(gpui::SharedString::from(format!("button-{id}")))
        .role(Role::Button)
        .aria_label(aria.to_string());
    if l.view.is_some() {
        let (l1, l2, l3, l4) = (l.clone(), l.clone(), l.clone(), l.clone());
        let (i1, i2, i3, i4) = (id.to_string(), id.to_string(), id.to_string(), id.to_string());
        el = el
            .cursor_pointer()
            .on_hover(l.hover_handler(id, None))
            .on_mouse_down(gpui::MouseButton::Left, move |_, _, cx| {
                cx.stop_propagation();
                l1.set_pressed(&i1, true, cx);
            })
            .on_mouse_up(gpui::MouseButton::Left, move |_, _, cx| l2.set_pressed(&i2, false, cx))
            .on_mouse_up_out(gpui::MouseButton::Left, move |_, _, cx| l3.set_pressed(&i3, false, cx))
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                l4.set_pressed(&i4, false, cx);
                act(window, cx);
                l4.notify(cx);
            });
    }
    el.into_any_element()
}

/// `StackedFigure` at a chosen figure point size (21 in Settings, 16.5 in Setup's horizontal rows).
pub fn stacked_figure_sized(value: &str, unit: &str, note: &str, size: f32, scale: f32) -> Div {
    let small_sz = (size * 8.5 / 26.0).clamp(7.5, 9.0);
    let (big, _) = martian_line(value, size, 400.0, 75.0, -0.6, size * MONO_LINE, hue::I12, scale);
    let small = |s: &str| martian_line(&s.to_uppercase(), small_sz, 500.0, 87.5, 0.0, small_sz * MONO_LINE, hue::I11, scale).0;
    row().gap(z(5.0)).items_center()
        .child(big)
        .child(column().child(small(unit)).child(small(note).mt(z(-1.0))))
}

/// `RecommendedMark`: a pink starburst sticker with a pen tick, slapped on at an angle, and
/// "recommended" in brush with "for this Mac" under it, a little off straight too.
pub fn recommended_mark(scale: f32) -> Div {
    let sticker = turned("settings-model-sticker".into(), 52.0, 52.0, 8.0, -12.0, scale, move |sh| {
        let plate = Plate { w: 52.0, h: 52.0, scale };
        let pink = riso::print(&plate, ink::PINK, 9, &plate.fill(&burst(52.0).skia().unwrap()), 1.0);
        sh.picture(&pink, 52.0, 52.0, 2.0, 2.0);
        sh.stroke_at(&burst(52.0).skia().unwrap(), Transform::identity(), 1.6, hue::I12);
        sh.stroke_at(&pen::hand_tick(22.0, 18.0).skia().unwrap(), Transform::from_translate(15.0, 17.0), 3.0, hue::I12);
    });
    let lh = line_box(19.0, BRUSH_LINE);
    let cap_h = 11.0 * MONO_LINE;
    let ww = brush_w("recommended", 19.0).max(mono_w(crate::words::w("for this Mac"), 11.0, 0.0));
    let wh = lh - 3.0 + cap_h;
    let (lead, _) = brush_box("recommended", 19.0);
    let words = turned("settings-model-recommended".into(), ww, wh, 6.0, -3.0, scale, move |sh| {
        word_into(sh, brush(19.0), "recommended", lead, (lh - 19.0 * BRUSH_LINE) / 2.0 + 19.0 * BRUSH_ASCENT, ink::PINK_TEXT);
        word_into(sh, caption(), crate::words::w("for this Mac"), 0.0, lh - 3.0 + mono_base(11.0, cap_h), hue::I10);
    });
    row().gap(z(6.0)).items_center().child(sticker).child(words)
}

/// `RecommendedMark.Burst(points: 14, inner: 0.78, seed: 3)` in a `side`-point square.
fn burst(side: f32) -> Pen {
    let mut rng = Rng::new(3);
    let (c, radius) = (side / 2.0, side / 2.0);
    let pts: Vec<[f32; 2]> = (0..28)
        .map(|k| {
            let a = k as f32 / 28.0 * 2.0 * std::f32::consts::PI - std::f32::consts::FRAC_PI_2;
            let rad = (if k % 2 == 0 { radius } else { radius * 0.78 }) * (0.94 + rng.f() * 0.08);
            [c + a.cos() * rad, c + a.sin() * rad]
        })
        .collect();
    Pen::poly(&pts)
}

// MARK: - Memory

/// `RisoIcon.clock`: an alarm clock with two pink bells and little feet.
/// Shown 20 points square in its dropdown, crisp (`.interpolation(.none)`, as every riso icon).
pub fn clock(points: f32, scale: f32) -> Img {
    riso::cached_crisp("settings-model-icon-clock".into(), 44, || {
        let art: [fn(&mut Draw); 3] = [
            |d| d.fill(&circle(41.0, 47.0, 25.0), 150),
            |d| {
                d.fill(&circle(40.0, 45.0, 24.0), 120);
                d.fill(&ellipse(19.0, 17.5, 18.0, 15.0), 30);
                d.fill(&ellipse(61.0, 17.5, 18.0, 15.0), 30);
            },
            |d| {
                d.pen(4.8);
                d.stroke(&ellipse(19.0, 17.5, 18.0, 15.0));
                d.stroke(&ellipse(61.0, 17.5, 18.0, 15.0));
                d.fill(&circle(40.0, 45.0, 24.0), 255);
                d.stroke(&circle(40.0, 45.0, 24.0));
                d.stroke(&line(27.0, 65.0, 21.0, 73.0));
                d.stroke(&line(53.0, 65.0, 59.0, 73.0));
                d.stroke(&line(40.0, 45.0, 40.0, 30.0));
                d.stroke(&line(40.0, 45.0, 51.0, 51.0));
                d.fill(&circle(40.0, 45.0, 4.0), 0);
            },
        ];
        icons::print(44, str_seed("clock", 11), &[(ink::CREMA, 2, 2, art[0]), (ink::PINK, -1, -1, art[1]), (ink::ESPRESSO, 0, 0, art[2])])
    }, points, scale)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brain::Engine as BrainEngine;

    fn live_state(engine: BrainEngine, chosen: &str, on_disk: &[&str]) -> Look {
        let models = choices()
            .iter()
            .filter(|c| c.current || on_disk.contains(&c.id))
            .map(|c| (c.id.to_string(), c.size(), on_disk.contains(&c.id)))
            .collect();
        Look::live(&Live {
            engine,
            chosen: chosen.into(),
            models,
            recommended: "best".into(),
            crossing: None,
            garden_t: 1000.0,
        })
    }

    #[test]
    fn switching_from_loaded_model_to_undownloaded_shows_not_downloaded() {
        let look = live_state(BrainEngine::Ready("best".into()), "fast", &["best"]);
        assert_eq!(look.engine, Engine::Resting);
        assert!(look.needs_download());
        assert_eq!(look.title(), "Not downloaded");
        assert_eq!(look.action().as_deref(), Some(if crate::keys::is_mac() { "Download (1.1 GB)" } else { "Download (1.2 GB)" }));
        assert!(look.detail().contains("Fast"));
        assert!(look.detail().contains("Download it here"));
    }

    #[test]
    fn idle_undownloaded_tiny_shows_mb_size() {
        let look = live_state(BrainEngine::Idle, "tiny", &[]);
        assert!(look.needs_download());
        assert_eq!(look.title(), "Not downloaded");
        assert_eq!(look.action().as_deref(), Some(if crate::keys::is_mac() { "Download (444 MB)" } else { "Download (505 MB)" }));
        assert!(!look.detail().contains("loads on your first check"));
    }

    #[test]
    fn ready_matching_chosen_model_stays_ready() {
        let look = live_state(BrainEngine::Ready("best".into()), "best", &["best"]);
        assert_eq!(look.engine, Engine::Ready);
        assert!(!look.needs_download());
        assert_eq!(look.title(), "Ready");
        assert_eq!(look.action().as_deref(), Some("Free model memory"));
    }

    #[test]
    fn switching_from_loaded_model_to_another_on_disk_shows_resting_and_load() {
        let look = live_state(BrainEngine::Ready("best".into()), "fast", &["best", "fast"]);
        assert_eq!(look.engine, Engine::Resting);
        assert!(!look.needs_download());
        assert_eq!(look.title(), "Resting");
        assert_eq!(look.action().as_deref(), Some("Load model now"));
    }

    #[test]
    fn downloading_model_keeps_downloading_state_and_stop_action() {
        let look = live_state(BrainEngine::Downloading(0.42), "fast", &["best"]);
        assert!(!look.needs_download());
        assert_eq!(look.title(), "Downloading");
        assert_eq!(look.action().as_deref(), Some("Stop download"));
    }

    #[test]
    fn windows_choices_never_mention_mac() {
        for c in WIN_CHOICES {
            assert!(!c.name.contains("Mac"), "WIN_CHOICES name contained Mac: {}", c.name);
            assert!(!c.best_for.contains("Mac"), "WIN_CHOICES best_for contained Mac: {}", c.best_for);
            assert!(!c.line.contains("Mac"), "WIN_CHOICES line contained Mac: {}", c.line);
            assert!(!c.line.contains("Trained for Iris"), "WIN_CHOICES line still has Trained for Iris: {}", c.line);
        }
        for c in MAC_CHOICES {
            assert!(!c.line.contains("Trained for Iris"), "MAC_CHOICES line still has Trained for Iris: {}", c.line);
        }
    }

    #[test]
    fn unknown_legacy_model_ids_normalize_to_dynamic_recommended() {
        let look = Look::live(&Live {
            engine: BrainEngine::Idle,
            chosen: "mlx-community/gemma-4-E4B-it-assistant-bf16".into(),
            models: vec![],
            recommended: "mlx-community/gemma-4-E4B-it-assistant-bf16".into(),
            crossing: None,
            garden_t: 1000.0,
        });
        let expected = crate::model_compare::recommended(crate::model_compare::mac_memory_gb());
        assert_eq!(look.recommended, expected);
        assert_eq!(look.chosen, expected);
    }
}
