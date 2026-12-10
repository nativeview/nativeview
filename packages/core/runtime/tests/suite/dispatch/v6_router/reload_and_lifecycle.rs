use super::*;

#[test]
fn host_router_cross_thread_ingress_request_frame_and_cdylib_reload_owner_tag_isolation() {
    struct HostProbe {
        wakes: AtomicUsize,
        window_invoke_hits: AtomicUsize,
        unbind_marker_hits: AtomicUsize,
        captured: Mutex<Vec<(String, u64)>>,
    }
    let probe = Arc::new(HostProbe {
        wakes: AtomicUsize::new(0),
        window_invoke_hits: AtomicUsize::new(0),
        unbind_marker_hits: AtomicUsize::new(0),
        captured: Mutex::new(Vec::new()),
    });

    unsafe extern "C" fn on_wake(ctx: *mut c_void) {
        // SAFETY: `ctx` points to `HostProbe` outliving the runtime.
        unsafe { (*ctx.cast::<HostProbe>()).wakes.fetch_add(1, Ordering::Release) };
    }
    unsafe extern "C" fn on_invoke(
        ctx: *mut c_void,
        service_id: u32,
        method_id: u32,
        host_req_id: u64,
        request: NvBufferSlice,
        _out_buf: *mut u8,
        _out_cap: usize,
        out_len: *mut usize,
    ) -> i32 {
        // SAFETY: `ctx` points to `HostProbe` outliving the runtime.
        let p = unsafe { &*ctx.cast::<HostProbe>() };
        if !out_len.is_null() {
            // SAFETY: Caller supplied writable `out_len`.
            unsafe { *out_len = 0 };
        }
        if service_id == SERVICE_WINDOW {
            p.window_invoke_hits.fetch_add(1, Ordering::Release);
            return NvHostStatus::Ok.as_i32();
        }
        if method_id == 99 {
            p.unbind_marker_hits.fetch_add(1, Ordering::Release);
            return NvHostStatus::Ok.as_i32();
        }
        // SAFETY: Valid slice for sync invoke call.
        let tag = String::from_utf8_lossy(unsafe { request.as_slice() }).into_owned();
        p.captured.lock().expect("captured lock").push((tag, host_req_id));
        NvHostStatus::Pending.as_i32()
    }

    let fx = host_fixtures();
    let dir = Scratch::new("reload");
    let module_path = dir.0.join(format!("libhost_app.{}", dylib_ext()));
    let _serial = crate::common::serialize_staged_loads();
    let api = get_api();
    let cfg = NvRuntimeConfig {
        surface_id: 1,
        width: 400.0,
        height: 300.0,
        scale_factor: 1.0,
        flags: 0,
        _reserved: 0,
    };
    // SAFETY: Stack config outlives `create`.
    let h = unsafe { (api.create)(&cfg) };
    assert!(!h.is_null());
    let probe_ptr = Arc::as_ptr(&probe).cast_mut().cast::<c_void>();

    // SAFETY: Owner thread, `probe` outlives runtime destruction.
    unsafe {
        assert_eq!((api.set_wake_callback)(h, Some(on_wake), probe_ptr), OK);
        let cbs = NvHostCallbacks {
            host_ctx: probe_ptr,
            invoke: Some(on_invoke),
            channel_publish: None,
        };
        assert_eq!((api.set_host_callbacks)(h, &cbs), OK);

        // 1. Load Gen 1 -> triggers `METHOD_WINDOW_REQUEST_FRAME` centrally (wakes host, 0 hits
        //    on host `invoke`) and starts Pending async call (`caller_req_id = 1`).
        std::fs::copy(&fx.gen1, &module_path).expect("copy gen1 cdylib");
        assert_eq!((api.load_app_module)(h, str_slice(&module_path), 0), OK);
        assert!(probe.wakes.load(Ordering::Acquire) >= 1);
        assert_eq!(probe.window_invoke_hits.load(Ordering::Acquire), 0);

        // 2. Rebuild in place to Gen 2 and reload via `load_app_module`.
        //    Gen 1's `bind_host(None)` runs BEFORE `destroy` (asserted inside cdylib `destroy`),
        //    and its deactivated binding blocks calls (0 `unbind_marker_hits`).
        std::fs::copy(&fx.gen2, &module_path).expect("copy gen2 cdylib");
        assert_eq!((api.load_app_module)(h, str_slice(&module_path), 0), OK);
        assert_eq!(probe.unbind_marker_hits.load(Ordering::Acquire), 0);

        let captured = probe.captured.lock().expect("captured lock").clone();
        assert_eq!(captured.len(), 2, "expected Gen 1 & Gen 2 Pending requests: {captured:?}");
        assert_eq!(captured[0].0, "GEN1");
        assert_eq!(captured[1].0, "GEN2");
        let gen1_req = HostRequestId(captured[0].1);
        let gen2_req = HostRequestId(captured[1].1);
        assert_ne!(gen1_req, gen2_req);

        // 3. Complete Gen 1 (stale!), complete Gen 2 (fresh!), push event, and publish channel
        //    from a BACKGROUND worker thread!
        let h_addr = h as usize;
        std::thread::spawn(move || {
            let h_bg = h_addr as NvRuntimeHandle;
            let api_bg = get_api();
            assert_eq!(
                (api_bg.complete_host_request)(
                    h_bg,
                    gen1_req,
                    NvHostStatus::Ok.as_i32(),
                    NvBufferSlice::from_slice(b"STALE-GEN1"),
                ),
                OK
            );
            assert_eq!(
                (api_bg.complete_host_request)(
                    h_bg,
                    gen2_req,
                    NvHostStatus::Ok.as_i32(),
                    NvBufferSlice::from_slice(b"FRESH-GEN2"),
                ),
                OK
            );
            assert_eq!(
                (api_bg.push_host_event)(
                    h_bg,
                    HostServiceId(0x2002),
                    9,
                    NvBufferSlice::from_slice(b"PUSH-DATA"),
                ),
                OK
            );
            assert_eq!(
                (api_bg.publish_host_channel)(
                    h_bg,
                    77,
                    NV_CHANNEL_FLAG_RETAIN,
                    NvBufferSlice::from_slice(b"CHAN-DATA"),
                ),
                OK
            );
        })
        .join()
        .expect("worker thread");

        // 4. Owner-thread tick drains canonical NVHB v1 batch into Gen 2.
        let mut changed = 0u32;
        assert_eq!((api.tick)(h, 0.016, &mut changed), OK);

        let mut snap = NvBufferSlice::EMPTY;
        assert_eq!((api.snapshot_state)(h, &mut snap), OK);
        let raw = snap.try_as_slice().unwrap_or(&[]);
        assert!(raw.starts_with(b"GEN2|"), "expected GEN2 log prefix");
        let nvhb = &raw[5..];
        assert!(
            !nvhb.windows(b"STALE-GEN1".len()).any(|w| w == b"STALE-GEN1"),
            "Gen 2 must NEVER receive Gen 1 stale response"
        );
        let view = NvHostEventBatchRef::parse(nvhb).expect("valid NVHB v1 batch");
        assert_eq!(view.count(), 3, "expected Response + Push + Channel");
        let records: Vec<_> = view.iter().collect();
        assert_eq!(records[0].request_id, HostRequestId(1));
        assert_eq!(records[0].payload, b"FRESH-GEN2");
        assert_eq!(records[1].service_id, HostServiceId(0x2002));
        assert_eq!(records[1].method_or_event_or_channel, 9);
        assert_eq!(records[1].payload, b"PUSH-DATA");
        assert_eq!(records[2].method_or_event_or_channel, 77);
        assert_eq!(records[2].payload, b"CHAN-DATA");

        (api.destroy)(h);
    }
}


