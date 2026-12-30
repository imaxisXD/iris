//! What the shortcuts do (`AppDelegate.openPanel`, `quickFix`, `Paste`): read the text box
//! you're in, then show the panel by it, or fix it in place; and say what happened by your text.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gpui::*;

use crate::app_access::{Asked, Refusal};
use crate::brain::{self, Event, Mode};
use crate::live::{self, OpeningView, news};
use crate::model::Verdict;
use crate::notes_live;
use crate::record::{self, AppName, Doing, Job, LeftWhy, Line, Model, ModelWhy, Nothing, ReadWhy, Told};
use crate::textbridge::{self, CaptureError, Captured};
use crate::toast::{Left, Message};
use crate::went_on::{Since, WentOn};

thread_local! {
    /// One read at a time; one Quick Fix at a time.
    static CAPTURING: Cell<bool> = const { Cell::new(false) };
    /// The Quick Fix that's running, by its number (`Turn`).
    static QUICK_FIXING: Cell<Option<u64>> = const { Cell::new(None) };
}

/// A Quick Fix's turn, from the press until its answer has landed. Only the one whose turn it is ends
/// it, and dropping this ends it: whatever becomes of a press (nothing to read, another read under way,
/// a check nobody hears from again), the next one works.
struct Turn(u64);

impl Turn {
    /// None while another is running.
    fn take() -> Option<Turn> {
        thread_local!(static LAST: Cell<u64> = const { Cell::new(0) });
        if QUICK_FIXING.get().is_some() {
            return None;
        }
        let mine = LAST.get() + 1;
        LAST.set(mine);
        QUICK_FIXING.set(Some(mine));
        Some(Turn(mine))
    }
}

/// Whether it's still the turn of Quick Fix number `n`.
fn running(n: u64) -> bool {
    QUICK_FIXING.get() == Some(n)
}

impl Drop for Turn {
    fn drop(&mut self) {
        let mine = self.0;
        // dropped: Iris is quitting, with nothing left to end.
        let _ = QUICK_FIXING.try_with(|q| {
            if q.get() == Some(mine) {
                q.set(None);
            }
        });
    }
}

/// True while a text capture or Quick Fix (including its clipboard paste lease) is in flight.
pub fn is_busy() -> bool {
    CAPTURING.with(|c| c.get()) || QUICK_FIXING.get().is_some()
}

#[cfg(test)]
pub(crate) fn pretend_quick_fix(running: bool) {
    QUICK_FIXING.set(running.then_some(0));
}

/// The open shortcut: the panel for the text box you're in (`target`, under test: the app a
/// test named). Pressed again while the panel is open, it puts the panel away.
pub fn open_panel(target: Option<i32>, cx: &mut App) {
    crate::live::pressed();
    if crate::update_gate::is_open() {
        crate::update_gate::close(cx);
        return;
    }
    // Asked for a moment ago and not open yet: this press is the same one's echo.
    if live::panel_on_its_way() {
        return;
    }
    if let Some(h) = live::open_panel()
        && h.update(cx, |v, window, cx| v.close(window, cx)).unwrap_or(false)
    {
        live::set_open_panel(None);
        return;
    }
    // Not set up yet: setup at its current step, never a panel that downloads.
    if !crate::live_setup::can_check(cx) {
        return crate::live_setup::show(cx);
    }
    if said_away(cx) {
        return;
    }
    if said_not_downloaded(cx) {
        return;
    }
    // Hard update active: re-check briefly (1.5 s) so a retracted flip clears immediately, then
    // show the non-activating paper-slip gate (with "Fix my text" when offline/unreplaceable).
    if matches!(crate::update_watch::gate_policy(cx), crate::update_policy::GatePolicy::Block { .. }) {
        let saved_target = target.or_else(|| if textbridge::under_test() { None } else { textbridge::focused_app() });
        crate::update_watch::pre_gate_recheck(cx, move |_verdict, posture, cx| {
            if matches!(posture.gate, crate::update_policy::GatePolicy::Block { .. }) {
                let bypass = std::rc::Rc::new(move |cx: &mut App| open_panel_unchecked(saved_target, cx));
                crate::update_gate::open(Some(bypass), cx);
            } else {
                open_panel_unchecked(saved_target, cx);
            }
        });
        return;
    }
    open_panel_unchecked(target, cx);
}

fn resolve_target_fast(target: Option<i32>) -> (Option<i32>, Option<String>) {
    let pid = match target {
        Some(p) => Some(p),
        None if textbridge::under_test() => None,
        None => textbridge::focused_app_fast(),
    };
    #[cfg(any(target_os = "macos", windows))]
    let bundle = pid.and_then(textbridge::bundle_id_of);
    #[cfg(not(any(target_os = "macos", windows)))]
    let bundle: Option<String> = None;
    (pid, bundle)
}

fn open_panel_unchecked(target: Option<i32>, cx: &mut App) {
    let (pid, bundle) = resolve_target_fast(target);
    // Sample cold state BEFORE `prewarm_for` starts loading so a fast lazy mmap completing during
    // background capture or window creation never skips `Phase::Preparing`.
    let cold = brain::get(cx).is_some_and(|b| !live::engine_ready_for_chosen(&b, cx));
    prewarm_for(bundle.as_deref(), false, cx);
    let pressed = Instant::now();
    capture_resolved(target, pid, bundle, false, cx, move |captured, went_on, cx| {
        // No panel there (`terminals`): the fix, to be pasted by the person. Only the read tells, so its
        // turn begins here and not at the press.
        if textbridge::keeps_the_keyboard(&captured) {
            if let Some(turn) = Turn::take() {
                fix_read(captured, Pressed { turn, at: pressed, panel_before: live::open_panel().map(|h| h.window_id()), went_on }, cx);
            }
            return;
        }
        show(captured, cold, cx)
    });
}

