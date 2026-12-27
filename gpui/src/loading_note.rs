//! The waking note in the answer panel's bottom left (`Phase::Preparing`): three frayed passes of
//! Iris's sky paint boiling softly at 5.5 fps (`01 · Riso Boil + Arc`) and a continuous looping
//! pink-mug coffee story beside one hand-brushed Caveat Brush line.
//!
//! Nothing here is straight, level or flat: every ink stamps through precomputed Iris riso screen
//! tiles (`sky`, `pink`, `paper`, `ink`), every outline is a swelling hand-pen ribbon (`ribbon`),
//! and every beat handoff (`0→1`, `1→2`, `2→3`, and the seamless loop `3→0`) animates through
//! planned monotone-cubic keyframe arcs with zero opacity jumps — looping smoothly until the model
//! is ready, then playing a calm 150 ms exit dissolve.
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::OnceLock;

use gpui::{Div, ParentElement, Styled};
use tiny_skia::{FillRule, Mask, Path, PathBuilder, Transform};
use unicode_segmentation::UnicodeSegmentation;

use crate::parts::{
    at, brush, brush_box, brush_foot, brush_w, ds_curve, printed, sized,
    turned, word_into,
};
use crate::raster;
use crate::riso::{self, Plate, Rgb8, Rng, hue, ink};

/// Seconds a model loads before Iris stops saying it takes a few. Past this it's a big model, an
/// old disk, or a graphics card meeting Iris for the first time, and nobody can tell how long.
pub const LATE_FROM: f32 = 10.0;

/// How long the model takes, `loading` seconds into it, after "Getting ready": the one line
/// everybody says who has room for a sentence. The later one is the user's own choice of words.
pub fn how_long(loading: Option<f32>) -> &'static str {
    if is_late(loading) { "The first time can take a minute or two." } else { "A few seconds." }
}

/// The words have changed (they do once in a load, never back).
pub fn is_late(loading: Option<f32>) -> bool {
    loading.is_some_and(|s| s >= LATE_FROM)
}

/// What VoiceOver reads for the waking note: never churns across beats, changes once when `late`.
pub fn voiceover(late: bool) -> &'static str {
    if late { "Getting ready. The first time can take a minute or two." } else { "Waking up. One moment." }
}

/// Footer note row height: matches the primary brush button so leaving `Phase::Preparing` never
/// shifts the paper's height.
pub const H: f32 = 32.0;

/// Iris's own sky ink (`meadow_kit::SKY`, shared with the slip and Setup sky plates).
const SKY: Rgb8 = crate::meadow_kit::SKY;
/// Sky paint opacity — lets paper tooth breathe softly behind the pink mug and white kettle.
const SKY_ALPHA: f32 = 0.92;
/// Logical illustration width (constant across all 4 beats so the words stay anchored).
const WIDE: f32 = 50.0;
/// Canvas margins around `WIDE × H`: reaches the paper's left (`-16 pt`), top (`-10 pt`), bottom
/// (`+12 pt`, meeting the update-strip pen line while the paper's `overflow_hidden` clips at 10 pt
/// when no strip is shown) and right (`+18 pt` so the entering pink mug's handle clears the canvas
/// without slicing during `0→1`, passing well below the Caveat Brush words).
const PAD_L: f32 = 16.0;
const PAD_R: f32 = 18.0;
const PAD_T: f32 = 10.0;
const PAD_B: f32 = 12.0;
const PLATE_W: f32 = PAD_L + WIDE + PAD_R;
const PLATE_H: f32 = PAD_T + H + PAD_B;
/// Gap between the illustration and the Caveat Brush line.
const GAP: f32 = 11.0;
/// Preferred Caveat Brush point size and gentle handmade tilt.
const TEXT_SIZE: f32 = 23.0;
const TEXT_TILT: f32 = -1.0;
/// Single handmade lean across all four beats (per-beat leans felt like a jump).
const ART_TILT: f32 = -2.0;
/// Pen stroke width in points.
const PEN: f32 = 1.8;

/// Duration of each story beat (`2.25 s`) and one full 4-beat loop (`9.0 s`).
pub const BEAT_DUR: f32 = 2.25;
pub const CYCLE_DUR: f32 = BEAT_DUR * 4.0;
/// Duration of each planned 10-frame handoff (`0→1`, `1→2`, `2→3`, `3→0`).
const HANDOFF_DUR: f32 = 0.90;
/// Duration of the calm exit dissolve when leaving `Phase::Preparing` into `Phase::Generating`.
pub const EXIT_DUR: f32 = 0.15;

/// The four everyday coffee lines — cycling smoothly with the continuous artwork loop.
const LEADS: [&str; 4] = [
    "waking up. coffee first",
    "kettle's on",
    "filling your mug",
    "first cup after a nap is slow",
];
/// Short form for beat 3 on compact papers (e.g. 440 pt) so a long wait stays at full brush size.
const HONEST: &str = "naps make me slow";
/// Ultra-compact form for beat 3 on narrow papers (e.g. 340 pt) so beat 3 still advances with art.
const HONEST_TINY: &str = "slow start";
/// Narrow / icon-less fallback (280 pt floor).
const WAKING: &str = "waking up";
/// A long load says so beside the kettle, in as many words as a leaning line has room for: any more
/// and its end stands more than 4 points over its start.
const LATE_BEAT: usize = 1;
const LATE_LEAD: &str = "give it a minute or two";
/// Where nothing moves (Reduce Motion, light mode) there's only the first beat to say it on.
const LATE_STILL: &str = "waking up. a minute or two";

type P = [f32; 2];
const TAU: f32 = std::f32::consts::TAU;