#[test]
fn host_router_concurrent_invoke_vs_detach_attach_callbacks_and_destroy_zero_uaf() {
    unsafe extern "C" fn fast_invoke(
        _ctx: *mut c_void,
        _service_id: u32,
        _method_id: u32,
        _host_req_id: u64,
        _request: NvBufferSlice,
        _out_buf: *mut u8,
        _out_cap: usize,
        out_len: *mut usize,
    ) -> i32 {
        if !out_len.is_null() {
            // SAFETY: Caller supplied writable `out_len`.
            unsafe { *out_len = 0 };
        }
        NvHostStatus::Ok.as_i32()
    }
    unsafe extern "C" fn fast_publish(
        _ctx: *mut c_void,
        _channel_id: u32,
        _flags: u32,
        _payload: NvBufferSlice,
    ) -> i32 {
        NvHostStatus::Ok.as_i32()
    }

    let slot = Arc::new(Mutex::new(None));
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 300.0,
            height: 200.0,
            scale_factor: 1.0,
        })
        .app(Box::new(SharedCallbackApp::new(Arc::clone(&slot))))
        .build();
    let host_cb = NvHostCallbacks {
        host_ctx: std::ptr::null_mut(),
        invoke: Some(fast_invoke),
        channel_publish: Some(fast_publish),
    };
    rt.set_host_callbacks(Some(host_cb)).expect("set callbacks");

    // Capture a stale copy of the first binding to keep hammering even after detach & destroy!
    let initial_cb = slot.lock().expect("slot lock").expect("bound callbacks");
    let stop = Arc::new(AtomicBool::new(false));
    let start_barrier = Arc::new(Barrier::new(5));
    let provider = Arc::new(MockProvider::new());

    let mut workers = Vec::new();
    for worker_id in 0..4usize {
        let slot_w = Arc::clone(&slot);
        let stop_w = Arc::clone(&stop);
        let barrier_w = Arc::clone(&start_barrier);
        workers.push(std::thread::spawn(move || {
            barrier_w.wait();
            let mut iters = 0usize;
            while !stop_w.load(Ordering::Acquire) || iters < 250 {
                let cb = (*slot_w.lock().expect("slot lock")).unwrap_or(initial_cb);
                let mut out_buf = [0u8; 32];
                let mut out_len = 0usize;
                if let Some(inv) = cb.invoke {
                    let req = [worker_id as u8, (iters & 0xFF) as u8];
                    // SAFETY: Generational `host_ctx` token is safe to call from any thread at any
                    // point, including during/after detach & runtime destroy.
                    unsafe {
                        let _ = inv(
                            cb.host_ctx,
                            0x3001,
                            1,
                            (iters as u64) + 1,
                            NvBufferSlice::from_slice(&req),
                            out_buf.as_mut_ptr(),
                            out_buf.len(),
                            &mut out_len,
                        );
                        let _ = inv(
                            cb.host_ctx,
                            SERVICE_WINDOW,
                            METHOD_WINDOW_REQUEST_FRAME,
                            0,
                            NvBufferSlice::EMPTY,
                            std::ptr::null_mut(),
                            0,
                            &mut out_len,
                        );
                    }
                }
                if let Some(pub_fn) = cb.channel_publish {
                    // SAFETY: Generational `host_ctx` token is safe concurrently with teardown.
                    unsafe {
                        let _ = pub_fn(cb.host_ctx, 5, 0, NvBufferSlice::from_slice(b"msg"));
                    }
                }
                iters += 1;
                if iters > 20_000 {
                    break;
                }
            }
        }));
    }

    start_barrier.wait();
    for round in 0..40 {
        match round % 4 {
            0 => rt.set_host_callbacks(Some(host_cb)).expect("set callbacks"),
            1 => rt
                .set_host_provider(Some(Arc::clone(&provider) as Arc<dyn HostServiceProvider>))
                .expect("set provider"),
            2 => rt.set_host_callbacks(None).expect("clear callbacks"),
            _ => {
                rt.detach_app().expect("detach");
                rt.attach_app(Box::new(SharedCallbackApp::new(Arc::clone(&slot))))
                    .expect("reattach");
            }
        }
        let _ = rt.tick(1.0 / 60.0).expect("tick");
    }

    // Destroy `rt` while worker threads are STILL hammering both live and stale bindings!
    drop(rt);
    stop.store(true, Ordering::Release);
    for w in workers {
        w.join().expect("worker must not panic or UAF");
    }

    // Post-destroy calls on the stale `initial_cb` MUST safely return `Cancelled`.
    let mut out_len = 0usize;
    // SAFETY: Stale generational token resolves to `None` -> `Cancelled` without dereferencing freed memory.
    let post_rc = unsafe {
        (initial_cb.invoke.expect("invoke"))(
            initial_cb.host_ctx,
            0x3001,
            1,
            1,
            NvBufferSlice::EMPTY,
            std::ptr::null_mut(),
            0,
            &mut out_len,
        )
    };
    assert_eq!(post_rc, NvHostStatus::Cancelled.as_i32());
}

