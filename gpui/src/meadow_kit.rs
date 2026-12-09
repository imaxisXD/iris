//! Shared risograph meadow rendering primitives extracted from `pages::about` so Setup's
//! "Meadow Plate" 6-act sky diorama and About's meadow share one ink vocabulary, blur pipeline,
//! camera drift, hill curves, lens leaves, beams, dust, and grain-over-blur finishing pass.
//!
//! `pages::about` keeps working bit-for-bit identically through these functions.

use tiny_skia::{FillRule, Paint, Path, PathBuilder, Pixmap, Rect, Transform};

use crate::riso::{self, Rgb8, ink};

pub const SKY: Rgb8 = (120, 162, 220);
pub const HAZE: Rgb8 = (178, 216, 186);
pub const PLATE_GREEN: Rgb8 = (48, 146, 88);
pub const PALE_GREEN: Rgb8 = (86, 172, 116);
pub const DEEP_GREEN: Rgb8 = (28, 104, 60);
pub const SCENE_INK: Rgb8 = (42, 26, 22);
pub const SUNFLOWER: Rgb8 = (255, 190, 40);
pub const PLATE_PINK: Rgb8 = (236, 110, 176);

/// Parallax: how far each layer slides as the view drifts (points per unit).
pub const DRIFT_PERIOD: f64 = 120.0;
pub const DRIFT_SKY: f32 = 0.5;
pub const DRIFT_HILL: f32 = 1.5;
pub const DRIFT_FAR: f32 = 2.5;
pub const DRIFT_NEAR: f32 = 6.0;

/// `Curve.noise`: a steady pseudo-random number in `-1..1` for a seed.
pub fn noise(seed: i64) -> f64 {
    crate::rig::curve::noise(seed)
}

/// The wind at `x`: a calm lean, a gust rolling across, a small quick quiver. Degrees.
pub fn wind(x: f32, t: f64) -> f64 {
    let travel = 12.0 * 70.0;
    let front = (t * 70.0) % travel - 200.0;
    let d = (x as f64 - front) / 160.0;
    3.0 + 5.0 * (-d * d).exp() + (t * 3.1 + x as f64 * 0.07).sin() * 0.7
}

/// How far the view has drifted at `t`, `-1..1` (parallax: each layer slides by its share).
pub fn cam(t: f64) -> f32 {
    (t * 2.0 * std::f64::consts::PI / DRIFT_PERIOD).sin() as f32
}

/// Two inks mixed, a far thing printed a step toward the haze.
pub fn mix(a: Rgb8, b: Rgb8, k: f64) -> (f32, f32, f32) {
    let c = |x: u8, y: u8| ((x as f64 * (1.0 - k) + y as f64 * k) / 255.0) as f32;
    (c(a.0, b.0), c(a.1, b.1), c(a.2, b.2))
}

/// Mix two `Rgb8` inks into `Rgb8` (`k = 0` -> `a`, `k = 1` -> `b`).
pub fn mix_rgb(a: Rgb8, b: Rgb8, k: f64) -> Rgb8 {
    let m = |x: u8, y: u8| (x as f64 * (1.0 - k) + y as f64 * k).round().clamp(0.0, 255.0) as u8;
    (m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

/// The far hill's ink: the paler green a step toward the haze.
pub fn hill_ink() -> Rgb8 {
    let m = |x: u8, y: u8| (x as f64 * 0.7 + y as f64 * 0.3) as u8;
    (m(PALE_GREEN.0, HAZE.0), m(PALE_GREEN.1, HAZE.1), m(PALE_GREEN.2, HAZE.2))
}

pub fn paint(c: Rgb8, a: f32) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(tiny_skia::Color::from_rgba(c.0 as f32 / 255.0, c.1 as f32 / 255.0, c.2 as f32 / 255.0, a.clamp(0.0, 1.0)).unwrap());
    p.anti_alias = true;
    p
}

pub fn paint_f(c: (f32, f32, f32), a: f32) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(tiny_skia::Color::from_rgba(c.0, c.1, c.2, a.clamp(0.0, 1.0)).unwrap());
    p.anti_alias = true;
    p
}

