//! Shared zero-allocation CSS 2.1 Appendix E stacking tree & containing-block clip/scroll plan
//! consumed by both [`super::LaidOutScene`] hit-testing and `SkiaBackend`'s retained compositor.
//!
//! Every node/item/scope/clip record is a strictly `Copy` POD stored in flat, capacity-retaining
//! `Vec`s so rebuilding or in-place z-resorting performs **0 heap allocations** in steady state.

use nativeview_store::{NodeId, NodeStore, NvTable};
use nativeview_tables::tables::{
    Accessibility, Display, Interaction, Layout, Overlay, Responsive, Scroll, TextContent,
    Transform as TransformTable, Visual,
};

use super::ResolvedOverlay;

mod band;
mod build;
mod spatial;
mod style;
mod types;

pub use band::{
    BAND_CULL_MIN_ITEMS, BandAxis, ItemOutsetPads, ScopeBand, visible_item_band, visible_point_band,
};
pub use spatial::{SPATIAL_GRID_THRESHOLD, ScopeSpatialGrid};
pub use style::{
    SceneStackingStyleSource, StackingNodeRole, StackingOverrides, StackingStyleSource,
    bucket_for_sc_z, classify_node_sc_with_parent_display, resolve_node_sc_state,
};
pub(crate) use style::box_parent_display;
pub(crate) use types::ScopeSortFlags;
pub use types::{
    CS_CLIPS, CS_HAS_BORDER_SHAPE, CS_HAS_CLIP_PATH, CS_HAS_SCROLL, CS_IS_STICKY, CS_IS_TOP_LAYER,
    CS_IS_TRANSFORM, ClipScrollIdx, ClipScrollNode, ItemCount, ItemPaintPhase,
    SCOPE_ALL_DESC_CLIPPED, SCOPE_CLIPS, SCOPE_HAS_CLIPPING_DESCENDANT, SCOPE_HAS_SCROLL,
    SCOPE_IS_MODAL, SCOPE_IS_STICKY, SCOPE_IS_TOP_LAYER, ScopeIdx, ScopeKind, StackingBucket,
    StackingItem, StackingScope, TopLayerScope, ZOrder,
};

#[derive(Debug, Clone, Copy)]
pub(crate) struct DfsFrame {
    pub(crate) id: NodeId,
    pub(crate) cur_sc: ScopeIdx,
    pub(crate) cur_inflow_owner: ScopeIdx,
    pub(crate) box_parent_display: Display,
    pub(crate) box_clip: ClipScrollIdx,
    pub(crate) abs_clip: ClipScrollIdx,
    pub(crate) fixed_clip: ClipScrollIdx,
    pub(crate) inherited_hidden: bool,
    pub(crate) depth: u16,
    pub(crate) parent_clip_order: u32,
    pub(crate) is_root_of_pass: bool,
    pub(crate) is_top_layer_root: bool,
}

pub(crate) const BUCKET_NONE: u8 = u8::MAX;

/// Word mask of every `Layout` field read by [`StackingPlan::build`] / `StyleCascade::stacking_style`.
const LAYOUT_STACKING_WORDS: u32 =
    Layout::DISPLAY.word_mask()
        | Layout::POSITION.word_mask()
        | Layout::CONTAINER_TYPE.word_mask()
        | Layout::ORDER.word_mask();

/// Word mask of every `Visual` field read by [`StackingPlan::build`] / `StyleCascade::stacking_style`.
const VISUAL_STACKING_WORDS: u32 =
    Visual::Z_INDEX.word_mask()
        | Visual::OPACITY.word_mask()
        | Visual::ISOLATION.word_mask()
        | Visual::MIX_BLEND_MODE.word_mask()
        | Visual::VISIBILITY.word_mask()
        | Visual::OVERFLOW_X.word_mask()
        | Visual::OVERFLOW_Y.word_mask()
        | Visual::CLIP_PATH.word_mask()
        | Visual::BORDER_SHAPE.word_mask()
        | Visual::FILTER.word_mask()
        | Visual::BACKDROP_FILTER.word_mask()
        | Visual::MASK_IMAGE.word_mask();

