//! `ServiceSlots` bridge (`dyn nativeview_camera::CameraBackend`) of the generated
//! `WebCameraHost`: sync methods forward with the null surface; async-only methods are
//! `Unsupported` (the slot trait is synchronous). Delete once the generator emits this bridge.

use nativeview_abi::SurfaceToken;
use nativeview_camera::spec::CameraBackend as Spec;
use nativeview_camera::{
    CameraBackend, CameraCapabilities, CameraDeviceInfo, CameraFormatInfo, CameraPermissionState,
    CameraReactionKind, CameraSessionConfig, CameraTorchMode, CameraVideoEffectKind,
    CameraVideoEffectsState, CameraWhiteBalanceMode, CapturedPhoto, PhotoCaptureOptions,
    RecordedVideo, RecordingOptions, SnapshotOptions,
};
use nativeview_host_services::ServiceError;

use crate::WebCameraHost;

macro_rules! forward {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty;)*) => {$(
        fn $name(&self, $($arg: $ty),*) -> Result<$ret, ServiceError> {
            Spec::$name(self, SurfaceToken::NULL, $($arg),*).map_err(Into::into)
        }
    )*};
}

macro_rules! unsupported {
    ($($name:ident($($ty:ty),*) -> $ret:ty;)*) => {$(
        fn $name(&self, $(_: $ty),*) -> Result<$ret, ServiceError> {
            Err(ServiceError::Unsupported)
        }
    )*};
}

impl CameraBackend for WebCameraHost {
    forward! {
        capabilities() -> CameraCapabilities;
        check_permission(include_audio: bool) -> CameraPermissionState;
        list_devices() -> Vec<CameraDeviceInfo>;
        list_formats(device_id: &str) -> Vec<CameraFormatInfo>;
        set_active(session_id: u32, active: bool) -> ();
        close_session(session_id: u32) -> ();
        set_zoom(session_id: u32, zoom: f32) -> ();
        set_torch(session_id: u32, mode: CameraTorchMode) -> ();
        focus_point(session_id: u32, x: f32, y: f32) -> ();
        set_exposure_bias(session_id: u32, ev: f32) -> ();
        ramp_zoom(session_id: u32, zoom: f32, rate: f32) -> ();
        cancel_zoom_ramp(session_id: u32) -> ();
        set_manual_exposure(session_id: u32, iso: f32, duration_ns: u64) -> ();
        set_white_balance(session_id: u32, mode: CameraWhiteBalanceMode, temperature_k: f32, tint: f32) -> ();
        set_3a_lock(session_id: u32, lock_af: bool, lock_ae: bool, lock_awb: bool) -> ();
        pause_recording(session_id: u32) -> ();
        resume_recording(session_id: u32) -> ();
        get_video_effects(session_id: u32) -> CameraVideoEffectsState;
        set_video_effect_enabled(session_id: u32, effect: CameraVideoEffectKind, enabled: bool) -> ();
        set_video_effect_intensity(session_id: u32, effect: CameraVideoEffectKind, value: f32) -> ();
        set_background_replacement_url(session_id: u32, url: &str) -> ();
        perform_reaction(session_id: u32, reaction: CameraReactionKind) -> ();
        show_system_video_effects_ui() -> ();
    }

    unsupported! {
        request_permission(bool) -> CameraPermissionState;
        open_session(CameraSessionConfig) -> u32;
        configure_session(u32, CameraSessionConfig) -> ();
        take_photo(u32, PhotoCaptureOptions) -> CapturedPhoto;
        take_snapshot(u32, SnapshotOptions) -> CapturedPhoto;
        start_recording(u32, RecordingOptions) -> ();
        stop_recording(u32) -> RecordedVideo;
    }

    fn on_surface_teardown(&self, surface: SurfaceToken) {
        Spec::on_surface_teardown(self, surface);
    }
}
