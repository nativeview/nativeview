//! Declarative Hybrid FFI specification for `nativeview-query`.
//!
//! Byte-erased query & mutation cache with `Tag64` invalidation, in-flight deduplication,
//! `NV0Q` v2 snapshot dehydration/hydration, off-thread HTTP RPC transport, and push slot
//! invalidation events shared across Rust, C++20, Swift 6, Kotlin, Dart, and TypeScript.

#![allow(missing_docs)]

#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "query")]
pub mod ffi {
    /// Owned handle to a live query cache client instance.
    #[nv_hybrid_handle(close = "destroy_client")]
    pub struct QueryClientHandle;

    /// Lifecycle freshness state of a cached query entry.
    #[nv_hybrid_enum]
    pub enum QueryEntryState {
        /// Subscribed with no settled data or error yet.
        Pending = 0,
        /// Network fetch is currently in flight for this entry.
        Fetching = 1,
        /// Settled cached data is within its freshness window.
        Fresh = 2,
        /// Settled cached data exists but is stale or invalidated.
        Stale = 3,
        /// Last fetch terminated with an error and no cached data exists.
        Error = 4,
    }

    /// Classification of a query or action failure.
    #[nv_hybrid_enum]
    pub enum QueryErrorKind {
        /// Underlying network, timeout, or HTTP transport failure.
        Transport = 0,
        /// Application-level domain error returned by the server procedure.
        Domain = 1,
        /// Wire or payload encoding/decoding failure.
        Codec = 2,
        /// Operation was cancelled before completion.
        Cancelled = 3,
    }

    /// Configuration for constructing a query cache client with built-in HTTP RPC transport.
    #[nv_hybrid_struct]
    pub struct QueryClientConfig {
        /// Base origin URL without trailing slash (for example `"https://api.example.com"`).
        pub base_url: String,
        /// RPC route path prefix (empty string uses `"/rpc"`).
        pub rpc_prefix: String,
        /// Default query freshness window in milliseconds.
        pub default_stale_time_ms: u64,
        /// Default inactive slot retention window in milliseconds before garbage collection.
        pub default_gc_time_ms: u64,
        /// Optional bearer token attached as an `Authorization: Bearer <token>` header.
        pub bearer_token: Option<String>,
        /// Whether loopback addresses (`127.0.0.1` / `::1` / `localhost`) are permitted.
        pub allow_loopback: bool,
        /// Per-request HTTP timeout in milliseconds (`0` uses the default timeout).
        pub timeout_ms: u32,
    }

    /// Per-query freshness, retry, and automatic refetch policy.
    #[nv_hybrid_struct]
    pub struct QueryOptions {
        /// Optional override for how long cached data remains fresh in milliseconds.
        pub stale_time_ms: Option<u64>,
        /// Optional override for inactive slot retention in milliseconds.
        pub gc_time_ms: Option<u64>,
        /// Maximum automatic retries for transient query transport errors.
        pub retry_count: u8,
        /// Whether stale or errored entries are returned by `on_focus`.
        pub refetch_on_focus: bool,
        /// Whether stale or errored entries are returned by `on_reconnect`.
        pub refetch_on_reconnect: bool,
        /// Whether this query is enabled for automatic fetching and focus/reconnect refetches
        /// (defaults to `true` when omitted).
        pub enabled: Option<bool>,
    }

    /// Point-in-time snapshot of a subscribed query cache slot.
    #[nv_hybrid_struct]
    pub struct QuerySnapshot {
        /// Current lifecycle state of the entry.
        pub state: QueryEntryState,
        /// Settled opaque response payload bytes, when available.
        pub data_bytes: Option<Vec<u8>>,
        /// Error classification when an error is recorded on this entry.
        pub error_kind: Option<QueryErrorKind>,
        /// Error payload or UTF-8 message bytes when an error is recorded.
        pub error_bytes: Option<Vec<u8>>,
        /// Monotonic timestamp in milliseconds when the entry last settled.
        pub updated_at_ms: u64,
        /// True while a network fetch is currently in flight for this entry.
        pub is_fetching: bool,
    }

    /// Notification emitted whenever one or more cache slots change state or data.
    #[nv_hybrid_struct]
    pub struct QueryDirtyEvent {
        /// Raw query client handle identifier.
        pub client_id: u64,
        /// Packed query slot handles that became dirty since the previous notification.
        pub query_handles: Vec<u64>,
    }

    /// Stateful byte-erased query and mutation cache engine with built-in HTTP RPC transport.
    #[nv_hybrid_module(name = "Query", binding = "direct", impl = "rust")]
    pub trait QuerySpec {
        /// Creates a new query cache client configured with the built-in HTTP RPC transport.
        fn create_client(&self, config: QueryClientConfig) -> Result<QueryClientHandle, NvModStatus>;

        /// Closes and frees a query cache client created by `create_client`.
        fn destroy_client(&self, client: QueryClientHandle) -> Result<(), NvModStatus>;

