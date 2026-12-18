//! Supporting traits, snapshot records, transform helpers, and `StateRules` predicates for
//! [`super::style_cascade::StyleCascade`].

use nativeview_store::{Length, NodeId, NodeStore, RowPatchView, Word};
use nativeview_tables::media::ConditionalTier;
use nativeview_tables::tables::{
    Display, GridItem, GridLayout, Isolation, Layout, Overflow, Position,
    Transform as TransformTable, Typography, Visibility,
};
use nativeview_tables::transform::Transform2D;

use crate::StoreLayoutEngine;
use super::style_cascade::state_rules_of;

/// Responsive (`@media` / `@container`) patches of one node under a layout engine's committed
/// environment, in cascade order.
pub trait ResponsivePatches {
    /// Invokes `f` with each active `@media` and `@container` patch for `id` in cascade order.
    fn visit_responsive_patches<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        f: &mut dyn FnMut(ConditionalTier, RowPatchView<'a>),
    );

    /// `id`'s `show_on` gate fails (`display: none` beating every rule, like Web's `!important`).
    fn is_show_on_hidden(&self, store: &NodeStore, id: NodeId) -> bool;

    /// Committed container-query length basis `(cq_w, cq_h)` for `id`, falling back to the
    /// viewport on uncontained axes (`(0.0, 0.0)` when unavailable).
    #[inline]
    fn committed_cq_basis(&self, _id: NodeId) -> (f32, f32) {
        (0.0, 0.0)
    }
}

impl<L: StoreLayoutEngine + ?Sized> ResponsivePatches for L {
    #[inline]
    fn visit_responsive_patches<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        f: &mut dyn FnMut(ConditionalTier, RowPatchView<'a>),
    ) {
        StoreLayoutEngine::visit_responsive_patches(self, store, id, f);
    }

    #[inline]
    fn is_show_on_hidden(&self, store: &NodeStore, id: NodeId) -> bool {
        StoreLayoutEngine::is_show_on_hidden(self, store, id)
    }

    #[inline]
    fn committed_cq_basis(&self, id: NodeId) -> (f32, f32) {
        StoreLayoutEngine::committed_cq_basis(self, id)
    }
}

/// A style source without responsive rules (stacking plans built outside a laid-out scene).
pub struct NoResponsivePatches;

