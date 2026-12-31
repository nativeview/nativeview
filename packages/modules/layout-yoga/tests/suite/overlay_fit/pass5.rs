//! Pass-5 adversarial cross-engine parity regressions (Taffy == Yoga == Chrome Blink):
//! - `P0-1`: unrounded intermediate convergence (`pointScaleFactor = 0.0`) + `flex-wrap` ULP guard
//!   prevents fractional-width fit-content wrap rows from spuriously wrapping onto line 2.
//! - `P1-2`: pre-ratio clamping & backprop (`M1`..`M5`, `M7`, `B2`, `B3`, `RowGrow r1`/`r5`).
//! - `P1-3`: nested `%`-width `aspect-ratio` items under `%`-width (`N1`) and `flex: 1 1 0px` (`N2`)
//!   wrappers inside fit-content hosts (plus steady-state `CountingAlloc == 0`).
//! - `P1-4`: definite-height flex-row `%` `min-width` (`R1`, `R2`) and `border-box` padding floor (`R3`).
//! - `P1-5`: hoisted `Position::Static` `Overlay` as containing block for `Position::Absolute` `calc(%)`.
//! - `P2-1`: dry `measure_overlay` probe restores `post_resync` nodes + hoisted overlay `ar_pct_cb_dep`.
//! - `P2-3`: transitive `%`-height parent chain for replaced leaf `min-height: 50%; ar: 2`.

use std::sync::Arc;

use nativeview_engine::Viewport;
use nativeview_layout::overlay::OverlayLimits;
use nativeview_layout::{
    LaidOutScene, LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine, TaffyStoreLayout,
    replaced_intrinsic_size,
};
use nativeview_layout_yoga::YogaLayoutEngine;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable};
use nativeview_tables::tables::{
    AlignItems, BoxSizing, CalcExpr, CalcOp, CalcTable, DebugId, FlexDirection, FlexWrap, Layout,
    Overlay, OverlayFlags, OverlayLayer, OverlayPlacement, Position, Visual, calc_field,
};
use nativeview_test_support::count_allocs;

use crate::require::require_yoga_or_skip;

const VP: Viewport = Viewport { width: 402.0, height: 874.0, scale_factor: 1.0 };

fn px(v: f32) -> Length {
    Length::points(v)
}

fn wh(eng: &impl StoreLayoutEngine, id: NodeId) -> (f32, f32) {
    let r = eng.layout_of(id).expect("laid out");
    (r.width, r.height)
}

fn calc_sub(slot: u16, pct: f32, sub_px: f32) -> CalcTable {
    let mut t = CalcTable::new();
    t.set(slot, CalcExpr::new([CalcOp::Pct(pct), CalcOp::Px(sub_px), CalcOp::Sub]));
    t
}

struct FixedReplaced(f32, f32);
impl LeafMeasureHook for FixedReplaced {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        replaced_intrinsic_size(self.0, self.1, ctx.known_dimensions, ctx.aspect_ratio)
    }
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

