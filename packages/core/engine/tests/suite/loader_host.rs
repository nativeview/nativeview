use std::ffi::c_void;

use nativeview_test_support::loader_common::{compile_test_cdylib, TempDirGuard, SHARED_ABI_DEFS};
use nativeview_abi::{FrameId, NvHostCallbacks, SurfaceId};
use nativeview_engine::loader::HotAppInstance;

#[test]
fn loader_resolves_host_interface_and_rebinds_across_hotswap() {
    let dir = TempDirGuard::new("loader-host-iface");
    let cdylib_src = format!(
        "{SHARED_ABI_DEFS}\n{}",
        r#"
        struct HostDylibApp { host_ctx: usize, event_bytes: usize, buf: Vec<u8> }

        unsafe extern "C" fn create(_: u32) -> *mut c_void {
            Box::into_raw(Box::new(HostDylibApp { host_ctx: 0, event_bytes: 0, buf: Vec::new() })) as *mut c_void
        }
        unsafe extern "C" fn destroy(h: *mut c_void) {
            if !h.is_null() { unsafe { drop(Box::from_raw(h as *mut HostDylibApp)); } }
        }
        unsafe extern "C" fn render(h: *mut c_void, _: u64) -> NvBufferSlice {
            let app = unsafe { &mut *(h as *mut HostDylibApp) };
            app.buf = format!("ctx={};ev={}", app.host_ctx, app.event_bytes).into_bytes();
            NvBufferSlice { ptr: app.buf.as_ptr(), len: app.buf.len() }
        }
        unsafe extern "C" fn dispatch_events(_: *mut c_void, _: NvEventBatch) -> u32 { 0 }
        unsafe extern "C" fn bind_host(h: *mut c_void, cb: *const NvHostCallbacks) {
            let app = unsafe { &mut *(h as *mut HostDylibApp) };
            app.host_ctx = if cb.is_null() { 0 } else { unsafe { (*cb).host_ctx as usize } };
        }
        unsafe extern "C" fn dispatch_host_events(h: *mut c_void, batch: NvBufferSlice) -> u32 {
            let app = unsafe { &mut *(h as *mut HostDylibApp) };
            app.event_bytes += batch.len;
            u32::from(batch.len > 0)
        }

        static SURFACE_API: NvSurfaceApi = NvSurfaceApi { create, destroy, render, dispatch_events, poll_work: None, set_wake_callback: None };
        static HOST_API: NvHostApi = NvHostApi { bind_host, dispatch_host_events };

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn nv_get_interface(id: u32) -> *const c_void {
            match id {
                NV_IFACE_SURFACE => &SURFACE_API as *const NvSurfaceApi as *const c_void,
                NV_IFACE_HOST => &HOST_API as *const NvHostApi as *const c_void,
                _ => std::ptr::null(),
            }
        }
        "#
    );
    let dylib = compile_test_cdylib(dir.path(), "host_iface_app", &cdylib_src);
    let mut inst = HotAppInstance::load(&dylib, SurfaceId::ROOT, 1, None).expect("load host-capable dylib");
    assert!(inst.has_host_interface());

    let cb = NvHostCallbacks {
        host_ctx: 0xBEEFusize as *mut c_void,
        invoke: None,
        channel_publish: None,
    };
    assert!(inst.bind_host(Some(cb)));
    assert!(inst.dispatch_host_events(b"hostpayload"));
    assert_eq!(inst.render(FrameId(1)), format!("ctx={};ev=11", 0xBEEFusize).as_bytes());

    let outcome = inst.reload(&dylib).expect("reload gen 2");
    assert_eq!(outcome.generation, 2);
    assert_eq!(inst.render(FrameId(2)), format!("ctx={};ev=0", 0xBEEFusize).as_bytes());
}

