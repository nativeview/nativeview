//! Shared builders for the CSS `@container` query tests, zero-alloc guard, and Criterion bench.

#![allow(dead_code)]

use nativeview_engine::{LayoutRect, Viewport};
use nativeview_layout::TaffyStoreLayout;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch, Transaction};
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{
    ContainerType, FlexDirection, Layout, Responsive, TextContent, Typography,
};
use nativeview_tables::tables::core_realization_order;
use nativeview_tables::StylePatchExt;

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
pub fn width_rules(rules: &[(ContainerQuery, f32)]) -> Option<StyleRules> {
    Some(StyleRules::new(
        rules
            .iter()
            .map(|&(q, w)| StyleRule::new(RulePredicate::container(q), RowPatch::new().width_px(w)))
            .collect::<Vec<_>>(),
    ))
}

/// `@media` rules on `Responsive::style_rules`.
pub fn media_rules(rules: Vec<(MediaQuery, RowPatch)>) -> Option<StyleRules> {
    Some(StyleRules::new(
        rules
            .into_iter()
            .map(|(query, patch)| StyleRule::new(RulePredicate::media(query), patch))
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
    tx.edit::<Responsive>(id).style_rules(width_rules(rules).as_ref());
    id
}

/// What the leaves of a [`build_card_grid`] fixture carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leaves {
    /// `@container` rules switching width 40 <-> 120 at the 480px breakpoint (real work).
    Flipping,
    /// `@container` rules on both sides of 480px setting the base width again: identical layout
    /// work to [`Leaves::Unqueried`], so any difference is pure query machinery.
    Identical,
    /// No `Responsive` row.
    Unqueried,
    /// Text whose `@container` rules switch font size 14 <-> 22 at 480px.
    Typography,
    /// The same text without rules.
    PlainText,
}

/// Card grid: `cards` cards (each `100%` of a `50%`-wide column, `inline-size` containers when
/// `containers`), each holding `per_card` leaves of kind `leaves`.
pub struct CardGrid {
    pub column: NodeId,
    pub cards: Vec<NodeId>,
    pub leaves: Vec<NodeId>,
}

fn grid_leaf(tx: &mut Transaction<'_>, leaves: Leaves) -> NodeId {
    let wide = ContainerQuery::min_width(480);
    let narrow = ContainerQuery::max_width(479);
    match leaves {
        Leaves::Flipping => querying_leaf(tx, &[(narrow, 40.0), (wide, 120.0)]),
        Leaves::Identical => querying_leaf(tx, &[(narrow, 10.0), (wide, 10.0)]),
        Leaves::Unqueried => {
            let id = tx.create();
            tx.edit::<Layout>(id)
                .width(Length::points(10.0))
                .height(Length::points(10.0));
            id
        }
        Leaves::Typography | Leaves::PlainText => {
            let id = tx.create();
            tx.edit::<TextContent>(id).text("container typography");
            tx.edit::<Typography>(id).font_size(14.0);
            if leaves == Leaves::Typography {
                tx.edit::<Responsive>(id).style_rules(Some(&StyleRules::new(vec![
                    StyleRule::new(RulePredicate::container(wide), RowPatch::new().font_size(22.0)),
                ])));
            }
            id
        }
    }
}

pub fn build_card_grid(
    h: &mut Harness,
    cards: usize,
    per_card: usize,
    containers: bool,
    leaves: Leaves,
) -> CardGrid {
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
        let ct = if containers {
            ContainerType::InlineSize
        } else {
            ContainerType::Normal
        };
        for _ in 0..cards {
            let card = container(tx, ct, Length::percent(100.0));
            let mut kids = Vec::with_capacity(per_card);
            for _ in 0..per_card {
                let leaf = grid_leaf(tx, leaves);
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

/// Resizes `grid`'s column through the store (a SplitPane drag): the viewport stays fixed.
pub fn resize_column(h: &mut Harness, grid: &CardGrid, width_px: f32) {
    h.commit(|tx| {
        tx.edit::<Layout>(grid.column).width(Length::points(width_px));
    });
}
