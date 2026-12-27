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
//!  *          (blue pencil → staggered pink swipes: 0ms, 95ms, 175ms — shrinking wave)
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
//!  *  [APP BY APP] Macs from 27.3 (`allow_apps`), the things you write drawn in place of the switch:
//!  *             `Only some apps`: a brush X pulls across three of them (0, 110, 200ms; two
//!  *             strokes each); `Every app`: the three lift off together (120ms)
//!  *             [GRANT] 340ms the orange butterfly as above, then three more with the names of
//!  *             things you write (640, 860, 1040ms), names settling as each lands; 2700ms to 2a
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
//!  * ── ANY STEP: SOMETHING'S WRONG ("THE TEAR") ─────────────────────────────────
//!  *    0ms   The page tears along one seam; its lower half slides down (~270ms)
//!  *   40ms   A curled strip of page rips off left to right (~460ms), uncovering the sheet
//!  *   90ms   The Oops sticker settles as the strip clears it (~200ms)
//!  *  250ms   (Act 3) red dry brush pulls across the taken keys
//!  *  [CLOSE] torn edges slide shut (~170ms); turns round mid-way at the speed it has
//!  *
//!  * ── ACT 4: DONE ("CURTAIN UP, ONE TAPED SHEET, THE FLOCK") ────────────────────
//!  *    0ms   Living Plate curtain rises revealing the full Ready garden
//!  *   70ms   Monumental `ALL ✻ SET` snaps into riso registration; Iris's pride spring
//!  *  115ms   The `find me up here` sheet rises onto the plate edge (+30pt → 0):
//!  *          the menu bar, the keys, and one closing row (Open at login · Done)
//!  *  180ms+  The flock lifts off (`FLOCK`, staggered to 1.3s): eight butterflies in four
//!  *          species at three depths (back: small, hazed, soft; mid: sharp; front: big,
//!  *          translucent, blurred) drift slowly (2.5–3.6s) to the menu bar flower, then
//!  *          keep circling it on loops of their own for as long as Done is open
//!  * 2650ms   Pink `BrushRing` draws itself round the flower as the orange monarch arrives first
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
pub const WAVE_SWIPES_MS: [f64; 4] = [0.0, 95.0, 175.0, 240.0];

// MARK: - Per-Act TIMING Objects (ms after act trigger)

pub mod timing {
    pub mod welcome {
        pub const FLOWER_SPROUT: f64 = 70.0;    // hero bloom begins rising from horizon
        pub const HEADLINE_LINE_1: f64 = 110.0; // FIX YOUR GRAMMAR. riso snap
        pub const HEADLINE_LINE_2: f64 = 185.0; // ✻ KEEP YOUR VOICE. riso snap
        pub const SUBTITLE: f64 = 260.0;        // subtitle + running head settle together
        pub const DEMO_SHEET: f64 = 330.0;      // interactive tone demo sheet rises
        pub const CTA: f64 = 415.0;             // Start setup CTA arrives last
    }

    pub mod move_in {
        pub const LIFT: f64 = 60.0;             // the icon leaves its place
        pub const OVER: f64 = 640.0;            // …along the arrow, to over the folder
        pub const IN: f64 = 900.0;              // …and down into it
        pub const SETTLED: f64 = 1160.0;        // the folder has given and come back
        pub const LEAVE: u64 = 1500;            // Iris closes no sooner than this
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
    }

    pub mod allow_apps {
        pub const CROSS_AT: [f64; 3] = [0.0, 110.0, 200.0]; // each X starts
        pub const STROKE: f64 = 150.0;          // one brush stroke across
        pub const LIFT: f64 = 120.0;            // the three X's leave together
        pub const FLY_AT: [f64; 3] = [640.0, 860.0, 1040.0]; // after the orange one
        pub const FLIGHT: f64 = 680.0;          // from the plate's edge to its place
        pub const NAME: f64 = 200.0;            // its name settles as it lands
        pub const GRANT: u64 = 2700;            // then Act 2a (time to read the names)
        // Pointing at one of the drawings, and staying on it: a butterfly comes and sits on it
        pub const DWELL: f64 = 340.0;           // this long on one before it sets off
        pub const LINGER: f64 = 240.0;          // off them this long before it leaves (gaps between)
        pub const COME: f64 = 760.0;            // down from the meadow onto the drawing
        pub const HOP: f64 = 520.0;             // from one drawing to the next
        pub const LEAVE: f64 = 520.0;           // up and away
        // `add one more app`, beside System Settings: round and round, a step at a time
        pub const STEP: f64 = 1700.0;           // each thing to press
        pub const RING: f64 = 320.0;            // the ring draws itself round it
        pub const ADDED: f64 = 1050.0;          // into the second step, the app is on the list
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
        pub const STUDIO_BASE: f64 = 185.0;     // chapter rail & stage enter
    }

    /* ─────────────────────────────────────────────────────────
     * MAKE IT ✻ YOURS — INSIDE SETTINGS SHOWCASE STORYBOARD
     *
     * 5800ms per chapter × 4 features = 23200ms continuous tour.
     * Pure visual showcase inside the torn-green `#yours` Iris
     * Settings window; clicking any chapter or sidebar item jumps
     * immediately and pauses auto-advance.
     *
     *    0ms   outgoing miniature Settings page exits as one unit:
     *            opacity 1 → 0, dy 0 → -10pt (160ms)
     *  165ms   incoming Settings page header settles (zero overlap):
     *            dy +14pt → 0, opacity 0 → 1 (spring 340ms/0.16)
     *  225ms   visual items stagger in (+55ms per item, dy +8pt → 0)
     *  400ms   feature visual beat plays:
     *            01 Tones:     pink MarkerSwipe sweeps Fix; at 2900ms swaps to Friendly
     *            02 Words:     kept-word rows stagger in; pink "kept" underline draws under Northwind
     *            03 Apps:      1Password & Terminal BrushCross spring-stamps (1.28 → 1.0)
     *            04 Shortcuts: drawn ⌃ ⌥ G keycaps press down in staggered chord at 900ms
     * 5800ms   active pink chapter bar fills → advances smoothly to next feature
     * ───────────────────────────────────────────────────────── */
    pub mod yours {
        pub const CHAPTER_MS: f64 = 5800.0;     // full dwell per feature chapter
        pub const EXIT_MS: f64 = 160.0;         // outgoing page lift & fade duration
        pub const ENTER_DELAY_MS: f64 = 165.0;  // incoming starts cleanly after outgoing clears
        pub const ITEMS_DELAY_MS: f64 = 225.0;  // staggered visual elements begin
        pub const ITEM_STAGGER_MS: f64 = 55.0;  // delay between consecutive items
        pub const BEAT_MS: f64 = 400.0;         // feature visual micro-beat trigger
        pub const TONE_SWAP_MS: f64 = 2900.0;   // Chapter 0 auto-swaps Fix -> Friendly
        pub const KEY_PRESS_MS: f64 = 900.0;    // Chapter 3 shortcut chord press beat
    }

    pub mod try_act {
        pub const HEADLINE: f64 = 65.0;         // TRY ✻ IT ONCE + shortcut keys
        pub const PRACTICE_BOX: f64 = 125.0;    // warm I3 practice box rises
        pub const WATCHING_BUD: f64 = 180.0;    // watching bud sprouts beside box corner
        pub const HINTS: f64 = 245.0;           // Tab / Return & Quick Fix lines settle
    }

    /// The error band on any step (after the seam starts to open; see `Band`).
    pub mod band {
        pub const RIP: f64 = 40.0;              // the strip starts to come off, from the left edge
        pub const STICKER: f64 = 90.0;          // Shy Bud + Oops settles as the rip clears it
        pub const STRIKE: f64 = 250.0;          // red dry brush over the taken keys (step 3)
    }

    pub mod finale {
        pub const HEADLINE: f64 = 70.0;         // monumental 52pt ALL ✻ SET riso snap
        pub const SCRAPS_BASE: f64 = 115.0;     // 3 taped scraps start shrinking wave
        pub const FLIGHT_START: f64 = 300.0;    // the orange monarch leads the flock off the bloom
        pub const FLIGHT_END: f64 = 2800.0;     // …and reaches the menu bar flower first (FLOCK[3])
        pub const RING_DRAW: f64 = 2650.0;      // pink BrushRing draws as the monarch arrives
        pub const RING_DUR: f64 = 420.0;        // duration of pink BrushRing reveal
    }
}

// MARK: - Element Configs (scales, offsets, springs)

pub const CARD_SPRING: SpringCfg = SpringCfg { visual_duration: 0.36, bounce: 0.20 };
pub const SCRAP_SPRING: SpringCfg = SpringCfg { visual_duration: 0.40, bounce: 0.24 };
pub const RING_SPRING: SpringCfg = SpringCfg { visual_duration: 0.30, bounce: 0.30 };
pub const SWITCH_SPRING: SpringCfg = SpringCfg { visual_duration: 0.28, bounce: 0.26 };
pub const STAMP_SPRING: SpringCfg = SpringCfg { visual_duration: 0.24, bounce: 0.34 };
pub const YOURS_STAGE_SPRING: SpringCfg = SpringCfg { visual_duration: 0.34, bounce: 0.16 };

pub const CARD_OFFSET_Y: f32 = 16.0;
pub const YOURS_ENTER_OFFSET_Y: f32 = 14.0;
pub const YOURS_EXIT_OFFSET_Y: f32 = -10.0;
pub const YOURS_ITEM_OFFSET_Y: f32 = 10.0;
pub const SCRAP_OFFSET_Y: f32 = 30.0;
pub const MODEL_HOVER_LIFT_Y: f32 = 3.0;

/// Data-driven metadata for one `MAKE IT ✻ YOURS` framed Settings showcase chapter.
#[derive(Clone, Copy, Debug)]
pub struct YoursFeatureMeta {
    pub rail_title: &'static str,
    pub compact_title: &'static str,
    pub cue: &'static str,
}

pub const YOURS_FEATURES: [YoursFeatureMeta; 4] = [
    YoursFeatureMeta { rail_title: "Tones", compact_title: "Tones", cue: "Match any voice" },
    YoursFeatureMeta { rail_title: "Words", compact_title: "Words", cue: "Names stay untouched" },
    YoursFeatureMeta { rail_title: "Apps", compact_title: "Apps", cue: "Quiet where you want" },
    YoursFeatureMeta { rail_title: "Shortcuts", compact_title: "Keys", cue: "Your own keys" },
];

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
    /// Opacity of the demo's pointer, tap ring and `this one` note (gone once stuck or granted).
    pub cue: f32,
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
    pub studio_cols: [EnterSample; 2],
}

/// Complete sampled frame for the `MAKE IT ✻ YOURS` framed Iris Settings showcase during download.
#[derive(Clone, Copy, Debug)]
pub struct YoursFrame {
    pub active_idx: usize,
    pub prev_idx: Option<usize>,
    pub exit: EnterSample,
    pub enter: EnterSample,
    pub items: [EnterSample; 5],
    /// Active chapter progress (`0.0..1.0`) driving the filling pink progress line.
    pub progress: f32,
    /// Tone index previewed on Chapter 0 (`0 = Fix`, auto-demos `1 = Friendly` at `TONE_SWAP_MS`).
    pub demo_tone_idx: usize,
    /// Seconds elapsed in current tone's pink `MarkerSwipe` on Chapter 0.
    pub demo_tone_swipe: f64,
    /// Protected-word shield underline progress (`0.0 → 1.0`) on Chapter 1 (`Words`).
    pub shield_draw: f32,
    /// Spring stamp scale (`1.28 → 1.0`) for quiet-app `BrushCross` on Chapter 2 (`Apps`).
    pub quiet_demo_stamp: f32,
    /// Staggered keycap press state (`0.0 = up`, `1.0 = pressed pink`) on Chapter 3 (`Shortcuts`).
    pub key_press: [f32; 3],
    /// True while auto-advancing between features.
    pub playing: bool,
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
    pub sheet: EnterSample,
    /// Pink `BrushRing` reveal opacity/progress (`0.0..1.0`).
    pub ring_p: f32,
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
        };
    }
    let t = (act_elapsed * 1000.0).max(0.0);
    let arrived_age = if t >= timing::welcome::FLOWER_SPROUT {
        Some((t - timing::welcome::FLOWER_SPROUT) / 1000.0)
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
    }
}

/// Iris's icon on its way into the Applications folder (`setup_move.rs`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MoveFrame {
    /// Along the arrow, from where it stood (0) to over the folder's mouth (1).
    pub along: f32,
    /// Down into the folder (1: out of sight). It stops at `PEEKING`.
    pub down: f32,
    /// The folder gives a little as it lands.
    pub give: f32,
    /// How much of the note beside the folder shows, once it's in.
    pub note: f32,
}

/// How far down the icon ends: looking out over the folder's front. Out of sight altogether, the picture
/// was an arrow from nowhere into a shut folder for as long as the copy took.
pub const PEEKING: f32 = 0.34;

/// `since`: seconds since the button was pressed (`None`: it hasn't been). Without motion the icon
/// is where it was, then in the folder.
pub fn move_in(since: Option<f64>, rest: bool) -> MoveFrame {
    use timing::move_in::*;
    let Some(s) = since else { return MoveFrame { along: 0.0, down: 0.0, give: 0.0, note: 0.0 } };
    if rest {
        return MoveFrame { along: 1.0, down: PEEKING, give: 0.0, note: 1.0 };
    }
    let ms = s.max(0.0) * 1000.0;
    let part = |from: f64, to: f64| ((ms - from) / (to - from)).clamp(0.0, 1.0);
    let down = part(OVER, IN);
    MoveFrame {
        along: curve::ease_in_out(part(LIFT, OVER)) as f32,
        // It falls: slow off the top, quick into the folder.
        down: (down * down) as f32 * PEEKING,
        give: (part(IN - 40.0, SETTLED) * std::f64::consts::PI).sin() as f32,
        note: part(IN, SETTLED) as f32,
    }
}

