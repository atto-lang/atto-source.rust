//! Host-side foundation for the single-threaded-per-space scheduler.
//!
//! This module implements the transitions that the abstract obligations in
//! `verification/race-freedom.smt2`, `verification/deadlock-freedom.smt2` and
//! `verification/starvation-freedom.smt2` describe:
//!
//! - a generation-fenced lease with compare-and-swap admission, stale/wrong
//!   owner rejection and fail-closed generation exhaustion;
//! - a FIFO turn scheduler that bounds consecutive host-only turns while guest
//!   work is pending.
//!
//! It is host runtime code, not emitted guest code, and does not yet implement
//! actors, mailboxes, cancellation or a full executor. Tests exercise real
//! threads and deterministic schedules; they do not establish guest parity.

pub mod admission;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};

/// No carrier owns the space.
const NO_OWNER: u32 = 0;
/// Generations never wrap; at this value admission fails closed.
const MAX_GENERATION: u32 = u32::MAX;
/// Maximum consecutive host-only turns while guest work is pending.
pub const MAX_HOST_STREAK: u8 = 4;

/// Why a lease operation was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeaseError {
    /// Carrier id zero is reserved for "no owner".
    InvalidCarrier,
    /// Another carrier currently owns the space.
    Busy { owner: u32, generation: u32 },
    /// The generation counter reached its maximum; no new admission is allowed.
    Exhausted,
    /// A token issued by a different live space cannot release this space.
    WrongSpace,
    /// A release did not match the current owner and generation.
    NotOwner { owner: u32, generation: u32 },
}

/// Proof that a carrier owns a space at a specific generation.
/// Borrowing the issuing table keeps its address stable for the token's lifetime.
#[derive(Clone, Copy, Debug)]
pub struct Lease<'space> {
    space: &'space LeaseTable,
    carrier: u32,
    generation: u32,
}

impl PartialEq for Lease<'_> {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.space, other.space)
            && self.carrier == other.carrier
            && self.generation == other.generation
    }
}

impl Eq for Lease<'_> {}

impl Lease<'_> {
    pub fn carrier(self) -> u32 {
        self.carrier
    }
    pub fn generation(self) -> u32 {
        self.generation
    }
}

/// One exclusive, generation-fenced lease over a mutable space.
///
/// The owner and generation share one atomic word: `generation << 32 | owner`.
/// A release advances the generation and clears the owner in the same
/// compare-and-swap, so a stale lease can never resurrect ownership.
#[derive(Debug, Default)]
pub struct LeaseTable {
    state: AtomicU64,
}

impl LeaseTable {
    pub const fn new() -> Self {
        Self {
            state: AtomicU64::new(0),
        }
    }

    /// Acquire the space without blocking. Returns `Busy` instead of waiting,
    /// which is what makes hold-and-wait structurally impossible for callers.
    pub fn try_acquire(&self, carrier: u32) -> Result<Lease<'_>, LeaseError> {
        if carrier == NO_OWNER {
            return Err(LeaseError::InvalidCarrier);
        }
        let mut word = self.state.load(Ordering::Acquire);
        loop {
            let owner = word as u32;
            let generation = (word >> 32) as u32;
            if owner != NO_OWNER {
                return Err(LeaseError::Busy { owner, generation });
            }
            if generation == MAX_GENERATION {
                return Err(LeaseError::Exhausted);
            }
            let desired = ((generation as u64) << 32) | carrier as u64;
            match self.state.compare_exchange_weak(
                word,
                desired,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => {
                    return Ok(Lease {
                        space: self,
                        carrier,
                        generation,
                    })
                }
                Err(observed) => word = observed,
            }
        }
    }

    /// Release the space and advance its generation. A wrong owner or a stale
    /// generation is rejected and leaves the state unchanged.
    pub fn release(&self, lease: Lease<'_>) -> Result<(), LeaseError> {
        // Carrier IDs and generations can coincide across independent spaces.
        if !std::ptr::eq(self, lease.space) {
            return Err(LeaseError::WrongSpace);
        }
        let expected = ((lease.generation as u64) << 32) | lease.carrier as u64;
        let next_generation = lease
            .generation
            .checked_add(1)
            .ok_or(LeaseError::Exhausted)?;
        let next = (next_generation as u64) << 32;
        match self
            .state
            .compare_exchange(expected, next, Ordering::AcqRel, Ordering::Acquire)
        {
            Ok(_) => Ok(()),
            Err(observed) => Err(LeaseError::NotOwner {
                owner: observed as u32,
                generation: (observed >> 32) as u32,
            }),
        }
    }

    /// Current owner and generation, if the space is held.
    pub fn owner(&self) -> Option<(u32, u32)> {
        let word = self.state.load(Ordering::Acquire);
        let owner = word as u32;
        if owner == NO_OWNER {
            None
        } else {
            Some((owner, (word >> 32) as u32))
        }
    }

    /// Generation of the current free state (also valid while held).
    pub fn generation(&self) -> u32 {
        (self.state.load(Ordering::Acquire) >> 32) as u32
    }
}

