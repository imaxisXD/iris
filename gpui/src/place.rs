//! Where the model is kept: the folder the person chose (another drive, say), found again each
//! time by its drive's own id, never by its letter or name.
//!
//! The rules here are window-free and take the disks as a seam (`Disks`), so tests give them a
//! made-up computer:
//! - `target_for`: what a picked folder means (Iris's own `Iris Models` inside it, the usual
//!   place, the one already in use, or a plain refusal);
//! - `find`: where the chosen folder is now (there, there under another letter or name, or its
//!   drive away). A folder on a drive that's known by its id is only ever made on that drive, so
//!   a stale `/Volumes/Name` or another stick on `D:` is never written into;
//! - `check`: whether a drive can take the model (room, a file that big, allowed to write).
//!
//! `live_place.rs` runs these in the live app and `model_move.rs` moves the files.

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The folder Iris makes inside the one the person picks. A pick already named this is used as
/// it is (a folder Iris made before).
pub const FOLDER_NAME: &str = "Iris Models";

/// FAT32's largest file: 4 GiB less a byte.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))] // the Mac asks the system for a drive's limit
pub const FAT32_LARGEST: u64 = 4 * 1024 * 1024 * 1024 - 1;

/// Room left over after the model, so a drive is never filled to the last byte.
pub const SPARE: u64 = 500_000_000;

/// The chosen folder as the settings keep it (`modelFolder`; absent: the usual place).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelFolder {
    /// Where it was last seen. A drive that comes back under another letter or name changes it.
    pub path: String,
    /// The drive's own id (a volume UUID on a Mac, a volume GUID on Windows); none for a drive
    /// that has none, which is then found by `path` alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<String>,
    /// The folder inside that drive, `/` between its parts.
    #[serde(default)]
    pub inside: String,
    /// What people call the drive: "Samsung T7", "drive D:".
    #[serde(default)]
    pub drive: String,
}

/// One drive as the computer has it now.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Volume {
    pub id: Option<String>,
    /// Where it's mounted: `/Volumes/Samsung T7`, `D:\`.
    pub root: PathBuf,
    /// What people call it.
    pub name: String,
    pub free: Option<u64>,
    /// The biggest file its format can hold, when it has a limit (FAT32).
    pub largest_file: Option<u64>,
    pub read_only: bool,
    /// A drive on another computer (a share).
    pub network: bool,
    pub hard_links: bool,
    /// The drive the system itself is on: "this Mac", "this PC".
    pub startup: bool,
}

/// The computer's drives and folders, as the rules need them.
pub trait Disks {
    fn volumes(&self) -> Vec<Volume>;
    /// The drive `path` is on (of its nearest folder that exists).
    fn volume_of(&self, path: &Path) -> Option<Volume>;
    /// A file's or folder's identity on its drive, the same however the path is written.
    fn file_id(&self, path: &Path) -> Option<(u64, u64)>;
    fn is_dir(&self, path: &Path) -> bool;
    fn make_dir(&self, path: &Path) -> std::io::Result<()>;
    /// A folder a sync service keeps online (iCloud Drive, OneDrive, Dropbox).
    fn synced_online(&self, path: &Path) -> bool;
    /// Whether a file can be made and removed in `folder`.
    fn can_write(&self, folder: &Path) -> bool;
}

/// What a picked folder means.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    /// The usual place (it, or a folder inside it, was picked).
    Usual,
    /// The folder already in use.
    Same,
    Folder(Target),
}

/// A folder Iris can use, on its drive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub folder: PathBuf,
    pub volume: Volume,
}

impl Target {
    pub fn setting(&self) -> ModelFolder {
        ModelFolder {
            path: self.folder.to_string_lossy().into_owned(),
            volume: self.volume.id.clone(),
            inside: inside(&self.folder, &self.volume.root),
            drive: self.volume.name.clone(),
        }
    }
}

/// Why a picked folder can't be used, or a drive can't take the model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A sync service keeps this folder online.
    SyncedOnline,
    /// A share with no drive letter.
    Network,
    /// It isn't a folder Iris can see.
    NotThere,
    NotAllowed { drive: String },
    CantHold { drive: String },
    NoRoom { drive: String, needed: u64, free: u64 },
}

impl Refusal {
    /// For the record: never the drive's name.
    pub fn line(&self) -> crate::record::Line {
        use crate::record::MoveEnd;
        crate::record::Line::ModelPlace(match self {
            Refusal::SyncedOnline => MoveEnd::SyncedOnline,
            Refusal::Network => MoveEnd::NoLetter,
            Refusal::NotThere => MoveEnd::NotThere,
            Refusal::NotAllowed { .. } => MoveEnd::NotAllowed,
            Refusal::CantHold { .. } => MoveEnd::CantHold,
            Refusal::NoRoom { .. } => MoveEnd::DriveFull,
        })
    }

    /// The whole story in one plain sentence (Settings, and setup after its red-pen lead).
    pub fn sentence(&self) -> String {
        match self {
            Refusal::SyncedOnline => "That folder syncs online, and the model has to stay on the drive. Choose another folder.".into(),
            Refusal::Network => "That's a shared folder with no drive letter. Choose a folder on a drive.".into(),
            Refusal::NotThere => "Iris can't open that folder. Choose another one.".into(),
            Refusal::NotAllowed { drive } => format!("Iris isn't allowed to save to {}", with_period(&display_name(drive))),
            Refusal::CantHold { drive } => format!("{} can't hold a file as big as this model.", capitalised(&display_name(drive))),
            Refusal::NoRoom { drive, needed, free } => {
                format!("The model needs {} free, and {} has {}.", gb(*needed), display_name(drive), gb(*free))
            }
        }
    }

    /// Iris's own short word for it (the red-pen lead in setup, the message by your text).
    pub fn lead(&self) -> &'static str {
        match self {
            Refusal::SyncedOnline | Refusal::Network | Refusal::NotThere => "i can't keep my model there",
            Refusal::NotAllowed { .. } => "not allowed on that drive",
            Refusal::CantHold { .. } => "that drive can't hold my model",
            Refusal::NoRoom { .. } => "no room for my model",
        }
    }
}

