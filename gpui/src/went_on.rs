//! Whether somebody typed or clicked while Quick Fix was checking. In a box it can't look at again their
//! words may not be selected any more, or the cursor may stand somewhere else, so nothing is pasted; and
//! an answer that's for the panel doesn't take the keyboard from them.
//!
//! Every few milliseconds, from the moment the box was read until the answer lands, Iris looks at which
//! keys and mouse buttons are down: never kept, never written down, and only yes or no comes out.
//! Its own copying is over by then, the shortcut's keys don't count until they've come up once, and
//! nor do Control and the like on their own. A key that a remapper or an on-screen keyboard presses
//! counts as one pressed by hand. Moving the pointer and turning the wheel aren't typing, and nor are the
//! keys that scroll while the text is one that can only be read.
//!
//! On a Mac a press can come and go between two looks, so its counters are asked as well. From macOS 27
//! they learn of a press up to half a second late, and give a time up to half a second before it: Iris's
//! own copying never counts as typing for that, but a very quick press soon after the read, or just
//! before the answer, can be missed.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

const EVERY: Duration = Duration::from_millis(10);

/// The look-out. It stops when this is dropped.
pub struct WentOn(Arc<Seen>);

struct Seen {
    began: Instant,
    /// A key that types, or a click.
    pressed: AtomicBool,
    /// A key that turns a page over (`scrolls`).
    scrolled: AtomicBool,
    /// When the last key held since before it began came up, in milliseconds after that.
    free: AtomicU64,
}

/// What somebody did since the box was read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Since {
    Nothing,
    /// Typed, or clicked.
    WentOn,
    /// There was no look-out to tell.
    Unknown,
}

impl WentOn {
    /// From now on. None when it can't begin (a computer out of threads): then nobody can tell.
    pub fn watch() -> Option<WentOn> {
        Self::begin(|look_out| std::thread::Builder::new().name("went-on".into()).spawn(look_out).map(drop))
    }

    fn begin(thread: impl FnOnce(Box<dyn FnOnce() + Send>) -> std::io::Result<()>) -> Option<WentOn> {
        let seen = Arc::new(Seen { began: Instant::now(), pressed: AtomicBool::new(false), scrolled: AtomicBool::new(false), free: AtomicU64::new(0) });
        let theirs = Arc::downgrade(&seen);
        thread(Box::new(move || {
            // Under test it isn't Iris's keyboard to look at.
            if crate::textbridge::under_test() || cfg!(test) {
                return;
            }
            let mut held = (0..KEYS).filter(|k| types(*k) && key(*k).0).collect::<Vec<_>>();
            while let Some(seen) = theirs.upgrade() {
                let holding = !held.is_empty();
                match look(&mut held, KEYS, key) {
                    Pressed::Typing => {
                        seen.pressed.store(true, Ordering::SeqCst);
                        return;
                    }
                    Pressed::Scrolling => seen.scrolled.store(true, Ordering::SeqCst),
                    Pressed::Nothing => {}
                }
                if holding {
                    seen.free.store(seen.began.elapsed().as_millis() as u64, Ordering::SeqCst);
                }
                drop(seen);
                std::thread::sleep(EVERY);
            }
        }))
        .ok()?; // told: Since::Unknown, which every answer that needed it says
        Some(WentOn(seen))
    }

    /// `reading`: the text can't be edited where it is, so a key that scrolls it is still reading it.
    pub fn since(this: Option<&WentOn>, reading: bool) -> Since {
        let Some(WentOn(seen)) = this else { return Since::Unknown };
        // The Mac's counters can't say which key it was: the one that scrolled, when there was one.
        let scrolled = seen.scrolled.load(Ordering::SeqCst);
        let gone = seen.pressed.load(Ordering::SeqCst)
            || if scrolled { !reading } else { counted_since(last_counted(), seen.began.elapsed(), Duration::from_millis(seen.free.load(Ordering::SeqCst))) };
        if gone { Since::WentOn } else { Since::Nothing }
    }
}

