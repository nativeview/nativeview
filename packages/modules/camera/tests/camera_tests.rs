//! Integration, negotiation matrix, orientation round-trip, and Direct-FFI tests for `nativeview-camera`.

use std::sync::{Arc, Mutex};

use nativeview_abi::{HostServiceId, NvDirectEventSink, NvModStatus, SurfaceToken};
use nativeview_camera::{
    box_camera_backend_host_ops, clamp_controls_for_device, clamp_exposure_bias, clamp_fps,
    clamp_zoom, emit_camera_device_list_changed, emit_camera_error, emit_camera_interrupted,
    emit_camera_recording_progress, emit_camera_session_state_changed,
    emit_camera_thermal_state_changed, map_sensor_point_to_view, map_sensor_rect_to_view,
    map_view_point_to_sensor, negotiate_format, resolve_max_photo_dimensions,
    resolve_preview_transform, select_device, CameraBackend, CameraCapabilities, CameraConstraint,
    CameraConstraintKind, CameraDeviceInfo, CameraDimensions, CameraEvent, CameraFlashMode,
    CameraFormatInfo, CameraInterruptionReason, CameraLensKind, CameraMirrorMode,
    CameraPermissionState, CameraPhotoQualityPrioritization, CameraPixelFormatKind, CameraPosition,
    CameraResizeMode, CameraSessionConfig, CameraSessionState, CameraStabilizationMode,
    CameraThermalState, CameraTorchMode, CameraWhiteBalanceMode, DirectCameraClient,
    FramePixelFormat, MemoryCameraBackend, NormalizedRect, PhotoCaptureFormat, PhotoCaptureOptions,
    RecordingOptions, ResolvedPreviewTransform, NV_MOD_CAMERA_SERVICE_ID,
};
use nativeview_host_services::ServiceError;

fn fmt(
    id: u32,
    photo: (u32, u32),
    video: (u32, u32),
    fps: (f32, f32),
    pf: CameraPixelFormatKind,
) -> CameraFormatInfo {
    CameraFormatInfo {
        format_id: id,
        photo_width: photo.0,
        photo_height: photo.1,
        supported_photo_dimensions: vec![CameraDimensions {
            width: photo.0,
            height: photo.1,
        }],
        video_width: video.0,
        video_height: video.1,
        min_fps: fps.0,
        max_fps: fps.1,
        supports_video_hdr: false,
        supports_photo_hdr: false,
        supports_low_light_boost: false,
        pixel_format: pf,
        supported_stabilization: vec![CameraStabilizationMode::Off],
    }
}

fn c_video(w: u32, h: u32) -> CameraConstraint {
    CameraConstraint {
        kind: CameraConstraintKind::VideoResolution,
        target_width: w,
        target_height: h,
        target_fps: 0.0,
        target_bool: false,
        stabilization: CameraStabilizationMode::Off,
    }
}

fn c_photo(w: u32, h: u32) -> CameraConstraint {
    CameraConstraint {
        kind: CameraConstraintKind::PhotoResolution,
        target_width: w,
        target_height: h,
        target_fps: 0.0,
        target_bool: false,
        stabilization: CameraStabilizationMode::Off,
    }
}

fn c_fps(fps: f32) -> CameraConstraint {
    CameraConstraint {
        kind: CameraConstraintKind::Fps,
        target_width: 0,
        target_height: 0,
        target_fps: fps,
        target_bool: false,
        stabilization: CameraStabilizationMode::Off,
    }
}

fn c_bool(kind: CameraConstraintKind, v: bool) -> CameraConstraint {
    CameraConstraint {
        kind,
        target_width: 0,
        target_height: 0,
        target_fps: 0.0,
        target_bool: v,
        stabilization: CameraStabilizationMode::Off,
    }
}

fn c_stab(mode: CameraStabilizationMode) -> CameraConstraint {
    CameraConstraint {
        kind: CameraConstraintKind::Stabilization,
        target_width: 0,
        target_height: 0,
        target_fps: 0.0,
        target_bool: false,
        stabilization: mode,
    }
}

#[test]
fn negotiate_format_empty_and_budget_android_legacy_never_panics() {
    let empty = negotiate_format(&[], &[c_video(3840, 2160), c_fps(60.0)]);
    assert_eq!(empty.format_index, None);
    assert_eq!(empty.format_id, None);
    assert_eq!(empty.warnings.len(), 2);

    // Budget Android LEGACY: only 720p@30 NV12, no HDR, no stabilization.
    let legacy = vec![fmt(
        1,
        (1280, 720),
        (1280, 720),
        (15.0, 30.0),
        CameraPixelFormatKind::Yuv420_888,
    )];
    let res = negotiate_format(
        &legacy,
        &[
            c_video(3840, 2160),
            c_fps(120.0),
            c_bool(CameraConstraintKind::VideoHdr, true),
            c_stab(CameraStabilizationMode::Cinematic),
        ],
    );
    assert_eq!(res.format_index.map(|v| v.0), Some(0));
    assert_eq!(res.format_id.map(|v| v.0), Some(1));
    assert_eq!(res.effective_fps, 30.0);
    assert!(!res.video_hdr);
    assert_eq!(res.effective_stabilization, CameraStabilizationMode::Off);
    assert_eq!(res.warnings.len(), 4);
}

#[test]
fn negotiate_format_iphone_pro_48mp_10bit_hlg_and_uvc_aspect_matrix() {
    let iphone_pro = vec![
        CameraFormatInfo {
            supports_photo_hdr: true,
            supports_low_light_boost: true,
            supported_stabilization: vec![
                CameraStabilizationMode::Off,
                CameraStabilizationMode::Standard,
                CameraStabilizationMode::Cinematic,
            ],
            ..fmt(10, (4032, 3024), (1920, 1080), (24.0, 240.0), CameraPixelFormatKind::Nv12)
        },
        CameraFormatInfo {
            supports_video_hdr: true,
            supports_photo_hdr: true,
            supports_low_light_boost: true,
            supported_stabilization: vec![
                CameraStabilizationMode::Off,
                CameraStabilizationMode::Standard,
                CameraStabilizationMode::Cinematic,
            ],
            ..fmt(20, (8064, 6048), (3840, 2160), (24.0, 60.0), CameraPixelFormatKind::P010)
        },
        CameraFormatInfo {
            supports_video_hdr: true,
            supports_photo_hdr: true,
            supported_stabilization: vec![
                CameraStabilizationMode::Off,
                CameraStabilizationMode::Standard,
            ],
            ..fmt(30, (4032, 3024), (3840, 2160), (24.0, 120.0), CameraPixelFormatKind::P010)
        },
    ];

    // 48MP + 10-bit HLG VideoHdr + Cinematic -> picks format 20 with 0 warnings.
    let res_48mp = negotiate_format(
        &iphone_pro,
        &[
            c_photo(8064, 6048),
            c_bool(CameraConstraintKind::VideoHdr, true),
            c_stab(CameraStabilizationMode::Cinematic),
            c_fps(60.0),
        ],
    );
    assert_eq!(res_48mp.format_id.map(|v| v.0), Some(20));
    assert!(res_48mp.video_hdr);
    assert_eq!(
        res_48mp.effective_stabilization,
        CameraStabilizationMode::Cinematic
    );
    assert!(res_48mp.warnings.is_empty());

    // Priority order matters: 240fps first -> picks format 10 even if 4K is second!
    let res_slomo = negotiate_format(&iphone_pro, &[c_fps(240.0), c_video(3840, 2160)]);
    assert_eq!(res_slomo.format_id.map(|v| v.0), Some(10));
    assert_eq!(res_slomo.effective_fps, 240.0);
    assert_eq!(res_slomo.warnings.len(), 1);
    assert_eq!(
        res_slomo.warnings[0].kind,
        CameraConstraintKind::VideoResolution
    );

    // UVC 4:3 (1600x1200) vs 16:9 (1920x1080) webcam.
    let uvc = vec![
        fmt(1, (1600, 1200), (1600, 1200), (5.0, 30.0), CameraPixelFormatKind::Bgra8),
        fmt(2, (1920, 1080), (1920, 1080), (5.0, 30.0), CameraPixelFormatKind::Bgra8),
    ];
    assert_eq!(
        negotiate_format(&uvc, &[c_video(1600, 1200)]).format_id.map(|v| v.0),
        Some(1)
    );
    assert_eq!(
        negotiate_format(&uvc, &[c_video(1920, 1080)]).format_id.map(|v| v.0),
        Some(2)
    );
}

