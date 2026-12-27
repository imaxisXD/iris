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
//! tries again, so a box seen untouched is pasted into once more (`see_it_land`). Under test,
//! the last step is done through Accessibility instead, never touching the clipboard or the
//! keyboard (`TextBridge.writeForVerify`).

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::time::Duration;

use gpui::*;

use crate::live::news;
use crate::record::{AppName, Doing, Job, Line, ReplaceWhy, Told};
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
    Copied,
    /// Not even there.
    Nowhere(Told),
}

/// Pastes `text` over what `captured` read. `then` hears where it ended up.
pub fn replace_then(captured: Captured, text: String, cx: &mut App, then: impl FnOnce(Went, &mut App) + 'static) {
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
        let ok = !kept_out && textbridge::write_for_test(&captured, &text);
        news(&if ok { format!("replaced {}", if captured.scope == Scope::WholeField { "box" } else { "selection" }) } else { "replace failed".into() });
        let why = if kept_out { ReplaceWhy::KeptOut } else { ReplaceWhy::BoxRefused };
        if ok { job.pasted(true, cx, then) } else { copy_instead(text, job, why, cx, then) }
        return;
    }
    in_turn(cx, move |cx| start_replace(captured, text, job, cx, then));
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
        then(if copied { Went::Copied } else { Went::Nowhere(told) }, cx);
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

/// Mac, after a paste with the box's formatting in it: false when the box still holds exactly
/// what Iris read 350 ms later. An app that knows its own copy by some mark, and pastes what it
/// remembers in place of what's on the clipboard, would leave the person with nothing fixed.
#[cfg(target_os = "macos")]
fn took_the_formatting(captured: &Captured) -> bool {
    [15u64, 20, 30, 45, 60, 80, 100].into_iter().any(|ms| {
        std::thread::sleep(Duration::from_millis(ms));
        textbridge::current_text(captured).map(textbridge::clean).as_deref() != Some(captured.text.as_str())
    })
}

/// Windows, after the paste keys: watches the box Iris read take the answer, and pastes once
/// more when it's seen untouched.
///
/// `plain`: the answer, when what was pasted had the box's formatting in it. An app that turned
/// that down gets the words alone the second time.
///
/// Whether it was seen to change, or why nothing got there.
#[cfg(windows)]
fn see_it_land(captured: &Captured, ours: &mut isize, plain: Option<&str>) -> Result<bool, ReplaceWhy> {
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
                if let Some(now) = plain.and_then(|text| textbridge::put_on_clipboard(text, true)) {
                    *ours = now;
                }
                if !textbridge::select_all_and_paste(captured.pid, true) {
                    news("paste: focus lost before pasting again");
                    return Err(ReplaceWhy::LostFocus);
                }
                sent_again = true;
            }
        }
    }
}

