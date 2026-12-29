//! Replace: the answer pasted over the text Iris read (`TextBridge.paste`, `Paste.replace`).
//!
//! The person's clipboard is kept first; the answer goes on it marked transient (clipboard
//! managers skip it); the app the text came from comes back to the front; once it has the
//! keyboard, ⌘A (for a whole box) and ⌘V; and 450 ms later the clipboard is put back, unless
//! something else wrote to it meanwhile. A box with bold, links or lists in it keeps them: the
//! answer's changes are made in the box's own copy of its text (`rich.rs`), and that's what is
//! pasted, still in one go. If the app never takes the keyboard back (it quit, or
//! something else came forward), nothing is pasted and the answer stays on the clipboard, so it
//! never lands in another app. On Windows a whole box is read back after the keys: an app that
//! finds the clipboard open in another program when it goes to read it pastes nothing and never
//! tries again, so a box seen untouched is pasted into once more (`see_it_land`). And nothing is
//! pasted over a whole box there before it's sure everything in it is selected (`whole_box`). Under test,
//! the last step is done through Accessibility instead, never touching the clipboard or the
//! keyboard (`TextBridge.writeForVerify`).

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::time::Duration;

use gpui::*;

use crate::live::news;
use crate::record::{AppName, Doing, Job, Line, ReplaceWhy, Told};
use crate::still_same;
use crate::textbridge::{self, Captured, Clipboard, Scope};

type ClipboardJob = Box<dyn FnOnce(&mut App)>;

thread_local! {
    /// Whether a Replace or a Copy has the clipboard (Swift's `lastReplace`).
    static BUSY: Cell<bool> = const { Cell::new(false) };
    static QUEUED: RefCell<VecDeque<ClipboardJob>> = const { RefCell::new(VecDeque::new()) };
}

/// Replaces and Copies one at a time, in the order they were asked for. A Copy can take seconds on Windows
/// (`live::put_on_clipboard_then`): the last one pressed has to be what's on the clipboard in the end, and
/// an older one mustn't land between a Replace's words and its paste. `job` calls `done` when it's over.
pub fn in_turn(cx: &mut App, job: impl FnOnce(&mut App) + 'static) {
    if BUSY.with(|b| b.replace(true)) {
        QUEUED.with(|q| q.borrow_mut().push_back(Box::new(job)));
    } else {
        job(cx);
    }
}

/// The clipboard is free for the next one.
pub fn done(cx: &mut App) {
    if let Some(next) = QUEUED.with(|q| q.borrow_mut().pop_front()) {
        next(cx);
    } else {
        BUSY.with(|b| b.set(false));
    }
}

/// Where an answer ended up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Went {
    Pasted,
    /// Not into the text: it's on the clipboard, for the person to paste.
    Copied(ReplaceWhy),
    /// Not even there.
    Nowhere(Told),
}

/// Who asks for the paste, which says who has the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    /// It never took the keyboard: an app that hasn't got it is left alone.
    QuickFix,
    /// The panel had it, so the app gets it back first. `keys_taken`: something else (Spotlight, Raycast)
    /// took it from the panel while it was open.
    Panel { keys_taken: bool },
}

impl Asked {
    fn bring_back(self) -> bool {
        self != Asked::QuickFix
    }

    fn taken(self) -> bool {
        self == Asked::Panel { keys_taken: true }
    }

    /// The panel had the keyboard to itself until Replace, and has just let go of it: nobody else can have
    /// it, though the Mac may go on naming the app before for a moment.
    fn surely_free(self) -> bool {
        self == Asked::Panel { keys_taken: false }
    }
}

/// Pastes `text` over what `captured` read. `then` hears where it ended up.
pub fn replace_then(captured: Captured, text: String, from: Asked, cx: &mut App, then: impl FnOnce(Went, &mut App) + 'static) {
    let job = Replacing { job: Job::start(Doing::Replace), app: AppName::of(captured.app_name.as_deref()) };
    // Iris's own box (setup's practice box): written directly, an edit of its own.
    if captured.own {
        let ok = crate::live_setup::write_practice(&text, cx);
        news(if ok { "replaced practice box" } else { "replace failed" });
        if ok { job.pasted(true, cx, then) } else { copy_instead(text, job, ReplaceWhy::BoxRefused, cx, then) }
        return;
    }
    if textbridge::under_test() {
        let kept_out = textbridge::shut_out(captured.pid);
        let newer = if from.bring_back() { still_same::why_not(captured.scope, &captured.text, false, || textbridge::now_in(&captured), |_| {}) } else { None };
        let ok = !kept_out && newer.is_none() && textbridge::write_for_test(&captured, &text);
        news(&if ok { format!("replaced {}", if captured.scope == Scope::WholeField { "box" } else { "selection" }) } else { "replace failed".into() });
        let why = if kept_out { ReplaceWhy::KeptOut } else { newer.unwrap_or(ReplaceWhy::BoxRefused) };
        if ok { job.pasted(true, cx, then) } else { copy_instead(text, job, why, cx, then) }
        return;
    }
    in_turn(cx, move |cx| start_replace(captured, text, from, job, cx, then));
}

