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
        (Os::Windows, "space") => "Space".into(),
        _ => name.into(),
    }
}

/// A key's own name on this system (the Mac's glyphs for Return, Tab and Delete).
pub fn key(name: &str) -> String {
    key_for(os(), name)
}

/// A shortcut as caps for `os`, one per key.
fn caps_for(os: Os, k: KeyCombo) -> Vec<String> {
    let mut out: Vec<String> = modifiers_for(os).iter().filter(|(bit, _)| k.modifiers & bit != 0).map(|(_, c)| c.to_string()).collect();
    out.push(key_for(os, &key_name(k.key_code)));
    out
}

/// What this Mac's keyboard prints on each typing key, by Carbon key code (0 to 50). A key code is
/// a place on the keyboard, so the letter on it depends on the layout: code 0 is A in the US and
/// Q in France. Filled by `hotkey` from the layout in use, and again when it changes. Empty on
/// Windows, where a shortcut is registered by its letter, and under test (US letters).
pub type Layout = Vec<Option<String>>;

static LAYOUT: std::sync::RwLock<Layout> = std::sync::RwLock::new(Vec::new());

/// Takes on a keyboard layout's letters. True when they differ from the ones before.
#[cfg(target_os = "macos")]
pub fn set_layout(layout: Layout) -> bool {
    let mut now = LAYOUT.write().unwrap_or_else(|e| e.into_inner());
    let changed = *now != layout;
    *now = layout;
    changed
}

fn with_layout<R>(f: impl FnOnce(&[Option<String>]) -> R) -> R {
    f(&LAYOUT.read().unwrap_or_else(|e| e.into_inner()))
}

/// The label for one typing key from what it types alone and with Shift: its letter, or its digit
/// where digits need Shift (France, where 7 types è), else whatever it prints.
#[cfg(target_os = "macos")]
pub fn printed_label(alone: &str, with_shift: &str) -> Option<String> {
    let one = |s: &str| s.chars().count() == 1 && !s.chars().all(|c| c.is_whitespace() || c.is_control());
    if !one(alone) {
        return None;
    }
    if !alone.chars().all(|c| c.is_ascii_alphanumeric()) && one(with_shift) && with_shift.chars().all(|c| c.is_ascii_digit()) {
        return Some(with_shift.to_string());
    }
    let upper = alone.to_uppercase();
    Some(if one(&upper) { upper } else { alone.to_string() })
}

/// The keys Iris presses with ⌘ held: select all, copy, paste.
#[cfg(any(target_os = "macos", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditKeys {
    pub select_all: u16,
    pub copy: u16,
    pub paste: u16,
}

/// A, C and V where a US keyboard has them.
#[cfg(any(target_os = "macos", test))]
const US_EDIT_KEYS: EditKeys = EditKeys { select_all: 0, copy: 8, paste: 9 };

#[cfg(target_os = "macos")]
static EDIT_KEYS: std::sync::RwLock<EditKeys> = std::sync::RwLock::new(US_EDIT_KEYS);

/// Where this Mac's keyboard has them, kept by `hotkey` as the layout changes.
#[cfg(target_os = "macos")]
pub fn edit_keys() -> EditKeys {
    *EDIT_KEYS.read().unwrap_or_else(|e| e.into_inner())
}

#[cfg(target_os = "macos")]
pub fn set_edit_keys(keys: EditKeys) {
    *EDIT_KEYS.write().unwrap_or_else(|e| e.into_inner()) = keys;
}

/// A, C and V by what each key types with ⌘ held, which is how the app in front reads a shortcut:
/// the A of a US keyboard is ⌘Q in France, and its V is ⌘K on Dvorak. A letter no key types keeps
/// its US place.
#[cfg(any(target_os = "macos", test))]
pub fn edit_keys_in(with_cmd: impl Fn(u16) -> String) -> EditKeys {
    let find = |letter: &str, us: u16| {
        let types = |code: &u16| with_cmd(*code).eq_ignore_ascii_case(letter);
        std::iter::once(us).chain(0..=50).find(types).unwrap_or(us)
    };
    EditKeys { select_all: find("a", US_EDIT_KEYS.select_all), copy: find("c", US_EDIT_KEYS.copy), paste: find("v", US_EDIT_KEYS.paste) }
}