#[test]
fn loader_zero_copy_borrows_dylib_buffers_directly_and_handles_null_or_empty_slices() {
    let dir = TempDirGuard::new("loader-zerocopy-ptr");
    let cdylib_src = format!(
        "{SHARED_ABI_DEFS}\n{}",
        r#"
        struct ZeroCopyApp {
            frame_buf: Box<[u8; 16]>,
            emitted_buf: Box<[NvEvent; 1]>,
            state_buf: Box<[u8; 16]>,
            mode: u64,
        }

        unsafe extern "C" fn create(_: u32) -> *mut c_void {
            let mut app = Box::new(ZeroCopyApp {
                frame_buf: Box::new([0u8; 16]),
                emitted_buf: Box::new([NvEvent {
                    timestamp_us: 0,
                    table: 0,
                    surface: 1,
                    node: 2,
                    event: 0,
                    flags: 0,
                    payload: [0; 6],
                    bytes_offset: 0,
                    bytes_len: 0,
                }]),
                state_buf: Box::new([0u8; 16]),
                mode: 0,
            });
            let f_addr = app.frame_buf.as_ptr() as usize;
            app.frame_buf[0..8].copy_from_slice(&(f_addr as u64).to_le_bytes());
            let e_addr = app.emitted_buf.as_ptr() as usize;
            app.emitted_buf[0].timestamp_us = e_addr as u64;
            let s_addr = app.state_buf.as_ptr() as usize;
            app.state_buf[0..8].copy_from_slice(&(s_addr as u64).to_le_bytes());
            Box::into_raw(app) as *mut c_void
        }

        unsafe extern "C" fn destroy(h: *mut c_void) {
            if !h.is_null() { unsafe { drop(Box::from_raw(h as *mut ZeroCopyApp)); } }
        }

        unsafe extern "C" fn render(h: *mut c_void, frame_id: u64) -> NvBufferSlice {
            let app = unsafe { &mut *(h as *mut ZeroCopyApp) };
            app.mode = frame_id;
            match frame_id {
                0 => NvBufferSlice { ptr: std::ptr::null(), len: 0 },
                99 => NvBufferSlice { ptr: std::ptr::null(), len: 128 },
                100 => NvBufferSlice { ptr: app.frame_buf.as_ptr(), len: 0 },
                _ => {
                    app.frame_buf[8..16].copy_from_slice(&frame_id.to_le_bytes());
                    NvBufferSlice { ptr: app.frame_buf.as_ptr(), len: 16 }
                }
            }
        }

        unsafe extern "C" fn dispatch_events(_: *mut c_void, _: NvEventBatch) -> u32 { 0 }
        unsafe extern "C" fn set_props(_: *mut c_void, _: *const NvMapEntry, _: u32) -> u32 { 0 }

        unsafe extern "C" fn drain_emitted_events(h: *mut c_void) -> NvEventBatch {
            let app = unsafe { &mut *(h as *mut ZeroCopyApp) };
            match app.mode {
                0 => NvEventBatch { events: std::ptr::null(), bytes: std::ptr::null(), event_count: 0, bytes_len: 0 },
                99 => NvEventBatch { events: std::ptr::null(), bytes: std::ptr::null(), event_count: 64, bytes_len: 0 },
                100 => NvEventBatch { events: app.emitted_buf.as_ptr(), bytes: std::ptr::null(), event_count: 0, bytes_len: 0 },
                _ => NvEventBatch { events: app.emitted_buf.as_ptr(), bytes: std::ptr::null(), event_count: 1, bytes_len: 0 },
            }
        }

        unsafe extern "C" fn apply_hot_patch(_: *mut c_void, _: NvBufferSlice) -> u32 { 0 }

        unsafe extern "C" fn snapshot_state(h: *mut c_void) -> NvBufferSlice {
            let app = unsafe { &mut *(h as *mut ZeroCopyApp) };
            match app.mode {
                0 => NvBufferSlice { ptr: std::ptr::null(), len: 0 },
                99 => NvBufferSlice { ptr: std::ptr::null(), len: 32 },
                100 => NvBufferSlice { ptr: app.state_buf.as_ptr(), len: 0 },
                _ => NvBufferSlice { ptr: app.state_buf.as_ptr(), len: 16 },
            }
        }

        unsafe extern "C" fn restore_state(_: *mut c_void, _: NvBufferSlice) {}

        static SURFACE_API: NvSurfaceApi = NvSurfaceApi { create, destroy, render, dispatch_events, poll_work: None, set_wake_callback: None };
        static COMPONENT_API: NvComponentApi = NvComponentApi { set_props, drain_emitted_events };
        static DEV_API: NvDevApi = NvDevApi { apply_hot_patch, snapshot_state, restore_state };

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn nv_get_interface(id: u32) -> *const c_void {
            match id {
                NV_IFACE_SURFACE => &SURFACE_API as *const NvSurfaceApi as *const c_void,
                NV_IFACE_COMPONENT => &COMPONENT_API as *const NvComponentApi as *const c_void,
                NV_IFACE_DEV => &DEV_API as *const NvDevApi as *const c_void,
                _ => std::ptr::null(),
            }
        }
        "#
    );

    let dylib = compile_test_cdylib(dir.path(), "zerocopy_ptr_app", &cdylib_src);
    let mut inst = HotAppInstance::load(&dylib, SurfaceId::ROOT, 1, None).expect("load zerocopy dylib");

    let frame = inst.render(FrameId(7));
    assert_eq!(frame.len(), 16);
    assert_eq!(frame.as_ptr() as usize, u64::from_le_bytes(frame[0..8].try_into().unwrap()) as usize);
    assert_eq!(u64::from_le_bytes(frame[8..16].try_into().unwrap()), 7);

    let emitted = inst.drain_emitted_events();
    assert_eq!(emitted.len(), 1);
    assert_eq!(
        emitted.as_raw_batch().events as usize,
        emitted.get(0).unwrap().timestamp().0 as usize
    );

    let state = inst.snapshot_state();
    assert_eq!(state.len(), 16);
    assert_eq!(state.as_ptr() as usize, u64::from_le_bytes(state[0..8].try_into().unwrap()) as usize);

    for edge_frame in [0u64, 99, 100] {
        assert!(inst.render(FrameId(edge_frame)).is_empty());
        assert!(inst.drain_emitted_events().is_empty());
        assert!(inst.snapshot_state().is_empty());
    }
}