/// A Replace on its way, for the record: how it ended, and in which app when it didn't work.
struct Replacing {
    job: Job,
    app: Option<AppName>,
}

impl Replacing {
    /// `seen`: Iris saw the box change.
    fn pasted(self, seen: bool, cx: &mut App, then: impl FnOnce(Went, &mut App)) {
        let ms = self.job.ms();
        self.job.end(Line::Replaced { ms, seen });
        then(Went::Pasted, cx);
    }

    fn not_pasted(self, why: ReplaceWhy, copied: bool, cx: &mut App, then: impl FnOnce(Went, &mut App)) {
        let told = self.job.end(Line::NotReplaced { why, app: self.app, copied });
        then(if copied { Went::Copied(why) } else { Went::Nowhere(told) }, cx);
    }
}

/// The box is gone: the answer goes on the clipboard, for the person to paste.
fn copy_instead(text: String, job: Replacing, why: ReplaceWhy, cx: &mut App, then: impl FnOnce(Went, &mut App) + 'static) {
    crate::live::put_on_clipboard_then(text, cx, move |landed, cx| job.not_pasted(why, landed.is_ok(), cx, then));
}

/// Adaptive polling steps while waiting for the target app to regain keyboard focus (~600 ms max).
const FOCUS_POLL_MS: [u64; 27] = [
    5, 5, 10, 15, 25, 25, 25, 25, 25, 25, 25, 25, 25, 25, 25, 25, 25, 25, 25, 25, 25, 25, 25, 25, 25, 25, 25,
];

/// What a look at the box says once the paste keys have gone out (Windows).
#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, PartialEq)]
enum AfterPaste {
    /// It changed, or it can't be told: taken as pasted, as it always was.
    Landed,
    /// Still exactly what Iris read: Ctrl+A and Ctrl+V once more.
    SendAgain,
    /// Still untouched after the second paste, or the clipboard is no longer Iris's to paste:
    /// the answer stays on the clipboard and the person is told.
    GaveUp,
}

/// `untouched`: at the end of the wait the box still had the keyboard and exactly the text
/// Iris read.
#[cfg(any(windows, test))]
fn after_paste(untouched: bool, clipboard_ours: bool, sent_again: bool) -> AfterPaste {
    if !untouched {
        AfterPaste::Landed
    } else if sent_again || !clipboard_ours {
        AfterPaste::GaveUp
    } else {
        AfterPaste::SendAgain
    }
}

/// Whether a paste can be seen landing at all: only a whole box (pasting over a selection
/// twice would write the answer twice), and only when the answer isn't what the box already
/// holds (a box that looks untouched would say nothing).
#[cfg(any(target_os = "macos", windows, test))]
fn can_see_it_land(whole: bool, read: &str, answer: &str) -> bool {
    let plain = |t: &str| t.replace("\r\n", "\n").replace('\r', "\n").trim_end().to_string();
    whole && plain(read) != plain(answer)
}

/// How long the box is given to show the paste, in looks (250 ms). Notepad shows it within
/// 20 ms of the keys on a 2-core, 4 GB PC (long and many-line drafts too), and within 85 ms
/// with one of those two cores kept busy; a box still untouched after this is a paste that
/// missed. It also keeps the second Ctrl+V clear of Windows' clipboard history, which opens
/// the clipboard 199 to 223 ms after every change (measured): a paste that met it there
/// would miss as the first did.
#[cfg(windows)]
const FIRST_LOOKS_MS: [u64; 9] = [10, 10, 15, 20, 25, 35, 45, 40, 50];
/// The same after the second paste, longer (400 ms): nothing more is tried after it, and saying
/// "copied" over an answer that did land would be worse than a slow "replaced".
#[cfg(windows)]
const SECOND_LOOKS_MS: [u64; 10] = [10, 10, 15, 20, 25, 35, 45, 60, 80, 100];
/// A box that can't be read (an app just back in front settles its focus a moment later) is
/// looked at this many times in a row, then taken as pasted: an app Iris can never read back
/// shouldn't wait out every look before it hears "replaced".
#[cfg(windows)]
const UNREADABLE_LOOKS: usize = 4;

