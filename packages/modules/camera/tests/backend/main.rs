//! Integration, negotiation matrix, orientation round-trip, and Direct-FFI tests for `nativeview-camera`.

use std::sync::{Arc, Mutex};

use nativeview_abi::{HostServiceId, NvDirectEventSink, NvModStatus, SurfaceToken};
use nativeview_camera::{
    box_camera_host_ops, clamp_controls_for_device, clamp_exposure_bias, clamp_fps,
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


mod capture_and_effects;
mod direct_and_session;
mod negotiation_and_orientation;
