//! Zero-string-format theme surface & text style helpers directly extending [`TypedStyle`].
//!
//! By always emitting the full visual property set for surfaces (`background`, `border_width`,
//! `border_color`, `border_radius`, `opacity`, `box_shadows`) and text (`color`, `font_size`,
//! `font_weight`, `text_align`, `opacity`), state transitions such as `disabled -> enabled`,
//! `focused -> blurred`, `checked -> unchecked`, or `error -> valid` deterministically reset every
//! prior property with zero stale styles.

use nativeview_abi::ColorRgba;
pub use nativeview_adaptive_paint::{
    AdaptiveColor, AdaptiveNodeExt, AdaptivePaint, AdaptivePaintSpec, SemanticTone, SystemColor,
    TypedStyleAdaptiveExt as AdaptiveStyleExt, TypedStyleAdaptiveExt,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{BoxShadow, TextAlign};

/// Typed full visual surface specification emitted atomically by [`SurfaceStyleExt::surface`].
///
/// Defaults to `C = ColorRgba` (zero-allocation fixed paint); pass [`AdaptiveColor`] or
/// [`SystemColor`] directly or via [`TypedSurfaceStyle::adaptive`] for OS adaptive
/// system colors and Light/Dark pairs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TypedSurfaceStyle<C = ColorRgba> {
    pub background: C,
    pub border_width: f32,
    pub border_color: C,
    pub border_radius: f32,
    pub opacity: f32,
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

impl Default for TypedSurfaceStyle<AdaptiveColor> {
    #[inline]
    fn default() -> Self {
        Self::adaptive()
    }
}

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

    #[inline]
    pub fn background(mut self, color: impl Into<AdaptiveColor>) -> Self {
        self.background = color.into();
        self
    }

    #[inline]
    pub fn border(mut self, width: f32, color: impl Into<AdaptiveColor>) -> Self {
        self.border_width = width;
        self.border_color = color.into();
        self
    }

    #[inline]
    pub const fn border_width(mut self, width: f32) -> Self {
        self.border_width = width;
        self
    }

    #[inline]
    pub fn border_color(mut self, color: impl Into<AdaptiveColor>) -> Self {
        self.border_color = color.into();
        self
    }

    #[inline]
    pub const fn border_radius(mut self, radius: f32) -> Self {
        self.border_radius = radius;
        self
    }

    #[inline]
    pub const fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity;
        self
    }

    #[inline]
    pub const fn box_shadow(mut self, shadow: Option<BoxShadow>) -> Self {
        self.box_shadow = shadow;
        self
    }
}

/// Typed full text visual specification emitted atomically by [`SurfaceStyleExt::text_style`].
/// No `Default`: text color always comes from the active theme or an explicit [`AdaptiveColor`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TypedTextStyle<C = ColorRgba> {
    pub color: C,
    pub font_size: f32,
    pub font_weight: u16,
    pub text_align: TextAlign,
    pub opacity: f32,
}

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

impl TypedTextStyle<AdaptiveColor> {
    /// Creates an [`AdaptiveColor`] text specification with default weight (`400`), left alignment,
    /// and full opacity.
    #[inline]
    pub fn adaptive(color: impl Into<AdaptiveColor>, font_size: f32) -> Self {
        Self {
            color: color.into(),
            font_size,
            font_weight: 400,
            text_align: TextAlign::Left,
            opacity: 1.0,
        }
    }

    #[inline]
    pub fn color(mut self, color: impl Into<AdaptiveColor>) -> Self {
        self.color = color.into();
        self
    }

    #[inline]
    pub const fn font_size(mut self, size: f32) -> Self {
        self.font_size = size;
        self
    }

    #[inline]
    pub const fn font_weight(mut self, weight: u16) -> Self {
        self.font_weight = weight;
        self
    }

    #[inline]
    pub const fn text_align(mut self, align: TextAlign) -> Self {
        self.text_align = align;
        self
    }

    #[inline]
    pub const fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity;
        self
    }
}

/// Extension trait adding deterministic full-surface and full-text helpers directly on [`TypedStyle`].
pub trait SurfaceStyleExt: Sized {
    /// Emits EVERY surface visual property explicitly with zero string formatting.
    fn surface<C: Into<AdaptiveColor>>(self, s: TypedSurfaceStyle<C>) -> Self;

    /// Emits EVERY text visual property explicitly with zero string formatting.
    fn text_style<C: Into<AdaptiveColor>>(self, t: TypedTextStyle<C>) -> Self;
}

impl SurfaceStyleExt for TypedStyle {
    #[inline]
    fn surface<C: Into<AdaptiveColor>>(self, s: TypedSurfaceStyle<C>) -> Self {
        self.bg_adaptive(s.background)
            .border_adaptive(s.border_width, s.border_color)
            .radius(s.border_radius)
            .opacity(s.opacity)
            .box_shadows(s.box_shadow)
    }

    #[inline]
    fn text_style<C: Into<AdaptiveColor>>(self, t: TypedTextStyle<C>) -> Self {
        self.color_adaptive(t.color)
            .font_size(t.font_size)
            .font_weight(t.font_weight)
            .text_align(t.text_align)
            .opacity(t.opacity)
    }
}
