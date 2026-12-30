//! Moving the models to another folder without downloading them again, and without ever being
//! able to lose one: every step is written down first (`Journal`), so a stop, a pulled drive, a
//! full drive or Iris ending part way leaves the model whole where it was, and what was written
//! to the new folder is taken away again (now, or the next time Iris starts).
//!
//! The order (`run`):
//! 1. **Copying.** Each file goes to `<name>.iris-moving` in the new folder and gets its name
//!    once it's whole: a hard link when both folders are on one drive, else a copy, flushed to
//!    the drive and checked by size and (for the weights) by SHA-256. A file already there is kept only when its size and (for
//!    the weights) its SHA-256 match. Other files are compared with the source. A download that stopped part way (`.part`) is never
//!    trusted by size. Iris keeps working from the old folder all this time, and Stop ends here.
//! 2. **Held.** The helper lets go of every file (`hold`), then anything that changed meanwhile
//!    is copied again (what was checked while copying isn't read through twice: Iris can't work
//!    until this is over); on a drive with no hard links the files are renamed across now.
//! 3. **Switching.** The setting is saved and the helper told the new folder.
//! 4. **Cleaning.** The old copies of a model go only once the helper says that model is
//!    whole in the new folder. Only the exact files and folders Iris owns are removed.
//!
//! Window-free: the files (`Fs`) and the helper (`Host`) are seams, so the tests stop it at
//! every step. `live_place.rs` runs it in the app.

use std::io;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::place::{Disks, ModelFolder, RealDisks};

/// What a file being moved is called until it's whole.
pub const MOVING: &str = ".iris-moving";

/// The files the move needs done.
pub trait Fs {
    /// A file's size, through any link; none for a folder or nothing.
    fn len(&self, p: &Path) -> Option<u64>;
    fn is_dir(&self, p: &Path) -> bool;
    fn is_link(&self, p: &Path) -> bool {
        std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink())
    }
    fn list(&self, dir: &Path) -> io::Result<Vec<PathBuf>>;
    fn make_dir(&self, p: &Path) -> io::Result<()>;
    /// The file a link points at (itself when it isn't one).
    fn resolve(&self, p: &Path) -> PathBuf;
    fn hard_link(&self, src: &Path, dst: &Path) -> io::Result<()>;
    /// Copies and flushes to the drive. `on` hears each piece's size; false from it stops the
    /// copy (`ErrorKind::Interrupted`).
    fn copy(&self, src: &Path, dst: &Path, on: &mut dyn FnMut(u64) -> bool) -> io::Result<()>;
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;
    fn remove_file(&self, p: &Path) -> io::Result<()>;
    /// An empty folder only.
    fn remove_dir(&self, p: &Path) -> io::Result<()>;
    fn read(&self, p: &Path) -> io::Result<Vec<u8>>;
    /// Whole or not at all.
    fn write(&self, p: &Path, bytes: &[u8]) -> io::Result<()>;
}

/// The helper and the settings, as the move needs them.
pub trait Host {
    /// Stop was pressed.
    fn stopped(&self) -> bool;
    fn progress(&self, done: u64, total: u64);
    /// The helper lets go of every file and refuses work until `switch` or `release`.
    fn hold(&self) -> bool;
    fn release(&self);
    fn hash(&self, file: &Path) -> Option<String>;
    /// Saves the setting, on the disk before it returns.
    fn save(&self, to: Option<&ModelFolder>) -> io::Result<()>;
    /// Tells the helper the folder and waits for it to answer from there: the models whole in
    /// it, or none when it never answered.
    fn switch(&self) -> Option<Vec<String>>;
}

/// One model's files, as the helper lists them (paths inside the models folder).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelFiles {
    pub id: String,
    /// Whole in the old folder when the move began.
    pub downloaded: bool,
    /// What goes along: files, or folders taken whole.
    pub moved: Vec<String>,
    /// Everything of its that the old folder is cleared of afterwards.
    pub own: Vec<String>,
    /// Known files with their SHA-256 (the weights).
    #[serde(default)]
    pub hashes: Vec<(String, String)>,
}

/// A move from one folder to another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub from: PathBuf,
    pub to: PathBuf,
    /// The settings before and after (none: the usual place).
    pub from_setting: Option<ModelFolder>,
    pub to_setting: Option<ModelFolder>,
    pub models: Vec<ModelFiles>,
    pub same_drive: bool,
    pub hard_links: bool,
    /// Whose drive each folder is on, for saying which one went.
    pub from_drive: String,
    pub to_drive: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Copying,
    Switching,
    Cleaning,
}

/// The move as written down before each step, beside the settings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Journal {
    pub phase: Phase,
    pub from: String,
    pub to: String,
    pub from_setting: Option<ModelFolder>,
    pub to_setting: Option<ModelFolder>,
    pub models: Vec<ModelFiles>,
    /// Files this move wrote in the new folder (paths inside it). Nothing else there is its.
    pub created: Vec<String>,
    /// Existing files set aside before replacement. Restored on rollback, removed on success.
    #[serde(default)]
    pub replaced: Vec<String>,
    /// Exact files verified before switching. A subsequent cleanup must not rediscover files
    /// that arrived in the old cache after the move.
    #[serde(default)]
    pub transferred: Vec<String>,
    /// Folders it made there, outermost first.
    pub dirs: Vec<String>,
    /// Files it renamed across: (path inside the new folder, where the file was).
    pub renamed: Vec<(String, String)>,
    /// Models the helper found whole in the new folder: their old copies may go.
    pub clean: Vec<String>,
}

/// Why a move didn't happen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    Away { drive: String },
    NoRoom { drive: String },
    NotAllowed { drive: String },
    /// The helper couldn't let go of the model.
    Busy,
    Other,
}

impl Trouble {
    pub fn sentence(&self) -> String {
        match self {
            Trouble::Away { drive } => format!("{} was disconnected, so the model stayed where it was.", capitalised(drive)),
            Trouble::NoRoom { drive } => format!("{} ran out of room, so the model stayed where it was.", capitalised(drive)),
            Trouble::NotAllowed { drive } => format!("Iris isn't allowed to save to {drive}, so the model stayed where it was."),
            Trouble::Busy => "Iris couldn't let go of the model. Try again in a moment.".into(),
            Trouble::Other => "Couldn't move the model, so it stayed where it was. Try again.".into(),
        }
    }
}

impl Outcome {
    /// How it went, for the record: never the drive's name.
    pub fn line(&self) -> crate::record::Line {
        use crate::record::MoveEnd;
        crate::record::Line::ModelPlace(match self {
            Outcome::Done { kept_old } if kept_old.is_empty() => MoveEnd::Moved,
            Outcome::Done { .. } | Outcome::Unconfirmed => MoveEnd::Unconfirmed,
            Outcome::Stopped => MoveEnd::Stopped,
            Outcome::Failed(Trouble::Away { .. }) => MoveEnd::DriveGone,
            Outcome::Failed(Trouble::NoRoom { .. }) => MoveEnd::DriveFull,
            Outcome::Failed(Trouble::NotAllowed { .. }) => MoveEnd::NotAllowed,
            Outcome::Failed(Trouble::Busy) => MoveEnd::NotTaken,
            Outcome::Failed(Trouble::Other) => MoveEnd::Failed,
        })
    }
}

fn capitalised(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Moved. `kept_old`: models whose old copies stay, because the helper didn't find them
    /// whole in the new folder.
    Done { kept_old: Vec<String> },
    /// Moved, but the helper hasn't answered from the new folder yet: the old copies stay until
    /// it does (`finish`).
    Unconfirmed,
    Stopped,
    Failed(Trouble),
}

/// A path inside a folder, safe to join: no root, no `..`, something in it.
fn safe(rel: &str) -> bool {
    !rel.is_empty()
        && Path::new(rel).components().all(|c| matches!(c, Component::Normal(_)))
        && !rel.starts_with(['/', '\\'])
}

fn join(root: &Path, rel: &str) -> PathBuf {
    let mut p = root.to_path_buf();
    for part in rel.split('/') {
        p.push(part);
    }
    p
}

/// A snapshot may contain links to individual blobs. Never descend through a directory
/// link and treat the files in another folder as part of that snapshot.
fn linked_parent(root: &Path, rel: &str, fs: &dyn Fs) -> bool {
    join(root, rel).ancestors().skip(1).take_while(|p| *p != root).any(|p| fs.is_link(p))
}

fn moving(dst: &Path) -> PathBuf {
    let mut s = dst.as_os_str().to_os_string();
    s.push(MOVING);
    PathBuf::from(s)
}

fn backup(dst: &Path) -> PathBuf {
    let mut s = dst.as_os_str().to_os_string();
    s.push(".iris-before-move");
    PathBuf::from(s)
}

fn is_part(rel: &str) -> bool {
    rel.ends_with(".part")
}

/// One file to move.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Item {
    rel: String,
    bytes: u64,
    sha: Option<String>,
}

/// Every file under the models' moved paths that's in `from` now.
fn items(models: &[ModelFiles], from: &Path, fs: &dyn Fs) -> Vec<Item> {
    fn walk(rel: &str, from: &Path, fs: &dyn Fs, depth: u32, out: &mut Vec<String>) {
        let p = join(from, rel);
        if fs.is_dir(&p) {
            if depth > 12 || fs.is_link(&p) {
                return;
            }
            let mut kids = fs.list(&p).unwrap_or_default();
            kids.sort();
            for k in kids {
                if let Some(name) = k.file_name().map(|n| n.to_string_lossy().into_owned())
                    && !name.ends_with(MOVING)
                {
                    walk(&format!("{rel}/{name}"), from, fs, depth + 1, out);
                }
            }
        } else if fs.len(&p).is_some() {
            out.push(rel.to_string());
        }
    }
    let mut out: Vec<Item> = Vec::new();
    for m in models {
        let mut rels = Vec::new();
        for moved in m.moved.iter().filter(|r| safe(r) && !linked_parent(from, r, fs)) {
            walk(moved, from, fs, 0, &mut rels);
        }
        for rel in rels {
            if out.iter().any(|i| i.rel == rel) {
                continue;
            }
            let bytes = fs.len(&join(from, &rel)).unwrap_or(0);
            let sha = m.hashes.iter().find(|(p, _)| *p == rel).map(|(_, h)| h.to_lowercase());
            out.push(Item { rel, bytes, sha });
        }
    }
    out
}

