//! Raw pointer samples, `isPrimary`, and `NvPointerExt` ingress validation.

use crate::id::{EventFlags, NodeId, SurfaceId, TimestampUs};

use super::{
    pointer_word3, EventBatchBuf, EventValidationError, InteractionEvent, NvEvent, NvPointerExt,
    NvPointerSample, PointerEventInput, ValidatedEvents, NV_POINTER_EXT_SIZE,
    NV_POINTER_MAX_COALESCED, NV_POINTER_PRIMARY_BIT, NV_POINTER_SAMPLE_SIZE, NV_POINTER_TYPE_PEN,
    NV_POINTER_TYPE_TOUCH, NV_TABLE_INTERACTION,
};

const S: SurfaceId = SurfaceId::ROOT;

fn pointer_event(kind: InteractionEvent, node: u32, word3: u32, flags: EventFlags) -> NvEvent {
    NvEvent::new(NV_TABLE_INTERACTION, S, NodeId::from_raw_or_null(node), TimestampUs(1), kind.event_id())
        .with_flags(flags)
        .with_payload([1f32.to_bits(), 2f32.to_bits(), 7, word3, 0, 0])
}

fn validate_one(ev: NvEvent, bytes: &[u8]) -> Result<(), EventValidationError> {
    let mut ev = ev;
    ev.bytes = crate::event::RawEventBytes::new(crate::id::ArenaOffset(0), crate::id::ByteLen(bytes.len() as u32));
    ValidatedEvents::validate(core::slice::from_ref(&ev), bytes).map(|_| ())
}

fn ext() -> NvPointerExt {
    NvPointerExt { pressure: 0.5, tangential_pressure: -0.25, tilt_x: 30.0, tilt_y: -45.0, twist: 90.0, width: 4.0, height: 6.0, coalesced_count: 0 }
}

#[test]
fn word3_packs_buttons_type_and_primary() {
    assert_eq!(pointer_word3(0b101, NV_POINTER_TYPE_TOUCH, true), 0b101 | (2 << 16) | NV_POINTER_PRIMARY_BIT);
    assert_eq!(pointer_word3(u16::MAX, NV_POINTER_TYPE_PEN, false), 0xFFFF | (1 << 16));
}

#[test]
fn pointer_payload_rejects_unknown_type_reserved_bits_and_non_finite_position() {
    let ok = pointer_event(InteractionEvent::PointerMove, 3, pointer_word3(1, NV_POINTER_TYPE_TOUCH, true), EventFlags::EMPTY);
    assert_eq!(validate_one(ok, &[]), Ok(()));
    for word3 in [3 << 16, 1 << 25, 1 << 31] {
        let ev = pointer_event(InteractionEvent::PointerDown, 3, word3, EventFlags::EMPTY);
        assert_eq!(validate_one(ev, &[]), Err(EventValidationError::InvalidPointer { index: 0 }), "{word3:#x}");
    }
    let mut nan = ok;
    nan.payload[0] = f32::NAN.to_bits();
    assert_eq!(validate_one(nan, &[]), Err(EventValidationError::InvalidPointer { index: 0 }));
    // Non-pointer kinds keep their own payloads (Press carries no word3; Wheel carries deltas).
    let wheel = NvEvent::new(NV_TABLE_INTERACTION, S, NodeId::from_raw_or_null(3), TimestampUs(1), InteractionEvent::Wheel.event_id())
        .with_payload([0, 0, 0, u32::MAX, 0, 0]);
    assert_eq!(validate_one(wheel, &[]), Ok(()));
}

