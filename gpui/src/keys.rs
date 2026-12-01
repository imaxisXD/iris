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
    out.push(key_for(os, &crate::app::key_name(k.key_code)));
    out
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

/// Short gesture caption for a trigger ("right ⌥ twice", "hold right ⌥"), none for Keys together.
pub fn trigger_gesture_caption(t: Trigger) -> Option<String> {
    match t {
        Trigger::Keys(_) => None,
        Trigger::TapTwice(k) => Some(format!("{} twice", single_key_side(k))),
        Trigger::Hold(k) => Some(format!("hold {}", single_key_side(k))),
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

/// The modifiers a shortcut needs one of, in a sentence: "⌃, ⌥, or ⌘" / "Ctrl, Alt or Win".
pub fn needed_modifiers() -> &'static str {
    if is_mac() { "⌃, ⌥, or ⌘" } else { "Ctrl, Alt or Win" }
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
pub fn quick_fix_default_for(os: Os) -> KeyCombo {
    match os {
        Os::Mac => KeyCombo::QUICK_FIX,
        Os::Windows => KeyCombo { key_code: carbon::KEY_G, modifiers: carbon::CONTROL | carbon::OPTION | carbon::SHIFT },
    }
}

/// Quick Fix's legacy chord default on this OS.
pub fn quick_fix_default() -> KeyCombo {
    quick_fix_default_for(os())
}

/// Quick Fix's default trigger for fresh installs & Restore defaults: tap left Control twice
/// (`⌃ ×2` on Mac, `Ctrl ×2` on Windows) — one key, same bottom-left corner on both OSes.
pub const fn quick_fix_default_trigger() -> Trigger {
    Trigger::TapTwice(SingleKey::LeftControl)
}

#[cfg(test)]
mod tests {
    use super::*;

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
