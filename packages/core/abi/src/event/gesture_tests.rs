//! Trackpad `Magnify` / `Rotate` samples and `nv.gesture` events: builders, ingress validation,
//! and typed accessors.

use crate::id::{ArenaOffset, ByteLen, EventFlags, NodeId, SurfaceId, TimestampUs};

use super::{
    gesture_word0, is_trackpad_kind, EventBatchBuf, EventValidationError, GestureEventInput,
    GestureEventKind, InteractionEvent, NvEvent, NvGesturePhase, NvPanExt, NvTrackpadPhase, RawEventBytes,
    RawTrackpadInput, ValidatedEvents, NV_EVENT_SIZE, NV_PAN_EXT_SIZE, NV_TABLE_GESTURE, NV_TABLE_INTERACTION,
};

const S: SurfaceId = SurfaceId::ROOT;

fn trackpad(kind: InteractionEvent, node: u32, delta: f32, phase: u32, flags: EventFlags) -> NvEvent {
    NvEvent::new(NV_TABLE_INTERACTION, S, NodeId::from_raw_or_null(node), TimestampUs(1), kind.event_id())
        .with_flags(flags)
        .with_payload([10f32.to_bits(), 20f32.to_bits(), delta.to_bits(), phase, 0, 0])
}

fn validate_one(mut ev: NvEvent, bytes: &[u8]) -> Result<(), EventValidationError> {
    ev.bytes = RawEventBytes::new(ArenaOffset(0), ByteLen(bytes.len() as u32));
    ValidatedEvents::validate(core::slice::from_ref(&ev), bytes).map(|_| ())
}

fn raw(delta: f32, phase: NvTrackpadPhase) -> RawTrackpadInput {
    RawTrackpadInput { surface: S, timestamp: TimestampUs(9), x: 3.0, y: 4.0, delta, phase, flags: EventFlags::MOD_CTRL }
}

const BAD_TRACKPAD: Result<(), EventValidationError> = Err(EventValidationError::InvalidTrackpad { index: 0 });
const BAD_GESTURE: Result<(), EventValidationError> = Err(EventValidationError::InvalidGesture { index: 0 });

#[test]
fn trackpad_kinds_extend_interaction_event_without_growing_nv_event() {
    assert_eq!(InteractionEvent::Magnify as u8, 15);
    assert_eq!(InteractionEvent::Rotate as u8, 16);
    assert!(is_trackpad_kind(InteractionEvent::Magnify) && is_trackpad_kind(InteractionEvent::Rotate));
    assert!(!is_trackpad_kind(InteractionEvent::Wheel) && !is_trackpad_kind(InteractionEvent::PointerMove));
    assert_eq!(core::mem::size_of::<NvEvent>(), NV_EVENT_SIZE);
    assert_eq!(core::mem::size_of::<NvPanExt>(), NV_PAN_EXT_SIZE);
    assert_eq!(GestureEventKind::COUNT, 8);
    assert_eq!(NvGesturePhase::COUNT, 7);
    assert_eq!(NvTrackpadPhase::COUNT, 4);
    assert!(NvTrackpadPhase::Ended.is_terminal() && NvTrackpadPhase::Cancelled.is_terminal());
    assert!(!NvTrackpadPhase::Began.is_terminal() && !NvTrackpadPhase::Changed.is_terminal());
}

#[test]
fn raw_trackpad_samples_validate_and_decode() {
    for (kind, delta) in [(InteractionEvent::Magnify, 1.25), (InteractionEvent::Rotate, -0.5), (InteractionEvent::Rotate, 0.0)] {
        for phase in 0..=3 {
            let ev = trackpad(kind, 0, delta, phase, EventFlags::RAW_POINTER.union(EventFlags::MOD_SHIFT));
            assert_eq!(validate_one(ev, &[]), Ok(()), "{kind:?} {phase}");
        }
        // Targeted (resolved) samples validate too.
        assert_eq!(validate_one(trackpad(kind, 5, delta, 1, EventFlags::EMPTY), &[]), Ok(()));
    }
    let mut b = EventBatchBuf::new();
    b.push_magnify_raw(raw(1.5, NvTrackpadPhase::Began));
    b.push_rotate_raw(raw(-0.25, NvTrackpadPhase::Ended));
    let v = b.as_validated();
    let (m, r) = (v.get(0).expect("magnify"), v.get(1).expect("rotate"));
    assert!(m.is_raw_trackpad() && r.is_raw_trackpad() && m.is_raw_pointer());
    assert!(m.node().is_null() && m.ctrl());
    assert_eq!((m.x(), m.y(), m.timestamp()), (3.0, 4.0, TimestampUs(9)));
    assert_eq!(m.trackpad_scale_delta(), Some(1.5));
    assert_eq!(m.trackpad_rotation_delta(), None);
    assert_eq!(r.trackpad_rotation_delta(), Some(-0.25));
    assert_eq!(r.trackpad_scale_delta(), None);
    assert_eq!((m.trackpad_phase(), r.trackpad_phase()), (Some(NvTrackpadPhase::Began), Some(NvTrackpadPhase::Ended)));
    // The sealed batch re-validates byte for byte.
    assert!(ValidatedEvents::validate(b.events(), b.bytes()).is_ok());
}

