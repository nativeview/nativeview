//! `HotAppInstance` (`AppLoader`) integration tests:
//! - Error paths (missing file, invalid dylib, missing symbol, null surface interface)
//! - Optional interface fallback, full dylib lifecycle (with `NvFrameApi`), and state-preserving hot-swap
//! - `NV_IFACE_HOST` rebinding across hot-swap
//! - Zero-copy pointer-identity borrowing across `render`, `drain_emitted_events`, and `snapshot_state`

use nativeview_test_support::loader_common::{compile_test_cdylib, TempDirGuard, SHARED_ABI_DEFS};
use nativeview_abi::{
    EventBatchBuf, FrameId, NodeId, NvGestureDisposition, NvIntrinsicSize, NvMapEntry,
    NvSizeConstraints, NvValue, SurfaceId, TimestampUs, ValidatedEvents,
};
use nativeview_engine::loader::{HotAppInstance, LoaderError};
use nativeview_engine::{HotPatchMsg, TickDemand};

#[test]
fn loader_reports_io_error_for_missing_dylib_and_load_error_for_invalid_binary() {
    let dir = TempDirGuard::new("loader-errors");

    let missing = dir.path().join("does_not_exist.dylib");
    let err = HotAppInstance::load(&missing, SurfaceId::ROOT, 1, None)
        .err()
        .expect("missing dylib must fail");
    assert!(matches!(err, LoaderError::Io(_)), "got {err:?}");
    assert!(!err.to_string().is_empty());

    let bogus = dir.path().join("not_a_dylib.dylib");
    std::fs::write(&bogus, b"definitely not a Mach-O / ELF / PE library").unwrap();
    let err = HotAppInstance::load(&bogus, SurfaceId::ROOT, 1, None)
        .err()
        .expect("corrupt binary must fail");
    assert!(matches!(err, LoaderError::Load(_)), "got {err:?}");
}

#[test]
fn loader_rejects_dylib_with_missing_symbol_or_null_surface_interface() {
    let dir = TempDirGuard::new("loader-symbols");

    let no_sym_path = compile_test_cdylib(
        dir.path(),
        "no_sym_app",
        r#"
        #[unsafe(no_mangle)]
        pub extern "C" fn unrelated_symbol() -> u32 { 42 }
        "#,
    );
    let err = HotAppInstance::load(&no_sym_path, SurfaceId::ROOT, 1, None)
        .err()
        .expect("missing symbol must fail");
    assert!(matches!(err, LoaderError::MissingEntry(_)), "got {err:?}");

    let null_surface_path = compile_test_cdylib(
        dir.path(),
        "null_surface_app",
        r#"
        use std::ffi::c_void;
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn nv_get_interface(_id: u32) -> *const c_void {
            std::ptr::null()
        }
        "#,
    );
    let err = HotAppInstance::load(&null_surface_path, SurfaceId::ROOT, 1, None)
        .err()
        .expect("null surface interface must fail");
    assert!(matches!(err, LoaderError::MissingSurfaceInterface), "got {err:?}");
}

