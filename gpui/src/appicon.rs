//! An app's icon as the Mac draws it (`NSWorkspace.icon(forFile:)`, as the Swift app asks for
//! it): the current icon, in the current light or dark appearance, drawn `n` pixels square.

/// The app at `path`'s icon, `n` pixels square, straight RGBA.
#[cfg(target_os = "macos")]
pub fn of_app(path: &str, n: u32) -> Option<Vec<u8>> {
    use core_graphics::color_space::CGColorSpace;
    use core_graphics::context::CGContext;
    use core_graphics::geometry::{CGPoint, CGRect, CGSize};
    use foreign_types::ForeignType;
    use objc2::msg_send;
    use objc2::rc::autoreleasepool;
    use objc2::runtime::AnyObject;
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSRect, NSString};

    autoreleasepool(|_| {
        let ws = NSWorkspace::sharedWorkspace();
        let image = ws.iconForFile(&NSString::from_str(path));
        let side = n as f64;
        let mut rect = NSRect::new(objc2_foundation::NSPoint::new(0.0, 0.0), objc2_foundation::NSSize::new(side, side));
        let cg: *mut objc2_core_graphics::CGImage = unsafe { msg_send![&image, CGImageForProposedRect: &mut rect, context: std::ptr::null::<AnyObject>(), hints: std::ptr::null::<AnyObject>()] };
        if cg.is_null() {
            return None;
        }
        let space = CGColorSpace::create_device_rgb();
        let mut ctx = CGContext::create_bitmap_context(None, n as usize, n as usize, 8, n as usize * 4, &space,
            core_graphics::base::kCGImageAlphaPremultipliedLast);
        let cg_image = unsafe { core_graphics::image::CGImage::from_ptr(cg as *mut _) };
        ctx.draw_image(CGRect::new(&CGPoint::new(0.0, 0.0), &CGSize::new(side, side)), &cg_image);
        // The image belongs to the NSImage: don't release it with ours.
        std::mem::forget(cg_image);
        let mut out = ctx.data().to_vec();
        // Premultiplied to straight alpha.
        for p in out.chunks_exact_mut(4) {
            let a = p[3] as u32;
            if a > 0 && a < 255 {
                for c in &mut p[..3] {
                    *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
        Some(out)
    })
}

#[cfg(not(target_os = "macos"))]
pub fn of_app(_path: &str, _n: u32) -> Option<Vec<u8>> {
    None
}

/// Where the app with this bundle ID is installed.
#[cfg(target_os = "macos")]
pub fn path_of(bundle: &str) -> Option<String> {
    use objc2::rc::autoreleasepool;
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::NSString;
    autoreleasepool(|_| {
        let url = NSWorkspace::sharedWorkspace().URLForApplicationWithBundleIdentifier(&NSString::from_str(bundle))?;
        url.path().map(|p| p.to_string())
    })
}

/// Windows: the program, by its file name ("notepad.exe"), from the apps Iris lists.
#[cfg(windows)]
pub fn path_of(bundle: &str) -> Option<String> {
    crate::apps_win::path_of(bundle)
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn path_of(_bundle: &str) -> Option<String> {
    None
}

/// An app's name as Finder shows it, without ".app" (`InstalledApps.name(at:)`); on Windows,
/// the program's own name ("Microsoft Edge").
pub fn display_name(path: &str) -> String {
    #[cfg(windows)]
    return crate::textbridge::program_name(path);
    #[cfg(not(windows))]
    std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().trim_end_matches(".app").to_string()).unwrap_or_default()
}

/// The name of the app with this bundle ID, as Finder shows it, or the ID when it isn't on
/// this Mac (`AppIconView.name(for:)`).
pub fn name_of(bundle: &str) -> String {
    path_of(bundle).map(|p| display_name(&p)).unwrap_or_else(|| bundle.to_string())
}

/// Every app in the Applications folders, open or not, by name (`InstalledApps.all`): (bundle
/// ID, name, path). Iris itself is left out.
pub fn installed() -> Vec<(String, String, String)> {
    #[cfg(windows)]
    return crate::apps_win::installed();
    #[cfg(not(windows))]
    installed_mac()
}

#[cfg(not(windows))]
fn installed_mac() -> Vec<(String, String, String)> {
    let home = std::env::var("HOME").unwrap_or_default();
    let roots = ["/Applications".to_string(), "/System/Applications".into(), "/System/Applications/Utilities".into(), format!("{home}/Applications")];
    let me = crate::store::bundle_id();
    let mut seen = std::collections::HashSet::new();
    let mut apps = vec![];
    for root in roots {
        let Ok(dir) = std::fs::read_dir(&root) else { continue };
        let mut entries: Vec<_> = dir.flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.ends_with(".app")).collect();
        entries.sort();
        for entry in entries {
            let path = format!("{root}/{entry}");
            let Some(id) = bundle_id_at(&path) else { continue };
            if id == me || id == "local.iris.app" || !seen.insert(id.clone()) {
                continue;
            }
            apps.push((id, display_name(&path), path));
        }
    }
    apps.sort_by_key(|a| a.1.to_lowercase());
    apps
}

/// The bundle ID of the app at `path`, from its Info.plist.
#[cfg(target_os = "macos")]
fn bundle_id_at(path: &str) -> Option<String> {
    use objc2::rc::autoreleasepool;
    use objc2_foundation::{NSBundle, NSString};
    autoreleasepool(|_| Some(NSBundle::bundleWithPath(&NSString::from_str(path))?.bundleIdentifier()?.to_string()))
}

#[cfg(not(any(target_os = "macos", windows)))]
fn bundle_id_at(_path: &str) -> Option<String> {
    None
}

#[cfg(windows)]
fn choose_program_win() -> Option<(String, String)> {
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::UI::Controls::Dialogs::{GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW};
    let filter: Vec<u16> = "Programs (*.exe)\0*.exe\0\0".encode_utf16().collect();
    let dir: Vec<u16> = std::env::var("ProgramFiles").unwrap_or_else(|_| "C:\\Program Files".into()).encode_utf16().chain([0]).collect();
    let title: Vec<u16> = "Choose an app".encode_utf16().chain([0]).collect();
    let mut buf = [0u16; 1024];
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrInitialDir: PCWSTR(dir.as_ptr()),
        lpstrTitle: PCWSTR(title.as_ptr()),
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if !unsafe { GetOpenFileNameW(&mut ofn) }.as_bool() {
        return None;
    }
    let path = String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(0)]);
    let id = std::path::Path::new(&path).file_name()?.to_string_lossy().to_lowercase();
    Some((id, crate::textbridge::program_name(&path)))
}

