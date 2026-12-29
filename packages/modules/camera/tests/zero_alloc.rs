//! Global-allocator verification (`CountingAlloc`) proving **0 heap allocations** on every
//! camera hot path:
//! - `FrameLease` clone / drop / `map_cpu()`
//! - `LatestFrameSlot` publish / peek / take
//! - `FrameBackpressureGate` try_acquire / drop
//! - `negotiate_format` (satisfied hot path) & `negotiate_format_with_sink` (any input)
//! - `select_device`, `resolve_preview_transform`, `map_view_point_to_sensor`, `map_sensor_rect_to_view`
//! - `DirectCameraClient` POD controls (`capabilities`, `set_zoom`, `set_torch`, `focus_point`, `set_exposure_bias`)

use std::sync::Arc;

use nativeview_abi::SurfaceToken;
use nativeview_camera::{
    box_camera_host_ops, map_sensor_rect_to_view, map_view_point_to_sensor,
    negotiate_format, negotiate_format_with_sink, resolve_max_photo_dimensions,
    resolve_preview_transform, select_device, validate_and_clamp_manual_exposure,
    validate_and_clamp_white_balance, validate_and_clamp_zoom_ramp, CameraBackend,
    CameraConstraint, CameraConstraintKind, CameraDeviceInfo, CameraDimensions, CameraFormatInfo,
    CameraInterruptionReason, CameraLensKind, CameraMirrorMode, CameraPhotoQualityPrioritization,
    CameraPixelFormatKind, CameraPosition, CameraResizeMode, CameraSessionConfig,
    CameraStabilizationMode, CameraThermalState, CameraTorchMode, CameraWhiteBalanceMode,
    CpuFrameDesc, DirectCameraClient, DiskSpacePolicy, FrameBackpressureGate, FrameColorRange,
    FrameSourceId,
    FrameColorSpace, FrameLease, FramePixelFormat, FrameTransfer, InterruptionStateMachine,
    LatestFrameSlot, MemoryCameraBackend, NormalizedRect, NvFramePlane, ThermalDegradationPolicy,
};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

nativeview_test_support::install_counting_allocator!();

#[test]
fn counting_allocator_positive_control_and_thread_isolation() {
    assert_counts_only_this_thread();
    let (len, allocs) = count_allocs(|| {
        let v = std::hint::black_box(vec![0x5Au8; 128]);
        v.len()
    });
    assert_eq!(len, 128);
    assert!(allocs > 0, "positive control must observe heap allocation");
}

