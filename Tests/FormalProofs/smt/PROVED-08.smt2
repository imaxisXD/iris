(set-logic QF_LIA)
; Stage: 0=hidden, 1=budding, 2=unfolded, 3=folding
; Op: 0=show, 1=unfold, 2=close(imm,red), 3=finishFold, 4=foldFinished(g)
(declare-const s Int)
(declare-const gen Int)
(declare-const op Int)
(declare-const imm Bool)
(declare-const red Bool)
(declare-const g Int)

(assert (and (>= s 0) (<= s 3) (>= gen 0) (>= op 0) (<= op 4)))

(define-fun s_next () Int
  (ite (= op 0) 1
    (ite (= op 1) (ite (= s 1) 2 s)
      (ite (= op 2)
        (ite (= s 0) 0
          (ite (and (= s 2) (not imm) (not red)) 3 0))
        (ite (= op 3) (ite (= s 3) 0 s)
          (ite (and (= g gen) (= s 3)) 0 s))))))

(define-fun gen_next () Int (ite (= op 0) (+ gen 1) gen))
(define-fun fold_ret () Bool (and (= op 4) (= g gen) (= s 3)))
(define-fun is_showing ((st Int)) Bool (or (= st 1) (= st 2)))

; Prove:
; 1. gen never decreases
; 2. show strictly increments gen and enters budding (isShowing)
; 3. stale foldFinished (g < gen) ALWAYS returns false and never mutates stage
; 4. folding is NEVER isShowing (shortcut opens fresh panel instead of closing, BUG-054)
(assert (not (and
  (>= gen_next gen)
  (=> (= op 0) (and (= gen_next (+ gen 1)) (is_showing s_next)))
  (=> (and (= op 4) (< g gen)) (and (not fold_ret) (= s_next s)))
  (=> (= s 3) (not (is_showing s))))))
(check-sat)
