//! Multi-tab query cache synchronization over binary `NVQB` v1 packets.
//!
//! Attaching a [`QuerySyncBridge`] (via [`QuerySyncBridge::attach`] or
//! [`QueryClient::attach_sync`]) broadcasts local `invalidate_tags`, `invalidate_all`,
//! `remove_query`, and settled `Ok` query commits across sibling tabs/clients while:
//! - Adding zero allocations on the hot read path and a single `Option::is_some()` check on write
//!   paths when unattached.
//! - Suppressing self-echo via `sender_id` + active-bridge token validation AND suppressing
//!   re-broadcast when applying incoming remote packets (zero ping-pong loops).
//! - Guarding remote `QuerySettled` updates against clock skew, stale timestamps, newer local
//!   invalidations, active in-flight fetches, and uncommitted local optimistic patch layers.

mod codec;
mod transport;

use core::sync::atomic::{AtomicU64, Ordering};

use bytes::Bytes;
use nativeview_hash::xxh64;
use nativeview_rpc::{
    encode_args, CodecError, MaybeSend, MaybeSync, ProcId, Procedure, Query, RpcCodec, Tag64,
    Transport,
};

pub use self::codec::{
    decode_sync_packet, encode_sync_packet, with_encoded_sync_packet, SyncError, SyncMessage,
    SyncMessageRef, SyncPacket, MAX_SYNC_ARGS_BYTES, MAX_SYNC_PACKET_BYTES, MAX_SYNC_TAGS,
    NVQB_HEADER_BYTES, NVQB_MAGIC, NVQB_VERSION, SYNC_STACK_BUF_BYTES,
};
use self::codec::{decode_sync_packet_view, SyncMessageView};
pub use self::transport::{
    MemoryBroadcastBus, QuerySyncTransport, SyncMessageCallback, SyncSubscription,
};

use crate::engine::{
    query_key_hash, run_side_effects, QueryClient, QueryClientInner, BODY_HASH_SEED,
};
use crate::hydrate::{decode_hydration_entries, dehydrate_slot_ok_in_state, HydratedPayload};
use crate::slab::{
    pack_invalidation_version, DeferredDrops, QuerySlotId, FLAG_HAS_DATA, FLAG_HAS_ERROR,
    FLAG_HYDRATED, FLAG_IS_FETCHING, FLAG_IS_INVALIDATED,
};
pub use crate::state::RemoteClearCallback;
use crate::state::{CacheState, WakeCallback};
use crate::types::{Shared, WeakShared};

/// Maximum allowed future clock skew (5 seconds) for incoming remote `QuerySettled` packets.
///
/// Packets with `sent_at_ms < 0` or `sent_at_ms > now_ms + MAX_SYNC_FUTURE_SKEW_MS` are rejected
/// with [`SyncError::ClockSkew`]; accepted packets clamp stored `updated_at_ms` to `now_ms`.
pub const MAX_SYNC_FUTURE_SKEW_MS: i64 = 5_000;

const SENDER_ID_SEED: u64 = 0x4E56_5142_5345_4E44; // "NVQBSEND"
static NEXT_SENDER_SEQ: AtomicU64 = AtomicU64::new(1);

