//! Settings › Privacy (`PrivacyPage` in SettingsView.swift): one section, four rows, each a
//! riso icon beside what Iris promises.

use std::cell::Cell;
use std::time::Duration;

use gpui::{Div, InteractiveElement, IntoElement, ParentElement, Role, StatefulInteractiveElement, Styled, div};

use crate::icons::Icon;
use crate::parts::*;
use crate::riso::{Img, hue};
use crate::settings::{Ctx, Values};

/// The page's sections, `w` points wide.
pub fn content(_v: &Values, w: f32, cx: &Ctx) -> Vec<Div> {
    let sc = cx.scale;
    let rows = column().w(z(w)).gap(z(12.0))
        .child(item(Icon::Model.image_at(26.0, sc), crate::words::w("Runs on your Mac"), crate::words::w("The model runs on this Mac. Your text is never sent to a server."), w))
        // `Hairline()` takes the line it's called on as its seed.
        .child(hairline(955, w))
        .child(item(Icon::Hand.image_at(26.0, sc), "Reads only when you ask", "Only after a shortcut, only the box you're in, never password fields.", w))
        .child(hairline(957, w))
        .child(item(Icon::PaperPlane.image_at(26.0, sc), "Never sends for you", "Iris replaces the text; you still press send. Read it first, especially for customers.", w))
        .child(hairline(959, w))
        .child(kept(w, sc));
    vec![section_wrapped(1, "Privacy", None, None, rows, w, cx.scale)]
}

thread_local! {
    /// How the last Delete went, for as long as it's said.
    static DELETED: Cell<Option<bool>> = const { Cell::new(None) };
}

const KEPT: &str = "For 7 days Iris remembers what it did, such as “Fix took 2 seconds”, so you can report a problem. That stays on this Mac.";

/// What Iris keeps (`record`), and Delete.
fn kept(w: f32, scale: f32) -> Div {
    let said = DELETED.get();
    // As wide as Delete whichever is there, so the words beside it don't break anew.
    let bw = 6.0 + 15.0 + 7.0 + mono_w("Delete", 12.5, -0.12) + 6.0;
    let button = if said == Some(true) {
        row().w(z(bw)).justify_end().child(t("Deleted", caption(), hue::I10).id("privacy-deleted").role(Role::Label).aria_value("Deleted")).into_any_element()
    } else {
        let ask = crate::interact::act(|window, _| {
            crate::confirm::ask(window, "Delete what Iris did?",
                crate::words::w("This clears the last 7 days from this Mac. A problem you report next won't show what happened before. Your settings and words stay."),
                "Delete", |window, cx| {
                    DELETED.set(Some(crate::record::delete()));
                    window.refresh();
                    let at = window.window_handle();
                    cx.spawn(async move |cx| {
                        cx.background_executor().timer(Duration::from_secs(4)).await;
                        // A failure stays until Delete is pressed again.
                        if DELETED.get() == Some(true) {
                            DELETED.set(None);
                        }
                        at.update(cx, |_, window, _| window.refresh()).ok();
                    })
                    .detach();
                });
        });
        crate::controls::cross_out("Delete", "privacy-delete", scale, std::rc::Rc::new(|_, _| {}), ask)
    };
    let row_w = w - bw - 16.0;
    let mut words = column().w(z(row_w)).gap(z(4.0)).child(item(Icon::Tray.image_at(26.0, scale), "Never keeps your text", crate::words::w(KEPT), row_w));
    if said == Some(false) {
        words = words.child(div().pl(z(38.0)).id("privacy-not-deleted").role(Role::Label).aria_value("Couldn't delete it. Try once more.").child(mono_paragraph("Couldn't delete it. Try once more.", caption(), hue::RED_TEXT, row_w - 38.0, 11.0 * MONO_LINE)));
    }
    row().w(z(w)).gap(z(16.0)).items_center().child(words).child(button)
}

/// A row: the icon at 26 points, lifted 3, then the title over its detail.
fn item(icon: Img, title: &str, detail: &str, w: f32) -> Div {
    let words_w = (w - 26.0 - 12.0).max(120.0);
    row().w(z(w)).gap(z(12.0)).items_start()
        .child(sized(26.0, 23.0).child(at(printed(26.0, 26.0, &icon), 0.0, -3.0)))
        .child(column().w(z(words_w)).gap(z(3.0))
            .child(t(title, body(), hue::I12))
            .child(mono_paragraph(detail, caption(), hue::I10, words_w, 11.0 * MONO_LINE)))
}
