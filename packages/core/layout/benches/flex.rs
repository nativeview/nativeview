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

    criterion_group!(benches, bench_flex_mount, bench_flex_layout);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
