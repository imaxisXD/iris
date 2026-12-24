//! The messages Iris leaves by your text, live (`Toast.show`): one at a time, on a slip of
//! paper above the text box's top right corner (`FloatingNote.origin`), for as long as the
//! message stays, never taking the keyboard. A message whose switch is off in Settings
//! (`hidden_notes`) still clears the one before it.

use std::time::{Duration, Instant};

use gpui::*;

use crate::live::news;
use crate::toast::{self, Message};

/// Non-activating transparent popup options shared by floating notes, menu bar hints, and Keep-word prompts.
pub(crate) fn popup_options(origin: Point<Pixels>, size: Size<Pixels>) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds { origin, size })),
        titlebar: None,
        focus: false,
        show: true,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        ..Default::default()
    }
}

/// `FloatingNote.fadeIn` / `fadeOut`: fades in over 0.15 s, out over 0.12 s, scheduling frames while active.
pub(crate) fn fade_alpha(born: Instant, leaving: Option<Instant>, window: &mut Window) -> f32 {
    let slow = crate::parts::slow();
    let alpha = match leaving {
        Some(l) => 1.0 - crate::parts::ds_curve(l.elapsed().as_secs_f32() / slow / 0.12),
        None => crate::parts::ds_curve(born.elapsed().as_secs_f32() / slow / 0.15),
    };
    if leaving.is_some() || born.elapsed().as_secs_f32() < 0.2 * slow {
        window.request_animation_frame();
    }
    alpha
}

/// Starts a floating popup's fade-out and removes its window once the fade finishes.
pub(crate) fn fade_out<V: Render + 'static>(handle: WindowHandle<V>, mark_leaving: impl FnOnce(&mut V), cx: &mut App) {
    let _ = handle.update(cx, |v, _, cx| {
        mark_leaving(v);
        cx.notify();
    });
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_secs_f32(0.13 * crate::parts::slow())).await;
        let _ = cx.update(|cx| handle.update(cx, |_, window, _| window.remove_window()));
    })
    .detach();
}

thread_local! {
    static SHOWN: std::cell::RefCell<Option<(AnyWindowHandle, u64)>> = const { std::cell::RefCell::new(None) };
    /// Where the message showing (or on its way) stands: x, y, width, height.
    static STANDS: std::cell::Cell<[f64; 4]> = const { std::cell::Cell::new([0.0; 4]) };
    static NEXT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static OPENING: crate::winopen::Slot = const { crate::winopen::Slot::new() };
}

/// The room round the paper (`.padding(14)`), for its shadow.
const PAD: f32 = 14.0;

struct NoteView {
    message: Message,
    born: std::time::Instant,
    /// Going: when it started fading out.
    leaving: Option<std::time::Instant>,
    /// Its button's pointer and press.
    anim: std::rc::Rc<std::cell::RefCell<crate::interact::Anim>>,
}

impl Render for NoteView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::riso::let_go_of_last_frame(window);
        let alpha = fade_alpha(self.born, self.leaving, window);
        let scale = window.scale_factor();
        let paper = if let Some(fix) = self.message.button.filter(|_| self.leaving.is_none()) {
            let (anim, app) = (self.anim.clone(), self.message.label.clone());
            let press = crate::interact::act(move |_, cx| {
                news("note: button");
                dismiss(cx);
                crate::live_guide::open(fix.help(app.as_deref()), cx);
            });
            crate::interact::build(&anim, crate::live_slip::reduce_motion(), window, cx, || toast::toast_with(&self.message, scale, press))
        } else {
            toast::toast(&self.message, scale)
        };
        div().size_full().opacity(alpha).child(div().p(px(PAD)).child(paper))
    }
}

