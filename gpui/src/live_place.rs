//! Where the model is kept, live: finding the chosen folder again (`place.rs`), noticing its
//! drive come and go, the "away" state every screen asks about, the folder picker, and running
//! a move (`model_move.rs`) with its progress, Stop and what's said afterwards.
//!
//! Nothing chosen (everyone until they change it): nothing here looks at any drive.
//!
//! - **Away** (`away`): the chosen drive isn't connected. It's never "not downloaded": setup
//!   doesn't come back, the shortcut says the drive is away, and nothing offers a download.
//! - **Noticing**: a drive mounting or unmounting (the Mac's own notices; on Windows the table of
//!   drive letters, which wakes no drive), a look whenever the panel, the menu or Settings
//!   opens (`refresh`), and a look every few seconds only while the drive is away.
//! - **Ejecting** (Mac): when the chosen drive is about to unmount, the helper lets go of the
//!   model so the eject isn't refused.
//! - **Under test** the picker opens nothing: `pick-folder <path>` (control socket) says what
//!   the next Change picks, and `pretend place-<state>` draws moving, away, no room, can't hold
//!   and not allowed without a drive.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::Duration;

use gpui::*;

use crate::brain::WakeSignal;
use crate::model_move::{self, ModelFiles, Outcome, Plan, RealFs, Recovered};
use crate::place::{self, Disks, Found, ModelFolder, Pick, RealDisks, Refusal, Target};

/// What the screens show about where the model is kept.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    /// "this Mac", "Samsung T7", or a folder on this Mac's own drive.
    pub label: String,
    /// The usual place.
    pub usual: bool,
    /// "212 GB free", when known.
    pub free: Option<String>,
    pub state: State,
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Normal,
    Moving { to: String, done: u64, total: u64, stopping: bool },
    Away { drive: String },
    /// Something refused: Iris's short word for it, the sentence, and whether it came from a
    /// pick-time drive refusal (so Setup can clarify "Nothing changed. It still goes on …").
    Bad { lead: String, sentence: String, refused_pick: bool },
    /// Said once after a move.
    Good(String),
}

impl Shown {
    /// The usual place, as everyone has it until they choose another.
    pub fn usual() -> Shown {
        Shown { label: crate::words::w("this Mac").into(), usual: true, free: None, state: State::Normal }
    }

    /// A made-up state for snapshots and `pretend place-<name>`.
    pub fn scene(name: &str) -> Option<Shown> {
        let drive = "Samsung T7";
        let on_drive = |state| Shown { label: drive.into(), usual: false, free: Some("212 GB free".into()), state };
        Some(match name {
            "usual" => Shown { free: Some("48 GB free".into()), ..Shown::usual() },
            "drive" => on_drive(State::Normal),
            "moving" => Shown { free: Some("48 GB free".into()), state: State::Moving { to: drive.into(), done: 2_100_000_000, total: 4_800_000_000, stopping: false }, ..Shown::usual() },
            "moved" => on_drive(State::Good(format!("Moved. The model is on {drive} now."))),
            "away" => Shown { free: None, ..on_drive(State::Away { drive: drive.into() }) },
            "no-room" => bad(Refusal::NoRoom { drive: drive.into(), needed: 5_300_000_000, free: 3_100_000_000 }),
            "cant-hold" => bad(Refusal::CantHold { drive: drive.into() }),
            "not-allowed" => bad(Refusal::NotAllowed { drive: drive.into() }),
            #[cfg(feature = "tooling")]
            "break-path" => Shown {
                label: "~/Documents/Projects/northwind-industries-holdings/Q3_Board_Deck_FINAL_v12/Iris Models".into(),
                usual: false,
                free: Some("1,284.5 GB free".into()),
                state: State::Bad {
                    lead: Refusal::NotAllowed { drive: "".into() }.lead().into(),
                    sentence: Refusal::NotAllowed {
                        drive: "~/Documents/Projects/northwind-industries-holdings/Q3_Board_Deck_FINAL_v12/Iris Models".into(),
                    }.sentence(),
                    refused_pick: true,
                },
            },
            #[cfg(feature = "tooling")]
            "break-cjk" => Shown {
                label: "👩🏽‍💻 Đặng Thị Ngọc Hân — 王秀英のバックアップドライブ (2 TB)".into(),
                usual: false,
                free: None,
                state: State::Away { drive: "👩🏽‍💻 Đặng Thị Ngọc Hân — 王秀英のバックアップドライブ (2 TB)".into() },
            },
            #[cfg(feature = "tooling")]
            "break-moving-overflow" => Shown {
                label: "Aleksandra Wiśniewska-Kowalczyk’s External NVMe SSD".into(),
                usual: false,
                free: Some("48 GB free".into()),
                state: State::Moving {
                    to: "Aleksandra Wiśniewska-Kowalczyk’s External NVMe SSD".into(),
                    done: 6_800_000_000,
                    total: 4_800_000_000,
                    stopping: false,
                },
            },
            #[cfg(feature = "tooling")]
            "break-moving-zero" => Shown {
                label: "D".into(),
                usual: false,
                free: Some("0 MB free".into()),
                state: State::Moving { to: "D".into(), done: 0, total: 0, stopping: false },
            },
            _ => return None,
        })
    }

    /// Setup's one quiet line under the models: "Kept on this Mac."
    pub fn line(&self) -> String {
        match &self.state {
            State::Moving { to, .. } => format!("Moving to {}", place::with_period(&place::display_name(to))),
            _ => format!("Kept on {}", place::with_period(&place::display_name(&self.label))),
        }
    }

    /// The row's title in Settings: "On this Mac".
    pub fn title(&self) -> String {
        format!("On {}", place::display_name(&self.label))
    }

    /// What a move says as it goes: "Moving to Samsung T7. 2.1 of 4.8 GB. Iris keeps working."
    pub fn moving_words(&self) -> Option<String> {
        let State::Moving { to, done, total, stopping } = &self.state else { return None };
        if *stopping {
            return Some("Stopping. The model stays where it was.".into());
        }
        let to_name = place::display_name(to);
        Some(if *total == 0 {
            format!("Moving to {to_name}. Iris keeps working.")
        } else if done >= total {
            format!("Moving to {to_name}. Checking the copy. Iris keeps working.")
        } else {
            format!("Moving to {to_name}. {} of {}. Iris keeps working.", amount(*done, *total), place::gb(*total))
        })
    }

