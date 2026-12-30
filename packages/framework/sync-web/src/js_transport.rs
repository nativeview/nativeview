//! `wasm32` browser transport bindings: `web_sys::WebSocket` binary `ArrayBuffer` transport,
//! HTTP/3 `WebTransport` feature detection + bidi stream / RFC 9221 datagram bridge, `window` /
//! `document` `pagehide` & `visibilitychange` RAII listeners, and `requestAnimationFrame` /
//! `setInterval` presence tick scheduling.

use core::cell::{Cell, RefCell};
use std::rc::Rc;

use js_sys::{Array, ArrayBuffer, Function, Uint8Array};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{BinaryType, Event, MessageEvent, VisibilityState, WebSocket};

use crate::config::{BrowserCapabilities, WebSyncError};

#[wasm_bindgen(inline_js = r#"
export function nvSyncCapabilities() {
  const hasWs = typeof globalThis.WebSocket === "function";
  const hasWt = typeof globalThis.WebTransport === "function";
  return (hasWs ? 1 : 0) | (hasWt ? 2 : 0);
}

export function nvSyncWallNowMs() {
  return Date.now();
}

export function nvSyncMonoNowMs() {
  return (globalThis.performance && typeof globalThis.performance.now === "function")
    ? globalThis.performance.now()
    : Date.now();
}

export function nvClaimEarlyWs(url, protocols) {
  const map = globalThis.__nvEarly && globalThis.__nvEarly.s;
  if (!map) return null;
  const entry = map[url];
  if (!entry || entry.k !== "ws" || !entry.w) return null;
  const want = Array.isArray(protocols) ? protocols : [];
  const have = Array.isArray(entry.p) ? entry.p : [];
  let same = want.length === have.length;
  for (let i = 0; same && i < want.length; i++) if (want[i] !== have[i]) same = false;
  delete map[url];
  if (entry.t) clearTimeout(entry.t);
  const ws = entry.w;
  ws.onmessage = null;
  ws.onclose = null;
  ws.onerror = null;
  if (!same) {
    try { ws.close(); } catch (_) {}
    return null;
  }
  if (ws.readyState !== 0 && ws.readyState !== 1) return null;
  const queued = Array.isArray(entry.q) ? entry.q : [];
  entry.q = [];
  return [ws, queued];
}

export function nvQueueMicrotask(fn) {
  if (typeof globalThis.queueMicrotask === "function") {
    globalThis.queueMicrotask(fn);
  } else {
    Promise.resolve().then(fn);
  }
}

export function nvStartWebTransport(url, certHash, onOpen, onStreamChunk, onDatagram, onClose) {
  let closed = false;
  let wt = null;
  let streamWriter = null;
  let streamReader = null;
  let dgramWriter = null;
  let dgramReader = null;
  const teardown = (notifyRemote) => {
    if (closed) return;
    closed = true;
    try { streamReader?.cancel().catch(() => {}); } catch (_) {}
    try { dgramReader?.cancel().catch(() => {}); } catch (_) {}
    try { streamReader?.releaseLock(); } catch (_) {}
    try { dgramReader?.releaseLock(); } catch (_) {}
    try { streamWriter?.releaseLock(); } catch (_) {}
    try { dgramWriter?.releaseLock(); } catch (_) {}
    try { wt?.close(); } catch (_) {}
    if (notifyRemote) onClose();
  };
  (async () => {
    try {
      const hasCertHash = Boolean(certHash && certHash.byteLength === 32);
      let claimedWt = false;
      if (!hasCertHash) {
        const map = globalThis.__nvEarly && globalThis.__nvEarly.s;
        const entry = map && map[url];
        if (entry && entry.k === "wt" && entry.w) {
          delete map[url];
          if (entry.t) clearTimeout(entry.t);
          wt = entry.w;
          claimedWt = true;
        }
      }
      let bidi;
      if (claimedWt) {
        try {
          await wt.ready;
          if (closed) { try { wt.close(); } catch (_) {} return; }
          bidi = await wt.createBidirectionalStream();
        } catch (_) {
          if (closed) return;
          try { wt.close(); } catch (_) {}
          wt = new globalThis.WebTransport(url, {});
          wt.closed.catch(() => {});
          await wt.ready;
          if (closed) { try { wt.close(); } catch (_) {} return; }
          bidi = await wt.createBidirectionalStream();
        }
      } else {
        const opts = {};
        if (hasCertHash) {
          opts.serverCertificateHashes = [{ algorithm: "sha-256", value: certHash.slice().buffer }];
        }
        wt = new globalThis.WebTransport(url, opts);
        wt.closed.catch(() => {});
        await wt.ready;
        if (closed) { try { wt.close(); } catch (_) {} return; }
        bidi = await wt.createBidirectionalStream();
      }
      if (closed) {
        try { bidi.readable.cancel().catch(() => {}); } catch (_) {}
        try { wt.close(); } catch (_) {}
        return;
      }
      streamWriter = bidi.writable.getWriter();
      streamReader = bidi.readable.getReader();
      let hasDgrams = false;
      if (wt.datagrams && wt.datagrams.writable && wt.datagrams.readable) {
        hasDgrams = true;
        dgramWriter = wt.datagrams.writable.getWriter();
        dgramReader = wt.datagrams.readable.getReader();
        (async () => {
          try {
            for (;;) {
              const { done, value } = await dgramReader.read();
              if (done || closed) break;
              if (value && value.byteLength > 0) onDatagram(value);
            }
          } catch (_) {}
        })();
      }
      if (closed) return;
      onOpen(hasDgrams);
      try {
        for (;;) {
          const { done, value } = await streamReader.read();
          if (done || closed) break;
          if (value && value.byteLength > 0) onStreamChunk(value);
        }
      } catch (_) {}
      teardown(true);
    } catch (_) {
      teardown(true);
    }
  })();
  return {
    sendReliable(bytes) {
      if (closed || !streamWriter) return false;
      const copy = bytes.slice();
      streamWriter.write(copy).catch(() => teardown(true));
      return true;
    },
    sendDatagram(bytes) {
      if (closed || !dgramWriter) return false;
      const copy = bytes.slice();
      dgramWriter.write(copy).catch(() => {});
      return true;
    },
    close() {
      teardown(false);
    }
  };
}

