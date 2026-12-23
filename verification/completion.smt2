; Single admitted frame. One atomic abstract step per owner/worker event.
; State 0 waiting, 1 published, 2 producer lost, 3 retired.
; Event 0 publish, 1 disconnect, 2 cancel, 3 poll.
; Identity equality abstracts a fresh channel and live cancellation key.
(set-logic QF_LIA)
(declare-const s Int)
(declare-const e Int)
(declare-const same Bool)
(declare-const used Int)
(declare-const capacity Int)
(assert (and (<= 0 s) (<= s 3) (<= 0 e) (<= e 3)))
(assert (and (<= 1 capacity) (<= 0 used) (<= used capacity)
             (=> (< s 3) (> used 0))))
(define-fun retire () Bool
 (and same (< s 3) (or (= e 2) (and (= e 3) (> s 0)))))
(define-fun next () Int
 (ite retire 3 (ite (and same (= s 0) (< e 2)) (+ 1 e) s)))
(define-fun countAfter () Int (ite retire (- used 1) used))
; Foreign event cannot change either state or occupancy.
(push)
(assert (and (not same) (or (distinct next s) (distinct used countAfter))))
(check-sat)
(pop)
; A retired frame cannot be retired again or revived.
(push)
(assert (and (= s 3) (or retire (distinct next 3))))
(check-sat)
(pop)
; One owned cancellation or a ready poll releases exactly one reservation.
(push)
(assert (and same (< s 3) (or (= e 2) (and (= e 3) (or (= s 1) (= s 2))))
             (or (distinct next 3) (distinct countAfter (- used 1)))))
(check-sat)
(pop)
; Preserve the occupancy and live-frame invariants.
(push)
(assert (or (< countAfter 0) (> countAfter capacity)
            (and (< next 3) (= countAfter 0))))
(check-sat)
(pop)
; Removing the identity guard allows a foreign cancel.
(push)
(assert (and (not same) (= e 2) (= s 0) (distinct (ite (= e 2) 3 s) next)))
(check-sat)
(pop)
; Removing the retired guard permits a second decrement.
(push)
(assert (and same (= s 3) (= e 2) (< (- used 1) 0)))
(check-sat)
(pop)