    pub fn fraction(&self) -> f64 {
        match self.state {
            State::Moving { done, total, .. } if total > 0 => (done as f64 / total as f64).clamp(0.0, 1.0),
            _ => 0.0,
        }
    }

    pub fn is_moving(&self) -> bool {
        matches!(self.state, State::Moving { .. })
    }
}

fn bad(r: Refusal) -> Shown {
    Shown {
        free: Some("48 GB free".into()),
        state: State::Bad { lead: r.lead().into(), sentence: r.sentence(), refused_pick: true },
        ..Shown::usual()
    }
}

/// `done` in the unit `total` is said in, without the unit: "2.1" of "4.8 GB".
fn amount(done: u64, total: u64) -> String {
    if total < 1_000_000_000 { format!("{:.0}", done as f64 / 1e6) } else { format!("{:.1}", done as f64 / 1e9) }
}

/// The live state: where the folder was last found, a move under way, and what was last said.
pub struct Place {
    moving: Option<(String, bool)>,
    note: Option<State>,
    pretend: Option<Shown>,
    /// Free room on the folder's drive, as last looked at.
    free: Option<u64>,
}

pub struct PlaceHandle(pub Entity<Place>);
impl Global for PlaceHandle {}

type OnMain = Box<dyn FnOnce(&mut App) + Send>;

thread_local! {
    static APP: RefCell<Option<AsyncApp>> = const { RefCell::new(None) };
    /// Where the chosen folder was last found: what `configure` hands the helper.
    static FOUND: RefCell<Found> = const { RefCell::new(Found::Usual) };
    /// Under test: what the next Change picks.
    static PICK: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    /// A move whose old copies wait for the helper to answer from the new folder.
    static PENDING: Cell<bool> = const { Cell::new(false) };
    static WATCHING_AWAY: Cell<bool> = const { Cell::new(false) };
    static LOOKING: Cell<bool> = const { Cell::new(false) };
}

static STOP: AtomicBool = AtomicBool::new(false);
static PROGRESS: Mutex<(u64, u64)> = Mutex::new((0, 0));

fn main_queue() -> &'static (Mutex<Vec<OnMain>>, Arc<WakeSignal>) {
    static Q: OnceLock<(Mutex<Vec<OnMain>>, Arc<WakeSignal>)> = OnceLock::new();
    Q.get_or_init(|| (Mutex::new(Vec::new()), Arc::new(WakeSignal::new())))
}

/// From another thread: runs `f` on the main thread, soon.
fn on_main(f: impl FnOnce(&mut App) + Send + 'static) {
    let (q, signal) = main_queue();
    q.lock().unwrap_or_else(|e| e.into_inner()).push(Box::new(f));
    signal.notify();
}

/// From another thread: asks the main thread something and waits (up to `wait`) for the answer.
fn ask_main<R: Send + 'static>(wait: Duration, f: impl FnOnce(&mut App, Box<dyn FnOnce(R) + Send>) + Send + 'static) -> Option<R> {
    let (tx, rx) = mpsc::channel::<R>();
    on_main(move |cx| {
        f(cx, Box::new(move |r| {
            let _ = tx.send(r);
        }))
    });
    rx.recv_timeout(wait).ok()
}

/// Something here changed: everything that watches the model (the menu, Settings, setup, the
/// menu bar) draws again.
fn changed(cx: &mut App) {
    if let Some(h) = handle(cx) {
        h.update(cx, |_, cx| cx.notify());
    }
    if let Some(b) = crate::brain::get(cx) {
        b.update(cx, |_, cx| cx.notify());
    }
}

fn handle(cx: &App) -> Option<Entity<Place>> {
    cx.try_global::<PlaceHandle>().map(|h| h.0.clone())
}

fn journal() -> PathBuf {
    crate::store::home().join("model-move.json")
}

fn setting() -> Option<ModelFolder> {
    crate::app::with_settings(|s| s.model_folder.clone())
}

/// What `configure` hands the helper as `modelFolder` (null: the usual place).
pub fn wire() -> serde_json::Value {
    FOUND.with(|f| place::wire(setting().as_ref(), &f.borrow()))
}

/// Starts it: finds the chosen folder, settles a move Iris didn't see the end of, and watches
/// for drives. Before the helper starts, so its first `configure` names the right folder.
pub fn start(cx: &mut App) {
    if handle(cx).is_some() {
        return;
    }
    APP.with(|a| *a.borrow_mut() = Some(cx.to_async()));
    let entity = cx.new(|_| Place { moving: None, note: None, pretend: None, free: None });
    cx.set_global(PlaceHandle(entity));
    // A move that ended part way: undone, or (the setting saved) left for the helper to confirm.
    match model_move::recover(&journal(), &RealFs, setting().as_ref()) {
        Recovered::Pending(_) => PENDING.with(|p| p.set(true)),
        Recovered::Waiting => eprintln!("place: a move waits for its drive to be cleared up"),
        _ => {}
    }
    let found = place::find(setting().as_ref(), &RealDisks);
    took(found, false, cx);
    // Whatever other threads ask of the main one.
    let signal = main_queue().1.clone();
    cx.spawn(async move |cx| {
        loop {
            signal.wait().await;
            let jobs: Vec<OnMain> = std::mem::take(&mut *main_queue().0.lock().unwrap_or_else(|e| e.into_inner()));
            let _ = cx.update(|cx| {
                for job in jobs {
                    job(cx);
                }
                // A move's progress redraws whoever shows it.
                changed(cx);
            });
        }
    })
    .detach();
    watch(cx);
}

/// The helper's news: a move whose old copies waited for it to answer from the new folder.
pub fn heard_hello(cx: &mut App) {
    usual_room(cx);
    if !PENDING.with(|p| p.get()) || handle(cx).is_none_or(|h| h.read(cx).moving.is_some()) {
        return;
    }
    let Some(b) = crate::brain::get(cx) else { return };
    let b = b.read(cx);
    if b.place.token.is_none() || !b.place.there || b.place.held {
        return;
    }
    let whole: Vec<String> = b.models.iter().filter(|m| m.downloaded).map(|m| m.id.clone()).collect();
    PENDING.with(|p| p.set(false));
    std::thread::spawn(move || {
        let _files = FILES.lock().unwrap_or_else(|e| e.into_inner());
        if running() {
            return;
        }
        if let Some(setting) = j_setting()
            && let Recovered::Pending(j) = model_move::recover(&journal(), &RealFs, setting.as_ref())
        {
            model_move::finish(&j, &journal(), &RealFs, &whole);
        }
    });
}

