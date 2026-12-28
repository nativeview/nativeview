//! Core handles, shared ownership aliases (`Arc` native / `Rc` wasm32), `Clock`, `QueryOptions`,
//! `QuerySnapshot`, and zero-dependency identity hasher for pre-hashed `XXH64` keys.

use core::any::Any;
use core::hash::{BuildHasher, Hasher};
use core::sync::atomic::{AtomicU64, Ordering};

use nativeview_rpc::{MaybeSend, MaybeSync, RpcError};

use crate::slab::QuerySlotId;

/// Reference-counted shared pointer (`Arc<T>` on native, `Rc<T>` on `wasm32`).
#[cfg(not(target_arch = "wasm32"))]
pub type Shared<T> = std::sync::Arc<T>;

/// Reference-counted shared pointer (`Arc<T>` on native, `Rc<T>` on `wasm32`).
#[cfg(target_arch = "wasm32")]
pub type Shared<T> = std::rc::Rc<T>;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) type WeakShared<T> = std::sync::Weak<T>;

#[cfg(target_arch = "wasm32")]
pub(crate) type WeakShared<T> = std::rc::Weak<T>;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) type SharedAny = std::sync::Arc<dyn Any + Send + Sync>;

#[cfg(target_arch = "wasm32")]
pub(crate) type SharedAny = std::rc::Rc<dyn Any>;

#[inline]
pub(crate) fn into_shared_any<T: MaybeSend + MaybeSync + 'static>(val: T) -> SharedAny {
    Shared::new(val)
}

#[inline]
pub(crate) fn downcast_shared<T: MaybeSend + MaybeSync + 'static>(
    any: &SharedAny,
) -> Option<Shared<T>> {
    Shared::clone(any).downcast::<T>().ok()
}

/// Generational handle identifying a live slot in [`crate::QueryClient`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct QueryHandle {
    /// Dense slab slot index.
    pub slot: QuerySlotId,
    /// Slot generation counter detecting recycled slots.
    pub generation: u32,
}

/// Monotonic identifier for a single in-flight mutation / optimistic patch layer.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MutationId(pub u64);

/// Token returned by `begin_fetch` and passed back to `complete_fetch` to guard against stale
/// out-of-order responses, recycled slots, or wildcard invalidations that occurred mid-flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FetchTicket {
    /// Target cache slot handle.
    pub handle: QueryHandle,
    /// Per-slot fetch generation captured when the fetch started.
    pub fetch_gen: u32,
    /// Global wildcard invalidation epoch captured when the fetch started.
    pub wildcard_epoch: u32,
}

/// Operating mode of a [`crate::QueryClient`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum QueryMode {
    /// Normal interactive client: subscribes, deduplicates, fetches, and refetches on invalidation.
    #[default]
    Client = 0,
    /// Server-side render mode: plain `use_query` reads prefetched/seeded cache slots synchronously
    /// and never auto-fetches during render; explicit `prefetch` and `.suspend()` trigger
    /// deduplicated single-shot I/O.
    Ssr = 1,
}

/// Per-query freshness, GC, retry, and refetch options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueryOptions {
    /// How long cached data remains fresh in milliseconds before background revalidation (`0` =
    /// always stale-while-revalidate on remount).
    pub stale_time_ms: u32,
    /// How long an inactive slot (`subscriber_count == 0`) stays cached before GC eviction
    /// (default: 5 minutes = `300_000` ms).
    pub gc_time_ms: u32,
    /// Maximum automatic retry attempts for transient query errors (`Network`, `Timeout`, `429`,
    /// `503`, `408`). Actions NEVER auto-retry. Default: `3`.
    pub max_retries: u8,
    /// Base exponential backoff delay in milliseconds (default: `250` ms, capped at 30 s).
    pub retry_base_delay_ms: u32,
    /// Refetch when stale/errored and the window regains focus (default: `true`).
    pub refetch_on_focus: bool,
    /// Refetch when stale/errored and network connectivity returns (default: `true`).
    pub refetch_on_reconnect: bool,
    /// When `true`, UI hooks keep showing the previous key's data while a new key loads.
    pub keep_previous_data: bool,
    /// When `false`, the query stays idle and does not automatically fetch until enabled (default: `true`).
    pub enabled: bool,
    /// Optional periodic background refetch interval in milliseconds (`None` or `Some(0)` disables
    /// polling). Honored by reactive client hooks while mounted and enabled.
    pub poll_interval_ms: Option<u64>,
}

