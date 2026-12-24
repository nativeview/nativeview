//! Typed 2D/3D [`Transform2D`] / [`Transform3D`] builders on [`TypedStyle`].

use crate::origins;
use nativeview_tables::tables::{BackfaceVisibility, TransformStyle};
use nativeview_tables::transform::Transform2D;

use crate::TypedStyle;

#[origins(writes)]
impl TypedStyle {
    /// Sets the explicit 2D/3D [`Transform2D`].
    pub fn transform(mut self, tf: Transform2D) -> Self {
        self.extra_mut().transform = Some(tf);
        self
    }

    /// Composes a 2D translation `(x, y)` in logical points onto [`Self::transform`].
    pub fn translate(mut self, x: f32, y: f32) -> Self {
        let slot = &mut self.extra_mut().transform;
        *slot = Some(slot.unwrap_or(Transform2D::IDENTITY).with_translate(x, y));
        self
    }

    /// Sets horizontal translation `x` while preserving `translate_y`.
    pub fn translate_x(mut self, x: f32) -> Self {
        let slot = &mut self.extra_mut().transform;
        let cur = slot.unwrap_or(Transform2D::IDENTITY);
        *slot = Some(cur.with_translate(x, cur.translate_y));
        self
    }

    /// Sets vertical translation `y` while preserving `translate_x`.
    pub fn translate_y(mut self, y: f32) -> Self {
        let slot = &mut self.extra_mut().transform;
        let cur = slot.unwrap_or(Transform2D::IDENTITY);
        *slot = Some(cur.with_translate(cur.translate_x, y));
        self
    }

    /// Sets Z-axis translation `z` in logical points (positive = toward viewer).
    pub fn translate_z(mut self, z: f32) -> Self {
        let slot = &mut self.extra_mut().transform;
        *slot = Some(slot.unwrap_or(Transform2D::IDENTITY).with_translate_z(z));
        self
    }

    /// Composes a uniform 2D scale factor `s` onto [`Self::transform`].
    pub fn scale(mut self, s: f32) -> Self {
        let slot = &mut self.extra_mut().transform;
        *slot = Some(slot.unwrap_or(Transform2D::IDENTITY).with_scale(s));
        self
    }

    /// Sets horizontal scale `sx` while preserving `scale_y`.
    pub fn scale_x(mut self, sx: f32) -> Self {
        let slot = &mut self.extra_mut().transform;
        let cur = slot.unwrap_or(Transform2D::IDENTITY);
        *slot = Some(cur.with_scale_xy(sx, cur.scale_y));
        self
    }

    /// Sets vertical scale `sy` while preserving `scale_x`.
    pub fn scale_y(mut self, sy: f32) -> Self {
        let slot = &mut self.extra_mut().transform;
        let cur = slot.unwrap_or(Transform2D::IDENTITY);
        *slot = Some(cur.with_scale_xy(cur.scale_x, sy));
        self
    }

    /// Composes a non-uniform 2D scale `(sx, sy)` onto [`Self::transform`].
    pub fn scale_xy(mut self, sx: f32, sy: f32) -> Self {
        let slot = &mut self.extra_mut().transform;
        *slot = Some(slot.unwrap_or(Transform2D::IDENTITY).with_scale_xy(sx, sy));
        self
    }

    /// Composes a clockwise Z-axis rotation in degrees `deg` onto [`Self::transform`].
    pub fn rotate(mut self, deg: f32) -> Self {
        let slot = &mut self.extra_mut().transform;
        *slot = Some(slot.unwrap_or(Transform2D::IDENTITY).with_rotate(deg));
        self
    }

    /// Composes an X-axis 3D rotation in degrees `deg` onto [`Self::transform`].
    pub fn rotate_x(mut self, deg: f32) -> Self {
        let slot = &mut self.extra_mut().transform;
        *slot = Some(slot.unwrap_or(Transform2D::IDENTITY).with_rotate_x(deg));
        self
    }

    /// Composes a Y-axis 3D rotation in degrees `deg` onto [`Self::transform`].
    pub fn rotate_y(mut self, deg: f32) -> Self {
        let slot = &mut self.extra_mut().transform;
        *slot = Some(slot.unwrap_or(Transform2D::IDENTITY).with_rotate_y(deg));
        self
    }

    /// Composes a horizontal 2D shear in degrees `deg` (`skewX`) onto [`Self::transform`].
    pub fn skew_x(mut self, deg: f32) -> Self {
        let slot = &mut self.extra_mut().transform;
        *slot = Some(slot.unwrap_or(Transform2D::IDENTITY).with_skew_x(deg));
        self
    }

    /// Composes a vertical 2D shear in degrees `deg` (`skewY`) onto [`Self::transform`].
    pub fn skew_y(mut self, deg: f32) -> Self {
        let slot = &mut self.extra_mut().transform;
        *slot = Some(slot.unwrap_or(Transform2D::IDENTITY).with_skew_y(deg));
        self
    }

    /// Composes combined 2D shear `(kx, ky)` in degrees onto [`Self::transform`].
    pub fn skew(mut self, kx: f32, ky: f32) -> Self {
        let slot = &mut self.extra_mut().transform;
        *slot = Some(slot.unwrap_or(Transform2D::IDENTITY).with_skew(kx, ky));
        self
    }

    /// Sets the 3D perspective distance `px` in logical points (`<= 0` disables perspective).
    pub fn perspective(mut self, px: f32) -> Self {
        let slot = &mut self.extra_mut().transform;
        *slot = Some(slot.unwrap_or(Transform2D::IDENTITY).with_perspective(px));
        self
    }

    /// Sets the normalized perspective origin `(ox, oy)` (default `(0.5, 0.5)`).
    pub fn perspective_origin(mut self, ox: f32, oy: f32) -> Self {
        let slot = &mut self.extra_mut().transform;
        *slot = Some(slot.unwrap_or(Transform2D::IDENTITY).with_perspective_origin(ox, oy));
        self
    }

    /// Sets `transform-style` (`Flat` or `Preserve3d`).
    pub fn transform_style(mut self, style: TransformStyle) -> Self {
        let slot = &mut self.extra_mut().transform;
        *slot = Some(slot.unwrap_or(Transform2D::IDENTITY).with_transform_style(style));
        self
    }

    /// Enables `transform-style: preserve-3d`.
    pub fn preserve_3d(self) -> Self {
        self.transform_style(TransformStyle::Preserve3d)
    }

    /// Sets `transform-style: flat`.
    pub fn flat_3d(self) -> Self {
        self.transform_style(TransformStyle::Flat)
    }

    /// Sets `backface-visibility` (`Visible` or `Hidden`).
    pub fn backface_visibility(mut self, vis: BackfaceVisibility) -> Self {
        let slot = &mut self.extra_mut().transform;
        *slot = Some(slot.unwrap_or(Transform2D::IDENTITY).with_backface_visibility(vis));
        self
    }

    /// Sets `backface-visibility: hidden`.
    pub fn backface_hidden(self) -> Self {
        self.backface_visibility(BackfaceVisibility::Hidden)
    }

    /// Sets `backface-visibility: visible`.
    pub fn backface_visible(self) -> Self {
        self.backface_visibility(BackfaceVisibility::Visible)
    }

    /// Sets the normalized transform origin `(ox, oy)` (default `(0.5, 0.5)`).
    pub fn transform_origin(mut self, ox: f32, oy: f32) -> Self {
        let slot = &mut self.extra_mut().transform;
        *slot = Some(slot.unwrap_or(Transform2D::IDENTITY).with_origin(ox, oy));
        self
    }
}
