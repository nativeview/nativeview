//! Minimal-WASM browser `BroadcastChannel` [`QuerySyncTransport`] without `web-sys`.
//!
//! Sends and receives binary `Uint8Array` / `ArrayBuffer` `NVQB` frames, rejects oversized frames
//! on the JS side before copying into WASM linear memory, attaches non-clobbering `"message"`
//! listeners via `addEventListener`/`removeEventListener`, and closes the channel automatically
//! when the last handle drops.

use core::cell::Cell;
use core::sync::atomic::{AtomicU64, Ordering};
use std::rc::Rc;

use js_sys::{Function, Uint8Array};
use nativeview_query::sync::{
    QuerySyncHandle, QuerySyncTransport, SyncError, SyncMessageCallback, SyncSubscription,
    MAX_SYNC_PACKET_BYTES,
};
use nativeview_query::QueryClient;
use nativeview_rpc::Transport;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;

#[wasm_bindgen(inline_js = r#"
export function nvBcOpen(name) {
  if (typeof globalThis.BroadcastChannel !== "function") {
    throw new Error("BroadcastChannel unavailable");
  }
  return new globalThis.BroadcastChannel(name);
}
export function nvBcName(ch) {
  return String(ch.name || "");
}
export function nvBcPost(ch, bytes) {
  ch.postMessage(bytes.slice());
}
export function nvBcClose(ch) {
  try { ch.close(); } catch (_) {}
}
export function nvBcSubscribe(ch, maxBytes, onBytes) {
  const listener = (ev) => {
    const d = ev && ev.data;
    if (d instanceof Uint8Array) {
      if (d.byteLength <= maxBytes) onBytes(d);
    } else if (d instanceof ArrayBuffer) {
      if (d.byteLength <= maxBytes) onBytes(new Uint8Array(d));
    }
  };
  ch.addEventListener("message", listener);
  return () => {
    try { ch.removeEventListener("message", listener); } catch (_) {}
  };
}
"#)]
extern "C" {
    #[wasm_bindgen(catch, js_name = nvBcOpen)]
    fn nv_bc_open(name: &str) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(js_name = nvBcName)]
    fn nv_bc_name(ch: &JsValue) -> String;

    #[wasm_bindgen(catch, js_name = nvBcPost)]
    fn nv_bc_post(ch: &JsValue, bytes: &[u8]) -> Result<(), JsValue>;

    #[wasm_bindgen(js_name = nvBcClose)]
    fn nv_bc_close(ch: &JsValue);

    #[wasm_bindgen(js_name = nvBcSubscribe)]
    fn nv_bc_subscribe(ch: &JsValue, max_bytes: f64, on_bytes: &JsValue) -> Function;
}

struct ChannelGuard {
    channel: JsValue,
    closed: Cell<bool>,
}

impl ChannelGuard {
    fn close(&self) {
        if !self.closed.replace(true) {
            nv_bc_close(&self.channel);
        }
    }
}

impl Drop for ChannelGuard {
    fn drop(&mut self) {
        self.close();
    }
}

/// Browser `BroadcastChannel` transport for binary multi-tab [`QueryClient`] synchronization.
///
/// Each tab opens its own [`WebBroadcastTransport`] with the same `channel_name`. Multiple
/// subscriptions on the same `Rc<WebBroadcastTransport>` coexist via `addEventListener("message")`
/// and detach independently on `Drop`; the underlying `BroadcastChannel` closes automatically when
/// the transport and all its subscriptions are dropped (or immediately via [`Self::close`]).
pub struct WebBroadcastTransport {
    guard: Rc<ChannelGuard>,
}

impl WebBroadcastTransport {
    /// Opens a browser `BroadcastChannel` named `channel_name`.
    pub fn new(channel_name: &str) -> Result<Self, SyncError> {
        let channel = nv_bc_open(channel_name)
            .map_err(|err| SyncError::Transport(format!("BroadcastChannel::new failed: {err:?}")))?;
        Ok(Self {
            guard: Rc::new(ChannelGuard {
                channel,
                closed: Cell::new(false),
            }),
        })
    }

    /// Returns the name of the underlying `BroadcastChannel`.
    pub fn channel_name(&self) -> String {
        nv_bc_name(&self.guard.channel)
    }

    /// Explicitly closes the underlying `BroadcastChannel` (idempotent).
    pub fn close(&self) {
        self.guard.close();
    }
}

impl QuerySyncTransport for WebBroadcastTransport {
    fn post(&self, packet: &[u8]) {
        if self.guard.closed.get() || packet.is_empty() || packet.len() > MAX_SYNC_PACKET_BYTES {
            return;
        }
        let _ = nv_bc_post(&self.guard.channel, packet);
    }

    fn subscribe(&self, on_message: SyncMessageCallback) -> SyncSubscription {
        let closure = Closure::<dyn Fn(Uint8Array)>::new(move |arr: Uint8Array| {
            let bytes = arr.to_vec();
            on_message(&bytes);
        });
        let detach = nv_bc_subscribe(
            &self.guard.channel,
            MAX_SYNC_PACKET_BYTES as f64,
            closure.as_ref(),
        );
        let guard = Rc::clone(&self.guard);
        SyncSubscription::new(move || {
            let _ = detach.call0(&JsValue::NULL);
            drop(closure);
            drop(guard);
        })
    }
}

static BROWSER_SENDER_SEQ: AtomicU64 = AtomicU64::new(1);

/// Generates a non-zero cross-tab `sender_id` mixing `Math.random()`, `Date.now()`, and an
/// in-tab monotonic counter so independent browser tabs never collide.
pub fn random_browser_sender_id() -> u64 {
    let seq = BROWSER_SENDER_SEQ.fetch_add(1, Ordering::Relaxed);
    let r1 = js_sys::Math::random().to_bits();
    let r2 = js_sys::Math::random().to_bits();
    let now = js_sys::Date::now().to_bits();
    let mixed = r1
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ r2.rotate_left(23)
        ^ now.rotate_left(41)
        ^ seq.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    if mixed == 0 { 1 } else { mixed }
}

/// Attaches a [`WebBroadcastTransport`] to `client` using a browser-randomized cross-tab
/// `sender_id`, returning an RAII [`QuerySyncHandle`].
pub fn attach_browser_sync<T, C>(
    client: &QueryClient<T, C>,
    transport: Rc<WebBroadcastTransport>,
) -> QuerySyncHandle<T, C>
where
    T: Transport,
    C: Clone + 'static,
{
    client.attach_sync_with_sender_id(transport, random_browser_sender_id())
}
