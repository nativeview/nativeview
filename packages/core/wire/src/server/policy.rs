//! Server-side 1-slot coalesced presence mailbox ([`LatestBytesSlot`]) and pluggable WebSocket
//! HTTP Upgrade policy ([`WsUpgradePolicy`]) for CSWSH & cookie/Bearer upgrade authentication.

use std::any::Any;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use nativeview_wire_core::NvWireRejectReason;
use tokio::sync::Notify;

/// Re-exported `http` types used by WebSocket HTTP Upgrade callbacks (`tokio-tungstenite`).
pub use tokio_tungstenite::tungstenite::http as ws_http;

/// Overwrite-latest 1-slot mailbox for unreliable presence frames on WebSocket (`wss://`/`ws://`)
/// fallback peers.
///
/// Guarantees O(1) bounded memory per slow WebSocket peer: 30 Hz presence ticks overwrite any
/// unread previous tick instead of queuing stale frames or blocking reliable state sync frames.
#[derive(Default)]
pub struct LatestBytesSlot {
    slot: Mutex<Option<Bytes>>,
    notify: Notify,
}

impl LatestBytesSlot {
    /// Creates an empty 1-slot presence mailbox.
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Stores `bytes` as the latest payload, returning `true` if a previous unread payload was
    /// overwritten (coalesced).
    pub fn set(&self, bytes: Bytes) -> bool {
        let replaced = {
            let mut guard = self.slot.lock().unwrap_or_else(|e| e.into_inner());
            guard.replace(bytes).is_some()
        };
        self.notify.notify_one();
        replaced
    }

    /// Removes and returns the currently stored payload, if any.
    #[inline]
    pub fn take(&self) -> Option<Bytes> {
        self.slot.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    /// Cancellation-safe wait returning the next stored payload as soon as one is available.
    pub async fn wait_take(&self) -> Bytes {
        loop {
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if let Some(bytes) = self.take() {
                return bytes;
            }
            notified.await;
        }
    }
}

/// Decision returned by [`WsUpgradePolicy::check_upgrade`] inside `accept_hdr_async`.
pub enum WsUpgradeDecision {
    /// Admit the HTTP WebSocket Upgrade (`101 Switching Protocols`) with optional opaque context
    /// forwarded to [`WsUpgradePolicy::verify_async`] and [`crate::NvWireServerEvent::PeerConnected`].
    Accept(Option<Arc<dyn Any + Send + Sync>>),
    /// Reject the HTTP Upgrade BEFORE `101 Switching Protocols` (e.g. `403 Forbidden` CSWSH or
    /// `401 Unauthorized`).
    Reject {
        /// HTTP status code returned to the client (e.g. `401` or `403`).
        status: u16,
        /// Human-readable rejection reason text.
        reason: String,
    },
}

/// Boxed async verification future returned by [`WsUpgradePolicy::verify_async`].
pub type WsUpgradeVerifyFuture<'a> = Pin<
    Box<
        dyn Future<
                Output = Result<Option<Arc<dyn Any + Send + Sync>>, (NvWireRejectReason, String)>,
            > + Send
            + 'a,
    >,
>;

/// Pluggable WebSocket HTTP Upgrade security policy (e.g. `nativeview_server::CsrfPolicy` +
/// `AuthResolver`) enforced via `tokio_tungstenite::accept_hdr_async` to prevent CSWSH.
pub trait WsUpgradePolicy: Send + Sync + 'static {
    /// Synchronous check invoked during the HTTP Upgrade handshake before sending `101`.
    fn check_upgrade(&self, uri: &str, headers: &ws_http::HeaderMap) -> WsUpgradeDecision;

    /// Optional async verification step invoked after `101` and before `HelloAck` (for async
    /// `AuthResolver`s where synchronous resolution was unavailable).
    fn verify_async<'a>(
        &'a self,
        _uri: &'a str,
        _headers: &'a ws_http::HeaderMap,
        sync_ctx: Option<Arc<dyn Any + Send + Sync>>,
    ) -> WsUpgradeVerifyFuture<'a> {
        Box::pin(async move { Ok(sync_ctx) })
    }
}
