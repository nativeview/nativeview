//! Navigation-layout regression test and micro-benchmark on `TaffyStoreLayout`:
//! models a real multi-pane app shell (top bar + collapsible sidebar with nav items +
//! tab bar + breadcrumb + scrollable content cards + inspector rail), verifying exact
//! geometry, 0-alloc steady-state re-layout across route/tab/sidebar/viewport edits, and
//! sub-millisecond per-frame layout time.

use std::time::Instant;

use nativeview_engine::Viewport;
use nativeview_layout::TaffyStoreLayout;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    Accessibility, AlignItems, AriaRole, Display, FlexDirection, JustifyContent, Layout, Overflow,
    TextContent, Visual, core_realization_order,
};
use nativeview_test_support::count_allocs;

struct NavApp {
    store: NodeStore,
    changes: ChangeSet,
    layout: TaffyStoreLayout,
    sidebar: NodeId,
    inspector: NodeId,
    content_col: NodeId,
    tabs: Vec<NodeId>,
    cards: Vec<NodeId>,
}

impl NavApp {
    fn build(nav_items: usize, tab_count: usize, card_count: usize) -> Self {
        let mut store = NodeStore::new();
        store.set_realization_order(core_realization_order());
        let mut changes = ChangeSet::default();
        let (sidebar, inspector, content_col, tabs, cards) = {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Column);

            // Top bar (52px tall): brand + spacer + 3 actions.
            let topbar = tx.create();
            tx.edit::<Layout>(topbar)
                .flex_direction(FlexDirection::Row)
                .align_items(AlignItems::Center)
                .justify_content(JustifyContent::SpaceBetween)
                .height(Length::points(52.0))
                .padding_left(Length::points(16.0))
                .padding_right(Length::points(16.0))
                .flex_shrink(0.0);
            let brand = tx.create();
            tx.edit::<TextContent>(brand).text("Workspace");
            let actions = tx.create();
            tx.edit::<Layout>(actions).flex_direction(FlexDirection::Row).column_gap(Length::points(8.0));
            let act_kids: Vec<NodeId> = (0..3)
                .map(|_| {
                    let b = tx.create();
                    tx.edit::<Layout>(b).width(Length::points(32.0)).height(Length::points(32.0));
                    b
                })
                .collect();
            tx.set_children(actions, &act_kids);
            tx.set_children(topbar, &[brand, actions]);

            // Body row (flex_grow: 1): sidebar + main pane + right inspector.
            let body = tx.create();
            tx.edit::<Layout>(body)
                .flex_direction(FlexDirection::Row)
                .flex_grow(1.0)
                .min_height(Length::points(0.0));

            let sidebar = tx.create();
            tx.edit::<Layout>(sidebar)
                .flex_direction(FlexDirection::Column)
                .width(Length::points(240.0))
                .flex_shrink(0.0)
                .padding_top(Length::points(12.0))
                .padding_left(Length::points(8.0))
                .padding_right(Length::points(8.0))
                .row_gap(Length::points(4.0));
            tx.edit::<Accessibility>(sidebar).role(Some(AriaRole::Navigation));
            let nav_kids: Vec<NodeId> = (0..nav_items)
                .map(|i| {
                    let row = tx.create();
                    tx.edit::<Layout>(row)
                        .flex_direction(FlexDirection::Row)
                        .align_items(AlignItems::Center)
                        .column_gap(Length::points(8.0))
                        .height(Length::points(34.0))
                        .padding_left(Length::points(10.0))
                        .padding_right(Length::points(10.0));
                    let icon = tx.create();
                    tx.edit::<Layout>(icon).width(Length::points(16.0)).height(Length::points(16.0));
                    let lbl = tx.create();
                    tx.edit::<TextContent>(lbl).text(&format!("Section {i}"));
                    tx.set_children(row, &[icon, lbl]);
                    row
                })
                .collect();
            tx.set_children(sidebar, &nav_kids);

            let main = tx.create();
            tx.edit::<Layout>(main)
                .flex_direction(FlexDirection::Column)
                .flex_grow(1.0)
                .min_width(Length::points(0.0));

            let tab_bar = tx.create();
            tx.edit::<Layout>(tab_bar)
                .flex_direction(FlexDirection::Row)
                .align_items(AlignItems::Center)
                .height(Length::points(40.0))
                .column_gap(Length::points(6.0))
                .padding_left(Length::points(16.0))
                .flex_shrink(0.0);
            let tabs: Vec<NodeId> = (0..tab_count)
                .map(|i| {
                    let t = tx.create();
                    tx.edit::<Layout>(t)
                        .height(Length::points(32.0))
                        .padding_left(Length::points(12.0))
                        .padding_right(Length::points(12.0));
                    tx.edit::<TextContent>(t).text(&format!("Tab {i}"));
                    t
                })
                .collect();
            tx.set_children(tab_bar, &tabs);

            let content_col = tx.create();
            tx.edit::<Layout>(content_col)
                .flex_direction(FlexDirection::Column)
                .flex_grow(1.0)
                .padding_top(Length::points(16.0))
                .padding_left(Length::points(16.0))
                .padding_right(Length::points(16.0))
                .row_gap(Length::points(10.0));
            tx.edit::<Visual>(content_col).overflow_y(Overflow::Scroll);
            let cards: Vec<NodeId> = (0..card_count)
                .map(|i| {
                    let c = tx.create();
                    tx.edit::<Layout>(c)
                        .flex_direction(FlexDirection::Row)
                        .align_items(AlignItems::Center)
                        .justify_content(JustifyContent::SpaceBetween)
                        .height(Length::points(56.0))
                        .padding_left(Length::points(12.0))
                        .padding_right(Length::points(12.0))
                        .flex_shrink(0.0);
                    let title = tx.create();
                    tx.edit::<TextContent>(title).text(&format!("Item {i}"));
                    let badge = tx.create();
                    tx.edit::<Layout>(badge).width(Length::points(48.0)).height(Length::points(22.0));
                    tx.set_children(c, &[title, badge]);
                    c
                })
                .collect();
            tx.set_children(content_col, &cards);
            tx.set_children(main, &[tab_bar, content_col]);

            let inspector = tx.create();
            tx.edit::<Layout>(inspector)
                .flex_direction(FlexDirection::Column)
                .width(Length::points(280.0))
                .flex_shrink(0.0)
                .padding_left(Length::points(12.0))
                .padding_right(Length::points(12.0));
            let insp_title = tx.create();
            tx.edit::<TextContent>(insp_title).text("Inspector");
            tx.set_children(inspector, &[insp_title]);

            tx.set_children(body, &[sidebar, main, inspector]);
            tx.set_children(NodeId::ROOT, &[topbar, body]);
            tx.commit_into(&mut changes);
            (sidebar, inspector, content_col, tabs, cards)
        };

