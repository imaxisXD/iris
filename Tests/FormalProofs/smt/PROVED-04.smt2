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
