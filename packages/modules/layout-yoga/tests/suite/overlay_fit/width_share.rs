//! Wave 12F-1 cross-engine parity (Taffy == Yoga == Chrome) and Pass-1 adversarial regressions
//! covering `#3` (replaced hooks), `#4` (closed -> open hoist resync), `#5` (`B3c` nested
//! fit-content inside widened overlay), `#6` (`02` multi-level `min-width: 50%`), `#7` (`B3d`
//! combined deferred-height + deferred-width + active interaction), `#9` (`33` row grow + `35`
//! `calc`), `#10` (`17` row container + `18` `min-height: 50`), and `#12` (dirty-frame zero-alloc).

use std::sync::Arc;

use nativeview_engine::Viewport;
use nativeview_layout::{
    LaidOutScene, LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine, TaffyStoreLayout,
    replaced_intrinsic_size,
};
use nativeview_layout_yoga::YogaLayoutEngine;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable, RowPatch, Transaction};
use nativeview_tables::interaction::{FocusModality, InteractionState};
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{
    AlignItems, AlignSelf, BoxSizing, CalcExpr, CalcOp, CalcTable, DebugId, FlexDirection,
    Interaction, Layout, Overlay, OverlayFlags, OverlayLayer, OverlayPlacement, Position,
    Responsive, Visual, calc_field,
};
use nativeview_test_support::count_allocs;

use crate::require::require_yoga_or_skip;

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

fn fixed_col(tx: &mut Transaction<'_>) -> (NodeId, NodeId) {
    let (b, sib, cover) = (tx.create(), tx.create(), tx.create());
    tx.edit::<Layout>(b)
        .position(Position::Fixed)
        .inset_left(px(0.0))
        .inset_top(px(0.0))
        .flex_direction(FlexDirection::Column);
    pad(tx, b, 4.0);
    tx.edit::<Layout>(sib).width(px(100.0)).height(px(30.0)).flex_shrink(0.0);
    tx.set_children(b, &[sib, cover]);
    tx.set_children(NodeId::ROOT, &[b]);
    (b, cover)
}

