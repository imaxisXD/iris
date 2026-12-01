//! Interface Craft Storyboard Choreography for Iris First-Time Setup.
//!
//! Readable like a film script, tunable from one place, spring-first, and 100% pure/reversible
//! (DialKit Timeline model: every animated value and discrete state marker derives directly from
//! elapsed time `t` so scrubbing forward/backward, interrupting mid-flight, replaying, and
//! collapsing to exact rest endpoints under Reduce Motion / snapshots all work deterministically).
//!
//! /* ─────────────────────────────────────────────────────────────────────────────
//!  * ANIMATION STORYBOARDS (Read top-to-bottom. Each `at` value is ms after trigger.)
//!  *
//!  * ── ACT 0: WELCOME ("THE RISOGRAPH PRESS AWAKENING") ──────────────────────────
//!  *    0ms   Sky plate present + giant `FIX ✻ WRITE ✻ TONE` Londrina marquee drifts
//!  *   70ms   Hero open bloom sprouts from behind the paper horizon (rig `arrived`)
//!  *  110ms   `FIX YOUR GRAMMAR.` prints with 2-drum riso registration snap
//!  *          (Riso pink prints first offset (+6.5pt, +3.0pt) → snaps to 0pt onto espresso)
//!  *  185ms   Stair-stepped `✻ KEEP YOUR VOICE.` snaps into registration
//!  *  260ms   Subtitle + running head settle together (fade + 6pt rise)
//!  *  290ms   Hero flower unfolds full bloom (`bloomed` marker) & tracks pointer gaze
//!  *  330ms   Interactive Tone Demo sheet rises (+16pt → 0) & sweeps proof marks
//!  *          (espresso strike → staggered pink swipes: 0ms, 95ms, 175ms — shrinking wave)
//!  *  415ms   `Start setup` brushed CTA + step note settle last
//!  *
//!  * ── ACT 1: ALLOW ("THE GUIDED HAND & THE BLOOM MOMENT") ───────────────────────
//!  *    0ms   Living Plate compresses smoothly (336 → 204pt) via damped spring
//!  *   70ms   `LET IRIS / ✻ IN` snaps into riso registration
//!  *  140ms   Copy + `"Nothing leaves this Mac."` InkLabel + primary CTA enter
//!  *  205ms   Accessibility Spotlight frame rises (+16pt → 0); watching bud perches above
//!  *  [LOOP]  4.8s calm spotlight demonstration (non-blocking):
//!  *             0.. 850ms  hand-drawn pen cursor glides onto Iris toggle switch
//!  *           850..1040ms  press squash + printed pink ink tap ripple expands
//!  *          1040..1360ms  Iris switch springs ON (0.0 → 1.0) + blush row brightens
//!  *          1360..3250ms  hold settled ON so user sees the exact target
//!  *          3250..3850ms  switch eases off + cursor returns smoothly
//!  *  [GRANT] Cause → effect when macOS grants trust:
//!  *             0ms  Spotlight switch locks ON; 60ms bud plays real `bloomed` rig;
//!  *           340ms  first orange butterfly arrives; 1600ms advances to Act 2a
//!  *
//!  * ── ACT 2a: MODEL ("THE SPECIMEN RACK") ───────────────────────────────────────
//!  *    0ms   Living Plate settles cleanly (204 → 180pt); bloom + butterfly perch
//!  *   60ms   `GET ✻ THE MODEL` snaps into riso registration + CTA arrives right
//!  *  110ms   3 pen-divided brewer columns enter on shrinking organic wave:
//!  *          Col 0 @ 110ms, Col 1 @ 175ms (+65ms), Col 2 @ 225ms (+50ms)
//!  *  220ms   Pink `BrushRing` springs onto chosen chip (scale 0.86 → 1.0)
//!  *  275ms   Honest `"same sentence"` feel strip enters & sweeps pink fixes live
//!  *  [HOVER/CLICK] Hovering or clicking any column lifts it (-3pt) and re-swipes
//!  *                the `"same sentence"` strip live to show what THAT model catches!
//!  *
//!  * ── ACT 2b: DOWNLOADING / LOADING ("THE RAIN STUDIO") ─────────────────────────
//!  *    0ms   Living Plate swells dramatically (180 → 300pt) for the hero 240pt
//!  *          raining/warming garden + scrolling `SETTING UP ✻` / `WAKING UP ✻`
//!  *   80ms   `GETTING / ✻ THE MODEL` snaps into riso registration in upper sky
//!  *  140ms   Progress track + `MAKE IT ✻ YOURS` header settle on paper
//!  *  185ms   3 Studio columns cascade on shrinking wave (185ms, 245ms, 290ms)
//!  *  [STAMP] Clicking an app stamps dry-brush ink `BrushCross` (scale 1.28 → 1.0)
//!  *  [PLACE] Toggling `above / below` springs the mini preview panel across the box
//!  *
//!  * ── ACT 3: TRY IT ("THE QUIET DESK & THE WATCHING BUD") ───────────────────────
//!  *    0ms   Living Plate retracts quietly (300 → 144pt); sky shows sun + clouds only
//!  *   65ms   `TRY ✻ IT ONCE` snaps into riso registration + shortcut keycaps arrive
//!  *  125ms   Warm `I3` Practice box rises (+14pt → 0); hand-lettered `fix me` breathes
//!  *  180ms   THE ONE LIVING BUD sprouts beside the box's bottom-left corner & gazes in
//!  *  245ms   Tab/Return & Quick Fix keycap hints settle cleanly below
//!  *
//!  * ── ACT 4: DONE ("CURTAIN UP, THREE TAPED SCRAPS, BUTTERFLY FLIGHT") ──────────
//!  *    0ms   Living Plate curtain rises (144 → 300pt) revealing full Ready garden
//!  *   70ms   Monumental 52pt `ALL ✻ SET` snaps into riso registration
//!  *  115ms   Scrap 1 (`you wrote`) rises onto plate edge (+30pt → 0)
//!  *  195ms   Scrap 2 (`find me up here`) rises (+30pt → 0, +80ms wave)
//!  *  260ms   Scrap 3 (`all set`) rises (+30pt → 0, +65ms wave)
//!  *  360ms   Orange butterfly lifts off from garden on quadratic Bézier flight path,
//!  *          leaving a live hand-drawn dotted pen trail behind it (360ms → 1160ms)
//!  * 1120ms   Pink `BrushRing` draws itself around the menu bar mark as it lands!
//!  * ───────────────────────────────────────────────────────────────────────────── */

