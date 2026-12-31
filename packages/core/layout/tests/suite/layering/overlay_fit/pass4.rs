//! Pass-4 adversarial regressions for `TaffyStoreLayout`:
//! - `P0-1`: regime-tagged `CacheSlot` prevents cross-regime cache poisoning (`P2-3`) while
//!   keeping nested auto-height `Row` chains strictly `O(N)`.
//! - `P1-5` A/B/C: `column_clamp` under `ComputeSize(Vertical)` (CSS Grid definite-height item),
//!   `border-box` padding floor before `aspect-ratio` transfer, and stretched `aspect-ratio`
//!   container child with short inner child.
//! - `P2-2`: auto-width column container's own `aspect-ratio: 1` with fixed child.

use nativeview_engine::Viewport;
use nativeview_layout::{SizeConstraints, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::GridTrack;
use nativeview_tables::tables::{
    AlignItems, BoxSizing, Display, FlexDirection, GridLayout, GridTracks, Layout, Overflow,
    Position, Visual,
};

const VP: Viewport = Viewport { width: 402.0, height: 874.0, scale_factor: 1.0 };

fn px(v: f32) -> Length {
    Length::points(v)
}

fn wh(t: &TaffyStoreLayout, id: NodeId) -> (f32, f32) {
    let r = t.layout_of(id).expect("laid out");
    (r.width, r.height)
}

/// `P0-1` + `P2-3`: switching a row parent dynamically between `height: auto` (indefinite) and
/// `height: 200px` (definite) must never serve stale cached `ComputeSize` entries across regimes,
/// AND a `D=20` nested auto-height `Row` chain under `measure_root` completes in linear time.
#[test]
fn pass4_p0_1_cache_regime_isolation_and_measure_root_row_chain() {
    // 1. Dynamic `auto <-> 200px` cross-height regime switch on a row parent with `height: 100%; ar: 2`.
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let (row, item) = {
        let mut tx = store.tx();
        let (row, sib, item) = (tx.create(), tx.create(), tx.create());
        tx.edit::<Layout>(row)
            .position(Position::Fixed)
            .inset_left(px(0.0))
            .inset_top(px(0.0))
            .flex_direction(FlexDirection::Row);
        tx.edit::<Layout>(sib).width(px(30.0)).height(px(100.0)).flex_shrink(0.0);
        tx.edit::<Layout>(item)
            .height(Length::percent(100.0))
            .aspect_ratio(Some(2.0))
            .flex_shrink(0.0);
        tx.set_children(row, &[sib, item]);
        tx.set_children(NodeId::ROOT, &[row]);
        tx.commit_into(&mut changes);
        (row, item)
    };
    let mut taffy = TaffyStoreLayout::new();
    taffy.sync_changes(&store, &changes);
    assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
    assert_eq!(wh(&taffy, row), (30.0, 100.0), "indef row initial");
    assert_eq!(wh(&taffy, item), (0.0, 0.0), "indef row item initial");

    // Flip `row` to definite `height: 200px` without touching `item`: regime bit invalidates `item`.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(row).height(px(200.0));
        tx.commit_into(&mut changes);
    }
    taffy.sync_changes(&store, &changes);
    assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
    assert_eq!((wh(&taffy, row), wh(&taffy, item)), ((430.0, 200.0), (400.0, 200.0)), "definite row");

    // Flip `row` back to `height: auto`: regime bit invalidates `item` back to indefinite.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(row).height(Length::AUTO);
        tx.commit_into(&mut changes);
    }
    taffy.sync_changes(&store, &changes);
    assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
    assert_eq!((wh(&taffy, row), wh(&taffy, item)), ((30.0, 100.0), (0.0, 0.0)), "indef row restored");

    // 2. `D=20` nested auto-height `Row` chain under `measure_root` completes instantaneously.
    let (mut store2, mut changes2) = (NodeStore::new(), ChangeSet::default());
    let top = {
        let mut tx = store2.tx();
        let top = tx.create();
        tx.edit::<Layout>(top).flex_direction(FlexDirection::Row).align_items(AlignItems::FlexStart);
        let mut cur = top;
        for _ in 0..20 {
            let next = tx.create();
            tx.edit::<Layout>(next).flex_direction(FlexDirection::Row).align_items(AlignItems::FlexStart);
            tx.set_children(cur, &[next]);
            cur = next;
        }
        let leaf = tx.create();
        tx.edit::<Layout>(leaf).width(px(14.0)).height(px(10.0)).flex_shrink(0.0);
        tx.set_children(cur, &[leaf]);
        tx.set_children(NodeId::ROOT, &[top]);
        tx.commit_into(&mut changes2);
        top
    };
    let mut taffy2 = TaffyStoreLayout::new();
    taffy2.sync_changes(&store2, &changes2);
    let m = taffy2.measure_root(&store2, top, SizeConstraints::loose(402.0, 874.0), false);
    assert_eq!((m.width, m.height), (14.0, 10.0));
}

