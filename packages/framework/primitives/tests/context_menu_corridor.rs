//! TDD integration tests verifying `HoverCorridor` integration in `context_menu` cascading submenus.
//!
//! Reproduces the exact "Export -> PDF across Share" diagonal traversal scenario:
//! 1. Moving diagonally across a sibling submenu trigger keeps the open submenu alive.
//! 2. Moving straight down outside the triangle switches to the sibling immediately.
//! 3. Clicking a sibling inside the triangle switches immediately (click priority).
//! 4. Touch pointers bypass the hover corridor.

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, LayoutEventInput, PointerEventInput,
    SurfaceId, TimestampUs, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_TOUCH,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_primitives::context_menu::{Content, Item, Root, Sub, SubContent, SubTrigger, Trigger};
use nativeview_primitives::PresentationPolicy;
use nativeview_tables::test_id::TestIdExt;
use nativeview_view::{AnyView, ChildrenFn, ReactiveSurface, Text};

fn build_export_share_menu() -> ReactiveSurface {
    ReactiveSurface::new(SurfaceId::ROOT, || {
        Root::builder()
            .presentation(PresentationPolicy::CUSTOM)
            .children(AnyView::new((
                Trigger::builder()
                    .test_id("cm-trigger")
                    .children(AnyView::new(Text("File")))
                    .build(),
                Content::builder()
                    .test_id("cm-content")
                    .children(ChildrenFn::new(|| {
                        AnyView::new((
                            Sub::builder()
                                .id("export")
                                .children(AnyView::new((
                                    SubTrigger::builder()
                                        .test_id("export-trigger")
                                        .children(AnyView::new(Text("Export")))
                                        .build(),
                                    SubContent::builder()
                                        .test_id("export-sub-content")
                                        .children(ChildrenFn::new(|| {
                                            AnyView::new((
                                                Item::builder()
                                                    .test_id("export-png")
                                                    .children(AnyView::new(Text("PNG")))
                                                    .build(),
                                                Item::builder()
                                                    .test_id("export-pdf")
                                                    .children(AnyView::new(Text("PDF")))
                                                    .build(),
                                            ))
                                        }))
                                        .build(),
                                )))
                                .build(),
                            Sub::builder()
                                .id("share")
                                .children(AnyView::new((
                                    SubTrigger::builder()
                                        .test_id("share-trigger")
                                        .children(AnyView::new(Text("Share")))
                                        .build(),
                                    SubContent::builder()
                                        .test_id("share-sub-content")
                                        .children(ChildrenFn::new(|| {
                                            AnyView::new(
                                                Item::builder()
                                                    .test_id("share-copy")
                                                    .children(AnyView::new(Text("Copy Link")))
                                                    .build(),
                                            )
                                        }))
                                        .build(),
                                )))
                                .build(),
                            Item::builder()
                                .test_id("rename-item")
                                .children(AnyView::new(Text("Rename")))
                                .build(),
                        ))
                    }))
                    .build(),
            )))
            .build()
    })
}

fn ptr(
    node: nativeview_abi::NodeId,
    event: InteractionEvent,
    x: f32,
    y: f32,
    ts_us: u64,
    pointer_type: u8,
) -> PointerEventInput {
    PointerEventInput {
        pointer_type,
        ..PointerEventInput::at(SurfaceId::ROOT, node, TimestampUs(ts_us), event, x, y)
    }
}

fn open_menu_and_export(surface: &mut ReactiveSurface, headless: &mut HeadlessBackend) {
    surface.commit_to(FrameId(1), headless).expect("first frame");
    let trigger = surface.store().find_by_test_id("cm-trigger").expect("trigger");
    let mut b = EventBatchBuf::new();
    b.push_context_menu(SurfaceId::ROOT, trigger, TimestampUs(10), 40.0, 100.0);
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(2), headless).expect("open menu");

    // Hover Export to open Export submenu.
    let export_trig = surface
        .store()
        .find_by_test_id("export-trigger")
        .expect("Export trigger");
    let mut b = EventBatchBuf::new();
    b.push_pointer(ptr(
        export_trig,
        InteractionEvent::PointerEnter,
        140.0,
        116.0,
        1_000,
        NV_POINTER_TYPE_MOUSE,
    ));
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(3), headless).expect("open submenu");

    // Deliver layout rects for Export trigger and Export submenu content.
    let export_sub = surface
        .store()
        .find_by_test_id("export-sub-content")
        .expect("Export submenu should open on hover");
    let mut b = EventBatchBuf::new();
    b.push_layout(LayoutEventInput {
        surface: SurfaceId::ROOT,
        node: export_trig,
        timestamp: TimestampUs(2_000),
        x: 40.0,
        y: 100.0,
        width: 150.0,
        height: 32.0,
    });
    b.push_layout(LayoutEventInput {
        surface: SurfaceId::ROOT,
        node: export_sub,
        timestamp: TimestampUs(2_000),
        x: 200.0,
        y: 100.0,
        width: 180.0,
        height: 200.0,
    });
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(4), headless).expect("measured menus");
}

