//! Adversarial review regression tests for `NvApp` hooks, emitted events, post-mount state
//! hydration, and `ReactiveStateFile` corruption handling (Findings #5, #6, #7, #8, #18).

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{
    BinWriter, FrameId, NodeId, NvGestureDisposition, NvIntrinsicSize, NvSizeConstraints,
    SurfaceId,
};
use nativeview_app::prelude::*;
use nativeview_app::{
    PersistenceError, ReactiveAppSpec, ReactiveMultiSurfaceApp, ReactiveMultiSurfaceNvApp,
    ReactiveRuntimeApp, ReactiveStateFile, ReactiveSurfaceApp, StateFile, SurfaceMountCtx,
};
use nativeview_engine::{AppFrame, NvApp, RuntimeApp};
use nativeview_reactive::Signal;
use nativeview_tables::tables::TextContent;

// ---------------------------------------------------------------------------
// #5 & #8: ReactiveMultiSurfaceNvApp::drain_emitted_events + hooks enter runtime
// ---------------------------------------------------------------------------

struct EmittingMultiApp;

impl ReactiveMultiSurfaceApp for EmittingMultiApp {
    fn mount_surface(ctx: SurfaceMountCtx) -> AnyView {
        use_host_events().emit_custom(NodeId::ROOT, "route_mounted", ctx.surface_key().as_bytes());
        let sig = Signal::new(123i32);
        nativeview_reactive::provide_context_in_scope(ScopeId::ROOT, sig);
        AnyView::new(Node::new())
    }

    fn default_surface_key(_surface_id: SurfaceId) -> &'static str {
        "dashboard"
    }

    fn measure(
        _surface: &mut ReactiveSurface,
        constraints: NvSizeConstraints,
    ) -> NvIntrinsicSize {
        let sig = nativeview_reactive::try_use_context::<Signal<i32>>().expect("sig ctx");
        let w = (sig.get() as f32).clamp(constraints.min_w, constraints.max_w);
        NvIntrinsicSize {
            width: w,
            height: constraints.min_h,
        }
    }

    fn hit_test(
        _surface: &mut ReactiveSurface,
        _x: f32,
        _y: f32,
        _pointer_phase: u8,
    ) -> NvGestureDisposition {
        let sig = nativeview_reactive::try_use_context::<Signal<i32>>().expect("sig ctx");
        assert_eq!(sig.get(), 123);
        NvGestureDisposition::Claim
    }
}

#[test]
fn reactive_multi_surface_nv_app_drains_emitted_events_and_enters_runtime_in_hooks() {
    let mut app = ReactiveMultiSurfaceNvApp::<EmittingMultiApp>::create(SurfaceId::ROOT);
    assert!(!app.render(FrameId(1)).is_empty());

    let emitted = app.drain_emitted_events();
    assert_eq!(emitted.len(), 1);
    let ev = emitted.iter().next().expect("1 event");
    assert!(ev.is_custom());
    assert_eq!(ev.custom_name(), "route_mounted");
    assert_eq!(ev.custom_data(), b"dashboard");
    assert!(app.drain_emitted_events().is_empty());

    let sz = app.measure(NvSizeConstraints {
        min_w: 10.0,
        max_w: 500.0,
        min_h: 20.0,
        max_h: 400.0,
    });
    assert_eq!((sz.width, sz.height), (123.0, 20.0));
    assert_eq!(app.hit_test(5.0, 5.0, 0), NvGestureDisposition::Claim);

    // `NvApp::set_color_scheme` and `NvApp::set_scale_factor` forward into ReactiveRuntimeApp traits.
    assert!(app.set_color_scheme(nativeview_abi::ColorScheme::Dark));
    assert!(!app.set_color_scheme(nativeview_abi::ColorScheme::Dark));
    assert_eq!(
        app.surface()
            .run_in_runtime(|| app.runtime_app().traits().peek::<nativeview_abi::ColorScheme>()),
        nativeview_abi::ColorScheme::Dark
    );
    assert!(app.set_scale_factor(2.5));
    assert!(!app.set_scale_factor(2.5));
    assert!(!app.set_scale_factor(f32::NAN));
    assert!(
        (app.surface()
            .run_in_runtime(|| app.runtime_app().traits().peek::<nativeview_interop::traits::ScaleFactor>())
            - 2.5)
            .abs()
            < 1e-6
    );
}

