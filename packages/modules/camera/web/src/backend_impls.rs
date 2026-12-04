//! `CameraAsyncBackend` and `CameraBackend` trait implementations for [`WebCamera`].

#[cfg(target_arch = "wasm32")]
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
#[cfg(target_arch = "wasm32")]
use std::sync::Arc;

use nativeview_abi::{NvModStatus, SurfaceToken};
use nativeview_camera::spec::{CameraAsyncBackend, CameraBackend as GeneratedCameraBackend};
use nativeview_camera::{
    normalize_snapshot_quality, CameraBackend, CameraCapabilities, CameraDeviceInfo,
    CameraFormatInfo, CameraPermissionState, CameraSessionConfig, CameraTorchMode,
    CameraWhiteBalanceMode, CapturedPhoto, PhotoCaptureFormat, PhotoCaptureOptions, RecordedVideo,
    RecordingOptions, SnapshotOptions,
};
use nativeview_host_services::ServiceError;

#[cfg(target_arch = "wasm32")]
use crate::types::PendingCameraCallback;
use crate::types::{
    resolve_web_session_targets, validate_web_session_config, AsyncOpenDone, AsyncPermDone,
    AsyncPhotoDone, AsyncUnitDone, AsyncVideoDone,
};
#[cfg(target_arch = "wasm32")]
use crate::{wasm_capture, wasm_impl};
use crate::WebCamera;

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

#[cfg(target_arch = "wasm32")]
impl WebCamera {
    fn resolve_session_owner(&self, session_id: u32, surface: SurfaceToken) -> SurfaceToken {
        self.shared
            .session_owner(session_id)
            .filter(|t| !t.is_null())
            .unwrap_or_else(|| surface.canonicalize())
    }
}

