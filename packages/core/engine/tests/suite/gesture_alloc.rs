//! Zero-allocation guard for the gesture-engine vocabulary: frame-clock deadline tables, the
//! recognizer state machine and sample decoding run on every pointer / trackpad sample and tick.

use std::hint::black_box;

use nativeview_abi::{
    EventBatchBuf, InteractionEvent, NvTrackpadPhase, RawPointerInput, RawTrackpadInput, SurfaceId, TimestampUs,
    NV_POINTER_TYPE_TOUCH,
};
use nativeview_engine::ext::gesture::{GestureState, MultiDeadline, PointerSample, TrackpadSample};
use nativeview_test_support::count_allocs;

#[test]
fn deadlines_state_machine_and_sample_decoding_allocate_nothing() {
    let mut batch = EventBatchBuf::with_capacity(4, 0);
    batch.push_pointer_raw(RawPointerInput {
        pointer_id: 3,
        pointer_type: NV_POINTER_TYPE_TOUCH,
        ..RawPointerInput::at(SurfaceId::ROOT, TimestampUs(1), InteractionEvent::PointerMove, 4.0, 5.0)
    });
    batch.push_rotate_raw(RawTrackpadInput {
        surface: SurfaceId::ROOT,
        timestamp: TimestampUs(2),
        x: 1.0,
        y: 1.0,
        delta: 0.1,
        phase: NvTrackpadPhase::Changed,
        flags: nativeview_abi::EventFlags::EMPTY,
    });
    let mut table = MultiDeadline::<16>::new();
    let ((fired, decoded), allocs) = count_allocs(|| {
        let (mut fired, mut decoded) = (0u32, 0u32);
        for frame in 0..1_000u64 {
            let now = frame * 16;
            for id in 0..8u32 {
                let _ = table.set(id + (frame as u32 % 4) * 8, 32);
            }
            table.arm(now);
            black_box(table.demand(now));
            while let Some((id, elapsed)) = table.pop_due(now + 40) {
                fired += black_box(id).min(1) + u32::from(black_box(elapsed) > 0);
            }
            let mut s = GestureState::Undetermined;
            for to in [GestureState::Began, GestureState::Active, GestureState::End, GestureState::Undetermined] {
                black_box(s.transition(to).and_then(|t| t.finalize()));
            }
            let v = batch.as_validated();
            for ev in v.iter() {
                decoded += u32::from(PointerSample::from_event(&ev, true).is_some());
                decoded += u32::from(TrackpadSample::from_event(&ev).is_some());
            }
        }
        (fired, decoded)
    });
    assert!(fired > 0);
    assert_eq!(decoded, 2_000);
    assert_eq!(allocs, 0, "the gesture-engine vocabulary must not allocate");
}
