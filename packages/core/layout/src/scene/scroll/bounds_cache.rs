//! Incremental flat slot-indexed scroll content bounds cache (`overflowInset` / RN #59999, #60496).
//!
//! Stores per-scroll-container `(content_width, content_height)` in a single flat `Vec` indexed by
//! `NodeId::index()` (zero per-scroll heap allocations, generation-checked, O(1) epoch reset).
//! Recomputes a container's extent only when that container, its direct box children (flattening
//! `display: contents`), its `Scroll` row, or inherited writing direction changed.

use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_tables::tables::{Display, Interaction, Layout as NvLayout, Responsive, Scroll};

use crate::{MAX_TREE_DEPTH, StoreLayoutEngine};

use super::super::LaidOutScene;
use super::extent;

#[derive(Debug, Clone, Copy)]
struct ScrollBoundsSlot {
    node: NodeId,
    epoch: u64,
    content_w: f32,
    content_h: f32,
}

const EMPTY_SLOT: ScrollBoundsSlot = ScrollBoundsSlot {
    node: NodeId::NULL,
    epoch: 0,
    content_w: 0.0,
    content_h: 0.0,
};

/// Flat dense per-surface cache of scroll container `(content_width, content_height)` extents.
#[derive(Debug, Clone)]
pub(crate) struct ScrollBoundsCache {
    slots: Vec<ScrollBoundsSlot>,
    /// Monotonic validity epoch (`>= 1`); bumping invalidates every slot in O(1).
    epoch: u64,
    /// `(store.instance_id(), store.commit_epoch())` as of the last scene sync/layout.
    synced_store_key: Option<(u64, u64)>,
    /// Last observed `StoreLayoutEngine::responsive_epoch()`.
    last_responsive_epoch: u64,
    /// Diagnostic counters for tests & benchmarks.
    hits: u64,
    recomputes: u64,
}

impl Default for ScrollBoundsCache {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            epoch: 1,
            synced_store_key: None,
            last_responsive_epoch: 0,
            hits: 0,
            recomputes: 0,
        }
    }
}

impl ScrollBoundsCache {
    /// Returns `(cache_hits, recomputations)` recorded on this scene.
    #[inline]
    pub(crate) const fn stats(&self) -> (u64, u64) {
        (self.hits, self.recomputes)
    }

    /// Resets all cached slots and counters while retaining backing capacity.
    pub(crate) fn reset(&mut self) {
        self.slots.fill(EMPTY_SLOT);
        self.epoch = 1;
        self.synced_store_key = None;
        self.last_responsive_epoch = 0;
        self.hits = 0;
        self.recomputes = 0;
    }

    /// Invalidates every cached scroll content extent in O(1).
    #[inline]
    pub(crate) fn invalidate_all(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        if self.epoch == 0 {
            self.slots.fill(EMPTY_SLOT);
            self.epoch = 1;
        }
    }

    /// Invalidates the cached scroll content extent of `id` in O(1).
    #[inline]
    pub(crate) fn invalidate_node(&mut self, id: NodeId) {
        if let Some(slot) = self.slots.get_mut(id.index()) {
            slot.epoch = 0;
        }
    }

    /// Invalidates `id` and its nearest box-generating ancestor (climbing past any `display:
    /// contents` intermediates, since their children contribute directly to that box ancestor's
    /// scroll content extent).
    pub(crate) fn invalidate_node_and_box_parent(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        display_of: impl Fn(NodeId) -> Display,
    ) {
        self.invalidate_node(id);
        let mut cur = store.parent(id);
        for _ in 0..MAX_TREE_DEPTH {
            let Some(anc) = cur else {
                break;
            };
            self.invalidate_node(anc);
            if !store.is_live(anc) || display_of(anc) != Display::Contents {
                break;
            }
            cur = store.parent(anc).filter(|&p| p != anc);
        }
    }

    /// Synchronizes cache invalidations against a committed `ChangeSet` in O(changed).
    pub(crate) fn sync_changes(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        responsive_epoch: u64,
        display_of: impl Fn(NodeId) -> Display,
    ) {
        let store_key = (store.instance_id(), store.commit_epoch());
        if self
            .synced_store_key
            .is_some_and(|(sid, _)| sid != store_key.0)
        {
            self.invalidate_all();
        }
        self.synced_store_key = Some(store_key);
        if self.last_responsive_epoch != responsive_epoch {
            self.last_responsive_epoch = responsive_epoch;
            self.invalidate_all();
        }

        if changes.is_empty() {
            return;
        }

        for &id in &changes.removed {
            self.invalidate_node(id);
        }
        for &p in &changes.children {
            self.invalidate_node_and_box_parent(store, p, &display_of);
        }
        if let Some(tc) = changes.table(Scroll::slot()) {
            for &id in tc.nodes.iter().chain(&tc.detached) {
                self.invalidate_node(id);
            }
        }
        if let Some(tc) = changes.table(NvLayout::slot()) {
            let dir_bit = 1u32 << NvLayout::DIRECTION.word();
            let disp_bit = 1u32 << NvLayout::DISPLAY.word();
            if !tc.detached.is_empty() {
                // Detached `Layout` resets both `direction` (inherited) and `display`.
                self.invalidate_all();
                return;
            }
            for (&id, &mask) in tc.nodes.iter().zip(&tc.masks) {
                if (mask & dir_bit) != 0 {
                    // `direction` is inherited down subtrees: O(1) epoch invalidation.
                    self.invalidate_all();
                    return;
                }
                if (mask & disp_bit) != 0 {
                    self.invalidate_node_and_box_parent(store, id, &display_of);
                }
            }
        }
        if changes.table(Responsive::slot()).is_some() {
            self.invalidate_all();
            return;
        }
        if let Some(tc) = changes.table(Interaction::slot()) {
            if !tc.detached.is_empty()
                || tc
                    .nodes
                    .iter()
                    .any(|&id| super::super::state_rules_patch_direction(store, id))
            {
                self.invalidate_all();
                return;
            }
            for &id in &tc.nodes {
                self.invalidate_node_and_box_parent(store, id, &display_of);
            }
        }
    }

