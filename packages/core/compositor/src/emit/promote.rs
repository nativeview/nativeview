//! Paint-time top-layer promotion (`OVERRIDE_TOP_LAYER_PROMOTE`) and clip override
//! (`OVERRIDE_CLIP_RECT`) resolution for [`super::SceneSyncEnv`].

use nativeview_abi::NodeId;
use nativeview_engine::LayoutRect;
use nativeview_layout::StoreLayoutEngine;
use nativeview_tables::clip::{ClipShape, ClipShapeRes};
use nativeview_tables::shape::{BoxShape, BoxShapeRes};

use super::SceneSyncEnv;
use crate::hooks::{CompositorFrameHooks, CompositorPlugins};

impl<L: StoreLayoutEngine, H: CompositorFrameHooks, P: CompositorPlugins> SceneSyncEnv<'_, L, H, P> {
    /// Returns `true` when a frame hook promotes `id` into the top layer.
    #[inline]
    pub(crate) fn is_promoted(&self, id: NodeId) -> bool {
        self.frame_hooks.has_top_layer_promotions() && self.frame_hooks.is_top_layer_promoted(id)
    }

    /// Returns `true` when `id` roots a top-layer scope: an open overlay or a promoted node.
    #[inline]
    pub(crate) fn is_top_layer_root(&self, id: NodeId) -> bool {
        self.layout_scene.resolved_overlay(id).is_some() || self.is_promoted(id)
    }

    /// Viewport-space top-layer box of top-layer root `id`: an open overlay's resolved box, or a
    /// promoted node's [`nativeview_layout::LaidOutScene::promoted_box`] (its own viewport-space
    /// `promoted_rect`, else its (rect-overridden) layout box carried by its ancestors'
    /// scroll, sticky, and enclosing-overlay offsets). `None` for any other node.
    pub(crate) fn top_layer_box(&self, id: NodeId) -> Option<LayoutRect> {
        if let Some(ro) = self.layout_scene.resolved_overlay(id) {
            return Some(LayoutRect {
                x: ro.origin_x,
                y: ro.origin_y,
                width: ro.width,
                height: ro.height,
            });
        }
        if !self.is_promoted(id) {
            return None;
        }
        self.layout_scene.promoted_box(self.store, id, self.frame_hooks.promoted_rect(id), |n, base| {
            self.frame_hooks.resolve_rect(n, base)
        })
    }

    /// Effective clip-path of `id` at border-box size `(width, height)`: a live, finite clip
    /// override as a rounded inset (sizes and radius clamped to `>= 0`), else the authored
    /// `clip-path` (`None` for `display: contents`).
    pub(crate) fn resolve_clip_shape(
        &self,
        id: NodeId,
        is_contents: bool,
        width: f32,
        height: f32,
    ) -> Option<ClipShape> {
        if is_contents {
            return None;
        }
        if let Some((r, radius)) =
            self.frame_hooks.resolve_clip_rect(id).and_then(|(r, radius)| r.sanitized_clip(radius))
        {
            return Some(ClipShape::inset_rect(r.x, r.y, r.width, r.height, radius, width, height));
        }
        self.layout_scene
            .effective_clip_path_res(self.store, id)
            .and_then(|rid| self.store.resource::<ClipShapeRes>(rid))
            .map(|v| v.to_owned())
    }

    /// Effective `border-shape` of `id` (`None` for `display: contents` or `BoxShape::None`).
    pub(crate) fn resolve_border_shape(&self, id: NodeId, is_contents: bool) -> Option<BoxShape> {
        if is_contents {
            return None;
        }
        self.layout_scene
            .effective_border_shape_res(self.store, id)
            .and_then(|rid| self.store.resource::<BoxShapeRes>(rid))
            .filter(|v| !v.is_none())
            .map(|v| v.to_owned())
    }
}
