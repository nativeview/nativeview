//! Mounted `ReactiveSurface` integration tests for `nativeview_primitives::dnd`:
//! real `EventBatchBuf` dispatch (`push_layout`, `push_pointer`, `push_key_down`, `push_press`),
//! target-scoped single-use trailing-click suppression, external coordinator `on_event`,
//! `OverlayLayer::Hint`, and real `CountingAlloc` zero-alloc coordinator moves (including
//! alternating target-transition announcements inside `surface.runtime()`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput, LayoutEventInput,
    PointerEventInput, SurfaceId, TimestampUs, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_TOUCH,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_primitives::dnd::{
    Container, DndEvent, DndItemId, DndPoint, DragDropConfig, DragDropCoordinator, DropIndicator,
    DropPosition, Handle, Overlay, Root, Sortable,
};
use nativeview_reactive::{Callback, Signal};
use nativeview_tables::tables::{
    Accessibility, AriaLive, AriaRole, Interaction, Overlay as OverlayTable, OverlayLayer,
    PointerEvents,
};
use nativeview_tables::TestIdExt;
use nativeview_test_support::measure_allocs;
use nativeview_view::{AnyView, ChildrenFn, Node, ReactiveSurface, Show, Text};

#[test]
fn headless_surface_dispatches_layout_pointer_keyboard_and_scoped_click_suppression() {
    let events: Rc<RefCell<Vec<DndEvent>>> = Rc::new(RefCell::new(Vec::new()));
    let events_cb = Rc::clone(&events);
    let provider_events: Rc<Cell<u32>> = Rc::new(Cell::new(0));
    let provider_events_cb = Rc::clone(&provider_events);
    let item_presses: Rc<Cell<u32>> = Rc::new(Cell::new(0));
    let item_presses_cb = Rc::clone(&item_presses);
    let unrelated_presses: Rc<Cell<u32>> = Rc::new(Cell::new(0));
    let unrelated_presses_cb = Rc::clone(&unrelated_presses);
    let coord_slot: Rc<RefCell<Option<DragDropCoordinator>>> = Rc::new(RefCell::new(None));
    let coord_capture = Rc::clone(&coord_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let coord = DragDropCoordinator::new(
            DragDropConfig::default(),
            Some(Callback::new(move |ev| events_cb.borrow_mut().push(ev))),
        );
        *coord_capture.borrow_mut() = Some(coord);
        let presses = Rc::clone(&item_presses_cb);
        let unrelated = Rc::clone(&unrelated_presses_cb);

        let lane_a = Container::builder()
            .container_id("lane-a")
            .label("To Do")
            .test_id("lane-a")
            .children(AnyView::new((
                Sortable::builder()
                    .item_id("item-1")
                    .index(0)
                    .label("Card One")
                    .test_id("item-1")
                    .children(AnyView::new((
                        Handle::builder()
                            .test_id("handle-1")
                            .children(AnyView::new(Text("::")))
                            .build(),
                        Node::new()
                            .test_id("card-btn")
                            .on_press(move |_| presses.set(presses.get() + 1))
                            .child(Text("Card One")),
                    )))
                    .build(),
                DropIndicator::builder()
                    .container_id("lane-a")
                    .item_id("item-1")
                    .position(DropPosition::Before)
                    .test_id("drop-ind-1")
                    .build(),
            )))
            .build();

        let lane_b = Container::builder()
            .container_id("lane-b")
            .label("Done")
            .test_id("lane-b")
            .children(AnyView::new(
                Node::new()
                    .test_id("unrelated-btn")
                    .on_press(move |_| unrelated.set(unrelated.get() + 1))
                    .child(Text("Toolbar")),
            ))
            .build();

        let overlay = Overlay::builder()
            .test_id("dnd-overlay")
            .children(ChildrenFn::new(|| Text("Preview")))
            .build();

        let p_ev = Rc::clone(&provider_events_cb);
        Root::builder()
            .coordinator(coord)
            .on_event(Callback::new(move |_| p_ev.set(p_ev.get() + 1)))
            .test_id("dnd-root")
            .children(AnyView::new((lane_a, lane_b, overlay)))
            .build()
    });

    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("commit 1");

    let store = surface.store();
    let has_live = store.live_nodes().any(|n| {
        store.try_row::<Accessibility>(n).is_some_and(|a| {
            a.role() == Some(AriaRole::Status) && a.live() == Some(AriaLive::Assertive)
        })
    });
    assert!(has_live, "dnd::Root must mount an assertive ARIA live region");

    let lane_a_node = store.get_by_test_id("lane-a").expect("lane-a");
    let lane_b_node = store.get_by_test_id("lane-b").expect("lane-b");
    let item_1_node = store.get_by_test_id("item-1").expect("item-1");
    let card_btn = store.get_by_test_id("card-btn").expect("card-btn");
    let unrelated_btn = store.get_by_test_id("unrelated-btn").expect("unrelated-btn");

    let mut batch = EventBatchBuf::new();
    batch.push_layout(LayoutEventInput {
        surface: SurfaceId::ROOT,
        node: lane_a_node,
        timestamp: TimestampUs(10_000),
        x: 0.0,
        y: 0.0,
        width: 240.0,
        height: 400.0,
    });
    batch.push_layout(LayoutEventInput {
        surface: SurfaceId::ROOT,
        node: lane_b_node,
        timestamp: TimestampUs(10_000),
        x: 260.0,
        y: 0.0,
        width: 240.0,
        height: 400.0,
    });
    batch.push_layout(LayoutEventInput {
        surface: SurfaceId::ROOT,
        node: item_1_node,
        timestamp: TimestampUs(10_000),
        x: 10.0,
        y: 10.0,
        width: 220.0,
        height: 60.0,
    });
    surface.dispatch_events(batch.as_validated());

    // Drive keyboard lift -> ArrowRight -> Enter via EventBatchBuf::push_key_down.
    let mut kbd = EventBatchBuf::new();
    kbd.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: item_1_node,
        timestamp: TimestampUs(20_000),
        key: " ",
        code: "Space",
        key_code: 32,
        flags: EventFlags::EMPTY,
    });
    surface.dispatch_events(kbd.as_validated());
    surface.commit_to(FrameId(2), &mut backend).expect("commit 2");

    let ov_node = surface
        .store()
        .get_by_test_id("dnd-overlay")
        .expect("overlay mounted while dragging");
    assert_eq!(
        surface
            .store()
            .try_row::<OverlayTable>(ov_node)
            .expect("overlay row")
            .layer(),
        OverlayLayer::Hint
    );
    assert_eq!(
        surface
            .store()
            .try_row::<Interaction>(ov_node)
            .expect("interaction row")
            .pointer_events(),
        Some(PointerEvents::None)
    );

    let mut kbd2 = EventBatchBuf::new();
    kbd2.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: item_1_node,
        timestamp: TimestampUs(30_000),
        key: "ArrowRight",
        code: "ArrowRight",
        key_code: 39,
        flags: EventFlags::EMPTY,
    });
    kbd2.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: item_1_node,
        timestamp: TimestampUs(40_000),
        key: "Enter",
        code: "Enter",
        key_code: 13,
        flags: EventFlags::EMPTY,
    });
    surface.dispatch_events(kbd2.as_validated());

    let coord = coord_slot.borrow().expect("coordinator");
    surface.runtime().run(|| {
        assert_eq!(coord.live_announcement(), "Dropped Card One in Done");
    });
    assert!(events.borrow().iter().any(|e| matches!(e, DndEvent::DragEnd { .. })));
    assert!(
        provider_events.get() >= 3,
        "provider on_event must fire even for external coordinators"
    );

    // Pointer drag via surface InputInterceptor suppresses trailing Press on dragged subtree,
    // while leaving unrelated buttons outside the dragged subtree unblocked!
    let mut ptr = EventBatchBuf::new();
    ptr.push_pointer(PointerEventInput {
        event: InteractionEvent::PointerDown,
        surface: SurfaceId::ROOT,
        node: item_1_node,
        timestamp: TimestampUs(100_000),
        x: 30.0,
        y: 30.0,
        pointer_id: 7,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: None,
    });
    ptr.push_pointer(PointerEventInput {
        event: InteractionEvent::PointerMove,
        surface: SurfaceId::ROOT,
        node: lane_b_node,
        timestamp: TimestampUs(116_000),
        x: 300.0,
        y: 50.0,
        pointer_id: 7,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: None,
    });
    ptr.push_pointer(PointerEventInput {
        event: InteractionEvent::PointerUp,
        surface: SurfaceId::ROOT,
        node: lane_b_node,
        timestamp: TimestampUs(132_000),
        x: 300.0,
        y: 50.0,
        pointer_id: 7,
        buttons: 0,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: None,
    });
    ptr.push_press(SurfaceId::ROOT, unrelated_btn, TimestampUs(136_000), 300.0, 50.0);
    ptr.push_press(SurfaceId::ROOT, card_btn, TimestampUs(140_000), 30.0, 30.0);
    // A second press after single-use suppression was consumed must fire normally.
    ptr.push_press(SurfaceId::ROOT, card_btn, TimestampUs(144_000), 30.0, 30.0);
    surface.dispatch_events(ptr.as_validated());

    assert_eq!(
        unrelated_presses.get(),
        1,
        "unrelated buttons must NOT be swallowed by drag click suppression"
    );
    assert_eq!(
        item_presses.get(),
        1,
        "first trailing Press on dragged item is suppressed; subsequent Press succeeds"
    );
}

