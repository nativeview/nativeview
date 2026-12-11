//! Criterion benchmarks for 10k-child viewport-banded culling, incremental scroll content bounds
//! caching, O(1) `has_clipping_descendant` skip, and unchanged-subtree append reuse.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_engine::{LayoutRect, Viewport};
    use nativeview_layout::{
        LaidOutScene, SceneStackingStyleSource, ScrollInputKind, StackingPlan, TaffyStoreLayout,
        compute_scroll_content_size, intersects_clip,
    };
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::{
        FlexDirection, Layout, Position, Scroll, ScrollAxes, register_core_tables,
    };

    const VP: Viewport = Viewport {
        width: 400.0,
        height: 600.0,
        scale_factor: 1.0,
    };

    pub fn bench_scroll_viewport_band_10k(c: &mut Criterion) {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (scroller, rows) = {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(VP.width))
                .height(Length::points(VP.height))
                .flex_direction(FlexDirection::Column);
            let sc = tx.create();
            tx.edit::<Layout>(sc)
                .width(Length::points(VP.width))
                .height(Length::points(VP.height))
                .flex_direction(FlexDirection::Column)
                .flex_shrink(0.0);
            tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
            let mut kids = Vec::with_capacity(10_000);
            for _ in 0..10_000 {
                let r = tx.create();
                tx.edit::<Layout>(r)
                    .width(Length::points(VP.width))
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
        scene.set_viewport(VP);
        scene.commit_frame(&store, &changes);
        let _ = scene.set_scroll_offset_clamped(&store, scroller, 0.0, 200_000.0);
        // Warm cached StackingPlan + ScopeBand + ScrollBoundsCache.
        let _ = scene.scroll_content_size(&store, scroller);
        let _ = scene.has_clipping_descendant(&store, NodeId::ROOT);
        let _ = scene.for_each_visible_scroll_item(&store, scroller, 80.0, |_| {});

        c.bench_function("scroll_content_size_10k_uncached_linear", |b| {
            b.iter(|| {
                let cascade = scene.style_cascade();
                black_box(compute_scroll_content_size(
                    &store,
                    |id| scene.layout_of(id),
                    |id| cascade.display(&store, id),
                    scroller,
                ))
            });
        });

        c.bench_function("scroll_content_size_10k_cached_o1", |b| {
            b.iter(|| black_box(scene.scroll_content_size(&store, scroller)));
        });

        c.bench_function("visible_scroll_children_10k_linear_scan", |b| {
            let vp_rect = scene.layout_of(scroller).expect("scroller laid out");
            let (sx, sy) = scene.compositor_scroll_shift(&store, scroller);
            b.iter(|| {
                let mut count = 0usize;
                for &cid in store.children(scroller) {
                    if let Some(r) = scene.layout_of(cid) {
                        let shifted = LayoutRect {
                            x: r.x - sx,
                            y: r.y - sy,
                            width: r.width,
                            height: r.height,
                        };
                        if intersects_clip(vp_rect, shifted, 80.0) {
                            count += 1;
                        }
                    }
                }
                black_box(count)
            });
        });

        c.bench_function("visible_scroll_children_10k_banded_ologn", |b| {
            b.iter(|| {
                let mut count = 0usize;
                let n = scene.for_each_visible_scroll_item(&store, scroller, 80.0, |_| {
                    count += 1;
                });
                black_box((n, count))
            });
        });

        c.bench_function("hit_test_10k_scroll_list_banded", |b| {
            b.iter(|| black_box(scene.hit_test_painted(&store, black_box(120.0), black_box(220.0))));
        });

        c.bench_function("has_clipping_descendant_10k_o1_skip", |b| {
            b.iter(|| {
                let has = scene.has_clipping_descendant(&store, scroller);
                let walked = scene.for_each_clipping_descendant(&store, scroller, |_| {});
                black_box((has, walked))
            });
        });

        c.bench_function("apply_scroll_chain_10k_cached_bounds", |b| {
            b.iter(|| {
                if scene.scroll_offset(scroller).1 > 390_000.0 {
                    let _ = scene.set_scroll_offset_clamped(&store, scroller, 0.0, 10_000.0);
                }
                black_box(scene.apply_scroll_chain(
                    &store,
                    rows[5_000],
                    0.0,
                    black_box(16.0),
                    ScrollInputKind::Instant,
                ))
            });
        });

        // 100x100 (10,000-cell) 2D grid hit-test: linear scan vs SpatialGrid2D acceleration.
        let mut grid_store = NodeStore::new();
        let mut grid_changes = ChangeSet::default();
        {
            let mut tx = grid_store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(4000.0))
                .height(Length::points(3000.0));
            let mut cells = Vec::with_capacity(10_000);
            for row in 0..100usize {
                for col in 0..100usize {
                    let cell = tx.create();
                    tx.edit::<Layout>(cell)
                        .position(Position::Absolute)
                        .inset_left(Length::points(col as f32 * 40.0))
                        .inset_top(Length::points(row as f32 * 30.0))
                        .width(Length::points(38.0))
                        .height(Length::points(28.0));
                    cells.push(cell);
                }
            }
            tx.set_children(NodeId::ROOT, &cells);
            tx.commit_into(&mut grid_changes);
        }
        let mut grid_scene = LaidOutScene::new(TaffyStoreLayout::new());
        grid_scene.set_viewport(Viewport {
            width: 4000.0,
            height: 3000.0,
            scale_factor: 1.0,
        });
        grid_scene.commit_frame(&grid_store, &grid_changes);
        // Warm cached StackingPlan + ScopeSpatialGrid.
        let _ = grid_scene.hit_test_painted(&grid_store, 2019.0, 1514.0);

        let mut linear_plan = StackingPlan::default();
        let style = SceneStackingStyleSource::new(grid_scene.style_cascade(), |_, base| base);
        linear_plan.build(&grid_store, &[], &[], &style);

        c.bench_function("hit_test_10k_2d_grid_linear", |b| {
            b.iter(|| {
                black_box(grid_scene.hit_test_with_plan(
                    &grid_store,
                    &linear_plan,
                    black_box(2019.0),
                    black_box(1514.0),
                    |_, base| base,
                    |_| true,
                ))
            });
        });

        c.bench_function("hit_test_10k_2d_grid_spatial_o1", |b| {
            b.iter(|| {
                black_box(grid_scene.hit_test_painted(
                    &grid_store,
                    black_box(2019.0),
                    black_box(1514.0),
                ))
            });
        });
    }

    criterion_group!(benches, bench_scroll_viewport_band_10k);
}

#[cfg(not(target_arch = "wasm32"))]
criterion::criterion_main!(native::benches);
