//! Live `CountingAlloc` O(viewport) invariance (N=100 vs N=100k) and recycled-mode steady-state
//! scroll allocation & zero-node-churn guard.

nativeview_test_support::install_counting_allocator!();

use nativeview_abi::{EventBatchBuf, FrameId, NodeId, ScrollEventInput, SurfaceId, TimestampUs};
use nativeview_backend_headless::{HeadlessBackend, HeadlessMutation};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_test_support::measure_process_allocs;
use nativeview_tables::TestIdExt;
use nativeview_view::{IntoAnyView, Node, ReactiveSurface, Text};
use nativeview_virtual_list::{
    LifecycleMode, OverscanConfig, PositioningMode, Px16, RecyclePoolConfig, RecycledSlot,
    VirtualList, VirtualListController, VirtualListControllerConfig,
};

fn build_harness(
    item_count: usize,
    lifecycle: LifecycleMode,
    positioning: PositioningMode,
) -> (ReactiveSurface, HeadlessBackend, NodeId) {
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 400.0,
            height: 400.0,
            scale_factor: 1.0,
        },
    );
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count,
            fixed_item_size: Some(48.0),
            positioning,
            lifecycle,
            overscan: OverscanConfig {
                base_px16: Px16::from_px_u32(96),
                trailing_px16: Px16::from_px_u32(48),
                max_leading_px16: Px16::from_px_u32(192),
                lookahead_secs: 0.0,
            },
            ..VirtualListControllerConfig::default()
        });
        match lifecycle {
            LifecycleMode::Keyed => VirtualList::builder()
                .controller(ctrl)
                .viewport_override(400.0)
                .test_id("perf-list")
                .render_item(|idx: usize| {
                    Node::new()
                        .child(Text(if idx.is_multiple_of(2) { "even" } else { "odd" }))
                        .into_any_view()
                })
                .build(),
            LifecycleMode::Recycled(_) => VirtualList::builder()
                .controller(ctrl)
                .viewport_override(400.0)
                .test_id("perf-list")
                .render_recycled_item(|slot: RecycledSlot| {
                    Node::new()
                        .child(Text(move || {
                            if slot.index.get().is_multiple_of(2) {
                                "even"
                            } else {
                                "odd"
                            }
                        }))
                        .into_any_view()
                })
                .build(),
        }
    });
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("initial mount commit");
    let scroller = surface
        .store()
        .find_by_test_id("perf-list")
        .expect("scroller node");
    (surface, backend, scroller)
}

fn scroll_step(
    surface: &mut ReactiveSurface,
    backend: &mut HeadlessBackend,
    scroller: NodeId,
    frame: u64,
    y: f32,
    buf: &mut EventBatchBuf,
) {
    buf.clear();
    buf.push_scroll(ScrollEventInput {
        surface: SurfaceId::ROOT,
        node: scroller,
        timestamp: TimestampUs(frame * 16_000),
        x: 0.0,
        y,
        content_width: 400.0,
        content_height: 5_000_000.0,
    });
    let _ = surface.dispatch_events(buf.as_validated());
    surface
        .commit_to(FrameId(frame), backend)
        .expect("scroll commit");
}

#[test]
fn view_o_viewport_invariance_and_recycled_zero_node_churn_at_100k() {
    assert_o_viewport_invariance_100_vs_100k();
    assert_recycled_steady_state_zero_node_churn_at_100k();
}

fn assert_o_viewport_invariance_100_vs_100k() {
    let (mut s_100, mut b_100, sc_100) = build_harness(
        100,
        LifecycleMode::Keyed,
        PositioningMode::FlowSpacers,
    );
    let (mut s_100k, mut b_100k, sc_100k) = build_harness(
        100_000,
        LifecycleMode::Keyed,
        PositioningMode::FlowSpacers,
    );

    let nodes_100 = s_100.store().stats().live_nodes;
    let nodes_100k = s_100k.store().stats().live_nodes;
    assert_eq!(
        nodes_100, nodes_100k,
        "live NodeStore nodes must be O(viewport) invariant: N=100 ({nodes_100}) vs N=100k ({nodes_100k})"
    );
    assert!(
        nodes_100k < 64,
        "expected O(viewport) nodes (<64) for 100k items, got {nodes_100k}"
    );

    let mut buf = EventBatchBuf::new();
    // Warm one scroll step before measuring.
    scroll_step(&mut s_100, &mut b_100, sc_100, 2, 120.0, &mut buf);
    scroll_step(&mut s_100k, &mut b_100k, sc_100k, 2, 120.0, &mut buf);

    let (_, allocs_100) = measure_process_allocs(|| {
        for step in 0..10u64 {
            scroll_step(
                &mut s_100,
                &mut b_100,
                sc_100,
                3 + step,
                168.0 + (step as f32) * 96.0,
                &mut buf,
            );
        }
    });
    let (_, allocs_100k) = measure_process_allocs(|| {
        for step in 0..10u64 {
            scroll_step(
                &mut s_100k,
                &mut b_100k,
                sc_100k,
                3 + step,
                168.0 + (step as f32) * 96.0,
                &mut buf,
            );
        }
    });

    // At 1000x dataset size, allocation count must stay invariant (within 1.25x + small jitter).
    let ceiling = (allocs_100.allocs * 5 / 4).saturating_add(32);
    assert!(
        allocs_100k.allocs <= ceiling,
        "N=100k scroll allocations ({allocs_100k:?}) must stay O(viewport)-invariant vs N=100 ({allocs_100:?})"
    );
}

