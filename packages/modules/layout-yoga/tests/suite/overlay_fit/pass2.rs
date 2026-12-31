//! Pass-2 adversarial cross-engine parity regressions (Taffy == Yoga == Chrome Blink) covering
//! `P1-1`..`P1-9`, `P2-1`, `P2-2`, `P3-2`, `P3-3`, plus multi-level Yoga dirty-frame `0` allocs.

use std::sync::Arc;

use nativeview_engine::Viewport;
use nativeview_layout::{
    LaidOutScene, LeafMeasureContext, LeafMeasureHook, Size, SizeConstraints, StoreLayoutEngine,
    TaffyStoreLayout, replaced_intrinsic_size,
};
use nativeview_layout_yoga::YogaLayoutEngine;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable, RowPatch, Transaction};
use nativeview_tables::interaction::{FocusModality, InteractionState};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{
    AlignItems, CalcExpr, CalcOp, CalcTable, DebugId, Display, FlexDirection, Interaction, Layout,
    Overlay, OverlayFlags, OverlayLayer, OverlayPlacement, Position, Responsive, Visual,
    calc_field,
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

fn fixed_box(
    tx: &mut Transaction<'_>,
    dir: FlexDirection,
    sib_wh: (f32, f32),
) -> (NodeId, NodeId, NodeId) {
    let (b, sib, c) = (tx.create(), tx.create(), tx.create());
    tx.edit::<Layout>(b)
        .position(Position::Fixed)
        .inset_left(px(0.0))
        .inset_top(px(0.0))
        .flex_direction(dir);
    pad(tx, b, 4.0);
    tx.edit::<Layout>(sib).width(px(sib_wh.0)).height(px(sib_wh.1)).flex_shrink(0.0);
    tx.set_children(b, &[sib, c]);
    tx.set_children(NodeId::ROOT, &[b]);
    (b, sib, c)
}

struct FixedReplaced(f32, f32);
impl LeafMeasureHook for FixedReplaced {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        replaced_intrinsic_size(self.0, self.1, ctx.known_dimensions, ctx.aspect_ratio)
    }
}

fn wh(eng: &impl StoreLayoutEngine, id: NodeId) -> (f32, f32) {
    let r = eng.layout_of(id).expect("laid out");
    (r.width, r.height)
}

fn calc_sub_pct_px(pct: f32, sub_px: f32) -> CalcTable {
    let mut table = CalcTable::new();
    table.set(calc_field::WIDTH, CalcExpr::new([CalcOp::Pct(pct), CalcOp::Px(sub_px), CalcOp::Sub]));
    table
}

fn run_both(
    store: &NodeStore,
    changes: &ChangeSet,
    vp: Viewport,
    hook: Option<(f32, f32)>,
) -> (TaffyStoreLayout, YogaLayoutEngine) {
    let mut taffy = TaffyStoreLayout::new();
    let mut yoga = YogaLayoutEngine::new().expect("yoga");
    if let Some((w, h)) = hook {
        taffy.register_measure_hook(Visual::slot(), Arc::new(FixedReplaced(w, h)));
        yoga.register_measure_hook(Visual::slot(), Arc::new(FixedReplaced(w, h)));
    }
    taffy.sync_changes(store, changes);
    yoga.sync_changes(store, changes);
    assert!(taffy.compute_layout(store, NodeId::ROOT, vp));
    assert!(yoga.compute_layout(store, NodeId::ROOT, vp));
    (taffy, yoga)
}

