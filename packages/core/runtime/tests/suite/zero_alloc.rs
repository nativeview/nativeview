//! Zero-allocation steady-state runtime tick (clean + dirty hook + steady-state NV02) and
//! `scene_acquire`/`scene_release` verification with positive + cross-thread `CountingAlloc`
//! isolation proofs.

use std::ffi::c_void;
use std::hint::{black_box, spin_loop};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use nativeview_abi::{
    FrameId, HostServiceId, InteractionEvent, NvBufferSlice, NvHostCallbacks, NvHostStatus,
    NvRuntimeStatus, NvSizeConstraints, SurfaceId, ValidatedEvents, METHOD_WINDOW_REQUEST_FRAME,
    NV_MEASURE_FLAG_DRY_RUN, NV_MEASURE_FLAG_IDEAL, NV_RUNTIME_ABI_VERSION,
    NV_RUNTIME_SCHEMA_HASH, SERVICE_WINDOW,
};
use nativeview_tables::tables::{Interaction, Layout, Scroll, TextContent, Visual};
use nativeview_engine::Viewport;
use nv_runtime::{
    AppFrame, FrameTickHook, RuntimeApp, RuntimeBuilder, RuntimeError, SurfaceRuntime, TickDemand,
    nv_runtime_get_interface,
};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable, Rgba, Transaction};

use nativeview_test_support::count_allocs;

#[test]
fn counting_alloc_positive_and_thread_isolation_probe() {
    let deadline = Instant::now() + Duration::from_secs(10);
    let (_, own) = count_allocs(|| black_box(Vec::<u64>::with_capacity(32)));
    assert!(
        own >= 1,
        "CountingAlloc must observe allocations on the measuring thread"
    );

    const WORKER_ALLOCS: usize = 1_000;
    let go = Arc::new(AtomicBool::new(false));
    let stop = Arc::new(AtomicBool::new(false));
    let worker_allocs = Arc::new(AtomicUsize::new(0));
    let worker = {
        let (go, stop, worker_allocs) = (
            Arc::clone(&go),
            Arc::clone(&stop),
            Arc::clone(&worker_allocs),
        );
        std::thread::spawn(move || {
            while !go.load(Ordering::Acquire) {
                if Instant::now() > deadline {
                    return;
                }
                spin_loop();
            }
            while !stop.load(Ordering::Acquire) {
                black_box(vec![0u8; 256]);
                worker_allocs.fetch_add(1, Ordering::Release);
            }
        })
    };
    let (_, during) = count_allocs(|| {
        go.store(true, Ordering::Release);
        while worker_allocs.load(Ordering::Acquire) < WORKER_ALLOCS && Instant::now() < deadline {
            spin_loop();
        }
    });
    stop.store(true, Ordering::Release);
    assert!(worker.join().is_ok(), "allocation probe worker panicked");
    assert!(worker_allocs.load(Ordering::Acquire) >= WORKER_ALLOCS);
    assert_eq!(
        during, 0,
        "another thread's allocations must never leak into this thread's count"
    );
}

fn build_sample_nv02_frame() -> (NodeStore, ChangeSet, Vec<u8>) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let scroller = tx.create();
        tx.edit::<Layout>(scroller)
            .width(Length::points(240.0))
            .height(Length::points(120.0));
        tx.edit::<Scroll>(scroller);

        let card = tx.create();
        tx.edit::<Layout>(card)
            .width(Length::points(200.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(card).background(Rgba::rgb(30, 41, 59));
        tx.edit::<Interaction>(card)
            .listen(InteractionEvent::Press);

        let label = tx.create();
        tx.edit::<TextContent>(label).text("Hello NvRuntime");

        tx.set_children(card, &[label]);
        tx.set_children(scroller, &[card]);
        tx.set_children(NodeId::ROOT, &[scroller]);
        tx.commit_into(&mut changes);
    }
    let mut encoder = WireEncoder::default();
    let mut buf = Vec::new();
    encoder.encode(&store, &changes, &mut buf);
    (store, changes, buf)
}

#[test]
fn steady_state_clean_and_dirty_nv02_ticks_are_zero_alloc() {
    let (mut src_store, mut changes, initial_frame) = build_sample_nv02_frame();
    let mut rt = RuntimeBuilder::new()
        .surface_id(SurfaceId::ROOT)
        .viewport(Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 2.0,
        })
        .build();

    rt.submit_nv02(&initial_frame).expect("submit initial NV02");
    assert_eq!(
        rt.metrics().expect("metrics").wire_bytes_rx,
        initial_frame.len() as u64
    );
    // Warm clean tick + hit_test + scene acquire.
    let _ = rt.tick(1.0 / 60.0).expect("warm tick");
    let card_id = src_store.id_at(3).expect("card node");
    let hit = rt.hit_test(50.0, 25.0).expect("warm hit");
    assert_eq!(hit, Some(card_id));
    {
        let g = rt.acquire_scene().expect("warm acquire");
        assert_eq!(g.view().schema_hash, NV_RUNTIME_SCHEMA_HASH);
        assert!(g.view().node_capacity >= 4);
    }

    // 1. Clean steady-state tick + hit_test + scene_acquire: 0 allocs.
    let (_, clean_allocs) = count_allocs(|| {
        for _ in 0..32 {
            let changed = rt.tick(1.0 / 60.0).expect("clean tick");
            assert!(!changed);
            let h = rt.hit_test(50.0, 25.0).expect("hit");
            assert_eq!(h, Some(card_id));
            let g = rt.acquire_scene().expect("acquire");
            assert_eq!(g.view().frame_id, 1);
        }
    });
    assert_eq!(
        clean_allocs, 0,
        "steady-state clean tick + hit_test + scene_acquire must perform 0 heap allocations"
    );

    // 2. Pre-encode two alternating delta NV02 frames mutating Visual opacity (even WITH Scroll
    //    present so `reconcile_scroll_offsets` runs on every commit!).
    let mut enc = WireEncoder::default();
    let mut dummy = Vec::new();
    enc.encode(&src_store, &changes, &mut dummy);

    let mut delta_a = Vec::new();
    {
        let mut tx = src_store.tx();
        tx.edit::<Visual>(card_id).opacity(0.6);
        tx.commit_into(&mut changes);
    }
    enc.encode(&src_store, &changes, &mut delta_a);

    let mut delta_b = Vec::new();
    {
        let mut tx = src_store.tx();
        tx.edit::<Visual>(card_id).opacity(0.9);
        tx.commit_into(&mut changes);
    }
    enc.encode(&src_store, &changes, &mut delta_b);

    // Warm one delta submit so scratch buffers reach steady-state capacity.
    rt.submit_nv02(&delta_a).expect("warm delta A");
    rt.submit_nv02(&delta_b).expect("warm delta B");
    let rx_before = rt.metrics().expect("metrics before").wire_bytes_rx;

    let (_, dirty_nv02_allocs) = count_allocs(|| {
        for i in 0..32 {
            let payload = if i % 2 == 0 { &delta_a } else { &delta_b };
            rt.submit_nv02(payload).expect("steady-state dirty submit_nv02");
            let g = rt.acquire_scene().expect("acquire after submit");
            assert_eq!(g.view().dirty_count, 1);
        }
    });
    assert_eq!(
        dirty_nv02_allocs, 0,
        "steady-state dirty submit_nv02 + scroll reconcile + publish_scene must perform 0 allocs"
    );
    let rx_after = rt.metrics().expect("metrics after").wire_bytes_rx;
    assert_eq!(
        rx_after - rx_before,
        16 * (delta_a.len() as u64 + delta_b.len() as u64)
    );
}

