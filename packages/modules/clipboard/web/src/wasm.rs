//! Browser `wasm32` `wasm-bindgen` glue & re-entrant-safe [`ReentrantSlotSlab`] for
//! `nve-clipboard-web`, with automatic deferred reaping on callback unwind.

use std::cell::{Cell, RefCell};
use std::sync::{Arc, Mutex};

use nve_abi::NveModStatus;
use nve_host_services::ReentrantSlotSlab;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;

use crate::{
    map_web_write_error_name, AsyncReadDone, AsyncWriteDone, ClipboardSlabCounts, PendingCallback,
};

#[wasm_bindgen(inline_js = "
const pendingOps = new Map();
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
    pendingOps.set(token, { onOk, onErr });
    Promise.resolve(navigator.clipboard.readText()).then(
      (txt) => {
        const entry = pendingOps.get(token);
        if (entry) {
          pendingOps.delete(token);
          entry.onOk(String(txt ?? ''));
        }
      },
      (err) => {
        const entry = pendingOps.get(token);
        if (entry) {
          pendingOps.delete(token);
          const name = err && err.name ? String(err.name) : '';
          entry.onErr(name);
        }
      }
    );
    return true;
  } catch (_) {
    pendingOps.delete(token);
    return false;
  }
}

export function nve_web_clip_write_async(token, text, onOk, onErr) {
  try {
    if (typeof navigator === 'undefined' || !navigator.clipboard || typeof navigator.clipboard.writeText !== 'function') {
      return false;
    }
    pendingOps.set(token, { onOk, onErr });
    Promise.resolve(navigator.clipboard.writeText(text)).then(
      () => {
        const entry = pendingOps.get(token);
        if (entry) {
          pendingOps.delete(token);
          entry.onOk('');
        }
      },
      (err) => {
        const entry = pendingOps.get(token);
        if (entry) {
          pendingOps.delete(token);
          const name = err && err.name ? String(err.name) : '';
          entry.onErr(name);
        }
      }
    );
    return true;
  } catch (_) {
    pendingOps.delete(token);
    return false;
  }
}

export function nve_web_clip_cancel(token) {
  pendingOps.delete(token);
}

