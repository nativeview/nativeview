//! Zero-allocation iterative CSR builder for [`super::StackingPlan`].

use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{Display, Interaction, Overlay, Position, TextContent};

use crate::MAX_TREE_DEPTH;

use super::super::ResolvedOverlay;
use super::{
    CS_CLIPS, CS_HAS_BORDER_SHAPE, CS_HAS_CLIP_PATH, CS_HAS_SCROLL, CS_IS_STICKY, CS_IS_TOP_LAYER,
    CS_IS_TRANSFORM, ClipScrollIdx, ClipScrollNode, DfsFrame, ItemCount, ItemPaintPhase,
    SCOPE_ALL_DESC_CLIPPED, SCOPE_CLIPS, SCOPE_HAS_CLIPPING_DESCENDANT, SCOPE_HAS_SCROLL,
    SCOPE_IS_MODAL, SCOPE_IS_STICKY, SCOPE_IS_TOP_LAYER, ScopeIdx, ScopeKind, StackingBucket,
    StackingItem, StackingPlan, StackingScope, TopLayerScope, ZOrder,
};
use super::style::{
    StackingStyleSource, bucket_for_sc_z, classify_node_sc_with_parent_display, inner_display,
};

#[inline(always)]
fn visited_gen_tag(id: NodeId) -> u16 {
    u16::from(id.generation()) + 1
}

#[inline(always)]
fn bit_get(words: &[u64], idx: usize) -> bool {
    let w = idx >> 6;
    words.get(w).is_some_and(|&bits| (bits & (1u64 << (idx & 63))) != 0)
}

#[inline(always)]
fn bit_set(words: &mut [u64], idx: usize) {
    let w = idx >> 6;
    if let Some(slot) = words.get_mut(w) {
        *slot |= 1u64 << (idx & 63);
    }
}

impl StackingPlan {
    /// Returns `true` iff at least one live, non-`display: none` descendant of `id` clips overflow
    /// (O(1) flat bitset query; returns `false` for detached, hidden, or recycled nodes).
    #[inline]
    pub fn has_clipping_descendant(&self, id: NodeId) -> bool {
        if !self.has_any_clip {
            return false;
        }
        let idx = id.index();
        self.visited_node_gens.get(idx).copied() == Some(visited_gen_tag(id))
            && bit_get(&self.clipping_descendant_bits, idx)
    }

    /// Returns `true` iff live visited node `id` itself clips overflow (`overflow != visible` or
    /// `Scroll`; O(1) flat bitset query).
    #[inline]
    pub fn node_clips(&self, id: NodeId) -> bool {
        if !self.has_any_clip {
            return false;
        }
        let idx = id.index();
        self.visited_node_gens.get(idx).copied() == Some(visited_gen_tag(id))
            && bit_get(&self.clipping_self_bits, idx)
    }

    /// Returns `true` iff `id` itself or any live descendant in its subtree clips overflow (O(1)).
    #[inline]
    pub fn subtree_has_clip(&self, id: NodeId) -> bool {
        if !self.has_any_clip {
            return false;
        }
        let idx = id.index();
        self.visited_node_gens.get(idx).copied() == Some(visited_gen_tag(id))
            && (bit_get(&self.clipping_self_bits, idx)
                || bit_get(&self.clipping_descendant_bits, idx))
    }

    /// Returns `true` iff any live node in the entire plan clips overflow (O(1)).
    #[inline]
    pub const fn has_any_clip(&self) -> bool {
        self.has_any_clip
    }

    /// Returns the [`ClipScrollIdx`] established by `scope`'s owner (or its inherited clip if none).
    #[inline]
    pub fn scope_child_cs(&self, scope: ScopeIdx) -> ClipScrollIdx {
        self.scope_child_cs
            .get(scope.index())
            .copied()
            .unwrap_or(ClipScrollIdx::NONE)
    }

