//! Pass-3 adversarial cross-engine parity regressions (Taffy == Yoga == Chrome Blink) covering
//! `P1-3` (`R1b_3`, `R1b_4`, `min-width: calc(...)`), `P1-4` (`E5a`, `E5b`), `P1-5` (`Y4a_def`,
//! `Y4a_O1`), `P1-6` (`detach::<Responsive>`), `P2-1` (border-box explicit `ar` + responsive
//! replaced leaf), `P2-4` (`Y1a_def_col_calc` + `auto -> 200px` flip + `0` allocs), and `P3-1`
//! (`reconcile_leaf_measure_hooks` preserving active interaction).

use std::sync::Arc;

use nativeview_engine::Viewport;
use nativeview_layout::{
    LaidOutScene, LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine, TaffyStoreLayout,
    replaced_intrinsic_size,
};
use nativeview_layout_yoga::YogaLayoutEngine;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable, RowPatch, Transaction};
use nativeview_tables::interaction::{FocusModality, InteractionState};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{
    AlignItems, BoxSizing, CalcExpr, CalcOp, CalcTable, DebugId, FlexDirection, Interaction,
    Layout, Overlay, OverlayFlags, OverlayLayer, OverlayPlacement, Position, Responsive, Visual,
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

fn calc_slot_sub(slot: u16, pct: f32, sub_px: f32) -> CalcTable {
    let mut table = CalcTable::new();
    table.set(slot, CalcExpr::new([CalcOp::Pct(pct), CalcOp::Px(sub_px), CalcOp::Sub]));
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
fn pass3_yoga_dual_min_ordering_indef_row_min_width_and_row_grow() {
    if !require_yoga_or_skip() {
        return;
    }

    // P1-3 `R1b_3`: `height: 100%; min-w: 140; min-h: 50; ar: 2` -> `(148, 108) / (140, 70)`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c) = {
            let mut tx = store.tx();
            let (b, _, c) = fixed_box(&mut tx, FlexDirection::Column, (100.0, 30.0));
            tx.edit::<Layout>(b).align_items(AlignItems::FlexStart);
            tx.edit::<Layout>(c)
                .height(Length::percent(100.0))
                .min_width(px(140.0))
                .min_height(px(50.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.commit_into(&mut changes);
            (b, c)
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!((wh(&taffy, b), wh(&taffy, c)), ((148.0, 108.0), (140.0, 70.0)), "taffy R1b_3");
        assert_eq!((wh(&yoga, b), wh(&yoga, c)), ((148.0, 108.0), (140.0, 70.0)), "yoga R1b_3");
    }

    // P1-3 `R1b_4`: `width: 50%; min-w: 140; min-h: 80; ar: 2` -> `(168, 118) / (140, 80)`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c) = {
            let mut tx = store.tx();
            let (b, _, c) = fixed_box(&mut tx, FlexDirection::Column, (100.0, 30.0));
            tx.edit::<Layout>(b).align_items(AlignItems::FlexStart);
            tx.edit::<Layout>(c)
                .width(Length::percent(50.0))
                .min_width(px(140.0))
                .min_height(px(80.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.commit_into(&mut changes);
            (b, c)
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!((wh(&taffy, b), wh(&taffy, c)), ((168.0, 118.0), (140.0, 80.0)), "taffy R1b_4");
        assert_eq!((wh(&yoga, b), wh(&yoga, c)), ((168.0, 118.0), (140.0, 80.0)), "yoga R1b_4");
    }

    // P1-3 `min-width: calc(100% - 20px); min-h: 50; ar: 2` -> `(180, 90)`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c) = {
            let mut tx = store.tx();
            let (b, _, c) = fixed_box(&mut tx, FlexDirection::Column, (200.0, 30.0));
            tx.edit::<Layout>(b).align_items(AlignItems::FlexStart);
            let tbl = calc_slot_sub(calc_field::MIN_WIDTH, 100.0, 20.0);
            tx.edit::<Layout>(c)
                .min_width(Length::calc(calc_field::MIN_WIDTH))
                .calc_exprs(Some(&tbl))
                .min_height(px(50.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.commit_into(&mut changes);
            (b, c)
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!((wh(&taffy, b), wh(&taffy, c)), ((208.0, 128.0), (180.0, 90.0)), "taffy calc min-w");
        assert_eq!((wh(&yoga, b), wh(&yoga, c)), ((208.0, 128.0), (180.0, 90.0)), "yoga calc min-w");
    }

    // P1-4 `E5a` & `E5b`: indefinite-height row `aspect-ratio` items with explicit `min-width`.
    for (name, min_h, exp_b, exp_c) in [
        ("E5a", None, (48.0, 108.0), (10.0, 100.0)),
        ("E5b", Some(50.0f32), (138.0, 108.0), (100.0, 100.0)),
    ] {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c) = {
            let mut tx = store.tx();
            let (b, _, c) = fixed_box(&mut tx, FlexDirection::Row, (30.0, 100.0));
            tx.edit::<Layout>(c).min_width(px(10.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            if let Some(mh) = min_h {
                tx.edit::<Layout>(c).min_height(px(mh));
            }
            tx.commit_into(&mut changes);
            (b, c)
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!((wh(&taffy, b), wh(&taffy, c)), (exp_b, exp_c), "taffy {name}");
        assert_eq!((wh(&yoga, b), wh(&yoga, c)), (exp_b, exp_c), "yoga {name}");
    }

    // P1-5 `Y4a_def`: definite row `w: 200` -> `a(50x40, shrink 1) + sc(flex-grow: 1, shrink 1) -> c(w: 100%; ar: 2)`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (a, sc, c) = {
            let mut tx = store.tx();
            let (row, a, sc, c) = (tx.create(), tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(row)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Row)
                .width(px(200.0));
            tx.edit::<Layout>(a).width(px(50.0)).height(px(40.0));
            tx.edit::<Layout>(sc).flex_direction(FlexDirection::Column).flex_grow(1.0);
            tx.edit::<Layout>(c)
                .width(Length::percent(100.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.set_children(sc, &[c]);
            tx.set_children(row, &[a, sc]);
            tx.set_children(NodeId::ROOT, &[row]);
            tx.commit_into(&mut changes);
            (a, sc, c)
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!((wh(&taffy, a), wh(&taffy, sc), wh(&taffy, c)), ((50.0, 40.0), (150.0, 75.0), (150.0, 75.0)), "taffy Y4a_def");
        assert_eq!((wh(&yoga, a), wh(&yoga, sc), wh(&yoga, c)), ((50.0, 40.0), (150.0, 75.0), (150.0, 75.0)), "yoga Y4a_def");
    }

    // P1-5 `Y4a_O1`: widened overlay containing `row -> [tall(50x100, default shrink 1), sc(flex-grow: 1) -> [ph, pw]]`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (tall, sc, ph, pw) = {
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
            tx.edit::<Layout>(tall).width(px(50.0)).height(px(100.0));
            tx.edit::<Layout>(sc).flex_direction(FlexDirection::Column).flex_grow(1.0);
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
            (tall, sc, ph, pw)
        };
        let mut taffy = LaidOutScene::new(TaffyStoreLayout::new());
        let mut yoga = LaidOutScene::new(YogaLayoutEngine::new().expect("yoga"));
        taffy.set_viewport(VP);
        yoga.set_viewport(VP);
        taffy.commit_frame(&store, &changes);
        yoga.commit_frame(&store, &changes);
        for (label, id, exp) in [
            ("tall", tall, (50.0, 100.0)),
            ("sc", sc, (150.0, 100.0)),
            ("ph", ph, (150.0, 50.0)),
            ("pw", pw, (150.0, 75.0)),
        ] {
            let tr = taffy.layout_of(id).expect("t");
            let yr = yoga.layout_of(id).expect("y");
            assert_eq!((tr.width, tr.height), exp, "taffy Y4a_O1 {label}");
            assert_eq!((yr.width, yr.height), exp, "yoga Y4a_O1 {label}");
        }
    }
}

#[test]
fn pass3_yoga_detach_responsive_replaced_border_box_definite_calc_and_hook_interaction() {
    if !require_yoga_or_skip() {
        return;
    }

    // P1-6: Detaching `Responsive` on a focused parent (`:focus { width: 200px }`) must resync
    // descendants so `cover` re-acquires `deferred_width_host` (`108x88`, never `402x235`).
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, cover) = {
            let mut tx = store.tx();
            let (b, _, cover) = fixed_box(&mut tx, FlexDirection::Column, (100.0, 30.0));
            tx.edit::<Interaction>(b).focusable(true).tab_index(Some(0));
            let mut patch = RowPatch::new();
            patch.set(Layout::WIDTH, px(200.0));
            let rules = StyleRules::new(vec![StyleRule::new(
                RulePredicate::state(InteractionState::FOCUS),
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
        let mut taffy = LaidOutScene::new(TaffyStoreLayout::new());
        let mut yoga = LaidOutScene::new(YogaLayoutEngine::new().expect("yoga"));
        taffy.set_viewport(VP);
        yoga.set_viewport(VP);
        taffy.commit_frame(&store, &changes);
        yoga.commit_frame(&store, &changes);
        let _ = taffy.set_focus_in_store(&store, Some(b), FocusModality::Keyboard);
        let _ = yoga.set_focus_in_store(&store, Some(b), FocusModality::Keyboard);
        taffy.commit_frame(&store, &ChangeSet::default());
        yoga.commit_frame(&store, &ChangeSet::default());
        assert_eq!(yoga.layout_of(b).expect("b").width, 200.0, "P1-6 focused 200");
        {
            let mut tx = store.tx();
            tx.detach::<Responsive>(b);
            tx.commit_into(&mut changes);
        }
        taffy.commit_frame(&store, &changes);
        yoga.commit_frame(&store, &changes);
        let rwh = |r: nativeview_engine::LayoutRect| (r.width, r.height);
        assert_eq!(
            (rwh(taffy.layout_of(b).expect("tb")), rwh(taffy.layout_of(cover).expect("tc"))),
            ((108.0, 88.0), (100.0, 50.0)),
            "taffy P1-6 after detach"
        );
        assert_eq!(
            (rwh(yoga.layout_of(b).expect("yb")), rwh(yoga.layout_of(cover).expect("yc"))),
            ((108.0, 88.0), (100.0, 50.0)),
            "yoga P1-6 after detach"
        );
    }

    // P2-1: Replaced leaf `img(40x20)` with `border-box; pad: 10; min-h: 100; ar: 2` + `@media min-h`
    // matches Chrome & Taffy (`(200, 100)`).
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, img) = {
            let mut tx = store.tx();
            let (b, _, img) = fixed_box(&mut tx, FlexDirection::Column, (100.0, 20.0));
            tx.edit::<Layout>(b).align_items(AlignItems::FlexStart);
            tx.edit::<Layout>(img)
                .box_sizing(BoxSizing::BorderBox)
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            pad(&mut tx, img, 10.0);
            let mut patch = RowPatch::new();
            patch.set(Layout::MIN_HEIGHT, px(100.0));
            let rules = StyleRules::new(vec![StyleRule::new(
                RulePredicate::media(MediaQuery::min_width(300)),
                patch,
            )]);
            tx.edit::<Responsive>(img).style_rules(Some(&rules));
            tx.edit::<Visual>(img).opacity(1.0);
            tx.commit_into(&mut changes);
            (b, img)
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, Some((40.0, 20.0)));
        assert_eq!((wh(&taffy, b), wh(&taffy, img)), ((208.0, 128.0), (200.0, 100.0)), "taffy P2-1");
        assert_eq!((wh(&yoga, b), wh(&yoga, img)), ((208.0, 128.0), (200.0, 100.0)), "yoga P2-1");
    }

    // P2-4: Definite parent `%`-`calc()` (`Y1a_def_col_calc`), `@media` `auto -> 200px` flip,
    // and `0`-alloc dirty frames on Yoga.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c) = {
            let mut tx = store.tx();
            let (b, c) = (tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column)
                .width(px(200.0));
            pad(&mut tx, b, 4.0);
            let tbl = calc_slot_sub(calc_field::WIDTH, 100.0, 20.0);
            tx.edit::<Layout>(c)
                .width(Length::calc(calc_field::WIDTH))
                .calc_exprs(Some(&tbl))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.set_children(b, &[c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, c)
        };
        let (taffy, mut yoga) = run_both(&store, &changes, VP, None);
        assert_eq!((wh(&taffy, b), wh(&taffy, c)), ((200.0, 94.0), (172.0, 86.0)), "taffy Y1a_def");
        assert_eq!((wh(&yoga, b), wh(&yoga, c)), ((200.0, 94.0), (172.0, 86.0)), "yoga Y1a_def");
        // Warm up one width change, then assert dirty definite-calc frames allocate 0 bytes.
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(b).width(px(240.0));
            tx.commit_into(&mut changes);
            yoga.sync_changes(&store, &changes);
            assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
            assert_eq!((wh(&yoga, b), wh(&yoga, c)), ((240.0, 114.0), (212.0, 106.0)));
        }
        let (_, allocs) = count_allocs(|| {
            for bw in [300.0f32, 160.0, 200.0] {
                let mut tx = store.tx();
                tx.edit::<Layout>(b).width(px(bw));
                tx.commit_into(&mut changes);
                yoga.sync_changes(&store, &changes);
                assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
                let cw = bw - 8.0 - 20.0;
                assert_eq!(wh(&yoga, c), (cw, cw / 2.0));
                assert_eq!(wh(&yoga, b), (bw, cw / 2.0 + 8.0));
            }
        });
        assert_eq!(allocs, 0, "definite-parent calc(%) dirty frames must allocate 0 bytes, got {allocs}");
    }
    // P2-4 `@media` flipping parent `auto -> 200px` with `calc(100% - 20px)`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c) = {
            let mut tx = store.tx();
            let (b, _, c) = fixed_box(&mut tx, FlexDirection::Column, (100.0, 30.0));
            let mut patch = RowPatch::new();
            patch.set(Layout::WIDTH, px(200.0));
            let rules = StyleRules::new(vec![StyleRule::new(
                RulePredicate::media(MediaQuery::min_width(500)),
                patch,
            )]);
            tx.edit::<Responsive>(b).style_rules(Some(&rules));
            let tbl = calc_slot_sub(calc_field::WIDTH, 100.0, 20.0);
            tx.edit::<Layout>(c)
                .width(Length::calc(calc_field::WIDTH))
                .calc_exprs(Some(&tbl))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.commit_into(&mut changes);
            (b, c)
        };
        let (mut taffy, mut yoga) = run_both(&store, &changes, VP, None);
        assert_eq!((wh(&taffy, b), wh(&taffy, c)), ((108.0, 78.0), (80.0, 40.0)), "taffy auto");
        assert_eq!((wh(&yoga, b), wh(&yoga, c)), ((108.0, 78.0), (80.0, 40.0)), "yoga auto");
        let wide = Viewport { width: 600.0, height: 874.0, scale_factor: 1.0 };
        assert!(taffy.compute_layout(&store, NodeId::ROOT, wide));
        assert!(yoga.compute_layout(&store, NodeId::ROOT, wide));
        assert_eq!((wh(&taffy, b), wh(&taffy, c)), ((200.0, 124.0), (172.0, 86.0)), "taffy 200");
        assert_eq!((wh(&yoga, b), wh(&yoga, c)), ((200.0, 124.0), (172.0, 86.0)), "yoga 200");
    }

    // P3-1: Late `register_measure_hook` on a focused leaf preserves `:focus { width: 50% }`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c) = {
            let mut tx = store.tx();
            let (b, _, c) = fixed_box(&mut tx, FlexDirection::Column, (100.0, 30.0));
            tx.edit::<Layout>(c).width(Length::percent(100.0)).flex_shrink(0.0);
            tx.edit::<Visual>(c).opacity(1.0);
            tx.edit::<Interaction>(c).focusable(true).tab_index(Some(0));
            let mut patch = RowPatch::new();
            patch.set(Layout::WIDTH, Length::percent(50.0));
            let rules = StyleRules::new(vec![StyleRule::new(
                RulePredicate::state(InteractionState::FOCUS),
                patch,
            )]);
            tx.edit::<Responsive>(c).style_rules(Some(&rules));
            tx.commit_into(&mut changes);
            (b, c)
        };
        let mut yoga = LaidOutScene::new(YogaLayoutEngine::new().expect("yoga"));
        yoga.set_viewport(VP);
        yoga.commit_frame(&store, &changes);
        let _ = yoga.set_focus_in_store(&store, Some(c), FocusModality::Keyboard);
        yoga.commit_frame(&store, &ChangeSet::default());
        // Register measure hook AFTER focus is already active.
        yoga.layout_engine_mut()
            .register_measure_hook(Visual::slot(), Arc::new(FixedReplaced(40.0, 20.0)));
        yoga.commit_frame(&store, &ChangeSet::default());
        let br = yoga.layout_of(b).expect("b");
        let cr = yoga.layout_of(c).expect("c");
        assert_eq!(((br.width, br.height), (cr.width, cr.height)), ((108.0, 63.0), (50.0, 25.0)), "P3-1 hook+focus");
    }
}
