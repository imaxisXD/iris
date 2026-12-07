(set-logic QF_LIA)
(declare-const installed Int)
(declare-const latest Int)
(declare-const min_ver Int)

(assert (>= installed 0))
(assert (>= latest 0))
(assert (>= min_ver 0))

(define-fun is_bad ((v Int)) Bool (< v min_ver))
(define-fun latest_meets_min () Bool (>= latest min_ver))
(define-fun has_target ((v Int)) Bool (and (> latest v) latest_meets_min))
(define-fun forces_update () Bool (and (is_bad installed) (has_target installed)))

; Prove: whenever Iris forces an update to `latest`, `latest` satisfies !is_bad(latest)!
(assert (not (=> forces_update (not (is_bad latest)))))
(check-sat)
