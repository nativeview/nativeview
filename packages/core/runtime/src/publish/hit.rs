//! The published frame's live overrides as [`HitOverrides`], so `SurfaceRuntime` hit-testing and
//! pointer resolution land where hosts painted: `nv.motion` transforms and rect glides, promoted
//! top-layer nodes at their published boxes, and clip overrides.

use std::hash::Hasher;

use nativeview_abi::Xxh64Hasher;
use nativeview_engine::{
    LayoutRect, OVERRIDE_CLIP_RECT, OVERRIDE_MIX_BLEND_MODE, OVERRIDE_PERSPECTIVE,
    OVERRIDE_RESOURCES, OVERRIDE_RES_MASK_IMAGE, OVERRIDE_ROTATE_DEG, OVERRIDE_ROTATE_X,
    OVERRIDE_ROTATE_Y, OVERRIDE_SCALE_X, OVERRIDE_SCALE_Y, OVERRIDE_SKEW_X, OVERRIDE_SKEW_Y,
    OVERRIDE_TRANSFORM, OVERRIDE_TRANSFORM_ANY_MASK, OVERRIDE_TRANSLATE_X, OVERRIDE_TRANSLATE_Y,
    OVERRIDE_TRANSLATE_Z, ScenePublishOverrides,
};
use nativeview_layout::{HitOverrideSourceId, HitOverrides};
use nativeview_store::NodeId;
use nativeview_tables::tables::BlendMode;
use nativeview_tables::transform::Transform2D;

use super::{PublishOverrideBuffers, TopLayerShadow};
use crate::state::SurfaceState;

/// Maps per-channel `OVERRIDE_*` transform bits to the bit layout of
/// [`Transform2D::non_identity_channel_mask`].
#[inline]
const fn transform_channel_mask(override_mask: u32) -> u16 {
    let mut m = 0u16;
    if (override_mask & OVERRIDE_TRANSLATE_X) != 0 {
        m |= 1 << 0;
    }
    if (override_mask & OVERRIDE_TRANSLATE_Y) != 0 {
        m |= 1 << 1;
    }
    if (override_mask & OVERRIDE_SCALE_X) != 0 {
        m |= 1 << 2;
    }
    if (override_mask & OVERRIDE_SCALE_Y) != 0 {
        m |= 1 << 3;
    }
    if (override_mask & OVERRIDE_ROTATE_DEG) != 0 {
        m |= 1 << 4;
    }
    if (override_mask & OVERRIDE_ROTATE_X) != 0 {
        m |= 1 << 5;
    }
    if (override_mask & OVERRIDE_ROTATE_Y) != 0 {
        m |= 1 << 6;
    }
    if (override_mask & OVERRIDE_TRANSLATE_Z) != 0 {
        m |= 1 << 7;
    }
    if (override_mask & OVERRIDE_PERSPECTIVE) != 0 {
        m |= 1 << 8;
    }
    if (override_mask & OVERRIDE_SKEW_X) != 0 {
        m |= 1 << 11;
    }
    if (override_mask & OVERRIDE_SKEW_Y) != 0 {
        m |= 1 << 12;
    }
    m
}

