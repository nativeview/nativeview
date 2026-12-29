//! Zero-string-format theme surface & text style helpers directly extending [`TypedStyle`].
//!
//! By always emitting the full visual property set for surfaces (`background`, `border_width`,
//! `border_color`, `border_radius`, `opacity`, `box_shadows`) and text (`color`, `font_size`,
//! `font_weight`, `text_align`, `opacity`), state transitions such as `disabled -> enabled`,
//! `focused -> blurred`, `checked -> unchecked`, or `error -> valid` deterministically reset every
//! prior property with zero stale styles.

use nativeview_abi::ColorRgba;
#[cfg(feature = "adaptive-paint")]
pub use nativeview_adaptive_paint::{
    AdaptiveColor, AdaptiveNodeExt, AdaptivePaint, AdaptivePaintSpec, SemanticTone, SystemColor,
    TypedStyleAdaptiveExt as AdaptiveStyleExt, TypedStyleAdaptiveExt,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{BoxShadow, TextAlign};

/// Typed full visual surface specification emitted atomically by [`SurfaceStyleExt::surface`].
///
/// Defaults to `C = ColorRgba` (zero-allocation fixed paint); with the `adaptive-paint` feature
/// enabled, pass `AdaptiveColor` or `SystemColor` directly or via `TypedSurfaceStyle::adaptive`
/// to `AdaptiveSurfaceStyleExt::adaptive_surface` for OS adaptive system colors and Light/Dark
/// pairs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TypedSurfaceStyle<C = ColorRgba> {
    /// Background fill color.
    pub background: C,
    /// Uniform border thickness in logical pixels.
    pub border_width: f32,
    /// Border stroke color.
    pub border_color: C,
    /// Uniform corner radius in logical pixels.
    pub border_radius: f32,
    /// Surface opacity (`0.0..=1.0`).
    pub opacity: f32,
    /// Optional drop shadow applied to the surface.
    pub box_shadow: Option<BoxShadow>,
}

impl Default for TypedSurfaceStyle<ColorRgba> {
    #[inline]
    fn default() -> Self {
        Self {
            background: ColorRgba::TRANSPARENT,
            border_width: 0.0,
            border_color: ColorRgba::TRANSPARENT,
            border_radius: 0.0,
            opacity: 1.0,
            box_shadow: None,
        }
    }
}

#[cfg(feature = "adaptive-paint")]
impl TypedSurfaceStyle<ColorRgba> {
    /// Converts this fixed surface specification into an [`AdaptiveColor`] surface specification
    /// so individual channels can be overridden with OS system colors or Light/Dark pairs.
    #[inline]
    pub const fn into_adaptive(self) -> TypedSurfaceStyle<AdaptiveColor> {
        TypedSurfaceStyle {
            background: AdaptiveColor::Fixed(self.background),
            border_width: self.border_width,
            border_color: AdaptiveColor::Fixed(self.border_color),
            border_radius: self.border_radius,
            opacity: self.opacity,
            box_shadow: self.box_shadow,
        }
    }
}

#[cfg(feature = "adaptive-paint")]
impl TypedSurfaceStyle<AdaptiveColor> {
    /// Creates a transparent [`AdaptiveColor`] surface specification ready for fluent channel
    /// overrides ([`Self::background`], [`Self::border`], [`Self::border_width`],
    /// [`Self::border_color`], [`Self::border_radius`], etc.).
    #[inline]
    pub const fn adaptive() -> Self {
        Self {
            background: AdaptiveColor::Fixed(ColorRgba::TRANSPARENT),
            border_width: 0.0,
            border_color: AdaptiveColor::Fixed(ColorRgba::TRANSPARENT),
            border_radius: 0.0,
            opacity: 1.0,
            box_shadow: None,
        }
    }

    /// Sets the adaptive background fill color.
    #[inline]
    pub fn background(mut self, color: impl Into<AdaptiveColor>) -> Self {
        self.background = color.into();
        self
    }

