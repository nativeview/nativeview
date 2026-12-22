//! Skia-specific box-shadow cache keys and 9-slice tile planning over shared
//! [`nativeview_engine::shape::shadow`] geometry.

use nativeview_abi::num::canonical_f32;
pub(crate) use nativeview_engine::shape::{
    InsetGeometry, MAX_BLUR_SIGMA, OuterShadowGeometry, linear_ctm_scales, physical_blur_sigma,
    resolve_inset_geometry, resolve_outer_shadow_geometry,
};
use nativeview_tables::tables::CornerCurve;

/// Maximum canonical 9-slice shadow tile dimension in physical device pixels.
pub(crate) const MAX_SHADOW_TILE_SIDE: i32 = 512;

/// Canonical local-space cache key for a non-volatile even-odd inset `box-shadow` `SkPath`.
///
/// Keyed relative to `(inner_rect.x, inner_rect.y)` so identical-sized cards at different screen
/// positions reuse the same `Path` (and therefore the same Skia Ganesh GPU blur-mask cache entry).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct InsetShadowPathKey {
    pub(crate) outer_l: u32,
    pub(crate) outer_t: u32,
    pub(crate) outer_r: u32,
    pub(crate) outer_b: u32,
    pub(crate) hole_x: u32,
    pub(crate) hole_y: u32,
    pub(crate) hole_w: u32,
    pub(crate) hole_h: u32,
    pub(crate) hole_r: u32,
    pub(crate) corner_curve: CornerCurve,
}

impl InsetShadowPathKey {
    /// Builds a canonical key from local-space outer/hole geometry, returning `None` if any value
    /// is non-finite.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub(crate) fn new(
        outer_l: f32,
        outer_t: f32,
        outer_r: f32,
        outer_b: f32,
        hole_x: f32,
        hole_y: f32,
        hole_w: f32,
        hole_h: f32,
        hole_r: f32,
        corner_curve: CornerCurve,
    ) -> Option<Self> {
        if !outer_l.is_finite()
            || !outer_t.is_finite()
            || !outer_r.is_finite()
            || !outer_b.is_finite()
            || !hole_x.is_finite()
            || !hole_y.is_finite()
            || !hole_w.is_finite()
            || !hole_h.is_finite()
            || !hole_r.is_finite()
        {
            return None;
        }
        Some(Self {
            outer_l: canonical_f32(outer_l).to_bits(),
            outer_t: canonical_f32(outer_t).to_bits(),
            outer_r: canonical_f32(outer_r).to_bits(),
            outer_b: canonical_f32(outer_b).to_bits(),
            hole_x: canonical_f32(hole_x).to_bits(),
            hole_y: canonical_f32(hole_y).to_bits(),
            hole_w: canonical_f32(hole_w).to_bits(),
            hole_h: canonical_f32(hole_h).to_bits(),
            hole_r: canonical_f32(hole_r).to_bits(),
            corner_curve,
        })
    }
}

/// Quantized cache key for a minimal canonical 9-slice `Alpha8` outer drop-shadow mask.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct ShadowNineSliceKey {
    /// Physical Gaussian blur sigma quantized to `0.25` px steps (`round(sigma * 4)`).
    pub(crate) phys_sigma_q4: u32,
    /// Physical corner radius quantized to `0.25` px steps (`round(radius * 4)`).
    pub(crate) phys_radius_q4: u32,
}

/// Geometry plan for rendering an outer blurred rounded-rect shadow via a cached 9-slice tile.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ShadowNineSlicePlan {
    pub(crate) key: ShadowNineSliceKey,
    pub(crate) q_sigma: f32,
    pub(crate) q_radius: f32,
    /// Outer Gaussian blur margin in physical pixels (`ceil(3 * q_sigma) + 1`).
    pub(crate) pad: i32,
    /// Fixed corner-slice width in physical pixels (`2 * pad + ceil(q_radius)`).
    pub(crate) border: i32,
    /// Canonical square tile side in physical pixels (`2 * border + 1`).
    pub(crate) tile_side: i32,
    pub(crate) phys_w: f32,
    pub(crate) phys_h: f32,
    pub(crate) ctm_scale: f32,
}

/// Returns a 9-slice plan when an outer blurred rounded-rect shadow can be rendered from a
/// minimal canonical tile without overlapping opposite blur tails, or `None` to fall back to
/// direct `MaskFilter::blur`.
#[inline]
pub(crate) fn plan_shadow_nine_slice(
    ctm: &[f32; 6],
    has_perspective: bool,
    sw: f32,
    sh: f32,
    clamped_r: f32,
    blur_radius: f32,
) -> Option<ShadowNineSlicePlan> {
    if has_perspective {
        return None;
    }
    let (sx, ky, kx, sy) = (ctm[0], ctm[1], ctm[2], ctm[3]);
    if !sx.is_finite()
        || !sy.is_finite()
        || !kx.is_finite()
        || !ky.is_finite()
        || sx <= 0.0
        || sy <= 0.0
        || kx.abs() > 1e-5 * sx
        || ky.abs() > 1e-5 * sy
        || (sx - sy).abs() > 1e-5 * sx.max(sy)
    {
        return None;
    }
    let ctm_scale = sx;
    let phys_sigma = physical_blur_sigma(blur_radius, ctm_scale)?;
    let phys_radius = (clamped_r as f64) * (ctm_scale as f64);
    if !phys_radius.is_finite() || phys_radius < 0.0 {
        return None;
    }
    let max_q4 = (MAX_SHADOW_TILE_SIDE as f64) * 4.0;
    let sigma_q4_f = ((phys_sigma as f64) * 4.0).round().max(1.0);
    let radius_q4_f = (phys_radius * 4.0).round().max(0.0);
    if sigma_q4_f > max_q4 || radius_q4_f > max_q4 {
        return None;
    }
    let phys_sigma_q4 = sigma_q4_f as u32;
    let phys_radius_q4 = radius_q4_f as u32;
    let q_sigma = (phys_sigma_q4 as f32) * 0.25;
    let q_radius = (phys_radius_q4 as f32) * 0.25;

    let pad = (3.0 * q_sigma).ceil() as i32 + 1;
    let corner = q_radius.ceil() as i32;
    let border = 2i32.checked_mul(pad)?.checked_add(corner)?;
    let tile_side = 2i32.checked_mul(border)?.checked_add(1)?;
    if tile_side > MAX_SHADOW_TILE_SIDE {
        return None;
    }

    let phys_w = sw * ctm_scale;
    let phys_h = sh * ctm_scale;
    let min_rect_side = (tile_side - 2 * pad) as f32;
    let two_pad = (2 * pad) as f32;
    if !phys_w.is_finite()
        || !phys_h.is_finite()
        || phys_w < min_rect_side
        || phys_h < min_rect_side
        || !(phys_w + two_pad).is_finite()
        || !(phys_h + two_pad).is_finite()
    {
        return None;
    }

    Some(ShadowNineSlicePlan {
        key: ShadowNineSliceKey {
            phys_sigma_q4,
            phys_radius_q4,
        },
        q_sigma,
        q_radius,
        pad,
        border,
        tile_side,
        phys_w,
        phys_h,
        ctm_scale,
    })
}