#[test]
fn hot_app_instance_drives_tick_hooks_and_destroys_before_reload_and_drop() {
    use nativeview_abi::NodeId;
    use nativeview_engine::{ScenePublishOverrides, SharedTickHooks, OVERRIDE_TRANSLATE_X};
    use nativeview_store::{ChangeSet, NodeStore};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let dir = TempDirGuard::new("nv_hot_tick_hooks");
    let log_file = dir.path().join("lifecycle.log");
    let src = format!(
        r#"
        {SHARED_ABI_DEFS}
        use std::io::Write;
        const LOG: &str = r"{log}";
        fn log(line: &str) {{
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(LOG) {{
                let _ = writeln!(f, "{{line}}");
            }}
        }}

        struct HookCtx {{ tx: f32 }}
        unsafe extern "C" fn hook_demand(_: *mut c_void, _: *mut u32) -> u32 {{ NV_TICK_DEMAND_IDLE }}
        unsafe extern "C" fn hook_tick(ctx: *mut c_void, dt: f32, _: u64, _: *mut u32) -> u32 {{
            let h = unsafe {{ &mut *ctx.cast::<HookCtx>() }};
            h.tx += dt * 10.0;
            NV_TICK_DEMAND_IDLE
        }}
        unsafe extern "C" fn hook_has_ov(_: *mut c_void) -> u32 {{ 1 }}
        unsafe extern "C" fn hook_collect(
            ctx: *mut c_void,
            sink: *mut c_void,
            emit: NvEmitPublishOverrideFn,
            _: NvEmitResourceOverrideFn,
            _: NvEmitSettledOverrideFn,
        ) {{
            let h = unsafe {{ &*ctx.cast::<HookCtx>() }};
            let ov = NvPublishOverride {{
                node_id: {node_raw}u32,
                mask: NV_OVERRIDE_TRANSLATE_X,
                translate_x: h.tx,
                ..NvPublishOverride::EMPTY
            }};
            unsafe {{ emit(sink, &raw const ov) }};
        }}
        unsafe extern "C" fn hook_bind_waker(_: *mut c_void, wake: NvTickHookWakeFn, wctx: *mut c_void) {{
            unsafe {{ wake(wctx) }};
        }}
        unsafe extern "C" fn hook_destroy(ctx: *mut c_void) {{
            log("hook_destroy");
            drop(unsafe {{ Box::from_raw(ctx.cast::<HookCtx>()) }});
        }}
        unsafe extern "C" fn install(_: *mut c_void, reg: *const NvTickHookRegistrar) {{
            let vt = NvTickHookVtable {{
                priority: -90,
                demand: Some(hook_demand),
                tick: Some(hook_tick),
                has_publish_overrides: Some(hook_has_ov),
                collect_publish_overrides: Some(hook_collect),
                destroy: Some(hook_destroy),
                bind_waker: Some(hook_bind_waker),
                ..NvTickHookVtable::EMPTY
            }};
            let ctx = Box::into_raw(Box::new(HookCtx {{ tx: -56.0 }})).cast();
            let r = unsafe {{ &*reg }};
            assert_eq!(unsafe {{ (r.add)(r.ctx, &raw const vt, ctx) }}, 0);
        }}
        unsafe extern "C" fn create(_: u32) -> *mut c_void {{ Box::into_raw(Box::new(1u8)).cast() }}
        unsafe extern "C" fn destroy(h: *mut c_void) {{
            log("surface_destroy");
            drop(unsafe {{ Box::from_raw(h.cast::<u8>()) }});
        }}
        unsafe extern "C" fn render(_: *mut c_void, _: u64) -> NvBufferSlice {{ NvBufferSlice::EMPTY }}
        unsafe extern "C" fn dispatch(_: *mut c_void, _: NvEventBatch) -> u32 {{ 0 }}

        static SURFACE: NvSurfaceApi = NvSurfaceApi {{ create, destroy, render, dispatch_events: dispatch, poll_work: None, set_wake_callback: None }};
        static TICK_HOOKS: NvTickHooksApi = NvTickHooksApi {{ install }};
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn nv_get_interface(id: u32) -> *const c_void {{
            match id {{
                NV_IFACE_SURFACE => (&raw const SURFACE).cast(),
                NV_IFACE_TICK_HOOKS => (&raw const TICK_HOOKS).cast(),
                _ => std::ptr::null(),
            }}
        }}
        "#,
        log = log_file.display(),
        node_raw = NodeId::new(1, 1).raw()
    );
    let dylib = compile_test_cdylib(dir.path(), "hot_tick_hooks_probe", &src);

    let wakes = Arc::new(AtomicUsize::new(0));
    let wakes_cb = Arc::clone(&wakes);
    let shared = SharedTickHooks::with_on_wake(Arc::new(move || {
        wakes_cb.fetch_add(1, Ordering::Relaxed);
    }));

    let mut inst = HotAppInstance::load(&dylib, SurfaceId::ROOT, 1, None).expect("load gen 1");
    assert!(inst.has_tick_hooks_interface());
    assert!(inst.bind_tick_hooks(Some(shared.clone())));
    assert!(shared.has_hooks());
    assert_eq!(wakes.load(Ordering::Relaxed), 1, "bind_waker wake must fire host on_wake");

    let store = NodeStore::new();
    let changes = ChangeSet::default();
    let mut ov = ScenePublishOverrides::default();
    shared.with_registry(|reg| {
        reg.refresh_active_with_store(&store, &changes, 0);
        reg.collect_publish_overrides(&mut ov);
    });
    assert_eq!(ov.entries.len(), 1);
    assert_eq!(ov.entries[0].node, NodeId::new(1, 1));
    assert_eq!(ov.entries[0].mask, OVERRIDE_TRANSLATE_X);
    assert!((ov.entries[0].transform.translate_x - (-56.0)).abs() < 1e-4);

    // Reload: Gen 1 hook must be destroyed BEFORE Gen 1 surface_destroy, and Gen 2 hook installed.
    let outcome = inst.reload(&dylib).expect("reload gen 2");
    assert_eq!(outcome.generation, 2);
    assert!(shared.has_hooks());
    assert_eq!(wakes.load(Ordering::Relaxed), 2);

    // Drop HotAppInstance while `shared` is STILL alive: Gen 2 hook must destroy BEFORE surface_destroy.
    drop(inst);
    assert!(!shared.has_hooks(), "dropping HotAppInstance must clear its hooks from SharedTickHooks");

    let lines: Vec<String> = std::fs::read_to_string(&log_file)
        .expect("read lifecycle log")
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(
        lines,
        vec!["hook_destroy", "surface_destroy", "hook_destroy", "surface_destroy"],
        "tick hooks must ALWAYS be destroyed strictly before surface.destroy on reload and drop"
    );
}

