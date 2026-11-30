//! Per-thread `CountingAlloc` zero-allocation guard for steady-state `NVE_IFACE_DIRECT_HOST = 6`
//! direct event dispatch on [`DioxusSurface`] and [`DioxusRuntimeApp`].

#![cfg(not(target_arch = "wasm32"))]

nve_test_support::install_counting_allocator!();

use std::cell::Cell;
use std::rc::Rc;

use nve_abi::{FrameId, HostServiceId, SurfaceId, NVE_DIRECT_EVENT_FLAG_RETAINED};
use nve_dioxus::prelude::*;
use nve_dioxus::{DioxusRuntimeApp, DioxusSurface};
use nve_engine::RuntimeApp;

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
            nve_style: TypedStyle::col().width_px(240.0).height_px(60.0),
            text { "steady direct event zero-alloc" }
        }
    }
}

#[test]
fn steady_state_direct_event_dispatch_performs_zero_heap_allocations() {
    // Positive control + cross-thread isolation probe.
    nve_test_support::assert_counts_only_this_thread();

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
        NVE_DIRECT_EVENT_FLAG_RETAINED,
        warm_retained,
    ));
    assert!(app.dispatch_direct_event(SVC_LINKING, 1, 0, b"myapp://warm"));

    counters.non_retained_hits.set(0);
    counters.retained_hits.set(0);
    counters.total_bytes.set(0);

    // 1. 1,000 non-retained dispatches to 3 subscribers -> 0 heap allocations.
    let (delivered_nr, allocs_nr) = nve_test_support::count_allocs(|| {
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
    let (delivered_ret, allocs_ret) = nve_test_support::count_allocs(|| {
        let mut count = 0usize;
        for _ in 0..1_000 {
            if app.dispatch_direct_event(
                SVC_SYSENV,
                1,
                NVE_DIRECT_EVENT_FLAG_RETAINED,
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
    let (delivered_unsub, allocs_unsub) = nve_test_support::count_allocs(|| {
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

    // 4. Direct `DioxusSurface::dispatch_direct_event` (used by `NveApp` / `cdylib` path) -> 0 allocs.
    let (delivered_surface, allocs_surface) = nve_test_support::count_allocs(|| {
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
