//! Native file-picker dialog for choosing an unlisted app (`Choose another app…` in Settings › Apps).
//! Dropdown menus themselves are drawn by Iris in `menu_panel.rs`, never by OS native menus.

#[cfg(windows)]
mod win {
    /// Windows' Open dialog on Program Files, for a program: (file name, its name).
    pub fn choose_program() -> Option<(String, String)> {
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
}

/// `NSOpenPanel` on /Applications (Windows: its Open dialog for a program), for an app that isn't listed:
/// (bundle ID, name) of the app chosen. Runs its own modal loop (never call while `App` is borrowed).
/// Under test it opens nothing and answers none: a panel would come up on someone's screen.
pub fn choose_app() -> Option<(String, String)> {
    if crate::textbridge::under_test() {
        eprintln!("apps: Choose another app… would open the Mac's file panel here");
        return None;
    }
    #[cfg(target_os = "macos")]
    {
        use objc2::MainThreadMarker;
        use objc2_app_kit::{NSModalResponseOK, NSOpenPanel};
        use objc2_foundation::{NSArray, NSBundle, NSString, NSURL};
        let mtm = MainThreadMarker::new()?;
        let panel = NSOpenPanel::openPanel(mtm);
        panel.setDirectoryURL(Some(&NSURL::fileURLWithPath(&NSString::from_str("/Applications"))));
        #[allow(deprecated)]
        panel.setAllowedFileTypes(Some(&NSArray::from_retained_slice(&[NSString::from_str("app")])));
        if panel.runModal() != NSModalResponseOK {
            return None;
        }
        let path = panel.URL()?.path()?.to_string();
        let id = NSBundle::bundleWithPath(&NSString::from_str(&path))?.bundleIdentifier()?.to_string();
        Some((id, crate::appicon::display_name(&path)))
    }
    #[cfg(windows)]
    {
        win::choose_program()
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    None
}
