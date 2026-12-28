//! Target-independent realtime push bridge ([`RealtimeBridge`]), event decoder
//! ([`default_tag_event_decoder`]), deterministic [`MemoryRealtimeSource`], and native
//! [`HttpSseRealtimeSource`] connecting server push streams (SSE / WebSocket) to
//! [`crate::QueryClient`] invalidations, [`crate::EntityStore`] row patches/snapshots, and
//! centralized `401 Unauthorized` handling.

mod bridge;
mod decode;
mod memory;
#[cfg(not(target_arch = "wasm32"))]
mod sse;

use nativeview_rpc::{MaybeSend, MaybeSync, Tag64};

use crate::entity::{RealtimeRowPatch, SnapshotStamp, TableSnapshotBatch};
use crate::types::Shared;

pub use self::bridge::{RealtimeBridge, RealtimeBridgeConfig};
pub use self::decode::{default_tag_decoder, default_tag_event_decoder};
pub use self::memory::MemoryRealtimeSource;
#[cfg(not(target_arch = "wasm32"))]
pub use self::sse::HttpSseRealtimeSource;

/// Connection lifecycle state reported by any [`RealtimeSource`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RealtimeConnectionState {
    /// Not yet started.
    #[default]
    Disconnected,
    /// Establishing a connection.
    Connecting,
    /// Connected and receiving push events.
    Connected,
    /// Waiting to reconnect after a disconnect or transient error.
    Reconnecting {
        /// 1-based consecutive reconnect attempt counter.
        attempt: u32,
        /// Scheduled backoff delay in milliseconds before the next attempt.
        delay_ms: u64,
    },
    /// Temporarily paused (socket closed while preserving `last_event_id` for resume).
    Paused,
    /// Permanently closed.
    Closed,
}

/// Raw server push event emitted by a [`RealtimeSource`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RealtimeRawEvent {
    /// Event type name (e.g. `"invalidate"`, `"resync"`, `"ping"`, `"message"`).
    pub event: String,
    /// UTF-8 event data payload.
    pub data: String,
    /// Optional server event ID (tracked as `Last-Event-ID` across reconnects).
    pub id: Option<String>,
}

impl RealtimeRawEvent {
    /// Creates a new [`RealtimeRawEvent`].
    pub fn new(
        event: impl Into<String>,
        data: impl Into<String>,
        id: Option<String>,
    ) -> Self {
        Self {
            event: event.into(),
            data: data.into(),
            id,
        }
    }
}

/// Error taxonomy reported by any [`RealtimeSource`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RealtimeError {
    /// Authentication rejected (HTTP 401); triggers centralized unauthorized notification.
    Unauthorized(u16),
    /// Authorization denied (HTTP 403); non-retryable.
    Forbidden(u16),
    /// Unexpected non-200 HTTP status code.
    HttpStatus(u16),
    /// Underlying network, socket, I/O, or protocol error.
    Transport(String),
    /// Single incoming event exceeded the configured byte ceiling.
    FrameTooLarge,
}

impl core::fmt::Display for RealtimeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Unauthorized(status) => write!(f, "realtime unauthorized (HTTP {status})"),
            Self::Forbidden(status) => write!(f, "realtime forbidden (HTTP {status})"),
            Self::HttpStatus(status) => write!(f, "realtime endpoint returned HTTP {status}"),
            Self::Transport(msg) => write!(f, "realtime transport error: {msg}"),
            Self::FrameTooLarge => f.write_str("realtime event frame exceeded byte limit"),
        }
    }
}

impl std::error::Error for RealtimeError {}

