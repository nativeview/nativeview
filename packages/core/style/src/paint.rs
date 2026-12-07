//! Typed zero-serialization background gradient, corner-curve, clip-path, overflow-clip, and
//! scroll fading-edge builders on [`TypedStyle`].

use nativeview_tables::clip::ClipShape;
use nativeview_tables::paint::{BackgroundFill, GradientStop, LinearGradient, RadialGradient};
use nativeview_tables::tables::{CornerCurve, Overflow};

use crate::mask::S_CORNER_CURVE;
use crate::TypedStyle;

impl TypedStyle {
    /// Sets a typed [`BackgroundFill`] (`Solid`, `Linear`, or `Radial`) with zero CSS string
    /// serialization.
    #[inline]
    pub fn background_fill(mut self, fill: BackgroundFill) -> Self {
        self.background_fill = Some(fill);
        self
    }

    /// Sets a typed CSS-aligned [`LinearGradient`] (`0°` = bottom->top, `90°` = left->right,
    /// `180°` = top->bottom).
    #[inline]
    pub fn linear_gradient(
        mut self,
        angle_deg: f32,
        stops: impl Into<Vec<GradientStop>>,
    ) -> Self {
        self.background_fill = Some(BackgroundFill::Linear(LinearGradient::new(
            angle_deg, stops,
        )));
        self
    }

    /// Sets a typed [`RadialGradient`] with normalized center (`0.0..=1.0`) and `radius`
    /// relative to box half-extent.
    #[inline]
    pub fn radial_gradient(
        mut self,
        center_x: f32,
        center_y: f32,
        radius: f32,
        stops: impl Into<Vec<GradientStop>>,
    ) -> Self {
        self.background_fill = Some(BackgroundFill::Radial(RadialGradient::new(
            center_x, center_y, radius, stops,
        )));
        self
    }

    /// Sets both `overflow-x` and `overflow-y` to CSS Overflow 3 [`Overflow::Clip`]
    /// (clips paint/hit-testing without creating a scroll container or zeroing flex auto min-size).
    #[inline]
    pub fn overflow_clip(self) -> Self {
        self.overflow(Overflow::Clip)
    }

    /// Sets corner rounding curve (`CornerCurve::Circular` vs `CornerCurve::Continuous` squircle).
    #[inline]
    pub fn corner_curve(mut self, curve: CornerCurve) -> Self {
        self.style.corner_curve = curve;
        self.style_mask |= S_CORNER_CURVE;
        self
    }

    /// Alias for [`Self::corner_curve`] (`border-curve: continuous`).
    #[inline]
    pub fn border_curve(self, curve: CornerCurve) -> Self {
        self.corner_curve(curve)
    }

    /// Shorthand for [`Self::corner_curve`] with [`CornerCurve::Continuous`] (Apple-style G2 squircle).
    #[inline]
    pub fn squircle(self) -> Self {
        self.corner_curve(CornerCurve::Continuous)
    }

    /// Sets a typed CSS `clip-path` basic shape ([`ClipShape`]) with zero string serialization.
    #[inline]
    pub fn clip_path(mut self, shape: ClipShape) -> Self {
        self.clip_path = Some(shape);
        self
    }

    /// Sets scroll container `fadingEdgeLength` in logical pixels (`0.0` disables fading edges).
    #[inline]
    pub fn fading_edge_length(mut self, dp: f32) -> Self {
        self.fading_edge_length = Some(Self::sanitize(dp).max(0.0));
        self
    }
}
