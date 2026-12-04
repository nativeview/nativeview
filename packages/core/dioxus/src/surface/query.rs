//! WAI-ARIA semantic UI queries on [`DioxusSurface`].
//!
//! Queries evaluate directly against the surface's single-owner [`nativeview_store::NodeStore`] with
//! static table reads ([`nativeview_tables::semantics::StaticSemanticOracle`]): `Display::None`,
//! `Visibility`, closed `Overlay`, `aria-hidden`, open modal inertness, `Interaction::disabled`,
//! and W3C AccName 1.2. Dynamic `:hover`/`:active`/`:focus` `StateRules` overrides are honored by
//! `HeadlessBackend::semantic_tree` instead.

use nativeview_tables::semantics_query::SemanticTree;

use crate::DioxusSurface;

impl DioxusSurface {
    /// Returns a [`SemanticTree`] (`find_by_role`, `get_by_role`, `find_by_label`, …) borrowing
    /// this surface's `NodeStore`.
    #[inline]
    pub fn semantic_tree(&self) -> SemanticTree<'_> {
        SemanticTree::new(self.store())
    }
}
