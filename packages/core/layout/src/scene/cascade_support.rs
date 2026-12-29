//! Supporting traits, snapshot records, transform helpers, and unified `StyleRules` predicates
//! for [`super::style_cascade::StyleCascade`].

use nativeview_engine::InteractionTracker;
use nativeview_store::{Length, NodeId, NodeStore, RowPatchView, Word};
use nativeview_tables::interaction::style_rules_of;
use nativeview_tables::media::ConditionalTier;
use nativeview_tables::rules::{RuleSummaryMask, StyleRulesView};
use nativeview_tables::tables::{
    BlendMode, Display, Isolation, Layout, Overflow, Position,
    Transform as TransformTable, Visibility,
};
use nativeview_tables::transform::Transform2D;

use crate::StoreLayoutEngine;
use crate::responsive::scope::ContainerScope;
use crate::responsive::{RuleVisitScope, visit_node_style_rules_scoped};

/// Unified conditional style rule visitor for one node under a layout engine's committed
/// environment, in deterministic cascade order.
pub trait ResponsivePatches {
    /// Invokes `f` with each active `StyleRules` patch for `id` in cascade order.
    fn visit_style_rules<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        interaction: Option<&InteractionTracker>,
        f: &mut dyn FnMut(Option<ConditionalTier>, RowPatchView<'a>),
    );

    /// Invokes `f` with active `StyleRules` restricted to `scope` (parent `divide-*` vs own).
    fn visit_style_rules_scoped<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        interaction: Option<&InteractionTracker>,
        scope: RuleVisitScope,
        f: &mut dyn FnMut(Option<ConditionalTier>, RowPatchView<'a>),
    ) {
        if !matches!(scope, RuleVisitScope::ParentDivideOnly) {
            self.visit_style_rules(store, id, interaction, f);
        }
    }

    /// `id`'s `show_on` gate fails (`display: none` beating every rule, like Web's `!important`).
    fn is_show_on_hidden(&self, store: &NodeStore, id: NodeId) -> bool;

    /// Committed container-query length basis `(cq_w, cq_h)` for `id`, falling back to the
    /// viewport on uncontained axes (`(0.0, 0.0)` when unavailable).
    #[inline]
    fn committed_cq_basis(&self, _id: NodeId) -> (f32, f32) {
        (0.0, 0.0)
    }

    /// Monotonic epoch bumped whenever `@media` or `@container` query evaluations change.
    #[inline]
    fn responsive_epoch(&self) -> u64 {
        0
    }

    /// Latest resolved concentric [`nativeview_tables::shape::RectShape`] for `id`, if any.
    #[inline]
    fn resolved_concentric(&self, _id: NodeId) -> Option<nativeview_tables::shape::RectShape> {
        None
    }
}

impl<L: StoreLayoutEngine + ?Sized> ResponsivePatches for L {
    #[inline]
    fn visit_style_rules<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        interaction: Option<&InteractionTracker>,
        f: &mut dyn FnMut(Option<ConditionalTier>, RowPatchView<'a>),
    ) {
        StoreLayoutEngine::visit_style_rules(self, store, id, interaction, f);
    }

    #[inline]
    fn visit_style_rules_scoped<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        interaction: Option<&InteractionTracker>,
        scope: RuleVisitScope,
        f: &mut dyn FnMut(Option<ConditionalTier>, RowPatchView<'a>),
    ) {
        StoreLayoutEngine::visit_style_rules_scoped(self, store, id, interaction, scope, f);
    }

    #[inline]
    fn is_show_on_hidden(&self, store: &NodeStore, id: NodeId) -> bool {
        StoreLayoutEngine::is_show_on_hidden(self, store, id)
    }

    #[inline]
    fn committed_cq_basis(&self, id: NodeId) -> (f32, f32) {
        StoreLayoutEngine::committed_cq_basis(self, id)
    }

    #[inline]
    fn responsive_epoch(&self) -> u64 {
        StoreLayoutEngine::responsive_epoch(self)
    }

    #[inline]
    fn resolved_concentric(&self, id: NodeId) -> Option<nativeview_tables::shape::RectShape> {
        StoreLayoutEngine::resolved_concentric(self, id)
    }
}

/// A style source without `@media`/`@container` responsive rules (still evaluates pure state rules).
pub struct NoResponsivePatches;

