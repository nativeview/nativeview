//! Zero-`web-sys` `wasm_bindgen` bridge to browser `globalThis.fetch` with
//! `AbortController` timeouts, cooperative cancellation, and streaming `ReadableStream` byte caps.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use js_sys::{Array, Function, Reflect, Uint8Array};
use nativeview_abi::NvModStatus;
use nativeview_http::{
    BODY_BOUND_HEADERS, DEFAULT_TIMEOUT_MS, HttpBodySource, HttpCachePolicy, HttpDoneFn,
    HttpHeader, HttpRedirectPolicy, HttpRequest, HttpResponse, MAX_REDIRECTS, MAX_RESPONSE_BYTES,
    MAX_URL_BYTES, ORIGIN_BOUND_HEADERS, SchemePolicy, WebCredentialsMode, WebFetchMode,
    WebFetchPriority,
};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

use crate::driver::FetchDriver;

#[wasm_bindgen(module = "/js/transport.js")]
extern "C" {
    #[wasm_bindgen(js_name = nvHttpBrowserFetch)]
    #[allow(clippy::too_many_arguments)]
    fn nv_http_browser_fetch(
        method: &str,
        url: &str,
        header_names: &Array,
        header_values: &Array,
        memory: &JsValue,
        body_ptr: *const u8,
        body_len: usize,
        timeout_ms: u32,
        read_timeout_ms: u32,
        max_bytes: u32,
        max_url_bytes: u32,
        origin_bound_headers: &Array,
        body_bound_headers: &Array,
        scheme_policy: &str,
        max_redirects: u32,
        follow_redirects: bool,
        counts_hops: bool,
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
    static ORIGIN_BOUND: Array = strings(&ORIGIN_BOUND_HEADERS);
    static BODY_BOUND: Array = strings(&BODY_BOUND_HEADERS);
}

fn strings(values: &[&str]) -> Array {
    values.iter().copied().map(JsValue::from_str).collect()
}

/// Browser `globalThis.fetch` [`FetchDriver`] for `wasm32`.
#[derive(Debug, Default, Clone, Copy)]
pub struct BrowserFetchDriver;

impl FetchDriver for BrowserFetchDriver {
    fn start(
        &self,
        req: HttpRequest,
        scheme_policy: SchemePolicy,
        on_done: HttpDoneFn,
    ) -> Option<u64> {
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
        let limit = req.redirect_limit(&HttpRedirectPolicy::Follow {
            max_hops: MAX_REDIRECTS,
        });
        let scheme = match scheme_policy {
            SchemePolicy::HttpsOnly => "HttpsOnly",
            SchemePolicy::HttpAndHttps => "HttpAndHttps",
            SchemePolicy::HttpsOrLoopbackHttp => "HttpsOrLoopbackHttp",
        };
        // The completion closure owns the allocation until the last dispatch. A fresh view of
        // linear memory on each replay survives memory.grow without a JS-side body snapshot.
        let body = match req.body_source {
            Some(HttpBodySource::Bytes(bytes)) => bytes,
            Some(HttpBodySource::Empty) => Vec::new(),
            _ => req.body,
        };
        let ptr = body.as_ptr();
        let len = body.len();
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
            drop(body);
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
            &wasm_bindgen::memory(),
            ptr,
            len,
            timeout_ms,
            req.read_timeout_ms,
            max_bytes,
            MAX_URL_BYTES,
            &ORIGIN_BOUND.with(Clone::clone),
            &BODY_BOUND.with(Clone::clone),
            scheme,
            limit.unwrap_or_default(),
            limit.is_some(),
            req.redirect_policy_override.is_some(),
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
    // A cross-origin `no-cors` response has status 0.
    if status_f64 != 0.0 && (!(100.0..=599.0).contains(&status_f64) || status_f64.fract() != 0.0) {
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
