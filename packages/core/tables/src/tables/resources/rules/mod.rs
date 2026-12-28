//! Unified Style IR v2 rule predicates, deterministic layer ranking, and summary masks shared
//! across `StyleCascade`, `TaffyStoreLayout`, `PublishOverrideBuffers`, and Web CSS `@layer`
//! emission.

mod codec;
mod predicate;
mod selectors;
#[cfg(test)]
mod tests;
mod wire;

use std::sync::Arc;

use nativeview_abi::{Key64, define_bitflags};
use nativeview_store::{RowPatch, RowPatchView};

use crate::container::ContainerQuery;
use crate::interaction::InteractionState;
use crate::media::MediaQuery;
use crate::tables::{
    GridItem, GridLayout, Interaction, Layout, Overlay, Scroll, Transform, Typography, Visual,
};

pub use codec::{StyleRules, StyleRulesIter, StyleRulesView};
pub use predicate::{
    AttrMatch, AttrMatchView, ContainerAtom, ContainerAtomView, HasChildPredicate,
    HasChildPredicateView, MAX_ATTR_ATOMS, MAX_CONTAINER_ATOMS, RulePredicate, RulePredicateView,
    StatePredicate, StructuralFlags, TargetStateMatch, TargetStateMatchView,
};
pub use selectors::{
    MAX_NODE_SELECTOR_ATTRS, NodeSelectors, NodeSelectorsAttrIter, NodeSelectorsView,
};
pub use wire::{is_valid_data_attr_key, is_valid_data_attr_val, is_valid_selector_ident};

/// Total number of conditional cascade layers (`nv-s`, `nv-m..nv-mcq`, plus `nv-st0..nv-st8` × 4 axes).
pub const LAYER_COUNT: usize = 40;

/// Ordered CSS `@layer` names corresponding 1-to-1 with [`RulePredicateView::layer_rank`] (`0..40`).
pub const LAYER_NAMES: [&str; LAYER_COUNT] = [
    "nv-s",
    "nv-m",
    "nv-cq",
    "nv-mcq",
    "nv-st0",
    "nv-st0-m",
    "nv-st0-cq",
    "nv-st0-mcq",
    "nv-st1",
    "nv-st1-m",
    "nv-st1-cq",
    "nv-st1-mcq",
    "nv-st2",
    "nv-st2-m",
    "nv-st2-cq",
    "nv-st2-mcq",
    "nv-st3",
    "nv-st3-m",
    "nv-st3-cq",
    "nv-st3-mcq",
    "nv-st4",
    "nv-st4-m",
    "nv-st4-cq",
    "nv-st4-mcq",
    "nv-st5",
    "nv-st5-m",
    "nv-st5-cq",
    "nv-st5-mcq",
    "nv-st6",
    "nv-st6-m",
    "nv-st6-cq",
    "nv-st6-mcq",
    "nv-st7",
    "nv-st7-m",
    "nv-st7-cq",
    "nv-st7-mcq",
    "nv-st8",
    "nv-st8-m",
    "nv-st8-cq",
    "nv-st8-mcq",
];

/// Returns the CSS `@layer` name for `rank` (`0..LAYER_COUNT`).
#[inline]
pub const fn layer_name(rank: u8) -> &'static str {
    let idx = rank as usize;
    if idx < LAYER_COUNT {
        LAYER_NAMES[idx]
    } else {
        LAYER_NAMES[LAYER_COUNT - 1]
    }
}

