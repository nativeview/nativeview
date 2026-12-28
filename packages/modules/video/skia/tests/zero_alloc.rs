use std::sync::Arc;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{
    CpuSkiaSurface, ExternalTextureQuery, GpuSurfaceBackend, PixelBuffer, SkiaBackend,
    SkiaTableRegistry, SkiaTableSystem,
};
use nativeview_engine::{LayoutRect, StoreBackend, Viewport};
use nativeview_resources::external_frame::{
    CpuFrameDesc, ExternalFrameLease, FrameColorRange, FrameColorSpace, FramePixelFormat,
    FrameSourceId,
    FrameTransfer, NvFramePlane, NV_VIDEO_FRAME_MAX_PLANES,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{Layout, Position};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};
use nativeview_video::{VideoPlayer, VideoResizeMode};
use nativeview_video_skia::{
    register_video_skia, video_session_texture_id, VideoFrameHub, VideoSkiaSystem,
};

nativeview_test_support::install_counting_allocator!();

fn make_solid_bgra_lease(w: u32, h: u32, bgra: [u8; 4], seq: u64) -> ExternalFrameLease {
    let stride = w * 4;
    let mut data = Vec::with_capacity((stride * h) as usize);
    for _ in 0..(w * h) {
        data.extend_from_slice(&bgra);
    }
    let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
    planes[0] = NvFramePlane {
        offset: 0,
        stride_bytes: stride,
        pixel_stride: 4,
        _pad: 0,
    };
    ExternalFrameLease::from_cpu_buffer(
        CpuFrameDesc {
            width: w,
            height: h,
            pixel_format: FramePixelFormat::Bgra8,
            color_space: FrameColorSpace::Srgb,
            transfer: FrameTransfer::Srgb,
            color_range: FrameColorRange::Full,
            rotation_deg: 0,
            mirrored: false,
            source_id: FrameSourceId(2),
            timestamp_ns: seq,
            frame_seq: seq,
            planes,
        },
        data.into_boxed_slice(),
    )
    .expect("valid CPU BGRA8 lease")
}

#[test]
fn video_external_texture_and_acquire_latest_are_zero_alloc_with_positive_control() {
    assert_counts_only_this_thread();
    let (len, ctrl_allocs) = count_allocs(|| std::hint::black_box(vec![2u8; 32]).len());
    assert_eq!(len, 32);
    assert!(ctrl_allocs > 0, "positive control must record heap allocation");

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node_bound = tx.create();
    let node_unbound = tx.create();
    tx.set_children(NodeId::ROOT, &[node_bound, node_unbound]);
    tx.edit::<VideoPlayer>(node_bound)
        .session_id(nativeview_video::VideoSessionId(42))
        .fit(VideoResizeMode::Cover);
    tx.edit::<VideoPlayer>(node_unbound).session_id(nativeview_video::VideoSessionId(0));
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let hub = Arc::new(VideoFrameHub::new());
    let tex_id = video_session_texture_id(42);
    assert!(hub.publish_session(42, make_solid_bgra_lease(4, 4, [20, 200, 30, 255], 6)));

    let mut registry = SkiaTableRegistry::new();
    let _handle = register_video_skia(&mut registry, Arc::clone(&hub));
    let sys = VideoSkiaSystem::with_hub(Arc::clone(&hub));

    let rect = LayoutRect { x: 0.0, y: 0.0, width: 64.0, height: 64.0 };
    let (b1, a1) = count_allocs(|| {
        let mut q = ExternalTextureQuery::new(registry.external_frames());
        sys.external_texture(&store, node_bound, rect, &mut q)
    });
    assert_eq!(a1, 0, "VideoSkiaSystem::external_texture must be 0-alloc");
    assert_eq!(b1.expect("bound").texture_id, tex_id);

    let (b2, a2) = count_allocs(|| {
        let mut q = ExternalTextureQuery::new(registry.external_frames());
        sys.external_texture(&store, node_unbound, rect, &mut q)
    });
    assert_eq!(a2, 0, "VideoSkiaSystem::external_texture (unbound) must be 0-alloc");
    assert_eq!(b2, None);

    let (seq, acq_allocs) = count_allocs(|| {
        let lease = registry.external_frames().acquire_latest(tex_id)?;
        Some(lease.frame().frame_seq)
    });
    assert_eq!(seq, Some(6));
    assert_eq!(acq_allocs, 0, "ExternalFrameRegistry::acquire_latest must be 0-alloc");
}

#[test]
fn video_skia_renders_live_frame_without_picture_cache() {
    let mut store = NodeStore::new();
    let mut backend = SkiaBackend::new();
    let hub = Arc::new(VideoFrameHub::new());
    let _handle = register_video_skia(backend.table_registry_mut(), Arc::clone(&hub));

    let mut tx = store.tx();
    let player = tx.create();
    tx.set_children(NodeId::ROOT, &[player]);
    tx.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(64.0))
        .height(Length::points(64.0));
    tx.edit::<Layout>(player)
        .position(Position::Absolute)
        .inset_left(Length::points(0.0))
        .inset_top(Length::points(0.0))
        .width(Length::points(64.0))
        .height(Length::points(64.0));
    tx.edit::<VideoPlayer>(player)
        .session_id(nativeview_video::VideoSessionId(9))
        .fit(VideoResizeMode::Contain);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 64.0,
            height: 64.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("commit");

    assert!(hub.publish_session(9, make_solid_bgra_lease(64, 64, [40, 180, 220, 255], 1)));

    let mut cpu = CpuSkiaSurface::new(64, 64).expect("cpu surface");
    let (scene, registry) = backend.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, registry)))
        .expect("render");
    assert_eq!(cpu.cache_stats().plugin_entries, 0);

    let mut buf = PixelBuffer::new(64, 64);
    cpu.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert_eq!(buf.get_rgb(32, 32), Some((220, 180, 40)));
}