/// Internal callback invoked strictly outside `CacheLock` to broadcast local cache mutations.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) type SyncEventCallback =
    std::sync::Arc<dyn Fn(i64, SyncMessageRef<'_>) + Send + Sync + 'static>;

/// Internal callback invoked strictly outside `CacheLock` to broadcast local cache mutations.
#[cfg(target_arch = "wasm32")]
pub(crate) type SyncEventCallback = std::rc::Rc<dyn Fn(i64, SyncMessageRef<'_>) + 'static>;

/// Deferred post-lock sync payload for a settled slot, falling back to `RemoveSlot` or
/// `InvalidateAll` if the slot exceeds `NV0Q` limits so sibling tabs never drift silently.
pub(crate) enum SlotSyncEmit {
    QuerySettled(Vec<u8>),
    FallbackRemove { proc_id: ProcId, encoded_args: Bytes },
    FallbackInvalidateAll,
}

impl SlotSyncEmit {
    pub(crate) fn dispatch(&self, cb: &SyncEventCallback, sent_at_ms: i64) {
        match self {
            Self::QuerySettled(nv0q) => cb(sent_at_ms, SyncMessageRef::QuerySettled(nv0q)),
            Self::FallbackRemove {
                proc_id,
                encoded_args,
            } => cb(
                sent_at_ms,
                SyncMessageRef::RemoveSlot {
                    proc_id: *proc_id,
                    encoded_args,
                },
            ),
            Self::FallbackInvalidateAll => cb(sent_at_ms, SyncMessageRef::InvalidateAll),
        }
    }
}

/// Captures the sync callback and encoded payload for a settled `Ok` slot while `CacheState` is
/// locked, returning `None` with zero allocations when no sync bridge is attached.
pub(crate) fn prepare_slot_sync_emit(
    s: &CacheState,
    slot: QuerySlotId,
    now_ms: u64,
) -> Option<(SyncEventCallback, SlotSyncEmit)> {
    let cb = s.sync_cb.clone()?;
    let idx = slot.index();
    let emit = match dehydrate_slot_ok_in_state(s, slot, now_ms)? {
        Ok(bytes) => SlotSyncEmit::QuerySettled(bytes),
        Err(_) => {
            let encoded_args = s.payloads[idx].encoded_args.clone();
            if encoded_args.len() <= MAX_SYNC_ARGS_BYTES {
                SlotSyncEmit::FallbackRemove {
                    proc_id: s.metas[idx].proc_id,
                    encoded_args,
                }
            } else {
                SlotSyncEmit::FallbackInvalidateAll
            }
        }
    };
    Some((cb, emit))
}

fn generate_sender_id(client_addr: usize, now_ms: u64) -> u64 {
    let seq = NEXT_SENDER_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut entropy = [0u8; 32];
    entropy[0..8].copy_from_slice(&seq.to_le_bytes());
    entropy[8..16].copy_from_slice(&(client_addr as u64).to_le_bytes());
    entropy[16..24].copy_from_slice(&now_ms.to_le_bytes());

    #[cfg(not(target_arch = "wasm32"))]
    {
        let pid = u64::from(std::process::id());
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0u64, |d| d.as_nanos() as u64);
        entropy[24..32].copy_from_slice(&(pid ^ nanos).to_le_bytes());
    }

    let id = xxh64(&entropy, SENDER_ID_SEED);
    if id == 0 { 1 } else { id }
}

fn post_encoded_with_fallback<Tr: QuerySyncTransport>(
    transport: &Tr,
    sender_id: u64,
    sent_at_ms: i64,
    msg: SyncMessageRef<'_>,
) {
    match msg {
        SyncMessageRef::InvalidateTags(tags) if tags.len() > MAX_SYNC_TAGS => {
            for chunk in tags.chunks(MAX_SYNC_TAGS) {
                let _ = with_encoded_sync_packet(
                    sender_id,
                    sent_at_ms,
                    SyncMessageRef::InvalidateTags(chunk),
                    |packet| transport.post(packet),
                );
            }
        }
        other => {
            if with_encoded_sync_packet(sender_id, sent_at_ms, other, |packet| {
                transport.post(packet);
            })
            .is_err()
            {
                let _ = with_encoded_sync_packet(
                    sender_id,
                    sent_at_ms,
                    SyncMessageRef::InvalidateAll,
                    |packet| transport.post(packet),
                );
            }
        }
    }
}

/// Namespace for attaching a multi-tab sync bridge to a [`QueryClient`].
pub struct QuerySyncBridge;

impl QuerySyncBridge {
    /// Attaches `transport` to `client` with an automatically generated unique `sender_id`,
    /// returning an RAII [`QuerySyncHandle`] that detaches cleanly on `Drop`.
    pub fn attach<T, C, Tr>(
        client: &QueryClient<T, C>,
        transport: Shared<Tr>,
    ) -> QuerySyncHandle<T, C>
    where
        T: Transport,
        C: Clone + MaybeSend + MaybeSync + 'static,
        Tr: QuerySyncTransport,
    {
        let sender_id = generate_sender_id(
            Shared::as_ptr(&client.inner) as usize,
            client.inner.clock.now_ms(),
        );
        Self::attach_with_sender_id(client, transport, sender_id)
    }

    /// Attaches `transport` to `client` using an explicit `sender_id` (useful for deterministic
    /// tests), returning an RAII [`QuerySyncHandle`] that detaches cleanly on `Drop`.
    pub fn attach_with_sender_id<T, C, Tr>(
        client: &QueryClient<T, C>,
        transport: Shared<Tr>,
        sender_id: u64,
    ) -> QuerySyncHandle<T, C>
    where
        T: Transport,
        C: Clone + MaybeSend + MaybeSync + 'static,
        Tr: QuerySyncTransport,
    {
        let post_transport = Shared::clone(&transport);
        let sync_cb: SyncEventCallback = Shared::new(move |sent_at_ms: i64, msg: SyncMessageRef<'_>| {
            post_encoded_with_fallback(post_transport.as_ref(), sender_id, sent_at_ms, msg);
        });

        let sync_cb_token = client.set_sync_callback(sync_cb);
        let weak_inner: WeakShared<_> = Shared::downgrade(&client.inner);
        let weak_for_sub = WeakShared::clone(&weak_inner);
        let subscription = transport.subscribe(Box::new(move |packet: &[u8]| {
            if let Some(inner) = weak_for_sub.upgrade() {
                let target = QueryClient { inner };
                let _ = target.apply_remote_sync_packet_checked(
                    packet,
                    Some(sender_id),
                    Some(sync_cb_token),
                );
            }
        }));

        QuerySyncHandle {
            client: weak_inner,
            sync_cb_token,
            sender_id,
            _subscription: subscription,
        }
    }
}

