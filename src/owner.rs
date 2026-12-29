//! Host adapter for exclusive, stackless turns with reserved reply capacity.
//! Mutable frames stay inside the owner. Workers get a single byte reply port.
use crate::context::{Completion, Context, Key, Kind, Turn};
use crate::runtime::{Lease, LeaseError, LeaseTable};
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Available {
    pub slots: usize,
    pub bytes: usize,
}

// This lock covers only two runtime counters. Never call guest code, allocate
// a channel, send, poll, or drop a frame while holding it.
#[derive(Debug)]
struct Reservation {
    budget: Arc<Mutex<Available>>,
    bytes: usize,
}

impl Drop for Reservation {
    fn drop(&mut self) {
        let mut free = self.budget.lock().expect("reply budget poisoned");
        free.slots += 1;
        free.bytes += self.bytes;
    }
}

#[derive(Debug)]
pub struct Reply {
    sender: Completion<Box<[u8]>>,
    reservation: Arc<Reservation>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Rejected {
    Oversize(Box<[u8]>),
    Cancelled(Box<[u8]>),
}

impl Reply {
    pub fn limit(&self) -> usize {
        self.reservation.bytes
    }

    /// Using a boxed slice excludes uncharged spare Vec capacity.
    /// A rejected payload stays with the producer. Oversize closes this port.
    pub fn publish(self, bytes: Box<[u8]>) -> Result<(), Rejected> {
        if bytes.len() > self.limit() {
            return Err(Rejected::Oversize(bytes));
        }
        self.sender.publish(bytes).map_err(Rejected::Cancelled)
    }
}

type Inbox<F> = Context<(F, Arc<Reservation>), Box<[u8]>>;

pub struct Space<F> {
    lease: LeaseTable,
    inbox: Inbox<F>,
    budget: Arc<Mutex<Available>>,
    failed: bool,
}

struct Guard<'a> {
    table: &'a LeaseTable,
    token: Lease<'a>,
}

impl Drop for Guard<'_> {
    fn drop(&mut self) {
        self.table
            .release(self.token)
            .expect("private lease changed during turn");
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Admission {
    Failed,
    Lease(LeaseError),
}

pub struct Owner<'a, F> {
    inbox: &'a mut Inbox<F>,
    budget: &'a Arc<Mutex<Available>>,
}

impl<F> Space<F> {
    pub fn new(kind: Kind, slots: NonZeroUsize, bytes: usize) -> Self {
        Self {
            lease: LeaseTable::new(),
            inbox: Context::new(kind, slots),
            budget: Arc::new(Mutex::new(Available {
                slots: slots.get(),
                bytes,
            })),
            failed: false,
        }
    }

    pub fn available(&self) -> Available {
        *self.budget.lock().expect("reply budget poisoned")
    }

    /// Acquire before mutating the inbox. A panic releases the lease but
    /// quarantines the space. The supervisor must drop and replace it.
    pub fn run<R>(
        &mut self,
        carrier: u32,
        f: impl FnOnce(Owner<'_, F>) -> R,
    ) -> Result<R, Admission> {
        if self.failed {
            return Err(Admission::Failed);
        }
        let token = self.lease.try_acquire(carrier).map_err(Admission::Lease)?;
        let _guard = Guard {
            table: &self.lease,
            token,
        };
        self.failed = true;
        let result = f(Owner {
            inbox: &mut self.inbox,
            budget: &self.budget,
        });
        self.failed = false;
        Ok(result)
    }
}

impl<F> Owner<'_, F> {
    pub fn kind(&self) -> Kind {
        self.inbox.kind()
    }

    /// Reserve both dimensions before dispatch. Keep the charge until both
    /// the owner and the worker have relinquished the operation.
    pub fn park(&mut self, frame: F, max_reply: usize) -> Result<(Key, Reply), F> {
        let admitted = {
            let mut free = self.budget.lock().expect("reply budget poisoned");
            if free.slots == 0 || free.bytes < max_reply {
                false
            } else {
                free.slots -= 1;
                free.bytes -= max_reply;
                true
            }
        };
        if !admitted {
            return Err(frame);
        }
        let reservation = Arc::new(Reservation {
            budget: Arc::clone(self.budget),
            bytes: max_reply,
        });
        let (key, sender) = self
            .inbox
            .suspend((frame, Arc::clone(&reservation)))
            .map_err(|(frame, _)| frame)?;
        Ok((
            key,
            Reply {
                sender,
                reservation,
            },
        ))
    }

    pub fn cancel(&mut self, key: &Key) -> Option<F> {
        self.inbox.cancel(key).map(|(frame, _)| frame)
    }