    /// Synchronizes cache invalidations after a `recompute_layout` pass.
    ///
    /// When `ran == false` and `responsive_epoch` did not change, every cached entry stays warm.
    pub(crate) fn after_layout(
        &mut self,
        store: &NodeStore,
        ran: bool,
        changed_rects: Option<&[NodeId]>,
        responsive_epoch: u64,
        display_of: impl Fn(NodeId) -> Display,
    ) {
        let store_key = (store.instance_id(), store.commit_epoch());
        if self
            .synced_store_key
            .is_some_and(|(sid, _)| sid != store_key.0)
        {
            self.invalidate_all();
        }
        self.synced_store_key = Some(store_key);
        if self.last_responsive_epoch != responsive_epoch {
            self.last_responsive_epoch = responsive_epoch;
            self.invalidate_all();
            return;
        }
        if !ran {
            return;
        }
        match changed_rects {
            None => self.invalidate_all(),
            Some(changed) => {
                for &id in changed {
                    self.invalidate_node_and_box_parent(store, id, &display_of);
                }
            }
        }
    }

    /// Returns `true` when the cache is synced with `store`'s current commit and `responsive_epoch`.
    #[inline]
    pub(crate) fn is_synced(&self, store: &NodeStore, responsive_epoch: u64) -> bool {
        self.synced_store_key == Some((store.instance_id(), store.commit_epoch()))
            && self.last_responsive_epoch == responsive_epoch
    }

    /// Looks up a cached `(content_w, content_h)` for `id` in O(1).
    #[inline]
    pub(crate) fn get(&mut self, store: &NodeStore, responsive_epoch: u64, id: NodeId) -> Option<(f32, f32)> {
        if !self.is_synced(store, responsive_epoch) {
            return None;
        }
        let slot = self.slots.get(id.index()).copied()?;
        if slot.epoch == self.epoch && slot.node == id {
            self.hits = self.hits.wrapping_add(1);
            Some((slot.content_w, slot.content_h))
        } else {
            None
        }
    }

    /// Records a newly computed `(content_w, content_h)` for `id` (0 allocs once capacity is warm).
    #[inline]
    pub(crate) fn insert(
        &mut self,
        store: &NodeStore,
        responsive_epoch: u64,
        id: NodeId,
        content: (f32, f32),
    ) {
        self.recomputes = self.recomputes.wrapping_add(1);
        if !self.is_synced(store, responsive_epoch) {
            return;
        }
        let idx = id.index();
        if idx >= self.slots.len() {
            let new_len = store.capacity().max(idx + 1);
            self.slots.resize(new_len, EMPTY_SLOT);
        }
        self.slots[idx] = ScrollBoundsSlot {
            node: id,
            epoch: self.epoch,
            content_w: content.0,
            content_h: content.1,
        };
    }

    /// Records a recomputation that returned `None` (unlaid-out node).
    #[inline]
    pub(crate) fn record_miss(&mut self) {
        self.recomputes = self.recomputes.wrapping_add(1);
    }
}

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// Cached implementation of [`Self::scroll_content_size`].
    pub(crate) fn scroll_content_size_cached(
        &self,
        store: &NodeStore,
        node_id: NodeId,
    ) -> Option<(f32, f32)> {
        if !store.is_live(node_id) {
            return None;
        }
        let resp_epoch = self.layout.responsive_epoch();
        let mut cache = self.scroll_bounds_cache.take();
        if let Some(hit) = cache.get(store, resp_epoch, node_id) {
            self.scroll_bounds_cache.set(cache);
            return Some(hit);
        }
        let cascade = self.style_cascade();
        let computed = extent::compute_scroll_content_size_rtl(
            store,
            |id| self.layout.layout_of(id),
            |id| cascade.display(store, id),
            node_id,
            cascade.is_rtl(store, node_id),
        );
        match computed {
            Some(sz) => cache.insert(store, resp_epoch, node_id, sz),
            None => cache.record_miss(),
        }
        self.scroll_bounds_cache.set(cache);
        computed
    }

    /// Returns `(hits, recomputes)` recorded by the incremental scroll content bounds cache.
    #[inline]
    pub fn scroll_bounds_cache_stats(&self) -> (u64, u64) {
        let cache = self.scroll_bounds_cache.take();
        let stats = cache.stats();
        self.scroll_bounds_cache.set(cache);
        stats
    }
}
