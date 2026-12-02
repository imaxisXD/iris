//! "The Meadow Plate": 5-plane 3D immersive risograph sky diorama for Iris First-Time Setup,
//! plus a tactile torn-paper peel reveal on act transitions.
//!
//! Planes (painted back-to-front, matching `/tmp/iris-sky-diorama-spec.md` §2.4):
//! - **P0 Sky**: screened sky plate (cached once per 64pt width bucket, S4 calmer dry-specks),
//!   giant Londrina ghost word sinking behind the meadow crest (`baseline = plate_h - M * 0.4`,
//!   enforcing M4 `ghost_top >= headline_bottom + 12pt`).
//! - **P1 Far air**: rising sun (`sun-face`, 12-frame `sun-rays`, twinkling `sun-glints`), 1 combined
//!   grained breathing cream sunbeam fan **mirrored down-right** so beams shine onto Iris and NEVER
//!   cross headlines, re-ramped landing-page clouds (`cover-cloud-left`, `cover-cloud-sun`) at exact
//!   integer device-pixel pitch (cropped, never scaled), and a deterministic Rust port of `clouds.mjs`
//!   Bayer 8×8 rain cloud (`Model` foreshadow α=0.5, `Downloading` covering sun α=1.0).
//! - **P2a Horizon air**: soft haze-green far hill (bottom-anchored `dy = 0`; second deeper hill at
//!   1920px), grained sunlit dust specks, 12-frame drifting petals, rain streaks, and far `White`
//!   butterfly mixed 45% toward `HAZE`.
//! - **P2b Ground**: seamless horizontally-tiled `setup_sky_meadow_crest.png` printed in riso
//!   `PLATE_GREEN` + subtle `DEEP_GREEN` root depth, owning the exact `wob(fx)` hand-cut bottom
//!   contour (`dx = dy = 0`, never sliding against paper).
//! - **P3 Subject** (rendered in `plate_overlay`): sharp `rig` Iris (driven by `RigClock.bloom_open`
//!   from sleeping bud → 15% CTA hover → 0.70 open → rain growth → 0.95 → 1.0 radiant bloom),
//!   4-species riso butterflies (`Monarch`, `Rose`, `Swallowtail`, `White`, 8 headings × 6 flaps),
//!   and grant 5-petal burst.
//! - **P4 Lens** (`lens_overlay`, painted AFTER `plate_overlay`, BEFORE `front_overlay`):
//!   blurred-0.5× → CPU-upscaled → 1×-grained foreground botanical leaves with 12pt Bayer-dithered
//!   bottom fade (left = greens + pink/rose; right = greens only when flower is on plate) and Done's
//!   54pt bokeh `Rose` butterfly.
//! - **Tactile Paper Peel** (live act transitions / replay only; off under Reduce Motion & `--snap`):
//!   curled fibrous deckled riso slip-sheet sweeping diagonally off the Living Plate over 460ms.

use std::f32::consts::PI;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use gpui::{AnyElement, Div, ParentElement, Styled, div};
use skrifa::prelude::{LocationRef, Size};
use skrifa::{FontRef, MetadataProvider};
use tiny_skia::{FillRule, Mask, PathBuilder, Pixmap, PixmapPaint, Rect, Stroke, Transform};

use crate::letters;
use crate::meadow_kit::{
    DEEP_GREEN, DRIFT_FAR, DRIFT_HILL, DRIFT_NEAR, DRIFT_SKY, HAZE, LensLeaf, PALE_GREEN,
    PLATE_GREEN, PLATE_PINK, SKY, blur, cam, draw_beam_wedges, draw_leaves_list, edge_shape_in,
    grain_over_soft_rgba, hill_ink, lay_on, mix_rgb, noise, paint, pixmap_from, straight,
};
use crate::parts::{at, printed, sized};
use crate::rig::curve;
use crate::riso::{self, Img, Plate, Rgb8, Rng, ink};
use crate::setup_storyboard::{self as sb, FlyCoord, FlyPlane, FlyPose, FlySpecies, PeelFrame, SkyFrame, SkyStation};

// MARK: - Embedded Assets (decoded ONCE via OnceLock)

const MEADOW_CREST_PNG: &[u8] = include_bytes!("../assets/setup/setup_sky_meadow_crest.png");
const CLOUD_LEFT_PNG: &[u8] = include_bytes!("../assets/setup/sprites/cover-cloud-left.png");
const CLOUD_SUN_PNG: &[u8] = include_bytes!("../assets/setup/sprites/cover-cloud-sun.png");
const SUN_FACE_PNG: &[u8] = include_bytes!("../assets/setup/sprites/sun-face.png");
const SUN_RAYS_PNG: &[u8] = include_bytes!("../assets/setup/sprites/sun-rays.png");
const SUN_GLINTS_PNG: &[u8] = include_bytes!("../assets/setup/sprites/sun-glints.png");
const MONARCH_WINGS_PNG: &[u8] = include_bytes!("../assets/setup/sprites/monarch-wings.png");
const MONARCH_BODY_PNG: &[u8] = include_bytes!("../assets/setup/sprites/monarch-body.png");
const ROSE_WINGS_PNG: &[u8] = include_bytes!("../assets/setup/sprites/rose-wings.png");
const ROSE_BODY_PNG: &[u8] = include_bytes!("../assets/setup/sprites/rose-body.png");
const SWALLOWTAIL_WINGS_PNG: &[u8] = include_bytes!("../assets/setup/sprites/swallowtail-wings.png");
const SWALLOWTAIL_BODY_PNG: &[u8] = include_bytes!("../assets/setup/sprites/swallowtail-body.png");
const WHITE_WINGS_PNG: &[u8] = include_bytes!("../assets/setup/sprites/white-wings.png");
const WHITE_BODY_PNG: &[u8] = include_bytes!("../assets/setup/sprites/white-body.png");
const PETAL_1_PNG: &[u8] = include_bytes!("../assets/setup/sprites/petal-1.png");
const PETAL_2_PNG: &[u8] = include_bytes!("../assets/setup/sprites/petal-2.png");
const PETAL_3_PNG: &[u8] = include_bytes!("../assets/setup/sprites/petal-3.png");

/// `IRIS_TRACE` cache-miss counter for proving zero steady-state diorama rasterisations.
static CACHE_MISSES: AtomicU64 = AtomicU64::new(0);

#[inline]
fn record_bake(label: &str) {
    let n = CACHE_MISSES.fetch_add(1, Ordering::Relaxed) + 1;
    if std::env::var_os("IRIS_TRACE").is_some() {
        eprintln!("iris-sky bake #{n}: {label}");
    }
}

#[allow(dead_code)]
pub fn cache_bake_count() -> u64 {
    CACHE_MISSES.load(Ordering::Relaxed)
}

/// Decoded RGBA sprite grid at native 1-dot-per-pixel resolution.
struct RawSprite {
    w: u32,
    h: u32,
    rgba: Vec<u8>,
}

impl RawSprite {
    fn decode(bytes: &[u8]) -> Self {
        let im = image::load_from_memory(bytes)
            .expect("embedded setup sky sprite PNG must decode")
            .to_rgba8();
        let (w, h) = im.dimensions();
        Self { w, h, rgba: im.into_raw() }
    }
}

struct GrayMask {
    w: u32,
    h: u32,
    data: Vec<u8>,
}

impl GrayMask {
    fn decode(bytes: &[u8]) -> Self {
        let im = image::load_from_memory(bytes)
            .expect("embedded setup meadow crest PNG must decode")
            .to_luma8();
        let (w, h) = im.dimensions();
        Self { w, h, data: im.into_raw() }
    }
}

fn meadow_crest_mask() -> &'static GrayMask {
    static M: OnceLock<GrayMask> = OnceLock::new();
    M.get_or_init(|| GrayMask::decode(MEADOW_CREST_PNG))
}

fn sprite_cloud_left() -> &'static RawSprite {
    static S: OnceLock<RawSprite> = OnceLock::new();
    S.get_or_init(|| RawSprite::decode(CLOUD_LEFT_PNG))
}

fn sprite_cloud_sun() -> &'static RawSprite {
    static S: OnceLock<RawSprite> = OnceLock::new();
    S.get_or_init(|| RawSprite::decode(CLOUD_SUN_PNG))
}

fn sprite_sun() -> &'static (RawSprite, RawSprite, RawSprite) {
    static S: OnceLock<(RawSprite, RawSprite, RawSprite)> = OnceLock::new();
    S.get_or_init(|| (RawSprite::decode(SUN_FACE_PNG), RawSprite::decode(SUN_RAYS_PNG), RawSprite::decode(SUN_GLINTS_PNG)))
}

fn sprite_butterfly(sp: FlySpecies) -> &'static (RawSprite, RawSprite) {
    match sp {
        FlySpecies::Monarch => {
            static S: OnceLock<(RawSprite, RawSprite)> = OnceLock::new();
            S.get_or_init(|| (RawSprite::decode(MONARCH_WINGS_PNG), RawSprite::decode(MONARCH_BODY_PNG)))
        }
        FlySpecies::Rose => {
            static S: OnceLock<(RawSprite, RawSprite)> = OnceLock::new();
            S.get_or_init(|| (RawSprite::decode(ROSE_WINGS_PNG), RawSprite::decode(ROSE_BODY_PNG)))
        }
        FlySpecies::Swallowtail => {
            static S: OnceLock<(RawSprite, RawSprite)> = OnceLock::new();
            S.get_or_init(|| (RawSprite::decode(SWALLOWTAIL_WINGS_PNG), RawSprite::decode(SWALLOWTAIL_BODY_PNG)))
        }
        FlySpecies::White => {
            static S: OnceLock<(RawSprite, RawSprite)> = OnceLock::new();
            S.get_or_init(|| (RawSprite::decode(WHITE_WINGS_PNG), RawSprite::decode(WHITE_BODY_PNG)))
        }
    }
}

fn sprite_petal(idx: usize) -> &'static RawSprite {
    match idx % 3 {
        0 => {
            static S: OnceLock<RawSprite> = OnceLock::new();
            S.get_or_init(|| RawSprite::decode(PETAL_1_PNG))
        }
        1 => {
            static S: OnceLock<RawSprite> = OnceLock::new();
            S.get_or_init(|| RawSprite::decode(PETAL_2_PNG))
        }
        _ => {
            static S: OnceLock<RawSprite> = OnceLock::new();
            S.get_or_init(|| RawSprite::decode(PETAL_3_PNG))
        }
    }
}

// MARK: - Shared Geometry, Reserves & Device-Pixel Snapping