#[test]
fn c_abi_app_instance_hot_paths_allocate_zero_bytes() {
    use nativeview_abi::{HostServiceId, InterfaceId, ValidatedEvents};
    use nativeview_engine::{CAbiAppInstance, NvApp, NvAppModule, TickDemand};
    use nativeview_test_support::count_allocs;

    struct ZeroAllocCAbiApp;
    impl NvApp for ZeroAllocCAbiApp {
        fn create(_: SurfaceId) -> Self {
            Self
        }
        fn render(&mut self, _: FrameId) -> &[u8] {
            b"ok"
        }
        fn dispatch_events(&mut self, _: ValidatedEvents<'_>) -> bool {
            true
        }
    }

    nativeview_engine::export_nv_app!(ZeroAllocCAbiApp, symbol = nv_test_zero_alloc_cabi_iface);
    unsafe extern "C" {
        fn nv_test_zero_alloc_cabi_iface(id: InterfaceId) -> *const c_void;
    }

    let mut inst = CAbiAppInstance::from_module(
        NvAppModule::from_get_interface(nv_test_zero_alloc_cabi_iface),
        SurfaceId::ROOT,
    )
    .expect("instantiate CAbiAppInstance");

    // Warm up once before counting allocations.
    assert_eq!(inst.render(FrameId(1)), b"ok");
    let ((), allocs) = count_allocs(|| {
        for i in 2..=32 {
            assert_eq!(inst.render(FrameId(i)), b"ok");
            assert!(inst.dispatch_events(ValidatedEvents::EMPTY));
            assert!(!inst.take_close_request());
            assert_eq!(inst.take_key_outcome(), nativeview_abi::KeyOutcome::Consumed);
            assert!(!inst.take_default_prevented());
            assert!(!inst.poll_work());
            assert!(!inst.tick(i));
            assert_eq!(inst.tick_demand(i), TickDemand::Idle);
            inst.drain_pointer_capture_requests(&mut |_| {});
            assert!(!inst.dispatch_direct_completion(i, 0, &[]));
            assert!(!inst.dispatch_direct_event(HostServiceId(1), 1, 0, &[]));
        }
    });
    assert_eq!(allocs, 0, "CAbiAppInstance steady-state FFI calls must allocate 0 bytes");
}