thread_local! {
    /// The watch for the next click or key, while a problem message is up.
    static WATCH: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

/// Puts away the message showing, if any: it fades out, then goes.
pub fn dismiss(cx: &mut App) {
    OPENING.with(crate::winopen::Slot::cancel);
    if let Some(id) = WATCH.with(|w| w.take()) {
        crate::monitor::stop(id);
    }
    if let Some((h, _)) = SHOWN.with(|s| s.borrow_mut().take()) {
        match h.downcast::<NoteView>() {
            Some(view) => fade_out(view, |v| v.leaving = Some(Instant::now()), cx),
            None => {
                let _ = h.update(cx, |_, window, _| window.remove_window());
            }
        }
    }
}

/// Puts away the message showing if it stands on `place`, where a panel is about to open: over the
/// panel it covered the row with the button. One elsewhere (news under the flower) stays.
pub fn make_room(place: [f64; 4], cx: &mut App) {
    if overlaps(STANDS.with(std::cell::Cell::get), place) {
        dismiss(cx);
    }
}

/// Whether two places on the screen (x, y, width, height) share any of it.
pub fn overlaps([ax, ay, aw, ah]: [f64; 4], [bx, by, bw, bh]: [f64; 4]) -> bool {
    ax < bx + bw && bx < ax + aw && ay < by + bh && by < ay + ah
}

/// Clamps a floating note window's origin to the anchor display's visible frame `[vx, vy, vw, vh]`.
/// Keeps the note's paper on screen horizontally (allowing shadow `pad` overhang) and keeps its top
/// below the display's menu bar / top edge `vy` even on displays stacked above the primary (`vy < 0`).
pub fn clamp_note_origin(origin: (f64, f64), ww: f32, wh: f32, pad: f32, visible: [f64; 4]) -> (f64, f64) {
    let [vx, vy, vw, vh] = visible;
    let (x_lo, x_hi) = (vx - pad as f64, vx + vw - ww as f64 + pad as f64);
    let x = if x_hi >= x_lo { origin.0.clamp(x_lo, x_hi) } else { x_lo };
    let (y_lo, y_hi) = (vy, vy + vh - wh as f64);
    let y = if y_hi >= y_lo { origin.1.clamp(y_lo, y_hi) } else { y_lo };
    (x, y)
}

/// How long a message under the Mac's own question stays once the question is answered: time to
/// press its button, no more.
const AFTER_ANSWER: Duration = Duration::from_secs(6);

/// Shows `message` under the Mac's own question (`question`: where its box is), clear of its
/// buttons, and puts it away soon after the question is answered.
pub fn show_under(message: Message, [x, y, w, h]: [f64; 4], cx: &mut App) {
    const GAP: f64 = 14.0;
    let (mw, mh) = toast::size(&message);
    let (mw, mh) = (mw as f64, mh as f64);
    // `show` stands a message on its box's top right corner.
    show_while(message, None, Some([x + (w - mw) / 2.0, y + h + GAP + mh + PAD as f64 - 4.0, mw, 1.0]), true, cx);
}

/// Shows `message` by the text box at `near` (screen points, top-left origin), or by the
/// pointer. `note` names the switch that can turn it off ("undo", "undoKeys", "checking",
/// "clean", "excluded").
pub fn show(message: Message, note: Option<&str>, near: Option<[f64; 4]>, cx: &mut App) {
    show_while(message, note, near, false, cx);
}

/// `show`; `question`: the message is about the Mac's own question, and goes when that has gone.
fn show_while(message: Message, note: Option<&str>, near: Option<[f64; 4]>, question: bool, cx: &mut App) {
    dismiss(cx);
    news(&format!("note {}", toast::spoken(&message)));
    if let Some(n) = note
        && !crate::app::with_settings(|s| s.shows(n))
    {
        return;
    }
    let (w, h) = toast::size(&message);
    let (ww, wh) = (w + 2.0 * PAD, h + 2.0 * PAD);
    // The point the message belongs to: the box, or the pointer. Its screen keeps it in view.
    let pointer = if near.is_none() && !crate::textbridge::under_test() { Some(crate::menubar::pointer()) } else { None };
    let origin = match near {
        // Its right edge 14 past the box's, its bottom 4 into the box's top.
        Some([x, y, bw, _]) => (x + bw - ww as f64 + PAD as f64, y + 4.0 - wh as f64),
        // Under test, never by the pointer (it's on someone's screen): the test display's middle.
        None if crate::textbridge::under_test() => {
            let (x, y) = crate::test_display().map(|(x, y)| (x + 960.0, y + 540.0)).unwrap_or((200.0, 200.0));
            (x - ww as f64 / 2.0, y - wh as f64 / 2.0)
        }
        None => {
            let (px_, py) = pointer.unwrap_or_default();
            (px_ - ww as f64 / 2.0, py - 8.0 - wh as f64)
        }
    };
    // Kept on its screen both sideways and vertically (supporting displays above the primary
    // where `vy < 0`). Its shadow's margin may hang over the left/right edge, never the paper.
    let anchor = match (near, pointer) {
        (Some([x, y, bw, bh]), _) => Some((x + bw / 2.0, y + bh / 2.0)),
        (None, Some(p)) => Some(p),
        _ => None,
    };
    let origin = match anchor {
        Some((ax, ay)) => clamp_note_origin(origin, ww, wh, PAD, crate::visible_frame_at(ax, ay)),
        None => (origin.0, origin.1.max(25.0)),
    };
    // Under test nothing opens on someone's screen: a place off the test display becomes its middle.
    let origin = match crate::test_display() {
        Some((dx, dy)) if crate::textbridge::under_test() && !crate::on_test_display(origin.0, origin.1) => {
            (dx + 960.0 - ww as f64 / 2.0, dy + 540.0 - wh as f64 / 2.0)
        }
        _ => origin,
    };
    let stays = message.stays();
    let warning = message.kind == toast::Kind::Warning;
    let stands = [origin.0, origin.1, ww as f64, wh as f64];
    STANDS.with(|s| s.set(stands));
    // By the text, that's where the question about a word is too: one at a time.
    crate::learn_words::make_room(stands, cx);
    let options = popup_options(point(px(origin.0 as f32), px(origin.1 as f32)), size(px(ww), px(wh)));
    let build = move |window: &mut Window, cx: &mut App| {
        crate::no_system_shadow(window);
        crate::never_takes_keys(window);
        crate::host_level::raise(window, None, near);
        cx.new(|_| NoteView { message, born: Instant::now(), leaving: None, anim: Default::default() })
    };
    crate::winopen::open(cx, Some(&OPENING), options, build, move |handle, cx| {
        let id = NEXT.with(|n| {
            n.set(n.get() + 1);
            n.get()
        });
        let any: AnyWindowHandle = handle.into();
        SHOWN.with(|s| *s.borrow_mut() = Some((any, id)));
        // A problem stays until the next click or key (watched, never swallowed); never under test,
        // where those clicks and keys are someone's work.
        if warning && !crate::textbridge::under_test() {
            WATCH.with(|w| {
                w.set(Some(crate::monitor::watch_once(crate::monitor::Watch::ClicksAndKeys, cx, move |cx| {
                    if SHOWN.with(|s| s.borrow().as_ref().map(|x| x.1)) == Some(id) {
                        dismiss(cx);
                    }
                })));
            });
        }
        let still_up = move || SHOWN.with(|s| s.borrow().as_ref().map(|x| x.1)) == Some(id);
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_secs_f32(stays)).await;
            cx.update(|cx| {
                if still_up() {
                    dismiss(cx);
                }
            });
        })
        .detach();
        #[cfg(target_os = "macos")]
        if question {
            cx.spawn(async move |cx| {
                while still_up() {
                    if cx.background_executor().spawn(async { crate::textbridge::mac_is_asking(400) }).await.is_none() {
                        break;
                    }
                    cx.background_executor().timer(Duration::from_millis(400)).await;
                }
                cx.background_executor().timer(AFTER_ANSWER).await;
                cx.update(|cx| {
                    if still_up() {
                        news("note: the Mac's question was answered");
                        dismiss(cx);
                    }
                });
            })
            .detach();
        }
        #[cfg(not(target_os = "macos"))]
        let _ = question;
    });
}

#[cfg(test)]
mod tests {
    /// A message by the box is in the way of the panel above it; news in the corner isn't, and
    /// neither is one the panel only touches.
    #[test]
    fn only_a_message_where_the_panel_opens_is_in_its_way() {
        let panel = [2528.0, 1687.0, 900.0, 460.0];
        assert!(super::overlaps([2950.0, 1990.0, 300.0, 70.0], panel), "\u{201C}replaced\u{201D}, on the box's top right corner");
        assert!(super::overlaps([3400.0, 2100.0, 300.0, 70.0], panel), "half off its edge");
        assert!(!super::overlaps([3428.0, 1687.0, 300.0, 70.0], panel), "beside it");
        assert!(!super::overlaps([3300.0, 1137.0, 340.0, 90.0], panel), "news at the top of the screen");
        assert!(!super::overlaps([0.0; 4], panel), "none shown yet");
    }
}
