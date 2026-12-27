//! Browser cross-tab [`BrowserBroadcastChannel`] backed by native `globalThis.BroadcastChannel`
//! with an automatic `window.addEventListener("storage", ...)` fallback on `wasm32`, and backed
//! by [`nativeview_storage::BroadcastChannel`] on native targets.

#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;

#[cfg(not(target_arch = "wasm32"))]
use nativeview_storage::{
    BroadcastChannel as NativeBroadcastChannel, BroadcastSubscription as NativeSubscription,
    LocalBroadcastHub,
};
use nativeview_storage::{
    validate_broadcast_payload_len, validate_channel_name, BroadcastMessage, BroadcastPayload,
    StorageError,
};

/// Transport mode active on a [`BrowserBroadcastChannel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BroadcastTransport {
    /// Browser native `BroadcastChannel` (structured-clone binary/text delivery).
    NativeBroadcastChannel,
    /// Browser `window` `storage` event fallback over ephemeral `localStorage` envelopes.
    StorageEventFallback,
    /// Native intra-process [`nativeview_storage::LocalBroadcastHub`].
    LocalHub,
}

#[cfg(target_arch = "wasm32")]
mod wasm {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::sync::Arc;

    use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
    use base64::Engine as _;
    use js_sys::{Array, Uint8Array};
    use nativeview_storage::{BroadcastMessage, BroadcastPayload, StorageError};
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::prelude::*;
    use wasm_bindgen::JsCast;

    use super::BroadcastTransport;

