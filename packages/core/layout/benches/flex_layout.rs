//! Criterion benchmark for steady-state dirty 1,001-node 1D flex layout (`SIMPLE_FLEX_1D`).
//!
//! Measures:
//! - `flex_1k/dirty_leaf_size`: single dirty leaf size edit propagating up to root.
//! - `flex_1k/dirty_flex_grow`: single dirty `flex_grow` edit in nested row.
//! - `flex_1k/dirty_full_tree_gap`: root `row_gap` edit re-laying out all 1,001 nodes.
//!
//! Also reports exact `CountingAlloc` heap allocations per dirty pass.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
nativeview_test_support::install_counting_allocator!();

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_engine::Viewport;
    use nativeview_layout::TaffyStoreLayout;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::{
        AlignItems, FlexDirection, JustifyContent, Layout, TextContent, Visual,
        core_realization_order,
    };
    use nativeview_test_support::count_allocs;

    const VP: Viewport = Viewport {
        width: 1280.0,
        height: 800.0,
        scale_factor: 1.0,
    };

    struct FlexTree1k {
        store: NodeStore,
        changes: ChangeSet,
        layout: TaffyStoreLayout,
        target_size_leaf: NodeId,
        target_grow_leaf: NodeId,
        frame: usize,
    }

    impl FlexTree1k {
        fn new() -> Self {
            let mut store = NodeStore::new();
            store.set_realization_order(core_realization_order());
            let mut changes = ChangeSet::default();
            let mut cards = Vec::with_capacity(100);
            let mut target_size_leaf = NodeId::NULL;
            let mut target_grow_leaf = NodeId::NULL;

            {
                let mut tx = store.tx();
                tx.edit::<Layout>(NodeId::ROOT)
                    .flex_direction(FlexDirection::Column)
                    .row_gap(Length::points(4.0))
                    .padding_top(Length::points(8.0))
                    .padding_left(Length::points(12.0))
                    .padding_right(Length::points(12.0));

                for c in 0..100usize {
                    let card = tx.create();
                    tx.edit::<Layout>(card)
                        .flex_direction(FlexDirection::Row)
                        .align_items(AlignItems::Center)
                        .justify_content(JustifyContent::SpaceBetween)
                        .column_gap(Length::points(8.0))
                        .padding_left(Length::points(10.0))
                        .padding_right(Length::points(10.0))
                        .height(Length::points(48.0))
                        .flex_shrink(0.0);
                    tx.edit::<Visual>(card).border_width(1.0);

                    let icon = tx.create();
                    tx.edit::<Layout>(icon)
                        .width(Length::points(24.0))
                        .height(Length::points(24.0))
                        .flex_shrink(0.0);
                    if c == 50 {
                        target_size_leaf = icon;
                    }

                    let body = tx.create();
                    tx.edit::<Layout>(body)
                        .flex_direction(FlexDirection::Column)
                        .flex_grow(1.0)
                        .min_width(Length::points(0.0))
                        .row_gap(Length::points(2.0));

                    let title = tx.create();
                    tx.edit::<TextContent>(title).text("Card title");
                    let subtitle = tx.create();
                    tx.edit::<TextContent>(subtitle).text("Subtitle text");

                    let meta = tx.create();
                    tx.edit::<Layout>(meta)
                        .flex_direction(FlexDirection::Row)
                        .column_gap(Length::points(4.0));
                    let tag_a = tx.create();
                    tx.edit::<Layout>(tag_a)
                        .flex_grow(1.0)
                        .height(Length::points(14.0));
                    if c == 50 {
                        target_grow_leaf = tag_a;
                    }
                    let tag_b = tx.create();
                    tx.edit::<Layout>(tag_b)
                        .flex_grow(1.0)
                        .height(Length::points(14.0));
                    let tag_c = tx.create();
                    tx.edit::<Layout>(tag_c)
                        .width(Length::points(40.0))
                        .height(Length::points(14.0));
                    tx.set_children(meta, &[tag_a, tag_b, tag_c]);
                    tx.set_children(body, &[title, subtitle, meta]);

                    let trailing = tx.create();
                    tx.edit::<Layout>(trailing)
                        .width(Length::points(64.0))
                        .height(Length::points(28.0))
                        .flex_shrink(0.0);

                    tx.set_children(card, &[icon, body, trailing]);
                    cards.push(card);
                }
                tx.set_children(NodeId::ROOT, &cards);
                tx.commit_into(&mut changes);
            }

            let mut layout = TaffyStoreLayout::new();
            layout.sync_changes(&store, &changes);
            assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

            Self {
                store,
                changes,
                layout,
                target_size_leaf,
                target_grow_leaf,
                frame: 0,
            }
        }

        fn dirty_leaf_size(&mut self) {
            self.frame += 1;
            let sz = 20.0 + (self.frame % 13) as f32;
            {
                let mut tx = self.store.tx();
                tx.edit::<Layout>(self.target_size_leaf)
                    .width(Length::points(sz))
                    .height(Length::points(sz));
                tx.commit_into(&mut self.changes);
            }
            self.layout.sync_changes(&self.store, &self.changes);
            assert!(self.layout.compute_layout(&self.store, NodeId::ROOT, VP));
            black_box(self.layout.changed_rects().map_or(0, <[NodeId]>::len));
        }

        fn dirty_flex_grow(&mut self) {
            self.frame += 1;
            let grow = 1.0 + (self.frame % 7) as f32 * 0.5;
            {
                let mut tx = self.store.tx();
                tx.edit::<Layout>(self.target_grow_leaf).flex_grow(grow);
                tx.commit_into(&mut self.changes);
            }
            self.layout.sync_changes(&self.store, &self.changes);
            assert!(self.layout.compute_layout(&self.store, NodeId::ROOT, VP));
            black_box(self.layout.changed_rects().map_or(0, <[NodeId]>::len));
        }

        fn dirty_full_tree_gap(&mut self) {
            self.frame += 1;
            let gap = 2.0 + (self.frame % 11) as f32;
            {
                let mut tx = self.store.tx();
                tx.edit::<Layout>(NodeId::ROOT).row_gap(Length::points(gap));
                tx.commit_into(&mut self.changes);
            }
            self.layout.sync_changes(&self.store, &self.changes);
            assert!(self.layout.compute_layout(&self.store, NodeId::ROOT, VP));
            black_box(self.layout.changed_rects().map_or(0, <[NodeId]>::len));
        }
    }

    fn bench_flex_layout(c: &mut Criterion) {
        let mut tree = FlexTree1k::new();
        for _ in 0..16 {
            tree.dirty_leaf_size();
            tree.dirty_flex_grow();
            tree.dirty_full_tree_gap();
        }

        let (_, leaf_allocs) = count_allocs(|| {
            for _ in 0..100 {
                tree.dirty_leaf_size();
            }
        });
        let (_, full_allocs) = count_allocs(|| {
            for _ in 0..32 {
                tree.dirty_full_tree_gap();
            }
        });
        eprintln!(
            "flex_1k/dirty_leaf_size: {:.2} allocs/frame | flex_1k/dirty_full_tree_gap: {:.2} allocs/frame",
            leaf_allocs as f64 / 100.0,
            full_allocs as f64 / 32.0
        );
        assert_eq!(leaf_allocs, 0);
        assert_eq!(full_allocs, 0);

        let mut group = c.benchmark_group("flex_1k");
        group.bench_function("dirty_leaf_size", |b| b.iter(|| tree.dirty_leaf_size()));
        group.bench_function("dirty_flex_grow", |b| b.iter(|| tree.dirty_flex_grow()));
        group.bench_function("dirty_full_tree_gap", |b| {
            b.iter(|| tree.dirty_full_tree_gap())
        });
        group.finish();
    }

    criterion_group!(benches, bench_flex_layout);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    nativeview_test_support::assert_counts_only_this_thread();
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
