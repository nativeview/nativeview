//! On-demand browser fetchers for SSG-native binary pages (`pages/<slug>.<h>.nv-page`) and
//! binary datasets (`data/progress.<h>.nv-data`, `data/benchmarks.<h>.nv-data`).

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::{Rc, Weak};

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::JsValue;

use crate::host::DocsHost;

use super::{DocsWebSession, schedule_session_repaint};

/// Parsed content-hashed relative URLs for `data/progress.<h>.nv-data` and
/// `data/benchmarks.<h>.nv-data`.
#[derive(Debug, Default, Clone)]
pub(super) struct DataAssetPaths {
    pub progress: Option<String>,
    pub benchmarks: Option<String>,
}

pub(super) fn parse_data_srcs(raw: Option<&str>) -> DataAssetPaths {
    let mut paths = DataAssetPaths::default();
    let Some(raw) = raw else {
        return paths;
    };
    for pair in raw.split(';') {
        if let Some((k, v)) = pair.split_once('=') {
            let v = v.trim();
            if v.is_empty() {
                continue;
            }
            match k.trim() {
                "progress" => paths.progress = Some(v.to_owned()),
                "benchmarks" => paths.benchmarks = Some(v.to_owned()),
                _ => {}
            }
        }
    }
    paths
}

fn asset_url(base_path: &str, rel: &str) -> String {
    let trimmed = base_path.trim().trim_matches('/');
    let rel = rel.trim_start_matches('/');
    if trimmed.is_empty() {
        format!("/{rel}")
    } else {
        format!("/{trimmed}/{rel}")
    }
}

fn promise_then2(promise: &js_sys::Promise, on_ok: &JsValue, on_err: &JsValue) {
    if let Ok(then_val) = js_sys::Reflect::get(promise, &JsValue::from_str("then"))
        && let Ok(then_fn) = then_val.dyn_into::<js_sys::Function>()
    {
        let _ = then_fn.call2(promise, on_ok, on_err);
    }
}

fn warn(tag: &str, msg: &str) {
    web_sys::console::warn_1(&JsValue::from_str(&format!("[nativeview-docs-site {tag}] {msg}")));
}

/// Fetches a single binary `pages/<slug>.<h>.nv-page` on SPA navigation and installs it into the
/// live `DocsStateHandle`.
pub(super) fn fetch_and_install_remote_page(
    base_path: &str,
    asset_rel: &str,
    host: Weak<DocsHost>,
    session: Weak<RefCell<DocsWebSession>>,
    in_flight: Rc<RefCell<HashSet<String>>>,
    failed: Rc<RefCell<HashSet<String>>>,
) {
    if in_flight.borrow().contains(asset_rel) || failed.borrow().contains(asset_rel) {
        return;
    }
    let Some(window) = web_sys::window() else {
        return;
    };
    let key = asset_rel.to_owned();
    in_flight.borrow_mut().insert(key.clone());
    let url = asset_url(base_path, asset_rel);

    let in_flight_err = Rc::clone(&in_flight);
    let failed_err = Rc::clone(&failed);
    let key_err = key.clone();
    let url_err = url.clone();
    let on_err = Closure::once_into_js(move |err: JsValue| {
        in_flight_err.borrow_mut().remove(&key_err);
        failed_err.borrow_mut().insert(key_err);
        warn("remote-page", &format!("fetch '{url_err}' rejected: {err:?}"));
    });

    let in_flight_resp = Rc::clone(&in_flight);
    let failed_resp = Rc::clone(&failed);
    let key_resp = key;
    let url_resp = url.clone();
    let on_resp = Closure::once_into_js(move |val: JsValue| {
        if session.upgrade().is_none() {
            in_flight_resp.borrow_mut().remove(&key_resp);
            return;
        }
        let Ok(resp) = val.dyn_into::<web_sys::Response>() else {
            in_flight_resp.borrow_mut().remove(&key_resp);
            failed_resp.borrow_mut().insert(key_resp);
            return;
        };
        if !resp.ok() {
            in_flight_resp.borrow_mut().remove(&key_resp);
            failed_resp.borrow_mut().insert(key_resp);
            warn("remote-page", &format!("GET '{url_resp}' returned HTTP {}", resp.status()));
            return;
        }
        let Ok(buf_promise) = resp.array_buffer() else {
            in_flight_resp.borrow_mut().remove(&key_resp);
            failed_resp.borrow_mut().insert(key_resp);
            return;
        };

        let in_flight_be = Rc::clone(&in_flight_resp);
        let failed_be = Rc::clone(&failed_resp);
        let key_be = key_resp.clone();
        let on_buf_err = Closure::once_into_js(move |_: JsValue| {
            in_flight_be.borrow_mut().remove(&key_be);
            failed_be.borrow_mut().insert(key_be);
        });

        let in_flight_b = Rc::clone(&in_flight_resp);
        let failed_b = Rc::clone(&failed_resp);
        let key_b = key_resp;
        let on_buf = Closure::once_into_js(move |buf: JsValue| {
            in_flight_b.borrow_mut().remove(&key_b);
            let Some(host_strong) = host.upgrade() else {
                return;
            };
            let bytes = js_sys::Uint8Array::new(&buf).to_vec();
            match host_strong.state_handle().install_remote_page_bytes(&bytes) {
                Some(Ok(true)) => schedule_session_repaint(session),
                Some(Ok(false)) | None => {}
                Some(Err(err)) => {
                    failed_b.borrow_mut().insert(key_b);
                    warn("remote-page", &format!("decode '{url_resp}': {err}"));
                }
            }
        });
        promise_then2(&buf_promise, &on_buf, &on_buf_err);
    });

    let promise = window.fetch_with_str(&url);
    promise_then2(&promise, &on_resp, &on_err);
}