#[test]
fn loader_handles_surface_only_module_with_optional_interfaces_absent() {
    let dir = TempDirGuard::new("loader-surface-only");
    let src = format!(
        "{SHARED_ABI_DEFS}\n{}",
        r#"
        struct MinimalApp { buf: Vec<u8> }

        unsafe extern "C" fn create(surface_id: u32) -> *mut c_void {
            Box::into_raw(Box::new(MinimalApp { buf: surface_id.to_le_bytes().to_vec() })) as *mut c_void
        }
        unsafe extern "C" fn destroy(h: *mut c_void) {
            if !h.is_null() { unsafe { drop(Box::from_raw(h as *mut MinimalApp)); } }
        }
        unsafe extern "C" fn render(h: *mut c_void, frame_id: u64) -> NvBufferSlice {
            let app = unsafe { &mut *(h as *mut MinimalApp) };
            app.buf = frame_id.to_le_bytes().to_vec();
            NvBufferSlice { ptr: app.buf.as_ptr(), len: app.buf.len() }
        }
        unsafe extern "C" fn dispatch_events(_h: *mut c_void, ev: NvEventBatch) -> u32 {
            u32::from(ev.event_count > 0)
        }

        static SURFACE_API: NvSurfaceApi = NvSurfaceApi {
            create,
            destroy,
            render,
            dispatch_events,
            poll_work: None,
            set_wake_callback: None,
        };

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn nv_get_interface(id: u32) -> *const c_void {
            if id == NV_IFACE_SURFACE {
                &SURFACE_API as *const NvSurfaceApi as *const c_void
            } else {
                std::ptr::null()
            }
        }
        "#
    );
    let path = compile_test_cdylib(dir.path(), "surface_only_app", &src);

    let mut inst = HotAppInstance::load(&path, SurfaceId::new(5, 0), 1, Some(b"ignored")).expect("load surface-only");
    assert_eq!(inst.generation(), 1);
    assert_eq!(inst.render(FrameId(9)), 9u64.to_le_bytes());
    let mut tap = EventBatchBuf::new();
    tap.push_press(SurfaceId::new(5, 0), NodeId::new(2, 0), TimestampUs(10), 1.0, 2.0);
    assert!(inst.dispatch_events(tap.as_validated()));
    assert!(!inst.dispatch_events(ValidatedEvents::EMPTY));

    assert_eq!(inst.measure(NvSizeConstraints::loose(300.0, 400.0)), None);
    assert_eq!(inst.hit_test(10.0, 20.0, 1), NvGestureDisposition::PassThrough);
    assert!(!inst.set_props(&[]));
    assert!(inst.drain_emitted_events().is_empty());
    assert!(!inst.apply_hot_patch(b"NV_HOT_PATCH\0\0\0\0"));
    assert!(inst.snapshot_state().is_empty());
    // No `NvFrameApi`: never ticked, always idle.
    assert!(!inst.tick(1_000));
    assert_eq!(inst.tick_demand(0), TickDemand::Idle);
}

