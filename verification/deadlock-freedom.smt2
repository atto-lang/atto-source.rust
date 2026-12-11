; Abstract deadlock-freedom obligations for one mutable space and two carriers.
; Policy: a carrier waits only while it holds no lease (no hold-and-wait), and
; a waiting carrier's request is only blocked by the other carrier's lease.
; Not a proof of a real scheduler, atomic primitive or cancellation path.
(set-logic QF_LIA)
(declare-const holds-a Bool)
(declare-const holds-b Bool)
(declare-const waits-a Bool)
(declare-const waits-b Bool)
(define-fun licit () Bool
  (and (=> holds-a (not holds-b))
       (=> holds-b (not holds-a))
       (=> waits-a (and (not holds-a) holds-b))
       (=> waits-b (and (not holds-b) holds-a))))
; Mutual wait would require both carriers to hold the single lease.
(push)
(assert (and licit waits-a waits-b))
(check-sat)
(pop)
; Holding a lease while blocked is forbidden.
(push)
(assert (and licit waits-a holds-a))
(check-sat)
(pop)
; Two simultaneous holders are forbidden.
(push)
(assert (and licit holds-a holds-b))
(check-sat)
(pop)
; A wait with no holder is a lost wakeup and is forbidden.
(push)
(assert (and licit waits-a (not holds-a) (not holds-b)))
(check-sat)
(pop)
; Mutation: allowing hold-and-wait admits a two-carrier cycle.
(push)
(assert (and waits-a waits-b holds-a holds-b))
(check-sat)
(pop)
; Mutation: allowing a wait without a holder admits a stuck request.
(push)
(assert (and waits-a (not holds-a) (not holds-b)))
(check-sat)
(pop)
