//! Taffy-vs-Yoga parity tests for clipped (`overflow: hidden | clip`) containers, ensuring
//! Yoga's `YGOverflowScroll` promotion avoids `FitContent` self-clamping while preserving
//! CSS Flexbox §9.2 flex-basis measurement and §4.5 text `min-height: auto`.

use nativeview_engine::Viewport;
use nativeview_layout::{StoreLayoutEngine, TaffyStoreLayout};
use nativeview_layout_yoga::YogaLayoutEngine;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    AlignItems, FlexDirection, Layout, Overflow, Scroll, ScrollAxes, TextContent, Typography, Visual, WhiteSpace,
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

/// A strip of tabs that scrolls: a tab is a button with a largest width of 200 and a clipped title. Returns the
/// strip, the tab, the button, the title and its text.
fn strip_of_tabs(room: f32, height: Option<f32>, is_clipped: bool, max_width: Option<f32>) -> (NodeStore, ChangeSet, [NodeId; 5]) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let [outer, strip, tab, button, title, text] = [(); 6].map(|()| tx.create());
    tx.edit::<Layout>(outer).width(Length::points(room)).flex_direction(FlexDirection::Row);
    if let Some(px) = height {
        tx.edit::<Layout>(outer).height(Length::points(px));
    }
    tx.edit::<Layout>(strip)
        .flex_direction(FlexDirection::Row)
        .flex_grow(1.0)
        .flex_basis(Length::points(0.0))
        .min_width(Length::points(0.0));
    tx.edit::<Scroll>(strip).axes(ScrollAxes::Horizontal);
    tx.edit::<Layout>(tab).flex_direction(FlexDirection::Row).flex_shrink(0.0);
    tx.edit::<Layout>(button)
        .flex_direction(FlexDirection::Row)
        .align_items(AlignItems::Center)
        .min_width(Length::points(0.0))
        .padding_left(Length::points(8.0))
        .padding_right(Length::points(8.0));
    if let Some(px) = max_width {
        tx.edit::<Layout>(button).max_width(Length::points(px));
    }
    tx.edit::<Layout>(title).min_width(Length::points(0.0));
    if is_clipped {
        tx.edit::<Visual>(title).overflow_x(Overflow::Hidden).overflow_y(Overflow::Hidden);
        tx.edit::<Typography>(title).white_space(WhiteSpace::NoWrap);
    }
    tx.edit::<TextContent>(text).text("Inbox");
    for (parent, child) in [(NodeId::ROOT, outer), (outer, strip), (strip, tab), (tab, button), (button, title), (title, text)] {
        tx.set_children(parent, &[child]);
    }
    tx.commit_into(&mut changes);
    drop(tx);
    (store, changes, [strip, tab, button, title, text])
}

const STRIP_VIEWPORT: Viewport = Viewport { width: 600.0, height: 400.0, scale_factor: 2.0 };

#[test]
fn a_tab_with_a_largest_width_is_as_wide_as_its_title() {
    if !require_yoga_or_skip() {
        return;
    }
    for room in [0.0, 30.0, 400.0] {
        for height in [None, Some(1.0), Some(40.0)] {
            for (is_clipped, max_width) in [(false, None), (false, Some(200.0)), (true, None), (true, Some(200.0))] {
                let (store, changes, nodes) = strip_of_tabs(room, height, is_clipped, max_width);
                let label = format!("room {room}x{height:?}, clipped {is_clipped}, max width {max_width:?}");
                assert_store_parity(&label, STRIP_VIEWPORT, &store, &changes, &nodes);
            }
        }
    }
}

/// Yoga does not measure a box without height and makes it as wide as it may be (docs/UPSTREAM.md). When this
/// fails, Yoga measures it: delete this test, and `is_in_a_box_without_height` in the kitchen-sink parity tests.
#[test]
fn yoga_does_not_measure_what_lies_in_a_box_without_height() {
    if !require_yoga_or_skip() {
        return;
    }
    let (store, changes, [_, _, button, ..]) = strip_of_tabs(0.0, Some(0.0), true, Some(200.0));
    let mut yoga = YogaLayoutEngine::new().expect("real RN Yoga");
    yoga.sync_changes(&store, &changes);
    assert!(yoga.compute_layout(&store, NodeId::ROOT, STRIP_VIEWPORT));
    let rect = yoga.layout_of(button).expect("yoga rect");
    assert_eq!((rect.width, rect.height), (200.0, 0.0));
}
