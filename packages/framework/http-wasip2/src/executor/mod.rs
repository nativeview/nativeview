//! Compact single-threaded `wasi:io/poll` reactor and `block_on` executor.
//!
//! Design invariants:
//! - **Ready-on-first-poll fast path**: zero heap allocations and zero `wasi:io/poll` syscalls
//!   when a future resolves on its first poll.
//! - **Zero-alloc <= 4 pollable dispatch**: uses stack-allocated arrays for up to 4 concurrent
//!   waiting pollables (covering every 2-pollable stream + deadline body read with zero reactor
//!   heap allocations).
//! - **Non-blocking `Future::poll` contract**: [`WaitPollable`] and [`WaitEitherPollable`] NEVER
//!   call blocking WASI poll intrinsics inside `Future::poll`; polling them outside an active
//!   [`block_on`] reactor returns `Poll::Ready(Err(ExecutorError::NoActiveReactor))` immediately
//!   and drops their owned `Pollable` handles.
//! - **Fail-closed on stalled futures**: returning `Poll::Pending` with zero registered pollables
//!   and no self-wake returns `Err(ExecutorError::StalledFuture)` instead of spinning or trapping.

#[cfg(not(all(target_arch = "wasm32", target_os = "wasi")))]
mod native_poll;

use core::cell::{Cell, RefCell};
use core::future::Future;
use core::pin::{pin, Pin};
use core::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};

use crate::config::DEFAULT_MAX_CONSECUTIVE_SELF_WAKES;
use crate::error::ExecutorError;

pub(super) const INLINE_POLL_CAP: usize = 4;

/// Platform `Pollable` handle: real `wasip2::io::poll::Pollable` on `wasm32-wasip2`, and a
/// deterministic native pollable handle on host targets for faithful mock/reactor testing.
#[cfg(all(target_arch = "wasm32", target_os = "wasi"))]
pub type Pollable = wasip2::io::poll::Pollable;

#[cfg(not(all(target_arch = "wasm32", target_os = "wasi")))]
pub use native_poll::Pollable;

#[cfg(all(target_arch = "wasm32", target_os = "wasi"))]
#[inline]
fn poll_one(p: &Pollable) -> bool {
    p.block();
    true
}

#[cfg(all(target_arch = "wasm32", target_os = "wasi"))]
struct WasiPollIndices(Vec<u32>);

#[cfg(all(target_arch = "wasm32", target_os = "wasi"))]
impl WasiPollIndices {
    #[inline]
    fn as_slice(&self) -> &[u32] {
        &self.0
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "wasi"))]
#[inline]
fn poll_many_into(pollables: &[&Pollable]) -> WasiPollIndices {
    WasiPollIndices(wasip2::io::poll::poll(pollables))
}

#[cfg(not(all(target_arch = "wasm32", target_os = "wasi")))]
#[inline]
fn poll_one(p: &Pollable) -> bool {
    native_poll::poll_one(p)
}

#[cfg(not(all(target_arch = "wasm32", target_os = "wasi")))]
#[inline]
fn poll_many_into(pollables: &[&Pollable]) -> native_poll::PollIndices {
    native_poll::poll_many_into(pollables)
}

enum Slot {
    Vacant,
    Waiting(Pollable, Option<Waker>),
    Ready,
}

thread_local! {
    static REACTOR_ACTIVE: Cell<bool> = const { Cell::new(false) };
    static REACTOR_WOKEN: Cell<bool> = const { Cell::new(false) };
    static REACTOR_DIRTY: Cell<bool> = const { Cell::new(false) };
    static REACTOR_SLOTS: RefCell<Vec<Slot>> = const { RefCell::new(Vec::new()) };
}

#[inline]
fn capture_custom_waker(waker: &Waker) -> Option<Waker> {
    if core::ptr::eq(waker.vtable(), &WAKER_VTABLE) {
        None
    } else {
        Some(waker.clone())
    }
}

fn register_pollable(pollable: Pollable, waker: &Waker) -> usize {
    let custom_waker = capture_custom_waker(waker);
    REACTOR_DIRTY.with(|d| d.set(true));
    REACTOR_SLOTS.with(|slots_cell| {
        let mut slots = slots_cell.borrow_mut();
        for (idx, slot) in slots.iter_mut().enumerate() {
            if matches!(slot, Slot::Vacant) {
                *slot = Slot::Waiting(pollable, custom_waker);
                return idx;
            }
        }
        let idx = slots.len();
        slots.push(Slot::Waiting(pollable, custom_waker));
        idx
    })
}

