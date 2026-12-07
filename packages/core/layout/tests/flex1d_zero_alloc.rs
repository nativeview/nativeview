//! Hard zero-allocation guard (`CountingAlloc`) for `SIMPLE_FLEX_1D` dirty layout passes on a
//! realistic 1,000+ node multi-level flex UI tree.
//!
//! Verifies that steady-state dirty layout passes (leaf size edits, `flex_grow` edits, text
//! content edits, full-tree container gap edits, and `capture_box_edges = true` passes) perform
//! strictly **0 heap allocations per dirty frame** (down from ~241+ Taffy per-pass scratch allocs).

nativeview_test_support::install_counting_allocator!();

use nativeview_engine::Viewport;
use nativeview_layout::TaffyStoreLayout;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    AlignItems, FlexDirection, JustifyContent, Layout, TextContent, Visual, core_realization_order,
};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

const VP: Viewport = Viewport {
    width: 1280.0,
    height: 800.0,
    scale_factor: 1.0,
};

struct FlexUi1k {
    store: NodeStore,
    changes: ChangeSet,
    layout: TaffyStoreLayout,
    cards: Vec<NodeId>,
    size_leaves: Vec<NodeId>,
    grow_leaves: Vec<NodeId>,
    text_leaves: Vec<NodeId>,
}

impl FlexUi1k {
    fn new() -> Self {
        let mut store = NodeStore::new();
        store.set_realization_order(core_realization_order());
        let mut changes = ChangeSet::default();
        let mut cards = Vec::with_capacity(100);
        let mut size_leaves = Vec::with_capacity(100);
        let mut grow_leaves = Vec::with_capacity(100);
        let mut text_leaves = Vec::with_capacity(100);

        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .flex_direction(FlexDirection::Column)
                .row_gap(Length::points(4.0))
                .padding_top(Length::points(8.0))
                .padding_left(Length::points(12.0))
                .padding_right(Length::points(12.0));

            // 100 cards * 10 nodes/card + 1 root = 1,001 nodes across 201 flex containers.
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
                size_leaves.push(icon);

                let body = tx.create();
                tx.edit::<Layout>(body)
                    .flex_direction(FlexDirection::Column)
                    .flex_grow(1.0)
                    .min_width(Length::points(0.0))
                    .row_gap(Length::points(2.0));

                let title = tx.create();
                tx.edit::<TextContent>(title).text("Card title");
                text_leaves.push(title);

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
                grow_leaves.push(tag_a);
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
                    .width(Length::points(56.0 + (c % 5) as f32 * 4.0))
                    .height(Length::points(28.0))
                    .flex_shrink(0.0);

                tx.set_children(card, &[icon, body, trailing]);
                cards.push(card);
            }
            tx.set_children(NodeId::ROOT, &cards);
            tx.commit_into(&mut changes);
        }

        let live = (0..store.capacity())
            .filter(|&i| store.id_at(i).is_some())
            .count();
        assert_eq!(live, 1_001);

        let mut layout = TaffyStoreLayout::new();
        layout.sync_changes(&store, &changes);
        assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

        Self {
            store,
            changes,
            layout,
            cards,
            size_leaves,
            grow_leaves,
            text_leaves,
        }
    }

    fn edit_leaf_size(&mut self, frame: usize) {
        let len = self.size_leaves.len();
        let leaf = self.size_leaves[frame % len];
        // Initial width/height is 24.0; values 25.0..=37.0 never collide with 24.0,
        // and stepping by `(frame / len)` guarantees every visit to the same leaf changes.
        let sz = 25.0 + ((frame / len) % 13) as f32;
        {
            let mut tx = self.store.tx();
            tx.edit::<Layout>(leaf)
                .width(Length::points(sz))
                .height(Length::points(sz));
            tx.commit_into(&mut self.changes);
        }
        self.layout.sync_changes(&self.store, &self.changes);
        assert!(self.layout.compute_layout(&self.store, NodeId::ROOT, VP));
    }

    fn edit_flex_grow(&mut self, frame: usize) {
        let len = self.grow_leaves.len();
        let leaf = self.grow_leaves[frame % len];
        // Initial flex_grow is 1.0; values 1.5..=4.5 never collide with 1.0.
        let grow = 1.5 + ((frame / len) % 7) as f32 * 0.5;
        {
            let mut tx = self.store.tx();
            tx.edit::<Layout>(leaf).flex_grow(grow);
            tx.commit_into(&mut self.changes);
        }
        self.layout.sync_changes(&self.store, &self.changes);
        assert!(self.layout.compute_layout(&self.store, NodeId::ROOT, VP));
    }

    fn edit_text(&mut self, frame: usize) {
        const LABELS: [&str; 4] = [
            "Alpha title",
            "Beta longer title",
            "Gamma",
            "Delta card heading",
        ];
        let len = self.text_leaves.len();
        let leaf = self.text_leaves[frame % len];
        let text = LABELS[(frame / len) % LABELS.len()];
        {
            let mut tx = self.store.tx();
            tx.edit::<TextContent>(leaf).text(text);
            tx.commit_into(&mut self.changes);
        }
        self.layout.sync_changes(&self.store, &self.changes);
        assert!(self.layout.compute_layout(&self.store, NodeId::ROOT, VP));
    }

    fn edit_full_tree_root_gap(&mut self, frame: usize) {
        // Initial row_gap is 4.0; values 5.0..=15.0 never collide with 4.0.
        let gap = 5.0 + (frame % 11) as f32;
        {
            let mut tx = self.store.tx();
            tx.edit::<Layout>(NodeId::ROOT).row_gap(Length::points(gap));
            tx.commit_into(&mut self.changes);
        }
        self.layout.sync_changes(&self.store, &self.changes);
        assert!(self.layout.compute_layout(&self.store, NodeId::ROOT, VP));
    }
}

