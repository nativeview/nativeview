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
use nativeview_test_support::loader_common::{compile_test_cdylib, TempDirGuard, SHARED_ABI_DEFS};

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
        {SHARED_ABI_DEFS}
        use std::io::Write;
        const LOG: &str = r"{log}";
        fn log(line: &str) {{
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(LOG) {{
                let _ = writeln!(f, "{{line}}");
            }}
        }}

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
            emit: NvEmitPublishOverrideFn,
            _: NvEmitResourceOverrideFn,
            _: NvEmitSettledOverrideFn,
        ) {{
            let h = unsafe {{ &*ctx.cast::<HookCtx>() }};
            let ov = NvPublishOverride {{
                node_id: {root_raw}u32,
                mask: NV_OVERRIDE_TRANSLATE_X,
                translate_x: h.tx,
                ..NvPublishOverride::EMPTY
            }};
            unsafe {{ emit(sink, &raw const ov) }};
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
                ..NvTickHookVtable::EMPTY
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
                NvBufferSlice::EMPTY
            }}
        }}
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
        .reload(&dylib, SurfaceId::ROOT, 0, 1, &[])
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
