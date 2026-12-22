//! Responsive bookkeeping of [`TaffyStoreLayout`]: exact `Responsive` / query-container
//! counters (so trees without them pay nothing) and the per-pass responsive tree flags
//! (`subtree_has_responsive`, `has_responsive_typo`, memo slots, `media_reshapes_boxes`).

use std::cell::RefCell;

use nativeview_abi::define_bitflags;
use nativeview_engine::InteractionTracker;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::media::{ConditionalTier, MediaEnv};
use nativeview_tables::tables::list_marker::is_list_marker;
use nativeview_tables::tables::{Accessibility, AriaRole, Layout as NvLayout, Responsive};

use crate::scene::{state_rules_patch_box, state_rules_patch_transform};

use super::super::TaffyStoreLayout;
use super::super::container::scope::committed_container_scope;
use super::{
    RespMemoSlot, RuleLists, node_may_be_container, node_may_be_out_of_flow,
    node_may_be_relayout_boundary, node_unit_flags, responsive_rules_any,
};
use super::text::{
    ResponsiveTextEnv, node_has_own_responsive_typo, paragraph_env_hash,
    paragraph_has_inline_responsive_typo,
};

/// Subtree flag bits packed into `subtree_has_responsive: Vec<u8>`.
pub(crate) const SUBTREE_RESPONSIVE: u8 = 1 << 0;
pub(crate) const SUBTREE_CQ_UNIT: u8 = 1 << 1;
pub(crate) const SUBTREE_VP_UNIT: u8 = 1 << 2;

define_bitflags! {
    /// What a node's rows and rules (in force or not) may make it, kept per slot in sync with the
    /// store so hot layout reads are O(1).
    #[derive(Default)]
    pub(crate) struct NodeStyleFlags(u16) {
        /// Has a `Responsive` row.
        const RESPONSIVE = 1 << 0;
        /// Is, or through a rule may become, a query container.
        const CONTAINER = 1 << 1;
        /// Is, or through an `@media` / `@container` / state rule may become, `absolute | fixed`.
        const OUT_OF_FLOW = 1 << 2;
        /// Has `StateRules` that patch box-generating properties (`display`, `position`,
        /// `container_type`).
        const HAS_STATE_BOX_PATCH = 1 << 3;
        /// Is, or through a rule may become, a relayout containment boundary (`ContainerType::Size`
        /// or auto-contained clipping/scrolling box).
        const RELAYOUT_BOUNDARY = 1 << 4;
        /// Uses a container-relative length unit (`cqw`/`cqh`/`cqi`/`cqb`).
        const HAS_CQ_UNIT = 1 << 5;
        /// Has `StateRules` that patch `Transform` (containing-block candidacy).
        const HAS_STATE_TRANSFORM = 1 << 6;
        /// Has a non-empty `Responsive::anchor_target` (in-tree positioned element anchoring).
        const ANCHORED = 1 << 7;
        /// A list item (`AriaRole::ListItem` box): the containing block of its marker.
        const LIST_ITEM = 1 << 8;
        /// A list marker box (`GeneratedText::ListMarker`), absolutely positioned when outside.
        const LIST_MARKER = 1 << 9;
        /// Uses a viewport-relative or safe-area/keyboard unit (`vw`–`vmax` or `CalcTable` op).
        const HAS_VP_UNIT = 1 << 10;
    }
}

impl NodeStyleFlags {
    /// `id`'s flags from the store.
    #[inline]
    pub(crate) fn of(store: &NodeStore, id: NodeId) -> Self {
        let mut flags = Self::empty();
        if let Some(resp) = store.try_row::<Responsive>(id) {
            flags.set(Self::RESPONSIVE, resp.has_responsive_rules());
            flags.set(Self::ANCHORED, resp.has_anchor_target());
        }
        flags.set(Self::CONTAINER, node_may_be_container(store, id));
        let box_node = store.is_live(id) && !store.is_inline(id);
        let marker = box_node && is_list_marker(store, id);
        flags.set(Self::LIST_MARKER, marker);
        flags.set(
            Self::LIST_ITEM,
            box_node
                && store
                    .try_row::<Accessibility>(id)
                    .is_some_and(|a| a.role() == Some(AriaRole::ListItem)),
        );
        flags.set(Self::OUT_OF_FLOW, marker || node_may_be_out_of_flow(store, id));
        flags.set(Self::HAS_STATE_BOX_PATCH, box_node && state_rules_patch_box(store, id));
        flags.set(Self::RELAYOUT_BOUNDARY, node_may_be_relayout_boundary(store, id));
        let (has_cq, has_vp) = node_unit_flags(store, id);
        flags.set(Self::HAS_CQ_UNIT, has_cq);
        flags.set(Self::HAS_VP_UNIT, has_vp);
        flags.set(Self::HAS_STATE_TRANSFORM, box_node && state_rules_patch_transform(store, id));
        flags
    }
}