impl ResponsivePatches for NoResponsivePatches {
    #[inline]
    fn visit_responsive_patches<'a>(
        &self,
        _: &'a NodeStore,
        _: NodeId,
        _: &mut dyn FnMut(ConditionalTier, RowPatchView<'a>),
    ) {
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
    pub(crate) z_index: Option<i32>,
    pub(crate) opacity: f32,
    pub(crate) isolation: Isolation,
    /// Non-identity transform before backend animation overrides.
    pub(crate) transform: Option<Transform2D>,
    pub(crate) visibility: Option<Visibility>,
    pub(crate) overflow_x: Option<Overflow>,
    pub(crate) overflow_y: Option<Overflow>,
    pub(crate) has_clip_path: bool,
    pub(crate) has_border_shape: bool,
    /// A `filter` or `backdrop-filter` list is present.
    pub(crate) has_filter: bool,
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
pub(crate) fn transform_from_words(store: &NodeStore, words: &[Word; 7]) -> Option<Transform2D> {
    let t = store.row_from_words::<TransformTable>(words);
    let tf = Transform2D {
        translate_x: t.translate_x(),
        translate_y: t.translate_y(),
        scale_x: t.scale_x(),
        scale_y: t.scale_y(),
        rotate_deg: t.rotate_deg(),
        origin_x: t.origin_x(),
        origin_y: t.origin_y(),
    };
    (!tf.is_identity()).then_some(tf)
}

#[inline]
pub(crate) fn transform_of_row(store: &NodeStore, id: NodeId) -> Option<Transform2D> {
    let t = store.try_row::<TransformTable>(id)?;
    let tf = Transform2D {
        translate_x: t.translate_x(),
        translate_y: t.translate_y(),
        scale_x: t.scale_x(),
        scale_y: t.scale_y(),
        rotate_deg: t.rotate_deg(),
        origin_x: t.origin_x(),
        origin_y: t.origin_y(),
    };
    (!tf.is_identity()).then_some(tf)
}

/// Returns `true` if any of `id`'s `StateRules` patches `display`, `position`, or `container_type`.
pub fn state_rules_patch_box(store: &NodeStore, id: NodeId) -> bool {
    state_rules_of(store, id).is_some_and(|rules| {
        rules.iter().any(|(_, pv)| {
            pv.get_prop(Layout::DISPLAY).is_some()
                || pv.get_prop(Layout::POSITION).is_some()
                || pv.get_prop(Layout::CONTAINER_TYPE).is_some()
        })
    })
}

/// Returns `true` if any of `id`'s `StateRules` patches `Layout::direction`.
pub(crate) fn state_rules_patch_direction(store: &NodeStore, id: NodeId) -> bool {
    state_rules_of(store, id)
        .is_some_and(|rules| rules.iter().any(|(_, pv)| pv.get_prop(Layout::DIRECTION).is_some()))
}

/// Whether any of `id`'s `StateRules` patches `Transform` (containing-block candidacy).
#[cfg(feature = "taffy")]
pub(crate) fn state_rules_patch_transform(store: &NodeStore, id: NodeId) -> bool {
    state_rules_of(store, id)
        .is_some_and(|rules| rules.iter().any(|(_, pv)| pv.has_table::<TransformTable>()))
}

pub(crate) fn state_rules_touch_layout(store: &NodeStore, id: NodeId) -> bool {
    state_rules_of(store, id).is_some_and(|rules| {
        rules.iter().any(|(_, pv)| {
            pv.has_table::<Layout>()
                || pv.has_table::<GridLayout>()
                || pv.has_table::<GridItem>()
                || pv.has_table::<Typography>()
                || pv.has_table::<TransformTable>()
        })
    })
}

/// Subsystem impact flags for a node's `StateRules`.
#[derive(Clone, Copy, Default)]
pub(crate) struct StateRuleEffects {
    pub(crate) stacking: bool,
    pub(crate) scroll: bool,
    pub(crate) facts: bool,
    pub(crate) box_kind: bool,
}

/// Classifies which subsystems a node's `StateRules` can affect in one pass.
pub(crate) fn classify_state_rules(
    rules: nativeview_tables::tables::StateRulesView<'_>,
) -> StateRuleEffects {
    use nativeview_tables::tables::{Interaction, Overlay, Scroll, Visual};
    let mut fx = StateRuleEffects::default();
    for (_, pv) in rules.iter() {
        let patches_display = pv.get_prop(Layout::DISPLAY).is_some();
        let patches_position = pv.get_prop(Layout::POSITION).is_some();
        let patches_container = pv.get_prop(Layout::CONTAINER_TYPE).is_some();
        let patches_direction = pv.get_prop(Layout::DIRECTION).is_some();
        let patches_overflow =
            pv.get_prop(Visual::OVERFLOW_X).is_some() || pv.get_prop(Visual::OVERFLOW_Y).is_some();
        let patches_visibility = pv.get_prop(Visual::VISIBILITY).is_some();
        let patches_overlay = pv.has_table::<Overlay>();

        if patches_display || patches_position || patches_container {
            fx.box_kind = true;
            fx.stacking = true;
        }
        if patches_overflow
            || patches_visibility
            || patches_overlay
            || pv.get_prop(Visual::Z_INDEX).is_some()
            || pv.get_prop(Visual::OPACITY).is_some()
            || pv.get_prop(Visual::ISOLATION).is_some()
            || pv.get_res_id(Visual::CLIP_PATH).is_some()
            || pv.get_res_id(Visual::BORDER_SHAPE).is_some()
            || pv.has_table::<TransformTable>()
            || pv.has_table::<Scroll>()
            || pv.get_prop(Interaction::POINTER_EVENTS).is_some()
            || pv.get_prop(Interaction::CAPTURES_TEXT_KEYS).is_some()
            || pv.get_prop(Interaction::HIT_OUTSET_TOP).is_some()
            || pv.get_prop(Interaction::HIT_OUTSET_RIGHT).is_some()
            || pv.get_prop(Interaction::HIT_OUTSET_BOTTOM).is_some()
            || pv.get_prop(Interaction::HIT_OUTSET_LEFT).is_some()
        {
            fx.stacking = true;
        }
        if patches_overflow
            || patches_display
            || patches_direction
            || patches_overlay
            || pv.get_prop(Scroll::AXES).is_some()
            || pv.get_prop(Visual::BORDER_WIDTH).is_some()
        {
            fx.scroll = true;
        }
        if patches_display
            || patches_direction
            || patches_visibility
            || patches_overlay
            || pv.has_table::<Interaction>()
        {
            fx.facts = true;
        }
    }
    fx
}

const INTERACTION_DIRTY_CAP: usize = 256;

/// Granular per-subsystem interaction epochs and accumulated incremental dirty `NodeId`s.
pub(crate) struct InteractionEpochs {
    pub(crate) global: u64,
    pub(crate) stacking: u64,
    pub(crate) scroll: u64,
    pub(crate) facts: u64,
    pub(crate) box_kind: u64,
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
            let Some(rules) = state_rules_of(store, id) else {
                continue;
            };
            any_rules = true;
            let r = classify_state_rules(rules);
            fx.stacking |= r.stacking;
            fx.scroll |= r.scroll;
            fx.facts |= r.facts;
            fx.box_kind |= r.box_kind;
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
            self.bump_all();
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
}
