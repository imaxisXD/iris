//! Iris opened straight from its download: the disk image's window, or a folder macOS only lets it
//! run from behind glass (App Translocation). It works there, but it can't update itself and it's
//! gone once the disk is ejected, so setup's first page moves it to Applications and reopens it
//! (`setup_move.rs` draws the page).
//!
//! `place` is the move, on plain paths, so its tests run on folders of their own; the rest is who
//! asks for it and what Iris remembers meanwhile. Only the Mac has any of this: Windows has an
//! installer.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use gpui::App;

use crate::textbridge::under_test;

/// What's in Applications already.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum There {
    /// Nothing, or this same version (put in again: that one may be a copy macOS holds back too).
    Room,
    /// An Iris from before this one.
    Older,
    /// A newer Iris: it's the one to use.
    Newer,
}

/// Why the move didn't happen. Nothing in Applications has changed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Why {
    /// The Mac won't let this account, or Iris, change Applications.
    NotAllowed,
    NoRoom,
    /// Some other app has the name.
    OtherApp,
    /// The Iris in Applications is running and didn't quit.
    StillOpen,
    Failed,
}

/// Where the move stands.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    Asking(There),
    Moving(There),
    Stuck(There, Why),
}

impl Stage {
    pub fn there(self) -> There {
        match self {
            Stage::Asking(t) | Stage::Moving(t) | Stage::Stuck(t, _) => t,
        }
    }
}

/// Told to the copy in Applications when it's opened after a move.
pub const MOVED: &str = "--moved-in";

thread_local! {
    /// Where the move stands, once it's been looked at.
    static STAGE: Cell<Option<Stage>> = const { Cell::new(None) };
    /// `Not now`: until Iris is next opened.
    static NOT_NOW: Cell<bool> = const { Cell::new(false) };
    static PRETEND: Cell<Option<Stage>> = const { Cell::new(None) };
    static REOPEN: RefCell<Option<Reopen>> = const { RefCell::new(None) };
}

/// `pretend download|download-older|download-newer|download-moving|download-<why>|download-off`.
pub fn pretend(what: &str) -> bool {
    let stuck = |w| Some(Stage::Stuck(There::Room, w));
    NOT_NOW.set(false);
    PRETEND.set(match what {
        "download" => Some(Stage::Asking(There::Room)),
        "download-older" => Some(Stage::Asking(There::Older)),
        "download-newer" => Some(Stage::Asking(There::Newer)),
        "download-moving" => Some(Stage::Moving(There::Room)),
        "download-not-allowed" => stuck(Why::NotAllowed),
        "download-no-room" => stuck(Why::NoRoom),
        "download-other-app" => stuck(Why::OtherApp),
        "download-still-open" => stuck(Why::StillOpen),
        "download-failed" => stuck(Why::Failed),
        "download-off" => None,
        _ => return false,
    });
    true
}

/// Whether an app at `app` can't stay there: macOS is running a hidden copy of it, or its disk
/// can't be written to (`read_only`), as an opened disk image can't. Anywhere else is somebody's
/// choice, and Iris leaves it alone.
fn is_loose(app: &Path, read_only: bool) -> bool {
    app.extension().is_some_and(|e| e == "app") && (app.components().any(|c| c.as_os_str() == "AppTranslocation") || read_only)
}

/// Tests say where Iris is (`pretend`); they never look, and never move anything.
fn made_up() -> bool {
    cfg!(test) || under_test()
}

/// This Iris runs from its download.
pub fn loose() -> bool {
    // Made up for a picture of it, too (`scenes`).
    if made_up() || PRETEND.get().is_some() {
        return PRETEND.get().is_some();
    }
    static LOOSE: OnceLock<bool> = OnceLock::new();
    *LOOSE.get_or_init(|| {
        if !cfg!(target_os = "macos") {
            return false;
        }
        let Some(app) = crate::updater::current_app_path() else { return false };
        is_loose(&app, app.parent().is_some_and(read_only))
    })
}

/// Nothing can be written there because of the disk itself, not because of who's asking.
fn read_only(dir: &Path) -> bool {
    let probe = dir.join(format!(".iris-disk-probe-{}", std::process::id()));
    match std::fs::write(&probe, b"") {
        Ok(()) => {
            let _ = std::fs::remove_file(&probe);
            false
        }
        Err(e) => e.kind() == std::io::ErrorKind::ReadOnlyFilesystem,
    }
}

