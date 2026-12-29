//! Reactive query & action hooks, detached `Trigger` slot bridge, streaming [`QuerySuspense`]
//! boundary, and progressive [`ActionForm`] built on [`nativeview_query`],
//! [`nativeview_reactive`], [`nativeview_view`], and [`nativeview_web_html`].
//!
//! `nativeview-query-view` connects the sans-I/O `nativeview-query` cache to `nativeview-view`
//! component trees with zero steady-state heap allocations. [`QueryClientProvider`] installs a
//! [`QueryBridge`] drain hook on `ReactiveRuntime` so cache updates wake only affected detached
//! `Trigger` slots; [`QuerySuspense`] coordinates Declarative Shadow DOM SSR streaming and
//! `ErrorBoundary` recovery using RAII `SuspendGuard`s; and [`ActionForm`] unifies zero-JS HTML
//! `<form method="post">` fallbacks with hydrated local `FormDecode` validation and CBOR RPC
//! submission.
//!
//! Most fullstack applications access this crate through the
//! [`nativeview`](https://crates.io/crates/nativeview) umbrella crate with the `query`, `ssr`, or
//! `fullstack` feature.
//!
//! **Rust-only crate:** `nativeview-query-view` provides Rust `nativeview-reactive` and `view!`
//! hook bindings (`QueryClientProvider`, `use_query`, `use_action`, `QuerySuspense`, `ActionForm`)
//! and does not ship Swift, Kotlin, Dart, C++, or TypeScript client bindings. Multi-language apps
//! should use the headless
//! [`nativeview-query`](https://github.com/nativeview/nativeview/tree/main/packages/framework/query)
//! SDK (`QueryClient`) and bind its `slots_changed` push events to their native UI state layer;
//! see [Language SDKs](https://nativeview.org/docs/sdks).
//!
//! ![Native View Engine Fullstack Architecture](https://nativeview.org/assets/docs/fullstack-flow.svg)
//!
//! ## Quick Start
//!
//! ```rust
//! use nativeview_query::QueryOptions;
//! use nativeview_query_view::prelude::*;
//! use nativeview_rpc::{
//!     procedures, BoxFuture, RawCall, RawReply, ReplyKind, Transport, TransportError,
//! };
//! use nativeview_view::Text;
//!
//! procedures! {
//!     query Greeting = "demo.v1.Hello/Greet" (()) -> String, ();
//! }
//!
//! struct StaticTransport;
//! impl Transport for StaticTransport {
//!     fn call_raw<'a>(&'a self, _req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
//!         Box::pin(async {
//!             Ok(RawReply {
//!                 http_status: 200,
//!                 kind: ReplyKind::Ok,
//!                 invalidated_tags: Vec::new(),
//!                 invalidate_all: false,
//!                 body: bytes::Bytes::new(),
//!             })
//!         })
//!     }
//! }
//!
//! let client = erased_query_client(StaticTransport);
//! let _ = client.set_query_data::<Greeting>(&(), "Hello NativeView".into());
//! let _root = QueryClientProvider::new(client, || {
//!     let q = use_query_with::<Greeting>((), QueryOptions::default().stale_time_ms(60_000));
//!     Text(move || q.data().map(|s| (*s).clone()).unwrap_or_default())
//! });
//! ```
//!
//! ## Key Types & Architecture
//!
//! - [`QueryClientProvider`] & [`QueryBridge`]: Installs an [`ErasedQueryClient`] in scope,
//!   registers a zero-polling `ReactiveRuntime` drain hook, and recycles per-slot `Trigger`s.
//! - [`use_query`], [`use_query_with`], [`use_query_client`], & [`UseQuery`]: `Copy` reactive
//!   query handles supporting `.snapshot()`, `.data()`, `.refetch()`, `.rebind()`, `.suspend()`,
//!   and `.suspend_result()`.
//! - [`use_action`] & [`UseAction`]: `Copy` mutation handles supporting provider-scoped `.run()`,
//!   `.call()`, and rebaseable `.run_optimistic()` / `.call_optimistic()`.
//! - [`QuerySuspense`] & [`SsrBoundaryRegistry`]: Portable streaming suspense + `ErrorBoundary`
//!   wrapper with per-boundary `NV0Q` v2 handle attribution.
//! - [`ActionForm`] & [`use_action_form`]: Progressive zero-JS `<form method="post" novalidate>`
//!   binding with local `FormDecode` validation and server `FieldErrors` display.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod action_form;
pub mod action_hooks;
pub mod bridge;
pub mod entities;
pub mod hooks;
pub mod infinite;
pub mod ssr_hydrate;
pub mod suspense;

/// Portable async retry-backoff timer helpers shared across native and `wasm32`.
pub mod sleep {
    pub use nativeview_query::sleep::{SleepCallback, SleepHandle};
    pub use nativeview_timer::default_sleep_callback;
}

