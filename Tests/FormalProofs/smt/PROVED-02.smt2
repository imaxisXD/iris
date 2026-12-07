(set-logic QF_LIRA)
(define-const POP_UP Int 101)
(define-const CEILING Int 999)

; Window properties for matched host window
(declare-const owner Int)
(declare-const w_owner Int)
(declare-const w_layer Int)
(declare-const w_x Real)
(declare-const w_y Real)
(declare-const w_w Real)
(declare-const w_h Real)
(declare-const w_alpha Real)
(declare-const px Real)
(declare-const py Real)

(define-fun matches () Bool
  (and (= w_owner owner)
       (> w_alpha 0.0)
       (< w_layer CEILING)
       (>= px w_x) (< px (+ w_x w_w))
       (>= py w_y) (< py (+ w_y w_h))))

(define-fun raised () Bool (and matches (>= w_layer POP_UP)))
(define-fun result_level () Int (ite (< (+ w_layer 1) CEILING) (+ w_layer 1) CEILING))

; Invariant: whenever raised is true:
;   - POP_UP < result_level <= CEILING
;   - result_level > w_layer (strict dominance over host!)
;   - w_alpha > 0.0 (transparent windows never matched)
;   - w_layer < CEILING (system/screensaver windows never matched)
(assert (not (=> raised (and (> result_level POP_UP)
                             (<= result_level CEILING)
                             (> result_level w_layer)
                             (> w_alpha 0.0)
                             (< w_layer CEILING)))))
(check-sat)
