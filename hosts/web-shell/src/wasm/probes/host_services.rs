//! Dev/E2E-only (`dev-probes`) host-services, DPR watcher, and clipboard async probe exports.

use wasm_bindgen::prelude::*;

type ProbeResultsMap = std::sync::Arc<
    std::sync::Mutex<std::collections::HashMap<u64, Result<Option<String>, nativeview_abi::NvModStatus>>>,
>;

thread_local! {
    static PROBE_ASYNC: std::sync::Arc<nativeview_abi::LocalAsyncTable> =
        std::sync::Arc::new(nativeview_abi::LocalAsyncTable::new());
    static PROBE_RESULTS: ProbeResultsMap =
        std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new()));
}

fn with_active_host_guard<R>(
    surface_id: u32,
    f: impl FnOnce(&crate::host_services::wasm_drain::WebHostRuntimeGuard) -> R,
) -> Option<R> {
    nativeview_abi::SurfaceId::from_raw(surface_id)
        .and_then(|sid| crate::host_services::wasm_drain::with_active_host_guard(sid, f))
}

/// Returns live host-service Rust & JS closure/listener slab counts for E2E leak verification:
/// `[pending_tasks, wake_trampolines, js_pending_microtasks, clip_pending_reads,
///   clip_dom_listeners, js_clip_pending_reads, js_clip_listeners, sysenv_rust_watchers,
///   sysenv_js_watchers]`.
#[wasm_bindgen]
pub fn host_services_slab_counts() -> Vec<u32> {
    let (tasks, trampolines, js_tasks) = nativeview_backend_web_runtime::debug_drain_counts();
    let clip = nativeview_clipboard_web::WebClipboard::debug_slab_counts();
    let sysenv = nativeview_system_env_web::WebThemeWatcher::debug_slab_counts();
    vec![
        tasks as u32,
        trampolines as u32,
        js_tasks as u32,
        clip.pending_reads as u32,
        clip.dom_listeners as u32,
        clip.js_pending_reads as u32,
        clip.js_dom_listeners as u32,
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

/// Starts a real browser `navigator.clipboard.readText()` async `Pending` call on `surface_id`,
/// returning its `request_id` (`0` if completed synchronously or surface missing).
#[wasm_bindgen]
pub fn host_services_start_clipboard_read(surface_id: u32) -> u64 {
    use nativeview_clipboard::{ClipboardAsyncBackend, DirectClipboardClient};
    with_active_host_guard(surface_id, |g| {
        let services = g.backend().services();
        let env = services.direct_env();
        let async_table = PROBE_ASYNC.with(std::sync::Arc::clone);
        // SAFETY: `services` stays alive for the lifetime of this guard and `client` drops here.
        let Some(client) = (unsafe { DirectClipboardClient::from_env(env, async_table) }) else {
            return 0;
        };
        match client.read_text_async(Box::new(|_| {})) {
            Some(req_id) if services.direct_state().in_flight_count() > 0 => req_id,
            _ => 0,
        }
    })
    .unwrap_or(0)
}

/// Arms `surface_id`'s `CompletionSink::on_ready` callback to synchronously unmount and tear down
/// `surface_id` re-entrantly from inside an active JS Promise settlement callback.
#[wasm_bindgen]
pub fn host_services_arm_reentrant_unmount(surface_id: u32) -> bool {
    nativeview_abi::SurfaceId::from_raw(surface_id)
        .and_then(|sid| {
            with_active_host_guard(surface_id, |g| {
                g.backend().services().direct_state().set_on_ready(Some(
                    std::sync::Arc::new(move || {
                        nativeview_backend_web_runtime::remove_active_shell(sid);
                    }),
                ));
            })
        })
        .is_some()
}

/// Seeds `WebClipboard`'s synchronous shadow buffer on `surface_id`.
#[wasm_bindgen]
pub fn host_services_set_clipboard_shadow(surface_id: u32, text: Option<String>) -> bool {
    with_active_host_guard(surface_id, |g| {
        g.backend().services().clipboard().set_shadow_text(text);
    })
    .is_some()
}

/// Invokes Direct-FFI `WebClipboard::read_text_async` on `surface_id`, returning `"sync:<text>"`,
/// `"sync-none"`, `"pending:<request_id>"`, or `"err:<status_i32>"`.
#[wasm_bindgen]
pub fn host_services_clipboard_read_probe(surface_id: u32) -> String {
    use std::sync::{Arc, Mutex};
    use nativeview_abi::NvModStatus;
    use nativeview_backend_web_runtime::lock_unpoisoned;
    use nativeview_clipboard::ClipboardAsyncBackend;

    with_active_host_guard(surface_id, |g| {
        type ClipboardReadResult = Result<Option<String>, NvModStatus>;
        let sync_res: Arc<Mutex<Option<ClipboardReadResult>>> = Arc::new(Mutex::new(None));
        let tok_slot: Arc<Mutex<Option<u64>>> = Arc::new(Mutex::new(None));
        let sync_cb = Arc::clone(&sync_res);
        let tok_cb = Arc::clone(&tok_slot);
        let results_cb = PROBE_RESULTS.with(Arc::clone);

        let token = ClipboardAsyncBackend::read_text_async(
            g.backend().services().clipboard().as_ref(),
            Box::new(move |res| {
                if let Some(tok) = *lock_unpoisoned(&tok_cb) {
                    lock_unpoisoned(&results_cb).insert(tok, res);
                } else {
                    *lock_unpoisoned(&sync_cb) = Some(res);
                }
            }),
        );
        match token {
            None => match lock_unpoisoned(&sync_res).take() {
                Some(Ok(Some(t))) => format!("sync:{t}"),
                Some(Ok(None)) | None => "sync-none".to_owned(),
                Some(Err(st)) => format!("err:{}", st.as_i32()),
            },
            Some(tok) => {
                *lock_unpoisoned(&tok_slot) = Some(tok);
                if let Some(already) = lock_unpoisoned(&sync_res).take() {
                    PROBE_RESULTS.with(|r| {
                        lock_unpoisoned(r).insert(tok, already);
                    });
                }
                g.set_active(false);
                format!("pending:{tok}")
            }
        }
    })
    .unwrap_or_else(|| "missing-surface".to_owned())
}

/// Consumes a settled clipboard probe response, returning `"ok:<text>"`, `"ok-none"`,
/// `"err:<status_i32>"`, or `"none"`.
#[wasm_bindgen]
pub fn host_services_take_clipboard_result(surface_id: u32, request_id: u64) -> String {
    use nativeview_backend_web_runtime::lock_unpoisoned;
    with_active_host_guard(surface_id, |_| {
        PROBE_RESULTS.with(|r| match lock_unpoisoned(r).remove(&request_id) {
            None => "none".to_owned(),
            Some(Ok(Some(t))) => format!("ok:{t}"),
            Some(Ok(None)) => "ok-none".to_owned(),
            Some(Err(st)) => format!("err:{}", st.as_i32()),
        })
    })
    .unwrap_or_else(|| "missing-surface".to_owned())
}
