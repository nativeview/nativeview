//! Ratios and rounding, the same in Taffy, Yoga and Chrome:
//! - `P0-1`: internal-only `flex-wrap` ULP shave never leaks outer width into enclosing wrapping
//!   parents (`B1`), HiDPI `scale = 2.0` half-pixel boundaries, or `f32::MAX`.
//! - `P1-5`: `border-box` `pb_w <= eff_w` tautology fix (`C2c`) and symmetric vertical dual
//!   (`C1a`, `C1b`, `C1c`, `C1d`).
//! - `P1-6`: single-axis `min-width` / `min-height` ratio transfers (`C2b`, single-axis `min-w`,
//!   definite-height Row `min-h`).
//! - `P1-7`: flexible `aspect-ratio` items (`C3a` grow with sibling, `A4c` clipped shrink, and
//!   dirty Frame-2 fit-content shrink `400 -> 60` with `CountingAlloc == 0`).
//! - `P2-1`: `measure_root` preserves un-clamped intermediate passes and restores `root` styles.
//! - `P2-2`: `parent_definite_axis_basis` honors ancestor `min`/`max` clamps (`E1a-img`), `%`
//!   padding, stretched definite ancestors, and OOF opposing-inset ancestors.

use std::sync::Arc;

use nativeview_engine::Viewport;
use nativeview_layout::{
    LeafMeasureContext, LeafMeasureHook, Size, SizeConstraints, StoreLayoutEngine,
    TaffyStoreLayout, replaced_intrinsic_size,
};
use nativeview_layout_yoga::YogaLayoutEngine;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable};
use nativeview_tables::tables::{
    AlignItems, BoxSizing, CalcExpr, CalcOp, CalcTable, FlexDirection, FlexWrap, Layout, Overflow,
    Position, Visual, calc_field,
};
use nativeview_test_support::count_allocs;

use crate::require::require_yoga_or_skip;

const VP: Viewport = Viewport { width: 402.0, height: 874.0, scale_factor: 1.0 };

fn px(v: f32) -> Length {
    Length::points(v)
}