use crate::rig::curve;

// MARK: - Spring & Motion Configs (Tunable by default — zero magic numbers in views!)

/// Spring specification matching Josh Puckett's Storyboard / Motion `visualDuration` + `bounce`.
#[derive(Clone, Copy, Debug)]
pub struct SpringCfg {
    pub visual_duration: f64,
    pub bounce: f64,
}

/// Shared two-drum Risograph headline registration snap (magenta echo settles onto espresso ink).
pub struct RisoSnapCfg {
    pub offset_x: f32,      // initial horizontal misregistration in pt
    pub offset_y: f32,      // initial vertical misregistration in pt
    pub peak_alpha: f32,    // whisper pink opacity at t = 0
    pub lift_y: f32,        // slight upward settle in pt
    pub spring: SpringCfg,
}

pub const RISO_SNAP: RisoSnapCfg = RisoSnapCfg {
    offset_x: 6.5,
    offset_y: 3.0,
    peak_alpha: 0.88,
    lift_y: 8.0,
    spring: SpringCfg { visual_duration: 0.36, bounce: 0.22 },
};

/// Living Plate curtain height transition between acts.
pub const PLATE_SPRING: SpringCfg = SpringCfg { visual_duration: 0.42, bounce: 0.16 };

/// Shrinking non-uniform stagger helpers (Emil Kowalski: uniform stagger feels mechanical).
pub const WAVE_THREE_COLS_MS: [f64; 3] = [0.0, 65.0, 115.0];
pub const WAVE_THREE_SCRAPS_MS: [f64; 3] = [0.0, 80.0, 145.0];
pub const WAVE_SWIPES_MS: [f64; 4] = [0.0, 95.0, 175.0, 240.0];

// MARK: - Per-Act TIMING Objects (ms after act trigger)

pub mod timing {
    pub mod welcome {
        pub const FLOWER_SPROUT: f64 = 70.0;    // hero bloom begins rising from horizon
        pub const HEADLINE_LINE_1: f64 = 110.0; // FIX YOUR GRAMMAR. riso snap
        pub const HEADLINE_LINE_2: f64 = 185.0; // ✻ KEEP YOUR VOICE. riso snap
        pub const SUBTITLE: f64 = 260.0;        // subtitle + running head settle together
        pub const FLOWER_BLOOM: f64 = 290.0;    // hero bloom unfolds petals (`bloomed`)
        pub const DEMO_SHEET: f64 = 330.0;      // interactive tone demo sheet rises
        pub const CTA: f64 = 415.0;             // Start setup CTA arrives last
    }