impl Default for QueryOptions {
    #[inline]
    fn default() -> Self {
        Self {
            stale_time_ms: 0,
            gc_time_ms: 300_000,
            max_retries: 3,
            retry_base_delay_ms: 250,
            refetch_on_focus: true,
            refetch_on_reconnect: true,
            keep_previous_data: false,
            enabled: true,
            poll_interval_ms: None,
        }
    }
}

impl QueryOptions {
    /// Sets how long cached data stays fresh in milliseconds before background revalidation.
    #[inline]
    pub const fn stale_time_ms(mut self, ms: u32) -> Self {
        self.stale_time_ms = ms;
        self
    }

    /// Sets how long an inactive query slot remains cached before GC eviction.
    #[inline]
    pub const fn gc_time_ms(mut self, ms: u32) -> Self {
        self.gc_time_ms = ms;
        self
    }

    /// Sets the maximum number of automatic retries on transient query errors.
    #[inline]
    pub const fn max_retries(mut self, retries: u8) -> Self {
        self.max_retries = retries;
        self
    }

    /// Sets the base exponential backoff delay in milliseconds for retries.
    #[inline]
    pub const fn retry_base_delay_ms(mut self, ms: u32) -> Self {
        self.retry_base_delay_ms = ms;
        self
    }

    /// Enables or disables automatic refetching on window focus when stale or errored.
    #[inline]
    pub const fn refetch_on_focus(mut self, enabled: bool) -> Self {
        self.refetch_on_focus = enabled;
        self
    }

    /// Enables or disables automatic refetching when network connectivity returns.
    #[inline]
    pub const fn refetch_on_reconnect(mut self, enabled: bool) -> Self {
        self.refetch_on_reconnect = enabled;
        self
    }

    /// Enables or disables retaining the previous key's data while a new key loads.
    #[inline]
    pub const fn keep_previous_data(mut self, enabled: bool) -> Self {
        self.keep_previous_data = enabled;
        self
    }

    /// Enables or disables automatic fetching for this query (defaults to `true`).
    ///
    /// When `false`, dependent queries remain idle on mount and across key rebinds without
    /// issuing network fetches until transitioned to `true`.
    #[inline]
    pub const fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Sets an opt-in periodic refetch interval in milliseconds (`None` or `Some(0)` disables
    /// polling).
    #[inline]
    pub const fn poll_interval_ms(mut self, ms: Option<u64>) -> Self {
        self.poll_interval_ms = match ms {
            Some(0) | None => None,
            Some(v) => Some(v),
        };
        self
    }

    /// Computes exponential retry backoff delay for `attempt` (`0`-based), capped at 30 seconds.
    #[inline]
    pub const fn retry_delay_ms(self, attempt: u8) -> u32 {
        let shift = if attempt > 10 { 10 } else { attempt };
        let base = self.retry_base_delay_ms as u64;
        let scaled = base.saturating_mul(1u64 << shift);
        if scaled > 30_000 {
            30_000
        } else {
            scaled as u32
        }
    }
}

/// Top-level configuration for [`crate::QueryClient`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueryClientConfig {
    /// Default per-query freshness, GC, retry, and refetch options.
    pub default_options: QueryOptions,
    /// Hard maximum cached query slots before evicting oldest inactive entries (default: `1024`).
    pub max_entries: usize,
    /// Grace window in milliseconds during which hydrated SSR entries remain fresh even when
    /// `QueryOptions::stale_time_ms == 0`, preventing an immediate duplicate fetch on mount while
    /// still expiring cleanly afterward (default: `5_000` ms).
    pub hydration_grace_ms: u32,
    /// Operating mode (`Client` vs `Ssr`).
    pub mode: QueryMode,
}