/// `P0-1`: fit-content `flex-wrap: wrap` row whose children sum to a fractional width (`249.12px`,
/// which rounds DOWN to `249.0px` at `scale = 1.0`) and carry `max-width: 100%` must stay on a
/// single line (matching Taffy & Blink, never wrapping to 2x height).
#[test]
fn pass5_p0_1_yoga_unrounded_convergence_prevents_spurious_flex_wrap() {
    if !require_yoga_or_skip() {
        return;
    }
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let (card, group) = {
        let mut tx = store.tx();
        let (card, left, group) = (tx.create(), tx.create(), tx.create());
        let badges: Vec<NodeId> = (0..3).map(|_| tx.create()).collect();
        tx.edit::<Layout>(card)
            .position(Position::Fixed)
            .inset_left(px(0.0))
            .inset_top(px(0.0))
            .flex_direction(FlexDirection::Row)
            .width(px(552.0))
            .padding_top(px(6.0))
            .padding_bottom(px(6.0));
        tx.edit::<Layout>(left).width(px(200.0)).height(px(24.0)).flex_shrink(0.0);
        tx.edit::<Layout>(group)
            .flex_direction(FlexDirection::Row)
            .flex_wrap(FlexWrap::Wrap)
            .column_gap(px(6.0))
            .row_gap(px(3.0))
            .padding_left(px(4.0))
            .padding_right(px(4.0));
        for (&badge, w) in badges.iter().zip([76.34f32, 76.39f32, 76.39f32]) {
            // `4 + 76.34 + 6 + 76.39 + 6 + 76.39 + 4 = 249.12` (rounds down to 249.0 at scale 1.0).
            tx.edit::<Layout>(badge)
                .width(px(w))
                .max_width(Length::percent(100.0))
                .height(px(24.0))
                .flex_shrink(0.0);
        }
        tx.set_children(group, &badges);
        tx.set_children(card, &[left, group]);
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut changes);
        (card, group)
    };
    let (taffy, yoga) = run_both(&store, &changes, Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 }, None);
    assert_eq!(wh(&taffy, card), (552.0, 36.0), "taffy card single line");
    assert_eq!(wh(&yoga, card), (552.0, 36.0), "yoga card must not wrap to 63px");
    assert_eq!(wh(&yoga, group).1, 24.0, "yoga wrap group height stays single line");
}