export function nvWtSendReliable(handle, bytes) {
  return handle ? Boolean(handle.sendReliable(bytes)) : false;
}

export function nvWtSendDatagram(handle, bytes) {
  return handle ? Boolean(handle.sendDatagram(bytes)) : false;
}

export function nvWtClose(handle) {
  if (handle) handle.close();
}

export function nvStartPresenceLoop(intervalMs, onTick) {
  let stopped = false;
  const ivId = setInterval(() => {
    if (stopped) return;
    onTick();
  }, Math.max(16, intervalMs));
  return () => {
    if (stopped) return;
    stopped = true;
    clearInterval(ivId);
  };
}
"#)]
extern "C" {
    #[wasm_bindgen(js_name = nvSyncCapabilities)]
    fn nv_sync_capabilities() -> u32;

    #[wasm_bindgen(js_name = nvSyncWallNowMs)]
    fn nv_sync_wall_now_ms() -> f64;

    #[wasm_bindgen(js_name = nvSyncMonoNowMs)]
    fn nv_sync_mono_now_ms() -> f64;

    #[wasm_bindgen(js_name = nvClaimEarlyWs)]
    fn nv_claim_early_ws(url: &str, protocols: &Array) -> JsValue;

    #[wasm_bindgen(js_name = nvQueueMicrotask)]
    fn nv_queue_microtask(cb: &JsValue);

    #[wasm_bindgen(js_name = nvStartWebTransport)]
    fn nv_start_webtransport(
        url: &str,
        cert_hash: Option<&[u8]>,
        on_open: &JsValue,
        on_stream_chunk: &JsValue,
        on_datagram: &JsValue,
        on_close: &JsValue,
    ) -> JsValue;

    #[wasm_bindgen(js_name = nvWtSendReliable)]
    fn nv_wt_send_reliable(handle: &JsValue, bytes: &[u8]) -> bool;

    #[wasm_bindgen(js_name = nvWtSendDatagram)]
    fn nv_wt_send_datagram(handle: &JsValue, bytes: &[u8]) -> bool;

    #[wasm_bindgen(js_name = nvWtClose)]
    fn nv_wt_close(handle: &JsValue);

    #[wasm_bindgen(js_name = nvStartPresenceLoop)]
    fn nv_start_presence_loop(interval_ms: u32, on_tick: &JsValue) -> Function;
}

#[inline]
pub(crate) fn detect_wasm_capabilities() -> BrowserCapabilities {
    let bits = nv_sync_capabilities();
    let has_ws = (bits & 1) != 0;
    let has_wt = (bits & 2) != 0;
    BrowserCapabilities {
        has_websocket: has_ws,
        has_webtransport: has_wt,
        has_datagrams: has_wt,
    }
}

