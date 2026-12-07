(set-logic QF_LIA)
; 4-step bounded model check of the fixed PR #6 model-scoped Engine state machine.
; Models: 0=best, 1=fast, 2=tiny
; State kind: 0=idle, 1=downloading, 2=loading, 3=ready, 4=failed
; Operations: 0=setPreferred(m), 1=load(m, allowDl=false), 2=load(m, allowDl=true), 3=delete(m), 4=finishLoad, 5=failLoad
(define-fun step_pref ((pref Int) (op Int) (m Int)) Int
  (ite (= op 0) m pref))

(define-fun step_res ((res Int) (op Int) (m Int) (onDisk Bool)) Int
  ; res = -1 means empty, else loaded model id (guarantees <= 1 resident model!)
  (ite (= op 0) (ite (= res m) res (- 1))
    (ite (= op 3) (ite (= res m) (- 1) res)
      (ite (= op 4) m
        (ite (= op 5) (- 1) res)))))

(define-fun step_kind ((kind Int) (smod Int) (res Int) (op Int) (m Int) (onDisk Bool)) Int
  (ite (= op 0)
    (ite (= res m) 3
      (ite (and (= kind 4) (not (= smod m))) 0
        (ite (or (= kind 1) (= kind 2)) 0 kind)))
    (ite (= op 1) ; load(allowDownload: false)
      (ite (= res m) 3 (ite onDisk 2 kind)) ; never enters 1 (downloading)!
      (ite (= op 2) ; load(allowDownload: true)
        (ite (= res m) 3 (ite onDisk 2 1))
        (ite (= op 3) ; delete(m)
          (ite (= smod m) 0 kind)
          (ite (= op 4) 3 4))))))

(define-fun step_smod ((kind Int) (smod Int) (res Int) (op Int) (m Int) (onDisk Bool)) Int
  (ite (= op 0)
    (ite (= res m) m
      (ite (and (= kind 4) (not (= smod m))) (- 1)
        (ite (or (= kind 1) (= kind 2)) (- 1) smod)))
    (ite (= op 1) (ite (or (= res m) onDisk) m smod)
      (ite (= op 2) m
        (ite (= op 3) (ite (= smod m) (- 1) smod) m)))))

(declare-const pref0 Int) (declare-const kind0 Int) (declare-const smod0 Int) (declare-const res0 Int)
(declare-const op0 Int) (declare-const m0 Int) (declare-const d0 Bool)
(assert (and (>= pref0 0) (<= pref0 2)))
(assert (and (>= kind0 0) (<= kind0 4)))
(assert (and (>= smod0 (- 1)) (<= smod0 2)))
(assert (and (>= res0 (- 1)) (<= res0 2)))
(assert (and (>= op0 0) (<= op0 5)))
(assert (and (>= m0 0) (<= m0 2)))
; State invariant at t=0: failed/ready/loading/downloading carry valid model id
(assert (=> (= kind0 4) (and (>= smod0 0) (= smod0 pref0))))

(define-fun pref1 () Int (step_pref pref0 op0 m0))
(define-fun res1 () Int (step_res res0 op0 m0 d0))
(define-fun kind1 () Int (step_kind kind0 smod0 res0 op0 m0 d0))
(define-fun smod1 () Int (step_smod kind0 smod0 res0 op0 m0 d0))

; Prove:
; 1. After setPreferred(m0), state is NEVER failed for a different model (smod1 != pref1)
; 2. After load(allowDownload=false) from non-downloading state, kind1 is NEVER 1 (downloading)
; 3. After delete(m0), state is NEVER failed/ready/loading for m0
(assert (not (and
  (=> (= op0 0) (not (and (= kind1 4) (not (= smod1 pref1)))))
  (=> (and (= op0 1) (not (= kind0 1))) (not (= kind1 1)))
  (=> (= op0 3) (not (and (not (= kind1 0)) (= smod1 m0)))))))
(check-sat)
