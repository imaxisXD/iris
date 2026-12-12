//! Keys as the computer in front of you writes them: the one place that decides how a key reads.
//!
//! The Mac draws modifiers as glyphs (⌃ ⌥ ⇧ ⌘ G); Windows writes words (Ctrl Alt Shift Win G).
//! Two kinds of key, as Zed and VS Code split them:
//! - A command inside Iris (Try again, Undo, Paste, Settings): `command("R")`. ⌘ on the Mac,
//!   Ctrl on Windows: what Zed calls the "secondary" modifier and VS Code `CtrlCmd`.
//! - A shortcut that works everywhere (open Iris, Quick Fix): a `KeyCombo`, stored as the Swift
//!   app stores it (a Carbon key code and modifier bits, on both systems). On Windows, Iris uses
//!   Ctrl+Alt+G and Ctrl+Alt+Shift+G (the same physical modifiers as the Mac's ⌃⌥G / ⌃⌥⇧G):
//!   Win+G and Win+Alt+G belong to the Xbox Game Bar, Win-key chords are frequently intercepted by
//!   the OS or browsers, and AltGr+G is unassigned on standard European keyboard layouts. The bit
//!   that is ⌘ on the Mac is the Windows key on Windows.
//!
//! `IRIS_PLATFORM=windows` makes a Mac build write Windows' keys, to see them in snapshots.

use crate::store::{carbon, KeyCombo, SingleKey, Trigger};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Mac,
    Windows,
}

/// The system whose keys Iris writes.
pub fn os() -> Os {
    static OS: OnceLock<Os> = OnceLock::new();
    *OS.get_or_init(|| match std::env::var("IRIS_PLATFORM").as_deref() {
        Ok("windows") => Os::Windows,
        Ok("mac") => Os::Mac,
        _ if cfg!(target_os = "macos") => Os::Mac,
        _ => Os::Windows,
    })
}

pub fn is_mac() -> bool {
    os() == Os::Mac
}