    #[wasm_bindgen(inline_js = r#"
const nvBcEndpoints = new Map();
let nvBcNextLocalId = 1;
let nvBcActiveListeners = 0;
const STORAGE_KEY_PREFIX = "nv:bc:v1:";

// Per-realm random identity so two fresh tabs never collide on sender IDs and drop each other's
// cross-tab messages as self-echoes.
const nvBcRealmId = (() => {
  try {
    if (globalThis.crypto && typeof globalThis.crypto.getRandomValues === "function") {
      const buf = new Uint32Array(2);
      globalThis.crypto.getRandomValues(buf);
      return buf[0].toString(36) + "-" + buf[1].toString(36);
    }
  } catch {}
  return Date.now().toString(36) + "-" + Math.random().toString(36).slice(2);
})();

function nvNextSenderNum() {
  try {
    if (globalThis.crypto && typeof globalThis.crypto.getRandomValues === "function") {
      const buf = new Uint32Array(2);
      globalThis.crypto.getRandomValues(buf);
      // 52-bit non-zero safe integer for JS <-> Rust f64 roundtrip.
      return (((buf[0] & 0x000FFFFF) * 4294967296) + buf[1]) || 1;
    }
  } catch {}
  return Math.floor(Math.random() * 9007199254740990) + 1;
}

function nvBytesToBase64(u8) {
  let bin = "";
  const chunk = 0x8000;
  for (let i = 0; i < u8.length; i += chunk) {
    bin += String.fromCharCode.apply(null, u8.subarray(i, i + chunk));
  }
  return globalThis.btoa(bin);
}

function nvProbeLocalStorage() {
  try {
    if (typeof globalThis.window === "undefined" || typeof globalThis.window.addEventListener !== "function") {
      return null;
    }
    const ls = globalThis.window.localStorage;
    if (!ls || typeof ls.setItem !== "function" || typeof ls.removeItem !== "function") return null;
    void ls.length;
    return ls;
  } catch {
    return null;
  }
}

export function nvBcActiveCount() {
  return (nvBcEndpoints.size + nvBcActiveListeners) >>> 0;
}

export function nvBcOpen(name, forceStorageFallback) {
  const localId = nvBcNextLocalId++;
  const senderToken = `${nvBcRealmId}:${localId}`;
  const senderNum = nvNextSenderNum();
  const hasNative = !forceStorageFallback && typeof globalThis.BroadcastChannel === "function";
  if (hasNative) {
    try {
      const bc = new globalThis.BroadcastChannel(name);
      nvBcEndpoints.set(localId, {
        mode: "native",
        name,
        senderToken,
        senderNum,
        bc,
        listeners: new Map(),
      });
      return [true, localId, "native", senderNum];
    } catch {
      // Fall through to storage fallback when native constructor throws.
    }
  }
  const ls = nvProbeLocalStorage();
  if (!ls) {
    return [false, 0, "", "neither BroadcastChannel nor window.localStorage is available"];
  }
  nvBcEndpoints.set(localId, {
    mode: "storage",
    name,
    senderToken,
    senderNum,
    bc: null,
    listeners: new Map(),
  });
  return [true, localId, "storage", senderNum];
}

function nvClassifyPostError(err) {
  const name = (err && typeof err.name === "string") ? err.name : "";
  const msg = (err && typeof err.message === "string") ? err.message : String(err);
  if (name === "QuotaExceededError" || name === "NS_ERROR_DOM_QUOTA_REACHED") return [false, "quota", msg];
  if (name === "InvalidStateError" || name === "SecurityError") return [false, "unavailable", msg];
  return [false, "io", msg];
}

function nvFanoutSameDocFallback(senderLocalId, ep, isBytes, payloadData) {
  const targets = [];
  for (const [otherId, other] of nvBcEndpoints.entries()) {
    if (otherId !== senderLocalId && other.mode === "storage" && other.name === ep.name) {
      for (const entry of other.listeners.values()) targets.push(entry.cb);
    }
  }
  for (const cb of targets) {
    try { cb(ep.senderNum, isBytes, payloadData); } catch {}
  }
}

export function nvBcPostText(id, textPayload) {
  const ep = nvBcEndpoints.get(id);
  if (!ep) return [false, "unavailable", "broadcast channel is closed"];
  try {
    if (ep.mode === "native") {
      ep.bc.postMessage({ __nv: 1, r: ep.senderToken, s: ep.senderNum, b: false, d: textPayload });
      return [true, "", ""];
    }
    const ls = nvProbeLocalStorage();
    if (!ls) return [false, "unavailable", "window.localStorage is unavailable"];
    const key = STORAGE_KEY_PREFIX + ep.name;
    const envelope = JSON.stringify({
      __nv: 1,
      r: ep.senderToken,
      s: ep.senderNum,
      n: Date.now() + ":" + Math.random().toString(36).slice(2),
      b: false,
      d: textPayload,
    });
    ls.setItem(key, envelope);
    ls.removeItem(key);
    nvFanoutSameDocFallback(id, ep, false, textPayload);
    return [true, "", ""];
  } catch (err) {
    return nvClassifyPostError(err);
  }
}

export function nvBcPostBytes(id, bytesView) {
  const ep = nvBcEndpoints.get(id);
  if (!ep) return [false, "unavailable", "broadcast channel is closed"];
  try {
    if (ep.mode === "native") {
      // Exact-length standalone buffer: structured clone never clones the whole WASM linear memory ArrayBuffer.
      const exact = new Uint8Array(bytesView.byteLength);
      exact.set(bytesView);
      ep.bc.postMessage({ __nv: 1, r: ep.senderToken, s: ep.senderNum, b: true, d: exact });
      return [true, "", ""];
    }
    const ls = nvProbeLocalStorage();
    if (!ls) return [false, "unavailable", "window.localStorage is unavailable"];
    const b64 = nvBytesToBase64(bytesView);
    const key = STORAGE_KEY_PREFIX + ep.name;
    const envelope = JSON.stringify({
      __nv: 1,
      r: ep.senderToken,
      s: ep.senderNum,
      n: Date.now() + ":" + Math.random().toString(36).slice(2),
      b: true,
      d: b64,
    });
    ls.setItem(key, envelope);
    ls.removeItem(key);
    nvFanoutSameDocFallback(id, ep, true, b64);
    return [true, "", ""];
  } catch (err) {
    return nvClassifyPostError(err);
  }
}

export function nvBcSubscribe(id, subId, cb) {
  const ep = nvBcEndpoints.get(id);
  if (!ep) return [false, "unavailable", "broadcast channel is closed"];
  if (ep.mode === "native") {
    const handler = (ev) => {
      const data = ev ? ev.data : null;
      if (data && typeof data === "object" && data.__nv === 1) {
        if (data.r === ep.senderToken) return;
        cb(Number(data.s || 0), Boolean(data.b), data.d);
      } else if (typeof data === "string") {
        cb(0, false, data);
      } else if (data instanceof Uint8Array || data instanceof ArrayBuffer) {
        cb(0, true, data instanceof Uint8Array ? data : new Uint8Array(data));
      }
    };
    ep.bc.addEventListener("message", handler);
    ep.listeners.set(subId, { kind: "native", handler, cb });
    nvBcActiveListeners++;
    return [true, "", ""];
  }
  const key = STORAGE_KEY_PREFIX + ep.name;
  const handler = (ev) => {
    if (!ev || ev.key !== key || typeof ev.newValue !== "string" || !ev.newValue) return;
    try {
      const parsed = JSON.parse(ev.newValue);
      if (!parsed || parsed.__nv !== 1) return;
      if (parsed.r ? parsed.r === ep.senderToken : parsed.s === ep.senderNum) return;
      cb(Number(parsed.s || 0), Boolean(parsed.b), String(parsed.d ?? ""));
    } catch {
      // Ignore foreign or malformed storage events.
    }
  };
  globalThis.window.addEventListener("storage", handler);
  ep.listeners.set(subId, { kind: "storage", handler, cb });
  nvBcActiveListeners++;
  return [true, "", ""];
}

export function nvBcUnsubscribe(id, subId) {
  const ep = nvBcEndpoints.get(id);
  if (!ep) return;
  const entry = ep.listeners.get(subId);
  if (!entry) return;
  ep.listeners.delete(subId);
  if (nvBcActiveListeners > 0) nvBcActiveListeners--;
  if (entry.kind === "native" && ep.bc) {
    ep.bc.removeEventListener("message", entry.handler);
  } else if (entry.kind === "storage" && typeof globalThis.window !== "undefined") {
    globalThis.window.removeEventListener("storage", entry.handler);
  }
}

export function nvBcClose(id) {
  const ep = nvBcEndpoints.get(id);
  if (!ep) return;
  nvBcEndpoints.delete(id);
  for (const entry of ep.listeners.values()) {
    if (nvBcActiveListeners > 0) nvBcActiveListeners--;
    if (entry.kind === "native" && ep.bc) {
      ep.bc.removeEventListener("message", entry.handler);
    } else if (entry.kind === "storage" && typeof globalThis.window !== "undefined") {
      globalThis.window.removeEventListener("storage", entry.handler);
    }
  }
  ep.listeners.clear();
  if (ep.bc) {
    try { ep.bc.close(); } catch {}
  }
}
"#)]
    extern "C" {
        #[wasm_bindgen(js_name = nvBcActiveCount)]
        pub(super) fn nv_bc_active_count() -> u32;
        #[wasm_bindgen(js_name = nvBcOpen)]
        fn nv_bc_open(name: &str, force_storage_fallback: bool) -> Array;
        #[wasm_bindgen(js_name = nvBcPostText)]
        fn nv_bc_post_text(id: u32, text: &str) -> Array;
        #[wasm_bindgen(js_name = nvBcPostBytes)]
        fn nv_bc_post_bytes(id: u32, bytes: &[u8]) -> Array;
        #[wasm_bindgen(js_name = nvBcSubscribe)]
        fn nv_bc_subscribe(id: u32, sub_id: u32, cb: &JsValue) -> Array;
        #[wasm_bindgen(js_name = nvBcUnsubscribe)]
        fn nv_bc_unsubscribe(id: u32, sub_id: u32);
        #[wasm_bindgen(js_name = nvBcClose)]
        fn nv_bc_close(id: u32);
    }