struct PulseLayoutAndVisualHook {
    calls: Arc<AtomicUsize>,
    target_idx: usize,
    step: u32,
    animate_layout: Arc<AtomicBool>,
}

impl FrameTickHook for PulseLayoutAndVisualHook {
    fn tick(&mut self, tx: &mut Transaction<'_>, _dt_s: f32, _now_ms: u64) -> TickDemand {
        self.calls.fetch_add(1, Ordering::Relaxed);
        self.step += 1;
        if let Some(id) = tx.store().id_at(self.target_idx) {
            if self.animate_layout.load(Ordering::Acquire) {
                let w = if self.step.is_multiple_of(2) {
                    180.0
                } else {
                    220.0
                };
                tx.edit::<Layout>(id).width(Length::points(w));
            }
            let op = if self.step.is_multiple_of(2) { 0.5 } else { 0.85 };
            tx.edit::<Visual>(id).opacity(op);
            return TickDemand::NextFrame;
        }
        TickDemand::Idle
    }
}

struct DirectTestApp {
    store: NodeStore,
    changes: ChangeSet,
    dirty: bool,
}

impl RuntimeApp for DirectTestApp {
    fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
        if !self.dirty {
            return AppFrame::Clean;
        }
        self.dirty = false;
        AppFrame::Direct {
            changes: &self.changes,
        }
    }

    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
        false
    }

    fn direct_store(&self) -> Option<&NodeStore> {
        Some(&self.store)
    }

    fn direct_store_mut(&mut self) -> Option<&mut NodeStore> {
        Some(&mut self.store)
    }
}

