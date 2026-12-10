; Abstract indexing of a 22-fixture, two-mode receipt matrix.
; Not a proof of JSON parsing, hash identity or compiler execution.
(set-logic QF_LIA)
(declare-const i Int)
(declare-const j Int)
(declare-const m Int)
(declare-const n Int)
(declare-const k Int)
(define-fun valid ((a Int) (b Int)) Bool
  (and (<= 0 a) (< a 22) (<= 0 b) (< b 2)))
(define-fun key ((a Int) (b Int)) Int (+ (* 2 a) b))
; All valid pairs have an in-range dense identity.
(push)
(assert (valid i m))
(assert (or (< (key i m) 0) (>= (key i m) 44)))
(check-sat)
(pop)
; Distinct valid fixture/mode pairs never share an identity.
(push)
(assert (and (valid i m) (valid j n) (or (distinct i j) (distinct m n))))
(assert (= (key i m) (key j n)))
(check-sat)
(pop)
; Every dense identity reconstructs one valid pair with exact round trip.
(push)
(assert (and (<= 0 k) (< k 44)))
(assert (not (and (valid (div k 2) (mod k 2))
                  (= (key (div k 2) (mod k 2)) k))))
(check-sat)
(pop)
; Mutation: omitting mode conflates two distinct valid observations.
(push)
(assert (and (valid i m) (valid j n) (= i j) (distinct m n)))
(check-sat)
(pop)
; Mutation: admitting a third mode aliases the next fixture.
(push)
(assert (and (<= 0 i) (< i 21) (= m 2) (= j (+ i 1)) (= n 0)))
(assert (= (key i m) (key j n)))
(check-sat)
(pop)
