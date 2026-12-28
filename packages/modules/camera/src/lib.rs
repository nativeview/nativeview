//! Cross-platform camera capture for **Native View Engine**: live preview, still photos,
//! preview snapshots, pausable video recording, optical and manual 3A controls, OS video
//! effects, frame processing, and hardware-free testing.
//!
//! ![nativeview-camera feature bento](https://nativeview.org/assets/docs/bento/camera.svg)
//!
//! ## Quick Start
//!
//! Run a complete camera flow with [`MemoryCameraBackend`], a virtual camera for tests. In an
//! app, connect to the real camera with [`DirectCameraClient::new`], or inside a view with
//! `use_direct_host().client::<DirectCameraClient>()` so sessions close with the window; both
//! offer the same methods.
//!
//! ```rust
//! use nativeview_camera::{
//!     CameraFlashMode, CameraSessionConfig, MemoryCameraBackend, PhotoCaptureFormat,
//!     PhotoCaptureOptions,
//! };
//!
//! fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let camera = MemoryCameraBackend::new();
//!     let devices = camera.list_devices()?;
//!     let back = &devices[0];
//!
//!     let session_id = camera.open_session(CameraSessionConfig {
//!         device_id: back.id.clone(),
//!         enable_photo: true,
//!         active: true,
//!         ..CameraSessionConfig::default()
//!     })?;
//!
//!     let photo = camera.take_photo(
//!         session_id,
//!         PhotoCaptureOptions {
//!             flash: CameraFlashMode::Auto,
//!             quality: 90,
//!             enable_hdr: false,
//!             enable_shutter_sound: true,
//!             output_path: None,
//!             format: PhotoCaptureFormat::Jpeg,
//!             preserve_exif: true,
//!         },
//!     )?;
//!     assert!(photo.width > 0 && photo.height > 0);
//!
//!     camera.close_session(session_id)?;
//!     Ok(())
//! }
//! ```
//!
//! ## Supported Platforms
//!
//! - **iOS & macOS**: AVFoundation (photo JPEG/HEIF/RAW/ProRAW, video with pause/resume,
//!   multi-cam, manual 3A/WB on iOS, OS Video Effects).
//! - **Android**: CameraX + Camera2 interop (JPEG stills, video with pause/resume, manual
//!   3A/WB, `ImageAnalysis` frame processor).
//! - **Windows**: Media Foundation + D3D11/DXGI (JPEG stills, H.264/HEVC MP4 recording with
//!   pause/resume, driver-supported zoom & 3A controls).
//! - **Linux**: PipeWire (with XDG Camera Portal) and V4L2 fallback (JPEG stills, MJPEG-AVI
//!   recording with pause/resume, V4L2 controls).
//! - **Web**: `MediaDevices.getUserMedia`, `ImageCapture`, and `MediaRecorder` in
//!   secure contexts (`https://` / `localhost`).
//! - **Headless / Tests**: [`MemoryCameraBackend`] with virtual back/front devices and formats.
//!
//! ## Features
//!
//! - `spec` *(default)*: Client API, [`CameraPreviewTable`], format negotiation, orientation
//!   math, lifecycle helpers, [`FrameLease`], and [`MemoryCameraBackend`]. Links no OS camera
//!   frameworks.
//! - `native` *(opt-in)*: Compiles and links the platform OS camera core (`AppleCameraCore`,
//!   `WinCameraCore`, or `LinuxCameraCore`). Enable only in host binaries or hardware tests.
//! - `serde` *(opt-in)*: Enables `serde` derives on preview enum types.
//!
//! ## Documentation & Example
//!
//! - Full module guides: [Camera Docs](https://nativeview.org/docs/modules/camera) (colocated in
//!   `packages/modules/camera/docs/`)
//! - Runnable demo app: `packages/modules/camera/example/`

pub mod contract;
/// Camera types shared with every platform: devices, formats, session options, photo and video
/// requests, events, and error codes.
pub mod spec;

