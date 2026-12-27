//! Canonical model catalog and comparison pips for Setup and Settings › Model & memory.
//!
//! Holds the single Rust-side table of model metadata (names, descriptions, strengths, and
//! offline/snapshot byte fallbacks matching `ModelChoice` on Mac and `LlamaModel` on Windows).
//! At runtime, live byte sizes reported by `iris-brain` in `hello` take precedence over the
//! fallback counts here.

use gpui::{Div, InteractiveElement, ParentElement, Role, StatefulInteractiveElement, Styled, div};

use crate::parts::*;
use crate::pen;
use crate::riso::{self, Plate, hue, ink, over};

/// Measured quality, speed, and memory footprint for a model (`ModelStrengths`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strengths {
    /// Share of English answers good enough to send, out of 100.
    pub english: u32,
    /// The same for Hindi and Hinglish drafts.
    pub hindi: u32,
    /// Seconds for a typical answer.
    pub seconds: f64,
    /// Memory it holds while loaded, in GB.
    pub memory_gb: f64,
}

/// Canonical metadata for one shipped Iris model (`ModelChoice` on Mac / `LlamaModel` on Windows).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelSpec {
    pub id: &'static str,
    pub name: &'static str,
    /// Separate system-fit line shown on its own horizontal riso strip ("16 GB+ Macs").
    pub best_for: &'static str,
    /// Short line on what the model does, kept separate from system requirements.
    pub line: &'static str,
    /// Fallback primary download bytes (what progress `fraction` 0..1 scales against).
    pub model_bytes: u64,
    /// Fallback total disk bytes (the model, with Best quality's drafter on Mac and the add-on Fast
    /// and Tiny use for Fix).
    pub download_bytes: u64,
    /// Shown to everyone; `false` appears under "Earlier models" only while on disk.
    pub current: bool,
    pub strengths: Strengths,
}

/// First three entries are Iris's current models (`best`, `fast`, `tiny`); the fourth (`lighter`)
/// is Iris's earlier trained Gemma 4 E2B, shown only while on disk.
pub const MAC_CATALOG: [ModelSpec; 4] = [
    ModelSpec {
        id: "best",
        name: "Best quality",
        best_for: "16 GB+ Macs",
        line: "Best in English and Hindi.",
        model_bytes: 4_570_000_000,
        download_bytes: 4_770_000_000,
        current: true,
        strengths: Strengths { english: 91, hindi: 85, seconds: 0.3, memory_gb: 3.7 },
    },
    ModelSpec {
        id: "fast",
        name: "Fast",
        best_for: "8 GB Macs",
        line: "Quick, light, and strong in English.",
        model_bytes: 1_080_000_000,
        download_bytes: 1_247_698_280,
        current: true,
        strengths: Strengths { english: 87, hindi: 59, seconds: 0.15, memory_gb: 1.6 },
    },
    ModelSpec {
        id: "tiny",
        name: "Tiny",
        best_for: "Lightest memory",
        line: "Smallest download and fastest replies.",
        model_bytes: 444_000_000,
        download_bytes: 501_867_312,
        current: true,
        strengths: Strengths { english: 78, hindi: 20, seconds: 0.08, memory_gb: 1.0 },
    },
    ModelSpec {
        id: "lighter",
        name: "Earlier lighter model",
        best_for: "Earlier 8 GB Mac model",
        line: "Replaced by Fast, which is smaller and quicker.",
        model_bytes: 3_770_000_000,
        download_bytes: 3_970_000_000,
        current: false,
        strengths: Strengths { english: 87, hindi: 59, seconds: 0.2, memory_gb: 2.9 },
    },
];