/// `stuck`: how far the error band has opened (0 none, 1 there), easing the demo loop into the
/// held-on switch the stuck step shows.
pub fn allow(act_elapsed: f64, loop_time: f64, granted: bool, stuck: f32, grant_elapsed: Option<f64>, rest: bool) -> AllowFrame {
    let cue = if granted { 0.0 } else { 1.0 - stuck };
    let still = granted || stuck >= 1.0;
    if rest {
        return AllowFrame {
            headline: HeadlineSample::REST,
            copy: EnterSample::REST,
            spotlight: EnterSample::REST,
            switch_t: if still { 1.0 } else { 0.0 },
            cursor_progress: 0.0,
            cursor_press: 0.0,
            tap_ripple: 0.0,
            bud_peek_bias: (0.0, 0.25),
            cue,
        };
    }
    let t = (act_elapsed * 1000.0).max(0.0);
    let (switch_t, cursor_progress, cursor_press, tap_ripple, bud_peek) = if still {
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
        let peek = (-0.18 * sw as f64 * (1.0 - stuck as f64), mix(0.25 + 0.30 * sw, -0.1, stuck) as f64);
        let sw = mix(sw, 1.0, stuck);
        (sw, cursor_p, press, ripple, peek)
    };

    AllowFrame {
        headline: sample_headline(t, timing::allow::HEADLINE, false),
        copy: sample_enter(t, timing::allow::COPY_AND_CTA, 10.0, CARD_SPRING, false),
        spotlight: sample_enter(t, timing::allow::SPOTLIGHT, CARD_OFFSET_Y, CARD_SPRING, false),
        switch_t,
        cursor_progress,
        cursor_press,
        tap_ripple,
        bud_peek_bias: bud_peek,
        cue,
    }
}

/// The Allow step on a Mac that asks app by app: how far each brush X is drawn and how much of it
/// shows, and each named butterfly's way in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AllowAppsFrame {
    /// `0..1` of each X's two strokes; `cross_alpha` fades all three as they leave.
    pub cross: [f32; 3],
    pub cross_alpha: f32,
    /// `0..1` along the way in (eased, at rest at 1), and the name's opacity.
    pub fly: [f32; 3],
    pub name: [f32; 3],
}

/// The picture of adding an app: which of the three is being pressed, how far its ring is drawn,
/// and how much of the added app shows. `None`: held still, with the app added.
pub fn add_app(t: Option<f64>) -> (Option<usize>, f32, f32) {
    use timing::allow_apps as at;
    let Some(t) = t else { return (None, 1.0, 1.0) };
    let ms = (t * 1000.0).rem_euclid(at::STEP * 3.0);
    let step = ((ms / at::STEP) as usize).min(2);
    let ring = ease_out_at(ms, step as f64 * at::STEP, at::RING) as f32;
    let app = ease_out_at(ms, at::STEP + at::ADDED, 200.0) as f32 * (1.0 - ease_out_at(ms, at::STEP * 3.0 - 180.0, 180.0) as f32);
    (Some(step), ring, app)
}

/// Which drawing the visiting butterfly should be on, or on its way to. `pointed`: the one under the
/// pointer, `since` seconds ago; `crossed`: Iris stays out of that one, so the butterfly does too;
/// `now`: the one it's on.
pub fn visitor_goes(pointed: Option<usize>, crossed: bool, since: f64, now: Option<usize>) -> Option<usize> {
    use timing::allow_apps as at;
    let ms = since * 1000.0;
    match pointed.filter(|_| !crossed) {
        // Out already: straight over.
        Some(i) if now.is_some() || ms >= at::DWELL => Some(i),
        Some(_) => None,
        None if ms < at::LINGER => now,
        None => None,
    }
}

/// `since_pick`: seconds since `Every app` or `Only some apps` was chosen; `grant`: since allowed.
pub fn allow_apps(some: bool, since_pick: f64, grant: Option<f64>, rest: bool) -> AllowAppsFrame {
    use timing::allow_apps as at;
    let t = since_pick * 1000.0;
    let (cross, cross_alpha) = match (some, rest) {
        (true, true) => ([1.0; 3], 1.0),
        (false, true) => ([0.0; 3], 0.0),
        (true, false) => (at::CROSS_AT.map(|a| ((t - a) / (2.0 * at::STROKE)).clamp(0.0, 1.0) as f32), 1.0),
        (false, false) => {
            let left = 1.0 - ease_out_at(t, 0.0, at::LIFT) as f32;
            ([if left > 0.0 { 1.0 } else { 0.0 }; 3], left)
        }
    };
    let (fly, name) = match grant {
        None => ([0.0; 3], [0.0; 3]),
        Some(_) if rest => ([1.0; 3], [1.0; 3]),
        Some(g) => {
            let g = g * 1000.0;
            (at::FLY_AT.map(|a| ease_out_at(g, a, at::FLIGHT) as f32), at::FLY_AT.map(|a| ease_out_at(g, a + at::FLIGHT * 0.7, at::NAME) as f32))
        }
    };
    AllowAppsFrame { cross, cross_alpha, fly, name }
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
            studio_cols: [EnterSample::REST; 2],
        };
    }
    let t = (act_elapsed * 1000.0).max(0.0);
    DownloadFrame {
        headline: sample_headline(t, timing::download::HEADLINE, false),
        progress_row: sample_enter(t, timing::download::PROGRESS_ROW, 10.0, CARD_SPRING, false),
        studio_cols: [
            sample_enter(t, timing::download::STUDIO_BASE + WAVE_THREE_COLS_MS[0], CARD_OFFSET_Y, CARD_SPRING, false),
            sample_enter(t, timing::download::STUDIO_BASE + WAVE_THREE_COLS_MS[1], CARD_OFFSET_Y, CARD_SPRING, false),
        ],
    }
}

/// Pure, scrubbable storyboard sampler for the `MAKE IT ✻ YOURS` framed Iris Settings showcase.
pub fn yours_tour(
    tour_elapsed: f64,
    manual_feature: Option<(usize, Option<usize>, f64)>,
    manual_tone: Option<(usize, f64)>,
    rest: bool,
) -> YoursFrame {
    use timing::yours as yt;
    let count = YOURS_FEATURES.len();
    if rest {
        let active_idx = manual_feature.map_or(0, |(idx, _, _)| idx % count);
        let demo_tone_idx = manual_tone.map_or(0, |(ti, _)| ti.min(3));
        return YoursFrame {
            active_idx,
            prev_idx: None,
            exit: EnterSample { dy: 0.0, opacity: 0.0 },
            enter: EnterSample::REST,
            items: [EnterSample::REST; 5],
            progress: 1.0,
            demo_tone_idx,
            demo_tone_swipe: 10.0,
            shield_draw: 1.0,
            quiet_demo_stamp: 1.0,
            key_press: [0.0; 3],
            playing: false,
        };
    }

    let (active_idx, prev_idx, local_ms, progress, playing) = if let Some((idx, prev, since_s)) = manual_feature {
        let lm = (since_s * 1000.0).max(0.0);
        let prev_vis = prev.filter(|&p| p != idx % count && lm < yt::EXIT_MS);
        (idx % count, prev_vis, lm, 1.0f32, false)
    } else {
        let total_ms = (tour_elapsed * 1000.0).max(0.0);
        let step = (total_ms / yt::CHAPTER_MS).floor() as usize;
        let idx = step % count;
        let lm = total_ms % yt::CHAPTER_MS;
        let prev_vis = (step > 0 && lm < yt::EXIT_MS).then(|| (step - 1) % count);
        let prog = (lm / yt::CHAPTER_MS).clamp(0.0, 1.0) as f32;
        (idx, prev_vis, lm, prog, true)
    };

    // Outgoing page lifts & fades cleanly before incoming enters (zero overlap).
    let exit_p = (local_ms / yt::EXIT_MS).clamp(0.0, 1.0);
    let exit_dy_e = curve::ease_in(exit_p) as f32;
    let exit_fade_e = (exit_p as f32).powf(1.15);
    let exit = EnterSample {
        dy: YOURS_EXIT_OFFSET_Y * exit_dy_e,
        opacity: (1.0 - exit_fade_e).clamp(0.0, 1.0),
    };

    let enter = sample_enter(local_ms, yt::ENTER_DELAY_MS, YOURS_ENTER_OFFSET_Y, YOURS_STAGE_SPRING, false);
    let mut items = [EnterSample::REST; 5];
    for (i, slot) in items.iter_mut().enumerate() {
        let delay = yt::ITEMS_DELAY_MS + i as f64 * yt::ITEM_STAGGER_MS;
        *slot = sample_enter(local_ms, delay, YOURS_ITEM_OFFSET_Y, YOURS_STAGE_SPRING, false);
    }

    // Chapter 0 (Tones): live pink MarkerSwipe + auto-swap Fix -> Friendly at TONE_SWAP_MS.
    let (demo_tone_idx, demo_tone_swipe) = if let Some((ti, since_s)) = manual_tone {
        (ti.min(3), since_s.max(0.0))
    } else if playing && local_ms >= yt::TONE_SWAP_MS {
        (1, ((local_ms - yt::TONE_SWAP_MS) / 1000.0).max(0.0))
    } else {
        (0, ((local_ms - yt::BEAT_MS) / 1000.0).max(0.0))
    };

    // Chapter 1 (Words): smooth underline shield draw under protected term.
    let shield_draw = if active_idx == 1 {
        ease_out_at(local_ms, yt::BEAT_MS, 480.0) as f32
    } else {
        1.0
    };

    // Chapter 2 (Apps): spring stamp pop on 1Password's BrushCross at BEAT_MS.
    let quiet_demo_stamp = if active_idx == 2 && local_ms >= yt::BEAT_MS && local_ms < yt::BEAT_MS + 900.0 {
        let s = spring_at(local_ms, yt::BEAT_MS, STAMP_SPRING) as f32;
        (1.28 - 0.28 * s).clamp(0.95, 1.32)
    } else {
        1.0
    };

    // Chapter 3 (Shortcuts): staggered 3-key chord press (`⌃` -> `⌥` -> `G`) down & release!
    let mut key_press = [0.0f32; 3];
    if active_idx == 3 {
        let cycle_ms = (local_ms - yt::KEY_PRESS_MS).rem_euclid(2600.0);
        if local_ms >= yt::KEY_PRESS_MS && cycle_ms < 1400.0 {
            for (k, slot) in key_press.iter_mut().enumerate() {
                let down_at = k as f64 * 120.0;
                let up_at = 980.0;
                if cycle_ms >= down_at && cycle_ms < up_at {
                    *slot = ease_out_at(cycle_ms, down_at, 110.0) as f32;
                } else if cycle_ms >= up_at {
                    *slot = (1.0 - ease_out_at(cycle_ms, up_at, 180.0)) as f32;
                }
            }
        }
    }

    YoursFrame {
        active_idx,
        prev_idx,
        exit,
        enter,
        items,
        progress,
        demo_tone_idx,
        demo_tone_swipe,
        shield_draw,
        quiet_demo_stamp,
        key_press,
        playing,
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
            sheet: EnterSample::REST,
            ring_p: 1.0,
        };
    }
    let t = (finale_elapsed * 1000.0).max(0.0);
    let ring_p = ease_out_at(t, timing::finale::RING_DRAW, timing::finale::RING_DUR) as f32;
    FinaleFrame {
        headline: sample_headline(t, timing::finale::HEADLINE, false),
        sheet: sample_enter(t, timing::finale::SCRAPS_BASE, SCRAP_OFFSET_Y, SCRAP_SPRING, false),
        ring_p,
    }
}

// MARK: - The Done Flock: butterflies at three depths drift to the menu bar flower and circle it

/// How near the camera one flock butterfly flies. Depth reads through size, focus and haze:
/// `Back` small, hazed toward the far hill and softly out of focus; `Mid` small and sharp (the
/// ones your eye follows); `Front` big, translucent and blurred, passing right in front of the lens.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum FlockPlane {
    Back,
    Mid,
    Front,
}

/// Where one flock butterfly sets off from.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum FlockStart {
    /// Offset in points from Iris's foot `(iris_x, plate_h)`: the sky around the bloom, where
    /// the Done garden's butterflies were circling.
    Iris(f32, f32),
    /// Fraction of the stage `(x · w, y · h)`; values outside `0..1` start off the edge.
    Stage(f32, f32),
}

/// One butterfly of the Done flock: who it is, where it leaves from, when, and the loop it settles
/// into around the menu bar flower.
#[derive(Clone, Copy, Debug)]
pub struct FlockSpec {
    pub species: FlySpecies,
    pub plane: FlockPlane,
    pub start: FlockStart,
    /// Lift-off, ms after the finale starts.
    pub depart_ms: f64,
    /// How long the drift to the flower takes (slow on purpose: 2.4 – 3.6 s).
    pub travel_ms: f64,
    /// Loop radii around the flower, points (scaled down on compact windows).
    pub rx: f32,
    pub ry: f32,
    /// The loop's centre, offset from the flower (front flies loop higher, clear of the words).
    pub cx: f32,
    pub cy: f32,
    /// Seconds per lap; negative goes the other way round.
    pub lap_s: f64,
    /// Loop angle (radians) at the moment it arrives; also its rest pose.
    pub phase: f32,
    pub flap_ms: f64,
    /// Drawn wingspan, points.
    pub size: f32,
    /// How high the drift arcs above the straight line, points.
    pub lift: f32,
}

