use nativeview_abi::{EventBatchBuf, GestureEventKind};
use nativeview_bench::build_event_batch;

fn assert_round_trip(count: usize) {
    let encoded = build_event_batch(count).to_wire_bytes();
    let decoded = EventBatchBuf::decode_wire(&encoded).expect("decode benchmark event batch");
    assert_eq!(decoded.len(), count);
    assert_eq!(decoded.to_wire_bytes(), encoded);

    let events = decoded.as_validated();
    for index in (3..count).step_by(4) {
        let gesture = events.get(index).expect("mixed batch gesture");
        assert_eq!(gesture.gesture_event(), Some(GestureEventKind::Custom));
        assert_eq!(gesture.bytes(), &[1, 2, 3, 4]);
    }
}

#[test]
fn event_ring_round_trips_16_events() {
    assert_round_trip(16);
}

#[test]
fn event_ring_round_trips_256_events() {
    assert_round_trip(256);
}