/// Cache or entity action decoded from a [`RealtimeRawEvent`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RealtimeDirective {
    /// Invalidate all queries carrying any tag in this list (coalesced across bursts).
    InvalidateTags(Vec<Tag64>),
    /// Wildcard `*` invalidation across the query cache.
    InvalidateAll,
    /// Apply a normalized row upsert/patch/delete to [`crate::EntityStore`] without mutating
    /// active optimistic overlays.
    EntityPatch(RealtimeRowPatch),
    /// Apply an atomic multi-table snapshot batch to [`crate::EntityStore`].
    EntitySnapshot {
        /// Per-table row batches.
        batches: Vec<TableSnapshotBatch>,
        /// Authoritative server snapshot stamp.
        stamp: SnapshotStamp,
    },
    /// Apply multiple directives from one push event in order (e.g. an [`Self::EntityPatch`]
    /// paired with [`Self::InvalidateTags`]). Nested batches are bounded to prevent stack/queue
    /// amplification.
    Batch(Vec<RealtimeDirective>),
    /// Trigger catch-up resynchronization (`resync_tags` if configured, otherwise `invalidate_all`).
    Resync,
    /// Ignore this event (e.g. heartbeat/keepalive or unrecognized message).
    Ignore,
}

/// Callback invoked by a [`RealtimeSource`] when a raw push event arrives.
#[cfg(not(target_arch = "wasm32"))]
pub type RealtimeEventCallback = Shared<dyn Fn(RealtimeRawEvent) + Send + Sync + 'static>;

/// Callback invoked by a [`RealtimeSource`] when a raw push event arrives.
#[cfg(target_arch = "wasm32")]
pub type RealtimeEventCallback = Shared<dyn Fn(RealtimeRawEvent) + 'static>;

/// Callback invoked by a [`RealtimeSource`] when its [`RealtimeConnectionState`] changes.
#[cfg(not(target_arch = "wasm32"))]
pub type RealtimeStateCallback = Shared<dyn Fn(RealtimeConnectionState) + Send + Sync + 'static>;

/// Callback invoked by a [`RealtimeSource`] when its [`RealtimeConnectionState`] changes.
#[cfg(target_arch = "wasm32")]
pub type RealtimeStateCallback = Shared<dyn Fn(RealtimeConnectionState) + 'static>;

/// Callback invoked by a [`RealtimeSource`] when a [`RealtimeError`] occurs.
#[cfg(not(target_arch = "wasm32"))]
pub type RealtimeErrorCallback = Shared<dyn Fn(RealtimeError) + Send + Sync + 'static>;

/// Callback invoked by a [`RealtimeSource`] when a [`RealtimeError`] occurs.
#[cfg(target_arch = "wasm32")]
pub type RealtimeErrorCallback = Shared<dyn Fn(RealtimeError) + 'static>;

/// Pure decoder mapping a [`RealtimeRawEvent`] into a [`RealtimeDirective`].
#[cfg(not(target_arch = "wasm32"))]
pub type RealtimeDecoder =
    Shared<dyn Fn(&RealtimeRawEvent) -> RealtimeDirective + Send + Sync + 'static>;

/// Pure decoder mapping a [`RealtimeRawEvent`] into a [`RealtimeDirective`].
#[cfg(target_arch = "wasm32")]
pub type RealtimeDecoder = Shared<dyn Fn(&RealtimeRawEvent) -> RealtimeDirective + 'static>;

/// Target-independent realtime push stream source implemented by [`MemoryRealtimeSource`],
/// native [`HttpSseRealtimeSource`], and browser adapters (e.g. `nativeview-http-web`).
pub trait RealtimeSource: MaybeSend + MaybeSync + 'static {
    /// Starts delivering push events, state transitions, and errors to the supplied callbacks.
    fn start(
        &self,
        on_event: RealtimeEventCallback,
        on_state: RealtimeStateCallback,
        on_error: RealtimeErrorCallback,
    );

    /// Temporarily pauses streaming (closing live sockets while preserving `last_event_id`).
    fn pause(&self);

    /// Resumes a paused stream from the last observed event ID.
    fn resume(&self);

    /// Permanently closes the stream and releases any background threads or browser listeners.
    fn close(&self);
}
