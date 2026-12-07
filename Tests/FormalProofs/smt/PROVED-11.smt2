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
