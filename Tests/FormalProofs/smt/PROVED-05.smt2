(set-logic QF_LIA)
; Step encoding: 0 = nil (complete), 1 = allow, 2 = model, 3 = tryIt
; Activity encoding: 0 = none, 1 = downloading, 2 = loading, 3 = ready, 4 = failed
(declare-const trusted Bool)
(declare-const modelOnDisk Bool)
(declare-const tried Bool)
(declare-const finishedBefore Bool)
(declare-const activity Int)
(declare-const backFromSettings Bool)
(assert (and (>= activity 0) (<= activity 4)))

(define-fun current () Int
  (ite (not trusted) 1
    (ite (not modelOnDisk) 2
      (ite (not (or tried finishedBefore)) 3 0))))

(define-fun canCheck () Bool (and trusted modelOnDisk))
(define-fun isComplete () Bool (= current 0))

; Status encoding: 0 = done, 1 = now, 2 = stuck, 3 = later
(define-fun satisfied ((s Int)) Bool
  (ite (= s 1) trusted
    (ite (= s 2) modelOnDisk
      (or tried finishedBefore))))

(define-fun status ((s Int)) Int
  (ite (and (satisfied s) (not (= s current))) 0
    (ite (= current 0) 0
      (ite (> s current) 3
        (ite (= s 1) (ite backFromSettings 2 1)
          (ite (= s 2) (ite (= activity 4) 2 1) 1))))))

; Prove:
; 1. At TryIt (current == 3), canCheck is true (no onboarding deadlock, BUG-070)
; 2. isComplete => canCheck
; 3. Every step < current is done; every UNSATISFIED step > current is later (already-satisfied later steps stay done for returning users)
; 4. Model resting (activity = 0) with modelOnDisk = true never makes step 2 non-done
(assert (not (and
  (=> (= current 3) canCheck)
  (=> isComplete canCheck)
  (=> (= current 1) (and (=> (not (satisfied 2)) (= (status 2) 3)) (=> (not (satisfied 3)) (= (status 3) 3))))
  (=> (= current 2) (and (= (status 1) 0) (=> (not (satisfied 3)) (= (status 3) 3))))
  (=> (= current 3) (and (= (status 1) 0) (= (status 2) 0)))
  (=> (= current 0) (and (= (status 1) 0) (= (status 2) 0) (= (status 3) 0)))
  (=> (and modelOnDisk (= activity 0)) (= (status 2) 0)))))
(check-sat)