#[test]
fn select_device_and_control_clamping_edge_cases() {
    let devices = vec![
        CameraDeviceInfo {
            id: "back-ultra".into(),
            name: "Ultra Wide".into(),
            position: CameraPosition::Back,
            lens_kind: CameraLensKind::UltraWide,
            has_flash: false,
            has_torch: false,
            is_multi_cam: false,
            min_zoom: 0.5,
            max_zoom: 3.0,
            neutral_zoom: 1.0,
            min_exposure_bias: -2.0,
            max_exposure_bias: 2.0,
            sensor_orientation_deg: 90,
            min_iso: 50.0,
            max_iso: 3200.0,
            min_exposure_duration_ns: 100_000,
            max_exposure_duration_ns: 500_000_000,
            supports_manual_3a: true,
            supports_wb_gains: true,
            supports_raw: true,
            virtual_switch_over_zoom_factors: Vec::new(),
        },
        CameraDeviceInfo {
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
            max_exposure_duration_ns: 1_000_000_000,
            supports_manual_3a: true,
            supports_wb_gains: true,
            supports_raw: true,
            virtual_switch_over_zoom_factors: vec![2.0, 6.0],
        },
        CameraDeviceInfo {
            id: "front".into(),
            name: "Front".into(),
            position: CameraPosition::Front,
            lens_kind: CameraLensKind::TrueDepth,
            has_flash: false,
            has_torch: false,
            is_multi_cam: false,
            min_zoom: 1.0,
            max_zoom: 2.0,
            neutral_zoom: 1.0,
            min_exposure_bias: -1.5,
            max_exposure_bias: 1.5,
            sensor_orientation_deg: 270,
            min_iso: 100.0,
            max_iso: 1600.0,
            min_exposure_duration_ns: 500_000,
            max_exposure_duration_ns: 250_000_000,
            supports_manual_3a: false,
            supports_wb_gains: false,
            supports_raw: false,
            virtual_switch_over_zoom_factors: Vec::new(),
        },
    ];

    assert_eq!(
        select_device(&[], "", CameraPosition::Back, CameraLensKind::Wide),
        None
    );
    assert_eq!(
        select_device(
            &devices,
            "front",
            CameraPosition::Back,
            CameraLensKind::Wide
        ),
        Some(2)
    );
    assert_eq!(
        select_device(
            &devices,
            "",
            CameraPosition::Back,
            CameraLensKind::UltraWide
        ),
        Some(0)
    );
    assert_eq!(
        select_device(
            &devices,
            "",
            CameraPosition::Back,
            CameraLensKind::Telephoto
        ),
        Some(1) // prefers Wide on Back when Telephoto missing
    );

    assert_eq!(clamp_zoom(f32::NAN, &devices[1]), 1.0);
    assert_eq!(clamp_zoom(99.0, &devices[1]), 10.0);
    assert_eq!(clamp_zoom(-5.0, &devices[1]), 1.0);
    assert_eq!(clamp_exposure_bias(f32::INFINITY, &devices[2]), 0.0);
    assert_eq!(clamp_exposure_bias(-9.0, &devices[2]), -1.5);
    assert_eq!(clamp_exposure_bias(9.0, &devices[2]), 1.5);

    let f = fmt(1, (1920, 1080), (1920, 1080), (15.0, 60.0), CameraPixelFormatKind::Nv12);
    assert_eq!(clamp_fps(f32::NAN, &f), 30.0);
    assert_eq!(clamp_fps(240.0, &f), 60.0);
    assert_eq!(clamp_fps(5.0, &f), 15.0);

    let mut neg = negotiate_format(&[f], &[]);
    clamp_controls_for_device(&mut neg, &devices[1], 50.0, -10.0);
    assert_eq!(neg.effective_zoom, 10.0);
    assert_eq!(neg.effective_exposure_bias, -4.0);
}

#[test]
fn orientation_transform_and_coordinate_roundtrip_exhaustive_matrix() {
    let angles = [0u16, 90, 180, 270];
    let mirrors = [
        CameraMirrorMode::Auto,
        CameraMirrorMode::Never,
        CameraMirrorMode::Always,
    ];
    let fits = [
        CameraResizeMode::Cover,
        CameraResizeMode::Contain,
        CameraResizeMode::Fill,
    ];
    let views = [(390.0f32, 844.0f32), (844.0, 390.0), (400.0, 400.0)];
    let buffers = [(1920u32, 1080u32), (1080, 1920), (1600, 1200)];
    let sample_pts = [(0.5f32, 0.5f32), (0.35, 0.6), (0.65, 0.42)];

    for &sensor in &angles {
        for &display in &angles {
            for &is_front in &[false, true] {
                for &mirror_mode in &mirrors {
                    let xform =
                        resolve_preview_transform(sensor, display, is_front, mirror_mode);
                    assert!(matches!(xform.rotation_deg, 0 | 90 | 180 | 270));
                    for &fit in &fits {
                        for &view_sz in &views {
                            for &buf_sz in &buffers {
                                for &sp in &sample_pts {
                                    let vp = map_sensor_point_to_view(
                                        sp, view_sz, buf_sz, fit, xform,
                                    )
                                    .unwrap();
                                    let back = map_view_point_to_sensor(
                                        vp, view_sz, buf_sz, fit, xform,
                                    )
                                    .unwrap();
                                    assert!(
                                        (back.0 - sp.0).abs() < 1e-4
                                            && (back.1 - sp.1).abs() < 1e-4,
                                        "round-trip mismatch for rot={} mirror={} fit={:?}: {:?} -> {:?} -> {:?}",
                                        xform.rotation_deg,
                                        xform.mirror_x,
                                        fit,
                                        sp,
                                        vp,
                                        back
                                    );
                                }
                                let rect = NormalizedRect::new(0.25, 0.30, 0.20, 0.15);
                                let mapped =
                                    map_sensor_rect_to_view(rect, view_sz, buf_sz, fit, xform)
                                        .unwrap();
                                assert!(mapped.width > 0.0 && mapped.height > 0.0);
                            }
                        }
                    }
                }
            }
        }
    }

    // Letterbox tap outside image in Contain returns None.
    let xform = resolve_preview_transform(0, 0, false, CameraMirrorMode::Never);
    assert_eq!(
        map_view_point_to_sensor(
            (0.5, 0.02),
            (400.0, 800.0),
            (1920, 1080),
            CameraResizeMode::Contain,
            xform
        ),
        None
    );
    // Degenerate view/buffer returns None.
    assert_eq!(
        map_view_point_to_sensor(
            (0.5, 0.5),
            (0.0, 400.0),
            (1920, 1080),
            CameraResizeMode::Cover,
            xform
        ),
        None
    );
}