#[test]
fn trackpad_ingress_rejects_every_malformed_field() {
    let ok = trackpad(InteractionEvent::Magnify, 0, 1.0, 0, EventFlags::RAW_POINTER);
    let mut cases = Vec::new();
    for bad in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        cases.push(("magnify delta", trackpad(InteractionEvent::Magnify, 0, bad, 0, EventFlags::RAW_POINTER)));
    }
    for bad in [f32::NAN, f32::NEG_INFINITY] {
        cases.push(("rotate delta", trackpad(InteractionEvent::Rotate, 0, bad, 0, EventFlags::RAW_POINTER)));
    }
    for idx in [0, 1] {
        let mut ev = ok;
        ev.payload[idx] = f32::NAN.to_bits();
        cases.push(("position", ev));
    }
    for phase in [4, 0xFF, 1 << 8, 1 << 31] {
        cases.push(("phase", trackpad(InteractionEvent::Rotate, 0, 0.1, phase, EventFlags::RAW_POINTER)));
    }
    for idx in [4, 5] {
        let mut ev = ok;
        ev.payload[idx] = 1;
        cases.push(("reserved", ev));
    }
    cases.push(("targeted raw", trackpad(InteractionEvent::Magnify, 7, 1.0, 0, EventFlags::RAW_POINTER)));
    for flag in [
        EventFlags::POINTER_EXT,
        EventFlags::UTF8_BYTES,
        EventFlags::INLINE_KEY_UTF8,
        EventFlags::CUSTOM_NAMED,
        EventFlags::KEY_SPLIT_BYTES,
        EventFlags::TARGET_LOCAL_NORM,
    ] {
        cases.push(("framing", ok.with_flags(ok.flags.union(flag))));
    }
    assert_eq!(validate_one(ok, &[]), Ok(()));
    for (what, ev) in cases {
        let got = validate_one(ev, &[]);
        assert!(got.is_err(), "{what}: {ev:?} validated");
    }
    // A sample carrying bytes is rejected as a trackpad sample (no payload record is defined).
    assert_eq!(validate_one(ok, &[1, 2, 3, 4]), BAD_TRACKPAD);
    let mut b = EventBatchBuf::new();
    assert_eq!(b.try_push_trackpad_raw(InteractionEvent::Wheel, raw(1.0, NvTrackpadPhase::Began)), BAD_TRACKPAD);
    b.push_magnify_raw(raw(0.0, NvTrackpadPhase::Began));
    b.push_rotate_raw(raw(f32::NAN, NvTrackpadPhase::Changed));
    assert!(b.is_empty(), "invalid samples are dropped");
}

#[test]
fn raw_flag_stays_valid_only_on_trackpad_and_pointer_kinds() {
    let wheel = NvEvent::new(NV_TABLE_INTERACTION, S, NodeId::NULL, TimestampUs(1), InteractionEvent::Wheel.event_id())
        .with_flags(EventFlags::RAW_POINTER);
    assert_eq!(validate_one(wheel, &[]), Err(EventValidationError::InvalidPointer { index: 0 }));
}

#[test]
fn resolved_trackpad_targets_the_node_and_drops_raw_flag() {
    let mut src = EventBatchBuf::new();
    src.push_rotate_raw(raw(0.75, NvTrackpadPhase::Changed));
    let v = src.as_validated();
    let ev = v.get(0).expect("raw");
    let target = NodeId::new(4, 1);
    let mut out = EventBatchBuf::new();
    out.try_push_resolved_trackpad(&ev, target, EventFlags::NO_BUBBLE.union(EventFlags::UTF8_BYTES)).expect("push");
    let got = out.as_validated().get(0).expect("resolved");
    assert_eq!(got.node(), target);
    assert!(!got.is_raw_pointer() && !got.is_raw_trackpad() && !got.bubbles() && got.ctrl());
    assert_eq!(got.interaction(), Some(InteractionEvent::Rotate));
    assert_eq!(got.trackpad_rotation_delta(), Some(0.75));
    assert_eq!(got.trackpad_phase(), Some(NvTrackpadPhase::Changed));
    assert_eq!(got.flags().0 & EventFlags::UTF8_BYTES.0, 0, "framing bits never leak into a resolved sample");
}

fn gesture(kind: GestureEventKind, phase: NvGesturePhase) -> GestureEventInput {
    GestureEventInput {
        surface: S,
        node: NodeId::new(2, 1),
        timestamp: TimestampUs(5),
        kind,
        slot: 3,
        phase,
        pointer_count: 2,
        x: 1.0,
        y: 2.0,
        words: [7, 8, 9],
        flags: EventFlags::MOD_ALT.union(EventFlags::RAW_POINTER),
    }
}

