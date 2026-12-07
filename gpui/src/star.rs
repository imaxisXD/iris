//! `Star`: Iris's single canonical brand star (`✻`), one shape at every size and surface.
//!
//! Six teardrop spokes meeting at a solid hub, upright (12 o'clock / 6 o'clock), traced from
//! the Zapf Dingbats `✻` silhouette Iris grew up with and patched so the center never opens
//! into a pinhole at large sizes. Every place Iris sets `✻` goes through this module —
//! setup headlines (and their pink 2-drum registration echoes), sky-band status tickers
//! (`slip.rs`, `pages/model.rs`), setup's sky marquee (`setup_sky.rs`), the Settings divider
//! (`settings.rs`), and the update letter's pink wax-sticker seal (`page.rs`).
//!
//! DESIGN.md, Components, "The brand star". Guarded by `tests::single_star_source_of_truth`.

use gpui::{Div, ParentElement};
use tiny_skia::{FillRule, Mask, Path, PathBuilder, Transform};

use crate::parts::{at, printed, sized};
use crate::raster::Sheet;
use crate::riso::{self, Plate, Rgb8};

/// Gap between repeated words in scrolling sky-band tickers (`gap = font_size * TICKER_GAP_RATIO`),
/// shared by `parts::ticker_layout`, `slip.rs`, `pages/model.rs`, and `setup_sky.rs`.
pub const TICKER_GAP_RATIO: f32 = 0.55;

/// Outer radius of the canonical star between Londrina ghost-ticker repeats.
pub fn ticker_radius(font_size: f32) -> f32 {
    font_size * 0.42 * 0.42
}

/// Outer radius of the canonical star on the update letter's folded pink seal sticker
/// (`22×17pt` wide in Settings › Updates, `13×10pt` compact in the menu bar slip).
pub fn seal_radius(wide: bool) -> f32 {
    if wide { 4.4 } else { 2.9 }
}

/// Optical layout metrics for the canonical star set inline or stair-indented beside Martian Mono
/// condensed display caps (`wght 400`, `wdth 75`, `line_height = 1.2 * font_size`).
#[derive(Clone, Copy, Debug)]
pub struct HeadlineMetrics {
    /// Outer radius of the star in points (`font_size * 12 / 38`).
    pub radius: f32,
    /// Visual diameter / horizontal layout advance (`2 * radius`).
    pub width: f32,
    /// Square raster box with 1 pt margin on every side so outer bulbs never clip.
    pub side: f32,
    /// Proportional horizontal space between the star and neighboring display words.
    pub gap: f32,
    /// Horizontal offset inside the `width`-wide slot so the 1 pt pad overhangs symmetrically.
    pub x_offset: f32,
    /// Vertical offset inside a `1.2 * font_size` line box so the star's center lands squarely on
    /// Martian Mono's optical cap-height midpoint (`0.60 * font_size`: ascent `1.0`, cap `0.80`).
    pub top: f32,
}

/// Optical metrics for a display headline star at `font_size`.
pub fn headline_metrics(font_size: f32) -> HeadlineMetrics {
    let radius = font_size * (12.0 / 38.0);
    let width = radius * 2.0;
    let side = (width + 2.0).ceil();
    let gap = (font_size * 0.26).round().max(6.0);
    let x_offset = (width - side) / 2.0;
    let top = font_size * 0.60 - side / 2.0;
    HeadlineMetrics { radius, width, side, gap, x_offset, top }
}

