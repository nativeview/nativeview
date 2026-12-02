//! Browser `wasm32` leaf provider & DOM/SSR preview adapter for `nve-camera`
//! (`NVE_MOD_CAMERA_SERVICE_ID = 0x0019`, `nve.camera.preview`).
//!
//! Lives as a thin leaf crate in `packages/modules/camera/web/` so `nve-backend-web` has ZERO
//! dependency on `nve-camera`. All `!Send` JS closures & `MediaStream` objects stay inside
//! `thread_local!` [`nve_host_services::ReentrantSlotSlab`]s keyed by monotonic atomic IDs (zero
//! `unsafe impl Send`, zero cross-surface ID collisions, zero closure or track leaks).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod preview;
pub mod types;
#[cfg(target_arch = "wasm32")]
mod wasm;
#[cfg(target_arch = "wasm32")]
mod wasm_capture;
#[cfg(target_arch = "wasm32")]
mod wasm_js;
#[cfg(target_arch = "wasm32")]
pub(crate) use wasm as wasm_impl;

pub use preview::CameraWebSystem;
pub use types::{
    default_browser_formats, map_web_camera_error_name, parse_enumerated_devices, CameraFrameStats,
    CameraSlabCounts, FrameStatsObserver, WebSessionMeta,
};

#[cfg(target_arch = "wasm32")]
use std::sync::atomic::AtomicU32;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use nve_abi::{NveDirectEventSink, NveModStatus, SurfaceToken};
use nve_camera::generated::{CameraAsyncBackend, CameraBackend as GeneratedCameraBackend};
use nve_camera::{
    emit_camera_session_state_changed, CameraBackend, CameraCapabilities, CameraDeviceInfo,
    CameraFormatInfo, CameraPermissionState, CameraSessionConfig, CameraSessionState,
    CameraTorchMode, CapturedPhoto, PhotoCaptureOptions, RecordedVideo, RecordingOptions,
};
use nve_host_services::ServiceError;

#[cfg(target_arch = "wasm32")]
use types::PendingCameraCallback;
use types::{
    AsyncOpenDone, AsyncPermDone, AsyncPhotoDone, AsyncUnitDone, AsyncVideoDone, WebCameraShared,
};

static NEXT_INSTANCE_ID: AtomicU64 = AtomicU64::new(1);
#[cfg(target_arch = "wasm32")]
static NEXT_SESSION_ID: AtomicU32 = AtomicU32::new(1);
#[cfg(target_arch = "wasm32")]
static NEXT_OP_TOKEN: AtomicU64 = AtomicU64::new(1);

#[cfg(target_arch = "wasm32")]
fn next_session_id() -> u32 {
    loop {
        let id = NEXT_SESSION_ID.fetch_add(1, Ordering::Relaxed);
        if id != 0 {
            return id;
        }
    }
}

/// Real browser `MediaDevices` camera backend (`Send + Sync`, zero `unsafe impl`).
pub struct WebCamera {
    instance_id: u64,
    shared: Arc<WebCameraShared>,
}

impl Default for WebCamera {
    fn default() -> Self {
        Self::new()
    }
}

impl WebCamera {
    /// Creates a live browser camera service and attaches `devicechange` / `visibilitychange` /
    /// `pagehide` listeners on `wasm32`.
    pub fn new() -> Self {
        let instance_id = NEXT_INSTANCE_ID.fetch_add(1, Ordering::Relaxed);
        let shared = Arc::new(WebCameraShared::new());
        #[cfg(target_arch = "wasm32")]
        wasm_impl::attach_watcher(instance_id, Arc::clone(&shared));
        Self {
            instance_id,
            shared,
        }
    }

    /// Creates a deterministic instance without attaching global DOM listeners (for tests).
    pub fn headless() -> Self {
        Self {
            instance_id: NEXT_INSTANCE_ID.fetch_add(1, Ordering::Relaxed),
            shared: Arc::new(WebCameraShared::new()),
        }
    }