/// How long the box is given to show the paste, in looks (350 ms), and how much longer when that's all
/// that can be done (850 ms).
#[cfg(target_os = "macos")]
const LANDS_MS: [u64; 7] = [15, 20, 30, 45, 60, 80, 100];
#[cfg(target_os = "macos")]
const LANDS_LATE_MS: [u64; 6] = [100, 150, 150, 150, 150, 150];

/// Mac, after a paste that may not have landed: false when the box still holds exactly what
/// Iris read, all the looks long. One with the box's formatting in it is such a paste: an app that knows
/// its own copy by some mark, and pastes what it remembers in place of what's on the clipboard,
/// would leave the person with nothing fixed.
#[cfg(target_os = "macos")]
fn saw_it_land(captured: &Captured, looks_ms: &[u64]) -> bool {
    looks_ms.iter().any(|&ms| {
        std::thread::sleep(Duration::from_millis(ms));
        textbridge::current_text(captured).map(textbridge::clean).as_deref() != Some(captured.text.as_str())
    })
}

/// Windows, after the paste keys: watches the box Iris read take the answer, and pastes once
/// more when it's seen untouched.
///
/// `text`: the answer. What was pasted may have had the box's formatting in it: an app that turned
/// that down gets the words alone the second time.
///
/// Whether it was seen to change, or why nothing got there.
#[cfg(windows)]
fn see_it_land(captured: &Captured, ours: &mut isize, text: &str) -> Result<bool, ReplaceWhy> {
    use textbridge::PasteLook;
    let mut sent_again = false;
    loop {
        let keys = std::time::Instant::now();
        let looks: &[u64] = if sent_again { &SECOND_LOOKS_MS } else { &FIRST_LOOKS_MS };
        let mut seen = PasteLook::Unknown;
        let mut unreadable = 0;
        for &ms in looks {
            std::thread::sleep(Duration::from_millis(ms));
            seen = textbridge::look_after_paste(captured);
            match seen {
                PasteLook::Changed => break,
                PasteLook::Untouched => unreadable = 0,
                PasteLook::Unknown => {
                    unreadable += 1;
                    if unreadable == UNREADABLE_LOOKS {
                        break;
                    }
                }
            }
        }
        let waited = keys.elapsed().as_millis();
        let again = if sent_again { " (pasted again)" } else { "" };
        match after_paste(seen == PasteLook::Untouched, textbridge::clipboard_count() == *ours, sent_again) {
            AfterPaste::Landed => {
                let saw = if seen == PasteLook::Changed { "changed" } else { "not readable" };
                news(&format!("paste: box {saw} after {waited} ms{again}"));
                return Ok(seen == PasteLook::Changed);
            }
            AfterPaste::GaveUp => {
                news(&format!("paste: box untouched after {waited} ms{again}; giving up"));
                return Err(ReplaceWhy::Untouched);
            }
            AfterPaste::SendAgain => {
                news(&format!("paste: box untouched after {waited} ms; pasting again"));
                if let Err(why) = paste_again(captured, text, ours) {
                    news(&format!("paste: not pasted again: {why:?}"));
                    return Err(why);
                }
                sent_again = true;
            }
        }
    }
}

/// Windows: Ctrl+A and Ctrl+V once more, as sure as the first time that everything is selected. `text`
/// goes on the clipboard again, which finding that out may have taken.
#[cfg(windows)]
fn paste_again(captured: &Captured, text: &str, ours: &mut isize) -> Result<(), ReplaceWhy> {
    let there = || textbridge::has_keyboard(captured.pid);
    if !there() {
        return Err(ReplaceWhy::LostFocus);
    }
    if !crate::whole_box::all_again(&textbridge::BoxOf(captured)) {
        return Err(ReplaceWhy::NotSelected);
    }
    *ours = textbridge::put_on_clipboard(text, true).ok_or(ReplaceWhy::ClipboardHeld)?;
    if textbridge::paste(there) { Ok(()) } else { Err(ReplaceWhy::LostFocus) }
}

/// The keyboard given back to the app when something else took it from the panel.
///
/// A window like Spotlight's has the keyboard without its app being the active one. A click on the panel
/// takes it from there, and when the panel lets go the Mac gives it to nobody: the app is the active one
/// already, so asking for it again does nothing, and ⌘V goes nowhere (macOS 27.3, measured). Going over to
/// Iris and straight back is a real change of app, and gives it to the box again.
#[cfg(any(target_os = "macos", test))]
trait HandBack {
    /// Whether the Mac names the app as the one with the keyboard.
    async fn named(&self) -> bool;
    fn iris_forward(&self);
    fn iris_active(&self) -> bool;
    fn app_forward(&self);
    fn app_active(&self) -> bool;
    fn app_running(&self) -> bool;
    /// It's over, however it went: Iris isn't to be left the active app.
    fn iris_has_passed(&self);
    async fn wait(&self, ms: u64);
}

