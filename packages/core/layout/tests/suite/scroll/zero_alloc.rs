//! Strict `CountingAlloc` zero-allocation guards (`[INV:bench-and-alloc-guards]`) for core
//! `InstantScrollPhysics` nested scroll chaining and Layer-1 CSS scroll anchoring.

use std::hint::black_box;

use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, ScrollInputKind, ScrollTouchPhase, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    FlexDirection, Layout, OverscrollBehavior, Scroll, ScrollAxes, register_core_tables,
};

use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

fn build_nested_3_scrollers() -> (NodeStore, LaidOutScene<TaffyStoreLayout>, [NodeId; 3]) {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let ids = {
        let mut tx = store.tx();
        let outer = tx.create();
        let mid = tx.create();
        let inner = tx.create();
        let leaf = tx.create();

        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(400.0))
            .flex_direction(FlexDirection::Column);
        for &(n, h) in &[(outer, 400.0), (mid, 900.0), (inner, 1400.0)] {
            tx.edit::<Layout>(n)
                .width(Length::points(400.0))
                .height(Length::points(h))
                .flex_shrink(0.0)
                .flex_direction(FlexDirection::Column);
            tx.edit::<Scroll>(n)
                .axes(ScrollAxes::Both)
                .overscroll_behavior_y(OverscrollBehavior::Auto);
        }
        tx.edit::<Layout>(leaf)
            .width(Length::points(800.0))
            .height(Length::points(2200.0))
            .flex_shrink(0.0);

        tx.set_children(inner, &[leaf]);
        tx.set_children(mid, &[inner]);
        tx.set_children(outer, &[mid]);
        tx.set_children(NodeId::ROOT, &[outer]);
        tx.commit_into(&mut changes);
        [outer, mid, inner]
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 400.0,
        height: 400.0,
        scale_factor: 1.0,
    });
    scene.commit_frame(&store, &changes);
    let _ = scene.reconcile_scroll_offsets(&store);
    (store, scene, ids)
}

#[test]
fn instant_scroll_chain_nested_3_is_zero_alloc_steady_state() {
    assert_counts_only_this_thread();
    let (_, probe) = count_allocs(|| black_box(vec![1u8; 64]));
    assert!(probe > 0, "CountingAlloc failed positive probe");

    let (store, mut scene, [outer, mid, inner]) = build_nested_3_scrollers();
    let _ = scene.set_scroll_offset_clamped(&store, outer, 0.0, 200.0);
    let _ = scene.set_scroll_offset_clamped(&store, mid, 0.0, 200.0);
    let _ = scene.set_scroll_offset_clamped(&store, inner, 0.0, 0.0);
    let _ = scene.apply_scroll_chain(&store, inner, 0.0, -25.0, ScrollInputKind::Instant);
    let _ = scene.set_scroll_offset_clamped(&store, outer, 0.0, 200.0);
    let _ = scene.set_scroll_offset_clamped(&store, mid, 0.0, 0.0);
    let _ = scene.set_scroll_offset_clamped(&store, inner, 0.0, 0.0);

    let (_, allocs) = count_allocs(|| {
        for i in 0..64u64 {
            let phase = match i {
                0 => ScrollTouchPhase::Started,
                63 => ScrollTouchPhase::Ended,
                _ => ScrollTouchPhase::Moved,
            };
            let out = scene.apply_scroll_chain(
                &store,
                inner,
                0.0,
                if i % 2 == 0 { -4.0 } else { 4.0 },
                ScrollInputKind::SmoothPixels {
                    phase,
                    timestamp_ms: 1000 + i * 8,
                },
            );
            black_box(out);
            black_box(scene.step_scroll_physics(&store, 1.0 / 120.0));
        }
    });
    assert_eq!(
        allocs, 0,
        "steady-state InstantScrollPhysics nested chaining must perform 0 heap allocs, saw {allocs}"
    );
}

