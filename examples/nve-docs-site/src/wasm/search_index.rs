//! Asynchronous binary `search.nve-idx` fetcher that upgrades the mounted docs search index from
//! `SearchIndexSource::Embedded` to `SearchIndexSource::BinaryFetched` with zero extra crates.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use nve_mdx::SEARCH_INDEX_FILE_NAME;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::JsValue;

use crate::host::DocsHost;

use super::{DocsWebSession, schedule_session_repaint};

type FetchClosure = Closure<dyn FnMut(JsValue)>;

thread_local! {
    static IN_FLIGHT_FETCH: RefCell<Vec<FetchClosure>> = const { RefCell::new(Vec::new()) };
}

fn retain_fetch_closure(cb: FetchClosure) {
    IN_FLIGHT_FETCH.with(|slot| slot.borrow_mut().push(cb));
}

fn clear_fetch_closures_deferred() {
    let Some(window) = web_sys::window() else {
        return;
    };
    let cleanup = Closure::once_into_js(|| {
        IN_FLIGHT_FETCH.with(|slot| slot.borrow_mut().clear());
    });
    let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(cleanup.unchecked_ref(), 0);
}

/// Fetches `{base_path}/search.nve-idx`, verifies its XXH64 checksum via
/// `DocsStateHandle::load_search_index_bytes`, and repaints the mounted surface.
pub(super) fn fetch_and_install_search_index(
    base_path: &str,
    host: Rc<DocsHost>,
    session: Weak<RefCell<DocsWebSession>>,
) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let trimmed = base_path.trim().trim_matches('/');
    let url = if trimmed.is_empty() {
        format!("/{SEARCH_INDEX_FILE_NAME}")
    } else {
        format!("/{trimmed}/{SEARCH_INDEX_FILE_NAME}")
    };

    IN_FLIGHT_FETCH.with(|slot| slot.borrow_mut().clear());

    let on_err = Closure::<dyn FnMut(JsValue)>::new(|_err: JsValue| {
        clear_fetch_closures_deferred();
    });
    let on_resp = Closure::<dyn FnMut(JsValue)>::new(move |val: JsValue| {
        let Ok(resp) = val.dyn_into::<web_sys::Response>() else {
            clear_fetch_closures_deferred();
            return;
        };
        if !resp.ok() {
            clear_fetch_closures_deferred();
            return;
        }
        let Ok(buf_promise) = resp.array_buffer() else {
            clear_fetch_closures_deferred();
            return;
        };
        let host_buf = Rc::clone(&host);
        let session_buf = session.clone();
        let on_buf_err = Closure::<dyn FnMut(JsValue)>::new(|_err: JsValue| {
            clear_fetch_closures_deferred();
        });
        let on_buf = Closure::<dyn FnMut(JsValue)>::new(move |buf: JsValue| {
            let bytes = js_sys::Uint8Array::new(&buf).to_vec();
            if let Some(Ok(_)) = host_buf.state_handle().load_search_index_bytes(&bytes) {
                schedule_session_repaint(session_buf.clone());
            }
            clear_fetch_closures_deferred();
        });
        let _ = buf_promise.then2(&on_buf, &on_buf_err);
        retain_fetch_closure(on_buf);
        retain_fetch_closure(on_buf_err);
    });

    let promise = window.fetch_with_str(&url);
    let _ = promise.then2(&on_resp, &on_err);
    retain_fetch_closure(on_resp);
    retain_fetch_closure(on_err);
}