/// How long each way over may take, in looks 5 ms apart: 5 to 30 ms as a rule, 150 now and then.
#[cfg(any(target_os = "macos", test))]
const OVER_LOOKS: usize = 100;

/// Whether the app has the keyboard again. False: nothing may be pasted.
#[cfg(any(target_os = "macos", test))]
async fn hand_back(mac: &impl HandBack) -> bool {
    // Whatever took it has gone by itself, or the person went back to the app: nothing to do. The Mac
    // takes a moment to name it. (Chrome and apps built like it are often never named, and go over.)
    for _ in 0..8 {
        if mac.named().await {
            return true;
        }
        mac.wait(10).await;
    }
    // Each way is waited for by Iris's own word: the Mac says it has changed apps before it has, and going
    // back too soon left the keyboard with nobody 3 times in 10.
    if !mac.app_running() {
        return false;
    }
    mac.iris_forward();
    let over = until(mac, || mac.iris_active()).await;
    // Also when it never got there: it may yet, with nobody waiting for it.
    mac.app_forward();
    let there = || !mac.iris_active() && mac.app_active();
    until(mac, || there() || !mac.app_running()).await;
    if there() {
        mac.wait(30).await;
    }
    mac.iris_has_passed();
    over && there()
}

#[cfg(any(target_os = "macos", test))]
async fn until(mac: &impl HandBack, there: impl Fn() -> bool) -> bool {
    for _ in 0..OVER_LOOKS {
        if there() {
            return true;
        }
        mac.wait(5).await;
    }
    false
}

/// The Mac itself, for the app `pid`.
#[cfg(target_os = "macos")]
struct TheMac<'a> {
    pid: i32,
    cx: &'a AsyncApp,
}

#[cfg(target_os = "macos")]
impl HandBack for TheMac<'_> {
    async fn named(&self) -> bool {
        let pid = self.pid;
        self.cx.background_executor().spawn(async move { textbridge::is_named(pid) }).await
    }
    fn iris_forward(&self) {
        textbridge::iris_forward();
    }
    fn iris_active(&self) -> bool {
        textbridge::iris_active()
    }
    fn app_forward(&self) {
        textbridge::iris_gives_way_to(self.pid);
    }
    fn app_active(&self) -> bool {
        textbridge::is_active(self.pid)
    }
    fn app_running(&self) -> bool {
        textbridge::is_running(self.pid)
    }
    fn iris_has_passed(&self) {
        textbridge::iris_has_passed();
    }
    async fn wait(&self, ms: u64) {
        self.cx.background_executor().timer(Duration::from_millis(ms)).await;
    }
}