/// Builds the closed paths for the canonical 6-teardrop star centered at `(cx, cy)` with outer
/// radius `r`: one solid hub circle plus six individual neck-and-bulb pairs (filled separately
/// so opposite winding never cuts holes where necks meet bulbs).
fn parts(cx: f32, cy: f32, r: f32) -> Vec<Path> {
    if !r.is_finite() || r <= 0.0 {
        return Vec::new();
    }
    let k = r / 12.0;
    let (reach, bulb) = (9.2 * k, 2.8 * k);
    let mut out = Vec::with_capacity(13);

    // Solid hub: radius `1.05 * k` sits strictly inside the `1.30 * k` valley where adjacent
    // `0.65 * k` spoke necks meet at 60°, eliminating the center pinhole without thickening waists.
    if let Some(hub) = PathBuilder::from_circle(cx, cy, 1.05 * k) {
        out.push(hub);
    }

    for i in 0..6 {
        let a = i as f32 * std::f32::consts::PI / 3.0 - std::f32::consts::FRAC_PI_2;
        let (dx, dy) = (a.cos(), a.sin());
        let (nx, ny) = (-dy, dx);
        let pt = |d: f32, n: f32| (cx + dx * d + nx * n, cy + dy * d + ny * n);

        let mut b = PathBuilder::new();
        let (a0, a1) = (pt(0.0, 0.65 * k), pt(0.0, -0.65 * k));
        let (b0, b1) = (pt(reach - 0.6 * k, bulb * 0.98), pt(reach - 0.6 * k, -bulb * 0.98));
        let (c0, c1) = (pt(reach * 0.6, 1.5 * k), pt(reach * 0.6, -1.5 * k));
        b.move_to(a0.0, a0.1);
        b.quad_to(c0.0, c0.1, b0.0, b0.1);
        b.line_to(b1.0, b1.1);
        b.quad_to(c1.0, c1.1, a1.0, a1.1);
        b.close();

        if let Some(neck) = b.finish() {
            out.push(neck);
        }
        let c = pt(reach, 0.0);
        if let Some(tip) = PathBuilder::from_circle(c.0, c.1, bulb) {
            out.push(tip);
        }
    }
    out
}

/// Stamps the canonical brand star into a coverage `Mask` at `(cx, cy)` with outer radius `r`.
/// Used by sky-band tickers (`slip.rs`, `pages/model.rs`), setup's sky marquee (`setup_sky.rs`),
/// Settings' vertical divider (`settings.rs`), and cached headline/specimen elements.
pub fn fill_mask(mask: &mut Mask, plate: &Plate, cx: f32, cy: f32, r: f32) {
    let tf = plate.transform();
    for p in parts(cx, cy, r) {
        mask.fill_path(&p, FillRule::Winding, true, tf);
    }
}

/// Stamps the canonical brand star onto a raster `Sheet` through transform `at` at `(cx, cy)`
/// with outer radius `r`. Used by the update letter's folded pink seal (`page.rs`).
pub fn fill_sheet(sh: &mut Sheet, at_: Transform, cx: f32, cy: f32, r: f32, rgb: Rgb8, alpha: f32) {
    for p in parts(cx, cy, r) {
        sh.fill_at(&p, at_, rgb, alpha);
    }
}

/// The canonical brand star rendered as a cached GPUI element for a display headline at
/// `font_size` in `color` (espresso for the main pass, pink for 2-drum registration snaps).
pub fn headline(font_size: f32, color: Rgb8, scale: f32) -> (Div, HeadlineMetrics) {
    let m = headline_metrics(font_size);
    let plate = Plate { w: m.side, h: m.side, scale };
    let key = format!(
        "brand-star-hl-{}-{:02x}{:02x}{:02x}",
        (font_size * 10.0).round() as i32,
        color.0,
        color.1,
        color.2
    );
    let img = riso::cached(key, &plate, || {
        let mut mask = plate.mask();
        fill_mask(&mut mask, &plate, m.side / 2.0, m.side / 2.0, m.radius);
        riso::flat(&plate, color, &mask, 1.0)
    });
    let el = sized(m.width, m.side).child(at(printed(m.side, m.side, &img), m.x_offset, 0.0));
    (el, m)
}