/// What one look saw.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pressed {
    Nothing,
    /// Only keys that turn a page over.
    Scrolling,
    /// Any other key, or a click.
    Typing,
}

/// One look: `key` says whether a key is down, and whether it went down since the look before (only
/// Windows knows). `held` are the ones down since before the first look, which count once they've been up.
fn look(held: &mut Vec<u16>, keys: u16, key: impl Fn(u16) -> (bool, bool)) -> Pressed {
    let mut pressed = Pressed::Nothing;
    for k in (0..keys).filter(|k| types(*k)) {
        let (down, since) = key(k);
        if let Some(at) = held.iter().position(|h| *h == k) {
            if !down {
                held.swap_remove(at);
            }
        } else if down || since {
            if !scrolls(k) {
                pressed = Pressed::Typing;
            } else if pressed == Pressed::Nothing {
                pressed = Pressed::Scrolling;
            }
        }
    }
    pressed
}

/// Whether a press the counters put `ago` came after the look-out began, `elapsed` ago, and the keys
/// held then had come up, `free` after that. 50 ms for the clocks to agree.
fn counted_since(ago: Option<Duration>, elapsed: Duration, free: Duration) -> bool {
    ago.is_some_and(|ago| ago + free + Duration::from_millis(50) < elapsed)
}

/// Keys by their place, then the mouse's buttons.
#[cfg(target_os = "macos")]
const KEYS: u16 = 128 + 3;

/// Not Command, Shift, Caps Lock, Option, Control and fn; nor the sound keys.
#[cfg(target_os = "macos")]
fn types(k: u16) -> bool {
    !matches!(k, 54..=63 | 72..=74)
}

/// Space, Page Up and Page Down, Home and End, and the arrows.
#[cfg(target_os = "macos")]
fn scrolls(k: u16) -> bool {
    matches!(k, 49 | 115 | 116 | 119 | 121 | 123..=126)
}

#[cfg(target_os = "macos")]
fn key(k: u16) -> (bool, bool) {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceKeyState(state: i32, key: u16) -> bool;
        fn CGEventSourceButtonState(state: i32, button: u32) -> bool;
    }
    const SESSION: i32 = 0;
    let down = unsafe { if k < 128 { CGEventSourceKeyState(SESSION, k) } else { CGEventSourceButtonState(SESSION, (k - 128).into()) } };
    (down, false)
}

#[cfg(target_os = "macos")]
fn last_counted() -> Option<Duration> {
    if cfg!(test) || crate::textbridge::under_test() {
        return None;
    }
    Duration::try_from_secs_f64(crate::hotkey::seconds_since_a_press()).ok()
}

/// Windows' own numbers for them (`VK_…`), the mouse's buttons among them.
#[cfg(not(target_os = "macos"))]
const KEYS: u16 = 0xFF;

/// Not Shift, Ctrl, Alt, Caps Lock and the Windows keys; nor the sound and music keys.
#[cfg(not(target_os = "macos"))]
fn types(k: u16) -> bool {
    !matches!(k, 0 | 0x10..=0x12 | 0x14 | 0x5B | 0x5C | 0xA0..=0xA5 | 0xAD..=0xB3)
}

/// Space, Page Up and Page Down, End and Home, and the arrows.
#[cfg(not(target_os = "macos"))]
fn scrolls(k: u16) -> bool {
    matches!(k, 0x20..=0x28)
}

#[cfg(windows)]
fn key(k: u16) -> (bool, bool) {
    let state = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(k.into()) } as u16;
    (state & 0x8000 != 0, state & 1 != 0)
}

#[cfg(not(any(target_os = "macos", windows)))]
fn key(_: u16) -> (bool, bool) {
    (false, false)
}

#[cfg(not(target_os = "macos"))]
fn last_counted() -> Option<Duration> {
    None
}

#[cfg(test)]
mod tests {
    use super::{counted_since, look, scrolls, types, Pressed, Since, WentOn};
    use std::time::Duration;