/// How much room the usual place has, once the helper has said where that is (asked off the main
/// thread, as every question to a drive is).
pub fn usual_room(cx: &mut App) {
    if FOUND.with(|f| *f.borrow() != Found::Usual) {
        return;
    }
    let Some((_, usual)) = folders(cx) else { return };
    std::thread::spawn(move || {
        let free = RealDisks.volume_of(&usual).and_then(|v| v.free);
        on_main(move |cx| {
            let Some(h) = handle(cx) else { return };
            if FOUND.with(|f| *f.borrow() == Found::Usual) && h.read(cx).free != free {
                h.update(cx, |p, cx| {
                    p.free = free;
                    cx.notify();
                });
                cx.refresh_windows();
            }
        });
    });
}

/// The setting as saved on disk, for a thread that can't read the app's own copy.
fn j_setting() -> Option<Option<ModelFolder>> {
    let bytes = std::fs::read(crate::store::file()).ok()?;
    Some(crate::store::Settings::parse(&bytes).ok()?.model_folder)
}

/// Held by whoever works on a move's files: the move itself, or the tidying up after one.
static FILES: Mutex<()> = Mutex::new(());

/// Clears up after a move that couldn't at the time (its drive was pulled out), now that a drive
/// may be back. Nothing written down, nothing looked at.
fn tidy() {
    if running() || !model_move::has_recovery(&journal()) {
        return;
    }
    std::thread::spawn(|| {
        let _files = FILES.lock().unwrap_or_else(|e| e.into_inner());
        if !running() && let Some(setting) = j_setting() {
            model_move::recover(&journal(), &RealFs, setting.as_ref());
        }
    });
}

/// Looks at the drives again, off the main thread: when the panel, the menu or Settings opens,
/// and when a drive comes or goes. With nothing chosen it looks at nothing.
pub fn refresh(cx: &mut App) {
    tidy();
    let Some(setting) = setting() else {
        if FOUND.with(|f| *f.borrow() != Found::Usual) {
            took(Found::Usual, true, cx);
        }
        return;
    };
    if LOOKING.with(|l| l.replace(true)) {
        return;
    }
    std::thread::spawn(move || {
        let found = place::find(Some(&setting), &RealDisks);
        on_main(move |cx| {
            LOOKING.with(|l| l.set(false));
            // The setting changed meanwhile (a move ended): that one looked for itself.
            if self::setting().as_ref() == Some(&setting) {
                took(found, true, cx);
            }
        });
    });
}

/// Takes in where the folder was found: saves a path that followed its drive, tells the helper
/// when the folder came, went or moved, and keeps looking while the drive is away.
fn took(found: Found, tell: bool, cx: &mut App) {
    let before = FOUND.with(|f| f.borrow().clone());
    if let Found::There { moved: Some(now), .. } = &found {
        let now = now.clone();
        crate::app::change(|s| s.model_folder = Some(now));
    }
    let free = match &found {
        Found::There { volume, .. } => volume.free,
        _ => None,
    };
    let path_of = |f: &Found| match f {
        Found::There { folder, .. } => Some(folder.clone()),
        _ => None,
    };
    let kind = |f: &Found| std::mem::discriminant(f);
    let changed = kind(&before) != kind(&found) || path_of(&before) != path_of(&found);
    FOUND.with(|f| *f.borrow_mut() = found.clone());
    let gone = matches!(found, Found::Away { .. });
    if let Some(h) = handle(cx) {
        h.update(cx, |p, _| {
            // The usual place's room is asked below; what was known stands until it answers.
            if changed || !matches!(found, Found::Usual) {
                p.free = free;
            }
            // What was said about the last move is over once the drive goes.
            if gone {
                p.note = None;
            }
        });
    }
    if matches!(found, Found::Usual) {
        usual_room(cx);
    }
    if changed {
        self::changed(cx);
        write_hint();
        if tell {
            if path_of(&before) != path_of(&found) && matches!(found, Found::There { .. }) {
                crate::brain::configure_folder(|_, _| {}, cx);
            } else {
                crate::brain::refresh(cx);
            }
            cx.refresh_windows();
        }
    }
    // The helper still thinks its folder is gone (its look was earlier than ours): asked to look again.
    if tell && !changed && matches!(found, Found::There { .. }) && crate::brain::get(cx).is_some_and(|b| !b.read(cx).place.there) {
        crate::brain::refresh(cx);
    }
    if matches!(found, Found::Away { .. }) {
        watch_while_away(cx);
    }
}

/// While the drive is away, a look every few seconds (the list of drives only), so plugging it
/// in is noticed even where no notice arrives.
fn watch_while_away(cx: &mut App) {
    if WATCHING_AWAY.with(|w| w.replace(true)) {
        return;
    }
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(Duration::from_secs(4)).await;
            let still = cx.update(|cx| {
                if !FOUND.with(|f| matches!(*f.borrow(), Found::Away { .. })) {
                    return false;
                }
                refresh(cx);
                true
            });
            if !still {
                WATCHING_AWAY.with(|w| w.set(false));
                return;
            }
        }
    })
    .detach();
}

/// The chosen drive isn't connected: its name. Asked wherever "is the model here?" is asked.
pub fn away(cx: &App) -> Option<String> {
    if let Some(p) = handle(cx).and_then(|h| h.read(cx).pretend.clone()) {
        return match p.state {
            State::Away { drive } => Some(drive),
            _ => None,
        };
    }
    let setting = setting()?;
    if let Some(drive) = FOUND.with(|f| match &*f.borrow() {
        Found::Away { drive } => Some(drive.clone()),
        _ => None,
    }) {
        return Some(drive);
    }
    // The helper's own look, which can be later than ours: it found its folder gone.
    let b = crate::brain::get(cx)?;
    let b = b.read(cx);
    let helper_says = (b.place.token.is_some() && !b.place.there)
        || matches!(&b.engine, crate::brain::Engine::Failed { failure, .. } if failure.kind == "away");
    helper_says.then(|| if setting.drive.is_empty() { "that drive".into() } else { setting.drive.clone() })
}

