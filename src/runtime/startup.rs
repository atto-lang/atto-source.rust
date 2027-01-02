//! Bounded serial host for compiler-generated, synchronous scalar workers.
//! The logical handle owns the FIFO. A replacement only changes its generation.
//! Startup and DATA take checked function pointers, never guest source strings.
use super::LeaseTable;
use std::collections::VecDeque;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Failure {
    Limit,
    Full,
    Startup,
    Retired,
    Stale,
    Arithmetic,
    Exhausted,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Event {
    Reply(i64),
    Restarted(u32),
}

pub type Initialize = fn(&[i64]) -> Option<i64>;
pub type Receive = fn(&mut i64, i64) -> Option<i64>;

pub struct Worker {
    lease: LeaseTable,
    inputs: Box<[i64]>,
    initialize: Initialize,
    receive: Receive,
    generation: u32,
    remaining: u32,
    committed: Option<i64>,
    mail: VecDeque<i64>,
    capacity: usize,
}

impl Worker {
    /// Reserve the input copy, scalar checkpoint and bounded mail slots before READY.
    pub fn spawn(
        values: &[i64],
        initialize: Initialize,
        receive: Receive,
        restarts: u32,
        capacity: usize,
        byte_limit: usize,
    ) -> Result<Self, Failure> {
        if !(1..=256).contains(&values.len())
            || restarts > 128
            || !(1..=10000).contains(&capacity)
            || (values.len() + 1 + capacity) * 8 > byte_limit
        {
            return Err(Failure::Limit);
        }
        let inputs: Box<[i64]> = values.into();
        let initial = initialize(&inputs).ok_or(Failure::Startup)?;
        Ok(Self {
            lease: LeaseTable::new(),
            inputs,
            initialize,
            receive,
            generation: 1,
            remaining: restarts,
            committed: Some(initial),
            mail: VecDeque::with_capacity(capacity),
            capacity,
        })
    }

    pub fn generation(&self) -> u32 {
        self.generation
    }
    pub fn reserved_bytes(&self) -> usize {
        (self.inputs.len() + self.capacity + usize::from(self.committed.is_some())) * 8
    }

    pub fn send(&mut self, value: i64) -> Result<(), Failure> {
        if self.committed.is_none() {
            return Err(Failure::Retired);
        }
        if self.mail.len() >= self.capacity {
            return Err(Failure::Full);
        }
        self.mail.push_back(value);
        Ok(())
    }

    /// The scheduler supplies the generation observed when it claimed work.
    /// An old claim cannot consume another incarnation's first message.
    pub fn step(&mut self, generation: u32) -> Result<Option<Event>, Failure> {
        let mut next = self.committed.ok_or(Failure::Retired)?;
        if generation != self.generation {
            return Err(Failure::Stale);
        }
        let Some(&value) = self.mail.front() else {
            return Ok(None);
        };
        let lease = self.lease.try_acquire(1).map_err(|_| Failure::Stale)?;
        self.mail.pop_front();
        let reply = (self.receive)(&mut next, value);
        self.lease.release(lease).map_err(|_| Failure::Stale)?;
        if let Some(output) = reply {
            self.committed = Some(next);
            return Ok(Some(Event::Reply(output)));
        }
        if self.remaining == 0 {
            let error = if self.generation == 1 {
                Failure::Arithmetic
            } else {
                Failure::Exhausted
            };
            self.retire();
            return Err(error);
        }
        // Initialization validates the original immutable inputs. The new turn
        // starts from the last commit, never the local copy that failed.
        if (self.initialize)(&self.inputs).is_none() {
            self.retire();
            return Err(Failure::Startup);
        }
        self.generation += 1;
        self.remaining -= 1;
        Ok(Some(Event::Restarted(self.generation)))
    }

    pub fn retire(&mut self) {
        self.inputs = Box::default();
        self.committed = None;
        self.mail = VecDeque::new();
        self.capacity = 0;
    }
}
