//! The tones and the shortcuts' keys as Settings shows them: `ToneList`'s rules (IrisCore's
//! ToneList.swift) over the parts the settings store, and `KeyCombo`'s keycaps and the rules a
//! recorded shortcut is checked against (`ShortcutProblem`, Hotkey.swift).

use serde_json::{Value, json};
use unicode_segmentation::UnicodeSegmentation;

use crate::brain::Mode;
use crate::store::{KeyCombo, Settings, SingleKey, Trigger, carbon};

/// `Mode.builtInTones` (Prompts.swift), in their order.
pub fn built_in() -> Vec<Mode> {
    let m = |id: &str, label: &str, instruction: &str| Mode { id: id.into(), label: label.into(), instruction: instruction.into() };
    vec![
        m("professional", "Professional", "Sound clear and professional, like a capable colleague. Not stiff or flowery: no \"I hope this finds you well\", no \"kindly\". Professional changes how a thing is said, never whether it is said: a complaint, a disagreement, a refusal, frustration, an apology, thanks, and a courtesy like \"I know it's late\" all stay, put calmly and plainly. Never drop a point because it is blunt, and never soften a complaint into a request. Keep the point, not the wording: say each point in plain professional words, turning slang, sarcasm, insults and filler words like \"really\" or \"super\" into calm, direct language, so it reads as a colleague wrote it, not as the draft with its spelling fixed."),
        m("friendly", "Friendly", "Sound warm and easygoing, like a teammate people enjoy working with. Use contractions and plain, everyday words. Show warmth with words, never emoji: every rewrite gets one warm touch, such as a thanks, a word of acknowledgment, or a friendly opener like \"Hey\" or \"Quick heads-up:\". When the message is routine, one light, good-natured turn of phrase can make it friendlier; leave it out for bad news, apologies, complaints, or anything urgent, and never use sarcasm or joke about anyone. At most one exclamation mark. No filler openers like \"Hope you're doing well\". Be warm in the wording, never by hedging: if it says something will happen, it still will."),
        m("concise", "Shorter", "Make it as short as possible by cutting filler words and repetition. Every fact, question, request, and condition stays."),
        m("clearer", "Clearer", "Restructure it so the reader knows what to do on the first read: put the main point or request in the first sentence, then the details. Split long sentences, use everyday words, and use a short list when there are several items or steps."),
        m("funny", "Funny", "Add one light, good-natured touch of humor beside the message and change nothing else: keep the message's own words, and invent no facts or details. Never joke about people, mistakes, or anything sensitive. When humor doesn't fit (bad news, an apology, a complaint), only tidy the message."),
    ]
}

/// `Mode.customPrefix`.
pub const CUSTOM: &str = "custom-";

/// `ToneList`: the tones people have, their order, which the panel shows and starts on.
#[derive(Clone, Debug, PartialEq)]
pub struct ToneList {
    pub custom: Vec<Mode>,
    pub order: Vec<String>,
    pub hidden: Vec<String>,
    pub default_id: String,
    /// Bundle ID → the tone the panel opens on there, in bundle ID order.
    pub per_app: Vec<(String, String)>,
}

impl ToneList {
    /// `ToneList.panelRoom`.
    pub const PANEL_ROOM: usize = 6;
    /// Maximum display length (in grapheme clusters) for a custom tone label so the panel's
    /// 6-tab bar stays readable.
    pub const MAX_LABEL_CHARS: usize = 20;

    /// Normalizes a tone label: collapses whitespace/newlines and bounds to `MAX_LABEL_CHARS` graphemes.
    pub fn clean_label(raw: &str) -> String {
        let collapsed: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
        collapsed.graphemes(true).take(Self::MAX_LABEL_CHARS).collect()
    }

    /// True when `name` already matches Fix or any existing built-in/custom tone (case-insensitively).
    pub fn has_label(&self, name: &str) -> bool {
        let key = Self::clean_label(name).to_lowercase();
        if key.is_empty() {
            return false;
        }
        key == "fix" || self.all().iter().any(|t| Self::clean_label(&t.label).to_lowercase() == key)
    }

