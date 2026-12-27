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
use tiny_skia::Transform;

use crate::garden::{self, Stage};
use crate::icons::Icon;
use crate::model_compare::{self, ModelSpec};
use crate::parts::*;
use crate::pen::{self, Pen};
use crate::riso::{self, Plate, Rng, hue, ink, str_seed};
use crate::settings::{Ctx, Values};

const BAND_H: f32 = 112.0;
const GARDEN_SCALE: f32 = 0.66;
const MODEL_BAND: crate::slip::StatusBandSpec = crate::slip::StatusBandSpec {
    tag: "settings-model",
    band_h: BAND_H,
    font_size: 84.0,
    ghost_drop: 22.0,
    ghost_lower: -0.5,
    static_scroll: false,
};

/// The model page live: the brain's state, the model chosen, which are on disk (with live
/// byte sizes reported by `iris-brain`), and the Delete the pointer is on.
#[derive(Clone, Debug)]
pub struct Live {
    pub engine: crate::brain::Engine,
    /// Seconds the model has been loading.
    pub loading_for: Option<f32>,
    pub chosen: String,
    pub models: Vec<crate::brain::ModelInfo>,
    pub recommended: String,
    pub crossing: Option<String>,
    /// Clock for the status band's garden (`1000.0` when held still).
    pub garden_t: f64,
    /// Where the model is kept, and what's being said about it (`live_place::shown`).
    pub place: crate::live_place::Shown,
}

#[derive(Clone, Debug, PartialEq)]
enum Engine {
    Resting,
    Downloading(f64),
    Loading,
    Ready,
    Failed(String),
}

/// One offered model entry with live byte sizes resolved from `iris-brain` (or catalog fallback).
struct OfferedModel {
    spec: &'static ModelSpec,
    on_disk: bool,
    model_bytes: u64,
    download_bytes: u64,
}

impl OfferedModel {
    fn from_spec(spec: &'static ModelSpec, on_disk: bool) -> Self {
        Self { spec, on_disk, model_bytes: spec.model_bytes, download_bytes: spec.download_bytes }
    }
    fn figure_and_unit(&self) -> (String, &'static str) {
        model_compare::figure_and_unit(self.download_bytes)
    }
    fn size(&self) -> String {
        model_compare::format_size(self.download_bytes)
    }
    fn downloaded(&self, f: f64) -> String {
        model_compare::format_downloaded(self.model_bytes, self.download_bytes, f)
    }
}

/// What the page shows: the engine, the chosen model, the models offered and which are on
/// disk, which Delete the pointer is on, the one that suits this Mac.
struct Look {
    engine: Engine,
    loading_for: Option<f32>,
    chosen: String,
    offered: Vec<OfferedModel>,
    crossing: Option<String>,
    previewing: Option<String>,
    recommended: String,
    garden_t: f64,
    /// Where the model is kept (`IRIS_PLACE_STATE=drive|moving|moved|away|no-room|cant-hold|
    /// not-allowed` draws the other states in a snapshot).
    place: crate::live_place::Shown,
    /// Iris keeps stopping: Report this stands beside what's said about it.
    keeps_stopping: bool,
}

impl Look {
    /// Snapshot states for Settings › Model & memory: Iris's three current models (`Best quality`,
    /// `Fast`, `Tiny`). `IRIS_MODEL_STATE=downloading`, `delete-hover`, `use-hover`, `earlier` or
    /// `not-downloaded` draws the others.
    fn snapshot() -> Look {
        let list = model_compare::catalog();
        let three = |a: bool, b: bool, c: bool| vec![
            OfferedModel::from_spec(&list[0], a),
            OfferedModel::from_spec(&list[1], b),
            OfferedModel::from_spec(&list[2], c),
        ];
        let (engine, chosen, offered, crossing, previewing) = match std::env::var("IRIS_MODEL_STATE").as_deref() {
            Ok("downloading") => (Engine::Downloading(0.62), "fast", three(true, false, false), None, None),
            Ok("delete-hover") => (Engine::Ready, "best", three(true, true, false), Some("fast".to_string()), None),
            Ok("use-hover") => (Engine::Ready, "best", three(true, true, false), None, Some("fast".to_string())),
            // Someone who used Iris before the current models: an earlier model still on disk.
            Ok("earlier") => (
                Engine::Ready,
                "lighter",
                vec![
                    OfferedModel::from_spec(&list[0], false),
                    OfferedModel::from_spec(&list[1], false),
                    OfferedModel::from_spec(&list[2], false),
                    OfferedModel::from_spec(&list[3], true),
                ],
                None,
                None,
            ),
            Ok("stopped") => (Engine::Failed("Iris keeps stopping. Quit and reopen Iris.".into()), "best", three(true, true, false), None, None),
            Ok("not-downloaded") => (Engine::Resting, "fast", three(true, false, false), None, None),
            _ => (Engine::Resting, "best", three(true, true, false), None, None),
        };
        let recommended = model_compare::recommended(model_compare::mac_memory_gb());
        let place = std::env::var("IRIS_PLACE_STATE").ok().and_then(|n| crate::live_place::Shown::scene(&n))
            .or_else(|| crate::live_place::Shown::scene("usual"))
            .unwrap_or_else(crate::live_place::Shown::usual);
        let mut look = Look { engine, loading_for: None, chosen: chosen.into(), offered, crossing, previewing, recommended: recommended.into(), garden_t: 1000.0, place, keeps_stopping: std::env::var("IRIS_MODEL_STATE").as_deref() == Ok("stopped") };
        look.settle_away();
        look
    }

