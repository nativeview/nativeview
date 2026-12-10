//! Paint-time top-layer promotion (`OVERRIDE_TOP_LAYER_PROMOTE`) and clip override
//! (`OVERRIDE_CLIP_RECT`) resolution for [`super::SceneSyncEnv`].

use nativeview_abi::NodeId;
use nativeview_engine::LayoutRect;
use nativeview_layout::StoreLayoutEngine;
use nativeview_tables::clip::{ClipShape, ClipShapeRes};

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

    /// Viewport-space top-layer box of top-layer root `id` laid out at `base_rect`: an open
    /// overlay's resolved box, or a promoted node's own (rect-overridden) layout box carried by
    /// its ancestors' scroll, sticky, and enclosing-overlay offsets — where it painted before
    /// promotion, minus ancestor transforms. `None` for any other node.
    pub(crate) fn top_layer_box(&self, id: NodeId, base_rect: LayoutRect) -> Option<LayoutRect> {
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
        let visual = self.layout_scene.visual_rect_of_with_overrides(
            self.store,
            id,
            |_, _| None,
            |n, base| self.frame_hooks.resolve_rect(n, base),
        )?;
        Some(LayoutRect { x: visual.x, y: visual.y, ..base_rect })
    }

    /// Effective clip-path of `id` at border-box size `(width, height)`: a live clip override as
    /// a rounded inset, else the authored `clip-path` (`None` for `display: contents`).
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
        if let Some((r, radius)) = self.frame_hooks.resolve_clip_rect(id) {
            return Some(ClipShape::Inset {
                top: r.y,
                right: width - (r.x + r.width),
                bottom: height - (r.y + r.height),
                left: r.x,
                radius: radius.max(0.0),
            });
        }
        self.layout_scene
            .effective_clip_path_res(self.store, id)
            .and_then(|rid| self.store.resource::<ClipShapeRes>(rid))
            .map(|v| v.to_owned())
    }
}
