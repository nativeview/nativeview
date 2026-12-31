//! Pass-4 adversarial cross-engine parity regressions (Taffy == Yoga == Chrome Blink):
//! - `P1-1`: `suppress_yoga_min_height_width_backprop` Frame 1 + dynamic `40px <-> 200px` resize,
//!   `flex-grow: 1` row item, and `%` `min-width` / `max-width`.
//! - `P1-2`: `indef_row_ar` `min-width -> min-height` transfer and `%` `min-width` preservation.
//! - `P1-3`: `run_post_width_resync_pass` ordering after deferred fit-content convergence (`Repro A`)
//!   and widened overlay `calc(%)` / `flex: 1 1 0px` relayout (`Repro B`).
//! - `P1-4`: `Position::Absolute` (padding-box CB) and `Position::Fixed` `%`-`calc()` widths.
//! - `P2-1`: `Column <-> Row` flip & reparent with `flex-basis: calc(100% - 20px)`.
//! - `P3-1`: replaced leaf additive physical+logical padding and `%`/`calc(...)` lengths.
//! - `CountingAlloc == 0` on dirty Yoga frames with active `post_width_resync_count` + `deferred_width_count`.

use std::sync::Arc;

use nativeview_engine::Viewport;
use nativeview_layout::{
    LaidOutScene, LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine, TaffyStoreLayout,
    replaced_intrinsic_size,
};
use nativeview_layout_yoga::YogaLayoutEngine;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable};
use nativeview_tables::tables::{
    AlignItems, AnchorSizeMatch, BoxSizing, CalcExpr, CalcOp, CalcTable, DebugId, FlexDirection,
    Layout, Overlay, OverlayFlags, OverlayLayer, OverlayPlacement, Position, Visual, calc_field,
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

/// `P1-1` Repros A (Frame 1 + `40px <-> 200px` resize), B (`flex-grow: 1` row), C (`%` `min-width`).
#[test]
fn pass4_p1_1_yoga_min_height_backprop_frame1_resize_grow_and_pct_min_width() {
    if !require_yoga_or_skip() {
        return;
    }

    // Repro A: Frame 1 + dynamic resize `200px -> 40px -> 200px`.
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
                .align_items(AlignItems::FlexStart)
                .width(px(200.0));
            tx.edit::<Layout>(c)
                .width(Length::percent(50.0))
                .min_height(px(30.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.set_children(b, &[c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, c)
        };
        let (mut taffy, mut yoga) = run_both(&store, &changes, VP, None);
        assert_eq!((wh(&taffy, b), wh(&taffy, c)), ((200.0, 50.0), (100.0, 50.0)), "taffy A f1");
        assert_eq!((wh(&yoga, b), wh(&yoga, c)), ((200.0, 50.0), (100.0, 50.0)), "yoga A f1");

        // Shrink parent `200 -> 40`: `ratio_h = 20 / 2 = 10 <= 30`, must NOT backprop width to 60.
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(b).width(px(40.0));
            tx.commit_into(&mut changes);
        }
        taffy.sync_changes(&store, &changes);
        yoga.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!((wh(&taffy, b), wh(&taffy, c)), ((40.0, 30.0), (20.0, 30.0)), "taffy A 40");
        assert_eq!((wh(&yoga, b), wh(&yoga, c)), ((40.0, 30.0), (20.0, 30.0)), "yoga A 40");

        // Grow parent `40 -> 200`: `ratio_h = 100 / 2 = 50 > 30`, must restore `aspect-ratio`.
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(b).width(px(200.0));
            tx.commit_into(&mut changes);
        }
        taffy.sync_changes(&store, &changes);
        yoga.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!((wh(&taffy, b), wh(&taffy, c)), ((200.0, 50.0), (100.0, 50.0)), "taffy A 200");
        assert_eq!((wh(&yoga, b), wh(&yoga, c)), ((200.0, 50.0), (100.0, 50.0)), "yoga A 200");
    }

    // Repro B: `flex-grow: 1` in row (`b=(400, 200), c=(400, 200)` on Blink & Yoga; note upstream
    // `taffy-0.17.0` `flexbox.rs:863,2036` pre-applies `aspect_ratio` to `style.width` before
    // `flex-grow` runs, while `flex-basis: 100px` matches Blink on both Taffy and Yoga).
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c) = {
            let mut tx = store.tx();
            let (b, c) = (tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Row)
                .align_items(AlignItems::FlexStart)
                .width(px(400.0));
            tx.edit::<Layout>(c)
                .width(px(100.0))
                .flex_grow(1.0)
                .min_height(px(80.0))
                .aspect_ratio(Some(2.0));
            tx.set_children(b, &[c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, c)
        };
        let (_, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!((wh(&yoga, b), wh(&yoga, c)), ((400.0, 200.0), (400.0, 200.0)), "yoga B width+grow");

        let (mut store2, mut changes2) = (NodeStore::new(), ChangeSet::default());
        let (b2, c2) = {
            let mut tx = store2.tx();
            let (b2, c2) = (tx.create(), tx.create());
            tx.edit::<Layout>(b2)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Row)
                .align_items(AlignItems::FlexStart)
                .width(px(400.0));
            tx.edit::<Layout>(c2)
                .flex_basis(px(100.0))
                .flex_grow(1.0)
                .min_height(px(80.0))
                .aspect_ratio(Some(2.0));
            tx.set_children(b2, &[c2]);
            tx.set_children(NodeId::ROOT, &[b2]);
            tx.commit_into(&mut changes2);
            (b2, c2)
        };
        let (taffy2, yoga2) = run_both(&store2, &changes2, VP, None);
        assert_eq!((wh(&taffy2, b2), wh(&taffy2, c2)), ((400.0, 200.0), (400.0, 200.0)), "taffy B basis+grow");
        assert_eq!((wh(&yoga2, b2), wh(&yoga2, c2)), ((400.0, 200.0), (400.0, 200.0)), "yoga B basis+grow");
    }

    // Repro C: `%` `min-width: 80%` raises effective width from `40` to `160` (`160/2 = 80 > 60`).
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
                .align_items(AlignItems::FlexStart)
                .width(px(200.0));
            tx.edit::<Layout>(c)
                .width(Length::percent(20.0))
                .min_width(Length::percent(80.0))
                .min_height(px(60.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.set_children(b, &[c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, c)
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!((wh(&taffy, b), wh(&taffy, c)), ((200.0, 80.0), (160.0, 80.0)), "taffy C");
        assert_eq!((wh(&yoga, b), wh(&yoga, c)), ((200.0, 80.0), (160.0, 80.0)), "yoga C");
    }
}

/// `P1-2` Repros A (`min-w: 100; ar: 2` in indefinite row) and B (`min-w: 80%; min-h: 50; ar: 2`).
#[test]
fn pass4_p1_2_yoga_indef_row_min_width_transfer_and_pct_preservation() {
    if !require_yoga_or_skip() {
        return;
    }

    // Repro A: `min-width: 100; ar: 2` with `min-height: auto` and `min-height: 20px`.
    for (align, min_h) in [
        (AlignItems::Stretch, Length::AUTO),
        (AlignItems::FlexStart, Length::AUTO),
        (AlignItems::Stretch, px(20.0)),
    ] {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c) = {
            let mut tx = store.tx();
            let (b, sib, c) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Row)
                .align_items(align);
            tx.edit::<Layout>(sib).width(px(30.0)).height(px(20.0)).flex_shrink(0.0);
            tx.edit::<Layout>(c)
                .min_width(px(100.0))
                .min_height(min_h)
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.set_children(b, &[sib, c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, c)
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!((wh(&taffy, b), wh(&taffy, c)), ((130.0, 50.0), (100.0, 50.0)), "taffy P1-2 A {align:?}");
        assert_eq!((wh(&yoga, b), wh(&yoga, c)), ((130.0, 50.0), (100.0, 50.0)), "yoga P1-2 A {align:?}");
    }

    // Repro B: `b(fixed row; align-items: flex-start; width: 200)` -> `c(min-w: 80%; min-h: 50; ar: 2)`
    // -> `(200, 80) / (160, 80)`; then resize `b.width` to `100` -> `min_w(80) < 50*2(100)` -> `(100, 50) / (100, 50)`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c) = {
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
                .min_width(Length::percent(80.0))
                .min_height(px(50.0))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.set_children(b, &[c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, c)
        };
        let (mut taffy, mut yoga) = run_both(&store, &changes, VP, None);
        assert_eq!((wh(&taffy, b), wh(&taffy, c)), ((200.0, 80.0), (160.0, 80.0)), "taffy P1-2 B 200");
        assert_eq!((wh(&yoga, b), wh(&yoga, c)), ((200.0, 80.0), (160.0, 80.0)), "yoga P1-2 B 200");

        {
            let mut tx = store.tx();
            tx.edit::<Layout>(b).width(px(100.0));
            tx.commit_into(&mut changes);
        }
        taffy.sync_changes(&store, &changes);
        yoga.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!((wh(&taffy, b), wh(&taffy, c)), ((100.0, 50.0), (100.0, 50.0)), "taffy P1-2 B 100");
        assert_eq!((wh(&yoga, b), wh(&yoga, c)), ((100.0, 50.0), (100.0, 50.0)), "yoga P1-2 B 100");
    }
}

