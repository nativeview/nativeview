//! Per-thread `CountingAlloc` zero-allocation guard for steady-state `NV_IFACE_DIRECT_HOST = 6`
//! direct event dispatch on [`DioxusSurface`] and [`DioxusRuntimeApp`].

#![cfg(not(target_arch = "wasm32"))]

nativeview_test_support::install_counting_allocator!();

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{FrameId, HostServiceId, SurfaceId, NV_DIRECT_EVENT_FLAG_RETAINED};
use nativeview_dioxus::prelude::*;
use nativeview_dioxus::{DioxusRuntimeApp, DioxusSurface};
use nativeview_engine::RuntimeApp;

const SVC_LINKING: HostServiceId = HostServiceId(0x7300_0001);
const SVC_SYSENV: HostServiceId = HostServiceId(0x7300_0002);
const SVC_UNSUBSCRIBED: HostServiceId = HostServiceId(0x7300_0003);

#[derive(Clone)]
struct SteadyCounters {
    non_retained_hits: Rc<Cell<usize>>,
    retained_hits: Rc<Cell<usize>>,
    total_bytes: Rc<Cell<usize>>,
}

fn steady_direct_app() -> Element {
    let counters = consume_context::<SteadyCounters>();

    for _ in 0..3 {
        let hits = Rc::clone(&counters.non_retained_hits);
        let bytes = Rc::clone(&counters.total_bytes);
        use_direct_event(SVC_LINKING, 1, move |payload| {
            hits.set(hits.get() + 1);
            bytes.set(bytes.get() + payload.len());
        });
    }

    for _ in 0..3 {
        let hits = Rc::clone(&counters.retained_hits);
        let bytes = Rc::clone(&counters.total_bytes);
        use_direct_event(SVC_SYSENV, 1, move |payload| {
            hits.set(hits.get() + 1);
            bytes.set(bytes.get() + payload.len());
        });
    }

    rsx! {
        view {
            nv_style: TypedStyle::col().width_px(240.0).height_px(60.0),
            text { "steady direct event zero-alloc" }
        }
    }
}