impl CameraAsyncBackend for WebCamera {
    fn request_permission(
        &self,
        surface: SurfaceToken,
        include_audio: bool,
        on_done: AsyncPermDone,
    ) -> Option<u64> {
        #[cfg(target_arch = "wasm32")]
        {
            let token = NEXT_OP_TOKEN.fetch_add(1, Ordering::Relaxed);
            match wasm_impl::start_request_permission(
                token,
                self.instance_id,
                surface.canonicalize(),
                include_audio,
                PendingCameraCallback::Permission(on_done),
            ) {
                Ok(tok) => Some(tok),
                Err(PendingCameraCallback::Permission(cb)) => {
                    cb(Err(NvModStatus::Unsupported));
                    None
                }
                Err(_) => None,
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (surface, include_audio);
            on_done(Err(NvModStatus::Unsupported));
            None
        }
    }

    fn open_session(
        &self,
        surface: SurfaceToken,
        config: CameraSessionConfig,
        on_done: AsyncOpenDone,
    ) -> Option<u64> {
        let targets = match resolve_web_session_targets(&config, None) {
            Ok(t) => t,
            Err(status) => {
                on_done(Err(status));
                return None;
            }
        };
        #[cfg(target_arch = "wasm32")]
        {
            let token = NEXT_OP_TOKEN.fetch_add(1, Ordering::Relaxed);
            let sid = next_session_id();
            match wasm_impl::start_open_or_configure_session(
                token,
                self.instance_id,
                surface.canonicalize(),
                sid,
                false,
                &config,
                targets,
                Arc::clone(&self.shared),
                PendingCameraCallback::OpenSession(on_done),
            ) {
                Ok(tok) => Some(tok),
                Err(PendingCameraCallback::OpenSession(cb)) => {
                    cb(Err(NvModStatus::Unsupported));
                    None
                }
                Err(_) => None,
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (surface, targets);
            on_done(Err(NvModStatus::Unsupported));
            None
        }
    }

    fn configure_session(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        config: CameraSessionConfig,
        on_done: AsyncUnitDone,
    ) -> Option<u64> {
        if let Err(status) = validate_web_session_config(&config) {
            on_done(Err(status));
            return None;
        }
        if !self.shared.owns_session_for_surface(surface, session_id) {
            on_done(Err(NvModStatus::NotFound));
            return None;
        }
        let active_meta = self
            .shared
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&session_id)
            .cloned();
        let targets = match resolve_web_session_targets(&config, active_meta.as_ref()) {
            Ok(t) => t,
            Err(status) => {
                on_done(Err(status));
                return None;
            }
        };
        #[cfg(target_arch = "wasm32")]
        {
            let token = NEXT_OP_TOKEN.fetch_add(1, Ordering::Relaxed);
            let owner = self.resolve_session_owner(session_id, surface);
            match wasm_impl::start_open_or_configure_session(
                token,
                self.instance_id,
                owner,
                session_id,
                true,
                &config,
                targets,
                Arc::clone(&self.shared),
                PendingCameraCallback::ConfigureSession(on_done),
            ) {
                Ok(tok) => Some(tok),
                Err(PendingCameraCallback::ConfigureSession(cb)) => {
                    cb(Err(NvModStatus::Unsupported));
                    None
                }
                Err(_) => None,
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (surface, targets);
            on_done(Err(NvModStatus::Unsupported));
            None
        }
    }

    fn take_photo(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        opts: PhotoCaptureOptions,
        on_done: AsyncPhotoDone,
    ) -> Option<u64> {
        if opts.quality > 100 {
            on_done(Err(NvModStatus::InvalidArg));
            return None;
        }
        if !self.shared.owns_session_for_surface(surface, session_id) {
            on_done(Err(NvModStatus::NotFound));
            return None;
        }
        if matches!(
            opts.format,
            PhotoCaptureFormat::Heif
                | PhotoCaptureFormat::RawDng
                | PhotoCaptureFormat::AppleProRaw
                | PhotoCaptureFormat::RawPlusJpeg
        ) {
            on_done(Err(NvModStatus::Unsupported));
            return None;
        }
        #[cfg(target_arch = "wasm32")]
        {
            let token = NEXT_OP_TOKEN.fetch_add(1, Ordering::Relaxed);
            let owner = self.resolve_session_owner(session_id, surface);
            match wasm_capture::start_take_photo(
                token,
                self.instance_id,
                owner,
                session_id,
                &opts,
                PendingCameraCallback::TakePhoto(on_done),
            ) {
                Ok(tok) => Some(tok),
                Err(PendingCameraCallback::TakePhoto(cb)) => {
                    cb(Err(NvModStatus::NotFound));
                    None
                }
                Err(_) => None,
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (surface, opts);
            on_done(Err(NvModStatus::Unsupported));
            None
        }
    }

    fn take_snapshot(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        opts: SnapshotOptions,
        on_done: AsyncPhotoDone,
    ) -> Option<u64> {
        if !self.shared.owns_session_for_surface(surface, session_id) {
            on_done(Err(NvModStatus::NotFound));
            return None;
        }
        let is_active = self
            .shared
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&session_id)
            .is_some_and(|m| m.active);
        if !is_active {
            on_done(Err(NvModStatus::NotFound));
            return None;
        }
        if opts.format != PhotoCaptureFormat::Jpeg {
            on_done(Err(NvModStatus::Unsupported));
            return None;
        }
        let quality = normalize_snapshot_quality(opts.quality);
        #[cfg(target_arch = "wasm32")]
        {
            let token = NEXT_OP_TOKEN.fetch_add(1, Ordering::Relaxed);
            let owner = self.resolve_session_owner(session_id, surface);
            match wasm_capture::start_take_snapshot(
                token,
                self.instance_id,
                owner,
                session_id,
                quality,
                PendingCameraCallback::TakePhoto(on_done),
            ) {
                Ok(tok) => Some(tok),
                Err(PendingCameraCallback::TakePhoto(cb)) => {
                    cb(Err(NvModStatus::NotFound));
                    None
                }
                Err(_) => None,
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (surface, quality);
            on_done(Err(NvModStatus::Unsupported));
            None
        }
    }

    fn start_recording(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        opts: RecordingOptions,
        on_done: AsyncUnitDone,
    ) -> Option<u64> {
        if !self.shared.owns_session_for_surface(surface, session_id) {
            on_done(Err(NvModStatus::NotFound));
            return None;
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = surface;
            on_done(wasm_capture::start_recording(
                self.instance_id,
                session_id,
                &opts,
                Arc::clone(&self.shared),
            ));
            None
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (surface, opts);
            on_done(Err(NvModStatus::Unsupported));
            None
        }
    }

    fn stop_recording(
        &self,
        surface: SurfaceToken,
        session_id: u32,
        on_done: AsyncVideoDone,
    ) -> Option<u64> {
        if !self.shared.owns_session_for_surface(surface, session_id) {
            on_done(Err(NvModStatus::NotFound));
            return None;
        }
        #[cfg(target_arch = "wasm32")]
        {
            let token = NEXT_OP_TOKEN.fetch_add(1, Ordering::Relaxed);
            let owner = self.resolve_session_owner(session_id, surface);
            match wasm_capture::stop_recording(
                token,
                self.instance_id,
                owner,
                session_id,
                PendingCameraCallback::StopRecording(on_done),
            ) {
                Ok(tok) => Some(tok),
                Err((status, PendingCameraCallback::StopRecording(cb))) => {
                    cb(Err(status));
                    None
                }
                Err(_) => None,
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = surface;
            on_done(Err(NvModStatus::Unsupported));
            None
        }
    }

    fn cancel(&self, request_id: u64) {
        #[cfg(target_arch = "wasm32")]
        wasm_impl::cancel_ops(crate::types::CancelFilter::InstanceToken(
            self.instance_id,
            request_id,
        ));
        #[cfg(not(target_arch = "wasm32"))]
        let _ = request_id;
    }
}

impl CameraBackend for WebCamera {
    fn capabilities(&self) -> Result<CameraCapabilities, ServiceError> {
        GeneratedCameraBackend::capabilities(self, SurfaceToken::NULL).map_err(ServiceError::from)
    }
    fn check_permission(&self, include_audio: bool) -> Result<CameraPermissionState, ServiceError> {
        GeneratedCameraBackend::check_permission(self, SurfaceToken::NULL, include_audio)
            .map_err(ServiceError::from)
    }
    fn request_permission(&self, _: bool) -> Result<CameraPermissionState, ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn list_devices(&self) -> Result<Vec<CameraDeviceInfo>, ServiceError> {
        GeneratedCameraBackend::list_devices(self, SurfaceToken::NULL).map_err(ServiceError::from)
    }
    fn list_formats(&self, device_id: &str) -> Result<Vec<CameraFormatInfo>, ServiceError> {
        GeneratedCameraBackend::list_formats(self, SurfaceToken::NULL, device_id)
            .map_err(ServiceError::from)
    }
    fn open_session(&self, _: CameraSessionConfig) -> Result<u32, ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn on_surface_teardown(&self, surface: SurfaceToken) {
        GeneratedCameraBackend::on_surface_teardown(self, surface);
    }
    fn configure_session(&self, _: u32, _: CameraSessionConfig) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn set_active(&self, session_id: u32, active: bool) -> Result<(), ServiceError> {
        GeneratedCameraBackend::set_active(self, SurfaceToken::NULL, session_id, active)
            .map_err(ServiceError::from)
    }
    fn close_session(&self, session_id: u32) -> Result<(), ServiceError> {
        GeneratedCameraBackend::close_session(self, SurfaceToken::NULL, session_id)
            .map_err(ServiceError::from)
    }
    fn set_zoom(&self, session_id: u32, zoom: f32) -> Result<(), ServiceError> {
        GeneratedCameraBackend::set_zoom(self, SurfaceToken::NULL, session_id, zoom)
            .map_err(ServiceError::from)
    }
    fn ramp_zoom(&self, session_id: u32, zoom: f32, rate: f32) -> Result<(), ServiceError> {
        GeneratedCameraBackend::ramp_zoom(self, SurfaceToken::NULL, session_id, zoom, rate)
            .map_err(ServiceError::from)
    }
    fn cancel_zoom_ramp(&self, session_id: u32) -> Result<(), ServiceError> {
        GeneratedCameraBackend::cancel_zoom_ramp(self, SurfaceToken::NULL, session_id)
            .map_err(ServiceError::from)
    }
    fn set_torch(&self, session_id: u32, mode: CameraTorchMode) -> Result<(), ServiceError> {
        GeneratedCameraBackend::set_torch(self, SurfaceToken::NULL, session_id, mode)
            .map_err(ServiceError::from)
    }
    fn focus_point(&self, session_id: u32, x: f32, y: f32) -> Result<(), ServiceError> {
        GeneratedCameraBackend::focus_point(self, SurfaceToken::NULL, session_id, x, y)
            .map_err(ServiceError::from)
    }
    fn set_exposure_bias(&self, session_id: u32, ev: f32) -> Result<(), ServiceError> {
        GeneratedCameraBackend::set_exposure_bias(self, SurfaceToken::NULL, session_id, ev)
            .map_err(ServiceError::from)
    }
    fn set_manual_exposure(
        &self,
        session_id: u32,
        iso: f32,
        duration_ns: u64,
    ) -> Result<(), ServiceError> {
        GeneratedCameraBackend::set_manual_exposure(
            self,
            SurfaceToken::NULL,
            session_id,
            iso,
            duration_ns,
        )
        .map_err(ServiceError::from)
    }
    fn set_white_balance(
        &self,
        session_id: u32,
        mode: CameraWhiteBalanceMode,
        temperature_k: f32,
        tint: f32,
    ) -> Result<(), ServiceError> {
        GeneratedCameraBackend::set_white_balance(
            self,
            SurfaceToken::NULL,
            session_id,
            mode,
            temperature_k,
            tint,
        )
        .map_err(ServiceError::from)
    }
    fn set_3a_lock(
        &self,
        session_id: u32,
        lock_af: bool,
        lock_ae: bool,
        lock_awb: bool,
    ) -> Result<(), ServiceError> {
        GeneratedCameraBackend::set_3a_lock(
            self,
            SurfaceToken::NULL,
            session_id,
            lock_af,
            lock_ae,
            lock_awb,
        )
        .map_err(ServiceError::from)
    }
    fn take_photo(&self, _: u32, _: PhotoCaptureOptions) -> Result<CapturedPhoto, ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn take_snapshot(&self, _: u32, _: SnapshotOptions) -> Result<CapturedPhoto, ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn start_recording(&self, session_id: u32, opts: RecordingOptions) -> Result<(), ServiceError> {
        if !self.shared.owns_session(session_id) {
            return Err(ServiceError::from(NvModStatus::NotFound));
        }
        #[cfg(target_arch = "wasm32")]
        {
            wasm_capture::start_recording(
                self.instance_id,
                session_id,
                &opts,
                Arc::clone(&self.shared),
            )
            .map_err(ServiceError::from)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = opts;
            Err(ServiceError::Unsupported)
        }
    }
    fn pause_recording(&self, session_id: u32) -> Result<(), ServiceError> {
        GeneratedCameraBackend::pause_recording(self, SurfaceToken::NULL, session_id)
            .map_err(ServiceError::from)
    }
    fn resume_recording(&self, session_id: u32) -> Result<(), ServiceError> {
        GeneratedCameraBackend::resume_recording(self, SurfaceToken::NULL, session_id)
            .map_err(ServiceError::from)
    }
    fn stop_recording(&self, _: u32) -> Result<RecordedVideo, ServiceError> {
        Err(ServiceError::Unsupported)
    }
}