#[test]
fn mounted_coordinator_steady_state_and_target_transitions_are_zero_alloc() {
    let coord_slot: Rc<RefCell<Option<DragDropCoordinator>>> = Rc::new(RefCell::new(None));
    let coord_capture = Rc::clone(&coord_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let coord = DragDropCoordinator::new(DragDropConfig::default(), None);
        *coord_capture.borrow_mut() = Some(coord);
        Root::builder()
            .coordinator(coord)
            .children(AnyView::new(
                Container::builder()
                    .container_id("lane")
                    .label("Cross-Functional Release Readiness & Accessibility QA Swimlane — Sprint 42")
                    .test_id("lane")
                    .children(AnyView::new((
                        Sortable::builder()
                            .item_id("a")
                            .index(0)
                            .label("Implement cross-container drag-and-drop coordinator with zero-alloc collision detection and RTL support")
                            .test_id("a")
                            .children(AnyView::new(Text("A")))
                            .build(),
                        Sortable::builder()
                            .item_id("b")
                            .index(1)
                            .label("Verify screen-reader live-region announcements across keyboard navigation and hover auto-expand")
                            .test_id("b")
                            .children(AnyView::new(Text("B")))
                            .build(),
                        Sortable::builder()
                            .item_id("c")
                            .index(2)
                            .label("Audit spring fly-back settlement trajectories and reduced-motion fade fallback across all hosts")
                            .test_id("c")
                            .children(AnyView::new(Text("C")))
                            .build(),
                    )))
                    .build(),
            ))
            .build()
    });

    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("commit");
    let coord = coord_slot.borrow().expect("coordinator");
    let store = surface.store();
    let lane = store.get_by_test_id("lane").expect("lane");
    let a = store.get_by_test_id("a").expect("a");
    let b = store.get_by_test_id("b").expect("b");
    let c = store.get_by_test_id("c").expect("c");

    let mut batch = EventBatchBuf::new();
    for (node, x, y, w, h) in [
        (lane, 0.0, 0.0, 240.0, 400.0),
        (a, 10.0, 10.0, 220.0, 60.0),
        (b, 10.0, 80.0, 220.0, 60.0),
        (c, 10.0, 150.0, 220.0, 60.0),
    ] {
        batch.push_layout(LayoutEventInput {
            surface: SurfaceId::ROOT,
            node,
            timestamp: TimestampUs(1_000),
            x,
            y,
            width: w,
            height: h,
        });
    }
    surface.dispatch_events(batch.as_validated());

    // Enter the surface's reactive runtime so coordinator operations execute for real!
    surface.runtime().run(|| {
        coord.pointer_down(DndItemId::of("a"), 1, NV_POINTER_TYPE_MOUSE, DndPoint::new(50.0, 30.0), 10);
        coord.pointer_move(1, DndPoint::new(50.0, 95.0), 26);
        assert!(coord.is_dragging());
        assert_eq!(coord.active_target().expect("target b").item, Some(DndItemId::of("b")));

        let pose_before = coord.overlay_pose();
        let ((), stats) = measure_allocs(|| {
            for i in 0..200u64 {
                // Alternate between item `b` and item `c` so target-transition announcements fire!
                let y = if i % 2 == 0 { 95.0 } else { 165.0 };
                let x = 30.0 + ((i % 40) as f32);
                coord.pointer_move(1, DndPoint::new(x, y), 40 + i * 16);
            }
        });
        assert_eq!(
            stats.allocs, 0,
            "mounted DragDropCoordinator pointer_move (including alternating target announcements) must be strictly 0-alloc"
        );
        assert_eq!(coord.active_target().expect("target c").item, Some(DndItemId::of("c")));
        assert_ne!(coord.overlay_pose().rect, pose_before.rect);
        assert!(coord.live_announcement().len() > 256, "long multi-word announcement exercised");
    });
}

