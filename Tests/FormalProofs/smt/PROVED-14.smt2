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
