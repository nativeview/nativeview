//! Integration, camera-math exactness, frustum culling, compositor-transform, Web SSR,
//! and zero-allocation tests for [`CanvasCamera`], [`InfiniteCanvasHandle`], and [`InfiniteCanvas`].

use std::cell::RefCell;
use std::hint::black_box;
use std::rc::Rc;
use std::sync::Mutex;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, SurfaceId, TimestampUs,
    NV_POINTER_TYPE_MOUSE,
};
use nativeview_backend_web::WebBackend;
use nativeview_store::NodeId;
use nativeview_tables::tables::{TextContent, Transform};
use nativeview_tables::TestIdExt;
use nativeview_test_support::count_allocs;
use nativeview_ui::prelude::*;
use nativeview_view::{view, AnyView, Node, ReactiveSurface, Text};

static CANVAS_ALLOC_LOCK: Mutex<()> = Mutex::new(());

fn approx(a: f32, b: f32, eps: f32) -> bool {
    (a - b).abs() <= eps
}

#[test]
fn canvas_camera_world_screen_zoom_at_cursor_fit_bounds_and_minimap() {
    let mut cam = CanvasCamera::new(800.0, 600.0)
        .with_pan(120.0, -40.0)
        .with_zoom(1.5)
        .with_zoom_limits(0.1, 16.0);

    // Exact roundtrip world <-> screen across arbitrary coordinates.
    for &(wx, wy) in &[(0.0, 0.0), (150.25, -80.5), (-999.0, 420.75)] {
        let wp = CanvasPoint::new(wx, wy);
        let sp = cam.world_to_screen(wp);
        let back = cam.screen_to_world(sp);
        assert!(approx(back.x, wx, 1e-3), "x mismatch: {back:?} vs {wp:?}");
        assert!(approx(back.y, wy, 1e-3), "y mismatch: {back:?} vs {wp:?}");
    }

    // Zoom-around-focal-point keeps the world point under cursor pinned to exact screen pixel!
    let cursor = CanvasPoint::new(517.0, 283.0);
    let pinned_world_before = cam.screen_to_world(cursor);
    assert!(cam.zoom_at(cursor.x, cursor.y, 2.3));
    let pinned_screen_after = cam.world_to_screen(pinned_world_before);
    assert!(
        approx(pinned_screen_after.x, cursor.x, 1e-3)
            && approx(pinned_screen_after.y, cursor.y, 1e-3),
        "world point drifted after zoom_at: before={cursor:?}, after={pinned_screen_after:?}"
    );

    // Zoom-out around a different cursor position also stays exact.
    let cursor2 = CanvasPoint::new(90.0, 490.0);
    let pinned2 = cam.screen_to_world(cursor2);
    assert!(cam.zoom_at(cursor2.x, cursor2.y, 0.25));
    let screen2 = cam.world_to_screen(pinned2);
    assert!(
        approx(screen2.x, cursor2.x, 1e-3) && approx(screen2.y, cursor2.y, 1e-3),
        "world point drifted on zoom out: {screen2:?} vs {cursor2:?}"
    );

    // Zoom clamps cleanly to [min_zoom, max_zoom] and rejects NaN / non-positive factors.
    assert!(!cam.zoom_at(100.0, 100.0, 0.0));
    assert!(!cam.zoom_at(100.0, 100.0, -2.0));
    assert!(!cam.zoom_at(100.0, 100.0, f32::NAN));
    assert!(cam.set_zoom_at(400.0, 300.0, 999.0));
    assert!(approx(cam.zoom, 16.0, 1e-5));
    assert!(cam.set_zoom_at(400.0, 300.0, 0.001));
    assert!(approx(cam.zoom, 0.1, 1e-5));

    // fit_bounds centers and fits a world rect with padding.
    let target = CanvasRect::new(200.0, 100.0, 1_520.0, 760.0);
    assert!(cam.fit_bounds(target, 20.0));
    // Available viewport = 760 x 560 -> scale = min(760/1520, 560/760) = 0.5
    assert!(approx(cam.zoom, 0.5, 1e-4), "expected zoom 0.5, got {}", cam.zoom);
    let center_screen = cam.world_to_screen(target.center());
    assert!(approx(center_screen.x, 400.0, 1e-3));
    assert!(approx(center_screen.y, 300.0, 1e-3));

    // Minimap normalized viewport rect relative to world bounds.
    let mut mini_cam = CanvasCamera::new(400.0, 200.0).with_pan(-200.0, -100.0);
    let world = CanvasRect::new(0.0, 0.0, 1_000.0, 1_000.0);
    // Visible world is [200..600] x [100..300] -> normalized [0.2..0.6] x [0.1..0.3].
    let mm = mini_cam.minimap_viewport(world);
    assert!(approx(mm.x, 0.2, 1e-5));
    assert!(approx(mm.y, 0.1, 1e-5));
    assert!(approx(mm.width, 0.4, 1e-5));
    assert!(approx(mm.height, 0.2, 1e-5));

    // Reset returns pan to (0, 0) and zoom to 1.0.
    assert!(mini_cam.reset());
    assert_eq!(mini_cam.pan_x, 0.0);
    assert_eq!(mini_cam.pan_y, 0.0);
    assert_eq!(mini_cam.zoom, 1.0);
}