#[inline]
pub(crate) fn wall_now_ms() -> u64 {
    let raw = nv_sync_wall_now_ms();
    if raw.is_finite() && raw >= 0.0 {
        raw as u64
    } else {
        0
    }
}

#[inline]
pub(crate) fn mono_now_ms() -> u64 {
    let raw = nv_sync_mono_now_ms();
    if raw.is_finite() && raw >= 0.0 {
        raw as u64
    } else {
        0
    }
}

pub(crate) enum LiveBrowserTransport {
    Ws(WsHandle),
    Wt(WtHandle),
}

impl LiveBrowserTransport {
    pub(crate) fn send_reliable(&self, bytes: &[u8]) {
        match self {
            Self::Ws(ws) => {
                let _ = ws.socket.send_with_u8_array(bytes);
            }
            Self::Wt(wt) => {
                let _ = nv_wt_send_reliable(&wt.handle, bytes);
            }
        }
    }

    pub(crate) fn send_datagram(&self, bytes: &[u8]) {
        match self {
            Self::Ws(ws) => {
                let _ = ws.socket.send_with_u8_array(bytes);
            }
            Self::Wt(wt) => {
                if !nv_wt_send_datagram(&wt.handle, bytes) {
                    let _ = nv_wt_send_reliable(&wt.handle, bytes);
                }
            }
        }
    }

    pub(crate) fn close(&self) {
        match self {
            Self::Ws(ws) => ws.close_quiet(),
            Self::Wt(wt) => nv_wt_close(&wt.handle),
        }
    }
}

pub(crate) struct WsHandle {
    socket: WebSocket,
    alive: Rc<Cell<bool>>,
    _on_open: Closure<dyn FnMut(Event)>,
    _on_message: Closure<dyn FnMut(MessageEvent)>,
    _on_error: Closure<dyn FnMut(Event)>,
    _on_close: Closure<dyn FnMut(Event)>,
}

impl WsHandle {
    pub(crate) fn close_quiet(&self) {
        self.alive.set(false);
        self.socket.set_onopen(None);
        self.socket.set_onmessage(None);
        self.socket.set_onerror(None);
        self.socket.set_onclose(None);
        let _ = self.socket.close();
    }
}

impl Drop for WsHandle {
    fn drop(&mut self) {
        self.close_quiet();
    }
}