pub use action_form::{use_action_form, ActionField, ActionForm, FormControllerBridge, FormSettlement, UseActionForm};
pub use action_hooks::{use_action, use_optimistic_action, UseAction, UseOptimisticAction};
pub use bridge::{
    erased_query_client_with_clock, use_query_bridge, use_session_reset, DynTransport,
    ErasedQueryClient, QueryBridge, QueryClientProvider,
};
#[cfg(not(target_arch = "wasm32"))]
pub use bridge::{erased_query_client, erased_ssr_query_client};
pub use entities::{
    use_entities, use_entity, use_entity_store, use_outbox, use_realtime, UseEntities, UseEntity,
    UseOutbox, UseRealtime,
};
pub use hooks::{
    use_dependent_query, use_query, use_query_client, use_query_enabled, use_query_of,
    use_query_of_with, use_query_option, use_query_prefetch, use_query_with, use_route_prefetch,
    QueryOutcome, QueryPrefetch, RoutePrefetch, UseQuery,
};
pub use infinite::{
    use_infinite_query, use_infinite_query_enabled, use_infinite_query_with, UseInfiniteQuery,
};
pub use nativeview_query::{
    ActionKey, DehydrateCursor, DehydrateError, Entity, EntityId, EntityOptimisticHandle,
    EntityOptimisticTx, EntityRecord, EntityRecordStatus, EntityStore, InfinitePage,
    InfiniteQueryOptions, InfiniteQuerySnapshot, MutationId, MutationKind, MutationStatus,
    OptimisticAction, OptimisticTx, OutboxDispatcher, OutboxError, OutboxFlushConfig,
    OutboxSummary, PageDirection, QueuedMutation, RecordMutation, RealtimeBridge, RealtimeBridgeConfig,
    RealtimeConnectionState, RealtimeDecoder, RealtimeDirective, RealtimeError, RealtimeRawEvent,
    RealtimeRowPatch, RealtimeSource, SnapshotStamp, TerminalFailurePolicy, UnauthorizedEvent,
    UnauthorizedSource,
};
pub use nativeview_reactive::{ErrorBoundaryReset, UiError, UiErrorReport};
pub use sleep::{default_sleep_callback, SleepCallback, SleepHandle};
pub use ssr_hydrate::{attach_ssr_query_hydration, SsrHydrationGuard};
pub use suspense::{
    BoundaryKey, BoundaryQuerySet, InDeferredSuspense, QuerySuspense, SsrBoundaryEntry,
    SsrBoundaryRegistry, NV_SUSPENSE_ATTR,
};

/// Convenient glob-import prelude for reactive query, action, entity, outbox, realtime, suspense,
/// and form APIs.
pub mod prelude {
    pub use crate::action_form::{use_action_form, ActionField, ActionForm, FormControllerBridge, FormSettlement, UseActionForm};
    pub use crate::action_hooks::{
        use_action, use_optimistic_action, UseAction, UseOptimisticAction,
    };
    pub use crate::bridge::{
        erased_query_client_with_clock, use_query_bridge, use_session_reset, DynTransport,
        ErasedQueryClient, QueryBridge, QueryClientProvider,
    };
    #[cfg(not(target_arch = "wasm32"))]
    pub use crate::bridge::{erased_query_client, erased_ssr_query_client};
    pub use crate::entities::{
        use_entities, use_entity, use_entity_store, use_outbox, use_realtime, UseEntities,
        UseEntity, UseOutbox, UseRealtime,
    };
    pub use crate::hooks::{
        use_dependent_query, use_query, use_query_client, use_query_enabled, use_query_of,
        use_query_of_with, use_query_option, use_query_prefetch, use_query_with,
        use_route_prefetch, QueryOutcome, QueryPrefetch, RoutePrefetch, UseQuery,
    };
    pub use crate::infinite::{
        use_infinite_query, use_infinite_query_enabled, use_infinite_query_with, UseInfiniteQuery,
    };
    pub use crate::sleep::{default_sleep_callback, SleepCallback, SleepHandle};
    pub use crate::ssr_hydrate::{attach_ssr_query_hydration, SsrHydrationGuard};
    pub use crate::suspense::{
        BoundaryKey, BoundaryQuerySet, InDeferredSuspense, QuerySuspense, SsrBoundaryEntry,
        SsrBoundaryRegistry, NV_SUSPENSE_ATTR,
    };
    pub use nativeview_query::{
        ActionKey, DehydrateCursor, DehydrateError, Entity, EntityId, EntityOptimisticHandle,
        EntityOptimisticTx, EntityRecord, EntityRecordStatus, EntityStore, InfinitePage,
        InfiniteQueryOptions, InfiniteQuerySnapshot, MutationId, MutationKind, MutationStatus,
        OptimisticAction, OptimisticTx, OutboxDispatcher, OutboxError, OutboxFlushConfig,
        OutboxSummary, PageDirection, QueuedMutation, RecordMutation, RealtimeBridge, RealtimeBridgeConfig,
        RealtimeConnectionState, RealtimeDecoder, RealtimeDirective, RealtimeError,
        RealtimeRawEvent, RealtimeRowPatch, RealtimeSource, SnapshotStamp, TerminalFailurePolicy,
        UnauthorizedEvent, UnauthorizedSource,
    };
    pub use nativeview_reactive::{ErrorBoundaryReset, UiError, UiErrorReport};
}
