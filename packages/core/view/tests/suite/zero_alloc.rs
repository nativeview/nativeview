//! `CountingAlloc` zero-allocation hot-path guards for `nativeview-view`.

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
    ptr_batch.push_table_event(nativeview_abi::TableEventInput { table: NV_TABLE_INTERACTION, surface: SurfaceId::ROOT, node: leaf, timestamp: TimestampUs(1), flags: EventFlags::EMPTY, payload: [1.0f32.to_bits(), 2.0f32.to_bits(), 0, 0, 0, 0] }, InteractionEvent::PointerDown.event_id(), &[]);

    let mut key_batch = EventBatchBuf::with_capacity(1, 16);
    key_batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: leaf, timestamp: TimestampUs(2), key: "a", code: "KeyA", flags: EventFlags::EMPTY, key_code: 0 });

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
#[cfg_attr(feature = "origins", ignore = "a style that records its places allocates")]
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

#[test]
fn post_dispatch_batch_hook_coalesces_once_per_batch_and_disposes_zero_alloc() {
    use std::cell::Cell;
    use nativeview_abi::{EventBatchBuf, TimestampUs};
    use nativeview_view::{on_dispatch_batch_end, PostDispatchHookId, Show};

    let hook_slot: Rc<Cell<Option<PostDispatchHookId>>> = Rc::new(Cell::new(None));
    let event_hits = Rc::new(Cell::new(0u32));
    let flush_hits = Rc::new(Cell::new(0u32));
    let show_sig_h: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::new(Cell::new(None));
    let node_ref_h: Rc<RefCell<Option<NodeRef>>> = Rc::new(RefCell::new(None));

    let hs = Rc::clone(&hook_slot);
    let eh = Rc::clone(&event_hits);
    let fh = Rc::clone(&flush_hits);
    let sh = Rc::clone(&show_sig_h);
    let nrh = Rc::clone(&node_ref_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let show = LocalSignal::new(true);
        sh.set(Some(show));
        let hs_mount = Rc::clone(&hs);
        let eh_mount = Rc::clone(&eh);
        let fh_mount = Rc::clone(&fh);
        let nrh_mount = Rc::clone(&nrh);
        Node::new().child(Show::new(show, move || {
            let nref = use_node_ref();
            *nrh_mount.borrow_mut() = Some(nref);
            let hs_bind = Rc::clone(&hs_mount);
            let hs_ev = Rc::clone(&hs_mount);
            let eh_ev = Rc::clone(&eh_mount);
            let fh_cb = Rc::clone(&fh_mount);
            Node::new()
                .node_ref(nref)
                .with(on_dispatch_batch_end(
                    move |id| hs_bind.set(id),
                    move || fh_cb.set(fh_cb.get() + 1),
                ))
                .on_resize(move |cx| {
                    eh_ev.set(eh_ev.get() + 1);
                    if let Some(id) = hs_ev.get() {
                        assert!(cx.mark_post_dispatch(id));
                    }
                })
        }))
    });

    surface.reconcile(FrameId(1));
    let target = surface
        .run_in_runtime(|| node_ref_h.borrow().expect("nref").get())
        .expect("mounted node");
    assert!(hook_slot.get().is_some(), "hook must be bound on mount");

    let mut batch = EventBatchBuf::with_capacity(16, 0);
    for i in 0..16u32 {
        batch.push_resize(SurfaceId::ROOT, target, TimestampUs(i as u64 + 1), 100.0 + i as f32, 40.0);
    }

    // Warm up once, then measure steady-state 16-event coalesced batch dispatch: strictly 0 allocs!
    assert!(surface.dispatch_events(batch.as_validated()));
    assert_eq!(event_hits.get(), 16);
    assert_eq!(flush_hits.get(), 1, "16 Resize events in one batch must flush hook exactly once");

    event_hits.set(0);
    flush_hits.set(0);
    let (handled, dispatch_allocs) = count_allocs(|| surface.dispatch_events(batch.as_validated()));
    assert!(handled);
    assert_eq!(event_hits.get(), 16);
    assert_eq!(flush_hits.get(), 1);
    assert_eq!(
        dispatch_allocs, 0,
        "steady-state post-dispatch batch coalescing must perform 0 heap allocations"
    );

    // Warm up one Show dispose + remount cycle so `ChangeSet::removed` / `ScopeArena` free lists
    // are primed, then verify steady-state scope disposal removing the hook is strictly 0-alloc!
    let show = show_sig_h.get().expect("show signal");
    surface.run_in_runtime(|| show.set(false));
    surface.reconcile(FrameId(2));
    assert!(hook_slot.get().is_none(), "hook must be unbound on scope dispose");
    surface.run_in_runtime(|| show.set(true));
    surface.reconcile(FrameId(3));
    assert!(hook_slot.get().is_some(), "hook must re-bind on remount");

    let ((), dispose_allocs) = count_allocs(|| {
        surface.run_in_runtime(|| show.set(false));
        surface.reconcile(FrameId(4));
    });
    assert!(hook_slot.get().is_none(), "hook must be unbound on steady-state scope dispose");
    assert_eq!(
        dispose_allocs, 0,
        "steady-state scope disposal removing post-dispatch hook must perform 0 heap allocations"
    );
}

