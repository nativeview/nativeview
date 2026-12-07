//! Asynchronous binary `search.nv-idx` fetcher that upgrades the mounted docs search index from
//! `SearchIndexSource::Embedded` to `SearchIndexSource::BinaryFetched` with zero extra crates.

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

fn warn_fetch(msg: &str) {
    web_sys::console::warn_1(&JsValue::from_str(&format!("[nativeview-docs-site search-index] {msg}")));
}

/// Fetches `{base_path}/search.nv-idx`, verifies its XXH64 checksum, caches the decoded
/// `Arc<SearchIndex>` on [`DocsHost`], installs it into the active session, and repaints.
///
/// Uses `Closure::once_into_js` + `Weak` session/host guards so remounts or teardowns can never
/// invoke a dropped closure, logs failures cleanly, and clears `in_flight` on every exit path so
/// opening search can retry after transient errors.
pub(super) fn fetch_and_install_search_index(
    base_path: &str,
    host: Weak<DocsHost>,
    session: Weak<RefCell<DocsWebSession>>,
    in_flight: Rc<Cell<bool>>,
) {
    if in_flight.get() {
        return;
    }
    let Some(window) = web_sys::window() else {
        return;
    };
    let trimmed = base_path.trim().trim_matches('/');
    let url = if trimmed.is_empty() {
        format!("/{SEARCH_INDEX_FILE_NAME}")
    } else {
        format!("/{trimmed}/{SEARCH_INDEX_FILE_NAME}")
    };

    in_flight.set(true);

    let in_flight_err = Rc::clone(&in_flight);
    let url_err = url.clone();
    let on_err = Closure::once_into_js(move |err: JsValue| {
        in_flight_err.set(false);
        warn_fetch(&format!("fetch '{url_err}' rejected: {err:?}"));
    });

    let in_flight_resp = Rc::clone(&in_flight);
    let url_resp = url.clone();
    let on_resp = Closure::once_into_js(move |val: JsValue| {
        if session.upgrade().is_none() {
            in_flight_resp.set(false);
            return;
        }
        let Ok(resp) = val.dyn_into::<web_sys::Response>() else {
            in_flight_resp.set(false);
            warn_fetch(&format!("unexpected non-Response payload from '{url_resp}'"));
            return;
        };
        if !resp.ok() {
            in_flight_resp.set(false);
            warn_fetch(&format!("GET '{url_resp}' returned HTTP {}", resp.status()));
            return;
        }
        let Ok(buf_promise) = resp.array_buffer() else {
            in_flight_resp.set(false);
            warn_fetch(&format!("failed to read ArrayBuffer from '{url_resp}'"));
            return;
        };

        let in_flight_buf_err = Rc::clone(&in_flight_resp);
        let url_buf_err = url_resp.clone();
        let on_buf_err = Closure::once_into_js(move |err: JsValue| {
            in_flight_buf_err.set(false);
            warn_fetch(&format!("arrayBuffer() for '{url_buf_err}' rejected: {err:?}"));
        });

        let in_flight_buf = Rc::clone(&in_flight_resp);
        let on_buf = Closure::once_into_js(move |buf: JsValue| {
            in_flight_buf.set(false);
            if session.upgrade().is_none() {
                return;
            }
            let Some(host_strong) = host.upgrade() else {
                return;
            };
            let bytes = js_sys::Uint8Array::new(&buf).to_vec();
            match host_strong.install_search_index_bytes(&bytes) {
                Ok(_) => schedule_session_repaint(session),
                Err(err) => warn_fetch(&format!("failed to decode '{url_resp}': {err}")),
            }
        });

        promise_then2(&buf_promise, &on_buf, &on_buf_err);
    });

    let promise = window.fetch_with_str(&url);
    promise_then2(&promise, &on_resp, &on_err);
}

/// Fetches optional `{base_path}/api.nv-api`, verifies its XXH64 checksum, caches the decoded
/// `Arc<ApiIndex>` on [`DocsHost`], installs it into the active session, and repaints.
pub(super) fn fetch_and_install_api_index(
    base_path: &str,
    host: Weak<DocsHost>,
    session: Weak<RefCell<DocsWebSession>>,
) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let trimmed = base_path.trim().trim_matches('/');
    let url = if trimmed.is_empty() {
        format!("/{API_INDEX_FILE_NAME}")
    } else {
        format!("/{trimmed}/{API_INDEX_FILE_NAME}")
    };

    let on_err = Closure::once_into_js(move |_err: JsValue| {});
    let url_resp = url.clone();
    let on_resp = Closure::once_into_js(move |val: JsValue| {
        if session.upgrade().is_none() {
            return;
        }
        let Ok(resp) = val.dyn_into::<web_sys::Response>() else {
            return;
        };
        if !resp.ok() {
            return;
        }
        let Ok(buf_promise) = resp.array_buffer() else {
            return;
        };
        let on_buf_err = Closure::once_into_js(move |_err: JsValue| {});
        let on_buf = Closure::once_into_js(move |buf: JsValue| {
            if session.upgrade().is_none() {
                return;
            }
            let Some(host_strong) = host.upgrade() else {
                return;
            };
            let bytes = js_sys::Uint8Array::new(&buf).to_vec();
            match host_strong.install_api_index_bytes(&bytes) {
                Ok(_) => schedule_session_repaint(session),
                Err(err) => warn_fetch(&format!("failed to decode '{url_resp}': {err}")),
            }
        });
        promise_then2(&buf_promise, &on_buf, &on_buf_err);
    });

    let promise = window.fetch_with_str(&url);
    promise_then2(&promise, &on_resp, &on_err);
}
