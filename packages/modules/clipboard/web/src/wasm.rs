//! Browser `wasm32` `wasm-bindgen` glue & re-entrant-safe closure slab for `nve-clipboard-web`.

use std::cell::{Cell, RefCell};
use std::sync::{Arc, Mutex};

use nve_clipboard::encode_read_text_response;
use nve_host_services::{CompletionSink, ServiceError};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;

use crate::ClipboardSlabCounts;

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

export function nve_web_clip_read(token, onOk, onErr) {
  try {
    if (typeof navigator === 'undefined' || !navigator.clipboard || typeof navigator.clipboard.readText !== 'function') {
      return false;
    }
    pendingReads.set(token, { onOk, onErr });
    Promise.resolve(navigator.clipboard.readText()).then(
      (txt) => {
        const entry = pendingReads.get(token);
        if (entry) {
          pendingReads.delete(token);
          entry.onOk(String(txt ?? ''));
        }
      },
      (err) => {
        const entry = pendingReads.get(token);
        if (entry) {
          pendingReads.delete(token);
          const name = err && err.name ? String(err.name) : '';
          entry.onErr(name);
        }
      }
    );
    return true;
  } catch (_) {
    pendingReads.delete(token);
    return false;
  }
}

export function nve_web_clip_cancel(token) {
  pendingReads.delete(token);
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

export function nve_web_clip_pending_count() {
  return pendingReads.size;
}

export function nve_web_clip_listener_count() {
  return clipListeners.size;
}
")]
extern "C" {
    fn nve_web_clip_write(text: &str);
    fn nve_web_clip_read(token: f64, on_ok: &JsValue, on_err: &JsValue) -> bool;
    fn nve_web_clip_cancel(token: f64);
    fn nve_web_clip_attach(inst_id: f64, on_text: &JsValue);
    fn nve_web_clip_detach(inst_id: f64);
    fn nve_web_clip_pending_count() -> u32;
    fn nve_web_clip_listener_count() -> u32;
}

type TextClosure = Closure<dyn FnMut(String)>;

struct PendingReadSlot {
    token: u64,
    instance_id: u64,
    _on_ok: TextClosure,
    _on_err: TextClosure,
}

thread_local! {
    static PENDING_READS: RefCell<Vec<PendingReadSlot>> = const { RefCell::new(Vec::new()) };
    static SETTLED_TOKENS: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
    static ACTIVE_READ_TOKEN: Cell<Option<u64>> = const { Cell::new(None) };
    static DOM_LISTENERS: RefCell<Vec<(u64, TextClosure)>> = const { RefCell::new(Vec::new()) };
    static ACTIVE_LISTENER_ID: Cell<Option<u64>> = const { Cell::new(None) };
    static DEFERRED_DETACH_IDS: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

struct ActiveReadGuard {
    token: u64,
    prev: Option<u64>,
}

impl ActiveReadGuard {
    fn enter(token: u64) -> Self {
        let prev = ACTIVE_READ_TOKEN.with(|c| c.replace(Some(token)));
        Self { token, prev }
    }
}

impl Drop for ActiveReadGuard {
    fn drop(&mut self) {
        ACTIVE_READ_TOKEN.with(|c| c.set(self.prev));
        SETTLED_TOKENS.with(|ids| ids.borrow_mut().push(self.token));
    }
}

struct ActiveListenerGuard {
    prev: Option<u64>,
}

impl ActiveListenerGuard {
    fn enter(instance_id: u64) -> Self {
        let prev = ACTIVE_LISTENER_ID.with(|c| c.replace(Some(instance_id)));
        Self { prev }
    }
}

impl Drop for ActiveListenerGuard {
    fn drop(&mut self) {
        ACTIVE_LISTENER_ID.with(|c| c.set(self.prev));
    }
}

pub(crate) fn write_text(text: &str) {
    nve_web_clip_write(text);
}

pub(crate) fn attach_dom_listeners(instance_id: u64, shadow: Arc<Mutex<Option<String>>>) {
    reap_settled();
    let cb = Closure::<dyn FnMut(String)>::new(move |txt: String| {
        let _guard = ActiveListenerGuard::enter(instance_id);
        *shadow.lock().unwrap_or_else(|e| e.into_inner()) = Some(txt);
    });
    nve_web_clip_attach(instance_id as f64, cb.as_ref());
    DOM_LISTENERS.with(|list| {
        let mut guard = list.borrow_mut();
        guard.retain(|(id, _)| *id != instance_id);
        guard.push((instance_id, cb));
    });
}

pub(crate) fn detach_dom_listeners(instance_id: u64) {
    nve_web_clip_detach(instance_id as f64);
    let active = ACTIVE_LISTENER_ID.with(Cell::get);
    if active == Some(instance_id) {
        DEFERRED_DETACH_IDS.with(|ids| ids.borrow_mut().push(instance_id));
        return;
    }
    DOM_LISTENERS.with(|list| {
        list.borrow_mut().retain(|(id, _)| *id != instance_id);
    });
}

pub(crate) fn reap_settled() {
    let active_read = ACTIVE_READ_TOKEN.with(Cell::get);
    let settled: Vec<u64> = SETTLED_TOKENS.with(|ids| std::mem::take(&mut *ids.borrow_mut()));
    if !settled.is_empty() {
        let mut still_active = Vec::new();
        PENDING_READS.with(|list| {
            list.borrow_mut().retain(|slot| {
                if settled.contains(&slot.token) {
                    if active_read == Some(slot.token) {
                        still_active.push(slot.token);
                        true
                    } else {
                        false
                    }
                } else {
                    true
                }
            });
        });
        if !still_active.is_empty() {
            SETTLED_TOKENS.with(|ids| ids.borrow_mut().extend(still_active));
        }
    }
    let active_listener = ACTIVE_LISTENER_ID.with(Cell::get);
    let deferred_dom: Vec<u64> =
        DEFERRED_DETACH_IDS.with(|ids| std::mem::take(&mut *ids.borrow_mut()));
    if !deferred_dom.is_empty() {
        let mut still_active = Vec::new();
        DOM_LISTENERS.with(|list| {
            list.borrow_mut().retain(|(id, _)| {
                if deferred_dom.contains(id) {
                    if active_listener == Some(*id) {
                        still_active.push(*id);
                        true
                    } else {
                        false
                    }
                } else {
                    true
                }
            });
        });
        if !still_active.is_empty() {
            DEFERRED_DETACH_IDS.with(|ids| ids.borrow_mut().extend(still_active));
        }
    }
}

pub(crate) fn cancel_for_instance(instance_id: u64) {
    reap_settled();
    let active = ACTIVE_READ_TOKEN.with(Cell::get);
    let to_cancel: Vec<u64> = PENDING_READS.with(|list| {
        list.borrow()
            .iter()
            .filter_map(|slot| (slot.instance_id == instance_id).then_some(slot.token))
            .collect()
    });
    for token in &to_cancel {
        nve_web_clip_cancel(*token as f64);
    }
    let mut defer = Vec::new();
    PENDING_READS.with(|list| {
        list.borrow_mut().retain(|slot| {
            if slot.instance_id != instance_id {
                return true;
            }
            if active == Some(slot.token) {
                defer.push(slot.token);
                true
            } else {
                false
            }
        });
    });
    if !defer.is_empty() {
        SETTLED_TOKENS.with(|ids| ids.borrow_mut().extend(defer));
    }
}

pub(crate) fn start_async_read(
    token: u64,
    instance_id: u64,
    request_id: u64,
    shadow: Arc<Mutex<Option<String>>>,
    done: CompletionSink,
) -> bool {
    reap_settled();
    let shadow_ok = Arc::clone(&shadow);
    let done_ok = done.clone();
    let on_ok = Closure::<dyn FnMut(String)>::new(move |text: String| {
        let _guard = ActiveReadGuard::enter(token);
        *shadow_ok.lock().unwrap_or_else(|e| e.into_inner()) = Some(text.clone());
        match encode_read_text_response(Some(&text)) {
            Ok(payload) => {
                let _ = done_ok.complete_ok(request_id, payload);
            }
            Err(err) => {
                let _ = done_ok.complete_err(request_id, &err);
            }
        }
    });

    let on_err = Closure::<dyn FnMut(String)>::new(move |name: String| {
        let _guard = ActiveReadGuard::enter(token);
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
    });

    let started = nve_web_clip_read(token as f64, on_ok.as_ref(), on_err.as_ref());
    if started {
        PENDING_READS.with(|list| {
            list.borrow_mut().push(PendingReadSlot {
                token,
                instance_id,
                _on_ok: on_ok,
                _on_err: on_err,
            });
        });
    }
    started
}

pub(crate) fn debug_slab_counts() -> ClipboardSlabCounts {
    ClipboardSlabCounts {
        pending_reads: PENDING_READS.with(|l| l.borrow().len()),
        dom_listeners: DOM_LISTENERS.with(|l| l.borrow().len()),
        js_pending_reads: nve_web_clip_pending_count() as usize,
        js_dom_listeners: nve_web_clip_listener_count() as usize,
    }
}
