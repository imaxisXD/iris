//! Replace: the answer pasted over the text Iris read (`TextBridge.paste`, `Paste.replace`).
//!
//! The person's clipboard is kept first; the answer goes on it marked transient (clipboard
//! managers skip it); the app the text came from comes back to the front; once it has the
//! keyboard, ⌘A (for a whole box) and ⌘V; and 450 ms later the clipboard is put back, unless
//! something else wrote to it meanwhile. If the app never takes the keyboard back (it quit, or
//! something else came forward), nothing is pasted and the answer stays on the clipboard, so it
//! never lands in another app. Under test, the last step is done through Accessibility instead,
//! never touching the clipboard or the keyboard (`TextBridge.writeForVerify`).

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::time::Duration;

use gpui::*;

use crate::live::news;
use crate::textbridge::{self, Captured, Clipboard, Scope};

type QueuedReplace = Box<dyn FnOnce(&mut App)>;

thread_local! {
    /// Serialises pastes so two Replaces never fight over the clipboard (Swift's `lastReplace`).
    static REPLACING: Cell<bool> = const { Cell::new(false) };
    static QUEUED: RefCell<VecDeque<QueuedReplace>> = const { RefCell::new(VecDeque::new()) };
}

fn finish_replace(cx: &mut App) {
    if let Some(next) = QUEUED.with(|q| q.borrow_mut().pop_front()) {
        next(cx);
    } else {
        REPLACING.with(|r| r.set(false));
    }
}

/// Pastes `text` over what `captured` read. `then` hears whether it landed.
pub fn replace_then(captured: Captured, text: String, cx: &mut App, then: impl FnOnce(bool, &mut App) + 'static) {
    // Iris's own box (setup's practice box): written directly, an edit of its own.
    if captured.own {
        let ok = crate::live_setup::write_practice(&text, cx);
        news(if ok { "replaced practice box" } else { "replace failed" });
        then(ok, cx);
        return;
    }
    if textbridge::under_test() {
        let ok = textbridge::write_for_test(&captured, &text);
        news(&if ok { format!("replaced {}", if captured.scope == Scope::WholeField { "box" } else { "selection" }) } else { "replace failed".into() });
        then(ok, cx);
        return;
    }
    if REPLACING.with(|r| r.replace(true)) {
        QUEUED.with(|q| {
            q.borrow_mut().push_back(Box::new(move |cx| start_replace(captured, text, cx, then)));
        });
        return;
    }
    start_replace(captured, text, cx, then);
}

/// Adaptive polling steps while waiting for the target app to regain keyboard focus (~600 ms max).
const FOCUS_POLL_MS: [u64; 27] = [
    5, 5, 10, 15, 25, 25, 25, 25, 25, 25, 25, 25, 25, 25, 25, 25, 25, 25, 25, 25, 25, 25, 25, 25, 25, 25, 25,
];

fn start_replace(captured: Captured, text: String, cx: &mut App, then: impl FnOnce(bool, &mut App) + 'static) {
    let pid = captured.pid;
    let whole = captured.scope == Scope::WholeField;
    cx.spawn(async move |cx| {
        // Run ALL blocking clipboard, activation, focus polling, and synthetic paste work off
        // the GPUI main thread so promised/rich clipboard formats, Windows `OpenClipboard` waits,
        // and macOS `AXFocusedApplication` checks never stall the UI thread or wilting animation.
        let prep = cx
            .background_executor()
            .spawn(async move {
                let borrow = textbridge::begin_replace_borrow();
                let saved = Clipboard::take();
                let Some(ours) = textbridge::put_on_clipboard(&text, true) else {
                    return Err((borrow, false, "paste: clipboard write failed; aborting replace"));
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
                    textbridge::put_on_clipboard(&text, false);
                    return Err((borrow, false, "paste: target app never regained keyboard"));
                }
                // Windows: the app's menu bar may have taken the keyboard from the box.
                #[cfg(windows)]
                if !textbridge::leave_menu(&captured) {
                    textbridge::put_on_clipboard(&text, false);
                    return Err((borrow, true, "paste: a menu has the keyboard"));
                }
                if !textbridge::select_all_and_paste(pid, whole) {
                    textbridge::put_on_clipboard(&text, false);
                    return Err((borrow, true, "paste: focus lost before paste"));
                }
                Ok((borrow, saved, ours))
            })
            .await;

        let (borrow, saved, ours) = match prep {
            Ok(ok) => {
                news(&format!("paste: {pid} has the keyboard: true"));
                ok
            }
            Err((borrow, had_focus, msg)) => {
                news(&format!("paste: {pid} has the keyboard: {had_focus} ({msg})"));
                drop(borrow);
                let _ = cx.update(|cx| {
                    then(false, cx);
                    finish_replace(cx);
                });
                return;
            }
        };
        let _ = cx.update(|cx| then(true, cx));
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
        let _ = cx.update(finish_replace);
    })
    .detach();
}