/// The modifiers in the order each system writes them, with the Carbon bit each one is.
fn modifiers_for(os: Os) -> [(u32, &'static str); 4] {
    match os {
        Os::Mac => [(carbon::CONTROL, "⌃"), (carbon::OPTION, "⌥"), (carbon::SHIFT, "⇧"), (carbon::CMD, "⌘")],
        Os::Windows => [(carbon::CONTROL, "Ctrl"), (carbon::OPTION, "Alt"), (carbon::SHIFT, "Shift"), (carbon::CMD, "Win")],
    }
}

/// A key's own name on `os` (the Mac's glyphs for Return, Tab and Delete).
fn key_for(os: Os, name: &str) -> String {
    match (os, name) {
        (Os::Windows, "↩" | "↵") => "Enter".into(),
        (Os::Windows, "⇥") => "Tab".into(),
        (Os::Windows, "⌫") => "Backspace".into(),
        (Os::Windows, "esc") => "Esc".into(),
        _ => name.into(),
    }
}

/// A key's own name on this system (the Mac's glyphs for Return, Tab and Delete).
pub fn key(name: &str) -> String {
    key_for(os(), name)
}

/// Shift and the key, as one chip's text: "⇧⇥" on the Mac, "Shift+Tab" on Windows.
pub fn shifted_chip(key_name: &str) -> String {
    if is_mac() { format!("⇧{key_name}") } else { format!("Shift+{}", key(key_name)) }
}

/// A shortcut as caps for `os`, one per key.
fn caps_for(os: Os, k: KeyCombo) -> Vec<String> {
    let mut out: Vec<String> = modifiers_for(os).iter().filter(|(bit, _)| k.modifiers & bit != 0).map(|(_, c)| c.to_string()).collect();
    out.push(key_for(os, &key_name(k.key_code)));
    out
}

/// The Carbon key code of a key as GPUI names it (`a`, `5`, `space`, `f3`…), for a recorded
/// shortcut; none for keys a shortcut can't use (arrows, punctuation).
pub fn key_code(key: &str) -> Option<u32> {
    let named = [
        ("space", 49), ("enter", 36), ("tab", 48), ("escape", 53), ("backspace", 51),
        ("f1", 122), ("f2", 120), ("f3", 99), ("f4", 118), ("f5", 96), ("f6", 97),
        ("f7", 98), ("f8", 100), ("f9", 101), ("f10", 109), ("f11", 103), ("f12", 111),
    ];
    if let Some((_, c)) = named.iter().find(|(n, _)| *n == key) {
        return Some(*c);
    }
    let upper = key.to_uppercase();
    (0..128).find(|c| key.chars().count() == 1 && key_name(*c) == upper)
}

/// A Carbon key code's letter or name.
pub fn key_name(code: u32) -> String {
    const LETTERS: [(u32, &str); 36] = [(0, "A"), (11, "B"), (8, "C"), (2, "D"), (14, "E"), (3, "F"), (5, "G"), (4, "H"), (34, "I"), (38, "J"),
        (40, "K"), (37, "L"), (46, "M"), (45, "N"), (31, "O"), (35, "P"), (12, "Q"), (15, "R"), (1, "S"), (17, "T"), (32, "U"), (9, "V"),
        (13, "W"), (7, "X"), (16, "Y"), (6, "Z"), (29, "0"), (18, "1"), (19, "2"), (20, "3"), (21, "4"), (23, "5"), (22, "6"), (26, "7"), (28, "8"), (25, "9")];
    let named = [
        (49, "Space"), (36, "↩"), (48, "⇥"), (53, "esc"), (51, "⌫"),
        (122, "F1"), (120, "F2"), (99, "F3"), (118, "F4"), (96, "F5"), (97, "F6"),
        (98, "F7"), (100, "F8"), (101, "F9"), (109, "F10"), (103, "F11"), (111, "F12"),
    ];
    LETTERS.iter().chain(named.iter()).find(|(c, _)| *c == code).map(|(_, n)| n.to_string()).unwrap_or_else(|| format!("key {code}"))
}

/// A shortcut as caps, one per key, the way this system prints it.
pub fn caps(k: KeyCombo) -> Vec<String> {
    caps_for(os(), k)
}

/// A command inside Iris: ⌘ and the key on the Mac, Ctrl and the key on Windows.
pub fn command(key_name: &str) -> Vec<String> {
    vec![if is_mac() { "⌘" } else { "Ctrl" }.into(), key(key_name)]
}

/// A command as one chip's text: "⌘R" on the Mac, "Ctrl+R" on Windows (`parts::split_keys`
/// takes either apart into caps).
pub fn command_chip(key_name: &str) -> String {
    command(key_name).join(if is_mac() { "" } else { "+" })
}

/// A shortcut written in a sentence: "⌃⌥G" on the Mac, "Ctrl+Alt+G" on Windows.
#[cfg(test)]
pub fn inline(k: KeyCombo) -> String {
    caps(k).join(if is_mac() { "" } else { "+" })
}

/// The symbol/cap text for a physical modifier key on `os`.
pub fn single_key_cap_for(os: Os, key: SingleKey) -> &'static str {
    match (os, key) {
        (Os::Mac, SingleKey::LeftOption | SingleKey::RightOption) => "⌥",
        (Os::Mac, SingleKey::LeftControl | SingleKey::RightControl) => "⌃",
        (Os::Mac, SingleKey::LeftShift | SingleKey::RightShift) => "⇧",
        (Os::Mac, SingleKey::LeftCommand | SingleKey::RightCommand) => "⌘",
        (Os::Mac, SingleKey::Fn) => "fn",
        (Os::Windows, SingleKey::LeftControl | SingleKey::RightControl) => "Ctrl",
        (Os::Windows, SingleKey::LeftShift | SingleKey::RightShift) => "Shift",
        (Os::Windows, SingleKey::LeftOption | SingleKey::RightOption) => "Alt",
        (Os::Windows, SingleKey::LeftCommand | SingleKey::RightCommand) => "Win",
        (Os::Windows, SingleKey::Fn) => "Fn",
    }
}

pub fn single_key_cap(key: SingleKey) -> &'static str {
    single_key_cap_for(os(), key)
}