#[test]
fn scroll_anchor_capture_and_reconcile_1k_is_zero_alloc_steady_state() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scroller, rows) = {
        let mut tx = store.tx();
        let sc = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(320.0))
            .height(Length::points(480.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Layout>(sc)
            .width(Length::points(320.0))
            .height(Length::points(480.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
        let mut kids = Vec::with_capacity(1000);
        for _ in 0..1000 {
            let r = tx.create();
            tx.edit::<Layout>(r)
                .width(Length::points(320.0))
                .height(Length::points(40.0))
                .flex_shrink(0.0);
            kids.push(r);
        }
        tx.set_children(sc, &kids);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, kids)
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 320.0,
        height: 480.0,
        scale_factor: 1.0,
    });
    scene.commit_frame(&store, &changes);
    let _ = scene.set_scroll_offset_clamped(&store, scroller, 0.0, 2000.0);
    let _ = scene.reconcile_scroll_offsets(&store);

    {
        let mut tx = store.tx();
        tx.edit::<Layout>(rows[10]).height(Length::points(64.0));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let _ = scene.reconcile_scroll_offsets(&store);

    let mut allocs = 0usize;
    for i in 0..32u32 {
        let h = if i % 2 == 0 { 48.0 } else { 72.0 };
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(rows[10]).height(Length::points(h));
            tx.commit_into(&mut changes);
        }
        scene.layout_engine_mut().sync_changes(&store, &changes);
        let (_, cap_allocs) = count_allocs(|| {
            scene.capture_scroll_anchors(&store);
        });
        let vp = scene.viewport();
        let ran = scene.layout_engine_mut().compute_layout_with_interaction(
            &store,
            NodeId::ROOT,
            vp,
            None,
        );
        assert!(ran);
        let (changed_len, rec_allocs) =
            count_allocs(|| scene.reconcile_scroll_offsets(&store).len());
        assert_eq!(changed_len, 1);
        allocs += cap_allocs + rec_allocs;
    }
    assert_eq!(
        allocs, 0,
        "steady-state Layer-1 scroll anchor capture + reconcile must perform 0 heap allocs, saw {allocs}"
    );
}

#[test]
fn push_changed_layout_events_dedup_and_wide_tree_zero_alloc() {
    use nativeview_abi::{EventBatchBuf, EventSet, LayoutEvent, SurfaceId, TimestampUs};
    use nativeview_engine::LayoutRect;
    use nativeview_layout::StoreLayoutEngine;

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let kids: Vec<NodeId> = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(500.0))
            .height(Length::points(500.0))
            .flex_direction(FlexDirection::Column);
        let mut kids = Vec::with_capacity(96);
        for _ in 0..96 {
            let k = tx.create();
            tx.edit::<Layout>(k)
                .width(Length::points(100.0))
                .height(Length::points(10.0))
                .listeners(EventSet::one(LayoutEvent::Layout));
            kids.push(k);
        }
        tx.set_children(NodeId::ROOT, &kids);
        tx.commit_into(&mut changes);
        kids
    };

    // 1. Incremental `Some(rects)` + `Layout` table delta: O(1) dedup, 0 steady-state allocs.
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 500.0,
        height: 500.0,
        scale_factor: 1.0,
    });
    scene.commit_frame(&store, &changes);
    let mut out = EventBatchBuf::with_capacity(128, 0);
    // Warm up marks & event buffer capacity.
    assert_eq!(
        scene.push_changed_layout_events(&store, &changes, SurfaceId::ROOT, TimestampUs::ZERO, &mut out),
        96
    );
    {
        let mut tx = store.tx();
        for &k in &kids {
            tx.edit::<Layout>(k).width(Length::points(120.0));
        }
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    out.clear();
    let (emitted, allocs) = count_allocs(|| {
        scene.push_changed_layout_events(
            &store,
            &changes,
            SurfaceId::ROOT,
            TimestampUs::ZERO,
            &mut out,
        )
    });
    assert_eq!(emitted, 96, "each listener must be emitted exactly once (deduplicated)");
    assert_eq!(allocs, 0, "steady-state push_changed_layout_events (Some(rects)) must be 0-alloc");

    // 2. Engine returning `changed_rects() == None` over >64 children: reusable DFS scratch, 0 allocs.
    struct NoChangedRectsEngine(TaffyStoreLayout);
    impl StoreLayoutEngine for NoChangedRectsEngine {
        fn name(&self) -> &'static str {
            "no-changed-rects"
        }
        fn set_text_measurer(&mut self, m: std::sync::Arc<dyn nativeview_layout::TextMeasurer>) {
            self.0.set_text_measurer(m);
        }
        fn sync_changes(&mut self, store: &NodeStore, changes: &ChangeSet) {
            self.0.sync_changes(store, changes);
        }
        fn compute_layout(&mut self, store: &NodeStore, root: NodeId, vp: Viewport) -> bool {
            self.0.compute_layout(store, root, vp)
        }
        fn layout_of(&self, id: NodeId) -> Option<LayoutRect> {
            self.0.layout_of(id)
        }
        fn reset(&mut self) {
            self.0.reset();
        }
        fn top_layer(&self) -> &nativeview_layout::TopLayerIndex {
            self.0.top_layer()
        }
        fn changed_rects(&self) -> Option<&[NodeId]> {
            None
        }
    }

    let mut fallback_scene = LaidOutScene::new(NoChangedRectsEngine(TaffyStoreLayout::new()));
    fallback_scene.set_viewport(Viewport {
        width: 500.0,
        height: 500.0,
        scale_factor: 1.0,
    });
    let mut full = ChangeSet::default();
    full.created.push(NodeId::ROOT);
    full.created.extend_from_slice(&kids);
    full.children.push(NodeId::ROOT);
    fallback_scene.commit_frame(&store, &full);
    out.clear();
    // Warm up `layout_dfs_scratch` for 96 children.
    assert_eq!(
        fallback_scene.push_changed_layout_events(
            &store,
            &full,
            SurfaceId::ROOT,
            TimestampUs::ZERO,
            &mut out
        ),
        96
    );
    out.clear();
    let (emitted_none, allocs_none) = count_allocs(|| {
        fallback_scene.push_changed_layout_events(
            &store,
            &full,
            SurfaceId::ROOT,
            TimestampUs::ZERO,
            &mut out,
        )
    });
    assert_eq!(emitted_none, 96);
    assert_eq!(
        allocs_none, 0,
        "steady-state wide-tree DFS fallback (>64 children) must be 0-alloc"
    );
}

