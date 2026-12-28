//! Budgets one guest shares across all of its route listeners.
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

/// Bytes of validated video snapshots a guest may keep on disk at once.
pub(super) const MAX_SNAPSHOT_BYTES: u64 = 64 * 1024 * 1024;
/// Bytes of validated video snapshots all guests in this process may keep on disk at once.
const MAX_PROCESS_SNAPSHOT_BYTES: u64 = 256 * 1024 * 1024;
/// Concurrent request workers, including long-lived tunnels, across a guest's routes.
pub(super) const MAX_WORKERS: usize = 64;
/// Concurrent request workers of all guests in this process.
const MAX_PROCESS_WORKERS: usize = 256;

static PROCESS_SNAPSHOT_BYTES: AtomicU64 = AtomicU64::new(0);
static PROCESS_WORKERS: AtomicUsize = AtomicUsize::new(0);

fn acquire(counter: &AtomicUsize, max: usize) -> bool {
    counter
        .try_update(Ordering::AcqRel, Ordering::Acquire, |n| (n < max).then_some(n + 1))
        .is_ok()
}

#[derive(Default)]
pub(in crate::policy) struct Quota {
    snapshot_bytes: AtomicU64,
    workers: AtomicUsize,
}

impl Quota {
    /// Reserves `bytes` of snapshot storage, or refuses without reserving anything.
    pub(super) fn reserve(&self, bytes: u64) -> bool {
        self.reserve_against(&PROCESS_SNAPSHOT_BYTES, MAX_PROCESS_SNAPSHOT_BYTES, bytes)
    }

    fn reserve_against(&self, process: &AtomicU64, process_max: u64, bytes: u64) -> bool {
        let local_ok = self
            .snapshot_bytes
            .try_update(Ordering::AcqRel, Ordering::Acquire, |used| {
                used.checked_add(bytes)
                    .filter(|total| *total <= MAX_SNAPSHOT_BYTES)
            })
            .is_ok();
        if !local_ok {
            return false;
        }
        let proc_ok = process
            .try_update(Ordering::AcqRel, Ordering::Acquire, |used| {
                used.checked_add(bytes)
                    .filter(|total| *total <= process_max)
            })
            .is_ok();
        if !proc_ok {
            self.snapshot_bytes.fetch_sub(bytes, Ordering::AcqRel);
            return false;
        }
        true
    }

    pub(super) fn release(&self, bytes: u64) {
        self.release_against(&PROCESS_SNAPSHOT_BYTES, bytes);
    }

    fn release_against(&self, process: &AtomicU64, bytes: u64) {
        self.snapshot_bytes.fetch_sub(bytes, Ordering::AcqRel);
        process.fetch_sub(bytes, Ordering::AcqRel);
    }

    pub(super) fn worker(self: &Arc<Self>) -> Option<Worker> {
        if !acquire(&self.workers, MAX_WORKERS) {
            return None;
        }
        if !acquire(&PROCESS_WORKERS, MAX_PROCESS_WORKERS) {
            self.workers.fetch_sub(1, Ordering::AcqRel);
            return None;
        }
        Some(Worker(self.clone()))
    }

    #[cfg(test)]
    pub(super) fn usage(&self) -> (u64, usize) {
        (
            self.snapshot_bytes.load(Ordering::Acquire),
            self.workers.load(Ordering::Acquire),
        )
    }
}

/// One admitted request worker. Dropping it returns the slot.
pub(super) struct Worker(Arc<Quota>);

impl Drop for Worker {
    fn drop(&mut self) {
        self.0.workers.fetch_sub(1, Ordering::AcqRel);
        PROCESS_WORKERS.fetch_sub(1, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_snapshot_cap_bounds_aggregate_and_rolls_back_per_guest() {
        let process = AtomicU64::new(0);
        let guests: Vec<_> = (0..5).map(|_| Quota::default()).collect();
        for g in &guests[..4] {
            assert!(g.reserve_against(&process, MAX_PROCESS_SNAPSHOT_BYTES, MAX_SNAPSHOT_BYTES));
        }
        assert!(!guests[4].reserve_against(&process, MAX_PROCESS_SNAPSHOT_BYTES, 1));
        assert_eq!(guests[4].usage().0, 0);
        assert_eq!(process.load(Ordering::Acquire), MAX_PROCESS_SNAPSHOT_BYTES);
        for g in &guests[..4] {
            g.release_against(&process, MAX_SNAPSHOT_BYTES);
        }
        assert!(guests[4].reserve_against(&process, MAX_PROCESS_SNAPSHOT_BYTES, 1));
        guests[4].release_against(&process, 1);
        assert_eq!(process.load(Ordering::Acquire), 0);
    }
}
