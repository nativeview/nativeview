//! Constructors and fluent builders for [`Transform2D`].

use crate::tables::{BackfaceVisibility, TransformStyle};

use super::{sanitize, Transform2D};

impl Transform2D {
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

    /// Creates a horizontal 2D shear transform (`skewX`) by `deg` degrees.
    #[inline]
    pub fn skew_x(deg: f32) -> Self {
        Self::IDENTITY.with_skew_x(deg)
    }

    /// Creates a vertical 2D shear transform (`skewY`) by `deg` degrees.
    #[inline]
    pub fn skew_y(deg: f32) -> Self {
        Self::IDENTITY.with_skew_y(deg)
    }

    /// Creates a combined 2D shear transform `(skew_x, skew_y)` in degrees.
    #[inline]
    pub fn skew(kx: f32, ky: f32) -> Self {
        Self::IDENTITY.with_skew(kx, ky)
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

    /// Replaces the horizontal shear angle in degrees (`skewX`, non-finite -> `0.0`).
    #[inline]
    pub fn with_skew_x(mut self, deg: f32) -> Self {
        self.skew_x = sanitize(deg, 0.0);
        self
    }

    /// Replaces the vertical shear angle in degrees (`skewY`, non-finite -> `0.0`).
    #[inline]
    pub fn with_skew_y(mut self, deg: f32) -> Self {
        self.skew_y = sanitize(deg, 0.0);
        self
    }

    /// Replaces both horizontal and vertical shear angles `(kx, ky)` in degrees.
    #[inline]
    pub fn with_skew(mut self, kx: f32, ky: f32) -> Self {
        self.skew_x = sanitize(kx, 0.0);
        self.skew_y = sanitize(ky, 0.0);
        self
    }
}