fn start_replace(captured: Captured, text: String, from: Asked, job: Replacing, cx: &mut App, then: impl FnOnce(Went, &mut App) + 'static) {
    let pid = captured.pid;
    let whole = captured.scope == Scope::WholeField;
    // From Iris's own Settings: the panel isn't told there when a window like Spotlight's takes the keyboard.
    let own = pid == std::process::id() as i32;
    let surely_free = from.surely_free() && !own;
    cx.spawn(async move |cx| {
        // The clipboard kept from a new press of a shortcut before the going over, which takes a moment.
        let borrow = if from.taken() { Some(cx.background_executor().spawn(async { textbridge::begin_replace_borrow() }).await) } else { None };
        // Here, because only the main thread may change which app is active. Text from Iris's own Settings
        // has no other app to go back to.
        #[cfg(target_os = "macos")]
        let handed_back = !from.taken() || own || {
            let back = hand_back(&TheMac { pid, cx: &*cx }).await;
            news(&format!("paste: something else had the keyboard; given back: {back}"));
            back
        };
        #[cfg(not(target_os = "macos"))]
        let handed_back = true;
        // Run ALL blocking clipboard, activation, focus polling, and synthetic paste work off
        // the GPUI main thread so promised/rich clipboard formats, Windows `OpenClipboard` waits,
        // and macOS `AXFocusedApplication` checks never stall the UI thread or wilting animation.
        let prep = cx
            .background_executor()
            .spawn(async move {
                // Everything in the box selected, by Iris, and where the caret stood before that.
                let everything = std::cell::Cell::new(None);
                let pasted = std::cell::Cell::new(false);
                let captured = &captured;
                let done = (|| {
                    let leave = |text: &str| textbridge::put_on_clipboard(text, false).is_some();
                    let borrow = borrow.unwrap_or_else(textbridge::begin_replace_borrow);
                    // The answer stays on the clipboard, for the person to paste.
                    if textbridge::shut_out(pid) {
                        return Err((borrow, false, (ReplaceWhy::KeptOut, "paste: the Mac keeps Iris out of this app now"), leave(&text)));
                    }
                    let saved = Clipboard::take();
                    // The answer didn't get there, and Windows may have emptied the clipboard on the way:
                    // what the person had copied goes back.
                    let nowhere = || {
                        if textbridge::clipboard_is_empty() {
                            saved.restore();
                        }
                        false
                    };
                    // By then the app's own copy may be there instead, all of a note: that isn't left behind.
                    let leave = |text: &str| {
                        leave(text) || {
                            saved.restore();
                            false
                        }
                    };
                    let Some(mut ours) = textbridge::put_on_clipboard(&text, true) else {
                        return Err((borrow, false, (ReplaceWhy::ClipboardHeld, "paste: clipboard write failed; aborting replace"), nowhere()));
                    };
                    // Nor may a window like Spotlight's stand over it, asked only when one can be there.
                    let there = || handed_back && textbridge::has_keyboard(pid) && (surely_free || !textbridge::somebody_over(captured));
                    // Check focus IMMEDIATELY before calling `activate` or sleeping: Quick Fix never
                    // stole focus and macOS `give_up_keys` returns focus synchronously, avoiding an
                    // unnecessary 20 ms wait on every fast Replace/Quick Fix.
                    let mut has = there();
                    if !has && handed_back && from.bring_back() {
                        textbridge::activate(pid);
                        let since = std::time::Instant::now();
                        for delay_ms in FOCUS_POLL_MS {
                            std::thread::sleep(Duration::from_millis(delay_ms));
                            if there() {
                                has = true;
                                break;
                            }
                            // Each look at a window over the app takes 100 ms more.
                            if !surely_free && since.elapsed() > Duration::from_millis(600) {
                                break;
                            }
                        }
                    }
                    if !has {
                        // Not transient any more: it's the person's to paste now.
                        return Err((borrow, false, (ReplaceWhy::NotInFront, "paste: the app hasn't got the keyboard"), leave(&text)));
                    }
                    // Windows: the app's menu bar may have taken the keyboard from the box.
                    #[cfg(windows)]
                    if !textbridge::leave_menu(captured) {
                        return Err((borrow, true, (ReplaceWhy::MenuOpen, "paste: a menu has the keyboard"), leave(&text)));
                    }
                    // They may have written on in it, clicked somewhere in their selection, or in another box.
                    // A Quick Fix looked already (`still_holds`), but whoever types may be typing still.
                    #[cfg(windows)]
                    textbridge::wait_for_keys_up();
                    let source = textbridge::holds_source(captured);
                    if let Some(why) = still_same::why_not(captured.scope, &captured.text, source, || textbridge::now_in(captured), |ms| std::thread::sleep(Duration::from_millis(ms)))
                    {
                        return Err((borrow, true, (why, "paste: the box holds something else now"), leave(&text)));
                    }
                    // The box's own copy, with only the words that changed changed. Everything is
                    // selected once: a second time selects the whole page in some apps (Notion).
                    if whole {
                        everything.set(Some(textbridge::stands(captured)));
                    }
                    if whole && !textbridge::select_all(there) {
                        return Err((borrow, true, (ReplaceWhy::LostFocus, "paste: focus lost before paste"), leave(&text)));
                    }
                    #[cfg(windows)]
                    let selected = whole.then(|| crate::whole_box::after_ctrl_a(&textbridge::BoxOf(captured)));
                    // The box says it isn't, or another one has the keyboard: no copy can tell better.
                    #[cfg(windows)]
                    if selected.is_some_and(|s| !matches!(s, crate::whole_box::Selected::All | crate::whole_box::Selected::Unknown)) {
                        news(&format!("paste: selected: {selected:?}"));
                        return Err((borrow, true, (ReplaceWhy::NotSelected, "paste: not everything was selected"), leave(&text)));
                    }
                    #[cfg(windows)]
                    if !there() {
                        return Err((borrow, true, (ReplaceWhy::LostFocus, "paste: focus lost before the copy"), leave(&text)));
                    }
                    let copy = textbridge::rich_copy(pid);
                    let answered = copy.is_some();
                    #[cfg(windows)]
                    let answered = if selected != Some(crate::whole_box::Selected::Unknown) {
                        answered
                    } else {
                        // The box can't say, so its copy has to, also one that comes late.
                        let answered = answered || textbridge::clipboard_changed_within(ours, 400);
                        let all = answered && textbridge::clipboard_count() != ours && textbridge::copied_all(captured);
                        news(&format!("paste: the box doesn't say; the copy held everything: {all}"));
                        if !all {
                            return Err((borrow, true, (ReplaceWhy::NotSelected, "paste: not everything was selected"), leave(&text)));
                        }
                        answered
                    };
                    // A selection that was read by copying brings the same words again, while it's selected.
                    if from.bring_back() && !captured.element_known() {
                        // Once more as long as it had when it was read: an app copies nothing when nothing is selected.
                        let came = answered || textbridge::clipboard_changed_within(ours, 400);
                        let copy = Some(textbridge::clipboard_string()).filter(|_| came && textbridge::clipboard_count() != ours && !textbridge::copied_a_line(captured)).flatten();
                        if !still_same::copies_the_same(&captured.text, copy.as_deref()) {
                            return Err((borrow, true, (ReplaceWhy::NoLongerSelected, "paste: another copy than the one read"), leave(&text)));
                        }
                    }
                    // An editor that holds more than it draws: the answer goes inside its own text, or nowhere.
                    // `text` stays the answer: after a failure it's what is left on the clipboard, never the note.
                    let put = if source {
                        let came = answered || textbridge::clipboard_changed_within(ours, 400);
                        let own = Some(textbridge::clipboard_string()).filter(|_| came && textbridge::clipboard_count() != ours).flatten();
                        let Some(own) = own else {
                            return Err((borrow, true, (ReplaceWhy::LateCopy, "paste: the editor's own text didn't come"), leave(&text)));
                        };
                        let inside = crate::source::over_source(&own, &captured.text, &text);
                        news(&format!("paste: put into the editor's own text: {}", inside.is_some()));
                        match inside {
                            Some(inside) => inside,
                            None => {
                                let still_there = crate::source::finds(&own, &captured.text)
                                    || textbridge::now_in(captured).all.is_none_or(|all| still_same::same_words(&all, &captured.text));
                                let why = if still_there { ReplaceWhy::NotAllShown } else { ReplaceWhy::Changed };
                                return Err((borrow, true, (why, "paste: the answer doesn't go into the editor's own text"), leave(&text)));
                            }
                        }
                    } else {
                        text.clone()
                    };
                    // Obsidian counts a list anew when it's pasted: other numbers than the answer has.
                    let obsidian = captured.bundle_id.as_deref().is_some_and(|b| b.eq_ignore_ascii_case("md.obsidian") || b.eq_ignore_ascii_case("obsidian.exe"));
                    if obsidian && crate::source::renumbered(&put) {
                        return Err((borrow, true, (ReplaceWhy::ListNumbers, "paste: a list would get other numbers"), leave(&text)));
                    }
                    let rich = copy.filter(|_| !source).and_then(|copy| copy.carry(&captured.text, &text));
                    if rich.is_some() || textbridge::clipboard_count() != ours {
                        let Some(now) = textbridge::put_rich_on_clipboard(&put, rich.as_ref(), true) else {
                            return Err((borrow, true, (ReplaceWhy::ClipboardHeld, "paste: clipboard write failed; aborting replace"), {
                                // The app's own copy may be there, all of a note.
                                saved.restore();
                                false
                            }));
                        };
                        ours = now;
                    }
                    news(if rich.is_some() { "paste: sent with the box's formatting" } else { "paste: plain text" });
                    #[cfg(windows)]
                    let sent = textbridge::paste(there);
                    #[cfg(not(windows))]
                    let sent = textbridge::select_all_and_paste(there, false);
                    pasted.set(sent);
                    if !sent {
                        return Err((borrow, true, (ReplaceWhy::LostFocus, "paste: focus lost before paste"), leave(&text)));
                    }
                    // A slow app answers the copy only now, writing the old text over the answer, and
                    // pastes that: the answer goes back on the clipboard, and into the box again.
                    if !answered && textbridge::clipboard_changed_within(ours, 400) {
                        news("paste: the app's copy came late");
                        #[cfg(windows)]
                        let again = whole && paste_again(captured, &put, &mut ours).is_ok();
                        #[cfg(not(windows))]
                        let again = textbridge::put_on_clipboard(&put, whole).filter(|_| whole && textbridge::select_all_and_paste(there, true)).map(|now| ours = now).is_some();
                        match again {
                            true => {}
                            false => {
                                return Err((borrow, true, (ReplaceWhy::LateCopy, "paste: nothing was pasted"), leave(&text)));
                            }
                        }
                    }
                    // Windows: a whole box is watched taking the answer, and pasted into once more
                    // when it's seen untouched.
                    #[cfg(windows)]
                    let seen = if can_see_it_land(whole, &captured.text, &text) {
                        match see_it_land(captured, &mut ours, &put) {
                            Ok(seen) => seen,
                            Err(why) => return Err((borrow, true, (why, "paste: nothing was pasted"), leave(&text))),
                        }
                    } else {
                        false
                    };
                    // Mac: only a paste with formatting in it is watched, or one after something else had the
                    // keyboard; the words alone always land.
                    #[cfg(target_os = "macos")]
                    let watched = (rich.is_some() || from.taken()) && can_see_it_land(whole, &captured.text, &text);
                    #[cfg(target_os = "macos")]
                    let mut seen = watched && saw_it_land(captured, &LANDS_MS);
                    #[cfg(not(any(windows, target_os = "macos")))]
                    let seen = false;
                    #[cfg(target_os = "macos")]
                    if watched && !seen && rich.is_some() {
                        news("paste: the box still holds the old text; pasting the words alone");
                        match textbridge::put_on_clipboard(&put, true) {
                            Some(now) if textbridge::select_all_and_paste(there, true) => ours = now,
                            _ => {
                                return Err((borrow, true, (ReplaceWhy::LostFocus, "paste: focus lost before pasting again"), leave(&text)));
                            }
                        }
                    }
                    // Looked at for longer, never pasted again: a slow app may only be late, and the keys may
                    // have gone somewhere Iris can't tell.
                    #[cfg(target_os = "macos")]
                    if watched && !seen && from.taken() {
                        seen = saw_it_land(captured, &LANDS_LATE_MS);
                        if !seen {
                            return Err((borrow, true, (ReplaceWhy::Untouched, "paste: the box still holds the old text"), leave(&text)));
                        }
                    }
                    Ok((borrow, saved, ours, seen))
                })();
                // After the paste keys only a key is sure to come after them.
                if let (Err((_, true, ..)), Some(stood)) = (&done, everything.take()) {
                    let there = || handed_back && textbridge::has_keyboard(pid) && (surely_free || !textbridge::somebody_over(captured));
                    textbridge::unselect(captured, stood.filter(|_| !pasted.get()), there);
                }
                done
            })
            .await;

        let (borrow, saved, ours, seen) = match prep {
            Ok(ok) => {
                news(&format!("paste: {pid} has the keyboard: true"));
                ok
            }
            Err((borrow, had_focus, (why, msg), left)) => {
                news(&format!("paste: {pid} has the keyboard: {had_focus} ({msg})"));
                drop(borrow);
                let _ = cx.update(|cx| {
                    job.not_pasted(why, left, cx, then);
                    done(cx);
                });
                return;
            }
        };
        let _ = cx.update(|cx| job.pasted(seen, cx, then));
        // Give the app time to read the clipboard before putting the person's back (off main thread).
        cx.background_executor().timer(Duration::from_millis(450)).await;
        cx.background_executor()
            .spawn(async move {
                if textbridge::clipboard_count() == ours {
                    saved.restore();
                }
                drop(borrow);
            })
            .await;
        let _ = cx.update(done);
    })
    .detach();
}

