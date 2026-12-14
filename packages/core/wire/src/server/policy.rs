//! Server-side 1-slot coalesced presence mailbox ([`LatestBytesSlot`]) and pluggable WebSocket
//! HTTP Upgrade policy ([`WsUpgradePolicy`]) for CSWSH & cookie/Bearer upgrade authentication.

use std::any::Any;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use nativeview_wire_core::{
    extract_cookie_value_from_headers, parse_ws_subprotocol_values, NvWireRejectReason,
    NV_WS_SUBPROTOCOL,
};
use tokio::sync::Notify;
use tokio_tungstenite::tungstenite::handshake::server::{
    Callback, ErrorResponse, Request as WsRequest, Response as WsResponse,
};

use super::state::SharedServerState;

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

#[inline]
pub(crate) fn clamp_reject_status(status: u16) -> ws_http::StatusCode {
    if (400..600).contains(&status) {
        ws_http::StatusCode::from_u16(status).unwrap_or(ws_http::StatusCode::FORBIDDEN)
    } else {
        ws_http::StatusCode::FORBIDDEN
    }
}

pub(crate) struct CapturedUpgrade {
    pub(crate) uri: String,
    pub(crate) headers: ws_http::HeaderMap,
    pub(crate) sync_ctx: Option<Arc<dyn Any + Send + Sync>>,
    pub(crate) verified_credential: Option<String>,
}

pub(crate) struct WsUpgradeCallback {
    pub(crate) policy: Option<Arc<dyn WsUpgradePolicy>>,
    pub(crate) state: Arc<SharedServerState>,
    pub(crate) captured: Arc<Mutex<Option<CapturedUpgrade>>>,
}

impl WsUpgradeCallback {
    fn reject(&self, status: u16, reason: impl Into<String>) -> ErrorResponse {
        self.state
            .rejected_handshakes
            .fetch_add(1, Ordering::Relaxed);
        let mut err = ErrorResponse::new(Some(reason.into()));
        *err.status_mut() = clamp_reject_status(status);
        err
    }
}

impl Callback for WsUpgradeCallback {
    fn on_request(
        self,
        request: &WsRequest,
        mut response: WsResponse,
    ) -> Result<WsResponse, ErrorResponse> {
        let mut proto_headers = Vec::new();
        for val in request
            .headers()
            .get_all(ws_http::header::SEC_WEBSOCKET_PROTOCOL)
        {
            let Ok(s) = val.to_str() else {
                return Err(self.reject(401, "invalid Sec-WebSocket-Protocol header"));
            };
            proto_headers.push(s);
        }
        let subproto = parse_ws_subprotocol_values(proto_headers)
            .map_err(|_| self.reject(401, "invalid Sec-WebSocket-Protocol token"))?;

        // Echo ONLY `nv.v2` in 101 Switching Protocols — NEVER echo `nv.auth.<ticket>`.
        if subproto.has_nv_v2 {
            response.headers_mut().insert(
                ws_http::header::SEC_WEBSOCKET_PROTOCOL,
                ws_http::HeaderValue::from_static(NV_WS_SUBPROTOCOL),
            );
        }

        let cookie_cred = if let Some(cookie_name) = self.state.auth_cookie_name.as_deref() {
            let mut cookie_vals = Vec::new();
            for val in request.headers().get_all(ws_http::header::COOKIE) {
                if let Ok(s) = val.to_str() {
                    cookie_vals.push(s);
                }
            }
            if cookie_vals.is_empty() {
                None
            } else {
                extract_cookie_value_from_headers(cookie_vals, cookie_name)
            }
        } else {
            None
        };

        let upgrade_cred = cookie_cred.or(subproto.auth_ticket);
        let verified_credential = if let Some(cred) = upgrade_cred {
            if self.state.has_token_auth() {
                if !self.state.verify_token(cred) {
                    return Err(self.reject(401, "unauthorized websocket upgrade credential"));
                }
                Some(cred.to_owned())
            } else {
                None
            }
        } else {
            None
        };

        let uri = request.uri().to_string();
        if let Some(policy) = &self.policy {
            match policy.check_upgrade(&uri, request.headers()) {
                WsUpgradeDecision::Accept(sync_ctx) => {
                    *self.captured.lock().unwrap_or_else(|e| e.into_inner()) =
                        Some(CapturedUpgrade {
                            uri,
                            headers: request.headers().clone(),
                            sync_ctx,
                            verified_credential,
                        });
                    Ok(response)
                }
                WsUpgradeDecision::Reject { status, reason } => Err(self.reject(status, reason)),
            }
        } else {
            *self.captured.lock().unwrap_or_else(|e| e.into_inner()) = Some(CapturedUpgrade {
                uri,
                headers: ws_http::HeaderMap::new(),
                sync_ctx: None,
                verified_credential,
            });
            Ok(response)
        }
    }
}