/// `P1-5` Defect A: CSS Grid item querying `ComputeSize(Vertical)` with `known_dimensions.width = None`
/// must not treat `size.width = 0.0` as `settled_outer_w = Some(0.0)`.
#[test]
fn pass4_p1_5a_grid_vertical_measure_does_not_zero_column_clamp_width() {
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let (grid, col_explicit, col_auto, cover_e, cover_a) = {
        let mut tx = store.tx();
        let (grid, col_e, c1_e, cov_e, col_a, c1_a, cov_a) = (
            tx.create(),
            tx.create(),
            tx.create(),
            tx.create(),
            tx.create(),
            tx.create(),
            tx.create(),
        );
        let cols = GridTracks::new(vec![GridTrack::Auto, GridTrack::Auto]);
        let rows = GridTracks::new(vec![GridTrack::Auto]);
        tx.edit::<Layout>(grid)
            .position(Position::Fixed)
            .inset_left(px(0.0))
            .inset_top(px(0.0))
            .display(Display::Grid)
            .height(px(400.0))
            .align_items(AlignItems::FlexStart);
        tx.edit::<GridLayout>(grid)
            .template_columns(Some(&cols))
            .template_rows(Some(&rows));

        // Explicit-width column inside grid (`width: 200px`).
        tx.edit::<Layout>(col_e).flex_direction(FlexDirection::Column).width(px(200.0));
        tx.edit::<Layout>(c1_e).width(px(200.0)).height(px(100.0)).max_height(px(30.0)).flex_shrink(0.0);
        tx.edit::<Layout>(cov_e).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
        tx.set_children(col_e, &[c1_e, cov_e]);

        // Auto-width column inside grid (`sib: 100x30`, `cov_a: width: 100%, ar: 2`).
        tx.edit::<Layout>(col_a).flex_direction(FlexDirection::Column);
        tx.edit::<Layout>(c1_a).width(px(100.0)).height(px(100.0)).max_height(px(30.0)).flex_shrink(0.0);
        tx.edit::<Layout>(cov_a).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
        tx.set_children(col_a, &[c1_a, cov_a]);

        tx.set_children(grid, &[col_e, col_a]);
        tx.set_children(NodeId::ROOT, &[grid]);
        tx.commit_into(&mut changes);
        (grid, col_e, col_a, cov_e, cov_a)
    };
    let mut taffy = TaffyStoreLayout::new();
    taffy.sync_changes(&store, &changes);
    assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
    assert_eq!(wh(&taffy, col_explicit), (200.0, 130.0), "grid explicit-w col");
    assert_eq!(wh(&taffy, cover_e), (200.0, 100.0), "grid explicit-w cover");
    assert_eq!(wh(&taffy, col_auto), (100.0, 80.0), "grid auto-w col");
    assert_eq!(wh(&taffy, cover_a), (100.0, 50.0), "grid auto-w cover");
    assert_eq!(wh(&taffy, grid), (300.0, 400.0), "grid outer");
}