#[cfg(test)]
mod tests {
    // Named, not `super::*`: gpui's own `test` macro would shadow `#[test]`.
    use super::{after_paste, can_see_it_land, hand_back, AfterPaste, Asked, HandBack, OVER_LOOKS};
    use std::cell::{Cell, RefCell};

    /// The box is asked before anything in it is selected, a Quick Fix's too: after Ctrl+A there's no telling
    /// where they were, and it can't be left as it was.
    #[test]
    fn the_box_is_asked_before_everything_in_it_is_selected() {
        let all = include_str!("paste.rs");
        let from = all.find("fn start_replace(").unwrap();
        let body = &all[from..from + all[from..].find("mod tests {").unwrap()];
        let at = |what: &str| body.find(what).unwrap_or_else(|| panic!("{what} is gone from start_replace"));
        assert!(at("still_same::why_not(") < at("textbridge::select_all("));
        assert!(at("textbridge::stands(") < at("textbridge::select_all("));
        assert!(!body[..at("still_same::why_not(")].contains("if from.bring_back()\n"), "asked for every way of pasting");
    }

    #[test]
    fn a_box_that_changed_or_cannot_be_read_is_taken_as_pasted() {
        for ours in [true, false] {
            for again in [true, false] {
                assert_eq!(after_paste(false, ours, again), AfterPaste::Landed);
            }
        }
    }