#[test]
fn canvas_camera_frustum_culling_and_zero_allocation_guard() {
    let _guard = CANVAS_ALLOC_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    // Positive control: prove CountingAlloc genuinely counts allocations on this thread.
    let (_, probe) = count_allocs(|| {
        let boxed = black_box(Box::new(123_u64));
        black_box(*boxed)
    });
    assert!(probe >= 1, "positive control must record >= 1 alloc");

    // 10,000 world items on a 100 x 100 grid (each 80x80 spaced every 200 world units).
    let items: Vec<CanvasItem<u32>> = (0..10_000u32)
        .map(|i| {
            let gx = (i % 100) as f32 * 200.0;
            let gy = (i / 100) as f32 * 200.0;
            CanvasItem::new(i, CanvasRect::new(gx, gy, 80.0, 80.0))
        })
        .collect();

    let mut cam = CanvasCamera::new(800.0, 600.0);
    let mut visible = Vec::with_capacity(items.len());

    // Initial check: visible world [0..800] x [0..600] with margin 0 covers columns 0..=4 (5) x rows 0..=3 (4) = 20 items.
    cam.cull_visible_indices(&items, 0.0, &mut visible);
    assert_eq!(visible.len(), 20, "expected 20 visible items, got {}", visible.len());
    assert!(cam.is_rect_visible(items[0].bounds, 0.0));
    assert!(!cam.is_rect_visible(items[9_999].bounds, 0.0));

    // 1,000 pan + zoom + cull + minimap cycles with strictly ZERO heap allocations!
    let world_bounds = CanvasRect::new(0.0, 0.0, 20_000.0, 20_000.0);
    let (checksum, allocs) = count_allocs(|| {
        let mut sum = 0usize;
        for step in 0..1_000u32 {
            let dx = if step % 2 == 0 { -17.5 } else { 9.25 };
            let dy = if step % 3 == 0 { -11.0 } else { 6.5 };
            let _ = cam.pan_by(black_box(dx), black_box(dy));
            let factor = if step % 4 == 0 { 1.02 } else { 0.99 };
            let _ = cam.zoom_at(black_box(320.0), black_box(240.0), black_box(factor));
            cam.cull_visible_indices(&items, 32.0, &mut visible);
            let mm = cam.minimap_viewport(world_bounds);
            let _ = black_box(cam.transform());
            sum = sum.wrapping_add(visible.len()).wrapping_add((mm.width * 100.0) as usize);
        }
        sum
    });

    assert!(checksum > 0);
    assert_eq!(
        allocs, 0,
        "1,000 pan/zoom/cull/minimap cycles allocated {allocs} times (expected 0)"
    );
}

