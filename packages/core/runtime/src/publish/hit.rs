//! The published frame's live overrides as [`HitOverrides`], so `SurfaceRuntime` hit-testing and
//! pointer resolution land where hosts painted: `nv.motion` transforms and rect glides, promoted
//! top-layer nodes at their published boxes, and clip overrides.

use nativeview_engine::{LayoutRect, ScenePublishOverrides};
use nativeview_layout::HitOverrides;
use nativeview_store::NodeId;
use nativeview_tables::transform::Transform2D;

use super::{PublishOverrideBuffers, TopLayerShadow};
use crate::state::SurfaceState;

/// Borrowed view of one published frame's overrides.
pub(crate) struct PublishHitOverrides<'a> {
    overrides: &'a ScenePublishOverrides,
    buffers: &'a PublishOverrideBuffers,
    top_layer: &'a TopLayerShadow,
}

impl<'a> PublishHitOverrides<'a> {
    /// The published frame's overrides, or `None` when hit-testing can use the plain scene.
    #[inline]
    pub(crate) fn of(
        overrides: &'a ScenePublishOverrides,
        buffers: &'a PublishOverrideBuffers,
        top_layer: &'a TopLayerShadow,
    ) -> Option<Self> {
        (buffers.rects_active()
            || top_layer.is_active()
            || overrides.has_transform_overrides()
            || overrides.has_clip_overrides())
        .then_some(Self { overrides, buffers, top_layer })
    }
}

impl SurfaceState {
    /// [`PublishHitOverrides::of`] this surface's published frame.
    #[inline]
    pub(crate) fn hit_overrides(&self) -> Option<PublishHitOverrides<'_>> {
        PublishHitOverrides::of(&self.publish_overrides, &self.override_buffers, &self.top_layer_shadow)
    }
}

impl HitOverrides for PublishHitOverrides<'_> {
    #[inline]
    fn has_rect_overrides(&self) -> bool {
        self.buffers.rects_active()
    }

    #[inline]
    fn resolve_transform(&self, id: NodeId, base: Option<Transform2D>) -> Option<Transform2D> {
        self.overrides.resolve_transform(id, base)
    }

    #[inline]
    fn resolve_rect(&self, id: NodeId, base: Option<LayoutRect>) -> Option<LayoutRect> {
        self.buffers.resolve_rect(id, base)
    }

    #[inline]
    fn promoted_rect(&self, id: NodeId) -> Option<LayoutRect> {
        self.top_layer.promoted_box(id)
    }

    #[inline]
    fn resolve_clip_rect(&self, id: NodeId) -> Option<(LayoutRect, f32)> {
        self.overrides.resolve_clip_rect(id)
    }

    #[inline]
    fn promoted(&self) -> &[NodeId] {
        self.top_layer.promoted()
    }
}
