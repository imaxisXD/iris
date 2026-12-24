//! The Allow step on a Mac that asks app by app (`app_access`): the things people write, drawn the
//! zine's way (a heavy pen line with pink printed off it) and named in ink. `Every app` leaves
//! them all; `Only some apps` pulls the brush X from Settings › Apps across three, as examples.
//! Once Iris is allowed, butterflies come in over the meadow carrying the names of what's left.
//! And the note that stands beside System Settings saying what to press (`note`).
use super::*;
use crate::app_access::Help;

/// The words on the two tabs.
const CHOICES: [&str; 2] = ["Every app", "Only some apps"];
/// Which of the six (`things`) the brush crosses out, in the order it does.
const CROSSED: [usize; 3] = [1, 4, 5];
/// A drawing's box.
const ART: (f32, f32) = (104.0, 90.0);

/// One drawing in the zine's way: a heavy pen line, and pink printed off it. 100 by 86.
/// Two prints, the pink and the line, so the one can slide from under the other.
pub(super) fn drawing(key: &str, n: i64, pink: &[[f32; 2]], lines: &[(&[[f32; 2]], bool, bool)], blots: &[&[[f32; 2]]], scale: f32) -> [Img; 2] {
    let (w, h) = (104.0, 90.0);
    let plate = Plate { w, h, scale };
    let under = riso::cached(format!("allow-thing-{key}-pink"), &plate, || {
        let mut fill = if lines[0].1 { Pen::catmull_rom(pink, true) } else { Pen::poly(pink) }.translated(-1.5, -0.5);
        fill.z();
        riso::print(&plate, ink::PINK, n, &plate.fill(&fill.skia().unwrap()), 1.0)
    });
    let line = riso::cached(format!("allow-thing-{key}-line"), &plate, || {
        let mut mask = plate.mask();
        for (pts, curved, closed) in lines {
            let shifted: Vec<[f32; 2]> = pts.iter().map(|q| [q[0] + 2.0, q[1] + 2.0]).collect();
            let mut pen = if *curved { Pen::catmull_rom(&shifted, *closed) } else {
                let mut q = Pen::new();
                q.m(shifted[0][0], shifted[0][1]);
                for (i, z) in shifted.iter().enumerate().skip(1) {
                    let a = shifted[i - 1];
                    let lean = ((n + i as i64) as f32 * 1.9).sin() * 1.6;
                    q.q((a[0] + z[0]) / 2.0 + lean, (a[1] + z[1]) / 2.0 - lean, z[0], z[1]);
                }
                q
            };
            if *closed { pen.z(); }
            let stroke = tiny_skia::Stroke { width: 3.7, line_cap: tiny_skia::LineCap::Round, line_join: tiny_skia::LineJoin::Round, ..Default::default() };
            if let Some(p) = pen.skia().and_then(|p| p.stroke(&stroke, 4.0)) {
                mask.fill_path(&p, FillRule::Winding, true, plate.transform());
            }
        }
        for b in blots {
            let mut pen = Pen::catmull_rom(b, true).translated(2.0, 2.0);
            pen.z();
            if let Some(p) = pen.skia() { mask.fill_path(&p, FillRule::Winding, true, plate.transform()); }
        }
        riso::print(&plate, ink::INK, n + 7, &mask, 1.0)
    });
    [under, line]
}

