//! Browser `wasm32` leaf provider for `SERVICE_CLIPBOARD` (`0x0010`).
//!
//! Uses a synchronous shadow buffer + DOM `copy`/`paste` listeners alongside an asynchronous
//! `HandlerReply::Pending` path for `navigator.clipboard.readText()` managed through a
//! `thread_local!` closure slab keyed by `request_id` (zero `unsafe impl Send`, zero leaked
//! closures).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use std::any::{Any, TypeId};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use nve_abi::SERVICE_CLIPBOARD;
use nve_clipboard::{
    decode_write_text_request, encode_read_text_response, ClipboardBackend, METHOD_CLEAR,
    METHOD_HAS_TEXT, METHOD_READ_TEXT, METHOD_WRITE_TEXT,
};
use nve_host_services::{
    pack_typed, CompletionSink, HandlerReply, HostServiceHandler, ResponseBuf, ServiceError,
};

static NEXT_INSTANCE_ID: AtomicU64 = AtomicU64::new(1);

/// Browser clipboard [`HostServiceHandler`] for [`SERVICE_CLIPBOARD`].
///
/// All `!Send` JS closures live in a `thread_local!` slab indexed by `instance_id` / `request_id`,
/// so `WebClipboard` is safely `Send + Sync` without any `unsafe impl`.
pub struct WebClipboard {
    instance_id: u64,
    shadow: Arc<Mutex<Option<String>>>,
    force_async_read: AtomicBool,
}

impl Default for WebClipboard {
    fn default() -> Self {
        Self::new()
    }
}

impl WebClipboard {
    /// Creates a browser clipboard handler and (on `wasm32`) attaches DOM `copy`/`paste` listeners
    /// keeping the shadow buffer synchronized.
    pub fn new() -> Self {
        let instance_id = NEXT_INSTANCE_ID.fetch_add(1, Ordering::Relaxed);
        let shadow = Arc::new(Mutex::new(None));
        drop(shadow.lock());
        #[cfg(target_arch = "wasm32")]
        wasm_impl::attach_dom_listeners(instance_id, Arc::clone(&shadow));
        Self {
            instance_id,
            shadow,
            force_async_read: AtomicBool::new(false),
        }
    }

    /// Creates a deterministic instance without attaching global DOM listeners (useful for tests).
    pub fn headless() -> Self {
        let shadow = Arc::new(Mutex::new(None));
        drop(shadow.lock());
        Self {
            instance_id: NEXT_INSTANCE_ID.fetch_add(1, Ordering::Relaxed),
            shadow,
            force_async_read: AtomicBool::new(false),
        }
    }

    /// Enables simulated `HandlerReply::Pending` reads on native hosts for async lifecycle tests.
    pub fn set_force_async_read(&self, enabled: bool) {
        self.force_async_read.store(enabled, Ordering::Release);
    }

    /// Returns a snapshot of the synchronous shadow clipboard buffer.
    pub fn shadow_text(&self) -> Option<String> {
        self.shadow
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Updates the synchronous shadow clipboard buffer directly (e.g. from DOM `paste` events).
    pub fn set_shadow_text(&self, text: Option<String>) {
        *self.shadow.lock().unwrap_or_else(|e| e.into_inner()) = text;
    }

    /// Returns whether the shadow buffer currently holds non-empty text (zero heap allocation).
    #[inline]
    pub fn has_shadow_text(&self) -> bool {
        self.shadow
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_deref()
            .is_some_and(|s| !s.is_empty())
    }

    /// Cancels all in-flight browser clipboard `readText()` Promises owned by this instance and
    /// drops their `Closure` entries without leaking.
    pub fn cancel_pending(&self) {
        #[cfg(target_arch = "wasm32")]
        wasm_impl::cancel_for_instance(self.instance_id);
    }

    /// Drops `wasm-bindgen` closures for Promises that have already settled outside JS callbacks.
    pub fn reap_settled_closures() {
        #[cfg(target_arch = "wasm32")]
        wasm_impl::reap_settled();
    }
}

impl Drop for WebClipboard {
    fn drop(&mut self) {
        #[cfg(target_arch = "wasm32")]
        {
            wasm_impl::cancel_for_instance(self.instance_id);
            wasm_impl::detach_dom_listeners(self.instance_id);
        }
        let _ = self.instance_id;
    }
}

impl ClipboardBackend for WebClipboard {
    fn read_text(&self) -> Result<Option<String>, ServiceError> {
        Ok(self.shadow_text())
    }

    fn write_text(&self, text: &str) -> Result<(), ServiceError> {
        *self.shadow.lock().unwrap_or_else(|e| e.into_inner()) = Some(text.to_owned());
        #[cfg(target_arch = "wasm32")]
        wasm_impl::write_text(text);
        Ok(())
    }

