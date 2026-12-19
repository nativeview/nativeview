//! Coordinate-space and distortion-correction math for [`super::ProjectionEngine`]: mapping a
//! viewport-space flight rectangle into a node's local layout space through its ancestors' live
//! affine matrix, composing the resulting FLIP with the node's own transform, `ClipMorph` cover
//! fitting, and corner-radius compensation. Matrices are `[a, b, c, d, tx, ty]`
//! (`nativeview_tables::transform`).

use nativeview_engine::LayoutRect;
use nativeview_physics::{compensated_border_radius, FlipTransform, HeroRect};
use nativeview_tables::transform::{affine_concat, affine_inverse_map_point, affine_map_point, Transform2D};

/// Identity affine matrix.
pub(crate) const IDENTITY: [f32; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
const MIN_SCALE: f32 = 1e-3;

/// Translation matrix by `(dx, dy)`.
#[inline]
pub(crate) const fn translation(dx: f32, dy: f32) -> [f32; 6] {
    [1.0, 0.0, 0.0, 1.0, dx, dy]
}

/// `outer ∘ inner`.
#[inline]
pub(crate) fn then(inner: &[f32; 6], outer: &[f32; 6]) -> [f32; 6] {
    affine_concat(outer, inner)
}

/// Length of the matrix's mapped unit x and y axes (its per-axis scale, rotation removed).
#[inline]
pub(crate) fn axis_scale(m: &[f32; 6]) -> (f32, f32) {
    (m[0].hypot(m[1]).max(MIN_SCALE), m[2].hypot(m[3]).max(MIN_SCALE))
}

/// Matrix of `tf` applied to the box `rect` (its origin resolved against `rect`).
#[inline]
pub(crate) fn matrix_of(tf: &Transform2D, rect: LayoutRect) -> [f32; 6] {
    tf.to_surface_matrix_2d(rect.x, rect.y, rect.width, rect.height)
}

/// `rect` mapped by `m`: its center maps exactly and its size scales by [`axis_scale`] (exact for
/// translate + scale chains; a rotated chain yields the unrotated extent).
pub(crate) fn map_rect(m: &[f32; 6], rect: HeroRect) -> HeroRect {
    let (cx, cy) = affine_map_point(m, rect.x + rect.width * 0.5, rect.y + rect.height * 0.5);
    let (sx, sy) = axis_scale(m);
    let (w, h) = (rect.width * sx, rect.height * sy);
    HeroRect::new(cx - w * 0.5, cy - h * 0.5, w, h, rect.border_radius * sx.min(sy))
}

/// Inverse of [`map_rect`]; `None` for a singular matrix.
pub(crate) fn unmap_rect(m: &[f32; 6], rect: HeroRect) -> Option<HeroRect> {
    let (cx, cy) = affine_inverse_map_point(m, rect.x + rect.width * 0.5, rect.y + rect.height * 0.5)?;
    let (sx, sy) = axis_scale(m);
    let (w, h) = (rect.width / sx, rect.height / sy);
    Some(HeroRect::new(cx - w * 0.5, cy - h * 0.5, w, h, rect.border_radius / sx.min(sy)))
}

/// `rect` as a [`HeroRect`] with `radius`.
#[inline]
pub(crate) const fn hero(rect: LayoutRect, radius: f32) -> HeroRect {
    HeroRect::new(rect.x, rect.y, rect.width, rect.height, radius)
}

/// Center-origin FLIP `(translate, scale)` placing a node laid out at `layout` onto `local`
/// (both in the node's own layout space).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct LocalFlip {
    pub translate: (f32, f32),
    pub scale: (f32, f32),
}

impl LocalFlip {
    pub(crate) const IDENTITY: Self = Self { translate: (0.0, 0.0), scale: (1.0, 1.0) };

    /// FLIP mapping `layout` onto `local` (non-uniform scale).
    #[inline]
    pub(crate) fn between(local: HeroRect, layout: LayoutRect) -> Self {
        let f = FlipTransform::from_rects(local, hero(layout, 0.0), 1.0);
        Self { translate: (f.translate_x, f.translate_y), scale: (f.scale_x, f.scale_y) }
    }

    /// Position-only FLIP: moves `layout`'s center onto `local`'s center at the laid-out size.
    #[inline]
    pub(crate) fn position_only(local: HeroRect, layout: LayoutRect) -> Self {
        let f = Self::between(local, layout);
        Self { translate: f.translate, scale: (1.0, 1.0) }
    }

    /// Pure scale (center origin), e.g. a `PreserveAspect` counter-scale.
    #[inline]
    pub(crate) const fn scale(sx: f32, sy: f32) -> Self {
        Self { translate: (0.0, 0.0), scale: (sx, sy) }
    }

    /// `true` when this FLIP moves nothing.
    #[inline]
    pub(crate) fn is_identity(&self) -> bool {
        self.translate.0.abs() <= 1e-4
            && self.translate.1.abs() <= 1e-4
            && (self.scale.0 - 1.0).abs() <= 1e-5
            && (self.scale.1 - 1.0).abs() <= 1e-5
    }