#[test]
fn counting_alloc_probe_fires_on_this_thread_only() {
    assert_counts_only_this_thread();
}

#[test]
fn dirty_1k_flex_layout_is_strictly_zero_alloc_in_steady_state() {
    let mut ui = FlexUi1k::new();

    // Warm store arenas, change-set vectors, changed_rects, and FlexScratch across all edit lanes.
    for f in 0..200 {
        ui.edit_leaf_size(f);
        ui.edit_flex_grow(f);
        ui.edit_text(f);
    }
    for f in 0..8 {
        ui.edit_full_tree_root_gap(f);
    }

    // 1. Dirty leaf size edits (uncontained -> invalidates up to root): 0 heap allocs.
    let before = ui.layout.layout_of(ui.size_leaves[0]).expect("laid out");
    let (_, size_allocs) = count_allocs(|| {
        for f in 200..300 {
            ui.edit_leaf_size(f);
        }
    });
    assert_eq!(
        size_allocs, 0,
        "100 dirty leaf-size frames allocated {size_allocs} times (expected 0)"
    );
    assert_ne!(
        ui.layout.layout_of(ui.size_leaves[0]),
        Some(before),
        "leaf-size edit must actually change layout"
    );

    // 2. Dirty flex_grow edits: 0 heap allocs.
    let (_, grow_allocs) = count_allocs(|| {
        for f in 200..300 {
            ui.edit_flex_grow(f);
        }
    });
    assert_eq!(
        grow_allocs, 0,
        "100 dirty flex_grow frames allocated {grow_allocs} times (expected 0)"
    );

    // 3. Dirty text content edits (sync + compute_layout only — text arena append is excluded).
    let mut text_layout_allocs = 0usize;
    for f in 200..300 {
        const LABELS: [&str; 4] = [
            "Alpha title",
            "Beta longer title",
            "Gamma",
            "Delta card heading",
        ];
        let len = ui.text_leaves.len();
        let leaf = ui.text_leaves[f % len];
        let text = LABELS[(f / len) % LABELS.len()];
        {
            let mut tx = ui.store.tx();
            tx.edit::<TextContent>(leaf).text(text);
            tx.commit_into(&mut ui.changes);
        }
        let (_, n) = count_allocs(|| {
            ui.layout.sync_changes(&ui.store, &ui.changes);
            assert!(ui.layout.compute_layout(&ui.store, NodeId::ROOT, VP));
        });
        text_layout_allocs += n;
    }
    assert_eq!(
        text_layout_allocs, 0,
        "100 dirty text-edit layout passes allocated {text_layout_allocs} times (expected 0)"
    );

    // 4. Full-tree dirty relayout across all 1,001 nodes (201 flex containers): 0 heap allocs.
    let (_, full_allocs) = count_allocs(|| {
        for f in 8..40 {
            ui.edit_full_tree_root_gap(f);
        }
    });
    assert_eq!(
        full_allocs, 0,
        "32 full-tree 1k-node dirty relayout passes allocated {full_allocs} times (expected 0)"
    );

    // 5. Dirty pass with `capture_box_edges = true` also stays strictly 0 heap allocs after warm-up.
    ui.layout.set_capture_box_edges(true);
    ui.edit_leaf_size(300);
    let (_, edges_allocs) = count_allocs(|| {
        for f in 301..330 {
            ui.edit_leaf_size(f);
        }
    });
    assert_eq!(
        edges_allocs, 0,
        "dirty frames with capture_box_edges=true allocated {edges_allocs} times (expected 0)"
    );
    assert!(ui.layout.box_edges_of(ui.cards[0]).is_some());
}