#[test]
fn diagonal_traversal_across_sibling_keeps_export_submenu_open() {
    let mut surface = build_export_share_menu();
    let mut headless = HeadlessBackend::new();
    open_menu_and_export(&mut surface, &mut headless);

    let export_trig = surface.store().find_by_test_id("export-trigger").unwrap();
    let share_trig = surface.store().find_by_test_id("share-trigger").unwrap();
    let export_sub = surface
        .store()
        .find_by_test_id("export-sub-content")
        .unwrap();

    // Pointer leaves Export at (150, 128) and enters Share diagonally at (175, 155) heading to PDF.
    let mut b = EventBatchBuf::new();
    b.push_pointer(ptr(
        export_trig,
        InteractionEvent::PointerLeave,
        150.0,
        128.0,
        10_000,
        NV_POINTER_TYPE_MOUSE,
    ));
    b.push_pointer(ptr(
        share_trig,
        InteractionEvent::PointerEnter,
        175.0,
        155.0,
        26_000,
        NV_POINTER_TYPE_MOUSE,
    ));
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(5), &mut headless).unwrap();

    assert!(
        surface.store().find_by_test_id("export-sub-content").is_some(),
        "Export submenu must stay open while crossing Share diagonally inside safe triangle"
    );
    assert!(
        surface.store().find_by_test_id("share-sub-content").is_none(),
        "Share submenu must NOT open while pointer is traversing Export's safe triangle"
    );

    // Pointer continues diagonally into Export submenu -> Export stays open, corridor clears.
    let mut b = EventBatchBuf::new();
    b.push_pointer(ptr(
        export_sub,
        InteractionEvent::PointerEnter,
        215.0,
        220.0,
        42_000,
        NV_POINTER_TYPE_MOUSE,
    ));
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(6), &mut headless).unwrap();

    assert!(surface.store().find_by_test_id("export-sub-content").is_some());
    assert!(surface.store().find_by_test_id("share-sub-content").is_none());
}

#[test]
fn moving_straight_down_leaves_corridor_and_switches_to_share_immediately() {
    let mut surface = build_export_share_menu();
    let mut headless = HeadlessBackend::new();
    open_menu_and_export(&mut surface, &mut headless);

    let export_trig = surface.store().find_by_test_id("export-trigger").unwrap();
    let share_trig = surface.store().find_by_test_id("share-trigger").unwrap();

    // Pointer leaves Export at (120, 128) and moves straight down to (120, 160) on Share.
    let mut b = EventBatchBuf::new();
    b.push_pointer(ptr(
        export_trig,
        InteractionEvent::PointerLeave,
        120.0,
        128.0,
        10_000,
        NV_POINTER_TYPE_MOUSE,
    ));
    b.push_pointer(ptr(
        share_trig,
        InteractionEvent::PointerEnter,
        120.0,
        160.0,
        26_000,
        NV_POINTER_TYPE_MOUSE,
    ));
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(5), &mut headless).unwrap();

    assert!(
        surface.store().find_by_test_id("share-sub-content").is_some(),
        "Share submenu must open immediately when moving straight down outside safe triangle"
    );
    assert!(
        surface.store().find_by_test_id("export-sub-content").is_none(),
        "Export submenu must close immediately on straight-down switch"
    );
}