fn slot_is_ready(idx: usize, waker: &Waker) -> bool {
    REACTOR_SLOTS.with(|slots_cell| {
        let mut slots = slots_cell.borrow_mut();
        match slots.get_mut(idx) {
            Some(Slot::Ready) => true,
            Some(Slot::Waiting(_, stored)) => {
                if !core::ptr::eq(waker.vtable(), &WAKER_VTABLE)
                    && !stored.as_ref().is_some_and(|w| w.will_wake(waker))
                {
                    *stored = Some(waker.clone());
                }
                false
            }
            _ => false,
        }
    })
}

fn vacate_slot(idx: usize) {
    let _ = REACTOR_SLOTS.try_with(|slots_cell| {
        let mut slots = slots_cell.borrow_mut();
        if let Some(slot) = slots.get_mut(idx) {
            *slot = Slot::Vacant;
        }
    });
}

fn drive_reactor_once() -> Result<(), ExecutorError> {
    let mut ready_slots = [0usize; INLINE_POLL_CAP];
    let mut ready_overflow: Option<Vec<usize>> = None;
    let mut ready_count = 0usize;

    let outcome = REACTOR_SLOTS.with(|slots_cell| {
        let slots = slots_cell.borrow();
        let mut waiting_inline: [(usize, Option<&Pollable>); INLINE_POLL_CAP] =
            [(0, None); INLINE_POLL_CAP];
        let mut waiting_count = 0usize;
        let mut waiting_overflow: Option<Vec<(usize, &Pollable)>> = None;

        for (idx, slot) in slots.iter().enumerate() {
            if let Slot::Waiting(p, _) = slot {
                if waiting_overflow.is_none() && waiting_count < INLINE_POLL_CAP {
                    waiting_inline[waiting_count] = (idx, Some(p));
                    waiting_count += 1;
                } else {
                    let vec = waiting_overflow.get_or_insert_with(|| {
                        let mut v = Vec::with_capacity(waiting_count + 4);
                        for &(s_idx, opt_p) in &waiting_inline[..waiting_count] {
                            if let Some(prev) = opt_p {
                                v.push((s_idx, prev));
                            }
                        }
                        v
                    });
                    vec.push((idx, p));
                }
            }
        }

        if waiting_overflow.is_none() {
            if waiting_count == 0 {
                return Err(ExecutorError::StalledFuture);
            }
            if waiting_count == 1 {
                let (slot_idx, Some(pollable)) = waiting_inline[0] else {
                    return Err(ExecutorError::StalledFuture);
                };
                if !poll_one(pollable) {
                    return Err(ExecutorError::StalledFuture);
                }
                ready_slots[0] = slot_idx;
                ready_count = 1;
                return Ok(());
            }

            let Some(first_ref) = waiting_inline[0].1 else {
                return Err(ExecutorError::StalledFuture);
            };
            let mut refs_inline = [first_ref; INLINE_POLL_CAP];
            for i in 1..waiting_count {
                if let Some(p) = waiting_inline[i].1 {
                    refs_inline[i] = p;
                }
            }
            let ready_indices = poll_many_into(&refs_inline[..waiting_count]);
            for &raw_idx in ready_indices.as_slice() {
                if (raw_idx as usize) < waiting_count && ready_count < INLINE_POLL_CAP {
                    ready_slots[ready_count] = waiting_inline[raw_idx as usize].0;
                    ready_count += 1;
                }
            }
            if ready_count == 0 {
                return Err(ExecutorError::StalledFuture);
            }
            return Ok(());
        }

        let Some(waiting_vec) = waiting_overflow else {
            return Err(ExecutorError::StalledFuture);
        };
        let refs: Vec<&Pollable> = waiting_vec.iter().map(|&(_, p)| p).collect();
        let ready_indices = poll_many_into(&refs);
        for &raw_idx in ready_indices.as_slice() {
            if let Some(&(slot_idx, _)) = waiting_vec.get(raw_idx as usize) {
                if ready_count < INLINE_POLL_CAP && ready_overflow.is_none() {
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

    let mut wakers_inline: [Option<Waker>; INLINE_POLL_CAP] = [const { None }; INLINE_POLL_CAP];
    let mut wakers_count = 0usize;
    let mut wakers_overflow: Option<Vec<Waker>> = None;

    REACTOR_SLOTS.with(|slots_cell| {
        let mut slots = slots_cell.borrow_mut();
        let mut mark_ready = |idx: usize| {
            if let Some(slot) = slots.get_mut(idx) {
                let prev = core::mem::replace(slot, Slot::Ready);
                if let Slot::Waiting(_, Some(waker)) = prev {
                    if wakers_overflow.is_none() && wakers_count < INLINE_POLL_CAP {
                        wakers_inline[wakers_count] = Some(waker);
                        wakers_count += 1;
                    } else {
                        let vec = wakers_overflow.get_or_insert_with(|| {
                            let mut v = Vec::with_capacity(wakers_count + 4);
                            for slot_w in &mut wakers_inline[..wakers_count] {
                                if let Some(prev_w) = slot_w.take() {
                                    v.push(prev_w);
                                }
                            }
                            v
                        });
                        vec.push(waker);
                    }
                }
            }
        };
        if let Some(vec) = ready_overflow {
            for idx in vec {
                mark_ready(idx);
            }
        } else {
            for &idx in &ready_slots[..ready_count] {
                mark_ready(idx);
            }
        }
    });

    if let Some(vec) = wakers_overflow {
        for waker in vec {
            waker.wake();
        }
    } else {
        for slot_w in &mut wakers_inline[..wakers_count] {
            if let Some(waker) = slot_w.take() {
                waker.wake();
            }
        }
    }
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
    let _ = REACTOR_WOKEN.try_with(|w| w.set(true));
}

fn waker_wake_by_ref(_: *const ()) {
    let _ = REACTOR_WOKEN.try_with(|w| w.set(true));
}

fn waker_drop(_: *const ()) {}

static WAKER_VTABLE: RawWakerVTable =
    RawWakerVTable::new(waker_clone, waker_wake, waker_wake_by_ref, waker_drop);

#[inline]
fn make_reactor_waker() -> Waker {
    // SAFETY: `WAKER_VTABLE` ignores the null data pointer, uses `try_with` on a thread-local
    // `Cell` (safe even during thread teardown), and never dereferences or deallocates memory.
    unsafe { Waker::from_raw(RawWaker::new(core::ptr::null(), &WAKER_VTABLE)) }
}

/// Drives an async future to completion on the single-threaded `wasi:io/poll` reactor using
/// [`DEFAULT_MAX_CONSECUTIVE_SELF_WAKES`].
///
/// - Resolves immediately with zero heap allocations and zero WASI syscalls when `fut` returns
///   `Poll::Ready` on its first poll.
/// - Fails closed with [`ExecutorError::StalledFuture`] if `fut` returns `Poll::Pending` without
///   registering any [`Pollable`] or waking itself.
///
/// # Examples
///
/// ```rust
/// use nativeview_http_wasip2::block_on;
///
/// let answer = block_on(async { 21 * 2 }).unwrap();
/// assert_eq!(answer, 42);
/// ```
#[inline]
pub fn block_on<F: Future>(fut: F) -> Result<F::Output, ExecutorError> {
    block_on_with_self_wake_limit(fut, Some(DEFAULT_MAX_CONSECUTIVE_SELF_WAKES))
}

/// Same as [`block_on`], with an explicit optional cap on consecutive self-wakes without awaiting
/// a WASI `Pollable` (`None` disables the cap).
pub fn block_on_with_self_wake_limit<F: Future>(
    fut: F,
    max_self_wakes: Option<usize>,
) -> Result<F::Output, ExecutorError> {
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
            consecutive_self_wakes = consecutive_self_wakes.saturating_add(1);
            if let Some(limit) = max_self_wakes
                && consecutive_self_wakes > limit
            {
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

/// Future returned by [`wait_pollable`] that awaits a single WASI `Pollable` on the active
/// [`block_on`] reactor and drops it before resolving.
///
/// Never blocks inside `Future::poll`: polling outside [`block_on`] immediately drops the
/// `Pollable` and returns `Poll::Ready(Err(ExecutorError::NoActiveReactor))`.
pub struct WaitPollable {
    state: WaitOneState,
}

impl Future for WaitPollable {
    type Output = Result<(), ExecutorError>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        match &mut this.state {
            WaitOneState::Unregistered(slot) => {
                let Some(pollable) = slot.take() else {
                    this.state = WaitOneState::Done;
                    return Poll::Ready(Ok(()));
                };
                if !REACTOR_ACTIVE.with(Cell::get) {
                    drop(pollable);
                    this.state = WaitOneState::Done;
                    return Poll::Ready(Err(ExecutorError::NoActiveReactor));
                }
                if pollable.ready() {
                    drop(pollable);
                    this.state = WaitOneState::Done;
                    return Poll::Ready(Ok(()));
                }
                let id = register_pollable(pollable, cx.waker());
                this.state = WaitOneState::Registered(id);
                Poll::Pending
            }
            WaitOneState::Registered(id) => {
                if slot_is_ready(*id, cx.waker()) {
                    vacate_slot(*id);
                    this.state = WaitOneState::Done;
                    Poll::Ready(Ok(()))
                } else {
                    Poll::Pending
                }
            }
            WaitOneState::Done => Poll::Ready(Ok(())),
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

/// Suspends on the active [`block_on`] reactor until `pollable` resolves (zero-allocation when
/// already ready) and drops `pollable` before returning.
#[inline]
pub fn wait_pollable(pollable: Pollable) -> WaitPollable {
    WaitPollable {
        state: WaitOneState::Unregistered(Some(pollable)),
    }
}

/// Outcome of racing two WASI `Pollable`s via [`wait_either_pollable`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PollRace {
    /// Only the first pollable became ready.
    First,
    /// Only the second pollable became ready.
    Second,
    /// Both pollables were ready in the same poll round.
    Both,
}

enum WaitEitherState {
    Unregistered(Option<(Pollable, Pollable)>),
    Registered(usize, usize),
    Done,
}

/// Future returned by [`wait_either_pollable`] that multiplexes two `Pollable`s on the active
/// [`block_on`] reactor in a single `wasi:io/poll` call and drops both handles before resolving.
///
/// Never blocks inside `Future::poll`: polling outside [`block_on`] immediately drops both
/// `Pollable`s and returns `Poll::Ready(Err(ExecutorError::NoActiveReactor))`.
pub struct WaitEitherPollable {
    state: WaitEitherState,
}

impl Future for WaitEitherPollable {
    type Output = Result<PollRace, ExecutorError>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        match &mut this.state {
            WaitEitherState::Unregistered(pair) => {
                let Some((first, second)) = pair.take() else {
                    this.state = WaitEitherState::Done;
                    return Poll::Ready(Ok(PollRace::Both));
                };
                if !REACTOR_ACTIVE.with(Cell::get) {
                    drop(first);
                    drop(second);
                    this.state = WaitEitherState::Done;
                    return Poll::Ready(Err(ExecutorError::NoActiveReactor));
                }
                match (first.ready(), second.ready()) {
                    (true, true) => {
                        drop(first);
                        drop(second);
                        this.state = WaitEitherState::Done;
                        Poll::Ready(Ok(PollRace::Both))
                    }
                    (true, false) => {
                        drop(first);
                        drop(second);
                        this.state = WaitEitherState::Done;
                        Poll::Ready(Ok(PollRace::First))
                    }
                    (false, true) => {
                        drop(first);
                        drop(second);
                        this.state = WaitEitherState::Done;
                        Poll::Ready(Ok(PollRace::Second))
                    }
                    (false, false) => {
                        let id1 = register_pollable(first, cx.waker());
                        let id2 = register_pollable(second, cx.waker());
                        this.state = WaitEitherState::Registered(id1, id2);
                        Poll::Pending
                    }
                }
            }
            WaitEitherState::Registered(id1, id2) => {
                match (
                    slot_is_ready(*id1, cx.waker()),
                    slot_is_ready(*id2, cx.waker()),
                ) {
                    (false, false) => Poll::Pending,
                    (true, true) => {
                        vacate_slot(*id1);
                        vacate_slot(*id2);
                        this.state = WaitEitherState::Done;
                        Poll::Ready(Ok(PollRace::Both))
                    }
                    (true, false) => {
                        vacate_slot(*id1);
                        vacate_slot(*id2);
                        this.state = WaitEitherState::Done;
                        Poll::Ready(Ok(PollRace::First))
                    }
                    (false, true) => {
                        vacate_slot(*id1);
                        vacate_slot(*id2);
                        this.state = WaitEitherState::Done;
                        Poll::Ready(Ok(PollRace::Second))
                    }
                }
            }
            WaitEitherState::Done => Poll::Ready(Ok(PollRace::Both)),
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

/// Races two `Pollable`s on the active [`block_on`] reactor in a single `wasi:io/poll` call
/// (e.g. an `InputStream` readiness handle and a `monotonic-clock` deadline), dropping both
/// handles before returning.
#[inline]
pub fn wait_either_pollable(first: Pollable, second: Pollable) -> WaitEitherPollable {
    WaitEitherPollable {
        state: WaitEitherState::Unregistered(Some((first, second))),
    }
}
