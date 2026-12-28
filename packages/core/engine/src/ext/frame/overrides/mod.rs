//! Zero-allocation publish-time visual/transform/typography/parameter override records passed from
//! [`super::FrameTickHook`]s to `SurfaceRuntime::publish_scene` without mutating `NodeStore`.

mod node;
mod params;

use nativeview_abi::{
    NodeId, NvAnimKeyframe, NvCompositorAnimation, NvParamOverride, ResourceOverrideRecord,
    NV_OVERRIDE_BACKGROUND, NV_OVERRIDE_BORDER_COLOR, NV_OVERRIDE_BORDER_RADIUS,
    NV_OVERRIDE_CLIP_RECT, NV_OVERRIDE_MIX_BLEND_MODE, NV_OVERRIDE_OPACITY,
    NV_OVERRIDE_PERSPECTIVE, NV_OVERRIDE_RECT, NV_OVERRIDE_RESOURCES, NV_OVERRIDE_RES_FIELDS,
    NV_OVERRIDE_ROTATE_DEG, NV_OVERRIDE_ROTATE_X, NV_OVERRIDE_ROTATE_Y, NV_OVERRIDE_SCALE_X,
    NV_OVERRIDE_SCALE_Y, NV_OVERRIDE_SKEW_X, NV_OVERRIDE_SKEW_Y, NV_OVERRIDE_TEXT_COLOR,
    NV_OVERRIDE_TOP_LAYER_PROMOTE, NV_OVERRIDE_TRANSFORM, NV_OVERRIDE_TRANSFORM_ANY_MASK,
    NV_OVERRIDE_TRANSFORM_CHANNELS_MASK, NV_OVERRIDE_TRANSLATE_X, NV_OVERRIDE_TRANSLATE_Y,
    NV_OVERRIDE_TRANSLATE_Z, NV_OVERRIDE_VISUAL_MASK,
};
use nativeview_tables::tables::BlendMode;
use nativeview_tables::transform::Transform2D;

pub use node::NodePublishOverride;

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
    /// Active per-node typed parameter overrides published on `NvSceneView::param_overrides`
    /// (sorted strictly ascending by `(node_id.raw(), key)` once finalized).
    pub param_overrides: Vec<NvParamOverride>,
    /// Nodes whose parameter overrides settled or cancelled since the previous publish, so hosts
    /// receive one final dirty notification restoring authored parameter values.
    pub settled_params: Vec<NodeId>,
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
        self.param_overrides.clear();
        self.settled_params.clear();
    }

    /// Appends a resource override replacing `node`'s `Visual` resource field `field`
    /// (`OVERRIDE_RES_*`) with the `R` payload `write` encodes. Zero allocations once the
    /// arena has grown.
    pub fn push_resource<R: nativeview_store::FlatResource>(
        &mut self,
        node: NodeId,
        field: u32,
        write: impl FnOnce(&mut Vec<u32>),
    ) {
        let start = self.resource_words.len();
        write(&mut self.resource_words);
        let len = self.resource_words.len() - start;
        if len == 0 {
            return;
        }
        self.resources.push(ResourceOverrideRecord {
            node,
            field,
            kind: R::KIND.0,
            start: start as u32,
            len: len as u32,
        });
    }

    /// Appends a resource override whose payload words are already encoded.
    pub fn push_resource_words(&mut self, node: NodeId, field: u32, kind: u64, words: &[u32]) {
        if words.is_empty() {
            return;
        }
        let start = self.resource_words.len() as u32;
        self.resource_words.extend_from_slice(words);
        self.resources.push(ResourceOverrideRecord {
            node,
            field,
            kind,
            start,
            len: words.len() as u32,
        });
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

    /// Returns `true` when any visual, transform, typography, rect, resource, or compositor
    /// animation override or settled notification is queued (returns `false` when ONLY
    /// `param_overrides` / `settled_params` are populated so `Visual`/`Transform` shadow buffers
    /// stay untouched on param-only frames).
    #[inline]
    pub fn has_visual_or_layout_overrides(&self) -> bool {
        !self.entries.is_empty()
            || !self.settled_visual.is_empty()
            || !self.settled_transform.is_empty()
            || !self.settled_typography.is_empty()
            || !self.settled_rect.is_empty()
            || !self.compositor_animations.is_empty()
            || !self.resources.is_empty()
    }

    /// Returns `true` when neither active overrides nor settled-dirty notifications nor
    /// compositor-offloaded animations nor parameter overrides are queued.
    #[inline]
    pub fn is_empty(&self) -> bool {
        !self.has_visual_or_layout_overrides()
            && self.param_overrides.is_empty()
            && self.settled_params.is_empty()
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