/// The six things, by name.
fn things(scale: f32) -> Vec<(&'static str, [Img; 2])> {
    let dot = |x: f32, y: f32| -> Vec<[f32; 2]> { vec![[x - 4.0, y], [x, y - 4.0], [x + 4.0, y], [x, y + 4.0]] };
    let (d1, d2, d3) = (dot(33.0, 37.0), dot(50.0, 36.0), dot(67.0, 38.0));
    let env: &[[f32; 2]] = &[[6.0, 21.0], [91.0, 14.0], [95.0, 67.0], [11.0, 74.0], [6.0, 21.0]];
    let bub: &[[f32; 2]] = &[[50.0, 9.0], [82.0, 16.0], [93.0, 37.0], [80.0, 57.0], [52.0, 63.0], [36.0, 62.0], [15.0, 78.0], [20.0, 56.0], [8.0, 38.0], [19.0, 16.0]];
    let book: &[[f32; 2]] = &[[24.0, 7.0], [83.0, 10.0], [79.0, 80.0], [20.0, 76.0], [24.0, 7.0]];
    let page: &[[f32; 2]] = &[[21.0, 7.0], [63.0, 5.0], [82.0, 24.0], [79.0, 80.0], [18.0, 78.0], [21.0, 7.0]];
    let list: &[[f32; 2]] = &[[17.0, 9.0], [84.0, 6.0], [87.0, 74.0], [15.0, 79.0], [17.0, 9.0]];
    let web: &[[f32; 2]] = &[[5.0, 12.0], [95.0, 9.0], [92.0, 74.0], [8.0, 77.0], [5.0, 12.0]];
    vec![
        ("Email", drawing("email", 3, env, &[(env, false, true), (&[[7.0, 22.0], [49.0, 51.0], [90.0, 15.0]], false, false)], &[], scale)),
        ("Chats", drawing("chats", 14, bub, &[(bub, true, true)], &[&d1, &d2, &d3], scale)),
        ("Notes", drawing("notes", 25, book, &[(book, false, true), (&[[16.0, 21.0], [30.0, 20.0]], false, false), (&[[15.0, 35.0], [29.0, 35.0]], false, false), (&[[14.0, 49.0], [28.0, 50.0]], false, false), (&[[13.0, 63.0], [27.0, 63.0]], false, false)],
            &[&[[40.0, 23.0], [56.0, 22.0], [71.0, 23.0], [71.0, 31.0], [70.0, 38.0], [55.0, 38.0], [40.0, 37.0], [39.0, 30.0]]], scale)),
        ("Documents", drawing("docs", 36, page, &[(page, false, true), (&[[62.0, 6.0], [62.0, 25.0], [81.0, 25.0]], false, false), (&[[31.0, 38.0], [68.0, 37.0]], false, false), (&[[30.0, 51.0], [67.0, 51.0]], false, false), (&[[30.0, 64.0], [52.0, 64.0]], false, false)], &[], scale)),
        ("To-dos", drawing("todos", 47, list, &[(list, false, true), (&[[26.0, 26.0], [31.0, 32.0], [41.0, 19.0]], false, false), (&[[51.0, 27.0], [74.0, 25.0]], false, false), (&[[26.0, 45.0], [31.0, 51.0], [41.0, 38.0]], false, false), (&[[51.0, 46.0], [75.0, 44.0]], false, false), (&[[27.0, 65.0], [39.0, 64.0]], false, false), (&[[51.0, 64.0], [70.0, 63.0]], false, false)], &[], scale)),
        ("Websites", drawing("web", 58, web, &[(web, false, true), (&[[24.0, 42.0], [76.0, 40.0]], false, false), (&[[24.0, 57.0], [58.0, 56.0]], false, false)],
            &[&[[7.0, 13.0], [50.0, 11.0], [94.0, 10.0], [94.0, 18.0], [94.0, 26.0], [50.0, 27.0], [7.0, 28.0], [6.0, 20.0]]], scale)),
    ]
}

/// The six in rows of `cols`, each cell `cw` wide, the drawings at `k` of their size, `foot` room
/// under each row. Returns the size too. Pointed at, a drawing lifts and its pink slides out from
/// under it; stay on it and a butterfly comes to sit there (`visitor`).
#[allow(clippy::too_many_arguments)]
fn grid(f: &sb::AllowAppsFrame, some: bool, cols: usize, cw: f32, k: f32, label: f32, foot: f32, clock: f64, rest: bool, scale: f32) -> (Div, f32, f32) {
    let l = crate::interact::get().unwrap_or_else(crate::interact::Live::still);
    let (aw, ah) = (ART.0 * k, ART.1 * k);
    let name_h = label * MONO_LINE + label * 0.52;
    let rh = ah + 7.0 * k + name_h + foot;
    let rows = 6 / cols;
    let mut e = sized(cw * cols as f32, rh * rows as f32);
    // A small page prints them at the size they're shown; between two sizes they're one print, scaled.
    let print = if cols == 6 { scale * k } else { scale };
    let corner = |i: usize| ((i % cols) as f32 * cw, (i / cols) as f32 * rh);
    let mut pointed = None;
    for (i, (name, [pink, line])) in things(print).into_iter().enumerate() {
        let id = format!("thing-{name}");
        if l.is_hovered(&id) {
            pointed = Some(i);
        }
        let up = l.track(&format!("lift-{id}"), l.is_hovered(&id) as u8 as f32, crate::interact::Curve::Spring(0.36, 0.3));
        let cross = CROSSED.iter().position(|c| *c == i).filter(|_| f.cross_alpha > 0.0);
        let (x, y) = corner(i);
        let (alpha, drawn) = (f.cross_alpha, f.cross);
        let cell = crate::interact::pressable(&l, &id, cw, rh - foot, 1.0, None, move |_| {
            let art = with_zoom(zoom() * k, || {
                let cross = cross.map(|c| at(div().opacity(alpha).child(crate::toast::brush_cross_drawn(500 + i as i64 * 7, 96.0, 78.0, drawn[c], print)), 4.0, 6.0 - 3.0 * up));
                sized(ART.0, ART.1)
                    .child(at(printed(ART.0, ART.1, &pink), -4.5 * up, 2.5 * up))
                    .child(at(printed(ART.0, ART.1, &line), 0.0, -3.0 * up))
                    .children(cross)
            });
            let (tag, lw) = ink_label(name, label, scale);
            sized(cw, rh - foot)
                .child(at(art, (cw - aw) / 2.0, 0.0))
                .child(at(tag, (cw - lw) / 2.0, ah + 7.0 * k))
                .into_any_element()
        });
        e = e.child(at(cell, x, y));
    }
    // It sits on the drawing's top right corner.
    let perch = |i: usize| {
        let (x, y) = corner(i);
        [x + cw / 2.0 + aw * 0.33, y + ah * 0.13 - 3.0 * k]
    };
    let crossed = some && pointed.is_some_and(|i| CROSSED.contains(&i));
    if let Some(v) = visitor(&l, pointed, crossed, perch, k, clock, rest || l.reduce_motion, scale) {
        e = e.child(v);
    }
    (e, cw * cols as f32, rh * rows as f32 - foot)
}