#[test]
fn pass2_taffy_yoga_parity_measure_root_ratio_min_and_max_height() {
    if !require_yoga_or_skip() {
        return;
    }

    // P1-2: `M1_measure_root_fit_content` on both Taffy & Yoga (loose ROOT, loose card, ideal card).
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let card = {
            let mut tx = store.tx();
            let (card, sib, cover) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(NodeId::ROOT)
                .flex_direction(FlexDirection::Column)
                .align_items(AlignItems::FlexStart);
            tx.edit::<Layout>(card).flex_direction(FlexDirection::Column).flex_shrink(0.0);
            pad(&mut tx, card, 4.0);
            tx.edit::<Layout>(sib).width(px(100.0)).height(px(30.0)).flex_shrink(0.0);
            tx.edit::<Layout>(cover)
                .width(Length::percent(100.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.set_children(card, &[sib, cover]);
            tx.set_children(NodeId::ROOT, &[card]);
            tx.commit_into(&mut changes);
            card
        };
        let mut taffy = TaffyStoreLayout::new();
        let mut yoga = YogaLayoutEngine::new().expect("yoga");
        taffy.sync_changes(&store, &changes);
        yoga.sync_changes(&store, &changes);
        let loose = SizeConstraints { min_w: 0.0, max_w: 402.0, min_h: 0.0, max_h: 874.0 };
        for (label, target, ideal) in [
            ("M1 loose ROOT", NodeId::ROOT, false),
            ("M1 loose card", card, false),
            ("M1 ideal card", card, true),
        ] {
            let tm = taffy.measure_root(&store, target, loose, ideal);
            let ym = yoga.measure_root(&store, target, loose, ideal);
            assert_eq!((tm.width, tm.height), (108.0, 88.0), "taffy {label}");
            assert_eq!((ym.width, ym.height), (108.0, 88.0), "yoga {label}");
        }
    }

    // P2-1 `P1d` (dual min-width + min-height ratio transfer).
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c) = {
            let mut tx = store.tx();
            let (b, _, c) = fixed_box(&mut tx, FlexDirection::Column, (100.0, 30.0));
            tx.edit::<Layout>(b).align_items(AlignItems::FlexStart);
            tx.edit::<Layout>(c)
                .min_width(px(140.0))
                .min_height(px(50.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.commit_into(&mut changes);
            (b, c)
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!((wh(&taffy, b), wh(&taffy, c)), ((148.0, 108.0), (140.0, 70.0)), "taffy P1d");
        assert_eq!((wh(&yoga, b), wh(&yoga, c)), ((148.0, 108.0), (140.0, 70.0)), "yoga P1d");
    }

    // P1-9 `P4c_yoga_after_reset_no_sync` + P2-1 `C5a_rep_indef_row_minh50`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c) = {
            let mut tx = store.tx();
            let (b, _, c) = fixed_box(&mut tx, FlexDirection::Row, (30.0, 100.0));
            tx.edit::<Layout>(c).flex_shrink(0.0);
            tx.edit::<Visual>(c).opacity(1.0);
            tx.commit_into(&mut changes);
            (b, c)
        };
        let mut yoga = YogaLayoutEngine::new().expect("yoga");
        yoga.register_measure_hook(Visual::slot(), Arc::new(FixedReplaced(20.0, 10.0)));
        yoga.reset();
        assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!((wh(&yoga, b), wh(&yoga, c)), ((58.0, 108.0), (20.0, 100.0)), "P4c after reset");
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(c).min_height(px(50.0));
            tx.commit_into(&mut changes);
        }
        let (taffy, _) = run_both(&store, &changes, VP, Some((20.0, 10.0)));
        yoga.sync_changes(&store, &changes);
        assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!((wh(&taffy, b), wh(&taffy, c)), ((138.0, 108.0), (100.0, 100.0)), "taffy C5a");
        assert_eq!((wh(&yoga, b), wh(&yoga, c)), ((138.0, 108.0), (100.0, 100.0)), "yoga C5a");
    }

    // P2-1 `C5f_rep_pct100_minh80`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c) = {
            let mut tx = store.tx();
            let (b, _, c) = fixed_box(&mut tx, FlexDirection::Column, (100.0, 30.0));
            tx.edit::<Layout>(c)
                .width(Length::percent(100.0))
                .min_height(px(80.0))
                .flex_shrink(0.0);
            tx.edit::<Visual>(c).opacity(1.0);
            tx.commit_into(&mut changes);
            (b, c)
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, Some((40.0, 20.0)));
        assert_eq!((wh(&taffy, b), wh(&taffy, c)), ((168.0, 118.0), (160.0, 80.0)), "taffy C5f");
        assert_eq!((wh(&yoga, b), wh(&yoga, c)), ((168.0, 118.0), (160.0, 80.0)), "yoga C5f");
    }

    // P1-1 `P1c`, P1-3 `R1`, P1-4 `C1c` cross-engine parity.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c) = {
            let mut tx = store.tx();
            let (b, _, row) = fixed_box(&mut tx, FlexDirection::Column, (200.0, 30.0));
            let c = tx.create();
            tx.edit::<Layout>(row).flex_direction(FlexDirection::Row).flex_shrink(0.0);
            tx.edit::<Layout>(c)
                .flex_grow(1.0)
                .flex_shrink(0.0)
                .min_height(px(50.0))
                .aspect_ratio(Some(2.0));
            tx.set_children(row, &[c]);
            tx.commit_into(&mut changes);
            (b, c)
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!((wh(&taffy, b), wh(&taffy, c)), ((208.0, 138.0), (200.0, 100.0)), "taffy P1c");
        assert_eq!((wh(&yoga, b), wh(&yoga, c)), ((208.0, 138.0), (200.0, 100.0)), "yoga P1c");
    }
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, cover) = {
            let mut tx = store.tx();
            let (b, _, cover) = fixed_box(&mut tx, FlexDirection::Column, (100.0, 30.0));
            tx.edit::<Layout>(cover)
                .display(Display::None)
                .width(Length::percent(100.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            let mut patch = RowPatch::new();
            patch.set(Layout::DISPLAY, Display::Flex);
            let rules = StyleRules::new(vec![StyleRule::new(
                RulePredicate::media(MediaQuery::min_width(300)),
                patch,
            )]);
            tx.edit::<Responsive>(cover).style_rules(Some(&rules));
            tx.commit_into(&mut changes);
            (b, cover)
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!((wh(&taffy, b), wh(&taffy, cover)), ((108.0, 88.0), (100.0, 50.0)), "taffy R1");
        assert_eq!((wh(&yoga, b), wh(&yoga, cover)), ((108.0, 88.0), (100.0, 50.0)), "yoga R1");
    }
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c1, c2) = {
            let mut tx = store.tx();
            let (b, c1, c2) = fixed_box(&mut tx, FlexDirection::Column, (100.0, 20.0));
            tx.edit::<Layout>(c2)
                .width(px(100.0))
                .height(px(100.0))
                .max_height(px(30.0))
                .flex_shrink(0.0);
            tx.commit_into(&mut changes);
            (b, c1, c2)
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!(
            (wh(&taffy, b), wh(&taffy, c1), wh(&taffy, c2)),
            ((108.0, 58.0), (100.0, 20.0), (100.0, 30.0)),
            "taffy C1c"
        );
        assert_eq!(
            (wh(&yoga, b), wh(&yoga, c1), wh(&yoga, c2)),
            ((108.0, 58.0), (100.0, 20.0), (100.0, 30.0)),
            "yoga C1c"
        );
    }
}

