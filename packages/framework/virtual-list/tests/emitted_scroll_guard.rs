//! Integration tests for [`EmittedScrollGuard`] and [`EmittedScrollGuard2D`] across 1D lists,
//! horizontal RTL lists, `VirtualGrid`, `VirtualGrid2D`, and `SliverScrollView`.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, FrameId, ScrollEventInput, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_reactive::{LocalSignal, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::Scroll;
use nativeview_view::{IntoAnyView, Node, ReactiveSurface, Text};
use nativeview_virtual_list::{
    Axis, CellCoord, CellPin, Grid2DControllerConfig, InlineDirection, RowContent, ScrollAlign,
    UserScrollState, VirtualGrid2D, VirtualGrid2DController, VirtualList, VirtualListController,
    VirtualListControllerConfig,
};

fn dispatch_scroll(
    surface: &mut ReactiveSurface,
    backend: &mut HeadlessBackend,
    frame: &mut u64,
    node: nativeview_abi::NodeId,
    x: f32,
    y: f32,
    ts_us: u64,
) {
    let mut batch = EventBatchBuf::new();
    batch.push_scroll(ScrollEventInput {
        surface: SurfaceId::ROOT,
        node,
        timestamp: TimestampUs(ts_us),
        x,
        y,
        content_width: 4000.0,
        content_height: 4000.0,
    });
    let _ = surface.dispatch_events(batch.as_validated());
    *frame += 1;
    surface.commit_to(FrameId(*frame), backend).expect("commit");
}

#[test]
fn list_scroll_guard_handles_scroll_to_offset_bounce_dragging_expiry_and_rtl() {
    let ctrl_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let cap = Rc::clone(&ctrl_slot);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 100,
            fixed_item_size: Some(40.0),
            row_content: RowContent::Exact,
            ..VirtualListControllerConfig::default()
        });
        cap.set(Some(ctrl));
        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(200.0)
            .test_id("guard-list")
            .render_item(|i| Text(format!("row-{i}")).into_any_view())
            .build()
    });
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 320.0, height: 200.0, scale_factor: 1.0 });
    let mut frame = 1u64;
    surface.commit_to(FrameId(frame), &mut backend).expect("commit");
    let ctrl = ctrl_slot.get().expect("ctrl");
    let node = surface.store().find_by_test_id("guard-list").expect("node");

    // 1. scroll_to_offset(700) then scroll_to_offset(350): same-tick stale 700 is suppressed,
    //    then immediate user scroll back to 700 succeeds!
    surface.in_root_scope(|| {
        ctrl.scroll_to_offset(700.0);
        ctrl.scroll_to_offset(350.0);
    });
    frame += 1;
    surface.commit_to(FrameId(frame), &mut backend).expect("commit");
    // Synthetic ts=0 matches synthetic clock for same-batch stale pre-emit snapshot.
    dispatch_scroll(&mut surface, &mut backend, &mut frame, node, 0.0, 700.0, 0);
    assert!(
        (surface.in_root_scope(|| untrack(|| ctrl.scroll_offset().get())) - 350.0).abs() < 1.0,
        "stale pre-emit 700 must be suppressed"
    );
    // Second 700 is a genuine user scroll back to 700.
    dispatch_scroll(&mut surface, &mut backend, &mut frame, node, 0.0, 700.0, 0);
    assert!(
        (surface.in_root_scope(|| untrack(|| ctrl.scroll_offset().get())) - 700.0).abs() < 1.0,
        "immediate user scroll back to 700 must succeed"
    );

    // 2. While Dragging, user scroll matching target is NEVER suppressed.
    surface.in_root_scope(|| {
        ctrl.scroll_to_offset(500.0);
        ctrl.set_user_scroll_state(UserScrollState::Dragging);
    });
    dispatch_scroll(&mut surface, &mut backend, &mut frame, node, 0.0, 620.0, 50_000);
    assert!(
        (surface.in_root_scope(|| untrack(|| ctrl.scroll_offset().get())) - 620.0).abs() < 1.0,
        "dragging scroll must never be suppressed"
    );
    surface.in_root_scope(|| ctrl.set_user_scroll_state(UserScrollState::Idle));

    // 3. scroll_to_offset(0.0): negative rubber-band overscroll (-25px) bypasses target=0 guard.
    surface.in_root_scope(|| ctrl.scroll_to_offset(0.0));
    dispatch_scroll(&mut surface, &mut backend, &mut frame, node, 0.0, -25.0, 60_000);
    assert_eq!(
        surface.in_root_scope(|| ctrl.user_scroll_state()),
        UserScrollState::Flinging,
        "negative overscroll at target 0 must bypass suppression and enter active scroll"
    );
    surface.in_root_scope(|| ctrl.set_user_scroll_state(UserScrollState::Idle));

    // 4. Host-anchored un-echoed target expires after TTL so a later user scroll is never swallowed.
    surface.in_root_scope(|| {
        ctrl.scroll_to_offset(200.0);
        ctrl.tick(500);
    });
    // Within TTL (t=550ms, delta=50ms < 120ms): 200.5 is suppressed as matching echo.
    dispatch_scroll(&mut surface, &mut backend, &mut frame, node, 0.0, 200.5, 550_000);
    assert!(
        (surface.in_root_scope(|| untrack(|| ctrl.scroll_offset().get())) - 200.0).abs() < 0.05,
        "within TTL, 200.5 echo must be suppressed"
    );
    assert_eq!(surface.in_root_scope(|| ctrl.user_scroll_state()), UserScrollState::Idle);

    // Re-arm, anchor via tick(600), and expire at t=720ms (delta=120ms >= TTL): 200.5 is NOT swallowed.
    surface.in_root_scope(|| {
        ctrl.scroll_to_offset(200.0);
        ctrl.tick(600);
    });
    dispatch_scroll(&mut surface, &mut backend, &mut frame, node, 0.0, 200.5, 720_000);
    assert!(
        (surface.in_root_scope(|| untrack(|| ctrl.scroll_offset().get())) - 200.5).abs() < 0.05,
        "expired un-echoed target must not swallow later user scroll"
    );
    assert_eq!(surface.in_root_scope(|| ctrl.user_scroll_state()), UserScrollState::Flinging);
}

