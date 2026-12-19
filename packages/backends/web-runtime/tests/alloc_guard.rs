//! Zero-allocation steady-state hot-path guards for `nativeview-backend-web-runtime`.

#![cfg(not(target_arch = "wasm32"))]

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{HostServiceId, NvModStatus, SurfaceId, SurfaceToken};
use nativeview_backend_web_runtime::{
    PumpNext, WakeScheduler, WebDirectCompletion, WebDirectDispatcher, WebDirectDrainScratch,
    WebDirectEvent, WebDirectState,
};
use nativeview_test_support::measure_allocs;

nativeview_test_support::install_counting_allocator!();

static SERIAL: Mutex<()> = Mutex::new(());

struct CountingDispatcher {
    accept: AtomicBool,
    comp_count: AtomicUsize,
    event_count: AtomicUsize,
    byte_sum: AtomicUsize,
    last_ptr: AtomicUsize,
}

impl CountingDispatcher {
    fn new(accept: bool) -> Self {
        Self {
            accept: AtomicBool::new(accept),
            comp_count: AtomicUsize::new(0),
            event_count: AtomicUsize::new(0),
            byte_sum: AtomicUsize::new(0),
            last_ptr: AtomicUsize::new(0),
        }
    }
}

impl WebDirectDispatcher for CountingDispatcher {
    fn try_dispatch_completion(&self, _local_req_id: u64, _status: i32, payload: &[u8]) -> bool {
        if !self.accept.load(Ordering::Acquire) {
            return false;
        }
        self.comp_count.fetch_add(1, Ordering::Relaxed);
        self.last_ptr
            .store(payload.as_ptr() as usize, Ordering::Relaxed);
        self.byte_sum.fetch_add(payload.len(), Ordering::Relaxed);
        true
    }

    fn try_dispatch_event(
        &self,
        _service_id: HostServiceId,
        _event_id: u32,
        _flags: u32,
        payload: &[u8],
    ) -> bool {
        if !self.accept.load(Ordering::Acquire) {
            return false;
        }
        self.event_count.fetch_add(1, Ordering::Relaxed);
        self.last_ptr
            .store(payload.as_ptr() as usize, Ordering::Relaxed);
        self.byte_sum.fetch_add(payload.len(), Ordering::Relaxed);
        true
    }
}

#[test]
fn wake_scheduler_and_empty_direct_drain_are_zero_alloc() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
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

#[test]
fn direct_sync_dispatch_is_zero_copy_and_zero_alloc() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let surface = SurfaceToken::new(SurfaceId::ROOT, 1);
    let state = WebDirectState::new(surface, Vec::new());
    let disp = Arc::new(CountingDispatcher::new(true));
    state.set_dispatcher(Some(Arc::clone(&disp) as Arc<dyn WebDirectDispatcher>));

    let sink = state.event_sink();
    let env = state.direct_env();
    let alloc_fn = env.alloc_async_slot.expect("alloc");
    let done_fn = env.async_done.expect("done");
    let payload = [0x42u8; 256];

    // Warm up global HashMap / Mutex once before measuring steady state.
    // SAFETY: `env` belongs to live `state`; `payload` stays alive for the call.
    let req = unsafe { alloc_fn(env.env_ctx, surface, 1, None, core::ptr::null_mut()) };
    // SAFETY: `done_fn` and `payload` are valid for the duration of the call.
    unsafe { done_fn(core::ptr::null_mut(), req, 0, payload.as_ptr(), payload.len()) };
    assert_eq!(
        sink.emit_bytes(surface, HostServiceId(7), 1, false, &payload),
        NvModStatus::Ok
    );

    let (_, stats) = measure_allocs(|| {
        for i in 0..64u64 {
            assert_eq!(
                sink.emit_bytes(surface, HostServiceId(7), 1, false, &payload),
                NvModStatus::Ok
            );
            assert_eq!(
                disp.last_ptr.load(Ordering::Relaxed),
                payload.as_ptr() as usize,
                "sync event dispatch must borrow the exact caller pointer with 0 copies"
            );
            // SAFETY: `env` belongs to live `state`.
            let req = unsafe { alloc_fn(env.env_ctx, surface, i + 10, None, core::ptr::null_mut()) };
            // SAFETY: `done_fn` and `payload` are valid for the duration of the call.
            unsafe { done_fn(core::ptr::null_mut(), req, 0, payload.as_ptr(), payload.len()) };
            assert_eq!(
                disp.last_ptr.load(Ordering::Relaxed),
                payload.as_ptr() as usize,
                "sync completion dispatch must borrow the exact caller pointer with 0 copies"
            );
        }
    });
    assert!(!state.has_queued());
    assert_eq!(disp.event_count.load(Ordering::Relaxed), 65);
    assert_eq!(disp.comp_count.load(Ordering::Relaxed), 65);
    assert_eq!(
        stats.allocs, 0,
        "sync WebDirectDispatcher path must perform 0 heap allocations, got {stats:?}"
    );
}

