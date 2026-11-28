//! Compact single-threaded `wasi:io/poll` reactor and `block_on` executor.
//!
//! Design invariants:
//! - **Ready-on-first-poll fast path**: zero heap allocations and zero `wasi:io/poll` syscalls
//!   when a future resolves on its first poll.
//! - **Suspended path**: blocks via `wasip2::io::poll::poll` (or `Pollable::block` when exactly
//!   one pollable is active) until a registered `Pollable` resolves.
//! - **Fail-closed on stalled futures**: returning `Poll::Pending` with zero registered pollables
//!   and no self-wake returns `Err(ExecutorError::StalledFuture)` instead of spinning or trapping.

use core::cell::{Cell, RefCell};
use core::future::Future;
use core::pin::{pin, Pin};
use core::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};

use crate::error::ExecutorError;

const MAX_CONSECUTIVE_SELF_WAKES: usize = 65_536;

/// Platform `Pollable` handle: real `wasip2::io::poll::Pollable` on `wasm32-wasip2`, and a
/// deterministic native pollable handle on host targets for faithful mock/reactor testing.
#[cfg(all(target_arch = "wasm32", target_os = "wasi"))]
pub type Pollable = wasip2::io::poll::Pollable;

#[cfg(not(all(target_arch = "wasm32", target_os = "wasi")))]
pub use native_poll::Pollable;

#[cfg(not(all(target_arch = "wasm32", target_os = "wasi")))]
mod native_poll {
    use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::sync::Arc;

    struct NativePollableState {
        remaining_polls: AtomicUsize,
        parent_live_children: Option<Arc<AtomicUsize>>,
        clock_advance: Option<(Arc<AtomicU64>, u64)>,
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
            if let Some(counter) = &parent_live_children {
                counter.fetch_add(1, Ordering::AcqRel);
            }
            Self {
                kind: NativePollableKind::Tracked(Arc::new(NativePollableState {
                    remaining_polls: AtomicUsize::new(polls),
                    parent_live_children,
                    clock_advance,
                })),
            }
        }

