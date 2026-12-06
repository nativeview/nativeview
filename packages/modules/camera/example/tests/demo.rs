//! End-to-end tests for `nativeview-example-camera-demo`:
//! - `MemoryCameraBackend` + `CameraDemoNvApp` (`ReactiveSurface`) across permissions, session
//!   open/pause/resume/switch/stop, photo capture (formats, flash, EXIF, RAW+JPEG `.dng` path),
//!   video recording (`start`/`pause`/`resume`/`stop` + `EVENT_RECORDING_PROGRESS` + HDR/Audio),
//!   L4 optics (zoom presets, zoom ramp/cancel, torch, EV bias, manual exposure, white balance,
//!   3A lock, focus point), preview table (`fit`/`mirror`/`orientation_lock`), live OS events
//!   (`SessionStateChanged`, `Interrupted`, `ThermalStateChanged`, `Error` with `DiskFull = 1001`,
//!   `DeviceListChanged`), no-camera Simulator banner, and clean `Drop` session release.

#![cfg(not(target_arch = "wasm32"))]

use std::sync::{Arc, Mutex};

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, SurfaceToken, TimestampUs};
use nativeview_camera::{
    CameraAsyncBackend, CameraBackend, CameraCapabilities, CameraDeviceInfo, CameraErrorCode, CameraFormatInfo,
    CameraInterruptionReason, CameraMirrorMode, CameraOrientationLock, CameraPermissionState,
    CameraPhotoQualityPrioritization, CameraPreviewTable, CameraResizeMode, CameraSessionConfig,
    CameraSessionState, CameraThermalState, CameraTorchMode, CameraWhiteBalanceMode, CapturedPhoto,
    MemoryCameraBackend, PhotoCaptureOptions, RecordedVideo, RecordingOptions, SnapshotOptions,
    box_camera_host_ops, emit_camera_device_list_changed, emit_camera_error,
    emit_camera_interrupted, emit_camera_recording_progress, emit_camera_session_state_changed,
    emit_camera_thermal_state_changed,
};
use nativeview_engine::{NvApp, WakeBridge};
use nativeview_host_services::ServiceError;
use nativeview_store::NodeId;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::TextContent;
use nv_runtime::direct::{
    DirectDrainScratch, DirectSurfaceBinding, next_global_reload_gen, nv_runtime_direct_event_sink,
};

use nativeview_camera_demo::{CameraDemoNvApp, create_camera_demo_app};

static TEST_LOCK: Mutex<()> = Mutex::new(());

fn drain_and_render(
    app: &mut CameraDemoNvApp,
    binding: &DirectSurfaceBinding,
    scratch: &mut DirectDrainScratch,
    frame: &mut u64,
) {
    let _ = binding.queue().drain_with(
        scratch,
        app,
        |a, req_id, status, payload| a.dispatch_direct_completion(req_id, status, payload),
        |a, svc_id, ev_id, flags, payload| a.dispatch_direct_event(svc_id, ev_id, flags, payload),
    );
    *frame += 1;
    let _ = app.render(FrameId(*frame));
}

fn press_button(
    app: &mut CameraDemoNvApp,
    binding: &DirectSurfaceBinding,
    scratch: &mut DirectDrainScratch,
    frame: &mut u64,
    test_id: &str,
) {
    let node_id = app
        .surface()
        .store()
        .get_by_test_id(test_id)
        .expect("expected node with test_id");
    let mut batch = EventBatchBuf::new();
    batch.push_press(
        SurfaceId::ROOT,
        node_id,
        TimestampUs(*frame * 16_000),
        4.0,
        4.0,
    );
    let handled = app.dispatch_events(batch.as_validated());
    assert!(handled, "expected press on '{test_id}' to be handled");
    drain_and_render(app, binding, scratch, frame);
}

