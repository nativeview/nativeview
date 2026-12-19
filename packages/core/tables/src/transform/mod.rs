//! Zero-serialization typed 2D/3D transform (`Transform2D` / `Transform3D`) and column-major
//! 4×4 projective matrix (`Mat4`) with pure-Rust matrix evaluation, projective unprojection for
//! hit-testing, exact backface visibility culling, and smooth interpolation support.
//!
//! 2D affine representation `[a, b, c, d, tx, ty]` follows CSS `matrix(a, b, c, d, tx, ty)`:
//! - `x' = a * x + c * y + tx`
//! - `y' = b * x + d * y + ty`
//!
//! Canonical 3D transform composition order around `(origin_x * width, origin_y * height)`:
//! `M = T(origin) * P_self * T(tx, ty, tz) * S(sx, sy, 1) * Rz(rotate_deg) * Rx(rotate_x) * Ry(rotate_y) * T(-origin)`
//! matching CSS `transform: [perspective(d)] translate3d(tx, ty, tz) scale(sx, sy) rotate(rz) rotateX(rx) rotateY(ry)`.
//! When a node sets `perspective > 0` with no own transform operations, it acts as a CSS
//! `perspective` stage whose child perspective matrix is centered at
//! `(perspective_origin_x * width, perspective_origin_y * height)`.

mod mat4;

use nativeview_store::Word;

pub use mat4::{Mat4, affine_concat, affine_inverse_map_point, affine_map_aabb, affine_map_point};

use crate::tables::{BackfaceVisibility, Transform, TransformRef, TransformStyle, TransformValue};

pub(super) const EPS: f32 = 1e-6;
pub(super) const DET_EPS: f32 = 1e-8;
pub(super) const W_EPS: f32 = 1e-6;

#[inline]
fn sanitize(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v } else { fallback }
}

/// Strictly typed 2D/3D transform (`translate` / `scale` / `rotate` / `rotate_x` / `rotate_y` /
/// `translate_z` / `perspective` / `origin` / `perspective_origin` / `transform_style` /
/// `backface_visibility`).
///
/// Alias for the `#[derive(NvTable)]`-generated [`TransformValue`] snapshot, carrying inherent
/// 2D affine and 3D projective math, sanitization, and matrix-conversion helpers.
pub type Transform2D = TransformValue;

/// Alias for [`TransformValue`] emphasizing 3D projective transform usage.
pub type Transform3D = TransformValue;

impl Transform2D {
    /// Identity transform centered at `(0.5, 0.5)`, `Flat`, `BackfaceVisibility::Visible`.
    pub const IDENTITY: Self = Self {
        translate_x: 0.0,
        translate_y: 0.0,
        scale_x: 1.0,
        scale_y: 1.0,
        rotate_deg: 0.0,
        origin_x: 0.5,
        origin_y: 0.5,
        rotate_x: 0.0,
        rotate_y: 0.0,
        translate_z: 0.0,
        perspective: 0.0,
        perspective_origin_x: 0.5,
        perspective_origin_y: 0.5,
        transform_style: TransformStyle::Flat,
        backface_visibility: BackfaceVisibility::Visible,
    };

    /// Reads a [`TransformValue`] from a borrowed [`TransformRef`] row.
    #[inline]
    pub fn from_ref(t: TransformRef<'_>) -> Self {
        Self {
            translate_x: t.translate_x(),
            translate_y: t.translate_y(),
            scale_x: t.scale_x(),
            scale_y: t.scale_y(),
            rotate_deg: t.rotate_deg(),
            origin_x: t.origin_x(),
            origin_y: t.origin_y(),
            rotate_x: t.rotate_x(),
            rotate_y: t.rotate_y(),
            translate_z: t.translate_z(),
            perspective: t.perspective(),
            perspective_origin_x: t.perspective_origin_x(),
            perspective_origin_y: t.perspective_origin_y(),
            transform_style: t.transform_style(),
            backface_visibility: t.backface_visibility(),
        }
    }

