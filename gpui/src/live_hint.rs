//! The note under the menu bar flower (`MenuBarHint`): "find me up here" and the keys that open
//! Iris, said once when setup finishes (or other news from the menu bar). It hangs from the
//! flower by its tail for eight seconds, fading in and out as the messages do, and goes at once
//! on a click anywhere. Never takes the keyboard. Windows has no menu bar: there the news is a
//! message standing on the taskbar by the clock (`show`).
#![cfg_attr(windows, allow(dead_code, unused_imports))]

use std::time::{Duration, Instant};

use gpui::*;

use crate::live::news;

/// Room round the note for its shadow (`StatusMenu.shadowRoom`).
const SIDE: f32 = 30.0;
const BOTTOM: f32 = 34.0;

struct HintView {
    keys: Vec<String>,
    lead: Option<String>,
    detail: Option<String>,
    tail_offset: f32,
    born: Instant,
    leaving: Option<Instant>,
}

impl Render for HintView {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        crate::riso::let_go_of_last_frame(window);
        let alpha = crate::notes_live::fade_alpha(self.born, self.leaving, window);
        let keys: Vec<&str> = self.keys.iter().map(String::as_str).collect();
        let note = crate::toast::hint_with(&keys, self.lead.as_deref(), self.detail.as_deref(), self.tail_offset, window.scale_factor());
        div().size_full().opacity(alpha).child(div().pl(px(SIDE)).child(note))
    }
}

thread_local! {
    static SHOWN: std::cell::RefCell<Option<(WindowHandle<HintView>, u64)>> = const { std::cell::RefCell::new(None) };
    static NEXT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static WATCH: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
    static OPENING: crate::winopen::Slot = const { crate::winopen::Slot::new() };
}

/// Lets the note go: it fades out, then its window goes.
pub fn close(cx: &mut App) {
    OPENING.with(crate::winopen::Slot::cancel);
    if let Some(id) = WATCH.with(|w| w.take()) {
        crate::monitor::stop(id);
    }
    let Some((h, _)) = SHOWN.with(|s| s.borrow_mut().take()) else { return };
    crate::notes_live::fade_out(h, |v| v.leaving = Some(Instant::now()), cx);
}

/// "find me up here", with the keys that open Iris.
pub fn find_me(cx: &mut App) {
    let t = crate::app::with_settings(|s| s.open_shortcut);
    match t {
        crate::store::Trigger::Keys(_) => show(crate::keys::trigger_caps(t), None, None, cx),
        crate::store::Trigger::TapTwice(k) => {
            let detail = match k.side() {
                Some(side) => format!("In any text box, double-tap {side}"),
                None => "In any text box, double-tap".into(),
            };
            show(vec![crate::keys::single_key_cap(k).to_string()], None, Some(detail), cx)
        }
        crate::store::Trigger::Hold(k) => {
            let detail = match k.side() {
                Some(side) => format!("In any text box, hold {side}"),
                None => "In any text box, hold".into(),
            };
            show(vec![crate::keys::single_key_cap(k).to_string()], None, Some(detail), cx)
        }
    }
}

/// Hangs the note from the flower: `lead` and `detail` in place of "find me up here" and "In
/// any text box, press" for other news.
pub fn show(keys: Vec<String>, lead: Option<String>, detail: Option<String>, cx: &mut App) {
    // Windows: no menu bar to hang from; the news is a message standing on the taskbar at the
    // bottom right, by the clock where Iris's icon is.
    #[cfg(windows)]
    {
        let lead = lead.unwrap_or_else(|| "find me by the clock".into());
        let detail = detail.unwrap_or_else(|| "In any text box, press".into());
        let [vx, vy, vw, vh] = crate::visible_frame_at(1.0, 1.0);
        let corner = [vx + vw - 13.0, vy + vh - 8.0, 1.0, 1.0];
        crate::notes_live::show(crate::toast::Message::news(&lead, &detail, keys, 8.0), None, Some(corner), cx);
        return;
    }
    #[cfg(not(windows))]
    show_under_flower(keys, lead, detail, cx)
}

