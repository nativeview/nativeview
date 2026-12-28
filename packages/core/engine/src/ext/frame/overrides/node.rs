//! Per-node publish-time visual/transform/typography/rect/clip override record
//! ([`NodePublishOverride`]) and C-ABI conversion helpers.

use nativeview_abi::{
    ColorRgba, NodeId, NvLayoutRect, NvPublishOverride, NV_OVERRIDE_ALL_MASK,
    NV_OVERRIDE_CLIP_RECT, NV_OVERRIDE_MIX_BLEND_MODE, NV_OVERRIDE_MIX_BLEND_MODE_MASK,
    NV_OVERRIDE_MIX_BLEND_MODE_SHIFT, NV_OVERRIDE_RECT, NV_TRANSFORM_FLAG_BACKFACE_HIDDEN,
    NV_TRANSFORM_FLAG_PRESERVE_3D,
};
use nativeview_store::ResourceId;
use nativeview_tables::tables::{BackfaceVisibility, BlendMode, TransformStyle};
use nativeview_tables::transform::Transform2D;

use super::{
    OVERRIDE_CLIP_RECT, OVERRIDE_MIX_BLEND_MODE, OVERRIDE_RECT, OVERRIDE_RESOURCES,
    OVERRIDE_RES_FIELDS, OVERRIDE_TEXT_COLOR, OVERRIDE_TOP_LAYER_PROMOTE,
    OVERRIDE_TRANSFORM_ANY_MASK, OVERRIDE_VISUAL_MASK,
};

/// Per-node publish-time override written into published `NvSceneView` table slabs without
/// mutating the canonical authored `NodeStore`.
///
/// Only channels whose bit is set in `mask` override the store's authored words.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct NodePublishOverride {
    /// Target node whose published table words are overridden.
    pub node: NodeId,
    /// Bitmask of active channels (`OVERRIDE_*`).
    pub mask: u32,
    /// Override background color when [`super::OVERRIDE_BACKGROUND`] is set.
    pub background: ColorRgba,
    /// Override border color when [`super::OVERRIDE_BORDER_COLOR`] is set.
    pub border_color: ColorRgba,
    /// Override corner radius in points when [`super::OVERRIDE_BORDER_RADIUS`] is set.
    pub border_radius: f32,
    /// Override opacity (`0.0..=1.0`) when [`super::OVERRIDE_OPACITY`] is set.
    pub opacity: f32,
    /// Override `Visual::mix_blend_mode` when [`OVERRIDE_MIX_BLEND_MODE`] is set.
    pub mix_blend_mode: BlendMode,
    /// Override text color when [`OVERRIDE_TEXT_COLOR`] is set.
    pub text_color: ColorRgba,
    /// Override 2D transform when [`super::OVERRIDE_TRANSFORM`] is set.
    pub transform: Transform2D,
    /// Override absolute viewport-space layout rect when [`OVERRIDE_RECT`] is set.
    pub rect: NvLayoutRect,
    /// Clip rect when [`OVERRIDE_CLIP_RECT`] is set, in the node's own untransformed border-box
    /// space: `(0, 0, width, height)` is the full box, and the clip moves and scales with the
    /// node's transform like CSS `clip-path: inset(...)`.
    pub clip_rect: NvLayoutRect,
    /// Corner radius of [`Self::clip_rect`] in logical pixels when [`OVERRIDE_CLIP_RECT`] is set.
    pub clip_radius: f32,
    /// Published resources replacing the `Visual` resource fields (`OVERRIDE_RES_*` order) when
    /// [`OVERRIDE_RESOURCES`] is set: assigned by the runtime from the frame's resource
    /// overrides (hooks leave them [`ResourceId::NONE`]).
    pub resources: [ResourceId; OVERRIDE_RES_FIELDS],
}

