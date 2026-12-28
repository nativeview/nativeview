//! Zero-allocation node exclusion and subtree isolation filter for [`CompositorScene`] replay
//! (`ViewportSnapshot` / `SubtreeCapture`).

use nativeview_abi::NodeId;
use nativeview_store::NodeStore;

use crate::property_tree::ChunkIdx;
use crate::CompositorScene;

/// Controls which nodes paint during [`crate::replay_scene_into_filtered`].
///
/// - When `subtree_root` is `Some(root)`, only `root` and its descendants emit paint ops, while
///   ancestor transforms and scroll clips still establish exact world coordinates.
/// - Any node listed in `excluded` (along with its entire descendant subtree) is skipped cleanly.
/// - When `store` is provided, ancestry resolution walks the logical [`NodeStore`] parent chain
///   so top-layer nodes, scrims, `display: contents` wrappers, and folded inline text runs match
///   logical exclusions accurately without heap allocations.
#[derive(Clone, Copy, Default)]
pub struct ReplayFilter<'a> {
    /// Optional root node restricting painted output to that subtree.
    pub subtree_root: Option<NodeId>,
    /// Nodes (and all of their descendants) excluded from painted output.
    pub excluded: &'a [NodeId],
    /// Optional logical [`NodeStore`] used for exact ancestor membership checks.
    pub store: Option<&'a NodeStore>,
}

impl core::fmt::Debug for ReplayFilter<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ReplayFilter")
            .field("subtree_root", &self.subtree_root)
            .field("excluded", &self.excluded)
            .field("has_store", &self.store.is_some())
            .finish()
    }
}

impl<'a> ReplayFilter<'a> {
    /// Pass-through filter painting the entire scene.
    pub const NONE: Self = Self {
        subtree_root: None,
        excluded: &[],
        store: None,
    };

    /// Creates a viewport filter excluding every node in `excluded` (and their descendants).
    #[inline]
    #[must_use]
    pub const fn with_excluded(excluded: &'a [NodeId]) -> Self {
        Self {
            subtree_root: None,
            excluded,
            store: None,
        }
    }

    /// Creates a viewport filter backed by logical [`NodeStore`] ancestry.
    #[inline]
    #[must_use]
    pub const fn with_excluded_in_store(store: &'a NodeStore, excluded: &'a [NodeId]) -> Self {
        Self {
            subtree_root: None,
            excluded,
            store: Some(store),
        }
    }

    /// Creates a subtree filter painting only `root` and its non-excluded descendants.
    #[inline]
    #[must_use]
    pub const fn subtree(root: NodeId, excluded: &'a [NodeId]) -> Self {
        Self {
            subtree_root: Some(root),
            excluded,
            store: None,
        }
    }

    /// Creates a subtree filter backed by logical [`NodeStore`] ancestry.
    #[inline]
    #[must_use]
    pub const fn subtree_in_store(
        store: &'a NodeStore,
        root: NodeId,
        excluded: &'a [NodeId],
    ) -> Self {
        Self {
            subtree_root: Some(root),
            excluded,
            store: Some(store),
        }
    }

    /// Attaches a logical [`NodeStore`] for exact ancestry checks.
    #[inline]
    #[must_use]
    pub const fn with_store(mut self, store: &'a NodeStore) -> Self {
        self.store = Some(store);
        self
    }

    /// Returns `true` when neither a subtree root nor any excluded node is configured.
    #[inline]
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.subtree_root.is_none() && self.excluded.is_empty()
    }

    /// Returns `true` if any excluded node is a strict logical descendant of `ancestor`
    /// (requires [`Self::store`] to be set). Used by capture backends to detect folded inline
    /// text exclusions inside a cached paragraph container.
    #[inline]
    #[must_use]
    pub fn has_excluded_descendant(&self, ancestor: NodeId) -> bool {
        let Some(store) = self.store else {
            return false;
        };
        for &ex in self.excluded {
            if ex == ancestor {
                continue;
            }
            let mut cur = store.parent(ex);
            let mut steps = 0usize;
            while let Some(id) = cur {
                if id == ancestor {
                    return true;
                }
                let next = store.parent(id);
                if next == Some(id) || steps >= 512 {
                    break;
                }
                cur = next;
                steps += 1;
            }
        }
        false
    }

    /// Returns `true` if `node` itself is listed in [`Self::excluded`].
    #[inline]
    #[must_use]
    pub fn is_excluded_direct(&self, node: NodeId) -> bool {
        self.excluded.contains(&node)
    }

    /// Returns `true` if `node` or any logical/chunk ancestor of `node` is listed in
    /// [`Self::excluded`] (zero allocations).
    #[inline]
    #[must_use]
    pub fn is_excluded(&self, scene: &CompositorScene, node: NodeId) -> bool {
        if self.excluded.is_empty() {
            return false;
        }
        if let Some(store) = self.store {
            let mut cur = Some(node);
            let mut steps = 0usize;
            while let Some(id) = cur {
                if self.excluded.contains(&id) {
                    return true;
                }
                let next = store.parent(id);
                if next == Some(id) || steps >= 512 {
                    break;
                }
                cur = next;
                steps += 1;
            }
            return false;
        }
        let Some(mut cidx) = scene.live_chunk_idx(node) else {
            return self.excluded.contains(&node);
        };
        let mut steps = 0usize;
        while cidx.is_some() && steps < 512 {
            let meta = &scene.chunks[cidx.index()];
            if self.excluded.contains(&meta.node_id) {
                return true;
            }
            let parent = meta.parent_chunk;
            if parent == cidx || parent == ChunkIdx::NONE {
                break;
            }
            cidx = parent;
            steps += 1;
        }
        false
    }

    /// Returns `true` if `node` should emit paint operations under this filter (zero allocations).
    #[inline]
    #[must_use]
    pub fn should_paint_node(&self, scene: &CompositorScene, node: NodeId) -> bool {
        if self.is_empty() {
            return true;
        }
        if let Some(store) = self.store {
            let mut in_subtree = self.subtree_root.is_none();
            let mut cur = Some(node);
            let mut steps = 0usize;
            while let Some(id) = cur {
                if self.excluded.contains(&id) {
                    return false;
                }
                if let Some(root) = self.subtree_root
                    && id == root
                {
                    in_subtree = true;
                }
                let next = store.parent(id);
                if next == Some(id) || steps >= 512 {
                    break;
                }
                cur = next;
                steps += 1;
            }
            return in_subtree;
        }
        let Some(mut cidx) = scene.live_chunk_idx(node) else {
            return false;
        };
        let mut in_subtree = self.subtree_root.is_none();
        let mut steps = 0usize;
        while cidx.is_some() && steps < 512 {
            let meta = &scene.chunks[cidx.index()];
            if self.excluded.contains(&meta.node_id) {
                return false;
            }
            if let Some(root) = self.subtree_root
                && meta.node_id == root
            {
                in_subtree = true;
            }
            let parent = meta.parent_chunk;
            if parent == cidx || parent == ChunkIdx::NONE {
                break;
            }
            cidx = parent;
            steps += 1;
        }
        in_subtree
    }
}