    /// Reads a [`TransformValue`] directly from a raw `nv.transform` word slice.
    #[inline]
    pub fn from_words(w: &[Word]) -> Self {
        Self {
            translate_x: Transform::TRANSLATE_X.get(w),
            translate_y: Transform::TRANSLATE_Y.get(w),
            scale_x: Transform::SCALE_X.get(w),
            scale_y: Transform::SCALE_Y.get(w),
            rotate_deg: Transform::ROTATE_DEG.get(w),
            origin_x: Transform::ORIGIN_X.get(w),
            origin_y: Transform::ORIGIN_Y.get(w),
            rotate_x: Transform::ROTATE_X.get(w),
            rotate_y: Transform::ROTATE_Y.get(w),
            translate_z: Transform::TRANSLATE_Z.get(w),
            perspective: Transform::PERSPECTIVE.get(w),
            perspective_origin_x: Transform::PERSPECTIVE_ORIGIN_X.get(w),
            perspective_origin_y: Transform::PERSPECTIVE_ORIGIN_Y.get(w),
            transform_style: Transform::TRANSFORM_STYLE.get(w),
            backface_visibility: Transform::BACKFACE_VISIBILITY.get(w),
        }
    }

    /// Creates a pure 2D translation transform `(x, y)`.
    #[inline]
    pub fn translate(x: f32, y: f32) -> Self {
        Self::IDENTITY.with_translate(x, y)
    }

    /// Creates a Z-axis translation transform `z` (positive = toward viewer).
    #[inline]
    pub fn translate_z(z: f32) -> Self {
        Self::IDENTITY.with_translate_z(z)
    }

    /// Creates a uniform 2D scale transform `(s, s)`.
    #[inline]
    pub fn scale(s: f32) -> Self {
        Self::IDENTITY.with_scale(s)
    }

    /// Creates a non-uniform 2D scale transform `(sx, sy)`.
    #[inline]
    pub fn scale_xy(sx: f32, sy: f32) -> Self {
        Self::IDENTITY.with_scale_xy(sx, sy)
    }

    /// Creates a clockwise Z-axis rotation transform by `deg` degrees.
    #[inline]
    pub fn rotate(deg: f32) -> Self {
        Self::IDENTITY.with_rotate(deg)
    }

    /// Creates an X-axis rotation transform by `deg` degrees.
    #[inline]
    pub fn rotate_x(deg: f32) -> Self {
        Self::IDENTITY.with_rotate_x(deg)
    }

    /// Creates a Y-axis rotation transform by `deg` degrees.
    #[inline]
    pub fn rotate_y(deg: f32) -> Self {
        Self::IDENTITY.with_rotate_y(deg)
    }

    /// Creates a perspective transform with distance `d` in logical pixels (`<= 0` = none).
    #[inline]
    pub fn perspective(d: f32) -> Self {
        Self::IDENTITY.with_perspective(d)
    }

    /// Replaces the 2D translation components `(x, y)` (sanitizing non-finite inputs to `0.0`).
    #[inline]
    pub fn with_translate(mut self, x: f32, y: f32) -> Self {
        self.translate_x = sanitize(x, 0.0);
        self.translate_y = sanitize(y, 0.0);
        self
    }

    /// Replaces the Z-axis translation `z` in logical pixels.
    #[inline]
    pub fn with_translate_z(mut self, z: f32) -> Self {
        self.translate_z = sanitize(z, 0.0);
        self
    }

    /// Replaces both scale factors uniformly with `s` (sanitizing non-finite inputs to `1.0`).
    #[inline]
    pub fn with_scale(mut self, s: f32) -> Self {
        let v = sanitize(s, 1.0);
        self.scale_x = v;
        self.scale_y = v;
        self
    }

    /// Replaces the independent horizontal/vertical scale factors `(sx, sy)`.
    #[inline]
    pub fn with_scale_xy(mut self, sx: f32, sy: f32) -> Self {
        self.scale_x = sanitize(sx, 1.0);
        self.scale_y = sanitize(sy, 1.0);
        self
    }

    /// Replaces the clockwise Z-axis rotation angle in degrees.
    #[inline]
    pub fn with_rotate(mut self, deg: f32) -> Self {
        self.rotate_deg = sanitize(deg, 0.0);
        self
    }

