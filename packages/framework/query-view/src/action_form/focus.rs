//! Resolve mounted targets at focus time. Keyed rows can move in the tree without remounting.

use super::state::ActionFormState;
use nativeview_store::{MAX_TREE_DEPTH, NodeId, NodeStore};
use nativeview_tables::tables::{
    Accessibility, Interaction, Visibility, Visual, is_node_display_none,
};

/// Registration order suffices for headless forms. Mounted inputs use the live child order
/// and omit hidden/disabled subtrees, including ancestors of the input.
pub(super) fn document_position(store: &NodeStore, node: NodeId) -> Option<Vec<usize>> {
    if !store.is_live(node) || !store.is_connected(node) {
        return None;
    }
    let mut current = node;
    let mut order = Vec::new();
    let mut visibility = Visibility::Inherit;
    for _ in 0..MAX_TREE_DEPTH {
        if store
            .try_row::<Interaction>(current)
            .is_some_and(|i| i.disabled() || i.inert())
            || store
                .try_row::<Accessibility>(current)
                .is_some_and(|a| a.hidden() || a.until_found())
            || is_node_display_none(store, current)
        {
            return None;
        }
        if visibility == Visibility::Inherit
            && let Some(v) = store.try_row::<Visual>(current)
        {
            visibility = v.visibility();
            if visibility == Visibility::Hidden {
                return None;
            }
        }
        let Some(parent) = store.parent(current).filter(|p| *p != current) else {
            break;
        };
        order.push(
            store
                .children(parent)
                .iter()
                .position(|&id| id == current)?,
        );
        current = parent;
    }
    order.reverse();
    Some(order)
}

impl ActionFormState {
    pub fn resolve_target(&self, store: &NodeStore) -> Option<u64> {
        self.iter()
            .filter(|f| f.focusable() && f.message().is_some())
            .filter_map(|f| Some((document_position(store, f.control?.1)?, f.id)))
            .min_by(|a, b| a.0.cmp(&b.0))
            .map(|(_, id)| id)
    }
}