#[test]
fn direct_camera_client_and_memory_backend_full_roundtrip_and_events() {
    let mem = Arc::new(MemoryCameraBackend::new());
    let owned_ops = box_camera_backend_host_ops(Arc::clone(&mem));
    let client = DirectCameraClient::from_owned_ops(&owned_ops, SurfaceToken::default())
        .expect("direct camera client");

    let caps: CameraCapabilities = client.capabilities().unwrap();
    assert!(caps.has_camera && caps.supports_photo && caps.supports_video_recording);
    assert_eq!(
        client.check_permission(true).unwrap(),
        CameraPermissionState::Granted
    );

    let devices = client.list_devices().unwrap();
    assert_eq!(devices.len(), 2);
    let fmts = client.list_formats(&devices[0].id).unwrap();
    assert_eq!(fmts.len(), 2);

    // Sync control plane via MemoryCameraBackend + DirectCameraClient sync methods.
    let sid = mem
        .open_session(CameraSessionConfig {
            device_id: "mem-back-wide".into(),
            position: CameraPosition::Back,
            lens_kind: CameraLensKind::Wide,
            format_id: None,
            constraints: vec![c_video(3840, 2160), c_fps(60.0)],
            enable_photo: true,
            enable_video: true,
            enable_audio: true,
            enable_frame_processor: false,
            target_fps: 60.0,
            zoom: 2.0,
            torch: CameraTorchMode::Off,
            stabilization: CameraStabilizationMode::Standard,
            active: true,
            enable_hdr: true,
            enable_multi_cam: false,
            photo_quality_prioritization: CameraPhotoQualityPrioritization::Balanced,
            max_photo_dimensions: None,
        })
        .unwrap();
    assert_eq!(sid, 1);

    client.set_zoom(sid, 4.5).unwrap();
    client.ramp_zoom(sid, 6.0, 2.5).unwrap();
    assert_eq!(mem.session(sid).unwrap().zoom_ramp_rate, Some(2.5));
    client.cancel_zoom_ramp(sid).unwrap();
    assert_eq!(mem.session(sid).unwrap().zoom_ramp_rate, None);
    client.set_torch(sid, CameraTorchMode::On).unwrap();
    client.focus_point(sid, 0.25, 0.75).unwrap();
    client.set_exposure_bias(sid, -1.5).unwrap();
    client.set_manual_exposure(sid, 400.0, 12_500_000).unwrap();
    client
        .set_white_balance(sid, CameraWhiteBalanceMode::Manual, 5600.0, 10.0)
        .unwrap();
    assert_eq!(
        mem.session(sid).unwrap().white_balance_mode,
        CameraWhiteBalanceMode::Manual
    );
    client.set_3a_lock(sid, true, true, false).unwrap();
    client.set_active(sid, false).unwrap();
    client.set_active(sid, true).unwrap();

    let snap = mem.session(sid).unwrap();
    assert_eq!(snap.zoom, 6.0);
    assert_eq!(snap.torch, CameraTorchMode::On);
    assert_eq!(snap.last_focus_point, Some((0.25, 0.75)));
    assert_eq!(snap.exposure_bias, -1.5);
    assert_eq!(snap.manual_iso, Some(400.0));
    assert_eq!(snap.manual_exposure_duration_ns, Some(12_500_000));
    assert_eq!(snap.white_balance_mode, CameraWhiteBalanceMode::Auto);
    assert_eq!(snap.white_balance_temperature_k, 5600.0);
    assert_eq!(snap.white_balance_tint, 10.0);
    assert!((snap.lock_af, snap.lock_ae, snap.lock_awb) == (true, true, false));
    assert_eq!(snap.state, CameraSessionState::Active);

    let photo = mem
        .take_photo(
            sid,
            PhotoCaptureOptions {
                flash: CameraFlashMode::Auto,
                quality: 90,
                enable_hdr: true,
                enable_shutter_sound: false,
                output_path: Some("/tmp/test_photo.jpg".into()),
                format: PhotoCaptureFormat::RawPlusJpeg,
                preserve_exif: true,
            },
        )
        .unwrap();
    assert_eq!(photo.file_path, "/tmp/test_photo.jpg");
    assert_eq!(photo.raw_file_path.as_deref(), Some("/tmp/test_photo.dng"));
    assert_eq!(photo.width, 4032);
    assert_eq!(photo.height, 3024);
    assert_eq!(photo.iso, 400.0);
    assert_eq!(photo.exposure_duration_ns, 12_500_000);
    assert!(photo.aperture_f_number > 0.0 && photo.focal_length_mm > 0.0);

    // `.dng` and extensionless `RawPlusJpeg` inputs must derive distinct `.jpg` / `.dng` sibling paths.
    let photo_dng = mem
        .take_photo(
            sid,
            PhotoCaptureOptions {
                flash: CameraFlashMode::Off,
                quality: 90,
                enable_hdr: false,
                enable_shutter_sound: false,
                output_path: Some("/tmp/test_dng.dng".into()),
                format: PhotoCaptureFormat::RawPlusJpeg,
                preserve_exif: true,
            },
        )
        .unwrap();
    assert_eq!(photo_dng.file_path, "/tmp/test_dng.jpg");
    assert_eq!(photo_dng.raw_file_path.as_deref(), Some("/tmp/test_dng.dng"));
    let photo_noext = mem
        .take_photo(
            sid,
            PhotoCaptureOptions {
                flash: CameraFlashMode::Off,
                quality: 90,
                enable_hdr: false,
                enable_shutter_sound: false,
                output_path: Some("/tmp/test_noext".into()),
                format: PhotoCaptureFormat::RawPlusJpeg,
                preserve_exif: true,
            },
        )
        .unwrap();
    assert_eq!(photo_noext.file_path, "/tmp/test_noext");
    assert_eq!(photo_noext.raw_file_path.as_deref(), Some("/tmp/test_noext.dng"));

    mem.start_recording(
        sid,
        RecordingOptions {
            output_path: "/tmp/test_vid.mp4".into(),
            enable_audio: true,
            max_duration_ms: 60_000,
            max_file_size_bytes: 0,
            video_bitrate_bps: 8_000_000,
        },
    )
    .unwrap();
    client.pause_recording(sid).unwrap();
    assert!(mem.session(sid).unwrap().recording_paused);
    client.resume_recording(sid).unwrap();
    assert!(!mem.session(sid).unwrap().recording_paused);
    let video = mem.stop_recording(sid).unwrap();
    assert_eq!(video.file_path, "/tmp/test_vid.mp4");
    assert!(video.has_audio);

    client.close_session(sid).unwrap();
    assert_eq!(mem.session_count(), 0);

    // Push event encode -> decode parity across all 6 events.
    let received: Arc<Mutex<Vec<CameraEvent>>> = Arc::new(Mutex::new(Vec::new()));
    unsafe extern "C" fn capture_event(
        ctx: *mut core::ffi::c_void,
        _target: SurfaceToken,
        service_id: HostServiceId,
        event_id: u32,
        _flags: u32,
        payload_ptr: *const u8,
        payload_len: usize,
    ) -> i32 {
        assert_eq!(service_id, NV_MOD_CAMERA_SERVICE_ID);
        let bytes = if payload_len == 0 {
            &[]
        } else {
            // SAFETY: caller passes a valid readable slice of `payload_len` bytes.
            unsafe { core::slice::from_raw_parts(payload_ptr, payload_len) }
        };
        let ev = CameraEvent::read_direct(event_id, bytes).expect("valid camera event");
        // SAFETY: `ctx` points to the live `Arc<Mutex<Vec<CameraEvent>>>` on this stack frame.
        let list = unsafe { &*(ctx as *const Mutex<Vec<CameraEvent>>) };
        list.lock().unwrap().push(ev);
        0
    }
    let sink = NvDirectEventSink {
        sink_ctx: Arc::as_ptr(&received).cast_mut().cast(),
        emit_fn: Some(capture_event),
    };
    let tok = SurfaceToken::default();
    emit_camera_device_list_changed(sink, tok);
    emit_camera_session_state_changed(sink, tok, 1, CameraSessionState::Active);
    emit_camera_interrupted(sink, tok, 1, CameraInterruptionReason::Backgrounded);
    emit_camera_thermal_state_changed(sink, tok, CameraThermalState::Serious);
    emit_camera_recording_progress(sink, tok, 1, 2500, 128_000);
    emit_camera_error(sink, tok, 1, 500, "device lost");
    let vfx = nativeview_camera::CameraVideoEffectsState {
        portrait_enabled: true,
        portrait_aperture: 2.8,
        available_reactions: vec![nativeview_camera::CameraReactionKind::Heart],
        ..Default::default()
    };
    nativeview_camera::emit_camera_video_effects_changed(sink, tok, 1, vfx.clone());

    let events = received.lock().unwrap().clone();
    assert_eq!(
        events,
        vec![
            CameraEvent::DeviceListChanged,
            CameraEvent::SessionStateChanged {
                session_id: 1,
                state: CameraSessionState::Active,
            },
            CameraEvent::Interrupted {
                session_id: 1,
                reason: CameraInterruptionReason::Backgrounded,
            },
            CameraEvent::ThermalStateChanged {
                state: CameraThermalState::Serious,
            },
            CameraEvent::RecordingProgress {
                session_id: 1,
                duration_ms: 2500,
                bytes_written: 128_000,
            },
            CameraEvent::Error {
                session_id: 1,
                code: 500,
                message: "device lost".into(),
            },
            CameraEvent::VideoEffectsChanged {
                session_id: 1,
                state: vfx,
            },
        ]
    );
}

