(set-logic QF_LRA)
(define-fun rmax ((a Real) (b Real)) Real (ite (>= a b) a b))
(define-fun rmin ((a Real) (b Real)) Real (ite (<= a b) a b))

(declare-const vx Real) (declare-const vy Real)
(declare-const vw Real) (declare-const vh Real)
(declare-const ww Real) (declare-const wh Real) (declare-const pad Real)
(declare-const ox Real) (declare-const oy Real)

(assert (>= pad 0.0))
(assert (>= vw (- ww (* 2.0 pad))))
(assert (>= vh wh))
(assert (> wh 0.0))

; Fixed clamp_note_origin:
(define-fun x_lo () Real (- vx pad))
(define-fun x_hi () Real (+ (- (+ vx vw) ww) pad))
(define-fun y_lo () Real vy)
(define-fun y_hi () Real (- (+ vy vh) wh))
(define-fun cx () Real (rmax x_lo (rmin ox x_hi)))
(define-fun cy () Real (rmax y_lo (rmin oy y_hi)))

; Prove: note paper stays inside [vx, vx+vw] and window stays inside [vy, vy+vh] for ALL monitor coordinates (including vy = -1080)!
(assert (not (and
  (>= (+ cx pad) vx)
  (<= (- (+ cx ww) pad) (+ vx vw))
  (>= cy vy)
  (<= (+ cy wh) (+ vy vh)))))
(check-sat)
