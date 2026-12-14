//! Asynchronous binary index fetchers (`search.nv-idx` and `api.nv-api`) that lazily install
//! decoded binary indices into the mounted docs session with zero extra crates.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use nativeview_mdx::{API_INDEX_FILE_NAME, SEARCH_INDEX_FILE_NAME};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::JsValue;

use crate::host::DocsHost;

use super::{DocsWebSession, schedule_session_repaint};

fn promise_then2(promise: &js_sys::Promise, on_fulfilled: &JsValue, on_rejected: &JsValue) {
    if let Ok(then_val) = js_sys::Reflect::get(promise, &JsValue::from_str("then"))
        && let Ok(then_fn) = then_val.dyn_into::<js_sys::Function>()
    {
        let _ = then_fn.call2(promise, on_fulfilled, on_rejected);
    }
}

fn warn_fetch(tag: &str, msg: &str) {
    web_sys::console::warn_1(&JsValue::from_str(&format!("[nativeview-docs-site {tag}] {msg}")));
}

fn asset_url(base_path: &str, file_name: &str) -> String {
    let trimmed = base_path.trim().trim_matches('/');
    if trimmed.is_empty() {
        format!("/{file_name}")
    } else {
        format!("/{trimmed}/{file_name}")
    }
}

fn fetch_binary_index(
    tag: &'static str,
    url: String,
    host: Weak<DocsHost>,
    session: Weak<RefCell<DocsWebSession>>,
    in_flight: Rc<Cell<bool>>,
    unavailable: Option<Rc<Cell<bool>>>,
    install: fn(&DocsHost, &[u8]) -> Result<usize, String>,
) {
    if in_flight.get() || unavailable.as_ref().is_some_and(|u| u.get()) {
        return;
    }
    let Some(window) = web_sys::window() else {
        return;
    };

    in_flight.set(true);

    let in_flight_err = Rc::clone(&in_flight);
    let unavailable_err = unavailable.clone();
    let url_err = url.clone();
    let on_err = Closure::once_into_js(move |err: JsValue| {
        in_flight_err.set(false);
        if let Some(ref flag) = unavailable_err {
            flag.set(true);
        }
        warn_fetch(tag, &format!("fetch '{url_err}' rejected: {err:?}"));
    });

    let in_flight_resp = Rc::clone(&in_flight);
    let unavailable_resp = unavailable.clone();
    let url_resp = url.clone();
    let on_resp = Closure::once_into_js(move |val: JsValue| {
        if session.upgrade().is_none() {
            in_flight_resp.set(false);
            return;
        }
        let Ok(resp) = val.dyn_into::<web_sys::Response>() else {
            in_flight_resp.set(false);
            if let Some(ref flag) = unavailable_resp {
                flag.set(true);
            }
            warn_fetch(tag, &format!("unexpected non-Response payload from '{url_resp}'"));
            return;
        };
        if !resp.ok() {
            in_flight_resp.set(false);
            if let Some(ref flag) = unavailable_resp {
                flag.set(true);
            }
            if resp.status() != 404 {
                warn_fetch(tag, &format!("GET '{url_resp}' returned HTTP {}", resp.status()));
            }
            return;
        }
        let Ok(buf_promise) = resp.array_buffer() else {
            in_flight_resp.set(false);
            if let Some(ref flag) = unavailable_resp {
                flag.set(true);
            }
            warn_fetch(tag, &format!("failed to read ArrayBuffer from '{url_resp}'"));
            return;
        };

        let in_flight_buf_err = Rc::clone(&in_flight_resp);
        let unavailable_buf_err = unavailable_resp.clone();
        let url_buf_err = url_resp.clone();
        let on_buf_err = Closure::once_into_js(move |err: JsValue| {
            in_flight_buf_err.set(false);
            if let Some(ref flag) = unavailable_buf_err {
                flag.set(true);
            }
            warn_fetch(tag, &format!("arrayBuffer() for '{url_buf_err}' rejected: {err:?}"));
        });

        let in_flight_buf = Rc::clone(&in_flight_resp);
        let unavailable_buf = unavailable_resp.clone();
        let on_buf = Closure::once_into_js(move |buf: JsValue| {
            in_flight_buf.set(false);
            if session.upgrade().is_none() {
                return;
            }
            let Some(host_strong) = host.upgrade() else {
                return;
            };
            let bytes = js_sys::Uint8Array::new(&buf).to_vec();
            match install(&host_strong, &bytes) {
                Ok(_) => schedule_session_repaint(session),
                Err(err) => {
                    if let Some(ref flag) = unavailable_buf {
                        flag.set(true);
                    }
                    warn_fetch(tag, &format!("failed to decode '{url_resp}': {err}"));
                }
            }
        });

        promise_then2(&buf_promise, &on_buf, &on_buf_err);
    });

    let promise = window.fetch_with_str(&url);
    promise_then2(&promise, &on_resp, &on_err);
}

/// Fetches `{base_path}/search.nv-idx`, verifies its XXH64 checksum, caches the decoded
/// `Arc<SearchIndex>` on [`DocsHost`], installs it into the active session, and repaints.
pub(super) fn fetch_and_install_search_index(
    base_path: &str,
    host: Weak<DocsHost>,
    session: Weak<RefCell<DocsWebSession>>,
    in_flight: Rc<Cell<bool>>,
    unavailable: Rc<Cell<bool>>,
) {
    fetch_binary_index(
        "search-index",
        asset_url(base_path, SEARCH_INDEX_FILE_NAME),
        host,
        session,
        in_flight,
        Some(unavailable),
        |h, bytes| h.install_search_index_bytes(bytes).map_err(|e| e.to_string()),
    );
}

/// Lazily fetches `{base_path}/api.nv-api` when a session that started on a custom non-docs route
/// SPA-navigates into `/docs/**` or `/docs/api/**` (or opens Search), caches the decoded
/// `Arc<ApiIndex>` on [`DocsHost`], installs it into the active session, and repaints.
pub(super) fn fetch_and_install_api_index(
    base_path: &str,
    host: Weak<DocsHost>,
    session: Weak<RefCell<DocsWebSession>>,
    in_flight: Rc<Cell<bool>>,
    unavailable: Rc<Cell<bool>>,
) {
    fetch_binary_index(
        "api-index",
        asset_url(base_path, API_INDEX_FILE_NAME),
        host,
        session,
        in_flight,
        Some(unavailable),
        |h, bytes| h.install_api_index_bytes(bytes).map_err(|e| e.to_string()),
    );
}
