//! Cross-platform opt-in camera capability module (`packages/modules/camera`,
//! `NVE_MOD_CAMERA_SERVICE_ID = 0x0019`, `SLOT_CAMERA`).
//!
//! Splits the camera into:
//! - **Control plane** (`src/spec.rs`, `0x0019`): Direct-FFI OS service (`DirectCameraClient`,
//!   `NveModCameraHostOps`, [`CameraBackend`], [`MemoryCameraBackend`]).
//! - **Render plane** (`table::CameraPreviewTable`, `"nve.camera.preview"`, 0 commands): lean
//!   presentation table (`session_id`, `fit`, `mirror`, `orientation_lock`).
//! - **Single-source pure-Rust policy** (`negotiate`, `orientation`).
//! - **Lifetime-safe zero-copy frames** (`frame`: re-exported `NveVideoFrame`, `FrameLease`,
//!   `FrameBackpressureGate`, `LatestFrameSlot`, plus [`CameraFrameProcessor`]).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod backend;
pub mod spec;

#[cfg(all(feature = "native", any(target_os = "macos", target_os = "ios")))]
pub mod apple;
#[cfg(all(feature = "native", target_os = "windows"))]
pub mod windows;
pub mod frame;
pub mod lifecycle;
#[cfg(all(feature = "native", target_os = "linux"))]
pub mod linux;
pub mod memory;
mod memory_fixtures;
mod memory_session;
#[cfg(feature = "native")]
pub mod native;
#[cfg(all(
    feature = "native",
    any(target_os = "macos", target_os = "ios", target_os = "linux")
))]
mod native_bridge;
pub mod negotiate;
pub mod orientation;
pub mod policy;
pub mod table;

use std::mem::{offset_of, size_of};

pub use frame::{
    CameraFrameProcessor, CpuFrameDesc, CpuPlanesGuard, ExternalFrameError, ExternalFrameLease,
    ExternalTextureId, FrameBackingKind, FrameBackpressureGate, FrameColorRange, FrameColorSpace,
    FrameLease, FramePermit, FramePixelFormat, FrameTransfer, FrameWakeFn, LatestFrameSlot,
    NveFrameMapCpuFn, NveFramePlane, NveFrameReleaseFn, NveFrameRetainFn, NveFrameUnmapCpuFn,
    NveMappedPlane, NveVideoFrame, OwnedFramePermit, DEFAULT_MAX_IN_FLIGHT_FRAMES,
    MAX_IN_FLIGHT_FRAMES, NVE_FRAME_FLAG_CPU_MAPPABLE, NVE_FRAME_FLAG_GPU_BACKED,
    NVE_FRAME_FLAG_MIRRORED, NVE_VIDEO_FRAME_MAX_PLANES, NVE_VIDEO_FRAME_SIZE,
    NVE_VIDEO_FRAME_VERSION,
};
pub use backend::{box_camera_backend_host_ops, CameraBackend};
pub use spec::{
    box_camera_host_ops, decode_camera_device_list_changed, decode_camera_error,
    decode_camera_interrupted, decode_camera_recording_progress,
    decode_camera_session_state_changed, decode_camera_thermal_state_changed,
    decode_camera_video_effects_changed, emit_camera_device_list_changed, emit_camera_error,
    emit_camera_interrupted, emit_camera_recording_progress, emit_camera_session_state_changed,
    emit_camera_thermal_state_changed, emit_camera_video_effects_changed,
    register_camera_wire_bridge, CameraCapabilities, CameraConstraint, CameraConstraintKind,
    CameraDeviceInfo, CameraDeviceListChangedEvent, CameraDimensions, CameraErrorCode,
    CameraErrorEvent, CameraFlashMode, CameraFormatInfo, CameraInterruptedEvent,
    CameraInterruptionReason, CameraLensKind, CameraPermissionState,
    CameraPhotoQualityPrioritization, CameraPixelFormatKind, CameraPosition, CameraReactionKind,
    CameraRecordingProgressEvent, CameraSessionConfig, CameraSessionState,
    CameraSessionStateChangedEvent, CameraStabilizationMode, CameraThermalState,
    CameraThermalStateChangedEvent, CameraTorchMode, CameraVideoEffectKind,
    CameraVideoEffectsChangedEvent, CameraVideoEffectsState, CameraWhiteBalanceMode, CapturedPhoto,
    DirectCameraClient, NveModCameraHostOps, PhotoCaptureFormat, PhotoCaptureOptions,
    RecordedVideo, RecordingOptions, SnapshotOptions, NVE_MOD_CAMERA_SCHEMA_HASH,
    NVE_MOD_CAMERA_SERVICE_ID,
};
#[cfg(all(feature = "native", any(target_os = "macos", target_os = "ios")))]
pub use apple::{AppleCameraCore, AppleCameraRecorder, AppleRecordedMeta};
#[cfg(all(feature = "native", target_os = "windows"))]
pub use windows::WinCameraCore;
#[cfg(all(feature = "native", target_os = "linux"))]
pub use linux::LinuxCameraCore;
pub use lifecycle::{
    normalize_snapshot_quality, validate_and_clamp_manual_exposure,
    validate_and_clamp_white_balance, validate_and_clamp_zoom_ramp, ClampedManualExposure,
    ClampedWhiteBalance, ClampedZoomRamp, DiskSpacePolicy, DiskStopDecision, InterruptionAction,
    InterruptionStateMachine, ThermalDegradationAction, ThermalDegradationPolicy,
    DEFAULT_MIN_START_DISK_BYTES, DEFAULT_MIN_STOP_DISK_BYTES, DEFAULT_SNAPSHOT_QUALITY,
    MAX_WB_TEMPERATURE_K, MAX_WB_TINT, MAX_ZOOM_RAMP_RATE, MIN_WB_TEMPERATURE_K, MIN_WB_TINT,
    MIN_ZOOM_RAMP_RATE,
};
pub use policy::CAMERA_POLICY;
pub use memory::{MemoryCameraBackend, MemorySessionSnapshot};
#[cfg(feature = "native")]
pub use native::{CameraFrameHandler, CameraSessionClosedHandler, NativeCamera};
pub use negotiate::{
    clamp_controls_for_device, clamp_exposure_bias, clamp_fps, clamp_zoom, negotiate_format,
    negotiate_format_with_sink, resolve_max_photo_dimensions, select_device, NegotiatedFormat,
    NegotiatedSummary, UnsatisfiedConstraint,
};
pub use orientation::{
    map_sensor_point_to_view, map_sensor_rect_to_view, map_view_point_to_sensor,
    normalize_right_angle, resolve_preview_transform, NormalizedRect, ResolvedPreviewTransform,
};
pub use table::{
    CameraMirrorMode, CameraOrientationLock, CameraPreviewEvent, CameraPreviewTable,
    CameraResizeMode, ImageSampling,
};

