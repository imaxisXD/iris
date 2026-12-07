(set-logic QF_LIA)
; Landing: 0 = clean, 1 = panel, 2 = paste, 3 = leftAlone
(declare-const unchanged Bool)
(declare-const heavy Bool)
(declare-const canReplace Bool)
(declare-const translated Bool)
(declare-const stillThere Bool)

(define-fun decide () Int
  (ite unchanged 0
    (ite (or heavy (not canReplace) translated) 1
      (ite stillThere 2 3))))

(assert (not (and
  (=> (= decide 2) (and (not unchanged) (not heavy) canReplace (not translated) stillThere))
  (=> unchanged (= decide 0))
  (=> (and (not unchanged) (or heavy (not canReplace) translated)) (= decide 1))
  (=> (and (not unchanged) (not heavy) canReplace (not translated) (not stillThere)) (= decide 3)))))
(check-sat)