pub(crate) fn open_websocket(
    url: &str,
    protocols: &[String],
    on_open: impl FnMut() + 'static,
    on_binary: impl FnMut(Vec<u8>) + 'static,
    on_close: impl FnMut() + 'static,
) -> Result<WsHandle, WebSyncError> {
    let proto_arr = Array::new();
    for p in protocols {
        proto_arr.push(&JsValue::from_str(p));
    }
    let mut initial_queued: Vec<Vec<u8>> = Vec::new();
    let claimed_socket = {
        let raw = nv_claim_early_ws(url, &proto_arr);
        if raw.is_null() || raw.is_undefined() {
            None
        } else if let Ok(pair) = raw.dyn_into::<Array>() {
            let ws_opt = pair.get(0).dyn_into::<WebSocket>().ok();
            if let Ok(q) = pair.get(1).dyn_into::<Array>() {
                for i in 0..q.length() {
                    if let Ok(ab) = q.get(i).dyn_into::<ArrayBuffer>() {
                        initial_queued.push(Uint8Array::new(&ab).to_vec());
                    }
                }
            }
            ws_opt
        } else {
            None
        }
    };

    let socket = match claimed_socket {
        Some(ws) => ws,
        None => WebSocket::new_with_str_sequence(url, &proto_arr).map_err(|error| {
            let field = |key: &str| js_sys::Reflect::get(&error, &key.into()).ok()?.as_string();
            let name = field("name").unwrap_or_default();
            let message = field("message").or_else(|| error.as_string()).unwrap_or_default();
            WebSyncError::websocket(&name, &message)
        })?,
    };
    socket.set_binary_type(BinaryType::Arraybuffer);

    let alive = Rc::new(Cell::new(true));
    let opened = Rc::new(Cell::new(false));
    let closed_once = Rc::new(RefCell::new(false));
    let pending_msgs = Rc::new(RefCell::new(initial_queued));
    let on_open_shared = Rc::new(RefCell::new(on_open));
    let on_binary_shared = Rc::new(RefCell::new(on_binary));
    let on_close_shared = Rc::new(RefCell::new(on_close));

    let open_alive = Rc::clone(&alive);
    let open_flag = Rc::clone(&opened);
    let open_cb_ref = Rc::clone(&on_open_shared);
    let open_bin_ref = Rc::clone(&on_binary_shared);
    let open_pending = Rc::clone(&pending_msgs);
    let open_cb = Closure::wrap(Box::new(move |_ev: Event| {
        if !open_alive.get() || open_flag.replace(true) {
            return;
        }
        if let Ok(mut cb) = open_cb_ref.try_borrow_mut() {
            cb();
        }
        let drained: Vec<Vec<u8>> = open_pending.borrow_mut().drain(..).collect();
        for bytes in drained {
            if !open_alive.get() {
                break;
            }
            if let Ok(mut cb) = open_bin_ref.try_borrow_mut() {
                cb(bytes);
            }
        }
    }) as Box<dyn FnMut(Event)>);

    let msg_alive = Rc::clone(&alive);
    let msg_opened = Rc::clone(&opened);
    let msg_pending = Rc::clone(&pending_msgs);
    let msg_bin_ref = Rc::clone(&on_binary_shared);
    let msg_cb = Closure::wrap(Box::new(move |ev: MessageEvent| {
        if !msg_alive.get() {
            return;
        }
        if let Ok(ab) = ev.data().dyn_into::<ArrayBuffer>() {
            let bytes = Uint8Array::new(&ab).to_vec();
            if msg_opened.get() {
                if let Ok(mut cb) = msg_bin_ref.try_borrow_mut() {
                    cb(bytes);
                }
            } else {
                msg_pending.borrow_mut().push(bytes);
            }
        }
    }) as Box<dyn FnMut(MessageEvent)>);

    let err_flag = Rc::clone(&closed_once);
    let err_close = Rc::clone(&on_close_shared);
    let err_cb = Closure::wrap(Box::new(move |_ev: Event| {
        let mut fired = err_flag.borrow_mut();
        if !*fired {
            *fired = true;
            drop(fired);
            if let Ok(mut cb) = err_close.try_borrow_mut() {
                cb();
            }
        }
    }) as Box<dyn FnMut(Event)>);

    let close_flag = Rc::clone(&closed_once);
    let close_cb = Closure::wrap(Box::new(move |_ev: Event| {
        let mut fired = close_flag.borrow_mut();
        if !*fired {
            *fired = true;
            drop(fired);
            if let Ok(mut cb) = on_close_shared.try_borrow_mut() {
                cb();
            }
        }
    }) as Box<dyn FnMut(Event)>);

    socket.set_onopen(Some(open_cb.as_ref().unchecked_ref()));
    socket.set_onmessage(Some(msg_cb.as_ref().unchecked_ref()));
    socket.set_onerror(Some(err_cb.as_ref().unchecked_ref()));
    socket.set_onclose(Some(close_cb.as_ref().unchecked_ref()));

    // If the claimed early WebSocket is already OPEN, defer `on_open` + buffered message drain to
    // a microtask so callers finish storing `WsHandle` before `on_open` sends handshake frames.
    if socket.ready_state() == WebSocket::OPEN {
        let mt_alive = Rc::clone(&alive);
        let mt_opened = Rc::clone(&opened);
        let mt_open_cb = Rc::clone(&on_open_shared);
        let mt_bin_cb = Rc::clone(&on_binary_shared);
        let mt_pending = Rc::clone(&pending_msgs);
        let microtask = Closure::once_into_js(move || {
            if !mt_alive.get() || mt_opened.replace(true) {
                return;
            }
            if let Ok(mut cb) = mt_open_cb.try_borrow_mut() {
                cb();
            }
            let drained: Vec<Vec<u8>> = mt_pending.borrow_mut().drain(..).collect();
            for bytes in drained {
                if !mt_alive.get() {
                    break;
                }
                if let Ok(mut cb) = mt_bin_cb.try_borrow_mut() {
                    cb(bytes);
                }
            }
        });
        nv_queue_microtask(&microtask);
    }

    Ok(WsHandle {
        socket,
        alive,
        _on_open: open_cb,
        _on_message: msg_cb,
        _on_error: err_cb,
        _on_close: close_cb,
    })
}

pub(crate) struct WtHandle {
    handle: JsValue,
    _on_open: Closure<dyn FnMut(bool)>,
    _on_chunk: Closure<dyn FnMut(Uint8Array)>,
    _on_dgram: Closure<dyn FnMut(Uint8Array)>,
    _on_close: Closure<dyn FnMut()>,
}

impl Drop for WtHandle {
    fn drop(&mut self) {
        nv_wt_close(&self.handle);
    }
}

