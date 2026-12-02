//! "The Proof Sheet": supporting risograph press impressions on Setup's warm paper below the
//! Living Plate sky.
//!
//! Everything here is extra light drum passes on the same warm oat sheet — never a second card,
//! never a table surface, never a flat gradient, never interactive, and never in the accessibility
//! tree. Five 8-bit greyscale density masks (`gpui/assets/setup/*.png`) are decoded once into
//! memory and printed on demand through `riso::print_with` keyed only by asset and display scale,
//! so resizing the setup window never re-prints any plate.

use std::sync::OnceLock;

use gpui::{AnyElement, Div, IntoElement, ParentElement, Styled, div, point};
use tiny_skia::{FillRule, Mask, PathBuilder};

use crate::parts::{at, drawn, printed, sized, z};
use crate::pen;
use crate::riso::{self, Img, Plate, Rgb8, Rng, hue, ink, over};

/// Same riso sky ink as `setup::SKY` (`#89A8DC`).
const SKY: Rgb8 = (137, 168, 220);

const GRASS_PNG: &[u8] = include_bytes!("../assets/setup/setup_press_grass.png");
const SEEDHEAD_PNG: &[u8] = include_bytes!("../assets/setup/setup_press_seedhead.png");
const DRIFT_PNG: &[u8] = include_bytes!("../assets/setup/setup_press_drift.png");
const SETOFF_LEFT_PNG: &[u8] = include_bytes!("../assets/setup/setup_setoff_left.png");
const SETOFF_RIGHT_PNG: &[u8] = include_bytes!("../assets/setup/setup_setoff_right.png");

const GRASS_PT: (f32, f32) = (168.0, 420.0);
const SEEDHEAD_PT: (f32, f32) = (150.0, 380.0);
const DRIFT_PT: (f32, f32) = (120.0, 160.0);
const SETOFF_PT: (f32, f32) = (720.0, 180.0);

/// Decoded 8-bit density mask (`0` = bare paper, `255` = full ink coverage), plus its measured
/// top empty band in logical points so placement checks exact ink bounds.
struct DensityMask {
    w: u32,
    h: u32,
    data: Vec<u8>,
    /// Normalized fraction of height at the top that is strictly zero (`0.0..1.0`).
    top_clear_frac: f32,
}

impl DensityMask {
    fn decode(bytes: &[u8]) -> Self {
        let gray = image::load_from_memory(bytes)
            .expect("embedded setup proof mask PNG must decode")
            .to_luma8();
        let (w, h) = gray.dimensions();
        let data = gray.into_raw();
        let mut first_row = h;
        'outer: for y in 0..h {
            let row = &data[(y * w) as usize..((y + 1) * w) as usize];
            for &v in row {
                if v > 0 {
                    first_row = y;
                    break 'outer;
                }
            }
        }
        let top_clear_frac = first_row as f32 / h.max(1) as f32;
        Self { w, h, data, top_clear_frac }
    }

    /// Bilinear sample at normalized-ish pixel coords `(sx, sy)` in `0..w × 0..h`, returning `0`
    /// outside bounds so off-register drum shifts never smear border pixels.
    #[inline]
    fn sample(&self, sx: f32, sy: f32) -> u8 {
        if sx < 0.0 || sy < 0.0 || sx >= self.w as f32 || sy >= self.h as f32 {
            return 0;
        }
        let x0 = sx.floor() as i32;
        let y0 = sy.floor() as i32;
        let fx = sx - x0 as f32;
        let fy = sy - y0 as f32;
        let get = |x: i32, y: i32| -> f32 {
            if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
                0.0
            } else {
                self.data[(y as u32 * self.w + x as u32) as usize] as f32
            }
        };
        let v00 = get(x0, y0);
        let v10 = get(x0 + 1, y0);
        let v01 = get(x0, y0 + 1);
        let v11 = get(x0 + 1, y0 + 1);
        let top = v00 + (v10 - v00) * fx;
        let bot = v01 + (v11 - v01) * fx;
        (top + (bot - top) * fy).round().clamp(0.0, 255.0) as u8
    }

    /// Resamples into a `tiny_skia::Mask` sized to `plate.px()`, shifted in logical points by
    /// `(shift_x_pt, shift_y_pt)` (positive shifts the printed impression right / down).
    fn to_plate_mask(&self, plate: &Plate, shift_x_pt: f32, shift_y_pt: f32) -> Mask {
        let (pw, ph) = plate.px();
        let mut mask = plate.mask();
        let dst = mask.data_mut();
        let scale_x = self.w as f32 / plate.w;
        let scale_y = self.h as f32 / plate.h;
        for py in 0..ph {
            let pt_y = (py as f32 + 0.5) / ph as f32 * plate.h - shift_y_pt;
            let sy = pt_y * scale_y - 0.5;
            let row_off = (py * pw) as usize;
            for px in 0..pw {
                let pt_x = (px as f32 + 0.5) / pw as f32 * plate.w - shift_x_pt;
                let sx = pt_x * scale_x - 0.5;
                dst[row_off + px as usize] = self.sample(sx, sy);
            }
        }
        mask
    }
}

fn grass_mask() -> &'static DensityMask {
    static M: OnceLock<DensityMask> = OnceLock::new();
    M.get_or_init(|| DensityMask::decode(GRASS_PNG))
}

fn seedhead_mask() -> &'static DensityMask {
    static M: OnceLock<DensityMask> = OnceLock::new();
    M.get_or_init(|| DensityMask::decode(SEEDHEAD_PNG))
}

fn drift_mask() -> &'static DensityMask {
    static M: OnceLock<DensityMask> = OnceLock::new();
    M.get_or_init(|| DensityMask::decode(DRIFT_PNG))
}

fn setoff_left_mask() -> &'static DensityMask {
    static M: OnceLock<DensityMask> = OnceLock::new();
    M.get_or_init(|| DensityMask::decode(SETOFF_LEFT_PNG))
}

fn setoff_right_mask() -> &'static DensityMask {
    static M: OnceLock<DensityMask> = OnceLock::new();
    M.get_or_init(|| DensityMask::decode(SETOFF_RIGHT_PNG))
}

/// Prints a pressed-plant density mask as two offset riso drums: warm crema (`alpha_crema`,
/// grid 0.85, specks 0.85) overlaid with a faint sky pass (`alpha_sky`, shifted `(-1.5, +1.0)pt`,
/// different seed). Cached strictly by `(key, scale)` — never depends on window dimensions.
fn plant_img(
    key: &str,
    mask: &DensityMask,
    size_pt: (f32, f32),
    alpha_crema: f32,
    alpha_sky: f32,
    seed_crema: i64,
    seed_sky: i64,
    scale: f32,
) -> Img {
    let plate = Plate { w: size_pt.0, h: size_pt.1, scale };
    riso::cached(format!("setup-proof-{key}"), &plate, || {
        let m_crema = mask.to_plate_mask(&plate, 0.0, 0.0);
        let m_sky = mask.to_plate_mask(&plate, -1.5, 1.0);
        let mut out = riso::print_with(&plate, ink::CREMA, seed_crema, 0.85, 0.85, &m_crema, alpha_crema, |c| c);
        let sky_pass = riso::print_with(&plate, SKY, seed_sky, 0.85, 0.85, &m_sky, alpha_sky, |c| c);
        riso::lay(&mut out, &sky_pass);
        out
    })
}

/// Prints a corner sky ink set-off cloud using the sky plate's exact screen (`grid 1.0, specks 1.0`,
/// `α 0.16`). Cached strictly by `(key, scale)`.
fn setoff_img(key: &str, mask: &DensityMask, seed: i64, scale: f32) -> Img {
    let plate = Plate { w: SETOFF_PT.0, h: SETOFF_PT.1, scale };
    riso::cached(format!("setup-proof-{key}"), &plate, || {
        let m = mask.to_plate_mask(&plate, 0.0, 0.0);
        riso::print_with(&plate, SKY, seed, 1.0, 1.0, &m, 0.16, |c| c)
    })
}

/// One horizontal 256×14pt tile of static seeded sky specks right under the Living Plate's bottom
/// contour (`depth_pt` deep, `density` probability per 2pt cell). Tiled across width so resizing
/// never re-prints anything.
fn spray_tile(key: &str, depth_pt: f32, density: f32, seed: i64, scale: f32) -> Img {
    let plate = Plate { w: 256.0, h: 14.0, scale };
    riso::cached(format!("setup-proof-spray-{key}"), &plate, || {
        let (pw, ph) = plate.px();
        let mut rgba = vec![0u8; (pw * ph * 4) as usize];
        let mut rng = Rng::new(seed);
        let cells_x = 128usize;
        let cells_y = (depth_pt / 1.5).ceil() as usize;
        for cy in 0..cells_y.max(1) {
            let fy = (cy as f32 + 0.5) / cells_y.max(1) as f32;
            // Taper density smoothly as we move down away from the contour edge.
            let p_here = density * (1.0 - fy * 0.72);
            for cx in 0..cells_x {
                if rng.f() > p_here {
                    continue;
                }
                let x_pt = (cx as f32 + rng.f()) * 2.0;
                let y_pt = (cy as f32 + rng.f()) * (depth_pt / cells_y.max(1) as f32);
                if y_pt >= depth_pt {
                    continue;
                }
                let size_px = if rng.f() < 0.72 { 1 } else { 2 };
                let alpha = ((0.38 + rng.f() * 0.34) * (1.0 - fy * 0.45) * 255.0).round() as u8;
                let bx = (x_pt * scale).floor() as i32;
                let by = (y_pt * scale).floor() as i32;
                for dy in 0..size_px {
                    for dx in 0..size_px {
                        let px_x = bx + dx;
                        let px_y = by + dy;
                        if px_x >= 0 && px_x < pw as i32 && px_y >= 0 && px_y < ph as i32 {
                            let i = (px_y as u32 * pw + px_x as u32) as usize * 4;
                            rgba[i] = SKY.0;
                            rgba[i + 1] = SKY.1;
                            rgba[i + 2] = SKY.2;
                            rgba[i + 3] = rgba[i + 3].max(alpha);
                        }
                    }
                }
            }
        }
        rgba
    })
}

