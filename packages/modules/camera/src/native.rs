//! Cross-platform native OS camera handle (`NativeCamera`) with integrated drop-newest
//! [`FrameBackpressureGate`] and zero-copy [`CameraFrameProcessor`] pipeline.
//!
//! - On Apple (`macOS` / `iOS`), delegates directly to [`crate::apple::AppleCameraCore`].
//! - On Windows (`windows`), delegates directly to [`crate::windows::WinCameraCore`].
//! - On Linux, delegates directly to [`crate::linux::LinuxCameraCore`] (PipeWire / Portal / V4L2).
//! - On other platforms (pending their dedicated native slices), returns `Unsupported`.

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(all(feature = "native-core", any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux")))]
use std::sync::Mutex;
use std::sync::{Arc, RwLock};

use nve_abi::{NveDirectEventSink, OwnedHostOps};
#[cfg(not(all(feature = "native-core", any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux"))))]
use nve_host_services::ServiceError;

use crate::frame::{
    CameraFrameProcessor, FrameBackpressureGate, FrameLease, DEFAULT_MAX_IN_FLIGHT_FRAMES,
};
pub use crate::native_bridge::{CameraFrameHandler, CameraSessionClosedHandler};
use crate::NveModCameraHostOps;
#[cfg(not(all(feature = "native-core", any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux"))))]
use crate::{
    box_camera_backend_host_ops, CameraBackend, CameraCapabilities, CameraDeviceInfo,
    CameraFormatInfo, CameraPermissionState, CameraSessionConfig, CameraTorchMode,
    CameraWhiteBalanceMode, CapturedPhoto, PhotoCaptureOptions, RecordedVideo, RecordingOptions,
};

#[derive(Default)]
struct FrameConsumers {
    handler: Option<CameraFrameHandler>,
    processor: Option<Arc<dyn CameraFrameProcessor>>,
}

struct NativeFramePipeline {
    gate: Arc<FrameBackpressureGate>,
    consumers: RwLock<FrameConsumers>,
    #[cfg(all(feature = "native-core", any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux")))]
    bridge_sync: Mutex<()>,
    processed_frames: AtomicU64,
}

impl NativeFramePipeline {
    fn new(max_in_flight: u32) -> Self {
        Self {
            gate: Arc::new(FrameBackpressureGate::new(max_in_flight)),
            consumers: RwLock::new(FrameConsumers::default()),
            #[cfg(all(feature = "native-core", any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux")))]
            bridge_sync: Mutex::new(()),
            processed_frames: AtomicU64::new(0),
        }
    }

    /// Routes one zero-copy [`FrameLease`] to the preview handler (if attached) and through the
    /// drop-newest [`FrameBackpressureGate`] to the [`CameraFrameProcessor`] (if attached).
    ///
    /// Returns `true` if delivered (or if no processor is attached), `false` if dropped due to
    /// backpressure saturation.
    fn dispatch_frame(&self, session_id: u32, lease: FrameLease) -> bool {
        let (handler, processor) = {
            let guard = self.consumers.read().unwrap_or_else(|e| e.into_inner());
            (guard.handler.clone(), guard.processor.clone())
        };

        if let Some(cb) = handler {
            if processor.is_some() {
                cb(session_id, lease.clone());
            } else {
                cb(session_id, lease);
                return true;
            }
        }

        let Some(proc_cb) = processor else {
            return true;
        };

        let Some(_permit) = self.gate.try_acquire() else {
            return false;
        };
        proc_cb.on_frame(&lease);
        self.processed_frames.fetch_add(1, Ordering::Relaxed);
        true
    }
}

/// Cross-platform native camera service registered into `DirectHostRegistry::global()`.
#[derive(Clone)]
pub struct NativeCamera {
    #[cfg(all(feature = "native-core", any(target_os = "macos", target_os = "ios")))]
    inner: crate::apple::AppleCameraCore,
    #[cfg(all(feature = "native-core", target_os = "windows"))]
    inner: crate::windows::WinCameraCore,
    #[cfg(all(feature = "native-core", target_os = "linux"))]
    inner: crate::linux::LinuxCameraCore,
    pipeline: Arc<NativeFramePipeline>,
}

impl fmt::Debug for NativeCamera {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NativeCamera")
            .field("in_flight_frames", &self.in_flight_frames())
            .field("dropped_frames", &self.dropped_frames())
            .field("processed_frames", &self.processed_frames())
            .finish()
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
        Self::with_max_in_flight(DEFAULT_MAX_IN_FLIGHT_FRAMES)
    }

    /// Creates a [`NativeCamera`] whose [`FrameBackpressureGate`] caps concurrent in-flight
    /// frame-processor executions to `max_in_flight` (clamped to `1..=3`).
    #[must_use]
    pub fn with_max_in_flight(max_in_flight: u32) -> Self {
        Self {
            #[cfg(all(feature = "native-core", any(target_os = "macos", target_os = "ios")))]
            inner: crate::apple::AppleCameraCore::new(),
            #[cfg(all(feature = "native-core", target_os = "windows"))]
            inner: crate::windows::WinCameraCore::new(),
            #[cfg(all(feature = "native-core", target_os = "linux"))]
            inner: crate::linux::LinuxCameraCore::new(),
            pipeline: Arc::new(NativeFramePipeline::new(max_in_flight)),
        }
    }

    #[must_use]
    pub fn with_event_sink(sink: NveDirectEventSink) -> Self {
        let this = Self::new();
        this.set_event_sink(Some(sink));
        this
    }

    pub fn set_event_sink(&self, sink: Option<NveDirectEventSink>) {
        #[cfg(all(feature = "native-core", any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux")))]
        self.inner.set_event_sink(sink);
        #[cfg(not(all(feature = "native-core", any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux"))))]
        let _ = sink;
    }

    #[cfg(all(feature = "native-core", any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux")))]
    fn sync_native_frame_bridge_locked(&self, has_any_consumer: bool) {
        if has_any_consumer {
            let pipe = Arc::clone(&self.pipeline);
            self.inner
                .set_frame_handler(Some(Arc::new(move |session_id, lease| {
                    let _ = pipe.dispatch_frame(session_id, lease);
                })));
        } else {
            self.inner.set_frame_handler(None);
        }
    }

    fn update_consumers(&self, f: impl FnOnce(&mut FrameConsumers)) {
        #[cfg(all(feature = "native-core", any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux")))]
        let _sync_guard = self
            .pipeline
            .bridge_sync
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let has_any = {
            let mut guard = self
                .pipeline
                .consumers
                .write()
                .unwrap_or_else(|e| e.into_inner());
            f(&mut guard);
            guard.handler.is_some() || guard.processor.is_some()
        };
        #[cfg(all(feature = "native-core", any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux")))]
        self.sync_native_frame_bridge_locked(has_any);
        #[cfg(not(all(feature = "native-core", any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux"))))]
        let _ = has_any;
    }

    /// Attaches or clears the preview frame handler (e.g., `CameraFrameHub` publisher).
    pub fn set_frame_handler(&self, handler: Option<CameraFrameHandler>) {
        self.update_consumers(|c| c.handler = handler);
    }

    /// Attaches or clears a zero-copy [`CameraFrameProcessor`] gated by the drop-newest
    /// [`FrameBackpressureGate`].
    pub fn set_frame_processor(&self, processor: Option<Arc<dyn CameraFrameProcessor>>) {
        self.update_consumers(|c| c.processor = processor);
    }

    /// Pushes one zero-copy [`FrameLease`] through the preview handler and backpressure-gated
    /// [`CameraFrameProcessor`]. Returns `false` iff dropped by [`FrameBackpressureGate`].
    #[inline]
    pub fn dispatch_frame(&self, session_id: u32, lease: FrameLease) -> bool {
        self.pipeline.dispatch_frame(session_id, lease)
    }

    /// Returns the shared [`FrameBackpressureGate`] guarding concurrent frame processing.
    #[must_use]
    #[inline]
    pub fn backpressure_gate(&self) -> &Arc<FrameBackpressureGate> {
        &self.pipeline.gate
    }

    /// Current number of frame-processor executions in flight (`0..=max_in_flight`).
    #[must_use]
    #[inline]
    pub fn in_flight_frames(&self) -> u32 {
        self.pipeline.gate.in_flight()
    }

    /// Total frames dropped under drop-newest backpressure saturation.
    #[must_use]
    #[inline]
    pub fn dropped_frames(&self) -> u64 {
        self.pipeline.gate.dropped_frames()
    }

    /// Total frames completed by the attached [`CameraFrameProcessor`].
    #[must_use]
    #[inline]
    pub fn processed_frames(&self) -> u64 {
        self.pipeline.processed_frames.load(Ordering::Relaxed)
    }

    pub fn set_session_closed_handler(&self, handler: Option<CameraSessionClosedHandler>) {
        #[cfg(all(feature = "native-core", any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux")))]
        self.inner.set_session_closed_handler(handler);
        #[cfg(not(all(feature = "native-core", any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux"))))]
        let _ = handler;
    }

    /// Returns a lifetime-safe [`OwnedHostOps<NveModCameraHostOps>`] ready for
    /// `DirectHostRegistry::global()` registration.
    #[must_use]
    pub fn to_owned_host_ops(&self) -> OwnedHostOps<NveModCameraHostOps> {
        #[cfg(all(feature = "native-core", any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux")))]
        {
            self.inner.to_owned_host_ops()
        }
        #[cfg(not(all(feature = "native-core", any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux"))))]
        {
            box_camera_backend_host_ops(Arc::new(UnsupportedCameraBackend))
        }
    }

    #[cfg(all(feature = "native-core", any(target_os = "macos", target_os = "ios")))]
    #[inline]
    pub fn apple_core(&self) -> &crate::apple::AppleCameraCore {
        &self.inner
    }

    #[cfg(all(feature = "native-core", target_os = "windows"))]
    #[inline]
    pub fn windows_core(&self) -> &crate::windows::WinCameraCore {
        &self.inner
    }

    #[cfg(all(feature = "native-core", target_os = "linux"))]
    #[inline]
    pub fn linux_core(&self) -> &crate::linux::LinuxCameraCore {
        &self.inner
    }
}

#[cfg(not(all(feature = "native-core", any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux"))))]
struct UnsupportedCameraBackend;

#[cfg(not(all(feature = "native-core", any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux"))))]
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
    fn ramp_zoom(&self, _session_id: u32, _zoom: f32, _rate: f32) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn cancel_zoom_ramp(&self, _session_id: u32) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn set_manual_exposure(
        &self,
        _session_id: u32,
        _iso: f32,
        _duration_ns: u64,
    ) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn set_white_balance(
        &self,
        _session_id: u32,
        _mode: CameraWhiteBalanceMode,
        _temperature_k: f32,
        _tint: f32,
    ) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn set_3a_lock(
        &self,
        _session_id: u32,
        _lock_af: bool,
        _lock_ae: bool,
        _lock_awb: bool,
    ) -> Result<(), ServiceError> {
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
