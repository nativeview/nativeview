//! Real browser `BroadcastChannel` [`QuerySyncTransport`] for `wasm32-unknown-unknown`.
//!
//! Sends and receives pure binary `Uint8Array` frames (zero JSON / zero stringification) and
//! detaches `onmessage`, drops the JS [`Closure`], and calls `channel.close()` cleanly on `Drop`.

use core::cell::Cell;
use std::rc::Rc;

use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;

use super::{QuerySyncTransport, SyncError, SyncMessageCallback, SyncSubscription};

/// Browser [`web_sys::BroadcastChannel`] transport for zero-JSON multi-tab query cache sync.
///
/// Each tab creates its own [`WebBroadcastTransport`] with the same `channel_name`. Dropping the
/// [`SyncSubscription`] returned by [`QuerySyncTransport::subscribe`] detaches `onmessage`, frees
/// the JS closure (zero leaks), and closes the underlying `BroadcastChannel`.
pub struct WebBroadcastTransport {
    channel: web_sys::BroadcastChannel,
    closed: Rc<Cell<bool>>,
}

impl WebBroadcastTransport {
    /// Opens a browser `BroadcastChannel` named `channel_name`.
    pub fn new(channel_name: &str) -> Result<Self, SyncError> {
        let channel = web_sys::BroadcastChannel::new(channel_name)
            .map_err(|err| SyncError::Transport(format!("BroadcastChannel::new failed: {err:?}")))?;
        Ok(Self {
            channel,
            closed: Rc::new(Cell::new(false)),
        })
    }

    /// Returns the name of the underlying `BroadcastChannel`.
    pub fn channel_name(&self) -> String {
        self.channel.name()
    }

    /// Explicitly closes the underlying `BroadcastChannel` (idempotent).
    pub fn close(&self) {
        if !self.closed.replace(true) {
            self.channel.set_onmessage(None);
            self.channel.close();
        }
    }
}

impl Drop for WebBroadcastTransport {
    fn drop(&mut self) {
        self.close();
    }
}

impl QuerySyncTransport for WebBroadcastTransport {
    fn post(&self, packet: &[u8]) {
        if self.closed.get() || packet.is_empty() {
            return;
        }
        let array = js_sys::Uint8Array::from(packet);
        let _ = self.channel.post_message(&array);
    }

    fn subscribe(&self, on_message: SyncMessageCallback) -> SyncSubscription {
        let on_message = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(
            move |ev: web_sys::MessageEvent| {
                let data = ev.data();
                if let Some(arr) = data.dyn_ref::<js_sys::Uint8Array>() {
                    let bytes = arr.to_vec();
                    on_message(&bytes);
                } else if let Some(buf) = data.dyn_ref::<js_sys::ArrayBuffer>() {
                    let bytes = js_sys::Uint8Array::new(buf).to_vec();
                    on_message(&bytes);
                }
            },
        );
        self.channel
            .set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        let channel = self.channel.clone();
        let closed = Rc::clone(&self.closed);
        SyncSubscription::new(move || {
            channel.set_onmessage(None);
            if !closed.replace(true) {
                channel.close();
            }
            drop(on_message);
        })
    }
}