/// Pinned static spray of sky specks under the Living Plate's bottom contour (S4: reduced 40%
/// density so it reads as delicate press mist, never TV static).
pub fn plate_spray_layer(win_w: f32, col_x: f32, col_w: f32, scale: f32) -> AnyElement {
    let margin_tile = spray_tile("margin-s4", 11.0, 0.044, 731, scale);
    let col_tile = spray_tile("col-s4", 5.5, 0.021, 737, scale);
    let col_left = col_x.max(0.0);
    let col_right = (col_x + col_w).min(win_w);
    let tile_w = z(256.0);
    let tile_h = z(14.0);
    gpui::canvas(|_, _, _| (), move |bounds, _, window, _| {
        let paint_band = |x0_pt: f32, x1_pt: f32, tile: &Img, window: &mut gpui::Window| {
            let span_pt = x1_pt - x0_pt;
            if span_pt <= 0.5 {
                return;
            }
            let band = gpui::Bounds {
                origin: point(bounds.origin.x + z(x0_pt), bounds.origin.y),
                size: gpui::size(z(span_pt), tile_h),
            };
            window.with_content_mask(Some(gpui::ContentMask { bounds: band }), |window| {
                let mut x = x0_pt - (x0_pt % 256.0);
                while x < x1_pt {
                    let rect = gpui::Bounds {
                        origin: point(bounds.origin.x + z(x), bounds.origin.y),
                        size: gpui::size(tile_w, tile_h),
                    };
                    let _ = window.paint_image(rect, rect, Default::default(), tile.clone(), 0, false);
                    x += 256.0;
                }
            });
        };
        paint_band(0.0, col_left, &margin_tile, window);
        paint_band(col_left, col_right, &col_tile, window);
        paint_band(col_right, win_w, &margin_tile, window);
    })
    .flex_none()
    .w(z(win_w))
    .h(tile_h)
    .into_any_element()
}

/// Screened bottom-center registration dot + 4 true-ink drum swatches (S3: sky, pink `#EC6EB0`,
/// deep meadow green `#16462E`, espresso `#2A1A16`), cached once per scale.
fn registration_swatches_img(scale: f32) -> Img {
    let plate = Plate { w: 86.0, h: 16.0, scale };
    riso::cached("setup-proof-reg-swatches-v2".into(), &plate, || {
        // Screened 8pt sky dot centered at (8, 8).
        let mut pb = PathBuilder::new();
        pb.push_circle(8.0, 8.0, 4.0);
        let mut dot_mask = plate.mask();
        if let Some(p) = pb.finish() {
            dot_mask.fill_path(&p, FillRule::Winding, true, plate.transform());
        }
        let mut out = riso::print_with(&plate, SKY, 751, 0.9, 0.9, &dot_mask, 0.44, |c| c);

        // 14pt right of the 12pt target (x = 28): four 8×5pt screened job-ink swatches, 3pt apart.
        let swatches: [(f32, Rgb8, f32, i64); 4] = [
            (28.0, (120, 162, 220), 0.86, 753),
            (39.0, (236, 110, 176), 0.86, 755),
            (50.0, (22, 70, 46), 0.78, 757),
            (61.0, ink::INK, 0.74, 759),
        ];
        for (sx, rgb, alpha, seed) in swatches {
            let mut m = plate.mask();
            let rect = pen::hand_rect(seed, 0.25, 0.0, false, sx, 5.5, 8.0, 5.0);
            if let Some(p) = rect.skia() {
                m.fill_path(&p, FillRule::Winding, true, plate.transform());
            }
            let pass = riso::print_with(&plate, rgb, seed, 0.9, 0.9, &m, alpha, |c| c);
            riso::lay(&mut out, &pass);
        }
        out
    })
}

