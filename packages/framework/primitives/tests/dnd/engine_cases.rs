//! Pure engine unit, collision, RTL, nested auto-scroll, hover-expand, keyboard slot/grid,
//! multi-pointer, fast-drop, velocity handoff, custom pluggable detector/announcements, and
//! `CountingAlloc` zero-allocation tests.

use nativeview_abi::{Key64, NodeId, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_PEN, NV_POINTER_TYPE_TOUCH};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_gestures::NodeGestures;
use nativeview_primitives::dnd::{
    compute_auto_scroll_velocity, compute_nested_auto_scroll, detect_collision, dnd_gesture_spec,
    parse_dnd_key, reorder_vec, resolve_drop_position, resolve_insertion_index, transfer_item,
    AutoScrollConfig, CollisionAlgorithm, CollisionDetector, CollisionHit, CollisionTarget,
    ContainerDescriptor, DndAnnouncementKind, DndAnnouncements, DndAxis, DndContainerId, DndEvent,
    DndItemId, DndKeyCommand, DndPoint, DndRect, DragDropConfig, DragDropEngine, DragInputMode,
    DropAnimationKind, DropPosition, DropZoneConfig, HoverExpandState, ItemDescriptor,
    PointerActivationConfig, ScrollContainerState, ScrollStep,
};
use nativeview_test_support::measure_allocs;

fn zero_scroll_steps<const N: usize>() -> [ScrollStep; N] {
    [ScrollStep {
        container_id: DndContainerId::NULL,
        node_id: NodeId::NULL,
        next_scroll_x: 0.0,
        next_scroll_y: 0.0,
        dx: 0.0,
        dy: 0.0,
    }; N]
}

fn setup_kanban_engine(config: DragDropConfig) -> DragDropEngine {
    let mut engine = DragDropEngine::new(config);
    let todo = DndContainerId::of("todo");
    let doing = DndContainerId::of("doing");
    let done = DndContainerId::of("done");

    let mut c_todo = ContainerDescriptor::new(todo, "To Do");
    c_todo.rect = DndRect::new(0.0, 0.0, 240.0, 400.0);
    c_todo.scroll = Some(ScrollContainerState {
        container_id: todo,
        node_id: NodeId::NULL,
        viewport_rect: c_todo.rect,
        scroll_x: 0.0,
        scroll_y: 0.0,
        content_width: 240.0,
        content_height: 1200.0,
        allow_x: false,
        allow_y: true,
        rtl: false,
        nesting_depth: 1,
        header: 0.0,
    });
    engine.register_container(c_todo);

    let mut c_doing = ContainerDescriptor::new(doing, "In Progress");
    c_doing.rect = DndRect::new(260.0, 0.0, 240.0, 400.0);
    c_doing.collapsible = true;
    engine.register_container(c_doing);

    let mut c_done = ContainerDescriptor::new(done, "Done");
    c_done.rect = DndRect::new(520.0, 0.0, 240.0, 400.0);
    engine.register_container(c_done);

    let mut a = ItemDescriptor::new(DndItemId::of("card-a"), todo, 0, "Design API");
    a.rect = DndRect::new(10.0, 10.0, 220.0, 60.0);
    engine.register_item(a);

    let mut b = ItemDescriptor::new(DndItemId::of("card-b"), todo, 1, "Write tests");
    b.rect = DndRect::new(10.0, 80.0, 220.0, 60.0);
    engine.register_item(b);

    let mut c = ItemDescriptor::new(DndItemId::of("card-c"), doing, 0, "Ship feature");
    c.rect = DndRect::new(270.0, 10.0, 220.0, 60.0);
    c.zone = DropZoneConfig::NESTED;
    engine.register_item(c);

    engine
}

