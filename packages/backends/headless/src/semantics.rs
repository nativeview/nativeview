//! Live [`SemanticTree`] access on [`HeadlessBackend`] through the scene's style cascade.

use nativeview_layout::{StoreLayoutEngine, StyleCascade};
use nativeview_store::NodeStore;
use nativeview_tables::semantics_query::SemanticTree;

use crate::HeadlessBackend;

impl<L: StoreLayoutEngine> HeadlessBackend<L> {
    /// Returns a [`SemanticTree`] reading the scene's live cascade (`@media`, `@container`,
    /// `show_on`, `StateRules`, `:disabled`), in 1:1 parity with layout and paint.
    #[inline]
    pub fn semantic_tree<'a>(&'a self, store: &'a NodeStore) -> SemanticTree<'a, StyleCascade<'a, L>> {
        SemanticTree::with_oracle(store, self.scene().style_cascade())
    }
}