#[test]
fn surface_hub_supports_multiple_providers_and_unmount_remount() {
    let show_second: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let show_capture = Rc::clone(&show_second);
    let c1_slot: Rc<RefCell<Option<DragDropCoordinator>>> = Rc::new(RefCell::new(None));
    let c1_cap = Rc::clone(&c1_slot);
    let c2_slot: Rc<RefCell<Option<DragDropCoordinator>>> = Rc::new(RefCell::new(None));
    let c2_cap = Rc::clone(&c2_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let sig = Signal::new(true);
        *show_capture.borrow_mut() = Some(sig);
        let c1 = DragDropCoordinator::new(DragDropConfig::default(), None);
        let c2 = DragDropCoordinator::new(DragDropConfig::default(), None);
        *c1_cap.borrow_mut() = Some(c1);
        *c2_cap.borrow_mut() = Some(c2);

        let board1 = Root::builder()
            .coordinator(c1)
            .children(AnyView::new(
                Container::builder()
                    .container_id("b1-lane")
                    .label("Board 1")
                    .test_id("b1-lane")
                    .children(AnyView::new(
                        Sortable::builder()
                            .item_id("b1-item")
                            .index(0)
                            .label("One")
                            .test_id("b1-item")
                            .children(AnyView::new(Text("One")))
                            .build(),
                    ))
                    .build(),
            ))
            .build();

        let board2 = Show::new(
            move || sig.get(),
            move || {
                Root::builder()
                    .coordinator(c2)
                    .children(AnyView::new(
                        Container::builder()
                            .container_id("b2-lane")
                            .label("Board 2")
                            .test_id("b2-lane")
                            .children(AnyView::new(
                                Sortable::builder()
                                    .item_id("b2-item")
                                    .index(0)
                                    .label("Two")
                                    .test_id("b2-item")
                                    .children(AnyView::new(Text("Two")))
                                    .build(),
                            ))
                            .build(),
                    ))
                    .build()
            },
        );
        Node::new().child((board1, board2))
    });

    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("commit 1");
    let sig = show_second.borrow().expect("sig");
    let c1 = c1_slot.borrow().expect("c1");
    let c2 = c2_slot.borrow().expect("c2");

    // Unmount board2, verify board1 intercepts Escape dispatched to an UNRELATED node (`b1-lane`),
    // AND verify touch long-press + drop settlement work end-to-end through `surface.tick(now_ms)`!
    surface.runtime().run(|| sig.set(false));
    surface.commit_to(FrameId(2), &mut backend).expect("commit 2");
    let b1_lane = surface.store().get_by_test_id("b1-lane").expect("b1-lane");
    let b1_item = surface.store().get_by_test_id("b1-item").expect("b1-item");
    let mut b = EventBatchBuf::new();
    b.push_layout(LayoutEventInput {
        surface: SurfaceId::ROOT,
        node: b1_item,
        timestamp: TimestampUs(1_000),
        x: 0.0,
        y: 0.0,
        width: 100.0,
        height: 40.0,
    });
    b.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: b1_item,
        timestamp: TimestampUs(2_000),
        key: " ",
        code: "Space",
        key_code: 32,
        flags: EventFlags::EMPTY,
    });
    surface.dispatch_events(b.as_validated());
    surface.runtime().run(|| assert!(c1.is_dragging()));
    // Dispatch Escape to unrelated `b1_lane` (NOT `b1_item`) to prove DndSurfaceHub intercepts it!
    let mut esc = EventBatchBuf::new();
    esc.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: b1_lane,
        timestamp: TimestampUs(3_000),
        key: "Escape",
        code: "Escape",
        key_code: 27,
        flags: EventFlags::EMPTY,
    });
    surface.dispatch_events(esc.as_validated());
    surface.runtime().run(|| assert!(!c1.is_dragging()));
    // Step settlement cleanly through `surface.tick(now_ms)`!
    for t in (20..=1500).step_by(16) {
        let _ = surface.tick(t);
    }
    surface.runtime().run(|| assert!(!c1.overlay_pose().visible));

    // Touch long-press activation driven through `surface.tick(now_ms)`!
    let mut touch = EventBatchBuf::new();
    touch.push_pointer(PointerEventInput {
        event: InteractionEvent::PointerDown,
        surface: SurfaceId::ROOT,
        node: b1_item,
        timestamp: TimestampUs(2_000_000),
        x: 20.0,
        y: 20.0,
        pointer_id: 42,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_TOUCH,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: None,
    });
    surface.dispatch_events(touch.as_validated());
    surface.runtime().run(|| assert!(!c1.is_dragging()));
    let _ = surface.tick(2_100);
    surface.runtime().run(|| assert!(!c1.is_dragging()));
    let _ = surface.tick(2_260);
    surface.runtime().run(|| assert!(c1.is_dragging()));
    let mut esc_t = EventBatchBuf::new();
    esc_t.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: b1_lane,
        timestamp: TimestampUs(2_300_000),
        key: "Escape",
        code: "Escape",
        key_code: 27,
        flags: EventFlags::EMPTY,
    });
    surface.dispatch_events(esc_t.as_validated());
    surface.runtime().run(|| assert!(!c1.is_dragging()));

    // Remount board2 and verify it re-registers on the surface hub and intercepts Escape on unrelated node!
    surface.runtime().run(|| sig.set(true));
    surface.commit_to(FrameId(3), &mut backend).expect("commit 3");
    let b2_lane = surface.store().get_by_test_id("b2-lane").expect("b2-lane");
    let b2_item = surface.store().get_by_test_id("b2-item").expect("b2-item");
    let mut b2 = EventBatchBuf::new();
    b2.push_layout(LayoutEventInput {
        surface: SurfaceId::ROOT,
        node: b2_item,
        timestamp: TimestampUs(2_400_000),
        x: 0.0,
        y: 0.0,
        width: 100.0,
        height: 40.0,
    });
    b2.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: b2_item,
        timestamp: TimestampUs(2_410_000),
        key: " ",
        code: "Space",
        key_code: 32,
        flags: EventFlags::EMPTY,
    });
    surface.dispatch_events(b2.as_validated());
    surface.runtime().run(|| assert!(c2.is_dragging()));
    let mut esc2 = EventBatchBuf::new();
    esc2.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: b2_lane,
        timestamp: TimestampUs(2_420_000),
        key: "Escape",
        code: "Escape",
        key_code: 27,
        flags: EventFlags::EMPTY,
    });
    surface.dispatch_events(esc2.as_validated());
    surface.runtime().run(|| assert!(!c2.is_dragging()));
}
