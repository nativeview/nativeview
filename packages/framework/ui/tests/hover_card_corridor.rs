//! TDD integration test proving `HoverCard` tracks out-of-flow gap `PointerMove` events via
//! `use_root_pointer_move` (bubbling from unrelated background siblings to `NodeId::ROOT`).

#![cfg(feature = "overlays")]

use nativeview_abi::{
    EventBatchBuf, FrameId, InteractionEvent, LayoutEventInput, PointerEventInput, SurfaceId,
    TimestampUs, NV_POINTER_TYPE_MOUSE,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_tables::test_id::TestIdExt;
use nativeview_ui::prelude::*;
use nativeview_view::{AnyView, ChildrenFn, Node, ReactiveSurface, Text};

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

#[test]
fn hover_card_corridor_tracks_pointer_move_over_unrelated_background_sibling() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        Node::new()
            .test_id("page-bg")
            .child(
                HoverCard::builder()
                    .test_id("hc")
                    .open_delay_ms(0)
                    .close_delay_ms(160)
                    .trigger(AnyView::new(Text("Author")))
                    .children(ChildrenFn::new(|| AnyView::new(Text("Author bio"))))
                    .build(),
            )
            .child(Node::new().test_id("unrelated-sibling").child(Text("Body")))
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    // Open HoverCard immediately (open_delay_ms = 0) by hovering trigger.
    let trig = surface.store().find_by_test_id("hc-trigger").unwrap();
    let bg = surface.store().find_by_test_id("unrelated-sibling").unwrap();
    let mut b = EventBatchBuf::new();
    b.push_pointer(ptr(trig, InteractionEvent::PointerEnter, 210.0, 44.0, 1_000));
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(2), &mut headless).unwrap();

    let card = surface
        .store()
        .find_by_test_id("hc-content")
        .expect("HoverCard should open on trigger enter");
    // Hint layer: opening the card never closes an open popover; an outside press still does.
    let ov = surface.store().row::<nativeview_tables::tables::Overlay>(card);
    assert_eq!(ov.layer(), nativeview_tables::tables::OverlayLayer::Hint);
    assert!(ov.options().contains(nativeview_tables::tables::OverlayFlags::LIGHT_DISMISS));

    // Supply layout rects: trigger above (180, 30, 80, 28), wide card below (100, 72, 280, 160).
    let mut b = EventBatchBuf::new();
    b.push_layout(LayoutEventInput {
        surface: SurfaceId::ROOT,
        node: trig,
        timestamp: TimestampUs(2_000),
        x: 180.0,
        y: 30.0,
        width: 80.0,
        height: 28.0,
    });
    b.push_layout(LayoutEventInput {
        surface: SurfaceId::ROOT,
        node: card,
        timestamp: TimestampUs(2_000),
        x: 100.0,
        y: 72.0,
        width: 280.0,
        height: 160.0,
    });
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(3), &mut headless).unwrap();

    // Leave trigger downward into the gap over `unrelated-sibling` heading diagonally to card.
    let mut b = EventBatchBuf::new();
    b.push_pointer(ptr(trig, InteractionEvent::PointerLeave, 210.0, 58.0, 10_000));
    b.push_pointer(ptr(bg, InteractionEvent::PointerMove, 165.0, 66.0, 26_000));
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(4), &mut headless).unwrap();
    assert!(
        surface.store().find_by_test_id("hc-content").is_some(),
        "HoverCard must stay open while moving diagonally across gap over background sibling"
    );

    // Move UP (away from card) over `unrelated-sibling` -> root PointerMove closes immediately!
    let mut b = EventBatchBuf::new();
    b.push_pointer(ptr(bg, InteractionEvent::PointerMove, 165.0, 12.0, 42_000));
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(5), &mut headless).unwrap();
    assert!(
        surface.store().find_by_test_id("hc-content").is_none(),
        "HoverCard must close immediately when moving away over background sibling"
    );
}