    fn has_text(&self) -> Result<bool, ServiceError> {
        Ok(self.has_shadow_text())
    }

    fn clear(&self) -> Result<(), ServiceError> {
        *self.shadow.lock().unwrap_or_else(|e| e.into_inner()) = None;
        #[cfg(target_arch = "wasm32")]
        wasm_impl::write_text("");
        Ok(())
    }
}

impl HostServiceHandler for WebClipboard {
    fn service_id(&self) -> u32 {
        SERVICE_CLIPBOARD
    }

    fn handle(
        &self,
        method_id: u32,
        request_id: u64,
        request: &[u8],
        done: &CompletionSink,
    ) -> Result<HandlerReply, ServiceError> {
        match method_id {
            METHOD_WRITE_TEXT => {
                let text = decode_write_text_request(request)?;
                self.write_text(&text)?;
                Ok(HandlerReply::empty())
            }
            METHOD_HAS_TEXT => {
                let flag = [u8::from(self.has_shadow_text())];
                Ok(HandlerReply::Ready(ResponseBuf::from_slice_or_vec(&flag)))
            }
            METHOD_CLEAR => {
                self.clear()?;
                Ok(HandlerReply::empty())
            }
            METHOD_READ_TEXT => {
                #[cfg(target_arch = "wasm32")]
                {
                    if wasm_impl::start_async_read(
                        self.instance_id,
                        request_id,
                        Arc::clone(&self.shadow),
                        done.clone(),
                    ) {
                        return Ok(HandlerReply::Pending);
                    }
                }
                #[cfg(not(target_arch = "wasm32"))]
                {
                    let _ = (request_id, done);
                    if self.force_async_read.load(Ordering::Acquire) {
                        return Ok(HandlerReply::Pending);
                    }
                }
                let text = self.shadow_text();
                let bytes = encode_read_text_response(text.as_deref())?;
                Ok(HandlerReply::ready(bytes))
            }
            _ => Err(ServiceError::Unsupported),
        }
    }

