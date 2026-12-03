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
use std::sync::Arc;

use nve_abi::{NveModStatus, OwnedHostOps, SurfaceToken};
use nve_host_services::{ServiceError, ServiceSlot, ServiceSlotId, SLOT_CAMERA};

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
pub use spec::{
    box_camera_host_ops, decode_camera_device_list_changed, decode_camera_error,
    decode_camera_interrupted, decode_camera_recording_progress,
    decode_camera_session_state_changed, decode_camera_thermal_state_changed,
    emit_camera_device_list_changed, emit_camera_error, emit_camera_interrupted,
    emit_camera_recording_progress, emit_camera_session_state_changed,
    emit_camera_thermal_state_changed, register_camera_wire_bridge, CameraCapabilities,
    CameraConstraint, CameraConstraintKind, CameraDeviceInfo, CameraDeviceListChangedEvent,
    CameraDimensions, CameraErrorCode, CameraErrorEvent, CameraFlashMode, CameraFormatInfo,
    CameraInterruptedEvent, CameraInterruptionReason, CameraLensKind, CameraPermissionState,
    CameraPhotoQualityPrioritization, CameraPixelFormatKind, CameraPosition,
    CameraRecordingProgressEvent, CameraSessionConfig, CameraSessionState,
    CameraSessionStateChangedEvent, CameraStabilizationMode, CameraThermalState,
    CameraThermalStateChangedEvent, CameraTorchMode, CameraWhiteBalanceMode, CapturedPhoto,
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
}

const _: () = {
    assert!(CameraEventKind::DeviceListChanged as u32 == EVENT_DEVICE_LIST_CHANGED);
    assert!(CameraEventKind::SessionStateChanged as u32 == EVENT_SESSION_STATE_CHANGED);
    assert!(CameraEventKind::Interrupted as u32 == EVENT_INTERRUPTED);
    assert!(CameraEventKind::ThermalStateChanged as u32 == EVENT_THERMAL_STATE_CHANGED);
    assert!(CameraEventKind::RecordingProgress as u32 == EVENT_RECORDING_PROGRESS);
    assert!(CameraEventKind::Error as u32 == EVENT_ERROR);
};

/// Direct typed camera push event decoded from `DirectEventHub`.
#[derive(Debug, Clone, PartialEq, Eq)]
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
        }
    }
}

/// Direct typed in-process backend trait for the camera control plane (`SLOT_CAMERA`).
pub trait CameraBackend: Send + Sync {
    fn capabilities(&self) -> Result<CameraCapabilities, ServiceError>;
    fn check_permission(&self, include_audio: bool) -> Result<CameraPermissionState, ServiceError>;
    fn request_permission(
        &self,
        include_audio: bool,
    ) -> Result<CameraPermissionState, ServiceError>;
    fn list_devices(&self) -> Result<Vec<CameraDeviceInfo>, ServiceError>;
    fn list_formats(&self, device_id: &str) -> Result<Vec<CameraFormatInfo>, ServiceError>;
    fn open_session(&self, config: CameraSessionConfig) -> Result<u32, ServiceError>;
    fn open_session_for_surface(
        &self,
        _surface: SurfaceToken,
        config: CameraSessionConfig,
    ) -> Result<u32, ServiceError> {
        self.open_session(config)
    }
    fn on_surface_teardown(&self, _surface: SurfaceToken) {}
    fn configure_session(
        &self,
        session_id: u32,
        config: CameraSessionConfig,
    ) -> Result<(), ServiceError>;
    fn set_active(&self, session_id: u32, active: bool) -> Result<(), ServiceError>;
    fn close_session(&self, session_id: u32) -> Result<(), ServiceError>;
    fn set_zoom(&self, session_id: u32, zoom: f32) -> Result<(), ServiceError>;
    fn set_torch(&self, session_id: u32, mode: CameraTorchMode) -> Result<(), ServiceError>;
    fn focus_point(&self, session_id: u32, x: f32, y: f32) -> Result<(), ServiceError>;
    fn set_exposure_bias(&self, session_id: u32, ev: f32) -> Result<(), ServiceError>;
    fn ramp_zoom(&self, session_id: u32, zoom: f32, rate: f32) -> Result<(), ServiceError>;
    fn cancel_zoom_ramp(&self, session_id: u32) -> Result<(), ServiceError>;
    fn set_manual_exposure(
        &self,
        session_id: u32,
        iso: f32,
        duration_ns: u64,
    ) -> Result<(), ServiceError>;
    fn set_white_balance(
        &self,
        session_id: u32,
        mode: CameraWhiteBalanceMode,
        temperature_k: f32,
        tint: f32,
    ) -> Result<(), ServiceError>;
    fn set_3a_lock(
        &self,
        session_id: u32,
        lock_af: bool,
        lock_ae: bool,
        lock_awb: bool,
    ) -> Result<(), ServiceError>;
    fn take_photo(
        &self,
        session_id: u32,
        opts: PhotoCaptureOptions,
    ) -> Result<CapturedPhoto, ServiceError>;
    fn take_snapshot(
        &self,
        session_id: u32,
        opts: SnapshotOptions,
    ) -> Result<CapturedPhoto, ServiceError>;
    fn start_recording(
        &self,
        session_id: u32,
        opts: RecordingOptions,
    ) -> Result<(), ServiceError>;
    fn pause_recording(&self, session_id: u32) -> Result<(), ServiceError>;
    fn resume_recording(&self, session_id: u32) -> Result<(), ServiceError>;
    fn stop_recording(&self, session_id: u32) -> Result<RecordedVideo, ServiceError>;
}

