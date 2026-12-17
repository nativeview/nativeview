//! Typed 2D affine [`Transform2D`] builders on [`TypedStyle`].

use nativeview_tables::transform::Transform2D;

use crate::TypedStyle;

impl TypedStyle {
    /// Sets the explicit 2D affine [`Transform2D`].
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

    /// Composes a clockwise rotation in degrees `deg` onto [`Self::transform`].
    pub fn rotate(mut self, deg: f32) -> Self {
        let slot = &mut self.extra_mut().transform;
        *slot = Some(slot.unwrap_or(Transform2D::IDENTITY).with_rotate(deg));
        self
    }

    /// Sets the normalized transform origin `(ox, oy)` (default `(0.5, 0.5)`).
    pub fn transform_origin(mut self, ox: f32, oy: f32) -> Self {
        let slot = &mut self.extra_mut().transform;
        *slot = Some(slot.unwrap_or(Transform2D::IDENTITY).with_origin(ox, oy));
        self
    }
}
