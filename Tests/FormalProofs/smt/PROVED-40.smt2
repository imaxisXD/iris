(set-logic QF_SLIA)
; Fixed Protector.restore parses EVERY {{<digits>}} token with the same regex + Int() parser as substitute,
; accumulating counts[idx] += 1 and requiring counts[1] == 1.
(declare-const digits String)
(assert (str.in_re digits (re.+ (re.range "0" "9"))))
(assert (<= (str.len digits) 4))

; Output has "{{1}} {{" ++ digits ++ "}}".
; Token 1 parses to index 1 (+1). Token 2 parses to index str.to_int(digits).
(define-fun count_idx1 () Int (+ 1 (ite (= (str.to_int digits) 1) 1 0)))
(define-fun restore_accepts () Bool (= count_idx1 1))
(define-fun substitute_expands_tok2_as_idx1 () Bool (= (str.to_int digits) 1))

; Prove: restore NEVER accepts an output where substitute would expand a second token to index 1!
(assert (and restore_accepts substitute_expands_tok2_as_idx1))
(check-sat)