        #[inline]
        pub fn ready(&self) -> bool {
            match &self.kind {
                NativePollableKind::AlwaysReady => true,
                NativePollableKind::Tracked(state) => {
                    state.remaining_polls.load(Ordering::Acquire) == 0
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
                        if let Some((clock, target_ns)) = &state.clock_advance {
                            let _ = clock.fetch_max(*target_ns, Ordering::AcqRel);
                        }
                        true
                    } else {
                        false
                    }
                }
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

    pub(super) fn poll_many(pollables: &[&Pollable]) -> Vec<u32> {
        let mut ready = Vec::new();
        let mut min_finite = usize::MAX;
        for (idx, p) in pollables.iter().enumerate() {
            let rem = p.remaining();
            if rem == 0 {
                if let Ok(u) = u32::try_from(idx) {
                    ready.push(u);
                }
            } else if rem < min_finite {
                min_finite = rem;
            }
        }
        if !ready.is_empty() {
            return ready;
        }
        if min_finite == usize::MAX {
            return Vec::new();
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
}

#[cfg(all(target_arch = "wasm32", target_os = "wasi"))]
#[inline]
fn poll_one(p: &Pollable) -> bool {
    p.block();
    true
}

#[cfg(all(target_arch = "wasm32", target_os = "wasi"))]
#[inline]
fn poll_many(pollables: &[&Pollable]) -> Vec<u32> {
    wasip2::io::poll::poll(pollables)
}

#[cfg(not(all(target_arch = "wasm32", target_os = "wasi")))]
#[inline]
fn poll_one(p: &Pollable) -> bool {
    native_poll::poll_one(p)
}

#[cfg(not(all(target_arch = "wasm32", target_os = "wasi")))]
#[inline]
fn poll_many(pollables: &[&Pollable]) -> Vec<u32> {
    native_poll::poll_many(pollables)
}

enum Slot {
    Vacant,
    Waiting(Pollable),
    Ready,
}

thread_local! {
    static REACTOR_ACTIVE: Cell<bool> = const { Cell::new(false) };
    static REACTOR_WOKEN: Cell<bool> = const { Cell::new(false) };
    static REACTOR_DIRTY: Cell<bool> = const { Cell::new(false) };
    static REACTOR_SLOTS: RefCell<Vec<Slot>> = const { RefCell::new(Vec::new()) };
}

fn register_pollable(pollable: Pollable) -> usize {
    REACTOR_DIRTY.with(|d| d.set(true));
    REACTOR_SLOTS.with(|slots_cell| {
        let mut slots = slots_cell.borrow_mut();
        for (idx, slot) in slots.iter_mut().enumerate() {
            if matches!(slot, Slot::Vacant) {
                *slot = Slot::Waiting(pollable);
                return idx;
            }
        }
        let idx = slots.len();
        slots.push(Slot::Waiting(pollable));
        idx
    })
}

fn slot_is_ready(idx: usize) -> bool {
    REACTOR_SLOTS.with(|slots_cell| {
        let slots = slots_cell.borrow();
        matches!(slots.get(idx), Some(Slot::Ready))
    })
}

fn vacate_slot(idx: usize) {
    REACTOR_SLOTS.with(|slots_cell| {
        let mut slots = slots_cell.borrow_mut();
        if let Some(slot) = slots.get_mut(idx) {
            *slot = Slot::Vacant;
        }
    });
}

fn drive_reactor_once() -> Result<(), ExecutorError> {
    let mut ready_slots = [0usize; 4];
    let mut ready_overflow: Option<Vec<usize>> = None;
    let mut ready_count = 0usize;

    let outcome = REACTOR_SLOTS.with(|slots_cell| {
        let slots = slots_cell.borrow();
        let mut first_waiting: Option<(usize, &Pollable)> = None;
        let mut extra_waiting: Vec<(usize, &Pollable)> = Vec::new();

        for (idx, slot) in slots.iter().enumerate() {
            if let Slot::Waiting(p) = slot {
                if first_waiting.is_none() {
                    first_waiting = Some((idx, p));
                } else {
                    if extra_waiting.is_empty()
                        && let Some(first) = first_waiting
                    {
                        extra_waiting.push(first);
                    }
                    extra_waiting.push((idx, p));
                }
            }
        }

        if extra_waiting.is_empty() {
            let Some((slot_idx, pollable)) = first_waiting else {
                return Err(ExecutorError::StalledFuture);
            };
            if !poll_one(pollable) {
                return Err(ExecutorError::StalledFuture);
            }
            ready_slots[0] = slot_idx;
            ready_count = 1;
            return Ok(());
        }

        let refs: Vec<&Pollable> = extra_waiting.iter().map(|&(_, p)| p).collect();
        let ready_indices = poll_many(&refs);
        if ready_indices.is_empty() {
            return Err(ExecutorError::StalledFuture);
        }
        for raw_idx in ready_indices {
            if let Some(&(slot_idx, _)) = extra_waiting.get(raw_idx as usize) {
                if ready_count < ready_slots.len() && ready_overflow.is_none() {
                    ready_slots[ready_count] = slot_idx;
                    ready_count += 1;
                } else {
                    let vec = ready_overflow.get_or_insert_with(|| {
                        let mut v = Vec::with_capacity(ready_count + 4);
                        v.extend_from_slice(&ready_slots[..ready_count]);
                        v
                    });
                    vec.push(slot_idx);
                }
            }
        }
        if ready_count == 0 && ready_overflow.as_ref().is_none_or(Vec::is_empty) {
            return Err(ExecutorError::StalledFuture);
        }
        Ok(())
    });

    outcome?;

    REACTOR_SLOTS.with(|slots_cell| {
        let mut slots = slots_cell.borrow_mut();
        if let Some(vec) = ready_overflow {
            for idx in vec {
                if let Some(slot) = slots.get_mut(idx) {
                    *slot = Slot::Ready;
                }
            }
        } else {
            for &idx in &ready_slots[..ready_count] {
                if let Some(slot) = slots.get_mut(idx) {
                    *slot = Slot::Ready;
                }
            }
        }
    });
    Ok(())
}

struct ReactorScopeGuard;

impl Drop for ReactorScopeGuard {
    fn drop(&mut self) {
        if REACTOR_DIRTY.with(|d| d.replace(false)) {
            REACTOR_SLOTS.with(|slots_cell| {
                slots_cell.borrow_mut().clear();
            });
        }
        REACTOR_WOKEN.with(|w| w.set(false));
        REACTOR_ACTIVE.with(|a| a.set(false));
    }
}

fn waker_clone(_: *const ()) -> RawWaker {
    RawWaker::new(core::ptr::null(), &WAKER_VTABLE)
}

fn waker_wake(_: *const ()) {
    REACTOR_WOKEN.with(|w| w.set(true));
}

fn waker_wake_by_ref(_: *const ()) {
    REACTOR_WOKEN.with(|w| w.set(true));
}

fn waker_drop(_: *const ()) {}

static WAKER_VTABLE: RawWakerVTable =
    RawWakerVTable::new(waker_clone, waker_wake, waker_wake_by_ref, waker_drop);

#[inline]
fn make_reactor_waker() -> Waker {
    // SAFETY: `WAKER_VTABLE` ignores the null data pointer, performs only thread-local `Cell`
    // writes, and never dereferences or deallocates memory.
    unsafe { Waker::from_raw(RawWaker::new(core::ptr::null(), &WAKER_VTABLE)) }
}

/// Drives an async future to completion on the single-threaded `wasi:io/poll` reactor.
///
/// - Resolves immediately with zero heap allocations and zero WASI syscalls when `fut` returns
///   `Poll::Ready` on its first poll.
/// - Fails closed with [`ExecutorError::StalledFuture`] if `fut` returns `Poll::Pending` without
///   registering any [`Pollable`] or waking itself.
pub fn block_on<F: Future>(fut: F) -> Result<F::Output, ExecutorError> {
    if REACTOR_ACTIVE.with(Cell::get) {
        return Err(ExecutorError::ReentrantBlockOn);
    }
    REACTOR_ACTIVE.with(|a| a.set(true));
    REACTOR_WOKEN.with(|w| w.set(false));
    let _guard = ReactorScopeGuard;

    let waker = make_reactor_waker();
    let mut cx = Context::from_waker(&waker);
    let mut fut = pin!(fut);
    let mut consecutive_self_wakes = 0usize;

    loop {
        REACTOR_WOKEN.with(|w| w.set(false));
        if let Poll::Ready(output) = fut.as_mut().poll(&mut cx) {
            return Ok(output);
        }
        if REACTOR_WOKEN.with(|w| w.replace(false)) {
            consecutive_self_wakes += 1;
            if consecutive_self_wakes > MAX_CONSECUTIVE_SELF_WAKES {
                return Err(ExecutorError::StalledFuture);
            }
            continue;
        }
        consecutive_self_wakes = 0;
        drive_reactor_once()?;
    }
}

enum WaitOneState {
    Unregistered(Option<Pollable>),
    Registered(usize),
    Done,
}

/// Future returned by [`wait_pollable`] that awaits a single WASI `Pollable` and drops it before
/// resolving.
pub struct WaitPollable {
    state: WaitOneState,
}

impl Future for WaitPollable {
    type Output = ();

    fn poll(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<()> {
        let this = self.get_mut();
        match &mut this.state {
            WaitOneState::Unregistered(slot) => {
                let Some(pollable) = slot.take() else {
                    this.state = WaitOneState::Done;
                    return Poll::Ready(());
                };
                if pollable.ready() {
                    drop(pollable);
                    this.state = WaitOneState::Done;
                    return Poll::Ready(());
                }
                if !REACTOR_ACTIVE.with(Cell::get) {
                    let _ = poll_one(&pollable);
                    drop(pollable);
                    this.state = WaitOneState::Done;
                    return Poll::Ready(());
                }
                let id = register_pollable(pollable);
                this.state = WaitOneState::Registered(id);
                Poll::Pending
            }
            WaitOneState::Registered(id) => {
                if slot_is_ready(*id) {
                    vacate_slot(*id);
                    this.state = WaitOneState::Done;
                    Poll::Ready(())
                } else {
                    Poll::Pending
                }
            }
            WaitOneState::Done => Poll::Ready(()),
        }
    }
}

impl Drop for WaitPollable {
    fn drop(&mut self) {
        if let WaitOneState::Registered(id) = self.state {
            vacate_slot(id);
        }
    }
}

/// Suspends until `pollable` resolves (zero-allocation when already ready) and drops `pollable`
/// before returning.
#[inline]
pub fn wait_pollable(pollable: Pollable) -> WaitPollable {
    WaitPollable {
        state: WaitOneState::Unregistered(Some(pollable)),
    }
}

/// Outcome of racing two WASI `Pollable`s via [`wait_either_pollable`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PollRace {
    First,
    Second,
    Both,
}

enum WaitEitherState {
    Unregistered(Option<(Pollable, Pollable)>),
    Registered(usize, usize),
    Done,
}

/// Future returned by [`wait_either_pollable`] that multiplexes two `Pollable`s in a single
/// `wasi:io/poll` call and drops both handles before resolving.
pub struct WaitEitherPollable {
    state: WaitEitherState,
}

impl Future for WaitEitherPollable {
    type Output = PollRace;

    fn poll(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<PollRace> {
        let this = self.get_mut();
        match &mut this.state {
            WaitEitherState::Unregistered(pair) => {
                let Some((first, second)) = pair.take() else {
                    this.state = WaitEitherState::Done;
                    return Poll::Ready(PollRace::Both);
                };
                let r1 = first.ready();
                let r2 = second.ready();
                if r1 || r2 {
                    drop(first);
                    drop(second);
                    this.state = WaitEitherState::Done;
                    return Poll::Ready(classify_race(r1, r2));
                }
                if !REACTOR_ACTIVE.with(Cell::get) {
                    let ready = poll_many(&[&first, &second]);
                    let mut got_first = false;
                    let mut got_second = false;
                    for idx in ready {
                        match idx {
                            0 => got_first = true,
                            1 => got_second = true,
                            _ => {}
                        }
                    }
                    drop(first);
                    drop(second);
                    this.state = WaitEitherState::Done;
                    return Poll::Ready(classify_race(got_first, got_second));
                }
                let id1 = register_pollable(first);
                let id2 = register_pollable(second);
                this.state = WaitEitherState::Registered(id1, id2);
                Poll::Pending
            }
            WaitEitherState::Registered(id1, id2) => {
                let r1 = slot_is_ready(*id1);
                let r2 = slot_is_ready(*id2);
                if r1 || r2 {
                    vacate_slot(*id1);
                    vacate_slot(*id2);
                    this.state = WaitEitherState::Done;
                    Poll::Ready(classify_race(r1, r2))
                } else {
                    Poll::Pending
                }
            }
            WaitEitherState::Done => Poll::Ready(PollRace::Both),
        }
    }
}

impl Drop for WaitEitherPollable {
    fn drop(&mut self) {
        if let WaitEitherState::Registered(id1, id2) = self.state {
            vacate_slot(id1);
            vacate_slot(id2);
        }
    }
}

#[inline]
const fn classify_race(first: bool, second: bool) -> PollRace {
    match (first, second) {
        (true, true) => PollRace::Both,
        (true, false) => PollRace::First,
        (false, true) => PollRace::Second,
        (false, false) => PollRace::Second,
    }
}

/// Races two `Pollable`s in a single `wasi:io/poll` call (e.g. an `InputStream` readiness handle
/// and a `monotonic-clock` deadline), dropping both handles before returning.
#[inline]
pub fn wait_either_pollable(first: Pollable, second: Pollable) -> WaitEitherPollable {
    WaitEitherPollable {
        state: WaitEitherState::Unregistered(Some((first, second))),
    }
}