fn text_of(app: &CameraDemoNvApp, test_id: &str) -> String {
    let store = app.surface().store();
    let node = store
        .get_by_test_id(test_id)
        .expect("expected node with test_id");
    if let Some(row) = store.try_row::<TextContent>(node) {
        let s = row.text();
        if !s.is_empty() {
            return s.to_owned();
        }
    }
    collect_subtree_text(store, node)
}

fn collect_subtree_text(store: &nativeview_store::NodeStore, node: NodeId) -> String {
    let mut out = String::new();
    let mut stack = vec![node];
    while let Some(cur) = stack.pop() {
        if let Some(row) = store.try_row::<TextContent>(cur) {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(row.text());
        }
        let children = store.children(cur);
        for &child in children.iter().rev() {
            stack.push(child);
        }
    }
    out
}

fn preview_row(
    app: &CameraDemoNvApp,
) -> (
    u32,
    CameraResizeMode,
    CameraMirrorMode,
    CameraOrientationLock,
) {
    let store = app.surface().store();
    let node = store
        .get_by_test_id("cam-preview-surface")
        .expect("cam-preview-surface must exist");
    let row = store
        .try_row::<CameraPreviewTable>(node)
        .expect("CameraPreviewTable row must exist");
    (
        row.session_id(),
        row.fit(),
        row.mirror(),
        row.orientation_lock(),
    )
}