/// Plain words for a physical modifier key ("option", "control", "shift", "command", "fn" on Mac;
/// "Ctrl", "Shift", "Alt", "Win" on Windows) — avoids tiny fallback symbols inside Caveat Brush
/// and Martian Mono captions.
pub fn single_key_word_for(os: Os, key: SingleKey) -> &'static str {
    match (os, key) {
        (Os::Mac, SingleKey::LeftOption | SingleKey::RightOption) => "option",
        (Os::Mac, SingleKey::LeftControl | SingleKey::RightControl) => "control",
        (Os::Mac, SingleKey::LeftShift | SingleKey::RightShift) => "shift",
        (Os::Mac, SingleKey::LeftCommand | SingleKey::RightCommand) => "command",
        (Os::Mac, SingleKey::Fn) => "fn",
        (Os::Windows, SingleKey::LeftControl | SingleKey::RightControl) => "Ctrl",
        (Os::Windows, SingleKey::LeftShift | SingleKey::RightShift) => "Shift",
        (Os::Windows, SingleKey::LeftOption | SingleKey::RightOption) => "Alt",
        (Os::Windows, SingleKey::LeftCommand | SingleKey::RightCommand) => "Win",
        (Os::Windows, SingleKey::Fn) => "Fn",
    }
}

/// The side + plain word ("right option", "left control", "fn" on Mac; "right Ctrl" on Windows).
pub fn single_key_side_word_for(os: Os, key: SingleKey) -> String {
    let word = single_key_word_for(os, key);
    match key.side() {
        Some(side) => format!("{side} {word}"),
        None => word.to_string(),
    }
}

pub fn single_key_side_word(key: SingleKey) -> String {
    single_key_side_word_for(os(), key)
}

/// The side + key label ("right ⌥", "left ⌃", "fn" on Mac; "right Ctrl", "left Shift" on Windows).
pub fn single_key_side_for(os: Os, key: SingleKey) -> String {
    let cap = single_key_cap_for(os, key);
    match key.side() {
        Some(side) => format!("{side} {cap}"),
        None => cap.to_string(),
    }
}

#[cfg(test)]
pub fn single_key_side(key: SingleKey) -> String {
    single_key_side_for(os(), key)
}

/// The keycaps for any `Trigger`, one per cap, for menu rows and notes.
pub fn trigger_caps_for(os: Os, t: Trigger) -> Vec<String> {
    match t {
        Trigger::Keys(k) => caps_for(os, k),
        Trigger::TapTwice(k) => {
            let cap = single_key_cap_for(os, k).to_string();
            vec![cap.clone(), cap]
        }
        Trigger::Hold(k) => vec![single_key_cap_for(os, k).to_string()],
    }
}

pub fn trigger_caps(t: Trigger) -> Vec<String> {
    trigger_caps_for(os(), t)
}

/// A trigger written in a sentence ("⌃⌥G", "right ⌥ twice", "hold right ⌥").
pub fn trigger_inline_for(os: Os, t: Trigger) -> String {
    match t {
        Trigger::Keys(k) => caps_for(os, k).join(if os == Os::Mac { "" } else { "+" }),
        Trigger::TapTwice(k) => format!("{} twice", single_key_side_for(os, k)),
        Trigger::Hold(k) => format!("hold {}", single_key_side_for(os, k)),
    }
}

pub fn trigger_inline(t: Trigger) -> String {
    trigger_inline_for(os(), t)
}

/// The default friendly TapTwice suggestion for this OS (`RightOption` on Mac, `RightControl` on Windows).
pub fn easy_tap_twice_for(os: Os) -> SingleKey {
    match os {
        Os::Mac => SingleKey::RightOption,
        Os::Windows => SingleKey::RightControl,
    }
}

pub fn easy_tap_twice() -> SingleKey {
    easy_tap_twice_for(os())
}

/// The word printed under a modifier's cap where setup and Settings label them ("control"),
/// none for a cap that already is a word (all of Windows', and every key).
#[cfg(test)]
pub fn word(cap: &str) -> Option<&'static str> {
    match cap {
        "⌃" => Some("control"),
        "⌥" => Some("option"),
        "⇧" => Some("shift"),
        "⌘" => Some("command"),
        _ => None,
    }
}

/// A cap as setup and Settings draw it: (glyph, word under it) for a Mac modifier, (none, the
/// cap) for everything else.
#[cfg(test)]
pub fn labelled(cap: String) -> (Option<String>, String) {
    match word(&cap) {
        Some(w) => (Some(cap), w.to_string()),
        None => (None, cap),
    }
}

