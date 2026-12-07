//! Flat inverted `Tag64` subscription hub with O(own tags) peer disconnect cleanup, optional
//! per-peer `TagAuthorizer`, `exclude_session` self-echo suppression, fixed 1,024-entry
//! `(server_epoch, seq)` catch-up ring, and per-peer backpressure coalescing.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use bytes::Bytes;
use nativeview_rpc::Tag64;
use nativeview_wire::{NvWireRpcHandle, NvWireTransportError};
use tokio::sync::Notify;
use tokio::task::AbortHandle;

use crate::hub_index::{
    generate_epoch, run_backpressure_flusher, HubShared, HubState, PeerSubState, NONE_IDX,
};
use crate::codec::{MAX_PUSH_INVALIDATE_TAGS, MAX_PUSH_SYNC_TAGS};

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

/// Configuration for [`TagInvalidationHub`].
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

/// Summary returned by [`TagInvalidationHub::publish`].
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

/// Real-time server-push `Tag64` invalidation hub backed by a flat inverted edge pool and a
/// fixed 1,024-entry `(server_epoch, seq)` catch-up ring.
///
/// # Examples
///
/// ```rust
/// use nativeview_rpc::Tag64;
/// use nativeview_rpc_wire::{TagInvalidationHub, TagInvalidationHubConfig};
///
/// let hub = TagInvalidationHub::new(TagInvalidationHubConfig::default());
/// let tag = Tag64::of("issues.list");
/// hub.on_peer_connected(1, "tok".into());
/// assert_eq!(hub.subscribe(1, [tag]), 1);
/// let stats = hub.publish(&[tag], false, None);
/// assert_eq!(stats.matched_peers, 1);
/// ```
pub struct TagInvalidationHub {
    pub(crate) shared: Arc<HubShared>,
    flusher_abort: Mutex<Option<AbortHandle>>,
}

impl Drop for TagInvalidationHub {
    fn drop(&mut self) {
        if let Some(abort) = self
            .flusher_abort
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            abort.abort();
        }
    }
}

impl TagInvalidationHub {
    /// Creates a new [`TagInvalidationHub`] with a fresh non-zero epoch unless overridden in `config`.
    pub fn new(config: TagInvalidationHubConfig) -> Self {
        let server_epoch = config
            .server_epoch
            .filter(|&e| e != 0)
            .unwrap_or_else(generate_epoch);
        Self {
            shared: Arc::new(HubShared {
                server_epoch,
                inner: Mutex::new(HubState::new(config)),
                wire: OnceLock::new(),
                next_wire_seq: AtomicU32::new(1),
                has_backpressured: AtomicBool::new(false),
                backpressure_notify: Arc::new(Notify::new()),
                has_broker: AtomicBool::new(false),
                next_broker_token: AtomicU64::new(1),
                broker: Mutex::new(None),
            }),
            flusher_abort: Mutex::new(None),
        }
    }

    /// Returns this hub's unique non-zero server epoch identifier.
    #[inline]
    pub fn server_epoch(&self) -> u64 {
        self.shared.server_epoch
    }

    /// Current monotonic invalidation sequence (`0` before first published invalidation).
    pub fn current_seq(&self) -> u64 {
        self.shared
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .current_seq
    }

    /// Binds an [`NvWireRpcHandle`] so `publish` and `sync_peer` push frames to connected peers
    /// and starts the passive-peer backpressure flusher (parked at zero cost when idle).
    pub fn attach_wire(&self, handle: NvWireRpcHandle) -> bool {
        let rt = handle.runtime().clone();
        if self.shared.wire.set(handle).is_err() {
            return false;
        }
        let weak = Arc::downgrade(&self.shared);
        let notify = Arc::clone(&self.shared.backpressure_notify);
        let abort = rt
            .spawn(run_backpressure_flusher(weak, notify))
            .abort_handle();
        let mut slot = self.flusher_abort.lock().unwrap_or_else(|e| e.into_inner());
        *slot = Some(abort);
        drop(slot);
        if self.shared.has_backpressured.load(Ordering::Acquire) {
            self.shared.backpressure_notify.notify_one();
        }
        true
    }

    /// Builds an [`nativeview_server::InvalidationHook`] that broadcasts committed HTTP / Form /
    /// `DirectTransport` action invalidations to all subscribed wire peers (`exclude_session = None`).
    pub fn invalidation_hook(self: &Arc<Self>) -> nativeview_server::InvalidationHook {
        let hub = Arc::clone(self);
        Arc::new(move |tags: &[Tag64], invalidate_all: bool| {
            let _ = hub.publish(tags, invalidate_all, None);
        })
    }