    pub mod allow {
        pub const HEADLINE: f64 = 70.0;         // LET IRIS / ✻ IN riso snap
        pub const COPY_AND_CTA: f64 = 140.0;    // body + InkLabel + button enter together
        pub const SPOTLIGHT: f64 = 205.0;       // Accessibility spotlight pane rises
        pub const LOOP_PERIOD: f64 = 4800.0;    // calm repeating spotlight demo cycle
        pub const CURSOR_ARRIVE: f64 = 850.0;   // pen cursor lands on Iris toggle
        pub const CLICK_END: f64 = 1040.0;      // press squash + pink tap ripple peak
        pub const SWITCH_HOLD_END: f64 = 3250.0;// hold settled ON state clearly
        pub const CURSOR_RETURN: f64 = 3850.0;  // cursor returns cleanly to rest corner
        pub const GRANT_BLOOM: f64 = 60.0;      // bud starts blooming after macOS grant
        pub const GRANT_BUTTERFLY: f64 = 340.0; // first butterfly enters after grant
    }

    pub mod model {
        pub const HEADLINE: f64 = 60.0;         // GET ✻ THE MODEL riso snap
        pub const COLUMNS_BASE: f64 = 110.0;    // 3 brewer columns start shrinking wave
        pub const RING_POP: f64 = 220.0;        // pink BrushRing springs around chosen chip
        pub const FEEL_STRIP: f64 = 275.0;      // "same sentence" strip enters below
    }

    pub mod download {
        pub const HEADLINE: f64 = 80.0;         // GETTING / ✻ THE MODEL riso snap
        pub const PROGRESS_ROW: f64 = 140.0;    // progress strip + MAKE IT ✻ YOURS header
        pub const STUDIO_BASE: f64 = 185.0;     // 3 studio columns start shrinking wave
    }

    pub mod try_act {
        pub const HEADLINE: f64 = 65.0;         // TRY ✻ IT ONCE + shortcut keys
        pub const PRACTICE_BOX: f64 = 125.0;    // warm I3 practice box rises
        pub const WATCHING_BUD: f64 = 180.0;    // watching bud sprouts beside box corner
        pub const HINTS: f64 = 245.0;           // Tab / Return & Quick Fix lines settle
    }

    pub mod finale {
        pub const HEADLINE: f64 = 70.0;         // monumental 52pt ALL ✻ SET riso snap
        pub const SCRAPS_BASE: f64 = 115.0;     // 3 taped scraps start shrinking wave
        pub const FLIGHT_START: f64 = 360.0;    // orange butterfly lifts off from garden
        pub const FLIGHT_END: f64 = 1160.0;     // butterfly lands on menu bar flower mark
        pub const RING_DRAW: f64 = 1120.0;      // pink BrushRing draws as butterfly lands
        pub const RING_DUR: f64 = 420.0;        // duration of pink BrushRing reveal
    }
}

// MARK: - Element Configs (scales, offsets, springs)

pub const CARD_SPRING: SpringCfg = SpringCfg { visual_duration: 0.36, bounce: 0.20 };
pub const SCRAP_SPRING: SpringCfg = SpringCfg { visual_duration: 0.40, bounce: 0.24 };
pub const RING_SPRING: SpringCfg = SpringCfg { visual_duration: 0.30, bounce: 0.30 };
pub const SWITCH_SPRING: SpringCfg = SpringCfg { visual_duration: 0.28, bounce: 0.26 };
pub const STAMP_SPRING: SpringCfg = SpringCfg { visual_duration: 0.24, bounce: 0.34 };
pub const PLACEMENT_SPRING: SpringCfg = SpringCfg { visual_duration: 0.32, bounce: 0.22 };

pub const CARD_OFFSET_Y: f32 = 16.0;
pub const SCRAP_OFFSET_Y: f32 = 30.0;
pub const MODEL_HOVER_LIFT_Y: f32 = 3.0;

// MARK: - Sampled Output Types (Pure, Reversible, Scrubbable)

/// Motion sample for a single rising/settling block.
#[derive(Clone, Copy, Debug)]
pub struct EnterSample {
    pub dy: f32,
    pub opacity: f32,
}