    #[cfg(target_os = "macos")]
    const CONTROL: u16 = 59;
    #[cfg(not(target_os = "macos"))]
    const CONTROL: u16 = 0xA2;
    const LETTER: u16 = 4;

    #[test]
    fn a_press_counts_even_between_two_looks() {
        let mut held = vec![];
        assert_eq!(look(&mut held, 128, |_| (false, false)), Pressed::Nothing);
        assert_eq!(look(&mut held, 128, |k| (k == LETTER, false)), Pressed::Typing);
        assert_eq!(look(&mut held, 128, |k| (false, k == LETTER)), Pressed::Typing, "down and up again since the look before");
    }

    #[test]
    fn the_shortcut_still_held_is_not_typing_until_it_has_come_up() {
        let mut held = vec![LETTER];
        let down = |k| (k == LETTER || k == CONTROL, k == LETTER);
        assert_eq!([look(&mut held, 128, down), look(&mut held, 128, down)], [Pressed::Nothing; 2]);
        // Windows says "since the last look" of a held key that repeats.
        assert_eq!(look(&mut held, 128, |k| (false, k == LETTER)), Pressed::Nothing);
        assert_eq!(look(&mut held, 128, down), Pressed::Typing, "pressed again");
    }

    #[test]
    fn control_on_its_own_is_not_typing() {
        assert_eq!(look(&mut vec![], 0xFF, |k| (k == CONTROL, k == CONTROL)), Pressed::Nothing);
    }

    /// The page down key and the like only turn the page of a text that can't be edited. In a box they
    /// move the cursor, and Space types.
    #[test]
    fn a_key_that_scrolls_is_reading_where_nothing_can_be_typed() {
        let keys = || (0..0xFF).filter(|k| types(*k) && scrolls(*k));
        assert_eq!(keys().count(), 9);
        for page in keys() {
            assert_eq!(look(&mut vec![], 0xFF, |k| (k == page, false)), Pressed::Scrolling);
            assert_eq!(look(&mut vec![], 0xFF, |k| (k == page || k == LETTER, false)), Pressed::Typing);
        }
        let watch = WentOn::watch().unwrap();
        assert_eq!([true, false].map(|reading| WentOn::since(Some(&watch), reading)), [Since::Nothing; 2]);
        watch.0.scrolled.store(true, std::sync::atomic::Ordering::SeqCst);
        assert_eq!([true, false].map(|reading| WentOn::since(Some(&watch), reading)), [Since::Nothing, Since::WentOn]);
        watch.0.pressed.store(true, std::sync::atomic::Ordering::SeqCst);
        assert_eq!([true, false].map(|reading| WentOn::since(Some(&watch), reading)), [Since::WentOn; 2]);
    }

    /// A computer with no thread to spare stopped Iris here. Now nobody can tell, and it's not said that
    /// anybody typed.
    #[test]
    fn a_look_out_that_cannot_begin_is_no_answer() {
        let none = WentOn::begin(|_| Err(std::io::ErrorKind::OutOfMemory.into()));
        assert!(none.is_none());
        assert_eq!(WentOn::since(none.as_ref(), false), Since::Unknown);
    }

    #[test]
    fn only_a_press_counted_after_the_box_was_read_is_theirs() {
        let ms = Duration::from_millis;
        assert!(!counted_since(None, ms(3000), ms(0)));
        // Read 3 s ago: a press 1 s ago is theirs, Iris's own copying just before the read isn't,
        // and nor is it when the Mac counts it late and dates it half a second early.
        assert!(counted_since(Some(ms(1000)), ms(3000), ms(0)));
        assert!(!counted_since(Some(ms(3005)), ms(3000), ms(0)));
        assert!(!counted_since(Some(ms(3500)), ms(3000), ms(0)));
        // The shortcut held for 0.8 s after the read, repeating.
        assert!(!counted_since(Some(ms(2210)), ms(3000), ms(800)));
        assert!(counted_since(Some(ms(1000)), ms(3000), ms(800)));
    }
}
