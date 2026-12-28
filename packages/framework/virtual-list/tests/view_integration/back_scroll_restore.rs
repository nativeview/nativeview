//! Same-view Back/Forward scroll restoration tests across `VirtualList`, `VirtualGrid2D`, and
//! `SliverScrollView`, including RTL horizontal echoes, dataset clamp/reload, active user-drag
//! cancellation through target, and `scroll_to_index` echo suppression.

use super::*;
use nativeview_virtual_list::{
    CellCoord, CellPin, Grid2DControllerConfig, Sliver, SliverController, SliverControllerConfig,
    SliverScrollView, VirtualGrid2D, VirtualGrid2DController,
};

#[test]
fn same_view_back_restore_survives_host_echoes_dataset_clamp_and_horizontal_axis() {
    let memory = nativeview_view::ScrollMemory::new();
    let context = memory.clone();
    let count_sig = Rc::new(Cell::new(None::<LocalSignal<usize>>));
    let count_out = count_sig.clone();
    let handle = Rc::new(Cell::new(None));
    let out = handle.clone();
    let mut h = Harness::new(400.0, 300.0, move || {
        nativeview_reactive::provide_context(context);
        let count = LocalSignal::new(500usize);
        count_out.set(Some(count));
        let ctrl = VirtualListController::with_count(500);
        out.set(Some(ctrl));
        VirtualList::builder()
            .controller(ctrl)
            .item_count(move || count.get())
            .fixed_item_size(40.0)
            .test_id("same-view-v")
            .render_item(|i| {
                Node::new()
                    .style(TypedStyle::new().height_px(40.0))
                    .child(Text(format!("row-{i}")))
                    .into_any_view()
            })
            .build()
    });
    h.pump_layout(4);
    let ctrl = handle.get().expect("ctrl");
    let count = count_sig.get().expect("count");
    let node = h.find("same-view-v");

    // Entry A: scroll to 600 and capture.
    h.dispatch_scroll(node, 0.0, 600.0, 16);
    h.render();
    let entry_a = memory.capture();
    assert_eq!(entry_a[0].y, 600.0);

    // Entry B: dataset shrinks to 5 items (max_scroll = 0), clamping offset to 0.
    h.surface.in_root_scope(|| count.set(5));
    h.render();
    assert_eq!(memory.capture()[0].y, 0.0);

    // Back to Entry A while dataset is still 5, then Entry A reloads to 500 items.
    h.surface.in_root_scope(|| memory.restore(&entry_a));
    h.render();
    h.surface.in_root_scope(|| count.set(500));
    h.render();
    assert_eq!(
        h.surface.in_root_scope(|| untrack(|| ctrl.scroll_offset().get())),
        600.0,
        "Back restore must wait through clamp/reload and seek to 600"
    );
    assert_eq!(h.scroll_row(node).requested_scroll_y(), Some(600.0));

    // Stale pre-emit (0.0) and target (600.0) echoes must be suppressed.
    h.dispatch_scroll(node, 0.0, 0.0, 32);
    h.render();
    assert_eq!(
        h.surface.in_root_scope(|| untrack(|| ctrl.scroll_offset().get())),
        600.0
    );
    h.dispatch_scroll(node, 0.0, 600.0, 48);
    h.render();
    assert_eq!(
        h.surface.in_root_scope(|| untrack(|| ctrl.scroll_offset().get())),
        600.0
    );

    // Horizontal VirtualList captures & restores on x axis.
    let h_mem = nativeview_view::ScrollMemory::new();
    let h_ctx = h_mem.clone();
    let h_ctrl_slot = Rc::new(Cell::new(None));
    let h_ctrl_out = h_ctrl_slot.clone();
    let mut hh = Harness::new(400.0, 200.0, move || {
        nativeview_reactive::provide_context(h_ctx);
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 200,
            axis: Axis::Horizontal,
            item_size_estimate: 50.0,
            ..VirtualListControllerConfig::default()
        });
        h_ctrl_out.set(Some(ctrl));
        VirtualList::builder()
            .controller(ctrl)
            .fixed_item_size(50.0)
            .test_id("same-view-h")
            .render_item(|_| Node::new().style(TypedStyle::new().width_px(50.0)).into_any_view())
            .build()
    });
    hh.pump_layout(4);
    let h_ctrl = h_ctrl_slot.get().expect("h_ctrl");
    let h_node = hh.find("same-view-h");
    hh.dispatch_scroll(h_node, 450.0, 0.0, 16);
    hh.render();
    let h_pos = h_mem.capture();
    assert_eq!((h_pos[0].x, h_pos[0].y), (450.0, 0.0));
    hh.dispatch_scroll(h_node, 50.0, 0.0, 32);
    hh.render();
    hh.surface.in_root_scope(|| h_mem.restore(&h_pos));
    hh.render();
    assert_eq!(hh.scroll_row(h_node).requested_scroll_x(), Some(450.0));
    assert_eq!(
        hh.surface.in_root_scope(|| untrack(|| h_ctrl.scroll_offset().get())),
        450.0
    );
}

