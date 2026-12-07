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
