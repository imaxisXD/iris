(set-logic QF_LIA)
; Exact encoding of LlamaBudget.forMachine(memoryGB, lightMode, hasModelBytes, modelBytes, allowLightRepack, isARM64)
(define-fun slots ((mem Int) (light Bool) (hasMb Bool) (mb Int)) Int
  (ite (<= mem 4) 1
    (ite (and light (<= mem 8))
      (ite (and hasMb (<= mb 2000000000)) 2 1)
      (ite (or (<= mem 8) light) 2 4))))

(define-fun cache_ram ((mem Int) (light Bool) (hasMb Bool) (mb Int)) Int
  (ite (<= mem 4) 64
    (ite (and light (<= mem 8))
      (ite (and hasMb (<= mb 2000000000)) 128 64)
      (ite (or (<= mem 8) light) 128 512))))

(define-fun q8_kv ((mem Int) (light Bool)) Bool
  (or (<= mem 4) (< mem 12) light))

(define-fun no_repack ((mem Int) (light Bool) (hasMb Bool) (mb Int) (allowRepack Bool) (arm64 Bool)) Bool
  (ite (<= mem 4) true
    (let ((repackLight (and (not arm64) allowRepack)))
      (ite (and light (<= mem 8))
        (ite (and hasMb (<= mb 2000000000)) (not repackLight) true)
        (ite (or (<= mem 8) light) (not repackLight)
          (or arm64 (and (< mem 12) (not repackLight))))))))

(declare-const m1 Int)
(declare-const m2 Int)
(declare-const light Bool)
(declare-const hasMb Bool)
(declare-const mb Int)
(declare-const allowRepack Bool)
(declare-const arm64 Bool)

(assert (<= m1 m2))

; Negate conjunction of invariants:
; 1. Monotonic slots & cache_ram in RAM
; 2. Turning light mode ON never increases slots or cache_ram and never disables q8_kv
; 3. Bounds: slots >= 1, cache_ram >= 64
; 4. ARM64 always sets no_repack = true; mem <= 4 always gives (1, 64, no_repack=true, q8_kv=true)
(assert (not (and
  (<= (slots m1 light hasMb mb) (slots m2 light hasMb mb))
  (<= (cache_ram m1 light hasMb mb) (cache_ram m2 light hasMb mb))
  (<= (slots m1 true hasMb mb) (slots m1 false hasMb mb))
  (<= (cache_ram m1 true hasMb mb) (cache_ram m1 false hasMb mb))
  (=> (q8_kv m1 false) (q8_kv m1 true))
  (>= (slots m1 light hasMb mb) 1)
  (>= (cache_ram m1 light hasMb mb) 64)
  (=> arm64 (no_repack m1 light hasMb mb allowRepack arm64))
  (=> (<= m1 4) (and (= (slots m1 light hasMb mb) 1)
                     (= (cache_ram m1 light hasMb mb) 64)
                     (no_repack m1 light hasMb mb allowRepack arm64)
                     (q8_kv m1 light))))))
(check-sat)
