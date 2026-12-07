//! [`DragPayloadContributor`](nativeview_engine::drag::DragPayloadContributor) for
//! [`Image`](crate::Image) (`nv.image`) nodes.

use std::sync::Arc;

use nativeview_abi::{DragPayload, NodeId};
use nativeview_engine::drag::{
    build_internal_drag_payload, DragPayloadContributor, DragPayloadRegistry,
};
use nativeview_store::{NodeStore, NvTable};

use crate::table::{read_image_src, Image, ImageSrcView};

/// [`DragPayloadContributor`] supplying a `text/uri-list` payload for URL-backed [`Image`] nodes,
/// or `text/plain` from non-empty `alt` text when the image uses inline bytes.
#[derive(Debug, Default, Clone, Copy)]
pub struct ImageDragContributor;

impl DragPayloadContributor for ImageDragContributor {
    #[inline]
    fn contribute(&self, store: &NodeStore, node: NodeId) -> Option<DragPayload> {
        let row = store.try_row::<Image>(node)?;
        if let Some(ImageSrcView::Url(url)) = read_image_src(store, row.src())
            && !url.is_empty()
        {
            return Some(build_internal_drag_payload("text/uri-list", url));
        }
        let alt = row.alt();
        (!alt.is_empty()).then(|| build_internal_drag_payload("text/plain", alt))
    }
}

/// Registers [`ImageDragContributor`] on `registry` at `Image::slot()`.
pub fn register_image_drag_contributor(registry: &mut DragPayloadRegistry) -> bool {
    registry.register(Image::slot(), Arc::new(ImageDragContributor))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::table::ImageSrc;
    use nativeview_store::ChangeSet;

    #[test]
    fn image_drag_contributor_prefers_url_then_alt() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (url_node, alt_node, empty_node) = {
            let mut tx = store.tx();
            let u = tx.create();
            let a = tx.create();
            let e = tx.create();
            tx.set_children(NodeId::ROOT, &[u, a, e]);
            let src = ImageSrc::Url("https://example.com/pic.png".into());
            tx.edit::<Image>(u).src(Some(&src)).alt("fallback alt");
            tx.edit::<Image>(a).alt("inline image alt");
            tx.edit::<Image>(e);
            tx.commit_into(&mut changes);
            (u, a, e)
        };
        let mut reg = DragPayloadRegistry::new();
        register_image_drag_contributor(&mut reg);

        let p_url = reg.resolve_internal_payload(&store, url_node, "", "");
        assert_eq!(p_url.uris, vec!["https://example.com/pic.png".to_owned()]);

        let p_alt = reg.resolve_internal_payload(&store, alt_node, "", "");
        assert_eq!(p_alt.text.as_deref(), Some("inline image alt"));

        assert!(reg.contribute(&store, empty_node).is_none());
    }
}