#[cfg(all(feature = "native", any(target_os = "macos", target_os = "ios")))]
pub mod apple;
pub mod barcode;
#[cfg(all(feature = "native", target_os = "windows"))]
pub mod windows;
pub mod frame;
pub mod hub;
pub mod lifecycle;
#[cfg(all(feature = "native", target_os = "linux"))]
pub mod linux;
pub mod memory;
#[cfg(feature = "native")]
pub mod native;
pub mod negotiate;
pub mod orientation;
pub mod policy;
pub mod table;
#[cfg(feature = "devtools")]
pub mod devtools;

use std::mem::size_of;

pub use frame::{
    CameraFrameProcessor, CpuFrameDesc, CpuPlanesGuard, ExternalFrameError, ExternalFrameLease,
    ExternalTextureId, FrameBackingKind, FrameBackpressureGate, FrameColorRange, FrameColorSpace,
    FrameLease, FramePermit, FramePixelFormat, FrameSourceId, FrameTransfer, FrameWakeFn, LatestFrameSlot,
    NvFrameMapCpuFn, NvFramePlane, NvFrameReleaseFn, NvFrameRetainFn, NvFrameUnmapCpuFn,
    NvMappedPlane, NvVideoFrame, OwnedFramePermit, DEFAULT_MAX_IN_FLIGHT_FRAMES,
    MAX_IN_FLIGHT_FRAMES, NV_FRAME_FLAG_CPU_MAPPABLE, NV_FRAME_FLAG_GPU_BACKED,
    NV_FRAME_FLAG_MIRRORED, NV_VIDEO_FRAME_MAX_PLANES, NV_VIDEO_FRAME_SIZE,
    NV_VIDEO_FRAME_VERSION,
};
pub use barcode::{
    barcode_format_allowed, normalize_barcode_throttle_ms, truncate_barcode_value,
    BarcodeThrottle, DecodedBarcode, DEFAULT_BARCODE_THROTTLE_MS, MAX_BARCODE_VALUE_BYTES,
};
#[cfg(not(target_arch = "wasm32"))]
pub use barcode::{
    decode_frame_qr, decode_qr_luma, decode_qr_luma_strided, decode_qr_luma_wire_into,
    encode_decoded_barcodes_wire_into, NV_CAMERA_BARCODE_BUFFER_TOO_SMALL,
};
pub use spec::{
    box_camera_host_ops, decode_camera_barcode_detected, decode_camera_device_list_changed,
    decode_camera_error, decode_camera_interrupted, decode_camera_recording_progress,
    decode_camera_session_state_changed, decode_camera_thermal_state_changed,
    decode_camera_video_effects_changed, emit_camera_barcode_detected,
    emit_camera_device_list_changed, emit_camera_error, emit_camera_interrupted,
    emit_camera_recording_progress, emit_camera_session_state_changed,
    emit_camera_thermal_state_changed, emit_camera_video_effects_changed,
    register_camera_wire_bridge, BarcodeDetected, BarcodeFormat, BarcodeScanConfig,
    CameraAsyncBackend, CameraBackend, CameraBarcodeDetectedEvent, CameraCapabilities,
    CameraConstraint, CameraConstraintKind, CameraContract, CameraDeviceInfo,
    CameraDeviceListChangedEvent, CameraDimensions, CameraErrorCode, CameraErrorEvent,
    CameraFlashMode, CameraFormatInfo, CameraInterruptedEvent, CameraInterruptionReason,
    CameraLensKind, CameraPermissionState, CameraPhotoQualityPrioritization,
    CameraPixelFormatKind, CameraPosition, CameraProvider, CameraReactionKind,
    CameraRecordingProgressEvent, CameraService, CameraSessionConfig, CameraSessionState,
    CameraSessionStateChangedEvent, CameraStabilizationMode, CameraThermalState,
    CameraThermalStateChangedEvent, CameraTorchMode, CameraVideoEffectKind,
    CameraVideoEffectsChangedEvent, CameraVideoEffectsState, CameraWhiteBalanceMode, CapturedPhoto,
    DirectCameraClient, NvModCameraHostOps, PhotoCaptureFormat, PhotoCaptureOptions,
    RecordedVideo, RecordingOptions, SnapshotOptions, NV_MOD_CAMERA_SCHEMA_HASH,
    NV_MOD_CAMERA_SERVICE_ID,
};

