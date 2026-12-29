//! Flat inverted `Tag64` edge pool and 1,024-entry catch-up ring internals backing [`super`].

use std::collections::hash_map::RandomState;
use std::collections::HashMap;
use std::sync::Arc;

use nativeview_rpc::Tag64;

use super::types::{TagAuthorizer, TagInvalidationHubConfig, CATCHUP_RING_LEN};
use crate::codec::{MAX_PUSH_INVALIDATE_TAGS, MAX_PUSH_SYNC_TAGS};

pub(super) const NONE_IDX: u32 = u32::MAX;

/// Inline-backed tag buffer for ring entries (0 heap allocs for `<= 8` tags).
#[derive(Clone)]
pub(super) struct RingTags {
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
    pub(super) fn set(&mut self, tags: &[Tag64]) {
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
    pub(super) fn as_slice(&self) -> &[Tag64] {
        match &self.overflow {
            Some(v) => v.as_slice(),
            None => &self.inline[..self.inline_len as usize],
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct RingEntry {
    pub(super) seq: u64,
    pub(super) invalidate_all: bool,
    pub(super) tags: RingTags,
}

/// Flat doubly-linked edge linking one `(session_id, Tag64)` subscription.
#[derive(Debug, Clone, Copy)]
pub(super) struct SubEdge {
    pub(super) session_id: u32,
    pub(super) tag: Tag64,
    pub(super) next_for_tag: u32,
    pub(super) prev_for_tag: u32,
    pub(super) next_for_peer: u32,
    pub(super) prev_for_peer: u32,
}

pub(super) struct PeerSubState {
    pub(super) bearer_token: String,
    pub(super) first_edge: u32,
    pub(super) tag_count: usize,
    pub(super) push_opted_in: bool,
    pub(super) subscribe_all: bool,
    pub(super) pending_invalidate_all: bool,
    pub(super) pending_invalidate_all_seq: u64,
}

pub(super) struct HubState {
    pub(super) peers: HashMap<u32, PeerSubState, RandomState>,
    pub(super) tag_heads: HashMap<Tag64, u32, RandomState>,
    pub(super) peer_tag_edge: HashMap<(u32, Tag64), u32, RandomState>,
    pub(super) edges: Vec<SubEdge>,
    pub(super) free_edges: Vec<u32>,
    pub(super) subscribe_all_peers: Vec<u32>,
    pub(super) backpressured_peers: Vec<u32>,
    pub(super) scratch_targets: Vec<u32>,
    pub(super) scratch_payload: Vec<u8>,
    pub(super) scratch_frame: Vec<u8>,
    pub(super) ring: Box<[RingEntry]>,
    pub(super) current_seq: u64,
    pub(super) max_tags_per_peer: usize,
    pub(super) authorizer: Option<Arc<dyn TagAuthorizer>>,
}

impl HubState {
    pub(super) fn new(config: TagInvalidationHubConfig) -> Self {
        let ring = vec![RingEntry::default(); CATCHUP_RING_LEN].into_boxed_slice();
        Self {
            peers: HashMap::with_hasher(RandomState::new()),
            tag_heads: HashMap::with_hasher(RandomState::new()),
            peer_tag_edge: HashMap::with_hasher(RandomState::new()),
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

    pub(super) fn mark_backpressured(&mut self, session_id: u32, seq: u64) -> bool {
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

    pub(super) fn clear_backpressured(&mut self, session_id: u32, delivered_seq: u64) {
        if let Some(peer) = self.peers.get_mut(&session_id)
            && peer.pending_invalidate_all
            && peer.pending_invalidate_all_seq <= delivered_seq
        {
            peer.pending_invalidate_all = false;
            self.remove_backpressured_entry(session_id);
        }
    }

    pub(super) fn remove_backpressured_entry(&mut self, session_id: u32) {
        if let Some(pos) = self
            .backpressured_peers
            .iter()
            .position(|&sid| sid == session_id)
        {
            self.backpressured_peers.swap_remove(pos);
        }
    }

    pub(super) fn set_subscribe_all(&mut self, session_id: u32, enabled: bool) {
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

    pub(super) fn link_tag(&mut self, session_id: u32, tag: Tag64) -> bool {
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

    pub(super) fn unlink_edge(&mut self, edge_idx: u32) {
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

    pub(super) fn unlink_tag(&mut self, session_id: u32, tag: Tag64) -> bool {
        let Some(&edge_idx) = self.peer_tag_edge.get(&(session_id, tag)) else {
            return false;
        };
        self.unlink_edge(edge_idx);
        true
    }

    /// Unlinks every tag held by `session_id` in O(own tags).
    pub(super) fn clear_peer_tags(&mut self, session_id: u32) {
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

    pub(super) fn collect_targets_into(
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

    pub(super) fn collect_targets_into_scratch(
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
    peers: &HashMap<u32, PeerSubState, RandomState>,
    tag_heads: &HashMap<Tag64, u32, RandomState>,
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