impl NodePublishOverride {
    /// The C-ABI record of this override.
    pub fn to_abi(&self) -> NvPublishOverride {
        NvPublishOverride {
            node_id: self.node,
            mask: self.mask & !OVERRIDE_RESOURCES,
            background: self.background.to_u32(),
            border_color: self.border_color.to_u32(),
            border_radius: self.border_radius,
            opacity: self.opacity,
            text_color: self.text_color.to_u32(),
            translate_x: self.transform.translate_x,
            translate_y: self.transform.translate_y,
            scale_x: self.transform.scale_x,
            scale_y: self.transform.scale_y,
            rotate_deg: self.transform.rotate_deg,
            origin_x: self.transform.origin_x,
            origin_y: self.transform.origin_y,
            rect_x: self.rect.x,
            rect_y: self.rect.y,
            rect_width: self.rect.width,
            rect_height: self.rect.height,
            clip_x: self.clip_rect.x,
            clip_y: self.clip_rect.y,
            clip_width: self.clip_rect.width,
            clip_height: self.clip_rect.height,
            clip_radius: self.clip_radius,
            rotate_x: self.transform.rotate_x,
            rotate_y: self.transform.rotate_y,
            translate_z: self.transform.translate_z,
            perspective: self.transform.perspective,
            perspective_origin_x: self.transform.perspective_origin_x,
            perspective_origin_y: self.transform.perspective_origin_y,
            transform_flags: (if self.transform.transform_style == TransformStyle::Preserve3d {
                NV_TRANSFORM_FLAG_PRESERVE_3D
            } else {
                0
            }) | (if self.transform.backface_visibility == BackfaceVisibility::Hidden {
                NV_TRANSFORM_FLAG_BACKFACE_HIDDEN
            } else {
                0
            }) | ((u32::from(self.mix_blend_mode as u8) << NV_OVERRIDE_MIX_BLEND_MODE_SHIFT)
                & NV_OVERRIDE_MIX_BLEND_MODE_MASK),
            skew_x: self.transform.skew_x,
            skew_y: self.transform.skew_y,
        }
    }

    /// The sanitized override of a C-ABI record: unknown mask bits (and the runtime-owned
    /// [`OVERRIDE_RESOURCES`]) and non-finite rects and clips drop their channel. `None` for a
    /// null node or when no channel remains.
    pub fn from_abi(raw: &NvPublishOverride) -> Option<Self> {
        let mut mask = raw.mask & NV_OVERRIDE_ALL_MASK & !OVERRIDE_RESOURCES;
        let rect_valid = (mask & NV_OVERRIDE_RECT) != 0
            && raw.rect_x.is_finite()
            && raw.rect_y.is_finite()
            && raw.rect_width.is_finite()
            && raw.rect_height.is_finite();
        if (mask & NV_OVERRIDE_RECT) != 0 && !rect_valid {
            mask &= !NV_OVERRIDE_RECT;
        }
        let clip_valid = raw.clip_x.is_finite()
            && raw.clip_y.is_finite()
            && raw.clip_width.is_finite()
            && raw.clip_height.is_finite()
            && raw.clip_radius.is_finite();
        if !clip_valid {
            mask &= !NV_OVERRIDE_CLIP_RECT;
        }
        let clip_on = (mask & NV_OVERRIDE_CLIP_RECT) != 0;
        let raw_blend = (raw.transform_flags & NV_OVERRIDE_MIX_BLEND_MODE_MASK)
            >> NV_OVERRIDE_MIX_BLEND_MODE_SHIFT;
        let mix_blend_mode = match BlendMode::try_from_word(raw_blend) {
            Some(m) => m,
            None => {
                mask &= !NV_OVERRIDE_MIX_BLEND_MODE;
                BlendMode::Normal
            }
        };
        if raw.node_id.is_null() || mask == 0 {
            return None;
        }
        Some(Self {
            node: raw.node_id,
            mask,
            background: ColorRgba::from_u32(raw.background),
            border_color: ColorRgba::from_u32(raw.border_color),
            border_radius: raw.border_radius,
            opacity: raw.opacity,
            mix_blend_mode,
            text_color: ColorRgba::from_u32(raw.text_color),
            transform: Transform2D {
                translate_x: raw.translate_x,
                translate_y: raw.translate_y,
                scale_x: raw.scale_x,
                scale_y: raw.scale_y,
                rotate_deg: raw.rotate_deg,
                origin_x: raw.origin_x,
                origin_y: raw.origin_y,
                rotate_x: raw.rotate_x,
                rotate_y: raw.rotate_y,
                translate_z: raw.translate_z,
                perspective: raw.perspective,
                perspective_origin_x: raw.perspective_origin_x,
                perspective_origin_y: raw.perspective_origin_y,
                transform_style: if (raw.transform_flags & NV_TRANSFORM_FLAG_PRESERVE_3D) != 0 {
                    TransformStyle::Preserve3d
                } else {
                    TransformStyle::Flat
                },
                backface_visibility: if (raw.transform_flags & NV_TRANSFORM_FLAG_BACKFACE_HIDDEN)
                    != 0
                {
                    BackfaceVisibility::Hidden
                } else {
                    BackfaceVisibility::Visible
                },
                skew_x: raw.skew_x,
                skew_y: raw.skew_y,
            },
            rect: NvLayoutRect {
                x: if rect_valid { raw.rect_x } else { 0.0 },
                y: if rect_valid { raw.rect_y } else { 0.0 },
                width: if rect_valid { raw.rect_width.max(0.0) } else { 0.0 },
                height: if rect_valid { raw.rect_height.max(0.0) } else { 0.0 },
            },
            clip_rect: NvLayoutRect {
                x: if clip_on { raw.clip_x } else { 0.0 },
                y: if clip_on { raw.clip_y } else { 0.0 },
                width: if clip_on { raw.clip_width.max(0.0) } else { 0.0 },
                height: if clip_on { raw.clip_height.max(0.0) } else { 0.0 },
            },
            clip_radius: if clip_on { raw.clip_radius.max(0.0) } else { 0.0 },
            resources: [ResourceId::NONE; OVERRIDE_RES_FIELDS],
        })
    }

