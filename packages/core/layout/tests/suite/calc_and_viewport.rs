//! Slice S5 layout tests: `CalcTable` + Taffy `0.17.0` `resolve_calc_value`, `%`-free folding,
//! hoisted OOF + `cqw`/`cqh` `calc()`, viewport/intrinsic units, `SUBTREE_VP_UNIT` selective
//! cache invalidation, and `CountingAlloc` zero-alloc steady-state guards.

use nativeview_engine::Viewport;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch};
use nativeview_tables::media::{MediaEnv, MediaQuery};
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{
    calc_field, AlignItems, CalcExpr, CalcOp, CalcTable, ContainerType, Display, FlexDirection,
    FlexWrap, Layout, Position, Responsive, core_realization_order,
};
use nativeview_test_support::count_allocs;

use nativeview_layout::TaffyStoreLayout;

fn new_store() -> NodeStore {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    store
}

#[test]
fn percent_free_calc_folds_under_indefinite_parent() {
    // CRITICAL S5 INVARIANT: `calc(100vw - 32px)` has NO percentage term and MUST fold straight to
    // `Dimension::length(px)` in `StyleView` so Taffy does not treat it as `auto` under an
    // indefinite-width parent!
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (indefinite_wrap, target) = {
        let mut tx = store.tx();
        let wrap = tx.create();
        let target = tx.create();
        tx.set_children(NodeId::ROOT, &[wrap]);
        tx.set_children(wrap, &[target]);

        // Root is Row with FlexStart so `wrap` has an indefinite auto width!
        tx.edit::<Layout>(NodeId::ROOT)
            .display(Display::Flex)
            .flex_direction(FlexDirection::Row)
            .align_items(AlignItems::FlexStart);
        tx.edit::<Layout>(wrap)
            .display(Display::Flex)
            .flex_direction(FlexDirection::Column);

        let mut ct = CalcTable::new();
        ct.set(
            calc_field::WIDTH,
            CalcExpr::new([CalcOp::Vw(100.0), CalcOp::Px(32.0), CalcOp::Sub]),
        );
        ct.set(
            calc_field::HEIGHT,
            CalcExpr::new([
                CalcOp::Px(40.0),
                CalcOp::Vh(10.0),
                CalcOp::Px(120.0),
                CalcOp::Clamp,
            ]),
        );
        tx.edit::<Layout>(target)
            .display(Display::Flex)
            .width(Length::calc(calc_field::WIDTH))
            .height(Length::calc(calc_field::HEIGHT))
            .calc_exprs(Some(&ct));
        tx.commit_into(&mut changes);
        (wrap, target)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    let vp = Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 };
    assert!(layout.compute_layout(&store, NodeId::ROOT, vp));

    let r = layout.layout_of(target).expect("target rect");
    assert_eq!(r.width, 768.0, "calc(100vw - 32px) must fold to 768px even under indefinite parent");
    assert_eq!(r.height, 60.0, "clamp(40px, 10vh, 120px) at 600vh = 60px");
    assert_eq!(layout.layout_of(indefinite_wrap).unwrap().width, 768.0);

    // Resizing viewport invalidates SUBTREE_VP_UNIT and recomputes exact width/height!
    let vp2 = Viewport { width: 500.0, height: 200.0, scale_factor: 1.0 };
    assert!(layout.compute_layout(&store, NodeId::ROOT, vp2));
    let r2 = layout.layout_of(target).expect("target rect resized");
    assert_eq!(r2.width, 468.0);
    assert_eq!(r2.height, 40.0, "clamp(40px, 20px, 120px) clamps to 40px");
}

