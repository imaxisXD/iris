//! Settings › About's journal (`MakersJournal`): why Iris was made, told as a leather notebook
//! lying on a green cutting mat under leaf shadows, with a coffee, a camera, headphones, a pencil, stickers and
//! pencil doodles round it. Index tabs on its fore-edge: 01 hi, 02 what I wanted, 03 the lab,
//! 04 so I made iris. Click the cover (or a tab) to open it; tabs jump; click a page's half or
//! press ← → to turn; Esc or "Close the journal" closes it. On 02 a flap ("IT HAD / TO BE")
//! folds out past the page.
//!
//! GPUI can't turn or bend an element, so every page is printed once into a cached picture and a
//! turn is drawn by stretching those pictures: the leaf narrows to the spine, a shadow deepening
//! on it, and the next one widens out of it (`Book`, a window-free rule, says where it is).

use std::cell::RefCell;
use std::f32::consts::PI;
use std::sync::OnceLock;
use std::time::Instant;

use gpui::{AnyElement, Div, InteractiveElement, IntoElement, ParentElement, Role, StatefulInteractiveElement, Styled, div};
use tiny_skia::{FillRule, LineCap, Mask, Paint, Path, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform};

use crate::meadow_kit::{blur, pixmap_from};
use crate::parts::*;
use crate::pen;
use crate::raster::{self, Sheet};
use crate::riso::{self, Img, Plate, Rgb8, hue, ink};

use super::about as about;

/// Page 1 drawn other ways, to choose one (snapshots only).
mod silver;
mod soak;
mod want;

// MARK: - The rules (window-free)

/// The stage: the mat the journal lies on, in points. It's shown `CLOSE_UP` times bigger, so
/// the book fills the About column (612 points at its widest) and its pages read easily.
pub const SW: f32 = 510.0;
pub const SH: f32 = 430.0;
const CLOSE_UP: f32 = 612.0 / SW;
/// A page, and the leather board round it.
const PW: f32 = 226.0;
const PH: f32 = 312.0;
const M: f32 = 7.0;
/// A slot: one side of the open book, page and board.
const LW: f32 = PW + M;
const LH: f32 = PH + 2.0 * M;
const BOOK_Y: f32 = (SH - LH) / 2.0 + 4.0;
/// The flap on 01, folded out past the page.
const FW: f32 = 112.0;
/// A tab's width.
const TW: f32 = 15.0;
/// How long a page takes to turn, and the flap to fold.
const TURN: f64 = 0.55;
/// The cover is heavier: it swings over slower.
const COVER_TURN: f64 = 0.85;
const FOLD: f64 = 0.5;
/// Folding in to close is quicker, and the cover sets off before it's done.
const CLOSE_FOLD: f64 = 0.3;
/// The light going over the foil sticker once 02 has landed: how long after, and how long.
const SWEEP_DELAY: f64 = 0.12;
const SWEEP: f64 = 1.1;

/// The journal's views: closed, then its two spreads.
pub const LAST: usize = 2;
/// The spread the flap is on: 01, what I wanted.
const FLAP_VIEW: usize = 1;
/// Page 2 had a flap ("IT HAD / TO BE"); it's folded away for now: page 2 says it on its own.
const HAS_FLAP: bool = false;

/// One side of the book: the cover, or a page.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Leaf {
    Cover,
    WantL,
    WantR,
    EndL,
    EndR,
}

impl Leaf {
    /// Its name in the caches: page 3's says which IRIS is stuck on it.
    fn key(self) -> String {
        match self {
            Leaf::Cover => "cover".into(),
            Leaf::WantL => "want-l".into(),
            Leaf::WantR => "want-r".into(),
            Leaf::EndL => format!("end-l-{}", stuck_key()),
            Leaf::EndR => "end-r".into(),
        }
    }
    /// Its static name independent of which IRIS cut is stuck on page 3 (used for `written_px`).
    fn base_key(self) -> &'static str {
        match self {
            Leaf::Cover => "cover",
            Leaf::WantL => "want-l",
            Leaf::WantR => "want-r",
            Leaf::EndL => "end-l",
            Leaf::EndR => "end-r",
        }
    }
    /// The page on the other side of this one's leaf: page 2 and page 3 are one leaf.
    fn back(self) -> Option<Leaf> {
        match self {
            Leaf::WantR => Some(Leaf::EndL),
            Leaf::EndL => Some(Leaf::WantR),
            _ => None,
        }
    }
    /// Where a hand went through the ink, and where a thumb held the page.
    fn handled(self) -> (Vec<soak::Smear>, Vec<soak::Thumb>) {
        use soak::{Smear, Thumb};
        match self {
            Leaf::WantL => (
                vec![Smear { x: 98.0, y: 289.0, r: 15.0, len: 6.0, deg: 22.0 }, Smear { x: 120.0, y: 116.0, r: 8.0, len: 3.5, deg: -12.0 }],
                vec![Thumb { x: 22.0, y: 294.0, deg: -20.0 }],
            ),
            Leaf::WantR => (vec![Smear { x: 150.0, y: 222.0, r: 13.0, len: 5.0, deg: 18.0 }], vec![Thumb { x: 206.0, y: 22.0, deg: 25.0 }]),
            Leaf::EndL => (vec![Smear { x: 60.0, y: 60.0, r: 9.0, len: 4.0, deg: 10.0 }], vec![]),
            _ => (vec![], vec![]),
        }
    }
    fn left_side(self) -> bool {
        matches!(self, Leaf::WantL | Leaf::EndL)
    }
    /// The view this side lies open at.
    fn view(self) -> usize {
        match self {
            Leaf::Cover => 0,
            Leaf::WantL | Leaf::WantR => 1,
            Leaf::EndL | Leaf::EndR => 2,
        }
    }
}

/// What lies open at `view`: its left side (none when closed) and its right side.
pub fn spread(view: usize) -> (Option<Leaf>, Leaf) {
    match view {
        0 => (None, Leaf::Cover),
        1 => (Some(Leaf::WantL), Leaf::WantR),
        _ => (Some(Leaf::EndL), Leaf::EndR),
    }
}

/// The index tabs: what each says, the spread it opens, its ink, and its length.
pub const TABS: [(&str, usize, Rgb8, f32); 2] = [
    ("01 WHAT I WANTED", 1, SUN_INK, 84.0),
    ("02 SO I MADE IRIS", 2, TAN_INK, 86.0),
];

/// Which tab's section `view` is in (none when closed): its tab is the chosen one, in pink.
pub fn section(view: usize) -> Option<usize> {
    view.checked_sub(1).map(|i| i.min(TABS.len() - 1))
}

/// A tab sticks out of the right edge until its section is reached, then out of the left.
pub fn tab_on_right(tab: usize, view: usize) -> bool {
    view == 0 || TABS[tab].1 > view
}

/// What the screen reader hears for each view.
pub fn view_name(view: usize) -> &'static str {
    ["Why I made Iris, a journal, closed", "What I wanted, and why", "So I made Iris"][view.min(LAST)]
}

/// Everything the open spread says, for a screen reader: the pages are pictures, so their words
/// go in the journal's label (and the flap's, once it's open).
pub fn spoken(view: usize, flap: bool) -> String {
    match view.min(LAST) {
        0 => format!("{}. Open it to read why Iris was made.", view_name(0)),
        1 => {
            let story: Vec<String> = about::story_first().iter().map(|(_, words, after)| format!("{words}{after}")).collect();
            let mut said = format!("01, what I wanted. {} No thanks. So… why not make my own? Turn over.", story.join(" ").replace("  ", " "));
            if !HAS_FLAP {
            } else if flap {
                said.push_str(" It had to be: free, for good; on this Mac, every word; fine with the Wi-Fi off. Two models trained just for Iris. Fast and tiny, for 4 and 8 GB computers.");
            } else {
                said.push_str(" A flap: it had to be.");
            }
            said
        }
        _ => "02, so I made Iris. Hi, I'm Abhishek. You turned every page. My mom didn't even do that. Thank you. Iris is free and open source. Come fix my typos: github.com/imaxisXD/iris. Signed, Abhishek.".to_string(),
    }
}

/// A page turning, from one view to another, begun at `at` (seconds).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Turn {
    pub from: usize,
    pub to: usize,
    pub at: f64,
}

impl Turn {
    /// How long it takes, in seconds.
    pub fn takes(&self) -> f64 {
        if self.from == 0 || self.to == 0 { COVER_TURN } else { TURN }
    }
}

/// The journal's state: the view it's at (or turning to), the flap, and what's moving.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Book {
    pub view: usize,
    pub flap: bool,
    pub turn: Option<Turn>,
    /// When the flap began to fold to where `flap` says.
    pub fold: Option<f64>,
    /// The fold is the quick one, on the way to closing.
    pub quick: bool,
    /// Where a press made mid-turn asked to go: taken up when the turn ends.
    pub queued: Option<usize>,
    /// When 02 landed, for the light to go over its foil sticker.
    pub sweep: Option<f64>,
    /// The pointer holding a light over the sticker on 02.
    pub glow: Option<Glow>,
    /// How IRIS is cut on page 3 (None: as it starts, `glitter::first_cut`).
    pub cut: Option<Cut>,
    /// IRIS being cut anew: its stickers slapping down.
    pub swap: Option<Swap>,
    /// How many times it's been cut anew (for which way it goes next), and the letter the last
    /// one-at-a-time cut took.
    pub cuts: u32,
    pub last_one: Option<usize>,
    /// When the next letter is cut anew on its own, while 02 lies open (0: not waiting).
    pub next_auto: f64,
    /// Whether the active turn has drawn its first frame yet (lets a slow first bake re-base `at`).
    pub turn_drawn: bool,
}

use super::glitter::Cut;

/// IRIS being cut anew: since when, from what, to what.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Swap {
    pub at: f64,
    pub from: Cut,
    pub to: Cut,
}

/// After 02 lands, how long before a letter is first cut anew on its own (the light has gone
/// over by then); after that, how long between one and the next.
const AUTO_FIRST: f64 = 3.0;
const AUTO_EVERY: f64 = 2.6;

/// The pointer's light over the stickers: where (on page 3, points), since when,
/// and when the pointer left (it fades out then).
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Glow {
    pub x: f32,
    pub y: f32,
    pub since: f64,
    pub left: Option<f64>,
}

/// How long the pointer's light takes to come up, and to go when the pointer leaves.
const GLOW_IN: f64 = 0.22;
const GLOW_OUT: f64 = 0.5;

impl Book {
    /// Turns to `to`, at once when `instant`. The flap stays out through a turn between the
    /// spreads (it goes over with its page); closing the book folds it in first, then the cover
    /// swings shut.
    pub fn go(&mut self, to: usize, now: f64, instant: bool) {
        self.settle(now);
        let to = to.min(LAST);
        if self.turn.is_some() {
            // Mid-turn: remember the press and go when this turn lands.
            self.queued = (to != self.view).then_some(to);
            return;
        }
        if to == self.view {
            return;
        }
        self.sweep = None;
        self.glow = None;
        self.swap = None;
        self.next_auto = 0.0;
        if instant {
            if to == 0 {
                self.flap = false;
            }
            self.fold = None;
            self.view = to;
            return;
        }
        // A fold still playing finishes before the page goes.
        let mut at = self.fold.map_or(now, |f| (f + self.fold_takes()).max(now));
        if to == 0 && self.flap {
            self.flap = false;
            self.quick = true;
            self.fold = Some(at);
            // On 01 the cover sets off while the flap is still folding onto the page; on 02 it
            // tucks in under the page first.
            at += if self.view == FLAP_VIEW { CLOSE_FOLD * 0.5 } else { CLOSE_FOLD };
        }
        self.turn = Some(Turn { from: self.view, to, at });
        self.turn_drawn = false;
        self.view = to;
    }
    pub fn next(&mut self, now: f64, instant: bool) {
        if self.view < LAST {
            self.go(self.view + 1, now, instant);
        }
    }
    pub fn prev(&mut self, now: f64, instant: bool) {
        if self.view > 0 {
            self.go(self.view - 1, now, instant);
        }
    }
    pub fn close(&mut self, now: f64, instant: bool) {
        self.go(0, now, instant);
    }
    pub fn tab(&mut self, tab: usize, now: f64, instant: bool) {
        self.go(TABS[tab.min(TABS.len() - 1)].1, now, instant);
    }
    /// Folds the flap out or back: only on 01, and not while a page turns or it's folding.
    pub fn toggle_flap(&mut self, now: f64, instant: bool) {
        self.settle(now);
        if !HAS_FLAP || self.view != FLAP_VIEW || self.turn.is_some() || self.fold.is_some() {
            return;
        }
        self.flap = !self.flap;
        self.quick = false;
        self.fold = (!instant).then_some(now);
    }
    /// What a key does: → and ← turn while it's open (→ opens it closed), Esc closes it.
    /// Whether the key was the journal's.
    pub fn key(&mut self, key: &str, now: f64, instant: bool) -> bool {
        match key {
            "right" => {
                let had = self.view < LAST;
                self.next(now, instant);
                had
            }
            "left" if self.view > 0 => {
                self.prev(now, instant);
                true
            }
            "escape" if self.view > 0 => {
                self.close(now, instant);
                true
            }
            _ => false,
        }
    }
    /// Lets go of a turn or fold that's done.
    pub fn settle(&mut self, now: f64) {
        if self.fold.is_some_and(|f| now - f >= self.fold_takes()) {
            self.fold = None;
        }
        if self.sweep.is_some_and(|w| now - w >= SWEEP_DELAY + SWEEP) {
            self.sweep = None;
        }
        if self.glow.is_some_and(|g| g.left.is_some_and(|l| now - l >= GLOW_OUT)) {
            self.glow = None;
        }
        if let Some(w) = self.swap.filter(|w| now - w.at >= super::glitter::swap_takes(w.from, w.to)) {
            self.swap = None;
            if self.view == LAST {
                self.next_auto = w.at + super::glitter::swap_takes(w.from, w.to) + AUTO_EVERY;
            }
        }
        if let Some(t) = self.turn.filter(|t| now - t.at >= t.takes()) {
            self.turn = None;
            if t.to == LAST {
                self.sweep = Some(t.at + t.takes());
                self.next_auto = t.at + t.takes() + AUTO_FIRST;
            }
            if let Some(to) = self.queued.take() {
                self.go(to, now, false);
            }
        }
    }
    /// How long the flap's fold takes.
    fn fold_takes(&self) -> f64 {
        if self.quick { CLOSE_FOLD } else { FOLD }
    }
    /// The turn under way, and how far through it is (0 → 1).
    pub fn turning(&self, now: f64) -> Option<(Turn, f32)> {
        self.turn.filter(|t| now >= t.at && now - t.at < t.takes()).map(|t| (t, ((now - t.at) / t.takes()).clamp(0.0, 1.0) as f32))
    }
    /// The view the book still lies open at: where a turn waiting on the flap starts from.
    pub fn shown(&self, now: f64) -> usize {
        self.turn.filter(|t| now < t.at).map_or(self.view, |t| t.from)
    }
    /// How far the flap is out (0 folded on the page, 1 out past it).
    pub fn flap_out(&self, now: f64) -> f32 {
        let p = self.fold.map_or(1.0, |f| ((now - f) / self.fold_takes()).clamp(0.0, 1.0) as f32);
        let p = swing(p);
        if self.flap { p } else { 1.0 - p }.max(0.0)
    }
    /// A turn or fold that no frame has yet drawn finished (`settle` lets go of it).
    pub fn unsettled(&self) -> bool {
        self.turn.is_some() || self.fold.is_some() || self.sweep.is_some() || self.swap.is_some() || self.glow.is_some_and(|g| g.left.is_some())
    }
    /// The pointer at (`x`, `y`) on page 3, on 02 with nothing moving: it holds
    /// the light there. Off the sticker, the light goes. Returns whether `glow` changed.
    pub fn point(&mut self, x: f32, y: f32, now: f64) -> bool {
        if self.view != LAST || self.turn.is_some() {
            return false;
        }
        let prev = self.glow;
        if !super::glitter::near(x, y) {
            self.unpoint(now);
            return self.glow != prev;
        }
        let since = match self.glow {
            Some(g) if g.left.is_none() => g.since,
            // Coming back while it fades: up again from where it had faded to.
            Some(_) => now - GLOW_IN * self.glow_k(now) as f64,
            None => now,
        };
        self.glow = Some(Glow { x, y, since, left: None });
        self.glow != prev
    }
    /// The pointer left the sticker: its light fades.
    pub fn unpoint(&mut self, now: f64) {
        if let Some(g) = self.glow.as_mut().filter(|g| g.left.is_none()) {
            // Fading from as bright as it had come up.
            let k = ((now - g.since) / GLOW_IN).clamp(0.0, 1.0);
            g.left = Some(now - GLOW_OUT * (1.0 - k));
        }
    }
    /// A click on page 3 at (`x`, `y`): on a sticker it cuts IRIS again, anywhere else it turns
    /// back a page.
    pub fn press_back(&mut self, at: Option<(f32, f32)>, now: f64, instant: bool) {
        let on = self.view == LAST && self.turn.is_none() && at.is_some_and(|(x, y)| super::glitter::on_sticker(self.cut(), x, y));
        if on {
            self.cuts += 1;
            let to = super::glitter::recut_all(self.cut(), self.cuts);
            self.recut(to, now, instant);
        } else {
            self.prev(now, instant);
        }
    }
    /// How IRIS is cut now (where a cut under way is going).
    pub fn cut(&self) -> Cut {
        self.cut.unwrap_or_else(super::glitter::first_cut)
    }
    /// Cuts IRIS as `to`: its new stickers slap down (at once when `instant`).
    fn recut(&mut self, to: Cut, now: f64, instant: bool) {
        let from = self.cut();
        self.cut = Some(to);
        self.swap = (!instant && from != to).then_some(Swap { at: now, from, to });
        self.next_auto = 0.0;
    }
    /// A letter cut anew on its own when it's time: on 02 with nothing moving and the pointer
    /// not resting on the stickers (it waits for it to leave). Never when `instant` (Reduce
    /// Motion, snapshots, checks).
    pub fn tick(&mut self, now: f64, instant: bool) {
        if instant {
            self.next_auto = 0.0;
            return;
        }
        if self.view != LAST || self.turn.is_some() || self.swap.is_some() || self.next_auto <= 0.0 || now < self.next_auto {
            return;
        }
        if self.glow.is_some_and(|g| g.left.is_none()) {
            self.next_auto = now + 1.0;
            return;
        }
        self.cuts += 1;
        let (to, k) = super::glitter::recut_one(self.cut(), self.cuts, self.last_one);
        self.last_one = Some(k);
        self.recut(to, now, false);
    }
    /// How long until a letter is next cut on its own (None: nothing waiting).
    pub fn wake_in(&self, now: f64) -> Option<f64> {
        (self.view == LAST && self.turn.is_none() && self.swap.is_none() && self.next_auto > 0.0).then(|| (self.next_auto - now).max(0.0))
    }
    /// How strong the pointer's light is (0 → 1).
    pub fn glow_k(&self, now: f64) -> f32 {
        let Some(g) = self.glow else { return 0.0 };
        let up = ease(((now - g.since) / GLOW_IN).clamp(0.0, 1.0) as f32);
        match g.left {
            Some(l) => up * (1.0 - ease(((now - l) / GLOW_OUT).clamp(0.0, 1.0) as f32)),
            None => up,
        }
    }
    /// The pointer's light still coming up (frames wanted while it does).
    pub fn glow_rising(&self, now: f64) -> bool {
        self.glow.is_some_and(|g| g.left.is_none() && now - g.since < GLOW_IN)
    }
    /// How far the light has gone over the sticker (None when it isn't going over).
    pub fn sweep_at(&self, now: f64) -> Option<f32> {
        let p = (now - self.sweep? - SWEEP_DELAY) / SWEEP;
        (0.0..1.0).contains(&p).then_some(p as f32)
    }
    /// Whether the clock says a turn or fold is still playing.
    #[cfg(test)]
    pub fn moving(&self, now: f64) -> bool {
        self.turning(now).is_some() || self.fold.is_some_and(|f| now - f < self.fold_takes())
    }
}

/// A flick of the flap: off quickly, landing softly.
fn swing(p: f32) -> f32 {
    let p = p.clamp(0.0, 1.0);
    0.6 * (1.0 - (1.0 - p).powi(3)) + 0.4 * ease(p)
}

/// Ease in and out (a page swings, it doesn't snap).
fn ease(p: f32) -> f32 {
    let p = p.clamp(0.0, 1.0);
    0.5 - 0.5 * (p * PI).cos()
}

/// Where the spine is at `view` with the flap `out`: the closed book's cover sits in the middle,
/// the open book's spine does, and it slides over to make room for the flap: left on 01, where
/// it opens out of the right page; right on 02, where it sticks out past the left.
pub fn spine_x(view: usize, out: f32) -> f32 {
    match view {
        0 => (SW - LW) / 2.0,
        FLAP_VIEW => SW / 2.0 - out * FW / 2.0,
        _ => SW / 2.0 + out * FW / 2.0,
    }
}

// MARK: - The live state

thread_local! {
    static BOOK: RefCell<Book> = RefCell::new(Book::default());
    /// How IRIS is stuck on page 3 this frame (None: the page bare while its stickers are cut
    /// anew over it). `Leaf::key` and `page` read it.
    static STUCK: std::cell::Cell<Option<Cut>> = const { std::cell::Cell::new(Some(super::glitter::PICK)) };
}

/// How IRIS is stuck on page 3 as it's drawn.
fn stuck() -> Option<Cut> {
    STUCK.with(|c| c.get())
}

/// Page 3's name in the caches.
fn stuck_key() -> String {
    match stuck() {
        Some(c) => format!("{}-{}-{}-{}", c[0], c[1], c[2], c[3]),
        None => "bare".into(),
    }
}

fn clock() -> f64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    EPOCH.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// A page of Settings turned: About opens closed again.
pub fn reset() {
    BOOK.with(|b| *b.borrow_mut() = Book::default());
    super::glitter::clear_shine_memo();
}

/// Snapshots: the journal shown at `view`, the flap out or not, still.
#[cfg(feature = "tooling")]
pub fn show(view: usize, flap: bool) {
    FROZEN.with(|f| f.set(None));
    BOOK.with(|b| *b.borrow_mut() = Book { view: view.min(LAST), flap: HAS_FLAP && flap && view >= FLAP_VIEW, ..Book::default() });
}

