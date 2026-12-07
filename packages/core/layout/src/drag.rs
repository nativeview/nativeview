//! Built-in core [`DragPayloadContributor`] for `TextContent` (`text/plain`).

use std::sync::Arc;

use nativeview_abi::{DragPayload, NodeId};
use nativeview_engine::drag::{
    DragPayloadContributor, DragPayloadRegistry, build_internal_drag_payload,
};
use nativeview_store::{NodeStore, NvTable};
use nativeview_tables::tables::TextContent;

/// [`DragPayloadContributor`] supplying a `text/plain` payload when a dragged node carries
/// non-empty [`TextContent`].
#[derive(Debug, Default, Clone, Copy)]
pub struct TextDragContributor;

impl DragPayloadContributor for TextDragContributor {
    #[inline]
    fn contribute(&self, store: &NodeStore, node: NodeId) -> Option<DragPayload> {
        let text = store.try_row::<TextContent>(node)?.text();
        (!text.is_empty()).then(|| build_internal_drag_payload("text/plain", text))
    }
}

/// Registers [`TextDragContributor`] on `registry` at `TextContent::slot()`.
pub fn register_text_drag_contributor(registry: &mut DragPayloadRegistry) -> bool {
    registry.register(TextContent::slot(), Arc::new(TextDragContributor))
}
