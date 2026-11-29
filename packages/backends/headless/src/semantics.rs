//! Live [`SemanticTree`] access on [`HeadlessBackend`] through the scene's style cascade.

use nve_layout::StoreLayoutEngine;
use nve_store::{NodeId, NodeStore};
use nve_tables::semantics::SemanticStyleOracle;
use nve_tables::semantics_query::SemanticTree;
use nve_tables::tables::{Interaction, Visibility, Visual, is_display_none_with};

use crate::HeadlessBackend;

/// [`SemanticStyleOracle`] backed by a live [`HeadlessBackend`]'s `InteractionTracker` and
/// `StateRules`, keeping `:hover`/`:active`/`:focus`/`:disabled` visibility and display overrides
/// in 1:1 parity with layout and paint.
pub struct HeadlessSemanticOracle<'a, L: StoreLayoutEngine> {
    backend: &'a HeadlessBackend<L>,
}

impl<L: StoreLayoutEngine> SemanticStyleOracle for HeadlessSemanticOracle<'_, L> {
    #[inline]
    fn is_display_none(&self, store: &NodeStore, id: NodeId) -> bool {
        let display = self.backend.scene().style_cascade().display(store, id);
        !store.is_live(id) || is_display_none_with(store, id, display)
    }

    #[inline]
    fn visibility(&self, store: &NodeStore, id: NodeId) -> Visibility {
        self.backend
            .scene()
            .style_cascade()
            .patched(store, id, Visual::VISIBILITY)
            .unwrap_or_else(|| {
                store
                    .try_row::<Visual>(id)
                    .map_or(Visibility::Inherit, |v| v.visibility())
            })
    }

    #[inline]
    fn is_node_disabled(&self, store: &NodeStore, id: NodeId) -> bool {
        self.backend.interaction_tracker().is_disabled(id)
            || store
                .try_row::<Interaction>(id)
                .is_some_and(|i| i.disabled())
    }
}

impl<L: StoreLayoutEngine> HeadlessBackend<L> {
    /// Returns a [`SemanticTree`] backed by this backend's live `InteractionTracker` / `StateRules`.
    #[inline]
    pub fn semantic_tree<'a>(
        &'a self,
        store: &'a NodeStore,
    ) -> SemanticTree<'a, HeadlessSemanticOracle<'a, L>> {
        SemanticTree::with_oracle(store, HeadlessSemanticOracle { backend: self })
    }
}
