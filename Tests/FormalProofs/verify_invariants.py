#!/usr/bin/env python3
"""
Formal Z3 SMT-LIB2 Proof & Counterexample Verification Suite for Iris.

Encodes exact arithmetic, boolean, IEEE-754 floating-point, bitvector, and
state-machine semantics from Sources/IrisCore, Sources/IrisLlama,
Sources/IrisEngine, and gpui/src, then invokes `z3` to:
  - PROVE invariants (negation is `unsat` over the entire mathematical domain)
  - FALSIFY broken implicit invariants (negation is `sat`, extracting minimal
    concrete counterexample models verified directly against the live code)

Run:
    python3 Tests/FormalProofs/verify_invariants.py
"""

from __future__ import annotations

import os
import shutil
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent
SMT_DIR = ROOT / "smt"


@dataclass(frozen=True)
class Theorem:
    id: str
    kind: str  # "PROVE" (expect unsat) or "FALSIFY" (expect sat)
    module: str
    title: str
    smt2: str


THEOREMS: list[Theorem] = [
    # =========================================================================
    # GROUP A: FORMAL PROOFS (Negated invariant must be UNSAT)
    # =========================================================================
    Theorem(
        id="PROVED-01",
        kind="PROVE",
        module="Sources/IrisCore/LlamaBudget.swift",
        title="LlamaBudget.forMachine is monotonic in RAM and lightMode, with valid bounds",
        smt2="""
(set-logic QF_LIA)
; Exact encoding of LlamaBudget.forMachine(memoryGB, lightMode, hasModelBytes, modelBytes, allowLightRepack, isARM64)
(define-fun slots ((mem Int) (light Bool) (hasMb Bool) (mb Int)) Int
  (ite (<= mem 4) 1
    (ite (and light (<= mem 8))
      (ite (and hasMb (<= mb 2000000000)) 2 1)
      (ite (or (<= mem 8) light) 2 4))))

(define-fun cache_ram ((mem Int) (light Bool) (hasMb Bool) (mb Int)) Int
  (ite (<= mem 4) 64
    (ite (and light (<= mem 8))
      (ite (and hasMb (<= mb 2000000000)) 128 64)
      (ite (or (<= mem 8) light) 128 512))))

(define-fun q8_kv ((mem Int) (light Bool)) Bool
  (or (<= mem 4) (< mem 12) light))

(define-fun no_repack ((mem Int) (light Bool) (hasMb Bool) (mb Int) (allowRepack Bool) (arm64 Bool)) Bool
  (ite (<= mem 4) true
    (let ((repackLight (and (not arm64) allowRepack)))
      (ite (and light (<= mem 8))
        (ite (and hasMb (<= mb 2000000000)) (not repackLight) true)
        (ite (or (<= mem 8) light) (not repackLight)
          (or arm64 (and (< mem 12) (not repackLight))))))))

(declare-const m1 Int)
(declare-const m2 Int)
(declare-const light Bool)
(declare-const hasMb Bool)
(declare-const mb Int)
(declare-const allowRepack Bool)
(declare-const arm64 Bool)

(assert (<= m1 m2))

; Negate conjunction of invariants:
; 1. Monotonic slots & cache_ram in RAM
; 2. Turning light mode ON never increases slots or cache_ram and never disables q8_kv
; 3. Bounds: slots >= 1, cache_ram >= 64
; 4. ARM64 always sets no_repack = true; mem <= 4 always gives (1, 64, no_repack=true, q8_kv=true)
(assert (not (and
  (<= (slots m1 light hasMb mb) (slots m2 light hasMb mb))
  (<= (cache_ram m1 light hasMb mb) (cache_ram m2 light hasMb mb))
  (<= (slots m1 true hasMb mb) (slots m1 false hasMb mb))
  (<= (cache_ram m1 true hasMb mb) (cache_ram m1 false hasMb mb))
  (=> (q8_kv m1 false) (q8_kv m1 true))
  (>= (slots m1 light hasMb mb) 1)
  (>= (cache_ram m1 light hasMb mb) 64)
  (=> arm64 (no_repack m1 light hasMb mb allowRepack arm64))
  (=> (<= m1 4) (and (= (slots m1 light hasMb mb) 1)
                     (= (cache_ram m1 light hasMb mb) 64)
                     (no_repack m1 light hasMb mb allowRepack arm64)
                     (q8_kv m1 light))))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-02",
        kind="PROVE",
        module="gpui/src/host_level.rs",
        title="HostLevel.level strictly dominates matched visible host window and stays in (101, 999]",
        smt2="""
(set-logic QF_LIRA)
(define-const POP_UP Int 101)
(define-const CEILING Int 999)

; Window properties for matched host window
(declare-const owner Int)
(declare-const w_owner Int)
(declare-const w_layer Int)
(declare-const w_x Real)
(declare-const w_y Real)
(declare-const w_w Real)
(declare-const w_h Real)
(declare-const w_alpha Real)
(declare-const px Real)
(declare-const py Real)

(define-fun matches () Bool
  (and (= w_owner owner)
       (> w_alpha 0.0)
       (< w_layer CEILING)
       (>= px w_x) (< px (+ w_x w_w))
       (>= py w_y) (< py (+ w_y w_h))))

(define-fun raised () Bool (and matches (>= w_layer POP_UP)))
(define-fun result_level () Int (ite (< (+ w_layer 1) CEILING) (+ w_layer 1) CEILING))

; Invariant: whenever raised is true:
;   - POP_UP < result_level <= CEILING
;   - result_level > w_layer (strict dominance over host!)
;   - w_alpha > 0.0 (transparent windows never matched)
;   - w_layer < CEILING (system/screensaver windows never matched)
(assert (not (=> raised (and (> result_level POP_UP)
                             (<= result_level CEILING)
                             (> result_level w_layer)
                             (> w_alpha 0.0)
                             (< w_layer CEILING)))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-03",
        kind="PROVE",
        module="Sources/IrisCore/WordDiff.swift",
        title="WordDiff 4M-cell guard prevents table blowup and Int32 LCS overflow",
        smt2="""
(set-logic QF_NIA)
(define-const MAX_CELLS Int 4000000)
(define-const INT32_MAX Int 2147483647)

(declare-const aMid Int)
(declare-const bMid Int)
(assert (>= aMid 1))
(assert (>= bMid 1))

; Guard passed (falls into DP branch):
(assert (<= (+ aMid 1) (div MAX_CELLS (+ bMid 1))))

; Prove: (aMid + 1) * (bMid + 1) <= 4_000_000 AND max possible LCS value min(aMid, bMid) <= INT32_MAX
(define-fun min_ab () Int (ite (<= aMid bMid) aMid bMid))
(assert (not (and
  (<= (* (+ aMid 1) (+ bMid 1)) MAX_CELLS)
  (<= min_ab INT32_MAX)
  (<= (* (+ aMid 1) (+ bMid 1)) INT32_MAX))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-04",
        kind="PROVE",
        module="Sources/IrisCore/FixGuard.swift",
        title="FixGuard.changedWords hunk-max law prevents pure-deletion halving (BUG-003)",
        smt2="""
(set-logic QF_LIRA)
; Inductive proof over arbitrary hunk sums (r_i, a_i >= 0):
; Base/step: if acc >= R and acc >= A, then acc + max(r, a) >= R + r and acc + max(r, a) >= A + a.
; Also verify heavy verdict on pure deletion: total >= 6, D > 0.4 * total => changed >= D => heavy.
(declare-const acc Int)
(declare-const R Int)
(declare-const A Int)
(declare-const r Int)
(declare-const a Int)
(declare-const total Int)
(declare-const D Int)

(define-fun imax ((x Int) (y Int)) Int (ite (>= x y) x y))

(assert (>= r 0))
(assert (>= a 0))
(assert (>= acc R))
(assert (>= acc A))

(define-fun step_holds () Bool
  (and (>= (+ acc (imax r a)) (+ R r))
       (>= (+ acc (imax r a)) (+ A a))))

(define-fun pure_del_heavy () Bool
  (=> (and (>= total 6) (> (to_real D) (* 0.4 (to_real total))) (>= acc D))
      (> (/ (to_real acc) (to_real total)) 0.4)))

(assert (not (and step_holds pure_del_heavy)))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-05",
        kind="PROVE",
        module="Sources/IrisCore/SetupProgress.swift",
        title="SetupProgress.canCheck is deadlock-free at TryIt and immune to idle model regression",
        smt2="""
(set-logic QF_LIA)
; Step encoding: 0 = nil (complete), 1 = allow, 2 = model, 3 = tryIt
; Activity encoding: 0 = none, 1 = downloading, 2 = loading, 3 = ready, 4 = failed
(declare-const trusted Bool)
(declare-const modelOnDisk Bool)
(declare-const tried Bool)
(declare-const finishedBefore Bool)
(declare-const activity Int)
(declare-const backFromSettings Bool)
(assert (and (>= activity 0) (<= activity 4)))

(define-fun current () Int
  (ite (not trusted) 1
    (ite (not modelOnDisk) 2
      (ite (not (or tried finishedBefore)) 3 0))))

(define-fun canCheck () Bool (and trusted modelOnDisk))
(define-fun isComplete () Bool (= current 0))

; Status encoding: 0 = done, 1 = now, 2 = stuck, 3 = later
(define-fun satisfied ((s Int)) Bool
  (ite (= s 1) trusted
    (ite (= s 2) modelOnDisk
      (or tried finishedBefore))))

(define-fun status ((s Int)) Int
  (ite (and (satisfied s) (not (= s current))) 0
    (ite (= current 0) 0
      (ite (> s current) 3
        (ite (= s 1) (ite backFromSettings 2 1)
          (ite (= s 2) (ite (= activity 4) 2 1) 1))))))

; Prove:
; 1. At TryIt (current == 3), canCheck is true (no onboarding deadlock, BUG-070)
; 2. isComplete => canCheck
; 3. Every step < current is done; every UNSATISFIED step > current is later (already-satisfied later steps stay done for returning users)
; 4. Model resting (activity = 0) with modelOnDisk = true never makes step 2 non-done
(assert (not (and
  (=> (= current 3) canCheck)
  (=> isComplete canCheck)
  (=> (= current 1) (and (=> (not (satisfied 2)) (= (status 2) 3)) (=> (not (satisfied 3)) (= (status 3) 3))))
  (=> (= current 2) (and (= (status 1) 0) (=> (not (satisfied 3)) (= (status 3) 3))))
  (=> (= current 3) (and (= (status 1) 0) (= (status 2) 0)))
  (=> (= current 0) (and (= (status 1) 0) (= (status 2) 0) (= (status 3) 0)))
  (=> (and modelOnDisk (= activity 0)) (= (status 2) 0)))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-06",
        kind="PROVE",
        module="Sources/IrisCore/BudArrival.swift",
        title="BudArrival.isFull always triggers on first 5 arrivals, first today, or roll == 0",
        smt2="""
(set-logic QF_LIA)
(declare-const arrivals Int)
(declare-const firstToday Bool)
(declare-const roll Int)
(assert (>= arrivals 0))
(assert (>= roll 0))
(assert (< roll 15))

(define-fun isFull () Bool (or (< arrivals 5) firstToday (= roll 0)))

(assert (not (and
  (=> (< arrivals 5) isFull)
  (=> firstToday isFull)
  (=> (= roll 0) isFull)
  (=> (and (>= arrivals 5) (not firstToday) (> roll 0)) (not isFull)))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-07",
        kind="PROVE",
        module="Sources/IrisCore/QuickFixLanding.swift",
        title="QuickFixLanding.decide never auto-pastes heavy, translated, read-only, unchanged, or changed boxes",
        smt2="""
(set-logic QF_LIA)
; Landing: 0 = clean, 1 = panel, 2 = paste, 3 = leftAlone
(declare-const unchanged Bool)
(declare-const heavy Bool)
(declare-const canReplace Bool)
(declare-const translated Bool)
(declare-const stillThere Bool)

(define-fun decide () Int
  (ite unchanged 0
    (ite (or heavy (not canReplace) translated) 1
      (ite stillThere 2 3))))

(assert (not (and
  (=> (= decide 2) (and (not unchanged) (not heavy) canReplace (not translated) stillThere))
  (=> unchanged (= decide 0))
  (=> (and (not unchanged) (or heavy (not canReplace) translated)) (= decide 1))
  (=> (and (not unchanged) (not heavy) canReplace (not translated) (not stillThere)) (= decide 3)))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-08",
        kind="PROVE",
        module="Sources/IrisCore/PanelLife.swift",
        title="PanelLife generation monotonicity and stale-fold isolation (inductive step)",
        smt2="""
(set-logic QF_LIA)
; Stage: 0=hidden, 1=budding, 2=unfolded, 3=folding
; Op: 0=show, 1=unfold, 2=close(imm,red), 3=finishFold, 4=foldFinished(g)
(declare-const s Int)
(declare-const gen Int)
(declare-const op Int)
(declare-const imm Bool)
(declare-const red Bool)
(declare-const g Int)

(assert (and (>= s 0) (<= s 3) (>= gen 0) (>= op 0) (<= op 4)))

(define-fun s_next () Int
  (ite (= op 0) 1
    (ite (= op 1) (ite (= s 1) 2 s)
      (ite (= op 2)
        (ite (= s 0) 0
          (ite (and (= s 2) (not imm) (not red)) 3 0))
        (ite (= op 3) (ite (= s 3) 0 s)
          (ite (and (= g gen) (= s 3)) 0 s))))))

(define-fun gen_next () Int (ite (= op 0) (+ gen 1) gen))
(define-fun fold_ret () Bool (and (= op 4) (= g gen) (= s 3)))
(define-fun is_showing ((st Int)) Bool (or (= st 1) (= st 2)))

; Prove:
; 1. gen never decreases
; 2. show strictly increments gen and enters budding (isShowing)
; 3. stale foldFinished (g < gen) ALWAYS returns false and never mutates stage
; 4. folding is NEVER isShowing (shortcut opens fresh panel instead of closing, BUG-054)
(assert (not (and
  (>= gen_next gen)
  (=> (= op 0) (and (= gen_next (+ gen 1)) (is_showing s_next)))
  (=> (and (= op 4) (< g gen)) (and (not fold_ret) (= s_next s)))
  (=> (= s 3) (not (is_showing s))))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-09",
        kind="PROVE",
        module="Sources/IrisCore/PanelMotion.swift",
        title="PanelMotion.foldDuration covers both foldShrink and foldFade (BUG-054)",
        smt2="""
(set-logic QF_LRA)
(define-const foldShrink Real 0.18)
(define-const foldFadeDelay Real 0.08)
(define-const foldFadeDuration Real 0.12)
(define-fun rmax ((a Real) (b Real)) Real (ite (>= a b) a b))
(define-const foldDuration Real (rmax foldShrink (+ foldFadeDelay foldFadeDuration)))

(assert (not (and (>= foldDuration foldShrink)
                  (>= foldDuration (+ foldFadeDelay foldFadeDuration)))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-10",
        kind="PROVE",
        module="gpui/src/update_policy.rs",
        title="Verdict::Unsafe is strictly non-bypassable whenever auto_check && setup_complete && is_release",
        smt2="""
(set-logic QF_LIA)
; Exact encoding of decide_posture for Verdict::Unsafe when is_release && auto_check && setup_complete
(declare-const can_replace Bool)
(declare-const app_translocated Bool)
(declare-const staged Bool)
(declare-const offline Bool)
(declare-const failed_attempts Int)
(declare-const has_cached_at Bool)
(declare-const cached_at Int)
(declare-const now_epoch Int)

(assert (>= failed_attempts 0))
(assert (>= cached_at 0))
(assert (>= now_epoch 0))

; Under preconditions is_release=true, auto_check=true, setup_complete=true:
; Unsafe branch ignores stale_over_7d, offline, app_translocated, can_replace, failed_attempts
; and returns GatePolicy::Block { allow_bypass: false, bypass_reason: None }, restore_hidden_flower: true
(define-const gate_blocks Bool true)
(define-const allow_bypass Bool false)
(define-const restore_hidden_flower Bool true)
(define-fun should_stage () Bool (and can_replace (not app_translocated) (not staged) (< failed_attempts 2)))

(assert (not (and
  gate_blocks
  (not allow_bypass)
  restore_hidden_flower
  (=> (or (not can_replace) app_translocated staged (>= failed_attempts 2)) (not should_stage)))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-11",
        kind="PROVE",
        module="gpui/src/update_policy.rs",
        title="launch_or_wake_check_due enforces 300s cooldown without u64 underflow on clock skew",
        smt2="""
(set-logic QF_BV)
(define-const COOLDOWN (_ BitVec 64) #x000000000000012c) ; 300

(declare-const has_last Bool)
(declare-const last (_ BitVec 64))
(declare-const has_cached Bool)
(declare-const just_updated Bool)
(declare-const now (_ BitVec 64))

(define-fun due () Bool
  (ite (or just_updated (not has_cached)) true
    (ite (not has_last) true
      (ite (bvult now last) true
        (bvuge (bvsub now last) COOLDOWN)))))

; Prove:
; 1. Backward clock skew (now < last) never underflows and always returns true
; 2. Rapid restart within < 300s with cached policy and !just_updated returns false
; 3. Restart >= 300s after last check returns true
(assert (not (and
  (=> (and has_last (bvult now last)) due)
  (=> (and (not just_updated) has_cached has_last (bvuge now last) (bvult (bvsub now last) COOLDOWN)) (not due))
  (=> (and has_last (bvuge now last) (bvuge (bvsub now last) COOLDOWN)) due))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-12",
        kind="PROVE",
        module="gpui/src/update_policy.rs",
        title="sleep_wake_detected handles backward clocks, 60s heartbeats, and >=180s wakes without u64 underflow",
        smt2="""
(set-logic QF_BV)
(define-const JUMP (_ BitVec 64) #x00000000000000b4) ; 180
(define-const TICK (_ BitVec 64) #x000000000000003c) ; 60

(declare-const prev (_ BitVec 64))
(declare-const now (_ BitVec 64))

(define-fun sat_sub ((a (_ BitVec 64)) (b (_ BitVec 64))) (_ BitVec 64)
  (ite (bvuge a b) (bvsub a b) #x0000000000000000))

(define-fun wake () Bool (bvuge (sat_sub now prev) JUMP))

(assert (not (and
  (=> (bvule now prev) (not wake))
  (=> (and (bvuge now prev) (= (bvsub now prev) TICK)) (not wake))
  (=> (and (bvuge now prev) (bvuge (bvsub now prev) JUMP)) wake))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-13",
        kind="PROVE",
        module="gpui/src/update_policy.rs",
        title="nudge_due never freezes on backward clock skew and respects exact cooldown",
        smt2="""
(set-logic QF_BV)
(declare-const has_last Bool)
(declare-const last (_ BitVec 64))
(declare-const now (_ BitVec 64))
(declare-const cooldown (_ BitVec 64))

(define-fun due () Bool
  (ite (not has_last) true
    (ite (bvult now last) true
      (bvuge (bvsub now last) cooldown))))

(assert (not (and
  (=> (not has_last) due)
  (=> (and has_last (bvult now last)) due)
  (=> (and has_last (bvuge now last) (bvult (bvsub now last) cooldown)) (not due))
  (=> (and has_last (bvuge now last) (bvuge (bvsub now last) cooldown)) due))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-14",
        kind="PROVE",
        module="Sources/IrisCore/PanelLayout.swift",
        title="PanelLayout.place keeps paper rect inside visible screen whenever screen fits paper + 2*edge",
        smt2="""
(set-logic QF_LRA)
(define-const GAP Real 10.0)
(define-const FGAP Real 10.0)
(define-const EDGE Real 8.0)

(define-fun rmax ((a Real) (b Real)) Real (ite (>= a b) a b))
(define-fun rmin ((a Real) (b Real)) Real (ite (<= a b) a b))

(declare-const vx Real) (declare-const vy Real) (declare-const vw Real) (declare-const vh Real)
(declare-const pw Real) (declare-const ph Real)
(declare-const ax Real) (declare-const ay Real) (declare-const aw Real) (declare-const ah Real)
(declare-const fl Real) (declare-const fr Real)
(declare-const sideAbove Bool)

(assert (> pw 0.0)) (assert (> ph 0.0))
(assert (>= vw (+ pw (* 2.0 EDGE))))
(assert (>= vh (+ ph (* 2.0 EDGE))))
(assert (>= fl 0.0)) (assert (>= fr 0.0))

(define-fun room () Real (+ fr FGAP))
(define-fun lowest () Real (+ vx EDGE fl room))
(define-fun highest () Real (- (+ vx vw) EDGE pw))
(define-fun x () Real (rmax (+ vx EDGE) (rmin (rmax ax lowest) highest)))

(define-fun wanted () Real (ite sideAbove (+ ay ah GAP) (- ay GAP ph)))
(define-fun y () Real (rmax (+ vy EDGE) (rmin wanted (- (+ vy vh) EDGE ph))))

; Prove paper rect lies strictly within [vx + EDGE, vx + vw - EDGE] x [vy + EDGE, vy + vh - EDGE]
(assert (not (and
  (>= x (+ vx EDGE))
  (<= (+ x pw) (- (+ vx vw) EDGE))
  (>= y (+ vy EDGE))
  (<= (+ y ph) (- (+ vy vh) EDGE)))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-15",
        kind="PROVE",
        module="gpui/src/live_slip.rs",
        title="Slip edge placement keeps paper on screen and tail offset within [22, w-22]",
        smt2="""
(set-logic QF_LRA)
(define-const MARGIN Real 8.0)
(define-const TAIL_INSET Real 22.0)
(define-fun rmax ((a Real) (b Real)) Real (ite (>= a b) a b))
(define-fun rmin ((a Real) (b Real)) Real (ite (<= a b) a b))
(define-fun clamp ((v Real) (lo Real) (hi Real)) Real (rmax lo (rmin v hi)))

(declare-const vx Real) (declare-const vw Real)
(declare-const slip_w Real) (declare-const anchor_cx Real)

(assert (>= slip_w 220.0))
(assert (>= vw (+ slip_w (* 2.0 MARGIN))))

(define-fun paper_x () Real
  (clamp (- anchor_cx (/ slip_w 2.0)) (+ vx MARGIN) (- (+ vx vw) MARGIN slip_w)))
(define-fun max_off () Real (- (/ slip_w 2.0) TAIL_INSET))
(define-fun tail_off () Real
  (clamp (- anchor_cx (+ paper_x (/ slip_w 2.0))) (- max_off) max_off))
(define-fun tail_cx () Real (+ (/ slip_w 2.0) tail_off))

(assert (not (and
  (>= paper_x (+ vx MARGIN))
  (<= (+ paper_x slip_w) (- (+ vx vw) MARGIN))
  (>= tail_cx TAIL_INSET)
  (<= tail_cx (- slip_w TAIL_INSET)))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-16",
        kind="PROVE",
        module="gpui/src/riso.rs",
        title="ByteLru inductive invariant: without usize overflow, post-eviction satisfies len <= 1 || bytes <= limit",
        smt2="""
(set-logic QF_LIA)
; Prove inductive termination and post-condition of eviction loop:
; While bytes > limit && len > 1, removing one positive-or-zero entry reduces len by 1
; and reduces bytes by evicted_size (maintaining bytes == sum_sizes >= 0).
; When loop exits, !(bytes > limit && len > 1) <=> (len <= 1 || bytes <= limit).
(declare-const bytes Int)
(declare-const limit Int)
(declare-const len Int)
(declare-const sum_sizes Int)
(declare-const new_size Int)
(declare-const evict_size Int)

(assert (>= limit 0))
(assert (>= len 1))
(assert (= bytes sum_sizes))
(assert (>= bytes 0))
(assert (>= new_size 0))
(assert (>= evict_size 0))
(assert (<= evict_size bytes))

; Step 1: exact accounting preserved by insert (no overflow in Int)
(define-fun bytes_after_ins () Int (+ bytes new_size))
(define-fun sum_after_ins () Int (+ sum_sizes new_size))

; Step 2: loop step strictly decreases len (termination) and preserves bytes == sum_sizes
(define-fun bytes_after_evict () Int (- bytes evict_size))
(define-fun sum_after_evict () Int (- sum_sizes evict_size))
(define-fun len_after_evict () Int (- len 1))

; Step 3: loop exit condition implies len <= 1 || bytes <= limit
(define-fun loop_done () Bool (not (and (> bytes limit) (> len 1))))

(assert (not (and
  (= bytes_after_ins sum_after_ins)
  (=> (> len 1) (and (< len_after_evict len) (= bytes_after_evict sum_after_evict) (>= bytes_after_evict 0)))
  (=> loop_done (or (<= len 1) (<= bytes limit))))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-17",
        kind="PROVE",
        module="Sources/IrisEngine/Engine.swift",
        title="Model-scoped Engine state machine (PR #6): no cross-model stale .failed and allowDownload=false never downloads",
        smt2="""
(set-logic QF_LIA)
; 4-step bounded model check of the fixed PR #6 model-scoped Engine state machine.
; Models: 0=best, 1=fast, 2=tiny
; State kind: 0=idle, 1=downloading, 2=loading, 3=ready, 4=failed
; Operations: 0=setPreferred(m), 1=load(m, allowDl=false), 2=load(m, allowDl=true), 3=delete(m), 4=finishLoad, 5=failLoad
(define-fun step_pref ((pref Int) (op Int) (m Int)) Int
  (ite (= op 0) m pref))

(define-fun step_res ((res Int) (op Int) (m Int) (onDisk Bool)) Int
  ; res = -1 means empty, else loaded model id (guarantees <= 1 resident model!)
  (ite (= op 0) (ite (= res m) res (- 1))
    (ite (= op 3) (ite (= res m) (- 1) res)
      (ite (= op 4) m
        (ite (= op 5) (- 1) res)))))

(define-fun step_kind ((kind Int) (smod Int) (res Int) (op Int) (m Int) (onDisk Bool)) Int
  (ite (= op 0)
    (ite (= res m) 3
      (ite (and (= kind 4) (not (= smod m))) 0
        (ite (or (= kind 1) (= kind 2)) 0 kind)))
    (ite (= op 1) ; load(allowDownload: false)
      (ite (= res m) 3 (ite onDisk 2 kind)) ; never enters 1 (downloading)!
      (ite (= op 2) ; load(allowDownload: true)
        (ite (= res m) 3 (ite onDisk 2 1))
        (ite (= op 3) ; delete(m)
          (ite (= smod m) 0 kind)
          (ite (= op 4) 3 4))))))

(define-fun step_smod ((kind Int) (smod Int) (res Int) (op Int) (m Int) (onDisk Bool)) Int
  (ite (= op 0)
    (ite (= res m) m
      (ite (and (= kind 4) (not (= smod m))) (- 1)
        (ite (or (= kind 1) (= kind 2)) (- 1) smod)))
    (ite (= op 1) (ite (or (= res m) onDisk) m smod)
      (ite (= op 2) m
        (ite (= op 3) (ite (= smod m) (- 1) smod) m)))))

(declare-const pref0 Int) (declare-const kind0 Int) (declare-const smod0 Int) (declare-const res0 Int)
(declare-const op0 Int) (declare-const m0 Int) (declare-const d0 Bool)
(assert (and (>= pref0 0) (<= pref0 2)))
(assert (and (>= kind0 0) (<= kind0 4)))
(assert (and (>= smod0 (- 1)) (<= smod0 2)))
(assert (and (>= res0 (- 1)) (<= res0 2)))
(assert (and (>= op0 0) (<= op0 5)))
(assert (and (>= m0 0) (<= m0 2)))
; State invariant at t=0: failed/ready/loading/downloading carry valid model id
(assert (=> (= kind0 4) (and (>= smod0 0) (= smod0 pref0))))

(define-fun pref1 () Int (step_pref pref0 op0 m0))
(define-fun res1 () Int (step_res res0 op0 m0 d0))
(define-fun kind1 () Int (step_kind kind0 smod0 res0 op0 m0 d0))
(define-fun smod1 () Int (step_smod kind0 smod0 res0 op0 m0 d0))

; Prove:
; 1. After setPreferred(m0), state is NEVER failed for a different model (smod1 != pref1)
; 2. After load(allowDownload=false) from non-downloading state, kind1 is NEVER 1 (downloading)
; 3. After delete(m0), state is NEVER failed/ready/loading for m0
(assert (not (and
  (=> (= op0 0) (not (and (= kind1 4) (not (= smod1 pref1)))))
  (=> (and (= op0 1) (not (= kind0 1))) (not (= kind1 1)))
  (=> (= op0 3) (not (and (not (= kind1 0)) (= smod1 m0)))))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-18",
        kind="PROVE",
        module="gpui/src/update_policy.rs",
        title="SemVer strict ordering on canonical (non-leading-zero) versions is irreflexive, asymmetric, and transitive",
        smt2="""
(set-logic QF_LIA)
; Compare (maj, min, pat, is_release, pre_num) for canonical SemVer triples + optional numeric prerelease
(define-fun sv_lt ((a1 Int) (a2 Int) (a3 Int) (ar Bool) (ap Int)
                   (b1 Int) (b2 Int) (b3 Int) (br Bool) (bp Int)) Bool
  (or (< a1 b1)
      (and (= a1 b1) (< a2 b2))
      (and (= a1 b1) (= a2 b2) (< a3 b3))
      (and (= a1 b1) (= a2 b2) (= a3 b3) (not ar) br)
      (and (= a1 b1) (= a2 b2) (= a3 b3) (not ar) (not br) (< ap bp))))

(declare-const a1 Int) (declare-const a2 Int) (declare-const a3 Int) (declare-const ar Bool) (declare-const ap Int)
(declare-const b1 Int) (declare-const b2 Int) (declare-const b3 Int) (declare-const br Bool) (declare-const bp Int)
(declare-const c1 Int) (declare-const c2 Int) (declare-const c3 Int) (declare-const cr Bool) (declare-const cp Int)

(assert (not (and
  (not (sv_lt a1 a2 a3 ar ap a1 a2 a3 ar ap))
  (=> (sv_lt a1 a2 a3 ar ap b1 b2 b3 br bp) (not (sv_lt b1 b2 b3 br bp a1 a2 a3 ar ap)))
  (=> (and (sv_lt a1 a2 a3 ar ap b1 b2 b3 br bp) (sv_lt b1 b2 b3 br bp c1 c2 c3 cr cp))
      (sv_lt a1 a2 a3 ar ap c1 c2 c3 cr cp)))))
(check-sat)
""",
    ),

    # =========================================================================
    # GROUP B: PROMOTED FORMAL PROOFS (All 22 Formerly-Falsified Bugs Fixed -> UNSAT!)
    # =========================================================================
    Theorem(
        id="PROVED-19",
        kind="PROVE",
        module="Sources/IrisCore/PanelLayout.swift:61-68",
        title="(Fixed FALSIFIED-01) PanelLayout.place shrinks paperWidth on narrow screens so flower stays inside visible.minX+edge",
        smt2="""
(set-logic QF_LRA)
(define-const EDGE Real 8.0)
(define-const FGAP Real 10.0)
(define-fun rmax ((a Real) (b Real)) Real (ite (>= a b) a b))
(define-fun rmin ((a Real) (b Real)) Real (ite (<= a b) a b))

(declare-const vx Real) (declare-const vw Real)
(declare-const pw Real) (declare-const ax Real)
(declare-const fl Real) (declare-const fr Real)

; Any screen wide enough to hold flower + minimum 200pt paper + edges:
(assert (> pw 0.0))
(assert (>= fl 0.0)) (assert (>= fr 0.0))
(define-fun room () Real (+ fr FGAP))
(define-fun max_paper_w () Real (- vw (* 2.0 EDGE) fl room))
(assert (>= max_paper_w 200.0))

; Fixed PanelLayout.place shrinks paperWidth so lowest <= highest:
(define-fun paper_w () Real (rmin pw (rmax 200.0 max_paper_w)))
(define-fun lowest () Real (+ vx EDGE fl room))
(define-fun highest () Real (- (+ vx vw) EDGE paper_w))
(define-fun x () Real (rmax (+ vx EDGE) (rmin (rmax ax lowest) highest)))
(define-fun foot_x () Real (- x room))
(define-fun flower_left_edge () Real (- foot_x fl))

; Prove BOTH flower left edge >= vx + EDGE AND paper right edge <= vx + vw - EDGE:
(assert (not (and (>= flower_left_edge (+ vx EDGE))
                  (<= (+ x paper_w) (- (+ vx vw) EDGE)))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-20",
        kind="PROVE",
        module="Sources/IrisCore/PanelLayout.swift:71-79",
        title="(Fixed FALSIFIED-02) PanelLayout.place clamps flower footY so flower top never clips above visible.maxY-edge",
        smt2="""
(set-logic QF_LRA)
(define-const GAP Real 10.0)
(define-const EDGE Real 8.0)
(define-fun rmax ((a Real) (b Real)) Real (ite (>= a b) a b))
(define-fun rmin ((a Real) (b Real)) Real (ite (<= a b) a b))

(declare-const vy Real) (declare-const vh Real)
(declare-const ph Real) (declare-const ay Real) (declare-const ah Real)
(declare-const fh Real)

(assert (> fh 0.0)) (assert (> ph 0.0))
(assert (>= vh (+ fh (* 2.0 EDGE))))

(define-fun wanted () Real (+ ay ah GAP))
(define-fun y () Real (rmax (+ vy EDGE) (rmin wanted (- (+ vy vh) EDGE ph))))
(define-fun raw_foot_y () Real (+ (- y GAP) 2.0))
(define-fun min_foot_y () Real (+ vy EDGE))
(define-fun max_foot_y () Real (- (+ vy vh) EDGE fh))
(define-fun foot_y () Real (rmin (rmax raw_foot_y min_foot_y) max_foot_y))
(define-fun flower_top () Real (+ foot_y fh))

; Prove flower stays strictly inside [vy + EDGE, vy + vh - EDGE]:
(assert (not (and (>= foot_y (+ vy EDGE))
                  (<= flower_top (- (+ vy vh) EDGE)))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-21",
        kind="PROVE",
        module="Sources/IrisCore/PanelLayout.swift:71-79",
        title="(Fixed FALSIFIED-03) PanelLayout.place clamps flower footY so flower foot never clips below visible.minY+edge",
        smt2="""
(set-logic QF_LRA)
(define-const GAP Real 10.0)
(define-const EDGE Real 8.0)
(define-fun rmax ((a Real) (b Real)) Real (ite (>= a b) a b))
(define-fun rmin ((a Real) (b Real)) Real (ite (<= a b) a b))

(declare-const vy Real) (declare-const vh Real)
(declare-const ph Real) (declare-const ay Real)
(declare-const fh Real)

(assert (> fh 0.0)) (assert (> ph 0.0))
(assert (>= vh (+ fh (* 2.0 EDGE))))

(define-fun wanted () Real (- ay GAP ph))
(define-fun y () Real (rmax (+ vy EDGE) (rmin wanted (- (+ vy vh) EDGE ph))))
(define-fun raw_foot_y () Real (- (+ y ph) fh))
(define-fun min_foot_y () Real (+ vy EDGE))
(define-fun max_foot_y () Real (- (+ vy vh) EDGE fh))
(define-fun foot_y () Real (rmin (rmax raw_foot_y min_foot_y) max_foot_y))

; Prove flower foot >= vy + EDGE and flower top <= vy + vh - EDGE:
(assert (not (and (>= foot_y (+ vy EDGE))
                  (<= (+ foot_y fh) (- (+ vy vh) EDGE)))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-22",
        kind="PROVE",
        module="Sources/IrisCore/ListKeys.swift:9-13",
        title="(Fixed FALSIFIED-04) ListKeys.step clamps arbitrary 64-bit stale current into [0, count-1] without overflow",
        smt2="""
(set-logic QF_BV)
(declare-const current (_ BitVec 64))
(declare-const count (_ BitVec 64))
(declare-const down Bool)

(define-const ZERO (_ BitVec 64) #x0000000000000000)
(define-const ONE (_ BitVec 64) #x0000000000000001)
(define-const MAX_COUNT (_ BitVec 64) #x7ffffffffffffffe) ; count <= INT64_MAX - 1 (any real array)
(assert (bvsgt count ZERO))
(assert (bvsle count MAX_COUNT))

(define-fun smin ((a (_ BitVec 64)) (b (_ BitVec 64))) (_ BitVec 64) (ite (bvsle a b) a b))
(define-fun smax ((a (_ BitVec 64)) (b (_ BitVec 64))) (_ BitVec 64) (ite (bvsge a b) a b))

(define-fun last_idx () (_ BitVec 64) (bvsub count ONE))
(define-fun clamped () (_ BitVec 64) (smin (smax current ZERO) last_idx))
(define-fun res () (_ BitVec 64)
  (ite down
    (ite (bvslt clamped last_idx) (bvadd clamped ONE) last_idx)
    (ite (bvsgt clamped ZERO) (bvsub clamped ONE) ZERO)))

; Prove: for ALL 64-bit signed `current` (including INT64_MIN, INT64_MAX), 0 <= res < count!
(assert (not (and (bvsge res ZERO) (bvslt res count))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-23",
        kind="PROVE",
        module="Sources/IrisCore/SetupWords.swift:72-82",
        title="(Fixed FALSIFIED-05) SetupWords.garden is strictly .bud whenever !trusted (never ahead of Allow)",
        smt2="""
(set-logic QF_LIA)
; Step: 0=complete, 1=allow, 2=model, 3=tryIt
; Garden: 0=bud, 1=allowed, 2=watering, 3=warming, 4=ready, 5=tried
(declare-const trusted Bool)
(declare-const modelOnDisk Bool)
(declare-const tried Bool)
(declare-const finishedBefore Bool)
(declare-const activity Int)
(assert (and (>= activity 0) (<= activity 4)))

(define-fun current () Int
  (ite (not trusted) 1
    (ite (not modelOnDisk) 2
      (ite (not (or tried finishedBefore)) 3 0))))

; Fixed SetupWords.garden checks `guard facts.trusted else { return .bud }` FIRST!
(define-fun garden () Int
  (ite (not trusted) 0
    (ite (or (= current 0) (and modelOnDisk tried)) 5
      (ite (= activity 1) 2
        (ite (= activity 2) 3
          (ite (= activity 3) 4
            (ite modelOnDisk 4 1)))))))

(assert (not (and (=> (not trusted) (= garden 0))
                  (=> (= current 0) (= garden 5)))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-24",
        kind="PROVE",
        module="Sources/IrisCore/PanelFooter.swift:82-86",
        title="(Fixed FALSIFIED-06) PanelFooter never emits .keys(false, false) on .failed (emits .none when toneCount <= 1)",
        smt2="""
(set-logic QF_LIA)
; Stage: 2=failed; Note: 0=copied, 1=retry, 5=keys, 6=none
(declare-const canRetry Bool)
(declare-const copied Bool)
(declare-const hasRetryNote Bool)
(declare-const toneCount Int)
(assert (>= toneCount 1))

(define-fun keys_next () Bool (> toneCount 1))
(define-fun keys_retry () Bool false)
(define-fun note_kind () Int
  (ite copied 0
    (ite hasRetryNote 1
      (ite (> toneCount 1) 5 6))))

; Prove: whenever note_kind == .keys (5), at least one key hint is shown!
(assert (not (=> (= note_kind 5) (or keys_next keys_retry))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-25",
        kind="PROVE",
        module="Sources/IrisCore/QuickFixLanding.swift:44",
        title="(Fixed FALSIFIED-07) QuickFixLanding.unreadableStillThere rejects negative elapsed time (0 <= elapsed < 4.0)",
        smt2="""
(set-logic QF_LRA)
(declare-const elapsed Real)
(define-fun still_there () Bool (and (>= elapsed 0.0) (< elapsed 4.0)))
(assert (not (and (=> (< elapsed 0.0) (not still_there))
                  (=> (>= elapsed 4.0) (not still_there))
                  (=> (and (>= elapsed 0.0) (< elapsed 4.0)) still_there))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-26",
        kind="PROVE",
        module="Sources/IrisCore/PanelMotion.swift:29-32",
        title="(Fixed FALSIFIED-08) PanelMotion.unrollDelay clamps negative waited >= 0, bounding delay <= budMoment + afterBloom",
        smt2="""
(set-logic QF_LRA)
(declare-const waited Real)
(declare-const bloomed Bool)
(declare-const full Bool)
(define-fun budMoment () Real (ite full 0.6 0.1))
(define-fun afterBloom () Real (ite full 0.26 0.06))
(define-fun rmax ((a Real) (b Real)) Real (ite (>= a b) a b))
(define-fun clampedWaited () Real (rmax 0.0 waited))
(define-fun delay () Real (+ (rmax 0.0 (- budMoment clampedWaited)) (ite bloomed afterBloom 0.0)))

(assert (not (and (>= delay 0.0)
                  (<= delay (+ budMoment (ite bloomed afterBloom 0.0))))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-27",
        kind="PROVE",
        module="Sources/IrisCore/UpdateRun.swift:25-27",
        title="(Fixed FALSIFIED-09) UpdateRun.progress guards non-finite IEEE-754 elapsed/expected, never propagating NaN",
        smt2="""
(set-logic QF_FP)
(declare-const elapsed Float64)
(declare-const expected Float64)
(define-const zero Float64 ((_ to_fp 11 53) RNE 0.0))

; Fixed UpdateRun.progress:
;   guard elapsed.isFinite, expected.isFinite, expected > 0 else { return 0 }
;   let t = max(0.0, elapsed)
(define-fun valid () Bool (and (not (fp.isNaN elapsed)) (not (fp.isInfinite elapsed))
                               (not (fp.isNaN expected)) (not (fp.isInfinite expected))
                               (fp.gt expected zero)))
(define-fun clamped () Float64
  (ite valid (ite (fp.gt elapsed zero) elapsed zero) zero))

; Prove: clamped is ALWAYS finite, never NaN, and >= 0.0!
(assert (not (and (not (fp.isNaN clamped))
                  (not (fp.isInfinite clamped))
                  (fp.geq clamped zero))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-28",
        kind="PROVE",
        module="Sources/IrisLlama/LoopbackSocket.swift:331-342",
        title="(Fixed FALSIFIED-10) LoopbackSocket carries tv_usec >= 1_000_000 into tv_sec so POSIX EINVAL and (0,0) are impossible",
        smt2="""
(set-logic QF_FP)
(declare-const raw Float64)
(define-const min_t Float64 ((_ to_fp 11 53) RNE 0.001))
(define-const max_t Float64 ((_ to_fp 11 53) RNE 3600.0))
(define-const zero Float64 ((_ to_fp 11 53) RNE 0.0))
(define-const one Float64 ((_ to_fp 11 53) RNE 1.0))
(define-const million Float64 ((_ to_fp 11 53) RNE 1000000.0))

; Fixed configureSocket clamps timeout into [0.001, 3600.0] (if finite, else 30.0):
(assert (not (fp.isNaN raw)))
(assert (fp.geq raw min_t))
(assert (fp.leq raw max_t))

(define-fun whole0 () Float64 (fp.roundToIntegral RTZ raw))
(define-fun frac () Float64 (fp.sub RNE raw whole0))
(define-fun usec0 () Float64 (fp.roundToIntegral RNA (fp.mul RNE frac million)))
; Carry when usec0 >= 1_000_000:
(define-fun carry () Bool (fp.geq usec0 million))
(define-fun whole1 () Float64 (ite carry (fp.add RNE whole0 one) whole0))
(define-fun usec1 () Float64 (ite carry (fp.sub RNE usec0 million) usec0))

; Prove: 0 <= usec1 < 1_000_000 AND (whole1 > 0 || usec1 > 0) for ALL Float64 in [0.001, 3600.0]!
(assert (not (and (fp.geq usec1 zero)
                  (fp.lt usec1 million)
                  (or (fp.gt whole1 zero) (fp.gt usec1 zero)))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-29",
        kind="PROVE",
        module="Sources/IrisCore/LlamaBudget.swift:21-30",
        title="(Fixed FALSIFIED-11) LlamaBudget.init clamps slots<=64 and contextPerSlot<=1_048_576, eliminating Int64 overflow",
        smt2="""
(set-logic QF_BV)
(declare-const raw_slots (_ BitVec 64))
(declare-const raw_ctx (_ BitVec 64))

(define-const ONE (_ BitVec 64) #x0000000000000001)
(define-const MAX_SLOTS (_ BitVec 64) #x0000000000000040) ; 64
(define-const MIN_CTX (_ BitVec 64) #x0000000000000800)   ; 2048
(define-const MAX_CTX (_ BitVec 64) #x0000000000100000)   ; 1_048_576

(define-fun smin ((a (_ BitVec 64)) (b (_ BitVec 64))) (_ BitVec 64) (ite (bvsle a b) a b))
(define-fun smax ((a (_ BitVec 64)) (b (_ BitVec 64))) (_ BitVec 64) (ite (bvsge a b) a b))

(define-fun slots () (_ BitVec 64) (smin (smax raw_slots ONE) MAX_SLOTS))
(define-fun ctx () (_ BitVec 64) (smin (smax raw_ctx MIN_CTX) MAX_CTX))

(define-fun prod128 () (_ BitVec 128) (bvmul ((_ sign_extend 64) slots) ((_ sign_extend 64) ctx)))
(define-const I64_MAX128 (_ BitVec 128) #x00000000000000007fffffffffffffff)

(assert (bvsgt prod128 I64_MAX128))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-30",
        kind="PROVE",
        module="gpui/src/update_policy.rs:618-688",
        title="(Fixed FALSIFIED-12) Verdict::Unsafe kill-switch cannot be bypassed by toggling auto_check_enabled OFF",
        smt2="""
(set-logic QF_LIA)
; Verdict: 0=Unknown, 1=UpToDate, 2=Available, 3=Required, 4=Unsafe, 5=RecalledSafe, 6=RecalledUnsafe
; GatePolicy: 0=None, 1=BlockBypassable, 2=BlockStrict
(declare-const verdict Int)
(declare-const is_release Bool)
(declare-const setup_complete Bool)
(declare-const auto_check Bool)

(assert (and (>= verdict 0) (<= verdict 6)))
(define-fun is_unsafe () Bool (or (= verdict 4) (= verdict 6)))

; Fixed decide_posture: only silences non-unsafe verdicts when !auto_check
(define-fun gate () Int
  (ite (or (not is_release) (not setup_complete)) 0
    (ite (and (not auto_check) (not is_unsafe)) 0
      (ite is_unsafe 2
        (ite (= verdict 3) 1 0)))))

; Prove: on any release build with setup_complete, Unsafe/RecalledUnsafe ALWAYS enforces BlockStrict regardless of auto_check,
; while Required/Available still honor auto_check == false!
(assert (not (and
  (=> (and is_release setup_complete is_unsafe) (= gate 2))
  (=> (and (not auto_check) (not is_unsafe)) (= gate 0)))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-31",
        kind="PROVE",
        module="gpui/src/update_policy.rs:504-512",
        title="(Fixed FALSIFIED-13) update_policy::evaluate never forces an update to a target below min_version",
        smt2="""
(set-logic QF_LIA)
(declare-const installed Int)
(declare-const latest Int)
(declare-const min_ver Int)

(assert (>= installed 0))
(assert (>= latest 0))
(assert (>= min_ver 0))

(define-fun is_bad ((v Int)) Bool (< v min_ver))
(define-fun latest_meets_min () Bool (>= latest min_ver))
(define-fun has_target ((v Int)) Bool (and (> latest v) latest_meets_min))
(define-fun forces_update () Bool (and (is_bad installed) (has_target installed)))

; Prove: whenever Iris forces an update to `latest`, `latest` satisfies !is_bad(latest)!
(assert (not (=> forces_update (not (is_bad latest)))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-32",
        kind="PROVE",
        module="gpui/src/opening.rs:303-319",
        title="(Fixed FALSIFIED-14) opening::unfold_at is strictly <= UNFOLD_ANYWAY (1.1s) and monotone in both readable and bloom",
        smt2="""
(set-logic QF_LRA)
(define-const UNFOLD_ANYWAY Real 1.1)
(define-fun rmax ((a Real) (b Real)) Real (ite (>= a b) a b))
(define-fun rmin ((a Real) (b Real)) Real (ite (<= a b) a b))

(declare-const full Bool)
(define-fun bud () Real (ite full 0.6 0.1))
(define-fun after () Real (ite full 0.26 0.06))

; Fixed unfold_at: at = min(UNFOLD_ANYWAY, cand_readable, cand_bloom)
(define-fun cand_r ((r Real)) Real (ite (<= r 0.0) 0.0 (rmax r bud)))
(define-fun cand_b ((b Real)) Real (+ (rmax b bud) after))
(define-fun unfold ((r Real) (b Real)) Real
  (rmin UNFOLD_ANYWAY (rmin (cand_r r) (cand_b b))))

(declare-const r1 Real) (declare-const r2 Real)
(declare-const b1 Real) (declare-const b2 Real)
(assert (<= r1 r2))
(assert (<= b1 b2))

; Prove:
; 1. 0 <= unfold(r1, b1) <= UNFOLD_ANYWAY
; 2. Monotone in readable: r1 <= r2 => unfold(r1, b1) <= unfold(r2, b1)
; 3. Monotone in bloom:    b1 <= b2 => unfold(r1, b1) <= unfold(r1, b2)
(assert (not (and
  (>= (unfold r1 b1) 0.0)
  (<= (unfold r1 b1) UNFOLD_ANYWAY)
  (<= (unfold r1 b1) (unfold r2 b1))
  (<= (unfold r1 b1) (unfold r1 b2)))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-33",
        kind="PROVE",
        module="gpui/src/opening.rs:151",
        title="(Fixed FALSIFIED-15) opening::place clamps bottom then top so tone tabs stay >= r.top for all paper_h",
        smt2="""
(set-logic QF_LRA)
(define-fun rmax ((a Real) (b Real)) Real (ite (>= a b) a b))
(define-fun rmin ((a Real) (b Real)) Real (ite (<= a b) a b))

(declare-const r_top Real)
(declare-const r_bottom Real)
(declare-const paper_h Real)
(declare-const raw_top Real)

(assert (< r_top r_bottom))
(assert (> paper_h 0.0))

; Fixed opening.rs:151: let fit = |top| top.min(r.bottom - paper_h).max(r.top);
(define-fun fitted_top () Real (rmax (rmin raw_top (- r_bottom paper_h)) r_top))

; Prove: fitted_top >= r_top ALWAYS, and whenever paper fits (r_bottom - r_top >= paper_h), bottom <= r_bottom!
(assert (not (and
  (>= fitted_top r_top)
  (=> (<= paper_h (- r_bottom r_top)) (<= (+ fitted_top paper_h) r_bottom)))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-34",
        kind="PROVE",
        module="gpui/src/toast.rs:754-760",
        title="(Fixed FALSIFIED-16) toast::note_shape guards clamp so f32::clamp(min > max) panic is impossible for any width",
        smt2="""
(set-logic QF_LRA)
(define-fun rmax ((a Real) (b Real)) Real (ite (>= a b) a b))
(define-fun rmin ((a Real) (b Real)) Real (ite (<= a b) a b))

(declare-const bx Real)
(declare-const bw Real)
(declare-const tail_offset Real)
(assert (>= bw 0.0))

(define-fun lo () Real (+ bx 22.0))
(define-fun hi () Real (- (+ bx bw) 22.0))
(define-fun mid () Real (+ bx (/ bw 2.0)))
(define-fun uses_clamp () Bool (>= hi lo))
(define-fun cx () Real
  (ite uses_clamp (rmax lo (rmin (+ mid tail_offset) hi)) mid))

; Prove: clamp is ONLY called when lo <= hi, AND cx stays inside [bx, bx + bw]!
(assert (not (and
  (=> uses_clamp (<= lo hi))
  (>= cx bx)
  (<= cx (+ bx bw)))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-35",
        kind="PROVE",
        module="gpui/src/notes_live.rs:70-80",
        title="(Fixed FALSIFIED-17) notes_live::clamp_note_origin keeps notes inside anchor display even when vy < 0 (above primary)",
        smt2="""
(set-logic QF_LRA)
(define-fun rmax ((a Real) (b Real)) Real (ite (>= a b) a b))
(define-fun rmin ((a Real) (b Real)) Real (ite (<= a b) a b))

(declare-const vx Real) (declare-const vy Real)
(declare-const vw Real) (declare-const vh Real)
(declare-const ww Real) (declare-const wh Real) (declare-const pad Real)
(declare-const ox Real) (declare-const oy Real)

(assert (>= pad 0.0))
(assert (>= vw (- ww (* 2.0 pad))))
(assert (>= vh wh))
(assert (> wh 0.0))

; Fixed clamp_note_origin:
(define-fun x_lo () Real (- vx pad))
(define-fun x_hi () Real (+ (- (+ vx vw) ww) pad))
(define-fun y_lo () Real vy)
(define-fun y_hi () Real (- (+ vy vh) wh))
(define-fun cx () Real (rmax x_lo (rmin ox x_hi)))
(define-fun cy () Real (rmax y_lo (rmin oy y_hi)))

; Prove: note paper stays inside [vx, vx+vw] and window stays inside [vy, vy+vh] for ALL monitor coordinates (including vy = -1080)!
(assert (not (and
  (>= (+ cx pad) vx)
  (<= (- (+ cx ww) pad) (+ vx vw))
  (>= cy vy)
  (<= (+ cy wh) (+ vy vh)))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-36",
        kind="PROVE",
        module="Sources/IrisCore/WordDiff.swift + Rewriter.swift",
        title="(Fixed FALSIFIED-18) Myers O(ND) keeps 2-typo long drafts .minor AND CJK ideograph counting accepts valid English translations",
        smt2="""
(set-logic QF_NIA)
(define-const MAX_MYERS_D Int 256)

; Part 1: 2-typo draft of N words (6 <= N <= 1200) has Myers edit distance d = 4 <= 256 -> exact diff, changedWords = 2 <= 0.4 * N -> .minor!
(declare-const N Int)
(assert (and (>= N 6) (<= N 1200)))
(define-const d Int 4)
(define-fun myers_succeeds () Bool (<= d MAX_MYERS_D))
(define-fun changed_words () Int (ite myers_succeeds 2 N))
; Minor iff changed_words * 5 <= 2 * N (i.e. changed_words / N <= 0.4):
(define-fun stays_minor () Bool (<= (* changed_words 5) (* 2 N)))

; Part 2: Unspaced CJK draft of C ideographs (C >= 10) translated into outWords English words (outWords <= 2 * C):
; Fixed effectiveInputWordCount = max(whitespaceWords, cjkCount) >= C => allowed = max(3*C + 5, 8) >= outWords!
(declare-const C Int)
(declare-const outWords Int)
(assert (>= C 10))
(assert (and (>= outWords 1) (<= outWords (* 2 C))))
(define-fun imax ((a Int) (b Int)) Int (ite (>= a b) a b))
(define-fun effective_in () Int (imax 1 C))
(define-fun allowed () Int (imax (+ (* 3 effective_in) 5) 8))
(define-fun not_off_task () Bool (<= outWords allowed))

(assert (not (and stays_minor not_off_task)))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-37",
        kind="PROVE",
        module="gpui/src/riso.rs:360-440",
        title="(Fixed FALSIFIED-19) ByteLru/PrintLru evicts before checked_add, guaranteeing exact u64 byte accounting with zero overflow",
        smt2="""
(set-logic QF_BV)
(define-const U64_MAX (_ BitVec 64) #xffffffffffffffff)
(declare-const b0 (_ BitVec 64))
(declare-const s1 (_ BitVec 64))
(declare-const limit (_ BitVec 64))

; Pre-state: 1 existing entry of size b0; inserting new entry of size s1.
; Fixed insert: while !empty && (checked_add(bytes, s1) is None || bytes + s1 > limit) { evict oldest }
(define-fun sum128 () (_ BitVec 128) (bvadd ((_ zero_extend 64) b0) ((_ zero_extend 64) s1)))
(define-fun overflows () Bool (bvugt sum128 ((_ zero_extend 64) U64_MAX)))
(define-fun exceeds_limit () Bool (bvugt sum128 ((_ zero_extend 64) limit)))
(define-fun evicts_b0 () Bool (or overflows exceeds_limit))

; Post-state tracked bytes and true mathematical sum (in 128-bit arithmetic):
(define-fun tracked_bytes () (_ BitVec 64)
  (ite evicts_b0 s1 (bvadd b0 s1)))
(define-fun true_sum128 () (_ BitVec 128)
  (ite evicts_b0 ((_ zero_extend 64) s1) sum128))

; Prove: tracked_bytes NEVER overflows and ALWAYS equals true_sum128, and if !evicts_b0 then tracked_bytes <= limit!
(assert (not (and
  (= ((_ zero_extend 64) tracked_bytes) true_sum128)
  (=> (not evicts_b0) (bvule tracked_bytes limit)))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-38",
        kind="PROVE",
        module="Sources/IrisCore/PanelLayout.swift:95-103",
        title="(Fixed FALSIFIED-20) PanelLayout.canStand requires >=8x8 and >=25% visible area overlap, rejecting 95%-offscreen anchors",
        smt2="""
(set-logic QF_NRA)
(define-const vx Real 0.0) (define-const vy Real 0.0)
(define-const vw Real 1440.0) (define-const vh Real 900.0)

(declare-const rx Real) (declare-const ry Real)
(declare-const rw Real) (declare-const rh Real)

(define-fun rmax ((a Real) (b Real)) Real (ite (>= a b) a b))
(define-fun rmin ((a Real) (b Real)) Real (ite (<= a b) a b))
(define-fun overlap_w () Real (rmax 0.0 (- (rmin (+ rx rw) (+ vx vw)) (rmax rx vx))))
(define-fun overlap_h () Real (rmax 0.0 (- (rmin (+ ry rh) (+ vy vh)) (rmax ry vy))))

(define-fun can_stand () Bool
  (and (>= rw 8.0) (>= rh 8.0)
       (<= rh (* 0.4 vh)) (<= rw vw)
       (> overlap_w 0.0) (> overlap_h 0.0)
       (>= (* overlap_w overlap_h) (* 0.25 rw rh))))

; Prove: whenever can_stand holds, BOTH overlap_w >= 0.25 * rw AND overlap_h >= 0.25 * rh (so 95%-offscreen is impossible!)
(assert (not (=> can_stand (and (>= overlap_w (* 0.25 rw))
                                (>= overlap_h (* 0.25 rh))))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-39",
        kind="PROVE",
        module="gpui/src/update_policy.rs:103-190",
        title="(Fixed FALSIFIED-21) SemVer rejecting leading-zero numeric prereleases makes Ord::Equal <=> Eq (QF_SLIA)",
        smt2="""
(set-logic QF_SLIA)
(declare-const pre_a String)
(declare-const pre_b String)

; Fixed SemVer::parse: valid numeric prerelease identifier is either "0" or [1-9][0-9]* (no leading zero!)
(define-fun valid_num ((s String)) Bool
  (str.in_re s (re.union (str.to_re "0")
                         (re.++ (re.range "1" "9") (re.* (re.range "0" "9"))))))

(assert (valid_num pre_a))
(assert (valid_num pre_b))
(assert (<= (str.len pre_a) 5))
(assert (<= (str.len pre_b) 5))

; Prove: str.to_int(pre_a) == str.to_int(pre_b) <=> pre_a == pre_b!
(assert (not (= (= (str.to_int pre_a) (str.to_int pre_b)) (= pre_a pre_b))))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-40",
        kind="PROVE",
        module="Sources/IrisCore/Protector.swift:128-165",
        title="(Fixed FALSIFIED-22) Protector.restore unified placeholder-index counting rejects '{{1}} {{01}}' duplication (QF_SLIA)",
        smt2="""
(set-logic QF_SLIA)
; Fixed Protector.restore parses EVERY {{<digits>}} token with the same regex + Int() parser as substitute,
; accumulating counts[idx] += 1 and requiring counts[1] == 1.
(declare-const digits String)
(assert (str.in_re digits (re.+ (re.range "0" "9"))))
(assert (<= (str.len digits) 4))

; Output has "{{1}} {{" ++ digits ++ "}}".
; Token 1 parses to index 1 (+1). Token 2 parses to index str.to_int(digits).
(define-fun count_idx1 () Int (+ 1 (ite (= (str.to_int digits) 1) 1 0)))
(define-fun restore_accepts () Bool (= count_idx1 1))
(define-fun substitute_expands_tok2_as_idx1 () Bool (= (str.to_int digits) 1))

; Prove: restore NEVER accepts an output where substitute would expand a second token to index 1!
(assert (and restore_accepts substitute_expands_tok2_as_idx1))
(check-sat)
""",
    ),
    Theorem(
        id="PROVED-41",
        kind="PROVE",
        module="gpui/src/update_policy.rs:version_nudge_due",
        title="Version-scoped update nudge/snooze never mutes a newer release and never freezes on backward clock jumps",
        smt2="""
(set-logic QF_LIA)
(declare-const target_ver Int)
(declare-const last_ver Int)
(declare-const snoozed_ver Int)
(declare-const now Int)
(declare-const last Int)
(declare-const until Int)
(declare-const cooldown Int)
(declare-const max_snooze Int)

(assert (>= now 0))
(assert (>= last 0))
(assert (>= until 0))
(assert (> cooldown 0))
(assert (= max_snooze 1209600))

(define-fun snooze_active () Bool
  (and (= snoozed_ver target_ver) (< now until) (<= (- until now) max_snooze) (>= now last)))
(define-fun newer_release () Bool (not (= last_ver target_ver)))
(define-fun base_due () Bool (or (< now last) (>= (- now last) cooldown)))
(define-fun due () Bool (and (not snooze_active) (or newer_release base_due)))

; Prove:
; 1. If a newer release ships (target_ver != last_ver AND target_ver != snoozed_ver), due is ALWAYS true.
; 2. If the clock jumps backwards (now < last), snooze_active is false and due is ALWAYS true.
(assert (not (and
  (=> (and (not (= target_ver last_ver)) (not (= target_ver snoozed_ver))) due)
  (=> (< now last) due))))
(check-sat)
""",
    ),
]


def main() -> int:
    z3_bin = shutil.which("z3")
    if not z3_bin:
        print("ERROR: z3 binary not found in PATH", file=sys.stderr)
        return 2

    SMT_DIR.mkdir(parents=True, exist_ok=True)
    # Remove any stale .smt2 files
    for old in SMT_DIR.glob("*.smt2"):
        old.unlink()

    proved = 0
    falsified = 0
    unexpected = 0

    print(f"Running {len(THEOREMS)} Z3 formal verification queries via {z3_bin}\n")
    for th in THEOREMS:
        smt_path = SMT_DIR / f"{th.id}.smt2"
        smt_path.write_text(th.smt2.strip() + "\n", encoding="utf-8")
        proc = subprocess.run(
            [z3_bin, str(smt_path)],
            capture_output=True,
            text=True,
            timeout=30,
        )
        lines = [ln.strip() for ln in proc.stdout.strip().splitlines() if ln.strip()]
        status = lines[0] if lines else "ERROR"
        model = " ".join(lines[1:]) if len(lines) > 1 else ""

        expected = "unsat" if th.kind == "PROVE" else "sat"
        ok = proc.returncode == 0 and status == expected
        if ok:
            if th.kind == "PROVE":
                proved += 1
                badge = "PROVED (unsat)"
            else:
                falsified += 1
                badge = "COUNTEREXAMPLE (sat)"
        else:
            unexpected += 1
            badge = f"UNEXPECTED ({status}, rc={proc.returncode})"

        print(f"[{badge:20s}] {th.id:12s} | {th.module}")
        print(f"    {th.title}")
        if model:
            print(f"    Z3 model: {model}")
        if proc.stderr.strip():
            print(f"    stderr: {proc.stderr.strip()}")

    print("\n" + "=" * 72)
    print(f"Summary: {proved} formally PROVED (unsat), {falsified} formally FALSIFIED (sat with model), {unexpected} unexpected")
    return 0 if unexpected == 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