/// `P1-3` Repro A (`b -> row(w: 100%) -> [a(50x20), sc(flex: 1 1 0px)] -> leaf(calc)`), Repro B
/// (widened overlay with `calc(100% - 20px)` and `flex: 1 1 0px` wrapper), and `CountingAlloc == 0`.
#[test]
fn pass4_p1_3_yoga_pass_ordering_widened_overlay_calc_and_zero_allocs() {
    if !require_yoga_or_skip() {
        return;
    }

    // Repro A: `b=(200, 90), row=(200, 70), sc=(150, 70), leaf=(140, 70)`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, sib, row, sc, leaf) = {
            let mut tx = store.tx();
            let (b, sib, row, a, sc, leaf) =
                (tx.create(), tx.create(), tx.create(), tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column);
            tx.edit::<Layout>(sib).width(px(200.0)).height(px(20.0)).flex_shrink(0.0);
            tx.edit::<Layout>(row)
                .flex_direction(FlexDirection::Row)
                .width(Length::percent(100.0))
                .flex_shrink(0.0);
            tx.edit::<Layout>(a).width(px(50.0)).height(px(20.0)).flex_shrink(0.0);
            tx.edit::<Layout>(sc)
                .flex_direction(FlexDirection::Column)
                .flex_grow(1.0)
                .flex_shrink(1.0)
                .flex_basis(px(0.0));
            let res = calc_sub(calc_field::WIDTH, 100.0, 10.0);
            tx.edit::<Layout>(leaf)
                .calc_exprs(Some(&res))
                .width(Length::calc(calc_field::WIDTH))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.set_children(sc, &[leaf]);
            tx.set_children(row, &[a, sc]);
            tx.set_children(b, &[sib, row]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, sib, row, sc, leaf)
        };
        let (mut taffy, mut yoga) = run_both(&store, &changes, VP, None);
        assert_eq!(
            (wh(&taffy, b), wh(&taffy, row), wh(&taffy, sc), wh(&taffy, leaf)),
            ((200.0, 90.0), (200.0, 70.0), (150.0, 70.0), (140.0, 70.0)),
            "taffy P1-3 A"
        );
        assert_eq!(
            (wh(&yoga, b), wh(&yoga, row), wh(&yoga, sc), wh(&yoga, leaf)),
            ((200.0, 90.0), (200.0, 70.0), (150.0, 70.0), (140.0, 70.0)),
            "yoga P1-3 A"
        );

        // Warm up dirty resize and assert strictly 0 Rust heap allocations on Yoga steady-state pass.
        for next_w in [260.0f32, 220.0f32] {
            let mut tx = store.tx();
            tx.edit::<Layout>(sib).width(px(next_w));
            tx.commit_into(&mut changes);
            taffy.sync_changes(&store, &changes);
            yoga.sync_changes(&store, &changes);
            assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
            let (_, allocs) = count_allocs(|| {
                assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
            });
            if next_w == 220.0 {
                assert_eq!(allocs, 0, "Yoga steady-state dirty frame must allocate 0 bytes");
            }
            assert_eq!(wh(&yoga, leaf), wh(&taffy, leaf), "dirty resize {next_w}");
        }
    }

    // Repro B: Open overlay widened from `100px` to `200px` via anchor `size_match(Width)`
    // containing BOTH direct `c(width: calc(100% - 20px); ar: 2)` AND a `flex: 1 1 0px` wrapper.
    {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (anchor, menu, c, leaf) = {
            let mut tx = store.tx();
            let (anchor, menu, c, row, a, sc, leaf) = (
                tx.create(),
                tx.create(),
                tx.create(),
                tx.create(),
                tx.create(),
                tx.create(),
                tx.create(),
            );
            tx.edit::<DebugId>(anchor).id("anc");
            tx.edit::<Layout>(anchor)
                .position(Position::Absolute)
                .inset_left(px(10.0))
                .inset_top(px(10.0))
                .width(px(200.0))
                .height(px(30.0));
            tx.edit::<Layout>(menu).flex_direction(FlexDirection::Column).width(px(100.0));
            tx.edit::<Overlay>(menu)
                .layer(OverlayLayer::Menu)
                .anchor_id("anc")
                .placement(OverlayPlacement::BottomStart)
                .size_match(AnchorSizeMatch::Width)
                .options(OverlayFlags::OPEN | OverlayFlags::AUTO_SIZE);
            let res_c = calc_sub(calc_field::WIDTH, 100.0, 20.0);
            tx.edit::<Layout>(c)
                .calc_exprs(Some(&res_c))
                .width(Length::calc(calc_field::WIDTH))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.edit::<Layout>(row).flex_direction(FlexDirection::Row).flex_shrink(0.0);
            tx.edit::<Layout>(a).width(px(50.0)).height(px(20.0)).flex_shrink(0.0);
            tx.edit::<Layout>(sc)
                .flex_direction(FlexDirection::Column)
                .flex_grow(1.0)
                .flex_shrink(1.0)
                .flex_basis(px(0.0));
            let res_l = calc_sub(calc_field::WIDTH, 100.0, 10.0);
            tx.edit::<Layout>(leaf)
                .calc_exprs(Some(&res_l))
                .width(Length::calc(calc_field::WIDTH))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.set_children(sc, &[leaf]);
            tx.set_children(row, &[a, sc]);
            tx.set_children(menu, &[c, row]);
            tx.set_children(NodeId::ROOT, &[anchor, menu]);
            tx.commit_into(&mut changes);
            (anchor, menu, c, leaf)
        };
        let mut taffy = LaidOutScene::new(TaffyStoreLayout::new());
        let mut yoga = LaidOutScene::new(YogaLayoutEngine::new().expect("yoga"));
        taffy.set_viewport(VP);
        yoga.set_viewport(VP);
        taffy.commit_frame(&store, &changes);
        yoga.commit_frame(&store, &changes);
        assert_eq!(taffy.layout_of(menu).map(|r| (r.width, r.height)), Some((200.0, 160.0)));
        assert_eq!(taffy.layout_of(c).map(|r| (r.width, r.height)), Some((180.0, 90.0)));
        assert_eq!(taffy.layout_of(leaf).map(|r| (r.width, r.height)), Some((140.0, 70.0)));
        assert_eq!(yoga.layout_of(menu), taffy.layout_of(menu), "P1-3 B menu");
        assert_eq!(yoga.layout_of(c), taffy.layout_of(c), "P1-3 B c");
        assert_eq!(yoga.layout_of(leaf), taffy.layout_of(leaf), "P1-3 B leaf");
        let _ = anchor;
    }
}

