//! Zero-heap guards for `nve-tv-web` (`WebTvController::handle_key` on warm spatial nav and
//! Tizen/webOS remote action dispatch), counted per thread so parallel tests never skew results.

use core::alloc::{GlobalAlloc, Layout};
use std::alloc::System;
use std::cell::Cell;

use nve_backend_web::{WebBackend, WebKeyDisposition, WebKeyEventInfo};
use nve_tv::{NodeId, SpatialFocusGroupId, SpatialFocusNode, SpatialRect, WebTvPlatform};
use nve_tv_web::{WebTvConfig, WebTvController};

struct CountingAlloc;

thread_local! {
    static THREAD_ALLOCS: Cell<usize> = const { Cell::new(0) };
}

fn record_alloc() {
    let _ = THREAD_ALLOCS.try_with(|n| n.set(n.get() + 1));
}

// SAFETY: forwards unchanged arguments to `System`, upholding `GlobalAlloc`; counter is
// const-initialized thread-local state and never allocates.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record_alloc();
        // SAFETY: forwarded unchanged from caller to `System`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr`/`layout` originate from `System::alloc`.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        record_alloc();
        // SAFETY: `ptr`/`layout` originate from `System::alloc`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn allocations<R>(f: impl FnOnce() -> R) -> (usize, R) {
    let before = THREAD_ALLOCS.with(Cell::get);
    let out = f();
    (THREAD_ALLOCS.with(Cell::get) - before, out)
}

#[test]
fn counter_observes_allocations_on_this_thread() {
    let (allocs, v) = allocations(|| Vec::<u64>::with_capacity(4));
    assert_eq!((allocs, v.capacity()), (1, 4));
}

#[test]
fn warm_controller_spatial_and_tizen_webos_dispatch_allocate_nothing() {
    let mut tizen_backend = WebBackend::new();
    let tizen_tv = WebTvController::install(
        &mut tizen_backend,
        WebTvConfig {
            wrap_axis: true,
            ..WebTvConfig::for_platform(WebTvPlatform::Tizen)
        },
    );
    tizen_tv.with_engine(|engine| {
        for row in 0..5u32 {
            let group = SpatialFocusGroupId(row + 1);
            for col in 0..10u32 {
                let id = NodeId::new(row * 10 + col + 1, 0);
                let rect = SpatialRect::new(col as f32 * 120.0, row as f32 * 90.0, 100.0, 80.0);
                engine.register(SpatialFocusNode::new(id, rect).with_group(group));
            }
        }
    });
    tizen_tv.set_action_handler(|_, _| true);

    // Warm up per-group memory slots before measuring the 0-alloc steady state.
    for info in [
        WebKeyEventInfo::new("ArrowRight", "ArrowRight", 39),
        WebKeyEventInfo::new("ArrowDown", "ArrowDown", 40),
        WebKeyEventInfo::new("ArrowDown", "ArrowDown", 40),
        WebKeyEventInfo::new("ArrowDown", "ArrowDown", 40),
        WebKeyEventInfo::new("ArrowDown", "ArrowDown", 40),
        WebKeyEventInfo::new("ArrowDown", "ArrowDown", 40),
    ] {
        assert_eq!(
            tizen_backend.intercept_key(&info),
            WebKeyDisposition::ConsumedPreventDefault
        );
    }

    let mut webos_backend = WebBackend::new();
    let webos_tv = WebTvController::install(
        &mut webos_backend,
        WebTvConfig::for_platform(WebTvPlatform::WebOs),
    );
    webos_tv.set_action_handler(|_, _| true);

    let tizen_keys = [
        WebKeyEventInfo::new("ArrowRight", "ArrowRight", 39),
        WebKeyEventInfo::new("ArrowRight", "ArrowRight", 39),
        WebKeyEventInfo::new("ArrowDown", "ArrowDown", 40),
        WebKeyEventInfo::new("ArrowLeft", "ArrowLeft", 37),
        WebKeyEventInfo::new("ArrowUp", "ArrowUp", 38),
        WebKeyEventInfo::new("ArrowDown", "ArrowDown", 40),
        WebKeyEventInfo::new("Unidentified", "", 10009),
        WebKeyEventInfo::new("Unidentified", "", 10252),
        WebKeyEventInfo::new("Unidentified", "", 415),
        WebKeyEventInfo::new("Unidentified", "", 403),
        WebKeyEventInfo::new("Unidentified", "", 10182),
    ];
    let webos_keys = [
        WebKeyEventInfo::new("Unidentified", "", 461),
        WebKeyEventInfo::new("PageUp", "PageUp", 33),
        WebKeyEventInfo::new("PageDown", "PageDown", 34),
        WebKeyEventInfo::new("Unidentified", "", 457),
    ];

    let (allocs, (consumed, moves)) = allocations(|| {
        let mut count = 0usize;
        let mut moved = 0usize;
        let mut last_focus = tizen_tv.with_engine(|e| e.focused()).flatten();
        for _ in 0..200 {
            for info in &tizen_keys {
                if tizen_backend.intercept_key(info) == WebKeyDisposition::ConsumedPreventDefault {
                    count += 1;
                }
                let next_focus = tizen_tv.with_engine(|e| e.focused()).flatten();
                if next_focus != last_focus {
                    moved += 1;
                    last_focus = next_focus;
                }
            }
            for info in &webos_keys {
                if webos_backend.intercept_key(info) == WebKeyDisposition::ConsumedPreventDefault {
                    count += 1;
                }
            }
        }
        (count, moved)
    });
    assert_eq!(consumed, 200 * (tizen_keys.len() + webos_keys.len()));
    assert!(
        moves >= 200 * 5,
        "expected active 4-direction + group-wrap navigation, got only {moves} focus moves"
    );
    assert_eq!(
        allocs, 0,
        "warm WebTvController spatial + Tizen/webOS dispatch must not allocate"
    );
}