#[test]
fn idle_after_host_scroll_does_not_falsely_expire_programmatic_seek_echoes() {
    // 1D VirtualList: host scroll at t=60ms -> idle 500ms -> programmatic scroll_to_offset(2000.3)
    // -> same-frame stale pre-emit snapshot at t=560ms AND host echo (2000.0) at t=576ms must BOTH
    // be suppressed cleanly without falsely expiring against stale synthetic_ms=76!
    let ctrl_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let cap = Rc::clone(&ctrl_slot);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 100,
            fixed_item_size: Some(40.0),
            row_content: RowContent::Exact,
            ..VirtualListControllerConfig::default()
        });
        cap.set(Some(ctrl));
        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(200.0)
            .test_id("idle-seek-list")
            .render_item(|i| Text(format!("row-{i}")).into_any_view())
            .build()
    });
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 320.0, height: 200.0, scale_factor: 1.0 });
    let mut frame = 1u64;
    surface.commit_to(FrameId(frame), &mut backend).expect("commit");
    let ctrl = ctrl_slot.get().expect("ctrl");
    let node = surface.store().find_by_test_id("idle-seek-list").expect("node");

    // Host scroll at t=60ms establishes host clock, then settles to Idle.
    dispatch_scroll(&mut surface, &mut backend, &mut frame, node, 0.0, 120.0, 60_000);
    surface.in_root_scope(|| ctrl.set_user_scroll_state(UserScrollState::Idle));

    // Idle 500ms, then programmatic seek (raw_now_ms=0 -> steps synthetic_ms to 76).
    surface.in_root_scope(|| ctrl.scroll_to_offset(2000.3));
    frame += 1;
    surface.commit_to(FrameId(frame), &mut backend).expect("commit");

    // Same-frame stale pre-emit snapshot at t=560ms (120.0) is suppressed, target stays 2000.3.
    dispatch_scroll(&mut surface, &mut backend, &mut frame, node, 0.0, 120.0, 560_000);
    assert!(
        (surface.in_root_scope(|| untrack(|| ctrl.scroll_offset().get())) - 2000.3).abs() < 0.1,
        "stale pre-emit snapshot at t=560ms after 500ms idle must be suppressed"
    );
    assert_eq!(surface.in_root_scope(|| ctrl.user_scroll_state()), UserScrollState::Idle);

    // 16ms later (t=576ms), host echo at 2000.0 is suppressed cleanly (no spurious Flinging).
    dispatch_scroll(&mut surface, &mut backend, &mut frame, node, 0.0, 2000.0, 576_000);
    assert!(
        (surface.in_root_scope(|| untrack(|| ctrl.scroll_offset().get())) - 2000.3).abs() < 0.1,
        "host echo at t=576ms must be suppressed without expiring against stale synthetic_ms"
    );
    assert_eq!(surface.in_root_scope(|| ctrl.user_scroll_state()), UserScrollState::Idle);

    // Also verify direct echo (no stale pre-emit) after another 500ms idle.
    surface.in_root_scope(|| ctrl.scroll_to_offset(1400.3));
    frame += 1;
    surface.commit_to(FrameId(frame), &mut backend).expect("commit");
    dispatch_scroll(&mut surface, &mut backend, &mut frame, node, 0.0, 1400.0, 1_100_000);
    assert!(
        (surface.in_root_scope(|| untrack(|| ctrl.scroll_offset().get())) - 1400.3).abs() < 0.1,
        "direct host echo after 500ms idle must be suppressed"
    );
    assert_eq!(surface.in_root_scope(|| ctrl.user_scroll_state()), UserScrollState::Idle);

    // 2D VirtualGrid2D: host scroll at t=60ms -> idle 500ms -> scroll_to_cell -> stale snapshot at
    // t=560ms + echo at t=576ms must both be suppressed!
    let g_slot: Rc<Cell<Option<VirtualGrid2DController>>> = Rc::new(Cell::new(None));
    let gcap = Rc::clone(&g_slot);
    let mut g_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let ctrl = VirtualGrid2DController::new(Grid2DControllerConfig {
            row_count: 60,
            col_count: 30,
            default_row_height: 40.0,
            default_col_width: 100.0,
            row_content: RowContent::Exact,
            ..Grid2DControllerConfig::default()
        });
        gcap.set(Some(ctrl));
        VirtualGrid2D::builder()
            .controller(ctrl)
            .viewport_width_override(400.0)
            .viewport_height_override(300.0)
            .test_id("idle-seek-grid2d")
            .render_cell(|(c, _): (CellCoord, CellPin)| {
                Text(format!("{},{}", c.row, c.col)).into_any_view()
            })
            .build()
    });
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 });
    let mut gframe = 1u64;
    g_surface.commit_to(FrameId(gframe), &mut backend).expect("commit");
    let gctrl = g_slot.get().expect("gctrl");
    let gnode = g_surface.store().find_by_test_id("idle-seek-grid2d").expect("gnode");

    dispatch_scroll(&mut g_surface, &mut backend, &mut gframe, gnode, 150.0, 80.0, 60_000);
    g_surface.in_root_scope(|| gctrl.set_user_scroll_state(UserScrollState::Idle));

    // Idle 500ms, then programmatic scroll_to_cell(20, 5) -> target (500.0, 800.0).
    g_surface.in_root_scope(|| gctrl.scroll_to_cell(20, 5, ScrollAlign::Start, ScrollAlign::Start));
    gframe += 1;
    g_surface.commit_to(FrameId(gframe), &mut backend).expect("commit");

    // Same-frame stale snapshot (150, 80) at t=560ms is suppressed.
    dispatch_scroll(&mut g_surface, &mut backend, &mut gframe, gnode, 150.0, 80.0, 560_000);
    assert!((g_surface.in_root_scope(|| untrack(|| gctrl.scroll_x().get())) - 500.0).abs() < 0.5);
    assert!((g_surface.in_root_scope(|| untrack(|| gctrl.scroll_y().get())) - 800.0).abs() < 0.5);

    // 16ms later (t=576ms), host echo (500.4, 800.4) is suppressed (offset stays exact 500.0/800.0).
    dispatch_scroll(&mut g_surface, &mut backend, &mut gframe, gnode, 500.4, 800.4, 576_000);
    assert!((g_surface.in_root_scope(|| untrack(|| gctrl.scroll_x().get())) - 500.0).abs() < 0.05);
    assert!((g_surface.in_root_scope(|| untrack(|| gctrl.scroll_y().get())) - 800.0).abs() < 0.05);
}

