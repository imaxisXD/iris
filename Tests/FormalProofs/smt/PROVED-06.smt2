(set-logic QF_LIA)
(declare-const arrivals Int)
(declare-const firstToday Bool)
(declare-const roll Int)
(assert (>= arrivals 0))
(assert (>= roll 0))
(assert (< roll 15))

(define-fun isFull () Bool (or (< arrivals 5) firstToday (= roll 0)))

(assert (not (and
  (=> (< arrivals 5) isFull)
  (=> firstToday isFull)
  (=> (= roll 0) isFull)
  (=> (and (>= arrivals 5) (not firstToday) (> roll 0)) (not isFull)))))
(check-sat)
