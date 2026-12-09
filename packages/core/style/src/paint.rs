//! Typed zero-serialization background gradient, corner-curve, clip-path, overflow-clip, and
//! scroll fading-edge builders on [`TypedStyle`].

use nativeview_tables::clip::ClipShape;
use nativeview_tables::font_variation::{FontAxisTag, FontVariationAxis, FontVariations};
use nativeview_tables::paint::{BackgroundFill, GradientStop, LinearGradient, RadialGradient};
use nativeview_tables::tables::{ColorSchemeHint, CornerCurve, Overflow};
use nativeview_tables::wide_color::WideColor;

use crate::mask::{S_COLOR_SCHEME, S_CORNER_CURVE};
use crate::TypedStyle;

impl TypedStyle {
    /// Sets a typed [`BackgroundFill`] (`Solid`, `WideSolid`, `Linear`, or `Radial`) with zero CSS
    /// string serialization.
    #[inline]
    pub fn background_fill(mut self, fill: BackgroundFill) -> Self {
        self.background_fill = Some(fill);
        self
    }

    /// Sets a wide-gamut or HDR solid background fill (`Display P3`, `Rec.2020`, `Linear sRGB`,
    /// `Linear Display P3`) with zero dense-table word overhead.
    #[inline]
    pub fn background_wide(mut self, color: WideColor) -> Self {
        self.background_fill = Some(BackgroundFill::wide_solid(color));
        self
    }

    /// Sets a Display P3 wide-gamut solid background fill (`r, g, b` in Display P3, `a` in `0..=1`).
    #[inline]
    pub fn background_display_p3(self, r: f32, g: f32, b: f32, a: f32) -> Self {
        self.background_wide(WideColor::display_p3_alpha(r, g, b, a))
    }

    /// Sets OpenType variable-font axis settings (`font-variation-settings`).
    #[inline]
    pub fn font_variations(mut self, variations: FontVariations) -> Self {
        self.font_variations = Some(variations);
        self
    }

    /// Sets or updates a single OpenType variable-font axis (e.g. `FontAxisTag::WGHT`, `650.0`).
    #[inline]
    pub fn font_variation(mut self, tag: FontAxisTag, value: f32) -> Self {
        upsert_font_variation(&mut self.font_variations, tag, value);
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

    /// Sets per-subtree color-scheme hint for native OS controls and scrollbars (`color-scheme`).
    #[inline]
    pub fn color_scheme(mut self, scheme: impl Into<ColorSchemeHint>) -> Self {
        self.style.color_scheme = scheme.into();
        self.style_mask |= S_COLOR_SCHEME;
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

#[inline]
pub(crate) fn upsert_font_variation(
    slot: &mut Option<FontVariations>,
    tag: FontAxisTag,
    value: f32,
) {
    if let Some(axis) = FontVariationAxis::new(tag, value) {
        let next = match slot {
            Some(prev) => prev.with_axis(axis),
            None => FontVariations::from_axes([axis]),
        };
        *slot = Some(next);
    }
}
