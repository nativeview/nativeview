//! WebSocket HTTP Upgrade security policy wiring `nativeview_server::CsrfPolicy` + `AuthResolver`
//! into `nativeview_wire::WsUpgradePolicy` (`accept_hdr_async`), blocking CSWSH on cookie-authenticated
//! browser rooms BEFORE `101 Switching Protocols`.

use core::marker::PhantomData;
use std::any::Any;
use std::sync::Arc;

use http::header::COOKIE;
use http::Method;
use nativeview_server::{AuthResolver, CsrfPolicy};
use nativeview_wire::{ws_http, WsUpgradeDecision, WsUpgradePolicy, WsUpgradeVerifyFuture};
use nativeview_wire_core::NvWireRejectReason;

/// Authenticated principal attached to [`nativeview_wire::NvWireServerEvent::PeerConnected::upgrade_context`]
/// after [`SyncWsUpgradePolicy`] admits a WebSocket upgrade.
#[derive(Debug, Clone)]
pub struct UpgradePrincipal<U> {
    /// Authenticated application principal resolved by `AuthResolver`.
    pub principal: U,
    /// `true` when `Authorization: Bearer` bypassed browser Origin CSRF checks.
    pub bypassed_via_bearer: bool,
}

#[derive(Debug, Clone, Copy)]
struct PendingAsyncAuth {
    bypassed_via_bearer: bool,
}

/// Extracts an authenticated principal `U` stored in `upgrade_context` by [`SyncWsUpgradePolicy`].
#[inline]
#[expect(
    clippy::disallowed_methods,
    reason = "one-time per-connection type-erased WebSocket upgrade principal boundary"
)]
pub fn extract_upgrade_principal<U: 'static>(
    ctx: Option<&Arc<dyn Any + Send + Sync>>,
) -> Option<&U> {
    ctx?.downcast_ref::<UpgradePrincipal<U>>()
        .map(|up| &up.principal)
}

/// Bridges [`nativeview_server::CsrfPolicy`] + [`nativeview_server::AuthResolver`] into `nativeview-wire`'s
/// `accept_hdr_async` WebSocket upgrade hook.
///
/// Security invariants:
/// 1. Enforces `CsrfPolicy::check_origin(&Method::POST, headers)` on `GET` WebSocket Upgrades
///    (blocking cross-site `Origin` / `Sec-Fetch-Site: cross-site` / cookie-only CSWSH with HTTP
///    `403 Forbidden` BEFORE `101 Switching Protocols`).
/// 2. When `Authorization: Bearer` bypasses browser Origin checks, strips `Cookie` before
///    invoking `AuthResolver`.
/// 3. Runs `AuthResolver::try_resolve_sync` synchronously before `101` (rejecting with `401`/`403`
///    immediately); falls back to async `AuthResolver::resolve` before `HelloAck` for async
///    resolvers.
pub struct SyncWsUpgradePolicy<S, U, A> {
    state: S,
    auth: A,
    csrf: CsrfPolicy,
    _principal: PhantomData<fn() -> U>,
}

impl<S, U, A> SyncWsUpgradePolicy<S, U, A>
where
    S: Clone + Send + Sync + 'static,
    U: Clone + Send + Sync + 'static,
    A: AuthResolver<S, U> + Send + Sync + 'static,
{
    /// Creates a WebSocket upgrade security policy backed by `state`, `auth`, and `csrf`.
    pub fn new(state: S, auth: A, csrf: CsrfPolicy) -> Self {
        Self {
            state,
            auth,
            csrf,
            _principal: PhantomData,
        }
    }

    /// Erases this policy into an `Arc<dyn WsUpgradePolicy>` for `NvWireServerConfig`.
    pub fn into_arc(self) -> Arc<dyn WsUpgradePolicy> {
        Arc::new(self)
    }

    /// Returns the configured [`CsrfPolicy`] enforced on incoming upgrades.
    #[inline]
    pub fn csrf(&self) -> &CsrfPolicy {
        &self.csrf
    }
}

impl<S, U, A> WsUpgradePolicy for SyncWsUpgradePolicy<S, U, A>
where
    S: Clone + Send + Sync + 'static,
    U: Clone + Send + Sync + 'static,
    A: AuthResolver<S, U> + Send + Sync + 'static,
{
    fn check_upgrade(&self, _uri: &str, headers: &ws_http::HeaderMap) -> WsUpgradeDecision {
        // WebSocket upgrades arrive as HTTP `GET`, so force state-changing Origin / Fetch-Metadata
        // enforcement via `Method::POST` to defeat Cross-Site WebSocket Hijacking (CSWSH).
        let verdict = match self.csrf.check_origin(&Method::POST, headers) {
            Ok(v) => v,
            Err(rej) => {
                return WsUpgradeDecision::Reject {
                    status: rej.status.http_status(),
                    reason: rej.reason.to_owned(),
                };
            }
        };

        let stripped;
        let auth_headers = if verdict.bypassed_via_bearer && headers.contains_key(COOKIE) {
            let mut cloned = headers.clone();
            cloned.remove(COOKIE);
            stripped = cloned;
            &stripped
        } else {
            headers
        };

        if let Some(res) = self.auth.try_resolve_sync(&self.state, auth_headers) {
            return match res {
                Ok(principal) => WsUpgradeDecision::Accept(Some(Arc::new(UpgradePrincipal {
                    principal,
                    bypassed_via_bearer: verdict.bypassed_via_bearer,
                }))),
                Err(err) => WsUpgradeDecision::Reject {
                    status: err.status.http_status(),
                    reason: err.message,
                },
            };
        }

        WsUpgradeDecision::Accept(Some(Arc::new(PendingAsyncAuth {
            bypassed_via_bearer: verdict.bypassed_via_bearer,
        })))
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "one-time per-connection type-erased WebSocket upgrade async-auth handoff"
    )]
    fn verify_async<'a>(
        &'a self,
        _uri: &'a str,
        headers: &'a ws_http::HeaderMap,
        sync_ctx: Option<Arc<dyn Any + Send + Sync>>,
    ) -> WsUpgradeVerifyFuture<'a> {
        let pending = sync_ctx
            .as_ref()
            .and_then(|c| c.downcast_ref::<PendingAsyncAuth>().copied());
        let Some(pending) = pending else {
            return Box::pin(async move { Ok(sync_ctx) });
        };
        Box::pin(async move {
            let stripped;
            let auth_headers = if pending.bypassed_via_bearer && headers.contains_key(COOKIE) {
                let mut cloned = headers.clone();
                cloned.remove(COOKIE);
                stripped = cloned;
                &stripped
            } else {
                headers
            };
            match self.auth.resolve(&self.state, auth_headers).await {
                Ok(principal) => Ok(Some(Arc::new(UpgradePrincipal {
                    principal,
                    bypassed_via_bearer: pending.bypassed_via_bearer,
                }) as Arc<dyn Any + Send + Sync>)),
                Err(err) => Err((NvWireRejectReason::Unauthorized, err.message)),
            }
        })
    }
}