/// Asked of the drive itself, now (the helper just stopped): the chosen drive's name if it's gone.
pub fn drive_gone_now(cx: &mut App) -> Option<String> {
    let setting = setting()?;
    let found = place::find(Some(&setting), &RealDisks);
    let gone = match &found {
        Found::Away { drive } => Some(drive.clone()),
        _ => None,
    };
    if gone.is_some() {
        took(found, false, cx);
        cx.refresh_windows();
    }
    gone
}

/// Looks at the drives now, on this thread (a press that's waiting on the answer): finds a drive
/// that came back, and tells the helper.
pub fn look_now(cx: &mut App) {
    let Some(setting) = setting() else { return };
    let found = place::find(Some(&setting), &RealDisks);
    took(found, true, cx);
    cx.refresh_windows();
}

/// What the screens show now.
pub fn shown(cx: &App) -> Shown {
    let Some(h) = handle(cx) else { return Shown::usual() };
    let p = h.read(cx);
    if let Some(pretend) = &p.pretend {
        return pretend.clone();
    }
    let (label, usual) = FOUND.with(|f| match &*f.borrow() {
        Found::Usual => (crate::words::w("this Mac").to_string(), true),
        Found::There { folder, volume, .. } => (place::label(folder, volume), false),
        Found::Away { drive } => (drive.clone(), false),
    });
    let state = if let Some((to, stopping)) = &p.moving {
        let (done, total) = *PROGRESS.lock().unwrap_or_else(|e| e.into_inner());
        State::Moving { to: to.clone(), done, total, stopping: *stopping }
    } else if let Some(drive) = away(cx) {
        State::Away { drive }
    } else {
        p.note.clone().unwrap_or(State::Normal)
    };
    Shown { label, usual, free: p.free.map(|f| format!("{} free", place::gb(f))), state }
}

/// A real move is running now (never a pretended one): nothing downloads, deletes or re-configures
/// the helper until it ends.
static RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn running() -> bool {
    RUNNING.load(Ordering::Relaxed)
}

/// A move is under way: Download and Delete wait for it.
pub fn moving(cx: &App) -> bool {
    shown(cx).is_moving()
}

fn say(state: Option<State>, cx: &mut App) {
    if let Some(h) = handle(cx) {
        h.update(cx, |p, _| p.note = state);
    }
    changed(cx);
    cx.refresh_windows();
}

/// Clears any standing refusal note (e.g. when the person switches models or starts a download).
pub fn clear_note(cx: &mut App) {
    let had_bad = handle(cx).is_some_and(|h| matches!(h.read(cx).note, Some(State::Bad { .. })));
    if had_bad {
        say(None, cx);
    }
}

/// `pretend place-<state>` (control socket, under test): draws a state without a drive.
pub fn pretend(what: &str, cx: &mut App) -> bool {
    let Some(h) = handle(cx) else { return false };
    let shown = match what {
        "off" => None,
        name => match Shown::scene(name) {
            Some(s) => Some(s),
            None => return false,
        },
    };
    h.update(cx, |p, _| p.pretend = shown);
    changed(cx);
    true
}

/// Under test: what the next Change picks (`pick-folder <path>`).
pub fn pick_next(path: &str) {
    PICK.with(|p| *p.borrow_mut() = (!path.is_empty()).then(|| PathBuf::from(path)));
}

/// The window that asks, which the picker opens over and which waits for it (Windows: without
/// one the picker can slip behind Settings).
#[cfg(windows)]
type Owner = Option<windows::Win32::Foundation::HWND>;
#[cfg(not(windows))]
type Owner = ();

/// The folder picker. Under test it opens nothing and answers what `pick-folder` said.
fn pick_folder(owner: Owner) -> Option<PathBuf> {
    if crate::textbridge::under_test() {
        let picked = PICK.with(|p| p.borrow_mut().take());
        if picked.is_none() {
            eprintln!("place: Change would open the folder picker here (pick-folder <path> says what it picks)");
        }
        return picked;
    }
    os_pick_folder(owner)
}

#[cfg(target_os = "macos")]
fn os_pick_folder(_: Owner) -> Option<PathBuf> {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSModalResponseOK, NSOpenPanel};
    use objc2_foundation::NSString;
    let mtm = MainThreadMarker::new()?;
    let panel = NSOpenPanel::openPanel(mtm);
    panel.setCanChooseDirectories(true);
    panel.setCanChooseFiles(false);
    panel.setCanCreateDirectories(true);
    panel.setAllowsMultipleSelection(false);
    panel.setPrompt(Some(&NSString::from_str("Keep it here")));
    panel.setMessage(Some(&NSString::from_str("Choose where Iris keeps its model. Iris makes its own folder inside.")));
    if panel.runModal() != NSModalResponseOK {
        return None;
    }
    Some(PathBuf::from(panel.URL()?.path()?.to_string()))
}

#[cfg(windows)]
fn os_pick_folder(owner: Owner) -> Option<PathBuf> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
    use windows::Win32::UI::Shell::{FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH};
    use windows::core::HSTRING;
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let options = dialog.GetOptions().ok()?;
        dialog.SetOptions(options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST).ok()?;
        let _ = dialog.SetTitle(&HSTRING::from("Choose where Iris keeps its model"));
        let _ = dialog.SetOkButtonLabel(&HSTRING::from("Keep it here"));
        // Over the window that asked, which waits for it.
        dialog.Show(owner).ok()?;
        let item = dialog.GetResult().ok()?;
        let raw = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = raw.to_string().ok();
        CoTaskMemFree(Some(raw.0 as _));
        path.map(PathBuf::from)
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
fn os_pick_folder(_: Owner) -> Option<PathBuf> {
    None
}

/// The folder the models are in now, and the helper's usual one. None before the helper has
/// said (it's still starting).
fn folders(cx: &App) -> Option<(Option<PathBuf>, PathBuf)> {
    let b = crate::brain::get(cx)?;
    let usual = b.read(cx).place.usual.clone();
    if usual.is_empty() {
        return None;
    }
    let current = FOUND.with(|f| match &*f.borrow() {
        Found::There { folder, .. } => Some(folder.clone()),
        _ => None,
    });
    Some((current, PathBuf::from(usual)))
}

