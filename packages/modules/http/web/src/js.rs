//! Zero-`web-sys` `wasm_bindgen(inline_js)` bridge to browser `globalThis.fetch` with
//! `AbortController` timeouts, cooperative cancellation, and streaming `ReadableStream` byte caps.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use js_sys::{Array, Function, Reflect, Uint8Array};
use nativeview_abi::NvModStatus;
use nativeview_http::{
    DEFAULT_TIMEOUT_MS, HttpBodySource, HttpCachePolicy, HttpDoneFn, HttpHeader,
    HttpRedirectPolicy, HttpRequest, HttpResponse, MAX_RESPONSE_BYTES, WebCredentialsMode,
    WebFetchMode, WebFetchPriority,
};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

use crate::driver::FetchDriver;

#[wasm_bindgen(inline_js = r#"
export function nvHttpBrowserFetch(
  method, url, headerNames, headerValues, body, timeoutMs, maxBytes, followRedirects,
  credentials, mode, cache, referrerPolicy, integrity, priority, keepalive, onDone
) {
  if (typeof globalThis.fetch !== "function") {
    onDone(false, { code: -2, message: "globalThis.fetch is unavailable" });
    return () => {};
  }
  const ac = new AbortController();
  let timedOut = false;
  const timer = timeoutMs > 0
    ? setTimeout(() => { timedOut = true; try { ac.abort("timeout"); } catch (_) {} }, timeoutMs)
    : 0;
  let headers;
  try {
    headers = new Headers();
    for (let i = 0; i < headerNames.length; i += 1) {
      headers.append(headerNames[i], headerValues[i]);
    }
  } catch (e) {
    if (timer) clearTimeout(timer);
    onDone(false, { code: -4, message: (e && e.message) ? String(e.message) : "invalid HTTP header" });
    return () => {};
  }
  const canSendBody = method !== "GET" && method !== "HEAD";
  const reqBody = canSendBody && body && body.byteLength > 0 ? body.slice() : undefined;

  (async () => {
    try {
      const init = {
        method,
        headers,
        redirect: followRedirects ? "follow" : "manual",
        signal: ac.signal,
      };
      if (reqBody !== undefined) init.body = reqBody;
      if (credentials) init.credentials = credentials;
      if (mode) init.mode = mode;
      if (cache) init.cache = cache;
      if (referrerPolicy) init.referrerPolicy = referrerPolicy;
      if (integrity) init.integrity = integrity;
      if (priority) init.priority = priority;
      if (keepalive) init.keepalive = true;
      const res = await globalThis.fetch(url, init);
      if (!followRedirects && res.type === "opaqueredirect") {
        try { await res.body?.cancel(); } catch (_) {}
        return [res.status || 302, [], [], [], 0, res.url || url];
      }
      const chunks = [];
      let total = 0;
      if (method === "HEAD" || res.status === 204 || res.status === 304) {
        try { await res.body?.cancel(); } catch (_) {}
      } else {
        const cl = res.headers?.get("content-length");
        if (cl !== null && cl !== undefined) {
          const declared = Number(cl);
          if (Number.isFinite(declared) && declared > maxBytes) {
            try { await res.body?.cancel(); } catch (_) {}
            throw { code: -7, message: "response Content-Length exceeded cap" };
          }
        }
        if (res.body && typeof res.body.getReader === "function") {
          const reader = res.body.getReader();
          for (;;) {
            const { done, value } = await reader.read();
            if (done) break;
            if (!value || value.byteLength === 0) continue;
            total += value.byteLength;
            if (total > maxBytes) {
              try { await reader.cancel(); } catch (_) {}
              throw { code: -7, message: "response body exceeded max_response_bytes" };
            }
            chunks.push(value);
          }
        } else {
          const ab = await res.arrayBuffer();
          if (ab.byteLength > maxBytes) {
            throw { code: -7, message: "response body exceeded max_response_bytes" };
          }
          total = ab.byteLength;
          if (total > 0) chunks.push(new Uint8Array(ab));
        }
      }
      const outNames = [];
      const outVals = [];
      if (res.headers && typeof res.headers.forEach === "function") {
        res.headers.forEach((v, k) => { outNames.push(k); outVals.push(v); });
      }
      return [res.status, outNames, outVals, chunks, total, res.url || url];
    } catch (e) {
      if (e && typeof e === "object" && typeof e.code === "number") throw e;
      if (timedOut) throw { code: -7, message: "browser fetch timed out" };
      if (ac.signal.aborted) throw { code: -6, message: "browser fetch cancelled" };
      throw { code: -7, message: (e && e.message) ? String(e.message) : String(e) };
    } finally {
      if (timer) clearTimeout(timer);
    }
  })().then(
    (v) => onDone(true, v),
    (e) => onDone(false, e)
  );

  return () => {
    if (timer) clearTimeout(timer);
    try { ac.abort("cancelled"); } catch (_) {}
  };
}
"#)]
extern "C" {
    #[wasm_bindgen(js_name = nvHttpBrowserFetch)]
    #[allow(clippy::too_many_arguments)]
    fn nv_http_browser_fetch(
        method: &str,
        url: &str,
        header_names: &Array,
        header_values: &Array,
        body: &[u8],
        timeout_ms: u32,
        max_bytes: f64,
        follow_redirects: bool,
        credentials: &str,
        mode: &str,
        cache: &str,
        referrer_policy: &str,
        integrity: &str,
        priority: &str,
        keepalive: bool,
        on_done: &JsValue,
    ) -> Function;
}