#[test]
fn infinite_canvas_component_culls_items_applies_compositor_transform_and_handles_input() {
    // 2,500 items spread across 50x50 world grid (250 px spacing, 100x100 boxes).
    let all_items: Vec<CanvasItem<u32>> = (0..2_500u32)
        .map(|i| {
            let x = (i % 50) as f32 * 250.0;
            let y = (i / 50) as f32 * 250.0;
            CanvasItem::new(i, CanvasRect::new(x, y, 100.0, 100.0))
        })
        .collect();

    let handle_slot: Rc<RefCell<Option<InfiniteCanvasHandle>>> = Rc::new(RefCell::new(None));
    let slot_clone = Rc::clone(&handle_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        let ctrl = use_infinite_canvas(CanvasCamera::new(600.0, 400.0));
        *slot_clone.borrow_mut() = Some(ctrl);
        view! {
            InfiniteCanvas(
                test_id: "board",
                controller: ctrl,
                viewport_width: 600.0,
                viewport_height: 400.0,
                cull_margin: 0.0,
                items: all_items,
                render_item: move |item: CanvasItem<u32>| {
                    AnyView::new(
                        Node::new()
                            .test_id(format!("item-{}", item.key))
                            .child(Text(format!("Node #{}", item.key))),
                    )
                },
            )
        }
    });

    let _ = surface.reconcile(FrameId(1));

    // Only items overlapping [0..600] x [0..400] should be mounted: cols 0..=2 (3) x rows 0..=1 (2) = 6 items!
    let world_node = surface.store().find_by_test_id("board-world").expect("world layer");
    let mounted_count = surface.store().children(world_node).len();
    assert_eq!(
        mounted_count, 6,
        "expected exactly 6 culled items mounted out of 2,500, got {mounted_count}"
    );
    assert!(surface.store().find_by_test_id("item-0").is_some());
    assert!(surface.store().find_by_test_id("item-2499").is_none());

    // Verify compositor Transform2D on world layer starts at identity with origin (0, 0).
    let tf1 = surface
        .store()
        .try_row::<Transform>(world_node)
        .expect("world layer transform");
    assert_eq!(tf1.translate_x(), 0.0);
    assert_eq!(tf1.translate_y(), 0.0);
    assert_eq!(tf1.scale_x(), 1.0);
    assert_eq!(tf1.origin_x(), 0.0);
    assert_eq!(tf1.origin_y(), 0.0);

    // Web SSR renders region landmark & visible items without off-screen items.
    let ssr = WebBackend::new().render_html(surface.store());
    assert!(ssr.contains("role=\"region\""), "missing region landmark in SSR");
    assert!(ssr.contains("Node #0"), "missing visible item #0 in SSR");
    assert!(!ssr.contains("Node #2499"), "offscreen item #2499 must be culled from SSR");

    // Pointer-captured drag pan updates world layer Transform2D and camera pan.
    let board_node = surface.store().find_by_test_id("board").expect("board node");
    let mut pan_ev = EventBatchBuf::new();
    pan_ev.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY, ..nativeview_abi::PointerEventInput::at(SurfaceId::new(1, 0), board_node, TimestampUs(1_000), InteractionEvent::PointerDown, 100.0, 100.0) });
    pan_ev.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::CAPTURE, ..nativeview_abi::PointerEventInput::at(SurfaceId::new(1, 0), board_node, TimestampUs(16_000), InteractionEvent::PointerMove, 220.0, 150.0) });
    pan_ev.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 1, buttons: 0, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY, ..nativeview_abi::PointerEventInput::at(SurfaceId::new(1, 0), board_node, TimestampUs(32_000), InteractionEvent::PointerUp, 220.0, 150.0) });
    surface.dispatch_events(pan_ev.as_validated());
    let _ = surface.reconcile(FrameId(2));

    let ctrl = handle_slot.borrow().expect("handle");
    let cam_after_pan = surface.runtime().run(|| ctrl.camera_untracked());
    assert!(approx(cam_after_pan.pan_x, 120.0, 1e-3));
    assert!(approx(cam_after_pan.pan_y, 50.0, 1e-3));

    let tf2 = surface
        .store()
        .try_row::<Transform>(world_node)
        .expect("world layer transform");
    assert!(approx(tf2.translate_x(), 120.0, 1e-3));
    assert!(approx(tf2.translate_y(), 50.0, 1e-3));

    // Hover at (300, 200) then Wheel zoom in -> world point at (300, 200) stays pinned!
    let pinned_before = cam_after_pan.screen_to_world(CanvasPoint::new(300.0, 200.0));
    let mut wheel_ev = EventBatchBuf::new();
    wheel_ev.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 1, buttons: 0, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY, ..nativeview_abi::PointerEventInput::at(SurfaceId::new(1, 0), board_node, TimestampUs(40_000), InteractionEvent::PointerMove, 300.0, 200.0) });
    wheel_ev.push_wheel(
        SurfaceId::new(1, 0),
        board_node,
        TimestampUs(45_000),
        0.0,
        -120.0,
        EventFlags::EMPTY,
    );
    surface.dispatch_events(wheel_ev.as_validated());
    let _ = surface.reconcile(FrameId(3));

    let cam_after_wheel = surface.runtime().run(|| ctrl.camera_untracked());
    assert!(cam_after_wheel.zoom > 1.2, "wheel up must zoom in, got {}", cam_after_wheel.zoom);
    let pinned_after_screen = cam_after_wheel.world_to_screen(pinned_before);
    assert!(
        approx(pinned_after_screen.x, 300.0, 1e-2) && approx(pinned_after_screen.y, 200.0, 1e-2),
        "wheel zoom drifted cursor focal point: {pinned_after_screen:?}"
    );

    // Keyboard '0' resets camera back to (0, 0) @ 1.0x, and '+' zooms in.
    let mut key_ev = EventBatchBuf::new();
    key_ev.push_key(InteractionEvent::KeyDown, nativeview_abi::KeyEventInput { surface: SurfaceId::new(1, 0), node: board_node, timestamp: TimestampUs(50_000), key: "0", code: "Digit0", flags: EventFlags::EMPTY, key_code: 0 });
    surface.dispatch_events(key_ev.as_validated());
    let _ = surface.reconcile(FrameId(4));

    let cam_reset = surface.runtime().run(|| ctrl.camera_untracked());
    assert_eq!(cam_reset.pan_x, 0.0);
    assert_eq!(cam_reset.pan_y, 0.0);
    assert_eq!(cam_reset.zoom, 1.0);

    // Pan far into world (2500, 2500) via handle -> culls item-0 and mounts deep items!
    surface.runtime().run(|| {
        ctrl.pan_by(-2_500.0, -2_500.0);
    });
    let _ = surface.reconcile(FrameId(5));
    assert!(surface.store().find_by_test_id("item-0").is_none());
    // Item at (10*250, 10*250) = (2500, 2500) -> key = 10*50 + 10 = 510
    assert!(surface.store().find_by_test_id("item-510").is_some());
    assert!(surface.store().children(world_node).len() <= 12);

    // Verify no spurious text nodes leaked from culled items.
    let mut text_nodes = 0usize;
    for (idx, row) in surface.store().node_rows().iter().enumerate().skip(1) {
        if !row.is_live() {
            continue;
        }
        let id = NodeId::new(idx as u32, row.generation);
        if surface.store().try_row::<TextContent>(id).is_some() {
            text_nodes += 1;
        }
    }
    assert!(text_nodes <= 12, "expected O(visible) text nodes, got {text_nodes}");
}

