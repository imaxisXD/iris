//! The page before setup when Iris is opened from its download (`move_in`): the picture the disk
//! image's window has just shown, Iris's icon and an arrow into Applications, drawn in setup's own
//! hand. The button does the dragging: the icon goes along the arrow and drops into the folder,
//! then Iris closes and opens again from there.
use super::*;

/// What went wrong, in Iris's words, and what to do about it.
pub(super) fn trouble(why: Why) -> (&'static str, &'static str) {
    match why {
        Why::NotAllowed => ("your Mac won't let me in there", "Drag Iris onto Applications yourself, in the window you opened it from. Your Mac may ask for an admin's password. Then open Iris in Applications."),
        Why::NoRoom => ("no room for me", "This Mac is too full to hold Iris. Free up some space, then try again."),
        Why::OtherApp => ("that name is taken", "A different app called Iris is already in Applications. Rename that one, then try again."),
        Why::StillOpen => ("the other Iris is still open", "The Iris in Applications didn't close. Quit it from its flower in the menu bar, then try again."),
        Why::Failed => ("couldn't move in", "The copy didn't come out whole, so nothing changed. Try again, or download Iris again."),
    }
}

/// The headline, what it means for them, the button, and what happens when it's pressed.
fn says(there: There) -> ((&'static str, &'static str), &'static str, &'static str, &'static str) {
    match there {
        There::Room => (("GIVE IRIS", "A HOME"), "You opened Iris straight from the download. In Applications it's always there when you need it, and it can update itself.", "Move to Applications", "Iris closes for a moment, then opens from there."),
        There::Older => (("GIVE IRIS", "A HOME"), "There's an older Iris in Applications. This one takes its place, and your settings stay.", "Move to Applications", "Iris closes for a moment, then opens from there."),
        There::Newer => (("IRIS HAS", "A HOME"), "The Iris in Applications is newer than the one you just opened. You can delete this download.", "Open the newer one", "Your settings are the same in both."),
    }
}

/// The strip of columns over the page: this isn't one of setup's steps.
fn head(col_w: f32) -> (Div, f32) {
    let items = ["First things first", "Takes a few seconds"];
    let mut row = sized(col_w, 24.0);
    for (i, words) in items.into_iter().enumerate() {
        let x = i as f32 * col_w * 0.38;
        row = row
            .child(at(t(words, martian(10.5, 450), hue::I10), x, 2.0))
            .child(at(pen_rule(236 + i as i64, mono_w(words, 10.5, 0.0), over(hue::I12, 0.22, ink::PAPER), 1.0), x, 19.0));
    }
    (row, 24.0)
}

/// The picture's own size.
const ART: (f32, f32) = (372.0, 158.0);
const ICON: f32 = 88.0;
/// Where the icon stands, and the folder.
const ICON_AT: (f32, f32) = (8.0, 28.0);
const FOLDER_AT: (f32, f32) = (246.0, 30.0);

