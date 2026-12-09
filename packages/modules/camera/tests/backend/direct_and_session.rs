use super::*;

#[test]
fn direct_camera_client_and_memory_backend_full_roundtrip_and_events() {
    let mem = Arc::new(MemoryCameraBackend::new());
    let owned_ops = box_camera_host_ops(Arc::clone(&mem));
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


#[test]
fn direct_camera_client_async_wire_roundtrip_all_six_methods() {
    let mem = Arc::new(MemoryCameraBackend::new());
    mem.set_permission(
        CameraPermissionState::NotDetermined,
        CameraPermissionState::NotDetermined,
    );
    let owned_ops = box_camera_host_ops(Arc::clone(&mem));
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