#[test]
fn frame_lease_slot_and_backpressure_allocate_zero_bytes() {
    let buf = vec![0u8; 64 * 64 * 4].into_boxed_slice();
    let base = FrameLease::from_cpu_buffer(
        CpuFrameDesc {
            width: 64,
            height: 64,
            pixel_format: FramePixelFormat::Bgra8,
            color_space: FrameColorSpace::Srgb,
            transfer: FrameTransfer::Srgb,
            color_range: FrameColorRange::Full,
            rotation_deg: 0,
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
    .unwrap();
    let slot = LatestFrameSlot::new();
    let gate = FrameBackpressureGate::new(3);

    let ((), allocs) = count_allocs(|| {
        for _ in 0..64 {
            let permit = gate.try_acquire().unwrap();
            let cloned = base.clone();
            {
                let guard = cloned.map_cpu().unwrap();
                assert_eq!(guard.plane_count(), 1);
                assert_eq!(guard.plane(0).unwrap().len(), 64 * 64 * 4);
            }
            slot.publish(cloned);
            let peeked = slot.peek_latest().unwrap();
            drop(peeked);
            let taken = slot.take_latest().unwrap();
            drop(taken);
            drop(permit);
        }
    });
    assert_eq!(allocs, 0, "FrameLease / LatestFrameSlot / Gate must allocate 0 bytes");
}

#[test]
fn negotiate_and_orientation_hot_paths_allocate_zero_bytes() {
    let devices = vec![CameraDeviceInfo {
        id: "back-wide".into(),
        name: "Wide".into(),
        position: CameraPosition::Back,
        lens_kind: CameraLensKind::Wide,
        has_flash: true,
        has_torch: true,
        is_multi_cam: false,
        min_zoom: 1.0,
        max_zoom: 10.0,
        neutral_zoom: 1.0,
        min_exposure_bias: -4.0,
        max_exposure_bias: 4.0,
        sensor_orientation_deg: 90,
        min_iso: 50.0,
        max_iso: 6400.0,
        min_exposure_duration_ns: 100_000,
        max_exposure_duration_ns: 500_000_000,
        supports_manual_3a: true,
        supports_wb_gains: true,
        supports_raw: true,
        virtual_switch_over_zoom_factors: vec![2.0, 6.0],
    }];
    let formats = vec![
        CameraFormatInfo {
            format_id: 1,
            photo_width: 4032,
            photo_height: 3024,
            supported_photo_dimensions: vec![
                CameraDimensions { width: 1920, height: 1080 },
                CameraDimensions { width: 4032, height: 3024 },
            ],
            video_width: 1920,
            video_height: 1080,
            min_fps: 15.0,
            max_fps: 60.0,
            supports_video_hdr: false,
            supports_photo_hdr: true,
            supports_low_light_boost: false,
            pixel_format: CameraPixelFormatKind::Nv12,
            supported_stabilization: vec![
                CameraStabilizationMode::Off,
                CameraStabilizationMode::Standard,
            ],
        },
        CameraFormatInfo {
            format_id: 2,
            photo_width: 4032,
            photo_height: 3024,
            supported_photo_dimensions: vec![
                CameraDimensions { width: 1920, height: 1080 },
                CameraDimensions { width: 3840, height: 2160 },
                CameraDimensions { width: 4032, height: 3024 },
            ],
            video_width: 3840,
            video_height: 2160,
            min_fps: 24.0,
            max_fps: 60.0,
            supports_video_hdr: true,
            supports_photo_hdr: true,
            supports_low_light_boost: true,
            pixel_format: CameraPixelFormatKind::P010,
            supported_stabilization: vec![
                CameraStabilizationMode::Off,
                CameraStabilizationMode::Standard,
                CameraStabilizationMode::Cinematic,
            ],
        },
    ];
    let satisfied = [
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
    let unsatisfied = [CameraConstraint {
        kind: CameraConstraintKind::Fps,
        target_width: 0,
        target_height: 0,
        target_fps: 240.0,
        target_bool: false,
        stabilization: CameraStabilizationMode::Off,
    }];

    let ((), allocs) = count_allocs(|| {
        for _ in 0..64 {
            assert_eq!(
                select_device(&devices, "", CameraPosition::Back, CameraLensKind::Wide),
                Some(0)
            );
            let neg = negotiate_format(&formats, &satisfied);
            assert_eq!(neg.format_id.map(|v| v.0), Some(2));
            assert!(neg.warnings.is_empty());

            let mut warn_count = 0usize;
            let sum = negotiate_format_with_sink(&formats, &unsatisfied, |_| warn_count += 1);
            assert_eq!(sum.format_index.map(|v| v.0), Some(1));
            assert_eq!(warn_count, 1);

            let resolved_dims = resolve_max_photo_dimensions(
                &formats[1],
                Some(CameraDimensions { width: 3900, height: 2200 }),
                &satisfied,
            );
            assert_eq!(resolved_dims, Some(CameraDimensions { width: 3840, height: 2160 }));

            let xform = resolve_preview_transform(90, 0, false, CameraMirrorMode::Auto);
            let sp = map_view_point_to_sensor(
                (0.5, 0.5),
                (390.0, 844.0),
                (1920, 1080),
                CameraResizeMode::Cover,
                xform,
            )
            .unwrap();
            let rect = map_sensor_rect_to_view(
                NormalizedRect::new(sp.0 - 0.1, sp.1 - 0.1, 0.2, 0.2),
                (390.0, 844.0),
                (1920, 1080),
                CameraResizeMode::Cover,
                xform,
            )
            .unwrap();
            assert!(rect.width > 0.0);
        }
    });
    assert_eq!(
        allocs, 0,
        "negotiate_format (satisfied), negotiate_format_with_sink, select_device, and orientation must allocate 0 bytes"
    );
}

#[test]
fn direct_camera_pod_controls_allocate_zero_bytes() {
    let mem = Arc::new(MemoryCameraBackend::new());
    let sid = mem
        .open_session(CameraSessionConfig {
            device_id: "mem-back-wide".into(),
            position: CameraPosition::Back,
            lens_kind: CameraLensKind::Wide,
            format_id: None,
            constraints: Vec::new(),
            enable_photo: true,
            enable_video: true,
            enable_audio: false,
            enable_frame_processor: false,
            target_fps: 30.0,
            zoom: 1.0,
            torch: CameraTorchMode::Off,
            stabilization: CameraStabilizationMode::Off,
            active: true,
            enable_hdr: false,
            enable_multi_cam: false,
            photo_quality_prioritization: CameraPhotoQualityPrioritization::Balanced,
            max_photo_dimensions: None,
            barcode_scan: Default::default(),
        })
        .unwrap();
    let ops = box_camera_host_ops(Arc::clone(&mem));
    let client = DirectCameraClient::from_owned_ops(&ops, SurfaceToken::default()).unwrap();
    let dev = mem.list_devices(SurfaceToken::default()).unwrap().into_iter().next().unwrap();
    let thermal = ThermalDegradationPolicy::default();
    let disk = DiskSpacePolicy::default();
    let mut inter = InterruptionStateMachine::new(true);
    inter.set_recording(true);

    let ((), allocs) = count_allocs(|| {
        for _ in 0..64 {
            let caps = client.capabilities().unwrap();
            assert!(caps.has_camera);
            client.set_zoom(sid, 2.5).unwrap();
            client.ramp_zoom(sid, 4.0, 2.0).unwrap();
            client.cancel_zoom_ramp(sid).unwrap();
            client.set_torch(sid, CameraTorchMode::Auto).unwrap();
            client.focus_point(sid, 0.5, 0.5).unwrap();
            client.set_exposure_bias(sid, 1.0).unwrap();
            client.set_manual_exposure(sid, 400.0, 10_000_000).unwrap();
            client
                .set_white_balance(sid, CameraWhiteBalanceMode::Manual, 5600.0, 5.0)
                .unwrap();
            client.set_3a_lock(sid, true, true, false).unwrap();
            client.set_active(sid, true).unwrap();

            // Shared L4 policy & 3A clamping must also allocate 0 bytes.
            let _ = thermal.evaluate(CameraThermalState::Serious, 60.0, true, true, true);
            let _ = disk.can_start_recording(512 * 1024 * 1024);
            let _ = disk.should_stop_recording(64 * 1024 * 1024, 1_000_000);
            let _ = validate_and_clamp_manual_exposure(400.0, 10_000_000, &dev).unwrap();
            let _ = validate_and_clamp_white_balance(
                CameraWhiteBalanceMode::Manual,
                5600.0,
                5.0,
                &dev,
            )
            .unwrap();
            let _ = validate_and_clamp_zoom_ramp(4.0, 2.0, &dev).unwrap();
            let _ = inter.on_interrupted(CameraInterruptionReason::Backgrounded);
            let _ = inter.on_interruption_ended();
        }
    });
    assert_eq!(
        allocs, 0,
        "DirectCameraClient POD controls (including all 5 L4 methods) and lifecycle/3A policy must allocate 0 bytes"
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn barcode_wire_into_and_invalid_bounds_allocate_zero_bytes() {
    use nativeview_camera::barcode::{
        encode_decoded_barcodes_wire_into, nv_camera_decode_qr_luma_strided_into, DecodedBarcode,
    };
    use nativeview_camera::BarcodeFormat;

    let decoded = [DecodedBarcode {
        format: BarcodeFormat::Qr,
        value: "nv://pair?host=192.168.1.5&token=abc".to_owned(),
        x: 0.1,
        y: 0.2,
        width: 0.5,
        height: 0.5,
    }];
    let mut out = [0u8; 512];
    let mut tiny = [0u8; 8];
    let mut written = 0usize;

    let ((), allocs) = count_allocs(|| {
        for _ in 0..64 {
            let n = encode_decoded_barcodes_wire_into(7, &decoded, &mut out).unwrap();
            assert!(n > 25);
            let req = encode_decoded_barcodes_wire_into(7, &decoded, &mut tiny).unwrap_err();
            assert_eq!(req, n);
            let empty = encode_decoded_barcodes_wire_into(7, &[], &mut out).unwrap();
            assert_eq!(empty, 0);
            // SAFETY: NULL input (len 0) with valid output buffer and `written` out-pointer.
            let rc = unsafe {
                nv_camera_decode_qr_luma_strided_into(
                    7,
                    0,
                    0,
                    0,
                    1,
                    std::ptr::null(),
                    0,
                    out.as_mut_ptr(),
                    out.len(),
                    &mut written,
                )
            };
            assert_eq!(rc, 0);
            assert_eq!(written, 0);
        }
    });
    assert_eq!(
        allocs, 0,
        "barcode wire encoding into caller buffer must allocate 0 bytes"
    );
}