impl EnterSample {
    pub const REST: Self = Self { dy: 0.0, opacity: 1.0 };
}

/// Motion sample for a headline printed with a 2-drum Risograph registration snap.
#[derive(Clone, Copy, Debug)]
pub struct HeadlineSample {
    pub dy: f32,
    pub opacity: f32,
    /// Horizontal & vertical offset of the pink registration ghost (snaps → 0.0pt).
    pub reg_dx: f32,
    pub reg_dy: f32,
    /// Opacity of the pink registration ghost (0.0 at rest / once settled).
    pub reg_alpha: f32,
}

impl HeadlineSample {
    pub const REST: Self = Self { dy: 0.0, opacity: 1.0, reg_dx: 0.0, reg_dy: 0.0, reg_alpha: 0.0 };
}

/// Complete sampled frame for Act 0 (`0-hello` Welcome).
#[derive(Clone, Copy, Debug)]
pub struct WelcomeFrame {
    pub line1: HeadlineSample,
    pub line2: HeadlineSample,
    pub subtitle: EnterSample,
    pub demo: EnterSample,
    pub cta: EnterSample,
    /// Seconds since hero flower started rising (`None` before sprout marker).
    pub flower_arrived_age: Option<f64>,
    /// Seconds since hero flower started blooming (`None` before bloom marker).
    pub flower_bloomed_age: Option<f64>,
    /// Reversible timeline markers.
    #[allow(dead_code)]
    pub bloom_started: bool,
}

/// Complete sampled frame for Act 1 (`1-allow` Allow).
#[derive(Clone, Copy, Debug)]
pub struct AllowFrame {
    pub headline: HeadlineSample,
    pub copy: EnterSample,
    pub spotlight: EnterSample,
    /// Continuous spring switch position (`0.0 = off`, `1.0 = on`, may overshoot slightly).
    pub switch_t: f32,
    /// Normalized pen cursor coordinates inside spotlight `(0..1, 0..1)` & visibility.
    pub cursor_progress: f32,
    pub cursor_press: f32,
    /// Expanding printed pink ink tap ripple (`0.0 = inactive`, `0.0..1.0 = expanding`).
    pub tap_ripple: f32,
    /// Extra downward gaze bias when the demo cursor clicks the Iris toggle.
    pub bud_peek_bias: (f64, f64),
    /// Real macOS grant choreography ages (`None` until granted).
    pub grant_bloom_age: Option<f64>,
    pub grant_butterfly_started: bool,
}

/// Complete sampled frame for Act 2a (`2-model` Model).
#[derive(Clone, Copy, Debug)]
pub struct ModelFrame {
    pub headline: HeadlineSample,
    pub cols: [EnterSample; 3],
    pub ring_scale: f32,
    pub feel_strip: EnterSample,
    /// Elapsed seconds for the live `"same sentence"` swipe playback.
    pub feel_swipe_elapsed: f64,
}

/// Complete sampled frame for Act 2b (`2-downloading` / `2-loading`).
#[derive(Clone, Copy, Debug)]
pub struct DownloadFrame {
    pub headline: HeadlineSample,
    pub progress_row: EnterSample,
    pub studio_cols: [EnterSample; 3],
}

/// Complete sampled frame for Act 3 (`3-try` Try it).
#[derive(Clone, Copy, Debug)]
pub struct TryFrame {
    pub headline: HeadlineSample,
    pub practice_box: EnterSample,
    pub hints: EnterSample,
    /// Age of the watching bud beside the practice box (`None` before sprout marker).
    pub bud_arrived_age: Option<f64>,
    /// Gentle vertical breath offset for the hand-lettered `fix me` arrow (0.0 at rest).
    pub note_bob_y: f32,
}

/// Complete sampled frame for Act 4 (`done` All set).
#[derive(Clone, Copy, Debug)]
pub struct FinaleFrame {
    pub headline: HeadlineSample,
    pub scraps: [EnterSample; 3],
    /// Butterfly flight progress along its Bézier arc (`0.0..1.0`).
    pub flight_t: f64,
    /// Pink `BrushRing` reveal opacity/progress (`0.0..1.0`).
    pub ring_p: f32,
    /// Reversible discrete markers.
    pub butterfly_airborne: bool,
    #[allow(dead_code)]
    pub butterfly_landed: bool,
}

// MARK: - Core Pure Sampling Primitives