    fn decode_err(arr: &Array) -> StorageError {
        let kind = arr.get(1).as_string().unwrap_or_default();
        let msg = arr.get(2).as_string().unwrap_or_else(|| "browser BroadcastChannel error".to_owned());
        match kind.as_str() {
            "quota" => StorageError::QuotaExceeded(msg),
            "unavailable" => StorageError::Unavailable(msg),
            _ => StorageError::Io(msg),
        }
    }

    type MessageClosure = Closure<dyn FnMut(f64, bool, JsValue)>;
    type ClosureList = Rc<RefCell<Vec<(u32, MessageClosure)>>>;

    pub(super) struct WasmChannel {
        id: u32,
        sender_num: u64,
        name: String,
        transport: BroadcastTransport,
        closed: Cell<bool>,
        next_sub: Cell<u32>,
        closures: ClosureList,
    }

    pub(super) struct WasmSubscription {
        channel_id: u32,
        sub_id: u32,
        active: Cell<bool>,
        closures: ClosureList,
    }

    impl WasmSubscription {
        pub(super) fn is_active(&self) -> bool { self.active.get() }
        pub(super) fn detach(&self) {
            if self.active.replace(false) {
                nv_bc_unsubscribe(self.channel_id, self.sub_id);
                // Extract closure out of RefCell borrow before dropping so a callback Drop
                // detaching another subscription never panics with recursive borrow.
                let removed = {
                    let mut guard = self.closures.borrow_mut();
                    guard
                        .iter()
                        .position(|(sid, _)| *sid == self.sub_id)
                        .map(|idx| guard.swap_remove(idx))
                };
                drop(removed);
            }
        }
    }

