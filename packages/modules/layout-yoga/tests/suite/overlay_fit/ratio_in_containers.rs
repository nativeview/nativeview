//! Boxes with a ratio, images and wrapping rows in containers of every kind, the same in Taffy, Yoga
//! and Chrome.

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
    Position, Scroll, ScrollAxes, Visual, calc_field,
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

/// directly exercises `shave_flex_wrap_ulp_deficit == true` across the
/// `256.0` f32 exponent boundary (`[83.45, 83.45, 83.45]`, `sum = 250.34999`, `settled_w = 258.34998`,
/// `settled_w - 8.0 = 250.34998 < sum`) for `content-box`, `border-box`, multi-line Pass 1,
/// `Layout::ORDER`, and uniform `border-width: 4px` (preserving vertical height `33.0`).
#[test]
fn a_line_that_fits_exactly_does_not_break() {
    if !require_yoga_or_skip() {
        return;
    }
    // 1. Single-line `256.0` boundary on BOTH `content-box` and `border-box` with `padding: 0 4px`.
    for (label, bs) in [("content-box", BoxSizing::ContentBox), ("border-box", BoxSizing::BorderBox)] {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let grp = {
            let mut tx = store.tx();
            let grp = fixed(&mut tx, FlexDirection::Row);
            tx.edit::<Layout>(grp).box_sizing(bs).flex_wrap(FlexWrap::Wrap).padding_left(px(4.0)).padding_right(px(4.0));
            let kids: Vec<_> = (0..3).map(|_| {
                let k = tx.create();
                tx.edit::<Layout>(k).width(px(83.45)).height(px(24.0)).max_width(Length::percent(100.0)).flex_shrink(0.0);
                k
            }).collect();
            tx.set_children(grp, &kids);
            tx.set_children(NodeId::ROOT, &[grp]);
            tx.commit_into(&mut changes);
            grp
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!(wh(&taffy, grp).1, 24.0, "{label} taffy single-line");
        assert_eq!(wh(&yoga, grp), wh(&taffy, grp), "{label} yoga matches taffy (no spurious wrap)");
    }

    // 2. Multi-line Pass 1 (`max-width: 260px` leaves Line 1 `[83.45 x 3]` + Line 2 `[200.0]`) and
    //    `Layout::ORDER` reordering so Line 1 items come from non-adjacent DOM slots.
    for (label, use_order) in [("multi-line DOM order", false), ("multi-line Layout::ORDER", true)] {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let grp = {
            let mut tx = store.tx();
            let grp = fixed(&mut tx, FlexDirection::Row);
            tx.edit::<Layout>(grp)
                .box_sizing(BoxSizing::BorderBox)
                .flex_wrap(FlexWrap::Wrap)
                .max_width(px(260.0))
                .padding_left(px(4.0))
                .padding_right(px(4.0));
            let specs: &[(f32, i32)] = if use_order {
                &[(200.0, 2), (83.45, 1), (83.45, 1), (83.45, 1)]
            } else {
                &[(83.45, 0), (83.45, 0), (83.45, 0), (200.0, 0)]
            };
            let kids: Vec<_> = specs.iter().map(|&(w, ord)| {
                let k = tx.create();
                let mut ke = tx.edit::<Layout>(k).width(px(w)).height(px(24.0)).max_width(Length::percent(100.0)).flex_shrink(0.0);
                if ord != 0 { ke = ke.order(ord); }
                let _ = ke;
                k
            }).collect();
            tx.set_children(grp, &kids);
            tx.set_children(NodeId::ROOT, &[grp]);
            tx.commit_into(&mut changes);
            grp
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        // Chrome: 260 x 48. Taffy stops at the longest line (258): see `docs/UPSTREAM.md`.
        assert_eq!(wh(&taffy, grp), (258.0, 48.0), "{label} taffy 2 lines");
        assert_eq!(wh(&yoga, grp), (260.0, 48.0), "{label} yoga stays 2 lines (48px, not 72px)");
    }

    // 3. Uniform `border-width: 4px`, `padding: 0`, children `83.45 x 24.5`: true height `32.5`
    //    rounds to `33.0` at `scale = 1.0` (must NOT shave `YGEdgeAll` down to `32.0`).
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let grp = {
            let mut tx = store.tx();
            let grp = fixed(&mut tx, FlexDirection::Row);
            tx.edit::<Layout>(grp).flex_wrap(FlexWrap::Wrap);
            tx.edit::<Visual>(grp).border_width(4.0);
            let kids: Vec<_> = (0..3).map(|_| {
                let k = tx.create();
                tx.edit::<Layout>(k).width(px(83.45)).height(px(24.5)).max_width(Length::percent(100.0)).flex_shrink(0.0);
                k
            }).collect();
            tx.set_children(grp, &kids);
            tx.set_children(NodeId::ROOT, &[grp]);
            tx.commit_into(&mut changes);
            grp
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!(wh(&taffy, grp).1, 33.0, "uniform border taffy height");
        assert_eq!(wh(&yoga, grp), wh(&taffy, grp), "uniform border yoga keeps exact 33.0 height");
    }
}

/// flexible `%`-width `aspect-ratio` item inside a fit-content container keeps
/// `ar_flex_resync` enabled so it grows to `400px` and computes `400 / 2 = 200px` height.
#[test]
fn a_ratio_item_grows_in_a_box_that_fits_its_contents() {
    if !require_yoga_or_skip() {
        return;
    }
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let (b, c) = {
        let mut tx = store.tx();
        let b = fixed(&mut tx, FlexDirection::Column);
        let (sib, row, c) = (tx.create(), tx.create(), tx.create());
        tx.edit::<Layout>(sib).width(px(400.0)).height(px(20.0)).flex_shrink(0.0);
        tx.edit::<Layout>(row)
            .flex_direction(FlexDirection::Row)
            .align_items(AlignItems::FlexStart)
            .width(Length::percent(100.0))
            .flex_shrink(0.0);
        tx.edit::<Layout>(c)
            .width(Length::percent(10.0))
            .flex_grow(1.0)
            .min_height(px(100.0))
            .aspect_ratio(Some(2.0));
        tx.set_children(row, &[c]);
        tx.set_children(b, &[sib, row]);
        tx.set_children(NodeId::ROOT, &[b]);
        tx.commit_into(&mut changes);
        (b, c)
    };
    let (taffy, yoga) = run_both(&store, &changes, VP, None);
    assert_eq!((wh(&taffy, b), wh(&taffy, c)), ((400.0, 220.0), (400.0, 200.0)), "taffy");
    assert_eq!((wh(&yoga, b), wh(&yoga, c)), ((400.0, 220.0), (400.0, 200.0)), "yoga");
}

/// `ScrollAxes::Both` clipped shrink (`A4c`), Flexbox §4.5 visible-overflow
/// parity (`A4b`, `A4d`, `A4e`, `A4f` horiz+vert, `B1a`, `B1b`), and `flex-basis` clipped grow.
#[test]
fn the_automatic_minimum_goes_through_the_ratio_unless_the_item_clips() {
    if !require_yoga_or_skip() {
        return;
    }
    // A4c with `ScrollAxes::Both` instead of `Visual::Overflow::Hidden` => `(60, 50)`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let c = {
            let mut tx = store.tx();
            let b = fixed(&mut tx, FlexDirection::Row);
            let c = tx.create();
            tx.edit::<Layout>(b).align_items(AlignItems::FlexStart).width(px(60.0));
            tx.edit::<Layout>(c).width(px(200.0)).flex_shrink(1.0).min_height(px(50.0)).aspect_ratio(Some(2.0));
            tx.edit::<Scroll>(c).axes(ScrollAxes::Both);
            tx.set_children(b, &[c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            c
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!(wh(&taffy, c), (60.0, 50.0), "A4c ScrollAxes::Both taffy");
        assert_eq!(wh(&yoga, c), (60.0, 50.0), "A4c ScrollAxes::Both yoga");
    }

    // A4b (empty visible leaf) & A4d/A4e/A4f (container visible overflow) & B1a (wide content).
    for (label, w, min_h, child_w, exp) in [
        ("A4b empty visible", 100.0, 50.0, None, (100.0, 50.0)),
        ("A4d min-h 40", 100.0, 40.0, Some(10.0), (80.0, 40.0)),
        ("A4e min-h 80", 100.0, 80.0, Some(10.0), (100.0, 80.0)),
        ("A4f min-h 50", 100.0, 50.0, Some(10.0), (100.0, 50.0)),
    ] {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let c = {
            let mut tx = store.tx();
            let b = fixed(&mut tx, FlexDirection::Row);
            let c = tx.create();
            tx.edit::<Layout>(b).align_items(AlignItems::FlexStart).width(px(60.0));
            tx.edit::<Layout>(c)
                .flex_direction(FlexDirection::Column)
                .width(px(w))
                .flex_shrink(1.0)
                .min_height(px(min_h))
                .aspect_ratio(Some(2.0));
            if let Some(cw) = child_w {
                let x = tx.create();
                tx.edit::<Layout>(x).width(px(cw)).height(px(10.0)).flex_shrink(0.0);
                tx.set_children(c, &[x]);
            }
            tx.set_children(b, &[c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            c
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!(wh(&taffy, c), exp, "{label} taffy");
        assert_eq!(wh(&yoga, c), exp, "{label} yoga");
    }

    // Vertical dual. Yoga has no minimum from the contents themselves (`B1a`, `B1b`), only the
    // one that a `min_*` gives through the ratio.
    {
        let (label, col_h, min_w, child_h, exp) = ("A4f vertical dual", 40.0, 100.0, 10.0, (100.0, 50.0));
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let c = {
            let mut tx = store.tx();
            let b = fixed(&mut tx, FlexDirection::Column);
            let (c, x) = (tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .align_items(AlignItems::FlexStart)
                .width(px(200.0))
                .height(px(col_h));
            tx.edit::<Layout>(c)
                .flex_direction(FlexDirection::Column)
                .height(px(100.0))
                .flex_shrink(1.0)
                .min_width(px(min_w))
                .aspect_ratio(Some(2.0));
            tx.edit::<Layout>(x).width(px(20.0)).height(px(child_h)).flex_shrink(0.0);
            tx.set_children(c, &[x]);
            tx.set_children(b, &[c]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            c
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!(wh(&taffy, c), exp, "{label} taffy");
        assert_eq!(wh(&yoga, c), exp, "{label} yoga");
    }

    // cross-engine: `flex-basis: 20px, width: auto, grow: 1, min-h: 100, ar: 2, overflow: hidden` => `(60, 100)`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let c = {
            let mut tx = store.tx();
            let row = fixed(&mut tx, FlexDirection::Row);
            let (sib, c) = (tx.create(), tx.create());
            tx.edit::<Layout>(row).align_items(AlignItems::FlexStart).width(px(300.0));
            tx.edit::<Layout>(sib).width(px(240.0)).height(px(20.0)).flex_shrink(0.0);
            tx.edit::<Layout>(c).flex_basis(px(20.0)).flex_grow(1.0).min_height(px(100.0)).aspect_ratio(Some(2.0));
            tx.edit::<Visual>(c).overflow_x(Overflow::Hidden).overflow_y(Overflow::Hidden);
            tx.set_children(row, &[sib, c]);
            tx.set_children(NodeId::ROOT, &[row]);
            tx.commit_into(&mut changes);
            c
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!(wh(&taffy, c), (60.0, 100.0), "taffy");
        assert_eq!(wh(&yoga, c), (60.0, 100.0), "yoga");
    }
}

/// intrinsic-ratio replaced leaf (`40x20`, `min-h: 50%`, NO explicit `aspect-ratio`)
/// invalidates Yoga's measure cache when ancestor `max_height`, `height`, or `%` padding mutates
/// (with `CountingAlloc == 0` in steady state).
#[test]
fn an_image_follows_the_limits_of_its_parent_without_allocating() {
    if !require_yoga_or_skip() {
        return;
    }
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let (outer, b, img) = {
        let mut tx = store.tx();
        let outer = fixed(&mut tx, FlexDirection::Column);
        let (b, img) = (tx.create(), tx.create());
        tx.edit::<Layout>(outer).width(px(200.0)).height(px(200.0));
        tx.edit::<Layout>(b)
            .flex_direction(FlexDirection::Column)
            .align_items(AlignItems::FlexStart)
            .width(px(200.0))
            .height(Length::percent(50.0))
            .max_height(px(100.0));
        tx.edit::<Layout>(img).min_height(Length::percent(50.0)).flex_shrink(0.0);
        tx.edit::<Visual>(img);
        tx.set_children(b, &[img]);
        tx.set_children(outer, &[b]);
        tx.set_children(NodeId::ROOT, &[outer]);
        tx.commit_into(&mut changes);
        (outer, b, img)
    };
    let (mut taffy, mut yoga) = run_both(&store, &changes, VP, Some((40.0, 20.0)));
    assert_eq!(wh(&taffy, img), (100.0, 50.0), "Frame 1 taffy");
    assert_eq!(wh(&yoga, img), (100.0, 50.0), "Frame 1 yoga");

    // Frame 2: mutate `b.max_height` to `60px` => `(60, 30)`.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(b).max_height(px(60.0));
        tx.commit_into(&mut changes);
    }
    taffy.sync_changes(&store, &changes);
    yoga.sync_changes(&store, &changes);
    assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
    assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
    assert_eq!(wh(&taffy, img), (60.0, 30.0), "Frame 2 max_height=60 taffy");
    assert_eq!(wh(&yoga, img), (60.0, 30.0), "Frame 2 max_height=60 yoga");

    // Frame 3: restore `b.max_height = 100px`, mutate `outer.height = 120px` => `(60, 30)`.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(b).max_height(px(100.0));
        tx.edit::<Layout>(outer).height(px(120.0));
        tx.commit_into(&mut changes);
    }
    taffy.sync_changes(&store, &changes);
    yoga.sync_changes(&store, &changes);
    assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
    assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
    assert_eq!(wh(&taffy, img), (60.0, 30.0), "Frame 3 outer.height=120 taffy");
    assert_eq!(wh(&yoga, img), (60.0, 30.0), "Frame 3 outer.height=120 yoga");

    // Frame 4: restore `outer.height = 200px`, add `b.padding_top/bottom = 10%` (= 40px -> inner 60px) => `(60, 30)`.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(outer).height(px(200.0));
        tx.edit::<Layout>(b).padding_top(Length::percent(10.0)).padding_bottom(Length::percent(10.0));
        tx.commit_into(&mut changes);
    }
    taffy.sync_changes(&store, &changes);
    yoga.sync_changes(&store, &changes);
    assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
    assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
    assert_eq!(wh(&taffy, img), (60.0, 30.0), "Frame 4 % padding taffy");
    assert_eq!(wh(&yoga, img), (60.0, 30.0), "Frame 4 % padding yoga");

    // Steady-state dirty frame allocates zero Rust heap memory.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(b).max_height(px(80.0));
        tx.commit_into(&mut changes);
    }
    let ((), allocs) = count_allocs(|| {
        yoga.sync_changes(&store, &changes);
        assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
    });
    assert_eq!(allocs, 0, "a frame with a changed limit must not allocate");
    assert_eq!(wh(&yoga, img), (40.0, 20.0), "Frame 5 max_height=80 minus 40px pad => 40px inner => min 20");
}

/// `parent_definite_axis_basis` handles OOF `%`-sized ancestors, `ContentBox` CB &
/// `OofInsets` ancestors, and `measure_root` on an explicitly sized `custom_root(200x200)`.
#[test]
fn a_share_in_an_image_resolves_against_its_containing_block() {
    if !require_yoga_or_skip() {
        return;
    }
    // 1. OOF `%`-sized ancestor: `Relative(200x200) -> Static(h: auto) -> Absolute(h: 50%) -> img(40x20, min-h: 50%, ar: 2)` => `(100, 50)`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let img = {
            let mut tx = store.tx();
            let (outer, mid, b, img) = (tx.create(), tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(outer).position(Position::Relative).width(px(200.0)).height(px(200.0));
            tx.edit::<Layout>(mid).flex_direction(FlexDirection::Column).width(px(200.0));
            tx.edit::<Layout>(b)
                .position(Position::Absolute)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column)
                .align_items(AlignItems::FlexStart)
                .width(px(200.0))
                .height(Length::percent(50.0));
            tx.edit::<Layout>(img).min_height(Length::percent(50.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.edit::<Visual>(img);
            tx.set_children(b, &[img]);
            tx.set_children(mid, &[b]);
            tx.set_children(outer, &[mid]);
            tx.set_children(NodeId::ROOT, &[outer]);
            tx.commit_into(&mut changes);
            img
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, Some((40.0, 20.0)));
        assert_eq!(wh(&taffy, img), (100.0, 50.0), "OOF % ancestor taffy");
        assert_eq!(wh(&yoga, img), (100.0, 50.0), "OOF % ancestor yoga");
    }

    // 2. `ContentBox` CB: `Relative(content-box, pad: 20px 0, h: 100px)` -> `Absolute(top: 0, bottom: 0)` -> `img(min-h: 50%, ar: 2)` => `(140, 70)`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let img = {
            let mut tx = store.tx();
            let (outer, b, img) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(outer)
                .position(Position::Relative)
                .box_sizing(BoxSizing::ContentBox)
                .padding_top(px(20.0))
                .padding_bottom(px(20.0))
                .width(px(200.0))
                .height(px(100.0));
            tx.edit::<Layout>(b)
                .position(Position::Absolute)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .inset_bottom(px(0.0))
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
        assert_eq!(wh(&taffy, img), (140.0, 70.0), "content-box OOF CB taffy");
        assert_eq!(wh(&yoga, img), (140.0, 70.0), "content-box OOF CB yoga");
    }

    // 3. `ContentBox` `OofInsets`: `Relative(200x200) -> Absolute(content-box, pad: 20px 0, top: 50, bottom: 50) -> img(min-h: 50%, ar: 2)` => `(60, 30)`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let img = {
            let mut tx = store.tx();
            let (outer, b, img) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(outer).position(Position::Relative).width(px(200.0)).height(px(200.0));
            tx.edit::<Layout>(b)
                .position(Position::Absolute)
                .box_sizing(BoxSizing::ContentBox)
                .padding_top(px(20.0))
                .padding_bottom(px(20.0))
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
        assert_eq!(wh(&taffy, img), (60.0, 30.0), "content-box OofInsets taffy");
        assert_eq!(wh(&yoga, img), (60.0, 30.0), "content-box OofInsets yoga");
    }

    // 4. `measure_root` on explicitly sized `custom_root` (`200x200` and `width: 200, height: auto`).
    for (label, root_h, min_w_pct, min_h_pct, ar, exp) in [
        ("custom_root 200x200 min-h:50%", Some(200.0), None, Some(50.0), 2.0, (200.0, 200.0)),
        ("custom_root w:200 auto-h min-w:50%", None, Some(50.0), None, 0.5, (200.0, 200.0)),
    ] {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let custom_root = {
            let mut tx = store.tx();
            let (root, img) = (tx.create(), tx.create());
            let mut re = tx.edit::<Layout>(root)
                .flex_direction(FlexDirection::Column)
                .align_items(AlignItems::FlexStart)
                .width(px(200.0));
            if let Some(h) = root_h { re = re.height(px(h)); }
            let _ = re;
            let mut ie = tx.edit::<Layout>(img).aspect_ratio(Some(ar)).flex_shrink(0.0);
            if let Some(mw) = min_w_pct { ie = ie.min_width(Length::percent(mw)); }
            if let Some(mh) = min_h_pct { ie = ie.min_height(Length::percent(mh)); }
            let _ = ie;
            tx.edit::<Visual>(img);
            tx.set_children(root, &[img]);
            tx.set_children(NodeId::ROOT, &[root]);
            tx.commit_into(&mut changes);
            root
        };
        let mut taffy = TaffyStoreLayout::new();
        let mut yoga = YogaLayoutEngine::new().expect("yoga");
        taffy.register_measure_hook(Visual::slot(), Arc::new(FixedReplaced(40.0, 20.0)));
        yoga.register_measure_hook(Visual::slot(), Arc::new(FixedReplaced(40.0, 20.0)));
        taffy.sync_changes(&store, &changes);
        yoga.sync_changes(&store, &changes);
        let tm = taffy.measure_root(&store, custom_root, SizeConstraints::loose(402.0, 874.0), false);
        let ym = yoga.measure_root(&store, custom_root, SizeConstraints::loose(402.0, 874.0), false);
        assert_eq!((tm.width, tm.height), exp, "{label} taffy");
        assert_eq!((ym.width, ym.height), exp, "{label} yoga");
    }
}

/// `measure_root` keeps non-tight `min_w` active on Pass 1 so `calc(100% - 20px)` children
/// see the `min_w = 300` floor and resolve to `(300, 280)` instead of `(300, 0)`.
#[test]
fn a_calc_width_sees_the_minimum_of_the_measured_root() {
    if !require_yoga_or_skip() {
        return;
    }
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let root = {
        let mut tx = store.tx();
        let (root, c) = (tx.create(), tx.create());
        tx.edit::<Layout>(root).flex_direction(FlexDirection::Column);
        let mut ct = CalcTable::new();
        ct.set(calc_field::WIDTH, CalcExpr::new([CalcOp::Pct(100.0), CalcOp::Px(20.0), CalcOp::Sub]));
        tx.edit::<Layout>(c)
            .calc_exprs(Some(&ct))
            .width(Length::calc(calc_field::WIDTH))
            .aspect_ratio(Some(1.0))
            .flex_shrink(0.0);
        tx.set_children(root, &[c]);
        tx.set_children(NodeId::ROOT, &[root]);
        tx.commit_into(&mut changes);
        root
    };
    let mut taffy = TaffyStoreLayout::new();
    let mut yoga = YogaLayoutEngine::new().expect("yoga");
    taffy.sync_changes(&store, &changes);
    yoga.sync_changes(&store, &changes);
    let cons = SizeConstraints { min_w: 300.0, max_w: 400.0, min_h: 0.0, max_h: 800.0 };
    let tm = taffy.measure_root(&store, root, cons, false);
    let ym = yoga.measure_root(&store, root, cons, false);
    assert_eq!((tm.width, tm.height), (300.0, 280.0), "min_w=300 taffy");
    assert_eq!((ym.width, ym.height), (300.0, 280.0), "min_w=300 yoga");
}

/// `align-items: stretch` + definite main + `aspect-ratio` stretches cross axis on BOTH
/// Taffy and Yoga (matching Chrome Blink), while auto cross margins still opt out of stretch.
#[test]
fn stretching_wins_over_the_ratio() {
    if !require_yoga_or_skip() {
        return;
    }
    // 1. `Row(400x200, stretch) -> c(w: 100, ar: 2)` => `(100, 200)` and `Row(400x30)` => `(100, 30)`.
    for (label, row_h, margin_top_auto, exp) in [
        ("Row 400x200 stretch", 200.0, false, (100.0, 200.0)),
        ("Row 400x30 stretch", 30.0, false, (100.0, 30.0)),
        ("Row 400x200 auto margin opt-out", 200.0, true, (100.0, 50.0)),
    ] {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let c = {
            let mut tx = store.tx();
            let row = fixed(&mut tx, FlexDirection::Row);
            let c = tx.create();
            tx.edit::<Layout>(row).align_items(AlignItems::Stretch).width(px(400.0)).height(px(row_h));
            let mut ce = tx.edit::<Layout>(c).width(px(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            if margin_top_auto { ce = ce.margin_top(Length::AUTO); }
            let _ = ce;
            tx.set_children(row, &[c]);
            tx.set_children(NodeId::ROOT, &[row]);
            tx.commit_into(&mut changes);
            c
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!(wh(&taffy, c), exp, "{label} taffy");
        assert_eq!(wh(&yoga, c), exp, "{label} yoga");
    }

    // 2. `Col(400x200, stretch) -> c(h: 100, ar: 2)` => `(400, 100)`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let c = {
            let mut tx = store.tx();
            let col = fixed(&mut tx, FlexDirection::Column);
            let c = tx.create();
            tx.edit::<Layout>(col)
                .align_items(AlignItems::Stretch)
                .width(px(400.0))
                .height(px(200.0));
            tx.edit::<Layout>(c).height(px(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
            tx.set_children(col, &[c]);
            tx.set_children(NodeId::ROOT, &[col]);
            tx.commit_into(&mut changes);
            c
        };
        let (taffy, yoga) = run_both(&store, &changes, VP, None);
        assert_eq!(wh(&taffy, c), (400.0, 100.0), "Col 400x200 stretch taffy");
        assert_eq!(wh(&yoga, c), (400.0, 100.0), "Col 400x200 stretch yoga");
    }
}

/// An item that stops to stretch in a later frame gets its ratio back, and loses it again.
#[test]
fn an_item_follows_its_row_when_the_stretching_changes() {
    if !require_yoga_or_skip() {
        return;
    }
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let (row, c) = {
        let mut tx = store.tx();
        let row = fixed(&mut tx, FlexDirection::Row);
        let c = tx.create();
        tx.edit::<Layout>(row).width(px(400.0)).height(px(200.0));
        tx.edit::<Layout>(c).width(px(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
        tx.set_children(row, &[c]);
        tx.set_children(NodeId::ROOT, &[row]);
        tx.commit_into(&mut changes);
        (row, c)
    };
    let (mut taffy, mut yoga) = run_both(&store, &changes, VP, None);
    assert_eq!((wh(&taffy, c), wh(&yoga, c)), ((100.0, 200.0), (100.0, 200.0)), "first frame");
    let steps: [(&str, Length, AlignItems, FlexWrap, f32); 7] = [
        ("start", px(200.0), AlignItems::FlexStart, FlexWrap::NoWrap, 50.0),
        ("stretch again", px(200.0), AlignItems::Stretch, FlexWrap::NoWrap, 200.0),
        ("no height", Length::AUTO, AlignItems::Stretch, FlexWrap::NoWrap, 50.0),
        ("low", px(30.0), AlignItems::Stretch, FlexWrap::NoWrap, 30.0),
        ("center", px(30.0), AlignItems::Center, FlexWrap::NoWrap, 50.0),
        ("wrap", px(200.0), AlignItems::Stretch, FlexWrap::Wrap, 200.0),
        ("one line", px(80.0), AlignItems::Stretch, FlexWrap::NoWrap, 80.0),
    ];
    for (label, height, align, wrap, expected) in steps {
        let mut tx = store.tx();
        tx.edit::<Layout>(row).height(height).align_items(align).flex_wrap(wrap);
        tx.commit_into(&mut changes);
        taffy.sync_changes(&store, &changes);
        yoga.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert!(yoga.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(wh(&taffy, c), (100.0, expected), "{label} taffy");
        assert_eq!(wh(&yoga, c), (100.0, expected), "{label} yoga");
    }
}