#[test]
fn pointer_activation_multi_pointer_and_fast_single_move_drop() {
    let mut engine = setup_kanban_engine(
        DragDropConfig::new()
            .activation(PointerActivationConfig::new().distance_px(5.0).pen_distance_px(8.0)),
    );
    let card_a = DndItemId::of("card-a");
    let card_b = DndItemId::of("card-b");
    let doing = DndContainerId::of("doing");

    // 1. Mouse jitter < 5px stays a click; foreign pointer down/up is ignored.
    assert!(engine
        .pointer_down(card_a, 1, NV_POINTER_TYPE_MOUSE, DndPoint::new(50.0, 30.0), 100)
        .is_none());
    // Second finger on card_b must NOT clobber pointer 1's pending item.
    assert!(engine
        .pointer_down(card_b, 99, NV_POINTER_TYPE_TOUCH, DndPoint::new(50.0, 100.0), 105)
        .is_none());
    assert!(engine
        .pointer_up(99, DndPoint::new(50.0, 100.0), 110)
        .is_none());
    assert!(engine
        .pointer_move(1, DndPoint::new(53.0, 32.0), 116)
        .is_none());
    assert!(!engine.is_dragging());
    assert!(engine
        .pointer_up(1, DndPoint::new(53.0, 32.0), 130)
        .is_none());
    assert!(!engine.should_suppress_click(140));

    // 2. Fast single-move drop directly onto card-c in `doing` resolves immediately!
    assert!(engine
        .pointer_down(card_a, 2, NV_POINTER_TYPE_MOUSE, DndPoint::new(50.0, 30.0), 200)
        .is_none());
    let start = engine.pointer_move(2, DndPoint::new(320.0, 20.0), 216);
    assert!(matches!(start, Some(DndEvent::DragStart { .. })));
    let end = engine.pointer_up(2, DndPoint::new(320.0, 20.0), 232);
    assert!(matches!(
        end,
        Some(DndEvent::DragEnd { to_container, .. }) if to_container == doing
    ));
    assert!(engine.should_suppress_click(260));

    // 3. Touch drift > 8px yields to native scroll; touch hold >= 250ms activates with real origin.
    let mut steps = zero_scroll_steps::<4>();
    engine.pointer_down(card_a, 3, NV_POINTER_TYPE_TOUCH, DndPoint::new(50.0, 30.0), 500);
    engine.pointer_move(3, DndPoint::new(50.0, 44.0), 550);
    assert!(!engine.tick(900, &mut steps).activated);

    engine.pointer_down(card_b, 4, NV_POINTER_TYPE_TOUCH, DndPoint::new(50.0, 100.0), 1000);
    engine.pointer_move(4, DndPoint::new(51.0, 101.0), 1100);
    let mature = engine.tick(1250, &mut steps);
    assert!(mature.activated);
    assert!(matches!(
        mature.drag_start,
        Some(DndEvent::DragStart {
            item,
            from_index: 1,
            mode: DragInputMode::Pointer,
            ..
        }) if item == card_b
    ));

    // 4. Dynamic touch_long_press_ms update rejects premature host gesture activation!
    engine.cancel(1300);
    engine.set_config(
        DragDropConfig::new().activation(PointerActivationConfig::new().touch_long_press_ms(600)),
    );
    engine.pointer_down(card_a, 6, NV_POINTER_TYPE_TOUCH, DndPoint::new(50.0, 30.0), 1310);
    assert!(engine.force_activate_touch_gesture(card_a, DndPoint::new(50.0, 30.0), 1560).is_none());
    assert!(!engine.is_dragging());
    assert!(engine.force_activate_touch_gesture(card_a, DndPoint::new(50.0, 30.0), 1920).is_some());
    assert!(engine.is_dragging());

    // 5. Pen distance threshold honors `pen_distance_px = 8.0` and compiles into GestureSpec.
    engine.cancel(1950);
    engine.set_config(
        DragDropConfig::new()
            .activation(PointerActivationConfig::new().distance_px(5.0).pen_distance_px(8.0)),
    );
    engine.pointer_down(card_a, 5, NV_POINTER_TYPE_PEN, DndPoint::new(50.0, 30.0), 2000);
    assert!(engine.pointer_move(5, DndPoint::new(56.0, 30.0), 2016).is_none());
    assert!(engine.pointer_move(5, DndPoint::new(59.0, 30.0), 2032).is_some());
    assert!(NodeGestures::new()
        .gesture(dnd_gesture_spec(PointerActivationConfig::new().pen_distance_px(8.0)))
        .compile()
        .is_ok());
}

