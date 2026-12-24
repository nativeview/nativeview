//! Cross-platform native OS camera handle (`NativeCamera`) with integrated drop-newest
//! [`FrameBackpressureGate`] and zero-copy [`CameraFrameProcessor`] pipeline.
//!
//! - On Apple (`macOS` / `iOS`), delegates directly to [`crate::apple::AppleCameraCore`].
//! - On Windows (`windows`), delegates directly to [`crate::windows::WinCameraCore`].
//! - On Linux, delegates directly to [`crate::linux::LinuxCameraCore`] (PipeWire / Portal / V4L2).
//! - On other platforms (pending their dedicated native slices), returns `Unsupported`.

#[cfg(not(target_arch = "wasm32"))]
mod barcode_worker;
#[cfg(any(target_os = "macos", target_os = "ios", target_os = "linux"))]
pub(crate) mod bridge;

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux"))]
use std::sync::Mutex;
use std::sync::{Arc, RwLock};

use nativeview_abi::{NvDirectEventSink, OwnedHostOps, SurfaceToken};
#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux")))]
use nativeview_abi::NvModStatus;
#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux")))]
use nativeview_host_services::ServiceError;

use crate::frame::{
    CameraFrameProcessor, ExternalFrameLease, FrameBackpressureGate, FrameLease,
    DEFAULT_MAX_IN_FLIGHT_FRAMES,
};
use crate::{BarcodeScanConfig, NvModCameraHostOps};

/// Callback receiving ownership of every zero-copy [`ExternalFrameLease`] emitted by a live
/// native camera session (or deterministic test emitter).
pub type CameraFrameHandler = Arc<dyn Fn(u32, ExternalFrameLease) + Send + Sync>;

/// Callback invoked whenever a camera session closes (`close_session` or `on_surface_teardown`)
/// so consumers such as `CameraFrameHub` can evict stale retained frames.
pub type CameraSessionClosedHandler = Arc<dyn Fn(u32) + Send + Sync>;

/// Internal callback invoked when a Windows/Linux C11 session updates its `barcode_scan` config.
#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(crate) type CameraBarcodeConfigHandler =
    Arc<dyn Fn(u32, SurfaceToken, bool, u32, u32) + Send + Sync>;
#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux")))]
use crate::{
    box_camera_host_ops, CameraAsyncBackend, CameraBackend, CameraCapabilities, CameraDeviceInfo,
    CameraFormatInfo, CameraPermissionState, CameraSessionConfig, CameraTorchMode,
    CameraWhiteBalanceMode, CapturedPhoto, PhotoCaptureOptions, RecordedVideo, RecordingOptions,
    SnapshotOptions,
};

#[derive(Default)]
struct FrameConsumers {
    handler: Option<CameraFrameHandler>,
    processor: Option<Arc<dyn CameraFrameProcessor>>,
    session_closed: Option<CameraSessionClosedHandler>,
}

struct NativeFramePipeline {
    gate: Arc<FrameBackpressureGate>,
    consumers: RwLock<FrameConsumers>,
    #[cfg(not(target_arch = "wasm32"))]
    barcode: Arc<barcode_worker::BarcodeWorker>,
    #[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux"))]
    bridge_sync: Mutex<()>,
    processed_frames: AtomicU64,
}

impl NativeFramePipeline {
    fn new(max_in_flight: u32) -> Self {
        Self {
            gate: Arc::new(FrameBackpressureGate::new(max_in_flight)),
            consumers: RwLock::new(FrameConsumers::default()),
            #[cfg(not(target_arch = "wasm32"))]
            barcode: Arc::new(barcode_worker::BarcodeWorker::new()),
            #[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux"))]
            bridge_sync: Mutex::new(()),
            processed_frames: AtomicU64::new(0),
        }
    }

