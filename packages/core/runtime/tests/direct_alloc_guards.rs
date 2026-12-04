//! Zero-allocation steady-state proofs for Direct-First Hybrid FFI runtime plumbing
//! (`DirectEventHub` non-retained & retained updates, `SmallBytes<64>` inline + `Arc<[u8]>` clone,
//! `DirectAsyncSlab` alloc/complete/drain, and attached `SurfaceRuntime::tick` drain), paired with
//! a mandatory positive `CountingAlloc` control probe and non-zero delivery count assertions.

use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    FrameId, HostServiceId, NvDirectHostEnv, NvModStatus, SurfaceId, SurfaceToken,
    ValidatedEvents, NV_DIRECT_EVENT_FLAG_RETAINED,
};
use nativeview_engine::Viewport;
use nv_runtime::{
    nv_runtime_direct_async_done, AppFrame, DirectEventHub, RuntimeApp, RuntimeBuilder, SmallBytes,
};

nativeview_test_support::install_counting_allocator!();
use nativeview_test_support::count_allocs;

struct ZeroAllocDirectApp {
    events: Arc<AtomicUsize>,
    completions: Arc<AtomicUsize>,
    env: Arc<Mutex<Option<NvDirectHostEnv>>>,
}

impl RuntimeApp for ZeroAllocDirectApp {
    fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
        AppFrame::Clean
    }

    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
        false
    }

    fn bind_direct_host(&mut self, env: Option<NvDirectHostEnv>) {
        *self.env.lock().expect("env lock") = env;
    }

    fn dispatch_direct_completion(
        &mut self,
        _local_req_id: u64,
        _status: i32,
        _payload: &[u8],
    ) -> bool {
        self.completions.fetch_add(1, Ordering::Relaxed);
        false
    }

    fn dispatch_direct_event(
        &mut self,
        _service_id: HostServiceId,
        _event_id: u32,
        _flags: u32,
        _payload: &[u8],
    ) -> bool {
        self.events.fetch_add(1, Ordering::Relaxed);
        false
    }
}

