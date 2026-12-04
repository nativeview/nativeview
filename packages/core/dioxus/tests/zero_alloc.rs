//! Thread-local `CountingAlloc` zero-allocation guard for steady-state `DioxusSurface::dispatch_events`.

use nativeview_tables::TestIdExt;

use nativeview_abi::{EventBatchBuf, EventFlags, EventId, FrameId, Key64, SurfaceId, TimestampUs};
use nativeview_dioxus::prelude::*;
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn counting_alloc_positive_probe_detects_heap_allocation() {
    let (len, allocs) = count_allocs(|| {
        let mut v = Vec::with_capacity(64);
        v.push(42u8);
        std::hint::black_box(v).len()
    });
    assert_eq!(len, 1);
    assert!(allocs >= 1, "CountingAlloc must observe intentional heap allocation");
}

#[component]
fn ZeroAllocEventApp() -> Element {
    rsx! {
        view {
            test_id: "root-box",
            onpress: move |ev| {
                std::hint::black_box((ev.x, ev.y));
            },
            onkeydown: move |ev| {
                std::hint::black_box(ev.key.len());
            },
            view {
                test_id: "table-box",
                ontableevent: move |ev| {
                    std::hint::black_box(ev.payload.len());
                },
            }
        }
    }
}


#[test]
fn steady_state_dioxus_dispatch_events_reuses_slots_without_growing_allocs() {
    let mut surface = DioxusSurface::new(SurfaceId::ROOT, ZeroAllocEventApp);
    surface.reconcile(FrameId(1));

    let root = surface.store().find_by_test_id("root-box").expect("root-box mounted");
    let table_box = surface.store().find_by_test_id("table-box").expect("table-box mounted");
    let test_table = Key64::of("test.zero_alloc_table");

    let mut batch = EventBatchBuf::with_capacity(8, 256);
    // Warm EventSlots buffers (String/Vec capacities + Rc boxes) once.
    batch.push_press(SurfaceId::ROOT, root, TimestampUs(10), 12.0, 24.0);
    batch.push_key_down(
        SurfaceId::ROOT,
        root,
        TimestampUs(20),
        "ArrowRight",
        "ArrowRight",
        EventFlags::MOD_SHIFT,
        39,
    );
    batch.push_table_event_text(
        test_table,
        SurfaceId::ROOT,
        table_box,
        TimestampUs(30),
        EventId(0),
        EventFlags::EMPTY,
        [0; 6],
        "hello steady state",
    );
    assert!(surface.dispatch_events(batch.as_validated()));

    // Upstream dioxus-core 0.7.10 allocates exactly 2 boxes per bubbling event that NV cannot
    // reuse: `Event::new` → `Rc<RefCell<EventMetadata>>` and `handle_bubbling_event` → the
    // listener `vec![]` (docs/UPSTREAM.md). All three events below bubble.
    const DIOXUS_ALLOCS_PER_BUBBLING_EVENT: usize = 2;
    const EVENTS_PER_BATCH: usize = 3;
    let mut run_batch = |key: &str, text: &str| {
        batch.clear();
        batch.push_press(SurfaceId::ROOT, root, TimestampUs(100), 1.0, 2.0);
        batch.push_key_down(SurfaceId::ROOT, root, TimestampUs(110), key, key, EventFlags::EMPTY, 13);
        batch.push_table_event_text(
            test_table,
            SurfaceId::ROOT,
            table_box,
            TimestampUs(120),
            EventId(0),
            EventFlags::EMPTY,
            [0; 6],
            text,
        );
        surface.dispatch_events(batch.as_validated())
    };

    // NV-side work (EventSlots `Rc` boxes + `String` capacities) adds 0 allocations.
    let (handled_1, allocs_1) = count_allocs(|| run_batch("Enter", "hello"));
    assert!(handled_1);
    assert_eq!(
        allocs_1,
        EVENTS_PER_BATCH * DIOXUS_ALLOCS_PER_BUBBLING_EVENT,
        "steady-state dispatch_events must add 0 NV-side allocations on top of dioxus-core's per-event boxes"
    );

    // Payload size within warmed capacity does not change the count (String reuse).
    let (_, allocs_long) = count_allocs(|| run_batch("ArrowRight", "hello steady state"));
    assert_eq!(allocs_long, allocs_1, "payload strings must reuse warmed capacity");

    // Cost is linear in events, never growing with dispatch history.
    let (_, allocs_20) = count_allocs(|| {
        for _ in 0..20 {
            run_batch("Enter", "hello");
        }
    });
    assert_eq!(allocs_20, 20 * allocs_1, "per-batch allocations must not grow across dispatches");
}
