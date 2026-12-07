//! Zero-allocation publish-time visual/transform/typography override records passed from
//! [`super::FrameTickHook`]s to `SurfaceRuntime::publish_scene` without mutating `NodeStore`.

use nativeview_abi::{
    ColorRgba, NodeId, NvLayoutRect, NV_OVERRIDE_BACKGROUND, NV_OVERRIDE_BORDER_COLOR,
    NV_OVERRIDE_BORDER_RADIUS, NV_OVERRIDE_OPACITY, NV_OVERRIDE_RECT, NV_OVERRIDE_TEXT_COLOR,
    NV_OVERRIDE_TRANSFORM, NV_OVERRIDE_VISUAL_MASK,
};
use nativeview_tables::transform::Transform2D;

/// Override `Visual::background`.
pub const OVERRIDE_BACKGROUND: u8 = NV_OVERRIDE_BACKGROUND as u8;
/// Override `Visual::border_color`.
pub const OVERRIDE_BORDER_COLOR: u8 = NV_OVERRIDE_BORDER_COLOR as u8;
/// Override `Visual::border_radius`.
pub const OVERRIDE_BORDER_RADIUS: u8 = NV_OVERRIDE_BORDER_RADIUS as u8;
/// Override `Visual::opacity`.
pub const OVERRIDE_OPACITY: u8 = NV_OVERRIDE_OPACITY as u8;
/// Override `Typography::color`.
pub const OVERRIDE_TEXT_COLOR: u8 = NV_OVERRIDE_TEXT_COLOR as u8;
/// Override `Transform` (`Transform2D`).
pub const OVERRIDE_TRANSFORM: u8 = NV_OVERRIDE_TRANSFORM as u8;
/// Override published layout rect `(x, y, width, height)` in `NvSceneView::rects`.
pub const OVERRIDE_RECT: u8 = NV_OVERRIDE_RECT as u8;
/// Bitmask of every `Visual` table override channel.
pub const OVERRIDE_VISUAL_MASK: u8 = NV_OVERRIDE_VISUAL_MASK as u8;

/// Per-node publish-time override written into published `NvSceneView` table slabs without
/// mutating the canonical authored `NodeStore`.
///
/// Only channels whose bit is set in `mask` override the store's authored words.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct NodePublishOverride {
    /// Target node whose published table words are overridden.
    pub node: NodeId,
    /// Bitmask of active channels (`OVERRIDE_*`).
    pub mask: u8,
    /// Override background color when [`OVERRIDE_BACKGROUND`] is set.
    pub background: ColorRgba,
    /// Override border color when [`OVERRIDE_BORDER_COLOR`] is set.
    pub border_color: ColorRgba,
    /// Override corner radius in points when [`OVERRIDE_BORDER_RADIUS`] is set.
    pub border_radius: f32,
    /// Override opacity (`0.0..=1.0`) when [`OVERRIDE_OPACITY`] is set.
    pub opacity: f32,
    /// Override text color when [`OVERRIDE_TEXT_COLOR`] is set.
    pub text_color: ColorRgba,
    /// Override 2D transform when [`OVERRIDE_TRANSFORM`] is set.
    pub transform: Transform2D,
    /// Override absolute viewport-space layout rect when [`OVERRIDE_RECT`] is set.
    pub rect: NvLayoutRect,
}

impl NodePublishOverride {
    /// Creates an empty override targeting `node`.
    #[inline]
    pub const fn new(node: NodeId) -> Self {
        Self {
            node,
            mask: 0,
            background: ColorRgba::TRANSPARENT,
            border_color: ColorRgba::TRANSPARENT,
            border_radius: 0.0,
            opacity: 1.0,
            text_color: ColorRgba::BLACK,
            transform: Transform2D::IDENTITY,
            rect: NvLayoutRect {
                x: 0.0,
                y: 0.0,
                width: 0.0,
                height: 0.0,
            },
        }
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

    /// Returns `true` when `Transform` (`Transform2D`) is overridden.
    #[inline]
    pub const fn has_transform(&self) -> bool {
        (self.mask & OVERRIDE_TRANSFORM) != 0
    }

    /// Returns `true` when the published layout rect `(x, y, width, height)` is overridden.
    #[inline]
    pub const fn has_rect(&self) -> bool {
        (self.mask & OVERRIDE_RECT) != 0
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
    }

    /// Returns `true` when neither active overrides nor settled-dirty notifications are queued.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
            && self.settled_visual.is_empty()
            && self.settled_transform.is_empty()
            && self.settled_typography.is_empty()
            && self.settled_rect.is_empty()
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
                out = Some(entry.transform);
            }
        }
        out
    }

    /// Resolves `id`'s active publish-time layout rect override (`NV_OVERRIDE_RECT`), layering
    /// last-writer-wins across hooks on top of `base`. Zero allocations; O(1) when empty.
    #[inline]
    pub fn resolve_rect(
        &self,
        id: NodeId,
        base: Option<crate::LayoutRect>,
    ) -> Option<crate::LayoutRect> {
        if self.entries.is_empty() {
            return base;
        }
        let mut out = base;
        for entry in &self.entries {
            if entry.node == id && entry.has_rect() {
                out = Some(crate::LayoutRect {
                    x: entry.rect.x,
                    y: entry.rect.y,
                    width: entry.rect.width,
                    height: entry.rect.height,
                });
            }
        }
        out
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
        if self.order.is_empty() {
            return;
        }
        for i in 0..self.order.len() {
            let slot = self.order[i];
            if let Some(entry) = self.slots[slot].as_mut() {
                entry.hook.on_scene_reset();
            }
        }
    }
}