#[test]
fn post_dispatch_runs_after_max_reentrant_rounds_and_recovers_after_panic() {
    use std::cell::Cell;
    use nativeview_abi::{EventBatchBuf, TimestampUs};
    use nativeview_view::{on_dispatch_batch_end, ErrorBoundary, PostDispatchHookId};

    let hook_slot: Rc<Cell<Option<PostDispatchHookId>>> = Rc::new(Cell::new(None));
    let healthy_hook_slot: Rc<Cell<Option<PostDispatchHookId>>> = Rc::new(Cell::new(None));
    let rounds_seen = Rc::new(Cell::new(0u32));
    let flush_hits = Rc::new(Cell::new(0u32));
    let healthy_flushes = Rc::new(Cell::new(0u32));
    let should_panic = Rc::new(Cell::new(false));
    let node_ref_h: Rc<RefCell<Option<NodeRef>>> = Rc::new(RefCell::new(None));
    let healthy_ref_h: Rc<RefCell<Option<NodeRef>>> = Rc::new(RefCell::new(None));

    let hs = Rc::clone(&hook_slot);
    let hhs = Rc::clone(&healthy_hook_slot);
    let rs = Rc::clone(&rounds_seen);
    let fh = Rc::clone(&flush_hits);
    let hf = Rc::clone(&healthy_flushes);
    let sp = Rc::clone(&should_panic);
    let nrh = Rc::clone(&node_ref_h);
    let hrh = Rc::clone(&healthy_ref_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let nref = use_node_ref();
        let href = use_node_ref();
        *nrh.borrow_mut() = Some(nref);
        *hrh.borrow_mut() = Some(href);
        let hs_eb = Rc::clone(&hs);
        let rs_eb = Rc::clone(&rs);
        let fh_eb = Rc::clone(&fh);
        let sp_eb = Rc::clone(&sp);
        let hhs_bind = Rc::clone(&hhs);
        let hhs_ev = Rc::clone(&hhs);
        let hf_cb = Rc::clone(&hf);
        Node::new().child((
            ErrorBoundary::new(
                move || {
                    let hs_bind = Rc::clone(&hs_eb);
                    let hs_ev = Rc::clone(&hs_eb);
                    let rs_ev = Rc::clone(&rs_eb);
                    let fh_cb = Rc::clone(&fh_eb);
                    let sp_cb = Rc::clone(&sp_eb);
                    Node::new()
                        .node_ref(nref)
                        .with(on_dispatch_batch_end(
                            move |id| hs_bind.set(id),
                            move || {
                                if sp_cb.get() {
                                    panic!("intentional post-dispatch panic");
                                }
                                fh_cb.set(fh_cb.get() + 1);
                            },
                        ))
                        .on_resize(move |cx| {
                            let n = rs_ev.get() + 1;
                            rs_ev.set(n);
                            if let Some(id) = hs_ev.get() {
                                assert!(cx.mark_post_dispatch(id));
                            }
                            if n <= 16 {
                                let target = cx.target();
                                cx.reentrant_buf()
                                    .push_resize(SurfaceId::ROOT, target, TimestampUs(n as u64), 100.0, 40.0);
                            }
                        })
                },
                |_err, _reset| Node::new(),
            ),
            Node::new()
                .node_ref(href)
                .with(on_dispatch_batch_end(
                    move |id| hhs_bind.set(id),
                    move || hf_cb.set(hf_cb.get() + 1),
                ))
                .on_resize(move |cx| {
                    if let Some(id) = hhs_ev.get() {
                        assert!(cx.mark_post_dispatch(id));
                    }
                }),
        ))
    });
    surface.reconcile(FrameId(1));
    let target = surface
        .run_in_runtime(|| node_ref_h.borrow().expect("nref").get())
        .expect("mounted node");
    let healthy_target = surface
        .run_in_runtime(|| healthy_ref_h.borrow().expect("href").get())
        .expect("mounted healthy node");

    let mut batch = EventBatchBuf::with_capacity(1, 0);
    batch.push_resize(SurfaceId::ROOT, target, TimestampUs(1), 100.0, 40.0);
    assert!(surface.dispatch_events(batch.as_validated()));
    assert_eq!(rounds_seen.get(), 17, "initial + 16 re-entrant rounds must all dispatch");
    assert_eq!(
        flush_hits.get(),
        1,
        "post-dispatch hook MUST still flush after 16 re-entrant rounds"
    );

    // Panic inside a post-dispatch hook is contained by ErrorBoundary without wedging EventRegistry:
    // sibling healthy hooks in the same batch and subsequent batches keep flushing cleanly.
    rounds_seen.set(17);
    should_panic.set(true);
    let mut mixed = EventBatchBuf::with_capacity(2, 0);
    mixed.push_resize(SurfaceId::ROOT, target, TimestampUs(2), 100.0, 40.0);
    mixed.push_resize(SurfaceId::ROOT, healthy_target, TimestampUs(2), 100.0, 40.0);
    assert!(surface.dispatch_events(mixed.as_validated()));
    assert_eq!(healthy_flushes.get(), 1, "sibling healthy post-dispatch hook must still flush");

    let empty = EventBatchBuf::new();
    assert!(!surface.dispatch_events(empty.as_validated()), "pending marks must be cleared after batch");
    let mut healthy_batch = EventBatchBuf::with_capacity(1, 0);
    healthy_batch.push_resize(SurfaceId::ROOT, healthy_target, TimestampUs(3), 120.0, 40.0);
    assert!(surface.dispatch_events(healthy_batch.as_validated()));
    assert_eq!(healthy_flushes.get(), 2, "subsequent batches must recover cleanly after hook panic");
}