impl Default for QueryClientConfig {
    #[inline]
    fn default() -> Self {
        Self {
            default_options: QueryOptions::default(),
            max_entries: 1024,
            hydration_grace_ms: 5_000,
            mode: QueryMode::Client,
        }
    }
}

/// Point-in-time typed view of a query slot (zero data clones via [`Shared<T>`]).
#[derive(Debug, PartialEq, Eq)]
pub struct QuerySnapshot<T, E> {
    /// Latest visible data (optimistic overlay if active, otherwise server-committed data).
    pub data: Option<Shared<T>>,
    /// Latest committed error, if the last fetch failed.
    pub error: Option<Shared<RpcError<E>>>,
    /// `true` while a network fetch is currently in flight for this slot.
    pub is_fetching: bool,
    /// True when the slot was seeded as `StreamPending` by an SSR shell and is awaiting its
    /// out-of-order streaming hydration chunk (or [`crate::QueryClient::finish_ssr_stream`]).
    pub is_stream_pending: bool,
    /// `true` when the slot is invalidated, missing data, or past `stale_time_ms`.
    pub is_stale: bool,
    /// `true` when explicitly invalidated by tag, handle, or wildcard epoch bump.
    pub is_invalidated: bool,
    /// Monotonic version bumped on every observable change to this slot.
    pub data_version: u32,
    /// Monotonic invalidation identity (`(wildcard_epoch << 32) | fetch_gen`). Advances ONLY on
    /// tag/wildcard invalidation, `set_query_data`, or hydration — never on fetch start, error, or
    /// cancellation — allowing reactive hooks to trigger at most one refetch per invalidation.
    pub invalidation_version: u64,
    /// Monotonic committed-state sequence counter. Advances on every data or error commit (fetch,
    /// `set_query_data`, hydration) and never on cancellation or invalidation, allowing reactive
    /// hooks waiting on an external fetch to distinguish settled completion from cancellation even
    /// when `stale_time_ms == 0`.
    pub completed_seq: u32,
    /// Invalidation version (`(wildcard_epoch << 32) | fetch_gen`) answered by the most recent
    /// data or error commit (`0` before the first commit, or on evicted/mismatched handles).
    /// Allows reactive hooks to avoid re-fetching an invalidation already answered by an error
    /// commit while still refetching any invalidation that arrives afterward.
    pub completed_invalidation_version: u64,
    /// Number of active rebaseable optimistic layers stacked on this slot (`0` when settled).
    pub optimistic_count: u32,
}

impl<T, E> QuerySnapshot<T, E> {
    /// Returns an empty pending snapshot before the first fetch settles.
    #[inline]
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            data: None,
            error: None,
            is_fetching: false,
            is_stream_pending: false,
            is_stale: true,
            is_invalidated: false,
            data_version: 0,
            invalidation_version: 0,
            completed_seq: 0,
            completed_invalidation_version: 0,
            optimistic_count: 0,
        }
    }
}

impl<T, E> Clone for QuerySnapshot<T, E> {
    fn clone(&self) -> Self {
        Self {
            data: self.data.as_ref().map(Shared::clone),
            error: self.error.as_ref().map(Shared::clone),
            is_fetching: self.is_fetching,
            is_stream_pending: self.is_stream_pending,
            is_stale: self.is_stale,
            is_invalidated: self.is_invalidated,
            data_version: self.data_version,
            invalidation_version: self.invalidation_version,
            completed_seq: self.completed_seq,
            completed_invalidation_version: self.completed_invalidation_version,
            optimistic_count: self.optimistic_count,
        }
    }
}

