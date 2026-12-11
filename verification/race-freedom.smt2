; Abstract race-freedom obligations for one mutable guest space.
; Not a proof of a real atomic implementation, memory model or scheduler.
; Two accesses are modelled; guest access requires the exclusive lease owner
; and the current generation, and host-only access may not write guest storage.
(set-logic QF_LIA)
(declare-const space-a Int)
(declare-const space-b Int)
(declare-const carrier-a Int)
(declare-const carrier-b Int)
(declare-const owner Int)
(declare-const generation-a Int)
(declare-const generation-b Int)
(declare-const current-generation Int)
(declare-const guest-a Bool)
(declare-const guest-b Bool)
(declare-const write-a Bool)
(declare-const write-b Bool)
(define-fun admitted ((guest Bool) (carrier Int) (generation Int) (write Bool)) Bool
  (and (=> guest (and (= carrier owner) (= generation current-generation)))
       (=> (not guest) (not write))))
; Two guest writers on the same space must be the same carrier.
(push)
(assert (and (admitted guest-a carrier-a generation-a write-a)
             (admitted guest-b carrier-b generation-b write-b)
             guest-a guest-b
             (= space-a space-b)
             (or write-a write-b)
             (distinct carrier-a carrier-b)))
(check-sat)
(pop)
; A stale generation cannot be admitted, even for a read.
(push)
(assert (and (admitted guest-a carrier-a generation-a write-a)
             guest-a
             (distinct generation-a current-generation)))
(check-sat)
(pop)
; A guest read without the lease is not admitted.
(push)
(assert (and (admitted guest-a carrier-a generation-a write-a)
             guest-a
             (distinct carrier-a owner)))
(check-sat)
(pop)
; Host-only access never mutates guest storage.
(push)
(assert (and (admitted guest-a carrier-a generation-a write-a)
             (not guest-a)
             write-a))
(check-sat)
(pop)
; Mutation: dropping exclusive ownership admits two concurrent writers.
(push)
(assert (and guest-a guest-b (= space-a space-b)
             (or write-a write-b) (distinct carrier-a carrier-b)
             (= generation-a current-generation)
             (= generation-b current-generation)))
(check-sat)
(pop)
; Mutation: dropping the generation fence admits a stale write.
(push)
(assert (and guest-a write-a (= carrier-a owner)
             (distinct generation-a current-generation)))
(check-sat)
(pop)
