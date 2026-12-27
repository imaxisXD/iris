//! What a report says about this copy of Iris and this computer (`report::Facts`): what decides
//! whether the model runs and how fast. Never the computer's name, the person's, or a folder's.

use crate::report::Facts;
use gpui::App;

pub fn facts(cx: &mut App) -> Facts {
    let brain = crate::brain::get(cx).map(|b| {
        let b = b.read(cx);
        (b.chosen.clone(), b.recommended.clone(), b.backend.clone())
    });
    let (chosen, recommended, backend) = brain.unwrap_or_default();
    let memory = crate::model_compare::mac_memory_gb();
    let recommended = recommended.unwrap_or_else(|| crate::model_compare::recommended(memory).into());
    let chosen = crate::app::with_settings(|s| s.model.clone()).or(chosen).unwrap_or_else(|| recommended.clone());
    let usual = crate::live_place::shown(cx).usual;
    Facts {
        iris: format!("{} on {} {}", crate::updater::this_iris(), if crate::keys::is_mac() { "macOS" } else { "Windows" }, crate::pages::about::mac_os()),
        computer: computer(memory),
        graphics: graphics(backend == "vulkan"),
        model: model(&chosen, &recommended, usual),
        allowed: (!crate::live_setup::trusted()).then(|| "Iris isn't allowed to read text yet".into()),
        build: format!("build {}, {}, {}", crate::updater::commit().unwrap_or_else(|| "unknown".into()), std::env::consts::ARCH, if backend.is_empty() { "no helper yet" } else { &backend }),
    }
}

fn model(chosen: &str, recommended: &str, usual: bool) -> String {
    let name = |id: &str| crate::record::Model::of(id).name();
    let suits = if chosen == recommended { "what Iris recommends".into() } else { format!("Iris recommends {}", name(recommended)) };
    format!("{} ({suits}), kept in {}", name(chosen), if usual { "the usual place" } else { "a chosen folder" })
}

fn computer(memory: u32) -> String {
    let cores = std::thread::available_parallelism().map_or(0, |n| n.get());
    let (chip, count) = (chip().unwrap_or_else(|| "an unknown chip".into()), if crate::keys::is_mac() { "cores" } else { "threads" });
    let free = free_memory_gb(memory).map(|f| format!(", {f} GB free")).unwrap_or_default();
    format!("{chip}, {cores} {count}, {memory} GB memory{free}")
}

/// A maker's name for a part, on one line and no longer than they really are.
#[cfg(any(windows, target_os = "macos", test))]
fn tidy(s: &str) -> Option<String> {
    let s: String = s.replace("(R)", "").replace("(TM)", "").replace("(tm)", "").split_whitespace().collect::<Vec<_>>().join(" ");
    let s: String = s.chars().filter(|c| !c.is_control()).take(60).collect();
    (!s.is_empty()).then_some(s)
}

#[cfg(target_os = "macos")]
fn sysctl(name: &std::ffi::CStr, into: &mut [u8]) -> Option<usize> {
    unsafe extern "C" {
        fn sysctlbyname(name: *const std::ffi::c_char, old: *mut std::ffi::c_void, len: *mut usize, new: *mut std::ffi::c_void, new_len: usize) -> i32;
    }
    let mut len = into.len();
    // SAFETY: `into` is writable for the `len` bytes the call is told about, and nothing is set.
    let ok = unsafe { sysctlbyname(name.as_ptr(), into.as_mut_ptr().cast(), &mut len, std::ptr::null_mut(), 0) } == 0;
    ok.then_some(len.min(into.len()))
}

#[cfg(target_os = "macos")]
fn chip() -> Option<String> {
    let mut name = [0u8; 128];
    let len = sysctl(c"machdep.cpu.brand_string", &mut name)?;
    tidy(String::from_utf8_lossy(&name[..len]).trim_end_matches('\0'))
}

#[cfg(target_os = "macos")]
fn free_memory_gb(all: u32) -> Option<u32> {
    let mut percent = [0u8; 4];
    (sysctl(c"kern.memorystatus_level", &mut percent)? == 4).then(|| (all * u32::from_ne_bytes(percent).min(100) + 50) / 100)
}