/// The icon, the arrow and the folder at this moment. `newer`: the one in Applications is the one
/// to use, so it's in the folder already and nothing needs to go there.
fn art(f: sb::MoveFrame, newer: bool, scale: f32) -> Div {
    let (fx, fy) = FOLDER_AT;
    // The folder: its back with the tab, then its front, a hand's width lower, which the icon goes
    // behind. The A is the one on the Mac's own Applications folder.
    let back: &[[f32; 2]] = &[[6.0, 12.0], [35.0, 9.0], [43.0, 18.0], [92.0, 17.0], [94.0, 40.0], [7.0, 40.0], [6.0, 12.0]];
    let front: &[[f32; 2]] = &[[4.0, 29.0], [95.0, 27.0], [92.0, 78.0], [8.0, 80.0], [4.0, 29.0]];
    let [back_pink, back_line] = allow_apps::drawing("folder-back", 71, back, &[(back, false, true)], &[], scale);
    let [front_pink, front_line] = allow_apps::drawing(
        "folder-front",
        82,
        front,
        &[(front, false, true), (&[[36.0, 69.0], [50.0, 39.0]], false, false), (&[[50.0, 39.0], [63.0, 68.0]], false, false), (&[[41.0, 59.0], [60.0, 58.0]], false, false)],
        &[],
        scale,
    );
    let (fw, fh) = (104.0, 90.0);
    let mouth = 30.0;
    let sink = 3.0 * f.give;

    // From its place, over the arrow, to above the folder's mouth, getting small enough to go in.
    let f = if newer { sb::MoveFrame { along: 1.0, down: sb::PEEKING, give: 0.0, note: 1.0 } } else { f };
    let side = sb::mix(ICON, 54.0, f.along);
    let a = [ICON_AT.0 + ICON / 2.0, ICON_AT.1 + ICON / 2.0];
    let c = [fx + 50.0, fy + mouth - 30.0];
    let b = [(a[0] + c[0]) / 2.0, -30.0];
    let u = f.along;
    let q = |n: usize| (1.0 - u) * (1.0 - u) * a[n] + 2.0 * (1.0 - u) * u * b[n] + u * u * c[n];
    let snap = |v: f32| (v * scale).round() / scale;
    let (ix, iy) = (snap(q(0) - side / 2.0), snap(q(1) - side / 2.0 + f.down * 62.0));
    let icon = at(printed(side, side, &crate::appicon::iris_icon_img(ICON, scale)), ix, iy);

    let mut e = sized(ART.0, ART.1)
        .child(at(printed(fw, fh, &back_pink), fx, fy + sink))
        .child(at(printed(fw, fh, &back_line), fx, fy + sink));
    // Over everything on its way; then between the folder's back and its front, whose edge cuts it.
    let mut over_all = None;
    if f.along >= 1.0 {
        e = e.child(at(sized(ART.0, fy + mouth + sink).overflow_hidden().child(icon), 0.0, 0.0));
    } else {
        over_all = Some(icon);
    }
    e = e
        .child(at(printed(fw, fh, &front_pink), fx, fy + sink))
        .child(at(printed(fw, fh, &front_line), fx, fy + sink));
    let (tag, tw) = ink_label("Applications", 11.0, scale);
    e = e.child(at(tag, fx + (fw - tw) / 2.0, fy + 96.0));
    if f.note > 0.0 {
        let words = if newer { "i'm in here" } else { "moving in\u{2026}" };
        let (note, _, _) = hand_note_curl(words, 18.0, 91, pen::ArrowCurl::Right, (46.0, 22.0), scale);
        e = e.child(at(faded(note, f.note), 86.0, 46.0));
    }
    if f.along >= 1.0 {
        return e;
    }
    // One loop on the way, as on the download's window.
    let way: Vec<[f32; 2]> = vec![[4.0, 48.0], [26.0, 34.0], [50.0, 34.0], [66.0, 50.0], [56.0, 66.0], [42.0, 56.0], [52.0, 36.0], [78.0, 28.0], [104.0, 36.0], [122.0, 50.0]];
    let mut line = Pen::catmull_rom(&way, false);
    line.m(111.5, 48.5);
    line.l(122.0, 50.0);
    line.l(120.5, 38.5);
    let (tag, tw) = ink_label("Iris", 11.0, scale);
    let words = "in here, please";
    // The arrow, its words and the icon's name are about where it was: they go as it does.
    e.child(at(faded(drawn(126.0, 72.0, line, Some(2.0), col(hue::I12)), 1.0 - f.along), 110.0, 24.0))
        .child(at(faded(t(words, brush_px(20.0, scale), hue::I12), 1.0 - f.along), 110.0 + (126.0 - brush_w(words, 20.0)) / 2.0, 96.0))
        .child(at(faded(tag, 1.0 - f.along), ICON_AT.0 + (ICON - tw) / 2.0, FOLDER_AT.1 + 96.0))
        .children(over_all)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn act(
    state: &SetupState,
    sky: &sb::SkyFrame,
    iris_x: f32,
    win_w: f32,
    col_x: f32,
    col_w: f32,
    plate_h: f32,
    desk_h: f32,
    time: f64,
    scale: f32,
    compact: bool,
    rest: bool,
) -> ActOutput {
    let stage = state.facts.move_in.unwrap_or(Stage::Asking(There::Room));
    let there = stage.there();
    let (band, open) = hosted_band(state, Station::Move);
    let frame = band.as_ref().map(|b| b.frame);
    let alive = band.as_ref().is_some_and(|b| b.alive);
    let live = state.live.as_ref();
    let story = sb::allow(live.map_or(10.0, |l| l.act_elapsed), 0.0, false, 0.0, None, rest);
    let moving = matches!(stage, Stage::Moving(_));
    let since = moving.then(|| live.and_then(|l| l.move_elapsed).unwrap_or(0.0));
    let f = sb::move_in(since, rest);

    // The bud from Welcome, watching the page it stands on.
    let rig_size = if compact { 76.0 } else { 112.0 };
    let raw = if rest { (0.0, 0.0) } else { live.map_or((0.0, 0.0), |l| l.gaze) };
    let gaze = ((raw.0 * 0.65).clamp(-1.0, 1.0), (raw.1 * 0.65 + 0.25).clamp(-1.0, 1.0));
    let (flower, flower_x, flower_y, rw, rh) =
        plate_iris_rig("move", sky.iris_open, rig_size, iris_x, plate_h - if compact { 3.0 } else { 4.0 }, 10.0, gaze, None, false, time, scale, rest);
    let plate_over = sized(win_w, plate_h + 64.0).child(at(printed(rw, rh, &flower), flower_x, flower_y));

    let tight = compact && desk_h < 480.0;
    let body_min_h = (desk_h - plate_h).max(240.0);
    let between = |a: f32, b: f32| on_pixel(sb::mix(a, b, open), open, scale);
    let head_ys = (if tight { 8.0 } else if compact { 10.0 } else { 16.0 }, 8.0);
    let (row, row_h) = head(col_w);
    let row_y = between(head_ys.0, head_ys.1);
    let y_band = row_y + row_h + 8.0;
    let gaps = (if tight { 2.0 } else if compact { 8.0 } else { 24.0 }, if compact { 10.0 } else { 14.0 });
    let mut y0 = y_band + between(gaps.0, gaps.1);
    let mut body = sized(win_w, body_min_h).child(at(enter_wrap(row, story.copy), col_x, row_y));
    let mut strip = None;
    let mut band_full = 0.0;
    if let Some(b) = &band {
        let laid = draw_band(b, false, win_w, col_x, col_w, compact, scale);
        body = body.child(at(laid.el, 0.0, y_band));
        strip = laid.strip.map(|s| (s, y_band));
        y0 += laid.shown_h;
        band_full = band_full_h(b, col_x, col_w, compact);
    }

    let ((l1, l2), words, button, after) = says(there);
    let left_w = if compact { col_w } else { (col_w * 0.49).min(400.0) };
    let sz = if tight { 26.0 } else if compact { 28.0 } else { 40.0 };
    let (headline, _) = riso_stacked_headline(l1, l2, sz, story.headline, scale);
    // The words stay with the band open; its own button takes this one's place.
    let copy = |stuck: bool| {
        let mut s = Stack::new(left_w, if tight { 10.0 } else { 14.0 });
        s.push(body_para(words, hue::I11, left_w, true));
        if !stuck {
            let mut b = crate::controls::Button::primary(if moving { "Moving…" } else { button }).id("setup-move");
            if moving {
                b = b.loading(true).enabled(false).reserve(button);
            }
            let (b, _) = button_or_still(&b, !alive, Act::MoveIn, scale);
            let above = if compact { 0.0 } else { 6.0 };
            s.push((sized(left_w, 32.0 + above).child(at(b, 0.0, above)), 32.0 + above));
            s.push(caption_para(after, hue::I10, left_w, true));
        }
        s.done()
    };
    let y_copy = stacked_h(sz) + if tight { 8.0 } else if compact { 11.0 } else { 16.0 };
    let ends = (y_copy + copy(false).1, y_copy + copy(true).1);
    let left_h = sb::mix(ends.0, ends.1, open);
    let mut left = sized(left_w, left_h).child(at(headline, 0.0, 0.0));
    for c in traded(frame.as_ref(), || copy(false).0.into_any_element(), || copy(true).0.into_any_element()) {
        left = left.child(at(enter_wrap(c, story.copy), 0.0, y_copy));
    }
    body = body.child(at(left, col_x, y0));

    let spoken = match there {
        There::Newer => "The newer Iris is in your Applications folder.",
        _ if moving => "Iris is going into your Applications folder.",
        _ => "Iris goes into your Applications folder.",
    };
    let picture = |k: f32| labelled(with_zoom(zoom() * k, || art(f, there == There::Newer, scale * k)), "setup-move-picture".into(), Role::Image, spoken);
    // A small page has the picture under the words, as big as there's room for.
    let (px, py, k) = if compact {
        let room = desk_h - plate_h - y0 - left_h - 40.0;
        (col_x, y0 + left_h + 14.0, (room / ART.1).clamp(0.0, 0.8))
    } else {
        // As big as the column lets it be, level with the headline and the words.
        let x = col_x + left_w + 52.0;
        let k = ((col_x + col_w - x) / ART.0).clamp(0.8, 1.14);
        (x, y0 + 14.0, k)
    };
    let mut bottom = y0 + left_h;
    if !compact {
        body = body.child(at(vertical_pen_rule(451, (ART.1 * k + 14.0).max(left_h), over(hue::I12, 0.16, ink::PAPER)), col_x + left_w + 30.0, y0 + 4.0));
    }
    // Smaller than this its labels can't be read.
    if k >= 0.6 {
        body = body.child(at(enter_wrap(picture(k), story.spotlight), px, py));
        bottom = bottom.max(py + ART.1 * k);
    }
    let ended = |y: f32, left: f32| if compact { y + left } else { y + left.max(ART.1 * k + 14.0) };
    ActOutput {
        // The strip coming off goes over everything it crosses.
        body: body.children(strip.map(|(s, y)| at(s, 0.0, y))),
        body_h: (bottom + 24.0).max(body_min_h),
        content_bottom_in_body: bottom,
        content_ends: (!compact).then(|| {
            (ended(head_ys.0 + row_h + 8.0 + gaps.0, ends.0), ended(head_ys.1 + row_h + 8.0 + band_full + gaps.1, ends.1))
        }),
        open,
        keep_outs: vec![crate::setup_proof::KeepOut::new(flower_x, flower_y, rw, rh)],
        headline_reserve: None,
        plate_overlay: Some(plate_over),
        front_overlay: None,
    }
}