#[test]
fn user_drag_through_pending_restore_target_cancels_without_interrupting_drag() {
    let memory = nativeview_view::ScrollMemory::new();
    let context = memory.clone();
    let count_sig = Rc::new(Cell::new(None::<LocalSignal<usize>>));
    let count_out = count_sig.clone();
    let handle = Rc::new(Cell::new(None));
    let out = handle.clone();
    let mut h = Harness::new(400.0, 300.0, move || {
        nativeview_reactive::provide_context(context);
        let count = LocalSignal::new(200usize);
        count_out.set(Some(count));
        let ctrl = VirtualListController::with_count(200);
        out.set(Some(ctrl));
        VirtualList::builder()
            .controller(ctrl)
            .item_count(move || count.get())
            .fixed_item_size(40.0)
            .test_id("drag-cancel")
            .render_item(|i| {
                Node::new()
                    .style(TypedStyle::new().height_px(40.0))
                    .child(Text(format!("r-{i}")))
                    .into_any_view()
            })
            .build()
    });
    h.pump_layout(4);
    let ctrl = handle.get().expect("ctrl");
    let count = count_sig.get().expect("count");
    let node = h.find("drag-cancel");

    // Capture saved position y = 500 on 200 items, then shrink to 15 items (max_scroll = 300).
    h.dispatch_scroll(node, 0.0, 500.0, 16);
    h.render();
    let saved = memory.capture();
    assert_eq!(saved[0].y, 500.0);

    h.surface.in_root_scope(|| count.set(15));
    h.render();

    // Request a restore to y = 500 while max_scroll is only 300 -> restore waits via settle!
    let seq_before_restore = h.scroll_row(node).requested_scroll_seq();
    h.surface.in_root_scope(|| memory.restore(&saved));
    h.render();
    assert_eq!(h.scroll_row(node).requested_scroll_seq(), seq_before_restore);

    // User starts dragging from 300 down to 120 -> cancels pending restore without killing drag!
    h.surface.in_root_scope(|| ctrl.set_user_scroll_state(UserScrollState::Dragging));
    h.dispatch_scroll(node, 0.0, 120.0, 32);
    h.render();

    // Even when content later expands so max_scroll >= 500 and user drags straight through 500,
    // pending restore MUST stay cancelled and MUST NOT emit a programmatic seek or reset drag!
    h.surface.in_root_scope(|| count.set(200));
    h.render();
    h.dispatch_scroll(node, 0.0, 500.0, 48);
    h.render();
    assert_eq!(
        h.scroll_row(node).requested_scroll_seq(),
        seq_before_restore,
        "dragging through target must not fire a programmatic restore seek"
    );
    assert_eq!(
        h.surface.in_root_scope(|| untrack(|| ctrl.scroll_offset().get())),
        500.0
    );
    // Subsequent drag movement to 560 continues uninterrupted (user_state was NOT reset to Idle).
    h.dispatch_scroll(node, 0.0, 560.0, 64);
    h.render();
    assert_eq!(
        h.surface.in_root_scope(|| untrack(|| ctrl.scroll_offset().get())),
        560.0
    );
}