thread_local! {
    static NEXT_REQ_ID: RefCell<u64> = const { RefCell::new(1) };
    static ABORTS: RefCell<HashMap<u64, Function>> = RefCell::new(HashMap::new());
}

/// Browser `globalThis.fetch` [`FetchDriver`] for `wasm32`.
#[derive(Debug, Default, Clone, Copy)]
pub struct BrowserFetchDriver;

impl FetchDriver for BrowserFetchDriver {
    fn start(&self, req: HttpRequest, on_done: HttpDoneFn) -> Option<u64> {
        let req_id = NEXT_REQ_ID.with(|c| {
            let mut n = c.borrow_mut();
            let id = *n;
            *n = id.wrapping_add(1).max(1);
            id
        });

        let header_names = Array::new();
        let header_values = Array::new();
        for h in &req.headers {
            header_names.push(&JsValue::from_str(&h.name));
            header_values.push(&JsValue::from_str(&h.value));
        }

        let timeout_ms = if req.timeout_ms == 0 {
            DEFAULT_TIMEOUT_MS
        } else {
            req.timeout_ms
        };
        let max_bytes = if req.max_response_bytes == 0 {
            MAX_RESPONSE_BYTES
        } else {
            req.max_response_bytes.min(MAX_RESPONSE_BYTES)
        };
        let method = req
            .custom_method
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| req.method.as_str());
        let req_body: &[u8] = match req.body_source.as_ref() {
            Some(HttpBodySource::Bytes(b)) => b.as_slice(),
            Some(HttpBodySource::Empty) => &[],
            _ => req.body.as_slice(),
        };
        let follow_redirects = match req.redirect_policy_override {
            Some(HttpRedirectPolicy::Manual) => false,
            Some(HttpRedirectPolicy::Follow { max_hops }) => max_hops > 0,
            None => req.follow_redirects,
        };
        let cache = match req.cache_policy_override {
            Some(HttpCachePolicy::UseProtocol) => "default",
            Some(HttpCachePolicy::ReloadIgnoringCache) => "reload",
            Some(HttpCachePolicy::ReturnCacheElseLoad) => "force-cache",
            Some(HttpCachePolicy::ReturnCacheDontLoad) => "only-if-cached",
            Some(HttpCachePolicy::NoStore) => "no-store",
            None => "",
        };
        let (credentials, mode, referrer_policy, integrity, priority, keepalive) =
            if let Some(ref w) = req.web_options {
                (
                    match w.credentials {
                        WebCredentialsMode::SameOrigin => "same-origin",
                        WebCredentialsMode::Include => "include",
                        WebCredentialsMode::Omit => "omit",
                    },
                    match w.mode {
                        WebFetchMode::Cors => "cors",
                        WebFetchMode::NoCors => "no-cors",
                        WebFetchMode::SameOrigin => "same-origin",
                    },
                    w.referrer_policy.as_deref().unwrap_or(""),
                    w.integrity.as_deref().unwrap_or(""),
                    match w.priority {
                        WebFetchPriority::Auto => "auto",
                        WebFetchPriority::High => "high",
                        WebFetchPriority::Low => "low",
                    },
                    w.keepalive,
                )
            } else {
                ("", "", "", "", "", false)
            };

        let done = Rc::new(Cell::new(false));
        let done_cb = Rc::clone(&done);
        let cb = Closure::once_into_js(move |ok: bool, val: JsValue| {
            done_cb.set(true);
            ABORTS.with(|m| {
                m.borrow_mut().remove(&req_id);
            });
            if ok {
                on_done(decode_ok_response(val));
            } else {
                on_done(Err(decode_err_status(&val)));
            }
        });

        let abort = nv_http_browser_fetch(
            method,
            &req.url,
            &header_names,
            &header_values,
            req_body,
            timeout_ms,
            f64::from(max_bytes),
            follow_redirects,
            credentials,
            mode,
            cache,
            referrer_policy,
            integrity,
            priority,
            keepalive,
            &cb,
        );
        // Avoid leaking an entry in `ABORTS` when JS invokes `onDone` synchronously (e.g. missing `fetch`).
        if done.get() {
            return None;
        }
        ABORTS.with(|m| {
            m.borrow_mut().insert(req_id, abort);
        });
        Some(req_id)
    }

    fn cancel(&self, request_id: u64) {
        let abort = ABORTS.with(|m| m.borrow_mut().remove(&request_id));
        if let Some(f) = abort {
            let _ = f.call0(&JsValue::NULL);
        }
    }
}

