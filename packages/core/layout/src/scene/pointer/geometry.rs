//! The laid-out scene as a [`PointerGeometry`] (X3): pointer norms relative to an owner's visual
//! box (scroll offsets, sticky clamping, `Transform2D` and top-layer hoisting applied).

use nativeview_engine::LayoutRect;
use nativeview_engine::ext::input::PointerGeometry;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::transform::Transform2D;

use crate::scene::LaidOutScene;
use crate::StoreLayoutEngine;

/// [`PointerGeometry`] over [`LaidOutScene::visual_rect_of`].
pub struct SceneGeometry<'a, L: StoreLayoutEngine> {
    scene: &'a LaidOutScene<L>,
    store: &'a NodeStore,
}

/// [`PointerGeometry`] over [`LaidOutScene::visual_rect_of_with_transform`] for scenes with live
/// publish-time / animated transform overrides.
pub struct SceneGeometryWithTransform<'a, L: StoreLayoutEngine, F> {
    scene: &'a LaidOutScene<L>,
    store: &'a NodeStore,
    resolve_transform: F,
}

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// This scene's pointer geometry for the frame laid out from `store`.
    #[inline]
    pub fn pointer_geometry<'a>(&'a self, store: &'a NodeStore) -> SceneGeometry<'a, L> {
        SceneGeometry { scene: self, store }
    }

    /// This scene's pointer geometry with live animated / publish-time transform resolution.
    #[inline]
    pub fn pointer_geometry_with_transform<'a, F>(
        &'a self,
        store: &'a NodeStore,
        resolve_transform: F,
    ) -> SceneGeometryWithTransform<'a, L, F>
    where
        F: Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>,
    {
        SceneGeometryWithTransform {
            scene: self,
            store,
            resolve_transform,
        }
    }
}

impl<L: StoreLayoutEngine> PointerGeometry for SceneGeometry<'_, L> {
    #[inline]
    fn local_rect(&self, node: NodeId) -> Option<LayoutRect> {
        self.scene.visual_rect_of(self.store, node)
    }
}

impl<L: StoreLayoutEngine, F: Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>>
    PointerGeometry for SceneGeometryWithTransform<'_, L, F>
{
    #[inline]
    fn local_rect(&self, node: NodeId) -> Option<LayoutRect> {
        self.scene
            .visual_rect_of_with_transform(self.store, node, &self.resolve_transform)
    }
}
