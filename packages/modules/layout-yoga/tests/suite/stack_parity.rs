//! Notes beside a text ([`AnchorPlacement::Stack`]) stand in the same places with both layout engines.

use nativeview_engine::Viewport;
use nativeview_layout::{StoreLayoutEngine, TaffyStoreLayout};
use nativeview_layout_yoga::YogaLayoutEngine;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{AnchorPlacement, Display, FlexDirection, Layout, Position, Responsive};

use crate::rect_parity::assert_rect_parity;
use crate::require::require_yoga_or_skip;

#[test]
fn notes_stand_in_the_same_places() {
    if !require_yoga_or_skip() {
        return;
    }
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Row);
    let (text, column) = (tx.create(), tx.create());
    tx.edit::<Layout>(text).width(Length::points(200.0));
    tx.edit::<Layout>(column).width(Length::points(100.0));
    let blocks = [60.0, 20.0, 90.0, 50.0].map(|height| {
        let block = tx.create();
        tx.edit::<Layout>(block).height(Length::points(height)).flex_shrink(0.0);
        block
    });
    for (block, name) in blocks.into_iter().zip(["a", "b", "c", "hidden"]) {
        tx.edit::<Responsive>(block).anchor_name(name);
    }
    tx.edit::<Layout>(blocks[3]).display(Display::None);
    // Level with its block, pushed down, without an anchor, with a hidden one, and level with words further down in a block.
    let notes = [("a", 70.0, 0.0), ("b", 10.0, 0.0), ("gone", 15.0, 0.0), ("hidden", 5.0, 0.0), ("c", 30.0, 40.0)].map(|(anchor, height, offset)| {
        let note = tx.create();
        tx.edit::<Layout>(note).position(Position::Absolute).width(Length::points(100.0)).height(Length::points(height));
        tx.edit::<Responsive>(note).anchor_target(anchor).anchor_placement(AnchorPlacement::Stack).anchor_offset_px(offset);
        note
    });
    tx.set_children(text, &blocks);
    tx.set_children(column, &notes);
    tx.set_children(NodeId::ROOT, &[text, column]);
    tx.commit_into(&mut changes);

    let viewport = Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 };
    let (mut taffy, mut yoga) = (TaffyStoreLayout::new(), YogaLayoutEngine::new().expect("yoga"));
    taffy.sync_changes(&store, &changes);
    yoga.sync_changes(&store, &changes);
    assert!(taffy.compute_layout(&store, NodeId::ROOT, viewport));
    assert!(yoga.compute_layout(&store, NodeId::ROOT, viewport));
    let tops = notes.map(|note| taffy.layout_of(note).expect("taffy").y);
    assert_eq!(tops, [0.0, 70.0, 80.0, 95.0, 120.0]);
    for note in notes {
        let (taffy, yoga) = (taffy.layout_of(note).expect("taffy"), yoga.layout_of(note).expect("yoga"));
        assert_rect_parity("stack", note, taffy, yoga);
    }
}
