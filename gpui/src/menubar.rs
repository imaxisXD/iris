//! The menu bar flower (`MenuBarIcon`) and, on the Mac, the status item that shows it.
//!
//! The mark is the logo's iris coloured in with a crayon: three petals scribbled in level
//! strokes over a pink plate printed up-left, a stem and a quick leaf. Both macOS and Windows
//! always use white ink over a soft pink backing so the mark stays crisp on dark and light bars.

use tiny_skia::{LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform, FillRule};

const PLATES: [&[(f32, f32)]; 3] = [
    &[(11.2, 4.7), (10.97, 6.19), (10.43, 7.5), (9.54, 8.39), (8.45, 8.48), (7.5, 7.65), (6.96, 6.24), (6.86, 4.7), (7.08, 3.25), (7.61, 1.97), (8.47, 1.1), (9.54, 1.01), (10.47, 1.82), (10.99, 3.2)],
    &[(8.21, 7.28), (8.06, 8.35), (7.33, 9.38), (6.26, 10.27), (4.92, 10.96), (3.41, 11.29), (2.12, 11.06), (1.47, 10.28), (1.62, 9.24), (2.34, 8.23), (3.38, 7.37), (4.68, 6.7), (6.15, 6.37), (7.42, 6.59)],
    &[(16.39, 10.22), (15.58, 10.81), (14.46, 11.07), (13.08, 10.99), (11.57, 10.44), (10.34, 9.46), (9.83, 8.33), (10.09, 7.42), (10.88, 6.85), (11.97, 6.59), (13.32, 6.67), (14.79, 7.2), (15.99, 8.16), (16.49, 9.26)],
];
const HATCHES: [&[(f32, f32)]; 3] = [
    &[(7.83, 1.6), (10.64, 2.32), (7.02, 3.04), (11.12, 3.76), (6.71, 4.48), (11.16, 5.2), (6.82, 5.92), (10.82, 6.64), (7.63, 7.36)],
    &[(4.3, 6.75), (7.85, 7.47), (2.14, 8.19), (7.74, 8.91), (1.81, 9.63), (6.29, 10.35)],
    &[(10.53, 6.75), (14.92, 7.47), (10.06, 8.19), (15.98, 8.91), (11.01, 9.63), (16.29, 10.35)],
];
const STEM: &[(f32, f32)] = &[(9.0, 10.4), (8.7, 13.6), (9.2, 17.4)];
const LEAF: &[(f32, f32)] = &[(9.2, 16.6), (11.4, 14.8), (13.6, 13.6), (12.6, 15.6), (9.5, 16.3)];

/// A Catmull-Rom curve through the points, as cubic Béziers.
fn smooth(p: &[(f32, f32)], closed: bool) -> tiny_skia::Path {
    let n = p.len() as i64;
    let at = |i: i64| if closed { p[i.rem_euclid(n) as usize] } else { p[i.clamp(0, n - 1) as usize] };
    let mut b = PathBuilder::new();
    b.move_to(p[0].0, p[0].1);
    for i in 0..(if closed { n } else { n - 1 }) {
        let (p0, p1, p2, p3) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        b.cubic_to(p1.0 + (p2.0 - p0.0) / 6.0, p1.1 + (p2.1 - p0.1) / 6.0, p2.0 - (p3.0 - p1.0) / 6.0, p2.1 - (p3.1 - p1.1) / 6.0, p2.0, p2.1);
    }
    if closed {
        b.close();
    }
    b.finish().unwrap()
}