#[test]
fn percent_and_cq_calc_resolves_inside_query_container_and_oof() {
    // Tests `%`-containing `calc()` combining `%` + `cqw` + `px`, including on an out-of-flow
    // (`position: absolute`) box inside a `container-type: inline-size` query container!
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (in_flow, oof) = {
        let mut tx = store.tx();
        let container = tx.create();
        let in_flow = tx.create();
        let oof = tx.create();
        tx.set_children(NodeId::ROOT, &[container]);
        tx.set_children(container, &[in_flow, oof]);

        tx.edit::<Layout>(container)
            .display(Display::Flex)
            .flex_direction(FlexDirection::Column)
            .position(Position::Relative)
            .container_type(ContainerType::InlineSize)
            .width(Length::points(400.0))
            .height(Length::points(300.0));

        // in_flow: width = calc(50% - 20px) = 180px
        let mut ct1 = CalcTable::new();
        ct1.set(
            calc_field::WIDTH,
            CalcExpr::new([CalcOp::Pct(50.0), CalcOp::Px(20.0), CalcOp::Sub]),
        );
        tx.edit::<Layout>(in_flow)
            .display(Display::Flex)
            .width(Length::calc(calc_field::WIDTH))
            .height(Length::points(40.0))
            .calc_exprs(Some(&ct1));

        // oof (absolute): width = calc(50% + 10cqw - 10px) = 200 + 40 - 10 = 230px
        let mut ct2 = CalcTable::new();
        ct2.set(
            calc_field::WIDTH,
            CalcExpr::new([
                CalcOp::Pct(50.0),
                CalcOp::Cqw(10.0),
                CalcOp::Add,
                CalcOp::Px(10.0),
                CalcOp::Sub,
            ]),
        );
        tx.edit::<Layout>(oof)
            .display(Display::Flex)
            .position(Position::Absolute)
            .inset_top(Length::points(0.0))
            .inset_left(Length::points(0.0))
            .width(Length::calc(calc_field::WIDTH))
            .height(Length::points(50.0))
            .calc_exprs(Some(&ct2));

        tx.commit_into(&mut changes);
        (in_flow, oof)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    let vp = Viewport { width: 1000.0, height: 800.0, scale_factor: 1.0 };
    assert!(layout.compute_layout(&store, NodeId::ROOT, vp));

    assert_eq!(layout.layout_of(in_flow).unwrap().width, 180.0);
    assert_eq!(
        layout.layout_of(oof).unwrap().width,
        230.0,
        "OOF calc(50% + 10cqw - 10px) must capture container cq_basis=400, not viewport=1000"
    );
}

#[test]
fn viewport_units_dvh_fallback_and_intrinsic_keywords() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (vp_box, dvh_box, fit_box, fit_lim_box, min_box, max_box) = {
        let mut tx = store.tx();
        let vp_box = tx.create();
        let dvh_box = tx.create();
        let fit_box = tx.create();
        let fit_lim_box = tx.create();
        let min_box = tx.create();
        let max_box = tx.create();
        tx.set_children(
            NodeId::ROOT,
            &[vp_box, dvh_box, fit_box, fit_lim_box, min_box, max_box],
        );

        tx.edit::<Layout>(NodeId::ROOT)
            .display(Display::Flex)
            .flex_direction(FlexDirection::Column)
            .align_items(AlignItems::FlexStart);

        tx.edit::<Layout>(vp_box)
            .width(Length::vmin(50.0))
            .height(Length::vmax(25.0))
            .flex_shrink(0.0);
        tx.edit::<Layout>(dvh_box)
            .width(Length::vw(50.0))
            .height(Length::dvh(100.0))
            .flex_shrink(0.0);

        for (n, w) in [
            (fit_box, Length::FIT_CONTENT),
            (fit_lim_box, Length::fit_content(70.0)),
            (min_box, Length::MIN_CONTENT),
            (max_box, Length::MAX_CONTENT),
        ] {
            let a = tx.create();
            let b = tx.create();
            tx.set_children(n, &[a, b]);
            tx.edit::<Layout>(n)
                .display(Display::Flex)
                .flex_direction(FlexDirection::Row)
                .flex_wrap(FlexWrap::Wrap)
                .width(w);
            tx.edit::<Layout>(a).width(Length::points(40.0)).height(Length::points(10.0));
            tx.edit::<Layout>(b).width(Length::points(50.0)).height(Length::points(10.0));
        }
        tx.commit_into(&mut changes);
        (vp_box, dvh_box, fit_box, fit_lim_box, min_box, max_box)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    let vp = Viewport { width: 1000.0, height: 600.0, scale_factor: 1.0 };
    assert!(layout.compute_layout(&store, NodeId::ROOT, vp));

    // vmin(50) of (1000, 600) = 300; vmax(25) = 250
    let vr = layout.layout_of(vp_box).unwrap();
    assert_eq!(vr.width, 300.0);
    assert_eq!(vr.height, 250.0);

    // dvh_px unset (0.0) -> falls back to viewport height 600
    let dr = layout.layout_of(dvh_box).unwrap();
    assert_eq!(dr.width, 500.0);
    assert_eq!(dr.height, 600.0);

    // Explicit dvh_px via MediaEnv invalidates SUBTREE_VP_UNIT and updates height!
    assert!(layout.set_media_env(MediaEnv {
        width_pt: 1000.0,
        height_pt: 600.0,
        dvh_px: 520.0,
        ..MediaEnv::default()
    }));
    assert!(layout.compute_layout(&store, NodeId::ROOT, vp));
    assert_eq!(layout.layout_of(dvh_box).unwrap().height, 520.0);

    // Intrinsic sizing keywords on wrapping row of (40px + 50px):
    // min-content = 50px, fit-content(70px) = 70px, max-content = 90px, fit-content = 90px
    let w_min = layout.layout_of(min_box).unwrap().width;
    let w_fit_lim = layout.layout_of(fit_lim_box).unwrap().width;
    let w_fit = layout.layout_of(fit_box).unwrap().width;
    let w_max = layout.layout_of(max_box).unwrap().width;
    assert_eq!(w_min, 50.0, "min-content of [40, 50] wrapping row");
    assert_eq!(w_fit_lim, 70.0, "fit-content(70px) of [40, 50] wrapping row");
    assert_eq!(w_max, 90.0, "max-content of [40, 50] wrapping row");
    assert_eq!(w_fit, 90.0, "unconstrained fit-content of [40, 50] in 1000px parent");
}

#[test]
fn responsive_calc_layers_compose_by_slot() {
    // Base sets height=calc(100vh - 100px), @media (min-width: 600) patches width=calc(50% - 10px).
    // Both calc slots must resolve simultaneously with 0 heap allocations!
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);

        let mut base_ct = CalcTable::new();
        base_ct.set(
            calc_field::HEIGHT,
            CalcExpr::new([CalcOp::Vh(100.0), CalcOp::Px(100.0), CalcOp::Sub]),
        );
        let mut media_ct = CalcTable::new();
        media_ct.set(
            calc_field::WIDTH,
            CalcExpr::new([CalcOp::Pct(50.0), CalcOp::Px(10.0), CalcOp::Sub]),
        );

        tx.edit::<Layout>(node)
            .width(Length::points(120.0))
            .height(Length::calc(calc_field::HEIGHT))
            .calc_exprs(Some(&base_ct));
        tx.with_temp_resources(|scope| {
            let media_ct_id = scope.intern(&media_ct);
            let mut patch = RowPatch::new();
            patch.set(Layout::WIDTH, Length::calc(calc_field::WIDTH));
            patch.set_res_id(Layout::CALC_EXPRS, media_ct_id);
            let rules = StyleRules::new(vec![StyleRule::new(
                RulePredicate::media(MediaQuery::min_width(600)),
                patch,
            )]);
            scope.tx().edit::<Responsive>(node).style_rules(Some(&rules));
        });
        tx.commit_into(&mut changes);
        node
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(
        &store,
        NodeId::ROOT,
        Viewport { width: 800.0, height: 500.0, scale_factor: 1.0 },
    ));
    let r = layout.layout_of(node).unwrap();
    assert_eq!(r.width, 390.0, "media patch calc(50% - 10px) at 800px = 390px");
    assert_eq!(r.height, 400.0, "base calc(100vh - 100px) at 500px must still resolve!");
}

