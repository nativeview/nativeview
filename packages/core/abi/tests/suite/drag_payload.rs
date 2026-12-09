//! Adversarial round-trip, bounds, rollback, and `ValidatedEvents` ingress tests for
//! `DragPayload`, `DragFileEntry`, and `NV_TABLE_DRAG_DROP` events.

use nativeview_abi::{
    DragDropEvent, DragEventInput, DragEventMeta, DragFileEntry, DragFileHandle, DragOutcomeFlags, DragPayload,
    DragSessionId, DragSourceKind, EventBatchBuf, EventFlags, EventValidationError, NodeId,
    NvEvent, RawEventBytes, SurfaceId, TimestampUs, ValidatedEvents, MAX_DRAG_FILES,
    MAX_DRAG_PAYLOAD_BYTES, NV_TABLE_DRAG_DROP,
};
use nativeview_codec::{ByteWriter, CodecError};

fn sample_payload() -> DragPayload {
    DragPayload {
        mime: "application/x-nv-card".to_owned(),
        text: Some("hello world".to_owned()),
        uris: vec!["file:///tmp/a.txt".to_owned(), "https://example.com".to_owned()],
        custom: vec![1, 2, 3, 4],
        files: vec![
            DragFileEntry {
                handle_id: DragFileHandle(7),
                name: "a.txt".to_owned(),
                path: Some("/tmp/a.txt".to_owned()),
                mime: "text/plain".to_owned(),
                size_bytes: 5,
            },
            DragFileEntry {
                handle_id: DragFileHandle::NONE,
                name: "b.bin".to_owned(),
                path: None,
                mime: "application/octet-stream".to_owned(),
                size_bytes: 4096,
            },
        ],
    }
}

#[test]
fn encode_bounded_matches_encoded_len_and_rolls_back_without_growing_on_overflow() {
    let sample = sample_payload();
    let bytes = sample.encode_to_vec_bounded().expect("sample encodes");
    assert_eq!(bytes.len(), sample.encoded_len());
    let decoded = DragPayload::decode_bounded(&bytes).expect("sample decodes");
    assert_eq!(decoded, sample);

    // Pre-populated ByteWriter must stay completely untouched when overflow is rejected.
    let mut w = ByteWriter::with_capacity(16);
    w.write_u32(0xDEADBEEF);
    let len_before = w.len();
    let cap_before = w.as_slice().len();

    let oversized = DragPayload {
        custom: vec![0xAA; MAX_DRAG_PAYLOAD_BYTES],
        ..Default::default()
    };
    let err = oversized.encode_bounded(&mut w).unwrap_err();
    assert!(matches!(err, CodecError::LenOverflow { max, .. } if max == MAX_DRAG_PAYLOAD_BYTES));
    assert_eq!(w.len(), len_before, "writer must not be partially mutated on byte overflow");
    assert_eq!(w.as_slice().len(), cap_before);

    let mut too_many_files = DragPayload::default();
    too_many_files.files.resize_with(MAX_DRAG_FILES + 1, DragFileEntry::default);
    assert!(matches!(
        too_many_files.encode_bounded(&mut w),
        Err(CodecError::LenOverflow { len, max }) if len == MAX_DRAG_FILES + 1 && max == MAX_DRAG_FILES
    ));
    assert_eq!(w.len(), len_before);

    let mut too_many_uris = DragPayload::default();
    too_many_uris.uris.resize(MAX_DRAG_FILES + 1, "x".to_owned());
    assert!(matches!(
        too_many_uris.encode_bounded(&mut w),
        Err(CodecError::LenOverflow { len, max }) if len == MAX_DRAG_FILES + 1 && max == MAX_DRAG_FILES
    ));
    assert_eq!(w.len(), len_before);
}

