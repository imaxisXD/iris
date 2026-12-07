//! Settings › Privacy (`PrivacyPage` in SettingsView.swift): one section, four rows, each a
//! riso icon beside what Iris promises.

use gpui::{Div, ParentElement, Styled};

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
        .child(item(Icon::Tray.image_at(26.0, sc), "Keeps no history", crate::words::w("Your text isn't saved. Settings stay on this Mac."), w));
    vec![section_wrapped(1, "Privacy", None, None, rows, w, cx.scale)]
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
