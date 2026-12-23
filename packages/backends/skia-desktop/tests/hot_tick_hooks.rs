//! End-to-end `DesktopSession<HotAppSlot>` verification for `NV_IFACE_TICK_HOOKS`:
//! verifies Frame 0 initial `MotionValue`-style overrides (`translate_x = -56.0`), wake routing,
//! `tick_animations_dt` progression, hot-reload hook replacement, and destroy-before-surface-destroy.

use nativeview_abi::{ColorRgba, NodeId, SurfaceId};
use nativeview_backend_skia_desktop::hot_app_slot::HotAppSlot;
use nativeview_backend_skia_desktop::{DesktopApp, DesktopSession};
use nativeview_engine::Viewport;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore, Rgba};
use nativeview_tables::tables::{register_core_tables, Layout, Visual};
use nativeview_test_support::loader_common::{compile_test_cdylib, TempDirGuard};

fn encode_root_frame() -> Vec<u8> {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let _ = tx.create_at(NodeId::ROOT);
        tx.set(NodeId::ROOT, Layout::WIDTH, Length::points(120.0));
        tx.set(NodeId::ROOT, Layout::HEIGHT, Length::points(40.0));
        tx.set(NodeId::ROOT, Visual::BACKGROUND, Rgba::from(ColorRgba::rgb(30, 64, 175)));
        tx.commit_into(&mut changes);
    }
    let mut bytes = Vec::new();
    WireEncoder::default().encode(&store, &changes, &mut bytes);
    bytes
}

