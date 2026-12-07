(set-logic QF_NIA)
(define-const MAX_MYERS_D Int 256)

; Part 1: 2-typo draft of N words (6 <= N <= 1200) has Myers edit distance d = 4 <= 256 -> exact diff, changedWords = 2 <= 0.4 * N -> .minor!
(declare-const N Int)
(assert (and (>= N 6) (<= N 1200)))
(define-const d Int 4)
(define-fun myers_succeeds () Bool (<= d MAX_MYERS_D))
(define-fun changed_words () Int (ite myers_succeeds 2 N))
; Minor iff changed_words * 5 <= 2 * N (i.e. changed_words / N <= 0.4):
(define-fun stays_minor () Bool (<= (* changed_words 5) (* 2 N)))

; Part 2: Unspaced CJK draft of C ideographs (C >= 10) translated into outWords English words (outWords <= 2 * C):
; Fixed effectiveInputWordCount = max(whitespaceWords, cjkCount) >= C => allowed = max(3*C + 5, 8) >= outWords!
(declare-const C Int)
(declare-const outWords Int)
(assert (>= C 10))
(assert (and (>= outWords 1) (<= outWords (* 2 C))))
(define-fun imax ((a Int) (b Int)) Int (ite (>= a b) a b))
(define-fun effective_in () Int (imax 1 C))
(define-fun allowed () Int (imax (+ (* 3 effective_in) 5) 8))
(define-fun not_off_task () Bool (<= outWords allowed))

(assert (not (and stays_minor not_off_task)))
(check-sat)
