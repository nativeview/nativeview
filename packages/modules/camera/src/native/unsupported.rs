//! Fallback [`CameraBackend`] / [`CameraAsyncBackend`] for platforms without a native camera core.

use nativeview_abi::{NvModStatus, SurfaceToken};

use crate::{
    CameraAsyncBackend, CameraBackend, CameraCapabilities, CameraDeviceInfo, CameraFormatInfo,
    CameraPermissionState, CameraSessionConfig, CameraTorchMode, CameraWhiteBalanceMode,
    CapturedPhoto, PhotoCaptureOptions, RecordedVideo, RecordingOptions, SnapshotOptions,
};

pub(super) struct UnsupportedCameraBackend;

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