/// A cap read aloud (accessibility, "press Control + Option + G").
pub fn spoken_cap(cap: &str) -> String {
    match cap {
        "⌃" => "Control",
        "⌥" => "Option",
        "⇧" => "Shift",
        "⌘" => "Command",
        "↩" => "Return",
        "⇥" => "Tab",
        "⌫" => "Delete",
        "esc" | "Esc" => "Escape",
        "Ctrl" => "Control",
        "Win" => "Windows",
        other => other,
    }
    .to_string()
}

/// The shortcut that opens Iris when none is chosen: ⌃⌥G on the Mac, Ctrl+Alt+G on Windows.
pub fn open_default_for(os: Os) -> KeyCombo {
    match os {
        Os::Mac => KeyCombo::OPEN,
        Os::Windows => KeyCombo { key_code: carbon::KEY_G, modifiers: carbon::CONTROL | carbon::OPTION },
    }
}

/// The shortcut that opens Iris when none is chosen: ⌃⌥G on the Mac, Ctrl+Alt+G on Windows.
pub fn open_default() -> KeyCombo {
    open_default_for(os())
}

/// Quick Fix's legacy chord default (⌃⌥⇧G on Mac, Ctrl+Alt+Shift+G on Windows), kept for
/// existing-user migrations and NoteDemo reference sheets.
#[cfg(test)]
pub fn quick_fix_default_for(os: Os) -> KeyCombo {
    match os {
        Os::Mac => KeyCombo::QUICK_FIX,
        Os::Windows => KeyCombo { key_code: carbon::KEY_G, modifiers: carbon::CONTROL | carbon::OPTION | carbon::SHIFT },
    }
}

/// Quick Fix's legacy chord default on this OS.
#[cfg(test)]
pub fn quick_fix_default() -> KeyCombo {
    quick_fix_default_for(os())
}

/// Quick Fix's default trigger for fresh installs & Restore defaults: tap left Control twice
/// (`⌃ ×2` on Mac, `Ctrl ×2` on Windows) — one key, same bottom-left corner on both OSes.
pub const fn quick_fix_default_trigger() -> Trigger {
    Trigger::TapTwice(SingleKey::LeftControl)
}

// MARK: - Labelled keycaps & spoken triggers

/// One key as the keyboard prints it: its symbol, if it has one, and its word.
pub type Cap = crate::pages::notes::Cap;

/// A word that lives for the whole run (keys named once, kept).
fn keep(s: String) -> &'static str {
    thread_local! { static WORDS: std::cell::RefCell<Vec<&'static str>> = const { std::cell::RefCell::new(Vec::new()) }; }
    WORDS.with(|w| {
        if let Some(found) = w.borrow().iter().find(|x| **x == s) {
            return *found;
        }
        let leaked: &'static str = Box::leak(s.into_boxed_str());
        w.borrow_mut().push(leaked);
        leaked
    })
}

fn cap_from_label(cap: String) -> Cap {
    match cap.as_str() {
        "⌃" => (Some("⌃"), "control"),
        "⌥" => (Some("⌥"), "option"),
        "⇧" => (Some("⇧"), "shift"),
        "⌘" => (Some("⌘"), "command"),
        "↩" => (Some("↩"), "return"),
        "⇥" => (Some("⇥"), "tab"),
        "⌫" => (Some("⌫"), "delete"),
        _ => (None, keep(cap)),
    }
}

/// `KeyCombo.keycaps`: the modifiers with their words, then the key, as this system writes them.
pub fn labelled_caps(k: KeyCombo) -> Vec<Cap> {
    caps(k).into_iter().map(cap_from_label).collect()
}

/// Labelled keycaps for any `Trigger` (used by `NoteDemo`). Side-specific single-key triggers
/// (`TapTwice` / `Hold`) carry their full side label (`"left control"`, `"right option"`,
/// `"left Ctrl"`), matching Settings › Shortcuts pixel-for-pixel.
pub fn labelled_trigger_caps(t: Trigger) -> Vec<Cap> {
    match t {
        Trigger::Keys(k) => labelled_caps(k),
        Trigger::TapTwice(k) | Trigger::Hold(k) => {
            let (sym, _) = labelled_single_key_cap(k);
            let label = keep(single_key_side_word(k));
            vec![(sym, label)]
        }
    }
}

