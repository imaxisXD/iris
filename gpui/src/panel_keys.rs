//! The keys inside the panel: one list of what a key can do there, and which key does it. Settings ›
//! Shortcuts › In the panel, the hints in the panel's bottom row, what VoiceOver reads, the checks for
//! two keys that clash and the panel itself all read this list, so none of them can disagree.
//!
//! **Adding one:** name it in `actions!` and answer what `Action::spec`, `hint` and `tail` ask. The
//! compiler stops until each is answered, and until `OpeningView::act` does something for it. Its row in
//! Settings, a key people can change, the clash checks and saving come with that. A hint in the bottom row
//! is the one thing to place by hand (`panel::key_hints`), since the row has only so much room.
//!
//! **What people can change:** every key but two. Esc always closes and the numbers always pick a tone:
//! Esc is also what leaves the recorder, so it could never be picked again, and the numbers are a range.
//! Nothing is ever left without a key by a choice made here: a key that's taken is swapped, not lost.
//!
//! **What's saved** (`Saved`): only the keys someone chose, so a better default later reaches everyone
//! else. What this Iris can't read, or an action only a newer one has, stays in the file as it is.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::keys::{self, Os, Problem};
use crate::model::One;
use crate::store::{KeyCombo, Trigger, carbon};

macro_rules! actions {
    ($($(#[$doc:meta])* $name:ident),+ $(,)?) => {
        /// What a key can do in the panel, in the order Settings lists them.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub enum Action { $($(#[$doc])* $name),+ }
        impl Action {
            pub const ALL: &[Action] = &[$(Action::$name),+];
        }
    };
}

actions! {
    /// The panel's button, whatever it says: Replace, Copy, Done, or Try again after a failure.
    Replace,
    NextTone,
    PreviousTone,
    /// To the next fix (or a tone's change), or a line down a long answer.
    NextFix,
    PreviousFix,
    /// Turns the fix the keyboard is on off, or on again.
    UndoFix,
    Copy,
    TryAgain,
    JumpToTone,
    Close,
}

/// A key as the list below writes it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    Alone(&'static str),
    Shift(&'static str),
    /// ⌘ on the Mac, Ctrl on Windows.
    Command(&'static str),
}

impl Key {
    /// The key itself. A letter is that letter wherever this keyboard has it.
    fn combo(self, os: Os) -> Option<KeyCombo> {
        let (name, modifiers) = match self {
            Key::Alone(k) => (k, 0),
            Key::Shift(k) => (k, carbon::SHIFT),
            Key::Command(k) => (k, command_bit(os)),
        };
        Some(KeyCombo { key_code: keys::panel_key_code(name)?, modifiers })
    }
}

/// Which keys do an action.
#[derive(Clone, Copy, Debug)]
pub enum Keys {
    /// `first` until someone picks another. `also` does it too for as long as nothing else has that key,
    /// and is never shown: what people's hands already know. `is` finishes the slip's "This is the key…".
    Changeable { first: Key, also: &'static [Key], is: &'static str },
    /// Always this. `shows` is its keycap, `says` how it's read aloud, `note` what Settings says of it, the
    /// fullest first.
    Fixed { shows: &'static str, says: &'static str, note: &'static [&'static str] },
}

pub struct Spec {
    /// Its name in the settings file: never changes once it has been released.
    pub id: &'static str,
    /// What it's called in a sentence ("that's Copy").
    pub name: &'static str,
    /// Its line in Settings.
    pub what: &'static str,
    pub keys: Keys,
    /// Set off by a letter somebody was still typing when the panel opened, it would lose something: the
    /// answer, their text or what they'd copied. A key that types waits for the answer then (`Typing`).
    pub careful: bool,
    /// Held down, it goes on: from tone to tone, from fix to fix.
    pub repeats: bool,
}

/// What an action is about just now, for its words.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct About {
    pub one: One,
    /// It brings back what was undone.
    pub again: bool,
}

impl Action {
    pub fn spec(self) -> Spec {
        use Key::{Alone, Command, Shift};
        let key = |first, also, is| Keys::Changeable { first, also, is };
        let (id, name, what, keys, careful, repeats) = match self {
            Action::Replace => ("replace", "Replace", "Replace your text with the result", key(Alone("enter"), &[], "to replace"), true, false),
            Action::NextTone => ("nextTone", "Next tone", "Next tone", key(Alone("tab"), &[Alone("right")], "for next tone"), false, true),
            Action::PreviousTone => ("previousTone", "Previous tone", "Previous tone", key(Shift("tab"), &[Alone("left")], "for previous tone"), false, true),
            Action::NextFix => ("nextFix", "Next fix", "Go to the next fix", key(Alone("down"), &[], "for next fix"), false, true),
            Action::PreviousFix => ("previousFix", "Previous fix", "Go to the fix before", key(Alone("up"), &[], "for previous fix"), false, true),
            Action::UndoFix => ("undoFix", "Undo a fix", "Undo that fix, or fix it again", key(Alone("space"), &[], "to undo a fix"), false, false),
            Action::Copy => ("copy", "Copy", "Copy the result", key(Command("c"), &[], "to copy"), true, false),
            Action::TryAgain => ("tryAgain", "Try again", "Try again: write a new version", key(Alone("r"), &[Command("r")], "to try again"), true, false),
            Action::JumpToTone => {
                let keys = Keys::Fixed { shows: "1–6", says: "1 to 6", note: &["always these", "always"] };
                ("jumpToTone", "Jump to a tone", "Jump to a tone", keys, false, false)
            }
            Action::Close => {
                let keys = Keys::Fixed { shows: "esc", says: "Escape", note: &["always this one", "always"] };
                ("close", "Close", "Close without changing anything", keys, false, false)
            }
        };
        Spec { id, name, what, keys, careful, repeats }
    }

    /// Its words beside its key in the panel's bottom row, the fullest first. None: the row has no room
    /// for it, and Settings is where it's told.
    pub fn hint(self, about: About) -> &'static [&'static str] {
        match self {
            // The button's own words (`panel::footer`).
            Action::Replace => &[],
            Action::NextTone => &["Next tone", "Tone"],
            Action::NextFix => if about.again { &["Redo one", "Redo"] } else { &["Undo one", "Undo"] },
            Action::UndoFix => if about.again { about.one.again() } else { about.one.undo() },
            Action::TryAgain => &["Try again", "Retry"],
            Action::PreviousTone | Action::PreviousFix | Action::Copy | Action::JumpToTone | Action::Close => &[],
        }
    }

    /// What VoiceOver says after the key: "Tab *for the next tone*".
    fn tail(self, about: About) -> String {
        let undo = if about.again { "redo" } else { "undo" };
        match self {
            Action::Replace => "to replace".into(),
            Action::NextTone => "for the next tone".into(),
            Action::PreviousTone => "for the tone before".into(),
            Action::NextFix => format!("to {undo} one {}", about.one.word()),
            Action::PreviousFix => format!("for the {} before", about.one.word()),
            Action::UndoFix => format!("to {undo} this {}", about.one.word()),
            Action::Copy => "to copy".into(),
            Action::TryAgain => "to try again".into(),
            Action::JumpToTone => "to jump to a tone".into(),
            Action::Close => "to close".into(),
        }
    }

    pub fn is_changeable(self) -> bool {
        matches!(self.spec().keys, Keys::Changeable { .. })
    }

    /// "This is the key *for next tone*", on the slip that changes it.
    pub fn key_is(self) -> &'static str {
        match self.spec().keys {
            Keys::Changeable { is, .. } => is,
            Keys::Fixed { .. } => "",
        }
    }

    /// Its key when nobody has picked one.
    pub fn default_key(self) -> Option<KeyCombo> {
        match self.spec().keys {
            Keys::Changeable { first, .. } => first.combo(keys::os()),
            Keys::Fixed { .. } => None,
        }
    }

    fn also(self) -> impl Iterator<Item = KeyCombo> {
        let also = match self.spec().keys {
            Keys::Changeable { also, .. } => also,
            Keys::Fixed { .. } => &[],
        };
        also.iter().filter_map(|k| k.combo(keys::os()))
    }
}

