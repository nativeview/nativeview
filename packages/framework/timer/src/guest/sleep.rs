//! The sleep future of the guest deadline wheel.

use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll, Waker};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use super::{
    guest_clock_ms, lock, next_guest_timer_delay_ms, poll_guest_timers, GuestSlot, Key, WHEEL,
};

/// Second half of every [`Key`]. Counted for the whole process, so that a [`Sleep`] dropped on another
/// thread never takes away a timer of that thread.
static NEXT_SEQ: AtomicU64 = AtomicU64::new(0);

#[inline]
fn ensure_driver_registered() {
    if !nativeview_abi::is_guest_timer_driver_registered() {
        nativeview_abi::register_guest_timer_driver(nativeview_abi::GuestTimerDriver {
            poll: poll_guest_timers,
            next_delay: next_guest_timer_delay_ms,
        });
    }
}

/// Cancel-on-drop guest sleep future backed by the deadline wheel of its thread.
pub(crate) struct Sleep {
    slot: Option<Arc<Mutex<GuestSlot>>>,
    key: Option<Key>,
}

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
        let slot = Arc::new(Mutex::new(GuestSlot::default()));
        let mut wake_to_call: Option<fn()> = None;
        let mut shortened_earliest = false;
        let key = WHEEL.with(|w| {
            let mut wheel = w.borrow_mut();
            let prev_earliest = wheel.pending.first_key_value().map(|(&(d, _), _)| d);
            let key = (deadline, NEXT_SEQ.fetch_add(1, Ordering::Relaxed));
            wheel.pending.insert(key, Arc::clone(&slot));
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

impl Drop for Sleep {
    fn drop(&mut self) {
        let Some(slot) = self.slot.as_ref() else {
            return;
        };
        let (old_waker, should_remove) = {
            let mut st = lock(slot);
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

impl Future for Sleep {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let Some(slot) = self.slot.as_ref() else {
            return Poll::Ready(());
        };
        let mut old_waker: Option<Waker> = None;
        let result = {
            let mut st = lock(slot);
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
