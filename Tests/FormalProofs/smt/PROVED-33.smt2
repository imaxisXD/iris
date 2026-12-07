(set-logic QF_LRA)
(define-fun rmax ((a Real) (b Real)) Real (ite (>= a b) a b))
(define-fun rmin ((a Real) (b Real)) Real (ite (<= a b) a b))

(declare-const r_top Real)
(declare-const r_bottom Real)
(declare-const paper_h Real)
(declare-const raw_top Real)

(assert (< r_top r_bottom))
(assert (> paper_h 0.0))

; Fixed opening.rs:151: let fit = |top| top.min(r.bottom - paper_h).max(r.top);
(define-fun fitted_top () Real (rmax (rmin raw_top (- r_bottom paper_h)) r_top))

; Prove: fitted_top >= r_top ALWAYS, and whenever paper fits (r_bottom - r_top >= paper_h), bottom <= r_bottom!
(assert (not (and
  (>= fitted_top r_top)
  (=> (<= paper_h (- r_bottom r_top)) (<= (+ fitted_top paper_h) r_bottom)))))
(check-sat)