    #[inline]
    pub fn instance_id(&self) -> u64 {
        self.instance_id
    }

    /// Binds or clears the Direct-FFI push-event sink (`DeviceListChanged`, `SessionStateChanged`,
    /// `Interrupted`, `RecordingProgress`, `Error`).
    pub fn set_event_sink(&self, sink: Option<NveDirectEventSink>) {
        *self.shared.sink.lock().unwrap_or_else(|e| e.into_inner()) = sink;
    }

    /// Attaches an optional observer notified on live frame-pipeline ticks for `session_id`.
    pub fn set_frame_observer(&self, session_id: u32, observer: Option<FrameStatsObserver>) {
        self.shared.set_frame_observer(session_id, observer);
    }

    /// Returns live frame-pipeline counters for `session_id`.
    pub fn frame_stats(&self, session_id: u32) -> CameraFrameStats {
        self.shared.frame_stats(session_id)
    }

    /// Reads the latest preview video frame pixels as `(width, height, rgba8_bytes)` on `wasm32`.
    pub fn read_latest_frame_rgba(&self, session_id: u32) -> Option<(u32, u32, Vec<u8>)> {
        #[cfg(target_arch = "wasm32")]
        {
            wasm_capture::read_frame_rgba(session_id)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = session_id;
            None
        }
    }

    /// Cancels all in-flight async browser camera Promises owned by this instance.
    pub fn cancel_pending(&self) {
        #[cfg(target_arch = "wasm32")]
        wasm_impl::cancel_for_instance(self.instance_id);
    }

    /// Closes every active camera session owned by this instance, stopping all `MediaStreamTrack`s.
    pub fn close_all_sessions(&self) {
        let ids: Vec<u32> = self
            .shared
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .copied()
            .collect();
        for sid in ids {
            let _ = GeneratedCameraBackend::close_session(self, sid);
        }
        #[cfg(target_arch = "wasm32")]
        wasm_impl::close_sessions_for_instance(self.instance_id);
    }

    /// Reaps deferred `wasm-bindgen` closures for settled Promises/listeners.
    pub fn reap_settled_closures() {
        #[cfg(target_arch = "wasm32")]
        wasm_impl::reap_settled();
    }

    /// Returns raw Rust and JS camera slab counts for leak verification.
    pub fn debug_slab_counts() -> CameraSlabCounts {
        #[cfg(target_arch = "wasm32")]
        {
            wasm_impl::debug_slab_counts()
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            CameraSlabCounts::default()
        }
    }
}

impl Drop for WebCamera {
    fn drop(&mut self) {
        self.cancel_pending();
        self.close_all_sessions();
        #[cfg(target_arch = "wasm32")]
        wasm_impl::detach_watcher(self.instance_id);
    }
}

impl GeneratedCameraBackend for WebCamera {
    fn capabilities(&self) -> Result<CameraCapabilities, NveModStatus> {
        #[cfg(target_arch = "wasm32")]
        {
            Ok(wasm_impl::query_capabilities(&self.shared))
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            Ok(CameraCapabilities::default())
        }
    }

    fn check_permission(&self, include_audio: bool) -> Result<CameraPermissionState, NveModStatus> {
        #[cfg(target_arch = "wasm32")]
        {
            Ok(wasm_impl::check_permission(include_audio))
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = include_audio;
            Ok(CameraPermissionState::NotDetermined)
        }
    }

    fn list_devices(&self) -> Result<Vec<CameraDeviceInfo>, NveModStatus> {
        Ok(self
            .shared
            .devices
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone())
    }

    fn list_formats(&self, device_id: &str) -> Result<Vec<CameraFormatInfo>, NveModStatus> {
        let known_device = device_id.is_empty()
            || self
                .shared
                .devices
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .any(|d| d.id == device_id);
        let active_meta = self
            .shared
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .find(|s| device_id.is_empty() || s.device_id == device_id)
            .cloned();
        if !known_device && active_meta.is_none() {
            return Err(NveModStatus::NotFound);
        }
        Ok(default_browser_formats(active_meta.as_ref()))
    }