/// The next unit of scheduler work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    Guest(u32),
    HostOnly,
    Idle,
}

/// FIFO guest admission with a bounded host-only streak.
///
/// While guest work is pending, at most [`MAX_HOST_STREAK`] consecutive
/// host-only turns are admitted before a guest turn is forced. A guest at FIFO
/// position `p` is served after `p` earlier guests; the worst-case wall-clock
/// turn count is therefore `(p+1) * (MAX_HOST_STREAK+1)`.
#[derive(Debug)]
pub struct TurnScheduler {
    guests: VecDeque<u32>,
    host_jobs: usize,
    host_streak: u8,
    max_host_streak: u8,
    guest_turns: u64,
}

impl Default for TurnScheduler {
    fn default() -> Self {
        Self::new()
    }
}

impl TurnScheduler {
    pub const fn new() -> Self {
        Self {
            guests: VecDeque::new(),
            host_jobs: 0,
            host_streak: 0,
            max_host_streak: MAX_HOST_STREAK,
            guest_turns: 0,
        }
    }

    /// Queue one guest request. Duplicate carriers are retained because each
    /// request is a distinct piece of work.
    pub fn enqueue_guest(&mut self, carrier: u32) {
        assert_ne!(carrier, NO_OWNER, "carrier zero is reserved");
        self.guests.push_back(carrier);
    }

    /// Queue one host-only unit of work; it never touches guest storage.
    pub fn enqueue_host(&mut self) {
        self.host_jobs += 1;
    }

    pub fn pending_guests(&self) -> usize {
        self.guests.len()
    }
    pub fn pending_host(&self) -> usize {
        self.host_jobs
    }
    pub fn host_streak(&self) -> u8 {
        self.host_streak
    }
    pub fn guest_turns(&self) -> u64 {
        self.guest_turns
    }

    /// Choose the next turn. Guest work wins when no host work is pending or
    /// when the host streak has reached its bound; otherwise host work runs.
    pub fn next_turn(&mut self) -> Turn {
        let guest_ready = !self.guests.is_empty();
        let host_ready = self.host_jobs > 0;
        if guest_ready && (!host_ready || self.host_streak >= self.max_host_streak) {
            let carrier = self.guests.pop_front().expect("checked non-empty");
            self.host_streak = 0;
            self.guest_turns += 1;
            Turn::Guest(carrier)
        } else if host_ready {
            self.host_jobs -= 1;
            self.host_streak = self.host_streak.saturating_add(1);
            Turn::HostOnly
        } else if guest_ready {
            let carrier = self.guests.pop_front().expect("checked non-empty");
            self.host_streak = 0;
            self.guest_turns += 1;
            Turn::Guest(carrier)
        } else {
            Turn::Idle
        }
    }

    /// Override the host bound for qualification tests only.
    #[cfg(test)]
    fn with_host_bound(mut self, bound: u8) -> Self {
        self.max_host_streak = bound;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicU64};
    use std::sync::Arc;

    #[test]
    fn lease_is_exclusive_and_generation_fenced() {
        let table = LeaseTable::new();
        let first = table.try_acquire(7).unwrap();
        assert_eq!(first.carrier(), 7);
        assert_eq!(first.generation(), 0);
        assert_eq!(table.owner(), Some((7, 0)));
        assert_eq!(
            table.try_acquire(8),
            Err(LeaseError::Busy {
                owner: 7,
                generation: 0
            })
        );
        assert_eq!(table.release(first), Ok(()));
        assert_eq!(table.owner(), None);
        assert_eq!(table.generation(), 1);
        let second = table.try_acquire(8).unwrap();
        assert_eq!(second.generation(), 1);
        // The released first lease is stale, not a valid way back in.
        assert!(matches!(
            table.release(first),
            Err(LeaseError::NotOwner {
                owner: 8,
                generation: 1
            })
        ));
        assert_eq!(table.release(second), Ok(()));
        assert_eq!(table.try_acquire(0), Err(LeaseError::InvalidCarrier));
    }

    #[test]
    fn generation_exhaustion_fails_closed_and_never_wraps() {
        let table = LeaseTable {
            state: AtomicU64::new((u64::from(MAX_GENERATION - 1)) << 32),
        };
        let last = table.try_acquire(1).unwrap();
        assert_eq!(last.generation(), MAX_GENERATION - 1);
        assert_eq!(table.release(last), Ok(()));
        assert_eq!(table.generation(), MAX_GENERATION);
        assert_eq!(table.try_acquire(2), Err(LeaseError::Exhausted));
        assert_eq!(table.owner(), None);
    }

    #[test]
    fn generation_exhaustion_rejects_a_forged_release() {
        let table = LeaseTable {
            state: AtomicU64::new((u64::from(MAX_GENERATION)) << 32),
        };
        let forged = Lease {
            space: &table,
            carrier: 1,
            generation: MAX_GENERATION,
        };
        assert_eq!(table.release(forged), Err(LeaseError::Exhausted));
    }