pub fn oval(x: f32, y: f32, w: f32, h: f32) -> Path {
    PathBuilder::from_oval(Rect::from_xywh(x, y, w, h).unwrap()).unwrap()
}

/// The height of an edge at `x`, eased between its points.
pub fn edge_at(pts: &[(f32, f32)], x: f32) -> f32 {
    match pts.iter().position(|p| p.0 >= x) {
        Some(j) if j > 0 => {
            let (a, b) = (pts[j - 1], pts[j]);
            let k = (x - a.0) / (b.0 - a.0).max(1.0);
            let s = k * k * (3.0 - 2.0 * k);
            a.1 + (b.1 - a.1) * s
        }
        _ => pts[0].1,
    }
}

/// `EdgeShape`: a smooth edge through the points, closed down to `(w, h)` or left open.
pub fn edge_shape_in(pts: &[(f32, f32)], w: f32, h: f32, closed: bool) -> Path {
    let mut b = PathBuilder::new();
    b.move_to(pts[0].0, pts[0].1);
    for j in 1..pts.len() {
        let (a, c) = (pts[j - 1], pts[j]);
        let mx = (a.0 + c.0) / 2.0;
        b.cubic_to(mx, a.1, mx, c.1, c.0, c.1);
    }
    if closed {
        b.line_to(w.max(pts[pts.len() - 1].0), h);
        b.line_to(0.0f32.min(pts[0].0), h);
        b.close();
    }
    b.finish().unwrap()
}

/// Straight-alpha RGBA as a premultiplied pixmap.
pub fn pixmap_from(rgba: &[u8], w: u32, h: u32) -> Pixmap {
    let mut pm = Pixmap::new(w, h).unwrap();
    for (d, s) in pm.data_mut().chunks_exact_mut(4).zip(rgba.chunks_exact(4)) {
        let a = s[3] as u32;
        for k in 0..3 {
            d[k] = ((s[k] as u32 * a + 127) / 255) as u8;
        }
        d[3] = s[3];
    }
    pm
}

