//! Contained panic boundaries where everything handed over by app or callback code — its
//! captured values, its return value (when discarded), and any caught panic payload — is dropped
//! inside a panic boundary.
//!
//! # Recursive panic-payload destructors
//!
//! When a caught panic payload (`Box<dyn Any + Send>`) itself panics while being dropped,
//! [`drop_panic_payload`] catches the secondary panic and retries dropping the replacement
//! payload up to 4 times (disposing normal panics and finite chains of panicking payloads with
//! zero leaks). If dropping still panics after those attempts (for example, a recursive drop bomb
//! whose `Drop` throws another copy of itself), the final payload is leaked via
//! [`core::mem::forget`] so the boundary always terminates in bounded time without unwinding or
//! aborting.

use core::any::Any;

/// Maximum bounded `catch_unwind` attempts to drop a caught panic payload before falling back to
/// [`core::mem::forget`]. Four rounds dispose normal payloads in 1 pass, 1-level drop bombs in 2
/// passes, and chains up to 3 deep with zero leaks while capping recursive drop bombs in O(1).
#[cfg(panic = "unwind")]
const MAX_PAYLOAD_DROP_ATTEMPTS: usize = 4;

/// Extracts a human-readable string from a `catch_unwind` panic payload, falling back to
/// `fallback` when the payload is neither `&str` nor `String`.
#[cold]
#[inline(never)]
#[must_use]
#[expect(
    clippy::disallowed_methods,
    reason = "extracts &str/String from std::panic::catch_unwind Any payload"
)]
pub fn format_panic_payload_or(payload: &(dyn Any + Send), fallback: &str) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        fallback.to_owned()
    }
}

/// Formats a caught panic payload into a human-readable message.
#[cold]
#[inline(never)]
#[must_use]
pub fn format_panic_payload(payload: &(dyn Any + Send)) -> String {
    format_panic_payload_or(payload, "non-string panic payload")
}

/// Drops a caught panic payload inside a bounded containment loop so a custom payload whose
/// `Drop` panics cannot unwind out of a catch boundary.
///
/// Retries up to 4 times on cascading payload destructors, then leaks the final stubborn payload
/// via [`core::mem::forget`] rather than letting a destructor panic escape or looping forever.
#[cold]
#[inline(never)]
pub fn drop_panic_payload(payload: Box<dyn Any + Send>) {
    #[cfg(panic = "unwind")]
    {
        let mut current = payload;
        for _ in 0..MAX_PAYLOAD_DROP_ATTEMPTS {
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || drop(current))) {
                Ok(()) => return,
                Err(next) => current = next,
            }
        }
        core::mem::forget(current);
    }
    #[cfg(not(panic = "unwind"))]
    {
        drop(payload);
    }
}

/// Guard ensuring a caught panic payload is always disposed through [`drop_panic_payload`], even
/// if an `on_panic` formatter unwinds before explicit disposal.
#[cfg(panic = "unwind")]
struct ContainedPayload(Option<Box<dyn Any + Send>>);

#[cfg(panic = "unwind")]
impl Drop for ContainedPayload {
    fn drop(&mut self) {
        if let Some(payload) = self.0.take() {
            drop_panic_payload(payload);
        }
    }
}

/// Runs `f` inside a panic boundary, converting any caught panic payload via `on_panic` and
/// dropping the payload through [`drop_panic_payload`] before returning `Err`.
///
/// Because `f` is moved into the boundary, values captured by `f` are dropped inside the boundary
/// too. On targets built with `panic = "abort"`, runs `f()` directly.
#[inline]
pub fn catch_unwind_with<T, E>(
    f: impl FnOnce() -> T,
    on_panic: impl FnOnce(&(dyn Any + Send)) -> E,
) -> Result<T, E> {
    #[cfg(panic = "unwind")]
    {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
            Ok(val) => Ok(val),
            Err(payload) => {
                let guard = ContainedPayload(Some(payload));
                let err = on_panic(guard.0.as_deref().expect("payload present"));
                drop(guard);
                Err(err)
            }
        }
    }
    #[cfg(not(panic = "unwind"))]
    {
        let _ = on_panic;
        Ok(f())
    }
}

/// Runs `f` inside a panic boundary and discards its return value *inside* the boundary, so `f`'s
/// captured values, its return value `R`, and any caught panic payload are all dropped without
/// ever unwinding past this call.
///
/// Returns `true` when `f()` and dropping its captures and return value completed without
/// panicking, or `false` if any of them panicked.
#[inline]
pub fn catch_unwind_contained<R>(f: impl FnOnce() -> R) -> bool {
    catch_unwind_with(move || drop(f()), |_| ()).is_ok()
}

