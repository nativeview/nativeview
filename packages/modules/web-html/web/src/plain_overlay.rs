//! [`PlainOverlayWebSystem`]: an `Overlay` row on an element that is neither a `<dialog>` nor a
//! `[popover]` (a headless `nativeview-primitives` overlay) joins the top-layer runtime's show
//! order, so close requests reach it ([`crate::close_watch`]) and a modal one blocks the light
//! dismiss of the overlays beneath it.

use nativeview_backend_web::{WebSystemCommitCtx, WebTableCaps, WebTableSystem};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};
use nativeview_tables::tables::{Overlay, OverlayFlags, OverlayLayer};
use nativeview_web_html::{HtmlSemantics, SemanticElement};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::JsCast;

/// `WebTableSystem` plugin for [`Overlay`] rows on plain elements (no `<dialog>` / `[popover]`
/// `HtmlSemantics`, which [`crate::HtmlSemanticsWebSystem`] drives). It renders nothing.
#[derive(Debug, Default, Clone, Copy)]
pub struct PlainOverlayWebSystem;

/// Whether `node`'s `HtmlSemantics` renders a native top-layer element (it owns the overlay).
fn is_native_overlay(store: &NodeStore, node: NodeId) -> bool {
    store
        .try_row::<HtmlSemantics>(node)
        .is_some_and(|r| r.popover().is_some() || r.element() == Some(SemanticElement::Dialog))
}

/// `(open, escapable, modal)` of a plain overlay row.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn plain_overlay_state(store: &NodeStore, node: NodeId) -> Option<(bool, bool, bool)> {
    let ov = store.try_row::<Overlay>(node)?;
    let options = ov.options();
    Some((
        options.contains(OverlayFlags::OPEN),
        options.closes_on_escape(),
        ov.layer() == OverlayLayer::Modal,
    ))
}

impl WebTableSystem for PlainOverlayWebSystem {
    fn slot(&self) -> TableSlot {
        Overlay::slot()
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::REMOVE_NODE
    }

    fn commit_node(&self, ctx: &mut WebSystemCommitCtx<'_>, store: &NodeStore, node: NodeId, _dirty_words: u32) {
        if !is_native_overlay(store, node) {
            ctx.request_connected_sync(node);
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_connected(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        if is_native_overlay(store, node) {
            return;
        }
        match plain_overlay_state(store, node) {
            Some((open, escapable, modal)) => crate::overlay::sync_plain_overlay(open, escapable, modal, el),
            None => crate::overlay::untrack_overlay(el),
        }
    }

    fn remove_node(&self, ctx: &mut WebSystemCommitCtx<'_>, _node: NodeId) {
        #[cfg(target_arch = "wasm32")]
        if let Some(el) = ctx.live_element
            && !el.has_attribute("popover")
            && el.dyn_ref::<web_sys::HtmlDialogElement>().is_none()
        {
            crate::overlay::untrack_overlay(el);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = ctx;
    }
}

#[cfg(test)]
mod tests {
    use nativeview_store::{ChangeSet, NodeStore};
    use nativeview_tables::tables::{Overlay, OverlayFlags, OverlayLayer};
    use nativeview_web_html::{HtmlSemantics, PopoverMode, SemanticElement};

    use super::{is_native_overlay, plain_overlay_state};

    #[test]
    fn plain_rows_report_open_escapable_modal_and_native_rows_are_skipped() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let [plain, modal, manual, dialog, popover, bare] = std::array::from_fn(|_| tx.create());
        tx.edit::<Overlay>(plain)
            .layer(OverlayLayer::Popover)
            .options(OverlayFlags::OPEN | OverlayFlags::CLOSE_ON_ESCAPE);
        tx.edit::<Overlay>(modal).layer(OverlayLayer::Modal).options(OverlayFlags::OPEN);
        tx.edit::<Overlay>(manual)
            .layer(OverlayLayer::Popover)
            .options(OverlayFlags::OPEN | OverlayFlags::CLOSE_ON_ESCAPE | OverlayFlags::MANUAL);
        tx.edit::<Overlay>(dialog).layer(OverlayLayer::Modal).options(OverlayFlags::OPEN);
        tx.edit::<HtmlSemantics>(dialog).element(Some(SemanticElement::Dialog));
        tx.edit::<Overlay>(popover).options(OverlayFlags::OPEN);
        tx.edit::<HtmlSemantics>(popover).popover(Some(PopoverMode::Auto));
        tx.edit::<HtmlSemantics>(bare).element(Some(SemanticElement::Nav));
        tx.commit_into(&mut changes);

        assert_eq!(plain_overlay_state(&store, plain), Some((true, true, false)));
        assert_eq!(plain_overlay_state(&store, modal), Some((true, false, true)));
        assert_eq!(plain_overlay_state(&store, manual), Some((true, false, false)), "MANUAL never closes");
        assert_eq!(plain_overlay_state(&store, bare), None);
        assert!(!is_native_overlay(&store, plain));
        assert!(!is_native_overlay(&store, bare), "a <nav> is no top-layer element");
        assert!(is_native_overlay(&store, dialog));
        assert!(is_native_overlay(&store, popover));
    }
}