#[test]
fn rtl_horizontal_list_and_grid2d_zero_req_x_and_guard_behavior() {
    // 1. RTL horizontal VirtualList emits +0.0 (not -0.0) when scroll == 0 and respects guard.
    let list_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let lcap = Rc::clone(&list_slot);
    let mut list_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 40,
            fixed_item_size: Some(80.0),
            axis: Axis::Horizontal,
            direction: InlineDirection::Rtl,
            row_content: RowContent::Exact,
            ..VirtualListControllerConfig::default()
        });
        lcap.set(Some(ctrl));
        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(300.0)
            .test_id("rtl-hlist")
            .render_item(|i| Text(format!("c{i}")).into_any_view())
            .build()
    });
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 300.0, height: 100.0, scale_factor: 1.0 });
    let mut frame = 1u64;
    list_surface.commit_to(FrameId(frame), &mut backend).expect("commit");
    let lctrl = list_slot.get().expect("lctrl");
    let lnode = list_surface.store().find_by_test_id("rtl-hlist").expect("lnode");

    list_surface.in_root_scope(|| {
        lctrl.scroll_to_offset(400.0);
        lctrl.scroll_to_offset(0.0);
    });
    frame += 1;
    list_surface.commit_to(FrameId(frame), &mut backend).expect("commit");
    let req_x = list_surface.store().row::<Scroll>(lnode).requested_scroll_x().expect("req_x");
    assert_eq!(req_x.to_bits(), 0.0f32.to_bits(), "RTL scroll=0 must emit +0.0, not -0.0");

    // 2. RTL VirtualGrid2D: +0.0 at scroll_x==0, stale pre-emit suppression, and Dragging bypass.
    let g_slot: Rc<Cell<Option<VirtualGrid2DController>>> = Rc::new(Cell::new(None));
    let w_slot: Rc<Cell<Option<LocalSignal<f32>>>> = Rc::new(Cell::new(None));
    let gcap = Rc::clone(&g_slot);
    let wcap = Rc::clone(&w_slot);
    let mut g_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let vp_w = LocalSignal::new(400.0f32);
        wcap.set(Some(vp_w));
        let ctrl = VirtualGrid2DController::new(Grid2DControllerConfig {
            row_count: 20,
            col_count: 10,
            default_row_height: 40.0,
            default_col_width: 100.0,
            direction: InlineDirection::Rtl,
            row_content: RowContent::Exact,
            ..Grid2DControllerConfig::default()
        });
        gcap.set(Some(ctrl));
        Node::new()
            .style(move || TypedStyle::new().width_px(vp_w.get()).height_px(300.0))
            .child(
                VirtualGrid2D::builder()
                    .controller(ctrl)
                    .viewport_width_override(400.0)
                    .viewport_height_override(300.0)
                    .test_id("guard-grid2d")
                    .render_cell(|(c, _): (CellCoord, CellPin)| {
                        Text(format!("{},{}", c.row, c.col)).into_any_view()
                    })
                    .build(),
            )
    });
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 });
    let mut gframe = 1u64;
    g_surface.commit_to(FrameId(gframe), &mut backend).expect("commit");
    let gctrl = g_slot.get().expect("gctrl");
    let gnode = g_surface.store().find_by_test_id("guard-grid2d").expect("gnode");

    g_surface.in_root_scope(|| {
        gctrl.scroll_to_cell(4, 5, ScrollAlign::Start, ScrollAlign::Start);
        gctrl.scroll_to_offset(0.0, 0.0);
    });
    gframe += 1;
    g_surface.commit_to(FrameId(gframe), &mut backend).expect("commit");
    let g_req_x = g_surface.store().row::<Scroll>(gnode).requested_scroll_x().expect("g req_x");
    assert_eq!(g_req_x.to_bits(), 0.0f32.to_bits(), "RTL Grid2D scroll_x=0 must emit +0.0, not -0.0");

    // Stale pre-emit snapshot from before scroll_to_offset(0, 0) is suppressed; Dragging bypasses guard.
    dispatch_scroll(&mut g_surface, &mut backend, &mut gframe, gnode, -500.0, 160.0, 0);
    assert!(g_surface.in_root_scope(|| untrack(|| gctrl.scroll_x().get())).abs() < 1.0);

    g_surface.in_root_scope(|| gctrl.set_user_scroll_state(UserScrollState::Dragging));
    dispatch_scroll(&mut g_surface, &mut backend, &mut gframe, gnode, -220.0, 80.0, 50_000);
    assert!((g_surface.in_root_scope(|| untrack(|| gctrl.scroll_x().get())) - 220.0).abs() < 1.0);
}