fn command_bit(os: Os) -> u32 {
    if os == Os::Mac { carbon::CMD } else { carbon::CONTROL }
}

const ANY: u32 = carbon::CMD | carbon::SHIFT | carbon::OPTION | carbon::CONTROL;

// MARK: - A key's name

/// A key's caps in one string ("⌘R", "Ctrl+Shift+Enter"), as `parts::split_keys` takes them apart. The
/// Return key is ↵ here, as on Replace.
pub fn chip(k: KeyCombo) -> String {
    let caps: Vec<String> = keys::caps(k).into_iter().map(|c| if c == "↩" { "↵".into() } else if c == "Space" && keys::is_mac() { "space".into() } else { c }).collect();
    caps.join(if keys::is_mac() { "" } else { "+" })
}

/// A key read aloud, its caps `between` each other: "Command R", "Down arrow".
fn spoken(k: KeyCombo, between: &str) -> String {
    let word = |c: String| match c.as_str() {
        "↓" => "Down arrow".into(),
        "↑" => "Up arrow".into(),
        "←" => "Left arrow".into(),
        "→" => "Right arrow".into(),
        "⌫" => "Delete".into(),
        _ => keys::spoken_cap(&c),
    };
    keys::caps(k).into_iter().map(word).collect::<Vec<_>>().join(between)
}

pub fn said(k: KeyCombo) -> String {
    spoken(k, " ")
}