    /// The list the settings hold (`ToneList.newMac` for what they don't).
    pub fn from_settings(s: &Settings) -> ToneList {
        let custom = s.custom_tones.as_ref().and_then(|v| v.as_array().cloned()).unwrap_or_default().iter().filter_map(|t| {
            let label = Self::clean_label(t["label"].as_str().unwrap_or(""));
            if label.is_empty() {
                return None;
            }
            Some(Mode { id: t["id"].as_str()?.into(), label, instruction: t["instruction"].as_str().unwrap_or("").into() })
        }).collect();
        let mut per_app: Vec<(String, String)> = s.app_modes.as_ref().and_then(|v| v.as_object().cloned()).unwrap_or_default().into_iter()
            .filter_map(|(k, v)| Some((k, v.as_str()?.to_string()))).collect();
        per_app.sort();
        ToneList {
            custom,
            order: s.tone_order.clone().unwrap_or_else(|| built_in().into_iter().map(|m| m.id).collect()),
            hidden: s.hidden_tones.clone().unwrap_or_else(|| vec!["funny".into()]),
            default_id: s.default_mode.clone().unwrap_or_else(|| "fix".into()),
            per_app,
        }
    }

    /// Writes the list back into the settings, in the Swift app's shapes.
    pub fn store(&self, s: &mut Settings) {
        s.custom_tones = Some(Value::Array(self.custom.iter().map(|m| json!({"id": m.id, "label": m.label, "instruction": m.instruction})).collect()));
        s.tone_order = Some(self.order.clone());
        s.hidden_tones = Some(self.hidden.clone());
        s.default_mode = Some(self.default_id.clone());
        s.app_modes = Some(Value::Object(self.per_app.iter().map(|(k, v)| (k.clone(), Value::String(v.clone()))).collect()));
    }

    /// Every tone in order, hidden ones included.
    pub fn all(&self) -> Vec<Mode> {
        let tones: Vec<Mode> = built_in().into_iter().chain(self.custom.iter().cloned()).collect();
        let mut out: Vec<Mode> = self.order.iter().filter_map(|id| tones.iter().find(|t| &t.id == id).cloned()).collect();
        for t in &tones {
            if !out.iter().any(|o| o.id == t.id) {
                out.push(t.clone());
            }
        }
        out
    }

    /// What the panel shows: Fix, then the tones that are on, as many as fit.
    pub fn shown(&self) -> Vec<Mode> {
        std::iter::once(Mode::fix()).chain(self.all().into_iter().filter(|t| !self.hidden.contains(&t.id))).take(Self::PANEL_ROOM).collect()
    }

    /// Which tone ID the panel starts on for `bundle_id` (`ToneList.starting(for:)`):
    /// the app's tone if set and shown, else the default tone if shown, else Fix.
    pub fn starting_for(&self, bundle_id: Option<&str>) -> String {
        let shown = self.shown();
        if let Some(id) = bundle_id.and_then(|b| self.per_app.iter().find(|(k, _)| k == b).map(|(_, m)| m.as_str()))
            && shown.iter().any(|m| m.id == id)
        {
            return id.into();
        }
        if shown.iter().any(|m| m.id == self.default_id) {
            self.default_id.clone()
        } else {
            "fix".into()
        }
    }

    /// The number key that picks this tone in the panel, if the panel shows it.
    pub fn key(&self, id: &str) -> Option<usize> {
        self.shown().iter().position(|m| m.id == id).map(|i| i + 1)
    }

    pub fn move_by(&mut self, id: &str, by: isize) {
        let mut ids: Vec<String> = self.all().into_iter().map(|m| m.id).collect();
        let Some(i) = ids.iter().position(|x| x == id) else { return };
        let j = i as isize + by;
        if j < 0 || j as usize >= ids.len() {
            return;
        }
        ids.swap(i, j as usize);
        self.order = ids;
    }

    /// Adds a tone of the writer's own, with an id no built-in tone can have.
    /// Rejects blank or duplicate tone names and bounds labels to `MAX_LABEL_CHARS` graphemes.
    pub fn add(&mut self, name: &str, instruction: &str) {
        let label = Self::clean_label(name);
        if label.is_empty() || self.has_label(&label) {
            return;
        }
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let id = format!("{CUSTOM}{:08X}", (n ^ (n >> 32)) as u32);
        self.custom.push(Mode { id, label, instruction: instruction.trim().into() });
        self.order = self.all().into_iter().map(|m| m.id).collect();
    }

    /// Removes a tone of the writer's own, and everything that pointed at it.
    pub fn remove(&mut self, id: &str) {
        self.custom.retain(|m| m.id != id);
        self.order.retain(|x| x != id);
        self.hidden.retain(|x| x != id);
        if self.default_id == id {
            self.default_id = "fix".into();
        }
        self.per_app.retain(|(_, m)| m != id);
    }

    pub fn set_hidden(&mut self, id: &str, hidden: bool) {
        self.hidden.retain(|x| x != id);
        if hidden {
            self.hidden.push(id.into());
        }
    }
}