#[test]
fn scroll_to_index_suppresses_stale_pre_emit_host_scroll_echo() {
    let handle = Rc::new(Cell::new(None));
    let out = handle.clone();
    let mut h = Harness::new(400.0, 300.0, move || {
        let ctrl = VirtualListController::with_count(200);
        out.set(Some(ctrl));
        VirtualList::builder()
            .controller(ctrl)
            .fixed_item_size(40.0)
            .test_id("idx-echo")
            .render_item(|_| Node::new().style(TypedStyle::new().height_px(40.0)).into_any_view())
            .build()
    });
    h.pump_layout(4);
    let ctrl = handle.get().expect("ctrl");
    let node = h.find("idx-echo");

    h.dispatch_scroll(node, 0.0, 200.0, 16);
    h.render();
    h.surface.in_root_scope(|| ctrl.scroll_to_index(40, ScrollAlign::Start));
    h.render();
    assert_eq!(h.surface.in_root_scope(|| untrack(|| ctrl.scroll_offset().get())), 1600.0);

    // Stale pre-emit echo at 200.0 must be suppressed by EmittedScrollGuard.
    h.dispatch_scroll(node, 0.0, 200.0, 32);
    h.render();
    assert_eq!(
        h.surface.in_root_scope(|| untrack(|| ctrl.scroll_offset().get())),
        1600.0,
        "scroll_to_index must seed pending_prev_visual so stale pre-emit echo is ignored"
    );
}