/// What a listener prevented crosses the C ABI, separately for a key and for a paste.
#[test]
fn a_loaded_app_tells_the_host_what_it_prevented() {
    use nativeview_abi::{
        EventBatchBuf, EventFlags, InteractionEvent, InterfaceId, KeyEventInput, KeyOutcome, NodeId, PasteEventInput,
        TimestampUs, ValidatedEvents,
    };
    use nativeview_engine::{CAbiAppInstance, NvApp, NvAppModule};

    #[derive(Default)]
    struct PreventsAll {
        key: KeyOutcome,
        paste: bool,
    }
    impl NvApp for PreventsAll {
        fn create(_: SurfaceId) -> Self {
            Self::default()
        }
        fn render(&mut self, _: FrameId) -> &[u8] {
            b""
        }
        fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
            for event in events.iter() {
                match event.interaction() {
                    Some(InteractionEvent::KeyDown) => self.key = KeyOutcome::DefaultPrevented,
                    Some(InteractionEvent::Paste) => self.paste = true,
                    _ => {}
                }
            }
            false
        }
        fn take_key_outcome(&mut self) -> KeyOutcome {
            core::mem::take(&mut self.key)
        }
        fn take_default_prevented(&mut self) -> bool {
            core::mem::take(&mut self.paste)
        }
    }

    nativeview_engine::export_nv_app!(PreventsAll, symbol = nv_test_prevents_all_iface);
    unsafe extern "C" {
        fn nv_test_prevents_all_iface(id: InterfaceId) -> *const c_void;
    }

    let mut app = CAbiAppInstance::from_module(
        NvAppModule::from_get_interface(nv_test_prevents_all_iface),
        SurfaceId::ROOT,
    )
    .expect("instantiate CAbiAppInstance");
    let mut paste = EventBatchBuf::new();
    assert!(paste.push_paste(PasteEventInput::text(SurfaceId::ROOT, NodeId::ROOT, TimestampUs(1), "text")));
    let mut key = EventBatchBuf::new();
    key.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: NodeId::ROOT,
        timestamp: TimestampUs(2),
        key: "a",
        code: "KeyA",
        flags: EventFlags::EMPTY,
        key_code: 65,
    });

    app.dispatch_events(paste.as_validated());
    assert_eq!(app.take_key_outcome(), KeyOutcome::Consumed, "a paste is no key");
    assert!(app.take_default_prevented());
    assert!(!app.take_default_prevented(), "it answers once");

    app.dispatch_events(key.as_validated());
    assert!(!app.take_default_prevented(), "a key is no paste");
    assert_eq!(app.take_key_outcome(), KeyOutcome::DefaultPrevented);

    // An answer nobody took is not the answer to the next batch.
    app.dispatch_events(paste.as_validated());
    app.dispatch_events(ValidatedEvents::EMPTY);
    assert!(!app.take_default_prevented());
}
