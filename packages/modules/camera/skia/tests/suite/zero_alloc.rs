use std::sync::Arc;

use nativeview_backend_skia::{ExternalTextureQuery, SkiaTableRegistry, SkiaTableSystem};
use nativeview_camera::{CameraMirrorMode, CameraOrientationLock, CameraPreviewTable, CameraResizeMode};
use nativeview_engine::LayoutRect;
use nativeview_camera_skia::{
    camera_session_texture_id, register_camera_skia, CameraFrameHub, CameraSkiaSystem,
};
use nativeview_resources::external_frame::{
    CpuFrameDesc, ExternalFrameLease, FrameColorRange, FrameColorSpace, FramePixelFormat,
    FrameSourceId,
    FrameTransfer, NvFramePlane, NV_VIDEO_FRAME_MAX_PLANES,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

fn make_bgra_lease(seq: u64) -> ExternalFrameLease {
    let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
    planes[0] = NvFramePlane {
        offset: 0,
        stride_bytes: 16,
        pixel_stride: 4,
        _pad: 0,
    };
    ExternalFrameLease::from_cpu_buffer(
        CpuFrameDesc {
            width: 4,
            height: 4,
            pixel_format: FramePixelFormat::Bgra8,
            color_space: FrameColorSpace::Srgb,
            transfer: FrameTransfer::Srgb,
            color_range: FrameColorRange::Full,
            rotation_deg: 0,
            mirrored: false,
            source_id: FrameSourceId(1),
            timestamp_ns: seq,
            frame_seq: seq,
            planes,
        },
        vec![255u8; 64].into_boxed_slice(),
    )
    .expect("valid CPU BGRA8 lease")
}

#[test]
fn camera_external_texture_and_acquire_latest_are_zero_alloc_with_positive_control() {
    assert_counts_only_this_thread();
    let (len, ctrl_allocs) = count_allocs(|| std::hint::black_box(vec![1u8; 32]).len());
    assert_eq!(len, 32);
    assert!(ctrl_allocs > 0, "positive control must record heap allocation");

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    tx.edit::<CameraPreviewTable>(node)
        .session_id(nativeview_camera::CameraSessionId(3))
        .fit(CameraResizeMode::Cover)
        .mirror(CameraMirrorMode::Always)
        .orientation_lock(CameraOrientationLock::Portrait);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let hub = Arc::new(CameraFrameHub::new());
    let mut registry = SkiaTableRegistry::new();
    let _handle = register_camera_skia(&mut registry, Arc::clone(&hub));
    assert!(hub.publish_session(3, make_bgra_lease(11)));

    let sys = CameraSkiaSystem::new();
    let rect = LayoutRect { x: 0.0, y: 0.0, width: 64.0, height: 64.0 };
    let (binding, bind_allocs) = count_allocs(|| {
        let mut q = ExternalTextureQuery::new(registry.external_frames());
        sys.external_texture(&store, node, rect, &mut q)
    });
    assert_eq!(bind_allocs, 0, "CameraSkiaSystem::external_texture must be 0-alloc");
    let binding = binding.expect("camera binding");
    assert_eq!(binding.texture_id, camera_session_texture_id(3));

    let (seq, acq_allocs) = count_allocs(|| {
        let lease = registry.external_frames().acquire_latest(binding.texture_id)?;
        Some(lease.frame().frame_seq)
    });
    assert_eq!(seq, Some(11));
    assert_eq!(acq_allocs, 0, "ExternalFrameRegistry::acquire_latest must be 0-alloc");

    // `SkiaTableRegistry::reset()` must NOT wipe the shared `CameraFrameHub` (another window may
    // still be streaming); individual sessions are evicted explicitly via `remove_session`.
    assert!(!hub.inner().is_empty());
    registry.reset();
    assert!(!hub.inner().is_empty(), "CameraSkiaSystem::reset must not clear shared CameraFrameHub");
    assert!(hub.remove_session(3));
    assert!(hub.inner().is_empty());
}