fn start_replace(captured: Captured, text: String, job: Replacing, cx: &mut App, then: impl FnOnce(Went, &mut App) + 'static) {
    let pid = captured.pid;
    let whole = captured.scope == Scope::WholeField;
    cx.spawn(async move |cx| {
        // Run ALL blocking clipboard, activation, focus polling, and synthetic paste work off
        // the GPUI main thread so promised/rich clipboard formats, Windows `OpenClipboard` waits,
        // and macOS `AXFocusedApplication` checks never stall the UI thread or wilting animation.
        let prep = cx
            .background_executor()
            .spawn(async move {
                let leave = |text: &str| textbridge::put_on_clipboard(text, false).is_some();
                let borrow = textbridge::begin_replace_borrow();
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
                let leave = |text: &str| leave(text) || nowhere();
                let Some(mut ours) = textbridge::put_on_clipboard(&text, true) else {
                    return Err((borrow, false, (ReplaceWhy::ClipboardHeld, "paste: clipboard write failed; aborting replace"), nowhere()));
                };
                // Check focus IMMEDIATELY before calling `activate` or sleeping: Quick Fix never
                // stole focus and macOS `give_up_keys` returns focus synchronously, avoiding an
                // unnecessary 20 ms wait on every fast Replace/Quick Fix.
                let mut has = textbridge::has_keyboard(pid);
                if !has {
                    textbridge::activate(pid);
                    for delay_ms in FOCUS_POLL_MS {
                        std::thread::sleep(Duration::from_millis(delay_ms));
                        if textbridge::has_keyboard(pid) {
                            has = true;
                            break;
                        }
                    }
                }
                if !has {
                    // Not transient any more: it's the person's to paste now.
                    return Err((borrow, false, (ReplaceWhy::NotInFront, "paste: target app never regained keyboard"), leave(&text)));
                }
                // Windows: the app's menu bar may have taken the keyboard from the box.
                #[cfg(windows)]
                if !textbridge::leave_menu(&captured) {
                    return Err((borrow, true, (ReplaceWhy::MenuOpen, "paste: a menu has the keyboard"), leave(&text)));
                }
                // The box's own copy, with only the words that changed changed. Everything is
                // selected once: a second time selects the whole page in some apps (Notion).
                if whole && !textbridge::select_all(pid) {
                    return Err((borrow, true, (ReplaceWhy::LostFocus, "paste: focus lost before paste"), leave(&text)));
                }
                let copy = textbridge::rich_copy(pid);
                let answered = copy.is_some();
                let rich = copy.and_then(|copy| copy.carry(&captured.text, &text));
                if rich.is_some() || textbridge::clipboard_count() != ours {
                    let Some(now) = textbridge::put_rich_on_clipboard(&text, rich.as_ref(), true) else {
                        return Err((borrow, true, (ReplaceWhy::ClipboardHeld, "paste: clipboard write failed; aborting replace"), nowhere()));
                    };
                    ours = now;
                }
                news(if rich.is_some() { "paste: sent with the box's formatting" } else { "paste: plain text" });
                if !textbridge::select_all_and_paste(pid, false) {
                    return Err((borrow, true, (ReplaceWhy::LostFocus, "paste: focus lost before paste"), leave(&text)));
                }
                // A slow app answers the copy only now, writing the old text over the answer, and
                // pastes that: the answer goes back on the clipboard, and into the box again.
                if !answered && textbridge::clipboard_changed_within(ours, 400) {
                    news("paste: the app's copy came late");
                    let again = textbridge::put_on_clipboard(&text, whole);
                    match again.filter(|_| whole && textbridge::select_all_and_paste(pid, true)) {
                        Some(now) => ours = now,
                        None => {
                            return Err((borrow, true, (ReplaceWhy::LateCopy, "paste: nothing was pasted"), leave(&text)));
                        }
                    }
                }
                // Windows: a whole box is watched taking the answer, and pasted into once more
                // when it's seen untouched.
                #[cfg(windows)]
                let seen = if can_see_it_land(whole, &captured.text, &text) {
                    match see_it_land(&captured, &mut ours, rich.is_some().then_some(&*text)) {
                        Ok(seen) => seen,
                        Err(why) => return Err((borrow, true, (why, "paste: nothing was pasted"), leave(&text))),
                    }
                } else {
                    false
                };
                // Mac: only a paste with formatting in it is watched; the words alone always land.
                #[cfg(target_os = "macos")]
                let seen = rich.is_some() && can_see_it_land(whole, &captured.text, &text) && took_the_formatting(&captured);
                #[cfg(not(any(windows, target_os = "macos")))]
                let seen = false;
                #[cfg(target_os = "macos")]
                if rich.is_some() && can_see_it_land(whole, &captured.text, &text) && !seen {
                    news("paste: the box still holds the old text; pasting the words alone");
                    match textbridge::put_on_clipboard(&text, true) {
                        Some(now) if textbridge::select_all_and_paste(pid, true) => ours = now,
                        _ => {
                            return Err((borrow, true, (ReplaceWhy::LostFocus, "paste: focus lost before pasting again"), leave(&text)));
                        }
                    }
                }
                Ok((borrow, saved, ours, seen))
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
    use super::{after_paste, can_see_it_land, AfterPaste};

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
}