/// Evaluates a spring clip starting at `at_ms`. Returns `0.0` before `at_ms`, settles → `1.0`.
#[inline]
pub fn spring_at(t_ms: f64, at_ms: f64, cfg: SpringCfg) -> f64 {
    if t_ms <= at_ms {
        return 0.0;
    }
    let dt = (t_ms - at_ms) / 1000.0;
    if dt > cfg.visual_duration * 4.5 {
        return 1.0;
    }
    curve::spring(dt, cfg.visual_duration, cfg.bounce)
}

/// Evaluates an ease-out clip starting at `at_ms` over `dur_ms`.
#[inline]
pub fn ease_out_at(t_ms: f64, at_ms: f64, dur_ms: f64) -> f64 {
    if t_ms <= at_ms {
        return 0.0;
    }
    curve::ease_out(((t_ms - at_ms) / dur_ms.max(1.0)).clamp(0.0, 1.0))
}

/// Samples a standard spring rise + crisp opacity entrance.
pub fn sample_enter(t_ms: f64, at_ms: f64, offset_y: f32, spring: SpringCfg, rest: bool) -> EnterSample {
    if rest {
        return EnterSample::REST;
    }
    if t_ms <= at_ms {
        return EnterSample { dy: offset_y, opacity: 0.0 };
    }
    let s = spring_at(t_ms, at_ms, spring) as f32;
    let op = ease_out_at(t_ms, at_ms, 180.0) as f32;
    EnterSample {
        dy: (1.0 - s) * offset_y,
        opacity: op.clamp(0.0, 1.0),
    }
}

/// Samples a headline with 2-drum Risograph registration snap:
/// Drum 1 (Riso pink) prints first at `at_ms` offset `(+6.5pt, +3.0pt)` at ~0.88 opacity,
/// then Drum 2 (espresso ink) lands 35ms later as the pink echo snaps into 0.0pt lock and fades!
pub fn sample_headline(t_ms: f64, at_ms: f64, rest: bool) -> HeadlineSample {
    if rest {
        return HeadlineSample::REST;
    }
    if t_ms <= at_ms {
        return HeadlineSample {
            dy: RISO_SNAP.lift_y,
            opacity: 0.0,
            reg_dx: RISO_SNAP.offset_x,
            reg_dy: RISO_SNAP.offset_y,
            reg_alpha: 0.0,
        };
    }
    let dt_ms = t_ms - at_ms;
    let s = spring_at(t_ms, at_ms, RISO_SNAP.spring) as f32;
    let rem = (1.0 - s).clamp(-0.20, 1.0);
    // Dark espresso drum lands 35ms after pink drum so the pink off-register hit reads clearly!
    let ink_op = ease_out_at(t_ms, at_ms + 35.0, 130.0) as f32;
    // Pink echo hits crisp immediately at 0.88, then fades smoothly as registration locks to 0.0pt.
    let pink_in = ease_out_at(t_ms, at_ms, 35.0) as f32;
    let pink_out = (1.0 - ((dt_ms - 60.0).max(0.0) / 310.0).clamp(0.0, 1.0)) as f32;
    let reg_alpha = (RISO_SNAP.peak_alpha * pink_in * pink_out).clamp(0.0, RISO_SNAP.peak_alpha);
    HeadlineSample {
        dy: rem.max(-0.12) * RISO_SNAP.lift_y,
        opacity: ink_op.clamp(0.0, 1.0),
        reg_dx: rem * RISO_SNAP.offset_x,
        reg_dy: rem * RISO_SNAP.offset_y,
        reg_alpha,
    }
}

/// Shrinking-wave delay (in seconds) for the `idx`-th pink highlighter swipe in a sentence.
pub fn swipe_delay_secs(idx: usize) -> f64 {
    let ms = if idx < WAVE_SWIPES_MS.len() {
        WAVE_SWIPES_MS[idx]
    } else {
        WAVE_SWIPES_MS[WAVE_SWIPES_MS.len() - 1] + (idx + 1 - WAVE_SWIPES_MS.len()) as f64 * 55.0
    };
    ms / 1000.0
}

/// Stamp squash-pop scale for turning off a quiet app (`1.28 → 0.96 → 1.0`).
pub fn stamp_scale(dt_secs: Option<f64>, rest: bool) -> f32 {
    if rest {
        return 1.0;
    }
    let Some(dt) = dt_secs else { return 1.0 };
    if dt >= 0.7 {
        return 1.0;
    }
    let s = curve::spring(dt, STAMP_SPRING.visual_duration, STAMP_SPRING.bounce);
    (1.28 - 0.28 * s).clamp(0.94, 1.32) as f32
}

