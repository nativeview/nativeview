//! Runtime-agnostic, sans-I/O data-oriented query & mutation cache with `Tag64` invalidation,
//! in-flight deduplication, rebaseable optimistic layers, and `NV0Q` v2 streaming SSR hydration.
//!
//! `nativeview-query` is the headless data-fetching engine beneath `nativeview-query-view` and
//! `nativeview-ssr`. It packs hot per-query metadata into 64-byte cache-line-aligned [`QueryMeta`]
//! slabs, indexes cache tags in a flat doubly-linked edge pool for O(k) invalidation and O(1)
//! wildcard `*` invalidation, separates server-committed truth from ordered optimistic patch
//! layers, and serializes settled or streaming-pending entries into compact binary `NV0Q` v2
//! snapshots.
//!
//! Most fullstack applications access this crate through the
//! [`nativeview`](https://crates.io/crates/nativeview) umbrella crate with the `query`, `ssr`, or
//! `fullstack` feature.
//!
//! ![Native View Engine Fullstack Architecture](https://nativeview.org/assets/docs/fullstack-flow.svg)
//!
//! ## Quick Start
//!
//! ```rust
//! use nativeview_query::{ManualClock, QueryClient, QueryClientConfig, QueryOptions, Shared};
//! use nativeview_rpc::{
//!     procedures, BoxFuture, CborCodec, RawCall, RawReply, ReplyKind, Transport, TransportError,
//! };
//!
//! procedures! {
//!     query Echo = "demo.v1.Echo/Ping" (u64) -> u64, ();
//! }
//!
//! struct MockTransport;
//! impl Transport for MockTransport {
//!     fn call_raw<'a>(&'a self, req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
//!         Box::pin(async move {
//!             Ok(RawReply {
//!                 http_status: 200,
//!                 kind: ReplyKind::Ok,
//!                 invalidated_tags: Vec::new(),
//!                 invalidate_all: false,
//!                 body: req.body,
//!             })
//!         })
//!     }
//! }
//!
//! let client = QueryClient::with_clock(
//!     MockTransport,
//!     CborCodec::default(),
//!     Shared::new(ManualClock::new(1_000)),
//!     QueryClientConfig::default(),
//! );
//! let handle = client.subscribe::<Echo>(&42, QueryOptions::default()).unwrap();
//! assert!(client.read::<Echo>(handle).is_pending());
//! client.unsubscribe(handle);
//! ```
//!
//! ## Key Types & Architecture
//!
//! - [`QueryClient`], [`ErasedQueryClient`], & [`QueryHandle`]: Thread-safe (native) /
//!   single-threaded (`wasm32`) cache supporting subscriptions, zero-clone [`Shared`] reads,
//!   in-flight fetch deduplication, stale-response generation guards, and bounded GC sweeps.
//! - [`QueryOptions`], [`QueryClientConfig`], & [`QuerySnapshot`]: Freshness (`stale_time_ms`),
//!   GC retention, exponential retry backoff, focus/reconnect flags, and point-in-time reads.
//! - [`OptimisticTx`] & [`OptimisticHandle`]: Lock-free layered optimistic updates that rebase
//!   across concurrent mutations and retire automatically once post-action refetches commit.
//! - [`DehydrateCursor`], [`DehydrateError`], & [`nv0q_entry_count`]: Zero-reencode `NV0Q` v2
//!   SSR dehydration and monotonic fill-only streaming hydration.
//! - [`QueryPersister`], [`PersistConfig`], [`PersistError`], & [`MemoryPersister`]: Versioned
//!   `NVQP` v1 offline query persistence wrapping `NV0Q` v2 payloads with `xxh64` buster checks,
//!   offline elapsed-time age adjustment, and native atomic `FilePersister` (browser `localStorage`
//!   / `sessionStorage` adapter lives in `nativeview-http-web`).
//! - [`QuerySyncBridge`], [`QuerySyncHandle`], [`QuerySyncTransport`], & [`MemoryBroadcastBus`]:
//!   Versioned `NVQB` v1 binary multi-tab cache sync (tag/wildcard invalidations, settled data
//!   propagation, slot removal) with no-op unattached hot paths, self-echo/loop
//!   suppression, and conflict guards (browser `BroadcastChannel` adapter lives in
//!   `nativeview-http-web`).
//! - [`SsrBoundaryRegistry`], [`BoundaryQuerySet`], & [`SuspenseIdAllocator`]: Per-boundary query
//!   handle attribution for out-of-order Declarative Shadow DOM SSR streaming.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

#[macro_use]
pub mod spec;

pub mod actions;
pub mod auth;
#[cfg(feature = "cdylib")]
mod cdylib_exports;
/// Opt-in Query Cache inspection snapshots and runtime NativeView `view!` DevTools plugin.
#[cfg(feature = "devtools")]
pub mod devtools;
pub mod direct;
pub mod engine;
pub mod entity;
pub mod erased;
pub mod fetch;
pub mod hydrate;
pub mod infinite;
pub mod invalidation;
pub mod optimistic;
pub mod outbox;
pub mod persist;
pub mod realtime;
#[cfg(not(target_arch = "wasm32"))]
pub mod runtime_service;
pub mod slab;
pub mod sleep;
pub mod slot_tasks;
pub(crate) mod state;
pub mod suspense;
pub mod sync;
pub mod types;

