(set-logic QF_SLIA)
(declare-const pre_a String)
(declare-const pre_b String)

; Fixed SemVer::parse: valid numeric prerelease identifier is either "0" or [1-9][0-9]* (no leading zero!)
(define-fun valid_num ((s String)) Bool
  (str.in_re s (re.union (str.to_re "0")
                         (re.++ (re.range "1" "9") (re.* (re.range "0" "9"))))))

(assert (valid_num pre_a))
(assert (valid_num pre_b))
(assert (<= (str.len pre_a) 5))
(assert (<= (str.len pre_b) 5))

; Prove: str.to_int(pre_a) == str.to_int(pre_b) <=> pre_a == pre_b!
(assert (not (= (= (str.to_int pre_a) (str.to_int pre_b)) (= pre_a pre_b))))
(check-sat)