/// Where the visiting butterfly is, between one look and the next.
struct Visitor {
    /// The window it's in.
    window: usize,
    /// The drawing under the pointer, and since when.
    pointed: Option<usize>,
    since: std::time::Instant,
    /// The drawing it's on or going to, where it set off from (`None`: from the meadow), and when.
    to: Option<usize>,
    from: Option<[f32; 2]>,
    at: std::time::Instant,
    /// Where it was last drawn, if it was.
    last: Option<[f32; 2]>,
}

thread_local! {
    static VISITOR: std::cell::RefCell<Option<Visitor>> = const { std::cell::RefCell::new(None) };
}

/// Stay on a drawing and a butterfly comes down to it, hops along to the next, and goes when
/// you do. Never to one that's crossed out. Under Reduce Motion it's there or it isn't.
#[allow(clippy::too_many_arguments)]
fn visitor(l: &crate::interact::Live, pointed: Option<usize>, crossed: bool, perch: impl Fn(usize) -> [f32; 2], k: f32, clock: f64, rest: bool, scale: f32) -> Option<Div> {
    use sb::timing::allow_apps as at_;
    l.view.as_ref()?;
    let window = std::rc::Rc::as_ptr(&l.anim) as usize;
    let secs = |from: std::time::Instant| l.now.saturating_duration_since(from).as_secs_f64() / crate::parts::slow() as f64;
    VISITOR.with(|v| {
        let mut v = v.borrow_mut();
        if v.as_ref().is_none_or(|v| v.window != window) {
            *v = Some(Visitor { window, pointed: None, since: l.now, to: None, from: None, at: l.now, last: None });
        }
        let v = v.as_mut()?;
        if v.pointed != pointed {
            (v.pointed, v.since) = (pointed, l.now);
        }
        let to = sb::visitor_goes(pointed, crossed, secs(v.since), v.to);
        if to != v.to {
            (v.to, v.from, v.at) = (to, v.last, l.now);
        }
        // Still to come, or still to go: look again.
        let settled = sb::visitor_goes(pointed, crossed, 60.0, v.to) == v.to;
        let ms = secs(v.at) * 1000.0;
        // Every frame while it flies; once it sits, the page's own slower clock moves its wings.
        let flying = !rest && ms < at_::COME && (v.to.is_some() || v.last.is_some());
        if !settled || flying {
            l.anim.borrow_mut().moving = true;
        }
        // From, by way of, to; how far along, and how much of it shows.
        let (a, b, c, u, alpha) = match (v.to, v.from) {
            (Some(i), _) if rest => (perch(i), perch(i), perch(i), 1.0, 1.0),
            (Some(i), None) => {
                let c = perch(i);
                let a = [c[0] + 96.0 * k, c[1] - 74.0 * k];
                (a, [c[0] + 22.0 * k, c[1] - 66.0 * k], c, sb::ease_out_at(ms, 0.0, at_::COME) as f32, (ms / 200.0).min(1.0) as f32)
            }
            (Some(i), Some(a)) => {
                let c = perch(i);
                (a, [(a[0] + c[0]) / 2.0, a[1].min(c[1]) - 30.0 * k], c, sb::ease_out_at(ms, 0.0, at_::HOP) as f32, 1.0)
            }
            (None, Some(a)) if !rest && ms < at_::LEAVE => {
                // Gathering speed: it lets go, then it's off.
                let u = (ms / at_::LEAVE) as f32;
                (a, [a[0] + 14.0 * k, a[1] - 40.0 * k], [a[0] + 70.0 * k, a[1] - 84.0 * k], u * u, 1.0 - u * u)
            }
            _ => {
                v.last = None;
                return None;
            }
        };
        let q = |n: usize| (1.0 - u) * (1.0 - u) * a[n] + 2.0 * (1.0 - u) * u * b[n] + u * u * c[n];
        let there = v.to.is_some() && u > 0.985;
        let (x, y) = (q(0), q(1));
        v.last = Some([x, y]);
        let toward = ((1.0 - u) * (b[0] - a[0]) + u * (c[0] - b[0]), (1.0 - u) * (b[1] - a[1]) + u * (c[1] - b[1]));
        let (img, side) = butterfly(sb::FlySpecies::Swallowtail, (42.0 * k).max(30.0), there, toward, clock, 0, rest, scale);
        let snap = |v: f32| (v * scale).round() / scale;
        Some(at(div().opacity(alpha).child(printed(side, side, &img)), snap(x - side / 2.0), snap(y - side / 2.0)))
    })
}