#[cfg(windows)]
fn chip() -> Option<String> {
    tidy(&crate::update_feed::read_hklm_reg_sz(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", "ProcessorNameString")?)
}

#[cfg(windows)]
fn free_memory_gb(_: u32) -> Option<u32> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: `m` says how long it is, as the call asks.
    unsafe { GlobalMemoryStatusEx(&mut m) }.is_ok().then(|| (m.ullAvailPhys as f64 / 1_073_741_824.0).round() as u32)
}

#[cfg(not(any(target_os = "macos", windows)))]
fn chip() -> Option<String> {
    None
}

#[cfg(not(any(target_os = "macos", windows)))]
fn free_memory_gb(_: u32) -> Option<u32> {
    None
}

/// A Mac's graphics are its chip's.
#[cfg(not(windows))]
fn graphics(_in_use: bool) -> Option<String> {
    None
}

/// The cards in words, each once however many screens hang on it. Some computers have a long list of
/// made-up ones (for remote control, or screens over USB): the first three say what matters.
#[cfg(any(windows, test))]
fn cards_in_words(cards: &[(String, String)]) -> String {
    let mut seen: Vec<&(String, String)> = vec![];
    for card in cards {
        if !seen.iter().any(|s| s.0 == card.0) {
            seen.push(card);
        }
    }
    let more = seen.len().saturating_sub(3);
    let named = seen.iter().take(3).map(|(name, rest)| format!("{name}{rest}")).collect::<Vec<_>>().join("; ");
    match (named.is_empty(), more) {
        (true, _) => "none found".into(),
        (_, 0) => named,
        _ => format!("{named}; {more} more"),
    }
}

/// The graphics cards there are now, each with its memory and its driver.
#[cfg(windows)]
fn graphics(in_use: bool) -> Option<String> {
    use windows::Win32::Graphics::Gdi::{DISPLAY_DEVICEW, EnumDisplayDevicesW};
    use windows::core::PCWSTR;
    let words = |w: &[u16]| String::from_utf16_lossy(&w[..w.iter().position(|c| *c == 0).unwrap_or(w.len())]);
    let mut cards: Vec<(String, String)> = vec![];
    for i in 0..16 {
        let mut d = DISPLAY_DEVICEW { cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
        // SAFETY: `d` says how long it is, as the call asks.
        if !unsafe { EnumDisplayDevicesW(PCWSTR::null(), i, &mut d, 0) }.as_bool() {
            break;
        }
        let Some(name) = tidy(&words(&d.DeviceString)) else { continue };
        let key = words(&d.DeviceKey).to_lowercase().strip_prefix(r"\registry\machine\").map(String::from);
        let memory = key.as_deref().and_then(card_memory).filter(|b| *b > 0).map(|b| format!(", {} GB", (b as f64 / 1_073_741_824.0).round().max(1.0)));
        let driver = key.as_deref().and_then(|k| crate::update_feed::read_hklm_reg_sz(k, "DriverVersion")).and_then(|v| tidy(&v)).map(|v| format!(", driver {v}"));
        cards.push((name, format!("{}{}", memory.unwrap_or_default(), driver.unwrap_or_default())));
    }
    Some(format!("{}, {}", cards_in_words(&cards), if in_use { "in use" } else { "not in use" }))
}

#[cfg(windows)]
fn card_memory(key: &str) -> Option<u64> {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_QWORD, RegGetValueW};
    use windows::core::{PCWSTR, w};
    let sub: Vec<u16> = key.encode_utf16().chain([0]).collect();
    let (mut bytes, mut len) = (0u64, 8u32);
    // SAFETY: `sub` ends in a zero, and `bytes` is as long as `len` says.
    let read = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, PCWSTR(sub.as_ptr()), w!("HardwareInformation.qwMemorySize"), RRF_RT_REG_QWORD, None, Some((&raw mut bytes).cast()), Some(&mut len)) };
    read.is_ok().then_some(bytes)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_long_list_of_cards_stays_short_and_a_shorter_name_is_its_own_card() {
        let card = |name: &str| (name.to_string(), ", 12 GB".to_string());
        let (ti, plain) = (card("NVIDIA GeForce RTX 3060 Ti"), card("NVIDIA GeForce RTX 3060"));
        assert_eq!(super::cards_in_words(&[ti.clone(), ti.clone(), plain]), "NVIDIA GeForce RTX 3060 Ti, 12 GB; NVIDIA GeForce RTX 3060, 12 GB");
        let many: Vec<_> = (0..9).map(|i| card(&format!("{i}{}", "x".repeat(59)))).collect();
        let words = super::cards_in_words(&many);
        assert!(words.ends_with("; 6 more") && words.len() < 220, "{words}");
        assert_eq!(super::cards_in_words(&[]), "none found");
    }

    #[test]
    fn a_part_is_named_as_people_know_it() {
        assert_eq!(super::tidy("Intel(R) Core(TM) i5-12400   CPU\n").as_deref(), Some("Intel Core i5-12400 CPU"));
        assert_eq!(super::tidy(" \n"), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn this_mac_says_what_it_is() {
        let says = super::computer(16);
        assert!(says.contains(" cores, 16 GB memory, ") && !says.contains("unknown"), "{says}");
    }
}
