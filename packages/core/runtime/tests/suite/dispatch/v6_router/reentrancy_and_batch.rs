use super::*;

#[test]
fn host_router_reentrant_set_callbacks_and_provider_no_deadlock() {
    struct ReentrantCtx {
        rt_ptr: *const SurfaceRuntime,
        reentered: AtomicBool,
    }
    // SAFETY: Accessed strictly on owner thread during this test.
    unsafe impl Send for ReentrantCtx {}
    // SAFETY: Accessed strictly on owner thread during this test.
    unsafe impl Sync for ReentrantCtx {}

    unsafe extern "C" fn reentrant_invoke(
        ctx: *mut c_void,
        _service_id: u32,
        _method_id: u32,
        _host_req_id: u64,
        _request: NvBufferSlice,
        _out_buf: *mut u8,
        _out_cap: usize,
        out_len: *mut usize,
    ) -> i32 {
        if !out_len.is_null() {
            // SAFETY: Valid writable pointer.
            unsafe { *out_len = 0 };
        }
        // SAFETY: `ctx` points to live `ReentrantCtx` on owner thread.
        let rctx = unsafe { &*ctx.cast::<ReentrantCtx>() };
        // SAFETY: `rt_ptr` points to live `SurfaceRuntime` on owner thread.
        let rt = unsafe { &*rctx.rt_ptr };
        // Re-entrantly clear callbacks & install a provider from INSIDE the C callback!
        rt.host_router().set_callbacks(None);
        rt.host_router().set_provider(Some(Arc::new(MockProvider::new())));
        rctx.reentered.store(true, Ordering::Release);
        NvHostStatus::Ok.as_i32()
    }

    let slot = Arc::new(Mutex::new(None));
    let mut rt = RuntimeBuilder::new()
        .app(Box::new(SharedCallbackApp::new(Arc::clone(&slot))))
        .build();
    let rctx = Box::new(ReentrantCtx {
        rt_ptr: &rt,
        reentered: AtomicBool::new(false),
    });
    rt.set_host_callbacks(Some(NvHostCallbacks {
        host_ctx: (&*rctx as *const ReentrantCtx).cast_mut().cast(),
        invoke: Some(reentrant_invoke),
        channel_publish: None,
    }))
    .expect("set callbacks");

    let cb = slot.lock().expect("slot lock").expect("bound callbacks");
    let mut out_len = 0usize;
    // SAFETY: Valid bound callbacks on owner thread.
    let rc = unsafe {
        (cb.invoke.expect("invoke"))(
            cb.host_ctx,
            0x3003,
            1,
            1,
            NvBufferSlice::EMPTY,
            std::ptr::null_mut(),
            0,
            &mut out_len,
        )
    };
    assert_eq!(rc, NvHostStatus::Ok.as_i32());
    assert!(rctx.reentered.load(Ordering::Acquire));

    // Also test re-entrant `set_provider(None)` from INSIDE `HostServiceProvider::invoke_raw_with_id`.
    let provider_reentered = Arc::new(AtomicBool::new(false));
    let pr_flag = Arc::clone(&provider_reentered);
    let router_addr = (rt.host_router() as *const nv_runtime::RuntimeHostRouter) as usize;
    let mut p = MockProvider::new();
    p.reentrant_on_method = Some((
        1,
        Arc::new(move || {
            // SAFETY: `rt` outlives this synchronous call on the owner thread.
            let router = unsafe { &*(router_addr as *const nv_runtime::RuntimeHostRouter) };
            router.set_provider(None);
            pr_flag.store(true, Ordering::Release);
        }),
    ));
    rt.set_host_provider(Some(Arc::new(p))).expect("set provider");
    // SAFETY: Valid bound callbacks on owner thread.
    let rc2 = unsafe {
        (cb.invoke.expect("invoke"))(
            cb.host_ctx,
            0x3003,
            1,
            2,
            NvBufferSlice::EMPTY,
            std::ptr::null_mut(),
            0,
            &mut out_len,
        )
    };
    assert_eq!(rc2, NvHostStatus::Ok.as_i32());
    assert!(provider_reentered.load(Ordering::Acquire));
}