#[test]
fn gesture_events_pack_slot_phase_and_pointer_count() {
    assert_eq!(gesture_word0(0xBEEF, NvGesturePhase::Cancelled, 10), 0xBEEF | (6 << 16) | (10 << 24));
    let mut b = EventBatchBuf::new();
    let pan = NvPanExt { dx: 1.5, dy: -2.0, vx: 300.0, vy: -40.0 };
    b.try_push_gesture(gesture(GestureEventKind::Pan, NvGesturePhase::Update), Some(pan)).expect("pan");
    b.try_push_gesture(gesture(GestureEventKind::Tap, NvGesturePhase::End), None).expect("tap");
    let v = b.as_validated();
    let p = v.get(0).expect("pan");
    assert_eq!(p.table(), NV_TABLE_GESTURE);
    assert_eq!(p.gesture_event(), Some(GestureEventKind::Pan));
    assert_eq!((p.gesture_slot(), p.gesture_phase(), p.gesture_pointer_count()), (Some(3), Some(NvGesturePhase::Update), Some(2)));
    assert_eq!(p.pan_ext(), Some(pan));
    assert_eq!((p.payload_f32(1), p.payload_f32(2)), (1.0, 2.0));
    assert_eq!(&p.payload()[3..], &[7, 8, 9]);
    assert!(p.alt() && !p.is_raw_pointer(), "only modifiers are kept");
    let t = v.get(1).expect("tap");
    assert_eq!((t.gesture_event(), t.pan_ext()), (Some(GestureEventKind::Tap), None));
    // Non-gesture events have no gesture fields.
    let mut tp = EventBatchBuf::new();
    tp.push_magnify_raw(raw(1.0, NvTrackpadPhase::Began));
    let m = tp.as_validated().get(0).expect("magnify");
    assert_eq!((m.gesture_event(), m.gesture_slot(), m.gesture_phase(), m.gesture_pointer_count()), (None, None, None, None));
    assert!(ValidatedEvents::validate(b.events(), b.bytes()).is_ok());
}

#[test]
fn gesture_ingress_rejects_unknown_kinds_phases_and_stray_bytes() {
    let ev = |kind: u32, w0: u32| {
        NvEvent::new(NV_TABLE_GESTURE, S, NodeId::new(1, 1), TimestampUs(1), crate::id::EventId(kind))
            .with_payload([w0, 0, 0, 0, 0, 0])
    };
    let ok = ev(GestureEventKind::Pan as u32, gesture_word0(0, NvGesturePhase::Active, 1));
    let pan = NvPanExt { dx: 1.0, dy: 1.0, vx: 1.0, vy: 1.0 };
    assert_eq!(validate_one(ok, &[]), Ok(()));
    assert_eq!(validate_one(ok, &pan.to_le_bytes()), Ok(()));
    assert_eq!(validate_one(ok, &pan.to_le_bytes()[..12]), BAD_GESTURE);
    assert_eq!(validate_one(ok, &[0; 20]), BAD_GESTURE);
    assert_eq!(validate_one(ok, &NvPanExt { vx: f32::NAN, ..pan }.to_le_bytes()), BAD_GESTURE);
    assert_eq!(validate_one(ev(8, 0), &[]), BAD_GESTURE, "unknown kind");
    assert_eq!(validate_one(ev(0, 7 << 16), &[]), BAD_GESTURE, "unknown phase");
    assert_eq!(validate_one(ev(GestureEventKind::Tap as u32, 0), &[1]), BAD_GESTURE, "tap carries no bytes");
    assert_eq!(validate_one(ev(GestureEventKind::Custom as u32, 0), &[1, 2, 3]), Ok(()), "custom carries any bytes");
    let custom_framed = ev(GestureEventKind::Custom as u32, 0).with_flags(EventFlags::UTF8_BYTES);
    assert_eq!(validate_one(custom_framed, b"hi"), BAD_GESTURE);
    let mut nan = ok;
    nan.payload[2] = f32::NAN.to_bits();
    assert_eq!(validate_one(nan, &[]), BAD_GESTURE);
    assert_eq!(validate_one(ok.with_flags(EventFlags::RAW_POINTER), &[]), Err(EventValidationError::InvalidPointer { index: 0 }));
}

#[test]
fn pan_ext_round_trips_and_rejects_wrong_lengths() {
    let p = NvPanExt { dx: -0.5, dy: 0.25, vx: 1e6, vy: -1e-6 };
    assert_eq!(NvPanExt::from_le_bytes(&p.to_le_bytes()), Some(p));
    assert_eq!(NvPanExt::from_le_bytes(&[0; 15]), None);
    assert_eq!(NvPanExt::from_le_bytes(&[0; 17]), None);
    assert!(p.is_valid() && !NvPanExt { dy: f32::INFINITY, ..p }.is_valid());
}
