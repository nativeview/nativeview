//! Live `InteractionTracker`-aware [`SemanticTree`] access on [`HeadlessBackend`].

use nve_layout::StoreLayoutEngine;
use nve_store::{NodeId, NodeStore};
use nve_tables::semantics::SemanticStyleOracle;
use nve_tables::semantics_query::SemanticTree;
use nve_tables::tables::{
    Display, Interaction, Layout, Visibility, Visual, is_closed_overlay, is_hidden_text_input,
};

use crate::HeadlessBackend;

/// [`SemanticStyleOracle`] backed by a live [`HeadlessBackend`]'s `InteractionTracker` and
/// `StateRules`, keeping `:hover`/`:active`/`:focus`/`:disabled` visibility and display overrides
/// in 1:1 parity with layout and paint.
pub struct HeadlessSemanticOracle<'a, L: StoreLayoutEngine> {
    backend: &'a HeadlessBackend<L>,
}

impl<L: StoreLayoutEngine> HeadlessSemanticOracle<'_, L> {
    /// Effective `Display` after live `StateRules` patches, falling back to the static `Layout` row.
    #[inline]
    fn effective_display(&self, store: &NodeStore, id: NodeId) -> Display {
        let mut patched: Option<Display> = None;
        self.backend.visit_effective_state_patches(store, id, |pv| {
            if let Some(d) = pv.get_prop(Layout::DISPLAY) {
                patched = Some(d);
            }
        });
        patched.unwrap_or_else(|| {
            store
                .try_row::<Layout>(id)
                .map_or(Display::default(), |l| l.display())
        })
    }
}

impl<L: StoreLayoutEngine> SemanticStyleOracle for HeadlessSemanticOracle<'_, L> {
    #[inline]
    fn is_display_none(&self, store: &NodeStore, id: NodeId) -> bool {
        !store.is_live(id)
            || is_hidden_text_input(store, id)
            || is_closed_overlay(store, id)
            || self.effective_display(store, id) == Display::None
    }

    #[inline]
    fn is_display_contents(&self, store: &NodeStore, id: NodeId) -> bool {
        if id == NodeId::ROOT
            || !store.is_live(id)
            || is_hidden_text_input(store, id)
            || is_closed_overlay(store, id)
        {
            return false;
        }
        self.effective_display(store, id) == Display::Contents
    }

    #[inline]
    fn visibility(&self, store: &NodeStore, id: NodeId) -> Visibility {
        let mut patched: Option<Visibility> = None;
        self.backend.visit_effective_state_patches(store, id, |pv| {
            if let Some(v) = pv.get_prop(Visual::VISIBILITY) {
                patched = Some(v);
            }
        });
        patched.unwrap_or_else(|| {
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