    #[test]
    fn an_untouched_box_is_pasted_into_once_more_and_only_once() {
        assert_eq!(after_paste(true, true, false), AfterPaste::SendAgain);
        assert_eq!(after_paste(true, true, true), AfterPaste::GaveUp);
    }

    #[test]
    fn nothing_is_pasted_again_from_a_clipboard_that_is_no_longer_ours() {
        assert_eq!(after_paste(true, false, false), AfterPaste::GaveUp);
    }

    #[test]
    fn only_a_whole_box_with_a_different_answer_is_watched() {
        assert!(can_see_it_land(true, "i shuld go", "I should go"));
        // A selection pasted over twice would write the answer twice.
        assert!(!can_see_it_land(false, "i shuld go", "I should go"));
        // The same text, whatever the line ends: an untouched box would say nothing.
        assert!(!can_see_it_land(true, "one\ntwo", "one\r\ntwo\n"));
        assert!(can_see_it_land(true, "one\ntwo", "one\r\ntwo!"));
    }

    /// A Mac that does what it's told, `late` looks later, unless one of the ways over never happens.
    #[derive(Default)]
    struct Mac {
        names_it_after: Option<usize>,
        iris_never: bool,
        app_never: bool,
        app_quits: bool,
        late: usize,
        looks: Cell<usize>,
        front: Cell<&'static str>,
        did: RefCell<Vec<&'static str>>,
    }