/// Draws the 18pt crayon iris mark into a `w`×`h` pixmap with transform `t`.
fn draw_mark_pixmap(w: u32, h: u32, t: Transform, dark: bool, hatch_width: f32) -> Pixmap {
    let mut pm = Pixmap::new(w, h).unwrap();
    let mut pink = Paint::default();
    pink.set_color_rgba8(240, 134, 176, 255);
    pink.anti_alias = true;
    for plate in PLATES {
        pm.fill_path(&smooth(plate, true), &pink, FillRule::Winding, t.pre_translate(-0.8, -0.6), None);
    }
    let mut ink = Paint::default();
    if dark { ink.set_color_rgba8(255, 255, 255, 255) } else { ink.set_color_rgba8(0, 0, 0, 217) }
    ink.anti_alias = true;
    let pen = |w: f32| Stroke { width: w, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
    for h in HATCHES {
        pm.stroke_path(&smooth(h, false), &ink, &pen(hatch_width), t, None);
    }
    pm.stroke_path(&smooth(STEM, false), &ink, &pen(1.25), t, None);
    pm.stroke_path(&smooth(LEAF, false), &ink, &pen(1.05), t, None);
    pm
}

/// One white-ink flower for both macOS and Windows menu bars / trays. Extends the pink
/// backing around the petals and behind the stem and leaf so the white strokes stay crisp
/// on light and dark bars alike.
#[cfg(any(target_os = "macos", windows, test))]
fn draw_white_mark_pixmap(px: u32) -> Pixmap {
    // Fit the 18pt mark plus its pink backing (y ∈ [0.24, 18.78]) cleanly inside [0, 18]
    // so the stem's rounded pink cap never clips flat at the bottom edge.
    let scale = px as f32 / 18.0;
    let t = Transform::from_scale(scale, scale)
        .pre_translate(0.72, 0.25)
        .pre_scale(0.92, 0.92);
    let mut pm = draw_mark_pixmap(px, px, t, true, 0.7);
    let mut pink = Paint::default();
    let (r, g, b) = crate::riso::ink::PINK;
    pink.set_color_rgba8(r, g, b, 255);
    pink.anti_alias = true;
    pink.blend_mode = tiny_skia::BlendMode::DestinationOver;
    let mut stroke = Stroke { width: 1.55, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
    for plate in PLATES {
        let path = smooth(plate, true);
        pm.fill_path(&path, &pink, FillRule::Winding, t, None);
        pm.stroke_path(&path, &pink, &stroke, t, None);
    }
    stroke.width = 2.75;
    for line in [STEM, LEAF] {
        pm.stroke_path(&smooth(line, false), &pink, &stroke, t, None);
    }
    pm
}

/// Un-premultiplied RGBA bytes of the white-and-pink flower for the Windows tray icon.
#[cfg(windows)]
pub fn tray_rgba(px: u32) -> Vec<u8> {
    let mut out = draw_white_mark_pixmap(px).take();
    for p in out.chunks_exact_mut(4) {
        let a = p[3] as u32;
        if a > 0 && a < 255 {
            p[0] = ((p[0] as u32 * 255 + a / 2) / a).min(255) as u8;
            p[1] = ((p[1] as u32 * 255 + a / 2) / a).min(255) as u8;
            p[2] = ((p[2] as u32 * 255 + a / 2) / a).min(255) as u8;
        }
    }
    out
}

/// The mark, 18 points at `scale`, as PNG bytes. `dark`: the bar is dark, so the crayon is white.
#[allow(dead_code)]
pub fn png(dark: bool, scale: f32) -> Vec<u8> {
    let px = (18.0 * scale) as u32;
    draw_mark_pixmap(px, px, Transform::from_scale(scale, scale), dark, 0.7).encode_png().unwrap()
}

/// The menu bar flower as setup draws it, 18pt at `scale`: white crayon over the pink plate, the
/// way it looks in the menu bar people see (pictures of it sit on a dark menu bar or a dark tile).
pub fn mark_img(scale: f32) -> crate::riso::Img {
    let side = 18.0;
    let plate = crate::riso::Plate { w: side, h: side, scale };
    crate::riso::cached("menubar-mark-white".to_string(), &plate, || {
        let (pw, ph) = plate.px();
        let pm = draw_mark_pixmap(pw, ph, plate.transform(), true, 0.75);
        // tiny-skia pixmap is premultiplied RGBA; convert to straight RGBA for riso::cached.
        let mut out = pm.take();
        for px in out.chunks_exact_mut(4) {
            let a = px[3] as u32;
            if a > 0 && a < 255 {
                px[0] = ((px[0] as u32 * 255 + a / 2) / a).min(255) as u8;
                px[1] = ((px[1] as u32 * 255 + a / 2) / a).min(255) as u8;
                px[2] = ((px[2] as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
        out
    })
}

/// Parses `IRIS_SLIP_ANCHOR=x,y,w,h` (screen points), used under test to pin the slip to the test display.
fn parse_slip_anchor() -> Option<[f64; 4]> {
    let v = std::env::var("IRIS_SLIP_ANCHOR").ok()?;
    let n: Vec<f64> = v.split(',').filter_map(|x| x.parse().ok()).collect();
    (n.len() == 4).then(|| [n[0], n[1], n[2], n[3]])
}

/// Where the flower was when it was clicked: its frame in screen points, top-left origin.
pub type Clicked = Box<dyn Fn([f64; 4]) + 'static>;

#[cfg(target_os = "macos")]
mod mac {
    use std::cell::RefCell;

    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, NSObject};
    use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
    use objc2_app_kit::{NSApplication, NSImage, NSStatusBar, NSStatusItem};
    use objc2_foundation::{NSSize, NSString};

    use super::Clicked;

    thread_local! {
        static ON_CLICK: RefCell<Option<Clicked>> = const { RefCell::new(None) };
        static ITEM: RefCell<Option<(Retained<NSStatusItem>, Retained<Target>)>> = const { RefCell::new(None) };
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "IrisStatusTarget"]
        pub struct Target;

        impl Target {
            #[unsafe(method(clicked:))]
            fn clicked(&self, _sender: &AnyObject) {
                // Tests: hang the slip from this frame instead (the test display's bar), so a
                // click through accessibility never puts it on someone's screen.
                let frame = super::parse_slip_anchor().or_else(frame);
                if let Some(frame) = frame {
                    ON_CLICK.with(|c| if let Some(f) = c.borrow().as_ref() { f(frame) });
                }
            }
        }
    );

    /// The flower's frame in screen points, top-left origin.
    pub fn frame() -> Option<[f64; 4]> {
        ITEM.with(|i| {
            let item = i.borrow();
            let (item, _) = item.as_ref()?;
            if !item.isVisible() {
                return None;
            }
            let mtm = MainThreadMarker::new()?;
            let button = item.button(mtm)?;
            let window = button.window()?;
            let f = window.frame();
            if f.size.width <= 0.0 || f.size.height <= 0.0 {
                return None;
            }
            // Screen points have their origin bottom-left of the first screen; flip.
            let top = crate::primary_screen_height().unwrap_or(0.0);
            Some([f.origin.x, top - f.origin.y - f.size.height, f.size.width, f.size.height])
        })
    }

    /// Sets the tooltip on the macOS menu bar flower (`NSStatusBarButton.toolTip`).
    pub fn set_tooltip(tip: &str) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        ITEM.with(|i| {
            if let Some((item, _)) = i.borrow().as_ref()
                && let Some(button) = item.button(mtm)
            {
                button.setToolTip(Some(&NSString::from_str(tip)));
            }
        });
    }

    /// Shows or hides the flower in the menu bar without losing its user-dragged position.
    pub fn set_visible(visible: bool) {
        ITEM.with(|i| {
            if let Some((item, _)) = i.borrow().as_ref() {
                item.setVisible(visible);
            }
        });
    }

    /// Whether the flower is currently visible in the menu bar.
    pub fn is_visible() -> bool {
        ITEM.with(|i| i.borrow().as_ref().is_some_and(|(item, _)| item.isVisible()))
    }

    /// Puts the flower in the menu bar; `on_click` hears where it is each time it's clicked.
    pub fn install(on_click: Clicked) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        ON_CLICK.with(|c| *c.borrow_mut() = Some(on_click));
        let _ = NSApplication::sharedApplication(mtm);
        // Always white ink over the pink backing (matching Windows): Iris forces
        // `NSApp.appearance = .aqua` so its windows stay light paper, and a pink-backed
        // white flower reads crisply on both dark and light macOS menu bars.
        // Direct premultiplied RGBA -> CGImage -> NSImage: zero PNG encode/decode at boot.
        use foreign_types::ForeignType;
        let px = 36u32;
        let pm = super::draw_white_mark_pixmap(px);
        let space = core_graphics::color_space::CGColorSpace::create_device_rgb();
        let mut ctx = core_graphics::context::CGContext::create_bitmap_context(
            None,
            px as usize,
            px as usize,
            8,
            px as usize * 4,
            &space,
            core_graphics::base::kCGImageAlphaPremultipliedLast,
        );
        ctx.data().copy_from_slice(pm.data());
        let Some(cg) = ctx.create_image() else { return };
        let image: Retained<NSImage> = unsafe {
            msg_send![mtm.alloc::<NSImage>(), initWithCGImage: cg.as_ptr() as *const objc2_core_graphics::CGImage, size: NSSize::new(18.0, 18.0)]
        };
        image.setTemplate(false);
        image.setAccessibilityDescription(Some(&NSString::from_str("Iris")));
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(-2.0);
        let target: Retained<Target> = unsafe { msg_send![Target::alloc(mtm), init] };
        if let Some(button) = item.button(mtm) {
            button.setImage(Some(&image));
            unsafe {
                button.setTarget(Some(&target));
                button.setAction(Some(sel!(clicked:)));
            }
        }
        ITEM.with(|i| *i.borrow_mut() = Some((item, target)));
    }
}

#[cfg(target_os = "macos")]
pub use mac::{install, is_visible, set_tooltip, set_visible};

/// Shared human-readable tooltip text for both the macOS menu bar flower and the Windows tray icon.
pub fn status_tooltip(cx: &gpui::App) -> String {
    let install = crate::update_install::phase_on_page(cx);
    if install.is_user_visible_progress()
        || matches!(crate::updater::phase(cx), crate::updater::Phase::Updating(_))
    {
        return "Iris: updating".into();
    }
    if matches!(install, crate::update_install::InstallPhase::Failed { .. }) {
        return "Iris: update failed".into();
    }
    let verdict = crate::update_watch::verdict(cx);
    if verdict.is_hard() {
        return "Iris: update needed".into();
    }
    if !crate::live_setup::progress(cx).is_complete() {
        return "Iris: finish setup".into();
    }
    let chosen = crate::live_setup::chosen_id(cx);
    let chosen_on_disk = crate::live_setup::chosen_on_disk(cx);
    let away = crate::live_place::away(cx).is_some();
    let state = match crate::brain::get(cx) {
        // The chosen drive isn't connected: said as that, never as "not downloaded".
        Some(b) if away && !matches!(b.read(cx).engine, crate::brain::Engine::Ready(_) | crate::brain::Engine::Loading(_)) => "the model's drive isn't connected",
        Some(b) => {
            let b = b.read(cx);
            if !b.alive {
                "stopped"
            } else if !b.engine.applies_to(chosen.as_deref()) {
                if chosen_on_disk { "resting" } else { "model not downloaded" }
            } else {
                match &b.engine {
                    crate::brain::Engine::Ready(_) => "ready",
                    crate::brain::Engine::Loading(_) => "waking up",
                    crate::brain::Engine::Downloading { .. } => "getting the model",
                    crate::brain::Engine::Failed { failure, .. } if failure.kind == "stopped" => "stopped",
                    crate::brain::Engine::Failed { .. } => "the model needs a look",
                    crate::brain::Engine::Idle if !chosen_on_disk => "model not downloaded",
                    crate::brain::Engine::Idle => "resting",
                }
            }
        }
        None => "resting",
    };
    if matches!(
        verdict,
        crate::update_policy::Verdict::Available { .. } | crate::update_policy::Verdict::Recommended { .. }
    ) {
        let ready = verdict.target().is_some_and(|t| crate::update_install::is_staged_for(t, cx));
        return format!("Iris: {state} · {}", if ready { "update ready" } else { "a new version is out" });
    }
    format!("Iris: {state}")
}

/// Observes model, update, install, and settings state to keep the macOS menu bar flower tooltip fresh.
#[cfg(target_os = "macos")]
pub fn watch_tooltip(cx: &mut gpui::App) {
    let refresh = |cx: &gpui::App| set_tooltip(&status_tooltip(cx));
    refresh(cx);
    if let Some(brain) = crate::brain::get(cx) {
        cx.observe(&brain, move |_, cx| refresh(cx)).detach();
    }
    let watch = crate::update_watch::state(cx);
    cx.observe(&watch, move |_, cx| refresh(cx)).detach();
    let inst = crate::update_install::state(cx);
    cx.observe(&inst, move |_, cx| refresh(cx)).detach();
    let up = crate::updater::state(cx);
    cx.observe(&up, move |_, cx| refresh(cx)).detach();
    let sig = crate::app::settings_signal(cx);
    cx.observe(&sig, move |_, cx| refresh(cx)).detach();
}

/// The frame to hang the slip from when it's opened without a click on the flower: the test
/// display's (`IRIS_SLIP_ANCHOR=x,y,w,h`), or the flower's own.
pub fn anchor() -> [f64; 4] {
    if let Some(f) = parse_slip_anchor() {
        return f;
    }
    #[cfg(target_os = "macos")]
    if let Some(f) = mac::frame() {
        return f;
    }
    [0.0, 0.0, 24.0, 24.0]
}

/// Where the pointer is, in screen points from the top-left of the first screen.
#[cfg(target_os = "macos")]
pub fn pointer() -> (f64, f64) {
    let p = objc2_app_kit::NSEvent::mouseLocation();
    let top = crate::primary_screen_height().unwrap_or(0.0);
    (p.x, top - p.y)
}

/// Windows: the pointer, in the points GPUI places windows in.
#[cfg(windows)]
pub fn pointer() -> (f64, f64) {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut p = POINT::default();
    if unsafe { GetCursorPos(&mut p) }.is_err() {
        return (0.0, 0.0);
    }
    let s = crate::screen_scale_at(p.x, p.y);
    (p.x as f64 / s, p.y as f64 / s)
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn pointer() -> (f64, f64) {
    (0.0, 0.0)
}

/// Windows installs its own tray icon in `tray::install`.
#[cfg(not(target_os = "macos"))]
pub fn install(_on_click: Clicked) {}

#[cfg(not(target_os = "macos"))]
pub fn set_visible(_visible: bool) {}

#[cfg(not(target_os = "macos"))]
#[allow(dead_code)]
pub fn is_visible() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::draw_white_mark_pixmap;

    #[test]
    fn menu_bar_flower_always_uses_white_ink_and_pink_backing() {
        let pm = draw_white_mark_pixmap(36);
        assert_eq!((pm.width(), pm.height()), (36, 36));
        let (pr, pg, pb) = crate::riso::ink::PINK;
        let mut white_px = 0usize;
        let mut pink_px = 0usize;
        let mut dark_ink_px = 0usize;
        for px in pm.data().chunks_exact(4) {
            let [r, g, b, a] = [px[0], px[1], px[2], px[3]];
            if a == 255 {
                if r >= 250 && g >= 250 && b >= 250 {
                    white_px += 1;
                } else if r.abs_diff(pr) <= 2 && g.abs_diff(pg) <= 2 && b.abs_diff(pb) <= 2 {
                    pink_px += 1;
                } else if r < 80 && g < 80 && b < 80 {
                    dark_ink_px += 1;
                }
            }
        }
        assert!(white_px > 40, "expected crisp white crayon strokes, got {white_px} white px");
        assert!(pink_px > 100, "expected pink plate + backing, got {pink_px} pink px");
        assert_eq!(dark_ink_px, 0, "menu bar mark must never draw dark/black ink");
        // Stem region (bottom quarter, near center x=18) must carry both white ink and pink backing.
        let mut stem_white = 0usize;
        let mut stem_pink = 0usize;
        for y in 26..35 {
            for x in 13..24 {
                let i = ((y * 36 + x) * 4) as usize;
                let [r, g, b, a] = [pm.data()[i], pm.data()[i + 1], pm.data()[i + 2], pm.data()[i + 3]];
                if a == 255 && r >= 250 && g >= 250 && b >= 250 {
                    stem_white += 1;
                } else if a >= 200 && r > b && r > g {
                    stem_pink += 1;
                }
            }
        }
        assert!(stem_white > 5, "expected white stem pixels, got {stem_white}");
        assert!(stem_pink > 10, "expected pink backing around stem for light menu bar contrast, got {stem_pink}");
        // Bottom row must not clip opaque pixels flat at the canvas edge.
        let bottom_opaque = (0..36)
            .filter(|&x| pm.data()[((35 * 36 + x) * 4 + 3) as usize] == 255)
            .count();
        assert_eq!(bottom_opaque, 0, "stem pink backing must not clip flat at row 35");
    }
}