define_bitflags! {
    /// Precomputed O(1) summary bitflags stored in `StyleRules` header word 1 so layout,
    /// paragraph compilation, interaction dirtying, and publish overrides can skip decoding rules.
    #[derive(Default)]
    pub struct RuleSummaryMask(u32) {
        /// At least one rule carries a `@media` predicate.
        const HAS_MEDIA           = 1 << 0;
        /// At least one rule carries a `print` or `not print` media predicate.
        const HAS_PRINT           = 1 << 1;
        /// At least one rule carries one or more `@container` predicates.
        const HAS_CONTAINER       = 1 << 2;
        /// At least one rule carries a self `InteractionState` predicate.
        const HAS_SELF_STATE      = 1 << 3;
        /// At least one rule carries an ancestor `group` / `group/<name>` predicate.
        const HAS_GROUP           = 1 << 4;
        /// At least one rule carries a preceding-sibling `peer` / `peer/<name>` predicate.
        const HAS_PEER            = 1 << 5;
        /// At least one rule carries a `data-*` attribute match predicate.
        const HAS_DATA_ATTR       = 1 << 6;
        /// At least one rule carries a bounded `:has(...)` child/descendant predicate.
        const HAS_CHILD_HAS       = 1 << 7;
        /// At least one rule carries a structural `NOT_FIRST_CHILD` predicate (`divide-*`).
        const HAS_NOT_FIRST_CHILD = 1 << 8;
        /// At least one rule patch embeds a `WordOpKind::SemanticColor` op.
        const HAS_SEMANTIC_COLORS = 1 << 9;
        /// At least one rule patch affects box layout (`Layout`, `GridLayout`, `GridItem`,
        /// `Visual::{border_width, overflow_x/y}`, `Scroll::axes`, or `Transform`).
        const AFFECTS_LAYOUT      = 1 << 10;
        /// At least one rule patch affects typography or inherited text styling.
        const AFFECTS_TYPOGRAPHY  = 1 << 11;
        /// At least one rule patch targets a motion/transition module table (`nv.motion`).
        const AFFECTS_MOTION      = 1 << 12;
        /// At least one rule patch writes `Layout::{display, position, container_type}`.
        const AFFECTS_BOX         = 1 << 13;
        /// At least one rule patch writes `Transform`.
        const AFFECTS_TRANSFORM   = 1 << 14;
        /// At least one rule patch writes `Layout::direction`.
        const AFFECTS_DIRECTION    = 1 << 15;
        /// At least one rule patch writes `Visual`.
        const AFFECTS_VISUAL       = 1 << 16;
        /// At least one **state-predicated** rule patch affects box layout.
        const HAS_STATE_LAYOUT     = 1 << 17;
        /// At least one **state-predicated** rule patch writes `Layout::{display, position, container_type}`.
        const HAS_STATE_BOX        = 1 << 18;
        /// At least one **state-predicated** rule patch writes `Transform`.
        const HAS_STATE_TRANSFORM  = 1 << 19;
        /// At least one **state-predicated** rule patch affects scroll bounds/clipping.
        const HAS_STATE_SCROLL     = 1 << 20;
        /// At least one **state-predicated** rule patch affects stacking/compositor layers.
        const HAS_STATE_STACKING   = 1 << 21;
        /// At least one **state-predicated** rule patch writes `Layout::direction`.
        const HAS_STATE_DIRECTION  = 1 << 22;
        /// At least one **state-predicated** rule patch affects typography/inherited text styling.
        const HAS_STATE_TYPOGRAPHY = 1 << 23;
        /// At least one **state-predicated** rule patch affects scene facts (`display`, `direction`, `visibility`, `Overlay`, `Interaction`).
        const HAS_STATE_FACTS      = 1 << 24;
        /// At least one rule carries a parent-authored `CHILDREN_NOT_FIRST` predicate (`divide-*`).
        const HAS_CHILD_DIVIDE     = 1 << 25;
        /// At least one **state-predicated** rule patch writes `Visual::box_borders` (layout invalidation checks `has_sides()` so ring-only focus rules skip relayout).
        const HAS_STATE_BOX_BORDERS = 1 << 26;
    }
}

impl RuleSummaryMask {
    /// Returns `true` when any live/semantic/relational state selector is present.
    #[inline]
    pub const fn has_any_state_dep(self) -> bool {
        self.intersects(Self::from_bits_truncate(
            Self::HAS_SELF_STATE.bits()
                | Self::HAS_GROUP.bits()
                | Self::HAS_PEER.bits()
                | Self::HAS_DATA_ATTR.bits()
                | Self::HAS_CHILD_HAS.bits()
                | Self::HAS_NOT_FIRST_CHILD.bits(),
        ))
    }
}

/// One unified conditional style rule pairing a [`RulePredicate`] with a table-generic [`RowPatch`].
#[derive(Debug, Clone, PartialEq)]
pub struct StyleRule {
    /// Conjunction of optional `@media`, `0..=4` `@container`, and state/selector atoms.
    pub predicate: RulePredicate,
    /// Table-generic style patch applied when [`Self::predicate`] matches.
    pub patch: RowPatch,
}

impl StyleRule {
    /// Creates a new unified [`StyleRule`].
    #[inline]
    pub const fn new(predicate: RulePredicate, patch: RowPatch) -> Self {
        Self { predicate, patch }
    }

