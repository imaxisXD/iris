(set-logic QF_LRA)
(define-const MARGIN Real 8.0)
(define-const TAIL_INSET Real 22.0)
(define-fun rmax ((a Real) (b Real)) Real (ite (>= a b) a b))
(define-fun rmin ((a Real) (b Real)) Real (ite (<= a b) a b))
(define-fun clamp ((v Real) (lo Real) (hi Real)) Real (rmax lo (rmin v hi)))

(declare-const vx Real) (declare-const vw Real)
(declare-const slip_w Real) (declare-const anchor_cx Real)

(assert (>= slip_w 220.0))
(assert (>= vw (+ slip_w (* 2.0 MARGIN))))

(define-fun paper_x () Real
  (clamp (- anchor_cx (/ slip_w 2.0)) (+ vx MARGIN) (- (+ vx vw) MARGIN slip_w)))
(define-fun max_off () Real (- (/ slip_w 2.0) TAIL_INSET))
(define-fun tail_off () Real
  (clamp (- anchor_cx (+ paper_x (/ slip_w 2.0))) (- max_off) max_off))
(define-fun tail_cx () Real (+ (/ slip_w 2.0) tail_off))

(assert (not (and
  (>= paper_x (+ vx MARGIN))
  (<= (+ paper_x slip_w) (- (+ vx vw) MARGIN))
  (>= tail_cx TAIL_INSET)
  (<= tail_cx (- slip_w TAIL_INSET)))))
(check-sat)