#[test]
fn direct_app_frame_tick_hook_propagates_changes_is_zero_alloc_and_enforces_scene_busy() {
    let (store, changes, _) = build_sample_nv02_frame();
    let calls = Arc::new(AtomicUsize::new(0));
    let animate_layout = Arc::new(AtomicBool::new(true));
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 1.0,
        })
        .app(Box::new(DirectTestApp {
            store,
            changes,
            dirty: true,
        }))
        .tick_hook(Box::new(PulseLayoutAndVisualHook {
            calls: Arc::clone(&calls),
            target_idx: 3, // `card` node
            step: 0,
            animate_layout: Arc::clone(&animate_layout),
        }))
        .build();

    // Tick 1: app mounts initial tree AND hook sets card width = 220, opacity = 0.85.
    assert!(rt.tick(0.016).expect("tick 1"));
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    {
        let guard = rt.acquire_scene().expect("acquire 1");
        let v = guard.view();
        assert_eq!(v.schema_hash, NV_RUNTIME_SCHEMA_HASH);
        assert_eq!(v.frame_id, 1);
        assert!(v.node_capacity >= 5);
        // SAFETY: `guard` holds the reader lock and `node_capacity >= 5`.
        let rect3 = unsafe { *v.rects.add(3) };
        assert_eq!((rect3.width, rect3.height), (220.0, 80.0));
        // SAFETY: `guard` holds the reader lock and `node_capacity >= 5`.
        let row3 = unsafe { *v.rows.add(3) };
        assert!(row3.is_live());
        assert_eq!(row3.child_len, 1);

        // Actual `SceneBusy` enforcement: attempting a write while `guard` is held MUST fail!
        let api_ptr = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
        // SAFETY: Static vtable for matching ABI version.
        let api = unsafe { *api_ptr };
        let handle = (&rt as *const SurfaceRuntime)
            .cast_mut()
            .cast::<std::ffi::c_void>();
        let mut changed = 0u32;
        // SAFETY: Valid live `SurfaceRuntime` on owner thread while `guard` holds scene read lock.
        let busy_rc = unsafe { (api.tick)(handle, 0.016, &mut changed) };
        assert_eq!(busy_rc, NvRuntimeStatus::Busy.as_i32());
        // SAFETY: Valid live `SurfaceRuntime` on owner thread while `guard` holds scene read lock.
        let vp_rc = unsafe { (api.set_viewport)(handle, 500.0, 400.0, 1.0) };
        assert_eq!(vp_rc, NvRuntimeStatus::Busy.as_i32());
    }

    // Tick 2: app is clean, ONLY hook mutates card width (220 -> 180) and Visual opacity (0.85 -> 0.5).
    assert!(rt.tick(0.016).expect("tick 2"));
    {
        let guard = rt.acquire_scene().expect("acquire 2");
        let v = guard.view();
        assert_eq!(v.frame_id, 2, "FrameTickHook mutation MUST advance frame_id");
        // SAFETY: `guard` holds the reader lock and `node_capacity >= 5`.
        let rect3 = unsafe { *v.rects.add(3) };
        assert_eq!(
            rect3.width, 180.0,
            "FrameTickHook Layout mutation MUST relayout and update published rects"
        );
        // `dirty_indices`: only the touched card (3); its stretched label (4) only resized through
        // relayout, so it is in `moved_indices` instead.
        // SAFETY: `guard` holds the reader lock for `dirty_count` / `moved_count` indices.
        let (dirty, moved) = unsafe {
            (
                std::slice::from_raw_parts(v.dirty_indices, v.dirty_count as usize),
                std::slice::from_raw_parts(v.moved_indices, v.moved_count as usize),
            )
        };
        assert_eq!(dirty, [3u32]);
        assert_eq!(moved, [4u32]);
        // SAFETY: `guard` holds the reader lock and `node_capacity >= 5`.
        let rect4 = unsafe { *v.rects.add(4) };
        assert_eq!(rect4.width, 180.0, "stretched label follows the card width");

        // Published `NvTableView` for `Visual` must report dirty_count >= 1!
        // SAFETY: `guard` holds the reader lock for `table_count` views.
        let tables = unsafe { std::slice::from_raw_parts(v.tables, v.table_count as usize) };
        let visual_view = tables
            .iter()
            .find(|t| t.slot == Visual::slot().0 as u32)
            .expect("Visual table published");
        assert!(
            visual_view.dirty_count >= 1 && !visual_view.dirty_owners.is_null(),
            "FrameTickHook Visual edit must populate NvTableView::dirty_owners"
        );
    }

    // Switch hook to 60fps paint/visual animation (without relayout inside external Taffy):
    // steady-state dirty hook + ChangeSet merge + scroll reconcile + publish_scene MUST be 0 alloc!
    animate_layout.store(false, Ordering::Release);
    assert!(rt.tick(0.016).expect("warm visual hook tick"));
    let (_, hook_allocs) = count_allocs(|| {
        for _ in 0..32 {
            assert!(rt.tick(0.016).expect("steady-state dirty visual hook tick"));
            let g = rt.acquire_scene().expect("acquire");
            assert_eq!(g.view().dirty_count, 1);
        }
    });
    assert_eq!(
        hook_allocs, 0,
        "steady-state dirty Visual FrameTickHook + commit + scroll reconcile + publish_scene must perform 0 allocs"
    );

    // Reject `submit_nv02` while an app is attached.
    assert_eq!(
        rt.submit_nv02(&[1, 2, 3]),
        Err(RuntimeError::InvalidArg(
            "cannot submit NV02 wire frames while an app is attached"
        ))
    );
}

#[test]
fn idle_frame_tick_hook_surface_runtime_tick_allocates_zero() {
    struct IdleHook;
    impl FrameTickHook for IdleHook {
        fn demand(&self) -> TickDemand {
            TickDemand::Idle
        }
        fn tick(
            &mut self,
            _tx: &mut nativeview_store::Transaction<'_>,
            _dt_s: f32,
            _now_ms: u64,
        ) -> TickDemand {
            TickDemand::Idle
        }
    }
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 })
        .tick_hook(Box::new(IdleHook))
        .build();
    // Warm initial frame.
    let _ = rt.tick(0.016).expect("initial idle tick");
    let (_, allocs) = count_allocs(|| {
        for _ in 0..64 {
            assert!(!rt.tick(0.016).expect("steady-state idle tick"));
        }
    });
    assert_eq!(allocs, 0, "idle FrameTickHook tick must perform 0 heap allocations");
}

struct HostBoundDirectApp {
    store: NodeStore,
    changes: ChangeSet,
    dirty: bool,
    host: Option<NvHostCallbacks>,
    dispatched_batches: usize,
}

impl RuntimeApp for HostBoundDirectApp {
    fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
        if !self.dirty {
            return AppFrame::Clean;
        }
        self.dirty = false;
        AppFrame::Direct {
            changes: &self.changes,
        }
    }

    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
        false
    }

    fn direct_store(&self) -> Option<&NodeStore> {
        Some(&self.store)
    }

    fn direct_store_mut(&mut self) -> Option<&mut NodeStore> {
        Some(&mut self.store)
    }

    fn bind_host(&mut self, callbacks: Option<NvHostCallbacks>) {
        self.host = callbacks;
    }

    fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        if !batch.is_empty() {
            self.dispatched_batches += 1;
        }
        false
    }
}

unsafe extern "C" fn noop_host_invoke(
    _ctx: *mut c_void,
    _service_id: u32,
    _method_id: u32,
    _request_id: u64,
    _request: NvBufferSlice,
    _out_buf: *mut u8,
    _out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    if !out_len.is_null() {
        // SAFETY: Test stub writes 0 length.
        unsafe { *out_len = 0 };
    }
    NvHostStatus::Ok.as_i32()
}

