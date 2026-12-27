//! Iris's settings, saved on this Mac (`AppSettings` in the Swift app). Nothing here leaves it.
//!
//! One JSON file in Application Support, named after the app's bundle ID so a test build never
//! reads or writes the installed Iris's. The names and defaults are the Swift app's; tones,
//! shortcuts and the excluded apps keep the Swift app's JSON shapes (`Mode`, `KeyCombo`,
//! `AppRef`), so the brain (the Swift helper) reads them as they are.

use crate::record::{self, Line, SettingsWhy};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `KeyCombo`: a Carbon key code and modifier mask, as the Swift app stores it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyCombo {
    pub key_code: u32,
    pub modifiers: u32,
}

/// Carbon's modifier bits (`cmdKey`, `shiftKey`, `optionKey`, `controlKey`).
pub mod carbon {
    pub const CMD: u32 = 1 << 8;
    pub const SHIFT: u32 = 1 << 9;
    pub const OPTION: u32 = 1 << 11;
    pub const CONTROL: u32 = 1 << 12;
    pub const KEY_G: u32 = 0x05;
    pub const KEY_I: u32 = 0x22;
}

impl KeyCombo {
    /// ⌃⌥G.
    pub const OPEN: KeyCombo = KeyCombo { key_code: carbon::KEY_G, modifiers: carbon::CONTROL | carbon::OPTION };
    /// ⌃⌥⇧G.
    pub const QUICK_FIX: KeyCombo = KeyCombo { key_code: carbon::KEY_G, modifiers: carbon::CONTROL | carbon::OPTION | carbon::SHIFT };
}

/// One physical modifier key (side-specific), used by Tap twice and Hold triggers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SingleKey {
    LeftOption,
    RightOption,
    LeftControl,
    RightControl,
    LeftShift,
    RightShift,
    LeftCommand,
    RightCommand,
    Fn,
}

impl SingleKey {
    #[cfg(target_os = "macos")]
    pub const fn from_mac_keycode(code: u16) -> Option<SingleKey> {
        match code {
            0x3A => Some(SingleKey::LeftOption),
            0x3D => Some(SingleKey::RightOption),
            0x3B => Some(SingleKey::LeftControl),
            0x3E => Some(SingleKey::RightControl),
            0x38 => Some(SingleKey::LeftShift),
            0x3C => Some(SingleKey::RightShift),
            0x37 => Some(SingleKey::LeftCommand),
            0x36 => Some(SingleKey::RightCommand),
            0x3F => Some(SingleKey::Fn),
            _ => None,
        }
    }

    #[cfg(windows)]
    pub const fn from_win_vk(vk: u32) -> Option<SingleKey> {
        match vk {
            0xA2 => Some(SingleKey::LeftControl),
            0xA3 => Some(SingleKey::RightControl),
            0xA0 => Some(SingleKey::LeftShift),
            0xA1 => Some(SingleKey::RightShift),
            0xA4 => Some(SingleKey::LeftOption),
            0xA5 => Some(SingleKey::RightOption),
            0x5B => Some(SingleKey::LeftCommand),
            0x5C => Some(SingleKey::RightCommand),
            _ => None,
        }
    }

    /// macOS `CGEventFlags` / `NSEventModifierFlags` mask bit for this key's modifier family.
    #[cfg(target_os = "macos")]
    pub const fn mac_flag_mask(self) -> u64 {
        match self {
            SingleKey::LeftShift | SingleKey::RightShift => 1 << 17,     // kCGEventFlagMaskShift
            SingleKey::LeftControl | SingleKey::RightControl => 1 << 18, // kCGEventFlagMaskControl
            SingleKey::LeftOption | SingleKey::RightOption => 1 << 19,   // kCGEventFlagMaskAlternate
            SingleKey::LeftCommand | SingleKey::RightCommand => 1 << 20, // kCGEventFlagMaskCommand
            SingleKey::Fn => 1 << 23,                                    // kCGEventFlagMaskSecondaryFn
        }
    }

    /// macOS device-dependent `NX_DEVICEL*KEYMASK` / `NX_DEVICER*KEYMASK` bit so we can tell
    /// whether this exact physical side went down or up even if the opposite side is held.
    #[cfg(target_os = "macos")]
    pub const fn mac_device_mask(self) -> u64 {
        match self {
            SingleKey::LeftControl => 0x0001,
            SingleKey::LeftShift => 0x0002,
            SingleKey::RightShift => 0x0004,
            SingleKey::LeftCommand => 0x0008,
            SingleKey::RightCommand => 0x0010,
            SingleKey::LeftOption => 0x0020,
            SingleKey::RightOption => 0x0040,
            SingleKey::RightControl => 0x2000,
            SingleKey::Fn => 1 << 23,
        }
    }

    /// Side word ("left", "right") or none for keys without a side (fn).
    pub const fn side(self) -> Option<&'static str> {
        match self {
            SingleKey::LeftOption | SingleKey::LeftControl | SingleKey::LeftShift | SingleKey::LeftCommand => Some("left"),
            SingleKey::RightOption | SingleKey::RightControl | SingleKey::RightShift | SingleKey::RightCommand => Some("right"),
            SingleKey::Fn => None,
        }
    }
}

/// How a person triggers Iris: pressing keys together, tapping a modifier twice, or holding one.
///
/// Backward-compatible JSON: `Trigger::Keys(k)` serializes identically to `KeyCombo`
/// (`{"keyCode":5,"modifiers":6144}`), so older builds and Swift preference imports keep working.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    Keys(KeyCombo),
    TapTwice(SingleKey),
    Hold(SingleKey),
}

impl Trigger {
    #[cfg(test)]
    pub const fn as_keys(self) -> Option<KeyCombo> {
        match self {
            Trigger::Keys(k) => Some(k),
            _ => None,
        }
    }

