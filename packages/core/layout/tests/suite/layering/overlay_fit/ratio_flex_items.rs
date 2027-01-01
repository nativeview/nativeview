//! Sizes of flex items, grid items and out-of-flow boxes with a ratio in `TaffyStoreLayout` (verified against Chrome Blink):
//! - `P1-1`: `ContentSize` ratio clamp gates content flooring on `raw_min_*_is_auto()` (`A1a/b/d/e`).
//! - `P1-2`: `Display::Grid` flex items preserve `aspect-ratio` (`A2a`, `A2b`).
//! - `P1-3`: indefinite `%` main size (`A3a`), empty `overflow: visible` transferred auto min-size
//!   (`A4b`), clipped shrink (`A4c`), and Flexbox §4.5 container `MinContent` transferred auto
//!   min-size (`A4d`, `A4e`, `A4f`).
//! - `P1-4`: OOF (`D1a`–`D1c`) and CSS Grid (`D1d`–`D1f`) pre-ratio clamping with definite CB/track
//!   `parent_basis`.
//! - `P3-2`: `min-height > max-height` precedence before width transfer (`F1c`).

use nativeview_engine::Viewport;
use nativeview_layout::{SizeConstraints, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::GridTrack;
use nativeview_tables::tables::{
    AlignItems, BoxSizing, Display, FlexDirection, GridLayout, GridTracks, Layout, Overflow,
    Position, Visual,
};

const VP: Viewport = Viewport { width: 402.0, height: 874.0, scale_factor: 1.0 };

fn px(v: f32) -> Length {
    Length::points(v)
}

fn wh(t: &TaffyStoreLayout, id: NodeId) -> (f32, f32) {
    let r = t.layout_of(id).expect("laid out");
    (r.width, r.height)
}

/// `P1-1`: explicit `min-height: 0` / `20px` (and `min-width: 0` / `20px`) disables automatic
/// content-based minimum size under `overflow: visible` (`A1a`, `A1b`, `A1d`, `A1e`), while
/// `min-height: auto` still floors at content height.
#[test]
fn a_minimum_that_is_set_lets_a_ratio_box_be_smaller_than_its_contents() {
    for (label, min_h, expected_h) in [
        ("A1a min-h: 0", Some(0.0), 50.0),
        ("A1b min-h: 20", Some(20.0), 50.0),
        ("auto min-h floor", None, 200.0),
    ] {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let c = {
            let mut tx = store.tx();
            let (b, c, tall) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Row)
                .align_items(AlignItems::FlexStart)
                .width(px(200.0));
            let mut ce = tx.edit::<Layout>(c)
                .flex_direction(FlexDirection::Column)
                .width(px(100.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            if let Some(mh) = min_h {
                ce = ce.min_height(px(mh));
            }
            let _ = ce;
            tx.edit::<Layout>(tall).width(px(100.0)).height(px(200.0)).flex_shrink(0.0);
            tx.set_children(c, &[tall]);
            tx.set_children(b, &[c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            c
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(wh(&taffy, c), (100.0, expected_h), "{label}");
    }

    // Horizontal dual (`A1d`, `A1e`): `h: 100, min-w: 0 / 20, ar: 2, overflow: visible` -> `(200, 100)`.
    for (label, min_w, expected_w) in [
        ("A1d min-w: 0", Some(0.0), 200.0),
        ("A1e min-w: 20", Some(20.0), 200.0),
        ("auto min-w floor", None, 300.0),
    ] {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let c = {
            let mut tx = store.tx();
            let (b, c, wide) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column)
                .align_items(AlignItems::FlexStart)
                .width(px(400.0))
                .height(px(200.0));
            let mut ce = tx.edit::<Layout>(c)
                .flex_direction(FlexDirection::Row)
                .height(px(100.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            if let Some(mw) = min_w {
                ce = ce.min_width(px(mw));
            }
            let _ = ce;
            tx.edit::<Layout>(wide).width(px(300.0)).height(px(10.0)).flex_shrink(0.0);
            tx.set_children(c, &[wide]);
            tx.set_children(b, &[c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            c
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(wh(&taffy, c), (expected_w, 100.0), "{label}");
    }
}

/// `P1-2`: `Display::Grid` flex items preserve `aspect-ratio` on both Row (`A2a`) and Column (`A2b`).
#[test]
fn a_grid_in_a_flex_box_keeps_its_ratio() {
    // A2a: `Row(w: 200)` -> `c(Display::Grid, w: 100, min-h: 20, ar: 2)` -> `x(10x10)` => `(100, 50)`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let c = {
            let mut tx = store.tx();
            let (b, c, x) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Row)
                .align_items(AlignItems::FlexStart)
                .width(px(200.0));
            tx.edit::<Layout>(c)
                .display(Display::Grid)
                .width(px(100.0))
                .min_height(px(20.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.edit::<Layout>(x).width(px(10.0)).height(px(10.0));
            tx.set_children(c, &[x]);
            tx.set_children(b, &[c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            c
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(wh(&taffy, c), (100.0, 50.0), "A2a Grid item in Row");
    }

    // A2b: `Col(w: 200)` -> `c(Display::Grid, h: 50, min-w: 20, ar: 2)` -> `x(10x10)` => `(100, 50)`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let c = {
            let mut tx = store.tx();
            let (b, c, x) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column)
                .align_items(AlignItems::FlexStart)
                .width(px(200.0));
            tx.edit::<Layout>(c)
                .display(Display::Grid)
                .height(px(50.0))
                .min_width(px(20.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.edit::<Layout>(x).width(px(10.0)).height(px(10.0));
            tx.set_children(c, &[x]);
            tx.set_children(b, &[c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            c
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(wh(&taffy, c), (100.0, 50.0), "A2b Grid item in Column");
    }
}

/// `P1-3`: indefinite `%` main size (`A3a`), empty `overflow: visible` transferred auto min-size
/// (`A4b`), clipped shrink (`A4c`), and Flexbox §4.5 container `MinContent` transferred auto
/// min-size (`A4d`, `A4e`, `A4f`).
#[test]
fn the_automatic_minimum_of_a_flex_item_goes_through_its_ratio() {
    // A3a: `Row(w: auto)` -> `c(Col, w: 50%, min-h: 80, ar: 2)` -> `x(10x10)` => `b=(160, 80), c=(80, 80)`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c) = {
            let mut tx = store.tx();
            let (b, c, x) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Row)
                .align_items(AlignItems::FlexStart);
            tx.edit::<Layout>(c)
                .flex_direction(FlexDirection::Column)
                .width(Length::percent(50.0))
                .min_height(px(80.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.edit::<Layout>(x).width(px(10.0)).height(px(10.0)).flex_shrink(0.0);
            tx.set_children(c, &[x]);
            tx.set_children(b, &[c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, c)
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!((wh(&taffy, b), wh(&taffy, c)), ((160.0, 80.0), (80.0, 80.0)), "A3a");
    }

    // A4b (empty visible leaf) & A4c (clipped leaf): `Row(w: 60)` -> `c(w: 100/200, shrink: 1, min-h: 50, ar: 2)`.
    for (label, w, ov, exp) in [
        ("A4b empty visible leaf", 100.0, Overflow::Visible, (100.0, 50.0)),
        ("A4c clipped leaf", 200.0, Overflow::Hidden, (60.0, 50.0)),
    ] {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let c = {
            let mut tx = store.tx();
            let (b, c) = (tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Row)
                .align_items(AlignItems::FlexStart)
                .width(px(60.0));
            tx.edit::<Layout>(c)
                .width(px(w))
                .flex_shrink(1.0)
                .min_height(px(50.0))
                .aspect_ratio(Some(2.0));
            if ov != Overflow::Visible {
                tx.edit::<Visual>(c).overflow_x(ov).overflow_y(ov);
            }
            tx.set_children(b, &[c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            c
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(wh(&taffy, c), exp, "{label}");
    }

    // A4d/A4e/A4f: container flex item `min(specified=100, min_h * ar)` during `MinContent` sizing.
    for (label, min_h, exp) in [
        ("A4d min-h 40 -> (80, 40)", 40.0, (80.0, 40.0)),
        ("A4e min-h 80 -> (100, 80)", 80.0, (100.0, 80.0)),
        ("A4f min-h 50 -> (100, 50)", 50.0, (100.0, 50.0)),
    ] {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let c = {
            let mut tx = store.tx();
            let (b, c, x) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Row)
                .align_items(AlignItems::FlexStart)
                .width(px(60.0));
            tx.edit::<Layout>(c)
                .flex_direction(FlexDirection::Column)
                .width(px(100.0))
                .flex_shrink(1.0)
                .min_height(px(min_h))
                .aspect_ratio(Some(2.0));
            tx.edit::<Layout>(x).width(px(10.0)).height(px(10.0)).flex_shrink(0.0);
            tx.set_children(c, &[x]);
            tx.set_children(b, &[c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            c
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(wh(&taffy, c), exp, "{label}");
    }

    // Vertical dual of A4f: `Col(w: 200, h: 40)` -> `c(Col, h: 100, shrink: 1, min-w: 100, ar: 2)` -> `(100, 50)`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let c = {
            let mut tx = store.tx();
            let (b, c, x) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column)
                .align_items(AlignItems::FlexStart)
                .width(px(200.0))
                .height(px(40.0));
            tx.edit::<Layout>(c)
                .flex_direction(FlexDirection::Column)
                .height(px(100.0))
                .flex_shrink(1.0)
                .min_width(px(100.0))
                .aspect_ratio(Some(2.0));
            tx.edit::<Layout>(x).width(px(10.0)).height(px(10.0)).flex_shrink(0.0);
            tx.set_children(c, &[x]);
            tx.set_children(b, &[c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            c
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(wh(&taffy, c), (100.0, 50.0), "A4f vertical dual");
    }
}

/// `P1-4`: OOF (`D1a`–`D1c`) and CSS Grid (`D1d`–`D1f`) items receive definite CB / track
/// `parent_basis` for pre-ratio clamping (`M3` `(160, 80)`, `M4` `(120, 120)`, `M2+max-h` `(100, 50)`).
#[test]
fn limits_apply_before_the_ratio_out_of_flow_and_in_a_grid() {
    let cases = [
        ("M3", 20.0, Some(160.0), None, Some(60.0), None, 0.0, 2.0, (160.0, 80.0)),
        ("M4", 20.0, None, None, None, None, 60.0, 1.0, (120.0, 120.0)),
        ("M2+max-h", 100.0, None, Some(100.0), None, Some(60.0), 0.0, 2.0, (100.0, 50.0)),
    ];
    for (tag, w_pct, min_w, max_w, min_h, max_h, pad_x, ar, expected) in cases {
        // OOF inside `200x200` `position: relative` containing block (`D1a`–`D1c`).
        {
            let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
            let c = {
                let mut tx = store.tx();
                let (cb, c) = (tx.create(), tx.create());
                tx.edit::<Layout>(cb)
                    .position(Position::Relative)
                    .width(px(200.0))
                    .height(px(200.0));
                let mut ce = tx.edit::<Layout>(c)
                    .position(Position::Absolute)
                    .inset_left(px(0.0))
                    .inset_top(px(0.0))
                    .box_sizing(BoxSizing::BorderBox)
                    .width(Length::percent(w_pct))
                    .aspect_ratio(Some(ar));
                if let Some(v) = min_w { ce = ce.min_width(px(v)); }
                if let Some(v) = max_w { ce = ce.max_width(px(v)); }
                if let Some(v) = min_h { ce = ce.min_height(px(v)); }
                if let Some(v) = max_h { ce = ce.max_height(px(v)); }
                if pad_x > 0.0 { ce = ce.padding_left(px(pad_x)).padding_right(px(pad_x)); }
                let _ = ce;
                tx.set_children(cb, &[c]);
                tx.set_children(NodeId::ROOT, &[cb]);
                tx.commit_into(&mut changes);
                c
            };
            let mut taffy = TaffyStoreLayout::new();
            taffy.sync_changes(&store, &changes);
            assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
            assert_eq!(wh(&taffy, c), expected, "OOF {tag}");
        }

        // CSS Grid item inside `200px` explicit column track (`D1d`–`D1f`).
        {
            let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
            let (grid, c) = {
                let mut tx = store.tx();
                let (grid, c) = (tx.create(), tx.create());
                let cols = GridTracks::new([GridTrack::px(200.0)]);
                let rows = GridTracks::new([GridTrack::Auto]);
                tx.edit::<Layout>(grid)
                    .position(Position::Fixed)
                    .inset_left(px(0.0))
                    .inset_top(px(0.0))
                    .display(Display::Grid)
                    .width(px(200.0));
                tx.edit::<GridLayout>(grid)
                    .template_columns(Some(&cols))
                    .template_rows(Some(&rows));
                let mut ce = tx.edit::<Layout>(c)
                    .box_sizing(BoxSizing::BorderBox)
                    .width(Length::percent(w_pct))
                    .aspect_ratio(Some(ar));
                if let Some(v) = min_w { ce = ce.min_width(px(v)); }
                if let Some(v) = max_w { ce = ce.max_width(px(v)); }
                if let Some(v) = min_h { ce = ce.min_height(px(v)); }
                if let Some(v) = max_h { ce = ce.max_height(px(v)); }
                if pad_x > 0.0 { ce = ce.padding_left(px(pad_x)).padding_right(px(pad_x)); }
                let _ = ce;
                tx.set_children(grid, &[c]);
                tx.set_children(NodeId::ROOT, &[grid]);
                tx.commit_into(&mut changes);
                (grid, c)
            };
            let mut taffy = TaffyStoreLayout::new();
            taffy.sync_changes(&store, &changes);
            assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
            assert_eq!(wh(&taffy, c), expected, "Grid {tag} child");
            assert_eq!(wh(&taffy, grid), (200.0, expected.1), "Grid {tag} container row track");
        }
    }
}

/// `P3-2`: `min-height > max-height` precedence before width transfer (`F1c`).
#[test]
fn the_minimum_height_beats_the_maximum_before_the_ratio() {
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let b = {
        let mut tx = store.tx();
        let (b, c) = (tx.create(), tx.create());
        tx.edit::<Layout>(b)
            .position(Position::Fixed)
            .inset_left(px(0.0))
            .inset_top(px(0.0))
            .flex_direction(FlexDirection::Column)
            .aspect_ratio(Some(1.0))
            .min_height(px(200.0))
            .max_height(px(150.0));
        tx.edit::<Layout>(c).width(px(100.0)).height(px(20.0)).flex_shrink(0.0);
        tx.set_children(b, &[c]);
        tx.set_children(NodeId::ROOT, &[b]);
        tx.commit_into(&mut changes);
        b
    };
    let mut taffy = TaffyStoreLayout::new();
    taffy.sync_changes(&store, &changes);
    assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
    assert_eq!(wh(&taffy, b), (200.0, 200.0), "F1c compute_layout");
    let measured = taffy.measure_root(&store, b, SizeConstraints::loose(402.0, 874.0), false);
    assert_eq!((measured.width, measured.height), (200.0, 200.0), "F1c measure_root");
}
