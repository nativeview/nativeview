//! Chrome-verified parity and Pass-1 adversarial regression matrix for Wave 12F-1
//! ("A share of the width in a box that fits its contents") on [`TaffyStoreLayout`].

use std::sync::Arc;

use nativeview_engine::Viewport;
use nativeview_layout::{
    LeafMeasureContext, LeafMeasureHook, Size, TaffyStoreLayout, TextMeasurer, TextStyle,
    replaced_intrinsic_size,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable, Transaction};
use nativeview_tables::layout_ext::GridTrack;
use nativeview_tables::tables::{
    AlignItems, AlignSelf, BoxSizing, CalcExpr, CalcOp, CalcTable, Display, FlexDirection,
    FlexWrap, GridLayout, GridTracks, Layout, Position, TextContent, Visual, calc_field,
};
use nativeview_test_support::count_allocs;

const VP: Viewport = Viewport { width: 402.0, height: 874.0, scale_factor: 1.0 };

fn px(v: f32) -> Length {
    Length::points(v)
}

fn pad(tx: &mut Transaction<'_>, id: NodeId, v: f32) {
    tx.edit::<Layout>(id)
        .padding_top(px(v))
        .padding_right(px(v))
        .padding_bottom(px(v))
        .padding_left(px(v));
}

fn fixed_col_box(tx: &mut Transaction<'_>, sib_w: f32, sib_h: f32) -> (NodeId, NodeId, NodeId) {
    let (b, sib, cover) = (tx.create(), tx.create(), tx.create());
    tx.edit::<Layout>(b)
        .position(Position::Fixed)
        .inset_left(px(0.0))
        .inset_top(px(0.0))
        .flex_direction(FlexDirection::Column);
    pad(tx, b, 4.0);
    tx.edit::<Layout>(sib).width(px(sib_w)).height(px(sib_h)).flex_shrink(0.0);
    tx.set_children(b, &[sib, cover]);
    tx.set_children(NodeId::ROOT, &[b]);
    (b, sib, cover)
}

fn rect_wh(layout: &TaffyStoreLayout, id: NodeId) -> (f32, f32) {
    let r = layout.layout_of(id).expect("laid out");
    (r.width, r.height)
}

