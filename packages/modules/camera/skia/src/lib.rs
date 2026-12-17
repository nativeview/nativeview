//! Thin Skia leaf adapter connecting [`CameraPreviewTable`] to `nativeview-backend-skia`'s generic
//! external-texture seam (`SkiaTableSystem::external_texture` + `ExternalFrameSource`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use std::sync::Arc;

use nativeview_backend_skia::{
    ExternalTextureBinding, ExternalTextureQuery, PluginCanvas, SkiaTableRegistry, SkiaTableSystem,
    TextureFilter, TextureRects,
};
pub use nativeview_camera::{camera_session_texture_id, CameraFrameHub, CAMERA_TEXTURE_ID_TAG};
use nativeview_camera::CameraPreviewTable;
use nativeview_engine::LayoutRect;
use nativeview_media_fit::{compute_placement, ImageSampling};
use nativeview_resources::external_frame::ExternalSourceHandle;
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};

/// [`SkiaTableSystem`] binding [`CameraPreviewTable`] nodes to live external textures.
#[derive(Debug, Default, Clone)]
pub struct CameraSkiaSystem {
    hub: Option<Arc<CameraFrameHub>>,
}

impl CameraSkiaSystem {
    #[must_use]
    #[inline]
    pub const fn new() -> Self {
        Self { hub: None }
    }

    #[must_use]
    #[inline]
    pub fn with_hub(hub: Arc<CameraFrameHub>) -> Self {
        Self { hub: Some(hub) }
    }
}

const _: () = {
    assert!(ImageSampling::Auto as u8 == TextureFilter::Auto as u8);
    assert!(ImageSampling::Nearest as u8 == TextureFilter::Nearest as u8);
    assert!(ImageSampling::Linear as u8 == TextureFilter::Linear as u8);
    assert!(ImageSampling::High as u8 == TextureFilter::Mipmap as u8);
};

impl SkiaTableSystem for CameraSkiaSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        CameraPreviewTable::slot()
    }

    #[inline]
    fn paint(&self, _store: &NodeStore, _node: NodeId, _target: &PluginCanvas<'_>) -> bool {
        false
    }

    #[inline]
    fn is_external_texture_system(&self) -> bool {
        true
    }

    #[inline]
    fn external_texture(
        &self,
        store: &NodeStore,
        node: NodeId,
        rect: LayoutRect,
        query: &mut ExternalTextureQuery<'_>,
    ) -> Option<ExternalTextureBinding> {
        let row = store.try_row::<CameraPreviewTable>(node)?;
        let texture_id = camera_session_texture_id(row.session_id());
        if !texture_id.is_valid() {
            return None;
        }
        let quarter_turns = row.orientation_lock().quarter_turns();
        let (eff_w, eff_h) = query.acquire_oriented_size(texture_id, quarter_turns)?;
        let fit = row.fit().to_image_fit();
        let p = compute_placement(rect.x, rect.y, rect.width, rect.height, eff_w as f32, eff_h as f32, fit)?;
        Some(ExternalTextureBinding {
            texture_id,
            rects: TextureRects {
                src: [p.src_x, p.src_y, p.src_w, p.src_h],
                dst: [p.dst_x, p.dst_y, p.dst_w, p.dst_h],
            },
            filter: TextureFilter::from_u8(row.sampling() as u8),
            mirror: row.mirror().to_external_mirror(),
            quarter_turns,
        })
    }

    fn reset(&self) {
        // Intentionally do NOT clear `self.hub` here: `CameraFrameHub` is shared across windows /
        // surfaces, so resetting one window's Skia backend must never wipe sibling windows' live
        // preview frames. Individual sessions are evicted on session close / surface teardown.
        let _ = &self.hub;
    }
}

/// Registers [`CameraSkiaSystem`] and `hub` onto `registry`.
pub fn register_camera_skia(
    registry: &mut SkiaTableRegistry,
    hub: Arc<CameraFrameHub>,
) -> ExternalSourceHandle {
    registry.register(CameraSkiaSystem::with_hub(Arc::clone(&hub)));
    registry.register_external_frame_source(hub)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_backend_skia::ExternalMirrorMode;
    use nativeview_camera::{
        CameraMirrorMode, CameraOrientationLock, CameraResizeMode, ImageSampling,
    };
    use nativeview_store::ChangeSet;

    #[test]
    fn camera_binding_maps_session_fit_mirror_and_orientation() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let unbound = tx.create();
        let bound = tx.create();
        let portrait = tx.create();
        let auto_orient = tx.create();
        tx.set_children(NodeId::ROOT, &[unbound, bound, portrait, auto_orient]);
        tx.edit::<CameraPreviewTable>(unbound).session_id(0);
        tx.edit::<CameraPreviewTable>(bound)
            .session_id(7)
            .fit(CameraResizeMode::Contain)
            .mirror(CameraMirrorMode::Always)
            .orientation_lock(CameraOrientationLock::LandscapeRight)
            .sampling(ImageSampling::Nearest);
        tx.edit::<CameraPreviewTable>(portrait)
            .session_id(8)
            .fit(CameraResizeMode::Cover)
            .mirror(CameraMirrorMode::Never)
            .orientation_lock(CameraOrientationLock::Portrait)
            .sampling(ImageSampling::High);
        tx.edit::<CameraPreviewTable>(auto_orient)
            .session_id(9)
            .fit(CameraResizeMode::Fill)
            .mirror(CameraMirrorMode::Auto)
            .orientation_lock(CameraOrientationLock::Auto);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let sys = CameraSkiaSystem::new();
        let rect = LayoutRect { x: 0.0, y: 0.0, width: 100.0, height: 100.0 };
        let q = || ExternalTextureQuery::fixed_size(200, 100);
        assert!(sys.is_external_texture_system());
        assert_eq!(sys.external_texture(&store, unbound, rect, &mut q()), None);

        // `bound`: 200x100 rotated 270° (3 turns) -> oriented 100x200, Contain in 100x100 -> 50x100 centered at x=25.
        let b_bound = sys.external_texture(&store, bound, rect, &mut q()).unwrap();
        assert_eq!(b_bound.texture_id, camera_session_texture_id(7));
        assert_eq!(b_bound.filter, TextureFilter::Nearest);
        assert_eq!(b_bound.mirror, ExternalMirrorMode::Always);
        assert_eq!(b_bound.quarter_turns, Some(3));
        assert_eq!(b_bound.rects.dst, [25.0, 0.0, 50.0, 100.0]);

        let b_portrait = sys.external_texture(&store, portrait, rect, &mut q()).unwrap();
        assert_eq!(b_portrait.texture_id, camera_session_texture_id(8));
        assert_eq!(b_portrait.filter, TextureFilter::Mipmap);
        assert_eq!(b_portrait.mirror, ExternalMirrorMode::Never);
        assert_eq!(b_portrait.quarter_turns, Some(0));
        assert_eq!(b_portrait.rects.src, [50.0, 0.0, 100.0, 100.0]);

        let b_auto = sys.external_texture(&store, auto_orient, rect, &mut q()).unwrap();
        assert_eq!(b_auto.texture_id, camera_session_texture_id(9));
        assert_eq!(b_auto.filter, TextureFilter::Auto);
        assert_eq!(b_auto.mirror, ExternalMirrorMode::Auto);
        assert_eq!(b_auto.quarter_turns, None);
        assert_eq!(b_auto.rects.dst, [0.0, 0.0, 100.0, 100.0]);
    }
}
