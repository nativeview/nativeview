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

use nativeview_store::Word;

use crate::tables::{BackfaceVisibility, Transform, TransformRef, TransformStyle, TransformValue};

const EPS: f32 = 1e-6;
const DET_EPS: f32 = 1e-8;
const W_EPS: f32 = 1e-6;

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

/// Column-major 4×4 projective matrix (`m[col * 4 + row]`), matching CSS Transforms Level 2,
/// OpenGL, Skia `M44` (column-major), CoreAnimation `CATransform3D`, and Flutter `Matrix4`.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mat4(pub [f32; 16]);

impl Default for Mat4 {
    #[inline]
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Mat4 {
    /// 4×4 identity matrix.
    pub const IDENTITY: Self = Self([
        1.0, 0.0, 0.0, 0.0, // col 0
        0.0, 1.0, 0.0, 0.0, // col 1
        0.0, 0.0, 1.0, 0.0, // col 2
        0.0, 0.0, 0.0, 1.0, // col 3
    ]);

    /// Lifts a 2D affine matrix `[a, b, c, d, tx, ty]` into a 4×4 column-major matrix.
    #[inline]
    pub const fn from_affine_2d(m: &[f32; 6]) -> Self {
        Self([
            m[0], m[1], 0.0, 0.0, //
            m[2], m[3], 0.0, 0.0, //
            0.0, 0.0, 1.0, 0.0, //
            m[4], m[5], 0.0, 1.0, //
        ])
    }

    /// 3D translation matrix `(tx, ty, tz)`.
    #[inline]
    pub const fn translation(tx: f32, ty: f32, tz: f32) -> Self {
        Self([
            1.0, 0.0, 0.0, 0.0, //
            0.0, 1.0, 0.0, 0.0, //
            0.0, 0.0, 1.0, 0.0, //
            tx, ty, tz, 1.0, //
        ])
    }

    /// 3D scale matrix `(sx, sy, sz)`.
    #[inline]
    pub const fn scale(sx: f32, sy: f32, sz: f32) -> Self {
        Self([
            sx, 0.0, 0.0, 0.0, //
            0.0, sy, 0.0, 0.0, //
            0.0, 0.0, sz, 0.0, //
            0.0, 0.0, 0.0, 1.0, //
        ])
    }

    /// Rotation around the X axis by `deg` degrees (CSS `rotateX(deg)`).
    #[inline]
    pub fn rotate_x(deg: f32) -> Self {
        let (s, c) = deg.to_radians().sin_cos();
        Self([
            1.0, 0.0, 0.0, 0.0, //
            0.0, c, s, 0.0, //
            0.0, -s, c, 0.0, //
            0.0, 0.0, 0.0, 1.0, //
        ])
    }

    /// Rotation around the Y axis by `deg` degrees (CSS `rotateY(deg)`).
    #[inline]
    pub fn rotate_y(deg: f32) -> Self {
        let (s, c) = deg.to_radians().sin_cos();
        Self([
            c, 0.0, -s, 0.0, //
            0.0, 1.0, 0.0, 0.0, //
            s, 0.0, c, 0.0, //
            0.0, 0.0, 0.0, 1.0, //
        ])
    }

    /// Clockwise rotation around the Z axis by `deg` degrees (CSS `rotate(deg)` / `rotateZ(deg)`).
    #[inline]
    pub fn rotate_z(deg: f32) -> Self {
        let (s, c) = deg.to_radians().sin_cos();
        Self([
            c, s, 0.0, 0.0, //
            -s, c, 0.0, 0.0, //
            0.0, 0.0, 1.0, 0.0, //
            0.0, 0.0, 0.0, 1.0, //
        ])
    }

    /// Perspective projection matrix `m[2*4 + 3] = -1/d` (`IDENTITY` when `d <= 0` or non-finite).
    #[inline]
    pub fn perspective(d: f32) -> Self {
        if !d.is_finite() || d <= EPS {
            return Self::IDENTITY;
        }
        Self([
            1.0, 0.0, 0.0, 0.0, //
            0.0, 1.0, 0.0, 0.0, //
            0.0, 0.0, 1.0, -1.0 / d, //
            0.0, 0.0, 0.0, 1.0, //
        ])
    }

    /// Perspective projection matrix centered at `(cx, cy)`: `T(cx, cy) * P(d) * T(-cx, -cy)`.
    #[inline]
    pub fn perspective_about(d: f32, cx: f32, cy: f32) -> Self {
        if !d.is_finite() || d <= EPS {
            return Self::IDENTITY;
        }
        Self::translation(cx, cy, 0.0)
            .mul(&Self::perspective(d))
            .mul(&Self::translation(-cx, -cy, 0.0))
    }

    /// Multiplies `self * rhs` (column-major).
    #[inline]
    pub fn mul(&self, rhs: &Self) -> Self {
        let a = &self.0;
        let b = &rhs.0;
        let mut out = [0.0f32; 16];
        let mut col = 0;
        while col < 4 {
            let b0 = b[col * 4];
            let b1 = b[col * 4 + 1];
            let b2 = b[col * 4 + 2];
            let b3 = b[col * 4 + 3];
            out[col * 4] = a[0] * b0 + a[4] * b1 + a[8] * b2 + a[12] * b3;
            out[col * 4 + 1] = a[1] * b0 + a[5] * b1 + a[9] * b2 + a[13] * b3;
            out[col * 4 + 2] = a[2] * b0 + a[6] * b1 + a[10] * b2 + a[14] * b3;
            out[col * 4 + 3] = a[3] * b0 + a[7] * b1 + a[11] * b2 + a[15] * b3;
            col += 1;
        }
        Self(out)
    }

    /// Flattens the Z input column (`self * FlattenZ`) for CSS `transform-style: flat` children,
    /// projecting any descendant's Z onto this node's `z = 0` plane before applying `self`.
    #[inline]
    pub const fn flatten_z(&self) -> Self {
        let mut m = self.0;
        m[8] = 0.0;
        m[9] = 0.0;
        m[10] = 0.0;
        m[11] = 0.0;
        Self(m)
    }

    /// Returns `true` when all 16 entries are finite and the matrix is a pure 2D affine mapping.
    #[inline]
    pub fn is_2d_affine(&self) -> bool {
        let m = &self.0;
        m[2].abs() <= EPS
            && m[3].abs() <= EPS
            && m[6].abs() <= EPS
            && m[7].abs() <= EPS
            && m[8].abs() <= EPS
            && m[9].abs() <= EPS
            && (m[10] - 1.0).abs() <= EPS
            && m[11].abs() <= EPS
            && m[14].abs() <= EPS
            && (m[15] - 1.0).abs() <= EPS
    }

    /// Extracts the 2D affine `[a, b, c, d, tx, ty]` entries.
    #[inline]
    pub const fn to_affine_2d(&self) -> [f32; 6] {
        [self.0[0], self.0[1], self.0[4], self.0[5], self.0[12], self.0[13]]
    }

    /// Returns row-major `[r0c0, r0c1, ...]` 16 floats (for APIs like Skia `M44::new`).
    #[inline]
    pub const fn to_row_major(&self) -> [f32; 16] {
        let m = &self.0;
        [
            m[0], m[4], m[8], m[12], //
            m[1], m[5], m[9], m[13], //
            m[2], m[6], m[10], m[14], //
            m[3], m[7], m[11], m[15], //
        ]
    }

    /// Projects a 3D point `(x, y, z, 1)` to `(x'/w, y'/w, z'/w)`, returning `None` if behind the
    /// camera (`w <= W_EPS`) or non-finite.
    #[inline]
    pub fn map_point_3d(&self, x: f32, y: f32, z: f32) -> Option<(f32, f32, f32)> {
        let m = &self.0;
        let w = m[3] * x + m[7] * y + m[11] * z + m[15];
        if !w.is_finite() || w <= W_EPS {
            return None;
        }
        let inv_w = 1.0 / w;
        let ox = (m[0] * x + m[4] * y + m[8] * z + m[12]) * inv_w;
        let oy = (m[1] * x + m[5] * y + m[9] * z + m[13]) * inv_w;
        let oz = (m[2] * x + m[6] * y + m[10] * z + m[14]) * inv_w;
        (ox.is_finite() && oy.is_finite() && oz.is_finite()).then_some((ox, oy, oz))
    }

    /// Projects a 2D point `(x, y, 0, 1)` to screen `(x'/w, y'/w)`.
    #[inline]
    pub fn map_point_2d(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        self.map_point_3d(x, y, 0.0).map(|(ox, oy, _)| (ox, oy))
    }

    /// Unprojects screen point `(px, py)` back onto the local `z = 0` plane by inverting the
    /// exact 3×3 projective homography `H = [col0, col1, col3]` (rows `x, y, w`), verifying the
    /// recovered point lies in front of the camera (`w_forward > W_EPS`).
    #[inline]
    pub fn unproject_point_2d(&self, px: f32, py: f32) -> Option<(f32, f32)> {
        let m = &self.0;
        // 3x3 homography H:
        // | h00 h01 h02 |   | m[0] m[4] m[12] |
        // | h10 h11 h12 | = | m[1] m[5] m[13] |
        // | h20 h21 h22 |   | m[3] m[7] m[15] |
        let (h00, h01, h02) = (m[0], m[4], m[12]);
        let (h10, h11, h12) = (m[1], m[5], m[13]);
        let (h20, h21, h22) = (m[3], m[7], m[15]);

        let c00 = h11 * h22 - h12 * h21;
        let c01 = h02 * h21 - h01 * h22;
        let c02 = h01 * h12 - h02 * h11;
        let det = h00 * c00 + h10 * c01 + h20 * c02;
        if !det.is_finite() || det.abs() < DET_EPS {
            return None;
        }
        let c10 = h12 * h20 - h10 * h22;
        let c11 = h00 * h22 - h02 * h20;
        let c12 = h02 * h10 - h00 * h12;
        let c20 = h10 * h21 - h11 * h20;
        let c21 = h01 * h20 - h00 * h21;
        let c22 = h00 * h11 - h01 * h10;

        let u = c00 * px + c01 * py + c02;
        let v = c10 * px + c11 * py + c12;
        let w = c20 * px + c21 * py + c22;
        if !w.is_finite() || w.abs() < DET_EPS {
            return None;
        }
        let lx = u / w;
        let ly = v / w;
        if !lx.is_finite() || !ly.is_finite() {
            return None;
        }
        // Reject points behind the camera plane (`w_forward <= 0`).
        let w_fwd = h20 * lx + h21 * ly + h22;
        (w_fwd.is_finite() && w_fwd > W_EPS).then_some((lx, ly))
    }

    /// Exact 4×4 determinant.
    #[inline]
    pub fn determinant(&self) -> f32 {
        let m = &self.0;
        let s0 = m[0] * m[5] - m[4] * m[1];
        let s1 = m[0] * m[9] - m[8] * m[1];
        let s2 = m[0] * m[13] - m[12] * m[1];
        let s3 = m[4] * m[9] - m[8] * m[5];
        let s4 = m[4] * m[13] - m[12] * m[5];
        let s5 = m[8] * m[13] - m[12] * m[9];

        let c5 = m[10] * m[15] - m[14] * m[11];
        let c4 = m[6] * m[15] - m[14] * m[7];
        let c3 = m[6] * m[11] - m[10] * m[7];
        let c2 = m[2] * m[15] - m[14] * m[3];
        let c1 = m[2] * m[11] - m[10] * m[3];
        let c0 = m[2] * m[7] - m[6] * m[3];

        s0 * c5 - s1 * c4 + s2 * c3 + s3 * c2 - s4 * c1 + s5 * c0
    }

    /// Returns `true` when the `z = 0` plane centered at `(cx, cy)` faces away from the viewer
    /// (CSS Transforms Level 2 §7.1: `M^-1[2][2] <= 0` or center behind camera `w <= 0`), so a
    /// node with `backface-visibility: hidden` should be culled from paint and hit-testing.
    ///
    /// Handles perspective foreshortening, off-center `perspective-origin`, and negative 2D scales
    /// (a pure `scaleX(-1)` is NOT back-facing, matching Blink/WebKit/CSS).
    #[inline]
    pub fn is_backface(&self, cx: f32, cy: f32) -> bool {
        let m = &self.0;
        let w_center = m[3] * cx + m[7] * cy + m[15];
        if !w_center.is_finite() || w_center <= W_EPS {
            return true;
        }
        // Cofactor(2, 2) = det3x3(rows 0,1,3; cols 0,1,3).
        let cof22 = m[0] * (m[5] * m[15] - m[13] * m[7])
            - m[4] * (m[1] * m[15] - m[13] * m[3])
            + m[12] * (m[1] * m[7] - m[5] * m[3]);
        if !cof22.is_finite() || cof22.abs() <= DET_EPS {
            return true;
        }
        let det = self.determinant();
        if !det.is_finite() || det.abs() <= 1e-10 {
            // Flattened (singular Z column) matrix: use 2D projected winding `cof22 <= 0`.
            return cof22 <= W_EPS;
        }
        (cof22 / det) <= W_EPS
    }

    /// Maps axis-aligned rectangle `(x0, y0, x1, y1)` on `z = 0` through `self` and returns the
    /// screen-space axis-aligned bounding box of its 4 projected corners, or `None` if any corner
    /// lies at or behind the camera plane.
    #[inline]
    pub fn map_aabb_2d(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> Option<(f32, f32, f32, f32)> {
        let c0 = self.map_point_2d(x0, y0)?;
        let c1 = self.map_point_2d(x1, y0)?;
        let c2 = self.map_point_2d(x1, y1)?;
        let c3 = self.map_point_2d(x0, y1)?;
        let min_x = c0.0.min(c1.0).min(c2.0).min(c3.0);
        let min_y = c0.1.min(c1.1).min(c2.1).min(c3.1);
        let max_x = c0.0.max(c1.0).max(c2.0).max(c3.0);
        let max_y = c0.1.max(c1.1).max(c2.1).max(c3.1);
        Some((min_x, min_y, max_x, max_y))
    }
}

/// Applies 2D affine matrix `m = [a, b, c, d, tx, ty]` to `(x, y)`.
#[inline]
pub fn affine_map_point(m: &[f32; 6], x: f32, y: f32) -> (f32, f32) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

/// Applies the inverse of 2D affine matrix `m = [a, b, c, d, tx, ty]` to `(x, y)`.
#[inline]
pub fn affine_inverse_map_point(m: &[f32; 6], x: f32, y: f32) -> Option<(f32, f32)> {
    let det = m[0] * m[3] - m[1] * m[2];
    if !det.is_finite() || det.abs() < DET_EPS {
        return None;
    }
    let dx = x - m[4];
    let dy = y - m[5];
    let inv_x = (m[3] * dx - m[2] * dy) / det;
    let inv_y = (-m[1] * dx + m[0] * dy) / det;
    (inv_x.is_finite() && inv_y.is_finite()).then_some((inv_x, inv_y))
}

/// Multiplies two 2D affine matrices (`outer * inner`), so `map(concat(o, i), p) == map(o, map(i, p))`.
#[inline]
pub fn affine_concat(outer: &[f32; 6], inner: &[f32; 6]) -> [f32; 6] {
    [
        outer[0] * inner[0] + outer[2] * inner[1],
        outer[1] * inner[0] + outer[3] * inner[1],
        outer[0] * inner[2] + outer[2] * inner[3],
        outer[1] * inner[2] + outer[3] * inner[3],
        outer[0] * inner[4] + outer[2] * inner[5] + outer[4],
        outer[1] * inner[4] + outer[3] * inner[5] + outer[5],
    ]
}

/// Maps axis-aligned rectangle `(x0, y0, x1, y1)` through 2D affine matrix `m` and returns the
/// axis-aligned bounding box `(min_x, min_y, max_x, max_y)` of its 4 transformed corners.
#[inline]
pub fn affine_map_aabb(m: &[f32; 6], x0: f32, y0: f32, x1: f32, y1: f32) -> (f32, f32, f32, f32) {
    let corners = [
        affine_map_point(m, x0, y0),
        affine_map_point(m, x1, y0),
        affine_map_point(m, x1, y1),
        affine_map_point(m, x0, y1),
    ];
    let (mut min_x, mut min_y) = (f32::INFINITY, f32::INFINITY);
    let (mut max_x, mut max_y) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    for (cx, cy) in corners {
        if !cx.is_finite() || !cy.is_finite() {
            return (x0, y0, x1, y1);
        }
        min_x = min_x.min(cx);
        min_y = min_y.min(cy);
        max_x = max_x.max(cx);
        max_y = max_y.max(cy);
    }
    (min_x, min_y, max_x, max_y)
}