#[test]
fn canvas_camera_sanitizes_nan_inf_zero_zoom_and_inverted_bounds() {
    // Public fields mutated to NaN / inverted min_zoom > max_zoom / zero zoom must NEVER panic.
    let mut cam = CanvasCamera::new(800.0, 600.0);
    cam.min_zoom = 10.0;
    cam.max_zoom = 2.0; // inverted!
    let (lo, hi) = cam.zoom_bounds();
    assert!(lo <= hi && lo.is_finite() && hi.is_finite());
    assert!(cam.set_zoom_at(400.0, 300.0, 5.0));
    assert!(cam.zoom.is_finite() && cam.pan_x.is_finite() && cam.pan_y.is_finite());

    cam.min_zoom = f32::NAN;
    cam.max_zoom = f32::INFINITY;
    cam.zoom = 0.0; // zero zoom must not divide by zero!
    assert!(cam.set_zoom_at(400.0, 300.0, 2.0));
    assert!(cam.zoom.is_finite() && cam.pan_x.is_finite() && cam.pan_y.is_finite());

    // Huge and tiny positive zoom_at factors clamp cleanly in f64 instead of overflowing/underflowing.
    let mut c2 = CanvasCamera::new(800.0, 600.0).with_zoom_limits(0.1, 16.0);
    assert!(c2.zoom_at(400.0, 300.0, 1e38));
    assert!(approx(c2.zoom, 16.0, 1e-4), "huge factor must clamp to max_zoom, got {}", c2.zoom);
    assert!(c2.zoom_at(400.0, 300.0, 1e-38));
    assert!(approx(c2.zoom, 0.1, 1e-4), "tiny positive factor must clamp to min_zoom, got {}", c2.zoom);

    // Reject non-finite pan_by / set_zoom_at / fit_bounds overflow.
    let mut c3 = CanvasCamera::new(800.0, 600.0);
    c3.pan_x = f32::MAX;
    assert!(!c3.pan_by(f32::MAX, 0.0));
    assert_eq!(c3.pan_x, f32::MAX);

    let mut c4 = CanvasCamera::new(800.0, 600.0);
    assert!(!c4.fit_bounds(CanvasRect { x: f32::NAN, y: 0.0, width: 100.0, height: 100.0 }, 0.0));
    assert!(!c4.fit_bounds(CanvasRect { x: 0.0, y: 0.0, width: f32::INFINITY, height: 100.0 }, 0.0));
    assert!(!c4.fit_bounds(CanvasRect { x: 1e38, y: 0.0, width: 10.0, height: 10.0 }, 0.0));

    // CanvasRect::is_empty, expanded, and frustum culling reject NaN/Inf rects cleanly.
    let bad = CanvasRect { x: f32::NAN, y: 0.0, width: 100.0, height: 100.0 };
    assert!(bad.is_empty());
    let bad_inf = CanvasRect { x: 0.0, y: 0.0, width: f32::INFINITY, height: 10.0 };
    assert!(bad_inf.is_empty());
    let mut out = Vec::new();
    let rects = [CanvasRect::new(10.0, 10.0, 50.0, 50.0), bad, bad_inf];
    c4.cull_visible_indices(&rects, 10.0, &mut out);
    assert_eq!(out, vec![0]);

    // Alt+ArrowLeft and Cmd/Ctrl+ArrowLeft must be ignored; plain ArrowLeft and Ctrl+0 work.
    let mut kc = CanvasCamera::new(800.0, 600.0);
    assert_eq!(kc.handle_key("ArrowLeft", false, false, true), CanvasKeyAction::None);
    assert_eq!(kc.handle_key("ArrowLeft", false, true, false), CanvasKeyAction::None);
    assert_eq!(kc.handle_key("+", false, false, true), CanvasKeyAction::None);
    assert_eq!(kc.handle_key("ArrowLeft", false, false, false), CanvasKeyAction::Panned);
    assert_eq!(kc.handle_key("0", false, true, false), CanvasKeyAction::Reset);
}