fn clamp01(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

fn lerp(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}

/// Sanitizes elapsed wait time against `NaN`, negatives, infinity, or extreme floats (`> 24 h`)
/// that would lose f32 precision or overflow beat-index arithmetic.
pub fn sanitize_t(raw: f32) -> f32 {
    if !raw.is_finite() {
        return if raw.is_infinite() && raw.is_sign_positive() {
            BEAT_DUR * 3.0 + 1.2
        } else {
            0.0
        };
    }
    let t = raw.max(0.0);
    if t > 86_400.0 {
        let rem = t.rem_euclid(CYCLE_DUR);
        if rem.is_finite() { rem + CYCLE_DUR } else { CYCLE_DUR }
    } else {
        t
    }
}

/// Which beat (`0..=3`) is active `t` seconds into the continuous loop (`2.25 s` each, repeating
/// cleanly every `9.0 s`). `still` (Reduce Motion or Light Mode) holds beat 0.
pub fn beat_at(t: f32, still: bool) -> usize {
    if still {
        0
    } else {
        let t = sanitize_t(t);
        ((t / BEAT_DUR).floor() as usize) % 4
    }
}

/// True while the waking note has enough room to show the looping coffee artwork beside words.
fn shows_art(max_w: f32) -> bool {
    resolve_beat(0, max_w).is_some_and(|r| r.with_art)
}

/// True during display-rate transition windows (initial mount `0..0.82 s` and each `0.90 s`
/// choreographed beat handoff `0→1`, `1→2`, `2→3`, `3→0`, or Reduce Motion's `140 ms` fade).
/// Returns `false` during gentle holds so `OpeningView` drops back to its paced waiting tick
/// (or 0 Hz under Reduce Motion / Light Mode).
pub fn transition_active_for(t: f32, still: bool, max_w: f32) -> bool {
    let t = sanitize_t(t);
    if still {
        return t < 0.16;
    }
    if !shows_art(max_w) {
        // 280 pt text-only floor: animate only the initial 0.58 s brush reveal, never later beats.
        return t < 0.60;
    }
    if t < 0.82 {
        return true;
    }
    let cycle_idx = (t / BEAT_DUR).floor() as usize;
    let u = t - cycle_idx as f32 * BEAT_DUR;
    cycle_idx >= 1 && u < HANDOFF_DUR + 0.04
}

/// Next monotonic beat boundary index (`1, 2, 3, 4, ...`) and seconds remaining until it fires,
/// or `None` when `still` is true or a narrow text-only paper never changes after mount. Used by
/// `OpeningView` to schedule exact one-shot wakes so 125 ms / 33 ms paced ticks never cut a swap.
/// Held still, the one thing left to wake for is the words of a long load, at `late_from`.
pub fn time_until_next_beat_for(t: f32, still: bool, max_w: f32, late_from: Option<f32>) -> Option<(usize, f32)> {
    if still {
        let left = late_from? - sanitize_t(t);
        return (left > 0.0).then_some((usize::MAX, left));
    }
    if !shows_art(max_w) {
        return None;
    }
    let t = sanitize_t(t);
    let next_idx = (t / BEAT_DUR).floor() as usize + 1;
    let target = next_idx as f32 * BEAT_DUR;
    Some((next_idx, (target - t).max(0.001)))
}

/// True while the waking note has ongoing micro-motion (5.5 fps sky boil, bean rock, kettle
/// simmer, pouring stream, rising steam) needing the paced waiting tick between handoffs.
pub fn needs_waiting_tick(still: bool) -> bool {
    !still
}

// MARK: - Monotone cubic keyframe tracks (`story.js::track`)

/// Monotone Fritsch-Carlson cubic through planned `(time, value)` keys: passes cleanly through
/// every planned keyframe, never overshoots an undrawn pose, and never stops dead between keys.
fn eval_track(keys: &[(f32, f32)], t: f32) -> f32 {
    let n = keys.len();
    if n == 0 {
        return 0.0;
    }
    if n == 1 || t <= keys[0].0 {
        return keys[0].1;
    }
    if t >= keys[n - 1].0 {
        return keys[n - 1].1;
    }
    let mut i = 0;
    while i + 1 < n - 1 && t > keys[i + 1].0 {
        i += 1;
    }
    let slope = |k: usize| (keys[k + 1].1 - keys[k].1) / (keys[k + 1].0 - keys[k].0).max(1e-6);
    let tangent = |k: usize| {
        if k == 0 || k == n - 1 {
            0.0
        } else {
            let (s0, s1) = (slope(k - 1), slope(k));
            if s0 * s1 <= 0.0 { 0.0 } else { 2.0 * s0 * s1 / (s0 + s1) }
        }
    };
    let h = (keys[i + 1].0 - keys[i].0).max(1e-6);
    let u = (t - keys[i].0) / h;
    let u2 = u * u;
    let u3 = u2 * u;
    (2.0 * u3 - 3.0 * u2 + 1.0) * keys[i].1
        + (u3 - 2.0 * u2 + u) * h * tangent(i)
        + (3.0 * u2 - 2.0 * u3) * keys[i + 1].1
        + (u3 - u2) * h * tangent(i + 1)
}

fn bell(t: f32, a: f32, b: f32, edge: f32) -> f32 {
    clamp01((t - a) / edge) * clamp01((b - t) / edge)
}

// MARK: - Storyboard constants (`01 · Riso Boil + Arc` + seamless `3→0` loop)

#[derive(Clone, Copy)]
struct BeanRest {
    x: f32,
    y: f32,
    len: f32,
    deg: f32,
    seed: i64,
}

const BEANS: [BeanRest; 3] = [
    BeanRest { x: 28.6, y: 8.8, len: 13.4, deg: 52.0, seed: 501 },
    BeanRest { x: 13.8, y: 16.6, len: 20.0, deg: -22.0, seed: 503 },
    BeanRest { x: 38.2, y: 20.6, len: 15.4, deg: -58.0, seed: 506 },
];

const KETTLE_TIP: P = [18.4, -14.6];
const PASSES: [(f32, f32, f32, f32, f32, f32, i64); 3] = [
    (6.2, 1.2, 36.6, 12.4, -0.8, 1.9, 81),
    (0.4, 7.6, 49.0, 14.8, 0.9, 0.9, 91),
    (4.4, 18.0, 36.6, 11.6, 1.0, -0.5, 101),
];

// Beat 0 entry: three beans roll in from the paper's left edge, furthest first.
const ENTER_X: [&[(f32, f32)]; 3] = [
    &[(0.16, -30.0), (0.34, 8.0), (0.52, 29.6), (0.62, 28.6)],
    &[(0.26, -32.0), (0.50, 8.0), (0.64, 14.6), (0.76, 13.8)],
    &[(0.06, -30.0), (0.30, 22.0), (0.46, 39.2), (0.58, 38.2)],
];
const ENTER_Y: [&[(f32, f32)]; 3] = [
    &[(0.16, 20.0), (0.36, 4.0), (0.50, 8.0), (0.56, 9.2), (0.64, 8.8)],
    &[(0.26, 17.6), (0.64, 16.6)],
    &[(0.06, 22.0), (0.20, 14.0), (0.40, 20.8), (0.50, 20.6)],
];
const ENTER_DEG: [&[(f32, f32)]; 3] = [
    &[(0.16, -250.0), (0.52, 62.0), (0.64, 52.0)],
    &[(0.26, -230.0), (0.62, -12.0), (0.78, -22.0)],
    &[(0.06, -400.0), (0.46, -46.0), (0.60, -58.0)],
];

// 0→1 handoff: three beans hop right into the rising pink mug as the kettle glides in from left.
const HOP_X: [&[(f32, f32)]; 3] = [
    &[(0.10, 28.6), (0.20, 28.4), (0.36, 33.6), (0.48, 36.0), (0.54, 36.0)],
    &[(0.20, 13.8), (0.30, 13.2), (0.46, 26.0), (0.60, 35.6), (0.66, 35.8)],
    &[(0.00, 38.2), (0.08, 38.4), (0.24, 38.4), (0.38, 36.4), (0.44, 36.2)],
];
const HOP_Y: [&[(f32, f32)]; 3] = [
    &[(0.10, 8.8), (0.18, 9.8), (0.34, 0.6), (0.47, 17.0), (0.55, 30.0)],
    &[(0.20, 16.6), (0.30, 18.0), (0.46, 1.6), (0.60, 16.0), (0.68, 30.0)],
    &[(0.00, 20.6), (0.08, 21.6), (0.23, 1.4), (0.37, 17.0), (0.45, 30.0)],
];
const HOP_DEG: [&[(f32, f32)]; 3] = [
    &[(0.10, 52.0), (0.20, 46.0), (0.50, 182.0)],
    &[(0.20, -22.0), (0.30, -30.0), (0.62, 184.0)],
    &[(0.00, -58.0), (0.08, -64.0), (0.40, 4.0)],
];
const HOP_K: [&[(f32, f32)]; 3] = [
    &[(0.20, 1.0), (0.48, 0.62)],
    &[(0.30, 1.0), (0.60, 0.46)],
    &[(0.10, 1.0), (0.38, 0.58)],
];
const HOP_SY: [&[(f32, f32)]; 3] = [
    &[(0.10, 1.0), (0.18, 0.90), (0.27, 1.08), (0.36, 1.0)],
    &[(0.20, 1.0), (0.30, 0.88), (0.40, 1.08), (0.50, 1.0)],
    &[(0.00, 1.0), (0.08, 0.88), (0.16, 1.10), (0.25, 1.0)],
];

const MUG_IN_X: &[(f32, f32)] = &[(0.02, 55.0), (0.14, 46.0), (0.28, 37.0), (0.36, 35.7), (0.50, 36.2)];
const MUG_IN_Y: &[(f32, f32)] = &[(0.02, 57.0), (0.14, 37.0), (0.27, 29.2), (0.34, 29.6), (0.44, 29.4)];
const MUG_IN_DEG: &[(f32, f32)] = &[(0.02, 20.0), (0.26, -5.0), (0.38, 4.0), (0.50, 2.0)];
const MUG_IN_SY: &[(f32, f32)] = &[
    (0.20, 1.0), (0.30, 0.95), (0.38, 1.0), (0.42, 0.95), (0.48, 1.0),
    (0.52, 0.96), (0.57, 1.0), (0.64, 0.91), (0.72, 1.03), (0.80, 1.0),
];

const KETTLE_IN_X: &[(f32, f32)] = &[(0.22, -34.0), (0.44, -6.0), (0.62, 13.8), (0.74, 12.3), (0.88, 12.8)];
const KETTLE_IN_Y: &[(f32, f32)] = &[(0.22, 27.4), (0.50, 27.2), (0.66, 28.6), (0.76, 28.4)];
const KETTLE_IN_DEG: &[(f32, f32)] = &[(0.22, -10.0), (0.50, -9.0), (0.66, 3.5), (0.78, -3.4), (0.90, -2.0)];
const KETTLE_IN_SY: &[(f32, f32)] = &[(0.54, 1.0), (0.66, 0.95), (0.78, 1.02), (0.88, 1.0)];

// 1→2 handoff: kettle lifts & smoothly tilts along wrist arc; mug slides beneath spout.
const LIFT_LX: &[(f32, f32)] = &[(0.00, 27.1), (0.12, 26.3), (0.28, 27.2), (0.46, 28.6), (0.60, 29.3), (0.74, 29.0)];
const LIFT_LY: &[(f32, f32)] = &[(0.00, 16.2), (0.10, 13.6), (0.28, 7.8), (0.46, 9.4), (0.60, 11.9), (0.74, 11.4)];
const LIFT_DEG: &[(f32, f32)] = &[
    (0.00, -2.0), (0.10, -5.0), (0.20, 1.0), (0.30, 8.0),
    (0.40, 18.0), (0.50, 26.0), (0.60, 31.0), (0.76, 30.0),
];
const LIFT_K: &[(f32, f32)] = &[(0.04, 0.80), (0.60, 0.68)];

const UNDER_X: &[(f32, f32)] = &[(0.02, 36.2), (0.50, 34.5)];
const UNDER_DEG: &[(f32, f32)] = &[(0.02, 2.0), (0.30, -2.0), (0.62, 1.0)];
const UNDER_OPEN: &[(f32, f32)] = &[(0.10, 0.0), (0.60, 1.0)];
const UNDER_SY: &[(f32, f32)] = &[(0.60, 1.0), (0.70, 0.96), (0.80, 1.01), (0.90, 1.0)];

const POUR_A: &[(f32, f32)] = &[(BEAT_DUR * 3.0 + 0.02, 0.0), (BEAT_DUR * 3.0 + 0.22, 1.0)];
const POUR_B: &[(f32, f32)] = &[(BEAT_DUR * 2.0 + 0.50, 0.0), (BEAT_DUR * 2.0 + 0.70, 1.0)];
const COFFEE_LEVEL: &[(f32, f32)] = &[
    (BEAT_DUR * 2.0 + 0.66, 0.0),
    (BEAT_DUR * 2.0 + 0.90, 0.24),
    (BEAT_DUR * 2.0 + 1.70, 0.74),
    (BEAT_DUR * 3.0 + 0.14, 1.0),
];

// 2→3 handoff: kettle swings out left; pink mug glides to hero center growing continuously.
const KETTLE_OUT_LX: &[(f32, f32)] = &[(0.00, 29.0), (0.10, 28.6), (0.26, 18.0), (0.42, -2.0), (0.56, -24.0)];
const KETTLE_OUT_LY: &[(f32, f32)] = &[(0.00, 11.4), (0.14, 8.4), (0.30, 7.6), (0.56, 11.0)];
const KETTLE_OUT_DEG: &[(f32, f32)] = &[(0.00, 30.0), (0.08, 31.5), (0.22, 14.0), (0.38, -5.0), (0.56, -11.0)];

const HERO_X: &[(f32, f32)] = &[(0.08, 34.5), (0.18, 35.3), (0.36, 28.6), (0.56, 20.7), (0.70, 21.7), (0.84, 21.4)];
const HERO_G: &[(f32, f32)] = &[(0.12, 0.0), (0.36, 0.45), (0.58, 1.04), (0.72, 0.985), (0.84, 1.0)];
const HERO_DEG: &[(f32, f32)] = &[(0.06, 1.0), (0.20, 4.0), (0.38, -5.0), (0.60, 2.6), (0.76, 0.6), (0.88, 1.0)];
const HERO_SY: &[(f32, f32)] = &[(0.10, 1.0), (0.18, 0.95), (0.34, 1.03), (0.58, 0.95), (0.72, 1.015), (0.84, 1.0)];
const HERO_SLOSH: &[(f32, f32)] = &[(0.10, 0.0), (0.26, 1.1), (0.46, -0.6), (0.62, 0.9), (0.76, -0.4), (0.90, 0.0)];

// 3→0 loop handoff (`cycle >= 1`, `u ∈ [0.00, 0.90)`): hero mug gently lifts and dips off the
// bottom paper edge (mirroring 0→1's vertical rise without crossing over the Caveat Brush words)
// while 3 fresh beans roll back in from the left edge.
const HERO_OUT_X: &[(f32, f32)] = &[(0.00, 21.4), (0.12, 22.0), (0.30, 25.0), (0.48, 28.5)];
const HERO_OUT_Y: &[(f32, f32)] = &[(0.00, 29.4), (0.11, 27.6), (0.28, 35.5), (0.48, 65.0)];
const HERO_OUT_DEG: &[(f32, f32)] = &[(0.00, 1.0), (0.11, -3.5), (0.28, 6.0), (0.48, 14.0)];
const HERO_OUT_SY: &[(f32, f32)] = &[(0.00, 1.0), (0.11, 0.95), (0.26, 1.05), (0.48, 1.0)];

// MARK: - Pose evaluation (`01 · Riso Boil + Arc` in a seamless loop)

#[derive(Clone, Copy)]
struct SkyPassPose {
    reveal: f32,
    variant: usize,
    grain: usize,
}

#[derive(Clone, Copy)]
struct BeanPose {
    x: f32,
    y: f32,
    len: f32,
    deg: f32,
    seed: i64,
    k: f32,
    sx: f32,
    sy: f32,
    into: bool,
}

#[derive(Clone, Copy)]
struct MugPose {
    x: f32,
    y: f32,
    deg: f32,
    sx: f32,
    sy: f32,
    g: f32,
    open: f32,
    level: f32,
    slosh: f32,
    rip: f32,
}

#[derive(Clone, Copy)]
struct KettlePose {
    x: f32,
    y: f32,
    deg: f32,
    k: f32,
    sx: f32,
    sy: f32,
    lid: f32,
}

#[derive(Clone, Copy)]
struct StreamPose {
    from: P,
    to: P,
    a: f32,
    b: f32,
    flow: f32,
    w: f32,
}

#[derive(Clone, Copy)]
struct SteamPose {
    x: f32,
    y: f32,
    h: f32,
    idx: usize,
    u: f32,
    w: f32,
    hero: bool,
}

struct Pose {
    boil: f32,
    sky: [SkyPassPose; 3],
    beans: Vec<BeanPose>,
    kettle: Option<KettlePose>,
    mug: Option<MugPose>,
    stream: Option<StreamPose>,
    steam: Vec<SteamPose>,
    /// Word brush wipe: `from` (optional previous beat), `k` ∈ `0..=1`.
    word_from: Option<usize>,
    word_k: f32,
}

/// Rest pose for static snapshots and Reduce Motion / Light Mode: Beat 0 with three espresso beans
/// on the sky brush (no coffee cup yet).
fn rest_pose() -> Pose {
    let sky = [0, 1, 2].map(|_| SkyPassPose { reveal: 1.0, variant: 0, grain: 0 });
    let beans = BEANS
        .iter()
        .map(|b| BeanPose {
            x: b.x,
            y: b.y,
            len: b.len,
            deg: b.deg,
            seed: b.seed,
            k: 1.0,
            sx: 1.0,
            sy: 1.0,
            into: false,
        })
        .collect();
    Pose {
        boil: 0.0,
        sky,
        beans,
        kettle: None,
        mug: None,
        stream: None,
        steam: vec![],
        word_from: None,
        word_k: 1.0,
    }
}

/// Evaluates the full continuous looping `01 · Riso Boil + Arc` pose at elapsed seconds `raw_t`.
fn eval_pose(raw_t: f32) -> Pose {
    let t = sanitize_t(raw_t);
    let cycle = (t / CYCLE_DUR).floor() as usize;
    let lt = t - cycle as f32 * CYCLE_DUR;
    let beat = if lt < BEAT_DUR - 1e-6 {
        0
    } else if lt < BEAT_DUR * 2.0 - 1e-6 {
        1
    } else if lt < BEAT_DUR * 3.0 - 1e-6 {
        2
    } else {
        3
    };
    let u = (lt - beat as f32 * BEAT_DUR).max(0.0);
    let moving = (cycle > 0 || beat > 0) && u < HANDOFF_DUR;
    let boil = [0.0, 1.0, -1.0][(t * 5.5).floor() as usize % 3];

    // Sky Brush: wipes in once on initial mount (`0..0.33 s`), then stays revealed and boils
    // continuously at 5.5 fps across every beat and loop seam.
    let sky = std::array::from_fn(|i| {
        let reveal = if t < 0.35 {
            let k = clamp01((t - i as f32 * 0.045) / 0.24);
            1.0 - (1.0 - k).powi(3)
        } else {
            1.0
        };
        let v = ((t * 5.5 + i as f32 * 0.34).floor() as usize) % 3;
        SkyPassPose { reveal, variant: v, grain: v }
    });

    // Beans: roll in on Beat 0 (from left edge on mount AND on `3→0` loop seam), rock ±5°, then
    // hop into the pink mug on `0→1`.
    let mut beans = Vec::with_capacity(3);
    if beat == 0 || (beat == 1 && u < 0.85) {
        for (i, b) in BEANS.iter().enumerate() {
            let (x, y, deg, k, sy) = if beat == 0 {
                let enter_t = if cycle == 0 { u } else { (u - 0.14).max(0.0) };
                if cycle > 0 && u < 0.14 {
                    continue;
                }
                let (bx, by, bdeg) = if enter_t < 0.82 {
                    (eval_track(ENTER_X[i], enter_t), eval_track(ENTER_Y[i], enter_t), eval_track(ENTER_DEG[i], enter_t))
                } else {
                    (b.x, b.y, b.deg)
                };
                let live_start = if cycle == 0 { 0.75 } else { 0.90 };
                let live = bell(u, live_start, BEAT_DUR, 0.18);
                let rock_deg = live * 5.0 * (t * TAU / 1.5 + i as f32 * 2.1).sin();
                let rock_y = live * 0.35 * (t * TAU / 1.5 + i as f32 * 2.1 + 1.0).sin();
                (bx, by + rock_y, bdeg + rock_deg, 1.0, 1.0)
            } else {
                (
                    eval_track(HOP_X[i], u),
                    eval_track(HOP_Y[i], u),
                    eval_track(HOP_DEG[i], u),
                    eval_track(HOP_K[i], u),
                    eval_track(HOP_SY[i], u),
                )
            };
            if x < -42.0 || x > 300.0 {
                continue;
            }
            let into = beat == 1 && k < 0.86;
            if y < 62.0 && !(into && y > 26.0) {
                beans.push(BeanPose {
                    x,
                    y,
                    len: b.len,
                    deg,
                    seed: b.seed,
                    k,
                    sx: 2.0 - sy,
                    sy,
                    into,
                });
            }
        }
    }

    // Mug: absent on Beat 0 at rest; rises from bottom-right on 0→1; slides under spout on 1→2;
    // grows continuously to hero center on 2→3; dips cleanly off bottom on 3→0 loop seam.
    let mut mug: Option<MugPose> = match beat {
        0 if cycle > 0 && u < 0.50 => {
            let y = eval_track(HERO_OUT_Y, u);
            let sy = eval_track(HERO_OUT_SY, u);
            // Hero mug (`g = 1.0`) is ~20 pt tall above its base; keep painting until the entire
            // top rim clears `H + PAD_B = 44 pt` so it never pops off in one frame.
            (y <= 64.5).then_some(MugPose {
                x: eval_track(HERO_OUT_X, u),
                y,
                deg: eval_track(HERO_OUT_DEG, u),
                sx: 2.0 - sy,
                sy,
                g: 1.0,
                open: 1.0,
                level: 1.0,
                slosh: 0.0,
                rip: 0.0,
            })
        }
        1 => {
            let y = eval_track(MUG_IN_Y, u);
            let sy = eval_track(MUG_IN_SY, u);
            (y <= 56.0).then_some(MugPose {
                x: eval_track(MUG_IN_X, u),
                y,
                deg: eval_track(MUG_IN_DEG, u),
                sx: 2.0 - sy,
                sy,
                g: 0.0,
                open: 0.0,
                level: 0.0,
                slosh: 0.0,
                rip: 0.0,
            })
        }
        2 => {
            let sy = eval_track(UNDER_SY, u);
            let level = eval_track(COFFEE_LEVEL, lt);
            let rip = if level > 0.0 {
                0.2 * (t * 21.0).sin() * (level * 4.0).min(1.0) * clamp01((BEAT_DUR - u) / 0.15)
            } else {
                0.0
            };
            Some(MugPose {
                x: eval_track(UNDER_X, u),
                y: 29.4,
                deg: eval_track(UNDER_DEG, u),
                sx: 2.0 - sy,
                sy,
                g: 0.0,
                open: eval_track(UNDER_OPEN, u),
                level,
                slosh: 0.0,
                rip,
            })
        }
        3 => {
            let sy = eval_track(HERO_SY, u);
            let mut slosh = eval_track(HERO_SLOSH, u);
            if !moving {
                slosh += 0.18 * ((u - HANDOFF_DUR) * 2.4).sin();
            }
            Some(MugPose {
                x: eval_track(HERO_X, u),
                y: 29.4,
                deg: eval_track(HERO_DEG, u),
                sx: 2.0 - sy,
                sy,
                g: eval_track(HERO_G, u),
                open: 1.0,
                level: eval_track(COFFEE_LEVEL, lt),
                slosh,
                rip: 0.0,
            })
        }
        _ => None,
    };
    if let Some(m) = mug
        && (m.x > 300.0 || m.y > 64.5)
    {
        mug = None;
    }

    // Kettle: enters from left on 0→1, simmers on Beat 1, lifts & rotates smoothly on 1→2, pours
    // on Beat 2, swings out left on 2→3.
    let mut kettle: Option<KettlePose> = None;
    let mut spout_lip: Option<P> = None;
    if beat == 1 {
        let kx = eval_track(KETTLE_IN_X, u);
        if kx > -42.0 && kx < 300.0 {
            let boil_k = bell(u, 0.95, BEAT_DUR, 0.35);
            let deg = eval_track(KETTLE_IN_DEG, u) + boil_k * 0.8 * (t * TAU / 1.3).sin();
            let lid = boil_k * 0.55 * (t * TAU / 0.65).sin().max(0.0);
            let sy = eval_track(KETTLE_IN_SY, u);
            kettle = Some(KettlePose {
                x: kx,
                y: eval_track(KETTLE_IN_Y, u),
                deg,
                k: 0.80,
                sx: 2.0 - sy,
                sy,
                lid,
            });
        }
    } else if beat == 2 || (beat == 3 && u < 0.60) {
        let (lx, mut ly, mut deg, k_scale) = if beat == 2 {
            (
                eval_track(LIFT_LX, u),
                eval_track(LIFT_LY, u),
                eval_track(LIFT_DEG, u),
                eval_track(LIFT_K, u),
            )
        } else {
            (
                eval_track(KETTLE_OUT_LX, u),
                eval_track(KETTLE_OUT_LY, u),
                eval_track(KETTLE_OUT_DEG, u),
                0.68,
            )
        };
        if beat == 2 {
            let pour = bell(u, 0.80, BEAT_DUR, 0.25);
            deg += pour * 0.9 * (u * 4.2).sin();
            ly += pour * 0.25 * (u * 3.1).sin();
        }
        if lx > -42.0 && lx < 300.0 {
            let (s, c) = deg.to_radians().sin_cos();
            let x = lx - k_scale * (KETTLE_TIP[0] * c - KETTLE_TIP[1] * s);
            let y = ly - k_scale * (KETTLE_TIP[0] * s + KETTLE_TIP[1] * c);
            spout_lip = Some([lx, ly]);
            kettle = Some(KettlePose { x, y, deg, k: k_scale, sx: 1.0, sy: 1.0, lid: 0.0 });
        }
    }

    // Water stream: grows out of spout lip on 1→2, beads flow down on Beat 2, pinches off on 2→3.
    let pa = eval_track(POUR_A, lt);
    let pb = eval_track(POUR_B, lt);
    let stream = if pb > 0.02 && pa < 0.98
        && let (Some(m), Some(lip)) = (mug, spout_lip)
    {
        let from = if beat == 3 { [29.0, 11.4] } else { lip };
        Some(StreamPose {
            from,
            to: [m.x - 2.7, m.y - 9.3 - m.level * 0.5],
            a: pa,
            b: pb,
            flow: t,
            w: 2.5,
        })
    } else {
        None
    };

    // Steam: rises from kettle spout while simmering (Beat 1 → dissolves cleanly as kettle lifts),
    // and rises behind hero pink mug rim on Beat 3 (finishes cleanly on 3→0 loop seam).
    let mut steam = Vec::new();
    let born = BEAT_DUR + 0.74;
    let p1 = 1.5f32;
    if lt >= born && lt < BEAT_DUR * 2.0 + 0.5 {
        for i in 0..2 {
            let s = lt - born - i as f32 * p1 / 2.0;
            if s < 0.0 {
                continue;
            }
            let rest = s.min(BEAT_DUR * 2.0 - born - i as f32 * p1 / 2.0);
            let v = (rest / p1).rem_euclid(1.0) + (lt - BEAT_DUR * 2.0).max(0.0) * 2.6;
            if v < 1.0 {
                steam.push(SteamPose {
                    x: 27.4 + (i % 2) as f32 * 2.1,
                    y: 14.4,
                    h: [8.4, 7.2][i],
                    idx: i,
                    u: v,
                    w: 2.1,
                    hero: false,
                });
            }
        }
    }
    if beat == 3
        && let Some(m) = mug
    {
        for i in 0..3 {
            let s = u - [0.40, 0.52, 0.46][i];
            if s < 0.0 {
                continue;
            }
            let per = 2.0f32;
            let q = s / per + [0.0, 0.66, 0.33][i] * clamp01(s / 2.6);
            steam.push(SteamPose {
                x: [15.4, 21.2, 27.0][i] + m.x - 21.4,
                y: 14.2,
                h: [10.6, 9.8, 11.0][i],
                idx: i,
                u: q.rem_euclid(1.0),
                w: 2.2,
                hero: true,
            });
        }
    } else if beat == 0 && cycle > 0 && u < 0.42 {
        // Carry Beat 3's steam curls seamlessly across the 9.0 s seam and let them finish rising off.
        for i in 0..3 {
            let end_s = BEAT_DUR - [0.40, 0.52, 0.46][i];
            let per = 2.0f32;
            let end_q = (end_s / per + [0.0, 0.66, 0.33][i] * clamp01(end_s / 2.6)).rem_euclid(1.0);
            let v = end_q + u * 2.2;
            if v < 1.0 {
                steam.push(SteamPose {
                    x: [15.4, 21.2, 27.0][i],
                    y: 14.2,
                    h: [10.6, 9.8, 11.0][i],
                    idx: i,
                    u: v,
                    w: 2.2,
                    hero: true,
                });
            }
        }
    }

    // Words: ragged brush edge passes left-to-right, taking the old line and leaving the new one.
    let (word_from, word_k) = if cycle == 0 && beat == 0 {
        (None, clamp01((t - 0.14) / 0.42))
    } else {
        let wt = (u - 0.12) / 0.46;
        let prev_beat = (beat + 3) % 4;
        (if wt < 1.0 { Some(prev_beat) } else { None }, clamp01(wt))
    };

    Pose {
        boil,
        sky,
        beans,
        kettle,
        mug,
        stream,
        steam,
        word_from,
        word_k,
    }
}

// MARK: - The drawing hand (`art.js` port)

#[cfg(test)]
thread_local! {
    /// Shifts every wobble seed in tests so we can verify many hands, not just the shipped one.
    static HAND: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
}

fn wobble(seed: i64) -> Rng {
    #[cfg(test)]
    let offset = HAND.with(std::cell::Cell::get) * 1009;
    #[cfg(not(test))]
    let offset = 0;
    Rng::new(seed + offset)
}

fn smooth(p: &[P], closed: bool) -> Vec<P> {
    let n = p.len() as i32;
    let get = |i: i32| {
        if closed {
            p[i.rem_euclid(n) as usize]
        } else {
            p[i.clamp(0, n - 1) as usize]
        }
    };
    let mut out = Vec::new();
    for i in 0..if closed { n } else { n - 1 } {
        let (a, b, c, e) = (get(i - 1), get(i), get(i + 1), get(i + 2));
        let steps = ((c[0] - b[0]).hypot(c[1] - b[1]) / 0.45).ceil().clamp(3.0, 24.0) as i32;
        for k in 0..steps {
            let t = k as f32 / steps as f32;
            let f = |j: usize| {
                0.5 * (2.0 * b[j]
                    + (c[j] - a[j]) * t
                    + (2.0 * a[j] - 5.0 * b[j] + 4.0 * c[j] - e[j]) * t * t
                    + (3.0 * b[j] - a[j] - 3.0 * c[j] + e[j]) * t * t * t)
            };
            out.push([f(0), f(1)]);
        }
    }
    if !closed {
        out.push(p[p.len() - 1]);
    }
    out
}

fn walk(c: &[P], closed: bool) -> Vec<(P, P, f32)> {
    let n = c.len();
    let mut d = 0.0;
    (0..n)
        .map(|i| {
            let (a, b) = if closed {
                (c[(i + n - 1) % n], c[(i + 1) % n])
            } else {
                (c[i.saturating_sub(1)], c[(i + 1).min(n - 1)])
            };
            let len = (b[0] - a[0]).hypot(b[1] - a[1]).max(0.001);
            if i > 0 {
                d += (c[i][0] - c[i - 1][0]).hypot(c[i][1] - c[i - 1][1]);
            }
            (c[i], [(b[1] - a[1]) / len, -(b[0] - a[0]) / len], d)
        })
        .collect()
}

/// Hand-drawn outline measured against `ref_scale` so a growing mug keeps ONE continuous hand
/// instead of re-rolling bumps as it grows; `boil` shifts the wobble phase softly.
fn hand(pts: &[P], closed: bool, seed: i64, amp: f32, ref_scale: f32, boil: f32) -> Vec<P> {
    let mut rng = wobble(seed * 13 + 5);
    let p1 = rng.f() * TAU + boil * 0.8;
    let p2 = rng.f() * TAU - boil * 1.1;
    let w = walk(&smooth(pts, closed), closed);
    let total = (w.last().map_or(1.0, |l| l.2) * ref_scale).max(1.0);
    let turns = |every: f32| {
        if closed {
            (total / every).round().max(2.0) * TAU / total
        } else {
            TAU / every
        }
    };
    let (f1, f2) = (turns(10.0 + rng.f() * 3.0), turns(5.2 + rng.f()));
    w.iter()
        .map(|(p, n, d)| {
            let o = amp * ((d * ref_scale * f1 + p1).sin() * 0.58 + (d * ref_scale * f2 + p2).sin() * 0.42);
            [p[0] + n[0] * o, p[1] + n[1] * o]
        })
        .collect()
}

fn poly_into(b: &mut PathBuilder, pts: &[P]) {
    if pts.len() < 3 {
        return;
    }
    b.move_to(pts[0][0], pts[0][1]);
    for q in &pts[1..] {
        b.line_to(q[0], q[1]);
    }
    b.close();
}

fn fill_of(pts: &[P]) -> Path {
    let mut b = PathBuilder::new();
    poly_into(&mut b, pts);
    b.finish().unwrap()
}

fn ribbon(c: &[P], closed: bool, w: f32, seed: i64, lift: (f32, f32), ref_scale: f32) -> Path {
    let mut rng = wobble(seed * 17 + 11);
    let (p1, p2) = (rng.f() * TAU, rng.f() * TAU);
    let steps = walk(c, closed);
    let total = steps.last().map_or(0.1, |l| l.2).max(0.1);
    let half: Vec<f32> = steps
        .iter()
        .map(|(_, _, d0)| {
            let d = d0 * ref_scale;
            let body = 1.0 + 0.13 * (d * 0.42 + p1).sin() + 0.06 * (d * 1.1 + p2).sin();
            let ends = if closed {
                1.0
            } else {
                let (s, e) = ((d0 / (total * 0.22)).min(1.0), ((total - d0) / (total * 0.34)).min(1.0));
                (lift.0 + (1.0 - lift.0) * s).min(lift.1 + (1.0 - lift.1) * e)
            };
            (w / 2.0 * body * ends).max(0.1)
        })
        .collect();
    let mut b = PathBuilder::new();
    for i in 0..steps.len() {
        let (p, r) = (steps[i].0, half[i]);
        let cap: [P; 10] = std::array::from_fn(|k| {
            let a = k as f32 / 10.0 * TAU;
            [p[0] + r * a.cos(), p[1] + r * a.sin()]
        });
        poly_into(&mut b, &cap);
        let j = if i + 1 < steps.len() {
            i + 1
        } else if closed {
            0
        } else {
            break;
        };
        let (q, s) = (steps[j].0, half[j]);
        let len = (q[0] - p[0]).hypot(q[1] - p[1]).max(0.001);
        let n = [(q[1] - p[1]) / len, -(q[0] - p[0]) / len];
        poly_into(
            &mut b,
            &[
                [p[0] + n[0] * r, p[1] + n[1] * r],
                [q[0] + n[0] * s, q[1] + n[1] * s],
                [q[0] - n[0] * s, q[1] - n[1] * s],
                [p[0] - n[0] * r, p[1] - n[1] * r],
            ],
        );
    }
    b.finish().unwrap()
}

// MARK: - Story piece path builders (cached in thread-local map like `art.js`)

#[derive(Clone, Copy, PartialEq, Eq)]
enum InkKind {
    Paper,
    Sky(usize),
    Pink,
    Ink,
}

type Mark = (InkKind, Path);

fn bean_marks(len: f32, seed: i64, k: f32, boil: f32) -> Vec<Mark> {
    thread_local! {
        static CACHE: RefCell<HashMap<(u32, i64, i32, i8), Vec<Mark>>> = RefCell::new(HashMap::new());
    }
    #[cfg(not(test))]
    let key = (len.to_bits(), seed, (k * 100.0).round() as i32, boil.round() as i8);
    #[cfg(not(test))]
    if let Some(hit) = CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return hit;
    }
    let mut r = wobble(seed * 5 + 1);
    let (fat, flat, flip) = (0.03 + r.f() * 0.05, 0.02 + r.f() * 0.03, if seed % 2 == 0 { 1.0 } else { -1.0 });
    let shell: Vec<P> = (0..11)
        .map(|i| {
            let t = i as f32 / 11.0 * TAU;
            let side = if t.cos() * flip > 0.0 { 1.0 + flat } else { 1.0 - flat * 2.0 };
            let q = 1.0 + (r.f() - 0.5) * 0.05;
            [len * 0.385 * t.cos() * side * q * (1.0 + fat * 2.0 * t.sin()), len * 0.5 * t.sin() * q]
        })
        .collect();
    let e = 0.445;
    let crease: Vec<P> = [
        [0.08, -e], [-0.06, -0.31], [-0.1, -0.14], [0.01, 0.03], [0.11, 0.2], [0.06, 0.35], [-0.06, e],
    ]
    .iter()
    .map(|p| [p[0] * len * flip, p[1] * len])
    .collect();
    let marks = vec![
        (InkKind::Ink, fill_of(&hand(&shell, true, seed, 0.2, 1.0, boil))),
        (
            InkKind::Paper,
            ribbon(&smooth(&crease, false), false, (len * 0.135 * k).max(1.8) / k.max(0.2), seed + 1, (0.6, 0.45), 1.0),
        ),
    ];
    #[cfg(not(test))]
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 96 {
            c.clear();
        }
        c.insert(key, marks.clone());
    });
    marks
}