#[cfg(feature = "tooling")]
thread_local! {
    static FROZEN: std::cell::Cell<Option<(Turn, f32)>> = const { std::cell::Cell::new(None) };
}

/// Snapshots: the flap caught `p` of the way through folding out (`opening`) or in, at `view`.
#[cfg(feature = "tooling")]
pub fn show_fold(view: usize, p: f32, opening: bool) {
    FROZEN.with(|f| f.set(None));
    let at = clock() - p.clamp(0.0, 0.999) as f64 * FOLD;
    BOOK.with(|b| *b.borrow_mut() = Book { view: view.clamp(1, LAST), flap: opening, fold: Some(at), ..Book::default() });
}

/// Snapshots: 02 with the light `p` of the way over its sticker.
#[cfg(feature = "tooling")]
pub fn show_sweep(p: f32) {
    FROZEN.with(|f| f.set(None));
    let at = clock() - SWEEP_DELAY - p.clamp(0.0, 0.999) as f64 * SWEEP;
    BOOK.with(|b| *b.borrow_mut() = Book { view: LAST, sweep: Some(at), ..Book::default() });
}

/// Snapshots: 02 with the pointer holding the light at (`x`, `y`) of the sticker's width and
/// height.
#[cfg(feature = "tooling")]
pub fn show_shine(x: f32, y: f32) {
    FROZEN.with(|f| f.set(None));
    let (bx, by, bw, bh) = super::glitter::BOX;
    let g = Glow { x: bx + x * bw, y: by + y * bh, since: clock() - 10.0, left: None };
    BOOK.with(|b| *b.borrow_mut() = Book { view: LAST, glow: Some(g), ..Book::default() });
}

/// Snapshots: 02 with IRIS cut its `n`th way.
#[cfg(feature = "tooling")]
pub fn show_roll(n: u32) {
    FROZEN.with(|f| f.set(None));
    let mut cut = super::glitter::first_cut();
    for k in 1..=n {
        cut = super::glitter::recut_all(cut, k);
    }
    BOOK.with(|b| *b.borrow_mut() = Book { view: LAST, cut: Some(cut), ..Book::default() });
}

/// Snapshots: 02 `p` of the way through IRIS being cut anew by a click.
#[cfg(feature = "tooling")]
pub fn show_swap(p: f32) {
    FROZEN.with(|f| f.set(None));
    let from = super::glitter::first_cut();
    let to = super::glitter::recut_all(from, 1);
    let at = clock() - super::glitter::swap_takes(from, to) * p.clamp(0.0, 1.0) as f64;
    BOOK.with(|b| *b.borrow_mut() = Book { view: LAST, cut: Some(to), swap: Some(Swap { at, from, to }), ..Book::default() });
}

/// How long until the journal next wants a frame on its own (a letter cut anew), when nothing
/// is moving.
pub fn wake_in() -> Option<f64> {
    BOOK.with(|b| b.borrow().wake_in(clock()))
}

/// Snapshots: the journal caught `p` of the way through turning from `from` to `to`.
#[cfg(feature = "tooling")]
pub fn show_turn(from: usize, to: usize, p: f32, flap: bool) {
    show(to, flap && from > 0 && to > 0);
    FROZEN.with(|f| f.set(Some((Turn { from: from.min(LAST), to: to.min(LAST), at: 0.0 }, p.clamp(0.0, 1.0)))));
}

fn frozen() -> Option<(Turn, f32)> {
    #[cfg(feature = "tooling")]
    return FROZEN.with(|f| f.get());
    #[cfg(not(feature = "tooling"))]
    None
}

/// Whether a page or the flap is moving (Settings asks for frames while it is). True until a
/// frame has drawn it settled: stopping on the clock alone could leave the last picture half
/// turned, with nothing to click until something else redraws it.
pub fn is_moving() -> bool {
    BOOK.with(|b| {
        let b = b.borrow();
        b.unsettled() || b.glow_rising(clock())
    })
}

/// Settings' keys while About is up: ← → turn, Esc closes. True when it was the journal's.
pub fn key(key: &str, instant: bool) -> bool {
    BOOK.with(|b| b.borrow_mut().key(key, clock(), instant))
}

fn with_book(f: impl Fn(&mut Book, f64, bool) + 'static, instant: bool) -> crate::interact::Act {
    crate::interact::act(move |_, _| BOOK.with(|b| f(&mut b.borrow_mut(), clock(), instant)))
}

// MARK: - The stage

/// The journal on its mat, `w` points wide (at most the stage close up; narrower, drawn
/// smaller). Its pictures are drawn for the size they're shown at.
pub fn stage(w: f32, s: f32) -> AnyElement {
    let k = (w / (SW * CLOSE_UP)).clamp(0.5, 1.0) * CLOSE_UP;
    let outer = zoom();
    with_zoom(outer * k, || stage_at(s * CLOSE_UP)).into_any_element()
}

fn stage_at(s: f32) -> gpui::Stateful<Div> {
    let live = crate::interact::get().filter(|l| l.view.is_some());
    let instant = live.as_ref().is_none_or(|l| l.reduce_motion)
        || crate::driven::on()
        || crate::app::with_settings(|st| st.light_mode_active());
    let now = clock();
    let book = BOOK.with(|b| {
        let mut b = b.borrow_mut();
        b.settle(now);
        b.tick(now, instant);
        *b
    });
    STUCK.with(|c| c.set(if book.swap.is_some() { None } else { Some(book.cut()) }));
    let turning = frozen().or_else(|| book.turning(now));
    let out = book.flap_out(now);
    // The view lying open (a turn waiting on the flap hasn't left it yet).
    let shown = if frozen().is_some() { book.view } else { book.shown(now) };
    // The flap out and going over with its page.
    let riding = turning.is_some_and(|(t, _)| t.from > 0 && t.to > 0) && book.flap;
    let spine = match turning {
        Some((t, p)) => {
            let f = riding as u8 as f32;
            let a = spine_x(t.from, if riding { 1.0 } else { out });
            let b = spine_x(t.to, f);
            a + (b - a) * ease(p)
        }
        None => spine_x(shown, out),
    };
    // How far the flap reaches out past the page's edge (0 folded or tucked in, FW out flat).
    let flap_theta = |view: usize| if view == FLAP_VIEW { PI * (1.0 - out) } else { PI / 2.0 * (1.0 + out) };
    // Which view the flap is drawn on: the one lying open, or 01's page under the cover as it
    // opens or shuts (none while a page goes over: it rides the page then).
    let flap_at = match turning {
        None => shown,
        Some((t, _)) if (t.from == 0 || t.to == 0) && spread(t.from.max(t.to)).1 == Leaf::WantR => FLAP_VIEW,
        Some(_) => 0,
    };
    let reach = match flap_at {
        0 => 0.0,
        FLAP_VIEW => (FW * flap_theta(flap_at).cos()).max(0.0),
        _ => (-FW * flap_theta(flap_at).cos()).max(0.0),
    };
    let mut st = sized(SW, SH).child(at(printed(SW, SH, &mat(s)), 0.0, 0.0));
    // Under the book: the postcard and the coffee ticket, tucked in its right side.
    st = st.child(at(printed(112.0, 74.0, &postcard(s)), spine + 74.0, BOOK_Y - 26.0));
    st = st.child(at(printed(78.0, 36.0, &ticket(s)), spine + 22.0, BOOK_Y + LH - 18.0));
    // The book's shadow on the mat.
    let (left_edge, right_edge) = match turning {
        Some((t, p)) => {
            let opened = |v: usize| if v == 0 { 0.0 } else { 1.0 };
            let k = opened(t.from) + (opened(t.to) - opened(t.from)) * ease(p);
            (spine - LW * k, spine + LW + if flap_at == FLAP_VIEW { reach } else { 0.0 })
        }
        None if shown == 0 => (spine, spine + LW),
        None if shown == FLAP_VIEW => (spine - LW, spine + LW + reach),
        None => (spine - LW - reach, spine + LW),
    };
    let (left_edge, right_edge) = match turning {
        Some((t, p)) if riding => {
            let k = if t.to > t.from { ease(p) } else { 1.0 - ease(p) };
            (left_edge - FW * k, right_edge + FW * (1.0 - k))
        }
        _ => (left_edge, right_edge),
    };
    st = st.child(at(printed(right_edge - left_edge + 40.0, LH + 40.0, &shadow(s)), left_edge - 20.0, BOOK_Y - 12.0));
    // The book's thickness under its boards: the pages' edges and the back boards.
    // Closed, all of it under the cover; open, shared between the two sides, moving across
    // with each turn. Opening, the left side's depth only comes as the cover lands on it.
    let side = |v: usize, left: bool| thickness(v).into_iter().find(|t| t.0 == left).map_or(0.0, |t| t.1);
    let (kl, kr) = match turning {
        Some((t, p)) => {
            let e = ease(p);
            let mut kl = side(t.from, true) + (side(t.to, true) - side(t.from, true)) * e;
            if t.from == 0 || t.to == 0 {
                // The cover is the left side: its depth is there only while it lies open.
                let open_k = if t.to == 0 { 1.0 - p } else { p };
                kl = if open_k > 0.9 { side(t.from.max(t.to), true) * (open_k - 0.9) / 0.1 } else { 0.0 };
            }
            (kl, side(t.from, false) + (side(t.to, false) - side(t.from, false)) * e)
        }
        None => (side(shown, true), side(shown, false)),
    };
    if kl >= 0.05 {
        st = st.child(at(printed(LW + 2.0 * BX, LH + BY, &block(true, kl.max(0.1), s)), spine - LW - BX, BOOK_Y));
    }
    if kr >= 0.05 {
        st = st.child(at(printed(LW + 2.0 * BX, LH + BY, &block(false, kr, s)), spine - BX, BOOK_Y));
    }
    // The book: what lies still, then the turning leaf.
    let mut in_air = None;
    match turning {
        Some((t, p)) => {
            let (fl, fr) = spread(t.from);
            let (tl, tr) = spread(t.to);
            let forward = t.to > t.from;
            let (under_l, under_r) = if forward { (fl, tr) } else { (tl, fr) };
            if let Some(l) = under_l {
                st = st.child(at(printed(LW, LH, &slot(l, s)), spine - LW, BOOK_Y));
            }
            st = st.child(at(printed(LW, LH, &slot(under_r, s)), spine, BOOK_Y));
            // The flap stays on its page while the cover swings over it (folding in, closing).
            if flap_at == FLAP_VIEW && under_r == Leaf::WantR {
                if let Some(el) = flap_el(FLAP_VIEW, out, book.flap, spine, flap_theta(FLAP_VIEW), s) {
                    st = st.child(el);
                }
            }
            // The leaf lifting over: the cover whole, as a stiff board; inside, just the page.
            let theta = if forward { PI * ease(p) } else { PI * (1.0 - ease(p)) };
            let lift = (PI * p).sin();
            let cover_turn = t.from == 0 || t.to == 0;
            let skipped = t.from.abs_diff(t.to) as f32;
            let leaf = if cover_turn {
                // Its inside is the left side it opens onto, or shuts from.
                let inside = if forward { tl } else { fl }.unwrap_or(Leaf::WantL);
                Lifted { front: slot_px(Leaf::Cover, s), back: slot_px(inside, s), w: LW, h: LH, top: BOOK_Y, thick: 4.0, edge: (22, 30, 74), bend: 0.12 * lift }
            } else {
                let (front, back) = if forward { (fr, tl.unwrap_or(Leaf::WantL)) } else { (tr, fl.unwrap_or(Leaf::WantL)) };
                // With the flap out, it goes over too: one long leaf, page and flap.
                let (front, back, w) = if riding { (flap_leaf_px(true, s), flap_leaf_px(false, s), PW + FW) } else { (face_px(front, s), face_px(back, s), PW) };
                Lifted {
                    front,
                    back,
                    w,
                    h: PH,
                    top: BOOK_Y + M,
                    thick: 0.7 + 0.8 * (skipped - 1.0),
                    edge: (236, 228, 212),
                    // The free edge trails as the page is lifted from the spine.
                    bend: if forward { -0.55 } else { 0.55 } * lift,
                }
            };
            if let Some((img, x, y, w, h)) = lifted(&leaf, spine, theta, s) {
                st = st.child(at(printed(w, h, &img), x, y));
            }
            in_air = Some((t, leaf.w, theta, leaf.bend));
        }
        None => {
            let (l, r) = spread(shown);
            if let Some(l) = l {
                st = st.child(at(printed(LW, LH, &slot(l, s)), spine - LW, BOOK_Y));
            }
            st = st.child(at(printed(LW, LH, &slot(r, s)), spine, BOOK_Y));
        }
    }
    // The flap, hinged at the right page's edge: on 01 folded over the page or swung out past
    // it; on 02 (its page turned over) out past the left page, or tucking in under it.
    let hinge = spine + PW;
    if turning.is_none() && shown > 0 {
        if let Some(el) = flap_el(shown, out, book.flap, spine, flap_theta(shown), s) {
            st = st.child(el);
        }
    }
    // The tabs, where the view (or the one it's turning to) has them.
    // The tabs ride on the pages: they cross to the other side as the leaf goes over, never
    // vanishing for the turn.
    let tab_view = turning.map_or(shown, |(t, p)| if p < 0.5 { t.from } else { t.to });
    // On the fore-edge, or on the flap's outer edge while it's out past it.
    let right_edge_tabs = if flap_at == FLAP_VIEW { (hinge + M - 2.0).max(hinge + reach) } else { spine + LW - 2.0 };
    let board_left = spine - LW - TW + 2.0;
    let left_edge_tabs = match turning {
        None if shown > FLAP_VIEW => board_left.min(spine - PW - reach - TW),
        Some((t, p)) if riding => {
            let k = if t.to > t.from { ease(p) } else { 1.0 - ease(p) };
            board_left + (spine - PW - FW - TW - board_left) * k
        }
        _ => board_left,
    };
    let mut y = BOOK_Y + M + 12.0;
    for (i, &(label, _, _, h)) in TABS.iter().enumerate() {
        let right = tab_on_right(i, tab_view);
        let chosen = section(tab_view) == Some(i);
        // A tab crossing sides is stuck to the leaf in the air: it goes over with it.
        let crossing = in_air.filter(|(t, ..)| tab_on_right(i, t.from) != tab_on_right(i, t.to));
        if let Some((_, w, theta, bend)) = crossing {
            let root = if riding { PW + FW } else { LW - 2.0 };
            let (tx, ty, tw, th, right) = riding_tab(w, theta, bend, spine, y, h, root);
            if tw > 0.5 {
                st = st.child(at(printed(tw, th, &tab_img(i, label, h, right, chosen, s)), tx, ty));
            }
        } else {
            let x = if right { right_edge_tabs } else { left_edge_tabs };
            st = st.child(at(tab_el(i, label, h, right, chosen, live.as_ref(), instant, s), x, y));
        }
        y += h + 6.0;
    }
    // The light on the sticker: going over it as 02 lands, or held there by the pointer.
    if turning.is_none() && shown == LAST {
        let lit = if DRAWN_STICKER {
            book.sweep_at(now).and_then(|p| drawn_sheen_sweep(p, s))
        } else {
            let landing = book.sweep_at(now).map(super::glitter::landing_light);
            let held = book.glow.map(|g| super::glitter::pointer_light(g.x, g.y, book.glow_k(now)));
            // The pointer's light wins once it's up; the landing one fades under it.
            match (landing, held) {
                (Some(a), Some(b)) if b.k > a.k => Some(b),
                (Some(a), _) => Some(a),
                (None, b) => b,
            }
            .and_then(|l| super::glitter::shine(l, s, book.cut()))
        };
        // IRIS being cut anew: its stickers slapping down over the bare page.
        let lit = match book.swap {
            Some(w) if !DRAWN_STICKER => super::glitter::swap_frame(w.from, w.to, (now - w.at) as f32, s),
            _ => lit,
        };
        if let Some((img, x, y, w, h)) = lit {
            st = st.child(at(printed(w, h, &img), spine - LW + M + x, BOOK_Y + M + y));
        }
    }
    // Leaf shadows from a window, over everything.
    st = st.child(at(printed(SW, SH, &leaves(s)), 0.0, 0.0));
    // What the pointer can do (live only).
    if let Some(live) = &live {
        let still = turning.is_none() && book.turn.is_none();
        if book.view == 0 && still {
            st = st.child(at(hit(live, "journal-open", LW, LH, "Open the journal", with_book(|b, n, i| b.go(1, n, i), instant)), spine, BOOK_Y));
            st = st.child(at(open_me(s), spine + LW + TW + 10.0, BOOK_Y + 118.0));
        } else if still {
            // GPUI hands a click to every hit area under the pointer, so these never overlap the tabs
            // (2pt over the edges) or 01's flap: a click on "open me" would turn the page as well.
            st = st.child(at(back_hit(live, book.view, spine, instant), spine - LW + 2.0, BOOK_Y));
            if book.view < LAST {
                let w = if !HAS_FLAP || book.view != FLAP_VIEW { LW - 2.0 } else if book.flap { PW } else { PW - FW };
                st = st.child(at(hit(live, "journal-next", w, LH, "Turn to the next page", with_book(|b, n, i| b.next(n, i), instant)), spine, BOOK_Y));
            }
            if book.view == LAST {
                st = st.child(at(repo_link(live, s), spine + want::LINK.0, BOOK_Y + M + want::LINK.1));
            }
            if book.view > FLAP_VIEW && book.flap {
                // The flap out past the left page: it turns back to its own page.
                st = st.child(at(hit(live, "journal-flap", FW - 6.0, PH, "Turn back to the flap", with_book(|b, n, i| b.prev(n, i), instant)), spine - PW - FW, BOOK_Y + M));
            }
            if HAS_FLAP && book.view == FLAP_VIEW {
                let (fx, label) = if book.flap { (hinge, "Fold the flap back") } else { (hinge - FW, "Open the flap: it had to be") };
                st = st.child(at(hit(live, "journal-flap", FW, PH, label, with_book(|b, n, i| b.toggle_flap(n, i), instant)), fx, BOOK_Y + M));
            }
        }
        if book.view > 0 {
            // The button at its usual size, not close up.
            let (b, _) = with_zoom(zoom() / CLOSE_UP, || crate::controls::secondary("Close the journal", false, 26.0, true, s / CLOSE_UP, with_book(|b, n, i| b.close(n, i), instant)));
            st = st.child(at(b, 8.0, 8.0));
        }
        if turning.is_none() && shown < LAST {
            prewarm_next(shown, s);
        }
    }
    // If a turn's very first frame spent noticeable time baking pages, re-base `turn.at` so the
    // animation starts smoothly from the beginning instead of skipping halfway through.
    if frozen().is_none() && book.turn.is_some_and(|t| !book.turn_drawn && now >= t.at) {
        let elapsed = clock() - now;
        BOOK.with(|b| {
            let mut b = b.borrow_mut();
            if !b.turn_drawn {
                if let Some(t) = b.turn.as_mut() {
                    if elapsed > 0.025 {
                        t.at += elapsed;
                    }
                }
                b.turn_drawn = true;
            }
        });
    }
    st.id("settings-journal").role(Role::Group).aria_label(spoken(book.view, book.flap))
}

/// The flap at `view` (01: on the right page; 02: out past the left one), `out` of the way open,
/// swinging toward `opening`, its angle `theta`. None when it's tucked away.
fn flap_el(view: usize, out: f32, opening: bool, spine: f32, theta: f32, s: f32) -> Option<Div> {
    if !HAS_FLAP {
        return None;
    }
    let hinge = spine + PW;
    if out >= 1.0 {
        let (img, x) = if view == FLAP_VIEW { (flap_inside(s), hinge) } else { (flap_turned(s), spine - PW - FW) };
        return Some(at(printed(FW, PH, &img), x, BOOK_Y + M));
    }
    if out <= 0.0 {
        return (view == FLAP_VIEW).then(|| at(printed(FW, PH, &flap_front(s)), hinge - FW, BOOK_Y + M));
    }
    // Swinging: a stiff card that still gives a little, its free edge trailing.
    let root = if view == FLAP_VIEW { hinge } else { spine - PW };
    let lift = (PI * out).sin();
    let trail = if opening { 0.32 } else { -0.32 } * if view == FLAP_VIEW { 1.0 } else { -1.0 };
    let back = if view == FLAP_VIEW { flap_px(false, s) } else { flap_turned_px(s) };
    let leaf = Lifted { front: flap_px(true, s), back, w: FW, h: PH, top: BOOK_Y + M, thick: 1.2, edge: (40, 30, 26), bend: trail * lift };
    lifted(&leaf, root, theta, s).map(|(img, x, y, w, h)| at(printed(w, h, &img), x, y))
}

/// How much of the book's depth shows under each side at `view`: all of it under the closed
/// cover. Open at 01, the left side is the cover alone (its board, page 1 pasted inside it): no
/// pages under it. Each leaf turned after that adds a little under the left and takes it from
/// the right.
pub fn thickness(view: usize) -> Vec<(bool, f32)> {
    if view == 0 {
        return vec![(false, 1.0)];
    }
    let leaves = (view - 1) as f32;
    vec![(true, 0.15 * leaves), (false, 0.8 - 0.1 * leaves)]
}

/// A transparent button over part of the stage.
fn hit(live: &crate::interact::Live, id: &str, w: f32, h: f32, label: &'static str, act: crate::interact::Act) -> gpui::Stateful<Div> {
    crate::interact::pressable(live, id, w, h, 1.0, Some(act), |_| div().into_any_element())
        .cursor_pointer().role(Role::Button).aria_label(label)
}

/// The link on the maker's page, live: a click opens Iris's code on GitHub. Under the pointer
/// its pink glitter catches the light.
fn repo_link(live: &crate::interact::Live, s: f32) -> gpui::Stateful<Div> {
    let (lx, ly, w, h) = want::LINK;
    let act = crate::interact::act(|_, _| crate::controls::open_url(want::REPO));
    crate::interact::pressable(live, "journal-repo", w, h, 0.97, Some(act), move |hover| {
        if hover <= 0.01 {
            return div().into_any_element();
        }
        sized(w, h).overflow_hidden().opacity(hover).child(at(printed(PW, PH, &pink_link(s, true)), -lx, -ly)).into_any_element()
    })
    .cursor_pointer()
    .role(Role::Link)
    .aria_label("Open Iris's code on GitHub")
}