/// A key as a test names it: `r`, `cmd-c` (Ctrl on Windows), `shift-tab`, `down`, `escape`.
pub fn named(name: &str) -> Option<KeyCombo> {
    let mut modifiers = 0;
    let mut rest = name;
    while let Some((held, key)) = rest.split_once('-').filter(|(_, key)| !key.is_empty()) {
        modifiers |= match held {
            "cmd" => command_bit(keys::os()),
            "ctrl" => carbon::CONTROL,
            "alt" => carbon::OPTION,
            "shift" => carbon::SHIFT,
            _ => return None,
        };
        rest = key;
    }
    let key = if rest == "return" { "enter" } else { rest };
    Some(KeyCombo { key_code: keys::panel_key_code(key)?, modifiers })
}

const ESCAPE: u32 = 53;
/// The last of the keys people write with; the F keys, the arrows and Esc come after it.
const DELETE: u32 = 51;

/// The number on a key, pressed alone. Some keyboards (France) need Shift for it.
fn number(k: KeyCombo) -> Option<usize> {
    if k.modifiers & ANY & !carbon::SHIFT != 0 {
        return None;
    }
    keys::key_name(k.key_code).parse().ok()
}

/// Whether pressing it in a text box would change the text: a letter, a comma, the space bar, Delete.
/// Option types on a Mac, and so does AltGr on Windows, which arrives as Ctrl and Alt together.
fn types(os: Os, k: KeyCombo) -> bool {
    let held = k.modifiers & ANY & !carbon::SHIFT;
    let plain = match os {
        Os::Mac => held & !carbon::OPTION == 0,
        Os::Windows => held == 0 || held == carbon::CONTROL | carbon::OPTION,
    };
    let moves_on = ["enter", "tab"].into_iter().any(|n| keys::panel_key_code(n) == Some(k.key_code));
    plain && k.key_code <= DELETE && !moves_on
}

// MARK: - What's saved

/// The keys someone chose, by `Spec::id`, as the settings file has them. A value this Iris can't read
/// stays as it was: a newer one wrote it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Saved(BTreeMap<String, Value>);

impl Saved {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The key chosen for `action`, when it's one it can have.
    fn chosen(&self, action: Action) -> Option<KeyCombo> {
        let k: KeyCombo = serde_json::from_value(self.0.get(action.spec().id)?.clone()).ok()?;
        (action.is_changeable() && unusable(k).is_none()).then_some(k)
    }

    fn set(&mut self, action: Action, key: Option<KeyCombo>) {
        let id = action.spec().id;
        match key.filter(|k| Some(*k) != action.default_key()) {
            Some(k) => self.0.insert(id.into(), serde_json::json!(k)),
            None => self.0.remove(id),
        };
    }

    /// Gives `action` the key `to`. Whatever had it takes the one `action` had, so nothing is left without.
    pub fn choose(&mut self, now: &Keymap, action: Action, to: KeyCombo) {
        let had = now.key(action);
        if let Some(other) = now.who_has(to).filter(|o| *o != action) {
            self.set(other, had);
        }
        self.set(action, Some(to));
    }

    /// Every key back as it came. A newer Iris's own keys aren't in the list here, so they stay.
    pub fn restore(&mut self) {
        for a in Action::ALL {
            self.0.remove(a.spec().id);
        }
    }
}

/// Why nothing in the panel can have this key, whichever it's for.
fn unusable(k: KeyCombo) -> Option<Problem> {
    if !keys::can_be_a_panel_key(k.key_code) || k.key_code == ESCAPE {
        return Some(Problem::NotAPanelKey);
    }
    if number(k).is_some() {
        return Some(Problem::NumbersPickATone);
    }
    keys::kept_by_system(keys::os(), k).map(Problem::ReservedBySystem)
}

// MARK: - Which key does what

/// The panel's keys as they are now.
#[derive(Clone, Debug, PartialEq)]
pub struct Keymap(Vec<Bound>);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Bound {
    action: Action,
    /// None: something else was given its default, and it has nothing to fall back on.
    key: Option<KeyCombo>,
    /// Someone picked it, so it can be put back.
    chosen: bool,
}

impl Default for Keymap {
    fn default() -> Self {
        Keymap::of(&Saved::default(), [None, None])
    }
}

impl Keymap {
    /// `everywhere`: the shortcuts that open Iris and Quick Fix. The computer takes those before the panel
    /// sees them, so a key chosen here that has become one of them goes back to its default.
    ///
    /// A chosen key wins over another action's default (which a later Iris may bring): that one takes the
    /// key it also answers to, or waits in Settings for someone to give it one. Replace never waits.
    pub fn of(saved: &Saved, everywhere: [Option<Trigger>; 2]) -> Keymap {
        let free = |k: KeyCombo, taken: &[Bound]| !everywhere.contains(&Some(Trigger::Keys(k))) && !taken.iter().any(|b| b.key == Some(k));
        let mut bound: Vec<Bound> = vec![];
        let changeable = || Action::ALL.iter().copied().filter(|a| a.is_changeable());
        let replace = saved.chosen(Action::Replace).filter(|k| free(*k, &[]));
        bound.push(Bound { action: Action::Replace, key: replace.or(Action::Replace.default_key()), chosen: replace.is_some() });
        for action in changeable().filter(|a| *a != Action::Replace) {
            if let Some(key) = saved.chosen(action).filter(|k| free(*k, &bound)) {
                bound.push(Bound { action, key: Some(key), chosen: true });
            }
        }
        for action in changeable() {
            if !bound.iter().any(|b| b.action == action) {
                let key = action.default_key().into_iter().chain(action.also()).find(|k| free(*k, &bound));
                bound.push(Bound { action, key, chosen: false });
            }
        }
        bound.sort_by_key(|b| b.action);
        Keymap(bound)
    }