#[test]
fn loader_valid_dylib_full_lifecycle_and_state_preserving_hotswap() {
    let dir = TempDirGuard::new("loader-hotswap");
    let cdylib_src = format!(
        "{SHARED_ABI_DEFS}\n{}",
        r#"
        struct FullApp {
            counter: u32,
            render_buf: Vec<u8>,
            state_buf: Vec<u8>,
            emitted_buf: Vec<NvEvent>,
        }

        unsafe extern "C" fn create(_surface_id: u32) -> *mut c_void {
            Box::into_raw(Box::new(FullApp {
                counter: 0,
                render_buf: Vec::new(),
                state_buf: Vec::new(),
                emitted_buf: Vec::new(),
            })) as *mut c_void
        }
        unsafe extern "C" fn destroy(h: *mut c_void) {
            if !h.is_null() { unsafe { drop(Box::from_raw(h as *mut FullApp)); } }
        }
        unsafe extern "C" fn render(h: *mut c_void, frame_id: u64) -> NvBufferSlice {
            let app = unsafe { &mut *(h as *mut FullApp) };
            app.render_buf = format!("frame={frame_id};counter={}", app.counter).into_bytes();
            NvBufferSlice { ptr: app.render_buf.as_ptr(), len: app.render_buf.len() }
        }
        unsafe extern "C" fn dispatch_events(h: *mut c_void, ev: NvEventBatch) -> u32 {
            let app = unsafe { &mut *(h as *mut FullApp) };
            if ev.event_count > 0 {
                app.counter += 1;
                app.emitted_buf = vec![NvEvent {
                    timestamp_us: 99,
                    table: 0,
                    surface: 1,
                    node: app.counter,
                    event: 0,
                    flags: 0,
                    payload: [1.0f32.to_bits(), 2.0f32.to_bits(), 0, 0, 0, 0],
                    bytes_offset: 0,
                    bytes_len: 0,
                }];
                1
            } else {
                0
            }
        }
        unsafe extern "C" fn measure(_h: *mut c_void, c: NvSizeConstraints) -> NvIntrinsicSize {
            NvIntrinsicSize { width: c.max_w.min(250.0), height: c.max_h.min(120.0) }
        }
        unsafe extern "C" fn hit_test(_h: *mut c_void, x: f32, _y: f32, _phase: u8) -> u8 {
            if x >= 0.0 { 1 } else { 3 }
        }
        unsafe extern "C" fn set_props(h: *mut c_void, entries: *const NvMapEntry, count: u32) -> u32 {
            let app = unsafe { &mut *(h as *mut FullApp) };
            if !entries.is_null() && count > 0 {
                let first = unsafe { &*entries };
                if first.value.tag == 2 {
                    app.counter = unsafe { first.value.data.i64_val } as u32;
                    return 1;
                }
            }
            0
        }
        unsafe extern "C" fn drain_emitted_events(h: *mut c_void) -> NvEventBatch {
            let app = unsafe { &mut *(h as *mut FullApp) };
            NvEventBatch {
                events: app.emitted_buf.as_ptr(),
                bytes: std::ptr::null(),
                event_count: app.emitted_buf.len() as u32,
                bytes_len: 0,
            }
        }
        unsafe extern "C" fn apply_hot_patch(h: *mut c_void, patch: NvBufferSlice) -> u32 {
            let app = unsafe { &mut *(h as *mut FullApp) };
            if patch.len > 0 {
                app.counter += 10;
                1
            } else {
                0
            }
        }
        unsafe extern "C" fn snapshot_state(h: *mut c_void) -> NvBufferSlice {
            let app = unsafe { &mut *(h as *mut FullApp) };
            app.state_buf = app.counter.to_le_bytes().to_vec();
            NvBufferSlice { ptr: app.state_buf.as_ptr(), len: app.state_buf.len() }
        }
        unsafe extern "C" fn restore_state(h: *mut c_void, state: NvBufferSlice) {
            let app = unsafe { &mut *(h as *mut FullApp) };
            if state.len == 4 {
                let s = unsafe { std::slice::from_raw_parts(state.ptr, 4) };
                app.counter = u32::from_le_bytes([s[0], s[1], s[2], s[3]]);
            }
        }

        // The frame clock: one tick 250 ms after the counter last changed, adding 100.
        unsafe extern "C" fn tick(h: *mut c_void, now_ms: u64) -> u32 {
            let app = unsafe { &mut *(h as *mut FullApp) };
            if now_ms >= 250 && app.counter < 100 {
                app.counter += 100;
                1
            } else {
                0
            }
        }
        unsafe extern "C" fn tick_demand(h: *mut c_void, now_ms: u64, out_next_ms: *mut u32) -> u32 {
            let app = unsafe { &*(h as *const FullApp) };
            if app.counter >= 100 {
                return 0;
            }
            unsafe { *out_next_ms = 250u64.saturating_sub(now_ms) as u32 };
            2
        }

        static SURFACE_API: NvSurfaceApi = NvSurfaceApi { create, destroy, render, dispatch_events, poll_work: None, set_wake_callback: None };
        static LAYOUT_API: NvLayoutApi = NvLayoutApi { measure, hit_test };
        static COMPONENT_API: NvComponentApi = NvComponentApi { set_props, drain_emitted_events };
        static DEV_API: NvDevApi = NvDevApi { apply_hot_patch, snapshot_state, restore_state };
        static FRAME_API: NvFrameApi = NvFrameApi { tick, demand: tick_demand };

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn nv_get_interface(id: u32) -> *const c_void {
            match id {
                NV_IFACE_SURFACE => &SURFACE_API as *const NvSurfaceApi as *const c_void,
                NV_IFACE_LAYOUT => &LAYOUT_API as *const NvLayoutApi as *const c_void,
                NV_IFACE_COMPONENT => &COMPONENT_API as *const NvComponentApi as *const c_void,
                NV_IFACE_DEV => &DEV_API as *const NvDevApi as *const c_void,
                NV_IFACE_FRAME => &FRAME_API as *const NvFrameApi as *const c_void,
                _ => std::ptr::null(),
            }
        }
        "#
    );

    let dylib_path = compile_test_cdylib(dir.path(), "full_hotswap_app", &cdylib_src);

    let mut inst = HotAppInstance::load(&dylib_path, SurfaceId::ROOT, 1, None).expect("load gen 1");
    let gen1_copy = inst.loaded_copy_path().to_path_buf();
    assert!(gen1_copy.exists());
    assert_eq!(inst.generation(), 1);
    assert_eq!(inst.render(FrameId(1)), b"frame=1;counter=0");
    // `NvFrameApi`: the demand counts down on the frame clock, and the due tick runs once.
    assert_eq!(inst.tick_demand(50), TickDemand::AfterMs(200));
    assert!(!inst.tick(249));
    assert!(inst.tick(250));
    assert_eq!(inst.render(FrameId(1)), b"frame=1;counter=100");
    assert_eq!(inst.tick_demand(260), TickDemand::Idle);
    assert!(!inst.tick(300));
    assert!(inst.set_props(&[NvMapEntry::new("counter", NvValue::i64(0))]));

    assert_eq!(
        inst.measure(NvSizeConstraints::loose(500.0, 500.0)),
        Some(NvIntrinsicSize { width: 250.0, height: 120.0 })
    );
    assert_eq!(inst.hit_test(10.0, 5.0, 1), NvGestureDisposition::Claim);
    assert_eq!(inst.hit_test(-1.0, 5.0, 1), NvGestureDisposition::DeferToParent);

    let props = [NvMapEntry::new("counter", NvValue::i64(5))];
    assert!(inst.set_props(&props));
    let mut tap = EventBatchBuf::new();
    tap.push_press(SurfaceId::ROOT, NodeId::new(2, 0), TimestampUs(10), 1.0, 2.0);
    assert!(inst.dispatch_events(tap.as_validated()));
    let emitted = inst.drain_emitted_events();
    assert_eq!(emitted.len(), 1);
    assert_eq!(emitted.get(0).unwrap().node(), NodeId::new(6, 0));

    let patch = HotPatchMsg::DevStatus { message: "fixture".into(), latency_ms: 0 }
        .to_bytes()
        .unwrap();
    assert!(inst.apply_hot_patch(&patch));
    assert_eq!(inst.render(FrameId(2)), b"frame=2;counter=16");
    assert_eq!(inst.snapshot_state(), 16u32.to_le_bytes());

    let outcome2 = inst.reload(&dylib_path).expect("reload gen 2");
    assert_eq!(outcome2.previous_generation, 1);
    assert_eq!(outcome2.generation, 2);
    assert_eq!(outcome2.preserved_state_bytes, 4);
    assert!(!gen1_copy.exists());
    let gen2_copy = inst.loaded_copy_path().to_path_buf();
    assert_ne!(gen2_copy, gen1_copy);
    assert!(gen2_copy.exists());
    assert_eq!(inst.generation(), 2);
    assert_eq!(inst.render(FrameId(3)), b"frame=3;counter=16");
    assert!(inst.dispatch_events(tap.as_validated()));
    assert_eq!(inst.render(FrameId(4)), b"frame=4;counter=17");

    // Transactional failure safety across missing/corrupt/bad-symbol/no-surface/null-handle.
    assert!(matches!(inst.reload(&dir.path().join("missing.dylib")), Err(LoaderError::Io(_))));
    let corrupt_path = dir.path().join("corrupt_gen3.dylib");
    std::fs::write(&corrupt_path, b"not a valid shared object").unwrap();
    assert!(matches!(inst.reload(&corrupt_path), Err(LoaderError::Load(_))));

    let no_sym_path = compile_test_cdylib(
        dir.path(),
        "reload_no_sym",
        "#[unsafe(no_mangle)] pub extern \"C\" fn not_nv_get_interface() -> u32 { 1 }",
    );
    assert!(matches!(inst.reload(&no_sym_path), Err(LoaderError::MissingEntry(_))));

    let no_surface_path = compile_test_cdylib(
        dir.path(),
        "reload_no_surface",
        "use std::ffi::c_void; #[unsafe(no_mangle)] pub unsafe extern \"C\" fn nv_get_interface(_: u32) -> *const c_void { std::ptr::null() }",
    );
    assert!(matches!(inst.reload(&no_surface_path), Err(LoaderError::MissingSurfaceInterface)));

    let null_handle_src = format!(
        "{SHARED_ABI_DEFS}\n{}",
        r#"
        unsafe extern "C" fn create(_: u32) -> *mut c_void { std::ptr::null_mut() }
        unsafe extern "C" fn destroy(_: *mut c_void) {}
        unsafe extern "C" fn render(_: *mut c_void, _: u64) -> NvBufferSlice {
            NvBufferSlice { ptr: std::ptr::null(), len: 0 }
        }
        unsafe extern "C" fn dispatch(_: *mut c_void, _: NvEventBatch) -> u32 { 0 }
        static SURFACE: NvSurfaceApi = NvSurfaceApi { create, destroy, render, dispatch_events: dispatch, poll_work: None, set_wake_callback: None };
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn nv_get_interface(id: u32) -> *const c_void {
            if id == NV_IFACE_SURFACE { &SURFACE as *const _ as *const c_void } else { std::ptr::null() }
        }
        "#
    );
    let null_handle_path = compile_test_cdylib(dir.path(), "reload_null_handle", &null_handle_src);
    assert!(matches!(inst.reload(&null_handle_path), Err(LoaderError::NullHandle)));
    assert_eq!(inst.generation(), 2);
    assert_eq!(inst.snapshot_state(), 17u32.to_le_bytes());

    let outcome3 = inst.reload(&dylib_path).expect("reload gen 3");
    assert_eq!(outcome3.generation, 3);
    assert!(!gen2_copy.exists());
    let gen3_copy = inst.loaded_copy_path().to_path_buf();
    assert_eq!(inst.render(FrameId(5)), b"frame=5;counter=17");
    drop(inst);
    assert!(!gen3_copy.exists());
}