#[test]
fn direct_runtime_event_hub_async_slab_and_tick_drain_are_zero_alloc() {
    // 1. Positive control probe: prove CountingAlloc observes real heap allocations.
    let (_, probe_allocs) = count_allocs(|| black_box(Box::new(1u8)));
    assert!(
        probe_allocs >= 1,
        "positive control failed: CountingAlloc must count Box::new(1u8)"
    );

    // 2. SmallBytes<64> inline = 0 allocs; > 64 B spills once into Arc<[u8]>; cloning spillover = 0 allocs.
    let theme_snapshot = [0xAAu8; 12];
    let (sb12, allocs12) = count_allocs(|| black_box(SmallBytes::<64>::from_slice(&theme_snapshot)));
    assert_eq!(allocs12, 0, "SmallBytes<64> for 12 B must allocate 0 bytes");
    assert_eq!(sb12.as_slice(), &theme_snapshot);

    let full64 = [0x55u8; 64];
    let (sb64, allocs64) = count_allocs(|| black_box(SmallBytes::<64>::from_slice(&full64)));
    assert_eq!(allocs64, 0, "SmallBytes<64> at exact 64 B cap must allocate 0 bytes");
    assert_eq!(sb64.as_slice().len(), 64);

    let big65 = [0x77u8; 65];
    let (sb65, allocs65) = count_allocs(|| black_box(SmallBytes::<64>::from_slice(&big65)));
    assert_eq!(allocs65, 1, "SmallBytes<64> above 64 B must spill with 1 heap allocation");
    assert_eq!(sb65.as_slice().len(), 65);
    let (sb65_clone, clone_allocs) = count_allocs(|| black_box(sb65.clone()));
    assert_eq!(clone_allocs, 0, "SmallBytes<64> spillover clone (Arc<[u8]>) must allocate 0 bytes");
    assert_eq!(sb65_clone.as_slice(), &big65);

    // 3. Attach a real RuntimeApp so DirectEventHub & DirectAsyncSlab deliver into a live surface queue.
    let events = Arc::new(AtomicUsize::new(0));
    let completions = Arc::new(AtomicUsize::new(0));
    let env_slot = Arc::new(Mutex::new(None));
    let mut rt = RuntimeBuilder::new()
        .surface_id(SurfaceId::new(19, 1))
        .viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 })
        .app(Box::new(ZeroAllocDirectApp {
            events: Arc::clone(&events),
            completions: Arc::clone(&completions),
            env: Arc::clone(&env_slot),
        }))
        .build();
    let env = env_slot.lock().expect("env lock").expect("bound direct host env");
    let token = rt.direct_surface_token().expect("live direct surface token");

    let hub = DirectEventHub::global();
    let svc = HostServiceId(0x10CC_0001);
    // Prime one non-retained event, one retained slot, and one async slot so global vec capacities are warm.
    assert_eq!(hub.emit(token, svc, 1, 0, &theme_snapshot), NvModStatus::Ok);
    assert_eq!(
        hub.emit(SurfaceToken::NULL, svc, 2, NV_DIRECT_EVENT_FLAG_RETAINED, &theme_snapshot),
        NvModStatus::Ok
    );
    let alloc_fn = env.alloc_async_slot.expect("alloc_async_slot");
    // SAFETY: `env` is live and attached to `rt`.
    let prime_req = unsafe { alloc_fn(env.env_ctx, token, 1, None, core::ptr::null_mut()) };
    assert_ne!(prime_req, 0);
    // SAFETY: `theme_snapshot` is valid for 12 bytes during this call.
    unsafe {
        nv_runtime_direct_async_done(
            core::ptr::null_mut(),
            prime_req,
            NvModStatus::Ok.as_i32(),
            theme_snapshot.as_ptr(),
            theme_snapshot.len(),
        );
    }
    let _ = rt.tick(0.016).expect("prime tick");
    assert!(events.load(Ordering::Relaxed) >= 2, "prime events must be delivered");
    assert_eq!(completions.load(Ordering::Relaxed), 1, "prime completion must be delivered");

    // 4. Steady-state non-retained DirectEventHub::emit + SurfaceRuntime::tick drain = 0 allocs + real delivery.
    let ev_before = events.load(Ordering::Relaxed);
    let (st, ev_allocs) = count_allocs(|| {
        let s = hub.emit(token, svc, 1, 0, black_box(&theme_snapshot));
        let _ = black_box(rt.tick(0.016).expect("event tick"));
        s
    });
    assert_eq!(st, NvModStatus::Ok);
    assert_eq!(
        events.load(Ordering::Relaxed),
        ev_before + 1,
        "non-retained event must be delivered into attached RuntimeApp"
    );
    assert_eq!(
        ev_allocs, 0,
        "steady-state non-retained emit + tick drain (12 B) must perform 0 heap allocations (got {ev_allocs})"
    );

    // 5. Steady-state retained DirectEventHub::emit update + SurfaceRuntime::tick drain = 0 allocs + real delivery.
    let updated_snapshot = [0xBBu8; 12];
    let ret_before = events.load(Ordering::Relaxed);
    let (ret_st, ret_allocs) = count_allocs(|| {
        let s = hub.emit(
            SurfaceToken::NULL,
            svc,
            2,
            NV_DIRECT_EVENT_FLAG_RETAINED,
            black_box(&updated_snapshot),
        );
        let _ = black_box(rt.tick(0.016).expect("retained tick"));
        s
    });
    assert_eq!(ret_st, NvModStatus::Ok);
    assert_eq!(
        events.load(Ordering::Relaxed),
        ret_before + 1,
        "retained event update must be delivered into attached RuntimeApp"
    );
    assert_eq!(
        ret_allocs, 0,
        "steady-state retained emit update + tick drain (12 B) must perform 0 heap allocations (got {ret_allocs})"
    );

    // 6. Steady-state DirectAsyncSlab alloc + complete (12 B) + SurfaceRuntime::tick drain = 0 allocs + real delivery.
    let comp_before = completions.load(Ordering::Relaxed);
    let ((), async_allocs) = count_allocs(|| {
        // SAFETY: `env` is live and attached to `rt`.
        let req_id = unsafe { alloc_fn(env.env_ctx, token, 2, None, core::ptr::null_mut()) };
        assert_ne!(req_id, 0);
        // SAFETY: `theme_snapshot` is valid for 12 bytes during this call.
        unsafe {
            nv_runtime_direct_async_done(
                core::ptr::null_mut(),
                req_id,
                NvModStatus::Ok.as_i32(),
                theme_snapshot.as_ptr(),
                theme_snapshot.len(),
            );
        }
        let _ = black_box(rt.tick(0.016).expect("async tick"));
    });
    assert_eq!(
        completions.load(Ordering::Relaxed),
        comp_before + 1,
        "async completion must be delivered into attached RuntimeApp"
    );
    assert_eq!(
        async_allocs, 0,
        "steady-state DirectAsyncSlab alloc + complete + tick drain (12 B) must perform 0 heap allocations (got {async_allocs})"
    );

    // 7. Idle SurfaceRuntime::tick (empty DirectSurfaceQueue fast path) = 0 allocs.
    let (_, idle_tick_allocs) = count_allocs(|| {
        black_box(rt.tick(0.016).expect("idle tick"))
    });
    assert_eq!(
        idle_tick_allocs, 0,
        "idle SurfaceRuntime::tick with empty DirectSurfaceQueue must perform 0 heap allocations"
    );
}