/// `P1-2`: `M1`..`M5`, `M7`, `B2`, `B3`, and `RowGrow` (`r1`, `r5`) across Taffy & Yoga.
#[test]
fn pass5_p1_2_pre_ratio_clamping_border_box_pct_min_height_and_row_grow() {
    if !require_yoga_or_skip() {
        return;
    }
    type BuildFn = Box<dyn Fn(&mut nativeview_store::Transaction<'_>, NodeId)>;
    let col_cases: &[(&str, f32, BuildFn, (f32, f32))] = &[
        (
            "M1",
            0.0,
            Box::new(|tx, c| {
                tx.edit::<Layout>(c).width(Length::percent(20.0)).min_width(px(160.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            }),
            (160.0, 80.0),
        ),
        (
            "M2",
            0.0,
            Box::new(|tx, c| {
                tx.edit::<Layout>(c).width(Length::percent(100.0)).max_width(px(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            }),
            (100.0, 50.0),
        ),
        (
            "M3",
            0.0,
            Box::new(|tx, c| {
                tx.edit::<Layout>(c).width(Length::percent(20.0)).min_width(px(160.0)).min_height(px(60.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            }),
            (160.0, 80.0),
        ),
        (
            "M4",
            0.0,
            Box::new(|tx, c| {
                tx.edit::<Layout>(c).box_sizing(BoxSizing::BorderBox).width(Length::percent(20.0)).padding_left(px(60.0)).padding_right(px(60.0)).aspect_ratio(Some(1.0)).flex_shrink(0.0);
            }),
            (120.0, 120.0),
        ),
        (
            "M5",
            0.0,
            Box::new(|tx, c| {
                tx.edit::<Layout>(c).box_sizing(BoxSizing::BorderBox).width(px(100.0)).max_width(px(20.0)).padding_left(px(40.0)).padding_right(px(40.0)).min_height(px(50.0)).aspect_ratio(Some(1.0)).flex_shrink(0.0);
            }),
            (80.0, 80.0),
        ),
        (
            "M7",
            0.0,
            Box::new(|tx, c| {
                tx.edit::<Layout>(c).box_sizing(BoxSizing::BorderBox).width(px(20.0)).padding_left(px(30.0)).padding_right(px(30.0)).min_height(px(50.0)).aspect_ratio(Some(1.0)).flex_shrink(0.0);
            }),
            (60.0, 60.0),
        ),
        (
            "B2",
            0.0,
            Box::new(|tx, c| {
                let res = calc_sub(calc_field::WIDTH, 50.0, 20.0);
                tx.edit::<Layout>(c).calc_exprs(Some(&res)).width(Length::calc(calc_field::WIDTH)).max_width(px(40.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            }),
            (40.0, 20.0),
        ),
        (
            "B3",
            200.0,
            Box::new(|tx, c| {
                tx.edit::<Layout>(c).width(px(40.0)).min_height(Length::percent(50.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            }),
            (40.0, 100.0),
        ),
    ];
    for (name, h_opt, build_c, expected) in col_cases {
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
            if *h_opt > 0.0 {
                tx.edit::<Layout>(b).height(px(*h_opt));
            }
            build_c(&mut tx, c);
            tx.set_children(b, &[c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            c
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!(wh(&taffy, c), *expected, "taffy P1-2 {name}");
        assert_eq!(wh(&yoga, c), *expected, "yoga P1-2 {name}");
    }

    // RowGrow r1: `r1(Row, flex-start, w: 60)` -> `c1(w: 20px; min-h: 100px; ar: 2; flex-grow: 1)` -> `(60, 100)`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let c1 = {
            let mut tx = store.tx();
            let (r1, c1) = (tx.create(), tx.create());
            tx.edit::<Layout>(r1)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Row)
                .align_items(AlignItems::FlexStart)
                .width(px(60.0));
            tx.edit::<Layout>(c1)
                .width(px(20.0))
                .min_height(px(100.0))
                .aspect_ratio(Some(2.0))
                .flex_grow(1.0);
            tx.set_children(r1, &[c1]);
            tx.set_children(NodeId::ROOT, &[r1]);
            tx.commit_into(&mut changes);
            c1
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!(wh(&taffy, c1), (60.0, 100.0), "taffy RowGrow r1");
        assert_eq!(wh(&yoga, c1), (60.0, 100.0), "yoga RowGrow r1");
    }

    // RowGrow r5: `r5(Row, flex-start, w: 300)` -> `c4(w: 100%; max-w: 100px; ar: 2; flex-grow: 1)` -> `(100, 50)`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let c4 = {
            let mut tx = store.tx();
            let (r5, c4) = (tx.create(), tx.create());
            tx.edit::<Layout>(r5)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Row)
                .align_items(AlignItems::FlexStart)
                .width(px(300.0));
            tx.edit::<Layout>(c4)
                .width(Length::percent(100.0))
                .max_width(px(100.0))
                .aspect_ratio(Some(2.0))
                .flex_grow(1.0);
            tx.set_children(r5, &[c4]);
            tx.set_children(NodeId::ROOT, &[r5]);
            tx.commit_into(&mut changes);
            c4
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!(wh(&taffy, c4), (100.0, 50.0), "taffy RowGrow r5");
        assert_eq!(wh(&yoga, c4), (100.0, 50.0), "yoga RowGrow r5");
    }
}

/// `P1-3` (`N1`, `N2` + zero-alloc check) and `P1-4` (`R1`, `R2`, `R3`).
#[test]
fn pass5_p1_3_nested_pct_ar_in_fit_content_and_p1_4_row_min_ratio() {
    if !require_yoga_or_skip() {
        return;
    }

    // N1: `b(Fixed, Col, flex-start)` -> `[sib(400x20), w(Col, w: 50%) -> c(w: 50%; min-h: 30; ar: 2)]`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, w, c) = {
            let mut tx = store.tx();
            let (b, sib, w, c) = (tx.create(), tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column)
                .align_items(AlignItems::FlexStart);
            tx.edit::<Layout>(sib).width(px(400.0)).height(px(20.0)).flex_shrink(0.0);
            tx.edit::<Layout>(w).flex_direction(FlexDirection::Column).width(Length::percent(50.0)).flex_shrink(0.0);
            tx.edit::<Layout>(c).width(Length::percent(50.0)).min_height(px(30.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.set_children(w, &[c]);
            tx.set_children(b, &[sib, w]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, w, c)
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!((wh(&taffy, b), wh(&taffy, w), wh(&taffy, c)), ((400.0, 70.0), (200.0, 50.0), (100.0, 50.0)), "taffy N1");
        assert_eq!((wh(&yoga, b), wh(&yoga, w), wh(&yoga, c)), ((400.0, 70.0), (200.0, 50.0), (100.0, 50.0)), "yoga N1");
    }

    // N2: `b(Fixed, Col)` -> `[sib(400x20), row(Row, w: 100%) -> [a(50x20), sc(Col, flex: 1 1 0px) -> c(w: 50%; min-h: 30; ar: 2)]]`.
    {
        let vp2 = Viewport { width: 500.0, height: 874.0, scale_factor: 2.0 };
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, sib, sc, c) = {
            let mut tx = store.tx();
            let (b, sib, row, a, sc, c) = (tx.create(), tx.create(), tx.create(), tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column);
            tx.edit::<Layout>(sib).width(px(400.0)).height(px(20.0)).flex_shrink(0.0);
            tx.edit::<Layout>(row).flex_direction(FlexDirection::Row).width(Length::percent(100.0)).flex_shrink(0.0);
            tx.edit::<Layout>(a).width(px(50.0)).height(px(20.0)).flex_shrink(0.0);
            tx.edit::<Layout>(sc).flex_direction(FlexDirection::Column).flex_grow(1.0).flex_shrink(1.0).flex_basis(px(0.0));
            tx.edit::<Layout>(c).width(Length::percent(50.0)).min_height(px(30.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.set_children(sc, &[c]);
            tx.set_children(row, &[a, sc]);
            tx.set_children(b, &[sib, row]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, sib, sc, c)
        };
        let (mut taffy, mut yoga) = run_both(&store, &changes, vp2, None);
        assert_eq!((wh(&taffy, b), wh(&taffy, sc), wh(&taffy, c)), ((400.0, 107.5), (350.0, 87.5), (175.0, 87.5)), "taffy N2");
        assert_eq!((wh(&yoga, b), wh(&yoga, sc), wh(&yoga, c)), ((400.0, 107.5), (350.0, 87.5), (175.0, 87.5)), "yoga N2");

        // Steady-state dirty resize on `N2` allocates strictly 0 bytes on Yoga.
        for next_w in [300.0f32, 350.0f32] {
            let mut tx = store.tx();
            tx.edit::<Layout>(sib).width(px(next_w));
            tx.commit_into(&mut changes);
            taffy.sync_changes(&store, &changes);
            yoga.sync_changes(&store, &changes);
            assert!(taffy.compute_layout(&store, NodeId::ROOT, vp2));
            let (_, allocs) = count_allocs(|| assert!(yoga.compute_layout(&store, NodeId::ROOT, vp2)));
            if next_w == 350.0 {
                assert_eq!(allocs, 0, "Yoga N2 steady-state dirty frame must allocate 0 bytes");
            }
            assert_eq!(wh(&yoga, c), wh(&taffy, c), "N2 resize {next_w}");
        }
    }

    // R1 & R2 (`P1-4`): definite-height row `w: 200, h: 200` with `min-w: 80%; [min-h: 50;] ar: 2` -> `(160, 80)`.
    for (name, min_h) in [("R1", Length::AUTO), ("R2", px(50.0))] {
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
                .width(px(200.0))
                .height(px(200.0));
            tx.edit::<Layout>(c)
                .min_width(Length::percent(80.0))
                .min_height(min_h)
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.set_children(b, &[c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            c
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!(wh(&taffy, c), (160.0, 80.0), "taffy {name}");
        assert_eq!(wh(&yoga, c), (160.0, 80.0), "yoga {name}");
    }

    // R3 (`P1-4`): `b(Fixed, Row, flex-start, w: 200)` -> `c(border-box; padding: 0 60; min-w: 40; ar: 2)` -> `(120, 60)`.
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
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!(wh(&taffy, c), (120.0, 60.0), "taffy R3");
        assert_eq!(wh(&yoga, c), (120.0, 60.0), "yoga R3");
    }
}

/// `P1-5` (hoisted `Position::Static` overlay CB for `Position::Absolute` `calc(%)`),
/// `P2-1` (dry `measure_overlay` cleanup + hoisted overlay `ar_pct_cb_dep`), and
/// `P2-3` (transitive `%`-height parent chain for replaced leaf `min-height: 50%; ar: 2`).
#[test]
fn pass5_p1_5_hoisted_overlay_cb_p2_1_dry_probe_and_p2_3_transitive_replaced_pct() {
    if !require_yoga_or_skip() {
        return;
    }

    // P1-5: Open hoisted `Overlay` `menu` (`Position::Static`, `w: 200, h: 100`) containing
    // `abs_c(Position::Absolute; left: 0; top: 0; w: calc(100% - 20px); ar: 2)` -> `(180, 90)`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (menu, abs_c) = {
            let mut tx = store.tx();
            let (anchor, menu, abs_c) = (tx.create(), tx.create(), tx.create());
            tx.edit::<DebugId>(anchor).id("anc");
            tx.edit::<Layout>(anchor).position(Position::Absolute).inset_left(px(10.0)).inset_top(px(10.0)).width(px(80.0)).height(px(30.0));
            tx.edit::<Layout>(menu).width(px(200.0)).height(px(100.0));
            tx.edit::<Overlay>(menu)
                .layer(OverlayLayer::Menu)
                .anchor_id("anc")
                .placement(OverlayPlacement::BottomStart)
                .options(OverlayFlags::OPEN | OverlayFlags::AUTO_SIZE);
            let res = calc_sub(calc_field::WIDTH, 100.0, 20.0);
            tx.edit::<Layout>(abs_c)
                .position(Position::Absolute)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .calc_exprs(Some(&res))
                .width(Length::calc(calc_field::WIDTH))
                .aspect_ratio(Some(2.0));
            tx.set_children(menu, &[abs_c]);
            tx.set_children(NodeId::ROOT, &[anchor, menu]);
            tx.commit_into(&mut changes);
            (menu, abs_c)
        };
        let mut taffy = LaidOutScene::new(TaffyStoreLayout::new());
        let mut yoga = LaidOutScene::new(YogaLayoutEngine::new().expect("yoga"));
        taffy.set_viewport(VP);
        yoga.set_viewport(VP);
        taffy.commit_frame(&store, &changes);
        yoga.commit_frame(&store, &changes);
        assert_eq!(taffy.layout_of(abs_c).map(|r| (r.width, r.height)), Some((180.0, 90.0)), "taffy P1-5");
        assert_eq!(yoga.layout_of(abs_c).map(|r| (r.width, r.height)), Some((180.0, 90.0)), "yoga P1-5");
        let _ = menu;
    }

    // P2-1 part 1: dry `measure_overlay` probe at `200px` on a `100px` overlay with a
    // `calc(100% - 20px)` child leaves committed Yoga node props intact (`(80, 40)`).
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (menu, c, unrelated) = {
            let mut tx = store.tx();
            let (anchor, menu, c, unrelated) = (tx.create(), tx.create(), tx.create(), tx.create());
            tx.edit::<DebugId>(anchor).id("anc");
            tx.edit::<Layout>(anchor).position(Position::Absolute).inset_left(px(10.0)).inset_top(px(10.0)).width(px(80.0)).height(px(30.0));
            tx.edit::<Layout>(menu).flex_direction(FlexDirection::Column).width(px(100.0));
            tx.edit::<Overlay>(menu)
                .layer(OverlayLayer::Menu)
                .anchor_id("anc")
                .placement(OverlayPlacement::BottomStart)
                .options(OverlayFlags::OPEN | OverlayFlags::AUTO_SIZE);
            let res = calc_sub(calc_field::WIDTH, 100.0, 20.0);
            tx.edit::<Layout>(c)
                .calc_exprs(Some(&res))
                .width(Length::calc(calc_field::WIDTH))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.edit::<Layout>(unrelated).width(px(20.0)).height(px(20.0)).flex_shrink(0.0);
            tx.set_children(menu, &[c]);
            tx.set_children(NodeId::ROOT, &[anchor, menu, unrelated]);
            tx.commit_into(&mut changes);
            (menu, c, unrelated)
        };
        let mut yoga = YogaLayoutEngine::new().expect("yoga");
        yoga.sync_changes(&store, &changes);
        assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(wh(&yoga, c), (80.0, 40.0), "initial before dry probe");
        let limits = OverlayLimits {
            width: Some(200.0),
            height: None,
            min_width: 0.0,
            max_width: 200.0,
            max_height: 800.0,
        };
        let probed = yoga.measure_overlay(&store, menu, &limits, None);
        assert_eq!(probed.map(|s| (s.width, s.height)), Some((200.0, 90.0)), "dry probe result");
        let limits_mid = OverlayLimits {
            width: Some(120.0),
            height: None,
            min_width: 0.0,
            max_width: 120.0,
            max_height: 800.0,
        };
        assert_eq!(
            yoga.measure_overlay(&store, menu, &limits_mid, None).map(|s| (s.width, s.height)),
            Some((120.0, 50.0)),
            "subsequent dry probe must converge cleanly"
        );
        // Trigger a dirty layout on an unrelated sibling without touching `c` or `menu`.
        // (Direct immediate YGNode restoration before any compute_layout is also verified in
        // `overlay_fit::tests::dry_measure_overlay_restores_post_resync_yg_node_immediately`.)
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(unrelated).width(px(30.0));
            tx.commit_into(&mut changes);
        }
        yoga.sync_changes(&store, &changes);
        assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(wh(&yoga, c), (80.0, 40.0), "P2-1 dry probe must not leak mutated child width");
    }

    // P2-1 part 2: hoisted overlay with `w: 50%; min-h: 300; ar: 2` resyncs on viewport-only resize
    // `400x874 -> 1400x874` (`200x300` -> `700x350`).
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let menu = {
            let mut tx = store.tx();
            let menu = tx.create();
            tx.edit::<Layout>(menu)
                .width(Length::percent(50.0))
                .min_height(px(300.0))
                .aspect_ratio(Some(2.0));
            tx.edit::<Overlay>(menu)
                .layer(OverlayLayer::Modal)
                .options(OverlayFlags::OPEN);
            tx.set_children(NodeId::ROOT, &[menu]);
            tx.commit_into(&mut changes);
            menu
        };
        let vp_narrow = Viewport { width: 400.0, height: 874.0, scale_factor: 1.0 };
        let vp_wide = Viewport { width: 1400.0, height: 874.0, scale_factor: 1.0 };
        let (mut taffy, mut yoga) = run_both(&store, &changes, vp_narrow, None);
        assert_eq!(wh(&taffy, menu), (200.0, 300.0), "taffy hoisted overlay narrow");
        assert_eq!(wh(&yoga, menu), (200.0, 300.0), "yoga hoisted overlay narrow");
        assert!(taffy.compute_layout(&store, NodeId::ROOT, vp_wide));
        assert!(yoga.compute_layout(&store, NodeId::ROOT, vp_wide));
        assert_eq!(wh(&taffy, menu), (700.0, 350.0), "taffy hoisted overlay wide");
        assert_eq!(wh(&yoga, menu), (700.0, 350.0), "yoga hoisted overlay wide");
    }

    // P2-3: `outer(Col, w: 200, h: 200)` -> `b(Col, w: 200, h: 50%, flex-start)` -> `img(40x20 replaced, min-h: 50%, ar: 2, shrink: 0)` -> `(100, 50)`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let img = {
            let mut tx = store.tx();
            let (outer, b, img) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(outer)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column)
                .width(px(200.0))
                .height(px(200.0));
            tx.edit::<Layout>(b)
                .flex_direction(FlexDirection::Column)
                .align_items(AlignItems::FlexStart)
                .width(px(200.0))
                .height(Length::percent(50.0))
                .flex_shrink(0.0);
            tx.edit::<Layout>(img)
                .min_height(Length::percent(50.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.edit::<Visual>(img);
            tx.set_children(b, &[img]);
            tx.set_children(outer, &[b]);
            tx.set_children(NodeId::ROOT, &[outer]);
            tx.commit_into(&mut changes);
            img
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, Some((40.0, 20.0)));
        assert_eq!(wh(&taffy, img), (100.0, 50.0), "taffy P2-3");
        assert_eq!(wh(&yoga, img), (100.0, 50.0), "yoga P2-3");
    }
}