#[derive(Clone)]
struct KettleMarks {
    back: Vec<Mark>,
    knob: Vec<Mark>,
    body: Vec<Mark>,
    seam: Vec<Mark>,
}

fn kettle_marks(k: f32, boil: f32) -> KettleMarks {
    thread_local! {
        static CACHE: RefCell<HashMap<(i32, i8), KettleMarks>> = RefCell::new(HashMap::new());
    }
    #[cfg(not(test))]
    let key = ((k * 100.0).round() as i32, boil.round() as i8);
    #[cfg(not(test))]
    if let Some(hit) = CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return hit;
    }
    let pen = PEN / k.max(0.2);
    let body = |pts: &[P], seed: i64, amp: f32| -> Vec<Mark> {
        let c = hand(pts, true, seed, amp, 1.0, boil);
        vec![(InkKind::Paper, fill_of(&c)), (InkKind::Ink, ribbon(&c, true, pen, seed + 1, (1.0, 1.0), 1.0))]
    };
    let line = |pts: &[P], w: f32, seed: i64| -> Vec<Mark> {
        vec![(InkKind::Ink, ribbon(&hand(pts, false, seed, 0.22, 1.0, boil), false, w, seed + 1, (0.85, 0.7), 1.0))]
    };
    let mut back = line(
        &[[-7.4, -9.8], [-9.6, -15.2], [-6.6, -19.8], [-0.4, -21.4], [6.0, -19.8], [8.6, -15.4], [7.0, -10.0]],
        pen * 1.2,
        545,
    );
    back.extend(body(
        &[[5.0, -8.6], [9.6, -9.8], [12.6, -13.0], [14.6, -16.4], [16.8, -15.8], [18.8, -13.8], [16.0, -9.4], [12.4, -4.6], [6.0, -2.4]],
        547,
        0.1,
    ));
    let knob = vec![(
        InkKind::Ink,
        fill_of(&hand(&[[-2.2, -14.6], [-1.5, -16.8], [0.4, -17.5], [2.1, -16.4], [2.2, -14.4], [0.0, -12.4]], true, 549, 0.08, 1.0, 0.0)),
    )];
    let belly = body(
        &[[-10.6, -0.4], [-4.4, 1.3], [3.4, 0.2], [10.0, -0.7], [11.8, -2.6], [10.8, -7.4], [7.6, -11.2], [2.6, -13.4], [-2.8, -13.5], [-7.8, -11.0], [-11.2, -6.8], [-12.2, -2.2]],
        550,
        0.3,
    );
    let seam = line(
        &[[-7.2, -9.4], [-3.0, -8.0], [2.0, -8.0], [6.8, -9.8]],
        pen * lerp(0.6, 0.78, clamp01((k - 0.68) / 0.12)),
        552,
    );
    let out = KettleMarks { back, knob, body: belly, seam };
    #[cfg(not(test))]
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 64 {
            c.clear();
        }
        c.insert(key, out.clone());
    });
    out
}

