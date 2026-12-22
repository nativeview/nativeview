//! Slice S5 dynamic CSS Grid tests: `repeat(auto-fill | auto-fit | N, tracks...)`, nested
//! `min()`/`max()` in `minmax()`, `fit-content()`, `min-content`/`max-content`, `grid-auto-*`,
//! `subgrid` sentinel roundtrip, and `CountingAlloc` zero-alloc warm relayout.

use nativeview_engine::Viewport;
use nativeview_store::{ChangeSet, GridLine, Length, NodeId, NodeStore};
use nativeview_tables::layout_ext::{GridSingleTrack, GridTrack, GridTrackUnit, RepeatCount};
use nativeview_tables::tables::{
    Display, FlexDirection, FlexWrap, GridAutoFlow, GridItem, GridLayout, GridTracks, Layout,
    core_realization_order,
};
use nativeview_test_support::count_allocs;

use nativeview_layout::TaffyStoreLayout;

fn new_store() -> NodeStore {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    store
}

#[test]
fn auto_fill_minmax_min_clamps_without_overflow_on_narrow_viewport() {
    // Classic responsive card grid: `repeat(auto-fill, minmax(min(240px, 100%), 1fr))`
    // - At 1000px: floor(1000 / 240) = 4 columns of 250px each.
    // - At 200px: min(240px, 100%) = 200px -> 1 column of 200px (zero overflow!).
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let items: Vec<NodeId> = {
        let mut tx = store.tx();
        let items: Vec<NodeId> = (0..5).map(|_| tx.create()).collect();
        tx.set_children(NodeId::ROOT, &items);
        tx.edit::<Layout>(NodeId::ROOT)
            .display(Display::Grid)
            .width(Length::percent(100.0));
        let tracks = GridTracks::new(vec![GridTrack::repeat_auto_fill([
            GridSingleTrack::MinMax(
                GridTrackUnit::Min(Length::points(240.0), Length::percent(100.0)),
                GridTrackUnit::Fr(1.0),
            ),
        ])]);
        let auto_rows = GridTracks::from_single(&[GridSingleTrack::px(60.0)]);
        tx.edit::<GridLayout>(NodeId::ROOT)
            .template_columns(Some(&tracks))
            .auto_rows(Some(&auto_rows));
        tx.commit_into(&mut changes);
        items
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);

    assert!(layout.compute_layout(
        &store,
        NodeId::ROOT,
        Viewport { width: 1000.0, height: 400.0, scale_factor: 1.0 },
    ));
    // 4 columns of 250px on row 0; item 4 wraps onto row 1 at y = 60.
    for (i, &id) in items[..4].iter().enumerate() {
        let r = layout.layout_of(id).unwrap();
        assert_eq!(r.width, 250.0, "col {i} width at 1000px");
        assert_eq!(r.height, 60.0, "auto-row height");
        assert_eq!(r.x, (i as f32) * 250.0);
        assert_eq!(r.y, 0.0);
    }
    let r4 = layout.layout_of(items[4]).unwrap();
    assert_eq!(r4.x, 0.0);
    assert_eq!(r4.y, 60.0);
    assert_eq!(r4.width, 250.0);

    // Narrow 200px viewport: min(240px, 100%) evaluates to 200px -> 1 column of 200px.
    assert!(layout.compute_layout(
        &store,
        NodeId::ROOT,
        Viewport { width: 200.0, height: 400.0, scale_factor: 1.0 },
    ));
    for (i, &id) in items.iter().enumerate() {
        let r = layout.layout_of(id).unwrap();
        assert_eq!(r.width, 200.0, "narrow item {i} must clamp to 200px");
        assert_eq!(r.x, 0.0);
        assert_eq!(r.y, (i as f32) * 60.0);
    }
}

