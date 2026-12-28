//! Regression tests for style override, surface lifecycle, post-mount hooks, events,
//! and `use_node_rect` coordination (findings #5, #8, #9, #10, #11, #20).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use nativeview_abi::{
    ColorRgba, EventBatchBuf, EventFlags, FrameId, InteractionEvent, LayoutEvent, SurfaceId,
    TimestampUs, NV_TABLE_LAYOUT,
};
use nativeview_engine::LayoutRect;
use nativeview_reactive::{throw_ui_error, try_use_context, LocalSignal, Signal, SuspenseContext};
use nativeview_store::{NodeId, Rgba};
use nativeview_style::{tw, TypedStyle, STYLE_COLOR_BG};
use nativeview_tables::tables::{
    Layout, OverflowAnchor, OverscrollBehavior, Scroll, ScrollAxes, Scrollbars, TextContent, Visual,
};
use nativeview_view::prelude::*;

#[test]
fn style_override_mask_static_modifiers_scroll_props_and_prev_overrides() {
    let red = ColorRgba::rgb(255, 0, 0);

    // Module modifier that marks `STYLE_COLOR_BG` WITHOUT writing `Visual::background`, proving
    // static `.style(...)` MUST respect the override and leave `Visual::background` untouched!
    struct MaskOnlyBgMod;
    impl Modifier for MaskOnlyBgMod {
        fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
            cx.mark_style_override_color_channels(node, STYLE_COLOR_BG);
        }
    }

    struct ClearOverridesMod;
    impl Modifier for ClearOverridesMod {
        fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
            cx.clear_style_overrides(node);
        }
    }

    let static_ref_h = Rc::new(RefCell::new(None::<NodeRef>));
    let scroll_ref_h = Rc::new(RefCell::new(None::<NodeRef>));
    let srh = Rc::clone(&static_ref_h);
    let scrh = Rc::clone(&scroll_ref_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let static_ref = use_node_ref();
        let scroll_ref = use_node_ref();
        *srh.borrow_mut() = Some(static_ref);
        *scrh.borrow_mut() = Some(scroll_ref);

        Node::new()
            .child(
                // Static `.style(...)` + module modifier marking `STYLE_COLOR_BG`
                Node::new()
                    .node_ref(static_ref)
                    .style(TypedStyle::new().bg(red).padding(8.0))
                    .with(MaskOnlyBgMod),
            )
            .child(
                // `ScrollProps` protects overscroll_x/y and overflow_anchor from static `.style`
                Node::new()
                    .node_ref(scroll_ref)
                    .style(
                        TypedStyle::new()
                            .scrollbar_none()
                            .overscroll_behavior_x(OverscrollBehavior::Contain)
                            .overscroll_behavior_y(OverscrollBehavior::Contain)
                            .overflow_anchor(OverflowAnchor::Auto),
                    )
                    .with(
                        ScrollProps::new()
                            .scrollbars(Scrollbars::Always)
                            .overscroll_behavior_x(OverscrollBehavior::None)
                            .overscroll_behavior_y(OverscrollBehavior::None)
                            .overflow_anchor(OverflowAnchor::None),
                    ),
            )
    });

    surface.reconcile(FrameId(1));
    let static_node = surface
        .run_in_runtime(|| static_ref_h.borrow().expect("sref").get())
        .expect("mounted");
    let scroll_node = surface
        .run_in_runtime(|| scroll_ref_h.borrow().expect("scref").get())
        .expect("mounted");

    // 1. Static `.style(...)` must NOT write Visual::background when `MaskOnlyBgMod` masked it.
    assert_eq!(
        surface
            .store()
            .try_row::<Visual>(static_node)
            .map(|v| v.background()),
        None
    );

    // 2. `ScrollProps` overrides must win over static `.style(...)`.
    let scroll_row = surface.store().row::<Scroll>(scroll_node);
    assert_eq!(scroll_row.scrollbars(), Scrollbars::Always);
    assert_eq!(scroll_row.overscroll_behavior_x(), OverscrollBehavior::None);
    assert_eq!(scroll_row.overscroll_behavior_y(), OverscrollBehavior::None);
    assert_eq!(scroll_row.overflow_anchor(), OverflowAnchor::None);

    // 3. `prev_overrides` re-applies bg when override mask is cleared and same style re-runs.
    let style_sig2_h = Rc::new(RefCell::new(None::<LocalSignal<TypedStyle>>));
    let unmask_h = Rc::new(RefCell::new(None::<Signal<bool>>));
    let node2_h = Rc::new(RefCell::new(None::<NodeRef>));
    let s2 = Rc::clone(&style_sig2_h);
    let u2 = Rc::clone(&unmask_h);
    let n2 = Rc::clone(&node2_h);

    let mut s_prev = ReactiveSurface::new(SurfaceId::from_raw_or_null(9), move || {
        let style_sig = LocalSignal::new(TypedStyle::new().bg(red));
        let unmask = Signal::new(false);
        let nref = use_node_ref();
        *s2.borrow_mut() = Some(style_sig);
        *u2.borrow_mut() = Some(unmask);
        *n2.borrow_mut() = Some(nref);
        Node::new()
            .node_ref(nref)
            .with(MaskOnlyBgMod)
            .when(unmask, || ClearOverridesMod)
            .style(style_sig)
    });
    s_prev.reconcile(FrameId(1));
    let target2 = s_prev
        .run_in_runtime(|| node2_h.borrow().expect("n2").get())
        .expect("mounted");
    assert_eq!(
        s_prev
            .store()
            .try_row::<Visual>(target2)
            .map(|v| v.background()),
        None
    );

    // Clear override AND re-emit the exact same `TypedStyle::new().bg(red)`!
    s_prev.run_in_runtime(|| {
        unmask_h.borrow().expect("u2").set(true);
        style_sig2_h
            .borrow()
            .expect("s2")
            .set(TypedStyle::new().bg(red));
    });
    s_prev.reconcile(FrameId(2));
    assert_eq!(
        s_prev.store().row::<Visual>(target2).background(),
        Rgba::new(255, 0, 0, 255)
    );
}

