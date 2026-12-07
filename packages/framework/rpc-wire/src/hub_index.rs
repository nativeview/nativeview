//! Flat inverted `Tag64` edge pool and 1,024-entry catch-up ring internals backing [`crate::hub`].

use core::hash::{BuildHasher, Hasher};
use std::collections::hash_map::RandomState;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use nativeview_hash::xxh64;
use nativeview_rpc::Tag64;
use nativeview_wire::{NvWireRpcHandle, NvWireTransportError};
use tokio::sync::Notify;

use crate::broker::InvalidationBroker;

use crate::hub::{TagAuthorizer, TagInvalidationHubConfig, CATCHUP_RING_LEN};
use crate::codec::{
    encode_push_invalidate_into, frame_push_payload_into, MAX_PUSH_INVALIDATE_TAGS,
    MAX_PUSH_SYNC_TAGS,
};

pub(crate) const NONE_IDX: u32 = u32::MAX;
const BACKPRESSURE_FLUSH_INITIAL: Duration = Duration::from_millis(5);
const BACKPRESSURE_FLUSH_MAX: Duration = Duration::from_millis(50);

/// Per-hub OS-CSPRNG-seeded SplitMix64 hasher for `Tag64` and `u32` session keys: prevents
/// crafted `Tag64` bucket-collision DoS while remaining branchless, allocation-free, and zero-dep.
#[derive(Clone, Copy)]
pub(crate) struct SeededTagBuildHasher {
    seed: u64,
}

impl SeededTagBuildHasher {
    pub(crate) fn new_random() -> Self {
        let seed = RandomState::new().hash_one(0x517C_C1B7_2722_0A95u64);
        Self { seed }
    }
}

pub(crate) struct SeededTagHasher {
    state: u64,
}

impl Hasher for SeededTagHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.state
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.state = (self.state ^ u64::from(b)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            self.state ^= self.state >> 30;
        }
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        let x = (u64::from(i) ^ self.state).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.state = x ^ (x >> 30);
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        let x = (i ^ self.state).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.state = x ^ (x >> 30);
    }
}

impl BuildHasher for SeededTagBuildHasher {
    type Hasher = SeededTagHasher;

    #[inline]
    fn build_hasher(&self) -> SeededTagHasher {
        SeededTagHasher { state: self.seed }
    }
}

/// Inline-backed tag buffer for ring entries (0 heap allocs for `<= 8` tags).
#[derive(Clone)]
pub(crate) struct RingTags {
    inline: [Tag64; 8],
    inline_len: u8,
    overflow: Option<Vec<Tag64>>,
}

impl Default for RingTags {
    fn default() -> Self {
        Self {
            inline: [Tag64(0); 8],
            inline_len: 0,
            overflow: None,
        }
    }
}

impl RingTags {
    pub(crate) fn set(&mut self, tags: &[Tag64]) {
        self.inline_len = 0;
        if tags.len() <= self.inline.len() {
            self.overflow = None;
            self.inline[..tags.len()].copy_from_slice(tags);
            self.inline_len = tags.len() as u8;
        } else {
            match &mut self.overflow {
                Some(v) => {
                    v.clear();
                    v.extend_from_slice(tags);
                }
                None => self.overflow = Some(tags.to_vec()),
            }
        }
    }