/// Triggers on-demand fetches for unloaded remote docs pages (`pages/*.nv-page`) and binary
/// datasets (`data/progress.*.nv-data`, `data/benchmarks.*.nv-data`) on the active route.
pub(super) fn sync_remote_assets(session: &DocsWebSession) {
    let missing_page_asset = session.host.state_handle().read_with(|s| {
        if s.is_current_page_loaded() {
            None
        } else {
            s.remote_page_asset_path(s.active_route.as_str()).map(str::to_owned)
        }
    }).flatten();
    if let Some(asset_rel) = missing_page_asset {
        fetch_and_install_remote_page(
            &session.base_path,
            &asset_rel,
            Rc::downgrade(&session.host),
            session.self_weak.clone(),
            Rc::clone(&session.fetches.pages_in_flight),
            Rc::clone(&session.fetches.pages_failed),
        );
    }

    let norm_route = session.last_route.trim_end_matches('/');
    if (norm_route.is_empty() || norm_route == "/progress")
        && !crate::progress::data::is_progress_dataset_loaded()
        && let Some(ref rel) = session.fetches.data_paths.progress
    {
        fetch_and_install_dataset(
            "progress-data",
            &session.base_path,
            rel,
            session.self_weak.clone(),
            Rc::clone(&session.fetches.progress_in_flight),
            Rc::clone(&session.fetches.progress_unavailable),
            |b| {
                crate::progress::data::install_progress_dataset_bytes(b)
                    .map_err(|e| e.to_string())
            },
        );
    }
    if (norm_route.is_empty() || norm_route == "/benchmarks")
        && !crate::benchmarks::data::is_benchmarks_dataset_loaded()
        && let Some(ref rel) = session.fetches.data_paths.benchmarks
    {
        fetch_and_install_dataset(
            "benchmarks-data",
            &session.base_path,
            rel,
            session.self_weak.clone(),
            Rc::clone(&session.fetches.bench_in_flight),
            Rc::clone(&session.fetches.bench_unavailable),
            |b| {
                crate::benchmarks::data::install_benchmarks_dataset_bytes(b)
                    .map_err(|e| e.to_string())
            },
        );
    }
}

/// Fetches a binary dataset (`data/progress.<h>.nv-data` or `data/benchmarks.<h>.nv-data`) once
/// on SPA navigation, installs it via `install`, and schedules a repaint.
pub(super) fn fetch_and_install_dataset(
    tag: &'static str,
    base_path: &str,
    asset_rel: &str,
    session: Weak<RefCell<DocsWebSession>>,
    in_flight: Rc<Cell<bool>>,
    unavailable: Rc<Cell<bool>>,
    install: fn(&[u8]) -> Result<(), String>,
) {
    if in_flight.get() || unavailable.get() {
        return;
    }
    let Some(window) = web_sys::window() else {
        return;
    };
    in_flight.set(true);
    let url = asset_url(base_path, asset_rel);

    let in_flight_err = Rc::clone(&in_flight);
    let unavailable_err = Rc::clone(&unavailable);
    let url_err = url.clone();
    let on_err = Closure::once_into_js(move |err: JsValue| {
        in_flight_err.set(false);
        unavailable_err.set(true);
        warn(tag, &format!("fetch '{url_err}' rejected: {err:?}"));
    });

    let in_flight_resp = Rc::clone(&in_flight);
    let unavailable_resp = Rc::clone(&unavailable);
    let url_resp = url.clone();
    let on_resp = Closure::once_into_js(move |val: JsValue| {
        if session.upgrade().is_none() {
            in_flight_resp.set(false);
            return;
        }
        let Ok(resp) = val.dyn_into::<web_sys::Response>() else {
            in_flight_resp.set(false);
            unavailable_resp.set(true);
            return;
        };
        if !resp.ok() {
            in_flight_resp.set(false);
            unavailable_resp.set(true);
            warn(tag, &format!("GET '{url_resp}' returned HTTP {}", resp.status()));
            return;
        }
        let Ok(buf_promise) = resp.array_buffer() else {
            in_flight_resp.set(false);
            unavailable_resp.set(true);
            return;
        };

        let in_flight_be = Rc::clone(&in_flight_resp);
        let unavailable_be = Rc::clone(&unavailable_resp);
        let on_buf_err = Closure::once_into_js(move |_: JsValue| {
            in_flight_be.set(false);
            unavailable_be.set(true);
        });

        let in_flight_b = Rc::clone(&in_flight_resp);
        let unavailable_b = Rc::clone(&unavailable_resp);
        let on_buf = Closure::once_into_js(move |buf: JsValue| {
            in_flight_b.set(false);
            let bytes = js_sys::Uint8Array::new(&buf).to_vec();
            match install(&bytes) {
                Ok(()) => schedule_session_repaint(session),
                Err(err) => {
                    unavailable_b.set(true);
                    warn(tag, &format!("decode '{url_resp}': {err}"));
                }
            }
        });
        promise_then2(&buf_promise, &on_buf, &on_buf_err);
    });

    let promise = window.fetch_with_str(&url);
    promise_then2(&promise, &on_resp, &on_err);
}
