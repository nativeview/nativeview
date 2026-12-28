//! Browser `wasm32` crash observability: installs `std::panic::set_hook`, a single ref-counted
//! pair of `window` `error` and `unhandledrejection` listeners, JS stack capture, and
//! `window.__nvOnCrash` dispatch with strict re-entrancy protection and clean RAII teardown.

use std::cell::RefCell;

use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::crash::{
    CrashKind, CrashReport, CrashReporterGuard, ListenerRefCounter, install_panic_reporter,
    record_crash,
};

#[wasm_bindgen(inline_js = r#"
export function nvCaptureJsStack() {
  try {
    const err = new Error();
    return typeof err.stack === "string" ? err.stack : "";
  } catch (_) {
    return "";
  }
}

export function nvDispatchWindowOnCrash(kind, message, location, stack, fatal) {
  const fn =
    (typeof window !== "undefined" && typeof window.__nvOnCrash === "function" && window.__nvOnCrash) ||
    (typeof globalThis !== "undefined" && typeof globalThis.__nvOnCrash === "function" && globalThis.__nvOnCrash) ||
    null;
  if (!fn) return;
  try {
    fn({
      kind,
      message,
      location: location ?? null,
      stack: stack ?? null,
      fatal: Boolean(fatal),
    });
  } catch (_) {
    // Never propagate exceptions out of a crash hook.
  }
}

export function nvExtractErrorStack(ev) {
  try {
    const err = ev && ev.error;
    if (err && typeof err.stack === "string") return err.stack;
  } catch (_) {}
  return "";
}

export function nvExtractRejectionMessage(ev) {
  try {
    const reason = ev && ev.reason;
    if (reason === undefined) return "unhandled promise rejection";
    if (reason === null) return "unhandled promise rejection (null)";
    if (typeof reason === "string") return reason;
    if (typeof reason === "object" && typeof reason.message === "string" && reason.message) {
      return reason.message;
    }
    return String(reason);
  } catch (_) {
    return "unhandled promise rejection";
  }
}

export function nvExtractRejectionStack(ev) {
  try {
    const reason = ev && ev.reason;
    if (reason && typeof reason.stack === "string") return reason.stack;
  } catch (_) {}
  return "";
}
"#)]
extern "C" {
    #[wasm_bindgen(js_name = nvCaptureJsStack)]
    fn nv_capture_js_stack() -> String;
    #[wasm_bindgen(js_name = nvDispatchWindowOnCrash)]
    fn nv_dispatch_window_on_crash(
        kind: &str,
        message: &str,
        location: Option<&str>,
        stack: Option<&str>,
        fatal: bool,
    );
    #[wasm_bindgen(js_name = nvExtractErrorStack)]
    fn nv_extract_error_stack(ev: &JsValue) -> String;
    #[wasm_bindgen(js_name = nvExtractRejectionMessage)]
    fn nv_extract_rejection_message(ev: &JsValue) -> String;
    #[wasm_bindgen(js_name = nvExtractRejectionStack)]
    fn nv_extract_rejection_stack(ev: &JsValue) -> String;
}

pub(crate) fn capture_js_stack() -> Option<String> {
    let raw = nv_capture_js_stack();
    if raw.is_empty() { None } else { Some(raw) }
}

pub(crate) fn dispatch_window_on_crash(report: &CrashReport) {
    nv_dispatch_window_on_crash(
        report.kind.as_str(),
        &report.message,
        report.location.as_deref(),
        report.stack.as_deref(),
        report.fatal,
    );
}

#[derive(Default)]
struct SharedWindowListeners {
    refs: ListenerRefCounter,
    window: Option<web_sys::Window>,
    on_error: Option<Closure<dyn FnMut(web_sys::ErrorEvent)>>,
    on_rejection: Option<Closure<dyn FnMut(web_sys::Event)>>,
}

