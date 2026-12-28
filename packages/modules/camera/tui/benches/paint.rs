//! Criterion benchmark for `CameraTuiSystem` steady-state paint over a warm `TuiBackend`.

use std::hint::black_box;
use std::sync::Arc;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_backend_tui::TuiBackend;
use nativeview_camera::{
    CameraMirrorMode, CameraOrientationLock, CameraPreviewTable, CameraResizeMode,
};
use nativeview_camera_tui::CameraFrameHub;
use nativeview_engine::StoreBackend;
use nativeview_resources::external_frame::{
    CpuFrameDesc, ExternalFrameLease, FramePixelFormat, FrameSourceId, NvFramePlane,
    NV_VIDEO_FRAME_MAX_PLANES,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::Layout;

fn bench_camera_tui_paint(c: &mut Criterion) {
    let hub = Arc::new(CameraFrameHub::new());
    let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
    planes[0] = NvFramePlane {
        offset: 0,
        stride_bytes: 32 * 4,
        pixel_stride: 4,
        _pad: 0,
    };
    let lease = ExternalFrameLease::from_cpu_buffer(
        CpuFrameDesc {
            width: 32,
            height: 18,
            pixel_format: FramePixelFormat::Rgba8,
            color_space: Default::default(),
            color_range: Default::default(),
            transfer: Default::default(),
            rotation_deg: 0,
            mirrored: false,
            source_id: FrameSourceId(1),
            timestamp_ns: 0,
            frame_seq: 1,
            planes,
        },
        [48u8, 210, 140, 255].repeat(32 * 18).into_boxed_slice(),
    )
    .expect("lease");
    hub.set_streaming(1, true);
    hub.publish_session(1, lease);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(32.0 * 8.0))
            .height(Length::points(10.0 * 16.0));
        let node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<Layout>(node)
            .width(Length::points(32.0 * 8.0))
            .height(Length::points(10.0 * 16.0));
        tx.edit::<CameraPreviewTable>(node)
            .session_id(nativeview_camera::CameraSessionId(1))
            .fit(CameraResizeMode::Cover)
            .mirror(CameraMirrorMode::Always)
            .orientation_lock(CameraOrientationLock::Auto);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(32, 10);
    nativeview_camera_tui::register_on_with_hub(&mut backend, hub);
    backend.commit(&store, &changes).expect("commit");
    backend.paint_with_store(&store);

    c.bench_function("camera_tui_paint_warm", |b| {
        b.iter(|| {
            backend.paint_with_store(black_box(&store));
            black_box(backend.grid().width());
        });
    });
}

criterion_group!(benches, bench_camera_tui_paint);
criterion_main!(benches);