/// A destination symlink is only kept when it resolves to a real file inside `plan.to` (like a
/// Hugging Face snapshot pointing at its own `blobs/` entry) and never inside `plan.from`.
fn kept_link_safe(dst: &Path, plan: &Plan, fs: &dyn Fs) -> bool {
    if !fs.is_link(dst) {
        return true;
    }
    let target = fs.resolve(dst);
    if target == dst {
        return false;
    }
    let Ok(to_root) = std::fs::canonicalize(&plan.to) else { return false };
    if !target.starts_with(&to_root) {
        return false;
    }
    if let Ok(from_root) = std::fs::canonicalize(&plan.from)
        && target.starts_with(&from_root)
    {
        return false;
    }
    true
}

/// What the new folder already has of `item` that can stay: the right size and, where its
/// SHA-256 is known, the right contents. A `.part` already there stays as it is (and the old
/// one isn't copied over it); it's never taken for the same file by its size.
fn kept(item: &Item, plan: &Plan, fs: &dyn Fs, host: &dyn Host) -> bool {
    let dst = join(&plan.to, &item.rel);
    if linked_parent(&plan.to, &item.rel, fs) || !kept_link_safe(&dst, plan, fs) {
        return false;
    }
    let Some(have) = fs.len(&dst) else { return false };
    if is_part(&item.rel) {
        return !fs.is_link(&dst);
    }
    if have != item.bytes {
        return false;
    }
    match &item.sha {
        Some(want) => host.hash(&dst).is_some_and(|h| h.to_lowercase() == *want),
        None => host.hash(&join(&plan.from, &item.rel)).is_some_and(|src| host.hash(&dst) == Some(src)),
    }
}

impl Plan {
    /// How much the new drive must take, and the biggest single file, before anything is copied.
    /// Nothing when the files are linked or renamed inside one drive.
    pub fn needs(&self, fs: &dyn Fs) -> (u64, u64) {
        let all = items(&self.models, &self.from, fs);
        let largest = all.iter().map(|i| i.bytes).max().unwrap_or(0);
        if self.same_drive {
            return (0, largest);
        }
        let bytes = all.iter().filter(|i| fs.len(&join(&self.to, &i.rel)) != Some(i.bytes)).map(|i| i.bytes).sum();
        (bytes, largest)
    }

    /// Whether there's anything of Iris's in the old folder to move.
    pub fn has_files(&self, fs: &dyn Fs) -> bool {
        !items(&self.models, &self.from, fs).is_empty()
    }

    fn journal(&self) -> Journal {
        Journal {
            phase: Phase::Copying,
            from: self.from.to_string_lossy().into_owned(),
            to: self.to.to_string_lossy().into_owned(),
            from_setting: self.from_setting.clone(),
            to_setting: self.to_setting.clone(),
            models: self.models.clone(),
            created: vec![],
            replaced: vec![],
            transferred: vec![],
            dirs: vec![],
            renamed: vec![],
            clean: vec![],
        }
    }
}

fn save(j: &Journal, at: &Path, fs: &dyn Fs) -> io::Result<()> {
    fs.write(at, &serde_json::to_vec_pretty(j).map_err(io::Error::other)?)
}

impl Journal {
    /// Re-resolve both ends before deleting anything. Rollback of a copy needs only its
    /// destination. A rename also needs the original drive to put the files back.
    fn mounted(&self, disks: &dyn Disks, cleaning: bool) -> Option<Journal> {
        let mut j = self.clone();
        if let Some(to) = j.to_setting.as_ref().filter(|s| s.volume.is_some()) {
            j.to = crate::place::mounted_folder(to, disks)?.to_str()?.into();
        }
        if (cleaning || !j.renamed.is_empty()) && let Some(from) = j.from_setting.as_ref().filter(|s| s.volume.is_some()) {
            j.from = crate::place::mounted_folder(from, disks)?.to_str()?.into();
        }
        for (rel, was) in &mut j.renamed {
            let old = Path::new(was).strip_prefix(&self.from).ok()?;
            if !safe(rel) || !safe(old.to_str()?) {
                return None;
            }
            *was = Path::new(&j.from).join(old).to_str()?.into();
        }
        if j.created.iter().chain(&j.replaced).chain(&j.dirs).chain(&j.transferred).any(|rel| !safe(rel)) {
            return None;
        }
        Some(j)
    }
}

/// What went wrong, in the reader's terms: a folder that's no longer there means its drive went.
/// `#[track_caller]`: one nobody foresaw is told from where it came up.
#[track_caller]
fn trouble(e: &io::Error, plan: &Plan, fs: &dyn Fs) -> Trouble {
    if !fs.is_dir(&plan.to) {
        return Trouble::Away { drive: plan.to_drive.clone() };
    }
    if !fs.is_dir(&plan.from) {
        return Trouble::Away { drive: plan.from_drive.clone() };
    }
    match e.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded | io::ErrorKind::FileTooLarge => Trouble::NoRoom { drive: plan.to_drive.clone() },
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => Trouble::NotAllowed { drive: plan.to_drive.clone() },
        _ => {
            crate::record::unexpected(e);
            Trouble::Other
        }
    }
}

/// Makes `rel`'s folder in the new place, writing down each folder it makes first.
fn make_parents(rel: &str, j: &mut Journal, at: &Path, to: &Path, fs: &dyn Fs) -> io::Result<()> {
    let parts: Vec<&str> = rel.split('/').collect();
    let mut dir = String::new();
    for part in &parts[..parts.len().saturating_sub(1)] {
        if !dir.is_empty() {
            dir.push('/');
        }
        dir.push_str(part);
        let p = join(to, &dir);
        if fs.is_link(&p) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        if !fs.is_dir(&p) {
            if !j.dirs.contains(&dir) {
                j.dirs.push(dir.clone());
                save(j, at, fs)?;
            }
            fs.make_dir(&p)?;
        }
    }
    Ok(())
}

/// Remember who owned the destination before touching it, including on drives without links.
fn prepare_destination(rel: &str, dst: &Path, j: &mut Journal, at: &Path, fs: &dyn Fs) -> io::Result<()> {
    if j.created.iter().any(|r| r == rel) || j.replaced.iter().any(|r| r == rel) {
        return Ok(());
    }
    if [moving(dst), backup(dst)].iter().any(|p| fs.len(p).is_some() || fs.is_link(p)) {
        return Err(io::Error::from(io::ErrorKind::AlreadyExists));
    }
    if fs.len(dst).is_some() || fs.is_link(dst) {
        j.replaced.push(rel.into());
    } else {
        j.created.push(rel.into());
    }
    save(j, at, fs)
}

fn install(file: &Path, dst: &Path, replacing: bool, fs: &dyn Fs) -> io::Result<()> {
    if replacing && fs.len(&backup(dst)).is_none() {
        fs.rename(dst, &backup(dst))?;
    }
    fs.rename(file, dst)
}

/// Puts one file in the new folder under its temporary name, checks it, and gives it its name.
#[allow(clippy::too_many_arguments)]
fn place(item: &Item, plan: &Plan, j: &mut Journal, at: &Path, fs: &dyn Fs, host: &dyn Host, done: &mut u64, total: u64) -> io::Result<()> {
    let src = join(&plan.from, &item.rel);
    let dst = join(&plan.to, &item.rel);
    make_parents(&item.rel, j, at, &plan.to, fs)?;
    prepare_destination(&item.rel, &dst, j, at, fs)?;
    let tmp = moving(&dst);
    let linked = plan.same_drive && plan.hard_links && fs.hard_link(&fs.resolve(&src), &tmp).is_ok();
    if !linked {
        let before = *done;
        fs.copy(&src, &tmp, &mut |n| {
            *done += n;
            host.progress((*done).min(total), total);
            !host.stopped()
        })?;
        *done = before + item.bytes;
    }
    host.progress((*done).min(total), total);
    if fs.len(&tmp) != fs.len(&src) || fs.len(&tmp).is_none() {
        return Err(io::Error::other("the copy isn't the size of the file"));
    }
    if !linked
        && let Some(want) = &item.sha
        && host.hash(&tmp).is_none_or(|h| h.to_lowercase() != *want)
    {
        return Err(io::Error::other("the copy isn't the same as the file"));
    }
    install(&tmp, &dst, j.replaced.contains(&item.rel), fs)
}

/// Takes away what the move wrote in the new folder and puts back what it renamed. True when
/// nothing of it is left (false: the drive isn't there to clear; the journal stays for later).
fn roll_back(j: &Journal, fs: &dyn Fs) -> bool {
    let to = PathBuf::from(&j.to);
    if j.created.iter().chain(&j.replaced).chain(&j.dirs).any(|rel| linked_parent(&to, rel, fs)) {
        return false;
    }
    if (!j.created.is_empty() || !j.replaced.is_empty() || !j.renamed.is_empty()) && !fs.is_dir(&to) {
        return false;
    }
    let mut clear = true;
    for (rel, was) in j.renamed.iter().rev() {
        let dst = join(&to, rel);
        let was = PathBuf::from(was);
        if fs.len(&was).is_none() && fs.rename(&dst, &was).is_err() {
            // This may still be the only copy. Keep the journal and retry when the drive is back.
            return false;
        }
    }
    for rel in &j.replaced {
        let dst = join(&to, rel);
        let tmp = moving(&dst);
        if fs.len(&tmp).is_some() {
            clear &= fs.remove_file(&tmp).is_ok();
        }
        // No backup means the original wasn't touched, or recovery already restored it.
        if fs.len(&backup(&dst)).is_some() || fs.is_link(&backup(&dst)) {
            clear &= fs.rename(&backup(&dst), &dst).is_ok();
        }
    }
    for rel in &j.created {
        let dst = join(&to, rel);
        for p in [moving(&dst), dst] {
            if fs.len(&p).is_some() {
                clear &= fs.remove_file(&p).is_ok();
            }
        }
    }
    for dir in j.dirs.iter().rev() {
        let _ = fs.remove_dir(&join(&to, dir));
    }
    // The folder Iris made for the move, once it's empty again; never the usual one.
    if clear && j.to_setting.is_some() {
        let _ = fs.remove_dir(&to);
    }
    clear
}

