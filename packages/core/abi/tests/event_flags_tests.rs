use nve_abi::event::{EventBatchBuf, InteractionEvent, NVE_POINTER_TYPE_MOUSE};
use nve_abi::{EventFlags, NodeId, SurfaceId, TimestampUs};

#[test]
fn focus_visible_in_text_input_and_target_local_norm_flags_roundtrip() {
    let mut buf = EventBatchBuf::new();
    let s = SurfaceId::ROOT;
    let n = NodeId::new(11, 1);

    // 1. Focus with FOCUS_VISIBLE vs plain Focus.
    buf.push_focus_with_flags(s, n, TimestampUs(1), EventFlags::FOCUS_VISIBLE);
    buf.push_focus(s, n, TimestampUs(2));

    // 2. KeyDown with IN_TEXT_INPUT + COMPOSING + modifiers preserved through framing strip.
    buf.push_key_down(
        s,
        n,
        TimestampUs(3),
        "k",
        "KeyK",
        EventFlags::MOD_META
            .union(EventFlags::IN_TEXT_INPUT)
            .union(EventFlags::COMPOSING),
        75,
    );

    // 3. Pointer with finite normalized local coords sets TARGET_LOCAL_NORM.
    buf.push_pointer_ex_norm(
        s,
        n,
        TimestampUs(4),
        InteractionEvent::PointerDown,
        120.0,
        40.0,
        1,
        1,
        NVE_POINTER_TYPE_MOUSE,
        0.25,
        0.75,
        EventFlags::EMPTY,
    );

    // 4. Pointer with non-finite normalized local coords strips TARGET_LOCAL_NORM and zeroes payload[4..6].
    buf.push_pointer_ex_norm(
        s,
        n,
        TimestampUs(5),
        InteractionEvent::PointerMove,
        120.0,
        40.0,
        1,
        1,
        NVE_POINTER_TYPE_MOUSE,
        f32::NAN,
        0.5,
        EventFlags::TARGET_LOCAL_NORM,
    );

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
