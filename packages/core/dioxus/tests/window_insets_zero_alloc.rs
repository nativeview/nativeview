//! Thread-local `CountingAlloc` zero-allocation, surgical re-render isolation, and hot-reload
//! replay guards for canonical `SERVICE_WINDOW` `KeyboardInsets` / `SafeAreaInsets` push events.

use std::alloc::{GlobalAlloc, Layout as AllocLayout, System};
use std::cell::Cell;

use nve_abi::{
    HostServiceId, NveHostEventBatchBuilder, SurfaceId, NVE_EVENT_WINDOW_KEYBOARD_INSETS,
    NVE_EVENT_WINDOW_SAFE_AREA_INSETS, NVE_KEYBOARD_INSET_FLAG_INTERACTIVE_DISMISS,
    NVE_KEYBOARD_INSET_FLAG_VISIBLE, SERVICE_WINDOW,
};
use nve_dioxus::prelude::*;
use nve_dioxus::DioxusRuntimeApp;
use nve_engine::{RuntimeApp, Viewport};
use nve_runtime::RuntimeBuilder;

struct CountingAlloc;

thread_local! {
    static TRACK_THREAD: Cell<bool> = const { Cell::new(false) };
    static THREAD_ALLOCS: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: Delegates directly to `System` allocator while counting allocations only on the active thread.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: AllocLayout) -> *mut u8 {
        TRACK_THREAD.with(|active| {
            if active.get() {
                THREAD_ALLOCS.with(|c| c.set(c.get() + 1));
            }
        });
        // SAFETY: Forwards exact layout to `System::alloc`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: AllocLayout) {
        // SAFETY: Forwards exact pointer and layout to `System::dealloc`.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: AllocLayout, new_size: usize) -> *mut u8 {
        TRACK_THREAD.with(|active| {
            if active.get() {
                THREAD_ALLOCS.with(|c| c.set(c.get() + 1));
            }
        });
        // SAFETY: Forwards exact arguments to `System::realloc`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

fn measure_allocs<R>(f: impl FnOnce() -> R) -> (usize, R) {
    THREAD_ALLOCS.with(|c| c.set(0));
    TRACK_THREAD.with(|a| a.set(true));
    let out = f();
    TRACK_THREAD.with(|a| a.set(false));
    let count = THREAD_ALLOCS.with(Cell::get);
    (count, out)
}

#[inline]
fn encode_keyboard_insets(height: f32, duration_ms: u16, flags: u16) -> [u8; 8] {
    let mut out = [0u8; 8];
    out[0..4].copy_from_slice(&height.to_le_bytes());
    out[4..6].copy_from_slice(&duration_ms.to_le_bytes());
    out[6..8].copy_from_slice(&flags.to_le_bytes());
    out
}

#[inline]
fn encode_safe_area_insets(top: f32, right: f32, bottom: f32, left: f32) -> [u8; 16] {
    let mut out = [0u8; 16];
    out[0..4].copy_from_slice(&top.to_le_bytes());
    out[4..8].copy_from_slice(&right.to_le_bytes());
    out[8..12].copy_from_slice(&bottom.to_le_bytes());
    out[12..16].copy_from_slice(&left.to_le_bytes());
    out
}

thread_local! {
    static SUBSCRIBER_RENDERS: Cell<usize> = const { Cell::new(0) };
    static SIBLING_RENDERS: Cell<usize> = const { Cell::new(0) };
    static LAST_KB_HEIGHT_BITS: Cell<u32> = const { Cell::new(0) };
    static LAST_KB_META: Cell<u32> = const { Cell::new(0) };
    static LAST_SAFE_TOP_BITS: Cell<u32> = const { Cell::new(0) };
    static LAST_SAFE_BOTTOM_BITS: Cell<u32> = const { Cell::new(0) };
}

fn reset_counters() {
    SUBSCRIBER_RENDERS.with(|c| c.set(0));
    SIBLING_RENDERS.with(|c| c.set(0));
    LAST_KB_HEIGHT_BITS.with(|c| c.set(0));
    LAST_KB_META.with(|c| c.set(0));
    LAST_SAFE_TOP_BITS.with(|c| c.set(0));
    LAST_SAFE_BOTTOM_BITS.with(|c| c.set(0));
}

#[component]
fn KeyboardSubscriber() -> Element {
    let kb = use_trait::<KeyboardInsets>();
    let sa = use_trait::<SafeAreaInsets>();
    SUBSCRIBER_RENDERS.with(|c| c.set(c.get() + 1));
    LAST_KB_HEIGHT_BITS.with(|c| c.set(kb.height.to_bits()));
    LAST_KB_META.with(|c| {
        c.set(u32::from(kb.animation_duration_ms) | (u32::from(kb.flags.bits()) << 16));
    });
    LAST_SAFE_TOP_BITS.with(|c| c.set(sa.top.to_bits()));
    LAST_SAFE_BOTTOM_BITS.with(|c| c.set(sa.bottom.to_bits()));
    let bottom_pad = kb.effective_bottom_inset(sa.bottom);
    rsx! {
        view {
            test_id: "kb-subscriber",
            nve_style: TypedStyle::new().width_pct(100.0).padding_bottom(bottom_pad),
            text { "composer" }
        }
    }
}

#[component]
fn UnrelatedSibling() -> Element {
    SIBLING_RENDERS.with(|c| c.set(c.get() + 1));
    rsx! {
        view {
            test_id: "unrelated-sibling",
            text { "static sibling" }
        }
    }
}

#[component]
fn WindowInsetsTestApp() -> Element {
    rsx! {
        view {
            nve_style: TypedStyle::new().width_px(390.0).height_px(844.0).flex_col(),
            UnrelatedSibling {}
            KeyboardSubscriber {}
        }
    }
}

#[component]
fn UnsubscribedApp() -> Element {
    rsx! {
        view {
            test_id: "unsubscribed-root",
            text { "no trait listeners" }
        }
    }
}

fn new_test_runtime() -> nve_runtime::SurfaceRuntime {
    RuntimeBuilder::new()
        .viewport(Viewport {
            width: 390.0,
            height: 844.0,
            scale_factor: 3.0,
        })
        .build()
}

#[test]
fn counting_alloc_positive_probe_detects_heap_allocation() {
    let (allocs, len) = measure_allocs(|| {
        let mut v = Vec::with_capacity(64);
        v.push(42u8);
        std::hint::black_box(v).len()
    });
    assert_eq!(len, 1);
    assert!(allocs >= 1, "CountingAlloc must observe intentional heap allocation");
}

#[test]
fn steady_state_window_insets_zero_alloc_and_zero_sibling_rerenders() {
    reset_counters();

    // 0) Unsubscribed `DioxusRuntimeApp::dispatch_host_events` must perform 0 heap allocations
    //    across 120Hz updates (decode + `TraitStore::set::<KeyboardInsets>` is 100% stack-only).
    let mut unsub_app = DioxusRuntimeApp::new(DioxusSurface::new(SurfaceId::ROOT, UnsubscribedApp));
    let _ = unsub_app.render_frame(nve_abi::FrameId(1));
    let mut builder = NveHostEventBatchBuilder::with_capacity(128);
    let (unsub_allocs, unsub_changed) = measure_allocs(|| {
        let mut changed = 0usize;
        for step in 0..120u32 {
            let h = 120.0 + (step as f32) * 2.0;
            let payload = encode_keyboard_insets(h, 0, NVE_KEYBOARD_INSET_FLAG_VISIBLE as u16);
            builder.clear();
            builder
                .push_push(SERVICE_WINDOW, NVE_EVENT_WINDOW_KEYBOARD_INSETS, &payload)
                .expect("push kb");
            if unsub_app.dispatch_host_events(builder.as_bytes()) {
                changed += 1;
            }
        }
        changed
    });
    assert_eq!(unsub_changed, 120);
    assert_eq!(
        unsub_allocs, 0,
        "unsubscribed DioxusRuntimeApp::dispatch_host_events must perform 0 heap allocations"
    );

    // 1) Subscribed `DioxusRuntimeApp::dispatch_host_events` zero-NVE-alloc guard:
    //    `ReactiveTraitStore`'s reusable `TraitSubscriberList` + scratch buffer adds 0 NVE-side
    //    allocations; only upstream `dioxus-core 0.7.10`'s `ReactiveContext::mark_dirty()`
    //    allocates 1 `futures_channel::mpsc::UnboundedSender` node per notified subscriber.
    let mut direct_app = DioxusRuntimeApp::new(DioxusSurface::new(SurfaceId::ROOT, WindowInsetsTestApp));
    let _ = direct_app.render_frame(nve_abi::FrameId(1));

    // Warm the KeyboardInsets & SafeAreaInsets trait slots + notify_scratch capacity once.
    {
        builder.clear();
        builder
            .push_push(
                SERVICE_WINDOW,
                NVE_EVENT_WINDOW_SAFE_AREA_INSETS,
                &encode_safe_area_insets(48.0, 0.0, 34.0, 0.0),
            )
            .expect("push safe");
        builder
            .push_push(
                SERVICE_WINDOW,
                NVE_EVENT_WINDOW_KEYBOARD_INSETS,
                &encode_keyboard_insets(200.0, 250, NVE_KEYBOARD_INSET_FLAG_VISIBLE as u16),
            )
            .expect("push kb");
        assert!(direct_app.dispatch_host_events(builder.as_bytes()));
    }

    const DIOXUS_UNBOUNDED_SEND_ALLOCS_PER_SUBSCRIBER: usize = 1;
    let (dispatch_allocs, changed_count) = measure_allocs(|| {
        let mut changed = 0usize;
        for step in 0..120u32 {
            let h = 120.0 + (step as f32) * 2.0;
            let payload = encode_keyboard_insets(h, 0, NVE_KEYBOARD_INSET_FLAG_VISIBLE as u16);
            builder.clear();
            builder
                .push_push(SERVICE_WINDOW, NVE_EVENT_WINDOW_KEYBOARD_INSETS, &payload)
                .expect("push kb");
            if direct_app.dispatch_host_events(builder.as_bytes()) {
                changed += 1;
            }
        }
        changed
    });
    assert_eq!(changed_count, 120);
    assert_eq!(
        dispatch_allocs,
        120 * DIOXUS_UNBOUNDED_SEND_ALLOCS_PER_SUBSCRIBER,
        "steady-state DioxusRuntimeApp::dispatch_host_events must add 0 NVE-side allocations"
    );

    // Duplicate payload must neither allocate nor dirty the trait signal.
    let dup_payload = encode_keyboard_insets(120.0 + 119.0 * 2.0, 0, NVE_KEYBOARD_INSET_FLAG_VISIBLE as u16);
    let (dup_allocs, dup_changed) = measure_allocs(|| {
        builder.clear();
        builder
            .push_push(SERVICE_WINDOW, NVE_EVENT_WINDOW_KEYBOARD_INSETS, &dup_payload)
            .expect("push dup");
        direct_app.dispatch_host_events(builder.as_bytes())
    });
    assert!(!dup_changed);
    assert_eq!(dup_allocs, 0, "duplicate inset push must perform 0 heap allocations");

    // 2) End-to-end `SurfaceRuntime` 120Hz push latch (0 allocs) + surgical subscriber isolation
    //    (0 sibling re-renders!).
    let mut rt = new_test_runtime();
    rt.attach_app(Box::new(DioxusRuntimeApp::new(DioxusSurface::new(
        SurfaceId::ROOT,
        WindowInsetsTestApp,
    ))))
    .expect("attach app");
    rt.tick(1.0 / 120.0).expect("initial tick");

    rt.push_host_event(
        HostServiceId(SERVICE_WINDOW),
        NVE_EVENT_WINDOW_SAFE_AREA_INSETS,
        &encode_safe_area_insets(48.0, 0.0, 34.0, 0.0),
    )
    .expect("push safe area");
    rt.push_host_event(
        HostServiceId(SERVICE_WINDOW),
        NVE_EVENT_WINDOW_KEYBOARD_INSETS,
        &encode_keyboard_insets(180.0, 250, NVE_KEYBOARD_INSET_FLAG_VISIBLE as u16),
    )
    .expect("push warm kb");
    rt.tick(1.0 / 120.0).expect("warm inset tick");
    assert_eq!(f32::from_bits(LAST_SAFE_TOP_BITS.with(Cell::get)), 48.0);
    assert_eq!(f32::from_bits(LAST_SAFE_BOTTOM_BITS.with(Cell::get)), 34.0);
    assert_eq!(f32::from_bits(LAST_KB_HEIGHT_BITS.with(Cell::get)), 180.0);

    // 120 consecutive coalesced `push_host_event` calls on `SurfaceRuntime` must allocate 0 bytes.
    let (push_allocs, ()) = measure_allocs(|| {
        for step in 1..=120u32 {
            let h = 180.0 + step as f32;
            let payload = encode_keyboard_insets(h, 0, NVE_KEYBOARD_INSET_FLAG_VISIBLE as u16);
            rt.push_host_event(
                HostServiceId(SERVICE_WINDOW),
                NVE_EVENT_WINDOW_KEYBOARD_INSETS,
                &payload,
            )
            .expect("push kb");
        }
    });
    assert_eq!(
        push_allocs, 0,
        "120Hz SurfaceRuntime::push_host_event(SERVICE_WINDOW) coalescing latch must allocate 0 bytes"
    );

    let sib_before = SIBLING_RENDERS.with(Cell::get);
    let sub_before = SUBSCRIBER_RENDERS.with(Cell::get);

    // Coalesced batch delivers the latest height (300.0) in one tick without touching sibling.
    rt.tick(1.0 / 120.0).expect("coalesced tick");
    assert_eq!(f32::from_bits(LAST_KB_HEIGHT_BITS.with(Cell::get)), 300.0);
    assert_eq!(SUBSCRIBER_RENDERS.with(Cell::get), sub_before + 1);
    assert_eq!(
        SIBLING_RENDERS.with(Cell::get),
        sib_before,
        "unrelated sibling must NOT re-render when KeyboardInsets updates"
    );

    // Three more distinct frames + one duplicate frame.
    for &h in &[260.0f32, 320.0f32, 0.0f32] {
        let flags = if h > 0.0 {
            NVE_KEYBOARD_INSET_FLAG_VISIBLE as u16
        } else {
            0u16
        };
        rt.push_host_event(
            HostServiceId(SERVICE_WINDOW),
            NVE_EVENT_WINDOW_KEYBOARD_INSETS,
            &encode_keyboard_insets(h, 0, flags),
        )
        .expect("push frame");
        rt.tick(1.0 / 120.0).expect("frame tick");
        assert_eq!(f32::from_bits(LAST_KB_HEIGHT_BITS.with(Cell::get)), h);
    }
    assert_eq!(SUBSCRIBER_RENDERS.with(Cell::get), sub_before + 4);
    assert_eq!(SIBLING_RENDERS.with(Cell::get), sib_before);

    // Duplicate hide push must cause 0 subscriber re-renders and 0 sibling re-renders.
    rt.push_host_event(
        HostServiceId(SERVICE_WINDOW),
        NVE_EVENT_WINDOW_KEYBOARD_INSETS,
        &encode_keyboard_insets(0.0, 0, 0),
    )
    .expect("push duplicate hide");
    rt.tick(1.0 / 120.0).expect("dup tick");
    assert_eq!(SUBSCRIBER_RENDERS.with(Cell::get), sub_before + 4);
    assert_eq!(SIBLING_RENDERS.with(Cell::get), sib_before);
}

#[test]
fn hot_reload_reattach_replays_latched_safe_area_and_keyboard_insets_on_tick_zero() {
    reset_counters();
    let mut rt = new_test_runtime();
    let expected_flags = (NVE_KEYBOARD_INSET_FLAG_VISIBLE | NVE_KEYBOARD_INSET_FLAG_INTERACTIVE_DISMISS) as u16;

    // Push insets BEFORE any app is attached (cold-start host timing).
    rt.push_host_event(
        HostServiceId(SERVICE_WINDOW),
        NVE_EVENT_WINDOW_SAFE_AREA_INSETS,
        &encode_safe_area_insets(54.0, 4.0, 34.0, 4.0),
    )
    .expect("cold push safe area");
    rt.push_host_event(
        HostServiceId(SERVICE_WINDOW),
        NVE_EVENT_WINDOW_KEYBOARD_INSETS,
        &encode_keyboard_insets(316.0, 250, expected_flags),
    )
    .expect("cold push kb");

    // App A attaches and receives both latched traits immediately on tick 0.
    reset_counters();

    rt.attach_app(Box::new(DioxusRuntimeApp::new(DioxusSurface::new(
        SurfaceId::ROOT,
        WindowInsetsTestApp,
    ))))
    .expect("attach app A");
    rt.tick(1.0 / 60.0).expect("app A tick 0");

    assert_eq!(f32::from_bits(LAST_SAFE_TOP_BITS.with(Cell::get)), 54.0);
    assert_eq!(f32::from_bits(LAST_SAFE_BOTTOM_BITS.with(Cell::get)), 34.0);
    assert_eq!(f32::from_bits(LAST_KB_HEIGHT_BITS.with(Cell::get)), 316.0);
    assert_eq!(
        LAST_KB_META.with(Cell::get),
        250u32 | (u32::from(expected_flags) << 16)
    );

    // Hot-reload: swap to brand-new App B WITHOUT the host re-pushing anything.
    reset_counters();

    rt.attach_app(Box::new(DioxusRuntimeApp::new(DioxusSurface::new(
        SurfaceId::ROOT,
        WindowInsetsTestApp,
    ))))
    .expect("hot-reload attach app B");
    rt.tick(1.0 / 60.0).expect("app B tick 0");

    assert_eq!(
        f32::from_bits(LAST_SAFE_TOP_BITS.with(Cell::get)),
        54.0,
        "hot-reloaded app must receive re-armed SafeAreaInsets on tick 0"
    );
    assert_eq!(
        f32::from_bits(LAST_SAFE_BOTTOM_BITS.with(Cell::get)),
        34.0,
        "hot-reloaded app must receive re-armed SafeAreaInsets bottom on tick 0"
    );
    assert_eq!(
        f32::from_bits(LAST_KB_HEIGHT_BITS.with(Cell::get)),
        316.0,
        "hot-reloaded app must receive re-armed KeyboardInsets on tick 0"
    );
    assert_eq!(
        LAST_KB_META.with(Cell::get),
        250u32 | (u32::from(expected_flags) << 16),
        "hot-reloaded app must preserve duration_ms and flags"
    );
}

thread_local! {
    static DUAL_SUB_RENDERS: Cell<usize> = const { Cell::new(0) };
    static CHILD_RENDERS: Cell<usize> = const { Cell::new(0) };
}

#[component]
fn DualTraitAndEnvSubscriber() -> Element {
    let _kb = use_trait::<KeyboardInsets>();
    let _env = use_environment();
    DUAL_SUB_RENDERS.with(|c| c.set(c.get() + 1));
    rsx! { text { "dual" } }
}

#[component]
fn EphemeralSubscriber() -> Element {
    let _kb = use_trait::<KeyboardInsets>();
    CHILD_RENDERS.with(|c| c.set(c.get() + 1));
    rsx! { text { "ephemeral" } }
}

#[component]
fn OverridePruningApp() -> Element {
    let show = use_trait::<ReducedMotion>();
    rsx! {
        view {
            DualTraitAndEnvSubscriber {}
            if !show {
                EphemeralSubscriber {}
            }
        }
    }
}

#[test]
fn trait_subscriber_dedup_and_apply_overrides_prunes_dead_contexts() {
    DUAL_SUB_RENDERS.with(|c| c.set(0));
    CHILD_RENDERS.with(|c| c.set(0));

    let mut app = DioxusRuntimeApp::new(DioxusSurface::new(SurfaceId::ROOT, OverridePruningApp));
    let _ = app.render_frame(nve_abi::FrameId(1));
    assert_eq!(DUAL_SUB_RENDERS.with(Cell::get), 1);
    assert_eq!(CHILD_RENDERS.with(Cell::get), 1);

    // Dual subscriber (reading both `KeyboardInsets` and `use_environment`) must be notified
    // cleanly once per update, and unmounting `EphemeralSubscriber` via `ReducedMotion` followed
    // by `apply_overrides` must prune its dead `ReactiveContext` without crashing or re-rendering it.
    app.traits().set::<KeyboardInsets>(KeyboardInsets::new(120.0, 0, KeyboardInsetFlags::VISIBLE));
    let _ = app.render_frame(nve_abi::FrameId(2));
    assert_eq!(DUAL_SUB_RENDERS.with(Cell::get), 2);
    assert_eq!(CHILD_RENDERS.with(Cell::get), 2);

    // Unmount EphemeralSubscriber.
    app.traits().set::<ReducedMotion>(true);
    let _ = app.render_frame(nve_abi::FrameId(3));
    let child_after_unmount = CHILD_RENDERS.with(Cell::get);

    // Apply overrides affecting `KeyboardInsets`: dead EphemeralSubscriber must be pruned from the
    // builtin subscriber list (not just `any_subs`), and DualSubscriber renders once.
    let mut ov = TraitOverrides::new();
    ov.set::<KeyboardInsets>(KeyboardInsets::new(240.0, 0, KeyboardInsetFlags::VISIBLE));
    app.traits().apply_overrides(&ov);
    let _ = app.render_frame(nve_abi::FrameId(4));
    assert_eq!(CHILD_RENDERS.with(Cell::get), child_after_unmount);
    assert_eq!(DUAL_SUB_RENDERS.with(Cell::get), 4);
}
