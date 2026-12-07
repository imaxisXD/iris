(set-logic QF_LRA)
(define-fun rmax ((a Real) (b Real)) Real (ite (>= a b) a b))
(define-fun rmin ((a Real) (b Real)) Real (ite (<= a b) a b))

(declare-const bx Real)
(declare-const bw Real)
(declare-const tail_offset Real)
(assert (>= bw 0.0))

(define-fun lo () Real (+ bx 22.0))
(define-fun hi () Real (- (+ bx bw) 22.0))
(define-fun mid () Real (+ bx (/ bw 2.0)))
(define-fun uses_clamp () Bool (>= hi lo))
(define-fun cx () Real
  (ite uses_clamp (rmax lo (rmin (+ mid tail_offset) hi)) mid))

; Prove: clamp is ONLY called when lo <= hi, AND cx stays inside [bx, bx + bw]!
(assert (not (and
  (=> uses_clamp (<= lo hi))
  (>= cx bx)
  (<= cx (+ bx bw)))))
(check-sat)
