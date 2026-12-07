(set-logic QF_LRA)
(define-const EDGE Real 8.0)
(define-const FGAP Real 10.0)
(define-fun rmax ((a Real) (b Real)) Real (ite (>= a b) a b))
(define-fun rmin ((a Real) (b Real)) Real (ite (<= a b) a b))

(declare-const vx Real) (declare-const vw Real)
(declare-const pw Real) (declare-const ax Real)
(declare-const fl Real) (declare-const fr Real)

; Any screen wide enough to hold flower + minimum 200pt paper + edges:
(assert (> pw 0.0))
(assert (>= fl 0.0)) (assert (>= fr 0.0))
(define-fun room () Real (+ fr FGAP))
(define-fun max_paper_w () Real (- vw (* 2.0 EDGE) fl room))
(assert (>= max_paper_w 200.0))

; Fixed PanelLayout.place shrinks paperWidth so lowest <= highest:
(define-fun paper_w () Real (rmin pw (rmax 200.0 max_paper_w)))
(define-fun lowest () Real (+ vx EDGE fl room))
(define-fun highest () Real (- (+ vx vw) EDGE paper_w))
(define-fun x () Real (rmax (+ vx EDGE) (rmin (rmax ax lowest) highest)))
(define-fun foot_x () Real (- x room))
(define-fun flower_left_edge () Real (- foot_x fl))

; Prove BOTH flower left edge >= vx + EDGE AND paper right edge <= vx + vw - EDGE:
(assert (not (and (>= flower_left_edge (+ vx EDGE))
                  (<= (+ x paper_w) (- (+ vx vw) EDGE)))))
(check-sat)