    /// Replaces the X-axis rotation angle in degrees.
    #[inline]
    pub fn with_rotate_x(mut self, deg: f32) -> Self {
        self.rotate_x = sanitize(deg, 0.0);
        self
    }

    /// Replaces the Y-axis rotation angle in degrees.
    #[inline]
    pub fn with_rotate_y(mut self, deg: f32) -> Self {
        self.rotate_y = sanitize(deg, 0.0);
        self
    }

    /// Replaces the perspective distance in logical pixels (`<= 0` or non-finite disables perspective).
    #[inline]
    pub fn with_perspective(mut self, d: f32) -> Self {
        let v = sanitize(d, 0.0);
        self.perspective = if v > 0.0 { v } else { 0.0 };
        self
    }

    /// Replaces the normalized transform origin `(ox, oy)`, clamped to `0.0..=1.0`.
    #[inline]
    pub fn with_origin(mut self, ox: f32, oy: f32) -> Self {
        self.origin_x = sanitize(ox, 0.5).clamp(0.0, 1.0);
        self.origin_y = sanitize(oy, 0.5).clamp(0.0, 1.0);
        self
    }

    /// Replaces the normalized perspective origin `(ox, oy)`, clamped to `0.0..=1.0`.
    #[inline]
    pub fn with_perspective_origin(mut self, ox: f32, oy: f32) -> Self {
        self.perspective_origin_x = sanitize(ox, 0.5).clamp(0.0, 1.0);
        self.perspective_origin_y = sanitize(oy, 0.5).clamp(0.0, 1.0);
        self
    }

    /// Replaces `transform_style` (`Flat` or `Preserve3d`).
    #[inline]
    pub fn with_transform_style(mut self, style: TransformStyle) -> Self {
        self.transform_style = style;
        self
    }

    /// Enables `transform-style: preserve-3d`.
    #[inline]
    pub fn preserve_3d(mut self) -> Self {
        self.transform_style = TransformStyle::Preserve3d;
        self
    }

    /// Sets `transform-style: flat`.
    #[inline]
    pub fn flat_3d(mut self) -> Self {
        self.transform_style = TransformStyle::Flat;
        self
    }

    /// Replaces `backface_visibility` (`Visible` or `Hidden`).
    #[inline]
    pub fn with_backface_visibility(mut self, vis: BackfaceVisibility) -> Self {
        self.backface_visibility = vis;
        self
    }

    /// Sets `backface-visibility: hidden`.
    #[inline]
    pub fn backface_hidden(mut self) -> Self {
        self.backface_visibility = BackfaceVisibility::Hidden;
        self
    }

    /// Sets `backface-visibility: visible`.
    #[inline]
    pub fn backface_visible(mut self) -> Self {
        self.backface_visibility = BackfaceVisibility::Visible;
        self
    }

    /// 11-bit mask of transform channels that deviate from identity beyond `EPS`:
    /// - bit 0..4: `translate_x`, `translate_y`, `scale_x`, `scale_y`, `rotate_deg`
    /// - bit 5..8: `rotate_x`, `rotate_y`, `translate_z`, `perspective` (`> EPS`)
    /// - bit 9: `transform_style == Preserve3d`
    /// - bit 10: `backface_visibility == Hidden`
    ///
    /// Equal to `0` iff [`Self::is_identity`] is `true`.
    #[inline]
    pub fn non_identity_channel_mask(&self) -> u16 {
        let mut mask = 0u16;
        if sanitize(self.translate_x, 0.0).abs() > EPS {
            mask |= 1 << 0;
        }
        if sanitize(self.translate_y, 0.0).abs() > EPS {
            mask |= 1 << 1;
        }
        if (sanitize(self.scale_x, 1.0) - 1.0).abs() > EPS {
            mask |= 1 << 2;
        }
        if (sanitize(self.scale_y, 1.0) - 1.0).abs() > EPS {
            mask |= 1 << 3;
        }
        if sanitize(self.rotate_deg, 0.0).abs() > EPS {
            mask |= 1 << 4;
        }
        if sanitize(self.rotate_x, 0.0).abs() > EPS {
            mask |= 1 << 5;
        }
        if sanitize(self.rotate_y, 0.0).abs() > EPS {
            mask |= 1 << 6;
        }
        if sanitize(self.translate_z, 0.0).abs() > EPS {
            mask |= 1 << 7;
        }
        if self.has_perspective() {
            mask |= 1 << 8;
        }
        if self.transform_style == TransformStyle::Preserve3d {
            mask |= 1 << 9;
        }
        if self.backface_visibility == BackfaceVisibility::Hidden {
            mask |= 1 << 10;
        }
        mask
    }

