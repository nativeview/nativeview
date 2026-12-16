//! Browser adapters for the view runtime's split loader and diagnostics.

use js_sys::Promise;
use nativeview_view::{ChunkLoadFuture, SPLIT_HOST_FN, SPLIT_HOST_OBJECT};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(inline_js = r#"
export function nvLoadWasmChunk(hostKey, loaderKey, chunkId) {
  const message = (err) => String(err && err.message ? err.message : err);
  try {
    const host = typeof document === "undefined" ? undefined : document[hostKey];
    const load = host?.[loaderKey];
    if (typeof load === "function") return Promise.resolve(load.call(host, chunkId)).catch(
      (err) => { throw message(err); }
    );
  } catch (err) {
    return Promise.reject(message(err));
  }
}
"#)]
extern "C" {
    #[wasm_bindgen(js_name = nvLoadWasmChunk)]
    fn load_chunk(host_key: &str, loader_key: &str, chunk_id: &str) -> Option<Promise>;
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

/// Installs browser adapters before either a session or Direct-FFI host mounts views.
pub(crate) fn install() {
    nativeview_view::set_default_wasm_chunk_loader(load_wasm_chunk);
    nativeview_view::set_surface_warning_sink(|message| {
        web_sys::console::warn_1(&JsValue::from_str(&message.to_string()));
    });
}
