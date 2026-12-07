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
