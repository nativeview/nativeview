//! Shared 1D flex UI fixture used by `tests/suite/zero_alloc/flex1d.rs`
//! and `benches/flex.rs`.
//!
//! Topology: `NodeId::ROOT` (Column) → cards (Row) → `[icon, body (Column), trailing]`,
//! where `body` → `[title (AlignSelf::FlexStart text), subtitle (text), meta (Row)]`, and
//! `meta` → `[tag_a (flex_grow: 1), tag_b (flex_grow: 1), tag_c (fixed)]`.
//! The default 100 cards give 1,001 live nodes across 301 flex containers.

use nativeview_engine::Viewport;
use nativeview_layout::TaffyStoreLayout;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    AlignItems, AlignSelf, FlexDirection, JustifyContent, Layout, TextContent, Visual,
    core_realization_order,
};

pub const VP: Viewport = Viewport {
    width: 1280.0,
    height: 800.0,
    scale_factor: 1.0,
};

pub const CARD_COUNT: usize = 100;
pub const TOTAL_NODES: usize = 1 + CARD_COUNT * 10;

#[allow(dead_code)]
pub const TEXT_LABELS: [&str; 4] = [
    "Alpha title",
    "Beta longer title",
    "Gamma",
    "Delta card heading",
];

#[allow(dead_code)]
pub struct FlexUi {
    pub store: NodeStore,
    pub changes: ChangeSet,
    pub layout: TaffyStoreLayout,
    pub cards: Vec<NodeId>,
    pub size_leaves: Vec<NodeId>,
    pub grow_leaves: Vec<NodeId>,
    pub text_leaves: Vec<NodeId>,
}

impl FlexUi {
    pub fn new() -> Self {
        Self::with_cards(CARD_COUNT)
    }

    pub fn with_cards(count: usize) -> Self {
        let mut store = NodeStore::new();
        store.set_realization_order(core_realization_order());
        let mut changes = ChangeSet::default();
        let mut cards = Vec::with_capacity(count);
        let mut size_leaves = Vec::with_capacity(count);
        let mut grow_leaves = Vec::with_capacity(count);
        let mut text_leaves = Vec::with_capacity(count);

        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .flex_direction(FlexDirection::Column)
                .row_gap(Length::points(4.0))
                .padding_top(Length::points(8.0))
                .padding_left(Length::points(12.0))
                .padding_right(Length::points(12.0));

            for c in 0..count {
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
                tx.edit::<Layout>(title).align_self(AlignSelf::FlexStart);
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
        assert_eq!(live, 1 + count * 10);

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

    /// Mutates one leaf's width & height (`25.0..=37.0`, never colliding with initial `24.0`).
    #[allow(dead_code)]
    pub fn edit_leaf_size(&mut self, frame: usize) {
        let len = self.size_leaves.len();
        let leaf = self.size_leaves[frame % len];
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

    /// Mutates one nested leaf's `flex_grow` (`1.5..=4.5`, never colliding with initial `1.0`).
    #[allow(dead_code)]
    pub fn edit_flex_grow(&mut self, frame: usize) {
        let len = self.grow_leaves.len();
        let leaf = self.grow_leaves[frame % len];
        let grow = 1.5 + ((frame / len) % 7) as f32 * 0.5;
        {
            let mut tx = self.store.tx();
            tx.edit::<Layout>(leaf).flex_grow(grow);
            tx.commit_into(&mut self.changes);
        }
        self.layout.sync_changes(&self.store, &self.changes);
        assert!(self.layout.compute_layout(&self.store, NodeId::ROOT, VP));
    }

    /// Mutates one `AlignSelf::FlexStart` text leaf's content so its laid-out width changes.
    #[allow(dead_code)]
    pub fn edit_text(&mut self, frame: usize) {
        let len = self.text_leaves.len();
        let leaf = self.text_leaves[frame % len];
        let text = TEXT_LABELS[(frame / len) % TEXT_LABELS.len()];
        {
            let mut tx = self.store.tx();
            tx.edit::<TextContent>(leaf).text(text);
            tx.commit_into(&mut self.changes);
        }
        self.layout.sync_changes(&self.store, &self.changes);
        assert!(self.layout.compute_layout(&self.store, NodeId::ROOT, VP));
    }

    /// Varies `NodeId::ROOT.padding_left` & `padding_right` (`14.0..=54.0` in 4pt steps), changing
    /// both edges and root inner width so all 301 flex containers miss `CacheTree` and all 1,000
    /// non-root nodes re-layout and move.
    #[allow(dead_code)]
    pub fn edit_full_tree_width(&mut self, frame: usize) {
        let pad = 14.0 + (frame % 11) as f32 * 4.0;
        {
            let mut tx = self.store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .padding_left(Length::points(pad))
                .padding_right(Length::points(pad));
            tx.commit_into(&mut self.changes);
        }
        self.layout.sync_changes(&self.store, &self.changes);
        assert!(self.layout.compute_layout(&self.store, NodeId::ROOT, VP));
    }
}
