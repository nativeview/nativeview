//! Criterion benchmarks for `nativeview-scroll-physics`: nested 3-container scroll chain walk,
//! 120 Hz closed-form momentum/spring stepping, and per-container `nv.scroll_physics` `PageSnap`
//! override stepping.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_engine::Viewport;
    use nativeview_layout::{LaidOutScene, ScrollInputKind, ScrollTouchPhase, TaffyStoreLayout};
    use nativeview_scroll_physics::{
        PlatformScrollPhysics, ScrollBoundaryMode, ScrollPhysics, ScrollSnapMode,
    };
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::{
        FlexDirection, Layout, OverscrollBehavior, Scroll, ScrollAxes, register_core_tables,
    };

    fn build_nested_3() -> (NodeStore, LaidOutScene<TaffyStoreLayout>, [NodeId; 3]) {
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
        scene.set_scroll_physics(Box::new(PlatformScrollPhysics::apple()));
        scene.set_scroll_synthetic_momentum(true);
        scene.commit_frame(&store, &changes);
        (store, scene, ids)
    }

    pub fn bench_scroll_physics(c: &mut Criterion) {
        // 1. Nested 3-container scroll chain walk.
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
        assert!(probe.consumed_y);
        assert_eq!(scene3.scroll_offset(inner).1, 0.0);
        assert_eq!(scene3.scroll_offset(mid).1, 0.0);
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

        // 3. Per-container `nv.scroll_physics` override + PageSnap 120 Hz step.
        register_core_tables();
        let mut store_ov = NodeStore::new();
        let mut changes_ov = ChangeSet::default();
        let carousel = {
            let mut tx = store_ov.tx();
            let c_node = tx.create();
            let wide = tx.create();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(300.0))
                .height(Length::points(200.0));
            tx.edit::<Layout>(c_node)
                .width(Length::points(300.0))
                .height(Length::points(200.0));
            tx.edit::<Scroll>(c_node).axes(ScrollAxes::Horizontal);
            tx.edit::<ScrollPhysics>(c_node)
                .boundary(ScrollBoundaryMode::Bounce)
                .snap_mode(ScrollSnapMode::Page)
                .spring_omega(20.0);
            tx.edit::<Layout>(wide)
                .width(Length::points(1800.0))
                .height(Length::points(200.0))
                .flex_shrink(0.0);
            tx.set_children(c_node, &[wide]);
            tx.set_children(NodeId::ROOT, &[c_node]);
            tx.commit_into(&mut changes_ov);
            c_node
        };
        let mut scene_ov = LaidOutScene::new(TaffyStoreLayout::new());
        scene_ov.set_viewport(Viewport {
            width: 300.0,
            height: 200.0,
            scale_factor: 1.0,
        });
        scene_ov.set_scroll_physics(Box::new(PlatformScrollPhysics::apple()));
        scene_ov.set_scroll_synthetic_momentum(true);
        scene_ov.commit_frame(&store_ov, &changes_ov);
        c.bench_function("scroll_physics_override_page_snap_step_120hz", |b| {
            b.iter(|| {
                if !scene_ov.has_active_scroll_physics() {
                    let _ = scene_ov.set_scroll_offset_clamped(&store_ov, carousel, 0.0, 0.0);
                    let _ = scene_ov.apply_scroll_chain(
                        &store_ov,
                        carousel,
                        180.0,
                        0.0,
                        ScrollInputKind::SmoothPixels {
                            phase: ScrollTouchPhase::Started,
                            timestamp_ms: 10,
                        },
                    );
                    let _ = scene_ov.apply_scroll_chain(
                        &store_ov,
                        carousel,
                        0.0,
                        0.0,
                        ScrollInputKind::SmoothPixels {
                            phase: ScrollTouchPhase::Ended,
                            timestamp_ms: 200,
                        },
                    );
                }
                black_box(scene_ov.step_scroll_physics(&store_ov, black_box(1.0 / 120.0)))
            });
        });
    }

    criterion_group!(benches, bench_scroll_physics);
}

#[cfg(not(target_arch = "wasm32"))]
criterion::criterion_main!(native::benches);