    /// Sets both border thickness and adaptive border stroke color.
    #[inline]
    pub fn border(mut self, width: f32, color: impl Into<AdaptiveColor>) -> Self {
        self.border_width = width;
        self.border_color = color.into();
        self
    }

    /// Sets the uniform border thickness in logical pixels.
    #[inline]
    pub const fn border_width(mut self, width: f32) -> Self {
        self.border_width = width;
        self
    }

    /// Sets the adaptive border stroke color.
    #[inline]
    pub fn border_color(mut self, color: impl Into<AdaptiveColor>) -> Self {
        self.border_color = color.into();
        self
    }

    /// Sets the uniform corner radius in logical pixels.
    #[inline]
    pub const fn border_radius(mut self, radius: f32) -> Self {
        self.border_radius = radius;
        self
    }

    /// Sets the surface opacity (`0.0..=1.0`).
    #[inline]
    pub const fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity;
        self
    }

    /// Sets or clears the drop shadow applied to the surface.
    #[inline]
    pub const fn box_shadow(mut self, shadow: Option<BoxShadow>) -> Self {
        self.box_shadow = shadow;
        self
    }
}

/// Typed full text visual specification emitted atomically by [`SurfaceStyleExt::text_style`].
/// No `Default`: text color always comes from the active theme or an explicit `AdaptiveColor`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TypedTextStyle<C = ColorRgba> {
    /// Foreground text color.
    pub color: C,
    /// Font size in logical pixels.
    pub font_size: f32,
    /// CSS font weight (`100..=900`).
    pub font_weight: u16,
    /// Horizontal text alignment.
    pub text_align: TextAlign,
    /// Text opacity (`0.0..=1.0`).
    pub opacity: f32,
}

#[cfg(feature = "adaptive-paint")]
impl TypedTextStyle<ColorRgba> {
    /// Converts this fixed text specification into an [`AdaptiveColor`] text specification.
    #[inline]
    pub const fn into_adaptive(self) -> TypedTextStyle<AdaptiveColor> {
        TypedTextStyle {
            color: AdaptiveColor::Fixed(self.color),
            font_size: self.font_size,
            font_weight: self.font_weight,
            text_align: self.text_align,
            opacity: self.opacity,
        }
    }
}

#[cfg(feature = "adaptive-paint")]
impl TypedTextStyle<AdaptiveColor> {
    /// Creates an [`AdaptiveColor`] text specification with default weight (`400`), start alignment,
    /// and full opacity.
    #[inline]
    pub fn adaptive(color: impl Into<AdaptiveColor>, font_size: f32) -> Self {
        Self {
            color: color.into(),
            font_size,
            font_weight: 400,
            text_align: TextAlign::Start,
            opacity: 1.0,
        }
    }

    /// Sets the adaptive foreground text color.
    #[inline]
    pub fn color(mut self, color: impl Into<AdaptiveColor>) -> Self {
        self.color = color.into();
        self
    }

    /// Sets the font size in logical pixels.
    #[inline]
    pub const fn font_size(mut self, size: f32) -> Self {
        self.font_size = size;
        self
    }

    /// Sets the CSS font weight (`100..=900`).
    #[inline]
    pub const fn font_weight(mut self, weight: u16) -> Self {
        self.font_weight = weight;
        self
    }

    /// Sets the horizontal [`TextAlign`].
    #[inline]
    pub const fn text_align(mut self, align: TextAlign) -> Self {
        self.text_align = align;
        self
    }

    /// Sets the text opacity (`0.0..=1.0`).
    #[inline]
    pub const fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity;
        self
    }
}

