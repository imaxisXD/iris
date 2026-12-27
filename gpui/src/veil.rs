//! The sheet laid over a page while one thing on it wants all the attention: the page still shows through,
//! printed over like everything else, and only what's above the sheet can be used.
//!
//! It costs next to nothing. One small tile is printed once per screen scale and repeated by the graphics
//! card, never a blur, which would read the whole page back for every frame. Nothing is drawn again while
//! it lies there: only its strength changes, for the moment it takes to come and go.

use gpui::{AnyElement, Bounds, ContentMask, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, canvas, div, point, px, size};

use crate::interact::{Act, Curve, Live};
use crate::parts::*;
use crate::riso::{self, Img, Plate, Rgb8, Rng};

/// The tile's side: a whole number of the screen's three-point steps, so no seam shows.
const TILE: usize = 255;
/// Tracing paper: a shade darker than the page, so what lies above it is the brightest thing there, and
/// thick enough that the page's words are seen and not read.
const PAPER: Rgb8 = riso::hue::I4;
const STRENGTH: f32 = 0.82;

/// One tile of the sheet, a point to a dot: the screen's faint grid, and light flecks as in the paper.
/// Never a hole: what's under one would show as a dot of dirt on a letter.
fn tile(scale: f32) -> Img {
    let plate = Plate { w: TILE as f32, h: TILE as f32, scale };
    riso::cached("veil".into(), &plate, || {
        let mut rng = Rng::new(616);
        let mut dots: Vec<[u8; 4]> = Vec::with_capacity(TILE * TILE);
        let mut fleck = false;
        for y in 0..TILE {
            for x in 0..TILE {
                fleck = rng.next() < if fleck { 0.35 } else { 0.003 };
                let grid = (if y % 3 == 0 { 0.10 } else { 0.0 }) + (if x % 3 == 0 { 0.07 } else { 0.0 });
                let (c, a) = if fleck { (riso::ink::PAPER, STRENGTH) } else { (PAPER, STRENGTH * (1.0 - grid)) };
                dots.push([c.0, c.1, c.2, (255.0 * a) as u8]);
            }
        }
        let at = |p: u32| ((p as f32 / scale) as usize).min(TILE - 1);
        let (pw, ph) = plate.px();
        (0..ph).flat_map(|y| (0..pw).map(move |x| (x, y))).flat_map(|(x, y)| dots[at(y) * TILE + at(x)]).collect()
    })
}

/// The sheet, `w`×`h`, while `on` and for a moment after. A click on it does `away`.
pub fn over(l: &Live, id: &'static str, on: bool, w: f32, h: f32, scale: f32, away: Act) -> Option<AnyElement> {
    let k = l.track(id, if on { 1.0 } else { 0.0 }, Curve::Ease(0.18));
    if k <= 0.001 {
        return None;
    }
    let sheet = canvas(|_, _, _| (), move |all, _, window, _| {
        let img = tile(scale);
        let step = TILE as f32 * zoom();
        let (w, h) = (f32::from(all.size.width), f32::from(all.size.height));
        window.with_content_mask(Some(ContentMask { bounds: all }), |window| {
            for i in 0..(w / step).ceil() as usize {
                for j in 0..(h / step).ceil() as usize {
                    let b = Bounds { origin: all.origin + point(px(i as f32 * step), px(j as f32 * step)), size: size(px(step), px(step)) };
                    let _ = window.paint_image(b, b, Default::default(), img.clone(), 0, false);
                }
            }
        });
    }).size_full();
    let mut el = div().w(z(w)).h(z(h)).opacity(k).child(sheet).id(id);
    if on {
        el = el.occlude().on_click(move |_, window, cx| away(window, cx));
    }
    Some(el.into_any_element())
}