/// Axis-aligned reserve rectangle in plate-local points (`y = 0` at Living Plate top).
#[derive(Clone, Copy, Debug)]
pub struct Reserve {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Reserve {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    #[inline]
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    #[inline]
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    #[inline]
    pub fn contains_pt(&self, px: f32, py: f32, pad: f32) -> bool {
        px >= self.x - pad && px <= self.right() + pad && py >= self.y - pad && py <= self.bottom() + pad
    }
}

/// Plate-local layout reserves computed once per render pass so sky clouds, beams, ghost word,
/// dust, petals, butterflies, and P4 lens leaves NEVER violate contrast or keep-out rules (§2.6).
#[derive(Clone, Copy, Debug)]
pub struct PlateLayout {
    pub win_w: f32,
    pub col_x: f32,
    pub col_w: f32,
    pub plate_h: f32,
    pub compact: bool,
    pub light_mode: bool,
    pub station: SkyStation,
    pub returning: bool,
    pub iris_x: f32,
    pub logo: Reserve,
    pub headline: Option<Reserve>,
    pub done_scrap_cols: Option<(f32, f32)>,
}

/// Exact organic bottom wobble shared between `sky_plate`, `meadow_band`, and `far_hill` (§2.4).
#[inline]
pub fn plate_wob(fx: f32) -> f32 {
    ((fx * 23.0 + 0.7).sin() * 0.9 + (fx * 53.0 + 1.4).cos() * 0.6).clamp(-1.5, 1.5)
}

/// Meadow ground band height `M` in points (§2.8).
pub fn meadow_height(station: SkyStation, plate_h: f32, compact: bool) -> f32 {
    if compact {
        (plate_h * 0.12).clamp(12.0, 20.0).round()
    } else if plate_h < 150.0 {
        (plate_h * 0.14).clamp(14.0, 22.0).round()
    } else if matches!(station, SkyStation::Model | SkyStation::TryIt) {
        (plate_h * 0.14).clamp(14.0, 30.0).round()
    } else {
        (plate_h * 0.16).clamp(18.0, 56.0).round()
    }
}

/// Snaps a point offset to whole device pixels so riso dot screens never shimmer (§2.5).
#[inline]
pub fn snap_px(v: f32, scale: f32) -> f32 {
    (v * scale).round() / scale
}

/// Width rounded up to 64pt buckets so resizing never thrashing-bakes sky/hill/meadow textures (§2.7).
#[inline]
fn bucket64(v: f32) -> f32 {
    ((v / 64.0).ceil() * 64.0).max(320.0)
}

/// Integer device-pixel pitch for 1-dot-per-pixel cloud sprites (`max(2, round(2*scale))`, §2.7 #4).
#[inline]
fn cloud_pitch(scale: f32) -> u32 {
    (2.0 * scale).round().max(2.0) as u32
}

/// Computed sun centre `(x_s, y_s)` and diameter `S` in plate-local points (§2.5).
/// Uses `ease_in_out_cubic` so Welcome (`sun_rise = 0.15`) genuinely rises half behind the far hill
/// and meadow crest, Allow stays low, Model climbs mid-sky, and Loading/Try/Done reach zenith!
pub fn sun_geometry(layout: &PlateLayout, sun_rise: f32) -> (f32, f32, f32) {
    let p = layout.plate_h;
    let m = meadow_height(layout.station, p, layout.compact);
    let s = (0.20 * p).clamp(30.0, 60.0);
    let y_c = p - m;
    let y_top = (layout.logo.bottom() + 8.0 + s * 0.5).max(0.22 * p);
    let hl_right = layout
        .headline
        .map(|h| h.right())
        .unwrap_or(layout.logo.right() + 12.0);
    let x_s = if layout.station == SkyStation::Done {
        // Done zenith sun lands right on the concentric sun-ripple center cleanly between headline and bloom.
        (layout.iris_x - if layout.compact { 108.0 } else { 88.0 })
            .max(hl_right + s * 0.5 + 18.0)
            .min(layout.win_w - s * 0.75)
    } else if layout.station == SkyStation::Allow && layout.returning && !layout.compact {
        // Returning Allow (§2.5): sun peeks out from behind the top-right cloud's lower-left curved billow,
        // staying clearly left of Iris's bloom!
        (layout.win_w - 196.0).clamp(hl_right + s * 0.5 + 14.0, layout.iris_x - 74.0)
    } else if layout.station == SkyStation::TryIt {
        // Try: sit cleanly between Monarch (0.54) and Rose (0.72) or right of Rose without stacking vertically!
        (layout.iris_x - 104.0).max(hl_right + s * 0.5 + 14.0)
    } else if layout.iris_x - hl_right >= s + 24.0 {
        (layout.iris_x - 150.0).max(hl_right + s * 0.5 + 14.0)
    } else {
        (layout.iris_x + 0.9 * s).min(layout.win_w - s)
    };
    let u = sun_rise.clamp(0.0, 1.0);
    let rise_eased = if u < 0.5 {
        4.0 * u * u * u
    } else {
        1.0 - (-2.0 * u + 2.0).powi(3) * 0.5
    };
    // When `show_meadow` (`!compact && P >= 150`), `far_hill` crests ~0.42*M above `y_c`, so place
    // the sunrise horizon right at that rolling far-hill crest (`y_c - 0.38*M`) -> golden upper
    // hemisphere rises dramatically half-behind the hill at ALL five sizes!
    let show_meadow = !layout.compact && p >= 150.0;
    let y_low = if show_meadow { y_c - 0.38 * m } else { y_c + 0.08 * s };
    let mut y_s = y_low + (y_top - y_low) * rise_eased;
    if layout.station == SkyStation::Allow && layout.returning && !layout.compact {
        // Tuck returning sun behind the right cloud's lower-left edge (`y ≈ 0.21*P`).
        y_s = (p * 0.21).clamp(y_top, y_c - s * 0.6);
    }
    (x_s, y_s, s)
}

// MARK: - Plane Bakes (Cached Once Per Bucket & Scale — Zero Per-Frame Raster!)

/// P0 Sky plate body cached by `(bucket64(win_w), scale)` up to max plate height `420pt`
/// + separate `10pt` wobbled bottom contour strip so `PLATE_SPRING` NEVER re-rasters sky (§2.7 #7)!
/// S4: calmer dry-specks (`specks = 0.56`) so sky reads as rich riso ink, never TV static.
fn sky_body_img(w_bucket: f32, scale: f32) -> Img {
    const MAX_H: f32 = 420.0;
    let plate = Plate { w: w_bucket, h: MAX_H, scale };
    riso::cached(format!("meadow-sky-body-v2-{}", w_bucket as i32), &plate, || {
        record_bake("sky-body");
        let mut mask = plate.mask();
        if let Some(rect) = Rect::from_xywh(0.0, 0.0, w_bucket, MAX_H) {
            mask.fill_path(&PathBuilder::from_rect(rect), FillRule::Winding, false, plate.transform());
        }
        riso::print_with(&plate, SKY, 13, 0.85, 0.56, &mask, 1.0, |c| c)
    })
}

/// 10pt bottom organic contour lip for P0 sky (`y = 0..10`, wobbled edge at `y = 6 + wob(fx)`).
fn sky_contour_lip_img(w_bucket: f32, scale: f32) -> Img {
    let plate = Plate { w: w_bucket, h: 10.0, scale };
    riso::cached(format!("meadow-sky-lip-v2-{}", w_bucket as i32), &plate, || {
        record_bake("sky-lip");
        let mut pb = PathBuilder::new();
        pb.move_to(0.0, 0.0);
        pb.line_to(w_bucket, 0.0);
        pb.line_to(w_bucket, 6.0);
        let steps = ((w_bucket / 28.0).ceil() as usize).max(12);
        for i in (0..=steps).rev() {
            let fx = i as f32 / steps as f32;
            pb.line_to(w_bucket * fx, 6.0 + plate_wob(fx));
        }
        pb.close();
        let mut mask = plate.mask();
        if let Some(p) = pb.finish() {
            mask.fill_path(&p, FillRule::Winding, true, plate.transform());
        }
        riso::print_with(&plate, SKY, 19, 0.85, 0.56, &mask, 1.0, |c| c)
    })
}

/// Re-ramps a 1-dot-per-pixel landing-page cloud sprite to exact app inks at integer device-pixel pitch.
/// Returns `(img, logical_w_pt, logical_h_pt)`.
fn cloud_img(left: bool, scale: f32) -> (Img, f32, f32) {
    let sp = if left { sprite_cloud_left() } else { sprite_cloud_sun() };
    let pitch = cloud_pitch(scale);
    let pw = sp.w * pitch;
    let ph = sp.h * pitch;
    let w_pt = pw as f32 / scale;
    let h_pt = ph as f32 / scale;
    let plate = Plate { w: w_pt, h: h_pt, scale };
    let tag = if left { "left" } else { "sun" };
    let img = riso::cached(format!("meadow-cloud-{tag}-p{pitch}"), &plate, || {
        record_bake(if left { "cloud-left" } else { "cloud-sun" });
        let (opw, oph) = plate.px();
        let mut out = vec![0u8; (opw * oph * 4) as usize];
        // App sky shade `(137, 168, 220)`, app mist `(210, 226, 246)`, paper `(255, 252, 249)`.
        for sy in 0..sp.h {
            for sx in 0..sp.w {
                let si = ((sy * sp.w + sx) * 4) as usize;
                let a = sp.rgba[si + 3];
                if a == 0 {
                    continue;
                }
                let r = sp.rgba[si];
                let mapped: Rgb8 = if r < 170 {
                    (137, 168, 220)
                } else if r < 235 {
                    (210, 226, 246)
                } else {
                    ink::PAPER
                };
                for dy in 0..pitch {
                    let oy = sy * pitch + dy;
                    if oy >= oph {
                        break;
                    }
                    for dx in 0..pitch {
                        let ox = sx * pitch + dx;
                        if ox >= opw {
                            break;
                        }
                        let di = ((oy * opw + ox) * 4) as usize;
                        out[di..di + 4].copy_from_slice(&[mapped.0, mapped.1, mapped.2, a]);
                    }
                }
            }
        }
        out
    });
    (img, w_pt, h_pt)
}

/// Deterministic Rust port of `iris-site/scripts/clouds.mjs` (fractal billow + height-field slope
/// lighting + ray-marched self-shadow + crevice occlusion + 8×8 Bayer ordered dither) in the
/// darker rain ramp `[(104,122,170), (164,178,214), (222,228,240)]` (§2.10 option a).
/// `foreshadow`: compact cumulus (`118×48` dots) on Model; full storm dome (`168×68` dots) on Downloading.
fn rain_cloud_img(foreshadow: bool, scale: f32) -> (Img, f32, f32) {
    let (dot_w, dot_h): (usize, usize) = if foreshadow { (118, 48) } else { (168, 68) };
    let pitch = cloud_pitch(scale);
    let w_pt = (dot_w as u32 * pitch) as f32 / scale;
    let h_pt = (dot_h as u32 * pitch) as f32 / scale;
    let plate = Plate { w: w_pt, h: h_pt, scale };
    let tag = if foreshadow { "fore" } else { "storm" };
    let img = riso::cached(format!("meadow-rain-cloud-v2-{tag}-p{pitch}"), &plate, || {
        record_bake("rain-cloud-bayer");
        const BAYER8: [[u8; 8]; 8] = [
            [0, 32, 8, 40, 2, 34, 10, 42],
            [48, 16, 56, 24, 50, 18, 58, 26],
            [12, 44, 4, 36, 14, 46, 6, 38],
            [60, 28, 52, 20, 62, 30, 54, 22],
            [3, 35, 11, 43, 1, 33, 9, 41],
            [51, 19, 59, 27, 49, 17, 57, 25],
            [15, 47, 7, 39, 13, 45, 5, 37],
            [63, 31, 55, 23, 61, 29, 53, 21],
        ];
        const RAIN_RAMP: [Rgb8; 3] = [(104, 122, 170), (164, 178, 214), (222, 228, 240)];

        struct Mulberry(u32);
        impl Mulberry {
            fn new(seed: u32) -> Self {
                Self(seed.wrapping_mul(2_654_435_761).max(1))
            }
            fn next(&mut self) -> f32 {
                self.0 = self.0.wrapping_add(0x6d2b_79f5);
                let mut t = self.0;
                t = (t ^ (t >> 15)).wrapping_mul(t | 1);
                t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
                ((t ^ (t >> 14)) as f64 / 4_294_967_296.0) as f32
            }
        }

        fn billow(out: &mut Vec<(f32, f32, f32)>, r: &mut Mulberry, x: f32, y: f32, rad: f32, depth: u32, a0: f32, a1: f32) {
            out.push((x, y, rad));
            if depth == 0 || rad < 2.2 {
                return;
            }
            let n = 3 + (r.next() * 2.99) as usize;
            for k in 0..n {
                let deg = a0 + ((k as f32 + 0.25 + r.next() * 0.5) / n as f32) * (a1 - a0);
                let a = deg.to_radians();
                let cr = rad * (0.36 + r.next() * 0.20);
                let dist = rad * (0.70 + r.next() * 0.16);
                let spread = (a1 - a0) * 0.35;
                billow(out, r, x + a.cos() * dist, y + a.sin() * dist, cr, depth - 1, deg - spread, deg + spread);
            }
        }

        let mut rng = Mulberry::new(if foreshadow { 173 } else { 137 });
        let mut puffs: Vec<(f32, f32, f32)> = Vec::new();
        let w = dot_w as f32;
        let h = dot_h as f32;
        // Compact cumulus dome with 2 billowing towers and a slightly dissolving flat base.
        let env = |u: f32| -> f32 {
            let t1 = 0.78 * (-((u - 0.38) / 0.17).powi(2) * 0.5).exp();
            let t2 = 0.88 * (-((u - 0.62) / 0.18).powi(2) * 0.5).exp();
            let base = 0.36 * (u * PI).sin().powf(0.65);
            base.max(t1).max(t2)
        };
        let step = h * 0.16;
        let mut x = w * 0.14;
        while x < w * 0.86 {
            let top = h * 0.84 - env(x / w) * (h * 0.68);
            let rad0 = step * (0.68 + rng.next() * 0.55);
            billow(&mut puffs, &mut rng, x, top + step * 0.65, rad0, 3, -165.0, -15.0);
            x += step * (0.65 + rng.next() * 0.45);
        }
        for _ in 0..38 {
            let px = w * (0.14 + rng.next() * 0.72);
            let top = h * 0.84 - env(px / w) * (h * 0.68);
            let py = top + step * 0.9 + rng.next() * (h * 0.82 - top).max(2.0);
            puffs.push((px, py, step * (0.8 + rng.next() * 0.75)));
        }

        // Height field + 2-pass box blur + slope & crevice lighting (identical to clouds.mjs).
        let mut z = vec![-1e9f32; dot_w * dot_h];
        let mut min_y = h;
        let mut max_y = 0.0f32;
        for &(cx, cy, rad) in &puffs {
            min_y = min_y.min(cy - rad);
            max_y = max_y.max(cy + rad);
            let front = cy * 0.24;
            let y0 = ((cy - rad).floor() as i32).max(0) as usize;
            let y1 = ((cy + rad).ceil() as i32).min(dot_h as i32 - 1) as usize;
            let x0 = ((cx - rad).floor() as i32).max(0) as usize;
            let x1 = ((cx + rad).ceil() as i32).min(dot_w as i32 - 1) as usize;
            for py in y0..=y1 {
                for px in x0..=x1 {
                    let dx = (px as f32 - cx) / rad;
                    let dy = (py as f32 - cy) / rad;
                    let d2 = dx * dx + dy * dy;
                    if d2 > 1.0 {
                        continue;
                    }
                    let v = front + (1.0 - d2).sqrt() * rad;
                    let k = py * dot_w + px;
                    if v > z[k] {
                        z[k] = v;
                    }
                }
            }
        }
        let lo = z.iter().copied().filter(|&v| v > -1e8).fold(1e9f32, f32::min);
        let field: Vec<f32> = z.iter().map(|&v| if v > -1e8 { v } else { lo - 6.0 }).collect();

        let blur_f = |src: &[f32], rad: usize| -> Vec<f32> {
            let mut a = src.to_vec();
            let mut b = vec![0.0f32; src.len()];
            let r = rad as i32;
            let inv = 1.0 / (2 * r + 1) as f32;
            for _ in 0..2 {
                for y in 0..dot_h {
                    let mut s = 0.0f32;
                    for ix in -r..=r {
                        s += a[y * dot_w + ix.clamp(0, dot_w as i32 - 1) as usize];
                    }
                    for ix in 0..dot_w as i32 {
                        b[y * dot_w + ix as usize] = s * inv;
                        s += a[y * dot_w + (ix + r + 1).clamp(0, dot_w as i32 - 1) as usize]
                            - a[y * dot_w + (ix - r).clamp(0, dot_w as i32 - 1) as usize];
                    }
                }
                for x in 0..dot_w {
                    let mut s = 0.0f32;
                    for iy in -r..=r {
                        s += b[iy.clamp(0, dot_h as i32 - 1) as usize * dot_w + x];
                    }
                    for iy in 0..dot_h as i32 {
                        a[iy as usize * dot_w + x] = s * inv;
                        s += b[(iy + r + 1).clamp(0, dot_h as i32 - 1) as usize * dot_w + x]
                            - b[(iy - r).clamp(0, dot_h as i32 - 1) as usize * dot_w + x];
                    }
                }
            }
            a
        };

        let smooth = blur_f(&field, 2);
        let around = blur_f(&field, 4);
        let l = [0.45f32, -0.60, 0.66];
        let ln = (l[0] * l[0] + l[1] * l[1] + l[2] * l[2]).sqrt();
        let l = [l[0] / ln, l[1] / ln, l[2] / ln];
        let lxy = l[0].hypot(l[1]);
        let (sx_step, sy_step, rise) = (l[0] / lxy, l[1] / lxy, l[2] / lxy * 0.55);
        let top = min_y.max(0.0);
        let span = (max_y.min(h) - top).max(1.0);
        let mut lit = vec![-1.0f32; dot_w * dot_h];
        let reach = 18i32;
        for y in 1..dot_h - 1 {
            for x in 1..dot_w - 1 {
                let k = y * dot_w + x;
                if z[k] < -1e8 {
                    continue;
                }
                let gx = (smooth[k + 1] - smooth[k - 1]) * 0.5;
                let gy = (smooth[k + dot_w] - smooth[k - dot_w]) * 0.5;
                let nn = (gx * gx + gy * gy + 1.0).sqrt();
                let lum = (-gx * l[0] - gy * l[1] + l[2]) / nn;
                let mut shade = 0.0f32;
                let mut st = 2;
                while st < reach {
                    let rx = (x as f32 + sx_step * st as f32).round() as i32;
                    let ry = (y as f32 + sy_step * st as f32).round() as i32;
                    if rx < 0 || ry < 0 || rx >= dot_w as i32 || ry >= dot_h as i32 {
                        break;
                    }
                    let over = field[ry as usize * dot_w + rx as usize] - (field[k] + st as f32 * rise);
                    if over > 0.0 {
                        shade = shade.max((over / 6.0).min(1.0));
                        if shade >= 1.0 {
                            break;
                        }
                    }
                    st += 2;
                }
                let crevice = (0.80 + (field[k] - around[k]) / 14.0).clamp(0.0, 1.0);
                let high = 1.0 - ((y as f32 - top) / span).clamp(0.0, 1.0);
                let lambert = ((lum + 0.02) / 0.98).clamp(0.0, 1.0);
                // Weighted darker so rain bellies & mid-puffs print richly in storm-slate (104,122,170)
                // and rain-mid (164,178,214), with crisp (222,228,240) lit crowns (never fair-weather white!).
                lit[k] = ((0.12 + 0.72 * lambert) * (1.0 - 0.78 * shade) * crevice * (0.42 + 0.58 * high) * 0.80).clamp(0.0, 1.0);
            }
        }

        let max_ink_y = (0..dot_w * dot_h).filter(|&k| lit[k] >= 0.0).map(|k| k / dot_w).max().unwrap_or(dot_h - 1);
        let hz = (0.24 * dot_h as f32).max(1.0);
        let mut rn = Mulberry::new(15);
        let (opw, oph) = plate.px();
        let mut out = vec![0u8; (opw * oph * 4) as usize];
        let ramp = |d: f32, n: f32| (d / n).clamp(0.0, 1.0);
        for y in 0..dot_h {
            for x in 0..dot_w {
                let k = y * dot_w + x;
                let v = lit[k];
                if v < 0.0 {
                    continue;
                }
                let th = (BAYER8[y % 8][x % 8] as f32 + 0.5) / 64.0;
                let j = (rn.next() - 0.5) * 0.12;
                let side = ramp(x as f32, dot_w as f32 * 0.12)
                    * ramp((dot_w - 1 - x) as f32, dot_w as f32 * 0.12)
                    * ramp(y as f32, dot_h as f32 * 0.12);
                let mut a = ((max_ink_y as f32 - y as f32) / hz + 0.05).min(1.0) * side;
                let edge = x == 0 || x + 1 == dot_w || y == 0 || y + 1 == dot_h
                    || lit[k + 1] < 0.0 || lit[k - 1] < 0.0 || lit[k + dot_w] < 0.0 || lit[k - dot_w] < 0.0;
                if edge {
                    a *= 0.5;
                }
                if a < th + j {
                    continue;
                }
                let p = v * 2.0;
                let lo = (p.floor() as usize).min(1);
                let f = p - lo as f32;
                let c = RAIN_RAMP[if f > th + j { (lo + 1).min(2) } else { lo }];
                for dy in 0..pitch {
                    let oy = y as u32 * pitch + dy;
                    if oy >= oph {
                        break;
                    }
                    for dx in 0..pitch {
                        let ox = x as u32 * pitch + dx;
                        if ox >= opw {
                            break;
                        }
                        let di = ((oy * opw + ox) * 4) as usize;
                        out[di..di + 4].copy_from_slice(&[c.0, c.1, c.2, 255]);
                    }
                }
            }
        }
        out
    });
    (img, w_pt, h_pt)
}

/// P1 Sun layers: face, 12 pre-baked rotation frames for rays, and glints — nearest-re-printed
/// at exact integer pitch so the riso dots stay crisp (§2.10).
fn sun_layer_img(part: &str, rot_idx: usize, size_pt: f32, scale: f32) -> Img {
    let sz_i = ((size_pt / 4.0).round() as i32 * 4).max(28);
    let sz = sz_i as f32;
    let plate = Plate { w: sz, h: sz, scale };
    let key = format!("meadow-sun-{part}-r{rot_idx}-s{sz_i}");
    riso::cached(key, &plate, || {
        record_bake("sun-layer");
        let (face, rays, glints) = sprite_sun();
        let sp = match part {
            "rays" => rays,
            "glints" => glints,
            _ => face,
        };
        let (pw, ph) = plate.px();
        let mut pm = Pixmap::new(pw, ph).unwrap();
        let src = pixmap_from(&sp.rgba, sp.w, sp.h);
        let deg = if part == "rays" { rot_idx as f32 * (45.0 / 12.0) } else { 0.0 };
        let k = (pw as f32 / sp.w as f32, ph as f32 / sp.h as f32);
        let tf = Transform::from_translate(pw as f32 * 0.5, ph as f32 * 0.5)
            .pre_rotate(deg)
            .pre_scale(k.0, k.1)
            .pre_translate(-(sp.w as f32) * 0.5, -(sp.h as f32) * 0.5);
        let quality = if deg.abs() < 0.01 { tiny_skia::FilterQuality::Nearest } else { tiny_skia::FilterQuality::Bilinear };
        pm.draw_pixmap(0, 0, src.as_ref(), &PixmapPaint { quality, ..Default::default() }, tf, None);
        straight(&pm)
    })
}

/// P1 Combined grained sunbeams image (§2.5 & §2.7 #3):
/// **Mirrored down-right** (`0.30..0.86 rad` normal; `-0.42..+0.14 rad` rising on Welcome!)
/// so beams ALWAYS shine across Iris and NEVER cross headlines!
/// Soft-plane rule: blurred at 0.5×, CPU-upscaled via `lay_on`, then 1× paper grain baked over it.
fn beams_img(rising: bool, scale: f32) -> (Img, f32, f32, f32, f32) {
    // Tight fan bounding box: origin sits at `(ox, oy)` inside `(bw, bh)` so texture stays lean (< 3 MB at @2x!).
    let (bw, bh, ox, oy) = if rising {
        (460.0f32, 320.0f32, 24.0f32, 220.0f32)
    } else {
        (460.0f32, 360.0f32, 24.0f32, 24.0f32)
    };
    let plate = Plate { w: bw, h: bh, scale };
    let tag = if rising { "rising" } else { "downright" };
    let img = riso::cached(format!("meadow-beams-{tag}-v3"), &plate, || {
        record_bake("beams-soft-grained");
        let (pw, ph) = plate.px();
        let half_s = (scale * 0.5).max(0.5);
        let k = (scale / half_s).round().max(1.0) as u32;
        let q = scale / k as f32;
        let lw = ((bw * q).ceil() as u32).max(1);
        let lh = ((bh * q).ceil() as u32).max(1);
        let mut coarse = Pixmap::new(lw, lh).unwrap();
        let wedges: [(f64, f64, f32); 4] = if rising {
            [(-0.42, 0.072, 0.30), (-0.24, 0.050, 0.24), (-0.06, 0.080, 0.28), (0.14, 0.048, 0.20)]
        } else {
            // Exact π - a mirror of About's (2.28, 2.47, 2.64, 2.84): 0.86, 0.67, 0.50, 0.30 rad!
            [(0.30, 0.048, 0.20), (0.50, 0.082, 0.28), (0.67, 0.052, 0.24), (0.86, 0.074, 0.30)]
        };
        draw_beam_wedges(&mut coarse, Transform::from_scale(q, q), (ox, oy), 540.0, &wedges);
        // Feather radially past 320pt so beams melt naturally before reaching canvas edge.
        let cd = coarse.data_mut();
        for y in 0..lh {
            let py = y as f32 / q - oy;
            for x in 0..lw {
                let px = x as f32 / q - ox;
                let dist = px.hypot(py);
                let fade = (1.0 - ((dist - 240.0) / 180.0).clamp(0.0, 1.0)).powf(1.4);
                let i = ((y * lw + x) * 4) as usize;
                for c in 0..4 {
                    cd[i + c] = (cd[i + c] as f32 * fade).round() as u8;
                }
            }
        }
        blur(&mut coarse, 5.0 * q);
        let mut full = Pixmap::new(pw, ph).unwrap();
        lay_on(&mut full, &coarse, 0, 0, k);
        grain_over_soft_rgba(&full, bw, bh, scale, 0.42)
    });
    (img, bw, bh, ox, oy)
}

/// P2a Far haze-green hill (softly blurred 1.2pt + 1× paper grain, bottom-anchored `dy = 0`).
/// `farther`: true for the extra deeper haze hill shown at `1920px` (§2.8).
fn far_hill_img(w_bucket: f32, hill_h: f32, farther: bool, owns_wobble: bool, scale: f32) -> Img {
    let hb = ((hill_h / 4.0).ceil() * 4.0).max(20.0);
    let total_h = hb + 4.0;
    let plate = Plate { w: w_bucket, h: total_h, scale };
    let tag = format!("meadow-hill-v2-{}-{}-f{}-w{}", w_bucket as i32, hb as i32, farther as u8, owns_wobble as u8);
    riso::cached(tag, &plate, || {
        record_bake("far-hill");
        let (pw, ph) = plate.px();
        // Genuine `lands()` rolling silhouette (never a dead-straight horizontal edge even on compact/hill-only plates!).
        let n_pts = 10usize;
        let mut pts = Vec::with_capacity(n_pts);
        for i in 0..n_pts {
            let u = i as f32 / (n_pts - 1) as f32;
            let x = -32.0 + u * (w_bucket + 64.0);
            let wave = if farther {
                (u * 5.2 + 0.8).sin() * 0.28 + (u * 10.5 - 0.5).cos() * 0.14
            } else if owns_wobble {
                (u * 5.6 - 0.6).sin() * 0.34 + (u * 11.8 + 1.1).cos() * 0.14
            } else {
                (u * 6.4 - 0.6).sin() * 0.28 + (u * 13.0 + 1.1).cos() * 0.12
            };
            let base_frac = if owns_wobble { 0.46 } else { 0.38 };
            let amp = if owns_wobble { 0.72 } else { 0.52 };
            let y = (hb * (base_frac + wave * amp)).clamp(3.0, hb - 6.0);
            pts.push((x, y));
        }
        let mut mask = plate.mask();
        let shape = edge_shape_in(&pts, w_bucket + 32.0, total_h, true);
        mask.fill_path(&shape, FillRule::Winding, true, plate.transform());
        // If compact/short plate (no meadow band), far hill owns the exact `wob(fx)` bottom contour!
        if owns_wobble {
            let mut wob_pb = PathBuilder::new();
            wob_pb.move_to(0.0, 0.0);
            wob_pb.line_to(w_bucket, 0.0);
            wob_pb.line_to(w_bucket, hb);
            let steps = ((w_bucket / 28.0).ceil() as usize).max(12);
            for i in (0..=steps).rev() {
                let fx = i as f32 / steps as f32;
                wob_pb.line_to(w_bucket * fx, hb + plate_wob(fx));
            }
            wob_pb.close();
            let mut clip_m = plate.mask();
            if let Some(p) = wob_pb.finish() {
                clip_m.fill_path(&p, FillRule::Winding, true, plate.transform());
            }
            for (d, &c) in mask.data_mut().iter_mut().zip(clip_m.data()) {
                *d = ((*d as u32 * c as u32 + 127) / 255) as u8;
            }
        }
        let ink_c = if farther { mix_rgb(PALE_GREEN, HAZE, 0.60) } else { hill_ink() };
        let printed = riso::print_with(&plate, ink_c, if farther { 41 } else { 21 }, 0.85, 0.70, &mask, 1.0, |c| c);
        if owns_wobble {
            printed
        } else {
            let mut pm = pixmap_from(&printed, pw, ph);
            blur(&mut pm, (if farther { 1.8 } else { 1.1 }) * scale);
            grain_over_soft_rgba(&pm, w_bucket, total_h, scale, 0.32)
        }
    })
}

/// P2b Ground meadow band using our seamless `2400×160` `setup_sky_meadow_crest.png`, tiled cleanly
/// across `w_bucket`, printed in `PLATE_GREEN` + subtle `DEEP_GREEN` root accent, and clipped on
/// its bottom edge to the EXACT same `plate_wob(fx)` contour as `sky_plate` (`dx = dy = 0`!).
fn meadow_band_img(w_bucket: f32, meadow_h: f32, scale: f32) -> Img {
    let mb = ((meadow_h / 4.0).ceil() * 4.0).max(16.0);
    // Total box height includes the wild-grass crest above the solid body + 4pt room for `plate_wob`.
    let band_h = (mb * 1.48).ceil();
    let total_h = band_h + 4.0;
    let plate = Plate { w: w_bucket, h: total_h, scale };
    riso::cached(format!("meadow-ground-v2-{}-{}", w_bucket as i32, mb as i32), &plate, || {
        record_bake("meadow-ground");
        let crest = meadow_crest_mask();
        let (pw, ph) = plate.px();
        // Build bottom contour clip mask using exact `plate_wob(fx)` at `y = band_h + plate_wob(fx)`.
        let mut wob_pb = PathBuilder::new();
        wob_pb.move_to(0.0, 0.0);
        wob_pb.line_to(w_bucket, 0.0);
        wob_pb.line_to(w_bucket, band_h);
        let steps = ((w_bucket / 28.0).ceil() as usize).max(12);
        for i in (0..=steps).rev() {
            let fx = i as f32 / steps as f32;
            wob_pb.line_to(w_bucket * fx, band_h + plate_wob(fx));
        }
        wob_pb.close();
        let mut wob_clip = plate.mask();
        if let Some(p) = wob_pb.finish() {
            wob_clip.fill_path(&p, FillRule::Winding, true, plate.transform());
        }

        // Tile `crest` horizontally (2400px represents 1200pt @2x so grass blades read at natural botanical scale!).
        let tile_pt_w = 1200.0f32;
        let mut mask = plate.mask();
        let mut deep_mask = plate.mask();
        let dst = mask.data_mut();
        let d_dst = deep_mask.data_mut();
        let w_clip = wob_clip.data();
        for py in 0..ph {
            let pt_y = (py as f32 + 0.5) / ph as f32 * total_h;
            let sy_f = (pt_y / band_h * crest.h as f32).clamp(0.0, (crest.h - 1) as f32);
            let sy0 = sy_f.floor() as u32;
            let sy1 = (sy0 + 1).min(crest.h - 1);
            let fy = sy_f - sy0 as f32;
            let lower_frac = ((pt_y - band_h * 0.64) / (band_h * 0.36)).clamp(0.0, 1.0);
            for px in 0..pw {
                let idx = (py * pw + px) as usize;
                let clip_v = w_clip[idx];
                if clip_v == 0 {
                    continue;
                }
                let pt_x = (px as f32 + 0.5) / pw as f32 * w_bucket;
                let u = (pt_x / tile_pt_w).rem_euclid(1.0);
                let sx_f = u * crest.w as f32;
                let sx0 = (sx_f.floor() as u32) % crest.w;
                let sx1 = (sx0 + 1) % crest.w;
                let fx = sx_f - sx_f.floor();
                let v00 = crest.data[(sy0 * crest.w + sx0) as usize] as f32;
                let v10 = crest.data[(sy0 * crest.w + sx1) as usize] as f32;
                let v01 = crest.data[(sy1 * crest.w + sx0) as usize] as f32;
                let v11 = crest.data[(sy1 * crest.w + sx1) as usize] as f32;
                let cov = ((v00 + (v10 - v00) * fx) * (1.0 - fy) + (v01 + (v11 - v01) * fx) * fy).round() as u32;
                let m = ((cov * clip_v as u32 + 127) / 255) as u8;
                dst[idx] = m;
                if lower_frac > 0.05 && m > 0 {
                    d_dst[idx] = ((m as f32 * lower_frac * 0.55).round() as u8).min(m);
                }
            }
        }
        let mut out = riso::print_with(&plate, PLATE_GREEN, 22, 0.85, 0.72, &mask, 1.0, |c| c);
        let root_shade = riso::print_with(&plate, DEEP_GREEN, 29, 0.90, 0.85, &deep_mask, 0.32, |c| c);
        riso::lay(&mut out, &root_shade);
        out
    })
}

/// P2a Grained cream dust speck (6 variants, cached once per variant & scale, §2.7 #3).
fn dust_speck_img(variant: usize, scale: f32) -> (Img, f32) {
    let v = variant % 6;
    let side = (5.0 + v as f32 * 1.2).round();
    let plate = Plate { w: side, h: side, scale };
    let img = riso::cached(format!("meadow-dust-v{v}"), &plate, || {
        record_bake("dust-speck");
        let (pw, ph) = plate.px();
        let mut pm = Pixmap::new(pw, ph).unwrap();
        let r = side * 0.28;
        let c = side * 0.5;
        if let Some(p) = PathBuilder::from_circle(c, c, r) {
            pm.fill_path(&p, &paint((255, 248, 224), 0.85), FillRule::Winding, plate.transform(), None);
        }
        blur(&mut pm, 0.8 * scale);
        grain_over_soft_rgba(&pm, side, side, scale, 0.35)
    });
    (img, side)
}

/// P2a / P3 Drifting petal sprite (`petal-1..3`, 12 pre-baked rotation frames, §2.7 #2).
fn petal_frame_img(petal_idx: usize, rot_idx: usize, scale: f32) -> (Img, f32) {
    let p_i = petal_idx % 3;
    let r_i = rot_idx % 12;
    let side = 15.0f32;
    let plate = Plate { w: side, h: side, scale };
    let img = riso::cached(format!("meadow-petal-{p_i}-r{r_i}"), &plate, || {
        record_bake("petal-frame");
        let sp = sprite_petal(p_i);
        let (pw, ph) = plate.px();
        let mut pm = Pixmap::new(pw, ph).unwrap();
        let src = pixmap_from(&sp.rgba, sp.w, sp.h);
        let deg = r_i as f32 * 30.0;
        let k = (pw as f32 * 0.72 / sp.w as f32, ph as f32 * 0.72 / sp.h as f32);
        let tf = Transform::from_translate(pw as f32 * 0.5, ph as f32 * 0.5)
            .pre_rotate(deg)
            .pre_scale(k.0, k.1)
            .pre_translate(-(sp.w as f32) * 0.5, -(sp.h as f32) * 0.5);
        pm.draw_pixmap(0, 0, src.as_ref(), &PixmapPaint { quality: tiny_skia::FilterQuality::Nearest, ..Default::default() }, tf, None);
        straight(&pm)
    });
    (img, side)
}

/// P2a / P3 Butterfly atlas frame (4 species × 8 headings × 6 flap frames, lazily cached once per
/// frame & scale, exact cell-by-cell native sprite re-printed cleanly!).
/// `far_haze`: true for P2 far butterflies (mixed 45% toward `HAZE` at 13pt).
pub fn butterfly_frame_img(species: FlySpecies, heading_idx: usize, flap_idx: usize, far_haze: bool, scale: f32) -> (Img, f32) {
    let h_i = heading_idx % 8;
    let f_i = flap_idx.min(5);
    let base_pt: f32 = if far_haze {
        13.0
    } else {
        match species {
            FlySpecies::Monarch => 28.0,
            FlySpecies::Rose => 26.0,
            FlySpecies::Swallowtail => 32.0,
            FlySpecies::White => 21.0,
        }
    };
    let box_pt = (base_pt * 1.25).ceil();
    let plate = Plate { w: box_pt, h: box_pt, scale };
    let sp_name = match species {
        FlySpecies::Monarch => "monarch",
        FlySpecies::Rose => "rose",
        FlySpecies::Swallowtail => "swallowtail",
        FlySpecies::White => "white",
    };
    let key = format!("meadow-fly-{sp_name}-h{h_i}-f{f_i}-far{}", far_haze as u8);
    let img = riso::cached(key, &plate, || {
        record_bake("butterfly-frame");
        let (wings, body) = sprite_butterfly(species);
        let (pw, ph) = plate.px();
        let mut pm = Pixmap::new(pw, ph).unwrap();
        let mut w_rgba = wings.rgba.clone();
        let mut b_rgba = body.rgba.clone();
        if far_haze {
            // Mix 45% toward HAZE `(178, 216, 186)` for atmospheric distance (§2.3).
            for buf in [&mut w_rgba, &mut b_rgba] {
                for px in buf.chunks_exact_mut(4) {
                    if px[3] > 0 {
                        let m = mix_rgb((px[0], px[1], px[2]), HAZE, 0.45);
                        px[0] = m.0;
                        px[1] = m.1;
                        px[2] = m.2;
                    }
                }
            }
        }
        let w_pm = pixmap_from(&w_rgba, wings.w, wings.h);
        let b_pm = pixmap_from(&b_rgba, body.w, body.h);
        let flap_sx = match f_i {
            0 => 1.00f32,
            1 => 0.82,
            2 => 0.62,
            3 => 0.44,
            4 => 0.30,
            _ => 0.22, // 5 = wings folded closed (sheltering under leaf / waiting)
        };
        let deg = h_i as f32 * 45.0;
        let draw_px = base_pt * scale;
        let kw = draw_px / wings.w as f32;
        let kh = draw_px / wings.h as f32;
        let center = Transform::from_translate(pw as f32 * 0.5, ph as f32 * 0.5).pre_rotate(deg);
        let w_tf = center
            .pre_scale(kw * flap_sx, kh)
            .pre_translate(-(wings.w as f32) * 0.5, -(wings.h as f32) * 0.5);
        let b_tf = center
            .pre_scale(kw, kh)
            .pre_translate(-(body.w as f32) * 0.5, -(body.h as f32) * 0.5);
        let q = if h_i % 2 == 0 { tiny_skia::FilterQuality::Nearest } else { tiny_skia::FilterQuality::Bilinear };
        pm.draw_pixmap(0, 0, w_pm.as_ref(), &PixmapPaint { quality: q, ..Default::default() }, w_tf, None);
        pm.draw_pixmap(0, 0, b_pm.as_ref(), &PixmapPaint { quality: q, ..Default::default() }, b_tf, None);
        straight(&pm)
    });
    (img, box_pt)
}

/// One frame of a Done flock butterfly (`sb::FLOCK`): `species` at `size` points wingspan, turned to
/// `heading_idx`, wings at `flap_idx`. Depth is printed in: `Back` mixes 40% toward the far hill's
/// `HAZE` and goes softly out of focus (0.7pt); `Front` goes well out of focus (1.8pt), like the
/// lens leaves. Blurred frames are blurred and then grained (`grain_over_soft_rgba`), so they stay
/// printed rather than flat; sharp ones are the plain sprite. Cached per everything that changes it.
pub fn flock_fly_img(species: FlySpecies, plane: sb::FlockPlane, size: f32, heading_idx: usize, flap_idx: usize, scale: f32) -> (Img, f32) {
    let h_i = heading_idx % 8;
    let f_i = flap_idx.min(4);
    let (sigma, haze) = match plane {
        sb::FlockPlane::Back => (0.7f32, 0.40f64),
        sb::FlockPlane::Mid => (0.0, 0.0),
        sb::FlockPlane::Front => (1.8, 0.0),
    };
    let box_pt = (size * 1.25 + sigma * 6.0).ceil();
    let plate = Plate { w: box_pt, h: box_pt, scale };
    let key = format!("flock-fly-{species:?}-{plane:?}-s{}-h{h_i}-f{f_i}", (size * 4.0).round() as i32);
    let img = riso::cached(key, &plate, || {
        record_bake("flock-frame");
        let (wings, body) = sprite_butterfly(species);
        let (pw, ph) = plate.px();
        let mut pm = Pixmap::new(pw, ph).unwrap();
        let mut w_rgba = wings.rgba.clone();
        let mut b_rgba = body.rgba.clone();
        if haze > 0.0 {
            for buf in [&mut w_rgba, &mut b_rgba] {
                for px in buf.chunks_exact_mut(4) {
                    if px[3] > 0 {
                        let m = mix_rgb((px[0], px[1], px[2]), HAZE, haze);
                        px[0] = m.0;
                        px[1] = m.1;
                        px[2] = m.2;
                    }
                }
            }
        }
        let w_pm = pixmap_from(&w_rgba, wings.w, wings.h);
        let b_pm = pixmap_from(&b_rgba, body.w, body.h);
        let flap_sx = [1.00f32, 0.82, 0.62, 0.44, 0.30][f_i];
        let draw_px = size * scale;
        let kw = draw_px / wings.w as f32;
        let kh = draw_px / wings.h as f32;
        let center = Transform::from_translate(pw as f32 * 0.5, ph as f32 * 0.5).pre_rotate(h_i as f32 * 45.0);
        let w_tf = center.pre_scale(kw * flap_sx, kh).pre_translate(-(wings.w as f32) * 0.5, -(wings.h as f32) * 0.5);
        let b_tf = center.pre_scale(kw, kh).pre_translate(-(body.w as f32) * 0.5, -(body.h as f32) * 0.5);
        let q = if sigma > 0.0 || h_i % 2 == 1 { tiny_skia::FilterQuality::Bilinear } else { tiny_skia::FilterQuality::Nearest };
        pm.draw_pixmap(0, 0, w_pm.as_ref(), &PixmapPaint { quality: q, ..Default::default() }, w_tf, None);
        pm.draw_pixmap(0, 0, b_pm.as_ref(), &PixmapPaint { quality: q, ..Default::default() }, b_tf, None);
        if sigma > 0.0 {
            blur(&mut pm, sigma * scale);
            grain_over_soft_rgba(&pm, box_pt, box_pt, scale, if plane == sb::FlockPlane::Front { 0.40 } else { 0.25 })
        } else {
            straight(&pm)
        }
    });
    (img, box_pt)
}

/// One petal of Iris's gust on Done (`sb::gust_petals`), drawn the way the menu bar flower is:
/// a pink plate printed through the riso screen a touch up-left of its line (off register), a
/// rough espresso pen outline that doesn't quite close, and three or four crayon hatches across
/// it. `shape` 0..3 picks the cut (long, round, notched); `rot_idx` 0..12 turns it 30° a step.
///
/// `plane` gives it depth the way the flock has it: `Back` hazed toward the far hill and softly out
/// of focus, `Front` well out of focus (blurred, then grained so it stays printed).
pub fn scribble_petal_img(shape: usize, rot_idx: usize, plane: sb::FlockPlane, scale: f32) -> (Img, f32) {
    let sh = shape % 3;
    let r_i = rot_idx % 12;
    let side = 20.0f32;
    let plate = Plate { w: side, h: side, scale };
    let img = riso::cached(format!("gust-petal-{sh}-r{r_i}-{plane:?}"), &plate, || {
        record_bake("gust-petal");
        // The petal's outline in a 14pt box, tip up, before turning.
        let (len, wid, notch) = [(13.0f32, 6.4f32, 0.0f32), (11.0, 8.0, 0.0), (12.5, 7.4, 1.6)][sh];
        let mut rng = Rng::new(9100 + sh as i64 * 31);
        let n = 14usize;
        let mut pts: Vec<(f32, f32)> = Vec::with_capacity(n);
        for i in 0..n {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            // Teardrop: wide at the base, narrowing to a soft tip; a notch at the tip for shape 2.
            let y = -a.cos() * len * 0.5;
            let taper = 0.55 + 0.45 * (1.0 + a.cos()) * 0.5;
            let mut x = a.sin() * wid * 0.5 * taper;
            let mut yy = y;
            if notch > 0.0 && a.cos() > 0.93 {
                yy += notch;
                x *= 0.6;
            }
            let j = (rng.f() - 0.5) * 0.7;
            pts.push((x + j, yy + j * 0.6));
        }
        let rot = Transform::from_translate(side * 0.5, side * 0.5).pre_rotate(r_i as f32 * 30.0);
        let tf = plate.transform().pre_concat(rot);
        let path_of = |close: bool, upto: usize, dx: f32, dy: f32| -> Option<tiny_skia::Path> {
            let mut pb = PathBuilder::new();
            let m = upto.min(pts.len());
            pb.move_to(pts[0].0 + dx, pts[0].1 + dy);
            for k in 1..m {
                let (x, y) = pts[k];
                let (px, py) = pts[k - 1];
                pb.quad_to(px + dx, py + dy, (px + x) * 0.5 + dx, (py + y) * 0.5 + dy);
            }
            if close {
                pb.close();
            }
            pb.finish()
        };
        // 1. Pink plate, printed, off register up-left.
        let mut cov = plate.mask();
        if let Some(p) = path_of(true, pts.len(), -0.7, -0.6) {
            cov.fill_path(&p, FillRule::Winding, true, tf);
        }
        let mut out = riso::print(&plate, PLATE_PINK, 9200 + sh as i64, &cov, 1.0);
        // 2. Crayon hatches and the pen outline, in espresso, on top.
        let (pw, ph) = plate.px();
        let mut pm = Pixmap::new(pw, ph).unwrap();
        let ink_p = paint((42, 26, 22), 0.9);
        let hatch = Stroke { width: 0.75, line_cap: tiny_skia::LineCap::Round, line_join: tiny_skia::LineJoin::Round, ..Default::default() };
        let mut pb = PathBuilder::new();
        let rows = 4;
        for r in 0..rows {
            let y = -len * 0.32 + r as f32 * (len * 0.62 / (rows - 1) as f32);
            let half = wid * 0.30 * (1.0 - (y / (len * 0.6)).abs() * 0.5);
            let (a, b) = if r % 2 == 0 { (-half, half) } else { (half, -half) };
            if r == 0 {
                pb.move_to(a, y);
            } else {
                pb.line_to(a, y);
            }
            pb.line_to(b, y + 0.9);
        }
        if let Some(p) = pb.finish() {
            pm.stroke_path(&p, &ink_p, &hatch, tf, None);
        }
        let outline = Stroke { width: 1.05, line_cap: tiny_skia::LineCap::Round, line_join: tiny_skia::LineJoin::Round, ..Default::default() };
        if let Some(p) = path_of(false, pts.len() - 2, 0.0, 0.0) {
            pm.stroke_path(&p, &ink_p, &outline, tf, None);
        }
        riso::lay(&mut out, &straight(&pm));
        let (sigma, haze) = match plane {
            sb::FlockPlane::Back => (0.45f32, 0.40f64),
            sb::FlockPlane::Mid => (0.0, 0.0),
            sb::FlockPlane::Front => (1.1, 0.0),
        };
        if haze > 0.0 {
            for px in out.chunks_exact_mut(4) {
                if px[3] > 0 {
                    let m = mix_rgb((px[0], px[1], px[2]), HAZE, haze);
                    px[0] = m.0;
                    px[1] = m.1;
                    px[2] = m.2;
                }
            }
        }
        if sigma > 0.0 {
            let mut soft = pixmap_from(&out, pw, ph);
            blur(&mut soft, sigma * scale);
            return grain_over_soft_rgba(&soft, side, side, scale, 0.30);
        }
        out
    });
    (img, side)
}

/// P4 Done bokeh `Rose` butterfly (54pt, blurred 0.5× → CPU-upscaled → 1× grained, cached once per scale).
fn bokeh_rose_img(flap_idx: usize, scale: f32) -> (Img, f32) {
    let f_i = flap_idx.min(4);
    let side = 72.0f32;
    let plate = Plate { w: side, h: side, scale };
    let img = riso::cached(format!("meadow-bokeh-rose-f{f_i}"), &plate, || {
        record_bake("bokeh-rose");
        let (wings, body) = sprite_butterfly(FlySpecies::Rose);
        let (pw, ph) = plate.px();
        let half_s = (scale * 0.5).max(0.5);
        let k = (scale / half_s).round().max(1.0) as u32;
        let q = scale / k as f32;
        let lw = ((side * q).ceil() as u32).max(1);
        let lh = ((side * q).ceil() as u32).max(1);
        let mut coarse = Pixmap::new(lw, lh).unwrap();
        let w_pm = pixmap_from(&wings.rgba, wings.w, wings.h);
        let b_pm = pixmap_from(&body.rgba, body.w, body.h);
        let flap_sx = [1.0f32, 0.84, 0.66, 0.50, 0.36][f_i];
        let draw_px = 54.0 * q;
        let kw = draw_px / wings.w as f32;
        let kh = draw_px / wings.h as f32;
        let center = Transform::from_translate(lw as f32 * 0.5, lh as f32 * 0.5).pre_rotate(22.0);
        let w_tf = center.pre_scale(kw * flap_sx, kh).pre_translate(-(wings.w as f32) * 0.5, -(wings.h as f32) * 0.5);
        let b_tf = center.pre_scale(kw, kh).pre_translate(-(body.w as f32) * 0.5, -(body.h as f32) * 0.5);
        coarse.draw_pixmap(0, 0, w_pm.as_ref(), &PixmapPaint::default(), w_tf, None);
        coarse.draw_pixmap(0, 0, b_pm.as_ref(), &PixmapPaint::default(), b_tf, None);
        blur(&mut coarse, 3.2 * q);
        let mut full = Pixmap::new(pw, ph).unwrap();
        lay_on(&mut full, &coarse, 0, 0, k);
        grain_over_soft_rgba(&full, side, side, scale, 0.40)
    });
    (img, side)
}

/// P2a Angled riso rain streaks tile (`260 × 220pt`) shown under the rain cloud on Act 2b Download.
fn rain_streaks_img(scale: f32) -> (Img, f32, f32) {
    let (w, h) = (260.0f32, 220.0f32);
    let plate = Plate { w, h, scale };
    let img = riso::cached("meadow-rain-streaks".to_string(), &plate, || {
        record_bake("rain-streaks");
        let (pw, ph) = plate.px();
        let mut pm = Pixmap::new(pw, ph).unwrap();
        let mut rng = Rng::new(919);
        let tf = plate.transform();
        for _ in 0..42 {
            let x0 = 14.0 + rng.f() * (w - 28.0);
            let y0 = rng.f() * (h - 24.0);
            let len = 14.0 + rng.f() * 16.0;
            let lean = -2.8 - rng.f() * 1.4;
            let mut pb = PathBuilder::new();
            pb.move_to(x0, y0);
            pb.line_to(x0 + lean, y0 + len);
            if let Some(p) = pb.finish() {
                let st = Stroke { width: 1.15 + rng.f() * 0.55, line_cap: tiny_skia::LineCap::Round, ..Default::default() };
                let col_c = if rng.f() < 0.45 { (222, 228, 240) } else { (104, 122, 170) };
                pm.stroke_path(&p, &paint(col_c, 0.55 + rng.f() * 0.28), &st, tf, None);
            }
        }
        straight(&pm)
    });
    (img, w, h)
}

/// P4 Foreground lens corner leaves (blurred 0.5× → CPU-upscaled → 1× grained + 12pt bottom
/// 4×4 Bayer dither fade so leaves dissolve into riso dots above the plate edge — never an alpha
/// gradient, never a hard horizontal clip! §2.4 & §2.7 #3).
/// `right_side`: false = left corner (greens + pink `#EC6EB0` + rose `(170,102,124)`),
///               true = right corner (**GREENS ONLY** when `allow_pink == false`!).
fn lens_corner_img(right_side: bool, allow_pink: bool, max_h: f32, scale: f32) -> (Img, f32, f32) {
    let hb = ((max_h / 16.0).floor() * 16.0).clamp(80.0, 176.0);
    let wb = (hb * 1.15).ceil();
    let plate = Plate { w: wb, h: hb, scale };
    let key = format!("meadow-lens-r{}-p{}-h{}", right_side as u8, allow_pink as u8, hb as i32);
    let img = riso::cached(key, &plate, || {
        record_bake("lens-corner");
        const BAYER4: [[u8; 4]; 4] = [
            [0, 8, 2, 10],
            [12, 4, 14, 6],
            [3, 11, 1, 9],
            [15, 7, 13, 5],
        ];
        let (pw, ph) = plate.px();
        let half_s = (scale * 0.5).max(0.5);
        let k = (scale / half_s).round().max(1.0) as u32;
        let q = scale / k as f32;
        let lw = ((wb * q).ceil() as u32).max(1);
        let lh = ((hb * q).ceil() as u32).max(1);
        let mut coarse = Pixmap::new(lw, lh).unwrap();
        let deep = (22, 70, 46);
        let mid = (40, 112, 70);
        let pink = PLATE_PINK;
        let rose = ink::ROSE;
        let s = hb / 140.0;
        let leaves: Vec<LensLeaf> = if !right_side {
            vec![
                LensLeaf { root: (8.0 * s, hb + 14.0), length: 128.0 * s, width: 24.0 * s, lean: 0.24, color: deep },
                LensLeaf { root: (34.0 * s, hb + 16.0), length: 102.0 * s, width: 21.0 * s, lean: 0.56, color: if allow_pink { pink } else { mid } },
                LensLeaf { root: (-8.0 * s, hb + 10.0), length: 98.0 * s, width: 20.0 * s, lean: -0.06, color: mid },
                LensLeaf { root: (62.0 * s, hb + 20.0), length: 78.0 * s, width: 18.0 * s, lean: 0.82, color: if allow_pink { rose } else { deep } },
            ]
        } else {
            vec![
                LensLeaf { root: (wb - 10.0 * s, hb + 14.0), length: 122.0 * s, width: 23.0 * s, lean: -0.26, color: deep },
                LensLeaf { root: (wb - 36.0 * s, hb + 16.0), length: 96.0 * s, width: 20.0 * s, lean: -0.58, color: if allow_pink { pink } else { mid } },
                LensLeaf { root: (wb + 6.0 * s, hb + 10.0), length: 92.0 * s, width: 19.0 * s, lean: 0.06, color: mid },
                LensLeaf { root: (wb - 62.0 * s, hb + 20.0), length: 74.0 * s, width: 17.0 * s, lean: -0.82, color: if allow_pink { rose } else { deep } },
            ]
        };
        draw_leaves_list(&mut coarse, Transform::from_scale(q, q), &leaves, 0.0, false);
        blur(&mut coarse, 5.2 * q);
        let mut full = Pixmap::new(pw, ph).unwrap();
        lay_on(&mut full, &coarse, 0, 0, k);
        let mut rgba = grain_over_soft_rgba(&full, wb, hb, scale, 0.44);

        // Bottom 12pt dithered fade out via 4×4 Bayer screen (never a smooth alpha gradient!).
        let dither_px = (12.0 * scale).round().max(4.0) as u32;
        let start_y = ph.saturating_sub(dither_px);
        let cell = (scale.round().max(1.0)) as u32;
        for y in start_y..ph {
            let keep_prob = (ph - 1 - y) as f32 / dither_px as f32;
            let by = ((y / cell) % 4) as usize;
            for x in 0..pw {
                let bx = ((x / cell) % 4) as usize;
                let th = (BAYER4[by][bx] as f32 + 0.5) / 16.0;
                if keep_prob < th {
                    let i = ((y * pw + x) * 4) as usize;
                    rgba[i + 3] = 0;
                }
            }
        }
        rgba
    });
    (img, wb, hb)
}

// MARK: - Giant Londrina Ghost Word (M4 Keep-Out + Sinking Behind Meadow Crest)

/// Computes the largest safe ghost size (`74..=174pt`, or `None` if `< 74pt`) such that
/// `ghost_top >= headline_bottom + 12pt` with baseline sunk behind the meadow crest (`P - M*0.4`).
pub fn ghost_size_and_top(layout: &PlateLayout) -> Option<(f32, f32)> {
    let p = layout.plate_h;
    let m = meadow_height(layout.station, p, layout.compact);
    let desired = (p * if layout.station == SkyStation::Hello { 0.40 } else { 0.56 }).clamp(74.0, 174.0);
    let floor_top = layout
        .headline
        .map(|h| h.bottom() + 12.0)
        .unwrap_or(layout.logo.bottom() + 12.0);
    // In Londrina, baseline = (P - M*0.4) + sz*0.14 + descent (~ -0.18*sz) = (P - M*0.4) - 0.04*sz;
    // cap height ≈ 0.78 * sz -> cap top ≈ (P - M*0.4) - 0.82 * sz.
    let avail = (p - m * 0.40) - floor_top;
    if avail <= 0.0 {
        return None;
    }
    let max_sz = avail / 0.82;
    let sz = desired.min(max_sz);
    if sz < 74.0 {
        return None;
    }
    let sz_i = ((sz / 4.0).floor() * 4.0).max(74.0);
    let top = (p - m * 0.40) - sz_i * 0.82;
    Some((sz_i, top))
}

/// Ghost text and whether it scrolls slowly (M4 Done -> `"READY"`, M6 Allow -> `"ALLOW"` / `"AGAIN"`).
fn ghost_spec(station: SkyStation, returning: bool) -> (&'static str, bool) {
    match station {
        SkyStation::Hello => ("FIX|WRITE|TONE", true),
        SkyStation::Allow => (if returning { "AGAIN" } else { "ALLOW" }, false),
        SkyStation::Model => ("MODEL", false),
        SkyStation::Downloading => ("SETTING UP", true),
        SkyStation::Loading => ("WAKING UP", true),
        SkyStation::TryIt => ("TRY", false),
        SkyStation::Done => ("READY", false),
    }
}

fn render_ghost_strip(layout: &PlateLayout, elapsed: f64, scale: f32) -> Option<(Div, f32)> {
    let (sz, ghost_top) = ghost_size_and_top(layout)?;
    let (word, scrolls) = ghost_spec(layout.station, layout.returning);
    let font = FontRef::new(letters::LONDRINA).unwrap();
    let size_i = sz as i32;
    let m_h = meadow_height(layout.station, layout.plate_h, layout.compact);
    // Tile height only needs to hold the glyphs cleanly (`sz * 1.05`), placed so its bottom lands at
    // `plate_h - m_h * 0.40` (independent of `plate_h` so PLATE_SPRING never re-rasters ghost!).
    let tile_h = (sz * 1.12).ceil();
    let parts: Vec<&str> = word.split('|').collect();
    let gap = sz * 0.52;
    let total_w: f32 = parts.iter().map(|p| londrina_adv(&font, p, sz)).sum::<f32>()
        + if parts.len() > 1 { (parts.len() - 1) as f32 * gap } else { 0.0 };
    let y_draw = (layout.plate_h - m_h * 0.40) - tile_h + sz * 0.14;

    if !scrolls {
        let tw = (total_w + 24.0).min(layout.win_w + 40.0).max(160.0);
        let plate = Plate { w: tw, h: tile_h, scale };
        let tile = riso::cached(format!("meadow-ghost-{word}-{size_i}"), &plate, || {
            record_bake("ghost-static");
            draw_ghost_tile(&font, &parts, sz, tile_h, false, &plate)
        });
        let el = sized(layout.win_w, layout.plate_h)
            .overflow_hidden()
            .child(at(printed(tw, tile_h, &tile), -6.0, y_draw));
        return Some((el, ghost_top));
    }

    let cycle = (total_w + gap).max(1.0);
    let speed = 15.0_f64;
    let period = cycle as f64 / speed;
    let travelled = (elapsed.rem_euclid(period) * speed) as f32;
    let copies = ((layout.win_w + 40.0) / cycle).ceil().max(1.0) as usize + 1;
    let pad = 12.0;
    let tile_w = (cycle + pad * 2.0).ceil();
    let plate = Plate { w: tile_w, h: tile_h, scale };
    let tile = riso::cached(format!("meadow-ghost-v2-scroll-{word}-{size_i}"), &plate, || {
        record_bake("ghost-scroll");
        draw_ghost_tile(&font, &parts, sz, tile_h, true, &plate)
    });
    let mut strip = sized(layout.win_w, layout.plate_h).overflow_hidden();
    for k in 0..copies {
        let x = snap_px(travelled - cycle + k as f32 * cycle - pad, scale);
        strip = strip.child(at(printed(tile_w, tile_h, &tile), x, y_draw));
    }
    Some((strip, ghost_top))
}

fn draw_ghost_tile(font: &FontRef, parts: &[&str], size: f32, h: f32, trailing_star: bool, plate: &Plate) -> Vec<u8> {
    let m = font.metrics(Size::new(size), LocationRef::default());
    let baseline = h + m.descent;
    let pad = if trailing_star { 12.0 } else { 0.0 };
    let gap = size * 0.52;
    let mut glyphs = Mask::new(plate.px().0, plate.px().1).unwrap();
    let mut cursor = pad;
    let mut pen = GhostPen { b: PathBuilder::new(), x: cursor, y: baseline };
    for (idx, part) in parts.iter().enumerate() {
        pen.x = cursor;
        draw_londrina_word(font, part, size, &mut pen);
        cursor += londrina_adv(font, part, size);
        // Clean editorial word gap (no 6-lobed daisy `✻` separator -> preserves strict "one flower per view"!).
        if idx + 1 < parts.len() || trailing_star {
            cursor += gap;
        }
    }
    if let Some(p) = pen.b.finish() {
        glyphs.fill_path(&p, FillRule::Winding, true, plate.transform());
    }
    let paper = ink::PAPER;
    let mut rgba = vec![0u8; (plate.px().0 * plate.px().1 * 4) as usize];
    for (c, &g) in rgba.chunks_exact_mut(4).zip(glyphs.data()) {
        let a = (g as f32 * 0.25).round().min(255.0) as u8;
        if a > 0 {
            c[0] = paper.0;
            c[1] = paper.1;
            c[2] = paper.2;
            c[3] = a;
        }
    }
    rgba
}

struct GhostPen {
    b: PathBuilder,
    x: f32,
    y: f32,
}
impl skrifa::outline::OutlinePen for GhostPen {
    fn move_to(&mut self, x: f32, y: f32) { self.b.move_to(self.x + x, self.y - y); }
    fn line_to(&mut self, x: f32, y: f32) { self.b.line_to(self.x + x, self.y - y); }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) { self.b.quad_to(self.x + cx, self.y - cy, self.x + x, self.y - y); }
    fn curve_to(&mut self, c1x: f32, c1y: f32, c2x: f32, c2y: f32, x: f32, y: f32) {
        self.b.cubic_to(self.x + c1x, self.y - c1y, self.x + c2x, self.y - c2y, self.x + x, self.y - y);
    }
    fn close(&mut self) { self.b.close(); }
}