/// RAII handle keeping a multi-tab sync bridge attached to a [`QueryClient`].
///
/// Holds only a `Weak` reference to the underlying client so storing this handle never creates
/// reference cycles. Dropping this handle detaches the local broadcast callback (if still active)
/// and unsubscribes from the [`QuerySyncTransport`].
pub struct QuerySyncHandle<T, C = nativeview_rpc::CborCodec> {
    client: WeakShared<QueryClientInner<T, C>>,
    sync_cb_token: u64,
    sender_id: u64,
    _subscription: SyncSubscription,
}

impl<T, C> QuerySyncHandle<T, C> {
    /// Returns the `sender_id` stamped into outgoing `NVQB` packets from this client.
    #[inline]
    pub const fn sender_id(&self) -> u64 {
        self.sender_id
    }
}

impl<T, C> Drop for QuerySyncHandle<T, C> {
    fn drop(&mut self) {
        if let Some(inner) = self.client.upgrade() {
            let client = QueryClient { inner };
            client.clear_sync_callback(self.sync_cb_token);
        }
    }
}

fn remove_slot_locked(
    s: &mut CacheState,
    proc_id: ProcId,
    key_hash: u64,
    encoded_args: &[u8],
    now_i64: i64,
    waiters_out: &mut Vec<core::task::Waker>,
    drops_out: &mut DeferredDrops,
) -> (bool, Option<WakeCallback>) {
    let Some(slot) = s.lookup_slot(proc_id, key_hash, encoded_args) else {
        return (false, None);
    };
    let idx = slot.index();
    if s.metas[idx].subscriber_count == 0 {
        s.evict_slot(slot, waiters_out, drops_out);
        (true, None)
    } else {
        s.clear_stream_pending(
            idx,
            FLAG_HAS_DATA
                | FLAG_HAS_ERROR
                | FLAG_HYDRATED
                | FLAG_IS_INVALIDATED
                | FLAG_IS_FETCHING,
        );
        let meta = &mut s.metas[idx];
        meta.fetch_gen = meta.fetch_gen.wrapping_add(1).max(1);
        meta.optimistic_rev = meta.optimistic_rev.wrapping_add(1);
        meta.invalidated_epoch = s.wildcard_epoch;

        let payload = &mut s.payloads[idx];
        payload.bump_committed_rev();
        payload.invalidated_at_ms = payload.invalidated_at_ms.max(now_i64);
        waiters_out.append(&mut payload.in_flight_waiters);
        payload.raw_response = None;
        payload.raw_body_hash = 0;
        payload.raw_error = None;
        drops_out.push_value(payload.committed.take());
        drops_out.push_value(payload.committed_error.take());
        drops_out.push_value(payload.effective_optimistic.take());
        drops_out.layers.append(&mut payload.optimistic_layers);
        let wake = s.mark_dirty(slot);
        (true, wake)
    }
}