    /// Routes one zero-copy [`FrameLease`] to the preview handler (if attached), off-UI-thread
    /// QR barcode worker (if enabled for `session_id`), and through the drop-newest
    /// [`FrameBackpressureGate`] to the [`CameraFrameProcessor`] (if attached).
    ///
    /// Returns `true` if delivered (or if no processor is attached), `false` if dropped due to
    /// backpressure saturation.
    fn dispatch_frame(&self, session_id: u32, lease: FrameLease) -> bool {
        let (handler, processor) = {
            let guard = self.consumers.read().unwrap_or_else(|e| e.into_inner());
            (guard.handler.clone(), guard.processor.clone())
        };

        #[cfg(not(target_arch = "wasm32"))]
        if self.barcode.is_session_enabled(session_id) {
            self.barcode.submit_frame(session_id, lease.clone());
        }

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
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    inner: crate::apple::AppleCameraCore,
    #[cfg(target_os = "windows")]
    inner: crate::windows::WinCameraCore,
    #[cfg(target_os = "linux")]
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
        let this = Self {
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            inner: crate::apple::AppleCameraCore::new(),
            #[cfg(target_os = "windows")]
            inner: crate::windows::WinCameraCore::new(),
            #[cfg(target_os = "linux")]
            inner: crate::linux::LinuxCameraCore::new(),
            pipeline: Arc::new(NativeFramePipeline::new(max_in_flight)),
        };
        #[cfg(any(target_os = "windows", target_os = "linux"))]
        {
            let weak_inner = this.inner.downgrade();
            let weak_pipe = Arc::downgrade(&this.pipeline);
            this.inner.set_barcode_config_handler(Some(Arc::new(
                move |session_id, surface, enabled, formats_mask, throttle_ms| {
                    if let (Some(inner), Some(pipeline)) = (weak_inner.upgrade(), weak_pipe.upgrade())
                    {
                        let tmp = NativeCamera { inner, pipeline };
                        let cfg = BarcodeScanConfig {
                            enabled,
                            formats: barcode_worker::formats_from_bitmask(formats_mask),
                            throttle_ms,
                        };
                        tmp.configure_barcode_scan(session_id, surface, cfg);
                    }
                },
            )));
        }
        #[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux"))]
        {
            let weak_inner = this.inner.downgrade();
            let weak_pipe = Arc::downgrade(&this.pipeline);
            this.inner.set_session_closed_handler(Some(Arc::new(move |session_id| {
                let Some(pipe) = weak_pipe.upgrade() else {
                    return;
                };
                pipe.barcode.remove_session(session_id);
                if let Some(inner) = weak_inner.upgrade() {
                    let tmp = NativeCamera {
                        inner,
                        pipeline: Arc::clone(&pipe),
                    };
                    tmp.update_consumers(|_| {});
                }
                let user_cb = pipe
                    .consumers
                    .read()
                    .unwrap_or_else(|e| e.into_inner())
                    .session_closed
                    .clone();
                if let Some(cb) = user_cb {
                    cb(session_id);
                }
            })));
        }
        this
    }

    #[must_use]
    pub fn with_event_sink(sink: NvDirectEventSink) -> Self {
        let this = Self::new();
        this.set_event_sink(Some(sink));
        this
    }

    pub fn set_event_sink(&self, sink: Option<NvDirectEventSink>) {
        #[cfg(not(target_arch = "wasm32"))]
        self.pipeline.barcode.set_event_sink(sink);
        #[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux"))]
        self.inner.set_event_sink(sink);
        #[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux")))]
        let _ = sink;
    }

    /// Configures off-UI-thread pure-Rust QR barcode scanning on incoming [`FrameLease`]s for
    /// `session_id` (wired automatically from `CameraSessionConfig::barcode_scan` on Windows and
    /// Linux, and directly callable on Skia desktop / synthetic frame tests).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn configure_barcode_scan(
        &self,
        session_id: u32,
        surface: SurfaceToken,
        config: BarcodeScanConfig,
    ) {
        self.pipeline
            .barcode
            .configure_session(session_id, surface, config);
        self.update_consumers(|_| {});
    }

    #[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux"))]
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
        #[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux"))]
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
            #[cfg(not(target_arch = "wasm32"))]
            let has_barcode = self.pipeline.barcode.has_enabled_sessions();
            #[cfg(target_arch = "wasm32")]
            let has_barcode = false;
            guard.handler.is_some() || guard.processor.is_some() || has_barcode
        };
        #[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux"))]
        self.sync_native_frame_bridge_locked(has_any);
        #[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux")))]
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
        self.pipeline
            .consumers
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .session_closed = handler;
    }

    /// Returns a lifetime-safe [`OwnedHostOps<NvModCameraHostOps>`] ready for
    /// `DirectHostRegistry::global()` registration.
    #[must_use]
    pub fn to_owned_host_ops(&self) -> OwnedHostOps<NvModCameraHostOps> {
        #[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux"))]
        {
            self.inner.to_owned_host_ops()
        }
        #[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux")))]
        {
            box_camera_host_ops(Arc::new(UnsupportedCameraBackend))
        }
    }

    #[cfg(any(target_os = "macos", target_os = "ios"))]
    #[inline]
    pub fn apple_core(&self) -> &crate::apple::AppleCameraCore {
        &self.inner
    }

    #[cfg(target_os = "windows")]
    #[inline]
    pub fn windows_core(&self) -> &crate::windows::WinCameraCore {
        &self.inner
    }

    #[cfg(target_os = "linux")]
    #[inline]
    pub fn linux_core(&self) -> &crate::linux::LinuxCameraCore {
        &self.inner
    }
}

#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux")))]
struct UnsupportedCameraBackend;

