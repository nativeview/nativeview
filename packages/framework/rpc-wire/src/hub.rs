//! Flat inverted `Tag64` subscription hub with O(own tags) peer disconnect cleanup, optional
//! per-peer `TagAuthorizer`, `exclude_session` self-echo suppression, fixed 1,024-entry
//! `(server_epoch, seq)` catch-up ring, and per-peer backpressure coalescing.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use nve_hash::xxh64;
use nve_rpc::Tag64;
use nve_wire::{NveWireRpcHandle, NveWireTransportError};

use crate::hub_index::{HubState, PeerSubState, NONE_IDX};
use crate::wire_codec::{
    encode_push_invalidate_into, frame_push_payload_into, MAX_PUSH_INVALIDATE_TAGS,
    MAX_PUSH_SYNC_TAGS,
};

/// Fixed length of the `(server_epoch, seq)` catch-up ring buffer.
pub const CATCHUP_RING_LEN: usize = 1024;
/// Default hard cap on subscribed tags retained per peer session.
pub const DEFAULT_MAX_SUBSCRIBED_TAGS_PER_PEER: usize = MAX_PUSH_SYNC_TAGS;

const EPOCH_SEED: u64 = 0x4E56_455F_5055_5348; // "NVE_PUSH"
static NEXT_EPOCH_SALT: AtomicU64 = AtomicU64::new(1);

/// Optional per-peer authorization hook restricting which [`Tag64`] keys a peer may subscribe to.
pub trait TagAuthorizer: Send + Sync + 'static {
    fn can_subscribe(&self, session_id: u32, bearer_token: &str, tag: Tag64) -> bool;

    #[inline]
    fn can_subscribe_all(&self, _session_id: u32, _bearer_token: &str) -> bool {
        true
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
    Baseline { server_epoch: u64, seq: u64 },
    /// Reconnected peer is already caught up at `seq`.
    UpToDate { server_epoch: u64, seq: u64 },
    /// Reconnected peer missed exact subscribed tags within the 1,024-entry catch-up ring.
    MissedTags {
        server_epoch: u64,
        seq: u64,
        tags: Vec<Tag64>,
    },
    /// Server restarted, catch-up ring wrapped, or missed set overflowed: fail-closed `INVALIDATE_ALL`.
    InvalidateAll { server_epoch: u64, seq: u64 },
}

/// Summary returned by [`TagInvalidationHub::publish`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PublishTargets {
    pub seq: u64,
    pub matched_peers: usize,
    pub delivered: usize,
    pub backpressured: usize,
}

/// Real-time server-push `Tag64` invalidation hub backed by a flat inverted edge pool and a
/// fixed 1,024-entry `(server_epoch, seq)` catch-up ring.
pub struct TagInvalidationHub {
    server_epoch: u64,
    inner: Mutex<HubState>,
    wire: OnceLock<NveWireRpcHandle>,
    next_wire_seq: AtomicU32,
}

impl TagInvalidationHub {
    pub fn new(config: TagInvalidationHubConfig) -> Self {
        let server_epoch = config
            .server_epoch
            .filter(|&e| e != 0)
            .unwrap_or_else(generate_epoch);
        Self {
            server_epoch,
            inner: Mutex::new(HubState::new(config)),
            wire: OnceLock::new(),
            next_wire_seq: AtomicU32::new(1),
        }
    }

    #[inline]
    pub const fn server_epoch(&self) -> u64 {
        self.server_epoch
    }

    /// Current monotonic invalidation sequence (`0` before first published invalidation).
    pub fn current_seq(&self) -> u64 {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .current_seq
    }

    /// Binds an [`NveWireRpcHandle`] so `publish` and `sync_peer` push frames to connected peers.
    pub fn attach_wire(&self, handle: NveWireRpcHandle) -> bool {
        self.wire.set(handle).is_ok()
    }

    /// Builds an [`nve_server::InvalidationHook`] that broadcasts committed HTTP / Form /
    /// `DirectTransport` action invalidations to all subscribed wire peers (`exclude_session = None`).
    pub fn invalidation_hook(self: &Arc<Self>) -> nve_server::InvalidationHook {
        let hub = Arc::clone(self);
        Arc::new(move |tags: &[Tag64], invalidate_all: bool| {
            let _ = hub.publish(tags, invalidate_all, None);
        })
    }

    /// Registers a freshly authenticated peer session.
    pub fn on_peer_connected(&self, session_id: u32, bearer_token: String) {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if st.peers.contains_key(&session_id) {
            st.clear_peer_tags(session_id);
            st.set_subscribe_all(session_id, false);
        }
        st.peers.insert(
            session_id,
            PeerSubState {
                bearer_token,
                first_edge: NONE_IDX,
                tag_count: 0,
                subscribe_all: false,
                pending_invalidate_all: false,
                pending_invalidate_all_seq: 0,
            },
        );
    }