/// The Quick Fix shortcut: Fix, pasted in place when that's certainly what you meant
/// (`QuickFixLanding`); the panel when a person should look; a message otherwise.
pub fn quick_fix(target: Option<i32>, cx: &mut App) {
    crate::live::pressed();
    if !crate::live_setup::can_check(cx) {
        return crate::live_setup::show(cx);
    }
    if said_away(cx) {
        return;
    }
    if said_not_downloaded(cx) {
        return;
    }
    // Quick Fix's default trigger (tap Control twice) can fire accidentally: show a compact,
    // non-activating clickable Update Card first (never stealing focus), and escalate to the full
    // centered GateView if Quick Fix is pressed again within 5 seconds.
    if matches!(crate::update_watch::gate_policy(cx), crate::update_policy::GatePolicy::Block { .. }) {
        crate::update_watch::pre_gate_recheck(cx, move |_verdict, posture, cx| {
            if matches!(posture.gate, crate::update_policy::GatePolicy::Block { .. }) {
                let bypass = std::rc::Rc::new(move |cx: &mut App| quick_fix_unchecked(target, cx));
                crate::update_gate::open_quick_fix_card(Some(bypass), cx);
            } else {
                quick_fix_unchecked(target, cx);
            }
        });
        return;
    }
    quick_fix_unchecked(target, cx);
}

fn quick_fix_unchecked(target: Option<i32>, cx: &mut App) {
    let (pid, bundle) = resolve_target_fast(target);
    prewarm_for(bundle.as_deref(), true, cx);
    let Some(turn) = Turn::take() else { return };
    let at = Instant::now();
    let panel_before = live::open_panel().map(|h| h.window_id());
    capture_resolved(target, pid, bundle, true, cx, move |captured, went_on, cx| fix_read(captured, Pressed { turn, at, panel_before, went_on }, cx));
}

/// A press that asked for a fix without a panel.
struct Pressed {
    turn: Turn,
    at: Instant,
    /// The panel open then, if any.
    panel_before: Option<gpui::WindowId>,
    /// Looks out for typing since the box was read. None where nothing asks it (a terminal's fix is only
    /// copied), or when it couldn't begin.
    went_on: Option<WentOn>,
}

impl Pressed {
    /// Asked at every step where the answer could land, since seconds may have gone by: nothing does
    /// when a newer Quick Fix is running, or the panel's shortcut was pressed meanwhile.
    fn gave_way(&self, cx: &mut App) -> bool {
        if !running(self.turn.0) {
            // The note and the box are the newer one's.
            news("quick fix gave way to a newer one");
            return true;
        }
        let panel = panel_took_over(self.panel_before);
        if panel {
            notes_live::dismiss(cx);
            news("quick fix landing left alone (panel)");
        }
        panel
    }

    /// What they've done since the box was read.
    fn since(&self, c: &Captured) -> Since {
        if textbridge::under_test() {
            return if pretend(&PRETEND_TYPED) { Since::WentOn } else { Since::Nothing };
        }
        WentOn::since(self.went_on.as_ref(), !c.can_replace)
    }
}

/// Fixes what was read, with no panel unless a person should look.
fn fix_read(captured: Captured, press: Pressed, cx: &mut App) {
    let (mine, panel_before) = (press.turn.0, press.panel_before);
    if let Some(cached) = live::get_cached_answer(&captured.text, &Mode::fix(), cx) {
        let changed = cached.changed_words();
        finish_quick_fix(captured, cached, changed, press, cx);
        return;
    }
    let c = captured.clone();
    let frame_for_toast = captured.field_frame;
    let finished = std::rc::Rc::new(Cell::new(false));
    let finished_cb = finished.clone();
    let mut press = Some(press);
    // Dispatch inference FIRST so LLM prefill runs ahead of any toast window creation.
    brain::check(&captured.text, &Mode::fix(), false, move |event, cx| match event {
        Event::Partial(_) | Event::PartialPatch(_) => {}
        Event::Finished(answer, changed) => {
            finished_cb.set(true);
            live::put_cached_answer(&c.text, &Mode::fix(), answer.clone(), cx);
            if let Some(press) = press.take() {
                finish_quick_fix(c.clone(), answer, changed, press, cx);
            }
        }
        // Something asked for since took its place (the panel, or another tone in one open already):
        // nothing went wrong and nothing is said, and the next Quick Fix works. When it was the next
        // Quick Fix itself, that one is running now and the note is its own.
        Event::Stopped(_) => {
            finished_cb.set(true);
            news("quick fix stopped for a newer check");
            if running(mine) {
                notes_live::dismiss(cx);
            }
            press = None;
        }
        Event::Failed(problem) => {
            finished_cb.set(true);
            let Some(press) = press.take().filter(|press| !press.gave_way(cx)) else { return };
            let c = c.clone();
            // Another try can work when the check itself failed: show the panel with the failure
            // and Try again right away (in Fix mode) rather than silently starting a fresh check.
            if problem.check_failed && problem.can_retry && !textbridge::keeps_the_keyboard(&c) {
                unless_moved_on(c, press, cx, move |c, moved_on, cx| {
                    if moved_on.is_some() {
                        // No answer is kept to go back to: what went wrong is the news, and it waits.
                        news("quick fix failed, said in a note");
                        return say_problem(&problem, &c, cx);
                    }
                    notes_live::dismiss(cx);
                    let frame = c.field_frame;
                    show_with(c, frame, move |captured, cx| OpeningView::with_problem(captured, problem, cx), cx);
                });
            } else {
                drop(press);
                say_problem(&problem, &c, cx);
            }
        }
    });
    // Defer the "checking…" popup by 120 ms so instant clean (`✓`) or fast fixes finish
    // without ever creating a popup window or Metal/D3D11 swapchain.
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_millis(120)).await;
        if finished.get() {
            return;
        }
        let _ = cx.update(|cx| {
            if !finished.get() && !panel_took_over(panel_before) && running(mine) {
                notes_live::show(Message::checking(), Some("checking"), frame_for_toast, cx);
            }
        });
    })
    .detach();
}

