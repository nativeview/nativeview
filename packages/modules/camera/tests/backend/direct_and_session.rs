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
            constraints: vec![c_video(3840, 2160), c_fps(60.0)],
            enable_photo: true,
            enable_video: true,
            enable_audio: true,
            target_fps: 60.0,
            zoom: 2.0,
            stabilization: CameraStabilizationMode::Standard,
            active: true,
            enable_hdr: true,
            ..CameraSessionConfig::default()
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
        constraints: vec![c_video(3840, 2160), c_fps(60.0)],
        enable_photo: true,
        enable_video: true,
        enable_audio: true,
        zoom: 2.0,
        stabilization: CameraStabilizationMode::Standard,
        active: true,
        ..CameraSessionConfig::default()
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
        format_id: Some(999),
        enable_photo: true,
        enable_video: true,
        target_fps: 30.0,
        zoom: 1.0,
        active: true,
        ..CameraSessionConfig::default()
    };
    assert_eq!(mem.open_session(missing_fmt_cfg), Err(ServiceError::NotFound));
    assert_eq!(mem.session_count(), 0);

    // target_fps <= 0.0 honors negotiated FPS constraint instead of falling back to 30.
    let sid = mem
        .open_session(CameraSessionConfig {
            device_id: "mem-back-wide".into(),
            constraints: vec![c_fps(50.0)],
            enable_photo: true,
            enable_video: true,
            zoom: 1.0,
            active: true,
            ..CameraSessionConfig::default()
        })
        .unwrap();
    assert_eq!(mem.session(sid).unwrap().effective_fps, 50.0);
}