#[test]
fn desktop_session_hot_dylib_drives_nv_iface_tick_hooks_across_frame0_tick_and_reload() {
    let dir = TempDirGuard::new("skia-hot-tick-hooks");
    let log_file = dir.path().join("lifecycle.log");
    let frame1 = encode_root_frame();
    let frame1_lit = format!("{frame1:?}");

    let src = format!(
        r#"
        use std::ffi::c_void;
        use std::io::Write;
        const LOG: &str = r"{log}";
        fn log(line: &str) {{
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(LOG) {{
                let _ = writeln!(f, "{{line}}");
            }}
        }}
        #[repr(C)] #[derive(Clone, Copy)] struct NvBufferSlice {{ ptr: *const u8, len: usize }}
        #[repr(C)] #[derive(Clone, Copy)] struct NvEventBatch {{ events: *const c_void, count: u32, payload: *const u8, payload_len: usize }}
        #[repr(C)] struct NvSurfaceApi {{
            create: unsafe extern "C" fn(u32) -> *mut c_void,
            destroy: unsafe extern "C" fn(*mut c_void),
            render: unsafe extern "C" fn(*mut c_void, u64) -> NvBufferSlice,
            dispatch_events: unsafe extern "C" fn(*mut c_void, NvEventBatch) -> u32,
            poll_work: Option<unsafe extern "C" fn(*mut c_void) -> u32>,
            set_wake_callback: Option<unsafe extern "C" fn(*mut c_void, Option<unsafe extern "C" fn(*mut c_void)>, *mut c_void)>,
        }}
        #[repr(C)] struct NvPublishOverride {{
            node_id: u32, mask: u32, background: u32, border_color: u32, border_radius: f32,
            opacity: f32, text_color: u32, translate_x: f32, translate_y: f32, scale_x: f32,
            scale_y: f32, rotate_deg: f32, origin_x: f32, origin_y: f32, rect_x: f32, rect_y: f32,
            rect_width: f32, rect_height: f32, clip_x: f32, clip_y: f32, clip_width: f32,
            clip_height: f32, clip_radius: f32, rotate_x: f32, rotate_y: f32, translate_z: f32,
            perspective: f32, perspective_origin_x: f32, perspective_origin_y: f32,
            transform_flags: u32, skew_x: f32, skew_y: f32,
        }}
        #[repr(C)] struct NvTickHookVtable {{
            struct_size: u32,
            priority: i32,
            demand: Option<unsafe extern "C" fn(*mut c_void, *mut u32) -> u32>,
            on_commit: Option<unsafe extern "C" fn(*mut c_void, *const c_void, *mut u32) -> u32>,
            tick: Option<unsafe extern "C" fn(*mut c_void, f32, u64, *mut u32) -> u32>,
            set_reduced_motion: Option<unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> u32>,
            has_publish_overrides: Option<unsafe extern "C" fn(*mut c_void) -> u32>,
            take_publish_dirty: Option<unsafe extern "C" fn(*mut c_void) -> u32>,
            collect_publish_overrides: Option<unsafe extern "C" fn(*mut c_void, *mut c_void, unsafe extern "C" fn(*mut c_void, *const NvPublishOverride), *const c_void, *const c_void)>,
            on_scene_reset: Option<unsafe extern "C" fn(*mut c_void)>,
            destroy: Option<unsafe extern "C" fn(*mut c_void)>,
            on_layout: *const c_void,
            on_scroll: *const c_void,
            bind_waker: Option<unsafe extern "C" fn(*mut c_void, unsafe extern "C" fn(*mut c_void), *mut c_void)>,
            set_compositor_anim_caps: *const c_void,
            collect_compositor_animations: *const c_void,
            on_clock: *const c_void,
        }}
        #[repr(C)] struct NvTickHookRegistrar {{
            ctx: *mut c_void,
            add: unsafe extern "C" fn(*mut c_void, *const NvTickHookVtable, *mut c_void) -> i32,
        }}
        #[repr(C)] struct NvTickHooksApi {{
            install: unsafe extern "C" fn(*mut c_void, *const NvTickHookRegistrar),
        }}
        unsafe impl Sync for NvSurfaceApi {{}}
        unsafe impl Sync for NvTickHooksApi {{}}

        struct AppState {{
            frame1: Vec<u8>,
            renders: u32,
        }}
        struct HookCtx {{
            tx: f32,
            active: bool,
        }}
        unsafe extern "C" fn hook_demand(ctx: *mut c_void, _: *mut u32) -> u32 {{
            let h = unsafe {{ &*ctx.cast::<HookCtx>() }};
            u32::from(h.active)
        }}
        unsafe extern "C" fn hook_tick(ctx: *mut c_void, dt: f32, _: u64, _: *mut u32) -> u32 {{
            let h = unsafe {{ &mut *ctx.cast::<HookCtx>() }};
            h.tx += dt * 112.0;
            if h.tx >= 56.0 {{
                h.tx = 56.0;
                h.active = false;
            }}
            u32::from(h.active)
        }}
        unsafe extern "C" fn hook_has_ov(_: *mut c_void) -> u32 {{ 1 }}
        unsafe extern "C" fn hook_collect(
            ctx: *mut c_void,
            sink: *mut c_void,
            emit: unsafe extern "C" fn(*mut c_void, *const NvPublishOverride),
            _: *const c_void,
            _: *const c_void,
        ) {{
            let h = unsafe {{ &*ctx.cast::<HookCtx>() }};
            let ov = NvPublishOverride {{
                node_id: {root_raw}u32, mask: 1 << 7, background: 0, border_color: 0,
                border_radius: 0.0, opacity: 1.0, text_color: 0, translate_x: h.tx,
                translate_y: 0.0, scale_x: 1.0, scale_y: 1.0, rotate_deg: 0.0, origin_x: 0.5,
                origin_y: 0.5, rect_x: 0.0, rect_y: 0.0, rect_width: 0.0, rect_height: 0.0,
                clip_x: 0.0, clip_y: 0.0, clip_width: 0.0, clip_height: 0.0, clip_radius: 0.0,
                rotate_x: 0.0, rotate_y: 0.0, translate_z: 0.0, perspective: 0.0,
                perspective_origin_x: 0.5, perspective_origin_y: 0.5, transform_flags: 0,
                skew_x: 0.0, skew_y: 0.0,
            }};
            unsafe {{ emit(sink, &raw const ov) }};
        }}
        unsafe extern "C" fn hook_destroy(ctx: *mut c_void) {{
            log("hook_destroy");
            drop(unsafe {{ Box::from_raw(ctx.cast::<HookCtx>()) }});
        }}
        unsafe extern "C" fn install(_: *mut c_void, reg: *const NvTickHookRegistrar) {{
            let vt = NvTickHookVtable {{
                struct_size: std::mem::size_of::<NvTickHookVtable>() as u32,
                priority: -90,
                demand: Some(hook_demand),
                on_commit: None,
                tick: Some(hook_tick),
                set_reduced_motion: None,
                has_publish_overrides: Some(hook_has_ov),
                take_publish_dirty: None,
                collect_publish_overrides: Some(hook_collect),
                on_scene_reset: None,
                destroy: Some(hook_destroy),
                on_layout: std::ptr::null(),
                on_scroll: std::ptr::null(),
                bind_waker: None,
                set_compositor_anim_caps: std::ptr::null(),
                collect_compositor_animations: std::ptr::null(),
                on_clock: std::ptr::null(),
            }};
            let ctx = Box::into_raw(Box::new(HookCtx {{ tx: -56.0, active: true }})).cast();
            let r = unsafe {{ &*reg }};
            assert_eq!(unsafe {{ (r.add)(r.ctx, &raw const vt, ctx) }}, 0);
        }}
        unsafe extern "C" fn create(_: u32) -> *mut c_void {{
            Box::into_raw(Box::new(AppState {{ frame1: vec!{frame1_lit}, renders: 0 }})).cast()
        }}
        unsafe extern "C" fn destroy(h: *mut c_void) {{
            log("surface_destroy");
            drop(unsafe {{ Box::from_raw(h.cast::<AppState>()) }});
        }}
        unsafe extern "C" fn render(h: *mut c_void, _: u64) -> NvBufferSlice {{
            let st = unsafe {{ &mut *h.cast::<AppState>() }};
            st.renders += 1;
            if st.renders == 1 {{
                NvBufferSlice {{ ptr: st.frame1.as_ptr(), len: st.frame1.len() }}
            }} else {{
                NvBufferSlice {{ ptr: std::ptr::null(), len: 0 }}
            }}
        }}
        unsafe extern "C" fn dispatch(_: *mut c_void, _: NvEventBatch) -> u32 {{ 0 }}

        static SURFACE: NvSurfaceApi = NvSurfaceApi {{ create, destroy, render, dispatch_events: dispatch, poll_work: None, set_wake_callback: None }};
        static TICK_HOOKS: NvTickHooksApi = NvTickHooksApi {{ install }};
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn nv_get_interface(id: u32) -> *const c_void {{
            match id {{
                8 => (&raw const SURFACE).cast(),
                10 => (&raw const TICK_HOOKS).cast(),
                _ => std::ptr::null(),
            }}
        }}
        "#,
        log = log_file.display(),
        root_raw = NodeId::ROOT.raw(),
    );

    let dylib = compile_test_cdylib(dir.path(), "skia_hot_tick_hooks_probe", &src);
    let slot = HotAppSlot::load(&dylib, SurfaceId::ROOT).expect("load hot slot");
    let mut session = DesktopSession::new(
        slot,
        SurfaceId::ROOT,
        Viewport { width: 320.0, height: 180.0, scale_factor: 1.0 },
        ColorRgba::rgb(15, 23, 42),
        false,
    );

    // Frame 0: cdylib tick hook's initial translate_x (-56.0) must be active immediately.
    session.ingest_frame().expect("frame 0 ingest");
    let tf0 = session
        .replica()
        .backend()
        .animated_transform(session.replica().store(), NodeId::ROOT)
        .expect("root animated transform");
    assert!(
        (tf0.translate_x - (-56.0)).abs() < 1e-3,
        "Frame 0 must apply cdylib NV_IFACE_TICK_HOOKS translate_x = -56.0, got {}",
        tf0.translate_x
    );
    assert!(session.needs_next_frame(), "active cdylib hook must request next frame");

    // Step 0.5s: translate_x advances from -56.0 to 0.0.
    assert!(session.tick_animations_dt(0.5));
    let tf1 = session
        .replica()
        .backend()
        .animated_transform(session.replica().store(), NodeId::ROOT)
        .expect("mid-flight transform");
    assert!(
        tf1.translate_x.abs() < 1e-2,
        "expected translate_x ~ 0.0 after 0.5s, got {}",
        tf1.translate_x
    );

    // Step another 0.5s: settles at +56.0 and goes Idle.
    assert!(!session.tick_animations_dt(0.5));
    let tf2 = session
        .replica()
        .backend()
        .animated_transform(session.replica().store(), NodeId::ROOT)
        .expect("settled transform");
    assert!(
        (tf2.translate_x - 56.0).abs() < 1e-2,
        "expected settled translate_x = 56.0, got {}",
        tf2.translate_x
    );

    // Reload: Gen 1 hook destroyed before Gen 1 surface_destroy, Gen 2 resets to -56.0.
    let gen2 = session
        .app_mut()
        .reload(&dylib, SurfaceId::ROOT)
        .expect("reload gen 2");
    assert_eq!(gen2, 2);
    session.ingest_frame().expect("gen 2 frame 0");
    let tf_reloaded = session
        .replica()
        .backend()
        .animated_transform(session.replica().store(), NodeId::ROOT)
        .expect("gen 2 transform");
    assert!(
        (tf_reloaded.translate_x - (-56.0)).abs() < 1e-2,
        "gen 2 must re-install tick hook starting at -56.0, got {}",
        tf_reloaded.translate_x
    );

    drop(session);

    let lines: Vec<String> = std::fs::read_to_string(&log_file)
        .expect("read lifecycle log")
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(
        lines,
        vec!["hook_destroy", "surface_destroy", "hook_destroy", "surface_destroy"],
        "DesktopSession<HotAppSlot> must destroy cdylib tick hooks strictly before surface.destroy"
    );
}