    /// Returns `true` when any 2D or 3D geometric transform op (`translate`, `scale`, `rotate`,
    /// `rotate_x`, `rotate_y`, `translate_z`) deviates from identity.
    #[inline]
    pub fn has_transform_ops(&self) -> bool {
        (self.non_identity_channel_mask() & 0x00FF) != 0
    }

    /// Returns `true` when `perspective` is finite and strictly positive (`> EPS`).
    #[inline]
    pub fn has_perspective(&self) -> bool {
        self.perspective.is_finite() && self.perspective > EPS
    }

    /// Returns `true` when any 3D field (`rotate_x`, `rotate_y`, `translate_z`, `perspective`,
    /// `Preserve3d`, or `BackfaceVisibility::Hidden`) is active.
    #[inline]
    pub fn has_3d(&self) -> bool {
        (self.non_identity_channel_mask() & 0x07E0) != 0
    }

    /// Returns `true` when this transform establishes a CSS containing block for `position: fixed`
    /// descendants (non-identity transform ops or active `perspective`).
    #[inline]
    pub fn establishes_containing_block(&self) -> bool {
        (self.non_identity_channel_mask() & 0x01FF) != 0
    }

    /// Returns `true` when this transform row is a complete no-op (`Flat`, `Visible`, no ops, no
    /// perspective).
    #[inline]
    pub fn is_identity(&self) -> bool {
        self.non_identity_channel_mask() == 0
    }

    /// Returns `true` when `origin_x` or `origin_y` differs from the CSS default `50% 50%`.
    #[inline]
    pub fn has_custom_origin(&self) -> bool {
        (sanitize(self.origin_x, 0.5) - 0.5).abs() > 1e-5
            || (sanitize(self.origin_y, 0.5) - 0.5).abs() > 1e-5
    }

    /// Returns `true` when `perspective_origin_x` or `perspective_origin_y` differs from `50% 50%`.
    #[inline]
    pub fn has_custom_perspective_origin(&self) -> bool {
        (sanitize(self.perspective_origin_x, 0.5) - 0.5).abs() > 1e-5
            || (sanitize(self.perspective_origin_y, 0.5) - 0.5).abs() > 1e-5
    }

    /// Computes the 2D affine matrix `[a, b, c, d, tx, ty]` in element-local coordinates
    /// `(0..width, 0..height)`.
    #[inline]
    pub fn to_matrix_2d(&self, width: f32, height: f32) -> [f32; 6] {
        self.to_surface_matrix_2d(0.0, 0.0, width, height)
    }

    /// Computes the 2D affine matrix `[a, b, c, d, tx, ty]` in surface/viewport coordinates
    /// for a box whose top-left corner is `(rect_x, rect_y)` with size `(width, height)`.
    pub fn to_surface_matrix_2d(
        &self,
        rect_x: f32,
        rect_y: f32,
        width: f32,
        height: f32,
    ) -> [f32; 6] {
        let tx = sanitize(self.translate_x, 0.0);
        let ty = sanitize(self.translate_y, 0.0);
        let sx = sanitize(self.scale_x, 1.0);
        let sy = sanitize(self.scale_y, 1.0);
        let deg = sanitize(self.rotate_deg, 0.0);
        let ox = sanitize(self.origin_x, 0.5).clamp(0.0, 1.0);
        let oy = sanitize(self.origin_y, 0.5).clamp(0.0, 1.0);
        let w = sanitize(width, 0.0).max(0.0);
        let h = sanitize(height, 0.0).max(0.0);
        let rx = sanitize(rect_x, 0.0);
        let ry = sanitize(rect_y, 0.0);

        let (sin_r, cos_r) = if deg.abs() <= EPS {
            (0.0_f32, 1.0_f32)
        } else {
            deg.to_radians().sin_cos()
        };

        let a = sx * cos_r;
        let b = sy * sin_r;
        let c = -sx * sin_r;
        let d = sy * cos_r;

        let ox_px = rx + ox * w;
        let oy_px = ry + oy * h;
        let e = ox_px + tx - (a * ox_px + c * oy_px);
        let f = oy_px + ty - (b * ox_px + d * oy_px);
        [a, b, c, d, e, f]
    }

