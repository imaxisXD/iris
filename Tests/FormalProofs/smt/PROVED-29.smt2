(set-logic QF_BV)
(declare-const raw_slots (_ BitVec 64))
(declare-const raw_ctx (_ BitVec 64))

(define-const ONE (_ BitVec 64) #x0000000000000001)
(define-const MAX_SLOTS (_ BitVec 64) #x0000000000000040) ; 64
(define-const MIN_CTX (_ BitVec 64) #x0000000000000800)   ; 2048
(define-const MAX_CTX (_ BitVec 64) #x0000000000100000)   ; 1_048_576

(define-fun smin ((a (_ BitVec 64)) (b (_ BitVec 64))) (_ BitVec 64) (ite (bvsle a b) a b))
(define-fun smax ((a (_ BitVec 64)) (b (_ BitVec 64))) (_ BitVec 64) (ite (bvsge a b) a b))

(define-fun slots () (_ BitVec 64) (smin (smax raw_slots ONE) MAX_SLOTS))
(define-fun ctx () (_ BitVec 64) (smin (smax raw_ctx MIN_CTX) MAX_CTX))

(define-fun prod128 () (_ BitVec 128) (bvmul ((_ sign_extend 64) slots) ((_ sign_extend 64) ctx)))
(define-const I64_MAX128 (_ BitVec 128) #x00000000000000007fffffffffffffff)

(assert (bvsgt prod128 I64_MAX128))
(check-sat)