#[test]
fn grid2d_and_sliver_back_restore_handles_mid_drag_and_rtl_horizontal_echoes() {
    // 1. VirtualGrid2D LTR mid-drag Back restore + stale echo suppression.
    let g_mem = nativeview_view::ScrollMemory::new();
    let g_ctx = g_mem.clone();
    let g_slot = Rc::new(Cell::new(None));
    let g_out = g_slot.clone();
    let mut gh = Harness::new(400.0, 300.0, move || {
        nativeview_reactive::provide_context(g_ctx);
        let ctrl = VirtualGrid2DController::with_counts(200, 50);
        g_out.set(Some(ctrl));
        Node::new()
            .style(TypedStyle::new().width_px(400.0).height_px(300.0))
            .child(
                VirtualGrid2D::builder()
                    .controller(ctrl)
                    .test_id("back-grid2d")
                    .render_cell(|(c, _): (CellCoord, CellPin)| {
                        Text(format!("{},{}", c.row, c.col)).into_any_view()
                    })
                    .build(),
            )
    });
    gh.pump_layout(4);
    let g_ctrl = g_slot.get().expect("grid2d ctrl");
    let g_node = gh.find("back-grid2d");

    gh.dispatch_scroll(g_node, 240.0, 480.0, 16);
    gh.render();
    let entry_a = g_mem.capture();
    assert_eq!((entry_a[0].x, entry_a[0].y), (240.0, 480.0));

    gh.surface.in_root_scope(|| g_ctrl.set_user_scroll_state(UserScrollState::Dragging));
    gh.dispatch_scroll(g_node, 40.0, 80.0, 32);
    gh.render();

    gh.surface.in_root_scope(|| g_mem.restore(&entry_a));
    gh.render();
    assert_eq!(
        gh.surface.in_root_scope(|| (untrack(|| g_ctrl.scroll_x().get()), untrack(|| g_ctrl.scroll_y().get()))),
        (240.0, 480.0)
    );
    gh.dispatch_scroll(g_node, 40.0, 80.0, 48);
    gh.render();
    assert_eq!(
        gh.surface.in_root_scope(|| (untrack(|| g_ctrl.scroll_x().get()), untrack(|| g_ctrl.scroll_y().get()))),
        (240.0, 480.0)
    );

    // 2. VirtualGrid2D RTL horizontal: negative host echoes are negated into positive logical x.
    let rg_mem = nativeview_view::ScrollMemory::new();
    let rg_ctx = rg_mem.clone();
    let rg_slot = Rc::new(Cell::new(None));
    let rg_out = rg_slot.clone();
    let mut rgh = Harness::new(400.0, 300.0, move || {
        nativeview_reactive::provide_context(rg_ctx);
        let ctrl = VirtualGrid2DController::new(Grid2DControllerConfig {
            row_count: 50,
            col_count: 80,
            direction: InlineDirection::Rtl,
            ..Grid2DControllerConfig::default()
        });
        rg_out.set(Some(ctrl));
        Node::new()
            .style(TypedStyle::new().width_px(400.0).height_px(300.0))
            .child(
                VirtualGrid2D::builder()
                    .controller(ctrl)
                    .test_id("rtl-grid2d")
                    .render_cell(|(c, _): (CellCoord, CellPin)| {
                        Text(format!("{},{}", c.row, c.col)).into_any_view()
                    })
                    .build(),
            )
    });
    rgh.pump_layout(4);
    let rg_ctrl = rg_slot.get().expect("rtl grid2d ctrl");
    let rg_node = rgh.find("rtl-grid2d");

    // Host reports negative x = -300.0 in RTL -> logical scroll_x = 300.0.
    rgh.dispatch_scroll(rg_node, -300.0, 100.0, 16);
    rgh.render();
    let rg_saved = rg_mem.capture();
    assert_eq!((rg_saved[0].x, rg_saved[0].y), (300.0, 100.0));

    rgh.dispatch_scroll(rg_node, -60.0, 20.0, 32);
    rgh.render();
    rgh.surface.in_root_scope(|| rg_mem.restore(&rg_saved));
    rgh.render();
    assert_eq!(rgh.scroll_row(rg_node).requested_scroll_x(), Some(-300.0));
    // Stale negative pre-emit (-60.0) and target (-300.0) echoes must both be suppressed!
    rgh.dispatch_scroll(rg_node, -60.0, 20.0, 48);
    rgh.render();
    assert_eq!(
        rgh.surface.in_root_scope(|| (untrack(|| rg_ctrl.scroll_x().get()), untrack(|| rg_ctrl.scroll_y().get()))),
        (300.0, 100.0),
        "RTL Grid2D must negate negative host scroll echoes"
    );

    // 3. SliverScrollView horizontal RTL: initial restored offset emits -restored and echoes negate.
    let s_mem = nativeview_view::ScrollMemory::new();
    let s_ctx = s_mem.clone();
    let s_slot = Rc::new(Cell::new(None));
    let s_out = s_slot.clone();
    let mut sh = Harness::new(400.0, 200.0, move || {
        nativeview_reactive::provide_context(s_ctx);
        let ctrl = SliverController::new(SliverControllerConfig {
            axis: Axis::Horizontal,
            direction: InlineDirection::Rtl,
            ..SliverControllerConfig::default()
        });
        s_out.set(Some(ctrl));
        Node::new()
            .style(TypedStyle::new().width_px(400.0).height_px(200.0))
            .child(
                SliverScrollView::builder()
                    .controller(ctrl)
                    .test_id("rtl-sliver")
                    .slivers(vec![Sliver::list(ItemKey(1), 200)
                        .fixed_item_size(50.0)
                        .render_item(|i| Text(format!("s-{i}")).into_any_view())])
                    .build(),
            )
    });
    sh.pump_layout(4);
    let s_ctrl = s_slot.get().expect("rtl sliver ctrl");
    let s_node = sh.find("rtl-sliver");

    // Host reports -420.0 in horizontal RTL -> logical offset 420.0.
    sh.dispatch_scroll(s_node, -420.0, 0.0, 16);
    sh.render();
    let s_saved = s_mem.capture();
    assert_eq!(s_saved[0].x, 420.0);

    sh.surface.in_root_scope(|| s_ctrl.set_user_scroll_state(UserScrollState::Dragging));
    sh.dispatch_scroll(s_node, -80.0, 0.0, 32);
    sh.render();

    sh.surface.in_root_scope(|| s_mem.restore(&s_saved));
    sh.render();
    assert_eq!(sh.scroll_row(s_node).requested_scroll_x(), Some(-420.0));
    sh.dispatch_scroll(s_node, -80.0, 0.0, 48);
    sh.render();
    assert_eq!(
        sh.surface.in_root_scope(|| untrack(|| s_ctrl.scroll_offset().get())),
        420.0,
        "RTL SliverScrollView must negate negative host scroll echoes"
    );
}
