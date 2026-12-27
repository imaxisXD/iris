//! The icons that move: Settings' rail plays each one's move once when it's pointed at
//! (`lively`). Each is one drawing with a pose, `REST` the still icon, so the icon that moves and
//! the one that doesn't can't drift apart. A move begins and ends at rest, and only its shapes
//! move: every moment is printed afresh through the same screen, with each dot's own noise
//! (`riso::MovingPrint`), so the pen keeps its weight and what stands still doesn't stir.
//!
//! Times are in seconds, distances in the icons' 80-point canvas, turns in degrees.

use std::cell::RefCell;
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::rc::Rc;

use gpui::{AnyElement, IntoElement, ParentElement};
use tiny_skia::{Path, PathBuilder, Transform};

use crate::icons::{DOTS, Draw, Drawing, Icon, OFF_REGISTER, bubble, circle, ellipse, line, nib, poly, rounded, sprout_leaf};
use crate::interact::Live;
use crate::parts::{at, printed, sized, timing_curve};
use crate::riso::{self, MovingPrint};

/// An icon that moves, as it is at one moment.
pub trait Pose: Drawing + Sized + 'static {
    /// The still icon.
    const REST: Self;
    /// How long its move takes.
    const LENGTH: f32;
    /// `t` seconds into it.
    fn at(t: f32) -> Self;
}

/// An icon's move, whichever icon's it is.
pub struct Move {
    pub length: f32,
    pub at: fn(f32) -> Box<dyn Drawing>,
}

impl Move {
    fn of<P: Pose>() -> Move {
        Move { length: P::LENGTH, at: |t| Box::new(P::at(t)) }
    }
}

impl Icon {
    /// The icon's move, if it has one.
    pub fn moves(self) -> Option<Move> {
        match self {
            Icon::General => Some(Move::of::<Sliders>()),
            Icon::Shortcuts => Some(Move::of::<Key>()),
            Icon::Tones => Some(Move::of::<Bubble>()),
            Icon::Words => Some(Move::of::<Book>()),
            Icon::Apps => Some(Move::of::<Tiles>()),
            Icon::Model => Some(Move::of::<Chip>()),
            Icon::Privacy => Some(Move::of::<Padlock>()),
            Icon::Updates => Some(Move::of::<Sprout>()),
            Icon::About => Some(Move::of::<Nib>()),
            Icon::Bug => Some(Move::of::<Ladybird>()),
            Icon::Tray | Icon::Wand | Icon::Clock | Icon::Hand | Icon::PaperPlane => None,
        }
    }
}

// MARK: - On screen

/// Dots of room round a print for what swings out of its box: a quarter of it each side.
const ROOM: u32 = 11;

/// `icon`, `points` square, playing its move once while `on` (it's pointed at). `id` names it in its
/// window. Parts that swing out are drawn past the box, over what's beside it.
pub fn lively(l: &Live, id: &str, icon: Icon, on: bool, points: f32) -> AnyElement {
    let moment = icon.moves().and_then(|m| l.play(id, on, m.length).map(|t| (m.at)(t)));
    match moment {
        Some(drawing) => {
            let (picture, room) = picture(icon, &*drawing, points, l.scale);
            sized(points, points).child(at(picture, -room, -room)).into_any_element()
        }
        None => printed(points, points, &icon.image_at(points, l.scale)),
    }
}

/// `drawing`, a moment of `icon`, and how much room it has round its `points` square box.
fn picture(icon: Icon, drawing: &dyn Drawing, points: f32, scale: f32) -> (AnyElement, f32) {
    let n = ((points * scale).round() as u32).max(1);
    let (room, rgba) = riso::on_screen(&print(icon, drawing), DOTS, ROOM, n, scale);
    let side = n + 2 * room;
    // For this frame only: gone from the atlas once the next has replaced it.
    let img = riso::frame_image(side, side, rgba);
    let side = side as f32 / scale;
    (printed(side, side, &img), room as f32 / scale)
}

/// `drawing`, a moment of `icon`, printed with the still icon's own noise.
fn print(icon: Icon, drawing: &dyn Drawing) -> Vec<u8> {
    thread_local! { static PRINTS: RefCell<HashMap<Icon, Rc<MovingPrint>>> = RefCell::default(); }
    let press = PRINTS.with(|p| {
        p.borrow_mut()
            .entry(icon)
            .or_insert_with(|| Rc::new(icon.drawing().plates(OFF_REGISTER, |still| MovingPrint::new(DOTS, ROOM, icon.seed(), still))))
            .clone()
    });
    drawing.plates(OFF_REGISTER, |now| press.print(now))
}

// MARK: - Keys