/// The maker's link alone in pink glitter, page sized (`lit`: catching the light).
fn pink_link_px(s: f32, lit: bool) -> std::rc::Rc<Pixmap> {
    raw(format!("pink-link-{lit}-{s}"), || {
        let mut sh = Sheet::new(Plate { w: PW, h: PH, scale: s }, 0.0, 0.0, 0.0);
        want::link(&mut sh);
        silver::pink(&mut sh.pm, s, lit);
        sh.pm
    })
}

/// `pink_link_px`, to show.
fn pink_link(s: f32, lit: bool) -> Img {
    picture(&format!("journal-pink-link-{lit}"), PW, PH, s, |sh| sh.pm = (*pink_link_px(s, lit)).clone())
}

/// The left page, live: a click turns back a page. On 02 it also hears the pointer, which holds
/// a light over the sticker (never under Reduce Motion).
fn back_hit(live: &crate::interact::Live, view: usize, spine: f32, instant: bool) -> gpui::Stateful<Div> {
    let (w, h) = (LW - 2.0, LH);
    // On 02 a click on the stickers cuts IRIS again; anywhere else on the page it turns back.
    let act = crate::interact::act(move |_, _| {
        let at = PRESS_AT.with(|p| p.take());
        BOOK.with(|b| b.borrow_mut().press_back(at, clock(), instant))
    });
    let lights = view == LAST && !instant && !DRAWN_STICKER;
    let also: Option<std::rc::Rc<dyn Fn(bool, &mut gpui::App)>> = lights.then(|| {
        let l = live.clone();
        std::rc::Rc::new(move |on: bool, cx: &mut gpui::App| {
            if !on {
                BOOK.with(|b| b.borrow_mut().unpoint(clock()));
                l.notify(cx);
            }
        }) as std::rc::Rc<dyn Fn(bool, &mut gpui::App)>
    });
    let mut el = crate::interact::pressable_hearing(live, "journal-back", w, h, 1.0, Some(act), also, |_| div().into_any_element())
        .cursor_pointer()
        .role(Role::Button)
        .aria_label("Turn back a page");
    if view != LAST || DRAWN_STICKER {
        return el;
    }
    // Where on page 3 (points) a window position is: this hit area's corner is 2pt in from
    // the board's edge, the page M in.
    let anim = live.anim.clone();
    let (ox, oy) = (spine - LW + 2.0 - (spine - LW + M), -M);
    let to_page = move |p: gpui::Point<gpui::Pixels>| -> Option<(f32, f32)> {
        let b = anim.borrow().bounds.get("journal-back").copied()?;
        let (bw, bh) = (f32::from(b.size.width), f32::from(b.size.height));
        if bw <= 0.0 || bh <= 0.0 {
            return None;
        }
        Some((ox + f32::from(p.x - b.origin.x) / bw * w, oy + f32::from(p.y - b.origin.y) / bh * h))
    };
    let at_down = to_page.clone();
    el = el
        .on_mouse_down(gpui::MouseButton::Left, move |e: &gpui::MouseDownEvent, _, _| PRESS_AT.with(|p| p.set(at_down(e.position))))
        .on_mouse_up_out(gpui::MouseButton::Left, |_, _, _| PRESS_AT.with(|p| p.set(None)));
    if lights {
        let l = live.clone();
        el = el.on_mouse_move(move |e: &gpui::MouseMoveEvent, _, cx| {
            let Some((x, y)) = to_page(e.position) else { return };
            if BOOK.with(|bk| bk.borrow_mut().point(x, y, clock())) {
                l.notify(cx);
            }
        });
    }
    el
}

thread_local! {
    /// Where on page 3 the last press on it went down (points), for the click it becomes.
    static PRESS_AT: std::cell::Cell<Option<(f32, f32)>> = const { std::cell::Cell::new(None) };
}

/// A tab, live a button that turns to its section.
#[allow(clippy::too_many_arguments)]
fn tab_el(i: usize, label: &'static str, h: f32, right: bool, chosen: bool, live: Option<&crate::interact::Live>, instant: bool, s: f32) -> AnyElement {
    let img = tab_img(i, label, h, right, chosen, s);
    let name: &'static str = ["Turn to 01, what I wanted", "Turn to 02, so I made iris"][i];
    match live {
        Some(l) => crate::interact::pressable(l, &format!("journal-tab-{i}"), TW, h, 0.96, Some(with_book(move |b, n, ins| b.tab(i, n, ins), instant)), move |_| printed(TW, h, &img))
            .cursor_pointer().role(Role::Button).aria_label(name).into_any_element(),
        None => sized(TW, h).child(at(printed(TW, h, &img), 0.0, 0.0)).into_any_element(),
    }
}

/// "open me" in pencil on the mat, pointing at the closed cover.
fn open_me(s: f32) -> AnyElement {
    let img = picture("journal-open-me", 90.0, 40.0, s, |sh| {
        hand(sh, "open me", 17.0, 30.0, 22.0, CHALK, 0.9);
        let mut b = PathBuilder::new();
        b.move_to(28.0, 16.0);
        b.quad_to(14.0, 12.0, 4.0, 22.0);
        b.move_to(4.0, 22.0);
        b.line_to(5.0, 14.0);
        b.move_to(4.0, 22.0);
        b.line_to(12.0, 22.5);
        stroke(sh, &b.finish().unwrap(), Transform::identity(), 1.3, CHALK, 0.85);
    });
    printed(90.0, 40.0, &img)
}

// MARK: - Inks and drawing helpers

const SKY_INK: Rgb8 = (118, 152, 214);
const SKY_PEN: Rgb8 = (74, 110, 196);
const SUN_INK: Rgb8 = (242, 193, 78);
const TAN_INK: Rgb8 = (195, 156, 122);
const LEATHER: Rgb8 = (46, 66, 148);
const MAT: Rgb8 = (60, 142, 90);
const CHALK: Rgb8 = (236, 244, 232);

fn paint_c(c: Rgb8, a: f32) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(c.0, c.1, c.2, (a.clamp(0.0, 1.0) * 255.0).round() as u8);
    p.anti_alias = true;
    p
}

/// A picture `w`×`h` points, drawn once by `draw` and kept.
fn picture(key: &str, w: f32, h: f32, s: f32, draw: impl FnOnce(&mut Sheet)) -> Img {
    let plate = Plate { w, h, scale: s };
    riso::cached_bgra(key.to_string(), &plate, || {
        let mut sh = Sheet::new(Plate { w, h, scale: s }, 0.0, 0.0, 0.0);
        draw(&mut sh);
        sh.into_bgra()
    })
}

/// A path stroked at `a`, round ends.
fn stroke(sh: &mut Sheet, p: &Path, local: Transform, width: f32, c: Rgb8, a: f32) {
    let st = Stroke { width, line_cap: LineCap::Round, line_join: tiny_skia::LineJoin::Round, ..Default::default() };
    let t = sh.plate.transform().pre_concat(local);
    sh.pm.stroke_path(p, &paint_c(c, a), &st, t, None);
}