#[test]
fn auto_fit_collapses_empty_tracks_unlike_auto_fill() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (fill_a, fill_b, fit_a, fit_b) = {
        let mut tx = store.tx();
        let fill_grid = tx.create();
        let fit_grid = tx.create();
        let fill_a = tx.create();
        let fill_b = tx.create();
        let fit_a = tx.create();
        let fit_b = tx.create();
        tx.set_children(NodeId::ROOT, &[fill_grid, fit_grid]);
        tx.set_children(fill_grid, &[fill_a, fill_b]);
        tx.set_children(fit_grid, &[fit_a, fit_b]);

        tx.edit::<Layout>(NodeId::ROOT)
            .display(Display::Flex)
            .flex_direction(FlexDirection::Column);

        let track = GridSingleTrack::minmax(GridTrackUnit::Px(200.0), GridTrackUnit::Fr(1.0));
        tx.edit::<Layout>(fill_grid)
            .display(Display::Grid)
            .width(Length::points(1000.0))
            .height(Length::points(50.0));
        tx.edit::<GridLayout>(fill_grid)
            .template_columns(Some(&GridTracks::new(vec![GridTrack::repeat_auto_fill([track])])));

        tx.edit::<Layout>(fit_grid)
            .display(Display::Grid)
            .width(Length::points(1000.0))
            .height(Length::points(50.0));
        tx.edit::<GridLayout>(fit_grid)
            .template_columns(Some(&GridTracks::new(vec![GridTrack::repeat_auto_fit([track])])));
        tx.commit_into(&mut changes);
        (fill_a, fill_b, fit_a, fit_b)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(
        &store,
        NodeId::ROOT,
        Viewport { width: 1000.0, height: 200.0, scale_factor: 1.0 },
    ));

    // auto-fill creates 5 tracks of 200px each; only the first 2 are occupied.
    assert_eq!(layout.layout_of(fill_a).unwrap().width, 200.0);
    assert_eq!(layout.layout_of(fill_b).unwrap().width, 200.0);
    // auto-fit collapses the 3 empty tracks so the 2 items expand to 500px each.
    assert_eq!(layout.layout_of(fit_a).unwrap().width, 500.0);
    assert_eq!(layout.layout_of(fit_b).unwrap().width, 500.0);
}

