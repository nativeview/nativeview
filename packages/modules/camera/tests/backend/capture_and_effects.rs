use super::*;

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

    let owned_ops = box_camera_host_ops(Arc::clone(&mem));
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
    let owned = nativeview_camera::box_camera_host_ops(Arc::clone(&mem));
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
    mem.set_active(nativeview_abi::SurfaceToken::NULL, front_sid, false).expect("pause session");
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
