//! Unit & integration tests for `nativeview-camera-web`: `CameraWebSystem` SSR/mirror/fit emission,
//! dirty-word zero-alloc commits, error mapping, device/format parsing, Direct-FFI ops boxing,
//! frame-pipeline observer delivery, and multi-instance isolation.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{EventSet, NvModStatus, SurfaceToken};
use nativeview_backend_web::{WebBackend, WebStoreRenderer};
use nativeview_camera::spec::{
    CameraAsyncBackend as GeneratedCameraAsyncBackend, CameraBackend as GeneratedCameraBackend,
};
use nativeview_camera::{
    box_camera_host_ops, CameraConstraint, CameraConstraintKind, CameraDimensions,
    CameraFlashMode, CameraLensKind, CameraMirrorMode, CameraOrientationLock,
    CameraPhotoQualityPrioritization, CameraPosition, CameraPreviewEvent, CameraPreviewTable,
    CameraResizeMode, CameraSessionConfig, CameraSessionState, CameraStabilizationMode,
    CameraTorchMode, CameraWhiteBalanceMode, DirectCameraClient, PhotoCaptureFormat,
    PhotoCaptureOptions, RecordingOptions,
};
use nativeview_camera_web::{
    default_browser_formats, map_web_camera_error_name, parse_enumerated_devices,
    resolve_web_session_targets, CameraWebSystem, WebCamera, WebSessionMeta,
};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

nativeview_test_support::install_counting_allocator!();

fn sample_meta(session_id: u32) -> WebSessionMeta {
    sample_meta_for(session_id, SurfaceToken::NULL)
}

fn sample_meta_for(session_id: u32, owner_surface: SurfaceToken) -> WebSessionMeta {
    WebSessionMeta {
        session_id,
        owner_surface,
        device_id: "dev-1".into(),
        position: CameraPosition::Front,
        width: 1280,
        height: 720,
        fps: 60.0,
        is_front: true,
        has_torch: false,
        min_zoom: 1.0,
        max_zoom: 2.0,
        min_ev: -2.0,
        max_ev: 2.0,
        active: true,
        state: CameraSessionState::Active,
        enable_frame_processor: true,
    }
}

fn sample_config() -> CameraSessionConfig {
    CameraSessionConfig {
        device_id: String::new(),
        position: CameraPosition::Front,
        lens_kind: CameraLensKind::Wide,
        format_id: None,
        constraints: Vec::new(),
        enable_photo: true,
        enable_video: true,
        enable_audio: false,
        enable_frame_processor: true,
        target_fps: 30.0,
        zoom: 1.0,
        torch: CameraTorchMode::Off,
        stabilization: CameraStabilizationMode::Off,
        active: true,
        enable_hdr: false,
        enable_multi_cam: false,
        photo_quality_prioritization: CameraPhotoQualityPrioritization::Balanced,
        max_photo_dimensions: None,
    }
}

#[test]
fn camera_web_system_renders_slim_presentation_attrs_and_inline_css() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    tx.edit::<CameraPreviewTable>(n)
        .session_id(7)
        .fit(CameraResizeMode::Contain)
        .mirror(CameraMirrorMode::Always)
        .orientation_lock(CameraOrientationLock::Portrait);
    tx.set_children(NodeId::ROOT, &[n]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    web.table_registry_mut().register(CameraWebSystem::new());
    let html = web.render_html(&store);
    assert!(html.contains("<video"), "expected <video> tag: {html}");
    assert!(html.contains("data-nv-camera=\"1\""), "{html}");
    assert!(html.contains("data-nv-camera-session=\"7\""), "{html}");
    assert!(html.contains("data-nv-camera-fit=\"contain\""), "{html}");
    assert!(html.contains("data-nv-camera-mirror=\"always\""), "{html}");
    assert!(html.contains("object-fit:contain;"), "{html}");
    assert!(html.contains("scale:-1 1;"), "{html}");
}

