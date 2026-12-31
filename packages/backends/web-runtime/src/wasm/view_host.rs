//! Browser adapters for the view runtime's split loader, prefetching, and diagnostics.

use js_sys::Promise;
use nativeview_view::{
    ChunkLoadFuture, SPLIT_HOST_FN, SPLIT_HOST_OBJECT, SPLIT_HOST_PREFETCH_FN,
};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(inline_js = r#"
function nvSelfBundleId(host) {
  const u = typeof import.meta !== "undefined" ? import.meta.url : undefined;
  return u && host?._bundles instanceof Map && host._bundles.has(u) ? u : undefined;
}

export function nvLoadSplitChunk(hostKey, loaderKey, chunkId) {
  const message = (err) => String(err && err.message ? err.message : err);
  try {
    const host = typeof document === "undefined" ? undefined : document[hostKey];
    const load = host?.[loaderKey];
    if (typeof load === "function") {
      const bundleId = nvSelfBundleId(host);
      const call = bundleId !== undefined
        ? load.call(host, chunkId, bundleId)
        : load.call(host, chunkId);
      return Promise.resolve(call).catch((err) => { throw message(err); });
    }
  } catch (err) {
    return Promise.reject(message(err));
  }
}

export function nvPrefetchSplitChunk(hostKey, prefetchKey, chunkId) {
  try {
    const host = typeof document === "undefined" ? undefined : document[hostKey];
    const prefetch = host?.[prefetchKey];
    if (typeof prefetch === "function") {
      const bundleId = nvSelfBundleId(host);
      if (bundleId !== undefined) prefetch.call(host, chunkId, bundleId);
      else prefetch.call(host, chunkId);
    }
  } catch {}
}

export function nvIsSplitChunkLoaded(hostKey, chunkId) {
  try {
    const host = typeof document === "undefined" ? undefined : document[hostKey];
    if (typeof host?.isChunkLoaded !== "function") return true;
    // Scope to this bundle when registered so sibling bundles with colliding chunk IDs never interfere.
    const bundleId = nvSelfBundleId(host);
    const loaded = Boolean(
      bundleId !== undefined
        ? host.isChunkLoaded(chunkId, bundleId)
        : host.isChunkLoaded(chunkId)
    );
    if (!loaded) return false;
    if (globalThis.__nvWebEngine === "js" && globalThis.__rt?.__nv_split_table) {
      return typeof globalThis.__rt.__nv_split_table[chunkId] === "function";
    }
    return true;
  } catch {
    return false;
  }
}
"#)]
extern "C" {
    #[wasm_bindgen(js_name = nvLoadSplitChunk)]
    fn load_chunk(host_key: &str, loader_key: &str, chunk_id: &str) -> Option<Promise>;

    #[wasm_bindgen(js_name = nvPrefetchSplitChunk)]
    fn prefetch_chunk(host_key: &str, prefetch_key: &str, chunk_id: &str);

    #[wasm_bindgen(js_name = nvIsSplitChunkLoaded)]
    fn is_chunk_loaded(host_key: &str, chunk_id: &str) -> bool;
}

fn load_wasm_chunk(chunk_id: &str) -> ChunkLoadFuture {
    let promise = load_chunk(SPLIT_HOST_OBJECT, SPLIT_HOST_FN, chunk_id);
    Box::pin(async move {
        if let Some(promise) = promise {
            promise
                .await
                .map_err(|err| err.as_string().unwrap_or_default())?;
        }
        Ok(())
    })
}

fn prefetch_wasm_chunk(chunk_id: &str) {
    prefetch_chunk(SPLIT_HOST_OBJECT, SPLIT_HOST_PREFETCH_FN, chunk_id);
}

fn is_host_chunk_loaded(chunk_id: &str) -> bool {
    is_chunk_loaded(SPLIT_HOST_OBJECT, chunk_id)
}

/// Installs browser adapters (`loadChunk`, `prefetchChunk`, preloaded-chunk sync, and surface
/// warnings) before either a session or Direct-FFI host mounts views.
pub fn install() {
    nativeview_view::set_default_wasm_chunk_loader(load_wasm_chunk);
    nativeview_view::set_default_split_chunk_prefetcher(prefetch_wasm_chunk);
    nativeview_view::set_default_split_chunk_is_loaded(is_host_chunk_loaded);
    nativeview_view::set_surface_warning_sink(|message| {
        web_sys::console::warn_1(&JsValue::from_str(&message.to_string()));
    });
}