fn say_problem(problem: &brain::Problem, c: &Captured, cx: &mut App) {
    let told = Told::already(); // told: brain::deliver
    notes_live::show(Message::problem(&problem.lead, &problem.detail, told), None, c.field_frame, cx);
}

/// Before the panel opens for a Quick Fix: whether the person has moved on, since it takes the keyboard.
/// Its turn lasts until `then`, which hears why the panel shouldn't open, if it shouldn't.
fn unless_moved_on(c: Captured, press: Pressed, cx: &mut App, then: impl FnOnce(Captured, Option<LeftWhy>, &mut App) + 'static) {
    cx.spawn(async move |cx| {
        let c_check = c.clone();
        // Asks Accessibility who is in front, off this thread: the other app may be slow to answer.
        let in_front = cx.background_executor().spawn(async move { still_in_front(&c_check) }).await;
        let _ = cx.update(|cx| {
            if press.gave_way(cx) {
                return;
            }
            let moved_on = moved_on(in_front, press.since(&c));
            drop(press);
            then(c, moved_on, cx);
        });
    })
    .detach();
}

fn finish_quick_fix(
    c: Captured,
    answer: crate::model::Answer,
    changed: usize,
    press: Pressed,
    cx: &mut App,
) {
    if press.gave_way(cx) {
        return;
    }
    let unchanged = answer.verdict == Some(Verdict::Unchanged);
    let heavy = answer.verdict == Some(Verdict::Heavy);
    if unchanged {
        drop(press);
        news("quick fix landing clean");
        notes_live::show(Message::looks_good(), Some("clean"), c.field_frame, cx);
    } else if textbridge::keeps_the_keyboard(&c) {
        news("quick fix landing copy");
        let frame = c.field_frame;
        live::put_on_clipboard_then(answer.text, cx, move |landed, cx| {
            if press.gave_way(cx) {
                return;
            }
            drop(press);
            notes_live::show(landed.map_or_else(Message::not_copied, |()| Message::copied()), None, frame, cx);
        });
    } else if heavy || !c.can_replace || answer.translated {
        unless_moved_on(c, press, cx, move |c, moved_on, cx| match moved_on {
            Some(why) => leave_alone(why, false, &c, cx),
            None => show_answer(c, answer, cx),
        });
    } else if c.element_known() && !pretend(&PRETEND_COPIED) {
        // Check `still_holds` off the main thread so Accessibility / UIA IPCs never
        // block the UI thread (or self-deadlock Windows AccessKit if Iris has focus).
        // Its turn lasts until the paste lease finishes so nothing cuts in.
        let text = answer.text.clone();
        let keep = answer.keep.clone();
        cx.spawn(async move |cx| {
            let c_check = c.clone();
            let still_there = cx
                .background_executor()
                .spawn(async move {
                    // Windows: the keyboard back from the app's menu bar first (`leave_menu`).
                    #[cfg(windows)]
                    textbridge::leave_menu(&c_check);
                    textbridge::still_holds(&c_check)
                })
                .await;
            let _ = cx.update(|cx| {
                if press.gave_way(cx) {
                    return;
                }
                if let Err(why) = still_there {
                    drop(press);
                    leave_alone(why, true, &c, cx);
                } else {
                    news("quick fix landing paste");
                    replace_and_say_then(c, text, keep, vec![], Said::Fixed(changed), cx, move || drop(press));
                }
            });
        })
        .detach();
    } else {
        // Asks Accessibility who is in front, off this thread, as above.
        cx.spawn(async move |cx| {
            let c_check = c.clone();
            let in_front = cx.background_executor().spawn(async move { still_in_front(&c_check) }).await;
            let _ = cx.update(|cx| {
                if press.gave_way(cx) {
                    return;
                }
                let landing = unseen(press.at.elapsed(), moved_on(in_front, press.since(&c)));
                match landing {
                    Unseen::Paste => {
                        news("quick fix landing paste");
                        replace_and_say_then(c, answer.text, answer.keep, vec![], Said::Fixed(changed), cx, move || drop(press));
                    }
                    Unseen::Show => {
                        drop(press);
                        left_alone(LeftWhy::TooLate, &c);
                        show_answer(c, answer, cx);
                    }
                    Unseen::Leave(why) => {
                        drop(press);
                        leave_alone(why, true, &c, cx);
                    }
                }
            });
        })
        .detach();
    }
}

/// Where a Quick Fix lands when the box was read by copying: nothing can tell whether the same words
/// are still there.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Unseen {
    /// Nobody has touched anything, and it's soon: they surely are.
    Paste,
    /// The person can tell: the panel shows them the answer, and Replace.
    Show,
    /// They've gone on, to another app or with their typing, however soon: a paste would land where
    /// they are now, or pull them back. So would Replace on a panel, which takes the keyboard as well.
    Leave(LeftWhy),
}

/// Why nothing should take the keyboard, or be pasted, where the person is now.
fn moved_on(in_front: bool, since: Since) -> Option<LeftWhy> {
    match since {
        _ if !in_front => Some(LeftWhy::OtherWindow),
        Since::WentOn => Some(LeftWhy::WentOn),
        Since::Unknown => Some(LeftWhy::NotWatched),
        Since::Nothing => None,
    }
}

fn unseen(took: Duration, moved_on: Option<LeftWhy>) -> Unseen {
    if let Some(why) = moved_on {
        Unseen::Leave(why)
    } else if took < UNCHECKED {
        Unseen::Paste
    } else {
        Unseen::Show
    }
}

/// How long after the press Quick Fix still pastes into a box it can't look at again.
const UNCHECKED: Duration = Duration::from_secs(4);

