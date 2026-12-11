//! `HitOverrides::overrides_epoch` O(1) fast-path tests and `CountingAlloc` zero-allocation
//! guards for steady-state, post-paint-mutation, and deep (> 64) `hit_test` paths.

use std::cell::Cell;

use nativeview_abi::{EventSet, InteractionEvent};
use nativeview_engine::Viewport;
use nativeview_layout::{
    EpochTransformOverrides, HitOverrideSourceId, HitOverrides, LaidOutScene, TaffyStoreLayout,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{
    FlexDirection, Interaction, Isolation, Layout, Overflow, Visual, core_realization_order,
};
use nativeview_tables::transform::Transform2D;
use nativeview_test_support::measure_allocs;

const VP: Viewport = Viewport {
    width: 400.0,
    height: 300.0,
    scale_factor: 1.0,
};

fn new_store_and_scene() -> (NodeStore, ChangeSet, LaidOutScene<TaffyStoreLayout>) {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let changes = ChangeSet::default();
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(VP);
    (store, changes, scene)
}

#[test]
fn overrides_epoch_fast_path_skips_mismatch_scan_and_detects_flips() {
    struct CountingOverrides {
        source_id: HitOverrideSourceId,
        epoch: u64,
        target: NodeId,
        tf: Option<Transform2D>,
        calls: Cell<usize>,
    }

    impl HitOverrides for CountingOverrides {
        fn resolve_transform(&self, id: NodeId, base: Option<Transform2D>) -> Option<Transform2D> {
            self.calls.set(self.calls.get() + 1);
            if id == self.target { self.tf } else { base }
        }

        fn overrides_epoch(&self) -> Option<(HitOverrideSourceId, u64)> {
            Some((self.source_id, self.epoch))
        }
    }

    let (mut store, mut changes, mut scene) = new_store_and_scene();
    let target = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(VP.width))
            .height(Length::points(VP.height))
            .flex_direction(FlexDirection::Column);
        let mut children = Vec::with_capacity(200);
        for _ in 0..200 {
            let n = tx.create();
            tx.edit::<Layout>(n)
                .width(Length::points(100.0))
                .height(Length::points(20.0))
                .flex_shrink(0.0);
            tx.edit::<Interaction>(n).listeners(EventSet::one(InteractionEvent::Press));
            children.push(n);
        }
        tx.set_children(NodeId::ROOT, &children);
        tx.commit_into(&mut changes);
        children[0]
    };
    scene.commit_frame(&store, &changes);

    let src1 = HitOverrideSourceId::next();
    let ov1 = CountingOverrides {
        source_id: src1,
        epoch: 1,
        target,
        tf: Some(Transform2D::translate(150.0, 0.0)),
        calls: Cell::new(0),
    };
    assert_eq!(
        scene.hit_test_where_with_overrides(&store, 200.0, 10.0, &ov1, |_| true),
        Some(target)
    );
    let builds = scene.stacking_plan_build_count();

    // Steady-state hit at matching (source_id, epoch) MUST skip has_override_mismatch (O(1)).
    ov1.calls.set(0);
    assert_eq!(
        scene.hit_test_where_with_overrides(&store, 200.0, 10.0, &ov1, |_| true),
        Some(target)
    );
    assert_eq!(scene.stacking_plan_build_count(), builds);
    assert!(
        ov1.calls.get() <= 4,
        "steady-state hit with matching overrides_epoch must skip O(N) mismatch scan, got {} calls",
        ov1.calls.get()
    );

    // Continuous non-identity transform update (epoch 1 -> 2): 0 rebuilds, then O(1) at epoch 2.
    let ov2 = CountingOverrides {
        source_id: src1,
        epoch: 2,
        target,
        tf: Some(Transform2D::translate(200.0, 0.0)),
        calls: Cell::new(0),
    };
    assert_eq!(
        scene.hit_test_where_with_overrides(&store, 250.0, 10.0, &ov2, |_| true),
        Some(target)
    );
    assert_eq!(
        scene.stacking_plan_build_count(),
        builds,
        "non-identity -> non-identity transform update must not rebuild StackingPlan"
    );
    ov2.calls.set(0);
    assert_eq!(
        scene.hit_test_where_with_overrides(&store, 250.0, 10.0, &ov2, |_| true),
        Some(target)
    );
    assert!(
        ov2.calls.get() <= 4,
        "cached epoch 2 must hit O(1) fast path, got {} calls",
        ov2.calls.get()
    );

    // Flipping back to identity at epoch 3 MUST rebuild and restore untranslated hit position.
    let ov3 = CountingOverrides {
        source_id: src1,
        epoch: 3,
        target,
        tf: None,
        calls: Cell::new(0),
    };
    assert_eq!(
        scene.hit_test_where_with_overrides(&store, 250.0, 10.0, &ov3, |id| id != NodeId::ROOT),
        None
    );
    assert_eq!(
        scene.hit_test_where_with_overrides(&store, 50.0, 10.0, &ov3, |id| id != NodeId::ROOT),
        Some(target)
    );
    assert_eq!(scene.stacking_plan_build_count(), builds + 1);

    // Distinct source_id at the SAME numeric epoch 3 must NOT collide with src1's cached epoch 3.
    let src2 = HitOverrideSourceId::next();
    let ov_other = CountingOverrides {
        source_id: src2,
        epoch: 3,
        target,
        tf: Some(Transform2D::translate(150.0, 0.0)),
        calls: Cell::new(0),
    };
    assert_eq!(
        scene.hit_test_where_with_overrides(&store, 200.0, 10.0, &ov_other, |_| true),
        Some(target)
    );
    assert_eq!(scene.stacking_plan_build_count(), builds + 2);
}

