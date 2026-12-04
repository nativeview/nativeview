//! `CountingAlloc` zero-allocation hot-path guards for `nativeview-view`.

nativeview_test_support::install_counting_allocator!();

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use nativeview_abi::{
    ColorRgba, Dimension, EventBatchBuf, EventFlags, FrameId, InteractionEvent, SurfaceId,
    TimestampUs,
    NV_TABLE_INTERACTION,
};
use nativeview_reactive::{try_use_context, FlatStr, LocalSignal, Signal, SuspenseContext};
use nativeview_store::{Length, Rgba};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Layout, TextContent, Visual};
use nativeview_test_support::count_allocs;
use nativeview_view::prelude::*;

#[test]
fn scalar_layout_style_and_flat_text_reconcile_is_zero_alloc() {
    let opacity_h = Rc::new(RefCell::new(None::<Signal<f32>>));
    let width_h = Rc::new(RefCell::new(None::<Signal<f32>>));
    let label_h = Rc::new(RefCell::new(None::<Signal<FlatStr>>));
    let node_h = Rc::new(RefCell::new(None::<NodeRef>));

    let oh = Rc::clone(&opacity_h);
    let wh = Rc::clone(&width_h);
    let lh = Rc::clone(&label_h);
    let nh = Rc::clone(&node_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let opacity = Signal::new(1.0f32);
        let width = Signal::new(100.0f32);
        let label = Signal::new(FlatStr::from("initial-label-buf"));
        let nref = use_node_ref();

        *oh.borrow_mut() = Some(opacity);
        *wh.borrow_mut() = Some(width);
        *lh.borrow_mut() = Some(label);
        *nh.borrow_mut() = Some(nref);

        Node::new()
            .node_ref(nref)
            .opacity(opacity)
            .width(move || Length::points(width.get()))
            .child(Text(label))
    });

    // Warm up Frame 1 and one steady-state update to warm `ChangeSet` / `StrArena` buffers.
    surface.reconcile(FrameId(1));
    surface.run_in_runtime(|| {
        opacity_h.borrow().expect("op").set(0.75);
        width_h.borrow().expect("w").set(120.0);
        label_h.borrow().expect("l").set_str("warm-up");
    });
    surface.reconcile(FrameId(2));

    let opacity_sig = opacity_h.borrow().expect("op");
    let width_sig = width_h.borrow().expect("w");
    let label_sig = label_h.borrow().expect("l");
    let node = surface
        .run_in_runtime(|| node_h.borrow().expect("ref").get())
        .expect("mounted");

    // Steady-state scalar + layout + FlatStr text update + reconcile: strictly 0 heap allocations!
    let ((), allocs) = count_allocs(|| {
        surface.run_in_runtime(|| {
            opacity_sig.set(0.5);
            width_sig.set(200.0);
            label_sig.set_str("steady-0");
        });
        surface.reconcile(FrameId(3));
    });
    assert_eq!(allocs, 0, "steady-state signal write + reconcile must allocate 0 bytes");
    assert!((surface.store().row::<Visual>(node).opacity() - 0.5).abs() < 1e-6);
    assert_eq!(surface.store().row::<Layout>(node).width(), Length::points(200.0));
    let txt_node = surface.store().children(node)[0];
    assert_eq!(surface.store().row::<TextContent>(txt_node).text(), "steady-0");
}

#[test]
fn bubbling_pointer_and_key_dispatch_4_deep_is_zero_alloc() {
    let leaf_h = Rc::new(RefCell::new(None::<NodeRef>));
    let hits = Rc::new(RefCell::new(0u64));

    let lh = Rc::clone(&leaf_h);
    let h1 = Rc::clone(&hits);
    let h2 = Rc::clone(&hits);
    let h3 = Rc::clone(&hits);
    let h4 = Rc::clone(&hits);
    let hk1 = Rc::clone(&hits);
    let hk2 = Rc::clone(&hits);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let leaf = use_node_ref();
        *lh.borrow_mut() = Some(leaf);
        Node::new()
            .on_pointer(InteractionEvent::PointerDown, move |_| *h1.borrow_mut() += 1)
            .on_key(InteractionEvent::KeyDown, move |_| *hk1.borrow_mut() += 1)
            .child(
                Node::new()
                    .on_pointer(InteractionEvent::PointerDown, move |_| *h2.borrow_mut() += 1)
                    .child(
                        Node::new()
                            .on_pointer(InteractionEvent::PointerDown, move |_| {
                                *h3.borrow_mut() += 1
                            })
                            .child(
                                Node::new()
                                    .node_ref(leaf)
                                    .on_pointer(InteractionEvent::PointerDown, move |_| {
                                        *h4.borrow_mut() += 1
                                    })
                                    .on_key(InteractionEvent::KeyDown, move |_| {
                                        *hk2.borrow_mut() += 1
                                    }),
                            ),
                    ),
            )
    });

    surface.reconcile(FrameId(1));
    let leaf = surface
        .run_in_runtime(|| leaf_h.borrow().expect("leaf").get())
        .expect("mounted");

    let mut ptr_batch = EventBatchBuf::with_capacity(1, 0);
    ptr_batch.push_table_event(
        NV_TABLE_INTERACTION,
        SurfaceId::ROOT,
        leaf,
        TimestampUs(1),
        InteractionEvent::PointerDown.event_id(),
        EventFlags::EMPTY,
        [1.0f32.to_bits(), 2.0f32.to_bits(), 0, 0, 0, 0],
        &[],
    );

    let mut key_batch = EventBatchBuf::with_capacity(1, 16);
    key_batch.push_key_down(
        SurfaceId::ROOT,
        leaf,
        TimestampUs(2),
        "a",
        "KeyA",
        EventFlags::EMPTY,
        0,
    );

    // Warm up one call.
    assert!(surface.dispatch_events(ptr_batch.as_validated()));
    assert!(surface.dispatch_events(key_batch.as_validated()));
    *hits.borrow_mut() = 0;

    let ((), allocs) = count_allocs(|| {
        assert!(surface.dispatch_events(ptr_batch.as_validated()));
        assert!(surface.dispatch_events(key_batch.as_validated()));
    });
    assert_eq!(allocs, 0, "4-deep bubbling pointer & key dispatch must allocate 0 bytes");
    assert_eq!(*hits.borrow(), 6);
}