/// The panel, for a Quick Fix a person should look at before it's pasted.
fn show_answer(c: Captured, answer: crate::model::Answer, cx: &mut App) {
    news("quick fix landing panel");
    notes_live::dismiss(cx);
    let frame = c.field_frame;
    show_with(c, frame, move |captured, cx| OpeningView::with_answer(captured, answer, cx), cx);
}

/// Pastes nothing, or shows nothing, and says why by the text.
fn leave_alone(why: LeftWhy, to_paste: bool, c: &Captured, cx: &mut App) {
    news("quick fix landing left alone");
    let left = Left { why, to_paste, selected: c.scope == textbridge::Scope::Selection };
    notes_live::show(Message::left_alone(left, crate::hotkey::quick_fix_that_works(), left_alone(why, c)), None, c.field_frame, cx);
}

fn left_alone(why: LeftWhy, c: &Captured) -> Told {
    record::told(Line::LeftAlone { why, app: AppName::of(c.app_name.as_deref()) })
}

/// Whether the app Quick Fix read is still the one the person is in. Setup's practice box is Iris's own,
/// written to without the keyboard, so it always counts. Under test the app never is in front, so
/// `pretend moved-on` says when they left.
fn still_in_front(c: &Captured) -> bool {
    if c.own {
        return true;
    }
    if textbridge::under_test() { !pretend(&PRETEND_MOVED_ON) } else { textbridge::still_in_front(c) }
}

static PRETEND_COPIED: AtomicBool = AtomicBool::new(false);
static PRETEND_MOVED_ON: AtomicBool = AtomicBool::new(false);
static PRETEND_TYPED: AtomicBool = AtomicBool::new(false);

fn pretend(what: &AtomicBool) -> bool {
    textbridge::under_test() && what.load(Ordering::Relaxed)
}

/// Under test: `read-by-copying`, Quick Fix can't look at the box again, as in an app that hides its
/// text; `moved-on`, and the person is in another app by the time the answer comes; `typed-on`, or
/// has typed or clicked in the same one.
pub fn pretend_quick(what: &str) -> bool {
    let (copied, moved, typed) = match what {
        "read-by-copying" => (true, false, false),
        "moved-on" => (true, true, false),
        "typed-on" => (true, false, true),
        "read-as-usual" => (false, false, false),
        _ => return false,
    };
    PRETEND_COPIED.store(copied, Ordering::Relaxed);
    PRETEND_MOVED_ON.store(moved, Ordering::Relaxed);
    PRETEND_TYPED.store(typed, Ordering::Relaxed);
    true
}

/// What a paste says once it lands.
pub enum Said {
    /// From the panel. `keys_taken`: something else took the keyboard while it was open.
    Replaced { keys_taken: bool },
    Fixed(usize),
}

/// Pastes `text` over what `captured` read and says so by the text ("replaced", "fixed 3
/// words", with ⌘Z unless that's turned off), or "copied" when it couldn't land (or that it isn't even there). `keep`: the words
/// to watch for being put back; `kept`: the ones whose fix was turned off in the panel, so Iris
/// can offer to leave them alone.
pub fn replace_and_say(captured: Captured, text: String, keep: Vec<(String, String)>, kept: Vec<(String, String)>, said: Said, cx: &mut App) {
    replace_and_say_then(captured, text, keep, kept, said, cx, || {});
}

fn replace_and_say_then(
    captured: Captured,
    text: String,
    keep: Vec<(String, String)>,
    kept: Vec<(String, String)>,
    said: Said,
    cx: &mut App,
    on_done: impl FnOnce() + 'static,
) {
    let frame = captured.field_frame;
    let watched = captured.clone();
    // Quick Fix never took the keyboard, so when the app hasn't got it any more, the person has gone.
    let from = match said {
        Said::Replaced { keys_taken } => crate::paste::Asked::Panel { keys_taken },
        Said::Fixed(_) => crate::paste::Asked::QuickFix,
    };
    crate::paste::replace_then(captured, text, from, cx, move |went, cx| {
        on_done();
        let undo = crate::app::with_settings(|s| s.shows("undoKeys"));
        if went == crate::paste::Went::Pasted {
            // Watch for a word put back (`LearnWords`).
            crate::learn_words::watch(watched, keep, cx);
            let m = match said {
                Said::Replaced { .. } => Message::replaced(undo),
                Said::Fixed(n) => Message::fixed(n, undo),
            };
            notes_live::show(m, Some("undo"), frame, cx);
            crate::learn_words::offer(kept, frame, true, cx);
            crate::update_watch::on_replace_finished(cx);
        } else {
            let m = match went {
                crate::paste::Went::Nowhere(told) => Message::not_copied(told),
                crate::paste::Went::Copied(why) => Message::copied_because(why),
                crate::paste::Went::Pasted => return,
            };
            notes_live::show(m, None, None, cx);
        }
    });
}

/// The model woken (never downloaded) and the tone the panel starts on made ready while the
/// box is read (`AppDelegate.prewarm`), using the already-resolved `bundle` so we never repeat
/// `focused_app` / `app_info` or PE disk reads on the main thread.
fn prewarm_for(bundle: Option<&str>, quick: bool, cx: &mut App) {
    if crate::app::with_settings(|s| s.is_excluded(bundle)) {
        return;
    }
    let mode = if quick {
        Mode::fix()
    } else {
        let start_id = crate::app::with_settings(|s| crate::tones::ToneList::from_settings(s).starting_for(bundle));
        live::current_modes(cx).into_iter().find(|m| m.id == start_id).unwrap_or_else(Mode::fix)
    };
    brain::prewarm(&mode);
}

/// The open shortcut was pressed while Quick Fix was checking: a panel opened since the press
/// (`before`: the one open then, if any), or one is reading the box, has it now, and Quick Fix
/// doesn't paste under it.
fn panel_took_over(before: Option<gpui::WindowId>) -> bool {
    let now = live::open_panel().map(|h| h.window_id());
    (now.is_some() && now != before) || live::panel_on_its_way() || CAPTURING.with(|c| c.get())
}