impl ServiceSlot for dyn CameraBackend {
    const SLOT: ServiceSlotId = SLOT_CAMERA;
}

struct OwnedBackendAdapter<B: CameraBackend + ?Sized>(Arc<B>);

impl<B: CameraBackend + ?Sized> spec::CameraBackend for OwnedBackendAdapter<B> {
    #[inline]
    fn capabilities(&self, _surface: SurfaceToken) -> Result<CameraCapabilities, NveModStatus> {
        self.0.capabilities().map_err(NveModStatus::from)
    }

    #[inline]
    fn check_permission(
        &self,
        _surface: SurfaceToken,
        include_audio: bool,
    ) -> Result<CameraPermissionState, NveModStatus> {
        self.0
            .check_permission(include_audio)
            .map_err(NveModStatus::from)
    }

    #[inline]
    fn list_devices(&self, _surface: SurfaceToken) -> Result<Vec<CameraDeviceInfo>, NveModStatus> {
        self.0.list_devices().map_err(NveModStatus::from)
    }

    #[inline]
    fn list_formats(
        &self,
        _surface: SurfaceToken,
        device_id: &str,
    ) -> Result<Vec<CameraFormatInfo>, NveModStatus> {
        self.0.list_formats(device_id).map_err(NveModStatus::from)
    }

    #[inline]
    fn set_active(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        active: bool,
    ) -> Result<(), NveModStatus> {
        self.0
            .set_active(session_id, active)
            .map_err(NveModStatus::from)
    }

    #[inline]
    fn close_session(&self, _surface: SurfaceToken, session_id: u32) -> Result<(), NveModStatus> {
        self.0.close_session(session_id).map_err(NveModStatus::from)
    }

    #[inline]
    fn set_zoom(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        zoom: f32,
    ) -> Result<(), NveModStatus> {
        self.0
            .set_zoom(session_id, zoom)
            .map_err(NveModStatus::from)
    }

    #[inline]
    fn set_torch(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        mode: CameraTorchMode,
    ) -> Result<(), NveModStatus> {
        self.0
            .set_torch(session_id, mode)
            .map_err(NveModStatus::from)
    }

    #[inline]
    fn focus_point(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        x: f32,
        y: f32,
    ) -> Result<(), NveModStatus> {
        self.0
            .focus_point(session_id, x, y)
            .map_err(NveModStatus::from)
    }

    #[inline]
    fn set_exposure_bias(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        ev: f32,
    ) -> Result<(), NveModStatus> {
        self.0
            .set_exposure_bias(session_id, ev)
            .map_err(NveModStatus::from)
    }

    #[inline]
    fn ramp_zoom(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        zoom: f32,
        rate: f32,
    ) -> Result<(), NveModStatus> {
        self.0
            .ramp_zoom(session_id, zoom, rate)
            .map_err(NveModStatus::from)
    }