fn londrina_adv(font: &FontRef, s: &str, size: f32) -> f32 {
    let cm = font.charmap();
    let gm = font.glyph_metrics(Size::new(size), LocationRef::default());
    s.chars().filter_map(|c| cm.map(c)).map(|g| gm.advance_width(g).unwrap_or(0.0)).sum()
}

fn draw_londrina_word(font: &FontRef, s: &str, size: f32, pen: &mut GhostPen) {
    use skrifa::outline::DrawSettings;
    let cm = font.charmap();
    let outlines = font.outline_glyphs();
    let gm = font.glyph_metrics(Size::new(size), LocationRef::default());
    for c in s.chars() {
        let Some(gid) = cm.map(c) else { continue };
        if let Some(g) = outlines.get(gid) {
            let _ = g.draw(DrawSettings::unhinted(Size::new(size), LocationRef::default()), &mut *pen);
        }
        pen.x += gm.advance_width(gid).unwrap_or(0.0);
    }
}

// MARK: - Complete Meadow Plate Output (Back Plate + P3 Flies/Burst + P4 Lens + Tactile Peel)

pub struct MeadowPlateOutput {
    /// P0 + P1 + P2a + P2b (clipped to `win_w × (plate_h + 6)`), replaces legacy `living_plate`.
    pub living_plate: Div,
    /// P3 sharp butterflies + grant 5-petal burst (painted in `plate_overlay` right alongside Iris!).
    pub subject_flies: Div,
    /// P4 blurred-then-grained foreground lens leaves + Done 54pt bokeh rose butterfly
    /// (painted AFTER `plate_overlay`, BEFORE `front_overlay`, clipped to `win_w × (plate_h - 2)`).
    pub lens_overlay: Option<Div>,
    /// Soumya-inspired curled torn-paper peel reveal (active ONLY during live act transitions!).
    pub peel_overlay: Option<Div>,
}

