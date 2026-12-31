//! Pass-5 adversarial regressions for `TaffyStoreLayout` (verified against Chrome Blink):
//! - `P1-1`: `ratio::min_size` preserves CSS Flexbox §4.5 automatic minimum size (`B1a`, `B1b`, `C1`)
//!   while still blocking Taffy `#1418` `min_size` transfer onto explicit-size axes.
//! - `P1-2`: `ratio::clamped_size` pre-ratio clamping across mixed `%`+`px`, `border-box` padding,
//!   and `calc(...)` (`M1`, `M2`, `M3`, `M4`, `B2`).
//! - `P1-4`: `border-box` padding floor before min-ratio transfer (`R3`).
//! - `P1-6`: `column_clamp` honors `min-width >= max-width` definite widths under CSS Grid (`C6`).
//! - `P2-2`: auto-width `Row` container own `aspect-ratio` (`C2`, `C7`) and `max-height -> max-width`
//!   transferred width clamp (`C4`).
//! - `P3-1`: `ComputeSize` cache keys definite `parent_size.height` within `indef_h_regime = 1`.

use nativeview_engine::Viewport;
use nativeview_layout::{SizeConstraints, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::GridTrack;
use nativeview_tables::tables::{
    AlignContent, AlignItems, BoxSizing, CalcExpr, CalcOp, CalcTable, Display, FlexDirection,
    GridLayout, GridTracks, Layout, Position, calc_field,
};

const VP: Viewport = Viewport { width: 402.0, height: 874.0, scale_factor: 1.0 };

fn px(v: f32) -> Length {
    Length::points(v)
}

fn wh(t: &TaffyStoreLayout, id: NodeId) -> (f32, f32) {
    let r = t.layout_of(id).expect("laid out");
    (r.width, r.height)
}

fn calc_sub(slot: u16, pct: f32, sub_px: f32) -> CalcTable {
    let mut t = CalcTable::new();
    t.set(slot, CalcExpr::new([CalcOp::Pct(pct), CalcOp::Px(sub_px), CalcOp::Sub]));
    t
}

/// `P1-1`: CSS Flexbox §4.5 automatic minimum size (`B1a`, `B1b`, `C1`) + non-transfer of
/// `min-height: 80` onto explicit `width: 100`.
#[test]
fn pass5_p1_1_taffy_ratio_min_size_preserves_flexbox_auto_min_size() {
    // B1a: `b(Fixed, Row, flex-start, w: 60)` -> `c(Col, w: 100, shrink: 1, min-h: 20, ar: 2)` -> `wide(300x10)`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c) = {
            let mut tx = store.tx();
            let (b, c, wide) = (tx.create(), tx.create(), tx.create());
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
                .min_height(px(20.0))
                .aspect_ratio(Some(2.0));
            tx.edit::<Layout>(wide).width(px(300.0)).height(px(10.0)).flex_shrink(0.0);
            tx.set_children(c, &[wide]);
            tx.set_children(b, &[c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, c)
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!((wh(&taffy, b), wh(&taffy, c)), ((60.0, 50.0), (100.0, 50.0)), "B1a");
    }

    // Companion check: `min-height: 80` must NOT widen explicit `width: 100` to `160` in `w: 400`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c) = {
            let mut tx = store.tx();
            let (b, c, narrow) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Row)
                .align_items(AlignItems::FlexStart)
                .width(px(400.0));
            tx.edit::<Layout>(c)
                .flex_direction(FlexDirection::Column)
                .width(px(100.0))
                .flex_shrink(1.0)
                .min_height(px(80.0))
                .aspect_ratio(Some(2.0));
            tx.edit::<Layout>(narrow).width(px(10.0)).height(px(10.0)).flex_shrink(0.0);
            tx.set_children(c, &[narrow]);
            tx.set_children(b, &[c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, c)
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!((wh(&taffy, b), wh(&taffy, c)), ((400.0, 80.0), (100.0, 80.0)), "B1a min-h 80");
    }

    // B1b: `b(Fixed, Col, flex-start, w: 200, h: 60)` -> `c(Col, h: 100, shrink: 1, min-w: 20, ar: 2)` -> `tall(20x300)`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c) = {
            let mut tx = store.tx();
            let (b, c, tall) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column)
                .align_items(AlignItems::FlexStart)
                .width(px(200.0))
                .height(px(60.0));
            tx.edit::<Layout>(c)
                .flex_direction(FlexDirection::Column)
                .height(px(100.0))
                .flex_shrink(1.0)
                .min_width(px(20.0))
                .aspect_ratio(Some(2.0));
            tx.edit::<Layout>(tall).width(px(20.0)).height(px(300.0)).flex_shrink(0.0);
            tx.set_children(c, &[tall]);
            tx.set_children(b, &[c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, c)
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!((wh(&taffy, b), wh(&taffy, c)), ((200.0, 60.0), (200.0, 100.0)), "B1b");
    }

    // C1: `b(Fixed, Col, w: 200)` -> `[c1(200x100, max-h: 30, shrink: 0), c2(Col, flex-basis: 0px, h: 20, min-w: 50, ar: 2, shrink: 0) -> tall(200x60)]`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c2) = {
            let mut tx = store.tx();
            let (b, c1, c2, tall) = (tx.create(), tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column)
                .width(px(200.0));
            tx.edit::<Layout>(c1).width(px(200.0)).height(px(100.0)).max_height(px(30.0)).flex_shrink(0.0);
            tx.edit::<Layout>(c2)
                .flex_direction(FlexDirection::Column)
                .flex_basis(px(0.0))
                .height(px(20.0))
                .min_width(px(50.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.edit::<Layout>(tall).width(px(200.0)).height(px(60.0)).flex_shrink(0.0);
            tx.set_children(c2, &[tall]);
            tx.set_children(b, &[c1, c2]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, c2)
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!((wh(&taffy, b), wh(&taffy, c2)), ((200.0, 50.0), (200.0, 20.0)), "C1");
    }
}

