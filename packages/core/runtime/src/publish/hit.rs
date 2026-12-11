//! The published frame's live overrides as [`HitOverrides`], so `SurfaceRuntime` hit-testing and
//! pointer resolution land where hosts painted: `nv.motion` transforms and rect glides, promoted
//! top-layer nodes at their published boxes, and clip overrides.

use std::hash::Hasher;

use nativeview_abi::Xxh64Hasher;
use nativeview_engine::{
    LayoutRect, OVERRIDE_CLIP_RECT, OVERRIDE_ROTATE_DEG, OVERRIDE_SCALE_X, OVERRIDE_SCALE_Y,
    OVERRIDE_TRANSFORM, OVERRIDE_TRANSFORM_ANY_MASK, OVERRIDE_TRANSLATE_X, OVERRIDE_TRANSLATE_Y,
    ScenePublishOverrides,
};
use nativeview_layout::{HitOverrideSourceId, HitOverrides};
use nativeview_store::NodeId;
use nativeview_tables::transform::Transform2D;

use super::{PublishOverrideBuffers, TopLayerShadow};
use crate::state::SurfaceState;

/// Computes a fast O(active_overrides) `xxh64` fingerprint of every stacking-relevant override
/// channel (`has_transform` identity/non-identity, active sanitized clip rects, and promoted nodes).
pub(crate) fn stacking_override_fingerprint(
    overrides: &ScenePublishOverrides,
    top_layer: &TopLayerShadow,
) -> u64 {
    let promoted = top_layer.promoted();
    if overrides.entries.is_empty() && promoted.is_empty() {
        return 0;
    }
    let mut h = Xxh64Hasher::new(0x4849_544F_5645_5231);
    for entry in &overrides.entries {
        let relevant = entry.mask & (OVERRIDE_TRANSFORM_ANY_MASK | OVERRIDE_CLIP_RECT);
        if relevant == 0 {
            continue;
        }
        let tf_tag: u32 = if (entry.mask & OVERRIDE_TRANSFORM) != 0 {
            if entry.transform.is_identity() { 1 } else { 2 }
        } else if (entry.mask & OVERRIDE_TRANSFORM_ANY_MASK) != 0 {
            let mut bits = 4u32;
            if (entry.mask & OVERRIDE_TRANSLATE_X) != 0 && entry.transform.translate_x != 0.0 {
                bits |= 1 << 3;
            }
            if (entry.mask & OVERRIDE_TRANSLATE_Y) != 0 && entry.transform.translate_y != 0.0 {
                bits |= 1 << 4;
            }
            if (entry.mask & OVERRIDE_SCALE_X) != 0 && entry.transform.scale_x != 1.0 {
                bits |= 1 << 5;
            }
            if (entry.mask & OVERRIDE_SCALE_Y) != 0 && entry.transform.scale_y != 1.0 {
                bits |= 1 << 6;
            }
            if (entry.mask & OVERRIDE_ROTATE_DEG) != 0 && entry.transform.rotate_deg != 0.0 {
                bits |= 1 << 7;
            }
            bits | ((entry.mask & OVERRIDE_TRANSFORM_ANY_MASK) << 8)
        } else {
            0
        };
        let has_clip: u32 = if (entry.mask & OVERRIDE_CLIP_RECT) != 0 {
            let r = LayoutRect {
                x: entry.clip_rect.x,
                y: entry.clip_rect.y,
                width: entry.clip_rect.width,
                height: entry.clip_rect.height,
            };
            u32::from(r.sanitized_clip(entry.clip_radius).is_some())
        } else {
            0
        };
        if tf_tag != 0 || has_clip != 0 {
            h.write_u32(entry.node.raw());
            h.write_u32(tf_tag | (has_clip << 31));
        }
    }
    h.write_u32(0xFFFF_FFFF);
    h.write_u32(promoted.len() as u32);
    for &id in promoted {
        h.write_u32(id.raw());
    }
    h.finish()
}

/// Borrowed view of one published frame's overrides.
pub(crate) struct PublishHitOverrides<'a> {
    overrides: &'a ScenePublishOverrides,
    buffers: &'a PublishOverrideBuffers,
    top_layer: &'a TopLayerShadow,
    source_id: HitOverrideSourceId,
    epoch: u64,
}

impl<'a> PublishHitOverrides<'a> {
    /// The published frame's overrides, or `None` when hit-testing can use the plain scene.
    #[inline]
    pub(crate) fn of(
        overrides: &'a ScenePublishOverrides,
        buffers: &'a PublishOverrideBuffers,
        top_layer: &'a TopLayerShadow,
        source_id: HitOverrideSourceId,
        epoch: u64,
    ) -> Option<Self> {
        (buffers.rects_active()
            || top_layer.is_active()
            || overrides.has_transform_overrides()
            || overrides.has_clip_overrides())
        .then_some(Self { overrides, buffers, top_layer, source_id, epoch })
    }
}

impl SurfaceState {
    /// [`PublishHitOverrides::of`] this surface's published frame.
    #[inline]
    pub(crate) fn hit_overrides(&self) -> Option<PublishHitOverrides<'_>> {
        PublishHitOverrides::of(
            &self.publish_overrides,
            &self.override_buffers,
            &self.top_layer_shadow,
            self.hit_overrides_source_id,
            self.hit_overrides_epoch,
        )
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

    #[inline]
    fn overrides_epoch(&self) -> Option<(HitOverrideSourceId, u64)> {
        Some((self.source_id, self.epoch))
    }
}