    /// Creates a pure `@media` [`StyleRule`].
    #[inline]
    pub const fn media(query: MediaQuery, patch: RowPatch) -> Self {
        Self {
            predicate: RulePredicate::media(query),
            patch,
        }
    }

    /// Creates a pure unnamed `@container` [`StyleRule`].
    #[inline]
    pub fn container(query: ContainerQuery, patch: RowPatch) -> Self {
        Self {
            predicate: RulePredicate::container(query),
            patch,
        }
    }

    /// Creates a pure named `@container <name>` [`StyleRule`].
    #[inline]
    pub fn named_container(
        name: impl Into<Arc<str>>,
        query: ContainerQuery,
        patch: RowPatch,
    ) -> Self {
        Self {
            predicate: RulePredicate::named_container(name, query),
            patch,
        }
    }

    /// Creates a pure [`InteractionState`] [`StyleRule`].
    #[inline]
    pub const fn state(mask: InteractionState, patch: RowPatch) -> Self {
        Self {
            predicate: RulePredicate::state(mask),
            patch,
        }
    }
}

/// One zero-copy decoded rule yielded by [`StyleRulesView::iter`].
#[derive(Debug, Clone, Copy)]
pub struct StyleRuleView<'a> {
    /// Decoded stack-resident predicate view.
    pub predicate: RulePredicateView<'a>,
    /// Zero-copy view of the [`RowPatch`] applied when [`Self::predicate`] matches.
    pub patch: RowPatchView<'a>,
}

