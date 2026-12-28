//! Taffy-vs-Yoga parity tests for clipped (`overflow: hidden | clip`) containers, ensuring
//! Yoga's `YGOverflowScroll` promotion avoids `FitContent` self-clamping while preserving
//! CSS Flexbox §9.2 flex-basis measurement and §4.5 text `min-height: auto`.

use nativeview_engine::Viewport;
use nativeview_layout::{StoreLayoutEngine, TaffyStoreLayout};
use nativeview_layout_yoga::YogaLayoutEngine;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    AlignItems, FlexDirection, Layout, Overflow, TextContent, Typography, Visual,
};

use crate::rect_parity::assert_rect_parity;
use crate::require::require_yoga_or_skip;

fn assert_store_parity(
    label: &str,
    viewport: Viewport,
    store: &NodeStore,
    changes: &ChangeSet,
    nodes: &[NodeId],
) {
    let mut taffy = TaffyStoreLayout::new();
    let mut yoga = YogaLayoutEngine::new().expect("real RN Yoga");
    taffy.sync_changes(store, changes);
    yoga.sync_changes(store, changes);
    assert!(taffy.compute_layout(store, NodeId::ROOT, viewport));
    assert!(yoga.compute_layout(store, NodeId::ROOT, viewport));
    for &id in nodes {
        let tr = taffy.layout_of(id).expect("taffy rect");
        let yr = yoga.layout_of(id).expect("yoga rect");
        assert_rect_parity(label, id, tr, yr);
    }
}

/// (a) Auto-height `overflow: hidden; flex_shrink: 0` column containing a 250px child inside a
/// 100px parent must NOT self-clamp to 100px in Yoga.
#[test]
fn parity_auto_height_overflow_hidden_column_does_not_self_clamp() {
    if !require_yoga_or_skip() {
        return;
    }
    let vp = Viewport { width: 400.0, height: 400.0, scale_factor: 2.0 };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (outer, hidden_col, tall) = {
        let mut tx = store.tx();
        let outer = tx.create();
        tx.edit::<Layout>(outer)
            .width(Length::points(300.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Column);

        let hidden_col = tx.create();
        tx.edit::<Layout>(hidden_col)
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);
        tx.edit::<Visual>(hidden_col)
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden);

        let tall = tx.create();
        tx.edit::<Layout>(tall)
            .height(Length::points(250.0))
            .flex_shrink(0.0);

        tx.set_children(hidden_col, &[tall]);
        tx.set_children(outer, &[hidden_col]);
        tx.set_children(NodeId::ROOT, &[outer]);
        tx.commit_into(&mut changes);
        (outer, hidden_col, tall)
    };
    assert_store_parity(
        "auto_height_overflow_hidden_no_self_clamp",
        vp,
        &store,
        &changes,
        &[NodeId::ROOT, outer, hidden_col, tall],
    );
}

/// (b) Fixed-height `width: auto; overflow: hidden` column inside a 150px `align_items: FlexStart`
/// parent containing a 240px child must NOT self-clamp its cross-axis width to 150px.
#[test]
fn parity_fixed_height_auto_width_overflow_hidden_column_under_flex_start_does_not_clamp() {
    if !require_yoga_or_skip() {
        return;
    }
    let vp = Viewport { width: 400.0, height: 400.0, scale_factor: 2.0 };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (outer, hidden_col, wide) = {
        let mut tx = store.tx();
        let outer = tx.create();
        tx.edit::<Layout>(outer)
            .width(Length::points(150.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column)
            .align_items(AlignItems::FlexStart);

        let hidden_col = tx.create();
        tx.edit::<Layout>(hidden_col)
            .height(Length::points(60.0))
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);
        tx.edit::<Visual>(hidden_col)
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden);

        let wide = tx.create();
        tx.edit::<Layout>(wide)
            .width(Length::points(240.0))
            .height(Length::points(20.0))
            .flex_shrink(0.0);

        tx.set_children(hidden_col, &[wide]);
        tx.set_children(outer, &[hidden_col]);
        tx.set_children(NodeId::ROOT, &[outer]);
        tx.commit_into(&mut changes);
        (outer, hidden_col, wide)
    };
    assert_store_parity(
        "fixed_height_auto_width_flex_start_no_clamp",
        vp,
        &store,
        &changes,
        &[NodeId::ROOT, outer, hidden_col, wide],
    );
}