#[test]
fn camera_web_system_commit_node_dirty_words_and_zero_alloc() {
    assert_counts_only_this_thread();
    let (len, positive_allocs) = count_allocs(|| {
        let v = std::hint::black_box(vec![0xA5u8; 64]);
        v.len()
    });
    assert_eq!(len, 64);
    assert!(
        positive_allocs > 0,
        "positive control must observe heap allocation"
    );

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let n = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.edit::<CameraPreviewTable>(n)
            .session_id(100)
            .fit(CameraResizeMode::Cover)
            .mirror(CameraMirrorMode::Always)
            .orientation_lock(CameraOrientationLock::Auto);
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };

    let mut renderer = WebStoreRenderer::new().with_table_system(CameraWebSystem::new());
    renderer.commit(&store, &changes).unwrap();
    assert_eq!(
        renderer.plugin_inline_css(n),
        Some("object-fit:cover;scale:-1 1;")
    );

    // 1. Events-only word change (Word 0) must skip attr/CSS writes with 0 allocations.
    {
        let mut tx = store.tx();
        tx.set(
            n,
            CameraPreviewTable::LISTENERS,
            EventSet::EMPTY.with(CameraPreviewEvent::Ready),
        );
        tx.commit_into(&mut changes);
    }
    let (res, event_only_allocs) = count_allocs(|| renderer.commit(&store, &changes));
    res.unwrap();
    assert_eq!(
        event_only_allocs, 0,
        "events-only CameraPreviewTable commit must allocate 0 bytes"
    );

    // 2. Session-only word change (Word 1) with non-Auto mirror must skip inline CSS + static
    //    attrs and update `data-nv-camera-session` in place with 0 allocations.
    {
        let mut tx = store.tx();
        tx.edit::<CameraPreviewTable>(n).session_id(101);
        tx.commit_into(&mut changes);
    }
    let (res, session_only_allocs) = count_allocs(|| renderer.commit(&store, &changes));
    res.unwrap();
    assert_eq!(
        session_only_allocs, 0,
        "steady-state session_id-only commit must allocate 0 bytes"
    );
    assert!(renderer
        .plugin_attrs(n)
        .iter()
        .any(|(k, v)| k == "data-nv-camera-session" && v == "101"));

    // 3. Style word change (Word 2) updates fit/mirror attrs and static inline CSS lookup.
    {
        let mut tx = store.tx();
        tx.edit::<CameraPreviewTable>(n)
            .fit(CameraResizeMode::Contain)
            .mirror(CameraMirrorMode::Never);
        tx.commit_into(&mut changes);
    }
    renderer.commit(&store, &changes).unwrap();
    assert_eq!(renderer.plugin_inline_css(n), Some("object-fit:contain;"));

    // 4. Setting `ImageSampling::Nearest` emits `image-rendering:pixelated;`; other modes omit it.
    {
        let mut tx = store.tx();
        tx.edit::<CameraPreviewTable>(n)
            .sampling(nativeview_camera::ImageSampling::Nearest);
        tx.commit_into(&mut changes);
    }
    renderer.commit(&store, &changes).unwrap();
    assert_eq!(
        renderer.plugin_inline_css(n),
        Some("object-fit:contain;image-rendering:pixelated;")
    );
    {
        let mut tx = store.tx();
        tx.edit::<CameraPreviewTable>(n)
            .sampling(nativeview_camera::ImageSampling::High);
        tx.commit_into(&mut changes);
    }
    renderer.commit(&store, &changes).unwrap();
    assert_eq!(renderer.plugin_inline_css(n), Some("object-fit:contain;"));
}

