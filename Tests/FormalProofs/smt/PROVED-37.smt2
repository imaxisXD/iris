(set-logic QF_BV)
(define-const U64_MAX (_ BitVec 64) #xffffffffffffffff)
(declare-const b0 (_ BitVec 64))
(declare-const s1 (_ BitVec 64))
(declare-const limit (_ BitVec 64))

; Pre-state: 1 existing entry of size b0; inserting new entry of size s1.
; Fixed insert: while !empty && (checked_add(bytes, s1) is None || bytes + s1 > limit) { evict oldest }
(define-fun sum128 () (_ BitVec 128) (bvadd ((_ zero_extend 64) b0) ((_ zero_extend 64) s1)))
(define-fun overflows () Bool (bvugt sum128 ((_ zero_extend 64) U64_MAX)))
(define-fun exceeds_limit () Bool (bvugt sum128 ((_ zero_extend 64) limit)))
(define-fun evicts_b0 () Bool (or overflows exceeds_limit))

; Post-state tracked bytes and true mathematical sum (in 128-bit arithmetic):
(define-fun tracked_bytes () (_ BitVec 64)
  (ite evicts_b0 s1 (bvadd b0 s1)))
(define-fun true_sum128 () (_ BitVec 128)
  (ite evicts_b0 ((_ zero_extend 64) s1) sum128))

; Prove: tracked_bytes NEVER overflows and ALWAYS equals true_sum128, and if !evicts_b0 then tracked_bytes <= limit!
(assert (not (and
  (= ((_ zero_extend 64) tracked_bytes) true_sum128)
  (=> (not evicts_b0) (bvule tracked_bytes limit)))))
(check-sat)