impl TaffyStoreLayout {
    /// Updates the active [`MediaEnv`]; returns `true` when it changed.
    pub fn set_media_env(&mut self, env: MediaEnv) -> bool {
        if self.media_env == env {
            return false;
        }
        self.media_env = env;
        self.media_signature_dirty = true;
        if self.responsive_node_count > 0 || self.counts_dirty {
            if self.media_change_reshapes_boxes() {
                self.mark_inherit_full();
            }
            self.layout_dirty = true;
            self.full_layout_needed = true;
            self.responsive_changed_this_pass = true;
            self.top_layer.invalidate();
            self.dry.invalidate();
        }
        true
    }

    /// A `MediaEnv` change re-runs the inheritance walk only when an `@media` rule may flip a
    /// node into or out of `display: contents` (reshaping box children); responsive typography
    /// is resolved by measure-time compiles and the post-layout paragraph recompile.
    #[inline]
    pub(crate) fn media_change_reshapes_boxes(&self) -> bool {
        self.counts_dirty || self.responsive_tree_dirty || self.media_reshapes_boxes
    }

    /// Returns the currently active `@media` query environment.
    #[inline]
    pub fn media_env(&self) -> MediaEnv {
        self.media_env
    }

    /// Visits `id`'s matching `@media` then `@container` patches under the last committed pass.
    pub fn visit_responsive_patches<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        f: &mut dyn FnMut(ConditionalTier, nativeview_store::RowPatchView<'a>),
    ) {
        if self.responsive_node_count == 0 || !store.has::<Responsive>(id) {
            return;
        }
        let scope = committed_container_scope(&self.resolved_container_scope, id);
        super::visit_node_responsive_patches(
            store,
            id,
            &self.media_env,
            scope,
            Some(&self.container_records),
            f,
        );
    }

    /// Returns the number of live nodes carrying `Responsive` (`@media` / `@container`) rules.
    #[inline]
    pub fn responsive_node_count(&self) -> u32 {
        self.responsive_node_count
    }

    /// Returns the number of live nodes establishing CSS query containers.
    #[inline]
    pub fn container_node_count(&self) -> u32 {
        self.container_node_count
    }

    pub(crate) fn ensure_responsive_buffers(&mut self, cap: usize) {
        if self.responsive_node_count > 0 && self.cached_env_hash.len() < cap {
            self.cached_env_hash.resize(cap, 0);
            self.subtree_has_responsive.resize(cap, 0);
            self.has_responsive_typo.resize(cap, false);
            self.para_last_env_hash.resize(cap, 0);
        }
        if self.container_node_count > 0 {
            self.container_records.ensure_len(cap);
        }
        if self.container_node_count > 0
            || self.anchored_node_count > 0
            || self.has_anchor_fallbacks
        {
            self.resolved_container_scope.ensure_len(cap);
        }
        if self.anchored_node_count > 0 || self.has_anchor_fallbacks {
            self.anchor_fallbacks.ensure_len(cap);
        }
        if self.boundary_candidate_count > 0 {
            self.boundary_records.ensure_len(cap);
        }
    }

    /// Recomputes the `@media` signature after a responsive-tree or env change (breakpoints
    /// rebuilt only with the tree), bumping `responsive_epoch` when it changed.
    pub(crate) fn refresh_media_signature(&mut self, store: &NodeStore, tree_changed: bool) {
        if self.responsive_node_count == 0 || !(tree_changed || self.media_signature_dirty) {
            return;
        }
        if tree_changed {
            self.media_breakpoints.rebuild(store);
        }
        let signature = self.media_breakpoints.signature(&self.media_env);
        self.responsive_epoch += u64::from(signature != self.media_signature);
        self.media_signature = signature;
        self.media_signature_dirty = false;
    }