/// Reads the text box off the main thread (Accessibility / UIA calls block on the other app),
/// reusing the already-resolved `(pid, bundle)` from `resolve_target_fast`, then hands what it
/// read to `then` on the main thread; a problem is said by the text instead, and `then` is dropped.
/// `look_out`: for typing from then on, which only a Quick Fix asks about.
fn capture_resolved(
    target: Option<i32>,
    pid: Option<i32>,
    bundle_id: Option<String>,
    look_out: bool,
    cx: &mut App,
    then: impl FnOnce(Captured, Option<WentOn>, &mut App) + 'static,
) {
    if CAPTURING.with(|c| c.replace(true)) {
        return;
    }
    let job = Job::start(Doing::Read);
    let watch = move || look_out.then(WentOn::watch).flatten();
    // Setup's practice box, in Iris's own window: read directly.
    if let Some(captured) = crate::live_setup::own_capture(target, cx) {
        CAPTURING.with(|c| c.set(false));
        read_done(job, &captured);
        return then(captured, watch(), cx);
    }
    let Some(pid) = pid else {
        CAPTURING.with(|c| c.set(false));
        drop(then);
        explain(CaptureError::NothingToCheck(Nothing::NoApp), None, job, cx);
        return;
    };
    // Refuse excluded apps (password managers, etc.) before touching their AX tree or clipboard,
    // matching Swift's `AppDelegate.captureOrExplain`. We only need `bundle_id` here (zero PE
    // version-info disk read on Windows!); `app_name` is resolved lazily only if actually excluded.
    // The background capture also receives `excluded` so a non-activating overlay (e.g. 1Password
    // Quick Access on macOS) or `read.owner` switch is refused before reading any text.
    #[cfg(any(target_os = "macos", windows))]
    if crate::app::with_settings(|s| s.is_excluded(bundle_id.as_deref())) {
        CAPTURING.with(|c| c.set(false));
        drop(then);
        let (app_name, bundle_id) = textbridge::app_info(pid);
        show_excluded(pid, app_name.as_deref(), bundle_id.as_deref(), None, job, cx);
        return;
    }
    let _ = bundle_id;
    let explicit_target = target.is_some();
    let excluded: Vec<String> = crate::app::with_settings(|s| {
        s.excluded_apps.iter().map(|a| a.bundle_id.clone()).collect()
    });
    cx.spawn(async move |cx| {
        let read = cx
            .background_executor()
            .spawn(async move {
                let read = textbridge::capture_checked(pid, explicit_target, &excluded).map(|captured| (captured, watch()));
                // Its name only when there was nothing to read: the place is what a report needs then.
                #[cfg(target_os = "macos")]
                let pid = textbridge::READ_IN.load(std::sync::atomic::Ordering::SeqCst);
                let name = matches!(read, Err(CaptureError::NothingToCheck(_))).then(|| textbridge::app_info(pid).0).flatten();
                (read, name)
            })
            .await;
        let _ = cx.update(|cx| {
            CAPTURING.with(|c| c.set(false));
            let (read, name) = read;
            match read {
                Ok((mut captured, went_on)) => {
                    // From Iris's own window (words selected in Settings): where it is, asked here
                    // on the main thread, never through Accessibility (`textbridge`'s `Element::app`).
                    #[cfg(target_os = "macos")]
                    if captured.pid == std::process::id() as i32 && let Some(mtm) = objc2::MainThreadMarker::new() {
                        captured.field_frame = textbridge::own_window_frame(mtm);
                    }
                    // What Iris shows by this box stands over its window (`host_level`).
                    if !captured.own {
                        crate::host_level::set_host(captured.pid);
                        ASKED.with_borrow_mut(|a| a.let_in(captured.app_name.as_deref().unwrap_or(&captured.pid.to_string())));
                    }
                    if crate::live_setup::pretend_read_only() {
                        captured.can_replace = false;
                    }
                    if crate::app::with_settings(|s| s.is_excluded(captured.bundle_id.as_deref())) {
                        drop(then);
                        show_excluded(
                            captured.pid,
                            captured.app_name.as_deref(),
                            captured.bundle_id.as_deref(),
                            captured.field_frame,
                            job,
                            cx,
                        );
                        return;
                    }
                    read_done(job, &captured);
                    then(captured, went_on, cx)
                }
                Err(e) => {
                    drop(then);
                    explain(e, name, job, cx)
                }
            }
        });
    })
    .detach();
}

fn read_done(job: Job, c: &Captured) {
    let ms = job.ms();
    job.end(Line::ReadDone { ms, by_copying: !c.own && !c.element_known() });
}

fn read_failed(job: Job, why: ReadWhy, app: Option<&str>) -> Told {
    let ms = job.ms();
    job.end(Line::ReadFailed { why, ms, app: AppName::of(app) })
}

#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
fn show_excluded(pid: i32, app_name: Option<&str>, bundle_id: Option<&str>, frame: Option<[f64; 4]>, job: Job, cx: &mut App) {
    crate::host_level::set_host(pid);
    // Never which app: it's one the person told Iris to stay out of.
    let told = read_failed(job, ReadWhy::TurnedOff, None);
    let icon = excluded_icon(bundle_id);
    notes_live::show(Message::turned_off(app_name, icon, told), Some("excluded"), frame, cx);
}

/// Cached excluded-app toast icon (reused through `riso::PRINTS` instead of allocating a fresh
/// uncached `RenderImage` on every excluded-app trigger).
fn excluded_icon(bundle: Option<&str>) -> Option<crate::riso::Img> {
    let bundle = bundle?;
    let (rgba, n) = crate::app_icon(bundle)?;
    let plate = crate::riso::Plate { w: n as f32, h: n as f32, scale: 1.0 };
    Some(crate::riso::cached(format!("excluded-icon-{bundle}"), &plate, move || rgba))
}