fn end(j: &Journal, at: &Path, fs: &dyn Fs, host: &dyn Host, held: bool, outcome: Outcome) -> Outcome {
    if j.mounted(&RealDisks, false).is_some_and(|actual| roll_back(&actual, fs)) {
        let _ = fs.remove_file(at);
    }
    if held {
        host.release();
    }
    outcome
}

/// Moves the models (see the top of this file). `at`: where the journal is kept.
pub fn run(plan: &Plan, at: &Path, fs: &dyn Fs, host: &dyn Host) -> Outcome {
    if fs.len(at).is_some() {
        return Outcome::Failed(Trouble::Busy);
    }
    let mut j = plan.journal();
    if let Err(e) = save(&j, at, fs) {
        crate::record::unexpected(&e);
        return Outcome::Failed(Trouble::Other);
    }
    let rename_across = plan.same_drive && !plan.hard_links;

    // 1. Copying, with Iris still working from the old folder.
    let first = items(&plan.models, &plan.from, fs);
    let (there, todo): (Vec<&Item>, Vec<&Item>) = first.iter().partition(|i| kept(i, plan, fs, host));
    // Check files already there before holding the helper, just as for fresh copies.
    let mut checked: Vec<(String, u64)> = there.iter().map(|i| (i.rel.clone(), i.bytes)).collect();
    let total: u64 = if rename_across || (plan.same_drive && plan.hard_links) { 0 } else { todo.iter().map(|i| i.bytes).sum() };
    let mut done = 0u64;
    host.progress(0, total);
    if !rename_across {
        for item in todo {
            if host.stopped() {
                return end(&j, at, fs, host, false, Outcome::Stopped);
            }
            if let Err(e) = place(item, plan, &mut j, at, fs, host, &mut done, total) {
                let outcome = if host.stopped() { Outcome::Stopped } else { Outcome::Failed(trouble(&e, plan, fs)) };
                return end(&j, at, fs, host, false, outcome);
            }
            checked.push((item.rel.clone(), item.bytes));
        }
    }
    if host.stopped() {
        return end(&j, at, fs, host, false, Outcome::Stopped);
    }

    // 2. Held: nothing writes to the old folder from here, so what's there is final.
    if !host.hold() {
        let outcome = if host.stopped() { Outcome::Stopped } else { Outcome::Failed(Trouble::Busy) };
        return end(&j, at, fs, host, true, outcome);
    }
    if !fs.is_dir(&plan.from) || !fs.is_dir(&plan.to) {
        let e = io::Error::from(io::ErrorKind::NotFound);
        return end(&j, at, fs, host, true, Outcome::Failed(trouble(&e, plan, fs)));
    }
    let last = items(&plan.models, &plan.from, fs);
    for item in &last {
        if host.stopped() {
            return end(&j, at, fs, host, true, Outcome::Stopped);
        }
        let was_checked = checked.iter().any(|(rel, bytes)| *rel == item.rel && *bytes == item.bytes) && fs.len(&join(&plan.to, &item.rel)) == Some(item.bytes);
        if was_checked || kept(item, plan, fs, host) {
            continue;
        }
        let step = if rename_across {
            rename_over(item, plan, &mut j, at, fs)
        } else {
            place(item, plan, &mut j, at, fs, host, &mut done, total)
        };
        if let Err(e) = step {
            let outcome = if host.stopped() { Outcome::Stopped } else { Outcome::Failed(trouble(&e, plan, fs)) };
            return end(&j, at, fs, host, true, outcome);
        }
    }
    // Every file is in the new folder, whole, before the setting changes.
    for item in &last {
        let have = fs.len(&join(&plan.to, &item.rel));
        if have.is_none() || (!is_part(&item.rel) && have != Some(item.bytes)) {
            let e = io::Error::other("a file didn't arrive whole");
            return end(&j, at, fs, host, true, Outcome::Failed(trouble(&e, plan, fs)));
        }
    }

    if host.stopped() {
        return end(&j, at, fs, host, true, Outcome::Stopped);
    }

    // 3. Switching. Once the setting is saved the model lives in the new folder.
    j.transferred = last.iter().map(|item| item.rel.clone()).collect();
    j.phase = Phase::Switching;
    if let Err(e) = save(&j, at, fs).and_then(|()| host.save(plan.to_setting.as_ref())) {
        crate::record::unexpected(&e);
        j.phase = Phase::Copying;
        return end(&j, at, fs, host, true, Outcome::Failed(Trouble::Other));
    }
    match host.switch() {
        Some(whole) => finish(&j, at, fs, &whole),
        None => Outcome::Unconfirmed,
    }
}

/// On a drive with no hard links: the file itself goes across, written down first so it can go
/// back.
fn rename_over(item: &Item, plan: &Plan, j: &mut Journal, at: &Path, fs: &dyn Fs) -> io::Result<()> {
    let source = join(&plan.from, &item.rel);
    let src = fs.resolve(&source);
    let src = if src == source { src } else {
        let root = std::fs::canonicalize(&plan.from)?;
        plan.from.join(src.strip_prefix(root).map_err(|_| io::ErrorKind::InvalidInput)?)
    };
    let dst = join(&plan.to, &item.rel);
    make_parents(&item.rel, j, at, &plan.to, fs)?;
    prepare_destination(&item.rel, &dst, j, at, fs)?;
    j.renamed.push((item.rel.clone(), src.to_string_lossy().into_owned()));
    save(j, at, fs)?;
    install(&src, &dst, j.replaced.contains(&item.rel), fs)
}

/// 4. Cleaning: the helper has answered from the new folder with the models whole there
/// (`whole`). A model that was whole before loses its old copy only if it's whole now; one that
/// was only part way down goes with its files.
pub fn finish(j: &Journal, at: &Path, fs: &dyn Fs, whole: &[String]) -> Outcome {
    finish_on(j, at, fs, whole, &RealDisks)
}

fn finish_on(j: &Journal, at: &Path, fs: &dyn Fs, whole: &[String], disks: &dyn Disks) -> Outcome {
    let mut j = j.clone();
    j.phase = Phase::Cleaning;
    j.clean = j.models.iter().filter(|m| !m.downloaded || whole.contains(&m.id)).map(|m| m.id.clone()).collect();
    let kept_old: Vec<String> = j.models.iter().filter(|m| !j.clean.contains(&m.id)).map(|m| m.id.clone()).collect();
    if save(&j, at, fs).is_err() {
        return Outcome::Done { kept_old: j.models.iter().map(|m| m.id.clone()).collect() };
    }
    if j.mounted(disks, true).is_some_and(|actual| clean(&actual, fs)) {
        let _ = fs.remove_file(at);
    }
    Outcome::Done { kept_old }
}

/// Removes `.iris-before-move` backups in the new folder once the move is committed.
fn clean_backups(j: &Journal, fs: &dyn Fs) -> bool {
    if j.replaced.is_empty() {
        return true;
    }
    let to = PathBuf::from(&j.to);
    if !fs.is_dir(&to) {
        return false;
    }
    for rel in &j.replaced {
        if linked_parent(&to, rel, fs) {
            return false;
        }
        let old = backup(&join(&to, rel));
        if (fs.len(&old).is_some() || fs.is_link(&old)) && fs.remove_file(&old).is_err() {
            return false;
        }
    }
    true
}

/// Cache directories to prune only when empty. Other apps can use the same repository.
fn own_tree(rel: &str) -> bool {
    let parts: Vec<&str> = rel.split('/').collect();
    match parts.as_slice() {
        [one] => one.starts_with("models--"),
        [dot, one] => (*dot == ".metadata" || *dot == ".locks") && one.starts_with("models--"),
        _ => false,
    }
}

/// Removes the old copies of the models in `j.clean`. True when there's nothing left to do
/// (false: the old folder's drive isn't there; the journal stays for later).
fn clean(j: &Journal, fs: &dyn Fs) -> bool {
    let from = PathBuf::from(&j.from);
    let to = PathBuf::from(&j.to);
    if !fs.is_dir(&to) || !fs.is_dir(&from) || !clean_backups(j, fs) {
        return false;
    }
    for m in j.models.iter().filter(|m| j.clean.contains(&m.id)) {
        for rel in j.transferred.iter().filter(|r| m.moved.iter().any(|root| Path::new(r).starts_with(root))) {
            let src = join(&from, rel);
            if fs.len(&join(&to, rel)).is_none() || linked_parent(&from, rel, fs) {
                continue;
            }
            // A Hugging Face snapshot normally links to a blob shared by revisions. Only
            // reclaim that blob when this was the sole snapshot and the link stayed in blobs/.
            let target = fs.resolve(&src);
            if target != src && let Some((repo, rest)) = rel.split_once("/snapshots/") {
                let snapshots = from.join(repo).join("snapshots");
                let blobs = from.join(repo).join("blobs");
                if let Some((revision, _)) = rest.split_once('/')
                    && fs.list(&snapshots).is_ok_and(|entries| entries == [snapshots.join(revision)])
                    && let Ok(root) = std::fs::canonicalize(&from)
                    && target.parent() == Some(root.join(repo).join("blobs").as_path())
                {
                    let _ = fs.remove_file(&target);
                    let _ = fs.remove_dir(&blobs);
                }
            }
            let _ = fs.remove_file(&src);
            for parent in src.ancestors().skip(1).take_while(|p| *p != from) {
                if fs.remove_dir(parent).is_err() {
                    break;
                }
            }
        }
        for rel in m.own.iter().filter(|r| safe(r) && !linked_parent(&from, r, fs)) {
            let p = join(&from, rel);
            if fs.is_link(&p) {
                continue;
            }
            if own_tree(rel) {
                if rel.starts_with("models--") {
                    let _ = fs.remove_dir(&p.join("blobs"));
                    let _ = fs.remove_dir(&p.join("snapshots"));
                }
                if let Some(repo) = rel.strip_prefix(".locks/")
                    && !fs.is_dir(&from.join(repo))
                    && let Ok(locks) = fs.list(&p)
                {
                    for lock in locks.iter().filter(|l| l.extension().is_some_and(|ext| ext == "lock")) {
                        let _ = fs.remove_file(lock);
                    }
                }
                let _ = fs.remove_dir(&p);
            } else if m.downloaded && !m.moved.contains(rel) && fs.len(&p).is_some() {
                // Superseded Windows filenames, never a current model or a cache directory.
                let _ = fs.remove_file(&p);
            }
        }
    }
    // What Iris made and has emptied goes too: never the usual folder, never one with anything in it.
    let _ = fs.remove_dir(&from.join(".metadata"));
    let _ = fs.remove_dir(&from.join(".locks"));
    if j.from_setting.is_some() {
        let _ = fs.remove_dir(&from);
    }
    true
}