#[test]
fn builder_unwind_in_install_wake_bridge_unbinds_before_drop_zero_uaf() {
    struct PanickingWakeApp {
        bound: Option<NvHostCallbacks>,
        unbound_in_drop: Arc<AtomicBool>,
        drop_invoke_status: Arc<Mutex<Option<i32>>>,
    }

    impl RuntimeApp for PanickingWakeApp {
        fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
            AppFrame::Clean
        }
        fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
            false
        }
        fn bind_host(&mut self, callbacks: Option<NvHostCallbacks>) {
            if callbacks.is_none() {
                self.unbound_in_drop.store(true, Ordering::Release);
            } else {
                self.bound = callbacks;
            }
        }
        fn install_wake_bridge(&mut self, _wake: Arc<WakeBridge>) -> bool {
            panic!("synthetic install_wake_bridge panic");
        }
    }

    impl Drop for PanickingWakeApp {
        fn drop(&mut self) {
            if let Some(cb) = self.bound
                && let Some(inv) = cb.invoke
            {
                let mut out_len = 0usize;
                // SAFETY: `BuildAppGuard` deactivated and unbound `host_binding` before dropping `app`.
                let rc = unsafe {
                    inv(
                        cb.host_ctx,
                        0x3002,
                        1,
                        1,
                        NvBufferSlice::EMPTY,
                        std::ptr::null_mut(),
                        0,
                        &mut out_len,
                    )
                };
                *self.drop_invoke_status.lock().expect("status lock") = Some(rc);
            }
        }
    }

    let unbound = Arc::new(AtomicBool::new(false));
    let drop_rc = Arc::new(Mutex::new(None));
    let res = catch_unwind(AssertUnwindSafe(|| {
        let _rt = RuntimeBuilder::new()
            .app(Box::new(PanickingWakeApp {
                bound: None,
                unbound_in_drop: Arc::clone(&unbound),
                drop_invoke_status: Arc::clone(&drop_rc),
            }))
            .build();
    }));
    assert!(res.is_err(), "panic in install_wake_bridge must unwind");
    assert!(
        unbound.load(Ordering::Acquire),
        "BuildAppGuard must call bind_host(None) before dropping app on unwind"
    );
    assert_eq!(
        *drop_rc.lock().expect("status lock"),
        Some(NvHostStatus::Cancelled.as_i32()),
        "stale host_ctx invoke during app::drop must return Cancelled with zero UAF"
    );
}

