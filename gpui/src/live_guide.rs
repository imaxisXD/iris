//! The note that goes along to System Settings on a Mac that asks app by app (`app_access`): what
//! to press, on a slip beside System Settings' window. It never takes the keyboard or the front,
//! follows the window as it's moved, steps aside while another app is in front, and goes for good
//! when there's nothing left to press, System Settings is closed or goes to another page for Iris,
//! setup is closed, or Hide.
//!
//! Under test System Settings is never opened: a made-up window on the test display stands in.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::*;

use crate::app_access::{self, Help};
use crate::live::news;
use crate::setup::allow_apps::{NOTE_ROOM, note, note_size, note_spoken};
use crate::textbridge::under_test;

struct GuideView {
    help: Help,
    /// Which way System Settings is: -1 to the left, 1 to the right.
    look: f64,
    born: Instant,
    leaving: Option<Instant>,
    anim: Rc<RefCell<crate::interact::Anim>>,
}

impl Render for GuideView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::riso::let_go_of_last_frame(window);
        let alpha = crate::notes_live::fade_alpha(self.born, self.leaving, window);
        let (anim, scale) = (self.anim.clone(), window.scale_factor());
        let clock = (!crate::live_slip::reduce_motion()).then(|| self.born.elapsed().as_secs_f64());
        let hide = crate::interact::act(|_, cx| {
            news("guide: hidden");
            stop(cx);
        });
        let paper = crate::interact::build(&anim, crate::live_slip::reduce_motion(), window, cx, || note(&self.help, self.look, clock, hide, scale));
        div().size_full().opacity(alpha).child(div().id("guide").role(Role::Group).aria_label(note_spoken(&self.help)).child(paper))
    }
}

thread_local! {
    /// What's being helped with, while it is.
    static HELP: RefCell<Option<Help>> = const { RefCell::new(None) };
    /// Raised by every start and stop: an older watch ends.
    static ROUND: Cell<u64> = const { Cell::new(0) };
    static SHOWN: RefCell<Option<WindowHandle<GuideView>>> = const { RefCell::new(None) };
    static OPENING: crate::winopen::Slot = const { crate::winopen::Slot::new() };
}

/// Opens System Settings where Iris is allowed, and brings the note along.
pub fn open(help: Help, cx: &mut App) {
    crate::controls::open_url(app_access::mac::LINK);
    hide(cx);
    HELP.with(|h| *h.borrow_mut() = Some(help));
    let round = ROUND.get() + 1;
    ROUND.set(round);
    cx.spawn(async move |cx| watch(round, cx).await).detach();
}

/// Says something else, if the note is out.
pub fn change(help: Help, cx: &mut App) {
    if HELP.with(|h| h.borrow().is_none()) {
        return;
    }
    HELP.with(|h| *h.borrow_mut() = Some(help));
    // It opens again at its new size on the next look.
    hide(cx);
}

/// Iris was let in.
pub fn allowed(cx: &mut App) {
    let Some(help) = HELP.with(|h| h.borrow().clone()) else { return };
    match help.clone().once_allowed(app_access::only_some()) {
        None => {
            news("guide: done");
            stop(cx);
        }
        Some(left) if left != help => change(left, cx),
        Some(_) => {}
    }
}

/// Iris is sending the person to another page of System Settings, where these steps would be wrong
/// (the next look puts the note away).
pub fn put_away() {
    HELP.with(|h| *h.borrow_mut() = None);
}

/// Setup's window closed: its note ends with it (the next look puts it away).
pub fn setup_closed() {
    HELP.with(|h| {
        let mut h = h.borrow_mut();
        if h.as_ref().is_some_and(|h| h.app().is_none()) {
            *h = None;
        }
    });
}

fn stop(cx: &mut App) {
    HELP.with(|h| *h.borrow_mut() = None);
    ROUND.set(ROUND.get() + 1);
    hide(cx);
}

