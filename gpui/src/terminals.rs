//! Terminals. A paste there never replaces anything, not even what's selected: it's typed at the
//! prompt, and a line break in it runs whatever came before. So in a terminal Iris takes only what
//! the person selected, never the whole screen, and hands its answer over to copy: it never pastes.
//! The rules, with no window; `textbridge` and `textbridge_win` ask them.
//!
//! Warp counts as a terminal all over, its prompt too: that prompt is an editor, but nothing tells it
//! from the screen above it. Zed says nothing about its boxes, so what it puts beside a copy tells its
//! editor from its terminal (`copied`).
//!
//! JetBrains apps on a Mac give a box people write in a name, and their terminal none (`in_jetbrains`).
//! On Windows they say nothing about either, and a copy from their terminal is the same as one from a
//! file, notes and all. So the whole app counts as a terminal there (`hides_its_terminal`): in a file
//! too, Iris hands its answer over to copy.
//!
//! Windows' old console window (cmd in its own window, not in Windows Terminal; every one on Windows
//! 10) keeps the keyboard when Iris's panel opens, so the Enter its Copy button names would run what's
//! at the prompt. No panel there: both shortcuts fix what's selected and leave it to be pasted.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::textbridge::Scope;

/// Where a terminal is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Terminal {
    /// An app that is one (Terminal, iTerm, Windows Terminal), or one that says what's selected in its
    /// own (JetBrains').
    App,
    /// One drawn in a page: inside another app (VS Code, Cursor) or a browser.
    InPage,
    /// Warp: it reads as everything on its screen, its folder label and all, and never says what's
    /// selected.
    Warp,
    /// One that nothing tells from the boxes people write in, so the keyboard may be in either
    /// (`hides_its_terminal`).
    Hidden,
}

/// Mac apps that are terminals, by bundle ID; Windows ones, by program, in lower case.
const APPS: [&str; 23] = [
    "com.apple.Terminal",
    "com.googlecode.iterm2",
    "com.mitchellh.ghostty",
    "net.kovidgoyal.kitty",
    "com.github.wez.wezterm",
    "org.alacritty",
    "io.alacritty",
    "co.zeit.hyper",
    "org.tabby",
    "com.raphaelamorim.rio",
    "windowsterminal.exe",
    "openconsole.exe",
    "conhost.exe",
    "mintty.exe",
    "conemu.exe",
    "conemu64.exe",
    "putty.exe",
    "kitty.exe",
    "alacritty.exe",
    "wezterm-gui.exe",
    "hyper.exe",
    "tabby.exe",
    "rio.exe",
];

/// Warp, by bundle ID and by program.
const WARP: [&str; 3] = ["dev.warp.Warp-Stable", "dev.warp.Warp-Preview", "warp.exe"];

/// Windows that are terminals, whatever program they say they belong to: a console window belongs
/// to what runs in it.
const WINDOWS: [&str; 7] = [
    OLD_CONSOLE,
    "CASCADIA_HOSTING_WINDOW_CLASS",
    "PseudoConsoleWindow",
    "mintty",
    "VirtualConsoleClass",
    "PuTTY",
    "org.wezfurlong.wezterm",
];

/// Windows' old console window.
const OLD_CONSOLE: &str = "ConsoleWindowClass";

/// Whether a window, by its class, keeps the keyboard when Iris's panel opens over it.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn keeps_the_keyboard(window: &str) -> bool {
    window == OLD_CONSOLE
}

/// The boxes that take the keys of a terminal drawn in a page, by their class on that page: xterm.js's
/// (VS Code, Cursor, Hyper, Tabby and most web ones), and that of T3 Code, which draws its own. T3
/// Code's also holds the line at the prompt, for VoiceOver, so it read as a box people write in: Iris
/// offered Replace there and pasted the whole line, prompt and all, at the prompt.
const PAGE_BOXES: [&str; 2] = ["xterm-helper-textarea", "t3-ghostty-input"];

