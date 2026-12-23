//! Macs that ask app by app. From macOS 27.3 the Mac's permission to read other apps' text comes
//! two ways: every app at once, or only the apps the person adds. This file holds the rules, with
//! no window: which Macs ask (`asks`), what System Settings calls things there (`mac`), and how
//! far Iris has been let in (`reach`). Older Macs and Windows never get here.
//!
//! Seen on a real 27.3.1 (26C91), December 2026, and not all as Apple's page has it. Every quoted
//! name is in `mac`, so a correction is one edit.
//! - An app added under Choose Apps starts on Ask First: the Mac asks again every day. Always
//!   stops that.
//! - Whatever Iris asks of an app that isn't allowed, or is still being asked about, comes back
//!   refused at once; the Mac puts its question up on its own, a moment later.
//! - The Mac won't put Iris on the list by asking: only the person can.
//! - With only some apps allowed: keys sent the usual way go nowhere (`textbridge`), and tapping
//!   twice or holding needs Input Monitoring too, which setup and Settings › Shortcuts say.

use std::sync::atomic::{AtomicBool, Ordering};

/// The names System Settings uses, as the person reads them there.
pub mod mac {
    /// Opens the page where Iris is allowed.
    pub const LINK: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility";
    pub const EVERY_APP: &str = "Override System Protections";
    pub const SOME_APPS: &str = "Choose Apps";
    pub const NO_ASKING: &str = "Always";
    /// How an app starts out once it's added.
    pub const ASKING: &str = "Ask First";
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub const SETTINGS_BUNDLE: &str = "com.apple.systempreferences";
    /// The Mac's own box asking whether Iris may into an app.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub const ASKER_BUNDLE: &str = "com.apple.accessibility.universalAccessAuthWarn";
}

/// The first macOS that asks app by app.
const FIRST: &str = "27.3";

fn asks_on(os: &str) -> bool {
    crate::update_policy::meets_min_os(os, Some(FIRST))
}

static PRETEND_ASKS: AtomicBool = AtomicBool::new(false);
static PRETEND_CLOSED: AtomicBool = AtomicBool::new(false);
static PRETEND_ASKING: AtomicBool = AtomicBool::new(false);
static PRETEND_SOME: AtomicBool = AtomicBool::new(false);

/// This Mac asks app by app. Under test only `pretend app-by-app` says so, never the Mac the
/// test runs on.
pub fn asks() -> bool {
    if crate::textbridge::under_test() {
        return PRETEND_ASKS.load(Ordering::Relaxed);
    }
    cfg!(target_os = "macos") && {
        static ASKS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ASKS.get_or_init(|| asks_on(crate::update_feed::current_os_version()))
    }
}

/// Iris isn't let into every app here, only (at most) the ones on its list. Asked of the Mac each
/// time: it can change at any moment.
pub fn only_some() -> bool {
    if !asks() {
        return false;
    }
    if crate::textbridge::under_test() {
        return PRETEND_SOME.load(Ordering::Relaxed);
    }
    #[cfg(target_os = "macos")]
    return crate::textbridge::trusted_everywhere() != Some(true);
    #[cfg(not(target_os = "macos"))]
    false
}

/// Under test: the app being read counts as one the Mac keeps Iris out of (`pretend app-closed`).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn pretend_closed() -> bool {
    crate::textbridge::under_test() && PRETEND_CLOSED.load(Ordering::Relaxed)
}

/// Under test: the Mac is showing its own question about that app (`pretend app-asking`).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn pretend_asking() -> bool {
    crate::textbridge::under_test() && PRETEND_ASKING.load(Ordering::Relaxed)
}

/// `pretend app-by-app|app-by-app-off|app-closed|app-asking|app-open|reach-every|reach-some|off`.
pub fn pretend(what: &str) -> bool {
    match what {
        "app-by-app" => PRETEND_ASKS.store(true, Ordering::Relaxed),
        "app-by-app-off" | "off" => {
            PRETEND_ASKS.store(false, Ordering::Relaxed);
            PRETEND_CLOSED.store(false, Ordering::Relaxed);
            PRETEND_ASKING.store(false, Ordering::Relaxed);
            PRETEND_SOME.store(false, Ordering::Relaxed);
        }
        "app-closed" | "app-asking" | "app-open" => {
            PRETEND_CLOSED.store(what != "app-open", Ordering::Relaxed);
            PRETEND_ASKING.store(what == "app-asking", Ordering::Relaxed);
        }
        "reach-every" => PRETEND_SOME.store(false, Ordering::Relaxed),
        "reach-some" => PRETEND_SOME.store(true, Ordering::Relaxed),
        _ => return false,
    }
    true
}