#[test]
fn v6_warm_measure_surface_and_idle_host_router_are_zero_alloc() {
    // Positive probe so running this single test still proves `CountingAlloc` is active.
    let (_, probe) = count_allocs(|| black_box(Vec::<u8>::with_capacity(64)));
    assert!(probe >= 1, "CountingAlloc positive probe must observe >= 1 allocation");

    let (store, changes, _) = build_sample_nv02_frame();
    let app_host_slot: Arc<std::sync::Mutex<Option<NvHostCallbacks>>> =
        Arc::new(std::sync::Mutex::new(None));
    struct CapturingApp {
        inner: HostBoundDirectApp,
        slot: Arc<std::sync::Mutex<Option<NvHostCallbacks>>>,
    }
    impl RuntimeApp for CapturingApp {
        fn render_frame(&mut self, frame_id: FrameId) -> AppFrame<'_> {
            self.inner.render_frame(frame_id)
        }
        fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
            self.inner.dispatch_events(events)
        }
        fn take_close_request(&mut self) -> bool {
            self.inner.take_close_request()
        }
        fn take_key_outcome(&mut self) -> nativeview_abi::KeyOutcome {
            self.inner.take_key_outcome()
        }
        fn take_default_prevented(&mut self) -> bool {
            self.inner.take_default_prevented()
        }
        fn drain_pointer_capture_requests(
            &mut self,
            sink: &mut dyn FnMut(nativeview_engine::tracker::PointerCaptureRequest),
        ) {
            self.inner.drain_pointer_capture_requests(sink);
        }
        fn direct_store(&self) -> Option<&NodeStore> {
            self.inner.direct_store()
        }
        fn direct_store_mut(&mut self) -> Option<&mut NodeStore> {
            self.inner.direct_store_mut()
        }
        fn bind_host(&mut self, callbacks: Option<NvHostCallbacks>) {
            *self.slot.lock().expect("slot lock") = callbacks;
            self.inner.bind_host(callbacks);
        }
        fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
            self.inner.dispatch_host_events(batch)
        }
    }

    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 1.0,
        })
        .app(Box::new(CapturingApp {
            inner: HostBoundDirectApp {
                store,
                changes,
                dirty: true,
                host: None,
                dispatched_batches: 0,
            },
            slot: Arc::clone(&app_host_slot),
        }))
        .build();
    rt.set_host_callbacks(Some(NvHostCallbacks {
        host_ctx: std::ptr::null_mut(),
        invoke: Some(noop_host_invoke),
        channel_publish: None,
    }))
    .expect("set_host_callbacks");

    // Warm mount + one host push drain + one dry-run measure so steady-state buffers are primed.
    assert!(rt.tick(1.0 / 60.0).expect("warm mount tick"));
    rt.push_host_event(HostServiceId(0x1001), 1, b"warm")
        .expect("warm push");
    assert!(!rt.tick(1.0 / 60.0).expect("warm drain tick"));
    let probes = [
        (NvSizeConstraints::loose(320.0, 240.0), NV_MEASURE_FLAG_DRY_RUN),
        (
            NvSizeConstraints {
                min_w: 160.0,
                min_h: 90.0,
                max_w: 160.0,
                max_h: 90.0,
            },
            NV_MEASURE_FLAG_DRY_RUN,
        ),
        (
            NvSizeConstraints {
                min_w: 120.0,
                min_h: 40.0,
                max_w: 280.0,
                max_h: 160.0,
            },
            NV_MEASURE_FLAG_DRY_RUN,
        ),
        (NvSizeConstraints::loose(400.0, 300.0), NV_MEASURE_FLAG_DRY_RUN),
        (
            NvSizeConstraints {
                min_w: 100.0,
                min_h: 40.0,
                max_w: 100.0,
                max_h: 40.0,
            },
            NV_MEASURE_FLAG_DRY_RUN | NV_MEASURE_FLAG_IDEAL,
        ),
    ];
    for &(c, flags) in &probes {
        let warm_m = rt.measure_surface(c, flags).expect("warm measure");
        assert!(warm_m.width > 0.0 && warm_m.height > 0.0);
    }

    // 1. Cycling multiple distinct constraints + `IDEAL` MUST perform 0 heap allocations AND keep
    //    distinct dimensions intact without clobbering committed clean-frame state.
    let (_, measure_allocs) = count_allocs(|| {
        for i in 0..40 {
            let (c, flags) = probes[i % probes.len()];
            let m = rt
                .measure_surface(c, flags)
                .expect("steady-state varying measure_surface");
            if (flags & NV_MEASURE_FLAG_IDEAL) != 0 {
                assert!(m.width >= 200.0 && m.height >= 80.0);
            } else if c.min_w == 160.0 && c.max_w == 160.0 {
                assert_eq!((m.width, m.height), (160.0, 90.0));
            }
            black_box(m);
        }
    });
    assert_eq!(
        measure_allocs, 0,
        "warm measure_surface cycling varying constraints + IDEAL must perform 0 heap allocations"
    );

    // 2. Idle `RuntimeHostRouter::drain_into_app` + steady-state `tick()` MUST perform 0 allocs.
    let (_, idle_tick_allocs) = count_allocs(|| {
        for _ in 0..32 {
            assert!(!rt.tick(1.0 / 60.0).expect("steady-state idle tick"));
        }
    });
    assert_eq!(
        idle_tick_allocs, 0,
        "idle RuntimeHostRouter::drain_into_app + steady-state tick() must perform 0 allocs"
    );

    // 3. `SERVICE_WINDOW::METHOD_WINDOW_REQUEST_FRAME` routed through `RuntimeHostRouter` = 0 allocs.
    let cb = app_host_slot.lock().expect("slot lock").expect("bound host callbacks");
    let invoke = cb.invoke.expect("invoke fn");
    let (_, req_frame_allocs) = count_allocs(|| {
        let mut out_len = 0usize;
        for i in 1..=32u64 {
            // SAFETY: Bound host callbacks outlive `rt` while app stays attached.
            let rc = unsafe {
                invoke(
                    cb.host_ctx,
                    SERVICE_WINDOW,
                    METHOD_WINDOW_REQUEST_FRAME,
                    i,
                    NvBufferSlice::EMPTY,
                    std::ptr::null_mut(),
                    0,
                    &mut out_len,
                )
            };
            assert_eq!(rc, NvHostStatus::Ok.as_i32());
        }
    });
    assert_eq!(
        req_frame_allocs, 0,
        "SERVICE_WINDOW::METHOD_WINDOW_REQUEST_FRAME must perform 0 heap allocations"
    );
}

