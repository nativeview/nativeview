//! `wasm32` browser transport bindings: `web_sys::WebSocket` binary `ArrayBuffer` transport,
//! HTTP/3 `WebTransport` feature detection + bidi stream / RFC 9221 datagram bridge, `window` /
//! `document` `pagehide` & `visibilitychange` RAII listeners, and `requestAnimationFrame` /
//! `setInterval` presence tick scheduling.

use core::cell::RefCell;
use std::rc::Rc;

use js_sys::{ArrayBuffer, Function, Uint8Array};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{BinaryType, Event, MessageEvent, VisibilityState, WebSocket};

use crate::config::{BrowserCapabilities, WebSyncError};

#[wasm_bindgen(inline_js = r#"
export function nveSyncCapabilities() {
  const hasWs = typeof globalThis.WebSocket === "function";
  const hasWt = typeof globalThis.WebTransport === "function";
  return (hasWs ? 1 : 0) | (hasWt ? 2 : 0);
}

export function nveSyncWallNowMs() {
  return Date.now();
}

export function nveSyncMonoNowMs() {
  return (globalThis.performance && typeof globalThis.performance.now === "function")
    ? globalThis.performance.now()
    : Date.now();
}

export function nveStartWebTransport(url, certHash, onOpen, onStreamChunk, onDatagram, onClose) {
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
      const opts = {};
      if (certHash && certHash.byteLength === 32) {
        opts.serverCertificateHashes = [{ algorithm: "sha-256", value: certHash.slice().buffer }];
      }
      wt = new globalThis.WebTransport(url, opts);
      await wt.ready;
      if (closed) { try { wt.close(); } catch (_) {} return; }
      const bidi = await wt.createBidirectionalStream();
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

export function nveWtSendReliable(handle, bytes) {
  return handle ? Boolean(handle.sendReliable(bytes)) : false;
}

export function nveWtSendDatagram(handle, bytes) {
  return handle ? Boolean(handle.sendDatagram(bytes)) : false;
}

export function nveWtClose(handle) {
  if (handle) handle.close();
}

export function nveStartPresenceLoop(intervalMs, onTick) {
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
    #[wasm_bindgen(js_name = nveSyncCapabilities)]
    fn nve_sync_capabilities() -> u32;

    #[wasm_bindgen(js_name = nveSyncWallNowMs)]
    fn nve_sync_wall_now_ms() -> f64;

    #[wasm_bindgen(js_name = nveSyncMonoNowMs)]
    fn nve_sync_mono_now_ms() -> f64;

    #[wasm_bindgen(js_name = nveStartWebTransport)]
    fn nve_start_webtransport(
        url: &str,
        cert_hash: Option<&[u8]>,
        on_open: &JsValue,
        on_stream_chunk: &JsValue,
        on_datagram: &JsValue,
        on_close: &JsValue,
    ) -> JsValue;

    #[wasm_bindgen(js_name = nveWtSendReliable)]
    fn nve_wt_send_reliable(handle: &JsValue, bytes: &[u8]) -> bool;

    #[wasm_bindgen(js_name = nveWtSendDatagram)]
    fn nve_wt_send_datagram(handle: &JsValue, bytes: &[u8]) -> bool;

    #[wasm_bindgen(js_name = nveWtClose)]
    fn nve_wt_close(handle: &JsValue);

    #[wasm_bindgen(js_name = nveStartPresenceLoop)]
    fn nve_start_presence_loop(interval_ms: u32, on_tick: &JsValue) -> Function;
}

#[inline]
pub(crate) fn detect_wasm_capabilities() -> BrowserCapabilities {
    let bits = nve_sync_capabilities();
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
    let raw = nve_sync_wall_now_ms();
    if raw.is_finite() && raw >= 0.0 {
        raw as u64
    } else {
        0
    }
}

#[inline]
pub(crate) fn mono_now_ms() -> u64 {
    let raw = nve_sync_mono_now_ms();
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
                let _ = nve_wt_send_reliable(&wt.handle, bytes);
            }
        }
    }

    pub(crate) fn send_datagram(&self, bytes: &[u8]) {
        match self {
            Self::Ws(ws) => {
                let _ = ws.socket.send_with_u8_array(bytes);
            }
            Self::Wt(wt) => {
                if !nve_wt_send_datagram(&wt.handle, bytes) {
                    let _ = nve_wt_send_reliable(&wt.handle, bytes);
                }
            }
        }
    }

    pub(crate) fn close(&self) {
        match self {
            Self::Ws(ws) => ws.close_quiet(),
            Self::Wt(wt) => nve_wt_close(&wt.handle),
        }
    }
}

pub(crate) struct WsHandle {
    socket: WebSocket,
    _on_open: Closure<dyn FnMut(Event)>,
    _on_message: Closure<dyn FnMut(MessageEvent)>,
    _on_error: Closure<dyn FnMut(Event)>,
    _on_close: Closure<dyn FnMut(Event)>,
}

impl WsHandle {
    pub(crate) fn close_quiet(&self) {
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
    mut on_open: impl FnMut() + 'static,
    mut on_binary: impl FnMut(Vec<u8>) + 'static,
    on_close: impl FnMut() + 'static,
) -> Result<WsHandle, WebSyncError> {
    let socket = WebSocket::new(url)
        .map_err(|e| WebSyncError::Transport(format!("WebSocket::new failed: {e:?}")))?;
    socket.set_binary_type(BinaryType::Arraybuffer);

    let closed_once = Rc::new(RefCell::new(false));
    let on_close_shared = Rc::new(RefCell::new(on_close));

    let open_cb = Closure::wrap(Box::new(move |_ev: Event| {
        on_open();
    }) as Box<dyn FnMut(Event)>);

    let msg_cb = Closure::wrap(Box::new(move |ev: MessageEvent| {
        if let Ok(ab) = ev.data().dyn_into::<ArrayBuffer>() {
            let arr = Uint8Array::new(&ab);
            on_binary(arr.to_vec());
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

    Ok(WsHandle {
        socket,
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
        nve_wt_close(&self.handle);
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
    let handle = nve_start_webtransport(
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
    let stop_fn = nve_start_presence_loop(interval_ms, tick_cb.as_ref());
    PresenceLoopGuard {
        stop_fn,
        _on_tick: tick_cb,
    }
}