/// Specimen row for `components::sheet` (`--scene components`): shows the one canonical brand
/// star at all four real Iris contexts side by side (headline, ticker, edge text, letter seal).
#[cfg(feature = "tooling")]
pub fn specimen_row(scale: f32) -> Div {
    use gpui::{Styled, div};
    use crate::parts::z;
    use crate::riso::{hue, ink};
    let (hl_ink, _) = headline(38.0, hue::I12, scale);
    let (hl_pink, _) = headline(38.0, ink::PINK, scale);

    // Sky-band ticker swatch (32% paper over sky).
    let ticker = {
        let plate = Plate { w: 40.0, h: 40.0, scale };
        let img = riso::cached("brand-star-spec-ticker".into(), &plate, || {
            let clip = plate.fill(&crate::pen::hand_rect(21, 0.5, 0.0, true, 0.0, 0.0, 40.0, 40.0).skia().unwrap());
            let mut out = riso::print_with(&plate, (120, 162, 220), 13, 1.0, 1.0, &clip, 1.0, |c| c);
            let mut mask = plate.mask();
            fill_mask(&mut mask, &plate, 20.0, 20.0, ticker_radius(72.0));
            let paper = ink::PAPER;
            for (i, (c, g)) in out.chunks_exact_mut(4).zip(mask.data()).enumerate() {
                let a = *g as f32 / 255.0 * 0.32 * (clip.data()[i] as f32 / 255.0);
                c[0] = (c[0] as f32 * (1.0 - a) + paper.0 as f32 * a).round() as u8;
                c[1] = (c[1] as f32 * (1.0 - a) + paper.1 as f32 * a).round() as u8;
                c[2] = (c[2] as f32 * (1.0 - a) + paper.2 as f32 * a).round() as u8;
            }
            out
        });
        printed(40.0, 40.0, &img)
    };

    // Settings divider EdgeText star (10.8pt sky, riso-screened).
    let edge = {
        let plate = Plate { w: 16.0, h: 16.0, scale };
        let img = riso::cached("brand-star-spec-edge".into(), &plate, || {
            let mut mask = plate.mask();
            fill_mask(&mut mask, &plate, 8.0, 8.0, 5.4);
            riso::print(&plate, (120, 162, 220), 69, &mask, 1.0)
        });
        printed(16.0, 16.0, &img)
    };

    // Update letter folded pink seal (22×17pt wide sticker with paper star).
    let seal = {
        let plate = Plate { w: 28.0, h: 24.0, scale };
        let img = riso::cached("brand-star-spec-seal".into(), &plate, || {
            let mut sh = Sheet::new(plate, 0.0, 0.0, 0.0);
            let (sw, shh) = (22.0, 17.0);
            let turn = Transform::from_translate(3.0, 3.5).pre_concat(Transform::from_rotate_at(-4.0, sw / 2.0, shh / 2.0));
            let sp = Plate { w: sw, h: shh, scale };
            let mask = sp.fill(&crate::pen::hand_rect(65, 0.5, 0.0, true, 0.0, 0.0, sw, shh).skia().unwrap());
            let pink = riso::print(&sp, ink::PINK, 65, &mask, 1.0);
            let (pw, ph) = sp.px();
            sh.picture_at(&pink, pw, ph, sw, shh, turn, 1.0);
            fill_sheet(&mut sh, turn, sw / 2.0, shh / 2.0, seal_radius(true), ink::PAPER, 1.0);
            sh.rgba()
        });
        printed(28.0, 24.0, &img)
    };

    div()
        .flex()
        .flex_row()
        .gap(z(16.0))
        .items_center()
        .child(hl_ink)
        .child(hl_pink)
        .child(ticker)
        .child(edge)
        .child(seal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn sample_mask(mask: &Mask, x: u32, y: u32) -> u8 {
        mask.data()[(y * mask.width() + x) as usize]
    }

    #[test]
    fn center_hub_has_no_pinhole_and_keeps_symmetry_across_all_scales() {
        for scale in [1.0f32, 2.0] {
            for r in [2.9f32, 4.4, 5.4, 12.0, 14.8, 16.4, 24.0, 48.0] {
                let side = (r * 2.0 + 8.0).ceil();
                let plate = Plate { w: side, h: side, scale };
                let mut mask = plate.mask();
                // Place center on a pixel center so antialiasing at tiny 1× radii doesn't split the hub across 4 pixels.
                let c = (side / 2.0).floor() + 0.5 / scale;
                fill_mask(&mut mask, &plate, c, c, r);

                // Dead-center pixel must never be an open pinhole (`== 255` once hub >= 1 device pixel,
                // solidly covered even at the tiniest 2.9pt 1× seal).
                let px_cx = (c * scale).floor() as u32;
                let px_cy = (c * scale).floor() as u32;
                let center_cov = sample_mask(&mask, px_cx, px_cy);
                let min_cov = if r * scale >= 6.0 { 255 } else { 180 };
                assert!(
                    center_cov >= min_cov,
                    "center pinhole detected at r={r} scale={scale} (cov={center_cov}, want>={min_cov})"
                );

                // All 6 teardrop bulbs at `reach` must be solidly filled.
                let k = r / 12.0;
                let reach = 9.2 * k;
                for i in 0..6 {
                    let a = i as f32 * std::f32::consts::PI / 3.0 - std::f32::consts::FRAC_PI_2;
                    let bx = ((c + a.cos() * reach) * scale).floor() as u32;
                    let by = ((c + a.sin() * reach) * scale).floor() as u32;
                    assert!(
                        sample_mask(&mask, bx, by) >= 180,
                        "bulb {i} missing at r={r} scale={scale}"
                    );
                }

                // Every non-zero pixel must stay within `r + 1.5pt` of center (no clipping/spilling).
                let (pw, ph) = plate.px();
                for py in 0..ph {
                    for px in 0..pw {
                        if sample_mask(&mask, px, py) > 0 {
                            let dx = (px as f32 + 0.5) / scale - c;
                            let dy = (py as f32 + 0.5) / scale - c;
                            assert!(
                                dx.hypot(dy) <= r + 1.5,
                                "star spilled outside r={r} at ({dx},{dy})"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn headline_metrics_center_on_cap_height_and_scale_gaps() {
        let sizes = [18.0f32, 23.0, 24.0, 26.0, 28.0, 30.0, 36.0, 38.0, 40.0, 52.0];
        let mut prev_gap = 0.0f32;
        for sz in sizes {
            let m = headline_metrics(sz);
            assert!(m.side >= m.width + 2.0, "need >=1pt margin each side at sz={sz}");
            assert!(m.gap >= 6.0 && m.gap >= prev_gap, "gap must scale monotonically at sz={sz}");
            let center_y = m.top + m.side / 2.0;
            assert!(
                (center_y - sz * 0.60).abs() < 0.01,
                "star center {center_y} must align to Martian cap center {} at sz={sz}",
                sz * 0.60
            );
            prev_gap = m.gap;
        }
    }

    /// Strips `//` line comments and `/* ... */` block comments from Rust source so guardrail checks
    /// only inspect executable code (preserving line numbers).
    fn strip_comments(src: &str) -> String {
        let mut out = String::with_capacity(src.len());
        let bytes = src.as_bytes();
        let mut i = 0;
        let mut block_depth = 0usize;
        let mut in_line = false;
        while i < bytes.len() {
            if in_line {
                if bytes[i] == b'\n' {
                    in_line = false;
                    out.push('\n');
                }
                i += 1;
            } else if block_depth > 0 {
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    block_depth += 1;
                    i += 2;
                } else if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    block_depth -= 1;
                    i += 2;
                } else {
                    if bytes[i] == b'\n' {
                        out.push('\n');
                    }
                    i += 1;
                }
            } else if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
                in_line = true;
                i += 2;
            } else if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                block_depth = 1;
                i += 2;
            } else {
                let ch = src[i..].chars().next().unwrap();
                out.push(ch);
                i += ch.len_utf8();
            }
        }
        out
    }

    /// Design-system guardrail (like `DesignRuleTests.swift` for `HandArrow` / `BrushSlab`):
    /// every brand star (`✻`) in Iris must come from `crate::star`, never from a private
    /// `fn star`, a duplicate spoke loop, crossing sticks, or an unhandled `'✻'` character.
    #[test]
    fn single_star_source_of_truth() {
        let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        fn collect(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    collect(&path, out);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    out.push(path);
                }
            }
        }
        collect(&src_dir, &mut files);
        assert!(!files.is_empty());

        for path in &files {
            let rel = path.strip_prefix(&src_dir).unwrap().to_string_lossy().replace('\\', "/");
            if rel == "star.rs" {
                continue;
            }
            let raw = std::fs::read_to_string(path).unwrap();
            let stripped = strip_comments(&raw);
            for (idx, code) in stripped.lines().enumerate() {
                assert!(
                    !code.contains("fn star(") && !code.contains("fn star_into("),
                    "{rel}:{} defines a private star function — use crate::star instead",
                    idx + 1
                );
                assert!(
                    !code.contains("letters::star_into"),
                    "{rel}:{} calls deprecated letters::star_into — use crate::star instead",
                    idx + 1
                );
                if rel != "settings.rs" {
                    assert!(
                        !code.contains('✻'),
                        "{rel}:{} embeds raw '✻' in code — render via crate::star instead",
                        idx + 1
                    );
                }
            }
        }

        // Verify every brand-star surface delegates to `crate::star::` (directly or via the
        // shared `slip::status_band_view_with` ticker).
        for (rel, expected) in [
            ("slip.rs", "star::fill_mask"),
            ("pages/model.rs", "slip::status_band_view_with"),
            ("setup_sky.rs", "star::fill_mask"),
            ("settings.rs", "star::fill_mask"),
            ("setup.rs", "star::headline"),
            ("page.rs", "star::fill_sheet"),
        ] {
            let text = std::fs::read_to_string(src_dir.join(rel)).unwrap();
            assert!(
                text.contains(expected),
                "{rel} must delegate its brand star to `{expected}`"
            );
        }
    }
}