impl<T, E> QuerySnapshot<T, E> {
    /// Returns `true` when one or more rebaseable optimistic layers are active on this slot.
    #[inline]
    pub const fn is_optimistic(&self) -> bool {
        self.optimistic_count > 0
    }

    /// True before the first successful value or error has arrived.
    #[inline]
    pub fn is_pending(&self) -> bool {
        self.data.is_none() && self.error.is_none()
    }

    /// Returns `true` when cached or optimistic data is available (`data.is_some()`).
    #[inline]
    pub fn is_success(&self) -> bool {
        self.data.is_some()
    }

    /// Returns `true` when an error is recorded on this slot (`error.is_some()`).
    #[inline]
    pub fn is_error(&self) -> bool {
        self.error.is_some()
    }
}

/// Monotonic millisecond clock seam for freshness, GC, and deterministic tests.
pub trait Clock: MaybeSend + MaybeSync + 'static {
    /// Returns the current monotonic timestamp in milliseconds.
    fn now_ms(&self) -> u64;
}

/// Monotonic system clock backed by `std::time::Instant` on native targets.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug)]
pub struct SystemClock {
    origin: std::time::Instant,
}

#[cfg(not(target_arch = "wasm32"))]
impl SystemClock {
    /// Creates a new monotonic clock anchored at `Instant::now()`.
    #[inline]
    pub fn new() -> Self {
        Self {
            origin: std::time::Instant::now(),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Default for SystemClock {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Clock for SystemClock {
    #[inline]
    fn now_ms(&self) -> u64 {
        u64::try_from(self.origin.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}

/// Wall-clock epoch millisecond [`Clock`] backed by `std::time::SystemTime` on native targets.
///
/// Recommended when using offline query persistence across process restarts so `saved_at_ms`
/// timestamps remain comparable across boots.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Default, Clone, Copy)]
pub struct WallClock;

#[cfg(not(target_arch = "wasm32"))]
impl WallClock {
    /// Creates a new Unix-epoch wall clock.
    #[inline]
    pub const fn new() -> Self {
        Self
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Clock for WallClock {
    #[inline]
    fn now_ms(&self) -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
    }
}


/// Deterministic controllable clock for zero-sleep unit & property tests.
#[derive(Debug, Default)]
pub struct ManualClock {
    now_ms: AtomicU64,
}

impl ManualClock {
    /// Creates a controllable test clock starting at `initial_ms`.
    #[inline]
    pub const fn new(initial_ms: u64) -> Self {
        Self {
            now_ms: AtomicU64::new(initial_ms),
        }
    }

    /// Sets the simulated clock timestamp to `ms`.
    #[inline]
    pub fn set(&self, ms: u64) {
        self.now_ms.store(ms, Ordering::Relaxed);
    }

    /// Advances the simulated clock by `delta_ms` and returns the new timestamp.
    #[inline]
    pub fn advance(&self, delta_ms: u64) -> u64 {
        self.now_ms
            .fetch_add(delta_ms, Ordering::Relaxed)
            .saturating_add(delta_ms)
    }
}

impl Clock for ManualClock {
    #[inline]
    fn now_ms(&self) -> u64 {
        self.now_ms.load(Ordering::Relaxed)
    }
}

/// Pass-through identity hasher for pre-hashed `XXH64` keys (`u64`, `Tag64`, `ProcId`).
#[derive(Default)]
pub(crate) struct IdentityHasher(u64);

impl Hasher for IdentityHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        self.0 = nativeview_hash::xxh64(bytes, 0);
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = i;
    }
}

#[derive(Default, Clone, Copy)]
pub(crate) struct IdentityBuildHasher;

impl BuildHasher for IdentityBuildHasher {
    type Hasher = IdentityHasher;

    #[inline]
    fn build_hasher(&self) -> Self::Hasher {
        IdentityHasher(0)
    }
}