/// Windows GGUF catalog (llama.cpp on CPU; byte sizes match `LlamaModel.totalDownloadBytes` verbatim,
/// and `strengths.memory_gb` matches measured Windows 11 `llama-server` peak working set).
pub const WIN_CATALOG: [ModelSpec; 4] = [
    ModelSpec {
        id: "best",
        name: "Best quality",
        best_for: "16 GB+ PCs",
        line: "Best in English and Hindi.",
        model_bytes: 4_608_623_680,
        download_bytes: 4_608_623_680,
        current: true,
        strengths: Strengths { english: 91, hindi: 85, seconds: 1.4, memory_gb: 5.5 },
    },
    ModelSpec {
        id: "fast",
        name: "Fast",
        best_for: "8 GB+ PCs",
        line: "Quick, light, and strong in English.",
        model_bytes: 1_212_055_424,
        download_bytes: 1_355_044_288,
        current: true,
        strengths: Strengths { english: 87, hindi: 59, seconds: 0.4, memory_gb: 1.6 },
    },
    ModelSpec {
        id: "tiny",
        name: "Tiny",
        best_for: "4 GB PCs",
        line: "Smallest download and fastest replies.",
        model_bytes: 471_482_240,
        download_bytes: 517_504_192,
        current: true,
        strengths: Strengths { english: 78, hindi: 20, seconds: 0.2, memory_gb: 0.9 },
    },
    ModelSpec {
        id: "lighter",
        name: "Earlier lighter model",
        best_for: "Earlier 8 GB PC model",
        line: "Replaced by Fast, which is smaller and quicker.",
        model_bytes: 2_810_565_568,
        download_bytes: 2_810_565_568,
        current: false,
        strengths: Strengths { english: 87, hindi: 59, seconds: 0.6, memory_gb: 2.9 },
    },
];

/// Full model catalog for the current OS (current three + earlier `lighter`).
pub fn catalog() -> &'static [ModelSpec] {
    if crate::keys::is_mac() { &MAC_CATALOG } else { &WIN_CATALOG }
}

/// Iris's current three models (`best`, `fast`, `tiny`), offered to everyone in Setup and Settings.
pub fn current_models() -> &'static [ModelSpec] {
    &catalog()[..3]
}

/// Looks up a model by id (`ModelChoice` / `LlamaModel` raw value).
pub fn find(id: &str) -> Option<&'static ModelSpec> {
    catalog().iter().find(|m| m.id == id)
}

/// Looks up a model by id, defaulting to the first catalog entry (`best`).
pub fn spec(id: &str) -> &'static ModelSpec {
    find(id).unwrap_or(&catalog()[0])
}

/// Resolves live byte counts from `iris-brain` when reported (`download_bytes > 0`), falling back
/// to the catalog spec for offline/snapshot states.
pub fn resolve_bytes(spec: &ModelSpec, live_model_bytes: u64, live_download_bytes: u64) -> (u64, u64) {
    if live_download_bytes > 0 {
        let model = if live_model_bytes > 0 { live_model_bytes } else { live_download_bytes };
        (model, live_download_bytes)
    } else {
        (spec.model_bytes, spec.download_bytes)
    }
}

/// ("4.8", "GB") or ("444", "MB").
pub fn figure_and_unit(download_bytes: u64) -> (String, &'static str) {
    if download_bytes < 1_000_000_000 {
        (format!("{:.0}", download_bytes as f64 / 1e6), "MB")
    } else {
        (format!("{:.1}", download_bytes as f64 / 1e9), "GB")
    }
}

/// "4.8 GB" or "444 MB".
pub fn format_size(download_bytes: u64) -> String {
    let (v, u) = figure_and_unit(download_bytes);
    format!("{v} {u}")
}

/// "2.7 of 4.8 GB" or "220 of 444 MB": how much is in, out of what the button promised.
pub fn format_downloaded(model_bytes: u64, download_bytes: u64, fraction: f64) -> String {
    if download_bytes < 1_000_000_000 {
        format!("{:.0} of {:.0} MB", model_bytes as f64 * fraction / 1e6, download_bytes as f64 / 1e6)
    } else {
        format!("{:.1} of {:.1} GB", model_bytes as f64 * fraction / 1e9, download_bytes as f64 / 1e9)
    }
}

impl ModelSpec {
    pub fn size(&self) -> String {
        format_size(self.download_bytes)
    }
}

impl Strengths {
    /// By the model's id (`ModelChoice` / `LlamaModel` raw value).
    pub fn of(id: &str) -> Option<Strengths> {
        find(id).map(|m| m.strengths)
    }
}

/// Dots out of five, to the half: a share out of 100, or how quick an answer is.
pub fn dots_share(share: u32) -> f32 {
    (share as f32 / 20.0 * 2.0).round() / 2.0
}
pub fn dots_seconds(s: f64) -> f32 {
    if s <= 0.2 { 5.0 } else if s <= 0.3 { 4.0 } else if s <= 0.5 { 3.0 } else { 2.0 }
}