const LIP_R: [f32; 10] = [0.0, 0.03, -0.02, 0.04, 0.0, -0.03, 0.02, 0.0, 0.03, -0.02];

struct MugGeo {
    w: f32,
    h: f32,
    t: f32,
    k: f32,
}

impl MugGeo {
    fn new(g: f32, open: f32) -> Self {
        let w = lerp(14.0, 21.0, g);
        let h = lerp(10.2, 14.4, g);
        let t = lerp(lerp(1.9, 2.9, open), 3.5, clamp01(g));
        let k = lerp(0.98, 1.0, g);
        Self { w, h, t, k }
    }

    fn lip(&self, kk: f32, tt: f32, dy: f32) -> Vec<P> {
        LIP_R
            .iter()
            .enumerate()
            .map(|(i, r0)| {
                let q = i as f32 / 10.0 * TAU + 0.2;
                let r = 1.0 + *r0;
                let x = self.w * 0.5 * kk * q.cos() * r;
                [x, -self.h * 0.985 + dy + x * 0.045 + tt * q.sin() * r]
            })
            .collect()
    }
}

#[derive(Clone)]
struct MugMarks {
    back: Vec<Mark>,
    body: Vec<Mark>,
    lip: Vec<Mark>,
    mouth: Path,
}

fn mug_marks(g: f32, open: f32, boil: f32) -> MugMarks {
    thread_local! {
        static CACHE: RefCell<HashMap<(i32, i32, i8), MugMarks>> = RefCell::new(HashMap::new());
    }
    #[cfg(not(test))]
    let key = ((g * 200.0).round() as i32, (open * 50.0).round() as i32, boil.round() as i8);
    #[cfg(not(test))]
    if let Some(hit) = CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return hit;
    }
    let geo = MugGeo::new(g, open);
    let (w, h, t, k) = (geo.w, geo.h, geo.t, geo.k);
    let ref_s = 21.0 / w;
    let gg = clamp01(g);
    let ear_pts: [P; 6] = [
        [0.4 * w, -0.8 * h], [0.6 * w, -0.9 * h], [0.79 * w, -0.74 * h],
        [0.75 * w, -0.46 * h], [0.6 * w, -0.25 * h], [0.38 * w, -0.17 * h],
    ];
    let ear = hand(&ear_pts, false, 633, 0.2, ref_s, boil);
    let mut back = vec![(InkKind::Ink, ribbon(&ear, false, PEN * lerp(1.15, 2.75, gg), 634, (1.0, 1.0), ref_s))];
    if gg > 0.12 {
        let inner = ribbon(&ear, false, PEN * lerp(0.0, 0.95, (gg - 0.12) / 0.88), 634, (1.0, 1.0), ref_s);
        back.push((InkKind::Paper, inner.clone()));
        back.push((InkKind::Pink, inner));
    }
    let belly_pts: [P; 11] = [
        [-0.5 * w, -1.0 * h], [-0.16 * w, -1.18 * h], [0.2 * w, -1.16 * h], [0.5 * w, -0.95 * h],
        [0.52 * w, -0.6 * h], [0.43 * w, -0.24 * h], [0.3 * w, -0.04 * h], [0.05 * w, 0.06 * h],
        [-0.24 * w, -0.02 * h], [-0.43 * w, -0.2 * h], [-0.53 * w, -0.6 * h],
    ];
    let c = hand(&belly_pts, true, 635, 0.34, ref_s, boil);
    let inset: Vec<P> = walk(&c, true)
        .iter()
        .map(|(q, n, _)| {
            let s = 1.7 * (n[0] * 0.85 + n[1] * 0.5).max(0.0).powi(2);
            [q[0] - n[0] * s, q[1] - n[1] * s]
        })
        .collect();
    let body = vec![
        (InkKind::Paper, fill_of(&c)),
        (InkKind::Pink, fill_of(&inset)),
        (InkKind::Ink, ribbon(&c, true, PEN, 636, (1.0, 1.0), ref_s)),
    ];
    let rim = hand(&geo.lip(k, t, 0.0), true, 637, 0.1, ref_s, boil);
    let lip = vec![
        (InkKind::Paper, fill_of(&rim)),
        (InkKind::Ink, ribbon(&rim, true, PEN * lerp(0.85, 0.95, gg), 638, (1.0, 1.0), ref_s)),
    ];
    // Everything above the near edge of the rim: clips hopping beans so they dive INSIDE the mug.
    let mut near: Vec<P> = smooth(&geo.lip(k * 0.94, t * 0.8, 0.0), true)
        .into_iter()
        .filter(|p| p[1] > -h * 0.985 + p[0] * 0.045)
        .collect();
    near.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut mouth_pts = vec![[-90.0, -90.0], [90.0, -90.0]];
    if let (Some(first), Some(last)) = (near.first().copied(), near.last().copied()) {
        mouth_pts.push([90.0, last[1]]);
        mouth_pts.extend(near.into_iter().rev());
        mouth_pts.push([-90.0, first[1]]);
    } else {
        mouth_pts.extend([[90.0, 0.0], [-90.0, 0.0]]);
    }
    let out = MugMarks { back, body, lip, mouth: fill_of(&mouth_pts) };
    #[cfg(not(test))]
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 96 {
            c.clear();
        }
        c.insert(key, out.clone());
    });
    out
}