#[test]
fn raw_pointer_must_be_untargeted_and_a_sample_kind() {
    let w3 = pointer_word3(1, NV_POINTER_TYPE_TOUCH, false);
    for kind in [InteractionEvent::PointerDown, InteractionEvent::PointerMove, InteractionEvent::PointerUp, InteractionEvent::PointerCancel, InteractionEvent::PointerLeave] {
        assert_eq!(validate_one(pointer_event(kind, 0, w3, EventFlags::RAW_POINTER), &[]), Ok(()), "{kind:?}");
    }
    let targeted = pointer_event(InteractionEvent::PointerDown, 5, w3, EventFlags::RAW_POINTER);
    assert_eq!(validate_one(targeted, &[]), Err(EventValidationError::InvalidPointer { index: 0 }));
    for kind in [InteractionEvent::PointerEnter, InteractionEvent::GotPointerCapture, InteractionEvent::LostPointerCapture] {
        assert_eq!(validate_one(pointer_event(kind, 0, w3, EventFlags::RAW_POINTER), &[]), Err(EventValidationError::InvalidPointer { index: 0 }), "{kind:?}");
    }
    let press = NvEvent::new(NV_TABLE_INTERACTION, S, NodeId::NULL, TimestampUs(1), InteractionEvent::Press.event_id())
        .with_flags(EventFlags::RAW_POINTER);
    assert_eq!(validate_one(press, &[]), Err(EventValidationError::InvalidPointer { index: 0 }));
}

#[test]
fn pointer_ext_round_trips_with_coalesced_samples() {
    let samples = [
        NvPointerSample { timestamp: TimestampUs(200), x: 1.0, y: 2.0, pressure: 0.2, _pad: 0 },
        NvPointerSample { timestamp: TimestampUs(600), x: 3.0, y: 4.0, pressure: 0.4, _pad: 0 },
    ];
    let mut buf = EventBatchBuf::new();
    buf.try_push_pointer_raw_ext(nativeview_abi::RawPointerInput { surface: S, timestamp: TimestampUs(600), event: InteractionEvent::PointerMove, x: 5.0, y: 6.0, pointer_id: 11, buttons: 1, pointer_type: NV_POINTER_TYPE_PEN, flags: EventFlags::MOD_SHIFT }, Some(ext()), &samples)
        .expect("valid ext");
    let reversed = [samples[1], samples[0]];
    let mut bad = EventBatchBuf::new();
    for (ts, s) in [(600, &reversed[..]), (599, &samples[..])] {
        assert!(
            bad.try_push_pointer_raw_ext(
                nativeview_abi::RawPointerInput {
                    surface: S,
                    timestamp: TimestampUs(ts),
                    event: InteractionEvent::PointerMove,
                    x: 5.0,
                    y: 6.0,
                    pointer_id: 11,
                    buttons: 1,
                    pointer_type: NV_POINTER_TYPE_PEN,
                    flags: EventFlags::EMPTY,
                },
                Some(ext()),
                s,
            )
            .is_err(),
            "coalesced samples are oldest first and never newer than the event (ts {ts})"
        );
    }
    buf.push_pointer_raw(nativeview_abi::RawPointerInput { surface: S, timestamp: TimestampUs(10), event: InteractionEvent::PointerUp, x: 5.0, y: 6.0, pointer_id: 11, buttons: 0, pointer_type: NV_POINTER_TYPE_PEN, flags: EventFlags::POINTER_EXT });
    let wire = buf.to_wire_bytes();
    let decoded = EventBatchBuf::decode_wire(&wire).expect("wire decode");
    let v = decoded.as_validated();
    let mv = v.get(0).unwrap();
    assert!(mv.is_raw_pointer() && mv.node().is_null() && !mv.is_primary() && mv.shift());
    assert_eq!(mv.pointer_type(), NV_POINTER_TYPE_PEN);
    assert_eq!(mv.bytes().len(), NV_POINTER_EXT_SIZE + 2 * NV_POINTER_SAMPLE_SIZE);
    assert_eq!(mv.pointer_ext(), Some(NvPointerExt { coalesced_count: 2, ..ext() }));
    assert_eq!(mv.coalesced_sample(1), Some(samples[1]));
    assert_eq!(mv.coalesced_sample(2), None);
    // A stray POINTER_EXT flag without a record is stripped by the builder.
    let up = v.get(1).unwrap();
    assert!(up.is_raw_pointer() && up.pointer_ext().is_none() && up.bytes().is_empty());
}