/// The Done flock, back to front. The orange monarch leads (first away, first to arrive, the
/// tightest loop: it's the one that "shows you the menu bar"); the rest follow in every species.
/// `FLOCK_COMPACT` names the five that fly on small windows.
pub const FLOCK: [FlockSpec; 8] = [
    // Back: small, hazed, softly out of focus, wide slow loops.
    FlockSpec { species: FlySpecies::Swallowtail, plane: FlockPlane::Back, start: FlockStart::Iris(-114.0, -150.0), depart_ms: 180.0, travel_ms: 3400.0, rx: 96.0, ry: 32.0, cx: -6.0, cy: -10.0, lap_s: -12.5, phase: 3.6, flap_ms: 230.0, size: 16.0, lift: 30.0 },
    FlockSpec { species: FlySpecies::White, plane: FlockPlane::Back, start: FlockStart::Stage(0.82, -0.08), depart_ms: 520.0, travel_ms: 3600.0, rx: 78.0, ry: 40.0, cx: 4.0, cy: -4.0, lap_s: 10.8, phase: 5.4, flap_ms: 210.0, size: 14.0, lift: 18.0 },
    FlockSpec { species: FlySpecies::Rose, plane: FlockPlane::Back, start: FlockStart::Stage(1.06, 0.30), depart_ms: 900.0, travel_ms: 3300.0, rx: 70.0, ry: 24.0, cx: -10.0, cy: 8.0, lap_s: -9.6, phase: 1.2, flap_ms: 220.0, size: 15.0, lift: 26.0 },
    // Mid: sharp, the ones the eye follows. The monarch leads.
    FlockSpec { species: FlySpecies::Monarch, plane: FlockPlane::Mid, start: FlockStart::Iris(12.0, -96.0), depart_ms: timing::finale::FLIGHT_START, travel_ms: timing::finale::FLIGHT_END - timing::finale::FLIGHT_START, rx: 44.0, ry: 19.0, cx: 0.0, cy: -4.0, lap_s: 6.4, phase: 4.4, flap_ms: 175.0, size: 28.0, lift: 44.0 },
    FlockSpec { species: FlySpecies::Rose, plane: FlockPlane::Mid, start: FlockStart::Iris(-84.0, -108.0), depart_ms: 640.0, travel_ms: 2800.0, rx: 62.0, ry: 27.0, cx: -4.0, cy: -6.0, lap_s: -7.8, phase: 0.6, flap_ms: 190.0, size: 24.0, lift: 36.0 },
    FlockSpec { species: FlySpecies::Swallowtail, plane: FlockPlane::Mid, start: FlockStart::Stage(1.08, 0.34), depart_ms: 1050.0, travel_ms: 2900.0, rx: 52.0, ry: 23.0, cx: 2.0, cy: -2.0, lap_s: 8.6, phase: 2.5, flap_ms: 200.0, size: 26.0, lift: 64.0 },
    // Front: big, translucent, blurred, looping high so they never sit on the words or the buttons.
    FlockSpec { species: FlySpecies::Monarch, plane: FlockPlane::Front, start: FlockStart::Stage(0.94, -0.16), depart_ms: 760.0, travel_ms: 3200.0, rx: 58.0, ry: 22.0, cx: -22.0, cy: -46.0, lap_s: -11.2, phase: 0.2, flap_ms: 290.0, size: 48.0, lift: 12.0 },
    FlockSpec { species: FlySpecies::Rose, plane: FlockPlane::Front, start: FlockStart::Iris(70.0, -60.0), depart_ms: 1300.0, travel_ms: 3000.0, rx: 50.0, ry: 18.0, cx: 10.0, cy: -52.0, lap_s: 13.4, phase: 3.3, flap_ms: 320.0, size: 40.0, lift: 30.0 },
];

/// Indices into `FLOCK` that fly on compact windows (one per depth, every colour, the monarch).
pub const FLOCK_COMPACT: [usize; 5] = [0, 3, 4, 5, 6];

/// Where one flock butterfly is at one moment, in stage points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlockPose {
    pub x: f32,
    pub y: f32,
    pub heading_idx: usize,
    pub flap_idx: usize,
    /// Size multiplier from where it is on its loop: the near (lower) half swings a little bigger.
    pub depth_scale: f32,
    /// True once it has reached its loop around the flower.
    pub arrived: bool,
}

/// The stage geometry a flock flies across (all in the same points as the overlay it's drawn in).
#[derive(Clone, Copy, Debug)]
pub struct FlockStage {
    pub w: f32,
    pub h: f32,
    /// Iris's foot.
    pub iris: (f32, f32),
    /// The menu bar flower the flock circles.
    pub flower: (f32, f32),
    /// Loop size multiplier (1 on wide windows, smaller on compact ones).
    pub loop_k: f32,
}

fn flock_start(spec: &FlockSpec, stage: &FlockStage) -> (f32, f32) {
    match spec.start {
        FlockStart::Iris(dx, dy) => (stage.iris.0 + dx, stage.iris.1 + dy),
        FlockStart::Stage(fx, fy) => (fx * stage.w, fy * stage.h),
    }
}

/// The point on the loop at `t` seconds after the finale started. The angle runs the whole time
/// (also before it arrives), so the drift's end point slides along the loop and lands on it with
/// the loop's own speed: no kink when it arrives.
fn flock_loop(spec: &FlockSpec, i: usize, stage: &FlockStage, t: f64, rest: bool) -> ((f32, f32), f32) {
    let arrive = (spec.depart_ms + spec.travel_ms) / 1000.0;
    let ang = if rest { spec.phase as f64 } else { spec.phase as f64 + std::f64::consts::TAU * (t - arrive) / spec.lap_s };
    let k = stage.loop_k;
    let bob = if rest { 0.0 } else { ((t * 2.3 + i as f64 * 1.7).sin() * 2.2) as f32 };
    let x = stage.flower.0 + (spec.cx + spec.rx * ang.cos() as f32) * k;
    let y = stage.flower.1 + (spec.cy + spec.ry * ang.sin() as f32) * k + bob;
    ((x, y), ang.sin() as f32)
}

fn flock_point(spec: &FlockSpec, i: usize, stage: &FlockStage, t: f64, rest: bool) -> ((f32, f32), f32, bool) {
    let (on_loop, z) = flock_loop(spec, i, stage, t, rest);
    if rest {
        return (on_loop, z, true);
    }
    let start = flock_start(spec, stage);
    let depart = spec.depart_ms / 1000.0;
    // A small lazy hover where it waits, frozen at lift-off so the drift starts where it was.
    let hover = |tt: f64| -> (f32, f32) {
        let s = tt + i as f64 * 0.9;
        (((s * 1.3).sin() * 3.0) as f32, ((s * 2.1).sin() * 2.4) as f32)
    };
    if t < depart {
        let h = hover(t);
        return ((start.0 + h.0, start.1 + h.1), 0.0, false);
    }
    let h0 = hover(depart);
    let from = (start.0 + h0.0, start.1 + h0.1);
    let u = ((t - depart) * 1000.0 / spec.travel_ms).clamp(0.0, 1.0) as f32;
    if u >= 1.0 {
        return (on_loop, z, true);
    }
    // Smootherstep: leaves gently, arrives with zero speed relative to the sliding loop point.
    let e = u * u * u * (u * (u * 6.0 - 15.0) + 10.0);
    let ctrl = ((from.0 + on_loop.0) * 0.5, from.1.min(on_loop.1) - spec.lift);
    let v = 1.0 - e;
    let bx = v * v * from.0 + 2.0 * v * e * ctrl.0 + e * e * on_loop.0;
    let by = v * v * from.1 + 2.0 * v * e * ctrl.1 + e * e * on_loop.1;
    // A butterfly never flies straight: a soft sideways weave that fades in and out with the drift.
    let (dx, dy) = (on_loop.0 - from.0, on_loop.1 - from.1);
    let len = dx.hypot(dy).max(1.0);
    let (nx, ny) = (-dy / len, dx / len);
    let weave = (u * std::f32::consts::PI).sin() * 10.0 * (u * 3.0 * std::f32::consts::PI + spec.phase).sin();
    ((bx + nx * weave, by + ny * weave), z * e, false)
}

/// Samples one flock butterfly at `finale_elapsed` seconds. Pure in time, so snapshots, scrubbing
/// and the live window agree; under Reduce Motion each sits still on its loop, wings open.
pub fn flock_pose(i: usize, stage: &FlockStage, finale_elapsed: f64, rest: bool) -> FlockPose {
    let spec = &FLOCK[i];
    let t = finale_elapsed.max(0.0);
    let ((x, y), z, arrived) = flock_point(spec, i, stage, t, rest);
    let (vx, vy) = if rest {
        // Facing along the loop, the way it was going round.
        let s = if spec.lap_s < 0.0 { -1.0 } else { 1.0 };
        (-spec.phase.sin() * spec.rx * s, spec.phase.cos() * spec.ry * s)
    } else {
        let ((x2, y2), _, _) = flock_point(spec, i, stage, t + 0.05, rest);
        (x2 - x, y2 - y)
    };
    FlockPose {
        x,
        y,
        heading_idx: heading_bucket(vx, vy),
        flap_idx: flap_frame(t, spec.flap_ms, i as f64 * 0.37, rest),
        depth_scale: 1.0 + 0.10 * z,
        arrived,
    }
}

// MARK: - The Done gust: Iris lets go of its own petals, all the time Done is open

/// Where the gust blows.
#[derive(Clone, Copy, Debug)]
pub struct GustStage {
    /// The bloom's centre, where every petal leaves from.
    pub bloom: (f32, f32),
    /// Petals fade out before this height (the meadow's crest / the paper's edge)…
    pub ground_y: f32,
    /// …and before this x while level with the headline (nothing crosses the words)…
    pub fade_x: f32,
    /// …the headline and its subtitle end at this height…
    pub words_bottom: f32,
    /// …and below them, before this x (the far left of the sky).
    pub fade_x_low: f32,
}

/// One petal of the gust at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GustPetal {
    pub x: f32,
    pub y: f32,
    pub shape: usize,
    pub rot_idx: usize,
    pub size: f32,
    pub alpha: f32,
    /// How near the lens it rides (as the flock: back small, hazed and soft; mid sharp; front big
    /// and blurred). Far petals drift slower, near ones faster, so they never move as one sheet.
    pub plane: FlockPlane,
    /// Its width as it tumbles (1 flat to the eye, down to 0.2 edge-on): about half the petals
    /// turn over and over in the air, the rest glide flat.
    pub tumble: f32,
}

/// The first gust: this many petals in the first 0.6 s…
pub const GUST_BURST: usize = 9;
/// …then one petal this often (seconds), for as long as Done is open.
pub const GUST_EVERY: f64 = 0.42;
/// How long one petal rides the breeze (seconds).
pub const GUST_LIFE: f64 = 6.0;
/// When the first petal lets go (with the bloom's pride spring).
pub const GUST_START: f64 = 0.15;
/// Reduce Motion and snapshots: the gust as it hangs at this moment, still.
pub const GUST_REST_AT: f64 = 3.2;

fn gust_spawn(i: usize) -> f64 {
    if i < GUST_BURST {
        GUST_START + i as f64 * 0.065
    } else {
        GUST_START + GUST_BURST as f64 * 0.065 + (i - GUST_BURST) as f64 * GUST_EVERY
    }
}

/// A petal's own dice, the same every time (so scrubbing, snapshots and the live window agree).
fn gust_dice(i: usize, k: u32) -> f32 {
    (crate::meadow_kit::noise((i as i64).wrapping_mul(37).wrapping_add(k as i64 * 1009)) * 0.5 + 0.5) as f32
}

/// Every petal in the air `finale_elapsed` seconds into Done. Pure in time; under Reduce Motion
/// the gust holds still as it was at `GUST_REST_AT`.
pub fn gust_petals(finale_elapsed: f64, stage: &GustStage, rest: bool) -> Vec<GustPetal> {
    let t = if rest { GUST_REST_AT } else { finale_elapsed.max(0.0) };
    let mut out = Vec::new();
    if t < GUST_START {
        return out;
    }
    // Only the petals that could still be in the air.
    let steady0 = GUST_START + GUST_BURST as f64 * 0.065;
    let last = if t < steady0 { ((t - GUST_START) / 0.065).floor() as usize } else { GUST_BURST + ((t - steady0) / GUST_EVERY).floor() as usize };
    let first = if t - GUST_LIFE < steady0 { 0 } else { GUST_BURST + ((t - GUST_LIFE - steady0) / GUST_EVERY).floor().max(0.0) as usize };
    for i in first..=last {
        let s = (t - gust_spawn(i)) as f32;
        if !(0.0..GUST_LIFE as f32).contains(&s) {
            continue;
        }
        let burst = i < GUST_BURST;
        let d = |k| gust_dice(i, k);
        let plane = match d(11) {
            v if v < 0.26 => FlockPlane::Back,
            v if v < 0.82 => FlockPlane::Mid,
            _ => FlockPlane::Front,
        };
        // Parallax: far petals cross slower and smaller, near ones faster and bigger.
        let (depth_speed, depth_size, depth_alpha) = match plane {
            FlockPlane::Back => (0.6, 0.62, 0.75),
            FlockPlane::Mid => (1.0, 1.0, 1.0),
            FlockPlane::Front => (1.35, 1.9, 0.82),
        };
        let vx = -if burst { 95.0 + 80.0 * d(1) } else { 55.0 + 55.0 * d(1) } * depth_speed;
        let vy = -(6.0 + 18.0 * d(2));
        let g = 4.0 + 6.0 * d(3);
        let wob = 4.0 + 8.0 * d(4);
        let fq = 1.1 + 1.0 * d(5);
        let ph = d(6) * std::f32::consts::TAU;
        let spin = (d(7) - 0.5) * 400.0;
        let x0 = stage.bloom.0 + (d(8) - 0.5) * 30.0;
        let y0 = stage.bloom.1 + (d(9) - 0.5) * 22.0;
        let x = x0 + vx * s + (s * 0.8 + ph).sin() * 14.0 * s.min(1.0);
        let y = y0 + vy * s + 0.5 * g * s * s + (s * fq * std::f32::consts::TAU / 2.0 + ph).sin() * wob;
        let fade_in = (s / 0.25).min(1.0);
        let fade_age = ((GUST_LIFE as f32 - s) / 0.8).clamp(0.0, 1.0);
        let fade_ground = ((stage.ground_y - y) / 26.0).clamp(0.0, 1.0);
        let edge = if y < stage.words_bottom { stage.fade_x } else { stage.fade_x_low };
        let fade_words = ((x - edge) / 70.0).clamp(0.0, 1.0);
        let alpha = fade_in * fade_age * fade_ground * fade_words * depth_alpha;
        if alpha <= 0.01 {
            continue;
        }
        let rot = (ph.to_degrees() + spin * s).rem_euclid(360.0);
        out.push(GustPetal {
            x,
            y,
            shape: i % 3,
            rot_idx: ((rot / 30.0).round() as usize) % 12,
            size: (1.0 + 0.45 * d(10)) * depth_size,
            alpha,
            plane,
            tumble: if d(12) < 0.55 {
                let rate = 2.0 + 3.5 * d(13);
                0.2 + 0.8 * (s * rate + d(14) * std::f32::consts::TAU).cos().abs()
            } else {
                1.0
            },
        });
    }
    out
}

// MARK: - The Meadow Plate 6-Act Sky Diorama Storyboard + Tactile Paper Peel