#[test]
fn collision_detectors_pluggable_and_rtl_drop_positions() {
    let c1 = DndContainerId::of("lane-1");
    let t1 = CollisionTarget {
        container: c1,
        item: Some(DndItemId::of("i1")),
        index: 0,
        rect: DndRect::new(0.0, 0.0, 100.0, 100.0),
        seen: DndRect::new(0.0, 0.0, 100.0, 100.0),
        axis: DndAxis::Horizontal,
        rtl: false,
        zone: DropZoneConfig::NESTED,
        order: 1,
    };
    let t2 = CollisionTarget {
        container: c1,
        item: Some(DndItemId::of("i2")),
        index: 1,
        rect: DndRect::new(100.0, 0.0, 100.0, 100.0),
        seen: DndRect::new(100.0, 0.0, 100.0, 100.0),
        axis: DndAxis::Horizontal,
        rtl: true,
        zone: DropZoneConfig::NESTED,
        order: 2,
    };
    let bg = CollisionTarget {
        container: c1,
        item: None,
        index: 0,
        rect: DndRect::new(0.0, 0.0, 200.0, 100.0),
        seen: DndRect::new(0.0, 0.0, 200.0, 100.0),
        axis: DndAxis::Horizontal,
        rtl: false,
        zone: DropZoneConfig::CONTAINER_ONLY,
        order: 0,
    };

    let hit = detect_collision(
        CollisionDetector::PointerWithin,
        DndPoint::new(50.0, 50.0),
        DndRect::new(25.0, 25.0, 50.0, 50.0),
        &[bg, t1, t2],
    )
    .expect("hit");
    assert_eq!(hit.item, Some(DndItemId::of("i1")));
    assert_eq!(hit.position, DropPosition::On);

    // Deterministic midpoint tie-break picks lower registration order (`t1`).
    let tie = detect_collision(
        CollisionDetector::ClosestCenter,
        DndPoint::new(100.0, 50.0),
        DndRect::new(75.0, 25.0, 50.0, 50.0),
        &[t1, t2],
    )
    .expect("tie");
    assert_eq!(tie.item, Some(DndItemId::of("i1")));

    // ClosestCorners & RectIntersection match overlapping `t2`.
    assert_eq!(
        detect_collision(
            CollisionDetector::ClosestCorners,
            DndPoint::new(150.0, 50.0),
            DndRect::new(110.0, 10.0, 80.0, 80.0),
            &[t1, t2]
        )
        .expect("corners")
        .item,
        Some(DndItemId::of("i2"))
    );
    assert_eq!(
        detect_collision(
            CollisionDetector::RectIntersection,
            DndPoint::new(150.0, 50.0),
            DndRect::new(110.0, 10.0, 80.0, 80.0),
            &[t1, t2]
        )
        .expect("intersection")
        .item,
        Some(DndItemId::of("i2"))
    );

    // RTL horizontal zones flip Before/After.
    assert_eq!(
        resolve_drop_position(DndPoint::new(190.0, 50.0), t2.rect, DndAxis::Horizontal, true, DropZoneConfig::NESTED, false),
        DropPosition::Before
    );
    assert_eq!(
        resolve_drop_position(DndPoint::new(110.0, 50.0), t2.rect, DndAxis::Horizontal, true, DropZoneConfig::NESTED, false),
        DropPosition::After
    );

    // Pluggable custom CollisionAlgorithm & DndAnnouncements work on DragDropEngine.
    struct AlwaysLast;
    impl CollisionAlgorithm for AlwaysLast {
        fn detect(&self, _p: DndPoint, _r: DndRect, targets: &[CollisionTarget]) -> Option<CollisionHit> {
            targets.last().map(|t| CollisionHit {
                container: t.container,
                item: t.item,
                index: t.index,
                position: DropPosition::After,
                rect: t.rect,
                score: 0.0,
            })
        }
    }
    struct CustomAnn;
    impl DndAnnouncements for CustomAnn {
        fn format(&self, kind: DndAnnouncementKind<'_>, out: &mut String) {
            if let DndAnnouncementKind::PickedUp { item, .. } = kind {
                out.push_str("CUSTOM:");
                out.push_str(item);
            }
        }
    }
    let mut engine = setup_kanban_engine(DragDropConfig::default());
    engine.set_custom_detector(Some(Box::new(AlwaysLast)));
    engine.set_announcements(Some(Box::new(CustomAnn)));
    engine.pointer_down(DndItemId::of("card-a"), 1, NV_POINTER_TYPE_MOUSE, DndPoint::new(50.0, 30.0), 10);
    engine.pointer_move(1, DndPoint::new(60.0, 30.0), 20);
    assert_eq!(engine.announcement(), "CUSTOM:Design API");
    assert_eq!(engine.active_target().expect("custom hit").item, Some(DndItemId::of("card-c")));
}