#[test]
fn wake_deferral_proves_scene_acquire_succeeds_inside_wake_callback() {
    struct WakeProbe {
        api: NvRuntimeApi,
        handle: NvRuntimeHandle,
        wakes: AtomicUsize,
        busy_hits: AtomicUsize,
    }
    // SAFETY: `handle` is only probed via `scene_acquire`/`scene_release` on owner thread here.
    unsafe impl Send for WakeProbe {}
    // SAFETY: `handle` is only probed via `scene_acquire`/`scene_release` on owner thread here.
    unsafe impl Sync for WakeProbe {}

    unsafe extern "C" fn probing_wake(ctx: *mut c_void) {
        // SAFETY: `ctx` points to live `WakeProbe`.
        let p = unsafe { &*ctx.cast::<WakeProbe>() };
        p.wakes.fetch_add(1, Ordering::AcqRel);
        let mut view = NvSceneView::default();
        // SAFETY: Valid runtime handle; wake MUST run OUTSIDE `with_write` so `scene_acquire` returns OK!
        let rc = unsafe { (p.api.scene_acquire)(p.handle, &mut view) };
        if rc == NvRuntimeStatus::Busy as i32 {
            p.busy_hits.fetch_add(1, Ordering::AcqRel);
        } else if rc == OK {
            // SAFETY: Balanced with `scene_acquire`.
            unsafe {
                let _ = (p.api.scene_release)(p.handle);
            }
        }
    }

    let api = get_api();
    let cfg = NvRuntimeConfig {
        surface_id: 1,
        width: 300.0,
        height: 200.0,
        scale_factor: 1.0,
        flags: 0,
        _reserved: 0,
    };
    // SAFETY: Valid stack config.
    let h = unsafe { (api.create)(&cfg) };
    assert!(!h.is_null());
    let probe = Box::new(WakeProbe {
        api,
        handle: h,
        wakes: AtomicUsize::new(0),
        busy_hits: AtomicUsize::new(0),
    });
    let probe_ptr = (&*probe as *const WakeProbe).cast_mut().cast::<c_void>();

    // SAFETY: Owner thread, `probe` outlives `(api.destroy)(h)`.
    unsafe {
        assert_eq!((api.set_wake_callback)(h, Some(probing_wake), probe_ptr), OK);
        let rt = &mut *(h.cast::<SurfaceRuntime>());
        let slot = Arc::new(Mutex::new(None));
        let mut app = SharedCallbackApp::new(Arc::clone(&slot));
        let on_render = Arc::clone(&app.request_frame_on_render);
        let on_event = Arc::clone(&app.request_frame_on_event);
        app.request_frame_on_bind.store(true, Ordering::Release);
        let h_addr = h as usize;
        app.on_host_events = Some(Arc::new(move || {
            // Synchronous push inside `dispatch_host_events` MUST defer wake until `with_write` drops!
            let _ = (api.push_host_event)(
                h_addr as NvRuntimeHandle,
                HostServiceId(0x4001),
                9,
                NvBufferSlice::from_slice(b"nested"),
            );
        }));

        // 1. Wake from `bind_host` during `attach_app`.
        rt.attach_app(Box::new(app)).expect("attach");
        assert!(probe.wakes.load(Ordering::Acquire) >= 1);
        assert_eq!(probe.busy_hits.load(Ordering::Acquire), 0);

        // 2. Wake from `render_frame` during `tick`.
        on_render.store(true, Ordering::Release);
        let mut changed = 0u32;
        assert_eq!((api.tick)(h, 1.0 / 60.0, &mut changed), OK);
        assert!(probe.wakes.load(Ordering::Acquire) >= 2);
        assert_eq!(probe.busy_hits.load(Ordering::Acquire), 0);

        // Consume Step 2's pending wake so Step 3's wake does not coalesce into it.
        assert_eq!((api.tick)(h, 1.0 / 60.0, &mut changed), OK);
        let before_dispatch_wakes = probe.wakes.load(Ordering::Acquire);

        // 3. Wake from `dispatch_events`.
        on_event.store(true, Ordering::Release);
        let mut ev = EventBatchBuf::new();
        ev.push_custom(SurfaceId::ROOT, NodeId::ROOT, TimestampUs(1), "ping", b"x");
        assert_eq!((api.dispatch_events)(h, ev.as_raw_batch(), &mut changed), OK);
        assert!(probe.wakes.load(Ordering::Acquire) > before_dispatch_wakes);
        assert_eq!(probe.busy_hits.load(Ordering::Acquire), 0);

        // 4. Wake from synchronous `push_host_event` inside `dispatch_host_events` during `tick`.
        assert_eq!(
            (api.push_host_event)(h, HostServiceId(0x4001), 1, NvBufferSlice::from_slice(b"go")),
            OK
        );
        let before_wakes = probe.wakes.load(Ordering::Acquire);
        assert_eq!((api.tick)(h, 1.0 / 60.0, &mut changed), OK);
        assert!(probe.wakes.load(Ordering::Acquire) > before_wakes);
        assert_eq!(
            probe.busy_hits.load(Ordering::Acquire),
            0,
            "deferred wake callbacks MUST NEVER observe SceneBusy"
        );

        assert_eq!((api.set_wake_callback)(h, None, std::ptr::null_mut()), OK);
        (api.destroy)(h);
    }
}