    #[inline]
    pub(crate) fn as_slice(&self) -> &[Tag64] {
        match &self.overflow {
            Some(v) => v.as_slice(),
            None => &self.inline[..self.inline_len as usize],
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct RingEntry {
    pub(crate) seq: u64,
    pub(crate) invalidate_all: bool,
    pub(crate) tags: RingTags,
}

/// Flat doubly-linked edge linking one `(session_id, Tag64)` subscription.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SubEdge {
    pub(crate) session_id: u32,
    pub(crate) tag: Tag64,
    pub(crate) next_for_tag: u32,
    pub(crate) prev_for_tag: u32,
    pub(crate) next_for_peer: u32,
    pub(crate) prev_for_peer: u32,
}

pub(crate) struct PeerSubState {
    pub(crate) bearer_token: String,
    pub(crate) first_edge: u32,
    pub(crate) tag_count: usize,
    pub(crate) push_opted_in: bool,
    pub(crate) subscribe_all: bool,
    pub(crate) pending_invalidate_all: bool,
    pub(crate) pending_invalidate_all_seq: u64,
}

pub(crate) struct HubState {
    pub(crate) peers: HashMap<u32, PeerSubState, SeededTagBuildHasher>,
    pub(crate) tag_heads: HashMap<Tag64, u32, SeededTagBuildHasher>,
    pub(crate) peer_tag_edge: HashMap<(u32, Tag64), u32>,
    pub(crate) edges: Vec<SubEdge>,
    pub(crate) free_edges: Vec<u32>,
    pub(crate) subscribe_all_peers: Vec<u32>,
    pub(crate) backpressured_peers: Vec<u32>,
    pub(crate) scratch_targets: Vec<u32>,
    pub(crate) scratch_payload: Vec<u8>,
    pub(crate) scratch_frame: Vec<u8>,
    pub(crate) ring: Box<[RingEntry]>,
    pub(crate) current_seq: u64,
    pub(crate) max_tags_per_peer: usize,
    pub(crate) authorizer: Option<Arc<dyn TagAuthorizer>>,
}

impl HubState {
    pub(crate) fn new(config: TagInvalidationHubConfig) -> Self {
        let ring = vec![RingEntry::default(); CATCHUP_RING_LEN].into_boxed_slice();
        let hasher = SeededTagBuildHasher::new_random();
        Self {
            peers: HashMap::with_hasher(hasher),
            tag_heads: HashMap::with_hasher(hasher),
            peer_tag_edge: HashMap::new(),
            edges: Vec::new(),
            free_edges: Vec::new(),
            subscribe_all_peers: Vec::new(),
            backpressured_peers: Vec::new(),
            scratch_targets: Vec::with_capacity(64),
            scratch_payload: Vec::with_capacity(256),
            scratch_frame: Vec::with_capacity(280),
            ring,
            current_seq: 0,
            max_tags_per_peer: config
                .max_subscribed_tags_per_peer
                .clamp(1, MAX_PUSH_SYNC_TAGS),
            authorizer: config.authorizer,
        }
    }

    pub(crate) fn mark_backpressured(&mut self, session_id: u32, seq: u64) -> bool {
        let Some(peer) = self.peers.get_mut(&session_id) else {
            return false;
        };
        let newly = !peer.pending_invalidate_all;
        peer.pending_invalidate_all = true;
        peer.pending_invalidate_all_seq = peer.pending_invalidate_all_seq.max(seq);
        if newly {
            self.backpressured_peers.push(session_id);
        }
        newly
    }

    pub(crate) fn clear_backpressured(&mut self, session_id: u32, delivered_seq: u64) {
        if let Some(peer) = self.peers.get_mut(&session_id)
            && peer.pending_invalidate_all
            && peer.pending_invalidate_all_seq <= delivered_seq
        {
            peer.pending_invalidate_all = false;
            self.remove_backpressured_entry(session_id);
        }
    }

    pub(crate) fn remove_backpressured_entry(&mut self, session_id: u32) {
        if let Some(pos) = self
            .backpressured_peers
            .iter()
            .position(|&sid| sid == session_id)
        {
            self.backpressured_peers.swap_remove(pos);
        }
    }

    pub(crate) fn set_subscribe_all(&mut self, session_id: u32, enabled: bool) {
        let Some(peer) = self.peers.get_mut(&session_id) else {
            return;
        };
        let allowed = if enabled {
            self.authorizer
                .as_ref()
                .is_none_or(|auth| auth.can_subscribe_all(session_id, &peer.bearer_token))
        } else {
            false
        };
        if peer.subscribe_all == allowed {
            return;
        }
        peer.subscribe_all = allowed;
        if allowed {
            self.subscribe_all_peers.push(session_id);
        } else if let Some(pos) = self
            .subscribe_all_peers
            .iter()
            .position(|&sid| sid == session_id)
        {
            self.subscribe_all_peers.swap_remove(pos);
        }
    }

    pub(crate) fn link_tag(&mut self, session_id: u32, tag: Tag64) -> bool {
        if self.peer_tag_edge.contains_key(&(session_id, tag)) {
            return false;
        }
        let Some(peer) = self.peers.get(&session_id) else {
            return false;
        };
        if peer.tag_count >= self.max_tags_per_peer {
            return false;
        }
        if let Some(auth) = &self.authorizer
            && !auth.can_subscribe(session_id, &peer.bearer_token, tag)
        {
            return false;
        }
        let old_peer_head = peer.first_edge;
        let old_tag_head = self.tag_heads.get(&tag).copied().unwrap_or(NONE_IDX);

        let edge = SubEdge {
            session_id,
            tag,
            next_for_tag: old_tag_head,
            prev_for_tag: NONE_IDX,
            next_for_peer: old_peer_head,
            prev_for_peer: NONE_IDX,
        };
        let edge_idx = if let Some(reused) = self.free_edges.pop() {
            self.edges[reused as usize] = edge;
            reused
        } else {
            let Ok(idx) = u32::try_from(self.edges.len()) else {
                return false;
            };
            self.edges.push(edge);
            idx
        };

        if old_tag_head != NONE_IDX {
            self.edges[old_tag_head as usize].prev_for_tag = edge_idx;
        }
        if old_peer_head != NONE_IDX {
            self.edges[old_peer_head as usize].prev_for_peer = edge_idx;
        }
        self.tag_heads.insert(tag, edge_idx);
        self.peer_tag_edge.insert((session_id, tag), edge_idx);
        if let Some(peer) = self.peers.get_mut(&session_id) {
            peer.first_edge = edge_idx;
            peer.tag_count += 1;
        }
        true
    }

    pub(crate) fn unlink_edge(&mut self, edge_idx: u32) {
        let edge = self.edges[edge_idx as usize];
        if edge.prev_for_tag != NONE_IDX {
            self.edges[edge.prev_for_tag as usize].next_for_tag = edge.next_for_tag;
        } else if edge.next_for_tag != NONE_IDX {
            self.tag_heads.insert(edge.tag, edge.next_for_tag);
        } else {
            self.tag_heads.remove(&edge.tag);
        }
        if edge.next_for_tag != NONE_IDX {
            self.edges[edge.next_for_tag as usize].prev_for_tag = edge.prev_for_tag;
        }

        if edge.prev_for_peer != NONE_IDX {
            self.edges[edge.prev_for_peer as usize].next_for_peer = edge.next_for_peer;
        } else if let Some(peer) = self.peers.get_mut(&edge.session_id) {
            peer.first_edge = edge.next_for_peer;
        }
        if edge.next_for_peer != NONE_IDX {
            self.edges[edge.next_for_peer as usize].prev_for_peer = edge.prev_for_peer;
        }

        self.peer_tag_edge.remove(&(edge.session_id, edge.tag));
        if let Some(peer) = self.peers.get_mut(&edge.session_id) {
            peer.tag_count = peer.tag_count.saturating_sub(1);
        }
        self.free_edges.push(edge_idx);
    }

    pub(crate) fn unlink_tag(&mut self, session_id: u32, tag: Tag64) -> bool {
        let Some(&edge_idx) = self.peer_tag_edge.get(&(session_id, tag)) else {
            return false;
        };
        self.unlink_edge(edge_idx);
        true
    }

    /// Unlinks every tag held by `session_id` in O(own tags).
    pub(crate) fn clear_peer_tags(&mut self, session_id: u32) {
        let Some(mut cur) = self.peers.get(&session_id).map(|p| p.first_edge) else {
            return;
        };
        if let Some(peer) = self.peers.get_mut(&session_id) {
            peer.first_edge = NONE_IDX;
            peer.tag_count = 0;
        }
        while cur != NONE_IDX {
            let edge = self.edges[cur as usize];
            if edge.prev_for_tag != NONE_IDX {
                self.edges[edge.prev_for_tag as usize].next_for_tag = edge.next_for_tag;
            } else if edge.next_for_tag != NONE_IDX {
                self.tag_heads.insert(edge.tag, edge.next_for_tag);
            } else {
                self.tag_heads.remove(&edge.tag);
            }
            if edge.next_for_tag != NONE_IDX {
                self.edges[edge.next_for_tag as usize].prev_for_tag = edge.prev_for_tag;
            }
            self.peer_tag_edge.remove(&(session_id, edge.tag));
            self.free_edges.push(cur);
            cur = edge.next_for_peer;
        }
    }

    pub(crate) fn collect_targets_into(
        &self,
        tags: &[Tag64],
        invalidate_all: bool,
        exclude_session: Option<u32>,
        out: &mut Vec<u32>,
    ) {
        collect_targets_fields(
            &self.peers,
            &self.tag_heads,
            &self.edges,
            &self.subscribe_all_peers,
            tags,
            invalidate_all,
            exclude_session,
            out,
        );
    }

    pub(crate) fn collect_targets_into_scratch(
        &mut self,
        tags: &[Tag64],
        invalidate_all: bool,
        exclude_session: Option<u32>,
    ) {
        collect_targets_fields(
            &self.peers,
            &self.tag_heads,
            &self.edges,
            &self.subscribe_all_peers,
            tags,
            invalidate_all,
            exclude_session,
            &mut self.scratch_targets,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_targets_fields(
    peers: &HashMap<u32, PeerSubState, SeededTagBuildHasher>,
    tag_heads: &HashMap<Tag64, u32, SeededTagBuildHasher>,
    edges: &[SubEdge],
    subscribe_all_peers: &[u32],
    tags: &[Tag64],
    invalidate_all: bool,
    exclude_session: Option<u32>,
    out: &mut Vec<u32>,
) {
    out.clear();
    if invalidate_all || tags.len() > MAX_PUSH_INVALIDATE_TAGS {
        // Only broadcast `INVALIDATE_ALL` to peers that explicitly opted into Push via `Sync`
        // or `Subscribe` so UI-only `NvWireClient`s never receive unsolicited Push floods.
        for (&sid, peer) in peers {
            if peer.push_opted_in && exclude_session != Some(sid) {
                out.push(sid);
            }
        }
        return;
    }
    for &tag in tags {
        let mut cur = tag_heads.get(&tag).copied().unwrap_or(NONE_IDX);
        while cur != NONE_IDX {
            let edge = edges[cur as usize];
            if exclude_session != Some(edge.session_id) {
                out.push(edge.session_id);
            }
            cur = edge.next_for_tag;
        }
    }
    for &sid in subscribe_all_peers {
        if exclude_session != Some(sid) {
            out.push(sid);
        }
    }
    // Zero-alloc O(k log k) deduplication when multiple tags or wildcard peers can overlap.
    if out.len() > 1 && (tags.len() > 1 || !subscribe_all_peers.is_empty()) {
        out.sort_unstable();
        out.dedup();
    }
}

pub(crate) struct HubShared {
    pub(crate) server_epoch: u64,
    pub(crate) inner: Mutex<HubState>,
    pub(crate) wire: OnceLock<NvWireRpcHandle>,
    pub(crate) next_wire_seq: AtomicU32,
    pub(crate) has_backpressured: AtomicBool,
    pub(crate) backpressure_notify: Arc<Notify>,
    pub(crate) has_broker: AtomicBool,
    pub(crate) next_broker_token: AtomicU64,
    pub(crate) broker: Mutex<Option<(u64, Arc<dyn InvalidationBroker>)>>,
}

impl HubShared {
    pub(crate) fn encode_invalidate_frame_with(
        &self,
        seq: u64,
        invalidate_all: bool,
        tags: &[Tag64],
        payload_buf: &mut Vec<u8>,
        frame_buf: &mut Vec<u8>,
    ) -> Option<Bytes> {
        encode_push_invalidate_into(self.server_epoch, seq, invalidate_all, tags, payload_buf)
            .ok()?;
        let wire_seq = self.next_wire_seq.fetch_add(1, Ordering::Relaxed);
        frame_push_payload_into(wire_seq, payload_buf, frame_buf).ok()?;
        Some(Bytes::copy_from_slice(frame_buf))
    }

    pub(crate) fn flush_all_backpressured(&self) -> (bool, bool) {
        let Some(wire) = self.wire.get() else {
            return (false, self.has_backpressured.load(Ordering::Acquire));
        };
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if st.backpressured_peers.is_empty() {
            self.has_backpressured.store(false, Ordering::Release);
            return (false, false);
        }
        let mut delivered_any = false;
        let mut idx = 0usize;
        while idx < st.backpressured_peers.len() {
            let sid = st.backpressured_peers[idx];
            let Some(seq) = st
                .peers
                .get(&sid)
                .filter(|p| p.pending_invalidate_all)
                .map(|p| p.pending_invalidate_all_seq.max(st.current_seq))
            else {
                st.backpressured_peers.swap_remove(idx);
                continue;
            };
            let HubState {
                ref mut scratch_payload,
                ref mut scratch_frame,
                ..
            } = *st;
            let Some(frame) =
                self.encode_invalidate_frame_with(seq, true, &[], scratch_payload, scratch_frame)
            else {
                idx += 1;
                continue;
            };
            match wire.try_send_to_peer(sid, frame) {
                Ok(()) => {
                    delivered_any = true;
                    st.clear_backpressured(sid, seq);
                }
                Err(NvWireTransportError::Backpressure(_)) => {
                    idx += 1;
                }
                Err(_) => {
                    st.backpressured_peers.swap_remove(idx);
                }
            }
        }
        let still_pending = !st.backpressured_peers.is_empty();
        self.has_backpressured.store(still_pending, Ordering::Release);
        (delivered_any, still_pending)
    }
}

pub(crate) async fn run_backpressure_flusher(weak: Weak<HubShared>, notify: Arc<Notify>) {
    let mut backoff = BACKPRESSURE_FLUSH_INITIAL;
    loop {
        let notified = notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();

        let Some(shared) = weak.upgrade() else {
            break;
        };

        if !shared.has_backpressured.load(Ordering::Acquire) {
            backoff = BACKPRESSURE_FLUSH_INITIAL;
            drop(shared);
            notified.await;
            continue;
        }

        let (delivered_any, still_pending) = shared.flush_all_backpressured();
        drop(shared);
        if !still_pending {
            backoff = BACKPRESSURE_FLUSH_INITIAL;
            notified.await;
            continue;
        }

        let wait = if delivered_any {
            backoff = BACKPRESSURE_FLUSH_INITIAL;
            backoff
        } else {
            let cur = backoff;
            backoff = backoff.saturating_mul(2).min(BACKPRESSURE_FLUSH_MAX);
            cur
        };
        tokio::select! {
            biased;
            _ = notified => {
                backoff = BACKPRESSURE_FLUSH_INITIAL;
            }
            _ = tokio::time::sleep(wait) => {}
        }
    }
}

const EPOCH_SEED: u64 = 0x4E56_455F_5055_5348; // "NV_PUSH"
static NEXT_EPOCH_SALT: AtomicU64 = AtomicU64::new(1);

pub(crate) fn generate_epoch() -> u64 {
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
