//! What the model and its helper do, as the record keeps it (`record.rs`): each check from its start
//! to its end, each load and download, and each time the helper stops. `brain.rs` tells it every
//! state, every answer and every end, so nothing there has to remember to.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::brain::{Engine, Event, Mode, RespawnDecision};
use crate::record::{self, AddonWhat, CardWhat, Doing, Job, Line, Model, ModelWhy, Next, Runs, Told, Tone};

thread_local! {
    /// The checks somebody asked for, and when each one's first words came.
    static CHECKS: RefCell<HashMap<i64, (Job, Option<u32>)>> = RefCell::new(HashMap::new());
    /// The load or the download under way.
    static MODEL: RefCell<Option<Job>> = const { RefCell::new(None) };
}

fn count(n: usize) -> u32 {
    n.min(u32::MAX as usize) as u32
}

/// A check somebody asked for. One Iris starts for itself, ahead of a tone, isn't told unless it fails.
pub fn began(id: i64, text: &str, mode: &Mode) {
    let doing = Doing::Check { tone: Tone::of(&mode.id), chars: count(text.chars().count()), lines: count(text.lines().count()) };
    let job = Job::start(doing);
    CHECKS.with(|c| c.borrow_mut().insert(id, (job, None)));
}

/// What check `id` was heard to do.
pub fn heard(id: i64, event: &Event) {
    if matches!(event, Event::Partial(_) | Event::PartialPatch(_)) {
        CHECKS.with(|c| {
            if let Some((job, first)) = c.borrow_mut().get_mut(&id) {
                first.get_or_insert(job.ms());
            }
        });
        return;
    }
    let check = CHECKS.with(|c| c.borrow_mut().remove(&id));
    let ms = check.as_ref().map_or(0, |(job, _)| job.ms());
    let line = match event {
        Event::Partial(_) | Event::PartialPatch(_) => return,
        Event::Finished(a, _) => Line::CheckDone {
            first_ms: check.as_ref().and_then(|(_, first)| *first),
            ms,
            chars: count(a.text.chars().count()),
            lines: count(a.text.lines().count()),
            list_lost: a.lost_lines.as_ref().is_some_and(|l| !l.sentences),
            text_lost: a.lost_lines.as_ref().is_some_and(|l| l.sentences),
        },
        Event::Failed(p) => Line::CheckFailed { why: p.why, number: p.number, ms },
        Event::Stopped(_) => Line::CheckStopped { ms },
    };
    match (check, event) {
        (Some((job, _)), _) => {
            job.end(line);
        }
        // Iris's own, made ahead of a tone.
        (None, Event::Failed(_)) => record::say(line),
        (None, _) => {}
    }
}

/// Check `id` isn't wanted any more.
pub fn cancelled(id: i64) {
    if let Some((job, _)) = CHECKS.with(|c| c.borrow_mut().remove(&id)) {
        let ms = job.ms();
        job.end(Line::CheckStopped { ms });
    }
}

/// The model goes from one state to another.
pub fn model(before: &Engine, now: &Engine, backend: &str) {
    if before == now {
        return;
    }
    let job = MODEL.with(|m| m.borrow_mut().take());
    let doing = job.as_ref().map(|j| j.doing());
    let start = |d: Doing| MODEL.with(|m| *m.borrow_mut() = Some(Job::start(d)));
    let downloaded = |job: Option<Job>| match job {
        Some(job) if matches!(job.doing(), Doing::Download(_)) => {
            let Doing::Download(model) = job.doing() else { return None };
            let seconds = job.ms() / 1000;
            job.end(Line::Downloaded { model, seconds });
            None
        }
        job => job,
    };
    match now {
        Engine::Downloading { model, .. } if doing == Some(Doing::Download(Model::of(model))) => MODEL.with(|m| *m.borrow_mut() = job),
        Engine::Loading(model) if doing == Some(Doing::Load(Model::of(model))) => MODEL.with(|m| *m.borrow_mut() = job),
        Engine::Downloading { model, .. } => {
            stop(job);
            start(Doing::Download(Model::of(model)));
        }
        Engine::Loading(model) => {
            stop(downloaded(job));
            start(Doing::Load(Model::of(model)));
        }
        Engine::Ready(model) => {
            let job = downloaded(job);
            let line = Line::ModelReady { model: Model::of(model), ms: job.as_ref().map_or(0, Job::ms), runs: Runs::on(backend) };
            end(job, line);
        }
        Engine::Failed { model, failure } => {
            let line = Line::ModelFailed { model: Model::of(model), why: failure.why, number: failure.number, part: failure.part.clone() };
            end(job, line);
        }
        Engine::Idle => stop(job),
    }
}