/// Whether the person is in a terminal: `app` is the bundle ID or the program, `window` the window's
/// class (Windows only) and `classes` those of the box with the keyboard, when it's in a page.
pub fn terminal(app: Option<&str>, window: &str, classes: &str) -> Option<Terminal> {
    if in_page(classes) {
        Some(Terminal::InPage)
    } else if app.is_some_and(|a| WARP.contains(&a)) {
        Some(Terminal::Warp)
    } else if app.is_some_and(|a| APPS.contains(&a)) || WINDOWS.contains(&window) {
        Some(Terminal::App)
    } else {
        None
    }
}

/// What JetBrains apps call an editor with no file or name of its own, in the languages they come in
/// (2026.3).
const NAMELESS: [&str; 4] = ["Editor", "编辑器", "エディター", "에디터"];

/// The terminal in a JetBrains app (PyCharm, IntelliJ IDEA, Android Studio…), by the `role` and `name`
/// the Mac is told for the box with the keyboard. The terminal is an editor nobody named; a file, the
/// commit message and the search boxes have names ("Editor for notes.txt", "Commit Message"). Their
/// older "classic" terminal says nothing at all, not even that it's a box. Any other box that isn't
/// named counts as a terminal too: offering Copy there is the safe mistake.
#[cfg_attr(windows, allow(dead_code))]
pub fn in_jetbrains(app: Option<&str>, role: &str, name: &str) -> Option<Terminal> {
    let jetbrains = app.is_some_and(|a| a.starts_with("com.jetbrains.") || a.starts_with("com.google.android.studio"));
    (jetbrains && (role.is_empty() || NAMELESS.contains(&name.trim()))).then_some(Terminal::App)
}

/// Android Studio is a JetBrains app that says Google made it.
const STUDIO: [&str; 2] = ["studio64.exe", "studio.exe"];

/// Whether this Windows app has a terminal in it that can't be told from its files: JetBrains apps, by
/// the `maker` their program names. `window` is the class every Java window has.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn hides_its_terminal(app: Option<&str>, window: &str, maker: &str) -> bool {
    window.starts_with("SunAwt") && (maker.starts_with("JetBrains") || app.is_some_and(|a| STUDIO.contains(&a)))
}

/// Whether a box in a page, by its classes there, is a terminal's.
pub fn in_page(classes: &str) -> bool {
    classes.split_whitespace().any(|c| PAGE_BOXES.contains(&c))
}

/// What to do with what was read in a terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Take {
    /// It's what the person selected.
    Read,
    /// Nothing says whether anything is selected: copying does.
    Copy,
    /// Nothing is selected.
    Nothing,
}

pub fn take(terminal: Terminal, read: Option<Scope>) -> Take {
    match (terminal, read) {
        (_, Some(Scope::Selection)) => Take::Read,
        // It let its whole screen be read and named no selection in it.
        (Terminal::App, Some(Scope::WholeField)) => Take::Nothing,
        // The box in a page holds only what's being typed. Neither it nor the others say what's selected.
        (Terminal::InPage | Terminal::Warp | Terminal::Hidden, Some(Scope::WholeField)) | (_, None) => Take::Copy,
    }
}

/// Zed, by bundle ID and by program: an editor with a terminal in it, and nothing says which of the
/// two has the keyboard. Its copies do: only the editor's have a note beside the words.
const ZED: [&str; 4] = ["dev.zed.Zed", "dev.zed.Zed-Preview", "dev.zed.Zed-Nightly", "zed.exe"];

/// What a copy turned out to be of, by the note its app left beside the words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Copied {
    Selection,
    /// Nothing was selected, so the app copied the whole line. A paste would land in the middle of it.
    Line,
    /// It came from a terminal.
    InTerminal,
}

/// The note for a copy of the whole line in the editors that say so by the kind of their copy (Windows).
pub const WHOLE_LINE: &str = "whole line";

