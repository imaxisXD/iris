# Iris's copy of gpui_platform_windows

[gpui_platform_windows 0.3.0](https://crates.io/crates/gpui_platform_windows/0.3.0), GPUI's Windows
side, exactly as crates.io has it (Apache 2.0, `LICENSE-APACHE`), with the change below.
`gpui/Cargo.toml` puts it in place of the published one (`[patch.crates-io]`).

**Drop this at the next GPUI release.** GPUI has fixed the same thing in
[#711](https://github.com/zed-industries/gpui/pull/711), merged on 17 December 2026, after 0.3.0.
Delete this folder and the `[patch.crates-io]` entry once Iris is on a release that has it.

## The change

**The vsync thread sleeps while no window is open.** Published, it waits for every screen refresh
from launch to quit, even with nothing open. For Iris that's all day in the notification area, and
it keeps the desktop compositor (`dwm.exe`) running while the screen is still.

- `src/vsync_worker.rs`: GPUI's own file from #711, unchanged, with its tests.
- `src/platform.rs` (lines marked `Iris:`, and where the thread is started and stopped): the loop
  runs in that worker. Opening a window wakes it, after the window is in the list it reads.
- Asleep, it still looks at the graphics device twice a second, as #711 does, so a lost one is
  replaced before the next window needs it. A display change or the computer waking up makes it
  look at once.

Where it differs from #711: that one also sleeps while windows are open but hidden or minimized.
Its changes to `window.rs` for that are written for files 0.3.0 doesn't have, and Iris closes its
windows rather than hiding them, so this copy sleeps only with none open.