/// Changes the tones, saves them, and tells the brain (the panel's tones come from it).
pub fn change(f: impl FnOnce(&mut ToneList)) {
    crate::app::change(|s| {
        let mut list = ToneList::from_settings(s);
        f(&mut list);
        list.store(s);
    });
    crate::brain::tones(None);
}

// MARK: - Keys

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

/// `KeyCombo.keycaps`: the modifiers with their words, then the key, as this system writes them
/// (`keys::caps`: ⌃ ⌥ ⇧ ⌘ on the Mac, Ctrl Alt Shift Win on Windows).
pub fn caps(k: KeyCombo) -> Vec<Cap> {
    crate::keys::caps(k).into_iter().map(cap_from_label).collect()
}

pub fn cap_from_label(cap: String) -> Cap {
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

/// Keycaps for any `Trigger` (used by Try Bench, NoteDemo, and Setup).
pub fn trigger_caps(t: Trigger) -> Vec<Cap> {
    match t {
        Trigger::Keys(k) => caps(k),
        Trigger::TapTwice(k) => {
            let c = cap_from_label(crate::keys::single_key_cap(k).to_string());
            vec![c, c]
        }
        Trigger::Hold(k) => vec![cap_from_label(crate::keys::single_key_cap(k).to_string())],
    }
}

/// One cap for a physical modifier key.
pub fn single_key_cap(k: SingleKey) -> Cap {
    cap_from_label(crate::keys::single_key_cap(k).to_string())
}

/// `KeyCombo.spoken`.
pub fn spoken(k: KeyCombo) -> String {
    crate::keys::caps(k).iter().map(|c| crate::keys::spoken_cap(c)).collect::<Vec<_>>().join(" + ")
}

/// A trigger read aloud (accessibility).
pub fn spoken_trigger(t: Trigger) -> String {
    match t {
        Trigger::Keys(k) => spoken(k),
        Trigger::TapTwice(k) => {
            let cap = crate::keys::spoken_cap(crate::keys::single_key_cap(k));
            match k.side() {
                Some(side) => format!("tap {side} {cap} twice"),
                None => format!("tap {cap} twice"),
            }
        }
        Trigger::Hold(k) => {
            let cap = crate::keys::spoken_cap(crate::keys::single_key_cap(k));
            match k.side() {
                Some(side) => format!("hold {side} {cap}"),
                None => format!("hold {cap}"),
            }
        }
    }
}

/// `ShortcutProblem`: what's wrong with a shortcut, if anything.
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
                if crate::keys::is_mac() {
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
            Problem::ReservedBySystem(w) => format!("{} uses this for {w}. Pick another.", if crate::keys::is_mac() { "macOS" } else { "Windows" }),
            Problem::CommonConflict(w) => format!("Usually taken by {w}."),
            Problem::UsedByOtherIrisShortcut => "Pick different keys so they don't clash.".into(),
            Problem::TakenByAnotherApp => "Pick another shortcut so it reaches Iris.".into(),
            Problem::ShiftTwiceQuickFix => "Shift twice fires while you type.".into(),
            Problem::NearClash => "Same key as your other shortcut.".into(),
        }
    }

    pub fn message(&self) -> String {
        match self {
            Problem::NeedsModifier => format!("Add {} so it doesn't fire while you type.", crate::keys::needed_modifiers()),
            Problem::ReservedBySystem(w) => format!("{} uses this for {w}. Pick another.", if crate::keys::is_mac() { "macOS" } else { "Windows" }),
            Problem::CommonConflict(w) => format!("Usually taken by {w}."),
            Problem::UsedByOtherIrisShortcut => "Your other Iris shortcut already uses this.".into(),
            Problem::TakenByAnotherApp => "Another app already uses this shortcut.".into(),
            Problem::ShiftTwiceQuickFix => "Shift twice fires while you type.".into(),
            Problem::NearClash => "Same key as your other shortcut.".into(),
        }
    }
    /// Warnings can still be saved; errors can't.
    pub fn is_blocking(&self) -> bool {
        !matches!(self, Problem::CommonConflict(_) | Problem::NearClash)
    }

    pub fn check_trigger(trigger: Trigger, other: Option<Trigger>, is_quick_fix: bool) -> Option<Problem> {
        Self::check_trigger_for(crate::keys::os(), trigger, other, is_quick_fix)
    }

    pub fn check_trigger_for(os: crate::keys::Os, trigger: Trigger, other: Option<Trigger>, is_quick_fix: bool) -> Option<Problem> {
        if other == Some(trigger) {
            return Some(Problem::UsedByOtherIrisShortcut);
        }
        match trigger {
            Trigger::Keys(combo) => {
                if os == crate::keys::Os::Mac {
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
                    crate::keys::Os::Mac => {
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
                    crate::keys::Os::Windows => match key {
                        SingleKey::LeftOption | SingleKey::RightOption => return Some(Problem::ReservedBySystem("app menus")),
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

    pub fn check(combo: KeyCombo, other: Option<KeyCombo>) -> Option<Problem> {
        Self::check_trigger(Trigger::Keys(combo), other.map(Trigger::Keys), false)
    }

    fn check_mac(combo: KeyCombo) -> Option<Problem> {
        use carbon::{CMD, CONTROL, OPTION};
        if combo.modifiers & (CONTROL | OPTION | CMD) == 0 {
            return Some(Problem::NeedsModifier);
        }
        // Carbon key codes: Space 49, Tab 48, Q 12, W 13, C 8, V 9, X 7, Z 6, A 0, S 1, H 4, M 46, K 40, B 11, I 34.
        let reserved: [(u32, u32, &str); 14] = [
            (49, CMD, "Spotlight"), (49, CONTROL, "switching input languages"), (49, CONTROL | OPTION, "switching input languages"),
            (48, CMD, "switching apps"), (12, CMD, "Quit"), (13, CMD, "Close window"), (8, CMD, "Copy"), (9, CMD, "Paste"), (7, CMD, "Cut"),
            (6, CMD, "Undo"), (0, CMD, "Select All"), (1, CMD, "Save"), (4, CMD, "Hide"), (46, CMD, "Minimize"),
        ];
        if let Some(r) = reserved.iter().find(|r| r.0 == combo.key_code && r.1 == combo.modifiers) {
            return Some(Problem::ReservedBySystem(r.2));
        }
        let common: [(u32, u32, &str); 5] = [
            (49, OPTION, "ChatGPT and Raycast"), (49, CMD | OPTION, "Finder search"), (40, CMD, "Slack's quick switcher"),
            (11, CMD, "Bold in Slack and most editors"), (34, CMD, "Italic in Slack and most editors"),
        ];
        if let Some(c) = common.iter().find(|c| c.0 == combo.key_code && c.1 == combo.modifiers) {
            return Some(Problem::CommonConflict(c.2));
        }
        None
    }

    /// Windows' own keys, by the same Carbon codes (the ⌘ bit is the Windows key there). Win+G,
    /// Win+V, Ctrl+Win+V and Win+Alt+G were measured taken with RegisterHotKey on Windows 11.
    fn check_windows(combo: KeyCombo) -> Option<Problem> {
        use carbon::{CMD as WIN, CONTROL as CTRL, OPTION as ALT, SHIFT};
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
        if let Some(r) = reserved.iter().find(|r| r.0 == combo.key_code && r.1 == combo.modifiers) {
            return Some(Problem::ReservedBySystem(r.2));
        }
        let common: [(u32, u32, &str); 5] = [
            (49, ALT, "PowerToys Run and the window menu"), (49, CTRL, "switching input languages"),
            (0, CTRL, "Select All"), (1, CTRL, "Save"), (11, CTRL, "Bold in most editors"),
        ];
        if let Some(c) = common.iter().find(|c| c.0 == combo.key_code && c.1 == combo.modifiers) {
            return Some(Problem::CommonConflict(c.2));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tone_list_rules() {
        let s = Settings::default();
        let mut l = ToneList::from_settings(&s);
        assert_eq!(l.shown().iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["fix", "professional", "friendly", "concise", "clearer"]);
        assert_eq!(l.key("funny"), None);
        l.move_by("friendly", -1);
        assert_eq!(l.all()[0].id, "friendly");
        l.add("Pirate", "Arr");
        let id = l.all().last().unwrap().id.clone();
        assert!(id.starts_with(CUSTOM));
        l.default_id = id.clone();
        l.per_app.push(("com.apple.mail".into(), id.clone()));
        l.remove(&id);
        assert_eq!(l.default_id, "fix");
        assert!(l.per_app.is_empty());
        // Tone labels cap at MAX_LABEL_CHARS graphemes and reject blanks or duplicates.
        l.add("   ", "blank");
        assert!(l.custom.is_empty());
        l.add("Benachrichtigungseinstellungen", "German");
        assert_eq!(l.custom.len(), 1);
        assert_eq!(l.custom[0].label.chars().count(), ToneList::MAX_LABEL_CHARS);
        l.add("fix", "duplicate built-in");
        l.add("benachrichtigungsein", "duplicate custom");
        assert_eq!(l.custom.len(), 1);
    }

    #[test]
    fn starting_for_respects_per_app_custom_and_hidden() {
        let mut l = ToneList::from_settings(&Settings::default());
        assert_eq!(l.starting_for(None), "fix");
        // Enabling Funny gives 6 shown tones (indices 0..=5).
        l.set_hidden("funny", false);
        assert_eq!(l.shown().len(), ToneList::PANEL_ROOM);
        assert_eq!(l.key("funny"), Some(6));
        l.default_id = "funny".into();
        assert_eq!(l.starting_for(None), "funny");
        assert_eq!(l.starting_for(Some("com.apple.mail")), "funny");
        // Per-app override wins when shown.
        l.per_app.push(("com.apple.mail".into(), "professional".into()));
        assert_eq!(l.starting_for(Some("com.apple.mail")), "professional");
        // Hiding the per-app tone falls back to default_id when shown, matching ToneList.swift.
        l.set_hidden("professional", true);
        assert_eq!(l.starting_for(Some("com.apple.mail")), "funny");
        // Hiding the default tone too falls back to Fix.
        l.set_hidden("funny", true);
        assert_eq!(l.starting_for(Some("com.apple.mail")), "fix");
        assert_eq!(l.starting_for(None), "fix");
    }

    #[test]
    fn shortcut_problems() {
        let cmd_c = KeyCombo { key_code: 8, modifiers: carbon::CMD };
        assert_eq!(Problem::check(cmd_c, None), Some(Problem::ReservedBySystem("Copy")));
        assert_eq!(Problem::check(KeyCombo { key_code: 5, modifiers: 0 }, None), Some(Problem::NeedsModifier));
        assert!(!Problem::check(KeyCombo { key_code: 40, modifiers: carbon::CMD }, None).unwrap().is_blocking());
        assert_eq!(Problem::check(KeyCombo::OPEN, None), None);
        assert_eq!(Problem::check_windows(crate::keys::open_default_for(crate::keys::Os::Windows)), None);
        assert_eq!(Problem::check_windows(crate::keys::quick_fix_default_for(crate::keys::Os::Windows)), None);
        // TapTwice & Hold validation rules (Mac & Windows).
        use crate::keys::Os;
        assert_eq!(Problem::check_trigger_for(Os::Mac, Trigger::TapTwice(SingleKey::RightOption), None, false), None);
        assert_eq!(Problem::check_trigger_for(Os::Mac, crate::keys::quick_fix_default_trigger(), Some(Trigger::Keys(KeyCombo::OPEN)), true), None);
        assert_eq!(Problem::check_trigger_for(Os::Windows, crate::keys::quick_fix_default_trigger(), Some(Trigger::Keys(crate::keys::open_default_for(Os::Windows))), true), None);
        assert_eq!(Problem::check_trigger_for(Os::Mac, Trigger::TapTwice(SingleKey::Fn), None, false), Some(Problem::ReservedBySystem("dictation and emoji")));
        assert!(Problem::check_trigger_for(Os::Mac, Trigger::TapTwice(SingleKey::Fn), None, false).unwrap().is_blocking());
        assert!(!Problem::check_trigger_for(Os::Mac, Trigger::TapTwice(SingleKey::LeftCommand), None, false).unwrap().is_blocking());
        assert_eq!(Problem::check_trigger_for(Os::Mac, Trigger::TapTwice(SingleKey::LeftShift), None, true), Some(Problem::ShiftTwiceQuickFix));
        assert_eq!(Problem::check_trigger_for(Os::Mac, Trigger::TapTwice(SingleKey::LeftShift), None, false), None);
        let near = Problem::check_trigger_for(Os::Mac, Trigger::Hold(SingleKey::RightOption), Some(Trigger::TapTwice(SingleKey::RightOption)), false);
        assert_eq!(near, Some(Problem::NearClash));
        assert!(!near.unwrap().is_blocking());
        assert_eq!(Problem::check_trigger_for(Os::Mac, Trigger::Hold(SingleKey::LeftOption), Some(Trigger::TapTwice(SingleKey::RightOption)), false), None);
        assert_eq!(Problem::check_trigger_for(Os::Windows, Trigger::TapTwice(SingleKey::LeftOption), None, false), Some(Problem::ReservedBySystem("app menus")));
        assert_eq!(Problem::check_trigger_for(Os::Windows, Trigger::Hold(SingleKey::LeftCommand), None, false), Some(Problem::ReservedBySystem("the Start menu")));
        assert_eq!(Problem::check_trigger_for(Os::Windows, Trigger::TapTwice(SingleKey::RightControl), None, false), None);
    }
}
