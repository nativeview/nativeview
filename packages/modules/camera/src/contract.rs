//! [`CameraRules`]: camera's spec contract (`contract = "crate::CameraRules"`). It wraps every call
//! through `CameraService` and `box_camera_host_ops` on every platform leaf: finite / in-range
//! controls, photo quality, photo bound, and the camera policy a host cannot read
//! (`MIN/MAX_ZOOM_RAMP_RATE`, `normalize_snapshot_quality`). Leaves receive the validated,
//! normalized arguments.

use nativeview_abi::{NvModStatus, SurfaceToken};

use crate::spec::CameraContract;
use crate::{
    normalize_snapshot_quality, CameraSessionConfig, CameraWhiteBalanceMode, CapturedPhoto,
    PhotoCaptureOptions, SnapshotOptions, MAX_ZOOM_RAMP_RATE, MIN_ZOOM_RAMP_RATE,
};

/// Camera's contract.
#[derive(Debug, Clone, Copy, Default)]
pub struct CameraRules;

type Done<T> = Box<dyn FnOnce(Result<T, NvModStatus>) + Send>;
type Status = Result<(), NvModStatus>;

fn check(ok: bool) -> Status {
    if ok { Ok(()) } else { Err(NvModStatus::InvalidArg) }
}

/// Runs `next` when `gate` passes, otherwise completes `on_done` with its error.
fn gated<T>(gate: Status, on_done: Done<T>, next: impl FnOnce(Done<T>) -> Option<u64>) -> Option<u64> {
    match gate {
        Ok(()) => next(on_done),
        Err(e) => {
            on_done(Err(e));
            None
        }
    }
}

/// A photo bound, when given, has no zero side.
fn session_config(config: &CameraSessionConfig) -> Status {
    check(config.max_photo_dimensions.is_none_or(|d| d.width > 0 && d.height > 0))
}

impl CameraContract for CameraRules {
    fn open_session(
        _surface: SurfaceToken,
        config: CameraSessionConfig,
        on_done: Done<u32>,
        next: impl FnOnce(CameraSessionConfig, Done<u32>) -> Option<u64>,
    ) -> Option<u64> {
        gated(session_config(&config), on_done, |d| next(config, d))
    }

    fn configure_session(
        _surface: SurfaceToken,
        session_id: u32,
        config: CameraSessionConfig,
        on_done: Done<()>,
        next: impl FnOnce(u32, CameraSessionConfig, Done<()>) -> Option<u64>,
    ) -> Option<u64> {
        gated(session_config(&config), on_done, |d| next(session_id, config, d))
    }

    fn set_zoom(_surface: SurfaceToken, session_id: u32, zoom: f32, mut next: impl FnMut(u32, f32) -> Status) -> Status {
        check(zoom.is_finite() && zoom > 0.0)?;
        next(session_id, zoom)
    }

    /// The rate clamps to the camera policy's ramp bounds.
    fn ramp_zoom(_surface: SurfaceToken, session_id: u32, zoom: f32, rate: f32, mut next: impl FnMut(u32, f32, f32) -> Status) -> Status {
        check(zoom.is_finite() && zoom > 0.0 && rate.is_finite() && rate > 0.0)?;
        next(session_id, zoom, rate.clamp(MIN_ZOOM_RAMP_RATE, MAX_ZOOM_RAMP_RATE))
    }

    fn focus_point(_surface: SurfaceToken, session_id: u32, x: f32, y: f32, mut next: impl FnMut(u32, f32, f32) -> Status) -> Status {
        check((0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y))?;
        next(session_id, x, y)
    }

    fn set_exposure_bias(_surface: SurfaceToken, session_id: u32, ev: f32, mut next: impl FnMut(u32, f32) -> Status) -> Status {
        check(ev.is_finite())?;
        next(session_id, ev)
    }

    fn set_manual_exposure(
        _surface: SurfaceToken,
        session_id: u32,
        iso: f32,
        duration_ns: u64,
        mut next: impl FnMut(u32, f32, u64) -> Status,
    ) -> Status {
        check(iso.is_finite() && iso > 0.0 && duration_ns > 0)?;
        next(session_id, iso, duration_ns)
    }

    /// `Manual` needs a positive temperature.
    fn set_white_balance(
        _surface: SurfaceToken,
        session_id: u32,
        mode: CameraWhiteBalanceMode,
        temperature_k: f32,
        tint: f32,
        mut next: impl FnMut(u32, CameraWhiteBalanceMode, f32, f32) -> Status,
    ) -> Status {
        check(temperature_k.is_finite() && tint.is_finite() && (mode != CameraWhiteBalanceMode::Manual || temperature_k > 0.0))?;
        next(session_id, mode, temperature_k, tint)
    }

    /// Quality `0..=100` (`0`: the platform default).
    fn take_photo(
        _surface: SurfaceToken,
        session_id: u32,
        opts: PhotoCaptureOptions,
        on_done: Done<CapturedPhoto>,
        next: impl FnOnce(u32, PhotoCaptureOptions, Done<CapturedPhoto>) -> Option<u64>,
    ) -> Option<u64> {
        gated(check(opts.quality <= 100), on_done, |d| next(session_id, opts, d))
    }

    /// Quality normalized by the camera policy (`0` -> default, `> 100` -> `100`).
    fn take_snapshot(
        _surface: SurfaceToken,
        session_id: u32,
        mut opts: SnapshotOptions,
        on_done: Done<CapturedPhoto>,
        next: impl FnOnce(u32, SnapshotOptions, Done<CapturedPhoto>) -> Option<u64>,
    ) -> Option<u64> {
        opts.quality = normalize_snapshot_quality(opts.quality);
        next(session_id, opts, on_done)
    }
}