/// Where the move stands while it's still to do. `None`: Iris is somewhere it can stay, or the
/// person said not now.
pub fn stage() -> Option<Stage> {
    if NOT_NOW.get() || !loose() {
        return None;
    }
    if made_up() {
        return PRETEND.get();
    }
    if STAGE.get().is_none() {
        STAGE.set(Some(Stage::Asking(look())));
    }
    STAGE.get()
}

/// `Not now`: Iris works from where it is until it's next opened.
pub fn not_now() {
    NOT_NOW.set(true);
}

/// The page is wanted after all (Updates asked for it).
pub fn ask_again() {
    NOT_NOW.set(false);
}

fn set(stage: Stage) {
    if made_up() { PRETEND.set(Some(stage)) } else { STAGE.set(Some(stage)) }
}

/// This app in Applications, under the name it has here.
fn home() -> Option<PathBuf> {
    let app = crate::updater::current_app_path()?;
    // "Iris 2.app" is the browser's name for a second download, not Iris's.
    let name = crate::updater::app_name().map_or_else(|| app.file_name().map(PathBuf::from), |n| Some(PathBuf::from(format!("{n}.app"))))?;
    Some(Path::new("/Applications").join(name))
}

#[cfg(not(target_os = "macos"))]
fn look() -> There {
    There::Room
}

#[cfg(target_os = "macos")]
fn look() -> There {
    let (Some(app), Some(home)) = (crate::updater::current_app_path(), home()) else { return There::Room };
    there(&app, &home).unwrap_or(There::Room)
}

/// What's at `home`, seen from `app`; `Err` when it's some other app.
#[cfg(target_os = "macos")]
fn there(app: &Path, home: &Path) -> Result<There, Why> {
    use crate::update_install::plist_value;
    if !home.exists() {
        return Ok(There::Room);
    }
    if plist_value(home, "CFBundleIdentifier") != plist_value(app, "CFBundleIdentifier") {
        return Err(Why::OtherApp);
    }
    let version = |p: &Path| plist_value(p, "CFBundleShortVersionString").unwrap_or_default();
    let (ours, theirs) = (version(app), version(home));
    Ok(if crate::updater::is_newer(&theirs, &ours) {
        There::Newer
    } else if ours == theirs {
        There::Room
    } else {
        There::Older
    })
}

/// What's opened once this Iris has quit, and what's thrown away then.
#[derive(Clone, PartialEq, Debug)]
struct Reopen {
    app: PathBuf,
    /// The Iris that was there before. It may be the very copy this one runs from, so it goes only
    /// once this one has.
    before: Option<PathBuf>,
    moved: bool,
}

/// Puts a copy of `app` at `home`: whole and checked beside it first, then in place by renaming, so
/// there's never half an app there. Anything that goes wrong leaves `home` as it was.
/// `quit`: closes the Iris running from `home`; `whole`: the copy is as it was signed.
#[cfg(target_os = "macos")]
fn place(app: &Path, home: &Path, quit: impl Fn() -> bool, whole: impl Fn(&Path) -> bool) -> Result<Reopen, Why> {
    if there(app, home)? == There::Newer {
        return Ok(Reopen { app: home.into(), before: None, moved: false });
    }
    let dir = home.parent().ok_or(Why::Failed)?;
    let of = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem => Why::NotAllowed,
        std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded => Why::NoRoom,
        _ => {
            crate::record::unexpected(&e);
            Why::Failed
        }
    };
    let me = std::process::id();
    let staged = dir.join(format!(".Iris-move-{me}.app"));
    let before = dir.join(format!(".Iris-before-{me}.app"));
    let _ = std::fs::remove_dir_all(&staged);
    std::fs::create_dir(&staged).map_err(of)?;
    let undo = |why: Why| {
        let _ = std::fs::remove_dir_all(&staged);
        why
    };
    // Without the mark macOS puts on downloads: this copy has been let in already, and with the
    // mark it would be asked about again and run from behind glass again.
    let copied = std::process::Command::new("/usr/bin/ditto").arg("--noqtn").arg(app).arg(&staged).output().map_err(|e| undo(of(e)))?;
    if !copied.status.success() {
        let said = String::from_utf8_lossy(&copied.stderr).into_owned();
        return Err(undo(if said.contains("No space left") { Why::NoRoom } else { Why::Failed }));
    }
    let _ = std::process::Command::new("/usr/bin/xattr").args(["-dr", "com.apple.quarantine"]).arg(&staged).output();
    if !whole(&staged) {
        return Err(undo(Why::Failed));
    }
    let replaces = home.exists();
    if replaces {
        if !quit() {
            return Err(undo(Why::StillOpen));
        }
        let _ = std::fs::remove_dir_all(&before);
        std::fs::rename(home, &before).map_err(|e| undo(of(e)))?;
    }
    if let Err(e) = std::fs::rename(&staged, home) {
        if replaces {
            let _ = std::fs::rename(&before, home);
        }
        return Err(undo(of(e)));
    }
    Ok(Reopen { app: home.into(), before: replaces.then_some(before), moved: true })
}