    /// Unregisters a disconnected peer and removes all of its tag edges in O(own tags).
    pub fn on_peer_disconnected(&self, session_id: u32) {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        st.clear_peer_tags(session_id);
        st.set_subscribe_all(session_id, false);
        st.peers.remove(&session_id);
    }

    /// Subscribes `session_id` to `tags` (filtered by `authorizer` and capped at
    /// `max_subscribed_tags_per_peer`). Returns the number of newly added tags.
    pub fn subscribe(&self, session_id: u32, tags: impl IntoIterator<Item = Tag64>) -> usize {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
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
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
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
    /// and pushes the resulting `PushOp::Invalidate` / baseline watermark frame to `session_id`.
    pub fn sync_peer(
        &self,
        session_id: u32,
        tags: impl IntoIterator<Item = Tag64>,
        subscribe_all: bool,
        client_epoch: u64,
        last_seq: u64,
    ) -> CatchUpOutcome {
        let outcome = {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if !st.peers.contains_key(&session_id) {
                return CatchUpOutcome::Baseline {
                    server_epoch: self.server_epoch,
                    seq: st.current_seq,
                };
            }
            st.clear_peer_tags(session_id);
            st.set_subscribe_all(session_id, subscribe_all);
            for tag in tags {
                let _ = st.link_tag(session_id, tag);
            }
            self.compute_catchup(&st, session_id, client_epoch, last_seq)
        };

        if let Some(wire) = self.wire.get() {
            let (seq, inv_all, tags_slice): (u64, bool, &[Tag64]) = match &outcome {
                CatchUpOutcome::Baseline { seq, .. } | CatchUpOutcome::UpToDate { seq, .. } => {
                    (*seq, false, &[])
                }
                CatchUpOutcome::MissedTags { seq, tags, .. } => (*seq, false, tags.as_slice()),
                CatchUpOutcome::InvalidateAll { seq, .. } => (*seq, true, &[]),
            };
            if let Some(frame) = self.encode_invalidate_frame(seq, inv_all, tags_slice) {
                match wire.try_send_to_peer(session_id, frame) {
                    Ok(()) => {
                        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(p) = st.peers.get_mut(&session_id)
                            && p.pending_invalidate_all_seq <= seq
                        {
                            p.pending_invalidate_all = false;
                        }
                    }
                    Err(NveWireTransportError::Backpressure(_)) => {
                        self.mark_backpressured(session_id, seq);
                    }
                    Err(_) => {}
                }
            }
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
        let seq = st.current_seq;
        if client_epoch == 0 {
            return CatchUpOutcome::Baseline {
                server_epoch: self.server_epoch,
                seq,
            };
        }
        if client_epoch != self.server_epoch || last_seq > seq {
            return CatchUpOutcome::InvalidateAll {
                server_epoch: self.server_epoch,
                seq,
            };
        }
        if last_seq == seq {
            return CatchUpOutcome::UpToDate {
                server_epoch: self.server_epoch,
                seq,
            };
        }
        let min_retained = seq.saturating_sub(CATCHUP_RING_LEN as u64) + 1;
        if last_seq.saturating_add(1) < min_retained {
            return CatchUpOutcome::InvalidateAll {
                server_epoch: self.server_epoch,
                seq,
            };
        }
        let peer_sub_all = st.peers.get(&session_id).is_some_and(|p| p.subscribe_all);
        let mut missed = Vec::new();
        for s in (last_seq + 1)..=seq {
            let slot = &st.ring[((s - 1) as usize) % CATCHUP_RING_LEN];
            if slot.seq != s || slot.invalidate_all {
                return CatchUpOutcome::InvalidateAll {
                    server_epoch: self.server_epoch,
                    seq,
                };
            }
            for &tag in slot.tags.as_slice() {
                let interested =
                    peer_sub_all || st.peer_tag_edge.contains_key(&(session_id, tag));
                if interested && !missed.contains(&tag) {
                    if missed.len() >= MAX_PUSH_INVALIDATE_TAGS {
                        return CatchUpOutcome::InvalidateAll {
                            server_epoch: self.server_epoch,
                            seq,
                        };
                    }
                    missed.push(tag);
                }
            }
        }
        CatchUpOutcome::MissedTags {
            server_epoch: self.server_epoch,
            seq,
            tags: missed,
        }
    }

    /// Publishes an invalidation event to all subscribed peers except `exclude_session`.
    ///
    /// Never blocks on slow peers: any peer returning `Backpressure` coalesces into a per-peer
    /// `pending_invalidate_all` bit flushed on subsequent delivery attempts.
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
        let eff_all = invalidate_all || tags.len() > MAX_PUSH_INVALIDATE_TAGS;
        let (seq, targets) = {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            st.current_seq = st.current_seq.saturating_add(1);
            let seq = st.current_seq;
            let ring_slot = &mut st.ring[((seq - 1) as usize) % CATCHUP_RING_LEN];
            ring_slot.seq = seq;
            ring_slot.invalidate_all = eff_all;
            ring_slot.tags.set(if eff_all { &[] } else { tags });

            let mut session_ids = Vec::new();
            st.collect_targets_into(tags, eff_all, exclude_session, &mut session_ids);
            let targets: Vec<(u32, bool)> = session_ids
                .into_iter()
                .map(|sid| {
                    let pending = st
                        .peers
                        .get(&sid)
                        .is_some_and(|p| p.pending_invalidate_all);
                    (sid, eff_all || pending)
                })
                .collect();
            (seq, targets)
        };

        let matched_peers = targets.len();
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
        let mut backpressured_ids = Vec::new();
        let mut cleared_ids = Vec::new();

        for (sid, send_all) in targets {
            let frame = if send_all {
                if all_frame.is_none() {
                    all_frame = self.encode_invalidate_frame(seq, true, &[]);
                }
                all_frame.clone()
            } else {
                if tags_frame.is_none() {
                    tags_frame = self.encode_invalidate_frame(seq, false, tags);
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
                        cleared_ids.push(sid);
                    }
                }
                Err(NveWireTransportError::Backpressure(_)) => {
                    backpressured_ids.push(sid);
                }
                Err(_) => {}
            }
        }

        let backpressured = backpressured_ids.len();
        if !cleared_ids.is_empty() || !backpressured_ids.is_empty() {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            for sid in cleared_ids {
                if let Some(p) = st.peers.get_mut(&sid)
                    && p.pending_invalidate_all_seq <= seq
                {
                    p.pending_invalidate_all = false;
                }
            }
            for sid in backpressured_ids {
                if let Some(p) = st.peers.get_mut(&sid) {
                    p.pending_invalidate_all = true;
                    p.pending_invalidate_all_seq = p.pending_invalidate_all_seq.max(seq);
                }
            }
        }

        PublishTargets {
            seq,
            matched_peers,
            delivered,
            backpressured,
        }
    }

