; Abstract x86 shift-count guard. Native x86 masks a 64-bit operand's
; shift distance to six bits. The guard must reject all noncanonical counts
; so that the hardware masking cannot alter the language result.
; Model-level evidence only, independent of emitted machine bytes.
(set-logic QF_BV)
(declare-const distance (_ BitVec 64))
(declare-const value (_ BitVec 64))
(define-fun valid () Bool
  (and (bvsge distance (_ bv0 64)) (bvsle distance (_ bv63 64))))
(define-fun admitted () Bool (bvule distance (_ bv63 64)))
(define-fun masked () (_ BitVec 64) (bvand distance (_ bv63 64)))
; The unsigned machine comparison is exactly the signed legal range.
(push)
(assert (not (= valid admitted)))
(check-sat)
(pop)
; Hardware masking does not alter the left or logical right shift for any
; admitted count, including bit patterns whose signed value is negative.
(push)
(assert admitted)
(assert (not (= (bvshl value distance) (bvshl value masked))))
(check-sat)
(pop)
(push)
(assert admitted)
(assert (not (= (bvlshr value distance) (bvlshr value masked))))
(check-sat)
(pop)
; Mutant: validating the masked value accepts invalid counts.
(push)
(assert (not valid))
(assert (bvule masked (_ bv63 64)))
(check-sat)
(pop)
; Mutant: a signed upper-bound check alone admits negative counts.
(push)
(assert (not valid))
(assert (bvsle distance (_ bv63 64)))
(check-sat)
(pop)