/// Computes the [`RuleSummaryMask`] contribution of a single rule's predicate and patch.
pub(crate) fn compute_rule_summary(
    pred: &RulePredicateView<'_>,
    patch: RowPatchView<'_>,
) -> RuleSummaryMask {
    let mut mask = RuleSummaryMask::NONE;
    if let Some(mq) = pred.media {
        mask |= RuleSummaryMask::HAS_MEDIA;
        if mq.is_print() || mq.is_not_print() {
            mask |= RuleSummaryMask::HAS_PRINT;
        }
    }
    if pred.container_count > 0 {
        mask |= RuleSummaryMask::HAS_CONTAINER;
    }
    if !pred.self_mask.is_empty() {
        if pred.self_mask.has_group() {
            mask |= RuleSummaryMask::HAS_GROUP;
        }
        if !pred
            .self_mask
            .difference(InteractionState::GROUP_MASK)
            .is_empty()
        {
            mask |= RuleSummaryMask::HAS_SELF_STATE;
        }
    }
    if pred.group.is_some() {
        mask |= RuleSummaryMask::HAS_GROUP;
    }
    if pred.peer.is_some() {
        mask |= RuleSummaryMask::HAS_PEER;
    }
    if pred.attr_count > 0 {
        mask |= RuleSummaryMask::HAS_DATA_ATTR;
    }
    if pred.has_child.is_some() {
        mask |= RuleSummaryMask::HAS_CHILD_HAS;
    }
    if pred.structural.contains(StructuralFlags::NOT_FIRST_CHILD) {
        mask |= RuleSummaryMask::HAS_NOT_FIRST_CHILD;
    }
    if pred.structural.contains(StructuralFlags::CHILDREN_NOT_FIRST) {
        mask |= RuleSummaryMask::HAS_CHILD_DIVIDE;
    }
    if patch.has_semantic_colors() {
        mask |= RuleSummaryMask::HAS_SEMANTIC_COLORS;
    }
    let has_state = pred.has_state();
    let patches_visual = patch.has_table::<Visual>();
    let patches_overflow = patches_visual
        && (patch.get_prop(Visual::OVERFLOW_X).is_some()
            || patch.get_prop(Visual::OVERFLOW_Y).is_some());
    let patches_border_width = patches_visual
        && (patch.get_prop(Visual::BORDER_WIDTH).is_some()
            || patch.get_prop(Visual::BORDER_STYLE).is_some());
    let patches_box_borders = patches_visual && patch.get_res_id(Visual::BOX_BORDERS).is_some();
    let patches_visibility = patches_visual && patch.get_prop(Visual::VISIBILITY).is_some();
    let patches_layout_table = patch.has_table::<Layout>();
    let patches_display = patches_layout_table && patch.get_prop(Layout::DISPLAY).is_some();
    let patches_direction = patches_layout_table && patch.get_prop(Layout::DIRECTION).is_some();
    let patches_box = patches_display
        || (patches_layout_table
            && (patch.get_prop(Layout::POSITION).is_some()
                || patch.get_prop(Layout::CONTAINER_TYPE).is_some()
                || patch.get_prop(Layout::ORDER).is_some()));
    let patches_transform = patch.has_table::<Transform>();
    let patches_overlay = patch.has_table::<Overlay>();
    let patches_scroll_table = patch.has_table::<Scroll>();
    let patches_interaction = patch.has_table::<Interaction>();
    let patches_layout_strict = patches_layout_table
        || patch.has_table::<GridLayout>()
        || patch.has_table::<GridItem>()
        || patches_scroll_table
        || patches_transform
        || patches_overflow
        || patches_border_width;
    let patches_layout = patches_layout_strict || patches_box_borders;
    let patches_typography = patch.has_table::<Typography>() || patches_visibility || patches_direction;

    if patches_visual {
        mask |= RuleSummaryMask::AFFECTS_VISUAL;
    }
    if patches_layout {
        mask |= RuleSummaryMask::AFFECTS_LAYOUT;
    }
    if patches_box {
        mask |= RuleSummaryMask::AFFECTS_BOX;
    }
    if patches_direction {
        mask |= RuleSummaryMask::AFFECTS_DIRECTION;
    }
    if patches_transform {
        mask |= RuleSummaryMask::AFFECTS_TRANSFORM;
    }
    if patches_typography {
        mask |= RuleSummaryMask::AFFECTS_TYPOGRAPHY;
    }
    if has_state {
        if patches_layout_strict {
            mask |= RuleSummaryMask::HAS_STATE_LAYOUT;
        }
        if patches_box_borders {
            mask |= RuleSummaryMask::HAS_STATE_BOX_BORDERS;
        }
        if patches_box {
            mask |= RuleSummaryMask::HAS_STATE_BOX;
        }
        if patches_transform {
            mask |= RuleSummaryMask::HAS_STATE_TRANSFORM;
        }
        if patches_direction {
            mask |= RuleSummaryMask::HAS_STATE_DIRECTION;
        }
        if patches_typography {
            mask |= RuleSummaryMask::HAS_STATE_TYPOGRAPHY;
        }
        if patches_overflow
            || patches_display
            || patches_direction
            || patches_overlay
            || (patches_scroll_table && patch.get_prop(Scroll::AXES).is_some())
            || patches_border_width
        {
            mask |= RuleSummaryMask::HAS_STATE_SCROLL;
        }
        if patches_box
            || patches_transform
            || patches_overflow
            || patches_visibility
            || patches_overlay
            || patches_scroll_table
            || (patches_visual
                && (patch.get_prop(Visual::Z_INDEX).is_some()
                    || patch.get_prop(Visual::OPACITY).is_some()
                    || patch.get_prop(Visual::ISOLATION).is_some()
                    || patch.get_prop(Visual::MIX_BLEND_MODE).is_some()
                    || patch.get_res_id(Visual::CLIP_PATH).is_some()
                    || patch.get_res_id(Visual::BORDER_SHAPE).is_some()
                    || patch.get_res_id(Visual::MASK_IMAGE).is_some()))
            || (patches_interaction
                && (patch.get_prop(Interaction::POINTER_EVENTS).is_some()
                    || patch.get_prop(Interaction::CAPTURES_TEXT_KEYS).is_some()
                    || patch.get_prop(Interaction::HIT_OUTSET_TOP).is_some()
                    || patch.get_prop(Interaction::HIT_OUTSET_RIGHT).is_some()
                    || patch.get_prop(Interaction::HIT_OUTSET_BOTTOM).is_some()
                    || patch.get_prop(Interaction::HIT_OUTSET_LEFT).is_some()))
        {
            mask |= RuleSummaryMask::HAS_STATE_STACKING;
        }
        if patches_display
            || patches_direction
            || patches_visibility
            || patches_overlay
            || patches_interaction
        {
            mask |= RuleSummaryMask::HAS_STATE_FACTS;
        }
    }
    const MOTION_KEY: Key64 = Key64::of("nv.motion");
    if patch.tables().any(|t| t.key() == MOTION_KEY) {
        mask |= RuleSummaryMask::AFFECTS_MOTION;
    }
    mask
}