/// One butterfly at this moment, and its box: headed where it's going, or sitting with its wings
/// opening slowly.
#[allow(clippy::too_many_arguments)]
fn butterfly(sp: sb::FlySpecies, size: f32, there: bool, toward: (f32, f32), clock: f64, i: usize, rest: bool, scale: f32) -> (Img, f32) {
    let heading = if there { 1 } else { sb::heading_bucket(toward.0, toward.1) };
    // Beating on the way in, slower once there.
    let beat = if there { 420.0 } else { 170.0 };
    let phase = ((clock * 1000.0 + i as f64 * 90.0) / beat).rem_euclid(1.0);
    let flap = if rest { 0 } else { ((1.0 - (2.0 * phase - 1.0).abs()) * if there { 2.49 } else { 4.49 }) as usize };
    crate::setup_sky::flock_fly_img(sp, sb::FlockPlane::Mid, size, heading, flap.min(4), scale)
}

/// What the choice means.
fn says(some: bool, returning: bool) -> &'static str {
    match (some, returning) {
        (false, false) => "Wherever you type. Your Mac warns you first, because it's a lot of access.",
        (true, false) => "Only in the apps you add. Iris stays out of the rest.",
        (false, true) => "Your Mac needs your OK again. Iris helps wherever you type.",
        (true, true) => "Your Mac needs your OK again. Iris stays in the apps you add.",
    }
}

/// The three things to press, when someone came back and the Mac still says no.
fn steps(some: bool) -> [&'static str; 3] {
    if some {
        ["Press + under the list.", "Pick Iris.", "Press Choose Apps, add yours, then change each from Ask First to Always."]
    } else {
        ["Press + under the list.", "Pick Iris.", "Press Override System Protections, OK every warning (scroll for more), press Allow, then type your password."]
    }
}

/// What the page around this one has worked out already.
pub(super) struct Page<'a> {
    pub body: Div,
    pub frame: Option<&'a sb::BandFrame>,
    /// How far the error band is open.
    pub open: f32,
    pub alive: bool,
    pub returning: bool,
    pub some: bool,
    pub f: sb::AllowAppsFrame,
    pub col_x: f32,
    pub col_w: f32,
    /// Where the words start.
    pub y0: f32,
    pub compact: bool,
    pub tight: bool,
    pub clock: f64,
    pub rest: bool,
}

