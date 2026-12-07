(set-logic QF_LIA)
(declare-const target_ver Int)
(declare-const last_ver Int)
(declare-const snoozed_ver Int)
(declare-const now Int)
(declare-const last Int)
(declare-const until Int)
(declare-const cooldown Int)
(declare-const max_snooze Int)

(assert (>= now 0))
(assert (>= last 0))
(assert (>= until 0))
(assert (> cooldown 0))
(assert (= max_snooze 1209600))

(define-fun snooze_active () Bool
  (and (= snoozed_ver target_ver) (< now until) (<= (- until now) max_snooze) (>= now last)))
(define-fun newer_release () Bool (not (= last_ver target_ver)))
(define-fun base_due () Bool (or (< now last) (>= (- now last) cooldown)))
(define-fun due () Bool (and (not snooze_active) (or newer_release base_due)))

; Prove:
; 1. If a newer release ships (target_ver != last_ver AND target_ver != snoozed_ver), due is ALWAYS true.
; 2. If the clock jumps backwards (now < last), snooze_active is false and due is ALWAYS true.
(assert (not (and
  (=> (and (not (= target_ver last_ver)) (not (= target_ver snoozed_ver))) due)
  (=> (< now last) due))))
(check-sat)