/// Change…: asks for a folder, then moves the model there (or, with nothing to move, just uses
/// it). The picker runs outside any event handler, as the Mac's panels need.
pub fn choose(window: &mut Window, cx: &mut App) {
    if moving(cx) {
        return;
    }
    let win = window.window_handle();
    #[cfg(windows)]
    let owner: Owner = crate::win32_handle(window);
    #[cfg(not(windows))]
    let owner: Owner = ();
    cx.spawn(async move |cx| {
        let Some(pick) = pick_folder(owner) else {
            let _ = cx.update(clear_note);
            return;
        };
        let _ = cx.update(|cx| picked(&pick, win, cx));
    })
    .detach();
}

/// Move back to this Mac.
pub fn move_back(window: &mut Window, cx: &mut App) {
    let win = window.window_handle();
    let Some((_, usual)) = folders(cx) else { return still_starting(cx) };
    go(None, usual, win, cx);
}

fn still_starting(cx: &mut App) {
    say(Some(State::Bad { lead: "one moment".into(), sentence: "Iris is still starting. Try again in a moment.".into(), refused_pick: false }), cx);
}

/// The folder picked won't do: says why.
fn refuse(r: Refusal, cx: &mut App) {
    crate::record::say(r.line());
    say(Some(State::Bad { lead: r.lead().into(), sentence: r.sentence(), refused_pick: true }), cx);
}

fn picked(pick: &Path, win: AnyWindowHandle, cx: &mut App) {
    let Some((current, usual)) = folders(cx) else { return still_starting(cx) };
    match place::target_for(pick, &usual, current.as_deref(), &RealDisks) {
        Err(refusal) => refuse(refusal, cx),
        Ok(Pick::Same) => say(None, cx),
        Ok(Pick::Usual) if setting().is_none() => say(None, cx),
        Ok(Pick::Usual) => go(None, usual, win, cx),
        Ok(Pick::Folder(target)) => go(Some(target.clone()), target.folder, win, cx),
    }
}

/// Bytes and biggest single file to check against a destination drive when no local files are
/// being moved (setup before download, Settings before download, or switching away from an
/// unplugged drive). Files of the chosen model already whole in `to` aren't counted twice.
fn planned_download_needs(
    models: &[crate::brain::ModelInfo],
    chosen: Option<&str>,
    recommended: Option<&str>,
    to: &Path,
) -> (u64, u64) {
    let target = chosen
        .and_then(|id| models.iter().find(|m| m.id == id))
        .or_else(|| recommended.and_then(|id| models.iter().find(|m| m.id == id)))
        .or_else(|| models.first());
    let Some(m) = target else { return (0, 0) };
    let largest = m.largest_file_bytes;
    // An add-on only comes where there's room to spare: it's neither asked for nor counted as here.
    let wanted = m.download_bytes.saturating_sub(m.addon_bytes);
    if !m.files.is_empty() {
        let mut have = 0u64;
        let mut need_largest = 0u64;
        for (rel, bytes, _) in &m.files {
            if std::fs::metadata(to.join(rel)).is_ok_and(|meta| meta.is_file() && meta.len() == *bytes) {
                have = have.saturating_add(*bytes);
            } else {
                need_largest = need_largest.max(*bytes);
            }
        }
        let need_bytes = wanted.saturating_sub(have);
        return if need_bytes == 0 {
            (0, 0)
        } else {
            (need_bytes, need_largest.max(if have == 0 { largest } else { 0 }))
        };
    }
    // Helper had no per-file manifest yet (e.g. Mac cache before first download): still count
    // files already sitting in `to` under this model's paths so reusing an existing drive works.
    let mut have = 0u64;
    for rel in m.moved_paths.iter().filter(|p| !m.addon_paths.contains(p)) {
        have = have.saturating_add(dir_or_file_bytes(&to.join(rel), 0));
    }
    let need_bytes = wanted.saturating_sub(have);
    if need_bytes == 0 || (m.model_bytes > 0 && have >= m.model_bytes) {
        (need_bytes, if need_bytes == 0 { 0 } else { need_bytes.min(largest) })
    } else {
        (need_bytes, largest)
    }
}

fn dir_or_file_bytes(path: &Path, depth: u32) -> u64 {
    if depth > 12 {
        return 0;
    }
    let Ok(meta) = std::fs::symlink_metadata(path) else { return 0 };
    if meta.file_type().is_symlink() {
        return std::fs::metadata(path).ok().filter(|m| m.is_file()).map_or(0, |m| m.len());
    }
    if meta.is_file() {
        return meta.len();
    }
    if meta.is_dir() {
        return std::fs::read_dir(path)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| dir_or_file_bytes(&e.path(), depth + 1))
            .sum();
    }
    0
}

