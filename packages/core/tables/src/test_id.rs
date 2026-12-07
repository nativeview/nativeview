//! Structural `DebugId::test_id` lookups on [`NodeStore`] (Testing Library `getByTestId`): plain
//! document-order tree searches with no accessibility, visibility, or modal filtering.

use core::ops::ControlFlow;

use nativeview_abi::NodeId;
use nativeview_store::NodeStore;

use crate::semantics_query::{SemanticQueryError, SemanticTree};
use crate::tables::{DebugId, TextContent};

/// Visits every live node connected to the root whose non-empty `DebugId::test_id` satisfies
/// `is_match`, in document pre-order, until `on_match` breaks. Zero heap allocations once `stack`
/// has capacity.
pub fn visit_test_ids_where(
    store: &NodeStore,
    mut is_match: impl FnMut(&str) -> bool,
    stack: &mut Vec<NodeId>,
    mut on_match: impl FnMut(NodeId) -> ControlFlow<()>,
) {
    stack.clear();
    stack.push(NodeId::ROOT);
    while let Some(cur) = stack.pop() {
        if !store.is_live(cur) {
            continue;
        }
        if store
            .try_row::<DebugId>(cur)
            .is_some_and(|dbg| !dbg.test_id().is_empty() && is_match(dbg.test_id()))
            && on_match(cur).is_break()
        {
            return;
        }
        for &child in store.children(cur).iter().rev() {
            stack.push(child);
        }
    }
}

/// [`visit_test_ids_where`] for an exact `test_id` (an empty `test_id` matches nothing).
pub fn visit_by_test_id(
    store: &NodeStore,
    test_id: &str,
    stack: &mut Vec<NodeId>,
    on_match: impl FnMut(NodeId) -> ControlFlow<()>,
) {
    if !test_id.is_empty() {
        visit_test_ids_where(store, |tid| tid == test_id, stack, on_match);
    }
}

/// Structural `test_id` queries on [`NodeStore`].
pub trait TestIdExt {
    /// First live connected node in document order whose `test_id` equals `test_id`.
    fn find_by_test_id(&self, test_id: &str) -> Option<NodeId>;

    /// First live connected node in document order whose non-empty `test_id` satisfies
    /// `is_match` (prefix families such as `nav-item-*`).
    fn find_by_test_id_where(&self, is_match: impl FnMut(&str) -> bool) -> Option<NodeId>;

    /// Exactly one match, else a [`SemanticQueryError`] carrying a tree summary.
    fn get_by_test_id(&self, test_id: &str) -> Result<NodeId, SemanticQueryError>;

    /// `TextContent::text` of the first live node with `test_id` (`""` if it has no `TextContent`
    /// row), or `None` when no live node matches `test_id`.
    fn text_by_test_id(&self, test_id: &str) -> Option<&str>;
}

impl TestIdExt for NodeStore {
    fn find_by_test_id(&self, test_id: &str) -> Option<NodeId> {
        let mut found = None;
        visit_by_test_id(self, test_id, &mut Vec::new(), |id| {
            found = Some(id);
            ControlFlow::Break(())
        });
        found
    }

    fn find_by_test_id_where(&self, is_match: impl FnMut(&str) -> bool) -> Option<NodeId> {
        let mut found = None;
        visit_test_ids_where(self, is_match, &mut Vec::new(), |id| {
            found = Some(id);
            ControlFlow::Break(())
        });
        found
    }

    fn get_by_test_id(&self, test_id: &str) -> Result<NodeId, SemanticQueryError> {
        let mut matches = Vec::new();
        visit_by_test_id(self, test_id, &mut Vec::new(), |id| {
            matches.push(id);
            ControlFlow::Continue(())
        });
        let query = || format!("test_id={test_id:?}");
        match matches.len() {
            1 => Ok(matches[0]),
            0 => Err(SemanticQueryError::NotFound {
                query: query(),
                tree_summary: SemanticTree::new(self).format_tree_summary(),
            }),
            _ => Err(SemanticQueryError::MultipleMatches {
                query: query(),
                matches,
                tree_summary: SemanticTree::new(self).format_tree_summary(),
            }),
        }
    }

    fn text_by_test_id(&self, test_id: &str) -> Option<&str> {
        let id = self.find_by_test_id(test_id)?;
        Some(self.try_row::<TextContent>(id).map_or("", |row| row.text()))
    }
}