/// This computer's memory, in GB (`ModelChoice.macMemoryGB`), cached for the lifetime of the process.
pub fn mac_memory_gb() -> u32 {
    static GB: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *GB.get_or_init(|| {
        #[cfg(target_os = "macos")]
        {
            let mut size: u64 = 0;
            let mut len = std::mem::size_of::<u64>();
            let name = c"hw.memsize";
            unsafe { libc_sysctlbyname(name.as_ptr(), &mut size as *mut u64 as *mut _, &mut len, std::ptr::null_mut(), 0) };
            (size as f64 / 1_073_741_824.0).round() as u32
        }
        // Windows: the installed memory, as Task Manager rounds it.
        #[cfg(windows)]
        {
            use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
            let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
            if unsafe { GlobalMemoryStatusEx(&mut m) }.is_ok() {
                return (m.ullTotalPhys as f64 / 1_073_741_824.0).round() as u32;
            }
            16
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        16
    })
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    #[link_name = "sysctlbyname"]
    fn libc_sysctlbyname(name: *const std::ffi::c_char, oldp: *mut std::ffi::c_void, oldlenp: *mut usize, newp: *mut std::ffi::c_void, newlen: usize) -> i32;
}

/// `ModelChoice.recommended(memoryGB:)`: Best quality with 16 GB or more, Fast below that.
/// Windows (`LlamaModel.recommended(memoryGB:)`): Tiny on 4 GB PCs, Fast above 4 GB (on a CPU,
/// Best still comes near its time limits on long drafts).
pub fn recommended(memory_gb: u32) -> &'static str {
    if !crate::keys::is_mac() {
        return if memory_gb <= 4 { "tiny" } else { "fast" };
    }
    if memory_gb >= 16 { "best" } else { "fast" }
}

/// One dot (`Pip`): a pen circle, filled with the pink plate to `fill` (0, half or whole).
fn pip(fill: f32, seed: i64, scale: f32) -> Div {
    let s = 12.0;
    let mut e = sized(s, s);
    if fill > 0.0 {
        let plate = Plate { w: s, h: s, scale };
        let img = riso::cached(format!("pip-{seed}-{fill}"), &plate, || {
            let circle = tiny_skia::PathBuilder::from_circle(s / 2.0, s / 2.0, s / 2.0).unwrap();
            let mut mask = plate.fill(&circle);
            // Masked to the filled share, from the left.
            let (pw, ph) = plate.px();
            let keep = (s * fill * scale).round() as u32;
            let data = mask.data_mut();
            for y in 0..ph {
                for x in keep..pw {
                    data[(y * pw + x) as usize] = 0;
                }
            }
            riso::print(&plate, ink::PINK, seed, &mask, 1.0)
        });
        e = e.child(at(printed(s, s, &img), 0.0, 0.0));
    }
    // `Circle().strokeBorder(…, lineWidth: 1.2)`: the stroke inside the circle.
    e.child(at(drawn(s, s, pen::hand_ellipse(seed, 0.0, s - 1.2, s - 1.2).translated(0.6, 0.6), Some(1.2), over(hue::I12, 0.75, ink::PAPER)), 0.0, 0.0))
}

/// Five printed dots in one horizontal row, for setup's compact single-line model footer.
pub(crate) fn pip_row(score: f32, seed: i64, scale: f32) -> Div {
    let mut dots = div().flex().flex_row().gap(z(3.0)).items_center();
    for k in 0..5i64 {
        let fill = (score - k as f32).clamp(0.0, 1.0);
        dots = dots.child(with_zoom(zoom() * 0.84, || pip(fill, seed * 7 + k, scale)));
    }
    dots
}