    /// The chosen drive isn't connected: nothing reads as "on disk" or "to download", and the
    /// band says which drive is away. A model already in memory keeps its own state.
    fn settle_away(&mut self) {
        let Some(drive) = self.away().map(str::to_string) else { return };
        for m in &mut self.offered {
            m.on_disk = false;
        }
        if !matches!(self.engine, Engine::Ready | Engine::Loading) {
            self.engine = Engine::Failed(crate::place::away_sentence(&drive)); // told: nothing failed yet; a check that needs it is CheckFailed
        }
    }

    /// The chosen drive's name, when it isn't connected.
    fn away(&self) -> Option<&str> {
        match &self.place.state {
            crate::live_place::State::Away { drive } => Some(drive),
            _ => None,
        }
    }

    /// Download and Delete wait: the drive is away, or the model is being moved.
    fn files_held(&self) -> bool {
        self.away().is_some() || self.place.is_moving()
    }

    fn live(l: &Live) -> Look {
        use crate::brain::Engine as E;
        // Iris's current three always; an earlier one only while it's on disk (`ModelChoice.offered`).
        // A model actively downloading or reported missing on disk never displays as "on disk".
        let offered = model_compare::catalog().iter().filter_map(|spec| {
            let live_info = l.models.iter().find(|m| m.id == spec.id);
            let on_disk = !l.engine.is_downloading_model(spec.id)
                && !l.engine.is_missing_model(spec.id)
                && live_info.is_some_and(|m| m.downloaded);
            if !(spec.current || on_disk) {
                return None;
            }
            let (model_bytes, download_bytes) = live_info
                .map(|m| model_compare::resolve_bytes(spec, m.model_bytes, m.download_bytes))
                .unwrap_or((spec.model_bytes, spec.download_bytes));
            Some(OfferedModel { spec, on_disk, model_bytes, download_bytes })
        }).collect();
        let known = |id: &str| model_compare::find(id).is_some();
        let recommended = if known(&l.recommended) {
            l.recommended.clone()
        } else {
            model_compare::recommended(model_compare::mac_memory_gb()).into()
        };
        let chosen = if known(&l.chosen) { l.chosen.clone() } else { recommended.clone() };
        // Every non-idle engine state is scoped to the model it belongs to, so a failure,
        // download, or loaded state on one model never bleeds onto another chosen in Settings.
        let engine = match &l.engine {
            E::Idle => Engine::Resting,
            E::Downloading { model, fraction } if model.is_empty() || model == &chosen => Engine::Downloading(*fraction),
            E::Loading(model) if model.is_empty() || model == &chosen => Engine::Loading,
            E::Ready(loaded) if loaded == &chosen => Engine::Ready,
            // told: brain_record::model
            E::Failed { model, failure } if model.is_empty() || model == &chosen => Engine::Failed(failure.sentence.clone()),
            _ => Engine::Resting,
        };
        let mut look = Look { engine, loading_for: l.loading_for, chosen, offered, crossing: l.crossing.clone(), previewing: None, recommended, garden_t: l.garden_t, place: l.place.clone(), keeps_stopping: l.engine.keeps_stopping() };
        look.settle_away();
        look
    }