/// The paper half. Returns where it ends.
pub(super) fn paper(p: Page, story: &sb::AllowFrame, scale: f32) -> (Div, f32) {
    let Page { body, frame, open, alive, returning, some, f, col_x, col_w, y0, compact, tight, clock, rest } = p;
    let mix = |a: f32, b: f32| on_pixel(sb::mix(a, b, open), open, scale);
    let (l1, l2) = if returning { ("ALLOW", "IRIS AGAIN") } else { ("LET IRIS", "IN") };
    let art_w = 414.0;
    let left_w = if compact { col_w } else { (col_w - art_w - 34.0).min(380.0) };
    let (sz, sz_band) = if tight { (26.0, 24.0) } else if compact { (28.0, 26.0) } else { (40.0, 30.0) };
    // A small page keeps the headline beside the choice, so the drawings still fit under them.
    let head = headline_between(sz, sz_band, open, |s| riso_stacked_headline(l1, l2, s, story.headline, scale));
    let head_h = mix(stacked_h(sz), stacked_h(sz_band));
    let tabs = crate::controls::choice_marked(&CHOICES, some as usize, "Where Iris can help", scale, |i| super::on(Act::PickReach(i == 1)));

    let words = |stuck: bool| -> (AnyElement, f32) {
        let mut s = Stack::new(left_w, if tight { 7.0 } else { 10.0 });
        if stuck {
            s.push(numbered_steps(&steps(some), left_w));
            let quit = crate::controls::Button::secondary("Quit and reopen Iris").id("setup-relaunch");
            let (quit, qw) = button_or_still(&quit, alive, Act::Relaunch, scale);
            let (after, ah) = caption_para("Done all three?", hue::I10, 110.0, false);
            s.push((sized(left_w, 34.0).child(at(after, 0.0, (34.0 - ah) / 2.0)).child(at(quit, 112.0_f32.min(left_w - qw), 0.0)), 34.0));
        } else {
            s.push(body_para(says(some, returning), hue::I11, left_w, true));
            let (label, _) = ink_label(crate::words::w("Nothing leaves this Mac."), 10.5, scale);
            s.push((label, 20.0));
            let go = crate::controls::Button::primary("Open System Settings").id("setup-Open System Settings");
            let (go, _) = button_or_still(&go, !alive, Act::OpenSystemSettings, scale);
            let above = if compact { 2.0 } else { 14.0 };
            s.push((sized(left_w, 34.0 + above).child(at(go, 0.0, above)), 34.0 + above));
        }
        let (e, h) = s.done();
        (e.into_any_element(), h)
    };
    let words_h = mix(if open < 1.0 { words(false).1 } else { 0.0 }, if open > 0.0 { words(true).1 } else { 0.0 });

    let mut left = sized(left_w, 10.0).child(at(head, 0.0, 0.0));
    let tabs_y = if compact { 2.0 } else { head_h + mix(16.0, 10.0) };
    let tabs_x = if compact { left_w - crate::controls::choice_marked_w(&CHOICES) } else { 0.0 };
    left = left.child(at(enter_wrap(tabs, story.copy), tabs_x, tabs_y));
    let words_y = if compact { head_h + if tight { 6.0 } else { 10.0 } } else { tabs_y + 42.0 };
    for w in traded(frame, || words(false).0, || words(true).0) {
        left = left.child(at(enter_wrap(w, story.copy), 0.0, words_y));
    }
    let left_h = words_y + words_h;
    let body = body.child(at(left, col_x, y0));

    // The drawings, and under them, only while some are crossed out, that they're examples.
    let (cols, cw, k, label, foot) = if compact { (6, col_w / 6.0, 0.6, 9.0, 0.0) } else { (3, 138.0, mix(1.0, 0.8), 11.0, mix(16.0, 10.0)) };
    let (art, aw, ah) = grid(&f, some, cols, cw, k, label, foot, clock, rest, scale);
    let note = "Just examples. You pick your own in System Settings.";
    let (note_el, note_h) = caption_para(note, hue::I10, aw, false);
    let note_w = mono_w(note, 11.0, 0.0).min(aw);
    let gap = if compact { 6.0 } else { 9.0 };
    let shown = if some { f.cross[2] } else { f.cross_alpha };
    let spoken = if some { "For example, Iris stays out of chats, to-dos and websites.".to_string() } else { "Iris helps in email, chats, notes, documents, to-dos and websites.".to_string() };
    let mut art = sized(aw, ah + gap + note_h).child(at(art, 0.0, 0.0));
    if shown > 0.0 {
        art = art.child(at(div().opacity(shown).child(note_el), (aw - note_w) / 2.0, ah + gap));
    }
    let art = labelled(art, "setup-allow-things".into(), Role::Label, spoken);
    let (ax, ay) = if compact { (col_x, y0 + left_h + if tight { 12.0 } else { 18.0 }) } else { (col_x + col_w - aw + 14.0, y0) };
    let mut body = body.child(at(enter_wrap(art, story.spotlight), ax, ay));
    let bottom = (y0 + left_h).max(ay + ah + gap + note_h);
    if !compact {
        body = body.child(at(vertical_pen_rule(451, (ah - 6.0).max(left_h), over(hue::I12, 0.16, ink::PAPER)), ax - 16.0, y0 + 2.0));
    }
    (body, bottom)
}