/// Moves the models to `to` (`target`: none for the usual place), after the checks that must
/// pass before a byte is copied.
fn go(target: Option<Target>, to: PathBuf, win: AnyWindowHandle, cx: &mut App) {
    if running() {
        return;
    }
    let Some((current, usual)) = folders(cx) else { return still_starting(cx) };
    let Some(b) = crate::brain::get(cx) else { return };
    let chosen_model = crate::app::with_settings(|s| s.model.clone());
    let (models, busy, whole, dl_needs) = {
        let b = b.read(cx);
        let models: Vec<ModelFiles> = b
            .models
            .iter()
            .map(|m| ModelFiles {
                id: m.id.clone(),
                downloaded: m.downloaded,
                moved: m.moved_paths.clone(),
                own: m.own_paths.clone(),
                hashes: m.files.iter().filter_map(|(p, _, h)| h.clone().map(|h| (p.clone(), h))).collect(),
            })
            .collect();
        let whole = (b.place.token.is_some() && b.place.there && !b.place.held)
            .then(|| b.models.iter().filter(|m| m.downloaded).map(|m| m.id.clone()).collect::<Vec<_>>());
        let chosen = chosen_model.as_deref().or(b.chosen.as_deref());
        let dl_needs = planned_download_needs(&b.models, chosen, b.recommended.as_deref(), &to);
        (models, b.engine.is_downloading() || b.models.iter().any(|m| m.busy), whole, dl_needs)
    };
    let to_setting = target.as_ref().map(Target::setting);
    if model_move::has_recovery(&journal()) {
        let current_setting = setting();
        let ready = {
            let _files = FILES.lock().unwrap_or_else(|e| e.into_inner());
            model_move::ready_for_move(
                &journal(),
                &RealFs,
                current_setting.as_ref(),
                to_setting.as_ref(),
                whole.as_deref(),
                &RealDisks,
            )
        };
        if !ready {
            return say(Some(State::Bad {
                lead: "one move at a time".into(),
                sentence: "Iris still needs to finish the last move. Connect both drives and try again.".into(),
                refused_pick: false,
            }), cx);
        }
        if !journal().exists() {
            PENDING.with(|p| p.set(false));
        }
    }
    if busy {
        return say(Some(State::Bad { lead: "still downloading".into(), sentence: "Wait for the download to finish, then change where it's kept.".into(), refused_pick: false }), cx);
    }
    let to_volume = match &target {
        Some(t) => Some(t.volume.clone()),
        None => RealDisks.volume_of(&usual),
    };
    let Some(to_volume) = to_volume else {
        return refuse(Refusal::NotThere, cx);
    };
    let to_label = match &target {
        Some(t) => place::label(&t.folder, &t.volume),
        None => crate::words::w("this Mac").to_string(),
    };
    let check_target = Target { folder: to.clone(), volume: to_volume.clone() };

    // The old drive is away: nothing can be moved. Asked first, since the model downloads again.
    let Some(from) = current.or_else(|| setting().is_none().then(|| usual.clone())) else {
        let drive = away(cx).unwrap_or_else(|| "that drive".into());
        if let Err(r) = place::check(&check_target, dl_needs.0, dl_needs.1, &RealDisks) {
            return refuse(r, cx);
        }
        let request = crate::confirm::Request {
            title: "Download the model again?".into(),
            message: format!("Iris can't move it while {drive} isn't connected, so it downloads again to {to_label}. The copy on {drive} stays there."),
            confirm_title: "Keep it here".into(),
            destructive: false,
            on_confirm: std::rc::Rc::new(move |_, cx| {
                switch_to(to_setting.clone(), cx);
            }),
        };
        let _ = win.update(cx, |_, window, _| crate::confirm::show(window, request));
        return;
    };

    let from_volume = RealDisks.volume_of(&from);
    let same_drive = from_volume.as_ref().is_some_and(|f| match (&f.id, &to_volume.id) {
        (Some(a), Some(b)) => a == b,
        _ => f.root == to_volume.root,
    });
    let plan = Plan {
        from,
        to,
        from_setting: setting(),
        to_setting: to_setting.clone(),
        models,
        same_drive,
        hard_links: to_volume.hard_links,
        from_drive: from_volume.as_ref().map(place::drive_words).unwrap_or_else(|| "the old drive".into()),
        to_drive: place::drive_words(&to_volume),
    };
    let has_files = plan.has_files(&RealFs);
    let (bytes, largest) = if has_files { plan.needs(&RealFs) } else { dl_needs };
    if let Err(r) = place::check(&check_target, bytes, largest, &RealDisks) {
        return refuse(r, cx);
    }
    // Nothing of Iris's there yet (setup, before the download): just use the folder.
    if !has_files {
        if plan.models.iter().any(|model| model.downloaded) {
            refresh(cx);
            return say(Some(State::Bad {
                lead: "couldn't find my model".into(),
                sentence: "Iris couldn't read the model. Check that its drive is connected and try again.".into(),
                refused_pick: false,
            }), cx);
        }
        return switch_to(to_setting, cx);
    }
    run_move(plan, to_label, cx);
}

/// Uses `to` from now on with nothing to move: saved, found, and the helper told.
fn switch_to(to: Option<ModelFolder>, cx: &mut App) {
    if let Err(e) = crate::app::save_model_folder(to.clone()) {
        eprintln!("place: couldn't save the setting: {e}");
        return say(Some(State::Bad {
            lead: "couldn't save that choice".into(),
            sentence: "Iris couldn't save your settings. Check that you have space and try again.".into(),
            refused_pick: false,
        }), cx);
    }
    let found = place::find(to.as_ref(), &RealDisks);
    took(found, false, cx);
    write_hint();
    crate::brain::configure_folder(|_, _| {}, cx);
    say(None, cx);
}

/// The helper and the settings, for the move's own thread.
struct LiveHost;

impl model_move::Host for LiveHost {
    fn stopped(&self) -> bool {
        STOP.load(Ordering::Relaxed)
    }
    fn progress(&self, done: u64, total: u64) {
        let mut p = PROGRESS.lock().unwrap_or_else(|e| e.into_inner());
        // Redrawn every 16 MB or so, not every piece.
        let far = done == 0 || done >= total || done.saturating_sub(p.0) >= (16 << 20);
        if far {
            *p = (done, total);
            drop(p);
            main_queue().1.notify();
        }
    }
    fn hold(&self) -> bool {
        ask_main(Duration::from_secs(90), |cx, reply| crate::brain::hold(true, move |ok, _| reply(ok), cx)).unwrap_or(false)
    }
    fn release(&self) {
        on_main(|cx| crate::brain::hold(false, |_, _| {}, cx));
    }
    fn hash(&self, file: &Path) -> Option<String> {
        let file = file.to_path_buf();
        ask_main(Duration::from_secs(900), move |cx, reply| crate::brain::hash(&file, move |sum, _| reply(sum), cx)).flatten()
    }
    fn save(&self, to: Option<&ModelFolder>) -> std::io::Result<()> {
        let to = to.cloned();
        // A timeout cannot cancel a queued main-thread job. Never roll back the copy while
        // a pending write can still commit its location.
        let (tx, rx) = mpsc::channel();
        on_main(move |cx| {
            let saved = crate::app::save_model_folder(to.clone());
            if saved.is_ok() {
                let found = place::find(to.as_ref(), &RealDisks);
                took(found, false, cx);
            }
            let _ = tx.send(saved);
        });
        rx.recv().map_err(std::io::Error::other)?
    }
    fn switch(&self) -> Option<Vec<String>> {
        ask_main(Duration::from_secs(120), |cx, reply| crate::brain::configure_folder(move |whole, _| reply(whole), cx)).flatten()
    }
}