#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux")))]
impl CameraBackend for UnsupportedCameraBackend {
    fn capabilities(&self, _surface: SurfaceToken) -> Result<CameraCapabilities, NvModStatus> {
        Ok(CameraCapabilities::default())
    }
    fn check_permission(
        &self,
        _surface: SurfaceToken,
        _include_audio: bool,
    ) -> Result<CameraPermissionState, NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn list_devices(&self, _surface: SurfaceToken) -> Result<Vec<CameraDeviceInfo>, NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn list_formats(
        &self,
        _surface: SurfaceToken,
        _device_id: &str,
    ) -> Result<Vec<CameraFormatInfo>, NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn set_active(
        &self,
        _surface: SurfaceToken,
        _session_id: u32,
        _active: bool,
    ) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn close_session(&self, _surface: SurfaceToken, _session_id: u32) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn set_zoom(
        &self,
        _surface: SurfaceToken,
        _session_id: u32,
        _zoom: f32,
    ) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn set_torch(
        &self,
        _surface: SurfaceToken,
        _session_id: u32,
        _mode: CameraTorchMode,
    ) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn focus_point(
        &self,
        _surface: SurfaceToken,
        _session_id: u32,
        _x: f32,
        _y: f32,
    ) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn set_exposure_bias(
        &self,
        _surface: SurfaceToken,
        _session_id: u32,
        _ev: f32,
    ) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn ramp_zoom(
        &self,
        _surface: SurfaceToken,
        _session_id: u32,
        _zoom: f32,
        _rate: f32,
    ) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn cancel_zoom_ramp(&self, _surface: SurfaceToken, _session_id: u32) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn set_manual_exposure(
        &self,
        _surface: SurfaceToken,
        _session_id: u32,
        _iso: f32,
        _duration_ns: u64,
    ) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn set_white_balance(
        &self,
        _surface: SurfaceToken,
        _session_id: u32,
        _mode: CameraWhiteBalanceMode,
        _temperature_k: f32,
        _tint: f32,
    ) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn set_3a_lock(
        &self,
        _surface: SurfaceToken,
        _session_id: u32,
        _lock_af: bool,
        _lock_ae: bool,
        _lock_awb: bool,
    ) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn pause_recording(&self, _surface: SurfaceToken, _session_id: u32) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn resume_recording(&self, _surface: SurfaceToken, _session_id: u32) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn get_video_effects(
        &self,
        _surface: SurfaceToken,
        _session_id: u32,
    ) -> Result<crate::CameraVideoEffectsState, NvModStatus> {
        Ok(crate::CameraVideoEffectsState::default())
    }
    fn set_video_effect_enabled(
        &self,
        _surface: SurfaceToken,
        _session_id: u32,
        _effect: crate::CameraVideoEffectKind,
        _enabled: bool,
    ) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn set_video_effect_intensity(
        &self,
        _surface: SurfaceToken,
        _session_id: u32,
        _effect: crate::CameraVideoEffectKind,
        _value: f32,
    ) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn set_background_replacement_url(
        &self,
        _surface: SurfaceToken,
        _session_id: u32,
        _url: &str,
    ) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn perform_reaction(
        &self,
        _surface: SurfaceToken,
        _session_id: u32,
        _reaction: crate::CameraReactionKind,
    ) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn show_system_video_effects_ui(&self, _surface: SurfaceToken) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
}

#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux")))]
impl CameraAsyncBackend for UnsupportedCameraBackend {
    fn request_permission(
        &self,
        _surface: SurfaceToken,
        _include_audio: bool,
        on_done: Box<dyn FnOnce(Result<CameraPermissionState, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Err(NvModStatus::Unsupported));
        None
    }
    fn open_session(
        &self,
        _surface: SurfaceToken,
        _config: CameraSessionConfig,
        on_done: Box<dyn FnOnce(Result<u32, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Err(NvModStatus::Unsupported));
        None
    }
    fn configure_session(
        &self,
        _surface: SurfaceToken,
        _session_id: u32,
        _config: CameraSessionConfig,
        on_done: Box<dyn FnOnce(Result<(), NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Err(NvModStatus::Unsupported));
        None
    }
    fn take_photo(
        &self,
        _surface: SurfaceToken,
        _session_id: u32,
        _opts: PhotoCaptureOptions,
        on_done: Box<dyn FnOnce(Result<CapturedPhoto, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Err(NvModStatus::Unsupported));
        None
    }
    fn take_snapshot(
        &self,
        _surface: SurfaceToken,
        _session_id: u32,
        _opts: SnapshotOptions,
        on_done: Box<dyn FnOnce(Result<CapturedPhoto, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Err(NvModStatus::Unsupported));
        None
    }
    fn start_recording(
        &self,
        _surface: SurfaceToken,
        _session_id: u32,
        _opts: RecordingOptions,
        on_done: Box<dyn FnOnce(Result<(), NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Err(NvModStatus::Unsupported));
        None
    }
    fn stop_recording(
        &self,
        _surface: SurfaceToken,
        _session_id: u32,
        on_done: Box<dyn FnOnce(Result<RecordedVideo, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Err(NvModStatus::Unsupported));
        None
    }
}