impl SharedWindowListeners {
    fn acquire(&mut self) -> bool {
        let Some(window) = web_sys::window() else {
            return false;
        };
        if self.refs.acquire() {
            let on_error =
                Closure::<dyn FnMut(web_sys::ErrorEvent)>::new(move |ev: web_sys::ErrorEvent| {
                    let message = {
                        let m = ev.message();
                        if m.is_empty() {
                            "uncaught window error".to_owned()
                        } else {
                            m
                        }
                    };
                    let filename = ev.filename();
                    let location = if filename.is_empty() {
                        None
                    } else {
                        Some(format!("{filename}:{}:{}", ev.lineno(), ev.colno()))
                    };
                    let stack_raw = nv_extract_error_stack(ev.as_ref());
                    let stack = if stack_raw.is_empty() {
                        None
                    } else {
                        Some(stack_raw)
                    };
                    let _ = record_crash(&CrashReport {
                        kind: CrashKind::WindowError,
                        message,
                        location,
                        stack,
                        fatal: false,
                    });
                });

            let on_rejection =
                Closure::<dyn FnMut(web_sys::Event)>::new(move |ev: web_sys::Event| {
                    let message = nv_extract_rejection_message(ev.as_ref());
                    let stack_raw = nv_extract_rejection_stack(ev.as_ref());
                    let stack = if stack_raw.is_empty() {
                        None
                    } else {
                        Some(stack_raw)
                    };
                    let _ = record_crash(&CrashReport {
                        kind: CrashKind::UnhandledRejection,
                        message,
                        location: None,
                        stack,
                        fatal: false,
                    });
                });

            let _ =
                window.add_event_listener_with_callback("error", on_error.as_ref().unchecked_ref());
            let _ = window.add_event_listener_with_callback(
                "unhandledrejection",
                on_rejection.as_ref().unchecked_ref(),
            );
            self.window = Some(window);
            self.on_error = Some(on_error);
            self.on_rejection = Some(on_rejection);
        }
        true
    }

    fn release(&mut self) {
        if !self.refs.release() {
            return;
        }
        let Some(window) = self.window.take() else {
            self.on_error = None;
            self.on_rejection = None;
            return;
        };
        if let Some(cb) = self.on_error.take() {
            let _ = window.remove_event_listener_with_callback("error", cb.as_ref().unchecked_ref());
        }
        if let Some(cb) = self.on_rejection.take() {
            let _ = window.remove_event_listener_with_callback(
                "unhandledrejection",
                cb.as_ref().unchecked_ref(),
            );
        }
    }
}

thread_local! {
    static SHARED_LISTENERS: RefCell<SharedWindowListeners> =
        RefCell::new(SharedWindowListeners::default());
}

/// RAII guard owning one crash recorder registration plus a ref-counted lease on the shared
/// `window` `error` and `unhandledrejection` listeners. Dropping unregisters only this guard's
/// recorder and detaches the shared `window` listeners when the last guard is dropped.
pub struct BrowserCrashReporterGuard {
    _panic_guard: CrashReporterGuard,
    attached: bool,
}

impl BrowserCrashReporterGuard {
    /// Explicitly uninstalls this guard's recorder and releases its shared listener lease.
    pub fn uninstall(mut self) {
        self.release_listener_lease();
    }

    fn release_listener_lease(&mut self) {
        if !self.attached {
            return;
        }
        self.attached = false;
        SHARED_LISTENERS.with(|cell| cell.borrow_mut().release());
    }
}

impl Drop for BrowserCrashReporterGuard {
    fn drop(&mut self) {
        self.release_listener_lease();
    }
}

/// Installs the browser crash observability pipeline:
/// 1. Registers `recorder` and installs `std::panic::set_hook` (once, capturing panic message,
///    `file:line:col`, and JS `new Error().stack`).
/// 2. Acquires a ref-counted lease on ONE shared pair of `window` `error` and `unhandledrejection`
///    listeners (attaching on `0 -> 1`, detaching on `1 -> 0`) so multiple active guards never
///    cause duplicate `N^2` reports or duplicate `window.__nvOnCrash` invocations.
/// 3. Returns a [`BrowserCrashReporterGuard`] that cleanly tears down on drop.
#[must_use]
pub fn install_crash_reporter<F>(recorder: F) -> BrowserCrashReporterGuard
where
    F: Fn(&CrashReport) + Send + Sync + 'static,
{
    let panic_guard = install_panic_reporter(recorder);
    let attached = SHARED_LISTENERS.with(|cell| cell.borrow_mut().acquire());
    BrowserCrashReporterGuard {
        _panic_guard: panic_guard,
        attached,
    }
}
