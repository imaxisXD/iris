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