/// `P1-4` (OOF `Position::Absolute` + `Position::Fixed` `%`-`calc()`), `P2-1` (`Column <-> Row`
/// flip & reparent with `flex-basis: calc(100% - 20px)`), and `P3-1` (replaced leaf additive
/// physical+logical padding + `%`/`calc(...)`).
#[test]
fn pass4_p1_4_oof_calc_p2_1_flex_direction_flip_and_p3_1_replaced_padding_calc() {
    if !require_yoga_or_skip() {
        return;
    }

    // P1-4: `Position::Absolute` inside padded CB (`200px`, padding `10px` -> padding-box `200px`!)
    // and `Position::Fixed` under `ROOT(402x874)`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, abs_c, fix_c) = {
            let mut tx = store.tx();
            let (b, abs_c, fix_c) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .width(px(200.0))
                .height(px(100.0))
                .padding_left(px(10.0))
                .padding_right(px(10.0));
            let res_a = calc_sub(calc_field::WIDTH, 100.0, 20.0);
            tx.edit::<Layout>(abs_c)
                .position(Position::Absolute)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .calc_exprs(Some(&res_a))
                .width(Length::calc(calc_field::WIDTH))
                .aspect_ratio(Some(2.0));
            let res_f = calc_sub(calc_field::WIDTH, 100.0, 20.0);
            tx.edit::<Layout>(fix_c)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .calc_exprs(Some(&res_f))
                .width(Length::calc(calc_field::WIDTH))
                .aspect_ratio(Some(2.0));
            tx.set_children(b, &[abs_c]);
            tx.set_children(NodeId::ROOT, &[b, fix_c]);
            tx.commit_into(&mut changes);
            (b, abs_c, fix_c)
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!(wh(&taffy, b), (200.0, 100.0));
        assert_eq!(wh(&taffy, abs_c), (180.0, 90.0), "taffy P1-4 abs");
        assert_eq!(wh(&yoga, abs_c), (180.0, 90.0), "yoga P1-4 abs");
        assert_eq!(wh(&taffy, fix_c), (382.0, 191.0), "taffy P1-4 fixed");
        assert_eq!(wh(&yoga, fix_c), (382.0, 191.0), "yoga P1-4 fixed");
    }

    // P2-1: `Column -> Row -> Column` flip and reparent with `flex-basis: calc(100% - 20px)`
    // under definite-width auto-height parent (`height: auto` so vertical `%` basis is indefinite).
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (p, p_row, c) = {
            let mut tx = store.tx();
            let (p, p_row, c) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(p)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column)
                .width(px(200.0));
            tx.edit::<Layout>(p_row)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(150.0))
                .flex_direction(FlexDirection::Row)
                .width(px(260.0));
            let res = calc_sub(calc_field::FLEX_BASIS, 100.0, 20.0);
            tx.edit::<Layout>(c)
                .calc_exprs(Some(&res))
                .flex_basis(Length::calc(calc_field::FLEX_BASIS))
                .min_height(px(40.0))
                .flex_shrink(0.0);
            tx.set_children(p, &[c]);
            tx.set_children(NodeId::ROOT, &[p, p_row]);
            tx.commit_into(&mut changes);
            (p, p_row, c)
        };
        let (mut taffy, mut yoga) = run_both(&store, &changes, VP, None);
        assert_eq!(wh(&taffy, c), (200.0, 40.0), "taffy P2-1 initial col");
        assert_eq!(wh(&yoga, c), (200.0, 40.0), "yoga P2-1 initial col");

        // Flip to Row: `flex-basis: calc(100% - 20px)` -> `180px` width!
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(p).flex_direction(FlexDirection::Row);
            tx.commit_into(&mut changes);
        }
        taffy.sync_changes(&store, &changes);
        yoga.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(wh(&taffy, c), (180.0, 40.0), "taffy P2-1 row");
        assert_eq!(wh(&yoga, c), (180.0, 40.0), "yoga P2-1 row");

        // Flip back to Column: `c` stretches to `200px` and `post_width_resync_count` drops cleanly.
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(p).flex_direction(FlexDirection::Column);
            tx.commit_into(&mut changes);
        }
        taffy.sync_changes(&store, &changes);
        yoga.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(wh(&taffy, c), (200.0, 40.0), "taffy P2-1 restored col");
        assert_eq!(wh(&yoga, c), (200.0, 40.0), "yoga P2-1 restored col");

        // Reparent `c` from Column `p` into Row `p_row` (`width: 260px`) -> `240x40`!
        {
            let mut tx = store.tx();
            tx.set_children(p, &[]);
            tx.set_children(p_row, &[c]);
            tx.commit_into(&mut changes);
        }
        taffy.sync_changes(&store, &changes);
        yoga.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(wh(&taffy, c), (240.0, 40.0), "taffy P2-1 reparent row");
        assert_eq!(wh(&yoga, c), (240.0, 40.0), "yoga P2-1 reparent row");
    }

    // P3-1: Replaced leaf (`40x20`) with additive `padding_left: 6` + `padding_phys_left: 4` (= 10)
    // and `min-height: calc(50% - 10px)` inside `b(width: 200; height: 200)` (`min_h = 90` -> `180x90`).
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let img = {
            let mut tx = store.tx();
            let (b, img) = (tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column)
                .align_items(AlignItems::FlexStart)
                .width(px(200.0))
                .height(px(200.0));
            let res = calc_sub(calc_field::MIN_HEIGHT, 50.0, 10.0);
            tx.edit::<Visual>(img);
            tx.edit::<Layout>(img)
                .box_sizing(BoxSizing::BorderBox)
                .padding_left(px(6.0))
                .padding_right(px(6.0))
                .padding_phys_left(4.0)
                .padding_phys_right(4.0)
                .calc_exprs(Some(&res))
                .min_height(Length::calc(calc_field::MIN_HEIGHT))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.set_children(b, &[img]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            img
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, Some((40.0, 20.0)));
        assert_eq!(wh(&taffy, img), (180.0, 90.0), "taffy P3-1");
        assert_eq!(wh(&yoga, img), (180.0, 90.0), "yoga P3-1");
    }
}
