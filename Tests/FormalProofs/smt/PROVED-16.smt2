(set-logic QF_LIA)
; Prove inductive termination and post-condition of eviction loop:
; While bytes > limit && len > 1, removing one positive-or-zero entry reduces len by 1
; and reduces bytes by evicted_size (maintaining bytes == sum_sizes >= 0).
; When loop exits, !(bytes > limit && len > 1) <=> (len <= 1 || bytes <= limit).
(declare-const bytes Int)
(declare-const limit Int)
(declare-const len Int)
(declare-const sum_sizes Int)
(declare-const new_size Int)
(declare-const evict_size Int)

(assert (>= limit 0))
(assert (>= len 1))
(assert (= bytes sum_sizes))
(assert (>= bytes 0))
(assert (>= new_size 0))
(assert (>= evict_size 0))
(assert (<= evict_size bytes))

; Step 1: exact accounting preserved by insert (no overflow in Int)
(define-fun bytes_after_ins () Int (+ bytes new_size))
(define-fun sum_after_ins () Int (+ sum_sizes new_size))

; Step 2: loop step strictly decreases len (termination) and preserves bytes == sum_sizes
(define-fun bytes_after_evict () Int (- bytes evict_size))
(define-fun sum_after_evict () Int (- sum_sizes evict_size))
(define-fun len_after_evict () Int (- len 1))

; Step 3: loop exit condition implies len <= 1 || bytes <= limit
(define-fun loop_done () Bool (not (and (> bytes limit) (> len 1))))

(assert (not (and
  (= bytes_after_ins sum_after_ins)
  (=> (> len 1) (and (< len_after_evict len) (= bytes_after_evict sum_after_evict) (>= bytes_after_evict 0)))
  (=> loop_done (or (<= len 1) (<= bytes limit))))))
(check-sat)
