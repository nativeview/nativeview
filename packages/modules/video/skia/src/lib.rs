//! Thin Skia leaf adapter connecting [`VideoPlayer`] to `nativeview-backend-skia`'s generic
//! external-texture seam (`SkiaTableSystem::external_texture` + `ExternalFrameSource`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use std::sync::Arc;

use nativeview_backend_skia::{
    ExternalMirrorMode, ExternalTextureBinding, ExternalTextureQuery, PluginCanvas,
    SkiaTableRegistry, SkiaTableSystem, TextureFilter, TextureRects,
};
use nativeview_engine::LayoutRect;
use nativeview_media_fit::{compute_placement, ImageFit, ImageSampling};
use nativeview_resources::external_frame::{
    ExternalFrameHub, ExternalFrameLease, ExternalFrameSource, ExternalSourceHandle,
    ExternalTextureId, FrameWakeFn, LatestFrameSlot,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};
use nativeview_video::{VideoPlayer, VideoResizeMode};

/// High-bit namespace tag isolating video session [`ExternalTextureId`]s from other capabilities.
pub const VIDEO_TEXTURE_ID_TAG: u64 = 0x5649_4400_0000_0000;

/// Maps a video `session_id` to its namespaced [`ExternalTextureId`] (`0` → `NONE`).
#[must_use]
#[inline]
pub const fn video_session_texture_id(session_id: u32) -> ExternalTextureId {
    if session_id == 0 {
        ExternalTextureId::NONE
    } else {
        ExternalTextureId::new(VIDEO_TEXTURE_ID_TAG | (session_id as u64))
    }
}

/// Live video frame hub wrapping [`ExternalFrameHub`] and implementing [`ExternalFrameSource`].
#[derive(Debug, Default)]
pub struct VideoFrameHub {
    inner: ExternalFrameHub,
}

impl VideoFrameHub {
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
            .get_or_create_slot(video_session_texture_id(session_id))
    }

    /// Publishes `lease` for `session_id` (zero heap allocations on a warm session).
    pub fn publish_session(&self, session_id: u32, lease: ExternalFrameLease) -> bool {
        self.inner
            .publish(video_session_texture_id(session_id), lease)
    }

    /// Publishes `lease` directly by [`ExternalTextureId`].
    pub fn publish(&self, id: ExternalTextureId, lease: ExternalFrameLease) -> bool {
        self.inner.publish(id, lease)
    }

    /// Removes `session_id`'s buffered frame slot and drops its held lease.
    pub fn remove_session(&self, session_id: u32) -> bool {
        self.inner.remove(video_session_texture_id(session_id))
    }

    /// Clears all buffered video frames.
    pub fn clear(&self) {
        self.inner.clear();
    }
}

impl ExternalFrameSource for VideoFrameHub {
    #[inline]
    fn acquire_latest(&self, id: ExternalTextureId) -> Option<ExternalFrameLease> {
        self.inner.acquire_latest(id)
    }
}

/// Lock-free [`SkiaTableSystem`] binding [`VideoPlayer`] nodes to live external textures by `session_id`.
#[derive(Debug, Default, Clone)]
pub struct VideoSkiaSystem {
    hub: Option<Arc<VideoFrameHub>>,
}

impl VideoSkiaSystem {
    #[must_use]
    #[inline]
    pub const fn new() -> Self {
        Self { hub: None }
    }

    #[must_use]
    #[inline]
    pub fn with_hub(hub: Arc<VideoFrameHub>) -> Self {
        Self { hub: Some(hub) }
    }
}

const RESIZE_MODE_TO_IMAGE_FIT: [ImageFit; 3] = [
    ImageFit::Contain,
    ImageFit::Cover,
    ImageFit::Fill,
];

const _: () = {
    assert!(VideoResizeMode::Contain as usize == 0);
    assert!(VideoResizeMode::Cover as usize == 1);
    assert!(VideoResizeMode::Fill as usize == 2);
    assert!(ImageSampling::Auto as u8 == TextureFilter::Auto as u8);
    assert!(ImageSampling::Nearest as u8 == TextureFilter::Nearest as u8);
    assert!(ImageSampling::Linear as u8 == TextureFilter::Linear as u8);
    assert!(ImageSampling::High as u8 == TextureFilter::Mipmap as u8);
};

