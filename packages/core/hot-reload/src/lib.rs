//! Direct O(1) [`AnchorKey`]-keyed Tier-1 hot-patching directly over [`Transaction`].
//!
//! - [`HotPatchIndex`] maps each [`AnchorKey`] directly to its live mounted [`NodeId`] instances
//!   ([`InlineNodes`], inline up to 2 instances, spilling to `Vec<NodeId>` for multi-instance
//!   `For` loops), eliminating positional `store.children(cur)[idx]` suffix walking.
//! - A generation-checked reverse [`NodeSlotTable`] evicts unmounted nodes in O(1) via swap-remove
//!   without ever aliasing recycled generations.
//! - [`PendingHotPatchQueue`] buffers incoming [`HotPatchMsg::TemplatePatch`] messages in a flat,
//!   bounded (`256` entries / `256 KiB`) reusable arena and drains them directly against
//!   `&mut Transaction<'_>` with zero steady-state heap allocations.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

mod apply;
mod queue;

use core::fmt;

use nativeview_engine::HotPatchMsg;
use nativeview_store::{NodeId, NodeSlotTable, Transaction};
use rustc_hash::FxHashMap;

pub use queue::{PendingHotPatchQueue, MAX_QUEUED_PATCHES, MAX_QUEUE_ARENA_BYTES};

/// Collision-free 64-bit `xxh64` anchor identity for a patchable `view!` site.
///
/// `AnchorKey::NONE` (`0`) is reserved for unkeyed patches (e.g. `target_test_id` or untargeted
/// exact `text_replacements`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct AnchorKey(pub u64);

impl AnchorKey {
    /// Sentinel value meaning "no anchor key".
    pub const NONE: Self = Self(0);

    #[inline]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    #[inline]
    pub const fn from_raw(raw: u64) -> Option<Self> {
        if raw == 0 { None } else { Some(Self(raw)) }
    }

    #[inline]
    pub const fn raw(self) -> u64 {
        self.0
    }

    #[inline]
    pub const fn is_none(self) -> bool {
        self.0 == 0
    }

    #[inline]
    pub const fn is_some(self) -> bool {
        self.0 != 0
    }
}

impl From<u64> for AnchorKey {
    #[inline]
    fn from(raw: u64) -> Self {
        Self(raw)
    }
}

impl From<AnchorKey> for u64 {
    #[inline]
    fn from(key: AnchorKey) -> Self {
        key.0
    }
}

impl fmt::Display for AnchorKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AnchorKey(0x{:016x})", self.0)
    }
}

/// Inline storage for up to 2 mounted [`NodeId`] instances under one [`AnchorKey`], spilling to a
/// `Vec<NodeId>` only for multi-instance `For` loops (`>= 3` live instances).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InlineNodes {
    Inline { len: u8, buf: [NodeId; 2] },
    Heap(Vec<NodeId>),
}

impl Default for InlineNodes {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl InlineNodes {
    #[inline]
    pub const fn new() -> Self {
        Self::Inline {
            len: 0,
            buf: [NodeId::NULL; 2],
        }
    }