#[test]
fn full_camera_lifecycle_controls_capture_events_and_drop() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let sink = nv_runtime_direct_event_sink();
    let backend = Arc::new(MemoryCameraBackend::new());
    backend.set_event_sink(Some(sink));
    backend.set_permission(
        CameraPermissionState::NotDetermined,
        CameraPermissionState::NotDetermined,
    );

    let ops = box_camera_host_ops(Arc::clone(&backend));
    assert!(ops.register_global().is_ok());

    let surface_token = SurfaceToken::new(SurfaceId::ROOT, next_global_reload_gen());
    let (binding, _) = DirectSurfaceBinding::new(surface_token, Arc::new(WakeBridge::new()));
    let mut scratch = DirectDrainScratch::default();
    let mut frame = 1u64;

    let mut app = create_camera_demo_app(SurfaceId::ROOT);
    app.bind_direct_host(Some(binding.env()));
    let _ = app.render(FrameId(frame));

    // Initial hydration: capabilities + 2 virtual devices + NotDetermined permission.
    assert!(text_of(&app, "cam-permission-badge").contains("Not Determined"));
    assert!(text_of(&app, "cam-max-sessions-badge").contains("max_sessions=2"));
    assert!(text_of(&app, "cam-device-row-0").contains("Memory Back Wide"));
    assert!(text_of(&app, "cam-device-row-1").contains("Memory Front TrueDepth"));
    assert_eq!(preview_row(&app).0, 0);

    // Request permission transitions NotDetermined -> Granted.
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-request-perm",
    );
    assert!(text_of(&app, "cam-permission-badge").contains("Granted"));

    // Start camera opens session #1 and binds CameraPreviewTable.
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-start",
    );
    let (sid, fit, mirror, orient) = preview_row(&app);
    assert_ne!(
        sid, 0,
        "preview table session_id must bind after Start Camera"
    );
    assert_eq!(fit, CameraResizeMode::Cover);
    assert_eq!(mirror, CameraMirrorMode::Auto);
    assert_eq!(orient, CameraOrientationLock::Auto);
    assert!(text_of(&app, "cam-hud-badge").contains("LIVE"));

    // Session-level Format, Max Photo Dims, Prioritization & Photo Quality controls.
    assert!(text_of(&app, "cam-btn-stream-format").contains("Auto"));
    assert!(text_of(&app, "cam-btn-max-photo-dims").contains("Auto (4032x3024)"));
    assert!(text_of(&app, "cam-btn-photo-prio").contains("Balanced"));
    assert!(text_of(&app, "cam-btn-photo-quality").contains("92%"));

    // Cycle Stream Format: Auto -> 1920x1080 @ 60fps (format_id 1).
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-stream-format",
    );
    assert!(text_of(&app, "cam-btn-stream-format").contains("1920x1080"));
    assert_eq!(backend.session(sid).expect("sess").format_id, 1);

    // Cycle Max Photo Dims on format 1: Auto -> 1920x1080 -> 3024x2268.
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-max-photo-dims",
    );
    assert!(text_of(&app, "cam-btn-max-photo-dims").contains("1920x1080"));
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-max-photo-dims",
    );
    assert!(text_of(&app, "cam-btn-max-photo-dims").contains("3024x2268"));
    let snapped = backend.session(sid).expect("sess");
    assert_eq!((snapped.photo_width, snapped.photo_height), (3024, 2268));

    // Cycle Prioritization: Balanced -> Speed -> Quality, and Quality: 92% -> 100% -> Auto.
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-photo-prio",
    );
    assert_eq!(
        backend
            .session(sid)
            .expect("sess")
            .photo_quality_prioritization,
        CameraPhotoQualityPrioritization::Speed
    );
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-photo-prio",
    );
    assert_eq!(
        backend
            .session(sid)
            .expect("sess")
            .photo_quality_prioritization,
        CameraPhotoQualityPrioritization::Quality
    );
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-photo-quality",
    );
    assert!(text_of(&app, "cam-btn-photo-quality").contains("100%"));
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-photo-quality",
    );
    assert!(text_of(&app, "cam-btn-photo-quality").contains("Auto"));

    // Photo capture respects the active max_photo_dimensions (3024x2268).
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-photo",
    );
    assert!(text_of(&app, "cam-photo-readout").contains("3024x2268"));

    // Pause and resume stream (`set_active`).
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-pause-stream",
    );
    assert!(!backend.session(sid).expect("session active").active);
    assert!(text_of(&app, "cam-hud-badge").contains("PAUSED"));
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-pause-stream",
    );
    assert!(backend.session(sid).expect("session resumed").active);
    assert!(text_of(&app, "cam-hud-badge").contains("LIVE"));

    // Photo capture: cycle JPEG -> HEIF -> RAW DNG (quality disabled w/ tooltip) -> ProRAW -> RAW+JPEG.
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-photo-format",
    );
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-photo-format",
    );
    assert!(text_of(&app, "cam-btn-photo-format").contains("RAW DNG"));
    assert!(
        app.surface()
            .store()
            .get_by_test_id("cam-btn-photo-quality-tooltip")
            .is_ok(),
        "quality button must be disabled with explanatory tooltip in RAW-only mode"
    );
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-photo-format",
    );
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-photo-format",
    );
    assert!(text_of(&app, "cam-btn-photo-format").contains("RAW+JPEG"));
    assert!(
        app.surface()
            .store()
            .get_by_test_id("cam-btn-photo-quality-tooltip")
            .is_err(),
        "quality button must re-enable for RAW+JPEG processed companion"
    );
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-flash",
    );
    assert!(text_of(&app, "cam-btn-flash").contains("On"));
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-photo",
    );
    let photo_out = text_of(&app, "cam-photo-readout");
    assert!(
        photo_out.contains("ISO"),
        "expected EXIF metadata in '{photo_out}'"
    );
    assert!(
        photo_out.contains(".dng"),
        "expected RAW .dng path in '{photo_out}'"
    );

    // Disable EXIF and take another photo -> EXIF stripped.
    press_button(&mut app, &binding, &mut scratch, &mut frame, "cam-btn-exif");
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-photo",
    );
    assert!(text_of(&app, "cam-photo-readout").contains("EXIF stripped"));

    // Quick Snapshot captures preview frame instantly with elapsed latency readout in ms.
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-snapshot",
    );
    let snap_out = text_of(&app, "cam-photo-readout");
    assert!(
        snap_out.contains("Snapshot (") && snap_out.contains(" ms):"),
        "expected snapshot latency readout in '{snap_out}'"
    );
    assert!(
        snap_out.contains("1920x1080") || snap_out.contains("3840x2160"),
        "expected active preview dimensions in '{snap_out}'"
    );

    // Video recording: toggle HDR + Audio, start, live progress event, pause, resume, stop.
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-toggle-hdr",
    );
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-rec-start",
    );
    assert!(backend.session(sid).expect("sess").recording_path.is_some());
    assert!(text_of(&app, "cam-hud-badge").contains("REC"));
    for tip_id in [
        "cam-btn-stream-format-tooltip",
        "cam-btn-max-photo-dims-tooltip",
        "cam-btn-photo-prio-tooltip",
        "cam-btn-toggle-hdr-tooltip",
    ] {
        assert!(
            app.surface().store().get_by_test_id(tip_id).is_ok(),
            "session-reconfiguring control '{tip_id}' must disable with tooltip during recording"
        );
    }

    let _ = emit_camera_recording_progress(sink, surface_token, sid, 2_500, 131_072);
    drain_and_render(&mut app, &binding, &mut scratch, &mut frame);
    assert!(text_of(&app, "cam-record-readout").contains("2500ms"));
    assert!(text_of(&app, "cam-record-readout").contains("131072 B"));

    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-rec-pause",
    );
    assert!(backend.session(sid).expect("sess").recording_paused);
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-rec-pause",
    );
    assert!(!backend.session(sid).expect("sess").recording_paused);
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-rec-stop",
    );
    let rec_done = text_of(&app, "cam-record-readout");
    assert!(rec_done.contains("1000ms") && rec_done.contains("65536 B"));
    assert!(
        app.surface()
            .store()
            .get_by_test_id("cam-btn-stream-format-tooltip")
            .is_err(),
        "stream format control must re-enable after recording stops"
    );

    // Honest platform photo format filtering: Android/non-Apple hosts exclude HEIF & AppleProRaw.
    let non_apple_raw =
        nativeview_camera_demo::capture_options::available_photo_formats_for_platform(
            Some(&CameraCapabilities {
                supports_photo: true,
                supports_raw: true,
                ..CameraCapabilities::default()
            }),
            None,
            false,
            false,
        );
    assert_eq!(
        non_apple_raw,
        vec![
            nativeview_camera::PhotoCaptureFormat::Jpeg,
            nativeview_camera::PhotoCaptureFormat::RawDng,
            nativeview_camera::PhotoCaptureFormat::RawPlusJpeg,
        ]
    );

    // L4 Pro optics: zoom, ramp, cancel ramp, torch, EV bias, manual exposure, WB, 3A lock, focus.
    press_button(&mut app, &binding, &mut scratch, &mut frame, "cam-zoom-2x");
    assert!((backend.session(sid).expect("sess").zoom - 2.0).abs() < 0.01);
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-zoom-ramp",
    );
    assert!(backend.session(sid).expect("sess").zoom_ramp_rate.is_some());
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-zoom-cancel",
    );
    assert!(backend.session(sid).expect("sess").zoom_ramp_rate.is_none());
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-torch",
    );
    assert_eq!(
        backend.session(sid).expect("sess").torch,
        CameraTorchMode::On
    );
    press_button(&mut app, &binding, &mut scratch, &mut frame, "cam-ev-pos");
    assert!((backend.session(sid).expect("sess").exposure_bias - 1.0).abs() < 0.01);
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-exp-iso200",
    );
    assert_eq!(backend.session(sid).expect("sess").manual_iso, Some(200.0));
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-wb-daylight",
    );
    assert_eq!(
        backend.session(sid).expect("sess").white_balance_mode,
        CameraWhiteBalanceMode::Manual
    );
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-3a-lock",
    );
    let snap = backend.session(sid).expect("sess");
    assert!(snap.lock_af && snap.lock_ae && snap.lock_awb);
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-focus",
    );
    assert_eq!(
        backend.session(sid).expect("sess").last_focus_point,
        Some((0.5, 0.5))
    );

    // Preview table presentation controls.
    press_button(&mut app, &binding, &mut scratch, &mut frame, "cam-btn-fit");
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-mirror",
    );
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-orientation",
    );
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-sampling",
    );
    let (_, fit2, mirror2, orient2) = preview_row(&app);
    assert_eq!(fit2, CameraResizeMode::Contain);
    assert_eq!(mirror2, CameraMirrorMode::Always);
    assert_eq!(orient2, CameraOrientationLock::Portrait);
    let preview_node = app
        .surface()
        .store()
        .get_by_test_id("cam-preview-surface")
        .expect("cam-preview-surface");
    assert_eq!(
        app.surface()
            .store()
            .try_row::<CameraPreviewTable>(preview_node)
            .expect("CameraPreviewTable")
            .sampling(),
        nativeview_camera::ImageSampling::High
    );

    // Switch camera device (`configure_session` switches from Back Wide -> Front TrueDepth).
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-switch",
    );
    assert_eq!(
        backend.session(sid).expect("switched session").device_id,
        "mem-front-truedepth"
    );
    // Front TrueDepth has only 1 format (disabling Stream Format with tooltip) and no RAW support
    // (resetting Photo Format back to JPEG and restricting cycle to JPEG <-> HEIF).
    assert!(
        app.surface()
            .store()
            .get_by_test_id("cam-btn-stream-format-tooltip")
            .is_ok(),
        "single-format front camera must disable stream format button with tooltip"
    );
    assert!(text_of(&app, "cam-btn-photo-format").contains("JPEG"));
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-photo-format",
    );
    assert!(text_of(&app, "cam-btn-photo-format").contains("HEIF"));
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-photo-format",
    );
    assert!(
        text_of(&app, "cam-btn-photo-format").contains("JPEG"),
        "front camera without RAW must not expose RAW photo formats"
    );

    // Live OS telemetry events: Interrupted, Thermal, DiskFull(1001), SessionStateChanged, DeviceListChanged.
    let _ = emit_camera_interrupted(
        sink,
        surface_token,
        sid,
        CameraInterruptionReason::SystemPressure,
    );
    drain_and_render(&mut app, &binding, &mut scratch, &mut frame);
    assert!(text_of(&app, "cam-event-line").contains("System Pressure"));

    let _ = emit_camera_thermal_state_changed(sink, surface_token, CameraThermalState::Serious);
    drain_and_render(&mut app, &binding, &mut scratch, &mut frame);
    assert!(text_of(&app, "cam-thermal-badge").contains("Serious"));

    let _ = emit_camera_error(
        sink,
        surface_token,
        sid,
        CameraErrorCode::DiskFull as u32,
        "storage full during clip",
    );
    drain_and_render(&mut app, &binding, &mut scratch, &mut frame);
    assert!(text_of(&app, "cam-event-line").contains("DiskFull(1001)"));

    let _ = emit_camera_session_state_changed(sink, surface_token, sid, CameraSessionState::Active);
    drain_and_render(&mut app, &binding, &mut scratch, &mut frame);
    assert!(text_of(&app, "cam-event-line").contains("Active"));

    let _ = emit_camera_device_list_changed(sink, surface_token);
    drain_and_render(&mut app, &binding, &mut scratch, &mut frame);
    assert!(text_of(&app, "cam-event-line").contains("Device list updated"));

    // Clean unmount (`Drop`) must close the active camera session automatically.
    assert_eq!(backend.session_count(), 1);
    drop(app);
    assert_eq!(
        backend.session_count(),
        0,
        "use_drop must release active camera session on unmount"
    );

    binding.deactivate_and_invalidate();
    ops.unregister_global();
}