thread_local!(static ASKED: std::cell::RefCell<Asked> = Default::default());

/// A read that found nothing to check, said by the text (`captureOrExplain`).
fn explain(e: CaptureError, name: Option<String>, job: Job, cx: &mut App) {
    match e {
        // Setup asks for the permission.
        CaptureError::NotTrusted => {
            read_failed(job, ReadWhy::NotAllowed, None);
            news("needs Accessibility");
            crate::live_setup::show(cx);
        }
        CaptureError::SecureField => notes_live::show(Message::password(read_failed(job, ReadWhy::Password, None)), None, None, cx),
        CaptureError::NothingToCheck(why) => {
            let told = read_failed(job, ReadWhy::Nothing(why), name.as_deref());
            let message = if why == Nothing::ClipboardHeld {
                Message::not_copied(told)
            } else {
                Message::nothing_to_read_trigger(crate::app::with_settings(|s| s.open_shortcut), told)
            };
            notes_live::show(message, None, None, cx)
        }
        // `app_access`: allowed, but not in this app.
        CaptureError::NotAllowedHere { pid, app_name, asking } => {
            crate::host_level::set_host(pid);
            // An app without a name still has to be told from the others.
            let key = app_name.clone().unwrap_or_else(|| pid.to_string());
            let why = ASKED.with_borrow_mut(|a| a.refused(&key, asking.is_some()));
            news(match why {
                Refusal::Asking => "the Mac is asking about this app",
                Refusal::AskedBefore => "not allowed in this app: the Mac asked before",
                Refusal::NotListed => "not allowed in this app",
            });
            let name = app_name.as_deref();
            let told = read_failed(job, if asking.is_some() { ReadWhy::BeingAsked } else { ReadWhy::NotInThisApp }, name);
            match (asking, why) {
                (Some(question), _) => return notes_live::show_under(Message::mac_asking(name, told), question, cx),
                (None, Refusal::AskedBefore) => notes_live::show(Message::asked_before(name, told), None, None, cx),
                (None, _) => notes_live::show(Message::not_allowed_here(name, told), None, None, cx),
            }
            // A slow Mac puts its question up later than the read waits: say the right thing then.
            #[cfg(target_os = "macos")]
            cx.spawn(async move |cx| {
                let Some(question) = cx.background_executor().spawn(async { textbridge::mac_is_asking(2500) }).await else { return };
                let _ = cx.update(|cx| {
                    ASKED.with_borrow_mut(|a| a.refused(&key, true));
                    notes_live::show_under(Message::mac_asking(app_name.as_deref(), told), question, cx)
                });
            })
            .detach();
        }
        CaptureError::Excluded { pid, app_name, bundle_id } => {
            show_excluded(pid, app_name.as_deref(), bundle_id.as_deref(), None, job, cx);
        }
    }
}

/// The panel for `captured`, on the tone it starts on. Dispatches `brain::check_early` BEFORE
/// screen geometry and OS window / swapchain creation so LLM prefill overlaps panel startup.
fn show(captured: Captured, cold: bool, cx: &mut App) {
    // One is on its way already: no early check for a panel that won't open.
    if live::panel_on_its_way() {
        news("panel: one is already on its way");
        return;
    }
    let modes = live::current_modes(cx);
    let start_id = if crate::mock::on() {
        "fix".into()
    } else {
        crate::app::with_settings(|s| crate::tones::ToneList::from_settings(s).starting_for(captured.bundle_id.as_deref()))
    };
    let starting = modes.iter().position(|m| m.id == start_id).unwrap_or(0);
    let mode = modes.get(starting).cloned().unwrap_or_else(Mode::fix);
    let early = (brain::get(cx).is_some() && !live::has_cached_answer(&captured.text, &mode, cx))
        .then(|| brain::check_early(&captured.text, &mode, false));
    let frame = captured.field_frame;
    show_with(
        captured,
        frame,
        move |captured, cx| OpeningView::for_captured_with_early(captured, starting, early, cold, cx),
        cx,
    );
}