/// Extension trait adding deterministic full-surface and full-text helpers directly on [`TypedStyle`].
///
/// Signatures stay strictly invariant across Cargo features (`ColorRgba` fixed paint, zero heap
/// allocations); enabling `adaptive-paint` adds `AdaptiveSurfaceStyleExt` without altering this
/// trait or adding a second `Default` impl on [`TypedSurfaceStyle`].
pub trait SurfaceStyleExt: Sized {
    /// Emits EVERY surface visual property explicitly with zero string formatting.
    fn surface(self, s: TypedSurfaceStyle<ColorRgba>) -> Self;

    /// Emits EVERY text visual property explicitly with zero string formatting.
    fn text_style(self, t: TypedTextStyle<ColorRgba>) -> Self;

    /// Applies `plus-lighter` chromatic muted secondary label styling tuned for tinted, glass,
    /// and photo surfaces, with automatic opaque fallback under forced colors or high contrast.
    fn chromatic_muted_text(self, theme: &crate::theme::Theme, forced_colors: bool) -> Self;
}

#[nativeview_style::origins(writes)]
impl SurfaceStyleExt for TypedStyle {
    #[inline]
    fn surface(self, s: TypedSurfaceStyle<ColorRgba>) -> Self {
        self.bg(s.background)
            .border(s.border_width, s.border_color)
            .radius(s.border_radius)
            .opacity(s.opacity)
            .box_shadows(s.box_shadow)
    }

    #[inline]
    fn text_style(self, t: TypedTextStyle<ColorRgba>) -> Self {
        self.color(t.color)
            .font_size(t.font_size)
            .font_weight(t.font_weight)
            .text_align(t.text_align)
            .opacity(t.opacity)
    }

    #[inline]
    fn chromatic_muted_text(self, theme: &crate::theme::Theme, forced_colors: bool) -> Self {
        self.color(theme.chromatic_muted_text_color(forced_colors))
            .mix_blend_mode(theme.chromatic_muted_text_blend(forced_colors))
    }
}

/// Additive extension trait adding OS adaptive full-surface and full-text helpers on [`TypedStyle`]
/// when `feature = "adaptive-paint"` is enabled.
#[cfg(feature = "adaptive-paint")]
pub trait AdaptiveSurfaceStyleExt: Sized {
    /// Emits EVERY surface visual property explicitly using an [`AdaptiveColor`] or [`SystemColor`].
    fn adaptive_surface<C: Into<AdaptiveColor>>(self, s: TypedSurfaceStyle<C>) -> Self;

    /// Emits EVERY text visual property explicitly using an [`AdaptiveColor`] or [`SystemColor`].
    fn adaptive_text_style<C: Into<AdaptiveColor>>(self, t: TypedTextStyle<C>) -> Self;
}

#[cfg(feature = "adaptive-paint")]
#[nativeview_style::origins(writes)]
impl AdaptiveSurfaceStyleExt for TypedStyle {
    #[inline]
    fn adaptive_surface<C: Into<AdaptiveColor>>(self, s: TypedSurfaceStyle<C>) -> Self {
        self.bg_adaptive(s.background)
            .border_adaptive(s.border_width, s.border_color)
            .radius(s.border_radius)
            .opacity(s.opacity)
            .box_shadows(s.box_shadow)
    }

    #[inline]
    fn adaptive_text_style<C: Into<AdaptiveColor>>(self, t: TypedTextStyle<C>) -> Self {
        self.color_adaptive(t.color)
            .font_size(t.font_size)
            .font_weight(t.font_weight)
            .text_align(t.text_align)
            .opacity(t.opacity)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_style_ext_is_feature_invariant_with_default_surface() {
        // Must compile identically both with and without `feature = "adaptive-paint"`.
        let style = TypedStyle::new().surface(TypedSurfaceStyle::default());
        let expected = TypedStyle::new()
            .bg(ColorRgba::TRANSPARENT)
            .border(0.0, ColorRgba::TRANSPARENT)
            .radius(0.0)
            .opacity(1.0)
            .box_shadows(None);
        assert_eq!(style, expected);
    }
}
