//! One lazily spawned timer thread serving every pending [`Sleep`] through a deadline-ordered
//! map and a `Condvar`.

use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll, Waker};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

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

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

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

pub(crate) struct Sleep {
    slot: Arc<Slot>,
    key: Option<Key>,
}

impl Sleep {
    pub(crate) fn new(ms: u32) -> Self {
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

impl Drop for Sleep {
    fn drop(&mut self) {
        if let (Some(key), Some(wheel)) = (self.key, wheel())
            && !self.slot.done.load(Ordering::Acquire)
        {
            lock(&wheel.pending).remove(&key);
        }
    }
}

impl Future for Sleep {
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
        let sleep = crate::sleep_ms(10_000);
        let key = sleep.0.key.expect("scheduled");
        assert!(lock(&wheel.pending).contains_key(&key));
        drop(sleep);
        assert!(!lock(&wheel.pending).contains_key(&key));
    }
}
