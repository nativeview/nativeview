//! Direct typed in-process [`CameraBackend`] trait and Direct-FFI [`box_camera_backend_host_ops`]
//! adapter bridging `ServiceSlots` (`SLOT_CAMERA`) onto `NveModCameraHostOps`.

use std::sync::Arc;

use nve_abi::{NveModStatus, OwnedHostOps, SurfaceToken};
use nve_host_services::{ServiceError, ServiceSlot, ServiceSlotId, SLOT_CAMERA};

use crate::spec::{
    self, box_camera_host_ops, CameraCapabilities, CameraDeviceInfo, CameraFormatInfo,
    CameraPermissionState, CameraReactionKind, CameraSessionConfig, CameraTorchMode,
    CameraVideoEffectKind, CameraVideoEffectsState, CameraWhiteBalanceMode, CapturedPhoto,
    NveModCameraHostOps, PhotoCaptureOptions, RecordedVideo, RecordingOptions, SnapshotOptions,
};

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

    fn get_video_effects(&self, _session_id: u32) -> Result<CameraVideoEffectsState, ServiceError> {
        Ok(CameraVideoEffectsState::default())
    }
    fn set_video_effect_enabled(
        &self,
        _session_id: u32,
        _effect: CameraVideoEffectKind,
        _enabled: bool,
    ) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn set_video_effect_intensity(
        &self,
        _session_id: u32,
        _effect: CameraVideoEffectKind,
        _value: f32,
    ) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn set_background_replacement_url(
        &self,
        _session_id: u32,
        _url: &str,
    ) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn perform_reaction(
        &self,
        _session_id: u32,
        _reaction: CameraReactionKind,
    ) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }
    fn show_system_video_effects_ui(&self) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }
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
    fn get_video_effects(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
    ) -> Result<CameraVideoEffectsState, NveModStatus> {
        self.0
            .get_video_effects(session_id)
            .map_err(NveModStatus::from)
    }

    #[inline]
    fn set_video_effect_enabled(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        effect: CameraVideoEffectKind,
        enabled: bool,
    ) -> Result<(), NveModStatus> {
        self.0
            .set_video_effect_enabled(session_id, effect, enabled)
            .map_err(NveModStatus::from)
    }

    #[inline]
    fn set_video_effect_intensity(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        effect: CameraVideoEffectKind,
        value: f32,
    ) -> Result<(), NveModStatus> {
        self.0
            .set_video_effect_intensity(session_id, effect, value)
            .map_err(NveModStatus::from)
    }

    #[inline]
    fn set_background_replacement_url(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        url: &str,
    ) -> Result<(), NveModStatus> {
        self.0
            .set_background_replacement_url(session_id, url)
            .map_err(NveModStatus::from)
    }

    #[inline]
    fn perform_reaction(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        reaction: CameraReactionKind,
    ) -> Result<(), NveModStatus> {
        self.0
            .perform_reaction(session_id, reaction)
            .map_err(NveModStatus::from)
    }

    #[inline]
    fn show_system_video_effects_ui(&self, _surface: SurfaceToken) -> Result<(), NveModStatus> {
        self.0
            .show_system_video_effects_ui()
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
