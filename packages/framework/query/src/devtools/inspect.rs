//! Read-only cache inspection snapshots on [`QueryClient`] / [`crate::ErasedQueryClient`]
//! (`devtools` feature).

use nativeview_rpc::{ProcId, Tag64};

use crate::engine::{run_side_effects, QueryClient};
use crate::slab::{QueryMeta, QuerySlotId, FLAG_SUBSCRIBED_ALL};
use crate::types::QueryHandle;

/// High-level lifecycle classification of a live cache entry for DevTools inspection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QueryEntryState {
    /// Cached data is settled and fresh (within `stale_time_ms` and not invalidated).
    Fresh,
    /// Cached data is present but past `stale_time_ms` or explicitly invalidated.
    Stale,
    /// A network fetch or streaming SSR chunk is currently in flight.
    Fetching,
    /// The most recent commit recorded an error (and no fetch is currently in flight).
    Error,
    /// Slot exists with no committed data or error yet (and no fetch is currently in flight).
    Pending,
}

impl QueryEntryState {
    /// Returns the canonical human-readable state label.
    #[must_use]
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fresh => "Fresh",
            Self::Stale => "Stale",
            Self::Fetching => "Fetching",
            Self::Error => "Error",
            Self::Pending => "Pending",
        }
    }
}

/// Point-in-time read-only diagnostic snapshot of one live query cache slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryEntrySnapshot {
    /// Generational cache handle for targeted invalidation.
    pub handle: QueryHandle,
    /// Packed 64-bit stable handle identifier (`(generation << 32) | slot`).
    pub handle_id: u64,
    /// Procedure wire name (or hex fallback when hydrated without name).
    pub procedure: String,
    /// Deterministic 64-bit procedure identifier.
    pub proc_id: ProcId,
    /// Pre-computed `xxh64` key hash of `(proc_id, encoded_args)`.
    pub key_hash: u64,
    /// Current lifecycle state (`Fresh` / `Stale` / `Fetching` / `Error` / `Pending`).
    pub state: QueryEntryState,
    /// Number of active mounted observers subscribed to this slot.
    pub observers: u32,
    /// Total number of fetches started on this slot since creation/reuse.
    pub fetch_count: u32,
    /// Number of active rebaseable optimistic layers stacked on this slot.
    pub optimistic_layers: usize,
    /// Milliseconds elapsed since the last data/error commit (`0` while pending).
    pub age_ms: u64,
    /// Configured `stale_time_ms` freshness window for this slot.
    pub stale_time_ms: u32,
    /// `true` when explicitly invalidated by tag, handle, or wildcard epoch bump.
    pub is_invalidated: bool,
    /// Cache tags attached to this slot in the inverted `TagIndex`.
    pub tags: Vec<Tag64>,
    /// `true` if this slot overflowed its tag sink and subscribes to wildcard `*` invalidations.
    pub subscribed_all: bool,
}

/// Aggregate cache counters and per-entry snapshot list captured in one lock acquisition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryCacheSnapshot {
    /// Current clock timestamp in milliseconds at capture time.
    pub now_ms: u64,
    /// Active wildcard invalidation epoch.
    pub wildcard_epoch: u32,
    /// Total live (non-free) query cache slots.
    pub total: usize,
    /// Number of entries in [`QueryEntryState::Fresh`].
    pub fresh: usize,
    /// Number of entries in [`QueryEntryState::Stale`].
    pub stale: usize,
    /// Number of entries in [`QueryEntryState::Fetching`].
    pub fetching: usize,
    /// Number of entries in [`QueryEntryState::Error`].
    pub error: usize,
    /// Number of entries in [`QueryEntryState::Pending`].
    pub pending: usize,
    /// Number of active slots with `observers > 0`.
    pub active: usize,
    /// Snapshot of every live cache entry in dense slot order.
    pub entries: Vec<QueryEntrySnapshot>,
}

/// Packs a [`QueryHandle`] into a single wire-friendly 64-bit identifier.
#[must_use]
#[inline]
pub const fn pack_query_handle_id(handle: QueryHandle) -> u64 {
    ((handle.generation as u64) << 32) | (handle.slot.raw() as u64)
}

/// Unpacks a 64-bit handle identifier created by [`pack_query_handle_id`].
#[must_use]
#[inline]
pub const fn unpack_query_handle_id(handle_id: u64) -> QueryHandle {
    QueryHandle {
        slot: QuerySlotId(handle_id as u32),
        generation: (handle_id >> 32) as u32,
    }
}