// MARK: - Per-Act Storyboard Samplers

pub fn welcome(act_elapsed: f64, rest: bool) -> WelcomeFrame {
    if rest {
        return WelcomeFrame {
            line1: HeadlineSample::REST,
            line2: HeadlineSample::REST,
            subtitle: EnterSample::REST,
            demo: EnterSample::REST,
            cta: EnterSample::REST,
            flower_arrived_age: Some(10.0),
            flower_bloomed_age: Some(9.0),
            bloom_started: true,
        };
    }
    let t = (act_elapsed * 1000.0).max(0.0);
    let arrived_age = if t >= timing::welcome::FLOWER_SPROUT {
        Some((t - timing::welcome::FLOWER_SPROUT) / 1000.0)
    } else {
        None
    };
    let bloomed_age = if t >= timing::welcome::FLOWER_BLOOM {
        Some((t - timing::welcome::FLOWER_BLOOM) / 1000.0)
    } else {
        None
    };
    WelcomeFrame {
        line1: sample_headline(t, timing::welcome::HEADLINE_LINE_1, false),
        line2: sample_headline(t, timing::welcome::HEADLINE_LINE_2, false),
        subtitle: sample_enter(t, timing::welcome::SUBTITLE, 8.0, CARD_SPRING, false),
        demo: sample_enter(t, timing::welcome::DEMO_SHEET, CARD_OFFSET_Y, CARD_SPRING, false),
        cta: sample_enter(t, timing::welcome::CTA, 12.0, CARD_SPRING, false),
        flower_arrived_age: arrived_age,
        flower_bloomed_age: bloomed_age,
        bloom_started: bloomed_age.is_some(),
    }
}

pub fn allow(act_elapsed: f64, loop_time: f64, granted: bool, stuck: bool, grant_elapsed: Option<f64>, rest: bool) -> AllowFrame {
    if rest {
        return AllowFrame {
            headline: HeadlineSample::REST,
            copy: EnterSample::REST,
            spotlight: EnterSample::REST,
            switch_t: if granted || stuck { 1.0 } else { 0.0 },
            cursor_progress: 0.0,
            cursor_press: 0.0,
            tap_ripple: 0.0,
            bud_peek_bias: (0.0, 0.25),
            grant_bloom_age: grant_elapsed,
            grant_butterfly_started: granted,
        };
    }
    let t = (act_elapsed * 1000.0).max(0.0);
    let (switch_t, cursor_progress, cursor_press, tap_ripple, bud_peek) = if granted || stuck {
        let sw = match grant_elapsed {
            Some(ge) => curve::spring(ge, SWITCH_SPRING.visual_duration, SWITCH_SPRING.bounce) as f32,
            None => 1.0,
        };
        (sw.clamp(0.0, 1.08), 0.0, 0.0, 0.0, (0.0, -0.1))
    } else {
        let phase_ms = (loop_time * 1000.0).rem_euclid(timing::allow::LOOP_PERIOD);
        let cursor_p = if phase_ms < timing::allow::CURSOR_ARRIVE {
            curve::ease_in_out(phase_ms / timing::allow::CURSOR_ARRIVE) as f32
        } else if phase_ms < timing::allow::SWITCH_HOLD_END {
            1.0
        } else if phase_ms < timing::allow::CURSOR_RETURN {
            1.0 - curve::ease_in_out(
                (phase_ms - timing::allow::SWITCH_HOLD_END)
                    / (timing::allow::CURSOR_RETURN - timing::allow::SWITCH_HOLD_END),
            ) as f32
        } else {
            0.0
        };
        let press = if phase_ms >= timing::allow::CURSOR_ARRIVE && phase_ms < timing::allow::CLICK_END {
            let u = (phase_ms - timing::allow::CURSOR_ARRIVE) / (timing::allow::CLICK_END - timing::allow::CURSOR_ARRIVE);
            (u * std::f64::consts::PI).sin() as f32
        } else {
            0.0
        };
        let ripple = if phase_ms >= timing::allow::CURSOR_ARRIVE && phase_ms < timing::allow::CURSOR_ARRIVE + 520.0 {
            ((phase_ms - timing::allow::CURSOR_ARRIVE) / 520.0) as f32
        } else {
            0.0
        };
        let sw = if phase_ms < timing::allow::CLICK_END {
            0.0
        } else if phase_ms < timing::allow::SWITCH_HOLD_END {
            spring_at(phase_ms, timing::allow::CLICK_END, SWITCH_SPRING) as f32
        } else if phase_ms < timing::allow::CURSOR_RETURN {
            1.0 - ease_out_at(phase_ms, timing::allow::SWITCH_HOLD_END, 340.0) as f32
        } else {
            0.0
        };
        // Watching bud leans down slightly toward the Iris toggle whenever the switch pops ON!
        let peek = (-0.18 * sw as f64, 0.25 + 0.30 * sw as f64);
        (sw, cursor_p, press, ripple, peek)
    };

    let grant_ms = grant_elapsed.map(|g| g * 1000.0);
    let grant_bloom_age = grant_ms
        .filter(|&gm| gm >= timing::allow::GRANT_BLOOM)
        .map(|gm| (gm - timing::allow::GRANT_BLOOM) / 1000.0);
    let grant_butterfly_started = granted || grant_ms.is_some_and(|gm| gm >= timing::allow::GRANT_BUTTERFLY);

    AllowFrame {
        headline: sample_headline(t, timing::allow::HEADLINE, false),
        copy: sample_enter(t, timing::allow::COPY_AND_CTA, 10.0, CARD_SPRING, false),
        spotlight: sample_enter(t, timing::allow::SPOTLIGHT, CARD_OFFSET_Y, CARD_SPRING, false),
        switch_t,
        cursor_progress,
        cursor_press,
        tap_ripple,
        bud_peek_bias: bud_peek,
        grant_bloom_age,
        grant_butterfly_started,
    }
}