    pub const fn single_key(self) -> Option<SingleKey> {
        match self {
            Trigger::TapTwice(k) | Trigger::Hold(k) => Some(k),
            Trigger::Keys(_) => None,
        }
    }

    pub const fn needs_tap_listener(self) -> bool {
        !matches!(self, Trigger::Keys(_))
    }
}

impl From<KeyCombo> for Trigger {
    fn from(k: KeyCombo) -> Self {
        Trigger::Keys(k)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum GestureWire {
    TapTwice { key: SingleKey },
    Hold { key: SingleKey },
}

#[derive(Deserialize)]
#[serde(untagged)]
enum TriggerWire {
    Gesture(GestureWire),
    Keys(KeyCombo),
}

impl Serialize for Trigger {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match *self {
            Trigger::Keys(k) => k.serialize(serializer),
            Trigger::TapTwice(key) => GestureWire::TapTwice { key }.serialize(serializer),
            Trigger::Hold(key) => GestureWire::Hold { key }.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for Trigger {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match TriggerWire::deserialize(deserializer)? {
            TriggerWire::Gesture(GestureWire::TapTwice { key }) => Ok(Trigger::TapTwice(key)),
            TriggerWire::Gesture(GestureWire::Hold { key }) => Ok(Trigger::Hold(key)),
            TriggerWire::Keys(k) => Ok(Trigger::Keys(k)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppRef {
    #[serde(rename = "bundleID")]
    pub bundle_id: String,
    pub name: String,
}

/// Where the panel opens (`PanelPlacement`, stored by its Swift names).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Placement {
    AboveField,
    BelowField,
    NearPointer,
}

/// How long Iris remembers checked answers in memory (never written to disk).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AnswerCache {
    Off,
    WhileOpen,
    #[default]
    Recent,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub placement: Placement,
    pub show_panel_when_clean: bool,
    pub show_changes: bool,
    /// "Choose what to fix": each mark in the panel can be clicked, or reached with ↓, to put
    /// the writer's words back. Off, the marks only show what changed (`panel::undoable`).
    pub undo_one: bool,
    pub answer_cache: AnswerCache,
    /// The notes turned off: "undo" (replaced), "undoKeys", "checking", "clean", "excluded".
    pub hidden_notes: Vec<String>,
    pub open_shortcut: Trigger,
    pub quick_fix_shortcut: Option<Trigger>,
    /// The keys inside the panel someone has changed (`panel_keys`).
    #[serde(default, skip_serializing_if = "crate::panel_keys::Saved::is_empty")]
    pub panel_keys: crate::panel_keys::Saved,
    /// `ToneList`'s parts, in the Swift app's shapes (read by the brain): custom tones, their
    /// order, the hidden ones, the starting tone, and the starting tone per app.
    pub custom_tones: Option<Value>,
    pub tone_order: Option<Vec<String>>,
    pub hidden_tones: Option<Vec<String>>,
    pub default_mode: Option<String>,
    pub app_modes: Option<Value>,
    pub style_rules: Vec<String>,
    pub glossary: Vec<String>,
    pub excluded_apps: Vec<AppRef>,
    /// `ModelChoice`'s raw value; none means the one recommended for this Mac.
    pub model: Option<String>,
    pub idle_minutes: u32,
    pub load_at_launch: bool,
    /// "Go easy on this Mac / PC": leaner model memory and quieter motion. `None` picks
    /// automatically (on for machines with 8 GB of memory or less).
    pub light_mode: Option<bool>,
    pub onboarded: bool,
    /// How many times the flower has arrived on this Mac (`BudShow`'s `budArrivals`), for
    /// `opening::arrival_is_full`; none: not counted here yet (the Swift app's count is used).
    pub bud_arrivals: Option<u32>,
    /// The start of the day it last arrived, in seconds since 1970 (`budLastDay`, as Swift
    /// stored it: local midnight).
    pub bud_last_day: Option<f64>,
    /// One-time migration marker on Windows: earlier beta builds (0.5.0–0.6.1) stored `Ctrl+Win+G`
    /// (`Ctrl+Win+Shift+G`) as the default before moving to `Ctrl+Alt+G` (`Ctrl+Alt+Shift+G`).
    /// Marked `true` once checked so someone who intentionally chooses `Ctrl+Win+G` later keeps it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub migrated_win_ctrl_alt: bool,
    /// macOS: keep Iris's flower out of the menu bar. Reopening Iris from Spotlight or
    /// Applications opens Settings so you can still change settings or quit.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hide_menu_bar_icon: bool,
    /// Check GitHub quietly for new versions (and urgent fixes) in the background. On by default
    /// for release installs; turning it off silences all background update checks and notices.
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
    /// The folder the person chose to keep the models in (another drive, say); none: the usual
    /// place. See `place.rs`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_folder: Option<crate::place::ModelFolder>,
}

fn default_true() -> bool {
    true
}

/// Whether this is the Iris people install (`local.iris.app`), not a development build. A
/// development build starts on ⌃⌥I and ⌃⌥⇧I, so it never fights the installed Iris for ⌃⌥G.
pub fn is_installed_iris() -> bool {
    bundle_id() == "local.iris.app"
}

impl Default for Settings {
    fn default() -> Self {
        let app = |b: &str, n: &str| AppRef { bundle_id: b.into(), name: n.into() };
        let dev = |k: KeyCombo| if is_installed_iris() { k } else { KeyCombo { key_code: carbon::KEY_I, ..k } };
        Settings {
            placement: Placement::AboveField,
            show_panel_when_clean: true,
            show_changes: true,
            undo_one: true,
            answer_cache: AnswerCache::Recent,
            hidden_notes: vec![],
            // ⌃⌥G on Mac / Ctrl+Alt+G on Windows for Open Iris; tap left Control twice for Quick Fix.
            open_shortcut: Trigger::Keys(dev(crate::keys::open_default())),
            quick_fix_shortcut: Some(crate::keys::quick_fix_default_trigger()),
            panel_keys: Default::default(),
            custom_tones: None,
            tone_order: None,
            hidden_tones: None,
            default_mode: None,
            app_modes: None,
            style_rules: vec![],
            glossary: vec![],
            // Password managers: never read. On Windows an app is its program's file name.
            #[cfg(not(windows))]
            excluded_apps: vec![
                app("com.1password.1password", "1Password"),
                app("com.apple.keychainaccess", "Keychain Access"),
                app("com.apple.Passwords", "Passwords"),
                app("com.bitwarden.desktop", "Bitwarden"),
            ],
            #[cfg(windows)]
            excluded_apps: vec![
                app("1password.exe", "1Password"),
                app("bitwarden.exe", "Bitwarden"),
                app("keepass.exe", "KeePass"),
                app("keepassxc.exe", "KeePassXC"),
                app("credentialuibroker.exe", "Windows Security"),
            ],
            model: None,
            idle_minutes: 30,
            load_at_launch: true,
            light_mode: None,
            onboarded: false,
            bud_arrivals: None,
            bud_last_day: None,
            migrated_win_ctrl_alt: false,
            hide_menu_bar_icon: false,
            auto_check_updates: true,
            model_folder: None,
        }
    }
}

impl Settings {
    /// Whether "Go easy on this Mac / PC" is active: the user's explicit choice, or
    /// automatically on for machines with 8 GB of memory or less.
    pub fn light_mode_active(&self) -> bool {
        self.light_mode.unwrap_or_else(|| crate::model_compare::mac_memory_gb() <= 8)
    }

    /// Whether a note shows (problems and one-time notes always do).
    pub fn shows(&self, note: &str) -> bool {
        !self.hidden_notes.iter().any(|n| n == note)
    }

    pub fn is_excluded(&self, bundle_id: Option<&str>) -> bool {
        bundle_id.is_some_and(|b| self.excluded_apps.iter().any(|a| a.bundle_id == b))
    }

    /// One-time migration for Windows installs upgrading from the earlier beta default
    /// (`Ctrl+Win+G` / `Ctrl+Win+Shift+G`, or `Ctrl+Win+I` / `Ctrl+Win+Shift+I` for dev builds)
    /// to `Ctrl+Alt+G` / `Ctrl+Alt+Shift+G`. Custom shortcuts stay untouched, and once marked
    /// migrated, an explicit choice of `Ctrl+Win+G` later is preserved.
    #[cfg(any(windows, test))]
    pub fn migrate_windows_shortcuts(&mut self, installed: bool) -> bool {
        if self.migrated_win_ctrl_alt {
            return false;
        }
        self.migrated_win_ctrl_alt = true;
        let key_code = if installed { carbon::KEY_G } else { carbon::KEY_I };
        let old_open = Trigger::Keys(KeyCombo { key_code, modifiers: carbon::CONTROL | carbon::CMD });
        let old_quick = Trigger::Keys(KeyCombo { key_code, modifiers: carbon::CONTROL | carbon::CMD | carbon::SHIFT });
        let new_open = Trigger::Keys(KeyCombo { key_code, modifiers: carbon::CONTROL | carbon::OPTION });
        let new_quick = Trigger::Keys(KeyCombo { key_code, modifiers: carbon::CONTROL | carbon::OPTION | carbon::SHIFT });
        if self.open_shortcut == old_open {
            self.open_shortcut = new_open;
        }
        if self.quick_fix_shortcut == Some(old_quick) {
            self.quick_fix_shortcut = Some(new_quick);
        }
        true
    }

    /// Defaults for a fresh settings file (already on the current Windows shortcut scheme).
    fn fresh_defaults() -> Settings {
        #[cfg(windows)]
        {
            let mut s = Settings::default();
            s.migrated_win_ctrl_alt = true;
            s
        }
        #[cfg(not(windows))]
        {
            Settings::default()
        }
    }

    /// The settings saved on this Mac, or the defaults (a file that can't be read is kept
    /// aside as `.unreadable`, and the defaults used).
    pub fn load() -> Settings {
        let path = file();
        let read = std::fs::read(&path);
        if let Err(e) = &read
            && e.kind() != std::io::ErrorKind::NotFound
        {
            record::say(Line::Settings { why: SettingsWhy::NotRead, error: e.raw_os_error() });
        }
        let Ok(bytes) = read else {
            // The first start of this Iris where the Swift app was: its settings come along.
            if is_installed_iris() && std::env::var("IRIS_HOME").is_err()
                && let Some(s) = from_swift_app()
            {
                eprintln!("settings: brought over from the earlier Iris");
                let _ = s.save();
                return s;
            }
            return Self::fresh_defaults();
        };
        match Settings::parse(&bytes) {
            #[allow(unused_mut)]
            Ok(mut s) => {
                #[cfg(windows)]
                if s.migrate_windows_shortcuts(is_installed_iris()) {
                    let _ = s.save();
                }
                s
            }
            Err(e) => {
                eprintln!("settings: can't read {}: {e}; using the defaults", path.display());
                record::say(Line::Settings { why: SettingsWhy::Damaged, error: None });
                let _ = std::fs::rename(&path, path.with_extension("unreadable"));
                Self::fresh_defaults()
            }
        }
    }

    /// The settings in a file's bytes. A file saved by another editor may start with a byte
    /// order mark (Notepad and PowerShell write one): the settings after it are still yours.
    ///
    /// One value this build can't read (a choice a newer Iris saved, say) costs only that
    /// setting, which goes back to its default: never the glossary, tones and shortcuts beside it.
    pub(crate) fn parse(bytes: &[u8]) -> serde_json::Result<Settings> {
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        let whole = serde_json::from_slice(bytes);
        if whole.is_ok() {
            return whole;
        }
        let Ok(serde_json::Value::Object(file)) = serde_json::from_slice::<serde_json::Value>(bytes) else {
            return whole;
        };
        let mut kept = serde_json::Map::new();
        let mut lost = 0;
        for (key, value) in file {
            let mut trial = kept.clone();
            trial.insert(key.clone(), value.clone());
            if serde_json::from_value::<Settings>(serde_json::Value::Object(trial)).is_ok() {
                kept.insert(key, value);
            } else {
                eprintln!("settings: can't read {key}; using its default");
                lost += 1;
            }
        }
        record::say(Line::Settings { why: SettingsWhy::SomeNotUnderstood(lost), error: None });
        serde_json::from_value(serde_json::Value::Object(kept))
    }

    /// Saves them: written beside the file (PID-scoped `.tmp.<pid>`), then moved over it, so a
    /// crash never leaves half.
    pub fn save(&self) -> std::io::Result<()> {
        let path = file();
        let bytes = serde_json::to_vec_pretty(self)?;
        write_atomic(&path, &bytes)
    }

    /// Coalesced background save for interactive UI changes so toggles never stall the UI thread
    /// on busy disks or Windows Defender scanning `%APPDATA%`. Under test, writes synchronously
    /// so external verifiers see changes immediately.
    pub fn save_async(&self) {
        let path = file();
        let Ok(bytes) = serde_json::to_vec_pretty(self) else { return };
        if crate::textbridge::under_test() {
            if let Err(e) = write_atomic(&path, &bytes) {
                eprintln!("settings: couldn't save: {e}");
            }
            return;
        }
        SAVE_WRITER.enqueue(path, bytes);
    }
}

/// One that fails is in the record, whoever asked for it.
fn write_atomic(path: &PathBuf, bytes: &[u8]) -> std::io::Result<()> {
    write_beside(path, bytes).inspect_err(|e| record::say(Line::Settings { why: SettingsWhy::NotSaved, error: e.raw_os_error() }))
}

fn write_beside(path: &PathBuf, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(tmp, path)
}

struct SaveQueue {
    state: std::sync::Mutex<SaveState>,
    cv: std::sync::Condvar,
}

#[derive(Default)]
struct SaveState {
    pending: Option<(PathBuf, Vec<u8>)>,
    writing: bool,
    started: bool,
}

impl SaveQueue {
    fn new() -> Self {
        Self { state: std::sync::Mutex::new(SaveState::default()), cv: std::sync::Condvar::new() }
    }

    fn enqueue(&self, path: PathBuf, bytes: Vec<u8>) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.pending = Some((path, bytes));
        if !guard.started {
            guard.started = true;
            let _ = std::thread::Builder::new().name("iris-settings-save".into()).spawn(|| {
                SAVE_WRITER.worker_loop();
            });
        }
        self.cv.notify_all();
    }

    fn worker_loop(&self) {
        loop {
            let item = {
                let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                while guard.pending.is_none() {
                    guard.writing = false;
                    self.cv.notify_all();
                    guard = self.cv.wait(guard).unwrap_or_else(|e| e.into_inner());
                }
                guard.writing = true;
                guard.pending.take()
            };
            if let Some((path, bytes)) = item
                && let Err(e) = write_atomic(&path, &bytes)
            {
                eprintln!("settings: couldn't save: {e}");
            }
        }
    }

    fn flush(&self) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.started {
            if let Some((path, bytes)) = guard.pending.take() {
                drop(guard);
                let _ = write_atomic(&path, &bytes);
            }
            return;
        }
        while guard.pending.is_some() || guard.writing {
            guard = self.cv.wait(guard).unwrap_or_else(|e| e.into_inner());
        }
    }
}

static SAVE_WRITER: std::sync::LazyLock<SaveQueue> = std::sync::LazyLock::new(SaveQueue::new);

/// Blocks until any queued background `Settings::save_async` write has finished on disk.
/// Called from `cx.on_app_quit` so rapid toggle+quit never drops a setting.
pub fn flush_saves() {
    SAVE_WRITER.flush();
}

/// The settings the Swift app kept in its preferences (`AppSettings`, domain `local.iris.app`),
/// in this app's shapes: the same names (the glossary was `glossaryList`), its JSON blobs (the
/// shortcuts, custom tones, per-app tones, the apps Iris is off in) read as JSON. None when
/// it left nothing.
pub fn from_swift_app() -> Option<Settings> {
    let stored = swift_preferences("local.iris.app")?;
    swift_shapes(stored)
}

/// Turns the Swift app's stored values into this app's settings (missing ones take defaults).
pub fn swift_shapes(mut stored: serde_json::Map<String, Value>) -> Option<Settings> {
    if stored.is_empty() {
        return None;
    }
    if let Some(g) = stored.remove("glossaryList") {
        stored.insert("glossary".into(), g);
    }
    // The flower's count and day are bookkeeping: one that doesn't read as a count or a time
    // is left behind, never the reason the rest can't come along.
    if stored.get("budArrivals").is_some_and(|v| v.as_u64().is_none_or(|n| n > u32::MAX as u64)) {
        stored.remove("budArrivals");
    }
    if stored.get("budLastDay").is_some_and(|v| !v.is_number()) {
        stored.remove("budLastDay");
    }
    // An explicit "no Quick Fix shortcut" is stored as JSON null; nothing stored in an older
    // Swift install meant Swift's default (⌃⌥⇧G), preserved so upgrading users aren't disturbed.
    let mut s: Settings = serde_json::from_value(Value::Object(stored.clone())).ok()?;
    if !stored.contains_key("quickFixShortcut") {
        s.quick_fix_shortcut = Some(Trigger::Keys(KeyCombo::QUICK_FIX));
    }
    Some(s)
}

#[cfg(target_os = "macos")]
fn swift_preferences(domain: &str) -> Option<serde_json::Map<String, Value>> {
    use core_foundation::base::{CFType, CFTypeRef, TCFType};
    use core_foundation::string::{CFString, CFStringRef};
    unsafe extern "C" {
        fn CFPreferencesCopyAppValue(key: CFStringRef, app: CFStringRef) -> CFTypeRef;
    }
    let app = CFString::new(domain);
    let keys = ["placement", "showPanelWhenClean", "showChanges", "hiddenNotes", "openShortcut", "quickFixShortcut",
                "customTones", "toneOrder", "hiddenTones", "defaultMode", "appModes", "styleRules", "glossaryList",
                "excludedApps", "model", "idleMinutes", "loadAtLaunch", "onboarded", "budArrivals", "budLastDay"];
    let mut out = serde_json::Map::new();
    for key in keys {
        let k = CFString::new(key);
        let v = unsafe { CFPreferencesCopyAppValue(k.as_concrete_TypeRef(), app.as_concrete_TypeRef()) };
        if v.is_null() {
            continue;
        }
        let v = unsafe { CFType::wrap_under_create_rule(v) };
        if let Some(j) = plist_to_json(&v) {
            out.insert(key.into(), j);
        }
    }
    Some(out)
}

#[cfg(not(target_os = "macos"))]
fn swift_preferences(_domain: &str) -> Option<serde_json::Map<String, Value>> {
    None
}

/// A preference value as JSON: strings, booleans, numbers, lists; data is the Swift app's
/// JSON encoding of a value, read as that value.
#[cfg(target_os = "macos")]
fn plist_to_json(v: &core_foundation::base::CFType) -> Option<Value> {
    use core_foundation::array::CFArray;
    use core_foundation::base::{CFType, TCFType};
    use core_foundation::boolean::CFBoolean;
    use core_foundation::data::CFData;
    use core_foundation::number::CFNumber;
    use core_foundation::string::CFString;
    if let Some(s) = v.downcast::<CFString>() {
        return Some(Value::String(s.to_string()));
    }
    if let Some(b) = v.downcast::<CFBoolean>() {
        return Some(Value::Bool(b.into()));
    }
    if let Some(n) = v.downcast::<CFNumber>() {
        return n.to_i64().map(Value::from).or_else(|| n.to_f64().map(Value::from));
    }
    if let Some(d) = v.downcast::<CFData>() {
        return serde_json::from_slice(d.bytes()).ok();
    }
    if let Some(a) = v.downcast::<CFArray>() {
        let items = a.iter().map(|p| unsafe { CFType::wrap_under_get_rule(*p as core_foundation::base::CFTypeRef) });
        return Some(Value::Array(items.filter_map(|x| plist_to_json(&x)).collect()));
    }
    None
}

/// The app's bundle ID (`local.iris.gpui` outside a bundle).
pub fn bundle_id() -> String {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(read_bundle_id).clone()
}

/// Windows: the installed Iris runs from Inno Setup's `InstallLocation` in HKCU (normalised),
/// matching by volume id + folder inside the drive when a removable install drive returns under
/// another letter, falling back to `%LOCALAPPDATA%\Programs\Iris` only when that key is absent;
/// any other copy is a development one, with its own settings and its own shortcut.
#[cfg(windows)]
fn read_bundle_id() -> String {
    let (installed, installed_volume) = match read_inno_install_location() {
        Some(loc) => (Some(loc), read_iris_install_volume()),
        None => (
            std::env::var("LOCALAPPDATA")
                .ok()
                .map(|l| PathBuf::from(l).join("Programs").join("Iris").to_string_lossy().into_owned()),
            None,
        ),
    };
    let here = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf()));
    let here_volume = here
        .as_deref()
        .and_then(|h| crate::place::Disks::volume_of(&crate::place::RealDisks, h))
        .and_then(|v| v.id);
    match (installed, here) {
        (Some(i), Some(h))
            if same_windows_install(&h.to_string_lossy(), here_volume.as_deref(), &i, installed_volume.as_deref()) =>
        {
            "local.iris.app".into()
        }
        _ => "local.iris.gpui".into(),
    }
}

#[cfg(windows)]
fn read_hkcu_string(subkey: windows::core::PCWSTR, value: windows::core::PCWSTR) -> Option<String> {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
    let mut buf = vec![0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey,
            value,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as _),
            Some(&mut size),
        )
    }
    .ok()
    .ok()?;
    let n = (size as usize / 2).saturating_sub(1);
    let raw = String::from_utf16_lossy(&buf[..n]);
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

