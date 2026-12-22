//! Zero-allocation publish-time visual/transform/typography override records passed from
//! [`super::FrameTickHook`]s to `SurfaceRuntime::publish_scene` without mutating `NodeStore`.

use nativeview_abi::{
    NvAnimKeyframe, NvCompositorAnimation, NvPublishOverride,
    ColorRgba, NodeId, NvLayoutRect, NV_OVERRIDE_BACKGROUND, NV_OVERRIDE_BORDER_COLOR,
    NV_OVERRIDE_BORDER_RADIUS, NV_OVERRIDE_CLIP_RECT, NV_OVERRIDE_MIX_BLEND_MODE,
    NV_OVERRIDE_MIX_BLEND_MODE_MASK, NV_OVERRIDE_MIX_BLEND_MODE_SHIFT, NV_OVERRIDE_OPACITY,
    NV_OVERRIDE_PERSPECTIVE, NV_OVERRIDE_RECT, NV_OVERRIDE_RESOURCES, NV_OVERRIDE_RES_FIELDS,
    NV_OVERRIDE_ROTATE_DEG, ResourceOverrideRecord,
    NV_OVERRIDE_ROTATE_X, NV_OVERRIDE_ROTATE_Y, NV_OVERRIDE_TOP_LAYER_PROMOTE,
    NV_OVERRIDE_SCALE_X, NV_OVERRIDE_SCALE_Y, NV_OVERRIDE_SKEW_X, NV_OVERRIDE_SKEW_Y,
    NV_OVERRIDE_TEXT_COLOR, NV_OVERRIDE_TRANSFORM,
    NV_OVERRIDE_TRANSFORM_ANY_MASK, NV_OVERRIDE_TRANSFORM_CHANNELS_MASK, NV_OVERRIDE_TRANSLATE_X,
    NV_OVERRIDE_TRANSLATE_Y, NV_OVERRIDE_TRANSLATE_Z, NV_OVERRIDE_VISUAL_MASK, NV_OVERRIDE_ALL_MASK,
    NV_TRANSFORM_FLAG_BACKFACE_HIDDEN, NV_TRANSFORM_FLAG_PRESERVE_3D,
};
use nativeview_store::ResourceId;
use nativeview_tables::tables::{BackfaceVisibility, BlendMode, TransformStyle};
use nativeview_tables::transform::Transform2D;

