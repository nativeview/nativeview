//! Close requests and pointer drags have different owners. For each one,
//! keep the frontmost eligible root, so a lower dialog or menu cannot veto
//! navigation inside a surface painted above it.
use nativeview_engine::semantics::{
    SemanticStyleOracle, is_within_subtree, walk_top_layer_chain,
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

/// A root's path of child indices in the surface's reused scratch buffer.
/// walk_top_layer_chain reports leaf first, so compare paths in reverse.
/// The last entry is the paint tier (toasts above the other roots).
#[derive(Clone, Copy)]
struct Root {
    id: NodeId,
    start: usize,
    end: usize,
}

impl Root {
    fn above(self, other: Option<Self>, paths: &[usize]) -> bool {
        other.is_none_or(|old| {
            paths[self.start..self.end].iter().rev()
                .cmp(paths[old.start..old.end].iter().rev())
                .is_gt()
        })
    }
}

pub(in crate::view_ui) struct Overlays<'a> {
    store: &'a NodeStore,
    back: Option<Root>,
    pointer: Option<Root>,
}

impl<'a> Overlays<'a> {
    pub(in crate::view_ui) fn new(store: &'a NodeStore, paths: &mut Vec<usize>) -> Self {
        let mut owners = Self { store, back: None, pointer: None };
        let Some(rows) = store.table_storage(Overlay::slot()) else { return owners };
        paths.clear();
        for &id in rows.owners.iter().take(rows.row_count) {
            let Some(row) = store.try_row::<Overlay>(id) else { continue };
            let flags = row.options();
            if !flags.contains(OverlayFlags::OPEN) {
                continue;
            }
            // Match the runtime close-request action. A non-dismissible modal
            // also stops Back, even though no close event will be sent to it.
            let layer = row.layer();
            let back = layer == OverlayLayer::Modal || flags.closes_on_escape();
            let pointer = match layer {
                OverlayLayer::Modal => true,
                OverlayLayer::Menu => !flags.contains(OverlayFlags::MANUAL),
                OverlayLayer::Popover => back && store.try_row::<Accessibility>(id).is_some_and(|a| {
                    matches!(a.role(), Some(AriaRole::Menu | AriaRole::ListBox))
                }),
                OverlayLayer::Hint | OverlayLayer::Toast => false,
            };
            if !back && !pointer {
                continue;
            }

            // Table insertion order can differ from the document after a
            // Show, a reparent or a sibling reorder. Use the same ancestor
            // walk and root-first path order as the layout top-layer index.
            let start = paths.len();
            let mut child = id;
            let visible = walk_top_layer_chain(store, &Interactive, NodeId::ROOT, id, |parent| {
                if rows.row_count > 1 {
                    paths.push(store.children(parent).iter().position(|&n| n == child).unwrap_or_default());
                    child = parent;
                }
            });
            if !visible {
                paths.truncate(start);
                continue;
            }
            if rows.row_count > 1 {
                paths.push(usize::from(layer == OverlayLayer::Toast));
            }
            let root = Root { id, start, end: paths.len() };
            if back && root.above(owners.back, paths) {
                owners.back = Some(root);
            }
            if pointer && root.above(owners.pointer, paths) {
                owners.pointer = Some(root);
            }
        }
        owners
    }

    pub(in crate::view_ui) fn blocks_back(&self, viewport: NodeId) -> bool {
        self.back.is_some_and(|root| !is_within_subtree(self.store, viewport, root.id))
    }

    pub(in crate::view_ui) fn blocks_pointer(&self, viewport: NodeId) -> bool {
        self.pointer.is_some_and(|root| !is_within_subtree(self.store, viewport, root.id))
    }
}