/// Fine-grained diorama station (splits `Downloading` vs `Loading` so sun, rain cloud, and rose
/// butterfly choreograph their exact §2.5 beats).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SkyStation {
    Hello,
    Allow,
    Model,
    Downloading,
    Loading,
    TryIt,
    Done,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FlySpecies {
    Monarch,
    Rose,
    Swallowtail,
    White,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FlyPlane {
    P2Far,
    P3Sharp,
}

/// Positioning coordinate space for one butterfly in `SkyFrame`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FlyCoord {
    /// Offset in points from the Iris anchor `(x_i, plate_h)` (used for P3 perches & orbits).
    FromIris,
    /// Offset in points horizontally from `x_i`, vertically normalized by `plate_h` (`y = plate_h + pos_y * plate_h`).
    FromIrisRelY,
    /// Column-relative band (`x = col_x + pos_x * col_w`, `y = plate_h + pos_y` in pt).
    ColumnBand,
}

#[derive(Clone, Copy, Debug)]
pub struct FlyPose {
    pub active: bool,
    pub species: FlySpecies,
    pub plane: FlyPlane,
    pub coord: FlyCoord,
    pub pos_x: f32,
    pub pos_y: f32,
    /// Heading bucket `0..8` (45° steps around 360°; 0 = upright/north).
    pub heading_idx: usize,
    /// Wing flap frame `0..6` (`0` = fully open, `5` = tucked/closed).
    pub flap_idx: usize,
    pub alpha: f32,
    /// Perched with wings folded closed (rain shelter / returning wait).
    pub wings_closed: bool,
}

impl FlyPose {
    pub const INACTIVE: Self = Self {
        active: false,
        species: FlySpecies::White,
        plane: FlyPlane::P2Far,
        coord: FlyCoord::FromIris,
        pos_x: 0.0,
        pos_y: 0.0,
        heading_idx: 0,
        flap_idx: 0,
        alpha: 0.0,
        wings_closed: false,
    };
}

/// Complete diorama facts derived from `Progress(state.facts)` + live interaction signals.
#[derive(Clone, Copy, Debug)]
pub struct SkyFacts {
    pub station: SkyStation,
    pub prev_station: Option<SkyStation>,
    pub download_frac: f32,
    pub granted: bool,
    pub stuck: bool,
    pub returning: bool,
    pub loading_failed: bool,
    pub tried: bool,
    /// True while pointer hovers `Start setup` on Welcome (anticipation: petals loosen 0 -> 0.15).
    pub hover_start_cta: bool,
    pub hover_cta_elapsed: f64,
    /// Highest `iris_open` reached in this session so bloom NEVER shrinks backward mid-session.
    pub session_max_open: f32,
}

#[cfg(test)]
impl SkyFacts {
    pub fn rest_for(station: SkyStation) -> Self {
        Self {
            station,
            prev_station: None,
            download_frac: if station == SkyStation::Downloading { 0.37 } else { 0.0 },
            granted: false,
            stuck: false,
            returning: false,
            loading_failed: false,
            tried: station == SkyStation::Done,
            hover_start_cta: false,
            hover_cta_elapsed: 10.0,
            session_max_open: 0.0,
        }
    }
}

/// Pure sampled diorama state for all 5 depth planes on the Living Plate.
#[derive(Clone, Copy, Debug)]
pub struct SkyFrame {
    /// `0.0` = sun centre on hill crest, `1.0` = zenith (Done ripple centre).
    pub sun_rise: f32,
    /// Act beam strength `0..1` before ambient 13s breathing.
    pub beams: f32,
    /// True on Welcome: beams fan up-right from the low rising sun.
    pub beams_rising: bool,
    /// `0..1` rain streaks opacity.
    pub rain: f32,
    /// `0..1` Bayer rain cloud opacity (0.5 foreshadow on Model, 1.0 full on Download).
    pub rain_cloud_alpha: f32,
    /// Horizontal offset in points for the rain cloud (drifts off-left on Loading).
    pub rain_cloud_x: f32,
    /// Direct bloom openness `0..1` driving `RigClock.bloom_open`.
    pub iris_open: f32,
    /// Pride scale pop (`1.0` normally, `1.06` spring peak on Done at 70ms).
    pub iris_pride_scale: f32,
    /// Up to 5 simultaneous butterflies across P2 / P3 / P4.
    pub flies: [FlyPose; 5],
    /// Elapsed seconds since grant 5-petal burst started (`None` when inactive).
    pub petals_burst: Option<f64>,
    /// One-shot per-plane vertical "dolly exhale" breath in points (`[P0, P1, P2, P3, P4]`).
    pub dolly: [f32; 5],
}

/// Rest-pose `(sun_rise, beams, beams_rising, rain, rain_cloud_alpha, iris_open)` per station.
fn rest_sky_base(f: &SkyFacts) -> (f32, f32, bool, f32, f32, f32) {
    match f.station {
        SkyStation::Hello => (0.15, 0.35, true, 0.0, 0.0, 0.0),
        SkyStation::Allow => {
            if f.returning {
                (0.35, 0.25, false, 0.0, 0.0, 0.70)
            } else {
                (0.35, 0.45, false, 0.0, 0.0, 0.0)
            }
        }
        SkyStation::Model => (0.50, 0.50, false, 0.0, 0.50, 0.70),
        SkyStation::Downloading => {
            let open = (0.70 + 0.25 * f.download_frac.clamp(0.0, 1.0)).clamp(0.70, 0.95);
            (0.50, 0.15, false, 1.0, 1.0, open)
        }
        SkyStation::Loading => {
            let sun = if f.loading_failed { 0.50 } else { 0.75 };
            let beams = if f.loading_failed { 0.35 } else { 0.70 };
            (sun, beams, false, 0.0, 0.0, 0.95)
        }
        SkyStation::TryIt => (0.85, 0.40, false, 0.0, 0.0, 0.95),
        SkyStation::Done => (1.0, 0.75, false, 0.0, 0.0, 1.0),
    }
}

/// Converts a velocity vector `(vx, vy)` into an 8-way heading bucket (`0..8`, 0 = north/up, clockwise).
pub fn heading_bucket(vx: f32, vy: f32) -> usize {
    if vx.hypot(vy) < 1e-4 {
        return 0;
    }
    // angle 0 = up (-y), clockwise positive
    let deg = vx.atan2(-vy).to_degrees().rem_euclid(360.0);
    (((deg + 22.5) / 45.0).floor() as usize) % 8
}

/// Discrete 6-frame wing flap index (`0` = wide open, `4` = nearly shut; `5` reserved for folded perch).
fn flap_frame(t: f64, period_ms: f64, phase: f64, rest: bool) -> usize {
    if rest {
        return 0;
    }
    let u = ((t * 1000.0 + phase * period_ms) / period_ms).rem_euclid(1.0);
    let tri = 1.0 - (2.0 * u - 1.0).abs(); // 0 -> 1 -> 0
    (tri * 4.49).floor().clamp(0.0, 4.0) as usize
}

