//! Epoch-mark deduplication and accessibility change-classification helpers for
//! [`crate::AccessKitTreeBridge`].

use nativeview_abi::table::effect;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, TableSlot};
use nativeview_tables::tables::{
    Accessibility, DebugId, Interaction, Overlay, Scroll, TextContent, Transform, Visual,
};
use nativeview_text_input::TextInput;

use crate::{SetSemantics, TableSemantics};

/// O(1) dense epoch mark counter replacing per-frame `HashSet` allocations.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct MarkEpoch(u32);

impl MarkEpoch {
    pub(crate) const ZERO: Self = Self(0);

    #[inline]
    pub(crate) fn bump(&mut self, marks: &mut [MarkEpoch]) -> Self {
        let next = self.0.wrapping_add(1);
        if next == 0 {
            marks.fill(Self::ZERO);
            self.0 = 1;
        } else {
            self.0 = next;
        }
        *self
    }
}

/// Single source of truth for non-structural tables eligible for O(dirty) targeted AccessKit sync.
#[inline]
fn a11y_targeted_slots() -> [TableSlot; 8] {
    [
        Accessibility::slot(),
        TableSemantics::slot(),
        SetSemantics::slot(),
        TextContent::slot(),
        TextInput::slot(),
        Interaction::slot(),
        Scroll::slot(),
        Transform::slot(),
    ]
}

/// Visits every node whose targeted accessibility table row was mutated or detached in `changes`.
#[inline]
pub(crate) fn for_each_a11y_dirty_node(changes: &ChangeSet, mut f: impl FnMut(NodeId)) {
    for slot in a11y_targeted_slots() {
        if let Some(table) = changes.table(slot) {
            for &id in table.nodes.iter().chain(table.detached.iter()) {
                f(id);
            }
        }
    }
}

#[inline]
fn visual_visibility_changed(changes: &ChangeSet) -> bool {
    let Some(vis_tc) = changes.table(Visual::slot()) else {
        return false;
    };
    let vis_bit = 1u32 << Visual::VISIBILITY.word();
    !vis_tc.detached.is_empty() || vis_tc.masks.iter().any(|&m| (m & vis_bit) != 0)
}

/// Returns `true` when `changes` can be applied via O(dirty) targeted node rebuilds without a
/// full reachable-tree diff.
///
/// Allows `TextContent`-only `effect::MEASURE` updates to enter the targeted path so
/// `try_targeted_dirty_update` can verify whether every affected paragraph's bounding box stayed
/// unchanged (skipping full-tree diffs on constant-box dynamic text counters like `{n}`).
#[inline]
pub(crate) fn can_use_targeted_dirty(
    store: &NodeStore,
    changes: &ChangeSet,
    force_full_diff: bool,
) -> bool {
    if force_full_diff
        || !changes.created.is_empty()
        || !changes.removed.is_empty()
        || !changes.children.is_empty()
        || !changes.resources_defined.is_empty()
        || !changes.resources_released.is_empty()
        || (changes.effects_union() & effect::LAYOUT) != 0
        || changes.table(DebugId::slot()).is_some()
        || changes.table(Overlay::slot()).is_some()
        || visual_visibility_changed(changes)
    {
        return false;
    }
    if let Some(a11y_tc) = changes.table(Accessibility::slot()) {
        let hidden_bits = (1u32 << Accessibility::HIDDEN.word())
            | (1u32 << Accessibility::UNTIL_FOUND.word());
        if !a11y_tc.detached.is_empty()
            || a11y_tc.masks.iter().any(|&m| (m & hidden_bits) != 0)
        {
            return false;
        }
    }
    if let Some(inter_tc) = changes.table(Interaction::slot()) {
        let inert_bit = 1u32 << Interaction::INERT.word();
        if !inter_tc.detached.is_empty()
            || inter_tc.masks.iter().any(|&m| (m & inert_bit) != 0)
        {
            return false;
        }
    }
    if (changes.effects_union() & effect::MEASURE) != 0 {
        let text_slot = TextContent::slot();
        return changes.tables().iter().all(|tc| {
            tc.slot == text_slot
                || store
                    .table_desc(tc.slot)
                    .is_some_and(|desc| (desc.effects() & effect::MEASURE) == 0)
        });
    }
    true
}

/// Returns `true` when `changes` touches zero accessibility-relevant structure, layout, scroll,
/// transform, text, or semantic tables (e.g. 120 Hz `Visual::opacity`-only `COMPOSITE` frames).
#[inline]
pub(crate) fn is_composite_only_for_a11y(changes: &ChangeSet) -> bool {
    if !changes.created.is_empty()
        || !changes.removed.is_empty()
        || !changes.children.is_empty()
        || !changes.resources_defined.is_empty()
        || !changes.resources_released.is_empty()
        || visual_visibility_changed(changes)
    {
        return false;
    }
    let relevant_effects =
        effect::LAYOUT | effect::MEASURE | effect::SEMANTICS | effect::REALIZE | effect::EVENTS;
    if (changes.effects_union() & relevant_effects) != 0 {
        return false;
    }
    if changes.table(DebugId::slot()).is_some() {
        return false;
    }
    a11y_targeted_slots()
        .into_iter()
        .all(|slot| changes.table(slot).is_none())
}
