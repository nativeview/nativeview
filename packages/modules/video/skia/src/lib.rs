//! Thin Skia leaf adapter connecting [`VideoPlayer`] to `nativeview-backend-skia`'s generic
//! external-texture seam (`SkiaTableSystem::external_texture` + `ExternalFrameSource`).

use std::sync::Arc;

use nativeview_backend_skia::{
    CompositorTableSystem, ExternalMirrorMode, ExternalTextureBinding, ExternalTextureQuery,
    PluginCanvas, SkiaTableRegistry, SkiaTableSystem, TextureFilter, TextureRects,
};
use nativeview_engine::LayoutRect;
use nativeview_media_fit::{compute_placement, ImageSampling};
use nativeview_resources::external_frame::ExternalSourceHandle;
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};
pub use nativeview_video::{video_session_texture_id, VideoFrameHub, VIDEO_TEXTURE_ID_TAG};
use nativeview_video::VideoPlayer;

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

const _: () = {
    assert!(ImageSampling::Auto as u8 == TextureFilter::Auto as u8);
    assert!(ImageSampling::Nearest as u8 == TextureFilter::Nearest as u8);
    assert!(ImageSampling::Linear as u8 == TextureFilter::Linear as u8);
    assert!(ImageSampling::High as u8 == TextureFilter::Mipmap as u8);
};

impl CompositorTableSystem for VideoSkiaSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        VideoPlayer::slot()
    }

    fn reset(&self) {
        // Do NOT clear `self.hub` here: the hub can be shared across multiple Skia windows,
        // so resetting one window's backend must not wipe live frames of sibling windows.
        // Per-session frame slots are evicted via `VideoFrameHub::remove_session(session_id)`
        // when sessions close or surfaces tear down.
        let _ = &self.hub;
    }
}

impl SkiaTableSystem for VideoSkiaSystem {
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
        let texture_id = video_session_texture_id(row.session_id().0);
        if !texture_id.is_valid() {
            return None;
        }
        let (eff_w, eff_h) = query.acquire_oriented_size(texture_id, None)?;
        let p = compute_placement(
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            eff_w as f32,
            eff_h as f32,
            row.framing(),
        )?;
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
    use nativeview_video::{ImageSampling, VideoResizeMode};

    #[test]
    fn video_binding_maps_session_id_and_fit_lock_free() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let unbound = tx.create();
        let contain = tx.create();
        let cover = tx.create();
        let fill = tx.create();
        tx.set_children(NodeId::ROOT, &[unbound, contain, cover, fill]);
        tx.edit::<VideoPlayer>(unbound).session_id(nativeview_video::VideoSessionId(0));
        tx.edit::<VideoPlayer>(contain)
            .session_id(nativeview_video::VideoSessionId(5))
            .fit(VideoResizeMode::Contain);
        tx.edit::<VideoPlayer>(cover)
            .session_id(nativeview_video::VideoSessionId(6))
            .fit(VideoResizeMode::Cover)
            .sampling(ImageSampling::Nearest);
        tx.edit::<VideoPlayer>(fill)
            .session_id(nativeview_video::VideoSessionId(7))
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

    #[test]
    fn video_binding_honors_shared_framing_position_view_box_and_all_five_fits() {
        use nativeview_media_fit::{Framing, ImageFit, ObjectPosition, ViewBox};

        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let framed = tx.create();
        let none_fit = tx.create();
        let scale_down = tx.create();
        tx.set_children(NodeId::ROOT, &[framed, none_fit, scale_down]);
        tx.edit::<VideoPlayer>(framed).session_id(nativeview_video::VideoSessionId(10)).framing(
            Framing::new(ImageFit::Contain)
                .with_position(ObjectPosition::new(0.0, 1.0))
                .with_view_box(ViewBox::new(0.5, 0.0, 0.5, 1.0)),
        );
        tx.edit::<VideoPlayer>(none_fit)
            .session_id(nativeview_video::VideoSessionId(11))
            .fit(VideoResizeMode::None);
        tx.edit::<VideoPlayer>(scale_down)
            .session_id(nativeview_video::VideoSessionId(12))
            .fit(VideoResizeMode::ScaleDown);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let sys = VideoSkiaSystem::new();
        let rect = LayoutRect { x: 0.0, y: 0.0, width: 100.0, height: 100.0 };
        let q = || ExternalTextureQuery::fixed_size(200, 100);

        let b_framed = sys.external_texture(&store, framed, rect, &mut q()).unwrap();
        assert_eq!(b_framed.rects.src, [100.0, 0.0, 100.0, 100.0]);
        assert_eq!(b_framed.rects.dst, [0.0, 0.0, 100.0, 100.0]);

        let b_none = sys.external_texture(&store, none_fit, rect, &mut q()).unwrap();
        assert_eq!(b_none.rects.src, [50.0, 0.0, 100.0, 100.0]);
        assert_eq!(b_none.rects.dst, [0.0, 0.0, 100.0, 100.0]);

        // 50x40 frame inside 100x100 box under ScaleDown stays 50x40 (no upscale).
        let mut q_small = ExternalTextureQuery::fixed_size(50, 40);
        let b_sd = sys.external_texture(&store, scale_down, rect, &mut q_small).unwrap();
        assert_eq!(b_sd.rects.dst, [25.0, 30.0, 50.0, 40.0]);
    }
}