/// Override `Visual::background`.
pub const OVERRIDE_BACKGROUND: u32 = NV_OVERRIDE_BACKGROUND;
/// Override `Visual::border_color`.
pub const OVERRIDE_BORDER_COLOR: u32 = NV_OVERRIDE_BORDER_COLOR;
/// Override `Visual::border_radius`.
pub const OVERRIDE_BORDER_RADIUS: u32 = NV_OVERRIDE_BORDER_RADIUS;
/// Override `Visual::opacity`.
pub const OVERRIDE_OPACITY: u32 = NV_OVERRIDE_OPACITY;
/// Override `Typography::color`.
pub const OVERRIDE_TEXT_COLOR: u32 = NV_OVERRIDE_TEXT_COLOR;
/// Override all 7 `Transform` (`Transform2D`) channels.
pub const OVERRIDE_TRANSFORM: u32 = NV_OVERRIDE_TRANSFORM;
/// Override published layout rect `(x, y, width, height)` in `NvSceneView::rects`.
pub const OVERRIDE_RECT: u32 = NV_OVERRIDE_RECT;
/// Override only `Transform::translate_x`.
pub const OVERRIDE_TRANSLATE_X: u32 = NV_OVERRIDE_TRANSLATE_X;
/// Override only `Transform::translate_y`.
pub const OVERRIDE_TRANSLATE_Y: u32 = NV_OVERRIDE_TRANSLATE_Y;
/// Override only `Transform::scale_x`.
pub const OVERRIDE_SCALE_X: u32 = NV_OVERRIDE_SCALE_X;
/// Override only `Transform::scale_y`.
pub const OVERRIDE_SCALE_Y: u32 = NV_OVERRIDE_SCALE_Y;
/// Override only `Transform::rotate_deg`.
pub const OVERRIDE_ROTATE_DEG: u32 = NV_OVERRIDE_ROTATE_DEG;
/// Override only `Transform::rotate_x`.
pub const OVERRIDE_ROTATE_X: u32 = NV_OVERRIDE_ROTATE_X;
/// Override only `Transform::rotate_y`.
pub const OVERRIDE_ROTATE_Y: u32 = NV_OVERRIDE_ROTATE_Y;
/// Override only `Transform::translate_z`.
pub const OVERRIDE_TRANSLATE_Z: u32 = NV_OVERRIDE_TRANSLATE_Z;
/// Override only `Transform::perspective`.
pub const OVERRIDE_PERSPECTIVE: u32 = NV_OVERRIDE_PERSPECTIVE;
/// Override only `Transform::skew_x`.
pub const OVERRIDE_SKEW_X: u32 = NV_OVERRIDE_SKEW_X;
/// Override only `Transform::skew_y`.
pub const OVERRIDE_SKEW_Y: u32 = NV_OVERRIDE_SKEW_Y;
/// Override `Visual::mix_blend_mode`.
pub const OVERRIDE_MIX_BLEND_MODE: u32 = NV_OVERRIDE_MIX_BLEND_MODE;
/// Paint the node as an extra top-layer root, escaping ancestor clips and stacking contexts without
/// reparenting it or running layout (`NV_OVERRIDE_TOP_LAYER_PROMOTE`).
pub const OVERRIDE_TOP_LAYER_PROMOTE: u32 = NV_OVERRIDE_TOP_LAYER_PROMOTE;
/// Clip the node and its subtree to [`NodePublishOverride::clip_rect`] rounded by
/// [`NodePublishOverride::clip_radius`] (`NV_OVERRIDE_CLIP_RECT`).
pub const OVERRIDE_CLIP_RECT: u32 = NV_OVERRIDE_CLIP_RECT;
/// Some `Visual` resource fields come from [`ScenePublishOverrides::resources`] records (an
/// in-flight corner-shape or filter transition); set by the runtime, which also fills
/// [`NodePublishOverride::resources`].
pub const OVERRIDE_RESOURCES: u32 = NV_OVERRIDE_RESOURCES;
/// Resource override field: `Visual::border_shape`.
pub const OVERRIDE_RES_BORDER_SHAPE: u32 = nativeview_abi::NV_OVERRIDE_RES_BORDER_SHAPE;
/// Resource override field: `Visual::filter`.
pub const OVERRIDE_RES_FILTER: u32 = nativeview_abi::NV_OVERRIDE_RES_FILTER;
/// Resource override field: `Visual::backdrop_filter`.
pub const OVERRIDE_RES_BACKDROP_FILTER: u32 = nativeview_abi::NV_OVERRIDE_RES_BACKDROP_FILTER;
/// Resource override field: `Visual::box_borders`.
pub const OVERRIDE_RES_BOX_BORDERS: u32 = nativeview_abi::NV_OVERRIDE_RES_BOX_BORDERS;
/// Resource override field: `Visual::mask_image`.
pub const OVERRIDE_RES_MASK_IMAGE: u32 = nativeview_abi::NV_OVERRIDE_RES_MASK_IMAGE;
/// Number of resource override fields.
pub const OVERRIDE_RES_FIELDS: usize = NV_OVERRIDE_RES_FIELDS as usize;
/// Bitmask of every `Visual` table override channel.
pub const OVERRIDE_VISUAL_MASK: u32 = NV_OVERRIDE_VISUAL_MASK;
/// Bitmask of fine-grained per-channel `Transform` overrides.
pub const OVERRIDE_TRANSFORM_CHANNELS_MASK: u32 = NV_OVERRIDE_TRANSFORM_CHANNELS_MASK;
/// Bitmask matching either full [`OVERRIDE_TRANSFORM`] or any per-channel transform bit.
pub const OVERRIDE_TRANSFORM_ANY_MASK: u32 = NV_OVERRIDE_TRANSFORM_ANY_MASK;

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
    /// Override background color when [`OVERRIDE_BACKGROUND`] is set.
    pub background: ColorRgba,
    /// Override border color when [`OVERRIDE_BORDER_COLOR`] is set.
    pub border_color: ColorRgba,
    /// Override corner radius in points when [`OVERRIDE_BORDER_RADIUS`] is set.
    pub border_radius: f32,
    /// Override opacity (`0.0..=1.0`) when [`OVERRIDE_OPACITY`] is set.
    pub opacity: f32,
    /// Override `Visual::mix_blend_mode` when [`OVERRIDE_MIX_BLEND_MODE`] is set.
    pub mix_blend_mode: BlendMode,
    /// Override text color when [`OVERRIDE_TEXT_COLOR`] is set.
    pub text_color: ColorRgba,
    /// Override 2D transform when [`OVERRIDE_TRANSFORM`] is set.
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
        let mix_blend_mode = match BlendMode::try_from_u8(raw_blend as u8) {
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
                backface_visibility: if (raw.transform_flags & NV_TRANSFORM_FLAG_BACKFACE_HIDDEN) != 0 {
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

/// Reusable grow-only buffer populated by [`super::FrameTickHook::collect_publish_overrides`]
/// immediately before `SurfaceRuntime` publishes `NvSceneView`.
#[derive(Debug, Default)]
pub struct ScenePublishOverrides {
    /// Active per-node overrides patched into published `Visual` / `Transform` / `Typography`
    /// slabs or `NvSceneView::rects` on this frame.
    pub entries: Vec<NodePublishOverride>,
    /// Nodes whose `Visual` override settled or cancelled since the previous publish, so hosts
    /// receive one final dirty notification restoring the store's authored `Visual` row.
    pub settled_visual: Vec<NodeId>,
    /// Nodes whose `Transform` override settled or cancelled since the previous publish (emitted
    /// as `detached_owners` if the node no longer carries a `Transform` row in `NodeStore`).
    pub settled_transform: Vec<NodeId>,
    /// Nodes whose `Typography::color` override settled or cancelled since the previous publish
    /// (emitted as `detached_owners` if the node no longer carries a `Typography` row in
    /// `NodeStore`).
    pub settled_typography: Vec<NodeId>,
    /// Nodes whose published layout rect override settled or cancelled since the previous publish,
    /// so hosts receive one final geometry-moved notification restoring canonical layout rects.
    pub settled_rect: Vec<NodeId>,
    /// Active compositor-offloaded animation tracks published on `NvSceneView::compositor_animations`.
    pub compositor_animations: Vec<NvCompositorAnimation>,
    /// Flat keyframe stops indexed by `compositor_animations` and published on `NvSceneView::anim_keyframes`.
    pub anim_keyframes: Vec<NvAnimKeyframe>,
    /// Resource-valued overrides (`Visual::border_shape`, `filter`, `backdrop_filter`) indexing
    /// [`Self::resource_words`]; the runtime publishes each as a resource.
    pub resources: Vec<ResourceOverrideRecord>,
    /// Payload words of [`Self::resources`].
    pub resource_words: Vec<u32>,
}

impl ScenePublishOverrides {
    /// Clears all lists while retaining allocated capacity for zero-alloc steady-state publishes.
    #[inline]
    pub fn clear(&mut self) {
        self.entries.clear();
        self.settled_visual.clear();
        self.settled_transform.clear();
        self.settled_typography.clear();
        self.settled_rect.clear();
        self.compositor_animations.clear();
        self.anim_keyframes.clear();
        self.resources.clear();
        self.resource_words.clear();
    }

    /// Appends a resource override replacing `node`'s `Visual` resource field `field`
    /// (`OVERRIDE_RES_*`) with the `R` payload `write` encodes. Zero allocations once the
    /// arena has grown.
    pub fn push_resource<R: nativeview_store::FlatResource>(&mut self, node: NodeId, field: u32, write: impl FnOnce(&mut Vec<u32>)) {
        let start = self.resource_words.len();
        write(&mut self.resource_words);
        let len = self.resource_words.len() - start;
        if len == 0 {
            return;
        }
        self.resources.push(ResourceOverrideRecord { node, field, kind: R::KIND.0, start: start as u32, len: len as u32 });
    }

    /// Appends a resource override whose payload words are already encoded.
    pub fn push_resource_words(&mut self, node: NodeId, field: u32, kind: u64, words: &[u32]) {
        if words.is_empty() {
            return;
        }
        let start = self.resource_words.len() as u32;
        self.resource_words.extend_from_slice(words);
        self.resources.push(ResourceOverrideRecord { node, field, kind, start, len: words.len() as u32 });
    }

    /// Payload words of `rec` (empty when out of range).
    #[inline]
    pub fn resource_payload(&self, rec: &ResourceOverrideRecord) -> &[u32] {
        let start = rec.start as usize;
        self.resource_words.get(start..start + rec.len as usize).unwrap_or(&[])
    }

    /// The borrowed record/word view for the guest codec.
    #[inline]
    pub fn resource_slice(&self) -> nativeview_abi::ResourceOverrideSlice<'_> {
        nativeview_abi::ResourceOverrideSlice { records: &self.resources, words: &self.resource_words }
    }

    /// Returns `true` when neither active overrides nor settled-dirty notifications nor
    /// compositor-offloaded animations are queued.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
            && self.settled_visual.is_empty()
            && self.settled_transform.is_empty()
            && self.settled_typography.is_empty()
            && self.settled_rect.is_empty()
            && self.compositor_animations.is_empty()
            && self.resources.is_empty()
    }

    /// Appends one compositor-offloaded animation track and its keyframe stops (adjusting
    /// `keyframe_offset` and `keyframe_count` to match the appended slice in `anim_keyframes`).
    #[inline]
    pub fn push_compositor_animation(
        &mut self,
        mut anim: NvCompositorAnimation,
        keyframes: &[NvAnimKeyframe],
    ) {
        let offset = self.anim_keyframes.len() as u32;
        self.anim_keyframes.extend_from_slice(keyframes);
        anim.keyframe_offset = if keyframes.is_empty() { 0 } else { offset };
        anim.keyframe_count = keyframes.len() as u32;
        self.compositor_animations.push(anim);
    }

    /// Returns `true` when at least one active publish-time override carries a `Transform` channel.
    #[inline]
    pub fn has_transform_overrides(&self) -> bool {
        self.entries.iter().any(NodePublishOverride::has_transform)
    }

    /// Returns `true` when at least one active publish-time override carries a `Rect` channel
    /// (`NV_OVERRIDE_RECT`).
    #[inline]
    pub fn has_rect_overrides(&self) -> bool {
        self.entries.iter().any(NodePublishOverride::has_rect)
    }

    /// Returns `true` when at least one active override promotes a node into the top layer.
    #[inline]
    pub fn has_top_layer_promotions(&self) -> bool {
        self.entries.iter().any(NodePublishOverride::has_top_layer_promote)
    }

    /// Returns `true` when at least one active override clips a node (`OVERRIDE_CLIP_RECT`).
    #[inline]
    pub fn has_clip_overrides(&self) -> bool {
        self.entries.iter().any(NodePublishOverride::has_clip_rect)
    }

    /// Returns `true` when at least one active override sets `mix_blend_mode` or `mask_image`.
    #[inline]
    pub fn has_blend_or_mask_overrides(&self) -> bool {
        self.resources.iter().any(|r| r.field == OVERRIDE_RES_MASK_IMAGE)
            || self.entries.iter().any(|e| {
                e.has_mix_blend_mode()
                    || ((e.mask & OVERRIDE_RESOURCES) != 0
                        && !e.resources[OVERRIDE_RES_MASK_IMAGE as usize].is_none())
            })
    }

    /// Resolves `id`'s effective `BlendMode`, defaulting to `base` when no blend override applies.
    #[inline]
    pub fn resolve_mix_blend_mode(&self, id: NodeId, base: BlendMode) -> BlendMode {
        self.entries
            .iter()
            .rev()
            .find(|e| e.node == id && e.has_mix_blend_mode())
            .map_or(base, |e| e.mix_blend_mode)
    }

    /// Returns `true` when an active override supplies a non-empty `mask_image` resource for `id`.
    #[inline]
    pub fn has_mask_image_override(&self, id: NodeId) -> bool {
        self.resources.iter().any(|r| r.node == id && r.field == OVERRIDE_RES_MASK_IMAGE)
            || self.entries.iter().any(|e| {
                e.node == id
                    && (e.mask & OVERRIDE_RESOURCES) != 0
                    && !e.resources[OVERRIDE_RES_MASK_IMAGE as usize].is_none()
            })
    }

    /// Returns `true` when any active override promotes `id` into the top layer. Zero allocations.
    #[inline]
    pub fn resolve_top_layer_promoted(&self, id: NodeId) -> bool {
        self.entries
            .iter()
            .any(|e| e.node == id && e.has_top_layer_promote())
    }

    /// Resolves `id`'s active clip override as `(border-box-space rect, corner radius)`: the last
    /// valid ([`NodePublishOverride::clip_override`]) entry across hooks wins; non-finite entries
    /// are skipped. Zero allocations; O(1) when empty.
    #[inline]
    pub fn resolve_clip_rect(&self, id: NodeId) -> Option<(crate::LayoutRect, f32)> {
        self.entries
            .iter()
            .rev()
            .filter(|e| e.node == id)
            .find_map(NodePublishOverride::clip_override)
    }

    /// Resolves `id`'s effective `Transform2D` layering active publish-time motion overrides
    /// (last-writer-wins across hooks) on top of `base`. Zero allocations; O(1) when empty.
    #[inline]
    pub fn resolve_transform(&self, id: NodeId, base: Option<Transform2D>) -> Option<Transform2D> {
        if self.entries.is_empty() {
            return base;
        }
        let mut out = base;
        for entry in &self.entries {
            if entry.node == id && entry.has_transform() {
                if (entry.mask & OVERRIDE_TRANSFORM) != 0 {
                    out = Some(entry.transform);
                } else {
                    let mut tf = out.unwrap_or(Transform2D::IDENTITY);
                    if (entry.mask & OVERRIDE_TRANSLATE_X) != 0 { tf.translate_x = entry.transform.translate_x; }
                    if (entry.mask & OVERRIDE_TRANSLATE_Y) != 0 { tf.translate_y = entry.transform.translate_y; }
                    if (entry.mask & OVERRIDE_SCALE_X) != 0 { tf.scale_x = entry.transform.scale_x; }
                    if (entry.mask & OVERRIDE_SCALE_Y) != 0 { tf.scale_y = entry.transform.scale_y; }
                    if (entry.mask & OVERRIDE_ROTATE_DEG) != 0 { tf.rotate_deg = entry.transform.rotate_deg; }
                    if (entry.mask & OVERRIDE_ROTATE_X) != 0 { tf.rotate_x = entry.transform.rotate_x; }
                    if (entry.mask & OVERRIDE_ROTATE_Y) != 0 { tf.rotate_y = entry.transform.rotate_y; }
                    if (entry.mask & OVERRIDE_TRANSLATE_Z) != 0 { tf.translate_z = entry.transform.translate_z; }
                    if (entry.mask & OVERRIDE_PERSPECTIVE) != 0 { tf.perspective = entry.transform.perspective; }
                    if (entry.mask & OVERRIDE_SKEW_X) != 0 { tf.skew_x = entry.transform.skew_x; }
                    if (entry.mask & OVERRIDE_SKEW_Y) != 0 { tf.skew_y = entry.transform.skew_y; }
                    out = Some(tf);
                }
            }
        }
        out
    }

    /// Resolves `id`'s active publish-time layout rect override (`NV_OVERRIDE_RECT`): the last
    /// valid ([`NodePublishOverride::rect_override`]) entry across hooks wins over `base`;
    /// non-finite entries are skipped. `base == None` yields `id`'s own override only. Zero
    /// allocations; O(1) when empty.
    #[inline]
    pub fn resolve_rect(
        &self,
        id: NodeId,
        base: Option<crate::LayoutRect>,
    ) -> Option<crate::LayoutRect> {
        self.entries
            .iter()
            .rev()
            .filter(|e| e.node == id)
            .find_map(NodePublishOverride::rect_override)
            .or(base)
    }
}