/// The three named butterflies that follow the orange one in, over the plate. `x` runs along the
/// words' column, both are fractions; small plates have no room for them.
pub(super) fn flock(f: &sb::AllowAppsFrame, some: bool, col_x: f32, col_w: f32, plate_h: f32, clock: f64, rest: bool, scale: f32) -> Option<Div> {
    use sb::FlySpecies::*;
    if plate_h < 150.0 || f.fly == [0.0; 3] {
        return None;
    }
    let names = if some { ["email", "notes", "documents"] } else { ["email", "chats", "websites"] };
    // species, size, from, by way of, to (its middle)
    let list: [(sb::FlySpecies, f32, [f32; 2], [f32; 2], [f32; 2]); 3] = [
        // Clear of the logo and the big word behind the meadow on the left, the sun on the right.
        (Rose, 44.0, [0.44, -0.20], [0.52, 0.16], [0.615, 0.30]),
        (Swallowtail, 46.0, [0.28, -0.20], [0.36, 0.14], [0.475, 0.42]),
        (White, 38.0, [0.16, -0.20], [0.23, 0.12], [0.345, 0.31]),
    ];
    let mut e = sized(col_x * 2.0 + col_w, plate_h);
    for (i, (sp, size, a, b, c)) in list.into_iter().enumerate() {
        let u = f.fly[i];
        if u <= 0.0 {
            continue;
        }
        let v = 1.0 - u;
        let q = |k: usize| v * v * a[k] + 2.0 * v * u * b[k] + u * u * c[k];
        let there = u > 0.985;
        let (vx, vy) = (v * (b[0] - a[0]) + u * (c[0] - b[0]), v * (b[1] - a[1]) + u * (c[1] - b[1]));
        let (img, side) = butterfly(sp, size, there, (vx * col_w, vy * plate_h), clock, i, rest, scale);
        let bob = if there && !rest { ((clock * 2.2 + i as f64).sin() * 1.5) as f32 } else { 0.0 };
        let (x, y) = (col_x + q(0) * col_w, q(1) * plate_h + bob);
        let snap = |v: f32| (v * scale).round() / scale;
        e = e.child(at(printed(side, side, &img), snap(x - side / 2.0), snap(y - side / 2.0)));
        if f.name[i] > 0.0 {
            let w = brush_w(names[i], 19.0);
            let name = t(names[i].to_string(), brush(19.0), hue::I12);
            e = e.child(at(div().opacity(f.name[i]).child(name), snap(x - w / 2.0), snap(c[1] * plate_h + side * 0.36)));
        }
    }
    Some(e)
}

// MARK: - The note beside System Settings

/// How wide the paper is: wider where it has the picture of the Mac's screen on it.
fn note_w(help: &Help) -> f32 {
    if help.app().is_some() { 380.0 } else { 296.0 }
}
/// The picture's height.
const PICTURE: f32 = 226.0;
/// Room above the paper's foot for the bud that stands at its corner, and to the paper's left.
pub const NOTE_ROOM: [f32; 4] = [58.0, 20.0, 24.0, 28.0];

struct NoteRows {
    lead: &'static str,
    rows: Vec<(String, f32, String, bool)>,
    h: f32,
}

/// Where each row goes: its words beside the name when they fit, else under it.
fn note_rows(help: &Help) -> NoteRows {
    let (lead, rows) = help.says();
    let paper = note_w(help);
    let mut y = if help.app().is_some() { 54.0 + PICTURE + 14.0 } else { 58.0 };
    let mut out = vec![];
    for (name, more) in rows {
        let lw = mono_w(&name, 11.5, 0.0) + 2.0 * 11.5 * 0.62;
        let beside = 44.0 + lw + 9.0 + mono_w(&more, 11.0, 0.0) <= paper - 14.0;
        let under = if beside { 0.0 } else { 5.0 + caption_para(&more, hue::I11, paper - 62.0, true).1 };
        out.push((name, y, more, beside));
        y += 21.0 + under + 13.0;
    }
    NoteRows { lead, rows: out, h: y + 4.0 }
}

/// The note's paper, without the room round it.
pub fn note_size(help: &Help) -> (f32, f32) {
    (note_w(help), note_rows(help).h)
}