    fn typed_backend(self: Arc<Self>) -> Option<(TypeId, Arc<dyn Any + Send + Sync>)> {
        Some(pack_typed::<dyn ClipboardBackend>(self))
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm_impl {
    use std::cell::RefCell;
    use std::sync::{Arc, Mutex};

    use nve_clipboard::encode_read_text_response;
    use nve_host_services::{CompletionSink, ServiceError};
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen(inline_js = "
const pendingReads = new Map();
const clipListeners = new Map();

export function nve_web_clip_write(text) {
  try {
    if (typeof navigator !== 'undefined' && navigator.clipboard && typeof navigator.clipboard.writeText === 'function') {
      const p = navigator.clipboard.writeText(text);
      if (p && typeof p.catch === 'function') p.catch(() => {});
    }
  } catch (_) {}
}

export function nve_web_clip_read(reqId, onOk, onErr) {
  try {
    if (typeof navigator === 'undefined' || !navigator.clipboard || typeof navigator.clipboard.readText !== 'function') {
      return false;
    }
    pendingReads.set(reqId, { onOk, onErr });
    Promise.resolve(navigator.clipboard.readText()).then(
      (txt) => {
        const entry = pendingReads.get(reqId);
        if (entry) {
          pendingReads.delete(reqId);
          entry.onOk(String(txt ?? ''));
        }
      },
      (err) => {
        const entry = pendingReads.get(reqId);
        if (entry) {
          pendingReads.delete(reqId);
          const name = err && err.name ? String(err.name) : '';
          entry.onErr(name);
        }
      }
    );
    return true;
  } catch (_) {
    pendingReads.delete(reqId);
    return false;
  }
}

export function nve_web_clip_cancel(reqId) {
  pendingReads.delete(reqId);
}

export function nve_web_clip_attach(instId, onText) {
  if (typeof window === 'undefined' || typeof window.addEventListener !== 'function') return;
  const onCopy = (e) => {
    try {
      const data = e && e.clipboardData ? e.clipboardData.getData('text/plain') : '';
      if (data) { onText(data); return; }
      const sel = typeof window.getSelection === 'function' ? String(window.getSelection() || '') : '';
      if (sel) onText(sel);
    } catch (_) {}
  };
  const onPaste = (e) => {
    try {
      const data = e && e.clipboardData ? e.clipboardData.getData('text/plain') : '';
      if (data) onText(data);
    } catch (_) {}
  };
  window.addEventListener('copy', onCopy, true);
  window.addEventListener('paste', onPaste, true);
  clipListeners.set(instId, { onCopy, onPaste });
}

export function nve_web_clip_detach(instId) {
  const entry = clipListeners.get(instId);
  if (!entry) return;
  clipListeners.delete(instId);
  if (typeof window !== 'undefined' && typeof window.removeEventListener === 'function') {
    window.removeEventListener('copy', entry.onCopy, true);
    window.removeEventListener('paste', entry.onPaste, true);
  }
}
")]
    extern "C" {
        fn nve_web_clip_write(text: &str);
        fn nve_web_clip_read(req_id: f64, on_ok: &JsValue, on_err: &JsValue) -> bool;
        fn nve_web_clip_cancel(req_id: f64);
        fn nve_web_clip_attach(inst_id: f64, on_text: &JsValue);
        fn nve_web_clip_detach(inst_id: f64);
    }

    type TextClosure = Closure<dyn FnMut(String)>;

    struct PendingReadSlot {
        request_id: u64,
        instance_id: u64,
        _on_ok: TextClosure,
        _on_err: TextClosure,
    }

    thread_local! {
        static PENDING_READS: RefCell<Vec<PendingReadSlot>> = const { RefCell::new(Vec::new()) };
        static SETTLED_IDS: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
        static DOM_LISTENERS: RefCell<Vec<(u64, TextClosure)>> = const { RefCell::new(Vec::new()) };
    }

    pub(super) fn write_text(text: &str) {
        nve_web_clip_write(text);
    }

    pub(super) fn attach_dom_listeners(instance_id: u64, shadow: Arc<Mutex<Option<String>>>) {
        let cb = Closure::<dyn FnMut(String)>::new(move |txt: String| {
            *shadow.lock().unwrap_or_else(|e| e.into_inner()) = Some(txt);
        });
        nve_web_clip_attach(instance_id as f64, cb.as_ref());
        DOM_LISTENERS.with(|list| {
            let mut guard = list.borrow_mut();
            guard.retain(|(id, _)| *id != instance_id);
            guard.push((instance_id, cb));
        });
    }

    pub(super) fn detach_dom_listeners(instance_id: u64) {
        nve_web_clip_detach(instance_id as f64);
        DOM_LISTENERS.with(|list| {
            list.borrow_mut().retain(|(id, _)| *id != instance_id);
        });
    }

    pub(super) fn reap_settled() {
        let settled: Vec<u64> = SETTLED_IDS.with(|ids| std::mem::take(&mut *ids.borrow_mut()));
        if settled.is_empty() {
            return;
        }
        PENDING_READS.with(|list| {
            list.borrow_mut()
                .retain(|slot| !settled.contains(&slot.request_id));
        });
    }

    pub(super) fn cancel_for_instance(instance_id: u64) {
        reap_settled();
        let to_cancel: Vec<u64> = PENDING_READS.with(|list| {
            list.borrow()
                .iter()
                .filter_map(|slot| (slot.instance_id == instance_id).then_some(slot.request_id))
                .collect()
        });
        for req_id in &to_cancel {
            nve_web_clip_cancel(*req_id as f64);
        }
        PENDING_READS.with(|list| {
            list.borrow_mut()
                .retain(|slot| slot.instance_id != instance_id);
        });
    }

    pub(super) fn start_async_read(
        instance_id: u64,
        request_id: u64,
        shadow: Arc<Mutex<Option<String>>>,
        done: CompletionSink,
    ) -> bool {
        reap_settled();
        let shadow_ok = Arc::clone(&shadow);
        let done_ok = done.clone();
        let on_ok = Closure::<dyn FnMut(String)>::new(move |text: String| {
            *shadow_ok.lock().unwrap_or_else(|e| e.into_inner()) = Some(text.clone());
            match encode_read_text_response(Some(&text)) {
                Ok(payload) => {
                    let _ = done_ok.complete_ok(request_id, payload);
                }
                Err(err) => {
                    let _ = done_ok.complete_err(request_id, &err);
                }
            }
            SETTLED_IDS.with(|ids| ids.borrow_mut().push(request_id));
        });

        let on_err = Closure::<dyn FnMut(String)>::new(move |name: String| {
            let fallback = shadow.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if let Some(cached) = fallback {
                if let Ok(payload) = encode_read_text_response(Some(&cached)) {
                    let _ = done.complete_ok(request_id, payload);
                } else {
                    let _ = done.complete_err(request_id, &ServiceError::PermissionDenied);
                }
            } else if name.eq_ignore_ascii_case("NotAllowedError") {
                let _ = done.complete_err(request_id, &ServiceError::PermissionDenied);
            } else {
                let _ = done.complete_err(request_id, &ServiceError::Unsupported);
            }
            SETTLED_IDS.with(|ids| ids.borrow_mut().push(request_id));
        });

        let started = nve_web_clip_read(request_id as f64, on_ok.as_ref(), on_err.as_ref());
        if started {
            PENDING_READS.with(|list| {
                let mut guard = list.borrow_mut();
                guard.retain(|s| s.request_id != request_id);
                guard.push(PendingReadSlot {
                    request_id,
                    instance_id,
                    _on_ok: on_ok,
                    _on_err: on_err,
                });
            });
        }
        started
    }
}