/// Opens the panel window with its text box's corner where the scene's box is, pre-sized from
/// `paper_guess` so long drafts never trigger a frame-1 resize.
fn show_with(captured: Captured, frame: Option<[f64; 4]>, make: impl FnOnce(Captured, &mut Context<OpeningView>) -> OpeningView + 'static, cx: &mut App) {
    if live::panel_on_its_way() {
        news("panel: one is already on its way");
        return;
    }
    // Under test nothing opens on someone's screen: a box off the test display (or none, which
    // would mean the pointer) becomes the test display's own spot for the panel.
    let frame = match crate::test_display() {
        Some((dx, dy)) if textbridge::under_test() && !frame.is_some_and(|[x, y, _, _]| crate::on_test_display(x, y)) => {
            news(&format!("panel: {frame:?} is off the test display; opening on it"));
            Some([dx + 220.0, dy + 360.0, 560.0, 58.0])
        }
        _ => frame,
    };
    // The pointer is on someone's screen: under test, a spot on the test display stands in.
    let pointer = match crate::test_display() {
        Some((dx, dy)) if textbridge::under_test() => (dx + 600.0, dy + 600.0),
        _ => crate::menubar::pointer(),
    };
    let at = frame.map_or(pointer, |[x, y, _, _]| (x, y));
    let placement = crate::app::with_settings(|s| s.placement);
    // `PanelController.show`: above or below the box as set (the other side when there's no
    // room), or by the pointer; kept on the screen.
    let visible = crate::visible_frame_at(at.0, at.1);
    crate::panel::set_width(crate::panel::width_for_screen(visible[2] as f32));
    crate::opening::set_show_flower(visible[2] >= 740.0);
    let paper_guess = crate::panel::paper_guess(&captured.text, visible[3] as f32);
    let ((x, y), below) = crate::opening::screen_place(frame, placement == crate::store::Placement::BelowField,
        placement == crate::store::Placement::NearPointer, pointer, visible, paper_guess as f64);
    if below {
        news("panel below the box");
    }
    // The paper stands where Swift's would; the window round it (the flower's room and the
    // shadow's, 900×460) is kept on the screen, its drawing shifted back by as much, so a box near
    // the screen's edge never hangs the window off it.
    let [vx, vy, vw, vh] = visible;
    let sw = crate::opening::SCENE.0 as f64;
    let nx = if vw >= sw { x.clamp(vx, vx + vw - sw) } else { vx };
    // Sized up front for a long draft, by the rule `OpeningView::room` grows it by.
    let stand = crate::opening::Stand::on_screen(y as f32, vy as f32, vh as f32);
    let stand = stand.grown_for(paper_guess, vy as f32, vh as f32).unwrap_or(stand);
    let (shift, above) = ((x - nx) as f32, stand.above);
    let origin = point(px(nx as f32), px(stand.y));
    // What stands by the box goes first: it would lie on the panel, over Replace.
    crate::learn_words::close(cx);
    notes_live::make_room([nx, stand.y as f64, sw, stand.h as f64], cx);
    news(&format!("panel open: {} chars from {}", captured.text.chars().count(), captured.app_name.clone().unwrap_or_else(|| "an app".into())));
    // Over the window that holds the box, when that stands above Iris's own level.
    let host = (!captured.own).then_some(captured.pid);
    let dress = move |window: &mut Window| {
        if let Some(pid) = host {
            crate::host_level::raise(window, Some(pid), frame);
        }
    };
    let make = move |cx: &mut Context<OpeningView>| OpeningView { shift, above, ..make(captured, cx) };
    let slot = Some(&live::PANEL_OPENING);
    crate::open_opening_sized(origin, stand.h, crate::takes_keys(), slot, dress, cx, make, |h, cx| {
        // Unless it closed itself in its first moments (then there's no panel to remember).
        if h.update(cx, |_, _, _| ()).is_ok() {
            live::set_open_panel(Some(h));
        }
    });
}

/// The model isn't here yet: says so by the text. True when it said so.
fn said_not_downloaded(cx: &mut App) -> bool {
    if crate::live_setup::chosen_on_disk(cx) {
        return false;
    }
    let id = crate::live_setup::chosen_id(cx);
    let name = id.as_deref().map(|id| crate::model_compare::spec(id).name).unwrap_or("This model");
    let detail = crate::words::ws(format!("{name} isn't on this Mac yet. Open Settings › Model & memory to download it."));
    let told = not_ready(id.as_deref(), ModelWhy::NotDownloaded);
    notes_live::show(Message::problem("model not downloaded", &detail, told), None, None, cx);
    true
}

fn not_ready(id: Option<&str>, why: ModelWhy) -> Told {
    record::told(Line::ModelFailed { model: Model::of(id.unwrap_or("")), why, number: None, part: None })
}

/// The chosen drive isn't connected: says so by the text (never "not downloaded", never setup)
/// and looks for the drive again. True when it said so.
fn said_away(cx: &mut App) -> bool {
    if crate::live_place::away(cx).is_none() {
        // Nothing chosen looks at nothing; a chosen drive is looked at off this thread.
        crate::live_place::refresh(cx);
        return false;
    }
    // Away as last seen: looked at again now, so a drive plugged back in works on this press.
    crate::live_place::look_now(cx);
    let Some(drive) = crate::live_place::away(cx) else { return false };
    let told = not_ready(crate::live_setup::chosen_id(cx).as_deref(), ModelWhy::Away);
    notes_live::show(Message::problem(crate::place::AWAY_LEAD, &crate::place::away_sentence(&drive), told), None, None, cx);
    true
}

#[cfg(test)]
mod tests {
    use super::{CAPTURING, LeftWhy, Pressed, QUICK_FIXING, Turn, Unseen, capture_resolved, fix_read, is_busy, moved_on, running, still_in_front, unseen};
    use crate::brain::stand_in::{captured, failed, finished, hear, start, stopped};
    use crate::live;
    use crate::went_on::{Since, WentOn};
    use gpui::{App, TestAppContext};
    use std::time::{Duration, Instant};

    fn pressed() -> Pressed {
        Pressed { turn: Turn::take().expect("nothing is running"), at: Instant::now(), panel_before: None, went_on: WentOn::watch() }
    }

    /// Another Quick Fix has begun, though the one running hasn't ended.
    fn newer_one_begins() -> Turn {
        QUICK_FIXING.set(None);
        Turn::take().unwrap()
    }

    fn nothing_shown(cx: &mut TestAppContext) {
        cx.run_until_parked();
        assert!(cx.windows().is_empty() && !live::panel_on_its_way(), "nothing of the old one is shown");
    }

    /// Quick Fix stopped by a panel that was open before it (its next tone, or Try again) opens no
    /// second panel and says nothing, and the next Quick Fix works. It did nothing more until Iris
    /// was opened again.
    #[gpui::test]
    fn a_stopped_quick_fix_ends_quietly_and_the_next_one_works(cx: &mut TestAppContext) {
        let helper = cx.update(start);
        for n in 1..=2 {
            cx.update(|cx| fix_read(captured("i has a apple."), pressed(), cx));
            assert_eq!(helper.checks().len(), n);
            assert!(is_busy());
            cx.update(|cx| hear(stopped(helper.newest()), cx));
            assert!(!is_busy());
            nothing_shown(cx);
        }
    }

