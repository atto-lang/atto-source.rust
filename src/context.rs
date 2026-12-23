//! Polled host completion mailbox for a single execution context.
//! Only the owner has frames. Worker capabilities are consumed on publish.
//! Admission bounds live frames and queued results by count. Payload bytes,
//! external handles and worker lifetimes need separate quotas.
use std::collections::VecDeque;
use std::num::NonZeroUsize;
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TryRecvError};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Granddad,
    Actor,
}

/// Live keys retain distinct allocation identities even across restarts.
#[derive(Debug)]
pub struct Key(Arc<()>);

#[derive(Debug)]
pub struct Completion<T>(SyncSender<T>);

impl<T> Completion<T> {
    /// One slot and a unique sender. Publication can still lose to cancellation
    /// before the owner polls. A disconnected receiver returns the payload.
    pub fn publish(self, value: T) -> Result<(), T> {
        self.0.send(value).map_err(|err| err.0)
    }
}

struct Pending<F, T> {
    identity: Arc<()>,
    frame: F,
    inbox: Receiver<T>,
}

/// F holds a stackless resume point and live locals. Only T crosses the
/// worker boundary. Guest transfer checks must additionally exclude aliases
/// to mutable guest storage, even for host values implementing Send.
pub struct Context<F, T> {
    kind: Kind,
    capacity: NonZeroUsize,
    pending: VecDeque<Pending<F, T>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Turn<F, T> {
    Resume(F, T),
    Abandoned(F),
}

impl<F, T> Context<F, T> {
    pub fn new(kind: Kind, capacity: NonZeroUsize) -> Self {
        Self {
            kind,
            capacity,
            pending: VecDeque::new(),
        }
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }
    pub fn pending(&self) -> usize {
        self.pending.len()
    }

    /// Reserve before dispatch. On overload return the unmodified frame.
    pub fn suspend(&mut self, frame: F) -> Result<(Key, Completion<T>), F> {
        if self.pending.len() >= self.capacity.get() {
            return Err(frame);
        }
        let identity = Arc::new(());
        let key = Key(Arc::clone(&identity));
        let (sender, inbox) = sync_channel(1);
        self.pending.push_back(Pending {
            identity,
            frame,
            inbox,
        });
        Ok((key, Completion(sender)))
    }

    pub fn cancel(&mut self, key: &Key) -> Option<F> {
        let i = self
            .pending
            .iter()
            .position(|p| Arc::ptr_eq(&key.0, &p.identity))?;
        self.pending.remove(i).map(|p| p.frame)
    }

    /// Inspect at most one rotation. Skip stalled publishers.
    pub fn poll_turn(&mut self) -> Option<Turn<F, T>> {
        for _ in 0..self.pending.len() {
            let p = self.pending.pop_front()?;
            match p.inbox.try_recv() {
                Ok(value) => return Some(Turn::Resume(p.frame, value)),
                Err(TryRecvError::Disconnected) => return Some(Turn::Abandoned(p.frame)),
                Err(TryRecvError::Empty) => self.pending.push_back(p),
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn bounded_admission_and_no_head_of_line_blocking() {
        for kind in [Kind::Granddad, Kind::Actor] {
            let mut c = Context::new(kind, NonZeroUsize::new(2).unwrap());
            let (first, slow) = c.suspend(1).unwrap();
            let (_, fast) = c.suspend(2).unwrap();
            assert_eq!(c.suspend(3).unwrap_err(), 3);
            fast.publish(42).unwrap();
            assert_eq!(c.poll_turn(), Some(Turn::Resume(2, 42)));
            assert_eq!(c.poll_turn(), None);
            drop(slow);
            assert_eq!(c.poll_turn(), Some(Turn::Abandoned(1)));
            assert_eq!(c.cancel(&first), None);
            assert_eq!(c.pending(), 0);
        }
    }

    #[test]
    fn stale_and_foreign_keys_cannot_cancel_a_replacement() {
        let make = || Context::<u32, u32>::new(Kind::Actor, NonZeroUsize::MIN);
        let mut a = make();
        let mut b = make();
        let (old, late) = a.suspend(1).unwrap();
        let (_, other) = b.suspend(1).unwrap();
        assert_eq!(b.cancel(&old), None);
        assert_eq!(a.cancel(&old), Some(1));
        let (_, fresh) = a.suspend(2).unwrap();
        assert_eq!(a.cancel(&old), None);
        assert_eq!(late.publish(11), Err(11));
        drop(a);
        let mut replacement = make();
        let (_, new) = replacement.suspend(1).unwrap();
        assert_eq!(fresh.publish(12), Err(12));
        new.publish(13).unwrap();
        other.publish(14).unwrap();
        assert_eq!(replacement.poll_turn(), Some(Turn::Resume(1, 13)));
        assert_eq!(b.poll_turn(), Some(Turn::Resume(1, 14)));
    }

    #[test]
    fn publication_can_be_cancelled_before_delivery() {
        let mut c = Context::new(Kind::Granddad, NonZeroUsize::MIN);
        let (key, tx) = c.suspend(7).unwrap();
        let value = Arc::new(5);
        tx.publish(Arc::clone(&value)).unwrap();
        assert_eq!(c.cancel(&key), Some(7));
        assert_eq!(Arc::strong_count(&value), 1);
        assert_eq!(c.poll_turn(), None);
    }

    #[test]
    fn non_send_frame_stays_local_in_both_modes() {
        use std::rc::Rc;
        for threaded in [false, true] {
            let mut c = Context::new(Kind::Actor, NonZeroUsize::MIN);
            let frame = Rc::new(7);
            let (key, tx) = c.suspend(Rc::clone(&frame)).unwrap();
            if threaded {
                thread::spawn(move || tx.publish(8))
                    .join()
                    .unwrap()
                    .unwrap();
            } else {
                tx.publish(8).unwrap();
            }
            let Some(Turn::Resume(f, 8)) = c.poll_turn() else {
                panic!("missing result")
            };
            assert!(Rc::ptr_eq(&f, &frame));
            assert!(c.cancel(&key).is_none());
            assert!(c.poll_turn().is_none());
        }
    }

    #[test]
    fn concurrent_cancel_returns_frame_once_and_releases_payload() {
        for _ in 0..64 {
            let mut c = Context::new(Kind::Actor, NonZeroUsize::MIN);
            let (key, tx) = c.suspend(1).unwrap();
            let value = Arc::new(3);
            let payload = Arc::clone(&value);
            let handle = thread::spawn(move || tx.publish(payload));
            assert_eq!(c.cancel(&key), Some(1));
            drop(handle.join().unwrap());
            assert_eq!(Arc::strong_count(&value), 1);
            assert_eq!(c.cancel(&key), None);
            assert_eq!(c.poll_turn(), None);
        }
    }
}