// ---------------------------------------------------------------------------
// #6 & #18: Post-mount restore_state live hydration + volatile-only persisted short-circuit
// ---------------------------------------------------------------------------

#[test]
fn post_mount_restore_state_hydrates_live_signals_and_reruns_effects() {
    let make_app = || {
        let effect_log = Rc::new(RefCell::new(Vec::<(i32, String)>::new()));
        let count_h = Rc::new(RefCell::new(None::<Signal<i32>>));
        let title_h = Rc::new(RefCell::new(None::<Signal<FlatStr>>));
        let el = Rc::clone(&effect_log);
        let ch = Rc::clone(&count_h);
        let th = Rc::clone(&title_h);

        let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
            let count = Signal::persisted("counter", 0i32);
            let title = Signal::persisted("title", FlatStr::from("init"));
            *ch.borrow_mut() = Some(count);
            *th.borrow_mut() = Some(title);
            create_effect(move || {
                let s = title.try_with(|s| s.to_owned()).unwrap_or_default();
                el.borrow_mut().push((count.get(), s));
            });
            Node::new().child(Text(title))
        });
        (app, effect_log, count_h, title_h)
    };

    // App 1: mount, mutate signals, capture snapshot.
    let (mut app1, _, c1, t1) = make_app();
    let _ = app1.render_frame(FrameId(1));
    app1.surface().run_in_runtime(|| {
        c1.borrow().unwrap().set(42);
        t1.borrow().unwrap().set_str("restored");
    });
    let snap = app1.snapshot_all_state().to_vec();
    assert_eq!(app1.snapshot_all_state(), snap.as_slice());

    // App 2: mount FIRST with defaults (0, "init"), THEN call restore_state POST-MOUNT!
    let (mut app2, log2, c2, _) = make_app();
    let _ = app2.render_frame(FrameId(1));
    assert_eq!(log2.borrow().as_slice(), &[(0, "init".to_owned())]);

    app2.restore_state(&snap).expect("post-mount restore");
    assert!(matches!(app2.render_frame(FrameId(2)), AppFrame::Direct { .. }));

    assert_eq!(
        app2.surface().run_in_runtime(|| c2.borrow().unwrap().get()),
        42
    );
    assert_eq!(
        log2.borrow().as_slice(),
        &[(0, "init".to_owned()), (42, "restored".to_owned())]
    );
    let root_child = app2.surface().store().children(NodeId::ROOT)[0];
    let text_node = app2.surface().store().children(root_child)[0];
    assert_eq!(
        app2.surface().store().row::<TextContent>(text_node).text(),
        "restored"
    );
    assert_eq!(app2.hydration_report().adopted, 2);

    // Corrupt post-mount restore records last_state_error and preserves live values.
    assert!(app2.restore_state_checked(b"BAD_SNAPSHOT").is_err());
    assert!(app2.last_state_error().is_some());
    assert_eq!(
        app2.surface().run_in_runtime(|| c2.borrow().unwrap().get()),
        42
    );
}

#[test]
fn snapshot_persisted_short_circuits_when_only_volatile_slots_exist() {
    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || {
        let _v = Signal::new(99i32).volatile();
        Node::new()
    });
    let _ = app.render_frame(FrameId(1));
    assert!(app.snapshot_persisted_state().is_empty());
    assert!(!app.snapshot_all_state().is_empty());
}

