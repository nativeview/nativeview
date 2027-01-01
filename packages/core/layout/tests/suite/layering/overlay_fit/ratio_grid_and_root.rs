//! Boxes with a ratio in a grid, in a subgrid and directly in the window, with sizes from Chrome.

use nativeview_engine::Viewport;
use nativeview_layout::{SizeConstraints, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::GridTrack;
use nativeview_tables::tables::{
    AlignItems, BoxSizing, Display, FlexDirection, FlexWrap, GridItem, GridLayout, GridLine, GridTracks,
    Layout, Overflow, Overlay, OverlayFlags, OverlayLayer, Position, TextContent, Visual,
};

const VP: Viewport = Viewport { width: 400.0, height: 874.0, scale_factor: 1.0 };

fn px(v: f32) -> Length {
    Length::points(v)
}

fn wh(t: &TaffyStoreLayout, id: NodeId) -> (f32, f32) {
    let r = t.layout_of(id).expect("laid out");
    (r.width, r.height)
}

/// Non-subgrid CSS Grids stay on stock `taffy::compute_grid_layout`:
/// - Reproducer A (`M2+max-h`) & Reproducer B (`M2` without `max-h`) produce exact `(200, 50)` row track
///   for leaf, flex-container, and grid-container children;
/// - Reproducer D (`width: min-content`) preserves intrinsic sizing keywords alongside an `aspect-ratio` sibling;
/// - Reproducer E (`align-items: baseline` and `align-items: center`) preserves baseline shims and alignment;
/// - Real subgrid clamps `minimum_contribution`, `content-box` `min_sz`, and
///   runs `ComputeSize` intrinsic column reruns.
#[test]
fn a_grid_with_a_ratio_item_sizes_its_tracks_like_any_other_grid() {
    // Reproducer A & B: `grid(200px / auto)` -> `c(w: 100%, max-w: 100, [max-h: 60], ar: 2)`
    // across leaf, flex-container, and grid-container child types => `grid = (200, 50), c = (100, 50)`.
    for (label, max_h, child_disp, has_inner) in [
        ("leaf M2+max-h:60", Some(60.0), Display::Flex, false),
        ("leaf M2", None, Display::Flex, false),
        ("flex container M2", None, Display::Flex, true),
        ("grid container M2", None, Display::Grid, true),
    ] {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (grid, c) = {
            let mut tx = store.tx();
            let (grid, c) = (tx.create(), tx.create());
            let cols = GridTracks::new([GridTrack::px(200.0)]);
            let rows = GridTracks::new([GridTrack::Auto]);
            tx.edit::<Layout>(grid)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .display(Display::Grid)
                .width(px(200.0));
            tx.edit::<GridLayout>(grid).template_columns(Some(&cols)).template_rows(Some(&rows));
            let mut ce = tx.edit::<Layout>(c)
                .display(child_disp)
                .width(Length::percent(100.0))
                .max_width(px(100.0))
                .aspect_ratio(Some(2.0));
            if let Some(mh) = max_h {
                ce = ce.max_height(px(mh));
            }
            let _ = ce;
            if has_inner {
                let x = tx.create();
                tx.edit::<Layout>(x).width(px(10.0)).height(px(10.0)).flex_shrink(0.0);
                tx.set_children(c, &[x]);
            }
            tx.set_children(grid, &[c]);
            tx.set_children(NodeId::ROOT, &[grid]);
            tx.commit_into(&mut changes);
            (grid, c)
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!((wh(&taffy, grid), wh(&taffy, c)), ((200.0, 50.0), (100.0, 50.0)), "{label}");
    }

    // Reproducer D: `width: min-content` on a sibling alongside an `aspect-ratio` child stays
    // wrapped to its min-content width instead of stretching to 200px.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (kw, ar) = {
            let mut tx = store.tx();
            let (grid, kw, ar) = (tx.create(), tx.create(), tx.create());
            let cols = GridTracks::new([GridTrack::px(200.0), GridTrack::px(200.0)]);
            let rows = GridTracks::new([GridTrack::Auto]);
            tx.edit::<Layout>(grid)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .display(Display::Grid)
                .width(px(400.0));
            tx.edit::<GridLayout>(grid).template_columns(Some(&cols)).template_rows(Some(&rows));
            tx.edit::<Layout>(kw)
                .flex_direction(FlexDirection::Row)
                .flex_wrap(FlexWrap::Wrap)
                .width(Length::MIN_CONTENT)
                .height(px(20.0));
            let words = [40.0, 50.0].map(|w| {
                let word = tx.create();
                tx.edit::<Layout>(word).width(px(w)).height(px(10.0)).flex_shrink(0.0);
                word
            });
            tx.set_children(kw, &words);
            tx.edit::<Layout>(ar).width(px(100.0)).aspect_ratio(Some(2.0));
            tx.set_children(grid, &[kw, ar]);
            tx.set_children(NodeId::ROOT, &[grid]);
            tx.commit_into(&mut changes);
            (kw, ar)
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(wh(&taffy, kw), (50.0, 20.0), "min-content width must not stretch");
        assert_eq!(wh(&taffy, ar), (100.0, 50.0), "ar sibling");
    }

    // Reproducer E: `align-items: baseline` with an `aspect-ratio` item preserves baseline shims
    // (the bottom of `a`, its baseline, is below the one of the text in `b`, so `b` moves down), AND
    // `align-items: center` centers a `%`-width `aspect-ratio` item vertically inside a 200px row.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (grid, a, b) = {
            let mut tx = store.tx();
            let (grid, a, b) = (tx.create(), tx.create(), tx.create());
            let cols = GridTracks::new([GridTrack::px(100.0), GridTrack::px(100.0)]);
            let rows = GridTracks::new([GridTrack::Auto]);
            tx.edit::<Layout>(grid)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .display(Display::Grid)
                .align_items(AlignItems::Baseline)
                .width(px(200.0));
            tx.edit::<GridLayout>(grid).template_columns(Some(&cols)).template_rows(Some(&rows));
            tx.edit::<Layout>(a).width(Length::percent(100.0)).max_width(px(100.0)).aspect_ratio(Some(2.0));
            tx.edit::<Layout>(b).padding_top(px(30.0)).height(px(60.0));
            tx.edit::<TextContent>(b).text("X");
            tx.set_children(grid, &[a, b]);
            tx.set_children(NodeId::ROOT, &[grid]);
            tx.commit_into(&mut changes);
            (grid, a, b)
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        let (gr, ar, br) = (
            taffy.layout_of(grid).expect("grid"),
            taffy.layout_of(a).expect("a"),
            taffy.layout_of(b).expect("b"),
        );
        assert!(br.y > 0.0 && ar.y == 0.0 && gr.height == br.y + 60.0, "baseline alignment preserved: grid={gr:?}, a={ar:?}, b={br:?}");
    }
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let c = {
            let mut tx = store.tx();
            let (grid, c) = (tx.create(), tx.create());
            let cols = GridTracks::new([GridTrack::px(200.0)]);
            let rows = GridTracks::new([GridTrack::px(200.0)]);
            tx.edit::<Layout>(grid)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .display(Display::Grid)
                .align_items(AlignItems::Center)
                .width(px(200.0))
                .height(px(200.0));
            tx.edit::<GridLayout>(grid).template_columns(Some(&cols)).template_rows(Some(&rows));
            tx.edit::<Layout>(c).width(Length::percent(100.0)).max_width(px(100.0)).aspect_ratio(Some(2.0));
            tx.set_children(grid, &[c]);
            tx.set_children(NodeId::ROOT, &[grid]);
            tx.commit_into(&mut changes);
            c
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        let cr = taffy.layout_of(c).expect("c");
        assert_eq!((cr.y, cr.width, cr.height), (75.0, 100.0, 50.0), "Grid align-items: center preserved");
    }

    // Real subgrid:
    // - subgrid child `M2+max-h` yields exact `50px` row track (no phantom `60px` from `minimum_contribution`);
    // - subgrid `content-box` `min_sz` with padding applies ratio to content size before adding padding;
    // - `ComputeSize` (`measure_root`) on a Grid with real subgrid re-runs intrinsic column tracks.
    {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (outer, sub, c, cb_item) = {
            let mut tx = store.tx();
            let (outer, sub, c, cb_item) = (tx.create(), tx.create(), tx.create(), tx.create());
            let cols = GridTracks::new([GridTrack::px(200.0), GridTrack::Auto]);
            let rows = GridTracks::new([GridTrack::Auto]);
            let sub_cols = GridTracks::subgrid();
            tx.edit::<Layout>(outer)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .display(Display::Grid);
            tx.edit::<GridLayout>(outer).template_columns(Some(&cols)).template_rows(Some(&rows));
            tx.edit::<Layout>(sub).display(Display::Grid);
            tx.edit::<GridLayout>(sub).template_columns(Some(&sub_cols));
            tx.edit::<GridItem>(sub).column_start(GridLine::Line(1)).column_end(GridLine::Line(3));
            tx.edit::<Layout>(c)
                .width(Length::percent(100.0))
                .max_width(px(100.0))
                .max_height(px(60.0))
                .aspect_ratio(Some(2.0));
            tx.edit::<Layout>(cb_item)
                .box_sizing(BoxSizing::ContentBox)
                .padding_top(px(10.0))
                .padding_bottom(px(10.0))
                .padding_left(px(5.0))
                .padding_right(px(5.0))
                .min_height(px(30.0))
                .aspect_ratio(Some(2.0));
            tx.set_children(sub, &[c, cb_item]);
            tx.set_children(outer, &[sub]);
            tx.set_children(NodeId::ROOT, &[outer]);
            tx.commit_into(&mut changes);
            (outer, sub, c, cb_item)
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(wh(&taffy, c), (100.0, 50.0), "real subgrid M2+max-h child");
        // `cb_item`: content min-h = 30 -> content w = 30*2 = 60 -> border-box = (60+10, 30+20) = (70, 50).
        assert_eq!(wh(&taffy, cb_item), (70.0, 50.0), "real subgrid content-box min_sz order");
        assert_eq!(wh(&taffy, sub), (270.0, 50.0), "real subgrid row track has zero phantom height");
        assert_eq!(wh(&taffy, outer), (270.0, 50.0), "real subgrid outer grid size");
        let m = taffy.measure_root(&store, outer, SizeConstraints::loose(400.0, 874.0), false);
        assert_eq!((m.width, m.height), (270.0, 50.0), "real subgrid ComputeSize rerun");
    }
}

/// Root-level OOF (`Position::Fixed`, hoisted top-layer `Overlay`, and root-CB
/// `Position::Absolute`) receive definite ICB `parent_basis` for pre-ratio clamping.
#[test]
fn limits_apply_before_the_ratio_in_a_box_placed_in_the_window() {
    let vp = Viewport { width: 400.0, height: 874.0, scale_factor: 1.0 };
    let cases = [
        ("M3", 20.0, Some(160.0), None, Some(60.0), None, 0.0, 2.0, (160.0, 80.0)),
        ("M4", 20.0, None, None, None, None, 60.0, 1.0, (120.0, 120.0)),
        ("M2+max-h", 100.0, None, Some(100.0), None, Some(60.0), 0.0, 2.0, (100.0, 50.0)),
    ];
    for kind in ["fixed", "abs_root_cb", "hoisted_overlay"] {
        for (tag, w_pct, min_w, max_w, min_h, max_h, pad_x, ar, expected) in cases {
            let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
            let c = {
                let mut tx = store.tx();
                let c = tx.create();
                let mut ce = tx.edit::<Layout>(c)
                    .inset_left(px(0.0))
                    .inset_top(px(0.0))
                    .box_sizing(BoxSizing::BorderBox)
                    .width(Length::percent(w_pct))
                    .aspect_ratio(Some(ar));
                ce = match kind {
                    "fixed" => ce.position(Position::Fixed),
                    "abs_root_cb" => ce.position(Position::Absolute),
                    _ => ce,
                };
                if let Some(v) = min_w { ce = ce.min_width(px(v)); }
                if let Some(v) = max_w { ce = ce.max_width(px(v)); }
                if let Some(v) = min_h { ce = ce.min_height(px(v)); }
                if let Some(v) = max_h { ce = ce.max_height(px(v)); }
                if pad_x > 0.0 { ce = ce.padding_left(px(pad_x)).padding_right(px(pad_x)); }
                let _ = ce;
                if kind == "hoisted_overlay" {
                    tx.edit::<Overlay>(c)
                        .layer(OverlayLayer::Menu)
                        .options(OverlayFlags::OPEN);
                }
                tx.set_children(NodeId::ROOT, &[c]);
                tx.commit_into(&mut changes);
                c
            };
            let mut taffy = TaffyStoreLayout::new();
            taffy.sync_changes(&store, &changes);
            assert!(taffy.compute_layout(&store, NodeId::ROOT, vp));
            assert_eq!(wh(&taffy, c), expected, "root OOF {kind} {tag}");
        }
    }
}

/// A border box is at least as high as its padding, and that height goes through the ratio even if
/// the `max_height` is lower or there is none (Chrome: 120 wide in all four cases).
#[test]
fn the_vertical_padding_of_a_ratio_box_is_a_minimum_of_its_width() {
    for (max_h, content_w, height) in [
        (Some(20.0), 100.0, 60.0),
        (Some(20.0), 20.0, 60.0),
        (None, 100.0, 70.0),
        (None, 20.0, 70.0),
    ] {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let b = {
            let mut tx = store.tx();
            let (row, b, x) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(row)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Row)
                .align_items(AlignItems::FlexStart)
                .width(px(200.0));
            tx.edit::<Layout>(b)
                .flex_direction(FlexDirection::Column)
                .padding_top(px(30.0))
                .padding_bottom(px(30.0))
                .max_height(max_h.map_or(Length::AUTO, px))
                .aspect_ratio(Some(2.0))
                .flex_shrink(0.0);
            tx.edit::<Layout>(x).width(px(content_w)).height(px(10.0)).flex_shrink(0.0);
            tx.set_children(b, &[x]);
            tx.set_children(row, &[b]);
            tx.set_children(NodeId::ROOT, &[row]);
            tx.commit_into(&mut changes);
            b
        };
        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(wh(&taffy, b), (120.0, height), "max height {max_h:?}, content {content_w}");
    }
}

/// Clipped flexible item with definite `flex-basis` (`width: auto`) grows cleanly to `60px`
/// instead of freezing at `min_height * ar = 200px` (`c = (60, 100)`).
#[test]
fn a_clipped_item_with_a_flex_basis_grows_and_shrinks_before_its_ratio() {
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let c = {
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
            .flex_basis(px(20.0))
            .flex_grow(1.0)
            .min_height(px(100.0))
            .aspect_ratio(Some(2.0));
        tx.edit::<Visual>(c).overflow_x(Overflow::Hidden).overflow_y(Overflow::Hidden);
        tx.set_children(row, &[sib, c]);
        tx.set_children(NodeId::ROOT, &[row]);
        tx.commit_into(&mut changes);
        c
    };
    let mut taffy = TaffyStoreLayout::new();
    taffy.sync_changes(&store, &changes);
    assert!(taffy.compute_layout(&store, NodeId::ROOT, VP));
    assert_eq!(wh(&taffy, c), (60.0, 100.0), "flex-basis clipped grow");
}