fn call_async<T: Send + 'static>(
    invoke: impl FnOnce(Box<dyn FnOnce(Result<T, NvModStatus>) + Send>) -> Option<u64>,
) -> Result<T, NvModStatus> {
    let slot: Arc<Mutex<Option<Result<T, NvModStatus>>>> = Arc::new(Mutex::new(None));
    let slot_c = Arc::clone(&slot);
    let _ = invoke(Box::new(move |res| {
        *slot_c.lock().expect("async callback mutex") = Some(res);
    }));
    slot.lock()
        .expect("async result mutex")
        .take()
        .expect("inline DirectCameraClient async callback must complete")
}

#[test]
fn direct_camera_client_async_wire_roundtrip_all_six_methods() {
    let mem = Arc::new(MemoryCameraBackend::new());
    mem.set_permission(
        CameraPermissionState::NotDetermined,
        CameraPermissionState::NotDetermined,
    );
    let owned_ops = box_camera_backend_host_ops(Arc::clone(&mem));
    let client = DirectCameraClient::from_owned_ops(&owned_ops, SurfaceToken::default())
        .expect("direct camera client");

    // 1. request_permission
    let perm = call_async(|cb| client.request_permission(true, cb)).unwrap();
    assert_eq!(perm, CameraPermissionState::Granted);

    // 2. open_session
    let base_cfg = CameraSessionConfig {
        device_id: "mem-back-wide".into(),
        position: CameraPosition::Back,
        lens_kind: CameraLensKind::Wide,
        format_id: None,
        constraints: vec![c_video(3840, 2160), c_fps(60.0)],
        enable_photo: true,
        enable_video: true,
        enable_audio: true,
        enable_frame_processor: false,
        target_fps: 0.0,
        zoom: 2.0,
        torch: CameraTorchMode::Off,
        stabilization: CameraStabilizationMode::Standard,
        active: true,
        enable_hdr: false,
        enable_multi_cam: false,
        photo_quality_prioritization: CameraPhotoQualityPrioritization::Balanced,
        max_photo_dimensions: None,
    };
    let sid = call_async(|cb| client.open_session(base_cfg.clone(), cb)).unwrap();
    assert_eq!(sid, 1);
    assert_eq!(mem.session(sid).unwrap().effective_fps, 60.0);

    client.set_exposure_bias(sid, -1.25).unwrap();

    // 3. configure_session preserves exposure_bias
    let reconf_cfg = CameraSessionConfig {
        format_id: Some(1),
        target_fps: 30.0,
        ..base_cfg.clone()
    };
    call_async(|cb| client.configure_session(sid, reconf_cfg, cb)).unwrap();
    let snap = mem.session(sid).unwrap();
    assert_eq!(snap.format_id, 1);
    assert_eq!(snap.width, 1920);
    assert_eq!(snap.exposure_bias, -1.25);

    // 4. take_photo
    let photo = call_async(|cb| {
        client.take_photo(
            sid,
            PhotoCaptureOptions {
                flash: CameraFlashMode::On,
                quality: 85,
                enable_hdr: true,
                enable_shutter_sound: true,
                output_path: Some("/tmp/direct_async_photo.jpg".into()),
                format: PhotoCaptureFormat::Jpeg,
                preserve_exif: true,
            },
            cb,
        )
    })
    .unwrap();
    assert_eq!(photo.file_path, "/tmp/direct_async_photo.jpg");
    assert_eq!(photo.width, 4032);
    assert_eq!(photo.height, 3024);

    // 5. start_recording (and verify configure_session rejects while recording is active)
    call_async(|cb| {
        client.start_recording(
            sid,
            RecordingOptions {
                output_path: "/tmp/direct_async_vid.mp4".into(),
                enable_audio: true,
                max_duration_ms: 10_000,
                max_file_size_bytes: 0,
                video_bitrate_bps: 4_000_000,
            },
            cb,
        )
    })
    .unwrap();
    let busy = call_async(|cb| client.configure_session(sid, base_cfg, cb));
    assert_eq!(busy, Err(NvModStatus::InvalidArg));

    // 6. stop_recording
    let video = call_async(|cb| client.stop_recording(sid, cb)).unwrap();
    assert_eq!(video.file_path, "/tmp/direct_async_vid.mp4");
    assert!(video.has_audio);
    assert_eq!(video.width, 1920);
    assert_eq!(video.height, 1080);

    client.close_session(sid).unwrap();
}

