(set-logic QF_NRA)
(define-const vx Real 0.0) (define-const vy Real 0.0)
(define-const vw Real 1440.0) (define-const vh Real 900.0)

(declare-const rx Real) (declare-const ry Real)
(declare-const rw Real) (declare-const rh Real)

(define-fun rmax ((a Real) (b Real)) Real (ite (>= a b) a b))
(define-fun rmin ((a Real) (b Real)) Real (ite (<= a b) a b))
(define-fun overlap_w () Real (rmax 0.0 (- (rmin (+ rx rw) (+ vx vw)) (rmax rx vx))))
(define-fun overlap_h () Real (rmax 0.0 (- (rmin (+ ry rh) (+ vy vh)) (rmax ry vy))))

(define-fun can_stand () Bool
  (and (>= rw 8.0) (>= rh 8.0)
       (<= rh (* 0.4 vh)) (<= rw vw)
       (> overlap_w 0.0) (> overlap_h 0.0)
       (>= (* overlap_w overlap_h) (* 0.25 rw rh))))

; Prove: whenever can_stand holds, BOTH overlap_w >= 0.25 * rw AND overlap_h >= 0.25 * rh (so 95%-offscreen is impossible!)
(assert (not (=> can_stand (and (>= overlap_w (* 0.25 rw))
                                (>= overlap_h (* 0.25 rh))))))
(check-sat)