#[test]
fn decode_bounded_and_decode_into_reject_truncation_trailing_utf8_and_caps() {
    let sample = sample_payload();
    let encoded = sample.encode_to_vec_bounded().expect("encode sample");

    // Empty slice clears target cleanly.
    let mut reused = sample.clone();
    DragPayload::decode_into(&[], &mut reused).expect("empty clears");
    assert!(reused.is_empty());

    // Reusing buffers decodes accurately.
    DragPayload::decode_into(&encoded, &mut reused).expect("decode_into");
    assert_eq!(reused, sample);

    // Every non-empty truncation cut must fail cleanly without panicking.
    for cut in 1..encoded.len() {
        assert!(
            DragPayload::decode_bounded(&encoded[..cut]).is_err(),
            "truncated payload at cut={cut} must fail"
        );
    }

    // Trailing bytes must fail.
    let mut trailing = encoded.clone();
    trailing.push(0);
    assert!(DragPayload::decode_bounded(&trailing).is_err());

    // Invalid UTF-8 in `mime` (bytes 4..4+mime.len()) must fail.
    let mut bad_utf8 = encoded.clone();
    bad_utf8[4] = 0xFF;
    assert!(DragPayload::decode_bounded(&bad_utf8).is_err());

    // Payload exceeding MAX_DRAG_PAYLOAD_BYTES must fail at ingress.
    let giant = vec![0u8; MAX_DRAG_PAYLOAD_BYTES + 1];
    assert!(matches!(
        DragPayload::decode_bounded(&giant),
        Err(CodecError::LenOverflow { max, .. }) if max == MAX_DRAG_PAYLOAD_BYTES
    ));

    // Crafted wire payload claiming > MAX_DRAG_FILES URIs or files must fail.
    let mut crafted_uris = ByteWriter::with_capacity(64);
    crafted_uris.write_str("").unwrap();
    crafted_uris.write_u8(0); // text = None
    crafted_uris.write_u32((MAX_DRAG_FILES + 1) as u32);
    assert!(DragPayload::decode_bounded(crafted_uris.as_slice()).is_err());

    let mut crafted_files = ByteWriter::with_capacity(64);
    crafted_files.write_str("").unwrap();
    crafted_files.write_u8(0); // text = None
    crafted_files.write_u32(0); // uris = []
    crafted_files.write_u32(0); // custom = []
    crafted_files.write_u32((MAX_DRAG_FILES + 1) as u32);
    assert!(DragPayload::decode_bounded(crafted_files.as_slice()).is_err());
}

#[test]
fn validated_events_enforces_drag_payload_bounds_and_hot_event_zero_bytes() {
    let payload_bytes = sample_payload().encode_to_vec_bounded().expect("encode");
    let meta = DragEventMeta {
        session_id: DragSessionId(3),
        source_kind: DragSourceKind::Internal,
        drop_effect: 1,
        allowed_effects: 0x07,
        outcome_flags: DragOutcomeFlags::EMPTY,
        source_node: NodeId::from_raw_or_null(9),
        item_count: 2,
    };

    // Valid DragStart, DragEnter, and Drop pass validation.
    let mut buf = EventBatchBuf::with_capacity(3, payload_bytes.len() * 3);
    for kind in [DragDropEvent::DragStart, DragDropEvent::DragEnter, DragDropEvent::Drop] {
        buf.try_push_drag_event(
            kind,
            DragEventInput {
                surface: SurfaceId::ROOT,
                node: NodeId::from_raw_or_null(5),
                timestamp: TimestampUs(10),
                x: 12.0,
                y: 34.0,
                meta,
                flags: EventFlags::EMPTY,
            },
            &payload_bytes,
        )
        .expect("allowed payload event");
    }
    let validated = ValidatedEvents::validate(buf.events(), buf.bytes()).expect("valid batch");
    assert_eq!(validated.len(), 3);

    // Hot events carrying non-empty bytes are rejected by both EventBatchBuf and ValidatedEvents.
    for hot_kind in [
        DragDropEvent::DragMove,
        DragDropEvent::DragOver,
        DragDropEvent::DragLeave,
    ] {
        let mut bad_buf = EventBatchBuf::with_capacity(1, 0);
        assert!(matches!(
            bad_buf.try_push_drag_event(
                hot_kind,
                DragEventInput {
                    surface: SurfaceId::ROOT,
                    node: NodeId::from_raw_or_null(5),
                    timestamp: TimestampUs(11),
                    x: 1.0,
                    y: 2.0,
                    meta,
                    flags: EventFlags::EMPTY,
                },
                &payload_bytes,
            ),
            Err(EventValidationError::UnexpectedDragPayload { .. })
        ));

        let mut raw = NvEvent::new(
            NV_TABLE_DRAG_DROP,
            SurfaceId::ROOT,
            NodeId::from_raw_or_null(5),
            TimestampUs(11),
            hot_kind.event_id(),
        );
        raw.bytes = RawEventBytes {
            offset: nativeview_abi::ArenaOffset(0),
            len: nativeview_abi::ByteLen(payload_bytes.len() as u32),
        };
        assert!(matches!(
            ValidatedEvents::validate(&[raw], &payload_bytes),
            Err(EventValidationError::UnexpectedDragPayload { .. })
        ));
    }

    // Oversized Drop payload is rejected by ValidatedEvents with DragPayloadTooLarge.
    let big_arena = vec![0u8; MAX_DRAG_PAYLOAD_BYTES + 1];
    let mut big_ev = NvEvent::new(
        NV_TABLE_DRAG_DROP,
        SurfaceId::ROOT,
        NodeId::from_raw_or_null(5),
        TimestampUs(12),
        DragDropEvent::Drop.event_id(),
    );
    big_ev.bytes = RawEventBytes {
        offset: nativeview_abi::ArenaOffset(0),
        len: nativeview_abi::ByteLen(big_arena.len() as u32),
    };
    assert!(matches!(
        ValidatedEvents::validate(&[big_ev], &big_arena),
        Err(EventValidationError::DragPayloadTooLarge { len, max, .. })
            if len == MAX_DRAG_PAYLOAD_BYTES + 1 && max == MAX_DRAG_PAYLOAD_BYTES
    ));
}
