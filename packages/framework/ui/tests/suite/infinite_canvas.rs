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
    pan_ev.push_pointer_ex(
        SurfaceId::new(1, 0),
        board_node,
        TimestampUs(1_000),
        InteractionEvent::PointerDown,
        100.0,
        100.0,
        1,
        1,
        NV_POINTER_TYPE_MOUSE,
        EventFlags::EMPTY,
    );
    pan_ev.push_pointer_ex(
        SurfaceId::new(1, 0),
        board_node,
        TimestampUs(16_000),
        InteractionEvent::PointerMove,
        220.0,
        150.0,
        1,
        1,
        NV_POINTER_TYPE_MOUSE,
        EventFlags::CAPTURE,
    );
    pan_ev.push_pointer_ex(
        SurfaceId::new(1, 0),
        board_node,
        TimestampUs(32_000),
        InteractionEvent::PointerUp,
        220.0,
        150.0,
        1,
        0,
        NV_POINTER_TYPE_MOUSE,
        EventFlags::EMPTY,
    );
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
    wheel_ev.push_pointer_ex(
        SurfaceId::new(1, 0),
        board_node,
        TimestampUs(40_000),
        InteractionEvent::PointerMove,
        300.0,
        200.0,
        1,
        0,
        NV_POINTER_TYPE_MOUSE,
        EventFlags::EMPTY,
    );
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
    key_ev.push_key(
        SurfaceId::new(1, 0),
        board_node,
        TimestampUs(50_000),
        InteractionEvent::KeyDown,
        "0",
        "Digit0",
        EventFlags::EMPTY,
        0,
    );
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