fn run_move(plan: Plan, to_label: String, cx: &mut App) {
    let Some(h) = handle(cx) else { return };
    STOP.store(false, Ordering::Relaxed);
    RUNNING.store(true, Ordering::Relaxed);
    *PROGRESS.lock().unwrap_or_else(|e| e.into_inner()) = (0, 0);
    let from_label = shown(cx).label;
    h.update(cx, |p, cx| {
        p.moving = Some((to_label.clone(), false));
        p.note = None;
        cx.notify();
    });
    cx.refresh_windows();
    // Started here, not on the thread that moves it: whether Iris goes on answering is watched from here.
    let job = crate::record::Job::start(crate::record::Doing::MoveModel);
    std::thread::spawn(move || {
        let files = FILES.lock().unwrap_or_else(|e| e.into_inner());
        let outcome = model_move::run(&plan, &journal(), &RealFs, &LiveHost);
        job.end(outcome.line());
        drop(files);
        on_main(move |cx| {
            let note = match &outcome {
                Outcome::Done { kept_old } if kept_old.is_empty() => State::Good(format!("Moved. The model is on {to_label} now.")),
                Outcome::Done { .. } | Outcome::Unconfirmed => State::Bad {
                    lead: "couldn't check the copy".into(),
                    sentence: format!("Iris couldn't confirm the model on {to_label}. Check that the drive is connected and reopen Iris."),
                    refused_pick: false,
                },
                Outcome::Stopped => State::Good(format!("Stopped. The model is still on {from_label}.")),
                Outcome::Failed(t) => State::Bad { lead: "couldn't move my model".into(), sentence: t.sentence(), refused_pick: false },
            };
            if outcome == Outcome::Unconfirmed {
                PENDING.with(|p| p.set(true));
            }
            RUNNING.store(false, Ordering::Relaxed);
            if let Some(h) = handle(cx) {
                h.update(cx, |p, cx| {
                    p.moving = None;
                    p.note = Some(note);
                    cx.notify();
                });
            }
            write_hint();
            let found = place::find(setting().as_ref(), &RealDisks);
            took(found, false, cx);
            // A setting changed while it ran reaches the helper now.
            crate::brain::move_ended(cx);
            cx.refresh_windows();
        });
    });
}

/// Stop: ends a move while it's still copying. What it copied is taken away again.
pub fn stop(cx: &mut App) {
    STOP.store(true, Ordering::Relaxed);
    if let Some(h) = handle(cx) {
        h.update(cx, |p, cx| {
            if let Some((_, stopping)) = &mut p.moving {
                *stopping = true;
            }
            cx.notify();
        });
    }
    cx.refresh_windows();
}

// MARK: - Noticing drives

#[cfg(target_os = "macos")]
fn watch(cx: &mut App) {
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2_foundation::NSString;
    let acx = cx.to_async();
    unsafe {
        let Some(ws_cls) = AnyClass::get(c"NSWorkspace") else { return };
        let ws: *mut AnyObject = msg_send![ws_cls, sharedWorkspace];
        if ws.is_null() {
            return;
        }
        let nc: *mut AnyObject = msg_send![ws, notificationCenter];
        if nc.is_null() {
            return;
        }
        let null_obj: *mut AnyObject = std::ptr::null_mut();
        let main: *mut AnyObject = AnyClass::get(c"NSOperationQueue").map_or(null_obj, |cls| msg_send![cls, mainQueue]);
        for (name, leaving) in [
            ("NSWorkspaceDidMountNotification", false),
            ("NSWorkspaceDidUnmountNotification", false),
            ("NSWorkspaceDidRenameVolumeNotification", false),
            ("NSWorkspaceWillUnmountNotification", true),
        ] {
            let acx = acx.clone();
            let block = block2::RcBlock::new(move |note: *mut AnyObject| {
                // Which drive: the notice's "NSDevicePath".
                let path: Option<String> = (!note.is_null())
                    .then(|| {
                        let info: *mut AnyObject = msg_send![note, userInfo];
                        if info.is_null() {
                            return None;
                        }
                        let key = NSString::from_str("NSDevicePath");
                        let value: *mut AnyObject = msg_send![info, objectForKey: &*key];
                        (!value.is_null()).then(|| (*(value as *const NSString)).to_string())
                    })
                    .flatten();
                let acx2 = acx.clone();
                acx.foreground_executor()
                    .spawn(async move {
                        let _ = acx2.update(|cx| if leaving { leaving_soon(path.as_deref(), cx) } else { refresh(cx) });
                    })
                    .detach();
            });
            let name = NSString::from_str(name);
            let _token: *mut AnyObject = msg_send![nc, addObserverForName: &*name, object: null_obj, queue: main, usingBlock: &*block];
        }
    }
}

/// The Mac is about to unmount `path`. If that's the model's drive, the helper lets go of it so
/// the eject goes through; then Iris looks again and carries on (away, or still there).
#[cfg(target_os = "macos")]
fn leaving_soon(path: Option<&str>, cx: &mut App) {
    let ours = FOUND.with(|f| match &*f.borrow() {
        Found::There { volume, .. } => !volume.startup && path.is_none_or(|p| Path::new(p) == volume.root),
        _ => false,
    });
    if !ours || moving(cx) {
        return;
    }
    crate::brain::hold(true, |_, _| {}, cx);
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_secs(6)).await;
        let _ = cx.update(|cx| {
            if !moving(cx) {
                crate::brain::hold(false, |_, _| {}, cx);
            }
            refresh(cx);
        });
    })
    .detach();
}

/// Windows: the table of drive letters, every two seconds while a folder is chosen. It names
/// which letters exist and wakes no drive.
#[cfg(windows)]
fn watch(cx: &mut App) {
    cx.spawn(async move |cx| {
        let mut last = place::drive_letters();
        loop {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            if setting().is_none() && !model_move::has_recovery(&journal()) {
                continue;
            }
            let now = place::drive_letters();
            if now != last {
                last = now;
                let _ = cx.update(refresh);
            }
        }
    })
    .detach();
}

