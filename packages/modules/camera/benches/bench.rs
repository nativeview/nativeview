//! Criterion micro-benchmarks for `nativeview-camera`: `FrameLease` clone/drop, `LatestFrameSlot`
//! publish/take, `FrameBackpressureGate`, `negotiate_format`, orientation mapping, and slim
//! `CameraPreviewTable` reads.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_camera::{
        map_view_point_to_sensor, negotiate_format, resolve_max_photo_dimensions,
        resolve_preview_transform, CameraConstraint, CameraConstraintKind, CameraDimensions,
        CameraFormatInfo, CameraMirrorMode, CameraOrientationLock, CameraPixelFormatKind,
        CameraPreviewTable, CameraResizeMode, CameraStabilizationMode, CpuFrameDesc,
        FrameBackpressureGate, FrameColorRange, FrameColorSpace, FrameLease, FramePixelFormat,
        FrameTransfer, LatestFrameSlot, NvFramePlane,
    };
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    fn bench_camera_foundation(c: &mut Criterion) {
        let buf = vec![0u8; 64 * 64 * 4].into_boxed_slice();
        let lease = FrameLease::from_cpu_buffer(
            CpuFrameDesc {
                width: 64,
                height: 64,
                pixel_format: FramePixelFormat::Bgra8,
                color_space: FrameColorSpace::Srgb,
                transfer: FrameTransfer::Srgb,
                color_range: FrameColorRange::Full,
                rotation_deg: 90,
                mirrored: false,
                source_id: 1,
                timestamp_ns: 1_000,
                frame_seq: 1,
                planes: [
                    NvFramePlane {
                        offset: 0,
                        stride_bytes: 64 * 4,
                        pixel_stride: 4,
                        _pad: 0,
                    },
                    NvFramePlane::default(),
                    NvFramePlane::default(),
                ],
            },
            buf,
        )
        .expect("valid CPU frame");

        let slot = LatestFrameSlot::new();
        let gate = FrameBackpressureGate::new(3);

        c.bench_function("camera_frame_lease_clone_publish_take", |b| {
            b.iter(|| {
                let permit = gate.try_acquire().expect("permit");
                slot.publish(black_box(&lease).clone());
                let taken = slot.take_latest().expect("taken");
                black_box(taken.frame().frame_seq);
                drop(taken);
                drop(permit);
            });
        });

        let formats: Vec<CameraFormatInfo> = (0..16u32)
            .map(|i| {
                let (pw, ph) = if i % 2 == 0 { (4032, 3024) } else { (8064, 6048) };
                CameraFormatInfo {
                    format_id: i + 1,
                    photo_width: pw,
                    photo_height: ph,
                    supported_photo_dimensions: vec![
                        CameraDimensions { width: 1920, height: 1080 },
                        CameraDimensions { width: pw, height: ph },
                    ],
                    video_width: if i < 8 { 1920 } else { 3840 },
                    video_height: if i < 8 { 1080 } else { 2160 },
                    min_fps: 15.0,
                    max_fps: if i % 3 == 0 { 120.0 } else { 60.0 },
                    supports_video_hdr: i % 4 == 0,
                    supports_photo_hdr: true,
                    supports_low_light_boost: i % 2 == 0,
                    pixel_format: CameraPixelFormatKind::Nv12,
                    supported_stabilization: vec![
                        CameraStabilizationMode::Off,
                        CameraStabilizationMode::Standard,
                        CameraStabilizationMode::Cinematic,
                    ],
                }
            })
            .collect();
        let constraints = [
            CameraConstraint {
                kind: CameraConstraintKind::VideoResolution,
                target_width: 3840,
                target_height: 2160,
                target_fps: 0.0,
                target_bool: false,
                stabilization: CameraStabilizationMode::Off,
            },
            CameraConstraint {
                kind: CameraConstraintKind::Fps,
                target_width: 0,
                target_height: 0,
                target_fps: 60.0,
                target_bool: false,
                stabilization: CameraStabilizationMode::Off,
            },
            CameraConstraint {
                kind: CameraConstraintKind::VideoHdr,
                target_width: 0,
                target_height: 0,
                target_fps: 0.0,
                target_bool: true,
                stabilization: CameraStabilizationMode::Off,
            },
        ];

        c.bench_function("camera_negotiate_format_16_formats", |b| {
            b.iter(|| {
                let res = negotiate_format(black_box(&formats), black_box(&constraints));
                black_box(res.format_id)
            });
        });

        c.bench_function("camera_resolve_max_photo_dimensions", |b| {
            let req = Some(CameraDimensions { width: 4032, height: 3024 });
            b.iter(|| {
                black_box(resolve_max_photo_dimensions(
                    black_box(&formats[1]),
                    black_box(req),
                    black_box(&constraints),
                ))
            });
        });

        let xform = resolve_preview_transform(90, 0, false, CameraMirrorMode::Auto);
        c.bench_function("camera_orientation_view_to_sensor", |b| {
            b.iter(|| {
                black_box(map_view_point_to_sensor(
                    black_box((0.37, 0.62)),
                    (390.0, 844.0),
                    (1920, 1080),
                    CameraResizeMode::Cover,
                    xform,
                ))
            });
        });

        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let mut nodes = Vec::with_capacity(32);
        for i in 0..32u32 {
            let n = tx.create();
            tx.edit::<CameraPreviewTable>(n)
                .session_id(i + 1)
                .fit(CameraResizeMode::Cover)
                .mirror(CameraMirrorMode::Auto)
                .orientation_lock(CameraOrientationLock::Auto);
            nodes.push(n);
        }
        tx.set_children(NodeId::ROOT, &nodes);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        c.bench_function("camera_preview_table_read_32_rows", |b| {
            b.iter(|| {
                let mut sum = 0u64;
                for &n in &nodes {
                    if let Some(row) = store.try_row::<CameraPreviewTable>(black_box(n)) {
                        sum += u64::from(row.session_id()) + (row.fit() as u64);
                    }
                }
                black_box(sum)
            });
        });
    }

    criterion_group!(benches, bench_camera_foundation);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