    fn chosen_model(&self) -> Option<&OfferedModel> {
        self.offered.iter().find(|m| m.spec.id == self.chosen)
    }
    fn chosen_size(&self) -> String {
        self.chosen_model().map(OfferedModel::size).unwrap_or_else(|| model_compare::spec(&self.chosen).size())
    }
    fn chosen_downloaded(&self, f: f64) -> String {
        if let Some(m) = self.chosen_model() {
            m.downloaded(f)
        } else {
            let s = model_compare::spec(&self.chosen);
            model_compare::format_downloaded(s.model_bytes, s.download_bytes, f)
        }
    }
    fn on_disk(&self, id: &str) -> bool {
        self.offered.iter().any(|m| m.spec.id == id && m.on_disk)
    }
    fn needs_download(&self) -> bool {
        matches!(self.engine, Engine::Resting) && !self.on_disk(&self.chosen)
    }
    fn not_downloaded_note(&self) -> String {
        crate::words::ws(format!(
            "{} isn't on this Mac yet. Download it here before using your shortcut.",
            model_compare::spec(&self.chosen).name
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
            Engine::Resting => "Iris wakes up on your first check.".into(),
            Engine::Downloading(_) => "Getting the model. One time only.".into(),
            Engine::Loading => format!("Getting ready. {}", crate::loading_note::how_long(self.loading_for)),
            Engine::Ready => crate::words::w("Runs on this Mac. Nothing leaves it.").into(),
            Engine::Failed(s) => s.clone(),
        }
    }
    /// The command that applies now, at the band's top left (none while it wakes up).
    fn action(&self) -> Option<String> {
        // Away: the way past it is under "Where the model is kept". Moving: nothing downloads.
        if self.away().is_some() && !matches!(self.engine, Engine::Ready) {
            return None;
        }
        if self.place.is_moving() && !self.on_disk(&self.chosen) {
            return None;
        }
        match self.engine {
            Engine::Resting | Engine::Failed(_) => Some(if self.on_disk(&self.chosen) { "Wake Iris up".into() } else { format!("Download ({})", self.chosen_size()) }),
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
            .child(crate::slip::progress_track(f, w, s))
            .child(t(look.chosen_downloaded(f), caption(), hue::I10)));
    } else if look.keeps_stopping && look.away().is_none() {
        let (report, rw) = crate::controls::button(&crate::controls::Button::secondary("Report this").compact().id("model-report"), s, crate::interact::act(|_, cx| crate::live_settings::report(cx)));
        out.push(row().w(z(w)).mt(z(-14.0)).gap(z(12.0)).items_center().justify_between()
            .child(para_out(&look.detail(), caption(), hue::RED_TEXT, (w - rw - 12.0).max(120.0)))
            .child(report));
    } else if let Engine::Failed(_) = look.engine {
        out.push(column().w(z(w)).mt(z(-14.0)).child(para_out(&look.detail(), caption(), hue::RED_TEXT, w)));
    } else if look.needs_download() {
        out.push(column().w(z(w)).mt(z(-14.0)).child(para_out(&look.not_downloaded_note(), caption(), hue::WARN_TEXT, w)));
    }
    let current: Vec<_> = look.offered.iter().filter(|m| m.spec.current).collect();
    let earlier: Vec<_> = look.offered.iter().filter(|m| !m.spec.current).collect();
    let mut models = column().w(z(w)).gap(z(8.0));
    for (i, m) in current.iter().enumerate() {
        if i > 0 {
            models = models.child(hairline(840 + i as i64, w));
        }
        models = models.child(model(&look, m, i, true, w, s));
    }
    let mut which = column().w(z(w)).gap(z(18.0)).child(models);
    if !earlier.is_empty() {
        let mut list = column().w(z(w)).gap(z(12.0));
        for (i, m) in earlier.iter().enumerate() {
            if i > 0 {
                list = list.child(hairline(850 + i as i64, w));
            }
            list = list.child(model(&look, m, i + 3, false, w, s));
        }
        which = which.child(column().w(z(w)).gap(z(10.0)).pt(z(8.0)).child(t(crate::words::w("Earlier models on this Mac"), brush(20.0), hue::I12)).child(list));
    }
    let idle = [5u32, 15, 30, 60, 240];
    let idle_label = |m: u32| if m < 60 { format!("{m} min") } else if m == 60 { "1 hour".into() } else { format!("{} hours", m / 60) };
    let idle_at = idle.iter().position(|m| *m == v.idle_minutes).unwrap_or(2);
    let free_after = crate::controls::menu(idle.iter().map(|m| idle_label(*m)).collect(), idle_at, Some(&Icon::Clock.image_at(20.0, cx.scale)), 132.0, move |i, cx| {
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
    out.push(section_wrapped(2, "Where the model is kept", Some(crate::words::w("On this Mac, or in a folder on another drive. Iris moves the model there, and nothing downloads again.")), None, place_section(&look.place, w, s), w, s));
    out.push(section_wrapped(3, "Memory", None, None, memory, w, s));
    out
}

// MARK: - Where the model is kept

/// One line of the section said for VoiceOver too (printed text has no voice of its own).
fn place_words(id: &'static str, words: &str, colour: riso::Rgb8, w: f32) -> gpui::Stateful<Div> {
    div().flex_none().id(id).role(Role::Label).aria_label(words.to_string()).child(para_out(words, caption(), colour, w))
}

/// Where the model is kept: the place and its free room with Change…, a move as it goes with
/// Stop, what's wrong with a drive in the red pen with the way past it, and the way back to
/// this Mac. Download and Delete above wait while a move runs.
fn place_section(p: &crate::live_place::Shown, w: f32, scale: f32) -> Div {
    use crate::controls::{self as ctl, Button};
    use crate::interact::act;
    use crate::live_place::State;
    let mut col = column().w(z(w)).gap(z(12.0));
    if let State::Moving { stopping, total, .. } = &p.state {
        let (stop, sw) = ctl::button(&Button::secondary("Stop").compact().id("place-stop").label("Stop moving the model").enabled(!stopping), scale, act(|_, cx| crate::live_place::stop(cx)));
        col = col.child(setting_row(&p.title(), None, stop, sw, w));
        if *total > 0 && !stopping {
            col = col.child(crate::slip::progress_track(p.fraction(), w, scale));
        }
        return col.child(place_words("place-moving", &p.moving_words().unwrap_or_default(), hue::I10, w));
    }
    let away = matches!(p.state, State::Away { .. });
    let (change, cw) = ctl::button(
        &Button::secondary(if away { "Choose another place…" } else { "Change…" }).compact().id("place-change").label("Change where the model is kept"),
        scale,
        act(|window, cx| crate::live_place::choose(window, cx)),
    );
    col = col.child(setting_row(&p.title(), if away { None } else { p.free.as_deref() }, change, cw, w));
    match &p.state {
        State::Away { drive } => col = col.child(place_words("place-problem", &crate::place::away_sentence(drive), hue::RED_TEXT, w)),
        State::Bad { sentence, .. } => col = col.child(place_words("place-problem", sentence, hue::RED_TEXT, w)),
        State::Good(words) => col = col.child(place_words("place-said", words, hue::I10, w)),
        _ => {}
    }
    if !p.usual {
        let (title, detail, button) = if away {
            (crate::words::w("Keep it on this Mac instead"), crate::words::w("Downloads the model again, to this Mac."), crate::words::w("Use this Mac"))
        } else {
            (crate::words::w("Move back to this Mac"), "Moves the model. Nothing downloads again.", "Move back")
        };
        let (back, bw) = ctl::button(&Button::ghost(button).compact().id("place-back").label(title), scale, act(|window, cx| crate::live_place::move_back(window, cx)));
        col = col.child(hairline(868, w)).child(setting_row(title, Some(detail), back, bw, w));
    }
    col
}

// MARK: - The band

/// Shared printed sky status band (used by Settings › Model & memory and Settings › Updates):
/// ghost word in paper on the sky band (`GhostTicker`), optional action at top-left, and the
/// live garden standing on its bottom edge (`+12 pt` of room under it).
#[allow(clippy::too_many_arguments)]
pub(crate) fn state_band(
    spec: &crate::slip::StatusBandSpec,
    title: &str,
    aria: String,
    stage: Stage,
    progress: f64,
    growth: Option<f64>,
    garden_t: f64,
    action: Option<(&str, &str, crate::interact::Act)>,
    id: &'static str,
    role: Role,
    w: f32,
    scale: f32,
) -> Div {
    let side = garden::SIZE * GARDEN_SCALE;
    let (g, g_side) = garden::garden(stage, progress, growth, garden_t, GARDEN_SCALE * zoom(), scale);
    let g_side = g_side / zoom();
    let pad = garden::PAD * GARDEN_SCALE;
    // The garden's frame is taller than the band, so the ZStack is too, and `.frame(height: 112)`
    // centres it: everything in it rides up by half the difference, on a whole point.
    let lift = ((side - spec.band_h) / 2.0).floor();
    let mut b = sized(w, spec.band_h + 12.0)
        .child(at(crate::slip::status_band_view_with(spec, title, w, garden_t, scale), 0.0, -lift));
    if let Some((label, btn_id, act)) = action {
        let (btn, _) = crate::controls::button(
            &crate::controls::Button::secondary(label).compact().on_sky().id(btn_id),
            scale,
            act,
        );
        b = b.child(at(btn, 14.0, 14.0 - lift));
    }
    let b = b
        .child(at(printed(g_side, g_side, &g), w - 6.0 - side - pad, 22.0 - lift - pad))
        .id(id)
        .role(role)
        .aria_label(aria);
    div().flex_none().child(b)
}

/// The state as a ghost word in paper on the sky band, the command at its top left, the
/// garden standing on its bottom edge (`.offset(y: 22)`), 12 points of room under it.
fn band(look: &Look, w: f32, scale: f32) -> Div {
    let action_title = look.action();
    let action = action_title.as_deref().map(|title| (title, "model-band-action", band_action(look)));
    state_band(
        &MODEL_BAND,
        look.title(),
        format!("{}. {}", look.title(), look.detail()),
        look.stage(),
        look.progress(),
        None,
        look.garden_t,
        action,
        "settings-model-state",
        Role::Image,
        w,
        scale,
    )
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

// MARK: - Which model

/// One model drawn as a horizontal band across `w` (`big` in Settings' current models, more
/// compact under Earlier models): the chip ringed in pink brush when chosen on the left, its
/// name (with the recommended sticker beside it), size, description and actions in the middle,
/// and its measured dots on the right. A click on the card chooses it too.
fn model(look: &Look, offered: &OfferedModel, i: usize, big: bool, w: f32, scale: f32) -> Div {
    use crate::controls::{self as ctl, Button};
    use crate::interact::{self as live, Curve};
    let c = offered.spec;
    let on_disk = offered.on_disk;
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
        figure = figure.child(faded(ring(13 + i as i64, rw, rh, fw / 2.0, fh / 2.0, scale), ring_k));
    } else if preview_k > 0.001 {
        // Soft preview of the chosen ring while pointing at "Use this one" or the drawing itself,
        // lighter than the chosen state so hover never reads as already selected.
        let k = if l.reduce_motion { 1.0 } else { 0.90 + 0.10 * preview_k };
        let preview = with_zoom(zoom() * k, || ring(13 + i as i64, rw, rh, fw / (2.0 * k), fh / (2.0 * k), scale));
        figure = figure.child(faded(preview, 0.45 * preview_k));
    }
    let x_k = l.track(&format!("model-x-{}", c.id), crossed as u8 as f32, Curve::FAST);
    if x_k > 0.001 {
        let (xw, xh) = if first { (114.0, 100.0) } else { (100.0, 88.0) };
        // In from 0.8 of its size and faded (`.scale(0.8).combined(with: .opacity)`).
        let k = if l.reduce_motion { 1.0 } else { 0.8 + 0.2 * x_k };
        let x = with_zoom(zoom() * k, || printed(xw, xh, &crate::toast::dry_brush_x_img(ink::RED, 4 + i as i64, 0.1, 0.0, xw, xh, scale)));
        figure = figure.child(at(faded(x, x_k), (fw - xw * k) / 2.0, (fh - xh * k) / 2.0));
    }

    let pips_w = if wide { 154.0 } else { 0.0 };
    let gap_x = 16.0;
    let mid_w = (w - fw - gap_x - if wide { pips_w + gap_x } else { 0.0 }).max(170.0);

    let name = if big { ink_label(c.name, 12.0, scale).0 } else { t(c.name, body(), hue::I12) };
    let mut title_row = row().gap(z(10.0)).items_center().child(name);
    if c.id == look.recommended {
        title_row = title_row.child(div().flex_none().my(z(-10.0)).child(with_zoom(zoom() * 0.64, || recommended_mark(scale))));
    }
    let (fig, unit) = offered.figure_and_unit();
    let model_size = offered.size();
    let held = look.files_held();
    let fig_el = stacked_figure_sized(&fig, unit, if on_disk { "on disk" } else if look.away().is_some() { "" } else { "to download" }, 21.0, scale);
    let fit_el = system_fit_strip(c.best_for, 800 + i as i64, scale);
    let mut details = column().w(z(mid_w)).gap(z(if big { 4.0 } else { 4.0 }))
        .child(title_row);
    if wide {
        details = details.child(row().gap(z(12.0)).items_center().child(fig_el).child(fit_el));
    } else {
        details = details.child(fig_el).child(fit_el);
    }
    if big {
        details = details.child(mono_paragraph(c.line, caption(), hue::I10, mid_w, 11.0 * MONO_LINE));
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
    // Every button inside the card stops click propagation so clicking Delete / Download / Use
    // never bubbles to the card's `choose` handler (which otherwise switches models even on Cancel).
    let isolate = |id: String, child: gpui::AnyElement| {
        div().flex_none().id(gpui::SharedString::from(id)).on_click(|_, _, cx| cx.stop_propagation()).child(child)
    };
    if !chosen && on_disk {
        let forced = look.previewing.as_deref() == Some(c.id);
        let btn = use_model_button(&use_id, &format!("Use {}", c.name.to_lowercase()), forced, scale, choose.clone());
        buttons = buttons.child(isolate(format!("wrap-use-{}", c.id), btn.into_any_element()));
    } else if !on_disk && !downloading && !loading && !held {
        if chosen {
            let b = Button::primary(format!("Download ({model_size})")).icon("arrow.down").compact().id(dl_id.clone())
                .label(format!("Download {} ({model_size})", c.name.to_lowercase()));
            buttons = buttons.child(isolate(format!("wrap-dl-{}", c.id), ctl::button(&b, scale, live::act(|_, _| crate::brain::load(true))).0));
        } else {
            let forced = look.previewing.as_deref() == Some(c.id);
            let btn = download_model_button(
                &dl_id,
                &format!("Download ({model_size})"),
                &format!("Download {} ({model_size})", c.name.to_lowercase()),
                forced,
                scale,
                download_this,
            );
            buttons = buttons.child(isolate(format!("wrap-dl-{}", c.id), btn.into_any_element()));
        }
    }
    if on_disk && !(chosen && (downloading || loading)) && !held {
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
        let (name_l, size_) = (c.name.to_lowercase(), model_size.clone());
        let ask = live::act(move |window, _| {
            let id = id.clone();
            crate::confirm::ask(window, &format!("Delete the {name_l} model from disk?"),
                &format!("This frees {size_} of disk space, not memory (Iris frees memory by itself when you're not using it). To use it again, download it from this page."),
                "Delete from disk", move |_, _| {
                    crate::live_settings::MOMENT.with(|m| {
                        let mut m = m.borrow_mut();
                        if m.crossing.as_deref() == Some(id.as_str()) {
                            m.crossing = None;
                        }
                    });
                    crate::brain::delete(&id);
                });
        });
        let x = ctl::cross_out("Delete", &format!("delete-{}", c.id), scale, hover, ask);
        // Alone, its X lines up with the words above.
        buttons = buttons.child(div().flex_none().ml(z(if chosen { -6.0 } else { 0.0 }))
            .id(gpui::SharedString::from(format!("settings-delete-{}", c.id)))
            .aria_label(format!("Delete {} from disk", c.name.to_lowercase()))
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(x));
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
        .aria_label(format!("{}, {}. {}", c.name, model_size, c.line)).aria_selected(chosen);
    if l.view.is_some() && !downloading {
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
        let small = Icon::Model.print_rgba(pixels, (off, off + 1), (off + 1, -off));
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
    ring_scaled(seed, w, h, 1.0, cx, cy, scale)
}

/// Same as `ring`, baked once at `(base_w, base_h)` and drawn scaled by `draw_scale` so animated
/// pop/ripple rings hit one cached texture instead of thrashing `riso::PRINTS`.
pub fn ring_scaled(seed: i64, base_w: f32, base_h: f32, draw_scale: f32, cx: f32, cy: f32, scale: f32) -> Div {
    let weight = (base_w.min(base_h) * 0.062).max(2.2);
    let (bw, bh) = ((base_w + 2.0 * weight) / 0.9, (base_h + 2.0 * weight) / 0.9);
    let plate = Plate { w: bw, h: bh, scale };
    let px = riso::cached(format!("settings-model-ring-{seed}-{base_w}-{base_h}"), &plate, || {
        let pts = loop_line(seed, bw, bh, weight);
        let mask = plate.fill(&ribbon(&pts, weight, 0.8, 0.5, true).skia().unwrap());
        riso::print(&plate, ink::PINK, seed + 3, &mask, 1.0)
    });
    let (dw, dh) = (bw * draw_scale, bh * draw_scale);
    at(printed(dw, dh, &px), cx - dw / 2.0, cy - dh / 2.0)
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

/// "Use this one" (only for models already downloaded on disk): the secondary's pale pink brush
/// stroke (`controls::secondary_stroke`), drier and deeper on hover, with a pen right-arrow and a
/// 97% squeeze on press.
pub fn use_model_button(id: &str, aria: &str, forced_hover: bool, scale: f32, act: crate::interact::Act) -> gpui::AnyElement {
    riso_plate_button(id, "Use this one", PlateIcon::ArrowRight, aria, forced_hover, scale, act)
}

/// "Download" (for undownloaded models): the same pale pink stroke with a pen down-arrow, a
/// lighter pass of the single espresso primary on the surface.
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
        PlateIcon::ArrowRight => (17.0, 16.0, 6.0, 16.0),
        PlateIcon::ArrowDown => (16.0, 17.0, 6.0, 10.0),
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
    let draw_face = move |hover: f32, _pressed: f32| {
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
        sized(w, h)
            .child(at(crate::controls::secondary_stroke(w, h, hover, true, scale), 0.0, 0.0))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brain::Engine as BrainEngine;

    fn with_place(engine: BrainEngine, scene: &str) -> Look {
        let mut look = live_state(engine, "best", &["best", "fast"]);
        look.place = crate::live_place::Shown::scene(scene).unwrap();
        look.settle_away();
        look
    }

    #[test]
    fn a_drive_that_is_away_offers_no_download_and_says_which_drive() {
        let look = with_place(BrainEngine::Idle, "away");
        assert_eq!(look.title(), "Something's off");
        assert_eq!(look.detail(), "Iris keeps its model on Samsung T7, which isn't connected. Connect it and Iris carries on.");
        assert_eq!(look.action(), None, "no Download, no Load: the way past it is in the section below");
        assert!(look.files_held());
    }

    #[test]
    fn download_and_delete_wait_while_the_model_moves() {
        assert!(with_place(BrainEngine::Idle, "moving").files_held());
        assert!(!with_place(BrainEngine::Idle, "drive").files_held());
        assert!(!with_place(BrainEngine::Idle, "no-room").files_held());
    }

    fn live_state(engine: BrainEngine, chosen: &str, on_disk: &[&str]) -> Look {
        let models = model_compare::catalog()
            .iter()
            .filter(|c| c.current || on_disk.contains(&c.id))
            .map(|c| crate::brain::ModelInfo {
                id: c.id.to_string(),
                download_size: c.size(),
                download_bytes: c.download_bytes,
                model_bytes: c.model_bytes,
                downloaded: on_disk.contains(&c.id),
                ..Default::default()
            })
            .collect();
        Look::live(&Live {
            engine,
            loading_for: None,
            chosen: chosen.into(),
            models,
            recommended: "best".into(),
            crossing: None,
            garden_t: 1000.0,
            place: crate::live_place::Shown::usual(),
        })
    }

    #[test]
    fn a_long_load_stops_promising_a_few_seconds() {
        let mut look = live_state(BrainEngine::Loading("best".into()), "best", &["best"]);
        look.loading_for = Some(4.0);
        assert_eq!(look.detail(), "Getting ready. A few seconds.");
        look.loading_for = Some(40.0);
        assert_eq!(look.detail(), "Getting ready. The first time can take a minute or two.");
        assert_eq!(look.title(), "Waking up", "which promises nothing");
    }

    #[test]
    fn switching_from_loaded_model_to_undownloaded_shows_not_downloaded() {
        let look = live_state(BrainEngine::Ready("best".into()), "fast", &["best"]);
        assert_eq!(look.engine, Engine::Resting);
        assert!(look.needs_download());
        assert_eq!(look.title(), "Not downloaded");
        assert_eq!(look.action().as_deref(), Some(if crate::keys::is_mac() { "Download (1.2 GB)" } else { "Download (1.4 GB)" }));
        assert!(look.detail().contains("Fast"));
        assert!(look.detail().contains("Download it here"));
    }

    #[test]
    fn idle_undownloaded_tiny_shows_mb_size() {
        let look = live_state(BrainEngine::Idle, "tiny", &[]);
        assert!(look.needs_download());
        assert_eq!(look.title(), "Not downloaded");
        assert_eq!(look.action().as_deref(), Some(if crate::keys::is_mac() { "Download (502 MB)" } else { "Download (518 MB)" }));
        assert!(!look.detail().contains("wakes up on your first check"));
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
        assert_eq!(look.action().as_deref(), Some("Wake Iris up"));
    }

    #[test]
    fn downloading_model_keeps_downloading_state_and_stop_action() {
        let look = live_state(BrainEngine::Downloading { model: "fast".into(), fraction: 0.42 }, "fast", &["best"]);
        assert!(!look.needs_download());
        assert_eq!(look.title(), "Downloading");
        assert_eq!(look.action().as_deref(), Some("Stop download"));
    }

    #[test]
    fn live_brain_byte_sizes_override_static_fallback() {
        let look = Look::live(&Live {
            engine: BrainEngine::Downloading { model: "fast".into(), fraction: 0.5 },
            loading_for: None,
            chosen: "fast".into(),
            models: vec![crate::brain::ModelInfo {
                id: "fast".into(),
                download_size: "2.0 GB".into(),
                download_bytes: 2_000_000_000,
                model_bytes: 1_800_000_000,
                downloaded: false,
                ..Default::default()
            }],
            recommended: "best".into(),
            crossing: None,
            garden_t: 1000.0,
            place: crate::live_place::Shown::usual(),
        });
        assert_eq!(look.chosen_size(), "2.0 GB");
        assert_eq!(look.chosen_downloaded(0.5), "0.9 of 2.0 GB");
    }

    #[test]
    fn unknown_legacy_model_ids_normalize_to_dynamic_recommended() {
        let expected = crate::model_compare::recommended(crate::model_compare::mac_memory_gb());
        for legacy in ["mlx-community/gemma-4-E4B-it-assistant-bf16", "e4b", "e2b"] {
            let look = Look::live(&Live {
                engine: BrainEngine::Idle,
                loading_for: None,
                chosen: legacy.into(),
                models: vec![],
                recommended: legacy.into(),
                crossing: None,
                garden_t: 1000.0,
                place: crate::live_place::Shown::usual(),
            });
            assert_eq!(look.recommended, expected);
            assert_eq!(look.chosen, expected);
        }
    }

    fn other_failure(model: &str) -> BrainEngine {
        BrainEngine::Failed {
            model: model.into(),
            failure: crate::brain::ModelFailure {
                kind: "other".into(),
                sentence: "Couldn't get the model ready. Try again in a moment.".into(),
                can_retry: true,
                ..Default::default()
            },
        }
    }

    #[test]
    fn failure_on_other_model_never_bleeds_into_chosen_model() {
        let look = live_state(other_failure("fast"), "best", &["best"]);
        assert_eq!(look.engine, Engine::Resting);
        assert!(!look.needs_download());
        assert_eq!(look.title(), "Resting");
        assert_eq!(look.action().as_deref(), Some("Wake Iris up"));
        assert!(look.on_disk("best"));
        assert!(!look.on_disk("fast"));
    }

    #[test]
    fn failure_on_chosen_undownloaded_model_offers_download() {
        let look = live_state(other_failure("fast"), "fast", &["best"]);
        assert_eq!(look.title(), "Something's off");
        assert_eq!(look.action().as_deref(), Some(if crate::keys::is_mac() { "Download (1.2 GB)" } else { "Download (1.4 GB)" }));
        assert!(!look.on_disk("fast"));
    }

    #[test]
    fn active_download_or_missing_failure_overrides_stale_on_disk_flag() {
        let downloading = live_state(BrainEngine::Downloading { model: "fast".into(), fraction: 0.7 }, "fast", &["best", "fast"]);
        assert!(!downloading.on_disk("fast"));
        assert_eq!(downloading.title(), "Downloading");

        let missing = live_state(
            BrainEngine::Failed {
                model: "fast".into(),
                failure: crate::brain::ModelFailure {
                    kind: "notDownloaded".into(),
                    sentence: "The model isn't on this Mac yet.".into(),
                    can_retry: false,
                    ..Default::default()
                },
            },
            "fast",
            &["best", "fast"],
        );
        assert!(!missing.on_disk("fast"));
        assert_eq!(missing.action().as_deref(), Some(if crate::keys::is_mac() { "Download (1.2 GB)" } else { "Download (1.4 GB)" }));
    }
}
