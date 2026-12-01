//! Platform-agnostic interaction visual-effect filtering shared by retained scene backends.

use nve_abi::NodeId;
use nve_store::NodeStore;
use nve_tables::tables::{Interaction, Link, TextInput};

/// Returns `true` when an interaction state change (`:hover`/`:active`/`:focus`/`:disabled`) on
/// `id` can actually alter painted output (either `id` is an inline node lifted to a paragraph,
/// a dirty paragraph root, carries `StateRules`, or can draw a focus ring / text caret).
///
/// Filtering out plain ancestor containers (e.g. `NodeId::ROOT` or wrapper `view {}` nodes with no
/// `StateRules`) keeps inline `:hover` toggles strictly on the O(1) zero-allocation
/// `try_update_paragraphs_in_place` fast path.
#[inline]
pub fn has_visual_interaction_effect(
    store: &NodeStore,
    id: NodeId,
    dirty_paint_paras: &[NodeId],
) -> bool {
    if !store.is_live(id) {
        return false;
    }
    if dirty_paint_paras.contains(&id) {
        return true;
    }
    if store.is_inline(id) {
        return !dirty_paint_paras.is_empty();
    }
    if store.has::<TextInput>(id) || store.has::<Link>(id) {
        return true;
    }
    store.try_row::<Interaction>(id).is_some_and(|i| {
        !i.state_rules().is_none() || i.focusable() || i.tab_index().is_some()
    })
}

/// Filters `dirty` to nodes that can visually change under interaction pseudo-state transitions,
/// invoking `emit` with a stack-allocated slice when `dirty.len() <= 32` (0 heap allocations) or
/// a temporary `Vec` otherwise.
#[inline]
pub fn filter_visual_interaction_dirty(
    store: &NodeStore,
    dirty: &[NodeId],
    dirty_paint_paras: &[NodeId],
    mut emit: impl FnMut(&[NodeId]),
) {
    if dirty.len() <= 32 {
        let mut buf = [NodeId::ROOT; 32];
        let mut len = 0usize;
        for &id in dirty {
            if has_visual_interaction_effect(store, id, dirty_paint_paras) {
                buf[len] = id;
                len += 1;
            }
        }
        if len > 0 {
            emit(&buf[..len]);
        }
    } else {
        let paint_nodes: Vec<NodeId> = dirty
            .iter()
            .copied()
            .filter(|&id| has_visual_interaction_effect(store, id, dirty_paint_paras))
            .collect();
        if !paint_nodes.is_empty() {
            emit(&paint_nodes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nve_store::ChangeSet;

    #[test]
    fn plain_container_has_no_visual_interaction_effect_while_focusable_does() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (plain, focusable) = {
            let mut tx = store.tx();
            let plain = tx.create();
            let focusable = tx.create();
            tx.edit::<Interaction>(focusable).focusable(true);
            tx.set_children(NodeId::ROOT, &[plain, focusable]);
            tx.commit_into(&mut changes);
            (plain, focusable)
        };
        assert!(!has_visual_interaction_effect(&store, plain, &[]));
        assert!(has_visual_interaction_effect(&store, focusable, &[]));
        assert!(has_visual_interaction_effect(&store, plain, &[plain]));
    }
}
