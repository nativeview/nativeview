use std::hint::black_box;
use std::sync::Arc;

use criterion::{criterion_group, criterion_main, Criterion};
use nve_backend_skia::{SkiaTableRegistry, SkiaTableSystem};
use nve_resources::external_frame::{
    CpuFrameDesc, ExternalFrameLease, ExternalTextureId, FrameColorRange, FrameColorSpace,
    FramePixelFormat, FrameTransfer, NveFramePlane, NVE_VIDEO_FRAME_MAX_PLANES,
};
use nve_store::{ChangeSet, NodeId, NodeStore};
use nve_video::VideoPlayer;
use nve_video_skia::{register_video_skia, video_uri_texture_id, VideoFrameHub, VideoSkiaSystem};

fn make_bgra_lease(seq: u64) -> ExternalFrameLease {
    let mut planes = [NveFramePlane::default(); NVE_VIDEO_FRAME_MAX_PLANES];
    planes[0] = NveFramePlane {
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
            source_id: 2,
            timestamp_ns: seq,
            frame_seq: seq,
            planes,
        },
        vec![255u8; 64].into_boxed_slice(),
    )
    .expect("valid CPU BGRA8 lease")
}

fn bench_video_external_texture(c: &mut Criterion) {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node_bound = tx.create();
    let node_uri = tx.create();
    tx.set_children(NodeId::ROOT, &[node_bound, node_uri]);
    tx.edit::<VideoPlayer>(node_bound)
        .source_uri("https://cdn.nve.dev/bound.mp4");
    tx.edit::<VideoPlayer>(node_uri)
        .source_uri("https://cdn.nve.dev/uri.mp4");
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let hub = Arc::new(VideoFrameHub::new());
    let bound_id = ExternalTextureId::new(500);
    let uri_id = video_uri_texture_id("https://cdn.nve.dev/uri.mp4");
    hub.bind_node(node_bound, bound_id);
    let lease_template = make_bgra_lease(1);
    assert!(hub.publish(bound_id, lease_template.clone()));
    assert!(hub.publish(uri_id, lease_template.clone()));

    let mut registry = SkiaTableRegistry::new();
    let _handle = register_video_skia(&mut registry, Arc::clone(&hub));
    let sys = VideoSkiaSystem::new(Arc::clone(&hub));

    let mut group = c.benchmark_group("video_skia_external_texture");
    group.bench_function("external_texture_bound", |b| {
        b.iter(|| black_box(sys.external_texture(black_box(&store), black_box(node_bound))))
    });
    group.bench_function("external_texture_uri", |b| {
        b.iter(|| black_box(sys.external_texture(black_box(&store), black_box(node_uri))))
    });
    group.bench_function("acquire_latest_warm", |b| {
        b.iter(|| {
            let lease = registry.external_frames().acquire_latest(black_box(uri_id));
            black_box(lease.map(|l| l.frame().frame_seq))
        })
    });
    group.bench_function("publish_and_acquire_warm", |b| {
        b.iter(|| {
            black_box(hub.publish(bound_id, lease_template.clone()));
            let lease = registry.external_frames().acquire_latest(black_box(bound_id));
            black_box(lease.map(|l| l.frame().frame_seq))
        })
    });
    group.finish();
}

criterion_group!(benches, bench_video_external_texture);
criterion_main!(benches);