/// Native file-picker dialog for choosing an unlisted app (`Choose another app…` in Settings › Apps):
/// `(bundle ID, name)` of the chosen app. Runs its own modal loop (never call while `App` is borrowed).
/// Under test it opens nothing and answers `None`.
pub fn choose_app() -> Option<(String, String)> {
    if crate::textbridge::under_test() {
        eprintln!("apps: Choose another app… would open the Mac's file panel here");
        return None;
    }
    #[cfg(target_os = "macos")]
    {
        use objc2::MainThreadMarker;
        use objc2_app_kit::{NSModalResponseOK, NSOpenPanel};
        use objc2_foundation::{NSArray, NSString, NSURL};
        let mtm = MainThreadMarker::new()?;
        let panel = NSOpenPanel::openPanel(mtm);
        panel.setDirectoryURL(Some(&NSURL::fileURLWithPath(&NSString::from_str("/Applications"))));
        #[allow(deprecated)]
        panel.setAllowedFileTypes(Some(&NSArray::from_retained_slice(&[NSString::from_str("app")])));
        if panel.runModal() != NSModalResponseOK {
            return None;
        }
        let path = panel.URL()?.path()?.to_string();
        let id = bundle_id_at(&path)?;
        Some((id, display_name(&path)))
    }
    #[cfg(windows)]
    {
        choose_program_win()
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    None
}

const IRIS_ICON_PNG: &[u8] = include_bytes!("../../assets/icon.png");

/// Iris's real warm-paper/white app icon (`assets/icon.png`), resized crisply for `side` points at
/// `scale`. Used wherever Iris shows its own app icon (e.g. Setup's Accessibility row) — never a
/// dark/black tile, since Iris is light-only.
pub fn iris_icon_img(side: f32, scale: f32) -> crate::riso::Img {
    let plate = crate::riso::Plate { w: side, h: side, scale };
    let (pw, ph) = plate.px();
    crate::riso::cached(format!("iris-app-icon-{pw}x{ph}"), &plate, || {
        let src = image::load_from_memory(IRIS_ICON_PNG)
            .expect("embedded assets/icon.png must decode")
            .to_rgba8();
        image::imageops::resize(&src, pw, ph, image::imageops::FilterType::Lanczos3).into_raw()
    })
}