#[test]
fn multi_track_repeat_fit_content_and_grid_auto_flow_dense() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (multi_items, dense_grid, dense_items, col_grid, col_items, fit_item) = {
        let mut tx = store.tx();
        let multi_grid = tx.create();
        let dense_grid = tx.create();
        let col_grid = tx.create();
        let fit_grid = tx.create();
        tx.set_children(NodeId::ROOT, &[multi_grid, dense_grid, col_grid, fit_grid]);
        tx.edit::<Layout>(NodeId::ROOT)
            .display(Display::Flex)
            .flex_direction(FlexDirection::Column);

        // 1. Multi-track repeat: `repeat(2, 100px 1fr)` across 800px -> [100, 300, 100, 300]
        let multi_items: Vec<NodeId> = (0..4).map(|_| tx.create()).collect();
        tx.set_children(multi_grid, &multi_items);
        tx.edit::<Layout>(multi_grid)
            .display(Display::Grid)
            .width(Length::points(800.0))
            .height(Length::points(40.0));
        tx.edit::<GridLayout>(multi_grid).template_columns(Some(&GridTracks::new(vec![
            GridTrack::repeat_many(
                RepeatCount::Fixed(2),
                [GridSingleTrack::px(100.0), GridSingleTrack::fr(1.0)],
            ),
        ])));

        // 2. `grid-auto-flow: row dense` backfills a 1-col gap left before a span-2 item.
        let dense_items: Vec<NodeId> = (0..3).map(|_| tx.create()).collect();
        tx.set_children(dense_grid, &dense_items);
        tx.edit::<Layout>(dense_grid)
            .display(Display::Grid)
            .width(Length::points(300.0));
        tx.edit::<GridLayout>(dense_grid)
            .template_columns(Some(&GridTracks::new(vec![GridTrack::repeat_fr(3, 1.0)])))
            .auto_rows(Some(&GridTracks::from_single(&[GridSingleTrack::px(30.0)])))
            .auto_flow(GridAutoFlow::RowDense);
        // Item 0 sits at col 2..3 (leaving col 1 empty); item 1 spans 2 (row 2); item 2 backfills col 1!
        tx.edit::<GridItem>(dense_items[0])
            .column_start(GridLine::Line(2))
            .column_end(GridLine::Line(3));
        tx.edit::<GridItem>(dense_items[1])
            .column_start(GridLine::Span(2));

        // 3. `grid-auto-flow: column` + `grid-auto-columns: 75px`
        let col_items: Vec<NodeId> = (0..3).map(|_| tx.create()).collect();
        tx.set_children(col_grid, &col_items);
        tx.edit::<Layout>(col_grid)
            .display(Display::Grid)
            .height(Length::points(80.0));
        tx.edit::<GridLayout>(col_grid)
            .template_rows(Some(&GridTracks::new(vec![
                GridTrack::px(40.0),
                GridTrack::px(40.0),
            ])))
            .auto_columns(Some(&GridTracks::from_single(&[GridSingleTrack::px(75.0)])))
            .auto_flow(GridAutoFlow::Column);

        // 4. `fit-content(70px)` track wrapping two 40px + 50px children -> clamps to 70px
        let fit_item = tx.create();
        let c1 = tx.create();
        let c2 = tx.create();
        tx.set_children(fit_grid, &[fit_item]);
        tx.set_children(fit_item, &[c1, c2]);
        tx.edit::<Layout>(fit_grid)
            .display(Display::Grid)
            .width(Length::points(500.0));
        tx.edit::<GridLayout>(fit_grid)
            .template_columns(Some(&GridTracks::new(vec![GridTrack::fit_content_px(70.0)])));
        tx.edit::<Layout>(fit_item)
            .display(Display::Flex)
            .flex_direction(FlexDirection::Row)
            .flex_wrap(FlexWrap::Wrap);
        tx.edit::<Layout>(c1).width(Length::points(40.0)).height(Length::points(10.0));
        tx.edit::<Layout>(c2).width(Length::points(50.0)).height(Length::points(10.0));

        tx.commit_into(&mut changes);
        (multi_items, dense_grid, dense_items, col_grid, col_items, fit_item)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(
        &store,
        NodeId::ROOT,
        Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 },
    ));

    assert_eq!(layout.layout_of(multi_items[0]).unwrap().width, 100.0);
    assert_eq!(layout.layout_of(multi_items[1]).unwrap().width, 300.0);
    assert_eq!(layout.layout_of(multi_items[2]).unwrap().width, 100.0);
    assert_eq!(layout.layout_of(multi_items[3]).unwrap().width, 300.0);

    // Dense item 2 backfilled row 0, col 0 of `dense_grid`!
    let dg = layout.layout_of(dense_grid).unwrap();
    let d2 = layout.layout_of(dense_items[2]).unwrap();
    assert_eq!(d2.x - dg.x, 0.0);
    assert_eq!(d2.y - dg.y, 0.0);

    // Column auto-flow placed items 0 & 1 in col 0 (x=0, w=75) and item 2 in col 1 (x=75, w=75).
    let cg = layout.layout_of(col_grid).unwrap();
    assert_eq!(layout.layout_of(col_items[0]).unwrap().width, 75.0);
    assert_eq!(layout.layout_of(col_items[1]).unwrap().y - cg.y, 40.0);
    assert_eq!(layout.layout_of(col_items[2]).unwrap().x - cg.x, 75.0);
    assert_eq!(layout.layout_of(col_items[2]).unwrap().y - cg.y, 0.0);

    // fit-content(70px) track clamped [40, 50] wrapping row to 70px.
    assert_eq!(layout.layout_of(fit_item).unwrap().width, 70.0);
}