/// The copy is whole and as it was signed.
#[cfg(target_os = "macos")]
fn whole(app: &Path) -> bool {
    std::process::Command::new("/usr/bin/codesign").args(["--verify", "--deep", "--strict"]).arg(app).output().is_ok_and(|o| o.status.success())
}

/// Closes the Iris running from `home`, if one is: asked first, then told.
#[cfg(target_os = "macos")]
fn quit_running(home: &Path) -> bool {
    use objc2_app_kit::NSRunningApplication;
    use objc2_foundation::NSString;
    let running = || {
        let id = NSString::from_str(&crate::store::bundle_id());
        NSRunningApplication::runningApplicationsWithBundleIdentifier(&id)
            .into_iter()
            .filter(|a| a.processIdentifier() != std::process::id() as i32)
            .filter(|a| a.bundleURL().and_then(|u| u.path()).is_some_and(|p| Path::new(&p.to_string()) == home))
            .collect::<Vec<_>>()
    };
    for told in [false, true] {
        let left = running();
        if left.is_empty() {
            return true;
        }
        for a in &left {
            if told {
                let _ = std::process::Command::new("/bin/kill").arg(a.processIdentifier().to_string()).output();
            } else {
                a.terminate();
            }
        }
        for _ in 0..50 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            if running().is_empty() {
                return true;
            }
        }
    }
    false
}

/// Moves Iris in, off the main thread, then `done` hears whether Iris is about to reopen. It takes
/// `at_least` that long, so the picture of it finishes.
pub fn start(at_least: std::time::Duration, done: impl FnOnce(bool, &mut App) + 'static, cx: &mut App) {
    let Some(there) = stage().map(Stage::there) else { return };
    set(Stage::Moving(there));
    if made_up() {
        return crate::live::news("would move iris to applications");
    }
    #[cfg(target_os = "macos")]
    cx.spawn(async move |cx| {
        let timer = cx.background_executor().timer(at_least);
        let result = cx
            .background_executor()
            .spawn(async {
                let (Some(app), Some(home)) = (crate::updater::current_app_path(), home()) else { return Err(Why::Failed) };
                place(&app, &home, || quit_running(&home), whole)
            })
            .await;
        if result.as_ref().is_ok_and(|r| r.moved) {
            timer.await;
        }
        cx.update(|cx| {
            let ok = result.is_ok();
            match result {
                Ok(r) => REOPEN.with(|c| *c.borrow_mut() = Some(r)),
                Err(why) => stuck_at(there, why),
            }
            done(ok, cx);
        });
    })
    .detach();
    #[cfg(not(target_os = "macos"))]
    let _ = (at_least, done, cx);
}

/// Quits, and opens the copy in Applications once this one has gone: two at once would fight over
/// the shortcuts.
pub fn reopen(cx: &mut App) {
    let Some(r) = REOPEN.with(|c| c.borrow_mut().take()) else { return };
    let started = std::process::Command::new("/bin/zsh")
        .args(["-c", "nohup /bin/zsh -c \"$0\" iris-move \"$@\" >/dev/null 2>&1 &", REOPEN_SCRIPT])
        .arg(std::process::id().to_string())
        .arg(&r.app)
        .arg(r.before.as_deref().unwrap_or(Path::new("")))
        .arg(if r.moved { MOVED } else { "" })
        .current_dir("/")
        .status();
    if started.is_ok_and(|s| s.success()) {
        cx.quit();
    } else if let Some(there) = stage().map(Stage::there) {
        stuck_at(there, Why::Failed);
    }
}

