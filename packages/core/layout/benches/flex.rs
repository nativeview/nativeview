//! Criterion benchmarks for initial and steady-state dirty 1D flex layout
//! (`SIMPLE_FLEX_1D`).
//!
//! Measures:
//! - `flex_mount`: sync and sync through first layout of 100 and 1,000 nested cards.
//! - `flex_1k/dirty_leaf_size`: single dirty leaf size edit propagating up to root.
//! - `flex_1k/dirty_flex_grow`: single dirty `flex_grow` edit inside a nested row.
//! - `flex_1k/dirty_full_tree_width`: root `padding_left` edit invalidating `CacheTree` across
//!   all 301 flex containers and moving all 1,000 non-root nodes.
//!
//! Zero-allocation enforcement lives in `tests/suite/zero_alloc/flex1d.rs` (keeping this publishable
//! crate's `[[bench]]` targets free of `publish = false` dev crates).

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
#[path = "../tests/support/flex_tree.rs"]
mod flex_tree;

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{BatchSize, BenchmarkId, Criterion, criterion_group};
    use nativeview_layout::TaffyStoreLayout;
    use nativeview_store::{Length, NodeId};
    use nativeview_tables::tables::Layout;

    use super::flex_tree::{FlexUi, TOTAL_NODES, VP};

    fn bench_flex_mount(c: &mut Criterion) {
        let mut group = c.benchmark_group("flex_mount");
        for cards in [100, 1_000] {
            let tree = FlexUi::with_cards(cards);
            assert_eq!(tree.changes.created.len(), 1 + cards * 10);
            assert_eq!(tree.changes.children.len(), 1 + cards * 3);
            // Replay the real initial commit into a fresh layout. Exclude store construction
            // and layout destruction so both timings start at the same public boundary.
            for (name, compute) in [("sync", false), ("sync_and_layout", true)] {
                group.bench_function(BenchmarkId::new(name, cards), |b| {
                    b.iter_batched_ref(
                        TaffyStoreLayout::new,
                        |layout| {
                            layout.sync_changes(&tree.store, &tree.changes);
                            if compute {
                                assert!(layout.compute_layout(&tree.store, NodeId::ROOT, VP));
                            }
                            black_box(layout);
                        },
                        BatchSize::PerIteration,
                    )
                });
            }
        }
        group.finish();
    }

    fn bench_flex_layout(c: &mut Criterion) {
        let mut tree = FlexUi::new();
        let target_size = tree.size_leaves[50];
        let target_grow = tree.grow_leaves[50];

        // Warm caches and scratch buffers.
        for f in 0..16 {
            tree.edit_leaf_size(f);
            tree.edit_flex_grow(f);
            tree.edit_full_tree_width(f);
        }
        assert_eq!(
            tree.layout.changed_rects().map(<[NodeId]>::len),
            Some(TOTAL_NODES - 1),
            "dirty_full_tree_width must invalidate all 301 containers and move all 1,000 descendants"
        );

        let mut frame = 16usize;
        let mut group = c.benchmark_group("flex_1k");
        group.bench_function("dirty_leaf_size", |b| {
            b.iter(|| {
                frame += 1;
                let sz = 25.0 + (frame % 13) as f32;
                {
                    let mut tx = tree.store.tx();
                    tx.edit::<Layout>(target_size)
                        .width(Length::points(sz))
                        .height(Length::points(sz));
                    tx.commit_into(&mut tree.changes);
                }
                tree.layout.sync_changes(&tree.store, &tree.changes);
                assert!(tree.layout.compute_layout(&tree.store, NodeId::ROOT, VP));
                black_box(tree.layout.changed_rects().map_or(0, <[NodeId]>::len));
            })
        });
        group.bench_function("dirty_flex_grow", |b| {
            b.iter(|| {
                frame += 1;
                let grow = 1.5 + (frame % 7) as f32 * 0.5;
                {
                    let mut tx = tree.store.tx();
                    tx.edit::<Layout>(target_grow).flex_grow(grow);
                    tx.commit_into(&mut tree.changes);
                }
                tree.layout.sync_changes(&tree.store, &tree.changes);
                assert!(tree.layout.compute_layout(&tree.store, NodeId::ROOT, VP));
                black_box(tree.layout.changed_rects().map_or(0, <[NodeId]>::len));
            })
        });
        group.bench_function("dirty_full_tree_width", |b| {
            b.iter(|| {
                frame += 1;
                tree.edit_full_tree_width(frame);
                black_box(tree.layout.changed_rects().map_or(0, <[NodeId]>::len));
            })
        });
        group.finish();
    }

    fn bench_navigation_layout(c: &mut Criterion) {
        use nativeview_store::{ChangeSet, NodeStore};
        use nativeview_tables::tables::{
            AlignItems, Display, FlexDirection, Overflow, TextContent, Visual,
            core_realization_order,
        };

        let mut store = NodeStore::new();
        store.set_realization_order(core_realization_order());
        let mut changes = ChangeSet::default();
        let (sidebar, inspector) = {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Column);
            let topbar = tx.create();
            tx.edit::<Layout>(topbar).height(Length::points(52.0)).flex_shrink(0.0);
            let body = tx.create();
            tx.edit::<Layout>(body).flex_direction(FlexDirection::Row).flex_grow(1.0);
            let sidebar = tx.create();
            tx.edit::<Layout>(sidebar)
                .flex_direction(FlexDirection::Column)
                .width(Length::points(240.0))
                .flex_shrink(0.0);
            let nav_kids: Vec<NodeId> = (0..32)
                .map(|i| {
                    let r = tx.create();
                    tx.edit::<Layout>(r).height(Length::points(34.0)).align_items(AlignItems::Center);
                    tx.edit::<TextContent>(r).text(&format!("Route {i}"));
                    r
                })
                .collect();
            tx.set_children(sidebar, &nav_kids);
            let main = tx.create();
            tx.edit::<Layout>(main).flex_direction(FlexDirection::Column).flex_grow(1.0).min_width(Length::points(0.0));
            tx.edit::<Visual>(main).overflow_y(Overflow::Scroll);
            let rows: Vec<NodeId> = (0..64)
                .map(|i| {
                    let r = tx.create();
                    tx.edit::<Layout>(r).height(Length::points(48.0)).flex_shrink(0.0);
                    tx.edit::<TextContent>(r).text(&format!("Card {i}"));
                    r
                })
                .collect();
            tx.set_children(main, &rows);
            let inspector = tx.create();
            tx.edit::<Layout>(inspector).width(Length::points(280.0)).flex_shrink(0.0);
            tx.set_children(body, &[sidebar, main, inspector]);
            tx.set_children(NodeId::ROOT, &[topbar, body]);
            tx.commit_into(&mut changes);
            (sidebar, inspector)
        };
        let mut layout = TaffyStoreLayout::new();
        layout.sync_changes(&store, &changes);
        assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

        let mut step = 0usize;
        let mut group = c.benchmark_group("navigation_layout");
        group.bench_function("sidebar_and_inspector_toggle", |b| {
            b.iter(|| {
                step += 1;
                {
                    let mut tx = store.tx();
                    tx.edit::<Layout>(sidebar)
                        .width(Length::points(if step % 2 == 0 { 64.0 } else { 240.0 }));
                    tx.edit::<Layout>(inspector)
                        .display(if step % 4 == 0 { Display::None } else { Display::Flex });
                    tx.commit_into(&mut changes);
                }
                layout.sync_changes(&store, &changes);
                assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
                black_box(layout.changed_rects().map_or(0, <[NodeId]>::len));
            })
        });
        group.finish();
    }

    criterion_group!(benches, bench_flex_mount, bench_flex_layout, bench_navigation_layout);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