/// Pure, scrubbable, reversible Meadow Plate sampler covering every act, grant beat, and edge state
/// in `/tmp/iris-sky-diorama-spec.md` §2.5.
/// - `act_elapsed`: seconds since entering `facts.station`.
/// - `sub_elapsed`: seconds since grant trigger (on Allow), pause/resume toggle, or fixed trigger.
/// - `live_t`: continuous ambient clock (ignored when `rest == true`).
pub fn sky(facts: &SkyFacts, act_elapsed: f64, sub_elapsed: Option<f64>, live_t: f64, rest: bool) -> SkyFrame {
    let (target_sun, target_beams, beams_rising, target_rain, target_rc_alpha, mut base_open) = rest_sky_base(facts);

    // Enforce session monotonicity: iris_open never decreases within a session (Returning starts at 0.70).
    if !facts.returning && facts.station != SkyStation::Hello {
        base_open = base_open.max(facts.session_max_open);
    }

    let t = act_elapsed.max(0.0);
    let t_ms = t * 1000.0;

    // 1. Sun rise & beam transitions via PLATE_SPRING from previous station.
    let (prev_sun, prev_beams) = match facts.prev_station {
        Some(prev) if prev != facts.station => {
            let mut pf = *facts;
            pf.station = prev;
            let (ps, pb, _, _, _, _) = rest_sky_base(&pf);
            (ps, pb)
        }
        _ => (target_sun, target_beams),
    };
    let plate_s = if rest {
        1.0
    } else {
        spring_at(t_ms, 0.0, PLATE_SPRING).clamp(0.0, 1.06) as f32
    };
    let mut sun_rise = (prev_sun + (target_sun - prev_sun) * plate_s).clamp(0.0, 1.04);
    let mut beams = (prev_beams + (target_beams - prev_beams) * plate_s).clamp(0.0, 1.0);

    // Welcome beam fade-in (290ms -> +900ms ease-out).
    if !rest && facts.station == SkyStation::Hello {
        let bf = ease_out_at(t_ms, 290.0, 900.0) as f32;
        beams = target_beams * bf;
    }

    // 2. Rain & rain cloud choreography.
    let mut rain = target_rain;
    let mut rain_cloud_alpha = target_rc_alpha;
    let mut rain_cloud_x = 0.0f32;
    if !rest {
        match facts.station {
            SkyStation::Model => {
                // 180ms: rain cloud fades in to 0.50 foreshadowing.
                rain_cloud_alpha = 0.50 * ease_out_at(t_ms, 180.0, 420.0) as f32;
            }
            SkyStation::Downloading => {
                // 0..600ms: cloud swells to full; 120ms: rain streaks 0 -> 1.
                rain_cloud_alpha = (0.50 + 0.50 * ease_out_at(t_ms, 0.0, 600.0) as f32).clamp(0.0, 1.0);
                rain = ease_out_at(t_ms, 120.0, 380.0) as f32;
            }
            SkyStation::Loading => {
                if !facts.loading_failed {
                    // 0..500ms rain stops; 0..2400ms rain cloud drifts off left; 250ms sun & beams lift.
                    let came_from_dl = facts.prev_station == Some(SkyStation::Downloading);
                    if came_from_dl {
                        rain = (1.0 - ease_out_at(t_ms, 0.0, 500.0)) as f32;
                        let drift = curve::ease_in_out((t / 2.4).clamp(0.0, 1.0)) as f32;
                        rain_cloud_alpha = (1.0 - drift).clamp(0.0, 1.0);
                        rain_cloud_x = -drift * 420.0;
                    }
                    let lift = ease_out_at(t_ms, 250.0, 620.0) as f32;
                    sun_rise = 0.50 + (0.75 - 0.50) * lift;
                    beams = 0.15 + (0.70 - 0.15) * lift;
                }
            }
            _ => {}
        }
    }

    // 3. Iris bloom openness + CTA hover anticipation + Grant bloom + Done pride spring.
    let mut iris_open = base_open;
    let mut iris_pride_scale = 1.0f32;
    let mut petals_burst: Option<f64> = None;
    let mut dolly = [0.0f32; 5];

    if facts.station == SkyStation::Hello && !rest {
        // Hovering `Start setup` loosens petal tips 0 -> 0.15 via SWITCH_SPRING, back on leave!
        let s = spring_at(facts.hover_cta_elapsed * 1000.0, 0.0, SWITCH_SPRING).clamp(0.0, 1.0) as f32;
        iris_open = if facts.hover_start_cta {
            0.15 * s
        } else {
            0.15 * (1.0 - s)
        };
    }

    if facts.station == SkyStation::Loading && !rest && facts.prev_station == Some(SkyStation::Model) {
        // Model already on disk (skipped download): spring 0.70 -> 0.95 smoothly.
        let s = spring_at(t_ms, 60.0, SpringCfg { visual_duration: 0.48, bounce: 0.16 }).clamp(0.0, 1.0) as f32;
        iris_open = 0.70 + 0.25 * s;
    }

    if facts.station == SkyStation::Done && !rest {
        // 70ms: 1.06 pride scale spring peak!
        let dt = (t - 0.07).max(0.0);
        if dt > 0.0 && dt < 0.7 {
            iris_pride_scale = 1.0 + 0.06 * curve::bump(dt, 0.46) as f32;
        }
    }

    // ★ GRANT choreography on Allow!
    let grant_ge = if facts.station == SkyStation::Allow && facts.granted {
        sub_elapsed
    } else {
        None
    };
    if let Some(ge) = grant_ge {
        let gm = ge * 1000.0;
        if rest {
            // Reduce Motion grant cut: jump cleanly to Model rest pose!
            sun_rise = 0.50;
            beams = 0.50;
            iris_open = 0.70;
        } else {
            let start_open = if facts.returning { 0.70 } else { 0.0 };
            let open_s = spring_at(gm, 60.0, SpringCfg { visual_duration: 0.52, bounce: 0.18 }).clamp(0.0, 1.04) as f32;
            iris_open = (start_open + (0.70 - start_open) * open_s).clamp(0.0, 0.76);
            // 60ms beams 0.45 -> 0.85 surge (300ms), settle to 0.60 by 1200ms
            let surge_up = ease_out_at(gm, 60.0, 300.0) as f32;
            let settle = ease_out_at(gm, 360.0, 840.0) as f32;
            beams = 0.45 + 0.40 * surge_up - 0.25 * settle;
            // 120ms: 5-petal burst!
            if gm >= 120.0 && gm < 1600.0 {
                petals_burst = Some((gm - 120.0) / 1000.0);
            }
            // 200ms: DOLLY "exhale" (P1 -1pt, P2 +1.5pt, P4 -4pt y, spring back over 700ms)
            if gm >= 200.0 && gm < 950.0 {
                let d_env = curve::bump((gm - 200.0) / 1000.0, 0.70) as f32;
                dolly = [0.0, -1.0 * d_env, 1.5 * d_env, 0.0, -4.0 * d_env];
            }
        }
    }

    // 4. Per-act butterfly choreography (§2.3 & §2.5).
    let mut flies = [FlyPose::INACTIVE; 5];
    let lt = if rest { 0.0 } else { live_t };
    let two_pi = std::f64::consts::TAU;

    match facts.station {
        SkyStation::Hello => {
            // Far white butterfly: distant peek at (-210, -0.62P); graceful gliding wave every 9.5s live.
            let (px, py, vx, vy, alpha) = if rest {
                (-210.0, -0.62, 1.0, -0.2, 0.85)
            } else {
                let ph = (lt / 9.5).rem_euclid(1.0);
                let u = (ph * two_pi).sin();
                let x = -210.0 + (u * 58.0) as f32;
                let y = -0.62 - (ph * two_pi * 2.0).sin() as f32 * 0.10;
                let dx = (ph * two_pi).cos() as f32;
                let dy = -(ph * two_pi * 2.0).cos() as f32 * 0.35;
                (x, y, dx, dy, 0.85)
            };
            flies[0] = FlyPose {
                active: true,
                species: FlySpecies::White,
                plane: FlyPlane::P2Far,
                coord: FlyCoord::FromIrisRelY,
                pos_x: px,
                pos_y: py,
                heading_idx: if rest { 1 } else { heading_bucket(vx, vy) },
                flap_idx: flap_frame(lt, 200.0, 0.1, rest),
                alpha,
                wings_closed: false,
            };
        }
        SkyStation::Allow => {
            if let Some(ge) = grant_ge {
                let gm = ge * 1000.0;
                if rest {
                    // Cut to Model rest pose under Reduce Motion
                    flies[0] = FlyPose {
                        active: true,
                        species: FlySpecies::Monarch,
                        plane: FlyPlane::P3Sharp,
                        coord: FlyCoord::FromIris,
                        pos_x: 14.0,
                        pos_y: -86.0,
                        heading_idx: 7,
                        flap_idx: 0,
                        alpha: 1.0,
                        wings_closed: false,
                    };
                } else {
                    // White startles off (340-700ms) to far edge (unless returning, which had monarch).
                    if !facts.returning && gm < 740.0 {
                        let flee = ease_out_at(gm, 340.0, 360.0) as f32;
                        flies[1] = FlyPose {
                            active: true,
                            species: FlySpecies::White,
                            plane: FlyPlane::P2Far,
                            coord: FlyCoord::FromIrisRelY,
                            pos_x: -46.0 - flee * 220.0,
                            pos_y: -0.55 - flee * 0.28,
                            heading_idx: 6,
                            flap_idx: flap_frame(lt, 150.0, 0.2, false),
                            alpha: (1.0 - flee).clamp(0.0, 1.0),
                            wings_closed: false,
                        };
                    }
                    // Monarch arrives at 340ms on quadratic Bézier, lands at (+14, -86) by 900ms!
                    if gm >= 340.0 || facts.returning {
                        let u = if facts.returning {
                            ease_out_at(gm, 200.0, 480.0) as f32
                        } else {
                            ease_out_at(gm, 340.0, 560.0) as f32
                        };
                        let (sx, sy) = if facts.returning { (-18.0, -40.0) } else { (140.0, -165.0) };
                        let (cx, cy) = if facts.returning { (22.0, -98.0) } else { (72.0, -135.0) };
                        let (ex, ey) = (14.0, -86.0);
                        let v = 1.0 - u;
                        let mx = v * v * sx + 2.0 * v * u * cx + u * u * ex;
                        let my = v * v * sy + 2.0 * v * u * cy + u * u * ey;
                        let vx = 2.0 * v * (cx - sx) + 2.0 * u * (ex - cx);
                        let vy = 2.0 * v * (cy - sy) + 2.0 * u * (ey - cy);
                        flies[0] = FlyPose {
                            active: true,
                            species: FlySpecies::Monarch,
                            plane: FlyPlane::P3Sharp,
                            coord: FlyCoord::FromIris,
                            pos_x: mx,
                            pos_y: my,
                            heading_idx: if u > 0.96 { 7 } else { heading_bucket(vx, vy) },
                            flap_idx: if u > 0.96 { 0 } else { flap_frame(lt, 200.0, 0.0, false) },
                            alpha: (u * 3.0).clamp(0.0, 1.0),
                            wings_closed: false,
                        };
                    }
                }
            } else if facts.returning {
                // Returning: monarch perched on leaf, wings closed and waiting.
                flies[0] = FlyPose {
                    active: true,
                    species: FlySpecies::Monarch,
                    plane: FlyPlane::P3Sharp,
                    coord: FlyCoord::FromIris,
                    pos_x: -18.0,
                    pos_y: -40.0,
                    heading_idx: 1,
                    flap_idx: 5,
                    alpha: 1.0,
                    wings_closed: true,
                };
            } else if facts.stuck {
                // Stuck: white butterfly holds STILL on the bud (nothing celebrates until trust lands!).
                flies[0] = FlyPose {
                    active: true,
                    species: FlySpecies::White,
                    plane: FlyPlane::P2Far,
                    coord: FlyCoord::FromIris,
                    pos_x: -12.0,
                    pos_y: -62.0,
                    heading_idx: 1,
                    flap_idx: 0,
                    alpha: 0.92,
                    wings_closed: false,
                };
            } else {
                // Curious white circling bud smoothly every 8.0s at r = 46pt (rest at (-46, -0.55P)).
                let (px, py, h_idx) = if rest {
                    (-46.0, -0.55, 1)
                } else {
                    let intro = ease_out_at(t_ms, 205.0, 480.0) as f32;
                    let ang = lt * two_pi / 8.0;
                    let x = (-46.0 * ang.cos() as f32) * intro + -95.0 * (1.0 - intro);
                    let y = -0.55 + (ang.sin() as f32) * 0.13;
                    let vx = (46.0 * ang.sin()) as f32;
                    let vy = (18.0 * ang.cos()) as f32;
                    (x, y, heading_bucket(vx, vy))
                };
                flies[0] = FlyPose {
                    active: true,
                    species: FlySpecies::White,
                    plane: FlyPlane::P2Far,
                    coord: FlyCoord::FromIrisRelY,
                    pos_x: px,
                    pos_y: py,
                    heading_idx: h_idx,
                    flap_idx: flap_frame(lt, 195.0, 0.3, rest),
                    alpha: 0.90,
                    wings_closed: false,
                };
            }
        }
        SkyStation::Model => {
            // Orange Monarch gently hovers & bobs in open sky upper-left of bloom with lively wing beats;
            // far white loops smoothly across upper-mid open sky.
            let (mx, my, mh) = if rest {
                (-64.0, -102.0, 1)
            } else {
                let a = lt * two_pi / 7.5;
                let b = lt * two_pi / 4.2;
                let x = -64.0 + (a.sin() * 18.0) as f32;
                let y = -102.0 + (b.cos() * 10.0) as f32;
                let vx = (a.cos() * 18.0) as f32;
                let vy = (-b.sin() * 10.0) as f32;
                (x, y, heading_bucket(vx, vy))
            };
            flies[0] = FlyPose {
                active: true,
                species: FlySpecies::Monarch,
                plane: FlyPlane::P3Sharp,
                coord: FlyCoord::FromIris,
                pos_x: mx,
                pos_y: my,
                heading_idx: mh,
                flap_idx: flap_frame(lt, 210.0, 0.15, rest),
                alpha: 1.0,
                wings_closed: false,
            };
            let (wx, wy, wh) = if rest {
                (-236.0, -0.58, 1)
            } else {
                let ang = lt * two_pi / 9.5;
                (-236.0 + (ang.cos() * 36.0) as f32, -0.58 + (ang.sin() * 0.11) as f32, heading_bucket((-ang.sin()) as f32, ang.cos() as f32))
            };
            flies[1] = FlyPose {
                active: true,
                species: FlySpecies::White,
                plane: FlyPlane::P2Far,
                coord: FlyCoord::FromIrisRelY,
                pos_x: wx,
                pos_y: wy,
                heading_idx: wh,
                flap_idx: flap_frame(lt, 195.0, 0.5, rest),
                alpha: 0.82,
                wings_closed: false,
            };
        }
        SkyStation::Downloading => {
            // Orange Monarch flutters playfully in open sky left of Iris while rain falls (clear of bloom at all widths!).
            let (mx, my, mh) = if rest {
                (-82.0, -96.0, 1)
            } else {
                let a = lt * two_pi / 6.8;
                let b = lt * two_pi / 3.9;
                let x = -82.0 + (a.sin() * 20.0) as f32;
                let y = -96.0 + (b.cos() * 11.0) as f32;
                let vx = (a.cos() * 20.0) as f32;
                let vy = (-b.sin() * 11.0) as f32;
                (x, y, heading_bucket(vx, vy))
            };
            flies[0] = FlyPose {
                active: true,
                species: FlySpecies::Monarch,
                plane: FlyPlane::P3Sharp,
                coord: FlyCoord::FromIris,
                pos_x: mx,
                pos_y: my,
                heading_idx: mh,
                flap_idx: flap_frame(lt, 195.0, 0.0, rest),
                alpha: 1.0,
                wings_closed: false,
            };
        }
        SkyStation::Loading => {
            // Rain stops: monarch dances smoothly right of bloom (+68, -118); rose arrives & glides left (-84, -96)!
            let m_out = if rest { 1.0 } else { ease_out_at(t_ms, 260.0, 520.0) as f32 };
            let (mx, my, mh) = if rest {
                (68.0, -118.0, 7)
            } else {
                let ang = lt * two_pi / 7.2;
                let x = -56.0 + (68.0 - (-56.0)) * m_out + (ang.sin() * 18.0) as f32 * m_out;
                let y = -88.0 + (-118.0 - (-88.0)) * m_out + (ang.cos() * 11.0) as f32 * m_out;
                let vx = (ang.cos() * 18.0) as f32 + (1.0 - m_out) * 80.0;
                let vy = (-ang.sin() * 11.0) as f32;
                (x, y, heading_bucket(vx, vy))
            };
            flies[0] = FlyPose {
                active: true,
                species: FlySpecies::Monarch,
                plane: FlyPlane::P3Sharp,
                coord: FlyCoord::FromIris,
                pos_x: mx,
                pos_y: my,
                heading_idx: mh,
                flap_idx: flap_frame(lt, 190.0, 0.1, rest),
                alpha: 1.0,
                wings_closed: false,
            };
            if !facts.loading_failed {
                let r_in = if rest { 1.0 } else { ease_out_at(t_ms, 420.0, 620.0) as f32 };
                if r_in > 0.01 {
                    let ang = lt * two_pi / 6.4;
                    let rx = -84.0 + (1.0 - r_in) * 160.0 + if rest { 0.0 } else { (ang.cos() * 18.0) as f32 };
                    let ry = -96.0 - (1.0 - r_in) * 56.0 + if rest { 0.0 } else { (ang.sin() * 11.0) as f32 };
                    flies[1] = FlyPose {
                        active: true,
                        species: FlySpecies::Rose,
                        plane: FlyPlane::P3Sharp,
                        coord: FlyCoord::FromIris,
                        pos_x: rx,
                        pos_y: ry,
                        heading_idx: if rest { 1 } else { heading_bucket((-ang.sin()) as f32, ang.cos() as f32) },
                        flap_idx: flap_frame(lt, 180.0, 0.4, rest),
                        alpha: r_in,
                        wings_closed: false,
                    };
                }
            }
        }
        SkyStation::TryIt => {
            // Escort: monarch and rose glide gracefully along the low sky band with lively wing beats!
            let m_bob = if rest { 0.0 } else { ((lt * two_pi / 5.4).sin() * 12.0) as f32 };
            let m_dx = if rest { 0.0 } else { ((lt * two_pi / 8.5).cos() * 0.06) as f32 };
            let m_vx = if rest { 1.0 } else { -((lt * two_pi / 8.5).sin()) as f32 };
            let m_vy = if rest { 0.0 } else { ((lt * two_pi / 5.4).cos()) as f32 * 0.6 };
            flies[0] = FlyPose {
                active: true,
                species: FlySpecies::Monarch,
                plane: FlyPlane::P3Sharp,
                coord: FlyCoord::ColumnBand,
                pos_x: 0.54 + m_dx,
                pos_y: -40.0 + m_bob,
                heading_idx: if rest { 2 } else { heading_bucket(m_vx, m_vy) },
                flap_idx: flap_frame(lt, 195.0, 0.2, rest),
                alpha: 1.0,
                wings_closed: false,
            };
            let r_bob = if rest { 0.0 } else { ((lt * two_pi / 4.6 + 1.2).sin() * 12.0) as f32 };
            let r_dx = if rest { 0.0 } else { ((lt * two_pi / 7.0).sin() * 0.06) as f32 };
            let r_vx = if rest { -1.0 } else { ((lt * two_pi / 7.0).cos()) as f32 };
            let r_vy = if rest { 0.0 } else { ((lt * two_pi / 4.6 + 1.2).cos()) as f32 * 0.6 };
            flies[1] = FlyPose {
                active: true,
                species: FlySpecies::Rose,
                plane: FlyPlane::P3Sharp,
                coord: FlyCoord::ColumnBand,
                pos_x: 0.72 + r_dx,
                pos_y: -30.0 + r_bob,
                heading_idx: if rest { 6 } else { heading_bucket(r_vx, r_vy) },
                flap_idx: flap_frame(lt, 175.0, 0.6, rest),
                alpha: 1.0,
                wings_closed: false,
            };
            // ★ FIXED beat: swallowtail + white enter from right edge at 140ms!
            if facts.tried {
                let ft = sub_elapsed.unwrap_or(1.0) * 1000.0;
                let arrive = if rest { 1.0 } else { ease_out_at(ft, 140.0, 520.0) as f32 };
                if arrive > 0.01 {
                    flies[2] = FlyPose {
                        active: true,
                        species: FlySpecies::Swallowtail,
                        plane: FlyPlane::P3Sharp,
                        coord: FlyCoord::ColumnBand,
                        pos_x: 0.84 + (1.0 - arrive) * 0.20,
                        pos_y: -44.0,
                        heading_idx: 6,
                        flap_idx: flap_frame(lt, 210.0, 0.0, rest),
                        alpha: arrive,
                        wings_closed: false,
                    };
                    flies[3] = FlyPose {
                        active: true,
                        species: FlySpecies::White,
                        plane: FlyPlane::P3Sharp,
                        coord: FlyCoord::ColumnBand,
                        pos_x: 0.64 + (1.0 - arrive) * 0.28,
                        pos_y: -48.0,
                        heading_idx: 7,
                        flap_idx: flap_frame(lt, 230.0, 0.5, rest),
                        alpha: arrive,
                        wings_closed: false,
                    };
                }
            }
        }
        SkyStation::Done => {
            // No sky butterflies of its own: the Done flock (`FLOCK`, drawn by `setup::act_done`)
            // lifts off from the sky round the bloom and flies to the menu bar flower, so the
            // garden's butterflies are the ones you watch leave (one flock, never two).
        }
    }

    SkyFrame {
        sun_rise,
        beams,
        beams_rising,
        rain,
        rain_cloud_alpha,
        rain_cloud_x,
        iris_open: iris_open.clamp(0.0, 1.0),
        iris_pride_scale,
        flies,
        petals_burst,
        dolly,
    }
}

