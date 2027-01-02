// region: capture
use nativeview_ink::{
    InkDocument, InkPoint, InkRect, InkSession, PointerKind, SvgExportOptions,
};

fn draw_signature() -> InkDocument {
    let mut session = InkSession::new(320.0, 120.0);
    session.begin(1, PointerKind::Pen, InkPoint::new(20.0, 72.0, 0, Some(0.25)), None);
    session.extend(1, PointerKind::Pen, InkPoint::new(90.0, 44.0, 16_000, Some(0.75)));
    session.extend(1, PointerKind::Pen, InkPoint::new(180.0, 68.0, 32_000, Some(0.45)));
    session.end(1);

    let trimmed = session.trim(4.0);
    let _fitted = trimmed.scale_to_box(InkRect::new(0.0, 0.0, 200.0, 80.0), true);
    let _svg = trimmed.to_svg(&SvgExportOptions {
        use_current_color: true,
        ..SvgExportOptions::default()
    });
    trimmed
}
// endregion: capture

// region: replay_and_codec
use nativeview_ink::InkBinaryEncoding;

fn roundtrip_and_replay(doc: &InkDocument) {
    let half = doc.total_duration_us() / 2;
    let partial = doc.replay_at(half);
    assert!(!partial.is_empty());

    let exact_bytes = doc.encode().expect("encode exact");
    let decoded = InkDocument::decode(&exact_bytes).expect("decode exact");
    assert_eq!(decoded, *doc);

    let compact_bytes = doc.encode_with(InkBinaryEncoding::Compact).expect("encode compact");
    assert!(compact_bytes.len() <= exact_bytes.len());
}
// endregion: replay_and_codec

// region: events
use nativeview_abi::{
    EventBatchBuf, InteractionEvent, NodeId, NvEvent, NvPointerExt, NvPointerSample,
    PointerEventInput, SurfaceId, TimestampUs, NV_POINTER_TYPE_PEN,
};
use nativeview_ink::InkEventOutcome;

fn route_coalesced_events() {
    let mut session = InkSession::new(320.0, 120.0);
    let mut batch = EventBatchBuf::new();
    let down = NvEvent::pointer(PointerEventInput {
        pointer_id: 7,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_PEN,
        primary: true,
        ..PointerEventInput::at(
            SurfaceId::ROOT,
            NodeId::ROOT,
            TimestampUs(1_000),
            InteractionEvent::PointerDown,
            10.0,
            20.0,
        )
    });
    let _ = batch.try_push_pointer(
        down,
        Some(NvPointerExt { pressure: 0.4, ..NvPointerExt::default() }),
        &[],
    );
    let mv = NvEvent::pointer(PointerEventInput {
        pointer_id: 7,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_PEN,
        primary: true,
        ..PointerEventInput::at(
            SurfaceId::ROOT,
            NodeId::ROOT,
            TimestampUs(17_000),
            InteractionEvent::PointerMove,
            30.0,
            24.0,
        )
    });
    let coalesced = [
        NvPointerSample { timestamp: TimestampUs(9_000), x: 20.0, y: 22.0, pressure: 0.6, _pad: 0 },
        NvPointerSample { timestamp: TimestampUs(17_000), x: 30.0, y: 24.0, pressure: 0.7, _pad: 0 },
    ];
    let _ = batch.try_push_pointer(
        mv,
        Some(NvPointerExt { pressure: 0.7, ..NvPointerExt::default() }),
        &coalesced,
    );
    let validated = batch.as_validated();
    assert_eq!(
        session.handle_event(&validated.get(0).expect("down event")),
        InkEventOutcome::Began
    );
    assert!(matches!(
        session.handle_event(&validated.get(1).expect("move event")),
        InkEventOutcome::Extended(_)
    ));
}
// endregion: events

// region: canvas
#[cfg(feature = "canvas")]
fn paint_to_draw_list(doc: &InkDocument) {
    use nativeview_canvas::DrawListRecorder;

    let mut recorder = DrawListRecorder::new();
    doc.paint_canvas(&mut recorder);
    let draw_list = recorder.finish();
    assert!(!draw_list.is_empty());
}
// endregion: canvas

fn main() {
    let doc = draw_signature();
    roundtrip_and_replay(&doc);
    route_coalesced_events();
    #[cfg(feature = "canvas")]
    paint_to_draw_list(&doc);
}
