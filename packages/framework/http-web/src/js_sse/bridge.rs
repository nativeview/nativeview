//! Minimal zero-`web-sys` `inline_js` bindings for `globalThis.fetch`, `AbortController`,
//! `ReadableStream`, and `setTimeout` / `clearTimeout` used by [`super`].

use js_sys::{Array, Function};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(inline_js = r#"
export function nvStartSseFetch(url, creds, headerPairs, onHead, onChunk, onEnd, onErr) {
  if (typeof globalThis.fetch !== "function") {
    onErr("globalThis.fetch is unavailable");
    return () => {};
  }
  const ac = new AbortController();
  const headers = {};
  for (let i = 0; i + 1 < headerPairs.length; i += 2) {
    headers[headerPairs[i]] = headerPairs[i + 1];
  }
  const init = {
    method: "GET",
    headers,
    credentials: creds,
    redirect: "follow",
    cache: "no-store",
    signal: ac.signal,
  };
  (async () => {
    try {
      const res = await globalThis.fetch(url, init);
      if (ac.signal.aborted) {
        try { await res.body?.cancel(); } catch (_) {}
        return;
      }
      const ct = (res.headers && typeof res.headers.get === "function")
        ? (res.headers.get("content-type") || "")
        : "";
      const keepReading = onHead(res.status, ct);
      if (!keepReading || ac.signal.aborted) {
        try { await res.body?.cancel(); } catch (_) {}
        try { ac.abort("stopped"); } catch (_) {}
        return;
      }
      if (res.body && typeof res.body.getReader === "function") {
        const reader = res.body.getReader();
        for (;;) {
          const { done, value } = await reader.read();
          if (ac.signal.aborted) {
            try { await reader.cancel(); } catch (_) {}
            return;
          }
          if (done) {
            onEnd();
            return;
          }
          if (value && value.byteLength > 0) {
            const cont = onChunk(value);
            if (!cont || ac.signal.aborted) {
              try { await reader.cancel(); } catch (_) {}
              try { ac.abort("stopped"); } catch (_) {}
              return;
            }
          }
        }
      } else {
        const ab = await res.arrayBuffer();
        if (ac.signal.aborted) return;
        if (ab.byteLength > 0) {
          const cont = onChunk(new Uint8Array(ab));
          if (!cont || ac.signal.aborted) return;
        }
        onEnd();
      }
    } catch (e) {
      if (ac.signal.aborted) return;
      const msg = (e && e.message) ? String(e.message) : String(e);
      onErr(msg);
    }
  })();
  return () => {
    try { ac.abort("closed"); } catch (_) {}
  };
}

export function nvSseSetTimeout(cb, ms) {
  return globalThis.setTimeout(cb, ms);
}

export function nvSseClearTimeout(id) {
  globalThis.clearTimeout(id);
}
"#)]
extern "C" {
    #[wasm_bindgen(js_name = nvStartSseFetch)]
    pub(super) fn nv_start_sse_fetch(
        url: &str,
        creds: &str,
        header_pairs: &Array,
        on_head: &JsValue,
        on_chunk: &JsValue,
        on_end: &JsValue,
        on_err: &JsValue,
    ) -> Function;

    #[wasm_bindgen(js_name = nvSseSetTimeout)]
    pub(super) fn nv_sse_set_timeout(cb: &JsValue, ms: i32) -> i32;

    #[wasm_bindgen(js_name = nvSseClearTimeout)]
    pub(super) fn nv_sse_clear_timeout(id: i32);
}