#[test]
fn warm_calc_and_viewport_relayout_is_zero_alloc() {
    // CountingAlloc guard: once warmed up, repeated dirty passes resizing viewport & mutating
    // calc-driven flex layouts must perform 0 heap allocations!
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let target = {
        let mut tx = store.tx();
        let parent = tx.create();
        let target = tx.create();
        let sibling = tx.create();
        tx.set_children(NodeId::ROOT, &[parent]);
        tx.set_children(parent, &[target, sibling]);

        tx.edit::<Layout>(parent)
            .display(Display::Flex)
            .flex_direction(FlexDirection::Row)
            .width(Length::vw(100.0))
            .height(Length::vh(100.0));

        let mut ct = CalcTable::new();
        ct.set(
            calc_field::WIDTH,
            CalcExpr::new([CalcOp::Pct(50.0), CalcOp::Px(16.0), CalcOp::Sub]),
        );
        ct.set(
            calc_field::HEIGHT,
            CalcExpr::new([CalcOp::Vh(50.0), CalcOp::Px(20.0), CalcOp::Sub]),
        );
        tx.edit::<Layout>(target)
            .display(Display::Flex)
            .width(Length::calc(calc_field::WIDTH))
            .height(Length::calc(calc_field::HEIGHT))
            .calc_exprs(Some(&ct));
        tx.edit::<Layout>(sibling)
            .display(Display::Flex)
            .width(Length::points(100.0))
            .height(Length::points(40.0));
        tx.commit_into(&mut changes);
        target
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    // Warm up caches, FlexScratch, CalcScratch, and responsive buffers.
    for w in [800.0f32, 900.0, 1000.0] {
        assert!(layout.compute_layout(
            &store,
            NodeId::ROOT,
            Viewport { width: w, height: 600.0, scale_factor: 1.0 },
        ));
    }

    let (_, allocs) = count_allocs(|| {
        for i in 0..20u32 {
            let w = 800.0 + (i % 5) as f32 * 40.0;
            let h = 600.0 + (i % 3) as f32 * 20.0;
            assert!(layout.compute_layout(
                &store,
                NodeId::ROOT,
                Viewport { width: w, height: h, scale_factor: 1.0 },
            ));
            let r = layout.layout_of(target).unwrap();
            assert_eq!(r.width, w * 0.5 - 16.0);
            assert_eq!(r.height, h * 0.5 - 20.0);
        }
    });
    assert_eq!(
        allocs, 0,
        "warm calc() + viewport unit relayout must allocate 0 times, got {allocs}"
    );
}

#[test]
fn responsive_calc_five_matching_rules_compose_without_truncation() {
    // Base sets width=A, then 5 simultaneously matching @media rules override width=B and set
    // height=C, padding_left=D, padding_top=E, margin_left=F — none may be shadowed or truncated!
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (node, child) = {
        let mut tx = store.tx();
        let node = tx.create();
        let child = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.set_children(node, &[child]);

        let mut base_ct = CalcTable::new();
        base_ct.set(calc_field::WIDTH, CalcExpr::new([CalcOp::Px(100.0)]));
        let mut r1_ct = CalcTable::new();
        r1_ct.set(
            calc_field::WIDTH,
            CalcExpr::new([CalcOp::Pct(50.0), CalcOp::Px(20.0), CalcOp::Sub]),
        );
        let mut r2_ct = CalcTable::new();
        r2_ct.set(
            calc_field::HEIGHT,
            CalcExpr::new([CalcOp::Vh(50.0), CalcOp::Px(40.0), CalcOp::Sub]),
        );
        let mut r3_ct = CalcTable::new();
        r3_ct.set(
            calc_field::PADDING_LEFT,
            CalcExpr::new([CalcOp::Vw(2.0), CalcOp::Px(4.0), CalcOp::Add]),
        );
        let mut r4_ct = CalcTable::new();
        r4_ct.set(
            calc_field::PADDING_TOP,
            CalcExpr::new([CalcOp::Px(10.0), CalcOp::Px(5.0), CalcOp::Add]),
        );
        let mut r5_ct = CalcTable::new();
        r5_ct.set(
            calc_field::MARGIN_LEFT,
            CalcExpr::new([CalcOp::Vw(1.0), CalcOp::Px(10.0), CalcOp::Add]),
        );

        tx.edit::<Layout>(node)
            .display(Display::Flex)
            .width(Length::calc(calc_field::WIDTH))
            .calc_exprs(Some(&base_ct));
        tx.edit::<Layout>(child)
            .width(Length::points(30.0))
            .height(Length::points(20.0));

        tx.with_temp_resources(|scope| {
            let mut rules = Vec::new();
            for (bp, prop, slot, ct) in [
                (400u16, Layout::WIDTH, calc_field::WIDTH, &r1_ct),
                (500, Layout::HEIGHT, calc_field::HEIGHT, &r2_ct),
                (600, Layout::PADDING_LEFT, calc_field::PADDING_LEFT, &r3_ct),
                (700, Layout::PADDING_TOP, calc_field::PADDING_TOP, &r4_ct),
                (800, Layout::MARGIN_LEFT, calc_field::MARGIN_LEFT, &r5_ct),
            ] {
                let cid = scope.intern(ct);
                let mut patch = RowPatch::new();
                patch.set(prop, Length::calc(slot));
                patch.set_res_id(Layout::CALC_EXPRS, cid);
                rules.push(StyleRule::new(
                    RulePredicate::media(MediaQuery::min_width(bp)),
                    patch,
                ));
            }
            let res = StyleRules::new(rules);
            scope.tx().edit::<Responsive>(node).style_rules(Some(&res));
        });
        tx.commit_into(&mut changes);
        (node, child)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    let vp = Viewport { width: 1000.0, height: 600.0, scale_factor: 1.0 };
    assert!(layout.compute_layout(&store, NodeId::ROOT, vp));

    let nr = layout.layout_of(node).unwrap();
    let cr = layout.layout_of(child).unwrap();
    // width = 50% of 1000 - 20 = 480 (NOT base 100!)
    assert_eq!(nr.width, 480.0);
    // height = 50vh of 600 - 40 = 260
    assert_eq!(nr.height, 260.0);
    // margin_left = 1vw (10) + 10 = 20
    assert_eq!(nr.x, 20.0);
    // padding_left = 2vw (20) + 4 = 24 -> child.x = 20 + 24 = 44
    assert_eq!(cr.x, 44.0);
    // padding_top = 10 + 5 = 15 -> child.y = 15
    assert_eq!(cr.y, 15.0);
}

#[test]
fn dry_measure_key_invalidates_on_safe_area_insets() {
    use nativeview_layout::SizeConstraints;

    let mut store = new_store();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let box_id = tx.create();
        tx.set_children(NodeId::ROOT, &[box_id]);

        let mut ct = CalcTable::new();
        ct.set(
            calc_field::WIDTH,
            CalcExpr::new([CalcOp::Px(100.0), CalcOp::SafeLeft, CalcOp::Add, CalcOp::SafeRight, CalcOp::Add]),
        );
        ct.set(
            calc_field::HEIGHT,
            CalcExpr::new([CalcOp::Px(50.0), CalcOp::SafeTop, CalcOp::Add, CalcOp::SafeBottom, CalcOp::Add]),
        );
        tx.edit::<Layout>(NodeId::ROOT).display(Display::Flex);
        tx.edit::<Layout>(box_id)
            .width(Length::calc(calc_field::WIDTH))
            .height(Length::calc(calc_field::HEIGHT))
            .calc_exprs(Some(&ct));
        tx.commit_into(&mut changes);
    }

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    let constraints = SizeConstraints { min_w: 0.0, min_h: 0.0, max_w: 800.0, max_h: 600.0 };

    layout.set_media_env(MediaEnv {
        width_pt: 800.0,
        height_pt: 600.0,
        safe_top_px: 10.0,
        safe_right_px: 5.0,
        safe_bottom_px: 20.0,
        safe_left_px: 15.0,
        ..MediaEnv::default()
    });
    let m1 = layout.measure_root(&store, NodeId::ROOT, constraints, false);
    assert_eq!(m1.width, 120.0);
    assert_eq!(m1.height, 80.0);

    // Changing only safe-area insets must invalidate DryMeasureKey cache!
    layout.set_media_env(MediaEnv {
        width_pt: 800.0,
        height_pt: 600.0,
        safe_top_px: 44.0,
        safe_right_px: 12.0,
        safe_bottom_px: 34.0,
        safe_left_px: 18.0,
        ..MediaEnv::default()
    });
    let m2 = layout.measure_root(&store, NodeId::ROOT, constraints, false);
    assert_eq!(m2.width, 130.0);
    assert_eq!(m2.height, 128.0);
}

#[test]
fn anchored_overlay_size_match_clamps_viewport_and_calc_min_max() {
    use nativeview_layout::LaidOutScene;
    use nativeview_tables::tables::{
        AnchorSizeMatch, Overlay, OverlayFlags, OverlayLayer, OverlayPlacement,
    };

    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (pop_vw, pop_calc) = {
        let mut tx = store.tx();
        let trigger = tx.create();
        let pop_vw = tx.create();
        let pop_calc = tx.create();
        tx.set_children(NodeId::ROOT, &[trigger, pop_vw, pop_calc]);

        tx.edit::<Layout>(NodeId::ROOT).display(Display::Flex);
        tx.edit::<Layout>(trigger)
            .width(Length::points(400.0))
            .height(Length::points(40.0));
        tx.edit::<Responsive>(trigger).anchor_name("anchor-trigger");

        // Trigger is 400px wide; pop_vw clamps matched width to max_width = 25vw (200px at 800w).
        tx.edit::<Overlay>(pop_vw)
            .layer(OverlayLayer::Popover)
            .anchor_id("anchor-trigger")
            .placement(OverlayPlacement::BottomStart)
            .size_match(AnchorSizeMatch::Width)
            .options(OverlayFlags::OPEN | OverlayFlags::FLIP);
        tx.edit::<Layout>(pop_vw)
            .max_width(Length::vw(25.0))
            .height(Length::points(60.0));

        // pop_calc clamps matched width to max_width = calc(50% - 100px) = 300px at 800w.
        let mut ct = CalcTable::new();
        ct.set(
            calc_field::MAX_WIDTH,
            CalcExpr::new([CalcOp::Pct(50.0), CalcOp::Px(100.0), CalcOp::Sub]),
        );
        tx.edit::<Overlay>(pop_calc)
            .layer(OverlayLayer::Popover)
            .anchor_id("anchor-trigger")
            .placement(OverlayPlacement::BottomStart)
            .size_match(AnchorSizeMatch::Width)
            .options(OverlayFlags::OPEN | OverlayFlags::FLIP);
        tx.edit::<Layout>(pop_calc)
            .max_width(Length::calc(calc_field::MAX_WIDTH))
            .calc_exprs(Some(&ct))
            .height(Length::points(60.0));

        tx.commit_into(&mut changes);
        (pop_vw, pop_calc)
    };

    let mut scene = LaidOutScene::default();
    scene.set_viewport(Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 });
    scene.commit_frame(&store, &changes);
    assert_eq!(scene.resolved_overlay(pop_vw).expect("pop_vw").width, 200.0);
    assert_eq!(scene.resolved_overlay(pop_calc).expect("pop_calc").width, 300.0);
}
