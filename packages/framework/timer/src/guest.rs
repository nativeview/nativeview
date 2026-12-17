//! Zero-dependency, cancel-on-drop deadline wheel for non-browser `wasm32` guests.
//!
//! Host runtimes (such as `WasmGuestApp`) drive pending timers by calling [`poll_guest_timers`]
//! from `nv_guest_tick(now_ms)` and wiring [`set_guest_timer_wake_hook`] to `nv_host_wake` so
//! newly armed timers that shorten the earliest deadline wake the host loop immediately.

use core::cell::RefCell;
#[cfg(any(all(target_arch = "wasm32", not(feature = "web-dom")), test))]
use core::future::Future;
#[cfg(any(all(target_arch = "wasm32", not(feature = "web-dom")), test))]
use core::pin::Pin;
#[cfg(any(all(target_arch = "wasm32", not(feature = "web-dom")), test))]
use core::task::{Context, Poll};
use core::task::Waker;
use std::collections::BTreeMap;
use std::rc::Rc;

type Key = (u64, u64);

#[derive(Default)]
struct GuestSlot {
    done: bool,
    waker: Option<Waker>,
}

#[derive(Default)]
struct GuestWheel {
    pending: BTreeMap<Key, Rc<RefCell<GuestSlot>>>,
    #[cfg(any(all(target_arch = "wasm32", not(feature = "web-dom")), test))]
    next_seq: u64,
    last_now_ms: u64,
    wake_hook: Option<fn()>,
    clock_hook: Option<fn() -> u64>,
}

impl GuestWheel {
    #[inline]
    fn earliest_delay_ms(&self, now_ms: u64) -> Option<u32> {
        let (&(deadline, _), _) = self.pending.first_key_value()?;
        let rem = deadline.saturating_sub(now_ms);
        Some(rem.min(u64::from(u32::MAX)) as u32)
    }
}

thread_local! {
    static WHEEL: RefCell<GuestWheel> = RefCell::new(GuestWheel::default());
}

/// Installs a hook invoked whenever a newly armed guest timer becomes the earliest pending
/// deadline (so the host can shorten its scheduled `TickDemand::AfterMs` wakeup).
#[inline]
pub fn set_guest_timer_wake_hook(hook: fn()) {
    WHEEL.with(|w| {
        w.borrow_mut().wake_hook = Some(hook);
    });
}

/// Clears any wake hook previously installed via [`set_guest_timer_wake_hook`].
#[inline]
pub fn clear_guest_timer_wake_hook() {
    WHEEL.with(|w| {
        w.borrow_mut().wake_hook = None;
    });
}

/// Installs a monotonic millisecond clock hook (e.g. `nv_host_clock_ms(0)`) used to timestamp
/// newly created guest timers between [`poll_guest_timers`] ticks.
#[inline]
pub fn set_guest_clock_hook(hook: fn() -> u64) {
    WHEEL.with(|w| {
        w.borrow_mut().clock_hook = Some(hook);
    });
}

/// The installed clock hook, if any (read by [`crate::now_ms`] after releasing the wheel borrow).
#[inline]
pub(crate) fn guest_clock_hook() -> Option<fn() -> u64> {
    WHEEL.with(|w| w.borrow().clock_hook)
}

/// Clears any clock hook previously installed via [`set_guest_clock_hook`].
#[inline]
pub fn clear_guest_clock_hook() {
    WHEEL.with(|w| {
        w.borrow_mut().clock_hook = None;
    });
}

#[cfg(any(all(target_arch = "wasm32", not(feature = "web-dom")), test))]
#[inline]
fn ensure_driver_registered() {
    if !nativeview_abi::is_guest_timer_driver_registered() {
        nativeview_abi::register_guest_timer_driver(nativeview_abi::GuestTimerDriver {
            poll: poll_guest_timers,
            next_delay: next_guest_timer_delay_ms,
        });
    }
}

/// Returns the active guest monotonic timestamp in milliseconds (from the installed clock hook,
/// or on non-browser `wasm32` from `nv_host_clock_ms(0)`, or the most recent `now_ms` passed to
/// [`poll_guest_timers`]).
///
/// Any installed clock hook is invoked strictly after releasing internal wheel borrows so
/// re-entrant clock callbacks cannot trigger `RefCell` borrow conflicts.
#[inline]
pub fn guest_clock_ms() -> u64 {
    let (clock_hook, last_now_ms) = WHEEL.with(|w| {
        let wheel = w.borrow();
        (wheel.clock_hook, wheel.last_now_ms)
    });
    if let Some(clock) = clock_hook {
        clock()
    } else {
        #[cfg(all(target_arch = "wasm32", not(feature = "web-dom")))]
        {
            nativeview_abi::wasm_host_clock_ms(nativeview_abi::NV_HOST_CLOCK_MONOTONIC)
                .max(last_now_ms)
        }
        #[cfg(not(all(target_arch = "wasm32", not(feature = "web-dom"))))]
        {
            last_now_ms
        }
    }
}

