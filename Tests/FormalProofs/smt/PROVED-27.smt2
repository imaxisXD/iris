(set-logic QF_FP)
(declare-const elapsed Float64)
(declare-const expected Float64)
(define-const zero Float64 ((_ to_fp 11 53) RNE 0.0))

; Fixed UpdateRun.progress:
;   guard elapsed.isFinite, expected.isFinite, expected > 0 else { return 0 }
;   let t = max(0.0, elapsed)
(define-fun valid () Bool (and (not (fp.isNaN elapsed)) (not (fp.isInfinite elapsed))
                               (not (fp.isNaN expected)) (not (fp.isInfinite expected))
                               (fp.gt expected zero)))
(define-fun clamped () Float64
  (ite valid (ite (fp.gt elapsed zero) elapsed zero) zero))

; Prove: clamped is ALWAYS finite, never NaN, and >= 0.0!
(assert (not (and (not (fp.isNaN clamped))
                  (not (fp.isInfinite clamped))
                  (fp.geq clamped zero))))
(check-sat)