#[test]
fn frame0_dirty_parents_post_mount_panic_boundary_and_cascading_hooks() {
    let connected_in_effect = Rc::new(Cell::new(false));
    let cie = Rc::clone(&connected_in_effect);
    let stage = Rc::new(RefCell::new(None::<Signal<u32>>));
    let st = Rc::clone(&stage);

    struct RegisterHook(Box<dyn FnOnce(&mut nativeview_store::Transaction<'_>)>);
    impl Modifier for RegisterHook {
        fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
            cx.on_node_post_mount(node, self.0);
        }
    }

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let s = Signal::new(0u32);
        *st.borrow_mut() = Some(s);

        Node::new()
            // 1. Dynamic child on Frame 0: `dirty_parents` commits before effects run!
            .child(Show::new(true, Node::new))
            .child(Node::new().with(table_effect(s, move |tx, n, _: &u32| {
                cie.set(tx.store().is_connected(n));
            })))
            // 2. Post-mount hook panic inside ErrorBoundary routes to fallback in SAME frame!
            .child(ErrorBoundary::new(
                || {
                    Node::new().with(RegisterHook(Box::new(|_tx| {
                        panic!("post-mount boom");
                    })))
                },
                |_report, _reset| Text("post-mount-recovered"),
            ))
            // 3. Cascading post-mount hooks settle within `MAX_FLUSH_PASSES` in Frame 1!
            .child(Node::new().with(RegisterHook(Box::new(move |_tx| {
                s.set(1);
            }))))
            .child(Show::new(
                move || s.get() >= 1,
                move || {
                    Node::new().with(RegisterHook(Box::new(move |_tx| {
                        s.set(2);
                    })))
                },
            ))
            .child(Text(move || format!("stage={}", s.get())))
    });

    surface.reconcile(FrameId(1));
    assert!(connected_in_effect.get());

    let root = surface.store().children(NodeId::ROOT)[0];
    let kids = surface.store().children(root);
    assert_eq!(
        surface.store().row::<TextContent>(kids[2]).text(),
        "post-mount-recovered"
    );
    let last_kid = *kids.last().expect("stage text");
    assert_eq!(
        surface.store().row::<TextContent>(last_kid).text(),
        "stage=2"
    );
}

#[test]
fn wait_for_work_ready_immediately_after_surface_new() {
    let surface = ReactiveSurface::new(SurfaceId::ROOT, || Text("frame-1"));
    assert!(surface.has_dirty_work());
    let waker = Waker::noop();
    let mut cx = Context::from_waker(waker);
    let mut fut = std::pin::pin!(surface.wait_for_work());
    assert!(
        matches!(fut.as_mut().poll(&mut cx), Poll::Ready(())),
        "wait_for_work() must resolve immediately before Frame 1 reconcile"
    );
}