fn decode_ok_response(val: JsValue) -> Result<HttpResponse, NvModStatus> {
    if !Array::is_array(&val) {
        return Err(NvModStatus::Codec);
    }
    let arr: Array = val.dyn_into().map_err(|_| NvModStatus::Codec)?;
    if arr.length() < 6 {
        return Err(NvModStatus::Codec);
    }
    let status_f64 = arr.get(0).as_f64().ok_or(NvModStatus::Codec)?;
    if !status_f64.is_finite()
        || !(100.0..=599.0).contains(&status_f64)
        || status_f64.fract() != 0.0
    {
        return Err(NvModStatus::Codec);
    }
    let status = status_f64 as u16;

    let names_val = arr.get(1);
    let vals_val = arr.get(2);
    if !Array::is_array(&names_val) || !Array::is_array(&vals_val) {
        return Err(NvModStatus::Codec);
    }
    let names: Array = names_val.dyn_into().map_err(|_| NvModStatus::Codec)?;
    let vals: Array = vals_val.dyn_into().map_err(|_| NvModStatus::Codec)?;
    if names.length() != vals.length() {
        return Err(NvModStatus::Codec);
    }
    let mut headers = Vec::with_capacity(names.length() as usize);
    for i in 0..names.length() {
        let name = names.get(i).as_string().ok_or(NvModStatus::Codec)?;
        let value = vals.get(i).as_string().ok_or(NvModStatus::Codec)?;
        headers.push(HttpHeader { name, value });
    }
    let chunks_val = arr.get(3);
    if !Array::is_array(&chunks_val) {
        return Err(NvModStatus::Codec);
    }
    let chunks: Array = chunks_val.dyn_into().map_err(|_| NvModStatus::Codec)?;
    let total_f64 = arr.get(4).as_f64().ok_or(NvModStatus::Codec)?;
    if !total_f64.is_finite()
        || total_f64 < 0.0
        || total_f64 > f64::from(MAX_RESPONSE_BYTES)
        || total_f64.fract() != 0.0
    {
        return Err(NvModStatus::Codec);
    }
    let total = total_f64 as usize;
    let body = copy_chunks_into_vec(&chunks, total)?;
    let final_url = arr.get(5).as_string().ok_or(NvModStatus::Codec)?;
    Ok(HttpResponse {
        status,
        headers,
        body,
        final_url,
        protocol: nativeview_http::HttpProtocol::Unknown,
        metrics: None,
    })
}

/// Copies every `Uint8Array` chunk in `chunks` directly into one exact-sized WASM `Vec<u8>`
/// (the single forced JS -> WASM linear-memory copy, avoiding JS chunk concatenation).
fn copy_chunks_into_vec(chunks: &Array, total: usize) -> Result<Vec<u8>, NvModStatus> {
    if total == 0 {
        for i in 0..chunks.length() {
            let chunk: Uint8Array = chunks.get(i).dyn_into().map_err(|_| NvModStatus::Codec)?;
            if chunk.byte_length() != 0 {
                return Err(NvModStatus::Codec);
            }
        }
        return Ok(Vec::new());
    }
    let mut body = Vec::<u8>::with_capacity(total);
    let mut off = 0usize;
    for i in 0..chunks.length() {
        let chunk: Uint8Array = chunks.get(i).dyn_into().map_err(|_| NvModStatus::Codec)?;
        let len = chunk.byte_length() as usize;
        if len == 0 {
            continue;
        }
        let next = off.checked_add(len).ok_or(NvModStatus::Codec)?;
        if next > total {
            return Err(NvModStatus::Codec);
        }
        // SAFETY: `body` has capacity `>= total >= next`, and `raw_copy_to_ptr` writes
        // `len` bytes into `body[off..next]` without reading uninitialized memory.
        unsafe {
            chunk.raw_copy_to_ptr(body.as_mut_ptr().add(off));
        }
        off = next;
    }
    if off != total {
        return Err(NvModStatus::Codec);
    }
    // SAFETY: Every byte in `0..total` was initialized by `raw_copy_to_ptr` above.
    unsafe {
        body.set_len(total);
    }
    Ok(body)
}

fn decode_err_status(err: &JsValue) -> NvModStatus {
    let code = Reflect::get(err, &JsValue::from_str("code"))
        .ok()
        .and_then(|v| v.as_f64())
        .map_or(NvModStatus::IoError.as_i32(), |n| n as i32);
    NvModStatus::from_i32(code)
}
