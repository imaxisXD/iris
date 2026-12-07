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
