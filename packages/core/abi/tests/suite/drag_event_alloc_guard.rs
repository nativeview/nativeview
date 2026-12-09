//! Zero-allocation `CountingAlloc` guard for hot drag events (`DragMove`, `DragOver`, `DragLeave`).
//!
//! Enforces that 1,000 warm cycles of pushing, validating (`ValidatedEvents::try_from_raw`), and
//! reading hot drag events perform **0 heap allocations** and write **0 bytes** into the event arena.

use std::hint::black_box;

use nativeview_abi::{
    DragDropEvent, DragEventInput, DragEventMeta, DragOutcomeFlags, DragSessionId, DragSourceKind,
    EventBatchBuf, EventFlags, NodeId, SurfaceId, TimestampUs, ValidatedEvents, NV_DROP_EFFECT_COPY,
};

use nativeview_test_support::count_allocs;

#[test]
fn hot_drag_move_over_leave_zero_alloc_and_zero_arena_bytes() {
    // Positive control probe: prove CountingAlloc catches real heap allocations.
    let (probe_len, probe_allocs) = count_allocs(|| {
        let v = black_box(vec![0xABu8; 64]);
        v.len()
    });
    assert_eq!(probe_len, 64);
    assert!(probe_allocs >= 1, "positive control probe must detect >= 1 allocation");

    let mut batch = EventBatchBuf::with_capacity(8, 0);
    let src = NodeId::new(10, 1);
    let dst = NodeId::new(22, 1);
    let meta = DragEventMeta {
        session_id: DragSessionId(7),
        source_kind: DragSourceKind::Internal,
        drop_effect: NV_DROP_EFFECT_COPY,
        allowed_effects: NV_DROP_EFFECT_COPY,
        outcome_flags: DragOutcomeFlags::EMPTY,
        source_node: src,
        item_count: 1,
    };

    // Warm one cycle before measuring.
    let base = DragEventInput {
        surface: SurfaceId::ROOT,
        node: src,
        timestamp: TimestampUs(1),
        x: 10.0,
        y: 20.0,
        meta,
        flags: EventFlags::EMPTY,
    };
    batch.push_drag_move(base);
    batch.push_drag_over(DragEventInput { node: dst, timestamp: TimestampUs(2), x: 12.0, y: 22.0, ..base });
    batch.push_drag_leave(DragEventInput {
        node: dst,
        timestamp: TimestampUs(3),
        x: 14.0,
        y: 24.0,
        flags: EventFlags::NO_BUBBLE,
        ..base
    });
    assert_eq!(batch.as_raw_batch().bytes_len.raw(), 0);

    let ((total_events, total_arena_bytes), allocs) = count_allocs(|| {
        let mut count = 0usize;
        let mut arena_bytes = 0usize;
        for i in 0..1_000u32 {
            batch.clear();
            let x = black_box(i as f32 * 0.5);
            let y = black_box(i as f32 * 0.25);
            let ts = TimestampUs(u64::from(i) * 16_000);
            let input = DragEventInput { surface: SurfaceId::ROOT, node: src, timestamp: ts, x, y, meta, flags: EventFlags::EMPTY };
            batch.push_drag_move(input);
            batch.push_drag_over(DragEventInput { node: dst, ..input });
            batch.push_drag_leave(DragEventInput { node: dst, flags: EventFlags::NO_BUBBLE, ..input });

            let raw = batch.as_raw_batch();
            arena_bytes += raw.bytes_len.raw() as usize;
            // SAFETY: `batch` remains live and immutable during validation and iteration.
            let validated = unsafe { ValidatedEvents::try_from_raw(raw) }
                .expect("hot drag batch must validate cleanly");
            for ev in validated.iter() {
                if let Some(kind) = ev.drag_drop() {
                    debug_assert!(matches!(
                        kind,
                        DragDropEvent::DragMove | DragDropEvent::DragOver | DragDropEvent::DragLeave
                    ));
                    debug_assert!(ev.bytes().is_empty());
                    count += usize::from(ev.drag_session_id() == DragSessionId(7));
                }
            }
        }
        (count, arena_bytes)
    });

    assert_eq!(allocs, 0, "1,000 hot drag cycles must perform 0 heap allocations");
    assert_eq!(total_arena_bytes, 0, "DragMove/DragOver/DragLeave must write 0 arena bytes");
    assert_eq!(total_events, 3_000);
}
