use nativeview_abi::event::{EventBatchBuf, InteractionEvent, NV_POINTER_TYPE_MOUSE};
use nativeview_abi::{target_local_norm, EventFlags, NodeId, SurfaceId, TimestampUs};

#[test]
fn focus_visible_in_text_input_and_target_local_norm_flags_roundtrip() {
    let mut buf = EventBatchBuf::new();
    let s = SurfaceId::ROOT;
    let n = NodeId::new(11, 1);

    // 1. Focus with FOCUS_VISIBLE vs plain Focus.
    buf.push_focus_with_flags(s, n, TimestampUs(1), EventFlags::FOCUS_VISIBLE);
    buf.push_focus(s, n, TimestampUs(2));

    // 2. KeyDown with IN_TEXT_INPUT + COMPOSING + modifiers preserved through framing strip.
    buf.push_key_down(nativeview_abi::KeyEventInput { surface: s, node: n, timestamp: TimestampUs(3), key: "k", code: "KeyK", flags: EventFlags::MOD_META
        .union(EventFlags::IN_TEXT_INPUT)
        .union(EventFlags::COMPOSING), key_code: 75 });

    // 3. Pointer with finite normalized local coords sets TARGET_LOCAL_NORM.
    buf.push_pointer(nativeview_abi::PointerEventInput { surface: s, node: n, timestamp: TimestampUs(4), event: InteractionEvent::PointerDown, x: 120.0, y: 40.0, pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_MOUSE, primary: true, flags: EventFlags::EMPTY, norm: Some((0.25, 0.75)) });

    // 3b. `target_local_norm` handles interior, out-of-bounds drags, and degenerate boxes.
    let (nx, ny) = target_local_norm(100.0, 50.0, 200.0, 20.0, 150.0, 60.0).unwrap();
    assert!((nx - 0.25).abs() < 1e-6 && (ny - 0.5).abs() < 1e-6);
    let (ox, oy) = target_local_norm(100.0, 50.0, 200.0, 20.0, 350.0, 40.0).unwrap();
    assert!((ox - 1.25).abs() < 1e-6 && (oy + 0.5).abs() < 1e-6);
    assert!(target_local_norm(0.0, 0.0, 0.0, 20.0, 10.0, 10.0).is_none());
    assert!(target_local_norm(0.0, 0.0, -5.0, 20.0, 10.0, 10.0).is_none());
    assert!(target_local_norm(0.0, 0.0, 200.0, f32::NAN, 10.0, 10.0).is_none());
    assert!(target_local_norm(0.0, 0.0, f32::INFINITY, 20.0, 10.0, 10.0).is_none());
    assert!(target_local_norm(f32::NAN, 0.0, 200.0, 20.0, 10.0, 10.0).is_none());

    // 4. Pointer with non-finite normalized local coords strips TARGET_LOCAL_NORM and zeroes payload[4..6].
    buf.push_pointer(nativeview_abi::PointerEventInput { surface: s, node: n, timestamp: TimestampUs(5), event: InteractionEvent::PointerMove, x: 120.0, y: 40.0, pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_MOUSE, primary: false, flags: EventFlags::TARGET_LOCAL_NORM, norm: Some((f32::NAN, 0.5)) });

    let wire = buf.to_wire_bytes();
    let decoded = EventBatchBuf::decode_wire(&wire).expect("wire decode");
    let view = decoded.as_validated();
    assert_eq!(view.len(), 5);

    let f_vis = view.get(0).unwrap();
    assert_eq!(f_vis.interaction(), Some(InteractionEvent::Focus));
    assert!(f_vis.focus_visible());
    assert!(f_vis.flags().focus_visible());

    let f_plain = view.get(1).unwrap();
    assert_eq!(f_plain.interaction(), Some(InteractionEvent::Focus));
    assert!(!f_plain.focus_visible());

    let kd = view.get(2).unwrap();
    assert_eq!(kd.interaction(), Some(InteractionEvent::KeyDown));
    assert!(kd.meta());
    assert!(kd.in_text_input());
    assert!(kd.is_composing());
    assert_eq!(kd.key(), "k");
    assert_eq!(kd.code(), "KeyK");

    let p_norm = view.get(3).unwrap();
    assert!(p_norm.flags().has_target_local_norm());
    assert_eq!(p_norm.target_norm_x(), Some(0.25));
    assert_eq!(p_norm.target_norm_y(), Some(0.75));

    let p_nan = view.get(4).unwrap();
    assert!(!p_nan.flags().has_target_local_norm());
    assert_eq!(p_nan.target_norm_x(), None);
    assert_eq!(p_nan.target_norm_y(), None);
    assert_eq!(p_nan.raw().payload[4], 0);
    assert_eq!(p_nan.raw().payload[5], 0);
}