struct ConfigurableCameraBackend {
    has_camera: bool,
}

impl CameraBackend for ConfigurableCameraBackend {
    fn capabilities(&self, _: SurfaceToken) -> Result<CameraCapabilities, NvModStatus> {
        Ok(CameraCapabilities {
            has_camera: self.has_camera,
            ..CameraCapabilities::default()
        })
    }
    fn check_permission(&self, _: SurfaceToken, _: bool) -> Result<CameraPermissionState, NvModStatus> {
        Ok(CameraPermissionState::NotDetermined)
    }
    fn list_devices(&self, _: SurfaceToken) -> Result<Vec<CameraDeviceInfo>, NvModStatus> {
        Ok(Vec::new())
    }
    fn list_formats(&self, _: SurfaceToken, _: &str) -> Result<Vec<CameraFormatInfo>, NvModStatus> {
        Ok(Vec::new())
    }
    fn set_active(&self, _: SurfaceToken, _: u32, _: bool) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn close_session(&self, _: SurfaceToken, _: u32) -> Result<(), NvModStatus> {
        Ok(())
    }
    fn set_zoom(&self, _: SurfaceToken, _: u32, _: f32) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn set_torch(&self, _: SurfaceToken, _: u32, _: CameraTorchMode) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn focus_point(&self, _: SurfaceToken, _: u32, _: f32, _: f32) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn set_exposure_bias(&self, _: SurfaceToken, _: u32, _: f32) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn ramp_zoom(&self, _: SurfaceToken, _: u32, _: f32, _: f32) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn cancel_zoom_ramp(&self, _: SurfaceToken, _: u32) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn set_manual_exposure(&self, _: SurfaceToken, _: u32, _: f32, _: u64) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn set_white_balance(
        &self,
        _: SurfaceToken,
        _: u32,
        _: CameraWhiteBalanceMode,
        _: f32,
        _: f32,
    ) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn set_3a_lock(&self, _: SurfaceToken, _: u32, _: bool, _: bool, _: bool) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn pause_recording(&self, _: SurfaceToken, _: u32) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn resume_recording(&self, _: SurfaceToken, _: u32) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn get_video_effects(
        &self,
        _: SurfaceToken,
        _: u32,
    ) -> Result<nativeview_camera::CameraVideoEffectsState, NvModStatus> {
        Ok(nativeview_camera::CameraVideoEffectsState::default())
    }
    fn set_video_effect_enabled(
        &self,
        _: SurfaceToken,
        _: u32,
        _: nativeview_camera::CameraVideoEffectKind,
        _: bool,
    ) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn set_video_effect_intensity(
        &self,
        _: SurfaceToken,
        _: u32,
        _: nativeview_camera::CameraVideoEffectKind,
        _: f32,
    ) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn set_background_replacement_url(&self, _: SurfaceToken, _: u32, _: &str) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn perform_reaction(
        &self,
        _: SurfaceToken,
        _: u32,
        _: nativeview_camera::CameraReactionKind,
    ) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn show_system_video_effects_ui(&self, _: SurfaceToken) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
}