    /// Returns `true` iff `idx` equals `ancestor` or descends from `ancestor` in [`Self::clips`].
    #[inline]
    pub(crate) fn is_clip_descendant(
        &self,
        mut idx: ClipScrollIdx,
        ancestor: ClipScrollIdx,
    ) -> bool {
        if ancestor.is_none() {
            return true;
        }
        if idx == ancestor {
            return true;
        }
        if idx.is_none() {
            return false;
        }
        let target_depth = self.clip_depth(ancestor);
        let mut cur_depth = self.clip_depth(idx);
        while cur_depth > target_depth && idx.is_some() {
            idx = self.clips[idx.index()].parent;
            cur_depth -= 1;
        }
        idx == ancestor
    }

    /// Rebuilds the entire stacking tree and clip/scroll graph in-place with **0 steady-state
    /// heap allocations** once capacity is warm.
    ///
    /// `promoted` lists visible nodes promoted into the top layer at paint time
    /// (`OVERRIDE_TOP_LAYER_PROMOTE`), back to front: each paints as its own top-layer scope
    /// above every open overlay, escaping ancestor clips and stacking contexts.
    pub(crate) fn build_inner<S: StackingStyleSource>(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        open_overlays: &[ResolvedOverlay],
        promoted: &[NodeId],
        style: &S,
    ) {
        self.clear();
        let cap = store.capacity();
        if self.node_to_scope.len() < cap {
            self.node_to_scope.resize(cap, ScopeIdx::NONE);
        }
        if self.node_to_item.len() < cap {
            self.node_to_item.resize(cap, u32::MAX);
        }
        let bit_words = cap.div_ceil(64);
        if self.clipping_self_bits.len() < bit_words {
            self.clipping_self_bits.resize(bit_words, 0);
        }
        if self.clipping_descendant_bits.len() < bit_words {
            self.clipping_descendant_bits.resize(bit_words, 0);
        }
        if self.visited_node_gens.len() < cap {
            self.visited_node_gens.resize(cap, 0);
        }

        let mut next_tree_order = 0u32;

        // Pass 1: Root tree (skipping `Overlay` nodes — open ones build in Pass 2).
        if store.is_live(root) && !style.is_display_none(store, root) {
            self.root =
                self.build_subtree(store, style, root, None, promoted, &mut next_tree_order);
        }

        // Pass 2: Hoisted top-layer roots in document paint order (`TopLayerIndex` already
        // resolved effective `display`, incl. `StateRules` and `@media`, on every root's chain),
        // then paint-time promoted roots above them (never modal, no scrim).
        self.promoted.extend_from_slice(promoted);
        let roots = open_overlays
            .iter()
            .map(|ro| (ro.node, ro.is_modal, ro.backdrop(), false))
            .chain(promoted.iter().map(|&id| (id, false, None, true)));
        for (node_id, is_modal, backdrop, is_promoted) in roots {
            if !store.is_live(node_id) {
                continue;
            }
            if let Some(scope) = self.build_subtree(
                store,
                style,
                node_id,
                Some(is_modal),
                promoted,
                &mut next_tree_order,
            ) {
                self.top_layers.push(TopLayerScope { scope, node_id, is_promoted, is_modal, backdrop });
            }
        }

        // Bottom-up propagation of `clipping_descendant_bits` across the visited flat tree (incl.
        // `display: contents` wrappers) in O(N) with 0 allocations.
        if self.has_any_clip {
            for i in (0..self.clip_order.len()).rev() {
                let (id, parent_ord, self_clips) = self.clip_order[i];
                let idx = id.index();
                if self_clips {
                    bit_set(&mut self.clipping_self_bits, idx);
                }
                if (self_clips || bit_get(&self.clipping_descendant_bits, idx))
                    && parent_ord != u32::MAX
                {
                    let parent_id = self.clip_order[parent_ord as usize].0;
                    bit_set(&mut self.clipping_descendant_bits, parent_id.index());
                }
            }
            for s in 0..self.scopes.len() {
                let nid = self.scopes[s].node_id;
                if bit_get(&self.clipping_descendant_bits, nid.index()) {
                    self.scopes[s].flags |= SCOPE_HAS_CLIPPING_DESCENDANT;
                }
            }
        }

        // Propagate `min_descendant_clip` and `SCOPE_ALL_DESC_CLIPPED` bottom-up across parent
        // scopes (scopes are pre-ordered).
        for s in (0..self.scopes.len()).rev() {
            let parent = self.scopes[s].parent_scope;
            if parent.is_some() {
                let pi = parent.index();
                let child_min = self.scopes[s].min_descendant_clip;
                let cur_min = self.scopes[pi].min_descendant_clip;
                if child_min != cur_min {
                    let lca = self.lca_clip(cur_min, child_min);
                    self.scopes[pi].min_descendant_clip = lca;
                }
                if (self.scopes[pi].flags & SCOPE_ALL_DESC_CLIPPED) != 0 {
                    let own_cs = self.scope_child_cs[pi];
                    if !self.is_clip_descendant(child_min, own_cs) {
                        self.scopes[pi].flags &= !SCOPE_ALL_DESC_CLIPPED;
                    }
                }
            }
        }

        // Stage 2: O(N) CSR prefix sum + linear scatter + selective zero-alloc unstable sort.
        self.write_cursors.clear();
        let mut cursor = 0u32;
        for s in 0..self.scopes.len() {
            let count = self.scope_counts[s];
            self.scopes[s].items_start = cursor;
            self.scopes[s].items_len = ItemCount(count);
            self.scopes[s].neg_end = 0;
            self.write_cursors.push(cursor);
            cursor += count;
        }

        self.ordered_items
            .resize(cursor as usize, StackingItem::default());
        for i in 0..self.staging.len() {
            let (owner, item) = self.staging[i];
            let oi = owner.index();
            let dst = self.write_cursors[oi] as usize;
            self.write_cursors[oi] += 1;
            self.ordered_items[dst] = item;
            if item.paint_phase != ItemPaintPhase::FgOnly {
                let nidx = item.node_id.index();
                if nidx < self.node_to_item.len() {
                    self.node_to_item[nidx] = dst as u32;
                }
            }
        }

        for s in 0..self.scopes.len() {
            let flags = self.scope_sort_flags[s];
            let len = self.scopes[s].items_len.as_usize();
            if len == 0 {
                continue;
            }
            if len > 1 && flags.needs_sort() {
                self.resort_scope_in_place(ScopeIdx(s as u32));
            } else if flags.has_neg() {
                self.recompute_scope_neg_end(ScopeIdx(s as u32));
            }
        }
    }

