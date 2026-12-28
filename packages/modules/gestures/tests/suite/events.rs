//! Every typed gesture event survives the 64-byte `NvEvent` (ingress-validated) unchanged.

use nativeview_abi::{
    EventBatchBuf, EventFlags, NodeId, NvGesturePhase, NvGestureTouchPhase, TimestampUs,
};
use nativeview_engine::tracker::{PointerKey, PointerType};
use nativeview_gestures::{
    CustomEvent, CustomGesturePayload, GestureCommon, GestureEvent, GestureHandle, GestureTarget,
    LongPressEvent, PanEvent, PinchEvent, RotateEvent, StateChangeEvent, SwipeDirection,
    SwipeEvent, TapEvent, TouchPoint, TouchSnapshot,
};

use super::fixture::S;

fn common(phase: NvGesturePhase, pointer_count: u8) -> GestureCommon {
    GestureCommon {
        phase,
        x: 12.5,
        y: -3.25,
        pointer_count,
        modifiers: EventFlags::MOD_SHIFT,
        timestamp: TimestampUs(42_000),
    }
}

#[test]
fn every_kind_round_trips() {
    let node = NodeId::from_raw_or_null(0x0001_0003);
    let all = [
        GestureEvent::Tap(TapEvent {
            common: common(NvGesturePhase::End, 1),
            tap_count: 2,
            pointer_type: PointerType::Pen,
            button: 2,
        }),
        GestureEvent::LongPress(LongPressEvent {
            common: common(NvGesturePhase::Active, 1),
            duration_ms: nativeview_abi::DurationMs(512),
            pointer_type: PointerType::Touch,
        }),
        GestureEvent::Pan(PanEvent {
            common: common(NvGesturePhase::Update, 3),
            translation_x: 10.0,
            translation_y: -4.0,
            delta_x: 1.5,
            delta_y: -0.5,
            velocity_x: 300.0,
            velocity_y: -120.0,
        }),
        GestureEvent::Swipe(SwipeEvent {
            common: common(NvGesturePhase::End, 1),
            direction: SwipeDirection::LEFT,
            velocity_x: -900.0,
            velocity_y: 10.0,
        }),
        GestureEvent::Pinch(PinchEvent {
            common: common(NvGesturePhase::Update, 0),
            scale: 1.5,
            scale_delta: 1.01,
            velocity: 0.8,
        }),
        GestureEvent::Rotate(RotateEvent {
            common: common(NvGesturePhase::Update, 2),
            rotation_rad: 0.5,
            rotation_delta_rad: -0.01,
            velocity_rad_s: 2.0,
        }),
        GestureEvent::StateChange(StateChangeEvent {
            common: common(NvGesturePhase::Active, 1),
            from: NvGesturePhase::Began,
            to: NvGesturePhase::Active,
            handle: GestureHandle::from_raw(77),
            touch: NvGestureTouchPhase::Move,
            touches: {
                let mut t = TouchSnapshot::default();
                t.push(TouchPoint {
                    key: PointerKey::new(PointerType::Touch, 4),
                    x: 1.0,
                    y: -2.0,
                });
                t.push(TouchPoint {
                    key: PointerKey::new(PointerType::Pen, 9),
                    x: 3.5,
                    y: 8.0,
                });
                t
            },
        }),
        GestureEvent::Custom(CustomEvent {
            common: common(NvGesturePhase::Cancelled, 1),
            payload: CustomGesturePayload([1, 2, 3]),
        }),
    ];
    let mut out = EventBatchBuf::with_capacity(16, 64);
    for (slot, ev) in all.iter().enumerate() {
        ev.push(
            GestureTarget {
                surface: S,
                node,
                slot: slot as u16,
            },
            &mut out,
        )
        .expect("valid gesture event");
    }
    let v = out.as_validated();
    assert_eq!(v.len(), all.len());
    for (i, ev) in v.iter().enumerate() {
        assert_eq!((ev.node(), ev.gesture_slot()), (node, Some(i as u16)));
        assert_eq!(GestureEvent::decode(&ev), Some(all[i]), "kind {i}");
    }
    // A pan carries its record; other kinds carry no bytes.
    assert_eq!(v.get(2).unwrap().bytes().len(), 16);
    assert!(v.get(0).unwrap().bytes().is_empty());
}

#[test]
fn non_finite_values_never_reach_the_wire() {
    let mut out = EventBatchBuf::with_capacity(4, 64);
    let mut c = common(NvGesturePhase::Update, 2);
    c.x = f32::NAN;
    let pan = GestureEvent::Pan(PanEvent {
        common: c,
        translation_x: f32::INFINITY,
        translation_y: 0.0,
        delta_x: f32::NAN,
        delta_y: 0.0,
        velocity_x: 0.0,
        velocity_y: 0.0,
    });
    pan.push(
        GestureTarget {
            surface: S,
            node: NodeId::ROOT,
            slot: 0,
        },
        &mut out,
    )
    .expect("sanitized, not rejected");
    let GestureEvent::Pan(p) = GestureEvent::decode(&out.as_validated().get(0).unwrap()).unwrap()
    else {
        panic!()
    };
    assert_eq!((p.common.x, p.translation_x, p.delta_x), (0.0, 0.0, 0.0));
}

#[test]
fn custom_payload_floats_and_touch_snapshots() {
    let p = CustomGesturePayload::from_f32([1.5, f32::NAN, -2.0]);
    assert_eq!((p.f32(0), p.f32(1), p.f32(2)), (1.5, 0.0, -2.0));
    let mut s = TouchSnapshot::default();
    assert_eq!(s.centroid(), None);
    for i in 0..12 {
        s.push(TouchPoint {
            key: PointerKey::new(PointerType::Touch, i),
            x: i as f32,
            y: 2.0 * i as f32,
        });
    }
    assert_eq!(s.touches().len(), 10, "fixed capacity");
    assert_eq!(s.centroid(), Some([4.5, 9.0]));
}