/// What to press, in the Mac's own words, on a slip of paper with Iris's bud at its corner looking
/// at System Settings (`look`: -1 to its left, 1 to its right). `NOTE_ROOM` is round it. `clock`
/// plays the picture on it; `None` holds it still.
pub fn note(help: &Help, look: f64, clock: Option<f64>, hide: crate::interact::Act, scale: f32) -> Div {
    let NoteRows { lead, rows, h } = note_rows(help);
    let w = note_w(help);
    let brush_ = brush(23.0);
    let (m, mp) = marker_swipe(brush_w(lead, 23.0) + 6.0, 6.0, 6, -1.0, scale);
    let mut e = crate::toast::paper_shadow(sized(w, h), w, h, 6.0, 9.0, 0.22)
        .child(at(sized(w, h).bg(col(ink::PAPER)), 0.0, 0.0))
        .child(at(m, 17.0, 34.0 - mp))
        .child(at(t(lead, brush_, hue::I12), 20.0, 16.0));
    let (hide, hw) = crate::controls::button(&crate::controls::Button::ghost("Hide").compact().id("guide-hide"), scale, hide);
    e = e.child(at(hide, w - hw - 8.0, 14.0));
    let mut now = None;
    if let Some(app) = help.app() {
        let (step, ring, added) = sb::add_app(clock);
        now = step;
        e = e.child(at(picture(app, matches!(help, Help::StopAsking(_)), w - 32.0, step, ring, added, scale), 16.0, 54.0));
    }
    for (i, (name, y, more, beside)) in rows.into_iter().enumerate() {
        let (label, lw) = ink_label(&name, 11.5, scale);
        e = e.child(at(t(format!("{:02}", i + 1), caption(), ink::PINK_TEXT), 20.0, y + 3.0)).child(at(label, 44.0, y));
        let tone = if now == Some(i) { hue::I12 } else { hue::I11 };
        e = if beside {
            e.child(at(t(more, caption(), tone), 44.0 + lw + 9.0, y + 3.5))
        } else {
            e.child(at(caption_para(&more, hue::I11, w - 62.0, true).0, 44.0, y + 26.0))
        };
    }
    e = e.child(at(printed(w, h, &riso::grain(w, h, scale, 0.22)), 0.0, 0.0));
    let k = 88.0 / 92.0;
    let (rw, rh) = ((rig::CANVAS.0 as f32 * k).round(), (rig::CANVAS.1 as f32 * k).round());
    let plate = Plate { w: rw, h: rh, scale };
    let clock = RigClock { now: GARDEN_T, arrived: Some(GARDEN_T - 10.0), bloomed: None, wilted: None, full: false, replaced: false, bloom_open: Some(0.0) };
    let (pw, ph) = plate.px();
    let bud = riso::cached(format!("guide-bud-{look}"), &plate, || rig::draw_rig_gazed_at(&clock, (look, 0.2), None, 88.0, scale, pw, ph));
    let [l, top, r, b] = NOTE_ROOM;
    sized(l + w + r, top + h + b)
        .child(at(e, l, top))
        .child(at(printed(rw, rh, &bud), l - 14.0 - rig::BASE.0 as f32 * k, top + h - rig::BASE.1 as f32 * k))
}

