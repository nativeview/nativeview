//! Asynchronous binary index fetchers (`search.nv-idx`, `api-manifest.nv-api`, and per-crate
//! `api/<crate>.nv-api` shards) that lazily install decoded binary indices into the mounted docs
//! session with zero extra crates.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::{Rc, Weak};

use nativeview_mdx::{
    API_MANIFEST_FILE_NAME, ApiLanguage, SEARCH_INDEX_FILE_NAME, api_crate_shard_path,
};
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

/// Lazily fetches `{base_path}/api-manifest.nv-api` when a session that started on a custom
/// non-docs route SPA-navigates into `/docs/**` or `/docs/api/**` (or opens Search), caches the
/// decoded `Arc<ApiIndex>` on [`DocsHost`], installs it into the active session, and repaints.
pub(super) fn fetch_and_install_api_index(
    base_path: &str,
    host: Weak<DocsHost>,
    session: Weak<RefCell<DocsWebSession>>,
    in_flight: Rc<Cell<bool>>,
    unavailable: Rc<Cell<bool>>,
) {
    fetch_binary_index(
        "api-manifest",
        asset_url(base_path, API_MANIFEST_FILE_NAME),
        host,
        session,
        in_flight,
        Some(unavailable),
        |h, bytes| h.install_api_index_bytes(bytes).map_err(|e| e.to_string()),
    );
}

/// Lazily fetches `{base_path}/api/<lang>/<crate>.nv-api` when visiting or SPA-navigating into
/// `/docs/api/<crate>/**` or switching the active SDK language, merges the full `(crate, lang)`
/// shard into [`DocsHost`]'s `ApiIndex`, and repaints the active session.
pub(super) fn fetch_and_merge_api_crate_shard(
    base_path: &str,
    crate_name: &str,
    language: ApiLanguage,
    host: Weak<DocsHost>,
    session: Weak<RefCell<DocsWebSession>>,
    in_flight: Rc<RefCell<HashSet<String>>>,
    loaded: Rc<RefCell<HashSet<String>>>,
) {
    let shard_rel = api_crate_shard_path(crate_name, language);
    if in_flight.borrow().contains(&shard_rel) || loaded.borrow().contains(&shard_rel) {
        return;
    }
    let Some(window) = web_sys::window() else {
        return;
    };

    let crate_key = shard_rel.clone();
    in_flight.borrow_mut().insert(crate_key.clone());
    let url = asset_url(base_path, &shard_rel);

    let in_flight_err = Rc::clone(&in_flight);
    let key_err = crate_key.clone();
    let url_err = url.clone();
    let on_err = Closure::once_into_js(move |err: JsValue| {
        in_flight_err.borrow_mut().remove(&key_err);
        warn_fetch("api-shard", &format!("fetch '{url_err}' rejected: {err:?}"));
    });

    let in_flight_resp = Rc::clone(&in_flight);
    let loaded_resp = Rc::clone(&loaded);
    let key_resp = crate_key;
    let url_resp = url.clone();
    let on_resp = Closure::once_into_js(move |val: JsValue| {
        if session.upgrade().is_none() {
            in_flight_resp.borrow_mut().remove(&key_resp);
            return;
        }
        let Ok(resp) = val.dyn_into::<web_sys::Response>() else {
            in_flight_resp.borrow_mut().remove(&key_resp);
            warn_fetch("api-shard", &format!("unexpected non-Response payload from '{url_resp}'"));
            return;
        };
        if !resp.ok() {
            in_flight_resp.borrow_mut().remove(&key_resp);
            if resp.status() == 404 {
                loaded_resp.borrow_mut().insert(key_resp);
            } else {
                warn_fetch("api-shard", &format!("GET '{url_resp}' returned HTTP {}", resp.status()));
            }
            return;
        }
        let Ok(buf_promise) = resp.array_buffer() else {
            in_flight_resp.borrow_mut().remove(&key_resp);
            warn_fetch("api-shard", &format!("failed to read ArrayBuffer from '{url_resp}'"));
            return;
        };

        let in_flight_buf_err = Rc::clone(&in_flight_resp);
        let key_buf_err = key_resp.clone();
        let url_buf_err = url_resp.clone();
        let on_buf_err = Closure::once_into_js(move |err: JsValue| {
            in_flight_buf_err.borrow_mut().remove(&key_buf_err);
            warn_fetch(
                "api-shard",
                &format!("arrayBuffer() for '{url_buf_err}' rejected: {err:?}"),
            );
        });

        let in_flight_buf = Rc::clone(&in_flight_resp);
        let loaded_buf = Rc::clone(&loaded_resp);
        let key_buf = key_resp;
        let on_buf = Closure::once_into_js(move |buf: JsValue| {
            in_flight_buf.borrow_mut().remove(&key_buf);
            loaded_buf.borrow_mut().insert(key_buf);
            if session.upgrade().is_none() {
                return;
            }
            let Some(host_strong) = host.upgrade() else {
                return;
            };
            let bytes = js_sys::Uint8Array::new(&buf).to_vec();
            match host_strong.merge_api_shard_bytes(&bytes) {
                Ok(_) => schedule_session_repaint(session),
                Err(err) => warn_fetch("api-shard", &format!("failed to decode '{url_resp}': {err}")),
            }
        });

        promise_then2(&buf_promise, &on_buf, &on_buf_err);
    });

    let promise = window.fetch_with_str(&url);
    promise_then2(&promise, &on_resp, &on_err);
}

pub(super) fn consume_initial_search_query_param(window: &web_sys::Window) -> bool {
    let Ok(search) = window.location().search() else {
        return false;
    };
    let mut found = false;
    let mut remaining = Vec::new();
    for pair in search.trim_start_matches('?').split('&').filter(|p| !p.is_empty()) {
        if pair == "search=1" || pair == "search=true" {
            found = true;
        } else {
            remaining.push(pair);
        }
    }
    if !found {
        return false;
    }
    if let (Ok(pathname), Ok(hash), Ok(history)) = (
        window.location().pathname(),
        window.location().hash(),
        window.history(),
    ) {
        let mut clean = pathname;
        if !remaining.is_empty() {
            clean.push('?');
            clean.push_str(&remaining.join("&"));
        }
        clean.push_str(&hash);
        // The entry keeps its identity.
        let state = history.state().unwrap_or(JsValue::NULL);
        let _ = history.replace_state_with_url(&state, "", Some(&clean));
    }
    true
}

/// Returns `true` for `/docs` and `/docs/**` routes that render API reference pages or inline
/// API symbol links from `api-manifest.nv-api`.
pub(super) fn route_needs_api_index(route: &str) -> bool {
    let trimmed = route.trim().trim_end_matches('/');
    let prefix = crate::site::DOCS_ROUTE_PREFIX.trim_end_matches('/');
    trimmed == prefix
        || trimmed
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Extracts `<crate>` from `/docs/api/<crate>` or `/docs/api/<crate>/...` routes so the browser
/// can lazily fetch and merge `api/<crate>.nv-api`.
pub(super) fn api_crate_for_route(route: &str) -> Option<&str> {
    let trimmed = route.trim().trim_end_matches('/');
    let prefix = crate::site::DOCS_ROUTE_PREFIX.trim_end_matches('/');
    let after_docs = trimmed.strip_prefix(prefix)?;
    let after_api = after_docs.strip_prefix("/api/")?;
    let crate_seg = after_api.split('/').next()?;
    (!crate_seg.is_empty()).then_some(crate_seg)
}