#[cfg(windows)]
fn read_inno_install_location() -> Option<String> {
    use windows::core::w;
    read_hkcu_string(
        w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{E90833F5-BB4D-40A5-8000-F0B8D74BD218}_is1"),
        w!("InstallLocation"),
    )
}

#[cfg(windows)]
fn read_iris_install_volume() -> Option<String> {
    use windows::core::w;
    read_hkcu_string(w!("Software\\Iris"), w!("InstallVolume"))
}

/// Normalises a Windows directory path for installed-copy comparison: trims quotes/spaces,
/// strips `\\?\`, unifies slashes to `\`, drops trailing `\` (except a drive root like `c:\`),
/// and lowercases.
#[cfg(any(windows, test))]
fn normalize_windows_dir(raw: &str) -> String {
    let mut s = raw.trim().trim_matches('"').trim().to_string();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\").or_else(|| s.strip_prefix(r"\\?\unc\")) {
        s = format!(r"\\{rest}");
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        s = rest.to_string();
    }
    s = s.replace('/', r"\");
    // Collapse duplicate interior backslashes while preserving a leading `\\` if present.
    let prefix = if s.starts_with(r"\\") { r"\\" } else { "" };
    let body = s.strip_prefix(prefix).unwrap_or(&s);
    let mut collapsed = String::with_capacity(s.len());
    collapsed.push_str(prefix);
    let mut prev_sep = false;
    for ch in body.chars() {
        if ch == '\\' {
            if !prev_sep {
                collapsed.push(ch);
            }
            prev_sep = true;
        } else {
            collapsed.push(ch);
            prev_sep = false;
        }
    }
    while collapsed.len() > 3 && collapsed.ends_with('\\') {
        collapsed.pop();
    }
    collapsed.to_lowercase()
}