    #[test]
    fn same_ticket_numbers_do_not_authorize_another_space() {
        let left = LeaseTable::new();
        let right = LeaseTable::new();
        for generation in 0..3 {
            let a = left.try_acquire(7).unwrap();
            let b = right.try_acquire(7).unwrap();
            assert_ne!(a, b);
            assert_eq!(left.release(b), Err(LeaseError::WrongSpace));
            assert_eq!(right.release(a), Err(LeaseError::WrongSpace));
            assert_eq!(left.owner(), Some((7, generation)));
            assert_eq!(right.owner(), Some((7, generation)));
            left.release(a).unwrap();
            assert!(matches!(right.try_acquire(9), Err(LeaseError::Busy { .. })));
            right.release(b).unwrap();
        }
    }

    #[test]
    fn lease_excludes_concurrent_carriers_on_real_threads() {
        let table = Arc::new(LeaseTable::new());
        let inside = Arc::new(AtomicBool::new(false));
        let overlaps = Arc::new(AtomicU64::new(0));
        let acquisitions = Arc::new(AtomicU64::new(0));
        std::thread::scope(|scope| {
            for carrier in 1..=2u32 {
                let table = Arc::clone(&table);
                let inside = Arc::clone(&inside);
                let overlaps = Arc::clone(&overlaps);
                let acquisitions = Arc::clone(&acquisitions);
                scope.spawn(move || {
                    for _ in 0..20_000 {
                        let Ok(lease) = table.try_acquire(carrier) else {
                            std::hint::spin_loop();
                            continue;
                        };
                        if inside.swap(true, Ordering::AcqRel) {
                            overlaps.fetch_add(1, Ordering::Relaxed);
                        }
                        acquisitions.fetch_add(1, Ordering::Relaxed);
                        std::hint::spin_loop();
                        inside.store(false, Ordering::Release);
                        table.release(lease).unwrap();
                    }
                });
            }
        });
        assert_eq!(
            overlaps.load(Ordering::Relaxed),
            0,
            "two carriers overlapped"
        );
        assert!(acquisitions.load(Ordering::Relaxed) > 0);
        assert_eq!(table.owner(), None);
    }

    #[test]
    fn fifo_admission_preserves_request_order() {
        let mut scheduler = TurnScheduler::new();
        for carrier in [3, 1, 2] {
            scheduler.enqueue_guest(carrier);
        }
        assert_eq!(scheduler.next_turn(), Turn::Guest(3));
        assert_eq!(scheduler.next_turn(), Turn::Guest(1));
        assert_eq!(scheduler.next_turn(), Turn::Guest(2));
        assert_eq!(scheduler.next_turn(), Turn::Idle);
        assert_eq!(scheduler.guest_turns(), 3);
    }

    #[test]
    fn host_streak_is_bounded_while_guest_work_is_pending() {
        let mut scheduler = TurnScheduler::new();
        scheduler.enqueue_guest(9);
        for _ in 0..32 {
            scheduler.enqueue_host();
        }
        let mut streak = 0u8;
        let mut max_streak = 0u8;
        let mut guest_at = None;
        for turn in 0..64 {
            match scheduler.next_turn() {
                Turn::HostOnly => {
                    streak += 1;
                    max_streak = max_streak.max(streak);
                }
                Turn::Guest(9) => {
                    guest_at = Some(turn);
                    streak = 0;
                }
                other => panic!("unexpected {other:?}"),
            }
            if guest_at.is_some() {
                break;
            }
        }
        assert_eq!(
            guest_at,
            Some(MAX_HOST_STREAK as usize),
            "guest must be forced after the host bound"
        );
        assert_eq!(max_streak, MAX_HOST_STREAK);
    }

    #[test]
    fn guest_is_not_starved_by_a_continuous_host_flood() {
        let mut scheduler = TurnScheduler::new();
        scheduler.enqueue_guest(4);
        let mut guest_at = None;
        for turn in 0..1_000 {
            scheduler.enqueue_host();
            if scheduler.next_turn() == Turn::Guest(4) {
                guest_at = Some(turn);
                break;
            }
        }
        let served = guest_at.expect("guest starved by host flood");
        assert!(served <= MAX_HOST_STREAK as usize);
    }

    #[test]
    fn bigger_host_bound_is_observable_and_still_bounded() {
        let mut scheduler = TurnScheduler::new().with_host_bound(2);
        scheduler.enqueue_guest(1);
        for _ in 0..8 {
            scheduler.enqueue_host();
        }
        assert_eq!(scheduler.next_turn(), Turn::HostOnly);
        assert_eq!(scheduler.next_turn(), Turn::HostOnly);
        assert_eq!(scheduler.next_turn(), Turn::Guest(1));
    }
}
