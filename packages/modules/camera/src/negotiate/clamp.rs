//! Clamping requested frame rate, zoom, and exposure bias to what a format or device supports.

use crate::spec::{CameraDeviceInfo, CameraFormatInfo};

use super::NegotiatedFormat;

/// Validates and returns `(min_fps, max_fps)` iff both bounds are finite, strictly positive, and
/// non-inverted (`min_fps <= max_fps`).
#[inline]
pub(super) fn sanitize_fps_range(format: &CameraFormatInfo) -> Option<(f32, f32)> {
    if !format.min_fps.is_finite()
        || !format.max_fps.is_finite()
        || format.min_fps <= 0.0
        || format.max_fps <= 0.0
        || format.min_fps > format.max_fps
    {
        return None;
    }
    Some((format.min_fps, format.max_fps))
}

#[inline]
pub(super) fn sanitized_max_fps(format: &CameraFormatInfo) -> f32 {
    sanitize_fps_range(format).map_or(0.0, |(_, max_fps)| max_fps)
}

/// The frame rate `format` will actually run when you ask for `requested_fps`: clamped to
/// `format.min_fps..=format.max_fps`. A zero, negative, or NaN request means 30 fps (clamped
/// the same way); a format with an invalid range yields `30.0`.
///
/// ```
/// # use nativeview_camera::{clamp_fps, CameraFormatInfo};
/// let format = CameraFormatInfo { min_fps: 1.0, max_fps: 30.0, ..CameraFormatInfo::default() };
/// assert_eq!(clamp_fps(60.0, &format), 30.0);
/// assert_eq!(clamp_fps(0.0, &format), 30.0);
/// ```
#[must_use]
#[inline]
pub fn clamp_fps(requested_fps: f32, format: &CameraFormatInfo) -> f32 {
    let Some((min_fps, max_fps)) = sanitize_fps_range(format) else {
        return 30.0;
    };
    if !requested_fps.is_finite() || requested_fps <= 0.0 {
        return 30.0f32.clamp(min_fps, max_fps);
    }
    requested_fps.clamp(min_fps, max_fps)
}

/// The zoom factor `device` will actually use for `requested_zoom`: clamped to
/// `device.min_zoom..=device.max_zoom`. A zero, negative, or NaN request means the device's
/// `neutral_zoom` (its "1x" view).
#[must_use]
#[inline]
pub fn clamp_zoom(requested_zoom: f32, device: &CameraDeviceInfo) -> f32 {
    let min_z = if device.min_zoom.is_finite() && device.min_zoom > 0.0 {
        device.min_zoom
    } else {
        1.0
    };
    let max_z = if device.max_zoom.is_finite() && device.max_zoom >= min_z {
        device.max_zoom
    } else {
        min_z
    };
    let neutral = if device.neutral_zoom.is_finite() && device.neutral_zoom > 0.0 {
        device.neutral_zoom.clamp(min_z, max_z)
    } else {
        1.0f32.clamp(min_z, max_z)
    };
    if !requested_zoom.is_finite() || requested_zoom <= 0.0 {
        return neutral;
    }
    requested_zoom.clamp(min_z, max_z)
}

/// The exposure compensation (EV stops) `device` will actually use for `requested_ev`: clamped
/// to `device.min_exposure_bias..=device.max_exposure_bias`; NaN means `0.0`.
#[must_use]
#[inline]
pub fn clamp_exposure_bias(requested_ev: f32, device: &CameraDeviceInfo) -> f32 {
    let min_ev = if device.min_exposure_bias.is_finite() {
        device.min_exposure_bias
    } else {
        0.0
    };
    let max_ev = if device.max_exposure_bias.is_finite() && device.max_exposure_bias >= min_ev {
        device.max_exposure_bias
    } else {
        min_ev
    };
    if !requested_ev.is_finite() {
        return 0.0f32.clamp(min_ev, max_ev);
    }
    requested_ev.clamp(min_ev, max_ev)
}


/// Fills in [`NegotiatedFormat::effective_zoom`] and
/// [`NegotiatedFormat::effective_exposure_bias`] with `requested_zoom` and `requested_ev`
/// clamped to `device` (see [`clamp_zoom`] and [`clamp_exposure_bias`]).
#[inline]
pub fn clamp_controls_for_device(
    negotiated: &mut NegotiatedFormat,
    device: &CameraDeviceInfo,
    requested_zoom: f32,
    requested_ev: f32,
) {
    negotiated.effective_zoom = clamp_zoom(requested_zoom, device);
    negotiated.effective_exposure_bias = clamp_exposure_bias(requested_ev, device);
}