#[test]
fn event_registry_faulted_listener_does_not_suppress_global_key_target() {
    let sibling_hits = Rc::new(Cell::new(0u32));
    let sh = Rc::clone(&sibling_hits);
    let tref_h = Rc::new(RefCell::new(None::<NodeRef>));
    let tr = Rc::clone(&tref_h);

    let mut s2 = ReactiveSurface::new(SurfaceId::from_raw_or_null(2), move || {
        let tref = use_node_ref();
        let show_target = Signal::new(true);
        *tr.borrow_mut() = Some(tref);
        Node::new()
            .child(
                Node::new()
                    .global_key_target(true)
                    .on_key(InteractionEvent::KeyDown, move |_| {
                        sh.set(sh.get() + 1);
                    }),
            )
            .child(Show::new(show_target, move || {
                Node::new()
                    .node_ref(tref)
                    .on_key(InteractionEvent::KeyDown, |cx| {
                        cx.stop_propagation();
                        throw_ui_error("fault-target-scope");
                    })
            }))
    });
    s2.reconcile(FrameId(1));
    let target = s2
        .run_in_runtime(|| tref_h.borrow().expect("tref").get())
        .expect("mounted");
    let mut batch = EventBatchBuf::new();
    batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::from_raw_or_null(2), node: target, timestamp: TimestampUs(1), key: "x", code: "KeyX", flags: EventFlags::EMPTY, key_code: 0 });

    // First dispatch runs target listener -> faults its scope.
    assert!(s2.dispatch_events(batch.as_validated()));
    assert_eq!(sibling_hits.get(), 0);
    // Second dispatch: target's listener scope is faulted (`ran_any == false`) -> MUST fall back
    // to sibling `global_key_target`!
    assert!(s2.dispatch_events(batch.as_validated()));
    assert_eq!(sibling_hits.get(), 1);
}

#[test]
fn use_node_rect_coordinates_layout_listeners_lifo_cleanup_and_connected_gate() {
    let show_layout_h = Rc::new(RefCell::new(None::<Signal<bool>>));
    let show_obs_h = Rc::new(RefCell::new(None::<Signal<bool>>));
    let node_ref_h = Rc::new(RefCell::new(None::<NodeRef>));
    let rect_h = Rc::new(RefCell::new(
        None::<nativeview_reactive::ReadSignal<Option<LayoutRect>>>,
    ));
    let susp_ctx_h = Rc::new(RefCell::new(None::<SuspenseContext>));

    let slh = Rc::clone(&show_layout_h);
    let soh = Rc::clone(&show_obs_h);
    let nrh = Rc::clone(&node_ref_h);
    let rh = Rc::clone(&rect_h);
    let sch = Rc::clone(&susp_ctx_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let show_layout = Signal::new(true);
        let show_obs = Signal::new(true);
        let nref = use_node_ref();
        *slh.borrow_mut() = Some(show_layout);
        *soh.borrow_mut() = Some(show_obs);
        *nrh.borrow_mut() = Some(nref);

        Node::new()
            .child(SuspenseBoundary::new(
                Node::new()
                    .node_ref(nref)
                    .with(table_fn(move |_tx, _n| {
                        *sch.borrow_mut() = try_use_context::<SuspenseContext>();
                    }))
                    .when(show_layout, || TypedEventModifier::<Layout> {
                        event: LayoutEvent::Layout,
                        listener: Rc::new(|_| {}),
                    }),
                || Text("suspended"),
            ))
            .child(Show::new(show_obs, move || {
                let r = use_node_rect(nref);
                *rh.borrow_mut() = Some(r);
            }))
    });

    surface.reconcile(FrameId(1));
    let node = surface
        .run_in_runtime(|| node_ref_h.borrow().expect("nref").get())
        .expect("mounted");
    assert!(surface
        .store()
        .row::<Layout>(node)
        .listeners()
        .contains(LayoutEvent::Layout));

    // 1. Removing `.when(show_layout)` listener MUST NOT clobber `LayoutEvent::Layout` while
    //    `use_node_rect` is still active!
    surface.run_in_runtime(|| show_layout_h.borrow().expect("sl").set(false));
    surface.reconcile(FrameId(2));
    assert!(
        surface
            .store()
            .row::<Layout>(node)
            .listeners()
            .contains(LayoutEvent::Layout),
        "removing EventRegistry Layout listener must preserve LayoutEvent::Layout for use_node_rect"
    );

    // 2. While node is disconnected via SuspenseBoundary, `LayoutEvent::Layout` must NOT update rect!
    let guard = surface.run_in_runtime(|| susp_ctx_h.borrow().as_ref().expect("sc").suspend());
    surface.reconcile(FrameId(3));
    let mut batch = EventBatchBuf::new();
    batch.push_table_event(nativeview_abi::TableEventInput { table: NV_TABLE_LAYOUT, surface: SurfaceId::ROOT, node, timestamp: TimestampUs(1), flags: EventFlags::EMPTY, payload: [
        10f32.to_bits(),
        20f32.to_bits(),
        30f32.to_bits(),
        40f32.to_bits(),
        0,
        0,
    ] }, LayoutEvent::Layout.event_id(), &[]);
    assert!(!surface.dispatch_events(batch.as_validated()));
    surface.run_in_runtime(|| {
        assert_eq!(rect_h.borrow().expect("rect").get(), None);
    });

    // Reconnect node -> `LayoutEvent::Layout` now updates rect!
    surface.run_in_runtime(|| drop(guard));
    surface.reconcile(FrameId(4));
    assert!(surface.dispatch_events(batch.as_validated()));
    surface.run_in_runtime(|| {
        assert_eq!(
            rect_h.borrow().expect("rect").get(),
            Some(LayoutRect {
                x: 10.0,
                y: 20.0,
                width: 30.0,
                height: 40.0,
            })
        );
    });

    // 3. Disposing the last `use_node_rect` observer clears `LayoutEvent::Layout` from `Layout::LISTENERS`!
    surface.run_in_runtime(|| show_obs_h.borrow().expect("so").set(false));
    surface.reconcile(FrameId(5));
    assert!(
        !surface
            .store()
            .row::<Layout>(node)
            .listeners()
            .contains(LayoutEvent::Layout),
        "disposing last use_node_rect observer must clear LayoutEvent::Layout"
    );

    // 4. Same-scope LIFO disposal of `NodeRef` + `use_node_rect` must NOT panic!
    let mut lifo = ReactiveSurface::new(SurfaceId::from_raw_or_null(3), || {
        let r = use_node_ref();
        let _rect = use_node_rect(r);
        Node::new().node_ref(r)
    });
    lifo.reconcile(FrameId(1));
    drop(lifo);
}