#[test]
fn hover_expand_containment_and_auto_scroll_retarget_and_boundary_idle() {
    let mut engine = setup_kanban_engine(DragDropConfig::new().hover_expand_delay_ms(300));
    let card_a = DndItemId::of("card-a");
    let doing = DndContainerId::of("doing");

    // Hover-expand must NOT arm when pointer is outside `doing` (fallback ClosestCenter).
    engine.pointer_down(card_a, 1, NV_POINTER_TYPE_MOUSE, DndPoint::new(50.0, 30.0), 0);
    engine.pointer_move(1, DndPoint::new(250.0, 20.0), 16); // In 240..260 gutter outside `doing`!
    let mut steps = zero_scroll_steps::<4>();
    assert_eq!(engine.tick(500, &mut steps).hover_expand, None);

    // Moving physically inside `doing` arms hover-expand and fires once at +300ms.
    engine.pointer_move(1, DndPoint::new(280.0, 20.0), 600);
    assert_eq!(engine.tick(899, &mut steps).hover_expand, None);
    assert_eq!(engine.tick(900, &mut steps).hover_expand, Some(doing.0));
    assert_eq!(engine.tick(1200, &mut steps).hover_expand, None);

    // Auto-scroll shifts item rects and drops to TickDemand::Idle once clamped at boundary.
    let mut hover = HoverExpandState::new(400);
    hover.update(Some(Key64::of("f")), 0);
    assert_eq!(hover.tick(400), Some(Key64::of("f")));

    let cfg = AutoScrollConfig::new().edge_zone_px(50.0).max_speed_px_per_sec(500.0);
    let rtl_scroller = ScrollContainerState {
        container_id: DndContainerId::of("rtl"),
        node_id: NodeId::NULL,
        viewport_rect: DndRect::new(0.0, 0.0, 300.0, 100.0),
        scroll_x: -100.0,
        scroll_y: 0.0,
        content_width: 900.0,
        content_height: 100.0,
        allow_x: true,
        allow_y: false,
        rtl: true,
        nesting_depth: 0,
        header: 0.0,
    };
    let (v_far, _) = compute_auto_scroll_velocity(DndPoint::new(40.0, 50.0), &rtl_scroller, cfg);
    let (v_near, _) = compute_auto_scroll_velocity(DndPoint::new(5.0, 50.0), &rtl_scroller, cfg);
    assert!(v_far < 0.0 && v_near < v_far);

    // Nested scroll chaining: inner at boundary chains to outer.
    let outer = ScrollContainerState {
        container_id: DndContainerId::of("outer"),
        node_id: NodeId::NULL,
        viewport_rect: DndRect::new(0.0, 0.0, 400.0, 400.0),
        scroll_x: 0.0,
        scroll_y: 0.0,
        content_width: 400.0,
        content_height: 1200.0,
        allow_x: false,
        allow_y: true,
        rtl: false,
        nesting_depth: 0,
        header: 0.0,
    };
    let mut inner = outer;
    inner.container_id = DndContainerId::of("inner");
    inner.nesting_depth = 1;
    inner.scroll_y = inner.max_scroll_y();
    let n = compute_nested_auto_scroll(DndPoint::new(100.0, 390.0), &[outer, inner], cfg, 0.1, &mut steps);
    assert_eq!(n, 1);
    assert_eq!(steps[0].container_id, outer.container_id);

    // At top edge with scroll_y == 0.0 in `todo`, demand must be Idle (no spin loop at boundary!).
    engine.pointer_move(1, DndPoint::new(50.0, 5.0), 1300);
    assert_eq!(engine.next_tick_demand(1300), TickDemand::Idle);
    // At bottom edge with remaining scroll room, demand is NextFrame and tick shifts items.
    engine.pointer_move(1, DndPoint::new(50.0, 390.0), 1316);
    assert_eq!(engine.next_tick_demand(1316), TickDemand::NextFrame);
    let tick_out = engine.tick(1366, &mut steps);
    assert_eq!(tick_out.scroll_count, 1);

    // Nested parent_container scroll translation (> 8 children + partially visible child) &
    // stationary-pointer host scroll retargeting!
    let mut nested = DragDropEngine::new(DragDropConfig::default());
    let outer_id = DndContainerId::of("outer-board");
    let mut oc = ContainerDescriptor::new(outer_id, "Outer");
    oc.rect = DndRect::new(0.0, 0.0, 300.0, 300.0);
    oc.scroll = Some(ScrollContainerState {
        container_id: outer_id,
        node_id: NodeId::NULL,
        viewport_rect: oc.rect,
        scroll_x: 0.0,
        scroll_y: 0.0,
        content_width: 300.0,
        content_height: 2000.0,
        allow_x: false,
        allow_y: true,
        rtl: false,
        nesting_depth: 0,
        header: 0.0,
    });
    nested.register_container(oc);
    for i in 0..10usize {
        let cid = DndContainerId::of(&format!("sub-{i}"));
        let mut sc = ContainerDescriptor::new(cid, format!("Sub {i}"));
        sc.parent_container = Some(outer_id);
        sc.rect = DndRect::new(10.0, i as f32 * 80.0, 280.0, 70.0);
        nested.register_container(sc);
        let mut it = ItemDescriptor::new(DndItemId::of(&format!("n-{i}")), cid, 0, format!("N {i}"));
        it.rect = DndRect::new(20.0, i as f32 * 80.0 + 10.0, 240.0, 50.0);
        nested.register_item(it);
    }
    nested.pointer_down(DndItemId::of("n-0"), 1, NV_POINTER_TYPE_MOUSE, DndPoint::new(50.0, 35.0), 10);
    nested.pointer_move(1, DndPoint::new(50.0, 120.0), 26); // over n-1 (y=90..140)
    assert_eq!(nested.active_target().expect("n-1").item, Some(DndItemId::of("n-1")));
    // Host scrolls outer by +640px: 10th child `n-9` (y=730..780) shifts to y=90..140 under stationary pointer!
    let retarget = nested.update_container_scroll(outer_id, 0.0, 640.0, 300.0, 2000.0);
    assert!(matches!(
        retarget,
        Some(DndEvent::DragOver { hit: Some(h), .. }) if h.item == Some(DndItemId::of("n-9"))
    ));
}

