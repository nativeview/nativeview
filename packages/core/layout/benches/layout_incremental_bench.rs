//! Criterion `layout_incremental`: focused benchmarks for Tier 0+1 Slice 1:
//! - `boundary_1k/contained_leaf_edit`: editing one leaf inside a `ContainerType::Size` card of a
//!   1,001-node tree (relayout containment boundary fast-path).
//! - `boundary_1k/uncontained_leaf_edit`: the identical 1,001-node tree without `ContainerType::Size`.
//! - `inherit_1k/localized_branch_typo`: `Typography` edit on one 10-node branch of a 1,001-node
//!   tree (subtree-scoped `propagate_inheritance`).
//! - `inherit_1k/root_typo_full_walk`: `Typography` edit on `NodeId::ROOT` (full walk baseline).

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
        ContainerType, FlexDirection, Layout, TextContent, Typography, core_realization_order,
    };
    use nativeview_test_support::count_allocs;

    const VIEWPORT: Viewport = Viewport {
        width: 1280.0,
        height: 800.0,
        scale_factor: 1.0,
    };

    struct CardTree {
        store: NodeStore,
        changes: ChangeSet,
        layout: TaffyStoreLayout,
        cards: Vec<NodeId>,
        target_leaf: NodeId,
        frame: usize,
    }

    impl CardTree {
        fn new(contained: bool) -> Self {
            let mut store = NodeStore::new();
            store.set_realization_order(core_realization_order());
            let mut changes = ChangeSet::default();
            let mut cards = Vec::with_capacity(100);
            let mut target_leaf = NodeId::NULL;
            {
                let mut tx = store.tx();
                tx.edit::<Layout>(NodeId::ROOT)
                    .flex_direction(FlexDirection::Column);
                for c in 0..100usize {
                    let card = tx.create();
                    let l = tx
                        .edit::<Layout>(card)
                        .width(Length::points(300.0))
                        .height(Length::points(64.0))
                        .flex_shrink(0.0);
                    if contained {
                        l.container_type(ContainerType::Size);
                    }
                    let mut kids = Vec::with_capacity(9);
                    for k in 0..8 {
                        let leaf = tx.create();
                        tx.edit::<Layout>(leaf)
                            .width(Length::points(30.0))
                            .height(Length::points(16.0));
                        if c == 50 && k == 0 {
                            target_leaf = leaf;
                        }
                        kids.push(leaf);
                    }
                    let txt = tx.create();
                    tx.edit::<TextContent>(txt).text("Card title");
                    kids.push(txt);
                    tx.set_children(card, &kids);
                    cards.push(card);
                }
                tx.set_children(NodeId::ROOT, &cards);
                tx.commit_into(&mut changes);
            }
            let mut layout = TaffyStoreLayout::new();
            layout.sync_changes(&store, &changes);
            layout.compute_layout(&store, NodeId::ROOT, VIEWPORT);
            Self {
                store,
                changes,
                layout,
                cards,
                target_leaf,
                frame: 0,
            }
        }

        fn edit_leaf(&mut self) {
            self.frame += 1;
            let h = 16.0 + (self.frame % 16) as f32;
            {
                let mut tx = self.store.tx();
                tx.edit::<Layout>(self.target_leaf)
                    .height(Length::points(h));
                tx.commit_into(&mut self.changes);
            }
            self.layout.sync_changes(&self.store, &self.changes);
            assert!(self.layout.compute_layout(&self.store, NodeId::ROOT, VIEWPORT));
            black_box(self.layout.changed_rects().map_or(0, <[NodeId]>::len));
        }

        fn edit_typo(&mut self, target: NodeId) {
            self.frame += 1;
            let size = 14.0 + (self.frame % 12) as f32;
            {
                let mut tx = self.store.tx();
                tx.edit::<Typography>(target).font_size(size);
                tx.commit_into(&mut self.changes);
            }
            self.layout.sync_changes(&self.store, &self.changes);
            assert!(self.layout.compute_layout(&self.store, NodeId::ROOT, VIEWPORT));
            black_box(self.layout.changed_rects().map_or(0, <[NodeId]>::len));
        }
    }

    fn bench_incremental(c: &mut Criterion) {
        let mut contained = CardTree::new(true);
        let mut uncontained = CardTree::new(false);
        for _ in 0..8 {
            contained.edit_leaf();
            uncontained.edit_leaf();
        }
        assert!(contained.layout.boundary_pass_count() >= 8);
        assert_eq!(uncontained.layout.boundary_pass_count(), 0);

        let mut bgroup = c.benchmark_group("boundary_1k");
        let (_, c_allocs) = count_allocs(|| {
            for _ in 0..100 {
                contained.edit_leaf();
            }
        });
        eprintln!(
            "boundary_1k/contained_leaf_edit: {:.2} heap allocs/frame",
            c_allocs as f64 / 100.0
        );
        bgroup.bench_function("contained_leaf_edit", |b| b.iter(|| contained.edit_leaf()));
        bgroup.bench_function("uncontained_leaf_edit", |b| b.iter(|| uncontained.edit_leaf()));
        bgroup.finish();

        let mut inherit_local = CardTree::new(true);
        let mut inherit_root = CardTree::new(true);
        let card50 = inherit_local.cards[50];
        for _ in 0..8 {
            inherit_local.edit_typo(card50);
            inherit_root.edit_typo(NodeId::ROOT);
        }
        assert_eq!(inherit_local.layout.full_inherit_walk_count(), 1);
        let mut igroup = c.benchmark_group("inherit_1k");
        igroup.bench_function("localized_branch_typo", |b| {
            b.iter(|| inherit_local.edit_typo(card50))
        });
        igroup.bench_function("root_typo_full_walk", |b| {
            b.iter(|| inherit_root.edit_typo(NodeId::ROOT))
        });
        igroup.finish();
    }

    criterion_group!(benches, bench_incremental);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    nativeview_test_support::assert_counts_only_this_thread();
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