    fn set_active(&self, session_id: u32, active: bool) -> Result<(), NveModStatus> {
        #[cfg(target_arch = "wasm32")]
        if !wasm_impl::set_active(session_id, active) {
            return Err(NveModStatus::NotFound);
        }
        let next_state = if active {
            CameraSessionState::Active
        } else {
            CameraSessionState::Ready
        };
        let found = {
            let mut guard = self
                .shared
                .sessions
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(s) = guard.get_mut(&session_id) {
                s.active = active;
                s.state = next_state;
                true
            } else {
                false
            }
        };
        if !found {
            return Err(NveModStatus::NotFound);
        }
        if let Some(sink) = self.shared.event_sink() {
            let _ =
                emit_camera_session_state_changed(sink, SurfaceToken::NULL, session_id, next_state);
        }
        Ok(())
    }

    fn close_session(&self, session_id: u32) -> Result<(), NveModStatus> {
        let removed_rust = self.shared.remove_session(session_id).is_some();
        #[cfg(target_arch = "wasm32")]
        let removed_js = wasm_impl::close_session(session_id);
        #[cfg(not(target_arch = "wasm32"))]
        let removed_js = false;
        if !removed_rust && !removed_js {
            return Err(NveModStatus::NotFound);
        }
        if let Some(sink) = self.shared.event_sink() {
            let _ = emit_camera_session_state_changed(
                sink,
                SurfaceToken::NULL,
                session_id,
                CameraSessionState::Closed,
            );
        }
        Ok(())
    }

    fn set_zoom(&self, session_id: u32, zoom: f32) -> Result<(), NveModStatus> {
        if !zoom.is_finite() || zoom <= 0.0 {
            return Err(NveModStatus::InvalidArg);
        }
        #[cfg(target_arch = "wasm32")]
        {
            wasm_impl::apply_control(session_id, 1, zoom, 0.0)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = session_id;
            Err(NveModStatus::Unsupported)
        }
    }

    fn set_torch(&self, session_id: u32, mode: CameraTorchMode) -> Result<(), NveModStatus> {
        #[cfg(target_arch = "wasm32")]
        {
            wasm_impl::apply_control(session_id, 2, (mode as u8) as f32, 0.0)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (session_id, mode);
            Err(NveModStatus::Unsupported)
        }
    }

    fn focus_point(&self, session_id: u32, x: f32, y: f32) -> Result<(), NveModStatus> {
        if !x.is_finite() || !y.is_finite() || !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y)
        {
            return Err(NveModStatus::InvalidArg);
        }
        #[cfg(target_arch = "wasm32")]
        {
            wasm_impl::apply_control(session_id, 3, x, y)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = session_id;
            Err(NveModStatus::Unsupported)
        }
    }

    fn set_exposure_bias(&self, session_id: u32, ev: f32) -> Result<(), NveModStatus> {
        if !ev.is_finite() {
            return Err(NveModStatus::InvalidArg);
        }
        #[cfg(target_arch = "wasm32")]
        {
            wasm_impl::apply_control(session_id, 4, ev, 0.0)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = session_id;
            Err(NveModStatus::Unsupported)
        }
    }

    fn pause_recording(&self, session_id: u32) -> Result<(), NveModStatus> {
        #[cfg(target_arch = "wasm32")]
        {
            wasm_capture::pause_recording(session_id)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = session_id;
            Err(NveModStatus::Unsupported)
        }
    }

    fn resume_recording(&self, session_id: u32) -> Result<(), NveModStatus> {
        #[cfg(target_arch = "wasm32")]
        {
            wasm_capture::resume_recording(session_id)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = session_id;
            Err(NveModStatus::Unsupported)
        }
    }
}