/// The Mac's screen as the Allow step has it (the torn print, the bezel, the green poster behind a
/// floating window): Iris's row, the apps it's let into, and the three things to press, numbered.
/// `step` is ringed; with no step nothing is, and it holds still.
/// `listed`: the app is there from the start, and the second thing to press is its name, not +.
fn picture(app: &str, listed: bool, w: f32, step: Option<usize>, ring: f32, added: f32, scale: f32) -> Div {
    let (stage, stage_w, stage_h, sx, sy, bar_h) = crate::setup_proof::mac_settings_stage_img(w, PICTURE, false, 459, scale);
    let (win_x, win_y) = (sx + 14.0, sy + bar_h + 10.0);
    let (win_w, win_h) = ((w - win_x - 14.0).max(244.0), 156.0);
    let (shell, tw, th, px_, py_) = crate::setup_proof::mac_window_card_img(win_w, win_h, true, scale);
    let rule = over(hue::I12, 0.14, (252, 250, 247));
    let title = "Privacy & Security";
    let always = crate::app_access::mac::NO_ASKING;
    let always_w = mono_w(always, 11.0, 0.0);
    let right = win_w - 16.0;
    let room = ((right - always_w - 34.0 - if listed { 38.0 } else { 18.0 }) / mono_w("0", 11.0, 0.0)).max(4.0) as usize;
    let name = if app.chars().count() > room { format!("{}…", app.chars().take(room - 1).collect::<String>().trim_end()) } else { app.to_string() };
    let name_w = mono_w(&name, 11.0, 0.0);
    let added = if listed { 1.0 } else { added };
    // Each thing to press: its middle and its ring's size.
    let second = if listed { (18.0 + name_w / 2.0, 108.0, name_w + 18.0, 27.0) } else { (24.0, 136.0, 30.0, 27.0) };
    let targets = [(right - 9.0, 51.0, 30.0, 28.0), second, (right - always_w / 2.0, 108.0, always_w + 18.0, 27.0)];
    let number = |n: usize, x: f32, y: f32| at(t(format!("{n}"), brush(18.0), ink::PINK_TEXT), x, y - line_box(18.0, BRUSH_LINE) / 2.0);
    let circle = {
        let points: Vec<[f32; 2]> = (0..9).map(|i| {
            let (s, c) = (i as f32 / 9.0 * std::f32::consts::TAU).sin_cos();
            [9.0 + c * 8.0, 9.0 + s * 8.0]
        }).collect();
        let mut p = Pen::catmull_rom(&points, true);
        p.z();
        p
    };
    let mut pane = sized(win_w, win_h)
        .child(at(t(title, martian(10.5, 560), hue::I11), ((win_w - mono_w(title, 10.5, 0.0)) / 2.0).max(56.0), 6.5))
        .child(at(hand_fill(466, 0.35, win_w - 16.0, 38.0, col(hue::BLUSH_MENU)), 8.0, 32.0))
        .child(at(printed(24.0, 24.0, &crate::appicon::iris_icon_img(24.0, scale)), 16.0, 39.0))
        .child(at(t("Iris", martian(12.5, 560), hue::I12), 48.0, 43.0))
        .child(at(super::drawn(18.0, 18.0, circle, Some(1.4), col(hue::I11)), right - 18.0, 42.0))
        .child(at(t("i", martian(11.0, 560), hue::I12), right - 9.0 - mono_w("i", 11.0, 0.0) / 2.0, 51.0 - line_box(11.0, MONO_LINE) / 2.0))
        .child(number(1, right - 40.0, 51.0))
        // An app that's on the list already, then the new one.
        .child(at(t("Mail", caption(), hue::I9), 18.0, 77.0))
        .child(at(t(always, caption(), hue::I9), right - always_w, 77.0))
        .child(at(pen_rule(461, win_w - 32.0, rule, 1.0), 16.0, 95.0))
        .child(at(pen_rule(462, win_w - 32.0, rule, 1.0), 16.0, 122.0))
        .child(at(t("+", martian(16.0, 560), hue::I12), 24.0 - mono_w("+", 16.0, 0.0) / 2.0, 136.0 - line_box(16.0, MONO_LINE) / 2.0))
        .child(if listed { number(2, 18.0 + name_w + 13.0, 107.5) } else { number(2, 47.0, 136.0) });
    if added > 0.0 {
        let line = sized(win_w, 20.0)
            .child(at(t(name, martian(11.0, 560), hue::I12), 18.0, 3.0))
            .child(at(t(always, martian(11.0, 560), hue::I12), right - always_w, 3.0))
            .child(number(3, right - always_w - 24.0, 9.5));
        pane = pane.child(at(div().opacity(added).child(line), 0.0, 98.0));
    }
    if let Some((x, y, rw, rh)) = step.map(|s| targets[s]) {
        pane = pane.child(at(crate::toast::brush_ring(ink::PINK, 460, rw, rh, ring, scale), x - rw / 2.0, y - rh / 2.0));
    }
    sized(w, PICTURE).overflow_hidden()
        .child(at(printed(stage_w, stage_h, &stage), 0.0, 0.0))
        .child(at(t("System Settings", martian(9.2, 660), hue::I12), sx + 14.0, sy + 4.5))
        .child(at(printed(tw, th, &shell), win_x - px_, win_y - py_))
        .child(at(pane, win_x, win_y))
}

/// The note as VoiceOver reads it.
pub fn note_spoken(help: &Help) -> String {
    let (lead, rows) = help.says();
    let rows: Vec<String> = rows.iter().enumerate().map(|(i, (a, b))| format!("{}: {a}, {b}", i + 1)).collect();
    format!("{lead}. {}.", rows.join(". "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_note_has_room_for_its_words() {
        for help in [Help::Every, Help::Some, Help::Add("Notes".into()), Help::Add("Microsoft Remote Desktop Beta".into()), Help::StopAsking("TextEdit".into()), Help::StopAsking("Microsoft Remote Desktop Beta".into())] {
            let r = note_rows(&help);
            assert_eq!(r.rows.len(), 3);
            for (name, y, _, _) in &r.rows {
                assert!(44.0 + mono_w(name, 11.5, 0.0) + 14.3 <= note_w(&help) - 8.0, "{name} runs off the paper");
                assert!(y + 21.0 < r.h);
            }
            assert!(r.rows.windows(2).all(|w| w[1].1 >= w[0].1 + 21.0), "rows on top of each other");
        }
    }

    #[test]
    fn the_steps_and_the_note_name_the_same_buttons() {
        use crate::app_access::mac;
        assert!(steps(false)[2].contains(mac::EVERY_APP));
        assert!(steps(true)[2].contains(mac::SOME_APPS) && steps(true)[2].contains(mac::NO_ASKING));
    }
}
