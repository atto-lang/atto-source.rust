//! One synchronization domain for an entire owner/generation word or ID.
//! The locked path is for ordinary std hosts, not hard real-time deployment.
#[cfg(all(target_has_atomic = "64", not(feature = "force-locked-u64")))]
mod backend {
    use std::sync::atomic::{AtomicU64, Ordering};

    #[derive(Debug, Default)]
    pub(crate) struct Word(AtomicU64);

    impl Word {
        pub(crate) const fn new(value: u64) -> Self {
            Self(AtomicU64::new(value))
        }

        pub(crate) fn load(&self) -> u64 {
            self.0.load(Ordering::Acquire)
        }

        // The closure must be pure: CAS contention can repeat it.
        pub(crate) fn update<E>(&self, f: impl Fn(u64) -> Result<u64, E>) -> Result<u64, E> {
            let mut old = self.load();
            loop {
                let next = f(old)?;
                match self
                    .0
                    .compare_exchange_weak(old, next, Ordering::AcqRel, Ordering::Acquire)
                {
                    Ok(_) => return Ok(next),
                    Err(observed) => old = observed,
                }
            }
        }

        pub(crate) fn try_update<E>(
            &self,
            _: E,
            f: impl Fn(u64) -> Result<u64, E>,
        ) -> Result<u64, E> {
            self.update(f)
        }
    }
}

#[cfg(any(not(target_has_atomic = "64"), feature = "force-locked-u64"))]
mod backend {
    use std::sync::{Mutex, TryLockError};

    #[derive(Debug, Default)]
    pub(crate) struct Word(Mutex<u64>);

    impl Word {
        pub(crate) const fn new(value: u64) -> Self {
            Self(Mutex::new(value))
        }

        pub(crate) fn load(&self) -> u64 {
            *self.0.lock().expect("poisoned runtime word")
        }

        pub(crate) fn update<E>(&self, f: impl Fn(u64) -> Result<u64, E>) -> Result<u64, E> {
            let mut guard = self.0.lock().expect("poisoned runtime word");
            *guard = f(*guard)?;
            Ok(*guard)
        }

        pub(crate) fn try_update<E>(
            &self,
            busy: E,
            f: impl Fn(u64) -> Result<u64, E>,
        ) -> Result<u64, E> {
            let mut guard = match self.0.try_lock() {
                Ok(guard) => guard,
                Err(TryLockError::WouldBlock) => return Err(busy),
                Err(TryLockError::Poisoned(_)) => panic!("poisoned runtime word"),
            };
            *guard = f(*guard)?;
            Ok(*guard)
        }
    }

    #[test]
    fn admission_cannot_block_on_another_transition() {
        let word = Word::new(9);
        let guard = word.0.lock().unwrap();
        assert_eq!(word.try_update("busy", |_| Ok(0)), Err("busy"));
        assert_eq!(*guard, 9);
    }
}

pub(crate) use backend::Word;

impl Word {
    pub(crate) fn next_id(&self) -> Option<u64> {
        self.update(|old| old.checked_add(1).ok_or(())).ok()
    }
}

#[test]
fn exhausted_ids_do_not_wrap() {
    let word = Word::new(u64::MAX - 1);
    assert_eq!(word.next_id(), Some(u64::MAX));
    assert_eq!(word.next_id(), None);
    assert_eq!(word.load(), u64::MAX);
}

#[test]
fn identifiers_are_unique_across_a_word_carry_under_contention() {
    let word = Word::new(u32::MAX as u64 - 100);
    let start = word.load();
    let mut ids = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..4)
            .map(|_| {
                scope.spawn(|| {
                    (0..1000)
                        .map(|_| word.next_id().unwrap())
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap())
            .collect::<Vec<_>>()
    });
    ids.sort_unstable();
    assert_eq!(ids, (start + 1..=start + 4000).collect::<Vec<_>>());
}
