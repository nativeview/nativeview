//! Generated `spec::CameraBackend` + `spec::CameraAsyncBackend` implementation for
//! [`MemoryCameraBackend`].

use nativeview_abi::{NvModStatus, SurfaceToken};

use crate::spec::{
    CameraAsyncBackend, CameraBackend, CameraCapabilities, CameraDeviceInfo, CameraFormatInfo,
    CameraPermissionState, CameraReactionKind, CameraSessionConfig, CameraTorchMode,
    CameraVideoEffectKind, CameraVideoEffectsState, CameraWhiteBalanceMode, CapturedPhoto,
    PhotoCaptureOptions, RecordedVideo, RecordingOptions, SnapshotOptions,
};

use super::MemoryCameraBackend;

impl CameraBackend for MemoryCameraBackend {
    fn capabilities(&self, _surface: SurfaceToken) -> Result<CameraCapabilities, NvModStatus> {
        self.capabilities().map_err(NvModStatus::from)
    }

    fn check_permission(
        &self,
        _surface: SurfaceToken,
        include_audio: bool,
    ) -> Result<CameraPermissionState, NvModStatus> {
        self.check_permission(include_audio).map_err(NvModStatus::from)
    }

    fn list_devices(&self, _surface: SurfaceToken) -> Result<Vec<CameraDeviceInfo>, NvModStatus> {
        self.list_devices().map_err(NvModStatus::from)
    }

    fn list_formats(
        &self,
        _surface: SurfaceToken,
        device_id: &str,
    ) -> Result<Vec<CameraFormatInfo>, NvModStatus> {
        self.list_formats(device_id).map_err(NvModStatus::from)
    }

    fn set_active(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        active: bool,
    ) -> Result<(), NvModStatus> {
        self.set_active(session_id, active).map_err(NvModStatus::from)
    }

    fn close_session(&self, _surface: SurfaceToken, session_id: u32) -> Result<(), NvModStatus> {
        self.close_session(session_id).map_err(NvModStatus::from)
    }

    fn set_zoom(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        zoom: f32,
    ) -> Result<(), NvModStatus> {
        self.set_zoom(session_id, zoom).map_err(NvModStatus::from)
    }

    fn set_torch(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        mode: CameraTorchMode,
    ) -> Result<(), NvModStatus> {
        self.set_torch(session_id, mode).map_err(NvModStatus::from)
    }

    fn focus_point(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        x: f32,
        y: f32,
    ) -> Result<(), NvModStatus> {
        self.focus_point(session_id, x, y).map_err(NvModStatus::from)
    }

    fn set_exposure_bias(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        ev: f32,
    ) -> Result<(), NvModStatus> {
        self.set_exposure_bias(session_id, ev).map_err(NvModStatus::from)
    }

    fn ramp_zoom(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        zoom: f32,
        rate: f32,
    ) -> Result<(), NvModStatus> {
        self.ramp_zoom(session_id, zoom, rate).map_err(NvModStatus::from)
    }

    fn cancel_zoom_ramp(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
    ) -> Result<(), NvModStatus> {
        self.cancel_zoom_ramp(session_id).map_err(NvModStatus::from)
    }

    fn set_manual_exposure(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        iso: f32,
        duration_ns: u64,
    ) -> Result<(), NvModStatus> {
        self.set_manual_exposure(session_id, iso, duration_ns)
            .map_err(NvModStatus::from)
    }

    fn set_white_balance(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        mode: CameraWhiteBalanceMode,
        temperature_k: f32,
        tint: f32,
    ) -> Result<(), NvModStatus> {
        self.set_white_balance(session_id, mode, temperature_k, tint)
            .map_err(NvModStatus::from)
    }

    fn set_3a_lock(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        lock_af: bool,
        lock_ae: bool,
        lock_awb: bool,
    ) -> Result<(), NvModStatus> {
        self.set_3a_lock(session_id, lock_af, lock_ae, lock_awb)
            .map_err(NvModStatus::from)
    }

    fn pause_recording(&self, _surface: SurfaceToken, session_id: u32) -> Result<(), NvModStatus> {
        self.pause_recording(session_id).map_err(NvModStatus::from)
    }

    fn resume_recording(&self, _surface: SurfaceToken, session_id: u32) -> Result<(), NvModStatus> {
        self.resume_recording(session_id).map_err(NvModStatus::from)
    }

    fn get_video_effects(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
    ) -> Result<CameraVideoEffectsState, NvModStatus> {
        self.get_video_effects(session_id).map_err(NvModStatus::from)
    }

    fn set_video_effect_enabled(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        effect: CameraVideoEffectKind,
        enabled: bool,
    ) -> Result<(), NvModStatus> {
        self.set_video_effect_enabled(session_id, effect, enabled)
            .map_err(NvModStatus::from)
    }

    fn set_video_effect_intensity(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        effect: CameraVideoEffectKind,
        value: f32,
    ) -> Result<(), NvModStatus> {
        self.set_video_effect_intensity(session_id, effect, value)
            .map_err(NvModStatus::from)
    }

    fn set_background_replacement_url(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        url: &str,
    ) -> Result<(), NvModStatus> {
        self.set_background_replacement_url(session_id, url)
            .map_err(NvModStatus::from)
    }

    fn perform_reaction(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        reaction: CameraReactionKind,
    ) -> Result<(), NvModStatus> {
        self.perform_reaction(session_id, reaction)
            .map_err(NvModStatus::from)
    }

    fn show_system_video_effects_ui(&self, _surface: SurfaceToken) -> Result<(), NvModStatus> {
        self.show_system_video_effects_ui().map_err(NvModStatus::from)
    }

    fn on_surface_teardown(&self, surface: SurfaceToken) {
        MemoryCameraBackend::on_surface_teardown(self, surface);
    }
}

impl CameraAsyncBackend for MemoryCameraBackend {
    fn request_permission(
        &self,
        _surface: SurfaceToken,
        include_audio: bool,
        on_done: Box<dyn FnOnce(Result<CameraPermissionState, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(self.request_permission(include_audio).map_err(NvModStatus::from));
        None
    }

    fn open_session(
        &self,
        surface: SurfaceToken,
        config: CameraSessionConfig,
        on_done: Box<dyn FnOnce(Result<u32, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(
            self.open_session_for_surface(surface, config)
                .map_err(NvModStatus::from),
        );
        None
    }

    fn configure_session(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        config: CameraSessionConfig,
        on_done: Box<dyn FnOnce(Result<(), NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(
            self.configure_session(session_id, config)
                .map_err(NvModStatus::from),
        );
        None
    }

    fn take_photo(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        opts: PhotoCaptureOptions,
        on_done: Box<dyn FnOnce(Result<CapturedPhoto, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(self.take_photo(session_id, opts).map_err(NvModStatus::from));
        None
    }

    fn take_snapshot(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        opts: SnapshotOptions,
        on_done: Box<dyn FnOnce(Result<CapturedPhoto, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(self.take_snapshot(session_id, opts).map_err(NvModStatus::from));
        None
    }

    fn start_recording(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        opts: RecordingOptions,
        on_done: Box<dyn FnOnce(Result<(), NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(self.start_recording(session_id, opts).map_err(NvModStatus::from));
        None
    }

    fn stop_recording(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        on_done: Box<dyn FnOnce(Result<RecordedVideo, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(self.stop_recording(session_id).map_err(NvModStatus::from));
        None
    }
}
