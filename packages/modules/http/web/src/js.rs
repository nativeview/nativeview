//! Zero-`web-sys` `wasm_bindgen(inline_js)` bridge to browser `globalThis.fetch` with
//! `AbortController` timeouts, cooperative cancellation, and streaming `ReadableStream` byte caps.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use js_sys::{Array, Function, Reflect, Uint8Array};
use nativeview_abi::NvModStatus;
use nativeview_http::{
    DEFAULT_TIMEOUT_MS, HttpDoneFn, HttpHeader, HttpMethod, HttpRequest, HttpResponse,
    MAX_RESPONSE_BYTES,
};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

use crate::driver::FetchDriver;

#[wasm_bindgen(inline_js = r#"
export function nvHttpBrowserFetch(method, url, headerNames, headerValues, body, timeoutMs, maxBytes, followRedirects, onDone) {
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
      const res = await globalThis.fetch(url, init);
      if (!followRedirects && res.type === "opaqueredirect") {
        try { await res.body?.cancel(); } catch (_) {}
        return [res.status || 302, [], [], new Uint8Array(0), res.url || url];
      }
      let out;
      if (method === "HEAD" || res.status === 204 || res.status === 304) {
        try { await res.body?.cancel(); } catch (_) {}
        out = new Uint8Array(0);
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
          const chunks = [];
          let total = 0;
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
          if (chunks.length === 0) out = new Uint8Array(0);
          else if (chunks.length === 1) out = chunks[0];
          else {
            out = new Uint8Array(total);
            let off = 0;
            for (const c of chunks) { out.set(c, off); off += c.byteLength; }
          }
        } else {
          const ab = await res.arrayBuffer();
          if (ab.byteLength > maxBytes) {
            throw { code: -7, message: "response body exceeded max_response_bytes" };
          }
          out = new Uint8Array(ab);
        }
      }
      const outNames = [];
      const outVals = [];
      if (res.headers && typeof res.headers.forEach === "function") {
        res.headers.forEach((v, k) => { outNames.push(k); outVals.push(v); });
      }
      return [res.status, outNames, outVals, out, res.url || url];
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
    fn nv_http_browser_fetch(
        method: &str,
        url: &str,
        header_names: &Array,
        header_values: &Array,
        body: &[u8],
        timeout_ms: u32,
        max_bytes: f64,
        follow_redirects: bool,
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
        let method = match req.method {
            HttpMethod::Get => "GET",
            HttpMethod::Post => "POST",
            HttpMethod::Put => "PUT",
            HttpMethod::Patch => "PATCH",
            HttpMethod::Delete => "DELETE",
            HttpMethod::Head => "HEAD",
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
            &req.body,
            timeout_ms,
            f64::from(max_bytes),
            req.follow_redirects,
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
    if arr.length() < 5 {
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
    let body_arr: Uint8Array = arr.get(3).dyn_into().map_err(|_| NvModStatus::Codec)?;
    let final_url = arr.get(4).as_string().ok_or(NvModStatus::Codec)?;
    Ok(HttpResponse {
        status,
        headers,
        body: body_arr.to_vec(),
        final_url,
    })
}

fn decode_err_status(err: &JsValue) -> NvModStatus {
    let code = Reflect::get(err, &JsValue::from_str("code"))
        .ok()
        .and_then(|v| v.as_f64())
        .map_or(NvModStatus::IoError.as_i32(), |n| n as i32);
    NvModStatus::from_i32(code)
}