/// How a value gets from one key to the next (`timing_curve`'s points).
type Ease = [f32; 4];
/// Off at once, and settling: most things that leap.
const OUT: Ease = [0.23, 1.0, 0.32, 1.0];
/// Falling, or gathering speed to go.
const IN: Ease = [0.5, 0.0, 0.9, 0.6];
/// Across a distance, from rest to rest.
const IN_OUT: Ease = [0.77, 0.0, 0.175, 1.0];
/// Back to rest, and anything small.
const SOFT: Ease = [0.45, 0.0, 0.55, 1.0];
/// Pushed home, and a touch past it.
const LAND: Ease = [0.4, 0.0, 0.2, 1.3];

/// A value that starts at `from` and is at each key by its time: `(by, value, how it gets there)`.
/// Two keys alike hold it still between them.
fn keyed(t: f32, from: f32, keys: &[(f32, f32, Ease)]) -> f32 {
    let (mut began, mut v) = (0.0, from);
    for &(by, to, ease) in keys {
        if t < by {
            return lerp(v, to, timing_curve((t - began) / (by - began), ease));
        }
        (began, v) = (by, to);
    }
    v
}

fn lerp(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}

/// `path` moved as a whole. The path and not the print: its pen and its screen stay as they are.
fn moved(path: Path, by: Transform) -> Path {
    path.transform(by).unwrap()
}

/// `by` done about (`x`, `y`) instead of the corner.
fn about(x: f32, y: f32, by: Transform) -> Transform {
    Transform::from_translate(x, y).pre_concat(by).pre_translate(-x, -y)
}

// MARK: - General

/// Three sliders, each knob so far along from where it's set.
pub struct Sliders {
    pushed: [f32; 3],
}

impl Sliders {
    const KNOBS: [(f32, f32); 3] = [(20.0, 52.0), (40.0, 26.0), (60.0, 44.0)];

    fn knobs(&self) -> impl Iterator<Item = (f32, f32)> {
        Self::KNOBS.into_iter().zip(self.pushed).map(|((y, x), pushed)| (x + pushed, y))
    }
}

impl Pose for Sliders {
    const REST: Self = Sliders { pushed: [0.0; 3] };
    const LENGTH: f32 = 0.82;

    /// Pushed right across, one after another, and back a little past where they're set.
    fn at(t: f32) -> Sliders {
        let push = |i: usize, across: f32, past: f32| {
            keyed(t - 0.05 * i as f32, 0.0, &[(0.21, across, IN_OUT), (0.46, past, IN_OUT), (0.70, 0.0, LAND)])
        };
        Sliders { pushed: [push(0, -34.0, 10.0), push(1, 36.0, -8.0), push(2, -26.0, 18.0)] }
    }
}

impl Drawing for Sliders {
    fn shade(&self, d: &mut Draw) {
        for (x, y) in self.knobs() { d.fill(&circle(x + 2.0, y + 2.0, 8.0), 150) }
    }
    fn colour(&self, d: &mut Draw) {
        for (x, y) in self.knobs() { d.fill(&circle(x, y, 8.0), 40) }
    }
    fn ink(&self, d: &mut Draw) {
        d.pen(4.4);
        for (x, y) in self.knobs() {
            // The track either side of the knob, where there's any left.
            if x - 8.0 > 10.0 { d.stroke(&line(10.0, y, x - 8.0, y)) }
            if x + 8.0 < 70.0 { d.stroke(&line(x + 8.0, y, 70.0, y)) }
            d.stroke(&circle(x, y, 8.0));
        }
    }
}

// MARK: - Shortcuts

/// A ⌘ key: how far down it is, how squashed, and how far its ⌘ has turned.
pub struct Key {
    down: f32,
    squash: f32,
    turn: f32,
}

impl Key {
    /// The cap, squashed onto what it stands on.
    fn cap(&self) -> Transform {
        about(40.0, 66.0, Transform::from_scale(1.0, self.squash)).post_translate(0.0, self.down)
    }
}

impl Pose for Key {
    const REST: Self = Key { down: 0.0, squash: 1.0, turn: 0.0 };
    const LENGTH: f32 = 0.72;

    /// Pressed flat, let go, and it hops with its ⌘ turning a quarter, which looks as it did.
    fn at(t: f32) -> Key {
        Key {
            down: keyed(t, 0.0, &[(0.11, 5.0, OUT), (0.18, 5.0, SOFT), (0.32, -5.0, OUT), (0.47, 1.5, IN), (0.60, 0.0, SOFT)]),
            squash: keyed(t, 1.0, &[(0.11, 0.86, OUT), (0.18, 0.86, SOFT), (0.32, 1.06, OUT), (0.47, 0.95, IN), (0.62, 1.0, SOFT)]),
            turn: keyed(t, 0.0, &[(0.15, 0.0, SOFT), (0.56, 98.0, IN_OUT), (0.72, 90.0, SOFT)]),
        }
    }
}