impl nativeview_host_services::ServiceSlot for CameraService {
    const SLOT: nativeview_host_services::ServiceSlotId = nativeview_host_services::SLOT_CAMERA;
}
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
pub use contract::CameraRules;
pub use hub::{camera_session_texture_id, CameraFrameHub, CAMERA_TEXTURE_ID_TAG};
pub use policy::{CAMERA_BARCODE_POLICY, CAMERA_POLICY};
pub use memory::{MemoryCameraBackend, MemorySessionSnapshot};
#[cfg(feature = "devtools")]
pub use devtools::{CAMERA_PLUGIN_ID, camera_devtools_plugin, register_camera_devtools};
#[cfg(feature = "native")]
pub use native::{CameraFrameHandler, CameraSessionClosedHandler, NativeCamera};
pub use negotiate::{
    clamp_controls_for_device, clamp_exposure_bias, clamp_fps, clamp_zoom, negotiate_format,
    negotiate_format_with_sink, resolve_max_photo_dimensions, select_device, NegotiatedFormat,
    NegotiatedSummary, UnsatisfiedConstraint,
};
pub use orientation::{
    map_sensor_point_to_view, map_sensor_point_to_view_framed, map_sensor_rect_to_view,
    map_sensor_rect_to_view_framed, map_view_point_to_sensor, map_view_point_to_sensor_framed,
    map_visible_view_point_to_sensor_framed, normalize_right_angle, resolve_preview_transform,
    NormalizedRect, ResolvedPreviewTransform,
};
pub use table::{
    CameraMirrorMode, CameraOrientationLock, CameraPreviewEvent, CameraPreviewTable,
    CameraPreviewTableValue, CameraResizeMode, CameraSessionId, Framing, ImageFit, ImageSampling,
    ObjectPosition, ViewBox,
};

/// Event id of [`CameraEvent::DeviceListChanged`], for `use_direct_event`.
pub const EVENT_DEVICE_LIST_CHANGED: u32 = spec::NV_MOD_CAMERA_EVENT_DEVICE_LIST_CHANGED;
/// Event id of [`CameraEvent::SessionStateChanged`].
pub const EVENT_SESSION_STATE_CHANGED: u32 = spec::NV_MOD_CAMERA_EVENT_SESSION_STATE_CHANGED;
/// Event id of [`CameraEvent::Interrupted`].
pub const EVENT_INTERRUPTED: u32 = spec::NV_MOD_CAMERA_EVENT_INTERRUPTED;
/// Event id of [`CameraEvent::ThermalStateChanged`].
pub const EVENT_THERMAL_STATE_CHANGED: u32 = spec::NV_MOD_CAMERA_EVENT_THERMAL_STATE_CHANGED;
/// Event id of [`CameraEvent::RecordingProgress`].
pub const EVENT_RECORDING_PROGRESS: u32 = spec::NV_MOD_CAMERA_EVENT_RECORDING_PROGRESS;
/// Event id of [`CameraEvent::Error`].
pub const EVENT_ERROR: u32 = spec::NV_MOD_CAMERA_EVENT_ERROR;
/// Event id of [`CameraEvent::VideoEffectsChanged`].
pub const EVENT_VIDEO_EFFECTS_CHANGED: u32 = spec::NV_MOD_CAMERA_EVENT_VIDEO_EFFECTS_CHANGED;
/// Event id of [`CameraEvent::BarcodeDetected`].
pub const EVENT_BARCODE_DETECTED: u32 = spec::NV_MOD_CAMERA_EVENT_BARCODE_DETECTED;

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

/// Size in bytes of [`CameraCapabilities`] as the host passes it.
pub const CAMERA_CAPABILITIES_REPR_C_LEN: usize = 8;

const _: () = {
    assert!(size_of::<CameraCapabilities>() == CAMERA_CAPABILITIES_REPR_C_LEN);
};

/// Which camera event an event id stands for; see [`CameraEvent`] for the meaning of each.
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, nativeview_abi::ReprEnum)]
pub enum CameraEventKind {
    /// [`CameraEvent::DeviceListChanged`].
    DeviceListChanged = 1,
    /// [`CameraEvent::SessionStateChanged`].
    SessionStateChanged = 2,
    /// [`CameraEvent::Interrupted`].
    Interrupted = 3,
    /// [`CameraEvent::ThermalStateChanged`].
    ThermalStateChanged = 4,
    /// [`CameraEvent::RecordingProgress`].
    RecordingProgress = 5,
    /// [`CameraEvent::Error`].
    Error = 6,
    /// [`CameraEvent::VideoEffectsChanged`].
    VideoEffectsChanged = 7,
    /// [`CameraEvent::BarcodeDetected`].
    BarcodeDetected = 8,
}

