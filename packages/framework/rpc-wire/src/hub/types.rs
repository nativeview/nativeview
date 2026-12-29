//! Configuration, authorization, catch-up, and publish summary types for [`super::TagInvalidationHub`].

use std::sync::Arc;

use nativeview_rpc::Tag64;

use crate::codec::MAX_PUSH_SYNC_TAGS;

/// Fixed length of the `(server_epoch, seq)` catch-up ring buffer.
pub const CATCHUP_RING_LEN: usize = 1024;
/// Default hard cap on subscribed tags retained per peer session.
pub const DEFAULT_MAX_SUBSCRIBED_TAGS_PER_PEER: usize = MAX_PUSH_SYNC_TAGS;

/// Optional per-peer authorization hook restricting which [`Tag64`] keys a peer may subscribe to.
///
/// [`Self::can_subscribe_all`] defaults to `false` (fail-closed) so closure-based or tag-scoped
/// authorizers cannot be bypassed via `PushOp::Sync { subscribe_all: true }`. When
/// `TagInvalidationHubConfig::authorizer` is `None`, wildcard subscriptions remain permitted.
pub trait TagAuthorizer: Send + Sync + 'static {
    /// Returns `true` if `session_id` (authenticated with `bearer_token`) may subscribe to `tag`.
    fn can_subscribe(&self, session_id: u32, bearer_token: &str, tag: Tag64) -> bool;

    /// Returns `true` if `session_id` may subscribe to wildcard (`*`) invalidations (defaults `false`).
    #[inline]
    fn can_subscribe_all(&self, _session_id: u32, _bearer_token: &str) -> bool {
        false
    }
}

impl<F> TagAuthorizer for F
where
    F: Fn(u32, &str, Tag64) -> bool + Send + Sync + 'static,
{
    #[inline]
    fn can_subscribe(&self, session_id: u32, bearer_token: &str, tag: Tag64) -> bool {
        (self)(session_id, bearer_token, tag)
    }
}

/// Configuration for [`super::TagInvalidationHub`].
#[derive(Clone)]
pub struct TagInvalidationHubConfig {
    /// Maximum explicit [`Tag64`] subscriptions accepted per peer (default `4096`).
    pub max_subscribed_tags_per_peer: usize,
    /// Optional per-peer tag subscription authorizer.
    pub authorizer: Option<Arc<dyn TagAuthorizer>>,
    /// Explicit non-zero server epoch (default: generated uniquely per hub instance).
    pub server_epoch: Option<u64>,
}

impl Default for TagInvalidationHubConfig {
    fn default() -> Self {
        Self {
            max_subscribed_tags_per_peer: DEFAULT_MAX_SUBSCRIBED_TAGS_PER_PEER,
            authorizer: None,
            server_epoch: None,
        }
    }
}

/// Result of processing a peer's `PushOp::Sync` reconnect/bootstrap message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatchUpOutcome {
    /// First-time connect (`client_epoch == 0`): server sends baseline `(server_epoch, seq)` watermark.
    Baseline {
        /// Current hub epoch identifier.
        server_epoch: u64,
        /// Current monotonic invalidation sequence watermark.
        seq: u64,
    },
    /// Reconnected peer is already caught up at `seq`.
    UpToDate {
        /// Current hub epoch identifier.
        server_epoch: u64,
        /// Confirmed up-to-date sequence number.
        seq: u64,
    },
    /// Reconnected peer missed exact subscribed tags within the 1,024-entry catch-up ring.
    MissedTags {
        /// Current hub epoch identifier.
        server_epoch: u64,
        /// Latest sequence number covered by `tags`.
        seq: u64,
        /// Deduplicated subscribed tags missed while disconnected.
        tags: Vec<Tag64>,
    },
    /// Server restarted, catch-up ring wrapped, or missed set overflowed: fail-closed `INVALIDATE_ALL`.
    InvalidateAll {
        /// Current hub epoch identifier.
        server_epoch: u64,
        /// Latest sequence number after wildcard invalidation.
        seq: u64,
    },
}

/// Summary returned by [`super::TagInvalidationHub::publish`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PublishTargets {
    /// Sequence number assigned to this publication.
    pub seq: u64,
    /// Number of subscribed peers matching the invalidated tags.
    pub matched_peers: usize,
    /// Number of matched peers that accepted the push frame immediately.
    pub delivered: usize,
    /// Number of matched peers currently backpressured and marked for coalesced flush.
    pub backpressured: usize,
}