impl ResponsivePatches for NoResponsivePatches {
    #[inline]
    fn visit_style_rules<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        interaction: Option<&InteractionTracker>,
        f: &mut dyn FnMut(Option<ConditionalTier>, RowPatchView<'a>),
    ) {
        self.visit_style_rules_scoped(store, id, interaction, RuleVisitScope::All, f);
    }

    #[inline]
    fn visit_style_rules_scoped<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        interaction: Option<&InteractionTracker>,
        scope: RuleVisitScope,
        f: &mut dyn FnMut(Option<ConditionalTier>, RowPatchView<'a>),
    ) {
        visit_node_style_rules_scoped(
            store,
            id,
            None,
            ContainerScope::default(),
            None,
            interaction,
            RuleSummaryMask::NONE,
            scope,
            f,
        );
    }

    #[inline]
    fn is_show_on_hidden(&self, _: &NodeStore, _: NodeId) -> bool {
        false
    }
}

/// Every style input of CSS 2.1 Appendix E stacking for one node, from one cascade visit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct StackingStyle {
    pub(crate) display: Display,
    pub(crate) position: Position,
    pub(crate) order: i32,
    pub(crate) z_index: Option<i32>,
    pub(crate) opacity: f32,
    pub(crate) isolation: Isolation,
    pub(crate) mix_blend_mode: BlendMode,
    /// Non-identity transform before backend animation overrides.
    pub(crate) transform: Option<Transform2D>,
    pub(crate) visibility: Option<Visibility>,
    pub(crate) overflow_x: Option<Overflow>,
    pub(crate) overflow_y: Option<Overflow>,
    pub(crate) has_clip_path: bool,
    pub(crate) has_border_shape: bool,
    /// A `filter` or `backdrop-filter` list is present.
    pub(crate) has_filter: bool,
    /// A `mask-image` resource is present.
    pub(crate) has_mask_image: bool,
}

/// Cascaded box-sizing and viewport-inset fields for unanchored top-layer overlays.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct OverlayBoxLayout {
    pub(crate) inset_top: Length,
    pub(crate) inset_right: Length,
    pub(crate) inset_bottom: Length,
    pub(crate) inset_left: Length,
    pub(crate) width: Length,
    pub(crate) height: Length,
    pub(crate) min_width: Length,
    pub(crate) max_width: Length,
    pub(crate) min_height: Length,
    pub(crate) max_height: Length,
}

#[inline]
pub(crate) fn transform_from_words(
    store: &NodeStore,
    words: &[Word; nativeview_tables::tables::TRANSFORM_WORDS],
) -> Option<Transform2D> {
    let tf = Transform2D::from_ref(store.row_from_words::<TransformTable>(words));
    (!tf.is_identity()).then_some(tf)
}

#[inline]
pub(crate) fn transform_of_row(store: &NodeStore, id: NodeId) -> Option<Transform2D> {
    let tf = Transform2D::from_ref(store.try_row::<TransformTable>(id)?);
    (!tf.is_identity()).then_some(tf)
}

/// Returns `true` if any state-predicated rule in `id`'s `StyleRules` patches `display`,
/// `position`, or `container_type` (O(1) via `RuleSummaryMask::HAS_STATE_BOX`).
#[inline]
pub fn state_rules_patch_box(store: &NodeStore, id: NodeId) -> bool {
    style_rules_of(store, id).is_some_and(|r| r.has_any(RuleSummaryMask::HAS_STATE_BOX))
}

/// Returns `true` if any state-predicated rule in `id`'s `StyleRules` patches `Layout::direction` (O(1)).
#[inline]
pub(crate) fn state_rules_patch_direction(store: &NodeStore, id: NodeId) -> bool {
    style_rules_of(store, id).is_some_and(|r| r.has_any(RuleSummaryMask::HAS_STATE_DIRECTION))
}

/// Whether any state-predicated rule in `id`'s `StyleRules` touches layout or typography (O(1)).
#[inline]
pub(crate) fn state_rules_touch_layout(store: &NodeStore, id: NodeId) -> bool {
    style_rules_of(store, id).is_some_and(|r| {
        r.has_any(
            RuleSummaryMask::HAS_STATE_LAYOUT
                | RuleSummaryMask::HAS_STATE_BOX
                | RuleSummaryMask::HAS_STATE_DIRECTION
                | RuleSummaryMask::HAS_STATE_TYPOGRAPHY,
        )
    })
}

