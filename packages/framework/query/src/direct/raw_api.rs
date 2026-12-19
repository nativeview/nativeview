//! Byte-erased raw-payload operations on [`QueryClient`] used by [`crate::direct::DirectQueryEngine`]
//! so foreign SDKs share the exact same 64-byte `QueryMeta` slab, `TagIndex`, `NV0Q` v2 codec,
//! stale-generation guards, and focus/reconnect logic without duplicating cache state.

use bytes::Bytes;
use nativeview_rpc::{ProcId, RawReply, ReplyKind, RpcStatus, Tag64, TransportError};

use crate::engine::{query_key_hash, run_side_effects, QueryClient, BODY_HASH_SEED};
use crate::slab::{
    pack_invalidation_version, QuerySlotId, RawErrorWire, FLAG_HAS_DATA, FLAG_HAS_ERROR,
    FLAG_HYDRATED, FLAG_IS_FETCHING, FLAG_IS_INVALIDATED, FLAG_REFETCH_ON_FOCUS,
    FLAG_REFETCH_ON_RECONNECT,
};
use crate::types::{FetchTicket, QueryHandle, QueryOptions};
use nativeview_hash::xxh64;

/// Packs `(slot_index, generation)` into a single non-zero `u64` wire handle.
#[inline]
pub(crate) const fn pack_handle(handle: QueryHandle) -> u64 {
    ((handle.slot.raw() as u64) << 32) | (handle.generation as u64)
}

/// Unpacks a `u64` wire handle back into a [`QueryHandle`].
#[inline]
pub(crate) const fn unpack_handle(raw: u64) -> QueryHandle {
    QueryHandle {
        slot: QuerySlotId((raw >> 32) as u32),
        generation: raw as u32,
    }
}

/// Byte-erased snapshot of a live cache slot.
#[derive(Debug, Clone)]
pub(crate) struct RawSlotSnapshot {
    pub has_data: bool,
    pub has_error: bool,
    pub is_fetching: bool,
    pub is_stale: bool,
    pub updated_at_ms: u64,
    pub data_bytes: Option<Bytes>,
    pub error: Option<RawErrorWire>,
}

impl<T, C> QueryClient<T, C> {
    /// Subscribes to `(proc_id, encoded_args)` with explicit tags and options, returning its slot handle.
    pub(crate) fn subscribe_raw(
        &self,
        proc_id: ProcId,
        encoded_args: Bytes,
        tags: &[Tag64],
        options: QueryOptions,
    ) -> QueryHandle {
        let key_hash = query_key_hash(proc_id, &encoded_args);
        let now_ms = self.inner.clock.now_ms();

        let (handle, waiters, tag_cb) = self.inner.state.with(|s| {
            let mut waiters = Vec::new();
            let mut interest_changed = false;
            let handle = if let Some(slot) = s.lookup_slot(proc_id, key_hash, &encoded_args) {
                let idx = slot.index();
                let meta = &mut s.metas[idx];
                if meta.subscriber_count == 0 {
                    meta.stale_time_ms = options.stale_time_ms;
                    meta.gc_time_ms = options.gc_time_ms;
                    if options.refetch_on_focus {
                        meta.flags |= FLAG_REFETCH_ON_FOCUS;
                    } else {
                        meta.flags &= !FLAG_REFETCH_ON_FOCUS;
                    }
                    if options.refetch_on_reconnect {
                        meta.flags |= FLAG_REFETCH_ON_RECONNECT;
                    } else {
                        meta.flags &= !FLAG_REFETCH_ON_RECONNECT;
                    }
                    s.payloads[idx].options = options;
                } else {
                    meta.stale_time_ms = meta.stale_time_ms.min(options.stale_time_ms);
                    meta.gc_time_ms = meta.gc_time_ms.max(options.gc_time_ms);
                    if options.refetch_on_focus {
                        meta.flags |= FLAG_REFETCH_ON_FOCUS;
                    }
                    if options.refetch_on_reconnect {
                        meta.flags |= FLAG_REFETCH_ON_RECONNECT;
                    }
                }
                if s.attach_slot_tags(slot, tags, false) {
                    interest_changed = true;
                }
                QueryHandle {
                    slot,
                    generation: s.metas[idx].slot_gen,
                }
            } else {
                let target_cap = self.inner.config.max_entries.saturating_sub(1);
                s.gc_sweep(now_ms, 16, target_cap, &mut waiters);
                s.insert_slot(
                    proc_id,
                    "",
                    key_hash,
                    encoded_args,
                    options,
                    tags,
                    false,
                    now_ms,
                )
            };
            if s.activate_slot(handle.slot) {
                interest_changed = true;
            }
            let tag_cb = interest_changed
                .then(|| s.tag_interest_cb.clone())
                .flatten();
            (handle, waiters, tag_cb)
        });
        run_side_effects(None, waiters);
        if let Some(cb) = tag_cb {
            cb();
        }
        handle
    }