#[cfg(feature = "wire")]
#[test]
fn attach_app_replacing_pair_preserves_bind_host_request_frame_wake() {
    let mut rt = RuntimeBuilder::new().build();
    let wakes = Arc::new(AtomicUsize::new(0));
    let w = Arc::clone(&wakes);
    rt.set_wake_callback(Arc::new(move || {
        w.fetch_add(1, Ordering::AcqRel);
    }));
    rt.pair_connect("ws://127.0.0.1:9/nativeview-wire", "tok")
        .expect("pair_connect");

    let slot = Arc::new(Mutex::new(None));
    let app = SharedCallbackApp::new(Arc::clone(&slot));
    app.request_frame_on_bind.store(true, Ordering::Release);
    let before = wakes.load(Ordering::Acquire);
    rt.attach_app(Box::new(app)).expect("attach over pair");
    assert!(
        rt.wake_bridge().is_pending(),
        "METHOD_WINDOW_REQUEST_FRAME emitted in bind_host must survive old_pair shutdown"
    );
    assert!(
        wakes.load(Ordering::Acquire) > before,
        "host wake callback must fire for bind_host request_frame after replacing pair"
    );
}

#[test]
fn host_router_provider_and_callbacks_single_shot_buffer_too_small_panic_and_channel_publish() {
    let slot = Arc::new(Mutex::new(None));
    let app = SharedCallbackApp::new(Arc::clone(&slot));
    let batches = Arc::clone(&app.received_batches);
    let mut rt = RuntimeBuilder::new().app(Box::new(app)).build();

    let cb = slot.lock().expect("slot lock").expect("bound callbacks");
    let invoke = cb.invoke.expect("invoke");
    let channel_publish = cb.channel_publish.expect("channel_publish");

    // 1. Malformed `(null, len>0)` slice rejected with `InvalidArg` on both entrypoints.
    let bad_slice = NvBufferSlice {
        ptr: std::ptr::null(),
        len: 8,
    };
    let mut out_len = 0usize;
    // SAFETY: Router validates `NvBufferSlice` before dereferencing.
    unsafe {
        assert_eq!(
            invoke(cb.host_ctx, 0x5001, 1, 1, bad_slice, std::ptr::null_mut(), 0, &mut out_len),
            NvHostStatus::InvalidArg.as_i32()
        );
        assert_eq!(
            channel_publish(cb.host_ctx, 1, 0, bad_slice),
            NvHostStatus::InvalidArg.as_i32()
        );
    }

    // 2. `HostBackend::Provider`: sync Ready, oversized BufferTooSmall single execution, async
    //    Pending, NotFound error, outbound channel_publish, and panic isolation (0 in-flight leak).
    let mut provider = MockProvider::new();
    provider.panic_method = 99;
    let provider = Arc::new(provider);
    rt.set_host_provider(Some(Arc::clone(&provider) as Arc<dyn HostServiceProvider>))
        .expect("set_host_provider");

    let mut small = [0u8; 16];
    // SAFETY: Valid buffers & active bound callbacks.
    unsafe {
        // Sync Ready
        assert_eq!(
            invoke(
                cb.host_ctx,
                0x5001,
                1,
                10,
                NvBufferSlice::from_slice(b"echo"),
                small.as_mut_ptr(),
                small.len(),
                &mut out_len,
            ),
            NvHostStatus::Ok.as_i32()
        );
        assert_eq!(&small[..out_len], b"echo");

        // Oversized response returns BufferTooSmall with exact required length (single-shot; no retry cache).
        let before_execs = provider.exec_count.load(Ordering::Acquire);
        assert_eq!(
            invoke(
                cb.host_ctx,
                0x5001,
                2,
                11,
                NvBufferSlice::from_slice(&[0xAB]),
                small.as_mut_ptr(),
                small.len(),
                &mut out_len,
            ),
            NvHostStatus::BufferTooSmall.as_i32()
        );
        assert_eq!(out_len, 8192);
        assert_eq!(provider.exec_count.load(Ordering::Acquire) - before_execs, 1);

        // Async Pending + complete_host_request + tick drain
        assert_eq!(
            invoke(
                cb.host_ctx,
                0x5001,
                3,
                12,
                NvBufferSlice::EMPTY,
                std::ptr::null_mut(),
                0,
                &mut out_len,
            ),
            NvHostStatus::Pending.as_i32()
        );
        assert_eq!(rt.host_router().in_flight_count(), 1);
        let host_id = provider.pending_ids.lock().expect("pending lock").pop().expect("host id");
        assert!(rt
            .complete_host_request(HostRequestId(host_id), NvHostStatus::Ok, b"async-provider")
            .expect("complete"));
        let _ = rt.tick(1.0 / 60.0).expect("tick");
        assert_eq!(rt.host_router().in_flight_count(), 0);
        let b = batches.lock().expect("batches lock");
        let parsed = NvHostEventBatchRef::parse(b.last().expect("batch")).expect("valid NVHB");
        let rec = parsed.iter().next().expect("record");
        assert_eq!(rec.request_id, HostRequestId(12));
        assert_eq!(rec.payload, b"async-provider");
        drop(b);

        // Error mapping
        assert_eq!(
            invoke(cb.host_ctx, 0x5001, 4, 13, NvBufferSlice::EMPTY, std::ptr::null_mut(), 0, &mut out_len),
            NvHostStatus::NotFound.as_i32()
        );

        // Outbound channel_publish (both retain=false and retain=true)
        assert_eq!(
            channel_publish(cb.host_ctx, 7, 0, NvBufferSlice::from_slice(b"c0")),
            NvHostStatus::Ok.as_i32()
        );
        assert_eq!(
            channel_publish(cb.host_ctx, 8, NV_CHANNEL_FLAG_RETAIN, NvBufferSlice::from_slice(b"c1")),
            NvHostStatus::Ok.as_i32()
        );
        assert_eq!(
            *provider.channels.lock().expect("channels lock"),
            vec![(7, false, b"c0".to_vec()), (8, true, b"c1".to_vec())]
        );

        // Panic inside Provider -> InternalError AND 0 in-flight slot leak!
        assert_eq!(
            invoke(cb.host_ctx, 0x5001, 99, 14, NvBufferSlice::EMPTY, std::ptr::null_mut(), 0, &mut out_len),
            NvHostStatus::InternalError.as_i32()
        );
        assert_eq!(
            rt.host_router().in_flight_count(),
            0,
            "panic inside Provider must release in-flight slot via InFlightGuard"
        );
    }

    // 3. `HostBackend::Callbacks` backed by real `HostCallbackBridge`: oversized response reports
    //    BufferTooSmall with exact required length (single-shot; no retry cache).
    let bridge = HostCallbackBridge::new(MockProvider::new());
    rt.set_host_callbacks(Some(bridge.callbacks()))
        .expect("set bridge callbacks");
    // SAFETY: `bridge` outlives `set_host_callbacks(None)` below.
    unsafe {
        let before_execs = bridge.provider().exec_count.load(Ordering::Acquire);
        assert_eq!(
            invoke(
                cb.host_ctx,
                0x5002,
                2,
                21,
                NvBufferSlice::from_slice(&[0xCD]),
                small.as_mut_ptr(),
                small.len(),
                &mut out_len,
            ),
            NvHostStatus::BufferTooSmall.as_i32()
        );
        assert_eq!(out_len, 8192);
        assert_eq!(bridge.provider().exec_count.load(Ordering::Acquire) - before_execs, 1);

        // Outbound channel_publish through Callbacks backend
        assert_eq!(
            channel_publish(cb.host_ctx, 33, NV_CHANNEL_FLAG_RETAIN, NvBufferSlice::from_slice(b"cb-ch")),
            NvHostStatus::Ok.as_i32()
        );
        assert_eq!(
            *bridge.provider().channels.lock().expect("channels lock"),
            vec![(33, true, b"cb-ch".to_vec())]
        );
    }

    // 4. Panic inside `HostCallbackBridge` (`Callbacks` backend) -> InternalError AND 0 in-flight
    //    slot leak!
    let mut panic_p = MockProvider::new();
    panic_p.panic_method = 99;
    let panic_bridge = HostCallbackBridge::new(panic_p);
    rt.set_host_callbacks(Some(panic_bridge.callbacks()))
        .expect("set panicking bridge callbacks");
    // SAFETY: `panic_bridge` outlives `set_host_callbacks(None)` below.
    unsafe {
        assert_eq!(
            invoke(cb.host_ctx, 0x5003, 99, 30, NvBufferSlice::EMPTY, std::ptr::null_mut(), 0, &mut out_len),
            NvHostStatus::InternalError.as_i32()
        );
    }
    assert_eq!(
        rt.host_router().in_flight_count(),
        0,
        "panic inside Callbacks backend must release in-flight slot"
    );
    rt.set_host_callbacks(None).expect("clear callbacks");
}