/// Subsystem impact flags for a node's state-predicated `StyleRules`.
#[derive(Clone, Copy, Default)]
pub(crate) struct StateRuleEffects {
    pub(crate) stacking: bool,
    pub(crate) scroll: bool,
    pub(crate) facts: bool,
    pub(crate) box_kind: bool,
    pub(crate) layout: bool,
}

/// Classifies which subsystems a node's state-predicated `StyleRules` can affect in O(1) via
/// per-rule-conjunction `RuleSummaryMask::HAS_STATE_*` bits (matching Taffy's side-border check).
#[inline]
pub(crate) fn classify_state_rules(store: &NodeStore, rules: StyleRulesView<'_>) -> StateRuleEffects {
    let sm = rules.summary_mask();
    let side_borders = sm.contains(RuleSummaryMask::HAS_STATE_BOX_BORDERS)
        && rules.iter().any(|rv| {
            rv.predicate.has_state()
                && rv
                    .patch
                    .get_res_id(nativeview_tables::tables::Visual::BOX_BORDERS)
                    .filter(|rid| !rid.is_none())
                    .and_then(|rid| store.resource::<nativeview_tables::tables::BoxBorders>(rid))
                    .is_some_and(|b| b.has_sides())
        });
    StateRuleEffects {
        stacking: sm.contains(RuleSummaryMask::HAS_STATE_STACKING),
        scroll: sm.contains(RuleSummaryMask::HAS_STATE_SCROLL),
        facts: sm.contains(RuleSummaryMask::HAS_STATE_FACTS),
        box_kind: sm.contains(RuleSummaryMask::HAS_STATE_BOX),
        layout: side_borders
            || rules.has_any(
                RuleSummaryMask::HAS_STATE_LAYOUT
                    | RuleSummaryMask::HAS_STATE_BOX
                    | RuleSummaryMask::HAS_STATE_DIRECTION
                    | RuleSummaryMask::HAS_STATE_TYPOGRAPHY,
            ),
    }
}

const INTERACTION_DIRTY_CAP: usize = 256;

/// Granular per-subsystem interaction epochs and accumulated incremental dirty `NodeId`s.
pub(crate) struct InteractionEpochs {
    pub(crate) global: u64,
    pub(crate) stacking: u64,
    pub(crate) scroll: u64,
    pub(crate) facts: u64,
    pub(crate) box_kind: u64,
    pub(crate) layout: u64,
    pub(crate) dirty_seq: u64,
    pub(crate) pending_dirty: Vec<NodeId>,
}

impl InteractionEpochs {
    #[inline]
    pub(crate) const fn new() -> Self {
        Self {
            global: 1,
            stacking: 1,
            scroll: 1,
            facts: 1,
            box_kind: 1,
            layout: 1,
            dirty_seq: 0,
            pending_dirty: Vec::new(),
        }
    }

    #[inline]
    pub(crate) fn bump_all(&mut self) {
        self.global = self.global.wrapping_add(1).max(1);
        self.stacking = self.stacking.wrapping_add(1).max(1);
        self.scroll = self.scroll.wrapping_add(1).max(1);
        self.facts = self.facts.wrapping_add(1).max(1);
        self.box_kind = self.box_kind.wrapping_add(1).max(1);
        self.layout = self.layout.wrapping_add(1).max(1);
        self.dirty_seq = self.dirty_seq.wrapping_add(1).max(1);
        self.pending_dirty.clear();
    }