/// A premultiplied pixmap as straight-alpha RGBA.
pub fn straight(pm: &Pixmap) -> Vec<u8> {
    let mut out = pm.data().to_vec();
    for px in out.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a > 0 && a < 255 {
            for k in 0..3 {
                px[k] = ((px[k] as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    out
}

/// SwiftUI's `.blur(radius:)`: a Gaussian with that sigma (in pixels), as three box blurs.
pub fn blur(pm: &mut Pixmap, sigma: f32) {
    let (w, h) = (pm.width() as usize, pm.height() as usize);
    let n = 3.0f32;
    let ideal = (12.0 * sigma * sigma / n + 1.0).sqrt();
    let mut wl = ideal.floor() as i32;
    if wl % 2 == 0 {
        wl -= 1;
    }
    let wu = wl + 2;
    let m = ((12.0 * sigma * sigma - n * (wl * wl) as f32 - 4.0 * n * wl as f32 - 3.0 * n) / (-4.0 * wl as f32 - 4.0)).round() as i32;
    let sizes = [
        if 0 < m { wl } else { wu },
        if 1 < m { wl } else { wu },
        if 2 < m { wl } else { wu },
    ];
    let mut buf: Vec<f32> = pm.data().iter().map(|&v| v as f32).collect();
    let mut tmp = vec![0.0f32; buf.len()];
    for size in sizes {
        let r = ((size - 1) / 2).max(0) as i64;
        if r == 0 {
            continue;
        }
        let norm = 1.0 / (2 * r + 1) as f32;
        box_pass(&buf, &mut tmp, w, h, 1, w, r, norm);
        box_pass(&tmp, &mut buf, h, w, w, 1, r, norm);
    }
    for (d, v) in pm.data_mut().iter_mut().zip(&buf) {
        *d = v.round().clamp(0.0, 255.0) as u8;
    }
    for px in pm.data_mut().chunks_exact_mut(4) {
        for k in 0..3 {
            px[k] = px[k].min(px[3]);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn box_pass(src: &[f32], dst: &mut [f32], len: usize, lines: usize, step: usize, line_step: usize, r: i64, norm: f32) {
    let len_i = len as i64;
    for l in 0..lines {
        let base = l * line_step;
        let mut acc = [0.0f32; 4];
        for i in -r..=r {
            if i >= 0 && i < len_i {
                let o = (base + i as usize * step) * 4;
                acc[0] += src[o];
                acc[1] += src[o + 1];
                acc[2] += src[o + 2];
                acc[3] += src[o + 3];
            }
        }
        for i in 0..len_i {
            let o = (base + i as usize * step) * 4;
            dst[o] = acc[0] * norm;
            dst[o + 1] = acc[1] * norm;
            dst[o + 2] = acc[2] * norm;
            dst[o + 3] = acc[3] * norm;
            let add_i = i + r + 1;
            if add_i >= 0 && add_i < len_i {
                let ao = (base + add_i as usize * step) * 4;
                acc[0] += src[ao];
                acc[1] += src[ao + 1];
                acc[2] += src[ao + 2];
                acc[3] += src[ao + 3];
            }
            let sub_i = i - r;
            if sub_i >= 0 && sub_i < len_i {
                let so = (base + sub_i as usize * step) * 4;
                acc[0] -= src[so];
                acc[1] -= src[so + 1];
                acc[2] -= src[so + 2];
                acc[3] -= src[so + 3];
            }
        }
    }
}

/// `src` (premultiplied) smoothed up `k` times, its top left at device pixel `ox, oy`, laid
/// over `dst`.
pub fn lay_on(dst: &mut Pixmap, src: &Pixmap, ox: i32, oy: i32, k: u32) {
    let (sw, sh) = (src.width() as i32, src.height() as i32);
    let (dw, dh) = (dst.width() as i32, dst.height() as i32);
    let k = k as i32;
    let sd = src.data();
    let dd = dst.data_mut();
    let at = |d: i32, len: i32| -> (i32, i32, u32) {
        let u = ((2 * d + 1) * 128 / k) - 128;
        let i = u.div_euclid(256);
        let f = u.rem_euclid(256) as u32;
        (i.clamp(0, len - 1), (i + 1).clamp(0, len - 1), f)
    };
    for y in oy.max(0)..(oy + sh * k).min(dh) {
        let (y0, y1, fy) = at(y - oy, sh);
        for x in ox.max(0)..(ox + sw * k).min(dw) {
            let (x0, x1, fx) = at(x - ox, sw);
            let p = |xx: i32, yy: i32| ((yy * sw + xx) * 4) as usize;
            let (a, b, c, d) = (p(x0, y0), p(x1, y0), p(x0, y1), p(x1, y1));
            if sd[a + 3] == 0 && sd[b + 3] == 0 && sd[c + 3] == 0 && sd[d + 3] == 0 {
                continue;
            }
            let mut px = [0u32; 4];
            for (ch, v) in px.iter_mut().enumerate() {
                let top = sd[a + ch] as u32 * (256 - fx) + sd[b + ch] as u32 * fx;
                let bottom = sd[c + ch] as u32 * (256 - fx) + sd[d + ch] as u32 * fx;
                *v = (top * (256 - fy) + bottom * fy + 32768) >> 16;
            }
            let o = ((y * dw + x) * 4) as usize;
            let keep = 255 - px[3].min(255);
            for ch in 0..4 {
                dd[o + ch] = (px[ch] + (dd[o + ch] as u32 * keep + 127) / 255).min(255) as u8;
            }
        }
    }
}

/// A layer blurred by `sigma` points: drawn at `q` pixels a point over `region` (points), blurred
/// there, and bilinearly upscaled back onto `onto` (at scale `s`).
pub fn soft(onto: &mut Pixmap, s: f32, q: f32, sigma: f32, region: Rect, draw: impl FnOnce(&mut Pixmap, Transform)) {
    let k = (s / q).round().max(1.0) as u32;
    let q = s / k as f32;
    let (ox, oy) = ((region.x() * s).round() as i32, (region.y() * s).round() as i32);
    let (w, h) = ((region.width() * q).ceil() as u32, (region.height() * q).ceil() as u32);
    let Some(mut l) = Pixmap::new(w.max(1), h.max(1)) else { return };
    draw(&mut l, Transform::from_scale(q, q).pre_translate(-(ox as f32) / s, -(oy as f32) / s));
    blur(&mut l, sigma * q);
    lay_on(onto, &l, ox, oy, k);
}

/// `src` laid over `dst` with its top left at device pixel (`x`, `y`): premultiplied source-over.
pub fn over_at(dst: &mut Pixmap, src: &Pixmap, x: i32, y: i32) {
    let (dw, dh) = (dst.width() as i32, dst.height() as i32);
    let (sw, sh) = (src.width() as i32, src.height() as i32);
    let (x0, x1) = (x.max(0), (x + sw).min(dw));
    let (y0, y1) = (y.max(0), (y + sh).min(dh));
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let s = src.data();
    let d = dst.data_mut();
    for row in y0..y1 {
        let so = (((row - y) * sw + (x0 - x)) * 4) as usize;
        let doff = ((row * dw + x0) * 4) as usize;
        let n = ((x1 - x0) * 4) as usize;
        for (o, p) in d[doff..doff + n].chunks_exact_mut(4).zip(s[so..so + n].chunks_exact(4)) {
            match p[3] {
                0 => {}
                255 => o.copy_from_slice(p),
                a => {
                    let k = 255 - a as u32;
                    for c in 0..4 {
                        o[c] = (p[c] as u32 + (o[c] as u32 * k + 127) / 255).min(255) as u8;
                    }
                }
            }
        }
    }
}

/// SwiftUI's `hueRotation`, `saturation` and `brightness`, on straight RGBA.
pub fn recolour(rgba: &mut [u8], hue_deg: f32, saturation: f32, brightness: f32) {
    let (c, s) = (hue_deg.to_radians().cos(), hue_deg.to_radians().sin());
    let hm = [
        [0.213 + c * 0.787 - s * 0.213, 0.715 - c * 0.715 - s * 0.715, 0.072 - c * 0.072 + s * 0.928],
        [0.213 - c * 0.213 + s * 0.143, 0.715 + c * 0.285 + s * 0.140, 0.072 - c * 0.072 - s * 0.283],
        [0.213 - c * 0.213 - s * 0.787, 0.715 - c * 0.715 + s * 0.715, 0.072 + c * 0.928 + s * 0.072],
    ];
    let z = saturation;
    let sm = [
        [0.213 + 0.787 * z, 0.715 - 0.715 * z, 0.072 - 0.072 * z],
        [0.213 - 0.213 * z, 0.715 + 0.285 * z, 0.072 - 0.072 * z],
        [0.213 - 0.213 * z, 0.715 - 0.715 * z, 0.072 + 0.928 * z],
    ];
    // Pre-multiply `sm * hm` once so the pixel loop stays in registers with zero allocations.
    let mut m = [[0.0f32; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            m[i][j] = sm[i][0] * hm[0][j] + sm[i][1] * hm[1][j] + sm[i][2] * hm[2][j];
        }
    }
    let inv255 = 1.0f32 / 255.0;
    for px in rgba.chunks_exact_mut(4) {
        if px[3] == 0 {
            continue;
        }
        let (v0, v1, v2) = (px[0] as f32 * inv255, px[1] as f32 * inv255, px[2] as f32 * inv255);
        for i in 0..3 {
            let b = m[i][0] * v0 + m[i][1] * v1 + m[i][2] * v2 + brightness;
            px[i] = (b.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
}

/// One foreground near-lens botanical leaf specification: `(root, length, width, lean_rad, ink)`.
#[derive(Clone, Copy, Debug)]
pub struct LensLeaf {
    pub root: (f32, f32),
    pub length: f32,
    pub width: f32,
    pub lean: f64,
    pub color: Rgb8,
}

/// Draws botanical foreground lens leaves onto `l` (used by About's meadow and Setup's P4 lens).
pub fn draw_leaves_list(l: &mut Pixmap, tf: Transform, leaves: &[LensLeaf], t: f64, animated: bool) {
    for (i, lf) in leaves.iter().enumerate() {
        let w = if animated {
            (wind(lf.root.0, t - 0.6) - 3.0).to_radians() * 0.35 + (t * 0.5 + i as f64).sin() * 0.03
        } else {
            0.0
        };
        let a = lf.lean + w;
        let tip = (lf.root.0 + a.sin() as f32 * lf.length, lf.root.1 - a.cos() as f32 * lf.length);
        let mid = ((lf.root.0 + tip.0) / 2.0, (lf.root.1 + tip.1) / 2.0);
        let (nx, ny) = (a.cos() as f32 * lf.width, a.sin() as f32 * lf.width);
        let mut b = PathBuilder::new();
        b.move_to(lf.root.0, lf.root.1);
        b.quad_to(mid.0 - nx, mid.1 - ny, tip.0, tip.1);
        b.quad_to(mid.0 + nx, mid.1 + ny, lf.root.0, lf.root.1);
        b.close();
        if let Some(p) = b.finish() {
            l.fill_path(&p, &paint(lf.color, 1.0), FillRule::Winding, tf, None);
        }
    }
}

/// One cream sunbeam wedge specification: `(angle_rad, half_spread_rad, alpha)`.
pub fn draw_beam_wedges(pm: &mut Pixmap, base: Transform, origin: (f32, f32), reach: f64, wedges: &[(f64, f64, f32)]) {
    for &(angle, spread, alpha) in wedges {
        let mut b = PathBuilder::new();
        b.move_to(origin.0, origin.1);
        b.line_to(
            origin.0 + ((angle - spread).cos() * reach) as f32,
            origin.1 + ((angle - spread).sin() * reach) as f32,
        );
        b.line_to(
            origin.0 + ((angle + spread).cos() * reach) as f32,
            origin.1 + ((angle + spread).sin() * reach) as f32,
        );
        b.close();
        if let Some(p) = b.finish() {
            pm.fill_path(&p, &paint_f((1.0, 0.95, 0.80), alpha), FillRule::Winding, base, None);
        }
    }
}

/// Finishes a soft blurred plane (`pm`, premultiplied at 1× device resolution) into straight-alpha
/// RGBA with riso paper grain dotted strictly where the plane has alpha (About's `finish()` rule:
/// soft ink with 1× paper grain over it, never a bare gradient, and never staining transparent sky).
pub fn grain_over_soft_rgba(pm: &Pixmap, _w_pt: f32, _h_pt: f32, scale: f32, grain_strength: f32) -> Vec<u8> {
    let lut = riso::grain_noise_lut();
    let dot = riso::multiply((26, 20, 16), ink::PAPER);
    let dot = [dot.0 as u32, dot.1 as u32, dot.2 as u32];
    let (pw, ph) = (pm.width() as usize, pm.height() as usize);
    let per_px = 2.0 / scale;
    let src = pm.data();
    let mut out = vec![0u8; src.len()];
    for y in 0..ph {
        let ty = ((y as f32 * per_px) as usize) & 127;
        let lut_row = ty * 128;
        let px_row = y * pw * 4;
        for x in 0..pw {
            let off = px_row + x * 4;
            let pa = src[off + 3] as u32;
            if pa == 0 {
                continue;
            }
            let tx = ((x as f32 * per_px) as usize) & 127;
            let ga = (lut[lut_row + tx] as f32 * grain_strength).round() as u32;
            // Modulate grain strength by local soft coverage so transparent areas stay 100% clean.
            let g = ((ga * pa + 127) / 255).min(255);
            let k = 255 - g;
            let a = (g + (pa * k + 127) / 255).min(255);
            if a == 0 {
                continue;
            }
            let c = |i: usize| dot[i] * g / 255 + (src[off + i] as u32 * k + 127) / 255;
            let un = |v: u32| ((v * 255 + a / 2) / a).min(255) as u8;
            out[off..off + 4].copy_from_slice(&[un(c(0)), un(c(1)), un(c(2)), pa as u8]);
        }
    }
    out
}