    impl Drop for WasmSubscription {
        fn drop(&mut self) { self.detach(); }
    }

    impl WasmChannel {
        pub(super) fn open(name: String, force_fallback: bool) -> Result<Self, StorageError> {
            let arr = nv_bc_open(&name, force_fallback);
            if !arr.get(0).as_bool().unwrap_or(false) {
                let msg = arr.get(3).as_string().unwrap_or_else(|| "BroadcastChannel unavailable".to_owned());
                return Err(StorageError::Unavailable(msg));
            }
            let id = arr.get(1).as_f64().unwrap_or(0.0) as u32;
            let mode = arr.get(2).as_string().unwrap_or_default();
            let sender_num = arr.get(3).as_f64().unwrap_or(0.0).max(0.0) as u64;
            let transport = if mode == "native" {
                BroadcastTransport::NativeBroadcastChannel
            } else {
                BroadcastTransport::StorageEventFallback
            };
            Ok(Self {
                id,
                sender_num,
                name,
                transport,
                closed: Cell::new(false),
                next_sub: Cell::new(1),
                closures: Rc::new(RefCell::new(Vec::new())),
            })
        }

        pub(super) fn name(&self) -> &str { &self.name }
        pub(super) fn endpoint_id(&self) -> u64 { self.sender_num }
        pub(super) fn transport(&self) -> BroadcastTransport { self.transport }
        pub(super) fn is_closed(&self) -> bool { self.closed.get() }

        pub(super) fn post_text(&self, text: &str) -> Result<(), StorageError> {
            if self.closed.get() {
                return Err(StorageError::Unavailable(format!("broadcast channel '{}' is closed", self.name)));
            }
            let arr = nv_bc_post_text(self.id, text);
            if arr.get(0).as_bool().unwrap_or(false) { Ok(()) } else { Err(decode_err(&arr)) }
        }

        pub(super) fn post_bytes(&self, bytes: &[u8]) -> Result<(), StorageError> {
            if self.closed.get() {
                return Err(StorageError::Unavailable(format!("broadcast channel '{}' is closed", self.name)));
            }
            let arr = nv_bc_post_bytes(self.id, bytes);
            if arr.get(0).as_bool().unwrap_or(false) { Ok(()) } else { Err(decode_err(&arr)) }
        }

        pub(super) fn subscribe(&self, on_message: impl Fn(BroadcastMessage) + 'static) -> Result<WasmSubscription, StorageError> {
            if self.closed.get() {
                return Err(StorageError::Unavailable(format!("broadcast channel '{}' is closed", self.name)));
            }
            let sub_id = self.next_sub.get();
            self.next_sub.set(sub_id.wrapping_add(1).max(1));
            let ch_name: Arc<str> = Arc::from(self.name.as_str());
            let is_storage = self.transport == BroadcastTransport::StorageEventFallback;
            let cb = Closure::<dyn FnMut(f64, bool, JsValue)>::new(move |sender: f64, is_bytes: bool, data: JsValue| {
                let payload = if is_bytes {
                    if is_storage {
                        let Some(b64) = data.as_string() else { return };
                        let Ok(bytes) = BASE64_STANDARD.decode(b64) else { return };
                        BroadcastPayload::Bytes(bytes)
                    } else if let Ok(u8a) = data.dyn_into::<Uint8Array>() {
                        BroadcastPayload::Bytes(u8a.to_vec())
                    } else {
                        return;
                    }
                } else {
                    let Some(s) = data.as_string() else { return };
                    BroadcastPayload::Text(s)
                };
                on_message(BroadcastMessage { channel: Arc::clone(&ch_name), sender_id: sender.max(0.0) as u64, payload });
            });
            let arr = nv_bc_subscribe(self.id, sub_id, cb.as_ref());
            if !arr.get(0).as_bool().unwrap_or(false) { return Err(decode_err(&arr)); }
            self.closures.borrow_mut().push((sub_id, cb));
            Ok(WasmSubscription { channel_id: self.id, sub_id, active: Cell::new(true), closures: Rc::clone(&self.closures) })
        }

        pub(super) fn close(&self) {
            if !self.closed.replace(true) {
                nv_bc_close(self.id);
                let removed = {
                    let mut guard = self.closures.borrow_mut();
                    core::mem::take(&mut *guard)
                };
                drop(removed);
            }
        }
    }

    impl Drop for WasmChannel {
        fn drop(&mut self) { self.close(); }
    }
}