#[test]
fn steady_state_direct_event_dispatch_performs_zero_heap_allocations() {
    // Positive control + cross-thread isolation probe.
    nativeview_test_support::assert_counts_only_this_thread();

    let counters = SteadyCounters {
        non_retained_hits: Rc::new(Cell::new(0)),
        retained_hits: Rc::new(Cell::new(0)),
        total_bytes: Rc::new(Cell::new(0)),
    };
    let surface =
        DioxusSurface::new_with_context(SurfaceId::ROOT, steady_direct_app, counters.clone());
    let mut app = DioxusRuntimeApp::new(surface);
    let _ = app.render_frame(FrameId(1));

    // Warm retained snapshot buffer capacity once (24 bytes).
    let warm_retained = b"theme=dark;scale=1000   ";
    assert!(app.dispatch_direct_event(
        SVC_SYSENV,
        1,
        NV_DIRECT_EVENT_FLAG_RETAINED,
        warm_retained,
    ));
    assert!(app.dispatch_direct_event(SVC_LINKING, 1, 0, b"myapp://warm"));

    counters.non_retained_hits.set(0);
    counters.retained_hits.set(0);
    counters.total_bytes.set(0);

    // 1. 1,000 non-retained dispatches to 3 subscribers -> 0 heap allocations.
    let (delivered_nr, allocs_nr) = nativeview_test_support::count_allocs(|| {
        let mut count = 0usize;
        for _ in 0..1_000 {
            if app.dispatch_direct_event(SVC_LINKING, 1, 0, b"myapp://orders/99") {
                count += 1;
            }
        }
        count
    });
    assert_eq!(delivered_nr, 1_000);
    assert_eq!(counters.non_retained_hits.get(), 3_000);
    assert_eq!(
        allocs_nr, 0,
        "steady-state non-retained dispatch_direct_event must perform 0 heap allocations"
    );

    // 2. 1,000 retained dispatches updating existing snapshot in place -> 0 heap allocations.
    let (delivered_ret, allocs_ret) = nativeview_test_support::count_allocs(|| {
        let mut count = 0usize;
        for _ in 0..1_000 {
            if app.dispatch_direct_event(
                SVC_SYSENV,
                1,
                NV_DIRECT_EVENT_FLAG_RETAINED,
                b"theme=light;scale=1500",
            ) {
                count += 1;
            }
        }
        count
    });
    assert_eq!(delivered_ret, 1_000);
    assert_eq!(counters.retained_hits.get(), 3_000);
    assert_eq!(
        allocs_ret, 0,
        "steady-state retained dispatch_direct_event (in-place update) must perform 0 heap allocations"
    );

    // 3. 1,000 dispatches with 0 matching subscribers -> 0 heap allocations.
    let (delivered_unsub, allocs_unsub) = nativeview_test_support::count_allocs(|| {
        let mut count = 0usize;
        for _ in 0..1_000 {
            if app.dispatch_direct_event(SVC_UNSUBSCRIBED, 7, 0, b"ignored") {
                count += 1;
            }
        }
        count
    });
    assert_eq!(delivered_unsub, 0);
    assert_eq!(
        allocs_unsub, 0,
        "unsubscribed dispatch_direct_event must perform 0 heap allocations"
    );

    // 4. Direct `DioxusSurface::dispatch_direct_event` (used by `NvApp` / `cdylib` path) -> 0 allocs.
    let (delivered_surface, allocs_surface) = nativeview_test_support::count_allocs(|| {
        let mut count = 0usize;
        for _ in 0..500 {
            if app
                .surface_mut()
                .dispatch_direct_event(SVC_LINKING, 1, 0, b"myapp://surface")
            {
                count += 1;
            }
        }
        count
    });
    assert_eq!(delivered_surface, 500);
    assert_eq!(
        allocs_surface, 0,
        "steady-state DioxusSurface::dispatch_direct_event must perform 0 heap allocations"
    );
}

