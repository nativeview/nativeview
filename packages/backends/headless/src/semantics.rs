//! Live `InteractionTracker`-aware [`SemanticTree`] access on [`HeadlessBackend`].

use nve_layout::StoreLayoutEngine;
use nve_store::{NodeId, NodeStore, NveTable, Prop, ScalarField};
use nve_tables::semantics::SemanticStyleOracle;
use nve_tables::semantics_query::SemanticTree;
use nve_tables::tables::{Display, Interaction, Layout, Visibility, Visual, is_display_none_with};

use crate::HeadlessBackend;

/// [`SemanticStyleOracle`] backed by a live [`HeadlessBackend`]'s `InteractionTracker` and
/// `StateRules`, keeping `:hover`/`:active`/`:focus`/`:disabled` visibility and display overrides
/// in 1:1 parity with layout and paint.
pub struct HeadlessSemanticOracle<'a, L: StoreLayoutEngine> {
    backend: &'a HeadlessBackend<L>,
}

impl<L: StoreLayoutEngine> HeadlessSemanticOracle<'_, L> {
    /// Last live `StateRules` override of `prop` for `id`, if any rule currently applies.
    #[inline]
    fn patched<T: NveTable, V: ScalarField>(
        &self,
        store: &NodeStore,
        id: NodeId,
        prop: Prop<T, V>,
    ) -> Option<V> {
        let mut patched = None;
        self.backend.visit_effective_state_patches(store, id, |pv| {
            if let Some(v) = pv.get_prop(prop) {
                patched = Some(v);
            }
        });
        patched
    }
}

impl<L: StoreLayoutEngine> SemanticStyleOracle for HeadlessSemanticOracle<'_, L> {
    #[inline]
    fn is_display_none(&self, store: &NodeStore, id: NodeId) -> bool {
        let display = self.patched(store, id, Layout::DISPLAY).unwrap_or_else(|| {
            store
                .try_row::<Layout>(id)
                .map_or(Display::default(), |l| l.display())
        });
        !store.is_live(id) || is_display_none_with(store, id, display)
    }

    #[inline]
    fn visibility(&self, store: &NodeStore, id: NodeId) -> Visibility {
        self.patched(store, id, Visual::VISIBILITY)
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
