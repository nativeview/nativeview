//! Manual exposure, white-balance, zoom-ramp, and snapshot-quality validation & clamping.

use nativeview_host_services::ServiceError;

use crate::negotiate::clamp_zoom;
use crate::policy::{
    CAMERA_DEFAULT_SNAPSHOT_QUALITY, CAMERA_MAX_WB_TEMPERATURE_K, CAMERA_MAX_WB_TINT_ABS,
    CAMERA_MAX_ZOOM_RAMP_RATE_TENTHS, CAMERA_MIN_WB_TEMPERATURE_K,
    CAMERA_MIN_ZOOM_RAMP_RATE_TENTHS,
};
use crate::spec::{CameraDeviceInfo, CameraWhiteBalanceMode};

/// Minimum supported white-balance color temperature in Kelvin.
pub const MIN_WB_TEMPERATURE_K: f32 = CAMERA_MIN_WB_TEMPERATURE_K as f32;
/// Maximum supported white-balance color temperature in Kelvin.
pub const MAX_WB_TEMPERATURE_K: f32 = CAMERA_MAX_WB_TEMPERATURE_K as f32;
/// Minimum supported white-balance green/magenta tint offset.
pub const MIN_WB_TINT: f32 = -(CAMERA_MAX_WB_TINT_ABS as f32);
/// Maximum supported white-balance green/magenta tint offset.
pub const MAX_WB_TINT: f32 = CAMERA_MAX_WB_TINT_ABS as f32;
/// Minimum allowed zoom ramp rate (powers-of-two per second).
pub const MIN_ZOOM_RAMP_RATE: f32 = (CAMERA_MIN_ZOOM_RAMP_RATE_TENTHS as f32) / 10.0;
/// Maximum allowed zoom ramp rate (powers-of-two per second).
pub const MAX_ZOOM_RAMP_RATE: f32 = (CAMERA_MAX_ZOOM_RAMP_RATE_TENTHS as f32) / 10.0;

/// Manual exposure values adjusted to what the device supports.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClampedManualExposure {
    /// Sensor sensitivity (ISO), e.g. `400.0`.
    pub iso: f32,
    /// Shutter time in nanoseconds, e.g. `8_333_333` for 1/120 s.
    pub duration_ns: u64,
}

/// White-balance settings adjusted to the supported ranges.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClampedWhiteBalance {
    /// White-balance mode as requested.
    pub mode: CameraWhiteBalanceMode,
    /// Color temperature in Kelvin, e.g. `5600.0`.
    pub temperature_k: f32,
    /// Green/magenta tint offset, e.g. `0.0` for neutral.
    pub tint: f32,
}

/// Smooth zoom settings adjusted to what the device supports.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClampedZoomRamp {
    /// Target zoom factor, e.g. `2.0`.
    pub zoom: f32,
    /// How fast to zoom, in powers of two per second, e.g. `1.0`.
    pub rate: f32,
}

/// Checks manual ISO and shutter time and clamps them to `device`'s supported ranges. Fails with
/// `InvalidArg` if `iso` or `duration_ns` is not positive and finite, and with `Unsupported` if
/// the device has no manual exposure.
#[inline]
pub fn validate_and_clamp_manual_exposure(
    iso: f32,
    duration_ns: u64,
    device: &CameraDeviceInfo,
) -> Result<ClampedManualExposure, ServiceError> {
    if !iso.is_finite() || iso <= 0.0 || duration_ns == 0 {
        return Err(ServiceError::InvalidArg(
            "manual exposure iso and duration_ns must be finite and > 0".into(),
        ));
    }
    if !device.supports_manual_3a {
        return Err(ServiceError::Unsupported);
    }
    let min_iso = if device.min_iso.is_finite() && device.min_iso > 0.0 {
        device.min_iso
    } else {
        1.0
    };
    let max_iso = if device.max_iso.is_finite() && device.max_iso >= min_iso {
        device.max_iso
    } else {
        min_iso
    };
    let min_dur = device.min_exposure_duration_ns.max(1);
    let max_dur = device.max_exposure_duration_ns.max(min_dur);
    Ok(ClampedManualExposure {
        iso: iso.clamp(min_iso, max_iso),
        duration_ns: duration_ns.clamp(min_dur, max_dur),
    })
}

/// Checks white-balance values and clamps temperature and tint to the supported ranges. Fails
/// with `InvalidArg` for non-finite values (or a non-positive temperature in `Manual` mode), and
/// with `Unsupported` if `Manual` is requested on a device without white-balance gains.
#[inline]
pub fn validate_and_clamp_white_balance(
    mode: CameraWhiteBalanceMode,
    temperature_k: f32,
    tint: f32,
    device: &CameraDeviceInfo,
) -> Result<ClampedWhiteBalance, ServiceError> {
    if !temperature_k.is_finite() || !tint.is_finite() {
        return Err(ServiceError::InvalidArg(
            "white balance temperature_k and tint must be finite".into(),
        ));
    }
    if mode == CameraWhiteBalanceMode::Manual {
        if temperature_k <= 0.0 {
            return Err(ServiceError::InvalidArg(
                "manual white balance temperature_k must be > 0".into(),
            ));
        }
        if !device.supports_wb_gains {
            return Err(ServiceError::Unsupported);
        }
    }
    Ok(ClampedWhiteBalance {
        mode,
        temperature_k: temperature_k.clamp(MIN_WB_TEMPERATURE_K, MAX_WB_TEMPERATURE_K),
        tint: tint.clamp(MIN_WB_TINT, MAX_WB_TINT),
    })
}

/// Checks a smooth zoom request. `zoom` is clamped to `device`'s zoom range and `rate` to
/// [`MIN_ZOOM_RAMP_RATE`]..=[`MAX_ZOOM_RAMP_RATE`]. Fails with `InvalidArg` if either is not
/// positive and finite.
#[inline]
pub fn validate_and_clamp_zoom_ramp(
    zoom: f32,
    rate: f32,
    device: &CameraDeviceInfo,
) -> Result<ClampedZoomRamp, ServiceError> {
    if !zoom.is_finite() || zoom <= 0.0 || !rate.is_finite() || rate <= 0.0 {
        return Err(ServiceError::InvalidArg(
            "zoom ramp target and rate must be finite and > 0".into(),
        ));
    }
    Ok(ClampedZoomRamp {
        zoom: clamp_zoom(zoom, device),
        rate: rate.clamp(MIN_ZOOM_RAMP_RATE, MAX_ZOOM_RAMP_RATE),
    })
}

/// Default lossy compression quality (`1..=100`) when [`crate::SnapshotOptions::quality`] is `0`.
pub const DEFAULT_SNAPSHOT_QUALITY: u8 = CAMERA_DEFAULT_SNAPSHOT_QUALITY;

/// Normalizes a requested snapshot quality (`0` -> [`DEFAULT_SNAPSHOT_QUALITY`], `> 100` -> `100`).
#[must_use]
#[inline]
pub const fn normalize_snapshot_quality(quality: u8) -> u8 {
    if quality == 0 {
        DEFAULT_SNAPSHOT_QUALITY
    } else if quality > 100 {
        100
    } else {
        quality
    }
}