/// Ink printed through the riso screen, cut to `p` (never a flat colour).
/// Cropped tightly to `p`'s transformed bounds while keeping the exact plate-origin screen grid.
fn print(sh: &mut Sheet, p: &Path, local: Transform, rgb: Rgb8, seed: i64, alpha: f32) {
    let plate = Plate { w: sh.plate.w, h: sh.plate.h, scale: sh.plate.scale };
    let (pw, ph) = plate.px();
    let tf = plate.transform().pre_concat(local);
    let Some(tp) = p.clone().transform(tf) else { return };
    let b = tp.bounds();
    let x0 = (b.left().floor() as i32 - 1).clamp(0, pw as i32) as u32;
    let y0 = (b.top().floor() as i32 - 1).clamp(0, ph as i32) as u32;
    let x1 = (b.right().ceil() as i32 + 1).clamp(0, pw as i32) as u32;
    let y1 = (b.bottom().ceil() as i32 + 1).clamp(0, ph as i32) as u32;
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let (bw, bh) = (x1 - x0, y1 - y0);
    let Some(mut m) = Mask::new(bw, bh) else { return };
    m.fill_path(p, FillRule::Winding, true, tf.post_translate(-(x0 as f32), -(y0 as f32)));
    let (sw, sh_pt) = ((plate.w as usize).max(1), (plate.h as usize).max(1));
    let sx0 = (((x0 as f32 + 0.5) / pw as f32 * sw as f32) as usize).min(sw - 1);
    let sx1 = ((((x1 - 1) as f32 + 0.5) / pw as f32 * sw as f32) as usize).min(sw - 1) + 1;
    let sy0 = (((y0 as f32 + 0.5) / ph as f32 * sh_pt as f32) as usize).min(sh_pt - 1);
    let sy1 = ((((y1 - 1) as f32 + 0.5) / ph as f32 * sh_pt as f32) as usize).min(sh_pt - 1) + 1;
    let (grid, specks) = riso::ink_screen(rgb);
    let dots = riso::screen_on_rect(sw, sh_pt, rgb, seed, grid, specks, ink::PAPER, sx0, sy0, sx1, sy1);
    let rw = sx1 - sx0;
    let cov = m.data();
    let mut rgba = vec![0u8; (bw * bh * 4) as usize];
    for ly in 0..bh {
        let y = y0 + ly;
        let sy = (((y as f32 + 0.5) / ph as f32 * sh_pt as f32) as usize).min(sh_pt - 1) - sy0;
        let row_dots = sy * rw;
        let row_px = (ly * bw) as usize;
        for lx in 0..bw {
            let c_cov = cov[row_px + lx as usize];
            if c_cov == 0 {
                continue;
            }
            let a = c_cov as f32 / 255.0 * alpha;
            if a <= 0.0 {
                continue;
            }
            let x = x0 + lx;
            let sx = (((x as f32 + 0.5) / pw as f32 * sw as f32) as usize).min(sw - 1) - sx0;
            let c = dots[row_dots + sx];
            let o = (row_px + lx as usize) * 4;
            rgba[o] = c.0;
            rgba[o + 1] = c.1;
            rgba[o + 2] = c.2;
            rgba[o + 3] = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
    let src = pixmap_from(&rgba, bw, bh);
    sh.pm.draw_pixmap(x0 as i32, y0 as i32, src.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Path {
    PathBuilder::from_rect(tiny_skia::Rect::from_xywh(x, y, w.max(0.1), h.max(0.1)).unwrap())
}

fn circle(cx: f32, cy: f32, r: f32) -> Path {
    PathBuilder::from_circle(cx, cy, r.max(0.1)).unwrap()
}

fn fill(sh: &mut Sheet, p: &Path, local: Transform, c: Rgb8, a: f32) {
    sh.fill_at(p, local, c, a);
}

/// Words in Martian Mono (one of Iris's cuts), baseline at `base`.
fn mono(sh: &mut Sheet, s: &str, size: f32, wght: u16, x: f32, base: f32, c: Rgb8, a: f32) {
    if let Some(p) = raster::text_path(martian(size, wght).bytes, size, s, x, base, 0.0) {
        fill(sh, &p, Transform::identity(), c, a);
    }
}

/// Condensed caps (Martian at its narrow width), tracked.
#[allow(clippy::too_many_arguments)]
fn caps(sh: &mut Sheet, s: &str, size: f32, wght: f32, x: f32, base: f32, tracking: f32, c: Rgb8, a: f32) {
    if let Some(p) = martian_path(s, size, wght, 75.0, tracking, x, base) {
        fill(sh, &p, Transform::identity(), c, a);
    }
}

fn caps_w(s: &str, size: f32, wght: f32, tracking: f32) -> f32 {
    martian_w(s, size, wght, 75.0, tracking)
}

/// Iris's own hand (Caveat Brush).
fn hand(sh: &mut Sheet, s: &str, size: f32, x: f32, base: f32, c: Rgb8, a: f32) {
    if let Some(p) = raster::text_path(CAVEAT, size, s, x, base, 0.0) {
        fill(sh, &p, Transform::identity(), c, a);
    }
}

/// Words broken into lines no wider than `w` by `measure`.
fn wrap(s: &str, w: f32, measure: impl Fn(&str) -> f32) -> Vec<String> {
    let mut lines: Vec<String> = vec![];
    let mut cur = String::new();
    for word in s.split(' ') {
        let tried = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
        if measure(&tried) > w && !cur.is_empty() {
            lines.push(std::mem::take(&mut cur));
            cur = word.to_string();
        } else {
            cur = tried;
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

/// A material from a greyscale detail tile (`tile_pt` points across), `base` coloured, as
/// straight RGBA the plate's size.
fn material(plate: &Plate, base: Rgb8, tex: &Gray, tile_pt: f32, k: f32) -> Vec<u8> {
    let (pw, ph) = plate.px();
    let mut out = vec![0u8; (pw * ph * 4) as usize];
    let per = tex.w as f32 / (tile_pt * plate.scale);
    for y in 0..ph {
        let ty = ((y as f32 * per) as u32) % tex.h;
        for x in 0..pw {
            let tx = ((x as f32 * per) as u32) % tex.w;
            let d = (tex.px[(ty * tex.w + tx) as usize] as f32 - 128.0) / 128.0;
            let f = 1.0 + k * d;
            let i = ((y * pw + x) * 4) as usize;
            out[i] = (base.0 as f32 * f).clamp(0.0, 255.0) as u8;
            out[i + 1] = (base.1 as f32 * f).clamp(0.0, 255.0) as u8;
            out[i + 2] = (base.2 as f32 * f).clamp(0.0, 255.0) as u8;
            out[i + 3] = 255;
        }
    }
    out
}

/// Cached embossed leather sheet at block size (`LW + 2*BX` × `LH + BY`) per scale: since the
/// grain function depends only on `(x, y, scale)`, both `block()` and `slot_px()` slice their
/// exact top-left subrect from this single pre-lit buffer.
fn leather_full(scale: f32) -> (u32, u32, std::rc::Rc<Vec<u8>>) {
    thread_local! {
        static LEATHER_CACHE: RefCell<Vec<(f32, u32, u32, std::rc::Rc<Vec<u8>>)>> = const { RefCell::new(Vec::new()) };
    }
    if let Some(hit) = LEATHER_CACHE.with(|c| {
        c.borrow().iter().find(|e| e.0 == scale).map(|e| (e.1, e.2, e.3.clone()))
    }) {
        return hit;
    }
    const TILE_PT: f32 = 120.0;
    const GRAIN: f32 = 0.34;
    const RELIEF: f32 = 0.55;
    let plate = Plate { w: LW + 2.0 * BX, h: LH + BY, scale };
    let tex = leather_tex();
    let (pw, ph) = plate.px();
    let per = tex.w as f32 / (TILE_PT * plate.scale);
    let at = |x: i64, y: i64| -> f32 {
        let tx = ((x as f32 * per) as i64).rem_euclid(tex.w as i64) as u32;
        let ty = ((y as f32 * per) as i64).rem_euclid(tex.h as i64) as u32;
        (tex.px[(ty * tex.w + tx) as usize] as f32 - 128.0) / 128.0
    };
    let o = (1.0 / per).round().max(1.0) as i64;
    let mut out = vec![0u8; (pw * ph * 4) as usize];
    for y in 0..ph as i64 {
        for x in 0..pw as i64 {
            let d = at(x, y);
            let lit = at(x - o, y - o) - at(x + o, y + o);
            let f = 1.0 + GRAIN * d + RELIEF * lit * 0.5;
            let i = ((y * pw as i64 + x) * 4) as usize;
            out[i] = (LEATHER.0 as f32 * f).clamp(0.0, 255.0) as u8;
            out[i + 1] = (LEATHER.1 as f32 * f).clamp(0.0, 255.0) as u8;
            out[i + 2] = (LEATHER.2 as f32 * f).clamp(0.0, 255.0) as u8;
            out[i + 3] = 255;
        }
    }
    let buf = std::rc::Rc::new(out);
    LEATHER_CACHE.with(|c| {
        let mut c = c.borrow_mut();
        c.insert(0, (scale, pw, ph, buf.clone()));
        c.truncate(4);
    });
    (pw, ph, buf)
}

/// The cover's leather, straight RGBA the plate's size: sliced from the shared pre-lit buffer.
fn leather_board(plate: &Plate) -> Vec<u8> {
    let (pw, ph) = plate.px();
    let (fw, fh, full) = leather_full(plate.scale);
    if pw == fw && ph == fh {
        return (*full).clone();
    }
    if pw <= fw && ph <= fh {
        let mut out = vec![0u8; (pw * ph * 4) as usize];
        let row_bytes = (pw * 4) as usize;
        let f_stride = (fw * 4) as usize;
        for y in 0..ph as usize {
            out[y * row_bytes..(y + 1) * row_bytes].copy_from_slice(&full[y * f_stride..y * f_stride + row_bytes]);
        }
        return out;
    }
    // Fallback for any larger plate.
    const TILE_PT: f32 = 120.0;
    const GRAIN: f32 = 0.34;
    const RELIEF: f32 = 0.55;
    let tex = leather_tex();
    let per = tex.w as f32 / (TILE_PT * plate.scale);
    let at = |x: i64, y: i64| -> f32 {
        let tx = ((x as f32 * per) as i64).rem_euclid(tex.w as i64) as u32;
        let ty = ((y as f32 * per) as i64).rem_euclid(tex.h as i64) as u32;
        (tex.px[(ty * tex.w + tx) as usize] as f32 - 128.0) / 128.0
    };
    let o = (1.0 / per).round().max(1.0) as i64;
    let mut out = vec![0u8; (pw * ph * 4) as usize];
    for y in 0..ph as i64 {
        for x in 0..pw as i64 {
            let d = at(x, y);
            let lit = at(x - o, y - o) - at(x + o, y + o);
            let f = 1.0 + GRAIN * d + RELIEF * lit * 0.5;
            let i = ((y * pw as i64 + x) * 4) as usize;
            out[i] = (LEATHER.0 as f32 * f).clamp(0.0, 255.0) as u8;
            out[i + 1] = (LEATHER.1 as f32 * f).clamp(0.0, 255.0) as u8;
            out[i + 2] = (LEATHER.2 as f32 * f).clamp(0.0, 255.0) as u8;
            out[i + 3] = 255;
        }
    }
    out
}

/// Lays straight RGBA (the sheet's size), cut by `m` when given.
fn lay(sh: &mut Sheet, rgba: &[u8], m: Option<&Mask>) {
    let (pw, ph) = sh.plate.px();
    let src = pixmap_from(rgba, pw, ph);
    sh.pm.draw_pixmap(0, 0, src.as_ref(), &PixmapPaint::default(), Transform::identity(), m);
}

// MARK: - Bundled pictures (made with Nano Banana, see `assets/journal/`)

struct Gray {
    w: u32,
    h: u32,
    px: Vec<u8>,
}

fn gray(bytes: &[u8]) -> Gray {
    let g = image::load_from_memory(bytes).expect("a bundled journal picture").to_luma8();
    let (w, h) = g.dimensions();
    Gray { w, h, px: g.into_raw() }
}

fn leather_tex() -> &'static Gray {
    static T: OnceLock<Gray> = OnceLock::new();
    T.get_or_init(|| gray(include_bytes!("../../assets/journal/leather.png")))
}

fn mat_tex() -> &'static Gray {
    static T: OnceLock<Gray> = OnceLock::new();
    T.get_or_init(|| gray(include_bytes!("../../assets/journal/mat.png")))
}

fn leaves_tex() -> &'static Gray {
    static T: OnceLock<Gray> = OnceLock::new();
    T.get_or_init(|| gray(include_bytes!("../../assets/journal/leaves.png")))
}

/// Pixels per point the photographed props are bundled at: the stage's own, so they're drawn
/// pixel for pixel, never resampled soft.
const PHOTO_PX: f32 = 2.0;

/// A real object lying on the mat, photographed there: it was made by editing a picture of this
/// very mat (so it's lit by the same window), then lifted back off it with its own shadows.
/// Straight RGBA, `w`×`h` pixels, laid at its place unturned and unshaded.
struct Photo {
    rgba: Vec<u8>,
    w: u32,
    h: u32,
}

fn photo_prop(bytes: &[u8]) -> Photo {
    let im = image::load_from_memory(bytes).expect("a bundled journal prop").to_rgba8();
    let (w, h) = im.dimensions();
    Photo { rgba: im.into_raw(), w, h }
}

macro_rules! bundled_photo {
    ($name:ident, $file:literal) => {
        fn $name() -> &'static Photo {
            static P: OnceLock<Photo> = OnceLock::new();
            P.get_or_init(|| photo_prop(include_bytes!(concat!("../../assets/journal/", $file))))
        }
    };
}
bundled_photo!(camera, "camera.png");
bundled_photo!(coffee, "coffee.png");
bundled_photo!(headphones, "headphones.png");
bundled_photo!(keyboard, "keyboard.png");

/// Lays photographed `p` with its top left at (`x`, `y`), where it was photographed.
fn lay_photo(sh: &mut Sheet, p: &Photo, x: f32, y: f32) {
    let (w, h) = (p.w as f32 / PHOTO_PX, p.h as f32 / PHOTO_PX);
    sh.picture_at(&p.rgba, p.w, p.h, w, h, Transform::from_translate(x, y), 1.0);
}

// MARK: - The mat

/// The green cutting mat with its grid and rulers, and the things lying on it.
fn mat(s: f32) -> Img {
    picture("journal-mat", SW, SH, s, |sh| {
        let plate = Plate { w: SW, h: SH, scale: s };
        let base = material(&plate, MAT, mat_tex(), 96.0, 0.16);
        lay(sh, &base, None);
        // The grid: a line every 12, a heavier one every 24, a double border, numbers outside.
        let (x0, y0, x1, y1) = (26.0, 26.0, SW - 26.0, SH - 26.0);
        let mut x = x0;
        let mut n = 0;
        while x <= x1 + 0.1 {
            let a = if n % 2 == 0 { 0.26 } else { 0.11 };
            stroke(sh, &line(x, y0, x, y1), Transform::identity(), 0.6, CHALK, a);
            if n % 2 == 0 && n > 0 {
                let label = format!("{}", n / 2);
                let lw = mono_w(&label, 6.5, 0.0);
                mono(sh, &label, 6.5, 430, x - lw / 2.0, y0 - 8.0, CHALK, 0.55);
                mono(sh, &label, 6.5, 430, x - lw / 2.0, y1 + 14.0, CHALK, 0.55);
            }
            x += 12.0;
            n += 1;
        }
        let mut y = y0;
        let mut n = 0;
        while y <= y1 + 0.1 {
            let a = if n % 2 == 0 { 0.26 } else { 0.11 };
            stroke(sh, &line(x0, y, x1, y), Transform::identity(), 0.6, CHALK, a);
            if n % 2 == 0 && n > 0 {
                let label = format!("{}", n / 2);
                mono(sh, &label, 6.5, 430, 10.0, y + 2.5, CHALK, 0.55);
                mono(sh, &label, 6.5, 430, x1 + 6.0, y + 2.5, CHALK, 0.55);
            }
            y += 12.0;
            n += 1;
        }
        for d in [0.0, 3.0] {
            let p = rect(x0 - d, y0 - d, x1 - x0 + 2.0 * d, y1 - y0 + 2.0 * d);
            stroke(sh, &p, Transform::identity(), 0.8, CHALK, 0.34);
        }
        // Ruler ticks along the top and left edges.
        let mut t = x0;
        let mut k = 0;
        while t <= x1 {
            let len = if k % 4 == 0 { 6.0 } else { 3.0 };
            stroke(sh, &line(t, 2.0, t, 2.0 + len), Transform::identity(), 0.5, CHALK, 0.4);
            t += 3.0;
            k += 1;
        }
        props(sh);
    })
}

fn line(x0: f32, y0: f32, x1: f32, y1: f32) -> Path {
    let mut b = PathBuilder::new();
    b.move_to(x0, y0);
    b.line_to(x1, y1);
    b.finish().unwrap()
}

/// What lies on the mat: the real things on the desk (an iced coffee, the camera, the
/// headphones, the corner of the keyboard).
fn props(sh: &mut Sheet) {
    // The real things on the desk, in the corners round the open book (x 22 to 488, its tabs
    // to 503, y 56 to 382), running off the mat's edges as in a close photo of a desk.
    lay_photo(sh, coffee(), -18.0, -30.0);
    lay_photo(sh, camera(), -18.0, 318.0);
    lay_photo(sh, headphones(), 466.0, 292.0);
    // The keyboard the journal was written on (a NuPhy Kick75), just its corner, off the top.
    lay_photo(sh, keyboard(), 352.0, -6.0);
}

/// Printed paper lying in the room: it takes the window's light like everything photographed
/// does (a touch brighter toward the window, top left; duller and greyer away from it), so a
/// flat print doesn't glow on its own.
fn daylight(sh: &mut Sheet, p: &Path, local: Transform) {
    let b = p.bounds();
    let stops = vec![
        tiny_skia::GradientStop::new(0.0, tiny_skia::Color::from_rgba8(255, 250, 236, 18)),
        tiny_skia::GradientStop::new(0.35, tiny_skia::Color::from_rgba8(40, 42, 38, 20)),
        tiny_skia::GradientStop::new(1.0, tiny_skia::Color::from_rgba8(22, 26, 22, 70)),
    ];
    let Some(shader) = tiny_skia::LinearGradient::new(
        tiny_skia::Point::from_xy(b.left(), b.top()),
        tiny_skia::Point::from_xy(b.right(), b.bottom()),
        stops,
        tiny_skia::SpreadMode::Pad,
        Transform::identity(),
    ) else {
        return;
    };
    let paint = Paint { shader, anti_alias: true, ..Default::default() };
    let t = sh.plate.transform().pre_concat(local);
    sh.pm.fill_path(p, &paint, FillRule::Winding, t, None);
}

/// The leaf shadows, from a window out of view (a picture over the whole stage).
fn leaves(s: f32) -> Img {
    picture("journal-leaves", SW, SH, s, |sh| {
        let t = leaves_tex();
        let (pw, ph) = sh.plate.px();
        let mut out = vec![0u8; (pw * ph * 4) as usize];
        for y in 0..ph {
            let ty = ((y as f32 / ph as f32) * t.h as f32) as u32;
            for x in 0..pw {
                let tx = ((x as f32 / pw as f32) * t.w as f32) as u32;
                let a = t.px[(ty.min(t.h - 1) * t.w + tx.min(t.w - 1)) as usize] as f32 / 255.0;
                let leaf = a * 0.64;
                // Away from the window (top left) the light drops off, and the edges fall dim as
                // in a photo, so nothing on the desk is lit evenly.
                let (u, v) = (x as f32 / pw as f32, y as f32 / ph as f32);
                let away = (0.55 * u + 0.45 * v).clamp(0.0, 1.0);
                let edge = ((u - 0.5).powi(2) * 1.6 + (v - 0.5).powi(2) * 1.4).min(1.0);
                let fall = 0.2 * away * away + 0.16 * edge;
                let all = 1.0 - (1.0 - leaf) * (1.0 - fall);
                let i = ((y * pw + x) * 4) as usize;
                out[i..i + 4].copy_from_slice(&[14, 34, 20, (all * 255.0) as u8]);
            }
        }
        lay(sh, &out, None);
    })
}

/// How far the closed book's thickness shows past its top board: right, and down (the light
/// and the eye are a little above and to the left).
const DEPTH: (f32, f32) = (3.4, 8.5);
/// Room beside and under a side's board for what shows of its thickness.
const BX: f32 = 6.0;
const BY: f32 = 11.0;

/// What shows of one side's thickness under its board: the back board's cut edge, and the block
/// of pages between, `k` of the closed book's depth. (LW + 2·BX) × (LH + BY), the side's own
/// board at (BX, 0).
fn block(left_side: bool, k: f32, s: f32) -> Img {
    let kq = ((k * 10.0).round() / 10.0).clamp(0.1, 1.0);
    picture(&format!("journal-block-{}-{}", left_side as u8, (kq * 10.0) as i32), LW + 2.0 * BX, LH + BY, s, |sh| {
        let plate = sh.plate;
        let dir = if left_side { -1.0 } else { 1.0 };
        let (dx, dy) = (DEPTH.0 * kq * dir, DEPTH.1 * kq);
        // The back board, its leather in its own shadow.
        let Some(back) = board_path(left_side).transform(Transform::from_translate(BX + dx, dy)) else { return };
        let m = plate.fill(&back);
        let leather: Vec<u8> = leather_board(&plate).chunks_exact(4).flat_map(|p| [(p[0] as f32 * 0.5) as u8, (p[1] as f32 * 0.5) as u8, (p[2] as f32 * 0.52) as u8, 255]).collect();
        lay(sh, &leather, Some(&m));
        let rim = Stroke { width: 2.4, line_join: tiny_skia::LineJoin::Round, ..Default::default() };
        sh.pm.stroke_path(&back, &paint_c((4, 6, 18), 0.5), &rim, plate.transform(), Some(&m));
        // The pages, set in from the board at the top, the bottom and the fore-edge, their edges
        // seen from just under the top board down to the back one.
        let (x0, x1) = if left_side { (BX + 2.5, BX + LW) } else { (BX, BX + LW - 2.5) };
        let (y0, y1) = (2.5, LH - 2.5);
        let (a, b) = (0.1, 0.9);
        let (ax, ay, bx, by) = (dx * a, dy * a, dx * b, dy * b);
        let quad = |p: [(f32, f32); 4]| -> Path {
            let mut pb = PathBuilder::new();
            pb.move_to(p[0].0, p[0].1);
            for q in &p[1..] {
                pb.line_to(q.0, q.1);
            }
            pb.close();
            pb.finish().unwrap_or_else(|| rect(0.0, 0.0, 0.1, 0.1))
        };
        let fore_x = if left_side { x0 } else { x1 };
        let bottom = quad([(x0 + ax, y1 + ay), (x1 + ax, y1 + ay), (x1 + bx, y1 + by), (x0 + bx, y1 + by)]);
        let fore = quad([(fore_x + ax, y0 + ay), (fore_x + bx, y0 + by), (fore_x + bx, y1 + by), (fore_x + ax, y1 + ay)]);
        let id = Transform::identity();
        const PAPER_EDGE: Rgb8 = (238, 229, 210);
        fill(sh, &bottom, id, PAPER_EDGE, 1.0);
        fill(sh, &fore, id, PAPER_EDGE, 1.0);
        // In the book's own shade: the bottom more than the fore-edge.
        fill(sh, &bottom, id, (60, 44, 30), 0.2);
        fill(sh, &fore, id, (60, 44, 30), if left_side { 0.06 } else { 0.12 });
        // Leaf after leaf, not quite even.
        let n = (14.0 * kq).round().max(3.0) as usize;
        for j in 1..n {
            let t = a + (b - a) * j as f32 / n as f32 + (jitter(j as u32, 5) - 0.5) * 0.4 / n as f32;
            let (tx, ty) = (dx * t, dy * t);
            let c = if jitter(j as u32, 9) > 0.7 { (150, 136, 112) } else { (186, 174, 150) };
            stroke(sh, &line(x0 + tx, y1 + ty, x1 + tx, y1 + ty), id, 0.35, c, 0.7);
            stroke(sh, &line(fore_x + tx, y0 + ty, fore_x + tx, y1 + ty), id, 0.35, c, 0.55);
        }
        // Where the top board's edge sits on the pages.
        stroke(sh, &line(x0, y1 + ay + 0.3, x1, y1 + ay + 0.3), id, 1.0, (20, 16, 30), 0.35);
    })
}

/// A leaf lifted in a turn: its two faces (premultiplied, `w`×`h` points, spine at the front's
/// left and the back's right), how thick its free edge is, and how far it curls.
struct Lifted {
    front: std::rc::Rc<Pixmap>,
    back: std::rc::Rc<Pixmap>,
    w: f32,
    h: f32,
    top: f32,
    thick: f32,
    edge: Rgb8,
    bend: f32,
}

/// How far above the mat the eye is, in points: what's lifted toward it grows.
const EYE: f32 = 1300.0;

/// Draws `leaf` hinged at `spine`, `theta` over from lying right (0) to lying left (PI), as the
/// eye above the mat sees it: the free edge growing as it lifts, the face lit by how it's
/// tilted to the window's light (top left), its back showing once it's past upright, its edge
/// showing its thickness, and its shadow on what's under it. A picture for this frame, and
/// where it goes on the stage.
/// How many strips a lifted leaf is drawn in.
const N: usize = 48;

/// A lifted leaf's line across, from the spine out: where each step is (across, up) and which
/// way it faces.
fn leaf_line(w: f32, theta: f32, bend: f32) -> ([f32; N + 1], [f32; N + 1], [f32; N + 1]) {
    let mut xs = [0.0f32; N + 1];
    let mut zs = [0.0f32; N + 1];
    let mut ang = [0.0f32; N + 1];
    let du = w / N as f32;
    for i in 0..=N {
        let u = i as f32 / N as f32;
        ang[i] = theta + bend * u.powf(1.5);
        if i > 0 {
            let a = (ang[i - 1] + ang[i]) / 2.0;
            xs[i] = xs[i - 1] + a.cos() * du;
            zs[i] = zs[i - 1] + a.sin() * du;
        }
    }
    (xs, zs, ang)
}

/// How much bigger something `z` points above the mat looks to the eye.
fn grow(z: f32) -> f32 {
    EYE / (EYE - z.min(EYE * 0.6))
}

/// Where a tab stuck out of a lifted leaf's fore-edge shows, `y` down the stage: its box (x, y,
/// w, h) and which way it points. It turns with the leaf, narrowing as the leaf goes edge-on.
fn riding_tab(leaf_w: f32, theta: f32, bend: f32, spine: f32, y: f32, h: f32, root: f32) -> (f32, f32, f32, f32, bool) {
    let (cx, cy) = (SW / 2.0, SH / 2.0);
    let (xs, zs, ang) = leaf_line(leaf_w, theta, bend);
    let (c, sn) = (ang[N].cos(), ang[N].sin());
    // The tab's root sits where it does on a leaf lying flat, `root` out from the spine (2pt in
    // from the board's edge, or the flap's edge while it's out).
    let reach = root - leaf_w;
    let (bx, bz) = (xs[N] + c * reach, zs[N] + sn * reach);
    let (tx, tz) = (bx + c * TW, bz + sn * TW);
    let px = |x: f32, z: f32| cx + (spine + x - cx) * grow(z);
    let (root, tip) = (px(bx, bz), px(tx, tz));
    let g = grow(bz);
    (root.min(tip), cy + (y - cy) * g, (tip - root).abs(), h * g, tip > root)
}

fn lifted(leaf: &Lifted, spine: f32, theta: f32, s: f32) -> Option<(Img, f32, f32, f32, f32)> {
    let (cx, cy) = (SW / 2.0, SH / 2.0);
    let (xs, zs, ang) = leaf_line(leaf.w, theta, leaf.bend);
    let du = leaf.w / N as f32;
    let sx = |i: usize| cx + (spine + xs[i] - cx) * grow(zs[i]);
    let sy = |y: f32, i: usize| cy + (y - cy) * grow(zs[i]);
    // The light, from the top left, a little above.
    let light = (-0.42f32, 0.91f32);
    let flat = 0.66 + 0.34 * light.1;
    // The picture's box on the stage, with room for the edge and the shadow.
    let mut x0 = f32::MAX;
    let mut x1 = f32::MIN;
    let mut y0 = f32::MAX;
    let mut y1 = f32::MIN;
    for i in 0..=N {
        let shx = spine + xs[i] + zs[i] * 0.32;
        x0 = x0.min(sx(i)).min(shx);
        x1 = x1.max(sx(i)).max(shx);
        y0 = y0.min(sy(leaf.top, i));
        y1 = y1.max(sy(leaf.top + leaf.h, i)).max(leaf.top + leaf.h + zs[i] * 0.12);
    }
    let pad = leaf.thick + 2.0;
    let (x0, x1, y0, y1) = (x0 - pad, x1 + pad, y0 - 1.0, y1 + 1.0);
    let (ow, oh) = (((x1 - x0) * s).ceil() as u32, ((y1 - y0) * s).ceil() as u32);
    let mut out = Pixmap::new(ow.max(1), oh.max(1))?;
    // Its shadow on the page under it, pushed away from the light by how high it is, softer
    // and fainter the higher.
    {
        let mut pb = PathBuilder::new();
        pb.move_to(spine - x0, leaf.top - y0);
        for i in 1..=N {
            pb.line_to(spine + xs[i] + zs[i] * 0.32 - x0, leaf.top + zs[i] * 0.04 - y0);
        }
        for i in (0..=N).rev() {
            pb.line_to(spine + xs[i] + zs[i] * 0.32 - x0, leaf.top + leaf.h + zs[i] * 0.12 - y0);
        }
        pb.close();
        if let Some(path) = pb.finish() {
            // Darkest where the leaf meets the page at the spine, fading out across.
            let a = 0.3 * theta.sin().max(0.0).sqrt();
            let far = spine + xs[N] + zs[N] * 0.32 - x0;
            let stops = vec![
                tiny_skia::GradientStop::new(0.0, tiny_skia::Color::from_rgba8(10, 16, 12, (a * 255.0) as u8)),
                tiny_skia::GradientStop::new(1.0, tiny_skia::Color::from_rgba8(10, 16, 12, (a * 0.15 * 255.0) as u8)),
            ];
            if let Some(shader) = tiny_skia::LinearGradient::new(
                tiny_skia::Point::from_xy(spine - x0, 0.0),
                tiny_skia::Point::from_xy(if (far - (spine - x0)).abs() < 1.0 { spine - x0 + 1.0 } else { far }, 0.0),
                stops,
                tiny_skia::SpreadMode::Pad,
                Transform::identity(),
            ) {
                let paint = Paint { shader, anti_alias: true, ..Default::default() };
                out.fill_path(&path, &paint, FillRule::Winding, Transform::from_scale(s, s), None);
            }
        }
    }
    // The leaf, precomputed per column in painter's order (keeping ordered writers on strip
    // boundaries for transparent/semi-transparent pixels), then swept row-major for sequential
    // L1/L2 cache writes.
    #[derive(Clone, Copy)]
    struct ColWrite {
        col: u32,
        front: bool,
        ix0: usize,
        ix1: usize,
        tx: f32,
        lit: f32,
        top: f32,
        inv_span: f32,
        r0: u32,
        r1: u32,
    }
    let mut depth = vec![f32::MIN; ow as usize];
    let mut col_writes: Vec<Vec<ColWrite>> = vec![Vec::new(); ow as usize];
    let (fw, fh) = (leaf.front.width() as i64, leaf.front.height() as i64);
    let (bw, bh) = (leaf.back.width() as i64, leaf.back.height() as i64);
    let (fkx, fky) = (fw as f32 / leaf.w, fh as f32 / leaf.h);
    let (bkx, bky) = (bw as f32 / leaf.w, bh as f32 / leaf.h);
    let mut r_min = oh;
    let mut r_max = 0u32;
    for i in 0..N {
        let (xa, xb) = (sx(i), sx(i + 1));
        let (lo, hi) = (((xa.min(xb) - x0) * s).floor() as i64, ((xa.max(xb) - x0) * s).ceil() as i64);
        for col in lo.max(0)..hi.min(ow as i64) {
            let xpt = col as f32 / s + x0;
            let t = if (xb - xa).abs() < 1e-4 { 0.0 } else { ((xpt - xa) / (xb - xa)).clamp(0.0, 1.0) };
            let z = zs[i] + (zs[i + 1] - zs[i]) * t;
            if z < depth[col as usize] {
                continue;
            }
            depth[col as usize] = z;
            let a = ang[i] + (ang[i + 1] - ang[i]) * t;
            let u = (i as f32 + t) * du;
            let up = a.cos() >= 0.0;
            let (fu, n, w_px, kx) = if up { (u, (-a.sin(), a.cos()), fw, fkx) } else { (leaf.w - u, (a.sin(), -a.cos()), bw, bkx) };
            let lit = ((0.66 + 0.34 * (n.0 * light.0 + n.1 * light.1)) / flat).clamp(0.45, 1.08);
            let f = grow(z);
            let (top, bot) = (cy + (leaf.top - cy) * f, cy + (leaf.top + leaf.h - cy) * f);
            let (r0, r1) = (((top - y0) * s).floor().max(0.0) as u32, (((bot - y0) * s).ceil() as u32).min(oh));
            if r0 >= r1 {
                continue;
            }
            let fx = fu * kx - 0.5;
            let ix = fx.floor() as i64;
            let tx = fx - ix as f32;
            let ix0 = ix.clamp(0, w_px - 1) as usize;
            let ix1 = (ix + 1).clamp(0, w_px - 1) as usize;
            r_min = r_min.min(r0);
            r_max = r_max.max(r1);
            col_writes[col as usize].push(ColWrite {
                col: col as u32,
                front: up,
                ix0,
                ix1,
                tx,
                lit,
                top,
                inv_span: leaf.h / (bot - top),
                r0,
                r1,
            });
        }
    }
    let writers: Vec<ColWrite> = col_writes.into_iter().flatten().collect();
    let fdata = leaf.front.data();
    let bdata = leaf.back.data();
    let data = out.data_mut();
    let inv_s = 1.0 / s;
    for row in r_min..r_max {
        let ypt = row as f32 * inv_s + y0;
        let dst_row = (row * ow) as usize;
        for w in &writers {
            if row < w.r0 || row >= w.r1 {
                continue;
            }
            let v = (ypt - w.top) * w.inv_span;
            if !(0.0..leaf.h).contains(&v) {
                continue;
            }
            let (d, sw_us, sh_i, ky) = if w.front { (fdata, fw as usize, fh, fky) } else { (bdata, bw as usize, bh, bky) };
            let fy = v * ky - 0.5;
            let iy = fy.floor() as i64;
            let ty = fy - iy as f32;
            let iy0 = iy.clamp(0, sh_i - 1) as usize;
            let iy1 = (iy + 1).clamp(0, sh_i - 1) as usize;
            let r0_off = iy0 * sw_us;
            let r1_off = iy1 * sw_us;
            let p00 = (r0_off + w.ix0) * 4;
            let p10 = (r0_off + w.ix1) * 4;
            let p01 = (r1_off + w.ix0) * 4;
            let p11 = (r1_off + w.ix1) * 4;
            let a00 = d[p00 + 3];
            let a10 = d[p10 + 3];
            let a01 = d[p01 + 3];
            let a11 = d[p11 + 3];
            let omt = 1.0 - w.tx;
            let omy = 1.0 - ty;
            let j = (dst_row + w.col as usize) * 4;
            if (a00 & a10 & a01 & a11) == 255 {
                let w00 = omt * omy;
                let w10 = w.tx * omy;
                let w01 = omt * ty;
                let w11 = w.tx * ty;
                let c0 = d[p00] as f32 * w00 + d[p10] as f32 * w10 + d[p01] as f32 * w01 + d[p11] as f32 * w11;
                let c1 = d[p00 + 1] as f32 * w00 + d[p10 + 1] as f32 * w10 + d[p01 + 1] as f32 * w01 + d[p11 + 1] as f32 * w11;
                let c2 = d[p00 + 2] as f32 * w00 + d[p10 + 2] as f32 * w10 + d[p01 + 2] as f32 * w01 + d[p11 + 2] as f32 * w11;
                data[j] = (c0 * w.lit).min(255.0) as u8;
                data[j + 1] = (c1 * w.lit).min(255.0) as u8;
                data[j + 2] = (c2 * w.lit).min(255.0) as u8;
                data[j + 3] = 255;
            } else {
                let c3 = (a00 as f32 * omt + a10 as f32 * w.tx) * omy
                    + (a01 as f32 * omt + a11 as f32 * w.tx) * ty;
                if c3 < 1.0 {
                    continue;
                }
                let c0 = (d[p00] as f32 * omt + d[p10] as f32 * w.tx) * omy
                    + (d[p01] as f32 * omt + d[p11] as f32 * w.tx) * ty;
                let c1 = (d[p00 + 1] as f32 * omt + d[p10 + 1] as f32 * w.tx) * omy
                    + (d[p01 + 1] as f32 * omt + d[p11 + 1] as f32 * w.tx) * ty;
                let c2 = (d[p00 + 2] as f32 * omt + d[p10 + 2] as f32 * w.tx) * omy
                    + (d[p01 + 2] as f32 * omt + d[p11 + 2] as f32 * w.tx) * ty;
                let inv = 1.0 - c3 / 255.0;
                data[j] = (c0 * w.lit + data[j] as f32 * inv).min(255.0) as u8;
                data[j + 1] = (c1 * w.lit + data[j + 1] as f32 * inv).min(255.0) as u8;
                data[j + 2] = (c2 * w.lit + data[j + 2] as f32 * inv).min(255.0) as u8;
                data[j + 3] = (c3 + data[j + 3] as f32 * inv).min(255.0) as u8;
            }
        }
    }
    // The free edge's thickness, outside it, as wide as the leaf is upright.
    let wide = leaf.thick * ang[N].sin().abs() * grow(zs[N]);
    if wide > 0.3 {
        let ex = sx(N);
        let outward = if xs[N] >= 0.0 { 1.0 } else { -1.0 };
        let (ea, eb) = if outward > 0.0 { (ex, ex + wide) } else { (ex - wide, ex) };
        let (top, bot) = (sy(leaf.top, N), sy(leaf.top + leaf.h, N));
        let mut pm = out;
        let tf = Transform::from_scale(s, s);
        pm.fill_path(&rect(ea - x0, top - y0, eb - ea, bot - top), &paint_c(leaf.edge, 1.0), FillRule::Winding, tf, None);
        // Leaves in a page block; the grain of a board's cut edge.
        let lines = (wide / 0.6) as usize;
        for k in 1..lines {
            let x = ea + (eb - ea) * k as f32 / lines as f32 - x0;
            let st = Stroke { width: 0.22, ..Default::default() };
            pm.stroke_path(&line(x, top - y0, x, bot - y0), &paint_c((0, 0, 0), 0.18), &st, tf, None);
        }
        out = pm;
    }
    let img = riso::frame_image_bgra(ow, oh, crate::meadow_kit::straight_bgra(&out));
    Some((img, x0, y0, x1 - x0, y1 - y0))
}

/// The book's soft shadow (stretched to the book).
fn shadow(s: f32) -> Img {
    picture("journal-shadow", 160.0, 120.0, s, |sh| {
        let (pw, ph) = sh.plate.px();
        let mut pm = Pixmap::new(pw, ph).unwrap();
        pm.fill_path(&rect(22.0, 21.0, 121.0, 87.0), &paint_c((6, 16, 10), 0.72), FillRule::Winding, Transform::from_scale(s, s), None);
        blur(&mut pm, 7.0 * s);
        sh.pm = pm;
    })
}

/// The postcard tucked in the top of the book: "Greetings from", a sky and hills.
fn postcard(s: f32) -> Img {
    picture("journal-postcard", 112.0, 74.0, s, |sh| {
        fill(sh, &rect(0.0, 0.0, 112.0, 74.0), Transform::identity(), ink::PAPER, 1.0);
        print(sh, &rect(5.0, 5.0, 102.0, 64.0), Transform::identity(), SKY_INK, 51, 1.0);
        let mut b = PathBuilder::new();
        b.move_to(5.0, 50.0);
        b.quad_to(40.0, 34.0, 70.0, 46.0);
        b.quad_to(92.0, 54.0, 107.0, 44.0);
        b.line_to(107.0, 69.0);
        b.line_to(5.0, 69.0);
        b.close();
        print(sh, &b.finish().unwrap(), Transform::identity(), (86, 172, 116), 52, 1.0);
        fill(sh, &rect(5.0, 5.0, 102.0, 15.0), Transform::identity(), ink::PAPER, 0.85);
        hand(sh, "Greetings from", 12.0, 9.0, 16.0, hue::I12, 1.0);
        stroke(sh, &rect(0.5, 0.5, 111.0, 73.0), Transform::identity(), 0.6, hue::I9, 0.4);
        daylight(sh, &rect(0.0, 0.0, 112.0, 74.0), Transform::identity());
    })
}

/// The coffee ticket under the book: one coffee, while it wakes.
fn ticket(s: f32) -> Img {
    picture("journal-ticket", 78.0, 36.0, s, |sh| {
        fill(sh, &rect(0.0, 0.0, 78.0, 36.0), Transform::identity(), (247, 240, 226), 1.0);
        for k in 0..12 {
            fill(sh, &circle(4.0 + k as f32 * 6.4, 36.0, 1.4), Transform::identity(), MAT, 1.0);
        }
        caps(sh, "ONE COFFEE", 7.0, 700.0, 6.0, 26.0, 0.5, hue::I12, 1.0);
        mono(sh, "while it wakes", 5.6, 430, 6.0, 33.0, hue::I10, 1.0);
        stroke(sh, &rect(0.5, 0.5, 77.0, 35.0), Transform::identity(), 0.5, hue::I9, 0.35);
        daylight(sh, &rect(0.0, 0.0, 78.0, 36.0), Transform::identity());
    })
}

// MARK: - The book

/// One side of the book as it lies open (or the cover): the page on its leather board.
fn slot(leaf: Leaf, s: f32) -> Img {
    let key = leaf.key();
    // Retire the previous cut's `journal-slot-end-l-*` texture from `PRINTS` and `RAW` so
    // automatic 2.6 s recuts never fill the 64 MiB LRU or evict other spreads (keep `bare`).
    if leaf == Leaf::EndL && key != "end-l-bare" {
        thread_local! {
            static LAST_CUT_KEY: RefCell<Option<String>> = const { RefCell::new(None) };
        }
        let old = LAST_CUT_KEY.with(|c| {
            let mut c = c.borrow_mut();
            if c.as_deref() == Some(key.as_str()) {
                None
            } else {
                c.replace(key.clone())
            }
        });
        if let Some(prev) = old {
            let pref = format!("journal-slot-{prev}@");
            riso::evict_prefixes(&[pref.as_str()]);
            let raw_slot = format!("slot-{prev}-");
            let raw_page = format!("page-{prev}-");
            RAW.with(|r| r.borrow_mut().retain(|e| !e.0.starts_with(&raw_slot) && !e.0.starts_with(&raw_page)));
        }
    }
    picture(&format!("journal-slot-{key}"), LW, LH, s, |sh| sh.pm = (*slot_px(leaf, s)).clone())
}

thread_local! {
    /// The last few sides and pages as pixels, for drawing them in a turn (true LRU).
    static RAW: RefCell<Vec<(String, std::rc::Rc<Pixmap>)>> = const { RefCell::new(Vec::new()) };
    /// `(next_view, scale_bits)` already sent to the pre-warm thread.
    static WARMED: RefCell<Vec<(usize, u32)>> = const { RefCell::new(Vec::new()) };
}

static PREWARM_READY: OnceLock<std::sync::Mutex<Vec<(String, Pixmap)>>> = OnceLock::new();
static PREWARM_TX: OnceLock<std::sync::mpsc::Sender<(usize, f32)>> = OnceLock::new();

fn prewarm_ready() -> &'static std::sync::Mutex<Vec<(String, Pixmap)>> {
    PREWARM_READY.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}

/// Moves any finished off-thread `Pixmap`s into this thread's `RAW` cache without blocking.
fn drain_prewarmed() {
    let Ok(mut q) = prewarm_ready().try_lock() else { return };
    if q.is_empty() {
        return;
    }
    let items: Vec<(String, Pixmap)> = std::mem::take(&mut *q);
    std::mem::drop(q);
    RAW.with(|r| {
        let mut r = r.borrow_mut();
        for (k, pm) in items {
            if !r.iter().any(|e| e.0 == k) {
                r.push((k, std::rc::Rc::new(pm)));
            }
        }
        r.truncate(32);
    });
}

/// Computes the next spread's pure-CPU `Pixmap`s on a dedicated background thread so clicking the
/// cover or turning to Spread 2 hits warm `RAW` entries on the main thread.
fn prewarm_next(current_view: usize, s: f32) {
    let target = current_view + 1;
    if target > LAST {
        return;
    }
    let key = (target, s.to_bits());
    let already = WARMED.with(|w| {
        let mut w = w.borrow_mut();
        if w.contains(&key) {
            true
        } else {
            w.push(key);
            if w.len() > 8 {
                w.remove(0);
            }
            false
        }
    });
    if already {
        return;
    }
    let tx = PREWARM_TX.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<(usize, f32)>();
        let _ = std::thread::Builder::new()
            .name("iris-journal-prewarm".into())
            .spawn(move || {
                while let Ok((view, s)) = rx.recv() {
                    let mut out: Vec<(String, Pixmap)> = Vec::new();
                    let mut push = |k: String, pm: std::rc::Rc<Pixmap>| out.push((k, (*pm).clone()));
                    match view {
                        1 => {
                            push(format!("written-want-l-{s}"), written_px(Leaf::WantL, s));
                            push(format!("written-want-r-{s}"), written_px(Leaf::WantR, s));
                            push(format!("page-want-l-{s}"), page_px(Leaf::WantL, s));
                            push(format!("page-want-r-{s}"), page_px(Leaf::WantR, s));
                            push(format!("slot-want-l-{s}"), slot_px(Leaf::WantL, s));
                            push(format!("slot-want-r-{s}"), slot_px(Leaf::WantR, s));
                        }
                        2 => {
                            push(format!("written-end-l-{s}"), written_px(Leaf::EndL, s));
                            push(format!("written-end-r-{s}"), written_px(Leaf::EndR, s));
                            push(format!("bare-end-l-{s}"), page_bare_end_l_px(s));
                            push(format!("page-end-r-{s}"), page_px(Leaf::EndR, s));
                            push(format!("slot-end-r-{s}"), slot_px(Leaf::EndR, s));
                        }
                        _ => {}
                    }
                    if let Ok(mut q) = prewarm_ready().lock() {
                        q.extend(out);
                    }
                }
            });
        tx
    });
    let _ = tx.send((target, s));
}