#[test]
fn for_keyed_and_show_steady_state_no_new_nodes_is_zero_alloc() {
    let show_h = Rc::new(RefCell::new(None::<Signal<bool>>));
    let range_h = Rc::new(RefCell::new(None::<LocalSignal<Range<usize>>>));
    let item_val_h = Rc::new(RefCell::new(None::<Signal<f32>>));

    let sh = Rc::clone(&show_h);
    let rh = Rc::clone(&range_h);
    let ih = Rc::clone(&item_val_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let show = Signal::new(true);
        let range = LocalSignal::new(0..8usize);
        let val = Signal::new(1.0f32);
        *sh.borrow_mut() = Some(show);
        *rh.borrow_mut() = Some(range);
        *ih.borrow_mut() = Some(val);

        Node::new()
            .child(Show::new(show, move || Node::new().opacity(val)))
            .child(ForKeyed::range(range, move |_i| Node::new().opacity(val)))
    });

    surface.reconcile(FrameId(1));
    // Warm up one update cycle.
    surface.run_in_runtime(|| {
        show_h.borrow().expect("s").set(true);
        range_h.borrow().expect("r").set(0..8);
        item_val_h.borrow().expect("v").set(0.9);
    });
    surface.reconcile(FrameId(2));

    let show_sig = show_h.borrow().expect("s");
    let range_sig = range_h.borrow().expect("r");
    let val_sig = item_val_h.borrow().expect("v");

    let ((), allocs) = count_allocs(|| {
        surface.run_in_runtime(|| {
            show_sig.set(true);
            range_sig.set(0..8);
            val_sig.set(0.5);
        });
        surface.reconcile(FrameId(3));
    });
    assert_eq!(
        allocs, 0,
        "steady-state Show + ForKeyed::range scalar update must allocate 0 bytes"
    );
}

#[test]
fn reactive_style_toggle_is_zero_alloc() {
    let style_h = Rc::new(RefCell::new(None::<LocalSignal<TypedStyle>>));
    let node_h = Rc::new(RefCell::new(None::<NodeRef>));
    let sh = Rc::clone(&style_h);
    let nh = Rc::clone(&node_h);

    let style_a = TypedStyle::new()
        .padding(8.0)
        .bg(ColorRgba::rgb(0x1e, 0x29, 0x3b))
        .opacity(0.9)
        .width(Dimension::Points(120.0));
    let style_b = TypedStyle::new()
        .padding(16.0)
        .bg(ColorRgba::rgb(0x0f, 0x17, 0x2a))
        .opacity(0.4)
        .width(Dimension::Points(240.0));

    let init = style_a.clone();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let sig = LocalSignal::new(init);
        let nref = use_node_ref();
        *sh.borrow_mut() = Some(sig);
        *nh.borrow_mut() = Some(nref);
        Node::new().node_ref(nref).style(sig)
    });

    // Warm up Frame 1 + one toggle so `ChangeSet` and `TypedStyle` diff state are primed.
    surface.reconcile(FrameId(1));
    let sig = style_h.borrow().expect("style sig");
    let node = surface
        .run_in_runtime(|| node_h.borrow().expect("ref").get())
        .expect("mounted");

    surface.run_in_runtime(|| sig.set(style_b.clone()));
    surface.reconcile(FrameId(2));
    surface.run_in_runtime(|| sig.set(style_a.clone()));
    surface.reconcile(FrameId(3));

    let ((), allocs) = count_allocs(|| {
        surface.run_in_runtime(|| sig.set(style_b.clone()));
        surface.reconcile(FrameId(4));
        surface.run_in_runtime(|| sig.set(style_a.clone()));
        surface.reconcile(FrameId(5));
    });
    assert_eq!(
        allocs, 0,
        "steady-state reactive `.style(...)` toggle must allocate 0 bytes"
    );
    assert_eq!(
        surface.store().row::<Visual>(node).background(),
        Rgba::new(0x1e, 0x29, 0x3b, 255)
    );
    assert!((surface.store().row::<Visual>(node).opacity() - 0.9).abs() < 1e-6);
    assert_eq!(
        surface.store().row::<Layout>(node).width(),
        Length::points(120.0)
    );
}