/// Axis-aligned keep-out box in page coordinates (`y = 0` at top of Living Plate, below title bar).
#[derive(Clone, Copy, Debug)]
pub struct KeepOut {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl KeepOut {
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
}

/// Inputs to the Proof Sheet layout solver, all in page coordinates (`y = 0` at Living Plate top).
#[derive(Clone, Debug)]
pub struct ProofSpec {
    pub win_w: f32,
    pub col_x: f32,
    pub col_w: f32,
    pub plate_h: f32,
    pub sheet_bottom: f32,
    /// True bottom of every UI control, caption, keycap, HandNote, red note, or Done scrap.
    pub content_bottom: f32,
    /// Flower / bud / garden bounds that supporting art must clear by ≥ 48pt (≥ 64pt on Try).
    pub keep_outs: Vec<KeepOut>,
    /// Disabled on `Station::TryIt` so the grass never rises beside the watching bud on the left.
    pub allow_left_rise: bool,
    /// Extra bud clearance on `Station::TryIt` (`64.0`, otherwise `48.0`).
    pub left_keep_out_pad: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct PiecePlacement {
    pub x: f32,
    pub y: f32,
    pub opacity: f32,
}

#[derive(Clone, Debug)]
pub struct ProofLayout {
    pub setoff_left: Option<PiecePlacement>,
    pub setoff_right: Option<PiecePlacement>,
    pub grass: Option<PiecePlacement>,
    pub seedhead: Option<PiecePlacement>,
    pub drift: Option<PiecePlacement>,
    pub crop_marks: Option<(f32, f32, f32, f32)>,
    pub reg_target: Option<(f32, f32)>,
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if (edge1 - edge0).abs() < 1e-5 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn horiz_within(a0: f32, a1: f32, b0: f32, b1: f32, pad: f32) -> bool {
    a0 <= b1 + pad && a1 >= b0 - pad
}

/// Pure, continuous layout solver for every Proof Sheet piece — zero breakpoints and zero jumps
/// across arbitrary window sizes (`580×440` → `1920×1080`).
pub fn solve(spec: &ProofSpec) -> ProofLayout {
    let win_w = spec.win_w;
    let col_x = spec.col_x;
    let col_w = spec.col_w;
    let right_margin = (win_w - (col_x + col_w)).max(0.0);
    let plate_h = spec.plate_h;
    let sheet_bottom = spec.sheet_bottom;
    let content_bottom = spec.content_bottom;

    let grass_top_clear = grass_mask().top_clear_frac * GRASS_PT.1;
    let seed_top_clear = seedhead_mask().top_clear_frac * SEEDHEAD_PT.1;
    let setoff_l_clear = setoff_left_mask().top_clear_frac * SETOFF_PT.1;
    let setoff_r_clear = setoff_right_mask().top_clear_frac * SETOFF_PT.1;

    // 1. Corner set-off clouds (flush bottom-left and bottom-right; ink strictly >= content_bottom + 16pt).
    let solve_setoff = |x: f32, top_clear: f32| -> Option<PiecePlacement> {
        let top_rest = sheet_bottom - SETOFF_PT.1;
        let mut floor = (content_bottom + 16.0 - top_clear).max(plate_h + 16.0 - top_clear);
        for ko in &spec.keep_outs {
            if horiz_within(x, x + SETOFF_PT.0 * 0.62, ko.x, ko.right(), 48.0) {
                floor = floor.max(ko.bottom() + 48.0 - top_clear);
            }
        }
        let top = top_rest.max(floor);
        let visible_ink = sheet_bottom - (top + top_clear);
        let op = smoothstep(24.0, 56.0, visible_ink);
        if op <= 0.005 { None } else { Some(PiecePlacement { x, y: top, opacity: op }) }
    };
    let setoff_left = solve_setoff(0.0, setoff_l_clear);
    let setoff_right = if win_w >= 400.0 {
        solve_setoff(win_w - SETOFF_PT.0, setoff_r_clear)
    } else {
        None
    };

    // 2. Grass (left corner, bleeds 24pt left & bottom; rises smoothly into wide left margin).
    let grass_x: f32 = -24.0;
    let grass = {
        let top_rest = sheet_bottom - GRASS_PT.1 + 24.0;
        let floor_below = content_bottom + 16.0 - grass_top_clear;
        let r = if spec.allow_left_rise {
            smoothstep(168.0, 280.0, col_x)
        } else {
            0.0
        };
        let mut top_below = top_rest.max(floor_below);
        let mut top_side = top_rest.max(plate_h + 48.0 - grass_top_clear);
        let ink_l = (grass_x).max(0.0);
        let ink_r = grass_x + GRASS_PT.0 - 8.0;
        for ko in &spec.keep_outs {
            if horiz_within(ink_l, ink_r, ko.x, ko.right(), spec.left_keep_out_pad) {
                let ko_floor = ko.bottom() + spec.left_keep_out_pad - grass_top_clear;
                top_below = top_below.max(ko_floor);
                top_side = top_side.max(ko_floor);
            }
        }
        let top = lerp(top_below, top_side, r);
        let visible_ink = sheet_bottom - (top + grass_top_clear);
        let op = smoothstep(28.0, 60.0, visible_ink);
        if op <= 0.005 { None } else { Some(PiecePlacement { x: grass_x, y: top, opacity: op }) }
    };

    // 3. Seedhead (right corner, bleeds 20pt right & 24pt bottom; dropped if win_w < 400).
    let seed_x = win_w - SEEDHEAD_PT.0 + 20.0;
    let mut seed_ink_top = sheet_bottom;
    let seedhead = if win_w >= 400.0 {
        let top_rest = sheet_bottom - SEEDHEAD_PT.1 + 24.0;
        let floor_below = content_bottom + 16.0 - seed_top_clear;
        let r = smoothstep(154.0, 266.0, right_margin);
        let mut top_below = top_rest.max(floor_below);
        let mut top_side = top_rest.max(plate_h + 48.0 - seed_top_clear);
        let ink_l = seed_x + 8.0;
        let ink_r = (seed_x + SEEDHEAD_PT.0).min(win_w);
        for ko in &spec.keep_outs {
            if horiz_within(ink_l, ink_r, ko.x, ko.right(), 48.0) {
                let ko_floor = ko.bottom() + 48.0 - seed_top_clear;
                top_below = top_below.max(ko_floor);
                top_side = top_side.max(ko_floor);
            }
        }
        let top = lerp(top_below, top_side, r);
        let visible_ink = sheet_bottom - (top + seed_top_clear);
        let op = smoothstep(28.0, 60.0, visible_ink);
        if op <= 0.005 {
            None
        } else {
            seed_ink_top = top + seed_top_clear;
            Some(PiecePlacement { x: seed_x, y: top, opacity: op })
        }
    } else {
        None
    };

    // 4. Right-edge anchored pressed willow sprig (M1 fix):
    //    NEVER free-floating in mid-paper — anchored to the window's right edge with >= 44% cropped
    //    off the right sheet edge, dropped completely when right gutter < 120pt, clear of keep-outs
    //    and >= 48pt above seedhead's ink top.
    let drift = if right_margin >= 120.0 {
        let dx = win_w - DRIFT_PT.0 * 0.56;
        let dy = plate_h + 76.0;
        let margin_op = smoothstep(120.0, 168.0, right_margin);
        let seed_gap = seed_ink_top - (dy + DRIFT_PT.1 - 12.0);
        let seed_op = smoothstep(48.0, 76.0, seed_gap);
        let mut ko_op = 1.0f32;
        for ko in &spec.keep_outs {
            let gap_x = (dx + 10.0 - ko.right()).max(ko.x - win_w).max(0.0);
            let gap_y = (dy + 10.0 - ko.bottom()).max(ko.y - (dy + DRIFT_PT.1 - 10.0)).max(0.0);
            let dist = gap_x.hypot(gap_y);
            ko_op = ko_op.min(smoothstep(64.0, 88.0, dist));
        }
        let op = margin_op * seed_op * ko_op;
        if op <= 0.005 { None } else { Some(PiecePlacement { x: dx, y: dy, opacity: op }) }
    } else {
        None
    };

    // 5. Four-corner crop marks framing the editorial page area (col_x >= 36 only, never colliding
    //    with bottom UI like `Set up later` — M3 fix).
    let crop_marks = if col_x >= 36.0 && right_margin >= 36.0 && sheet_bottom - plate_h >= 120.0 {
        let x0 = col_x - 16.0;
        let x1 = col_x + col_w + 16.0;
        let y0 = plate_h + 28.0;
        let y1 = (sheet_bottom - 24.0).max(content_bottom + 14.0);
        if y1 > y0 + 48.0 && y1 <= sheet_bottom - 12.0 {
            Some((x0, y0, x1, y1))
        } else {
            None
        }
    } else {
        None
    };

    // 6. Optional bottom-center registration crosshair + 4 screened true-ink drum swatches (slack >= 44pt).
    let center_slack = sheet_bottom - content_bottom;
    let reg_target = if center_slack >= 44.0 && win_w >= 480.0 {
        let cx = win_w * 0.5;
        let cy = sheet_bottom - 18.0;
        let clear = spec.keep_outs.iter().all(|ko| {
            let gx = (cx - 10.0 - ko.right()).max(ko.x - (cx + 78.0)).max(0.0);
            let gy = (cy - 8.0 - ko.bottom()).max(ko.y - (cy + 8.0)).max(0.0);
            gx.hypot(gy) >= 48.0
        });
        if clear { Some((cx, cy)) } else { None }
    } else {
        None
    };

    ProofLayout { setoff_left, setoff_right, grass, seedhead, drift, crop_marks, reg_target }
}

/// Short seeded hand-wobbled stroke (`len` pt long, 4 Catmull-Rom points) so 12pt crop marks
/// and registration crosshairs never degenerate to a single point under `pen::hand_line`'s step.
fn short_hand_stroke(seed: i64, horizontal: bool, len: f32) -> pen::Pen {
    let mut rng = Rng::new(seed);
    let mut pts = Vec::with_capacity(4);
    for i in 0..4 {
        let t = i as f32 / 3.0;
        let d = t * len;
        let wob = (rng.f() - 0.5) * 0.65;
        if horizontal {
            pts.push([d, 2.0 + wob]);
        } else {
            pts.push([2.0 + wob, d]);
        }
    }
    pen::Pen::catmull_rom(&pts, false)
}

/// Renders one seeded two-drum corner crop mark (two 12pt pen strokes pointing outward with a
/// 4pt gap from corner `(cx, cy)` — espresso α 0.28 + sky α 0.40 offset `(+1.2, +0.9)pt`).
fn crop_mark(cx: f32, cy: f32, dir_x: f32, dir_y: f32, seed: i64) -> Div {
    let esp = over(hue::I12, 0.28, ink::PAPER);
    let sky = over(SKY, 0.40, ink::PAPER);
    let hx = if dir_x < 0.0 { cx - 16.0 } else { cx + 4.0 };
    let vy = if dir_y < 0.0 { cy - 16.0 } else { cy + 4.0 };
    let h_line_e = drawn(12.0, 4.0, short_hand_stroke(seed, true, 12.0), Some(1.0), esp);
    let h_line_s = drawn(12.0, 4.0, short_hand_stroke(seed + 1, true, 12.0), Some(1.0), sky);
    let v_line_e = drawn(4.0, 12.0, short_hand_stroke(seed + 2, false, 12.0), Some(1.0), esp);
    let v_line_s = drawn(4.0, 12.0, short_hand_stroke(seed + 3, false, 12.0), Some(1.0), sky);
    div()
        .absolute()
        .left_0()
        .top_0()
        .child(at(h_line_s, hx + 1.2, cy - 2.0 + 0.9))
        .child(at(h_line_e, hx, cy - 2.0))
        .child(at(v_line_s, cx - 2.0 + 1.2, vy + 0.9))
        .child(at(v_line_e, cx - 2.0, vy))
}

/// Genuine hand-torn riso backing mat (S1): irregular ±2.5pt deckle on right & bottom edges with
/// a 1.5pt lighter exposed fibrous paper-core lip, pure screened crema + paper grain (zero hatch),
/// rotated −0.6° behind the Accessibility spotlight.
/// S1: Hand-torn warm crema backing mat (kept for tests/tooling; Allow now uses `green_mac_stage_img`).
#[allow(dead_code)]
pub fn torn_backing_mat(w: f32, h: f32, seed: i64, scale: f32) -> Img {
    let pad = 6.0f32;
    let rw = (w + pad * 2.0).round().max(52.0);
    let rh = (h + pad * 2.0).round().max(52.0);
    let plate = Plate { w: rw, h: rh, scale };
    riso::cached(format!("setup-proof-torn-mat-v2-{seed}"), &plate, || {
        let mut rng = Rng::new(seed);
        let build_deckle = |inset_r: f32, inset_b: f32, rng: &mut Rng| -> tiny_skia::Path {
            let mut pts: Vec<[f32; 2]> = Vec::new();
            let x0 = pad;
            let y0 = pad;
            let x1 = rw - pad - inset_r;
            let y1 = rh - pad - inset_b;
            let step = 4.0f32;
            // Top edge (hand-cut slight ±0.8pt wobble)
            let nx = ((x1 - x0) / step).ceil().max(8.0) as usize;
            let ny = ((y1 - y0) / step).ceil().max(8.0) as usize;
            for i in 0..=nx {
                let u = i as f32 / nx as f32;
                let x = x0 + u * (x1 - x0);
                let y = y0 + (rng.f() - 0.5) * 1.4;
                pts.push([x, y]);
            }
            // Right edge (genuine irregular torn deckle ±2.5pt with organic clumps!)
            let mut drift = 0.0f32;
            for i in 1..=ny {
                let v = i as f32 / ny as f32;
                drift = (drift * 0.55 + (rng.f() - 0.5) * 3.6).clamp(-2.5, 2.5);
                let jag = (rng.f() - 0.5) * 1.8;
                let x = x1 + (drift + jag).clamp(-2.5, 2.5);
                let y = y0 + v * (y1 - y0);
                pts.push([x, y]);
            }
            // Bottom edge (genuine irregular torn deckle ±2.5pt!)
            drift = 0.0;
            for i in (0..nx).rev() {
                let u = i as f32 / nx as f32;
                drift = (drift * 0.55 + (rng.f() - 0.5) * 3.6).clamp(-2.5, 2.5);
                let jag = (rng.f() - 0.5) * 1.8;
                let x = x0 + u * (x1 - x0);
                let y = y1 + (drift + jag).clamp(-2.5, 2.5);
                pts.push([x, y]);
            }
            // Left edge (hand-cut slight ±0.8pt wobble)
            for i in (1..ny).rev() {
                let v = i as f32 / ny as f32;
                let x = x0 + (rng.f() - 0.5) * 1.4;
                let y = y0 + v * (y1 - y0);
                pts.push([x, y]);
            }
            let mut pb = PathBuilder::new();
            pb.move_to(pts[0][0], pts[0][1]);
            for q in &pts[1..] {
                pb.line_to(q[0], q[1]);
            }
            pb.close();
            pb.finish().unwrap()
        };

        let outer_path = build_deckle(0.0, 0.0, &mut rng);
        let mut rng_inner = Rng::new(seed);
        let inner_path = build_deckle(1.6, 1.6, &mut rng_inner);
        let rot = plate.transform().pre_concat(tiny_skia::Transform::from_rotate_at(-0.6, rw * 0.5, rh * 0.5));

        // 1.5pt exposed fibrous paper-core lip along torn right/bottom edges
        let mut lip_mask = plate.mask();
        lip_mask.fill_path(&outer_path, FillRule::Winding, true, rot);
        let mut out = riso::print_with(&plate, (246, 238, 228), seed + 5, 0.6, 0.7, &lip_mask, 0.94, |c| c);

        // Main crema printed sheet inside the fibrous lip (pure screened crema + grain, ZERO hatch!)
        let mut core_mask = plate.mask();
        core_mask.fill_path(&inner_path, FillRule::Winding, true, rot);
        let crema = riso::print_with(&plate, ink::CREMA, seed + 10, 0.9, 0.9, &core_mask, 0.72, |c| c);
        riso::lay(&mut out, &crema);

        // Subtle paper grain over the torn sheet so it feels like thick deckled cotton stock.
        let grain = riso::grain_rgba(rw, rh, scale, 0.35);
        for (o, (g, &cov)) in out.chunks_exact_mut(4).zip(grain.chunks_exact(4).zip(lip_mask.data())) {
            if cov == 0 || g[3] == 0 {
                continue;
            }
            let a = (g[3] as u32 * cov as u32 / 255) as f32 / 255.0;
            for ch in 0..3 {
                o[ch] = ((o[ch] as f32 * (1.0 - a) + g[ch] as f32 * a).round()).clamp(0.0, 255.0) as u8;
            }
        }
        out
    })
}

/// Hand-torn riso green poster stage (`#309258` plate + `#56AC74` swirling botanical loops + riso
/// halftone dot screen & dry streaks), ported directly from `iris.imabhishek.fyi`'s `#yours`
/// (`Make it yours`) green Mac-mockup section!
/// Returns `(img, stage_w, stage_h, screen_x, screen_y, bar_h)` for the **ONE ✻ SHORTCUT**
/// MacBook screen stage (`Desk.tsx` + `Page.tsx` `#moment` from `iris.imabhishek.fyi`):
/// - Hand-torn blush-pink riso backing sheet (`rgb(248, 200, 222)` with pale wavy brush stripes)
///   peeking cleanly around the top and left of the Mac,
/// - Dark charcoal rounded MacBook screen bezel (`rgb(24, 22, 22)`, top-left radius + bright
///   1px inset rim highlight + soft drop shadow) running cleanly out the right & bottom torn edges,
/// - Inside the rounded Mac display: the `#309258` + `#56AC74` botanical riso desktop wallpaper
///   with subtle cropped sunflower/coral/pink poster blooms (`Desk.tsx` `WALL.flowers`) and
///   (when `!compact`) a frosted translucent macOS menu bar (`rgba(246, 244, 242, 0.80)`).
pub fn mac_settings_stage_img(
    w: f32,
    h: f32,
    compact: bool,
    seed: i64,
    scale: f32,
) -> (Img, f32, f32, f32, f32, f32) {
    mac_stage(w, h, compact, seed, scale, false)
}

/// The same MacBook, seen from its **top-right** corner (the stage mirrored): the bezel's rounded
/// corner and the torn blush print at the top right, the screen running off the left and bottom,
/// the frosted menu bar along its top with the MacBook's notch hanging into it 40% of the way
/// across. Done draws the status items and Iris's flower over it (`setup::mac_menu_bar`).
/// Returns `(img, stage_w, stage_h, screen_right, screen_y, bar_h)`: the screen spans
/// `0..screen_right` across.
pub fn mac_menu_bar_stage_img(w: f32, h: f32, seed: i64, scale: f32) -> (Img, f32, f32, f32, f32, f32) {
    let (img, wb, hb, sx, sy, bar_h) = mac_stage(w, h, false, seed, scale, true);
    (img, wb, hb, wb - sx, sy, bar_h)
}

fn mac_stage(
    w: f32,
    h: f32,
    compact: bool,
    seed: i64,
    scale: f32,
    mirror: bool,
) -> (Img, f32, f32, f32, f32, f32) {
    let wb = (w / 4.0).round() * 4.0;
    let hb = (h / 4.0).round() * 4.0;
    let mat_x = if compact { 7.0 } else { 14.0 };
    let mat_y = if compact { 6.0 } else { 14.0 };
    let bezel_t = if compact { 6.0 } else { 9.5 };
    let sx = mat_x + bezel_t;
    let sy = mat_y + bezel_t;
    let bar_h = if compact { 0.0 } else { 21.0 };

    let plate = Plate { w: wb, h: hb, scale };
    let tag = format!("setup-proof-mac-frame-v1-{}-{}-c{}-{seed}-m{}", wb as i32, hb as i32, compact as u8, mirror as u8);
    let img = riso::cached(tag, &plate, || {
        use std::f32::consts::PI;
        use tiny_skia::{LineCap, LineJoin, Pixmap, Stroke};
        const BLUSH_MAT: Rgb8 = (248, 200, 222);
        const BLUSH_WAVE: Rgb8 = (253, 225, 238);
        const GREEN_PLATE: Rgb8 = (48, 146, 88);
        const GREEN_LOOPS: Rgb8 = (86, 172, 116);
        const FLOWER_RED: Rgb8 = (217, 67, 46);
        const FLOWER_PINK: Rgb8 = (240, 134, 176);
        const FLOWER_YELLOW: Rgb8 = (246, 214, 120);

        let (pw, ph) = plate.px();
        let tf = plate.transform();

        // Helper: rounded top-left corner rectangle extending cleanly past right/bottom edges
        // (matching `Desk.tsx` `bezel` and `screen` which bleed off the right/bottom of the torn print!).
        let tl_corner_rect = |x0: f32, y0: f32, x1: f32, y1: f32, r: f32| -> Option<tiny_skia::Path> {
            let r = r.min((x1 - x0) * 0.45).min((y1 - y0) * 0.45);
            let k = r * 0.552_284_75;
            let mut pb = PathBuilder::new();
            pb.move_to(x0 + r, y0);
            pb.line_to(x1, y0);
            pb.line_to(x1, y1);
            pb.line_to(x0, y1);
            pb.line_to(x0, y0 + r);
            pb.cubic_to(x0, y0 + r - k, x0 + r - k, y0, x0 + r, y0);
            pb.close();
            pb.finish()
        };

        // 1. Hand-torn sheet perimeter mask (deckled along all 4 sides).
        let mut rng = Rng::new(seed);
        let pad = 2.0f32;
        let x0 = pad;
        let y0 = pad;
        let x1 = wb - pad;
        let y1 = hb - pad;
        let top_n = ((wb / 20.0).round() as usize).clamp(10, 28);
        let side_n = ((hb / 20.0).round() as usize).clamp(4, 18);
        let mut pb = PathBuilder::new();
        let mut j = |amp: f32| (rng.f() - 0.5) * 2.0 * amp;
        pb.move_to(x0 + j(1.1), y0 + j(1.1));
        for i in 1..=top_n {
            let f = i as f32 / top_n as f32;
            pb.line_to(x0 + (x1 - x0) * f, y0 + j(1.6));
        }
        for i in 1..=side_n {
            let f = i as f32 / side_n as f32;
            pb.line_to(x1 + j(1.6), y0 + (y1 - y0) * f);
        }
        for i in 1..=top_n {
            let f = 1.0 - i as f32 / top_n as f32;
            pb.line_to(x0 + (x1 - x0) * f, y1 + j(1.6));
        }
        for i in 1..side_n {
            let f = 1.0 - i as f32 / side_n as f32;
            pb.line_to(x0 + j(1.6), y0 + (y1 - y0) * f);
        }
        pb.close();
        let mut torn_mask = plate.mask();
        if let Some(path) = pb.finish() {
            torn_mask.fill_path(&path, FillRule::Winding, true, tf);
        }

        // Helper: intersect a rendered alpha Pixmap with a Mask into a new Mask.
        let clip_mask = |pm: &Pixmap, clip: &tiny_skia::Mask| -> tiny_skia::Mask {
            let mut m = plate.mask();
            let sd = pm.data();
            let cd = clip.data();
            for (idx, dst) in m.data_mut().iter_mut().enumerate() {
                let a = sd[idx * 4 + 3] as u32;
                let c = cd[idx] as u32;
                *dst = ((a * c + 127) / 255) as u8;
            }
            m
        };

        // 2. Outer torn blush print with wavy horizontal stripes (`Patterns.tsx` `waves()`).
        let mut wave_pm = Pixmap::new(pw, ph).unwrap();
        let mut wp = tiny_skia::Paint::default();
        wp.set_color_rgba8(255, 255, 255, 255);
        wp.anti_alias = true;
        let wst = Stroke {
            width: if compact { 6.0 } else { 9.5 },
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        let mut wrng = Rng::new(seed + 19);
        let rows = if compact { 4 } else { 10 };
        for k in 0..rows {
            let yc = (k as f32 + 0.5) * (hb / rows as f32);
            let amp = 3.2 + wrng.f() * 3.8;
            let len = 58.0 + wrng.f() * 34.0;
            let ph0 = wrng.f() * 6.28;
            let mut wpb = PathBuilder::new();
            let mut x = -12.0;
            let mut first = true;
            while x <= wb + 12.0 {
                let y = yc + (x / len * PI * 2.0 + ph0).sin() * amp + (x / 23.0 + ph0 * 2.0).sin() * 1.1;
                if first {
                    wpb.move_to(x, y);
                    first = false;
                } else {
                    wpb.line_to(x, y);
                }
                x += 6.0;
            }
            if let Some(path) = wpb.finish() {
                wave_pm.stroke_path(&path, &wp, &wst, tf, None);
            }
        }
        let wave_mask = clip_mask(&wave_pm, &torn_mask);
        let mut out_rgba = riso::print_with(&plate, BLUSH_MAT, seed, 0.88, 0.80, &torn_mask, 1.0, |c| c);
        let wave_pass = riso::print_with(&plate, BLUSH_WAVE, seed + 23, 0.90, 0.82, &wave_mask, 0.90, |c| c);
        riso::lay(&mut out_rgba, &wave_pass);

        // 3. Dark charcoal MacBook bezel (`rgb(24, 22, 22)`) + soft cast shadow + bright 1px top-left rim.
        let bezel_r = if compact { 12.0 } else { 22.0 };
        let screen_r = if compact { 7.5 } else { 13.5 };
        let mut bezel_pm = Pixmap::new(pw, ph).unwrap();
        if let Some(sh_path) = tl_corner_rect(mat_x - 1.5, mat_y + 2.5, wb + 8.0, hb + 8.0, bezel_r) {
            let mut sp = tiny_skia::Paint::default();
            sp.set_color_rgba8(42, 26, 22, 92);
            sp.anti_alias = true;
            bezel_pm.fill_path(&sh_path, &sp, FillRule::Winding, tf, None);
            crate::meadow_kit::blur(&mut bezel_pm, (if compact { 2.5 } else { 4.2 }) * scale);
        }
        if let Some(bz_path) = tl_corner_rect(mat_x, mat_y, wb + 8.0, hb + 8.0, bezel_r) {
            let mut bp = tiny_skia::Paint::default();
            bp.set_color_rgba8(24, 22, 22, 255);
            bp.anti_alias = true;
            bezel_pm.fill_path(&bz_path, &bp, FillRule::Winding, tf, None);

            // Subtle 1px bright studio highlight along the top-left curved bezel rim.
            if let Some(rim_path) = tl_corner_rect(mat_x + 0.7, mat_y + 0.7, wb + 8.0, hb + 8.0, bezel_r - 0.7) {
                let mut rp = tiny_skia::Paint::default();
                rp.set_color_rgba8(255, 255, 255, 42);
                rp.anti_alias = true;
                let rst = Stroke { width: 1.0, ..Default::default() };
                bezel_pm.stroke_path(&rim_path, &rp, &rst, tf, None);
            }
        }
        // Clip bezel strictly inside the outer torn sheet edge and composite over the blush mat!
        let mut bezel_rgba = crate::meadow_kit::straight(&bezel_pm);
        let tm_d = torn_mask.data();
        for (idx, &a) in tm_d.iter().enumerate() {
            let o = idx * 4 + 3;
            bezel_rgba[o] = ((bezel_rgba[o] as u32 * a as u32 + 127) / 255) as u8;
        }
        riso::lay(&mut out_rgba, &bezel_rgba);

        // 4. Inner Mac display screen mask = inner rounded corner ∩ torn outer mask.
        let mut screen_mask = plate.mask();
        if let Some(sc_path) = tl_corner_rect(sx, sy, wb + 8.0, hb + 8.0, screen_r) {
            screen_mask.fill_path(&sc_path, FillRule::Winding, true, tf);
        }
        for (dst, &t) in screen_mask.data_mut().iter_mut().zip(tm_d.iter()) {
            *dst = ((*dst as u32 * t as u32 + 127) / 255) as u8;
        }

        // 5. Green botanical desktop wallpaper inside the Mac display (`Desk.tsx` `WALL`).
        let mut wall_rgba = riso::print_with(&plate, GREEN_PLATE, seed + 31, 0.88, 0.78, &screen_mask, 1.0, |c| c);

        // Pale-green swirling botanical loops (`#56AC74`).
        let mut loop_rng = Rng::new(seed + 57);
        let mut loop_pm = Pixmap::new(pw, ph).unwrap();
        let mut lp_paint = tiny_skia::Paint::default();
        lp_paint.set_color_rgba8(255, 255, 255, 255);
        lp_paint.anti_alias = true;
        let lst = Stroke {
            width: if compact { 6.5 } else { 9.5 },
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        let sw = (wb - sx).max(40.0);
        let sh = (hb - sy).max(24.0);
        let count = if compact { 4 } else { 7 };
        let petals_opts = [2.5f32, 3.0, 2.5, 3.5];
        for k in 0..count {
            let cx = sx + loop_rng.f() * sw;
            let cy = sy + loop_rng.f() * sh;
            let rad_base = sw.min(sh) * (0.28 + loop_rng.f() * 0.30);
            let petals = petals_opts[(k + (loop_rng.f() * 4.0) as usize) % 4];
            let turn = loop_rng.f() * PI * 2.0;
            let w0 = loop_rng.f() * 6.0;
            let w1 = loop_rng.f() * 6.0;
            let span = if (petals - petals.floor()).abs() > 0.01 { 4.0 * PI } else { 2.0 * PI };
            let mut lpb = PathBuilder::new();
            let steps = 96usize;
            for i in 0..=steps {
                let t = (i as f32 / steps as f32) * span;
                let r = rad_base
                    * (0.26 + 0.74 * (petals * t * 0.5).cos().abs())
                    * (1.0 + 0.06 * (t * 3.0 + w0).sin() + 0.04 * (t * 7.0 + w1).sin());
                let px = cx + (t + turn).cos() * r;
                let py = cy + (t + turn).sin() * r;
                if i == 0 {
                    lpb.move_to(px, py);
                } else {
                    lpb.line_to(px, py);
                }
            }
            if let Some(p) = lpb.finish() {
                loop_pm.stroke_path(&p, &lp_paint, &lst, tf, None);
            }
        }
        let loop_mask = clip_mask(&loop_pm, &screen_mask);
        let loops_pass = riso::print_with(&plate, GREEN_LOOPS, seed + 41, 0.90, 0.80, &loop_mask, 0.92, |c| c);
        riso::lay(&mut wall_rgba, &loops_pass);

        // Cropped poster flower blooms peeking around the desktop margins (`Desk.tsx` `WALL.flowers`).
        if !compact {
            let flowers: [(f32, f32, f32, f32, f32, f32, Rgb8, i64); 3] = [
                (sx + sw * 0.95, sy + sh * 0.24, 28.0, 4.0, 0.2, 11.0, FLOWER_YELLOW, seed + 61),
                (sx + sw * 0.94, sy + sh * 0.88, 66.0, 5.0, 0.3, 21.0, FLOWER_RED, seed + 67),
                (sx + sw * 0.09, sy + sh * 0.98, 48.0, 5.0, 1.1, 15.0, FLOWER_PINK, seed + 71),
            ];
            for (fx, fy, rad, petals, turn, width, color, fseed) in flowers {
                let mut fpm = Pixmap::new(pw, ph).unwrap();
                let mut fpb = PathBuilder::new();
                let n = 120usize;
                for i in 0..=n {
                    let t = (i as f32 / n as f32) * PI * 2.0;
                    let r = rad
                        * (0.55 + 0.45 * (petals * t * 0.5).cos().abs())
                        * (1.0 + 0.05 * (t * 3.0 + fseed as f32).sin());
                    let px = fx + (t + turn).cos() * r;
                    let py = fy + (t + turn).sin() * r;
                    if i == 0 {
                        fpb.move_to(px, py);
                    } else {
                        fpb.line_to(px, py);
                    }
                }
                fpb.close();
                if let Some(p) = fpb.finish() {
                    let fst = Stroke { width, line_join: LineJoin::Round, ..Default::default() };
                    fpm.stroke_path(&p, &lp_paint, &fst, tf, None);
                }
                let fmask = clip_mask(&fpm, &screen_mask);
                let fpass = riso::print_with(&plate, color, fseed, 0.90, 0.82, &fmask, 0.94, |c| c);
                riso::lay(&mut wall_rgba, &fpass);
            }
        }
        riso::lay(&mut out_rgba, &wall_rgba);

        // 6. Frosted translucent macOS menu bar along the top of the Mac display (`y = sy..sy+bar_h`).
        if bar_h > 0.0 {
            let mut bar_pm = Pixmap::new(pw, ph).unwrap();
            if let Some(br) = tiny_skia::Rect::from_xywh(sx, sy, wb - sx + 4.0, bar_h) {
                let mut bp = tiny_skia::Paint::default();
                // Allow's System Settings bar is light; Done's menu bar is dark, the way the
                // white-and-pink flower sits in it.
                if mirror { bp.set_color_rgba8(30, 26, 26, 196) } else { bp.set_color_rgba8(246, 244, 242, 206) }
                bar_pm.fill_rect(br, &bp, tf, None);
            }
            if let Some(rule) = tiny_skia::Rect::from_xywh(sx, sy + bar_h - 0.8, wb - sx + 4.0, 0.8) {
                let mut rp = tiny_skia::Paint::default();
                rp.set_color_rgba8(24, 18, 16, 28);
                bar_pm.fill_rect(rule, &rp, tf, None);
            }
            let mut bar_rgba = crate::meadow_kit::straight(&bar_pm);
            let sm_d = screen_mask.data();
            for (idx, &a) in sm_d.iter().enumerate() {
                let o = idx * 4 + 3;
                bar_rgba[o] = ((bar_rgba[o] as u32 * a as u32 + 127) / 255) as u8;
            }
            riso::lay(&mut out_rgba, &bar_rgba);
        }

        // 7. The MacBook's notch, hanging from the bezel into the menu bar (drawn before the
        //    mirror, so it lands 40% of the way across the visible screen).
        if mirror && bar_h > 0.0 {
            let mut n_pm = Pixmap::new(pw, ph).unwrap();
            let nw = 64.0f32;
            let nh = bar_h + 0.5;
            let x0 = sx + (wb - sx) * 0.60 - nw * 0.5;
            let y0 = sy - 1.0;
            let r = 6.5f32;
            let k = r * 0.552_284_75;
            let mut pb = PathBuilder::new();
            pb.move_to(x0, y0);
            pb.line_to(x0 + nw, y0);
            pb.line_to(x0 + nw, y0 + nh - r);
            pb.cubic_to(x0 + nw, y0 + nh - r + k, x0 + nw - r + k, y0 + nh, x0 + nw - r, y0 + nh);
            pb.line_to(x0 + r, y0 + nh);
            pb.cubic_to(x0 + r - k, y0 + nh, x0, y0 + nh - r + k, x0, y0 + nh - r);
            pb.close();
            if let Some(path) = pb.finish() {
                let mut np = tiny_skia::Paint::default();
                np.set_color_rgba8(24, 22, 22, 255);
                np.anti_alias = true;
                n_pm.fill_path(&path, &np, FillRule::Winding, tf, None);
            }
            riso::lay(&mut out_rgba, &crate::meadow_kit::straight(&n_pm));
        }

        if mirror {
            let row = pw as usize * 4;
            for line in out_rgba.chunks_exact_mut(row) {
                let px: Vec<[u8; 4]> = line.chunks_exact(4).rev().map(|c| [c[0], c[1], c[2], c[3]]).collect();
                for (dst, src) in line.chunks_exact_mut(4).zip(px) {
                    dst.copy_from_slice(&src);
                }
            }
        }
        out_rgba
    });
    (img, wb, hb, sx, sy, bar_h)
}

/// Crisp floating rounded macOS window frame (`Desk.tsx` `win` + `titlebar` + `lights` from
/// `iris.imabhishek.fyi`): soft blurred drop shadow over the Mac desktop, 10.5pt rounded warm-paper
/// surface, delicate hairline rim, subtle title bar divider, and 3 crisp macOS traffic lights.
/// Returns `(img, total_w, total_h, pad_x, pad_top)`.
pub fn mac_window_card_img(w: f32, h: f32, show_titlebar: bool, scale: f32) -> (Img, f32, f32, f32, f32) {
    let wb = (w / 2.0).round() * 2.0;
    let hb = (h / 2.0).round() * 2.0;
    let pad_x = 14.0f32;
    let pad_top = 8.0f32;
    let pad_bot = 18.0f32;
    let tw = wb + pad_x * 2.0;
    let th = hb + pad_top + pad_bot;
    let plate = Plate { w: tw, h: th, scale };
    let img = riso::cached(
        format!("setup-proof-mac-win-v2-{}-{}-t{}", wb as i32, hb as i32, show_titlebar as u8),
        &plate,
        || {
            use tiny_skia::{Pixmap, PixmapPaint, Stroke, Transform};
            let (pw, ph) = plate.px();
            let tf = plate.transform();

            let rrect = |x: f32, y: f32, rw: f32, rh: f32, r: f32| -> Option<tiny_skia::Path> {
                let r = r.min(rw * 0.5).min(rh * 0.5);
                let k = r * 0.552_284_75;
                let mut pb = PathBuilder::new();
                pb.move_to(x + r, y);
                pb.line_to(x + rw - r, y);
                pb.cubic_to(x + rw - r + k, y, x + rw, y + r - k, x + rw, y + r);
                pb.line_to(x + rw, y + rh - r);
                pb.cubic_to(x + rw, y + rh - r + k, x + rw - r + k, y + rh, x + rw - r, y + rh);
                pb.line_to(x + r, y + rh);
                pb.cubic_to(x + r - k, y + rh, x, y + rh - r + k, x, y + rh - r);
                pb.line_to(x, y + r);
                pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
                pb.close();
                pb.finish()
            };

            let mut out_pm = Pixmap::new(pw, ph).unwrap();

            // 1. Soft macOS elevation drop shadow (`Desk.tsx` `win`: warm deep shadow on desktop).
            let mut sh_pm = Pixmap::new(pw, ph).unwrap();
            if let Some(sp) = rrect(pad_x, pad_top + 6.0, wb, hb, 10.5) {
                let mut p = tiny_skia::Paint::default();
                p.set_color_rgba8(20, 14, 12, 86);
                p.anti_alias = true;
                sh_pm.fill_path(&sp, &p, FillRule::Winding, tf, None);
            }
            crate::meadow_kit::blur(&mut sh_pm, 5.2 * scale);
            out_pm.draw_pixmap(0, 0, sh_pm.as_ref(), &PixmapPaint::default(), Transform::identity(), None);

            // 2. Crisp rounded macOS window body (`rgb(252, 250, 247)`, matching `Desk.tsx` `win`).
            if let Some(wp) = rrect(pad_x, pad_top, wb, hb, 10.5) {
                let mut fill_p = tiny_skia::Paint::default();
                fill_p.set_color_rgba8(252, 250, 247, 255);
                fill_p.anti_alias = true;
                out_pm.fill_path(&wp, &fill_p, FillRule::Winding, tf, None);

                // Subtle hairline rim (`rgba(0, 0, 0, 0.20)`).
                let mut rim_p = tiny_skia::Paint::default();
                rim_p.set_color_rgba8(24, 18, 16, 56);
                rim_p.anti_alias = true;
                let st = Stroke { width: 0.85, ..Default::default() };
                out_pm.stroke_path(&wp, &rim_p, &st, tf, None);
            }

            if show_titlebar {
                // Subtle hairline rule below titlebar (`y = pad_top + 26`).
                let mut line = PathBuilder::new();
                line.move_to(pad_x + 0.5, pad_top + 26.0);
                line.line_to(pad_x + wb - 0.5, pad_top + 26.0);
                if let Some(lp) = line.finish() {
                    let mut p = tiny_skia::Paint::default();
                    p.set_color_rgba8(24, 18, 16, 22);
                    let st = Stroke { width: 0.9, ..Default::default() };
                    out_pm.stroke_path(&lp, &p, &st, tf, None);
                }
                // Authentic soft macOS window traffic lights (`Desk.tsx`: #FF5F56, #FFBD2E, #27C93F).
                let lights: [(u8, u8, u8); 3] = [(255, 95, 86), (255, 189, 46), (39, 201, 63)];
                for (i, (r, g, b)) in lights.into_iter().enumerate() {
                    let cx = pad_x + 13.0 + i as f32 * 11.5;
                    let cy = pad_top + 13.0;
                    if let Some(cp) = PathBuilder::from_circle(cx, cy, 3.8) {
                        let mut fp = tiny_skia::Paint::default();
                        fp.set_color_rgba8(r, g, b, 232);
                        fp.anti_alias = true;
                        out_pm.fill_path(&cp, &fp, FillRule::Winding, tf, None);
                        let mut sp = tiny_skia::Paint::default();
                        sp.set_color_rgba8(24, 18, 16, 42);
                        sp.anti_alias = true;
                        let st = Stroke { width: 0.65, ..Default::default() };
                        out_pm.stroke_path(&cp, &sp, &st, tf, None);
                    }
                }
            }

            crate::meadow_kit::straight(&out_pm)
        },
    );
    (img, tw, th, pad_x, pad_top)
}

/// Hand-torn riso green botanical poster sheet (`#309258` plate + `#56AC74` swirling rose-curve
/// loops printed through our riso screen, matching `iris.imabhishek.fyi`'s `#yours` stage).
/// Returns `(img, stage_w, stage_h)`.
pub fn green_yours_stage_img(w: f32, h: f32, seed: i64, scale: f32) -> (Img, f32, f32) {
    let wb = (w / 4.0).round() * 4.0;
    let hb = (h / 4.0).round() * 4.0;
    let plate = Plate { w: wb, h: hb, scale };
    let img = riso::cached(format!("setup-proof-yours-green-v1-{}-{}-{seed}", wb as i32, hb as i32), &plate, || {
        use std::f32::consts::PI;
        use tiny_skia::{LineCap, LineJoin, Pixmap, Stroke};
        const GREEN_PLATE: Rgb8 = (48, 146, 88);
        const GREEN_LOOPS: Rgb8 = (86, 172, 116);

        let (pw, ph) = plate.px();
        let tf = plate.transform();

        // Hand-torn deckled perimeter mask.
        let mut rng = Rng::new(seed);
        let pad = 2.2f32;
        let x0 = pad;
        let y0 = pad;
        let x1 = wb - pad;
        let y1 = hb - pad;
        let top_n = ((wb / 22.0).round() as usize).clamp(10, 28);
        let side_n = ((hb / 22.0).round() as usize).clamp(5, 18);
        let mut pb = PathBuilder::new();
        let mut j = |amp: f32| (rng.f() - 0.5) * 2.0 * amp;
        pb.move_to(x0 + j(1.2), y0 + j(1.2));
        for i in 1..=top_n {
            let f = i as f32 / top_n as f32;
            pb.line_to(x0 + (x1 - x0) * f, y0 + j(1.8));
        }
        for i in 1..=side_n {
            let f = i as f32 / side_n as f32;
            pb.line_to(x1 + j(1.8), y0 + (y1 - y0) * f);
        }
        for i in 1..=top_n {
            let f = 1.0 - i as f32 / top_n as f32;
            pb.line_to(x0 + (x1 - x0) * f, y1 + j(1.8));
        }
        for i in 1..side_n {
            let f = 1.0 - i as f32 / side_n as f32;
            pb.line_to(x0 + j(1.8), y0 + (y1 - y0) * f);
        }
        pb.close();
        let mut stage_mask = plate.mask();
        if let Some(path) = pb.finish() {
            stage_mask.fill_path(&path, FillRule::Winding, true, tf);
        }

        // Swirling botanical loops (`Patterns.tsx` `loops()`).
        let mut loop_rng = Rng::new(seed + 57);
        let mut loop_pm = Pixmap::new(pw, ph).unwrap();
        let mut lp = tiny_skia::Paint::default();
        lp.set_color_rgba8(255, 255, 255, 255);
        lp.anti_alias = true;
        let st = Stroke {
            width: (wb.min(hb) * 0.048).clamp(7.0, 12.0),
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        let count = if hb < 120.0 { 4 } else { 7 };
        let petals_opts = [2.5f32, 3.0, 2.5, 3.5];
        for k in 0..count {
            let cx = loop_rng.f() * wb;
            let cy = loop_rng.f() * hb;
            let rad_base = wb.min(hb) * (0.30 + loop_rng.f() * 0.30);
            let petals = petals_opts[(k + (loop_rng.f() * 4.0) as usize) % 4];
            let turn = loop_rng.f() * PI * 2.0;
            let w0 = loop_rng.f() * 6.0;
            let w1 = loop_rng.f() * 6.0;
            let span = if (petals - petals.floor()).abs() > 0.01 { 4.0 * PI } else { 2.0 * PI };
            let mut lpb = PathBuilder::new();
            let steps = 110usize;
            for i in 0..=steps {
                let t = (i as f32 / steps as f32) * span;
                let r = rad_base
                    * (0.26 + 0.74 * (petals * t * 0.5).cos().abs())
                    * (1.0 + 0.06 * (t * 3.0 + w0).sin() + 0.04 * (t * 7.0 + w1).sin());
                let px = cx + (t + turn).cos() * r;
                let py = cy + (t + turn).sin() * r;
                if i == 0 {
                    lpb.move_to(px, py);
                } else {
                    lpb.line_to(px, py);
                }
            }
            if let Some(p) = lpb.finish() {
                loop_pm.stroke_path(&p, &lp, &st, tf, None);
            }
        }
        let mut loop_mask = plate.mask();
        let src_d = loop_pm.data();
        let st_d = stage_mask.data();
        for (idx, dst) in loop_mask.data_mut().iter_mut().enumerate() {
            let la = src_d[idx * 4 + 3] as u32;
            let sa = st_d[idx] as u32;
            *dst = ((la * sa + 127) / 255) as u8;
        }

        let mut out = riso::print_with(&plate, GREEN_PLATE, seed, 0.88, 0.78, &stage_mask, 1.0, |c| c);
        let loops_pass = riso::print_with(&plate, GREEN_LOOPS, seed + 13, 0.90, 0.80, &loop_mask, 0.92, |c| c);
        riso::lay(&mut out, &loops_pass);
        out
    });
    (img, wb, hb)
}

/// Floating rounded macOS Iris Settings window shell (`yoursFrame` + `yoursWindow` + `yoursLights`
/// from `iris.imabhishek.fyi`): soft drop shadow onto the torn green sheet, 11pt rounded warm
/// paper body (`rgb(250, 247, 244)`), subtle hairline rim, and 3 quiet translucent espresso
/// traffic-light dots (`rgba(42, 26, 22, 0.16)`) with no horizontal titlebar bar so the mini
/// Iris sidebar runs cleanly to the top corner just like real Iris Settings.
/// Returns `(img, total_w, total_h, pad_x, pad_top)`.
pub fn iris_settings_window_img(w: f32, h: f32, show_lights: bool, scale: f32) -> (Img, f32, f32, f32, f32) {
    let wb = (w / 2.0).round() * 2.0;
    let hb = (h / 2.0).round() * 2.0;
    let pad_x = 14.0f32;
    let pad_top = 8.0f32;
    let pad_bot = 18.0f32;
    let tw = wb + pad_x * 2.0;
    let th = hb + pad_top + pad_bot;
    let plate = Plate { w: tw, h: th, scale };
    let img = riso::cached(
        format!("setup-proof-iris-settings-win-v1-{}-{}-l{}", wb as i32, hb as i32, show_lights as u8),
        &plate,
        || {
            use tiny_skia::{Pixmap, PixmapPaint, Stroke, Transform};
            let (pw, ph) = plate.px();
            let tf = plate.transform();

            let rrect = |x: f32, y: f32, rw: f32, rh: f32, r: f32| -> Option<tiny_skia::Path> {
                let r = r.min(rw * 0.5).min(rh * 0.5);
                let k = r * 0.552_284_75;
                let mut pb = PathBuilder::new();
                pb.move_to(x + r, y);
                pb.line_to(x + rw - r, y);
                pb.cubic_to(x + rw - r + k, y, x + rw, y + r - k, x + rw, y + r);
                pb.line_to(x + rw, y + rh - r);
                pb.cubic_to(x + rw, y + rh - r + k, x + rw - r + k, y + rh, x + rw - r, y + rh);
                pb.line_to(x + r, y + rh);
                pb.cubic_to(x + r - k, y + rh, x, y + rh - r + k, x, y + rh - r);
                pb.line_to(x, y + r);
                pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
                pb.close();
                pb.finish()
            };

            let mut out_pm = Pixmap::new(pw, ph).unwrap();

            // 1. Soft macOS elevation drop shadow.
            let mut sh_pm = Pixmap::new(pw, ph).unwrap();
            if let Some(sp) = rrect(pad_x, pad_top + 6.0, wb, hb, 10.5) {
                let mut p = tiny_skia::Paint::default();
                p.set_color_rgba8(20, 14, 12, 82);
                p.anti_alias = true;
                sh_pm.fill_path(&sp, &p, FillRule::Winding, tf, None);
            }
            crate::meadow_kit::blur(&mut sh_pm, 5.2 * scale);
            out_pm.draw_pixmap(0, 0, sh_pm.as_ref(), &PixmapPaint::default(), Transform::identity(), None);

            // 2. Crisp rounded Iris paper surface (`rgb(250, 247, 244)`).
            if let Some(wp) = rrect(pad_x, pad_top, wb, hb, 10.5) {
                let mut fill_p = tiny_skia::Paint::default();
                fill_p.set_color_rgba8(250, 247, 244, 255);
                fill_p.anti_alias = true;
                out_pm.fill_path(&wp, &fill_p, FillRule::Winding, tf, None);

                let mut rim_p = tiny_skia::Paint::default();
                rim_p.set_color_rgba8(42, 26, 22, 58);
                rim_p.anti_alias = true;
                let st = Stroke { width: 0.85, ..Default::default() };
                out_pm.stroke_path(&wp, &rim_p, &st, tf, None);
            }

            // 3. Quiet translucent espresso traffic-light dots (`yoursLights` from `iris-site`!).
            if show_lights {
                for i in 0..3 {
                    let cx = pad_x + 13.0 + i as f32 * 10.5;
                    let cy = pad_top + 12.0;
                    if let Some(cp) = PathBuilder::from_circle(cx, cy, 3.4) {
                        let mut fp = tiny_skia::Paint::default();
                        fp.set_color_rgba8(42, 26, 22, 42);
                        fp.anti_alias = true;
                        out_pm.fill_path(&cp, &fp, FillRule::Winding, tf, None);
                        let mut sp = tiny_skia::Paint::default();
                        sp.set_color_rgba8(42, 26, 22, 32);
                        sp.anti_alias = true;
                        let st = Stroke { width: 0.65, ..Default::default() };
                        out_pm.stroke_path(&cp, &sp, &st, tf, None);
                    }
                }
            }

            crate::meadow_kit::straight(&out_pm)
        },
    );
    (img, tw, th, pad_x, pad_top)
}

/// Soft concentric screened sun-ripple rings (`360 × 280pt`) radiating gently behind the Ready
/// garden's sun on `ALL ✻ SET` (echoing `iris.imabhishek.fyi`'s `GO WRITE ✻ SOMETHING` footer).
pub fn sun_ripples_img(scale: f32) -> Img {
    let plate = Plate { w: 360.0, h: 280.0, scale };
    riso::cached("setup-proof-sun-ripples".into(), &plate, || {
        let (pw, ph) = plate.px();
        let mut mask = plate.mask();
        let dst = mask.data_mut();
        let cx = plate.w * 0.62;
        let cy = plate.h * 0.56;
        let radii = [46.0f32, 82.0, 120.0, 160.0];
        let half_w = 5.5f32;
        for py in 0..ph {
            let y = (py as f32 + 0.5) / ph as f32 * plate.h;
            for px in 0..pw {
                let x = (px as f32 + 0.5) / pw as f32 * plate.w;
                let dx = x - cx;
                let dy = y - cy;
                let ang = dy.atan2(dx);
                let dist = dx.hypot(dy) + (ang * 2.0 + 0.5).sin() * 2.5 + (ang * 3.0).cos() * 1.4;
                let mut best = 0.0f32;
                for (idx, &rad) in radii.iter().enumerate() {
                    let delta = (dist - rad).abs();
                    if delta < half_w {
                        let t = 1.0 - delta / half_w;
                        let falloff = 1.0 - idx as f32 * 0.16;
                        best = best.max(t * t * falloff);
                    }
                }
                let fade = smoothstep(8.0, 44.0, x) * smoothstep(4.0, 24.0, y);
                let v = (best * fade * 255.0).round() as u8;
                dst[(py * pw + px) as usize] = if v <= 6 { 0 } else { v };
            }
        }
        riso::print_with(&plate, ink::PAPER, 781, 1.0, 0.9, &mask, 0.22, |c| c)
    })
}

/// Renders the entire Proof Sheet paper layer (set-off clouds, pressed botanical impressions,
/// four-corner two-drum crop marks, and bottom-center registration target + drum swatches) in
/// page coordinates, clipped cleanly to `(0..win_w, 0..sheet_bottom)` and offset vertically by
/// `-y_origin` (pass `0.0` for full-page wrapper or `plate_h` when placed inside the scroller).
pub fn paper_layer(spec: &ProofSpec, y_origin: f32, scale: f32) -> Div {
    let layout = solve(spec);
    let h = (spec.sheet_bottom - y_origin).max(1.0);
    let mut layer = sized(spec.win_w, h).overflow_hidden();

    if let Some(p) = layout.setoff_left {
        let img = setoff_img("setoff-left", setoff_left_mask(), 711, scale);
        layer = layer.child(at(
            div().opacity(p.opacity).child(printed(SETOFF_PT.0, SETOFF_PT.1, &img)),
            p.x,
            p.y - y_origin,
        ));
    }
    if let Some(p) = layout.setoff_right {
        let img = setoff_img("setoff-right", setoff_right_mask(), 712, scale);
        layer = layer.child(at(
            div().opacity(p.opacity).child(printed(SETOFF_PT.0, SETOFF_PT.1, &img)),
            p.x,
            p.y - y_origin,
        ));
    }
    if let Some(p) = layout.grass {
        let img = plant_img("grass-v2", grass_mask(), GRASS_PT, 0.74, 0.24, 701, 702, scale);
        layer = layer.child(at(
            div().opacity(p.opacity).child(printed(GRASS_PT.0, GRASS_PT.1, &img)),
            p.x,
            p.y - y_origin,
        ));
    }
    if let Some(p) = layout.seedhead {
        let img = plant_img("seedhead-v2", seedhead_mask(), SEEDHEAD_PT, 0.74, 0.24, 703, 704, scale);
        layer = layer.child(at(
            div().opacity(p.opacity).child(printed(SEEDHEAD_PT.0, SEEDHEAD_PT.1, &img)),
            p.x,
            p.y - y_origin,
        ));
    }
    if let Some(p) = layout.drift {
        let img = plant_img("drift-v2", drift_mask(), DRIFT_PT, 0.56, 0.22, 705, 706, scale);
        layer = layer.child(at(
            div().opacity(p.opacity).child(printed(DRIFT_PT.0, DRIFT_PT.1, &img)),
            p.x,
            p.y - y_origin,
        ));
    }
    if let Some((x0, y0, x1, y1)) = layout.crop_marks {
        layer = layer
            .child(crop_mark(x0, y0 - y_origin, -1.0, -1.0, 741))
            .child(crop_mark(x1, y0 - y_origin, 1.0, -1.0, 745))
            .child(crop_mark(x0, y1 - y_origin, -1.0, 1.0, 749))
            .child(crop_mark(x1, y1 - y_origin, 1.0, 1.0, 753));
    }
    if let Some((cx, cy)) = layout.reg_target {
        let sw = registration_swatches_img(scale);
        let esp = over(hue::I12, 0.26, ink::PAPER);
        let h_cross = drawn(12.0, 4.0, short_hand_stroke(761, true, 12.0), Some(1.0), esp);
        let v_cross = drawn(4.0, 12.0, short_hand_stroke(762, false, 12.0), Some(1.0), esp);
        let tx = cx - 8.0;
        let ty = cy - 8.0 - y_origin;
        layer = layer
            .child(at(printed(86.0, 16.0, &sw), tx, ty))
            .child(at(h_cross, cx - 6.0, cy - 2.0 - y_origin))
            .child(at(v_cross, cx - 2.0, cy - 6.0 - y_origin));
    }
    layer
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_density_masks_decode_with_exact_bounds_and_clean_borders() {
        let g = grass_mask();
        assert_eq!((g.w, g.h), (336, 840));
        let s = seedhead_mask();
        assert_eq!((s.w, s.h), (300, 760));
        let d = drift_mask();
        assert_eq!((d.w, d.h), (240, 320));
        let sl = setoff_left_mask();
        assert_eq!((sl.w, sl.h), (720, 180));
        let sr = setoff_right_mask();
        assert_eq!((sr.w, sr.h), (720, 180));

        // Total embedded asset weight strictly <= 450 KB.
        let total = GRASS_PNG.len() + SEEDHEAD_PNG.len() + DRIFT_PNG.len() + SETOFF_LEFT_PNG.len() + SETOFF_RIGHT_PNG.len();
        assert!(total <= 450 * 1024, "total proof assets {} bytes exceeds 450 KB", total);

        // Verify edge-anchored drift has zero ink on top/left/bottom 20px and bleeds cleanly off right edge.
        for y in 0..d.h {
            for x in 0..d.w {
                if x < 20 || y < 20 || y >= d.h - 20 {
                    assert_eq!(d.data[(y * d.w + x) as usize], 0, "drift non-zero at ({x},{y})");
                }
            }
        }
        let right_edge_ink = (0..d.h).filter(|&y| d.data[(y * d.w + d.w - 1) as usize] > 128).count();
        assert!(right_edge_ink > 0, "drift must bleed cleanly off the right edge");
    }

    #[test]
    fn resize_from_960_to_1440_is_continuous_with_no_jumps() {
        let mut prev_grass_y: Option<f32> = None;
        let mut prev_seed_y: Option<f32> = None;
        for w in (960..=1440).step_by(10) {
            let win_w = w as f32;
            let col_w = (win_w - 88.0).clamp(640.0, 872.0);
            let col_x = ((win_w - col_w) / 2.0).max(16.0);
            let spec = ProofSpec {
                win_w,
                col_x,
                col_w,
                plate_h: 204.0,
                sheet_bottom: 832.0,
                content_bottom: 540.0,
                keep_outs: vec![KeepOut::new(col_x + col_w - 180.0, 20.0, 160.0, 200.0)],
                allow_left_rise: true,
                left_keep_out_pad: 48.0,
            };
            let l = solve(&spec);
            let gy = l.grass.expect("grass visible at 832h").y;
            let sy = l.seedhead.expect("seedhead visible at 832h").y;
            if let Some(pg) = prev_grass_y {
                assert!((gy - pg).abs() <= 24.0, "grass jumped sharply at w={w}: {pg} -> {gy}");
            }
            if let Some(ps) = prev_seed_y {
                assert!((sy - ps).abs() <= 24.0, "seedhead jumped sharply at w={w}: {ps} -> {sy}");
            }
            prev_grass_y = Some(gy);
            prev_seed_y = Some(sy);
        }
    }

    #[test]
    fn narrow_zero_slack_hides_plants_washes_and_crop_marks() {
        let spec = ProofSpec {
            win_w: 600.0,
            col_x: 20.0,
            col_w: 560.0,
            plate_h: 140.0,
            sheet_bottom: 492.0,
            content_bottom: 490.0,
            keep_outs: vec![],
            allow_left_rise: true,
            left_keep_out_pad: 48.0,
        };
        let l = solve(&spec);
        assert!(l.grass.is_none());
        assert!(l.seedhead.is_none());
        assert!(l.setoff_left.is_none());
        assert!(l.setoff_right.is_none());
        assert!(l.drift.is_none());
        assert!(l.crop_marks.is_none());
        assert!(l.reg_target.is_none());
    }

    #[test]
    fn try_it_keeps_grass_out_of_left_margin_beside_bud() {
        let spec = ProofSpec {
            win_w: 1440.0,
            col_x: 284.0,
            col_w: 872.0,
            plate_h: 192.0,
            sheet_bottom: 832.0,
            content_bottom: 510.0,
            keep_outs: vec![KeepOut::new(268.0, 310.0, 62.0, 96.0)],
            allow_left_rise: false,
            left_keep_out_pad: 64.0,
        };
        let l = solve(&spec);
        let g = l.grass.expect("grass peeks below content at 832h");
        let ink_top = g.y + grass_mask().top_clear_frac * GRASS_PT.1;
        assert!(ink_top >= spec.content_bottom + 15.5, "grass ink top {ink_top} rose above content_bottom {}", spec.content_bottom);
    }
}