impl CameraAsyncBackend for ConfigurableCameraBackend {
    fn request_permission(
        &self,
        _: SurfaceToken,
        _: bool,
        on_done: Box<dyn FnOnce(Result<CameraPermissionState, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Ok(CameraPermissionState::Denied));
        None
    }
    fn open_session(
        &self,
        _: SurfaceToken,
        _: CameraSessionConfig,
        on_done: Box<dyn FnOnce(Result<u32, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Err(NvModStatus::Unsupported));
        None
    }
    fn configure_session(
        &self,
        _: SurfaceToken,
        _: u32,
        _: CameraSessionConfig,
        on_done: Box<dyn FnOnce(Result<(), NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Err(NvModStatus::Unsupported));
        None
    }
    fn take_photo(
        &self,
        _: SurfaceToken,
        _: u32,
        _: PhotoCaptureOptions,
        on_done: Box<dyn FnOnce(Result<CapturedPhoto, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Err(NvModStatus::Unsupported));
        None
    }
    fn take_snapshot(
        &self,
        _: SurfaceToken,
        _: u32,
        _: SnapshotOptions,
        on_done: Box<dyn FnOnce(Result<CapturedPhoto, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Err(NvModStatus::Unsupported));
        None
    }
    fn start_recording(
        &self,
        _: SurfaceToken,
        _: u32,
        _: RecordingOptions,
        on_done: Box<dyn FnOnce(Result<(), NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Err(NvModStatus::Unsupported));
        None
    }
    fn stop_recording(
        &self,
        _: SurfaceToken,
        _: u32,
        on_done: Box<dyn FnOnce(Result<RecordedVideo, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Err(NvModStatus::Unsupported));
        None
    }
}