#[test]
fn memory_backend_session_semantics_and_pixel_format_parity() {
    assert_eq!(
        FramePixelFormat::from(CameraPixelFormatKind::Bgra8),
        FramePixelFormat::Bgra8
    );
    assert_eq!(
        FramePixelFormat::from(CameraPixelFormatKind::Rgba8),
        FramePixelFormat::Rgba8
    );
    assert_eq!(
        FramePixelFormat::from(CameraPixelFormatKind::Nv12),
        FramePixelFormat::Nv12
    );
    assert_eq!(
        FramePixelFormat::from(CameraPixelFormatKind::P010),
        FramePixelFormat::P010
    );
    assert_eq!(
        FramePixelFormat::from(CameraPixelFormatKind::Yuv420_888),
        FramePixelFormat::Yuv420_888
    );

    let mem = MemoryCameraBackend::new();
    let missing_fmt_cfg = CameraSessionConfig {
        device_id: "mem-back-wide".into(),
        position: CameraPosition::Back,
        lens_kind: CameraLensKind::Wide,
        format_id: Some(999),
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
    };
    assert_eq!(mem.open_session(missing_fmt_cfg), Err(ServiceError::NotFound));
    assert_eq!(mem.session_count(), 0);

    // target_fps <= 0.0 honors negotiated FPS constraint instead of falling back to 30.
    let sid = mem
        .open_session(CameraSessionConfig {
            device_id: "mem-back-wide".into(),
            position: CameraPosition::Back,
            lens_kind: CameraLensKind::Wide,
            format_id: None,
            constraints: vec![c_fps(50.0)],
            enable_photo: true,
            enable_video: true,
            enable_audio: false,
            enable_frame_processor: false,
            target_fps: 0.0,
            zoom: 1.0,
            torch: CameraTorchMode::Off,
            stabilization: CameraStabilizationMode::Off,
            active: true,
            enable_hdr: false,
            enable_multi_cam: false,
            photo_quality_prioritization: CameraPhotoQualityPrioritization::Balanced,
            max_photo_dimensions: None,
        })
        .unwrap();
    assert_eq!(mem.session(sid).unwrap().effective_fps, 50.0);
}

#[test]
fn negotiate_nan_inf_duplicate_priority_and_normalized_aspect_tests() {
    // NaN / Inf / inverted fps formats must never beat finite 60fps.
    let weird = vec![
        fmt(1, (1920, 1080), (1920, 1080), (15.0, f32::NAN), CameraPixelFormatKind::Nv12),
        fmt(2, (1920, 1080), (1920, 1080), (15.0, f32::INFINITY), CameraPixelFormatKind::Nv12),
        fmt(3, (1920, 1080), (1920, 1080), (60.0, 30.0), CameraPixelFormatKind::Nv12),
        fmt(4, (1920, 1080), (1920, 1080), (15.0, 60.0), CameraPixelFormatKind::Nv12),
    ];
    assert_eq!(negotiate_format(&weird, &[]).format_id.map(|v| v.0), Some(4));
    assert_eq!(negotiate_format(&weird, &[c_fps(60.0)]).format_id.map(|v| v.0), Some(4));

    // Duplicate constraints: highest-priority (first) valid constraint wins for every kind.
    let full = vec![CameraFormatInfo {
        supports_video_hdr: true,
        supports_photo_hdr: true,
        supports_low_light_boost: true,
        supported_stabilization: vec![
            CameraStabilizationMode::Off,
            CameraStabilizationMode::Cinematic,
        ],
        ..fmt(10, (1920, 1080), (1920, 1080), (15.0, 60.0), CameraPixelFormatKind::Nv12)
    }];
    let res = negotiate_format(
        &full,
        &[
            c_fps(f32::NAN),
            c_fps(-10.0),
            c_fps(50.0),
            c_fps(24.0),
            c_bool(CameraConstraintKind::VideoHdr, true),
            c_bool(CameraConstraintKind::VideoHdr, false),
            c_bool(CameraConstraintKind::PhotoHdr, true),
            c_bool(CameraConstraintKind::PhotoHdr, false),
            c_bool(CameraConstraintKind::LowLightBoost, true),
            c_bool(CameraConstraintKind::LowLightBoost, false),
            c_stab(CameraStabilizationMode::Cinematic),
            c_stab(CameraStabilizationMode::Off),
        ],
    );
    assert_eq!(res.effective_fps, 50.0);
    assert!(res.video_hdr);
    assert!(res.photo_hdr);
    assert!(res.low_light_boost);
    assert_eq!(
        res.effective_stabilization,
        CameraStabilizationMode::Cinematic
    );

    // Normalized aspect ratio: target (100, 100). Both (60, 100) and (140, 100) have identical
    // area_diff (4000) and dim_diff (40), but (140, 100) has distortion 1.4 vs 1.667.
    let aspect_candidates = vec![
        fmt(1, (60, 100), (60, 100), (15.0, 30.0), CameraPixelFormatKind::Nv12),
        fmt(2, (140, 100), (140, 100), (15.0, 30.0), CameraPixelFormatKind::Nv12),
    ];
    assert_eq!(
        negotiate_format(&aspect_candidates, &[c_video(100, 100)]).format_id.map(|v| v.0),
        Some(2)
    );
}