impl super::FrameTickRegistry {
    /// Returns `true` when any live hook holds active publish-time overrides or settled-dirty
    /// notifications (O(1) single-branch fast path when empty).
    #[inline]
    pub fn has_publish_overrides(&self) -> bool {
        if self.order.is_empty() {
            return false;
        }
        for &slot in &self.order {
            if let Some(entry) = self.slots[slot].as_ref()
                && entry.hook.has_publish_overrides()
            {
                return true;
            }
        }
        false
    }

    /// Consumes and returns whether any live hook dirtied its publish-time overrides.
    #[inline]
    pub fn take_publish_dirty(&mut self) -> bool {
        if self.order.is_empty() {
            return false;
        }
        let mut dirty = false;
        for i in 0..self.order.len() {
            let slot = self.order[i];
            if let Some(entry) = self.slots[slot].as_mut() {
                dirty |= entry.hook.take_publish_dirty();
            }
        }
        dirty
    }

    /// Clears `out` and collects active publish-time overrides and newly settled node
    /// notifications from every live hook in priority order (zero allocations once warm).
    #[inline]
    pub fn collect_publish_overrides(&mut self, out: &mut ScenePublishOverrides) {
        out.clear();
        if self.order.is_empty() {
            return;
        }
        for i in 0..self.order.len() {
            let slot = self.order[i];
            if let Some(entry) = self.slots[slot].as_mut()
                && entry.hook.has_publish_overrides()
            {
                entry.hook.collect_publish_overrides(out);
            }
        }
    }

    /// Notifies every live hook that the hosting surface reset its scene epoch.
    pub fn on_scene_reset(&mut self) {
        for i in 0..self.order.len() {
            if let Some(entry) = self.slots[self.order[i]].as_mut() {
                entry.hook.on_scene_reset();
            }
        }
    }
}