impl Drawing for Key {
    fn shade(&self, d: &mut Draw) {
        d.fill(&rounded(14.0, 18.0, 56.0, 52.0, 9.0), 150);
    }
    fn colour(&self, d: &mut Draw) {
        d.fill(&moved(rounded(18.0, 18.0, 44.0, 36.0, 6.0), self.cap()), 60);
    }
    fn ink(&self, d: &mut Draw) {
        d.pen(4.8);
        d.stroke(&moved(rounded(12.0, 14.0, 56.0, 52.0, 9.0), self.cap()));
        d.pen(3.6);
        let (cx, cy, h, r) = (40.0, 37.0, 6.0, 5.0);
        let sign = self.cap().pre_concat(about(cx, cy, Transform::from_rotate(self.turn)));
        d.stroke(&moved(line(cx - h, cy - h, cx + h, cy - h), sign));
        d.stroke(&moved(line(cx - h, cy + h, cx + h, cy + h), sign));
        d.stroke(&moved(line(cx - h, cy - h, cx - h, cy + h), sign));
        d.stroke(&moved(line(cx + h, cy - h, cx + h, cy + h), sign));
        for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            d.stroke(&moved(circle(cx + dx * (h + r), cy + dy * (h + r), r), sign));
        }
    }
}

// MARK: - Tones

/// A speech bubble with a wave in it: how far the wave has run, how high it stands, and the bubble's
/// size from the tip of its tail.
pub struct Bubble {
    run: f32,
    height: f32,
    size: f32,
}

impl Bubble {
    fn sized(&self, p: Path) -> Path {
        moved(p, about(17.0, 68.0, Transform::from_scale(self.size, self.size)))
    }
}

impl Pose for Bubble {
    const REST: Self = Bubble { run: 0.0, height: 6.0, size: 1.0 };
    const LENGTH: f32 = 0.86;

    /// It shrinks to a breath, then says it louder: the wave runs through twice and quietens.
    fn at(t: f32) -> Bubble {
        Bubble {
            run: keyed(t, 0.0, &[(0.06, 0.0, SOFT), (0.86, 2.0 * TAU, OUT)]),
            height: keyed(t, 6.0, &[(0.12, 2.0, SOFT), (0.33, 12.0, OUT), (0.86, 6.0, SOFT)]),
            size: keyed(t, 1.0, &[(0.12, 0.7, OUT), (0.33, 1.1, OUT), (0.48, 0.97, SOFT), (0.60, 1.0, SOFT)]),
        }
    }
}

impl Drawing for Bubble {
    fn shade(&self, d: &mut Draw) {
        d.fill(&self.sized(bubble()), 150);
    }
    fn colour(&self, d: &mut Draw) {
        d.fill(&self.sized(bubble()), 75);
    }
    fn ink(&self, d: &mut Draw) {
        d.pen(4.8);
        d.stroke(&self.sized(rounded(10.0, 14.0, 60.0, 40.0, 12.0)));
        d.stroke(&self.sized(poly(&[(24.0, 54.0), (17.0, 68.0), (38.0, 54.0)], false)));
        d.pen(4.2);
        let wave: Vec<(f32, f32)> = (20..=60)
            .map(|x| x as f32)
            .map(|x| (x, 34.0 + self.height * ((x - 20.0) / 40.0 * 2.0 * PI - self.run).sin()))
            .collect();
        d.stroke(&self.sized(poly(&wave, false)));
    }
}

// MARK: - Words

/// An open book, and the pages turning over in it: 0 lying on the right, 1 on the left.
pub struct Book {
    turning: [f32; 3],
}

/// A page's outline, its outer edge at `edge` and lifted `up` as it goes over.
fn page(edge: f32, belly: f32, up: f32) -> Path {
    let mut b = PathBuilder::new();
    b.move_to(40.0, 26.0);
    b.quad_to(belly, 15.0 - up * 0.6, edge, 22.0 - up);
    b.line_to(edge, 62.0 - up);
    b.quad_to(belly, 55.0 - up * 0.6, 40.0, 66.0);
    b.close();
    b.finish().unwrap()
}

impl Book {
    const LEFT: u8 = 60;
    const RIGHT: u8 = 175;

    /// The pages on their way over, the one nearest upright last: it's in front.
    fn in_the_air(&self) -> Vec<f32> {
        let mut up: Vec<f32> = self.turning.into_iter().filter(|a| *a > 0.0 && *a < 1.0).collect();
        up.sort_by(|a, b| (b - 0.5).abs().total_cmp(&(a - 0.5).abs()));
        up
    }

    /// The page `over` so far, how far across it reaches (1 right, −1 left), and its lift.
    fn leaf(over: f32) -> (Path, f32, f32) {
        let (up, across) = (over * PI).sin_cos();
        let up = up * 9.0;
        (page(40.0 + 31.0 * across, 40.0 + 14.0 * across, up), across, up)
    }
}