#[test]
fn raw_ffi_ingress_rejects_hostile_target_local_norm_events() {
    use nativeview_abi::event::{EventValidationError, NvEvent, ValidatedEvents, NV_TABLE_INTERACTION};
    use nativeview_abi::EventId;

    // 1. TARGET_LOCAL_NORM combined with INLINE_KEY_UTF8 collides on payload[4..6].
    let mut conflicting = NvEvent::new(
        NV_TABLE_INTERACTION,
        SurfaceId::ROOT,
        NodeId::new(3, 1),
        TimestampUs(10),
        EventId(InteractionEvent::KeyDown as u32),
    );
    conflicting.flags = EventFlags::TARGET_LOCAL_NORM.union(EventFlags::INLINE_KEY_UTF8);
    conflicting.payload[1] = 1;
    conflicting.payload[2] = u32::from_le_bytes([b'a', 0, 0, 0]);
    assert_eq!(
        ValidatedEvents::validate(&[conflicting], &[]).unwrap_err(),
        EventValidationError::ConflictingFlags { index: 0 }
    );

    // 2. TARGET_LOCAL_NORM with NaN or Inf payload floats is rejected at ingress.
    for (nx, ny) in [(f32::NAN, 0.5), (0.5, f32::INFINITY), (f32::NEG_INFINITY, 0.0)] {
        let mut bad = NvEvent::new(
            NV_TABLE_INTERACTION,
            SurfaceId::ROOT,
            NodeId::new(4, 1),
            TimestampUs(11),
            EventId(InteractionEvent::PointerDown as u32),
        );
        bad.flags = EventFlags::TARGET_LOCAL_NORM;
        bad.payload[4] = nx.to_bits();
        bad.payload[5] = ny.to_bits();
        assert_eq!(
            ValidatedEvents::validate(&[bad], &[]).unwrap_err(),
            EventValidationError::InvalidTargetLocalNorm { index: 0 }
        );
    }

    // 3. Finite TARGET_LOCAL_NORM passes ingress and decodes cleanly.
    let mut ok = NvEvent::new(
        NV_TABLE_INTERACTION,
        SurfaceId::ROOT,
        NodeId::new(5, 1),
        TimestampUs(12),
        EventId(InteractionEvent::PointerMove as u32),
    );
    ok.flags = EventFlags::TARGET_LOCAL_NORM;
    ok.payload[4] = 0.4_f32.to_bits();
    ok.payload[5] = 0.8_f32.to_bits();
    let ok_events = [ok];
    let validated = ValidatedEvents::validate(&ok_events, &[]).expect("finite norm accepted");
    let ev = validated.get(0).unwrap();
    assert_eq!(ev.target_norm_x(), Some(0.4));
    assert_eq!(ev.target_norm_y(), Some(0.8));
}

#[test]
fn set_target_local_norm_patches_in_place_and_keeps_the_batch_sealed() {
    use nativeview_abi::event::ValidatedEvents;

    let mut buf = EventBatchBuf::new();
    buf.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 1, buttons: 1, pointer_type: nativeview_abi::NV_POINTER_TYPE_MOUSE, flags: EventFlags::CAPTURE, ..nativeview_abi::PointerEventInput::at(SurfaceId::ROOT, NodeId::new(3, 1), TimestampUs(1), InteractionEvent::PointerMove, 40.0, 10.0) });
    buf.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::new(4, 1), timestamp: TimestampUs(2), key: "a", code: "KeyA", flags: EventFlags::EMPTY, key_code: 65 });
    assert!(!buf.set_target_local_norm(0, f32::NAN, 0.5), "non-finite norms are refused");
    assert!(!buf.set_target_local_norm(9, 0.5, 0.5), "out of range");
    assert!(buf.set_target_local_norm(0, 1.25, -0.5));
    let key_inline = buf.as_validated().get(1).unwrap().flags().contains(EventFlags::INLINE_KEY_UTF8);
    assert_eq!(!buf.set_target_local_norm(1, 0.5, 0.5), key_inline, "inline-key payloads are never clobbered");

    let ev = buf.as_validated().get(0).unwrap();
    assert_eq!((ev.target_norm_x(), ev.target_norm_y()), (Some(1.25), Some(-0.5)));
    assert!(ev.flags().contains(EventFlags::CAPTURE), "other flags survive");
    assert_eq!((ev.x(), ev.y()), (40.0, 10.0));
    // The patched batch still passes raw FFI ingress validation.
    assert!(ValidatedEvents::validate(buf.events(), buf.bytes()).is_ok());
}