#[test]
fn memory_and_native_camera_barcode_detection_pipeline_end_to_end() {
    use std::ffi::c_void;
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::Duration;

    use nativeview_abi::{HostServiceId, NvDirectEventSink, NvModStatus, SurfaceId, SurfaceToken};
    use nativeview_camera::{
        BarcodeDetected, BarcodeFormat, BarcodeScanConfig, CameraEvent, NativeCamera,
        EVENT_BARCODE_DETECTED, NV_MOD_CAMERA_SERVICE_ID,
    };

    #[derive(Default)]
    struct SinkLog {
        events: Mutex<Vec<(SurfaceToken, u32, CameraEvent)>>,
        cv: Condvar,
    }

    unsafe extern "C" fn collect_event(
        ctx: *mut c_void,
        target: SurfaceToken,
        service_id: HostServiceId,
        event_id: u32,
        _flags: u32,
        ptr: *const u8,
        len: usize,
    ) -> i32 {
        // SAFETY: `ctx` points to the live `Arc<SinkLog>` kept alive for the test.
        let log = unsafe { &*(ctx as *const SinkLog) };
        if service_id == NV_MOD_CAMERA_SERVICE_ID {
            let bytes = if ptr.is_null() || len == 0 {
                &[][..]
            } else {
                // SAFETY: `ptr..ptr+len` is valid for this synchronous direct-event callback.
                unsafe { std::slice::from_raw_parts(ptr, len) }
            };
            if let Some(ev) = CameraEvent::read_direct(event_id, bytes) {
                log.events.lock().unwrap().push((target, event_id, ev));
                log.cv.notify_all();
            }
        }
        NvModStatus::Ok.as_i32()
    }

    let log = Arc::new(SinkLog::default());
    let sink = NvDirectEventSink {
        sink_ctx: Arc::as_ptr(&log) as *mut c_void,
        emit_fn: Some(collect_event),
    };
    let surf = SurfaceToken::new(SurfaceId::from_raw_or_null(7), 2);

    // 1. MemoryCameraBackend stores BarcodeScanConfig and emits BarcodeDetected.
    let mem = MemoryCameraBackend::new();
    mem.set_event_sink(Some(sink));
    let sid = mem
        .open_session_for_surface(
            surf,
            CameraSessionConfig {
                active: true,
                barcode_scan: BarcodeScanConfig {
                    enabled: true,
                    formats: vec![BarcodeFormat::Qr],
                    throttle_ms: 250,
                },
                ..CameraSessionConfig::default()
            },
        )
        .unwrap();
    assert!(mem.session(sid).unwrap().barcode_scan.enabled);
    mem.emit_barcode_detected(BarcodeDetected {
        session_id: sid,
        format: BarcodeFormat::Qr,
        value: "https://nativeview.org/docs/modules/camera".into(),
        x: 0.2,
        y: 0.3,
        width: 0.4,
        height: 0.5,
    })
    .unwrap();
    {
        let evs = log.events.lock().unwrap();
        let bc = evs
            .iter()
            .find(|(_, id, _)| *id == EVENT_BARCODE_DETECTED)
            .expect("expected memory barcode_detected event");
        assert_eq!(bc.0, surf);
        assert_eq!(
            bc.2,
            CameraEvent::BarcodeDetected(BarcodeDetected {
                session_id: sid,
                format: BarcodeFormat::Qr,
                value: "https://nativeview.org/docs/modules/camera".into(),
                x: 0.2,
                y: 0.3,
                width: 0.4,
                height: 0.5,
            })
        );
    }
    mem.set_event_sink(None);
    log.events.lock().unwrap().clear();

    // 2. NativeCamera decodes a real QR bitmap from an NV12 FrameLease off-UI-thread and emits
    //    EVENT_BARCODE_DETECTED over NvDirectEventSink.
    let payload = "nv://pair?host=192.168.1.5&quic=8091&wss=8092&token=abc";
    let lease = make_qr_nv12_frame(payload, 9, 1);

    let native = NativeCamera::new();
    native.set_event_sink(Some(sink));
    native.configure_barcode_scan(
        9,
        surf,
        BarcodeScanConfig {
            enabled: true,
            formats: vec![BarcodeFormat::Qr],
            throttle_ms: 500,
        },
    );
    assert!(native.dispatch_frame(9, lease));

    let guard = log.events.lock().unwrap();
    let (guard, _) = log
        .cv
        .wait_timeout_while(guard, Duration::from_secs(5), |v| {
            !v.iter().any(|(_, id, _)| *id == EVENT_BARCODE_DETECTED)
        })
        .unwrap();
    let hit = guard
        .iter()
        .find_map(|(t, id, ev)| {
            if *id == EVENT_BARCODE_DETECTED
                && let CameraEvent::BarcodeDetected(b) = ev
            {
                return Some((*t, b.clone()));
            }
            None
        })
        .expect("expected NativeCamera worker to decode QR and emit BarcodeDetected");
    assert_eq!(hit.0, surf);
    assert_eq!(hit.1.session_id, 9);
    assert_eq!(hit.1.format, BarcodeFormat::Qr);
    assert_eq!(hit.1.value, payload);
    assert!(hit.1.width > 0.3 && hit.1.height > 0.3);
    drop(guard);
    native.set_event_sink(None);
}

