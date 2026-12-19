//! Benchmarks for hot `nativeview-backend-web-runtime` state machines (`WakeScheduler`, `WebDirectState`).

use std::hint::black_box;
use std::sync::Arc;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_abi::{HostServiceId, NvModStatus, SurfaceId, SurfaceToken};
use nativeview_backend_web_runtime::{
    PumpNext, WakeScheduler, WebDirectCompletion, WebDirectDispatcher, WebDirectDrainScratch,
    WebDirectEvent, WebDirectState,
};

struct NoopSyncDispatcher;
impl WebDirectDispatcher for NoopSyncDispatcher {
    fn try_dispatch_completion(&self, local_req_id: u64, status: i32, payload: &[u8]) -> bool {
        black_box((local_req_id, status, payload.len()));
        true
    }
    fn try_dispatch_event(
        &self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> bool {
        black_box((service_id, event_id, flags, payload.len()));
        true
    }
}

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

fn bench_direct_event_and_async_paths(c: &mut Criterion) {
    let surface = SurfaceToken::new(SurfaceId::ROOT, 1);
    let payload = [0x5Au8; 256];

    // 1. Queued zero-alloc flat-arena scratch drain (re-entrancy fallback path)
    let queued = WebDirectState::new(surface, Vec::new());
    let q_sink = queued.event_sink();
    let q_env = queued.direct_env();
    let q_alloc = q_env.alloc_async_slot.expect("alloc");
    let q_done = q_env.async_done.expect("done");
    let mut scratch = WebDirectDrainScratch::with_capacity(16, 1024);
    c.bench_function("web_runtime_direct_event_emit_and_scratch_drain_256b", |b| {
        b.iter(|| {
            assert_eq!(
                q_sink.emit_bytes(surface, HostServiceId(7), 1, false, black_box(&payload)),
                NvModStatus::Ok
            );
            black_box(queued.drain_into_scratch(&mut scratch));
        });
    });
    c.bench_function("web_runtime_direct_async_done_and_scratch_drain_256b", |b| {
        b.iter(|| {
            // SAFETY: `q_env` belongs to live `queued`; `payload` lives for the call.
            let req = unsafe { q_alloc(q_env.env_ctx, surface, 1, None, core::ptr::null_mut()) };
            // SAFETY: `q_done` and `payload` are valid for the call.
            unsafe { q_done(core::ptr::null_mut(), req, 0, payload.as_ptr(), payload.len()) };
            black_box(queued.drain_into_scratch(&mut scratch));
        });
    });

    // 2. Synchronous zero-copy WebDirectDispatcher fast path
    let sync_state = WebDirectState::new(surface, Vec::new());
    sync_state.set_dispatcher(Some(Arc::new(NoopSyncDispatcher)));
    let s_sink = sync_state.event_sink();
    let s_env = sync_state.direct_env();
    let s_alloc = s_env.alloc_async_slot.expect("alloc");
    let s_done = s_env.async_done.expect("done");
    c.bench_function("web_runtime_direct_event_emit_sync_zero_copy_256b", |b| {
        b.iter(|| {
            assert_eq!(
                s_sink.emit_bytes(surface, HostServiceId(7), 1, false, black_box(&payload)),
                NvModStatus::Ok
            );
        });
    });
    c.bench_function("web_runtime_direct_async_done_sync_zero_copy_256b", |b| {
        b.iter(|| {
            // SAFETY: `s_env` belongs to live `sync_state`; `payload` lives for the call.
            let req = unsafe { s_alloc(s_env.env_ctx, surface, 1, None, core::ptr::null_mut()) };
            // SAFETY: `s_done` and `payload` are valid for the call.
            unsafe { s_done(core::ptr::null_mut(), req, 0, payload.as_ptr(), payload.len()) };
        });
    });
}

criterion_group!(
    benches,
    bench_wake_scheduler_cycle,
    bench_direct_state_drain_empty,
    bench_direct_event_and_async_paths
);
criterion_main!(benches);