impl CameraAsyncBackend for WebCamera {
    fn request_permission(&self, include_audio: bool, on_done: AsyncPermDone) -> Option<u64> {
        #[cfg(target_arch = "wasm32")]
        {
            let token = NEXT_OP_TOKEN.fetch_add(1, Ordering::Relaxed);
            match wasm_impl::start_request_permission(
                token,
                self.instance_id,
                include_audio,
                PendingCameraCallback::Permission(on_done),
            ) {
                Ok(tok) => Some(tok),
                Err(PendingCameraCallback::Permission(cb)) => {
                    cb(Err(NveModStatus::Unsupported));
                    None
                }
                Err(_) => None,
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = include_audio;
            on_done(Err(NveModStatus::Unsupported));
            None
        }
    }

    fn open_session(&self, config: CameraSessionConfig, on_done: AsyncOpenDone) -> Option<u64> {
        #[cfg(target_arch = "wasm32")]
        {
            let token = NEXT_OP_TOKEN.fetch_add(1, Ordering::Relaxed);
            let sid = next_session_id();
            match wasm_impl::start_open_or_configure_session(
                token,
                self.instance_id,
                sid,
                false,
                &config,
                Arc::clone(&self.shared),
                PendingCameraCallback::OpenSession(on_done),
            ) {
                Ok(tok) => Some(tok),
                Err(PendingCameraCallback::OpenSession(cb)) => {
                    cb(Err(NveModStatus::Unsupported));
                    None
                }
                Err(_) => None,
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = config;
            on_done(Err(NveModStatus::Unsupported));
            None
        }
    }

    fn configure_session(
        &self,
        session_id: u32,
        config: CameraSessionConfig,
        on_done: AsyncUnitDone,
    ) -> Option<u64> {
        if !self
            .shared
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&session_id)
        {
            on_done(Err(NveModStatus::NotFound));
            return None;
        }
        #[cfg(target_arch = "wasm32")]
        {
            let token = NEXT_OP_TOKEN.fetch_add(1, Ordering::Relaxed);
            match wasm_impl::start_open_or_configure_session(
                token,
                self.instance_id,
                session_id,
                true,
                &config,
                Arc::clone(&self.shared),
                PendingCameraCallback::ConfigureSession(on_done),
            ) {
                Ok(tok) => Some(tok),
                Err(PendingCameraCallback::ConfigureSession(cb)) => {
                    cb(Err(NveModStatus::Unsupported));
                    None
                }
                Err(_) => None,
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = config;
            on_done(Err(NveModStatus::Unsupported));
            None
        }
    }

    fn take_photo(
        &self,
        session_id: u32,
        opts: PhotoCaptureOptions,
        on_done: AsyncPhotoDone,
    ) -> Option<u64> {
        if opts.quality > 100 {
            on_done(Err(NveModStatus::InvalidArg));
            return None;
        }
        #[cfg(target_arch = "wasm32")]
        {
            let token = NEXT_OP_TOKEN.fetch_add(1, Ordering::Relaxed);
            match wasm_capture::start_take_photo(
                token,
                self.instance_id,
                session_id,
                &opts,
                PendingCameraCallback::TakePhoto(on_done),
            ) {
                Ok(tok) => Some(tok),
                Err(PendingCameraCallback::TakePhoto(cb)) => {
                    cb(Err(NveModStatus::NotFound));
                    None
                }
                Err(_) => None,
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (session_id, opts);
            on_done(Err(NveModStatus::Unsupported));
            None
        }
    }

    fn start_recording(
        &self,
        session_id: u32,
        opts: RecordingOptions,
        on_done: AsyncUnitDone,
    ) -> Option<u64> {
        #[cfg(target_arch = "wasm32")]
        {
            on_done(wasm_capture::start_recording(
                session_id,
                &opts,
                Arc::clone(&self.shared),
            ));
            None
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (session_id, opts);
            on_done(Err(NveModStatus::Unsupported));
            None
        }
    }

    fn stop_recording(&self, session_id: u32, on_done: AsyncVideoDone) -> Option<u64> {
        #[cfg(target_arch = "wasm32")]
        {
            let token = NEXT_OP_TOKEN.fetch_add(1, Ordering::Relaxed);
            match wasm_capture::stop_recording(
                token,
                self.instance_id,
                session_id,
                PendingCameraCallback::StopRecording(on_done),
            ) {
                Ok(tok) => Some(tok),
                Err(PendingCameraCallback::StopRecording(cb)) => {
                    cb(Err(NveModStatus::NotFound));
                    None
                }
                Err(_) => None,
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = session_id;
            on_done(Err(NveModStatus::Unsupported));
            None
        }
    }

    fn cancel(&self, request_id: u64) {
        #[cfg(target_arch = "wasm32")]
        wasm_impl::cancel_token(request_id);
        #[cfg(not(target_arch = "wasm32"))]
        let _ = request_id;
    }
}

impl CameraBackend for WebCamera {
    fn capabilities(&self) -> Result<CameraCapabilities, ServiceError> {
        GeneratedCameraBackend::capabilities(self).map_err(ServiceError::from)
    }
    fn check_permission(&self, include_audio: bool) -> Result<CameraPermissionState, ServiceError> {
        GeneratedCameraBackend::check_permission(self, include_audio)
            .map_err(ServiceError::from)
    }
    fn request_permission(&self, _: bool) -> Result<CameraPermissionState, ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn list_devices(&self) -> Result<Vec<CameraDeviceInfo>, ServiceError> {
        GeneratedCameraBackend::list_devices(self).map_err(ServiceError::from)
    }
    fn list_formats(&self, device_id: &str) -> Result<Vec<CameraFormatInfo>, ServiceError> {
        GeneratedCameraBackend::list_formats(self, device_id).map_err(ServiceError::from)
    }
    fn open_session(&self, _: CameraSessionConfig) -> Result<u32, ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn configure_session(&self, _: u32, _: CameraSessionConfig) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn set_active(&self, session_id: u32, active: bool) -> Result<(), ServiceError> {
        GeneratedCameraBackend::set_active(self, session_id, active)
            .map_err(ServiceError::from)
    }
    fn close_session(&self, session_id: u32) -> Result<(), ServiceError> {
        GeneratedCameraBackend::close_session(self, session_id).map_err(ServiceError::from)
    }
    fn set_zoom(&self, session_id: u32, zoom: f32) -> Result<(), ServiceError> {
        GeneratedCameraBackend::set_zoom(self, session_id, zoom).map_err(ServiceError::from)
    }
    fn set_torch(&self, session_id: u32, mode: CameraTorchMode) -> Result<(), ServiceError> {
        GeneratedCameraBackend::set_torch(self, session_id, mode)
            .map_err(ServiceError::from)
    }
    fn focus_point(&self, session_id: u32, x: f32, y: f32) -> Result<(), ServiceError> {
        GeneratedCameraBackend::focus_point(self, session_id, x, y)
            .map_err(ServiceError::from)
    }
    fn set_exposure_bias(&self, session_id: u32, ev: f32) -> Result<(), ServiceError> {
        GeneratedCameraBackend::set_exposure_bias(self, session_id, ev)
            .map_err(ServiceError::from)
    }
    fn take_photo(&self, _: u32, _: PhotoCaptureOptions) -> Result<CapturedPhoto, ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn start_recording(&self, _: u32, _: RecordingOptions) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn pause_recording(&self, session_id: u32) -> Result<(), ServiceError> {
        GeneratedCameraBackend::pause_recording(self, session_id)
            .map_err(ServiceError::from)
    }
    fn resume_recording(&self, session_id: u32) -> Result<(), ServiceError> {
        GeneratedCameraBackend::resume_recording(self, session_id)
            .map_err(ServiceError::from)
    }
    fn stop_recording(&self, _: u32) -> Result<RecordedVideo, ServiceError> {
        Err(ServiceError::Unsupported)
    }
}