#[test]
fn tick_ex_deadline_active_and_slot_waker_zero_alloc() {
    use nv_runtime::{FrameTickHook, TickDemand, TickPriority};

    struct FutureDeadlineHook;
    impl FrameTickHook for FutureDeadlineHook {
        fn demand(&self) -> TickDemand {
            TickDemand::AfterMs(60_000)
        }
        fn tick(
            &mut self,
            _tx: &mut nativeview_store::Transaction<'_>,
            _dt_s: f32,
            _now_ms: u64,
        ) -> TickDemand {
            TickDemand::AfterMs(60_000)
        }
    }
    let mut deadline_rt = RuntimeBuilder::new()
        .viewport(Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 })
        .tick_hook_with_priority(TickPriority::TIMER, Box::new(FutureDeadlineHook))
        .build();
    let _ = deadline_rt.tick_ex(1.0 / 60.0, 1_000).expect("warm deadline");
    let (_, deadline_allocs) = count_allocs(|| {
        for i in 0u64..16 {
            let out = deadline_rt.tick_ex(1.0 / 60.0, 1_000 + i * 16).expect("deadline tick");
            assert!(!out.changed);
            assert!(matches!(out.demand, TickDemand::AfterMs(_)));
        }
    });
    assert_eq!(deadline_allocs, 0, "future-deadline tick_ex must allocate 0 bytes");

    struct ActiveOpacityHook {
        target: NodeId,
        step: u32,
    }
    impl FrameTickHook for ActiveOpacityHook {
        fn demand(&self) -> TickDemand {
            TickDemand::NextFrame
        }
        fn tick(
            &mut self,
            tx: &mut nativeview_store::Transaction<'_>,
            _dt_s: f32,
            _now_ms: u64,
        ) -> TickDemand {
            self.step = self.step.wrapping_add(1);
            let op = if self.step.is_multiple_of(2) { 0.4 } else { 0.9 };
            tx.edit::<Visual>(self.target).opacity(op);
            TickDemand::NextFrame
        }
    }
    let (_, _, active_init) = build_sample_nv02_frame();
    let mut active_rt = RuntimeBuilder::new()
        .viewport(Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 })
        .build();
    active_rt.submit_nv02(&active_init).expect("active init");
    let active_target = {
        let g = active_rt.acquire_scene().expect("scene");
        assert!(g.view().node_capacity > 2);
        NodeId::from_raw(2).expect("node 2")
    };
    let _ = active_rt
        .add_tick_hook_with_priority(
            TickPriority::MOTION,
            Box::new(ActiveOpacityHook { target: active_target, step: 0 }),
        )
        .expect("add active hook");
    let _ = active_rt.tick_ex(1.0 / 60.0, 1_000).expect("warm active");
    let _ = active_rt.tick_ex(1.0 / 60.0, 1_016).expect("warm active 2");
    let mut active_now = 2_000u64;
    let (_, active_allocs) = count_allocs(|| {
        for _ in 0..16 {
            active_now += 16;
            let out = active_rt.tick_ex(1.0 / 60.0, active_now).expect("active tick_ex");
            assert!(out.changed && out.demand == TickDemand::NextFrame);
        }
    });
    assert_eq!(active_allocs, 0, "active tick_ex must allocate 0 bytes");

    struct WakeOnceHook;
    impl FrameTickHook for WakeOnceHook {
        fn demand(&self) -> TickDemand {
            TickDemand::Idle
        }
        fn tick(
            &mut self,
            _tx: &mut nativeview_store::Transaction<'_>,
            _dt_s: f32,
            _now_ms: u64,
        ) -> TickDemand {
            TickDemand::Idle
        }
    }
    let mut wake_rt = RuntimeBuilder::new()
        .viewport(Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 })
        .build();
    let (_id, slot_waker) = wake_rt.add_tick_hook(Box::new(WakeOnceHook)).expect("add wake hook");
    let _ = wake_rt.tick_ex(1.0 / 60.0, 100).expect("warm wake");
    let (_, waker_allocs) = count_allocs(|| {
        for i in 0u64..16 {
            slot_waker.wake();
            let out = wake_rt.tick_ex(1.0 / 60.0, 200 + i * 16).expect("woken tick_ex");
            assert_eq!(out.demand, TickDemand::Idle);
        }
    });
    assert_eq!(waker_allocs, 0, "SlotWaker::wake -> tick_ex must allocate 0 bytes");
}