/// Returns the remaining delay in milliseconds until the earliest pending guest timer without
/// advancing the wheel or waking any tasks (`None` when no guest timers are pending).
///
/// Delays exceeding `u32::MAX` milliseconds saturate to `u32::MAX`.
#[inline]
pub fn next_guest_timer_delay_ms(now_ms: u64) -> Option<u32> {
    WHEEL.with(|w| w.borrow().earliest_delay_ms(now_ms))
}

/// Advances the guest deadline wheel to `now_ms`, wakes every pending timer with
/// `deadline <= now_ms` in deadline/FIFO order, and returns the remaining milliseconds until the
/// next pending timer (suitable for `TickDemand::AfterMs`), or `None` when idle.
///
/// Wakers are invoked strictly after releasing internal wheel borrows so re-entrant wakers may
/// safely arm or drop timers.
pub fn poll_guest_timers(now_ms: u64) -> Option<u32> {
    let mut due_wakers: Vec<Waker> = Vec::new();
    WHEEL.with(|w| {
        let mut wheel = w.borrow_mut();
        if now_ms > wheel.last_now_ms {
            wheel.last_now_ms = now_ms;
        }
        while let Some(entry) = wheel.pending.first_entry() {
            if entry.key().0 > now_ms {
                break;
            }
            let slot = entry.remove();
            let mut st = slot.borrow_mut();
            st.done = true;
            if let Some(waker) = st.waker.take() {
                due_wakers.push(waker);
            }
        }
    });

    for waker in due_wakers {
        waker.wake();
    }

    WHEEL.with(|w| w.borrow().earliest_delay_ms(now_ms))
}

/// Cancel-on-drop guest sleep future backed by the thread-local [`GuestWheel`].
#[cfg(any(all(target_arch = "wasm32", not(feature = "web-dom")), test))]
pub(crate) struct Sleep {
    slot: Option<Rc<RefCell<GuestSlot>>>,
    key: Option<Key>,
}

#[cfg(any(all(target_arch = "wasm32", not(feature = "web-dom")), test))]
impl Sleep {
    pub(crate) fn new(ms: u32) -> Self {
        if ms == 0 {
            return Self {
                slot: None,
                key: None,
            };
        }

        ensure_driver_registered();

        // Invoke any clock hook strictly before borrowing `WHEEL` mutably.
        let now = guest_clock_ms();
        let deadline = now.saturating_add(u64::from(ms));
        let slot = Rc::new(RefCell::new(GuestSlot::default()));
        let mut wake_to_call: Option<fn()> = None;
        let mut shortened_earliest = false;
        let key = WHEEL.with(|w| {
            let mut wheel = w.borrow_mut();
            let prev_earliest = wheel.pending.first_key_value().map(|(&(d, _), _)| d);
            let seq = wheel.next_seq;
            wheel.next_seq = wheel.next_seq.wrapping_add(1);
            let key = (deadline, seq);
            wheel.pending.insert(key, Rc::clone(&slot));
            if prev_earliest.is_none_or(|prev| deadline < prev) {
                shortened_earliest = true;
                wake_to_call = wheel.wake_hook;
            }
            key
        });

        // Construct `Self` before invoking `wake_hook` so a panicking hook still runs `Drop` and
        // removes `key` from `WHEEL.pending`.
        let sleep = Self {
            slot: Some(slot),
            key: Some(key),
        };

        if let Some(hook) = wake_to_call {
            hook();
        } else if shortened_earliest {
            #[cfg(all(target_arch = "wasm32", not(feature = "web-dom")))]
            nativeview_abi::wasm_host_wake();
        }

        sleep
    }
}

#[cfg(any(all(target_arch = "wasm32", not(feature = "web-dom")), test))]
impl Drop for Sleep {
    fn drop(&mut self) {
        let Some(slot) = self.slot.as_ref() else {
            return;
        };
        let (old_waker, should_remove) = {
            let mut st = slot.borrow_mut();
            (st.waker.take(), !st.done)
        };
        if should_remove && let Some(key) = self.key.take() {
            WHEEL.with(|w| {
                w.borrow_mut().pending.remove(&key);
            });
        }
        // Drop any stored waker strictly after releasing both `slot` and `WHEEL` borrows.
        drop(old_waker);
    }
}