#[test]
fn simulator_no_hardware_renders_explanatory_banner_and_web_empty_devices_does_not() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let backend = Arc::new(ConfigurableCameraBackend { has_camera: false });
    let ops = box_camera_host_ops(backend);
    assert!(ops.register_global().is_ok());

    let (binding, _) = DirectSurfaceBinding::new(
        SurfaceToken::new(SurfaceId::ROOT, next_global_reload_gen()),
        Arc::new(WakeBridge::new()),
    );
    let mut app = create_camera_demo_app(SurfaceId::ROOT);
    app.bind_direct_host(Some(binding.env()));
    let _ = app.render(FrameId(1));

    let banner = text_of(&app, "cam-no-hardware-banner");
    assert!(banner.contains("iOS Simulator"));
    assert!(banner.contains("AVFoundation"));
    assert!(text_of(&app, "cam-devices-empty").contains("0 camera devices"));
    for tip_id in [
        "cam-btn-stream-format-tooltip",
        "cam-btn-max-photo-dims-tooltip",
        "cam-btn-photo-prio-tooltip",
        "cam-btn-photo-quality-tooltip",
        "cam-btn-photo-format-tooltip",
        "cam-btn-toggle-hdr-tooltip",
    ] {
        assert!(
            app.surface().store().get_by_test_id(tip_id).is_ok(),
            "expected unavailable control tooltip '{tip_id}' when host reports no camera/photo/HDR"
        );
    }

    // Root container must be a real ScrollView (`Scroll` table present for UIScrollView / NSScrollView).
    let root_node = app
        .surface()
        .store()
        .get_by_test_id("cam-demo-root")
        .expect("cam-demo-root must exist");
    assert!(
        app.surface()
            .store()
            .try_row::<nativeview_tables::tables::Scroll>(root_node)
            .is_some(),
        "cam-demo-root must render as a native scrollview"
    );

    drop(app);
    binding.deactivate_and_invalidate();
    ops.unregister_global();

    // Web initial load: `has_camera == true` while async device enumeration still has 0 devices.
    let web_backend = Arc::new(ConfigurableCameraBackend { has_camera: true });
    let web_ops = box_camera_host_ops(web_backend);
    assert!(web_ops.register_global().is_ok());
    let (web_binding, _) = DirectSurfaceBinding::new(
        SurfaceToken::new(SurfaceId::ROOT, next_global_reload_gen()),
        Arc::new(WakeBridge::new()),
    );
    let mut web_app = create_camera_demo_app(SurfaceId::ROOT);
    web_app.bind_direct_host(Some(web_binding.env()));
    let _ = web_app.render(FrameId(1));
    assert!(
        web_app
            .surface()
            .store()
            .get_by_test_id("cam-no-hardware-banner")
            .is_err(),
        "must not show No Camera Hardware banner when caps.has_camera is true"
    );
    drop(web_app);
    web_binding.deactivate_and_invalidate();
    web_ops.unregister_global();
}
