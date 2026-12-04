//! Thin Skia leaf adapter connecting [`CameraPreviewTable`] to `nativeview-backend-skia`'s generic
//! external-texture seam (`SkiaTableSystem::external_texture` + `ExternalFrameSource`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use std::sync::Arc;

use nativeview_backend_skia::{
    ExternalMirrorMode, ExternalTextureBinding, ExternalTextureQuery, PluginCanvas,
    SkiaTableRegistry, SkiaTableSystem, TextureFilter, TextureRects,
};
use nativeview_camera::{
    CameraMirrorMode, CameraOrientationLock, CameraPreviewTable, CameraResizeMode,
};
use nativeview_engine::LayoutRect;
use nativeview_media_fit::{compute_placement, ImageFit, ImageSampling};
use nativeview_resources::external_frame::{
    ExternalFrameHub, ExternalFrameLease, ExternalFrameSource, ExternalSourceHandle,
    ExternalTextureId, FrameWakeFn, LatestFrameSlot,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};

/// High-bit namespace tag isolating camera session [`ExternalTextureId`]s from other capabilities.
pub const CAMERA_TEXTURE_ID_TAG: u64 = 0x4341_4D00_0000_0000;

/// Maps a camera `session_id` to its namespaced [`ExternalTextureId`] (`0` → `NONE`).
#[must_use]
#[inline]
pub const fn camera_session_texture_id(session_id: u32) -> ExternalTextureId {
    if session_id == 0 {
        ExternalTextureId::NONE
    } else {
        ExternalTextureId::new(CAMERA_TEXTURE_ID_TAG | (session_id as u64))
    }
}

/// Live camera preview frame hub wrapping [`ExternalFrameHub`] and implementing
/// [`ExternalFrameSource`].
#[derive(Debug, Default)]
pub struct CameraFrameHub {
    inner: ExternalFrameHub,
}

impl CameraFrameHub {
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: ExternalFrameHub::new(),
        }
    }

    #[must_use]
    pub fn with_waker(waker: FrameWakeFn) -> Self {
        Self {
            inner: ExternalFrameHub::with_waker(waker),
        }
    }

    #[inline]
    pub fn inner(&self) -> &ExternalFrameHub {
        &self.inner
    }

    pub fn bind_waker(&self, waker: Option<FrameWakeFn>) {
        self.inner.bind_waker(waker);
    }

    /// Returns or creates the [`LatestFrameSlot`] for `session_id` (`None` when `session_id == 0`).
    #[must_use]
    pub fn session_slot(&self, session_id: u32) -> Option<Arc<LatestFrameSlot>> {
        self.inner
            .get_or_create_slot(camera_session_texture_id(session_id))
    }

    /// Publishes `lease` for `session_id` (zero heap allocations on a warm session).
    pub fn publish_session(&self, session_id: u32, lease: ExternalFrameLease) -> bool {
        self.inner
            .publish(camera_session_texture_id(session_id), lease)
    }

    /// Publishes `lease` directly by [`ExternalTextureId`].
    pub fn publish(&self, id: ExternalTextureId, lease: ExternalFrameLease) -> bool {
        self.inner.publish(id, lease)
    }

    /// Removes `session_id`'s buffered frame slot and drops its held lease.
    pub fn remove_session(&self, session_id: u32) -> bool {
        self.inner.remove(camera_session_texture_id(session_id))
    }

    /// Clears all buffered camera preview frames.
    pub fn clear(&self) {
        self.inner.clear();
    }
}

impl ExternalFrameSource for CameraFrameHub {
    #[inline]
    fn acquire_latest(&self, id: ExternalTextureId) -> Option<ExternalFrameLease> {
        self.inner.acquire_latest(id)
    }
}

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

const RESIZE_MODE_TO_IMAGE_FIT: [ImageFit; 3] = [
    ImageFit::Cover,
    ImageFit::Contain,
    ImageFit::Fill,
];

const MIRROR_MODE_TO_EXTERNAL: [ExternalMirrorMode; 3] = [
    ExternalMirrorMode::Auto,
    ExternalMirrorMode::Never,
    ExternalMirrorMode::Always,
];

const ORIENTATION_LOCK_TO_TURNS: [Option<u8>; 5] = [
    None,
    Some(0),
    Some(1),
    Some(3),
    Some(2),
];

const _: () = {
    assert!(CameraResizeMode::Cover as usize == 0);
    assert!(CameraResizeMode::Contain as usize == 1);
    assert!(CameraResizeMode::Fill as usize == 2);
    assert!(CameraMirrorMode::Auto as usize == 0);
    assert!(CameraMirrorMode::Never as usize == 1);
    assert!(CameraMirrorMode::Always as usize == 2);
    assert!(CameraOrientationLock::Auto as usize == 0);
    assert!(CameraOrientationLock::Portrait as usize == 1);
    assert!(CameraOrientationLock::LandscapeLeft as usize == 2);
    assert!(CameraOrientationLock::LandscapeRight as usize == 3);
    assert!(CameraOrientationLock::PortraitUpsideDown as usize == 4);
};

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
        let quarter_turns = ORIENTATION_LOCK_TO_TURNS[row.orientation_lock() as usize];
        let (eff_w, eff_h) = query.acquire_oriented_size(texture_id, quarter_turns)?;
        let fit = RESIZE_MODE_TO_IMAGE_FIT[row.fit() as usize];
        let p = compute_placement(rect.x, rect.y, rect.width, rect.height, eff_w, eff_h, fit)?;
        Some(ExternalTextureBinding {
            texture_id,
            rects: TextureRects {
                src: [p.src_x, p.src_y, p.src_w, p.src_h],
                dst: [p.dst_x, p.dst_y, p.dst_w, p.dst_h],
            },
            filter: TextureFilter::from_u8(row.sampling() as u8),
            mirror: MIRROR_MODE_TO_EXTERNAL[row.mirror() as usize],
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
    use nativeview_camera::ImageSampling;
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
