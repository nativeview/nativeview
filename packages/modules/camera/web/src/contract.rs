//! [`WebCameraContract`]: the Rust pre-call hooks the generated `export_camera_web_host!` glue runs
//! before each `js/host.js` call. They hold the camera contract (finite / in-range controls, photo
//! quality, photo bound) and the camera policy the JS host cannot read (`MIN/MAX_ZOOM_RAMP_RATE`,
//! `normalize_snapshot_quality`); the JS host receives the validated, normalized arguments.

use nativeview_abi::{NvModStatus, SurfaceToken};
use nativeview_camera::spec::CameraWebContract;
use nativeview_camera::{
    normalize_snapshot_quality, CameraSessionConfig, CameraWhiteBalanceMode, PhotoCaptureOptions,
    SnapshotOptions, MAX_ZOOM_RAMP_RATE, MIN_ZOOM_RAMP_RATE,
};

/// The browser camera's `CameraWebContract`.
pub struct WebCameraContract;

fn check(ok: bool) -> Result<(), NvModStatus> {
    if ok { Ok(()) } else { Err(NvModStatus::InvalidArg) }
}

/// A photo bound, when given, has no zero side.
fn session_config(config: &CameraSessionConfig) -> Result<(), NvModStatus> {
    check(config.max_photo_dimensions.is_none_or(|d| d.width > 0 && d.height > 0))
}

impl CameraWebContract for WebCameraContract {
    fn pre_open_session<'a>(_surface: SurfaceToken, config: CameraSessionConfig) -> Result<(CameraSessionConfig,), NvModStatus> {
        session_config(&config)?;
        Ok((config,))
    }

    fn pre_configure_session<'a>(
        _surface: SurfaceToken,
        session_id: u32,
        config: CameraSessionConfig,
    ) -> Result<(u32, CameraSessionConfig), NvModStatus> {
        session_config(&config)?;
        Ok((session_id, config))
    }

    fn pre_set_zoom<'a>(_surface: SurfaceToken, session_id: u32, zoom: f32) -> Result<(u32, f32), NvModStatus> {
        check(zoom.is_finite() && zoom > 0.0)?;
        Ok((session_id, zoom))
    }

    /// The rate clamps to the camera policy's ramp bounds.
    fn pre_ramp_zoom<'a>(_surface: SurfaceToken, session_id: u32, zoom: f32, rate: f32) -> Result<(u32, f32, f32), NvModStatus> {
        check(zoom.is_finite() && zoom > 0.0 && rate.is_finite() && rate > 0.0)?;
        Ok((session_id, zoom, rate.clamp(MIN_ZOOM_RAMP_RATE, MAX_ZOOM_RAMP_RATE)))
    }

    fn pre_focus_point<'a>(_surface: SurfaceToken, session_id: u32, x: f32, y: f32) -> Result<(u32, f32, f32), NvModStatus> {
        check((0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y))?;
        Ok((session_id, x, y))
    }

    fn pre_set_exposure_bias<'a>(_surface: SurfaceToken, session_id: u32, ev: f32) -> Result<(u32, f32), NvModStatus> {
        check(ev.is_finite())?;
        Ok((session_id, ev))
    }

    fn pre_set_manual_exposure<'a>(
        _surface: SurfaceToken,
        session_id: u32,
        iso: f32,
        duration_ns: u64,
    ) -> Result<(u32, f32, u64), NvModStatus> {
        check(iso.is_finite() && iso > 0.0 && duration_ns > 0)?;
        Ok((session_id, iso, duration_ns))
    }

    /// `Manual` needs a positive temperature.
    fn pre_set_white_balance<'a>(
        _surface: SurfaceToken,
        session_id: u32,
        mode: CameraWhiteBalanceMode,
        temperature_k: f32,
        tint: f32,
    ) -> Result<(u32, CameraWhiteBalanceMode, f32, f32), NvModStatus> {
        check(temperature_k.is_finite() && tint.is_finite() && (mode != CameraWhiteBalanceMode::Manual || temperature_k > 0.0))?;
        Ok((session_id, mode, temperature_k, tint))
    }

    /// Quality `0..=100` (`0`: the browser default).
    fn pre_take_photo<'a>(
        _surface: SurfaceToken,
        session_id: u32,
        opts: PhotoCaptureOptions,
    ) -> Result<(u32, PhotoCaptureOptions), NvModStatus> {
        check(opts.quality <= 100)?;
        Ok((session_id, opts))
    }

    /// Quality normalized by the camera policy (`0` -> default, `> 100` -> `100`).
    fn pre_take_snapshot<'a>(
        _surface: SurfaceToken,
        session_id: u32,
        mut opts: SnapshotOptions,
    ) -> Result<(u32, SnapshotOptions), NvModStatus> {
        opts.quality = normalize_snapshot_quality(opts.quality);
        Ok((session_id, opts))
    }
}