    impl HandBack for Mac {
        async fn named(&self) -> bool {
            self.looks.set(self.looks.get() + 1);
            self.names_it_after.is_some_and(|n| self.looks.get() > n)
        }
        fn iris_forward(&self) {
            self.did.borrow_mut().push("iris");
            self.looks.set(0);
            if !self.iris_never {
                self.front.set("iris");
            }
        }
        fn iris_active(&self) -> bool {
            // It leaves as late as it comes.
            if self.front.get() == "app" { self.looks.get() < self.late } else { self.front.get() == "iris" && self.looks.get() >= self.late }
        }
        fn app_forward(&self) {
            assert!(self.iris_active() || self.looks.get() >= OVER_LOOKS, "went back before it had gone over");
            self.did.borrow_mut().push("app");
            self.looks.set(0);
            if !self.app_never && !self.app_quits {
                self.front.set("app");
            }
        }
        fn app_active(&self) -> bool {
            self.front.get() == "app"
        }
        fn app_running(&self) -> bool {
            !(self.app_quits && self.did.borrow().contains(&"app"))
        }
        fn iris_has_passed(&self) {
            self.did.borrow_mut().push("passed");
        }
        async fn wait(&self, _: u64) {
            self.looks.set(self.looks.get() + 1);
        }
    }

    /// Nothing here ever waits for anything else, so one look at the future is enough.
    fn ends(mac: &Mac) -> bool {
        let mut going = std::pin::pin!(hand_back(mac));
        match going.as_mut().poll(&mut std::task::Context::from_waker(std::task::Waker::noop())) {
            std::task::Poll::Ready(back) => back,
            std::task::Poll::Pending => panic!("it waited"),
        }
    }

    #[test]
    fn the_keyboard_goes_over_to_iris_and_back_to_the_app() {
        for late in [0, 1, 30, OVER_LOOKS - 1] {
            let mac = Mac { late, ..Default::default() };
            assert!(ends(&mac), "{late}");
            assert_eq!(*mac.did.borrow(), ["iris", "app", "passed"]);
        }
    }

    #[test]
    fn an_app_that_has_the_keyboard_again_is_left_as_it_is() {
        for after in [0, 6] {
            let mac = Mac { names_it_after: Some(after), ..Default::default() };
            assert!(ends(&mac));
            assert!(mac.did.borrow().is_empty());
        }
    }

    #[test]
    fn nothing_is_pasted_when_the_keyboard_never_came_back() {
        for mac in [
            Mac { iris_never: true, ..Default::default() },
            Mac { app_never: true, ..Default::default() },
            Mac { app_quits: true, ..Default::default() },
            Mac { late: OVER_LOOKS + 1, ..Default::default() },
        ] {
            assert!(!ends(&mac));
            // However it went, Iris isn't left with it.
            assert_eq!(*mac.did.borrow(), ["iris", "app", "passed"]);
        }
    }

    #[test]
    fn only_a_panel_that_kept_the_keyboard_skips_the_looks() {
        let (kept, taken) = (Asked::Panel { keys_taken: false }, Asked::Panel { keys_taken: true });
        assert_eq!([kept, taken, Asked::QuickFix].map(Asked::surely_free), [true, false, false]);
        assert_eq!([kept, taken, Asked::QuickFix].map(Asked::taken), [false, true, false]);
        assert_eq!([kept, taken, Asked::QuickFix].map(Asked::bring_back), [true, true, false]);
    }
}
