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
