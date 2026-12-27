//! Keeps the computer from falling asleep by itself while a model downloads: somebody who presses
//! Download and walks away comes back to a finished one, not to one that stopped a few minutes in.
//!
//! Only sleep from nobody touching the computer is held off (macOS: `PreventUserIdleSystemSleep`,
//! Windows: `PowerRequestSystemRequired`). The screen still goes off, and closing the lid,
//! choosing Sleep and a battery about to run out still win. Refused, the download carries on.
//!
//! `Rule` says while to hold, without a window or a clock of its own; `Keeper` asks the system and
//! lets go. Gemma's small extra file, which comes in after `Engine::Ready`, isn't covered: the
//! helper never says when it's done.

use std::time::{Duration, Instant};

use gpui::{App, AppContext as _, Context, Entity, Task};

use crate::brain::{Brain, Engine};

/// What people can read in `pmset -g assertions`, Activity Monitor or `powercfg /requests`.
const REASON: &str = "Downloading Iris's writing model";

/// Let go once the download hasn't got anywhere for this long. Longer than the slowest patch a
/// download still gets through: the connection's own tries (six of up to 45 s, about 5 minutes
/// with the waits between) and then the next news, which Windows gives only every half percent
/// (28 MB of the biggest model, nearly 4 minutes at 1 Mbit/s).
const QUIET: Duration = Duration::from_secs(10 * 60);

/// The least that counts as getting somewhere: a hundredth of a percent, 480 KB of the biggest
/// model on a Mac. A dead line that drips a byte now and then isn't a download.
const STEP: f64 = 0.0001;

/// While to keep the computer awake, from the model's state and a clock.
#[derive(Default)]
struct Rule {
    coming: Option<Coming>,
}

/// The download under way: how far it had got when it last got anywhere, and when that was.
struct Coming {
    model: String,
    reached: f64,
    at: Instant,
}

impl Rule {
    fn hear(&mut self, engine: &Engine, now: Instant) {
        let Engine::Downloading { model, fraction } = engine else {
            self.coming = None;
            return;
        };
        let reached = if fraction.is_finite() { *fraction } else { 0.0 };
        // Further back than before is another download, started since.
        let stuck = self
            .coming
            .as_ref()
            .is_some_and(|c| c.model == *model && (c.reached..c.reached + STEP).contains(&reached));
        if !stuck {
            self.coming = Some(Coming { model: model.clone(), reached, at: now });
        }
    }

    /// How much longer to hold if nothing more comes; none: let go.
    fn left(&self, now: Instant) -> Option<Duration> {
        let quiet = now.saturating_duration_since(self.coming.as_ref()?.at);
        QUIET.checked_sub(quiet).filter(|left| !left.is_zero())
    }
}

/// Holds the system to `Rule`.
#[derive(Default)]
struct Keeper {
    rule: Rule,
    /// Owns what the system gave (or the asking for it), so dropping it always lets go, also of
    /// something that hadn't arrived yet. Kept when refused, so it isn't asked at every percent.
    hold: Option<Task<()>>,
}

/// Follows `brain`'s downloads for as long as Iris runs. (Quitting or crashing lets go too: both
/// systems drop what a program held when it ends.)
pub fn watch(brain: &Entity<Brain>, cx: &mut App) {
    let keeper = cx.new(|_| Keeper::default());
    cx.observe(brain, move |brain, cx| {
        let engine = brain.read(cx).engine.clone();
        keeper.update(cx, |k, cx| k.hear(&engine, cx));
    })
    .detach();
}

impl Keeper {
    fn hear(&mut self, engine: &Engine, cx: &mut Context<Self>) {
        self.rule.hear(engine, cx.background_executor().now());
        if self.left(cx).is_some() && self.hold.is_none() {
            self.hold = Some(Self::hold(cx));
        }
    }

    /// How much longer to hold, letting go if that's over.
    fn left(&mut self, cx: &mut Context<Self>) -> Option<Duration> {
        let left = self.rule.left(cx.background_executor().now());
        if left.is_none() {
            self.hold = None;
        }
        left
    }