// ---------------------------------------------------------------------------
// #7: ReactiveStateFile outer-envelope corruption + load_from_state_file(&mut StateFile)
// ---------------------------------------------------------------------------

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn state_file_reports_corrupt_outer_envelope_and_quarantines_inner_slab() {
    let dir = std::env::temp_dir().join(format!(
        "nv_app_review_sf_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let path = dir.join("state.nv");

    // 1. Corrupt outer NV_STATE envelope -> load_into_surface returns Err(Corrupt) once.
    std::fs::write(&path, b"GARBAGE_OUTER_ENVELOPE_BYTES_123456").expect("write");
    let mut store = ReactiveStateFile::open(&path, 1).expect("open");
    let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, Node::new);
    assert!(matches!(
        store.load_into_surface(app.surface()),
        Err(PersistenceError::Corrupt(_))
    ));
    assert!(!store.load_into_surface(app.surface()).expect("second"));

    // 2. Corrupt outer envelope -> load_into_app returns Err(Corrupt).
    std::fs::write(&path, b"GARBAGE_OUTER_ENVELOPE_BYTES_789012").expect("write");
    let mut store2 = ReactiveStateFile::open(&path, 1).expect("open 2");
    let mut app2 = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, Node::new);
    assert!(matches!(
        store2.load_into_app(&mut app2),
        Err(PersistenceError::Corrupt(_))
    ));

    // 3. save_app clears unreported outer corruption flag.
    std::fs::write(&path, b"GARBAGE_OUTER_ENVELOPE_BYTES_345678").expect("write");
    let mut store3 = ReactiveStateFile::open(&path, 1).expect("open 3");
    let mut app3 = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || {
        let _s = Signal::persisted("k", 7i32);
        Node::new()
    });
    let _ = app3.render_frame(FrameId(1));
    store3.save_app(&app3).expect("save clears corrupt flag");
    assert!(store3.load_into_app(&mut app3).expect("load after save"));

    // 4. Direct ReactiveRuntimeApp::load_from_state_file(&mut StateFile) quarantines inner NVSS
    //    corruption and records last_state_error.
    let mut raw_sf = StateFile::open(&path, 1).expect("open raw");
    raw_sf
        .save(b"INVALID_INNER_NVSS_SLAB_BYTES")
        .expect("save bad inner");
    let mut app4 = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, Node::new);
    assert!(matches!(
        app4.load_from_state_file(&mut raw_sf),
        Err(PersistenceError::Corrupt(_))
    ));
    assert!(app4.last_state_error().is_some());
    assert!(raw_sf.recovery_stats().recovered_from_corrupt);

    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// #8: ReactiveSurfaceApp hooks enter ReactiveRuntime
// ---------------------------------------------------------------------------

struct HookRuntimeSpec;

impl ReactiveAppSpec for HookRuntimeSpec {
    fn create_surface(surface_id: SurfaceId) -> ReactiveSurface {
        ReactiveSurface::new(surface_id, || {
            let status = Signal::new(FlatStr::from("idle"));
            nativeview_reactive::provide_context_in_scope(ScopeId::ROOT, status);
            Node::new().child(Text(status))
        })
    }

    fn on_command(_surface: &mut ReactiveSurface, name: &str, _payload: &[u8]) -> bool {
        let status = nativeview_reactive::try_use_context::<Signal<FlatStr>>().expect("status");
        status.set_str(&format!("cmd:{name}"));
        true
    }

    fn on_props_changed(_surface: &mut ReactiveSurface, props: &HostProps) {
        let status = nativeview_reactive::try_use_context::<Signal<FlatStr>>().expect("status");
        if let Some(v) = props.get_str("mode") {
            status.set_str(&format!("prop:{v}"));
        }
    }

    fn measure(
        _surface: &mut ReactiveSurface,
        constraints: NvSizeConstraints,
    ) -> NvIntrinsicSize {
        let status = nativeview_reactive::try_use_context::<Signal<FlatStr>>().expect("status");
        let len = status.try_with(|s| s.len()).unwrap_or(0) as f32;
        NvIntrinsicSize {
            width: len.clamp(constraints.min_w, constraints.max_w),
            height: constraints.min_h,
        }
    }

    fn hit_test(
        _surface: &mut ReactiveSurface,
        _x: f32,
        _y: f32,
        _pointer_phase: u8,
    ) -> NvGestureDisposition {
        let status = nativeview_reactive::try_use_context::<Signal<FlatStr>>().expect("status");
        assert!(!status.try_with(|s| s.is_empty()).unwrap_or(true));
        NvGestureDisposition::Claim
    }
}