    /// Computes the 4×4 projective matrix in element-local coordinates `(0..width, 0..height)`.
    #[inline]
    pub fn to_matrix_3d(&self, width: f32, height: f32) -> Mat4 {
        self.to_surface_matrix_3d(0.0, 0.0, width, height)
    }

    /// Computes this node's own 4×4 projective matrix in surface coordinates for `(rect_x, rect_y,
    /// width, height)`. When `has_transform_ops()` is false (even if `perspective > 0`, i.e., a
    /// perspective stage for children), returns [`Mat4::IDENTITY`] — call
    /// [`Self::to_child_perspective_matrix`] for the child perspective matrix.
    pub fn to_surface_matrix_3d(
        &self,
        rect_x: f32,
        rect_y: f32,
        width: f32,
        height: f32,
    ) -> Mat4 {
        if !self.has_transform_ops() {
            return Mat4::IDENTITY;
        }
        if !self.has_3d() {
            return Mat4::from_affine_2d(&self.to_surface_matrix_2d(rect_x, rect_y, width, height));
        }
        let tx = sanitize(self.translate_x, 0.0);
        let ty = sanitize(self.translate_y, 0.0);
        let tz = sanitize(self.translate_z, 0.0);
        let sx = sanitize(self.scale_x, 1.0);
        let sy = sanitize(self.scale_y, 1.0);
        let rz = sanitize(self.rotate_deg, 0.0);
        let rx_deg = sanitize(self.rotate_x, 0.0);
        let ry_deg = sanitize(self.rotate_y, 0.0);
        let ox = sanitize(self.origin_x, 0.5).clamp(0.0, 1.0);
        let oy = sanitize(self.origin_y, 0.5).clamp(0.0, 1.0);
        let w = sanitize(width, 0.0).max(0.0);
        let h = sanitize(height, 0.0).max(0.0);
        let rx = sanitize(rect_x, 0.0);
        let ry = sanitize(rect_y, 0.0);
        let ox_px = rx + ox * w;
        let oy_px = ry + oy * h;

        let mut m = Mat4::translation(ox_px, oy_px, 0.0);
        if self.has_perspective() {
            m = m.mul(&Mat4::perspective(self.perspective));
        }
        if tx.abs() > EPS || ty.abs() > EPS || tz.abs() > EPS {
            m = m.mul(&Mat4::translation(tx, ty, tz));
        }
        if (sx - 1.0).abs() > EPS || (sy - 1.0).abs() > EPS {
            m = m.mul(&Mat4::scale(sx, sy, 1.0));
        }
        if rz.abs() > EPS {
            m = m.mul(&Mat4::rotate_z(rz));
        }
        if rx_deg.abs() > EPS {
            m = m.mul(&Mat4::rotate_x(rx_deg));
        }
        if ry_deg.abs() > EPS {
            m = m.mul(&Mat4::rotate_y(ry_deg));
        }
        m.mul(&Mat4::translation(-ox_px, -oy_px, 0.0))
    }

