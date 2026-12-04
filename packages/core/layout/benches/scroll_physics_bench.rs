//! Criterion benchmarks for Tier-1 scroll chaining, 120 Hz closed-form scroll physics stepping,
//! and Layer-1 scroll anchor capture + reconcile on a 1,000-row container.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_engine::Viewport;
    use nativeview_layout::{
        LaidOutScene, ScrollInputKind, ScrollPhysicsProfile, ScrollTouchPhase, TaffyStoreLayout,
    };
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::{
        FlexDirection, Layout, OverscrollBehavior, Scroll, ScrollAxes, register_core_tables,
    };

    fn build_nested_3() -> (NodeStore, LaidOutScene, [NodeId; 3]) {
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
                .height(Length::points(400.0));
            for &(n, h) in &[(outer, 400.0), (mid, 900.0), (inner, 1400.0)] {
                tx.edit::<Layout>(n)
                    .width(Length::points(400.0))
                    .height(Length::points(h))
                    .flex_shrink(0.0)
                    .flex_direction(FlexDirection::Column);
                tx.edit::<Scroll>(n)
                    .axes(ScrollAxes::Both)
                    .bounce(true)
                    .overscroll_behavior_y(OverscrollBehavior::Auto);
            }
            tx.edit::<Layout>(leaf)
                .width(Length::points(800.0))
                .height(Length::points(4000.0))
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
        scene.set_scroll_physics_profile(ScrollPhysicsProfile::Apple);
        scene.set_scroll_synthetic_momentum(true);
        scene.commit_frame(&store, &changes);
        (store, scene, ids)
    }

    pub fn bench_scroll_physics(c: &mut Criterion) {
        // 1. Nested 3-container scroll chain walk (`inner` & `mid` pinned at top edge 0.0 so
        // every iteration traverses all 3 containers and consumes residual `dy < 0` on `outer`).
        let (store3, mut scene3, [outer, mid, inner]) = build_nested_3();
        let _ = scene3.set_scroll_offset_clamped(&store3, outer, 0.0, 400.0);
        let probe = scene3.apply_scroll_chain(
            &store3,
            inner,
            0.0,
            -24.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Moved,
                timestamp_ms: 8,
            },
        );
        assert!(
            probe.consumed_y,
            "probe must chain through inner & mid into outer"
        );
        assert_eq!(scene3.scroll_offset(inner).1, 0.0);
        assert_eq!(scene3.scroll_offset(mid).1, 0.0);
        assert!(
            (scene3.scroll_offset(outer).1 - 376.0).abs() < 0.5,
            "expected outer to absorb -24px chain, got {}",
            scene3.scroll_offset(outer).1
        );
        let mut tick = 1u64;
        c.bench_function("scroll_chain_nested_3", |b| {
            b.iter(|| {
                if scene3.scroll_offset(outer).1 < 20.0 {
                    let _ = scene3.set_scroll_offset_clamped(&store3, outer, 0.0, 480.0);
                }
                tick = tick.wrapping_add(1);
                black_box(scene3.apply_scroll_chain(
                    &store3,
                    inner,
                    0.0,
                    black_box(-1.0),
                    ScrollInputKind::SmoothPixels {
                        phase: ScrollTouchPhase::Moved,
                        timestamp_ms: tick * 8,
                    },
                ))
            });
        });

        // 2. 120 Hz closed-form physics step (momentum + spring).
        let (store_p, mut scene_p, [_, _, sc]) = build_nested_3();
        c.bench_function("scroll_physics_step_120hz", |b| {
            b.iter(|| {
                if !scene_p.has_active_scroll_physics() {
                    let _ = scene_p.set_scroll_offset_clamped(&store_p, sc, 0.0, 500.0);
                    let _ = scene_p.apply_scroll_chain(
                        &store_p,
                        sc,
                        0.0,
                        12.0,
                        ScrollInputKind::SmoothPixels {
                            phase: ScrollTouchPhase::Started,
                            timestamp_ms: 10,
                        },
                    );
                    let _ = scene_p.apply_scroll_chain(
                        &store_p,
                        sc,
                        0.0,
                        32.0,
                        ScrollInputKind::SmoothPixels {
                            phase: ScrollTouchPhase::Moved,
                            timestamp_ms: 26,
                        },
                    );
                    let _ = scene_p.apply_scroll_chain(
                        &store_p,
                        sc,
                        0.0,
                        0.0,
                        ScrollInputKind::SmoothPixels {
                            phase: ScrollTouchPhase::Ended,
                            timestamp_ms: 30,
                        },
                    );
                }
                black_box(scene_p.step_scroll_physics(&store_p, black_box(1.0 / 120.0)))
            });
        });

        // 3. Layer-1 scroll anchor capture + reconcile on a 1,000-row container.
        register_core_tables();
        let mut store_1k = NodeStore::new();
        let mut changes_1k = ChangeSet::default();
        let (scroller_1k, rows_1k) = {
            let mut tx = store_1k.tx();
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
            tx.commit_into(&mut changes_1k);
            (sc, kids)
        };
        let mut scene_1k = LaidOutScene::new(TaffyStoreLayout::new());
        scene_1k.set_viewport(Viewport {
            width: 320.0,
            height: 480.0,
            scale_factor: 1.0,
        });
        scene_1k.commit_frame(&store_1k, &changes_1k);
        let _ = scene_1k.set_scroll_offset_clamped(&store_1k, scroller_1k, 0.0, 2000.0);
        let _ = scene_1k.reconcile_scroll_offsets(&store_1k);

        // 3a. Isolated Layer-1 scroll anchor capture + reconcile on 1,000 rows (excluding Taffy relayout).
        c.bench_function("scroll_anchor_capture_reconcile_only_1k", |b| {
            b.iter(|| {
                scene_1k.capture_scroll_anchors(&store_1k);
                let changed = scene_1k.reconcile_scroll_offsets(&store_1k);
                black_box(changed.len())
            });
        });

        // 3b. End-to-end 1,000-row height mutation + Taffy commit + Layer-1 scroll anchor reconcile.
        let mut toggle = false;
        c.bench_function("scroll_anchor_capture_reconcile_1k", |b| {
            b.iter(|| {
                toggle = !toggle;
                let h = if toggle { 56.0 } else { 40.0 };
                {
                    let mut tx = store_1k.tx();
                    tx.edit::<Layout>(rows_1k[5]).height(Length::points(h));
                    tx.commit_into(&mut changes_1k);
                }
                let ran = scene_1k.commit_frame(&store_1k, &changes_1k);
                let changed = scene_1k.reconcile_scroll_offsets(&store_1k);
                black_box((ran, changed.len()))
            });
        });
    }

    criterion_group!(benches, bench_scroll_physics);
}

#[cfg(not(target_arch = "wasm32"))]
criterion::criterion_main!(native::benches);