fn raw(key: String, make: impl FnOnce() -> Pixmap) -> std::rc::Rc<Pixmap> {
    drain_prewarmed();
    if let Some(p) = RAW.with(|r| {
        let mut r = r.borrow_mut();
        let pos = r.iter().position(|e| e.0 == key)?;
        let item = r.remove(pos);
        let p = item.1.clone();
        r.insert(0, item);
        Some(p)
    }) {
        return p;
    }
    let p = std::rc::Rc::new(make());
    RAW.with(|r| {
        let mut r = r.borrow_mut();
        r.insert(0, (key, p.clone()));
        r.truncate(32);
    });
    p
}

/// The page-less leather board + stacked page edges for an open side, cached once per `(side, n, s)`.
fn slot_base_px(left_side: bool, n: usize, s: f32) -> std::rc::Rc<Pixmap> {
    raw(format!("slot-base-{}-{n}-{s}", left_side as u8), || {
        let plate = Plate { w: LW, h: LH, scale: s };
        let mut sh = Sheet::new(plate, 0.0, 0.0, 0.0);
        let board = board_path(left_side);
        let m = plate.fill(&board);
        let leather = leather_board(&plate);
        lay(&mut sh, &leather, Some(&m));
        board_edge(&mut sh, &board, &m);
        let fx = if left_side { M - 0.8 } else { PW + 0.2 };
        for j in 0..n {
            let x = if left_side { fx - j as f32 * 0.55 } else { fx + j as f32 * 0.55 };
            let c = if jitter(j as u32, 3) > 0.75 { (196, 184, 162) } else { (240, 232, 216) };
            stroke(&mut sh, &line(x, M + 1.0 + j as f32 * 0.25, x, M + PH - 1.0 + j as f32 * 0.35), Transform::identity(), 0.5, c, 0.95);
        }
        sh.pm
    })
}

/// A side's pixels (`slot`'s picture), premultiplied.
fn slot_px(leaf: Leaf, s: f32) -> std::rc::Rc<Pixmap> {
    raw(format!("slot-{}-{s}", leaf.key()), || {
        if leaf == Leaf::Cover {
            let plate = Plate { w: LW, h: LH, scale: s };
            let mut sh = Sheet::new(plate, 0.0, 0.0, 0.0);
            let board = board_path(false);
            let m = plate.fill(&board);
            let leather = leather_board(&plate);
            lay(&mut sh, &leather, Some(&m));
            board_edge(&mut sh, &board, &m);
            cover(&mut sh, s);
            return sh.pm;
        }
        let left_side = leaf.left_side();
        let k = thickness(leaf.view()).into_iter().find(|t| t.0 == left_side).map_or(0.5, |t| t.1);
        let n = if left_side { (7.0 * k).round() } else { (3.0 + 7.0 * k).round() } as usize;
        let plate = Plate { w: LW, h: LH, scale: s };
        let mut sh = Sheet::new(plate, 0.0, 0.0, 0.0);
        sh.pm = (*slot_base_px(left_side, n, s)).clone();
        let page = page_px(leaf, s);
        let px = if left_side { M } else { 0.0 };
        sh.pixmap_at(&page, PW, PH, Transform::from_translate(px, M), 1.0, tiny_skia::FilterQuality::Nearest);
        sh.pm
    })
}

fn page_px(leaf: Leaf, s: f32) -> std::rc::Rc<Pixmap> {
    raw(format!("page-{}-{s}", leaf.key()), || page(leaf, s))
}

/// The board's outline: square at the spine, rounded at the fore-edge, its cut edge a little
/// uneven the way leather is.
fn board_path(left_side: bool) -> Path {
    let r = 9.0;
    let mut b = PathBuilder::new();
    if left_side {
        b.move_to(LW, 0.0);
        b.line_to(r, 0.0);
        b.quad_to(0.0, 0.0, 0.0, r);
        b.line_to(0.0, LH - r);
        b.quad_to(0.0, LH, r, LH);
        b.line_to(LW, LH);
    } else {
        b.move_to(0.0, 0.0);
        b.line_to(LW - r, 0.0);
        b.quad_to(LW, 0.0, LW, r);
        b.line_to(LW, LH - r);
        b.quad_to(LW, LH, LW - r, LH);
        b.line_to(0.0, LH);
    }
    b.close();
    let smooth = b.finish().unwrap();
    rough(&smooth, if left_side { 11 } else { 23 })
}

/// `p` with its edges roughened: walked every point and nudged in and out a little, more in
/// some stretches than others, as a hand-cut edge is. The spine side stays straight.
fn rough(p: &Path, seed: u32) -> Path {
    let mut b = PathBuilder::new();
    for poly in polylines(p) {
        // Even steps along the line.
        let mut pts: Vec<(f32, f32)> = Vec::new();
        for seg in poly.windows(2) {
            let ((ax, ay), (bx, by)) = (seg[0], seg[1]);
            let n = (((bx - ax).powi(2) + (by - ay).powi(2)).sqrt() / 1.2).ceil().max(1.0) as usize;
            for k in 0..n {
                let t = k as f32 / n as f32;
                pts.push((ax + (bx - ax) * t, ay + (by - ay) * t));
            }
        }
        let n = pts.len();
        if n < 3 {
            continue;
        }
        for i in 0..n {
            let (prev, next) = (pts[(i + n - 1) % n], pts[(i + 1) % n]);
            let (tx, ty) = (next.0 - prev.0, next.1 - prev.1);
            let l = (tx * tx + ty * ty).sqrt().max(0.001);
            let (nx, ny) = (-ty / l, tx / l);
            let (x, y) = pts[i];
            // Straight where it's bound into the spine.
            let at_spine = x < 0.5 || x > LW - 0.5;
            let amp = if at_spine && (ty.abs() > tx.abs()) { 0.0 } else { 0.25 + 0.5 * wear_noise(x + seed as f32, y, 14.0) };
            let n1 = wear_noise(x * 1.7 + 3.0, y * 1.7 + seed as f32, 2.2) - 0.5;
            let (qx, qy) = (x + nx * n1 * amp * 1.6, y + ny * n1 * amp * 1.6);
            if i == 0 { b.move_to(qx, qy) } else { b.line_to(qx, qy) }
        }
        b.close();
    }
    b.finish().unwrap_or_else(|| p.clone())
}

/// The board's cut edge: the leather rolled darker round it, catching the light on its top and
/// left sides, scuffed paler at the corners where a book gets handled.
fn board_edge(sh: &mut Sheet, board: &Path, m: &Mask) {
    let t = sh.plate.transform();
    let dark = Stroke { width: 3.2, line_join: tiny_skia::LineJoin::Round, ..Default::default() };
    sh.pm.stroke_path(board, &paint_c((6, 10, 30), 0.42), &dark, t, Some(m));
    let rim = Stroke { width: 1.1, line_join: tiny_skia::LineJoin::Round, ..Default::default() };
    sh.pm.stroke_path(board, &paint_c((4, 6, 20), 0.55), &rim, t, Some(m));
    // Light from the top left along the top and left edges, just inside.
    let lit = Stroke { width: 0.9, ..Default::default() };
    let inset = Transform::from_translate(1.3, 1.3);
    let mut top = PathBuilder::new();
    top.move_to(0.0, 0.0);
    top.line_to(LW, 0.0);
    sh.pm.stroke_path(&top.finish().unwrap(), &paint_c((200, 212, 255), 0.22), &lit, t.pre_concat(inset), Some(m));
    // Worn corners: the dye rubbed thin.
    for (cx, cy) in [(LW, 0.0), (LW, LH), (0.0, 0.0), (0.0, LH)] {
        for k in 0..3 {
            let r = 7.0 - k as f32 * 2.0;
            sh.pm.fill_path(&circle(cx, cy, r), &paint_c((150, 160, 200), 0.06), FillRule::Winding, t, Some(m));
        }
    }
}

/// The cover: WHY I / MADE / IRIS stamped in, the iris, and the maker's name on tape.
fn cover(sh: &mut Sheet, s: f32) {
    // The spine's hinge, and the stitching round the edge.
    fill(sh, &rect(0.0, 0.0, 12.0, LH), Transform::identity(), (10, 14, 40), 0.35);
    stroke(sh, &line(12.5, 4.0, 12.5, LH - 4.0), Transform::identity(), 0.8, (10, 14, 40), 0.5);
    let st = Stroke { width: 0.7, dash: tiny_skia::StrokeDash::new(vec![3.0, 2.4], 0.0), ..Default::default() };
    let inner = rect(18.0, 7.0, LW - 25.0, LH - 14.0);
    sh.pm.stroke_path(&inner, &paint_c((170, 182, 232), 0.45), &st, sh.plate.transform(), None);
    caps(sh, "IRIS", 7.0, 600.0, 26.0, 26.0, 1.0, (226, 230, 246), 0.8);
    caps(sh, "2026", 7.0, 600.0, LW - 22.0 - caps_w("2026", 7.0, 600.0, 1.0), 26.0, 1.0, (226, 230, 246), 0.8);
    // The title, pressed into the leather in pale foil, the grain running through each letter
    // (set on a clear sheet, then stamped like the iris).
    let lines = ["WHY I", "MADE"];
    let size = 34.0;
    let mut letters = Sheet::new(sh.plate, 0.0, 0.0, 0.0);
    for (i, l) in lines.iter().enumerate() {
        let w = caps_w(l, size, 760.0, 0.5);
        let x = 12.0 + (LW - 12.0 - w) / 2.0;
        let base = 76.0 + i as f32 * size * 0.92;
        caps(&mut letters, l, size, 760.0, x, base, 0.5, (240, 238, 244), 1.0);
    }
    let (lw, lh) = sh.plate.px();
    deboss(sh, &crate::meadow_kit::straight(&letters.pm), lw, lh, 0.0, 0.0, s);
    // "IRIS", the third line, in the wordmark's letters, each worked into the leather its own way.
    title_iris(sh, 12.0 + (LW - 12.0) / 2.0, 76.0 + 2.0 * size * 0.92, s);
    // The iris, with Iris's star tucked against it.
    cover_flower(sh, s);
    // The maker's name, stitched into the bottom right corner.
    cover_name(sh, s);
}

/// White paint on a clear sheet the cover's size, as straight RGBA, for `press` or `paint_pen`.
fn clear_sheet(sh: &Sheet, draw: impl FnOnce(&mut Sheet)) -> Vec<u8> {
    let mut t = Sheet::new(sh.plate, 0.0, 0.0, 0.0);
    draw(&mut t);
    crate::meadow_kit::straight(&t.pm)
}

/// The cover's iris in white paint pen with navy lines, worn thin in places, centred on the
/// cover; Iris's star in pink foil tucked against its upper left petals.
fn cover_flower(sh: &mut Sheet, s: f32) {
    const PINK_FOIL: [f32; 3] = [238.0, 138.0, 180.0];
    let fs = 96.0;
    let (fw, fh, rgba) = crate::rig::flower(fs, crate::rig::Crop::Bloom, true, s);
    // Where the flower's ink actually is, so it centres by what you see, not by its box.
    let (mut x0, mut x1, mut y0, mut y1) = (fw, 0u32, fh, 0u32);
    for y in 0..fh {
        for x in 0..fw {
            if rgba[((y * fw + x) * 4 + 3) as usize] > 40 {
                x0 = x0.min(x);
                x1 = x1.max(x);
                y0 = y0.min(y);
                y1 = y1.max(y);
            }
        }
    }
    let (ink_l, ink_r, ink_t, ink_b) = (x0 as f32 / s, x1 as f32 / s, y0 as f32 / s, y1 as f32 / s);
    let middle = 12.0 + (LW - 12.0) / 2.0;
    let fx = middle - (ink_l + ink_r) / 2.0;
    let fy = 166.0;
    // One solid shape in paint pen, like the I and S above it: the screen's dots closed up into
    // white paint, the pen lines navy, the paint rubbed thin in places.
    let (w, h) = (fw as usize, fh as usize);
    let inside: Vec<u8> = rgba.chunks_exact(4).map(|p| (p[3] > 40) as u8).collect();
    let r = (1.4 * s).ceil() as usize;
    let solid = morph(&morph(&inside, w, h, r, false), w, h, r, true);
    let paint: Vec<u8> = rgba.chunks_exact(4).zip(&solid).flat_map(|(p, &m)| {
        let l = (p[0] as u32 + p[1] as u32 + p[2] as u32) / 3;
        if m == 0 { [0, 0, 0, 0] } else if p[3] > 100 && l < 90 { [20, 24, 60, 255] } else { [244, 242, 236, 255] }
    }).collect();
    let (lw, lh) = sh.plate.px();
    paint_pen(sh, &paint, fw, fh, fx, fy, s, 0.4);
    // The star just off the top left petals.
    let (scx, scy) = (fx + ink_l + (ink_r - ink_l) * 0.12, fy + ink_t + (ink_b - ink_t) * 0.12);
    let star = clear_sheet(sh, |t| crate::star::fill_sheet(t, Transform::identity(), scx, scy, 8.5, (244, 242, 246), 1.0));
    press(sh, &star, lw, lh, 0.0, 0.0, s, PINK_FOIL, false);
}