fn coffee_path(g: f32, open: f32, level: f32, slosh: f32, rip: f32) -> Path {
    let geo = MugGeo::new(g, open);
    let gg = clamp01(g);
    let rx = geo.w * 0.5 * geo.k * lerp(0.93, 0.76, gg);
    let ry = geo.t * lerp(0.86, 0.52, gg);
    let cy = -geo.h * 0.985 + 0.12;
    let bot = ry;
    let far = lerp(bot * 0.62, -ry, level);
    let mut pts = Vec::with_capacity(38);
    for i in 0..=18 {
        let u = -1.0 + i as f32 / 9.0;
        let e = (1.0 - u * u).max(0.0).sqrt();
        let y = (far * (0.35 + 0.65 * e) + slosh * u * (1.0 - level * 0.4) + rip * (u * 5.5).sin()).max(-ry * e);
        pts.push([u * rx, cy + u * rx * 0.045 + y.min(ry * e)]);
    }
    for i in (0..=18).rev() {
        let u = -1.0 + i as f32 / 9.0;
        let e = (1.0 - u * u).max(0.0).sqrt();
        pts.push([u * rx, cy + u * rx * 0.045 + ry * e]);
    }
    fill_of(&pts)
}

fn slice_curve(c: &[P], a: f32, b: f32) -> Vec<P> {
    let w = walk(c, false);
    let total = w.last().map_or(0.0, |l| l.2);
    let at_d = |d: f32| -> P {
        for i in 1..w.len() {
            if w[i].2 >= d {
                let k = (d - w[i - 1].2) / (w[i].2 - w[i - 1].2).max(1e-4);
                return [lerp(w[i - 1].0[0], w[i].0[0], k), lerp(w[i - 1].0[1], w[i].0[1], k)];
            }
        }
        c[c.len() - 1]
    };
    let (s, e) = (a * total, b * total);
    let mut out = vec![at_d(s)];
    for q in &w {
        if q.2 > s + 0.05 && q.2 < e - 0.05 {
            out.push(q.0);
        }
    }
    out.push(at_d(e));
    out
}

fn stream_path(from: P, to: P, a: f32, b: f32, flow: f32, w: f32) -> Path {
    let (x, y) = (from[0], from[1]);
    let (dx, dy) = (to[0] - x, to[1] - y);
    let c = slice_curve(
        &smooth(&[[x - 0.8, y - 0.2], [x + dx * 0.62, y + dy * 0.16], [x + dx * 1.1, y + dy * 0.5], to], false),
        a,
        b,
    );
    let st = walk(&c, false);
    let total = st.last().map_or(0.1, |l| l.2).max(0.1);
    let mut pb = PathBuilder::new();
    let mut dot = |cx: f32, cy: f32, r: f32| {
        let pts: [P; 10] = std::array::from_fn(|k| {
            let ang = k as f32 / 10.0 * TAU;
            [cx + r * ang.cos(), cy + r * ang.sin()]
        });
        poly_into(&mut pb, &pts);
    };
    for (i, &(p, _, d)) in st.iter().enumerate() {
        let s = d + a * 9.0;
        let r = (w / 2.0
            * (1.0 + 0.13 * (s * 1.5 - flow * 15.0).sin() + 0.08 * (s * 2.9 - flow * 23.0).sin())
            * (0.72 + 0.28 * d.min(total - d) / 1.2).min(1.0))
        .max(0.15);
        dot(p[0], p[1], r);
        if i > 0 {
            let q = st[i - 1].0;
            dot((p[0] + q[0]) * 0.5, (p[1] + q[1]) * 0.5, r);
        }
    }
    pb.finish().unwrap()
}

/// One rising steam wisp over its life `u ∈ [0, 1)`: unfurls upward out of its root, lets go,
/// and thins away purely through geometry (zero opacity fade).
fn steam_path(x: f32, y: f32, h: f32, idx: usize, u: f32, w: f32) -> Option<Path> {
    let sway = (h * 0.17).min(1.7) * [1.0, 0.85, 1.1][idx % 3];
    let lean = [0.4, -0.3, 0.9][idx % 3];
    let b = clamp01(u / 0.5);
    let a = clamp01((u - 0.5) / 0.5);
    let hi = b * (2.0 - b);
    let lo = a * a * 0.98;
    if hi - lo < 0.1 {
        return None;
    }
    let pts: Vec<P> = (0..12)
        .map(|i| {
            let t = lerp(lo, hi, i as f32 / 11.0);
            [
                x + lean * t + sway * (0.5 + 0.6 * t) * (t * 5.6 + 2.9 + idx as f32 * 0.6 - u * 3.2).sin(),
                y - h * t * (1.0 + u * 0.16),
            ]
        })
        .collect();
    let width = w * (u * 5.0).min(0.35 + (1.0 - u) * 1.6).min(1.0);
    Some(ribbon(&smooth(&pts, false), false, width, 570 + idx as i64 * 7, (0.8, 0.45), 1.0))
}

/// Frayed dry-brush sky stroke (`v ∈ 0..3` reprints the same brush by the same hand for the 5.5 fps
/// riso boil without ever swapping the overall silhouette).
fn sky_stroke(i: usize, v: usize) -> Path {
    thread_local! {
        static CACHE: RefCell<HashMap<(usize, usize), Path>> = RefCell::new(HashMap::new());
    }
    #[cfg(not(test))]
    if let Some(hit) = CACHE.with(|c| c.borrow().get(&(i, v)).cloned()) {
        return hit;
    }
    let (x, y, w, h, bend, rise, seed) = PASSES[i];
    let mut r = wobble(seed);
    let mut j = wobble(seed * 7 + v as i64 * 131 + 3);
    let mut jig = |amp: f32| if v > 0 { (j.f() - 0.5) * 2.0 * amp } else { 0.0 };
    let il = (w * 0.14).min(2.8);
    let ir = (w * 0.22).min(4.8);
    let bw = (w - il - ir).max(2.0);
    let steps = 20usize;
    let sway = (r.f() - 0.5) * (bw * 0.012).min(0.9);
    let mut top = Vec::with_capacity(steps + 1);
    let mut bot = Vec::with_capacity(steps + 1);
    let (mut jt, mut jb) = (jig(0.3), jig(0.3));
    for s in 0..=steps {
        let t = s as f32 / steps as f32;
        let cx = il + bw * t;
        let cy = h * 0.5 + (t * std::f32::consts::PI).sin() * sway;
        let half = h * 0.42 * (1.08 - 0.24 * t);
        let a = half * (1.0 + (r.f() - 0.5) * 0.22);
        let b = half * (1.0 + (r.f() - 0.5) * 0.22);
        jt = jt * 0.55 + jig(0.34);
        jb = jb * 0.55 + jig(0.34);
        top.push([cx, cy - a + jt]);
        bot.push([cx, cy + b + jb]);
    }
    let mut fray = |from: P, to: P, dir: f32, reach: f32, tips: usize, long: f32| -> Vec<P> {
        (0..=tips * 2)
            .map(|k| {
                let u = k as f32 / (tips * 2) as f32;
                let out = if k % 2 == 1 {
                    reach * (if r.f() < long { 0.85 + r.f() * 0.15 } else { 0.42 + r.f() * 0.48 }) + jig(1.15)
                } else {
                    reach * r.f() * 0.14 + jig(0.4)
                };
                [lerp(from[0], to[0], u) + dir * out.max(-0.4), lerp(from[1], to[1], u)]
            })
            .collect()
    };
    let mut pts = Vec::with_capacity(steps * 2 + 28);
    pts.extend_from_slice(&top);
    pts.extend(fray(top[steps], bot[steps], 1.0, (ir - 0.15).max(0.5), 7, 0.28));
    pts.extend(bot[..steps].iter().rev().copied());
    pts.extend(fray(bot[0], top[0], -1.0, (il - 0.15).max(0.5), 5, 0.15));
    let bent: Vec<P> = pts
        .into_iter()
        .map(|[px, py]| {
            let u = px / w * 2.0 - 1.0;
            [x + px, y + py + bend * (1.0 - u * u) - rise * u]
        })
        .collect();
    let path = fill_of(&bent);
    #[cfg(not(test))]
    CACHE.with(|c| {
        c.borrow_mut().insert((i, v), path.clone());
    });
    path
}

// MARK: - Precomputed riso screen tiles + fast BGRA frame compositor

const TILE_W: usize = 93;
const TILE_H: usize = 72;

struct ScreenTiles {
    paper: Vec<Rgb8>,
    sky: [Vec<Rgb8>; 3],
    pink: Vec<Rgb8>,
    ink: Vec<Rgb8>,
}

fn screen_tiles() -> &'static ScreenTiles {
    static TILES: OnceLock<ScreenTiles> = OnceLock::new();
    TILES.get_or_init(|| {
        let mul = |c: Rgb8| riso::multiply(c, ink::PAPER);
        let tile = |rgb: Rgb8, seed: i64, grid: f64, specks: f64, base: Rgb8| {
            riso::screen_on(TILE_W, TILE_H, rgb, seed, grid, specks, base)
        };
        ScreenTiles {
            paper: tile(ink::PAPER, 37, 0.22, 0.08, hue::I1),
            sky: [
                tile(mul(SKY), 13, 0.6, 0.12, ink::PAPER),
                tile(mul(SKY), 114, 0.6, 0.12, ink::PAPER),
                tile(mul(SKY), 215, 0.6, 0.12, ink::PAPER),
            ],
            pink: tile(mul(ink::PINK), 17, 0.8, 0.3, ink::PAPER),
            ink: tile(mul(ink::INK), 29, 0.25, 0.03, ink::PAPER),
        }
    })
}

/// Fast straight-alpha BGRA frame canvas using precomputed riso screen tiles (one dot per point,
/// nearest-neighbor stretched to device pixels, matching `riso::print_on` with zero noise rebuild).
struct FrameCanvas {
    pw: u32,
    ph: u32,
    scale: f32,
    bgra: Vec<u8>,
    mask_buf: Mask,
}

impl FrameCanvas {
    fn new(w: f32, h: f32, scale: f32) -> Self {
        let plate = Plate { w, h, scale };
        let (pw, ph) = plate.px();
        Self {
            pw,
            ph,
            scale,
            bgra: vec![0u8; (pw * ph * 4) as usize],
            mask_buf: Mask::new(pw, ph).unwrap(),
        }
    }

    fn clear_mask(&mut self) {
        self.mask_buf.data_mut().fill(0);
    }