#[test]
fn clicking_sibling_inside_corridor_switches_immediately() {
    let mut surface = build_export_share_menu();
    let mut headless = HeadlessBackend::new();
    open_menu_and_export(&mut surface, &mut headless);

    let export_trig = surface.store().find_by_test_id("export-trigger").unwrap();
    let share_trig = surface.store().find_by_test_id("share-trigger").unwrap();

    // Enter Share inside Export's safe triangle (held open).
    let mut b = EventBatchBuf::new();
    b.push_pointer(ptr(
        export_trig,
        InteractionEvent::PointerLeave,
        150.0,
        128.0,
        10_000,
        NV_POINTER_TYPE_MOUSE,
    ));
    b.push_pointer(ptr(
        share_trig,
        InteractionEvent::PointerEnter,
        175.0,
        155.0,
        26_000,
        NV_POINTER_TYPE_MOUSE,
    ));
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(5), &mut headless).unwrap();
    assert!(surface.store().find_by_test_id("export-sub-content").is_some());

    // Full click (PointerDown + Press) on Share inside the triangle -> immediate switch and STAYS open!
    let mut b = EventBatchBuf::new();
    b.push_pointer(PointerEventInput {
        buttons: 1,
        flags: EventFlags::EMPTY,
        ..ptr(
            share_trig,
            InteractionEvent::PointerDown,
            175.0,
            155.0,
            30_000,
            NV_POINTER_TYPE_MOUSE,
        )
    });
    b.push_press(SurfaceId::ROOT, share_trig, TimestampUs(35_000), 175.0, 155.0);
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(6), &mut headless).unwrap();

    assert!(
        surface.store().find_by_test_id("share-sub-content").is_some(),
        "Clicking Share inside triangle must immediately open Share"
    );
    assert!(
        surface.store().find_by_test_id("export-sub-content").is_none(),
        "Clicking Share inside triangle must close Export"
    );
}

#[test]
fn touch_pointer_bypasses_corridor_and_switches_immediately() {
    let mut surface = build_export_share_menu();
    let mut headless = HeadlessBackend::new();
    open_menu_and_export(&mut surface, &mut headless);

    let export_trig = surface.store().find_by_test_id("export-trigger").unwrap();
    let share_trig = surface.store().find_by_test_id("share-trigger").unwrap();

    let mut b = EventBatchBuf::new();
    b.push_pointer(ptr(
        export_trig,
        InteractionEvent::PointerLeave,
        150.0,
        128.0,
        10_000,
        NV_POINTER_TYPE_TOUCH,
    ));
    b.push_pointer(PointerEventInput {
        buttons: 1,
        ..ptr(
            share_trig,
            InteractionEvent::PointerEnter,
            175.0,
            155.0,
            26_000,
            NV_POINTER_TYPE_TOUCH,
        )
    });
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(5), &mut headless).unwrap();

    assert!(
        surface
            .store()
            .find_by_test_id("share-sub-content")
            .is_some()
    );
    assert!(
        surface
            .store()
            .find_by_test_id("export-sub-content")
            .is_none()
    );
}

#[test]
fn a_fresh_touch_waits_for_activation_and_repeat_taps_keep_the_panel_open() {
    let mut surface = build_export_share_menu();
    let mut headless = HeadlessBackend::new();
    open_menu_and_export(&mut surface, &mut headless);
    let share = surface
        .store()
        .find_by_test_id("share-trigger")
        .expect("Share");
    let mut enter = EventBatchBuf::new();
    enter.push_pointer(ptr(
        share,
        InteractionEvent::PointerEnter,
        175.0,
        155.0,
        30_000,
        NV_POINTER_TYPE_TOUCH,
    ));
    surface.dispatch_events(enter.as_validated());
    surface
        .commit_to(FrameId(5), &mut headless)
        .expect("touch enter");
    assert!(
        surface
            .store()
            .find_by_test_id("export-sub-content")
            .is_some()
    );
    assert!(
        surface
            .store()
            .find_by_test_id("share-sub-content")
            .is_none()
    );
    for frame in 6..=8 {
        let mut tap = EventBatchBuf::new();
        tap.push_press(
            SurfaceId::ROOT,
            share,
            TimestampUs(frame * 10_000),
            175.0,
            155.0,
        );
        surface.dispatch_events(tap.as_validated());
        surface
            .commit_to(FrameId(frame), &mut headless)
            .expect("tap");
        assert!(
            surface
                .store()
                .find_by_test_id("share-sub-content")
                .is_some()
        );
        assert!(
            surface
                .store()
                .find_by_test_id("export-sub-content")
                .is_none()
        );
    }
}