    /// As the settings have them.
    pub fn now() -> Keymap {
        Keymap::of(&crate::app::with_settings(|s| s.panel_keys.clone()), everywhere())
    }

    fn bound(&self, action: Action) -> Option<&Bound> {
        self.0.iter().find(|b| b.action == action)
    }

    /// The key people can change. None for the two that stay, and for one waiting for a key.
    pub fn key(&self, action: Action) -> Option<KeyCombo> {
        self.bound(action)?.key
    }

    pub fn is_chosen(&self, action: Action) -> bool {
        self.bound(action).is_some_and(|b| b.chosen)
    }

    pub fn any_chosen(&self) -> bool {
        self.0.iter().any(|b| b.chosen)
    }

    /// The action a key is shown for.
    pub fn who_has(&self, k: KeyCombo) -> Option<Action> {
        self.0.iter().find(|b| b.key == Some(k)).map(|b| b.action)
    }

    /// Its caps, for a hint, a row or a button. Empty when it has no key.
    pub fn chip(&self, action: Action) -> String {
        match action.spec().keys {
            Keys::Fixed { shows, .. } => keys::key(shows),
            Keys::Changeable { .. } => self.key(action).map(chip).unwrap_or_default(),
        }
    }

    pub fn said(&self, action: Action) -> String {
        match action.spec().keys {
            Keys::Fixed { says, .. } => says.into(),
            Keys::Changeable { .. } => self.key(action).map_or("no key".into(), said),
        }
    }

    /// The key as VoiceOver takes a button's shortcut: "Command+R".
    pub fn shortcut(&self, action: Action) -> String {
        self.key(action).map(|k| spoken(k, "+")).unwrap_or_default()
    }

    /// "Tab for the next tone", as VoiceOver reads a hint. None when it has no key.
    pub fn heard(&self, action: Action, about: About) -> Option<String> {
        (!self.chip(action).is_empty()).then(|| format!("{} {}", self.said(action), action.tail(about)))
    }

    /// What a key does here, and which tone for a number.
    ///
    /// The key exactly, then Esc and the numbers, then the keys that also work. Last, Return, Tab, the
    /// space bar and ↓ ↑ do what they do alone whatever is held with them (⌘↵, a habit from chat apps),
    /// but Shift and Tab together never go forwards.
    pub fn find(&self, k: KeyCombo) -> Option<(Action, Option<usize>)> {
        let k = KeyCombo { modifiers: k.modifiers & ANY, ..k };
        if let Some(a) = self.who_has(k) {
            return Some((a, None));
        }
        if k.key_code == ESCAPE {
            return Some((Action::Close, None));
        }
        if let Some(n) = number(k) {
            return (1..=6).contains(&n).then(|| (Action::JumpToTone, Some(n - 1)));
        }
        if let Some(a) = Action::ALL.iter().copied().find(|a| a.also().any(|also| also == k)) {
            return Some((a, None));
        }
        let loose = ["enter", "tab", "space", "down", "up"].into_iter().any(|n| keys::panel_key_code(n) == Some(k.key_code));
        let back = keys::panel_key_code("tab") == Some(k.key_code) && k.modifiers & carbon::SHIFT != 0;
        if loose && k.modifiers != 0 {
            let alone = KeyCombo { modifiers: if back { carbon::SHIFT } else { 0 }, ..k };
            return self.who_has(alone).map(|a| (a, None));
        }
        None
    }

    /// What's wrong with giving `action` the key `k`, if anything. One another action has can be swapped
    /// (`PanelSwap`), unless this one has nothing to give for it.
    pub fn problem(&self, action: Action, k: KeyCombo, everywhere: [Option<Trigger>; 2]) -> Option<Problem> {
        if let Some(p) = unusable(k) {
            return Some(p);
        }
        match everywhere.iter().position(|t| *t == Some(Trigger::Keys(k))) {
            Some(0) => return Some(Problem::OpensIris),
            Some(_) => return Some(Problem::IsQuickFix),
            None => {}
        }
        let other = self.who_has(k).filter(|o| *o != action)?;
        Some(if self.key(action).is_some() { Problem::PanelSwap(other) } else { Problem::PanelTaken(other) })
    }
}

/// The shortcuts that open Iris and Quick Fix.
pub fn everywhere() -> [Option<Trigger>; 2] {
    crate::app::with_settings(|s| [Some(s.open_shortcut), s.quick_fix_shortcut])
}

/// Settings' rows.
pub fn rows() -> impl Iterator<Item = Action> {
    Action::ALL.iter().copied()
}