fn end(job: Option<Job>, line: Line) -> Told {
    match job {
        Some(job) => job.end(line),
        None => record::told(line),
    }
}

fn stop(job: Option<Job>) {
    if let Some(job) = job {
        job.end(Line::Dropped);
    }
}

/// What the helper says of a model's extra file. A word from a helper that knows more than this Iris
/// isn't kept.
pub fn addon(what: &str, model: &str, why: Option<&str>, number: Option<i32>) {
    if let Some(what) = AddonWhat::from_code(what) {
        record::say(Line::Addon { model: Model::of(model), what, why: why.map(ModelWhy::from_code), number });
    }
}

/// What the helper says of the graphics card.
pub fn card(what: &str, days: u32, times: u32) {
    record::say(Line::Card(match what {
        "leftAlone" => CardWhat::LeftAlone { days, times },
        "anotherTry" => CardWhat::AnotherTry,
        "didNotFinish" => CardWhat::DidNotFinish,
        _ => return,
    }));
}

/// The helper went by itself. `exit`: the number it ended with, when Windows says
/// (`helper_exit`). `at`: where in the engine, for whoever can tell (nobody yet).
pub fn helper_stopped(decision: RespawnDecision, on_processor: bool, exit: Option<u32>, at: Option<record::Spot>) {
    let next = match decision {
        // Only Windows has a graphics card to leave alone.
        RespawnDecision::RetryAfter(_) if on_processor && cfg!(windows) => Next::WithoutTheCard,
        RespawnDecision::RetryAfter(_) => Next::Again,
        RespawnDecision::Tripped => Next::NotAgain,
        // Iris is closing.
        RespawnDecision::Stopping => return,
    };
    record::say(Line::HelperStopped { exit, at, next });
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::brain::{ModelFailure, Problem};
    use crate::model::Answer;
    use crate::record::{CheckWhy, take_for_test};

    fn lines() -> Vec<Line> {
        take_for_test().into_iter().map(|e| e.line).collect()
    }

    fn friendly() -> Mode {
        Mode { id: "friendly".into(), label: "Friendly".into(), instruction: "be nice to Priya".into() }
    }

    #[test]
    fn a_check_is_told_from_start_to_end_and_never_what_it_said() {
        began(1, "hi Priya\nsee u", &friendly());
        heard(1, &Event::Partial("Hi".into()));
        let mut answer = Answer::with(false, "Hi Priya".into(), vec![], None, false, vec![]);
        answer.lost_lines = Some(crate::model::LostLines { lines: vec!["- Priya's cake".into()], of: 1, sentences: false });
        heard(1, &Event::Finished(answer, 1));
        // A check that has ended can be let go of.
        cancelled(1);
        let all = take_for_test();
        assert!(matches!(all[0].line, Line::Started(Doing::Check { tone: Tone::Friendly, chars: 14, lines: 2 })));
        assert!(matches!(all[1].line, Line::CheckDone { first_ms: Some(_), chars: 8, lines: 1, list_lost: true, .. }));
        assert_eq!((all.len(), all[0].job), (2, all[1].job));
        assert!(!format!("{all:?}").contains("Priya"));
    }

    #[test]
    fn a_check_let_go_of_was_stopped_and_one_that_failed_says_why() {
        began(2, "a", &friendly());
        cancelled(2);
        assert!(matches!(lines()[..], [Line::Started(_), Line::CheckStopped { .. }]));
        let p = Problem { why: CheckWhy::TimedOut, number: Some(7), note: "x".into(), lead: "x".into(), detail: "x".into(), can_retry: true, circled: false, check_failed: true };
        began(3, "a", &friendly());
        heard(3, &Event::Failed(p.clone()));
        // Made ahead of a tone, with no start.
        heard(4, &Event::Failed(p));
        assert!(matches!(lines()[..], [Line::Started(_), Line::CheckFailed { why: CheckWhy::TimedOut, number: Some(7), .. }, Line::CheckFailed { .. }]));
    }

    #[test]
    fn a_download_and_a_load_are_told_once_each() {
        let down = |fraction| Engine::Downloading { model: "fast".into(), fraction };
        let states = [Engine::Idle, down(0.1), down(0.9), Engine::Loading("fast".into()), Engine::Loading("fast".into()), Engine::Ready("fast".into()), Engine::Idle];
        for two in states.windows(2) {
            model(&two[0], &two[1], "cpu");
        }
        let fast = Model::of("fast");
        assert!(matches!(lines()[..], [
            Line::Started(Doing::Download(a)), Line::Downloaded { model: b, .. }, Line::Started(Doing::Load(c)), Line::ModelReady { model: d, runs: Runs::Processor, .. },
        ] if [a, b, c, d] == [fast; 4]));
        let failed = Engine::Failed { model: "fast".into(), failure: ModelFailure { why: ModelWhy::NoRoom, ..Default::default() } };
        model(&down(0.2), &Engine::Idle, "");
        assert_eq!(lines(), []);
        model(&Engine::Idle, &down(0.2), "");
        model(&down(0.2), &failed, "");
        model(&failed, &failed, "");
        assert!(matches!(lines()[..], [Line::Started(_), Line::ModelFailed { why: ModelWhy::NoRoom, .. }]));
        model(&failed, &down(0.0), "");
        model(&down(0.0), &Engine::Idle, "");
        assert!(matches!(lines()[..], [Line::Started(_), Line::Dropped]));
    }

    #[test]
    fn the_helper_stopping_says_what_comes_next() {
        let again = RespawnDecision::RetryAfter(std::time::Duration::from_secs(1));
        helper_stopped(again, false, None, None);
        helper_stopped(RespawnDecision::Tripped, true, Some(5), None);
        helper_stopped(RespawnDecision::Stopping, true, None, None);
        assert_eq!(lines(), [Line::HelperStopped { exit: None, at: None, next: Next::Again }, Line::HelperStopped { exit: Some(5), at: None, next: Next::NotAgain }]);
    }

    #[test]
    fn what_became_of_the_extra_file_is_told_and_nothing_else_the_helper_says() {
        addon("notHere", "fast", Some("offline"), Some(6));
        addon("inUse", "tiny", None, None);
        addon("/Users/priya/fast.gguf", "fast", None, None);
        let line = |id, what, why, number| Line::Addon { model: Model::of(id), what, why, number };
        assert_eq!(lines(), [line("fast", AddonWhat::NotHere, Some(ModelWhy::Offline), Some(6)), line("tiny", AddonWhat::InUse, None, None)]);
        let swift = include_str!("../../Sources/IrisCore/HelperNews.swift");
        let list = swift.split("enum Addon").nth(1).unwrap().split("\n    }").next().unwrap();
        let codes: Vec<&str> = list.lines().filter_map(|l| l.trim().strip_prefix("case ")).flat_map(|l| l.split(", ")).collect();
        assert_eq!(codes.len(), 8, "{codes:?}");
        assert!(codes.iter().all(|c| AddonWhat::from_code(c).is_some()), "{codes:?}");
    }

    #[test]
    fn a_graphics_card_left_alone_is_told() {
        card("leftAlone", 7, 2);
        card("anotherTry", 0, 0);
        card("didNotFinish", 0, 0);
        card("NVIDIA", 0, 0);
        assert_eq!(lines(), [CardWhat::LeftAlone { days: 7, times: 2 }, CardWhat::AnotherTry, CardWhat::DidNotFinish].map(Line::Card));
        let swift = include_str!("../../Sources/IrisCore/HelperNews.swift");
        assert_eq!(swift.matches("\"event\": \"card\"").count(), 3);
        assert!(["leftAlone", "anotherTry", "didNotFinish"].iter().all(|w| swift.contains(&format!("\"what\": \"{w}\""))));
    }

    /// The helper's words for why, and the ones known here, are the same list.
    #[test]
    fn every_reason_the_helper_can_give_is_known_here() {
        let swift = include_str!("../../Sources/IrisCore/FailureReason.swift");
        let list = swift.split("enum Code").nth(1).unwrap().split("\n    }").next().unwrap();
        let codes: Vec<&str> = list.lines().filter_map(|l| l.trim().strip_prefix("case ")).flat_map(|l| l.split(", ")).collect();
        assert!(codes.len() > 18 && codes.contains(&"loadFailed"), "{codes:?}");
        for code in codes.into_iter().filter(|c| *c != "unknown") {
            assert_ne!(CheckWhy::from_code(code), CheckWhy::Unknown, "{code}");
        }
    }
}