    /// Inspects incremental dirty `NodeId`s and bumps only the subsystem epochs touched by their
    /// `StateRules`. Returns `true` if at least one dirty node has `StateRules`.
    pub(crate) fn record_incremental(&mut self, store: &NodeStore, dirty: &[NodeId]) -> bool {
        let mut any_rules = false;
        let mut fx = StateRuleEffects::default();
        let mut overflowed = false;
        for &id in dirty {
            let Some(rules) = style_rules_of(store, id) else {
                continue;
            };
            if !rules.summary_mask().has_any_state_dep() {
                continue;
            }
            any_rules = true;
            let r = classify_state_rules(store, rules);
            fx.stacking |= r.stacking;
            fx.scroll |= r.scroll;
            fx.facts |= r.facts;
            fx.box_kind |= r.box_kind;
            fx.layout |= r.layout;
            if !overflowed {
                if self.pending_dirty.len() < INTERACTION_DIRTY_CAP {
                    // The queue is bounded (overflow falls back to `bump_all`), so it takes its
                    // whole capacity once: amortized growth would otherwise keep allocating on
                    // steady-state hover/focus until a scene without a publish consumer (which
                    // clears it every frame) first reaches the cap.
                    if self.pending_dirty.capacity() == 0 {
                        self.pending_dirty.reserve_exact(INTERACTION_DIRTY_CAP);
                    }
                    self.pending_dirty.push(id);
                } else {
                    overflowed = true;
                }
            }
        }
        if !any_rules {
            return false;
        }
        if overflowed {
            // Preserve layout-impact classification across dirty-queue overflow: only bump
            // `layout` when `fx.layout` is true so paint-only hover/active churn past 256
            // entries never triggers spurious layout invalidation on hosts without a drainer.
            let prev_layout = self.layout;
            self.bump_all();
            if !fx.layout {
                self.layout = prev_layout;
            }
            return true;
        }
        self.dirty_seq = self.dirty_seq.wrapping_add(1).max(1);
        if fx.stacking {
            self.stacking = self.stacking.wrapping_add(1).max(1);
        }
        if fx.scroll {
            self.scroll = self.scroll.wrapping_add(1).max(1);
        }
        if fx.facts {
            self.facts = self.facts.wrapping_add(1).max(1);
        }
        if fx.box_kind {
            self.box_kind = self.box_kind.wrapping_add(1).max(1);
        }
        if fx.layout {
            self.layout = self.layout.wrapping_add(1).max(1);
        }
        true
    }

    #[inline]
    pub(crate) fn clear_pending_dirty(&mut self) {
        self.pending_dirty.clear();
    }
}

impl<L: crate::StoreLayoutEngine> super::LaidOutScene<L> {
    /// Bumped when any state-rule-bearing node's pseudo-state changes or on global interaction
    /// invalidation.
    #[inline]
    pub fn interaction_epoch(&self) -> u64 {
        self.interaction_epoch
    }

    /// Bumped only on non-incremental / global interaction invalidations (not on incremental
    /// hover/active/focus transitions whose exact dirty `NodeId`s are tracked).
    #[inline]
    pub fn interaction_global_epoch(&self) -> u64 {
        self.interaction_epochs.global
    }

    /// Bumped only when a dirty node's `StateRules` can affect `StackingPlan` or on global
    /// interaction invalidation.
    #[inline]
    pub fn interaction_stacking_epoch(&self) -> u64 {
        self.interaction_epochs.stacking
    }

    /// Bumped only when a dirty node's `StateRules` can affect scroll containers or on global
    /// interaction invalidation.
    #[inline]
    pub fn interaction_scroll_epoch(&self) -> u64 {
        self.interaction_epochs.scroll
    }

    /// Bumped only when a dirty node's `StateRules` can affect derived `SceneFacts` (`Focusable` /
    /// `LayoutDirection`) or on global interaction invalidation.
    #[inline]
    pub fn interaction_facts_epoch(&self) -> u64 {
        self.interaction_epochs.facts
    }

    /// Bumped only when a dirty node's `StateRules` can affect `box_kinds` (`display` / `position`
    /// / `container_type`) or on global interaction invalidation.
    #[inline]
    pub fn interaction_box_epoch(&self) -> u64 {
        self.interaction_epochs.box_kind
    }

    /// Bumped whenever a dirty node's `StateRules` can affect layout (`HAS_STATE_LAYOUT`,
    /// `HAS_STATE_BOX`, `HAS_STATE_DIRECTION`, or `HAS_STATE_TYPOGRAPHY`) or on global invalidation.
    #[inline]
    pub fn interaction_layout_epoch(&self) -> u64 {
        self.interaction_epochs.layout
    }

    /// Monotonic sequence bumped whenever incremental `pending_interaction_dirty` receives entries.
    #[inline]
    pub fn interaction_dirty_seq(&self) -> u64 {
        self.interaction_epochs.dirty_seq
    }

    /// Accumulated incremental dirty `NodeId`s with `StateRules` since the last publish clear.
    #[inline]
    pub fn pending_interaction_dirty(&self) -> &[NodeId] {
        &self.interaction_epochs.pending_dirty
    }

