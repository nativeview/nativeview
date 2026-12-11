//! Orientation and coordinate mapping for the camera preview.
//!
//! Turns the sensor orientation, display rotation, camera facing and mirror mode into the rotation
//! and mirroring needed for an upright preview. Also converts normalized points between view and
//! sensor coordinates (for example a tap-to-focus point), taking `Cover`, `Contain` and `Fill`
//! scaling into account.

use crate::table::{CameraMirrorMode, CameraResizeMode};

/// Resolved upright preview presentation transform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ResolvedPreviewTransform {
    /// Clockwise rotation in degrees (`0 | 90 | 180 | 270`) turning sensor coordinates upright.
    pub rotation_deg: u16,
    /// Whether the upright preview is mirrored horizontally in view space.
    pub mirror_x: bool,
}

/// Axis-aligned rectangle in normalized `[0.0, 1.0]` coordinate space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NormalizedRect {
    /// Left edge, `0.0` (left of the view) to `1.0` (right), e.g. `0.25`.
    pub x: f32,
    /// Top edge, `0.0` (top of the view) to `1.0` (bottom), e.g. `0.25`.
    pub y: f32,
    /// Width as a fraction of the view width, e.g. `0.5` for half.
    pub width: f32,
    /// Height as a fraction of the view height, e.g. `0.5` for half.
    pub height: f32,
}

