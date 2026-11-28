//! Zero-allocation `CountingAlloc` guard for hot drag events (`DragMove`, `DragOver`, `DragLeave`).
//!
//! Enforces that 1,000 warm cycles of pushing, validating (`ValidatedEvents::try_from_raw`), and
//! reading hot drag events perform **0 heap allocations** and write **0 bytes** into the event arena.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;

use nve_abi::{
    DragDropEvent, DragEventMeta, DragOutcomeFlags, DragSessionId, DragSourceKind, EventBatchBuf,
    EventFlags, NodeId, SurfaceId, TimestampUs, ValidatedEvents, NVE_DROP_EFFECT_COPY,
};

struct CountingAlloc;

thread_local! {
    static TRACK_THREAD: Cell<bool> = const { Cell::new(false) };
    static THREAD_ALLOCS: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: Delegates directly to `System`, counting allocations only on the tracked thread.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = TRACK_THREAD.try_with(|flag| {
            if flag.get() {
                let _ = THREAD_ALLOCS.try_with(|c| c.set(c.get().wrapping_add(1)));
            }
        });
        // SAFETY: Forwards the caller's layout contract directly to `System::alloc`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: Forwards the caller's pointer and layout directly to `System::dealloc`.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let _ = TRACK_THREAD.try_with(|flag| {
            if flag.get() {
                let _ = THREAD_ALLOCS.try_with(|c| c.set(c.get().wrapping_add(1)));
            }
        });
        // SAFETY: Forwards the caller's pointer, layout, and new size directly to `System::realloc`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn count_thread_allocs<R>(f: impl FnOnce() -> R) -> (usize, R) {
    THREAD_ALLOCS.with(|c| c.set(0));
    TRACK_THREAD.with(|flag| flag.set(true));
    let out = f();
    TRACK_THREAD.with(|flag| flag.set(false));
    (THREAD_ALLOCS.with(Cell::get), out)
}

#[test]
fn hot_drag_move_over_leave_zero_alloc_and_zero_arena_bytes() {
    // Positive control probe: prove CountingAlloc catches real heap allocations.
    let (probe_allocs, probe_len) = count_thread_allocs(|| {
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
        drop_effect: NVE_DROP_EFFECT_COPY,
        allowed_effects: NVE_DROP_EFFECT_COPY,
        outcome_flags: DragOutcomeFlags::EMPTY,
        source_node: src,
        item_count: 1,
    };

    // Warm one cycle before measuring.
    batch.push_drag_move(SurfaceId::ROOT, src, TimestampUs(1), 10.0, 20.0, meta, EventFlags::EMPTY);
    batch.push_drag_over(SurfaceId::ROOT, dst, TimestampUs(2), 12.0, 22.0, meta, EventFlags::EMPTY);
    batch.push_drag_leave(SurfaceId::ROOT, dst, TimestampUs(3), 14.0, 24.0, meta, EventFlags::NO_BUBBLE);
    assert_eq!(batch.as_raw_batch().bytes_len.raw(), 0);

    let (allocs, (total_events, total_arena_bytes)) = count_thread_allocs(|| {
        let mut count = 0usize;
        let mut arena_bytes = 0usize;
        for i in 0..1_000u32 {
            batch.clear();
            let x = black_box(i as f32 * 0.5);
            let y = black_box(i as f32 * 0.25);
            let ts = TimestampUs(u64::from(i) * 16_000);
            batch.push_drag_move(SurfaceId::ROOT, src, ts, x, y, meta, EventFlags::EMPTY);
            batch.push_drag_over(SurfaceId::ROOT, dst, ts, x, y, meta, EventFlags::EMPTY);
            batch.push_drag_leave(SurfaceId::ROOT, dst, ts, x, y, meta, EventFlags::NO_BUBBLE);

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
