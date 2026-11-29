//! Shared builders for the CSS `@container` query tests, zero-alloc guard, and Criterion bench.

#![allow(dead_code)]

use nve_engine::{LayoutRect, Viewport};
use nve_layout::TaffyStoreLayout;
use nve_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch, Transaction};
use nve_tables::container::{ContainerQuery, ContainerRule, ContainerRules};
use nve_tables::media::{MediaQuery, ResponsiveRule};
use nve_tables::tables::{ContainerType, FlexDirection, Layout, Responsive, ResponsiveRules};
use nve_tables::tables::core_realization_order;
use nve_tables::StylePatchExt;

pub const VIEWPORT: Viewport = Viewport {
    width: 1000.0,
    height: 800.0,
    scale_factor: 1.0,
};

/// A `NodeStore` + `TaffyStoreLayout` pair driven commit by commit.
pub struct Harness {
    pub store: NodeStore,
    pub changes: ChangeSet,
    pub layout: TaffyStoreLayout,
}

impl Default for Harness {
    fn default() -> Self {
        let mut store = NodeStore::new();
        store.set_realization_order(core_realization_order());
        Self {
            store,
            changes: ChangeSet::default(),
            layout: TaffyStoreLayout::new(),
        }
    }
}

impl Harness {
    /// Runs `f` in one transaction, syncs the engine, and runs a layout pass at `VIEWPORT`.
    pub fn commit<R>(&mut self, f: impl FnOnce(&mut Transaction<'_>) -> R) -> R {
        let mut tx = self.store.tx();
        let r = f(&mut tx);
        tx.commit_into(&mut self.changes);
        self.layout.sync_changes(&self.store, &self.changes);
        self.layout.compute_layout(&self.store, NodeId::ROOT, VIEWPORT);
        r
    }

    pub fn relayout(&mut self, viewport: Viewport) -> bool {
        self.layout.compute_layout(&self.store, NodeId::ROOT, viewport)
    }

    pub fn rect(&self, id: NodeId) -> LayoutRect {
        self.layout.layout_of(id).expect("node laid out")
    }

    pub fn width(&self, id: NodeId) -> f32 {
        self.rect(id).width
    }
}

/// `@container` rules setting the querying node's width.
pub fn width_rules(rules: &[(ContainerQuery, f32)]) -> Option<ContainerRules> {
    Some(ContainerRules::new(
        rules
            .iter()
            .map(|&(q, w)| ContainerRule::new(q, RowPatch::new().width_px(w)))
            .collect::<Vec<_>>(),
    ))
}

/// `@media` rules on `Responsive::rules`.
pub fn media_rules(rules: Vec<(MediaQuery, RowPatch)>) -> Option<ResponsiveRules> {
    Some(ResponsiveRules::new(
        rules
            .into_iter()
            .map(|(query, patch)| ResponsiveRule { query, patch })
            .collect::<Vec<_>>(),
    ))
}

/// Creates a fixed-width `container-type: inline-size` column box.
pub fn container(tx: &mut Transaction<'_>, ct: ContainerType, width: Length) -> NodeId {
    let id = tx.create();
    tx.edit::<Layout>(id)
        .container_type(ct)
        .width(width)
        .flex_direction(FlexDirection::Column);
    id
}

/// Creates a leaf whose width follows `rules` (default `10px` wide, `10px` tall).
pub fn querying_leaf(tx: &mut Transaction<'_>, rules: &[(ContainerQuery, f32)]) -> NodeId {
    let id = tx.create();
    tx.edit::<Layout>(id)
        .width(Length::points(10.0))
        .height(Length::points(10.0));
    tx.edit::<Responsive>(id).container_rules(width_rules(rules));
    id
}

/// Responsive card grid: `cards` `inline-size` containers (each `100%` of a `50%`-wide column),
/// each holding `per_card` leaves that switch width at the `480px` breakpoint.
pub struct CardGrid {
    pub column: NodeId,
    pub cards: Vec<NodeId>,
    pub leaves: Vec<NodeId>,
}

pub fn build_card_grid(h: &mut Harness, cards: usize, per_card: usize) -> CardGrid {
    h.commit(|tx| {
        let column = tx.create();
        tx.edit::<Layout>(column)
            .width(Length::percent(50.0))
            .flex_direction(FlexDirection::Column);
        let mut grid = CardGrid {
            column,
            cards: Vec::with_capacity(cards),
            leaves: Vec::with_capacity(cards * per_card),
        };
        for _ in 0..cards {
            let card = container(tx, ContainerType::InlineSize, Length::percent(100.0));
            let mut kids = Vec::with_capacity(per_card);
            for _ in 0..per_card {
                let leaf = querying_leaf(
                    tx,
                    &[
                        (ContainerQuery::max_width(479), 40.0),
                        (ContainerQuery::min_width(480), 120.0),
                    ],
                );
                kids.push(leaf);
                grid.leaves.push(leaf);
            }
            tx.set_children(card, &kids);
            grid.cards.push(card);
        }
        tx.set_children(column, &grid.cards);
        tx.set_children(NodeId::ROOT, &[column]);
        grid
    })
}