pub const EVENT_DEVICE_LIST_CHANGED: u32 = spec::NVE_MOD_CAMERA_EVENT_DEVICE_LIST_CHANGED;
pub const EVENT_SESSION_STATE_CHANGED: u32 = spec::NVE_MOD_CAMERA_EVENT_SESSION_STATE_CHANGED;
pub const EVENT_INTERRUPTED: u32 = spec::NVE_MOD_CAMERA_EVENT_INTERRUPTED;
pub const EVENT_THERMAL_STATE_CHANGED: u32 = spec::NVE_MOD_CAMERA_EVENT_THERMAL_STATE_CHANGED;
pub const EVENT_RECORDING_PROGRESS: u32 = spec::NVE_MOD_CAMERA_EVENT_RECORDING_PROGRESS;
pub const EVENT_ERROR: u32 = spec::NVE_MOD_CAMERA_EVENT_ERROR;
pub const EVENT_VIDEO_EFFECTS_CHANGED: u32 = spec::NVE_MOD_CAMERA_EVENT_VIDEO_EFFECTS_CHANGED;

const _: () = {
    assert!(CameraPixelFormatKind::Bgra8 as u8 == FramePixelFormat::Bgra8 as u8);
    assert!(CameraPixelFormatKind::Rgba8 as u8 == FramePixelFormat::Rgba8 as u8);
    assert!(CameraPixelFormatKind::Nv12 as u8 == FramePixelFormat::Nv12 as u8);
    assert!(CameraPixelFormatKind::P010 as u8 == FramePixelFormat::P010 as u8);
    assert!(CameraPixelFormatKind::Yuv420_888 as u8 == FramePixelFormat::Yuv420_888 as u8);
};

impl From<CameraPixelFormatKind> for FramePixelFormat {
    #[inline]
    fn from(kind: CameraPixelFormatKind) -> Self {
        const MAP: [FramePixelFormat; 5] = [
            FramePixelFormat::Bgra8,
            FramePixelFormat::Rgba8,
            FramePixelFormat::Nv12,
            FramePixelFormat::P010,
            FramePixelFormat::Yuv420_888,
        ];
        MAP[kind as usize]
    }
}

/// Exact C-ABI POD size in bytes of [`CameraCapabilities`].
pub const CAMERA_CAPABILITIES_REPR_C_LEN: usize = 8;

