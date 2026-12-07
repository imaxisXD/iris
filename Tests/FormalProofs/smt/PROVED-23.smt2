(set-logic QF_LIA)
; Step: 0=complete, 1=allow, 2=model, 3=tryIt
; Garden: 0=bud, 1=allowed, 2=watering, 3=warming, 4=ready, 5=tried
(declare-const trusted Bool)
(declare-const modelOnDisk Bool)
(declare-const tried Bool)
(declare-const finishedBefore Bool)
(declare-const activity Int)
(assert (and (>= activity 0) (<= activity 4)))

(define-fun current () Int
  (ite (not trusted) 1
    (ite (not modelOnDisk) 2
      (ite (not (or tried finishedBefore)) 3 0))))

; Fixed SetupWords.garden checks `guard facts.trusted else { return .bud }` FIRST!
(define-fun garden () Int
  (ite (not trusted) 0
    (ite (or (= current 0) (and modelOnDisk tried)) 5
      (ite (= activity 1) 2
        (ite (= activity 2) 3
          (ite (= activity 3) 4
            (ite modelOnDisk 4 1)))))))

(assert (not (and (=> (not trusted) (= garden 0))
                  (=> (= current 0) (= garden 5)))))
(check-sat)