    /// Attempts to flush a coalesced `pending_invalidate_all` bit for `session_id` if set.
    pub fn flush_peer(&self, session_id: u32) -> bool {
        let pending_seq = {
            let st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            st.peers
                .get(&session_id)
                .filter(|p| p.pending_invalidate_all)
                .map(|p| p.pending_invalidate_all_seq.max(st.current_seq))
        };
        let Some(seq) = pending_seq else {
            return false;
        };
        let Some(wire) = self.wire.get() else {
            return false;
        };
        let Some(frame) = self.encode_invalidate_frame(seq, true, &[]) else {
            return false;
        };
        if wire.try_send_to_peer(session_id, frame).is_ok() {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(p) = st.peers.get_mut(&session_id)
                && p.pending_invalidate_all_seq <= seq
            {
                p.pending_invalidate_all = false;
            }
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
        let st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        st.collect_targets_into(tags, invalidate_all, exclude_session, out);
    }

    pub fn peer_tag_count(&self, session_id: u32) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .peers
            .get(&session_id)
            .map_or(0, |p| p.tag_count)
    }

    pub fn peer_has_pending_invalidate_all(&self, session_id: u32) -> bool {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .peers
            .get(&session_id)
            .is_some_and(|p| p.pending_invalidate_all)
    }

    pub fn live_edge_count(&self) -> usize {
        let st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        st.edges.len().saturating_sub(st.free_edges.len())
    }

    fn mark_backpressured(&self, session_id: u32, seq: u64) {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(p) = st.peers.get_mut(&session_id) {
            p.pending_invalidate_all = true;
            p.pending_invalidate_all_seq = p.pending_invalidate_all_seq.max(seq);
        }
    }

    fn encode_invalidate_frame(
        &self,
        seq: u64,
        invalidate_all: bool,
        tags: &[Tag64],
    ) -> Option<Bytes> {
        let mut payload = Vec::with_capacity(20 + tags.len() * 8);
        encode_push_invalidate_into(self.server_epoch, seq, invalidate_all, tags, &mut payload)
            .ok()?;
        let wire_seq = self.next_wire_seq.fetch_add(1, Ordering::Relaxed);
        let mut framed = Vec::with_capacity(payload.len() + 24);
        frame_push_payload_into(wire_seq, &payload, &mut framed).ok()?;
        Some(Bytes::from(framed))
    }
}

fn generate_epoch() -> u64 {
    let salt = NEXT_EPOCH_SALT.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let mut seed_bytes = [0u8; 16];
    seed_bytes[..8].copy_from_slice(&salt.to_le_bytes());
    seed_bytes[8..].copy_from_slice(&nanos.to_le_bytes());
    xxh64(&seed_bytes, EPOCH_SEED).max(1)
}
