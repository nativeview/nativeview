//! Choosing the photo dimensions a format captures at.

use std::cmp::Ordering;

use crate::spec::{CameraConstraint, CameraConstraintKind, CameraDimensions, CameraFormatInfo};

use super::compare_res;

#[inline]
pub(super) fn best_photo_dim_for_target(fmt: &CameraFormatInfo, tw: u32, th: u32) -> (u32, u32) {
    let mut best = (fmt.photo_width, fmt.photo_height);
    for dim in &fmt.supported_photo_dimensions {
        if dim.width == 0 || dim.height == 0 {
            continue;
        }
        if compare_res(dim.width, dim.height, best.0, best.1, tw, th) == Ordering::Greater {
            best = (dim.width, dim.height);
        }
    }
    best
}

#[inline]
pub(super) fn has_exact_photo_dim(fmt: &CameraFormatInfo, tw: u32, th: u32) -> bool {
    (fmt.photo_width == tw && fmt.photo_height == th)
        || fmt
            .supported_photo_dimensions
            .iter()
            .any(|d| d.width == tw && d.height == th)
}

#[inline]
fn dim_key(d: CameraDimensions) -> (u64, u32, u32) {
    (u64::from(d.width) * u64::from(d.height), d.width, d.height)
}

#[inline]
fn fallback_photo_dim(format: &CameraFormatInfo) -> Option<CameraDimensions> {
    if format.photo_width > 0 && format.photo_height > 0 {
        Some(CameraDimensions { width: format.photo_width, height: format.photo_height })
    } else if format.video_width > 0 && format.video_height > 0 {
        Some(CameraDimensions { width: format.video_width, height: format.video_height })
    } else {
        None
    }
}

/// The photo size a session with `format` captures: the supported size closest to
/// `requested` ([`CameraSessionConfig::max_photo_dimensions`](crate::CameraSessionConfig::max_photo_dimensions))
/// without exceeding it, else the one closest to the first `PhotoResolution` constraint,
/// else the format's largest. `None` when the format lists no valid photo size.
#[must_use]
pub fn resolve_max_photo_dimensions(
    format: &CameraFormatInfo,
    requested: Option<CameraDimensions>,
    constraints: &[CameraConstraint],
) -> Option<CameraDimensions> {
    let valid_dims = || {
        format
            .supported_photo_dimensions
            .iter()
            .copied()
            .filter(|d| d.width > 0 && d.height > 0)
    };
    if let Some(req) = requested {
        if req.width == 0 || req.height == 0 {
            return None;
        }
        let best_fit = valid_dims()
            .filter(|d| d.width <= req.width && d.height <= req.height)
            .max_by_key(|&d| dim_key(d));
        return best_fit
            .or_else(|| valid_dims().min_by_key(|&d| dim_key(d)))
            .or_else(|| fallback_photo_dim(format));
    }
    if let Some(c) = constraints.iter().find(|c| {
        c.kind == CameraConstraintKind::PhotoResolution && c.target_width > 0 && c.target_height > 0
    }) && let Some(best) = valid_dims().max_by(|a, b| {
        compare_res(a.width, a.height, b.width, b.height, c.target_width, c.target_height)
    }) {
        return Some(best);
    }
    valid_dims()
        .max_by_key(|&d| dim_key(d))
        .or_else(|| fallback_photo_dim(format))
}
