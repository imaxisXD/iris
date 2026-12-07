(set-logic QF_FP)
(declare-const raw Float64)
(define-const min_t Float64 ((_ to_fp 11 53) RNE 0.001))
(define-const max_t Float64 ((_ to_fp 11 53) RNE 3600.0))
(define-const zero Float64 ((_ to_fp 11 53) RNE 0.0))
(define-const one Float64 ((_ to_fp 11 53) RNE 1.0))
(define-const million Float64 ((_ to_fp 11 53) RNE 1000000.0))

; Fixed configureSocket clamps timeout into [0.001, 3600.0] (if finite, else 30.0):
(assert (not (fp.isNaN raw)))
(assert (fp.geq raw min_t))
(assert (fp.leq raw max_t))

(define-fun whole0 () Float64 (fp.roundToIntegral RTZ raw))
(define-fun frac () Float64 (fp.sub RNE raw whole0))
(define-fun usec0 () Float64 (fp.roundToIntegral RNA (fp.mul RNE frac million)))
; Carry when usec0 >= 1_000_000:
(define-fun carry () Bool (fp.geq usec0 million))
(define-fun whole1 () Float64 (ite carry (fp.add RNE whole0 one) whole0))
(define-fun usec1 () Float64 (ite carry (fp.sub RNE usec0 million) usec0))

; Prove: 0 <= usec1 < 1_000_000 AND (whole1 > 0 || usec1 > 0) for ALL Float64 in [0.001, 3600.0]!
(assert (not (and (fp.geq usec1 zero)
                  (fp.lt usec1 million)
                  (or (fp.gt whole1 zero) (fp.gt usec1 zero)))))
(check-sat)
