(set-logic QF_BV)
(declare-const current (_ BitVec 64))
(declare-const count (_ BitVec 64))
(declare-const down Bool)

(define-const ZERO (_ BitVec 64) #x0000000000000000)
(define-const ONE (_ BitVec 64) #x0000000000000001)
(define-const MAX_COUNT (_ BitVec 64) #x7ffffffffffffffe) ; count <= INT64_MAX - 1 (any real array)
(assert (bvsgt count ZERO))
(assert (bvsle count MAX_COUNT))

(define-fun smin ((a (_ BitVec 64)) (b (_ BitVec 64))) (_ BitVec 64) (ite (bvsle a b) a b))
(define-fun smax ((a (_ BitVec 64)) (b (_ BitVec 64))) (_ BitVec 64) (ite (bvsge a b) a b))

(define-fun last_idx () (_ BitVec 64) (bvsub count ONE))
(define-fun clamped () (_ BitVec 64) (smin (smax current ZERO) last_idx))
(define-fun res () (_ BitVec 64)
  (ite down
    (ite (bvslt clamped last_idx) (bvadd clamped ONE) last_idx)
    (ite (bvsgt clamped ZERO) (bvsub clamped ONE) ZERO)))

; Prove: for ALL 64-bit signed `current` (including INT64_MIN, INT64_MAX), 0 <= res < count!
(assert (not (and (bvsge res ZERO) (bvslt res count))))
(check-sat)