    /// Stamps `mask` using the precomputed riso screen tile for `kind` at `alpha` (source-over).
    fn stamp_mask(&mut self, kind: InkKind, alpha: f32, clip: Option<&[u8]>) {
        let tiles = screen_tiles();
        let screen: &[Rgb8] = match kind {
            InkKind::Paper => &tiles.paper,
            InkKind::Sky(v) => &tiles.sky[v % 3],
            InkKind::Pink => &tiles.pink,
            InkKind::Ink => &tiles.ink,
        };
        let inv_s = 1.0 / self.scale.max(0.25);
        let (pw, ph) = (self.pw as usize, self.ph as usize);
        let cov = self.mask_buf.data();
        for y in 0..ph {
            let sy = (((y as f32 + 0.5) * inv_s) as usize) % TILE_H;
            let row_tile = sy * TILE_W;
            let row_px = y * pw;
            for x in 0..pw {
                let idx = row_px + x;
                let mut c = cov[idx];
                if c == 0 {
                    continue;
                }
                if let Some(cm) = clip {
                    let m = cm[idx];
                    if m == 0 {
                        continue;
                    }
                    c = ((c as u32 * m as u32 + 127) / 255) as u8;
                    if c == 0 {
                        continue;
                    }
                }
                let ta = (c as f32 / 255.0) * alpha;
                let sx = (((x as f32 + 0.5) * inv_s) as usize) % TILE_W;
                let rgb = screen[row_tile + sx];
                let o = idx * 4;
                let ua = self.bgra[o + 3] as f32 / 255.0;
                if ua <= 0.0 {
                    self.bgra[o] = rgb.2;
                    self.bgra[o + 1] = rgb.1;
                    self.bgra[o + 2] = rgb.0;
                    self.bgra[o + 3] = (ta * 255.0).round() as u8;
                } else if ta >= 0.996 {
                    self.bgra[o] = rgb.2;
                    self.bgra[o + 1] = rgb.1;
                    self.bgra[o + 2] = rgb.0;
                    self.bgra[o + 3] = 255;
                } else {
                    let oa = ta + ua * (1.0 - ta);
                    let inv_oa = 1.0 / oa;
                    let keep = ua * (1.0 - ta);
                    self.bgra[o] = ((rgb.2 as f32 * ta + self.bgra[o] as f32 * keep) * inv_oa).round().clamp(0.0, 255.0) as u8;
                    self.bgra[o + 1] = ((rgb.1 as f32 * ta + self.bgra[o + 1] as f32 * keep) * inv_oa).round().clamp(0.0, 255.0) as u8;
                    self.bgra[o + 2] = ((rgb.0 as f32 * ta + self.bgra[o + 2] as f32 * keep) * inv_oa).round().clamp(0.0, 255.0) as u8;
                    self.bgra[o + 3] = (oa * 255.0).round() as u8;
                }
            }
        }
    }

    fn put(&mut self, kind: InkKind, path: &Path, xf: Transform, alpha: f32, clip: Option<&[u8]>) {
        self.clear_mask();
        self.mask_buf.fill_path(path, FillRule::Winding, true, xf);
        self.stamp_mask(kind, alpha, clip);
    }

    /// Stamps `path` with flat `rgb` ink (matching `parts::word_into`) so wiped Caveat Brush text
    /// matches held Caveat Brush text pixel-for-pixel with zero grain shift across `k = 0..1`.
    fn put_flat(&mut self, rgb: Rgb8, path: &Path, xf: Transform, alpha: f32, clip: Option<&[u8]>) {
        self.clear_mask();
        self.mask_buf.fill_path(path, FillRule::Winding, true, xf);
        let (pw, ph) = (self.pw as usize, self.ph as usize);
        let cov = self.mask_buf.data();
        for idx in 0..(pw * ph) {
            let mut c = cov[idx];
            if c == 0 {
                continue;
            }
            if let Some(cm) = clip {
                let m = cm[idx];
                if m == 0 {
                    continue;
                }
                c = ((c as u32 * m as u32 + 127) / 255) as u8;
                if c == 0 {
                    continue;
                }
            }
            let ta = (c as f32 / 255.0) * alpha;
            let o = idx * 4;
            let ua = self.bgra[o + 3] as f32 / 255.0;
            if ua <= 0.0 {
                self.bgra[o] = rgb.2;
                self.bgra[o + 1] = rgb.1;
                self.bgra[o + 2] = rgb.0;
                self.bgra[o + 3] = (ta * 255.0).round() as u8;
            } else if ta >= 0.996 {
                self.bgra[o] = rgb.2;
                self.bgra[o + 1] = rgb.1;
                self.bgra[o + 2] = rgb.0;
                self.bgra[o + 3] = 255;
            } else {
                let oa = ta + ua * (1.0 - ta);
                let inv_oa = 1.0 / oa;
                let keep = ua * (1.0 - ta);
                self.bgra[o] = ((rgb.2 as f32 * ta + self.bgra[o] as f32 * keep) * inv_oa).round().clamp(0.0, 255.0) as u8;
                self.bgra[o + 1] = ((rgb.1 as f32 * ta + self.bgra[o + 1] as f32 * keep) * inv_oa).round().clamp(0.0, 255.0) as u8;
                self.bgra[o + 2] = ((rgb.0 as f32 * ta + self.bgra[o + 2] as f32 * keep) * inv_oa).round().clamp(0.0, 255.0) as u8;
                self.bgra[o + 3] = (oa * 255.0).round() as u8;
            }
        }
    }

    fn draw_marks(&mut self, marks: &[Mark], xf: Transform, clip: Option<&[u8]>) {
        for (kind, path) in marks {
            self.put(*kind, path, xf, 1.0, clip);
        }
    }

    fn make_clip_mask(&self, path: &Path, xf: Transform) -> Vec<u8> {
        let mut m = Mask::new(self.pw, self.ph).unwrap();
        m.fill_path(path, FillRule::Winding, true, xf);
        m.data().to_vec()
    }
}

fn stand_xf(x: f32, y: f32, deg: f32, sx: f32, sy: f32) -> Transform {
    Transform::from_translate(x, y)
        .pre_concat(Transform::from_rotate(deg))
        .pre_scale(sx, sy)
}

fn render_art_bgra(pose: &Pose, scale: f32) -> Vec<u8> {
    let mut fc = FrameCanvas::new(PLATE_W, PLATE_H, scale);
    let base = Transform::from_scale(scale, scale)
        .pre_translate(PAD_L, PAD_T)
        .pre_concat(Transform::from_rotate_at(ART_TILT, 25.0, 16.0));

    // Layer 0: Sky Brush (3 frayed passes, ragged clip reveal on initial mount, 5.5 fps riso boil).
    for (i, q) in pose.sky.iter().enumerate() {
        if q.reveal < 0.01 {
            continue;
        }
        let st = sky_stroke(i, q.variant);
        if q.reveal > 0.995 {
            fc.put(InkKind::Sky(q.grain), &st, base, SKY_ALPHA, None);
        } else {
            let (x, y, sw, sh, _, _, _) = PASSES[i];
            let e = x - 4.0 + (sw + 10.0) * q.reveal;
            let mut r = Rng::new(700 + i as i64);
            let mut poly = Vec::with_capacity(15);
            poly.push([x - 6.0, y - 4.0]);
            for n in 0..13 {
                let off = if n % 2 == 1 { 3.4 } else { -1.0 } * (0.5 + r.f());
                poly.push([e + off, y - 4.0 + (sh + 8.0) * n as f32 / 12.0]);
            }
            poly.push([x - 6.0, y + sh + 4.0]);
            let clip = fc.make_clip_mask(&fill_of(&poly), base);
            fc.put(InkKind::Sky(q.grain), &st, base, SKY_ALPHA, Some(&clip));
        }
    }

    // Layer 1: Kettle spout steam (behind kettle).
    for q in pose.steam.iter().filter(|s| !s.hero) {
        if let Some(p) = steam_path(q.x, q.y, q.h, q.idx, q.u, q.w) {
            fc.put(InkKind::Paper, &p, base, 1.0, None);
        }
    }

    // Layer 2: Kettle (one drawing the whole way, lid lifts when simmering).
    if let Some(k) = pose.kettle {
        let kxf = base.pre_concat(stand_xf(k.x, k.y, k.deg, k.k * k.sx, k.k * k.sy));
        let km = kettle_marks(k.k, pose.boil);
        fc.draw_marks(&km.back, kxf, None);
        let knob_xf = kxf.pre_translate(0.0, -k.lid / k.k.max(0.2));
        fc.draw_marks(&km.knob, knob_xf, None);
        fc.draw_marks(&km.body, kxf, None);
        fc.draw_marks(&km.seam, kxf, None);
    }

    // Layer 3: Hero mug steam (behind hero mug rim so wisps never grey out the espresso outline).
    for q in pose.steam.iter().filter(|s| s.hero) {
        if let Some(p) = steam_path(q.x, q.y, q.h, q.idx, q.u, q.w) {
            fc.put(InkKind::Paper, &p, base, 1.0, None);
        }
    }

    // Layer 4: Continuous growing Pink Mug + rising espresso coffee oval.
    let mut mug_mouth_clip: Option<Vec<u8>> = None;
    if let Some(m) = pose.mug {
        let mxf = base.pre_concat(stand_xf(m.x, m.y, m.deg, m.sx, m.sy));
        let mm = mug_marks(m.g, m.open, pose.boil);
        fc.draw_marks(&mm.back, mxf, None);
        fc.draw_marks(&mm.body, mxf, None);
        fc.draw_marks(&mm.lip, mxf, None);
        if m.level > 0.01 {
            let cp = coffee_path(m.g, m.open, m.level, m.slosh, m.rip);
            fc.put(InkKind::Ink, &cp, mxf, 1.0, None);
        }
        if pose.beans.iter().any(|b| b.into) {
            mug_mouth_clip = Some(fc.make_clip_mask(&mm.mouth, mxf));
        }
    }

    // Layer 5: Pouring water stream (beads traveling down the arc).
    if let Some(st) = pose.stream {
        let sp = stream_path(st.from, st.to, st.a, st.b, st.flow, st.w);
        fc.put(InkKind::Paper, &sp, base, 1.0, None);
    }

    // Layer 6: Beans (clipped by mug's near lip when hopping inside the mug).
    for b in &pose.beans {
        let bxf = base.pre_concat(stand_xf(b.x, b.y, b.deg, b.k * b.sx, b.k * b.sy));
        let bm = bean_marks(b.len, b.seed, b.k, pose.boil);
        let clip = if b.into { mug_mouth_clip.as_deref() } else { None };
        fc.draw_marks(&bm, bxf, clip);
    }

    fc.bgra
}

fn build_art(t: Option<f32>, still: bool, scale: f32) -> (Div, Pose) {
    let animate = !still && t.is_some();
    let pose = if animate { eval_pose(t.unwrap()) } else { rest_pose() };
    let plate = Plate { w: PLATE_W, h: PLATE_H, scale };
    let (pw, ph) = plate.px();
    let img = if animate {
        riso::frame_image_bgra(pw, ph, render_art_bgra(&pose, scale))
    } else {
        riso::cached_bgra("waking-rest-b0".to_string(), &plate, || render_art_bgra(&pose, scale))
    };
    let stage = sized(WIDE, H).child(at(printed(plate.w, plate.h, &img), -PAD_L, -PAD_T));
    (stage, pose)
}

// MARK: - Words & ragged-brush left-to-right transition wipe

#[derive(Clone, Debug, PartialEq)]
struct Resolved {
    beat: usize,
    with_art: bool,
    words: String,
    size: f32,
    text_w: f32,
}

impl Resolved {
    fn total_w(&self) -> f32 {
        if self.with_art { WIDE + GAP + self.text_w } else { self.text_w }
    }
}

fn fit_line(words: &str, size: f32, floor: f32, room: f32) -> Option<(f32, f32)> {
    let mut s = size;
    while s >= floor {
        let w = brush_w(words, s);
        if w <= room {
            return Some((s, w));
        }
        s -= 1.0;
    }
    None
}

fn cut_brush_fit(s: &str, size: f32, max_w: f32) -> (String, f32) {
    let full_w = brush_w(s, size);
    if full_w <= max_w {
        return (s.to_string(), full_w);
    }
    let graphemes: Vec<&str> = s.graphemes(true).collect();
    let mut best = String::from("…");
    let mut best_w = brush_w(&best, size);
    for n in 1..=graphemes.len() {
        let prefix: String = graphemes[..n].concat();
        let cand = format!("{}…", prefix.trim_end());
        let cw = brush_w(&cand, size);
        if cw <= max_w {
            best = cand;
            best_w = cw;
        } else {
            break;
        }
    }
    (best, best_w.min(max_w))
}

