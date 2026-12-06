//! Dev/E2E-only (`dev-probes`) host-services and DPR watcher probe exports.

use wasm_bindgen::prelude::*;

fn with_active_host_guard<R>(
    surface_id: u32,
    f: impl FnOnce(&crate::host_services::wasm_drain::WebHostRuntimeGuard) -> R,
) -> Option<R> {
    nativeview_abi::SurfaceId::from_raw(surface_id)
        .and_then(|sid| crate::host_services::wasm_drain::with_active_host_guard(sid, f))
}

/// Returns live host-service Rust & JS closure/listener slab counts for E2E leak verification:
/// `[pending_tasks, wake_trampolines, js_pending_microtasks, hybrid_web_pending,
///   sysenv_rust_watchers, sysenv_js_watchers]` (`hybrid_web_pending`: async calls of generated
///   web host bindings, ADR-018, still awaiting their JS promise).
#[wasm_bindgen]
pub fn host_services_slab_counts() -> Vec<u32> {
    let (tasks, trampolines, js_tasks) = nativeview_backend_web_runtime::debug_drain_counts();
    let sysenv = nativeview_system_env_web::WebThemeWatcher::debug_slab_counts();
    vec![
        tasks as u32,
        trampolines as u32,
        js_tasks as u32,
        nativeview_hybrid_web::pending_count() as u32,
        sysenv.rust_watchers as u32,
        sysenv.js_watchers as u32,
    ]
}

/// Returns the cached `scale_factor_x100` held by `WebSystemEnv` (only updated when the live
/// re-arming `(resolution: <dpr>dppx)` listener fires), proving live DPR watcher reactivity.
#[wasm_bindgen]
pub fn host_services_cached_dpr_x100(surface_id: u32) -> u16 {
    with_active_host_guard(surface_id, |g| {
        g.backend().services().system_env().current_theme().scale_factor_x100
    })
    .unwrap_or(0)
}

/// Returns whether `WebSystemEnv`'s cached theme currently reports `ContrastLevel::High`
/// (true when either `(prefers-contrast: more)` or `(forced-colors: active)` matched).
#[wasm_bindgen]
pub fn host_services_cached_contrast_high(surface_id: u32) -> bool {
    with_active_host_guard(surface_id, |g| {
        g.backend().services().system_env().current_theme().contrast == nativeview_abi::ContrastLevel::High
    })
    .unwrap_or(false)
}

/// Calls the active host's `ServiceSlots` linking backend (the generated web host behind the
/// contract policy): `op` is `open` / `can` (`url`), `take`, or `reinstall` (a fresh JS host, as a
/// recreated runtime gets). Returns `true` / the bool / the URL or `null`, or the negative
/// `NvModStatus` code of an error; `undefined` without an active host or for an unknown `op`.
#[wasm_bindgen]
pub fn host_services_linking(surface_id: u32, op: &str, url: &str) -> JsValue {
    use nativeview_linking::LinkingBackend;
    let status = |e: nativeview_host_services::ServiceError| {
        JsValue::from(nativeview_abi::NvModStatus::from(e).as_i32())
    };
    with_active_host_guard(surface_id, |g| {
        let services = g.backend().services();
        let Some(linking) = services.service_slots().get::<dyn LinkingBackend>() else {
            return JsValue::UNDEFINED;
        };
        match op {
            "open" => linking.open_url(url).map_or_else(status, |()| JsValue::TRUE),
            "can" => linking.can_open_url(url).map_or_else(status, JsValue::from),
            "take" => linking.take_pending_url().map_or_else(status, |u| u.map_or(JsValue::NULL, JsValue::from)),
            "reinstall" => nativeview_linking_web::WebLinking::install(services.direct_event_sink())
                .map_or_else(|s| JsValue::from(s.as_i32()), |_| JsValue::TRUE),
            _ => JsValue::UNDEFINED,
        }
    })
    .unwrap_or(JsValue::UNDEFINED)
}

/// Returns how many times the live re-arming `matchMedia("(resolution: <dpr>dppx)")` change
/// listener (excluding `resize` fallbacks) has fired.
#[wasm_bindgen]
pub fn host_services_dpr_mql_fires() -> u32 {
    nativeview_system_env_web::WebThemeWatcher::debug_dpr_mql_fire_count()
}

/// Returns `[tracked_canvases, armed_systems, js_watchers, mql_fires]` from `CanvasWebSystem`.
#[wasm_bindgen]
pub fn canvas_dpr_watcher_counts() -> Vec<u32> {
    let counts = nativeview_canvas_web::CanvasWebSystem::debug_dpr_watcher_counts();
    vec![
        counts.tracked_canvases as u32,
        counts.armed_systems as u32,
        counts.js_watchers as u32,
        nativeview_canvas_web::CanvasWebSystem::debug_dpr_mql_fire_count(),
    ]
}