#[test]
fn orientation_ground_truth_directions_and_extreme_aspect_overflow() {
    let approx = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 1e-5 && (a.1 - b.1).abs() < 1e-5;
    let sq_view = (100.0f32, 100.0f32);
    let sq_buf = (100u32, 100u32);

    // 90° CW: (0,0) -> (1,0), (1,0) -> (1,1)
    let r90 = ResolvedPreviewTransform { rotation_deg: 90, mirror_x: false };
    assert!(approx(
        map_sensor_point_to_view((0.0, 0.0), sq_view, sq_buf, CameraResizeMode::Fill, r90).unwrap(),
        (1.0, 0.0)
    ));
    assert!(approx(
        map_sensor_point_to_view((1.0, 0.0), sq_view, sq_buf, CameraResizeMode::Fill, r90).unwrap(),
        (1.0, 1.0)
    ));

    // 180° CW: (0,0) -> (1,1), (1,0) -> (0,1)
    let r180 = ResolvedPreviewTransform { rotation_deg: 180, mirror_x: false };
    assert!(approx(
        map_sensor_point_to_view((0.0, 0.0), sq_view, sq_buf, CameraResizeMode::Fill, r180).unwrap(),
        (1.0, 1.0)
    ));
    assert!(approx(
        map_sensor_point_to_view((1.0, 0.0), sq_view, sq_buf, CameraResizeMode::Fill, r180).unwrap(),
        (0.0, 1.0)
    ));

    // 270° CW: (0,0) -> (0,1), (1,0) -> (0,0)
    let r270 = ResolvedPreviewTransform { rotation_deg: 270, mirror_x: false };
    assert!(approx(
        map_sensor_point_to_view((0.0, 0.0), sq_view, sq_buf, CameraResizeMode::Fill, r270).unwrap(),
        (0.0, 1.0)
    ));
    assert!(approx(
        map_sensor_point_to_view((1.0, 0.0), sq_view, sq_buf, CameraResizeMode::Fill, r270).unwrap(),
        (0.0, 0.0)
    ));

    // mirror_x = true at 90° CW: (0,0) -> (0,0), (1,0) -> (0,1)
    let r90_mir = ResolvedPreviewTransform { rotation_deg: 90, mirror_x: true };
    assert!(approx(
        map_sensor_point_to_view((0.0, 0.0), sq_view, sq_buf, CameraResizeMode::Fill, r90_mir)
            .unwrap(),
        (0.0, 0.0)
    ));
    assert!(approx(
        map_sensor_point_to_view((1.0, 0.0), sq_view, sq_buf, CameraResizeMode::Fill, r90_mir)
            .unwrap(),
        (0.0, 1.0)
    ));

    // Cover cropping: 2:1 buffer in 1:1 view crops 25% off left and right edges.
    let id = ResolvedPreviewTransform { rotation_deg: 0, mirror_x: false };
    assert!(approx(
        map_sensor_point_to_view((0.0, 0.0), (100.0, 100.0), (200, 100), CameraResizeMode::Cover, id)
            .unwrap(),
        (-0.5, 0.0)
    ));
    assert!(approx(
        map_sensor_point_to_view((1.0, 0.0), (100.0, 100.0), (200, 100), CameraResizeMode::Cover, id)
            .unwrap(),
        (1.5, 0.0)
    ));
    assert!(approx(
        map_view_point_to_sensor((0.0, 0.0), (100.0, 100.0), (200, 100), CameraResizeMode::Cover, id)
            .unwrap(),
        (0.25, 0.0)
    ));
    assert!(approx(
        map_view_point_to_sensor((1.0, 0.0), (100.0, 100.0), (200, 100), CameraResizeMode::Cover, id)
            .unwrap(),
        (0.75, 0.0)
    ));

    // Extreme finite aspect ratios must return None instead of producing NaN or Inf.
    for &fit in &[CameraResizeMode::Cover, CameraResizeMode::Contain] {
        assert_eq!(
            map_sensor_point_to_view((0.5, 0.5), (f32::MAX, 1e-30), (1920, 1080), fit, id),
            None
        );
        assert_eq!(
            map_view_point_to_sensor((0.5, 0.5), (1e-30, f32::MAX), (1920, 1080), fit, id),
            None
        );
    }
}

#[test]
fn memory_camera_tracks_owner_surface_routes_events_and_tears_down_per_surface() {
    use nativeview_abi::SurfaceId;

    let mem = Arc::new(MemoryCameraBackend::new());
    let emitted = Arc::new(Mutex::new(Vec::<(SurfaceToken, u32, CameraEvent)>::new()));
    unsafe extern "C" fn capture_emit(
        ctx: *mut core::ffi::c_void,
        target: SurfaceToken,
        service_id: HostServiceId,
        event_id: u32,
        _flags: u32,
        ptr: *const u8,
        len: usize,
    ) -> i32 {
        assert_eq!(service_id, NV_MOD_CAMERA_SERVICE_ID);
        // SAFETY: Direct-FFI emit contract guarantees `(ptr, len)` is readable for the call.
        let bytes = if len == 0 { &[][..] } else { unsafe { core::slice::from_raw_parts(ptr, len) } };
        let ev = CameraEvent::read_direct(event_id, bytes).expect("decode camera event");
        // SAFETY: `ctx` points to `emitted` kept alive for the test's duration.
        let log = unsafe { &*ctx.cast::<Mutex<Vec<(SurfaceToken, u32, CameraEvent)>>>() };
        log.lock().unwrap().push((target, event_id, ev));
        NvModStatus::Ok.as_i32()
    }
    mem.set_event_sink(Some(NvDirectEventSink {
        sink_ctx: Arc::as_ptr(&emitted).cast_mut().cast(),
        emit_fn: Some(capture_emit),
    }));

    let owned_ops = box_camera_backend_host_ops(Arc::clone(&mem));
    let surf_a = SurfaceToken::new(SurfaceId::from_raw_or_null(11), 1);
    let surf_b = SurfaceToken::new(SurfaceId::from_raw_or_null(22), 2);
    let client_a = DirectCameraClient::from_owned_ops(&owned_ops, surf_a).expect("client a");
    let client_b = DirectCameraClient::from_owned_ops(&owned_ops, surf_b).expect("client b");

    let sid_a = Arc::new(Mutex::new(None));
    let sid_a_c = Arc::clone(&sid_a);
    client_a.open_session(CameraSessionConfig::default(), Box::new(move |r| {
        *sid_a_c.lock().unwrap() = Some(r.unwrap());
    }));
    let sid_a = sid_a.lock().unwrap().unwrap();

    let sid_b = Arc::new(Mutex::new(None));
    let sid_b_c = Arc::clone(&sid_b);
    client_b.open_session(CameraSessionConfig::default(), Box::new(move |r| {
        *sid_b_c.lock().unwrap() = Some(r.unwrap());
    }));
    let sid_b = sid_b.lock().unwrap().unwrap();

    assert_eq!(mem.session(sid_a).unwrap().owner_surface, surf_a);
    assert_eq!(mem.session(sid_b).unwrap().owner_surface, surf_b);

    // Per-session mutation emits to session.owner_surface (never SurfaceToken::NULL).
    client_a.set_active(sid_a, false).unwrap();
    client_b.set_active(sid_b, false).unwrap();

    // Teardown of surf_a via the C-ABI ops slot closes ONLY sid_a and leaves sid_b untouched.
    owned_ops.notify_surface_teardown(surf_a);
    assert!(mem.session(sid_a).is_none());
    assert!(mem.session(sid_b).is_some());
    assert_eq!(client_a.set_active(sid_a, true), Err(NvModStatus::NotFound));
    assert_eq!(client_b.set_active(sid_b, true), Ok(()));

    let events = emitted.lock().unwrap();
    assert!(!events.is_empty());
    for (target, _id, ev) in events.iter() {
        assert!(!target.is_null(), "per-session camera event must never target NULL");
        if let CameraEvent::SessionStateChanged { session_id, .. } = ev {
            if *session_id == sid_a {
                assert_eq!(*target, surf_a);
            } else if *session_id == sid_b {
                assert_eq!(*target, surf_b);
            }
        }
    }
    assert!(events.iter().any(|(t, _, ev)| {
        *t == surf_a && matches!(ev, CameraEvent::SessionStateChanged { session_id, state: CameraSessionState::Closed } if *session_id == sid_a)
    }));
    mem.set_event_sink(None);
}

