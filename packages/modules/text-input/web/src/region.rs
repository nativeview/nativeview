//! Web leaf of [`TextRegion`] (`nv.text_region`).

use nativeview_backend_web::html::write_attr;
use nativeview_backend_web::{WebSystemCommitCtx, WebTableCaps, WebTableSystem};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};
use nativeview_text_input::TextRegion;

use crate::TextInputWebSystem;

/// [`WebTableSystem`] plugin for [`TextRegion`]. [`TextInputWebSystem`] brings it along.
#[derive(Debug, Clone)]
pub struct TextRegionWebSystem {
    #[cfg_attr(not(target_arch = "wasm32"), expect(dead_code))]
    fields: TextInputWebSystem,
}

impl TextRegionWebSystem {
    pub(crate) fn new(fields: TextInputWebSystem) -> Self {
        Self { fields }
    }
}

/// The region that reads `node` together with others.
pub(crate) fn region_of(store: &NodeStore, node: NodeId) -> Option<NodeId> {
    let mut at = store.parent(node);
    while let Some(node) = at {
        if store.has::<TextRegion>(node) {
            return Some(node);
        }
        at = store.parent(node);
    }
    None
}

fn is_read_only(store: &NodeStore, region: NodeId) -> bool {
    store.try_row::<TextRegion>(region).is_some_and(|r| r.read_only())
}

/// Whether the region of `node`, if it is in one, lets the user write.
#[cfg(target_arch = "wasm32")]
pub(crate) fn lets_write(store: &NodeStore, node: NodeId) -> bool {
    region_of(store, node).is_none_or(|region| !is_read_only(store, region))
}

impl WebTableSystem for TextRegionWebSystem {
    fn slot(&self) -> TableSlot {
        TextRegion::slot()
    }

    fn priority(&self) -> u8 {
        45
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::SSR_ATTRS
            | WebTableCaps::REMOVE_NODE
            | WebTableCaps::FRAME_HOOKS
    }

    fn tracked_events_word(&self) -> Option<u8> {
        Some(TextRegion::DESC.events_word)
    }

    fn write_ssr_attrs(
        &self,
        store: &NodeStore,
        node: NodeId,
        _id_scope: Option<&str>,
        out: &mut String,
    ) {
        // Not editable yet: nobody types before it listens.
        write_attr("aria-multiline", "true", out);
        if is_read_only(store, node) {
            write_attr("aria-readonly", "true", out);
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        let read_only = is_read_only(store, node);
        ctx.set_attr(node, "contenteditable", "true");
        ctx.set_attr(node, "aria-multiline", "true");
        if read_only {
            ctx.set_attr(node, "aria-readonly", "true");
        } else {
            ctx.remove_attr(node, "aria-readonly");
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(el) = ctx.live_element {
            self.fields.mount_region(store, node, el);
        }
    }

    fn remove_node(&self, ctx: &mut WebSystemCommitCtx<'_>, node: NodeId) {
        for name in ["contenteditable", "aria-multiline", "aria-readonly"] {
            ctx.remove_attr(node, name);
        }
        #[cfg(target_arch = "wasm32")]
        self.fields.unmount_region(node);
    }

    #[cfg(target_arch = "wasm32")]
    fn before_live_commit(
        &self,
        _store: &NodeStore,
        changes: &nativeview_store::ChangeSet,
        _live: &nativeview_abi::hash::HashMap<NodeId, web_sys::Element>,
    ) {
        let slot = TextRegion::slot();
        let moves = !changes.children.is_empty() || changes.table(slot).is_some();
        self.fields.before_commit(moves);
    }

    #[cfg(target_arch = "wasm32")]
    fn after_live_commit(
        &self,
        store: &NodeStore,
        live: &nativeview_abi::hash::HashMap<NodeId, web_sys::Element>,
    ) {
        self.fields.settle_regions(store, live);
    }
}