pub fn model(act_elapsed: f64, pick_elapsed: f64, rest: bool) -> ModelFrame {
    if rest {
        return ModelFrame {
            headline: HeadlineSample::REST,
            cols: [EnterSample::REST; 3],
            ring_scale: 1.0,
            feel_strip: EnterSample::REST,
            feel_swipe_elapsed: 10.0,
        };
    }
    let t = (act_elapsed * 1000.0).max(0.0);
    let ring_s = spring_at(t, timing::model::RING_POP, RING_SPRING) as f32;
    let pick_pop = spring_at(pick_elapsed * 1000.0, 0.0, RING_SPRING) as f32;
    let ring_scale = (0.86 + 0.14 * ring_s.min(pick_pop)).clamp(0.84, 1.08);
    // Feel strip sweeps right after the strip enters OR whenever the user hovers/picks a model!
    let strip_age = ((t - timing::model::FEEL_STRIP) / 1000.0).max(0.0);
    let feel_swipe_elapsed = strip_age.min(pick_elapsed);
    ModelFrame {
        headline: sample_headline(t, timing::model::HEADLINE, false),
        cols: [
            sample_enter(t, timing::model::COLUMNS_BASE + WAVE_THREE_COLS_MS[0], CARD_OFFSET_Y, CARD_SPRING, false),
            sample_enter(t, timing::model::COLUMNS_BASE + WAVE_THREE_COLS_MS[1], CARD_OFFSET_Y, CARD_SPRING, false),
            sample_enter(t, timing::model::COLUMNS_BASE + WAVE_THREE_COLS_MS[2], CARD_OFFSET_Y, CARD_SPRING, false),
        ],
        ring_scale,
        feel_strip: sample_enter(t, timing::model::FEEL_STRIP, 10.0, CARD_SPRING, false),
        feel_swipe_elapsed,
    }
}

pub fn download(act_elapsed: f64, rest: bool) -> DownloadFrame {
    if rest {
        return DownloadFrame {
            headline: HeadlineSample::REST,
            progress_row: EnterSample::REST,
            studio_cols: [EnterSample::REST; 3],
        };
    }
    let t = (act_elapsed * 1000.0).max(0.0);
    DownloadFrame {
        headline: sample_headline(t, timing::download::HEADLINE, false),
        progress_row: sample_enter(t, timing::download::PROGRESS_ROW, 10.0, CARD_SPRING, false),
        studio_cols: [
            sample_enter(t, timing::download::STUDIO_BASE + WAVE_THREE_COLS_MS[0], CARD_OFFSET_Y, CARD_SPRING, false),
            sample_enter(t, timing::download::STUDIO_BASE + WAVE_THREE_COLS_MS[1], CARD_OFFSET_Y, CARD_SPRING, false),
            sample_enter(t, timing::download::STUDIO_BASE + WAVE_THREE_COLS_MS[2], CARD_OFFSET_Y, CARD_SPRING, false),
        ],
    }
}