/// Soumya-inspired tactile torn-paper peel reveal across the Living Plate on act transition / replay.
/// Completely inactive (`progress >= 1.0`) at rest and under Reduce Motion / `--snap`.
#[derive(Clone, Copy, Debug)]
pub struct PeelFrame {
    pub active: bool,
    /// `0.0` (peel starts at top-left) .. `1.0` (completely peeled off bottom-right).
    pub progress: f32,
    /// Width of the curled paper slip lip in points (swells early, tapers cleanly to 0 at exit).
    pub curl_width: f32,
    pub shadow_alpha: f32,
}

pub const PEEL_DURATION_SECS: f64 = 0.46;

pub fn peel(act_elapsed: f64, has_prev_station: bool, rest: bool) -> PeelFrame {
    if rest || !has_prev_station || act_elapsed < 0.0 || act_elapsed >= PEEL_DURATION_SECS {
        return PeelFrame { active: false, progress: 1.0, curl_width: 0.0, shadow_alpha: 0.0 };
    }
    let u = (act_elapsed / PEEL_DURATION_SECS).clamp(0.0, 1.0);
    let p = curve::ease_out(u) as f32;
    let envelope = (u * std::f64::consts::PI).sin() as f32;
    PeelFrame {
        active: true,
        progress: p,
        curl_width: 24.0 * (0.35 + 0.65 * envelope),
        shadow_alpha: 0.22 * envelope,
    }
}

// MARK: - Error Band: the paper tears open (every onboarding step's problem)
//
/* ─────────────────────────────────────────────────────────
 * THE TEAR — ERROR BAND STORYBOARD
 *
 * The rose sheet was always there, under the page, printed and
 * finished. A strip of the page is torn off across it.
 *
 *    0ms   the page makes room: everything below slides down as one,
 *          blank paper where the strip is (critically damped, ~275ms)
 *   40ms   the strip rips off left → right. Its loose end has folded
 *          over and trails ahead of the rip, longer as more comes off;
 *          behind it, two torn edges and what was printed on the rose
 *          sheet, uncovered in the order it's read
 *   90ms   the Shy Bud sticker, just cleared, settles: 1.07 → 1.0, −4° → 0°
 *  250ms   step 3 only: red dry brush pulls left → right over the keys
 * ~480ms   the strip is off the right edge and gone
 *
 *  close   paper doesn't un-tear: the two torn edges slide together over
 *          the sheet (settled in ~200ms), the ink fading with them
 *  turn    either way, from wherever it is and at the speed it has; a
 *          strip half off stays half off, and goes on from there
 *  other   a different problem while it's open: nothing is torn again, the
 *          words re-ink and the lip glides to the new height
 * ───────────────────────────────────────────────────────── */

pub const TEAR_OPEN_SPRING: SpringCfg = SpringCfg { visual_duration: 0.26, bounce: 0.0 };
pub const TEAR_CLOSE_SPRING: SpringCfg = SpringCfg { visual_duration: 0.19, bounce: 0.0 };
pub const BAND_INK_SPRING: SpringCfg = SpringCfg { visual_duration: 0.20, bounce: 0.0 };
/// Slow to start, as paper is until it gives, and off the page before it would slow down again.
pub const RIP_SPRING: SpringCfg = SpringCfg { visual_duration: 0.72, bounce: 0.0 };
/// How far along its spring the strip is when it's off the page.
const RIP_GONE: f64 = 0.86;
/// The only part allowed to give a little: a sticker under a thumb, about 5% of its small travel.
pub const STICKER_SPRING: SpringCfg = SpringCfg { visual_duration: 0.28, bounce: 0.30 };
pub const STRIKE_SPRING: SpringCfg = SpringCfg { visual_duration: 0.24, bounce: 0.0 };

/// How much bigger, and how far turned (degrees), the sticker is just before it's pressed on.
pub const STICKER_LIFT: f32 = 0.07;
pub const STICKER_TURN_DEG: f32 = -4.0;

/// `a` at 0, `b` at 1, and exactly those values at the ends, so a settled band lays out as if it
/// had never moved.
#[inline]
pub fn mix(a: f32, b: f32, k: f32) -> f32 {
    if k <= 0.0 {
        a
    } else if k >= 1.0 {
        b
    } else {
        a + (b - a) * k
    }
}

/// 0 before `from`, 1 after `to`, smooth between.
#[inline]
pub fn ramp(from: f32, to: f32, x: f32) -> f32 {
    let u = ((x - from) / (to - from).max(1e-5)).clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

/// The band at one moment. `open` is how much of its height shows (0..1, never past either end).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BandFrame {
    pub open: f32,
    /// How much of the strip over the sheet is torn off, left to right (1: all of it, and gone).
    pub rip: f32,
    /// Lead, sentence and buttons, and the strike's own opacity.
    pub ink: f32,
    /// The sticker's landing: 0 held above the sheet, 1 pressed on (a hair past 1 on the way).
    pub land: f32,
    /// How much of the red strike is painted, left to right.
    pub strike: f32,
    /// From the problem said before to this one (1 when there was none).
    pub swap: f32,
}

impl BandFrame {
    /// Open and still: every snapshot, and Reduce Motion.
    pub const SHOWN: Self = Self { open: 1.0, rip: 1.0, ink: 1.0, land: 1.0, strike: 1.0, swap: 1.0 };
    pub const HIDDEN: Self = Self { open: 0.0, rip: 0.0, ink: 0.0, land: 0.0, strike: 0.0, swap: 1.0 };

    /// The torn lips show the moment there's any opening, and are gone when there's none.
    pub fn lips(&self) -> f32 {
        ramp(0.0, 0.08, self.open)
    }
    pub fn sticker_scale(&self) -> f32 {
        1.0 + (1.0 - self.land) * STICKER_LIFT
    }
    pub fn sticker_turn(&self) -> f32 {
        (1.0 - self.land) * STICKER_TURN_DEG
    }
    /// The sticker was under the strip all along: it's solid from the moment it's uncovered.
    pub fn sticker_shows(&self) -> f32 {
        ramp(0.0, 0.5, self.ink)
    }
    /// The words of a problem that took another's place ink in again; the rest of the band stays.
    pub fn words(&self) -> f32 {
        self.ink.min(ramp(0.1, 0.9, self.swap))
    }
    /// What the page shows only without the band is gone before what it shows only with it comes:
    /// two versions of the same words are never legible on top of each other.
    pub fn page_before(&self) -> f32 {
        1.0 - ramp(0.0, 0.45, self.open)
    }
    pub fn page_after(&self) -> f32 {
        ramp(0.45, 0.95, self.open)
    }
}

/// One value on a damped spring that can be sent somewhere else at any moment and carries on from
/// where it is, at the speed it has.
#[derive(Clone, Copy, Debug)]
struct Glide {
    from: f64,
    speed: f64,
    to: f64,
    at: f64,
    cfg: SpringCfg,
}

impl Glide {
    fn still(at: f64) -> Glide {
        Glide { from: at, speed: 0.0, to: at, at: 0.0, cfg: TEAR_OPEN_SPRING }
    }

    /// `(value, speed)` at `now`.
    fn at(&self, now: f64) -> (f64, f64) {
        let t = now - self.at;
        let e0 = self.from - self.to;
        if t <= 0.0 {
            return (self.from, self.speed);
        }
        let omega = std::f64::consts::TAU / self.cfg.visual_duration.max(1e-3);
        let zeta = (1.0 - self.cfg.bounce).clamp(0.05, 1.0);
        let (e, v) = if zeta >= 0.9999 {
            let decay = (-omega * t).exp();
            let c = self.speed + omega * e0;
            (decay * (e0 + c * t), decay * (self.speed - omega * c * t))
        } else {
            let wd = omega * (1.0 - zeta * zeta).sqrt();
            let decay = (-zeta * omega * t).exp();
            let (sin, cos) = (wd * t).sin_cos();
            let b = (self.speed + zeta * omega * e0) / wd;
            (
                decay * (e0 * cos + b * sin),
                decay * (self.speed * cos - (zeta * omega * self.speed + omega * omega * e0) / wd * sin),
            )
        };
        // Under a third of a pixel on a 100 pt band, and slower than anyone can see: there.
        if e.abs() < 0.0015 && v.abs() < 0.05 { (self.to, 0.0) } else { (self.to + e, v) }
    }

    fn settled(&self, now: f64) -> bool {
        self.at(now) == (self.to, 0.0)
    }

    fn send(&mut self, to: f64, now: f64, cfg: SpringCfg) {
        let (from, speed) = self.at(now);
        *self = Glide { from, speed, to, at: now, cfg };
    }

    /// The same after `wait` ms, when it's lying still; at once when it's already on its way.
    fn send_after(&mut self, wait_ms: f64, to: f64, now: f64, cfg: SpringCfg) {
        let (from, speed) = self.at(now);
        let wait = if from.abs() < 1e-3 && speed.abs() < 1e-3 { wait_ms / 1000.0 } else { 0.0 };
        *self = Glide { from, speed, to, at: now + wait, cfg };
    }
}

/// What the band shows now, for whoever draws it.
#[derive(Clone, Debug)]
pub struct BandNow<C> {
    pub says: C,
    /// What it said just before, while the lip glides from that height to this one.
    pub before: Option<C>,
    pub frame: BandFrame,
    /// False once the problem is over and the paper is closing: nothing on it can be pressed or
    /// is read out any more.
    pub alive: bool,
}

impl<C> BandNow<C> {
    /// Open and still.
    pub fn shown(says: C) -> Self {
        BandNow { says, before: None, frame: BandFrame::SHOWN, alive: true }
    }
}

/// Identity check for whether two band messages are the *same* underlying problem (so a free-space
/// figure ticking `3.1 → 3.2 GB` updates the sentence cleanly in place instead of triggering a swap).
pub trait SameProblem {
    fn same_problem(&self, other: &Self) -> bool;
}

impl SameProblem for &'static str {
    fn same_problem(&self, other: &Self) -> bool {
        self == other
    }
}

/// Opens and closes the band for a live window, keeping the last problem's words until the paper
/// has closed over them. `now` is any clock in seconds.
#[derive(Debug)]
pub struct Band<C> {
    said: Option<C>,
    before: Option<C>,
    alive: bool,
    /// Nothing asked yet: a window that opens on a problem opens with the band already there.
    fresh: bool,
    /// Shut, with the pictures being printed; the clock starts with the next frame, so the first
    /// (slow) print is never the one that eats the start of the movement.
    printing: bool,
    open: Glide,
    rip: Glide,
    ink: Glide,
    land: Glide,
    strike: Glide,
    swap: Glide,
}

impl<C> Default for Band<C> {
    fn default() -> Self {
        let shut = Glide::still(0.0);
        Band { said: None, before: None, alive: false, fresh: true, printing: false, open: shut, rip: shut, ink: shut, land: shut, strike: shut, swap: Glide::still(1.0) }
    }
}

impl<C: Clone + PartialEq + SameProblem> Band<C> {
    /// Says what's wrong now (`None`: nothing), once a frame. `rest`: Reduce Motion or a check,
    /// where it's simply there or not.
    pub fn say(&mut self, now_wrong: Option<C>, now: f64, rest: bool) {
        if rest || self.fresh {
            self.fresh = false;
            self.printing = false;
            self.alive = now_wrong.is_some();
            let there = Glide::still(if self.alive { 1.0 } else { 0.0 });
            (self.open, self.rip, self.ink, self.land, self.strike) = (there, there, there, there, there);
            self.swap = Glide::still(1.0);
            self.before = None;
            self.said = now_wrong;
            return;
        }
        if self.printing {
            self.printing = false;
            if self.alive {
                self.tear(now);
            }
        }
        match now_wrong {
            Some(c) => {
                let shut = !self.alive && self.shut(now);
                if self.said.as_ref().is_some_and(|s| !s.same_problem(&c)) && !shut {
                    self.before = self.said.take();
                    self.swap = Glide::still(0.0);
                    self.swap.send(1.0, now, TEAR_OPEN_SPRING);
                }
                self.said = Some(c);
                if shut {
                    (self.alive, self.printing) = (true, true);
                    self.before = None;
                    let still = Glide::still(0.0);
                    (self.open, self.rip, self.ink, self.land, self.strike) = (still, still, still, still, still);
                } else if !self.alive {
                    self.alive = true;
                    self.tear(now);
                }
            }
            None if self.alive => {
                self.alive = false;
                self.open.send(0.0, now, TEAR_CLOSE_SPRING);
                self.ink.send(0.0, now, TEAR_CLOSE_SPRING);
                self.land.send(0.0, now, TEAR_CLOSE_SPRING);
                // Paper isn't un-torn: a strip half off stays half off while the page closes.
                self.rip = Glide::still(self.ripped(now) * RIP_GONE);
                // A brush stroke isn't unpainted: what's there fades with the ink.
                self.strike = Glide::still(self.strike.at(now).0);
            }
            None if self.shut(now) => {
                self.said = None;
                self.before = None;
                self.strike = Glide::still(0.0);
            }
            None => {}
        }
        if self.swap.settled(now) {
            self.before = None;
        }
    }

    fn tear(&mut self, now: f64) {
        self.open.send(1.0, now, TEAR_OPEN_SPRING);
        self.rip.send_after(timing::band::RIP, 1.0, now, RIP_SPRING);
        // Everything on the sheet was printed there before the paper came off.
        if self.open.from == 0.0 && self.ink.at(now).0 == 0.0 {
            self.ink = Glide::still(1.0);
        } else {
            self.ink.send(1.0, now, BAND_INK_SPRING);
        }
        self.land.send_after(timing::band::STICKER, 1.0, now, STICKER_SPRING);
        self.strike.send_after(timing::band::STRIKE, 1.0, now, STRIKE_SPRING);
    }