const _: () = {
    assert!(size_of::<CameraCapabilities>() == CAMERA_CAPABILITIES_REPR_C_LEN);
    assert!(offset_of!(CameraCapabilities, has_camera) == 0);
    assert!(offset_of!(CameraCapabilities, supports_photo) == 1);
    assert!(offset_of!(CameraCapabilities, supports_video_recording) == 2);
    assert!(offset_of!(CameraCapabilities, supports_torch) == 3);
    assert!(offset_of!(CameraCapabilities, supports_multi_cam) == 4);
    assert!(offset_of!(CameraCapabilities, supports_hdr) == 5);
    assert!(offset_of!(CameraCapabilities, supports_raw) == 6);
    assert!(offset_of!(CameraCapabilities, max_concurrent_sessions) == 7);
};

/// Typed discriminant for `NVE_MOD_CAMERA_SERVICE_ID` push events.
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, nve_abi::ReprEnum)]
pub enum CameraEventKind {
    DeviceListChanged = 1,
    SessionStateChanged = 2,
    Interrupted = 3,
    ThermalStateChanged = 4,
    RecordingProgress = 5,
    Error = 6,
    VideoEffectsChanged = 7,
}

const _: () = {
    assert!(CameraEventKind::DeviceListChanged as u32 == EVENT_DEVICE_LIST_CHANGED);
    assert!(CameraEventKind::SessionStateChanged as u32 == EVENT_SESSION_STATE_CHANGED);
    assert!(CameraEventKind::Interrupted as u32 == EVENT_INTERRUPTED);
    assert!(CameraEventKind::ThermalStateChanged as u32 == EVENT_THERMAL_STATE_CHANGED);
    assert!(CameraEventKind::RecordingProgress as u32 == EVENT_RECORDING_PROGRESS);
    assert!(CameraEventKind::Error as u32 == EVENT_ERROR);
    assert!(CameraEventKind::VideoEffectsChanged as u32 == EVENT_VIDEO_EFFECTS_CHANGED);
};

/// Direct typed camera push event decoded from `DirectEventHub`.
#[derive(Debug, Clone, PartialEq)]
pub enum CameraEvent {
    DeviceListChanged,
    SessionStateChanged {
        session_id: u32,
        state: CameraSessionState,
    },
    Interrupted {
        session_id: u32,
        reason: CameraInterruptionReason,
    },
    ThermalStateChanged {
        state: CameraThermalState,
    },
    RecordingProgress {
        session_id: u32,
        duration_ms: u64,
        bytes_written: u64,
    },
    Error {
        session_id: u32,
        code: u32,
        message: String,
    },
    VideoEffectsChanged {
        session_id: u32,
        state: CameraVideoEffectsState,
    },
}

impl CameraEvent {
    /// Parses a `NVE_MOD_CAMERA_SERVICE_ID` Direct-FFI push event into [`CameraEvent`].
    #[inline]
    pub fn read_direct(event_id: u32, payload: &[u8]) -> Option<Self> {
        match CameraEventKind::try_from_u32(event_id)? {
            CameraEventKind::DeviceListChanged => {
                decode_camera_device_list_changed(payload)
                    .ok()
                    .map(|_| Self::DeviceListChanged)
            }
            CameraEventKind::SessionStateChanged => {
                decode_camera_session_state_changed(payload)
                    .ok()
                    .map(|ev| Self::SessionStateChanged {
                        session_id: ev.session_id,
                        state: ev.state,
                    })
            }
            CameraEventKind::Interrupted => {
                decode_camera_interrupted(payload)
                    .ok()
                    .map(|ev| Self::Interrupted {
                        session_id: ev.session_id,
                        reason: ev.reason,
                    })
            }
            CameraEventKind::ThermalStateChanged => {
                decode_camera_thermal_state_changed(payload)
                    .ok()
                    .map(|ev| Self::ThermalStateChanged { state: ev.state })
            }
            CameraEventKind::RecordingProgress => {
                decode_camera_recording_progress(payload)
                    .ok()
                    .map(|ev| Self::RecordingProgress {
                        session_id: ev.session_id,
                        duration_ms: ev.duration_ms,
                        bytes_written: ev.bytes_written,
                    })
            }
            CameraEventKind::Error => decode_camera_error(payload).ok().map(|ev| Self::Error {
                session_id: ev.session_id,
                code: ev.code,
                message: ev.message,
            }),
            CameraEventKind::VideoEffectsChanged => decode_camera_video_effects_changed(payload)
                .ok()
                .map(|ev| Self::VideoEffectsChanged {
                    session_id: ev.session_id,
                    state: ev.state,
                }),
        }
    }
}
