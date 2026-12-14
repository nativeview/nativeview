//! Server-side 1-slot coalesced presence mailbox ([`LatestBytesSlot`]) and pluggable WebSocket
//! HTTP Upgrade policy ([`WsUpgradePolicy`]) for CSWSH & cookie/Bearer upgrade authentication.

use std::any::Any;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use nativeview_wire_core::{
    extract_cookie_value_checked, parse_ws_subprotocol_values, CookieAuthError, NvWireRejectReason,
    NV_WS_SUBPROTOCOL,
};
use tokio::sync::Notify;
use tokio_tungstenite::tungstenite::handshake::server::{
    Callback, ErrorResponse, Request as WsRequest, Response as WsResponse,
};

use crate::auth::verify_bearer_token;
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

fn split_host_port(authority: &str) -> Option<(&str, Option<u16>)> {
    let s = authority.trim();
    if s.is_empty()
        || s.contains(['/', '?', '#', '@'])
        || s.bytes().any(|b| b.is_ascii_whitespace())
    {
        return None;
    }
    if let Some(rest) = s.strip_prefix('[') {
        let close = rest.find(']')?;
        let host = &s[..close + 2];
        let tail = &rest[close + 1..];
        if tail.is_empty() {
            Some((host, None))
        } else {
            let port = tail.strip_prefix(':')?.parse::<u16>().ok()?;
            (port != 0).then_some((host, Some(port)))
        }
    } else if let Some((host, port_str)) = s.rsplit_once(':') {
        if host.is_empty() || host.contains(':') {
            return None;
        }
        let port = port_str.parse::<u16>().ok()?;
        (port != 0).then_some((host, Some(port)))
    } else {
        Some((s, None))
    }
}

fn parse_http_origin(origin: &str) -> Option<(&str, Option<u16>, u16)> {
    let s = origin.trim();
    let (rest, default_port) = if s.len() > 8 && s[..8].eq_ignore_ascii_case("https://") {
        (&s[8..], 443)
    } else if s.len() > 7 && s[..7].eq_ignore_ascii_case("http://") {
        (&s[7..], 80)
    } else {
        return None;
    };
    let (host, port) = split_host_port(rest)?;
    Some((host, port, default_port))
}

#[inline]
fn authority_matches_origin(
    target: &str,
    origin_host: &str,
    origin_port: Option<u16>,
    default_port: u16,
) -> bool {
    let Some((target_host, target_port)) = split_host_port(target) else {
        return false;
    };
    origin_host.eq_ignore_ascii_case(target_host)
        && origin_port.unwrap_or(default_port) == target_port.unwrap_or(default_port)
}

/// Default same-origin CSWSH defense enforced for cookie-authenticated WS and WebTransport
/// upgrades whenever no custom [`WsUpgradePolicy`] is installed.
pub(crate) fn check_default_cswsh(
    headers: &ws_http::HeaderMap,
    request_authority: Option<&str>,
) -> Result<(), (u16, &'static str)> {
    let mut sfs_iter = headers.get_all("sec-fetch-site").iter();
    if let Some(first) = sfs_iter.next() {
        if sfs_iter.next().is_some() {
            return Err((403, "duplicate Sec-Fetch-Site header"));
        }
        let Ok(site) = first.to_str() else {
            return Err((403, "invalid Sec-Fetch-Site header"));
        };
        if !matches!(site.trim(), "same-origin" | "none") {
            return Err((403, "cross-site cookie upgrade rejected"));
        }
    }

    let mut origin_iter = headers.get_all(ws_http::header::ORIGIN).iter();
    if let Some(first_origin) = origin_iter.next() {
        if origin_iter.next().is_some() {
            return Err((403, "duplicate Origin header"));
        }
        let Ok(origin_str) = first_origin.to_str() else {
            return Err((403, "invalid Origin header"));
        };
        let Some((origin_host, origin_port, default_port)) = parse_http_origin(origin_str) else {
            return Err((403, "malformed Origin header"));
        };
        let mut host_iter = headers.get_all(ws_http::header::HOST).iter();
        let host_header = if let Some(first_host) = host_iter.next() {
            if host_iter.next().is_some() {
                return Err((403, "duplicate Host header"));
            }
            let Ok(h) = first_host.to_str() else {
                return Err((403, "invalid Host header"));
            };
            Some(h)
        } else {
            None
        };
        let Some(target) = host_header.or(request_authority) else {
            return Err((403, "missing Host header for Origin check"));
        };
        if !authority_matches_origin(target, origin_host, origin_port, default_port) {
            return Err((403, "cross-origin cookie upgrade rejected"));
        }
        if let (Some(_), Some(req_auth)) = (host_header, request_authority)
            && !authority_matches_origin(req_auth, origin_host, origin_port, default_port)
        {
            return Err((403, "cross-origin cookie upgrade rejected"));
        }
    }
    Ok(())
}