#[test]
fn for_keyed_real_reorder_is_zero_alloc() {
    let keys_h = Rc::new(RefCell::new(None::<LocalSignal<Vec<u32>>>));
    let container_h = Rc::new(RefCell::new(None::<NodeRef>));
    let kh = Rc::clone(&keys_h);
    let ch = Rc::clone(&container_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let keys = LocalSignal::new((0..32u32).collect::<Vec<_>>());
        let cref = use_node_ref();
        *kh.borrow_mut() = Some(keys);
        *ch.borrow_mut() = Some(cref);
        Node::new()
            .node_ref(cref)
            .child(ForKeyed::new(keys, |k| {
                Node::new().opacity((k as f32) / 32.0)
            }))
    });

    surface.reconcile(FrameId(1));
    let keys_sig = keys_h.borrow().expect("keys");
    let container = surface
        .run_in_runtime(|| container_h.borrow().expect("cref").get())
        .expect("mounted");
    let initial_order: Vec<_> = surface.store().children(container).to_vec();
    assert_eq!(initial_order.len(), 32);

    // Warm up one real reorder so `ForScratch` (`old_slots`, `dedup_indices`, `next_children`),
    // `dirty_parents`, and `ChangeSet` capacities are primed.
    surface.run_in_runtime(|| {
        let _ = keys_sig.try_write(|v| v.reverse());
    });
    surface.reconcile(FrameId(2));
    let reversed_order: Vec<_> = surface.store().children(container).to_vec();
    assert_eq!(
        reversed_order,
        initial_order.iter().copied().rev().collect::<Vec<_>>()
    );

    // Measured real reorder: reverses all 32 keys and commits `dirty_parents` with 0 allocs!
    let ((), allocs) = count_allocs(|| {
        surface.run_in_runtime(|| {
            let _ = keys_sig.try_write(|v| v.reverse());
        });
        surface.reconcile(FrameId(3));
    });
    assert_eq!(
        allocs, 0,
        "warm steady-state `ForKeyed` reorder + `commit_dirty_parents` must allocate 0 bytes"
    );
    assert_eq!(surface.store().children(container), initial_order.as_slice());
}

#[test]
fn suspense_boundary_switch_toggle_is_zero_alloc() {
    let ctx_h = Rc::new(RefCell::new(None::<SuspenseContext>));
    let content_ref_h = Rc::new(RefCell::new(None::<NodeRef>));
    let ch = Rc::clone(&ctx_h);
    let crh = Rc::clone(&content_ref_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let cref = use_node_ref();
        *crh.borrow_mut() = Some(cref);
        Node::new().child(SuspenseBoundary::new(
            Node::new().node_ref(cref).with(table_fn(move |_tx, _n| {
                *ch.borrow_mut() = try_use_context::<SuspenseContext>();
            })),
            || (),
        ))
    });

    surface.reconcile(FrameId(1));
    let ctx = ctx_h.borrow().clone().expect("suspense ctx");
    let content_node = surface
        .run_in_runtime(|| content_ref_h.borrow().expect("cref").get())
        .expect("mounted");
    assert!(surface.store().is_connected(content_node));

    // Warm up one suspend -> resolve cycle so `ScopeArena` free list and `dirty_parents` are primed.
    let guard = surface.run_in_runtime(|| ctx.suspend());
    surface.reconcile(FrameId(2));
    assert!(!surface.store().is_connected(content_node));
    surface.run_in_runtime(|| drop(guard));
    surface.reconcile(FrameId(3));
    assert!(surface.store().is_connected(content_node));

    // Measured full suspend -> resolve switch toggle: strictly 0 heap allocations!
    let ((), allocs) = count_allocs(|| {
        let guard = surface.run_in_runtime(|| ctx.suspend());
        surface.reconcile(FrameId(4));
        assert!(!surface.store().is_connected(content_node));
        surface.run_in_runtime(|| drop(guard));
        surface.reconcile(FrameId(5));
        assert!(surface.store().is_connected(content_node));
    });
    assert_eq!(
        allocs, 0,
        "steady-state `SuspenseBoundary` switch toggle must allocate 0 bytes"
    );
}