/// Word mask of `Interaction` fields that affect stacking / hit-testing even without `StyleRules`
/// (hit outsets pad the hit plan's bands and spatial grids).
const INTERACTION_BASE_STACKING_WORDS: u32 =
    Interaction::CAPTURES_TEXT_KEYS.word_mask()
        | Interaction::POINTER_EVENTS.word_mask()
        | crate::scene::hit::HIT_OUTSET_WORDS;

/// Word mask of `Interaction` fields read only when `StyleRules` is present in the store.
const INTERACTION_STATE_RULE_WORDS: u32 = Interaction::IS_GROUP.word_mask()
    | Interaction::IS_PEER.word_mask()
    | Interaction::DISABLED.word_mask();

/// Word mask of `Accessibility` fields read by `semantic_state_of` when `StyleRules` is present.
pub(crate) const ACCESSIBILITY_STATE_RULE_WORDS: u32 = Accessibility::CHECKED.word_mask()
    | Accessibility::SELECTED.word_mask()
    | Accessibility::EXPANDED.word_mask()
    | Accessibility::INVALID.word_mask()
    | Accessibility::READ_ONLY.word_mask()
    | Accessibility::PRESSED.word_mask()
    | Accessibility::BUSY.word_mask()
    | Accessibility::REQUIRED.word_mask()
    | Accessibility::CURRENT.word_mask()
    | Accessibility::HAS_POPUP.word_mask();

/// Word mask of `Responsive` fields that can change effective display/position/stacking patches.
const RESPONSIVE_STACKING_WORDS: u32 = Responsive::SHOW_ON_WIDTHS.word_mask()
    | Responsive::SHOW_ON_ENV.word_mask()
    | Responsive::STYLE_RULES.word_mask()
    | Responsive::SELECTOR_META.word_mask()
    | Responsive::CONTAINER_NAME.word_mask();

// Compile-time guard: paint-only `Visual` fields must never share a word with stacking inputs,
// so mutating background/border/radius/shadow/outline colors or widths never invalidates `StackingPlan`.
const _: () = {
    const VISUAL_PAINT_ONLY_WORDS: u32 =
        Visual::BACKGROUND.word_mask()
            | Visual::BORDER_COLOR.word_mask()
            | Visual::BORDER_WIDTH.word_mask()
            | Visual::BORDER_RADIUS.word_mask()
            | Visual::BOX_SHADOWS.word_mask()
            | Visual::BACKGROUND_FILL.word_mask()
            | Visual::OUTLINE_COLOR.word_mask()
            | Visual::OUTLINE_WIDTH.word_mask()
            | Visual::OUTLINE_OFFSET.word_mask();
    assert!((VISUAL_STACKING_WORDS & VISUAL_PAINT_ONLY_WORDS) == 0);
};

/// Returns `true` when any node in `store` has ever had `Responsive::style_rules` written or detached.
#[inline]
pub(crate) fn store_has_state_rules(store: &NodeStore) -> bool {
    store.table_words_epoch(Responsive::slot(), Responsive::STYLE_RULES.word_mask()) != 0
}

/// Monotonic commit epoch of every `NodeStore` mutation that can affect [`StackingPlan::build`] or
/// `SceneStackingStyleSource`, ignoring paint-only (`Visual::background`, `border_color`,
/// `Typography`, `TextContent::text`, non-semantic ARIA) and sizing-only mutations.
#[inline]
pub(crate) fn store_stacking_epoch(store: &NodeStore, has_state_rules: bool) -> u64 {
    let mut ep = store
        .structure_epoch()
        .max(store.stacking_context_tables_epoch())
        .max(store.ephemeral_resource_epoch())
        .max(store.table_words_epoch(Layout::slot(), LAYOUT_STACKING_WORDS))
        .max(store.table_words_epoch(Visual::slot(), VISUAL_STACKING_WORDS))
        .max(store.table_epoch(TransformTable::slot()))
        .max(store.table_epoch(Overlay::slot()))
        .max(store.table_attach_epoch(Scroll::slot()))
        .max(store.table_attach_epoch(TextContent::slot()))
        .max(store.table_words_epoch(Interaction::slot(), INTERACTION_BASE_STACKING_WORDS))
        .max(store.table_words_epoch(Responsive::slot(), RESPONSIVE_STACKING_WORDS));
    if has_state_rules {
        ep = ep
            .max(store.table_words_epoch(Interaction::slot(), INTERACTION_STATE_RULE_WORDS))
            .max(store.table_words_epoch(Accessibility::slot(), ACCESSIBILITY_STATE_RULE_WORDS));
    }
    ep
}