/// The same chosen folder: by its drive's id and the folder inside it, else by its path.
pub fn same_setting(a: Option<&ModelFolder>, b: Option<&ModelFolder>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => match (&a.volume, &b.volume) {
            (Some(x), Some(y)) => x == y && a.inside == b.inside,
            (None, None) => a.path == b.path,
            _ => false,
        },
        _ => false,
    }
}

/// What a journal found at the start came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Recovered {
    Nothing,
    /// The move never got as far as the setting: what it wrote is gone, the model is where it was.
    RolledBack,
    /// The setting was saved: the model lives in the new folder, and its old copies go once the
    /// helper says it's whole there (`finish`).
    Pending(Journal),
    Cleaned,
    /// A drive it needs isn't connected: tried again later.
    Waiting,
}

/// Finishes or undoes a move that Iris didn't see the end of. `setting`: the folder the
/// settings name now.
pub fn recover(at: &Path, fs: &dyn Fs, setting: Option<&ModelFolder>) -> Recovered {
    retry_rollbacks(at, fs, setting, &RealDisks, None);
    recover_on(at, fs, setting, &RealDisks)
}

pub fn has_recovery(at: &Path) -> bool {
    at.exists() || at.with_extension("deferred").is_dir()
}

/// A disconnected destination must not prevent moving to a different drive.
/// Keep its rollback instructions (including original filenames and backups)
/// until it comes back. Never replay a rollback against the active folder.
fn retry_rollbacks(at: &Path, fs: &dyn Fs, setting: Option<&ModelFolder>, disks: &dyn Disks, next: Option<&ModelFolder>) -> bool {
    let dir = at.with_extension("deferred");
    if !fs.is_dir(&dir) { return true }
    let Ok(entries) = fs.list(&dir) else { return false };
    let mut ready = true;
    for entry in entries {
        let Ok(bytes) = fs.read(&entry) else {
            ready = false;
            continue;
        };
        let Ok(j) = serde_json::from_slice::<Journal>(&bytes) else {
            let _ = fs.remove_file(&entry);
            continue;
        };
        if !same_setting(setting, j.to_setting.as_ref())
            && j.mounted(disks, false).is_some_and(|actual| roll_back(&actual, fs))
            && fs.remove_file(&entry).is_ok()
        {
            continue;
        }
        if same_setting(next, j.to_setting.as_ref()) || same_setting(setting, j.to_setting.as_ref()) {
            ready = false;
        }
    }
    let _ = fs.remove_dir(&dir);
    ready
}

/// Called under the same lock as a move. Retry recovery before answering the
/// first click, even when the drive came back just as the picker closed.
/// `whole`: the models the helper already confirmed on the active folder (if any), so a pending
/// switch settles right away instead of blocking.
pub fn ready_for_move(
    at: &Path,
    fs: &dyn Fs,
    setting: Option<&ModelFolder>,
    next: Option<&ModelFolder>,
    whole: Option<&[String]>,
    disks: &dyn Disks,
) -> bool {
    if !retry_rollbacks(at, fs, setting, disks, next) { return false }
    match recover_on(at, fs, setting, disks) {
        Recovered::Nothing | Recovered::Cleaned | Recovered::RolledBack => return fs.len(at).is_none(),
        Recovered::Pending(j) => {
            if let Some(whole) = whole {
                finish_on(&j, at, fs, whole, disks);
                if fs.len(at).is_none() {
                    return true;
                }
            }
        }
        Recovered::Waiting => {}
    }
    let Some(j) = fs.read(at).ok().and_then(|bytes| serde_json::from_slice::<Journal>(&bytes).ok()) else { return false };
    if same_setting(setting, j.to_setting.as_ref()) {
        // A committed move only has cleanup left. Remove any backups in the active folder first;
        // if the old drive (or either drive) is gone, abandon old-copy cleanup so the person is
        // never locked out of changing locations.
        if j.phase == Phase::Copying {
            return false;
        }
        if let Some(actual_to) = j.mounted(disks, false)
            && !clean_backups(&actual_to, fs)
        {
            return false;
        }
        let old_gone = j.mounted(disks, true).is_none_or(|actual| !fs.is_dir(Path::new(&actual.from)));
        return old_gone && !same_setting(next, j.to_setting.as_ref()) && fs.remove_file(at).is_ok();
    }
    if j.phase == Phase::Cleaning || same_setting(next, j.to_setting.as_ref()) {
        return false;
    }
    // Only defer when the destination is genuinely unreachable (disconnected or reformatted);
    // a mounted destination that failed rollback must not be silently bypassed.
    if j.mounted(disks, false).is_some_and(|actual| fs.is_dir(Path::new(&actual.to))) {
        return false;
    }
    let dir = at.with_extension("deferred");
    if !fs.is_dir(&dir) && fs.make_dir(&dir).is_err() { return false }
    let Ok(entries) = fs.list(&dir) else { return false };
    // Renaming the journal keeps exactly one durable copy, even across a crash.
    let slot = (0..=entries.len()).map(|i| dir.join(format!("{i}.json"))).find(|p| !entries.contains(p));
    slot.is_some_and(|p| fs.rename(at, &p).is_ok())
}

fn recover_on(at: &Path, fs: &dyn Fs, setting: Option<&ModelFolder>, disks: &dyn Disks) -> Recovered {
    let Ok(bytes) = fs.read(at) else { return Recovered::Nothing };
    let Ok(j) = serde_json::from_slice::<Journal>(&bytes) else {
        let _ = fs.remove_file(at);
        return Recovered::Nothing;
    };
    let switched = same_setting(setting, j.to_setting.as_ref()) && !same_setting(j.from_setting.as_ref(), j.to_setting.as_ref());
    match j.phase {
        Phase::Cleaning => {
            if switched && j.mounted(disks, true).is_some_and(|actual| clean(&actual, fs)) {
                let _ = fs.remove_file(at);
                Recovered::Cleaned
            } else {
                Recovered::Waiting
            }
        }
        Phase::Switching if switched => Recovered::Pending(j),
        Phase::Copying | Phase::Switching => {
            if j.mounted(disks, false).is_some_and(|actual| roll_back(&actual, fs)) {
                let _ = fs.remove_file(at);
                Recovered::RolledBack
            } else {
                Recovered::Waiting
            }
        }
    }
}

// MARK: - The real files

pub struct RealFs;

impl Fs for RealFs {
    fn len(&self, p: &Path) -> Option<u64> {
        let m = std::fs::metadata(p).ok()?;
        m.is_file().then(|| m.len())
    }
    fn is_dir(&self, p: &Path) -> bool {
        p.is_dir()
    }
    fn list(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        Ok(std::fs::read_dir(dir)?.flatten().map(|e| e.path()).collect())
    }
    fn make_dir(&self, p: &Path) -> io::Result<()> {
        std::fs::create_dir(p)
    }
    fn resolve(&self, p: &Path) -> PathBuf {
        match std::fs::symlink_metadata(p) {
            Ok(m) if m.file_type().is_symlink() => std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()),
            _ => p.to_path_buf(),
        }
    }
    fn hard_link(&self, src: &Path, dst: &Path) -> io::Result<()> {
        std::fs::hard_link(src, dst)
    }
    fn copy(&self, src: &Path, dst: &Path, on: &mut dyn FnMut(u64) -> bool) -> io::Result<()> {
        use std::io::{Read, Write};
        let mut from = std::fs::File::open(src)?;
        let mut to = std::fs::File::create_new(dst)?;
        let mut buf = vec![0u8; 4 << 20];
        loop {
            let n = from.read(&mut buf)?;
            if n == 0 {
                break;
            }
            to.write_all(&buf[..n])?;
            if !on(n as u64) {
                return Err(io::Error::from(io::ErrorKind::Interrupted));
            }
        }
        to.flush()?;
        to.sync_all()
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        std::fs::rename(from, to)
    }
    fn remove_file(&self, p: &Path) -> io::Result<()> {
        std::fs::remove_file(p)
    }
    fn remove_dir(&self, p: &Path) -> io::Result<()> {
        std::fs::remove_dir(p)
    }
    fn read(&self, p: &Path) -> io::Result<Vec<u8>> {
        std::fs::read(p)
    }
    fn write(&self, p: &Path, bytes: &[u8]) -> io::Result<()> {
        use std::io::Write;
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = p.with_extension(format!("tmp.{}", std::process::id()));
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(tmp, p)
    }
}

