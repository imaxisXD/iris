(set-logic QF_NIA)
(define-const MAX_CELLS Int 4000000)
(define-const INT32_MAX Int 2147483647)

(declare-const aMid Int)
(declare-const bMid Int)
(assert (>= aMid 1))
(assert (>= bMid 1))

; Guard passed (falls into DP branch):
(assert (<= (+ aMid 1) (div MAX_CELLS (+ bMid 1))))

; Prove: (aMid + 1) * (bMid + 1) <= 4_000_000 AND max possible LCS value min(aMid, bMid) <= INT32_MAX
(define-fun min_ab () Int (ite (<= aMid bMid) aMid bMid))
(assert (not (and
  (<= (* (+ aMid 1) (+ bMid 1)) MAX_CELLS)
  (<= min_ab INT32_MAX)
  (<= (* (+ aMid 1) (+ bMid 1)) INT32_MAX))))
(check-sat)