    /// Recounts `Responsive` rows and query containers over every live slot (the same population
    /// the incremental [`Self::sync_node_responsive_counters`] tracks, attached or not).
    pub(crate) fn rebuild_responsive_counters(&mut self, store: &NodeStore) {
        self.counts_dirty = false;
        self.style_flags.fill(NodeStyleFlags::empty());
        self.responsive_node_count = 0;
        self.container_node_count = 0;
        self.boundary_candidate_count = 0;
        self.anchored_node_count = 0;
        self.responsive_tree_dirty = true;
        for i in 0..store.capacity().min(self.style_flags.len()) {
            if let Some(id) = store.id_at(i) {
                self.sync_node_responsive_counters(store, id);
            }
        }
    }

    /// Re-derives `id`'s [`NodeStyleFlags`] and the counters built on them.
    #[inline]
    pub(crate) fn sync_node_responsive_counters(&mut self, store: &NodeStore, id: NodeId) {
        let idx = id.index();
        if idx >= self.style_flags.len() {
            return;
        }
        self.set_style_flags(idx, NodeStyleFlags::of(store, id));
    }

    /// Stores `idx`'s flags, keeping the responsive / container counters exact.
    pub(crate) fn set_style_flags(&mut self, idx: usize, now: NodeStyleFlags) {
        let was = std::mem::replace(&mut self.style_flags[idx], now);
        let flipped = |f| was.contains(f) != now.contains(f);
        let env_dep = |f: NodeStyleFlags| {
            f.contains(NodeStyleFlags::RESPONSIVE)
                || f.contains(NodeStyleFlags::HAS_CQ_UNIT)
                || f.contains(NodeStyleFlags::HAS_VP_UNIT)
        };
        let was_resp = env_dep(was);
        let now_resp = env_dep(now);
        if was_resp != now_resp {
            if now_resp {
                self.responsive_node_count += 1;
            } else {
                self.responsive_node_count = self.responsive_node_count.saturating_sub(1);
            }
            self.responsive_tree_dirty = true;
        } else if flipped(NodeStyleFlags::HAS_CQ_UNIT) || flipped(NodeStyleFlags::HAS_VP_UNIT) {
            self.responsive_tree_dirty = true;
        }
        if flipped(NodeStyleFlags::CONTAINER) {
            if now.contains(NodeStyleFlags::CONTAINER) {
                self.container_node_count += 1;
            } else {
                self.container_node_count = self.container_node_count.saturating_sub(1);
                self.container_records.clear_slot(idx);
            }
            self.responsive_tree_dirty = true;
        }
        if flipped(NodeStyleFlags::RELAYOUT_BOUNDARY) {
            if now.contains(NodeStyleFlags::RELAYOUT_BOUNDARY) {
                self.boundary_candidate_count += 1;
            } else {
                self.boundary_candidate_count = self.boundary_candidate_count.saturating_sub(1);
                self.boundary_records.clear_slot(idx);
            }
        }
        if flipped(NodeStyleFlags::ANCHORED) {
            if now.contains(NodeStyleFlags::ANCHORED) {
                self.anchored_node_count += 1;
            } else {
                self.anchored_node_count = self.anchored_node_count.saturating_sub(1);
                self.anchor_fallbacks.clear_slot(idx);
            }
        }
    }