/// RAII subscription handle for [`BrowserBroadcastChannel`].
#[must_use = "dropping BrowserBroadcastSubscription immediately unsubscribes"]
pub struct BrowserBroadcastSubscription {
    #[cfg(target_arch = "wasm32")]
    inner: wasm::WasmSubscription,
    #[cfg(not(target_arch = "wasm32"))]
    inner: NativeSubscription,
}

impl BrowserBroadcastSubscription {
    pub fn unsubscribe(self) {
        #[cfg(target_arch = "wasm32")]
        self.inner.detach();
        #[cfg(not(target_arch = "wasm32"))]
        self.inner.unsubscribe();
    }

    #[must_use]
    pub fn is_active(&self) -> bool { self.inner.is_active() }
}

/// Cross-tab browser `BroadcastChannel` with automatic `storage` event fallback on `wasm32`, and
/// intra-process [`nativeview_storage::BroadcastChannel`] on native targets.
pub struct BrowserBroadcastChannel {
    #[cfg(target_arch = "wasm32")]
    inner: wasm::WasmChannel,
    #[cfg(not(target_arch = "wasm32"))]
    inner: NativeBroadcastChannel,
}

impl BrowserBroadcastChannel {
    pub fn open(name: impl Into<String>) -> Result<Self, StorageError> {
        let name = name.into();
        validate_channel_name(&name)?;
        #[cfg(target_arch = "wasm32")]
        { Ok(Self { inner: wasm::WasmChannel::open(name, false)? }) }
        #[cfg(not(target_arch = "wasm32"))]
        { Ok(Self { inner: NativeBroadcastChannel::open(name)? }) }
    }

    pub fn open_with_storage_fallback(name: impl Into<String>) -> Result<Self, StorageError> {
        let name = name.into();
        validate_channel_name(&name)?;
        #[cfg(target_arch = "wasm32")]
        { Ok(Self { inner: wasm::WasmChannel::open(name, true)? }) }
        #[cfg(not(target_arch = "wasm32"))]
        { Ok(Self { inner: NativeBroadcastChannel::open(name)? }) }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn open_in(hub: Arc<LocalBroadcastHub>, name: impl Into<String>) -> Result<Self, StorageError> {
        Ok(Self { inner: NativeBroadcastChannel::open_in(hub, name)? })
    }

    #[must_use]
    pub fn active_browser_resources() -> usize {
        #[cfg(target_arch = "wasm32")] { wasm::nv_bc_active_count() as usize }
        #[cfg(not(target_arch = "wasm32"))] { 0 }
    }

    #[must_use]
    pub fn name(&self) -> &str { self.inner.name() }
    #[must_use]
    pub fn endpoint_id(&self) -> u64 { self.inner.endpoint_id() }
    #[must_use]
    pub fn is_closed(&self) -> bool { self.inner.is_closed() }

    #[must_use]
    pub fn transport(&self) -> BroadcastTransport {
        #[cfg(target_arch = "wasm32")] { self.inner.transport() }
        #[cfg(not(target_arch = "wasm32"))] { BroadcastTransport::LocalHub }
    }

    /// Posts a UTF-8 text payload with zero extra copies across the WASM boundary.
    pub fn post_text(&self, text: &str) -> Result<(), StorageError> {
        validate_broadcast_payload_len(text.len())?;
        self.inner.post_text(text)
    }

    /// Posts a raw binary payload with zero extra copies across the WASM boundary.
    pub fn post_bytes(&self, bytes: &[u8]) -> Result<(), StorageError> {
        validate_broadcast_payload_len(bytes.len())?;
        self.inner.post_bytes(bytes)
    }

    pub fn post(&self, payload: BroadcastPayload) -> Result<(), StorageError> {
        validate_broadcast_payload_len(payload.byte_len())?;
        #[cfg(target_arch = "wasm32")]
        match payload {
            BroadcastPayload::Text(s) => self.inner.post_text(&s),
            BroadcastPayload::Bytes(b) => self.inner.post_bytes(&b),
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.inner.post(payload)
    }

    #[cfg(target_arch = "wasm32")]
    pub fn subscribe(&self, on_message: impl Fn(BroadcastMessage) + 'static) -> Result<BrowserBroadcastSubscription, StorageError> {
        Ok(BrowserBroadcastSubscription { inner: self.inner.subscribe(on_message)? })
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn subscribe(&self, on_message: impl Fn(BroadcastMessage) + Send + Sync + 'static) -> Result<BrowserBroadcastSubscription, StorageError> {
        Ok(BrowserBroadcastSubscription { inner: self.inner.subscribe(on_message)? })
    }

    pub fn close(&self) { self.inner.close(); }
}
