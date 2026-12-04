//! Regression tests for M2b-3/M2b-4 API readiness, direct `render_to_store`, Frame-0 panic
//! recovery, `RenderProbe::effects_run`, `ControlledSignal`, and modifier fault short-circuiting
//! (findings #15, #17, #18, #19, #20).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
use nativeview_engine::WakeBridge;
use nativeview_reactive::{
    create_child_scope, dispose_scope, in_scope, throw_ui_error, CopyProp, FlatStr, LocalSignal,
    Memo, SharedSignal, Signal,
};
use nativeview_store::{NodeId, Rgba};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Accessibility, AriaRole, DebugId, TextContent, Typography, Visual};
use nativeview_view::prelude::*;
use nativeview_view::with_component_mount;

#[test]
fn m2b_api_readiness_surface_text_view_props_and_reexports() {
    let wake_hits = Arc::new(AtomicUsize::new(0));
    let wh = Arc::clone(&wake_hits);
    let wake_bridge = Arc::new(WakeBridge::new());
    wake_bridge.set_sink(Arc::new(move || {
        wh.fetch_add(1, Ordering::SeqCst);
    }));

    let shared = SharedSignal::new(1u32);
    let shared_for_view = shared.clone();
    let txt_ref_h = Rc::new(RefCell::new(None::<NodeRef>));
    let trh = Rc::clone(&txt_ref_h);
    let press_hits = Rc::new(Cell::new(0u32));
    let ph = Rc::clone(&press_hits);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        with_component_mount(|| {
            let nref = use_node_ref();
            *trh.borrow_mut() = Some(nref);
            let flat = Signal::new(FlatStr::from("flat-read"));
            let read_flat: nativeview_reactive::ReadSignal<FlatStr> = flat.read_only();
            let memo_static = Memo::new(|| "memo-static");
            let memo_opt_static = Memo::new(|| Some("memo-opt-static"));
            let copy_static = CopyProp::from_static("copy-static");
            let copy_opt_static = CopyProp::from_static(Some("copy-opt-static"));
            let _shared_h = shared_for_view.subscribe();

            // Exercise `TextProp::MemoStaticStr -> OptTextProp` zero-box conversion.
            let text_prop: TextProp = memo_static.into_text_prop();
            let opt_from_text: OptTextProp = text_prop.into_opt_text_prop();
            assert!(matches!(opt_from_text, OptTextProp::MemoStaticStr(_)));

            Node::new()
                .child(
                    Text(read_flat)
                        .color(ColorRgba::rgb(10, 20, 30))
                        .font_size(18.0)
                        .opacity(0.75)
                        .aria(AriaProps::new().role(AriaRole::Heading).label(memo_static))
                        .node_ref(nref)
                        .debug_id(memo_opt_static)
                        .slot(copy_static)
                        .test_id(copy_opt_static)
                        .on_press(move |_| ph.set(ph.get() + 1))
                        .when(true, || table_fn(|_tx, _n| {}))
                        .when_table::<Visual, _, _>(true, || table_fn(|_tx, _n| {})),
                )
                .child(Node::new().test_id(read_flat))
        })
    });

    assert!(!surface.is_mounted());
    assert!(surface.has_dirty_work());
    surface.install_wake_bridge(Arc::clone(&wake_bridge));

    // Frame 1 `render_nv02_slice` returns non-empty bytes.
    let frame1 = surface.render_nv02_slice(FrameId(1));
    assert!(!frame1.is_empty());
    assert!(surface.is_mounted());

    // Frame 2 with no changes returns empty slice `&[]`!
    let frame2 = surface.render_nv02_slice(FrameId(2));
    assert!(frame2.is_empty());

    // `mark_dirty` / `set_external_dirty` / `has_dirty_work` / `store_mut` / `in_root_scope`
    surface.mark_dirty();
    assert!(surface.has_dirty_work());
    surface.set_external_dirty(false);
    assert!(!surface.has_dirty_work());
    let _store_mut_ref = surface.store_mut();
    surface.in_root_scope(|| {
        assert_eq!(
            nativeview_reactive::current_scope_id(),
            nativeview_reactive::ScopeId::ROOT
        );
    });

    // `install_wake_bridge` fires when `SharedSignal` writes!
    shared.set(2);
    assert!(wake_hits.load(Ordering::SeqCst) >= 1);

    // Verify `TextView` builders wrote every table directly onto the single leaf node.
    let txt_node = surface
        .run_in_runtime(|| txt_ref_h.borrow().expect("nref").get())
        .expect("mounted");
    assert_eq!(
        surface.store().row::<TextContent>(txt_node).text(),
        "flat-read"
    );
    assert_eq!(
        surface.store().row::<Typography>(txt_node).color(),
        Rgba::new(10, 20, 30, 255)
    );
    assert!((surface.store().row::<Typography>(txt_node).font_size() - 18.0).abs() < 1e-6);
    assert!((surface.store().row::<Visual>(txt_node).opacity() - 0.75).abs() < 1e-6);
    assert_eq!(
        surface.store().row::<Accessibility>(txt_node).role(),
        Some(AriaRole::Heading)
    );
    assert_eq!(
        surface.store().row::<Accessibility>(txt_node).label(),
        "memo-static"
    );
    assert_eq!(
        surface.store().row::<DebugId>(txt_node).id(),
        "memo-opt-static"
    );
    assert_eq!(
        surface.store().row::<DebugId>(txt_node).slot(),
        "copy-static"
    );
    assert_eq!(
        surface.store().row::<DebugId>(txt_node).test_id(),
        "copy-opt-static"
    );
}