// MARK: - Someone still typing

/// Keeps what's typed by someone who hasn't noticed the panel yet from doing anything there. The panel
/// opens while people are typing, and a key like R is then just the next letter of a word.
#[derive(Clone, Copy, Debug, Default)]
pub struct Typing {
    /// When a key was last pressed that only means something to someone writing.
    stray: Option<f64>,
}

impl Typing {
    /// How long nobody has been typing before a letter counts, and how long the answer has been there
    /// before one that would lose it does (`Spec::careful`).
    pub const WAIT: f64 = 0.5;

    /// Whether a press counts. `k`: none for a key Iris has no name for, which is how a comma comes on
    /// Windows. `does`: what the key would do now, if anything. `answered`: when the answer (or the note
    /// that there isn't one) was last put on the paper; none while Iris is still writing.
    pub fn lets(&mut self, k: Option<KeyCombo>, does: Option<Action>, held: bool, now: f64, answered: Option<f64>) -> bool {
        let long_ago = |t: f64| now - t >= Self::WAIT;
        let typing = k.is_none_or(|k| types(keys::os(), k));
        let Some(spec) = does.map(Action::spec) else {
            if typing {
                self.stray = Some(now);
            }
            return false;
        };
        if held && !spec.repeats {
            return false;
        }
        let ready = !spec.careful || answered.is_some_and(long_ago);
        if typing && !(ready && self.stray.is_none_or(long_ago)) {
            self.stray = Some(now);
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(name: &str) -> KeyCombo {
        named(name).unwrap_or_else(|| panic!("no key called {name}"))
    }

    fn with(keys: &[(Action, &str)]) -> (Saved, Keymap) {
        let mut saved = Saved::default();
        for (a, name) in keys {
            saved.set(*a, Some(k(name)));
        }
        let map = Keymap::of(&saved, [None, None]);
        (saved, map)
    }

    const FIX: About = About { one: One::Fix, again: false };

    /// The one place an action's key and words come from. A new one that's missing any of them fails here
    /// (one missing from `spec`, `hint`, `tail` or `OpeningView::act` doesn't compile).
    #[test]
    fn every_action_is_listed_hinted_spoken_and_saved_from_this_list() {
        let map = Keymap::default();
        let mut ids: Vec<&str> = vec![];
        for a in Action::ALL.iter().copied() {
            let spec = a.spec();
            assert!(rows().any(|r| r == a), "{a:?} has no row in Settings");
            assert!(!spec.what.is_empty() && !spec.name.is_empty(), "{a:?} has no words");
            assert!(!map.chip(a).is_empty(), "{a:?} has no key to show");
            assert!(!map.said(a).is_empty() && map.heard(a, FIX).unwrap().starts_with(&map.said(a)), "{a:?} says nothing aloud");
            assert!(!ids.contains(&spec.id), "two actions are saved as {}", spec.id);
            ids.push(spec.id);
            for again in [false, true] {
                for one in [One::Fix, One::Change] {
                    let words = a.hint(About { one, again });
                    assert!(words.windows(2).all(|w| w[0].len() > w[1].len()), "{a:?}: the fullest words first");
                }
            }
            let want = if a == Action::JumpToTone { Some(2) } else { None };
            let key = match a { Action::JumpToTone => k("3"), Action::Close => k("escape"), _ => map.key(a).unwrap() };
            assert_eq!(map.find(key), Some((a, want)), "{a:?}'s own key does it");
        }
        // Released: these names are in people's settings files.
        assert_eq!(ids, ["replace", "nextTone", "previousTone", "nextFix", "previousFix", "undoFix", "copy", "tryAgain", "jumpToTone", "close"]);
    }

    /// Nothing else in the app writes one of these keys by hand, or it would be wrong once it's changed.
    #[test]
    fn no_panel_key_is_written_anywhere_else() {
        use std::path::{Path, PathBuf};
        fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let p = entry.unwrap().path();
                if p.is_dir() { collect(&p, out) } else if p.extension().is_some_and(|e| e == "rs") { out.push(p) }
            }
        }
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = vec![];
        collect(&src, &mut files);
        // Every way there is to write one of the keys Iris comes with: its name, its cap, its spoken words.
        let mut banned: Vec<String> = vec!["\"cmd-r\"".into()];
        for a in Action::ALL.iter().copied() {
            let Keys::Changeable { first, .. } = a.spec().keys else { continue };
            let (key, tail) = (first.combo(keys::os()).unwrap(), a.tail(FIX));
            banned.push(format!("keys::key(\"{}\")", chip(key)));
            banned.push(format!("\"{} {}", said(key), tail.split(' ').next().unwrap()));
            match first {
                Key::Alone(_) => {}
                Key::Shift(l) => banned.push(format!("\"shift-{l}\"")),
                Key::Command(l) => {
                    let l = l.to_uppercase();
                    banned.extend([format!("\"cmd-{}\"", l.to_lowercase()), format!("keys::command(\"{l}\")")]);
                    banned.extend(["Command", "Control"].iter().flat_map(|held| [format!("{held} {l}"), format!("{held}+{l}")]));
                }
            }
        }
        for path in files {
            let rel = path.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
            // The list itself, and the made-up states pictures are drawn from.
            if rel == "panel_keys.rs" || rel == "scenes.rs" {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            // Tests may name a key; what people see and press may not.
            let text = text.split("#[cfg(test)]\nmod tests").next().unwrap();
            for (i, line) in text.lines().enumerate() {
                let code = line.find("//").map_or(line, |at| &line[..at]);
                for banned in &banned {
                    let own = rel == "text_field.rs" && banned == "\"shift-tab\"";
                    assert!(own || !code.contains(banned.as_str()), "{rel}:{} writes {banned}: take it from `Keymap`", i + 1);
                }
            }
        }
    }

    #[test]
    fn the_defaults_do_what_they_always_did_and_r_tries_again() {
        let map = Keymap::default();
        let does = |name: &str| map.find(k(name)).map(|(a, _)| a);
        assert_eq!(map.key(Action::TryAgain), Some(k("r")));
        assert_eq!(does("r"), Some(Action::TryAgain));
        assert_eq!(does("cmd-r"), Some(Action::TryAgain), "the key it was keeps working");
        assert_eq!(does("cmd-c"), Some(Action::Copy));
        assert_eq!((does("tab"), does("right")), (Some(Action::NextTone), Some(Action::NextTone)));
        assert_eq!((does("shift-tab"), does("left")), (Some(Action::PreviousTone), Some(Action::PreviousTone)));
        assert_eq!((does("up"), does("down"), does("space")), (Some(Action::PreviousFix), Some(Action::NextFix), Some(Action::UndoFix)));
        assert_eq!(map.find(k("6")), Some((Action::JumpToTone, Some(5))));
        // France types a number with Shift.
        assert_eq!(map.find(k("shift-1")), Some((Action::JumpToTone, Some(0))));
        for nothing in ["c", "7", "0", "alt-r", "ctrl-alt-r", "shift-r", "cmd-left", "cmd-1", "f5"] {
            assert_eq!(does(nothing), None, "{nothing}");
        }
        // Habits from other apps still press the button and close.
        for replace in ["enter", "return", "cmd-enter", "shift-enter"] {
            assert_eq!(does(replace), Some(Action::Replace), "{replace}");
        }
        assert_eq!(does("shift-escape"), Some(Action::Close));
        assert_eq!(does("ctrl-shift-tab"), Some(Action::PreviousTone));
    }

    #[test]
    fn a_changed_key_does_it_and_the_old_one_stops() {
        let (_, map) = with(&[(Action::Replace, "cmd-enter"), (Action::NextTone, "j"), (Action::TryAgain, "f5")]);
        let does = |name: &str| map.find(k(name)).map(|(a, _)| a);
        assert_eq!(does("cmd-enter"), Some(Action::Replace));
        assert_eq!((does("enter"), does("shift-enter")), (None, None), "Return on its own no longer replaces");
        assert_eq!((does("j"), does("tab"), does("right")), (Some(Action::NextTone), None, Some(Action::NextTone)));
        assert_eq!(does("shift-tab"), Some(Action::PreviousTone));
        assert_eq!((does("f5"), does("r"), does("cmd-r")), (Some(Action::TryAgain), None, Some(Action::TryAgain)));
        // A key that only also works gives way to whoever is given it.
        let (_, map) = with(&[(Action::Copy, "cmd-r"), (Action::UndoFix, "right")]);
        assert_eq!(map.find(k("cmd-r")).unwrap().0, Action::Copy);
        assert_eq!(map.find(k("right")).unwrap().0, Action::UndoFix);
    }

    #[test]
    fn a_taken_key_is_swapped_so_nothing_is_left_without() {
        let everywhere = [Some(Trigger::Keys(k("ctrl-alt-g"))), Some(Trigger::Keys(k("ctrl-alt-shift-g")))];
        let mut saved = Saved::default();
        let map = Keymap::of(&saved, everywhere);
        let problem = |k| map.problem(Action::Copy, k, everywhere);
        assert_eq!(problem(k("r")), Some(Problem::PanelSwap(Action::TryAgain)));
        assert!(!problem(k("r")).unwrap().is_blocking());
        saved.choose(&map, Action::Copy, k("r"));
        let after = Keymap::of(&saved, everywhere);
        assert_eq!((after.key(Action::Copy), after.key(Action::TryAgain)), (Some(k("r")), Some(k("cmd-c"))));
        // Swapped back, nothing is saved: both are as they came.
        saved.choose(&after, Action::Copy, k("cmd-c"));
        assert!(saved.is_empty());
        // Its own key is no problem, and neither is one that only also works.
        assert_eq!((problem(k("cmd-c")), problem(k("cmd-r")), problem(k("left"))), (None, None, None));
        // These can't be had, whoever asks.
        for (key, want) in [("ctrl-alt-g", Problem::OpensIris), ("ctrl-alt-shift-g", Problem::IsQuickFix), ("4", Problem::NumbersPickATone), ("escape", Problem::NotAPanelKey)] {
            assert_eq!(problem(k(key)), Some(want.clone()), "{key}");
            assert!(want.is_blocking());
        }
        assert!(matches!(problem(k(if keys::is_mac() { "cmd-tab" } else { "alt-tab" })), Some(Problem::ReservedBySystem(_))));
        // Return can go to something else only once Replace has another key.
        assert_eq!(problem(k("enter")), Some(Problem::PanelSwap(Action::Replace)));
    }

    /// However the file came to say it, the panel can always be closed and its button pressed.
    #[test]
    fn nobody_can_lock_themselves_out() {
        let names = ["enter", "escape", "tab", "shift-tab", "space", "up", "down", "r", "cmd-c", "1", "cmd-r"];
        for a in Action::ALL.iter().copied() {
            for b in Action::ALL.iter().copied() {
                for name in names {
                    let mut saved = Saved::default();
                    for x in [a, b] {
                        saved.0.insert(x.spec().id.into(), serde_json::json!(k(name)));
                    }
                    let map = Keymap::of(&saved, [Some(Trigger::Keys(k("r"))), None]);
                    assert_eq!(map.find(k("escape")), Some((Action::Close, None)));
                    let replace = map.key(Action::Replace).expect("Replace always has a key");
                    assert_eq!(map.find(replace), Some((Action::Replace, None)));
                    let mut keys: Vec<KeyCombo> = Action::ALL.iter().filter_map(|a| map.key(*a)).collect();
                    let all = keys.len();
                    keys.sort_by_key(|k| (k.key_code, k.modifiers));
                    keys.dedup();
                    assert_eq!(keys.len(), all, "{a:?} and {b:?} on {name}: a key does two things");
                }
            }
        }
    }

    /// A default a later Iris brings may already be somebody's own key. Theirs stays theirs.
    #[test]
    fn a_chosen_key_wins_over_another_actions_default() {
        // Next tone was given R before Try again had it; ⌘R is what Try again also answers to.
        let (saved, map) = with(&[(Action::NextTone, "r")]);
        assert_eq!((map.key(Action::NextTone), map.key(Action::TryAgain)), (Some(k("r")), Some(k("cmd-r"))));
        assert!(!map.is_chosen(Action::TryAgain));
        // Nothing to fall back on: it waits in Settings, says so, and can't take a key off another.
        let (_, map) = with(&[(Action::NextTone, "space")]);
        assert_eq!((map.key(Action::UndoFix), map.said(Action::UndoFix)), (None, "no key".to_string()));
        assert_eq!(map.problem(Action::UndoFix, k("space"), [None, None]), Some(Problem::PanelTaken(Action::NextTone)));
        assert!(Problem::PanelTaken(Action::NextTone).is_blocking());
        // The shortcut that opens Iris became this key: it goes back to the one it came with.
        let map = Keymap::of(&saved, [Some(Trigger::Keys(k("r"))), None]);
        assert_eq!((map.key(Action::NextTone), map.is_chosen(Action::NextTone)), (Some(k("tab")), false));
    }

    #[test]
    fn only_what_was_changed_is_saved_and_a_newer_iriss_keys_survive() {
        use crate::store::Settings;
        assert!(!serde_json::to_string(&Settings::default()).unwrap().contains("panelKeys"));
        let file = br#"{"onboarded":true,"panelKeys":{"tryAgain":{"keyCode":96,"modifiers":0},"explain":{"keyCode":14,"modifiers":0},"copy":{"tapTwice":"rightShift"},"close":{"keyCode":7,"modifiers":0}}}"#;
        let mut s = Settings::parse(file).unwrap();
        assert!(s.onboarded);
        let map = Keymap::of(&s.panel_keys, [None, None]);
        assert_eq!(map.key(Action::TryAgain), Some(k("f5")));
        assert_eq!(map.key(Action::Copy), Some(k("cmd-c")), "one it can't read has its default");
        assert_eq!(map.find(k("x")), None, "Esc stays the way out");
        // Changing another key, and even restoring them all, leaves the newer Iris's own alone.
        s.panel_keys.choose(&map, Action::NextTone, k("n"));
        let text = serde_json::to_string(&s).unwrap();
        assert!(text.contains(r#""explain":{"keyCode":14"#) && text.contains("tapTwice") && text.contains(r#""nextTone""#), "{text}");
        assert_eq!(Settings::parse(text.as_bytes()).unwrap(), s);
        s.panel_keys.restore();
        assert_eq!(Keymap::of(&s.panel_keys, [None, None]), Keymap::default());
        assert!(serde_json::to_string(&s).unwrap().contains("explain"));
        // Something else altogether where the keys should be costs only the keys.
        assert_eq!(Keymap::of(&Settings::parse(br#"{"onboarded":true,"panelKeys":[1]}"#).unwrap().panel_keys, [None, None]), Keymap::default());
    }

    #[test]
    fn a_letter_waits_until_nobody_is_typing() {
        let again = Some(Action::TryAgain);
        let lets = |t: &mut Typing, name: &str, does, now, answered| t.lets(Some(k(name)), does, false, now, answered);
        let t = &mut Typing::default();
        assert!(!lets(t, "r", again, 1.0, None), "Iris is still writing");
        let t = &mut Typing::default();
        assert!(!lets(t, "r", again, 1.3, Some(1.0)), "the answer has only just come");
        assert!(!lets(t, "r", again, 1.7, Some(1.0)), "and they're still typing");
        assert!(lets(t, "r", again, 2.3, Some(1.0)));
        // "great r…": the letters before it say someone is typing, however long the answer has been there.
        let t = &mut Typing::default();
        for (i, letter) in ["g", "e", "a", "t", "space"].into_iter().enumerate() {
            assert!(!lets(t, letter, None, 5.0 + i as f64 * 0.15, Some(1.0)));
        }
        assert!(!lets(t, "r", again, 5.8, Some(1.0)));
        assert!(lets(t, "r", again, 6.4, Some(1.0)));
        // So do a correction, and a comma, which has no name on Windows.
        for before in [Some(k("backspace")), None] {
            let t = &mut Typing::default();
            assert!(!t.lets(before, None, false, 5.0, Some(1.0)));
            assert!(!lets(t, "r", again, 5.3, Some(1.0)), "right after {before:?}");
        }
        // A key that loses nothing doesn't wait for the answer, but a word being typed never sets it off:
        // é is on the 2 in France, and "l'été" once went to another tone.
        let t = &mut Typing::default();
        assert!(lets(t, "2", Some(Action::JumpToTone), 1.0, None));
        assert!(lets(t, "j", Some(Action::NextTone), 1.1, None) && lets(t, "j", Some(Action::NextTone), 1.3, None), "pressed twice, it goes two on");
        assert!(!lets(t, "l", None, 2.0, None));
        assert!(!lets(t, "2", Some(Action::JumpToTone), 2.2, None) && !lets(t, "j", Some(Action::NextTone), 2.4, None));
        // Keys nobody writes with count at once.
        let t = &mut Typing::default();
        assert!(!lets(t, "l", None, 0.9, None));
        assert!(lets(t, "cmd-r", again, 1.0, None));
        assert!(lets(t, "enter", Some(Action::Replace), 1.0, None));
        assert!(!lets(t, "space", Some(Action::Replace), 1.0, None), "the space bar as Replace waits too");
        // Leaned on: from fix to fix goes on, another version doesn't.
        assert!(t.lets(Some(k("down")), Some(Action::NextFix), true, 9.0, Some(1.0)));
        assert!(!t.lets(Some(k("r")), again, true, 9.0, Some(1.0)) && !t.lets(Some(k("cmd-r")), again, true, 9.0, Some(1.0)));
    }

    #[test]
    fn what_types_differs_between_the_two() {
        for (os, name, want) in [
            (Os::Mac, "r", true), (Os::Mac, "shift-r", true), (Os::Mac, "alt-r", true), (Os::Mac, "ctrl-r", false),
            (Os::Windows, "r", true), (Os::Windows, "alt-r", false), (Os::Windows, "ctrl-alt-r", true), (Os::Windows, "ctrl-r", false),
            (Os::Mac, "space", true), (Os::Mac, "backspace", true), (Os::Mac, "cmd-backspace", false), (Os::Mac, "tab", false), (Os::Mac, "down", false), (Os::Mac, "f5", false), (Os::Windows, "enter", false),
        ] {
            assert_eq!(types(os, k(name)), want, "{os:?} {name}");
        }
    }

    #[test]
    fn keys_are_written_and_read_as_this_computer_does() {
        if !keys::is_mac() {
            return;
        }
        let map = Keymap::default();
        let chips: Vec<String> = Action::ALL.iter().map(|a| map.chip(*a)).collect();
        assert_eq!(chips, ["↵", "⇥", "⇧⇥", "↓", "↑", "space", "⌘C", "R", "1–6", "esc"]);
        assert_eq!(map.heard(Action::NextTone, FIX).unwrap(), "Tab for the next tone");
        assert_eq!(map.heard(Action::NextFix, FIX).unwrap(), "Down arrow to undo one fix");
        assert_eq!(map.heard(Action::UndoFix, About { one: One::Change, again: true }).unwrap(), "Space to redo this change");
        assert_eq!(map.heard(Action::TryAgain, FIX).unwrap(), "R to try again");
        assert_eq!(map.shortcut(Action::Replace), "Return");
        assert_eq!((said(k("cmd-shift-r")), chip(k("ctrl-alt-shift-cmd-f12"))), ("Shift Command R".into(), "⌃⌥⇧⌘F12".into()));
        assert_eq!((named("hyper-r"), named("["), named("")), (None, None, None));
    }
}
