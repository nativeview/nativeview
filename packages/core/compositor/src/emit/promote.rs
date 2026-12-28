//! Paint-time top-layer promotion (`OVERRIDE_TOP_LAYER_PROMOTE`) and clip override
//! (`OVERRIDE_CLIP_RECT`) resolution for [`super::SceneSyncEnv`].

use nativeview_abi::NodeId;
use nativeview_engine::LayoutRect;
use nativeview_layout::{LaidOutScene, StoreLayoutEngine};
use nativeview_store::NodeStore;
use nativeview_tables::filter::{FilterListRes, FilterStages};
use nativeview_tables::shape::{BoxShape, BoxShapeRes};
use nativeview_tables::tables::{MaskImage, MaskImageRes};

use crate::property_tree::FilterSlot;

use super::SceneSyncEnv;
use crate::hooks::{CompositorFrameHooks, CompositorPlugins};

impl crate::CompositorFrameHookList {
    /// Viewport box used by pointer normalization, including any promoted ancestor.
    pub fn visual_rect<L: StoreLayoutEngine>(
        &self, scene: &LaidOutScene<L>, store: &NodeStore, id: NodeId,
    ) -> Option<LayoutRect> {
        scene.visual_rect_with_promotions(
            store, id,
            |n, base| self.resolve_transform(n, base),
            |n, base| self.resolve_rect(n, base),
            |n| promoted_box(scene, store, self, n),
        )
    }
}

fn promoted_box<L: StoreLayoutEngine, H: CompositorFrameHooks>(
    scene: &LaidOutScene<L>, store: &NodeStore, hooks: &H, id: NodeId,
) -> Option<LayoutRect> {
    if !hooks.has_top_layer_promotions() || !hooks.is_top_layer_promoted(id) {
        return None;
    }
    scene.promoted_box(store, id, hooks.promoted_rect(id), |n, base| hooks.resolve_rect(n, base))
}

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
        promoted_box(self.layout_scene, self.store, self.frame_hooks, id)
    }

    /// See [`resolve_clip_shape`].
    #[inline]
    pub(crate) fn resolve_clip_shape(
        &self,
        id: NodeId,
        is_contents: bool,
        width: f32,
        height: f32,
    ) -> Option<BoxShape> {
        resolve_clip_shape(self.store, self.layout_scene, self.frame_hooks, id, is_contents, width, height)
    }

    /// See [`resolve_border_shape`].
    #[inline]
    pub(crate) fn resolve_border_shape(&self, id: NodeId, is_contents: bool) -> Option<BoxShape> {
        resolve_border_shape(self.store, self.layout_scene, self.frame_hooks, id, is_contents)
    }

    pub(crate) fn resolve_filters(&self, id: NodeId, is_contents: bool) -> FilterSlot {
        resolve_filters(self.store, self.layout_scene, self.frame_hooks, id, is_contents)
    }

    pub(crate) fn resolve_mask_image(&self, id: NodeId, is_contents: bool) -> Option<MaskImage> {
        resolve_mask_image(self.store, self.layout_scene, self.frame_hooks, id, is_contents)
    }
}

/// Effective clip-path of `id` at border-box size `(width, height)`: a live, finite clip
/// override as a rounded inset (sizes and radius clamped to `>= 0`), else the authored
/// `clip-path` (`None` for `display: contents`). Shared by the retained scene and the
/// display-list oracles so both clip identically.
pub fn resolve_clip_shape<L: StoreLayoutEngine, H: CompositorFrameHooks>(
    store: &NodeStore,
    layout_scene: &LaidOutScene<L>,
    frame_hooks: &H,
    id: NodeId,
    is_contents: bool,
    width: f32,
    height: f32,
) -> Option<BoxShape> {
    if is_contents {
        return None;
    }
    if let Some((r, radius)) =
        frame_hooks.resolve_clip_rect(id).and_then(|(r, radius)| r.sanitized_clip(radius))
    {
        return Some(BoxShape::inset_rect(r.x, r.y, r.width, r.height, radius, width, height));
    }
    layout_scene
        .effective_clip_path_res(store, id)
        .and_then(|rid| store.resource::<BoxShapeRes>(rid))
        .filter(|v| !v.is_none())
        .map(|v| v.to_owned())
}

/// Effective `border-shape` of `id`: a frame hook's in-flight corner-shape transition, else the
/// authored (cascaded) shape (`None` for `display: contents` or `BoxShape::None`).
pub fn resolve_border_shape<L: StoreLayoutEngine, H: CompositorFrameHooks>(
    store: &NodeStore,
    layout_scene: &LaidOutScene<L>,
    frame_hooks: &H,
    id: NodeId,
    is_contents: bool,
) -> Option<BoxShape> {
    if is_contents {
        return None;
    }
    if let Some(shape) = frame_hooks.resolve_border_shape(id) {
        return Some(shape.to_box_shape());
    }
    if let Some(rect) = layout_scene.style_cascade().effective_composed_rect_shape(store, id) {
        return Some(rect.to_box_shape());
    }
    layout_scene
        .effective_border_shape_res(store, id)
        .and_then(|rid| store.resource::<BoxShapeRes>(rid))
        .filter(|v| !v.is_none())
        .map(|v| v.to_owned())
}

/// Lowered `filter` / `backdrop-filter` chains of `id`: a frame hook's in-flight list, else the
/// cascaded `Visual` resource's stages (empty for `display: contents`). Shared by the retained
/// scene and the display-list oracle.
pub fn resolve_filters<L: StoreLayoutEngine, H: CompositorFrameHooks>(
    store: &NodeStore,
    layout_scene: &LaidOutScene<L>,
    frame_hooks: &H,
    id: NodeId,
    is_contents: bool,
) -> FilterSlot {
    if is_contents {
        return FilterSlot::default();
    }
    let chain = |backdrop: bool| -> FilterStages {
        if let Some(list) = frame_hooks.resolve_filter(id, backdrop) {
            return list.lower();
        }
        let res = if backdrop {
            layout_scene.effective_backdrop_filter_res(store, id)
        } else {
            layout_scene.effective_filter_res(store, id)
        };
        res.filter(|r| !r.is_none())
            .and_then(|r| store.resource::<FilterListRes>(r))
            .map(|v| v.stages())
            .unwrap_or_default()
    };
    FilterSlot { content: chain(false), backdrop: chain(true) }
}

/// Effective `mask-image` of `id`: a frame hook override, else the cascaded `Visual::mask_image`
/// resource (`None` for `display: contents` or unset).
pub fn resolve_mask_image<L: StoreLayoutEngine, H: CompositorFrameHooks>(
    store: &NodeStore,
    layout_scene: &LaidOutScene<L>,
    frame_hooks: &H,
    id: NodeId,
    is_contents: bool,
) -> Option<MaskImage> {
    if is_contents {
        return None;
    }
    if let Some(mask) = frame_hooks.resolve_mask_image(id) {
        return Some(mask);
    }
    layout_scene
        .effective_mask_image_res(store, id)
        .and_then(|rid| store.resource::<MaskImageRes>(rid))
        .map(|v| v.to_owned())
}
