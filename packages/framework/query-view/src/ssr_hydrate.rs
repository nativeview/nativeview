//! Automatic browser `NV0Q` v2 SSR query hydration bridge.
//!
//! On browser `wasm32` (`feature = "web-dom"`), [`attach_ssr_query_hydration`] synchronously scans
//! existing `<script type="application/x-nv-query" data-nv-seq="...">` elements in `data-nv-seq`
//! order, decodes their Standard Base64 `NV0Q` v2 payloads into [`QueryClient`], and attaches a
//! lightweight `MutationObserver` for streaming SSR chunks until `<template data-nv-stream-end>`
//! (or `DOMContentLoaded`) completes the stream via [`QueryClient::finish_ssr_stream`].
//!
//! On native targets and non-`web-dom` WASM builds, [`attach_ssr_query_hydration`] is a zero-cost
//! no-op returning an inert [`SsrHydrationGuard`].

use nativeview_query::QueryClient;
use nativeview_rpc::{MaybeSend, MaybeSync, Transport};

/// RAII guard detaching any active SSR query hydration `MutationObserver` and `DOMContentLoaded`
/// listener on drop.
pub struct SsrHydrationGuard {
    #[cfg(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom"))]
    _inner: Option<wasm_impl::JsSsrHydrationInner>,
}

/// Attaches automatic browser `NV0Q` v2 SSR query hydration to `client`.
///
/// 1. Synchronously scans all complete `<script type="application/x-nv-query">` elements in
///    ascending `data-nv-seq` order, feeding `seq=0` into [`QueryClient::hydrate_bytes`] and
///    `seq > 0` into [`QueryClient::hydrate_stream_chunk_bytes`].
/// 2. If `<template data-nv-stream-end>` is already present (or `document.readyState !== "loading"`
///    with no remaining unhydrated query scripts), immediately calls
///    [`QueryClient::finish_ssr_stream`] and attaches no observers.
/// 3. Otherwise observes DOM mutations until `<template data-nv-stream-end>` arrives (or
///    `DOMContentLoaded` fires on truncated streams), hydrating late chunks in order and
///    disconnecting automatically once finished or when the returned [`SsrHydrationGuard`] drops.
pub fn attach_ssr_query_hydration<T, C>(client: &QueryClient<T, C>) -> SsrHydrationGuard
where
    T: Transport + 'static,
    C: Clone + MaybeSend + MaybeSync + 'static,
{
    #[cfg(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom"))]
    {
        SsrHydrationGuard {
            _inner: wasm_impl::attach(client),
        }
    }
    #[cfg(not(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom")))]
    {
        let _ = client;
        SsrHydrationGuard {}
    }
}

