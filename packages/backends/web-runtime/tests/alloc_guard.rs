//! Zero-allocation steady-state hot-path guard for `nativeview-backend-web-runtime`.

#![cfg(not(target_arch = "wasm32"))]

use nativeview_abi::{SurfaceId, SurfaceToken};
use nativeview_backend_web_runtime::{
    PumpNext, WakeScheduler, WebDirectCompletion, WebDirectEvent, WebDirectState,
};
use nativeview_test_support::measure_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn wake_scheduler_and_empty_direct_drain_are_zero_alloc() {
    let mut sched = WakeScheduler::new();
    let state = WebDirectState::new(SurfaceToken::new(SurfaceId::ROOT, 1), Vec::new());
    let mut comps: Vec<WebDirectCompletion> = Vec::with_capacity(16);
    let mut evs: Vec<WebDirectEvent> = Vec::with_capacity(16);
    // Warm up lazy OS mutex initialization once before measuring steady-state hot-path allocs.
    let _ = state.drain_into(&mut comps, &mut evs);

    let (_, stats) = measure_allocs(|| {
        for _ in 0..64 {
            assert!(sched.on_direct_pump_enter().is_ok());
            assert!(sched.on_wake().is_none());
            let (_, tok) = sched.on_pump_exit(PumpNext::Done).expect("microtask");
            assert!(sched.on_scheduled_tick_enter(tok));
            assert!(sched.on_pump_exit(PumpNext::Done).is_none());
            assert_eq!(state.drain_into(&mut comps, &mut evs), 0);
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "WakeScheduler + empty WebDirectState::drain_into must be 0-alloc, got {stats:?}"
    );
}