        /// Returns the count of currently open query cache client handles.
        fn live_client_count(&self) -> u32;

        /// Subscribes to `(proc_name, arg_bytes)` with optional invalidation tags and query options,
        /// returning a packed slot handle.
        fn subscribe(
            &self,
            client: QueryClientHandle,
            proc_name: String,
            arg_bytes: Vec<u8>,
            tags: Vec<String>,
            opts: QueryOptions,
        ) -> Result<u64, NvModStatus>;

        /// Unsubscribes one enabled observer (`was_enabled = true`) from `slot_handle` so inactive
        /// slots can be garbage-collected. For observers that may have subscribed or transitioned
        /// with `enabled = false`, call `unsubscribe_with_enabled` with the observer's exact state.
        fn unsubscribe(&self, client: QueryClientHandle, slot_handle: u64) -> Result<(), NvModStatus>;

        /// Unsubscribes one observer from `slot_handle`, updating the slot's exact enabled
        /// subscriber refcount according to `was_enabled` regardless of unmount order.
        fn unsubscribe_with_enabled(
            &self,
            client: QueryClientHandle,
            slot_handle: u64,
            was_enabled: bool,
        ) -> Result<(), NvModStatus>;

        /// Adjusts `slot_handle`'s enabled subscriber refcount for an observer transitioning from
        /// `was_enabled` to `now_enabled` (idempotent no-op when `was_enabled == now_enabled`).
        fn adjust_slot_enabled(
            &self,
            client: QueryClientHandle,
            slot_handle: u64,
            was_enabled: bool,
            now_enabled: bool,
        ) -> Result<(), NvModStatus>;

        /// Reads the current snapshot of `slot_handle` from cache memory.
        fn read(&self, client: QueryClientHandle, slot_handle: u64) -> Result<QuerySnapshot, NvModStatus>;

        /// Returns whether the cached entry at `slot_handle` is currently stale or invalidated.
        fn is_stale(&self, client: QueryClientHandle, slot_handle: u64) -> Result<bool, NvModStatus>;

        /// Returns the number of currently occupied cache slots in `client`.
        fn live_slot_count(&self, client: QueryClientHandle) -> Result<u32, NvModStatus>;

        /// Fetches fresh data for `slot_handle` off-thread over the built-in HTTP RPC transport,
        /// deduplicating concurrent requests and supporting cooperative cancellation.
        async fn fetch(
            &self,
            client: QueryClientHandle,
            slot_handle: u64,
        ) -> Result<QuerySnapshot, NvModStatus>;

        /// Executes a mutation action procedure off-thread over the built-in HTTP RPC transport
        /// and applies any server-declared tag invalidations to `client`.
        async fn run_action(
            &self,
            client: QueryClientHandle,
            proc_name: String,
            arg_bytes: Vec<u8>,
        ) -> Result<Vec<u8>, NvModStatus>;

        /// Writes settled bytes directly into the cache slot for `(proc_name, arg_bytes)` and
        /// notifies subscribers via `slots_changed`.
        fn set_query_data(
            &self,
            client: QueryClientHandle,
            proc_name: String,
            arg_bytes: Vec<u8>,
            data_bytes: Vec<u8>,
        ) -> Result<(), NvModStatus>;

        /// Invalidates every query entry tagged with `tag`, returning the number of active handles invalidated.
        fn invalidate_tag(&self, client: QueryClientHandle, tag: String) -> Result<u32, NvModStatus>;

        /// Invalidates every query entry in `client`, returning the number of active handles invalidated.
        fn invalidate_all(&self, client: QueryClientHandle) -> Result<u32, NvModStatus>;

        /// Drops every cached entry in `client`, evicting inactive slots, clearing active slots,
        /// and cancelling all in-flight fetches.
        fn clear(&self, client: QueryClientHandle) -> Result<(), NvModStatus>;

        /// Serializes settled cache entries into a compact binary `NV0Q` v2 snapshot.
        fn dehydrate(&self, client: QueryClientHandle) -> Result<Vec<u8>, NvModStatus>;

        /// Restores cache entries from a compact binary `NV0Q` v2 snapshot, returning the hydrated count.
        fn hydrate(&self, client: QueryClientHandle, nv0q_bytes: Vec<u8>) -> Result<u32, NvModStatus>;

        /// Returns active stale or errored handles marked `refetch_on_focus`.
        fn on_focus(&self, client: QueryClientHandle) -> Result<Vec<u64>, NvModStatus>;

        /// Returns active stale or errored handles marked `refetch_on_reconnect`.
        fn on_reconnect(&self, client: QueryClientHandle) -> Result<Vec<u64>, NvModStatus>;

        /// Push event emitted whenever one or more cache slots settle, update, or invalidate.
        #[event]
        fn slots_changed(&self, ev: QueryDirtyEvent);
    }
}

pub use ffi::*;