#[test]
fn session_filter_skips_mismatched_and_unbound_with_zero_allocs_and_updates_dynamically() {
    nativeview_test_support::assert_counts_only_this_thread();

    let bus = DirectEventBus::new();
    let svc = HostServiceId(0x7300_0099);
    let ev = 5u32;

    let hits_s1 = Rc::new(Cell::new(0usize));
    let hits_s2 = Rc::new(Cell::new(0usize));
    let hits_unbound = Rc::new(Cell::new(0usize));
    let last_s1_len = Rc::new(Cell::new(0usize));

    let h1 = Rc::clone(&hits_s1);
    let l1 = Rc::clone(&last_s1_len);
    let sub1 = bus.subscribe_for_session(svc, ev, Some(1), move |payload| {
        h1.set(h1.get() + 1);
        l1.set(payload.len());
    });
    let h2 = Rc::clone(&hits_s2);
    let _sub2 = bus.subscribe_for_session(svc, ev, Some(2), move |_| {
        h2.set(h2.get() + 1);
    });
    let hu = Rc::clone(&hits_unbound);
    let sub_unbound = bus.subscribe_for_session(svc, ev, None, move |_| {
        hu.set(hu.get() + 1);
    });

    let mut payload_s0 = [0u8; 12];
    payload_s0[..4].copy_from_slice(&0u32.to_le_bytes());
    let mut payload_s1 = [0u8; 12];
    payload_s1[..4].copy_from_slice(&1u32.to_le_bytes());
    let mut payload_s2 = [0u8; 12];
    payload_s2[..4].copy_from_slice(&2u32.to_le_bytes());
    let mut payload_s99 = [0u8; 12];
    payload_s99[..4].copy_from_slice(&99u32.to_le_bytes());

    // (a) Mismatched session_id skips all callbacks with 0 heap allocations.
    let (delivered_mismatch, allocs_mismatch) = nativeview_test_support::count_allocs(|| {
        let mut delivered = 0usize;
        for _ in 0..500 {
            if bus.dispatch(svc, ev, 0, &payload_s99) {
                delivered += 1;
            }
            // Short payloads (< 4 bytes) must also safely skip without panicking or allocating.
            if bus.dispatch(svc, ev, 0, &[1, 2]) {
                delivered += 1;
            }
        }
        delivered
    });
    assert_eq!(delivered_mismatch, 0);
    assert_eq!(allocs_mismatch, 0, "mismatched session_id must perform 0 heap allocations");
    assert_eq!(hits_s1.get(), 0);
    assert_eq!(hits_s2.get(), 0);
    assert_eq!(hits_unbound.get(), 0);

    // (b) Matching session_id delivers only to the matching subscriber with 0 allocations.
    let (delivered_s1, allocs_s1) = nativeview_test_support::count_allocs(|| {
        let mut delivered = 0usize;
        for _ in 0..200 {
            if bus.dispatch(svc, ev, 0, &payload_s1) {
                delivered += 1;
            }
        }
        delivered
    });
    assert_eq!(delivered_s1, 200);
    assert_eq!(allocs_s1, 0, "matching session_id dispatch must perform 0 heap allocations");
    assert_eq!(hits_s1.get(), 200);
    assert_eq!(last_s1_len.get(), 12);
    assert_eq!(hits_s2.get(), 0);
    assert_eq!(hits_unbound.get(), 0);

    // (c) `set_session_id` updates the filter dynamically without re-subscribing (same sub ID, 0 allocs).
    let sub1_id = sub1.id();
    let count_before = bus.subscriber_count();
    let ((), allocs_rebind) = nativeview_test_support::count_allocs(|| {
        sub1.set_session_id(Some(2));
    });
    assert_eq!(allocs_rebind, 0);
    assert_eq!(sub1.id(), sub1_id);
    assert_eq!(bus.subscriber_count(), count_before);

    assert!(!bus.dispatch(svc, ev, 0, &payload_s1));
    assert!(bus.dispatch(svc, ev, 0, &payload_s2));
    assert_eq!(hits_s1.get(), 201);
    assert_eq!(hits_s2.get(), 1);

    // (d) `None` suppresses delivery even for payloads starting with `0` or `u32::MAX`, while
    // `Some(0)` and `Some(u32::MAX)` match strictly their exact session IDs (zero sentinel footguns).
    let mut payload_max = [0u8; 8];
    payload_max[..4].copy_from_slice(&u32::MAX.to_le_bytes());
    sub1.set_session_id(None);
    let (delivered_none, allocs_none) = nativeview_test_support::count_allocs(|| {
        bus.dispatch(svc, ev, 0, &payload_s0) || bus.dispatch(svc, ev, 0, &payload_max)
    });
    assert!(!delivered_none);
    assert_eq!(allocs_none, 0);
    assert_eq!(hits_unbound.get(), 0);

    sub_unbound.set_session_id(Some(0));
    let (delivered_zero, allocs_zero) = nativeview_test_support::count_allocs(|| {
        let m_other = bus.dispatch(svc, ev, 0, &payload_s99);
        let m_zero = bus.dispatch(svc, ev, 0, &payload_s0);
        !m_other && m_zero
    });
    assert!(delivered_zero);
    assert_eq!(allocs_zero, 0);
    assert_eq!(hits_unbound.get(), 1);

    sub_unbound.set_session_id(Some(u32::MAX));
    let (delivered_max, allocs_max) =
        nativeview_test_support::count_allocs(|| bus.dispatch(svc, ev, 0, &payload_max));
    assert!(delivered_max);
    assert_eq!(allocs_max, 0);
    assert_eq!(hits_unbound.get(), 2);
}