impl SkiaTableSystem for VideoSkiaSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        VideoPlayer::slot()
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
        let row = store.try_row::<VideoPlayer>(node)?;
        let texture_id = video_session_texture_id(row.session_id());
        if !texture_id.is_valid() {
            return None;
        }
        let (eff_w, eff_h) = query.acquire_oriented_size(texture_id, None)?;
        let fit = RESIZE_MODE_TO_IMAGE_FIT[row.fit() as usize];
        let p = compute_placement(rect.x, rect.y, rect.width, rect.height, eff_w, eff_h, fit)?;
        Some(ExternalTextureBinding {
            texture_id,
            rects: TextureRects {
                src: [p.src_x, p.src_y, p.src_w, p.src_h],
                dst: [p.dst_x, p.dst_y, p.dst_w, p.dst_h],
            },
            filter: TextureFilter::from_u8(row.sampling() as u8),
            mirror: ExternalMirrorMode::Auto,
            quarter_turns: None,
        })
    }

    fn reset(&self) {
        // Do NOT clear `self.hub` here: the hub can be shared across multiple Skia windows,
        // so resetting one window's backend must not wipe live frames of sibling windows.
        // Per-session frame slots are evicted via `VideoFrameHub::remove_session(session_id)`
        // when sessions close or surfaces tear down.
        let _ = &self.hub;
    }
}

/// Registers [`VideoSkiaSystem`] and `hub` onto `registry`.
pub fn register_video_skia(
    registry: &mut SkiaTableRegistry,
    hub: Arc<VideoFrameHub>,
) -> ExternalSourceHandle {
    registry.register(VideoSkiaSystem::with_hub(Arc::clone(&hub)));
    registry.register_external_frame_source(hub)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::ChangeSet;
    use nativeview_video::ImageSampling;

    #[test]
    fn video_binding_maps_session_id_and_fit_lock_free() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let unbound = tx.create();
        let contain = tx.create();
        let cover = tx.create();
        let fill = tx.create();
        tx.set_children(NodeId::ROOT, &[unbound, contain, cover, fill]);
        tx.edit::<VideoPlayer>(unbound).session_id(0);
        tx.edit::<VideoPlayer>(contain)
            .session_id(5)
            .fit(VideoResizeMode::Contain);
        tx.edit::<VideoPlayer>(cover)
            .session_id(6)
            .fit(VideoResizeMode::Cover)
            .sampling(ImageSampling::Nearest);
        tx.edit::<VideoPlayer>(fill)
            .session_id(7)
            .fit(VideoResizeMode::Fill)
            .sampling(ImageSampling::High);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let sys = VideoSkiaSystem::new();
        let rect = LayoutRect { x: 0.0, y: 0.0, width: 100.0, height: 100.0 };
        let q = || ExternalTextureQuery::fixed_size(200, 100);
        assert!(sys.is_external_texture_system());
        assert_eq!(sys.external_texture(&store, unbound, rect, &mut q()), None);

        let b_contain = sys.external_texture(&store, contain, rect, &mut q()).unwrap();
        assert_eq!(b_contain.texture_id, video_session_texture_id(5));
        assert_eq!(b_contain.filter, TextureFilter::Auto);
        assert_eq!(b_contain.rects.dst, [0.0, 25.0, 100.0, 50.0]);

        let b_cover = sys.external_texture(&store, cover, rect, &mut q()).unwrap();
        assert_eq!(b_cover.texture_id, video_session_texture_id(6));
        assert_eq!(b_cover.filter, TextureFilter::Nearest);
        assert_eq!(b_cover.rects.src, [50.0, 0.0, 100.0, 100.0]);
        assert_eq!(b_cover.rects.dst, [0.0, 0.0, 100.0, 100.0]);

        let b_fill = sys.external_texture(&store, fill, rect, &mut q()).unwrap();
        assert_eq!(b_fill.texture_id, video_session_texture_id(7));
        assert_eq!(b_fill.filter, TextureFilter::Mipmap);
        assert_eq!(b_fill.rects.src, [0.0, 0.0, 200.0, 100.0]);
        assert_eq!(b_fill.rects.dst, [0.0, 0.0, 100.0, 100.0]);
    }

    #[test]
    fn reset_does_not_wipe_shared_video_frame_hub() {
        let hub = Arc::new(VideoFrameHub::new());
        assert!(hub.session_slot(5).is_some());
        let sys = VideoSkiaSystem::with_hub(Arc::clone(&hub));
        sys.reset();
        // Sibling session slots stay registered until explicitly evicted via `remove_session`.
        assert!(hub.remove_session(5));
        assert!(!hub.remove_session(5));
    }
}