#[test]
fn render_to_store_direct_frame0_panic_recovery_and_probe_effects_run() {
    // 1. Direct `render_to_store` preserves nodes, text, and styles without NV02 roundtrip.
    let store = ReactiveSurface::render_to_store(|| {
        Node::new()
            .style(TypedStyle::new().bg(ColorRgba::rgb(1, 2, 3)))
            .child(Text("direct-store"))
    });
    let root = store.children(NodeId::ROOT)[0];
    assert_eq!(
        store.row::<Visual>(root).background(),
        Rgba::new(1, 2, 3, 255)
    );
    let child = store.children(root)[0];
    assert_eq!(store.row::<TextContent>(child).text(), "direct-store");

    // 2. Frame-0 mount panic leaves `is_mounted() == false` and cleans up safely on drop.
    let mut panicking = ReactiveSurface::new(SurfaceId::from_raw_or_null(4), || -> Node {
        panic!("frame-0-root-panic");
    });
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = panicking.reconcile(FrameId(1));
    }));
    assert!(res.is_err());
    assert!(!panicking.is_mounted());
    assert!(!panicking.has_dirty_work());
    drop(panicking);

    // 3. `RenderProbe::effects_run` increments when reactive effects run.
    #[cfg(feature = "probe")]
    {
        let sig_h = Rc::new(RefCell::new(None::<Signal<f32>>));
        let sh = Rc::clone(&sig_h);
        let mut s = ReactiveSurface::new(SurfaceId::from_raw_or_null(5), move || {
            let op = Signal::new(1.0f32);
            *sh.borrow_mut() = Some(op);
            Node::new().opacity(op)
        });
        s.reconcile(FrameId(1));
        let after_1 = s.probe().effects_run;
        assert!(after_1 >= 1, "expected effects_run >= 1 on Frame 1");
        s.run_in_runtime(|| sig_h.borrow().expect("op").set(0.5));
        s.reconcile(FrameId(2));
        assert!(s.probe().effects_run > after_1);
    }
}

#[test]
fn controlled_signal_zero_clone_and_disposed_external_safety() {
    struct CountingClone {
        value: u32,
        clones: Rc<Cell<u32>>,
    }
    impl Clone for CountingClone {
        fn clone(&self) -> Self {
            self.clones.set(self.clones.get() + 1);
            Self {
                value: self.value,
                clones: Rc::clone(&self.clones),
            }
        }
    }

    let clones = Rc::new(Cell::new(0u32));
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || ());
    surface.reconcile(FrameId(1));

    surface.in_root_scope(|| {
        let child_scope = create_child_scope(nativeview_reactive::ScopeId::ROOT).expect("child");
        let ext_sig = LocalSignal::new_in_scope(
            child_scope,
            Some(CountingClone {
                value: 10,
                clones: Rc::clone(&clones),
            }),
        );
        let ctrl = use_controlled_signal(
            ext_sig.into_opt_prop(),
            CountingClone {
                value: 0,
                clones: Rc::clone(&clones),
            },
            None,
        );

        clones.set(0);
        assert!(ctrl.is_controlled());
        assert_eq!(clones.get(), 0, "is_controlled() must not clone external T");

        ctrl.set(CountingClone {
            value: 20,
            clones: Rc::clone(&clones),
        });
        assert_eq!(
            clones.get(),
            0,
            "set() while controlled must not clone external T"
        );

        // Dispose external signal's scope -> `is_controlled()` and `set()` must NOT panic!
        in_scope(nativeview_reactive::ScopeId::ROOT, || {
            dispose_scope(child_scope);
        });
        assert!(!ctrl.is_controlled());
        ctrl.set(CountingClone {
            value: 30,
            clones: Rc::clone(&clones),
        });
        assert_eq!(ctrl.get().value, 30);
    });
}

#[test]
fn modifier_list_and_tuple_stop_after_scope_fault() {
    let list_second_ran = Rc::new(Cell::new(false));
    let tuple_second_ran = Rc::new(Cell::new(false));
    let lsr = Rc::clone(&list_second_ran);
    let tsr = Rc::clone(&tuple_second_ran);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        Node::new()
            .child(ErrorBoundary::new(
                move || {
                    let lsr = Rc::clone(&lsr);
                    let mods = ModifierList::new()
                        .with(table_fn(|_tx, _n| throw_ui_error("mod-list-fault")))
                        .with(table_fn(move |_tx, _n| lsr.set(true)));
                    Node::new().with(mods)
                },
                |_, _| Text("list-fb"),
            ))
            .child(ErrorBoundary::new(
                move || {
                    let tsr = Rc::clone(&tsr);
                    Node::new().with((
                        table_fn(|_tx, _n| throw_ui_error("tuple-fault")),
                        table_fn(move |_tx, _n| tsr.set(true)),
                    ))
                },
                |_, _| Text("tuple-fb"),
            ))
    });

    surface.reconcile(FrameId(1));
    assert!(
        !list_second_ran.get(),
        "ModifierList must stop applying modifiers after scope faults"
    );
    assert!(
        !tuple_second_ran.get(),
        "tuple Modifier must stop applying modifiers after scope faults"
    );
}