#[test]
fn pass2_yoga_overlay_responsive_calc_and_state_regressions() {
    if !require_yoga_or_skip() {
        return;
    }

    // P1-5: `O1_widened_overlay_with_deferred_stretch_row` (both `flex-shrink: 1` and `0` on `sc`).
    for sc_shrink in [1.0f32, 0.0] {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (ov, ph, pw) = {
            let mut tx = store.tx();
            let [anchor, ov, row, tall, sc, ph, pw] = core::array::from_fn(|_| tx.create());
            tx.edit::<DebugId>(anchor).id("anchor");
            tx.edit::<Layout>(anchor)
                .position(Position::Absolute)
                .inset_left(px(10.0))
                .inset_top(px(10.0))
                .width(px(208.0))
                .height(px(30.0));
            tx.edit::<Layout>(ov).flex_direction(FlexDirection::Column);
            pad(&mut tx, ov, 4.0);
            tx.edit::<Overlay>(ov)
                .layer(OverlayLayer::Menu)
                .anchor_id("anchor")
                .placement(OverlayPlacement::BottomStart)
                .options(OverlayFlags::OPEN | OverlayFlags::AUTO_SIZE);
            tx.edit::<Layout>(row).flex_direction(FlexDirection::Row).flex_shrink(0.0);
            tx.edit::<Layout>(tall).width(px(50.0)).height(px(100.0)).flex_shrink(0.0);
            tx.edit::<Layout>(sc)
                .flex_direction(FlexDirection::Column)
                .flex_grow(1.0)
                .flex_shrink(sc_shrink);
            tx.edit::<Layout>(ph)
                .width(Length::percent(100.0))
                .height(Length::percent(50.0))
                .flex_shrink(0.0);
            tx.edit::<Layout>(pw)
                .width(Length::percent(100.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.set_children(sc, &[ph, pw]);
            tx.set_children(row, &[tall, sc]);
            tx.set_children(ov, &[row]);
            tx.set_children(NodeId::ROOT, &[anchor, ov]);
            tx.commit_into(&mut changes);
            (ov, ph, pw)
        };
        let mut taffy = LaidOutScene::new(TaffyStoreLayout::new());
        let mut yoga = LaidOutScene::new(YogaLayoutEngine::new().expect("yoga"));
        taffy.set_viewport(VP);
        yoga.set_viewport(VP);
        taffy.commit_frame(&store, &changes);
        yoga.commit_frame(&store, &changes);
        for (label, id) in [("ov", ov), ("ph", ph), ("pw", pw)] {
            let tr = taffy.layout_of(id).expect("t");
            let yr = yoga.layout_of(id).expect("y");
            assert_eq!((yr.width, yr.height), (tr.width, tr.height), "O1 shrink={sc_shrink} {label}");
        }
        let y_ph = yoga.layout_of(ph).expect("ph");
        assert_eq!((y_ph.width, y_ph.height), (150.0, 50.0), "O1 shrink={sc_shrink} ph");
    }

    // P1-6: `R3_media_parent_width_200_to_auto`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, cover) = {
            let mut tx = store.tx();
            let (b, _, cover) = fixed_box(&mut tx, FlexDirection::Column, (100.0, 30.0));
            tx.edit::<Layout>(b).width(px(200.0));
            let mut patch = RowPatch::new();
            patch.set(Layout::WIDTH, Length::AUTO);
            let rules = StyleRules::new(vec![StyleRule::new(
                RulePredicate::media(MediaQuery::max_width(450)),
                patch,
            )]);
            tx.edit::<Responsive>(b).style_rules(Some(&rules));
            tx.edit::<Layout>(cover)
                .width(Length::percent(100.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.commit_into(&mut changes);
            (b, cover)
        };
        let wide = Viewport { width: 600.0, height: 874.0, scale_factor: 1.0 };
        let (mut taffy, mut yoga) = run_both(&store, &changes, wide, None);
        assert_eq!((wh(&taffy, b), wh(&taffy, cover)), ((200.0, 134.0), (192.0, 96.0)), "taffy R3 600");
        assert_eq!((wh(&yoga, b), wh(&yoga, cover)), ((200.0, 134.0), (192.0, 96.0)), "yoga R3 600");
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!((wh(&taffy, b), wh(&taffy, cover)), ((108.0, 88.0), (100.0, 50.0)), "taffy R3 402");
        assert_eq!((wh(&yoga, b), wh(&yoga, cover)), ((108.0, 88.0), (100.0, 50.0)), "yoga R3 402");
        assert!(taffy.compute_layout(&store, NodeId::ROOT, wide));
        assert!(yoga.compute_layout(&store, NodeId::ROOT, wide));
        assert_eq!((wh(&yoga, b), wh(&yoga, cover)), ((200.0, 134.0), (192.0, 96.0)), "yoga R3 back 600");
    }

    // P1-7: `P2a_wrap_pct50_calc`, `P2b_flexstart_wrap_pct100_calc`, `C6g_calc_negative`.
    for (name, align, wrap_pct, exp_b, exp_w, exp_c) in [
        ("P2a_wrap_pct50_calc", AlignItems::Stretch, 50.0, (108.0, 63.0), (50.0, 25.0), (30.0, 15.0)),
        ("P2b_flexstart_wrap_pct100_calc", AlignItems::FlexStart, 100.0, (108.0, 88.0), (100.0, 50.0), (80.0, 40.0)),
    ] {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, wrap, c) = {
            let mut tx = store.tx();
            let (b, _, wrap) = fixed_box(&mut tx, FlexDirection::Column, (100.0, 30.0));
            let c = tx.create();
            tx.edit::<Layout>(b).align_items(align);
            tx.edit::<Layout>(wrap)
                .flex_direction(FlexDirection::Column)
                .width(Length::percent(wrap_pct))
                .flex_shrink(0.0);
            pad(&mut tx, wrap, 5.0);
            let tbl = calc_sub_pct_px(100.0, 10.0);
            tx.edit::<Layout>(c)
                .width(Length::calc(calc_field::WIDTH))
                .calc_exprs(Some(&tbl))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.set_children(wrap, &[c]);
            tx.commit_into(&mut changes);
            (b, wrap, c)
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!((wh(&taffy, b), wh(&taffy, wrap), wh(&taffy, c)), (exp_b, exp_w, exp_c), "taffy {name}");
        assert_eq!((wh(&yoga, b), wh(&yoga, wrap), wh(&yoga, c)), (exp_b, exp_w, exp_c), "yoga {name}");
    }
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c) = {
            let mut tx = store.tx();
            let (b, _, c) = fixed_box(&mut tx, FlexDirection::Column, (100.0, 30.0));
            let tbl = calc_sub_pct_px(100.0, 120.0);
            tx.edit::<Layout>(c)
                .width(Length::calc(calc_field::WIDTH))
                .calc_exprs(Some(&tbl))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.commit_into(&mut changes);
            (b, c)
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!((wh(&taffy, b), wh(&taffy, c)), ((108.0, 38.0), (0.0, 0.0)), "taffy C6g");
        assert_eq!((wh(&yoga, b), wh(&yoga, c)), ((108.0, 38.0), (0.0, 0.0)), "yoga C6g");
    }

    // P1-7: `R2_state_rule_calc_pct_width` (`:focus { width: calc(100% - 10px) }`).
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c) = {
            let mut tx = store.tx();
            let (b, _, c) = fixed_box(&mut tx, FlexDirection::Column, (100.0, 30.0));
            tx.edit::<Layout>(b).align_items(AlignItems::FlexStart);
            tx.edit::<Layout>(c).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.edit::<Interaction>(c).focusable(true).tab_index(Some(0));
            let tbl = calc_sub_pct_px(100.0, 10.0);
            tx.with_temp_resources(|scope| {
                let calc_rid = scope.intern(&tbl);
                let mut patch = RowPatch::new();
                patch.set(Layout::WIDTH, Length::calc(calc_field::WIDTH));
                patch.set_res_id(Layout::CALC_EXPRS, calc_rid);
                let rules = StyleRules::new(vec![StyleRule::new(
                    RulePredicate::state(InteractionState::FOCUS),
                    patch,
                )]);
                scope.tx().edit::<Responsive>(c).style_rules(Some(&rules));
            });
            tx.commit_into(&mut changes);
            (b, c)
        };
        let mut taffy = LaidOutScene::new(TaffyStoreLayout::new());
        let mut yoga = LaidOutScene::new(YogaLayoutEngine::new().expect("yoga"));
        taffy.set_viewport(VP);
        yoga.set_viewport(VP);
        taffy.commit_frame(&store, &changes);
        yoga.commit_frame(&store, &changes);
        let rwh = |r: nativeview_engine::LayoutRect| (r.width, r.height);
        assert_eq!((rwh(yoga.layout_of(b).expect("b")), rwh(yoga.layout_of(c).expect("c"))), ((108.0, 38.0), (0.0, 0.0)), "R2 unfocused");
        let _ = taffy.set_focus_in_store(&store, Some(c), FocusModality::Keyboard);
        let _ = yoga.set_focus_in_store(&store, Some(c), FocusModality::Keyboard);
        taffy.commit_frame(&store, &ChangeSet::default());
        yoga.commit_frame(&store, &ChangeSet::default());
        assert_eq!((rwh(taffy.layout_of(b).expect("b")), rwh(taffy.layout_of(c).expect("c"))), ((108.0, 83.0), (90.0, 45.0)), "taffy R2");
        assert_eq!((rwh(yoga.layout_of(b).expect("b")), rwh(yoga.layout_of(c).expect("c"))), ((108.0, 83.0), (90.0, 45.0)), "yoga R2");
    }

    // P1-8: `P6_hoist_open_with_focused_child` — opening overlay preserves `:focus { width: 50% }`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (ov, cover) = {
            let mut tx = store.tx();
            let (ov, sib, cover) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(ov).flex_direction(FlexDirection::Column);
            pad(&mut tx, ov, 4.0);
            tx.edit::<Overlay>(ov).layer(OverlayLayer::Menu).options(OverlayFlags::empty());
            tx.edit::<Layout>(sib).width(px(100.0)).height(px(30.0)).flex_shrink(0.0);
            tx.edit::<Layout>(cover)
                .width(Length::percent(100.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.edit::<Interaction>(cover).focusable(true).tab_index(Some(0));
            let mut patch = RowPatch::new();
            patch.set(Layout::WIDTH, Length::percent(50.0));
            let rules = StyleRules::new(vec![StyleRule::new(
                RulePredicate::state(InteractionState::FOCUS),
                patch,
            )]);
            tx.edit::<Responsive>(cover).style_rules(Some(&rules));
            tx.set_children(ov, &[sib, cover]);
            tx.set_children(NodeId::ROOT, &[ov]);
            tx.commit_into(&mut changes);
            (ov, cover)
        };
        let mut taffy = LaidOutScene::new(TaffyStoreLayout::new());
        let mut yoga = LaidOutScene::new(YogaLayoutEngine::new().expect("yoga"));
        taffy.set_viewport(VP);
        yoga.set_viewport(VP);
        taffy.commit_frame(&store, &changes);
        yoga.commit_frame(&store, &changes);
        let _ = taffy.set_focus_in_store(&store, Some(cover), FocusModality::Keyboard);
        let _ = yoga.set_focus_in_store(&store, Some(cover), FocusModality::Keyboard);
        {
            let mut tx = store.tx();
            tx.edit::<Overlay>(ov).options(OverlayFlags::OPEN);
            tx.commit_into(&mut changes);
        }
        taffy.commit_frame(&store, &changes);
        yoga.commit_frame(&store, &changes);
        let (t_ov, t_c) = (taffy.layout_of(ov).expect("t ov"), taffy.layout_of(cover).expect("t c"));
        let (y_ov, y_c) = (yoga.layout_of(ov).expect("y ov"), yoga.layout_of(cover).expect("y c"));
        assert_eq!(((t_ov.width, t_ov.height), (t_c.width, t_c.height)), ((108.0, 63.0), (50.0, 25.0)), "taffy P6");
        assert_eq!(((y_ov.width, y_ov.height), (y_c.width, y_c.height)), ((108.0, 63.0), (50.0, 25.0)), "yoga P6");
    }

    // Multi-level nested `%` + `calc(%)` dirty-frame `CountingAlloc == 0` on Yoga.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, sib, c) = {
            let mut tx = store.tx();
            let (b, sib, wrap) = fixed_box(&mut tx, FlexDirection::Column, (100.0, 30.0));
            let c = tx.create();
            tx.edit::<Layout>(wrap)
                .flex_direction(FlexDirection::Column)
                .width(Length::percent(50.0))
                .flex_shrink(0.0);
            pad(&mut tx, wrap, 5.0);
            let tbl = calc_sub_pct_px(100.0, 10.0);
            tx.edit::<Layout>(c)
                .width(Length::calc(calc_field::WIDTH))
                .calc_exprs(Some(&tbl))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.set_children(wrap, &[c]);
            tx.commit_into(&mut changes);
            (b, sib, c)
        };
        let mut yoga = YogaLayoutEngine::new().expect("yoga");
        yoga.sync_changes(&store, &changes);
        assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(sib).width(px(200.0));
            tx.commit_into(&mut changes);
            yoga.sync_changes(&store, &changes);
            assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
        }
        let (_, allocs) = count_allocs(|| {
            for sib_w in [160.0f32, 120.0, 100.0] {
                let mut tx = store.tx();
                tx.edit::<Layout>(sib).width(px(sib_w));
                tx.commit_into(&mut changes);
                yoga.sync_changes(&store, &changes);
                assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
                let cw = (sib_w * 0.5 - 20.0).max(0.0);
                assert_eq!(wh(&yoga, c), (cw, cw / 2.0));
                assert_eq!(wh(&yoga, b).0, sib_w + 8.0);
            }
        });
        assert_eq!(allocs, 0, "multi-level nested calc dirty frames must allocate 0 bytes, got {allocs}");
    }
}
