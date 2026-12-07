//! Multi-tab query cache synchronization over binary `NVQB` v1 packets.
//!
//! Attaching a [`QuerySyncBridge`] (via [`QuerySyncBridge::attach`] or
//! [`QueryClient::attach_sync`]) broadcasts local `invalidate_tags`, `invalidate_all`,
//! `remove_query`, and settled `Ok` query commits across sibling tabs/clients while:
//! - Adding zero allocations on the hot read path and a single `Option::is_some()` check on write
//!   paths when unattached.
//! - Suppressing self-echo via `sender_id` AND suppressing re-broadcast when applying incoming
//!   remote packets (zero ping-pong loops).
//! - Guarding remote `QuerySettled` updates against stale timestamps, active in-flight fetches,
//!   and uncommitted local optimistic patch layers.

mod codec;
mod transport;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod web;

use core::sync::atomic::{AtomicU64, Ordering};

use nativeview_hash::xxh64;
use nativeview_rpc::{
    encode_args, CodecError, MaybeSend, MaybeSync, ProcId, Procedure, Query, RpcCodec, Tag64,
    Transport,
};

pub use self::codec::{
    decode_sync_packet, encode_sync_packet, with_encoded_sync_packet, SyncError, SyncMessage,
    SyncMessageRef, SyncPacket, MAX_SYNC_ARGS_BYTES, MAX_SYNC_TAGS, NVQB_HEADER_BYTES, NVQB_MAGIC,
    NVQB_VERSION, SYNC_STACK_BUF_BYTES,
};
use self::codec::{decode_sync_packet_view, SyncMessageView};
pub use self::transport::{
    MemoryBroadcastBus, QuerySyncTransport, SyncMessageCallback, SyncSubscription,
};
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub use self::web::WebBroadcastTransport;

use crate::engine::{query_key_hash, run_side_effects, QueryClient, BODY_HASH_SEED};
use crate::hydrate::{decode_hydration_entries, HydratedPayload};
use crate::slab::{
    pack_invalidation_version, FLAG_HAS_DATA, FLAG_HAS_ERROR, FLAG_HYDRATED, FLAG_IS_INVALIDATED,
};
use crate::state::{CacheState, WakeCallback};
use crate::types::{Shared, WeakShared};

const SENDER_ID_SEED: u64 = 0x4E56_5142_5345_4E44; // "NVQBSEND"
static NEXT_SENDER_SEQ: AtomicU64 = AtomicU64::new(1);

/// Internal callback invoked strictly outside `CacheLock` to broadcast local cache mutations.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) type SyncEventCallback =
    std::sync::Arc<dyn Fn(i64, SyncMessageRef<'_>) + Send + Sync + 'static>;

/// Internal callback invoked strictly outside `CacheLock` to broadcast local cache mutations.
#[cfg(target_arch = "wasm32")]
pub(crate) type SyncEventCallback = std::rc::Rc<dyn Fn(i64, SyncMessageRef<'_>) + 'static>;

fn generate_sender_id(client_addr: usize) -> u64 {
    let seq = NEXT_SENDER_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut entropy = [0u8; 32];
    entropy[0..8].copy_from_slice(&seq.to_le_bytes());
    entropy[8..16].copy_from_slice(&(client_addr as u64).to_le_bytes());

    #[cfg(not(target_arch = "wasm32"))]
    {
        let pid = u64::from(std::process::id());
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0u64, |d| d.as_nanos() as u64);
        entropy[16..24].copy_from_slice(&pid.to_le_bytes());
        entropy[24..32].copy_from_slice(&nanos.to_le_bytes());
    }

    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        let now_bits = js_sys::Date::now().to_bits();
        let rand_bits = js_sys::Math::random().to_bits();
        entropy[16..24].copy_from_slice(&now_bits.to_le_bytes());
        entropy[24..32].copy_from_slice(&rand_bits.to_le_bytes());
    }

    let id = xxh64(&entropy, SENDER_ID_SEED);
    if id == 0 { 1 } else { id }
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
        let sender_id = generate_sender_id(Shared::as_ptr(&client.inner) as usize);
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
            let _ = with_encoded_sync_packet(sender_id, sent_at_ms, msg, |packet| {
                post_transport.post(packet);
            });
        });

        let sync_cb_token = client.set_sync_callback(sync_cb);
        let weak_inner: WeakShared<_> = Shared::downgrade(&client.inner);
        let subscription = transport.subscribe(Box::new(move |packet: &[u8]| {
            if let Some(inner) = weak_inner.upgrade() {
                let target = QueryClient { inner };
                let _ = target.apply_remote_sync_packet_ignoring(packet, Some(sender_id));
            }
        }));

        QuerySyncHandle {
            client: client.clone(),
            sync_cb_token,
            sender_id,
            _subscription: subscription,
        }
    }
}

