# Iris in GPUI

Iris's cross-platform desktop interface (macOS and Windows) in [GPUI](https://github.com/zed-industries/gpui),
released on crates.io and pinned to an exact version in `Cargo.toml`. The local model runs in the helper process (`gpui/brain` on macOS, `llama-server` on Windows).

## Key modules (`src/`)

- **Drawing & typography:** `riso.rs` (inks & riso printing), `pen.rs` (hand-drawn paths), `raster.rs` (`Sheet` CPU rasterizer for rotated/leaning elements), `parts.rs` (`z()` zoom, fonts, ink/riso helpers, layout rows, scrollbars), `controls.rs` (buttons, toggles, checkboxes, dropdown triggers), `menu_panel.rs` (printed dropdown menus), `confirm.rs`, `keycap.rs`, `icons.rs`, `letters.rs`, `rig.rs` (flower rig).
- **Settings, tones & keys:** `store.rs` (`Settings` JSON persistence & defaults), `tones.rs` (`ToneList`, built-in & custom tones, starting-tone rules), `keys.rs` (Carbon key codes, OS-aware keycaps, spoken triggers, shortcut conflict validation), `words.rs` (Mac ↔ Windows wording), `settings.rs`, `live_settings.rs`, `pages/` (nine Settings tabs + note demo).
- **Panel & flows:** `model.rs` (word diff & footer rules), `panel.rs`, `opening.rs`, `live.rs` (`OpeningView` & background `RigFeed`), `flow.rs` (open-panel & Quick Fix orchestration), `brain.rs`, `textbridge.rs` / `textbridge_win.rs`, `paste.rs`, `hotkey.rs`.
- **Menu bar slip, notes & setup:** `slip.rs`, `live_slip.rs`, `garden.rs`, `page.rs`, `menubar.rs` / `tray.rs`, `toast.rs`, `notes_live.rs`, `live_hint.rs`, `learn_words.rs`, `setup.rs`, `live_setup.rs`.
- **Updates:** `update_policy.rs`, `update_feed.rs`, `update_watch.rs`, `update_install.rs`, `update_win.rs`, `updater.rs`, `update_gate.rs`.
- **Tooling (`tooling` feature, on by default):** `scenes.rs`, `components.rs`, `driven.rs`, `mock.rs`.
- `fonts/`: fixed cuts of Martian Mono made by `tools/mono_cuts.py`.

## Run live (with `tooling` feature; `IRIS_TRACE=1` prints frame timings)

- `iris`: run Iris itself (`IRIS_OPEN_SETTINGS=1`, `IRIS_OPEN_PANEL=1`, `IRIS_SLIP_ANCHOR=x,y,w,h`, `IRIS_TEST_DISPLAY=x,y`, `IRIS_CONTROL=1` are supported for testing).
- `iris --live-panel [x y]`: the ⌃G moment. The flower grows and opens, and the panel unrolls; click a tone; Replace stamps the box, and the window goes.
- `iris --live-slip [x y]`: the menu bar slip alone, its garden alive. Click the rows.
- `iris --live-settings [x y] [page]`: Settings; the rail turns the page, each page scrolls.
- `iris --live-setup <state> [x y]`: a first-time setup state (`1-allow` … `done`) in its window.

None of the `--live-*` previews take the keyboard unless `IRIS_TAKE_KEYS=1` is set. `IRIS_REDUCE_MOTION=1` holds motion still.

## Headless snapshots (`tooling` feature, nothing on screen)

- `iris --snap <dir>`: every panel state, one PNG each.
- `iris --snap <file.png> --scene <name> --size WxH [--at t]`: one scene (`opening-full`, `opening-quick`, `slips`, `live-slip`, `toasts`, `menubar-hint`, `components`, `settings-<page>`, `setup-<state>`, `update-gate-*`).
- `iris --list-states`: prints the panel state captions.

## Build & test

- `cargo test`: unit tests with `tooling` enabled.
- `cargo test --no-default-features`: unit tests against the shipped release feature set.
- `cargo build --release --no-default-features`: the shipped app alone, without snapshot tooling.
- `cargo check --target x86_64-pc-windows-msvc --no-default-features`: type-check for Windows (on a Mac without `llvm-rc`, put a stub on `PATH` that writes an empty `.res`).