impl Pose for Book {
    const REST: Self = Book { turning: [0.0; 3] };
    const LENGTH: f32 = 0.90;

    /// Three pages turn over, each while the last is still in the air.
    fn at(t: f32) -> Book {
        Book { turning: [0.0, 0.13, 0.26].map(|later| keyed(t - later, 0.0, &[(0.60, 1.0, IN_OUT)])) }
    }
}

impl Drawing for Book {
    fn shade(&self, d: &mut Draw) {
        d.fill(&ellipse(42.0, 67.5, 60.0, 11.0), 140);
    }
    fn colour(&self, d: &mut Draw) {
        d.fill(&page(9.0, 26.0, 0.0), Self::LEFT);
        d.fill(&page(71.0, 54.0, 0.0), Self::RIGHT);
        for over in self.in_the_air() {
            let (leaf, across, _) = Self::leaf(over);
            // Paper first: it hides the page it passes over.
            d.fill(&leaf, 255);
            d.fill(&leaf, if across < 0.0 { Self::LEFT } else { Self::RIGHT });
        }
    }
    fn ink(&self, d: &mut Draw) {
        d.pen(4.8);
        d.stroke(&page(9.0, 26.0, 0.0));
        d.stroke(&page(71.0, 54.0, 0.0));
        d.pen(3.6);
        for y in [36.0, 48.0] {
            d.stroke(&line(16.0, y, 33.0, y + 1.5));
            d.stroke(&line(64.0, y, 47.0, y + 1.5));
        }
        for over in self.in_the_air() {
            let (leaf, across, up) = Self::leaf(over);
            d.fill(&leaf, 255);
            d.pen(4.8);
            d.stroke(&leaf);
            // Edge on, there's no room for its words.
            if (over - 0.5).abs() > 0.16 {
                d.pen(3.6);
                for y in [36.0, 48.0] {
                    d.stroke(&line(40.0 + 24.0 * across, y - up * 0.75, 40.0 + 7.0 * across, y + 1.5 - up * 0.25));
                }
            }
        }
    }
}

// MARK: - Apps

/// Four tiles, one pink, and how many places round they've all gone.
pub struct Tiles {
    round: f32,
}

impl Tiles {
    /// The places, in the order the tiles go round them.
    const PLACES: [(f32, f32); 4] = [(12.0, 12.0), (44.0, 12.0), (44.0, 44.0), (12.0, 44.0)];
    const PINK: usize = 1;

    fn tiles(&self, nudge: f32) -> [Path; 4] {
        [0, 1, 2, 3].map(|i| {
            let along = (i as f32 + self.round).rem_euclid(4.0);
            let from = along as usize % 4;
            let (a, b) = (Self::PLACES[from], Self::PLACES[(from + 1) % 4]);
            let k = along.fract();
            rounded(lerp(a.0, b.0, k) + nudge, lerp(a.1, b.1, k) + nudge, 24.0, 24.0, 6.0)
        })
    }
}

impl Pose for Tiles {
    const REST: Self = Tiles { round: 0.0 };
    const LENGTH: f32 = 0.86;

    /// Back a little for a run at it, then once round, each to its own place.
    fn at(t: f32) -> Tiles {
        Tiles { round: keyed(t, 0.0, &[(0.12, -0.12, OUT), (0.70, 4.1, IN_OUT), (0.86, 4.0, SOFT)]) }
    }
}

impl Drawing for Tiles {
    fn shade(&self, d: &mut Draw) {
        for p in self.tiles(1.0) { d.fill(&p, 150) }
    }
    fn colour(&self, d: &mut Draw) {
        for (i, p) in self.tiles(0.0).iter().enumerate() { d.fill(p, if i == Self::PINK { 25 } else { 180 }) }
    }
    fn ink(&self, d: &mut Draw) {
        d.pen(4.8);
        for p in self.tiles(0.0) { d.stroke(&p) }
    }
}

// MARK: - Model & memory

/// A chip: the size of its core, how far its pins stick out past where they do, and its turn.
pub struct Chip {
    core: f32,
    pins: f32,
    turn: f32,
}

impl Chip {
    fn turned(&self, p: Path) -> Path {
        moved(p, about(40.0, 40.0, Transform::from_rotate(self.turn)))
    }
    fn body(&self) -> Path {
        self.turned(rounded(20.0, 20.0, 40.0, 40.0, 6.0))
    }
    fn core(&self) -> Path {
        self.turned(moved(rounded(30.0, 30.0, 20.0, 20.0, 3.0), about(40.0, 40.0, Transform::from_scale(self.core, self.core))))
    }
}

impl Pose for Chip {
    const REST: Self = Chip { core: 1.0, pins: 0.0, turn: 0.0 };
    const LENGTH: f32 = 0.88;

