//! A modal fences off its background. Its own contents can still navigate.
//! Hints and passive popovers may listen for Escape without owning navigation.
use nativeview_engine::semantics::{
    SemanticStyleOracle, is_top_layer_root, is_within_subtree, topmost_open_modal,
};
use nativeview_store::{NodeId, NodeStore, NvTable};
use nativeview_tables::tables::{
    Accessibility, AriaRole, Interaction, Overlay, OverlayFlags, OverlayLayer, is_node_display_none,
};

struct Interactive;

impl SemanticStyleOracle for Interactive {
    fn is_display_none(&self, store: &NodeStore, id: NodeId) -> bool {
        // A visible preview is scenery even if it includes a dialog of its own.
        is_node_display_none(store, id) || store.try_row::<Interaction>(id).is_some_and(|i| i.inert())
    }
}

pub(in crate::view_ui) struct Overlays<'a> {
    store: &'a NodeStore,
    modal: Option<NodeId>,
}

impl<'a> Overlays<'a> {
    pub(in crate::view_ui) fn new(store: &'a NodeStore, scratch: &mut Vec<NodeId>) -> Self {
        Self { store, modal: topmost_open_modal(store, &Interactive, scratch) }
    }

    pub(in crate::view_ui) fn blocks(&self, viewport: NodeId, escape: bool) -> bool {
        let store = self.store;
        if let Some(modal) = self.modal
            && !is_within_subtree(store, viewport, modal)
        {
            return true;
        }
        let Some(rows) = store.table_storage(Overlay::slot()) else { return false };
        rows.owners.iter().take(rows.row_count).any(|&id| {
            let Some(row) = store.try_row::<Overlay>(id) else { return false };
            let flags = row.options();
            if !flags.contains(OverlayFlags::OPEN) || flags.contains(OverlayFlags::MANUAL) {
                return false;
            }
            // Menus can be exposed either in the menu layer or as a popover
            // with a menu/listbox accessibility role.
            let blocking = match row.layer() {
                OverlayLayer::Modal => false, // already resolved in document order
                OverlayLayer::Menu => true,
                OverlayLayer::Popover => flags.closes_on_escape()
                    && (escape || store.try_row::<Accessibility>(id).is_some_and(|a| {
                        matches!(a.role(), Some(AriaRole::Menu | AriaRole::ListBox))
                    })),
                OverlayLayer::Hint | OverlayLayer::Toast => escape && flags.closes_on_escape(),
            };
            blocking && is_top_layer_root(store, &Interactive, id)
                && self.modal.is_none_or(|m| is_within_subtree(store, id, m))
                && !is_within_subtree(store, viewport, id)
        })
    }
}