#[test]
fn scroll_props_scrollbars_overrides_tw_class_and_reactive_class_clear() {
    let toggle_h = Rc::new(RefCell::new(None::<Signal<bool>>));
    let plain_ref_h = Rc::new(RefCell::new(None::<NodeRef>));
    let overridden_ref_h = Rc::new(RefCell::new(None::<NodeRef>));
    let th = Rc::clone(&toggle_h);
    let prh = Rc::clone(&plain_ref_h);
    let orh = Rc::clone(&overridden_ref_h);

    let mut surface = ReactiveSurface::new(SurfaceId::from_raw_or_null(14), move || {
        let hide_bars = Signal::new(true);
        let plain_ref = use_node_ref();
        let overridden_ref = use_node_ref();
        *th.borrow_mut() = Some(hide_bars);
        *prh.borrow_mut() = Some(plain_ref);
        *orh.borrow_mut() = Some(overridden_ref);

        Node::new()
            .child(
                // Reactive `tw!("overflow-x-auto scrollbar-none")` without `ScrollProps::scrollbars`.
                Node::new().node_ref(plain_ref).class(move || {
                    if hide_bars.get() {
                        tw!("overflow-x-auto scrollbar-none")
                    } else {
                        tw!("overflow-x-auto")
                    }
                }),
            )
            .child(
                // Explicit `ScrollProps::new().scrollbars(Scrollbars::Always)` must win over
                // `tw!("overflow-x-auto scrollbar-none")` both on mount and across reactive switches.
                Node::new()
                    .node_ref(overridden_ref)
                    .class(move || {
                        if hide_bars.get() {
                            tw!("overflow-x-auto scrollbar-none")
                        } else {
                            tw!("overflow-x-auto")
                        }
                    })
                    .with(ScrollProps::new().scrollbars(Scrollbars::Always)),
            )
    });

    surface.reconcile(FrameId(1));
    let (plain_node, overridden_node) = surface.run_in_runtime(|| {
        (
            plain_ref_h.borrow().expect("plain_ref").get().expect("mounted"),
            overridden_ref_h.borrow().expect("overridden_ref").get().expect("mounted"),
        )
    });

    // Initial mount: class sets `Never` on plain node, while `ScrollProps` holds `Always`.
    let plain_sc = surface.store().row::<Scroll>(plain_node);
    assert_eq!(plain_sc.axes(), ScrollAxes::Horizontal);
    assert_eq!(plain_sc.scrollbars(), Scrollbars::Never);
    assert_eq!(
        surface.store().row::<Scroll>(overridden_node).scrollbars(),
        Scrollbars::Always
    );

    // Dropping `scrollbar-none` resets plain node to `Auto`, while `ScrollProps` still holds `Always`.
    surface.run_in_runtime(|| toggle_h.borrow().expect("toggle").set(false));
    surface.reconcile(FrameId(2));
    assert_eq!(
        surface.store().row::<Scroll>(plain_node).scrollbars(),
        Scrollbars::Auto
    );
    assert_eq!(
        surface.store().row::<Scroll>(overridden_node).scrollbars(),
        Scrollbars::Always
    );
}