#[test]
fn memory_camera_rejects_raw_photo_on_front_camera_without_raw_support() {
    let mem = MemoryCameraBackend::new();
    let front_sid = mem
        .open_session(CameraSessionConfig {
            device_id: "mem-front-wide".into(),
            position: CameraPosition::Front,
            lens_kind: CameraLensKind::Wide,
            ..CameraSessionConfig::default()
        })
        .expect("open front session");
    for fmt in [
        PhotoCaptureFormat::RawDng,
        PhotoCaptureFormat::AppleProRaw,
        PhotoCaptureFormat::RawPlusJpeg,
    ] {
        let err = mem
            .take_photo(
                front_sid,
                PhotoCaptureOptions {
                    format: fmt,
                    ..PhotoCaptureOptions::default()
                },
            )
            .unwrap_err();
        assert_eq!(err, ServiceError::Unsupported, "front camera must reject {fmt:?}");
    }
    let back_sid = mem
        .open_session(CameraSessionConfig {
            device_id: "mem-back-wide".into(),
            position: CameraPosition::Back,
            lens_kind: CameraLensKind::Wide,
            ..CameraSessionConfig::default()
        })
        .expect("open back session");
    let raw_photo = mem
        .take_photo(
            back_sid,
            PhotoCaptureOptions {
                format: PhotoCaptureFormat::RawPlusJpeg,
                ..PhotoCaptureOptions::default()
            },
        )
        .expect("back camera must allow RAW+JPEG");
    assert!(raw_photo.raw_file_path.as_deref().is_some_and(|p| p.ends_with(".dng")));
}

#[test]
fn supported_photo_dimensions_negotiation_max_photo_dims_and_prioritization() {
    // 1. PhotoResolution matches discrete supported_photo_dimensions tiers (not just max photo_width/height).
    let f1 = CameraFormatInfo {
        supported_photo_dimensions: vec![
            CameraDimensions { width: 1920, height: 1080 },
            CameraDimensions { width: 3024, height: 2268 },
            CameraDimensions { width: 4032, height: 3024 },
        ],
        ..fmt(1, (4032, 3024), (1920, 1080), (15.0, 60.0), CameraPixelFormatKind::Nv12)
    };
    let f2 = CameraFormatInfo {
        supported_photo_dimensions: vec![
            CameraDimensions { width: 1920, height: 1080 },
            CameraDimensions { width: 4032, height: 3024 },
        ],
        ..fmt(2, (4032, 3024), (3840, 2160), (24.0, 60.0), CameraPixelFormatKind::P010)
    };
    let neg = negotiate_format(&[f2.clone(), f1.clone()], &[c_photo(3024, 2268)]);
    assert_eq!(neg.format_id.map(|v| v.0), Some(1));
    assert!(neg.warnings.is_empty(), "exact tier match must emit 0 warnings");

    // 2. resolve_max_photo_dimensions snaps down to largest fitting tier, falls back to min tier, or max tier.
    assert_eq!(
        resolve_max_photo_dimensions(&f1, Some(CameraDimensions { width: 3500, height: 2500 }), &[]),
        Some(CameraDimensions { width: 3024, height: 2268 })
    );
    assert_eq!(
        resolve_max_photo_dimensions(&f1, Some(CameraDimensions { width: 640, height: 480 }), &[]),
        Some(CameraDimensions { width: 1920, height: 1080 })
    );
    assert_eq!(
        resolve_max_photo_dimensions(&f1, None, &[c_photo(3024, 2268)]),
        Some(CameraDimensions { width: 3024, height: 2268 })
    );
    assert_eq!(
        resolve_max_photo_dimensions(&f1, None, &[]),
        Some(CameraDimensions { width: 4032, height: 3024 })
    );

    // 3. MemoryCameraBackend rejects zero max_photo_dimensions and applies prioritization + snapped still dims.
    let mem = MemoryCameraBackend::new();
    let bad = CameraSessionConfig {
        max_photo_dimensions: Some(CameraDimensions { width: 0, height: 1080 }),
        ..CameraSessionConfig::default()
    };
    assert!(matches!(mem.open_session(bad), Err(ServiceError::InvalidArg(_))));

    let sid = mem
        .open_session(CameraSessionConfig {
            device_id: "mem-back-wide".into(),
            format_id: Some(1),
            photo_quality_prioritization: CameraPhotoQualityPrioritization::Quality,
            max_photo_dimensions: Some(CameraDimensions { width: 3024, height: 2268 }),
            ..CameraSessionConfig::default()
        })
        .expect("open session");
    let snap = mem.session(sid).unwrap();
    assert_eq!(snap.photo_quality_prioritization, CameraPhotoQualityPrioritization::Quality);
    assert_eq!(snap.photo_width, 3024);
    assert_eq!(snap.photo_height, 2268);
    let shot = mem.take_photo(sid, PhotoCaptureOptions::default()).unwrap();
    assert_eq!((shot.width, shot.height), (3024, 2268));

    // configure_session also rejects zero max_photo_dimensions without mutating active session.
    let bad_reconf = CameraSessionConfig {
        device_id: "mem-back-wide".into(),
        max_photo_dimensions: Some(CameraDimensions { width: 1920, height: 0 }),
        ..CameraSessionConfig::default()
    };
    assert!(matches!(
        mem.configure_session(sid, bad_reconf),
        Err(ServiceError::InvalidArg(_))
    ));
    let still_snap = mem.session(sid).unwrap();
    assert_eq!((still_snap.photo_width, still_snap.photo_height), (3024, 2268));
}