/// (c) Both `flex_shrink: 0.0` (Disclosure/Accordion `ClipUncover`) and default `flex_shrink: 1.0`
/// text-bearing visible children inside a `height: 0px` `overflow: hidden` column preserve full
/// CSS Flexbox §4.5 / §9.2 intrinsic height.
#[test]
fn parity_clipped_column_preserves_css_auto_min_height_for_shrink_0_and_1() {
    if !require_yoga_or_skip() {
        return;
    }
    let vp = Viewport { width: 400.0, height: 400.0, scale_factor: 2.0 };
    for (label, child_shrink) in [
        ("clipped_column_zero_height_shrink_0", 0.0f32),
        ("clipped_column_zero_height_shrink_1", 1.0f32),
    ] {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (clip_box, content, body_text) = {
            let mut tx = store.tx();
            let clip_box = tx.create();
            tx.edit::<Layout>(clip_box)
                .width(Length::points(300.0))
                .height(Length::points(0.0))
                .flex_direction(FlexDirection::Column)
                .flex_shrink(0.0);
            tx.edit::<Visual>(clip_box)
                .overflow_x(Overflow::Hidden)
                .overflow_y(Overflow::Hidden);

            let content = tx.create();
            tx.edit::<Layout>(content)
                .flex_direction(FlexDirection::Column)
                .flex_shrink(child_shrink)
                .padding_top(Length::points(8.0))
                .padding_bottom(Length::points(8.0))
                .padding_left(Length::points(12.0))
                .padding_right(Length::points(12.0));

            let body_text = tx.create();
            tx.edit::<Typography>(body_text).font_size(14.0);
            tx.edit::<TextContent>(body_text)
                .text("Accordion body copy stays full height inside height-0 ClipUncover.");

            tx.set_children(content, &[body_text]);
            tx.set_children(clip_box, &[content]);
            tx.set_children(NodeId::ROOT, &[clip_box]);
            tx.commit_into(&mut changes);
            (clip_box, content, body_text)
        };
        assert_store_parity(label, vp, &store, &changes, &[NodeId::ROOT, clip_box, content, body_text]);
    }
}

/// (d) Horizontal clipped `Row` (`overflow_x: Hidden`, `width: 0px`) preserves full intrinsic
/// width of its `flex_shrink: 0` child and inner row items without collapsing them to 0px.
#[test]
fn parity_horizontal_clipped_row_zero_width_preserves_child_width() {
    if !require_yoga_or_skip() {
        return;
    }
    let vp = Viewport { width: 400.0, height: 400.0, scale_factor: 2.0 };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (clip_row, content, inner) = {
        let mut tx = store.tx();
        let clip_row = tx.create();
        tx.edit::<Layout>(clip_row)
            .width(Length::points(0.0))
            .height(Length::points(48.0))
            .flex_direction(FlexDirection::Row)
            .flex_shrink(0.0);
        tx.edit::<Visual>(clip_row)
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden);

        let content = tx.create();
        tx.edit::<Layout>(content)
            .flex_direction(FlexDirection::Row)
            .flex_shrink(0.0)
            .padding_left(Length::points(10.0))
            .padding_right(Length::points(10.0));

        let inner = tx.create();
        tx.edit::<Layout>(inner)
            .width(Length::points(120.0))
            .height(Length::points(24.0));

        tx.set_children(content, &[inner]);
        tx.set_children(clip_row, &[content]);
        tx.set_children(NodeId::ROOT, &[clip_row]);
        tx.commit_into(&mut changes);
        (clip_row, content, inner)
    };
    assert_store_parity(
        "horizontal_clipped_row_zero_width",
        vp,
        &store,
        &changes,
        &[NodeId::ROOT, clip_row, content, inner],
    );
}
