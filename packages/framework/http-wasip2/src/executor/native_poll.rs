//! Deterministic native `Pollable` handle and zero-alloc `<= 4` poll driver mirroring
//! `wasip2::io::poll` semantics on host targets for testing and benchmarking.

use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use super::INLINE_POLL_CAP;

type ReadyHook = Mutex<Option<Box<dyn FnOnce() + Send + Sync>>>;

struct NativePollableState {
    remaining_polls: AtomicUsize,
    parent_live_children: Option<Arc<AtomicUsize>>,
    clock_advance: Option<(Arc<AtomicU64>, u64)>,
    on_ready: Option<ReadyHook>,
}

impl NativePollableState {
    fn fire_ready_effects(&self) {
        if let Some((clock, target_ns)) = &self.clock_advance {
            let _ = clock.fetch_max(*target_ns, Ordering::AcqRel);
        }
        if let Some(hook_cell) = &self.on_ready
            && let Some(cb) = hook_cell.lock().unwrap_or_else(|e| e.into_inner()).take()
        {
            cb();
        }
    }
}

impl Drop for NativePollableState {
    fn drop(&mut self) {
        if let Some(counter) = &self.parent_live_children {
            counter.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

enum NativePollableKind {
    AlwaysReady,
    Tracked(Arc<NativePollableState>),
}

/// Deterministic host-target `Pollable` mirror for testing the `wasi:io/poll` reactor,
/// streaming chunk waits, clock deadlines, and child-resource drop order natively.
pub struct Pollable {
    kind: NativePollableKind,
}

impl Pollable {
    /// Zero-allocation pollable that is immediately ready on first check.
    #[inline]
    pub const fn ready_now() -> Self {
        Self {
            kind: NativePollableKind::AlwaysReady,
        }
    }

    /// Pollable that becomes ready after `polls` reactor poll rounds (`0` = ready now).
    pub fn after_polls(polls: usize) -> Self {
        Self::tracked(polls, None, None)
    }

    /// Pollable that never becomes ready (used to verify timeout races and stalled-poll guards).
    pub fn never() -> Self {
        Self::tracked(usize::MAX, None, None)
    }

    /// Internal constructor supporting parent child-resource tracking and simulated clock jumps.
    pub(crate) fn tracked(
        polls: usize,
        parent_live_children: Option<Arc<AtomicUsize>>,
        clock_advance: Option<(Arc<AtomicU64>, u64)>,
    ) -> Self {
        Self::tracked_internal(polls, parent_live_children, clock_advance, None)
    }

    /// Internal constructor also deferring a side effect (e.g. replenishing stream budget or
    /// completing a pending flush) until the pollable is actually observed ready / awaited.
    pub(crate) fn tracked_with_on_ready(
        polls: usize,
        parent_live_children: Option<Arc<AtomicUsize>>,
        on_ready: impl FnOnce() + Send + Sync + 'static,
    ) -> Self {
        Self::tracked_internal(
            polls,
            parent_live_children,
            None,
            Some(Mutex::new(Some(Box::new(on_ready)))),
        )
    }

    fn tracked_internal(
        polls: usize,
        parent_live_children: Option<Arc<AtomicUsize>>,
        clock_advance: Option<(Arc<AtomicU64>, u64)>,
        on_ready: Option<ReadyHook>,
    ) -> Self {
        if let Some(counter) = &parent_live_children {
            counter.fetch_add(1, Ordering::AcqRel);
        }
        Self {
            kind: NativePollableKind::Tracked(Arc::new(NativePollableState {
                remaining_polls: AtomicUsize::new(polls),
                parent_live_children,
                clock_advance,
                on_ready,
            })),
        }
    }

    /// Returns `true` if this pollable is already ready without waiting.
    #[inline]
    pub fn ready(&self) -> bool {
        match &self.kind {
            NativePollableKind::AlwaysReady => true,
            NativePollableKind::Tracked(state) => {
                if state.remaining_polls.load(Ordering::Acquire) == 0 {
                    state.fire_ready_effects();
                    true
                } else {
                    false
                }
            }
        }
    }

    fn remaining(&self) -> usize {
        match &self.kind {
            NativePollableKind::AlwaysReady => 0,
            NativePollableKind::Tracked(state) => state.remaining_polls.load(Ordering::Acquire),
        }
    }

    fn advance(&self, delta: usize) -> bool {
        match &self.kind {
            NativePollableKind::AlwaysReady => true,
            NativePollableKind::Tracked(state) => {
                let prev = state.remaining_polls.load(Ordering::Acquire);
                if prev == usize::MAX {
                    return false;
                }
                let next = prev.saturating_sub(delta);
                state.remaining_polls.store(next, Ordering::Release);
                if next == 0 {
                    state.fire_ready_effects();
                    true
                } else {
                    false
                }
            }
        }
    }
}

pub(super) struct PollIndices {
    inline: [u32; INLINE_POLL_CAP],
    count: usize,
    overflow: Option<Vec<u32>>,
}

impl PollIndices {
    #[inline]
    fn new() -> Self {
        Self {
            inline: [0; INLINE_POLL_CAP],
            count: 0,
            overflow: None,
        }
    }

    #[inline]
    fn push(&mut self, idx: u32) {
        if self.overflow.is_none() && self.count < INLINE_POLL_CAP {
            self.inline[self.count] = idx;
            self.count += 1;
        } else {
            let vec = self.overflow.get_or_insert_with(|| {
                let mut v = Vec::with_capacity(self.count + 4);
                v.extend_from_slice(&self.inline[..self.count]);
                v
            });
            vec.push(idx);
        }
    }

    #[inline]
    pub(super) fn as_slice(&self) -> &[u32] {
        match &self.overflow {
            Some(v) => v.as_slice(),
            None => &self.inline[..self.count],
        }
    }
}

pub(super) fn poll_one(p: &Pollable) -> bool {
    let rem = p.remaining();
    if rem == usize::MAX {
        return false;
    }
    p.advance(rem)
}

pub(super) fn poll_many_into(pollables: &[&Pollable]) -> PollIndices {
    let mut ready = PollIndices::new();
    let mut min_finite = usize::MAX;
    for (idx, p) in pollables.iter().enumerate() {
        let rem = p.remaining();
        if rem == 0 {
            let _ = p.ready();
            if let Ok(u) = u32::try_from(idx) {
                ready.push(u);
            }
        } else if rem < min_finite {
            min_finite = rem;
        }
    }
    if !ready.as_slice().is_empty() {
        return ready;
    }
    if min_finite == usize::MAX {
        return ready;
    }
    for (idx, p) in pollables.iter().enumerate() {
        if p.advance(min_finite)
            && let Ok(u) = u32::try_from(idx)
        {
            ready.push(u);
        }
    }
    ready
}