    /// Its core beats twice and the pins shoot out with each beat, while it turns a quarter, which
    /// looks as it did.
    fn at(t: f32) -> Chip {
        Chip {
            core: keyed(t, 1.0, &[(0.12, 0.5, OUT), (0.28, 1.25, OUT), (0.43, 0.7, SOFT), (0.60, 1.15, OUT), (0.80, 1.0, SOFT)]),
            pins: keyed(t, 0.0, &[(0.10, 0.0, SOFT), (0.28, 9.0, OUT), (0.43, -4.0, SOFT), (0.60, 6.0, OUT), (0.80, 0.0, SOFT)]),
            turn: keyed(t, 0.0, &[(0.06, 0.0, SOFT), (0.56, 100.0, IN_OUT), (0.74, 90.0, SOFT)]),
        }
    }
}

impl Drawing for Chip {
    fn shade(&self, d: &mut Draw) {
        d.fill(&moved(self.body(), Transform::from_translate(1.0, 2.0)), 150);
    }
    fn colour(&self, d: &mut Draw) {
        d.fill(&self.body(), 170);
        d.fill(&self.core(), 20);
    }
    fn ink(&self, d: &mut Draw) {
        d.pen(4.8);
        d.stroke(&self.body());
        d.pen(3.6);
        d.stroke(&self.core());
        d.pen(4.0);
        let (near, far) = (11.0 - self.pins, 69.0 + self.pins);
        for c in [29.0, 40.0, 51.0] {
            for pin in [line(c, near, c, 19.0), line(c, 61.0, c, far), line(near, c, 19.0, c), line(61.0, c, far, c)] {
                d.stroke(&self.turned(pin));
            }
        }
    }
}

// MARK: - Privacy

/// A padlock: how far its shackle is lifted out, which way round it swings (1 shut, −1 right over),
/// and how far the whole lock has dropped.
pub struct Padlock {
    lift: f32,
    swing: f32,
    drop: f32,
}

impl Padlock {
    /// Its right leg stays in the lock; the left one is what comes out and goes round.
    fn shackle(&self) -> Path {
        let left = 53.0 - 26.0 * self.swing;
        let y = self.drop - self.lift;
        let mut b = PathBuilder::new();
        b.move_to(left, 34.0 + y);
        b.line_to(left, 25.0 + y);
        b.cubic_to(left, 8.0 + y, 53.0, 8.0 + y, 53.0, 25.0 + y);
        b.line_to(53.0, 34.0 + self.drop);
        b.finish().unwrap()
    }
}

impl Pose for Padlock {
    const REST: Self = Padlock { lift: 0.0, swing: 1.0, drop: 0.0 };
    const LENGTH: f32 = 0.90;

    /// It opens, its shackle swings right over and back, and it shuts with a jolt.
    fn at(t: f32) -> Padlock {
        Padlock {
            lift: keyed(t, 0.0, &[(0.13, 9.0, OUT), (0.56, 9.0, SOFT), (0.64, 0.0, IN)]),
            swing: keyed(t, 1.0, &[(0.11, 1.0, SOFT), (0.33, -0.85, OUT), (0.43, -0.72, SOFT), (0.61, 1.0, IN_OUT)]),
            drop: keyed(t, 0.0, &[(0.13, -3.0, OUT), (0.60, -3.0, SOFT), (0.67, 5.0, IN), (0.78, -1.5, OUT), (0.90, 0.0, SOFT)]),
        }
    }
}

impl Drawing for Padlock {
    fn shade(&self, d: &mut Draw) {
        d.fill(&rounded(18.0, 37.0, 48.0, 36.0, 7.0), 150);
    }
    fn colour(&self, d: &mut Draw) {
        d.fill(&rounded(16.0, 34.0 + self.drop, 48.0, 36.0, 7.0), 60);
    }
    fn ink(&self, d: &mut Draw) {
        let y = self.drop;
        d.pen(5.4);
        d.stroke(&self.shackle());
        d.pen(4.8);
        d.stroke(&rounded(16.0, 34.0 + y, 48.0, 36.0, 7.0));
        d.fill(&circle(40.0, 49.0 + y, 5.0), 0);
        d.pen(4.4);
        d.stroke(&line(40.0, 51.0 + y, 40.0, 60.0 + y));
    }
}

// MARK: - Updates

/// A sprout: how tall its stem is, how big its leaves (`right`, the pink one, and `left`), and which
/// way it leans.
pub struct Sprout {
    tall: f32,
    right: f32,
    left: f32,
    lean: f32,
}

impl Sprout {
    const GROUND: f32 = 66.0;

    /// How far to the side the stem is where it was `y` down when still, and how far down it is now.
    fn sway(&self, y: f32) -> f32 {
        self.lean * (Self::GROUND - y) / 32.0 * self.tall
    }
    fn height(&self, y: f32) -> f32 {
        Self::GROUND - (Self::GROUND - y) * self.tall
    }