/// Drops `value` inside a contained panic boundary so panics in `T::drop` (including panicking
/// panic payloads) never escape. Returns `true` iff dropping completed without panicking.
#[inline]
pub fn drop_contained<T>(value: T) -> bool {
    catch_unwind_contained(move || drop(value))
}

#[cfg(test)]
mod tests {
    #[cfg(panic = "unwind")]
    use super::*;
    #[cfg(panic = "unwind")]
    use std::sync::Arc;
    #[cfg(panic = "unwind")]
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    #[cfg(panic = "unwind")]
    struct Bomb(Arc<AtomicBool>);
    #[cfg(panic = "unwind")]
    impl Drop for Bomb {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Release);
            panic!("bomb drop");
        }
    }

    #[cfg(panic = "unwind")]
    struct ChainBomb {
        remaining: usize,
        drops: Arc<AtomicUsize>,
    }
    #[cfg(panic = "unwind")]
    impl Drop for ChainBomb {
        fn drop(&mut self) {
            self.drops.fetch_add(1, Ordering::AcqRel);
            if self.remaining > 0 {
                std::panic::panic_any(ChainBomb {
                    remaining: self.remaining - 1,
                    drops: Arc::clone(&self.drops),
                });
            }
        }
    }

    #[cfg(panic = "unwind")]
    #[test]
    fn formats_str_string_and_non_string_payloads() {
        assert_eq!(format_panic_payload(&"boom"), "boom");
        assert_eq!(format_panic_payload(&String::from("owned")), "owned");
        assert_eq!(format_panic_payload(&42u32), "non-string panic payload");
        assert_eq!(format_panic_payload_or(&42u32, "fallback"), "fallback");
    }

    #[cfg(panic = "unwind")]
    #[test]
    fn catch_unwind_contained_catches_return_and_capture_destructors_with_bomb_payloads() {
        struct ReturnBomb(Arc<AtomicBool>);
        impl Drop for ReturnBomb {
            fn drop(&mut self) {
                std::panic::panic_any(Bomb(Arc::clone(&self.0)));
            }
        }

        let ret_bomb_dropped = Arc::new(AtomicBool::new(false));
        let f1 = Arc::clone(&ret_bomb_dropped);
        assert!(!catch_unwind_contained(move || ReturnBomb(f1)));
        assert!(ret_bomb_dropped.load(Ordering::Acquire));

        let cap_bomb_dropped = Arc::new(AtomicBool::new(false));
        let captured = ReturnBomb(Arc::clone(&cap_bomb_dropped));
        assert!(!catch_unwind_contained(move || {
            let _ = &captured;
        }));
        assert!(cap_bomb_dropped.load(Ordering::Acquire));
    }

    #[cfg(panic = "unwind")]
    #[test]
    fn drop_panic_payload_drains_finite_chain_and_forgets_recursive_bomb() {
        let finite_drops = Arc::new(AtomicUsize::new(0));
        let err = catch_unwind_with(
            || {
                std::panic::panic_any(ChainBomb {
                    remaining: 2,
                    drops: Arc::clone(&finite_drops),
                });
            },
            format_panic_payload,
        )
        .expect_err("chain bomb must be caught");
        assert_eq!(err, "non-string panic payload");
        assert_eq!(finite_drops.load(Ordering::Acquire), 3, "all 3 chain levels dropped cleanly");

        let rec_drops = Arc::new(AtomicUsize::new(0));
        let ok = catch_unwind_contained(|| {
            std::panic::panic_any(ChainBomb {
                remaining: 32,
                drops: Arc::clone(&rec_drops),
            });
        });
        assert!(!ok);
        assert_eq!(
            rec_drops.load(Ordering::Acquire),
            MAX_PAYLOAD_DROP_ATTEMPTS,
            "recursive bomb stops after bounded attempts and forgets the final payload"
        );
    }

    #[cfg(panic = "unwind")]
    #[test]
    fn on_panic_unwind_still_disposes_bomb_payload_without_aborting() {
        let bomb_dropped = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&bomb_dropped);
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let _ = catch_unwind_with::<(), ()>(
                || std::panic::panic_any(Bomb(flag)),
                |_| panic!("formatter failed"),
            );
        }));
        assert!(res.is_err());
        assert!(bomb_dropped.load(Ordering::Acquire));
    }
}