#[test]
fn reactive_aria_and_outlined_prop_reads_are_zero_alloc() {
    use nativeview_tables::tables::{Accessibility, AriaRole, AriaTriState};

    type Handles = (
        LocalSignal<Option<AriaRole>>,
        LocalSignal<AriaTriState>,
        LocalSignal<bool>,
        LocalSignal<Option<&'static str>>,
        LocalSignal<&'static str>,
        NodeRef,
    );
    let handles: Rc<RefCell<Option<Handles>>> = Rc::new(RefCell::new(None));
    let h = Rc::clone(&handles);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let role = LocalSignal::new(Some(AriaRole::Button));
        let checked = LocalSignal::new(AriaTriState::False);
        let hidden = LocalSignal::new(false);
        let label = LocalSignal::new(Some("initial"));
        let text = LocalSignal::new("alpha");
        let nref = use_node_ref();
        *h.borrow_mut() = Some((role, checked, hidden, label, text, nref));

        Node::new()
            .node_ref(nref)
            .aria(AriaProps::new().role(role).checked(checked).hidden(hidden).label(label))
            .child(Text(TextProp::SignalStaticStr(text.read_only())))
    });

    surface.reconcile(FrameId(1));
    let (role_sig, checked_sig, hidden_sig, label_sig, text_sig, nref) =
        handles.borrow().expect("handles");
    let node = surface.run_in_runtime(|| nref.get()).expect("mounted");

    // Warm up ChangeSet and StrArena capacities so steady-state updates measure prop dispatch only.
    for (r, c, h_val, l, t, f) in [
        (Some(AriaRole::Switch), AriaTriState::Mixed, true, Some("steady"), "gamma", 2),
        (Some(AriaRole::Checkbox), AriaTriState::True, false, Some("initial"), "alpha", 3),
    ] {
        surface.run_in_runtime(|| {
            role_sig.set(r);
            checked_sig.set(c);
            hidden_sig.set(h_val);
            label_sig.set(l);
            text_sig.set(t);
        });
        surface.reconcile(FrameId(f));
    }

    let ((), allocs) = count_allocs(|| {
        surface.run_in_runtime(|| {
            role_sig.set(Some(AriaRole::Switch));
            checked_sig.set(AriaTriState::Mixed);
            hidden_sig.set(true);
            label_sig.set(Some("steady"));
            text_sig.set("gamma");
            let p = Prop::Signal(hidden_sig.read_only());
            let op = OptProp::Signal(role_sig.read_only());
            let tp = TextProp::SignalStaticStr(text_sig.read_only());
            let otp = OptTextProp::SignalOptStaticStr(label_sig.read_only());
            assert!(p.with(|v| *v));
            assert_eq!(op.with(|v| v.copied()), Some(AriaRole::Switch));
            assert_eq!(tp.with_str(str::len), 5);
            assert_eq!(otp.with_str(|s| s.map(str::len)), Some(6));
        });
        surface.reconcile(FrameId(4));
    });
    assert_eq!(allocs, 0, "reactive AriaProps + outlined prop reads must allocate 0 bytes");

    let a11y = surface.store().row::<Accessibility>(node);
    assert_eq!(a11y.role(), Some(AriaRole::Switch));
    assert_eq!(a11y.checked(), Some(AriaTriState::Mixed));
    assert!(a11y.hidden());
    assert_eq!(a11y.label(), "steady");
    assert_eq!(surface.store().row::<TextContent>(surface.store().children(node)[0]).text(), "gamma");
}