    /// Registers a freshly authenticated peer session.
    pub fn on_peer_connected(&self, session_id: u32, bearer_token: String) {
        let mut st = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
        if st.peers.contains_key(&session_id) {
            st.clear_peer_tags(session_id);
            st.set_subscribe_all(session_id, false);
            st.remove_backpressured_entry(session_id);
        }
        st.peers.insert(
            session_id,
            PeerSubState {
                bearer_token,
                first_edge: NONE_IDX,
                tag_count: 0,
                push_opted_in: false,
                subscribe_all: false,
                pending_invalidate_all: false,
                pending_invalidate_all_seq: 0,
            },
        );
        self.shared
            .has_backpressured
            .store(!st.backpressured_peers.is_empty(), Ordering::Release);
    }

    /// Unregisters a disconnected peer and removes all of its tag edges in O(own tags).
    pub fn on_peer_disconnected(&self, session_id: u32) {
        let mut st = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
        st.clear_peer_tags(session_id);
        st.set_subscribe_all(session_id, false);
        st.remove_backpressured_entry(session_id);
        st.peers.remove(&session_id);
        self.shared
            .has_backpressured
            .store(!st.backpressured_peers.is_empty(), Ordering::Release);
    }

    /// Subscribes `session_id` to `tags` (filtered by `authorizer` and capped at
    /// `max_subscribed_tags_per_peer`). Returns the number of newly added tags.
    pub fn subscribe(&self, session_id: u32, tags: impl IntoIterator<Item = Tag64>) -> usize {
        let mut st = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(peer) = st.peers.get_mut(&session_id) {
            peer.push_opted_in = true;
        } else {
            return 0;
        }
        let mut added = 0usize;
        for tag in tags {
            if st.link_tag(session_id, tag) {
                added += 1;
            }
        }
        added
    }

    /// Unsubscribes `session_id` from `tags`. Returns the number of removed tags.
    pub fn unsubscribe(&self, session_id: u32, tags: impl IntoIterator<Item = Tag64>) -> usize {
        let mut st = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut removed = 0usize;
        for tag in tags {
            if st.unlink_tag(session_id, tag) {
                removed += 1;
            }
        }
        removed
    }

    /// Processes a peer's `PushOp::Sync`: replaces its tag set, computes exact missed subscribed
    /// tags from the 1,024-entry catch-up ring (or fail-closed `INVALIDATE_ALL` on restart/wrap),
    /// and pushes the resulting `PushOp::Invalidate` / baseline watermark frame to `session_id`
    /// while holding `Hub::inner` (strictly lock-acyclic `Hub::inner -> WireServer::peers`) so
    /// per-peer `seq` delivery is strictly monotonic against concurrent `publish` calls.
    pub fn sync_peer(
        &self,
        session_id: u32,
        tags: impl IntoIterator<Item = Tag64>,
        subscribe_all: bool,
        client_epoch: u64,
        last_seq: u64,
    ) -> CatchUpOutcome {
        let mut wake_flusher = false;
        let outcome = {
            let mut st = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(peer) = st.peers.get_mut(&session_id) else {
                return CatchUpOutcome::Baseline {
                    server_epoch: self.shared.server_epoch,
                    seq: st.current_seq,
                };
            };
            peer.push_opted_in = true;
            let had_pending_all = peer.pending_invalidate_all;
            st.clear_peer_tags(session_id);
            st.set_subscribe_all(session_id, subscribe_all);
            for tag in tags {
                let _ = st.link_tag(session_id, tag);
            }
            let mut outcome = self.compute_catchup(&st, session_id, client_epoch, last_seq);
            if had_pending_all {
                outcome = CatchUpOutcome::InvalidateAll {
                    server_epoch: self.shared.server_epoch,
                    seq: st.current_seq,
                };
            }

            if let Some(wire) = self.shared.wire.get() {
                let (seq, inv_all, tags_slice): (u64, bool, &[Tag64]) = match &outcome {
                    CatchUpOutcome::Baseline { seq, .. } | CatchUpOutcome::UpToDate { seq, .. } => {
                        (*seq, false, &[])
                    }
                    CatchUpOutcome::MissedTags { seq, tags, .. } => (*seq, false, tags.as_slice()),
                    CatchUpOutcome::InvalidateAll { seq, .. } => (*seq, true, &[]),
                };
                let HubState {
                    ref mut scratch_payload,
                    ref mut scratch_frame,
                    ..
                } = *st;
                if let Some(frame) = self.shared.encode_invalidate_frame_with(
                    seq,
                    inv_all,
                    tags_slice,
                    scratch_payload,
                    scratch_frame,
                ) {
                    match wire.try_send_to_peer(session_id, frame) {
                        Ok(()) => {
                            if inv_all {
                                st.clear_backpressured(session_id, seq);
                                self.shared
                                    .has_backpressured
                                    .store(!st.backpressured_peers.is_empty(), Ordering::Release);
                            }
                        }
                        Err(NvWireTransportError::Backpressure(_)) => {
                            wake_flusher = st.mark_backpressured(session_id, seq);
                            self.shared.has_backpressured.store(true, Ordering::Release);
                        }
                        Err(_) => {}
                    }
                }
            }
            outcome
        };
        if wake_flusher {
            self.shared.backpressure_notify.notify_one();
        }
        outcome
    }