    /// Clears the accumulated incremental dirty `NodeId`s after publish consumers have processed them.
    #[inline]
    pub fn clear_pending_interaction_dirty(&mut self) {
        self.interaction_epochs.clear_pending_dirty();
    }

    /// Resets the multi-click sequence counter (e.g. on `KeyDown`) without bumping
    /// `interaction_epoch` or invalidating `scroll_bounds_cache`.
    #[inline]
    pub fn reset_click_count(&mut self) {
        self.interaction.reset_click_count();
    }

    /// Appends relational dependents of dirty nodes into `self.interaction.last_dirty()`:
    /// - descendants with `HAS_GROUP` under any dirty anonymous or named `.group` node,
    /// - following siblings with `HAS_PEER` after any dirty anonymous or named `.peer` node,
    /// - ancestors within `MAX_HAS_DEPTH` with `HAS_CHILD_HAS` above any dirty node.
    ///
    /// Reuses scratch buffers for zero steady-state heap allocations.
    pub(super) fn expand_dirty_group_descendants(&mut self, store: &NodeStore) {
        use nativeview_tables::interaction::node_selectors_of;
        use nativeview_tables::tables::Interaction;
        use crate::responsive::eval::{MAX_HAS_DEPTH, is_node_group, is_node_peer};

        self.focus_dfs_scratch.clear();
        self.layout_dfs_scratch.clear();
        for &id in self.interaction.last_dirty() {
            if !store.is_live(id) {
                continue;
            }
            let mut cur = store.parent(id).filter(|&p| p != id);
            for _ in 0..MAX_HAS_DEPTH {
                let Some(anc) = cur else { break };
                if style_rules_of(store, anc)
                    .is_some_and(|r| r.has_any(RuleSummaryMask::HAS_CHILD_HAS))
                {
                    self.focus_dfs_scratch.push(anc);
                }
                cur = store.parent(anc).filter(|&p| p != anc);
            }
            if is_node_peer(store, id)
                && let Some(parent) = store.parent(id)
            {
                let siblings = store.children(parent);
                if let Some(pos) = siblings.iter().position(|&c| c == id) {
                    for &sib in &siblings[pos + 1..] {
                        if style_rules_of(store, sib)
                            .is_some_and(|r| r.has_any(RuleSummaryMask::HAS_PEER))
                        {
                            self.focus_dfs_scratch.push(sib);
                        }
                    }
                }
            }
            if is_node_group(store, id) {
                let unnamed_live =
                    store.try_row::<Interaction>(id).is_some_and(|i| i.is_group());
                let own_name = node_selectors_of(store, id).and_then(|s| s.group_name_key());
                if unnamed_live {
                    self.layout_dfs_scratch.clear();
                    self.layout_dfs_scratch.extend_from_slice(store.children(id));
                    while let Some(nid) = self.layout_dfs_scratch.pop() {
                        if !store.is_live(nid) {
                            continue;
                        }
                        if style_rules_of(store, nid)
                            .is_some_and(|r| r.has_any(RuleSummaryMask::HAS_GROUP))
                        {
                            self.focus_dfs_scratch.push(nid);
                        }
                        if !store.try_row::<Interaction>(nid).is_some_and(|i| i.is_group()) {
                            self.layout_dfs_scratch.extend_from_slice(store.children(nid));
                        }
                    }
                }
                if let Some(key) = own_name {
                    self.layout_dfs_scratch.clear();
                    self.layout_dfs_scratch.extend_from_slice(store.children(id));
                    while let Some(nid) = self.layout_dfs_scratch.pop() {
                        if !store.is_live(nid) {
                            continue;
                        }
                        if style_rules_of(store, nid)
                            .is_some_and(|r| r.has_any(RuleSummaryMask::HAS_GROUP))
                        {
                            self.focus_dfs_scratch.push(nid);
                        }
                        let shadows = node_selectors_of(store, nid)
                            .is_some_and(|s| s.group_name_key() == Some(key));
                        if !shadows {
                            self.layout_dfs_scratch.extend_from_slice(store.children(nid));
                        }
                    }
                }
            }
        }
        if !self.focus_dfs_scratch.is_empty() {
            self.interaction.extend_dirty(&self.focus_dfs_scratch);
        }
    }

