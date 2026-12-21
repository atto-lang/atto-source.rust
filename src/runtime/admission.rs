//! Host-side receiver for one placement. A trusted adapter supplies identity,
//! authorization and receiver-clock ticks. Never derive these from a DATA frame.
//! Placement generations are independent of scheduler carrier leases.
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    pub tenant: u64,
    pub actor: u64,
    pub endpoint: u64,
    pub generation: u64,
    pub epoch: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attempt {
    pub target: Placement,
    pub principal: u64,
    pub protocol: u64,
    pub deadline: u64,
}

/// Snapshot from authenticated transport and the local placement directory.
/// allowed includes capability, graph and protocol compatibility decisions.
#[derive(Clone, Copy, Debug)]
pub struct Current {
    pub owner: Placement,
    pub principal: u64,
    pub protocol: u64,
    pub allowed: bool,
    pub accepting: bool,
    pub now: u64,
    pub expires: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Reject { Denied, Fenced, Deadline, Draining, Full }

fn validate(request: Attempt, current: Current) -> Result<(), Reject> {
    if !current.allowed || request.principal != current.principal || request.protocol != current.protocol {
        return Err(Reject::Denied);
    }
    if current.now >= request.deadline { return Err(Reject::Deadline); }
    if request.target != current.owner || current.now >= current.expires { return Err(Reject::Fenced); }
    if !current.accepting { return Err(Reject::Draining); }
    Ok(())
}

#[derive(Default, Debug)]
struct Usage { slots: usize, bytes: usize }

/// Dropped after the payload. There is no public release or clone operation.
#[derive(Debug)]
struct Charge { usage: Arc<Mutex<Usage>>, bytes: usize }

impl Drop for Charge {
    fn drop(&mut self) {
        let mut usage = self.usage.lock().unwrap_or_else(|e| e.into_inner());
        usage.slots -= 1;
        usage.bytes -= self.bytes;
    }
}

#[derive(Debug)]
pub struct Delivery {
    request: Attempt,
    payload: Box<[u8]>,
    _charge: Charge,
}

impl Delivery {
    /// Preflight only. Storage must still atomically fence the commit.
    pub fn recheck(&self, current: Current) -> Result<&[u8], Reject> {
        validate(self.request, current)?;
        Ok(&self.payload)
    }
}

/// Keep one mailbox across handoffs. Its exclusive producer serializes
/// enqueue/dequeue. A delivery can drain on a different carrier thread.
pub struct Mailbox {
    identity: (u64, u64, u64),
    slots: usize,
    bytes: usize,
    usage: Arc<Mutex<Usage>>,
    queue: VecDeque<Delivery>,
}

impl Mailbox {
    pub fn new(owner: Placement, slots: usize, bytes: usize) -> Self {
        Self {
            identity: (owner.tenant, owner.actor, owner.endpoint),
            slots, bytes, usage: Arc::default(), queue: VecDeque::new(),
        }
    }

    pub fn admit(&mut self, request: Attempt, current: Current, payload: Box<[u8]>) -> Result<(), Reject> {
        validate(request, current)?;
        let p = request.target;
        if self.identity != (p.tenant, p.actor, p.endpoint) { return Err(Reject::Fenced); }
        let len = payload.len();
        let mut used = self.usage.lock().map_err(|_| Reject::Full)?;
        if used.slots >= self.slots || len > self.bytes - used.bytes { return Err(Reject::Full); }
        self.queue.try_reserve(1).map_err(|_| Reject::Full)?;
        let usage = Arc::clone(&self.usage);
        used.slots += 1;
        used.bytes += len;
        drop(used);
        self.queue.push_back(Delivery { request, payload, _charge: Charge { usage, bytes: len } });
        Ok(())
    }

    pub fn take(&mut self) -> Option<Delivery> { self.queue.pop_front() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (Attempt, Current) {
        let owner = Placement { tenant: 1, actor: 2, endpoint: 3, generation: 4, epoch: 5 };
        (Attempt { target: owner, principal: 6, protocol: 7, deadline: 20 },
         Current { owner, principal: 6, protocol: 7, allowed: true, accepting: true, now: 1, expires: 30 })
    }

    #[test]
    fn handoff_holds_bytes_until_worker_drops_payload() {
        let (mut req, mut live) = setup();
        let mut mailbox = Mailbox::new(live.owner, 2, 3);
        mailbox.admit(req, live, vec![1; 3].into_boxed_slice()).unwrap();
        let work = mailbox.take().unwrap();
        assert_eq!(work.recheck(live).unwrap(), &[1; 3]);
        live.owner.epoch += 1;
        assert_eq!(work.recheck(live), Err(Reject::Fenced));
        req.target = live.owner;
        assert_eq!(mailbox.admit(req, live, vec![0].into_boxed_slice()), Err(Reject::Full));
        std::thread::spawn(move || drop(work)).join().unwrap();
        mailbox.admit(req, live, vec![2; 3].into_boxed_slice()).unwrap();
    }

    #[test]
    fn denials_do_not_spend_slots_and_empty_frames_still_cost_one() {
        let (req, live) = setup();
        let mut mailbox = Mailbox::new(live.owner, 1, 3);
        let empty = || Vec::<u8>::new().into_boxed_slice();
        for (current, error) in [
            (Current { allowed: false, ..live }, Reject::Denied),
            (Current { principal: 0, ..live }, Reject::Denied),
            (Current { now: 20, ..live }, Reject::Deadline),
            (Current { accepting: false, ..live }, Reject::Draining),
            (Current { expires: 1, ..live }, Reject::Fenced),
        ] {
            assert_eq!(mailbox.admit(req, current, empty()), Err(error));
        }
        let other = Placement { actor: 42, ..live.owner };
        assert_eq!(mailbox.admit(Attempt { target: other, ..req },
            Current { owner: other, ..live }, empty()), Err(Reject::Fenced));
        mailbox.admit(req, live, empty()).unwrap();
        assert_eq!(mailbox.admit(req, live, empty()), Err(Reject::Full));
        drop(mailbox.take());
        mailbox.admit(req, live, empty()).unwrap();
    }
}