#[cfg(any(all(target_arch = "wasm32", not(feature = "web-dom")), test))]
impl Future for Sleep {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let Some(slot) = self.slot.as_ref() else {
            return Poll::Ready(());
        };
        let mut old_waker: Option<Waker> = None;
        let result = {
            let mut st = slot.borrow_mut();
            if st.done {
                Poll::Ready(())
            } else {
                if !st.waker.as_ref().is_some_and(|w| w.will_wake(cx.waker())) {
                    old_waker = st.waker.replace(cx.waker().clone());
                }
                Poll::Pending
            }
        };
        // Drop any replaced waker strictly after releasing the `slot` borrow.
        drop(old_waker);
        result
    }
}

#[cfg(test)]
mod tests {
    use core::cell::Cell;
    use core::pin::pin;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::task::Wake;

    use super::*;

    fn reset_wheel() {
        WHEEL.with(|w| {
            let mut wheel = w.borrow_mut();
            wheel.pending.clear();
            wheel.next_seq = 0;
            wheel.last_now_ms = 0;
            wheel.wake_hook = None;
            wheel.clock_hook = None;
        });
    }

    struct AtomicWaker(AtomicUsize);

    impl Wake for AtomicWaker {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
        fn wake_by_ref(self: &Arc<Self>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    struct OrderWaker {
        id: usize,
        order: Arc<std::sync::Mutex<Vec<usize>>>,
    }

    impl Wake for OrderWaker {
        fn wake(self: Arc<Self>) {
            self.order.lock().unwrap().push(self.id);
        }
    }

    #[test]
    fn zero_ms_timer_completes_immediately_without_wheel_or_wake() {
        reset_wheel();
        static WAKES: AtomicUsize = AtomicUsize::new(0);
        WAKES.store(0, Ordering::Relaxed);
        set_guest_timer_wake_hook(|| {
            WAKES.fetch_add(1, Ordering::Relaxed);
        });

        let mut s = pin!(Sleep::new(0));
        let mut cx = Context::from_waker(Waker::noop());
        assert_eq!(s.as_mut().poll(&mut cx), Poll::Ready(()));
        assert_eq!(WAKES.load(Ordering::Relaxed), 0);
        assert_eq!(next_guest_timer_delay_ms(0), None);
        assert_eq!(poll_guest_timers(0), None);

        clear_guest_timer_wake_hook();
    }

    #[test]
    fn cancel_on_drop_removes_pending_timer_and_prevents_wake() {
        reset_wheel();
        let w = Arc::new(AtomicWaker(AtomicUsize::new(0)));
        let waker = Waker::from(Arc::clone(&w));
        let mut cx = Context::from_waker(&waker);

        let mut s = Box::pin(Sleep::new(100));
        assert_eq!(s.as_mut().poll(&mut cx), Poll::Pending);
        assert_eq!(next_guest_timer_delay_ms(0), Some(100));
        assert_eq!(next_guest_timer_delay_ms(40), Some(60));

        drop(s);
        assert_eq!(next_guest_timer_delay_ms(40), None);
        assert_eq!(poll_guest_timers(200), None);
        assert_eq!(w.0.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn multiple_timers_fire_in_deadline_and_fifo_order() {
        reset_wheel();
        let order = Arc::new(std::sync::Mutex::new(Vec::new()));
        let mk_waker = |id: usize| {
            Waker::from(Arc::new(OrderWaker {
                id,
                order: Arc::clone(&order),
            }))
        };

        let mut t_late = pin!(Sleep::new(100));
        let mut t_same_a = pin!(Sleep::new(50));
        let mut t_same_b = pin!(Sleep::new(50));
        let mut t_early = pin!(Sleep::new(20));

        let w_late = mk_waker(4);
        let w_a = mk_waker(2);
        let w_b = mk_waker(3);
        let w_early = mk_waker(1);

        assert_eq!(t_late.as_mut().poll(&mut Context::from_waker(&w_late)), Poll::Pending);
        assert_eq!(t_same_a.as_mut().poll(&mut Context::from_waker(&w_a)), Poll::Pending);
        assert_eq!(t_same_b.as_mut().poll(&mut Context::from_waker(&w_b)), Poll::Pending);
        assert_eq!(t_early.as_mut().poll(&mut Context::from_waker(&w_early)), Poll::Pending);

        assert_eq!(poll_guest_timers(19), Some(1));
        assert!(order.lock().unwrap().is_empty());

        assert_eq!(poll_guest_timers(20), Some(30));
        assert_eq!(*order.lock().unwrap(), vec![1]);
        assert_eq!(t_early.as_mut().poll(&mut Context::from_waker(&w_early)), Poll::Ready(()));
        assert_eq!(t_same_a.as_mut().poll(&mut Context::from_waker(&w_a)), Poll::Pending);

        assert_eq!(poll_guest_timers(50), Some(50));
        assert_eq!(*order.lock().unwrap(), vec![1, 2, 3]);
        assert_eq!(t_same_a.as_mut().poll(&mut Context::from_waker(&w_a)), Poll::Ready(()));
        assert_eq!(t_same_b.as_mut().poll(&mut Context::from_waker(&w_b)), Poll::Ready(()));
        assert_eq!(t_late.as_mut().poll(&mut Context::from_waker(&w_late)), Poll::Pending);

        assert_eq!(poll_guest_timers(120), None);
        assert_eq!(*order.lock().unwrap(), vec![1, 2, 3, 4]);
        assert_eq!(t_late.as_mut().poll(&mut Context::from_waker(&w_late)), Poll::Ready(()));
    }

    #[test]
    fn wake_hook_fires_only_when_new_timer_shortens_earliest_deadline() {
        reset_wheel();
        thread_local! {
            static HOOK_CALLS: Cell<usize> = const { Cell::new(0) };
        }
        HOOK_CALLS.with(|c| c.set(0));
        set_guest_timer_wake_hook(|| {
            HOOK_CALLS.with(|c| c.set(c.get() + 1));
        });

        let _t1 = Sleep::new(100);
        assert_eq!(HOOK_CALLS.with(Cell::get), 1, "first timer wakes host");

        let _t2 = Sleep::new(200);
        assert_eq!(HOOK_CALLS.with(Cell::get), 1, "later timer must not wake host");

        let _t3 = Sleep::new(100);
        assert_eq!(HOOK_CALLS.with(Cell::get), 1, "equal deadline must not wake host");

        let _t4 = Sleep::new(50);
        assert_eq!(HOOK_CALLS.with(Cell::get), 2, "shorter deadline must wake host");

        clear_guest_timer_wake_hook();
    }

    #[test]
    fn waker_replacement_and_reentrant_timer_arming_are_safe() {
        reset_wheel();
        let w1 = Arc::new(AtomicWaker(AtomicUsize::new(0)));
        let w2 = Arc::new(AtomicWaker(AtomicUsize::new(0)));
        let waker1 = Waker::from(Arc::clone(&w1));
        let waker2 = Waker::from(Arc::clone(&w2));

        let mut s = pin!(Sleep::new(30));
        assert_eq!(s.as_mut().poll(&mut Context::from_waker(&waker1)), Poll::Pending);
        assert_eq!(s.as_mut().poll(&mut Context::from_waker(&waker2)), Poll::Pending);

        assert_eq!(poll_guest_timers(30), None);
        assert_eq!(w1.0.load(Ordering::Relaxed), 0, "stale waker must not fire");
        assert_eq!(w2.0.load(Ordering::Relaxed), 1, "latest waker fires");

        // Re-entrant waker that arms another timer inside `poll_guest_timers`.
        struct ReentrantWaker;
        impl Wake for ReentrantWaker {
            fn wake(self: Arc<Self>) {
                // Arm a 25ms follow-up timer during wake without borrowing conflict.
                let follow = Sleep::new(25);
                std::mem::forget(follow);
            }
        }
        let mut trigger = pin!(Sleep::new(10));
        let rw = Waker::from(Arc::new(ReentrantWaker));
        assert_eq!(trigger.as_mut().poll(&mut Context::from_waker(&rw)), Poll::Pending);

        // At now = 40 (30 + 10), trigger fires and arms a 25ms timer (deadline 65).
        assert_eq!(poll_guest_timers(40), Some(25));
        reset_wheel();
    }

    #[test]
    fn saturation_clock_hook_and_non_monotonic_now_are_safe() {
        reset_wheel();
        static CLOCK_NOW: AtomicU64 = AtomicU64::new(0);
        CLOCK_NOW.store(u64::MAX - 10, Ordering::Relaxed);
        set_guest_clock_hook(|| CLOCK_NOW.load(Ordering::Relaxed));
        assert_eq!(guest_clock_ms(), u64::MAX - 10);

        // Saturates deadline to u64::MAX without wrapping to small values.
        let _near_max = Sleep::new(500);
        assert_eq!(next_guest_timer_delay_ms(u64::MAX - 10), Some(10));
        // Huge remaining delta saturates to u32::MAX cleanly.
        assert_eq!(next_guest_timer_delay_ms(0), Some(u32::MAX));
        // Non-monotonic poll_guest_timers(0) does not fire u64::MAX timer or underflow.
        assert_eq!(poll_guest_timers(0), Some(u32::MAX));
        assert_eq!(poll_guest_timers(u64::MAX), None);

        clear_guest_clock_hook();
        reset_wheel();
    }

    #[test]
    fn reentrant_clock_hook_does_not_conflict_with_wheel_borrows() {
        reset_wheel();
        set_guest_clock_hook(|| {
            // Re-entrantly inspect the wheel while computing the clock timestamp.
            let _ = next_guest_timer_delay_ms(0);
            123
        });

        assert_eq!(guest_clock_ms(), 123);
        let _sleep = Sleep::new(50);
        assert_eq!(next_guest_timer_delay_ms(123), Some(50));

        clear_guest_clock_hook();
        reset_wheel();
    }

    #[test]
    fn panicking_wake_hook_cleans_up_pending_entry() {
        reset_wheel();
        set_guest_timer_wake_hook(|| {
            panic!("simulated wake_hook panic");
        });

        let res = std::panic::catch_unwind(|| {
            let _sleep = Sleep::new(40);
        });
        assert!(res.is_err());
        assert_eq!(
            next_guest_timer_delay_ms(0),
            None,
            "pending entry must be cleaned up when wake_hook panics"
        );

        clear_guest_timer_wake_hook();
        reset_wheel();
    }

    #[test]
    fn will_wake_skips_redundant_clone_and_waker_drop_is_reentrant_safe() {
        reset_wheel();
        let w = Arc::new(AtomicWaker(AtomicUsize::new(0)));
        let waker = Waker::from(Arc::clone(&w));
        let mut s = Box::pin(Sleep::new(100));

        assert_eq!(s.as_mut().poll(&mut Context::from_waker(&waker)), Poll::Pending);
        let refs_after_first = Arc::strong_count(&w);
        // Re-polling with an equivalent waker must not clone again.
        assert_eq!(s.as_mut().poll(&mut Context::from_waker(&waker)), Poll::Pending);
        assert_eq!(Arc::strong_count(&w), refs_after_first);

        // Replacing and dropping a waker whose Drop re-entrantly touches `WHEEL` must not panic.
        struct DropTouchWaker(Arc<AtomicUsize>);
        #[allow(clippy::manual_noop_waker)]
        impl Wake for DropTouchWaker {
            fn wake(self: Arc<Self>) {}
        }
        impl Drop for DropTouchWaker {
            fn drop(&mut self) {
                let _ = next_guest_timer_delay_ms(0);
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }

        let drops = Arc::new(AtomicUsize::new(0));
        let d_waker = Waker::from(Arc::new(DropTouchWaker(Arc::clone(&drops))));
        assert_eq!(s.as_mut().poll(&mut Context::from_waker(&d_waker)), Poll::Pending);
        drop(d_waker);
        // Replacing `d_waker` drops it outside `slot.borrow_mut()`.
        assert_eq!(s.as_mut().poll(&mut Context::from_waker(&waker)), Poll::Pending);
        assert_eq!(drops.load(Ordering::Relaxed), 1);

        let d_waker2 = Waker::from(Arc::new(DropTouchWaker(Arc::clone(&drops))));
        assert_eq!(s.as_mut().poll(&mut Context::from_waker(&d_waker2)), Poll::Pending);
        drop(d_waker2);
        // Dropping `Sleep` drops `d_waker2` outside `slot.borrow_mut()` and `WHEEL.borrow_mut()`.
        drop(s);
        assert_eq!(drops.load(Ordering::Relaxed), 2);
        assert_eq!(next_guest_timer_delay_ms(0), None);
    }

    #[test]
    fn sleep_auto_registers_guest_timer_driver_in_nativeview_abi() {
        reset_wheel();
        nativeview_abi::clear_guest_timer_driver();
        let w = Arc::new(AtomicWaker(AtomicUsize::new(0)));
        let waker = Waker::from(Arc::clone(&w));
        let mut s = pin!(Sleep::new(40));
        assert_eq!(
            s.as_mut().poll(&mut Context::from_waker(&waker)),
            Poll::Pending
        );
        assert_eq!(nativeview_abi::next_registered_guest_timer_delay_ms(10), Some(30));
        assert_eq!(nativeview_abi::poll_registered_guest_timers(40), None);
        assert_eq!(w.0.load(Ordering::Relaxed), 1);
        assert_eq!(
            s.as_mut().poll(&mut Context::from_waker(&waker)),
            Poll::Ready(())
        );
        nativeview_abi::clear_guest_timer_driver();
        reset_wheel();
    }
}