    /// What grows from the stem at (`x`, `y`), where the stem has it now.
    fn on_the_stem(&self, p: Path, x: f32, y: f32) -> Path {
        moved(p, about(x, y, Transform::from_rotate(self.lean * 1.2)).post_translate(self.sway(y), self.height(y) - y))
    }

    /// A leaf from `base`, `size` of the way to its whole length (none: still in the bud).
    fn leaf(&self, base: (f32, f32), (dx, dy): (f32, f32), bulge: f32, size: f32, from: (f32, f32)) -> Option<Path> {
        (size > 0.04).then(|| {
            let tip = (base.0 + dx * size, base.1 + dy * size);
            self.on_the_stem(sprout_leaf(base, tip, bulge * size), from.0, from.1)
        })
    }
    fn right_leaf(&self, nudge: f32) -> Option<Path> {
        self.leaf((41.0 + nudge, 34.0 + nudge), (25.0, -20.0), 12.0, self.right, (41.0, 34.0))
    }
    fn left_leaf(&self) -> Option<Path> {
        self.leaf((39.0, 46.0), (-26.0, -12.0), 10.0, self.left, (39.0, 46.0))
    }

    fn stem(&self) -> Path {
        let at = |x: f32, y: f32| (x + self.sway(y), self.height(y));
        let ((ax, ay), (bx, by), (tx, ty)) = (at(36.0, 54.0), at(44.0, 44.0), at(41.0, 32.0));
        let mut b = PathBuilder::new();
        b.move_to(40.0, Self::GROUND);
        b.cubic_to(ax, ay, bx, by, tx, ty);
        b.finish().unwrap()
    }
}

impl Pose for Sprout {
    const REST: Self = Sprout { tall: 1.0, right: 1.0, left: 1.0, lean: 0.0 };
    const LENGTH: f32 = 0.98;

    /// Down into the ground, and up again a little taller, leaves last.
    fn at(t: f32) -> Sprout {
        Sprout {
            tall: keyed(t, 1.0, &[(0.22, 0.0, IN_OUT), (0.29, 0.0, SOFT), (0.56, 1.14, OUT), (0.72, 1.0, SOFT)]),
            right: keyed(t, 1.0, &[(0.17, 0.0, IN_OUT), (0.47, 0.0, SOFT), (0.74, 1.24, OUT), (0.90, 1.0, SOFT)]),
            left: keyed(t, 1.0, &[(0.15, 0.0, IN_OUT), (0.40, 0.0, SOFT), (0.66, 1.18, OUT), (0.82, 1.0, SOFT)]),
            lean: keyed(t, 0.0, &[(0.29, 0.0, SOFT), (0.54, -5.0, SOFT), (0.72, 4.0, SOFT), (0.98, 0.0, SOFT)]),
        }
    }
}

impl Drawing for Sprout {
    fn shade(&self, d: &mut Draw) {
        d.fill(&ellipse(41.0, 67.5, 54.0, 11.0), 140);
        if let Some(leaf) = self.right_leaf(2.0) { d.fill(&leaf, 150) }
    }
    fn colour(&self, d: &mut Draw) {
        if let Some(leaf) = self.right_leaf(0.0) { d.fill(&leaf, 40) }
        if let Some(leaf) = self.left_leaf() { d.fill(&leaf, 170) }
    }
    fn ink(&self, d: &mut Draw) {
        d.pen(4.8);
        if self.tall > 0.03 { d.stroke(&self.stem()) }
        for leaf in [self.left_leaf(), self.right_leaf(0.0)].into_iter().flatten() { d.stroke(&leaf) }
        d.stroke(&line(14.0, 67.0, 66.0, 66.0));
        // The pink leaf's rib, once it's open enough to have one.
        if self.right > 0.3 {
            d.pen(3.4);
            let rib = line(41.0, 34.0, 41.0 + 17.0 * self.right, 34.0 - 13.0 * self.right);
            d.stroke(&self.on_the_stem(rib, 41.0, 34.0));
        }
    }
}

// MARK: - About

/// A pen nib: where it's gone, its lean, and the stretch of its flourish that's wet (`Nib::flourish`,
/// from and to).
pub struct Nib {
    x: f32,
    y: f32,
    lean: f32,
    wet: Option<(f32, f32)>,
}

impl Nib {
    /// Where its point is, still.
    const POINT: (f32, f32) = (40.0, 72.0);

    /// The line it signs with, `k` of the way along: two waves, quietening.
    fn flourish(k: f32) -> (f32, f32) {
        (lerp(10.0, 57.0, k), 76.0 - 6.5 * (k * 2.0 * TAU).sin() * (1.0 - k * 0.35))
    }

