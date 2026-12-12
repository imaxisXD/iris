//! Opening a window. Since GPUI 0.3 a window opens a moment after it's asked for
//! (`App::open_window` gives back a task, not the window), so code that used the window straight
//! away now gets it in `then`. A window that must be the only one of its kind (the panel, the
//! slip, Settings, setup, a message) keeps a [`Slot`]: the last one asked for is the one that
//! stays, and one put away before it arrived is removed as it arrives, never left on screen.

use gpui::{App, Entity, Render, Window, WindowHandle, WindowOptions};
use std::cell::Cell;
use std::thread::LocalKey;

/// Where one kind of window stands across its moment of opening.
pub struct Slot {
    /// The ticket of the last window asked for (or of the last put-away).
    asked: Cell<u64>,
    /// A window asked for hasn't arrived yet.
    waiting: Cell<bool>,
}

impl Slot {
    pub const fn new() -> Self {
        Self { asked: Cell::new(0), waiting: Cell::new(false) }
    }

    /// A new window asked for: one still on its way is no longer wanted.
    pub fn ask(&self) -> u64 {
        let ticket = self.asked.get().wrapping_add(1);
        self.asked.set(ticket);
        self.waiting.set(true);
        ticket
    }

    /// The window on its way, if any, is no longer wanted. True when one was on its way.
    pub fn cancel(&self) -> bool {
        self.asked.set(self.asked.get().wrapping_add(1));
        self.waiting.replace(false)
    }

    /// True while a window asked for hasn't arrived.
    pub fn waiting(&self) -> bool {
        self.waiting.get()
    }

    /// The window asked for as `ticket` arrived (or failed to): true when it's still the one wanted.
    pub fn arrived(&self, ticket: u64) -> bool {
        let wanted = self.asked.get() == ticket;
        if wanted {
            self.waiting.set(false);
        }
        wanted
    }
}

/// Opens a window and hands it to `then` once it's there. With a `slot`, a window no longer wanted
/// by then (another asked for, or put away meanwhile) is removed instead.
pub fn open<V: Render + 'static>(
    cx: &mut App,
    slot: Option<&'static LocalKey<Slot>>,
    options: WindowOptions,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
    then: impl FnOnce(WindowHandle<V>, &mut App) + 'static,
) {
    open_or(cx, slot, options, build, then, |_| {});
}

/// [`open`], with `failed` run when the window couldn't open (and was still wanted).
pub fn open_or<V: Render + 'static>(
    cx: &mut App,
    slot: Option<&'static LocalKey<Slot>>,
    options: WindowOptions,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
    then: impl FnOnce(WindowHandle<V>, &mut App) + 'static,
    failed: impl FnOnce(&mut App) + 'static,
) {
    let ticket = slot.map(|s| s.with(Slot::ask));
    let wanted = move || match (slot, ticket) {
        (Some(s), Some(t)) => s.with(|s| s.arrived(t)),
        _ => true,
    };
    // A task dropped is a task cancelled: this one is detached so the window always arrives.
    let opening = cx.open_window(options, build);
    cx.spawn(async move |cx| {
        let opened = opening.await;
        cx.update(|cx| match opened {
            Ok(handle) if wanted() => then(handle, cx),
            Ok(handle) => {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            }
            Err(e) => {
                eprintln!("iris: a window didn't open: {e:#}");
                if wanted() {
                    failed(cx);
                }
            }
        })
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_asked_for_is_the_one_wanted() {
        let s = Slot::new();
        let first = s.ask();
        let second = s.ask();
        assert!(s.waiting());
        assert!(!s.arrived(first), "superseded");
        assert!(s.waiting(), "the second is still on its way");
        assert!(s.arrived(second));
        assert!(!s.waiting());
    }

    #[test]
    fn put_away_before_it_arrives() {
        let s = Slot::new();
        let t = s.ask();
        assert!(s.cancel(), "one was on its way");
        assert!(!s.waiting());
        assert!(!s.arrived(t));
        assert!(!s.cancel(), "nothing on its way now");
    }

}

/// The real `open_window`, driven by GPUI's test app (needs the `tooling` feature's test support).
#[cfg(all(test, feature = "tooling"))]
mod gpui_tests {
    use super::*;
    use gpui::{AppContext as _, IntoElement, TestAppContext, div};
    use std::rc::Rc;

    struct Blank;
    impl Render for Blank {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div()
        }
    }

    thread_local! {
        static TEST_SLOT: Slot = const { Slot::new() };
    }

    fn opened_count(cx: &mut TestAppContext) -> usize {
        cx.update(|cx| cx.windows().len())
    }

    /// Asked for twice before either arrived: one window, the second's.
    #[gpui::test]
    fn asked_twice_leaves_one_window(cx: &mut TestAppContext) {
        let got: Rc<Cell<u32>> = Rc::default();
        for n in [1u32, 2] {
            let got = got.clone();
            cx.update(|cx| {
                open(cx, Some(&TEST_SLOT), WindowOptions::default(), |_, cx| cx.new(|_| Blank), move |_, _| got.set(n));
            });
        }
        cx.run_until_parked();
        assert_eq!(opened_count(cx), 1);
        assert_eq!(got.get(), 2);
        assert!(!TEST_SLOT.with(Slot::waiting));
    }

    /// Put away before it arrived: no window stays, and `then` never runs.
    #[gpui::test]
    fn put_away_while_opening_leaves_none(cx: &mut TestAppContext) {
        let ran: Rc<Cell<bool>> = Rc::default();
        let r = ran.clone();
        cx.update(|cx| {
            open(cx, Some(&TEST_SLOT), WindowOptions::default(), |_, cx| cx.new(|_| Blank), move |_, _| r.set(true));
            TEST_SLOT.with(Slot::cancel);
        });
        cx.run_until_parked();
        assert_eq!(opened_count(cx), 0);
        assert!(!ran.get());
    }

    /// Without a slot every request opens its window.
    #[gpui::test]
    fn without_a_slot_each_opens(cx: &mut TestAppContext) {
        cx.update(|cx| {
            for _ in 0..2 {
                open(cx, None, WindowOptions::default(), |_, cx| cx.new(|_| Blank), |_, _| {});
            }
        });
        cx.run_until_parked();
        assert_eq!(opened_count(cx), 2);
    }
}
