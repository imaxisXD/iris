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