    fn held(&self, p: Path) -> Path {
        moved(p, about(Self::POINT.0, Self::POINT.1, Transform::from_rotate(self.lean)).post_translate(self.x, self.y))
    }
}

impl Pose for Nib {
    const REST: Self = Nib { x: 0.0, y: 0.0, lean: 0.0, wet: None };
    const LENGTH: f32 = 1.00;

    /// Over to the left, leaning into it, a signature, and home with a hop as the ink dries up
    /// behind it.
    fn at(t: f32) -> Nib {
        let signed = keyed(t, 0.0, &[(0.15, 0.0, SOFT), (0.68, 1.0, SOFT)]);
        let dried = keyed(t, 0.0, &[(0.66, 0.0, SOFT), (0.93, 1.0, OUT)]);
        let home = keyed(t, 1.0, &[(0.15, 0.0, OUT), (0.69, 0.0, SOFT), (1.0, 1.0, IN_OUT)]);
        let hop = 6.0 * (((t - 0.69) / 0.31).clamp(0.0, 1.0) * PI).sin().powi(2);
        let (x, y) = Self::flourish(signed);
        Nib {
            x: lerp(x - Self::POINT.0, 0.0, home),
            // A little above the line, where the ink it's laying shows.
            y: lerp(y - Self::POINT.1 - 3.0, 0.0, home) - hop,
            lean: lerp(20.0, 0.0, home),
            wet: (dried < signed).then_some((dried, signed)),
        }
    }
}

impl Drawing for Nib {
    fn shade(&self, d: &mut Draw) {
        d.fill(&self.held(nib(true, 2.0)), 150);
    }
    fn colour(&self, d: &mut Draw) {
        d.fill(&self.held(nib(true, 0.0)), 175);
        d.fill(&self.held(nib(false, 0.0)), 45);
    }
    fn ink(&self, d: &mut Draw) {
        if let Some((from, to)) = self.wet {
            d.pen(4.0);
            let line: Vec<(f32, f32)> = (0..=60).map(|i| Self::flourish(lerp(from, to, i as f32 / 60.0))).collect();
            d.stroke(&poly(&line, false));
        }
        d.pen(4.8);
        d.stroke(&self.held(nib(true, 0.0)));
        d.stroke(&self.held(line(26.0, 24.0, 54.0, 24.0)));
        d.fill(&self.held(circle(40.0, 40.0, 4.5)), 0);
        d.pen(3.4);
        d.stroke(&self.held(line(40.0, 44.0, 40.0, 70.0)));
    }
}

// MARK: - Report a bug

/// A ladybird: how far down the page it is, its waddle, and the step it's taking (−1 to 1).
pub struct Ladybird {
    down: f32,
    waddle: f32,
    step: f32,
}

impl Ladybird {
    /// Far enough to be out of sight, up or down.
    const AWAY: f32 = 112.0;

    fn walked(&self, p: Path) -> Path {
        moved(p, about(40.0, 48.0, Transform::from_rotate(self.waddle)).post_translate(0.0, self.down))
    }
}

impl Pose for Ladybird {
    const REST: Self = Ladybird { down: 0.0, waddle: 0.0, step: 0.0 };
    const LENGTH: f32 = 1.05;

    /// Off the top, and up again from below, waddling.
    fn at(t: f32) -> Ladybird {
        let gone = 0.48;
        let walking = keyed(t, 0.0, &[(0.08, 1.0, SOFT), (0.90, 1.0, SOFT), (Self::LENGTH, 0.0, SOFT)]);
        let steps = |n: f32| (t / Self::LENGTH * TAU * n).sin() * walking;
        Ladybird {
            down: if t < gone {
                keyed(t, 0.0, &[(gone, -Self::AWAY, IN)])
            } else {
                keyed(t - gone, Self::AWAY, &[(Self::LENGTH - gone, 0.0, OUT)])
            },
            waddle: 7.0 * steps(4.0),
            step: steps(7.0),
        }
    }
}