    fn hold(cx: &mut Context<Self>) -> Task<()> {
        let asked = cx.prevent_idle_sleep(REASON);
        cx.spawn(async move |keeper, cx| {
            let _awake = match asked.await {
                Ok(guard) => guard,
                Err(e) => return eprintln!("stay awake: refused: {e:#}"),
            };
            // A silent download brings no news to let go on, so it's looked at when its time is up.
            while let Ok(Some(left)) = keeper.update(cx, |k, cx| k.left(cx)) {
                cx.background_executor().timer(left).await;
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;
    use crate::brain::ModelFailure;

    const SECOND: Duration = Duration::from_secs(1);

    fn down(model: &str, fraction: f64) -> Engine {
        Engine::Downloading { model: model.into(), fraction }
    }

    fn failed() -> Engine {
        let failure = ModelFailure {
            kind: "offline".into(),
            sentence: String::new(),
            can_retry: true,
            needed: String::new(),
            free: String::new(),
            drive: String::new(),
        };
        Engine::Failed { model: "best".into(), failure }
    }

    fn every_end() -> [Engine; 4] {
        [Engine::Idle, Engine::Loading("best".into()), Engine::Ready("best".into()), failed()]
    }

    #[test]
    fn holds_only_while_downloading() {
        let t = Instant::now();
        let mut rule = Rule::default();
        assert_eq!(rule.left(t), None);
        for end in every_end() {
            rule.hear(&down("best", 0.4), t);
            assert_eq!(rule.left(t), Some(QUIET));
            rule.hear(&end, t);
            assert_eq!(rule.left(t), None, "{end:?}");
        }
    }

    #[test]
    fn quiet_lets_go_and_bytes_take_it_again() {
        let t = Instant::now();
        let mut rule = Rule::default();
        rule.hear(&down("best", 0.4), t);
        // The Mac's helper repeats itself on a dead line: that isn't getting anywhere.
        for s in 1..=QUIET.as_secs() {
            rule.hear(&down("best", 0.4), t + SECOND * s as u32);
        }
        assert_eq!(rule.left(t + QUIET - SECOND), Some(SECOND));
        assert_eq!(rule.left(t + QUIET), None);
        rule.hear(&down("best", 0.41), t + QUIET * 3);
        assert_eq!(rule.left(t + QUIET * 3), Some(QUIET));
    }

    #[test]
    fn a_dripping_line_is_a_dead_one() {
        let t = Instant::now();
        let mut rule = Rule::default();
        // A few bytes of 4.8 GB every second, for an hour.
        for s in 0..3600 {
            rule.hear(&down("best", 0.4 + s as f64 * 1e-9), t + SECOND * s);
        }
        assert_eq!(rule.left(t + QUIET), None);
    }

    #[test]
    fn a_slow_line_is_held_to_the_end() {
        // 1 Mbit/s: Windows' biggest model says something every 220 s, the Mac's all the time.
        for (every, step) in [(220, 0.005), (1, 125_000.0 / 4.77e9)] {
            let t = Instant::now();
            let mut rule = Rule::default();
            let mut s = 0;
            while f64::from(s / every) * step < 1.0 {
                let now = t + SECOND * s;
                rule.hear(&down("best", f64::from(s / every) * step), now);
                assert!(rule.left(now + SECOND * (every - 1)).is_some(), "{s} s in");
                s += every;
            }
        }
    }

    #[test]
    fn another_download_starts_its_own_time() {
        let t = Instant::now();
        let later = t + QUIET - SECOND;
        for next in [down("fast", 0.4), down("best", 0.0)] {
            let mut rule = Rule::default();
            rule.hear(&down("best", 0.4), t);
            rule.hear(&next, later);
            assert_eq!(rule.left(later), Some(QUIET), "{next:?}");
        }
    }

    #[test]
    fn a_fraction_that_makes_no_sense_never_holds_for_ever() {
        for odd in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0, 7.0] {
            let t = Instant::now();
            let mut rule = Rule::default();
            for s in 0..=QUIET.as_secs() {
                rule.hear(&down("best", odd), t + SECOND * s as u32);
            }
            assert_eq!(rule.left(t + QUIET), None, "{odd}");
        }
    }

    // What the system is really asked for, on GPUI's stand-in system and clock.

    fn start(cx: &mut TestAppContext) -> Entity<Brain> {
        cx.update(|cx| {
            let brain = cx.new(|_| crate::brain::stand_in::brain(Engine::Idle));
            watch(&brain, cx);
            brain
        })
    }

    /// The helper's news, and how many holds there are once it has sunk in.
    fn say(brain: &Entity<Brain>, engine: Engine, cx: &mut TestAppContext) -> usize {
        brain.update(cx, |b, cx| b.set_engine(engine, cx));
        cx.run_until_parked();
        cx.active_idle_sleep_preventions()
    }

    fn wait(time: Duration, cx: &mut TestAppContext) -> usize {
        cx.executor().advance_clock(time);
        cx.run_until_parked();
        cx.active_idle_sleep_preventions()
    }

    #[gpui::test]
    fn one_hold_and_every_end_lets_go(cx: &mut TestAppContext) {
        let brain = start(cx);
        assert_eq!(cx.active_idle_sleep_preventions(), 0);
        for end in every_end() {
            for step in 0..5 {
                assert_eq!(say(&brain, down("best", f64::from(step) * 0.1), cx), 1);
            }
            assert_eq!(say(&brain, down("fast", 0.0), cx), 1, "switching models never holds twice");
            assert_eq!(say(&brain, end, cx), 0);
        }
    }

    #[gpui::test]
    fn silence_lets_go_without_any_news(cx: &mut TestAppContext) {
        let brain = start(cx);
        assert_eq!(say(&brain, down("best", 0.1), cx), 1);
        assert_eq!(wait(QUIET - SECOND, cx), 1);
        assert_eq!(say(&brain, down("best", 0.2), cx), 1);
        assert_eq!(wait(QUIET - SECOND, cx), 1, "counted from the last bytes");
        assert_eq!(wait(SECOND, cx), 0);
        assert_eq!(say(&brain, down("best", 0.2), cx), 0, "the same again isn't bytes");
        assert_eq!(say(&brain, down("best", 0.3), cx), 1, "bytes came");
        assert_eq!(wait(QUIET, cx), 0);
    }

    #[gpui::test]
    fn a_hold_that_arrives_late_isnt_kept(cx: &mut TestAppContext) {
        cx.set_idle_sleep_prevention_delay(SECOND * 5);
        let brain = start(cx);
        // Over before the system answers, then two in a row while it still hasn't.
        assert_eq!(say(&brain, down("best", 0.9), cx), 0);
        assert_eq!(say(&brain, Engine::Idle, cx), 0);
        assert_eq!(wait(SECOND * 60, cx), 0);
        say(&brain, down("best", 0.0), cx);
        say(&brain, Engine::Idle, cx);
        say(&brain, down("best", 0.0), cx);
        assert_eq!(wait(SECOND * 60, cx), 1);
        assert_eq!(say(&brain, failed(), cx), 0);
    }

    #[gpui::test]
    fn refused_the_download_carries_on(cx: &mut TestAppContext) {
        cx.set_idle_sleep_prevention_fails(true);
        let brain = start(cx);
        assert_eq!(say(&brain, down("best", 0.1), cx), 0);
        cx.set_idle_sleep_prevention_fails(false);
        assert_eq!(say(&brain, down("best", 0.2), cx), 0, "not asked again at every percent");
        assert_eq!(say(&brain, Engine::Idle, cx), 0);
        assert_eq!(say(&brain, down("best", 0.2), cx), 1, "the next download asks afresh");
    }
}