    fn compute_catchup(
        &self,
        st: &HubState,
        session_id: u32,
        client_epoch: u64,
        last_seq: u64,
    ) -> CatchUpOutcome {
        let server_epoch = self.shared.server_epoch;
        let seq = st.current_seq;
        if client_epoch == 0 {
            return CatchUpOutcome::Baseline { server_epoch, seq };
        }
        if client_epoch != server_epoch || last_seq > seq {
            return CatchUpOutcome::InvalidateAll { server_epoch, seq };
        }
        if last_seq == seq {
            return CatchUpOutcome::UpToDate { server_epoch, seq };
        }
        let min_retained = seq.saturating_sub(CATCHUP_RING_LEN as u64) + 1;
        if last_seq.saturating_add(1) < min_retained {
            return CatchUpOutcome::InvalidateAll { server_epoch, seq };
        }
        let peer_sub_all = st.peers.get(&session_id).is_some_and(|p| p.subscribe_all);
        let mut missed = Vec::new();
        for s in (last_seq + 1)..=seq {
            let slot = &st.ring[((s - 1) as usize) % CATCHUP_RING_LEN];
            if slot.seq != s || slot.invalidate_all {
                return CatchUpOutcome::InvalidateAll { server_epoch, seq };
            }
            for &tag in slot.tags.as_slice() {
                let interested =
                    peer_sub_all || st.peer_tag_edge.contains_key(&(session_id, tag));
                if interested && !missed.contains(&tag) {
                    if missed.len() >= MAX_PUSH_INVALIDATE_TAGS {
                        return CatchUpOutcome::InvalidateAll { server_epoch, seq };
                    }
                    missed.push(tag);
                }
            }
        }
        CatchUpOutcome::MissedTags {
            server_epoch,
            seq,
            tags: missed,
        }
    }

    /// Publishes an invalidation event to all subscribed peers except `exclude_session`.
    ///
    /// Serializes `seq` allocation, target collection, synchronous `try_send_to_peer`, and
    /// `pending_invalidate_all` transitions under `Hub::inner` (acyclic `Hub::inner ->
    /// WireServer::peers`) using reusable scratch buffers so per-peer sequence order is strictly
    /// monotonic and zero transient `Vec`s are allocated.
    pub fn publish(
        &self,
        tags: &[Tag64],
        invalidate_all: bool,
        exclude_session: Option<u32>,
    ) -> PublishTargets {
        if tags.is_empty() && !invalidate_all {
            return PublishTargets {
                seq: self.current_seq(),
                matched_peers: 0,
                delivered: 0,
                backpressured: 0,
            };
        }
        let summary = self.shared.publish_local(tags, invalidate_all, exclude_session);
        crate::broker::broadcast_local_publish(&self.shared, summary.seq, invalidate_all, tags);
        summary
    }

    /// Opportunistically flushes a coalesced `pending_invalidate_all` bit for `session_id` if set.
    /// Returns immediately via one relaxed atomic load when no peer is backpressured.
    pub fn flush_peer(&self, session_id: u32) -> bool {
        if !self.shared.has_backpressured.load(Ordering::Acquire) {
            return false;
        }
        let Some(wire) = self.shared.wire.get() else {
            return false;
        };
        let mut st = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(seq) = st
            .peers
            .get(&session_id)
            .filter(|p| p.pending_invalidate_all)
            .map(|p| p.pending_invalidate_all_seq.max(st.current_seq))
        else {
            return false;
        };
        let HubState {
            ref mut scratch_payload,
            ref mut scratch_frame,
            ..
        } = *st;
        let Some(frame) =
            self.shared
                .encode_invalidate_frame_with(seq, true, &[], scratch_payload, scratch_frame)
        else {
            return false;
        };
        if wire.try_send_to_peer(session_id, frame).is_ok() {
            st.clear_backpressured(session_id, seq);
            self.shared
                .has_backpressured
                .store(!st.backpressured_peers.is_empty(), Ordering::Release);
            true
        } else {
            false
        }
    }