fn fixed(tx: &mut nativeview_store::Transaction<'_>, dir: FlexDirection) -> NodeId {
    let n = tx.create();
    tx.edit::<Layout>(n).position(Position::Fixed).inset_left(px(0.0)).inset_top(px(0.0)).flex_direction(dir);
    n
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

/// `P0-1`: locking a `flex-wrap: wrap` fit-content host never widens its outer border-box width
/// (`B1` `(200, 24)`), preserves HiDPI `scale = 2.0` rounding (`500.24985 -> 500.0`), and stays
/// finite on `f32::MAX`.
#[test]
fn a_wrapping_box_keeps_its_exact_outer_width() {
    if !require_yoga_or_skip() {
        return;
    }
    // B1: enclosing `flex-wrap: wrap` (`w: 200`) containing `[a(100x24), inner(wrap -> badge(100x24, max-w: 100%))]`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (outer, inner) = {
            let mut tx = store.tx();
            let outer = fixed(&mut tx, FlexDirection::Row);
            let (a, inner, badge) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(outer).flex_wrap(FlexWrap::Wrap).width(px(200.0));
            tx.edit::<Layout>(a).width(px(100.0)).height(px(24.0)).flex_shrink(0.0);
            tx.edit::<Layout>(inner).flex_direction(FlexDirection::Row).flex_wrap(FlexWrap::Wrap).flex_shrink(0.0);
            tx.edit::<Layout>(badge).width(px(100.0)).height(px(24.0)).max_width(Length::percent(100.0)).flex_shrink(0.0);
            tx.set_children(inner, &[badge]);
            tx.set_children(outer, &[a, inner]);
            tx.set_children(NodeId::ROOT, &[outer]);
            tx.commit_into(&mut changes);
            (outer, inner)
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!((wh(&taffy, outer), wh(&taffy, inner)), ((200.0, 24.0), (100.0, 24.0)), "B1 taffy");
        assert_eq!((wh(&yoga, outer), wh(&yoga, inner)), ((200.0, 24.0), (100.0, 24.0)), "B1 yoga");
    }

    // HiDPI `scale = 2.0`: `500.24985` is within 4 ULP of `500.25`; deferred wrap host must NOT
    // add any outer-width ULP bias vs an identical non-deferred Yoga host (both stay `500.0`,
    // never pushed to `500.5`).
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (host, ref_host) = {
            let mut tx = store.tx();
            let (host, ref_host) = (fixed(&mut tx, FlexDirection::Row), fixed(&mut tx, FlexDirection::Row));
            let (badge, ref_badge) = (tx.create(), tx.create());
            tx.edit::<Layout>(host).flex_wrap(FlexWrap::Wrap);
            tx.edit::<Layout>(badge).width(px(500.24985)).height(px(20.0)).max_width(Length::percent(100.0)).flex_shrink(0.0);
            tx.edit::<Layout>(ref_host).inset_top(px(30.0)).flex_wrap(FlexWrap::Wrap);
            tx.edit::<Layout>(ref_badge).width(px(500.24985)).height(px(20.0)).flex_shrink(0.0);
            tx.set_children(host, &[badge]);
            tx.set_children(ref_host, &[ref_badge]);
            tx.set_children(NodeId::ROOT, &[host, ref_host]);
            tx.commit_into(&mut changes);
            (host, ref_host)
        };
        let vp_2x = Viewport { width: 800.0, height: 600.0, scale_factor: 2.0 };
        let mut yoga = YogaLayoutEngine::new().expect("yoga");
        yoga.sync_changes(&store, &changes);
        assert!(yoga.compute_layout(&store, NodeId::ROOT, vp_2x));
        assert_eq!(wh(&yoga, host), wh(&yoga, ref_host), "deferred wrap host must match non-deferred Yoga at 2x");
        assert_eq!(wh(&yoga, host), (500.0, 20.0), "HiDPI 2x must stay 500.0, not 500.5");
    }

    // `f32::MAX` width safety: must not produce NaN or panic.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let host = {
            let mut tx = store.tx();
            let host = fixed(&mut tx, FlexDirection::Row);
            let badge = tx.create();
            tx.edit::<Layout>(host).flex_wrap(FlexWrap::Wrap);
            tx.edit::<Layout>(badge).width(px(f32::MAX)).height(px(20.0)).max_width(Length::percent(100.0)).flex_shrink(0.0);
            tx.set_children(host, &[badge]);
            tx.set_children(NodeId::ROOT, &[host]);
            tx.commit_into(&mut changes);
            host
        };
        let mut yoga = YogaLayoutEngine::new().expect("yoga");
        yoga.sync_changes(&store, &changes);
        assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
        let r = yoga.layout_of(host).expect("host rect");
        assert!(r.width.is_finite() && r.height.is_finite(), "f32::MAX must not yield NaN");
    }
}