/// Computes a fast O(active_overrides) `xxh64` fingerprint of every stacking-relevant override
/// channel (`has_transform` per-channel identity/non-identity, active sanitized clip rects, and
/// promoted nodes). Returns `0` when no stacking-relevant entries or promoted nodes are active
/// (including paint-only override frames).
pub(crate) fn stacking_override_fingerprint(
    overrides: &ScenePublishOverrides,
    top_layer: &TopLayerShadow,
) -> u64 {
    let promoted = top_layer.promoted();
    if overrides.entries.is_empty() && overrides.resources.is_empty() && promoted.is_empty() {
        return 0;
    }
    let mut h = Xxh64Hasher::new(0x4849_544F_5645_5231);
    let mut any_relevant = false;
    for entry in &overrides.entries {
        let relevant = entry.mask
            & (OVERRIDE_TRANSFORM_ANY_MASK
                | OVERRIDE_CLIP_RECT
                | OVERRIDE_MIX_BLEND_MODE
                | OVERRIDE_RESOURCES);
        if relevant == 0 {
            continue;
        }
        let tf_tag: u32 = if (entry.mask & OVERRIDE_TRANSFORM) != 0 {
            // Hash the full 5-bit per-channel non-identity mask so multi-entry cancellation
            // (e.g. `OVERRIDE_TRANSFORM(tx=10, ty=0) + OVERRIDE_TRANSLATE_X(0)` vs
            // `OVERRIDE_TRANSFORM(tx=10, ty=5) + OVERRIDE_TRANSLATE_X(0)`) always flips the hash.
            1u32 | (u32::from(entry.transform.non_identity_channel_mask()) << 2)
        } else if (entry.mask & OVERRIDE_TRANSFORM_ANY_MASK) != 0 {
            let chan_mask = transform_channel_mask(entry.mask);
            let non_id = entry.transform.non_identity_channel_mask() & chan_mask;
            2u32 | (u32::from(non_id) << 2) | (u32::from(chan_mask) << 15)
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
        let has_blend_sc: u32 = if (entry.mask & OVERRIDE_MIX_BLEND_MODE) != 0 {
            if entry.mix_blend_mode != BlendMode::Normal { 2 } else { 1 }
        } else {
            0
        };
        let has_mask_sc: u32 = u32::from(
            (entry.mask & OVERRIDE_RESOURCES) != 0
                && !entry.resources[OVERRIDE_RES_MASK_IMAGE as usize].is_none(),
        );
        if tf_tag != 0 || has_clip != 0 || has_blend_sc != 0 || has_mask_sc != 0 {
            any_relevant = true;
            h.write_u32(entry.node.raw());
            h.write_u32(tf_tag | (has_clip << 31) | (has_blend_sc << 29) | (has_mask_sc << 28));
        }
    }
    for rec in &overrides.resources {
        if rec.field == OVERRIDE_RES_MASK_IMAGE {
            any_relevant = true;
            h.write_u32(rec.node.raw());
            h.write_u32(0x4D41_534B);
        }
    }
    if !any_relevant && promoted.is_empty() {
        return 0;
    }
    h.write_u32(0xFFFF_FFFF);
    h.write_u32(promoted.len() as u32);
    for &id in promoted {
        h.write_u32(id.raw());
    }
    let fp = h.finish();
    if fp == 0 { 1 } else { fp }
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
            || overrides.has_clip_overrides()
            || overrides.has_blend_or_mask_overrides())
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
    fn resolve_mix_blend_mode(&self, id: NodeId, base: BlendMode) -> BlendMode {
        self.overrides.resolve_mix_blend_mode(id, base)
    }

    #[inline]
    fn has_mask_image_override(&self, id: NodeId) -> bool {
        self.overrides.has_mask_image_override(id)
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

#[cfg(test)]
mod tests {
    use nativeview_abi::ColorRgba;
    use nativeview_engine::{NodePublishOverride, OVERRIDE_BACKGROUND};

    use super::*;

    fn empty_top_layer() -> TopLayerShadow {
        TopLayerShadow::default()
    }

    #[test]
    fn fingerprint_eps_and_nan_per_channel_transitions_flip() {
        let node = NodeId::ROOT;
        let tl = empty_top_layer();

        let make_tx = |tx: f32| {
            let mut ov = ScenePublishOverrides::default();
            let mut e = NodePublishOverride::new(node);
            e.mask = OVERRIDE_TRANSLATE_X;
            e.transform.translate_x = tx;
            ov.entries.push(e);
            stacking_override_fingerprint(&ov, &tl)
        };

        let fp_zero = make_tx(0.0);
        let fp_eps = make_tx(1e-6);
        let fp_nan = make_tx(f32::NAN);
        let fp_ten = make_tx(10.0);
        let fp_hundred = make_tx(100.0);

        assert_ne!(fp_eps, 0);
        assert_eq!(fp_eps, fp_zero, "1e-6 is within EPS and must match 0.0");
        assert_eq!(fp_nan, fp_zero, "NaN sanitizes to 0.0 and must match 0.0");
        assert_ne!(fp_eps, fp_hundred, "1e-6 -> 100.0 must flip fingerprint");
        assert_ne!(fp_nan, fp_hundred, "NaN -> 100.0 must flip fingerprint");
        assert_eq!(
            fp_ten, fp_hundred,
            "steady-state non-identity motion (10.0 -> 100.0) must keep fingerprint stable"
        );
    }

    #[test]
    fn fingerprint_multi_entry_transform_cancellation_flips() {
        let node = NodeId::ROOT;
        let tl = empty_top_layer();

        let make_pair = |ty: f32| {
            let mut ov = ScenePublishOverrides::default();
            let mut full = NodePublishOverride::new(node);
            full.mask = OVERRIDE_TRANSFORM;
            full.transform = Transform2D::translate(10.0, ty);
            ov.entries.push(full);

            let mut cancel_x = NodePublishOverride::new(node);
            cancel_x.mask = OVERRIDE_TRANSLATE_X;
            cancel_x.transform.translate_x = 0.0;
            ov.entries.push(cancel_x);

            stacking_override_fingerprint(&ov, &tl)
        };

        let fp_cancelled_identity = make_pair(0.0);
        let fp_non_identity_ty = make_pair(5.0);
        assert_ne!(
            fp_cancelled_identity, fp_non_identity_ty,
            "OVERRIDE_TRANSFORM(tx=10, ty=0) + OVERRIDE_TRANSLATE_X(0) vs ty=5 must flip fingerprint"
        );
    }

    #[test]
    fn fingerprint_paint_only_entries_return_zero() {
        let tl = empty_top_layer();
        let empty = ScenePublishOverrides::default();
        assert_eq!(stacking_override_fingerprint(&empty, &tl), 0);

        let mut paint_only = ScenePublishOverrides::default();
        let mut e = NodePublishOverride::new(NodeId::ROOT);
        e.mask = OVERRIDE_BACKGROUND;
        e.background = ColorRgba::rgb(255, 0, 0);
        paint_only.entries.push(e);

        assert_eq!(
            stacking_override_fingerprint(&paint_only, &tl),
            0,
            "paint-only overrides with no promotions must return 0 (no spurious epoch bump)"
        );
    }

    #[test]
    fn publish_hit_overrides_activate_and_forward_blend_and_mask() {
        let node = NodeId::ROOT;
        let tl = empty_top_layer();
        let buffers = PublishOverrideBuffers::default();
        let src = HitOverrideSourceId::next();

        // Blend override activates PublishHitOverrides and forwards resolve_mix_blend_mode.
        let mut blend_ov = ScenePublishOverrides::default();
        let mut e = NodePublishOverride::new(node);
        e.mask = OVERRIDE_MIX_BLEND_MODE;
        e.mix_blend_mode = BlendMode::Multiply;
        blend_ov.entries.push(e);
        assert_ne!(stacking_override_fingerprint(&blend_ov, &tl), 0);
        let hit = PublishHitOverrides::of(&blend_ov, &buffers, &tl, src, 1)
            .expect("blend override must activate PublishHitOverrides");
        assert_eq!(hit.resolve_mix_blend_mode(node, BlendMode::Normal), BlendMode::Multiply);
        assert!(!hit.has_mask_image_override(node));

        // Mask image resource override activates PublishHitOverrides and forwards has_mask_image_override.
        let mut mask_ov = ScenePublishOverrides::default();
        mask_ov.push_resource_words(node, OVERRIDE_RES_MASK_IMAGE, 1, &[1, 0, 2]);
        assert_ne!(stacking_override_fingerprint(&mask_ov, &tl), 0);
        let hit_mask = PublishHitOverrides::of(&mask_ov, &buffers, &tl, src, 2)
            .expect("mask override must activate PublishHitOverrides");
        assert!(hit_mask.has_mask_image_override(node));
        assert_eq!(hit_mask.resolve_mix_blend_mode(node, BlendMode::Normal), BlendMode::Normal);
    }
}
