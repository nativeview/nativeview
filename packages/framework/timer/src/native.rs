//! One lazily spawned timer thread serving every pending [`Sleep`] through a deadline-ordered
//! map and a `Condvar`.

use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll, Waker};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::guest;

#[derive(Default)]
struct Slot {
    done: AtomicBool,
    waker: Mutex<Option<Waker>>,
}

type Key = (Instant, u64);

struct Wheel {
    pending: Mutex<BTreeMap<Key, Arc<Slot>>>,
    next_seq: AtomicU64,
    cv: Condvar,
}

use nativeview_abi::lock_unpoison as lock;

impl Wheel {
    fn run(&self) {
        let mut due = Vec::new();
        let mut pending = lock(&self.pending);
        loop {
            let now = Instant::now();
            while let Some(entry) = pending.first_entry() {
                if entry.key().0 > now {
                    break;
                }
                due.push(entry.remove());
            }
            if !due.is_empty() {
                drop(pending);
                for slot in due.drain(..) {
                    slot.done.store(true, Ordering::Release);
                    if let Some(w) = lock(&slot.waker).take() {
                        w.wake();
                    }
                }
                pending = lock(&self.pending);
                continue;
            }
            pending = match pending.first_key_value() {
                Some((&(deadline, _), _)) => {
                    let wait = deadline.saturating_duration_since(Instant::now());
                    self.cv.wait_timeout(pending, wait).unwrap_or_else(|e| e.into_inner()).0
                }
                None => self.cv.wait(pending).unwrap_or_else(|e| e.into_inner()),
            };
        }
    }
}

/// The shared wheel, or `None` when the timer thread could not be spawned (sleeps then complete
/// immediately rather than hanging forever).
fn wheel() -> Option<&'static Arc<Wheel>> {
    static WHEEL: OnceLock<Option<Arc<Wheel>>> = OnceLock::new();
    WHEEL
        .get_or_init(|| {
            let wheel = Arc::new(Wheel {
                pending: Mutex::new(BTreeMap::new()),
                next_seq: AtomicU64::new(0),
                cv: Condvar::new(),
            });
            let bg = Arc::clone(&wheel);
            match std::thread::Builder::new()
                .name("nativeview-timer".into())
                .spawn(move || bg.run())
            {
                Ok(_) => Some(wheel),
                Err(err) => {
                    eprintln!("[nativeview-timer] failed to spawn the timer thread ({err}); sleeps complete immediately");
                    None
                }
            }
        })
        .as_ref()
}

/// A sleep on the clock of this thread, if it installed one, else on the timer thread.
pub(crate) enum Sleep {
    Clock(guest::Sleep),
    Thread(ThreadSleep),
}

impl Sleep {
    pub(crate) fn new(ms: u32) -> Self {
        if guest::guest_clock_hook().is_some() {
            Self::Clock(guest::Sleep::new(ms))
        } else {
            Self::Thread(ThreadSleep::new(ms))
        }
    }
}

impl Future for Sleep {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        match &mut *self {
            Self::Clock(sleep) => Pin::new(sleep).poll(cx),
            Self::Thread(sleep) => Pin::new(sleep).poll(cx),
        }
    }
}

pub(crate) struct ThreadSleep {
    slot: Arc<Slot>,
    key: Option<Key>,
}

impl ThreadSleep {
    fn new(ms: u32) -> Self {
        let slot = Arc::new(Slot::default());
        let wheel = if ms == 0 { None } else { wheel() };
        let Some(wheel) = wheel else {
            slot.done.store(true, Ordering::Release);
            return Self { slot, key: None };
        };
        let key = (
            Instant::now() + Duration::from_millis(u64::from(ms)),
            wheel.next_seq.fetch_add(1, Ordering::Relaxed),
        );
        lock(&wheel.pending).insert(key, Arc::clone(&slot));
        wheel.cv.notify_one();
        Self { slot, key: Some(key) }
    }
}