    /// Creates an empty override targeting `node`.
    #[inline]
    pub const fn new(node: NodeId) -> Self {
        let zero = NvLayoutRect { x: 0.0, y: 0.0, width: 0.0, height: 0.0 };
        Self {
            node,
            mask: 0,
            background: ColorRgba::TRANSPARENT,
            border_color: ColorRgba::TRANSPARENT,
            border_radius: 0.0,
            opacity: 1.0,
            mix_blend_mode: BlendMode::Normal,
            text_color: ColorRgba::BLACK,
            transform: Transform2D::IDENTITY,
            rect: zero,
            clip_rect: zero,
            clip_radius: 0.0,
            resources: [ResourceId::NONE; OVERRIDE_RES_FIELDS],
        }
    }

    /// Returns `true` when `Visual::mix_blend_mode` is overridden.
    #[inline]
    pub const fn has_mix_blend_mode(&self) -> bool {
        (self.mask & OVERRIDE_MIX_BLEND_MODE) != 0
    }

    /// Returns `true` when at least one `Visual` field is overridden.
    #[inline]
    pub const fn has_visual(&self) -> bool {
        (self.mask & OVERRIDE_VISUAL_MASK) != 0
    }

    /// Returns `true` when `Typography::color` is overridden.
    #[inline]
    pub const fn has_text_color(&self) -> bool {
        (self.mask & OVERRIDE_TEXT_COLOR) != 0
    }

    /// Returns `true` when `Transform` (`Transform2D`) or any transform channel is overridden.
    #[inline]
    pub const fn has_transform(&self) -> bool {
        (self.mask & OVERRIDE_TRANSFORM_ANY_MASK) != 0
    }

    /// Returns `true` when the published layout rect `(x, y, width, height)` is overridden.
    #[inline]
    pub const fn has_rect(&self) -> bool {
        (self.mask & OVERRIDE_RECT) != 0
    }

    /// Returns `true` when the node is promoted into the top layer.
    #[inline]
    pub const fn has_top_layer_promote(&self) -> bool {
        (self.mask & OVERRIDE_TOP_LAYER_PROMOTE) != 0
    }

    /// Returns `true` when the node's paint is clipped to [`Self::clip_rect`].
    #[inline]
    pub const fn has_clip_rect(&self) -> bool {
        (self.mask & OVERRIDE_CLIP_RECT) != 0
    }

    /// The active [`OVERRIDE_RECT`] rect, sanitized ([`crate::LayoutRect::sanitized`]): `None`
    /// when the channel is off or any field is non-finite.
    #[inline]
    pub const fn rect_override(&self) -> Option<crate::LayoutRect> {
        if !self.has_rect() {
            return None;
        }
        let r = self.rect;
        crate::LayoutRect { x: r.x, y: r.y, width: r.width, height: r.height }.sanitized()
    }

    /// The active [`OVERRIDE_CLIP_RECT`] clip as `(rect, radius)`, sanitized
    /// ([`crate::LayoutRect::sanitized_clip`]): `None` when the channel is off or any of the five
    /// values is non-finite.
    #[inline]
    pub const fn clip_override(&self) -> Option<(crate::LayoutRect, f32)> {
        if !self.has_clip_rect() {
            return None;
        }
        let r = self.clip_rect;
        crate::LayoutRect { x: r.x, y: r.y, width: r.width, height: r.height }
            .sanitized_clip(self.clip_radius)
    }
}
