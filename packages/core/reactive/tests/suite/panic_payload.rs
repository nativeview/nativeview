//! Regression tests verifying `catch_boundary_panic` and `CapturedError::from_panic_payload`
//! contain custom panic payloads whose `Drop` itself panics (including recursive drop bombs).

#[cfg(panic = "unwind")]
#[test]
fn catch_boundary_panic_and_from_panic_payload_survive_bomb_payloads() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use nativeview_reactive::{CapturedError, catch_boundary_panic};

    struct Bomb(Arc<AtomicBool>);
    impl Drop for Bomb {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Release);
            panic!("reactive bomb payload drop");
        }
    }
    struct RecursiveBomb(Arc<AtomicUsize>);
    impl Drop for RecursiveBomb {
        fn drop(&mut self) {
            if self.0.fetch_add(1, Ordering::AcqRel) < 32 {
                std::panic::panic_any(RecursiveBomb(Arc::clone(&self.0)));
            }
        }
    }

    let dropped = Arc::new(AtomicBool::new(false));
    let d1 = Arc::clone(&dropped);
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        catch_boundary_panic::<()>(|| std::panic::panic_any(Bomb(d1)))
    }));
    let err = caught
        .expect("catch_boundary_panic must contain Bomb payload Drop")
        .expect_err("panic must return Err");
    assert!(err.is_panic());
    assert!(dropped.load(Ordering::Acquire));

    let rec_drops = Arc::new(AtomicUsize::new(0));
    let r1 = Arc::clone(&rec_drops);
    let caught_rec = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        CapturedError::from_panic_payload(Box::new(RecursiveBomb(r1)))
    }));
    let err_rec = caught_rec.expect("from_panic_payload must contain recursive drop bomb");
    assert!(err_rec.is_panic());
    let attempts = rec_drops.load(Ordering::Acquire);
    assert!(
        (1..=8).contains(&attempts),
        "recursive bomb must stop after bounded drops, got {attempts}"
    );
}