    #[inline]
    pub fn as_slice(&self) -> &[NodeId] {
        match self {
            Self::Inline { len, buf } => &buf[..usize::from(*len)],
            Self::Heap(v) => v.as_slice(),
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        match self {
            Self::Inline { len, .. } => usize::from(*len),
            Self::Heap(v) => v.len(),
        }
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline]
    pub fn get(&self, idx: usize) -> Option<NodeId> {
        self.as_slice().get(idx).copied()
    }

    /// Appends `node` and returns its slot index for the reverse index.
    #[inline]
    pub fn push(&mut self, node: NodeId) -> u32 {
        match self {
            Self::Inline { len, buf } => {
                let n = usize::from(*len);
                if n < 2 {
                    buf[n] = node;
                    *len += 1;
                    n as u32
                } else {
                    let mut v = Vec::with_capacity(4);
                    v.push(buf[0]);
                    v.push(buf[1]);
                    v.push(node);
                    *self = Self::Heap(v);
                    2
                }
            }
            Self::Heap(v) => {
                let slot = v.len() as u32;
                v.push(node);
                slot
            }
        }
    }

    /// Removes the element at `idx` in O(1) via swap-remove.
    ///
    /// Returns `Some(moved_node)` if the last element was moved into `idx` (so its reverse-index
    /// slot must be updated to `idx`), or `None` if `idx` was the last element or out of bounds.
    #[inline]
    pub fn swap_remove(&mut self, idx: usize) -> Option<NodeId> {
        match self {
            Self::Inline { len, buf } => {
                let n = usize::from(*len);
                if idx >= n {
                    return None;
                }
                let last = n - 1;
                *len -= 1;
                if idx < last {
                    let moved = buf[last];
                    buf[idx] = moved;
                    buf[last] = NodeId::NULL;
                    Some(moved)
                } else {
                    buf[idx] = NodeId::NULL;
                    None
                }
            }
            Self::Heap(v) => {
                if idx >= v.len() {
                    return None;
                }
                v.swap_remove(idx);
                v.get(idx).copied()
            }
        }
    }
}

/// Reverse-index record binding a live [`NodeId`] back to its `(AnchorKey, slot_in_inline_nodes)`
/// for O(1) swap-remove eviction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ReverseAnchor {
    key: AnchorKey,
    slot: u32,
}

/// Reusable per-surface index mapping [`AnchorKey`] -> mounted [`NodeId`]s with O(1) swap-remove
/// eviction and reusable zero-alloc patch scratch buffers.
#[derive(Debug, Default)]
pub struct HotPatchIndex {
    anchors: FxHashMap<AnchorKey, InlineNodes>,
    /// Generation-checked reverse index for O(1) eviction on node destroy.
    node_anchors: NodeSlotTable<ReverseAnchor>,
    /// Reusable scratch buffers (0 eager allocations; warmed lazily on first patch).
    pub(crate) targets: Vec<NodeId>,
    pub(crate) stack: Vec<NodeId>,
    pub(crate) candidates: Vec<NodeId>,
    pub(crate) matched_text: Vec<NodeId>,
}

impl HotPatchIndex {
    /// Creates an empty index with zero eager heap allocations.
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Clears all live anchor bindings and scratch buffers.
    pub fn reset(&mut self) {
        self.anchors.clear();
        self.node_anchors.reset();
        self.targets.clear();
        self.stack.clear();
        self.candidates.clear();
        self.matched_text.clear();
    }

    /// Registers `node` under `key` in O(1).
    ///
    /// Ignores `NodeId::NULL` and `AnchorKey::NONE`. If `node` (exact generation) was already
    /// bound to another anchor, it is cleanly rebound without leaving dangling slots.
    pub fn register_anchor(&mut self, node: NodeId, key: AnchorKey) {
        if node.is_null() || key.is_none() {
            return;
        }
        if let Some(existing) = self.node_anchors.get(node) {
            if existing.key == key {
                return;
            }
            self.unbind_node(node);
        }
        let nodes = self.anchors.entry(key).or_default();
        let slot = nodes.push(node);
        self.node_anchors
            .insert(node, ReverseAnchor { key, slot });
    }

    /// Evicts `node` from the live anchor index in O(1) via swap-remove when unmounted or destroyed.
    ///
    /// Generation-checked: calling `unbind_node` with a stale generation leaves a newer node at
    /// the same index untouched.
    #[inline]
    pub fn unbind_node(&mut self, node: NodeId) {
        let Some(rev) = self.node_anchors.remove(node) else {
            return;
        };
        if let Some(nodes) = self.anchors.get_mut(&rev.key) {
            let idx = rev.slot as usize;
            if nodes.get(idx) == Some(node)
                && let Some(moved) = nodes.swap_remove(idx)
                && let Some(meta) = self.node_anchors.get_mut(moved)
            {
                meta.slot = rev.slot;
            }
        }
    }

    /// Returns the [`AnchorKey`] currently registered for `node` (generation-checked).
    #[inline]
    pub fn anchor_of(&self, node: NodeId) -> Option<AnchorKey> {
        self.node_anchors.get(node).map(|r| r.key)
    }

    /// Returns the slice of [`NodeId`]s currently bound under `key`.
    #[inline]
    pub fn nodes_for(&self, key: AnchorKey) -> &[NodeId] {
        self.anchors.get(&key).map_or(&[], InlineNodes::as_slice)
    }

    /// Returns the total number of live node-to-anchor bindings in the reverse table.
    #[inline]
    pub fn bound_node_count(&self) -> usize {
        self.node_anchors.len()
    }

    /// Applies one [`HotPatchMsg`] directly against `tx` with zero steady-state heap allocations.
    #[inline]
    pub fn apply_hot_patch_now(&mut self, tx: &mut Transaction<'_>, patch: &HotPatchMsg) -> bool {
        apply_hot_patch_now(self, tx, patch)
    }
}

/// Applies one [`HotPatchMsg::TemplatePatch`] directly onto `tx` using `index` for O(1)
/// [`AnchorKey`] resolution (with `target_test_id` and exact `text_replacements` fallback support).
pub fn apply_hot_patch_now(
    index: &mut HotPatchIndex,
    tx: &mut Transaction<'_>,
    patch: &HotPatchMsg,
) -> bool {
    apply::apply_hot_patch_msg(index, tx, patch)
}