pub(crate) fn open_webtransport(
    url: &str,
    cert_hash: Option<&[u8; 32]>,
    mut on_open: impl FnMut(bool) + 'static,
    mut on_chunk: impl FnMut(Vec<u8>) + 'static,
    mut on_datagram: impl FnMut(Vec<u8>) + 'static,
    mut on_close: impl FnMut() + 'static,
) -> WtHandle {
    let open_cb = Closure::wrap(Box::new(move |has_dgrams: bool| {
        on_open(has_dgrams);
    }) as Box<dyn FnMut(bool)>);
    let chunk_cb = Closure::wrap(Box::new(move |arr: Uint8Array| {
        on_chunk(arr.to_vec());
    }) as Box<dyn FnMut(Uint8Array)>);
    let dgram_cb = Closure::wrap(Box::new(move |arr: Uint8Array| {
        on_datagram(arr.to_vec());
    }) as Box<dyn FnMut(Uint8Array)>);
    let close_cb = Closure::wrap(Box::new(move || {
        on_close();
    }) as Box<dyn FnMut()>);

    let hash_slice = cert_hash.map(|h| h.as_slice());
    let handle = nv_start_webtransport(
        url,
        hash_slice,
        open_cb.as_ref(),
        chunk_cb.as_ref(),
        dgram_cb.as_ref(),
        close_cb.as_ref(),
    );
    WtHandle {
        handle,
        _on_open: open_cb,
        _on_chunk: chunk_cb,
        _on_dgram: dgram_cb,
        _on_close: close_cb,
    }
}

/// RAII guard detaching `window` `pagehide` and `document` `visibilitychange` listeners on drop.
pub(crate) struct PageLifecycleGuard {
    window: Option<web_sys::Window>,
    document: Option<web_sys::Document>,
    on_pagehide: Closure<dyn FnMut(Event)>,
    on_vis: Closure<dyn FnMut(Event)>,
}

impl Drop for PageLifecycleGuard {
    fn drop(&mut self) {
        if let Some(ref win) = self.window {
            let _ = win.remove_event_listener_with_callback(
                "pagehide",
                self.on_pagehide.as_ref().unchecked_ref(),
            );
        }
        if let Some(ref doc) = self.document {
            let _ = doc.remove_event_listener_with_callback(
                "visibilitychange",
                self.on_vis.as_ref().unchecked_ref(),
            );
        }
    }
}

pub(crate) fn attach_page_lifecycle(
    mut on_pagehide: impl FnMut() + 'static,
    mut on_visibility: impl FnMut(bool) + 'static,
) -> PageLifecycleGuard {
    let window = web_sys::window();
    let document = window.as_ref().and_then(web_sys::Window::document);

    let ph_cb = Closure::wrap(Box::new(move |_ev: Event| {
        on_pagehide();
    }) as Box<dyn FnMut(Event)>);

    let doc_for_vis = document.clone();
    let vis_cb = Closure::wrap(Box::new(move |_ev: Event| {
        let hidden = doc_for_vis
            .as_ref()
            .is_some_and(|d| d.visibility_state() == VisibilityState::Hidden);
        on_visibility(hidden);
    }) as Box<dyn FnMut(Event)>);

    if let Some(ref win) = window {
        let _ = win.add_event_listener_with_callback("pagehide", ph_cb.as_ref().unchecked_ref());
    }
    if let Some(ref doc) = document {
        let _ = doc
            .add_event_listener_with_callback("visibilitychange", vis_cb.as_ref().unchecked_ref());
    }

    PageLifecycleGuard {
        window,
        document,
        on_pagehide: ph_cb,
        on_vis: vis_cb,
    }
}

/// RAII guard cancelling the `requestAnimationFrame` + `setInterval` presence flush timer on drop.
pub(crate) struct PresenceLoopGuard {
    stop_fn: Function,
    _on_tick: Closure<dyn FnMut()>,
}

impl Drop for PresenceLoopGuard {
    fn drop(&mut self) {
        let _ = self.stop_fn.call0(&JsValue::NULL);
    }
}

pub(crate) fn start_presence_loop(
    interval_ms: u32,
    mut on_tick: impl FnMut() + 'static,
) -> PresenceLoopGuard {
    let tick_cb = Closure::wrap(Box::new(move || {
        on_tick();
    }) as Box<dyn FnMut()>);
    let stop_fn = nv_start_presence_loop(interval_ms, tick_cb.as_ref());
    PresenceLoopGuard {
        stop_fn,
        _on_tick: tick_cb,
    }
}