#[test]
fn reactive_surface_app_hooks_enter_reactive_runtime() {
    let mut app = ReactiveSurfaceApp::<HookRuntimeSpec>::create(SurfaceId::ROOT);
    let _ = app.render(FrameId(1));

    let read_text = |app: &ReactiveSurfaceApp<HookRuntimeSpec>| -> String {
        let store = app.surface().store();
        let child = store.children(NodeId::ROOT)[0];
        let txt = store.children(child)[0];
        store.row::<TextContent>(txt).text().to_owned()
    };

    assert!(app.dispatch_command_binary("reload", b""));
    let _ = app.render(FrameId(2));
    assert_eq!(read_text(&app), "cmd:reload");

    let mut w = BinWriter::new();
    w.map(|m| {
        m.key("mode").str("compact");
    });
    assert!(app.set_props_binary(&w.finish().expect("map")).expect("set"));
    let _ = app.render(FrameId(3));
    assert_eq!(read_text(&app), "prop:compact");

    let sz = app.measure(NvSizeConstraints {
        min_w: 1.0,
        max_w: 100.0,
        min_h: 5.0,
        max_h: 50.0,
    });
    assert_eq!(sz.width, "prop:compact".len() as f32);
    assert_eq!(app.hit_test(1.0, 1.0, 0), NvGestureDisposition::Claim);
}

#[inline(never)]
fn app_v1_view() -> (Node, Signal<i32>, u32) {
    let l = line!() + 1;
    let count = Signal::new(0i32);
    let view = Node::new().child(Text(move || format!("count={}", count.get())));
    (view, count, l)
}

// Simulated 12 lines inserted above the component (e.g. a newly generated `recipe!`).
//
//
//
//
//
//
//
//
//
//
//

#[inline(never)]
fn app_v2_view_shifted() -> (Node, Signal<i32>, u32) {
    let l = line!() + 1;
    let count = Signal::new(0i32);
    let view = Node::new().child(Text(move || format!("count={}", count.get())));
    (view, count, l)
}

#[test]
fn reactive_runtime_app_preserves_signal_state_across_line_shifted_tier2_swap() {
    use nativeview_abi::codec::NvEncode;
    use nativeview_reactive::{attach_place_remap, FilePlaceRemap, PlaceHunk, PlaceRemap};

    let mut g1 = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || {
        let (node, sig, line) = app_v1_view();
        nativeview_reactive::provide_context_in_scope(ScopeId::ROOT, (sig, line));
        node
    });
    let _ = g1.reconcile(FrameId(1));
    let g1_line = g1.in_root_scope(|| {
        let (sig, line) = nativeview_reactive::try_use_context::<(Signal<i32>, u32)>().unwrap();
        sig.set(77);
        line
    });
    let _ = g1.reconcile(FrameId(2));
    let snap = g1.snapshot_state().expect("snap").to_vec();

    // Determine Gen 2's shifted line.
    let g2_line = {
        let mut probe = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || {
            let (node, sig, line) = app_v2_view_shifted();
            nativeview_reactive::provide_context_in_scope(ScopeId::ROOT, (sig, line));
            node
        });
        let _ = probe.reconcile(FrameId(1));
        probe.in_root_scope(|| nativeview_reactive::try_use_context::<(Signal<i32>, u32)>().unwrap().1)
    };
    assert!(g2_line > g1_line + 10);

    let remap = PlaceRemap {
        files: vec![FilePlaceRemap {
            file: file!().replace('\\', "/"),
            hunks: vec![PlaceHunk {
                new_start_line: g1_line,
                new_start_col: 1,
                new_end_line: g2_line,
                new_end_col: 1,
                old_start_line: g1_line,
                old_start_col: 1,
                old_end_line: g1_line,
                old_end_col: 1,
            }],
            moves: Vec::new(),
            ambiguous: false,
        }],
    };
    let remapped_snap =
        attach_place_remap(&snap, &remap.encode_to_vec().unwrap()).expect("attach remap");

    let mut g2 = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || {
        let (node, sig, line) = app_v2_view_shifted();
        nativeview_reactive::provide_context_in_scope(ScopeId::ROOT, (sig, line));
        node
    });
    g2.restore_state(&remapped_snap).expect("restore remapped snapshot");
    let _ = g2.reconcile(FrameId(1));

    let store = g2.surface().store();
    let root_child = store.children(NodeId::ROOT)[0];
    let text_node = store.children(root_child)[0];
    assert_eq!(store.row::<TextContent>(text_node).text(), "count=77");
}