#[test]
fn loader_rejects_legacy_v1_surface_id_and_partial_required_slots_and_exposes_async_wake() {
    let dir = TempDirGuard::new("loader-abi-soundness");

    // 1. Legacy v1 dylib answering only retired ID 1 with a 4-slot table must be rejected without
    //    reading past the 4-slot struct.
    let legacy_src = format!(
        "{SHARED_ABI_DEFS}\n{}",
        r#"
        #[repr(C)]
        struct LegacySurfaceV1([*const c_void; 4]);
        unsafe impl Sync for LegacySurfaceV1 {}
        unsafe extern "C" fn create(_: u32) -> *mut c_void { Box::into_raw(Box::new(1u8)).cast() }
        unsafe extern "C" fn destroy(h: *mut c_void) { drop(unsafe { Box::from_raw(h.cast::<u8>()) }); }
        unsafe extern "C" fn render(_: *mut c_void, _: u64) -> NvBufferSlice { NvBufferSlice { ptr: std::ptr::null(), len: 0 } }
        unsafe extern "C" fn dispatch(_: *mut c_void, _: NvEventBatch) -> u32 { 0 }
        static LEGACY: LegacySurfaceV1 = LegacySurfaceV1([
            create as *const c_void, destroy as *const c_void, render as *const c_void, dispatch as *const c_void,
        ]);
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn nv_get_interface(id: u32) -> *const c_void {
            if id == 1 { (&raw const LEGACY).cast() } else { std::ptr::null() }
        }
        "#
    );
    let legacy_path = compile_test_cdylib(dir.path(), "legacy_v1_surface", &legacy_src);
    assert!(matches!(
        HotAppInstance::load(&legacy_path, SurfaceId::ROOT, 1, None),
        Err(LoaderError::MissingSurfaceInterface)
    ));

    // 2. Partial NV_IFACE_SURFACE (NULL required `dispatch_events` slot) must be rejected.
    let partial_src = format!(
        "{SHARED_ABI_DEFS}\n{}",
        r#"
        #[repr(C)]
        struct RawSurface([*const c_void; 6]);
        unsafe impl Sync for RawSurface {}
        unsafe extern "C" fn create(_: u32) -> *mut c_void { Box::into_raw(Box::new(1u8)).cast() }
        unsafe extern "C" fn destroy(h: *mut c_void) { drop(unsafe { Box::from_raw(h.cast::<u8>()) }); }
        unsafe extern "C" fn render(_: *mut c_void, _: u64) -> NvBufferSlice { NvBufferSlice { ptr: std::ptr::null(), len: 0 } }
        static PARTIAL: RawSurface = RawSurface([
            create as *const c_void, destroy as *const c_void, render as *const c_void,
            std::ptr::null(), std::ptr::null(), std::ptr::null(),
        ]);
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn nv_get_interface(id: u32) -> *const c_void {
            if id == NV_IFACE_SURFACE { (&raw const PARTIAL).cast() } else { std::ptr::null() }
        }
        "#
    );
    let partial_path = compile_test_cdylib(dir.path(), "partial_surface", &partial_src);
    assert!(matches!(
        HotAppInstance::load(&partial_path, SurfaceId::ROOT, 1, None),
        Err(LoaderError::MissingSurfaceInterface)
    ));

    // 3. HotAppInstance exposes poll_work & set_wake_callback and clears wake callback on Drop.
    let wake_src = format!(
        "{SHARED_ABI_DEFS}\n{}",
        r#"
        struct WakeApp {
            cb: Option<unsafe extern "C" fn(*mut c_void)>,
            ctx: *mut c_void,
            polls: u32,
        }
        unsafe extern "C" fn create(_: u32) -> *mut c_void {
            Box::into_raw(Box::new(WakeApp { cb: None, ctx: std::ptr::null_mut(), polls: 0 })).cast()
        }
        unsafe extern "C" fn destroy(h: *mut c_void) {
            let app = unsafe { Box::from_raw(h.cast::<WakeApp>()) };
            assert!(app.cb.is_none(), "wake callback must be cleared before destroy");
        }
        unsafe extern "C" fn render(_: *mut c_void, _: u64) -> NvBufferSlice {
            NvBufferSlice { ptr: std::ptr::null(), len: 0 }
        }
        unsafe extern "C" fn dispatch(_: *mut c_void, _: NvEventBatch) -> u32 { 0 }
        unsafe extern "C" fn poll_work(h: *mut c_void) -> u32 {
            let app = unsafe { &mut *h.cast::<WakeApp>() };
            app.polls += 1;
            if let Some(cb) = app.cb {
                unsafe { cb(app.ctx) };
            }
            u32::from(app.polls == 1)
        }
        unsafe extern "C" fn set_wake_callback(
            h: *mut c_void,
            cb: Option<unsafe extern "C" fn(*mut c_void)>,
            ctx: *mut c_void,
        ) {
            let app = unsafe { &mut *h.cast::<WakeApp>() };
            app.cb = cb;
            app.ctx = ctx;
        }
        static SURFACE: NvSurfaceApi = NvSurfaceApi {
            create, destroy, render, dispatch_events: dispatch,
            poll_work: Some(poll_work), set_wake_callback: Some(set_wake_callback),
        };
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn nv_get_interface(id: u32) -> *const c_void {
            if id == NV_IFACE_SURFACE { (&raw const SURFACE).cast() } else { std::ptr::null() }
        }
        "#
    );
    let wake_path = compile_test_cdylib(dir.path(), "wake_surface", &wake_src);
    let mut inst = HotAppInstance::load(&wake_path, SurfaceId::ROOT, 1, None).expect("load wake");
    let fired = std::sync::atomic::AtomicU32::new(0);
    unsafe extern "C" fn on_wake(ctx: *mut std::ffi::c_void) {
        // SAFETY: `ctx` points to `fired` while `inst` is alive.
        unsafe { &*(ctx as *const std::sync::atomic::AtomicU32) }
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    // SAFETY: `fired` outlives `inst` (and `Drop` clears the callback before `destroy`).
    assert!(unsafe { inst.set_wake_callback(Some(on_wake), (&raw const fired).cast_mut().cast()) });
    assert!(inst.poll_work());
    assert!(!inst.poll_work());
    assert_eq!(fired.load(std::sync::atomic::Ordering::Relaxed), 2);
    drop(inst);
}