    pub fn poll(&mut self) -> Option<Turn<F, Box<[u8]>>> {
        self.inbox.poll_turn().map(|event| match event {
            Turn::Resume((frame, _), data) => Turn::Resume(frame, data),
            Turn::Abandoned((frame, _)) => Turn::Abandoned(frame),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    fn space(kind: Kind) -> Space<u32> {
        Space::new(kind, NonZeroUsize::new(2).unwrap(), 8)
    }

    fn payload(n: usize) -> Box<[u8]> {
        vec![9; n].into_boxed_slice()
    }

    #[test]
    fn byte_pressure_and_rejection_restore_exact_credit() {
        let mut s = space(Kind::Granddad);
        let full = s.available();
        let tx = s
            .run(1, |mut owner| {
                assert_eq!(owner.kind(), Kind::Granddad);
                let (_, tx) = owner.park(1, 7).unwrap();
                assert_eq!(owner.park(2, 2).unwrap_err(), 2);
                assert_eq!(owner.park(3, usize::MAX).unwrap_err(), 3);
                tx
            })
            .unwrap();
        assert_eq!(tx.publish(payload(8)), Err(Rejected::Oversize(payload(8))));
        assert_eq!(s.available(), Available { slots: 1, bytes: 1 });
        assert_eq!(
            s.run(2, |mut o| o.poll()).unwrap(),
            Some(Turn::Abandoned(1))
        );
        assert_eq!(s.available(), full);
    }

    #[test]
    fn cancelled_workers_cannot_accumulate_unlimited_outstanding_ports() {
        let mut s = space(Kind::Actor);
        let full = s.available();
        let (a, b) = s
            .run(1, |mut o| {
                let (ka, a) = o.park(1, 0).unwrap();
                let (kb, b) = o.park(2, 8).unwrap();
                assert_eq!(o.cancel(&ka), Some(1));
                assert_eq!(o.cancel(&kb), Some(2));
                assert_eq!(o.park(3, 0).unwrap_err(), 3);
                (a, b)
            })
            .unwrap();
        assert_eq!(s.available(), Available { slots: 0, bytes: 0 });
        assert_eq!(b.publish(payload(8)), Err(Rejected::Cancelled(payload(8))));
        drop(a);
        assert_eq!(s.available(), full);
    }

    #[test]
    fn matching_carriers_cannot_cross_cancel_and_restart_disconnects() {
        let mut a = space(Kind::Actor);
        let mut b = space(Kind::Actor);
        let (key, late) = a.run(7, |mut o| o.park(1, 8).unwrap()).unwrap();
        let (_, live) = b.run(7, |mut o| o.park(1, 8).unwrap()).unwrap();
        assert_eq!(b.run(7, |mut o| o.cancel(&key)).unwrap(), None);
        drop(a);
        assert!(matches!(
            late.publish(payload(1)),
            Err(Rejected::Cancelled(_))
        ));
        live.publish(payload(8)).unwrap();
        assert_eq!(b.available().bytes, 0);
        assert_eq!(
            b.run(8, |mut o| o.poll()).unwrap(),
            Some(Turn::Resume(1, payload(8)))
        );
        assert_eq!(b.available().bytes, 8);
    }

    #[test]
    fn panic_releases_lease_and_prevents_reentry() {
        let mut s = space(Kind::Actor);
        assert_eq!(
            s.run(0, |_| ()),
            Err(Admission::Lease(LeaseError::InvalidCarrier))
        );
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = s.run(1, |_| panic!("fault"));
        }))
        .is_err());
        assert_eq!(s.lease.owner(), None);
        assert_eq!(s.run(2, |_| ()), Err(Admission::Failed));
    }

    #[test]
    fn identical_trace_inline_and_after_real_thread_handoff() {
        for kind in [Kind::Granddad, Kind::Actor] {
            for threaded in [false, true] {
                let mut s = space(kind);
                let full = s.available();
                let (key, tx) = s.run(1, |mut o| o.park(42, 4).unwrap()).unwrap();
                let resume = move || {
                    tx.publish(payload(4)).unwrap();
                    s.run(2, |mut o| {
                        assert_eq!(o.poll(), Some(Turn::Resume(42, payload(4))));
                        assert_eq!(o.cancel(&key), None);
                        assert_eq!(o.poll(), None);
                    })
                    .unwrap();
                    assert_eq!(s.available(), full);
                    assert_eq!(s.lease.generation(), 2);
                };
                if threaded {
                    thread::spawn(resume).join().unwrap();
                } else {
                    resume();
                }
            }
        }
    }

    #[test]
    fn all_release_orders_conserve_capacity() {
        // Six actions: each of three ports publishes once, each frame is
        // cancelled once. Publishing after cancellation returns the bytes.
        // Publishing before cancellation queues bytes until owner retirement.
        fn replay(order: &mut [usize; 6], at: usize) {
            if at < order.len() {
                for i in at..order.len() {
                    order.swap(at, i);
                    replay(order, at + 1);
                    order.swap(at, i);
                }
                return;
            }
            let sizes = [0usize, 1, 7];
            let mut s = Space::new(Kind::Actor, NonZeroUsize::new(3).unwrap(), 8);
            let mut ports: Vec<_> = sizes
                .iter()
                .enumerate()
                .map(|(i, &size)| {
                    let (key, tx) = s.run(1, |mut o| o.park(i, size).unwrap()).unwrap();
                    (key, Some(tx))
                })
                .collect();
            let mut cancelled = [false; 3];
            for &action in order.iter() {
                let i = action / 2;
                if action % 2 == 0 {
                    let result = ports[i].1.take().unwrap().publish(payload(sizes[i]));
                    if cancelled[i] {
                        assert_eq!(result, Err(Rejected::Cancelled(payload(sizes[i]))));
                    } else {
                        result.unwrap();
                    }
                } else {
                    assert_eq!(s.run(2, |mut o| o.cancel(&ports[i].0)).unwrap(), Some(i));
                    cancelled[i] = true;
                }
                let mut expected = Available { slots: 0, bytes: 0 };
                for j in 0..3 {
                    if cancelled[j] && ports[j].1.is_none() {
                        expected.slots += 1;
                        expected.bytes += sizes[j];
                    }
                }
                assert_eq!(s.available(), expected, "order {order:?}, action {action}");
            }
            assert_eq!(s.run(1, |mut o| o.poll()).unwrap(), None);
        }
        replay(&mut [0, 1, 2, 3, 4, 5], 0);
    }
}