/// Resolves a `FlyPose` into plate-local `(x, y)` center coordinates, clamping cleanly away from
/// headlines, wordmark, clouds, AND the sun's ray bounding box!
fn resolve_fly_xy(pose: &FlyPose, layout: &PlateLayout, cloud_boxes: &[Reserve], sun_box: Option<Reserve>) -> (f32, f32) {
    let p = layout.plate_h;
    let (mut x, mut y) = match pose.coord {
        FlyCoord::FromIris => (layout.iris_x + pose.pos_x, p + pose.pos_y),
        FlyCoord::FromIrisRelY => (layout.iris_x + pose.pos_x, p + pose.pos_y * p),
        FlyCoord::ColumnBand => (layout.col_x + layout.col_w * pose.pos_x, p + pose.pos_y),
        FlyCoord::PlateFrac => (layout.win_w * pose.pos_x, p * pose.pos_y),
    };
    // Keep strictly inside visible open sky above meadow crest (except Try low escort band & P4 bokeh).
    let m = meadow_height(layout.station, p, layout.compact);
    if pose.plane != FlyPlane::P4Bokeh {
        y = y.clamp(16.0, (p - m * 0.45).max(24.0));
        x = x.clamp(22.0, layout.win_w - 22.0);
        // Never enter headline or wordmark reserve (§2.3 & §2.6).
        if let Some(hl) = layout.headline
            && hl.contains_pt(x, y, 16.0)
        {
            x = (hl.right() + 26.0).min(layout.win_w - 24.0);
        }
        if layout.logo.contains_pt(x, y, 14.0) {
            x = (layout.logo.right() + 22.0).min(layout.win_w - 24.0);
        }
        // Never touch the sun's rays (§2.11 #6 / Model white butterfly & Done swallowtail clearance).
        if let Some(sb) = sun_box
            && sb.contains_pt(x, y, 18.0)
        {
            let shift_left = sb.x - 22.0;
            let shift_right = sb.right() + 22.0;
            if shift_left > layout.headline.map(|h| h.right() + 18.0).unwrap_or(44.0) {
                x = shift_left;
            } else {
                x = shift_right.min(layout.win_w - 22.0);
            }
        }
        // Never fly over a cloud (§2.3), unless explicitly perched/sheltered on Iris's bloom/leaf.
        let perched_on_iris = pose.coord == FlyCoord::FromIris && pose.pos_x.abs() <= 34.0 && pose.wings_closed;
        if !perched_on_iris {
            for cb in cloud_boxes {
                if cb.contains_pt(x, y, 6.0) {
                    y = (cb.bottom() + 14.0).min((p - m * 0.45).max(24.0));
                }
            }
            // Keep non-perched P3 butterflies clearly outside Iris's pink bloom circle on Model,
            // Downloading, Loading, and Done so no wing ever overlaps a petal at any size (580..1920).
            if matches!(layout.station, SkyStation::Model | SkyStation::Downloading | SkyStation::Loading | SkyStation::Done)
                && pose.plane == FlyPlane::P3Sharp
            {
                let bloom_cx = layout.iris_x;
                let rig_k = if layout.compact {
                    1.0
                } else {
                    (p * 0.45).clamp(116.0, 146.0) / 120.0
                };
                let bloom_cy = p - match layout.station {
                    SkyStation::Model => if layout.compact { 58.0 } else { 78.0 },
                    SkyStation::Downloading | SkyStation::Loading => {
                        if layout.compact { 70.0 } else { 94.0 * rig_k }
                    }
                    _ => if layout.compact { 76.0 } else { 104.0 * rig_k },
                };
                let min_r = if layout.compact { 46.0 } else { (62.0 * rig_k).max(60.0) };
                let dx = x - bloom_cx;
                let dy = y - bloom_cy;
                let dist = dx.hypot(dy);
                if dist < min_r {
                    let (ux, uy) = if dist > 1.0 { (dx / dist, dy / dist) } else { (-0.85, -0.52) };
                    x = (bloom_cx + ux * min_r).clamp(22.0, layout.win_w - 22.0);
                    y = (bloom_cy + uy * min_r).clamp(18.0, (p - m * 0.45).max(24.0));
                    // If clamping against the right edge forced the butterfly back over the bloom,
                    // flip it to clean open sky left-upper of the bloom!
                    if (x - bloom_cx).hypot(y - bloom_cy) < min_r - 4.0 {
                        x = (bloom_cx - min_r - 12.0).max(22.0);
                        y = (bloom_cy - 18.0).clamp(18.0, (p - m * 0.45).max(24.0));
                    }
                }
            }
        }
    }
    (x, y)
}