/// P0-1 regression: hovering a `Sub`, hovering a leaf, unmounting that `Sub` via `Show`, and
/// pressing a key on the remaining menu must never panic with `StoredValue::with failed: Disposed`.
#[test]
fn unmounting_previously_hovered_submenu_after_hovering_leaf_never_panics_on_keydown() {
    use std::cell::Cell;
    use std::rc::Rc;

    use nativeview_abi::KeyEventInput;
    use nativeview_reactive::Signal;
    use nativeview_tables::tables::Interaction;
    use nativeview_view::Show;

    let show_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let show_cap = Rc::clone(&show_slot);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let show_sub = Signal::new(true);
        show_cap.set(Some(show_sub));
        Root::builder()
            .presentation(PresentationPolicy::CUSTOM)
            .children(AnyView::new((
                Trigger::builder()
                    .test_id("cm-trigger")
                    .children(AnyView::new(Text("Target")))
                    .build(),
                Content::builder()
                    .test_id("cm-content")
                    .children(ChildrenFn::new(move || {
                        AnyView::new((
                            Item::builder()
                                .test_id("one")
                                .children(AnyView::new(Text("One")))
                                .build(),
                            Item::builder()
                                .test_id("two")
                                .children(AnyView::new(Text("Two")))
                                .build(),
                            Show::new(move || show_sub.get(), || {
                                Sub::builder()
                                    .id("dyn-sub")
                                    .children(AnyView::new((
                                        SubTrigger::builder()
                                            .test_id("more")
                                            .children(AnyView::new(Text("More")))
                                            .build(),
                                        SubContent::builder()
                                            .test_id("sub1-content")
                                            .children(ChildrenFn::new(|| {
                                                AnyView::new(
                                                    Item::builder()
                                                        .test_id("sub-one")
                                                        .children(AnyView::new(Text("Sub One")))
                                                        .build(),
                                                )
                                            }))
                                            .build(),
                                    )))
                                    .build()
                            }),
                        ))
                    }))
                    .build(),
            )))
            .build()
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    let trigger = surface.store().find_by_test_id("cm-trigger").unwrap();
    let mut b = EventBatchBuf::new();
    b.push_context_menu(SurfaceId::ROOT, trigger, TimestampUs(1), 10.0, 10.0);
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(2), &mut headless).unwrap();

    // Hover SubTrigger -> opens sub1, then hover leaf `one` -> closes sub1.
    let more = surface.store().find_by_test_id("more").unwrap();
    let one = surface.store().find_by_test_id("one").unwrap();
    b.clear();
    b.push_pointer(ptr(more, InteractionEvent::PointerEnter, 10.0, 30.0, 2, NV_POINTER_TYPE_MOUSE));
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    assert!(surface.store().find_by_test_id("sub1-content").is_some());

    b.clear();
    b.push_pointer(ptr(one, InteractionEvent::PointerEnter, 10.0, 10.0, 3, NV_POINTER_TYPE_MOUSE));
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(4), &mut headless).unwrap();
    assert!(surface.store().find_by_test_id("sub1-content").is_none());

    // Unmount the Sub dynamically (disposes sub1's HoverCorridorController).
    let show_sub = show_slot.get().unwrap();
    surface.run_in_runtime(|| show_sub.set(false));
    surface.commit_to(FrameId(5), &mut headless).unwrap();
    assert!(surface.store().find_by_test_id("more").is_none());

    // Subsequent KeyDown on `one` and `cm-content` must never panic and must move roving cleanly.
    b.clear();
    b.push_key_down(KeyEventInput::new(SurfaceId::ROOT, one, TimestampUs(4), "ArrowDown"));
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(6), &mut headless).unwrap();
    let two = surface.store().find_by_test_id("two").unwrap();
    assert!(surface.store().try_row::<Interaction>(two).is_some_and(|i| i.autofocus()));

    let content = surface.store().find_by_test_id("cm-content").unwrap();
    b.clear();
    b.push_key_down(KeyEventInput::new(SurfaceId::ROOT, content, TimestampUs(5), "ArrowUp"));
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(7), &mut headless).unwrap();
    assert!(surface.store().try_row::<Interaction>(one).is_some_and(|i| i.autofocus()));
}

