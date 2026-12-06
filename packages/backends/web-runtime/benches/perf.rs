//! Benchmarks for hot `nativeview-backend-web-runtime` state machines (`WakeScheduler`, `WebDirectState`).

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_abi::{SurfaceId, SurfaceToken};
use nativeview_backend_web_runtime::{PumpNext, WakeScheduler, WebDirectCompletion, WebDirectEvent, WebDirectState};

fn bench_wake_scheduler_cycle(c: &mut Criterion) {
    c.bench_function("web_runtime_wake_scheduler_direct_and_microtask_cycle", |b| {
        let mut sched = WakeScheduler::new();
        b.iter(|| {
            let _ = black_box(sched.on_direct_pump_enter());
            let _ = black_box(sched.on_wake());
            let next = black_box(sched.on_pump_exit(PumpNext::Done));
            if let Some((_, tok)) = next {
                assert!(sched.on_scheduled_tick_enter(tok));
                let _ = black_box(sched.on_pump_exit(PumpNext::Done));
            }
        });
    });
}

fn bench_direct_state_drain_empty(c: &mut Criterion) {
    let state = WebDirectState::new(SurfaceToken::new(SurfaceId::ROOT, 1), Vec::new());
    let mut comps: Vec<WebDirectCompletion> = Vec::with_capacity(16);
    let mut evs: Vec<WebDirectEvent> = Vec::with_capacity(16);
    c.bench_function("web_runtime_direct_state_drain_empty", |b| {
        b.iter(|| {
            comps.clear();
            evs.clear();
            black_box(state.drain_into(&mut comps, &mut evs));
        });
    });
}

criterion_group!(benches, bench_wake_scheduler_cycle, bench_direct_state_drain_empty);
criterion_main!(benches);
