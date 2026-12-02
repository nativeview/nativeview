//! Cross-platform native OS camera handle (`NativeCamera`).
//!
//! On Apple (`macOS` / `iOS`), delegates directly to the canonical [`crate::apple::AppleCameraCore`]
//! (exposing its codegen'd [`NveModCameraHostOps`] directly with zero duplicate Rust marshalling).
//! On other platforms (pending their dedicated native slices), returns `Unsupported`.

use std::fmt;
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
use std::sync::Arc;

use nve_abi::{NveDirectEventSink, OwnedHostOps};
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
use nve_host_services::ServiceError;
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
use nve_resources::external_frame::ExternalFrameLease;

use crate::NveModCameraHostOps;
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
use crate::{
    box_camera_backend_host_ops, CameraBackend, CameraCapabilities, CameraDeviceInfo,
    CameraFormatInfo, CameraPermissionState, CameraSessionConfig, CameraTorchMode, CapturedPhoto,
    PhotoCaptureOptions, RecordedVideo, RecordingOptions,
};

#[cfg(any(target_os = "macos", target_os = "ios"))]
pub use crate::apple::{CameraFrameHandler, CameraSessionClosedHandler};

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
/// Callback receiving ownership of every zero-copy [`ExternalFrameLease`] emitted by a live
/// native camera session.
pub type CameraFrameHandler = Arc<dyn Fn(u32, ExternalFrameLease) + Send + Sync>;

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
/// Callback invoked whenever a camera session closes so consumers can evict cached frames.
pub type CameraSessionClosedHandler = Arc<dyn Fn(u32) + Send + Sync>;

/// Cross-platform native camera service registered into `DirectHostRegistry::global()`.
#[derive(Clone)]
pub struct NativeCamera {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    inner: crate::apple::AppleCameraCore,
}

impl fmt::Debug for NativeCamera {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NativeCamera").finish()
    }
}

impl Default for NativeCamera {
    fn default() -> Self {
        Self::new()
    }
}

impl NativeCamera {
    #[must_use]
    pub fn new() -> Self {
        Self {
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            inner: crate::apple::AppleCameraCore::new(),
        }
    }

    #[must_use]
    pub fn with_event_sink(sink: NveDirectEventSink) -> Self {
        let this = Self::new();
        this.set_event_sink(Some(sink));
        this
    }

    pub fn set_event_sink(&self, sink: Option<NveDirectEventSink>) {
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        self.inner.set_event_sink(sink);
        #[cfg(not(any(target_os = "macos", target_os = "ios")))]
        let _ = sink;
    }

    pub fn set_frame_handler(&self, handler: Option<CameraFrameHandler>) {
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        self.inner.set_frame_handler(handler);
        #[cfg(not(any(target_os = "macos", target_os = "ios")))]
        let _ = handler;
    }

    pub fn set_session_closed_handler(&self, handler: Option<CameraSessionClosedHandler>) {
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        self.inner.set_session_closed_handler(handler);
        #[cfg(not(any(target_os = "macos", target_os = "ios")))]
        let _ = handler;
    }

    /// Returns a lifetime-safe [`OwnedHostOps<NveModCameraHostOps>`] ready for
    /// `DirectHostRegistry::global()` registration.
    #[must_use]
    pub fn to_owned_host_ops(&self) -> OwnedHostOps<NveModCameraHostOps> {
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        {
            self.inner.to_owned_host_ops()
        }
        #[cfg(not(any(target_os = "macos", target_os = "ios")))]
        {
            box_camera_backend_host_ops(Arc::new(UnsupportedCameraBackend))
        }
    }

    #[cfg(any(target_os = "macos", target_os = "ios"))]
    #[inline]
    pub fn apple_core(&self) -> &crate::apple::AppleCameraCore {
        &self.inner
    }
}

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
struct UnsupportedCameraBackend;

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
impl CameraBackend for UnsupportedCameraBackend {
    fn capabilities(&self) -> Result<CameraCapabilities, ServiceError> {
        Ok(CameraCapabilities::default())
    }
    fn check_permission(&self, _include_audio: bool) -> Result<CameraPermissionState, ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn request_permission(
        &self,
        _include_audio: bool,
    ) -> Result<CameraPermissionState, ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn list_devices(&self) -> Result<Vec<CameraDeviceInfo>, ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn list_formats(&self, _device_id: &str) -> Result<Vec<CameraFormatInfo>, ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn open_session(&self, _config: CameraSessionConfig) -> Result<u32, ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn configure_session(
        &self,
        _session_id: u32,
        _config: CameraSessionConfig,
    ) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn set_active(&self, _session_id: u32, _active: bool) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn close_session(&self, _session_id: u32) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn set_zoom(&self, _session_id: u32, _zoom: f32) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn set_torch(&self, _session_id: u32, _mode: CameraTorchMode) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn focus_point(&self, _session_id: u32, _x: f32, _y: f32) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn set_exposure_bias(&self, _session_id: u32, _ev: f32) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn take_photo(
        &self,
        _session_id: u32,
        _opts: PhotoCaptureOptions,
    ) -> Result<CapturedPhoto, ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn start_recording(
        &self,
        _session_id: u32,
        _opts: RecordingOptions,
    ) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn pause_recording(&self, _session_id: u32) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn resume_recording(&self, _session_id: u32) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn stop_recording(&self, _session_id: u32) -> Result<RecordedVideo, ServiceError> {
        Err(ServiceError::Unsupported)
    }
}
