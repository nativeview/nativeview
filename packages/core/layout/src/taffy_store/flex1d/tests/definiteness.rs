//! Minimized Taffy 0.17.0 definiteness regressions found by the seeded differential fuzzers
//! (`pure_flex1d` seeds 13 and 302, `mixed_fallback` seed 19).
//!
//! Taffy 0.17.0 treats a container's content-based cross height as indefinite: item percentages
//! resolve against it only where it is definite, while a stretched item's cross `max-size` still
//! resolves against the container's inner size (`determine_used_cross_size`).

use std::sync::Arc;

use nativeview_engine::{LayoutRect, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Transaction};
use nativeview_tables::tables::{
    AlignItems, AlignSelf, FlexDirection, Layout, core_realization_order,
};

use crate::{TaffyStoreLayout, TextMeasurer};

use super::{WrappingTextMeasurer, assert_parity};

/// Root row (`align-items: flex-start`) holding one row container whose height is content-based
/// (a fixed `100px` sibling), so the container's cross size is known but indefinite. `probe`
/// styles the item under test.
fn content_sized_row(
    probe: impl FnOnce(&mut Transaction<'_>, NodeId),
) -> (NodeStore, ChangeSet, NodeId) {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT)
        .flex_direction(FlexDirection::Row)
        .align_items(AlignItems::FlexStart);
    let container = tx.create();
    tx.edit::<Layout>(container)
        .flex_direction(FlexDirection::Row);
    let sibling = tx.create();
    tx.edit::<Layout>(sibling)
        .width(Length::points(20.0))
        .height(Length::points(100.0));
    let item = tx.create();
    tx.edit::<Layout>(item).width(Length::points(30.0));
    probe(&mut tx, item);
    tx.set_children(container, &[sibling, item]);
    tx.set_children(NodeId::ROOT, &[container]);
    tx.commit_into(&mut changes);
    (store, changes, item)
}

fn layout_parity(store: &NodeStore, changes: &ChangeSet, label: &str) -> TaffyStoreLayout {
    let measurer: Arc<dyn TextMeasurer> = Arc::new(WrappingTextMeasurer);
    let vp = Viewport {
        width: 400.0,
        height: 300.0,
        scale_factor: 1.0,
    };
    assert_parity(store, changes, vp, true, true, Arc::clone(&measurer), label);
    let mut fast = TaffyStoreLayout::new();
    fast.set_text_measurer(measurer);
    fast.sync_changes(store, changes);
    assert!(fast.compute_layout(store, NodeId::ROOT, vp));
    fast
}

#[test]
fn percent_min_height_ignores_a_content_based_cross_size() {
    let (store, changes, item) = content_sized_row(|tx, item| {
        tx.edit::<Layout>(item)
            .align_self(AlignSelf::FlexStart)
            .min_height(Length::percent(50.0));
    });
    let fast = layout_parity(&store, &changes, "percent min-height in content-sized row");
    assert_eq!(
        fast.layout_of(item),
        Some(LayoutRect {
            x: 20.0,
            y: 0.0,
            width: 30.0,
            height: 0.0,
        }),
        "50% of an indefinite height must not resolve"
    );
}

#[test]
fn stretched_item_percent_max_height_resolves_against_the_container() {
    let (store, changes, item) = content_sized_row(|tx, item| {
        tx.edit::<Layout>(item)
            .align_self(AlignSelf::Stretch)
            .max_height(Length::percent(50.0));
    });
    let fast = layout_parity(&store, &changes, "stretched percent max-height");
    assert_eq!(
        fast.layout_of(item),
        Some(LayoutRect {
            x: 20.0,
            y: 0.0,
            width: 30.0,
            height: 50.0,
        }),
        "the stretch to the 100px line clamps to 50% of the container's inner height"
    );
}
