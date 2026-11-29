//! Shared box-shadow geometry for the Skia renderer: CTM-aware physical blur sigma and CSS inset
//! `box-shadow` padding-box / cutout-hole resolution.

use nve_engine::LayoutRect;

/// Maximum physical-pixel Gaussian blur sigma used by the Skia shadow mask filters.
pub(crate) const MAX_BLUR_SIGMA: f32 = 512.0;
/// Crisp/blurred cutoff in physical device pixels (`phys_blur <= 0.5` renders crisp).
const BLUR_CRISP_THRESHOLD_PX: f32 = 0.5;
/// Minimum physical-pixel blur sigma once `phys_blur > BLUR_CRISP_THRESHOLD_PX`.
const MIN_BLUR_SIGMA_PX: f32 = 0.5;

/// Returns `(geom_scale, min_axis_scale)` of a 2D affine matrix `[a, b, c, d, ..]`, matching
/// Skia's `SkMatrix::mapRadius(1.0)` identically via `sx.sqrt() * sy.sqrt()` so huge scales never
/// overflow intermediate `sx * sy`.
#[inline]
pub(crate) fn linear_ctm_scales(m: &[f32; 6]) -> (f32, f32) {
    let sx = m[0].hypot(m[1]);
    let sy = m[2].hypot(m[3]);
    if !sx.is_finite() || !sy.is_finite() || sx <= 0.0 || sy <= 0.0 {
        return (0.0, 0.0);
    }
    (sx.sqrt() * sy.sqrt(), sx.min(sy))
}

/// Evaluates the unified physical-pixel blur sigma from `blur_radius` and `ctm_scale` in `f64`
/// so finite extreme blurs (e.g. `2e38 @ 2x`) clamp cleanly to `MAX_BLUR_SIGMA` instead of
/// overflowing to `+Inf`. Returns `None` when crisp (`phys_blur <= 0.5 px`) or degenerate.
#[inline]
pub(crate) fn physical_blur_sigma(blur_radius: f32, ctm_scale: f32) -> Option<f32> {
    if !blur_radius.is_finite() || !ctm_scale.is_finite() || ctm_scale <= 0.0 || blur_radius <= 0.0
    {
        return None;
    }
    let phys_blur = (blur_radius as f64) * (ctm_scale as f64);
    if phys_blur <= BLUR_CRISP_THRESHOLD_PX as f64 {
        return None;
    }
    Some((phys_blur * 0.5).clamp(MIN_BLUR_SIGMA_PX as f64, MAX_BLUR_SIGMA as f64) as f32)
}


/// Shared inset padding-box & cutout-hole geometry resolution for inset shadows.
pub(crate) enum InsetGeometry {
    /// Zero shadow visible (degenerate rect, infinite negative-spread hole, or full cover past blur).
    Empty,
    /// Cutout hole collapsed or shifted past the padding box + blur tail: solid-fill padding box.
    SolidFill {
        inner_rect: LayoutRect,
        inner_radius: f32,
    },
    /// Standard blurred or crisp inset ring inside `inner_rect` outside `hole_rect`.
    Ring {
        inner_rect: LayoutRect,
        inner_radius: f32,
        hole_rect: LayoutRect,
        base_hole_r: f32,
    },
}