pub fn try_act(act_elapsed: f64, live_time: f64, rest: bool) -> TryFrame {
    if rest {
        return TryFrame {
            headline: HeadlineSample::REST,
            practice_box: EnterSample::REST,
            hints: EnterSample::REST,
            bud_arrived_age: Some(10.0),
            note_bob_y: 0.0,
        };
    }
    let t = (act_elapsed * 1000.0).max(0.0);
    let bud_age = if t >= timing::try_act::WATCHING_BUD {
        Some((t - timing::try_act::WATCHING_BUD) / 1000.0)
    } else {
        None
    };
    let bob = ((live_time * 2.1).sin() * 1.8) as f32;
    TryFrame {
        headline: sample_headline(t, timing::try_act::HEADLINE, false),
        practice_box: sample_enter(t, timing::try_act::PRACTICE_BOX, 14.0, CARD_SPRING, false),
        hints: sample_enter(t, timing::try_act::HINTS, 8.0, CARD_SPRING, false),
        bud_arrived_age: bud_age,
        note_bob_y: bob,
    }
}

pub fn finale(finale_elapsed: f64, rest: bool) -> FinaleFrame {
    if rest {
        return FinaleFrame {
            headline: HeadlineSample::REST,
            scraps: [EnterSample::REST; 3],
            flight_t: 1.0,
            ring_p: 1.0,
            butterfly_airborne: true,
            butterfly_landed: true,
        };
    }
    let t = (finale_elapsed * 1000.0).max(0.0);
    let flight_span = (timing::finale::FLIGHT_END - timing::finale::FLIGHT_START).max(1.0);
    let flight_raw = ((t - timing::finale::FLIGHT_START) / flight_span).clamp(0.0, 1.0);
    let flight_t = curve::ease_in_out(flight_raw);
    let ring_p = ease_out_at(t, timing::finale::RING_DRAW, timing::finale::RING_DUR) as f32;
    FinaleFrame {
        headline: sample_headline(t, timing::finale::HEADLINE, false),
        scraps: [
            sample_enter(t, timing::finale::SCRAPS_BASE + WAVE_THREE_SCRAPS_MS[0], SCRAP_OFFSET_Y, SCRAP_SPRING, false),
            sample_enter(t, timing::finale::SCRAPS_BASE + WAVE_THREE_SCRAPS_MS[1], SCRAP_OFFSET_Y, SCRAP_SPRING, false),
            sample_enter(t, timing::finale::SCRAPS_BASE + WAVE_THREE_SCRAPS_MS[2], SCRAP_OFFSET_Y, SCRAP_SPRING, false),
        ],
        flight_t,
        ring_p,
        butterfly_airborne: t >= timing::finale::FLIGHT_START,
        butterfly_landed: t >= timing::finale::FLIGHT_END,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rest_pose_collapses_all_storyboards_to_exact_endpoints() {
        let w = welcome(0.0, true);
        assert_eq!(w.line1.dy, 0.0);
        assert_eq!(w.line1.reg_alpha, 0.0);
        assert!(w.bloom_started);

        let f = finale(0.0, true);
        assert_eq!(f.flight_t, 1.0);
        assert_eq!(f.ring_p, 1.0);
        assert!(f.butterfly_landed);
    }

    #[test]
    fn welcome_storyboard_markers_are_reversible_and_ordered() {
        let early = welcome(0.15, false);
        assert!(early.flower_arrived_age.is_some());
        assert!(!early.bloom_started);
        assert!(early.line1.reg_alpha > 0.0);

        let mid = welcome(0.45, false);
        assert!(mid.bloom_started);
        assert!(mid.demo.opacity > 0.5);

        let settled = welcome(2.5, false);
        assert_eq!(settled.line1.reg_alpha, 0.0);
        assert_eq!(settled.cta.opacity, 1.0);
    }

    #[test]
    fn finale_ring_triggers_right_as_butterfly_lands() {
        let mid = finale(0.75, false);
        assert!(mid.butterfly_airborne);
        assert!(!mid.butterfly_landed);
        assert!(mid.flight_t > 0.2 && mid.flight_t < 0.8);
        assert_eq!(mid.ring_p, 0.0);

        let landed = finale(1.8, false);
        assert!(landed.butterfly_landed);
        assert_eq!(landed.flight_t, 1.0);
        assert_eq!(landed.ring_p, 1.0);
    }
}
