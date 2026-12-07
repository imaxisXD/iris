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