/// `ModelPips`: English, Hindi and speed as dots out of five, then the memory as a figure.
pub fn pips(st: &Strengths, seed: i64, scale: f32) -> gpui::Stateful<Div> {
    let row = |label: &str, score: f32, seed: i64| {
        let mut dots = div().flex().flex_row().gap(z(4.0));
        for k in 0..5i64 {
            let fill = (score - k as f32).clamp(0.0, 1.0);
            let dy = ((k + seed) % 3) as f32 * 0.4 - 0.4;
            dots = dots.child(div().relative().left(z((k % 2) as f32 * 0.4)).top(z(dy)).child(pip(fill, seed * 7 + k, scale)));
        }
        div().flex().flex_row().gap(z(6.0)).items_center()
            .child(div().w(z(64.0)).child(t(label, caption(), hue::I10)))
            .child(dots)
    };
    let memory = div().flex().flex_row().gap(z(6.0)).items_center()
        .child(div().w(z(64.0)).child(t("Memory", caption(), hue::I10)))
        .child(t(format!("{:.1} GB", st.memory_gb), caption(), hue::I12));
    let spoken = format!("English: {} of 100 answers good enough to send. Hindi: {} of 100. An answer in about {:.1} seconds. Takes {:.1} GB of memory.",
                         st.english, st.hindi, st.seconds, st.memory_gb);
    div().flex().flex_col().gap(z(5.0))
        .child(row("English", dots_share(st.english), seed))
        .child(row("Hindi", dots_share(st.hindi), seed + 5))
        .child(row("Speed", dots_seconds(st.seconds), seed + 9))
        .child(memory)
        .id(gpui::SharedString::from(format!("model-pips-{seed}"))).role(Role::Label).aria_label(spoken)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recommended_follows_system_memory() {
        if crate::keys::is_mac() {
            assert_eq!(recommended(8), "fast");
            assert_eq!(recommended(16), "best");
            assert_eq!(recommended(48), "best");
        } else {
            assert_eq!(recommended(4), "tiny");
            assert_eq!(recommended(8), "fast");
            assert_eq!(recommended(16), "fast");
        }
    }

    #[test]
    fn catalog_layout_and_formatting_stay_consistent() {
        assert_eq!(current_models().iter().map(|m| m.id).collect::<Vec<_>>(), vec!["best", "fast", "tiny"]);
        assert!(current_models().iter().all(|m| m.current));
        assert!(!MAC_CATALOG[3].current && !WIN_CATALOG[3].current);
        assert_eq!(format_size(MAC_CATALOG[0].download_bytes), "4.8 GB");
        assert_eq!(format_size(MAC_CATALOG[1].download_bytes), "1.2 GB");
        assert_eq!(format_size(MAC_CATALOG[2].download_bytes), "502 MB");
        assert_eq!(format_size(WIN_CATALOG[0].download_bytes), "4.6 GB");
        assert_eq!(format_size(WIN_CATALOG[1].download_bytes), "1.4 GB");
        assert_eq!(format_size(WIN_CATALOG[2].download_bytes), "518 MB");
        assert_eq!(format_downloaded(4_580_000_000, 4_780_000_000, 0.5), "2.3 of 4.8 GB");
        assert_eq!(format_downloaded(444_000_000, 444_000_000, 0.5), "222 of 444 MB");
        // Live brain sizes override static fallbacks when present.
        assert_eq!(resolve_bytes(&MAC_CATALOG[0], 5_000_000_000, 5_200_000_000), (5_000_000_000, 5_200_000_000));
        assert_eq!(resolve_bytes(&MAC_CATALOG[0], 0, 5_200_000_000), (5_200_000_000, 5_200_000_000));
        assert_eq!(resolve_bytes(&MAC_CATALOG[0], 0, 0), (MAC_CATALOG[0].model_bytes, MAC_CATALOG[0].download_bytes));
    }

    #[test]
    fn windows_catalog_never_mentions_mac() {
        for c in WIN_CATALOG {
            assert!(!c.name.contains("Mac"), "WIN_CATALOG name contained Mac: {}", c.name);
            assert!(!c.best_for.contains("Mac"), "WIN_CATALOG best_for contained Mac: {}", c.best_for);
            assert!(!c.line.contains("Mac"), "WIN_CATALOG line contained Mac: {}", c.line);
            assert!(!c.line.contains("Trained for Iris"), "WIN_CATALOG line still has Trained for Iris: {}", c.line);
        }
        for c in MAC_CATALOG {
            assert!(!c.line.contains("Trained for Iris"), "MAC_CATALOG line still has Trained for Iris: {}", c.line);
        }
    }
}