#[test]
fn layout_resize_zero_listener_skip_translation_suppression_and_zero_alloc() {
    use std::cell::Cell;
    use nativeview_abi::{EventBatchBuf, EventSet, LayoutEvent, SurfaceId, TimestampUs};
    use nativeview_engine::LayoutRect;
    use nativeview_layout::StoreLayoutEngine;

    struct CountingFallbackEngine {
        inner: TaffyStoreLayout,
        layout_of_calls: Cell<usize>,
    }
    impl StoreLayoutEngine for CountingFallbackEngine {
        fn name(&self) -> &'static str {
            "counting-fallback"
        }
        fn set_text_measurer(&mut self, m: std::sync::Arc<dyn nativeview_layout::TextMeasurer>) {
            self.inner.set_text_measurer(m);
        }
        fn sync_changes(&mut self, store: &NodeStore, changes: &ChangeSet) {
            self.inner.sync_changes(store, changes);
        }
        fn compute_layout(&mut self, store: &NodeStore, root: NodeId, vp: Viewport) -> bool {
            self.inner.compute_layout(store, root, vp)
        }
        fn layout_of(&self, id: NodeId) -> Option<LayoutRect> {
            self.layout_of_calls.set(self.layout_of_calls.get() + 1);
            self.inner.layout_of(id)
        }
        fn reset(&mut self) {
            self.inner.reset();
        }
        fn top_layer(&self) -> &nativeview_layout::TopLayerIndex {
            self.inner.top_layer()
        }
        fn changed_rects(&self) -> Option<&[NodeId]> {
            None
        }
    }

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (top, resize_only, both, layout_only) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(600.0))
            .flex_direction(FlexDirection::Column);
        let top = tx.create();
        let resize_only = tx.create();
        let both = tx.create();
        let layout_only = tx.create();
        tx.edit::<Layout>(top).width(Length::points(400.0)).height(Length::points(40.0));
        tx.edit::<Layout>(resize_only).width(Length::points(200.0)).height(Length::points(50.0));
        tx.edit::<Layout>(both).width(Length::points(180.0)).height(Length::points(60.0));
        tx.edit::<Layout>(layout_only).width(Length::points(160.0)).height(Length::points(30.0));
        tx.set_children(NodeId::ROOT, &[top, resize_only, both, layout_only]);
        tx.commit_into(&mut changes);
        (top, resize_only, both, layout_only)
    };

    // (a) Zero listeners on a `changed_rects() == None` engine: O(1) early return, zero tree walk, 0 allocs.
    let mut fallback_scene = LaidOutScene::new(CountingFallbackEngine {
        inner: TaffyStoreLayout::new(),
        layout_of_calls: Cell::new(0),
    });
    fallback_scene.set_viewport(Viewport { width: 400.0, height: 600.0, scale_factor: 1.0 });
    fallback_scene.commit_frame(&store, &changes);
    fallback_scene.layout_engine().layout_of_calls.set(0);
    let mut out = EventBatchBuf::with_capacity(32, 0);
    let (emitted0, allocs0) = count_allocs(|| {
        fallback_scene.push_changed_layout_events(
            &store,
            &changes,
            SurfaceId::ROOT,
            TimestampUs::ZERO,
            &mut out,
        )
    });
    assert_eq!(emitted0, 0);
    assert_eq!(allocs0, 0, "0-listener early exit must be 0-alloc");
    assert_eq!(
        fallback_scene.layout_engine().layout_of_calls.get(),
        0,
        "0-listener fallback must perform zero tree walks / layout_of lookups"
    );

    // Subscribe listeners on a normal Taffy scene.
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport { width: 400.0, height: 600.0, scale_factor: 1.0 });
    scene.commit_frame(&store, &changes);
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(resize_only).listeners(EventSet::one(LayoutEvent::Resize));
        tx.edit::<Layout>(both).listeners(LayoutEvent::Layout | LayoutEvent::Resize);
        tx.edit::<Layout>(layout_only).listeners(EventSet::one(LayoutEvent::Layout));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    out.clear();
    let initial = scene.push_changed_layout_events(&store, &changes, SurfaceId::ROOT, TimestampUs::ZERO, &mut out);
    assert_eq!(initial, 4, "initial emit: resize_only(Resize) + both(Layout+Resize) + layout_only(Layout)");
    let evs: Vec<_> = out.as_validated().iter().map(|e| (e.node(), e.layout_event(), e.x(), e.y(), e.width(), e.height())).collect();
    assert!(evs.contains(&(resize_only, Some(LayoutEvent::Resize), 0.0, 0.0, 200.0, 50.0)));
    assert!(evs.contains(&(both, Some(LayoutEvent::Layout), 0.0, 90.0, 180.0, 60.0)));
    assert!(evs.contains(&(both, Some(LayoutEvent::Resize), 0.0, 0.0, 180.0, 60.0)));
    assert!(evs.contains(&(layout_only, Some(LayoutEvent::Layout), 0.0, 150.0, 160.0, 30.0)));

    // Warm up `layout_emit_marks` with one incremental layout pass before measuring steady-state 0-alloc.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(top).height(Length::points(50.0));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    out.clear();
    assert_eq!(
        scene.push_changed_layout_events(&store, &changes, SurfaceId::ROOT, TimestampUs::ZERO, &mut out),
        2
    );

    // (b) Grow `top` height from 50 -> 100: shifts `resize_only`, `both`, and `layout_only` down
    //     in Y without changing their (w, h). `Layout` emits, `Resize` MUST NOT emit!
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(top).height(Length::points(100.0));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    out.clear();
    let (shift_emitted, shift_allocs) = count_allocs(|| {
        scene.push_changed_layout_events(&store, &changes, SurfaceId::ROOT, TimestampUs::ZERO, &mut out)
    });
    assert_eq!(shift_emitted, 2, "pure Y translation must emit only Layout for `both` and `layout_only`");
    assert_eq!(shift_allocs, 0, "steady-state shift dispatch must be 0-alloc");
    let shift_evs: Vec<_> = out.as_validated().iter().map(|e| (e.node(), e.layout_event(), e.y())).collect();
    assert!(shift_evs.contains(&(both, Some(LayoutEvent::Layout), 150.0)));
    assert!(shift_evs.contains(&(layout_only, Some(LayoutEvent::Layout), 210.0)));
    assert!(
        shift_evs.iter().all(|(_, kind, _)| *kind != Some(LayoutEvent::Resize)),
        "translation-only shift must suppress LayoutEvent::Resize: {shift_evs:?}"
    );

    // (c) Resizing `resize_only` (h: 50 -> 72) and `both` (w: 180 -> 210) emits Resize + Layout, 0-alloc.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(resize_only).height(Length::points(72.0));
        tx.edit::<Layout>(both).width(Length::points(210.0));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    out.clear();
    let (resize_emitted, resize_allocs) = count_allocs(|| {
        scene.push_changed_layout_events(&store, &changes, SurfaceId::ROOT, TimestampUs::ZERO, &mut out)
    });
    assert_eq!(resize_allocs, 0, "steady-state Resize dispatch must be 0-alloc");
    assert_eq!(resize_emitted, 4, "resize_only(Resize) + both(Layout+Resize) + layout_only(Layout shifted)");
    let res_evs: Vec<_> = out.as_validated().iter().map(|e| (e.node(), e.layout_event(), e.x(), e.y(), e.width(), e.height())).collect();
    assert!(res_evs.contains(&(resize_only, Some(LayoutEvent::Resize), 0.0, 0.0, 200.0, 72.0)));
    assert!(res_evs.contains(&(both, Some(LayoutEvent::Resize), 0.0, 0.0, 210.0, 60.0)));
    assert!(res_evs.contains(&(both, Some(LayoutEvent::Layout), 0.0, 172.0, 210.0, 60.0)));

    // (c2) Calling `push_changed_layout_events` again within the same commit epoch is idempotent
    //      (e.g. `HeadlessBackend::commit_with` followed by a caller's `push_changed_layout_events`),
    //      and the subsequent commit with unchanged size suppresses `Resize`.
    out.clear();
    let (repeat_emitted, repeat_allocs) = count_allocs(|| {
        scene.push_changed_layout_events(&store, &changes, SurfaceId::ROOT, TimestampUs::ZERO, &mut out)
    });
    assert_eq!(repeat_allocs, 0, "repeat same-epoch push_changed_layout_events must be 0-alloc");
    assert_eq!(repeat_emitted, 4, "same-epoch push_changed_layout_events must remain idempotent");
    let repeat_evs: Vec<_> = out.as_validated().iter().map(|e| (e.node(), e.layout_event(), e.width(), e.height())).collect();
    assert!(repeat_evs.contains(&(resize_only, Some(LayoutEvent::Resize), 200.0, 72.0)));
    assert!(repeat_evs.contains(&(both, Some(LayoutEvent::Resize), 210.0, 60.0)));

    // Next commit with pure Y shift must now suppress Resize for the new (200x72, 210x60) sizes.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(top).height(Length::points(110.0));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    out.clear();
    let after_repeat = scene.push_changed_layout_events(&store, &changes, SurfaceId::ROOT, TimestampUs::ZERO, &mut out);
    assert_eq!(after_repeat, 2, "next commit with same size must emit only Layout, not Resize");
    assert!(
        out.as_validated().iter().all(|e| e.layout_event() != Some(LayoutEvent::Resize)),
        "next commit with unchanged size must suppress Resize"
    );

    // (d) Unsubscribing all listeners restores O(1) zero-listener skip.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(resize_only).listeners(EventSet::EMPTY);
        tx.edit::<Layout>(both).listeners(EventSet::EMPTY);
        tx.edit::<Layout>(layout_only).listeners(EventSet::EMPTY);
        tx.edit::<Layout>(top).height(Length::points(20.0));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    out.clear();
    assert_eq!(
        scene.push_changed_layout_events(&store, &changes, SurfaceId::ROOT, TimestampUs::ZERO, &mut out),
        0
    );
}

