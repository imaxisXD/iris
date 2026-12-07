(set-logic QF_LIA)
; Verdict: 0=Unknown, 1=UpToDate, 2=Available, 3=Required, 4=Unsafe, 5=RecalledSafe, 6=RecalledUnsafe
; GatePolicy: 0=None, 1=BlockBypassable, 2=BlockStrict
(declare-const verdict Int)
(declare-const is_release Bool)
(declare-const setup_complete Bool)
(declare-const auto_check Bool)

(assert (and (>= verdict 0) (<= verdict 6)))
(define-fun is_unsafe () Bool (or (= verdict 4) (= verdict 6)))

; Fixed decide_posture: only silences non-unsafe verdicts when !auto_check
(define-fun gate () Int
  (ite (or (not is_release) (not setup_complete)) 0
    (ite (and (not auto_check) (not is_unsafe)) 0
      (ite is_unsafe 2
        (ite (= verdict 3) 1 0)))))

; Prove: on any release build with setup_complete, Unsafe/RecalledUnsafe ALWAYS enforces BlockStrict regardless of auto_check,
; while Required/Available still honor auto_check == false!
(assert (not (and
  (=> (and is_release setup_complete is_unsafe) (= gate 2))
  (=> (and (not auto_check) (not is_unsafe)) (= gate 0)))))
(check-sat)