#[test]
fn share_of_width_in_content_sized_box_matches_chrome_on_taffy_and_yoga() {
    if !require_yoga_or_skip() {
        return;
    }
    type Build = fn(&mut Transaction<'_>) -> (NodeId, NodeId);
    type ParityCase = (&'static str, Build, (f32, f32), (f32, f32));
    let cases: &[ParityCase] = &[
        ("fixed_col_pct100_ar2", |tx| {
            let (b, c) = fixed_col(tx);
            tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            (b, c)
        }, (108.0, 88.0), (100.0, 50.0)),
        ("fixed_col_pct50_ar2", |tx| {
            let (b, c) = fixed_col(tx);
            tx.edit::<Layout>(c).width(Length::percent(50.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            (b, c)
        }, (108.0, 63.0), (50.0, 25.0)),
        ("fixed_col_auto_stretch_ar2", |tx| {
            let (b, c) = fixed_col(tx);
            tx.edit::<Layout>(c).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            (b, c)
        }, (108.0, 88.0), (100.0, 50.0)),
        ("fixed_col_container_child_pct100_ar2", |tx| {
            let (b, c) = fixed_col(tx);
            let inner = tx.create();
            tx.edit::<Layout>(c).flex_direction(FlexDirection::Column).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.edit::<Layout>(inner).width(px(20.0)).height(px(10.0)).flex_shrink(0.0);
            tx.set_children(c, &[inner]);
            (b, c)
        }, (108.0, 88.0), (100.0, 50.0)),
        ("fixed_col_nested_pct100_then_pct100_ar2", |tx| {
            let (b, wrap) = fixed_col(tx);
            let c = tx.create();
            tx.edit::<Layout>(wrap).flex_direction(FlexDirection::Column).width(Length::percent(100.0)).flex_shrink(0.0);
            pad(tx, wrap, 5.0);
            tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.set_children(wrap, &[c]);
            (b, c)
        }, (108.0, 93.0), (90.0, 45.0)),
        ("inflow_col_flexstart_col_pct100_ar2", |tx| {
            let (b, c) = fixed_col(tx);
            tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Column).align_items(AlignItems::FlexStart);
            tx.edit::<Layout>(b).position(Position::Static);
            tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            (b, c)
        }, (108.0, 88.0), (100.0, 50.0)),
        ("inflow_row_flexstart_col_pct100_ar2", |tx| {
            let (b, c) = fixed_col(tx);
            tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Row).align_items(AlignItems::FlexStart);
            tx.edit::<Layout>(b).position(Position::Static);
            tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            (b, c)
        }, (108.0, 88.0), (100.0, 50.0)),
        ("absolute_col_pct100_ar2", |tx| {
            let (b, c) = fixed_col(tx);
            tx.edit::<Layout>(b).position(Position::Absolute);
            tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            (b, c)
        }, (108.0, 88.0), (100.0, 50.0)),
        ("fixed_col_box_min_width_160_pct100_ar2", |tx| {
            let (b, c) = fixed_col(tx);
            tx.edit::<Layout>(b).min_width(px(160.0));
            tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            (b, c)
        }, (160.0, 114.0), (152.0, 76.0)),
        ("fixed_col_box_max_width_80_pct100_ar2", |tx| {
            let (b, c) = fixed_col(tx);
            tx.edit::<Layout>(b).max_width(px(80.0));
            tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            (b, c)
        }, (80.0, 74.0), (72.0, 36.0)),
        ("fixed_col_cover_min_width_140", |tx| {
            let (b, c) = fixed_col(tx);
            tx.edit::<Layout>(c).width(Length::percent(100.0)).min_width(px(140.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            (b, c)
        }, (148.0, 108.0), (140.0, 70.0)),
        ("fixed_col_cover_border_box", |tx| {
            let (b, c) = fixed_col(tx);
            tx.edit::<Layout>(c).box_sizing(BoxSizing::BorderBox).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            pad(tx, c, 6.0);
            tx.edit::<Visual>(c).border_width(2.0);
            (b, c)
        }, (108.0, 88.0), (100.0, 50.0)),
        ("fixed_col_pct_padding_top_50", |tx| {
            let (b, c) = fixed_col(tx);
            tx.edit::<Layout>(c).width(Length::percent(100.0)).padding_top(Length::percent(50.0)).flex_shrink(0.0);
            (b, c)
        }, (108.0, 88.0), (100.0, 50.0)),
        ("fixed_row_auto_h_pct100_ar2", |tx| {
            let (b, sib, c) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b).position(Position::Fixed).inset_left(px(0.0)).inset_top(px(0.0)).flex_direction(FlexDirection::Row);
            pad(tx, b, 4.0);
            tx.edit::<Layout>(sib).width(px(30.0)).height(px(100.0)).flex_shrink(0.0);
            tx.edit::<Layout>(c).height(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.set_children(b, &[sib, c]);
            tx.set_children(NodeId::ROOT, &[b]);
            (b, c)
        }, (38.0, 108.0), (0.0, 0.0)),
        ("fixed_row_auto_h_stretch_ar2", |tx| {
            let (b, sib, c) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b).position(Position::Fixed).inset_left(px(0.0)).inset_top(px(0.0)).flex_direction(FlexDirection::Row);
            pad(tx, b, 4.0);
            tx.edit::<Layout>(sib).width(px(30.0)).height(px(100.0)).flex_shrink(0.0);
            tx.edit::<Layout>(c).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.set_children(b, &[sib, c]);
            tx.set_children(NodeId::ROOT, &[b]);
            (b, c)
        }, (38.0, 108.0), (0.0, 100.0)),
        // Pass-1 #9 (`33` & `35`): stretched-row `flex-grow > 0` + `ar`, and `calc(100% - 10px)`.
        ("33_stretched_row_grow_ar2", |tx| {
            let (b, rw) = fixed_col(tx);
            let c = tx.create();
            tx.edit::<Layout>(rw).flex_direction(FlexDirection::Row).flex_shrink(0.0);
            tx.edit::<Layout>(c).flex_grow(1.0).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.set_children(rw, &[c]);
            (b, c)
        }, (108.0, 88.0), (100.0, 50.0)),
        ("35_calc_pct_minus_10_ar2", |tx| {
            let (b, c) = fixed_col(tx);
            let mut table = CalcTable::new();
            table.set(calc_field::WIDTH, CalcExpr::new([CalcOp::Pct(100.0), CalcOp::Px(10.0), CalcOp::Sub]));
            tx.edit::<Layout>(c).calc_exprs(Some(&table)).width(Length::calc(calc_field::WIDTH)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            (b, c)
        }, (108.0, 83.0), (90.0, 45.0)),
        // Pass-1 #10 (`17` & `18`): indefinite-height row container + `min-height: 50; ar: 2`.
        ("17_fixed_row_container_ar2", |tx| {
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
        ("18_fixed_row_minh50_ar2", |tx| {
            let (b, sib, c) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b).position(Position::Fixed).inset_left(px(0.0)).inset_top(px(0.0)).flex_direction(FlexDirection::Row);
            pad(tx, b, 4.0);
            tx.edit::<Layout>(sib).width(px(30.0)).height(px(100.0)).flex_shrink(0.0);
            tx.edit::<Layout>(c).min_height(px(50.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.set_children(b, &[sib, c]);
            tx.set_children(NodeId::ROOT, &[b]);
            (b, c)
        }, (138.0, 108.0), (100.0, 100.0)),
        // Pass-1 #6 (`02`): multi-level nested `min-width: 50%` fit-content box -> `100%; ar: 2`.
        ("02_nested_min_width_50_pct100_ar2", |tx| {
            let (outer, sib_o, inner, sib_i, ic) = (tx.create(), tx.create(), tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(outer).position(Position::Fixed).inset_left(px(0.0)).inset_top(px(0.0)).flex_direction(FlexDirection::Column);
            pad(tx, outer, 4.0);
            tx.edit::<Layout>(sib_o).width(px(200.0)).height(px(20.0)).flex_shrink(0.0);
            tx.edit::<Layout>(inner).flex_direction(FlexDirection::Column).align_self(AlignSelf::FlexStart).min_width(Length::percent(50.0)).flex_shrink(0.0);
            pad(tx, inner, 4.0);
            tx.edit::<Layout>(sib_i).width(px(30.0)).height(px(20.0)).flex_shrink(0.0);
            tx.edit::<Layout>(ic).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.set_children(inner, &[sib_i, ic]);
            tx.set_children(outer, &[sib_o, inner]);
            tx.set_children(NodeId::ROOT, &[outer]);
            (outer, ic)
        }, (208.0, 102.0), (92.0, 46.0)),
    ];

    let mut failures = Vec::new();
    for &(name, build, exp_box, exp_cover) in cases {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let mut tx = store.tx();
        let (b, cover) = build(&mut tx);
        tx.commit_into(&mut changes);

        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        let (tb, tc) = (taffy.layout_of(b).expect("tb"), taffy.layout_of(cover).expect("tc"));

        let mut yoga = YogaLayoutEngine::new().expect("yoga");
        yoga.sync_changes(&store, &changes);
        assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
        let (yb, yc) = (yoga.layout_of(b).expect("yb"), yoga.layout_of(cover).expect("yc"));

        if ((tb.width, tb.height), (tc.width, tc.height)) != (exp_box, exp_cover) {
            failures.push(format!("taffy {name}: got (({}, {}), ({}, {})) expected ({exp_box:?}, {exp_cover:?})", tb.width, tb.height, tc.width, tc.height));
        }
        if ((yb.width, yb.height), (yc.width, yc.height)) != (exp_box, exp_cover) {
            failures.push(format!("yoga {name}: got (({}, {}), ({}, {})) expected ({exp_box:?}, {exp_cover:?})", yb.width, yb.height, yc.width, yc.height));
        }
    }
    assert!(failures.is_empty(), "parity mismatches:\n{}", failures.join("\n"));

    // Content-box `width: 100%; aspect-ratio: 2` settles the fit-content width (`108` / `116`)
    // identically on both engines (Taffy also matches Chrome's exact content-box ratio height `66`;
    // upstream Yoga applies `aspectRatio` to border-box width `116 / 2 = 58`).
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let (b, cover) = {
        let mut tx = store.tx();
        let (b, c) = fixed_col(&mut tx);
        tx.edit::<Layout>(c).box_sizing(BoxSizing::ContentBox).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
        pad(&mut tx, c, 6.0);
        tx.edit::<Visual>(c).border_width(2.0);
        tx.commit_into(&mut changes);
        (b, c)
    };
    let mut taffy = TaffyStoreLayout::new();
    taffy.sync_changes(&store, &changes);
    assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
    let (tb, tc) = (taffy.layout_of(b).expect("tb"), taffy.layout_of(cover).expect("tc"));
    assert_eq!(((tb.width, tb.height), (tc.width, tc.height)), ((108.0, 104.0), (116.0, 66.0)));
    let mut yoga = YogaLayoutEngine::new().expect("yoga");
    yoga.sync_changes(&store, &changes);
    assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
    let (yb, yc) = (yoga.layout_of(b).expect("yb"), yoga.layout_of(cover).expect("yc"));
    assert_eq!((yb.width, yc.width), (108.0, 116.0));
}

/// Regressions for Pass-1 P1 #4 (closed -> open -> closed hoist resync), P1 #5 (`B3c` nested
/// fit-content box inside a widened overlay), and overlay widening/narrowing parity.
#[test]
fn overlay_hoist_transitions_and_nested_fit_content_widening_match_on_taffy_and_yoga() {
    if !require_yoga_or_skip() {
        return;
    }
    // 1. P1 #4: Overlay created CLOSED inside a fixed-width DOM parent, then opened -> must settle
    //    to `108 x 88` (`cover = 100 x 50`), NOT leak `402 x 235`!
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let (anchor, menu, row, cover) = {
        let mut tx = store.tx();
        let (wrap, anchor, menu, row, cover) = (tx.create(), tx.create(), tx.create(), tx.create(), tx.create());
        tx.edit::<Layout>(wrap).width(px(300.0)).height(px(300.0)).flex_direction(FlexDirection::Column);
        tx.edit::<DebugId>(anchor).id("anchor");
        tx.edit::<Layout>(anchor).position(Position::Absolute).inset_left(px(20.0)).inset_top(px(100.0)).width(px(20.0)).height(px(44.0));
        tx.edit::<Layout>(menu).flex_direction(FlexDirection::Column);
        pad(&mut tx, menu, 4.0);
        tx.edit::<Overlay>(menu)
            .layer(OverlayLayer::Menu)
            .anchor_id("anchor")
            .placement(OverlayPlacement::BottomStart)
            .offset_px(4.0)
            .viewport_padding_px(8.0)
            .options(OverlayFlags::FLIP | OverlayFlags::SHIFT | OverlayFlags::AUTO_SIZE); // CLOSED initially!
        tx.edit::<Layout>(row).width(px(100.0)).height(px(30.0)).flex_shrink(0.0);
        tx.edit::<Layout>(cover).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
        tx.set_children(menu, &[row, cover]);
        tx.set_children(wrap, &[menu]);
        tx.set_children(NodeId::ROOT, &[anchor, wrap]);
        tx.commit_into(&mut changes);
        (anchor, menu, row, cover)
    };
    let mut taffy = LaidOutScene::new(TaffyStoreLayout::new());
    let mut yoga = LaidOutScene::new(YogaLayoutEngine::new().expect("yoga"));
    taffy.set_viewport(VP);
    yoga.set_viewport(VP);
    taffy.commit_frame(&store, &changes);
    yoga.commit_frame(&store, &changes);
    assert!(taffy.open_overlays().is_empty() && yoga.open_overlays().is_empty());

    // Open overlay, then widen anchor, then narrow back, then close and re-open.
    let open_flags = OverlayFlags::OPEN | OverlayFlags::FLIP | OverlayFlags::SHIFT | OverlayFlags::AUTO_SIZE;
    for (label, open, anchor_w, exp) in [
        ("opened", true, 20.0, Some(((108.0, 88.0), (100.0, 50.0)))),
        ("widened", true, 208.0, Some(((208.0, 138.0), (200.0, 100.0)))),
        ("narrowed", true, 20.0, Some(((108.0, 88.0), (100.0, 50.0)))),
        ("closed", false, 20.0, None),
        ("reopened", true, 20.0, Some(((108.0, 88.0), (100.0, 50.0)))),
    ] {
        let mut tx = store.tx();
        tx.edit::<Layout>(anchor).width(px(anchor_w));
        tx.edit::<Overlay>(menu).options(if open { open_flags } else { OverlayFlags::FLIP | OverlayFlags::SHIFT | OverlayFlags::AUTO_SIZE });
        tx.commit_into(&mut changes);
        taffy.commit_frame(&store, &changes);
        yoga.commit_frame(&store, &changes);
        assert_eq!(yoga.open_overlays(), taffy.open_overlays(), "{label} open_overlays");
        if let Some((exp_m, exp_c)) = exp {
            let (tm, tc) = (taffy.layout_of(menu).expect("tm"), taffy.layout_of(cover).expect("tc"));
            let (ym, yc) = (yoga.layout_of(menu).expect("ym"), yoga.layout_of(cover).expect("yc"));
            assert_eq!(((tm.width, tm.height), (tc.width, tc.height)), (exp_m, exp_c), "taffy {label}");
            assert_eq!(((ym.width, ym.height), (yc.width, yc.height)), (exp_m, exp_c), "yoga {label}");
        }
    }
    let _ = row;

    // 2. P1 #5 (`B3c`): Widened overlay containing nested fit-content box `inner (min-width: 50%)`
    //    -> `ic (width: 100%; ar: 2)` must converge to `menu=208x102, inner=100x74, ic=92x46`!
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let (menu, inner, ic) = {
        let mut tx = store.tx();
        let (anchor, menu, sib_o, inner, sib_i, ic) = (tx.create(), tx.create(), tx.create(), tx.create(), tx.create(), tx.create());
        tx.edit::<DebugId>(anchor).id("anchor");
        tx.edit::<Layout>(anchor).position(Position::Absolute).inset_left(px(20.0)).inset_top(px(100.0)).width(px(208.0)).height(px(44.0));
        tx.edit::<Layout>(menu).flex_direction(FlexDirection::Column);
        pad(&mut tx, menu, 4.0);
        tx.edit::<Overlay>(menu)
            .layer(OverlayLayer::Menu)
            .anchor_id("anchor")
            .placement(OverlayPlacement::BottomStart)
            .offset_px(4.0)
            .viewport_padding_px(8.0)
            .options(open_flags);
        tx.edit::<Layout>(sib_o).width(px(100.0)).height(px(20.0)).flex_shrink(0.0);
        tx.edit::<Layout>(inner).flex_direction(FlexDirection::Column).align_self(AlignSelf::FlexStart).min_width(Length::percent(50.0)).flex_shrink(0.0);
        pad(&mut tx, inner, 4.0);
        tx.edit::<Layout>(sib_i).width(px(30.0)).height(px(20.0)).flex_shrink(0.0);
        tx.edit::<Layout>(ic).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
        tx.set_children(inner, &[sib_i, ic]);
        tx.set_children(menu, &[sib_o, inner]);
        tx.set_children(NodeId::ROOT, &[anchor, menu]);
        tx.commit_into(&mut changes);
        (menu, inner, ic)
    };
    let mut taffy = LaidOutScene::new(TaffyStoreLayout::new());
    let mut yoga = LaidOutScene::new(YogaLayoutEngine::new().expect("yoga"));
    taffy.set_viewport(VP);
    yoga.set_viewport(VP);
    taffy.commit_frame(&store, &changes);
    yoga.commit_frame(&store, &changes);
    for (eng, m, i, c) in [
        ("taffy", taffy.layout_of(menu).expect("m"), taffy.layout_of(inner).expect("i"), taffy.layout_of(ic).expect("c")),
        ("yoga", yoga.layout_of(menu).expect("m"), yoga.layout_of(inner).expect("i"), yoga.layout_of(ic).expect("c")),
    ] {
        assert_eq!((m.width, m.height), (208.0, 102.0), "{eng} B3c menu");
        assert_eq!((i.width, i.height), (100.0, 74.0), "{eng} B3c inner");
        assert_eq!((c.width, c.height), (92.0, 46.0), "{eng} B3c ic");
    }
}

/// Regressions for Pass-1 P1 #7 (`B3d` combined `deferred_stretch_host` and `deferred_width_host`
/// with active `interaction` state rules), P1 #3 (`LeafMeasureHook` replaced elements on Yoga),
/// and P2 #12 (Yoga dirty sibling-width frames allocate 0 bytes).
#[test]
fn combined_deferred_h_w_interaction_replaced_hooks_and_dirty_zero_alloc_on_yoga() {
    if !require_yoga_or_skip() {
        return;
    }
    // 1. P1 #7 (`B3d`): `outer (auto-w col)` -> `row (auto-h)` -> `[tall (50x100), sc (flex-grow: 1)]`
    //    -> `[ph (width: 100%; height: 50%), pw (width: 100%; ar: 2)]`, plus `:focus` padding on `sc`
    //    to prove `interaction` is preserved across combined deferred-h + deferred-w subtree passes.
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let (outer, row, sc, ph, pw) = {
        let mut tx = store.tx();
        let (outer, so, row, tall, sc, ph, pw) = (
            tx.create(), tx.create(), tx.create(), tx.create(), tx.create(), tx.create(), tx.create(),
        );
        tx.edit::<Layout>(outer).position(Position::Fixed).inset_left(px(0.0)).inset_top(px(0.0)).flex_direction(FlexDirection::Column);
        pad(&mut tx, outer, 4.0);
        tx.edit::<Layout>(so).width(px(200.0)).height(px(20.0)).flex_shrink(0.0);
        tx.edit::<Layout>(row).flex_direction(FlexDirection::Row).flex_shrink(0.0);
        tx.edit::<Layout>(tall).width(px(50.0)).height(px(100.0)).flex_shrink(0.0);
        tx.edit::<Layout>(sc).flex_direction(FlexDirection::Column).flex_grow(1.0);
        tx.edit::<Interaction>(sc).focusable(true).tab_index(Some(0));
        let mut patch = RowPatch::new();
        patch.set(Layout::PADDING_LEFT, px(10.0));
        patch.set(Layout::PADDING_RIGHT, px(10.0));
        let rules = StyleRules::new(vec![StyleRule::new(RulePredicate::state(InteractionState::FOCUS), patch)]);
        tx.edit::<Responsive>(sc).style_rules(Some(&rules));
        tx.edit::<Layout>(ph).width(Length::percent(100.0)).height(Length::percent(50.0)).flex_shrink(0.0);
        tx.edit::<Layout>(pw).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
        tx.set_children(sc, &[ph, pw]);
        tx.set_children(row, &[tall, sc]);
        tx.set_children(outer, &[so, row]);
        tx.set_children(NodeId::ROOT, &[outer]);
        tx.commit_into(&mut changes);
        (outer, row, sc, ph, pw)
    };
    let mut taffy = LaidOutScene::new(TaffyStoreLayout::new());
    let mut yoga = LaidOutScene::new(YogaLayoutEngine::new().expect("yoga"));
    taffy.set_viewport(VP);
    yoga.set_viewport(VP);
    taffy.commit_frame(&store, &changes);
    yoga.commit_frame(&store, &changes);
    for (label, id, exp) in [
        ("outer", outer, (208.0, 128.0)),
        ("row", row, (200.0, 100.0)),
        ("sc", sc, (150.0, 100.0)),
        ("ph", ph, (150.0, 50.0)),
        ("pw", pw, (150.0, 75.0)),
    ] {
        let tr = taffy.layout_of(id).expect("t");
        let yr = yoga.layout_of(id).expect("y");
        assert_eq!((tr.width, tr.height), exp, "taffy B3d unfocused {label}");
        assert_eq!((yr.width, yr.height), exp, "yoga B3d unfocused {label}");
    }
    let _ = taffy.set_focus_in_store(&store, Some(sc), FocusModality::Keyboard);
    let _ = yoga.set_focus_in_store(&store, Some(sc), FocusModality::Keyboard);
    taffy.commit_frame(&store, &ChangeSet::default());
    yoga.commit_frame(&store, &ChangeSet::default());
    for (label, id, exp) in [
        ("outer", outer, (208.0, 128.0)),
        ("sc", sc, (150.0, 100.0)),
        ("ph", ph, (130.0, 50.0)),
        ("pw", pw, (130.0, 65.0)),
    ] {
        let tr = taffy.layout_of(id).expect("t");
        let yr = yoga.layout_of(id).expect("y");
        assert_eq!((tr.width, tr.height), exp, "taffy B3d focused {label}");
        assert_eq!((yr.width, yr.height), exp, "yoga B3d focused {label}");
    }

    // 2. P1 #3 (`36a`/`36b`/`37`): `LeafMeasureHook` replaced elements on both Taffy & Yoga.
    struct FixedReplaced(f32, f32);
    impl LeafMeasureHook for FixedReplaced {
        fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
            replaced_intrinsic_size(self.0, self.1, ctx.known_dimensions, ctx.aspect_ratio)
        }
    }
    for explicit_ar in [None, Some(2.0)] {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c) = {
            let mut tx = store.tx();
            let (b, c) = fixed_col(&mut tx);
            tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(explicit_ar).flex_shrink(0.0);
            tx.edit::<Visual>(c).opacity(1.0);
            tx.commit_into(&mut changes);
            (b, c)
        };
        let mut taffy = TaffyStoreLayout::new();
        let mut yoga = YogaLayoutEngine::new().expect("yoga");
        taffy.register_measure_hook(Visual::slot(), Arc::new(FixedReplaced(40.0, 20.0)));
        yoga.register_measure_hook(Visual::slot(), Arc::new(FixedReplaced(40.0, 20.0)));
        taffy.sync_changes(&store, &changes);
        yoga.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
        for (eng, br, cr) in [
            ("taffy", taffy.layout_of(b).expect("b"), taffy.layout_of(c).expect("c")),
            ("yoga", yoga.layout_of(b).expect("b"), yoga.layout_of(c).expect("c")),
        ] {
            assert_eq!(((br.width, br.height), (cr.width, cr.height)), ((108.0, 88.0), (100.0, 50.0)), "{eng} 36 ar={explicit_ar:?}");
        }
    }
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
        let mut taffy = TaffyStoreLayout::new();
        let mut yoga = YogaLayoutEngine::new().expect("yoga");
        taffy.register_measure_hook(Visual::slot(), Arc::new(FixedReplaced(20.0, 10.0)));
        yoga.register_measure_hook(Visual::slot(), Arc::new(FixedReplaced(20.0, 10.0)));
        taffy.sync_changes(&store, &changes);
        yoga.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
        for (eng, br, cr) in [
            ("taffy", taffy.layout_of(b).expect("b"), taffy.layout_of(c).expect("c")),
            ("yoga", yoga.layout_of(b).expect("b"), yoga.layout_of(c).expect("c")),
        ] {
            assert_eq!(((br.width, br.height), (cr.width, cr.height)), ((58.0, 108.0), exp_c), "{eng} 37 align={align:?}");
        }
    }

    // 3. P2 #12: Repeated dirty sibling-width frames on Yoga must allocate 0 bytes after warm-up.
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let (b, sib, cover) = {
        let mut tx = store.tx();
        let (b, sib, cover) = (tx.create(), tx.create(), tx.create());
        tx.edit::<Layout>(b).position(Position::Fixed).inset_right(px(0.0)).inset_bottom(px(0.0)).flex_direction(FlexDirection::Column);
        pad(&mut tx, b, 4.0);
        tx.edit::<Layout>(sib).width(px(100.0)).height(px(30.0)).flex_shrink(0.0);
        tx.edit::<Layout>(cover).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
        tx.set_children(b, &[sib, cover]);
        tx.set_children(NodeId::ROOT, &[b]);
        tx.commit_into(&mut changes);
        (b, sib, cover)
    };
    let mut yoga = YogaLayoutEngine::new().expect("yoga");
    yoga.sync_changes(&store, &changes);
    assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
    // Warm up one dirty pass so reusable scratch Vecs reach steady-state capacity.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(sib).width(px(160.0));
        tx.commit_into(&mut changes);
        yoga.sync_changes(&store, &changes);
        assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
    }
    let (_, allocs) = count_allocs(|| {
        for sib_w in [200.0f32, 60.0, 120.0, 100.0] {
            let mut tx = store.tx();
            tx.edit::<Layout>(sib).width(px(sib_w));
            tx.commit_into(&mut changes);
            yoga.sync_changes(&store, &changes);
            assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
            let br = yoga.layout_of(b).expect("b");
            let cr = yoga.layout_of(cover).expect("c");
            assert_eq!((br.width, br.height), (sib_w + 8.0, 38.0 + sib_w / 2.0));
            assert_eq!((cr.width, cr.height), (sib_w, sib_w / 2.0));
        }
    });
    assert_eq!(allocs, 0, "Yoga dirty fit-content frames must allocate 0 bytes, got {allocs}");
}
