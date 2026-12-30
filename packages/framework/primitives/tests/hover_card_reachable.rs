//! Headless `hover_card` / `tooltip` stay reachable: leaving the trigger toward the content keeps
//! it open, moving away closes it, touch contacts never hover, and the content sits in the hint
//! overlay layer (opening it never closes a popover).

use nativeview_abi::{
    EventBatchBuf, FrameId, InteractionEvent, LayoutEventInput, NV_POINTER_TYPE_MOUSE,
    NV_POINTER_TYPE_TOUCH, NodeId, PointerEventInput, SurfaceId, TimestampUs,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_primitives::{hover_card, tooltip};
use nativeview_tables::tables::{AriaRole, Overlay, OverlayFlags, OverlayLayer};
use nativeview_tables::test_id::TestIdExt;
use nativeview_view::{AnyView, ChildrenFn, Node, ReactiveSurface, Text};

fn ptr(
    node: NodeId,
    event: InteractionEvent,
    x: f32,
    y: f32,
    ts_us: u64,
    ty: u8,
) -> PointerEventInput {
    PointerEventInput {
        pointer_type: ty,
        ..PointerEventInput::at(SurfaceId::ROOT, node, TimestampUs(ts_us), event, x, y)
    }
}

fn card_surface() -> ReactiveSurface {
    ReactiveSurface::new(SurfaceId::ROOT, || {
        Node::new()
            .child(
                hover_card::Root::builder()
                    .open_delay_ms(0)
                    .children(AnyView::new((
                        hover_card::Trigger::builder()
                            .test_id("hc-trigger")
                            .children(AnyView::new(Text("@author")))
                            .build(),
                        hover_card::Content::builder()
                            .test_id("hc-content")
                            .children(ChildrenFn::new(|| AnyView::new(Text("Author bio"))))
                            .build(),
                    )))
                    .build(),
            )
            .child(Node::new().test_id("bg").child(Text("Body")))
    })
}

fn dispatch(
    surface: &mut ReactiveSurface,
    headless: &mut HeadlessBackend,
    frame: u64,
    events: &[PointerEventInput],
) {
    let mut b = EventBatchBuf::new();
    for e in events {
        b.push_pointer(*e);
    }
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(frame), headless).expect("commit");
}

fn layout(
    surface: &mut ReactiveSurface,
    headless: &mut HeadlessBackend,
    frame: u64,
    rects: &[(NodeId, [f32; 4])],
) {
    let mut b = EventBatchBuf::new();
    for &(node, [x, y, width, height]) in rects {
        b.push_layout(LayoutEventInput {
            surface: SurfaceId::ROOT,
            node,
            timestamp: TimestampUs(2_000),
            x,
            y,
            width,
            height,
        });
    }
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(frame), headless).expect("commit");
}

#[test]
fn hover_card_stays_open_across_the_gap_and_closes_when_moving_away() {
    let mut surface = card_surface();
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();
    let trig = surface.store().find_by_test_id("hc-trigger").unwrap();
    let bg = surface.store().find_by_test_id("bg").unwrap();
    const M: u8 = NV_POINTER_TYPE_MOUSE;

    dispatch(
        &mut surface,
        &mut headless,
        2,
        &[ptr(
            trig,
            InteractionEvent::PointerEnter,
            210.0,
            44.0,
            1_000,
            M,
        )],
    );
    let card = surface
        .store()
        .find_by_test_id("hc-content")
        .expect("opens on hover");

    // Hint layer + light dismiss: never closes an open popover, an outside press closes it.
    let ov = surface.store().row::<Overlay>(card);
    assert_eq!(ov.layer(), OverlayLayer::Hint);
    assert!(ov.options().contains(
        OverlayFlags::OPEN | OverlayFlags::LIGHT_DISMISS | OverlayFlags::CLOSE_ON_ESCAPE
    ));
    assert_eq!(
        surface
            .store()
            .try_row::<nativeview_tables::tables::Accessibility>(card)
            .and_then(|a| a.role()),
        Some(AriaRole::Dialog)
    );

    layout(
        &mut surface,
        &mut headless,
        3,
        &[
            (trig, [180.0, 30.0, 80.0, 28.0]),
            (card, [100.0, 72.0, 280.0, 160.0]),
        ],
    );

    // Before: the trigger's PointerLeave closed the card at once.
    dispatch(
        &mut surface,
        &mut headless,
        4,
        &[
            ptr(trig, InteractionEvent::PointerLeave, 210.0, 58.0, 10_000, M),
            ptr(bg, InteractionEvent::PointerMove, 165.0, 66.0, 26_000, M),
        ],
    );
    assert!(
        surface.store().find_by_test_id("hc-content").is_some(),
        "diagonal travel keeps it open"
    );

    dispatch(
        &mut surface,
        &mut headless,
        5,
        &[ptr(
            card,
            InteractionEvent::PointerEnter,
            150.0,
            90.0,
            40_000,
            M,
        )],
    );
    assert!(
        surface.store().find_by_test_id("hc-content").is_some(),
        "inside the card"
    );

    dispatch(
        &mut surface,
        &mut headless,
        6,
        &[
            ptr(card, InteractionEvent::PointerLeave, 150.0, 72.0, 50_000, M),
            ptr(trig, InteractionEvent::PointerEnter, 200.0, 50.0, 55_000, M),
            ptr(trig, InteractionEvent::PointerLeave, 210.0, 30.0, 60_000, M),
            ptr(bg, InteractionEvent::PointerMove, 210.0, 10.0, 70_000, M),
        ],
    );
    assert!(
        surface.store().find_by_test_id("hc-content").is_none(),
        "moving away closes at once"
    );
}

#[test]
fn touch_contacts_never_open_by_hover() {
    let mut surface = card_surface();
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();
    let trig = surface.store().find_by_test_id("hc-trigger").unwrap();
    dispatch(
        &mut surface,
        &mut headless,
        2,
        &[ptr(
            trig,
            InteractionEvent::PointerEnter,
            210.0,
            44.0,
            1_000,
            NV_POINTER_TYPE_TOUCH,
        )],
    );
    assert!(surface.store().find_by_test_id("hc-content").is_none());
}

#[test]
fn tooltip_content_is_a_hint_without_light_dismiss() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        tooltip::Root::builder()
            .default_open(true)
            .children(AnyView::new((
                tooltip::Trigger::builder()
                    .test_id("t-trigger")
                    .children(AnyView::new(Text("?")))
                    .build(),
                tooltip::Content::builder()
                    .test_id("t-content")
                    .children(ChildrenFn::new(|| AnyView::new(Text("Help"))))
                    .build(),
            )))
            .build()
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();
    let tip = surface.store().find_by_test_id("t-content").unwrap();
    let ov = surface.store().row::<Overlay>(tip);
    assert_eq!(ov.layer(), OverlayLayer::Hint);
    assert!(!ov.options().contains(OverlayFlags::LIGHT_DISMISS));
}
