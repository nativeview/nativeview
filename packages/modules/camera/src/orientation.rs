//! Orientation and coordinate mapping for the camera preview.
//!
//! Turns the sensor orientation, display rotation, camera facing, and mirror mode into the
//! rotation and mirroring needed for an upright preview. Converts normalized points and rects
//! between view and sensor coordinates using [`nativeview_media_fit::compute_placement`] so all
//! five [`CameraResizeMode`] modes (`Cover`, `Contain`, `Fill`, `None`, `ScaleDown`),
//! [`nativeview_media_fit::ObjectPosition`], and [`nativeview_media_fit::ViewBox`] crops stay
//! 100% consistent with rendering.

use nativeview_media_fit::{compute_placement, Framing};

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
        Self { x, y, width, height }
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
    ResolvedPreviewTransform { rotation_deg, mirror_x }
}

#[inline]
fn oriented_placement(
    view_size: (f32, f32),
    buffer_size: (u32, u32),
    framing: Framing,
    rotation_deg: u16,
) -> Option<nativeview_media_fit::ImagePlacement> {
    let (vw, vh) = view_size;
    let (bw, bh) = buffer_size;
    if !vw.is_finite() || !vh.is_finite() || vw <= 0.0 || vh <= 0.0 || bw == 0 || bh == 0 {
        return None;
    }
    let aspect = vw / vh;
    if !aspect.is_finite() || aspect <= 0.0 {
        return None;
    }
    let rot = normalize_right_angle(rotation_deg);
    let (ow, oh) = if rot == 90 || rot == 270 {
        (bh as f32, bw as f32)
    } else {
        (bw as f32, bh as f32)
    };
    let p = compute_placement(0.0, 0.0, vw, vh, ow, oh, framing)?;
    if !p.image_w.is_finite()
        || !p.image_h.is_finite()
        || p.image_w <= 0.0
        || p.image_h <= 0.0
        || !(p.image_w / vw).is_finite()
        || !(p.image_h / vh).is_finite()
    {
        return None;
    }
    Some(p)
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
/// coordinates `(vx, vy)` using full shared [`Framing`] (fit,
/// [`nativeview_media_fit::ObjectPosition`], [`nativeview_media_fit::ViewBox`]).
#[must_use]
pub fn map_sensor_point_to_view_framed(
    sensor_point: (f32, f32),
    view_size: (f32, f32),
    buffer_size: (u32, u32),
    framing: impl Into<Framing>,
    transform: ResolvedPreviewTransform,
) -> Option<(f32, f32)> {
    let (sx, sy) = sensor_point;
    if !sx.is_finite() || !sy.is_finite() {
        return None;
    }
    let p = oriented_placement(view_size, buffer_size, framing.into(), transform.rotation_deg)?;
    let (ux, uy) = rotate_cw(sx, sy, transform.rotation_deg);
    let mx = if transform.mirror_x { 1.0 - ux } else { ux };
    let vx = (p.image_x + mx * p.image_w) / view_size.0;
    let vy = (p.image_y + uy * p.image_h) / view_size.1;
    if !vx.is_finite() || !vy.is_finite() {
        return None;
    }
    Some((vx, vy))
}

/// Maps a normalized sensor point `(sx, sy)` in `[0, 1]^2` into normalized preview view
/// coordinates `(vx, vy)` (may fall outside `[0, 1]` when cropped by `Cover`/`None`).
#[must_use]
pub fn map_sensor_point_to_view(
    sensor_point: (f32, f32),
    view_size: (f32, f32),
    buffer_size: (u32, u32),
    fit: CameraResizeMode,
    transform: ResolvedPreviewTransform,
) -> Option<(f32, f32)> {
    map_sensor_point_to_view_framed(
        sensor_point,
        view_size,
        buffer_size,
        Framing::new(fit.to_image_fit()),
        transform,
    )
}

#[inline]
fn invert_view_point(
    view_point: (f32, f32),
    view_size: (f32, f32),
    buffer_size: (u32, u32),
    framing: Framing,
    transform: ResolvedPreviewTransform,
    clip_to_visible_dst: bool,
) -> Option<(f32, f32)> {
    let (vx, vy) = view_point;
    if !vx.is_finite() || !vy.is_finite() {
        return None;
    }
    let p = oriented_placement(view_size, buffer_size, framing, transform.rotation_deg)?;
    let px = vx * view_size.0;
    let py = vy * view_size.1;
    if clip_to_visible_dst {
        let eps_x = (view_size.0 * 1e-5).max(1e-5);
        let eps_y = (view_size.1 * 1e-5).max(1e-5);
        if px < p.dst_x - eps_x
            || px > p.dst_x + p.dst_w + eps_x
            || py < p.dst_y - eps_y
            || py > p.dst_y + p.dst_h + eps_y
        {
            return None;
        }
    }
    let mx = (px - p.image_x) / p.image_w;
    let my = (py - p.image_y) / p.image_h;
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

/// Inverts a normalized preview view point `(vx, vy)` into normalized sensor coordinates
/// `(sx, sy)` in `[0, 1]^2` under full shared [`Framing`].
///
/// Preserves exact roundtrip inversion for points projected outside `[0, 1]` by `Cover`/`None`
/// while still returning `None` for letterbox/pillarbox points outside the rendered image. Use
/// [`map_visible_view_point_to_sensor_framed`] when hit-testing user taps against the clipped
/// visible viewport rectangle.
#[must_use]
pub fn map_view_point_to_sensor_framed(
    view_point: (f32, f32),
    view_size: (f32, f32),
    buffer_size: (u32, u32),
    framing: impl Into<Framing>,
    transform: ResolvedPreviewTransform,
) -> Option<(f32, f32)> {
    invert_view_point(view_point, view_size, buffer_size, framing.into(), transform, false)
}

/// Hit-tests a normalized tap `(vx, vy)` against the clipped visible preview region
/// (`dst_x..dst_x+dst_w`, `dst_y..dst_y+dst_h`) and maps visible hits into sensor coordinates.
///
/// Returns `None` for taps outside the visible viewport or outside the cropped `ViewBox` region.
#[must_use]
pub fn map_visible_view_point_to_sensor_framed(
    view_point: (f32, f32),
    view_size: (f32, f32),
    buffer_size: (u32, u32),
    framing: impl Into<Framing>,
    transform: ResolvedPreviewTransform,
) -> Option<(f32, f32)> {
    invert_view_point(view_point, view_size, buffer_size, framing.into(), transform, true)
}

/// Maps a normalized preview view point `(vx, vy)` into normalized sensor coordinates `(sx, sy)`.
#[must_use]
pub fn map_view_point_to_sensor(
    view_point: (f32, f32),
    view_size: (f32, f32),
    buffer_size: (u32, u32),
    fit: CameraResizeMode,
    transform: ResolvedPreviewTransform,
) -> Option<(f32, f32)> {
    map_view_point_to_sensor_framed(
        view_point,
        view_size,
        buffer_size,
        Framing::new(fit.to_image_fit()),
        transform,
    )
}

/// Maps a normalized sensor bounding box into normalized preview view coordinates under full
/// shared [`Framing`].
#[must_use]
pub fn map_sensor_rect_to_view_framed(
    sensor_rect: NormalizedRect,
    view_size: (f32, f32),
    buffer_size: (u32, u32),
    framing: impl Into<Framing>,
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
    let f = framing.into();
    let c0 = map_sensor_point_to_view_framed((sensor_rect.x, sensor_rect.y), view_size, buffer_size, f, transform)?;
    let c1 = map_sensor_point_to_view_framed(
        (sensor_rect.x + sensor_rect.width, sensor_rect.y + sensor_rect.height),
        view_size,
        buffer_size,
        f,
        transform,
    )?;
    let min_x = c0.0.min(c1.0);
    let max_x = c0.0.max(c1.0);
    let min_y = c0.1.min(c1.1);
    let max_y = c0.1.max(c1.1);
    Some(NormalizedRect { x: min_x, y: min_y, width: max_x - min_x, height: max_y - min_y })
}

/// Maps a normalized sensor bounding box into normalized preview view coordinates, accounting
/// for rotation, mirroring, and `fit`.
#[must_use]
pub fn map_sensor_rect_to_view(
    sensor_rect: NormalizedRect,
    view_size: (f32, f32),
    buffer_size: (u32, u32),
    fit: CameraResizeMode,
    transform: ResolvedPreviewTransform,
) -> Option<NormalizedRect> {
    map_sensor_rect_to_view_framed(
        sensor_rect,
        view_size,
        buffer_size,
        Framing::new(fit.to_image_fit()),
        transform,
    )
}

#[cfg(test)]
mod framing_tests {
    use super::*;
    use nativeview_media_fit::{ImageFit, ObjectPosition, ViewBox};

    #[test]
    fn all_five_resize_modes_cover_overflow_roundtrip_and_visible_hit_testing() {
        let id = ResolvedPreviewTransform { rotation_deg: 0, mirror_x: false };
        for mode in [
            CameraResizeMode::Cover,
            CameraResizeMode::Contain,
            CameraResizeMode::Fill,
            CameraResizeMode::None,
            CameraResizeMode::ScaleDown,
        ] {
            let vp = map_sensor_point_to_view((0.5, 0.5), (100.0, 100.0), (200, 100), mode, id)
                .expect("center maps");
            assert!((vp.0 - 0.5).abs() < 1e-4 && (vp.1 - 0.5).abs() < 1e-4);
            let sp = map_view_point_to_sensor(vp, (100.0, 100.0), (200, 100), mode, id)
                .expect("center roundtrips");
            assert!((sp.0 - 0.5).abs() < 1e-4 && (sp.1 - 0.5).abs() < 1e-4);
        }

        // Cover overflow point (`x < 0`): unrestricted roundtrip succeeds, visible hit-test rejects.
        let vp_off = map_sensor_point_to_view((0.35, 0.6), (390.0, 844.0), (1920, 1080), CameraResizeMode::Cover, id)
            .expect("cover projection");
        assert!(vp_off.0 < 0.0);
        let back = map_view_point_to_sensor(vp_off, (390.0, 844.0), (1920, 1080), CameraResizeMode::Cover, id)
            .expect("unrestricted cover roundtrip");
        assert!((back.0 - 0.35).abs() < 1e-4 && (back.1 - 0.6).abs() < 1e-4);
        assert_eq!(
            map_visible_view_point_to_sensor_framed(vp_off, (390.0, 844.0), (1920, 1080), ImageFit::Cover, id),
            None
        );

        // Framed top-pinned Contain: 200x100 in 100x100 occupies y in [0, 0.5].
        let top = Framing::new(ImageFit::Contain).with_position(ObjectPosition::TOP);
        assert_eq!(map_view_point_to_sensor_framed((0.5, 0.75), (100.0, 100.0), (200, 100), top, id), None);
        let sp = map_visible_view_point_to_sensor_framed((0.5, 0.25), (100.0, 100.0), (200, 100), top, id).unwrap();
        assert!((sp.0 - 0.5).abs() < 1e-4 && (sp.1 - 0.5).abs() < 1e-4);

        // Cropped right half (`x=0.5, w=0.5`) filled into 100x100: sensor (0.75, 0.5) -> view (0.5, 0.5).
        let crop = Framing::new(ImageFit::Fill).with_view_box(ViewBox::new(0.5, 0.0, 0.5, 1.0));
        let vp = map_sensor_point_to_view_framed((0.75, 0.5), (100.0, 100.0), (200, 100), crop, id).unwrap();
        assert!((vp.0 - 0.5).abs() < 1e-4 && (vp.1 - 0.5).abs() < 1e-4);
        let back = map_visible_view_point_to_sensor_framed(vp, (100.0, 100.0), (200, 100), crop, id).unwrap();
        assert!((back.0 - 0.75).abs() < 1e-4 && (back.1 - 0.5).abs() < 1e-4);
    }
}