    #[inline]
    fn cancel_zoom_ramp(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
    ) -> Result<(), NveModStatus> {
        self.0
            .cancel_zoom_ramp(session_id)
            .map_err(NveModStatus::from)
    }

    #[inline]
    fn set_manual_exposure(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        iso: f32,
        duration_ns: u64,
    ) -> Result<(), NveModStatus> {
        self.0
            .set_manual_exposure(session_id, iso, duration_ns)
            .map_err(NveModStatus::from)
    }

    #[inline]
    fn set_white_balance(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        mode: CameraWhiteBalanceMode,
        temperature_k: f32,
        tint: f32,
    ) -> Result<(), NveModStatus> {
        self.0
            .set_white_balance(session_id, mode, temperature_k, tint)
            .map_err(NveModStatus::from)
    }

    #[inline]
    fn set_3a_lock(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        lock_af: bool,
        lock_ae: bool,
        lock_awb: bool,
    ) -> Result<(), NveModStatus> {
        self.0
            .set_3a_lock(session_id, lock_af, lock_ae, lock_awb)
            .map_err(NveModStatus::from)
    }

    #[inline]
    fn pause_recording(&self, _surface: SurfaceToken, session_id: u32) -> Result<(), NveModStatus> {
        self.0
            .pause_recording(session_id)
            .map_err(NveModStatus::from)
    }

    #[inline]
    fn resume_recording(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
    ) -> Result<(), NveModStatus> {
        self.0
            .resume_recording(session_id)
            .map_err(NveModStatus::from)
    }

    #[inline]
    fn on_surface_teardown(&self, surface: SurfaceToken) {
        self.0.on_surface_teardown(surface);
    }
}

impl<B: CameraBackend + ?Sized> spec::CameraAsyncBackend for OwnedBackendAdapter<B> {
    #[inline]
    fn request_permission(
        &self,
        _surface: SurfaceToken,
        include_audio: bool,
        on_done: Box<dyn FnOnce(Result<CameraPermissionState, NveModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(
            self.0
                .request_permission(include_audio)
                .map_err(NveModStatus::from),
        );
        None
    }

    #[inline]
    fn open_session(
        &self,
        surface: SurfaceToken,
        config: CameraSessionConfig,
        on_done: Box<dyn FnOnce(Result<u32, NveModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(
            self.0
                .open_session_for_surface(surface, config)
                .map_err(NveModStatus::from),
        );
        None
    }

    #[inline]
    fn configure_session(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        config: CameraSessionConfig,
        on_done: Box<dyn FnOnce(Result<(), NveModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(
            self.0
                .configure_session(session_id, config)
                .map_err(NveModStatus::from),
        );
        None
    }

    #[inline]
    fn take_photo(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        opts: PhotoCaptureOptions,
        on_done: Box<dyn FnOnce(Result<CapturedPhoto, NveModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(
            self.0
                .take_photo(session_id, opts)
                .map_err(NveModStatus::from),
        );
        None
    }

    #[inline]
    fn take_snapshot(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        opts: SnapshotOptions,
        on_done: Box<dyn FnOnce(Result<CapturedPhoto, NveModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(
            self.0
                .take_snapshot(session_id, opts)
                .map_err(NveModStatus::from),
        );
        None
    }

    #[inline]
    fn start_recording(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        opts: RecordingOptions,
        on_done: Box<dyn FnOnce(Result<(), NveModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(
            self.0
                .start_recording(session_id, opts)
                .map_err(NveModStatus::from),
        );
        None
    }

    #[inline]
    fn stop_recording(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        on_done: Box<dyn FnOnce(Result<RecordedVideo, NveModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(
            self.0
                .stop_recording(session_id)
                .map_err(NveModStatus::from),
        );
        None
    }
}

/// Boxes any [`CameraBackend`] into a Direct-First C-ABI [`NveModCameraHostOps`] table.
pub fn box_camera_backend_host_ops<B: CameraBackend + ?Sized + 'static>(
    backend: Arc<B>,
) -> OwnedHostOps<NveModCameraHostOps> {
    box_camera_host_ops(Arc::new(OwnedBackendAdapter(backend)))
}