#[test]
fn keyboard_slots_one_card_lane_grid_and_retarget_velocity() {
    let mut engine = setup_kanban_engine(DragDropConfig::default());
    let card_a = DndItemId::of("card-a");
    let todo = DndContainerId::of("todo");
    let doing = DndContainerId::of("doing");
    let done = DndContainerId::of("done");

    // Lift card-a -> move right to 1-card `doing` lane -> slot 0 is Before card-c, ArrowDown moves to After card-c!
    assert!(engine.handle_key(card_a, " ", 100).is_some());
    assert!(engine.announcement().contains("Picked up Design API"));
    let to_doing = engine.handle_key(card_a, "ArrowRight", 120);
    assert!(matches!(
        to_doing,
        Some(DndEvent::DragOver { hit: Some(h), .. }) if h.container == doing && h.position == DropPosition::Before
    ));
    let after_c = engine.handle_key(card_a, "ArrowDown", 140);
    assert!(matches!(
        after_c,
        Some(DndEvent::DragOver { hit: Some(h), .. }) if h.container == doing && h.position == DropPosition::After
    ));
    assert_eq!(engine.announcement(), "Moved Design API after Ship feature in In Progress");
    // Reverse back up to Before card-c cleanly.
    let back_before = engine.handle_key(card_a, "ArrowUp", 160);
    assert!(matches!(
        back_before,
        Some(DndEvent::DragOver { hit: Some(h), .. }) if h.position == DropPosition::Before
    ));
    // Move to empty Done lane & Escape restores true origin (`todo`, index 0).
    let to_done = engine.handle_key(card_a, "ArrowRight", 180);
    assert!(matches!(
        to_done,
        Some(DndEvent::DragOver { hit: Some(h), .. }) if h.container == done && h.item.is_none()
    ));
    let cancel = engine.handle_key(card_a, "Escape", 200);
    assert!(matches!(
        cancel,
        Some(DndEvent::DragCancel { origin_container, origin_index: 0, .. }) if origin_container == todo
    ));
    assert!(engine.announcement().starts_with("Drag cancelled"));

    // Mid-flight re-grab asserts exact live position continuity, inherited velocity/tilt,
    // immediate reversal at now_ms + 4 (zero dead window), and cancel returning to true origin!
    let mut steps = zero_scroll_steps::<2>();
    let mut flight_eng = setup_kanban_engine(DragDropConfig::new().activation(
        PointerActivationConfig::new().distance_px(0.0),
    ));
    let origin_rect = DndRect::new(10.0, 10.0, 220.0, 60.0);
    flight_eng.pointer_down(card_a, 10, NV_POINTER_TYPE_MOUSE, DndPoint::new(50.0, 30.0), 100);
    flight_eng.pointer_move(10, DndPoint::new(300.0, 30.0), 116); // fast rightward velocity
    flight_eng.pointer_move(10, DndPoint::new(360.0, 30.0), 132);
    assert!(flight_eng.pointer_up(10, DndPoint::new(360.0, 30.0), 140).is_some());
    let _ = flight_eng.tick(156, &mut steps);
    let mid_pose = flight_eng.overlay_pose();
    assert!(mid_pose.is_dropping);
    assert!((mid_pose.rect.x - origin_rect.x).abs() > 20.0);
    // Re-grab right at mid-flight center with zero position jump!
    let grab_pt = mid_pose.rect.center();
    assert!(flight_eng.pointer_down(card_a, 11, NV_POINTER_TYPE_MOUSE, grab_pt, 160).is_some());
    let regrab_pose = flight_eng.overlay_pose();
    assert!((regrab_pose.rect.x - mid_pose.rect.x).abs() < 0.5);
    assert!((regrab_pose.rect.y - mid_pose.rect.y).abs() < 0.5);
    let initial_tilt = regrab_pose.tilt_deg;
    // Reverse sharply leftward ONLY 4ms later (must NOT be ignored!).
    flight_eng.pointer_move(11, DndPoint::new(grab_pt.x - 80.0, grab_pt.y), 164);
    assert!(flight_eng.overlay_pose().tilt_deg < initial_tilt);
    // Cancel settles back to TRUE `origin_rect`, NOT mid_pose!
    assert!(flight_eng.cancel(170).is_some());
    let mut last_visible = DndRect::ZERO;
    for t in (186..=2000).step_by(16) {
        let out = flight_eng.tick(t, &mut steps);
        let p = flight_eng.overlay_pose();
        if p.visible {
            last_visible = p.rect;
        }
        if out.drop_settled {
            break;
        }
    }
    assert!(!flight_eng.overlay_pose().visible);
    assert!(
        (last_visible.x - origin_rect.x).abs() < 2.0
            && (last_visible.y - origin_rect.y).abs() < 2.0,
        "cancel settlement must converge to true origin_rect {origin_rect:?}, got {last_visible:?}"
    );

    // Same-list downward move settles onto exact vacated-slot rect (y = 140 - 60 = 80)!
    let mut same_eng = setup_kanban_engine(DragDropConfig::new().activation(
        PointerActivationConfig::new().distance_px(0.0),
    ));
    same_eng.pointer_down(card_a, 1, NV_POINTER_TYPE_MOUSE, DndPoint::new(50.0, 30.0), 10);
    same_eng.pointer_move(1, DndPoint::new(50.0, 125.0), 26); // lower half of card-b (80..140) -> After
    assert!(matches!(
        same_eng.pointer_up(1, DndPoint::new(50.0, 125.0), 40),
        Some(DndEvent::DragEnd { to_index: 1, .. })
    ));
    let mut final_y = 0.0f32;
    for t in (56..=1500).step_by(16) {
        let out = same_eng.tick(t, &mut steps);
        let p = same_eng.overlay_pose();
        if p.visible {
            final_y = p.rect.y;
        }
        if out.drop_settled {
            break;
        }
    }
    assert!((final_y - 80.0).abs() < 2.0, "downward same-list move lands at y=80, got {final_y}");

    // 2D Grid row stepping + 2D gap resolution + last-column After wrap to next row!
    let mut grid_engine = DragDropEngine::new(DragDropConfig::new().activation(
        PointerActivationConfig::new().distance_px(0.0),
    ));
    let gid = DndContainerId::of("grid");
    let mut gc = ContainerDescriptor::new(gid, "Widgets");
    gc.axis = DndAxis::Grid;
    gc.rect = DndRect::new(0.0, 0.0, 220.0, 220.0);
    grid_engine.register_container(gc);
    for (idx, (id, x, y)) in [
        ("w0", 0.0, 0.0),
        ("w1", 110.0, 0.0),
        ("w2", 0.0, 110.0),
        ("w3", 110.0, 110.0),
    ]
    .into_iter()
    .enumerate()
    {
        let mut it = ItemDescriptor::new(DndItemId::of(id), gid, idx, id);
        it.rect = DndRect::new(x, y, 100.0, 100.0);
        grid_engine.register_item(it);
    }
    assert!(grid_engine.handle_key(DndItemId::of("w0"), " ", 10).is_some());
    let row_down = grid_engine.handle_key(DndItemId::of("w0"), "ArrowDown", 20);
    assert!(matches!(
        row_down,
        Some(DndEvent::DragOver { hit: Some(h), .. }) if h.item == Some(DndItemId::of("w3"))
    ));
    grid_engine.cancel(30);
    // Gap between w2 and w3 at (105, 160) resolves to index 2 (after removing w0)!
    grid_engine.set_detector(CollisionDetector::PointerWithin);
    grid_engine.pointer_down(DndItemId::of("w0"), 2, NV_POINTER_TYPE_MOUSE, DndPoint::new(50.0, 50.0), 40);
    grid_engine.pointer_move(2, DndPoint::new(105.0, 160.0), 56);
    assert!(matches!(
        grid_engine.pointer_up(2, DndPoint::new(105.0, 160.0), 72),
        Some(DndEvent::DragEnd { to_index: 2, .. })
    ));

    // List helpers & RTL keyboard axis.
    assert_eq!(parse_dnd_key("ArrowLeft", DndAxis::Horizontal, true, true), DndKeyCommand::MoveNext);
    assert_eq!(resolve_insertion_index(true, 0, 2, DropPosition::After, 4), 2);
    let mut a = vec!["a", "b", "c"];
    assert!(reorder_vec(&mut a, 0, 2));
    assert_eq!(a, vec!["b", "c", "a"]);
    let mut b = Vec::new();
    assert_eq!(transfer_item(&mut a, 1, &mut b, 0), Some(0));
    assert_eq!(b, vec!["c"]);

    // Disabled leading siblings + reduced-motion Fade + real mid-drag unregister_container!
    let mut rm_engine = DragDropEngine::new(
        DragDropConfig::new()
            .drop_animation(DropAnimationKind::SpringFlyBack)
            .reduced_motion(true),
    );
    let lane = DndContainerId::of("lane-rm");
    let lane2 = DndContainerId::of("lane-rm-2");
    let mut lc = ContainerDescriptor::new(lane, "Lane");
    lc.rect = DndRect::new(0.0, 0.0, 200.0, 300.0);
    rm_engine.register_container(lc);
    let mut lc2 = ContainerDescriptor::new(lane2, "Lane 2");
    lc2.rect = DndRect::new(220.0, 0.0, 200.0, 300.0);
    rm_engine.register_container(lc2);
    for (idx, (id, dis)) in [("d0", true), ("d1", true), ("e0", false), ("e1", false)]
        .into_iter()
        .enumerate()
    {
        let mut it = ItemDescriptor::new(DndItemId::of(id), lane, idx, id);
        it.disabled = dis;
        it.rect = DndRect::new(0.0, idx as f32 * 50.0, 200.0, 44.0);
        rm_engine.register_item(it);
    }
    assert!(rm_engine.handle_key(DndItemId::of("e0"), " ", 10).is_some());
    let moved = rm_engine.handle_key(DndItemId::of("e0"), "ArrowDown", 20);
    assert!(matches!(
        moved,
        Some(DndEvent::DragOver { hit: Some(h), .. })
            if h.item == Some(DndItemId::of("e1")) && h.position == DropPosition::After
    ));
    // Navigate into `lane2`, then remove `lane2` mid-drag -> target clears, Escape & nav still work!
    assert!(rm_engine.handle_key(DndItemId::of("e0"), "ArrowRight", 22).is_some());
    assert!(rm_engine.unregister_container(lane2, 24).is_none());
    assert!(rm_engine.active_target().is_none());
    let pose = rm_engine.overlay_pose();
    assert_eq!(pose.scale, 1.0);
    assert_eq!(pose.tilt_deg, 0.0);
    assert!(rm_engine.handle_key(DndItemId::of("e0"), "Escape", 30).is_some());
    let mut settled = false;
    for t in (50..=400).step_by(20) {
        if rm_engine.tick(t, &mut steps).drop_settled {
            settled = true;
            break;
        }
    }
    assert!(settled);
    assert!(!rm_engine.overlay_pose().visible);
}

