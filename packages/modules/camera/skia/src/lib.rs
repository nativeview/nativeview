//! Thin Skia leaf adapter connecting [`CameraPreviewTable`] to `nve-backend-skia`'s generic
//! external-texture seam (`SkiaTableSystem::external_texture` + `ExternalFrameSource`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use std::sync::Arc;

use nve_backend_skia::{
    ExternalTextureBinding, PluginCanvas, SkiaTableRegistry, SkiaTableSystem,
};
use nve_camera::{
    CameraMirrorMode, CameraOrientationLock, CameraPreviewTable, CameraResizeMode,
};
use nve_resources::external_frame::{
    ExternalFrameHub, ExternalFrameLease, ExternalFrameSource, ExternalSourceHandle,
    ExternalTextureId, FrameWakeFn, LatestFrameSlot,
};
use nve_store::{NodeId, NodeStore, NveTable, TableSlot};
use nve_tables::tables::ImageFit;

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
#[derive(Debug, Default, Clone, Copy)]
pub struct CameraSkiaSystem;

impl CameraSkiaSystem {
    #[must_use]
    #[inline]
    pub const fn new() -> Self {
        Self
    }
}

#[inline]
const fn map_resize_mode(mode: CameraResizeMode) -> ImageFit {
    match mode {
        CameraResizeMode::Cover => ImageFit::Cover,
        CameraResizeMode::Contain => ImageFit::Contain,
        CameraResizeMode::Fill => ImageFit::Fill,
    }
}

#[inline]
const fn map_orientation_lock(lock: CameraOrientationLock) -> u8 {
    match lock {
        CameraOrientationLock::Auto | CameraOrientationLock::Portrait => 0,
        CameraOrientationLock::LandscapeLeft => 1,
        CameraOrientationLock::PortraitUpsideDown => 2,
        CameraOrientationLock::LandscapeRight => 3,
    }
}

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
    fn external_texture(&self, store: &NodeStore, node: NodeId) -> Option<ExternalTextureBinding> {
        let row = store.try_row::<CameraPreviewTable>(node)?;
        let texture_id = camera_session_texture_id(row.session_id());
        if !texture_id.is_valid() {
            return None;
        }
        Some(ExternalTextureBinding {
            texture_id,
            fit: map_resize_mode(row.fit()),
            mirror_x: matches!(row.mirror(), CameraMirrorMode::Always),
            quarter_turns: map_orientation_lock(row.orientation_lock()),
        })
    }
}

/// Registers [`CameraSkiaSystem`] and `hub` onto `registry`.
pub fn register_camera_skia(
    registry: &mut SkiaTableRegistry,
    hub: Arc<CameraFrameHub>,
) -> ExternalSourceHandle {
    registry.register(CameraSkiaSystem::new());
    registry.register_external_frame_source(hub)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nve_store::ChangeSet;

    #[test]
    fn camera_binding_maps_session_fit_mirror_and_orientation() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let unbound = tx.create();
        let bound = tx.create();
        tx.set_children(NodeId::ROOT, &[unbound, bound]);
        tx.edit::<CameraPreviewTable>(unbound).session_id(0);
        tx.edit::<CameraPreviewTable>(bound)
            .session_id(7)
            .fit(CameraResizeMode::Contain)
            .mirror(CameraMirrorMode::Always)
            .orientation_lock(CameraOrientationLock::LandscapeRight);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let sys = CameraSkiaSystem::new();
        assert_eq!(sys.external_texture(&store, unbound), None);
        assert_eq!(
            sys.external_texture(&store, bound),
            Some(ExternalTextureBinding {
                texture_id: camera_session_texture_id(7),
                fit: ImageFit::Contain,
                mirror_x: true,
                quarter_turns: 3,
            })
        );
    }
}