#[test]
fn direct_queued_scratch_drain_is_zero_alloc_and_preserves_fifo_on_reentrancy() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let surface = SurfaceToken::new(SurfaceId::ROOT, 1);
    let state = WebDirectState::new(surface, Vec::new());
    let disp = Arc::new(CountingDispatcher::new(false));
    state.set_dispatcher(Some(Arc::clone(&disp) as Arc<dyn WebDirectDispatcher>));

    let sink = state.event_sink();
    let env = state.direct_env();
    let alloc_fn = env.alloc_async_slot.expect("alloc");
    let done_fn = env.async_done.expect("done");
    let mut scratch = WebDirectDrainScratch::with_capacity(16, 1024);
    let payload = [0xABu8; 256];

    // Warm up async_slots_map and both swapped payload slabs.
    for _ in 0..2 {
        // SAFETY: `env` belongs to live `state`.
        let req = unsafe { alloc_fn(env.env_ctx, surface, 1, None, core::ptr::null_mut()) };
        // SAFETY: `done_fn` and `payload` are valid for the duration of the call.
        unsafe { done_fn(core::ptr::null_mut(), req, 0, payload.as_ptr(), payload.len()) };
        assert_eq!(
            sink.emit_bytes(surface, HostServiceId(9), 2, false, &payload),
            NvModStatus::Ok
        );
        assert_eq!(state.drain_into_scratch(&mut scratch), 2);
    }

    let (_, stats) = measure_allocs(|| {
        for i in 0..64u64 {
            // SAFETY: `env` belongs to live `state`.
            let req = unsafe { alloc_fn(env.env_ctx, surface, i + 1, None, core::ptr::null_mut()) };
            // SAFETY: `done_fn` and `payload` are valid for the duration of the call.
            unsafe { done_fn(core::ptr::null_mut(), req, 0, payload.as_ptr(), payload.len()) };
            assert_eq!(
                sink.emit_bytes(surface, HostServiceId(9), 2, false, &payload),
                NvModStatus::Ok
            );
            assert_eq!(
                sink.emit_bytes(surface, HostServiceId(9), 3, true, &payload[..16]),
                NvModStatus::Ok
            );
            // Coalesce retained event in-place (smaller payload -> 0 bytes grown).
            assert_eq!(
                sink.emit_bytes(surface, HostServiceId(9), 3, true, &payload[..8]),
                NvModStatus::Ok
            );
            assert_eq!(state.drain_into_scratch(&mut scratch), 3);
            assert_eq!(scratch.completions().len(), 1);
            assert_eq!(scratch.events().len(), 2);
            let mut ev_iter = scratch.events();
            assert_eq!(ev_iter.next().expect("ev0").payload.len(), 256);
            assert_eq!(ev_iter.next().expect("ev1").payload.len(), 8);
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "steady-state queued WebDirectState + drain_into_scratch must perform 0 heap allocs, got {stats:?}"
    );

    // FIFO ordering check: when an item is already queued (re-entrancy), even after dispatcher
    // becomes ready again, subsequent arrivals must stay queued behind it until drained.
    assert_eq!(
        sink.emit_bytes(surface, HostServiceId(9), 10, false, b"first"),
        NvModStatus::Ok
    );
    disp.accept.store(true, Ordering::Release);
    assert_eq!(
        sink.emit_bytes(surface, HostServiceId(9), 11, false, b"second"),
        NvModStatus::Ok
    );
    assert_eq!(disp.event_count.load(Ordering::Relaxed), 0);
    assert_eq!(state.drain_into_scratch(&mut scratch), 2);
    let ids: Vec<u32> = scratch.events().map(|e| e.event_id).collect();
    assert_eq!(ids, vec![10, 11]);
}