/// Flat, zero-allocation reusable CSS 2.1 Appendix E stacking tree and clip/scroll graph.
#[derive(Debug, Clone, Default)]
pub struct StackingPlan {
    /// Document root stacking scope, or `None` when the tree is empty/hidden.
    pub root: Option<ScopeIdx>,
    /// Top-layer scopes in back-to-front paint order: open overlays, then promoted nodes.
    pub top_layers: Vec<TopLayerScope>,
    /// The `promoted` input of the last [`Self::build`] (back to front).
    pub(crate) promoted: Vec<NodeId>,
    /// Flat arena of all stacking scopes referenced by [`ScopeIdx`].
    pub scopes: Vec<StackingScope>,
    /// Flat CSR array of all ordered [`StackingItem`] entries across all scopes.
    pub ordered_items: Vec<StackingItem>,
    /// Flat arena of containing-block [`ClipScrollNode`] entries referenced by [`ClipScrollIdx`].
    pub clips: Vec<ClipScrollNode>,
    /// Dense `NodeId::index() -> ScopeIdx` (`ScopeIdx::NONE` if leaf/absent).
    pub node_to_scope: Vec<ScopeIdx>,
    /// Dense `NodeId::index() -> index in ordered_items` (`u32::MAX` if root/absent).
    pub node_to_item: Vec<u32>,
    /// Per-scope own clip/scroll handle (`ClipScrollIdx::NONE` if unclipped/unshifted).
    pub scope_child_cs: Vec<ClipScrollIdx>,
    /// Precomputed viewport-banded culling metadata parallel to [`Self::scopes`].
    pub scope_bands: Vec<ScopeBand>,
    /// Per-scope index into [`Self::spatial_grids`] (`u32::MAX` when no spatial grid is active).
    pub(crate) scope_spatial_idx: Vec<u32>,
    /// Capacity-retaining pool of per-scope 2D spatial hash grids for large scopes.
    pub(crate) spatial_grids: Vec<ScopeSpatialGrid>,
    /// Number of active entries in [`Self::spatial_grids`] for the current build.
    pub(crate) spatial_grids_used: usize,
    /// Dense 1-bit-per-slot bitset: live visited node itself clips overflow.
    pub(crate) clipping_self_bits: Vec<u64>,
    /// Dense 1-bit-per-slot bitset: live visited node has >= 1 clipping descendant.
    pub(crate) clipping_descendant_bits: Vec<u64>,
    /// Dense generation tag (`generation + 1`, `0` = unvisited/detached/`display: none`).
    pub(crate) visited_node_gens: Vec<u16>,
    /// `true` iff at least one `ClipScrollNode` in [`Self::clips`] has [`CS_CLIPS`] set.
    pub(crate) has_any_clip: bool,
    // --- Reusable build scratch (cleared, never shrunk, 0 steady-state allocations) ---
    pub(crate) dfs_stack: Vec<DfsFrame>,
    pub(crate) staging: Vec<(ScopeIdx, StackingItem)>,
    pub(crate) scope_counts: Vec<u32>,
    pub(crate) write_cursors: Vec<u32>,
    pub(crate) scope_sort_flags: Vec<ScopeSortFlags>,
    pub(crate) scope_last_bucket: Vec<u8>,
    pub(crate) clip_order: Vec<(NodeId, u32, bool)>,
    pub(crate) scope_extents: Vec<band::ScopeExtentScratch>,
    pub(crate) extent_stack: Vec<ScopeIdx>,
    pub(crate) extent_order: Vec<ScopeIdx>,
    /// Scratch buffers for stably sorting Flex/Grid children by CSS `order` (0 steady-state allocs).
    pub(crate) order_scratch: Vec<(i32, u32, DfsFrame)>,
    pub(crate) contents_scratch: Vec<(NodeId, bool, u32, u16)>,
}

