//! TDD integration tests for compound `menu::{Sub, SubTrigger, SubContent}` with `HoverCorridor`.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, LayoutEventInput, PointerEventInput,
    SurfaceId, TimestampUs, NV_POINTER_TYPE_MOUSE,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_primitives::menu::{Content, Item, Root, Sub, SubContent, SubTrigger, Trigger};
use nativeview_tables::test_id::TestIdExt;
use nativeview_view::{AnyView, ChildrenFn, ReactiveSurface, Text};

fn ptr(
    node: nativeview_abi::NodeId,
    event: InteractionEvent,
    x: f32,
    y: f32,
    ts_us: u64,
) -> PointerEventInput {
    PointerEventInput {
        pointer_type: NV_POINTER_TYPE_MOUSE,
        ..PointerEventInput::at(SurfaceId::ROOT, node, TimestampUs(ts_us), event, x, y)
    }
}

fn build_menu(picked: Rc<RefCell<Vec<&'static str>>>) -> ReactiveSurface {
    ReactiveSurface::new(SurfaceId::ROOT, move || {
        let picked = Rc::clone(&picked);
        Root::builder()
            .default_open(true)
            .children(AnyView::new((
                Trigger::builder()
                    .test_id("m-trigger")
                    .children(AnyView::new(Text("Actions")))
                    .build(),
                Content::builder()
                    .test_id("m-content")
                    .children(ChildrenFn::new(move || {
                        let picked = Rc::clone(&picked);
                        AnyView::new((
                            Sub::builder()
                                .id("export")
                                .children(AnyView::new((
                                    SubTrigger::builder()
                                        .test_id("m-export-trigger")
                                        .children(AnyView::new(Text("Export")))
                                        .build(),
                                    SubContent::builder()
                                        .test_id("m-export-sub")
                                        .children(ChildrenFn::new(move || {
                                            let picked = Rc::clone(&picked);
                                            AnyView::new(
                                                Item::builder()
                                                    .test_id("m-export-pdf")
                                                    .on_select(move |()| {
                                                        picked.borrow_mut().push("pdf");
                                                    })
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
                                        .test_id("m-share-trigger")
                                        .children(AnyView::new(Text("Share")))
                                        .build(),
                                    SubContent::builder()
                                        .test_id("m-share-sub")
                                        .children(ChildrenFn::new(|| {
                                            AnyView::new(
                                                Item::builder()
                                                    .test_id("m-share-link")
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
    })
}

#[test]
fn menu_submenu_corridor_holds_diagonal_and_switches_on_straight_down_or_click() {
    let picked = Rc::new(RefCell::new(Vec::new()));
    let mut surface = build_menu(Rc::clone(&picked));
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    // Hover Export -> opens Export submenu.
    let export_trig = surface.store().find_by_test_id("m-export-trigger").unwrap();
    let mut b = EventBatchBuf::new();
    b.push_pointer(ptr(export_trig, InteractionEvent::PointerEnter, 140.0, 116.0, 1_000));
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(2), &mut headless).unwrap();

    let export_sub = surface
        .store()
        .find_by_test_id("m-export-sub")
        .expect("Export submenu opens on hover");

    // Supply layout rects.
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
    surface.commit_to(FrameId(3), &mut headless).unwrap();

    // Diagonal cross over Share -> Export stays open!
    let share_trig = surface.store().find_by_test_id("m-share-trigger").unwrap();
    let mut b = EventBatchBuf::new();
    b.push_pointer(ptr(export_trig, InteractionEvent::PointerLeave, 150.0, 128.0, 10_000));
    b.push_pointer(ptr(share_trig, InteractionEvent::PointerEnter, 175.0, 155.0, 26_000));
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(4), &mut headless).unwrap();

    assert!(surface.store().find_by_test_id("m-export-sub").is_some());
    assert!(surface.store().find_by_test_id("m-share-sub").is_none());

    // Full click (PointerDown + Press) on Share inside corridor -> immediate switch and STAYS open!
    let mut b = EventBatchBuf::new();
    b.push_pointer(PointerEventInput {
        buttons: 1,
        flags: EventFlags::EMPTY,
        ..ptr(share_trig, InteractionEvent::PointerDown, 175.0, 155.0, 30_000)
    });
    b.push_press(SurfaceId::ROOT, share_trig, TimestampUs(35_000), 175.0, 155.0);
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(5), &mut headless).unwrap();

    assert!(surface.store().find_by_test_id("m-share-sub").is_some());
    assert!(surface.store().find_by_test_id("m-export-sub").is_none());
}