#[test]
fn engine_steady_state_drag_collision_scroll_and_settlement_are_zero_alloc() {
    let mut engine = setup_kanban_engine(DragDropConfig::new().hover_expand_delay_ms(300));
    let card_a = DndItemId::of("card-a");

    engine.pointer_down(card_a, 1, NV_POINTER_TYPE_MOUSE, DndPoint::new(50.0, 30.0), 100);
    engine.pointer_move(1, DndPoint::new(60.0, 30.0), 116);
    engine.pointer_move(1, DndPoint::new(300.0, 40.0), 132);

    let detectors = [
        CollisionDetector::PointerWithin,
        CollisionDetector::ClosestCenter,
        CollisionDetector::ClosestCorners,
        CollisionDetector::RectIntersection,
        CollisionDetector::PointerWithinThenClosestCenter,
    ];
    let mut scroll_steps = zero_scroll_steps::<4>();

    let ((), stats) = measure_allocs(|| {
        for i in 0..400u64 {
            engine.set_detector(detectors[(i as usize) % detectors.len()]);
            let x = 20.0 + ((i % 70) as f32) * 8.0;
            let y = 10.0 + ((i % 38) as f32) * 10.0;
            let _ = engine.pointer_move(1, DndPoint::new(x, y), 200 + i * 16);
            let _ = engine.tick(208 + i * 16, &mut scroll_steps);
            let _ = engine.overlay_pose();
            let _ = engine.next_tick_demand(208 + i * 16);
        }
        let _ = engine.pointer_up(1, DndPoint::new(300.0, 40.0), 10_000);
        let mut completed = false;
        for step in 0..120u64 {
            let out = engine.tick(10_016 + step * 16, &mut scroll_steps);
            let _ = engine.overlay_pose();
            if out.drop_settled {
                completed = true;
                break;
            }
        }
        assert!(completed, "first real settlement flight must complete inside 0-alloc check");
    });
    assert_eq!(stats.allocs, 0, "steady-state engine hot path must be strictly 0-alloc");
}