impl StackingPlan {
    /// Clears all scopes, items, clips, and lookup tables while retaining allocated capacities.
    pub fn clear(&mut self) {
        self.root = None;
        self.top_layers.clear();
        self.promoted.clear();
        self.scopes.clear();
        self.ordered_items.clear();
        self.clips.clear();
        self.node_to_scope.fill(ScopeIdx::NONE);
        self.node_to_item.fill(u32::MAX);
        self.scope_child_cs.clear();
        self.scope_bands.clear();
        self.clear_scope_spatial_grids();
        self.clipping_self_bits.fill(0);
        self.clipping_descendant_bits.fill(0);
        self.visited_node_gens.fill(0);
        self.has_any_clip = false;
        self.dfs_stack.clear();
        self.staging.clear();
        self.scope_counts.clear();
        self.write_cursors.clear();
        self.scope_sort_flags.clear();
        self.scope_last_bucket.clear();
        self.clip_order.clear();
        self.scope_extents.clear();
        self.extent_stack.clear();
        self.extent_order.clear();
        self.order_scratch.clear();
        self.contents_scratch.clear();
    }

    /// Returns `true` when neither a document root scope nor any top-layer scope exists.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.root.is_none() && self.top_layers.is_empty()
    }

    /// Returns the ordered [`StackingItem`] slice belonging to `scope`.
    #[inline]
    pub fn scope_items(&self, scope: ScopeIdx) -> &[StackingItem] {
        let Some(s) = self.scopes.get(scope.index()) else {
            return &[];
        };
        let start = s.items_start as usize;
        let end = start.saturating_add(s.items_len.as_usize());
        self.ordered_items.get(start..end).unwrap_or(&[])
    }

    /// Looks up the [`ScopeIdx`] owned by `id`, or `None` if `id` does not own a scope.
    #[inline]
    pub fn scope_for_node(&self, id: NodeId) -> Option<ScopeIdx> {
        let &s = self.node_to_scope.get(id.index())?;
        if s.is_none() {
            return None;
        }
        (self.scopes.get(s.index()).is_some_and(|sc| sc.node_id == id)).then_some(s)
    }

    /// Looks up the index in [`Self::ordered_items`] for `id`, or `None` if root/absent.
    #[inline]
    pub fn item_idx_for_node(&self, id: NodeId) -> Option<usize> {
        let &idx = self.node_to_item.get(id.index())?;
        if idx == u32::MAX {
            return None;
        }
        let i = idx as usize;
        (self.ordered_items.get(i).is_some_and(|it| it.node_id == id)).then_some(i)
    }

    /// Returns the enclosing [`ScopeIdx`] whose `ordered_items` span owns `id`'s [`StackingItem`],
    /// or `None` if `id` is a root scope or absent from this plan (O(1) for scope owners,
    /// O(log #scopes) zero-alloc binary search for leaf items).
    #[inline]
    pub fn owner_scope_for_node(&self, id: NodeId) -> Option<ScopeIdx> {
        if let Some(s) = self.scope_for_node(id) {
            let parent = self.scopes[s.index()].parent_scope;
            return parent.is_some().then_some(parent);
        }
        let item_idx = self.item_idx_for_node(id)?;
        let s = self
            .scopes
            .partition_point(|sc| (sc.items_start as usize) + sc.items_len.as_usize() <= item_idx);
        let sc = self.scopes.get(s)?;
        let start = sc.items_start as usize;
        let end = start + sc.items_len.as_usize();
        (item_idx >= start && item_idx < end).then_some(ScopeIdx(s as u32))
    }

    /// Returns the 1-based depth of clip node `idx` (`0` for [`ClipScrollIdx::NONE`]).
    #[inline]
    pub fn clip_depth(&self, idx: ClipScrollIdx) -> u16 {
        if idx.is_none() {
            0
        } else {
            self.clips.get(idx.index()).map_or(0, |c| c.depth)
        }
    }

    /// Lowest common ancestor of two [`ClipScrollIdx`] handles in `O(|depth_a - depth_b| + hops)`.
    #[inline]
    pub fn lca_clip(&self, mut a: ClipScrollIdx, mut b: ClipScrollIdx) -> ClipScrollIdx {
        if a == b {
            return a;
        }
        if a.is_none() || b.is_none() {
            return ClipScrollIdx::NONE;
        }
        let mut da = self.clip_depth(a);
        let mut db = self.clip_depth(b);
        while da > db && a.is_some() {
            a = self.clips[a.index()].parent;
            da -= 1;
        }
        while db > da && b.is_some() {
            b = self.clips[b.index()].parent;
            db -= 1;
        }
        while a != b && a.is_some() && b.is_some() {
            a = self.clips[a.index()].parent;
            b = self.clips[b.index()].parent;
        }
        if a == b { a } else { ClipScrollIdx::NONE }
    }

    /// Re-sorts one scope's existing `ordered_items` span in place with **0 heap allocations**
    /// (called on 120 Hz `COMPOSITE` `z_index` changes that preserve SC membership).
    pub fn resort_scope_in_place(&mut self, scope: ScopeIdx) {
        let Some(s) = self.scopes.get(scope.index()).copied() else {
            return;
        };
        let start = s.items_start as usize;
        let end = start.saturating_add(s.items_len.as_usize());
        let Some(span) = self.ordered_items.get_mut(start..end) else {
            return;
        };
        if span.len() > 1 {
            span.sort_unstable_by_key(|it| (it.bucket as u8, it.z_index.0, it.tree_order));
        }
        let mut neg_end = 0u32;
        for (offset, it) in span.iter().enumerate() {
            if it.bucket == StackingBucket::NegSc {
                neg_end = (offset + 1) as u32;
            }
            if it.paint_phase != ItemPaintPhase::FgOnly {
                let nidx = it.node_id.index();
                if nidx < self.node_to_item.len() {
                    self.node_to_item[nidx] = (start + offset) as u32;
                }
            }
        }
        self.scopes[scope.index()].neg_end = neg_end;
        // Re-sorting may alter item order relative to cached band monotonicity or spatial indices.
        if let Some(b) = self.scope_bands.get_mut(scope.index()) {
            *b = ScopeBand::NONE;
        }
        self.invalidate_single_scope_spatial(scope);
    }

    /// Returns `true` iff `id` is a `RealStackingContext` item whose recorded `z_index` or bucket
    /// differs from `new_z` (read-only check for speculative fast-path bail-outs before mutating).
    #[inline]
    pub fn sc_item_z_changed(&self, id: NodeId, new_z: i32) -> bool {
        let Some(item_idx) = self.item_idx_for_node(id) else {
            return false;
        };
        let item = &self.ordered_items[item_idx];
        let new_bucket = bucket_for_sc_z(new_z);
        item.z_index.0 != new_z || item.bucket != new_bucket
    }

    /// Updates an existing `RealStackingContext` item's `z_index` & bucket in-place and returns
    /// its owning scope for [`Self::resort_scope_in_place`].
    #[inline]
    pub fn update_sc_item_z(&mut self, id: NodeId, new_z: i32) -> Option<ScopeIdx> {
        let item_idx = self.item_idx_for_node(id)?;
        let item = &mut self.ordered_items[item_idx];
        let new_bucket = bucket_for_sc_z(new_z);
        if item.z_index.0 == new_z && item.bucket == new_bucket {
            return None;
        }
        item.z_index = ZOrder(new_z);
        item.bucket = new_bucket;
        let child_scope = item.child_scope;
        self.scopes
            .get(child_scope.index())
            .map(|sc| sc.parent_scope)
            .filter(|s| s.is_some())
    }

    /// Returns `true` iff this plan was built from another `promoted` list or any live box
    /// disagrees with `style`'s transform or `clip-path` (incl. live clip overrides). Used by
    /// `LaidOutScene::hit_test_where_with_overrides` to rebuild on live animated `identity <->
    /// non-identity` transform, clip-override, or promotion flips without a store commit while
    /// staying 0-alloc.
    pub fn has_override_mismatch<S: StackingStyleSource>(
        &self,
        store: &NodeStore,
        style: &S,
        promoted: &[NodeId],
    ) -> bool {
        if self.promoted != promoted {
            return true;
        }
        for (s, sc) in self.scopes.iter().enumerate() {
            let cs = self.scope_child_cs[s];
            let own_clip_path = cs.is_some()
                && self.clips[cs.index()].owner == sc.node_id
                && self.clips[cs.index()].has_clip_path();
            if sc.has_transform != style.has_transform(store, sc.node_id)
                || own_clip_path != style.has_clip_path(store, sc.node_id)
            {
                return true;
            }
        }
        for item in &self.ordered_items {
            if item.child_scope.is_none()
                && (style.has_transform(store, item.node_id)
                    || style.has_clip_path(store, item.node_id))
            {
                return true;
            }
        }
        false
    }

    #[inline]
    pub(crate) fn recompute_scope_neg_end(&mut self, scope: ScopeIdx) {
        let s = self.scopes[scope.index()];
        let start = s.items_start as usize;
        let end = start + s.items_len.as_usize();
        let mut neg_end = 0u32;
        for (off, it) in self.ordered_items[start..end].iter().enumerate() {
            if it.bucket == StackingBucket::NegSc {
                neg_end = (off + 1) as u32;
            } else {
                break;
            }
        }
        self.scopes[scope.index()].neg_end = neg_end;
    }

    /// Rebuilds the entire stacking tree and clip/scroll graph in-place with **0 steady-state
    /// heap allocations** once capacity is warm.
    ///
    /// `promoted` lists visible nodes promoted into the top layer at paint time
    /// (`OVERRIDE_TOP_LAYER_PROMOTE`), back to front: each paints as its own top-layer scope
    /// above every open overlay, escaping ancestor clips and stacking contexts.
    pub fn build<S: StackingStyleSource>(
        &mut self,
        store: &NodeStore,
        open_overlays: &[ResolvedOverlay],
        promoted: &[NodeId],
        style: &S,
    ) {
        self.build_inner(store, NodeId::ROOT, open_overlays, promoted, style);
    }

    /// Rebuilds the stacking tree rooted at an arbitrary live subtree node `root` (with no
    /// top-layer overlays or promoted nodes), used for painting detached/hoisted subtrees.
    pub fn build_from_root<S: StackingStyleSource>(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        style: &S,
    ) {
        self.build_inner(store, root, &[], &[], style);
    }

    #[inline]
    pub(crate) fn alloc_scope(&mut self, scope: StackingScope, child_cs: ClipScrollIdx) -> ScopeIdx {
        let idx = ScopeIdx(self.scopes.len() as u32);
        let nidx = scope.node_id.index();
        if nidx < self.node_to_scope.len() {
            self.node_to_scope[nidx] = idx;
        }
        self.scopes.push(scope);
        self.scope_child_cs.push(child_cs);
        self.scope_counts.push(0);
        self.scope_sort_flags.push(ScopeSortFlags::default());
        self.scope_last_bucket.push(BUCKET_NONE);
        idx
    }

    #[inline]
    pub(crate) fn push_item(&mut self, owner: ScopeIdx, item: StackingItem) {
        let oi = owner.index();
        self.staging.push((owner, item));
        self.scope_counts[oi] += 1;
        let b = item.bucket as u8;
        let last = self.scope_last_bucket[oi];
        if item.bucket == StackingBucket::NegSc {
            self.scope_sort_flags[oi].mark_has_neg();
        } else if item.z_index.0 != 0 || (last != BUCKET_NONE && b < last) {
            self.scope_sort_flags[oi].mark_needs_sort();
        }
        self.scope_last_bucket[oi] = b;

        let cur_min = self.scopes[oi].min_descendant_clip;
        if item.clip_scroll != cur_min {
            let lca = self.lca_clip(cur_min, item.clip_scroll);
            self.scopes[oi].min_descendant_clip = lca;
        }
        if (self.scopes[oi].flags & SCOPE_ALL_DESC_CLIPPED) != 0 {
            let own_cs = self.scope_child_cs[oi];
            if !self.is_clip_descendant(item.clip_scroll, own_cs) {
                self.scopes[oi].flags &= !SCOPE_ALL_DESC_CLIPPED;
            }
        }
    }
}