    pub(crate) fn rebuild_responsive_tree_if_needed(&mut self, store: &NodeStore, root: NodeId) {
        if !self.responsive_tree_dirty {
            return;
        }
        self.responsive_tree_dirty = false;
        self.media_reshapes_boxes = false;
        self.resp_memo_len.0 = 0;
        self.resp_memo_slot.clear();
        let cap = store.capacity();
        if self.responsive_node_count == 0 {
            if !self.subtree_has_responsive.is_empty() {
                self.subtree_has_responsive.fill(0);
                self.has_responsive_typo.fill(false);
            }
            return;
        }
        self.ensure_responsive_buffers(cap);
        self.subtree_has_responsive[..cap].fill(0);
        self.has_responsive_typo[..cap].fill(false);

        self.resp_order_scratch.clear();
        self.resp_order_scratch.push(root);
        let mut cursor = 0usize;
        while cursor < self.resp_order_scratch.len() {
            let id = self.resp_order_scratch[cursor];
            cursor += 1;
            if !store.is_live(id) || store.is_inline(id) {
                continue;
            }
            let idx = id.index();
            // An out-of-flow root inside a paragraph inherits from the paragraph root (its
            // runs' responsive typography is folded into the root's flag).
            let mut parent = store.parent(id);
            while let Some(p) = parent.filter(|&p| store.is_inline(p)) {
                parent = store.parent(p);
            }
            let parent_typo = parent.is_some_and(|p| {
                self.has_responsive_typo
                    .get(p.index())
                    .copied()
                    .unwrap_or(false)
            });
            let own_typo = if store.is_inline_context_root(id) {
                paragraph_has_inline_responsive_typo(store, id)
            } else {
                node_has_own_responsive_typo(store, id)
            };
            if parent_typo || own_typo {
                self.has_responsive_typo[idx] = true;
            }
            self.media_reshapes_boxes |= responsive_rules_any(store, id, RuleLists::Media, |pv| {
                pv.get_prop(NvLayout::DISPLAY).is_some()
                    || pv.get_prop(NvLayout::DIRECTION).is_some()
            });
            if store.has::<Responsive>(id) {
                if self.resp_memo_slot.len() < cap {
                    self.resp_memo_slot.resize(cap, RespMemoSlot::NONE);
                }
                let slot = self.resp_memo_len.0;
                self.resp_memo_len.0 += 1;
                let memo = self.resp_memo.get_mut();
                if memo.len() < self.resp_memo_len.0 {
                    memo.push(RefCell::new((0, None)));
                } else {
                    memo[slot].get_mut().0 = 0;
                }
                self.resp_memo_slot[idx] = RespMemoSlot::new(slot);
            }
            let order = &mut self.resp_order_scratch;
            store.for_each_box_child_rev(id, |c| order.push(c));
        }
        for i in (0..self.resp_order_scratch.len()).rev() {
            let id = self.resp_order_scratch[i];
            let idx = id.index();
            let mut bits = if store.has::<Responsive>(id) || self.has_responsive_typo[idx] {
                SUBTREE_RESPONSIVE
            } else {
                0
            };
            if let Some(f) = self.style_flags.get(idx).copied() {
                if f.contains(NodeStyleFlags::HAS_CQ_UNIT) {
                    bits |= SUBTREE_RESPONSIVE | SUBTREE_CQ_UNIT;
                }
                if f.contains(NodeStyleFlags::HAS_VP_UNIT) {
                    bits |= SUBTREE_RESPONSIVE | SUBTREE_VP_UNIT;
                }
            }
            let subtree = &self.subtree_has_responsive;
            store.for_each_box_child_rev(id, |c| {
                bits |= subtree.get(c.index()).copied().unwrap_or(0);
            });
            self.subtree_has_responsive[idx] = bits;
        }
    }

    /// Recompiles committed responsive paragraphs whose `(MediaEnv, @container env chain)` changed
    /// since their last compile, so painted runs match the runs layout measured.
    pub(crate) fn sync_committed_responsive_paragraphs(
        &mut self,
        store: &NodeStore,
        interaction: Option<&InteractionTracker>,
    ) {
        if self.has_responsive_typo.is_empty() {
            return;
        }
        let scopes = &self.resolved_container_scope;
        let lookup = |n: NodeId| committed_container_scope(scopes, n);
        let env = ResponsiveTextEnv {
            media: &self.media_env,
            container_scope_of: &lookup,
            container_records: Some(&self.container_records),
        };
        for si in 0..self.paragraphs.spans().len() {
            let pid = self.paragraphs.spans()[si].owner_node_id;
            let pidx = pid.index();
            if !self.has_responsive_typo.get(pidx).copied().unwrap_or(false) {
                continue;
            }
            let h = paragraph_env_hash(store, pid, self.media_signature, &lookup);
            if self.para_last_env_hash[pidx] == h {
                continue;
            }
            self.para_last_env_hash[pidx] = h;
            let parent = store.parent(pid);
            let parent_text = parent
                .and_then(|p| self.resolved_text.get(p.index()).copied())
                .unwrap_or_default();
            let parent_rtl = parent
                .and_then(|p| self.resolved_rtl.get(p.index()).copied())
                .unwrap_or(false);
            self.paragraphs.recompile_paragraph(
                store,
                pid,
                parent_text,
                parent_rtl,
                interaction,
                Some(env),
            );
        }
    }