fn assert_recycled_steady_state_zero_node_churn_at_100k() {
    let (mut s_keyed, mut b_keyed, sc_keyed) = build_harness(
        100_000,
        LifecycleMode::Keyed,
        PositioningMode::PositionedCanvas,
    );
    let (mut s_rec, mut b_rec, sc_rec) = build_harness(
        100_000,
        LifecycleMode::Recycled(RecyclePoolConfig {
            max_pool_size: 32,
            max_per_type: 32,
            ..RecyclePoolConfig::default()
        }),
        PositioningMode::PositionedCanvas,
    );

    let mut buf = EventBatchBuf::new();
    // Warm up both instances so overscan slots & internal buffers reach steady state.
    for step in 0..4u64 {
        let y = 200.0 + (step as f32) * 96.0;
        scroll_step(&mut s_keyed, &mut b_keyed, sc_keyed, 2 + step, y, &mut buf);
        scroll_step(&mut s_rec, &mut b_rec, sc_rec, 2 + step, y, &mut buf);
    }

    let rec_live_before = s_rec.store().stats().live_nodes;

    let (_, keyed_allocs) = measure_process_allocs(|| {
        for step in 0..30u64 {
            scroll_step(
                &mut s_keyed,
                &mut b_keyed,
                sc_keyed,
                10 + step,
                600.0 + (step as f32) * 96.0,
                &mut buf,
            );
        }
    });

    let mut rec_created = 0usize;
    let mut rec_destroyed = 0usize;
    let (_, rec_allocs) = measure_process_allocs(|| {
        for step in 0..30u64 {
            scroll_step(
                &mut s_rec,
                &mut b_rec,
                sc_rec,
                10 + step,
                600.0 + (step as f32) * 96.0,
                &mut buf,
            );
            for m in b_rec.last_mutations() {
                match m {
                    HeadlessMutation::Create(..) => rec_created += 1,
                    HeadlessMutation::Remove(..) => rec_destroyed += 1,
                    _ => {}
                }
            }
        }
    });

    assert_eq!(rec_created, 0, "Recycled mode must create 0 NodeStore nodes during steady-state scroll");
    assert_eq!(rec_destroyed, 0, "Recycled mode must destroy 0 NodeStore nodes during steady-state scroll");
    assert_eq!(s_rec.store().stats().live_nodes, rec_live_before);

    // Recycled mode avoids all scope/node/region teardown & creation allocations -> dramatically
    // fewer allocations than Keyed mode over 30 steady-state scroll steps!
    assert!(
        rec_allocs.allocs * 3 < keyed_allocs.allocs,
        "expected Recycled mode ({rec_allocs:?}) to allocate <1/3 of Keyed mode ({keyed_allocs:?}) over 30 scroll steps"
    );
}

#[test]
fn batched_sixteen_item_resize_coalesces_once_with_zero_steady_state_allocs() {
    use std::cell::Cell;
    use std::rc::Rc;
    use nativeview_style::TypedStyle;
    use nativeview_test_support::count_allocs;

    let ctrl_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 400.0,
            height: 640.0,
            scale_factor: 1.0,
        },
    );
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 16,
            item_size_estimate: 40.0,
            overscan: OverscanConfig {
                base_px16: Px16::from_px_u32(0),
                trailing_px16: Px16::from_px_u32(0),
                max_leading_px16: Px16::from_px_u32(0),
                lookahead_secs: 0.0,
            },
            ..VirtualListControllerConfig::default()
        });
        ctrl_cap.set(Some(ctrl));
        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(640.0)
            .test_id("za-coal16")
            .render_item(|idx: usize| {
                Node::new()
                    .style(TypedStyle::new().width_pct(100.0).height_px(40.0))
                    .child(Text(if idx.is_multiple_of(2) { "a" } else { "b" }))
                    .into_any_view()
            })
            .build()
    });
    surface.commit_to(FrameId(1), &mut backend).expect("mount");
    let ctrl = ctrl_slot.get().expect("ctrl");

    let item_nodes: Vec<NodeId> = (0..16)
        .map(|i| {
            surface
                .store()
                .find_by_test_id(&format!("za-coal16-item-{i}"))
                .expect("item node")
        })
        .collect();

    // Warm up measurement + reconcile buffers across 2 batches so all steady-state buffers are primed.
    let mut batch = EventBatchBuf::with_capacity(16, 0);
    for round in 0..2u64 {
        batch.clear();
        for (i, &nid) in item_nodes.iter().enumerate() {
            batch.push_resize(
                SurfaceId::ROOT,
                nid,
                TimestampUs((round + 2) * 16_000),
                400.0,
                40.0 + (round as f32) * 2.0 + (i as f32),
            );
        }
        assert!(surface.dispatch_events(batch.as_validated()));
        surface.commit_to(FrameId(round + 2), &mut backend).expect("warm commit");
    }

    // Prepare a steady-state 16-item Resize batch where all 16 items change height simultaneously.
    batch.clear();
    for (i, &nid) in item_nodes.iter().enumerate() {
        batch.push_resize(
            SurfaceId::ROOT,
            nid,
            TimestampUs(64_000),
            400.0,
            45.0 + (i as f32),
        );
    }

    let before = surface.in_root_scope(|| ctrl.reconcile_count());
    let (handled, allocs) = count_allocs(|| surface.dispatch_events(batch.as_validated()));
    let after = surface.in_root_scope(|| ctrl.reconcile_count());
    assert!(handled);
    assert_eq!(after - before, 1, "16 simultaneous Resize events must trigger exactly 1 reconcile");
    assert_eq!(
        allocs, 0,
        "steady-state 16-item coalesced Resize dispatch must perform 0 heap allocations, saw {allocs}"
    );
}
