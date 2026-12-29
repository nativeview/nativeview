//! Criterion micro-benchmarks for `nativeview-camera`: `FrameLease` clone/drop, `LatestFrameSlot`
//! publish/take, `FrameBackpressureGate`, `negotiate_format`, orientation mapping, and slim
//! `CameraPreviewTable` reads.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion, Throughput};
    use nativeview_camera::barcode::{
        decode_qr_luma, decode_qr_luma_wire_into, encode_decoded_barcodes_wire_into, DecodedBarcode,
    };
    use nativeview_camera::{
        map_view_point_to_sensor, negotiate_format, resolve_max_photo_dimensions,
        resolve_preview_transform, BarcodeDetected, BarcodeFormat, CameraConstraint,
        CameraConstraintKind, CameraDimensions, CameraFormatInfo, CameraMirrorMode,
        CameraOrientationLock, CameraPixelFormatKind, CameraPreviewTable, CameraResizeMode,
        CameraStabilizationMode, CpuFrameDesc, FrameBackpressureGate, FrameColorRange,
        FrameSourceId,
        FrameColorSpace, FrameLease, FramePixelFormat, FrameTransfer, LatestFrameSlot,
        NvFramePlane,
    };
    use nativeview_host_services::{ByteWriter, NvEncode};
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
                source_id: FrameSourceId(1),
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
                .session_id(nativeview_camera::CameraSessionId(i + 1))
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
                        sum += u64::from(row.session_id().0) + (row.fit() as u64);
                    }
                }
                black_box(sum)
            });
        });

        // Finding #2 (Android QR luma boundary): compare pre-fix double-copy (Kotlin yScratch +
        // JNI copy + wire heap alloc) vs post-fix zero-copy DirectByteBuffer dispatch & into-buf.
        let w = 1920u32;
        let h = 1080u32;
        let luma_len = (w as usize) * (h as usize);
        let luma_plane = vec![128u8; luma_len];
        let mut y_scratch = vec![0u8; luma_len];
        let mut out_wire = vec![0u8; 4096];

        let mut grp = c.benchmark_group("camera_barcode_1080p_boundary");
        grp.throughput(Throughput::Bytes(luma_len as u64));
        grp.bench_function("before_double_copy_luma_stage", |b| {
            b.iter(|| {
                y_scratch.copy_from_slice(black_box(&luma_plane));
                let jni_copy = y_scratch.to_vec();
                black_box(jni_copy.len())
            });
        });
        grp.bench_function("after_zero_copy_direct_dispatch", |b| {
            b.iter(|| {
                let slice = black_box(&luma_plane[..]);
                black_box(slice.len())
            });
        });
        grp.finish();

        let decoded = [DecodedBarcode {
            format: BarcodeFormat::Qr,
            value: "nv://pair?host=192.168.1.5&quic=8091&wss=8092&token=abc".to_owned(),
            x: 0.1,
            y: 0.2,
            width: 0.5,
            height: 0.5,
        }];
        let mut wire_grp = c.benchmark_group("camera_barcode_wire_encode");
        wire_grp.bench_function("before_alloc_vec_and_box", |b| {
            b.iter(|| {
                let items: Vec<BarcodeDetected> = black_box(&decoded)
                    .iter()
                    .cloned()
                    .map(|d| d.into_detected(7))
                    .collect();
                let mut w = ByteWriter::with_capacity(64 * items.len());
                let _ = items.encode(&mut w);
                let boxed = w.into_bytes().into_boxed_slice();
                black_box(boxed.len())
            });
        });
        wire_grp.bench_function("after_zero_alloc_into_direct_buf", |b| {
            b.iter(|| {
                let n = encode_decoded_barcodes_wire_into(
                    7,
                    black_box(&decoded),
                    black_box(&mut out_wire),
                )
                .expect("wire buffer fits benchmark barcodes");
                black_box(n)
            });
        });
        wire_grp.finish();

        // Full 640x480 luma QR decode comparison (before double-copy vs after direct strided).
        let (qw, qh) = (640u32, 480u32);
        let q_len = (qw as usize) * (qh as usize);
        let q_luma = vec![200u8; q_len];
        let mut q_scratch = vec![0u8; q_len];
        let mut dec_grp = c.benchmark_group("camera_barcode_640x480_frame_scan");
        dec_grp.throughput(Throughput::Bytes(q_len as u64));
        dec_grp.bench_function("before_double_copy_then_decode", |b| {
            b.iter(|| {
                q_scratch.copy_from_slice(black_box(&q_luma));
                let jni_copy = q_scratch.to_vec();
                let res = decode_qr_luma(qw, qh, qw, &jni_copy);
                black_box(res.len())
            });
        });
        dec_grp.bench_function("after_zero_copy_direct_into", |b| {
            b.iter(|| {
                let n = decode_qr_luma_wire_into(
                    7,
                    qw,
                    qh,
                    qw,
                    1,
                    black_box(&q_luma),
                    black_box(&mut out_wire),
                )
                .expect("wire buffer fits benchmark decode");
                black_box(n)
            });
        });
        dec_grp.finish();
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