fn hide(cx: &mut App) {
    OPENING.with(crate::winopen::Slot::cancel);
    if let Some(h) = SHOWN.with(|s| s.borrow_mut().take()) {
        crate::notes_live::fade_out(h, |v| v.leaving = Some(Instant::now()), cx);
    }
}

/// Follows System Settings until there's nothing to help with.
async fn watch(round: u64, cx: &mut AsyncApp) {
    // How long System Settings may take to open, and to come back after its window goes (it
    // closes and opens one while it finds the page).
    const TO_OPEN: Duration = Duration::from_secs(20);
    const TO_RETURN: Duration = Duration::from_secs(3);
    let (mut last_seen, mut seen) = (Instant::now(), false);
    let mut at: Option<Windows> = None;
    let mut moved = Instant::now();
    loop {
        let next = cx.update(|cx| {
            if ROUND.get() != round {
                return None;
            }
            let Some(help) = HELP.with(|h| h.borrow().clone()) else {
                stop(cx);
                return None;
            };
            let Some(windows) = settings_windows() else {
                if last_seen.elapsed() > if seen { TO_RETURN } else { TO_OPEN } {
                    news("guide: System Settings closed");
                    stop(cx);
                    return None;
                }
                hide(cx);
                at = None;
                return Some((None, 250));
            };
            (last_seen, seen) = (Instant::now(), true);
            if !settings_in_front() {
                hide(cx);
                at = None;
                return Some((None, 250));
            }
            let shown = SHOWN.with(|s| *s.borrow());
            let mut go = None;
            if at.as_ref() != Some(&windows) || shown.is_none() {
                if at.as_ref().is_some_and(|a| *a != windows) {
                    moved = Instant::now();
                }
                let place = place(&help, &windows);
                at = Some(windows);
                // A box of System Settings' is open where it would stand.
                let Some(place) = place else {
                    hide(cx);
                    return Some((None, 250));
                };
                match shown {
                    Some(h) => go = Some((h, place)),
                    None if !OPENING.with(crate::winopen::Slot::waiting) => show(help, place, cx),
                    None => {}
                }
            }
            // Closely while it's being dragged, else a look now and then.
            Some((go, if moved.elapsed() < Duration::from_millis(800) && seen { 33 } else { 250 }))
        });
        let Some((go, wait)) = next else { return };
        if let Some((h, (origin, look))) = go {
            move_to(h, origin, look, cx);
        }
        cx.background_executor().timer(Duration::from_millis(wait)).await;
    }
}

/// Where the note's window goes for System Settings' windows, and which way its bud looks.
fn place(help: &Help, (window, boxes): &Windows) -> Option<((f64, f64), f64)> {
    let (w, h) = note_size(help);
    let [l, top, r, b] = NOTE_ROOM.map(f64::from);
    let screen = match crate::test_display() {
        Some((x, y)) if under_test() => [x, y, 1920.0, 1080.0],
        _ => crate::visible_frame_at(window[0] + window[2] / 2.0, window[1] + window[3] / 2.0),
    };
    // The bud stands out of the paper's left side, so its room counts as the note's.
    let (x, y) = app_access::beside(*window, boxes, (w as f64 + l + r - 24.0, h as f64 + top + b), screen)?;
    Some(((x, y), if x > window[0] + window[2] / 2.0 { -1.0 } else { 1.0 }))
}

fn show(help: Help, ((x, y), look): ((f64, f64), f64), cx: &mut App) {
    let (w, h) = note_size(&help);
    let [l, top, r, b] = NOTE_ROOM;
    let options = crate::notes_live::popup_options(point(px(x as f32), px(y as f32)), size(px(l + w + r), px(top + h + b)));
    news(&format!("guide {}", note_spoken(&help)));
    let build = move |window: &mut Window, cx: &mut App| {
        crate::no_system_shadow(window);
        cx.new(|cx: &mut Context<GuideView>| {
            // The picture on it plays round; the others hold still.
            if help.app().is_some() && !crate::live_slip::reduce_motion() {
                cx.spawn(async move |this, cx| loop {
                    cx.background_executor().timer(Duration::from_millis(40)).await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        return;
                    }
                }).detach();
            }
            GuideView { help, look, born: Instant::now(), leaving: None, anim: Default::default() }
        })
    };
    crate::winopen::open(cx, Some(&OPENING), options, build, |h, _| SHOWN.with(|s| *s.borrow_mut() = Some(h)));
}