#[test]
fn chrome_parity_matrix_for_fit_content_boxes_with_percentage_and_ratio_children() {
    type Case = (&'static str, fn(&mut Transaction<'_>) -> (NodeId, NodeId), (f32, f32), (f32, f32));
    let cases: &[Case] = &[
        ("01_backlog_pct100_ar2", |tx| {
            let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
            tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            (b, c)
        }, (108.0, 88.0), (100.0, 50.0)),
        ("02_pct50_ar2", |tx| {
            let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
            tx.edit::<Layout>(c).width(Length::percent(50.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            (b, c)
        }, (108.0, 63.0), (50.0, 25.0)),
        ("03_auto_stretch_ar2", |tx| {
            let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
            tx.edit::<Layout>(c).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            (b, c)
        }, (108.0, 88.0), (100.0, 50.0)),
        ("04_auto_flexstart_ar2", |tx| {
            let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
            tx.edit::<Layout>(b).align_items(AlignItems::FlexStart);
            tx.edit::<Layout>(c).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            (b, c)
        }, (108.0, 38.0), (0.0, 0.0)),
        ("05_flexstart_pct100_ar2", |tx| {
            let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
            tx.edit::<Layout>(b).align_items(AlignItems::FlexStart);
            tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            (b, c)
        }, (108.0, 88.0), (100.0, 50.0)),
        ("06_container_small_inner", |tx| {
            let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
            let inner = tx.create();
            tx.edit::<Layout>(c).flex_direction(FlexDirection::Column).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.edit::<Layout>(inner).width(px(20.0)).height(px(10.0)).flex_shrink(0.0);
            tx.set_children(c, &[inner]);
            (b, c)
        }, (108.0, 88.0), (100.0, 50.0)),
        ("07_container_wide_inner", |tx| {
            let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
            let inner = tx.create();
            tx.edit::<Layout>(c).flex_direction(FlexDirection::Column).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.edit::<Layout>(inner).width(px(140.0)).height(px(10.0)).flex_shrink(0.0);
            tx.set_children(c, &[inner]);
            (b, c)
        }, (148.0, 108.0), (140.0, 70.0)),
        ("08_container_auto_stretch", |tx| {
            let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
            let inner = tx.create();
            tx.edit::<Layout>(c).flex_direction(FlexDirection::Column).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.edit::<Layout>(inner).width(px(20.0)).height(px(10.0)).flex_shrink(0.0);
            tx.set_children(c, &[inner]);
            (b, c)
        }, (108.0, 88.0), (100.0, 50.0)),
        ("09_nested_pct_wrap", |tx| {
            let (b, _, wrap) = fixed_col_box(tx, 100.0, 30.0);
            let c = tx.create();
            tx.edit::<Layout>(wrap).flex_direction(FlexDirection::Column).width(Length::percent(100.0)).flex_shrink(0.0);
            pad(tx, wrap, 5.0);
            tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.set_children(wrap, &[c]);
            (b, c)
        }, (108.0, 93.0), (90.0, 45.0)),
        ("10_nested_stretched_col", |tx| {
            let (b, _, inner) = fixed_col_box(tx, 100.0, 30.0);
            let c = tx.create();
            tx.edit::<Layout>(inner).flex_direction(FlexDirection::Column).flex_shrink(0.0);
            pad(tx, inner, 5.0);
            tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.set_children(inner, &[c]);
            (b, c)
        }, (108.0, 93.0), (90.0, 45.0)),
        ("11_fixed_row_auto_h_pct100_ar2", |tx| {
            let (b, sib, c) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b).position(Position::Fixed).inset_left(px(0.0)).inset_top(px(0.0)).flex_direction(FlexDirection::Row);
            pad(tx, b, 4.0);
            tx.edit::<Layout>(sib).width(px(30.0)).height(px(100.0)).flex_shrink(0.0);
            tx.edit::<Layout>(c).height(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.set_children(b, &[sib, c]);
            tx.set_children(NodeId::ROOT, &[b]);
            (b, c)
        }, (38.0, 108.0), (0.0, 0.0)),
        ("12_fixed_row_auto_h_stretch_ar2", |tx| {
            let (b, sib, c) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b).position(Position::Fixed).inset_left(px(0.0)).inset_top(px(0.0)).flex_direction(FlexDirection::Row);
            pad(tx, b, 4.0);
            tx.edit::<Layout>(sib).width(px(30.0)).height(px(100.0)).flex_shrink(0.0);
            tx.edit::<Layout>(c).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.set_children(b, &[sib, c]);
            tx.set_children(NodeId::ROOT, &[b]);
            (b, c)
        }, (38.0, 108.0), (0.0, 100.0)),
        ("13_fixed_row_def_h108_pct100_ar2", |tx| {
            let (b, sib, c) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b).position(Position::Fixed).inset_left(px(0.0)).inset_top(px(0.0)).height(px(108.0)).flex_direction(FlexDirection::Row);
            pad(tx, b, 4.0);
            tx.edit::<Layout>(sib).width(px(30.0)).height(px(100.0)).flex_shrink(0.0);
            tx.edit::<Layout>(c).height(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.set_children(b, &[sib, c]);
            tx.set_children(NodeId::ROOT, &[b]);
            (b, c)
        }, (238.0, 108.0), (200.0, 100.0)),
        ("14_fixed_row_def_h108_stretch_ar2", |tx| {
            let (b, sib, c) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b).position(Position::Fixed).inset_left(px(0.0)).inset_top(px(0.0)).height(px(108.0)).flex_direction(FlexDirection::Row);
            pad(tx, b, 4.0);
            tx.edit::<Layout>(sib).width(px(30.0)).height(px(100.0)).flex_shrink(0.0);
            tx.edit::<Layout>(c).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.set_children(b, &[sib, c]);
            tx.set_children(NodeId::ROOT, &[b]);
            (b, c)
        }, (238.0, 108.0), (200.0, 100.0)),
        ("15_cover_content_box", |tx| {
            let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
            tx.edit::<Layout>(c).box_sizing(BoxSizing::ContentBox).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            pad(tx, c, 6.0);
            tx.edit::<Visual>(c).border_width(2.0);
            (b, c)
        }, (108.0, 104.0), (116.0, 66.0)),
        ("16_cover_border_box", |tx| {
            let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
            tx.edit::<Layout>(c).box_sizing(BoxSizing::BorderBox).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            pad(tx, c, 6.0);
            tx.edit::<Visual>(c).border_width(2.0);
            (b, c)
        }, (108.0, 88.0), (100.0, 50.0)),
        ("17_box_content_box_min_w", |tx| {
            let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
            tx.edit::<Layout>(b).box_sizing(BoxSizing::ContentBox).min_width(px(160.0));
            tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            (b, c)
        }, (168.0, 118.0), (160.0, 80.0)),
        ("18_cover_max_height_30", |tx| {
            let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
            tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).max_height(px(30.0)).flex_shrink(0.0);
            (b, c)
        }, (108.0, 68.0), (100.0, 30.0)),
        ("18b_container_cover_max_height_30", |tx| {
            let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
            let inner = tx.create();
            tx.edit::<Layout>(c).flex_direction(FlexDirection::Column).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).max_height(px(30.0)).flex_shrink(0.0);
            tx.edit::<Layout>(inner).width(px(20.0)).height(px(10.0)).flex_shrink(0.0);
            tx.set_children(c, &[inner]);
            (b, c)
        }, (108.0, 68.0), (100.0, 30.0)),
        ("19_cover_min_width_140", |tx| {
            let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
            tx.edit::<Layout>(c).width(Length::percent(100.0)).min_width(px(140.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            (b, c)
        }, (148.0, 108.0), (140.0, 70.0)),
        ("20_cover_px200_ar2", |tx| {
            let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
            tx.edit::<Layout>(c).width(px(200.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            (b, c)
        }, (208.0, 138.0), (200.0, 100.0)),
        ("21_pct_padding_top_50", |tx| {
            let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
            tx.edit::<Layout>(c).width(Length::percent(100.0)).padding_top(Length::percent(50.0)).flex_shrink(0.0);
            (b, c)
        }, (108.0, 88.0), (100.0, 50.0)),
        ("22_fixed_insets_lr10", |tx| {
            let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
            tx.edit::<Layout>(b).inset_left(px(10.0)).inset_right(px(10.0));
            tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            (b, c)
        }, (382.0, 225.0), (374.0, 187.0)),
        ("23_row_gap_10", |tx| {
            let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
            tx.edit::<Layout>(b).row_gap(px(10.0));
            tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            (b, c)
        }, (108.0, 98.0), (100.0, 50.0)),
        ("24_only_cover_no_sib", |tx| {
            let (b, c) = (tx.create(), tx.create());
            tx.edit::<Layout>(b).position(Position::Fixed).inset_left(px(0.0)).inset_top(px(0.0)).flex_direction(FlexDirection::Column);
            pad(tx, b, 4.0);
            tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.set_children(b, &[c]);
            tx.set_children(NodeId::ROOT, &[b]);
            (b, c)
        }, (8.0, 8.0), (0.0, 0.0)),
        ("25_flex_shrink_1_grow_1", |tx| {
            let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
            tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_grow(1.0).flex_shrink(1.0);
            (b, c)
        }, (108.0, 88.0), (100.0, 50.0)),
        ("26_box_max_height_60", |tx| {
            let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
            tx.edit::<Layout>(b).max_height(px(60.0));
            tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            (b, c)
        }, (108.0, 60.0), (100.0, 50.0)),
        ("27_box_height_200", |tx| {
            let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
            tx.edit::<Layout>(b).height(px(200.0));
            tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            (b, c)
        }, (108.0, 200.0), (100.0, 50.0)),
        ("28_cover_margin5_pct100", |tx| {
            let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
            tx.edit::<Layout>(c)
                .width(Length::percent(100.0))
                .margin_top(px(5.0)).margin_right(px(5.0)).margin_bottom(px(5.0)).margin_left(px(5.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            (b, c)
        }, (108.0, 98.0), (100.0, 50.0)),
        ("29_cover_margin5_stretch", |tx| {
            let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
            tx.edit::<Layout>(c)
                .margin_top(px(5.0)).margin_right(px(5.0)).margin_bottom(px(5.0)).margin_left(px(5.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            (b, c)
        }, (108.0, 93.0), (90.0, 45.0)),
        ("30_fixed_col_wrap", |tx| {
            let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
            tx.edit::<Layout>(b).flex_wrap(FlexWrap::Wrap);
            tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            (b, c)
        }, (108.0, 88.0), (100.0, 50.0)),
        ("31_calc_pct_minus_10", |tx| {
            let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
            let mut table = CalcTable::new();
            table.set(
                calc_field::WIDTH,
                CalcExpr::new([CalcOp::Pct(100.0), CalcOp::Px(10.0), CalcOp::Sub]),
            );
            tx.edit::<Layout>(c)
                .calc_exprs(Some(&table))
                .width(Length::calc(calc_field::WIDTH))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            (b, c)
        }, (108.0, 83.0), (90.0, 45.0)),
        ("32_fixed_grid_auto_col", |tx| {
            let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
            tx.edit::<Layout>(b).display(Display::Grid);
            let cols = GridTracks::new(vec![GridTrack::Auto]);
            tx.edit::<GridLayout>(b).template_columns(Some(&cols));
            tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0));
            (b, c)
        }, (108.0, 88.0), (100.0, 50.0)),
        // Pass-1 #2: `flex: 1` (`flex-basis: 0; min-height: 0; flex-grow: 1`) must collapse to 0
        // under Definite available height both standalone AND alongside a Pass-2 `width: 100%; ar: 2` sibling.
        ("33_flex1_basis0_minh0", |tx| {
            let (b, c1, inner) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b).position(Position::Fixed).inset_left(px(0.0)).inset_top(px(0.0)).flex_direction(FlexDirection::Column);
            pad(tx, b, 4.0);
            tx.edit::<Layout>(c1).flex_direction(FlexDirection::Column).width(px(100.0)).flex_basis(px(0.0)).min_height(px(0.0)).flex_grow(1.0);
            tx.edit::<Layout>(inner).width(px(100.0)).height(px(60.0)).flex_shrink(0.0);
            tx.set_children(c1, &[inner]);
            tx.set_children(b, &[c1]);
            tx.set_children(NodeId::ROOT, &[b]);
            (b, c1)
        }, (108.0, 8.0), (100.0, 0.0)),
        ("33b_flex1_plus_cover_pct100_ar2", |tx| {
            let (b, c1, inner, cover) = (tx.create(), tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b).position(Position::Fixed).inset_left(px(0.0)).inset_top(px(0.0)).flex_direction(FlexDirection::Column);
            pad(tx, b, 4.0);
            tx.edit::<Layout>(c1).flex_direction(FlexDirection::Column).width(px(100.0)).flex_basis(px(0.0)).min_height(px(0.0)).flex_grow(1.0);
            tx.edit::<Layout>(inner).width(px(100.0)).height(px(60.0)).flex_shrink(0.0);
            tx.edit::<Layout>(cover).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.set_children(c1, &[inner]);
            tx.set_children(b, &[c1, cover]);
            tx.set_children(NodeId::ROOT, &[b]);
            (b, c1)
        }, (108.0, 58.0), (100.0, 0.0)),
        // Pass-1 #10: indefinite-height row container + `min-height: 50; ar: 2` + col `min-height: 50; ar: 2`.
        ("34_row_container_ar2", |tx| {
            let (b, sib, c, inner) = (tx.create(), tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b).position(Position::Fixed).inset_left(px(0.0)).inset_top(px(0.0)).flex_direction(FlexDirection::Row);
            pad(tx, b, 4.0);
            tx.edit::<Layout>(sib).width(px(30.0)).height(px(100.0)).flex_shrink(0.0);
            tx.edit::<Layout>(c).flex_direction(FlexDirection::Column).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.edit::<Layout>(inner).width(px(20.0)).height(px(10.0)).flex_shrink(0.0);
            tx.set_children(c, &[inner]);
            tx.set_children(b, &[sib, c]);
            tx.set_children(NodeId::ROOT, &[b]);
            (b, c)
        }, (58.0, 108.0), (20.0, 100.0)),
        ("35_row_minh50_ar2", |tx| {
            let (b, sib, c) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b).position(Position::Fixed).inset_left(px(0.0)).inset_top(px(0.0)).flex_direction(FlexDirection::Row);
            pad(tx, b, 4.0);
            tx.edit::<Layout>(sib).width(px(30.0)).height(px(100.0)).flex_shrink(0.0);
            tx.edit::<Layout>(c).min_height(px(50.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.set_children(b, &[sib, c]);
            tx.set_children(NodeId::ROOT, &[b]);
            (b, c)
        }, (138.0, 108.0), (100.0, 100.0)),
        ("36_col_pct100_minh50_ar2", |tx| {
            let (b, _, c) = fixed_col_box(tx, 60.0, 30.0);
            tx.edit::<Layout>(c).width(Length::percent(100.0)).min_height(px(50.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            (b, c)
        }, (108.0, 88.0), (100.0, 50.0)),
        // Pass-1 #9: stretched row `flex-grow: 1; ar: 2` under fit-content column.
        ("37_stretched_row_grow_ar2", |tx| {
            let (b, _, rw) = fixed_col_box(tx, 100.0, 30.0);
            let c = tx.create();
            tx.edit::<Layout>(rw).flex_direction(FlexDirection::Row).flex_shrink(0.0);
            tx.edit::<Layout>(c).flex_grow(1.0).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.set_children(rw, &[c]);
            (b, c)
        }, (108.0, 88.0), (100.0, 50.0)),
        // Pass-1 #6: nested `min-width: 50%` fit-content column -> `width: 100%; ar: 2`.
        ("38_nested_minw50_pct100_ar2", |tx| {
            let (outer, _, inner) = fixed_col_box(tx, 200.0, 20.0);
            let (sib_i, ic) = (tx.create(), tx.create());
            tx.edit::<Layout>(inner).flex_direction(FlexDirection::Column).align_self(AlignSelf::FlexStart).min_width(Length::percent(50.0)).flex_shrink(0.0);
            pad(tx, inner, 4.0);
            tx.edit::<Layout>(sib_i).width(px(30.0)).height(px(20.0)).flex_shrink(0.0);
            tx.edit::<Layout>(ic).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.set_children(inner, &[sib_i, ic]);
            (outer, ic)
        }, (208.0, 102.0), (92.0, 46.0)),
    ];

    for &(name, build, exp_box, exp_cover) in cases {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let mut tx = store.tx();
        let (b, c) = build(&mut tx);
        tx.commit_into(&mut changes);
        let mut layout = TaffyStoreLayout::new();
        layout.sync_changes(&store, &changes);
        assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!((rect_wh(&layout, b), rect_wh(&layout, c)), (exp_box, exp_cover), "case {name}");
    }
}

/// Regression for Pass-1 P1 #3: `LeafMeasureHook` replaced elements (`Image`/`Svg`/`Video`)
/// must not receive speculative cross-axis stretch in indefinite-width columns (`36a`/`36b`) or
/// indefinite-height rows (`37`).
#[test]
fn leaf_measure_hook_replaced_elements_ignore_speculative_cross_stretch() {
    struct FixedReplaced(f32, f32);
    impl LeafMeasureHook for FixedReplaced {
        fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
            replaced_intrinsic_size(self.0, self.1, ctx.known_dimensions, ctx.aspect_ratio)
        }
    }

    // 36a (no explicit aspect-ratio) & 36b (explicit aspect-ratio: 2.0) in auto-width column.
    for explicit_ar in [None, Some(2.0)] {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c) = {
            let mut tx = store.tx();
            let (b, _, c) = fixed_col_box(&mut tx, 100.0, 30.0);
            tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(explicit_ar).flex_shrink(0.0);
            tx.edit::<Visual>(c).opacity(1.0);
            tx.commit_into(&mut changes);
            (b, c)
        };
        let mut layout = TaffyStoreLayout::new();
        layout.register_measure_hook(Visual::slot(), Arc::new(FixedReplaced(40.0, 20.0)));
        layout.sync_changes(&store, &changes);
        assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!((rect_wh(&layout, b), rect_wh(&layout, c)), ((108.0, 88.0), (100.0, 50.0)), "ar={explicit_ar:?}");
    }

    // 37: replaced leaf 20x10 in auto-height fixed row (both `stretch` and `flex-start`).
    for (align, exp_c) in [(AlignItems::Stretch, (20.0, 100.0)), (AlignItems::FlexStart, (20.0, 10.0))] {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c) = {
            let mut tx = store.tx();
            let (b, sib, c) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b).position(Position::Fixed).inset_left(px(0.0)).inset_top(px(0.0)).flex_direction(FlexDirection::Row).align_items(align);
            pad(&mut tx, b, 4.0);
            tx.edit::<Layout>(sib).width(px(30.0)).height(px(100.0)).flex_shrink(0.0);
            tx.edit::<Layout>(c).flex_shrink(0.0);
            tx.edit::<Visual>(c).opacity(1.0);
            tx.set_children(b, &[sib, c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, c)
        };
        let mut layout = TaffyStoreLayout::new();
        layout.register_measure_hook(Visual::slot(), Arc::new(FixedReplaced(20.0, 10.0)));
        layout.sync_changes(&store, &changes);
        assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!((rect_wh(&layout, b), rect_wh(&layout, c)), ((58.0, 108.0), exp_c), "align={align:?}");
    }
}

/// Regression for Pass-1 P1 #8 (`Probe 2C`) + P3 #14: nested auto-height flex row inside an
/// auto-height flex row must match Chrome (`gp=(30,200), p=(0,200), c=(400,200)`), and an OOF
/// fixed-height box inside an auto-height row must not inherit `parent_cross_indefinite`.
#[test]
fn nested_auto_height_flex_row_and_oof_descendant_match_chrome() {
    let vp = Viewport { width: 1000.0, height: 300.0, scale_factor: 1.0 };
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let (gp, p, c, oof, oof_c) = {
        let mut tx = store.tx();
        let (gp, sg, p, c, oof, oof_c) = (tx.create(), tx.create(), tx.create(), tx.create(), tx.create(), tx.create());
        tx.edit::<Layout>(gp).position(Position::Fixed).inset_left(px(0.0)).inset_top(px(0.0)).flex_direction(FlexDirection::Row);
        tx.edit::<Layout>(sg).width(px(30.0)).height(px(200.0)).flex_shrink(0.0);
        tx.edit::<Layout>(p).flex_direction(FlexDirection::Row).flex_shrink(0.0);
        tx.edit::<Layout>(c).height(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
        tx.edit::<Layout>(oof).position(Position::Absolute).inset_left(px(0.0)).inset_top(px(0.0)).height(px(60.0)).flex_direction(FlexDirection::Row);
        tx.edit::<Layout>(oof_c).height(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
        tx.set_children(oof, &[oof_c]);
        tx.set_children(p, &[c]);
        tx.set_children(gp, &[sg, p, oof]);
        tx.set_children(NodeId::ROOT, &[gp]);
        tx.commit_into(&mut changes);
        (gp, p, c, oof, oof_c)
    };
    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, vp));
    assert_eq!(rect_wh(&layout, gp), (30.0, 200.0));
    assert_eq!(rect_wh(&layout, p), (0.0, 200.0));
    assert_eq!(rect_wh(&layout, c), (400.0, 200.0));
    assert_eq!(rect_wh(&layout, oof), (120.0, 60.0));
    assert_eq!(rect_wh(&layout, oof_c), (120.0, 60.0));
}

/// Wrapping text inside an auto-width abspos column re-measures at the settled width
/// (DioxusLabs/taffy#1299 case 4: 160x64, not 160x176).
#[test]
fn wrapping_text_remeasures_at_settled_width_in_auto_width_column() {
    struct WordWrapMeasurer;
    impl TextMeasurer for WordWrapMeasurer {
        fn measure(&self, text: &str, _style: &TextStyle<&str>, max_width: Option<f32>) -> (f32, f32) {
            let words = text.split_whitespace().count().max(1) as f32;
            let (word_w, line_h) = (45.0f32, 16.0f32);
            match max_width {
                Some(limit) if limit > 0.0 => {
                    let per_line = (limit / word_w).floor().max(1.0);
                    let lines = (words / per_line).ceil().max(1.0);
                    ((words.min(per_line) * word_w), lines * line_h)
                }
                Some(_) => (word_w, words * line_h),
                None => (words * word_w, line_h),
            }
        }
    }
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let (abs, txt) = {
        let mut tx = store.tx();
        let (cb, abs, sib, txt) = (tx.create(), tx.create(), tx.create(), tx.create());
        tx.edit::<Layout>(cb).position(Position::Relative).width(px(0.0)).height(px(100.0));
        tx.edit::<Layout>(abs).position(Position::Absolute).inset_left(px(0.0)).inset_top(px(0.0)).flex_direction(FlexDirection::Column);
        tx.edit::<Layout>(sib).width(px(160.0)).height(px(0.0)).flex_shrink(0.0);
        tx.edit::<TextContent>(txt).text("w w w w w w w w w w w");
        tx.edit::<Layout>(txt).flex_shrink(0.0);
        tx.set_children(abs, &[sib, txt]);
        tx.set_children(cb, &[abs]);
        tx.set_children(NodeId::ROOT, &[cb]);
        tx.commit_into(&mut changes);
        (abs, txt)
    };
    let mut layout = TaffyStoreLayout::new();
    layout.set_text_measurer(Arc::new(WordWrapMeasurer));
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
    assert_eq!(rect_wh(&layout, abs), (160.0, 64.0));
    assert_eq!(rect_wh(&layout, txt), (160.0, 64.0));
}

/// Deeply nested `align-items: flex-start` auto-width columns stay linear and clean/paint-only
/// frames allocate zero bytes.
#[test]
fn deeply_nested_auto_width_columns_stay_fast_and_clean_frames_zero_alloc() {
    let depth = 20usize;
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let (top, cover) = {
        let mut tx = store.tx();
        let mut parent = NodeId::ROOT;
        tx.edit::<Layout>(parent).flex_direction(FlexDirection::Column).align_items(AlignItems::FlexStart);
        let mut top = NodeId::NULL;
        for i in 0..depth {
            let c = tx.create();
            tx.edit::<Layout>(c).flex_direction(FlexDirection::Column).align_items(AlignItems::FlexStart).flex_shrink(0.0);
            pad(&mut tx, c, 2.0);
            tx.set_children(parent, &[c]);
            if i == 0 { top = c; }
            parent = c;
        }
        let (sib, cover) = (tx.create(), tx.create());
        tx.edit::<Layout>(sib).width(px(100.0)).height(px(30.0)).flex_shrink(0.0);
        tx.edit::<Layout>(cover).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
        tx.edit::<Visual>(cover).opacity(1.0);
        tx.set_children(parent, &[sib, cover]);
        tx.commit_into(&mut changes);
        (top, cover)
    };
    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
    let pad_sum = 4.0 * depth as f32;
    assert_eq!(rect_wh(&layout, top), (100.0 + pad_sum, 80.0 + pad_sum));
    assert_eq!(rect_wh(&layout, cover), (100.0, 50.0));

    // Warm up `paint_changes` scratch buffers with one paint-only frame before measuring allocs.
    let mut paint_changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(cover).opacity(0.9);
        tx.commit_into(&mut paint_changes);
        layout.sync_changes(&store, &paint_changes);
        assert!(!layout.compute_layout(&store, NodeId::ROOT, VP));
    }
    let (_, allocs) = count_allocs(|| {
        for i in 0..8u8 {
            let mut tx = store.tx();
            tx.edit::<Visual>(cover).opacity(0.5 + f32::from(i) * 0.01);
            tx.commit_into(&mut paint_changes);
            layout.sync_changes(&store, &paint_changes);
            assert!(!layout.compute_layout(&store, NodeId::ROOT, VP));
        }
    });
    assert_eq!(allocs, 0, "paint-only frames must allocate 0 bytes");
}