/// RAII handle keeping a multi-tab sync bridge attached to a [`QueryClient`].
///
/// Dropping this handle detaches the local broadcast callback, unsubscribes from the
/// [`QuerySyncTransport`], and closes any underlying browser `BroadcastChannel`.
pub struct QuerySyncHandle<T, C = nativeview_rpc::CborCodec> {
    client: QueryClient<T, C>,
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
        self.client.clear_sync_callback(self.sync_cb_token);
    }
}

fn remove_slot_locked(
    s: &mut CacheState,
    proc_id: ProcId,
    key_hash: u64,
    encoded_args: &[u8],
    waiters_out: &mut Vec<core::task::Waker>,
) -> (bool, Option<WakeCallback>) {
    let Some(slot) = s.lookup_slot(proc_id, key_hash, encoded_args) else {
        return (false, None);
    };
    let idx = slot.index();
    if s.metas[idx].subscriber_count == 0 {
        s.evict_slot(slot, waiters_out);
        (true, None)
    } else {
        s.clear_stream_pending(
            idx,
            FLAG_HAS_DATA | FLAG_HAS_ERROR | FLAG_HYDRATED | FLAG_IS_INVALIDATED,
        );
        let meta = &mut s.metas[idx];
        meta.fetch_gen = meta.fetch_gen.wrapping_add(1).max(1);
        meta.optimistic_rev = meta.optimistic_rev.wrapping_add(1);
        meta.invalidated_epoch = s.wildcard_epoch;

        let payload = &mut s.payloads[idx];
        waiters_out.append(&mut payload.in_flight_waiters);
        payload.raw_response = None;
        payload.raw_body_hash = 0;
        payload.raw_error = None;
        payload.committed = None;
        payload.committed_error = None;
        payload.effective_optimistic = None;
        payload.optimistic_layers.clear();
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
        self.apply_remote_sync_packet_ignoring(packet, None)
    }

    fn apply_remote_sync_packet_ignoring(
        &self,
        packet: &[u8],
        ignore_sender_id: Option<u64>,
    ) -> Result<bool, SyncError> {
        let view = decode_sync_packet_view(packet)?;
        if ignore_sender_id == Some(view.sender_id) {
            return Ok(false);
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
        }
    }

    fn apply_remote_invalidate_tags(&self, tags: &[Tag64]) -> bool {
        let (visited, wake, waiters) = self.inner.state.with(|s| {
            let mut active = Vec::new();
            let mut waiters = Vec::new();
            let visited = s.invalidate_tags_locked(tags, &mut active, &mut waiters);
            let wake = if visited > 0 { s.wake_cb.clone() } else { None };
            (visited, wake, waiters)
        });
        run_side_effects(wake, waiters);
        visited > 0
    }

    fn apply_remote_invalidate_all(&self) {
        let (wake, waiters) = self.inner.state.with(|s| {
            let mut active = Vec::with_capacity(s.active_slots.len());
            let mut waiters = Vec::new();
            s.invalidate_all_slots(&mut active, &mut waiters);
            (s.wake_cb.clone(), waiters)
        });
        run_side_effects(wake, waiters);
    }

    fn apply_remote_remove_slot(&self, proc_id: ProcId, encoded_args: &[u8]) -> bool {
        let key_hash = query_key_hash(proc_id, encoded_args);
        let (removed, wake, waiters) = self.inner.state.with(|s| {
            let mut waiters = Vec::new();
            let (removed, wake) =
                remove_slot_locked(s, proc_id, key_hash, encoded_args, &mut waiters);
            (removed, wake, waiters)
        });
        run_side_effects(wake, waiters);
        removed
    }

    fn apply_remote_query_settled(
        &self,
        sent_at_ms: i64,
        nv0q_bytes: &[u8],
    ) -> Result<usize, SyncError> {
        let entries = decode_hydration_entries(nv0q_bytes)?;
        let now_ms = self.inner.clock.now_ms();
        let (applied, wake, waiters, tag_cb) = self.inner.state.with(|s| {
            let mut applied = 0usize;
            let mut waiters = Vec::new();
            let mut wake_cb: Option<WakeCallback> = None;
            let mut interest_changed = false;

            for entry in entries {
                let HydratedPayload::Ok(raw_body) = entry.payload else {
                    continue;
                };
                let remote_updated_at = sent_at_ms.saturating_sub(i64::from(entry.age_ms));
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
                    // Timestamp ordering guard: reject older remote snapshots; on non-invalidated
                    // settled slots require strictly fresher remote timestamp so slower tabs never
                    // overwrite equal-or-newer local data.
                    let has_settled = meta.has_data() || meta.has_error();
                    if has_settled {
                        let invalidated = meta.is_invalidated(s.wildcard_epoch);
                        if (!invalidated && remote_updated_at <= meta.updated_at_ms)
                            || (invalidated && remote_updated_at < meta.updated_at_ms)
                        {
                            continue;
                        }
                    }

                    if s.attach_slot_tags(existing, &entry.tags, entry.subscribed_all) {
                        interest_changed = true;
                    }
                    existing
                } else {
                    let target_cap = self.inner.config.max_entries.saturating_sub(1);
                    s.gc_sweep(now_ms, 16, target_cap, &mut waiters);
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
                meta.updated_at_ms = remote_updated_at;
                meta.invalidated_epoch = s.wildcard_epoch;
                meta.flags |= FLAG_HAS_DATA;

                let payload = &mut s.payloads[idx];
                waiters.append(&mut payload.in_flight_waiters);
                payload.raw_error = None;
                payload.committed_error = None;
                payload.effective_optimistic = None;
                if !same_bytes {
                    payload.raw_response = Some(raw_body);
                    payload.raw_body_hash = body_hash;
                    payload.committed = None;
                }
                payload.record_commit(pack_invalidation_version(s.wildcard_epoch, meta.fetch_gen));
                wake_cb = s.mark_dirty(slot);
                applied += 1;
            }

            let tag_cb = interest_changed
                .then(|| s.tag_interest_cb.clone())
                .flatten();
            (applied, wake_cb, waiters, tag_cb)
        });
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
    /// data, errors, and optimistic layers cleared while keeping their generational handle live.
    pub fn remove_query<P>(&self, args: &P::Args) -> Result<bool, CodecError>
    where
        P: Procedure<Effect = Query>,
        C: RpcCodec<P::Args>,
    {
        let encoded_args = encode_args::<P, C>(&self.inner.codec, args)?;
        let key_hash = query_key_hash(P::ID, &encoded_args);
        let now_ms = self.inner.clock.now_ms();
        let (removed, wake, waiters, sync_cb) = self.inner.state.with(|s| {
            let mut waiters = Vec::new();
            let (removed, wake) =
                remove_slot_locked(s, P::ID, key_hash, &encoded_args, &mut waiters);
            let sync_cb = s.sync_cb.clone();
            (removed, wake, waiters, sync_cb)
        });
        run_side_effects(wake, waiters);
        if let Some(cb) = sync_cb {
            let sent_at_ms = i64::try_from(now_ms).unwrap_or(i64::MAX);
            cb(
                sent_at_ms,
                SyncMessageRef::RemoveSlot {
                    proc_id: P::ID,
                    encoded_args: &encoded_args,
                },
            );
        }
        Ok(removed)
    }
}