#[test]
fn touch_scroll_and_long_press_tick_ex_are_zero_alloc() {
    use nativeview_abi::{
        DurationMs, EventBatchBuf, EventFlags, EventSet, NvGestureSettings, ScrollEvent,
        TimestampUs, NV_POINTER_TYPE_TOUCH,
    };
    use nativeview_layout::PointerOutcomeFlags as O;
    use nativeview_tables::tables::{FlexDirection, ScrollAxes};

    // Positive probe so running this single test still proves `CountingAlloc` is active.
    let (_, probe) = count_allocs(|| black_box(Vec::<u8>::with_capacity(64)));
    assert!(probe >= 1, "CountingAlloc must observe allocations on this thread");

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let list = tx.create();
        let item = tx.create();
        let listens = [
            InteractionEvent::PointerDown,
            InteractionEvent::PointerUp,
            InteractionEvent::PointerCancel,
            InteractionEvent::LostPointerCapture,
            InteractionEvent::Press,
            InteractionEvent::ContextMenu,
        ]
        .into_iter()
        .fold(EventSet::default(), EventSet::with);
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(400.0)).height(Length::points(300.0));
        tx.edit::<Layout>(list)
            .width(Length::points(400.0))
            .height(Length::points(300.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(list)
            .axes(ScrollAxes::Vertical)
            .listeners(EventSet::default().with(ScrollEvent::Scroll));
        tx.edit::<Layout>(item).width(Length::points(400.0)).height(Length::points(2_000.0)).flex_shrink(0.0);
        tx.edit::<Interaction>(item).listeners(listens);
        tx.set_children(list, &[item]);
        tx.set_children(NodeId::ROOT, &[list]);
        tx.commit_into(&mut changes);
    }

    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 })
        .app(Box::new(DirectTestApp { store, changes, dirty: true }))
        .build();
    rt.set_gesture_settings(Some(NvGestureSettings {
        long_press_ms: DurationMs(400),
        ..NvGestureSettings::default()
    }))
    .expect("set_gesture_settings");
    let _ = rt.tick_ex(0.016, 1_000).expect("initial layout tick");

    let mut scratch = EventBatchBuf::with_capacity(8, 0);
    let mut send_touch = |rt: &mut SurfaceRuntime, kind: InteractionEvent, ms: u64, y: f32| {
        scratch.clear();
        scratch.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(ms * 1_000), event: kind, x: 100.0, y, pointer_id: 1, buttons: u16::from(kind != InteractionEvent::PointerUp), pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY });
        rt.dispatch_events_with_outcome(scratch.as_validated()).expect("dispatch")
    };

    // Warm one full touch-scroll drag + one long-press tick_ex cycle so internal buffers prime.
    let _ = send_touch(&mut rt, InteractionEvent::PointerDown, 1_000, 200.0);
    let _ = send_touch(&mut rt, InteractionEvent::PointerMove, 1_016, 150.0);
    let _ = send_touch(&mut rt, InteractionEvent::PointerUp, 1_032, 150.0);
    let _ = rt.tick_ex(0.016, 1_050).expect("warm scroll tick");
    let _ = send_touch(&mut rt, InteractionEvent::PointerDown, 2_000, 200.0);
    let _ = rt.tick_ex(0.016, 2_016).expect("warm arm");
    let _ = rt.tick_ex(0.016, 2_416).expect("warm fire");
    let _ = send_touch(&mut rt, InteractionEvent::PointerUp, 2_432, 200.0);

    // 1. Steady-state touch-scroll drag + publish ticks: 0 heap allocations.
    let (_, scroll_allocs) = count_allocs(|| {
        let mut t = 3_000u64;
        for _ in 0..8 {
            let down = send_touch(&mut rt, InteractionEvent::PointerDown, t, 200.0);
            assert!(down.pointer.contains(O::TARGETED));
            let m1 = send_touch(&mut rt, InteractionEvent::PointerMove, t + 16, 160.0);
            assert!(m1.pointer.contains(O::CONSUMED));
            let m2 = send_touch(&mut rt, InteractionEvent::PointerMove, t + 32, 120.0);
            assert!(m2.pointer.contains(O::CONSUMED));
            let up = send_touch(&mut rt, InteractionEvent::PointerUp, t + 48, 120.0);
            assert!(up.pointer.contains(O::CONSUMED));
            let _ = rt.tick_ex(0.016, t + 64).expect("scroll tick");
            t += 500;
        }
    });
    assert_eq!(scroll_allocs, 0, "steady-state touch-scroll drag must perform 0 heap allocations");

    // 2. Steady-state long-press arm, wait, and fire through `tick_ex`: 0 heap allocations.
    let (_, lp_allocs) = count_allocs(|| {
        let mut t = 10_000u64;
        for _ in 0..8 {
            let down = send_touch(&mut rt, InteractionEvent::PointerDown, t, 200.0);
            assert!(down.gesture_pending);
            let armed = rt.tick_ex(0.016, t + 16).expect("arm tick_ex");
            assert_eq!(armed.demand, TickDemand::AfterMs(400));
            let waiting = rt.tick_ex(0.016, t + 200).expect("wait tick_ex");
            assert_eq!(waiting.demand, TickDemand::AfterMs(216));
            let fired = rt.tick_ex(0.016, t + 416).expect("fire tick_ex");
            assert_eq!(fired.demand, TickDemand::Idle);
            let _ = send_touch(&mut rt, InteractionEvent::PointerUp, t + 432, 200.0);
            t += 1_000;
        }
    });
    assert_eq!(lp_allocs, 0, "steady-state long-press arm/fire tick_ex must perform 0 heap allocations");
}

