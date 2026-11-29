//! Zero-copy [`A11yGeometryProvider`] adapter feeding `nve_accessibility` from the Skia shell's
//! store + backend state.

use std::borrow::Cow;

use accesskit::Affine;
use nve_abi::NodeId;
use nve_accessibility::{transform_2d_to_affine, A11yGeometryProvider, A11yOverlayInfo};
use nve_engine::LayoutRect;
use nve_store::NodeStore;

use super::session::ShellSkiaBackend;

/// Zero-copy [`A11yGeometryProvider`] adapter over `(&NodeStore, &ShellSkiaBackend)`.
pub(crate) struct SkiaA11yGeometry<'a> {
    store: &'a NodeStore,
    backend: &'a ShellSkiaBackend,
    scale_factor: f32,
    root_has_layout: bool,
}

impl<'a> SkiaA11yGeometry<'a> {
    #[inline]
    pub(crate) fn new(
        store: &'a NodeStore,
        backend: &'a ShellSkiaBackend,
        scale_factor: f32,
    ) -> Self {
        let root_has_layout = backend.layout_tree().layout_of(NodeId::ROOT).is_some();
        Self {
            store,
            backend,
            scale_factor,
            root_has_layout,
        }
    }
}

impl A11yGeometryProvider for SkiaA11yGeometry<'_> {
    #[inline]
    fn scale_factor(&self) -> f32 {
        self.scale_factor
    }

    #[inline]
    fn layout_rect(&self, id: NodeId) -> Option<LayoutRect> {
        self.backend.layout_tree().layout_of(id)
    }

    #[inline]
    fn scroll_offset(&self, id: NodeId) -> (f32, f32) {
        self.backend.scroll_offset(id)
    }

    #[inline]
    fn visual_scroll_shift(&self, id: NodeId) -> Option<(f32, f32)> {
        Some(self.backend.visual_scroll_shift(self.store, id))
    }

    #[inline]
    fn scroll_content_size(&self, id: NodeId) -> Option<(f32, f32)> {
        self.backend.scroll_content_size(self.store, id)
    }

    #[inline]
    fn sticky_delta(&self, id: NodeId) -> (f32, f32) {
        self.backend.layout_tree().compute_sticky_delta(self.store, id)
    }

    #[inline]
    fn node_affine(&self, store: &NodeStore, id: NodeId) -> Option<Affine> {
        let tf = self.backend.effective_transform(store, id)?;
        let r = self.backend.layout_tree().layout_of(id)?;
        Some(transform_2d_to_affine(tf, r))
    }

    #[inline]
    fn focused_node(&self) -> Option<NodeId> {
        self.backend.focused_node()
    }

    #[inline]
    fn text_input_value(&self, id: NodeId) -> Option<Cow<'_, str>> {
        self.backend.text_input_value(self.store, id).map(Cow::Owned)
    }

    #[inline]
    fn text_selection_bytes(&self, id: NodeId) -> Option<(usize, usize)> {
        let fs = self.backend.focus_state();
        if fs.focused_node == Some(id) {
            Some((fs.selection_anchor, fs.caret_byte_index))
        } else {
            None
        }
    }

    #[inline]
    fn is_display_none(&self, store: &NodeStore, id: NodeId) -> bool {
        if id == NodeId::ROOT {
            return false;
        }
        if self.backend.is_node_display_none_effective(store, id) {
            return true;
        }
        if self.backend.is_node_display_contents_effective(store, id) || store.is_inline(id) {
            return false;
        }
        self.root_has_layout && self.backend.layout_tree().layout_of(id).is_none()
    }

    #[inline]
    fn is_display_contents(&self, store: &NodeStore, id: NodeId) -> bool {
        self.backend.is_node_display_contents_effective(store, id)
    }

    #[inline]
    fn inline_node_bounds(&self, paragraph_id: NodeId, inline_id: NodeId) -> Option<LayoutRect> {
        self.backend
            .inline_node_bounds(self.store, paragraph_id, inline_id)
    }

    #[inline]
    fn paragraph_text(&self, paragraph_id: NodeId) -> Option<&str> {
        self.backend.paragraph_text(self.store, paragraph_id)
    }

    #[inline]
    fn owner_paragraph(&self, id: NodeId) -> Option<NodeId> {
        self.backend.owner_paragraph(id)
    }

    #[inline]
    fn open_overlay_count(&self) -> usize {
        self.backend.layout_tree().scene().open_overlays().len()
    }

    #[inline]
    fn open_overlay_at(&self, index: usize) -> Option<A11yOverlayInfo> {
        let ro = self.backend.layout_tree().scene().open_overlays().get(index)?;
        Some(A11yOverlayInfo {
            node: ro.node,
            origin_x: ro.origin_x,
            origin_y: ro.origin_y,
            width: ro.width,
            height: ro.height,
            is_modal: ro.is_modal,
        })
    }

    #[inline]
    fn topmost_modal(&self) -> Option<NodeId> {
        self.backend.layout_tree().scene().top_layer().topmost_modal()
    }

    #[inline]
    fn resolved_overlay(&self, id: NodeId) -> Option<A11yOverlayInfo> {
        let ro = self.backend.layout_tree().scene().resolved_overlay(id)?;
        Some(A11yOverlayInfo {
            node: ro.node,
            origin_x: ro.origin_x,
            origin_y: ro.origin_y,
            width: ro.width,
            height: ro.height,
            is_modal: ro.is_modal,
        })
    }
}