#[test]
fn zero_alloc_steady_state_and_post_paint_mutation_hit_test() {
    assert!(
        measure_allocs(|| std::hint::black_box(vec![1u8; 64])).1.allocs > 0,
        "CountingAlloc positive control must observe heap allocation"
    );

    let (mut store, mut changes, mut scene) = new_store_and_scene();
    let (card, animated) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(VP.width))
            .height(Length::points(VP.height))
            .flex_direction(FlexDirection::Column);
        let mut cards = Vec::with_capacity(128);
        for i in 0..128 {
            let c = tx.create();
            tx.edit::<Layout>(c)
                .width(Length::points(200.0))
                .height(Length::points(20.0))
                .flex_shrink(0.0);
            tx.edit::<Visual>(c).background(Rgba::rgb((i & 255) as u8, 40, 80));
            tx.edit::<Interaction>(c).listeners(EventSet::one(InteractionEvent::Press));
            cards.push(c);
        }
        tx.set_children(NodeId::ROOT, &cards);
        tx.commit_into(&mut changes);
        (cards[0], cards[2])
    };
    scene.commit_frame(&store, &changes);

    let src = HitOverrideSourceId::next();
    let ov = EpochTransformOverrides::new(src, 1, |id, base| {
        if id == animated { Some(Transform2D::translate(5.0, 0.0)) } else { base }
    });

    assert_eq!(scene.hit_test(&store, 50.0, 10.0), Some(card));
    let (hit, stats) = measure_allocs(|| scene.hit_test(&store, 50.0, 10.0));
    assert_eq!(hit, Some(card));
    assert_eq!(stats.allocs, 0, "steady-state hit_test must allocate 0 times");

    assert_eq!(
        scene.hit_test_where_with_overrides(&store, 50.0, 50.0, ov, |_| true),
        Some(animated)
    );
    let builds_before_paint = scene.stacking_plan_build_count();
    let (hit_ov, stats_ov) =
        measure_allocs(|| scene.hit_test_where_with_overrides(&store, 50.0, 50.0, ov, |_| true));
    assert_eq!(hit_ov, Some(animated));
    assert_eq!(stats_ov.allocs, 0, "steady-state hit_test_where_with_overrides must allocate 0");

    // Paint-only mutation -> commit_frame -> hit_test_where_with_overrides: 0 allocs AND 0 rebuilds.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(card).background(Rgba::rgb(255, 128, 0));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let (hit_post, stats_post) =
        measure_allocs(|| scene.hit_test_where_with_overrides(&store, 50.0, 50.0, ov, |_| true));
    assert_eq!(hit_post, Some(animated));
    assert_eq!(stats_post.allocs, 0, "post-paint-mutation hit_test must allocate 0 times");
    assert_eq!(
        scene.stacking_plan_build_count(),
        builds_before_paint,
        "post-paint-mutation hit_test must not rebuild StackingPlan"
    );
}