#[test]
fn host_router_batch_max_bytes_multi_tick_deferral() {
    let slot = Arc::new(Mutex::new(None));
    let app = SharedCallbackApp::new(Arc::clone(&slot));
    let batches = Arc::clone(&app.received_batches);
    let mut rt = RuntimeBuilder::new().app(Box::new(app)).build();

    // Push 5 × 1 MiB (= 5 MiB > 4 MiB `NV_HOST_BATCH_MAX_BYTES`) so drain splits across >= 2 ticks.
    const PAYLOAD_LEN: usize = 1024 * 1024;
    for i in 0..5u32 {
        let payload = vec![(i as u8) + 1; PAYLOAD_LEN];
        rt.push_host_event(HostServiceId(0x6001), i, &payload)
            .expect("push large event");
    }

    let _ = rt.tick(1.0 / 60.0).expect("tick 1");
    let first_count: usize = batches
        .lock()
        .expect("batches lock")
        .iter()
        .map(|b| NvHostEventBatchRef::parse(b).expect("NVHB").count() as usize)
        .sum();
    assert!(
        (1..5).contains(&first_count),
        "tick 1 must partially drain capped at NV_HOST_BATCH_MAX_BYTES, got {first_count}"
    );
    assert!(
        rt.wake_bridge().is_pending(),
        "partial drain (`more == true`) MUST schedule follow-up wake"
    );

    // Subsequent tick(s) drain remaining records completely in FIFO order.
    for _ in 0..4 {
        if !rt.wake_bridge().is_pending() {
            break;
        }
        let _ = rt.tick(1.0 / 60.0).expect("follow-up tick");
    }
    assert!(!rt.wake_bridge().is_pending(), "queue must be fully drained");

    let mut seen = Vec::new();
    for raw in batches.lock().expect("batches lock").iter() {
        let view = NvHostEventBatchRef::parse(raw).expect("valid NVHB");
        for rec in view.iter() {
            assert_eq!(rec.payload.len(), PAYLOAD_LEN);
            assert_eq!(rec.payload[0], (rec.method_or_event_or_channel as u8) + 1);
            seen.push(rec.method_or_event_or_channel);
        }
    }
    assert_eq!(seen, vec![0, 1, 2, 3, 4], "all deferred records delivered in FIFO order");
}
