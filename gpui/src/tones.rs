//! Tone configuration (`ToneList`): built-in tones, custom tones, ordering, visibility,
//! default tone, and per-app starting tones.

use serde_json::{Value, json};
use unicode_segmentation::UnicodeSegmentation;

use crate::brain::Mode;
use crate::store::Settings;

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
        // Cut, then trim: a cut that lands after a space would leave one a restart then drops.
        let cut: String = collapsed.graphemes(true).take(Self::MAX_LABEL_CHARS).collect();
        cut.trim_end().to_string()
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
    #[cfg(test)]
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

/// Changes the tones and saves them.
pub fn change(f: impl FnOnce(&mut ToneList)) {
    crate::app::change(|s| {
        let mut list = ToneList::from_settings(s);
        f(&mut list);
        list.store(s);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    // Found by a Tear property: a name cut right after a space kept it until a restart.
    #[test]
    fn a_cut_label_reads_the_same_after_a_restart() {
        let once = ToneList::clean_label("aaaaaaaaaaaaaaaaaaa bbb");
        assert_eq!(once, "aaaaaaaaaaaaaaaaaaa");
        assert_eq!(ToneList::clean_label(&once), once);
    }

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
}