#[cfg(not(any(target_os = "macos", windows)))]
fn watch(_cx: &mut App) {}

// MARK: - The uninstaller's hint (Windows)

/// Windows: where the uninstaller finds the chosen folder (`HKCU\Software\Iris`, `ModelFolder`),
/// so it can offer to remove the model there too. Written by the installed Iris only, never
/// under test; removed when the model is back in the usual place.
fn write_hint() {
    #[cfg(windows)]
    {
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW};
        use windows::core::w;
        if !crate::store::is_installed_iris() || crate::textbridge::under_test() || crate::mock::on() {
            return;
        }
        let key = w!("Software\\Iris");
        let folder = setting();
        let values = [
            (w!("ModelVolume"), folder.as_ref().and_then(|s| s.volume.as_deref())),
            (w!("ModelFolder"), folder.as_ref().map(|s| s.path.as_str())),
        ];
        unsafe {
            for (name, text) in values {
                if let Some(text) = text {
                    let value: Vec<u16> = text.encode_utf16().chain([0]).collect();
                    let _ = RegSetKeyValueW(HKEY_CURRENT_USER, key, name, REG_SZ.0, Some(value.as_ptr() as _), (value.len() * 2) as u32);
                } else {
                    let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, key, name);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Shown, State, place};

    #[test]
    fn the_words_for_each_state() {
        let usual = Shown::usual();
        assert_eq!(usual.title(), crate::words::ws("On this Mac".into()));
        assert_eq!(usual.line(), crate::words::ws("Kept on this Mac.".into()));
        let moving = Shown::scene("moving").unwrap();
        assert_eq!(moving.moving_words().as_deref(), Some("Moving to Samsung T7. 2.1 of 4.8 GB. Iris keeps working."));
        assert_eq!(moving.line(), "Moving to Samsung T7.");
        assert!((moving.fraction() - 0.4375).abs() < 1e-6);
        let checking = Shown { state: State::Moving { to: "Samsung T7".into(), done: 3, total: 3, stopping: false }, ..Shown::usual() };
        assert_eq!(checking.moving_words().as_deref(), Some("Moving to Samsung T7. Checking the copy. Iris keeps working."));
        let linked = Shown { state: State::Moving { to: "Samsung T7".into(), done: 0, total: 0, stopping: false }, ..Shown::usual() };
        assert_eq!(linked.moving_words().as_deref(), Some("Moving to Samsung T7. Iris keeps working."));
        let stopping = Shown { state: State::Moving { to: "Samsung T7".into(), done: 1, total: 2, stopping: true }, ..Shown::usual() };
        assert_eq!(stopping.moving_words().as_deref(), Some("Stopping. The model stays where it was."));
        let small = Shown { state: State::Moving { to: "drive D:".into(), done: 100_000_000, total: 444_000_000, stopping: false }, ..Shown::usual() };
        assert_eq!(small.moving_words().as_deref(), Some("Moving to drive D:. 100 of 444 MB. Iris keeps working."));
        assert_eq!(Shown::scene("drive").unwrap().title(), "On Samsung T7");
        assert_eq!(Shown::scene("drive").unwrap().line(), "Kept on Samsung T7.");
    }

    #[test]
    fn every_scene_is_written_for_the_person() {
        for name in ["usual", "drive", "moving", "moved", "away", "no-room", "cant-hold", "not-allowed"] {
            let s = Shown::scene(name).expect(name);
            let words = match &s.state {
                State::Bad { lead, sentence, .. } => format!("{lead} {sentence}"),
                State::Good(w) => w.clone(),
                State::Away { drive } => place::away_sentence(drive),
                _ => s.moving_words().unwrap_or_default(),
            };
            for banned in ["!", "\u{2014}", "0.0 GB", "volume", "mount", "path", "journal", "helper", "brain", "successfully", "please"] {
                assert!(!words.to_lowercase().contains(banned), "{name}: {words:?} has {banned:?}");
            }
        }
        assert!(Shown::scene("nope").is_none());
    }

    #[test]
    fn planned_download_needs_uses_chosen_model_and_credits_existing_files() {
        let dir = std::env::temp_dir().join(format!("iris-dl-needs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let best = crate::brain::ModelInfo {
            id: "best".into(),
            download_bytes: 4_770_000_000,
            model_bytes: 4_570_000_000,
            largest_file_bytes: 4_570_000_000,
            files: vec![("best.gguf".into(), 4_570_000_000, None)],
            ..Default::default()
        };
        let fast = crate::brain::ModelInfo {
            id: "fast".into(),
            download_bytes: 1_080_000_000,
            model_bytes: 1_080_000_000,
            largest_file_bytes: 1_080_000_000,
            moved_paths: vec!["fast.gguf".into()],
            ..Default::default()
        };
        let models = vec![best.clone(), fast.clone()];
        assert_eq!(super::planned_download_needs(&models, Some("best"), Some("fast"), &dir), (4_770_000_000, 4_570_000_000));
        assert_eq!(super::planned_download_needs(&models, None, Some("fast"), &dir), (1_080_000_000, 1_080_000_000));

        // An add-on only comes where there's room to spare: no folder is too small for want of it, and
        // one that's already there doesn't stand in for part of the model.
        let with_addon = crate::brain::ModelInfo {
            download_bytes: 1_250_000_000,
            addon_bytes: 170_000_000,
            addon_paths: vec!["fast-fix.gguf".into()],
            moved_paths: vec!["fast.gguf".into(), "fast-fix.gguf".into()],
            ..fast.clone()
        };
        std::fs::write(dir.join("fast-fix.gguf"), [0u8; 4096]).unwrap();
        assert_eq!(super::planned_download_needs(&[with_addon], Some("fast"), None, &dir), (1_080_000_000, 1_080_000_000));

        // If the destination already holds the model, remaining bytes drop to zero.
        let small = crate::brain::ModelInfo {
            id: "tiny".into(),
            download_bytes: 16,
            model_bytes: 16,
            largest_file_bytes: 16,
            files: vec![("tiny.gguf".into(), 16, None)],
            ..Default::default()
        };
        std::fs::write(dir.join("tiny.gguf"), [0u8; 16]).unwrap();
        assert_eq!(super::planned_download_needs(&[small], Some("tiny"), None, &dir), (0, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