const NAMED_KEYS: [(&str, u32); 17] = [
    ("space", 49), ("enter", 36), ("tab", 48), ("escape", 53), ("backspace", 51),
    ("f1", 122), ("f2", 120), ("f3", 99), ("f4", 118), ("f5", 96), ("f6", 97),
    ("f7", 98), ("f8", 100), ("f9", 101), ("f10", 109), ("f11", 103), ("f12", 111),
];

/// The Carbon key code of a key as GPUI names it (`a`, `5`, `space`, `f3`…); none for keys a
/// shortcut can't use (arrows, punctuation).
pub fn key_code(key: &str) -> Option<u32> {
    with_layout(|l| key_code_in(l, key))
}

fn key_code_in(layout: &[Option<String>], key: &str) -> Option<u32> {
    if let Some((_, c)) = NAMED_KEYS.iter().find(|(n, _)| *n == key) {
        return Some(*c);
    }
    let upper = key.to_uppercase();
    (0..=50).find(|c| can_record_in(layout, *c) && key_name_in(layout, *c) == upper)
}

/// The arrows, which only the panel's own keys use.
const ARROWS: [(&str, u32); 4] = [("left", 123), ("right", 124), ("down", 125), ("up", 126)];

/// `key_code`, and the arrows: the keys one inside the panel can be (`panel_keys`).
pub fn panel_key_code(key: &str) -> Option<u32> {
    ARROWS.iter().find(|(n, _)| *n == key).map(|(_, c)| *c).or_else(|| key_code(key))
}

/// Never punctuation: where a comma or a bracket is, and what has to be held for it, differs from one
/// keyboard to the next.
pub fn can_be_a_panel_key(code: u32) -> bool {
    ARROWS.iter().any(|(_, c)| *c == code) || with_layout(|l| can_record_in(l, code))
}

/// Whether a key pressed while recording can be part of a shortcut: a letter, a digit, or a key
/// Iris has a name for. Never punctuation, arrows or the number pad.
#[cfg(target_os = "macos")]
pub fn can_record(code: u32) -> bool {
    with_layout(|l| can_record_in(l, code))
}

fn can_record_in(layout: &[Option<String>], code: u32) -> bool {
    if NAMED_KEYS.iter().any(|(_, c)| *c == code) {
        return true;
    }
    let name = key_name_in(layout, code);
    code <= 50 && name.chars().count() == 1 && name.chars().all(char::is_alphanumeric)
}

/// The letter or name on the key at a Carbon key code, as this keyboard prints it.
pub fn key_name(code: u32) -> String {
    with_layout(|l| key_name_in(l, code))
}

fn key_name_in(layout: &[Option<String>], code: u32) -> String {
    let named = NAMED_KEYS.iter().any(|(_, c)| *c == code);
    match layout.get(code as usize) {
        Some(Some(printed)) if !named => printed.clone(),
        _ => us_key_name(code),
    }
}