impl<T, C> QueryClient<T, C> {
    pub(crate) fn set_sync_callback(&self, cb: SyncEventCallback) -> u64 {
        self.inner.state.with(|s| {
            s.sync_cb_id = s.sync_cb_id.wrapping_add(1).max(1);
            s.sync_cb = Some(cb);
            s.sync_cb_id
        })
    }

    pub(crate) fn clear_sync_callback(&self, token: u64) {
        self.inner.state.with(|s| {
            if s.sync_cb_id == token {
                s.sync_cb = None;
            }
        });
    }

    /// Applies a raw incoming `NVQB` v1 binary packet without re-emitting any local broadcast
    /// event. Returns `Ok(true)` if the packet was applied or `Ok(false)` if ignored (e.g., stale
    /// timestamp or local conflict).
    pub fn apply_remote_sync_packet(&self, packet: &[u8]) -> Result<bool, SyncError> {
        self.apply_remote_sync_packet_checked(packet, None, None)
    }

    fn apply_remote_sync_packet_checked(
        &self,
        packet: &[u8],
        ignore_sender_id: Option<u64>,
        expected_token: Option<u64>,
    ) -> Result<bool, SyncError> {
        let view = decode_sync_packet_view(packet)?;
        if ignore_sender_id == Some(view.sender_id) {
            return Ok(false);
        }
        if let Some(token) = expected_token {
            let active = self
                .inner
                .state
                .with(|s| s.sync_cb_id == token && s.sync_cb.is_some());
            if !active {
                return Ok(false);
            }
        }
        match view.message {
            SyncMessageView::InvalidateTags { count, raw_le_tags } => {
                if count == 0 {
                    return Ok(false);
                }
                if count <= 32 {
                    let mut stack_tags = [Tag64::from_raw(0); 32];
                    for (dst, &chunk) in stack_tags[..count]
                        .iter_mut()
                        .zip(raw_le_tags.as_chunks::<8>().0)
                    {
                        *dst = Tag64::from_raw(u64::from_le_bytes(chunk));
                    }
                    Ok(self.apply_remote_invalidate_tags(&stack_tags[..count]))
                } else {
                    let mut heap_tags = Vec::with_capacity(count);
                    for &chunk in raw_le_tags.as_chunks::<8>().0 {
                        heap_tags.push(Tag64::from_raw(u64::from_le_bytes(chunk)));
                    }
                    Ok(self.apply_remote_invalidate_tags(&heap_tags))
                }
            }
            SyncMessageView::InvalidateAll => {
                self.apply_remote_invalidate_all();
                Ok(true)
            }
            SyncMessageView::QuerySettled(nv0q) => {
                let applied = self.apply_remote_query_settled(view.sent_at_ms, nv0q)?;
                Ok(applied > 0)
            }
            SyncMessageView::RemoveSlot {
                proc_id,
                encoded_args,
            } => Ok(self.apply_remote_remove_slot(proc_id, encoded_args)),
            SyncMessageView::ClearAll => {
                self.clear_inner(crate::invalidation::ClearOrigin::RemoteSync);
                Ok(true)
            }
        }
    }

    fn apply_remote_invalidate_tags(&self, tags: &[Tag64]) -> bool {
        let now_i64 = i64::try_from(self.inner.clock.now_ms()).unwrap_or(i64::MAX);
        let (visited, wake, waiters) = self.inner.state.with(|s| {
            let mut waiters = Vec::new();
            let visited = s.invalidate_tags_locked(tags, now_i64, None, &mut waiters);
            let wake = if visited > 0 { s.wake_cb.clone() } else { None };
            (visited, wake, waiters)
        });
        run_side_effects(wake, waiters);
        visited > 0
    }

    fn apply_remote_invalidate_all(&self) {
        let now_i64 = i64::try_from(self.inner.clock.now_ms()).unwrap_or(i64::MAX);
        let (wake, waiters) = self.inner.state.with(|s| {
            let mut waiters = Vec::new();
            s.invalidate_all_slots(now_i64, None, &mut waiters);
            (s.wake_cb.clone(), waiters)
        });
        run_side_effects(wake, waiters);
    }