const _: () = {
    assert!(CameraEventKind::DeviceListChanged as u32 == EVENT_DEVICE_LIST_CHANGED);
    assert!(CameraEventKind::SessionStateChanged as u32 == EVENT_SESSION_STATE_CHANGED);
    assert!(CameraEventKind::Interrupted as u32 == EVENT_INTERRUPTED);
    assert!(CameraEventKind::ThermalStateChanged as u32 == EVENT_THERMAL_STATE_CHANGED);
    assert!(CameraEventKind::RecordingProgress as u32 == EVENT_RECORDING_PROGRESS);
    assert!(CameraEventKind::Error as u32 == EVENT_ERROR);
    assert!(CameraEventKind::VideoEffectsChanged as u32 == EVENT_VIDEO_EFFECTS_CHANGED);
    assert!(CameraEventKind::BarcodeDetected as u32 == EVENT_BARCODE_DETECTED);
};

/// Something the camera host reports on its own, decoded with [`CameraEvent::read_direct`].
#[derive(Debug, Clone, PartialEq)]
pub enum CameraEvent {
    /// A camera was connected or disconnected; call `list_devices` again.
    DeviceListChanged,
    /// A session changed state.
    SessionStateChanged {
        /// The session, as returned by `open_session`.
        session_id: u32,
        /// The new state.
        state: CameraSessionState,
    },
    /// The OS stopped a running session; it resumes on its own when the cause ends.
    Interrupted {
        /// The stopped session.
        session_id: u32,
        /// Why it stopped.
        reason: CameraInterruptionReason,
    },
    /// The device's temperature level changed.
    ThermalStateChanged {
        /// The new level.
        state: CameraThermalState,
    },
    /// Sent periodically while recording.
    RecordingProgress {
        /// The recording session.
        session_id: u32,
        /// Recorded length so far in milliseconds, excluding paused time.
        duration_ms: u64,
        /// File size so far in bytes.
        bytes_written: u64,
    },
    /// Something went wrong after a call returned, e.g. the disk filled up while recording.
    Error {
        /// The affected session, or `0` when no session is involved.
        session_id: u32,
        /// A [`CameraErrorCode`] value, e.g. `1001` ([`CameraErrorCode::DiskFull`]).
        code: u32,
        /// Description for logs, e.g. `"disk full"`; not localized.
        message: String,
    },
    /// The video effects state changed, from the app or from the OS menu.
    VideoEffectsChanged {
        /// The session the state belongs to.
        session_id: u32,
        /// The new state.
        state: CameraVideoEffectsState,
    },
    /// A barcode or QR code was decoded on a live capture session.
    BarcodeDetected(BarcodeDetected),
}

impl CameraEvent {
    /// Decodes an event the camera service delivered (event id and payload, as received by a
    /// `use_direct_event(NV_MOD_CAMERA_SERVICE_ID, ...)` handler). Returns `None` for ids that
    /// are not camera events or for malformed payloads.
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
            CameraEventKind::BarcodeDetected => decode_camera_barcode_detected(payload)
                .ok()
                .map(|ev| Self::BarcodeDetected(ev.barcode)),
        }
    }
}

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}

    #[doc = include_str!("../docs/getting-started.mdx")]
    mod getting_started {}

    #[doc = include_str!("../docs/devices-and-formats.mdx")]
    mod devices_and_formats {}

    #[doc = include_str!("../docs/preview-and-coordinates.mdx")]
    mod preview_and_coordinates {}

    #[doc = include_str!("../docs/capture-photo-and-video.mdx")]
    mod capture_photo_and_video {}

    #[doc = include_str!("../docs/controls-and-effects.mdx")]
    mod controls_and_effects {}

    #[doc = include_str!("../docs/frame-processors.mdx")]
    mod frame_processors {}

    #[doc = include_str!("../docs/lifecycle-and-testing.mdx")]
    mod lifecycle_and_testing {}
}