/// Iris's own word for a chosen drive that isn't connected.
pub const AWAY_LEAD: &str = "my model's drive is away";

/// The one sentence for a chosen drive that isn't connected, everywhere it's said.
pub fn away_sentence(drive: &str) -> String {
    format!("Iris keeps its model on {}, which isn't connected. Connect it and Iris carries on.", display_name(drive))
}

fn capitalised(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// Bytes as people read them: "4.8 GB", "444 MB".
pub fn gb(bytes: u64) -> String {
    if bytes < 1_000_000_000 {
        format!("{:.0} MB", bytes as f64 / 1e6)
    } else {
        format!("{:.1} GB", bytes as f64 / 1e9)
    }
}

/// `folder` inside its drive, `/` between the parts ("" for the drive itself).
pub fn inside(folder: &Path, root: &Path) -> String {
    let rest = folder.strip_prefix(root).unwrap_or(folder);
    rest.components()
        .filter_map(|c| match c {
            Component::Normal(p) => Some(p.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn join_inside(root: &Path, inside: &str) -> PathBuf {
    let mut p = root.to_path_buf();
    for part in inside.split('/').filter(|s| !s.is_empty() && *s != "." && *s != "..") {
        p.push(part);
    }
    p
}

/// Recovery may only touch a drive which is actually mounted. It mustn't create a folder
/// at the last known mount point, which might now belong to a different drive.
pub fn mounted_folder(setting: &ModelFolder, disks: &dyn Disks) -> Option<PathBuf> {
    let Some(id) = &setting.volume else { return Some(PathBuf::from(&setting.path)) };
    let volume = disks.volumes().into_iter().find(|v| v.id.as_ref() == Some(id))?;
    let folder = join_inside(&volume.root, &setting.inside);
    (disks.volume_of(&folder)?.id.as_ref() == Some(id)).then_some(folder)
}

fn same_name(a: &std::ffi::OsStr, b: &str) -> bool {
    a.to_string_lossy().eq_ignore_ascii_case(b)
}

/// The same folder, however it's written: by its identity on the drive when both are there,
/// else by the paths themselves (letter case aside on Windows).
pub fn same_folder(a: &Path, b: &Path, disks: &dyn Disks) -> bool {
    match (disks.file_id(a), disks.file_id(b)) {
        (Some(x), Some(y)) => x == y && disks.volume_of(a).map(|v| v.id) == disks.volume_of(b).map(|v| v.id),
        (None, None) => same_path(a, b),
        _ => false,
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        let s: Vec<String> = p
            .components()
            .filter(|c| !matches!(c, Component::CurDir))
            .map(|c| c.as_os_str().to_string_lossy().trim_end_matches(['/', '\\']).to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if cfg!(windows) { s.iter().map(|x| x.to_lowercase()).collect::<Vec<_>>() } else { s }
    };
    norm(a) == norm(b)
}

/// `inner` is `outer` or a folder inside it.
fn within(inner: &Path, outer: &Path, disks: &dyn Disks) -> bool {
    let mut at = Some(inner);
    while let Some(p) = at {
        if same_folder(p, outer, disks) {
            return true;
        }
        at = p.parent();
    }
    false
}

/// What picking `pick` means, with the usual folder at `usual` and (when a folder is chosen
/// already) the one in use at `current`.
///
/// Iris keeps its files in `<pick>/Iris Models`. A pick that is such a folder, or is inside one,
/// means that folder; the usual place or anything inside it means the usual place. Nothing is
/// made here.
pub fn target_for(pick: &Path, usual: &Path, current: Option<&Path>, disks: &dyn Disks) -> Result<Pick, Refusal> {
    if !disks.is_dir(pick) {
        return Err(Refusal::NotThere);
    }
    if within(pick, usual, disks) {
        return Ok(Pick::Usual);
    }
    // A pick inside a folder Iris made (its `models--…` folders, say) means that folder.
    let mut folder = None;
    let mut at = Some(pick);
    while let Some(p) = at {
        if p.file_name().is_some_and(|n| same_name(n, FOLDER_NAME)) {
            folder = Some(p.to_path_buf());
            break;
        }
        at = p.parent();
    }
    let folder = folder.unwrap_or_else(|| pick.join(FOLDER_NAME));
    if same_folder(&folder, usual, disks) {
        return Ok(Pick::Usual);
    }
    if let Some(current) = current
        && same_folder(&folder, current, disks)
    {
        return Ok(Pick::Same);
    }
    if is_unc(pick) {
        return Err(Refusal::Network);
    }
    if disks.synced_online(pick) {
        return Err(Refusal::SyncedOnline);
    }
    let volume = disks.volume_of(pick).ok_or(Refusal::NotThere)?;
    Ok(Pick::Folder(Target { folder, volume }))
}

/// `\\server\share\…`: a share with no drive letter.
pub fn is_unc(path: &Path) -> bool {
    let s = path.to_string_lossy();
    (s.starts_with("\\\\") || s.starts_with("//")) && !s.starts_with("\\\\?\\") && !s.starts_with("\\\\.\\")
}

/// Whether `target`'s drive can take `bytes` more, the biggest single file being `largest`.
/// `bytes` of 0 (a move within one drive) asks for no room.
pub fn check(target: &Target, bytes: u64, largest: u64, disks: &dyn Disks) -> Result<(), Refusal> {
    let drive = target.volume.name.clone();
    if target.volume.read_only {
        return Err(Refusal::NotAllowed { drive });
    }
    if target.volume.largest_file.is_some_and(|limit| largest > limit) {
        return Err(Refusal::CantHold { drive });
    }
    if bytes > 0
        && let Some(free) = target.volume.free
        && free < bytes + SPARE
    {
        return Err(Refusal::NoRoom { drive, needed: bytes + SPARE, free });
    }
    if disks.make_dir(&target.folder).is_err() || !disks.can_write(&target.folder) {
        return Err(Refusal::NotAllowed { drive });
    }
    Ok(())
}

/// Where the chosen folder is now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// Nothing chosen: the usual place.
    Usual,
    There {
        folder: PathBuf,
        volume: Volume,
        /// The setting to save when the drive came back under another letter or name.
        moved: Option<ModelFolder>,
    },
    Away { drive: String },
}

/// Finds the chosen folder. A drive known by its id is looked for by that id alone; its folder,
/// if someone deleted it, is made again there. A drive with no id is found by its path, and
/// nothing is ever made for it.
pub fn find(setting: Option<&ModelFolder>, disks: &dyn Disks) -> Found {
    let Some(setting) = setting else { return Found::Usual };
    let away = || Found::Away { drive: if setting.drive.is_empty() { "that drive".into() } else { setting.drive.clone() } };
    let Some(id) = &setting.volume else {
        let folder = PathBuf::from(&setting.path);
        if !disks.is_dir(&folder) {
            return away();
        }
        let Some(volume) = disks.volume_of(&folder) else { return away() };
        return Found::There { folder, volume, moved: None };
    };
    let Some(volume) = disks.volumes().into_iter().find(|v| v.id.as_ref() == Some(id)) else { return away() };
    let folder = join_inside(&volume.root, &setting.inside);
    if !disks.is_dir(&folder) && disks.make_dir(&folder).is_err() && !disks.is_dir(&folder) {
        // The drive is there but won't take the folder (locked, read-only): the helper says so
        // when it's asked to use it. Still "there", so it's never taken for an unplugged drive.
        eprintln!("place: couldn't make {} again", folder.display());
    }
    let now = ModelFolder {
        path: folder.to_string_lossy().into_owned(),
        volume: Some(id.clone()),
        inside: setting.inside.clone(),
        drive: volume.name.clone(),
    };
    let moved = (now != *setting).then_some(now);
    Found::There { folder, volume, moved }
}

/// What `configure` hands the helper for `found`: nothing for the usual place, else the folder,
/// its drive's name and the biggest file it can hold. A drive that's away is still handed over
/// (at the path it had), so the helper says "away" and never falls back to the usual place.
pub fn wire(setting: Option<&ModelFolder>, found: &Found) -> serde_json::Value {
    match (setting, found) {
        (_, Found::There { folder, volume, .. }) => serde_json::json!({
            "path": folder.to_string_lossy(),
            "drive": drive_words(volume),
            "largestFile": volume.largest_file,
        }),
        (Some(s), Found::Away { drive }) => serde_json::json!({"path": s.path, "drive": drive, "largestFile": null}),
        _ => serde_json::Value::Null,
    }
}

/// Ends `name` with a period unless it already ends with an ellipsis (`…`), avoiding `….`.
pub fn with_period(name: &str) -> String {
    if name.ends_with('…') || name.ends_with('.') { name.to_string() } else { format!("{name}.") }
}

/// End-truncates `s` to at most `max_cols` display columns (with `…` when cut), never splitting
/// combining marks, ZWJ emoji sequences, or Regional Indicator flag pairs (`🇮🇳`).
fn truncate_end_cols(s: &str, max_cols: usize) -> String {
    if crate::parts::str_display_cols(s) <= max_cols {
        return s.to_string();
    }
    let budget = max_cols.saturating_sub(1);
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut used = 0usize;
    let mut i = 0;
    while i < chars.len() {
        // Consume one visual cluster (base + optional flag pair / ZWJ emoji / zero-width marks).
        let start = i;
        let c = chars[i];
        let mut cluster_w = if (0x1F1E6..=0x1F1FF).contains(&(c as u32)) {
            if i + 1 < chars.len() && (0x1F1E6..=0x1F1FF).contains(&(chars[i + 1] as u32)) {
                i += 2;
            } else {
                i += 1;
            }
            2
        } else {
            i += 1;
            crate::parts::char_display_cols(c)
        };
        while i < chars.len() {
            let next = chars[i];
            if next == '\u{200D}' {
                i += 1;
                if i < chars.len() {
                    if !crate::parts::is_wide_emoji(chars[i]) {
                        cluster_w += crate::parts::char_display_cols(chars[i]);
                    }
                    i += 1;
                }
            } else if crate::parts::char_display_cols(next) == 0 {
                i += 1;
            } else {
                break;
            }
        }
        if used + cluster_w > budget && used > 0 {
            break;
        }
        for &ch in &chars[start..i] {
            out.push(ch);
        }
        used += cluster_w;
    }
    while out.ends_with(char::is_whitespace) {
        out.pop();
    }
    out.push('…');
    out
}

/// Caps a drive name or folder path cleanly for UI display (never mutating the real path on disk):
/// - Paths (`~/…`, `~\…`, `/…`, `C:\…`) longer than 34 display columns are middle-truncated, keeping
///   the root/tilde prefix and the picked folder (dropping Iris's own constant `Iris Models` leaf
///   when shortened so two different refused folders remain distinguishable).
/// - Drive names longer than 34 display columns are end-truncated with `…` on cluster boundaries.
pub fn display_name(raw: &str) -> String {
    let s = raw.trim();
    let cols = crate::parts::str_display_cols(s);
    let is_path = s.starts_with("~/")
        || s.starts_with("~\\")
        || s.starts_with('/')
        || (s.len() >= 3 && s.as_bytes()[1] == b':' && matches!(s.as_bytes()[2], b'\\' | b'/'));
    if is_path {
        const MAX_PATH_COLS: usize = 34;
        if cols <= MAX_PATH_COLS {
            return s.to_string();
        }
        let sep = if s.starts_with("~\\") || (s.contains('\\') && !s.contains('/')) { '\\' } else { '/' };
        let prefix = if s.starts_with("~/") {
            "~/"
        } else if s.starts_with("~\\") {
            "~\\"
        } else if s.starts_with('/') {
            "/"
        } else {
            &s[..3]
        };
        let head = format!("{prefix}…{sep}");
        let budget = MAX_PATH_COLS.saturating_sub(crate::parts::str_display_cols(&head));
        let mut parts: Vec<&str> = s[prefix.len()..].split(sep).filter(|p| !p.is_empty()).collect();
        // When shortening, drop Iris's constant `Iris Models` leaf so the person's picked folder stays visible.
        if parts.len() >= 2 && parts.last().is_some_and(|p| *p == FOLDER_NAME) {
            parts.pop();
        }
        let mut kept: Vec<&str> = Vec::new();
        let mut used = 0usize;
        for &part in parts.iter().rev() {
            let pw = crate::parts::str_display_cols(part);
            let add = if kept.is_empty() { pw } else { pw + 1 };
            if used + add > budget {
                break;
            }
            kept.push(part);
            used += add;
        }
        if !kept.is_empty() {
            kept.reverse();
            return format!("{head}{}", kept.join(&sep.to_string()));
        }
        // Single huge picked folder name: end-truncate that component cleanly on cluster boundaries.
        let picked = parts.last().copied().unwrap_or(&s[prefix.len()..]);
        return format!("{head}{}", truncate_end_cols(picked, budget.max(6)));
    }

    const MAX_DRIVE_COLS: usize = 34;
    truncate_end_cols(s, MAX_DRIVE_COLS)
}

/// A drive as a sentence names it: "this Mac" for the one the system is on, else its name.
pub fn drive_words(volume: &Volume) -> String {
    if volume.startup { crate::words::w("this Mac").to_string() } else { display_name(&volume.name) }
}

/// The folder as Settings shows it: "Samsung T7" for another drive, the folder itself on the
/// system's own drive (`~/Models/Iris Models`), so it never reads like the usual place.
pub fn label(folder: &Path, volume: &Volume) -> String {
    if !volume.startup {
        return display_name(&volume.name);
    }
    let s = folder.to_string_lossy().into_owned();
    let shown = match std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) {
        Ok(home) if !home.is_empty() && s.starts_with(&home) => {
            let rest = &s[home.len()..];
            if rest.is_empty() || rest.starts_with('/') || rest.starts_with('\\') {
                format!("~{rest}")
            } else {
                s
            }
        }
        _ => s,
    };
    display_name(&shown)
}

/// Known folders a sync service keeps online, by path alone (`home`: the person's folder).
pub fn synced_by_path(path: &Path, home: &Path, extra: &[PathBuf]) -> bool {
    let under = |root: PathBuf| path.starts_with(&root);
    let known = [
        "Library/Mobile Documents",
        "Library/CloudStorage",
        "Dropbox",
        "OneDrive",
        "iCloudDrive",
        "Google Drive",
        "My Drive",
    ];
    known.iter().any(|k| under(home.join(k))) || extra.iter().any(|e| !e.as_os_str().is_empty() && path.starts_with(e))
}

// MARK: - This computer's disks

/// The real disks.
pub struct RealDisks;

impl RealDisks {
    fn existing(path: &Path) -> Option<&Path> {
        let mut at = Some(path);
        while let Some(p) = at {
            if p.exists() {
                return Some(p);
            }
            at = p.parent();
        }
        None
    }

    fn home() -> PathBuf {
        std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from).unwrap_or_default()
    }
}

impl Disks for RealDisks {
    fn volumes(&self) -> Vec<Volume> {
        os::volumes()
    }

    fn volume_of(&self, path: &Path) -> Option<Volume> {
        os::volume_of(Self::existing(path)?)
    }

    fn file_id(&self, path: &Path) -> Option<(u64, u64)> {
        os::file_id(path)
    }

    fn is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }

    fn make_dir(&self, path: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(path)
    }

    fn synced_online(&self, path: &Path) -> bool {
        let extra: Vec<PathBuf> = ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"]
            .iter()
            .filter_map(|k| std::env::var(k).ok())
            .map(PathBuf::from)
            .collect();
        synced_by_path(path, &Self::home(), &extra) || os::synced_online(path)
    }

    fn can_write(&self, folder: &Path) -> bool {
        let probe = folder.join(format!(".iris-write-test-{}", std::process::id()));
        use std::io::Write;
        let Ok(mut file) = std::fs::File::create_new(&probe) else { return false };
        let ok = file.write_all(b"iris").is_ok();
        drop(file);
        std::fs::remove_file(&probe).is_ok() && ok
    }
}

#[cfg(target_os = "macos")]
mod os {
    use super::Volume;
    use std::os::unix::fs::MetadataExt;
    use std::path::{Path, PathBuf};

    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{msg_send, sel};
    use objc2_foundation::{NSNumber, NSString, NSURL};

    /// One of a file URL's resource values (`getResourceValue:forKey:error:`), by its key's name.
    fn value(url: &NSURL, key: &str) -> Option<Retained<AnyObject>> {
        let key = NSString::from_str(key);
        let mut out: *mut AnyObject = std::ptr::null_mut();
        let ok: bool = unsafe { msg_send![url, getResourceValue: &mut out, forKey: &*key, error: std::ptr::null_mut::<*mut AnyObject>()] };
        if !ok || out.is_null() {
            return None;
        }
        unsafe { Retained::retain(out) }
    }

    fn text(url: &NSURL, key: &str) -> Option<String> {
        let v = value(url, key)?;
        let responds: bool = unsafe { msg_send![&*v, respondsToSelector: sel!(UTF8String)] };
        if !responds {
            return None;
        }
        let s: &NSString = unsafe { &*(Retained::as_ptr(&v) as *const NSString) };
        Some(s.to_string())
    }

    fn number(url: &NSURL, key: &str) -> Option<i64> {
        let v = value(url, key)?;
        let responds: bool = unsafe { msg_send![&*v, respondsToSelector: sel!(longLongValue)] };
        if !responds {
            return None;
        }
        let n: &NSNumber = unsafe { &*(Retained::as_ptr(&v) as *const NSNumber) };
        Some(n.as_i64())
    }

    fn flag(url: &NSURL, key: &str) -> bool {
        number(url, key).is_some_and(|n| n != 0)
    }

    fn url(path: &Path) -> Option<Retained<NSURL>> {
        let s = NSString::from_str(&path.to_string_lossy());
        Some(NSURL::fileURLWithPath(&s))
    }

    pub fn volume_of(path: &Path) -> Option<Volume> {
        objc2::rc::autoreleasepool(|_| {
            let u = url(path)?;
            let root_url = value(&u, "NSURLVolumeURLKey")?;
            let root: Option<Retained<NSString>> = unsafe { msg_send![&*root_url, path] };
            let root = PathBuf::from(root?.to_string());
            let free = [number(&u, "NSURLVolumeAvailableCapacityKey"), number(&u, "NSURLVolumeAvailableCapacityForImportantUsageKey")]
                .into_iter()
                .flatten()
                .max()
                .map(|n| n.max(0) as u64);
            let startup = flag(&u, "NSURLVolumeIsRootFileSystemKey") || root == Path::new("/") || root == Path::new("/System/Volumes/Data");
            Some(Volume {
                id: text(&u, "NSURLVolumeUUIDStringKey"),
                name: text(&u, "NSURLVolumeNameKey").unwrap_or_else(|| root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
                root,
                free,
                largest_file: number(&u, "NSURLVolumeMaximumFileSizeKey").filter(|n| *n > 0 && (*n as u64) < (1u64 << 40)).map(|n| n as u64),
                read_only: flag(&u, "NSURLVolumeIsReadOnlyKey"),
                network: number(&u, "NSURLVolumeIsLocalKey") == Some(0),
                hard_links: flag(&u, "NSURLVolumeSupportsHardLinksKey"),
                startup,
            })
        })
    }

    /// The system's drive and everything under `/Volumes`.
    pub fn volumes() -> Vec<Volume> {
        let mut out: Vec<Volume> = Vec::new();
        let mut roots = vec![PathBuf::from("/")];
        if let Ok(dir) = std::fs::read_dir("/Volumes") {
            roots.extend(dir.flatten().map(|e| e.path()));
        }
        for r in roots {
            if let Some(v) = volume_of(&r)
                && !out.iter().any(|o| o.root == v.root)
            {
                out.push(v);
            }
        }
        out
    }

    pub fn file_id(path: &Path) -> Option<(u64, u64)> {
        let m = std::fs::metadata(path).ok()?;
        Some((m.dev(), m.ino()))
    }

    pub fn synced_online(path: &Path) -> bool {
        objc2::rc::autoreleasepool(|_| url(path).is_some_and(|u| flag(&u, "NSURLIsUbiquitousItemKey")))
    }
}

#[cfg(windows)]
mod os {
    use super::{FAT32_LARGEST, Volume};
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    use windows::Win32::Foundation::{CloseHandle, HANDLE, MAX_PATH};
    use windows::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        GetDiskFreeSpaceExW, GetDriveTypeW, GetFileInformationByHandle, GetLogicalDrives, GetVolumeInformationW,
        GetVolumeNameForVolumeMountPointW, GetVolumePathNameW, OPEN_EXISTING,
    };
    use windows::core::PCWSTR;

    const DRIVE_REMOTE: u32 = 4;
    const FILE_READ_ONLY_VOLUME: u32 = 0x0008_0000;
    const FILE_SUPPORTS_HARD_LINKS: u32 = 0x0040_0000;

    fn wide(p: &Path) -> Vec<u16> {
        p.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
    }

    fn text(buf: &[u16]) -> String {
        let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end])
    }

    fn of_root(root: &Path) -> Option<Volume> {
        let w = wide(root);
        let root_w = PCWSTR(w.as_ptr());
        let mut guid = [0u16; 64];
        let id = unsafe { GetVolumeNameForVolumeMountPointW(root_w, &mut guid) }.ok().map(|_| text(&guid));
        let mut label = [0u16; MAX_PATH as usize + 1];
        let mut fs = [0u16; MAX_PATH as usize + 1];
        let mut flags = 0u32;
        let known = unsafe { GetVolumeInformationW(root_w, Some(&mut label), None, None, Some(&mut flags), Some(&mut fs)) }.is_ok();
        if !known && id.is_none() {
            return None;
        }
        let mut free = 0u64;
        let has_free = unsafe { GetDiskFreeSpaceExW(root_w, Some(&mut free), None, None) }.is_ok();
        let fs = text(&fs).to_uppercase();
        let letter = root.to_string_lossy().trim_end_matches('\\').to_string();
        let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        Some(Volume {
            id,
            root: root.to_path_buf(),
            name: format!("drive {letter}"),
            free: has_free.then_some(free),
            largest_file: (fs == "FAT32" || fs == "FAT").then_some(FAT32_LARGEST),
            read_only: flags & FILE_READ_ONLY_VOLUME != 0,
            network: unsafe { GetDriveTypeW(root_w) } == DRIVE_REMOTE,
            hard_links: flags & FILE_SUPPORTS_HARD_LINKS != 0,
            startup: letter.eq_ignore_ascii_case(&system),
        })
    }

    pub fn volume_of(path: &Path) -> Option<Volume> {
        let w = wide(path);
        let mut root = [0u16; MAX_PATH as usize + 1];
        unsafe { GetVolumePathNameW(PCWSTR(w.as_ptr()), &mut root) }.ok()?;
        of_root(&PathBuf::from(text(&root)))
    }

    /// Every drive with a letter. The table of letters only: no drive is woken to answer.
    pub fn volumes() -> Vec<Volume> {
        let mask = unsafe { GetLogicalDrives() };
        (0..26u32)
            .filter(|i| mask & (1 << i) != 0)
            .filter_map(|i| of_root(&PathBuf::from(format!("{}:\\", (b'A' + i as u8) as char))))
            .collect()
    }

    pub fn file_id(path: &Path) -> Option<(u64, u64)> {
        let w = wide(path);
        let h: HANDLE = unsafe {
            CreateFileW(PCWSTR(w.as_ptr()), 0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, None)
        }
        .ok()?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        let ok = unsafe { GetFileInformationByHandle(h, &mut info) }.is_ok();
        let _ = unsafe { CloseHandle(h) };
        ok.then(|| (info.dwVolumeSerialNumber as u64, ((info.nFileIndexHigh as u64) << 32) | info.nFileIndexLow as u64))
    }

    pub fn synced_online(_path: &Path) -> bool {
        false
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod os {
    use super::Volume;
    use std::path::Path;

    pub fn volume_of(_path: &Path) -> Option<Volume> {
        Some(Volume { root: "/".into(), name: "this computer".into(), startup: true, hard_links: true, ..Default::default() })
    }
    pub fn volumes() -> Vec<Volume> {
        volume_of(Path::new("/")).into_iter().collect()
    }
    pub fn file_id(path: &Path) -> Option<(u64, u64)> {
        use std::os::unix::fs::MetadataExt;
        let m = std::fs::metadata(path).ok()?;
        Some((m.dev(), m.ino()))
    }
    pub fn synced_online(_path: &Path) -> bool {
        false
    }
}

/// The table of drive letters, for noticing a drive coming or going without waking any drive.
#[cfg(windows)]
pub fn drive_letters() -> u32 {
    unsafe { windows::Win32::Storage::FileSystem::GetLogicalDrives() }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::{BTreeMap, BTreeSet};

    /// A made-up computer: drives, and the folders on them.
    #[derive(Default)]
    pub(crate) struct FakeDisks {
        pub volumes: RefCell<Vec<Volume>>,
        pub dirs: RefCell<BTreeSet<PathBuf>>,
        pub synced: Vec<PathBuf>,
        pub locked: Vec<PathBuf>,
        /// Two paths that are one folder (a link, another spelling).
        pub aliases: BTreeMap<PathBuf, PathBuf>,
    }

    impl FakeDisks {
        pub fn mac() -> FakeDisks {
            let d = FakeDisks::default();
            d.volumes.borrow_mut().push(Volume { id: Some("SYS".into()), root: "/".into(), name: "Macintosh HD".into(), free: Some(100_000_000_000), hard_links: true, startup: true, ..Default::default() });
            d.add_dir("/Users/a/.cache/huggingface/hub");
            d
        }
        pub fn plug(&self, id: &str, root: &str, name: &str) {
            self.volumes.borrow_mut().push(Volume { id: Some(id.into()), root: root.into(), name: name.into(), free: Some(200_000_000_000), ..Default::default() });
            self.add_dir(root);
        }
        pub fn unplug(&self, root: &str) {
            self.volumes.borrow_mut().retain(|v| v.root != Path::new(root));
            self.dirs.borrow_mut().retain(|d| !d.starts_with(root));
        }
        pub fn add_dir(&self, p: &str) {
            let mut at = Some(Path::new(p));
            while let Some(d) = at {
                self.dirs.borrow_mut().insert(d.to_path_buf());
                at = d.parent();
            }
        }
        fn real(&self, p: &Path) -> PathBuf {
            self.aliases.get(p).cloned().unwrap_or_else(|| p.to_path_buf())
        }
    }

    impl Disks for FakeDisks {
        fn volumes(&self) -> Vec<Volume> {
            self.volumes.borrow().clone()
        }
        fn volume_of(&self, path: &Path) -> Option<Volume> {
            let path = self.real(path);
            self.volumes.borrow().iter().filter(|v| path.starts_with(&v.root)).max_by_key(|v| v.root.as_os_str().len()).cloned()
        }
        fn file_id(&self, path: &Path) -> Option<(u64, u64)> {
            let path = self.real(path);
            self.dirs.borrow().iter().position(|d| *d == path).map(|i| (0, i as u64))
        }
        fn is_dir(&self, path: &Path) -> bool {
            self.dirs.borrow().contains(&self.real(path))
        }
        fn make_dir(&self, path: &Path) -> std::io::Result<()> {
            if self.volume_of(path).is_none() || self.locked.iter().any(|l| path.starts_with(l)) {
                return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
            }
            self.add_dir(&path.to_string_lossy());
            Ok(())
        }
        fn synced_online(&self, path: &Path) -> bool {
            self.synced.iter().any(|s| path.starts_with(s))
        }
        fn can_write(&self, folder: &Path) -> bool {
            !self.locked.iter().any(|l| folder.starts_with(l))
        }
    }

    const USUAL: &str = "/Users/a/.cache/huggingface/hub";

    fn target(d: &FakeDisks, pick: &str, current: Option<&str>) -> Result<Pick, Refusal> {
        target_for(Path::new(pick), Path::new(USUAL), current.map(Path::new), d)
    }

    #[test]
    fn a_pick_gets_iris_own_folder_inside_it() {
        let d = FakeDisks::mac();
        d.plug("T7", "/Volumes/T7", "Samsung T7");
        d.add_dir("/Volumes/T7/Stuff");
        let Ok(Pick::Folder(t)) = target(&d, "/Volumes/T7/Stuff", None) else { panic!() };
        assert_eq!(t.folder, Path::new("/Volumes/T7/Stuff/Iris Models"));
        let s = t.setting();
        assert_eq!((s.volume.as_deref(), s.inside.as_str(), s.drive.as_str()), (Some("T7"), "Stuff/Iris Models", "Samsung T7"));
        // The drive itself.
        let Ok(Pick::Folder(t)) = target(&d, "/Volumes/T7", None) else { panic!() };
        assert_eq!(t.folder, Path::new("/Volumes/T7/Iris Models"));
    }

    #[test]
    fn a_folder_iris_made_is_used_as_it_is_and_so_is_anything_inside_it() {
        let d = FakeDisks::mac();
        d.plug("T7", "/Volumes/T7", "Samsung T7");
        d.add_dir("/Volumes/T7/Iris Models/models--x/snapshots");
        for pick in ["/Volumes/T7/Iris Models", "/Volumes/T7/Iris Models/models--x", "/Volumes/T7/Iris Models/models--x/snapshots"] {
            let Ok(Pick::Folder(t)) = target(&d, pick, None) else { panic!("{pick}") };
            assert_eq!(t.folder, Path::new("/Volumes/T7/Iris Models"), "{pick}");
        }
    }

    #[test]
    fn picking_the_folder_in_use_or_its_parent_changes_nothing() {
        let d = FakeDisks::mac();
        d.plug("T7", "/Volumes/T7", "Samsung T7");
        d.add_dir("/Volumes/T7/Stuff/Iris Models/models--x");
        let current = Some("/Volumes/T7/Stuff/Iris Models");
        assert_eq!(target(&d, "/Volumes/T7/Stuff/Iris Models", current), Ok(Pick::Same));
        assert_eq!(target(&d, "/Volumes/T7/Stuff", current), Ok(Pick::Same), "its parent means the same folder");
        assert_eq!(target(&d, "/Volumes/T7/Stuff/Iris Models/models--x", current), Ok(Pick::Same), "and so does a folder inside it");
        assert!(matches!(target(&d, "/Volumes/T7", current), Ok(Pick::Folder(_))), "the drive itself is another folder");
    }

    #[test]
    fn the_same_folder_by_another_spelling_is_the_same_folder() {
        let mut d = FakeDisks::mac();
        d.plug("T7", "/Volumes/T7", "Samsung T7");
        d.add_dir("/Volumes/T7/Stuff/Iris Models");
        d.aliases.insert("/Users/a/t7".into(), "/Volumes/T7/Stuff".into());
        d.aliases.insert("/Users/a/t7/Iris Models".into(), "/Volumes/T7/Stuff/Iris Models".into());
        assert_eq!(target(&d, "/Users/a/t7", Some("/Volumes/T7/Stuff/Iris Models")), Ok(Pick::Same));
    }

    #[test]
    fn the_usual_place_or_anything_in_it_means_the_usual_place() {
        let d = FakeDisks::mac();
        d.add_dir("/Users/a/.cache/huggingface/hub/models--x");
        assert_eq!(target(&d, USUAL, Some("/Volumes/T7/Iris Models")), Ok(Pick::Usual));
        assert_eq!(target(&d, "/Users/a/.cache/huggingface/hub/models--x", None), Ok(Pick::Usual));
        // Its parent is another folder: Iris makes its own inside it.
        assert!(matches!(target(&d, "/Users/a/.cache/huggingface", None), Ok(Pick::Folder(_))));
    }

    #[test]
    fn folders_that_sync_online_shares_and_missing_folders_are_refused() {
        let mut d = FakeDisks::mac();
        d.add_dir("/Users/a/Library/Mobile Documents/x");
        d.synced.push("/Users/a/Library/Mobile Documents".into());
        assert_eq!(target(&d, "/Users/a/Library/Mobile Documents/x", None), Err(Refusal::SyncedOnline));
        assert_eq!(target(&d, "/Volumes/Gone", None), Err(Refusal::NotThere));
        assert!(is_unc(Path::new("\\\\nas\\share\\models")));
        assert!(!is_unc(Path::new("\\\\?\\D:\\models")) && !is_unc(Path::new("D:\\models")) && !is_unc(Path::new("/Volumes/T7")));
        let home = Path::new("/Users/a");
        assert!(synced_by_path(Path::new("/Users/a/Library/CloudStorage/OneDrive-X/m"), home, &[]));
        assert!(synced_by_path(Path::new("/Users/a/Dropbox/m"), home, &[]));
        assert!(synced_by_path(Path::new("/d/od/m"), home, &["/d/od".into()]));
        assert!(!synced_by_path(Path::new("/Users/a/Models"), home, &[PathBuf::new()]));
    }

    #[test]
    fn a_drive_is_checked_for_room_file_size_and_writing_before_anything_is_copied() {
        let d = FakeDisks::mac();
        d.plug("T7", "/Volumes/T7", "Samsung T7");
        let mut t = Target { folder: "/Volumes/T7/Iris Models".into(), volume: d.volume_of(Path::new("/Volumes/T7")).unwrap() };
        assert_eq!(check(&t, 4_800_000_000, 4_537_059_014, &d), Ok(()));
        assert!(d.is_dir(Path::new("/Volumes/T7/Iris Models")), "the folder is made");
        t.volume.free = Some(3_100_000_000);
        assert_eq!(check(&t, 4_800_000_000, 4_537_059_014, &d), Err(Refusal::NoRoom { drive: "Samsung T7".into(), needed: 5_300_000_000, free: 3_100_000_000 }));
        assert_eq!(check(&t, 0, 4_537_059_014, &d), Ok(()), "a move inside one drive needs no room");
        t.volume.largest_file = Some(FAT32_LARGEST);
        assert_eq!(check(&t, 0, 4_537_059_014, &d), Err(Refusal::CantHold { drive: "Samsung T7".into() }));
        assert_eq!(check(&t, 0, 3_719_496_017, &d), Ok(()), "a model under 4 GiB fits");
        t.volume.largest_file = None;
        t.volume.read_only = true;
        assert_eq!(check(&t, 0, 1, &d), Err(Refusal::NotAllowed { drive: "Samsung T7".into() }));
        let mut locked = FakeDisks::mac();
        locked.plug("T7", "/Volumes/T7", "Samsung T7");
        locked.locked.push("/Volumes/T7".into());
        t.volume.read_only = false;
        assert_eq!(check(&t, 0, 1, &locked), Err(Refusal::NotAllowed { drive: "Samsung T7".into() }));
    }

    fn setting() -> ModelFolder {
        ModelFolder { path: "/Volumes/T7/Iris Models".into(), volume: Some("T7".into()), inside: "Iris Models".into(), drive: "Samsung T7".into() }
    }

    #[test]
    fn nothing_chosen_is_the_usual_place() {
        assert_eq!(find(None, &FakeDisks::mac()), Found::Usual);
    }

    #[test]
    fn a_drive_that_is_unplugged_is_away_and_nothing_is_made_for_it() {
        let d = FakeDisks::mac();
        assert_eq!(find(Some(&setting()), &d), Found::Away { drive: "Samsung T7".into() });
        assert!(!d.is_dir(Path::new("/Volumes/T7")), "never a folder on the system's drive at the stale path");
        // A folder left at the old path on the system's drive isn't the drive either.
        d.add_dir("/Volumes/T7/Iris Models");
        assert_eq!(find(Some(&setting()), &d), Found::Away { drive: "Samsung T7".into() });
    }

    #[test]
    fn a_drive_back_under_another_name_or_letter_is_found_and_the_path_updated() {
        let d = FakeDisks::mac();
        d.plug("T7", "/Volumes/T7 1", "T7 1");
        d.add_dir("/Volumes/T7 1/Iris Models");
        let Found::There { folder, moved, .. } = find(Some(&setting()), &d) else { panic!() };
        assert_eq!(folder, Path::new("/Volumes/T7 1/Iris Models"));
        let moved = moved.expect("the setting follows the drive");
        assert_eq!((moved.path.as_str(), moved.drive.as_str(), moved.inside.as_str()), ("/Volumes/T7 1/Iris Models", "T7 1", "Iris Models"));
        // Found where it was: nothing to save.
        let d = FakeDisks::mac();
        d.plug("T7", "/Volumes/T7", "Samsung T7");
        d.add_dir("/Volumes/T7/Iris Models");
        assert!(matches!(find(Some(&setting()), &d), Found::There { moved: None, .. }));
    }

    #[test]
    fn another_stick_at_the_same_path_is_not_the_drive() {
        let d = FakeDisks::mac();
        d.plug("OTHER", "/Volumes/T7", "Samsung T7");
        d.add_dir("/Volumes/T7/Iris Models");
        assert_eq!(find(Some(&setting()), &d), Found::Away { drive: "Samsung T7".into() });
    }

    #[test]
    fn a_folder_someone_deleted_is_made_again_on_its_own_drive() {
        let d = FakeDisks::mac();
        d.plug("T7", "/Volumes/T7", "Samsung T7");
        assert!(matches!(find(Some(&setting()), &d), Found::There { .. }));
        assert!(d.is_dir(Path::new("/Volumes/T7/Iris Models")));
    }

    #[test]
    fn a_drive_with_no_id_is_found_by_its_path_and_never_made() {
        let d = FakeDisks::mac();
        let s = ModelFolder { path: "/Volumes/Share/Iris Models".into(), volume: None, inside: "Iris Models".into(), drive: "Share".into() };
        assert_eq!(find(Some(&s), &d), Found::Away { drive: "Share".into() });
        assert!(!d.is_dir(Path::new("/Volumes/Share/Iris Models")));
        d.volumes.borrow_mut().push(Volume { id: None, root: "/Volumes/Share".into(), name: "Share".into(), network: true, ..Default::default() });
        d.add_dir("/Volumes/Share/Iris Models");
        assert!(matches!(find(Some(&s), &d), Found::There { moved: None, .. }));
    }

    #[test]
    fn the_helper_is_handed_the_folder_even_while_its_drive_is_away() {
        let d = FakeDisks::mac();
        let s = setting();
        let away = find(Some(&s), &d);
        assert_eq!(wire(Some(&s), &away), serde_json::json!({"path": "/Volumes/T7/Iris Models", "drive": "Samsung T7", "largestFile": null}));
        assert_eq!(wire(None, &Found::Usual), serde_json::Value::Null);
        d.plug("T7", "/Volumes/T7", "Samsung T7");
        d.volumes.borrow_mut().last_mut().unwrap().largest_file = Some(FAT32_LARGEST);
        let there = find(Some(&s), &d);
        assert_eq!(wire(Some(&s), &there), serde_json::json!({"path": "/Volumes/T7/Iris Models", "drive": "Samsung T7", "largestFile": FAT32_LARGEST}));
    }

    #[test]
    fn the_words_never_say_zero_or_settings() {
        for r in [
            Refusal::SyncedOnline,
            Refusal::Network,
            Refusal::NotThere,
            Refusal::NotAllowed { drive: "Samsung T7".into() },
            Refusal::CantHold { drive: "drive D:".into() },
            Refusal::NoRoom { drive: "Samsung T7".into(), needed: 5_300_000_000, free: 3_100_000_000 },
        ] {
            let s = r.sentence();
            assert!(!s.contains("Settings") && !s.contains("0.0 GB") && !s.contains('!') && !s.contains('\u{2014}'), "{s}");
            assert_eq!(r.lead(), r.lead().to_lowercase());
        }
        assert_eq!(Refusal::CantHold { drive: "drive D:".into() }.sentence(), "Drive D: can't hold a file as big as this model.");
        assert_eq!(Refusal::NoRoom { drive: "Samsung T7".into(), needed: 5_300_000_000, free: 3_100_000_000 }.sentence(), "The model needs 5.3 GB free, and Samsung T7 has 3.1 GB.");
        assert_eq!(gb(444_000_000), "444 MB");
    }

    #[test]
    fn the_setting_round_trips_and_old_settings_have_none() {
        let s = setting();
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(json, r#"{"path":"/Volumes/T7/Iris Models","volume":"T7","inside":"Iris Models","drive":"Samsung T7"}"#);
        assert_eq!(serde_json::from_str::<ModelFolder>(&json).unwrap(), s);
        let none = crate::store::Settings::default();
        assert_eq!(none.model_folder, None);
        assert!(!serde_json::to_string(&none).unwrap().contains("modelFolder"), "nothing new in an existing settings file");
    }
}