#[cfg(any(windows, test))]
fn same_windows_dir(a: &str, b: &str) -> bool {
    let na = normalize_windows_dir(a);
    let nb = normalize_windows_dir(b);
    !na.is_empty() && na == nb
}

/// Path inside a Windows drive (`e:\apps\iris` -> `Some("apps\\iris")`), for matching an install
/// on a removable drive that returned under another drive letter.
#[cfg(any(windows, test))]
fn windows_drive_relative(raw: &str) -> Option<String> {
    let n = normalize_windows_dir(raw);
    let b = n.as_bytes();
    if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\' {
        Some(n[3..].to_string())
    } else {
        None
    }
}

#[cfg(any(windows, test))]
fn same_windows_install(
    here: &str,
    here_volume: Option<&str>,
    installed: &str,
    installed_volume: Option<&str>,
) -> bool {
    if same_windows_dir(here, installed) {
        return match (here_volume, installed_volume) {
            (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
            _ => true,
        };
    }
    match (
        here_volume,
        installed_volume,
        windows_drive_relative(here),
        windows_drive_relative(installed),
    ) {
        (Some(a), Some(b), Some(ra), Some(rb)) => a.eq_ignore_ascii_case(b) && ra == rb,
        _ => false,
    }
}

#[cfg(test)]
mod windows_install_path_tests {
    use super::*;

    #[test]
    fn normalizes_inno_install_location_for_matching() {
        assert!(same_windows_dir(r"D:\Iris", r"D:\Iris\"));
        assert!(same_windows_dir(r"\\?\D:\Iris", r"d:/iris/"));
        assert!(same_windows_dir(r"C:\Users\Me\AppData\Local\Programs\Iris", r#""C:\Users\Me\AppData\Local\Programs\Iris\""#));
        assert!(!same_windows_dir(r"C:\Users\Me\AppData\Local\Programs\Iris", r"D:\Iris\"));
        assert_eq!(normalize_windows_dir(r"D:\"), r"d:\");
    }

    #[test]
    fn matches_install_by_volume_id_across_drive_letters_and_rejects_swapped_drives() {
        let vol_e = Some(r"\\?\Volume{11111111-1111-1111-1111-111111111111}\");
        let vol_other = Some(r"\\?\Volume{22222222-2222-2222-2222-222222222222}\");
        // Pre-0.11.0 install with no saved InstallVolume still matches by path.
        assert!(same_windows_install(r"E:\Iris", vol_e, r"E:\Iris\", None));
        // Removable drive returns under another letter: same volume id + same relative path matches.
        assert!(same_windows_install(r"F:\Test Apps\Iris", vol_e, r"E:\Test Apps\Iris\", vol_e));
        // Different folder on the same volume is still a development copy.
        assert!(!same_windows_install(r"F:\Dev\Iris", vol_e, r"E:\Iris\", vol_e));
        // A different drive mounted at the old letter is rejected when volume ids differ.
        assert!(!same_windows_install(r"E:\Iris", vol_other, r"E:\Iris\", vol_e));
        assert!(!same_windows_install(r"F:\Iris", vol_other, r"E:\Iris\", vol_e));
    }
}

#[cfg(target_os = "macos")]
fn read_bundle_id() -> String {
    objc2::rc::autoreleasepool(|_| {
        objc2_foundation::NSBundle::mainBundle()
            .bundleIdentifier()
            .map(|id| id.to_string())
    })
    .unwrap_or_else(|| "local.iris.gpui".into())
}

#[cfg(not(any(target_os = "macos", windows)))]
fn read_bundle_id() -> String {
    "local.iris.gpui".into()
}

/// Where Iris keeps its files on this Mac (`IRIS_HOME` overrides it, for tests).
pub fn home() -> PathBuf {
    if let Ok(h) = std::env::var("IRIS_HOME") {
        return PathBuf::from(h);
    }
    // Windows: %APPDATA%\Iris (roaming with the person's profile), a development copy beside it.
    #[cfg(windows)]
    if let Ok(appdata) = std::env::var("APPDATA") {
        return PathBuf::from(appdata).join(if is_installed_iris() { "Iris" } else { "Iris (development)" });
    }
    let base = std::env::var("HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("."));
    base.join("Library/Application Support").join(bundle_id())
}

pub fn file() -> PathBuf {
    home().join("settings.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    // Found by a Tear property: one value an older Iris doesn't know cost every setting.
    #[test]
    fn one_unknown_value_keeps_the_rest() {
        let mut s = Settings::default();
        s.glossary = vec!["Northwind".into()];
        s.idle_minutes = 7;
        for (key, value) in [
            ("placement", serde_json::json!("besideField")),
            ("answerCache", serde_json::json!("forever")),
            ("quickFixShortcut", serde_json::json!({"kind": "tapTwice", "key": "capsLock"})),
            ("idleMinutes", serde_json::json!(-1)),
        ] {
            let mut json = serde_json::to_value(&s).unwrap();
            json[key] = value;
            let back = Settings::parse(&serde_json::to_vec(&json).unwrap()).expect(key);
            assert_eq!(back.glossary, s.glossary, "{key}");
            let mut want = s.clone();
            match key {
                "placement" => want.placement = Settings::default().placement,
                "answerCache" => want.answer_cache = Settings::default().answer_cache,
                "quickFixShortcut" => want.quick_fix_shortcut = Settings::default().quick_fix_shortcut,
                _ => want.idle_minutes = Settings::default().idle_minutes,
            }
            assert_eq!(back, want, "{key} goes back to its default and nothing else changes");
        }
        assert!(Settings::parse(b"not json").is_err());
        assert!(Settings::parse(b"[1, 2]").is_err());
    }

    #[test]
    fn defaults_round_trip_and_read_swift_shapes() {
        let s = Settings::default();
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), s);
        // The Swift app's KeyCombo and AppRef encodings.
        let k: KeyCombo = serde_json::from_str(r#"{"keyCode":5,"modifiers":6144}"#).unwrap();
        assert_eq!(k, KeyCombo::OPEN);
        // Legacy KeyCombo JSON reads as Trigger::Keys and writes back identically.
        let t: Trigger = serde_json::from_str(r#"{"keyCode":5,"modifiers":6144}"#).unwrap();
        assert_eq!(t, Trigger::Keys(KeyCombo::OPEN));
        assert_eq!(serde_json::to_string(&t).unwrap(), r#"{"keyCode":5,"modifiers":6144}"#);
        // TapTwice and Hold round-trip cleanly.
        let tt = Trigger::TapTwice(SingleKey::RightOption);
        let tt_json = serde_json::to_string(&tt).unwrap();
        assert_eq!(tt_json, r#"{"kind":"tapTwice","key":"rightOption"}"#);
        assert_eq!(serde_json::from_str::<Trigger>(&tt_json).unwrap(), tt);
        let h = Trigger::Hold(SingleKey::LeftControl);
        let h_json = serde_json::to_string(&h).unwrap();
        assert_eq!(h_json, r#"{"kind":"hold","key":"leftControl"}"#);
        assert_eq!(serde_json::from_str::<Trigger>(&h_json).unwrap(), h);
        // A development build (not local.iris.app) starts on ⌃⌥I.
        assert_eq!(Settings::default().open_shortcut.as_keys().unwrap().key_code, carbon::KEY_I);
        let a: AppRef = serde_json::from_str(r#"{"bundleID":"x","name":"X"}"#).unwrap();
        assert_eq!(a.bundle_id, "x");
        // A file written by an older build, missing fields, takes the defaults for them.
        let old: Settings = serde_json::from_str(r#"{"glossary":["Northwind"]}"#).unwrap();
        assert_eq!(old.glossary, vec!["Northwind".to_string()]);
        assert_eq!(old.idle_minutes, 30);
        assert_eq!(old.light_mode, None);
        assert_eq!(old.answer_cache, AnswerCache::Recent);
        // Explicit lightMode choice overrides the hardware default and round-trips cleanly.
        let mut explicit = Settings::default();
        explicit.light_mode = Some(true);
        assert!(explicit.light_mode_active());
        let rt: Settings = serde_json::from_str(&serde_json::to_string(&explicit).unwrap()).unwrap();
        assert_eq!(rt.light_mode, Some(true));
        explicit.light_mode = Some(false);
        assert!(!explicit.light_mode_active());
        // AnswerCache serializes cleanly across all three options.
        for (raw, want) in [(r#""off""#, AnswerCache::Off), (r#""whileOpen""#, AnswerCache::WhileOpen), (r#""recent""#, AnswerCache::Recent)] {
            assert_eq!(serde_json::to_string(&want).unwrap(), raw);
            assert_eq!(serde_json::from_str::<AnswerCache>(raw).unwrap(), want);
        }
    }

    /// Reads this Mac's Swift Iris settings (read-only): `cargo test print_swift_settings -- --ignored --nocapture`.
    #[test]
    fn reads_a_file_that_starts_with_a_byte_order_mark() {
        let s = Settings::parse(b"\xEF\xBB\xBF{\"onboarded\": true, \"glossary\": [\"Northwind\"]}").unwrap();
        assert!(s.onboarded);
        assert_eq!(s.glossary, vec!["Northwind".to_string()]);
        assert!(Settings::parse(b"\xEF\xBB\xBFnot json").is_err());
    }

    #[test]
    #[ignore]
    fn print_swift_settings() {
        let s = from_swift_app();
        println!("{s:#?}");
    }

    #[test]
    fn brings_over_the_swift_apps_settings() {
        let stored: serde_json::Map<String, Value> = serde_json::from_str(r#"{
            "placement": "belowField", "onboarded": true, "model": "best", "hiddenNotes": ["undo"],
            "glossaryList": ["Northwind"], "openShortcut": {"keyCode": 5, "modifiers": 4096},
            "quickFixShortcut": null, "idleMinutes": 60,
            "excludedApps": [{"bundleID": "com.example", "name": "Example"}]
        }"#).unwrap();
        let s = swift_shapes(stored).unwrap();
        assert_eq!(s.placement, Placement::BelowField);
        assert!(s.onboarded);
        assert_eq!(s.glossary, vec!["Northwind".to_string()]);
        assert_eq!(s.open_shortcut, Trigger::Keys(KeyCombo { key_code: 5, modifiers: 4096 }));
        assert_eq!(s.quick_fix_shortcut, None);
        assert_eq!(s.idle_minutes, 60);
        assert_eq!(s.excluded_apps[0].bundle_id, "com.example");
        // Nothing stored about Quick Fix: its default keys.
        // The flower's count comes along; one that isn't a count is left behind, never the rest.
        let s = swift_shapes(serde_json::from_str(r#"{"onboarded": true, "budArrivals": 101, "budLastDay": 1794940200}"#).unwrap()).unwrap();
        assert_eq!((s.bud_arrivals, s.bud_last_day), (Some(101), Some(1794940200.0)));
        let s = swift_shapes(serde_json::from_str(r#"{"onboarded": true, "budArrivals": -3, "budLastDay": "x"}"#).unwrap()).unwrap();
        assert!(s.onboarded && s.bud_arrivals.is_none() && s.bud_last_day.is_none());
        let s = swift_shapes(serde_json::from_str(r#"{"onboarded": true}"#).unwrap()).unwrap();
        assert_eq!(s.quick_fix_shortcut, Some(Trigger::Keys(KeyCombo::QUICK_FIX)));
    }

    #[test]
    fn existing_user_quick_fix_config_is_never_disturbed() {
        // Brand-new install defaults to Tap Left Control twice on Mac and Windows.
        let fresh = Settings::default();
        assert_eq!(fresh.quick_fix_shortcut, Some(Trigger::TapTwice(SingleKey::LeftControl)));

        // Existing user with custom shortcut keeps it untouched.
        let custom_json = br#"{"openShortcut":{"keyCode":34,"modifiers":6144},"quickFixShortcut":{"keyCode":34,"modifiers":6656}}"#;
        let custom = Settings::parse(custom_json).unwrap();
        assert_eq!(custom.quick_fix_shortcut, Some(Trigger::Keys(KeyCombo { key_code: 34, modifiers: 6656 })));

        // Existing user on the earlier 4-key default keeps it untouched.
        let old_default_json = br#"{"openShortcut":{"keyCode":5,"modifiers":6144},"quickFixShortcut":{"keyCode":5,"modifiers":6656}}"#;
        let old_default = Settings::parse(old_default_json).unwrap();
        assert_eq!(old_default.quick_fix_shortcut, Some(Trigger::Keys(KeyCombo::QUICK_FIX)));

        // Existing user who turned Quick Fix off stays off.
        let off_json = br#"{"openShortcut":{"keyCode":5,"modifiers":6144},"quickFixShortcut":null}"#;
        let off = Settings::parse(off_json).unwrap();
        assert_eq!(off.quick_fix_shortcut, None);
    }

    #[test]
    fn migrates_legacy_windows_ctrl_win_g_once_and_keeps_custom() {
        // Legacy 0.5.0–0.6.1 Windows settings.json with untouched Ctrl+Win+G / Ctrl+Win+Shift+G.
        let legacy_json = br#"{"openShortcut":{"keyCode":5,"modifiers":4352},"quickFixShortcut":{"keyCode":5,"modifiers":4864}}"#;
        let mut s = Settings::parse(legacy_json).unwrap();
        assert!(!s.migrated_win_ctrl_alt);
        assert!(s.migrate_windows_shortcuts(true));
        assert!(s.migrated_win_ctrl_alt);
        assert_eq!(s.open_shortcut, Trigger::Keys(KeyCombo::OPEN));
        assert_eq!(s.quick_fix_shortcut, Some(Trigger::Keys(KeyCombo::QUICK_FIX)));
        // Once migrated and saved, an explicit choice of Ctrl+Win+G is preserved on future loads.
        let saved = serde_json::to_vec(&s).unwrap();
        let mut reloaded = Settings::parse(&saved).unwrap();
        let ctrl_win_g = Trigger::Keys(KeyCombo { key_code: carbon::KEY_G, modifiers: carbon::CONTROL | carbon::CMD });
        reloaded.open_shortcut = ctrl_win_g;
        assert!(!reloaded.migrate_windows_shortcuts(true));
        assert_eq!(reloaded.open_shortcut, ctrl_win_g);
        // Custom shortcut and disabled Quick Fix stay untouched.
        let custom_json = br#"{"openShortcut":{"keyCode":40,"modifiers":4608},"quickFixShortcut":null}"#;
        let mut custom = Settings::parse(custom_json).unwrap();
        assert!(custom.migrate_windows_shortcuts(true));
        assert_eq!(custom.open_shortcut, Trigger::Keys(KeyCombo { key_code: 40, modifiers: 4608 }));
        assert_eq!(custom.quick_fix_shortcut, None);
    }

    #[test]
    fn undoing_one_change_is_on_until_its_turned_off() {
        assert!(Settings::default().undo_one);
        let old = Settings::parse(br#"{"showChanges":true}"#).unwrap();
        assert!(old.undo_one, "settings saved before there was a switch");
        let off = Settings { undo_one: false, ..old };
        let json = serde_json::to_vec(&off).unwrap();
        assert!(String::from_utf8_lossy(&json).contains(r#""undoOne":false"#));
        assert_eq!(Settings::parse(&json).unwrap(), off);
    }

    #[test]
    fn hide_menu_bar_icon_defaults_false_and_round_trips() {
        let fresh = Settings::default();
        assert!(!fresh.hide_menu_bar_icon);
        let old = Settings::parse(br#"{"showChanges":true}"#).unwrap();
        assert!(!old.hide_menu_bar_icon);

        let mut hidden = fresh.clone();
        hidden.hide_menu_bar_icon = true;
        let bytes = serde_json::to_vec(&hidden).unwrap();
        let back = Settings::parse(&bytes).unwrap();
        assert!(back.hide_menu_bar_icon);
    }

    #[test]
    fn auto_check_updates_defaults_true_and_round_trips() {
        let fresh = Settings::default();
        assert!(fresh.auto_check_updates);
        // Existing settings.json written before this feature must default to true.
        let old = Settings::parse(br#"{"showChanges":true}"#).unwrap();
        assert!(old.auto_check_updates);

        let mut off = fresh.clone();
        off.auto_check_updates = false;
        let bytes = serde_json::to_vec(&off).unwrap();
        let back = Settings::parse(&bytes).unwrap();
        assert!(!back.auto_check_updates);
    }
}