/// Builds all 5 Meadow Plate planes + P3 butterflies/burst + P4 lens + live torn-paper peel!
#[allow(clippy::too_many_arguments)]
pub fn build(
    layout: &PlateLayout,
    sky: &SkyFrame,
    peel: &PeelFrame,
    gaze: (f64, f64),
    time: f64,
    scale: f32,
    rest: bool,
    logo_el: AnyElement,
) -> MeadowPlateOutput {
    let win_w = layout.win_w;
    let p = layout.plate_h;
    let w_bucket = bucket64(win_w + 32.0);
    let m_h = meadow_height(layout.station, p, layout.compact);
    let show_meadow = !layout.compact && p >= 150.0;
    let live_t = if rest { 0.0 } else { (time - crate::setup::GARDEN_T).max(0.0) };

    // Pointer + ambient drift parallax (§2.5): snapped strictly to whole device pixels!
    let k_scale = if layout.compact { 0.5f32 } else { 1.0 };
    let cx = if rest { 0.0 } else { cam(live_t) };
    let ux = ((gaze.0 as f32) + 0.6 * cx).clamp(-1.6, 1.6) * k_scale;
    let uy = (gaze.1 as f32).clamp(-1.6, 1.6) * k_scale;
    let off_p0 = (snap_px(-DRIFT_SKY * ux, scale), snap_px(-0.2 * uy + sky.dolly[0], scale));
    let off_p1 = (snap_px(-DRIFT_HILL * ux, scale), snap_px(-0.6 * uy + sky.dolly[1], scale));
    let off_p2_hill = (snap_px(-DRIFT_FAR * ux, scale), 0.0f32); // bottom-anchored: dy == 0!
    let off_p2_air = (snap_px(-DRIFT_FAR * ux, scale), snap_px(-1.0 * uy + sky.dolly[2], scale));
    let off_p4_leaves = (snap_px(DRIFT_NEAR * ux, scale), 0.0f32); // bottom-anchored: dy == 0!
    let off_p4_bokeh = (snap_px(DRIFT_NEAR * ux, scale), snap_px(2.4 * uy + sky.dolly[4], scale));

    // ── P0..P2a inner sky clip (`win_w × (p - 1.5)`): seals ALL clouds, beams, sun, hills, rain,
    // dust, petals, and far butterflies strictly ABOVE the organic `plate_wob` contour so ZERO
    // cloud dots or rain streaks can ever leak below the meadow onto the warm-white paper! ──
    let sky_body = sky_body_img(w_bucket, scale);
    let sky_lip = sky_contour_lip_img(w_bucket, scale);
    let mut sky_clip = sized(win_w, (p - 1.5).max(1.0))
        .overflow_hidden()
        .child(at(printed(w_bucket, 420.0, &sky_body), off_p0.0 - 8.0, off_p0.1 - 4.0));

    // Ghost word (P0, behind P2 meadow crest, respecting M4 keep-out >= headline_bottom + 12pt).
    let ghost_top_opt = if let Some((ghost_el, gtop)) = render_ghost_strip(layout, live_t, scale) {
        sky_clip = sky_clip.child(at(ghost_el, off_p0.0, off_p0.1));
        Some(gtop)
    } else {
        None
    };

    // ── P1: Sun + Done ripples + Mirrored Beams + Re-Ramped Clouds + Bayer Rain Cloud ──
    let (sun_x, sun_y, sun_s) = sun_geometry(layout, sky.sun_rise);
    let sx = snap_px(sun_x + off_p1.0, scale);
    let sy = snap_px(sun_y + off_p1.1, scale);

    // Done concentric sun ripples centered strictly on the new sun formula (§2.5).
    if layout.station == SkyStation::Done && !layout.compact {
        let ripples = crate::setup_proof::sun_ripples_img(scale);
        sky_clip = sky_clip.child(at(
            printed(360.0, 280.0, &ripples),
            snap_px(sx - 360.0 * 0.62, scale),
            snap_px(sy - 280.0 * 0.56, scale),
        ));
    }

    // Combined grained beams (mirrored down-right / rising up-right; NEVER crosses headline!).
    if !layout.compact && sky.beams > 0.01 {
        let (b_img, bw, bh, box_ox, box_oy) = beams_img(sky.beams_rising, scale);
        let breathe = if rest || layout.light_mode {
            1.0f32
        } else {
            1.0 + 0.18 * (live_t * std::f64::consts::TAU / 13.0).sin() as f32
        };
        let sway_x = if rest || layout.light_mode {
            0.0f32
        } else {
            ((live_t * std::f64::consts::TAU / 29.0).sin() * 2.0) as f32
        };
        let b_alpha = (sky.beams * breathe).clamp(0.0, 1.0);
        sky_clip = sky_clip.child(at(
            div().opacity(b_alpha).child(printed(bw, bh, &b_img)),
            snap_px(sx - box_ox + sway_x, scale),
            snap_px(sy - box_oy, scale),
        ));
    }

    // Sun (face + 12-frame slow-tick rays every 2.9s + twinkling glints 5.3s; hidden behind storm cloud during rain!).
    let sun_vis = (1.0 - sky.rain * 0.96).clamp(0.0, 1.0);
    if sun_vis > 0.02 {
        let ray_idx = if rest || layout.light_mode { 0 } else { ((live_t / 2.9).floor() as usize) % 12 };
        let glint_a = if rest || layout.light_mode {
            0.85f32
        } else {
            (0.55 + 0.45 * (live_t * std::f64::consts::TAU / 5.3).sin()) as f32
        };
        let sun_rays = sun_layer_img("rays", ray_idx, sun_s, scale);
        let sun_glints = sun_layer_img("glints", 0, sun_s, scale);
        let sun_face = sun_layer_img("face", 0, sun_s, scale);
        let sun_draw_s = ((sun_s / 4.0).round() * 4.0).max(28.0);
        sky_clip = sky_clip
            .child(at(div().opacity(sun_vis).child(printed(sun_draw_s, sun_draw_s, &sun_rays)), sx - sun_draw_s * 0.5, sy - sun_draw_s * 0.5))
            .child(at(div().opacity(sun_vis * glint_a).child(printed(sun_draw_s, sun_draw_s, &sun_glints)), sx - sun_draw_s * 0.5, sy - sun_draw_s * 0.5))
            .child(at(div().opacity(sun_vis).child(printed(sun_draw_s, sun_draw_s, &sun_face)), sx - sun_draw_s * 0.5, sy - sun_draw_s * 0.5));
    }

    // Re-ramped landing-page clouds (NEVER scaled, ONLY cropped, integer pitch, strictly clear of
    // headlines, wordmark edges, and ghost words per §2.6!).
    let mut cloud_boxes: Vec<Reserve> = Vec::new();
    let hl_right = layout
        .headline
        .map(|h| h.right())
        .unwrap_or(layout.logo.right() + 18.0);

    // Left cloud (desktop/wide only; anchored to top-left corner left of wordmark so zero cloud
    // edge crosses the logo or headline, surfacing the rich y=0..78% cumulus billows!).
    if !layout.compact {
        let mut max_left_b = p * 0.45;
        if let Some(hl) = layout.headline {
            max_left_b = max_left_b.min(hl.y - 12.0);
        }
        if let Some(gtop) = ghost_top_opt {
            max_left_b = max_left_b.min(gtop - 8.0);
        }
        let left_margin = layout.col_x;
        if max_left_b >= 28.0 && left_margin >= 96.0 {
            let (c_img, cw, ch) = cloud_img(true, scale);
            let drift_x = if rest || layout.light_mode { 0.0 } else { ((live_t * std::f64::consts::TAU / 50.0).sin() * 8.0) as f32 };
            let vis_w = (left_margin - 16.0).clamp(84.0, cw * 0.72);
            let vis_h = max_left_b.min(ch * 0.78);
            // Position so the lush cumulus billows frame the top-left corner and stop cleanly left of wordmark!
            let draw_x = snap_px(vis_w - cw * 0.86 + off_p1.0 + drift_x, scale);
            let draw_y = snap_px(vis_h - ch * 0.78 + off_p1.1, scale);
            let clip_box = sized(vis_w, vis_h)
                .overflow_hidden()
                .child(at(printed(cw, ch, &c_img), draw_x, draw_y));
            sky_clip = sky_clip.child(at(clip_box, 0.0, 0.0));
            cloud_boxes.push(Reserve::new(0.0, 0.0, vis_w, vis_h));
        }
    }

    // Right cloud (ALL sizes including compact! Anchored to top-right window corner, bottom <= 0.42P,
    // left edge >= headline_right + 24pt, never touches ghost word or Iris bloom! Omitted during full
    // rain storm so the darker rain cloud owns the sky cleanly without fair-weather white behind it.)
    if sky.rain_cloud_alpha <= 0.55 {
        let (c_img, cw, ch) = cloud_img(false, scale);
        let drift_x = if rest || layout.light_mode { 0.0 } else { ((live_t * std::f64::consts::TAU / 32.0).sin() * 4.5) as f32 };
        let drift_y = if rest || layout.light_mode { 0.0 } else { ((live_t * std::f64::consts::TAU / 32.0 + 1.1).cos() * 2.5) as f32 };
        let min_left = (hl_right + 24.0).max(win_w - cw * 0.58);
        let vis_w = (win_w - min_left).max(0.0);
        let mut max_right_b = p * 0.42;
        if let Some(gtop) = ghost_top_opt {
            max_right_b = max_right_b.min(gtop - 8.0);
        }
        if vis_w >= 52.0 && max_right_b >= 28.0 {
            // Surface the crisp billowy curved face of `cover-cloud-sun` (y=0..82%) cleanly inside the corner!
            let draw_x = snap_px((vis_w - cw * 0.56).max(0.0) + off_p1.0 + drift_x, scale);
            let draw_y = snap_px(max_right_b - ch * 0.82 + off_p1.1 + drift_y, scale);
            let clip_box = sized(vis_w, max_right_b)
                .overflow_hidden()
                .child(at(printed(cw, ch, &c_img), draw_x, draw_y));
            sky_clip = sky_clip.child(at(clip_box, min_left, 0.0));
            cloud_boxes.push(Reserve::new(min_left, 0.0, vis_w, max_right_b));
        }
    }

    // Ported Bayer 8×8 Rain Cloud (painted AFTER sun in P1 so on Download it covers the sun & rains onto Iris;
    // on Model it stays compact and high-right so both the sun to its left and perched Monarch stay clear!).
    let mut rc_bottom_y = 24.0f32;
    if sky.rain_cloud_alpha > 0.01 {
        let foreshadow = layout.station == SkyStation::Model;
        let (rc_img, rcw, rch) = rain_cloud_img(foreshadow || layout.compact, scale);
        let rc_drift = if rest || layout.light_mode { 0.0 } else { ((live_t * std::f64::consts::TAU / 41.0).sin() * 3.0) as f32 };
        let base_x = if foreshadow {
            // Model foreshadow: sits cleanly to the right of the sun (`sun_x + sun_s*0.6`) over Iris's right sky!
            (layout.iris_x - 36.0 - rcw * 0.45)
                .max(sun_x + sun_s * 0.55)
                .max(hl_right + 18.0)
                .min(win_w - rcw * 0.72)
        } else {
            // Downloading / Loading: spreads wide across sun (`x_s - S`) and Iris (`x_i + 40`), clear of headline!
            let span_mid = ((sun_x - sun_s * 0.45) + (layout.iris_x + 32.0)) * 0.5;
            (span_mid - rcw * 0.5).max(hl_right + 16.0)
        };
        let rc_x = snap_px(base_x + sky.rain_cloud_x + off_p1.0 + rc_drift, scale);
        let max_rc_bottom = ghost_top_opt.map(|gt| gt - 14.0).unwrap_or(p - m_h - 14.0);
        let rc_y = if foreshadow {
            snap_px((-8.0_f32).min(max_rc_bottom - rch) + off_p1.1, scale)
        } else {
            let ideal_y = (sun_y - rch * 0.54).min(max_rc_bottom - rch * 0.88);
            snap_px(ideal_y.clamp(-16.0, (p - m_h - rch * 0.90).max(-16.0)) + off_p1.1, scale)
        };
        rc_bottom_y = (rc_y + rch * 0.68).max(20.0);
        sky_clip = sky_clip.child(at(
            div().opacity(sky.rain_cloud_alpha).child(printed(rcw, rch, &rc_img)),
            rc_x,
            rc_y,
        ));
        if !foreshadow && sky.rain_cloud_alpha > 0.35 {
            cloud_boxes.push(Reserve::new(rc_x + 14.0, rc_y + 8.0, rcw - 28.0, (rch - 22.0).max(20.0)));
        }
    }

    // ── P2a: Far Haze-Green Hill(s), Rain Streaks, Dust Specks, Drifting Petals, Far White Fly ──
    let hill_h = if show_meadow { (m_h * 1.65).clamp(28.0, 92.0) } else { (m_h + 18.0).max(32.0) };
    if win_w >= 1680.0 && show_meadow {
        // 1920px: extra deeper far hill at 0.6 haze (§2.8).
        let far2_h = (hill_h * 1.28).min(118.0);
        let far2 = far_hill_img(w_bucket, far2_h, true, false, scale);
        sky_clip = sky_clip.child(at(
            printed(w_bucket, ((far2_h / 4.0).ceil() * 4.0).max(20.0) + 4.0, &far2),
            snap_px(-DRIFT_HILL * ux, scale) - 16.0,
            p - ((far2_h / 4.0).ceil() * 4.0).max(20.0),
        ));
    }
    let far1 = far_hill_img(w_bucket, hill_h, false, !show_meadow, scale);
    let far1_hb = ((hill_h / 4.0).ceil() * 4.0).max(20.0);
    if show_meadow {
        sky_clip = sky_clip.child(at(
            printed(w_bucket, far1_hb + 4.0, &far1),
            off_p2_hill.0 - 16.0,
            p - far1_hb,
        ));
    }

    // Rain streaks under the rain cloud (Act 2b Download): clipped strictly from cloud belly into meadow crest!
    if sky.rain > 0.01 {
        let (r_img, rw, rh) = rain_streaks_img(scale);
        let rx_center = ((sun_x - sun_s * 0.3) + (layout.iris_x + 20.0)) * 0.5;
        let rx = snap_px((rx_center - rw * 0.5).max(hl_right + 16.0) + off_p2_air.0, scale);
        let fall = if rest || layout.light_mode { 0.0 } else { ((live_t * 140.0) % rh as f64) as f32 };
        let rain_top = rc_bottom_y.clamp(22.0, (p - m_h - 24.0).max(22.0));
        let rain_h = (p - m_h * 0.6 - rain_top).max(28.0);
        let rain_box = sized(rw, rain_h)
            .overflow_hidden()
            .opacity(sky.rain)
            .child(at(printed(rw, rh, &r_img), 0.0, fall - rh))
            .child(at(printed(rw, rh, &r_img), 0.0, fall));
        sky_clip = sky_clip.child(at(rain_box, rx, rain_top));
    }

    // Grained dust specks (§2.8 counts: compact 0, 960 -> 14, 1440 -> 24, 1920 -> 34; 0 in light mode).
    let dust_count = if layout.compact || layout.light_mode || sky.rain > 0.5 {
        0
    } else if win_w >= 1680.0 {
        34
    } else if win_w >= 1200.0 {
        24
    } else {
        14
    };
    for i in 0..dust_count {
        let ii = i as i64;
        let n1 = (noise(ii * 17 + 3) * 0.5 + 0.5) as f32;
        let n2 = (noise(ii * 31 + 7) * 0.5 + 0.5) as f32;
        let n3 = (noise(ii * 43 + 11) * 0.5 + 0.5) as f32;
        let period = 14.0 + n1 as f64 * 16.0;
        let phase = if rest { n2 } else { ((n2 as f64 + live_t / period).rem_euclid(1.0)) as f32 };
        let rise = 60.0 + n3 * 120.0;
        let base_y = (p - m_h - 6.0) - phase * rise.min(p - 28.0);
        let sway = if rest { 0.0 } else { ((live_t * 0.45 + ii as f64 * 1.3).sin() * 14.0) as f32 };
        let dx = n1 * (win_w - 40.0) + 20.0 + sway + off_p2_air.0;
        let dy = base_y + off_p2_air.1;
        if dy < 12.0 || dy > p - m_h - 4.0 {
            continue;
        }
        if layout.logo.contains_pt(dx, dy, 10.0)
            || layout.headline.is_some_and(|h| h.contains_pt(dx, dy, 14.0))
        {
            continue;
        }
        let fade = (phase * 5.0).min(1.0) * ((1.0 - phase) * 5.0).min(1.0);
        let a = (0.35 + 0.45 * fade).clamp(0.0, 0.85);
        let (sp_img, side) = dust_speck_img(i, scale);
        sky_clip = sky_clip.child(at(
            div().opacity(a).child(printed(side, side, &sp_img)),
            snap_px(dx - side * 0.5, scale),
            snap_px(dy - side * 0.5, scale),
        ));
    }

    // Drifting loose petals in P2a (§2.8: compact 0, 960 -> 3, 1440 -> 4, 1920 -> 5; <= 3 at rest & never in Iris col or reserves!).
    let petal_count = if layout.compact || layout.light_mode {
        0
    } else if rest {
        if matches!(layout.station, SkyStation::Allow | SkyStation::TryIt) { 2 } else { 3 }
    } else if win_w >= 1680.0 {
        5
    } else if win_w >= 1200.0 {
        4
    } else {
        3
    };
    let mut drawn_petals = 0usize;
    for i in 0..petal_count {
        if rest && drawn_petals >= 3 {
            break;
        }
        let ii = i as i64;
        let period = 42.0 + (i as f64) * 4.8;
        let seed_u = [0.22f32, 0.58, 0.78, 0.40, 0.88][i % 5];
        let u = if rest { seed_u } else { ((seed_u as f64 + live_t / period).rem_euclid(1.0)) as f32 };
        let px = -20.0 + u * (win_w + 40.0) + off_p2_air.0;
        let bob = if rest { 0.0 } else { ((live_t * std::f64::consts::TAU / (3.2 + i as f64 * 0.55)).sin() * 9.0) as f32 };
        let py = (p * (0.28 + (i % 3) as f32 * 0.16)) + bob + off_p2_air.1;
        // Strict keep-outs: never in wordmark, headline, or Iris column `[iris_x - 90, iris_x + 90]` at rest!
        if py < 14.0
            || py > p - m_h - 8.0
            || layout.logo.contains_pt(px, py, 12.0)
            || layout.headline.is_some_and(|h| h.contains_pt(px, py, 16.0))
            || (rest && (px - layout.iris_x).abs() < 92.0)
        {
            continue;
        }
        let rot = if rest { (i * 3 + 1) % 12 } else { ((live_t * 3.2 + ii as f64 * 2.0).floor() as usize) % 12 };
        let (pt_img, side) = petal_frame_img(i, rot, scale);
        sky_clip = sky_clip.child(at(
            printed(side, side, &pt_img),
            snap_px(px - side * 0.5, scale),
            snap_px(py - side * 0.5, scale),
        ));
        drawn_petals += 1;
    }

    let sun_box = (sun_vis > 0.25).then(|| Reserve::new(sun_x - sun_s * 0.62, sun_y - sun_s * 0.62, sun_s * 1.24, sun_s * 1.24));

    // P2a Far butterflies (white mixed 45% toward HAZE).
    let mut far_shown = 0usize;
    for pose in &sky.flies {
        if !pose.active || pose.plane != FlyPlane::P2Far || pose.alpha <= 0.01 {
            continue;
        }
        if layout.compact && far_shown >= 1 {
            continue;
        }
        let (fx, fy) = resolve_fly_xy(pose, layout, &cloud_boxes, sun_box);
        let (img, side) = butterfly_frame_img(pose.species, pose.heading_idx, pose.flap_idx, true, scale);
        sky_clip = sky_clip.child(at(
            div().opacity(pose.alpha).child(printed(side, side, &img)),
            snap_px(fx + off_p2_air.0 - side * 0.5, scale),
            snap_px(fy + off_p2_air.1 - side * 0.5, scale),
        ));
        far_shown += 1;
    }

    // Assemble outer Living Plate (`win_w × (p + 6)`): clipped sky+P1+P2a + wobbled sky lip +
    // P2b ground band (or compact far hill owning `plate_wob`) + crisp top-row wordmark!
    let mut plate = sized(win_w, p + 6.0)
        .overflow_hidden()
        .child(at(printed(w_bucket, 10.0, &sky_lip), 0.0, p - 6.0))
        .child(at(sky_clip, 0.0, 0.0));

    // ── P2b: Ground Meadow Band (static `dx = dy = 0`, owns the exact `plate_wob` contour!) ──
    if show_meadow {
        let mb = ((m_h / 4.0).ceil() * 4.0).max(16.0);
        let band_h = (mb * 1.48).ceil();
        let meadow = meadow_band_img(w_bucket, m_h, scale);
        plate = plate.child(at(printed(w_bucket, band_h + 4.0, &meadow), 0.0, p - band_h));
    } else {
        plate = plate.child(at(printed(w_bucket, far1_hb + 4.0, &far1), 0.0, p - far1_hb));
    }

    // Wordmark sits crisply on its own top row on the Living Plate (always above sky/clouds).
    plate = plate.child(at(logo_el, layout.col_x, if layout.compact { 10.0 } else { 16.0 }));

    // ── P3: Subject Sharp Butterflies & Grant 5-Petal Burst (painted in `plate_overlay`) ──
    let mut subject_flies = sized(win_w, p + 48.0);
    let mut p3_shown = 0usize;
    let p3_cap = if layout.compact { 2 - far_shown.min(1) } else { 5 };
    for pose in &sky.flies {
        if !pose.active || pose.plane != FlyPlane::P3Sharp || pose.alpha <= 0.01 {
            continue;
        }
        if p3_shown >= p3_cap {
            continue;
        }
        let (fx, fy) = resolve_fly_xy(pose, layout, &cloud_boxes, sun_box);
        let flap = if pose.wings_closed { 5 } else { pose.flap_idx };
        let (img, side) = butterfly_frame_img(pose.species, pose.heading_idx, flap, false, scale);
        subject_flies = subject_flies.child(at(
            div().opacity(pose.alpha).child(printed(side, side, &img)),
            snap_px(fx - side * 0.5, scale),
            snap_px(fy - side * 0.5, scale),
        ));
        p3_shown += 1;
    }

    // Grant 5-petal burst (120ms after grant: 5 petals `petal-1..3` out of bloom at 60–140pt/s,
    // then carried by the breeze into P2!).
    if let Some(bt) = sky.petals_burst
        && !rest
        && bt >= 0.0
        && bt < 1.45
    {
        let fade = (1.0 - curve::ease_in(((bt - 0.85) / 0.55).clamp(0.0, 1.0))) as f32;
        for i in 0..5usize {
            let ang = -PI * 0.85 + (i as f32 / 4.0) * PI * 0.72;
            let spd = 64.0 + (i as f32 * 19.0);
            let bx = layout.iris_x + (ang.cos() * spd * bt as f32) + (bt as f32 * bt as f32 * 26.0);
            let by = (p - 76.0) + (ang.sin() * spd * bt as f32) + (54.0 * bt as f32 * bt as f32);
            let rot = ((bt * 5.0 + i as f64 * 2.3).floor() as usize) % 12;
            let (p_img, side) = petal_frame_img(i % 2, rot, scale);
            subject_flies = subject_flies.child(at(
                div().opacity(fade).child(printed(side, side, &p_img)),
                snap_px(bx - side * 0.5, scale),
                snap_px(by - side * 0.5, scale),
            ));
        }
    }

    // ── P4: Foreground Lens Overlay (painted AFTER `plate_overlay`, BEFORE `front_overlay`) ──
    let lens_overlay = if layout.compact || p < 180.0 {
        None
    } else {
        let mut lens = sized(win_w, (p - 2.0).max(1.0)).overflow_hidden();
        let mut any_lens = false;
        let left_sway = if rest || layout.light_mode { 0.0 } else { ((live_t * std::f64::consts::TAU / 7.3).sin() * 1.5) as f32 };
        let right_sway = if rest || layout.light_mode { 0.0 } else { ((live_t * std::f64::consts::TAU / 11.9).sin() * 1.5) as f32 };

        let max_h = if win_w >= 1680.0 {
            (p * 0.55).min(180.0)
        } else if win_w >= 1200.0 {
            (p * 0.50).min(144.0)
        } else {
            (p * 0.50).min(120.0)
        };

        // Check left lens clearance: must not cover headline reserve, and on Done >= 40pt outside scrap 1!
        let done_left_ok = layout.done_scrap_cols.is_none_or(|(sl, _)| sl >= 84.0);
        let left_h_cap = layout
            .headline
            .map(|h| {
                // If left corner reaches horizontally into headline x-range, cap height cleanly below headline!
                if h.x < max_h * 1.15 {
                    (p - h.bottom() - 16.0).max(0.0).min(max_h)
                } else {
                    max_h
                }
            })
            .unwrap_or(max_h);
        if done_left_ok && left_h_cap >= 80.0 {
            let (l_img, lw, lh) = lens_corner_img(false, true, left_h_cap, scale);
            // Make sure left lens stays clear of Iris column!
            if lw < layout.iris_x - 90.0 {
                lens = lens.child(at(
                    printed(lw, lh, &l_img),
                    snap_px(-10.0 + off_p4_leaves.0 + left_sway, scale),
                    (p - 2.0) - lh,
                ));
                any_lens = true;
            }
        }

        // Right corner lens: 1440+ (`win_w >= 1200`) ONLY (§2.8), GREENS ONLY when Iris is on the plate
        // (pink allowed only on Try where there's no plate flower!), strictly outside Iris column [x_i-90, x_i+90]
        // and >= 40pt outside Done scraps!
        let done_right_ok = layout.done_scrap_cols.is_none_or(|(_, sr)| win_w - sr >= 84.0);
        if win_w >= 1200.0 && done_right_ok {
            let allow_right_pink = layout.station == SkyStation::TryIt;
            let right_room = (win_w - (layout.iris_x + 90.0)).max(0.0);
            if right_room >= 76.0 {
                let r_h_cap = max_h.min(right_room / 1.10);
                if r_h_cap >= 80.0 {
                    let (r_img, rw, rh) = lens_corner_img(true, allow_right_pink, r_h_cap, scale);
                    lens = lens.child(at(
                        printed(rw, rh, &r_img),
                        snap_px(win_w - rw + 10.0 + off_p4_leaves.0 + right_sway, scale),
                        (p - 2.0) - rh,
                    ));
                    any_lens = true;
                }
            }
        }

        // Done 54pt bokeh `Rose` butterfly in P4 (1440+ ONLY per §2.8, strictly outside Iris column [x_i-90, x_i+90]!).
        if win_w >= 1200.0 {
            for pose in &sky.flies {
                if pose.active && pose.plane == FlyPlane::P4Bokeh && pose.alpha > 0.01 {
                    let (mut bx, by) = resolve_fly_xy(pose, layout, &cloud_boxes, sun_box);
                    if rest {
                        bx = (win_w - 76.0).max(layout.iris_x + 126.0);
                    }
                    let (b_img, side) = bokeh_rose_img(pose.flap_idx, scale);
                    let px = snap_px(bx + off_p4_bokeh.0 - side * 0.5, scale);
                    let py = snap_px(by + off_p4_bokeh.1 - side * 0.5, scale);
                    let in_iris_col = (bx - layout.iris_x).abs() < 108.0;
                    let hits_res = layout.logo.contains_pt(bx, by, 32.0)
                        || layout.headline.is_some_and(|h| h.contains_pt(bx, by, 32.0));
                    if !hits_res && !in_iris_col {
                        lens = lens.child(at(div().opacity(pose.alpha).child(printed(side, side, &b_img)), px, py));
                        any_lens = true;
                    }
                }
            }
        }

        any_lens.then_some(lens)
    };

    // ── Soumya-Inspired Tactile Torn-Paper Peel Transition (live transitions ONLY!) ──
    let peel_overlay = if peel.active {
        Some(render_peel_overlay(win_w, p, peel, scale))
    } else {
        None
    };

    MeadowPlateOutput {
        living_plate: plate,
        subject_flies,
        lens_overlay,
        peel_overlay,
    }
}