impl NormalizedRect {
    /// Creates a rectangle from its left edge, top edge, width and height, all in `0.0..=1.0`.
    #[must_use]
    #[inline]
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

/// Normalizes an arbitrary degree angle to the nearest right angle (`0 | 90 | 180 | 270`).
#[must_use]
#[inline]
pub const fn normalize_right_angle(deg: u16) -> u16 {
    let rem = deg % 360;
    ((rem + 45) / 90 * 90) % 360
}

/// Resolves the clockwise preview rotation and horizontal mirror flag from hardware sensor
/// orientation, display rotation (CCW degrees as reported by Android/Apple display APIs),
/// camera facing, and [`CameraMirrorMode`].
#[must_use]
#[inline]
pub const fn resolve_preview_transform(
    sensor_orientation_deg: u16,
    display_rotation_deg: u16,
    is_front_camera: bool,
    mirror_mode: CameraMirrorMode,
) -> ResolvedPreviewTransform {
    let sensor = normalize_right_angle(sensor_orientation_deg);
    let display = normalize_right_angle(display_rotation_deg);
    let rotation_deg = if is_front_camera {
        (sensor + display) % 360
    } else {
        (sensor + 360 - display) % 360
    };
    let mirror_x = match mirror_mode {
        CameraMirrorMode::Auto => is_front_camera,
        CameraMirrorMode::Never => false,
        CameraMirrorMode::Always => true,
    };
    ResolvedPreviewTransform {
        rotation_deg,
        mirror_x,
    }
}

#[inline]
fn fit_scales(
    view_size: (f32, f32),
    buffer_size: (u32, u32),
    fit: CameraResizeMode,
    rotation_deg: u16,
) -> Option<(f32, f32)> {
    let (vw, vh) = view_size;
    let (bw, bh) = buffer_size;
    if !vw.is_finite() || !vh.is_finite() || vw <= 0.0 || vh <= 0.0 || bw == 0 || bh == 0 {
        return None;
    }
    let rot = normalize_right_angle(rotation_deg);
    let (ow, oh) = if rot == 90 || rot == 270 {
        (f64::from(bh), f64::from(bw))
    } else {
        (f64::from(bw), f64::from(bh))
    };
    let view_aspect = f64::from(vw) / f64::from(vh);
    let img_aspect = ow / oh;
    if !view_aspect.is_finite()
        || view_aspect <= 0.0
        || !img_aspect.is_finite()
        || img_aspect <= 0.0
    {
        return None;
    }
    let (sx, sy) = match fit {
        CameraResizeMode::Fill => (1.0f64, 1.0f64),
        CameraResizeMode::Cover => {
            if img_aspect >= view_aspect {
                (img_aspect / view_aspect, 1.0)
            } else {
                (1.0, view_aspect / img_aspect)
            }
        }
        CameraResizeMode::Contain => {
            if img_aspect >= view_aspect {
                (1.0, view_aspect / img_aspect)
            } else {
                (img_aspect / view_aspect, 1.0)
            }
        }
    };
    let (sx32, sy32) = (sx as f32, sy as f32);
    if !sx32.is_finite() || !sy32.is_finite() || sx32 <= 0.0 || sy32 <= 0.0 {
        return None;
    }
    Some((sx32, sy32))
}

#[inline]
fn rotate_cw(x: f32, y: f32, rot: u16) -> (f32, f32) {
    match normalize_right_angle(rot) {
        90 => (1.0 - y, x),
        180 => (1.0 - x, 1.0 - y),
        270 => (y, 1.0 - x),
        _ => (x, y),
    }
}

#[inline]
fn rotate_ccw(x: f32, y: f32, rot: u16) -> (f32, f32) {
    match normalize_right_angle(rot) {
        90 => (y, 1.0 - x),
        180 => (1.0 - x, 1.0 - y),
        270 => (1.0 - y, x),
        _ => (x, y),
    }
}

/// Maps a normalized sensor point `(sx, sy)` in `[0, 1]^2` into normalized preview view
/// coordinates `(vx, vy)` (may fall outside `[0, 1]` when cropped by `Cover`).
#[must_use]
pub fn map_sensor_point_to_view(
    sensor_point: (f32, f32),
    view_size: (f32, f32),
    buffer_size: (u32, u32),
    fit: CameraResizeMode,
    transform: ResolvedPreviewTransform,
) -> Option<(f32, f32)> {
    let (sx, sy) = sensor_point;
    if !sx.is_finite() || !sy.is_finite() {
        return None;
    }
    let (scale_x, scale_y) = fit_scales(view_size, buffer_size, fit, transform.rotation_deg)?;
    let (ux, uy) = rotate_cw(sx, sy, transform.rotation_deg);
    let mx = if transform.mirror_x { 1.0 - ux } else { ux };
    let vx = (mx - 0.5) * scale_x + 0.5;
    let vy = (uy - 0.5) * scale_y + 0.5;
    if !vx.is_finite() || !vy.is_finite() {
        return None;
    }
    Some((vx, vy))
}

/// Maps a normalized preview view point `(vx, vy)` (e.g. a user tap-to-focus gesture) into
/// normalized sensor coordinates `(sx, sy)` in `[0, 1]^2`.
///
/// Returns `None` if inputs are degenerate/non-finite or if the tap lands inside letterbox/pillarbox
/// bars outside the rendered image (`Contain` mode).
#[must_use]
pub fn map_view_point_to_sensor(
    view_point: (f32, f32),
    view_size: (f32, f32),
    buffer_size: (u32, u32),
    fit: CameraResizeMode,
    transform: ResolvedPreviewTransform,
) -> Option<(f32, f32)> {
    let (vx, vy) = view_point;
    if !vx.is_finite() || !vy.is_finite() {
        return None;
    }
    let (scale_x, scale_y) = fit_scales(view_size, buffer_size, fit, transform.rotation_deg)?;
    let mx = (vx - 0.5) / scale_x + 0.5;
    let my = (vy - 0.5) / scale_y + 0.5;
    const EPS: f32 = 1e-5;
    if !(-EPS..=1.0 + EPS).contains(&mx) || !(-EPS..=1.0 + EPS).contains(&my) {
        return None;
    }
    let mx_c = mx.clamp(0.0, 1.0);
    let my_c = my.clamp(0.0, 1.0);
    let ux = if transform.mirror_x { 1.0 - mx_c } else { mx_c };
    let (sx, sy) = rotate_ccw(ux, my_c, transform.rotation_deg);
    Some((sx.clamp(0.0, 1.0), sy.clamp(0.0, 1.0)))
}

/// Maps a normalized sensor bounding box (e.g. face/barcode detection rect in `[0, 1]^2`) into
/// normalized preview view coordinates, accounting for rotation, mirroring, and `fit`.
#[must_use]
pub fn map_sensor_rect_to_view(
    sensor_rect: NormalizedRect,
    view_size: (f32, f32),
    buffer_size: (u32, u32),
    fit: CameraResizeMode,
    transform: ResolvedPreviewTransform,
) -> Option<NormalizedRect> {
    if !sensor_rect.x.is_finite()
        || !sensor_rect.y.is_finite()
        || !sensor_rect.width.is_finite()
        || !sensor_rect.height.is_finite()
        || sensor_rect.width < 0.0
        || sensor_rect.height < 0.0
    {
        return None;
    }
    let x0 = sensor_rect.x;
    let y0 = sensor_rect.y;
    let x1 = sensor_rect.x + sensor_rect.width;
    let y1 = sensor_rect.y + sensor_rect.height;
    let c0 = map_sensor_point_to_view((x0, y0), view_size, buffer_size, fit, transform)?;
    let c1 = map_sensor_point_to_view((x1, y1), view_size, buffer_size, fit, transform)?;
    let min_x = c0.0.min(c1.0);
    let max_x = c0.0.max(c1.0);
    let min_y = c0.1.min(c1.1);
    let max_y = c0.1.max(c1.1);
    Some(NormalizedRect {
        x: min_x,
        y: min_y,
        width: max_x - min_x,
        height: max_y - min_y,
    })
}