    /// Returns the child-only perspective matrix when this node acts as a CSS `perspective` stage
    /// (`has_perspective() && !has_transform_ops()`), centered at `(perspective_origin_x,
    /// perspective_origin_y)` in surface coordinates.
    #[inline]
    pub fn to_child_perspective_matrix(
        &self,
        rect_x: f32,
        rect_y: f32,
        width: f32,
        height: f32,
    ) -> Option<Mat4> {
        if !self.has_perspective() || self.has_transform_ops() {
            return None;
        }
        let pox = sanitize(self.perspective_origin_x, 0.5).clamp(0.0, 1.0);
        let poy = sanitize(self.perspective_origin_y, 0.5).clamp(0.0, 1.0);
        let w = sanitize(width, 0.0).max(0.0);
        let h = sanitize(height, 0.0).max(0.0);
        let cx = sanitize(rect_x, 0.0) + pox * w;
        let cy = sanitize(rect_y, 0.0) + poy * h;
        Some(Mat4::perspective_about(self.perspective, cx, cy))
    }

    /// Maps a point `(x, y)` in element-local coordinates `(0..width, 0..height)` forward (2D).
    #[inline]
    pub fn map_point(&self, x: f32, y: f32, width: f32, height: f32) -> (f32, f32) {
        let m = self.to_matrix_2d(width, height);
        affine_map_point(&m, x, y)
    }

    /// Maps a transformed point `(x, y)` back into element-local coordinates `(0..width, 0..height)`.
    /// Returns `None` if the transform matrix is singular (e.g. `scale_x == 0` or `scale_y == 0`).
    #[inline]
    pub fn inverse_map_point(
        &self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) -> Option<(f32, f32)> {
        if self.has_3d() {
            return self.to_matrix_3d(width, height).unproject_point_2d(x, y);
        }
        let m = self.to_matrix_2d(width, height);
        affine_inverse_map_point(&m, x, y)
    }

    /// Maps a surface-space point `(px, py)` forward through this box's surface transform (2D).
    #[inline]
    pub fn map_surface_point(
        &self,
        px: f32,
        py: f32,
        rect_x: f32,
        rect_y: f32,
        width: f32,
        height: f32,
    ) -> (f32, f32) {
        let m = self.to_surface_matrix_2d(rect_x, rect_y, width, height);
        affine_map_point(&m, px, py)
    }

    /// Maps a surface-space pointer coordinate `(px, py)` back into untransformed surface space
    /// for hit-testing against the element's layout rect `(rect_x, rect_y, width, height)`.
    /// Supports both 2D affine and 3D projective transforms.
    #[inline]
    pub fn inverse_map_surface_point(
        &self,
        px: f32,
        py: f32,
        rect_x: f32,
        rect_y: f32,
        width: f32,
        height: f32,
    ) -> Option<(f32, f32)> {
        if self.has_3d() {
            return self
                .to_surface_matrix_3d(rect_x, rect_y, width, height)
                .unproject_point_2d(px, py);
        }
        let m = self.to_surface_matrix_2d(rect_x, rect_y, width, height);
        affine_inverse_map_point(&m, px, py)
    }
}

/// Writes every field of [`Transform2D`] into a [`nativeview_store::RowPatch`].
#[inline]
pub(crate) fn write_transform_to_patch(patch: &mut nativeview_store::RowPatch, tf: Transform2D) {
    patch
        .set(Transform::TRANSLATE_X, tf.translate_x)
        .set(Transform::TRANSLATE_Y, tf.translate_y)
        .set(Transform::SCALE_X, tf.scale_x)
        .set(Transform::SCALE_Y, tf.scale_y)
        .set(Transform::ROTATE_DEG, tf.rotate_deg)
        .set(Transform::ORIGIN_X, tf.origin_x)
        .set(Transform::ORIGIN_Y, tf.origin_y)
        .set(Transform::ROTATE_X, tf.rotate_x)
        .set(Transform::ROTATE_Y, tf.rotate_y)
        .set(Transform::TRANSLATE_Z, tf.translate_z)
        .set(Transform::PERSPECTIVE, tf.perspective)
        .set(Transform::PERSPECTIVE_ORIGIN_X, tf.perspective_origin_x)
        .set(Transform::PERSPECTIVE_ORIGIN_Y, tf.perspective_origin_y)
        .set(Transform::TRANSFORM_STYLE, tf.transform_style)
        .set(Transform::BACKFACE_VISIBILITY, tf.backface_visibility);
}