/// A file's SHA-256, for the stand-in helper and the tests (the real helper hashes for itself).
pub fn sha256_of(file: &Path) -> Option<String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut f = std::fs::File::open(file).ok()?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Some(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    /// A scratch folder that goes when the test does.
    struct Scratch(PathBuf);
    impl Scratch {
        fn new(name: &str) -> Scratch {
            static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let p = std::env::temp_dir().join(format!("iris-move-{}-{name}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Scratch(p)
        }
        fn path(&self, rel: &str) -> PathBuf {
            self.0.join(rel)
        }
        fn put(&self, rel: &str, bytes: &[u8]) {
            let p = self.path(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, bytes).unwrap();
        }
        fn has(&self, rel: &str) -> Option<Vec<u8>> {
            std::fs::read(self.path(rel)).ok()
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The real files, with trouble on request.
    #[derive(Default)]
    struct Faulty {
        ops: Cell<usize>,
        /// From this many steps on, nothing works: Iris ended there.
        dies_at: Option<usize>,
        /// Copies run out of room part way.
        full: bool,
        /// At this many steps, this folder's drive is pulled (the folder goes).
        pulls: Option<(usize, PathBuf)>,
        no_links: bool,
    }
    impl Faulty {
        fn step(&self) -> io::Result<()> {
            let n = self.ops.get() + 1;
            self.ops.set(n);
            if let Some((at, dir)) = &self.pulls
                && n == *at
            {
                let _ = std::fs::remove_dir_all(dir);
            }
            if self.dies_at.is_some_and(|d| n >= d) {
                return Err(io::Error::other("ended"));
            }
            Ok(())
        }
    }
    impl Fs for Faulty {
        fn len(&self, p: &Path) -> Option<u64> {
            RealFs.len(p)
        }
        fn is_dir(&self, p: &Path) -> bool {
            RealFs.is_dir(p)
        }
        fn list(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
            RealFs.list(dir)
        }
        fn make_dir(&self, p: &Path) -> io::Result<()> {
            self.step()?;
            RealFs.make_dir(p)
        }
        fn resolve(&self, p: &Path) -> PathBuf {
            RealFs.resolve(p)
        }
        fn hard_link(&self, src: &Path, dst: &Path) -> io::Result<()> {
            if self.no_links {
                return Err(io::Error::from(io::ErrorKind::Unsupported));
            }
            self.step()?;
            RealFs.hard_link(src, dst)
        }
        fn copy(&self, src: &Path, dst: &Path, on: &mut dyn FnMut(u64) -> bool) -> io::Result<()> {
            self.step()?;
            if self.full {
                let bytes = std::fs::read(src)?;
                std::fs::write(dst, &bytes[..bytes.len() / 2])?;
                return Err(io::Error::from(io::ErrorKind::StorageFull));
            }
            RealFs.copy(src, dst, on)
        }
        fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
            self.step()?;
            RealFs.rename(from, to)
        }
        fn remove_file(&self, p: &Path) -> io::Result<()> {
            self.step()?;
            RealFs.remove_file(p)
        }
        fn remove_dir(&self, p: &Path) -> io::Result<()> {
            self.step()?;
            RealFs.remove_dir(p)
        }
        fn read(&self, p: &Path) -> io::Result<Vec<u8>> {
            RealFs.read(p)
        }
        fn write(&self, p: &Path, bytes: &[u8]) -> io::Result<()> {
            self.step()?;
            RealFs.write(p, bytes)
        }
    }

    /// The helper and the settings, made up.
    struct FakeHost {
        stop_after: Option<u64>,
        seen: Cell<u64>,
        holds: bool,
        saves: bool,
        /// What the helper finds whole in the new folder; none: it never answers.
        whole: Option<Vec<String>>,
        saved: RefCell<Option<Option<ModelFolder>>>,
        held: Cell<bool>,
        hashed: Cell<u32>,
        /// Hashed while the helper had let go of the model: Iris couldn't work meanwhile.
        hashed_held: Cell<u32>,
    }
    impl FakeHost {
        fn good() -> FakeHost {
            FakeHost { stop_after: None, seen: Cell::new(0), holds: true, saves: true, whole: Some(vec!["best".into(), "fast".into()]), saved: RefCell::new(None), held: Cell::new(false), hashed: Cell::new(0), hashed_held: Cell::new(0) }
        }
    }
    impl Host for FakeHost {
        fn stopped(&self) -> bool {
            self.stop_after.is_some_and(|n| self.seen.get() >= n)
        }
        fn progress(&self, done: u64, _total: u64) {
            self.seen.set(self.seen.get().max(done));
        }
        fn hold(&self) -> bool {
            self.held.set(self.holds);
            self.holds
        }
        fn release(&self) {
            self.held.set(false);
        }
        fn hash(&self, file: &Path) -> Option<String> {
            self.hashed.set(self.hashed.get() + 1);
            self.hashed_held.set(self.hashed_held.get() + self.held.get() as u32);
            sha256_of(file)
        }
        fn save(&self, to: Option<&ModelFolder>) -> io::Result<()> {
            if !self.saves {
                return Err(io::Error::other("no"));
            }
            *self.saved.borrow_mut() = Some(to.cloned());
            Ok(())
        }
        fn switch(&self) -> Option<Vec<String>> {
            self.held.set(false);
            self.whole.clone()
        }
    }

    const WEIGHTS: &[u8] = b"the weights, which are most of it, and long enough to be cut in half";
    const BEST: &str = "models--ImAXISOG--iris-best";
    const FAST_FILE: &str = "iris-fast.gguf";

    fn to_setting(s: &Scratch) -> ModelFolder {
        ModelFolder { path: s.path("new").to_string_lossy().into_owned(), volume: None, inside: "Iris Models".into(), drive: "Samsung T7".into() }
    }

    /// The old folder with a Mac model (a folder with a link in it, as Hugging Face's cache has)
    /// and a Windows one (a file and a part), and the plan to move both.
    fn world(name: &str) -> (Scratch, Plan) {
        let s = Scratch::new(name);
        s.put(&format!("old/{BEST}/blobs/abc"), WEIGHTS);
        s.put(&format!("old/{BEST}/snapshots/r1/config.json"), b"{}");
        #[cfg(unix)]
        std::os::unix::fs::symlink("../../blobs/abc", s.path(&format!("old/{BEST}/snapshots/r1/model.safetensors"))).unwrap();
        #[cfg(not(unix))]
        s.put(&format!("old/{BEST}/snapshots/r1/model.safetensors"), WEIGHTS);
        s.put(&format!("old/.metadata/{BEST}/r1.json"), b"{\"entries\":[]}");
        s.put(&format!("old/.locks/{BEST}/x.lock"), b"");
        s.put(&format!("old/{FAST_FILE}"), b"fast weights");
        s.put("old/someone-elses.txt", b"not Iris's");
        std::fs::create_dir_all(s.path("new")).unwrap();
        let weights = format!("{BEST}/snapshots/r1/model.safetensors");
        let plan = Plan {
            from: s.path("old"),
            to: s.path("new"),
            from_setting: None,
            to_setting: Some(to_setting(&s)),
            models: vec![
                ModelFiles {
                    id: "best".into(),
                    downloaded: true,
                    moved: vec![format!("{BEST}/snapshots/r1"), format!(".metadata/{BEST}/r1.json")],
                    own: vec![BEST.into(), format!(".metadata/{BEST}"), format!(".locks/{BEST}")],
                    hashes: vec![(weights, sha256_of(&s.path(&format!("old/{BEST}/blobs/abc"))).unwrap())],
                },
                ModelFiles {
                    id: "fast".into(),
                    downloaded: true,
                    moved: vec![FAST_FILE.into(), format!("{FAST_FILE}.part")],
                    own: vec![FAST_FILE.into(), format!("{FAST_FILE}.part"), "iris-old-name.gguf".into()],
                    hashes: vec![],
                },
            ],
            same_drive: false,
            hard_links: true,
            from_drive: "this Mac".into(),
            to_drive: "Samsung T7".into(),
        };
        (s, plan)
    }

    fn whole_in(s: &Scratch, side: &str) -> bool {
        s.has(&format!("{side}/{BEST}/snapshots/r1/model.safetensors")).as_deref() == Some(WEIGHTS)
            && s.has(&format!("{side}/{BEST}/snapshots/r1/config.json")).as_deref() == Some(b"{}")
            && s.has(&format!("{side}/.metadata/{BEST}/r1.json")).is_some()
            && s.has(&format!("{side}/{FAST_FILE}")).as_deref() == Some(b"fast weights")
    }

    fn nothing_half_made(dir: &Path) -> bool {
        fn walk(d: &Path, bad: &mut bool) {
            for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, bad);
                } else if p.to_string_lossy().ends_with(MOVING) {
                    *bad = true;
                }
            }
        }
        let mut bad = false;
        walk(dir, &mut bad);
        !bad
    }

    fn empty(dir: &Path) -> bool {
        std::fs::read_dir(dir).map(|mut d| d.next().is_none()).unwrap_or(true)
    }

    #[test]
    fn a_move_takes_the_models_and_leaves_nothing_of_iris_behind() {
        for same_drive in [false, true] {
            let (s, mut plan) = world("whole");
            plan.same_drive = same_drive;
            let host = FakeHost::good();
            let at = s.path("journal.json");
            assert_eq!(run(&plan, &at, &RealFs, &host), Outcome::Done { kept_old: vec![] });
            assert!(whole_in(&s, "new"), "same_drive {same_drive}");
            // The copy is checked once, while Iris can still work.
            assert_eq!((host.hashed.get() > 0, host.hashed_held.get()), (!same_drive, 0), "same_drive {same_drive}");
            assert_eq!(*host.saved.borrow(), Some(plan.to_setting.clone()));
            assert!(!at.exists(), "the journal is gone");
            // The old folder: Iris's files and folders gone, the stranger's file untouched, and
            // the folder itself (the usual place) still there.
            assert!(!s.path(&format!("old/{BEST}")).exists() && !s.path(&format!("old/{FAST_FILE}")).exists());
            assert!(!s.path("old/.metadata").exists() && !s.path("old/.locks").exists());
            assert_eq!(s.has("old/someone-elses.txt").as_deref(), Some(&b"not Iris's"[..]));
            // A plain file, not a link, in the new folder.
            let moved = s.path(&format!("new/{BEST}/snapshots/r1/model.safetensors"));
            assert!(!std::fs::symlink_metadata(moved).unwrap().file_type().is_symlink());
            assert!(nothing_half_made(&s.path("new")));
        }
    }

    #[test]
    fn a_chosen_folder_iris_emptied_goes_but_never_with_anything_in_it() {
        let (s, mut plan) = world("back");
        plan.from_setting = Some(ModelFolder { path: s.path("old").to_string_lossy().into_owned(), volume: Some("OLD".into()), inside: "Iris Models".into(), drive: "T5".into() });
        let at = s.path("journal.json");
        assert_eq!(run(&plan, &at, &RealFs, &FakeHost::good()), Outcome::Done { kept_old: vec![] });
        assert!(s.path("old").exists(), "someone's file is still in it");
        std::fs::remove_file(s.path("old/someone-elses.txt")).unwrap();
        let (s, mut plan) = world("back2");
        std::fs::remove_file(s.path("old/someone-elses.txt")).unwrap();
        plan.from_setting = Some(to_setting(&s));
        plan.to_setting = None;
        assert_eq!(run(&plan, &s.path("journal.json"), &RealFs, &FakeHost::good()), Outcome::Done { kept_old: vec![] });
        assert!(!s.path("old").exists(), "empty, and Iris made it: gone");
    }

    #[test]
    fn stop_takes_away_what_was_copied_and_leaves_the_model_where_it_was() {
        let (s, plan) = world("stop");
        let host = FakeHost { stop_after: Some(1), ..FakeHost::good() };
        let at = s.path("journal.json");
        assert_eq!(run(&plan, &at, &RealFs, &host), Outcome::Stopped);
        assert!(whole_in(&s, "old"));
        assert!(!s.path("new").exists(), "empty, and Iris made it: gone");
        assert_eq!(*host.saved.borrow(), None);
        assert!(!at.exists());
    }

    #[test]
    fn a_full_drive_fails_before_the_setting_changes() {
        let (s, plan) = world("full");
        let fs = Faulty { full: true, ..Default::default() };
        let host = FakeHost::good();
        assert_eq!(run(&plan, &s.path("journal.json"), &fs, &host), Outcome::Failed(Trouble::NoRoom { drive: "Samsung T7".into() }));
        assert!(whole_in(&s, "old") && empty(&s.path("new")));
        assert_eq!(*host.saved.borrow(), None);
        assert!(!host.held.get());
    }

    #[test]
    fn a_drive_pulled_while_copying_leaves_the_model_where_it_was() {
        for at_step in 2..14 {
            let (s, plan) = world("pulled");
            let fs = Faulty { pulls: Some((at_step, s.path("new"))), ..Default::default() };
            let host = FakeHost::good();
            let at = s.path("journal.json");
            let out = run(&plan, &at, &fs, &host);
            if matches!(out, Outcome::Done { .. }) {
                continue;
            }
            assert_eq!(out, Outcome::Failed(Trouble::Away { drive: "Samsung T7".into() }), "step {at_step}");
            assert!(whole_in(&s, "old"), "step {at_step}");
            assert_eq!(*host.saved.borrow(), None, "step {at_step}");
            assert!(!host.held.get(), "the helper is let go again");
            // The drive comes back with whatever reached it: the next start clears it.
            let r = recover(&at, &RealFs, None);
            assert!(matches!(r, Recovered::Nothing | Recovered::Waiting | Recovered::RolledBack), "{r:?}");
        }
    }

    #[test]
    fn the_old_drive_pulled_while_copying_changes_nothing() {
        let (s, plan) = world("oldpulled");
        let fs = Faulty { pulls: Some((4, s.path("old"))), ..Default::default() };
        let host = FakeHost::good();
        let out = run(&plan, &s.path("journal.json"), &fs, &host);
        assert_eq!(out, Outcome::Failed(Trouble::Away { drive: "this Mac".into() }));
        assert_eq!(*host.saved.borrow(), None);
        assert!(empty(&s.path("new")));
    }

    #[test]
    fn a_helper_that_cant_let_go_or_a_setting_that_wont_save_changes_nothing() {
        for (holds, saves, want) in [(false, true, Trouble::Busy), (true, false, Trouble::Other)] {
            let (s, plan) = world("busy");
            let host = FakeHost { holds, saves, ..FakeHost::good() };
            let at = s.path("journal.json");
            assert_eq!(run(&plan, &at, &RealFs, &host), Outcome::Failed(want));
            assert!(whole_in(&s, "old") && empty(&s.path("new")) && !at.exists());
            assert!(!host.held.get());
        }
    }

    #[test]
    fn a_model_the_helper_doesnt_find_whole_keeps_its_old_copy() {
        let (s, plan) = world("unsure");
        let host = FakeHost { whole: Some(vec!["fast".into()]), ..FakeHost::good() };
        assert_eq!(run(&plan, &s.path("journal.json"), &RealFs, &host), Outcome::Done { kept_old: vec!["best".into()] });
        assert!(s.path(&format!("old/{BEST}/snapshots/r1/config.json")).exists(), "best stays in the old folder too");
        assert!(!s.path(&format!("old/{FAST_FILE}")).exists());
        assert!(whole_in(&s, "new"));
    }

    #[test]
    fn a_helper_that_never_answers_keeps_every_old_copy_until_it_does() {
        let (s, plan) = world("silent");
        let host = FakeHost { whole: None, ..FakeHost::good() };
        let at = s.path("journal.json");
        assert_eq!(run(&plan, &at, &RealFs, &host), Outcome::Unconfirmed);
        assert!(whole_in(&s, "old") && whole_in(&s, "new"));
        // Next start: the setting names the new folder, so the move stands and waits for the helper.
        let Recovered::Pending(j) = recover(&at, &RealFs, plan.to_setting.as_ref()) else { panic!() };
        assert_eq!(finish(&j, &at, &RealFs, &["best".into(), "fast".into()]), Outcome::Done { kept_old: vec![] });
        assert!(!s.path(&format!("old/{BEST}")).exists() && whole_in(&s, "new") && !at.exists());
    }

    #[test]
    fn a_file_already_there_is_kept_only_when_it_is_the_same_file() {
        // The same weights already in the new folder: kept, checked by SHA-256, and left alone
        // when the move is stopped.
        let (s, plan) = world("there");
        s.put(&format!("new/{BEST}/snapshots/r1/model.safetensors"), WEIGHTS);
        let host = FakeHost { stop_after: Some(1), ..FakeHost::good() };
        assert_eq!(run(&plan, &s.path("journal.json"), &RealFs, &host), Outcome::Stopped);
        assert!(host.hashed.get() >= 1, "its contents were checked, not only its size");
        assert_eq!(s.has(&format!("new/{BEST}/snapshots/r1/model.safetensors")).as_deref(), Some(WEIGHTS), "not this move's to take away");

        // The right size, the wrong contents: replaced.
        let (s, plan) = world("wrong");
        let mut wrong = WEIGHTS.to_vec();
        wrong[0] ^= 1;
        s.put(&format!("new/{BEST}/snapshots/r1/model.safetensors"), &wrong);
        assert_eq!(run(&plan, &s.path("journal.json"), &RealFs, &FakeHost::good()), Outcome::Done { kept_old: vec![] });
        assert!(whole_in(&s, "new"));
    }

    #[test]
    fn a_collision_survives_copy_failure_and_rollback_even_after_replacement() {
        for (same_drive, hard_links) in [(false, false), (true, true), (true, false)] {
            let (s, mut plan) = world("collision");
            plan.same_drive = same_drive;
            plan.hard_links = hard_links;
            let rel = format!("new/{BEST}/snapshots/r1/config.json");
            s.put(&rel, b"xx"); // Same length as the source, different contents.
            let at = s.path("journal.json");
            let full = Faulty { full: true, ..Default::default() };
            if !same_drive {
                assert!(matches!(run(&plan, &at, &full, &FakeHost::good()), Outcome::Failed(Trouble::NoRoom { .. })));
                assert_eq!(s.has(&rel).as_deref(), Some(&b"xx"[..]));
            }
            let host = FakeHost { saves: false, ..FakeHost::good() };
            assert_eq!(run(&plan, &at, &RealFs, &host), Outcome::Failed(Trouble::Other));
            assert_eq!(s.has(&rel).as_deref(), Some(&b"xx"[..]));
            assert!(whole_in(&s, "old") && !at.exists());
            assert!(matches!(run(&plan, &at, &RealFs, &FakeHost::good()), Outcome::Done { .. }));
            assert!(whole_in(&s, "new") && !backup(&s.path(&rel)).exists());
        }
    }

    #[test]
    fn another_revision_its_shared_blob_and_its_metadata_survive_a_move() {
        let (s, plan) = world("shared");
        let other = format!("old/{BEST}/snapshots/other");
        s.put(&format!("{other}/config.json"), b"another version");
        s.put(&format!("old/.metadata/{BEST}/other.json"), b"another manifest");
        #[cfg(unix)]
        {
            s.put("outside/private", b"unrelated");
            std::os::unix::fs::symlink(s.path("outside"), s.path(&format!("old/{BEST}/snapshots/r1/elsewhere"))).unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink("../../blobs/abc", s.path(&format!("{other}/model.safetensors"))).unwrap();
        assert!(matches!(run(&plan, &s.path("journal.json"), &RealFs, &FakeHost::good()), Outcome::Done { .. }));
        assert!(whole_in(&s, "new"));
        assert_eq!(s.has(&format!("{other}/config.json")).as_deref(), Some(&b"another version"[..]));
        assert!(s.has(&format!("old/.metadata/{BEST}/other.json")).is_some());
        #[cfg(unix)]
        {
            assert_eq!(s.has("outside/private").as_deref(), Some(&b"unrelated"[..]));
            assert!(!s.path(&format!("new/{BEST}/snapshots/r1/elsewhere")).exists());
        }
        #[cfg(unix)]
        assert_eq!(s.has(&format!("{other}/model.safetensors")).as_deref(), Some(WEIGHTS));
    }

    #[test]
    fn recovery_waits_for_the_original_drive_and_follows_it_to_its_new_name() {
        use crate::place::tests::FakeDisks;
        let (s, plan) = world("swapped");
        let at = s.path("journal.json");
        let mut j = plan.journal();
        let disks = FakeDisks::default();
        let old_mount = s.path("first");
        let new_mount = s.path("second");
        let setting = |dir: &str| ModelFolder {
            path: old_mount.join(dir).display().to_string(), volume: Some("original".into()),
            inside: dir.into(), drive: "T7".into(),
        };
        j.from_setting = Some(setting("old"));
        j.to_setting = Some(setting("new"));
        j.from = setting("old").path;
        j.to = setting("new").path;
        j.renamed.push((FAST_FILE.into(), old_mount.join("old").join(FAST_FILE).display().to_string()));
        j.created.push(FAST_FILE.into());
        save(&j, &at, &RealFs).unwrap();
        assert_eq!(recover_on(&at, &RealFs, j.from_setting.as_ref(), &disks), Recovered::Waiting);
        assert!(at.exists());
        disks.plug("different", old_mount.to_str().unwrap(), "Different drive");
        let other = format!("first/new/{FAST_FILE}");
        s.put(&other, b"another model");
        assert_eq!(recover_on(&at, &RealFs, j.from_setting.as_ref(), &disks), Recovered::Waiting);
        disks.plug("original", new_mount.to_str().unwrap(), "Returned drive");
        s.put(&format!("second/new/{FAST_FILE}"), WEIGHTS);
        std::fs::create_dir_all(new_mount.join("old")).unwrap();
        assert_eq!(recover_on(&at, &RealFs, j.from_setting.as_ref(), &disks), Recovered::RolledBack);
        assert_eq!(s.has(&other).as_deref(), Some(&b"another model"[..]));
        assert_eq!(s.has(&format!("second/old/{FAST_FILE}")).as_deref(), Some(WEIGHTS));
        assert!(!at.exists());
    }

    #[test]
    fn a_part_is_never_trusted_by_its_size() {
        let (s, mut plan) = world("part");
        plan.models[1].downloaded = false;
        std::fs::remove_file(s.path(&format!("old/{FAST_FILE}"))).unwrap();
        s.put(&format!("old/{FAST_FILE}.part"), b"half of it");
        // A part the same size already in the new folder isn't taken for ours, and isn't overwritten.
        s.put(&format!("new/{FAST_FILE}.part"), b"HALF OF IT");
        assert_eq!(run(&plan, &s.path("journal.json"), &RealFs, &FakeHost::good()), Outcome::Done { kept_old: vec![] });
        assert_eq!(s.has(&format!("new/{FAST_FILE}.part")).as_deref(), Some(&b"HALF OF IT"[..]));
        assert!(!s.path(&format!("old/{FAST_FILE}.part")).exists());
        // None there: it goes along, so the download picks up where it stopped.
        let (s, mut plan) = world("part2");
        plan.models[1].downloaded = false;
        std::fs::remove_file(s.path(&format!("old/{FAST_FILE}"))).unwrap();
        s.put(&format!("old/{FAST_FILE}.part"), b"half of it");
        assert_eq!(run(&plan, &s.path("journal.json"), &RealFs, &FakeHost::good()), Outcome::Done { kept_old: vec![] });
        assert_eq!(s.has(&format!("new/{FAST_FILE}.part")).as_deref(), Some(&b"half of it"[..]));
    }

    #[test]
    fn a_drive_with_no_hard_links_renames_across_and_can_rename_back() {
        let (s, mut plan) = world("rename");
        plan.same_drive = true;
        plan.hard_links = false;
        let host = FakeHost { saves: false, ..FakeHost::good() };
        let at = s.path("journal.json");
        // The setting won't save: every file goes back where it was.
        assert_eq!(run(&plan, &at, &RealFs, &host), Outcome::Failed(Trouble::Other));
        assert!(whole_in(&s, "old") && empty(&s.path("new")) && !at.exists());
        // As the app's check does before every move.
        std::fs::create_dir_all(s.path("new")).unwrap();
        assert_eq!(run(&plan, &at, &RealFs, &FakeHost::good()), Outcome::Done { kept_old: vec![] });
        assert!(whole_in(&s, "new") && !s.path(&format!("old/{BEST}")).exists());
    }

    /// Iris ends at every step in turn. Whatever the step, after the next start the settings
    /// name a folder that has every model whole, nothing half-made is left, a file that was in
    /// the new folder before is as it was, and the stranger's file is untouched.
    #[test]
    fn ending_at_any_step_never_loses_a_model() {
        for (same_drive, hard_links) in [(false, true), (true, true), (true, false)] {
            let mut step = 1;
            loop {
                let (s, mut plan) = world("crash");
                plan.same_drive = same_drive;
                plan.hard_links = hard_links;
                s.put("new/already-here.txt", b"someone's");
                let fs = Faulty { dies_at: Some(step), no_links: !hard_links, ..Default::default() };
                let host = FakeHost::good();
                let at = s.path("journal.json");
                let out = run(&plan, &at, &fs, &host);
                let finished = fs.ops.get() < step;
                // The next start, with the setting as it was saved (or not).
                let setting = host.saved.borrow().clone().unwrap_or(None);
                let recovered = recover(&at, &RealFs, setting.as_ref());
                if let Recovered::Pending(j) = &recovered {
                    finish(j, &at, &RealFs, &["best".into(), "fast".into()]);
                }
                let tag = format!("same_drive {same_drive} links {hard_links} step {step}: {out:?} then {recovered:?}");
                let lives = if setting.is_some() { "new" } else { "old" };
                assert!(whole_in(&s, lives), "the folder the settings name has every model. {tag}");
                assert!(nothing_half_made(&s.path("new")) && nothing_half_made(&s.path("old")), "{tag}");
                assert_eq!(s.has("new/already-here.txt").as_deref(), Some(&b"someone's"[..]), "{tag}");
                assert_eq!(s.has("old/someone-elses.txt").as_deref(), Some(&b"not Iris's"[..]), "{tag}");
                if setting.is_none() {
                    let left: Vec<_> = RealFs.list(&s.path("new")).unwrap();
                    assert_eq!(left.len(), 1, "nothing of the move is left in the new folder. {tag}: {left:?}");
                }
                assert!(!at.exists(), "the journal is settled. {tag}");
                if finished {
                    assert_eq!(out, Outcome::Done { kept_old: vec![] });
                    break;
                }
                step += 1;
                assert!(step < 200, "the move never finished");
            }
            assert!(step > 10, "the steps were walked: {step}");
        }
    }

    #[test]
    fn a_move_that_ended_while_cleaning_finishes_cleaning() {
        let (s, plan) = world("cleaning");
        let host = FakeHost { whole: None, ..FakeHost::good() };
        let at = s.path("journal.json");
        run(&plan, &at, &RealFs, &host);
        let mut j: Journal = serde_json::from_slice(&std::fs::read(&at).unwrap()).unwrap();
        j.phase = Phase::Cleaning;
        j.clean = vec!["fast".into()];
        std::fs::write(&at, serde_json::to_vec(&j).unwrap()).unwrap();
        assert_eq!(recover(&at, &RealFs, plan.to_setting.as_ref()), Recovered::Cleaned);
        assert!(!s.path(&format!("old/{FAST_FILE}")).exists());
        assert!(s.path(&format!("old/{BEST}")).exists(), "only what the helper confirmed");
    }

    #[test]
    fn nothing_outside_the_folders_is_ever_named() {
        assert!(safe("models--x/snapshots/r") && safe(".metadata/models--x/r.json"));
        for bad in ["", "/etc/passwd", "../x", "a/../../b"] {
            assert!(!safe(bad), "{bad}");
        }
        #[cfg(windows)]
        assert!(!safe("C:\\x"));
        assert!(own_tree("models--x") && own_tree(".metadata/models--x") && own_tree(".locks/models--x"));
        for bad in ["Documents", ".metadata", "models--x/snapshots", "a/models--x", ".cache/models--x"] {
            assert!(!own_tree(bad), "{bad}");
        }
        // A folder among a model's own paths that isn't one of Iris's is left alone.
        let (s, mut plan) = world("stranger");
        s.put("old/Photos/a.jpg", b"jpg");
        plan.models[0].own.push("Photos".into());
        plan.models[0].own.push("../outside".into());
        run(&plan, &s.path("journal.json"), &RealFs, &FakeHost::good());
        assert!(s.path("old/Photos/a.jpg").exists());
    }

    #[test]
    fn the_room_a_move_needs_is_what_it_will_copy() {
        let (s, mut plan) = world("needs");
        let (bytes, largest) = plan.needs(&RealFs);
        assert_eq!(largest, WEIGHTS.len() as u64);
        assert!(bytes > largest, "everything it takes along: {bytes}");
        s.put(&format!("new/{BEST}/snapshots/r1/model.safetensors"), WEIGHTS);
        assert_eq!(plan.needs(&RealFs).0, bytes - largest, "what's there already isn't counted twice");
        plan.same_drive = true;
        assert_eq!(plan.needs(&RealFs), (0, largest), "a link or a rename needs no room, but the file must still fit the format");
        assert!(plan.has_files(&RealFs));
        plan.from = s.path("nowhere");
        assert!(!plan.has_files(&RealFs));
    }

    #[test]
    fn the_same_setting_is_the_same_drive_and_folder_whatever_its_letter() {
        let a = ModelFolder { path: "D:\\Iris Models".into(), volume: Some("V".into()), inside: "Iris Models".into(), drive: "drive D:".into() };
        let b = ModelFolder { path: "E:\\Iris Models".into(), drive: "drive E:".into(), ..a.clone() };
        assert!(same_setting(Some(&a), Some(&b)) && same_setting(None, None));
        assert!(!same_setting(Some(&a), None));
        assert!(!same_setting(Some(&a), Some(&ModelFolder { inside: "x/Iris Models".into(), ..a.clone() })));
    }

    #[test]
    fn the_words_say_the_model_is_safe() {
        for t in [Trouble::Away { drive: "drive D:".into() }, Trouble::NoRoom { drive: "Samsung T7".into() }, Trouble::NotAllowed { drive: "Samsung T7".into() }, Trouble::Busy, Trouble::Other] {
            let s = t.sentence();
            assert!(!s.contains('!') && !s.contains('\u{2014}') && s.ends_with('.'), "{s}");
        }
        assert_eq!(Trouble::Away { drive: "drive D:".into() }.sentence(), "Drive D: was disconnected, so the model stayed where it was.");
    }

    #[test]
    fn pulled_drive_mid_copy_defers_journal_unblocks_other_drives_and_cleans_on_return() {
        use crate::place::tests::FakeDisks;
        let (s, plan) = world("defer-copy");
        let at = s.path("journal.json");
        let disks = FakeDisks::default();
        let usb_a = s.path("usb_a");
        let usb_a_back = s.path("usb_a_back");
        let usb_b = s.path("usb_b");
        std::fs::create_dir_all(usb_a.join("Iris Models")).unwrap();
        std::fs::create_dir_all(usb_b.join("Iris Models")).unwrap();

        let a_setting = ModelFolder {
            path: usb_a.join("Iris Models").display().to_string(),
            volume: Some("VOL-A".into()),
            inside: "Iris Models".into(),
            drive: "USB A".into(),
        };
        let b_setting = ModelFolder {
            path: usb_b.join("Iris Models").display().to_string(),
            volume: Some("VOL-B".into()),
            inside: "Iris Models".into(),
            drive: "USB B".into(),
        };
        let a_reformatted = ModelFolder {
            volume: Some("VOL-A-NEW".into()),
            ..a_setting.clone()
        };

        // Move to USB A left a half-made copy and a replaced backup, then USB A was unplugged.
        let mut j = plan.journal();
        j.to_setting = Some(a_setting.clone());
        j.to = a_setting.path.clone();
        j.created.push(FAST_FILE.into());
        j.replaced.push(format!("{BEST}/snapshots/r1/config.json"));
        save(&j, &at, &RealFs).unwrap();
        assert!(has_recovery(&at));

        // While USB A is away, moving to USB B defers USB A's journal instead of blocking forever.
        disks.plug("VOL-B", usb_b.to_str().unwrap(), "USB B");
        assert!(ready_for_move(&at, &RealFs, None, Some(&b_setting), None, &disks));
        assert!(!at.exists(), "active journal parked in deferred/");
        assert!(has_recovery(&at), "deferred rollback still tracked");

        // Even a reformatted drive at USB A's old mount path (new volume id) is not blocked.
        disks.plug("VOL-A-NEW", usb_a.to_str().unwrap(), "USB A");
        assert!(ready_for_move(&at, &RealFs, None, Some(&a_reformatted), None, &disks));

        // When USB A eventually comes back under a new mount path, its half-made copy is rolled
        // back and its pre-existing file backup is restored on the very first check.
        std::fs::create_dir_all(usb_a_back.join("Iris Models").join(BEST).join("snapshots/r1")).unwrap();
        std::fs::write(usb_a_back.join("Iris Models").join(FAST_FILE), b"half").unwrap();
        std::fs::write(
            backup(&usb_a_back.join("Iris Models").join(BEST).join("snapshots/r1/config.json")),
            b"preexisting",
        )
        .unwrap();
        disks.plug("VOL-A", usb_a_back.to_str().unwrap(), "USB A Renamed");
        assert!(ready_for_move(&at, &RealFs, Some(&b_setting), Some(&a_setting), None, &disks));
        assert!(!usb_a_back.join("Iris Models").join(FAST_FILE).exists());
        assert_eq!(
            std::fs::read(usb_a_back.join("Iris Models").join(BEST).join("snapshots/r1/config.json")).unwrap(),
            b"preexisting"
        );
        assert!(!has_recovery(&at), "deferred journal and dir cleared once rolled back");
    }

    #[test]
    fn pulled_old_drive_during_cleaning_cleans_backups_and_unblocks_future_moves() {
        use crate::place::tests::FakeDisks;
        let (s, plan) = world("defer-clean");
        let at = s.path("journal.json");
        let disks = FakeDisks::default();
        let old_dir = s.path("old_drive");
        let new_dir = s.path("new_drive");
        let third_dir = s.path("third_drive");
        std::fs::create_dir_all(new_dir.join("Iris Models")).unwrap();
        std::fs::create_dir_all(third_dir.join("Iris Models")).unwrap();

        let from_s = ModelFolder {
            path: old_dir.join("Iris Models").display().to_string(),
            volume: Some("OLD".into()),
            inside: "Iris Models".into(),
            drive: "Old Drive".into(),
        };
        let to_s = ModelFolder {
            path: new_dir.join("Iris Models").display().to_string(),
            volume: Some("NEW".into()),
            inside: "Iris Models".into(),
            drive: "New Drive".into(),
        };
        let third_s = ModelFolder {
            path: third_dir.join("Iris Models").display().to_string(),
            volume: Some("THIRD".into()),
            inside: "Iris Models".into(),
            drive: "Third Drive".into(),
        };

        let mut j = plan.journal();
        j.phase = Phase::Cleaning;
        j.from_setting = Some(from_s.clone());
        j.to_setting = Some(to_s.clone());
        j.from = from_s.path.clone();
        j.to = to_s.path.clone();
        j.replaced.push(FAST_FILE.into());
        j.clean = vec!["best".into(), "fast".into()];
        save(&j, &at, &RealFs).unwrap();

        let bak = backup(&new_dir.join("Iris Models").join(FAST_FILE));
        std::fs::write(&bak, b"old-dest").unwrap();
        disks.plug("NEW", new_dir.to_str().unwrap(), "New Drive");
        disks.plug("THIRD", third_dir.to_str().unwrap(), "Third Drive");

        // Old drive is gone: backups on New Drive are still cleaned and moving to Third Drive works.
        assert!(ready_for_move(&at, &RealFs, Some(&to_s), Some(&third_s), None, &disks));
        assert!(!bak.exists(), "backup file in active folder removed");
        assert!(!at.exists(), "cleaning journal cleared so future moves proceed");
    }

    #[test]
    fn stop_during_held_recopy_reports_stopped_not_failed() {
        /// Stops only after `hold()` is entered, exercising the held re-copy path.
        struct StopOnHold {
            held: Cell<bool>,
            stop_after_hold_progress: bool,
            held_progress_seen: Cell<bool>,
            on_hold: Box<dyn Fn()>,
        }
        impl Host for StopOnHold {
            fn stopped(&self) -> bool {
                self.held.get() && (!self.stop_after_hold_progress || self.held_progress_seen.get())
            }
            fn progress(&self, _done: u64, _total: u64) {
                if self.held.get() {
                    self.held_progress_seen.set(true);
                }
            }
            fn hold(&self) -> bool {
                self.held.set(true);
                (self.on_hold)();
                true
            }
            fn release(&self) {
                self.held.set(false);
            }
            fn hash(&self, file: &Path) -> Option<String> {
                sha256_of(file)
            }
            fn save(&self, _to: Option<&ModelFolder>) -> io::Result<()> {
                Ok(())
            }
            fn switch(&self) -> Option<Vec<String>> {
                Some(vec!["best".into(), "fast".into()])
            }
        }

        // Case 1: Stop pressed mid-copy of a file that appeared while acquiring hold.
        let (s, plan) = world("stop-held-copy");
        let extra = s.path(&format!("old/{BEST}/snapshots/r1/late.bin"));
        let host = StopOnHold {
            held: Cell::new(false),
            stop_after_hold_progress: true,
            held_progress_seen: Cell::new(false),
            on_hold: Box::new(move || std::fs::write(&extra, b"arrived late").unwrap()),
        };
        let at = s.path("journal.json");
        assert_eq!(run(&plan, &at, &RealFs, &host), Outcome::Stopped);
        assert!(whole_in(&s, "old") && !s.path("new").exists() && !at.exists());
        assert!(!host.held.get());

        // Case 2: Stop pressed right as held rename-across begins.
        let (s, mut plan) = world("stop-held-rename");
        plan.same_drive = true;
        plan.hard_links = false;
        let host = StopOnHold {
            held: Cell::new(false),
            stop_after_hold_progress: false,
            held_progress_seen: Cell::new(false),
            on_hold: Box::new(|| {}),
        };
        let at = s.path("journal.json");
        assert_eq!(run(&plan, &at, &RealFs, &host), Outcome::Stopped);
        assert!(whole_in(&s, "old") && !at.exists());
        assert!(!host.held.get());
    }

    #[cfg(unix)]
    #[test]
    fn moving_back_keeps_valid_in_tree_hf_symlink_and_refuses_outside_symlink() {
        // Destination already has a matching HF snapshot symlink into its own blobs/ directory.
        let (s, plan) = world("keep-hf-link");
        let blob = s.path(&format!("new/{BEST}/blobs/abc"));
        std::fs::create_dir_all(blob.parent().unwrap()).unwrap();
        std::fs::write(&blob, WEIGHTS).unwrap();
        let dst_link = s.path(&format!("new/{BEST}/snapshots/r1/model.safetensors"));
        std::fs::create_dir_all(dst_link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink("../../blobs/abc", &dst_link).unwrap();

        let host = FakeHost::good();
        assert_eq!(run(&plan, &s.path("journal.json"), &RealFs, &host), Outcome::Done { kept_old: vec![] });
        assert!(RealFs.is_link(&dst_link), "matching in-tree HF symlink kept instead of re-copied");
        assert_eq!(std::fs::read(&dst_link).unwrap(), WEIGHTS);
        assert!(blob.exists(), "backing blob still used and not orphaned");

        // A destination symlink pointing into `from` (or outside `to`) must NOT be kept.
        let (s, plan) = world("refuse-from-link");
        let src_file = s.path(&format!("old/{BEST}/snapshots/r1/model.safetensors"));
        let dst_link = s.path(&format!("new/{BEST}/snapshots/r1/model.safetensors"));
        std::fs::create_dir_all(dst_link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&src_file, &dst_link).unwrap();

        assert_eq!(run(&plan, &s.path("journal.json"), &RealFs, &FakeHost::good()), Outcome::Done { kept_old: vec![] });
        assert!(!RealFs.is_link(&dst_link), "cross-folder symlink replaced with real copy before cleaning source");
        assert_eq!(std::fs::read(&dst_link).unwrap(), WEIGHTS);
    }
}