    /// `self ∘ base` as one center-origin [`Transform2D`] of a `width × height` box: `base` (any
    /// origin, rotation kept) applied first, then this FLIP around the box center.
    pub(crate) fn compose(&self, base: &Transform2D, width: f32, height: f32) -> Transform2D {
        let m = base.to_matrix_2d(width, height);
        let (cx, cy) = (width * 0.5, height * 0.5);
        // `base` as a center-origin translation: t + (o - c) - S R (o - c).
        let (ox, oy) = (base.origin_x.clamp(0.0, 1.0) * width, base.origin_y.clamp(0.0, 1.0) * height);
        let (vx, vy) = (ox - cx, oy - cy);
        let tcx = base.translate_x + vx - (m[0] * vx + m[2] * vy);
        let tcy = base.translate_y + vy - (m[1] * vx + m[3] * vy);
        let (gx, gy) = self.scale;
        Transform2D {
            translate_x: self.translate.0 + gx * tcx,
            translate_y: self.translate.1 + gy * tcy,
            scale_x: gx * base.scale_x,
            scale_y: gy * base.scale_y,
            rotate_deg: base.rotate_deg,
            origin_x: 0.5,
            origin_y: 0.5,
            ..*base
        }
    }
}

/// `ClipMorph` fit of `local` (the flying rectangle in the node's layout space) over `layout`:
/// a uniform cover scale and the clip rect in the node's own border-box space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ClipFit {
    pub flip: LocalFlip,
    pub clip: LayoutRect,
    /// Uniform scale applied to the node (divides the visual clip radius).
    pub scale: f32,
}

pub(crate) fn clip_morph(local: HeroRect, layout: LayoutRect) -> ClipFit {
    let (w, h) = (layout.width.max(MIN_SCALE), layout.height.max(MIN_SCALE));
    let s = (local.width / w).max(local.height / h).max(MIN_SCALE);
    let (cw, ch) = ((local.width / s).min(w), (local.height / s).min(h));
    let translate = (
        local.x + local.width * 0.5 - (layout.x + layout.width * 0.5),
        local.y + local.height * 0.5 - (layout.y + layout.height * 0.5),
    );
    ClipFit {
        flip: LocalFlip { translate, scale: (s, s) },
        clip: LayoutRect { x: (w - cw) * 0.5, y: (h - ch) * 0.5, width: cw, height: ch },
        scale: s,
    }
}

/// Uniform corner radius to publish so that a node drawn with `total_scale` shows corners of at
/// least `visual_radius` on its shorter-scaled axis (`r / min(sx, sy)`).
#[inline]
pub(crate) fn compensated_radius(visual_radius: f32, total_scale: (f32, f32)) -> f32 {
    let (rx, ry) = compensated_border_radius(visual_radius, total_scale.0, total_scale.1);
    rx.max(ry)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> LayoutRect {
        LayoutRect { x, y, width: w, height: h }
    }

    #[test]
    fn map_and_unmap_round_trip_through_scale_and_translation() {
        let m = then(&matrix_of(&Transform2D::scale_xy(2.0, 0.5), rect(0.0, 0.0, 100.0, 100.0)), &translation(10.0, -4.0));
        let r = HeroRect::new(20.0, 30.0, 40.0, 10.0, 4.0);
        let back = unmap_rect(&m, map_rect(&m, r)).expect("invertible");
        for (a, b) in [(back.x, r.x), (back.y, r.y), (back.width, r.width), (back.height, r.height)] {
            assert!((a - b).abs() < 1e-4, "{back:?} vs {r:?}");
        }
    }

    #[test]
    fn compose_applies_base_first_then_the_flip_around_the_center() {
        let base = Transform2D::translate(5.0, 0.0).with_scale(1.5).with_origin(0.0, 0.0);
        let flip = LocalFlip { translate: (10.0, 20.0), scale: (2.0, 0.5) };
        let out = flip.compose(&base, 40.0, 20.0);
        let b = rect(100.0, 50.0, 40.0, 20.0);
        let want = then(&matrix_of(&base, b), &{
            let c = (b.x + 20.0, b.y + 10.0);
            [2.0, 0.0, 0.0, 0.5, c.0 + 10.0 - 2.0 * c.0, c.1 + 20.0 - 0.5 * c.1]
        });
        let got = matrix_of(&out, b);
        for i in 0..6 {
            assert!((got[i] - want[i]).abs() < 1e-3, "{got:?} vs {want:?}");
        }
    }

    #[test]
    fn clip_morph_covers_without_stretching() {
        let fit = clip_morph(HeroRect::new(0.0, 0.0, 80.0, 80.0, 0.0), rect(0.0, 0.0, 360.0, 200.0));
        assert_eq!(fit.flip.scale.0, fit.flip.scale.1, "uniform scale");
        assert!((fit.scale * fit.clip.width - 80.0).abs() < 1e-3);
        assert!((fit.scale * fit.clip.height - 80.0).abs() < 1e-3);
        assert!((fit.clip.x * 2.0 + fit.clip.width - 360.0).abs() < 1e-3, "centered");
    }
}