/// A Carbon key code's letter on a US keyboard, or its name.
fn us_key_name(code: u32) -> String {
    const LETTERS: [(u32, &str); 36] = [(0, "A"), (11, "B"), (8, "C"), (2, "D"), (14, "E"), (3, "F"), (5, "G"), (4, "H"), (34, "I"), (38, "J"),
        (40, "K"), (37, "L"), (46, "M"), (45, "N"), (31, "O"), (35, "P"), (12, "Q"), (15, "R"), (1, "S"), (17, "T"), (32, "U"), (9, "V"),
        (13, "W"), (7, "X"), (16, "Y"), (6, "Z"), (29, "0"), (18, "1"), (19, "2"), (20, "3"), (21, "4"), (23, "5"), (22, "6"), (26, "7"), (28, "8"), (25, "9")];
    let named = [
        (49, "Space"), (36, "↩"), (48, "⇥"), (53, "esc"), (51, "⌫"),
        (122, "F1"), (120, "F2"), (99, "F3"), (118, "F4"), (96, "F5"), (97, "F6"),
        (98, "F7"), (100, "F8"), (101, "F9"), (109, "F10"), (103, "F11"), (111, "F12"),
        (123, "←"), (124, "→"), (125, "↓"), (126, "↑"),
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

/// What to do with a trigger, in a sentence, its keys by the words on them: the Mac's symbols are specks in
/// small letters ("press control + option + G", "press Ctrl+Alt+G", "tap left control twice", "hold right option").
pub fn press_in_words(t: Trigger) -> String {
    press_in_words_for(os(), t)
}

fn press_in_words_for(os: Os, t: Trigger) -> String {
    match t {
        Trigger::Keys(k) if os == Os::Mac => {
            format!("press {}", caps_for(os, k).into_iter().map(|c| cap_from_label(c).1).collect::<Vec<_>>().join(" + "))
        }
        Trigger::Keys(_) => format!("press {}", trigger_inline_for(os, t)),
        Trigger::TapTwice(k) => format!("tap {} twice", single_key_side_word_for(os, k)),
        Trigger::Hold(k) => format!("hold {}", single_key_side_word_for(os, k)),
    }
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
    /// A shortcut for everywhere that's a key inside the panel: it would never reach the panel again.
    IsAPanelKey(crate::panel_keys::Action),
    /// The rest are about a key inside the panel. Another action there has it, and can take this one's.
    PanelSwap(crate::panel_keys::Action),
    /// Another has it, and this one has none to give for it.
    PanelTaken(crate::panel_keys::Action),
    OpensIris,
    IsQuickFix,
    NumbersPickATone,
    NotAPanelKey,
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
            Problem::IsAPanelKey(_) => "a key in the panel already".into(),
            Problem::PanelSwap(_) | Problem::PanelTaken(_) | Problem::OpensIris | Problem::IsQuickFix | Problem::NumbersPickATone | Problem::NotAPanelKey => {
                self.on_the_slip("that key").0.join(" ")
            }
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
            Problem::IsAPanelKey(a) => format!("It's {} there. Pick another.", a.spec().name),
            Problem::PanelSwap(_) | Problem::PanelTaken(_) | Problem::OpensIris | Problem::IsQuickFix | Problem::NumbersPickATone | Problem::NotAPanelKey => {
                self.on_the_slip("that key").1
            }
        }
    }

    /// The same on the slip that changes one of the panel's keys (`pages::key_slip`), which says it big: a
    /// headline in two halves, and the line beside the key. `key` is what was pressed, by name.
    pub fn on_the_slip(&self, key: &str) -> ([String; 2], String) {
        let says = |first: &str, second: &str, line: &str| ([first.into(), second.into()], line.into());
        const ANOTHER: &str = "Press a different key.";
        match self {
            Problem::PanelSwap(a) | Problem::PanelTaken(a) => says(&format!("{key} is taken"), &format!("by {}", a.spec().name), ANOTHER),
            Problem::OpensIris => says("that one", "opens Iris", ANOTHER),
            Problem::IsQuickFix => says("that one", "is Quick Fix", ANOTHER),
            Problem::NumbersPickATone => says("the numbers", "pick a tone", ANOTHER),
            Problem::NotAPanelKey => says("that key", "won't work here", "Try a letter, an arrow or an F key."),
            Problem::ReservedBySystem(what) => {
                let (whose, system) = if is_mac() { ("your Mac", "macOS") } else { ("Windows", "Windows") };
                says(whose, "keeps that one", &format!("{system} uses it for {what}. Press another."))
            }
            // Only about the shortcuts that work everywhere, which have cards of their own.
            Problem::NeedsModifier | Problem::CommonConflict(_) | Problem::TakenByAnotherApp | Problem::UsedByOtherIrisShortcut
            | Problem::ShiftTwiceQuickFix | Problem::NearClash | Problem::IsAPanelKey(_) => ([self.lead(), String::new()], self.detail()),
        }
    }

    /// Warnings can still be saved; errors can't.
    pub fn is_blocking(&self) -> bool {
        !matches!(self, Problem::CommonConflict(_) | Problem::NearClash | Problem::PanelSwap(_))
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
        with_layout(|l| Self::check_mac_in(l, combo))
    }

    /// Menu commands go by the letter on the key, wherever this keyboard puts it.
    fn check_mac_in(layout: &[Option<String>], combo: KeyCombo) -> Option<Problem> {
        use carbon::{CMD, CONTROL, OPTION, SHIFT};
        let mods = combo.modifiers & (CMD | SHIFT | OPTION | CONTROL);
        if mods & (CONTROL | OPTION | CMD) == 0 {
            return Some(Problem::NeedsModifier);
        }
        let name = key_name_in(layout, combo.key_code);
        if let Some(what) = Self::kept_by_mac(&name, mods) {
            return Some(Problem::ReservedBySystem(what));
        }
        let editing: [(&str, u32, &str); 6] =
            [("C", CMD, "Copy"), ("V", CMD, "Paste"), ("X", CMD, "Cut"), ("Z", CMD, "Undo"), ("A", CMD, "Select All"), ("S", CMD, "Save")];
        if let Some(r) = editing.iter().find(|r| r.0 == name && r.1 == mods) {
            return Some(Problem::ReservedBySystem(r.2));
        }
        let common: [(&str, u32, &str); 5] = [
            ("Space", OPTION, "ChatGPT and Raycast"), ("Space", CMD | OPTION, "Finder search"), ("K", CMD, "Slack's quick switcher"),
            ("B", CMD, "Bold in Slack and most editors"), ("I", CMD, "Italic in Slack and most editors"),
        ];
        if let Some(c) = common.iter().find(|c| c.0 == name && c.1 == mods) {
            return Some(Problem::CommonConflict(c.2));
        }
        None
    }

    /// What macOS does with these keys whatever is in front, the panel too.
    fn kept_by_mac(name: &str, mods: u32) -> Option<&'static str> {
        use carbon::{CMD, CONTROL, OPTION, SHIFT};
        let shifted = CONTROL | SHIFT;
        let keeps: [(&str, u32, &str); 17] = [
            ("Space", CMD, "Spotlight"), ("Space", CONTROL, "switching input languages"), ("Space", CONTROL | OPTION, "switching input languages"),
            ("⇥", CMD, "switching apps"), ("⇥", CMD | SHIFT, "switching apps"), ("Q", CMD, "Quit"), ("W", CMD, "Close window"), ("H", CMD, "Hide"), ("M", CMD, "Minimize"),
            // With Shift, the same in slow motion. macOS lists these as it lists the arrows alone, which it
            // doesn't keep, so asking it (`hotkey::held_by`) can't tell.
            ("←", CONTROL, "switching desktops"), ("→", CONTROL, "switching desktops"), ("←", shifted, "switching desktops"), ("→", shifted, "switching desktops"),
            ("↑", CONTROL, "Mission Control"), ("↓", CONTROL, "showing an app's windows"), ("↑", shifted, "Mission Control"), ("↓", shifted, "showing an app's windows"),
        ];
        keeps.iter().find(|r| r.0 == name && r.1 == mods).map(|r| r.2)
    }

    /// Windows' own keys, by the same Carbon codes (the ⌘ bit is the Windows key there). Win+G,
    /// Win+V, Ctrl+Win+V and Win+Alt+G were measured taken with RegisterHotKey on Windows 11.
    fn check_windows(combo: KeyCombo) -> Option<Problem> {
        use carbon::{CMD as WIN, CONTROL as CTRL, OPTION as ALT, SHIFT};
        let mods = combo.modifiers & (WIN | SHIFT | ALT | CTRL);
        if let Some(what) = Self::kept_by_windows(combo.key_code, mods) {
            return Some(Problem::ReservedBySystem(what));
        }
        let editing: [(u32, u32, &str); 4] = [(8, CTRL, "Copy"), (9, CTRL, "Paste"), (7, CTRL, "Cut"), (6, CTRL, "Undo")];
        if let Some(r) = editing.iter().find(|r| r.0 == combo.key_code && r.1 == mods) {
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

    /// What Windows does with these keys whatever is in front, the panel too.
    fn kept_by_windows(code: u32, mods: u32) -> Option<&'static str> {
        use carbon::{CMD as WIN, CONTROL as CTRL, OPTION as ALT, SHIFT};
        // Carbon key codes: L 37, D 2, E 14, R 15, V 9, G 5, I 34, S 1, A 0, Tab 48, Space 49, esc 53, F4 118.
        let keeps: [(u32, u32, &str); 18] = [
            (37, WIN, "locking the PC"), (2, WIN, "showing the desktop"), (14, WIN, "File Explorer"), (15, WIN, "Run"),
            (9, WIN, "clipboard history"), (9, CTRL | WIN, "choosing where sound plays"), (5, WIN, "the Game Bar"),
            (5, WIN | ALT, "the Game Bar's recording"), (34, WIN, "Settings"), (1, WIN, "Search"), (1, WIN | SHIFT, "screenshots"),
            (0, WIN, "quick settings"), (48, WIN, "Task view"), (48, ALT, "switching apps"), (48, ALT | SHIFT, "switching apps"),
            (49, WIN, "switching input languages"), (53, CTRL | SHIFT, "Task Manager"), (118, ALT, "closing windows"),
        ];
        keeps.iter().find(|r| r.0 == code && r.1 == mods).map(|r| r.2)
    }
}

