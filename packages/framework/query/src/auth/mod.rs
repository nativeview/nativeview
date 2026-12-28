//! Centralized unauthenticated (`401` / [`RpcStatus::Unauthenticated`]) notification hook
//! shared across queries, actions, realtime push streams, and outbox flushers.
//!
//! Guarantees at-most-once delivery per [`QueryClient::clear_epoch`] and drops stale post-clear
//! `401` notifications so concurrent 401 storms trigger exactly one logout/refresh handler, and
//! late responses from a signed-out session never log out a newly signed-in user.

use core::sync::atomic::Ordering;

use nativeview_rpc::{ProcId, RpcStatus};

use crate::engine::QueryClient;

/// Subsystem that observed an unauthenticated (`401` / [`RpcStatus::Unauthenticated`]) failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnauthorizedSource {
    /// A query fetch returned [`RpcStatus::Unauthenticated`].
    Query(ProcId),
    /// An action invocation returned [`RpcStatus::Unauthenticated`].
    Action(ProcId),
    /// A realtime push stream reported an unauthorized error.
    Realtime,
    /// An outbox mutation dispatch reported an unauthorized error.
    Outbox,
}

/// Event delivered to the centralized unauthorized callback registered on [`QueryClient`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct UnauthorizedEvent {
    /// Subsystem that observed the unauthorized response.
    pub source: UnauthorizedSource,
    /// Canonical RPC status (always [`RpcStatus::Unauthenticated`]).
    pub status: RpcStatus,
    /// Client `clear_epoch` active when the unauthorized operation started and was reported.
    pub clear_epoch: u64,
}

/// Callback invoked strictly outside the cache lock when an unauthenticated response occurs.
#[cfg(not(target_arch = "wasm32"))]
pub type UnauthorizedCallback = std::sync::Arc<dyn Fn(UnauthorizedEvent) + Send + Sync>;

/// Callback invoked strictly outside the cache lock when an unauthenticated response occurs.
#[cfg(target_arch = "wasm32")]
pub type UnauthorizedCallback = std::rc::Rc<dyn Fn(UnauthorizedEvent)>;

impl<T, C> QueryClient<T, C> {
    /// Registers a centralized callback invoked at most once per [`Self::clear_epoch`] whenever
    /// any query, action, realtime source, or outbox dispatcher reports
    /// [`RpcStatus::Unauthenticated`].
    ///
    /// Returns a monotonic token for [`Self::clear_unauthorized_callback`]. The callback runs
    /// strictly outside the cache lock so handlers may safely call [`Self::clear`] synchronously.
    pub fn set_unauthorized_callback(&self, cb: UnauthorizedCallback) -> u64 {
        self.inner.state.with(|s| {
            s.unauthorized_cb_id = s.unauthorized_cb_id.wrapping_add(1).max(1);
            s.unauthorized_cb = Some(cb);
            s.unauthorized_cb_id
        })
    }

    /// Detaches the unauthorized callback registered under `token` (no-op if another callback has
    /// since replaced it).
    pub fn clear_unauthorized_callback(&self, token: u64) {
        self.inner.state.with(|s| {
            if s.unauthorized_cb_id == token {
                s.unauthorized_cb = None;
            }
        });
    }

    /// Reports an unauthenticated failure originating from `source` for an operation started at
    /// `event_clear_epoch`.
    ///
    /// Returns `true` iff the registered callback was invoked:
    /// - Ignored (`false`) when `event_clear_epoch != self.clear_epoch()` (stale pre-clear 401).
    /// - Ignored (`false`) when a callback has already fired during the current `clear_epoch`
    ///   (401 storm deduplication).
    /// - Ignored (`false`) when no callback is registered.
    pub fn notify_unauthorized(
        &self,
        source: UnauthorizedSource,
        event_clear_epoch: u64,
    ) -> bool {
        let dispatch = self.inner.state.with(|s| {
            let current_epoch = self.inner.clear_epoch.load(Ordering::Acquire);
            if event_clear_epoch != current_epoch {
                return None;
            }
            if s.last_unauthorized_epoch == Some(current_epoch) {
                return None;
            }
            let cb = s.unauthorized_cb.clone()?;
            s.last_unauthorized_epoch = Some(current_epoch);
            Some((
                cb,
                UnauthorizedEvent {
                    source,
                    status: RpcStatus::Unauthenticated,
                    clear_epoch: current_epoch,
                },
            ))
        });
        if let Some((cb, event)) = dispatch {
            cb(event);
            true
        } else {
            false
        }
    }
}
