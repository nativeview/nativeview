//! Files that the session loads from the site when it needs them, each of them once.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use nativeview_docs::RemoteLoadError;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::JsValue;

use super::{DocsWebSession, promise_then2, schedule_session_repaint};
use crate::host::DocsHost;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fetch {
    InFlight,
    Loaded,
    Failed,
}

/// What the session has asked the server for, by the path below the root of the site.
#[derive(Clone, Default)]
pub(super) struct Fetches(Rc<RefCell<HashMap<String, Fetch>>>);

impl Fetches {
    /// Marks files as loaded that the page brought along.
    pub(super) fn note_loaded(&self, paths: impl IntoIterator<Item = String>) {
        self.0.borrow_mut().extend(paths.into_iter().map(|path| (path, Fetch::Loaded)));
    }

    /// Lets everything that failed be loaded again.
    pub(super) fn forget_failures(&self) {
        self.0.borrow_mut().retain(|_, fetch| *fetch != Fetch::Failed);
    }

    /// Lets `path` be loaded again, unless it is on its way.
    pub(super) fn forget(&self, path: &str) {
        let mut fetches = self.0.borrow_mut();
        if fetches.get(path).is_some_and(|fetch| *fetch != Fetch::InFlight) {
            fetches.remove(path);
        }
    }
}

/// A file of the site, and what to do with it.
pub(super) struct SiteFile {
    /// Path below the root of the site.
    pub path: String,
    pub install: fn(&DocsHost, &[u8]) -> Result<(), String>,
    /// Tells the reader that the file did not arrive, for those that are missed.
    pub on_failure: Option<fn(&DocsHost, &str, RemoteLoadError)>,
}

impl DocsWebSession {
    /// Loads `file` and repaints, unless it was asked for before.
    pub(super) fn load(&self, file: SiteFile) {
        let SiteFile { path, install, on_failure } = file;
        if self.fetches.0.borrow().contains_key(&path) {
            return;
        }
        self.fetches.0.borrow_mut().insert(path.clone(), Fetch::InFlight);
        let url = asset_url(&self.base_path, &path);
        let (fetches, host, session) = (self.fetches.clone(), Rc::downgrade(&self.host), self.self_weak.clone());
        fetch_bytes(&url.clone(), move |answer| {
            let Some(host) = host.upgrade() else { return };
            let installed = answer.and_then(|bytes| {
                install(&host, &bytes).map_err(|err| {
                    warn(&format!("'{url}' cannot be read: {err}"));
                    RemoteLoadError::Unreadable
                })
            });
            let state = if installed.is_ok() { Fetch::Loaded } else { Fetch::Failed };
            fetches.0.borrow_mut().insert(path.clone(), state);
            match (installed, on_failure) {
                (Ok(()), _) => {}
                (Err(error), Some(on_failure)) => on_failure(&host, &path, error),
                (Err(_), None) => return,
            }
            schedule_session_repaint(session);
        });
    }
}

fn warn(message: &str) {
    web_sys::console::warn_1(&JsValue::from_str(&format!("[nativeview-docs-site] {message}")));
}

fn asset_url(base_path: &str, path: &str) -> String {
    let path = path.trim_start_matches('/');
    match base_path.trim().trim_matches('/') {
        "" => format!("/{path}"),
        base => format!("/{base}/{path}"),
    }
}

/// Loads `url` and calls `done` with its bytes, or with what went wrong.
fn fetch_bytes(url: &str, done: impl FnOnce(Result<Vec<u8>, RemoteLoadError>) + 'static) {
    let done = Rc::new(RefCell::new(Some(done)));
    let finish = move |answer| {
        if let Some(done) = done.borrow_mut().take() {
            done(answer);
        }
    };
    let Some(window) = web_sys::window() else {
        finish(Err(RemoteLoadError::Unreachable));
        return;
    };
    // The bytes of the file, or the status as a number.
    let on_response = Closure::once(|response: JsValue| match response.dyn_into::<web_sys::Response>() {
        Ok(response) if response.ok() => response.array_buffer().map_or(JsValue::UNDEFINED, JsValue::from),
        Ok(response) => JsValue::from_f64(f64::from(response.status())),
        Err(_) => JsValue::UNDEFINED,
    });
    let warn_url = url.to_owned();
    let on_body = {
        let finish = finish.clone();
        Closure::once(move |body: JsValue| {
            finish(if let Some(status) = body.as_f64() {
                // A file that was never built is no news: small sites have no API reference.
                if status != 404.0 {
                    warn(&format!("'{warn_url}' answered with HTTP {status}"));
                }
                Err(RemoteLoadError::Status(status as u16))
            } else if body.is_instance_of::<js_sys::ArrayBuffer>() {
                Ok(js_sys::Uint8Array::new(&body).to_vec())
            } else {
                Err(RemoteLoadError::Unreadable)
            });
        })
    };
    let warn_url = url.to_owned();
    let on_error = Closure::once(move |err: JsValue| {
        warn(&format!("'{warn_url}' did not arrive: {err:?}"));
        finish(Err(RemoteLoadError::Unreachable));
    });
    let response = window.fetch_with_str(url);
    let body = promise_then2(&response, &on_response.into_js_value(), &JsValue::UNDEFINED);
    let _ = promise_then2(&body, &on_body.into_js_value(), &on_error.into_js_value());
}