    fn apply_remote_remove_slot(&self, proc_id: ProcId, encoded_args: &[u8]) -> bool {
        let key_hash = query_key_hash(proc_id, encoded_args);
        let now_i64 = i64::try_from(self.inner.clock.now_ms()).unwrap_or(i64::MAX);
        let (removed, wake, waiters, drops) = self.inner.state.with(|s| {
            let mut waiters = Vec::new();
            let mut drops = DeferredDrops::default();
            let (removed, wake) = remove_slot_locked(
                s,
                proc_id,
                key_hash,
                encoded_args,
                now_i64,
                &mut waiters,
                &mut drops,
            );
            (removed, wake, waiters, drops)
        });
        drop(drops);
        run_side_effects(wake, waiters);
        removed
    }

    fn apply_remote_query_settled(
        &self,
        sent_at_ms: i64,
        nv0q_bytes: &[u8],
    ) -> Result<usize, SyncError> {
        let now_ms = self.inner.clock.now_ms();
        let now_i64 = i64::try_from(now_ms).unwrap_or(i64::MAX);
        if sent_at_ms < 0 || sent_at_ms > now_i64.saturating_add(MAX_SYNC_FUTURE_SKEW_MS) {
            return Err(SyncError::ClockSkew { sent_at_ms, now_ms });
        }

        let entries = decode_hydration_entries(nv0q_bytes)?;
        let (applied, wake, waiters, tag_cb, drops) = self.inner.state.with(|s| {
            let mut applied = 0usize;
            let mut waiters = Vec::new();
            let mut drops = DeferredDrops::default();
            let mut wake_cb: Option<WakeCallback> = None;
            let mut interest_changed = false;

            for entry in entries {
                let HydratedPayload::Ok(raw_body) = entry.payload else {
                    continue;
                };
                let remote_updated_at = sent_at_ms.saturating_sub(i64::from(entry.age_ms));
                let clamped_updated_at = remote_updated_at.min(now_i64);
                let key_hash = query_key_hash(entry.proc_id, &entry.encoded_args);
                let body_hash = xxh64(&raw_body, BODY_HASH_SEED);

                let slot = if let Some(existing) =
                    s.lookup_slot(entry.proc_id, key_hash, &entry.encoded_args)
                {
                    let idx = existing.index();
                    let meta = s.metas[idx];
                    let payload = &s.payloads[idx];

                    // Never clobber an active local fetch or uncommitted local optimistic layer.
                    if meta.is_fetching() || !payload.optimistic_layers.is_empty() {
                        continue;
                    }
                    // Reject delayed pre-invalidation packets so a newer local invalidation is
                    // never cleared by older remote data.
                    let effective_inv_at =
                        payload.invalidated_at_ms.max(s.wildcard_invalidated_at_ms);
                    if remote_updated_at <= effective_inv_at {
                        continue;
                    }
                    // Require strictly fresher timestamp over existing settled data/errors.
                    if (meta.has_data() || meta.has_error())
                        && remote_updated_at <= meta.updated_at_ms
                    {
                        continue;
                    }

                    if s.attach_slot_tags(existing, &entry.tags, entry.subscribed_all) {
                        interest_changed = true;
                    }
                    existing
                } else {
                    if remote_updated_at <= s.wildcard_invalidated_at_ms {
                        continue;
                    }
                    let target_cap = self.inner.config.max_entries.saturating_sub(1);
                    s.gc_sweep(now_ms, 16, target_cap, &mut waiters, &mut drops);
                    s.insert_slot(
                        entry.proc_id,
                        "",
                        key_hash,
                        entry.encoded_args,
                        self.inner.config.default_options,
                        &entry.tags,
                        entry.subscribed_all,
                        now_ms,
                    )
                    .slot
                };

                let idx = slot.index();
                let same_bytes = s.metas[idx].has_data()
                    && !s.metas[idx].has_error()
                    && s.payloads[idx].raw_body_hash == body_hash
                    && s.payloads[idx]
                        .raw_response
                        .as_ref()
                        .is_some_and(|prev| prev.as_ref() == raw_body.as_ref());

                s.clear_stream_pending(idx, FLAG_HAS_ERROR | FLAG_IS_INVALIDATED | FLAG_HYDRATED);
                let meta = &mut s.metas[idx];
                meta.fetch_gen = meta.fetch_gen.wrapping_add(1).max(1);
                meta.optimistic_rev = meta.optimistic_rev.wrapping_add(1);
                meta.updated_at_ms = clamped_updated_at;
                meta.invalidated_epoch = s.wildcard_epoch;
                meta.flags |= FLAG_HAS_DATA;
                let is_inactive = meta.subscriber_count == 0;

                let payload = &mut s.payloads[idx];
                if is_inactive {
                    payload.last_inactive_ms = now_ms;
                }
                waiters.append(&mut payload.in_flight_waiters);
                payload.raw_error = None;
                payload.bump_committed_rev();
                drops.push_value(payload.committed_error.take());
                drops.push_value(payload.effective_optimistic.take());
                if !same_bytes {
                    payload.raw_response = Some(raw_body);
                    payload.raw_body_hash = body_hash;
                    drops.push_value(payload.committed.take());
                }
                payload.record_commit(pack_invalidation_version(s.wildcard_epoch, meta.fetch_gen));
                wake_cb = s.mark_dirty(slot);
                applied += 1;
            }

            let tag_cb = interest_changed
                .then(|| s.tag_interest_cb.clone())
                .flatten();
            (applied, wake_cb, waiters, tag_cb, drops)
        });
        drop(drops);
        run_side_effects(wake, waiters);
        if let Some(cb) = tag_cb {
            cb();
        }
        Ok(applied)
    }
}