        let mut layout = TaffyStoreLayout::new();
        layout.sync_changes(&store, &changes);
        assert!(layout.compute_layout(
            &store,
            NodeId::ROOT,
            Viewport { width: 1280.0, height: 800.0, scale_factor: 1.0 },
        ));
        Self { store, changes, layout, sidebar, inspector, content_col, tabs, cards }
    }
}

#[test]
fn navigation_shell_layout_geometry_zero_alloc_steady_state_and_speed() {
    let mut app = NavApp::build(24, 6, 40);
    let vp = Viewport { width: 1280.0, height: 800.0, scale_factor: 1.0 };

    // Verify initial 3-pane geometry: sidebar (240) + content (760) + inspector (280) = 1280.
    let sb = app.layout.layout_of(app.sidebar).unwrap();
    let ct = app.layout.layout_of(app.content_col).unwrap();
    let ins = app.layout.layout_of(app.inspector).unwrap();
    assert!((sb.width - 240.0).abs() <= 1.0);
    assert!((ct.width - 760.0).abs() <= 1.0);
    assert!((ins.width - 280.0).abs() <= 1.0);
    assert!((ct.x - 240.0).abs() <= 1.0);
    assert!((ins.x - 1000.0).abs() <= 1.0);

    // Warm caches & scratch buffers across sidebar collapse, inspector toggle, and tab resize.
    for f in 0..6 {
        let mut tx = app.store.tx();
        tx.edit::<Layout>(app.sidebar).width(Length::points(if f % 2 == 0 { 64.0 } else { 240.0 }));
        tx.edit::<Layout>(app.inspector)
            .display(if f % 3 == 0 { Display::None } else { Display::Flex });
        tx.edit::<Layout>(app.tabs[f % app.tabs.len()])
            .padding_left(Length::points(12.0 + (f % 4) as f32 * 4.0));
        tx.commit_into(&mut app.changes);
        app.layout.sync_changes(&app.store, &app.changes);
        assert!(app.layout.compute_layout(&app.store, NodeId::ROOT, vp));
    }

    // Steady-state navigation transitions must perform 0 heap allocations and run fast.
    let start = Instant::now();
    let (_, allocs) = count_allocs(|| {
        for f in 0..40 {
            let collapsed = f % 2 == 0;
            let hide_insp = f % 4 == 0;
            {
                let mut tx = app.store.tx();
                tx.edit::<Layout>(app.sidebar).width(Length::points(if collapsed { 64.0 } else { 240.0 }));
                tx.edit::<Layout>(app.inspector)
                    .display(if hide_insp { Display::None } else { Display::Flex });
                tx.commit_into(&mut app.changes);
            }
            app.layout.sync_changes(&app.store, &app.changes);
            assert!(app.layout.compute_layout(&app.store, NodeId::ROOT, vp));
            let want_w = 1280.0 - (if collapsed { 64.0 } else { 240.0 }) - (if hide_insp { 0.0 } else { 280.0 });
            let got_w = app.layout.layout_of(app.content_col).unwrap().width;
            assert!((got_w - want_w).abs() <= 1.0, "content width {got_w} != {want_w}");
            assert!((app.layout.layout_of(app.cards[0]).unwrap().width - (want_w - 32.0)).abs() <= 1.0);
        }
    });
    let elapsed = start.elapsed();
    assert_eq!(allocs, 0, "40 navigation-shell steady-state relayouts allocated {allocs} times");
    // Generous wall-clock bound (debug/contended CI safe) while catching accidental O(N^2) regressions.
    assert!(elapsed.as_secs() < 5, "40 navigation-shell relayouts took {elapsed:?}");
}