/// Resolves CSS inset `box-shadow` padding-box and cutout-hole geometry in `rect`'s coordinate
/// space, with exact overflow, disjoint and cover rules.
#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_inset_geometry(
    rect: LayoutRect,
    radius: f32,
    border_width: f32,
    offset_x: f32,
    offset_y: f32,
    blur_radius: f32,
    spread_radius: f32,
    opacity: f32,
    blur_margin: f32,
) -> InsetGeometry {
    if !rect.x.is_finite()
        || !rect.y.is_finite()
        || !rect.width.is_finite()
        || !rect.height.is_finite()
        || !offset_x.is_finite()
        || !offset_y.is_finite()
        || !blur_radius.is_finite()
        || !spread_radius.is_finite()
        || !opacity.is_finite()
        || rect.width <= 0.0
        || rect.height <= 0.0
        || opacity <= 0.0
    {
        return InsetGeometry::Empty;
    }
    let bw = if border_width.is_finite() {
        border_width.max(0.0)
    } else {
        0.0
    };
    let inner_w = rect.width - 2.0 * bw;
    let inner_h = rect.height - 2.0 * bw;
    let inner_x = rect.x + bw;
    let inner_y = rect.y + bw;
    if !inner_w.is_finite()
        || !inner_h.is_finite()
        || !inner_x.is_finite()
        || !inner_y.is_finite()
        || inner_w <= 0.0
        || inner_h <= 0.0
    {
        return InsetGeometry::Empty;
    }
    let inner_rect = LayoutRect {
        x: inner_x,
        y: inner_y,
        width: inner_w,
        height: inner_h,
    };
    let safe_r = if radius.is_finite() {
        radius.max(0.0)
    } else {
        0.0
    };
    let inner_radius = (safe_r - bw)
        .max(0.0)
        .min(inner_w * 0.5)
        .min(inner_h * 0.5);

    let hole_w = inner_w - 2.0 * spread_radius;
    let hole_h = inner_h - 2.0 * spread_radius;
    // Huge negative spread expands the cutout hole itself to infinity -> casts zero shadow.
    if spread_radius < 0.0 && (!hole_w.is_finite() || !hole_h.is_finite()) {
        return InsetGeometry::Empty;
    }
    let hole_x = inner_x + offset_x + spread_radius;
    let hole_y = inner_y + offset_y + spread_radius;
    // When `hole_w`/`hole_h` are finite and positive while `hole_x`/`hole_y` overflowed to `±Inf`
    // (extreme `offset_x/y`), the finite hole was shifted infinitely far away from the padding
    // box, leaving the entire padding box outside the hole -> `SolidFill` (NOT `Empty`).
    if !hole_w.is_finite()
        || !hole_h.is_finite()
        || !hole_x.is_finite()
        || !hole_y.is_finite()
        || hole_w <= 0.0
        || hole_h <= 0.0
    {
        return InsetGeometry::SolidFill {
            inner_rect,
            inner_radius,
        };
    }

    let safe_margin = if blur_margin.is_finite() {
        blur_margin.max(0.0) as f64
    } else {
        0.0
    };
    let ix0 = inner_x as f64;
    let iy0 = inner_y as f64;
    let ix1 = ix0 + inner_w as f64;
    let iy1 = iy0 + inner_h as f64;
    let hx0 = hole_x as f64;
    let hy0 = hole_y as f64;
    let hx1 = hx0 + hole_w as f64;
    let hy1 = hy0 + hole_h as f64;

    if hx0 >= ix1 + safe_margin
        || hx1 <= ix0 - safe_margin
        || hy0 >= iy1 + safe_margin
        || hy1 <= iy0 - safe_margin
    {
        return InsetGeometry::SolidFill {
            inner_rect,
            inner_radius,
        };
    }

    let base_hole_r = if inner_radius > 0.01 {
        (inner_radius - spread_radius).max(0.0)
    } else {
        0.0
    };
    let clamped_hole_r = base_hole_r.min(hole_w * 0.5).min(hole_h * 0.5);
    let cover_margin = (ix0 - hx0)
        .min(iy0 - hy0)
        .min(hx1 - ix1)
        .min(hy1 - iy1);
    if cover_margin >= safe_margin
        && (clamped_hole_r as f64) <= (inner_radius as f64) + cover_margin + 1e-4
    {
        return InsetGeometry::Empty;
    }

    InsetGeometry::Ring {
        inner_rect,
        inner_radius,
        hole_rect: LayoutRect {
            x: hole_x,
            y: hole_y,
            width: hole_w,
            height: hole_h,
        },
        base_hole_r,
    }
}
