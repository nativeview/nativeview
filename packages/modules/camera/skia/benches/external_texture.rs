use std::hint::black_box;
use std::sync::Arc;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_backend_skia::{ExternalTextureQuery, SkiaTableRegistry, SkiaTableSystem};
use nativeview_engine::LayoutRect;
use nativeview_camera::{CameraMirrorMode, CameraOrientationLock, CameraPreviewTable, CameraResizeMode};
use nativeview_camera_skia::{
    camera_session_texture_id, register_camera_skia, CameraFrameHub, CameraSkiaSystem,
};
use nativeview_resources::external_frame::{
    CpuFrameDesc, ExternalFrameLease, FrameColorRange, FrameColorSpace, FramePixelFormat,
    FrameSourceId,
    FrameTransfer, NvFramePlane, NV_VIDEO_FRAME_MAX_PLANES,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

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

fn bench_camera_external_texture(c: &mut Criterion) {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    tx.edit::<CameraPreviewTable>(node)
        .session_id(nativeview_camera::CameraSessionId(3))
        .fit(CameraResizeMode::Cover)
        .mirror(CameraMirrorMode::Auto)
        .orientation_lock(CameraOrientationLock::Auto);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let hub = Arc::new(CameraFrameHub::new());
    let mut registry = SkiaTableRegistry::new();
    let _handle = register_camera_skia(&mut registry, Arc::clone(&hub));
    let lease_template = make_bgra_lease(1);
    assert!(hub.publish_session(3, lease_template.clone()));
    let tex_id = camera_session_texture_id(3);
    let sys = CameraSkiaSystem::with_hub(Arc::clone(&hub));

    let rect = LayoutRect { x: 0.0, y: 0.0, width: 64.0, height: 64.0 };
    let mut group = c.benchmark_group("camera_skia_external_texture");
    group.bench_function("external_texture_binding", |b| {
        b.iter(|| {
            let mut q = ExternalTextureQuery::new(registry.external_frames());
            black_box(sys.external_texture(black_box(&store), black_box(node), rect, &mut q))
        })
    });
    group.bench_function("acquire_latest_warm", |b| {
        b.iter(|| {
            let lease = registry.external_frames().acquire_latest(black_box(tex_id));
            black_box(lease.map(|l| l.frame().frame_seq))
        })
    });
    group.bench_function("publish_and_acquire_warm", |b| {
        b.iter(|| {
            black_box(hub.publish_session(3, lease_template.clone()));
            let lease = registry.external_frames().acquire_latest(black_box(tex_id));
            black_box(lease.map(|l| l.frame().frame_seq))
        })
    });
    group.finish();
}

criterion_group!(benches, bench_camera_external_texture);
criterion_main!(benches);