#[test]
fn responsive_media_scroll_axes_updates_taffy_overflow() {
    use nativeview_store::RowPatch;
    use nativeview_tables::media::{MediaEnv, MediaQuery};
    use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
    use nativeview_tables::tables::Responsive;

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scroller, inner) = {
        let mut tx = store.tx();
        let sc = tx.create();
        let child = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(200.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        // `sc` is a flex item with `flex_grow: 1` and a tall 500px child.
        // Without `Scroll` (default `overflow: visible`), CSS min-height:auto forces `sc` to 500px.
        // When `@media (min-width: 600px)` sets `Scroll::AXES = ScrollAxes::Vertical`, effective
        // overflow becomes `(Hidden, Auto)` so `sc` shrinks to fit the 200px root!
        tx.edit::<Layout>(sc)
            .width(Length::points(200.0))
            .flex_grow(1.0)
            .flex_direction(FlexDirection::Column);
        let mut patch = RowPatch::new();
        patch.set(Scroll::AXES, ScrollAxes::Vertical);
        let rules = StyleRules::new(vec![StyleRule::new(
            RulePredicate::media(MediaQuery::min_width(600)),
            patch,
        )]);
        tx.edit::<Responsive>(sc).style_rules(Some(&rules));

        tx.edit::<Layout>(child)
            .width(Length::points(200.0))
            .height(Length::points(500.0))
            .flex_shrink(0.0);
        tx.set_children(sc, &[child]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, child)
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 200.0,
        height: 200.0,
        scale_factor: 1.0,
    });
    scene.set_media_env(MediaEnv {
        width_pt: 400.0,
        ..Default::default()
    });
    scene.commit_frame(&store, &changes);
    assert_eq!(
        scene.layout_of(scroller).expect("narrow scroller").height,
        500.0,
        "before @media matches, overflow is visible so min-height:auto expands scroller to child's 500px"
    );

    scene.set_media_env(MediaEnv {
        width_pt: 800.0,
        ..Default::default()
    });
    scene.recompute_layout(&store);
    assert_eq!(
        scene.layout_of(scroller).expect("wide scroller").height,
        200.0,
        "@media Scroll::AXES override must fold into TaffyStoreLayout overflow and clamp scroller to 200px"
    );
    assert_eq!(scene.layout_of(inner).expect("child").height, 500.0);
}