fn classify_entry_state(
    meta: QueryMeta,
    now_ms: u64,
    wildcard_epoch: u32,
    hydration_grace_ms: u32,
) -> QueryEntryState {
    if meta.is_fetching() {
        QueryEntryState::Fetching
    } else if meta.has_error() {
        QueryEntryState::Error
    } else if !meta.has_data() {
        QueryEntryState::Pending
    } else if meta.is_stale(now_ms, wildcard_epoch, hydration_grace_ms) {
        QueryEntryState::Stale
    } else {
        QueryEntryState::Fresh
    }
}

impl<T, C> QueryClient<T, C> {
    /// Returns a read-only list of all live cache entries with their current state, observers,
    /// fetch count, optimistic layers, age, and attached [`Tag64`]s.
    #[must_use]
    pub fn inspect_entries(&self) -> Vec<QueryEntrySnapshot> {
        self.inspect_cache().entries
    }

    /// Captures aggregate cache stats and all live [`QueryEntrySnapshot`]s atomically in a single
    /// lock acquisition.
    #[must_use]
    pub fn inspect_cache(&self) -> QueryCacheSnapshot {
        let now_ms = self.inner.clock.now_ms();
        let grace = self.inner.config.hydration_grace_ms;

        self.inner.state.with(|s| {
            let mut entries = Vec::with_capacity(s.live_count);
            let mut fresh = 0usize;
            let mut stale = 0usize;
            let mut fetching = 0usize;
            let mut error = 0usize;
            let mut pending = 0usize;

            for (idx, &meta) in s.metas.iter().enumerate() {
                if meta.is_free() {
                    continue;
                }
                let payload = &s.payloads[idx];
                let handle = QueryHandle {
                    slot: QuerySlotId(idx as u32),
                    generation: meta.slot_gen,
                };
                let state = classify_entry_state(meta, now_ms, s.wildcard_epoch, grace);
                match state {
                    QueryEntryState::Fresh => fresh += 1,
                    QueryEntryState::Stale => stale += 1,
                    QueryEntryState::Fetching => fetching += 1,
                    QueryEntryState::Error => error += 1,
                    QueryEntryState::Pending => pending += 1,
                }
                let procedure = if payload.proc_name.is_empty() {
                    format!("proc:0x{:016x}", meta.proc_id.raw())
                } else {
                    payload.proc_name.to_owned()
                };
                let age_ms = if meta.has_data() || meta.has_error() {
                    let updated = u64::try_from(meta.updated_at_ms).unwrap_or(0);
                    now_ms.saturating_sub(updated)
                } else {
                    0
                };
                let mut tags = Vec::new();
                s.tags.collect_tags_for_slot(meta.first_tag_edge, &mut tags);

                entries.push(QueryEntrySnapshot {
                    handle,
                    handle_id: pack_query_handle_id(handle),
                    procedure,
                    proc_id: meta.proc_id,
                    key_hash: meta.args_hash,
                    state,
                    observers: meta.subscriber_count,
                    fetch_count: payload.fetch_count,
                    optimistic_layers: payload.optimistic_layers.len(),
                    age_ms,
                    stale_time_ms: meta.stale_time_ms,
                    is_invalidated: meta.is_invalidated(s.wildcard_epoch),
                    tags,
                    subscribed_all: (meta.flags & FLAG_SUBSCRIBED_ALL) != 0,
                });
            }

            QueryCacheSnapshot {
                now_ms,
                wildcard_epoch: s.wildcard_epoch,
                total: entries.len(),
                fresh,
                stale,
                fetching,
                error,
                pending,
                active: s.active_slots.len(),
                entries,
            }
        })
    }

    /// Invalidates one live cache slot identified by its packed `handle_id`, returning `true` if
    /// the slot was live and invalidated.
    pub fn invalidate_handle_id(&self, handle_id: u64) -> bool {
        let handle = unpack_query_handle_id(handle_id);
        let now_i64 = i64::try_from(self.inner.clock.now_ms()).unwrap_or(i64::MAX);
        let (touched, wake, waiters) = self.inner.state.with(|s| {
            let mut waiters = Vec::new();
            if s.is_live(handle) {
                s.invalidate_slot(handle.slot, now_i64, None, &mut waiters);
                (true, s.wake_cb.clone(), waiters)
            } else {
                (false, None, waiters)
            }
        });
        run_side_effects(wake, waiters);
        touched
    }
}