/// `P1-2` (`M1`, `M2`, `M3`, `M4`, `B2`) and `P1-4` (`R3` border-box padding floor).
#[test]
fn pass5_p1_2_and_p1_4_taffy_pre_ratio_clamping_and_border_box_min_ratio() {
    let cases: &[(&str, Box<dyn Fn(&mut nativeview_store::Transaction<'_>, NodeId)>, (f32, f32))] = &[
        (
            "M1",
            Box::new(|tx, c| {
                tx.edit::<Layout>(c)
                    .width(Length::percent(20.0))
                    .min_width(px(160.0))
                    .aspect_ratio(Some(2.0))
                    .flex_shrink(0.0);
            }),
            (160.0, 80.0),
        ),
        (
            "M2",
            Box::new(|tx, c| {
                tx.edit::<Layout>(c)
                    .width(Length::percent(100.0))
                    .max_width(px(100.0))
                    .aspect_ratio(Some(2.0))
                    .flex_shrink(0.0);
            }),
            (100.0, 50.0),
        ),
        (
            "M3",
            Box::new(|tx, c| {
                tx.edit::<Layout>(c)
                    .width(Length::percent(20.0))
                    .min_width(px(160.0))
                    .min_height(px(60.0))
                    .aspect_ratio(Some(2.0))
                    .flex_shrink(0.0);
            }),
            (160.0, 80.0),
        ),
        (
            "M4",
            Box::new(|tx, c| {
                tx.edit::<Layout>(c)
                    .box_sizing(BoxSizing::BorderBox)
                    .width(Length::percent(20.0))
                    .padding_left(px(60.0))
                    .padding_right(px(60.0))
                    .aspect_ratio(Some(1.0))
                    .flex_shrink(0.0);
            }),
            (120.0, 120.0),
        ),
        (
            "B2",
            Box::new(|tx, c| {
                let res = calc_sub(calc_field::WIDTH, 50.0, 20.0);
                tx.edit::<Layout>(c)
                    .calc_exprs(Some(&res))
                    .width(Length::calc(calc_field::WIDTH))
                    .max_width(px(40.0))
                    .aspect_ratio(Some(2.0))
                    .flex_shrink(0.0);
            }),
            (40.0, 20.0),
        ),
    ];
    for (name, build_c, expected) in cases {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let c = {
            let mut tx = store.tx();
            let (b, c) = (tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column)
                .align_items(AlignItems::FlexStart)
                .width(px(200.0));
            build_c(&mut tx, c);
            tx.set_children(b, &[c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            c
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(wh(&taffy, c), *expected, "P1-2 {name}");
    }

    // R3 (`P1-4`): `b(Fixed, Row, flex-start, w: 200)` -> `c(border-box; padding: 0 60; min-w: 40; ar: 2; shrink: 0)` -> `(120, 60)`.
    {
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
                .width(px(200.0));
            tx.edit::<Layout>(c)
                .box_sizing(BoxSizing::BorderBox)
                .padding_left(px(60.0))
                .padding_right(px(60.0))
                .min_width(px(40.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.set_children(b, &[c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            c
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(wh(&taffy, c), (120.0, 60.0), "P1-4 R3");
    }
}

/// `P1-6` (`C6`), `P2-2` (`C2`, `C4`, `C7`), and `P3-1` (definite-height `Row` resize cache key).
#[test]
fn pass5_p1_6_grid_minmax_p2_2_row_own_ar_and_p3_1_cache_parent_height_key() {
    // P1-6 (`C6`): CSS Grid `Auto` row track (intrinsic height via `align-content: flex-start` OR
    // `[Auto, 1fr]`) with `align-items: stretch` -> `col(Col, min-w: 200, max-w: 200)` ->
    // `[c1(200x100, max-h: 30), cov(w: 100%, ar: 2)]` -> `col=(200, 130), cov=(200, 100)`.
    for (name, rows_vec, align_c) in [
        ("C6 flex-start", vec![GridTrack::Auto], AlignContent::FlexStart),
        ("C6 auto+1fr", vec![GridTrack::Auto, GridTrack::Fr(1.0)], AlignContent::Stretch),
    ] {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (col, cov) = {
            let mut tx = store.tx();
            let (grid, col, c1, cov) = (tx.create(), tx.create(), tx.create(), tx.create());
            let cols = GridTracks::new(vec![GridTrack::Auto]);
            let rows = GridTracks::new(rows_vec);
            tx.edit::<Layout>(grid)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .display(Display::Grid)
                .height(px(400.0))
                .align_content(align_c)
                .align_items(AlignItems::Stretch);
            tx.edit::<GridLayout>(grid).template_columns(Some(&cols)).template_rows(Some(&rows));
            tx.edit::<Layout>(col)
                .flex_direction(FlexDirection::Column)
                .min_width(px(200.0))
                .max_width(px(200.0));
            tx.edit::<Layout>(c1).width(px(200.0)).height(px(100.0)).max_height(px(30.0)).flex_shrink(0.0);
            tx.edit::<Layout>(cov).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.set_children(col, &[c1, cov]);
            tx.set_children(grid, &[col]);
            tx.set_children(NodeId::ROOT, &[grid]);
            tx.commit_into(&mut changes);
            (col, cov)
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!((wh(&taffy, col), wh(&taffy, cov)), ((200.0, 130.0), (200.0, 100.0)), "P1-6 {name}");
    }

    // P2-2 (`C2`): `b(Fixed, Row, ar: 1)` -> `c(200x20, shrink: 0)` -> `b=(200, 200)` in compute_layout & measure_root.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let b = {
            let mut tx = store.tx();
            let (b, c) = (tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Row)
                .aspect_ratio(Some(1.0));
            tx.edit::<Layout>(c).width(px(200.0)).height(px(20.0)).flex_shrink(0.0);
            tx.set_children(b, &[c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            b
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(wh(&taffy, b), (200.0, 200.0), "P2-2 C2 compute_layout");
        let m = taffy.measure_root(&store, b, SizeConstraints::loose(402.0, 874.0), false);
        assert_eq!((m.width, m.height), (200.0, 200.0), "P2-2 C2 measure_root");
    }

    // P2-2 (`C7`): `b(Fixed, Col, flex-start, w: 300)` -> `[c1(200x100, max-h: 30), card(Row, ar: 2) -> wide(200x10)]`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, card) = {
            let mut tx = store.tx();
            let (b, c1, card, wide) = (tx.create(), tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column)
                .align_items(AlignItems::FlexStart)
                .width(px(300.0));
            tx.edit::<Layout>(c1).width(px(200.0)).height(px(100.0)).max_height(px(30.0)).flex_shrink(0.0);
            tx.edit::<Layout>(card).flex_direction(FlexDirection::Row).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.edit::<Layout>(wide).width(px(200.0)).height(px(10.0)).flex_shrink(0.0);
            tx.set_children(card, &[wide]);
            tx.set_children(b, &[c1, card]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, card)
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!((wh(&taffy, b), wh(&taffy, card)), ((300.0, 130.0), (200.0, 100.0)), "P2-2 C7");
    }

    // P2-2 (`C4`): `b(Fixed, Col, ar: 1, max-h: 150)` -> `c(200x20, shrink: 0)` -> `b=(150, 150)`.
    {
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
                .max_height(px(150.0));
            tx.edit::<Layout>(c).width(px(200.0)).height(px(20.0)).flex_shrink(0.0);
            tx.set_children(b, &[c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            b
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(wh(&taffy, b), (150.0, 150.0), "P2-2 C4");
    }

    // P3-1: resizing definite-height `Row` `200px -> 150px` without touching `c(min-h: 50%; max-h: 120; ar: 2)`
    // must invalidate `c`'s `ComputeSize` cache entry so `c` shrinks from `(200, 100)` to `(150, 75)`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (row, c) = {
            let mut tx = store.tx();
            let (row, c) = (tx.create(), tx.create());
            tx.edit::<Layout>(row)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Row)
                .align_items(AlignItems::FlexStart)
                .height(px(200.0));
            tx.edit::<Layout>(c)
                .min_height(Length::percent(50.0))
                .max_height(px(120.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.set_children(row, &[c]);
            tx.set_children(NodeId::ROOT, &[row]);
            tx.commit_into(&mut changes);
            (row, c)
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!((wh(&taffy, row), wh(&taffy, c)), ((200.0, 200.0), (200.0, 100.0)), "P3-1 h=200");

        {
            let mut tx = store.tx();
            tx.edit::<Layout>(row).height(px(150.0));
            tx.commit_into(&mut changes);
        }
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!((wh(&taffy, row), wh(&taffy, c)), ((150.0, 150.0), (150.0, 75.0)), "P3-1 h=150");
    }
}