    /// Reads the byte-erased snapshot of `handle`, or `None` if the handle is invalid/evicted.
    pub(crate) fn read_raw(&self, handle: QueryHandle) -> Option<RawSlotSnapshot> {
        let now_ms = self.inner.clock.now_ms();
        let grace = self.inner.config.hydration_grace_ms;
        self.inner.state.with(|s| {
            if !s.is_live(handle) {
                return None;
            }
            let idx = handle.slot.index();
            let meta = s.metas[idx];
            let payload = &s.payloads[idx];
            Some(RawSlotSnapshot {
                has_data: meta.has_data(),
                has_error: meta.has_error(),
                is_fetching: meta.is_fetching(),
                is_stale: meta.is_stale(now_ms, s.wildcard_epoch, grace),
                updated_at_ms: u64::try_from(meta.updated_at_ms.max(0)).unwrap_or(0),
                data_bytes: payload.raw_response.clone(),
                error: payload.raw_error.clone(),
            })
        })
    }

    /// Zero-allocation freshness check for a live `handle`.
    pub(crate) fn is_stale_raw(&self, handle: QueryHandle) -> Option<bool> {
        let now_ms = self.inner.clock.now_ms();
        let grace = self.inner.config.hydration_grace_ms;
        self.inner.state.with(|s| {
            if !s.is_live(handle) {
                return None;
            }
            let meta = s.metas[handle.slot.index()];
            Some(meta.is_stale(now_ms, s.wildcard_epoch, grace))
        })
    }

    /// Directly writes confirmed opaque bytes into the cache slot for `(proc_id, encoded_args)`.
    pub(crate) fn set_query_data_raw(
        &self,
        proc_id: ProcId,
        encoded_args: Bytes,
        raw_body: Bytes,
    ) -> QueryHandle {
        let raw_hash = xxh64(&raw_body, BODY_HASH_SEED);
        let key_hash = query_key_hash(proc_id, &encoded_args);
        let now_ms = self.inner.clock.now_ms();

        let (handle, wake, waiters, sync_payload) = self.inner.state.with(|s| {
            let mut waiters = Vec::new();
            let handle = if let Some(slot) = s.lookup_slot(proc_id, key_hash, &encoded_args) {
                let idx = slot.index();
                QueryHandle {
                    slot,
                    generation: s.metas[idx].slot_gen,
                }
            } else {
                let target_cap = self.inner.config.max_entries.saturating_sub(1);
                s.gc_sweep(now_ms, 16, target_cap, &mut waiters);
                s.insert_slot(
                    proc_id,
                    "",
                    key_hash,
                    encoded_args,
                    self.inner.config.default_options,
                    &[],
                    false,
                    now_ms,
                )
            };
            let idx = handle.slot.index();
            s.clear_stream_pending(
                idx,
                FLAG_HAS_ERROR | FLAG_IS_INVALIDATED | FLAG_IS_FETCHING | FLAG_HYDRATED,
            );
            let meta = &mut s.metas[idx];
            meta.fetch_gen = meta.fetch_gen.wrapping_add(1).max(1);
            let new_fetch_gen = meta.fetch_gen;
            meta.updated_at_ms = i64::try_from(now_ms).unwrap_or(i64::MAX);
            meta.invalidated_epoch = s.wildcard_epoch;
            meta.flags |= FLAG_HAS_DATA;

            let payload = &mut s.payloads[idx];
            waiters.append(&mut payload.in_flight_waiters);
            payload.raw_response = Some(raw_body);
            payload.raw_body_hash = raw_hash;
            payload.raw_error = None;
            payload.committed = None;
            payload.committed_error = None;
            payload.record_commit(pack_invalidation_version(s.wildcard_epoch, new_fetch_gen));
            let wake = s.mark_dirty(handle.slot);
            let sync_payload = crate::sync::prepare_slot_sync_emit(s, handle.slot, now_ms);
            (handle, wake, waiters, sync_payload)
        });
        run_side_effects(wake, waiters);
        if let Some((cb, emit)) = sync_payload {
            emit.dispatch(&cb, i64::try_from(now_ms).unwrap_or(i64::MAX));
        }
        handle
    }