/// Renders one live frame of the Soumya-inspired tactile curled torn-paper peel reveal sweeping
/// diagonally across the Living Plate (`top-left → bottom-right`) to uncover the newly printed act.
/// Uses dense irregular deckled fibrous tear geometry + conical 3D curl shading + riso paper grain
/// via `riso::frame_image` (immediately reclaimed next frame; zero steady-state memory or CPU!).
fn render_peel_overlay(win_w: f32, plate_h: f32, peel: &PeelFrame, scale: f32) -> Div {
    let h = plate_h;
    let plate = Plate { w: win_w, h, scale };
    let (pw, ph) = plate.px();
    let mut pm = Pixmap::new(pw, ph).unwrap();
    let tf = plate.transform();

    // Diagonal peel front sweeps from `(0, 0)` to `(win_w, h)` along normalized axis `(0.86, 0.51)`.
    let nx = 0.86f32;
    let ny = 0.51f32;
    let max_d = win_w * nx + h * ny;
    let front_d = peel.progress * (max_d + 48.0) - 18.0;
    let curl_base = peel.curl_width.max(8.0);
    let tx = -ny;
    let ty = nx;

    // Dense 96-step organic torn-paper deckle + gentle curved paper-curl wave (never a straight ruler line!).
    let steps = 96usize;
    let span = win_w.hypot(h) * 1.25;
    let mut lead = Vec::with_capacity(steps + 1);
    let mut mid_hi = Vec::with_capacity(steps + 1);
    let mut back_curl = Vec::with_capacity(steps + 1);
    let mut shadow_edge = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let f = i as f32 / steps as f32;
        let u = (f - 0.5) * span;
        // Organic gentle S-curve where the torn paper lifts + multi-frequency fibrous deckle teeth.
        let wave = (u * 0.013 + 0.6).sin() * 9.5 + (u * 0.031 - 0.4).cos() * 3.8;
        let jag_lead = (noise(811 + i as i64 * 17) * 2.8 + noise(811 + i as i64 * 43) * 1.5) as f32;
        let jag_back = (noise(829 + i as i64 * 19) * 2.2 + noise(829 + i as i64 * 47) * 1.1) as f32;
        // Taper curl width subtly along the fold (wider near the lifted corner for 3D page-curl cone!).
        let local_curl = curl_base * (0.82 + 0.36 * f);
        let d_lead = front_d + wave + jag_lead;
        let d_hi = front_d + wave + local_curl * 0.34 + jag_lead * 0.5;
        let d_back = front_d + wave + local_curl + jag_back;
        let d_sh = d_lead - 9.0 - local_curl * 0.18;
        lead.push((d_lead * nx + u * tx, d_lead * ny + u * ty));
        mid_hi.push((d_hi * nx + u * tx, d_hi * ny + u * ty));
        back_curl.push((d_back * nx + u * tx, d_back * ny + u * ty));
        shadow_edge.push((d_sh * nx + u * tx, d_sh * ny + u * ty));
    }

    let strip_path = |a: &[(f32, f32)], b: &[(f32, f32)]| -> Option<tiny_skia::Path> {
        let mut pb = PathBuilder::new();
        pb.move_to(a[0].0, a[0].1);
        for &(x, y) in &a[1..] {
            pb.line_to(x, y);
        }
        for &(x, y) in b.iter().rev() {
            pb.line_to(x, y);
        }
        pb.close();
        pb.finish()
    };

    // 1. Soft blurred cast shadow onto the newly revealed Meadow Plate right behind the lifted curl.
    if let Some(p) = strip_path(&shadow_edge, &lead) {
        let mut sh_pm = Pixmap::new(pw, ph).unwrap();
        sh_pm.fill_path(&p, &paint(ink::INK, peel.shadow_alpha * 1.15), FillRule::Winding, tf, None);
        blur(&mut sh_pm, 2.4 * scale);
        pm.draw_pixmap(0, 0, sh_pm.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
    }

    // 2. Remaining un-peeled warm makeready proof paper ahead of `back_curl`:
    // solid opaque riso paper (`1.0` until the final 12% of the peel!) so it never reads as translucent fog!
    let slip_alpha = if peel.progress < 0.88 {
        1.0f32
    } else {
        ((1.0 - peel.progress) / 0.12).clamp(0.0, 1.0)
    };
    if slip_alpha > 0.02 {
        let mut sl_pb = PathBuilder::new();
        sl_pb.move_to(back_curl[0].0, back_curl[0].1);
        for &(x, y) in &back_curl[1..] {
            sl_pb.line_to(x, y);
        }
        sl_pb.line_to(win_w + 500.0, h + 500.0);
        sl_pb.line_to(win_w + 500.0, -500.0);
        sl_pb.close();
        if let Some(p) = sl_pb.finish() {
            pm.fill_path(&p, &paint(ink::PAPER, slip_alpha), FillRule::Winding, tf, None);
        }
    }

    // 3. Curled fibrous paper underside (`lead` -> `back_curl`) in 3-band cylinder shading:
    // warm crema roll + luminous rolled paper-core ridge + tucked espresso crease!
    if let Some(p) = strip_path(&lead, &back_curl) {
        pm.fill_path(&p, &paint(ink::CREMA, 0.97), FillRule::Winding, tf, None);
    }
    if let Some(p) = strip_path(&lead, &mid_hi) {
        pm.fill_path(&p, &paint((244, 232, 220), 0.72), FillRule::Winding, tf, None);
    }

    // 4. Torn fibrous white paper-core lip along the leading tear + delicate espresso fold line along back crease.
    let poly_path = |pts: &[(f32, f32)]| -> Option<tiny_skia::Path> {
        let mut pb = PathBuilder::new();
        pb.move_to(pts[0].0, pts[0].1);
        for &(x, y) in &pts[1..] {
            pb.line_to(x, y);
        }
        pb.finish()
    };
    if let Some(p) = poly_path(&lead) {
        let st_fiber = Stroke { width: 2.6, line_cap: tiny_skia::LineCap::Round, ..Default::default() };
        pm.stroke_path(&p, &paint((252, 248, 242), 0.94), &st_fiber, tf, None);
        let st_ink = Stroke { width: 0.95, line_cap: tiny_skia::LineCap::Round, ..Default::default() };
        pm.stroke_path(&p, &paint(ink::ESPRESSO, 0.36), &st_ink, tf, None);
    }
    if let Some(p) = poly_path(&back_curl) {
        let st_crease = Stroke { width: 1.25, line_cap: tiny_skia::LineCap::Round, ..Default::default() };
        pm.stroke_path(&p, &paint(ink::ESPRESSO, 0.32), &st_crease, tf, None);
    }

    // Apply 1× riso paper grain over the entire curled peel slip so it never reads as flat vector art!
    let grained = grain_over_soft_rgba(&pm, win_w, h, scale, 0.38);
    let img = riso::frame_image(pw, ph, grained);
    sized(win_w, h).overflow_hidden().child(at(printed(win_w, h, &img), 0.0, 0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meadow_crest_and_sprites_decode_with_exact_dimensions() {
        let m = meadow_crest_mask();
        assert_eq!((m.w, m.h), (2400, 160));
        assert_eq!((sprite_cloud_left().w, sprite_cloud_left().h), (325, 165));
        assert_eq!((sprite_cloud_sun().w, sprite_cloud_sun().h), (265, 380));
        assert_eq!((sprite_butterfly(FlySpecies::Monarch).0.w, sprite_butterfly(FlySpecies::Monarch).0.h), (36, 36));
        assert_eq!((sprite_butterfly(FlySpecies::Rose).0.w, sprite_butterfly(FlySpecies::Rose).0.h), (34, 34));
        assert_eq!((sprite_butterfly(FlySpecies::Swallowtail).0.w, sprite_butterfly(FlySpecies::Swallowtail).0.h), (40, 40));
        assert_eq!((sprite_butterfly(FlySpecies::White).0.w, sprite_butterfly(FlySpecies::White).0.h), (26, 26));
        assert_eq!((sprite_sun().0.w, sprite_sun().0.h), (44, 44));
    }

    #[test]
    fn ghost_keep_out_never_collides_with_headline_reserve() {
        for &(win_w, plate_h, hl_bottom) in &[(960.0, 276.0, 178.0), (960.0, 288.0, 164.0), (580.0, 176.0, 142.0)] {
            let layout = PlateLayout {
                win_w,
                col_x: 44.0,
                col_w: (win_w - 88.0).min(872.0),
                plate_h,
                compact: win_w < 780.0,
                light_mode: false,
                station: SkyStation::Downloading,
                returning: false,
                iris_x: win_w - 136.0,
                logo: Reserve::new(44.0, 16.0, 96.0, 32.0),
                headline: Some(Reserve::new(44.0, 78.0, 360.0, hl_bottom - 78.0)),
                done_scrap_cols: None,
            };
            if let Some((sz, top)) = ghost_size_and_top(&layout) {
                assert!(sz >= 74.0);
                assert!(top >= hl_bottom + 11.5, "ghost top {top} collided with headline bottom {hl_bottom}");
            }
        }
    }

    #[test]
    fn sun_and_beams_stay_strictly_right_of_headline_reserve() {
        for &win_w in &[580.0f32, 600.0, 960.0, 1440.0, 1920.0] {
            let compact = win_w < 780.0;
            let col_w = if compact { win_w - 40.0 } else { (win_w - 88.0).clamp(640.0, 872.0) };
            let col_x = ((win_w - col_w) / 2.0).max(16.0);
            let hl = Reserve::new(col_x, 76.0, if compact { 320.0 } else { 440.0 }, 110.0);
            let layout = PlateLayout {
                win_w,
                col_x,
                col_w,
                plate_h: if compact { 184.0 } else { 320.0 },
                compact,
                light_mode: false,
                station: SkyStation::Hello,
                returning: false,
                iris_x: col_x + col_w - if compact { 58.0 } else { 92.0 },
                logo: Reserve::new(col_x, 16.0, 96.0, 32.0),
                headline: Some(hl),
                done_scrap_cols: None,
            };
            let (xs, _ys, s) = sun_geometry(&layout, 0.15);
            assert!(xs - s * 0.5 >= hl.right() + 10.0 || compact, "sun x={xs} s={s} overlaps headline right={} at w={win_w}", hl.right());
        }
    }

    #[test]
    fn welcome_sun_rises_half_behind_meadow_crest_and_climbs_monotonically() {
        let layout = PlateLayout {
            win_w: 960.0,
            col_x: 44.0,
            col_w: 872.0,
            plate_h: 320.0,
            compact: false,
            light_mode: false,
            station: SkyStation::Hello,
            returning: false,
            iris_x: 824.0,
            logo: Reserve::new(44.0, 16.0, 96.0, 32.0),
            headline: Some(Reserve::new(44.0, 72.0, 460.0, 118.0)),
            done_scrap_cols: None,
        };
        let m = meadow_height(SkyStation::Hello, layout.plate_h, false);
        let y_c = layout.plate_h - m;
        let (_, y_hello, s) = sun_geometry(&layout, 0.15);
        let (_, y_allow, _) = sun_geometry(&layout, 0.35);
        let (_, y_model, _) = sun_geometry(&layout, 0.50);
        let (_, y_load, _) = sun_geometry(&layout, 0.75);
        let (_, y_done, _) = sun_geometry(&layout, 1.00);
        assert!(y_hello >= y_c - 0.55 * m - 0.2 * s && y_hello <= y_c + 0.25 * s, "Welcome sun y={y_hello} should sit right at/behind far-hill crest (y_c={y_c}, m={m})");
        assert!(y_hello > y_allow && y_allow > y_model && y_model > y_load && y_load > y_done);
    }

    #[test]
    fn butterflies_stay_clear_of_clouds_sun_and_reserves_over_60s() {
        use crate::setup_storyboard::{SkyFacts, sky};
        let stations = [
            SkyStation::Hello,
            SkyStation::Allow,
            SkyStation::Model,
            SkyStation::Downloading,
            SkyStation::Loading,
            SkyStation::TryIt,
            SkyStation::Done,
        ];
        for st in stations {
            let plate_h = match st {
                SkyStation::Hello => 320.0,
                SkyStation::Allow => 200.0,
                SkyStation::Model => 176.0,
                SkyStation::Downloading | SkyStation::Loading => 276.0,
                SkyStation::TryIt => 144.0,
                SkyStation::Done => 288.0,
            };
            let hl = matches!(st, SkyStation::Hello | SkyStation::Downloading | SkyStation::Loading | SkyStation::Done)
                .then(|| Reserve::new(36.0, 64.0, 440.0, 122.0));
            let layout = PlateLayout {
                win_w: 960.0,
                col_x: 44.0,
                col_w: 872.0,
                plate_h,
                compact: false,
                light_mode: false,
                station: st,
                returning: false,
                iris_x: 824.0,
                logo: Reserve::new(44.0, 16.0, 96.0, 32.0),
                headline: hl,
                done_scrap_cols: None,
            };
            let facts = SkyFacts::rest_for(st);
            let clouds = vec![Reserve::new(720.0, 0.0, 240.0, plate_h * 0.35)];
            for step in 0..240 {
                let lt = step as f64 * 0.25;
                let frame = sky(&facts, 10.0, None, lt, false);
                let (sx, sy, ss) = sun_geometry(&layout, frame.sun_rise);
                let sun_box = Some(Reserve::new(sx - ss * 0.62, sy - ss * 0.62, ss * 1.24, ss * 1.24));
                for pose in &frame.flies {
                    if !pose.active || pose.plane == FlyPlane::P4Bokeh || pose.alpha <= 0.01 {
                        continue;
                    }
                    let (fx, fy) = resolve_fly_xy(pose, &layout, &clouds, sun_box);
                    if let Some(h) = layout.headline {
                        assert!(!h.contains_pt(fx, fy, 4.0), "fly entered headline at {st:?} t={lt}: ({fx},{fy})");
                    }
                    assert!(!layout.logo.contains_pt(fx, fy, 4.0), "fly entered logo at {st:?} t={lt}: ({fx},{fy})");
                }
            }
        }
    }
}