#[test]
fn zero_alloc_deep_tree_over_64_hit_test_and_clipping_descendants() {
    assert!(
        measure_allocs(|| std::hint::black_box(vec![1u8; 64])).1.allocs > 0,
        "CountingAlloc positive control must observe heap allocation"
    );

    const DEPTH: usize = 80;
    let (mut store, mut changes, mut scene) = new_store_and_scene();
    let leaf = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(VP.width))
            .height(Length::points(VP.height));
        let mut parent = NodeId::ROOT;
        for _ in 0..DEPTH {
            let n = tx.create();
            tx.edit::<Layout>(n)
                .width(Length::points(200.0))
                .height(Length::points(200.0));
            tx.edit::<Visual>(n)
                .isolation(Isolation::Isolate)
                .overflow_x(Overflow::Hidden)
                .overflow_y(Overflow::Hidden);
            tx.set_children(parent, &[n]);
            parent = n;
        }
        tx.edit::<Interaction>(parent).listeners(EventSet::one(InteractionEvent::Press));
        tx.commit_into(&mut changes);
        parent
    };
    scene.commit_frame(&store, &changes);

    let src = HitOverrideSourceId::next();
    let ov = EpochTransformOverrides::new(src, 1, |id, base| {
        if id == leaf { Some(Transform2D::translate(2.0, 2.0)) } else { base }
    });

    // Warm scratch buffers past depth 64 once.
    assert_eq!(scene.hit_test(&store, 50.0, 50.0), Some(leaf));
    let mut warm_clips = 0usize;
    let visited = scene.for_each_clipping_descendant(&store, NodeId::ROOT, |_| warm_clips += 1);
    assert_eq!(visited, DEPTH);
    assert_eq!(warm_clips, DEPTH);

    let (hit, stats) = measure_allocs(|| scene.hit_test(&store, 50.0, 50.0));
    assert_eq!(hit, Some(leaf));
    assert_eq!(
        stats.allocs, 0,
        "steady-state hit_test on {DEPTH}-deep clipping/stacking tree must allocate 0 (got {})",
        stats.allocs
    );

    let (clip_cnt, clip_stats) = measure_allocs(|| {
        let mut c = 0usize;
        scene.for_each_clipping_descendant(&store, NodeId::ROOT, |_| c += 1);
        c
    });
    assert_eq!(clip_cnt, DEPTH);
    assert_eq!(
        clip_stats.allocs, 0,
        "steady-state for_each_clipping_descendant on {DEPTH}-deep tree must allocate 0 (got {})",
        clip_stats.allocs
    );

    assert_eq!(
        scene.hit_test_where_with_overrides(&store, 50.0, 50.0, ov, |_| true),
        Some(leaf)
    );
    let (hit_ov, stats_ov) =
        measure_allocs(|| scene.hit_test_where_with_overrides(&store, 50.0, 50.0, ov, |_| true));
    assert_eq!(hit_ov, Some(leaf));
    assert_eq!(
        stats_ov.allocs, 0,
        "steady-state hit_test_where_with_overrides on {DEPTH}-deep tree must allocate 0 (got {})",
        stats_ov.allocs
    );
}