#[test]
fn error_mapping_device_parsing_observer_and_direct_ops_roundtrip() {
    assert_eq!(
        map_web_camera_error_name("NotAllowedError"),
        NvModStatus::PermissionDenied
    );
    assert_eq!(
        map_web_camera_error_name("SecurityError"),
        NvModStatus::PermissionDenied
    );
    assert_eq!(
        map_web_camera_error_name("NotFoundError"),
        NvModStatus::NotFound
    );
    assert_eq!(
        map_web_camera_error_name("OverconstrainedError"),
        NvModStatus::InvalidArg
    );
    assert_eq!(
        map_web_camera_error_name("NotSupportedError"),
        NvModStatus::Unsupported
    );
    assert_eq!(
        map_web_camera_error_name("AbortError"),
        NvModStatus::Cancelled
    );
    assert_eq!(
        map_web_camera_error_name("UnknownError"),
        NvModStatus::IoError
    );

    let parsed = parse_enumerated_devices(
        "dev-1\tFaceTime HD\t1\ndev-2\tBack Camera\t0\ndev-3\tfake_device_0\t2\n",
    );
    assert_eq!(parsed.len(), 3);
    assert_eq!(parsed[0].position, CameraPosition::Front);
    assert_eq!(parsed[1].position, CameraPosition::Back);
    assert_eq!(parsed[2].position, CameraPosition::External);

    let meta = sample_meta(1);
    let fmts = default_browser_formats(Some(&meta));
    assert_eq!(fmts.len(), 3);
    assert_eq!(fmts[0].format_id, 10);
    assert_eq!(fmts[1].format_id, 11);
    assert_eq!(fmts[1].video_width, 1280);
    assert_eq!(fmts[1].max_fps, 60.0);
    assert_eq!(
        fmts[1].supported_photo_dimensions,
        vec![CameraDimensions {
            width: 1280,
            height: 720
        }]
    );

    // Unconstrained web targets default to 1080p ideal, explicit format_id resolves or fails with
    // NotFound, and zero max_photo_dimensions is rejected with InvalidArg.
    let def_targets = resolve_web_session_targets(&sample_config(), None).unwrap();
    assert_eq!((def_targets.video_w, def_targets.video_h), (1920, 1080));
    let mut cfg_720 = sample_config();
    cfg_720.format_id = Some(11);
    let t720 = resolve_web_session_targets(&cfg_720, Some(&meta)).unwrap();
    assert_eq!((t720.video_w, t720.video_h), (1280, 720));
    let mut cfg_missing = sample_config();
    cfg_missing.format_id = Some(999);
    assert_eq!(
        resolve_web_session_targets(&cfg_missing, Some(&meta)),
        Err(NvModStatus::NotFound)
    );
    let mut cfg_zero = sample_config();
    cfg_zero.max_photo_dimensions = Some(CameraDimensions {
        width: 0,
        height: 1080,
    });
    assert_eq!(
        resolve_web_session_targets(&cfg_zero, None),
        Err(NvModStatus::InvalidArg)
    );
    let mut cfg_photo_constraint = sample_config();
    cfg_photo_constraint.constraints.push(CameraConstraint {
        kind: CameraConstraintKind::PhotoResolution,
        target_width: 2560,
        target_height: 1440,
        target_fps: 0.0,
        target_bool: false,
        stabilization: nativeview_camera::CameraStabilizationMode::Off,
    });
    let tphoto = resolve_web_session_targets(&cfg_photo_constraint, None).unwrap();
    assert_eq!((tphoto.max_photo_w, tphoto.max_photo_h), (2560, 1440));

    // Direct-FFI boxing + validation checks + frame observer delivery.
    let cam = Arc::new(WebCamera::headless());
    let observed = Arc::new(AtomicU64::new(0));
    let observed_c = Arc::clone(&observed);
    cam.set_frame_observer(
        1,
        Some(Arc::new(move |st| {
            observed_c.store(st.frame_seq, Ordering::Relaxed);
        })),
    );
    cam.record_frame_tick(1, 640, 480, 1_000_000);
    cam.record_frame_tick(1, 640, 480, 2_000_000);
    assert_eq!(observed.load(Ordering::Relaxed), 2);
    let stats = cam.frame_stats(1);
    assert_eq!(stats.frame_seq, 2);
    assert_eq!((stats.width, stats.height), (640, 480));
    assert_eq!(stats.last_timestamp_ns, 2_000_000);

    let owned_ops = box_camera_host_ops(Arc::clone(&cam));
    let client =
        DirectCameraClient::from_owned_ops(&owned_ops, SurfaceToken::default()).expect("client");
    assert!(!client.capabilities().unwrap().has_camera);
    assert_eq!(client.set_zoom(1, -1.0), Err(NvModStatus::InvalidArg));
    assert_eq!(
        client.focus_point(1, 1.5, 0.5),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        client.set_exposure_bias(1, f32::NAN),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(client.ramp_zoom(1, 0.0, 2.0), Err(NvModStatus::InvalidArg));
    assert_eq!(client.ramp_zoom(1, 2.0, 0.0), Err(NvModStatus::InvalidArg));
    assert_eq!(client.ramp_zoom(999, 2.0, 1.0), Err(NvModStatus::NotFound));
    assert_eq!(client.cancel_zoom_ramp(999), Err(NvModStatus::NotFound));
    assert_eq!(
        client.set_manual_exposure(1, 0.0, 1_000_000),
        Err(NvModStatus::InvalidArg)
    );
    let q_status = Arc::new(std::sync::atomic::AtomicI32::new(0));
    let q_status_c = Arc::clone(&q_status);
    let _ = client.take_photo(
        1,
        PhotoCaptureOptions {
            quality: 101,
            ..PhotoCaptureOptions::default()
        },
        Box::new(move |res| {
            let code = match res {
                Ok(_) => NvModStatus::Ok as i32,
                Err(e) => e as i32,
            };
            q_status_c.store(code, Ordering::Relaxed);
        }),
    );
    assert_eq!(q_status.load(Ordering::Relaxed), NvModStatus::InvalidArg as i32);
    assert_eq!(
        client.set_manual_exposure(1, 100.0, 0),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        client.set_manual_exposure(999, 100.0, 1_000_000),
        Err(NvModStatus::NotFound)
    );
    assert_eq!(
        client.set_white_balance(1, CameraWhiteBalanceMode::Manual, f32::NAN, 0.0),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        client.set_white_balance(999, CameraWhiteBalanceMode::Auto, 5500.0, 0.0),
        Err(NvModStatus::NotFound)
    );
    assert_eq!(
        client.set_3a_lock(999, true, true, false),
        Err(NvModStatus::NotFound)
    );
    assert_eq!(client.close_session(999), Err(NvModStatus::NotFound));
    let slabs = WebCamera::debug_slab_counts();
    assert_eq!(slabs.js_sessions, 0);
    assert_eq!(slabs.recording_progress, 0);
}

#[test]
fn multi_instance_isolation_rejects_foreign_session_mutations() {
    let surface_a = Arc::new(WebCamera::headless());
    let surface_b = Arc::new(WebCamera::headless());
    assert_ne!(surface_a.instance_id(), surface_b.instance_id());

    let sid = 42u32;
    surface_a.insert_headless_session(sample_meta(sid));

    // Surface B MUST be rejected with NotFound for every sync & async session operation on sid.
    assert_eq!(
        GeneratedCameraBackend::set_active(surface_b.as_ref(), SurfaceToken::NULL, sid, false),
        Err(NvModStatus::NotFound)
    );
    assert_eq!(
        GeneratedCameraBackend::close_session(surface_b.as_ref(), SurfaceToken::NULL, sid),
        Err(NvModStatus::NotFound)
    );
    assert_eq!(
        GeneratedCameraBackend::set_zoom(surface_b.as_ref(), SurfaceToken::NULL, sid, 2.0),
        Err(NvModStatus::NotFound)
    );
    assert_eq!(
        GeneratedCameraBackend::set_torch(
            surface_b.as_ref(),
            SurfaceToken::NULL,
            sid,
            CameraTorchMode::On,
        ),
        Err(NvModStatus::NotFound)
    );
    assert_eq!(
        GeneratedCameraBackend::focus_point(surface_b.as_ref(), SurfaceToken::NULL, sid, 0.5, 0.5),
        Err(NvModStatus::NotFound)
    );
    assert_eq!(
        GeneratedCameraBackend::set_exposure_bias(
            surface_b.as_ref(),
            SurfaceToken::NULL,
            sid,
            0.5,
        ),
        Err(NvModStatus::NotFound)
    );
    assert_eq!(
        GeneratedCameraBackend::pause_recording(surface_b.as_ref(), SurfaceToken::NULL, sid),
        Err(NvModStatus::NotFound)
    );
    assert_eq!(
        GeneratedCameraBackend::resume_recording(surface_b.as_ref(), SurfaceToken::NULL, sid),
        Err(NvModStatus::NotFound)
    );
    assert_eq!(
        GeneratedCameraBackend::ramp_zoom(surface_b.as_ref(), SurfaceToken::NULL, sid, 2.0, 1.0),
        Err(NvModStatus::NotFound)
    );
    assert_eq!(
        GeneratedCameraBackend::cancel_zoom_ramp(surface_b.as_ref(), SurfaceToken::NULL, sid),
        Err(NvModStatus::NotFound)
    );
    assert_eq!(
        GeneratedCameraBackend::set_manual_exposure(
            surface_b.as_ref(),
            SurfaceToken::NULL,
            sid,
            200.0,
            10_000_000
        ),
        Err(NvModStatus::NotFound)
    );
    assert_eq!(
        GeneratedCameraBackend::set_white_balance(
            surface_b.as_ref(),
            SurfaceToken::NULL,
            sid,
            CameraWhiteBalanceMode::Manual,
            5500.0,
            0.0
        ),
        Err(NvModStatus::NotFound)
    );
    assert_eq!(
        GeneratedCameraBackend::set_3a_lock(
            surface_b.as_ref(),
            SurfaceToken::NULL,
            sid,
            true,
            true,
            true
        ),
        Err(NvModStatus::NotFound)
    );
    assert!(surface_b.read_latest_frame_rgba(sid).is_none());

    let async_status = Arc::new(Mutex::new(Vec::<NvModStatus>::new()));
    let push_unit = |out: Arc<Mutex<Vec<NvModStatus>>>| {
        Box::new(move |r: Result<(), NvModStatus>| {
            out.lock().unwrap().push(r.unwrap_err());
        })
    };
    GeneratedCameraAsyncBackend::configure_session(
        surface_b.as_ref(),
        SurfaceToken::NULL,
        sid,
        sample_config(),
        push_unit(Arc::clone(&async_status)),
    );
    GeneratedCameraAsyncBackend::start_recording(
        surface_b.as_ref(),
        SurfaceToken::NULL,
        sid,
        RecordingOptions {
            output_path: "clip.webm".into(),
            enable_audio: false,
            max_duration_ms: 10_000,
            max_file_size_bytes: 0,
            video_bitrate_bps: 1_000_000,
        },
        push_unit(Arc::clone(&async_status)),
    );
    let out_photo = Arc::clone(&async_status);
    GeneratedCameraAsyncBackend::take_photo(
        surface_b.as_ref(),
        SurfaceToken::NULL,
        sid,
        PhotoCaptureOptions {
            flash: CameraFlashMode::Off,
            quality: 90,
            enable_hdr: false,
            enable_shutter_sound: false,
            output_path: None,
            format: PhotoCaptureFormat::Jpeg,
            preserve_exif: true,
        },
        Box::new(move |r| out_photo.lock().unwrap().push(r.unwrap_err())),
    );
    let out_stop = Arc::clone(&async_status);
    GeneratedCameraAsyncBackend::stop_recording(
        surface_b.as_ref(),
        SurfaceToken::NULL,
        sid,
        Box::new(move |r| out_stop.lock().unwrap().push(r.unwrap_err())),
    );
    assert_eq!(
        *async_status.lock().unwrap(),
        vec![
            NvModStatus::NotFound,
            NvModStatus::NotFound,
            NvModStatus::NotFound,
            NvModStatus::NotFound,
        ]
    );

    // Surface A honestly rejects RAW formats on Web with Unsupported.
    for raw_fmt in [
        PhotoCaptureFormat::RawDng,
        PhotoCaptureFormat::AppleProRaw,
        PhotoCaptureFormat::RawPlusJpeg,
    ] {
        let raw_status = Arc::new(Mutex::new(None));
        let raw_status_c = Arc::clone(&raw_status);
        GeneratedCameraAsyncBackend::take_photo(
            surface_a.as_ref(),
            SurfaceToken::NULL,
            sid,
            PhotoCaptureOptions {
                flash: CameraFlashMode::Off,
                quality: 90,
                enable_hdr: false,
                enable_shutter_sound: false,
                output_path: None,
                format: raw_fmt,
                preserve_exif: true,
            },
            Box::new(move |r| *raw_status_c.lock().unwrap() = Some(r.unwrap_err())),
        );
        assert_eq!(*raw_status.lock().unwrap(), Some(NvModStatus::Unsupported));
    }

    // Surface A still owns and can mutate & close its own session.
    assert_eq!(
        GeneratedCameraBackend::set_active(surface_a.as_ref(), SurfaceToken::NULL, sid, false),
        Ok(())
    );
    assert_eq!(
        GeneratedCameraBackend::close_session(surface_a.as_ref(), SurfaceToken::NULL, sid),
        Ok(())
    );
    assert_eq!(
        GeneratedCameraBackend::close_session(surface_a.as_ref(), SurfaceToken::NULL, sid),
        Err(NvModStatus::NotFound)
    );
}

#[test]
fn web_camera_routes_session_events_to_owner_surface_and_tears_down_per_surface() {
    use nativeview_abi::{HostServiceId, NvDirectEventSink, SurfaceId};
    use nativeview_camera::{CameraEvent, NV_MOD_CAMERA_SERVICE_ID};

    let cam = Arc::new(WebCamera::headless());
    let log = Arc::new(Mutex::new(Vec::<(SurfaceToken, CameraEvent)>::new()));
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
        // SAFETY: `ctx` points to `log` kept alive for the test's duration.
        let log = unsafe { &*ctx.cast::<Mutex<Vec<(SurfaceToken, CameraEvent)>>>() };
        log.lock().unwrap().push((target, ev));
        NvModStatus::Ok.as_i32()
    }
    cam.set_event_sink(Some(NvDirectEventSink {
        sink_ctx: Arc::as_ptr(&log).cast_mut().cast(),
        emit_fn: Some(capture_emit),
    }));

    let surf_a = SurfaceToken::new(SurfaceId::from_raw_or_null(3), 1);
    let surf_b = SurfaceToken::new(SurfaceId::from_raw_or_null(4), 2);
    cam.insert_headless_session(sample_meta_for(101, surf_a));
    cam.insert_headless_session(sample_meta_for(202, surf_b));

    let owned_ops = box_camera_host_ops(Arc::clone(&cam));
    let client_a = DirectCameraClient::from_owned_ops(&owned_ops, surf_a).expect("client a");
    let client_b = DirectCameraClient::from_owned_ops(&owned_ops, surf_b).expect("client b");

    client_a.set_active(101, false).unwrap();
    client_b.set_active(202, false).unwrap();

    // Generic C-ABI surface teardown for surf_a closes ONLY session 101.
    owned_ops.notify_surface_teardown(surf_a);
    assert_eq!(client_a.set_active(101, true), Err(NvModStatus::NotFound));
    assert_eq!(client_b.set_active(202, true), Ok(()));

    let events = log.lock().unwrap();
    assert!(events.iter().any(|(t, ev)| {
        *t == surf_a && matches!(ev, CameraEvent::SessionStateChanged { session_id: 101, state: CameraSessionState::Ready })
    }));
    assert!(events.iter().any(|(t, ev)| {
        *t == surf_a && matches!(ev, CameraEvent::SessionStateChanged { session_id: 101, state: CameraSessionState::Closed })
    }));
    assert!(events.iter().any(|(t, ev)| {
        *t == surf_b && matches!(ev, CameraEvent::SessionStateChanged { session_id: 202, state: CameraSessionState::Active })
    }));
    assert!(events.iter().all(|(t, _)| !t.is_null()));
    cam.set_event_sink(None);
}