impl<T: Transport, C: Clone + MaybeSend + MaybeSync + 'static> QueryClient<T, C> {
    /// Attaches a multi-tab [`QuerySyncTransport`] to this client, returning an RAII
    /// [`QuerySyncHandle`] that unsubscribes cleanly on `Drop`.
    pub fn attach_sync<Tr: QuerySyncTransport>(&self, transport: Shared<Tr>) -> QuerySyncHandle<T, C> {
        QuerySyncBridge::attach(self, transport)
    }

    /// Attaches a multi-tab [`QuerySyncTransport`] with an explicit deterministic `sender_id`.
    pub fn attach_sync_with_sender_id<Tr: QuerySyncTransport>(
        &self,
        transport: Shared<Tr>,
        sender_id: u64,
    ) -> QuerySyncHandle<T, C> {
        QuerySyncBridge::attach_with_sender_id(self, transport, sender_id)
    }

    /// Removes or clears the cached query entry for `(P, args)` and broadcasts `RemoveSlot` to
    /// attached multi-tab sync peers.
    ///
    /// Inactive slots are evicted immediately; slots with active subscribers have their cached
    /// data, errors, in-flight fetch flag, and optimistic layers cleared while keeping their
    /// generational handle live.
    pub fn remove_query<P>(&self, args: &P::Args) -> Result<bool, CodecError>
    where
        P: Procedure<Effect = Query>,
        C: RpcCodec<P::Args>,
    {
        let encoded_args = encode_args::<P, C>(&self.inner.codec, args)?;
        let key_hash = query_key_hash(P::ID, &encoded_args);
        let now_i64 = i64::try_from(self.inner.clock.now_ms()).unwrap_or(i64::MAX);
        let (removed, wake, waiters, sync_cb, drops) = self.inner.state.with(|s| {
            let mut waiters = Vec::new();
            let mut drops = DeferredDrops::default();
            let (removed, wake) = remove_slot_locked(
                s,
                P::ID,
                key_hash,
                &encoded_args,
                now_i64,
                &mut waiters,
                &mut drops,
            );
            let sync_cb = s.sync_cb.clone();
            (removed, wake, waiters, sync_cb, drops)
        });
        drop(drops);
        run_side_effects(wake, waiters);
        if let Some(cb) = sync_cb {
            cb(
                now_i64,
                SyncMessageRef::RemoveSlot {
                    proc_id: P::ID,
                    encoded_args: &encoded_args,
                },
            );
        }
        Ok(removed)
    }
}