#[cfg(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom"))]
mod wasm_impl {
    use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
    use base64::Engine as _;
    use js_sys::Function;
    use nativeview_query::QueryClient;
    use nativeview_rpc::{MaybeSend, MaybeSync, Transport};
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen(inline_js = r#"
export function nvAttachSsrQueryHydration(onChunk, onEnd) {
  const doc = globalThis.document;
  if (!doc || typeof doc.querySelectorAll !== "function") {
    return null;
  }
  let finished = false;
  let detached = false;
  const isStreamEnd = () =>
    Boolean(doc.querySelector("template[data-nv-stream-end]"));
  const drain = (forceAll) => {
    if (detached) return true;
    const nodes = doc.querySelectorAll('script[type="application/x-nv-query"]');
    const ready = [];
    const streamEnd = forceAll || isStreamEnd();
    const docDone = doc.readyState !== "loading";
    for (let i = 0; i < nodes.length; i++) {
      const el = nodes[i];
      const seqStr = el.getAttribute("data-nv-seq") || "0";
      const parsed = Number.parseInt(seqStr, 10);
      const seqNum = Number.isFinite(parsed) && parsed >= 0 ? parsed : 0;
      const hasAck = streamEnd || docDone || Boolean(el.nextSibling) ||
        Boolean(doc.querySelector('template[data-nv-q-ack="' + String(seqNum) + '"]'));
      if (!hasAck) continue;
      // A slot-bound query payload (`data-nv-slot-for="<id>"`) must stay inert until its
      // matching `<template data-nv-slot-ack="<id>">` sibling has arrived (or DSD promotion
      // adopted the slot and stripped `data-nv-slot-for`), so data and markup never diverge
      // across mid-slot splits or truncated streams.
      const slotFor = el.getAttribute("data-nv-slot-for");
      if (slotFor) {
        let slotAcked = false;
        for (let sib = el.nextElementSibling; sib; sib = sib.nextElementSibling) {
          if (sib.getAttribute("data-nv-slot-ack") === slotFor) {
            slotAcked = true;
            break;
          }
        }
        if (!slotAcked) continue;
      }
      ready.push([seqNum, el]);
    }
    ready.sort((a, b) => a[0] - b[0]);
    for (let i = 0; i < ready.length; i++) {
      if (detached) return true;
      const [seqNum, el] = ready[i];
      const text = (el.textContent || "").trim();
      try { el.remove(); } catch (_) {}
      if (text.length > 0) {
        onChunk(seqNum, text);
        if (detached) return true;
      }
    }
    if (detached) return true;
    const remaining = doc.querySelector('script[type="application/x-nv-query"]');
    if (!finished && (streamEnd || (docDone && !remaining))) {
      finished = true;
      onEnd();
      return true;
    }
    return finished;
  };

  if (drain(false)) {
    return null;
  }

  let obs = null;
  const cleanup = () => {
    detached = true;
    if (obs) {
      try { obs.disconnect(); } catch (_) {}
      obs = null;
    }
    if (doc.removeEventListener) {
      doc.removeEventListener("DOMContentLoaded", onDomReady);
    }
  };
  const onDomReady = () => {
    if (drain(true)) cleanup();
  };
  if (typeof globalThis.MutationObserver === "function") {
    obs = new globalThis.MutationObserver(() => {
      if (drain(false)) cleanup();
    });
    const root = doc.documentElement || doc.body;
    if (root) {
      obs.observe(root, { childList: true, subtree: true });
    }
  }
  if (doc.addEventListener) {
    doc.addEventListener("DOMContentLoaded", onDomReady, { once: true });
  }
  return cleanup;
}
"#)]
    extern "C" {
        #[wasm_bindgen(js_name = nvAttachSsrQueryHydration)]
        fn nv_attach_ssr_query_hydration(on_chunk: &JsValue, on_end: &JsValue) -> Option<Function>;
    }

    pub(super) struct JsSsrHydrationInner {
        detach: Function,
        _on_chunk: Closure<dyn FnMut(f64, String)>,
        _on_end: Closure<dyn FnMut()>,
    }

    impl Drop for JsSsrHydrationInner {
        fn drop(&mut self) {
            let _ = self.detach.call0(&JsValue::NULL);
        }
    }

    pub(super) fn attach<T, C>(client: &QueryClient<T, C>) -> Option<JsSsrHydrationInner>
    where
        T: Transport + 'static,
        C: Clone + MaybeSend + MaybeSync + 'static,
    {
        let chunk_client = client.clone();
        let on_chunk = Closure::wrap(Box::new(move |seq_f64: f64, b64: String| {
            let Ok(bytes) = BASE64_STANDARD.decode(b64.as_bytes()) else {
                return;
            };
            let seq = if seq_f64.is_finite() && seq_f64 >= 0.0 {
                seq_f64 as u64
            } else {
                0
            };
            if seq == 0 {
                let _ = chunk_client.hydrate_bytes(&bytes);
            } else {
                let _ = chunk_client.hydrate_stream_chunk_bytes(&bytes);
            }
        }) as Box<dyn FnMut(f64, String)>);

        let end_client = client.clone();
        let on_end = Closure::wrap(Box::new(move || {
            let _ = end_client.finish_ssr_stream();
        }) as Box<dyn FnMut()>);

        let detach = nv_attach_ssr_query_hydration(on_chunk.as_ref(), on_end.as_ref())?;
        Some(JsSsrHydrationInner {
            detach,
            _on_chunk: on_chunk,
            _on_end: on_end,
        })
    }
}