fn resolve_beat(beat: usize, max_w: f32) -> Option<Resolved> {
    if !max_w.is_finite() || max_w < 16.0 {
        return None;
    }
    let beat = beat.min(3);
    let room = max_w - WIDE - GAP;
    let lead = LEADS[beat];
    let found = fit_line(lead, TEXT_SIZE, 21.0, room)
        .map(|(size, text_w)| (lead, size, text_w))
        .or_else(|| {
            if beat == 3 {
                fit_line(HONEST, TEXT_SIZE, 17.0, room)
                    .map(|(size, text_w)| (HONEST, size, text_w))
                    .or_else(|| fit_line(HONEST_TINY, 22.0, 16.0, room).map(|(size, text_w)| (HONEST_TINY, size, text_w)))
            } else {
                None
            }
        })
        .or_else(|| {
            if beat == 0 {
                fit_line(WAKING, TEXT_SIZE, 15.0, room).map(|(size, text_w)| (WAKING, size, text_w))
            } else {
                None
            }
        });
    match found {
        Some((words, size, text_w)) => Some(Resolved {
            beat,
            with_art: true,
            words: words.to_string(),
            size,
            text_w,
        }),
        None if beat > 0 => resolve_beat(beat - 1, max_w),
        None => {
            if let Some((size, text_w)) = fit_line(WAKING, 22.0, 14.0, max_w) {
                Some(Resolved {
                    beat: 0,
                    with_art: false,
                    words: WAKING.to_string(),
                    size,
                    text_w,
                })
            } else {
                let (words, text_w) = cut_brush_fit(WAKING, 14.0, max_w);
                Some(Resolved {
                    beat: 0,
                    with_art: false,
                    words,
                    size: 14.0,
                    text_w,
                })
            }
        }
    }
}

/// The words of the `nth` beat since the note came up, or of the one beat there is held `still`, `t`
/// seconds in. From `late_from` on (a load that has gone on for `LATE_FROM`) one of them says the wait
/// can be long: from the next beat that begins, so no line ever changes while it's being read.
fn resolve_nth(nth: usize, t: f32, still: bool, late_from: Option<f32>, max_w: f32) -> Option<Resolved> {
    let began = if still { t } else { nth as f32 * BEAT_DUR };
    let beat = beat_at(began, still);
    if late_from.is_some_and(|l| began >= l) && (still || beat == LATE_BEAT) {
        let words = if still { LATE_STILL } else { LATE_LEAD };
        if let Some((size, text_w)) = fit_line(words, TEXT_SIZE, 17.0, max_w - WIDE - GAP) {
            return Some(Resolved { beat, with_art: true, words: words.to_string(), size, text_w });
        }
    }
    resolve_beat(beat, max_w)
}

/// Where the words stand in the row, down from its top.
fn stands(size: f32) -> f32 {
    H / 2.0 + brush_foot(size)
}

fn brushed_word(words: &str, size: f32, scale: f32) -> Div {
    let s = words.to_string();
    turned(
        format!("waking-txt-{words}-{size:.1}"),
        brush_w(words, size),
        H,
        8.0,
        TEXT_TILT,
        scale,
        move |sheet| word_into(sheet, brush(size), &s, brush_box(&s, size).0, stands(size), hue::I12),
    )
}

/// Ragged-brush left-to-right transition between two Caveat Brush lines (`story.js::paintWords`),
/// wiping away `from` and revealing `to` along a hand-brushed jagged edge.
fn wiped_word(from: Option<&Resolved>, to: &Resolved, k: f32, scale: f32) -> Div {
    let pad = 8.0;
    let w = to.text_w.max(from.map_or(0.0, |f| f.text_w));
    let plate = Plate { w: w + 2.0 * pad, h: H + 2.0 * pad, scale };
    let (pw, ph) = plate.px();
    let mut fc = FrameCanvas::new(plate.w, plate.h, scale);
    let base = Transform::from_scale(scale, scale).pre_translate(pad, pad);

    let full = w + 22.0;
    let ease = if k < 0.5 { 2.0 * k * k } else { 1.0 - 2.0 * (1.0 - k).powi(2) };
    let e = -10.0 + full * ease;
    let mut r = Rng::new(77);
    let edge: Vec<P> = (0..11)
        .map(|i| {
            let off = if i % 2 == 1 { 4.0 } else { -1.5 } * (0.4 + r.f());
            [e + off - i as f32 * 0.5, -8.0 + i as f32 * 4.8]
        })
        .collect();

    // Incoming line clipped to the left of the ragged brush edge.
    let mut to_poly = vec![[-30.0, -8.0]];
    to_poly.extend_from_slice(&edge);
    to_poly.push([-30.0, 40.0]);
    let to_clip = fc.make_clip_mask(&fill_of(&to_poly), base);
    let to_ts = brush(to.size);
    if let Some(p) = raster::text_path(to_ts.bytes, to_ts.size, &to.words, brush_box(&to.words, to.size).0, stands(to.size), 0.0) {
        let xf = base.pre_concat(Transform::from_rotate_at(TEXT_TILT, to.text_w / 2.0, H / 2.0));
        fc.put_flat(hue::I12, &p, xf, 1.0, Some(&to_clip));
    }

    // Outgoing line clipped to the right of `edge + 9 pt` so a crisp narrow paper breath separates them.
    if let Some(f) = from {
        let right = w + 40.0;
        let mut from_poly = vec![[right, -8.0]];
        from_poly.extend(edge.iter().map(|q| [q[0] + 9.0, q[1]]));
        from_poly.push([right, 40.0]);
        let from_clip = fc.make_clip_mask(&fill_of(&from_poly), base);
        let f_ts = brush(f.size);
        if let Some(p) = raster::text_path(f_ts.bytes, f_ts.size, &f.words, brush_box(&f.words, f.size).0, stands(f.size), 0.0) {
            let xf = base.pre_concat(Transform::from_rotate_at(TEXT_TILT, f.text_w / 2.0, H / 2.0));
            fc.put_flat(hue::I12, &p, xf, 1.0, Some(&from_clip));
        }
    }

    let img = riso::frame_image_bgra(pw, ph, fc.bgra);
    sized(w, H).child(at(printed(plate.w, plate.h, &img), -pad, -pad))
}

/// Builds the animated waking note for the footer's bottom left (`Note::Waking`).
///
/// - `t`: seconds since entering `Phase::Preparing` (plays continuously in a seamless 9.0 s loop),
///   or `None` for a static snapshot at Beat 0 (three beans on the Sky Brush, no mug).
/// - `still`: `true` under Reduce Motion or Light Mode (holds Beat 0 with zero travel; gentle
///   `140 ms` opacity fade on live mount).
/// - `late_from`: when, on the same clock, the model will have been loading for `LATE_FROM`.
/// - `max_w`: available horizontal width in points.
pub fn note(t: Option<f32>, still: bool, late_from: Option<f32>, max_w: f32, scale: f32) -> (Div, f32) {
    let animate = !still && t.is_some();
    let t_val = t.map(sanitize_t).unwrap_or(0.0);
    let nth = (t_val / BEAT_DUR).floor() as usize;
    let Some(cur) = resolve_nth(nth, t_val, !animate, late_from, max_w) else {
        return (sized(0.0, H), 0.0);
    };

    let (art_div, pose) = if cur.with_art {
        let (d, p) = build_art(t, still, scale);
        (Some(d), p)
    } else {
        (None, if animate { eval_pose(t_val) } else { rest_pose() })
    };

    let prev_res = pose.word_from.and_then(|_| resolve_nth(nth.checked_sub(1)?, t_val, false, late_from, max_w));
    let word_changed = prev_res.as_ref().is_none_or(|p| p.words != cur.words || p.with_art != cur.with_art);
    let wiping = animate && pose.word_k < 0.996 && word_changed;
    let box_w = if wiping {
        prev_res.as_ref().map_or(cur.total_w(), |p| p.total_w().max(cur.total_w())).min(max_w)
    } else {
        cur.total_w().min(max_w)
    };

    let mut root = sized(box_w, H);
    if let Some(art) = art_div {
        root = root.child(at(art, 0.0, 0.0));
    }

    let text_x = if cur.with_art { WIDE + GAP } else { 0.0 };
    if wiping {
        if pose.word_k <= 0.004 {
            if let Some(p) = &prev_res {
                root = root.child(at(brushed_word(&p.words, p.size, scale), text_x, 0.0));
            }
        } else {
            root = root.child(at(wiped_word(prev_res.as_ref(), &cur, pose.word_k, scale), text_x, 0.0));
        }
    } else {
        root = root.child(at(brushed_word(&cur.words, cur.size, scale), text_x, 0.0));
    }

    // Reduce Motion / Light Mode: gentle 140 ms opacity-only fade on live mount, zero travel.
    if still && t.is_some() && t_val < 0.14 {
        let fade = ds_curve((t_val / 0.14).clamp(0.0, 1.0));
        root = root.opacity(fade);
    }

    (root, box_w)
}

