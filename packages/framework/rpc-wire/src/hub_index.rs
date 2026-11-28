//! Flat inverted `Tag64` edge pool and 1,024-entry catch-up ring internals backing [`crate::hub`].

use core::hash::{BuildHasher, Hasher};
use std::collections::HashMap;
use std::sync::Arc;

use nve_rpc::Tag64;

use crate::hub::{TagAuthorizer, TagInvalidationHubConfig, CATCHUP_RING_LEN};
use crate::wire_codec::{MAX_PUSH_INVALIDATE_TAGS, MAX_PUSH_SYNC_TAGS};

pub(crate) const NONE_IDX: u32 = u32::MAX;

/// Identity hasher for already-hashed `Tag64` (`xxh64`) and dense `u32` session keys.
#[derive(Clone, Copy, Default)]
pub(crate) struct IdentityBuildHasher;

#[derive(Default)]
pub(crate) struct IdentityHasher(u64);

impl Hasher for IdentityHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = self.0.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ u64::from(b);
        }
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.0 = u64::from(i).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = i;
    }
}

impl BuildHasher for IdentityBuildHasher {
    type Hasher = IdentityHasher;

    #[inline]
    fn build_hasher(&self) -> IdentityHasher {
        IdentityHasher::default()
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
    pub(crate) subscribe_all: bool,
    pub(crate) pending_invalidate_all: bool,
    pub(crate) pending_invalidate_all_seq: u64,
}

pub(crate) struct HubState {
    pub(crate) peers: HashMap<u32, PeerSubState, IdentityBuildHasher>,
    pub(crate) tag_heads: HashMap<Tag64, u32, IdentityBuildHasher>,
    pub(crate) peer_tag_edge: HashMap<(u32, Tag64), u32>,
    pub(crate) edges: Vec<SubEdge>,
    pub(crate) free_edges: Vec<u32>,
    pub(crate) subscribe_all_peers: Vec<u32>,
    pub(crate) ring: Box<[RingEntry]>,
    pub(crate) current_seq: u64,
    pub(crate) max_tags_per_peer: usize,
    pub(crate) authorizer: Option<Arc<dyn TagAuthorizer>>,
}

impl HubState {
    pub(crate) fn new(config: TagInvalidationHubConfig) -> Self {
        let ring = vec![RingEntry::default(); CATCHUP_RING_LEN].into_boxed_slice();
        Self {
            peers: HashMap::with_hasher(IdentityBuildHasher),
            tag_heads: HashMap::with_hasher(IdentityBuildHasher),
            peer_tag_edge: HashMap::new(),
            edges: Vec::new(),
            free_edges: Vec::new(),
            subscribe_all_peers: Vec::new(),
            ring,
            current_seq: 0,
            max_tags_per_peer: config
                .max_subscribed_tags_per_peer
                .clamp(1, MAX_PUSH_SYNC_TAGS),
            authorizer: config.authorizer,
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
        out.clear();
        if invalidate_all || tags.len() > MAX_PUSH_INVALIDATE_TAGS {
            for &sid in self.peers.keys() {
                if exclude_session != Some(sid) {
                    out.push(sid);
                }
            }
            return;
        }
        for &tag in tags {
            let mut cur = self.tag_heads.get(&tag).copied().unwrap_or(NONE_IDX);
            while cur != NONE_IDX {
                let edge = self.edges[cur as usize];
                if exclude_session != Some(edge.session_id) && !out.contains(&edge.session_id) {
                    out.push(edge.session_id);
                }
                cur = edge.next_for_tag;
            }
        }
        for &sid in &self.subscribe_all_peers {
            if exclude_session != Some(sid) && !out.contains(&sid) {
                out.push(sid);
            }
        }
    }
}