    /// Zero-allocation target collection into caller-reused `out` for steady-state dispatch and
    /// allocation guards.
    pub fn collect_targets_into(
        &self,
        tags: &[Tag64],
        invalidate_all: bool,
        exclude_session: Option<u32>,
        out: &mut Vec<u32>,
    ) {
        let st = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
        st.collect_targets_into(tags, invalidate_all, exclude_session, out);
    }

    /// Returns the number of explicit tags currently subscribed by `session_id`.
    pub fn peer_tag_count(&self, session_id: u32) -> usize {
        self.shared
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .peers
            .get(&session_id)
            .map_or(0, |p| p.tag_count)
    }

    /// Returns `true` if `session_id` has a coalesced backpressured `INVALIDATE_ALL` pending flush.
    pub fn peer_has_pending_invalidate_all(&self, session_id: u32) -> bool {
        self.shared
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .peers
            .get(&session_id)
            .is_some_and(|p| p.pending_invalidate_all)
    }

    /// Returns the total number of live `(peer, tag)` subscription edges across all peers.
    pub fn live_edge_count(&self) -> usize {
        let st = self.shared.inner.lock().unwrap_or_else(|e| e.into_inner());
        st.edges.len().saturating_sub(st.free_edges.len())
    }
}

impl HubShared {
    /// Applies an invalidation locally (advancing catch-up ring + pushing to local peers) without
    /// publishing to any attached horizontal broker.
    pub(crate) fn publish_local(
        &self,
        tags: &[Tag64],
        invalidate_all: bool,
        exclude_session: Option<u32>,
    ) -> PublishTargets {
        let eff_all = invalidate_all || tags.len() > MAX_PUSH_INVALIDATE_TAGS;
        let mut wake_flusher = false;
        let summary = {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            st.current_seq = st.current_seq.saturating_add(1);
            let seq = st.current_seq;
            let ring_slot = &mut st.ring[((seq - 1) as usize) % CATCHUP_RING_LEN];
            ring_slot.seq = seq;
            ring_slot.invalidate_all = eff_all;
            ring_slot.tags.set(if eff_all { &[] } else { tags });

            st.collect_targets_into_scratch(tags, eff_all, exclude_session);
            let matched_peers = st.scratch_targets.len();

            let Some(wire) = self.wire.get() else {
                return PublishTargets {
                    seq,
                    matched_peers,
                    delivered: 0,
                    backpressured: 0,
                };
            };

            let mut tags_frame: Option<Bytes> = None;
            let mut all_frame: Option<Bytes> = None;
            let mut delivered = 0usize;
            let mut backpressured = 0usize;

            for i in 0..matched_peers {
                let sid = st.scratch_targets[i];
                let send_all = eff_all
                    || st
                        .peers
                        .get(&sid)
                        .is_some_and(|p| p.pending_invalidate_all);
                let frame = if send_all {
                    if all_frame.is_none() {
                        let HubState {
                            ref mut scratch_payload,
                            ref mut scratch_frame,
                            ..
                        } = *st;
                        all_frame = self.encode_invalidate_frame_with(
                            seq,
                            true,
                            &[],
                            scratch_payload,
                            scratch_frame,
                        );
                    }
                    all_frame.clone()
                } else {
                    if tags_frame.is_none() {
                        let HubState {
                            ref mut scratch_payload,
                            ref mut scratch_frame,
                            ..
                        } = *st;
                        tags_frame = self.encode_invalidate_frame_with(
                            seq,
                            false,
                            tags,
                            scratch_payload,
                            scratch_frame,
                        );
                    }
                    tags_frame.clone()
                };
                let Some(frame) = frame else {
                    continue;
                };
                match wire.try_send_to_peer(sid, frame) {
                    Ok(()) => {
                        delivered += 1;
                        if send_all {
                            st.clear_backpressured(sid, seq);
                        }
                    }
                    Err(NvWireTransportError::Backpressure(_)) => {
                        backpressured += 1;
                        if st.mark_backpressured(sid, seq) {
                            wake_flusher = true;
                        }
                    }
                    Err(_) => {}
                }
            }

            self.has_backpressured
                .store(!st.backpressured_peers.is_empty(), Ordering::Release);

            PublishTargets {
                seq,
                matched_peers,
                delivered,
                backpressured,
            }
        };

        if wake_flusher {
            self.backpressure_notify.notify_one();
        }
        summary
    }
}
