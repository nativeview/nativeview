//! [`IslandRegionWebSystem`]: SSR stamps an [`IslandRegion`] node's shared island attributes; in
//! the browser the island controller activates the region when its trigger fires (also for
//! regions created after a client-side navigation, since activation follows the row, not a DOM
//! scan).

use nativeview_backend_web::{WebSystemCommitCtx, WebTableCaps, WebTableSystem};
use nativeview_island::IslandRegion;
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};

#[cfg(target_arch = "wasm32")]
use crate::loader;
use crate::write_island_attrs;

/// `WebTableSystem` plugin for [`IslandRegion`] (`nv.island.region`). The region's subtree stays
/// the host's: this plugin neither tags nor owns its children.
#[derive(Clone)]
pub struct IslandRegionWebSystem {
    #[cfg(target_arch = "wasm32")]
    owner_id: u32,
}

impl Default for IslandRegionWebSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl IslandRegionWebSystem {
    pub fn new() -> Self {
        Self {
            #[cfg(target_arch = "wasm32")]
            owner_id: crate::next_owner_id(),
        }
    }
}

impl WebTableSystem for IslandRegionWebSystem {
    fn slot(&self) -> TableSlot {
        IslandRegion::slot()
    }

    fn priority(&self) -> u8 {
        110
    }

    fn capabilities(&self) -> WebTableCaps {
        #[cfg(target_arch = "wasm32")]
        {
            WebTableCaps::SSR_ATTRS | WebTableCaps::REMOVE_NODE
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            WebTableCaps::SSR_ATTRS
        }
    }

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) {
        if let Some(row) = store.try_row::<IslandRegion>(node) {
            write_island_attrs(row.id(), row.trigger(), out);
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        _store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        ctx.request_connected_sync(node);
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_connected(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        if let Some(row) = store.try_row::<IslandRegion>(node) {
            loader::sync_region(self.owner_id, el, row.id(), row.trigger());
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn remove_node(&self, ctx: &mut WebSystemCommitCtx<'_>, _node: NodeId) {
        if let Some(el) = ctx.live_element {
            loader::remove_region(el);
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn reset(&self) {
        loader::reset_owner(self.owner_id);
    }
}