/// One labelled cap for a physical modifier key.
pub fn labelled_single_key_cap(k: SingleKey) -> Cap {
    cap_from_label(single_key_cap(k).to_string())
}

/// `KeyCombo.spoken`.
pub fn spoken(k: KeyCombo) -> String {
    caps(k).iter().map(|c| spoken_cap(c)).collect::<Vec<_>>().join(" + ")
}

/// A trigger read aloud (accessibility).
pub fn spoken_trigger(t: Trigger) -> String {
    match t {
        Trigger::Keys(k) => spoken(k),
        Trigger::TapTwice(k) => {
            let cap = spoken_cap(single_key_cap(k));
            match k.side() {
                Some(side) => format!("tap {side} {cap} twice"),
                None => format!("tap {cap} twice"),
            }
        }
        Trigger::Hold(k) => {
            let cap = spoken_cap(single_key_cap(k));
            match k.side() {
                Some(side) => format!("hold {side} {cap}"),
                None => format!("hold {cap}"),
            }
        }
    }
}

// MARK: - Shortcut conflict validation (`ShortcutProblem`)

/// What's wrong with a recorded shortcut, if anything.
#[derive(Clone, Debug, PartialEq)]
pub enum Problem {
    NeedsModifier,
    ReservedBySystem(&'static str),
    CommonConflict(&'static str),
    UsedByOtherIrisShortcut,
    TakenByAnotherApp,
    ShiftTwiceQuickFix,
    NearClash,
}

impl Problem {
    /// Short lowercase lead in Iris's brush voice (never repeats `detail`).
    pub fn lead(&self) -> String {
        match self {
            Problem::NeedsModifier => {
                if is_mac() {
                    "add control, option or command".into()
                } else {
                    "add ctrl, alt or win".into()
                }
            }
            Problem::ReservedBySystem(_) | Problem::ShiftTwiceQuickFix => "can't use that one".into(),
            Problem::CommonConflict(_) | Problem::NearClash => "heads up".into(),
            Problem::UsedByOtherIrisShortcut => "already your other shortcut".into(),
            Problem::TakenByAnotherApp => "another app uses that".into(),
        }
    }

    /// Plain detail line paired with `lead` (no repeated wording).
    pub fn detail(&self) -> String {
        match self {
            Problem::NeedsModifier => "So it doesn't fire while you type.".into(),
            Problem::ReservedBySystem(w) => format!("{} uses this for {w}. Pick another.", if is_mac() { "macOS" } else { "Windows" }),
            Problem::CommonConflict(w) => format!("Usually taken by {w}."),
            Problem::UsedByOtherIrisShortcut => "Pick different keys so they don't clash.".into(),
            Problem::TakenByAnotherApp => "Pick another shortcut so it reaches Iris.".into(),
            Problem::ShiftTwiceQuickFix => "Shift twice fires while you type.".into(),
            Problem::NearClash => "Same key as your other shortcut.".into(),
        }
    }

    /// Warnings can still be saved; errors can't.
    pub fn is_blocking(&self) -> bool {
        !matches!(self, Problem::CommonConflict(_) | Problem::NearClash)
    }

    pub fn check_trigger(trigger: Trigger, other: Option<Trigger>, is_quick_fix: bool) -> Option<Problem> {
        Self::check_trigger_for(os(), trigger, other, is_quick_fix)
    }

    pub fn check_trigger_for(os: Os, trigger: Trigger, other: Option<Trigger>, is_quick_fix: bool) -> Option<Problem> {
        if other == Some(trigger) {
            return Some(Problem::UsedByOtherIrisShortcut);
        }
        match trigger {
            Trigger::Keys(combo) => {
                if os == Os::Mac {
                    Self::check_mac(combo)
                } else {
                    if combo.modifiers & (carbon::CONTROL | carbon::OPTION | carbon::CMD) == 0 {
                        return Some(Problem::NeedsModifier);
                    }
                    Self::check_windows(combo)
                }
            }
            Trigger::TapTwice(key) | Trigger::Hold(key) => {
                let is_tap = matches!(trigger, Trigger::TapTwice(_));
                if is_quick_fix && is_tap && matches!(key, SingleKey::LeftShift | SingleKey::RightShift) {
                    return Some(Problem::ShiftTwiceQuickFix);
                }
                match os {
                    Os::Mac => {
                        if key == SingleKey::Fn {
                            return Some(if is_tap {
                                Problem::ReservedBySystem("dictation and emoji")
                            } else {
                                Problem::CommonConflict("dictation")
                            });
                        }
                        if is_tap && matches!(key, SingleKey::LeftCommand | SingleKey::RightCommand) {
                            return Some(Problem::CommonConflict("Type to Siri and Dictation"));
                        }
                    }
                    Os::Windows => match key {
                        SingleKey::LeftOption | SingleKey::RightOption if !is_tap => return Some(Problem::ReservedBySystem("app menus")),
                        SingleKey::LeftCommand | SingleKey::RightCommand => return Some(Problem::ReservedBySystem("the Start menu")),
                        SingleKey::Fn => return Some(Problem::ReservedBySystem("keyboard controls")),
                        _ => {}
                    },
                }
                if let Some(other_t) = other
                    && let Some(ok) = other_t.single_key()
                    && ok == key
                {
                    return Some(Problem::NearClash);
                }
                None
            }
        }
    }

    #[cfg(test)]
    pub fn check(combo: KeyCombo, other: Option<KeyCombo>) -> Option<Problem> {
        Self::check_trigger(Trigger::Keys(combo), other.map(Trigger::Keys), false)
    }

    fn check_mac(combo: KeyCombo) -> Option<Problem> {
        use carbon::{CMD, CONTROL, OPTION, SHIFT};
        let mods = combo.modifiers & (CMD | SHIFT | OPTION | CONTROL);
        if mods & (CONTROL | OPTION | CMD) == 0 {
            return Some(Problem::NeedsModifier);
        }
        // Carbon key codes: Space 49, Tab 48, Q 12, W 13, C 8, V 9, X 7, Z 6, A 0, S 1, H 4, M 46, K 40, B 11, I 34.
        let reserved: [(u32, u32, &str); 14] = [
            (49, CMD, "Spotlight"), (49, CONTROL, "switching input languages"), (49, CONTROL | OPTION, "switching input languages"),
            (48, CMD, "switching apps"), (12, CMD, "Quit"), (13, CMD, "Close window"), (8, CMD, "Copy"), (9, CMD, "Paste"), (7, CMD, "Cut"),
            (6, CMD, "Undo"), (0, CMD, "Select All"), (1, CMD, "Save"), (4, CMD, "Hide"), (46, CMD, "Minimize"),
        ];
        if let Some(r) = reserved.iter().find(|r| r.0 == combo.key_code && r.1 == mods) {
            return Some(Problem::ReservedBySystem(r.2));
        }
        let common: [(u32, u32, &str); 5] = [
            (49, OPTION, "ChatGPT and Raycast"), (49, CMD | OPTION, "Finder search"), (40, CMD, "Slack's quick switcher"),
            (11, CMD, "Bold in Slack and most editors"), (34, CMD, "Italic in Slack and most editors"),
        ];
        if let Some(c) = common.iter().find(|c| c.0 == combo.key_code && c.1 == mods) {
            return Some(Problem::CommonConflict(c.2));
        }
        None
    }

    /// Windows' own keys, by the same Carbon codes (the ⌘ bit is the Windows key there). Win+G,
    /// Win+V, Ctrl+Win+V and Win+Alt+G were measured taken with RegisterHotKey on Windows 11.
    fn check_windows(combo: KeyCombo) -> Option<Problem> {
        use carbon::{CMD as WIN, CONTROL as CTRL, OPTION as ALT, SHIFT};
        let mods = combo.modifiers & (WIN | SHIFT | ALT | CTRL);
        // Carbon key codes: L 37, D 2, E 14, R 15, V 9, G 5, I 34, S 1, A 0, Tab 48, Space 49, esc 53, F4 118,
        // C 8, X 7, Z 6.
        let reserved: [(u32, u32, &str); 21] = [
            (37, WIN, "locking the PC"), (2, WIN, "showing the desktop"), (14, WIN, "File Explorer"), (15, WIN, "Run"),
            (9, WIN, "clipboard history"), (9, CTRL | WIN, "choosing where sound plays"), (5, WIN, "the Game Bar"),
            (5, WIN | ALT, "the Game Bar's recording"), (34, WIN, "Settings"), (1, WIN, "Search"), (1, WIN | SHIFT, "screenshots"),
            (0, WIN, "quick settings"), (48, WIN, "Task view"), (48, ALT, "switching apps"), (49, WIN, "switching input languages"),
            (53, CTRL | SHIFT, "Task Manager"), (118, ALT, "closing windows"),
            (8, CTRL, "Copy"), (9, CTRL, "Paste"), (7, CTRL, "Cut"), (6, CTRL, "Undo"),
        ];
        if let Some(r) = reserved.iter().find(|r| r.0 == combo.key_code && r.1 == mods) {
            return Some(Problem::ReservedBySystem(r.2));
        }
        let common: [(u32, u32, &str); 5] = [
            (49, ALT, "PowerToys Run and the window menu"), (49, CTRL, "switching input languages"),
            (0, CTRL, "Select All"), (1, CTRL, "Save"), (11, CTRL, "Bold in most editors"),
        ];
        if let Some(c) = common.iter().find(|c| c.0 == combo.key_code && c.1 == mods) {
            return Some(Problem::CommonConflict(c.2));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_codes_round_trip() {
        for k in ["a", "g", "k", "z", "0", "9"] {
            let code = key_code(k).unwrap();
            assert_eq!(key_name(code), k.to_uppercase());
        }
        assert_eq!(key_code("k"), Some(40));
        assert_eq!(key_code("space"), Some(49));
        assert_eq!(key_code("f3"), Some(99));
        // Keys a shortcut can't use.
        assert_eq!(key_code("left"), None);
        assert_eq!(key_code("["), None);
    }

    #[test]
    fn shortcut_problems() {
        let cmd_c = KeyCombo { key_code: 8, modifiers: carbon::CMD };
        assert_eq!(Problem::check_mac(cmd_c), Some(Problem::ReservedBySystem("Copy")));
        assert_eq!(Problem::check_mac(KeyCombo { key_code: 5, modifiers: 0 }), Some(Problem::NeedsModifier));
        assert!(!Problem::check_mac(KeyCombo { key_code: 40, modifiers: carbon::CMD }).unwrap().is_blocking());
        assert_eq!(Problem::check_mac(KeyCombo::OPEN), None);
        let ctrl_c = KeyCombo { key_code: 8, modifiers: carbon::CONTROL };
        assert_eq!(Problem::check_windows(ctrl_c), Some(Problem::ReservedBySystem("Copy")));
        assert_eq!(Problem::check_windows(open_default_for(Os::Windows)), None);
        assert_eq!(Problem::check_windows(quick_fix_default_for(Os::Windows)), None);
        // TapTwice & Hold validation rules (Mac & Windows).
        assert_eq!(Problem::check_trigger_for(Os::Mac, Trigger::TapTwice(SingleKey::RightOption), None, false), None);
        assert_eq!(Problem::check_trigger_for(Os::Mac, quick_fix_default_trigger(), Some(Trigger::Keys(KeyCombo::OPEN)), true), None);
        assert_eq!(Problem::check_trigger_for(Os::Windows, quick_fix_default_trigger(), Some(Trigger::Keys(open_default_for(Os::Windows))), true), None);
        assert_eq!(Problem::check_trigger_for(Os::Mac, Trigger::TapTwice(SingleKey::Fn), None, false), Some(Problem::ReservedBySystem("dictation and emoji")));
        assert!(Problem::check_trigger_for(Os::Mac, Trigger::TapTwice(SingleKey::Fn), None, false).unwrap().is_blocking());
        assert!(!Problem::check_trigger_for(Os::Mac, Trigger::TapTwice(SingleKey::LeftCommand), None, false).unwrap().is_blocking());
        assert_eq!(Problem::check_trigger_for(Os::Mac, Trigger::TapTwice(SingleKey::LeftShift), None, true), Some(Problem::ShiftTwiceQuickFix));
        assert_eq!(Problem::check_trigger_for(Os::Mac, Trigger::TapTwice(SingleKey::LeftShift), None, false), None);
        let near = Problem::check_trigger_for(Os::Mac, Trigger::Hold(SingleKey::RightOption), Some(Trigger::TapTwice(SingleKey::RightOption)), false);
        assert_eq!(near, Some(Problem::NearClash));
        assert!(!near.unwrap().is_blocking());
        assert_eq!(Problem::check_trigger_for(Os::Mac, Trigger::Hold(SingleKey::LeftOption), Some(Trigger::TapTwice(SingleKey::RightOption)), false), None);
        assert_eq!(Problem::check_trigger_for(Os::Windows, Trigger::Hold(SingleKey::LeftOption), None, false), Some(Problem::ReservedBySystem("app menus")));
        assert_eq!(Problem::check_trigger_for(Os::Windows, Trigger::Hold(SingleKey::LeftCommand), None, false), Some(Problem::ReservedBySystem("the Start menu")));
    }

    #[test]
    fn windows_double_ctrl_and_alt_can_be_assigned_to_either_action_but_not_both() {
        for key in [SingleKey::LeftControl, SingleKey::RightControl, SingleKey::LeftOption, SingleKey::RightOption] {
            let tap = Trigger::TapTwice(key);
            for quick_fix in [false, true] {
                assert_eq!(Problem::check_trigger_for(Os::Windows, tap, None, quick_fix), None);
                assert_eq!(
                    Problem::check_trigger_for(Os::Windows, tap, Some(tap), quick_fix),
                    Some(Problem::UsedByOtherIrisShortcut)
                );
            }
        }
    }

    #[test]
    fn the_mac_writes_what_it_always_has() {
        if !is_mac() {
            return;
        }
        assert_eq!(caps(KeyCombo::OPEN), ["⌃", "⌥", "G"]);
        assert_eq!(caps(KeyCombo::QUICK_FIX), ["⌃", "⌥", "⇧", "G"]);
        assert_eq!(command("R"), ["⌘", "R"]);
        assert_eq!(command_chip("R"), "⌘R");
        assert_eq!(inline(KeyCombo::OPEN), "⌃⌥G");
        assert_eq!(open_default(), KeyCombo::OPEN);
        assert_eq!(labelled("⌃".into()), (Some("⌃".to_string()), "control".to_string()));
        assert_eq!(labelled("G".into()), (None, "G".to_string()));
    }

    #[test]
    fn windows_uses_ctrl_alt_g_and_ctrl_alt_shift_g() {
        let open = open_default_for(Os::Windows);
        let quick = quick_fix_default_for(Os::Windows);
        assert_eq!(caps_for(Os::Windows, open), ["Ctrl", "Alt", "G"]);
        assert_eq!(caps_for(Os::Windows, quick), ["Ctrl", "Alt", "Shift", "G"]);
        assert_eq!(caps_for(Os::Windows, open).join("+"), "Ctrl+Alt+G");
        assert_eq!(caps_for(Os::Windows, quick).join("+"), "Ctrl+Alt+Shift+G");
        let win_g = KeyCombo { key_code: carbon::KEY_G, modifiers: carbon::CONTROL | carbon::CMD };
        assert_eq!(caps_for(Os::Windows, win_g), ["Ctrl", "Win", "G"]);
        assert_eq!(trigger_inline_for(Os::Mac, Trigger::TapTwice(SingleKey::RightOption)), "right ⌥ twice");
        assert_eq!(trigger_inline_for(Os::Mac, Trigger::Hold(SingleKey::LeftControl)), "hold left ⌃");
        assert_eq!(trigger_inline_for(Os::Windows, Trigger::TapTwice(SingleKey::RightControl)), "right Ctrl twice");
        assert_eq!(trigger_caps_for(Os::Mac, Trigger::TapTwice(SingleKey::RightOption)), ["⌥", "⌥"]);
        assert_eq!(trigger_caps_for(Os::Windows, Trigger::Hold(SingleKey::LeftShift)), ["Shift"]);
        assert_eq!(quick_fix_default_trigger(), Trigger::TapTwice(SingleKey::LeftControl));
        assert_eq!(trigger_caps_for(Os::Mac, quick_fix_default_trigger()), ["⌃", "⌃"]);
        assert_eq!(trigger_caps_for(Os::Windows, quick_fix_default_trigger()), ["Ctrl", "Ctrl"]);
        assert_eq!(trigger_inline_for(Os::Mac, quick_fix_default_trigger()), "left ⌃ twice");
        assert_eq!(trigger_inline_for(Os::Windows, quick_fix_default_trigger()), "left Ctrl twice");
    }
}