#[test]
fn late_closed_session_callbacks_emit_zero_events_and_cancel_filter_scopes_surface() {
    use nativeview_abi::{HostServiceId, NvDirectEventSink, SurfaceId};
    use nativeview_camera::{CameraEvent, CameraInterruptionReason, NV_MOD_CAMERA_SERVICE_ID};
    use nativeview_camera_web::CancelFilter;

    let cam = Arc::new(WebCamera::headless());
    let log = Arc::new(Mutex::new(Vec::<(SurfaceToken, CameraEvent)>::new()));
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
        let bytes = if len == 0 {
            &[][..]
        } else {
            // SAFETY: Direct-FFI emit contract guarantees `(ptr, len)` is readable for the call.
            unsafe { core::slice::from_raw_parts(ptr, len) }
        };
        let ev = CameraEvent::read_direct(event_id, bytes).expect("decode camera event");
        // SAFETY: `ctx` points to `log` kept alive for the test's duration.
        let log = unsafe { &*ctx.cast::<Mutex<Vec<(SurfaceToken, CameraEvent)>>>() };
        log.lock().unwrap().push((target, ev));
        NvModStatus::Ok.as_i32()
    }
    cam.set_event_sink(Some(NvDirectEventSink {
        sink_ctx: Arc::as_ptr(&log).cast_mut().cast(),
        emit_fn: Some(capture_emit),
    }));

    let surf_a = SurfaceToken::new(SurfaceId::from_raw_or_null(11), 3);
    let surf_b = SurfaceToken::new(SurfaceId::from_raw_or_null(12), 4);
    cam.insert_headless_session(sample_meta_for(10, surf_a));
    cam.insert_headless_session(sample_meta_for(20, SurfaceToken::NULL));

    // Live callbacks for owned session route strictly to `surf_a`.
    cam.simulate_interrupted(10, CameraInterruptionReason::Backgrounded as u32);
    cam.simulate_track_event(10, 1);
    cam.simulate_track_event(10, 2);
    cam.simulate_track_event(10, 3);
    // Callbacks on a null-owner session never broadcast to `SurfaceToken::NULL`.
    cam.simulate_interrupted(20, CameraInterruptionReason::Backgrounded as u32);
    cam.simulate_track_event(20, 1);
    cam.simulate_page_hide(20);

    {
        let mut events = log.lock().unwrap();
        assert_eq!(events.len(), 6);
        assert!(events.iter().all(|(t, _)| *t == surf_a));
        events.clear();
    }

    // `pagehide` closes session 10 and emits one Closed event to `surf_a`.
    cam.simulate_page_hide(10);
    {
        let mut events = log.lock().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].0, surf_a);
        assert!(matches!(
            events[0].1,
            CameraEvent::SessionStateChanged {
                session_id: 10,
                state: CameraSessionState::Closed
            }
        ));
        events.clear();
    }

    // Late callbacks after close (or for an unknown session) MUST emit zero events.
    cam.simulate_interrupted(10, CameraInterruptionReason::DeviceDisconnected as u32);
    cam.simulate_track_event(10, 1);
    cam.simulate_track_event(10, 2);
    cam.simulate_track_event(10, 3);
    cam.simulate_page_hide(10);
    cam.simulate_interrupted(999, CameraInterruptionReason::Unknown as u32);
    cam.simulate_track_event(999, 1);
    cam.simulate_page_hide(999);
    assert!(
        log.lock().unwrap().is_empty(),
        "late/closed-session callbacks must emit zero events (never SurfaceToken::NULL broadcast)"
    );
    cam.set_event_sink(None);

    // CancelFilter::InstanceSurface matches only the exact (instance, surface) pair.
    let f = CancelFilter::InstanceSurface(7, surf_a);
    assert!(f.matches(7, 1, 10, surf_a));
    assert!(!f.matches(8, 1, 10, surf_a));
    assert!(!f.matches(7, 1, 10, surf_b));
    assert!(!f.matches(7, 1, 10, SurfaceToken::NULL));
    assert!(!CancelFilter::InstanceSurface(7, SurfaceToken::NULL).matches(
        7,
        1,
        10,
        SurfaceToken::NULL
    ));
    assert!(CancelFilter::Instance(7).matches(7, 1, 10, surf_b));
    assert!(CancelFilter::InstanceToken(7, 42).matches(7, 42, 10, surf_b));
    assert!(!CancelFilter::InstanceToken(7, 42).matches(7, 43, 10, surf_b));
    assert!(CancelFilter::InstanceSession(7, 10).matches(7, 42, 10, surf_b));
    assert!(!CancelFilter::InstanceSession(7, 10).matches(7, 42, 11, surf_b));
}