/// `P1-5` Defect B (`border-box` padding floor before `aspect-ratio`) and Defect C (stretched
/// `aspect-ratio` container child with short inner child).
#[test]
fn pass4_p1_5bc_border_box_padding_floor_and_stretched_ar_container() {
    // Defect B: `box-sizing: border-box; width: 100; max-width: 20; padding: 0 40; ar: 1; max-h: 500`
    // -> Blink: `b=(200, 80), c1=(80, 80)`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, c1) = {
            let mut tx = store.tx();
            let (b, c1) = (tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column)
                .width(px(200.0));
            tx.edit::<Layout>(c1)
                .box_sizing(BoxSizing::BorderBox)
                .width(px(100.0))
                .max_width(px(20.0))
                .padding_left(px(40.0))
                .padding_right(px(40.0))
                .aspect_ratio(Some(1.0))
                .max_height(px(500.0))
                .flex_shrink(0.0);
            tx.set_children(b, &[c1]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, c1)
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!((wh(&taffy, b), wh(&taffy, c1)), ((200.0, 80.0), (80.0, 80.0)), "P1-5 B");
    }

    // Defect C: stretched `aspect-ratio: 2` container child with short inner child (`20x10`)
    // alongside `c1(200x100, max-h: 30)` -> Blink: `b=(200, 130), card=(200, 100)`.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, card) = {
            let mut tx = store.tx();
            let (b, c1, card, short) = (tx.create(), tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column)
                .width(px(200.0));
            tx.edit::<Layout>(c1)
                .width(px(200.0))
                .height(px(100.0))
                .max_height(px(30.0))
                .flex_shrink(0.0);
            tx.edit::<Layout>(card)
                .flex_direction(FlexDirection::Column)
                .aspect_ratio(Some(2.0));
            tx.edit::<Layout>(short).width(px(20.0)).height(px(10.0)).flex_shrink(0.0);
            tx.set_children(card, &[short]);
            tx.set_children(b, &[c1, card]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, card)
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!((wh(&taffy, b), wh(&taffy, card)), ((200.0, 130.0), (200.0, 100.0)), "P1-5 C");
    }

    // Defect C (`overflow: hidden` + tall inner child): ratio height (`100`) wins over tall child (`180`).
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (b, card) = {
            let mut tx = store.tx();
            let (b, c1, card, tall) = (tx.create(), tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(b)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column)
                .width(px(200.0));
            tx.edit::<Layout>(c1)
                .width(px(200.0))
                .height(px(100.0))
                .max_height(px(30.0))
                .flex_shrink(0.0);
            tx.edit::<Layout>(card)
                .flex_direction(FlexDirection::Column)
                .aspect_ratio(Some(2.0));
            tx.edit::<Visual>(card).overflow_y(Overflow::Hidden);
            tx.edit::<Layout>(tall).width(px(20.0)).height(px(180.0)).flex_shrink(0.0);
            tx.set_children(card, &[tall]);
            tx.set_children(b, &[c1, card]);
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            (b, card)
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!((wh(&taffy, b), wh(&taffy, card)), ((200.0, 130.0), (200.0, 100.0)), "P1-5 C clipped");
    }
}

/// `P2-2`: auto-width column container with its own `aspect-ratio: 1` and fixed child `c(200x20)`
/// -> Blink: `b=(200, 200), c=(200, 20)` (both in `compute_layout` and `measure_root`).
#[test]
fn pass4_p2_2_column_container_own_aspect_ratio_triggers_settled_width_pass() {
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let (b, c) = {
        let mut tx = store.tx();
        let (b, c) = (tx.create(), tx.create());
        tx.edit::<Layout>(b)
            .position(Position::Fixed)
            .inset_left(px(0.0))
            .inset_top(px(0.0))
            .flex_direction(FlexDirection::Column)
            .aspect_ratio(Some(1.0));
        tx.edit::<Layout>(c).width(px(200.0)).height(px(20.0)).flex_shrink(0.0);
        tx.set_children(b, &[c]);
        tx.set_children(NodeId::ROOT, &[b]);
        tx.commit_into(&mut changes);
        (b, c)
    };
    let mut taffy = TaffyStoreLayout::new();
    taffy.sync_changes(&store, &changes);
    assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
    assert_eq!((wh(&taffy, b), wh(&taffy, c)), ((200.0, 200.0), (200.0, 20.0)), "P2-2 compute_layout");
    let m = taffy.measure_root(&store, b, SizeConstraints::loose(402.0, 874.0), false);
    assert_eq!((m.width, m.height), (200.0, 200.0), "P2-2 measure_root");
}