/// Why the Mac kept Iris out of an app this time, as far as Iris can know.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refusal {
    /// Its question is on the screen.
    Asking,
    /// It asked before and has let Iris in nowhere since: the app is on the list, on Ask First.
    AskedBefore,
    /// It never asked, so the app isn't on the list.
    NotListed,
}

/// The apps the Mac has asked about without letting Iris in since. It asks once, then says no
/// without a word.
#[derive(Default)]
pub struct Asked(std::collections::HashSet<String>);

impl Asked {
    pub fn refused(&mut self, app: &str, question_up: bool) -> Refusal {
        if question_up {
            self.0.insert(app.into());
            Refusal::Asking
        } else if self.0.contains(app) {
            Refusal::AskedBefore
        } else {
            Refusal::NotListed
        }
    }

    /// Iris read something there: whatever was asked, the answer is yes now.
    pub fn let_in(&mut self, app: &str) {
        self.0.remove(app);
    }
}

/// What the note beside System Settings helps with.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Help {
    /// Let Iris into every app.
    Every,
    /// Let Iris into only the apps the person adds.
    Some,
    /// Iris is allowed already, but not in this app.
    Add(String),
    /// This app is on the list, but the Mac asks about it every day.
    StopAsking(String),
}

impl Help {
    /// Its brush line, then what to press: each one's name as System Settings has it, and a few
    /// plain words after.
    pub fn says(&self) -> (&'static str, [(String, String); 3]) {
        let row = |a: &str, b: &str| (a.to_string(), b.to_string());
        match self {
            Help::Every => ("press these three", [
                row("+", "under the list"),
                row("Iris", "pick me from the list"),
                row(mac::EVERY_APP, "OK every warning (scroll for more), then Allow, then your password"),
            ]),
            Help::Some => ("press these three", [
                row("+", "under the list"),
                row("Iris", "pick me from the list"),
                row(mac::SOME_APPS, &format!("add yours, then change each from {} to {}", mac::ASKING, mac::NO_ASKING)),
            ]),
            Help::Add(app) => ("add one more app", [
                row("i", "next to Iris in the list"),
                row("+", &format!("then pick {app}")),
                row(mac::NO_ASKING, &format!("instead of {}", mac::ASKING)),
            ]),
            Help::StopAsking(app) => ("stop it asking", [
                row("i", "next to Iris in the list"),
                row(app, "find it there"),
                row(mac::NO_ASKING, &format!("instead of {}", mac::ASKING)),
            ]),
        }
    }

    /// The app it's about, when it's about one.
    pub fn app(&self) -> Option<&str> {
        match self {
            Help::Every | Help::Some => None,
            Help::Add(app) | Help::StopAsking(app) => Some(app),
        }
    }

    /// Iris was let in: what's left to help with. Someone after every app may have pressed the
    /// blue button, which is Choose Apps: the rest of that is still to do. With chosen apps the Mac
    /// says yes at the first one, while it's still on Ask First and more are being added.
    pub fn once_allowed(self, only_some: bool) -> Option<Help> {
        match self {
            Help::Every => only_some.then_some(Help::Some),
            other => Some(other),
        }
    }
}