#[test]
fn host_invoke_async_cancel_and_event_observer_are_zero_alloc() {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use nativeview_abi::{
        HostRequestId, NvHostStatus, NvOwnedBuf, NvSharedBytes, NV_EVENT_WINDOW_KEYBOARD_INSETS,
        SERVICE_WINDOW,
    };
    use nativeview_host_services::{
        CompletionSink, HandlerReply, HostServiceHandler, HostServiceRegistry, ResponseBuf,
        ServiceError,
    };

    const SVC: u32 = 0x5200;
    struct Echo;
    impl HostServiceHandler for Echo {
        fn service_id(&self) -> u32 {
            SVC
        }
        fn handle(
            &self,
            method_id: u32,
            _request_id: u64,
            request: &[u8],
            _sink: &CompletionSink,
        ) -> Result<HandlerReply, ServiceError> {
            match method_id {
                1 => Ok(HandlerReply::ready(ResponseBuf::from_slice_or_vec(request))),
                2 => Ok(HandlerReply::Pending),
                _ => Err(ServiceError::Unsupported),
            }
        }
    }

    unsafe extern "C" fn on_done(
        ctx: *mut c_void,
        _req_id: HostRequestId,
        _status: i32,
        payload: NvOwnedBuf,
    ) {
        // SAFETY: Completion callback owns `payload` and releases it immediately.
        unsafe { payload.release_now() };
        // SAFETY: `ctx` points to a live `AtomicUsize` on the test stack.
        let count = unsafe { &*(ctx.cast::<AtomicUsize>()) };
        count.fetch_add(1, Ordering::Relaxed);
    }

    unsafe extern "C" fn on_event(
        ctx: *mut c_void,
        _svc: HostServiceId,
        _ev: u32,
        _flags: u32,
        payload: NvOwnedBuf,
    ) {
        // SAFETY: Event callback owns `payload` and releases it immediately.
        unsafe { payload.release_now() };
        // SAFETY: `ctx` points to a live `AtomicUsize` on the test stack.
        let count = unsafe { &*(ctx.cast::<AtomicUsize>()) };
        count.fetch_add(1, Ordering::Relaxed);
    }

    let (_, probe) = count_allocs(|| black_box(Vec::<u8>::with_capacity(64)));
    assert!(probe >= 1, "CountingAlloc positive probe must observe >= 1 allocation");

    let event_hub = Arc::new(nv_runtime::DirectEventHub::new());
    let mut rt = RuntimeBuilder::new()
        .headless(true)
        .direct_event_hub(Arc::clone(&event_hub))
        .build();
    let reg: Arc<dyn nativeview_host_services::HostServiceProvider> =
        Arc::new(HostServiceRegistry::new().with_handler(Echo));
    rt.set_host_provider(Some(Arc::clone(&reg))).expect("set provider");

    let done_count = AtomicUsize::new(0);
    let done_ptr = (&done_count as *const AtomicUsize).cast_mut().cast::<c_void>();
    let ev_count = AtomicUsize::new(0);
    let ev_ptr = (&ev_count as *const AtomicUsize).cast_mut().cast::<c_void>();
    rt.set_host_event_callback(Some(on_event), ev_ptr)
        .expect("set event cb");

    let req = b"zero-alloc-msg";
    let mut out = [0u8; 64];
    let mut out_len = 0usize;
    let mut req_id = HostRequestId(0);
    let kb_payload = [0u8; 8];

    // Warm once so locks/TLS are primed.
    // SAFETY: Stack buffers and pointers remain valid for this synchronous call.
    let rc = unsafe {
        rt.invoke_host_service(
            1,
            HostServiceId(SVC),
            1,
            NvBufferSlice::from_slice(req),
            out.as_mut_ptr(),
            out.len(),
            &mut out_len,
            std::ptr::null_mut(),
            None,
            std::ptr::null_mut(),
        )
    };
    assert_eq!(rc, NvHostStatus::Ok.as_i32());
    rt.push_host_event(
        HostServiceId(SERVICE_WINDOW),
        NV_EVENT_WINDOW_KEYBOARD_INSETS,
        &kb_payload,
    )
    .expect("warm push");

    // 1. Steady-state sync invoke: 0 allocations.
    let (_, sync_allocs) = count_allocs(|| {
        for _ in 0..64 {
            // SAFETY: Stack buffers and pointers remain valid for this synchronous call.
            let rc = unsafe {
                rt.invoke_host_service(
                    1,
                    HostServiceId(SVC),
                    1,
                    NvBufferSlice::from_slice(req),
                    out.as_mut_ptr(),
                    out.len(),
                    &mut out_len,
                    std::ptr::null_mut(),
                    None,
                    std::ptr::null_mut(),
                )
            };
            assert_eq!(rc, NvHostStatus::Ok.as_i32());
            assert_eq!(out_len, req.len());
        }
    });
    assert_eq!(sync_allocs, 0, "steady-state host_invoke sync must perform 0 heap allocations");

    // 2. Steady-state async invoke + completion + cancel: 0 allocations.
    let (_, async_allocs) = count_allocs(|| {
        for _ in 0..32 {
            // SAFETY: `done_ptr` and stack buffers outlive this request's completion.
            let rc = unsafe {
                rt.invoke_host_service(
                    7,
                    HostServiceId(SVC),
                    2,
                    NvBufferSlice::EMPTY,
                    out.as_mut_ptr(),
                    out.len(),
                    &mut out_len,
                    &mut req_id,
                    Some(on_done),
                    done_ptr,
                )
            };
            assert_eq!(rc, NvHostStatus::Pending.as_i32());
            assert!(rt
                .complete_host_request(req_id, NvHostStatus::Ok, req)
                .expect("complete"));

            // SAFETY: `done_ptr` and stack buffers outlive this request until cancelled below.
            let rc = unsafe {
                rt.invoke_host_service(
                    7,
                    HostServiceId(SVC),
                    2,
                    NvBufferSlice::EMPTY,
                    out.as_mut_ptr(),
                    out.len(),
                    &mut out_len,
                    &mut req_id,
                    Some(on_done),
                    done_ptr,
                )
            };
            assert_eq!(rc, NvHostStatus::Pending.as_i32());
            assert_eq!(rt.cancel_host_request(7, req_id), 1);
        }
    });
    assert_eq!(
        async_allocs, 0,
        "steady-state host_invoke async complete/cancel must perform 0 heap allocations"
    );
    assert_eq!(done_count.load(Ordering::Relaxed), 64);

    // 3. Steady-state event observer dispatch on latched event: 0 allocations.
    let before = ev_count.load(Ordering::Relaxed);
    let (_, ev_allocs) = count_allocs(|| {
        for _ in 0..64 {
            rt.push_host_event(
                HostServiceId(SERVICE_WINDOW),
                NV_EVENT_WINDOW_KEYBOARD_INSETS,
                &kb_payload,
            )
            .expect("push");
        }
    });
    assert_eq!(ev_allocs, 0, "steady-state host event observer must perform 0 heap allocations");
    assert_eq!(ev_count.load(Ordering::Relaxed) - before, 64);

    // 4. Steady-state DirectWireBridge sync fallback: 0 heap allocations.
    const SVC_DIRECT_ZA: u32 = 0x6101;
    const SCHEMA_ZA: u64 = 0x6101_0000_0001;
    static ZA_OPS: nativeview_abi::DirectOpsHeader = nativeview_abi::DirectOpsHeader {
        abi_version: nativeview_abi::NV_DIRECT_ABI_VERSION,
        struct_size: std::mem::size_of::<nativeview_abi::DirectOpsHeader>() as u32,
        interface_id: nativeview_abi::InterfaceId(SVC_DIRECT_ZA),
        reserved: 0,
        schema_hash: SCHEMA_ZA,
    };
    unsafe extern "C" fn za_bridge(
        _: *const c_void,
        _: nativeview_abi::SurfaceToken,
        request_id: u64,
        _: u32,
        req_ptr: *const u8,
        req_len: usize,
        on_done: nativeview_abi::NvAsyncBytesDone,
        done_ctx: *mut c_void,
    ) -> i32 {
        // SAFETY: `on_done` and `done_ctx` are valid for this synchronous bridge reply.
        unsafe {
            on_done(
                done_ctx,
                request_id,
                nativeview_abi::NvModStatus::Ok.as_i32(),
                req_ptr,
                req_len,
            );
        }
        nativeview_abi::NvModStatus::Ok.as_i32()
    }
    let iface = nativeview_abi::InterfaceId(SVC_DIRECT_ZA);
    // SAFETY: `ZA_OPS` is a `'static` valid `DirectOpsHeader` unregistered below.
    unsafe {
        assert_eq!(
            nativeview_abi::DirectHostRegistry::global().register(
                iface,
                SCHEMA_ZA,
                (&raw const ZA_OPS).cast(),
                std::mem::size_of::<nativeview_abi::DirectOpsHeader>(),
            ),
            nativeview_abi::NvModStatus::Ok
        );
        nativeview_abi::DirectWireBridgeRegistry::global()
            .register_wire_bridge(iface, SCHEMA_ZA, za_bridge);
    }
    rt.set_host_callbacks(None).expect("clear callbacks");
    // Warm DirectWireBridge lookup path once.
    // SAFETY: Stack buffers and pointers remain valid for this synchronous bridge call.
    let rc_warm = unsafe {
        rt.invoke_host_service(
            7,
            HostServiceId(SVC_DIRECT_ZA),
            1,
            NvBufferSlice::from_slice(req),
            out.as_mut_ptr(),
            out.len(),
            &mut out_len,
            &mut req_id,
            None,
            std::ptr::null_mut(),
        )
    };
    assert_eq!(rc_warm, NvHostStatus::Ok.as_i32());
    let (_, bridge_allocs) = count_allocs(|| {
        for _ in 0..64 {
            // SAFETY: Stack buffers and pointers remain valid for this synchronous bridge call.
            let rc = unsafe {
                rt.invoke_host_service(
                    7,
                    HostServiceId(SVC_DIRECT_ZA),
                    1,
                    NvBufferSlice::from_slice(req),
                    out.as_mut_ptr(),
                    out.len(),
                    &mut out_len,
                    &mut req_id,
                    None,
                    std::ptr::null_mut(),
                )
            };
            assert_eq!(rc, NvHostStatus::Ok.as_i32());
            assert_eq!(out_len, req.len());
        }
    });
    assert_eq!(
        bridge_allocs, 0,
        "steady-state DirectWireBridge sync invoke must perform 0 heap allocations"
    );
    assert!(nativeview_abi::DirectHostRegistry::global().unregister_and_wait(
        iface,
        SCHEMA_ZA,
        (&raw const ZA_OPS).cast(),
    ));

    // 5. Steady-state zero-alloc ownership transfer (NvSharedBytes -> NvOwnedBuf) across
    //    complete_host_request_owned, DirectEventHub::emit_shared, and owned trampolines.
    rt.set_host_provider(Some(reg)).expect("restore provider");
    let shared_reply = NvSharedBytes::from_slice(&[0xABu8; 256]);
    let shared_ev = NvSharedBytes::from_slice(&[0xCDu8; 256]);
    let mut owned_done_ctx = nv_runtime::c_api::NvOwnedCompleteCtx {
        inner_cb: Some(on_done),
        inner_ctx: done_ptr,
    };
    let mut owned_ev_ctx = nv_runtime::c_api::NvOwnedEventCtx {
        inner_cb: Some(on_event),
        inner_ctx: ev_ptr,
    };
    rt.set_host_event_callback(
        Some(nv_runtime::c_api::nv_runtime_owned_event_trampoline),
        (&mut owned_ev_ctx as *mut nv_runtime::c_api::NvOwnedEventCtx).cast(),
    )
    .expect("set owned event cb");
    // Warm DirectEventHub once.
    let _ = event_hub.emit_shared(
        nativeview_abi::SurfaceToken::NULL,
        HostServiceId(0x6199),
        1,
        0,
        shared_ev.clone(),
    );
    let (_, owned_xfer_allocs) = count_allocs(|| {
        for _ in 0..32 {
            // SAFETY: `owned_done_ctx` and stack buffers outlive the async completion below.
            let rc = unsafe {
                rt.invoke_host_service(
                    7,
                    HostServiceId(SVC),
                    2,
                    NvBufferSlice::EMPTY,
                    out.as_mut_ptr(),
                    out.len(),
                    &mut out_len,
                    &mut req_id,
                    Some(nv_runtime::c_api::nv_runtime_owned_complete_trampoline),
                    (&mut owned_done_ctx as *mut nv_runtime::c_api::NvOwnedCompleteCtx).cast(),
                )
            };
            assert_eq!(rc, NvHostStatus::Pending.as_i32());
            assert!(rt
                .complete_host_request_owned(req_id, NvHostStatus::Ok, shared_reply.to_owned_buf())
                .expect("complete owned"));
            let _ = event_hub.emit_shared(
                nativeview_abi::SurfaceToken::NULL,
                HostServiceId(0x6199),
                1,
                0,
                shared_ev.clone(),
            );
        }
    });
    assert_eq!(
        owned_xfer_allocs, 0,
        "owned-buffer transfer through completion + DirectEventHub + owned trampolines must allocate 0 bytes"
    );

    rt.set_host_event_callback(None, std::ptr::null_mut())
        .expect("clear event cb");
}