    /// Bumps `interaction_epoch` when an `Accessibility` semantic-state, `Interaction`
    /// (`is_group`/`is_peer`), `Responsive::selector_meta` (`data-*`/`group/<name>`/`peer/<name>`),
    /// or sibling-visibility mutation can affect `StyleRules` so retained painters resync.
    #[inline]
    pub(super) fn sync_a11y_state_epoch(
        &mut self,
        store: &NodeStore,
        changes: &nativeview_store::ChangeSet,
    ) {
        use nativeview_store::NvTable as _;
        use nativeview_tables::tables::{Accessibility, Interaction, Overlay, Responsive};
        use crate::responsive::eval::{MAX_HAS_DEPTH, is_node_group, is_node_peer};

        if !super::stacking::store_has_state_rules(store) {
            return;
        }
        let has_following_not_first_child = |id: NodeId| -> bool {
            let Some(parent) = store.parent(id).filter(|&p| p != id) else {
                return false;
            };
            let siblings = store.children(parent);
            let Some(pos) = siblings.iter().position(|&c| c == id) else {
                return false;
            };
            siblings[pos + 1..].iter().any(|&sib| {
                style_rules_of(store, sib)
                    .is_some_and(|r| r.has_any(RuleSummaryMask::HAS_NOT_FIRST_CHILD))
            })
        };
        let a11y_mask = super::stacking::ACCESSIBILITY_STATE_RULE_WORDS;
        let a11y_hit = changes.table(Accessibility::slot()).is_some_and(|td| {
            let dirty = td
                .nodes
                .iter()
                .zip(&td.masks)
                .filter(|(_, m)| (**m & a11y_mask) != 0)
                .map(|(&id, _)| id);
            dirty.chain(td.detached.iter().copied()).any(|id| {
                is_node_group(store, id)
                    || is_node_peer(store, id)
                    || style_rules_of(store, id)
                        .is_some_and(|r| r.summary_mask().has_any_state_dep())
                    || {
                        let mut cur = store.parent(id).filter(|&p| p != id);
                        let mut hit = false;
                        for _ in 0..MAX_HAS_DEPTH {
                            let Some(anc) = cur else { break };
                            if style_rules_of(store, anc)
                                .is_some_and(|r| r.has_any(RuleSummaryMask::HAS_CHILD_HAS))
                            {
                                hit = true;
                                break;
                            }
                            cur = store.parent(anc).filter(|&p| p != anc);
                        }
                        hit
                    }
            })
        });
        let rel_bits = Interaction::IS_GROUP.word_mask() | Interaction::IS_PEER.word_mask();
        let group_hit = changes.table(Interaction::slot()).is_some_and(|td| {
            !td.detached.is_empty() || td.masks.iter().any(|&m| (m & rel_bits) != 0)
        });
        let selector_meta_bit = Responsive::SELECTOR_META.word_mask();
        let show_on_bits =
            Responsive::SHOW_ON_WIDTHS.word_mask() | Responsive::SHOW_ON_ENV.word_mask();
        let resp_hit = changes.table(Responsive::slot()).is_some_and(|td| {
            !td.detached.is_empty()
                || td.masks.iter().any(|&m| (m & selector_meta_bit) != 0)
                || td
                    .nodes
                    .iter()
                    .zip(&td.masks)
                    .any(|(&id, &m)| (m & show_on_bits) != 0 && has_following_not_first_child(id))
        });
        let disp_bit = Layout::DISPLAY.word_mask();
        let disp_hit = changes.table(Layout::slot()).is_some_and(|td| {
            td.nodes
                .iter()
                .zip(&td.masks)
                .any(|(&id, &m)| (m & disp_bit) != 0 && has_following_not_first_child(id))
                || td.detached.iter().any(|&id| has_following_not_first_child(id))
        });
        let overlay_bit = Overlay::OPTIONS.word_mask();
        let overlay_hit = changes.table(Overlay::slot()).is_some_and(|td| {
            td.nodes
                .iter()
                .zip(&td.masks)
                .any(|(&id, &m)| (m & overlay_bit) != 0 && has_following_not_first_child(id))
                || td.detached.iter().any(|&id| has_following_not_first_child(id))
        });
        if a11y_hit || group_hit || resp_hit || disp_hit || overlay_hit {
            self.bump_interaction_epoch();
        }
    }
}