    /// However an old one ends, a newer one goes on running, and has the note and the box to itself.
    #[gpui::test]
    fn a_quick_fix_that_ends_after_a_newer_one_began_lands_nowhere(cx: &mut TestAppContext) {
        let helper = cx.update(start);
        for how in ["stopped", "failed", "finished"] {
            cx.update(|cx| fix_read(captured("i has a apple."), pressed(), cx));
            let newer = newer_one_begins();
            let old = helper.newest();
            cx.update(|cx| hear(match how {
                "stopped" => stopped(old),
                "failed" => failed(old),
                _ => finished(old, "fix", "I have an apple."),
            }, cx));
            nothing_shown(cx);
            assert!(running(newer.0), "{how}: the newer one still runs");
            drop(newer);
            assert!(!is_busy());
        }
    }

    /// Between its answer and the paste, a Quick Fix asks the other app who is in front. One that begins
    /// meanwhile has the box, and "checking…" isn't said for the old one either.
    #[gpui::test]
    fn a_quick_fix_about_to_land_gives_way_to_a_newer_one(cx: &mut TestAppContext) {
        let helper = cx.update(start);
        cx.update(|cx| fix_read(captured("i has a apple."), pressed(), cx));
        let mut answer = finished(helper.newest(), "fix", "I have an apple.");
        answer["result"]["verdict"] = serde_json::Value::Null;
        cx.update(|cx| hear(answer, cx));
        assert!(is_busy(), "it's asking");
        let newer = newer_one_begins();
        nothing_shown(cx);
        assert!(running(newer.0));
        drop(newer);
        cx.update(|cx| fix_read(captured("teh end"), pressed(), cx));
        let newer = newer_one_begins();
        cx.executor().advance_clock(Duration::from_millis(200));
        nothing_shown(cx);
        drop(newer);
    }

    /// The panel's shortcut finding nothing to read, or anything else ending without having begun it,
    /// leaves the Quick Fix that's running alone: a second one could start over it.
    #[gpui::test]
    fn a_failed_read_ends_only_the_quick_fix_it_was_for(cx: &mut TestAppContext) {
        let _helper = cx.update(start);
        let read = |cx: &mut App, turn: Option<Turn>| capture_resolved(None, None, None, true, cx, move |_, _, _| drop(turn));
        let fixing = Turn::take().unwrap();
        cx.update(|cx| read(cx, None));
        assert!(running(fixing.0) && Turn::take().is_none(), "it's still its turn");
        drop(fixing);
        cx.update(|cx| read(cx, Some(Turn::take().unwrap())));
        assert!(!is_busy(), "a Quick Fix with nothing to read is over");
    }

    /// The answers a person should look at first are the slowest ones, and the panel takes the keyboard:
    /// it doesn't open over somebody who has gone on. Nor does the one with Try again, which says what
    /// went wrong in a note instead. (Here the app Iris read is never in front.)
    #[gpui::test]
    fn no_panel_opens_over_somebody_who_has_moved_on(cx: &mut TestAppContext) {
        let helper = cx.update(start);
        for how in ["heavy", "translated", "read-only", "failed"] {
            let mut c = captured("i has a apple.");
            c.text = format!("{how}: i has a apple."); // an answer that's kept would come at once
            c.can_replace = how != "read-only";
            cx.update(|cx| fix_read(c, pressed(), cx));
            let mut answer = finished(helper.newest(), "fix", "I have an apple.");
            answer["result"]["verdict"] = if how == "heavy" { "heavy".into() } else { serde_json::Value::Null };
            answer["result"]["translated"] = (how == "translated").into();
            cx.update(|cx| hear(if how == "failed" { failed(helper.newest()) } else { answer }, cx));
            assert!(is_busy(), "{how}: it's asking who is in front");
            cx.run_until_parked();
            assert!(live::open_panel().is_none() && !live::panel_on_its_way(), "{how}: a panel opened");
            assert!(!is_busy(), "{how}: and the next Quick Fix works");
        }
    }

    /// However a press is lost, the next one works.
    #[gpui::test]
    fn no_way_to_lose_a_quick_fix_leaves_it_running(cx: &mut TestAppContext) {
        let helper = cx.update(start);
        // Another read is under way, so this one never begins.
        CAPTURING.set(true);
        let turn = Turn::take().unwrap();
        cx.update(|cx| capture_resolved(None, None, None, true, cx, move |_, _, _| drop(turn)));
        CAPTURING.set(false);
        assert!(!is_busy());
        // Its check is called off, and nobody hears of it again.
        cx.update(|cx| fix_read(captured("i has a apple."), pressed(), cx));
        assert!(is_busy());
        crate::brain::cancel(helper.newest());
        assert!(!is_busy());
    }

    /// Setup's practice box takes its fix whichever window is in front: nothing is pasted anywhere.
    #[test]
    fn the_practice_box_is_always_there() {
        let mut c = captured("i has a apple.");
        assert!(!still_in_front(&c));
        c.own = true;
        assert!(still_in_front(&c));
    }

    /// A finished answer is never thrown away because it took long: it's shown, for the person to
    /// paste. And however soon it comes, it's never put in another app they've gone on to, or where
    /// they're typing now.
    #[test]
    fn an_answer_nobody_can_check_lands_only_where_nobody_has_touched_anything() {
        for (secs, untouched) in [(0.3, Unseen::Paste), (3.9, Unseen::Paste), (4.0, Unseen::Show), (60.0, Unseen::Show)] {
            let took = Duration::from_secs_f32(secs);
            assert_eq!(unseen(took, moved_on(true, Since::Nothing)), untouched);
            assert_eq!(unseen(took, moved_on(true, Since::WentOn)), Unseen::Leave(LeftWhy::WentOn));
            assert_eq!(unseen(took, moved_on(true, Since::Unknown)), Unseen::Leave(LeftWhy::NotWatched));
            for since in [Since::Nothing, Since::WentOn, Since::Unknown] {
                assert_eq!(unseen(took, moved_on(false, since)), Unseen::Leave(LeftWhy::OtherWindow));
            }
        }
    }
}