#[test]
fn web_camera_surface_isolation_heif_unsupported_and_wb_finite_guards() {
    use nativeview_abi::SurfaceId;
    use nativeview_camera::spec::{CameraAsyncBackend, CameraBackend as GeneratedCameraBackend};
    use nativeview_camera::{CameraWhiteBalanceMode, PhotoCaptureFormat, PhotoCaptureOptions};
    use std::sync::atomic::{AtomicI32, Ordering};

    let cam = WebCamera::headless();
    let surf_a = SurfaceToken::new(SurfaceId::from_raw_or_null(31), 1);
    let surf_b = SurfaceToken::new(SurfaceId::from_raw_or_null(32), 1);
    cam.insert_headless_session(sample_meta_for(77, surf_a));

    // Foreign surface `surf_b` must get `NotFound` across session-scoped controls & close.
    assert_eq!(
        GeneratedCameraBackend::set_active(&cam, surf_b, 77, false),
        Err(NvModStatus::NotFound)
    );
    assert_eq!(
        GeneratedCameraBackend::set_zoom(&cam, surf_b, 77, 2.0),
        Err(NvModStatus::NotFound)
    );
    assert_eq!(
        GeneratedCameraBackend::ramp_zoom(&cam, surf_b, 77, 2.0, 1.5),
        Err(NvModStatus::NotFound)
    );
    assert_eq!(
        GeneratedCameraBackend::set_white_balance(&cam, surf_b, 77, CameraWhiteBalanceMode::Auto, 5500.0, 0.0),
        Err(NvModStatus::NotFound)
    );
    assert_eq!(
        GeneratedCameraBackend::close_session(&cam, surf_b, 77),
        Err(NvModStatus::NotFound)
    );

    // Non-finite white-balance args must be rejected across ALL modes (Auto, Locked, Manual).
    for mode in [
        CameraWhiteBalanceMode::Auto,
        CameraWhiteBalanceMode::Locked,
        CameraWhiteBalanceMode::Manual,
    ] {
        assert_eq!(
            GeneratedCameraBackend::set_white_balance(&cam, surf_a, 77, mode, f32::NAN, 0.0),
            Err(NvModStatus::InvalidArg)
        );
        assert_eq!(
            GeneratedCameraBackend::set_white_balance(&cam, surf_a, 77, mode, 5500.0, f32::INFINITY),
            Err(NvModStatus::InvalidArg)
        );
    }

    // HEIF capture must explicitly return `Unsupported` (not silently emit JPEG/PNG).
    let status = Arc::new(AtomicI32::new(0));
    let st_clone = Arc::clone(&status);
    let _ = CameraAsyncBackend::take_photo(
        &cam,
        surf_a,
        77,
        PhotoCaptureOptions {
            flash: nativeview_camera::CameraFlashMode::Off,
            quality: 90,
            enable_hdr: false,
            enable_shutter_sound: false,
            output_path: None,
            format: PhotoCaptureFormat::Heif,
            preserve_exif: true,
        },
        Box::new(move |res| {
            let code = match res {
                Ok(_) => NvModStatus::Ok as i32,
                Err(e) => e as i32,
            };
            st_clone.store(code, Ordering::SeqCst);
        }),
    );
    assert_eq!(status.load(Ordering::SeqCst), NvModStatus::Unsupported as i32);

    // `take_snapshot` enforces surface isolation & rejects non-JPEG formats with `Unsupported`.
    let snap_status = Arc::new(AtomicI32::new(0));
    let st_foreign = Arc::clone(&snap_status);
    let _ = CameraAsyncBackend::take_snapshot(
        &cam,
        surf_b,
        77,
        nativeview_camera::SnapshotOptions {
            quality: 85,
            output_path: None,
            format: PhotoCaptureFormat::Jpeg,
        },
        Box::new(move |res| {
            st_foreign.store(res.err().map_or(0, |e| e as i32), Ordering::SeqCst);
        }),
    );
    assert_eq!(snap_status.load(Ordering::SeqCst), NvModStatus::NotFound as i32);

    for fmt in [
        PhotoCaptureFormat::Heif,
        PhotoCaptureFormat::RawDng,
        PhotoCaptureFormat::AppleProRaw,
        PhotoCaptureFormat::RawPlusJpeg,
    ] {
        let st_fmt = Arc::clone(&snap_status);
        let _ = CameraAsyncBackend::take_snapshot(
            &cam,
            surf_a,
            77,
            nativeview_camera::SnapshotOptions {
                quality: 0,
                output_path: None,
                format: fmt,
            },
            Box::new(move |res| {
                st_fmt.store(res.err().map_or(0, |e| e as i32), Ordering::SeqCst);
            }),
        );
        assert_eq!(snap_status.load(Ordering::SeqCst), NvModStatus::Unsupported as i32);
    }

    // Owning surface `surf_a` pausing session 77 rejects `take_snapshot` immediately with `NotFound`.
    assert_eq!(GeneratedCameraBackend::set_active(&cam, surf_a, 77, false), Ok(()));
    let st_paused = Arc::clone(&snap_status);
    let _ = CameraAsyncBackend::take_snapshot(
        &cam,
        surf_a,
        77,
        nativeview_camera::SnapshotOptions {
            quality: 85,
            output_path: None,
            format: PhotoCaptureFormat::Jpeg,
        },
        Box::new(move |res| {
            st_paused.store(res.err().map_or(0, |e| e as i32), Ordering::SeqCst);
        }),
    );
    assert_eq!(snap_status.load(Ordering::SeqCst), NvModStatus::NotFound as i32);
    assert_eq!(GeneratedCameraBackend::close_session(&cam, surf_a, 77), Ok(()));
}