    /// Starts a byte-erased fetch on `handle`, returning `(ticket, proc_id, encoded_args)`.
    pub(crate) fn begin_fetch_raw(&self, handle: QueryHandle) -> Option<(FetchTicket, ProcId, Bytes)> {
        let (out, wake) = self.inner.state.with(|s| {
            if !s.is_live(handle) {
                return (None, None);
            }
            let idx = handle.slot.index();
            let meta = &mut s.metas[idx];
            if meta.is_fetching() {
                return (None, None);
            }
            meta.flags |= FLAG_IS_FETCHING;
            let ticket = FetchTicket {
                handle,
                fetch_gen: meta.fetch_gen,
                wildcard_epoch: s.wildcard_epoch,
            };
            let proc_id = meta.proc_id;
            let args = s.payloads[idx].encoded_args.clone();
            let wake = s.mark_dirty(handle.slot);
            (Some((ticket, proc_id, args)), wake)
        });
        if let Some(cb) = wake {
            cb();
        }
        out
    }

    /// Commits a byte-erased HTTP RPC reply or transport error for `ticket` (ignoring stale
    /// tickets whose `fetch_gen` or `wildcard_epoch` advanced mid-flight).
    pub(crate) fn complete_fetch_raw(
        &self,
        ticket: FetchTicket,
        result: Result<RawReply, TransportError>,
    ) {
        let now_ms = self.inner.clock.now_ms();
        let (wake, waiters) = self.inner.state.with(|s| {
            if !s.is_live(ticket.handle) {
                return (None, Vec::new());
            }
            let idx = ticket.handle.slot.index();
            let meta = &mut s.metas[idx];
            if meta.fetch_gen != ticket.fetch_gen || s.wildcard_epoch != ticket.wildcard_epoch {
                meta.flags &= !FLAG_IS_FETCHING;
                let waiters = core::mem::take(&mut s.payloads[idx].in_flight_waiters);
                let wake = s.mark_dirty(ticket.handle.slot);
                return (wake, waiters);
            }
            s.clear_stream_pending(idx, FLAG_IS_FETCHING | FLAG_IS_INVALIDATED | FLAG_HYDRATED);
            let meta = &mut s.metas[idx];
            meta.updated_at_ms = i64::try_from(now_ms).unwrap_or(i64::MAX);
            meta.invalidated_epoch = s.wildcard_epoch;
            let payload = &mut s.payloads[idx];
            let waiters = core::mem::take(&mut payload.in_flight_waiters);
            match result {
                Ok(reply) => match reply.kind {
                    ReplyKind::Ok => {
                        let body_hash = xxh64(&reply.body, BODY_HASH_SEED);
                        meta.flags |= FLAG_HAS_DATA;
                        meta.flags &= !FLAG_HAS_ERROR;
                        payload.raw_response = Some(reply.body);
                        payload.raw_body_hash = body_hash;
                        payload.raw_error = None;
                        payload.committed = None;
                        payload.committed_error = None;
                    }
                    ReplyKind::Domain | ReplyKind::FormValidation => {
                        meta.flags |= FLAG_HAS_ERROR;
                        payload.raw_error = Some(RawErrorWire::Domain {
                            status: RpcStatus::from_http_status(reply.http_status) as u8,
                            body: reply.body,
                        });
                        payload.committed_error = None;
                    }
                    ReplyKind::Protocol => {
                        let status = RpcStatus::from_http_status(reply.http_status);
                        let msg = core::str::from_utf8(&reply.body)
                            .unwrap_or(status.code_str());
                        meta.flags |= FLAG_HAS_ERROR;
                        payload.raw_error = Some(RawErrorWire::from_protocol(status, msg));
                        payload.committed_error = None;
                    }
                },
                Err(terr) => {
                    meta.flags |= FLAG_HAS_ERROR;
                    payload.raw_error = RawErrorWire::from_transport(&terr).or_else(|| {
                        Some(RawErrorWire::from_protocol(
                            RpcStatus::Internal,
                            "cancelled",
                        ))
                    });
                    payload.committed_error = None;
                }
            }
            payload.record_commit(pack_invalidation_version(s.wildcard_epoch, meta.fetch_gen));
            let wake = s.mark_dirty(ticket.handle.slot);
            (wake, waiters)
        });
        run_side_effects(wake, waiters);
    }

    /// Drains dirty packed `u64` handles for EXT-3 `slots_changed` event emission.
    pub(crate) fn drain_dirty_packed_handles(&self) -> Vec<u64> {
        let mut out = Vec::new();
        self.inner.state.with(|s| {
            for slot in s.dirty_slots.drain(..) {
                let meta = &mut s.metas[slot.index()];
                meta.flags &= !crate::slab::FLAG_IN_DIRTY_QUEUE;
                if !meta.is_free() {
                    out.push(pack_handle(QueryHandle {
                        slot,
                        generation: meta.slot_gen,
                    }));
                }
            }
        });
        out
    }
}