/// Shared pre-upgrade credential extraction, cookie-CSWSH defense, conflict detection, and token
/// verification for both HTTP/1.1 WebSocket Upgrade and HTTP/3 WebTransport `CONNECT`.
pub(crate) fn verify_upgrade_credentials(
    headers: &ws_http::HeaderMap,
    request_authority: Option<&str>,
    subproto_ticket: Option<&str>,
    has_custom_policy: bool,
    state: &SharedServerState,
) -> Result<Option<String>, (u16, &'static str)> {
    let cookie_cred = if let Some(cookie_name) = state.auth_cookie_name.as_deref() {
        let mut cookie_vals = Vec::new();
        for val in headers.get_all(ws_http::header::COOKIE) {
            let Ok(s) = val.to_str() else {
                return Err((401, "invalid Cookie header"));
            };
            cookie_vals.push(s);
        }
        if cookie_vals.is_empty() {
            None
        } else {
            extract_cookie_value_checked(cookie_vals, cookie_name).map_err(|err| match err {
                CookieAuthError::Duplicate => (401, "duplicate auth cookie"),
                CookieAuthError::Empty => (401, "empty auth cookie"),
            })?
        }
    } else {
        None
    };

    if cookie_cred.is_some() && !has_custom_policy {
        check_default_cswsh(headers, request_authority)?;
    }

    if let (Some(cookie), Some(ticket)) = (cookie_cred, subproto_ticket)
        && !verify_bearer_token(cookie, ticket)
    {
        return Err((401, "conflicting cookie and subprotocol credentials"));
    }

    let upgrade_cred = cookie_cred.or(subproto_ticket);
    if let Some(cred) = upgrade_cred
        && state.has_token_auth()
    {
        if !state.verify_token(cred) {
            return Err((401, "unauthorized upgrade credential"));
        }
        Ok(Some(cred.to_owned()))
    } else {
        Ok(None)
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

        let verified_credential = verify_upgrade_credentials(
            request.headers(),
            None,
            subproto.auth_ticket,
            self.policy.is_some(),
            &self.state,
        )
        .map_err(|(status, msg)| self.reject(status, msg))?;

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

#[cfg(test)]
mod tests {
    use super::*;
    use ws_http::header::{HOST, ORIGIN};
    use ws_http::{HeaderMap, HeaderValue};

    #[test]
    fn default_cswsh_validates_sec_fetch_site_and_origin_against_host_and_h3_authority() {
        // HTTP/3 WebTransport CONNECT: no `Host` header, uses `:authority` from request URL.
        let mut h3 = HeaderMap::new();
        h3.insert("sec-fetch-site", HeaderValue::from_static("same-origin"));
        h3.insert(ORIGIN, HeaderValue::from_static("https://[::1]:8443"));
        assert!(check_default_cswsh(&h3, Some("[::1]:8443")).is_ok());
        assert_eq!(
            check_default_cswsh(&h3, Some("[::1]:9443")).unwrap_err().0,
            403
        );
        assert_eq!(check_default_cswsh(&h3, None).unwrap_err().0, 403);

        // Default port normalization (`https://example.com:443` == `example.com`).
        let mut def_port = HeaderMap::new();
        def_port.insert(ORIGIN, HeaderValue::from_static("https://Example.COM:443"));
        def_port.insert(HOST, HeaderValue::from_static("example.com"));
        assert!(check_default_cswsh(&def_port, None).is_ok());

        // Malformed / null Origin and duplicate Origin/Host headers reject with 403.
        let mut null_origin = HeaderMap::new();
        null_origin.insert(ORIGIN, HeaderValue::from_static("null"));
        null_origin.insert(HOST, HeaderValue::from_static("example.com"));
        assert_eq!(check_default_cswsh(&null_origin, None).unwrap_err().0, 403);

        let mut dup_origin = HeaderMap::new();
        dup_origin.append(ORIGIN, HeaderValue::from_static("https://example.com"));
        dup_origin.append(ORIGIN, HeaderValue::from_static("https://example.com"));
        dup_origin.insert(HOST, HeaderValue::from_static("example.com"));
        assert_eq!(check_default_cswsh(&dup_origin, None).unwrap_err().0, 403);

        let mut dup_host = HeaderMap::new();
        dup_host.insert(ORIGIN, HeaderValue::from_static("https://example.com"));
        dup_host.append(HOST, HeaderValue::from_static("example.com"));
        dup_host.append(HOST, HeaderValue::from_static("example.com"));
        assert_eq!(check_default_cswsh(&dup_host, None).unwrap_err().0, 403);
    }
}