/// `P1-5`: `border-box` `pb_w <= eff_w` tautology fix (`C2c`) and symmetric vertical dual
/// (`C1a`, `C1b`, `C1c`, `C1d`).
#[test]
fn limits_and_padding_apply_before_the_ratio_in_both_directions() {
    if !require_yoga_or_skip() {
        return;
    }
    // C2c: `border-box, w: 10%, min-w: 20%, pad: 0 60, ar: 1` in `w: 200` => `(120, 120)`.
    {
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
            tx.edit::<Layout>(c)
                .box_sizing(BoxSizing::BorderBox)
                .width(Length::percent(10.0))
                .min_width(Length::percent(20.0))
                .padding_left(px(60.0))
                .padding_right(px(60.0))
                .aspect_ratio(Some(1.0))
                .flex_shrink(0.0);
            tx.set_children(b, &[c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            c
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!(wh(&taffy, c), (120.0, 120.0), "C2c taffy");
        assert_eq!(wh(&yoga, c), (120.0, 120.0), "C2c yoga");
    }

    // Vertical duals (`C1a`–`C1d`) inside `b(Col, flex-start, w: 200, h: 200)`.
    let cases = [
        ("C1a", Length::percent(20.0), Some(Length::percent(80.0)), None, None, 0.0, 2.0, (320.0, 160.0)),
        ("C1b", Length::percent(100.0), None, Some(px(50.0)), None, 0.0, 2.0, (100.0, 50.0)),
        ("C1c", px(20.0), None, None, Some(px(50.0)), 30.0, 1.0, (60.0, 60.0)),
        ("C1d", px(40.0), None, None, Some(px(100.0)), 0.0, 2.0, (100.0, 40.0)),
    ];
    for (tag, h, min_h, max_h, min_w, pad_y, ar, expected) in cases {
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
                .width(px(200.0))
                .height(px(200.0));
            let mut ce = tx.edit::<Layout>(c)
                .box_sizing(BoxSizing::BorderBox)
                .height(h)
                .aspect_ratio(Some(ar))
                .flex_shrink(0.0);
            if let Some(v) = min_h { ce = ce.min_height(v); }
            if let Some(v) = max_h { ce = ce.max_height(v); }
            if let Some(v) = min_w { ce = ce.min_width(v); }
            if pad_y > 0.0 { ce = ce.padding_top(px(pad_y)).padding_bottom(px(pad_y)); }
            let _ = ce;
            tx.set_children(b, &[c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            c
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!(wh(&taffy, c), expected, "{tag} taffy");
        assert_eq!(wh(&yoga, c), expected, "{tag} yoga");
    }
}

/// `P1-6`: single-axis `min-width` / `min-height` ratio transfer (`C2b`, single-axis `min-w`,
/// definite-height Row `min-h`).
#[test]
fn one_minimum_goes_through_the_ratio() {
    if !require_yoga_or_skip() {
        return;
    }
    // C2b: `Row(w: 200, flex-start)` -> `c(border-box, pad: 0 60, min-w: 40, ar: 2)` => `(120, 60)`.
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
        assert_eq!(wh(&taffy, c), (120.0, 60.0), "C2b taffy");
        assert_eq!(wh(&yoga, c), (120.0, 60.0), "C2b yoga");
    }

    // Single-axis `min-w: 80, ar: 2` in `Col(w: 200, flex-start)` => `(80, 40)`.
    {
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
            tx.edit::<Layout>(c).min_width(px(80.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.set_children(b, &[c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            c
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!(wh(&taffy, c), (80.0, 40.0), "single min-w taffy");
        assert_eq!(wh(&yoga, c), (80.0, 40.0), "single min-w yoga");
    }

    // Single-axis `min-h: 40, ar: 2` in definite-height `Row(w: 200, h: 200, flex-start)` => `(80, 40)`.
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
                .width(px(200.0))
                .height(px(200.0));
            tx.edit::<Layout>(c).min_height(px(40.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.set_children(b, &[c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            c
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!(wh(&taffy, c), (80.0, 40.0), "single min-h def row taffy");
        assert_eq!(wh(&yoga, c), (80.0, 40.0), "single min-h def row yoga");
    }
}

/// `P1-7`: flexible `aspect-ratio` items (`C3a` grow with sibling, `A4c` clipped shrink with
/// dynamic resize, and dirty Frame-2 fit-content shrink `400 -> 60` with `CountingAlloc == 0`).
#[test]
fn a_ratio_item_grows_and_shrinks_before_its_ratio() {
    if !require_yoga_or_skip() {
        return;
    }
    // C3a: `Row(w: 300, flex-start)` -> `[sib(240x20), c(w: 20, min-h: 100, ar: 2, grow: 1)]` => `(300, 100) / (60, 100)`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (row, c) = {
            let mut tx = store.tx();
            let (row, sib, c) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(row)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Row)
                .align_items(AlignItems::FlexStart)
                .width(px(300.0));
            tx.edit::<Layout>(sib).width(px(240.0)).height(px(20.0)).flex_shrink(0.0);
            tx.edit::<Layout>(c)
                .width(px(20.0))
                .min_height(px(100.0))
                .aspect_ratio(Some(2.0))
                .flex_grow(1.0);
            tx.set_children(row, &[sib, c]);
            tx.set_children(NodeId::ROOT, &[row]);
            tx.commit_into(&mut changes);
            (row, c)
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!((wh(&taffy, row), wh(&taffy, c)), ((300.0, 100.0), (60.0, 100.0)), "C3a taffy");
        assert_eq!((wh(&yoga, row), wh(&yoga, c)), ((300.0, 100.0), (60.0, 100.0)), "C3a yoga");
    }

    // A4c: `Row(w: 60 -> 300 -> 60)` -> `c(w: 200, shrink: 1, min-h: 50, ar: 2, overflow: hidden)`.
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
                .width(px(60.0));
            tx.edit::<Layout>(c)
                .width(px(200.0))
                .flex_shrink(1.0)
                .min_height(px(50.0))
                .aspect_ratio(Some(2.0));
            tx.edit::<Visual>(c).overflow_x(Overflow::Hidden).overflow_y(Overflow::Hidden);
            tx.set_children(row, &[c]);
            tx.set_children(NodeId::ROOT, &[row]);
            tx.commit_into(&mut changes);
            (row, c)
        };
        let (mut taffy, mut yoga) = run_both(&store, &changes, VP, None);
        assert_eq!(wh(&taffy, c), (60.0, 50.0), "A4c narrow taffy");
        assert_eq!(wh(&yoga, c), (60.0, 50.0), "A4c narrow yoga");
        for (w, expected) in [(300.0, (200.0, 100.0)), (60.0, (60.0, 50.0))] {
            let mut tx = store.tx();
            tx.edit::<Layout>(row).width(px(w));
            tx.commit_into(&mut changes);
            taffy.sync_changes(&store, &changes);
            yoga.sync_changes(&store, &changes);
            assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
            assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
            assert_eq!(wh(&taffy, c), expected, "A4c resize {w} taffy");
            assert_eq!(wh(&yoga, c), expected, "A4c resize {w} yoga");
        }
    }

    // Dirty Frame-2 fit-content shrink (`sib: 400 -> 60` with `row(w: 100%) -> c(w: 20, grow: 1,
    // min-h: 100, ar: 2)` untouched) must NOT leave stale `has_aspect_ratio = 1` inflating `b` to
    // `200px`, matching Blink/Taffy `(60, 120) / (60, 100)` with `CountingAlloc == 0`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, sib, c) = {
            let mut tx = store.tx();
            let (b, sib, row, c) = (tx.create(), tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column);
            tx.edit::<Layout>(sib).width(px(400.0)).height(px(20.0)).flex_shrink(0.0);
            tx.edit::<Layout>(row)
                .flex_direction(FlexDirection::Row)
                .width(Length::percent(100.0))
                .flex_shrink(0.0);
            tx.edit::<Layout>(c)
                .width(px(20.0))
                .flex_grow(1.0)
                .min_height(px(100.0))
                .aspect_ratio(Some(2.0));
            tx.set_children(row, &[c]);
            tx.set_children(b, &[sib, row]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, sib, c)
        };
        let (mut taffy, mut yoga) = run_both(&store, &changes, VP, None);
        assert_eq!((wh(&taffy, b), wh(&taffy, c)), ((400.0, 220.0), (400.0, 200.0)), "Frame 1 taffy");
        assert_eq!((wh(&yoga, b), wh(&yoga, c)), ((400.0, 220.0), (400.0, 200.0)), "Frame 1 yoga");
        // Warm up shrink + grow once, then verify 0 heap allocs on steady-state dirty frames.
        for w in [60.0, 400.0] {
            let mut tx = store.tx();
            tx.edit::<Layout>(sib).width(px(w));
            tx.commit_into(&mut changes);
            taffy.sync_changes(&store, &changes);
            yoga.sync_changes(&store, &changes);
            assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
            assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
        }
        let mut tx = store.tx();
        tx.edit::<Layout>(sib).width(px(60.0));
        tx.commit_into(&mut changes);
        let (_, allocs) = count_allocs(|| {
            yoga.sync_changes(&store, &changes);
            assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
        });
        assert_eq!(allocs, 0, "steady-state dirty shrink frame must allocate 0 times");
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!((wh(&taffy, b), wh(&taffy, c)), ((60.0, 120.0), (60.0, 100.0)), "Frame 2 shrink taffy");
        assert_eq!((wh(&yoga, b), wh(&yoga, c)), ((60.0, 120.0), (60.0, 100.0)), "Frame 2 shrink yoga");
    }
}

/// `P2-1`: `measure_root` does not pin `root_yg` to `min_h` across intermediate convergence passes
/// and restores `root_yg`'s original `YGValue`s on return.
#[test]
fn measuring_a_root_does_not_change_it() {
    if !require_yoga_or_skip() {
        return;
    }
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let root = {
        let mut tx = store.tx();
        let (root, wrap, c) = (tx.create(), tx.create(), tx.create());
        tx.edit::<Layout>(root).flex_direction(FlexDirection::Column).width(px(200.0));
        tx.edit::<Layout>(wrap)
            .flex_direction(FlexDirection::Column)
            .width(Length::percent(100.0))
            .flex_shrink(0.0);
        let ct = calc_sub(calc_field::WIDTH, 100.0, 20.0);
        tx.edit::<Layout>(c)
            .calc_exprs(Some(&ct))
            .width(Length::calc(calc_field::WIDTH))
            .aspect_ratio(Some(1.0))
            .flex_shrink(0.0);
        tx.set_children(wrap, &[c]);
        tx.set_children(root, &[wrap]);
        tx.set_children(NodeId::ROOT, &[root]);
        tx.commit_into(&mut changes);
        root
    };
    let mut taffy = TaffyStoreLayout::new();
    let mut yoga = YogaLayoutEngine::new().expect("yoga");
    taffy.sync_changes(&store, &changes);
    yoga.sync_changes(&store, &changes);
    let cons_min50 = SizeConstraints { min_w: 0.0, max_w: 400.0, min_h: 50.0, max_h: 800.0 };
    let tm = taffy.measure_root(&store, root, cons_min50, false);
    let ym = yoga.measure_root(&store, root, cons_min50, false);
    assert_eq!((tm.width, tm.height), (200.0, 180.0), "measure_root min_h=50 taffy");
    assert_eq!((ym.width, ym.height), (200.0, 180.0), "measure_root min_h=50 yoga");
    // Re-measuring with a loose `min_h: 0` after `c` shrinks below `50` must return `10` (not `50`);
    // direct single-`YGNode` `shim.cpp::restore_yg_value` restoration is covered by
    // `overlay_fit::tests::nv_yg_node_measure_layout_restores_min_height_between_calls`.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(root).width(px(30.0));
        tx.commit_into(&mut changes);
    }
    taffy.sync_changes(&store, &changes);
    yoga.sync_changes(&store, &changes);
    let cons_loose = SizeConstraints::loose(400.0, 800.0);
    let tm2 = taffy.measure_root(&store, root, cons_loose, false);
    let ym2 = yoga.measure_root(&store, root, cons_loose, false);
    assert_eq!((tm2.width, tm2.height), (30.0, 10.0), "shrunk measure_root taffy");
    assert_eq!((ym2.width, ym2.height), (30.0, 10.0), "shrunk measure_root yoga");
}

/// `P2-2`: `parent_definite_axis_basis` resolves ancestor `min`/`max` clamps (`E1a-img`), `%`
/// vertical padding, stretched definite ancestors, and OOF opposing-inset ancestors.
#[test]
fn a_share_in_an_image_resolves_against_its_parent() {
    if !require_yoga_or_skip() {
        return;
    }
    // E1a-img: `outer(Col, 200x200) -> b(Col, w: 200, h: 50%, max-h: 80) -> img(40x20, min-h: 50%, ar: 2)` => `(80, 40)`.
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
                .max_height(px(80.0));
            tx.edit::<Layout>(img).min_height(Length::percent(50.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.edit::<Visual>(img);
            tx.set_children(b, &[img]);
            tx.set_children(outer, &[b]);
            tx.set_children(NodeId::ROOT, &[outer]);
            tx.commit_into(&mut changes);
            img
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, Some((40.0, 20.0)));
        assert_eq!(wh(&taffy, img), (80.0, 40.0), "E1a-img taffy");
        assert_eq!(wh(&yoga, img), (80.0, 40.0), "E1a-img yoga");
    }

    // `%` vertical padding on ancestor (`25%` of `200px` width = `50px` each -> inner height `100px` -> `img = (100, 50)`).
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
                .box_sizing(BoxSizing::BorderBox)
                .flex_direction(FlexDirection::Column)
                .align_items(AlignItems::FlexStart)
                .width(px(200.0))
                .height(Length::percent(100.0))
                .padding_top(Length::percent(25.0))
                .padding_bottom(Length::percent(25.0));
            tx.edit::<Layout>(img).min_height(Length::percent(50.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.edit::<Visual>(img);
            tx.set_children(b, &[img]);
            tx.set_children(outer, &[b]);
            tx.set_children(NodeId::ROOT, &[outer]);
            tx.commit_into(&mut changes);
            img
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, Some((40.0, 20.0)));
        assert_eq!(wh(&taffy, img), (100.0, 50.0), "pct pad ancestor taffy");
        assert_eq!(wh(&yoga, img), (100.0, 50.0), "pct pad ancestor yoga");
    }

    // Stretched definite-height Row ancestor (`outer(Row, 200x100) -> b(Col, w: 200, h: auto) -> img(min-h: 50%, ar: 2)` => `(100, 50)`).
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let img = {
            let mut tx = store.tx();
            let (outer, b, img) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(outer)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Row)
                .width(px(200.0))
                .height(px(100.0));
            tx.edit::<Layout>(b)
                .flex_direction(FlexDirection::Column)
                .align_items(AlignItems::FlexStart)
                .width(px(200.0));
            tx.edit::<Layout>(img).min_height(Length::percent(50.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.edit::<Visual>(img);
            tx.set_children(b, &[img]);
            tx.set_children(outer, &[b]);
            tx.set_children(NodeId::ROOT, &[outer]);
            tx.commit_into(&mut changes);
            img
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, Some((40.0, 20.0)));
        assert_eq!(wh(&taffy, img), (100.0, 50.0), "stretched ancestor taffy");
        assert_eq!(wh(&yoga, img), (100.0, 50.0), "stretched ancestor yoga");
    }

    // OOF top+bottom inset ancestor (`outer(Relative, 200x200) -> b(Absolute, top: 50, bottom: 50) -> img(min-h: 50%, ar: 2)` => `(100, 50)`).
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let img = {
            let mut tx = store.tx();
            let (outer, b, img) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(outer)
                .position(Position::Relative)
                .width(px(200.0))
                .height(px(200.0));
            tx.edit::<Layout>(b)
                .position(Position::Absolute)
                .inset_left(px(0.0))
                .inset_top(px(50.0))
                .inset_bottom(px(50.0))
                .flex_direction(FlexDirection::Column)
                .align_items(AlignItems::FlexStart)
                .width(px(200.0));
            tx.edit::<Layout>(img).min_height(Length::percent(50.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.edit::<Visual>(img);
            tx.set_children(b, &[img]);
            tx.set_children(outer, &[b]);
            tx.set_children(NodeId::ROOT, &[outer]);
            tx.commit_into(&mut changes);
            img
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, Some((40.0, 20.0)));
        assert_eq!(wh(&taffy, img), (100.0, 50.0), "oof inset ancestor taffy");
        assert_eq!(wh(&yoga, img), (100.0, 50.0), "oof inset ancestor yoga");
    }
}