    /// Invalidates box/direction layout for `id` when its `StateRules` patch box or direction.
    fn invalidate_state_rule_layout(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        interaction: Option<&InteractionTracker>,
    ) {
        if !store.is_live(id) || store.is_inline(id) {
            return;
        }
        if crate::scene::state_rules_patch_box(store, id) {
            self.enqueue_inherit_root(store, id, true, interaction);
            self.mark_dirty(store, id);
            if let Some(parent) = store.parent(id) {
                self.mark_dirty(store, parent);
            }
        }
        if crate::scene::state_rules_patch_direction(store, id) {
            self.enqueue_inherit_root(store, id, false, interaction);
            self.mark_dirty(store, id);
        }
    }

    /// Walks `.group`-scoped descendants of `group_id` reusing `self.resp_order_scratch` (0-alloc
    /// steady state) and invalidates any descendant whose `GROUP_*` state rules patch layout.
    fn invalidate_group_descendants_layout(
        &mut self,
        store: &NodeStore,
        group_id: NodeId,
        interaction: Option<&InteractionTracker>,
    ) {
        use nativeview_tables::tables::Interaction;
        let children = store.children(group_id);
        if children.is_empty() {
            return;
        }
        self.resp_order_scratch.clear();
        self.resp_order_scratch.extend_from_slice(children);
        while let Some(child) = self.resp_order_scratch.pop() {
            if !store.is_live(child) {
                continue;
            }
            if crate::scene::state_rules_of(store, child)
                .is_some_and(|r| r.referenced_states().has_group())
            {
                self.invalidate_state_rule_layout(store, child, interaction);
            }
            if !store
                .try_row::<Interaction>(child)
                .is_some_and(|i| i.is_group())
            {
                self.resp_order_scratch
                    .extend_from_slice(store.children(child));
            }
        }
    }

    /// Invalidates box/direction layout for nodes whose semantic or `group-*` `StateRules` depend
    /// on changed `Accessibility` attributes (`expanded`, `checked`, `selected`, `invalid`,
    /// `read_only`) or `Interaction` (`is_group`, `disabled`, `state_rules`) mutations (0-alloc
    /// steady state).
    pub(in crate::taffy_store) fn sync_accessibility_state_rules(
        &mut self,
        store: &NodeStore,
        changes: &nativeview_store::ChangeSet,
        interaction: Option<&InteractionTracker>,
    ) {
        use nativeview_store::NvTable as _;
        use nativeview_tables::tables::{Accessibility, Interaction};
        if self.layout_gen == 0 {
            return;
        }
        if let Some(td) = changes.table(Accessibility::slot()) {
            for &id in td.nodes.iter().chain(&td.detached) {
                if !store.is_live(id)
                    || self.node_gens.get(id.index()).copied().unwrap_or(0)
                        != super::super::gen_tag(id)
                {
                    continue;
                }
                self.invalidate_state_rule_layout(store, id, interaction);
                if store
                    .try_row::<Interaction>(id)
                    .is_some_and(|i| i.is_group())
                {
                    self.invalidate_group_descendants_layout(store, id, interaction);
                }
            }
        }
        if let Some(td) = changes.table(Interaction::slot()) {
            let group_or_disabled =
                (1u32 << Interaction::IS_GROUP.word()) | (1u32 << Interaction::DISABLED.word());
            let rules_bit = 1u32 << Interaction::STATE_RULES.word();
            for (&id, &m) in td.nodes.iter().zip(&td.masks) {
                if !store.is_live(id)
                    || self.node_gens.get(id.index()).copied().unwrap_or(0)
                        != super::super::gen_tag(id)
                {
                    continue;
                }
                if (m & (group_or_disabled | rules_bit)) != 0 {
                    self.invalidate_state_rule_layout(store, id, interaction);
                }
                if (m & group_or_disabled) != 0 {
                    self.invalidate_group_descendants_layout(store, id, interaction);
                }
            }
            for &id in &td.detached {
                if store.is_live(id)
                    && self.node_gens.get(id.index()).copied().unwrap_or(0)
                        == super::super::gen_tag(id)
                {
                    self.invalidate_group_descendants_layout(store, id, interaction);
                }
            }
        }
    }

