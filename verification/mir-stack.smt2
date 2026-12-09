; Abstract stack MIR admission and transition invariant, not a compiler proof.
(set-logic QF_LIA)
(declare-const depth Int)
(declare-const budget Int)
(declare-const constant Bool)
(assert (and (<= 1 budget) (<= 0 depth) (<= depth budget)))
(define-fun admit () Bool (ite constant (< depth budget) (>= depth 2)))
(define-fun next () Int (ite constant (+ depth 1) (- depth 1)))
; Every admitted step preserves the stack budget.
(push)
(assert admit)
(assert (or (< next 0) (> next budget)))
(check-sat)
(pop)
; Binary instructions must have two operands.
(push)
(assert (and admit (not constant) (< depth 2)))
(check-sat)
(pop)
; An admitted push cannot exhaust the budget prematurely.
(push)
(assert (and admit constant (= depth budget)))
(check-sat)
(pop)
; Binary success leaves at least one result.
(push)
(assert (and admit (not constant) (< next 1)))
(check-sat)
(pop)
; Mutation: admitting a binary instruction with only one operand.
(push)
(assert (and (not constant) (= depth 1) (>= depth 1) (not admit)))
(check-sat)
(pop)
; Mutation: unchecked push at the budget.
(push)
(assert (and constant (= depth budget) (> next budget)))
(check-sat)
(pop)