pub use direct::DirectQueryEngine;
#[cfg(target_arch = "wasm32")]
pub use direct::wasm_fetch::nv_query_wasm_complete;
#[cfg(not(target_arch = "wasm32"))]
pub use runtime_service::{
    query_runtime_service, register_query_direct_service, unregister_query_direct_service,
    wire_to_direct_query_service, QueryRuntimeServiceHandle, QueryRuntimeServiceOps,
};
#[cfg(feature = "devtools")]
pub use devtools::{
    pack_query_handle_id, query_devtools_plugin, unpack_query_handle_id, QueryCacheSnapshot,
    QueryEntrySnapshot, QueryEntryState,
};
pub use auth::{UnauthorizedCallback, UnauthorizedEvent, UnauthorizedSource};
pub use engine::{DehydrateError, QueryClient, WakeCallback};
pub use fetch::FetchHandleOutcome;
pub use entity::{
    advance_mutation_id_floor, apply_field_patch, next_mutation_id, Entity, EntityCache,
    EntityChangeCallback, EntityDirtyBatch, EntityId, EntityOptimisticHandle, EntityOptimisticTx,
    EntityRecord, EntityRecordStatus, EntityRow, EntityStore, EntitySubId, EntityValue, FieldMap,
    FieldOp, FieldPatch, OptimisticOverlay, OverlayKind, RealtimeRowPatch, RecordKey,
    SnapshotStamp, TableChangeCallback, TableSnapshotBatch, TableSubId, TableWatch, TempIdPromotion,
    MAX_ENTITY_VALUE_DEPTH, TEMP_ID_PREFIX,
};
pub use infinite::{
    InfinitePage, InfinitePageStore, InfiniteQueryOptions, InfiniteQuerySnapshot, PageDirection,
    PageFetchTicket,
};
pub use outbox::{
    run_outbox_flusher, CommitOutcome, ConflictPolicy, ConflictResolution, DispatchResult,
    DispatchToken, FieldConflict, MemoryOutboxLock, MutationKind, MutationQueue, MutationStatus,
    OutboxDispatcher, OutboxError, OutboxFailureKind, OutboxFlushConfig, OutboxLock,
    OutboxLockLease, OutboxSummary, QueuedMutation, RecordMutation, TerminalFailurePolicy,
    DEFAULT_MAX_OUTBOX_LEN, MAX_OUTBOX_BYTES, NVMQ_MAGIC, NVMQ_VERSION,
};
#[cfg(not(target_arch = "wasm32"))]
pub use erased::{erased_query_client, erased_ssr_query_client};
pub use erased::{
    erased_query_client_with_clock, fetch_query_handle_with_retry, DynTransport, ErasedQueryClient,
    OptimisticDropGuard,
};
pub use hydrate::{nv0q_entry_count, DehydrateCursor};
pub use optimistic::{ActionKey, OptimisticAction, OptimisticHandle, OptimisticTx};
#[cfg(not(target_arch = "wasm32"))]
pub use realtime::HttpSseRealtimeSource;
pub use realtime::{
    default_tag_decoder, default_tag_event_decoder, MemoryRealtimeSource, RealtimeBridge,
    RealtimeBridgeConfig, RealtimeConnectionState, RealtimeDecoder, RealtimeDirective,
    RealtimeError, RealtimeErrorCallback, RealtimeEventCallback, RealtimeRawEvent, RealtimeSource,
    RealtimeStateCallback,
};
#[cfg(not(target_arch = "wasm32"))]
pub use persist::FilePersister;
pub use persist::{
    buster_hash, MemoryPersister, PersistConfig, PersistEnvelopeRef, PersistError, QueryPersister,
    NVQP_VERSION,
};
pub use slab::{QueryMeta, QuerySlotId};
pub use sleep::{SleepCallback, SleepHandle};
pub use slot_tasks::{SlotTaskEntry, SlotTaskTable};
pub use suspense::{
    sanitize_slot_id, BoundaryHookRecord, BoundaryKey, BoundaryQuerySet, InDeferredSuspense,
    SsrBoundaryEntry, SsrBoundaryRegistry, SuspenseIdAllocator,
};
pub use sync::{
    decode_sync_packet, encode_sync_packet, MemoryBroadcastBus, QuerySyncBridge, QuerySyncHandle,
    QuerySyncTransport, RemoteClearCallback, SyncError, SyncMessage, SyncMessageCallback,
    SyncMessageRef, SyncPacket, SyncSubscription, NVQB_VERSION,
};
#[cfg(not(target_arch = "wasm32"))]
pub use types::{SystemClock, WallClock};
pub use types::{
    Clock, FetchTicket, ManualClock, MutationId, QueryClientConfig, QueryHandle, QueryMode,
    QueryOptions, QuerySnapshot, Shared,
};

#[cfg(doctest)]
#[allow(rustdoc::invalid_codeblock_attributes)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    pub struct IndexMdx;
}