/// The maker's name sewn into the bottom right corner the way jeans are: thick gold thread in
/// heavy, uneven stitches along each letter's single line, pulled down into the leather.
fn cover_name(sh: &mut Sheet, _s: f32) {
    let font = ROCK_SALT;
    // As wide as the corner allows, no taller than the title's letters.
    let want = 92.0;
    // Thread and stitches in proportion to the letters.
    let u = want / 136.0;
    let Some(probe) = raster::text_path(font, 10.0, "Abhishek", 0.0, 0.0, 0.0) else { return };
    let size = (want / probe.bounds().width() * 10.0).min(34.0);
    let Some(probe) = raster::text_path(font, size, "Abhishek", 0.0, 0.0, 0.0) else { return };
    let b = probe.bounds();
    let (x, base) = (LW - 22.0 - b.right(), LH - 22.0 - b.bottom());
    static NAME_LINES: OnceLock<Vec<Vec<(f32, f32)>>> = OnceLock::new();
    let lines = NAME_LINES.get_or_init(|| centre_lines(font, size, "Abhishek", x, base, 6.0));
    // The thread pulls the leather down into a channel along its line: a shadow on the channel's
    // top-left wall, light catching the far wall, the bottom darkened where it's pressed.
    let channel = |sh: &mut Sheet, dx: f32, dy: f32, w: f32, c: Rgb8, a: f32| {
        let st = Stroke { width: w, line_cap: LineCap::Round, line_join: tiny_skia::LineJoin::Round, ..Default::default() };
        let mut pb = PathBuilder::new();
        for poly in lines {
            pb.move_to(poly[0].0 + dx, poly[0].1 + dy);
            for p in &poly[1..] {
                pb.line_to(p.0 + dx, p.1 + dy);
            }
        }
        if let Some(path) = pb.finish() {
            let t = sh.plate.transform();
            sh.pm.stroke_path(&path, &paint_c(c, a), &st, t, None);
        }
    };
    channel(sh, 0.6 * u, 0.8 * u, 3.6 * u, (170, 186, 245), 0.22);
    channel(sh, -0.45 * u, -0.55 * u, 3.6 * u, (4, 6, 22), 0.4);
    channel(sh, 0.0, 0.0, 3.0 * u, (14, 20, 56), 0.45);
    for (i, poly) in lines.iter().enumerate() {
        sew(sh, poly, i as u32 * 7919 + 13, u);
    }
}

/// The maker's name's hand (Rock Salt, Apache 2.0, `LICENSE-RockSalt.txt`).
const ROCK_SALT: &[u8] = include_bytes!("../../../Sources/Iris/Resources/Fonts/RockSalt-Regular.ttf");