/// `notes`: what the app wrote on the clipboard for itself (`copy_notes`).
pub fn copied(app: Option<&str>, notes: &str) -> Copied {
    // VS Code and its kin; Zed.
    if notes == WHOLE_LINE || notes.contains(r#""isFromEmptySelection":true"#) || notes.contains(r#""is_entire_line":true"#) {
        Copied::Line
    } else if is_zed(app) && !notes.contains(r#""is_entire_line""#) {
        Copied::InTerminal
    } else {
        Copied::Selection
    }
}

/// Whether the app is Zed, whose copies are only told apart by their note.
pub fn is_zed(app: Option<&str>) -> bool {
    app.is_some_and(|a| ZED.contains(&a))
}

/// Windows browsers. A web terminal's selection can't be copied there: Ctrl+C goes to the program in
/// it, and Ctrl+Shift+C, which copies in every other app's terminal, opens the browser's own tools.
const BROWSERS: [&str; 13] = [
    "chrome.exe",
    "msedge.exe",
    "firefox.exe",
    "brave.exe",
    "opera.exe",
    "vivaldi.exe",
    "arc.exe",
    "chromium.exe",
    "zen.exe",
    "librewolf.exe",
    "waterfox.exe",
    "thorium.exe",
    "duckduckgo.exe",
];

/// Whether Ctrl+Shift+C copies what's selected in a terminal in this Windows app's page.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn copies_with_shift(app: Option<&str>) -> bool {
    app.is_some_and(|a| !BROWSERS.contains(&a))
}

/// Whether to copy with Ctrl+Insert in this Windows app: nothing says whether the keyboard is in its
/// editor or in its terminal, where Ctrl+C with nothing selected stops the program that's running.
/// Both copy with Ctrl+Insert, which stops nothing.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn copies_with_insert(app: Option<&str>, terminal: Option<Terminal>) -> bool {
    is_zed(app) || terminal == Some(Terminal::Hidden)
}

/// Windows editors with a terminal in them.
const EDITORS: [&str; 9] = [
    "code.exe",
    "code - insiders.exe",
    "vscodium.exe",
    "cursor.exe",
    "windsurf.exe",
    "kiro.exe",
    "trae.exe",
    "positron.exe",
    "antigravity.exe",
];

/// T3 Code, which has a terminal in it too, on Windows and on a Mac. Its program is named after its
/// edition: "t3 code (nightly).exe".
const T3_CODE: [&str; 2] = ["t3 code", "com.t3tools.t3code"];

/// Whether the keyboard may be in a terminal in this app although nothing says so yet: such an app takes
/// up to a second to say where it is. On Windows, Ctrl+C in its terminal stops what runs there; on a Mac
/// a copy does no harm, but the answer mustn't be pasted at a prompt.
pub fn may_be_in_one(app: Option<&str>, says_where: bool) -> bool {
    !says_where && app.is_some_and(|a| EDITORS.contains(&a) || T3_CODE.iter().any(|t| a.starts_with(t)))
}

/// What was selected in a terminal, without the spaces that fill its lines to the window's width
/// (Windows Terminal hands those over too) or the line break at its end (a whole line selected
/// there has one): the person may paste the answer at the prompt, where it would run it.
pub fn selected(text: String) -> String {
    text.lines().map(str::trim_end).collect::<Vec<_>>().join("\n").trim_end().to_string()
}

static PRETEND: AtomicBool = AtomicBool::new(false);

/// `pretend in-terminal|off`: under test, the app being read counts as the Mac's own Terminal.
pub fn pretend(what: &str) -> bool {
    match what {
        "in-terminal" => PRETEND.store(true, Ordering::Relaxed),
        "off" => PRETEND.store(false, Ordering::Relaxed),
        _ => return false,
    }
    true
}