    /// How much of the strip is off, all of it once it has left the page.
    fn ripped(&self, now: f64) -> f64 {
        (self.rip.at(now).0 / RIP_GONE).clamp(0.0, 1.0)
    }

    /// Closed and done, not merely passing through nothing on its way back open.
    fn shut(&self, now: f64) -> bool {
        self.open.to == 0.0 && self.open.settled(now)
    }

    /// What to draw at `now`; nothing once it's shut.
    pub fn now(&self, now: f64) -> Option<BandNow<C>> {
        if !self.alive && self.shut(now) {
            return None;
        }
        let unit = |g: &Glide| g.at(now).0.clamp(0.0, 1.0) as f32;
        Some(BandNow {
            says: self.said.clone()?,
            before: self.before.clone(),
            frame: BandFrame {
                open: unit(&self.open),
                rip: self.ripped(now) as f32,
                ink: unit(&self.ink),
                land: self.land.at(now).0.max(0.0) as f32,
                strike: unit(&self.strike),
                swap: unit(&self.swap),
            },
            alive: self.alive,
        })
    }

    /// Whether the window has to keep drawing for it.
    pub fn moving(&self, now: f64) -> bool {
        self.printing || (self.rip.to == 1.0 && self.ripped(now) < 1.0) || [&self.open, &self.ink, &self.land, &self.strike, &self.swap].iter().any(|g| !g.settled(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icon_goes_along_the_arrow_and_then_into_the_folder() {
        let at = |ms: f64| move_in(Some(ms / 1000.0), false);
        assert_eq!(move_in(None, false), MoveFrame { along: 0.0, down: 0.0, give: 0.0, note: 0.0 });
        assert_eq!(at(0.0).along, 0.0);
        // Never down before it's over the folder, or it would go through the folder's side.
        for ms in 0..1300 {
            let f = at(ms as f64);
            assert!(f.down == 0.0 || f.along == 1.0, "{ms}: {f:?}");
        }
        // It stays in sight, looking out of the folder, with the note beside it, however long the copy takes.
        for ms in [1160.0, 5_000.0, 60_000.0] {
            assert_eq!(at(ms), MoveFrame { along: 1.0, down: PEEKING, give: at(ms).give, note: 1.0 }, "{ms}");
        }
        assert_eq!(at(640.0).note, 0.0, "not before it's in");
        // It has landed and settled well before Iris closes.
        assert!(at(timing::move_in::SETTLED).give.abs() < 1e-6 && timing::move_in::SETTLED < timing::move_in::LEAVE as f64);
        assert_eq!(move_in(Some(0.0), true), MoveFrame { along: 1.0, down: PEEKING, give: 0.0, note: 1.0 });
    }

    #[test]
    fn rest_pose_collapses_all_storyboards_to_exact_endpoints() {
        let w = welcome(0.0, true);
        assert_eq!(w.line1.dy, 0.0);
        assert_eq!(w.line1.reg_alpha, 0.0);
        assert!(w.flower_arrived_age.is_some());

        let f = finale(0.0, true);
        assert_eq!(f.ring_p, 1.0);
        assert_eq!(f.sheet.opacity, 1.0);
    }

    #[test]
    fn welcome_storyboard_markers_are_reversible_and_ordered() {
        let early = welcome(0.15, false);
        assert!(early.flower_arrived_age.is_some());
        assert!(early.line1.reg_alpha > 0.0);

        let mid = welcome(0.45, false);
        assert!(mid.demo.opacity > 0.5);

        let settled = welcome(2.5, false);
        assert_eq!(settled.line1.reg_alpha, 0.0);
        assert_eq!(settled.cta.opacity, 1.0);
    }

    #[test]
    fn finale_ring_triggers_right_as_butterfly_lands() {
        let mid = finale(1.5, false);
        assert_eq!(mid.ring_p, 0.0);

        let landed = finale(3.4, false);
        assert_eq!(landed.ring_p, 1.0);
    }

    fn stage() -> FlockStage {
        FlockStage { w: 960.0, h: 560.0, iris: (790.0, 288.0), flower: (430.0, 350.0), loop_k: 1.0 }
    }

    #[test]
    fn the_monarch_leads_the_flock_and_the_ring_waits_for_it() {
        let lead = &FLOCK[3];
        assert_eq!(lead.species, FlySpecies::Monarch);
        assert_eq!(lead.depart_ms, timing::finale::FLIGHT_START);
        assert_eq!(lead.depart_ms + lead.travel_ms, timing::finale::FLIGHT_END);
        for (i, f) in FLOCK.iter().enumerate() {
            if i != 3 {
                assert!(f.depart_ms + f.travel_ms > timing::finale::FLIGHT_END, "{i} arrives before the monarch");
            }
            // Slow on purpose: nobody darts.
            assert!(f.travel_ms >= 2400.0, "{i} flies too fast");
        }
        assert!(timing::finale::RING_DRAW < timing::finale::FLIGHT_END);
    }

    #[test]
    fn the_flock_has_every_colour_at_every_depth() {
        for plane in [FlockPlane::Back, FlockPlane::Mid, FlockPlane::Front] {
            assert!(FLOCK.iter().any(|f| f.plane == plane));
        }
        for sp in [FlySpecies::Monarch, FlySpecies::Rose, FlySpecies::Swallowtail, FlySpecies::White] {
            assert!(FLOCK.iter().any(|f| f.species == sp));
        }
        // Depth reads through size: every back fly smaller than every mid fly, every mid than every front.
        let max_of = |p| FLOCK.iter().filter(|f| f.plane == p).map(|f| f.size).fold(0.0f32, f32::max);
        let min_of = |p| FLOCK.iter().filter(|f| f.plane == p).map(|f| f.size).fold(f32::MAX, f32::min);
        assert!(max_of(FlockPlane::Back) < min_of(FlockPlane::Mid));
        assert!(max_of(FlockPlane::Mid) < min_of(FlockPlane::Front));
        let compact: Vec<_> = FLOCK_COMPACT.iter().map(|&i| FLOCK[i].plane).collect();
        assert!(compact.contains(&FlockPlane::Back) && compact.contains(&FlockPlane::Front));
    }

    #[test]
    fn the_flock_drifts_in_then_circles_the_flower_without_a_jump() {
        let st = stage();
        for i in 0..FLOCK.len() {
            let f = &FLOCK[i];
            let arrive = (f.depart_ms + f.travel_ms) / 1000.0;
            let before = flock_pose(i, &st, arrive - 0.004, false);
            let after = flock_pose(i, &st, arrive + 0.004, false);
            assert!(!before.arrived && after.arrived);
            assert!((before.x - after.x).hypot(before.y - after.y) < 3.0, "{i} jumps as it arrives");
            // Circling: within its loop round the flower, and still moving seconds later.
            let a = flock_pose(i, &st, arrive + 3.0, false);
            let b = flock_pose(i, &st, arrive + 4.0, false);
            let reach = f.cx.abs().max(f.cy.abs()) + f.rx.max(f.ry) + 4.0;
            assert!((a.x - st.flower.0).hypot(a.y - st.flower.1) <= reach, "{i} strays from the flower");
            assert!((a.x - b.x).hypot(a.y - b.y) > 4.0, "{i} stopped circling");
            // Sampling every frame of the drift never teleports.
            let mut prev = flock_pose(i, &st, 0.0, false);
            let mut t = 0.0;
            while t < arrive + 1.0 {
                t += 1.0 / 60.0;
                let p = flock_pose(i, &st, t, false);
                assert!((p.x - prev.x).hypot(p.y - prev.y) < 14.0, "{i} teleports at {t:.2}s");
                prev = p;
            }
        }
    }

    fn gust_stage() -> GustStage {
        GustStage { bloom: (830.0, 200.0), ground_y: 300.0, fade_x: 560.0, words_bottom: 214.0, fade_x_low: 160.0 }
    }

    #[test]
    fn the_gust_never_stops_and_never_crowds() {
        let st = gust_stage();
        assert!(gust_petals(0.05, &st, false).is_empty());
        for t in [1.0, 5.0, 30.0, 600.0, 3600.0] {
            let p = gust_petals(t, &st, false);
            assert!(!p.is_empty(), "no petals at {t}s");
            assert!(p.len() <= 20, "{} petals at {t}s", p.len());
        }
    }

    #[test]
    fn gust_petals_stay_off_the_words_and_the_paper() {
        let st = gust_stage();
        let mut t = 0.0;
        while t < 20.0 {
            for p in gust_petals(t, &st, false) {
                let edge = if p.y < st.words_bottom { st.fade_x } else { st.fade_x_low };
                assert!(p.x > edge, "a petal over the words at {t:.2}s");
                assert!(p.y < st.ground_y, "a petal on the paper at {t:.2}s");
            }
            t += 1.0 / 30.0;
        }
    }

    #[test]
    fn gust_petals_ride_at_every_depth_and_some_tumble() {
        let st = gust_stage();
        let mut planes = std::collections::HashSet::new();
        let (mut tumbling, mut flat) = (0, 0);
        let mut t = 1.0;
        while t < 60.0 {
            for p in gust_petals(t, &st, false) {
                planes.insert(format!("{:?}", p.plane));
                if p.tumble < 0.999 { tumbling += 1 } else { flat += 1 }
            }
            t += 0.5;
        }
        assert_eq!(planes.len(), 3, "{planes:?}");
        assert!(tumbling > 0 && flat > 0);
    }

    #[test]
    fn gust_petals_drift_without_jumping_and_rest_still() {
        let st = gust_stage();
        let a = gust_petals(4.0, &st, false);
        let b = gust_petals(4.0 + 1.0 / 60.0, &st, false);
        for p in &a {
            let near = b.iter().map(|q| (q.x - p.x).hypot(q.y - p.y)).fold(f32::MAX, f32::min);
            assert!(near < 8.0, "a petal jumped {near}pt in one frame");
        }
        assert_eq!(gust_petals(0.0, &st, true), gust_petals(99.0, &st, true));
        assert!(!gust_petals(0.0, &st, true).is_empty());
    }

    #[test]
    fn the_flock_rests_still_on_its_loops() {
        let st = stage();
        for i in 0..FLOCK.len() {
            let a = flock_pose(i, &st, 0.0, true);
            let b = flock_pose(i, &st, 37.0, true);
            assert_eq!(a, b);
            assert!(a.arrived);
            assert_eq!(a.flap_idx, 0);
        }
    }

    #[test]
    fn sky_storyboard_matches_all_rest_poses_and_edge_states() {
        let h = sky(&SkyFacts::rest_for(SkyStation::Hello), 10.0, None, 0.0, true);
        assert!((h.sun_rise - 0.15).abs() < 1e-4);
        assert!(h.beams_rising);
        assert_eq!(h.iris_open, 0.0);
        assert_eq!(h.flies.iter().filter(|f| f.active).count(), 1);
        assert_eq!(h.flies[0].species, FlySpecies::White);

        // Allow stuck holds white butterfly still on bud with zero bloom
        let mut stuck = SkyFacts::rest_for(SkyStation::Allow);
        stuck.stuck = true;
        let a_stuck = sky(&stuck, 10.0, None, 0.0, true);
        assert_eq!(a_stuck.iris_open, 0.0);
        assert_eq!(a_stuck.flies[0].species, FlySpecies::White);

        // Allow returning starts open at 0.70 with monarch wings-closed
        let mut ret = SkyFacts::rest_for(SkyStation::Allow);
        ret.returning = true;
        let a_ret = sky(&ret, 10.0, None, 0.0, true);
        assert!((a_ret.iris_open - 0.70).abs() < 1e-4);
        assert_eq!(a_ret.flies[0].species, FlySpecies::Monarch);
        assert!(a_ret.flies[0].wings_closed);

        // Download opens flower with fraction f and keeps monarch actively hovering clear of bloom
        let mut dl = SkyFacts::rest_for(SkyStation::Downloading);
        dl.download_frac = 0.40;
        let s_dl = sky(&dl, 10.0, None, 0.0, true);
        assert!((s_dl.iris_open - 0.80).abs() < 1e-4);
        assert_eq!(s_dl.rain, 1.0);
        assert_eq!(s_dl.rain_cloud_alpha, 1.0);
        assert!(!s_dl.flies[0].wings_closed);
        let s_dl_a = sky(&dl, 2.0, None, 1.0, false);
        let s_dl_b = sky(&dl, 3.0, None, 2.0, false);
        assert!((s_dl_a.flies[0].pos_x - s_dl_b.flies[0].pos_x).abs() > 1.0);

        // Loading has monarch + rose and 0.95 open
        let s_load = sky(&SkyFacts::rest_for(SkyStation::Loading), 10.0, None, 0.0, true);
        assert!((s_load.iris_open - 0.95).abs() < 1e-4);
        assert_eq!(s_load.flies.iter().filter(|f| f.active).count(), 2);

        // Done has full 1.0 bloom, 1.0 sun_rise, 3 sharp orbits + 1 bokeh rose
        let s_done = sky(&SkyFacts::rest_for(SkyStation::Done), 10.0, None, 0.0, true);
        assert_eq!(s_done.sun_rise, 1.0);
        assert_eq!(s_done.iris_open, 1.0);
        // The Done garden's butterflies are the flock (`FLOCK`), drawn over the page, not the sky.
        assert_eq!(s_done.flies.iter().filter(|f| f.active).count(), 0);

        // Peel is strictly inactive at rest
        assert!(!peel(0.15, true, true).active);
        assert!(peel(0.15, true, false).active);
        assert!(!peel(0.60, true, false).active);
    }

    #[test]
    fn yours_tour_cycles_features_and_holds_rest() {
        let r = yours_tour(9.0, None, None, true);
        assert_eq!(r.active_idx, 0);
        assert!(!r.playing);
        assert_eq!(r.progress, 1.0);
        assert!(r.prev_idx.is_none());

        // Auto-advances through all 4 chapters cleanly every 5.8s
        let c0 = yours_tour(1.2, None, None, false);
        assert_eq!(c0.active_idx, 0);
        assert_eq!(c0.demo_tone_idx, 0);
        assert!(c0.playing);

        let c0_swap = yours_tour(3.3, None, None, false);
        assert_eq!(c0_swap.active_idx, 0);
        assert_eq!(c0_swap.demo_tone_idx, 1);

        let mid_tx = yours_tour(5.87, None, None, false);
        assert_eq!(mid_tx.active_idx, 1);
        assert_eq!(mid_tx.prev_idx, Some(0));
        assert!(mid_tx.exit.opacity > 0.0 && mid_tx.exit.opacity < 1.0);

        let c1 = yours_tour(7.2, None, None, false);
        assert_eq!(c1.active_idx, 1);
        assert!(c1.shield_draw > 0.9);

        let c3 = yours_tour(18.7, None, None, false);
        assert_eq!(c3.active_idx, 3);
        assert!(c3.key_press[0] > 0.5);

        // Manual click jumps immediately & pauses auto-advance
        let man = yours_tour(1.0, Some((2, Some(0), 0.08)), None, false);
        assert_eq!(man.active_idx, 2);
        assert_eq!(man.prev_idx, Some(0));
        assert!(!man.playing);
    }

    /// Runs a band frame by frame at 120 Hz, from `t0` for `secs`, giving each moment's frame.
    fn band_frames(b: &mut Band<&'static str>, says: Option<&'static str>, t0: f64, secs: f64) -> Vec<(f64, Option<BandNow<&'static str>>)> {
        (0..=(secs * 120.0).round() as usize)
            .map(|i| {
                let t = t0 + i as f64 / 120.0;
                b.say(says, t, false);
                (t - t0, b.now(t))
            })
            .collect()
    }

    fn closed_band() -> Band<&'static str> {
        let mut b = Band::default();
        b.say(None, 0.0, false);
        b
    }

    #[test]
    fn the_band_tears_open_smoothly_and_never_past_open() {
        let mut b = closed_band();
        let run = band_frames(&mut b, Some("away"), 1.0, 0.8);
        assert_eq!(run[0].1.as_ref().unwrap().frame, BandFrame::HIDDEN, "the first frame only prints the pictures");
        let opens: Vec<f32> = run.iter().map(|(_, n)| n.as_ref().unwrap().frame.open).collect();
        for w in opens.windows(2) {
            assert!(w[1] >= w[0] && w[1] <= 1.0, "{w:?}");
            assert!(w[1] - w[0] < 0.10, "no frame jumps: {w:?}");
        }
        let there = run.iter().find(|(_, n)| n.as_ref().unwrap().frame.open >= 0.99).unwrap().0;
        assert!((0.24..=0.30).contains(&there), "opens in {there}");
        assert_eq!(run.last().unwrap().1.as_ref().unwrap().frame, BandFrame::SHOWN);
        assert!(!b.moving(1.8), "still once it's open");
    }

    #[test]
    fn the_strip_rips_off_behind_the_opening_and_everything_waits_for_it() {
        let mut b = closed_band();
        let run = band_frames(&mut b, Some("keys"), 0.0, 1.2);
        let frames: Vec<(f64, BandFrame)> = run.iter().map(|(t, n)| (*t, n.as_ref().unwrap().frame)).collect();
        let first = |pick: fn(&BandFrame) -> f32| frames.iter().find(|(_, f)| pick(f) > 0.01).unwrap().0;
        let (open, rip, land, strike) = (first(|f| f.open), first(|f| f.rip), first(|f| f.land), first(|f| f.strike));
        assert!(open < rip && rip < land && land < strike, "{open} {rip} {land} {strike}");
        // Paper resists, then gives: never backwards, and slower at first than halfway.
        let rips: Vec<f32> = frames.iter().map(|(_, f)| f.rip).collect();
        assert!(rips.windows(2).all(|w| w[1] >= w[0] && w[1] - w[0] < 0.06), "no jumps");
        let at = |k: f32| frames.iter().find(|(_, f)| f.rip >= k).unwrap().0;
        assert!(at(0.1) - rip > at(0.5) - at(0.4), "a slow start");
        assert!((0.40..=0.54).contains(&at(1.0)), "off the page in {}", at(1.0));
        assert!(frames.iter().filter(|(_, f)| f.rip > 0.0).all(|(_, f)| f.ink == 1.0), "already printed under the strip");
        // The page has made its room before the rip is far across.
        assert!(frames.iter().find(|(_, f)| f.rip >= 0.35).unwrap().1.open > 0.85);
        let most = frames.iter().map(|(_, f)| f.land).fold(0.0f32, f32::max);
        assert!(most > 1.01 && most < 1.08, "the sticker gives a little, not a bounce: {most}");
    }

    #[test]
    fn a_strip_half_off_stays_half_off_and_goes_on_from_there() {
        let mut b = closed_band();
        band_frames(&mut b, Some("away"), 0.0, 0.2);
        let half = b.now(0.2).unwrap().frame.rip;
        assert!(half > 0.1 && half < 0.8, "{half}");
        for i in 0..=8 {
            let t = 0.2 + i as f64 / 120.0;
            b.say(None, t, false);
            assert!((b.now(t).unwrap().frame.rip - half).abs() < 1e-5, "paper isn't un-torn");
        }
        let back = 0.2 + 8.0 / 120.0;
        b.say(Some("away"), back, false);
        assert!((b.now(back).unwrap().frame.rip - half).abs() < 1e-5, "nor torn again from the start");
        let run = band_frames(&mut b, Some("away"), back, 1.0);
        assert_eq!(run.last().unwrap().1.as_ref().unwrap().frame, BandFrame::SHOWN);
        // Shut for good, the next problem starts with a whole page.
        band_frames(&mut b, None, 3.0, 0.6);
        let again = band_frames(&mut b, Some("no room"), 4.0, 0.03);
        assert!(again[0].1.as_ref().unwrap().frame.rip == 0.0);
    }

    #[test]
    fn closing_keeps_the_last_words_until_the_paper_is_shut() {
        let mut b = closed_band();
        band_frames(&mut b, Some("away"), 0.0, 1.0);
        let run = band_frames(&mut b, None, 2.0, 0.6);
        let shown: Vec<&BandNow<&str>> = run.iter().filter_map(|(_, n)| n.as_ref()).collect();
        assert!(shown.iter().all(|n| n.says == "away" && !n.alive), "same words, nothing to press");
        assert!(shown.windows(2).all(|w| w[1].frame.open <= w[0].frame.open));
        assert!(shown.iter().all(|n| n.frame.strike == 1.0 && n.frame.rip == 1.0), "a stroke fades, it isn't unpainted");
        let near = run.iter().find(|(_, n)| n.as_ref().is_none_or(|n| n.frame.open <= 0.01)).unwrap().0;
        assert!((0.17..=0.23).contains(&near), "closes in {near}");
        assert!(run.last().unwrap().1.is_none(), "then it's gone");
        assert!(!b.moving(2.6));
    }

    #[test]
    fn the_band_turns_round_from_where_it_is_at_the_speed_it_has() {
        // Cut the opening at several moments, close, then open again mid-close.
        for cut in [0.03, 0.06, 0.12, 0.2] {
            let mut b = closed_band();
            band_frames(&mut b, Some("away"), 0.0, cut);
            let before = b.open.at(cut);
            b.say(None, cut, false);
            assert_eq!(b.open.at(cut), before, "same place, same speed");
            let mut last = b.now(cut).unwrap().frame.open;
            for i in 1..=8 {
                let t = cut + i as f64 / 120.0;
                b.say(None, t, false);
                let open = b.now(t).map_or(0.0, |n| n.frame.open);
                assert!((open - last).abs() < 0.13, "cut {cut}: {last} → {open}");
                last = open;
            }
            let back = cut + 8.0 / 120.0;
            let before = b.open.at(back);
            b.say(Some("away"), back, false);
            assert_eq!(b.open.at(back), before);
            assert!(b.now(back).unwrap().alive);
            let run = band_frames(&mut b, Some("away"), back, 0.8);
            assert!(run.iter().all(|(_, n)| n.as_ref().is_some_and(|n| n.says == "away")), "never dropped on the way");
            assert_eq!(run.last().unwrap().1.as_ref().unwrap().frame, BandFrame::SHOWN);
        }
    }

    #[test]
    fn another_problem_while_open_keeps_the_paper_open() {
        let mut b = closed_band();
        band_frames(&mut b, Some("fat32"), 0.0, 1.0);
        let run = band_frames(&mut b, Some("no room"), 2.0, 0.8);
        let first = run[0].1.as_ref().unwrap();
        assert_eq!((first.says, first.before, first.frame.open, first.frame.swap), ("no room", Some("fat32"), 1.0, 0.0));
        assert!(run.iter().all(|(_, n)| { let f = n.as_ref().unwrap().frame; f.open == 1.0 && f.rip == 1.0 }), "nothing is torn twice");
        let last = run.last().unwrap().1.as_ref().unwrap();
        assert_eq!((last.before, last.frame), (None, BandFrame::SHOWN));
    }

    #[test]
    fn reduce_motion_and_a_window_that_opens_on_a_problem_never_move() {
        let mut b: Band<&str> = Band::default();
        b.say(Some("away"), 5.0, false);
        assert_eq!(b.now(5.0).unwrap().frame, BandFrame::SHOWN, "already there when the window opens");
        assert!(!b.moving(5.0));

        let mut b = closed_band();
        for (says, t) in [(Some("away"), 1.0), (Some("no room"), 1.01), (None, 1.02), (Some("away"), 1.03)] {
            b.say(says, t, true);
            assert!(!b.moving(t), "no frames asked for");
            assert_eq!(b.now(t).map(|n| (n.says, n.frame)), says.map(|s| (s, BandFrame::SHOWN)));
        }
        // Turned on halfway through a movement: straight to the end.
        let mut b = closed_band();
        band_frames(&mut b, Some("away"), 0.0, 0.1);
        b.say(Some("away"), 0.1, true);
        assert_eq!(b.now(0.1).unwrap().frame, BandFrame::SHOWN);
    }

    #[test]
    fn page_words_leave_before_the_bands_come() {
        for i in 0..=100 {
            let f = BandFrame { open: i as f32 / 100.0, ..BandFrame::SHOWN };
            assert!(f.page_before() == 0.0 || f.page_after() == 0.0, "both legible at {}", f.open);
        }
        assert_eq!((BandFrame::HIDDEN.page_before(), BandFrame::HIDDEN.page_after()), (1.0, 0.0));
        assert_eq!((BandFrame::SHOWN.page_before(), BandFrame::SHOWN.page_after()), (0.0, 1.0));
        assert_eq!((mix(32.7, 14.1, 0.0), mix(32.7, 14.1, 1.0)), (32.7, 14.1));
    }

    #[test]
    fn a_stuck_allow_step_eases_the_switch_on_and_the_pointer_away() {
        let (loose, half, stuck) = (allow(3.0, 0.4, false, 0.0, None, false), allow(3.0, 0.4, false, 0.5, None, false), allow(3.0, 0.4, false, 1.0, None, false));
        assert_eq!((loose.switch_t, stuck.switch_t), (0.0, 1.0));
        assert!((half.switch_t - 0.5).abs() < 1e-6);
        assert_eq!((loose.cue, half.cue, stuck.cue), (1.0, 0.5, 0.0));
    }

    /// The Allow step's crosses and butterflies: they start at nothing, end at rest exactly as
    /// Reduce Motion shows them, and never go back.
    #[test]
    fn allow_apps_ends_where_reduce_motion_rests() {
        for some in [false, true] {
            assert_eq!(allow_apps(some, 5.0, Some(5.0), false), allow_apps(some, 5.0, Some(5.0), true));
        }
        let all = timing::allow_apps::GRANT as f64 / 1000.0;
        assert_eq!(allow_apps(true, 10.0, Some(all), false).name, [1.0; 3], "every name is read before the next step");
        let start = allow_apps(true, 0.0, Some(0.0), false);
        assert_eq!((start.cross, start.fly, start.name), ([0.0; 3], [0.0; 3], [0.0; 3]));
        let mut before = start;
        for i in 1..=300 {
            let now = allow_apps(true, i as f64 / 100.0, Some(i as f64 / 100.0), false);
            for k in 0..3 {
                assert!(now.cross[k] >= before.cross[k] && now.fly[k] >= before.fly[k] - 1e-4 && now.name[k] >= before.name[k] - 1e-4);
            }
            before = now;
        }
        // Taken off again: they leave together.
        assert_eq!(allow_apps(false, 0.0, None, false).cross_alpha, 1.0);
        assert_eq!(allow_apps(false, 0.2, None, false).cross_alpha, 0.0);
    }

    /// Adding an app: each thing is ringed in turn, the app shows once + is pressed, and it's
    /// gone again before the picture starts over.
    #[test]
    fn add_app_goes_round() {
        let step = timing::allow_apps::STEP / 1000.0;
        for i in 0..3 {
            let (at, ring, _) = add_app(Some(step * (i as f64 + 0.5)));
            assert_eq!((at, ring), (Some(i), 1.0));
        }
        assert_eq!(add_app(Some(step * 1.3)).2, 0.0, "not on the list before + is pressed");
        assert_eq!(add_app(Some(step * 2.5)).2, 1.0);
        assert!(add_app(Some(step * 3.0 - 0.001)).2 < 0.05);
        assert_eq!(add_app(Some(step * 3.0 + 0.5)), add_app(Some(0.5)));
        assert_eq!(add_app(None), (None, 1.0, 1.0), "held still, it's all there to read");
    }

    /// The butterfly comes only to someone who stays, goes straight over to the next drawing, waits
    /// out the gap between two, and never lands on one that's crossed out.
    #[test]
    fn the_visitor_stays_out_of_what_is_crossed_out() {
        assert_eq!(visitor_goes(Some(0), false, 0.1, None), None, "a pointer passing through");
        assert_eq!(visitor_goes(Some(0), false, 0.4, None), Some(0));
        assert_eq!(visitor_goes(Some(3), false, 0.0, Some(0)), Some(3));
        assert_eq!(visitor_goes(None, false, 0.1, Some(3)), Some(3));
        assert_eq!(visitor_goes(None, false, 0.3, Some(3)), None);
        assert_eq!(visitor_goes(Some(1), true, 9.0, None), None);
        assert_eq!(visitor_goes(Some(1), true, 9.0, Some(0)), None);
    }
}
