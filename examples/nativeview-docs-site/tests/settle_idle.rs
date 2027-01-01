//! Every docs page settles: after navigation, window insets and keyboard focus, the surface stops
//! asking for frames once nothing on it moves, so an open page costs no CPU (the Companion runs the
//! same app under the same `SurfaceRuntime`).
#![cfg(test)]

use nativeview_abi::{
    EventBatchBuf, EventFlags, HostServiceId, KeyEventInput, NV_EVENT_WINDOW_KEYBOARD_INSETS,
    NV_EVENT_WINDOW_SAFE_AREA_INSETS, NodeId, NvMapEntry, NvPropsRef, NvStrSlice, NvValue,
    SERVICE_WINDOW, SurfaceId, TimestampUs,
};
use nativeview_docs_site::DocsSiteModule;
use nativeview_engine::Viewport;
use nv_runtime::{NvAppAdapter, SurfaceRuntime};

const SURFACE: SurfaceId = SurfaceId::ROOT;

fn settle(rt: &mut SurfaceRuntime, now_ms: &mut u64) -> bool {
    for _ in 0..240 {
        *now_ms += 16;
        let out = rt.tick_ex(1.0 / 60.0, *now_ms).expect("tick_ex");
        if out.demand.is_idle() && !out.changed {
            return true;
        }
    }
    false
}

fn navigate(rt: &mut SurfaceRuntime, route: &str) {
    let prop = [NvMapEntry { key: NvStrSlice::from_str("route"), value: NvValue::from_str(route) }];
    // SAFETY: `prop` string slices live for this synchronous call.
    rt.set_props(unsafe { NvPropsRef::from_slice(&prop) }).expect("set_props(route)");
}

fn push_insets(rt: &SurfaceRuntime, safe_top: f32, safe_bottom: f32, keyboard: f32) {
    let mut safe = [0u8; 16];
    safe[0..4].copy_from_slice(&safe_top.to_le_bytes());
    safe[8..12].copy_from_slice(&safe_bottom.to_le_bytes());
    rt.push_host_event(HostServiceId(SERVICE_WINDOW), NV_EVENT_WINDOW_SAFE_AREA_INSETS, &safe)
        .expect("safe-area insets");
    rt.push_host_event(
        HostServiceId(SERVICE_WINDOW),
        NV_EVENT_WINDOW_KEYBOARD_INSETS,
        &keyboard.to_le_bytes(),
    )
    .expect("keyboard insets");
}

fn press_tab(rt: &mut SurfaceRuntime, now_ms: u64) {
    let mut ev = EventBatchBuf::new();
    ev.push_key_down(KeyEventInput {
        surface: SURFACE,
        node: NodeId::NULL,
        timestamp: TimestampUs(now_ms * 1000),
        key: "Tab",
        code: "Tab",
        flags: EventFlags::EMPTY,
        key_code: 9,
    });
    rt.dispatch_events(ev.as_validated()).expect("dispatch Tab");
}

#[test]
fn docs_pages_settle_to_idle_after_navigation_insets_and_focus() {
    let mut rt = SurfaceRuntime::new(SURFACE, Viewport { width: 1280.0, height: 800.0, scale_factor: 2.0 });
    rt.attach_app(Box::new(NvAppAdapter::<DocsSiteModule>::create(SURFACE))).expect("attach");
    let mut now_ms = 0;
    assert!(settle(&mut rt, &mut now_ms), "/: never settled");
    for route in ["/docs/modules/camera", "/docs", "/docs/quickstart", "/docs/modules/camera"] {
        navigate(&mut rt, route);
        assert!(settle(&mut rt, &mut now_ms), "{route}: never settled after navigation");
        push_insets(&rt, 44.0, 34.0, 300.0);
        assert!(settle(&mut rt, &mut now_ms), "{route}: never settled after window insets");
        press_tab(&mut rt, now_ms);
        assert!(settle(&mut rt, &mut now_ms), "{route}: never settled after Tab focus");
        push_insets(&rt, 0.0, 0.0, 0.0);
        assert!(settle(&mut rt, &mut now_ms), "{route}: never settled after insets reset");
    }
}
