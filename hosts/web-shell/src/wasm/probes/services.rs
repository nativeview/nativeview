//! Dev/E2E-only (`dev-probes`) host-services and canvas DPR watcher probe exports.

use wasm_bindgen::prelude::*;

fn with_active_host_guard<R>(
    surface_id: u32,
    f: impl FnOnce(&crate::host_services::wasm_drain::WebHostRuntimeGuard) -> R,
) -> Option<R> {
    nativeview_abi::SurfaceId::from_raw(surface_id)
        .and_then(|sid| crate::host_services::wasm_drain::with_active_host_guard(sid, f))
}

/// Returns live host-service Rust & JS closure/listener slab counts for E2E leak verification:
/// `[pending_tasks, wake_trampolines, js_pending_microtasks, hybrid_web_pending]`
/// (`hybrid_web_pending`: async calls of generated web host bindings, ADR-018, still awaiting
/// their JS promise).
#[wasm_bindgen]
pub fn host_services_slab_counts() -> Vec<u32> {
    let (tasks, trampolines, js_tasks) = nativeview_backend_web_runtime::debug_drain_counts();
    vec![tasks as u32, trampolines as u32, js_tasks as u32, nativeview_hybrid_web::pending_count() as u32]
}

/// `[delivered, scale_factor_x100, contrast_high]` of the system-env `theme_changed` events
/// delivered to surface `surface_id`'s session (`delivered` counts them; the rest describe the
/// last one, `0` before any), or `[]` without a mounted host on that surface.
#[wasm_bindgen]
pub fn host_services_delivered_theme(surface_id: u32) -> Vec<u32> {
    with_active_host_guard(surface_id, |g| {
        let (n, last) = g.backend().delivered_theme();
        let (scale, high) = last.map_or((0, 0), |t| (u32::from(t.scale_factor_x100), u32::from(t.contrast == nativeview_abi::ContrastLevel::High)));
        vec![n, scale, high]
    })
    .unwrap_or_default()
}

/// Calls the active host's `ServiceSlots` linking backend (the generated web host behind the
/// contract policy): `op` is `open` / `can` (`url`), `take`, or `reinstall` (replaces the page's
/// shared JS host with a fresh one). Returns `true` / the bool / the URL or `null`, or the negative
/// `NvModStatus` code of an error; `undefined` without an active host or for an unknown `op`.
#[wasm_bindgen]
pub fn host_services_linking(surface_id: u32, op: &str, url: &str) -> JsValue {
    use nativeview_linking::LinkingService;
    let status = |s: nativeview_abi::NvModStatus| JsValue::from(s.as_i32());
    with_active_host_guard(surface_id, |g| {
        let services = g.backend().services();
        let Some(linking) = services.service_slots().get::<LinkingService>() else {
            return JsValue::UNDEFINED;
        };
        match op {
            "open" => linking.open_url(url).map_or_else(status, |()| JsValue::TRUE),
            "can" => linking.can_open_url(url).map_or_else(status, JsValue::from),
            "take" => linking.take_pending_url().map_or_else(status, |u| u.map_or(JsValue::NULL, JsValue::from)),
            "reinstall" => nativeview_linking_web::WebLinking::install()
                .map_or_else(|s| JsValue::from(s.as_i32()), |_| JsValue::TRUE),
            _ => JsValue::UNDEFINED,
        }
    })
    .unwrap_or(JsValue::UNDEFINED)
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

/// Drives the active host's Direct-FFI clipboard (`DirectClipboardClient` over `direct_env()`)
/// for real-browser unmount / cancellation E2E:
/// - `read_async`: starts an async `read_text_async` on `surface_id`, returning its request id
///   (or `null` when completed inline); completion results append to the probe log.
/// - `take_log`: drains and returns the probe log joined by `|`.
#[wasm_bindgen]
pub fn host_services_clipboard(surface_id: u32, op: &str) -> JsValue {
    use std::cell::RefCell;
    use std::sync::Arc;
    use nativeview_abi::LocalAsyncTable;
    use nativeview_clipboard::spec::ClipboardAsyncBackend as _;
    use nativeview_clipboard::DirectClipboardClient;

    thread_local! {
        static LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
        static ASYNC_TABLE: Arc<LocalAsyncTable> = Arc::new(LocalAsyncTable::new());
    }

    match op {
        "take_log" => JsValue::from(LOG.with(|l| l.borrow_mut().drain(..).collect::<Vec<_>>().join("|"))),
        "read_async" => with_active_host_guard(surface_id, |g| {
            let env = g.backend().services().direct_env();
            let table = ASYNC_TABLE.with(Arc::clone);
            // SAFETY: `env` belongs to the mounted `WebHostServices` kept alive by the guard;
            // pending async slots are cancelled by `WebHostServices::cancel_pending()` on unmount.
            let Some(client) = (unsafe { DirectClipboardClient::from_env(env, table) }) else {
                return JsValue::UNDEFINED;
            };
            let req_id = client.read_text_async(Box::new(|res| {
                LOG.with(|l| l.borrow_mut().push(format!("{res:?}")));
            }));
            req_id.map_or(JsValue::NULL, |id| JsValue::from(id as f64))
        })
        .unwrap_or(JsValue::UNDEFINED),
        _ => JsValue::UNDEFINED,
    }
}