/// The app to judge by: the one being read, unless a test says otherwise.
pub fn app_to_judge(app: Option<&str>) -> Option<&str> {
    if crate::textbridge::under_test() && PRETEND.load(Ordering::Relaxed) { Some(APPS[0]) } else { app }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminals_are_known_by_app_window_or_the_box_in_a_page() {
        for app in APPS {
            assert_eq!(terminal(Some(app), "", ""), Some(Terminal::App), "{app}");
        }
        // cmd, PowerShell or a build in a console window: the window says so, not the program.
        for window in WINDOWS {
            assert_eq!(terminal(Some("python.exe"), window, ""), Some(Terminal::App), "{window}");
        }
        // VS Code: its terminal is one, its editor and its chat box aren't.
        for app in ["com.microsoft.VSCode", "code.exe", "com.google.Chrome"] {
            assert_eq!(terminal(Some(app), "Chrome_WidgetWin_1", "xterm-helper-textarea"), Some(Terminal::InPage));
            assert_eq!(terminal(Some(app), "Chrome_WidgetWin_1", "native-edit-context"), None);
            assert_eq!(terminal(Some(app), "Chrome_WidgetWin_1", ""), None);
        }
        // T3 Code: the same, and its terminal says so whichever app or browser it's in.
        for app in ["com.t3tools.t3code", "t3 code (nightly).exe", "com.google.Chrome"] {
            assert_eq!(terminal(Some(app), "Chrome_WidgetWin_1", "t3-ghostty-input"), Some(Terminal::InPage), "{app}");
            assert_eq!(terminal(Some(app), "Chrome_WidgetWin_1", "ProseMirror t3-ghostty-input-wide"), None, "{app}: people write there");
        }
        for app in WARP {
            assert_eq!(terminal(Some(app), "", ""), Some(Terminal::Warp), "{app}");
        }
        // Hyper is both; its box says what a read of it is worth.
        assert_eq!(terminal(Some("co.zeit.hyper"), "", "focus xterm-helper-textarea"), Some(Terminal::InPage));
        assert_eq!(terminal(Some("com.apple.TextEdit"), "", ""), None);
        assert_eq!(terminal(Some("notepad.exe"), "Notepad", ""), None);
        assert_eq!(terminal(None, "", ""), None);
    }

    /// The names as PyCharm 2026.3 gives them, and as its Chinese, Japanese and Korean have them.
    #[test]
    fn a_jetbrains_terminal_is_the_editor_nobody_named() {
        let py = Some("com.jetbrains.pycharm.ce");
        for name in NAMELESS {
            assert_eq!(in_jetbrains(py, "AXTextArea", name), Some(Terminal::App), "{name}");
        }
        assert_eq!(in_jetbrains(Some("com.google.android.studio"), "AXTextArea", "Editor"), Some(Terminal::App));
        // Its classic terminal: no role, no name.
        assert_eq!(in_jetbrains(py, "", ""), Some(Terminal::App));
        for name in ["Editor for a.txt", "a.txt 的编辑器", "a.txt のエディター", "a.txt에 대한 에디터", "Commit Message", "Search", ""] {
            assert_eq!(in_jetbrains(py, "AXTextArea", name), None, "{name}: people write there");
        }
        assert_eq!(in_jetbrains(Some("com.apple.TextEdit"), "AXTextArea", "Editor"), None);
        assert_eq!(in_jetbrains(Some("com.apple.TextEdit"), "", ""), None);
        assert_eq!(in_jetbrains(None, "", ""), None);
    }

    #[test]
    fn only_a_selection_is_ever_taken_from_a_terminal() {
        for t in [Terminal::App, Terminal::InPage, Terminal::Warp, Terminal::Hidden] {
            assert_eq!(take(t, Some(Scope::Selection)), Take::Read);
            assert_ne!(take(t, Some(Scope::WholeField)), Take::Read, "{t:?}: the whole screen, or the prompt");
            assert_eq!(take(t, None), Take::Copy);
        }
        // Nothing selected, and it said so: no ⌘C, which would only beep.
        assert_eq!(take(Terminal::App, Some(Scope::WholeField)), Take::Nothing);
        assert_eq!(selected("git comit -m \"x\"\n".into()), "git comit -m \"x\"");
        assert_eq!(selected("  two    \r\n\r\nlines   \r\n   ".into()), "  two\n\nlines");
    }

    /// The notes as Zed 1.33 and VS Code left them on the clipboard, December 2026.
    #[test]
    fn a_copy_says_whether_it_is_of_a_selection_a_line_or_a_terminal() {
        let zed = |line: bool| format!(r#"[{{"len":31,"is_entire_line":{line},"first_line_indent":0}}]"#);
        let code = |line: bool| format!(r#"vscode-editor-data{{"version":1,"isFromEmptySelection":{line},"multicursorText":null}}"#);
        for app in ZED {
            assert_eq!(copied(Some(app), &zed(false)), Copied::Selection);
            assert_eq!(copied(Some(app), &zed(true)), Copied::Line);
            assert_eq!(copied(Some(app), ""), Copied::InTerminal, "{app}: only its editor leaves a note");
        }
        for app in ["code.exe", "com.microsoft.VSCode"] {
            assert_eq!(copied(Some(app), &code(false)), Copied::Selection);
            assert_eq!(copied(Some(app), &code(true)), Copied::Line);
        }
        // An app that leaves no note is taken at its word, as ever.
        assert_eq!(copied(Some("com.tinyspeck.slackmacgap"), ""), Copied::Selection);
        assert_eq!(copied(None, ""), Copied::Selection);
    }

    #[test]
    fn a_web_terminal_in_a_windows_browser_is_never_sent_the_keys_that_open_its_tools() {
        assert!(!copies_with_shift(Some("msedge.exe")));
        assert!(!copies_with_shift(None));
        assert!(copies_with_shift(Some("code.exe")) && copies_with_shift(Some("cursor.exe")));
    }

    #[test]
    fn only_the_old_console_window_gets_no_panel() {
        for window in WINDOWS {
            assert_eq!(keeps_the_keyboard(window), window == "ConsoleWindowClass", "{window}");
        }
        assert!(!keeps_the_keyboard("Notepad") && !keeps_the_keyboard(""));
    }

    #[test]
    fn ctrl_c_is_never_sent_where_a_terminal_may_have_the_keyboard() {
        assert!(copies_with_insert(Some("zed.exe"), None));
        assert!(copies_with_insert(Some("pycharm64.exe"), Some(Terminal::Hidden)));
        assert!(!copies_with_insert(Some("slack.exe"), None) && !copies_with_insert(None, None));
    }

    /// The makers as PyCharm, WebStorm, Rider and Android Studio name them (2026.3).
    #[test]
    fn a_jetbrains_app_on_windows_counts_as_a_terminal_all_over() {
        for app in ["pycharm64.exe", "webstorm64.exe", "rider64.exe", "jetbrains_client64.exe"] {
            assert!(hides_its_terminal(Some(app), "SunAwtFrame", "JetBrains s.r.o."), "{app}");
        }
        assert!(hides_its_terminal(Some("studio64.exe"), "SunAwtFrame", "Google"));
        // Another Java app, and Google's browser.
        assert!(!hides_its_terminal(Some("jmeter.exe"), "SunAwtFrame", "Apache"));
        assert!(!hides_its_terminal(Some("chrome.exe"), "Chrome_WidgetWin_1", "Google LLC"));
        assert!(!hides_its_terminal(None, "", ""));
    }

    #[test]
    fn an_editor_that_has_not_said_where_the_keyboard_is_gets_no_ctrl_c() {
        for app in ["code.exe", "t3 code.exe", "t3 code (beta).exe", "t3 code (nightly).exe", "com.t3tools.t3code"] {
            assert!(may_be_in_one(Some(app), false), "{app}");
            assert!(!may_be_in_one(Some(app), true), "{app}");
        }
        // It's in the editor, which only copying reads; or an app with no terminal in it.
        assert!(!may_be_in_one(Some("slack.exe"), false));
        assert!(!may_be_in_one(None, false));
    }
}
