//! Whether the model's helper crashed, by the exit code Windows gives (Windows only; on a Mac
//! nothing asks).
//!
//! A helper that crashes while it loads on the graphics card notes that in its load mark
//! (`iris_crash_mark.cpp`). Two kinds of crash never reach that code: a program that ends itself at
//! once (`__fastfail`) and a corrupted heap. Iris is still there and holds the helper, so it reads
//! the exit code and tells the next helper, which then takes the mark for a crash
//! (`LlamaLoadMark.told`). A crash with no mark left behind changes nothing.

use std::process::Command;

/// Read by the next helper (`LlamaLoadMark.crashedHelperVariable`): the process id of the one that
/// crashed.
pub const VARIABLE: &str = "IRIS_LLAMA_CRASHED";

/// A helper that ended: its process id and its exit code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ended {
    pub pid: u32,
    pub code: u32,
}

/// The codes that only a crash gives (Microsoft's NTSTATUS list, [MS-ERREF] 2.3.1). Named one by
/// one: any other code means nobody knows, as when Iris wasn't there to see it. Among those:
/// ended by Task Manager or `taskkill` (1), closed with Windows (0x40010004, 0xC000013A,
/// 0xC0000142), a page of the model file that couldn't be read (0xC0000006), and memory running
/// out (0xC0000017, 0xC000012D, 0xC000009A).
const CRASHES: [u32; 12] = [
    0x8000_0003, // STATUS_BREAKPOINT
    0xC000_0005, // STATUS_ACCESS_VIOLATION
    0xC000_001D, // STATUS_ILLEGAL_INSTRUCTION (also how Swift stops on a broken rule)
    0xC000_0025, // STATUS_NONCONTINUABLE_EXCEPTION
    0xC000_0094, // STATUS_INTEGER_DIVIDE_BY_ZERO
    0xC000_0095, // STATUS_INTEGER_OVERFLOW
    0xC000_0096, // STATUS_PRIVILEGED_INSTRUCTION
    0xC000_00FD, // STATUS_STACK_OVERFLOW
    0xC000_0374, // STATUS_HEAP_CORRUPTION
    0xC000_0409, // STATUS_STACK_BUFFER_OVERRUN: every `__fastfail`, and `abort()`
    0xC000_0420, // STATUS_ASSERTION_FAILURE
    0xC000_0602, // STATUS_FAIL_FAST_EXCEPTION
];

/// The process id of the helper that crashed; none when it didn't, or nobody knows. `drive_gone`:
/// the drive its model is on was pulled out, which isn't the graphics card's doing.
pub fn crashed(ended: Option<Ended>, drive_gone: bool) -> Option<u32> {
    ended.filter(|e| !drive_gone && CRASHES.contains(&e.code)).map(|e| e.pid)
}

/// The crash the next helper has yet to hear about. Only the next one that starts hears it.
#[derive(Debug, Default)]
pub struct Untold(Option<u32>);

impl Untold {
    pub const fn new() -> Self {
        Self(None)
    }

    /// A helper has gone, or one couldn't be started (`ended` is none then, and what the one before
    /// it left to tell stays).
    pub fn hear(&mut self, ended: Option<Ended>, drive_gone: bool) {
        if let Some(pid) = crashed(ended, drive_gone) {
            self.0 = Some(pid);
        }
    }

    /// Puts it in what the helper about to start is told.
    pub fn tell(&self, helper: &mut Command) {
        if let Some(pid) = self.0 {
            helper.env(VARIABLE, pid.to_string());
        }
    }

    /// That helper has started.
    pub fn told(&mut self) {
        self.0 = None;
    }
}

#[cfg(test)]
mod tests {
    use super::{Ended, Untold, VARIABLE, crashed};
    use std::process::Command;

    fn ended(code: u32) -> Option<Ended> {
        Some(Ended { pid: 4120, code })
    }

    fn heard(untold: &Untold) -> Option<String> {
        let mut helper = Command::new("iris-brain");
        untold.tell(&mut helper);
        helper.get_envs().find(|(name, _)| *name == VARIABLE).and_then(|(_, v)| v?.to_str().map(String::from))
    }

    #[test]
    fn a_crash_is_known_by_its_code() {
        for (code, name) in [
            (0xC000_0409, "__fastfail, abort()"),
            (0xC000_0374, "a corrupted heap"),
            (0xC000_0005, "memory that isn't there"),
            (0xC000_001D, "an instruction this processor hasn't got"),
            (0xC000_00FD, "out of stack"),
            (0xC000_0094, "divided by zero"),
            (0xC000_0095, "a number too large"),
            (0xC000_0096, "an instruction only Windows may use"),
            (0xC000_0025, "a fault that can't be gone on from"),
            (0xC000_0420, "a failed assertion"),
            (0xC000_0602, "RaiseFailFastException"),
            (0x8000_0003, "a breakpoint"),
        ] {
            assert_eq!(crashed(ended(code), false), Some(4120), "{code:#x} {name}");
        }
    }

    #[test]
    fn being_ended_from_outside_is_not_a_crash() {
        for (code, name) in [
            (0, "it finished"),
            (1, "taskkill, Task Manager, Iris ending it"),
            (3, "exit(3)"),
            (0x4001_0004, "Windows shutting down"),
            (0xC000_013A, "its console closed"),
            (0xC000_0142, "started while Windows shuts down"),
            (0xC000_026B, "the same, as the person signs out"),
            (0xC000_0006, "a page of the model file that couldn't be read"),
            (0xC000_0017, "no memory"),
            (0xC000_012D, "no memory left to promise"),
            (0xC000_009A, "Windows ran out of something"),
            (0xC000_0135, "a DLL is missing"),
            (0xC06D_007E, "a DLL found missing later"),
            (0xDEAD_BEEF, "a code nobody named"),
        ] {
            assert_eq!(crashed(ended(code), false), None, "{code:#x} {name}");
        }
        assert_eq!(crashed(None, false), None, "nobody read a code");
    }

    /// The helper is another program in another language: the two names have to agree.
    #[test]
    fn the_helper_reads_the_same_variable() {
        let swift = include_str!("../../Sources/IrisCore/LlamaCardMemory.swift");
        assert!(swift.contains(&format!("static let crashedHelperVariable = \"{VARIABLE}\"")));
    }

    #[test]
    fn a_drive_pulled_out_is_not_the_cards_doing() {
        assert_eq!(crashed(ended(0xC000_0005), true), None);
    }

    #[test]
    fn only_the_next_helper_hears_it() {
        let mut untold = Untold::default();
        assert_eq!(heard(&untold), None);
        untold.hear(ended(0xC000_0409), false);
        assert_eq!(heard(&untold).as_deref(), Some("4120"));
        // It couldn't be started: the one after it hears.
        untold.hear(None, false);
        assert_eq!(heard(&untold).as_deref(), Some("4120"));
        untold.told();
        assert_eq!(heard(&untold), None);
        // That one is ended from outside: nothing to tell.
        untold.hear(ended(1), false);
        assert_eq!(heard(&untold), None);
    }
}