#[test]
fn memory_camera_take_snapshot_validates_state_rejects_raw_and_strips_exif() {
    assert_eq!(nativeview_camera::normalize_snapshot_quality(0), nativeview_camera::DEFAULT_SNAPSHOT_QUALITY);
    assert_eq!(nativeview_camera::normalize_snapshot_quality(85), 85);
    assert_eq!(nativeview_camera::normalize_snapshot_quality(255), 100);

    let mem = Arc::new(MemoryCameraBackend::new());
    let front_sid = mem
        .open_session(CameraSessionConfig {
            device_id: "mem-front-truedepth".into(),
            position: CameraPosition::Front,
            lens_kind: CameraLensKind::TrueDepth,
            active: true,
            ..CameraSessionConfig::default()
        })
        .expect("open active front session");

    // Active front session returns zero-EXIF snapshot preserving dimensions, orientation, mirroring.
    let snap = mem
        .take_snapshot(
            front_sid,
            nativeview_camera::SnapshotOptions {
                quality: 0,
                output_path: Some("/tmp/mem_snap.jpg".into()),
                format: PhotoCaptureFormat::Jpeg,
            },
        )
        .expect("take_snapshot must succeed on active session");
    assert_eq!(snap.file_path, "/tmp/mem_snap.jpg");
    assert_eq!(snap.width, 1920);
    assert_eq!(snap.height, 1080);
    assert_eq!(snap.orientation_deg, 270);
    assert!(snap.is_mirrored);
    assert!(snap.raw_file_path.is_none());
    assert_eq!(snap.iso, 0.0);
    assert_eq!(snap.exposure_duration_ns, 0);
    assert_eq!(snap.aperture_f_number, 0.0);
    assert_eq!(snap.focal_length_mm, 0.0);

    // HEIF snapshot auto-path uses `.heic`.
    let heif_snap = mem
        .take_snapshot(
            front_sid,
            nativeview_camera::SnapshotOptions {
                quality: 90,
                output_path: None,
                format: PhotoCaptureFormat::Heif,
            },
        )
        .expect("HEIF snapshot must succeed");
    assert!(heif_snap.file_path.ends_with(".heic"));

    // RAW / ProRAW / RAW+JPEG are rejected with Unsupported.
    for fmt in [
        PhotoCaptureFormat::RawDng,
        PhotoCaptureFormat::AppleProRaw,
        PhotoCaptureFormat::RawPlusJpeg,
    ] {
        assert_eq!(
            mem.take_snapshot(
                front_sid,
                nativeview_camera::SnapshotOptions {
                    quality: 85,
                    output_path: None,
                    format: fmt,
                },
            ),
            Err(ServiceError::Unsupported)
        );
    }

    // Direct-FFI client roundtrip succeeds on active session.
    let owned = nativeview_camera::box_camera_backend_host_ops(Arc::clone(&mem) as _);
    let client = nativeview_camera::DirectCameraClient::from_owned_ops(&owned, nativeview_abi::SurfaceToken::NULL)
        .expect("direct camera client");
    let direct_out = Arc::new(std::sync::Mutex::new(None));
    let direct_cb = Arc::clone(&direct_out);
    let _ = client.take_snapshot(
        front_sid,
        nativeview_camera::SnapshotOptions {
            quality: 80,
            output_path: Some("/tmp/direct_snap.jpg".into()),
            format: PhotoCaptureFormat::Jpeg,
        },
        Box::new(move |res| {
            *direct_cb.lock().unwrap() = Some(res);
        }),
    );
    let direct_photo = direct_out.lock().unwrap().take().unwrap().unwrap();
    assert_eq!(direct_photo.file_path, "/tmp/direct_snap.jpg");
    assert_eq!(direct_photo.iso, 0.0);

    // Paused session -> InvalidArg; unknown session -> NotFound.
    mem.set_active(front_sid, false).expect("pause session");
    assert!(matches!(
        mem.take_snapshot(
            front_sid,
            nativeview_camera::SnapshotOptions {
                quality: 85,
                output_path: None,
                format: PhotoCaptureFormat::Jpeg,
            },
        ),
        Err(ServiceError::InvalidArg(_))
    ));
    assert_eq!(
        mem.take_snapshot(
            9999,
            nativeview_camera::SnapshotOptions {
                quality: 85,
                output_path: None,
                format: PhotoCaptureFormat::Jpeg,
            },
        ),
        Err(ServiceError::NotFound)
    );
}

#[test]
fn memory_camera_video_effects_roundtrip_clamping_and_errors() {
    use nativeview_camera::{CameraReactionKind, CameraVideoEffectKind};
    let mem = MemoryCameraBackend::new();

    // Default state: Center Stage off, unknown session fails with NotFound.
    let initial = mem.get_video_effects(0).unwrap();
    assert!(!initial.center_stage_enabled);
    assert_eq!(mem.get_video_effects(9999), Err(ServiceError::NotFound));
    assert!(matches!(
        mem.perform_reaction(0, CameraReactionKind::Heart),
        Err(ServiceError::InvalidArg(_))
    ));
    assert_eq!(
        mem.perform_reaction(9999, CameraReactionKind::Heart),
        Err(ServiceError::NotFound)
    );

    // Toggle all 6 effects and check intensity clamping + NaN/Inf/unsupported errors.
    for eff in [
        CameraVideoEffectKind::CenterStage,
        CameraVideoEffectKind::Portrait,
        CameraVideoEffectKind::StudioLight,
        CameraVideoEffectKind::BackgroundReplacement,
        CameraVideoEffectKind::Reactions,
        CameraVideoEffectKind::ReactionGestures,
    ] {
        mem.set_video_effect_enabled(0, eff, true).unwrap();
    }
    mem.set_video_effect_intensity(0, CameraVideoEffectKind::Portrait, 0.5).unwrap();
    assert_eq!(mem.get_video_effects(0).unwrap().portrait_aperture, 2.0);
    mem.set_video_effect_intensity(0, CameraVideoEffectKind::Portrait, 9.0).unwrap();
    assert_eq!(mem.get_video_effects(0).unwrap().portrait_aperture, 4.0);
    mem.set_video_effect_intensity(0, CameraVideoEffectKind::StudioLight, 1.5).unwrap();
    assert_eq!(mem.get_video_effects(0).unwrap().studio_light_intensity, 1.0);
    assert!(matches!(
        mem.set_video_effect_intensity(0, CameraVideoEffectKind::Portrait, f32::NAN),
        Err(ServiceError::InvalidArg(_))
    ));
    assert!(matches!(
        mem.set_video_effect_intensity(0, CameraVideoEffectKind::StudioLight, f32::INFINITY),
        Err(ServiceError::InvalidArg(_))
    ));
    assert_eq!(
        mem.set_video_effect_intensity(0, CameraVideoEffectKind::CenterStage, 0.5),
        Err(ServiceError::Unsupported)
    );

    mem.set_background_replacement_url(0, "file:///tmp/studio.png").unwrap();
    assert_eq!(mem.get_video_effects(0).unwrap().background_replacement_url, "file:///tmp/studio.png");

    // Live session reactions: paused -> InvalidArg, reactions disabled -> Unsupported, active -> Ok.
    let sid = mem.open_session(CameraSessionConfig { active: true, ..Default::default() }).unwrap();
    mem.perform_reaction(sid, CameraReactionKind::Fireworks).unwrap();
    assert_eq!(mem.last_reaction(), Some(CameraReactionKind::Fireworks));
    mem.set_video_effect_enabled(sid, CameraVideoEffectKind::Reactions, false).unwrap();
    assert_eq!(mem.perform_reaction(sid, CameraReactionKind::Heart), Err(ServiceError::Unsupported));
    mem.set_video_effect_enabled(sid, CameraVideoEffectKind::Reactions, true).unwrap();
    mem.set_active(sid, false).unwrap();
    assert!(matches!(
        mem.perform_reaction(sid, CameraReactionKind::Heart),
        Err(ServiceError::InvalidArg(_))
    ));

    mem.show_system_video_effects_ui().unwrap();
    assert_eq!(mem.system_effects_ui_opens(), 1);
}