/// P1-3 regression: reactively disabling a pending sibling `SubTrigger` while the hover corridor
/// is armed evicts the pending hover so subsequent pointer motion outside the corridor never opens
/// the disabled submenu.
#[test]
fn disabling_pending_sibling_subtrigger_evicts_corridor_and_blocks_commit() {
    use std::cell::Cell;
    use std::rc::Rc;

    use nativeview_reactive::Signal;
    use nativeview_view::Prop;

    let dis_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let dis_cap = Rc::clone(&dis_slot);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let share_disabled = Signal::new(false);
        dis_cap.set(Some(share_disabled));
        Root::builder()
            .presentation(PresentationPolicy::CUSTOM)
            .children(AnyView::new((
                Trigger::builder()
                    .test_id("cm-trigger")
                    .children(AnyView::new(Text("File")))
                    .build(),
                Content::builder()
                    .test_id("cm-content")
                    .children(ChildrenFn::new(move || {
                        AnyView::new((
                            Sub::builder()
                                .id("export")
                                .children(AnyView::new((
                                    SubTrigger::builder()
                                        .test_id("export-trigger")
                                        .children(AnyView::new(Text("Export")))
                                        .build(),
                                    SubContent::builder()
                                        .test_id("export-sub-content")
                                        .children(ChildrenFn::new(|| {
                                            AnyView::new(
                                                Item::builder()
                                                    .test_id("export-pdf")
                                                    .children(AnyView::new(Text("PDF")))
                                                    .build(),
                                            )
                                        }))
                                        .build(),
                                )))
                                .build(),
                            Sub::builder()
                                .id("share")
                                .children(AnyView::new((
                                    SubTrigger::builder()
                                        .test_id("share-trigger")
                                        .disabled(Prop::Derived(Box::new(move || {
                                            share_disabled.get()
                                        })))
                                        .children(AnyView::new(Text("Share")))
                                        .build(),
                                    SubContent::builder()
                                        .test_id("share-sub-content")
                                        .children(ChildrenFn::new(|| {
                                            AnyView::new(
                                                Item::builder()
                                                    .test_id("share-copy")
                                                    .children(AnyView::new(Text("Copy Link")))
                                                    .build(),
                                            )
                                        }))
                                        .build(),
                                )))
                                .build(),
                        ))
                    }))
                    .build(),
            )))
            .build()
    });
    let mut headless = HeadlessBackend::new();
    open_menu_and_export(&mut surface, &mut headless);

    let export_trig = surface.store().find_by_test_id("export-trigger").unwrap();
    let share_trig = surface.store().find_by_test_id("share-trigger").unwrap();
    let content = surface.store().find_by_test_id("cm-content").unwrap();

    // Leave Export diagonally onto Share -> corridor armed with Share in pending_hover.
    let mut b = EventBatchBuf::new();
    b.push_pointer(ptr(export_trig, InteractionEvent::PointerLeave, 150.0, 128.0, 10_000, NV_POINTER_TYPE_MOUSE));
    b.push_pointer(ptr(share_trig, InteractionEvent::PointerEnter, 175.0, 155.0, 26_000, NV_POINTER_TYPE_MOUSE));
    surface.dispatch_events(b.as_validated());
    let _ = surface.poll_work(std::task::Waker::noop());
    surface.commit_to(FrameId(5), &mut headless).unwrap();
    assert!(surface.store().find_by_test_id("export-sub-content").is_some());
    assert!(surface.store().find_by_test_id("share-sub-content").is_none());

    // Reactively disable Share while it is queued in pending_hover!
    let share_disabled = dis_slot.get().unwrap();
    surface.run_in_runtime(|| share_disabled.set(true));
    let _ = surface.poll_work(std::task::Waker::noop());
    surface.commit_to(FrameId(6), &mut headless).unwrap();

    // Pointer moves outside corridor (straight backward) -> would commit pending_hover if not evicted!
    b.clear();
    b.push_pointer(ptr(content, InteractionEvent::PointerMove, 60.0, 155.0, 40_000, NV_POINTER_TYPE_MOUSE));
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(7), &mut headless).unwrap();
    assert!(
        surface.store().find_by_test_id("share-sub-content").is_none(),
        "disabled pending sibling submenu must NEVER open when corridor commits"
    );
    assert!(
        surface.store().find_by_test_id("export-sub-content").is_some(),
        "Export submenu stays intact after disabled pending sibling is evicted"
    );
}