#[test]
fn native_camera_barcode_worker_format_filter_throttle_drop_oldest_and_sink_drain() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    use nativeview_abi::{SurfaceId, SurfaceToken};
    use nativeview_camera::{BarcodeFormat, BarcodeScanConfig, NativeCamera};

    let state = BarcodeGateSink::new();
    let sink = state.as_sink();
    let surf = SurfaceToken::new(SurfaceId::from_raw_or_null(11), 1);
    let native = NativeCamera::new();
    *state.native_slot.lock().unwrap() = Some(native.clone());
    native.set_event_sink(Some(sink));

    // 1. Format filter: non-QR formats skip QR decoding completely.
    native.configure_barcode_scan(
        1,
        surf,
        BarcodeScanConfig { enabled: true, formats: vec![BarcodeFormat::Ean13], throttle_ms: 1 },
    );
    assert!(native.dispatch_frame(1, make_qr_nv12_frame("skip-me", 1, 1)));
    std::thread::sleep(Duration::from_millis(40));
    assert!(state.inner.lock().unwrap().values.is_empty());

    // 2. Throttle suppresses immediate duplicate QR detections.
    native.configure_barcode_scan(
        1,
        surf,
        BarcodeScanConfig { enabled: true, formats: vec![BarcodeFormat::Qr], throttle_ms: 500 },
    );
    let qr_a = make_qr_nv12_frame("throttle-qr", 1, 2);
    assert!(native.dispatch_frame(1, qr_a.clone()));
    {
        let g = state.inner.lock().unwrap();
        let (g, _) = state.cv.wait_timeout_while(g, Duration::from_secs(5), |s| s.values.is_empty()).unwrap();
        assert_eq!(g.values.as_slice(), &["throttle-qr"]);
    }
    assert!(native.dispatch_frame(1, qr_a));
    std::thread::sleep(Duration::from_millis(50));
    {
        let mut g = state.inner.lock().unwrap();
        assert_eq!(g.values.len(), 1);
        g.values.clear();
    }

    // 3. Drop-oldest single-frame slot + set_event_sink drain while callback is in flight.
    native.configure_barcode_scan(
        1,
        surf,
        BarcodeScanConfig { enabled: true, formats: vec![BarcodeFormat::Qr], throttle_ms: 1 },
    );
    state.block_first.store(true, Ordering::Release);
    assert!(native.dispatch_frame(1, make_qr_nv12_frame("qr-1", 1, 3)));
    {
        let g = state.inner.lock().unwrap();
        let (g, _) = state.cv.wait_timeout_while(g, Duration::from_secs(5), |s| !s.entered_first).unwrap();
        assert!(g.entered_first, "worker must enter blocked callback");
    }
    // Overwrite pending slot multiple times while worker is blocked; only qr-4 survives.
    assert!(native.dispatch_frame(1, make_qr_nv12_frame("qr-2", 1, 4)));
    assert!(native.dispatch_frame(1, make_qr_nv12_frame("qr-3", 1, 5)));
    assert!(native.dispatch_frame(1, make_qr_nv12_frame("qr-4", 1, 6)));
    std::thread::sleep(Duration::from_millis(5));
    {
        let mut g = state.inner.lock().unwrap();
        g.release_first = true;
        state.cv.notify_all();
    }
    {
        let g = state.inner.lock().unwrap();
        let (g, _) = state.cv.wait_timeout_while(g, Duration::from_secs(5), |s| s.values.len() < 2).unwrap();
        assert_eq!(g.values.as_slice(), &["qr-1", "qr-4"]);
    }

    // 4. set_event_sink(None) from another thread drains an in-flight emission before returning.
    {
        let mut g = state.inner.lock().unwrap();
        g.entered_first = false;
        g.release_first = false;
    }
    state.block_first.store(true, Ordering::Release);
    std::thread::sleep(Duration::from_millis(5));
    assert!(native.dispatch_frame(1, make_qr_nv12_frame("drain-me", 1, 7)));
    {
        let g = state.inner.lock().unwrap();
        let (g, _) = state.cv.wait_timeout_while(g, Duration::from_secs(5), |s| !s.entered_first).unwrap();
        assert!(g.entered_first);
    }
    let cleared = Arc::new(AtomicBool::new(false));
    let cleared_c = Arc::clone(&cleared);
    let cam_c = native.clone();
    let drain_thread = std::thread::spawn(move || {
        cam_c.set_event_sink(None);
        cleared_c.store(true, Ordering::Release);
    });
    std::thread::sleep(Duration::from_millis(30));
    assert!(!cleared.load(Ordering::Acquire), "set_event_sink must wait for in-flight emit");
    {
        let mut g = state.inner.lock().unwrap();
        g.release_first = true;
        state.cv.notify_all();
    }
    drain_thread.join().unwrap();
    assert!(cleared.load(Ordering::Acquire));

    // 5. Reentrant set_event_sink(None) from inside the worker callback does not deadlock.
    native.set_event_sink(Some(sink));
    state.clear_reentrantly.store(true, Ordering::Release);
    std::thread::sleep(Duration::from_millis(5));
    assert!(native.dispatch_frame(1, make_qr_nv12_frame("reentrant-clear", 1, 8)));
    {
        let g = state.inner.lock().unwrap();
        let (g, _) = state
            .cv
            .wait_timeout_while(g, Duration::from_secs(5), |s| {
                !s.values.iter().any(|v| v == "reentrant-clear")
            })
            .unwrap();
        assert!(g.values.iter().any(|v| v == "reentrant-clear"));
    }
    native.set_event_sink(None);
}