#[cfg(not(windows))]
fn show_under_flower(keys: Vec<String>, lead: Option<String>, detail: Option<String>, cx: &mut App) {
    // If the user hid the menu bar flower (and no test anchor is set), there's no flower to
    // hang a note from: skip "find me up here", and show other alerts as a clean top-right note.
    #[cfg(target_os = "macos")]
    if std::env::var("IRIS_SLIP_ANCHOR").is_err() && !crate::menubar::is_visible() {
        let Some(lead) = lead else { return };
        let detail = detail.unwrap_or_default();
        let [vx, vy, vw, _] = crate::visible_frame_at(1.0, 1.0);
        let corner = [vx + vw - 13.0, vy + 20.0, 1.0, 1.0];
        crate::notes_live::show(crate::toast::Message::news(&lead, &detail, keys, 8.0), None, Some(corner), cx);
        return;
    }
    close(cx);
    let [x, y, w, h] = crate::menubar::anchor();
    let refs: Vec<&str> = keys.iter().map(String::as_str).collect();
    let (nw, nh) = crate::toast::hint_size(&refs, lead.as_deref().unwrap_or("find me up here"), detail.as_deref().unwrap_or("In any text box, press"));
    let (ww, wh) = (nw + 2.0 * SIDE, nh + BOTTOM);
    // Centred under the flower, clamped inside the screen's visible frame with `tail_offset`
    // pointing straight back at the flower so right-edge menu bar items never clip the keycaps.
    let [vx, vy, vw, _] = crate::visible_frame_at(x + w / 2.0, y + h);
    let (origin_x, tail_offset) = clamp_hint_x(x + w / 2.0, nw, ww, vx, vw);
    let origin_y = (y + h + 2.0).max(vy);
    let origin = point(px(origin_x as f32), px(origin_y as f32));
    news(&format!("menu bar note: {}", lead.as_deref().unwrap_or("find me up here")));
    let options = crate::notes_live::popup_options(origin, size(px(ww), px(wh)));
    let build = move |window: &mut Window, cx: &mut App| {
        crate::no_system_shadow(window);
        crate::never_takes_keys(window);
        cx.new(|_| HintView { keys, lead, detail, tail_offset, born: Instant::now(), leaving: None })
    };
    crate::winopen::open(cx, Some(&OPENING), options, build, |handle, cx| {
        let id = NEXT.with(|n| {
            n.set(n.get() + 1);
            n.get()
        });
        SHOWN.with(|s| *s.borrow_mut() = Some((handle, id)));
        let current = move || SHOWN.with(|s| s.borrow().as_ref().map(|x| x.1)) == Some(id);
        // Any click goes (watched, never swallowed); never under test, where clicks are someone's.
        if !crate::textbridge::under_test() {
            WATCH.with(|w| {
                w.set(Some(crate::monitor::watch_once(crate::monitor::Watch::Clicks, cx, move |cx| {
                    if current() {
                        close(cx);
                    }
                })));
            });
        }
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_secs_f32(8.0 * crate::parts::slow())).await;
            cx.update(|cx| {
                if current() {
                    close(cx);
                }
            });
        })
        .detach();
    });
}

/// Pure horizontal clamping for the menu bar note: keeps the paper (`[x + SIDE .. x + SIDE + nw]`)
/// inside `[vx + 8, vx + vw - 8]` and returns `(origin_x, tail_offset)` so the tail still points
/// at `anchor_cx` near screen edges.
pub(crate) fn clamp_hint_x(anchor_cx: f64, note_w: f32, win_w: f32, vx: f64, vw: f64) -> (f64, f32) {
    const MARGIN: f64 = 8.0;
    let side = SIDE as f64;
    let ideal_x = anchor_cx - win_w as f64 / 2.0;
    let min_x = vx + MARGIN - side;
    let max_x = vx + vw - MARGIN - win_w as f64 + side;
    let clamped_x = if max_x >= min_x {
        ideal_x.clamp(min_x, max_x)
    } else {
        vx + (vw - win_w as f64) / 2.0
    };
    let max_off = ((note_w as f64 / 2.0) - 22.0).max(0.0);
    let tail_offset = (ideal_x - clamped_x).clamp(-max_off, max_off) as f32;
    (clamped_x, tail_offset)
}

#[cfg(test)]
mod tests {
    use super::{SIDE, clamp_hint_x};

    #[test]
    fn clamp_hint_x_keeps_paper_on_screen_near_right_and_left_edges() {
        let note_w = 360.0f32;
        let win_w = note_w + 2.0 * SIDE;
        // Near right edge of a 1440pt screen (typical macOS menu bar flower position).
        let (x, off) = clamp_hint_x(1380.0, note_w, win_w, 0.0, 1440.0);
        assert!(x + SIDE as f64 + note_w as f64 <= 1440.0 - 8.0 + 0.01);
        assert!(x + SIDE as f64 >= 8.0 - 0.01);
        assert!(off > 0.0, "tail should shift right toward flower, got {off}");

        // Fallback anchor at left edge [0, 0, 24, 24] -> anchor_cx = 12.
        let (lx, loff) = clamp_hint_x(12.0, note_w, win_w, 0.0, 1440.0);
        assert!(lx + SIDE as f64 >= 8.0 - 0.01);
        assert!(loff < 0.0, "tail should shift left toward anchor, got {loff}");
    }
}