impl Drawing for Ladybird {
    fn shade(&self, d: &mut Draw) {
        d.fill(&self.walked(ellipse(42.0, 51.0, 42.0, 44.0)), 150);
    }
    fn colour(&self, d: &mut Draw) {
        d.fill(&self.walked(ellipse(40.0, 48.0, 42.0, 44.0)), 35);
    }
    fn ink(&self, d: &mut Draw) {
        d.pen(3.8);
        // The middle leg of a side goes with the outer two of the other.
        for (x1, y1, x2, y2, way) in [(22.0, 38.0, 11.0, 33.0, 5.0), (20.0, 49.0, 9.0, 50.0, -5.0), (22.0, 60.0, 12.0, 67.0, 5.0)] {
            let reach = way * self.step;
            d.stroke(&self.walked(line(x1, y1, x2, y2 + reach)));
            d.stroke(&self.walked(line(80.0 - x1, y1, 80.0 - x2, y2 - reach)));
        }
        d.stroke(&self.walked(line(35.0, 17.0, 29.0 + self.step, 8.0)));
        d.stroke(&self.walked(line(45.0, 17.0, 51.0 + self.step, 8.0)));
        d.fill(&self.walked(circle(40.0, 24.0, 9.0)), 25);
        d.pen(4.8);
        d.stroke(&self.walked(ellipse(40.0, 48.0, 42.0, 44.0)));
        d.pen(3.6);
        d.stroke(&self.walked(line(40.0, 30.0, 40.0, 69.0)));
        for (x, y, r) in [(30.0, 41.0, 4.6), (50.0, 41.0, 4.6), (29.0, 57.0, 3.8), (51.0, 57.0, 3.8)] {
            d.fill(&self.walked(circle(x, y, r)), 25);
        }
    }
}

/// Every move as a film strip, for looking at: a row an icon, still and then at each tenth of it.
#[cfg(feature = "tooling")]
pub fn sheet(scale: f32) -> gpui::Div {
    use crate::parts::{column, row, z};
    use gpui::Styled;
    let mut rows = column().p(z(24.0)).gap(z(2.0)).bg(riso::col(riso::hue::I1));
    for (icon, m) in Icon::ALL.into_iter().filter_map(|i| Some((i, i.moves()?))) {
        let mut strip = row().gap(z(2.0));
        for tenth in 0..=10 {
            let drawing = if tenth == 0 { icon.drawing() } else { (m.at)(m.length * tenth as f32 / 10.0) };
            strip = strip.child(picture(icon, &*drawing, 72.0, scale).0);
        }
        rows = rows.child(strip);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::{DOTS, Icon, ROOM, picture, print};
    use crate::riso;

    const SHEET: usize = (DOTS + 2 * ROOM) as usize;

    fn moving() -> Vec<(Icon, super::Move)> {
        Icon::ALL.into_iter().filter_map(|i| Some((i, i.moves()?))).collect()
    }

    /// Each of a sheet's dots, and whether it's in the icon's own box.
    fn dots(sheet: &[u8]) -> impl Iterator<Item = (&[u8], usize, usize, bool)> {
        let own = ROOM as usize..(ROOM + DOTS) as usize;
        sheet.chunks(4).enumerate().map(move |(i, dot)| {
            let (x, y) = (i % SHEET, i / SHEET);
            (dot, x, y, own.contains(&x) && own.contains(&y))
        })
    }

    #[test]
    fn at_rest_a_moving_icon_is_the_still_one() {
        for (icon, _) in moving() {
            let sheet = print(icon, &*icon.drawing());
            let own: Vec<u8> = dots(&sheet).filter(|d| d.3).flat_map(|d| d.0.to_vec()).collect();
            assert!(own == icon.print_rgba(DOTS, (2, 2), (-1, -1)), "{}", icon.raw());
            assert!(dots(&sheet).filter(|d| !d.3).all(|d| d.0[3] == 0), "{} spills into its room", icon.raw());
        }
    }

    /// A move's first and last moments are all but the still icon: it never jumps into it or out.
    /// (A line that has begun to move turns a few of the dots along its edge.)
    #[test]
    fn every_move_sets_off_from_rest_and_comes_back_to_it() {
        for (icon, m) in moving() {
            let still = print(icon, &*icon.drawing());
            for t in [0.001, m.length - 0.001] {
                let now = print(icon, &*(m.at)(t));
                let off = still.chunks(4).zip(now.chunks(4)).filter(|(a, b)| a != b).count();
                assert!(off < 70, "{} at {t}: {off} of {} dots off", icon.raw(), SHEET * SHEET);
            }
        }
    }

    /// A moment's picture is for its own frame, or a window would keep every one it ever drew.
    #[test]
    fn a_moment_is_let_go_of_with_its_frame() {
        let (icon, m) = moving().swap_remove(0);
        let before = riso::made_this_frame();
        picture(icon, &*(m.at)(m.length / 2.0), 24.0, 2.0);
        assert_eq!(riso::made_this_frame(), before + 1);
    }

    /// No part swings so far that the sheet's edge cuts it. The ladybird's meant to: it walks off.
    #[test]
    fn nothing_is_cut_off_at_the_edge() {
        for (icon, m) in moving().into_iter().filter(|(i, _)| *i != Icon::Bug) {
            for step in 0..=50 {
                let t = m.length * step as f32 / 50.0;
                let sheet = print(icon, &*(m.at)(t));
                let cut = dots(&sheet).any(|(dot, x, y, _)| dot[3] > 0 && (x.min(y) == 0 || x.max(y) == SHEET - 1));
                assert!(!cut, "{} at {t}", icon.raw());
            }
        }
    }
}