    fn build_subtree<S: StackingStyleSource>(
        &mut self,
        store: &NodeStore,
        style: &S,
        root_id: NodeId,
        top_layer_modal: Option<bool>,
        promoted: &[NodeId],
        next_tree_order: &mut u32,
    ) -> Option<ScopeIdx> {
        let mut root_scope: Option<ScopeIdx> = None;
        self.dfs_stack.clear();
        self.dfs_stack.push(DfsFrame {
            id: root_id,
            cur_sc: ScopeIdx::NONE,
            cur_inflow_owner: ScopeIdx::NONE,
            box_parent_display: Display::Block,
            box_clip: ClipScrollIdx::NONE,
            abs_clip: ClipScrollIdx::NONE,
            fixed_clip: ClipScrollIdx::NONE,
            inherited_hidden: false,
            depth: 0,
            parent_clip_order: u32::MAX,
            is_root_of_pass: true,
            is_top_layer_root: top_layer_modal.is_some(),
        });

        while let Some(frame) = self.dfs_stack.pop() {
            let id = frame.id;
            if frame.depth as usize > MAX_TREE_DEPTH
                || !store.is_live(id)
                || store.is_inline(id)
                || style.is_display_none(store, id)
            {
                continue;
            }
            if !frame.is_root_of_pass && (store.has::<Overlay>(id) || promoted.contains(&id)) {
                continue;
            }

            let effective_hidden = style.visibility_hidden(store, id, frame.inherited_hidden);
            let nidx = id.index();
            if nidx < self.visited_node_gens.len() {
                self.visited_node_gens[nidx] = visited_gen_tag(id);
            }

            // Non-root `display: contents` generates no box: pass visibility through and flatten
            // children directly into the nearest box ancestor's stacking & clip environment.
            if !frame.is_root_of_pass && style.is_display_contents(store, id) {
                let my_ord = self.clip_order.len() as u32;
                self.clip_order.push((id, frame.parent_clip_order, false));
                for &cid in store.children(id).iter().rev() {
                    self.dfs_stack.push(DfsFrame {
                        id: cid,
                        inherited_hidden: effective_hidden,
                        depth: frame.depth + 1,
                        parent_clip_order: my_ord,
                        is_root_of_pass: false,
                        is_top_layer_root: false,
                        ..frame
                    });
                }
                continue;
            }

            let tree_order = *next_tree_order;
            *next_tree_order = next_tree_order.wrapping_add(1);

            let (creates_sc, sc_z, has_transform, pos, display) =
                classify_node_sc_with_parent_display(
                    store,
                    style,
                    id,
                    frame.box_parent_display,
                    frame.is_top_layer_root,
                );

            let cb_clip = if frame.is_root_of_pass {
                ClipScrollIdx::NONE
            } else {
                match pos {
                    Position::Absolute => frame.abs_clip,
                    Position::Fixed => frame.fixed_clip,
                    Position::Static | Position::Relative | Position::Sticky => frame.box_clip,
                }
            };

            let clips = style.clips_overflow(store, id);
            let has_clip_path = style.has_clip_path(store, id);
            let has_border_shape = style.has_border_shape(store, id);
            if clips || has_clip_path {
                self.has_any_clip = true;
            }
            let my_ord = self.clip_order.len() as u32;
            self.clip_order
                .push((id, frame.parent_clip_order, clips || has_clip_path));
            let has_scroll = style.is_scrollable(store, id);
            let is_sticky = !frame.is_top_layer_root && pos == Position::Sticky;
            let mut cs_flags = 0u8;
            if clips {
                cs_flags |= CS_CLIPS;
                if has_border_shape {
                    cs_flags |= CS_HAS_BORDER_SHAPE;
                }
            }
            if has_clip_path {
                cs_flags |= CS_HAS_CLIP_PATH;
            }
            if has_scroll {
                cs_flags |= CS_HAS_SCROLL;
            }
            if is_sticky {
                cs_flags |= CS_IS_STICKY;
            }
            if frame.is_top_layer_root {
                cs_flags |= CS_IS_TOP_LAYER;
            }
            if has_transform {
                cs_flags |= CS_IS_TRANSFORM;
            }

            let child_cs = if cs_flags != 0 {
                let idx = ClipScrollIdx(self.clips.len() as u32);
                let depth = self.clip_depth(cb_clip).saturating_add(1);
                self.clips.push(ClipScrollNode {
                    parent: cb_clip,
                    owner: id,
                    depth,
                    flags: cs_flags,
                });
                idx
            } else {
                cb_clip
            };

            let next_box_clip = child_cs;
            let next_abs_clip =
                if frame.is_top_layer_root || has_transform || pos != Position::Static {
                    child_cs
                } else {
                    frame.abs_clip
                };
            let next_fixed_clip = if frame.is_top_layer_root || has_transform {
                child_cs
            } else {
                frame.fixed_clip
            };

            let mut scope_flags = 0u8;
            if frame.is_top_layer_root {
                scope_flags |= SCOPE_IS_TOP_LAYER;
                if top_layer_modal == Some(true) {
                    scope_flags |= SCOPE_IS_MODAL;
                }
            }
            if has_scroll {
                scope_flags |= SCOPE_HAS_SCROLL;
            }
            if is_sticky {
                scope_flags |= SCOPE_IS_STICKY;
            }
            if clips {
                scope_flags |= SCOPE_CLIPS | SCOPE_ALL_DESC_CLIPPED;
            }

            let is_inline_root = store.is_inline_context_root(id);
            let inline_has_box_children = is_inline_root && store.has_box_child(id);
            let children = if is_inline_root {
                &[][..]
            } else {
                store.children(id)
            };
            let has_paint_children = !children.is_empty() || inline_has_box_children;
            let (next_sc, next_inflow) = if frame.is_root_of_pass {
                let s = self.alloc_scope(
                    StackingScope {
                        node_id: id,
                        parent_scope: ScopeIdx::NONE,
                        clip_scroll: ClipScrollIdx::NONE,
                        min_descendant_clip: ClipScrollIdx::NONE,
                        items_start: 0,
                        items_len: ItemCount::ZERO,
                        neg_end: 0,
                        kind: ScopeKind::RealStackingContext,
                        hidden: effective_hidden,
                        has_transform,
                        flags: scope_flags,
                    },
                    child_cs,
                );
                root_scope = Some(s);
                (s, s)
            } else if creates_sc {
                let s = self.alloc_scope(
                    StackingScope {
                        node_id: id,
                        parent_scope: frame.cur_sc,
                        clip_scroll: cb_clip,
                        min_descendant_clip: cb_clip,
                        items_start: 0,
                        items_len: ItemCount::ZERO,
                        neg_end: 0,
                        kind: ScopeKind::RealStackingContext,
                        hidden: effective_hidden,
                        has_transform,
                        flags: scope_flags,
                    },
                    child_cs,
                );
                self.push_item(
                    frame.cur_sc,
                    StackingItem {
                        node_id: id,
                        child_scope: s,
                        clip_scroll: cb_clip,
                        z_index: ZOrder(sc_z),
                        tree_order,
                        bucket: bucket_for_sc_z(sc_z),
                        paint_phase: ItemPaintPhase::Full,
                        hidden: effective_hidden,
                    },
                );
                (s, s)
            } else if pos != Position::Static {
                let child_scope = if !has_paint_children && !has_scroll {
                    ScopeIdx::NONE
                } else {
                    self.alloc_scope(StackingScope {
                        node_id: id, parent_scope: frame.cur_sc, clip_scroll: cb_clip, min_descendant_clip: cb_clip,
                        items_start: 0, items_len: ItemCount::ZERO, neg_end: 0,
                        kind: ScopeKind::PseudoStackingContext, hidden: effective_hidden, has_transform: false, flags: scope_flags,
                    }, child_cs)
                };
                self.push_item(frame.cur_sc, StackingItem {
                    node_id: id, child_scope, clip_scroll: cb_clip, z_index: ZOrder(0),
                    tree_order, bucket: StackingBucket::Step8, paint_phase: ItemPaintPhase::Full, hidden: effective_hidden,
                });
                (frame.cur_sc, child_scope)
            } else {
                let parent_is_flex_or_grid = matches!(frame.box_parent_display, Display::Flex | Display::InlineFlex | Display::Grid);
                let is_atomic_inline = parent_is_flex_or_grid
                    || matches!(display, Display::Inline | Display::InlineBlock | Display::InlineFlex);
                if is_atomic_inline || has_scroll {
                    let bucket = if is_atomic_inline { StackingBucket::InFlowInline } else { StackingBucket::InFlowBlock };
                    let child_scope = if !has_paint_children && !has_scroll {
                        ScopeIdx::NONE
                    } else {
                        self.alloc_scope(StackingScope {
                            node_id: id, parent_scope: frame.cur_inflow_owner, clip_scroll: cb_clip, min_descendant_clip: cb_clip,
                            items_start: 0, items_len: ItemCount::ZERO, neg_end: 0,
                            kind: ScopeKind::PseudoStackingContext, hidden: effective_hidden, has_transform: false, flags: scope_flags,
                        }, child_cs)
                    };
                    self.push_item(frame.cur_inflow_owner, StackingItem {
                        node_id: id, child_scope, clip_scroll: cb_clip, z_index: ZOrder(0),
                        tree_order, bucket, paint_phase: ItemPaintPhase::Full, hidden: effective_hidden,
                    });
                    (frame.cur_sc, child_scope)
                } else if store.has::<TextContent>(id)
                    || store.try_row::<Interaction>(id).is_some_and(|i| i.captures_text_keys())
                {
                    self.push_item(frame.cur_inflow_owner, StackingItem {
                        node_id: id, child_scope: ScopeIdx::NONE, clip_scroll: cb_clip, z_index: ZOrder(0),
                        tree_order, bucket: StackingBucket::InFlowBlock, paint_phase: ItemPaintPhase::BgOnly,
                        hidden: effective_hidden,
                    });
                    self.push_item(frame.cur_inflow_owner, StackingItem {
                        node_id: id, child_scope: ScopeIdx::NONE, clip_scroll: cb_clip, z_index: ZOrder(0),
                        tree_order, bucket: StackingBucket::InFlowInline, paint_phase: ItemPaintPhase::FgOnly,
                        hidden: effective_hidden,
                    });
                    (frame.cur_sc, frame.cur_inflow_owner)
                } else {
                    self.push_item(frame.cur_inflow_owner, StackingItem {
                        node_id: id, child_scope: ScopeIdx::NONE, clip_scroll: cb_clip, z_index: ZOrder(0),
                        tree_order, bucket: StackingBucket::InFlowBlock, paint_phase: ItemPaintPhase::Full,
                        hidden: effective_hidden,
                    });
                    (frame.cur_sc, frame.cur_inflow_owner)
                }
            };

            let inner_display = inner_display(store, id, display);
            if !children.is_empty() {
                let ordered_container = matches!(inner_display, Display::Flex | Display::InlineFlex | Display::Grid);
                let mk_frame = |cid: NodeId, inh_hidden: bool, clip_ord: u32, d: u16| DfsFrame {
                    id: cid, cur_sc: next_sc, cur_inflow_owner: next_inflow,
                    box_parent_display: inner_display, box_clip: next_box_clip,
                    abs_clip: next_abs_clip, fixed_clip: next_fixed_clip,
                    inherited_hidden: inh_hidden, depth: d,
                    parent_clip_order: clip_ord, is_root_of_pass: false, is_top_layer_root: false,
                };
                // Check cascaded `order` / `display: contents` without thrashing the 1-entry
                // `StackingStyle` cache on siblings that need no flattening.
                let needs_order_flatten = ordered_container
                    && children.iter().any(|&cid| {
                        store.is_live(cid)
                            && !store.is_inline(cid)
                            && style.has_order_or_contents(store, cid)
                    });
                if needs_order_flatten {
                    self.order_scratch.clear();
                    self.contents_scratch.clear();
                    self.contents_scratch.extend(
                        children.iter().rev().map(|&cid| (cid, effective_hidden, my_ord, frame.depth + 1)),
                    );
                    let (mut any_ordered, mut src_idx) = (false, 0u32);
                    while let Some((cid, inh_h, clip_ord, d)) = self.contents_scratch.pop() {
                        if d as usize > MAX_TREE_DEPTH || !store.is_live(cid) || store.is_inline(cid)
                            || style.is_display_none(store, cid) || store.has::<Overlay>(cid) || promoted.contains(&cid)
                        {
                            continue;
                        }
                        if style.is_display_contents(store, cid) {
                            let c_hidden = style.visibility_hidden(store, cid, inh_h);
                            if cid.index() < self.visited_node_gens.len() {
                                self.visited_node_gens[cid.index()] = visited_gen_tag(cid);
                            }
                            let c_ord = self.clip_order.len() as u32;
                            self.clip_order.push((cid, clip_ord, false));
                            self.contents_scratch.extend(
                                store.children(cid).iter().rev().map(|&gc| (gc, c_hidden, c_ord, d + 1)),
                            );
                        } else {
                            let ord = style.order_of(store, cid);
                            any_ordered |= ord != 0;
                            self.order_scratch.push((ord, src_idx, mk_frame(cid, inh_h, clip_ord, d)));
                            src_idx = src_idx.wrapping_add(1);
                        }
                    }
                    if any_ordered && self.order_scratch.len() > 1 {
                        self.order_scratch.sort_unstable_by_key(|&(ord, src, _)| (ord, src));
                    }
                    for &(_, _, child_frame) in self.order_scratch.iter().rev() {
                        self.dfs_stack.push(child_frame);
                    }
                } else {
                    for &cid in children.iter().rev() {
                        self.dfs_stack.push(mk_frame(cid, effective_hidden, my_ord, frame.depth + 1));
                    }
                }
            } else if inline_has_box_children {
                store.for_each_box_child_rev(id, |cid| {
                    self.dfs_stack.push(DfsFrame {
                        id: cid, cur_sc: next_sc, cur_inflow_owner: next_inflow,
                        box_parent_display: inner_display, box_clip: next_box_clip,
                        abs_clip: next_abs_clip, fixed_clip: next_fixed_clip,
                        inherited_hidden: effective_hidden, depth: frame.depth + 1,
                        parent_clip_order: my_ord, is_root_of_pass: false, is_top_layer_root: false,
                    });
                });
            }
        }
        root_scope
    }
}