fn stuck_at(there: There, why: Why) {
    use crate::record::{Line, MoveInWhy, say};
    say(Line::MoveIn(match why {
        Why::NotAllowed => MoveInWhy::NotAllowed,
        Why::NoRoom => MoveInWhy::NoRoom,
        Why::OtherApp => MoveInWhy::OtherApp,
        Why::StillOpen => MoveInWhy::StillOpen,
        Why::Failed => MoveInWhy::Failed,
    }));
    set(Stage::Stuck(there, why));
}

const REOPEN_SCRIPT: &str = r#"pid=$1; app=$2; before=$3; word=$4
for i in {1..250}; do kill -0 "$pid" 2>/dev/null || break; sleep 0.1; done
[[ "$before" == */.Iris-before-*.app ]] && rm -rf "$before"
for try in 1 2 3 4; do
  if [[ -n "$word" ]]; then open "$app" --args "$word" && exit 0; else open "$app" && exit 0; fi
  sleep 1
done"#;

/// This Iris was opened by the one that just moved it here.
pub fn just_moved() -> bool {
    std::env::args().any(|a| a == MOVED)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_iris_in_its_download_is_asked_to_move() {
        let p = Path::new;
        assert!(is_loose(p("/private/var/folders/pq/x/T/AppTranslocation/300BEA19/d/Iris.app"), true));
        // A disk image that came without the download mark runs from where it's mounted.
        assert!(is_loose(p("/Volumes/Iris/Iris.app"), true));
        // Kept on a drive of theirs, in a folder of theirs, or built here: that's their choice.
        for app in ["/Volumes/Samsung T7/Iris.app", "/Applications/Iris.app", "/Users/lena/Applications/Iris.app", "/Users/lena/Downloads/Iris.app", "/Users/lena/iris/build/Iris.app"] {
            assert!(!is_loose(p(app), false), "{app}");
        }
        // A bare program (tests, `/verify`) isn't an app anyone can move.
        assert!(!is_loose(p("/Volumes/Iris/verify"), true));
        assert!(stage().is_none() && !loose());
    }

    /// Until it has moved, setup isn't done, whoever it is; and only then can it be put off.
    #[test]
    fn the_move_comes_before_everything_else() {
        use crate::setup::{Act, Facts, Progress, band_says, states};
        let state = |id: &str| states().into_iter().find(|s| s.id == id).unwrap();
        let ready = Facts { trusted: true, model_on_disk: true, finished_before: true, ..state("0-hello").facts };
        assert!(Progress(ready.clone()).is_complete());
        assert!(!Progress(Facts { move_in: Some(Stage::Asking(There::Room)), ..ready }).is_complete());

        assert!(band_says(&state("0-move")).is_none() && band_says(&state("0-move-moving")).is_none());
        for id in ["not-allowed", "no-room", "other-app", "still-open", "failed"] {
            let b = band_says(&state(&format!("0-move-{id}"))).unwrap();
            assert_eq!((b.primary.act, b.links[0].act.clone(), b.links.len()), (Act::MoveIn, Act::NotNow, 1), "{id}");
        }

        assert!(pretend("download-older") && stage() == Some(Stage::Asking(There::Older)));
        not_now();
        assert!(stage().is_none() && loose(), "put off, and still where it can't update itself");
        ask_again();
        assert!(stage().is_some());
        pretend("download-off");
        assert!(!pretend("download-somewhere"));
    }

    #[cfg(target_os = "macos")]
    mod moving {
        use super::*;
        use std::os::unix::fs::PermissionsExt;

        struct Box_(PathBuf);
        impl Drop for Box_ {
            fn drop(&mut self) {
                let _ = std::fs::set_permissions(self.0.join("Applications"), std::fs::Permissions::from_mode(0o755));
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        impl Box_ {
            /// A disk with Iris 0.14.0 on it, and an empty Applications.
            fn new(name: &str) -> Box_ {
                let root = std::env::temp_dir().join(format!("iris-move-in-{name}-{}", std::process::id()));
                let _ = std::fs::remove_dir_all(&root);
                std::fs::create_dir_all(root.join("Applications")).unwrap();
                let b = Box_(root);
                b.app("disk", "local.iris.app", "0.14.0");
                b
            }
            fn app(&self, dir: &str, id: &str, version: &str) -> PathBuf {
                let app = self.0.join(dir).join("Iris.app");
                std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
                std::fs::write(app.join("Contents/MacOS/Iris"), version).unwrap();
                std::fs::write(
                    app.join("Contents/Info.plist"),
                    format!("<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>CFBundleIdentifier</key><string>{id}</string><key>CFBundleShortVersionString</key><string>{version}</string></dict></plist>"),
                )
                .unwrap();
                app
            }
            fn from(&self) -> PathBuf {
                self.0.join("disk/Iris.app")
            }
            fn home(&self) -> PathBuf {
                self.0.join("Applications/Iris.app")
            }
            /// The version of the Iris in Applications.
            fn has(&self) -> Option<String> {
                std::fs::read_to_string(self.home().join("Contents/MacOS/Iris")).ok()
            }
            fn names(&self) -> Vec<String> {
                let mut n: Vec<String> = std::fs::read_dir(self.0.join("Applications")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
                n.sort();
                n
            }
        }

        #[test]
        fn iris_moves_into_an_empty_applications_without_the_download_mark() {
            let b = Box_::new("empty");
            let mark = |p: &Path| std::process::Command::new("/usr/bin/xattr").arg("-r").arg(p).output().map(|o| String::from_utf8_lossy(&o.stdout).contains("com.apple.quarantine")).unwrap();
            std::process::Command::new("/usr/bin/xattr").args(["-w", "com.apple.quarantine", "0083;0;Safari;"]).arg(b.from().join("Contents/MacOS/Iris")).status().unwrap();
            std::process::Command::new("/usr/bin/xattr").args(["-w", "com.apple.quarantine", "0083;0;Safari;"]).arg(b.from()).status().unwrap();
            assert!(mark(&b.from()));
            let r = place(&b.from(), &b.home(), || panic!("nothing to quit"), |_| true).unwrap();
            assert_eq!(r, Reopen { app: b.home(), before: None, moved: true });
            assert_eq!(b.has().as_deref(), Some("0.14.0"));
            assert!(!mark(&b.home()));
            assert_eq!(b.names(), ["Iris.app"], "nothing else is left there");
        }

        #[test]
        fn an_older_iris_gives_way_and_a_newer_one_stays() {
            let b = Box_::new("older");
            b.app("Applications", "local.iris.app", "0.13.0");
            assert_eq!(there(&b.from(), &b.home()), Ok(There::Older));
            let quit = Cell::new(false);
            let r = place(&b.from(), &b.home(), || { quit.set(true); true }, |_| true).unwrap();
            assert!(quit.get(), "the one that's running is closed first");
            assert_eq!(b.has().as_deref(), Some("0.14.0"));
            // Kept until this Iris has quit, since it may be running from it.
            let before = r.before.unwrap();
            assert_eq!(std::fs::read_to_string(before.join("Contents/MacOS/Iris")).unwrap(), "0.13.0");
            assert!(before.file_name().unwrap().to_str().unwrap().starts_with(".Iris-before-"));

            // The same version again: that copy may be one macOS holds back.
            assert_eq!(there(&b.from(), &b.home()), Ok(There::Room));
            assert!(place(&b.from(), &b.home(), || true, |_| true).unwrap().moved);

            b.app("Applications", "local.iris.app", "0.15.0");
            let r = place(&b.from(), &b.home(), || panic!("left alone"), |_| true).unwrap();
            assert_eq!(r, Reopen { app: b.home(), before: None, moved: false });
            assert_eq!(b.has().as_deref(), Some("0.15.0"));
        }

        #[test]
        fn whatever_goes_wrong_applications_stays_as_it_was() {
            let b = Box_::new("wrong");
            // Another company's Iris.
            b.app("Applications", "com.example.iris", "9.9");
            assert_eq!(place(&b.from(), &b.home(), || true, |_| true), Err(Why::OtherApp));
            assert_eq!(b.has().as_deref(), Some("9.9"));
            std::fs::remove_dir_all(b.home()).unwrap();

            b.app("Applications", "local.iris.app", "0.13.0");
            assert_eq!(place(&b.from(), &b.home(), || false, |_| true), Err(Why::StillOpen));
            assert_eq!(place(&b.from(), &b.home(), || true, |_| false), Err(Why::Failed), "a copy that isn't whole");
            assert_eq!((b.has().as_deref(), b.names()), (Some("0.13.0"), vec!["Iris.app".to_string()]));

            // An account that can't change Applications.
            let dir = b.0.join("Applications");
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
            assert_eq!(place(&b.from(), &b.home(), || true, |_| true), Err(Why::NotAllowed));
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert_eq!((b.has().as_deref(), b.names()), (Some("0.13.0"), vec!["Iris.app".to_string()]));
        }
    }
}