/// Calm exit dissolve (`150 ms`) when leaving `Phase::Preparing` into `Phase::Generating(_)`.
/// Freezes the exact visual pose at `frozen_t` so fast or slow wakeups never snap before dissolving.
/// Opacity fades linearly while the 2 pt upward lift uses strong ease-out.
pub fn exit_note(frozen_t: f32, exit_elapsed: f32, still: bool, late_from: Option<f32>, max_w: f32, scale: f32) -> Option<(Div, f32)> {
    let e = sanitize_t(exit_elapsed);
    if e >= EXIT_DUR {
        return None;
    }
    let frac = (e / EXIT_DUR).clamp(0.0, 1.0);
    let alpha = 1.0 - frac;
    if alpha <= 0.004 {
        return None;
    }
    let (inner, w) = note(Some(sanitize_t(frozen_t)), still, late_from, max_w, scale);
    if w <= 0.0 {
        return None;
    }
    let dy = if still { 0.0 } else { -2.0 * ds_curve(frac) };
    let wrapped = sized(w, H).child(at(inner, 0.0, dy).opacity(alpha));
    Some((wrapped, w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beats_loop_continuously_and_hold_under_still() {
        for (t, b) in [
            (-5.0, 0),
            (f32::NAN, 0),
            (0.0, 0),
            (2.24, 0),
            (2.25, 1),
            (4.50, 2),
            (6.75, 3),
            (9.00, 0),
            (11.25, 1),
            (13.50, 2),
            (15.75, 3),
            (18.00, 0),
        ] {
            assert_eq!(beat_at(t, false), b, "t={t}");
        }
        assert_eq!(beat_at(600.0, true), 0);
        assert_eq!(beat_at(f32::INFINITY, true), 0);
    }

    #[test]
    fn beat0_has_beans_only_and_loop_seam_is_continuous() {
        let rest = rest_pose();
        assert_eq!(rest.beans.len(), 3);
        assert!(rest.mug.is_none(), "Beat 0 must show coffee beans only, no mug");
        assert!(rest.kettle.is_none());

        // Loop seam continuity: 8.999 s (end of Beat 3) -> 9.001 s (start of 3->0 handoff).
        let before = eval_pose(CYCLE_DUR - 0.001);
        let after = eval_pose(CYCLE_DUR + 0.001);
        let (m0, m1) = (before.mug.expect("mug at end of beat 3"), after.mug.expect("mug at start of 3->0"));
        assert!((m0.x - m1.x).abs() < 0.2, "mug x jumped across loop seam: {} -> {}", m0.x, m1.x);
        assert!((m0.y - m1.y).abs() < 0.2, "mug y jumped across loop seam: {} -> {}", m0.y, m1.y);
        assert!((m0.g - m1.g).abs() < 0.05, "mug size jumped across loop seam");
        // Sky stays 100% revealed across loop seam (never re-wipes on cycle >= 1).
        for s in after.sky {
            assert_eq!(s.reveal, 1.0);
        }
    }

    #[test]
    fn transition_windows_and_looping_beat_timers_are_bounded() {
        let wide = 431.0;
        assert!(transition_active_for(0.0, false, wide));
        assert!(transition_active_for(0.50, false, wide));
        assert!(!transition_active_for(1.20, false, wide));
        assert!(transition_active_for(2.30, false, wide));
        assert!(!transition_active_for(3.50, false, wide));
        assert!(transition_active_for(9.10, false, wide), "3->0 loop handoff must be active");
        assert!(!transition_active_for(10.20, false, wide));
        assert!(transition_active_for(0.05, true, wide));
        assert!(!transition_active_for(0.20, true, wide));
        assert!(!transition_active_for(2.30, true, wide));

        // 280 pt text-only floor (~91 pt room) never schedules looping beat timers.
        assert!(!transition_active_for(2.30, false, 91.0));
        assert!(time_until_next_beat_for(0.5, false, 91.0, None).is_none());

        // Looping monotonic boundary indices across multiple cycles.
        let (b1, d1) = time_until_next_beat_for(0.0, false, wide, None).unwrap();
        assert_eq!(b1, 1);
        assert!((d1 - BEAT_DUR).abs() < 1e-4);
        let (b4, d4) = time_until_next_beat_for(8.90, false, wide, None).unwrap();
        assert_eq!(b4, 4);
        assert!((d4 - 0.10).abs() < 1e-4);
        let (b5, d5) = time_until_next_beat_for(9.05, false, wide, None).unwrap();
        assert_eq!(b5, 5);
        assert!((d5 - (BEAT_DUR - 0.05)).abs() < 1e-4);
        assert!(time_until_next_beat_for(0.5, true, wide, None).is_none());
    }

    fn words(t: f32, still: bool, late_from: Option<f32>, max_w: f32) -> String {
        resolve_nth((t / BEAT_DUR).floor() as usize, t, still, late_from, max_w).unwrap().words
    }

    /// "A few seconds" for the first ten, and then nothing that a load of a minute and a half makes
    /// untrue (55 and 80 seconds were measured on a real card's first starts).
    #[test]
    fn the_words_change_once_ten_seconds_in() {
        for s in [None, Some(0.0), Some(9.9)] {
            assert_eq!(how_long(s), "A few seconds.", "{s:?}");
        }
        for s in [10.0, 55.0, 80.0, 600.0] {
            assert_eq!(how_long(Some(s)), "The first time can take a minute or two.", "{s}");
        }
        assert!(voiceover(true).ends_with(how_long(Some(LATE_FROM))), "VoiceOver hears what the page says");
    }

    /// The note says so on the kettle's line, and only from a beat that begins late: a line that
    /// changed while it's up would jump.
    #[test]
    fn a_long_load_is_said_where_a_line_changes_anyway() {
        let wide = 431.0;
        let late = Some(LATE_FROM);
        for step in 0..1200 {
            let t = step as f32 * 0.05;
            let beat = (t / BEAT_DUR).floor();
            assert_eq!(words(t, false, late, wide), words(beat * BEAT_DUR + 0.01, false, late, wide), "the line changed under the reader at {t}");
        }
        assert_eq!(words(3.0, false, late, wide), LEADS[1], "the first kettle, 3 s in");
        assert_eq!(words(11.3, false, late, wide), LATE_LEAD, "the next one, just past ten");
        // The change falls inside the kettle's beat: that line stays, and the next round says it.
        assert_eq!(words(12.0, false, Some(11.5), wide), LEADS[1]);
        assert_eq!(words(20.5, false, Some(11.5), wide), LATE_LEAD);
        // Opened long after the load began: said in the first round.
        assert_eq!(words(2.3, false, Some(-40.0), wide), LATE_LEAD);
        // Never timed (a snapshot): as it always was.
        assert_eq!(words(30.0, false, None, wide), words(3.0, false, None, wide));
    }

    /// Reduce Motion and light mode hold the first line, so that one changes, on time, by a wake of
    /// its own: nothing else redraws there.
    #[test]
    fn held_still_the_one_line_changes_and_wakes_for_it() {
        let late = Some(LATE_FROM);
        assert_eq!(words(9.9, true, late, 431.0), LEADS[0]);
        assert_eq!(words(10.0, true, late, 431.0), LATE_STILL);
        let (_, left) = time_until_next_beat_for(4.0, true, 431.0, late).unwrap();
        assert!((left - 6.0).abs() < 1e-4);
        assert!(time_until_next_beat_for(10.0, true, 431.0, late).is_none(), "once");
    }

    /// Paper with no room for it keeps its own words, and none of these climbs out of its row.
    #[test]
    fn a_long_load_fits_every_width() {
        for line in [LATE_LEAD, LATE_STILL] {
            let climbs = brush_w(line, TEXT_SIZE) * TEXT_TILT.abs().to_radians().sin();
            assert!(climbs < 4.0, "{line:?} climbs {climbs}");
        }
        for room in 16..440 {
            for (t, still) in [(12.0, false), (12.0, true)] {
                let r = resolve_nth(5, t, still, Some(0.0), room as f32).unwrap();
                assert!(r.total_w() <= room as f32 + 0.1, "{:?} is {} in {room}", r.words, r.total_w());
                assert!(!r.words.contains('…') || room < 60, "{:?} cut at {room}", r.words);
            }
        }
        assert_eq!(words(2.3, false, Some(0.0), 251.0), LATE_LEAD, "the 440 pt panel");
        assert_eq!(words(12.0, true, Some(0.0), 251.0), LATE_STILL, "and held still");
        assert_eq!(words(2.3, false, Some(0.0), 151.0), LEADS[1], "the 340 pt panel");
        // Beside how to stop it, on any panel wide enough to say both.
        let mut both = 0;
        for w in crate::panel::MIN_WIDTH as u32..=crate::panel::WIDTH as u32 {
            crate::panel::set_width(w as f32);
            if let (Some(_), room) = crate::panel::beside_working(133.0) {
                assert_eq!((words(2.3, false, Some(0.0), room), words(12.0, true, Some(0.0), room)), (LATE_LEAD.into(), LATE_STILL.into()), "{w}");
                both += 1;
            }
        }
        crate::panel::set_width(crate::panel::WIDTH);
        assert!(both > 0);
    }

    #[test]
    fn every_beat_fits_across_widths_including_tiny() {
        for room in [0.0f32, 10.0, 28.0, 48.0, 91.0, 140.0, 200.0, 251.0, 340.0, 431.0] {
            for t in [None, Some(0.0), Some(0.25), Some(2.60), Some(4.90), Some(7.10), Some(9.30), Some(120.0)] {
                for still in [false, true] {
                    let (_, w) = note(t, still, None, room, 2.0);
                    assert!(
                        w.is_finite() && w >= 0.0 && w <= room + 0.1,
                        "room={room} t={t:?} still={still}: got w={w}"
                    );
                }
            }
        }
    }

    #[test]
    fn narrow_width_falls_back_gracefully_and_exits_cleanly() {
        let r440 = resolve_beat(3, 251.0).expect("440 pt resolves");
        assert!(r440.with_art);
        assert_eq!(r440.words, HONEST);
        assert_eq!(r440.size, TEXT_SIZE);

        let r340 = resolve_beat(3, 151.0).expect("340 pt resolves");
        assert!(r340.with_art);
        assert_eq!(r340.words, HONEST_TINY);
        assert!(r340.total_w() <= 151.0 + 0.1);

        let r280 = resolve_beat(3, 91.0).expect("91 pt resolves");
        assert!(!r280.with_art);
        assert_eq!(r280.words, WAKING);
        assert!(r280.total_w() <= 91.0 + 0.1);

        assert!(exit_note(3.0, 0.05, false, None, 431.0, 2.0).is_some());
        assert!(exit_note(3.0, 0.05, true, None, 431.0, 2.0).is_some());
        assert!(exit_note(3.0, EXIT_DUR, false, None, 431.0, 2.0).is_none());
        assert!(exit_note(3.0, f32::NAN, false, None, 431.0, 2.0).is_some());
    }

    /// Nothing in the boiling sky passes or any coffee piece holds a ruler-straight line (>= 9 pt).
    #[test]
    fn no_straight_runs_on_any_layer() {
        fn straight_run(p: &Path) -> f32 {
            let (mut at, mut first) = ([0.0f32; 2], None);
            let mut segs: Vec<(P, P)> = vec![];
            for s in p.segments() {
                match s {
                    tiny_skia::PathSegment::MoveTo(q) => {
                        at = [q.x, q.y];
                        first = Some(at);
                    }
                    tiny_skia::PathSegment::LineTo(q) => {
                        let to = [q.x, q.y];
                        segs.push((at, to));
                        at = to;
                    }
                    tiny_skia::PathSegment::Close => {
                        if let Some(f) = first {
                            segs.push((at, f));
                            at = f;
                        }
                    }
                    _ => {}
                }
            }
            let (mut best, mut run, mut dir) = (0.0f32, 0.0f32, [0.0f32; 2]);
            for (a, b) in segs {
                let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                let l = dx.hypot(dy);
                if l < 0.05 {
                    continue;
                }
                let d = [dx / l, dy / l];
                if run > 0.0 && d[0] * dir[0] + d[1] * dir[1] > 0.9998 {
                    run += l;
                } else {
                    run = l;
                    dir = d;
                }
                best = best.max(run);
            }
            best
        }

        for seed in 0..6 {
            HAND.with(|h| h.set(seed));
            for i in 0..3 {
                for v in 0..3 {
                    let run = straight_run(&sky_stroke(i, v));
                    assert!(run < 9.0, "sky[{i}] v={v} hand={seed}: straight run {run:.2} pt");
                }
            }
            for b in BEANS {
                for (_, p) in bean_marks(b.len, b.seed, 1.0, 0.0) {
                    let run = straight_run(&p);
                    assert!(run < 9.0, "bean {} hand={seed}: straight run {run:.2} pt", b.seed);
                }
            }
            let km = kettle_marks(0.8, 0.0);
            for (_, p) in km.back.into_iter().chain(km.knob).chain(km.body).chain(km.seam) {
                assert!(straight_run(&p) < 9.0, "kettle hand={seed}");
            }
            for g in [0.0, 0.5, 1.0] {
                let mm = mug_marks(g, 1.0, 0.0);
                for (_, p) in mm.back.into_iter().chain(mm.body).chain(mm.lip) {
                    assert!(straight_run(&p) < 9.0, "mug g={g} hand={seed}");
                }
            }
            if let Some(sp) = steam_path(21.2, 14.2, 10.6, 0, 0.45, 2.2) {
                assert!(straight_run(&sp) < 9.0, "steam hand={seed}");
            }
            let water = stream_path([29.0, 11.4], [31.8, 19.6], 0.0, 1.0, 5.5, 2.5);
            assert!(straight_run(&water) < 9.0, "stream hand={seed}");
        }
        HAND.with(|h| h.set(0));
    }

    #[test]
    fn rightmost_column_stays_empty_and_hero_exits_below_canvas_at_60fps() {
        let scale = 2.0;
        let plate = Plate { w: PLATE_W, h: PLATE_H, scale };
        let (pw, ph) = plate.px();
        let (pw_u, ph_u) = (pw as usize, ph as usize);

        // Step two full 9.0 s loops at 60 fps (1081 frames): rightmost pixel column must stay empty
        // so the entering pink mug handle is never vertically sliced, and the exiting hero mug must
        // dip completely below the bottom of the canvas (`H + PAD_B = 44 pt`) before disappearing.
        let mut prev_mug: Option<MugPose> = None;
        for frame in 0..=1080 {
            let t = frame as f32 / 60.0;
            let pose = eval_pose(t);
            let bgra = render_art_bgra(&pose, scale);
            for y in 0..ph_u {
                let a = bgra[(y * pw_u + (pw_u - 1)) * 4 + 3];
                assert_eq!(a, 0, "rightmost pixel column clipped at t={t:.4}s y={y} alpha={a}");
            }
            if let (Some(pm), None) = (prev_mug, pose.mug) {
                // Hero mug top rim sits at roughly `pm.y - 19.0`; it must clear `H + PAD_B = 44.0`.
                let rim_top = pm.y - lerp(12.0, 19.5, pm.g);
                assert!(
                    rim_top >= H + PAD_B - 0.5,
                    "mug vanished while still on canvas at t={t:.4}s: prev_y={:.2} g={:.2} rim_top={:.2}",
                    pm.y,
                    pm.g,
                    rim_top
                );
            }
            prev_mug = pose.mug;
        }
    }

    #[test]
    fn sanitize_and_render_handle_extreme_times_and_fractional_scales() {
        for raw in [f32::NAN, f32::NEG_INFINITY, f32::INFINITY, -10.0, 0.0, 1e6, 1e20, f32::MAX] {
            let s = sanitize_t(raw);
            assert!(s.is_finite() && s >= 0.0 && s <= 86_400.0 + CYCLE_DUR * 2.0, "raw={raw} -> {s}");
            let b = beat_at(raw, false);
            assert!(b <= 3);
            let _ = transition_active_for(raw, false, 450.0);
            if let Some((idx, rem)) = time_until_next_beat_for(raw, false, 450.0, None) {
                assert!(idx >= 1 && rem.is_finite() && rem > 0.0);
            }
            let pose = eval_pose(raw);
            let bgra = render_art_bgra(&pose, 2.0);
            assert!(!bgra.is_empty());
        }
        let p = eval_pose(5.2);
        for scale in [1.0f32, 1.25, 1.5, 2.0, 3.0] {
            let plate = Plate { w: PLATE_W, h: PLATE_H, scale };
            let (pw, ph) = plate.px();
            let bgra = render_art_bgra(&p, scale);
            assert_eq!(bgra.len(), (pw * ph * 4) as usize, "scale={scale}");
        }
    }

    #[test]
    fn art_presence_agrees_across_beats_for_all_widths() {
        for w in (0..=700).step_by(7) {
            let max_w = w as f32;
            let r0 = resolve_beat(0, max_w);
            for b in 1..=3 {
                let rb = resolve_beat(b, max_w);
                assert_eq!(r0.is_some(), rb.is_some(), "width={w} beat={b}");
                if let (Some(a), Some(c)) = (&r0, &rb) {
                    assert_eq!(a.with_art, c.with_art, "width={w} beat={b}");
                }
            }
        }
    }
}