/// Where the note stands: beside System Settings' window, right if there's room, else left, else
/// over the right edge of the screen, level with the window's middle. Never over a box System
/// Settings has open (`boxes`: its app picker is wider than its window, with Add at the corner):
/// under it or above it then, and `None` when there's no room for that either. All in points from
/// the top left of the main screen; `size` is the note's paper.
pub fn beside(window: [f64; 4], boxes: &[[f64; 4]], size: (f64, f64), screen: [f64; 4]) -> Option<(f64, f64)> {
    const GAP: f64 = 18.0;
    let [wx, wy, ww, wh] = window;
    let [sx, sy, sw, sh] = screen;
    let right = wx + ww + GAP;
    let left = wx - GAP - size.0;
    let x = if right + size.0 <= sx + sw { right } else if left >= sx { left } else { (sx + sw - size.0 - 8.0).max(sx) };
    let y = (wy + wh * 0.38).min(sy + sh - size.1 - 8.0).max(sy + 8.0);
    let clear = |y: f64| boxes.iter().all(|[bx, by, bw, bh]| x >= bx + bw || x + size.0 <= *bx || y >= by + bh || y + size.1 <= *by);
    let under = boxes.iter().map(|b| b[1] + b[3] + 8.0);
    let above = boxes.iter().map(|b| b[1] - size.1 - 8.0);
    std::iter::once(y).chain(under).chain(above)
        .find(|&y| y >= sy && y + size.1 <= sy + sh && clear(y))
        .map(|y| (x, y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_to_the_macs_question_is_remembered_until_iris_is_let_in() {
        let mut asked = Asked::default();
        assert_eq!(asked.refused("Safari", false), Refusal::NotListed);
        assert_eq!(asked.refused("Safari", true), Refusal::Asking);
        assert_eq!(asked.refused("Safari", false), Refusal::AskedBefore);
        assert_eq!(asked.refused("Notes", false), Refusal::NotListed, "another app's question says nothing about this one");
        asked.let_in("Safari");
        assert_eq!(asked.refused("Safari", false), Refusal::NotListed, "allowed since, then taken off the list");
    }

    #[test]
    fn only_from_27_3() {
        for os in ["14.8", "26.7.3", "27.0", "27.2.1"] {
            assert!(!asks_on(os), "{os} keeps the page it has");
        }
        for os in ["27.3", "27.3.1", "27.10", "28.0"] {
            assert!(asks_on(os), "{os} asks app by app");
        }
        assert!(!asks_on("unknown"));
    }

    #[test]
    fn the_note_goes_where_there_is_room() {
        let screen = [0.0, 25.0, 1512.0, 900.0];
        let size = (292.0, 196.0);
        let at = |w| beside(w, &[], size, screen).unwrap();
        let clear = |w: [f64; 4], (x, y): (f64, f64)| {
            assert!(x >= screen[0] && x + size.0 <= screen[0] + screen[2], "off the side: {x}");
            assert!(y >= screen[1] && y + size.1 <= screen[1] + screen[3], "off the top or bottom: {y}");
            x >= w[0] + w[2] || x + size.0 <= w[0]
        };
        let left = [200.0, 100.0, 720.0, 600.0];
        assert!(at(left).0 > 920.0, "to its right");
        assert!(clear(left, at(left)));
        let right = [780.0, 100.0, 720.0, 600.0];
        assert!(at(right).0 < 780.0, "to its left");
        assert!(clear(right, at(right)));
        // A window as wide as the screen: over it, still on the screen.
        assert!(!clear([0.0, 25.0, 1512.0, 900.0], at([0.0, 25.0, 1512.0, 900.0])));
        // A window half off the bottom keeps the note on the screen.
        clear([200.0, 800.0, 720.0, 600.0], at([200.0, 800.0, 720.0, 600.0]));
    }

    #[test]
    fn a_screen_on_the_left_or_above_keeps_its_note() {
        let screen = [-1920.0, -400.0, 1920.0, 1080.0];
        let (x, y) = beside([-1800.0, -300.0, 720.0, 600.0], &[], (292.0, 196.0), screen).unwrap();
        assert!(x > -1080.0 && x + 292.0 <= 0.0 && y >= -400.0);
    }

    /// The real windows of 27.3.1 on a 1440 × 900 screen: the note used to stand on Add.
    #[test]
    fn the_note_keeps_off_the_app_picker() {
        let screen = [0.0, 30.0, 1440.0, 790.0];
        let window = [350.0, 112.0, 740.0, 625.0];
        let (sheet, picker) = ([490.0, 257.0, 460.0, 335.0], [280.0, 117.0, 880.0, 448.0]);
        let small = (310.0, 230.0);
        assert_eq!(beside(window, &[sheet], small, screen), beside(window, &[], small, screen), "a small box is no reason to move");
        let (_, y) = beside(window, &[sheet, picker], small, screen).unwrap();
        assert!(y >= 117.0 + 448.0 && y + small.1 <= 820.0, "under it: {y}");
        assert_eq!(beside(window, &[sheet, picker], (310.0, 420.0), screen), None, "no room: it waits");
    }

    #[test]
    fn being_let_in_leaves_what_is_still_to_do() {
        assert_eq!(Help::Every.once_allowed(false), None);
        assert_eq!(Help::Every.once_allowed(true), Some(Help::Some), "Choose Apps is the blue button");
        assert_eq!(Help::Some.once_allowed(true), Some(Help::Some));
        let add = Help::Add("Notes".into());
        assert_eq!(add.clone().once_allowed(true), Some(add.clone()));
        assert!(add.says().1.iter().any(|(_, words)| words.contains("Notes")));
    }
}