/// Moves the note's window, outside GPUI's hold on it (the Mac calls back while it moves).
fn move_to(handle: WindowHandle<GuideView>, (x, y): (f64, f64), look: f64, cx: &mut AsyncApp) {
    #[cfg(target_os = "macos")]
    {
        use objc2::msg_send;
        use objc2::rc::Retained;
        use objc2::runtime::AnyObject;
        let found = cx.update(|cx| {
            handle.update(cx, |v, window, cx| {
                if v.look != look {
                    v.look = look;
                    cx.notify();
                }
                crate::ns_window(window).and_then(|w| unsafe { Retained::<AnyObject>::retain(w) })
            }).ok().flatten().zip(crate::primary_screen_height())
        });
        let Some((window, tall)) = found else { return };
        // Cocoa counts up from the main screen's foot.
        let _: () = unsafe { msg_send![&*window, setFrameTopLeftPoint: objc2_foundation::NSPoint::new(x, tall - y)] };
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (handle, x, y, look, cx);
}

/// System Settings' window, and the boxes it has open over it (its app picker is one).
type Windows = ([f64; 4], Vec<[f64; 4]>);

/// Where they are, in points from the top left of the main screen.
fn settings_windows() -> Option<Windows> {
    if under_test() {
        return crate::test_display().map(|(x, y)| ([x + 1040.0, y + 60.0, 420.0, 600.0], vec![]));
    }
    #[cfg(target_os = "macos")]
    return {
        let pid = settings_app()?.processIdentifier();
        let mut all: Vec<_> = crate::host_level::on_screen().into_iter()
            .filter(|w| w.owner == pid && w.alpha > 0.0 && w.bounds[2] > 300.0 && w.bounds[3] > 200.0)
            .collect();
        // The picker floats above the ordinary windows, and can be the bigger one.
        let main = (0..all.len()).filter(|&i| all[i].layer == 0)
            .max_by(|&a, &b| (all[a].bounds[2] * all[a].bounds[3]).total_cmp(&(all[b].bounds[2] * all[b].bounds[3])))?;
        let window = all.remove(main).bounds;
        Some((window, all.into_iter().map(|w| w.bounds).collect()))
    };
    #[cfg(not(target_os = "macos"))]
    None
}

#[cfg(target_os = "macos")]
fn settings_app() -> Option<objc2::rc::Retained<objc2_app_kit::NSRunningApplication>> {
    let id = objc2_foundation::NSString::from_str(app_access::mac::SETTINGS_BUNDLE);
    objc2_app_kit::NSRunningApplication::runningApplicationsWithBundleIdentifier(&id).firstObject()
}

/// System Settings is what the person is looking at: it's in front, or a question of the Mac's own
/// (a password, a warning) is, which is no ordinary app. Not while Iris itself is.
fn settings_in_front() -> bool {
    if under_test() {
        return true;
    }
    #[cfg(target_os = "macos")]
    return {
        use objc2_app_kit::{NSApplicationActivationPolicy, NSWorkspace};
        NSWorkspace::sharedWorkspace().frontmostApplication().is_none_or(|front| {
            let pid = front.processIdentifier();
            pid != std::process::id() as i32
                && (settings_app().is_some_and(|s| s.processIdentifier() == pid) || front.activationPolicy() != NSApplicationActivationPolicy::Regular)
        })
    };
    #[cfg(not(target_os = "macos"))]
    false
}