export function nve_web_clip_attach(instId, onText) {
  if (typeof window === 'undefined' || typeof window.addEventListener !== 'function') return;
  const onCopyOrCut = (e) => {
    try {
      const data = e && e.clipboardData ? e.clipboardData.getData('text/plain') : '';
      if (data) { onText(data); return; }
      const el = typeof document !== 'undefined' ? document.activeElement : null;
      if (el && typeof el.value === 'string' && typeof el.selectionStart === 'number' && typeof el.selectionEnd === 'number' && el.selectionEnd > el.selectionStart) {
        onText(el.value.slice(el.selectionStart, el.selectionEnd));
        return;
      }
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
  window.addEventListener('copy', onCopyOrCut, true);
  window.addEventListener('cut', onCopyOrCut, true);
  window.addEventListener('paste', onPaste, true);
  clipListeners.set(instId, { onCopyOrCut, onPaste });
}

export function nve_web_clip_detach(instId) {
  const entry = clipListeners.get(instId);
  if (!entry) return;
  clipListeners.delete(instId);
  if (typeof window !== 'undefined' && typeof window.removeEventListener === 'function') {
    window.removeEventListener('copy', entry.onCopyOrCut, true);
    window.removeEventListener('cut', entry.onCopyOrCut, true);
    window.removeEventListener('paste', entry.onPaste, true);
  }
}

export function nve_web_clip_pending_count() {
  return pendingOps.size;
}

export function nve_web_clip_listener_count() {
  return clipListeners.size;
}

export function nve_web_clip_schedule_reap(cb) {
  const run = () => { try { cb(); } catch (_) {} };
  if (typeof queueMicrotask === 'function') {
    queueMicrotask(run);
  } else {
    Promise.resolve().then(run);
  }
}
")]
extern "C" {
    fn nve_web_clip_write(text: &str);
    fn nve_web_clip_read(token: f64, on_ok: &JsValue, on_err: &JsValue) -> bool;
    fn nve_web_clip_write_async(
        token: f64,
        text: &str,
        on_ok: &JsValue,
        on_err: &JsValue,
    ) -> bool;
    fn nve_web_clip_cancel(token: f64);
    fn nve_web_clip_attach(inst_id: f64, on_text: &JsValue);
    fn nve_web_clip_detach(inst_id: f64);
    fn nve_web_clip_pending_count() -> u32;
    fn nve_web_clip_listener_count() -> u32;
    fn nve_web_clip_schedule_reap(cb: &JsValue);
}

type TextClosure = Closure<dyn FnMut(String)>;

struct PendingOpSlot {
    instance_id: u64,
    on_done: Arc<Mutex<Option<PendingCallback>>>,
    _on_ok: TextClosure,
    _on_err: TextClosure,
}

thread_local! {
    static PENDING_OPS: RefCell<ReentrantSlotSlab<u64, PendingOpSlot>> =
        const { RefCell::new(ReentrantSlotSlab::new()) };
    static DOM_LISTENERS: RefCell<ReentrantSlotSlab<u64, TextClosure>> =
        const { RefCell::new(ReentrantSlotSlab::new()) };
    static REAP_SCHEDULED: Cell<bool> = const { Cell::new(false) };
    static REAP_CLOSURE: Closure<dyn FnMut()> = Closure::new(|| {
        REAP_SCHEDULED.with(|f| f.set(false));
        reap_settled();
    });
}

fn schedule_deferred_reap() {
    if REAP_SCHEDULED.with(|f| f.replace(true)) {
        return;
    }
    REAP_CLOSURE.with(|cb| nve_web_clip_schedule_reap(cb.as_ref()));
}

struct ActiveOpGuard(u64);

impl Drop for ActiveOpGuard {
    fn drop(&mut self) {
        let needs_reap = PENDING_OPS.with(|slab| slab.borrow_mut().leave(self.0, true));
        if needs_reap {
            schedule_deferred_reap();
        }
    }
}

struct ActiveListenerGuard(u64);

impl Drop for ActiveListenerGuard {
    fn drop(&mut self) {
        let needs_reap = DOM_LISTENERS.with(|slab| slab.borrow_mut().leave(self.0, false));
        if needs_reap {
            schedule_deferred_reap();
        }
    }
}

pub(crate) fn write_text(text: &str) {
    nve_web_clip_write(text);
}

pub(crate) fn attach_dom_listeners(instance_id: u64, shadow: Arc<Mutex<Option<String>>>) {
    reap_settled();
    let cb = Closure::<dyn FnMut(String)>::new(move |txt: String| {
        DOM_LISTENERS.with(|slab| slab.borrow_mut().enter(instance_id));
        let _guard = ActiveListenerGuard(instance_id);
        *shadow.lock().unwrap_or_else(|e| e.into_inner()) = Some(txt);
    });
    nve_web_clip_attach(instance_id as f64, cb.as_ref());
    let evicted = DOM_LISTENERS.with(|slab| slab.borrow_mut().insert(instance_id, cb));
    drop(evicted);
}

pub(crate) fn detach_dom_listeners(instance_id: u64) {
    nve_web_clip_detach(instance_id as f64);
    let evicted = DOM_LISTENERS.with(|slab| slab.borrow_mut().remove_or_defer(instance_id));
    drop(evicted);
}

pub(crate) fn reap_settled() {
    let evicted_ops = PENDING_OPS.with(|slab| slab.borrow_mut().reap_deferred());
    drop(evicted_ops);
    let evicted_listeners = DOM_LISTENERS.with(|slab| slab.borrow_mut().reap_deferred());
    drop(evicted_listeners);
}

fn cancel_matching(mut pred: impl FnMut(u64, &PendingOpSlot) -> bool) {
    let mut cancel_targets: Vec<(u64, Arc<Mutex<Option<PendingCallback>>>)> = Vec::new();
    let (_keys, evicted) = PENDING_OPS.with(|slab| {
        slab.borrow_mut().remove_where(
            |tok, slot| pred(tok, slot),
            |token, slot| {
                cancel_targets.push((token, Arc::clone(&slot.on_done)));
            },
        )
    });
    let mut to_cancel: Vec<PendingCallback> = Vec::with_capacity(cancel_targets.len());
    for (token, on_done) in cancel_targets {
        nve_web_clip_cancel(token as f64);
        let cb = on_done.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(cb) = cb {
            to_cancel.push(cb);
        }
    }
    drop(evicted);
    for cb in to_cancel {
        cb.cancel();
    }
}

pub(crate) fn cancel_for_instance(instance_id: u64) {
    cancel_matching(|_, slot| slot.instance_id == instance_id);
}

pub(crate) fn cancel_token(token: u64) {
    cancel_matching(|tok, _| tok == token);
}

pub(crate) fn start_async_read(
    token: u64,
    instance_id: u64,
    shadow: Arc<Mutex<Option<String>>>,
    on_done: AsyncReadDone,
) -> Result<u64, AsyncReadDone> {
    reap_settled();
    let shared_done = Arc::new(Mutex::new(Some(PendingCallback::Read(on_done))));
    let shadow_ok = Arc::clone(&shadow);
    let done_ok = Arc::clone(&shared_done);
    let on_ok = Closure::<dyn FnMut(String)>::new(move |text: String| {
        PENDING_OPS.with(|slab| slab.borrow_mut().enter(token));
        let _guard = ActiveOpGuard(token);
        *shadow_ok.lock().unwrap_or_else(|e| e.into_inner()) = Some(text.clone());
        let cb = done_ok.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(PendingCallback::Read(cb)) = cb {
            cb(Ok(Some(text)));
        }
    });

    let done_err = Arc::clone(&shared_done);
    let on_err = Closure::<dyn FnMut(String)>::new(move |name: String| {
        PENDING_OPS.with(|slab| slab.borrow_mut().enter(token));
        let _guard = ActiveOpGuard(token);
        let outcome = if name.eq_ignore_ascii_case("NotAllowedError")
            || name.eq_ignore_ascii_case("SecurityError")
        {
            Err(NveModStatus::PermissionDenied)
        } else {
            let cached = shadow.lock().unwrap_or_else(|e| e.into_inner()).clone();
            match cached {
                Some(cached) => Ok(Some(cached)),
                None => Err(NveModStatus::Unsupported),
            }
        };
        let cb = done_err.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(PendingCallback::Read(cb)) = cb {
            cb(outcome);
        }
    });

    if nve_web_clip_read(token as f64, on_ok.as_ref(), on_err.as_ref()) {
        let evicted = PENDING_OPS.with(|slab| {
            slab.borrow_mut().insert(
                token,
                PendingOpSlot {
                    instance_id,
                    on_done: shared_done,
                    _on_ok: on_ok,
                    _on_err: on_err,
                },
            )
        });
        drop(evicted);
        Ok(token)
    } else {
        match shared_done.lock().unwrap_or_else(|e| e.into_inner()).take() {
            Some(PendingCallback::Read(cb)) => Err(cb),
            _ => unreachable!("unstarted clipboard read callback must still exist"),
        }
    }
}

pub(crate) fn start_async_write(
    token: u64,
    instance_id: u64,
    shadow: Arc<Mutex<Option<String>>>,
    text: &str,
    on_done: AsyncWriteDone,
) -> Result<u64, AsyncWriteDone> {
    reap_settled();
    let shared_done = Arc::new(Mutex::new(Some(PendingCallback::Write(on_done))));
    let owned_text = text.to_owned();
    let done_ok = Arc::clone(&shared_done);
    let on_ok = Closure::<dyn FnMut(String)>::new(move |_| {
        PENDING_OPS.with(|slab| slab.borrow_mut().enter(token));
        let _guard = ActiveOpGuard(token);
        *shadow.lock().unwrap_or_else(|e| e.into_inner()) = Some(owned_text.clone());
        let cb = done_ok.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(PendingCallback::Write(cb)) = cb {
            cb(Ok(()));
        }
    });

    let done_err = Arc::clone(&shared_done);
    let on_err = Closure::<dyn FnMut(String)>::new(move |name: String| {
        PENDING_OPS.with(|slab| slab.borrow_mut().enter(token));
        let _guard = ActiveOpGuard(token);
        let status = map_web_write_error_name(&name);
        let cb = done_err.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(PendingCallback::Write(cb)) = cb {
            cb(Err(status));
        }
    });

    if nve_web_clip_write_async(token as f64, text, on_ok.as_ref(), on_err.as_ref()) {
        let evicted = PENDING_OPS.with(|slab| {
            slab.borrow_mut().insert(
                token,
                PendingOpSlot {
                    instance_id,
                    on_done: shared_done,
                    _on_ok: on_ok,
                    _on_err: on_err,
                },
            )
        });
        drop(evicted);
        Ok(token)
    } else {
        match shared_done.lock().unwrap_or_else(|e| e.into_inner()).take() {
            Some(PendingCallback::Write(cb)) => Err(cb),
            _ => unreachable!("unstarted clipboard write callback must still exist"),
        }
    }
}

pub(crate) fn debug_slab_counts() -> ClipboardSlabCounts {
    ClipboardSlabCounts {
        pending_reads: PENDING_OPS.with(|slab| slab.borrow().len()),
        dom_listeners: DOM_LISTENERS.with(|slab| slab.borrow().len()),
        js_pending_reads: nve_web_clip_pending_count() as usize,
        js_dom_listeners: nve_web_clip_listener_count() as usize,
    }
}