#[test]
fn infinite_canvas_handles_offset_focal_point_pan_end_cancel_pinch_and_controller_preservation() {
    let items = vec![
        CanvasItem::new(1u32, CanvasRect::new(0.0, 0.0, 100.0, 100.0)),
        CanvasItem::new(1u32, CanvasRect::new(50.0, 50.0, 100.0, 100.0)), // duplicate key!
        CanvasItem::new(2u32, CanvasRect::new(200.0, 100.0, 100.0, 100.0)),
    ];
    let camera_events: Rc<RefCell<Vec<CanvasCamera>>> = Rc::new(RefCell::new(Vec::new()));
    let camera_events_cb = Rc::clone(&camera_events);
    let handle_slot: Rc<RefCell<Option<InfiniteCanvasHandle>>> = Rc::new(RefCell::new(None));
    let slot_clone = Rc::clone(&handle_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::new(1, 0), move || {
        // External controller has a custom 1000x700 viewport; omitting viewport_width/height
        // props MUST NOT overwrite it with 800x600!
        let ctrl = use_infinite_canvas(CanvasCamera::new(1000.0, 700.0));
        *slot_clone.borrow_mut() = Some(ctrl);
        view! {
            InfiniteCanvas(
                test_id: "board2",
                controller: ctrl,
                wheel_behavior: CanvasWheelBehavior::PanAndPinchZoom,
                on_camera_change: move |cam: CanvasCamera| {
                    camera_events_cb.borrow_mut().push(cam);
                },
                items: items,
                render_item: move |item: CanvasItem<u32>| {
                    AnyView::new(Node::new().test_id(format!("dup-item-{}", item.key)))
                },
            )
        }
    });

    let _ = surface.reconcile(FrameId(1));
    let ctrl = handle_slot.borrow().expect("handle");
    let init_cam = surface.runtime().run(|| ctrl.camera_untracked());
    assert_eq!(init_cam.viewport_width, 1000.0);
    assert_eq!(init_cam.viewport_height, 700.0);

    // Duplicate key `1` must be deduplicated -> only 2 children mounted (keys 1 and 2).
    let world_node = surface.store().find_by_test_id("board2-world").expect("world");
    assert_eq!(surface.store().children(world_node).len(), 2);

    // A11y valuetext & hint present in SSR.
    let ssr = WebBackend::new().render_html(surface.store());
    assert!(ssr.contains("aria-valuetext=\"Zoom 100%, position (0, 0)\""), "missing aria-valuetext in SSR: {ssr}");

    let board = surface.store().find_by_test_id("board2").expect("board2");

    // Offset canvas origin to (120, 80) with size (600, 400) via Layout event.
    let mut layout_ev = EventBatchBuf::new();
    layout_ev.push_layout(nativeview_abi::LayoutEventInput { surface: SurfaceId::new(1, 0), node: board, timestamp: TimestampUs(100), x: 120.0, y: 80.0, width: 600.0, height: 400.0 });
    surface.dispatch_events(layout_ev.as_validated());
    let _ = surface.reconcile(FrameId(2));

    // PanAndPinchZoom: plain wheel pans without zooming; Ctrl+wheel zooms around offset-adjusted focal point!
    let mut wheel_pan = EventBatchBuf::new();
    wheel_pan.push_wheel(SurfaceId::new(1, 0), board, TimestampUs(200), 30.0, 20.0, EventFlags::EMPTY);
    surface.dispatch_events(wheel_pan.as_validated());
    let _ = surface.reconcile(FrameId(3));

    let cam_after_wpan = surface.runtime().run(|| ctrl.camera_untracked());
    assert!(approx(cam_after_wpan.pan_x, -30.0, 1e-3));
    assert!(approx(cam_after_wpan.pan_y, -20.0, 1e-3));
    assert!(approx(cam_after_wpan.zoom, 1.0, 1e-5));
    assert_eq!(camera_events.borrow().len(), 1);

    // Hover at surface (420, 280) -> viewport-local (300, 200) given origin (120, 80), then Ctrl+Wheel zoom!
    let expected_focal = CanvasPoint::new(300.0, 200.0);
    let pinned_world = cam_after_wpan.screen_to_world(expected_focal);
    let mut pinch_ev = EventBatchBuf::new();
    pinch_ev.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 1, buttons: 0, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY, ..nativeview_abi::PointerEventInput::at(SurfaceId::new(1, 0), board, TimestampUs(300), InteractionEvent::PointerMove, 420.0, 280.0) });
    pinch_ev.push_wheel(
        SurfaceId::new(1, 0), board, TimestampUs(310),
        0.0, -160.0, EventFlags::MOD_CTRL,
    );
    surface.dispatch_events(pinch_ev.as_validated());
    let _ = surface.reconcile(FrameId(4));

    let cam_after_pinch = surface.runtime().run(|| ctrl.camera_untracked());
    assert!(cam_after_pinch.zoom > 1.3, "Ctrl+wheel must zoom in, got {}", cam_after_pinch.zoom);
    let pinned_screen = cam_after_pinch.world_to_screen(pinned_world);
    assert!(
        approx(pinned_screen.x, expected_focal.x, 1e-2)
            && approx(pinned_screen.y, expected_focal.y, 1e-2),
        "offset canvas focal point drifted: expected {expected_focal:?}, got {pinned_screen:?}"
    );
    assert_eq!(camera_events.borrow().len(), 2);

    // PanPhase::End applies final (dx, dy) delta on PointerUp directly (without an intermediate PointerMove).
    let before_end = cam_after_pinch;
    let mut end_pan = EventBatchBuf::new();
    end_pan.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY, ..nativeview_abi::PointerEventInput::at(SurfaceId::new(1, 0), board, TimestampUs(400), InteractionEvent::PointerDown, 200.0, 200.0) });
    end_pan.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 1, buttons: 0, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY, ..nativeview_abi::PointerEventInput::at(SurfaceId::new(1, 0), board, TimestampUs(420), InteractionEvent::PointerUp, 245.0, 230.0) });
    surface.dispatch_events(end_pan.as_validated());
    let _ = surface.reconcile(FrameId(5));

    let after_end = surface.runtime().run(|| ctrl.camera_untracked());
    assert!(approx(after_end.pan_x - before_end.pan_x, 45.0, 1e-3));
    assert!(approx(after_end.pan_y - before_end.pan_y, 30.0, 1e-3));
    assert!(!surface.runtime().run(|| ctrl.is_panning()));

    // PanPhase::Cancel clears is_panning cleanly without moving camera.
    let mut cancel_pan = EventBatchBuf::new();
    cancel_pan.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 2, buttons: 1, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY, ..nativeview_abi::PointerEventInput::at(SurfaceId::new(1, 0), board, TimestampUs(500), InteractionEvent::PointerDown, 200.0, 200.0) });
    surface.dispatch_events(cancel_pan.as_validated());
    assert!(surface.runtime().run(|| ctrl.is_panning()));

    let mut cancel_ev = EventBatchBuf::new();
    cancel_ev.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 2, buttons: 0, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY, ..nativeview_abi::PointerEventInput::at(SurfaceId::new(1, 0), board, TimestampUs(510), InteractionEvent::PointerCancel, 250.0, 250.0) });
    surface.dispatch_events(cancel_ev.as_validated());
    assert!(!surface.runtime().run(|| ctrl.is_panning()));
    let after_cancel = surface.runtime().run(|| ctrl.camera_untracked());
    assert_eq!(after_cancel, after_end);

    // Alt+ArrowLeft is ignored by InfiniteCanvas (does not pan or emit camera change).
    let events_before_alt = camera_events.borrow().len();
    let mut alt_ev = EventBatchBuf::new();
    alt_ev.push_key(InteractionEvent::KeyDown, nativeview_abi::KeyEventInput { surface: SurfaceId::new(1, 0), node: board, timestamp: TimestampUs(600), key: "ArrowLeft", code: "ArrowLeft", flags: EventFlags::MOD_ALT, key_code: 0 });
    surface.dispatch_events(alt_ev.as_validated());
    assert_eq!(camera_events.borrow().len(), events_before_alt);
    assert_eq!(surface.runtime().run(|| ctrl.camera_untracked()), after_cancel);
}