impl Drop for ThreadSleep {
    fn drop(&mut self) {
        if let (Some(key), Some(wheel)) = (self.key, wheel())
            && !self.slot.done.load(Ordering::Acquire)
        {
            lock(&wheel.pending).remove(&key);
        }
    }
}

impl Future for ThreadSleep {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.slot.done.load(Ordering::Acquire) {
            return Poll::Ready(());
        }
        *lock(&self.slot.waker) = Some(cx.waker().clone());
        // Re-check after publishing the waker: the timer thread may have fired in between.
        if self.slot.done.load(Ordering::Acquire) {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::task::Wake;

    use super::*;

    struct ChannelWaker(Mutex<mpsc::Sender<()>>);

    impl Wake for ChannelWaker {
        fn wake(self: Arc<Self>) {
            let _ = lock(&self.0).send(());
        }
    }

    fn block_on(mut fut: Pin<&mut crate::Sleep>) -> Duration {
        let start = Instant::now();
        let (tx, rx) = mpsc::channel();
        let waker = Waker::from(Arc::new(ChannelWaker(Mutex::new(tx))));
        let mut cx = Context::from_waker(&waker);
        while fut.as_mut().poll(&mut cx).is_pending() {
            rx.recv_timeout(Duration::from_secs(5)).expect("timer never woke the task");
        }
        start.elapsed()
    }

    #[test]
    fn sleeps_wake_in_deadline_order_and_zero_is_immediate() {
        let mut long = core::pin::pin!(crate::sleep_ms(60));
        let mut short = core::pin::pin!(crate::sleep_ms(20));
        let short_elapsed = block_on(short.as_mut());
        assert!(short_elapsed >= Duration::from_millis(19), "{short_elapsed:?}");
        let long_elapsed = block_on(long.as_mut());
        assert!(long_elapsed + short_elapsed >= Duration::from_millis(55), "{long_elapsed:?}");

        let mut zero = core::pin::pin!(crate::sleep_ms(0));
        assert!(block_on(zero.as_mut()) < Duration::from_millis(5));
    }

    #[test]
    fn dropping_a_sleep_cancels_its_timer() {
        let wheel = wheel().expect("timer thread");
        let sleep = ThreadSleep::new(10_000);
        let key = sleep.key.expect("scheduled");
        assert!(lock(&wheel.pending).contains_key(&key));
        drop(sleep);
        assert!(!lock(&wheel.pending).contains_key(&key));
    }

    /// With a clock of its own, a thread decides itself when a sleep ends. No real time passes here.
    #[test]
    fn sleeps_follow_the_clock_that_the_thread_installed() {
        thread_local! {
            static NOW: std::cell::Cell<u64> = const { std::cell::Cell::new(1_000) };
        }
        guest::set_guest_clock_hook(|| NOW.get());
        let day = 86_400_000;
        let mut sleep = core::pin::pin!(crate::sleep_ms(day));
        let mut cx = Context::from_waker(Waker::noop());
        for (passed, state) in [(0, Poll::Pending), (day - 1, Poll::Pending), (day, Poll::Ready(()))] {
            NOW.set(1_000 + u64::from(passed));
            guest::poll_guest_timers(NOW.get());
            assert_eq!(sleep.as_mut().poll(&mut cx), state, "{passed} ms");
        }

        // Dropped on another thread, a sleep leaves the timers of that thread alone.
        let sent = crate::sleep_ms(10);
        std::thread::spawn(move || {
            guest::set_guest_clock_hook(|| 0);
            let own = crate::sleep_ms(1_010);
            drop(sent);
            assert_eq!(guest::next_guest_timer_delay_ms(0), Some(1_010));
            drop(own);
        })
        .join()
        .expect("other thread");
        guest::clear_guest_clock_hook();
        assert!(matches!(crate::sleep_ms(1).0, Sleep::Thread(_)));
    }
}