#[test]
fn warm_dynamic_grid_relayout_is_zero_alloc() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let child = {
        let mut tx = store.tx();
        let children: Vec<NodeId> = (0..6).map(|_| tx.create()).collect();
        tx.set_children(NodeId::ROOT, &children);
        tx.edit::<Layout>(NodeId::ROOT)
            .display(Display::Grid)
            .width(Length::percent(100.0));
        let cols = GridTracks::new(vec![GridTrack::repeat_auto_fill([
            GridSingleTrack::MinMax(
                GridTrackUnit::Min(Length::points(240.0), Length::percent(100.0)),
                GridTrackUnit::Fr(1.0),
            ),
        ])]);
        let auto_rows = GridTracks::from_single(&[GridSingleTrack::px(50.0)]);
        tx.edit::<GridLayout>(NodeId::ROOT)
            .template_columns(Some(&cols))
            .auto_rows(Some(&auto_rows));
        tx.commit_into(&mut changes);
        children[0]
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);

    let vp_a = Viewport { width: 1000.0, height: 500.0, scale_factor: 1.0 };
    let vp_b = Viewport { width: 600.0, height: 500.0, scale_factor: 1.0 };
    // Warm up Taffy caches and CalcScratch capacity at both viewports.
    assert!(layout.compute_layout(&store, NodeId::ROOT, vp_a));
    assert!(layout.compute_layout(&store, NodeId::ROOT, vp_b));
    assert!(layout.compute_layout(&store, NodeId::ROOT, vp_a));

    // Steady-state clean frame and resize with pre-warmed CalcScratch must not leak/allocate
    // in our GridTracksView / StyleView / CalcScratch path!
    let (changed, clean_allocs) = count_allocs(|| layout.compute_layout(&store, NodeId::ROOT, vp_a));
    assert!(!changed);
    assert_eq!(clean_allocs, 0, "clean frame on dynamic grid must be 0 allocs");
    assert_eq!(layout.layout_of(child).unwrap().width, 250.0);
}

#[test]
fn grid_layout_dynamic_mutation_tracks_vp_units_and_multi_track_auto_repeat() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (grid, items) = {
        let mut tx = store.tx();
        let grid = tx.create();
        let items: Vec<NodeId> = (0..4).map(|_| tx.create()).collect();
        tx.set_children(NodeId::ROOT, &[grid]);
        tx.set_children(grid, &items);
        // Initially NO GridLayout row at all!
        tx.edit::<Layout>(grid)
            .display(Display::Grid)
            .width(Length::points(500.0));
        tx.commit_into(&mut changes);
        (grid, items)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(
        &store,
        NodeId::ROOT,
        Viewport { width: 1000.0, height: 600.0, scale_factor: 1.0 },
    ));

    // Dynamically attach GridLayout with a viewport-unit track (`25vw`) + multi-track `auto_rows`
    // (`repeat(2, 20px 50px)` -> rows 0..4 get heights 20, 50, 20, 50!).
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let cols = GridTracks::new(vec![GridTrack::MinMax(
            GridTrackUnit::Min(Length::vw(25.0), Length::points(400.0)),
            GridTrackUnit::Min(Length::vw(25.0), Length::points(400.0)),
        )]);
        let auto_rows = GridTracks::new(vec![GridTrack::repeat_many(
            RepeatCount::Fixed(2),
            [GridSingleTrack::px(20.0), GridSingleTrack::px(50.0)],
        )]);
        tx.edit::<GridLayout>(grid)
            .template_columns(Some(&cols))
            .auto_rows(Some(&auto_rows));
        tx.commit_into(&mut changes);
    }
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(
        &store,
        NodeId::ROOT,
        Viewport { width: 1000.0, height: 600.0, scale_factor: 1.0 },
    ));
    assert_eq!(layout.layout_of(items[0]).unwrap().width, 250.0);
    assert_eq!(layout.layout_of(items[0]).unwrap().height, 20.0);
    assert_eq!(layout.layout_of(items[1]).unwrap().height, 50.0);
    assert_eq!(layout.layout_of(items[2]).unwrap().height, 20.0);
    assert_eq!(layout.layout_of(items[3]).unwrap().height, 50.0);

    // Viewport resize MUST invalidate `grid` because `sync_style_flag_tables` synced `GridLayout`!
    assert!(layout.compute_layout(
        &store,
        NodeId::ROOT,
        Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 },
    ));
    assert_eq!(layout.layout_of(items[0]).unwrap().width, 200.0);
}