    /// Synchronizes per-node `NodeStyleFlags` and responsive/container/boundary counters for all
    /// relevant table mutations in `changes`.
    pub(in crate::taffy_store) fn sync_style_flag_tables(
        &mut self,
        store: &NodeStore,
        changes: &nativeview_store::ChangeSet,
    ) {
        use nativeview_store::NvTable as _;
        use nativeview_tables::tables::{DebugId, GridLayout, Interaction, Scroll, TextContent, Visual};
        for &id in &changes.removed {
            let idx = id.index();
            if idx < self.style_flags.len() {
                self.set_style_flags(idx, NodeStyleFlags::empty());
            }
        }
        for &id in &changes.created {
            if store.is_live(id) {
                self.sync_node_responsive_counters(store, id);
            }
        }
        if let Some(resp_td) = changes.table(Responsive::slot()) {
            for &id in resp_td.nodes.iter().chain(&resp_td.detached) {
                if store.is_live(id) {
                    self.sync_node_responsive_counters(store, id);
                }
            }
            self.responsive_changed_this_pass = true;
            // `@media { display: none }` or `show_on` on open overlays/ancestors may flip hoisting.
            self.top_layer.invalidate();
            if self.anchored_node_count > 0 || !self.active_in_tree_anchors.is_empty() {
                self.layout_dirty = true;
                self.full_layout_needed = true;
            }
        }
        if (self.anchored_node_count > 0 || !self.active_in_tree_anchors.is_empty())
            && changes.table(DebugId::slot()).is_some()
        {
            self.layout_dirty = true;
            self.full_layout_needed = true;
        }
        let flag_words = super::LAYOUT_FLAG_WORD_MASK;
        if let Some(layout_td) = changes.table(NvLayout::slot()) {
            for (&id, &m) in layout_td.nodes.iter().zip(&layout_td.masks) {
                if (m & flag_words) != 0 && store.is_live(id) {
                    self.sync_node_responsive_counters(store, id);
                }
            }
            for &id in &layout_td.detached {
                if store.is_live(id) {
                    self.sync_node_responsive_counters(store, id);
                }
            }
        }
        // A role flip to / from `ListItem` or a node becoming a list marker changes containing
        // blocks and marker boxes.
        for slot in [Accessibility::slot(), TextContent::slot()] {
            let Some(td) = changes.table(slot) else { continue };
            for &id in td.nodes.iter().chain(&td.detached) {
                let idx = id.index();
                if !store.is_live(id) || idx >= self.style_flags.len() {
                    continue;
                }
                let list_bits = NodeStyleFlags::LIST_ITEM | NodeStyleFlags::LIST_MARKER;
                let was = self.style_flags[idx] & list_bits;
                self.sync_node_responsive_counters(store, id);
                if self.style_flags[idx] & list_bits != was {
                    self.layout_dirty = true;
                    self.full_layout_needed = true;
                }
            }
        }
        let vis_overflow_words = super::VISUAL_OVERFLOW_WORD_MASK;
        if let Some(vis_td) = changes.table(Visual::slot()) {
            for (&id, &m) in vis_td.nodes.iter().zip(&vis_td.masks) {
                if (m & vis_overflow_words) != 0 && store.is_live(id) {
                    self.sync_node_responsive_counters(store, id);
                }
            }
            for &id in &vis_td.detached {
                if store.is_live(id) {
                    self.sync_node_responsive_counters(store, id);
                }
            }
        }
        if let Some(sc_td) = changes.table(Scroll::slot()) {
            for &id in sc_td.nodes.iter().chain(&sc_td.detached) {
                if store.is_live(id) {
                    self.sync_node_responsive_counters(store, id);
                }
            }
        }
        if let Some(grid_td) = changes.table(GridLayout::slot()) {
            for &id in grid_td.nodes.iter().chain(&grid_td.detached) {
                if store.is_live(id) {
                    self.sync_node_responsive_counters(store, id);
                }
            }
        }
        // A state rule may patch `position` (OOF candidacy), `container_type`, or `display`.
        if let Some(td) = changes.table(Interaction::slot()) {
            for &id in td.nodes.iter().chain(&td.detached) {
                if store.is_live(id) {
                    self.sync_node_responsive_counters(store, id);
                }
            }
        }
    }
}