#[test]
fn pointer_ext_rejects_bad_length_range_and_framing() {
    let w3 = pointer_word3(1, NV_POINTER_TYPE_PEN, true);
    let flags = EventFlags::POINTER_EXT;
    let good = ext().to_le_bytes();
    assert_eq!(validate_one(pointer_event(InteractionEvent::PointerDown, 4, w3, flags), &good), Ok(()));
    let err = Err(EventValidationError::InvalidPointerExt { index: 0 });
    assert_eq!(validate_one(pointer_event(InteractionEvent::PointerDown, 4, w3, flags), &good[..31]), err);
    let mut longer = good.to_vec();
    longer.extend_from_slice(&[0; NV_POINTER_SAMPLE_SIZE]);
    assert_eq!(validate_one(pointer_event(InteractionEvent::PointerDown, 4, w3, flags), &longer), err);
    for bad in [
        NvPointerExt { pressure: 1.5, ..ext() },
        NvPointerExt { tilt_x: f32::NAN, ..ext() },
        NvPointerExt { twist: 360.0, ..ext() },
        NvPointerExt { width: -1.0, ..ext() },
        NvPointerExt { coalesced_count: NV_POINTER_MAX_COALESCED + 1, ..ext() },
    ] {
        assert_eq!(validate_one(pointer_event(InteractionEvent::PointerDown, 4, w3, flags), &bad.to_le_bytes()), err, "{bad:?}");
    }
    let mut bad_sample = NvPointerExt { coalesced_count: 1, ..ext() }.to_le_bytes().to_vec();
    bad_sample.extend_from_slice(&NvPointerSample { x: f32::INFINITY, ..NvPointerSample::default() }.to_le_bytes());
    assert_eq!(validate_one(pointer_event(InteractionEvent::PointerDown, 4, w3, flags), &bad_sample), err);
    let clash = flags.union(EventFlags::UTF8_BYTES);
    assert_eq!(validate_one(pointer_event(InteractionEvent::PointerDown, 4, w3, clash), &good), err);
    let mut too_many = EventBatchBuf::new();
    let samples = [NvPointerSample::default(); NV_POINTER_MAX_COALESCED as usize + 1];
    assert!(too_many
        .try_push_pointer_raw_ext(
            nativeview_abi::RawPointerInput {
                pointer_id: 1,
                ..nativeview_abi::RawPointerInput::at(
                    S,
                    TimestampUs(1),
                    InteractionEvent::PointerMove,
                    0.0,
                    0.0,
                )
            },
            Some(ext()),
            &samples,
        )
        .is_err());
    assert!(too_many.is_empty());
}

#[test]
fn targeted_pointer_record_carries_primary_norm_and_ext() {
    let node = NodeId::from_raw_or_null(4);
    let flags = EventFlags::CAPTURE.union(EventFlags::RAW_POINTER).union(EventFlags::POINTER_EXT);
    let ev = NvEvent::pointer(PointerEventInput {
        surface: S,
        node,
        timestamp: TimestampUs(3),
        event: InteractionEvent::PointerDown,
        x: 1.0,
        y: 2.0,
        pointer_id: 5,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_TOUCH,
        primary: true,
        flags,
        norm: Some((0.25, f32::NAN)),
    });
    assert!(!ev.flags.contains(EventFlags::RAW_POINTER) && !ev.flags.contains(EventFlags::POINTER_EXT));
    assert!(!ev.flags.contains(EventFlags::TARGET_LOCAL_NORM), "a non-finite norm is omitted");
    let mut buf = EventBatchBuf::new();
    buf.try_push_pointer(ev, Some(ext()), &[]).expect("targeted ext");
    let normed = NvEvent::pointer(PointerEventInput {
        surface: S,
        node,
        timestamp: TimestampUs(4),
        event: InteractionEvent::PointerMove,
        x: 1.0,
        y: 2.0,
        pointer_id: 5,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_TOUCH,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: Some((0.5, 0.75)),
    });
    buf.try_push_pointer(normed, None, &[]).expect("plain");
    let v = buf.as_validated();
    let down = v.get(0).unwrap();
    assert!(down.is_primary() && !down.is_raw_pointer() && down.node() == node);
    assert!(down.flags().contains(EventFlags::CAPTURE));
    assert_eq!(down.pointer_ext(), Some(NvPointerExt { coalesced_count: 0, ..ext() }));
    let mv = v.get(1).unwrap();
    assert_eq!((mv.target_norm_x(), mv.target_norm_y()), (Some(0.5), Some(0.75)));
    assert!(mv.pointer_ext().is_none() && mv.bytes().is_empty());
}