/// The single lines a pen would draw for `text`: its glyphs filled into a mask at `k` pixels per
/// point, thinned to one pixel wide (Zhang–Suen), and walked into polylines, in points.
fn centre_lines(font: &[u8], size: f32, text: &str, x: f32, base: f32, k: f32) -> Vec<Vec<(f32, f32)>> {
    let Some(p) = raster::text_path(font, size, text, 0.0, 0.0, 0.0) else { return Vec::new() };
    let b = p.bounds();
    let pad = 3.0;
    let (w, h) = (((b.width() + 2.0 * pad) * k).ceil() as usize, ((b.height() + 2.0 * pad) * k).ceil() as usize);
    let Some(mut pm) = Pixmap::new(w as u32, h as u32) else { return Vec::new() };
    let t = Transform::from_translate(pad - b.left(), pad - b.top()).post_scale(k, k);
    pm.fill_path(&p, &paint_c((255, 255, 255), 1.0), FillRule::Winding, t, None);
    let mut on: Vec<u8> = pm.data().chunks_exact(4).map(|q| (q[3] > 127) as u8).collect();
    thin(&mut on, w, h);
    let to_pt = |i: usize| ((i % w) as f32 / k - pad + b.left() + x, (i / w) as f32 / k - pad + b.top() + base);
    let nbrs = |i: usize, on: &[u8]| -> Vec<usize> {
        let (cx, cy) = ((i % w) as i64, (i / w) as i64);
        let mut v = Vec::new();
        for dy in -1i64..=1 {
            for dx in -1i64..=1 {
                let (nx, ny) = (cx + dx, cy + dy);
                if (dx, dy) == (0, 0) || nx < 0 || ny < 0 || nx as usize >= w || ny as usize >= h || on[ny as usize * w + nx as usize] == 0 {
                    continue;
                }
                // A diagonal step only where no square step goes round it, so a staircase is
                // one line, not a string of forks.
                if dx != 0 && dy != 0 && (on[cy as usize * w + nx as usize] == 1 || on[ny as usize * w + cx as usize] == 1) {
                    continue;
                }
                v.push(ny as usize * w + nx as usize);
            }
        }
        v
    };
    let mut used = std::collections::HashSet::new();
    let edge = |a: usize, b: usize| (a.min(b), a.max(b));
    let mut chains: Vec<Vec<usize>> = Vec::new();
    // From the ends and forks first, then whatever closed loops are left.
    for pass in 0..2 {
        for i in 0..w * h {
            if on[i] == 0 {
                continue;
            }
            let deg = nbrs(i, &on).len();
            if (pass == 0) == (deg == 2) {
                continue;
            }
            for n in nbrs(i, &on) {
                if used.contains(&edge(i, n)) {
                    continue;
                }
                used.insert(edge(i, n));
                let mut chain = vec![i, n];
                let (mut prev, mut cur) = (i, n);
                while nbrs(cur, &on).len() == 2 || pass == 1 {
                    let Some(next) = nbrs(cur, &on).into_iter().find(|&m| m != prev && !used.contains(&edge(cur, m))) else { break };
                    used.insert(edge(cur, next));
                    chain.push(next);
                    (prev, cur) = (cur, next);
                }
                chains.push(chain);
            }
        }
    }
    // Little spurs off a fork (a dead end within a point of it) are thinning's noise, not strokes.
    chains.retain(|c| {
        let dead = nbrs(c[0], &on).len() == 1 || nbrs(*c.last().unwrap(), &on).len() == 1;
        !(dead && (c.len() as f32) < 1.2 * k)
    });
    chains
        .into_iter()
        .map(|c| {
            let pts: Vec<(f32, f32)> = c.into_iter().map(to_pt).collect();
            // Smooth out the pixel stairs.
            (0..pts.len())
                .map(|j| {
                    let (a, z) = (j.saturating_sub(3), (j + 3).min(pts.len() - 1));
                    let n = (z - a + 1) as f32;
                    let (sx, sy) = pts[a..=z].iter().fold((0.0, 0.0), |acc, p| (acc.0 + p.0, acc.1 + p.1));
                    (sx / n, sy / n)
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Zhang–Suen thinning of a 0/1 mask, in place.
fn thin(m: &mut [u8], w: usize, h: usize) {
    loop {
        let mut changed = false;
        for step in 0..2 {
            let mut kill = Vec::new();
            for y in 1..h.saturating_sub(1) {
                for x in 1..w.saturating_sub(1) {
                    let i = y * w + x;
                    if m[i] == 0 {
                        continue;
                    }
                    let p = [m[i - w], m[i - w + 1], m[i + 1], m[i + w + 1], m[i + w], m[i + w - 1], m[i - 1], m[i - w - 1]];
                    let b: u8 = p.iter().sum();
                    let a = (0..8).filter(|&k| p[k] == 0 && p[(k + 1) % 8] == 1).count();
                    let ok = if step == 0 { p[0] * p[2] * p[4] == 0 && p[2] * p[4] * p[6] == 0 } else { p[0] * p[2] * p[6] == 0 && p[0] * p[4] * p[6] == 0 };
                    if (2..=6).contains(&b) && a == 1 && ok {
                        kill.push(i);
                    }
                }
            }
            changed |= !kill.is_empty();
            for i in kill {
                m[i] = 0;
            }
        }
        if !changed {
            break;
        }
    }
}

/// A hash in 0..1, for the stitches' unevenness.
fn jitter(a: u32, b: u32) -> f32 {
    let mut v = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77) ^ 0x2545_F491;
    v ^= v >> 15;
    v = v.wrapping_mul(0x2C1B_3C6D);
    v ^= v >> 12;
    (v & 0xFFFF) as f32 / 65535.0
}

/// Sews along a polyline in thick jeans thread: uneven stitches, each a plied twist of gold that
/// swells in the middle and pinches where it dives into its needle hole, the leather puckered
/// into a shadow under it.
fn sew(sh: &mut Sheet, poly: &[(f32, f32)], seed: u32, u: f32) {
    const GOLD: Rgb8 = (255, 204, 64);
    const GOLD_DARK: Rgb8 = (176, 112, 18);
    const GOLD_LIGHT: Rgb8 = (255, 246, 196);
    const HOLE: Rgb8 = (6, 8, 26);
    let on = |k: u32| 3.6 * u * (0.8 + 0.4 * jitter(seed, k * 2));
    let off = |k: u32| 1.25 * u * (0.6 + 0.8 * jitter(seed, k * 2 + 1));
    // Where the line is `d` along it, and which way it's going.
    let mut acc = vec![0.0f32];
    for s in poly.windows(2) {
        acc.push(acc.last().unwrap() + ((s[1].0 - s[0].0).powi(2) + (s[1].1 - s[0].1).powi(2)).sqrt());
    }
    let total = *acc.last().unwrap();
    let at = |d: f32| -> (f32, f32) {
        let j = acc.partition_point(|&a| a <= d).clamp(1, poly.len() - 1);
        let (a0, a1) = (acc[j - 1], acc[j]);
        let t = if a1 > a0 { (d - a0) / (a1 - a0) } else { 0.0 };
        (poly[j - 1].0 + (poly[j].0 - poly[j - 1].0) * t, poly[j - 1].1 + (poly[j].1 - poly[j - 1].1) * t)
    };
    let id = Transform::identity();
    let mut d = off(0) * 0.5;
    let mut k = 0u32;
    while d < total - 0.6 {
        let len = on(k).min(total - d);
        let wob = |n: u32| (jitter(seed ^ 0xA5A5, k * 4 + n) - 0.5) * 0.7 * u;
        let (a, b) = (at(d), at(d + len));
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l = (dx * dx + dy * dy).sqrt().max(0.01);
        let (nx, ny) = (-dy / l, dx / l);
        let a = (a.0 + nx * wob(0), a.1 + ny * wob(0));
        let b = (b.0 + nx * wob(1), b.1 + ny * wob(1));
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l = (dx * dx + dy * dy).sqrt();
        if l < 0.4 * u {
            d += len + off(k + 1);
            k += 1;
            continue;
        }
        let (ux, uy, nx, ny) = (dx / l, dy / l, -dy / l, dx / l);
        let half = 0.82 * u.sqrt() * (0.85 + 0.3 * jitter(seed, k * 3 + 7));
        // A lens from a to b, `hw` at its widest.
        let lens = |hw: f32, ox: f32, oy: f32| -> Path {
            let mut pb = PathBuilder::new();
            let n = 10;
            for i in 0..=n {
                let t = i as f32 / n as f32;
                let r = hw * (t * PI).sin().max(0.0).powf(0.3);
                let (px, py) = (a.0 + dx * t + nx * r + ox, a.1 + dy * t + ny * r + oy);
                if i == 0 { pb.move_to(px, py) } else { pb.line_to(px, py) }
            }
            for i in (0..=n).rev() {
                let t = i as f32 / n as f32;
                let r = hw * (t * PI).sin().max(0.0).powf(0.3);
                pb.line_to(a.0 + dx * t - nx * r + ox, a.1 + dy * t - ny * r + oy);
            }
            pb.close();
            pb.finish().unwrap_or_else(|| circle(a.0, a.1, 0.1))
        };
        // The leather pulled down round it, and the holes.
        fill(sh, &lens(half + 0.6, 0.45, 0.8), id, HOLE, 0.3);
        for (hx, hy) in [a, b] {
            fill(sh, &circle(hx, hy, 0.55), id, HOLE, 0.7);
        }
        // The thread: its shaded underside, the gold, the light along its top.
        fill(sh, &lens(half, 0.0, 0.0), id, GOLD_DARK, 1.0);
        fill(sh, &lens(half * 0.92, -0.1, -0.16), id, GOLD, 1.0);
        // The ply's twist, little diagonals across it.
        let plies = (l / 1.5).round().max(1.0) as i32;
        for q in 0..plies {
            let t = (q as f32 + 0.5) / plies as f32;
            let r = half * 0.8 * (t * PI).sin().max(0.0).powf(0.3);
            let (cx, cy) = (a.0 + dx * t, a.1 + dy * t);
            let sk = 0.6;
            stroke(sh, &line(cx - nx * r - ux * sk, cy - ny * r - uy * sk, cx + nx * r + ux * sk, cy + ny * r + uy * sk), id, 0.3, GOLD_DARK, 0.35);
        }
        let hl = |t: f32| (a.0 + dx * t - nx * half * 0.35 - 0.1, a.1 + dy * t - ny * half * 0.35 - 0.15);
        let (h0, h1) = (hl(0.25), hl(0.7));
        stroke(sh, &line(h0.0, h0.1, h1.0, h1.1), id, 0.55, GOLD_LIGHT, 0.6);
        d += len + off(k + 1);
        k += 1;
    }
}

/// A path as polylines, one per contour, its curves cut into short straight steps.
fn polylines(p: &Path) -> Vec<Vec<(f32, f32)>> {
    use tiny_skia::PathSegment;
    let mut out: Vec<Vec<(f32, f32)>> = Vec::new();
    let mut cur: Vec<(f32, f32)> = Vec::new();
    let mut last = (0.0, 0.0);
    let mut start = (0.0, 0.0);
    for seg in p.segments() {
        match seg {
            PathSegment::MoveTo(pt) => {
                if cur.len() > 1 {
                    out.push(std::mem::take(&mut cur));
                }
                cur.clear();
                last = (pt.x, pt.y);
                start = last;
                cur.push(last);
            }
            PathSegment::LineTo(pt) => {
                last = (pt.x, pt.y);
                cur.push(last);
            }
            PathSegment::QuadTo(c, pt) => {
                for k in 1..=8 {
                    let t = k as f32 / 8.0;
                    let u = 1.0 - t;
                    cur.push((u * u * last.0 + 2.0 * u * t * c.x + t * t * pt.x, u * u * last.1 + 2.0 * u * t * c.y + t * t * pt.y));
                }
                last = (pt.x, pt.y);
            }
            PathSegment::CubicTo(c1, c2, pt) => {
                for k in 1..=10 {
                    let t = k as f32 / 10.0;
                    let u = 1.0 - t;
                    let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                    cur.push((a * last.0 + b * c1.x + c * c2.x + d * pt.x, a * last.1 + b * c1.y + c * c2.y + d * pt.y));
                }
                last = (pt.x, pt.y);
            }
            PathSegment::Close => {
                cur.push(start);
                last = start;
            }
        }
    }
    if cur.len() > 1 {
        out.push(cur);
    }
    out
}

/// The cover's third line, "IRIS", centred on `cx` with its baseline at `base`: the wordmark's
/// letters (fat I, hollow R, small i, hollow S) in Iris's hand, each worked into the leather its
/// own way, never laid on top: the I and the S in white paint pen (catching the grain's high
/// spots), the R pressed in pink foil, the small i in sunflower foil.
fn title_iris(sh: &mut Sheet, cx: f32, base: f32, s: f32) {
    use crate::letters::Style;
    const PINK_FOIL: [f32; 3] = [238.0, 138.0, 180.0];
    const SUN_FOIL: [f32; 3] = [242.0, 193.0, 78.0];
    let size = 46.0;
    let (each, pw, ph, w, h) = crate::letters::hand_word_letters_rgba("IRIS", size, 4, &[Style::Fat, Style::Hollow, Style::Small, Style::Hollow], 1.6, s);
    let (x, y) = (cx - w / 2.0, base - h * 0.72);
    for (i, mut rgba) in each.into_iter().enumerate() {
        fat_to_foil(&mut rgba, pw, ph, (size * 0.07 * s).ceil() as usize);
        match i {
            1 => press(sh, &rgba, pw, ph, x, y, s, PINK_FOIL, false),
            2 => press(sh, &rgba, pw, ph, x, y, s, SUN_FOIL, false),
            _ => paint_pen(sh, &rgba, pw, ph, x, y, s, 0.0),
        }
    }
}

/// Ink areas thicker than `r` pixels (a fat letter's body, not a pen line) turned paper-pale,
/// keeping their coverage: a morphological opening of the dark ink.
fn fat_to_foil(rgba: &mut [u8], w: u32, h: u32, r: usize) {
    let (w, h) = (w as usize, h as usize);
    let dark: Vec<u8> = rgba.chunks_exact(4).map(|p| (p[3] > 128 && (p[0] as i32 - p[1] as i32) < 50) as u8).collect();
    let opened = morph(&morph(&dark, w, h, r, true), w, h, r, false);
    for (i, p) in rgba.chunks_exact_mut(4).enumerate() {
        if opened[i] == 1 && p[3] > 0 {
            p[0] = 240;
            p[1] = 238;
            p[2] = 244;
        }
    }
}

/// Separable min (erode, `keep_min`) or max (dilate) of a 0/1 mask over a (2r+1) square.
fn morph(src: &[u8], w: usize, h: usize, r: usize, keep_min: bool) -> Vec<u8> {
    let mut tmp = vec![0u8; w * h];
    let mut out = vec![0u8; w * h];
    for y in 0..h {
        for x in 0..w {
            let (a, b) = (x.saturating_sub(r), (x + r).min(w - 1));
            let row = &src[y * w + a..=y * w + b];
            tmp[y * w + x] = if keep_min { *row.iter().min().unwrap() } else { *row.iter().max().unwrap() };
        }
    }
    for y in 0..h {
        let (a, b) = (y.saturating_sub(r), (y + r).min(h - 1));
        for x in 0..w {
            let col = (a..=b).map(|yy| tmp[yy * w + x]);
            out[y * w + x] = if keep_min { col.min().unwrap() } else { col.max().unwrap() };
        }
    }
    out
}

/// Soft patches in 0..1 about `cell` points across (value noise), for paint that has worn off.
fn wear_noise(x: f32, y: f32, cell: f32) -> f32 {
    let h = |i: i32, j: i32| {
        let mut v = (i as u32).wrapping_mul(0x9E37_79B1) ^ (j as u32).wrapping_mul(0x85EB_CA77);
        v ^= v >> 15;
        v = v.wrapping_mul(0x2C1B_3C6D);
        v ^= v >> 12;
        (v & 0xFFFF) as f32 / 65535.0
    };
    let (gx, gy) = (x / cell, y / cell);
    let (i, j) = (gx.floor() as i32, gy.floor() as i32);
    let (fx, fy) = (gx - i as f32, gy - j as f32);
    let (sx, sy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let top = h(i, j) + (h(i + 1, j) - h(i, j)) * sx;
    let bot = h(i, j + 1) + (h(i + 1, j + 1) - h(i, j + 1)) * sx;
    top + (bot - top) * sy
}

/// Tight non-zero alpha bounding box `(x0, y0, x1_incl, y1_incl)` of straight RGBA.
fn alpha_bbox(rgba: &[u8], w: u32, h: u32) -> Option<(i64, i64, i64, i64)> {
    let (mut x0, mut y0, mut x1, mut y1) = (w as i64, h as i64, -1i64, -1i64);
    let wu = w as usize;
    for y in 0..h as usize {
        let row = &rgba[y * wu * 4..(y + 1) * wu * 4];
        for x in 0..wu {
            if row[x * 4 + 3] > 0 {
                let (xi, yi) = (x as i64, y as i64);
                x0 = x0.min(xi);
                x1 = x1.max(xi);
                y0 = y0.min(yi);
                y1 = y1.max(yi);
            }
        }
    }
    (x1 >= x0).then_some((x0, y0, x1, y1))
}

/// White paint pen on the leather: thick where the grain stands up, skipping its low spots, so
/// the letters wear the leather's texture.
fn paint_pen(sh: &mut Sheet, rgba: &[u8], fw: u32, fh: u32, x: f32, y: f32, s: f32, wear: f32) {
    let Some((bx0, by0, bx1, by1)) = alpha_bbox(rgba, fw, fh) else { return };
    let lum = |r: f32, g: f32, b: f32| 0.299 * r + 0.587 * g + 0.114 * b;
    let base = lum(LEATHER.0 as f32, LEATHER.1 as f32, LEATHER.2 as f32);
    let (sw, shh) = sh.plate.px();
    let (ox, oy) = ((x * s).round() as i64, (y * s).round() as i64);
    let data = sh.pm.data_mut();
    for fy in by0..=by1 {
        let py = oy + fy;
        if py < 0 || py >= shh as i64 {
            continue;
        }
        for fx in bx0..=bx1 {
            let px = ox + fx;
            if px < 0 || px >= sw as i64 {
                continue;
            }
            let j = ((fy * fw as i64 + fx) * 4) as usize;
            let a = rgba[j + 3] as f32 / 255.0;
            if a <= 0.0 {
                continue;
            }
            let i = ((py * sw as i64 + px) * 4) as usize;
            let g = lum(data[i] as f32, data[i + 1] as f32, data[i + 2] as f32) / base;
            // Paint takes on the high grain, misses the low.
            let mut take = ((g - 0.72) / 0.35).clamp(0.0, 1.0);
            if wear > 0.0 {
                // Rubbed thin in patches, as paint gets where a hand rests on the cover.
                let (qx, qy) = (px as f32 / s, py as f32 / s);
                let n = 0.6 * wear_noise(qx, qy, 9.0) + 0.4 * wear_noise(qx + 31.0, qy + 17.0, 3.5);
                take *= (1.0 - wear * ((0.62 - n) / 0.22).clamp(0.0, 1.0)).max(0.0);
            }
            let src = [rgba[j] as f32, rgba[j + 1] as f32, rgba[j + 2] as f32];
            let t = (lum(src[0], src[1], src[2]) / 255.0).clamp(0.0, 1.0);
            let paint = if t < 0.35 { [24.0, 30.0, 70.0] } else { [244.0, 242.0, 236.0] };
            for k in 0..3 {
                let v = data[i + k] as f32;
                data[i + k] = (v + (paint[k] - v) * a * take * 0.95).clamp(0.0, 255.0) as u8;
            }
        }
    }
}

/// The iris pressed into the leather, as the star is into the paper on Iris's icon: the flower's
/// own inks laid into the grain (the pebbles show through every petal), a shadow along the
/// inner edge the light can't reach and a lit lip opposite. `rgba` is straight, `fw`×`fh`
/// pixels, placed at (`x`, `y`) points. Runs once, on the cover's cached print.
fn deboss(sh: &mut Sheet, rgba: &[u8], fw: u32, fh: u32, x: f32, y: f32, s: f32) {
    press(sh, rgba, fw, fh, x, y, s, [226.0, 224.0, 234.0], false);
}

/// `deboss` with its foil's colour, or raised (`raised`: lit on the top left, shadowed bottom
/// right, as an emboss stands up out of the leather).
#[allow(clippy::too_many_arguments)]
fn press(sh: &mut Sheet, rgba: &[u8], fw: u32, fh: u32, x: f32, y: f32, s: f32, foil: [f32; 3], raised: bool) {
    let Some((bx0, by0, bx1, by1)) = alpha_bbox(rgba, fw, fh) else { return };
    let lum = |r: f32, g: f32, b: f32| 0.299 * r + 0.587 * g + 0.114 * b;
    let base = lum(LEATHER.0 as f32, LEATHER.1 as f32, LEATHER.2 as f32);
    let (sw, sh_h) = sh.plate.px();
    let (ox, oy) = ((x * s).round() as i64, (y * s).round() as i64);
    let (fw, fh) = (fw as i64, fh as i64);
    let alpha = |fx: i64, fy: i64| -> f32 {
        if fx < 0 || fy < 0 || fx >= fw || fy >= fh { 0.0 } else { rgba[((fy * fw + fx) * 4 + 3) as usize] as f32 / 255.0 }
    };
    // How deep it's pressed: the shadow's and the lip's width.
    let d = (1.8 * s).round().max(1.0) as i64;
    let data = sh.pm.data_mut();
    for fy in (by0 - d).max(-d)..=(by1 + d).min(fh + d - 1) {
        let py = oy + fy;
        if py < 0 || py >= sh_h as i64 {
            continue;
        }
        for fx in (bx0 - d).max(-d)..=(bx1 + d).min(fw + d - 1) {
            let px = ox + fx;
            if px < 0 || px >= sw as i64 {
                continue;
            }
            let i = ((py * sw as i64 + px) * 4) as usize;
            if data[i + 3] < 255 {
                continue;
            }
            let a = alpha(fx, fy);
            let (mut shadow, mut lip) = ((a - alpha(fx - d, fy - d)).max(0.0), (a - alpha(fx + d, fy + d)).max(0.0));
            if raised {
                std::mem::swap(&mut shadow, &mut lip);
            }
            if a <= 0.0 && shadow <= 0.0 && lip <= 0.0 {
                continue;
            }
            let mut c = [data[i] as f32, data[i + 1] as f32, data[i + 2] as f32];
            if a > 0.0 {
                let grain = (lum(c[0], c[1], c[2]) / base).clamp(0.78, 1.22);
                // Two inks, as a foil stamp has: the flower's light parts in the title's pale
                // foil (no pink on the leather), its lines pressed deep into it.
                let j = ((fy * fw + fx) * 4) as usize;
                let t = (lum(rgba[j] as f32, rgba[j + 1] as f32, rgba[j + 2] as f32) / 255.0).clamp(0.0, 1.0);
                let t = ((t - 0.18) / 0.6).clamp(0.0, 1.0);
                let deep = [LEATHER.0 as f32 * 0.42, LEATHER.1 as f32 * 0.42, LEATHER.2 as f32 * 0.5];
                for k in 0..3 {
                    let ink = (deep[k] + (foil[k] - deep[k]) * t) * grain;
                    c[k] += (ink - c[k]) * a * 0.92;
                }
            }
            for v in c.iter_mut() {
                *v *= 1.0 - 0.62 * shadow;
                *v += (255.0 - *v) * 0.34 * lip;
            }
            data[i] = c[0].clamp(0.0, 255.0) as u8;
            data[i + 1] = c[1].clamp(0.0, 255.0) as u8;
            data[i + 2] = c[2].clamp(0.0, 255.0) as u8;
        }
    }
}

/// Page 3 (`EndL`) before the IRIS stickers and gutter shade are laid on it: cached once per scale
/// so cutting IRIS anew (every 2.6 s) never re-runs `soak`, `ghost`, `graph_paper`, or `grain`.
fn page_bare_end_l_px(s: f32) -> std::rc::Rc<Pixmap> {
    raw(format!("bare-end-l-{s}"), || {
        let mut sh = Sheet::new(Plate { w: PW, h: PH, scale: s }, 0.0, 0.0, 0.0);
        fill(&mut sh, &rect(0.0, 0.0, PW, PH), Transform::identity(), (253, 249, 242), 1.0);
        graph_paper(&mut sh);
        if let Some(back) = Leaf::EndL.back() {
            let g = soak::ghost(&written_px(back, s), s);
            sh.pm.draw_pixmap(0, 0, g.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        }
        let mut ink_px = (*written_px(Leaf::EndL, s)).clone();
        let (smears, thumbs) = Leaf::EndL.handled();
        soak::soak(&mut ink_px, s, &smears, &thumbs, Leaf::EndL as u32 * 977 + 13);
        sh.pm.draw_pixmap(0, 0, ink_px.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        let grain = riso::grain_rgba(PW, PH, s, 0.32);
        lay(&mut sh, &grain, None);
        sh.pm
    })
}

/// A page, printed: paper with its grain, what's on it, and the shadow toward the spine.
fn page(leaf: Leaf, s: f32) -> Pixmap {
    let mut sh = Sheet::new(Plate { w: PW, h: PH, scale: s }, 0.0, 0.0, 0.0);
    if leaf == Leaf::EndL {
        sh.pm = (*page_bare_end_l_px(s)).clone();
        if DRAWN_STICKER {
            let (x, y, w, h, deg) = DRAWN_AT;
            holo_sticker(&mut sh, s, x, y, w, h, deg);
        } else if let Some(c) = stuck() {
            super::glitter::lay(&mut sh, s, c);
        }
    } else {
        fill(&mut sh, &rect(0.0, 0.0, PW, PH), Transform::identity(), (253, 249, 242), 1.0);
        // Every white page is lab paper; page 1 is printed pink over it, ruled.
        if leaf == Leaf::WantL {
            want::paper_left(&mut sh);
        } else {
            graph_paper(&mut sh);
        }
        // The last page is the maker's: black paper pasted in, written in silver.
        let silver = leaf == Leaf::EndR;
        if silver {
            silver::paper(&mut sh, s);
        }
        // The other side of the leaf, showing through.
        if let Some(back) = leaf.back() {
            let g = soak::ghost(&written_px(back, s), s);
            sh.pm.draw_pixmap(0, 0, g.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        }
        // The page's own ink, sat into the paper.
        let mut ink_px = (*written_px(leaf, s)).clone();
        if silver {
            silver::ink(&mut ink_px, s);
        } else {
            let (smears, thumbs) = leaf.handled();
            soak::soak(&mut ink_px, s, &smears, &thumbs, leaf as u32 * 977 + 13);
        }
        sh.pm.draw_pixmap(0, 0, ink_px.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        // The maker's link, in the pink glitter pen.
        if silver {
            let pink = pink_link_px(s, false);
            sh.pm.draw_pixmap(0, 0, (*pink).as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        }
        let grain = riso::grain_rgba(PW, PH, s, 0.32);
        lay(&mut sh, &grain, None);
    }
    // The gutter: the page curving down into the spine.
    let left_side = leaf.left_side();
    for k in 0..12 {
        let x = if left_side { PW - 1.0 - k as f32 } else { k as f32 };
        let a = 0.2 * (1.0 - k as f32 / 12.0).powi(2);
        fill(&mut sh, &rect(x, 0.0, 1.0, PH), Transform::identity(), (60, 40, 30), a);
    }
    sh.pm
}

/// A pale colour of the rainbow, `t` of the way round, for a glitter flake.
fn glitter_tint(t: f32) -> [f32; 3] {
    let a = t * std::f32::consts::TAU;
    [0.86 + 0.14 * a.cos(), 0.86 + 0.14 * (a - 2.09).cos(), 0.86 + 0.14 * (a - 4.19).cos()]
}

/// What's written and drawn on a page, on its own (clear where the paper shows).
fn written_px(leaf: Leaf, s: f32) -> std::rc::Rc<Pixmap> {
    raw(format!("written-{}-{s}", leaf.base_key()), || {
        let mut sh = Sheet::new(Plate { w: PW, h: PH, scale: s }, 0.0, 0.0, 0.0);
        match leaf {
            Leaf::WantL => want_left(&mut sh, s),
            Leaf::WantR => want_right(&mut sh, s),
            Leaf::EndL => end_left(&mut sh, s),
            Leaf::EndR => end_right(&mut sh, s),
            Leaf::Cover => {}
        }
        sh.pm
    })
}

fn graph_paper(sh: &mut Sheet) {
    let mut n = 0;
    let mut x = 6.0;
    while x < PW {
        stroke(sh, &line(x, 0.0, x, PH), Transform::identity(), 0.45, SKY_PEN, if n % 5 == 0 { 0.26 } else { 0.13 });
        x += 9.0;
        n += 1;
    }
    let mut n = 0;
    let mut y = 6.0;
    while y < PH {
        stroke(sh, &line(0.0, y, PW, y), Transform::identity(), 0.45, SKY_PEN, if n % 5 == 0 { 0.26 } else { 0.13 });
        y += 9.0;
        n += 1;
    }
}

// MARK: - 01 what I wanted

/// Page 1, the pink one: the story written by hand, marked up and signed off (`want`).
fn want_left(sh: &mut Sheet, _s: f32) {
    want::draw_left(sh);
}

/// Page 2, lab paper: "so… why not make my own?", doodled round (`want`).
fn want_right(sh: &mut Sheet, _s: f32) {
    want::draw_right(sh);
}

fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> Path {
    crate::icons::rounded(x, y, w, h, r)
}

/// The flap's two faces as pictures (`inside`: folded out).
fn flap_front(s: f32) -> Img {
    picture("journal-flap-front", FW, PH, s, |sh| sh.pm = (*flap_px(false, s)).clone())
}

/// Its front once its page has turned over: out past the left page, no "open me".
fn flap_turned(s: f32) -> Img {
    picture("journal-flap-turned", FW, PH, s, |sh| sh.pm = (*flap_turned_px(s)).clone())
}

fn flap_turned_px(s: f32) -> std::rc::Rc<Pixmap> {
    raw(format!("flap-turned-{s}"), || {
        let mut sh = Sheet::new(Plate { w: FW, h: PH, scale: s }, 0.0, 0.0, 0.0);
        flap_front_face(&mut sh, s, false);
        sh.pm
    })
}

fn flap_inside(s: f32) -> Img {
    picture("journal-flap-inside", FW, PH, s, |sh| sh.pm = (*flap_px(true, s)).clone())
}

/// A face of the flap as pixels, for drawing it swinging.
fn flap_px(inside: bool, s: f32) -> std::rc::Rc<Pixmap> {
    raw(format!("flap-{inside}-{s}"), || {
        let mut sh = Sheet::new(Plate { w: FW, h: PH, scale: s }, 0.0, 0.0, 0.0);
        if inside { flap_inside_face(&mut sh, s) } else { flap_front_face(&mut sh, s, true) }
        sh.pm
    })
}

/// A page as it goes over in a turn: page 2 with the flap folded on it.
fn face_px(leaf: Leaf, s: f32) -> std::rc::Rc<Pixmap> {
    if !HAS_FLAP || leaf != Leaf::WantR {
        return page_px(leaf, s);
    }
    raw(format!("want-r-folded-{s}"), || {
        let mut sh = Sheet::new(Plate { w: PW, h: PH, scale: s }, 0.0, 0.0, 0.0);
        let q = tiny_skia::FilterQuality::Nearest;
        sh.pixmap_at(&page_px(Leaf::WantR, s), PW, PH, Transform::identity(), 1.0, q);
        sh.pixmap_at(&flap_px(false, s), FW, PH, Transform::from_translate(PW - FW, 0.0), 1.0, q);
        sh.pm
    })
}

/// The leaf with the flap out flat, as it goes over: page 2 and the flap's inside on its front,
/// the flap's front and page 3 on its back (in the order each reads lying open).
fn flap_leaf_px(front: bool, s: f32) -> std::rc::Rc<Pixmap> {
    raw(format!("flap-leaf-{front}-{}-{s}", stuck_key()), || {
        let mut sh = Sheet::new(Plate { w: PW + FW, h: PH, scale: s }, 0.0, 0.0, 0.0);
        let q = tiny_skia::FilterQuality::Nearest;
        if front {
            sh.pixmap_at(&page_px(Leaf::WantR, s), PW, PH, Transform::identity(), 1.0, q);
            sh.pixmap_at(&flap_px(true, s), FW, PH, Transform::from_translate(PW, 0.0), 1.0, q);
        } else {
            sh.pixmap_at(&flap_turned_px(s), FW, PH, Transform::identity(), 1.0, q);
            sh.pixmap_at(&page_px(Leaf::EndL, s), PW, PH, Transform::from_translate(FW, 0.0), 1.0, q);
        }
        sh.pm
    })
}

/// The flap, folded on the page: espresso card, IT HAD / TO BE, and (`hint`) "open me".
fn flap_front_face(sh: &mut Sheet, s: f32, hint: bool) {
    print(sh, &rect(0.0, 0.0, FW, PH), Transform::identity(), hue::I12, 91, 1.0);
    caps(sh, "IT HAD", 26.0, 760.0, 10.0, 54.0, 0.3, (252, 246, 240), 1.0);
    caps(sh, "TO BE", 26.0, 760.0, 10.0, 82.0, 0.3, (252, 246, 240), 1.0);
    if hint {
        hand(sh, "open me", 15.0, 12.0, PH - 22.0, ink::PINK, 1.0);
        let x = 12.0 + brush_w("open me", 15.0) + 6.0;
        let mut b = PathBuilder::new();
        b.move_to(x, PH - 27.0);
        b.line_to(x + 18.0, PH - 27.5);
        b.move_to(x + 12.0, PH - 32.0);
        b.line_to(x + 18.5, PH - 27.5);
        b.line_to(x + 12.0, PH - 23.0);
        stroke(sh, &b.finish().unwrap(), Transform::identity(), 1.4, ink::PINK, 1.0);
    }
    let grain = riso::grain_rgba(FW, PH, s, 0.3);
    lay(sh, &grain, None);
}

/// The flap folded out: what it had to be, ticked off.
fn flap_inside_face(sh: &mut Sheet, s: f32) {
    fill(sh, &rect(0.0, 0.0, FW, PH), Transform::identity(), (250, 244, 236), 1.0);
    caps(sh, "IT HAD", 20.0, 760.0, 10.0, 44.0, 0.3, hue::I12, 1.0);
    caps(sh, "TO BE", 20.0, 760.0, 10.0, 66.0, 0.3, hue::I12, 1.0);
    for (i, item) in ["free, for good", "on this Mac, every word", "fine with the Wi-Fi off"].iter().enumerate() {
        let y = 106.0 + i as f32 * 52.0;
        if let Some(p) = pen::hand_tick(12.0, 10.0).skia() {
            stroke(sh, &p, Transform::from_translate(10.0, y - 10.0), 2.0, SKY_PEN, 1.0);
        }
        for (j, l) in wrap(item, FW - 38.0, |t| mono_w(t, 9.0, 0.0)).iter().enumerate() {
            mono(sh, l, 9.0, 450, 28.0, y + j as f32 * 12.0, hue::I12, 1.0);
        }
    }
    // Its edge, and the fold at the hinge.
    for k in 0..8 {
        fill(sh, &rect(k as f32, 0.0, 1.0, PH), Transform::identity(), (60, 40, 30), 0.12 * (1.0 - k as f32 / 8.0));
    }
    let grain = riso::grain_rgba(FW, PH, s, 0.3);
    lay(sh, &grain, None);
}

// MARK: - Lab paper (the white pages)

/// A dated note in pencil: the date in small sky caps, the words in Iris's hand.
// MARK: - 02 so I made iris

/// Page 3: SO I MADE IRIS on a holographic foil sticker, and who made it. (The version is
/// About's "This copy", below the journal.)
fn end_left(sh: &mut Sheet, _s: f32) {
    // "so I made", written in by hand above the stickers (they spell IRIS).
    if !DRAWN_STICKER {
        if let Some(p) = raster::text_path(CAVEAT, 27.0, "so I made", 0.0, 0.0, 0.0) {
            let t = Transform::from_translate(20.0, 68.0).pre_concat(Transform::from_rotate(-4.0));
            fill(sh, &p, t, hue::I12, 0.94);
        }
    }
}

/// Page 3's sticker is the die-cut glitter one (`glitter.rs`); `true` brings back the
/// code-drawn foil card it replaced (`holo_sticker`), kept until the pick is settled.
const DRAWN_STICKER: bool = false;

/// Where the code-drawn foil card sat on page 3: x, y, w, h, and how far it's turned.
const DRAWN_AT: (f32, f32, f32, f32, f32) = (18.0, 96.0, 190.0, 104.0, -3.5);
/// Its white die-cut rim, and the corner of its foil.
const RIM: f32 = 3.2;
const FOIL_R: f32 = 14.0 - RIM;

/// SO I MADE and IRIS, as they sit on the sticker's foil.
fn sticker_words() -> Vec<Path> {
    [martian_path("SO I MADE", 15.0, 700.0, 75.0, 1.2, 14.0, 30.0), martian_path("IRIS", 58.0, 800.0, 100.0, 1.0, 11.0, 84.0)].into_iter().flatten().collect()
}

/// The light going over the sticker's foil, `p` of the way across: a bright band with a pink
/// fringe ahead of it and a cyan one behind, only on the foil. A picture for this frame and
/// where it goes on page 3 (x, y, w, h).
/// The code-drawn card's light: a band going over its foil, dimmer over its words.
fn drawn_sheen_sweep(p: f32, s: f32) -> Option<(Img, f32, f32, f32, f32)> {
    let (sx, sy, w, h, deg) = DRAWN_AT;
    let local = Transform::from_translate(sx, sy).pre_concat(Transform::from_rotate_at(deg, w / 2.0, h / 2.0)).pre_translate(RIM, RIM);
    let inv = local.invert()?;
    let (fw, fh) = (w - 2.0 * RIM, h - 2.0 * RIM);
    // The sticker's box on the page, with a little room for the turn.
    let (x0, y0) = (sx - 6.0, sy - 8.0);
    let (bw, bh) = (w + 12.0, h + 16.0);
    let (ow, oh) = ((bw * s).ceil() as u32, (bh * s).ceil() as u32);
    let mut out = vec![0u8; (ow * oh * 4) as usize];
    // The printed words take the light far less than the bare foil.
    let mut words = tiny_skia::Mask::new(ow, oh)?;
    let to_px = Transform::from_scale(s, s).pre_translate(-x0, -y0).pre_concat(local);
    for path in sticker_words() {
        words.fill_path(&path, FillRule::Winding, true, to_px);
    }
    let words = words.data();
    // Eased in and out, right across the foil (its diagonal runs from -0.57 to 0.82), from
    // just off one corner to just off the other.
    let c = -0.78 + 1.75 * ease(p);
    let fade = (p * 8.0).min(1.0) * ((1.0 - p) * 6.0).min(1.0);
    // The colours the light throws as it catches the foil, vivid where the foil is pale.
    let flare = |t: f32| -> [f32; 3] {
        let stops: [[f32; 3]; 5] = [[255.0, 92.0, 178.0], [255.0, 196.0, 64.0], [96.0, 232.0, 150.0], [70.0, 190.0, 255.0], [150.0, 100.0, 255.0]];
        let t = t.clamp(0.0, 0.9999) * 4.0;
        let i = t.floor() as usize;
        let f = t - i as f32;
        [0, 1, 2].map(|k| stops[i][k] + (stops[(i + 1).min(4)][k] - stops[i][k]) * f)
    };
    for py in 0..oh {
        for px in 0..ow {
            let mut pt = tiny_skia::Point::from_xy(x0 + (px as f32 + 0.5) / s, y0 + (py as f32 + 0.5) / s);
            inv.map_points(std::slice::from_mut(&mut pt));
            let (x, y) = (pt.x, pt.y);
            let (cx, cy) = (x.clamp(FOIL_R, fw - FOIL_R), y.clamp(FOIL_R, fh - FOIL_R));
            let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt() - FOIL_R;
            let cover = (0.5 - d * s).clamp(0.0, 1.0);
            if cover <= 0.0 {
                continue;
            }
            let a = (x / fw) * 0.82 - (y / fh) * 0.57;
            let d = a - c;
            // A crisp white core, and the rainbow it throws either side of it.
            let core = (-(d / 0.028).powi(2)).exp();
            let band = (-(d / 0.16).powi(2)).exp();
            let on_words = words[(py * ow + px) as usize] as f32 / 255.0;
            let k = 1.0 - 0.75 * on_words;
            let alpha = ((0.9 * core + 0.68 * band).min(1.0) * fade * cover * k).min(1.0);
            if alpha < 0.004 {
                continue;
            }
            let col = flare((d / 0.32 + 0.5).clamp(0.0, 1.0));
            let wsum = 0.9 * core + 0.68 * band + 1e-4;
            let rgb = [0, 1, 2].map(|k| (255.0 * 0.9 * core + col[k] * 0.68 * band) / wsum);
            let i = ((py * ow + px) * 4) as usize;
            out[i] = rgb[0] as u8;
            out[i + 1] = rgb[1] as u8;
            out[i + 2] = rgb[2] as u8;
            out[i + 3] = (alpha * 255.0) as u8;
        }
    }
    Some((riso::frame_image(ow, oh, out), x0, y0, bw, bh))
}

/// A die-cut holographic sticker, `w`×`h` at (`x`, `y`) turned `deg`: rainbow foil that runs in
/// arcs from a light up and to the right, a bright sheen across it, glints, and SO I MADE IRIS
/// printed over it in ink.
fn holo_sticker(sh: &mut Sheet, s: f32, x: f32, y: f32, w: f32, h: f32, deg: f32) {
    let local = Transform::from_translate(x, y).pre_concat(Transform::from_rotate_at(deg, w / 2.0, h / 2.0));
    let r = 14.0;
    // It sits on the paper: a soft shadow, a little down and right.
    for (k, a) in [(2.4f32, 0.05f32), (1.4, 0.08), (0.6, 0.12)] {
        fill(sh, &rounded(0.8 - k, 1.8 - k, w + 2.0 * k, h + 2.0 * k, r + k), local, (40, 30, 24), a);
    }
    // The die-cut edge: a thin white rim round the foil.
    fill(sh, &rounded(0.0, 0.0, w, h, r), local, (252, 251, 248), 1.0);
    let rim = RIM;
    let (fw, fh) = (w - 2.0 * rim, h - 2.0 * rim);
    let rgba = holo_foil(fw, fh, r - rim, s);
    let (pw, ph) = Plate { w: fw, h: fh, scale: s }.px();
    sh.picture_at(&rgba, pw, ph, fw, fh, local.pre_translate(rim, rim), 1.0);
    // The words, printed on the foil.
    let ink_c = (34, 26, 30);
    let o = local.pre_translate(rim, rim);
    for (k, p) in sticker_words().iter().enumerate() {
        print(sh, p, o, ink_c, 811 + k as i64, 1.0);
    }
    crate::star::fill_sheet(sh, o, w - 2.0 * rim - 20.0, 22.0, 8.5, ink::PINK, 1.0);
    // Glints: the light caught in a few points of the foil.
    for (gx, gy, gr) in [(0.7f32, 0.17f32, 5.0f32), (0.8, 0.78, 3.6), (0.06, 0.12, 2.6)] {
        glint(sh, o, gx * (w - 2.0 * rim), gy * (h - 2.0 * rim), gr);
    }
}

/// A four-pointed glint of light, `r` long.
fn glint(sh: &mut Sheet, local: Transform, x: f32, y: f32, r: f32) {
    let mut b = PathBuilder::new();
    let t = r * 0.14;
    b.move_to(x, y - r);
    b.quad_to(x + t, y - t, x + r, y);
    b.quad_to(x + t, y + t, x, y + r);
    b.quad_to(x - t, y + t, x - r, y);
    b.quad_to(x - t, y - t, x, y - r);
    b.close();
    fill(sh, &circle(x, y, r * 0.55), local, (255, 255, 250), 0.35);
    fill(sh, &b.finish().unwrap(), local, (255, 255, 252), 0.95);
}

/// The foil itself, `w`×`h` points, its corners rounded `r`: straight RGBA at `s` px a point.
fn holo_foil(w: f32, h: f32, r: f32, s: f32) -> Vec<u8> {
    let (pw, ph) = Plate { w, h, scale: s }.px();
    let mut out = vec![0u8; (pw * ph * 4) as usize];
    // Where the light comes from (the window up and to the right), in points.
    let (lx, ly) = (w * 0.86, -h * 0.35);
    let rainbow = |t: f32| -> [f32; 3] {
        // A thin-film rainbow, soft: cyan, lilac, pink, gold, mint.
        let stops: [[f32; 3]; 6] = [
            [86.0, 206.0, 236.0],
            [156.0, 128.0, 244.0],
            [246.0, 118.0, 196.0],
            [252.0, 206.0, 104.0],
            [112.0, 228.0, 166.0],
            [86.0, 206.0, 236.0],
        ];
        let t = t.rem_euclid(1.0) * 5.0;
        let i = (t.floor() as usize).min(4);
        let f = t - i as f32;
        let f = f * f * (3.0 - 2.0 * f);
        [0, 1, 2].map(|k| stops[i][k] + (stops[i + 1][k] - stops[i][k]) * f)
    };
    let hash = |a: u32, b: u32| -> f32 {
        let mut v = a.wrapping_mul(374761393) ^ b.wrapping_mul(668265263);
        v = (v ^ (v >> 13)).wrapping_mul(1274126177);
        (v ^ (v >> 16)) as f32 / u32::MAX as f32
    };
    for py in 0..ph {
        for px in 0..pw {
            let (x, y) = ((px as f32 + 0.5) / s, (py as f32 + 0.5) / s);
            // Rounded corners, softened over a pixel.
            let (cx, cy) = (x.clamp(r, w - r), y.clamp(r, h - r));
            let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt() - r;
            let cover = (0.5 - d * s).clamp(0.0, 1.0);
            if cover <= 0.0 {
                continue;
            }
            let (u, v) = (x / w, y / h);
            // Arcs round the light, bent by a slow wave: the colours of a hologram.
            let dist = ((x - lx).powi(2) + (y - ly).powi(2)).sqrt() / w;
            let wave = 0.05 * (x * 0.09 + y * 0.05).sin() + 0.03 * (y * 0.21 - x * 0.04).sin();
            let c = rainbow(dist * 2.2 + u * 0.35 + wave);
            // Silver underneath, the rainbow over it.
            let silver = 200.0 + 36.0 * (1.0 - v);
            let mut rgb = [0, 1, 2].map(|k| silver + (c[k] - silver) * 0.86);
            // The room in the mirror: broad light and dark, so it reads as metal, not paint.
            let room = 0.5 + 0.5 * (u * 3.1 - v * 2.2 + 0.6).sin();
            let room = 0.74 + 0.3 * room * room;
            // A bright sheen sweeping across, and a fainter one beside it.
            let a = u * 0.82 - v * 0.57;
            let sheen = 0.85 * (-((a - 0.22) / 0.075).powi(2)).exp() + 0.45 * (-((a - 0.4) / 0.03).powi(2)).exp();
            // Darker where it turns from the light.
            let shade = 0.84 + 0.16 * (1.0 - (a + 0.55).clamp(0.0, 1.0)).powf(0.5) * (1.0 - 0.4 * v);
            // Fine diffraction lines, a hair apart.
            let lines = 1.0 + 0.035 * ((x * 0.94 + y * 0.34) * 6.0).sin();
            let n = (hash(px, py) - 0.5) * 10.0;
            for k in 0..3 {
                let lit = rgb[k] * shade * lines * room;
                rgb[k] = lit + (255.0 - lit) * sheen.min(1.0) + n;
            }
            // Glints: a few points of light in the foil, brighter in the sheen.
            let g = hash(px / 2 + 7, py / 2 + 3);
            if g > 0.9965 - 0.004 * sheen {
                rgb = [255.0, 255.0, 252.0];
            }
            let i = ((py * pw + px) * 4) as usize;
            out[i] = rgb[0].clamp(0.0, 255.0) as u8;
            out[i + 1] = rgb[1].clamp(0.0, 255.0) as u8;
            out[i + 2] = rgb[2].clamp(0.0, 255.0) as u8;
            out[i + 3] = (cover * 255.0) as u8;
        }
    }
    out
}

/// Page 4: the first days in pencil down the side, and a photo-booth strip of three, taped in.
fn end_right(sh: &mut Sheet, _s: f32) {
    want::maker(sh);
    want::signature(sh);
}

// MARK: - Tabs

fn tab_img(i: usize, label: &str, h: f32, right: bool, chosen: bool, s: f32) -> Img {
    let ink_c = if chosen { ink::PINK } else { TABS[i].2 };
    picture(&format!("journal-tab-{i}-{right}-{chosen}"), TW, h, s, |sh| {
        let r = 4.0;
        let p = if right {
            let mut b = PathBuilder::new();
            b.move_to(0.0, 0.0);
            b.line_to(TW - r, 0.0);
            b.quad_to(TW, 0.0, TW, r);
            b.line_to(TW, h - r);
            b.quad_to(TW, h, TW - r, h);
            b.line_to(0.0, h);
            b.close();
            b.finish().unwrap()
        } else {
            let mut b = PathBuilder::new();
            b.move_to(TW, 0.0);
            b.line_to(r, 0.0);
            b.quad_to(0.0, 0.0, 0.0, r);
            b.line_to(0.0, h - r);
            b.quad_to(0.0, h, r, h);
            b.line_to(TW, h);
            b.close();
            b.finish().unwrap()
        };
        print(sh, &p, Transform::identity(), ink_c, 700 + i as i64, 1.0);
        let size = 6.8;
        let tw = mono_w(label, size, 0.0);
        // Down the tab on the right, up it on the left.
        let t = if right {
            Transform::from_translate(TW / 2.0 - size * 0.36, (h - tw) / 2.0).pre_rotate(90.0)
        } else {
            Transform::from_translate(TW / 2.0 + size * 0.36, (h + tw) / 2.0).pre_rotate(-90.0)
        };
        if let Some(path) = raster::text_path(martian(size, 560).bytes, size, label, 0.0, 0.0, 0.0) {
            fill(sh, &path, t, hue::I12, 1.0);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_open_their_sections() {
        let mut b = Book::default();
        b.tab(1, 0.0, true);
        assert_eq!(b.view, LAST, "02 is the last spread");
        assert_eq!(section(LAST), Some(1));
        b.tab(0, 0.0, true);
        assert_eq!(b.view, 1, "01 opens what I wanted");
        assert_eq!(section(1), Some(0));
        assert_eq!(section(0), None);
        // The tabs' numbers count up from 01, one per section, and each opens a later spread.
        for (i, t) in TABS.iter().enumerate() {
            assert!(t.0.starts_with(&format!("{:02} ", i + 1)), "{}", t.0);
            assert_eq!(section(t.1), Some(i));
        }
    }

    #[test]
    fn turning_moves_one_spread_and_stops_at_the_ends() {
        let mut b = Book::default();
        b.prev(0.0, true);
        assert_eq!(b.view, 0, "nothing before the cover");
        for _ in 0..10 {
            b.next(0.0, true);
        }
        assert_eq!(b.view, LAST, "nothing after the last spread");
        b.prev(0.0, true);
        assert_eq!(b.view, LAST - 1);
        b.close(0.0, true);
        assert_eq!(b.view, 0);
    }

    #[test]
    fn a_turn_plays_then_settles() {
        let mut b = Book::default();
        b.go(1, 10.0, false);
        let (t, p) = b.turning(10.2).expect("turning");
        assert_eq!((t.from, t.to), (0, 1));
        assert!((p - (0.2 / COVER_TURN) as f32).abs() < 0.01);
        assert!(b.moving(10.2));
        assert!(b.turning(10.0 + COVER_TURN + 0.01).is_none());
        // The cover, a board, swings over slower than a page.
        assert!(t.takes() > Turn { from: 1, to: 2, at: 0.0 }.takes());
        b.settle(11.0);
        assert!(b.turn.is_none() && !b.moving(11.0));
        // Reduce Motion: no turn at all.
        let mut q = Book::default();
        q.go(2, 0.0, true);
        assert!(q.turn.is_none() && q.view == 2);
    }

    #[test]
    fn the_flap_only_folds_on_its_page() {
        if !HAS_FLAP {
            let mut b = Book::default();
            b.go(FLAP_VIEW, 0.0, true);
            b.toggle_flap(0.0, true);
            assert!(!b.flap, "no flap to fold while it's put away");
            return;
        }
        let mut b = Book::default();
        b.toggle_flap(0.0, true);
        assert!(!b.flap, "no flap on the closed book");
        b.go(FLAP_VIEW, 0.0, true);
        b.toggle_flap(0.0, true);
        assert!(b.flap);
        assert_eq!(b.flap_out(0.0), 1.0);
        // Turning the page takes it over with the page, still out.
        b.next(1.0, true);
        assert!(b.flap && b.view == 2);
        // Closing folds it in first, then the cover goes.
        b.close(2.0, false);
        assert!(!b.flap && b.view == 0);
        assert_eq!(b.shown(2.1), 2, "the book stays open while the flap folds in");
        assert!(b.turning(2.1).is_none());
        assert!(b.turning(2.0 + CLOSE_FOLD + 0.1).is_some(), "then the cover swings shut");
        assert_eq!(b.shown(2.0 + CLOSE_FOLD + 0.1), 0);
        // On 01 the cover sets off while the flap is still folding onto the page.
        let mut d = Book::default();
        d.go(FLAP_VIEW, 0.0, true);
        d.toggle_flap(0.0, true);
        d.close(1.0, false);
        let start = d.turn.expect("closing").at;
        assert!(start > 1.0 && start < 1.0 + CLOSE_FOLD, "the cover goes before the fold ends");
        assert!(start + COVER_TURN - 1.0 < 1.2, "closing takes about a second, not a second and a half");
        // Not mid-turn.
        let mut c = Book::default();
        c.go(FLAP_VIEW, 0.0, false);
        c.toggle_flap(0.1, false);
        assert!(!c.flap);
    }

    #[test]
    fn a_press_mid_turn_waits_for_the_turn_to_land() {
        let mut b = Book::default();
        b.go(1, 0.0, false);
        // → again while the cover is still swinging: not lost, taken up when it lands.
        b.next(0.3, false);
        assert_eq!(b.view, 1);
        assert_eq!(b.queued, Some(2));
        b.settle(COVER_TURN + 0.01);
        assert_eq!(b.view, 2, "the second press turns the page once the cover is down");
        assert!(b.turn.is_some() && b.queued.is_none());
    }

    #[test]
    fn the_spoken_journal_says_what_the_pages_say() {
        assert!(spoken(1, false).contains("I wanted help"));
        assert!(spoken(1, false).contains("why not make my own"), "page 2 is said too");
        if HAS_FLAP {
            assert!(spoken(1, true).contains("It had to be"));
            assert!(!spoken(1, false).contains("It had to be:"), "the flap's words only once it's open");
        }
        assert!(spoken(2, false).contains("github.com/imaxisXD/iris"));
    }

    #[test]
    fn keys_turn_and_escape_closes() {
        let mut b = Book::default();
        assert!(!b.key("left", 0.0, true), "← on the closed book isn't the journal's");
        assert!(!b.key("escape", 0.0, true), "Esc on the closed book isn't the journal's");
        assert!(b.key("right", 0.0, true));
        assert_eq!(b.view, 1);
        assert!(b.key("right", 0.0, true));
        assert!(b.key("left", 0.0, true));
        assert_eq!(b.view, 1);
        assert!(b.key("escape", 0.0, true));
        assert_eq!(b.view, 0);
        assert!(!b.key("up", 0.0, true));
    }

    #[test]
    fn tabs_move_to_the_left_edge_as_their_section_is_reached() {
        assert!((0..TABS.len()).all(|t| tab_on_right(t, 0)), "closed: all on the fore-edge");
        assert!(!tab_on_right(0, 1) && tab_on_right(1, 1));
        assert!((0..TABS.len()).all(|t| !tab_on_right(t, LAST)));
    }

    #[test]
    fn the_book_slides_to_make_room_for_the_flap() {
        assert!((spine_x(0, 0.0) + LW / 2.0 - SW / 2.0).abs() < 0.01, "closed: the cover in the middle");
        assert_eq!(spine_x(FLAP_VIEW, 0.0), SW / 2.0);
        assert!(spine_x(FLAP_VIEW, 1.0) < SW / 2.0);
        // The open book and its tabs stay on the mat.
        assert!(spine_x(LAST, 0.0) - LW - TW >= 0.0 && spine_x(LAST, 0.0) + LW + TW <= SW);
    }

    #[test]
    fn the_words_never_name_the_borrowed_design() {
        let src = include_str!("journal.rs");
        let words: String = src.lines().filter(|l| !l.trim_start().starts_with("//")).collect();
        assert!(!words.to_lowercase().contains(&["pass", "port"].concat()));
        assert!(!words.contains('\u{2014}'), "no em dashes");
    }

    #[test]
    fn the_pages_move_from_right_to_left_as_the_book_is_read() {
        assert_eq!(thickness(0), vec![(false, 1.0)], "closed, all the depth is under the cover");
        let side = |v: usize, left: bool| thickness(v).into_iter().find(|t| t.0 == left).map_or(0.0, |t| t.1);
        for v in 1..LAST {
            assert!(side(v + 1, true) > side(v, true), "more under the left at {v}");
            assert!(side(v + 1, false) < side(v, false), "less under the right at {v}");
        }
        assert_eq!(side(1, true), 0.0, "open at 01, the cover alone: no pages under it");
        for v in 2..=LAST {
            assert!(side(v, true) > 0.0 && side(v, false) > 0.0, "both sides show some depth at {v}");
        }
    }

    #[test]
    fn a_name_has_one_line_per_stroke() {
        // Thinned to single lines, "I" is one stroke, not an outline round it.
        let lines = centre_lines(ROCK_SALT, 30.0, "I", 0.0, 0.0, 6.0);
        assert!(!lines.is_empty() && lines.len() <= 3, "{} lines", lines.len());
    }

    #[test]
    fn a_turn_keeps_frames_coming_until_one_draws_it_done() {
        // Past its time but not yet drawn settled, it still wants a frame; once a frame has
        // settled it, it doesn't.
        let mut b = Book::default();
        b.go(1, 10.0, false);
        assert!(b.turning(10.0 + COVER_TURN + 0.1).is_none());
        assert!(b.unsettled(), "the frame that draws it open is still owed");
        b.settle(10.0 + COVER_TURN + 0.1);
        assert!(!b.unsettled());
    }

    #[test]
    fn a_click_on_the_stickers_cuts_iris_again_and_anywhere_else_turns_back() {
        use super::super::glitter::{first_cut, on_sticker};
        let on_of = |cut: Cut| (0..200).flat_map(|i| (0..120).map(move |j| (8.0 + i as f32, 80.0 + j as f32))).find(|&(x, y)| on_sticker(cut, x, y)).expect("a point on a sticker");
        let on = on_of(first_cut());
        // Live: the new stickers slap down, then settle; the page stays at 02.
        let mut b = Book { view: LAST, ..Book::default() };
        b.press_back(Some(on), 1.0, false);
        assert_eq!(b.view, LAST, "a click on a sticker re-cuts, the page stays");
        let w = b.swap.expect("the stickers slap down");
        assert!((0..4).all(|k| w.from[k] != w.to[k]) && b.cut() == w.to);
        assert!(b.unsettled());
        b.settle(1.0 + super::super::glitter::swap_takes(w.from, w.to) + 0.01);
        assert!(b.swap.is_none());
        // Reduce Motion: at once.
        let mut b = Book { view: LAST, ..Book::default() };
        b.press_back(Some(on), 1.0, true);
        assert!(b.swap.is_none() && b.cut() != first_cut());
        // Off the stickers, or from the keyboard, it turns back.
        let mut b = Book { view: LAST, ..Book::default() };
        b.press_back(Some((20.0, 290.0)), 1.0, true);
        assert_eq!((b.view, b.cut()), (LAST - 1, first_cut()), "a click off the stickers turns back");
        let mut b = Book { view: LAST, ..Book::default() };
        b.press_back(None, 1.0, true);
        assert_eq!(b.view, LAST - 1);
    }

    #[test]
    fn letters_change_one_at_a_time_on_02_but_wait_for_the_pointer_and_never_under_reduce_motion() {
        use super::super::glitter::{first_cut, swap_takes};
        // Landing on 02 sets the clock going.
        let mut b = Book { view: LAST - 1, ..Book::default() };
        b.go(LAST, 0.0, false);
        let landed = b.turn.unwrap().takes();
        b.settle(landed + 0.01);
        assert!((b.next_auto - (landed + AUTO_FIRST)).abs() < 1e-9);
        assert_eq!(b.wake_in(landed + 1.0).map(|w| (w * 100.0).round()), Some(((AUTO_FIRST - 1.0) * 100.0).round()));
        // Not yet; then one letter.
        let due = b.next_auto;
        b.tick(due - 0.1, false);
        assert!(b.swap.is_none());
        b.tick(due, false);
        let w = b.swap.expect("a letter changes");
        assert_eq!((0..4).filter(|&k| w.from[k] != w.to[k]).count(), 1);
        assert_eq!(w.from, first_cut());
        // It lands, and the next is due AUTO_EVERY later.
        let end = due + swap_takes(w.from, w.to);
        b.settle(end + 0.01);
        assert!(b.swap.is_none() && (b.next_auto - (end + AUTO_EVERY)).abs() < 1e-6);
        // The pointer resting on the stickers holds it off.
        b.point(100.0, 140.0, end + 0.5);
        b.tick(b.next_auto + 0.01, false);
        assert!(b.swap.is_none(), "it waits while the pointer rests on them");
        // Reduce Motion: never.
        let mut b = Book { view: LAST, next_auto: 5.0, ..Book::default() };
        b.tick(6.0, true);
        assert!(b.swap.is_none() && b.next_auto == 0.0 && b.wake_in(6.0).is_none());
        // Turning away stops it.
        let mut b = Book { view: LAST, next_auto: 5.0, ..Book::default() };
        b.go(LAST - 1, 1.0, false);
        assert_eq!(b.next_auto, 0.0);
    }

    #[test]
    fn the_pointer_lights_the_sticker_only_on_02_and_the_light_settles() {
        // Not on 01: nothing to light.
        let mut b = Book { view: 1, ..Book::default() };
        b.point(80.0, 130.0, 0.0);
        assert!(b.glow.is_none());
        // On 02 it comes up, holds without asking for frames, and follows the pointer.
        let mut b = Book { view: LAST, ..Book::default() };
        b.point(80.0, 130.0, 1.0);
        assert!(b.glow_rising(1.1) && b.glow_k(1.1) < 1.0);
        assert!((b.glow_k(1.0 + GLOW_IN) - 1.0).abs() < 1e-4);
        assert!(!b.glow_rising(1.0 + GLOW_IN + 1e-6) && !b.unsettled(), "a still pointer wants no frames");
        b.point(120.0, 110.0, 2.0);
        assert_eq!(b.glow.map(|g| (g.x, g.y, g.since)), Some((120.0, 110.0, 1.0)));
        // Off the sticker, or leaving, it fades and then lets go.
        b.point(-100.0, 40.0, 3.0);
        assert!(b.unsettled() && b.glow_k(3.0) > 0.99);
        assert!(b.glow_k(3.0 + GLOW_OUT) < 1e-4);
        b.settle(3.0 + GLOW_OUT);
        assert!(b.glow.is_none() && !b.unsettled());
        // Turning away takes the light with it.
        let mut b = Book { view: LAST, ..Book::default() };
        b.point(80.0, 130.0, 1.0);
        b.prev(2.0, false);
        assert!(b.glow.is_none());
    }
}