/// What the computer does with `combo` before the panel would hear it. On Windows that's every key held
/// with the Windows key, and the window's own menu on Alt and the space bar.
pub fn kept_by_system(os: Os, combo: KeyCombo) -> Option<&'static str> {
    use carbon::{CMD, CONTROL, OPTION, SHIFT};
    let mods = combo.modifiers & (CMD | SHIFT | OPTION | CONTROL);
    match os {
        Os::Mac => Problem::kept_by_mac(&key_name(combo.key_code), mods),
        Os::Windows => Problem::kept_by_windows(combo.key_code, mods)
            .or_else(|| (combo.key_code == 49 && mods == OPTION).then_some("the window menu"))
            .or_else(|| (mods & CMD != 0).then_some("its own shortcuts")),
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

    /// A layout from the rows it changes: `(code, alone, with Shift)`.
    #[cfg(target_os = "macos")]
    fn layout(changes: &[(usize, &str, &str)]) -> Layout {
        let mut l: Layout = (0..=50).map(|c| Some(us_key_name(c)).filter(|n| n.chars().count() == 1)).collect();
        for (code, alone, shift) in changes {
            l[*code] = printed_label(alone, shift);
        }
        l
    }

    /// The French keyboard: A and Q, Z and W change places, M sits on the US semicolon, and digits need Shift.
    #[cfg(target_os = "macos")]
    fn french() -> Layout {
        layout(&[(0, "q", "Q"), (12, "a", "A"), (6, "w", "W"), (13, "z", "Z"), (41, "m", "M"), (46, ",", "?"),
            (18, "&", "1"), (19, "é", "2"), (26, "è", "7")])
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn a_shortcut_shows_the_letter_printed_on_the_key_that_opens_iris() {
        let fr = french();
        // The key marked A on a French keyboard is where a US one has Q.
        assert_eq!(key_code_in(&fr, "a"), Some(12));
        assert_eq!(key_name_in(&fr, 12), "A");
        assert_eq!(key_name_in(&fr, 0), "Q");
        // The default's G is in the same place, so it reads the same.
        assert_eq!(key_name_in(&fr, 5), "G");
        // M can be used where it really is; the comma where US has M can't.
        assert_eq!(key_code_in(&fr, "m"), Some(41));
        assert!(can_record_in(&fr, 41) && !can_record_in(&fr, 46));
        assert_eq!(key_name_in(&fr, 46), ",");
        // Digits that need Shift are still called by their digit.
        assert_eq!((key_name_in(&fr, 18), key_name_in(&fr, 26)), ("1".into(), "7".into()));
        assert!(can_record_in(&fr, 18));
        // Names never change with the layout, and the number pad and arrows stay out.
        assert_eq!(key_name_in(&fr, 49), "Space");
        assert!(can_record_in(&fr, 99) && !can_record_in(&fr, 83) && !can_record_in(&fr, 123));
        // No layout known: US letters, as Windows and the snapshots use.
        assert_eq!((key_name_in(&[], 0), key_code_in(&[], "a")), ("A".into(), Some(0)));
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn menu_commands_are_refused_by_letter_on_every_keyboard() {
        let fr = french();
        let cmd = |key_code| KeyCombo { key_code, modifiers: carbon::CMD };
        assert_eq!(Problem::check_mac_in(&fr, cmd(12)), Some(Problem::ReservedBySystem("Select All")));
        assert_eq!(Problem::check_mac_in(&fr, cmd(0)), Some(Problem::ReservedBySystem("Quit")));
        assert_eq!(Problem::check_mac_in(&[], cmd(12)), Some(Problem::ReservedBySystem("Quit")));
        assert_eq!(printed_label("ß", "?"), Some("ß".into()));
        assert_eq!(printed_label("", ""), None);
    }

    /// What each of `keys` types with ⌘ held (as macOS 26 has them), the rest as on a US keyboard.
    fn with_cmd(keys: &'static [(u16, &'static str)]) -> impl Fn(u16) -> String {
        const US: [(u16, &str); 6] = [(0, "a"), (7, "x"), (8, "c"), (9, "v"), (12, "q"), (3, "f")];
        move |code| keys.iter().chain(&US).find(|k| k.0 == code).map_or(String::new(), |k| k.1.to_string())
    }

    #[test]
    fn replace_presses_select_all_copy_and_paste_wherever_the_keyboard_has_them() {
        let found = |keys| {
            let k = edit_keys_in(with_cmd(keys));
            (k.select_all, k.copy, k.paste)
        };
        assert_eq!(found(&[]), (0, 8, 9));
        // France and Belgium: the US A is Q there, and ⌘Q quits the app.
        assert_eq!(found(&[(0, "q"), (12, "a")]), (12, 8, 9));
        // Dvorak, and the Dvorak that goes back to QWERTY while ⌘ is held.
        assert_eq!(found(&[(8, "j"), (9, "k"), (34, "c"), (47, "v")]), (0, 34, 47));
        assert_eq!(found(&[(0, "a"), (8, "c"), (9, "v")]), (0, 8, 9));
        // Turkish F: C and V change places, so a copy would have pasted.
        assert_eq!(found(&[(0, "u"), (3, "a"), (8, "v"), (9, "c")]), (3, 9, 8));
        // A keyboard with Caps Lock on, and letters no key types: the US places.
        assert_eq!(found(&[(0, "A"), (8, "ç"), (9, "ý")]), (0, 8, 9));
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
        let press = |os, t| press_in_words_for(os, t);
        assert_eq!(press(Os::Mac, Trigger::Keys(KeyCombo::QUICK_FIX)), "press control + option + shift + G");
        assert_eq!(press(Os::Windows, Trigger::Keys(KeyCombo::QUICK_FIX)), "press Ctrl+Alt+Shift+G");
        assert_eq!(press(Os::Mac, quick_fix_default_trigger()), "tap left control twice");
        assert_eq!(press(Os::Windows, quick_fix_default_trigger()), "tap left Ctrl twice");
        assert_eq!(press(Os::Mac, Trigger::Hold(SingleKey::RightOption)), "hold right option");
        assert_eq!(press(Os::Mac, Trigger::Hold(SingleKey::Fn)), "hold fn");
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
