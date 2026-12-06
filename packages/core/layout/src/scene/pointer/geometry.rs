//! The laid-out scene as a [`PointerGeometry`] (X3): pointer norms relative to an owner's visual
//! box (scroll offsets, sticky clamping, `Transform2D` and top-layer hoisting applied).

use nativeview_engine::LayoutRect;
use nativeview_engine::ext::input::PointerGeometry;
use nativeview_store::{NodeId, NodeStore};

use crate::scene::LaidOutScene;
use crate::StoreLayoutEngine;

/// [`PointerGeometry`] over [`LaidOutScene::visual_rect_of`].
pub struct SceneGeometry<'a, L: StoreLayoutEngine> {
    scene: &'a LaidOutScene<L>,
    store: &'a NodeStore,
}

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// This scene's pointer geometry for the frame laid out from `store`.
    #[inline]
    pub fn pointer_geometry<'a>(&'a self, store: &'a NodeStore) -> SceneGeometry<'a, L> {
        SceneGeometry { scene: self, store }
    }
}

impl<L: StoreLayoutEngine> PointerGeometry for SceneGeometry<'_, L> {
    #[inline]
    fn local_rect(&self, node: NodeId) -> Option<LayoutRect> {
        self.scene.visual_rect_of(self.store, node)
    }
}
