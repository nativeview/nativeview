//! Focal-point zoom, keyboard nudge/resize, ARIA valuetext formatting, and assistive-technology
//! numeric handle delta helpers for [`crate::ImageCropper`].

use super::geometry::{
    CropAspect, CropConstraints, CropHandle, CropKeyOutcome, CropRegion, clamp_crop_region,
    default_crop_for_aspect, effective_dim_bounds, locked_dim_bounds, move_crop_region,
    normalized_aspect, resize_crop_region,
};

/// Scales the crop box inversely by `zoom_delta` (`> 1.0` zooms in / shrinks crop box around
/// `(focal_x, focal_y)`, `< 1.0` zooms out / expands crop box), enforcing `min_zoom` and
/// `max_zoom` from `constraints`. Both axes share ONE scale factor clamped so neither axis leaves
/// its bounds, preserving the crop's aspect and keeping the focal point fixed when one axis
/// saturates first.
#[must_use]
pub fn zoom_crop_region(
    region: CropRegion,
    zoom_delta: f32,
    focal_x: f32,
    focal_y: f32,
    image_aspect: f32,
    constraints: CropConstraints,
) -> CropRegion {
    if !zoom_delta.is_finite() || zoom_delta <= 0.0 {
        return clamp_crop_region(region, image_aspect, constraints);
    }
    let base = clamp_crop_region(region, image_aspect, constraints);
    let scale = 1.0 / zoom_delta;
    let fx = if focal_x.is_finite() {
        focal_x.clamp(0.0, 1.0)
    } else {
        0.5
    };
    let fy = if focal_y.is_finite() {
        focal_y.clamp(0.0, 1.0)
    } else {
        0.5
    };
    let (min_dim, max_dim) = effective_dim_bounds(constraints);
    let (min_w, min_h, max_w, max_h) = match normalized_aspect(constraints.aspect, image_aspect) {
        Some(na) => locked_dim_bounds(na, min_dim, max_dim),
        None => (min_dim, min_dim, max_dim, max_dim),
    };
    let min_scale = (min_w / base.width).max(min_h / base.height);
    let max_scale = (max_w / base.width).min(max_h / base.height).max(min_scale);
    let eff_scale = scale.clamp(min_scale, max_scale);
    let new_w = base.width * eff_scale;
    let new_h = base.height * eff_scale;
    let anchor_x = base.x + base.width * fx;
    let anchor_y = base.y + base.height * fy;
    clamp_crop_region(
        CropRegion {
            x: anchor_x - new_w * fx,
            y: anchor_y - new_h * fy,
            width: new_w,
            height: new_h,
        },
        image_aspect,
        constraints,
    )
}

/// Keyboard handler for [`crate::ImageCropper`]:
/// - `Arrow*`: nudge crop position (`±1%`, or `±5%` with `Shift`)
/// - `Alt + Arrow*`: resize from the bottom-right edge (`±2%`, or `±6%` with `Shift`)
/// - `+` / `=` / `-`: zoom in / out around crop center
/// - `0` / `Home`: reset to default centered crop for the active aspect ratio
///
/// Horizontal deltas are physical in every layout direction: the photographic stage is never
/// mirrored, so `ArrowLeft` always moves the crop box left on screen (also in RTL).
#[must_use]
pub fn apply_crop_key(
    region: CropRegion,
    key: &str,
    shift: bool,
    alt: bool,
    image_aspect: f32,
    constraints: CropConstraints,
) -> CropKeyOutcome {
    let move_step = if shift { 0.05 } else { 0.01 };
    let resize_step = if shift { 0.06 } else { 0.02 };

    let (next, handled) = match key {
        "ArrowLeft" => {
            let next = if alt {
                resize_crop_region(
                    region,
                    CropHandle::SouthEast,
                    -resize_step,
                    0.0,
                    image_aspect,
                    constraints,
                )
            } else {
                move_crop_region(region, -move_step, 0.0, image_aspect, constraints)
            };
            (next, true)
        }
        "ArrowRight" => {
            let next = if alt {
                resize_crop_region(
                    region,
                    CropHandle::SouthEast,
                    resize_step,
                    0.0,
                    image_aspect,
                    constraints,
                )
            } else {
                move_crop_region(region, move_step, 0.0, image_aspect, constraints)
            };
            (next, true)
        }
        "ArrowUp" => {
            let next = if alt {
                resize_crop_region(
                    region,
                    CropHandle::SouthEast,
                    0.0,
                    -resize_step,
                    image_aspect,
                    constraints,
                )
            } else {
                move_crop_region(region, 0.0, -move_step, image_aspect, constraints)
            };
            (next, true)
        }
        "ArrowDown" => {
            let next = if alt {
                resize_crop_region(
                    region,
                    CropHandle::SouthEast,
                    0.0,
                    resize_step,
                    image_aspect,
                    constraints,
                )
            } else {
                move_crop_region(region, 0.0, move_step, image_aspect, constraints)
            };
            (next, true)
        }
        "+" | "=" => (
            zoom_crop_region(region, 1.15, 0.5, 0.5, image_aspect, constraints),
            true,
        ),
        "-" | "_" => (
            zoom_crop_region(region, 1.0 / 1.15, 0.5, 0.5, image_aspect, constraints),
            true,
        ),
        "0" | "Home" => (default_crop_for_aspect(image_aspect, constraints), true),
        _ => (region, false),
    };
    let changed = handled
        && ((next.x - region.x).abs() > 1e-5
            || (next.y - region.y).abs() > 1e-5
            || (next.width - region.width).abs() > 1e-5
            || (next.height - region.height).abs() > 1e-5);
    CropKeyOutcome {
        region: next,
        handled,
        changed,
    }
}

/// Formats an accessible `aria-valuetext` description for the current crop region.
#[must_use]
pub fn format_crop_valuetext(region: CropRegion, aspect: CropAspect) -> String {
    let x = (region.x * 100.0).round() as u8;
    let y = (region.y * 100.0).round() as u8;
    let w = (region.width * 100.0).round() as u8;
    let h = (region.height * 100.0).round() as u8;
    match aspect {
        CropAspect::Freeform => format!("Crop region {w}% by {h}% at {x}%, {y}% (freeform)"),
        CropAspect::Circle => format!("Circular crop {w}% by {h}% at {x}%, {y}%"),
        CropAspect::Locked(r) => format!("Crop region {w}% by {h}% at {x}%, {y}% (aspect {r:.2})"),
    }
}

/// Converts an assistive-technology `setnumericvalue` percentage (`0..=100`) on `handle` into the
/// normalized `(dx, dy)` delta from `cur`.
#[must_use]
pub fn crop_handle_numeric_delta(cur: CropRegion, handle: CropHandle, pct: f64) -> (f32, f32) {
    let target = (pct as f32 / 100.0).clamp(0.0, 1.0);
    match handle {
        CropHandle::Move => (target - cur.x, 0.0),
        CropHandle::North => (0.0, cur.height - target),
        CropHandle::South => (0.0, target - cur.height),
        CropHandle::West | CropHandle::NorthWest | CropHandle::SouthWest => {
            (cur.width - target, 0.0)
        }
        CropHandle::East | CropHandle::NorthEast | CropHandle::SouthEast => {
            (target - cur.width, 0.0)
        }
    }
}
