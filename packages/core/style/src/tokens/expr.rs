//! Zero-allocation `Copy` color and length token expressions ([`ColorRef`], [`ColorExpr`],
//! [`LengthExpr`]).

use nativeview_abi::num::quantize_u8;
use nativeview_abi::{ColorRgba, Dimension};

use crate::color::{mix_oklab, mix_srgb, scale_alpha, Oklch};

use super::{
    SafeAreaEdge, SemanticColor, SemanticRadius, SemanticTextSize, StyleEnv, ThemeValues, TokenId,
};

/// Reference to a fixed or theme-resolved color (`Copy`, zero heap allocations).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorRef {
    /// Concrete theme-independent sRGB color.
    Fixed(ColorRgba),
    /// Built-in semantic color role resolved in O(1) from [`ThemeValues::colors`].
    Semantic(SemanticColor),
    /// User-defined custom token resolved from [`ThemeValues::custom`] with `fallback`.
    Custom {
        /// Stable 64-bit token identifier (`TokenId::of(...)`).
        id: TokenId,
        /// Fallback color when `id` is absent or not a color token.
        fallback: ColorRgba,
    },
    /// Polarity-adaptive color pair matching CSS `light-dark(light, dark)`.
    LightDark {
        /// Color used when `theme.is_dark == false`.
        light: ColorRgba,
        /// Color used when `theme.is_dark == true`.
        dark: ColorRgba,
    },
}

impl ColorRef {
    /// Creates a concrete theme-independent color reference.
    #[inline]
    pub const fn fixed(color: ColorRgba) -> Self {
        Self::Fixed(color)
    }

    /// Creates a built-in semantic color reference.
    #[inline]
    pub const fn semantic(role: SemanticColor) -> Self {
        Self::Semantic(role)
    }

    /// Creates a custom token color reference with a compile-time fallback.
    #[inline]
    pub const fn custom(id: TokenId, fallback: ColorRgba) -> Self {
        Self::Custom { id, fallback }
    }

    /// Creates a polarity-switching color reference (`light-dark(light, dark)`).
    #[inline]
    pub const fn light_dark(light: ColorRgba, dark: ColorRgba) -> Self {
        Self::LightDark { light, dark }
    }

    /// Returns `true` when resolution depends on the active [`ThemeValues`].
    #[inline]
    pub const fn is_theme_dependent(self) -> bool {
        !matches!(self, Self::Fixed(_))
    }

    /// Resolves this color reference against `theme` with zero heap allocations.
    #[inline]
    pub fn resolve(self, theme: &ThemeValues) -> ColorRgba {
        match self {
            Self::Fixed(color) => color,
            Self::Semantic(role) => theme.color(role),
            Self::Custom { id, fallback } => theme.custom_color(id).unwrap_or(fallback),
            Self::LightDark { light, dark } => {
                if theme.is_dark {
                    dark
                } else {
                    light
                }
            }
        }
    }

    /// Scales this color's alpha channel by `alpha` (`0.0..=1.0`), producing a [`ColorExpr`].
    #[inline]
    pub const fn alpha(self, alpha: f32) -> ColorExpr {
        ColorExpr::Alpha { base: self, alpha }
    }

    /// Mixes `self` with `other` in perceptual OKLab space (`ratio_a` weight on `self`).
    #[inline]
    pub const fn mix(self, other: ColorRef, ratio_a: f32) -> ColorExpr {
        ColorExpr::MixOklab {
            a: self,
            b: other,
            ratio_a,
        }
    }

    /// Mixes `self` with `other` in perceptual OKLab space (`ratio_a` weight on `self`).
    #[inline]
    pub const fn mix_oklab(self, other: ColorRef, ratio_a: f32) -> ColorExpr {
        ColorExpr::MixOklab {
            a: self,
            b: other,
            ratio_a,
        }
    }

    /// Mixes `self` with `other` in sRGB space (`ratio_a` weight on `self`).
    #[inline]
    pub const fn mix_srgb(self, other: ColorRef, ratio_a: f32) -> ColorExpr {
        ColorExpr::MixSrgb {
            a: self,
            b: other,
            ratio_a,
        }
    }

    /// Derives a relative OKLCH color from `self` (`oklch(from <self> l c h / alpha)`).
    #[inline]
    pub const fn relative_oklch(
        self,
        l: ChannelOp,
        c: ChannelOp,
        h: ChannelOp,
        alpha: ChannelOp,
    ) -> ColorExpr {
        ColorExpr::RelativeOklch {
            origin: self,
            l,
            c,
            h,
            alpha,
        }
    }

    /// Shifts this color's OKLCH perceptual lightness by `+delta_l` (clamped to `0.0..=1.0`).
    #[inline]
    pub const fn lighten(self, delta_l: f32) -> ColorExpr {
        self.relative_oklch(
            ChannelOp::add(delta_l),
            ChannelOp::KEEP,
            ChannelOp::KEEP,
            ChannelOp::KEEP,
        )
    }

    /// Shifts this color's OKLCH perceptual lightness by `-delta_l` (clamped to `0.0..=1.0`).
    #[inline]
    pub const fn darken(self, delta_l: f32) -> ColorExpr {
        self.relative_oklch(
            ChannelOp::add(-delta_l),
            ChannelOp::KEEP,
            ChannelOp::KEEP,
            ChannelOp::KEEP,
        )
    }
}

impl core::hash::Hash for ColorRef {
    fn hash<H: core::hash::Hasher>(&self, state: &mut H) {
        core::mem::discriminant(self).hash(state);
        match *self {
            Self::Fixed(c) => (c.r, c.g, c.b, c.a).hash(state),
            Self::Semantic(role) => role.hash(state),
            Self::Custom { id, fallback: c } => {
                id.hash(state);
                (c.r, c.g, c.b, c.a).hash(state);
            }
            Self::LightDark { light: l, dark: d } => {
                (l.r, l.g, l.b, l.a).hash(state);
                (d.r, d.g, d.b, d.a).hash(state);
            }
        }
    }
}

impl From<ColorRgba> for ColorRef {
    #[inline]
    fn from(color: ColorRgba) -> Self {
        Self::Fixed(color)
    }
}

impl From<SemanticColor> for ColorRef {
    #[inline]
    fn from(role: SemanticColor) -> Self {
        Self::Semantic(role)
    }
}

/// Zero-allocation affine/replacement transform for one OKLCH or alpha channel in
/// [`ColorExpr::RelativeOklch`].
///
/// Evaluates `origin * scale + offset`:
/// - [`Self::KEEP`] (`scale = 1.0, offset = 0.0`) preserves the origin channel.
/// - [`Self::set`] (`scale = 0.0, offset = v`) replaces it with a constant `v`.
/// - [`Self::add`] (`scale = 1.0, offset = delta`) shifts the origin channel by `delta`.
/// - [`Self::scale`] (`scale = factor, offset = 0.0`) scales the origin channel by `factor`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChannelOp {
    /// Multiplicative factor applied to the origin channel.
    pub scale: f32,
    /// Additive offset (or constant value when `scale == 0.0`).
    pub offset: f32,
}

impl ChannelOp {
    /// Preserves the origin channel unchanged (`origin * 1.0 + 0.0`).
    pub const KEEP: Self = Self {
        scale: 1.0,
        offset: 0.0,
    };

    /// Replaces the channel with a constant `value`.
    #[inline]
    pub const fn set(value: f32) -> Self {
        Self {
            scale: 0.0,
            offset: value,
        }
    }

    /// Shifts the origin channel by `delta` (`origin + delta`).
    #[inline]
    pub const fn add(delta: f32) -> Self {
        Self {
            scale: 1.0,
            offset: delta,
        }
    }

    /// Scales the origin channel by `factor` (`origin * factor`).
    #[inline]
    pub const fn scale(factor: f32) -> Self {
        Self {
            scale: factor,
            offset: 0.0,
        }
    }

    /// Computes `origin * scale + offset`.
    #[inline]
    pub const fn affine(scale: f32, offset: f32) -> Self {
        Self { scale, offset }
    }

    /// Applies this channel transform to `origin` (non-finite `scale`/`offset` collapse to `0.0`).
    #[inline]
    pub const fn apply(self, origin: f32) -> f32 {
        let s = if self.scale.is_finite() { self.scale } else { 0.0 };
        let o = if self.offset.is_finite() { self.offset } else { 0.0 };
        let res = origin * s + o;
        if res.is_finite() { res } else { 0.0 }
    }
}

/// Composable zero-allocation color expression (`Copy`, zero heap allocations).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ColorExpr {
    /// Unmodified color reference.
    Base(ColorRef),
    /// Alpha-scaled color (`bg-primary/80`).
    Alpha {
        /// Underlying color reference.
        base: ColorRef,
        /// Multiplicative alpha factor (`0.0..=1.0`).
        alpha: f32,
    },
    /// Premultiplied perceptual OKLab mix (`color-mix(in oklab, a ratio_a, b)`).
    MixOklab {
        /// First operand color reference.
        a: ColorRef,
        /// Second operand color reference.
        b: ColorRef,
        /// Weight of `a` in `0.0..=1.0` (`b` receives `1.0 - ratio_a`).
        ratio_a: f32,
    },
    /// Premultiplied sRGB mix (`color-mix(in srgb, a ratio_a, b)`).
    MixSrgb {
        /// First operand color reference.
        a: ColorRef,
        /// Second operand color reference.
        b: ColorRef,
        /// Weight of `a` in `0.0..=1.0` (`b` receives `1.0 - ratio_a`).
        ratio_a: f32,
    },
    /// Premultiplied OKLab or sRGB mix followed by an alpha multiplier.
    MixAlpha {
        /// First operand color reference.
        a: ColorRef,
        /// Second operand color reference.
        b: ColorRef,
        /// Weight of `a` in `0.0..=1.0` (`b` receives `1.0 - ratio_a`).
        ratio_a: f32,
        /// `true` for OKLab interpolation, `false` for sRGB interpolation.
        oklab: bool,
        /// Multiplicative alpha factor (`0.0..=1.0`).
        alpha: f32,
    },
    /// CSS Color 5 relative OKLCH color derivation (`oklch(from <origin> l c h / alpha)`).
    RelativeOklch {
        /// Origin color reference converted to OKLCH `(l, c, h)` + `alpha`.
        origin: ColorRef,
        /// Perceptual lightness channel transform (`0.0..=1.0`).
        l: ChannelOp,
        /// Chroma channel transform (`>= 0.0`).
        c: ChannelOp,
        /// Hue angle channel transform (degrees).
        h: ChannelOp,
        /// Alpha channel transform (`0.0..=1.0`).
        alpha: ChannelOp,
    },
}

impl ColorExpr {
    /// Returns `true` when resolution depends on the active [`ThemeValues`].
    #[inline]
    pub const fn is_theme_dependent(&self) -> bool {
        match *self {
            Self::Base(r)
            | Self::Alpha { base: r, .. }
            | Self::RelativeOklch { origin: r, .. } => r.is_theme_dependent(),
            Self::MixOklab { a, b, .. }
            | Self::MixSrgb { a, b, .. }
            | Self::MixAlpha { a, b, .. } => a.is_theme_dependent() || b.is_theme_dependent(),
        }
    }

    /// Resolves this color expression against `theme` with zero heap allocations.
    #[inline]
    pub fn resolve(&self, theme: &ThemeValues) -> ColorRgba {
        match *self {
            Self::Base(r) => r.resolve(theme),
            Self::Alpha { base, alpha } => scale_alpha(base.resolve(theme), alpha),
            Self::MixOklab { a, b, ratio_a } => mix_oklab(a.resolve(theme), b.resolve(theme), ratio_a),
            Self::MixSrgb { a, b, ratio_a } => mix_srgb(a.resolve(theme), b.resolve(theme), ratio_a),
            Self::MixAlpha {
                a,
                b,
                ratio_a,
                oklab,
                alpha,
            } => {
                let mixed = if oklab {
                    mix_oklab(a.resolve(theme), b.resolve(theme), ratio_a)
                } else {
                    mix_srgb(a.resolve(theme), b.resolve(theme), ratio_a)
                };
                scale_alpha(mixed, alpha)
            }
            Self::RelativeOklch {
                origin,
                l,
                c,
                h,
                alpha,
            } => {
                let base = origin.resolve(theme);
                let base_lch = Oklch::from_srgb(base);
                let base_a = f32::from(base.a) / 255.0;
                let out_l = l.apply(base_lch.l).clamp(0.0, 1.0);
                let out_c = c.apply(base_lch.c).max(0.0);
                let out_h = h.apply(base_lch.h);
                let out_a = alpha.apply(base_a).clamp(0.0, 1.0);
                let rgb = Oklch::new(out_l, out_c, out_h).to_srgb();
                ColorRgba::rgba(rgb.r, rgb.g, rgb.b, quantize_u8(f64::from(out_a)))
            }
        }
    }

    /// Applies an alpha multiplier (`0.0..=1.0`) to this color expression.
    #[inline]
    pub const fn alpha(self, factor: f32) -> Self {
        let factor = sanitize_alpha(factor);
        match self {
            Self::Base(base) => Self::Alpha { base, alpha: factor },
            Self::Alpha { base, alpha } => Self::Alpha {
                base,
                alpha: sanitize_alpha(alpha) * factor,
            },
            Self::MixOklab { a, b, ratio_a } => Self::MixAlpha {
                a,
                b,
                ratio_a,
                oklab: true,
                alpha: factor,
            },
            Self::MixSrgb { a, b, ratio_a } => Self::MixAlpha {
                a,
                b,
                ratio_a,
                oklab: false,
                alpha: factor,
            },
            Self::MixAlpha {
                a,
                b,
                ratio_a,
                oklab,
                alpha,
            } => Self::MixAlpha {
                a,
                b,
                ratio_a,
                oklab,
                alpha: sanitize_alpha(alpha) * factor,
            },
            Self::RelativeOklch {
                origin,
                l,
                c,
                h,
                alpha,
            } => Self::RelativeOklch {
                origin,
                l,
                c,
                h,
                alpha: ChannelOp {
                    scale: if alpha.scale.is_finite() {
                        alpha.scale * factor
                    } else {
                        0.0
                    },
                    offset: if alpha.offset.is_finite() {
                        alpha.offset * factor
                    } else {
                        0.0
                    },
                },
            },
        }
    }

    #[inline]
    const fn mix_with(self, other: ColorRef, ratio_a: f32, oklab: bool) -> Self {
        let a = match self {
            Self::Base(r)
            | Self::Alpha { base: r, .. }
            | Self::MixOklab { a: r, .. }
            | Self::MixSrgb { a: r, .. }
            | Self::MixAlpha { a: r, .. }
            | Self::RelativeOklch { origin: r, .. } => r,
        };
        if oklab {
            Self::MixOklab { a, b: other, ratio_a }
        } else {
            Self::MixSrgb { a, b: other, ratio_a }
        }
    }

    /// Mixes the base color reference of `self` with `other` in perceptual OKLab space.
    #[inline]
    pub const fn mix(self, other: ColorRef, ratio_a: f32) -> Self {
        self.mix_with(other, ratio_a, true)
    }

    /// Mixes the base color reference of `self` with `other` in sRGB space.
    #[inline]
    pub const fn mix_srgb(self, other: ColorRef, ratio_a: f32) -> Self {
        self.mix_with(other, ratio_a, false)
    }
}

/// Conversions accepted by color-token resolution APIs such as `use_token(...)`.
pub trait IntoColorExpr {
    /// Converts `self` into a [`ColorExpr`].
    fn into_color_expr(self) -> ColorExpr;
}

impl IntoColorExpr for ColorExpr {
    #[inline]
    fn into_color_expr(self) -> ColorExpr {
        self
    }
}

impl IntoColorExpr for ColorRef {
    #[inline]
    fn into_color_expr(self) -> ColorExpr {
        ColorExpr::Base(self)
    }
}

impl IntoColorExpr for SemanticColor {
    #[inline]
    fn into_color_expr(self) -> ColorExpr {
        ColorExpr::Base(ColorRef::Semantic(self))
    }
}

impl IntoColorExpr for ColorRgba {
    #[inline]
    fn into_color_expr(self) -> ColorExpr {
        ColorExpr::Base(ColorRef::Fixed(self))
    }
}

impl From<ColorRgba> for ColorExpr {
    #[inline]
    fn from(color: ColorRgba) -> Self {
        Self::Base(ColorRef::Fixed(color))
    }
}

impl From<ColorRef> for ColorExpr {
    #[inline]
    fn from(r: ColorRef) -> Self {
        Self::Base(r)
    }
}

/// Composable zero-allocation length expression (`Copy`, zero heap allocations).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LengthExpr {
    /// Fixed logical pixels (`px`).
    Px(f32),
    /// Percentage (`0.0..=100.0`).
    Pct(f32),
    /// Root `rem` units scaled by `theme.text_size(Base).0 * env.text_scale`.
    Rem(f32),
    /// Spacing scale step (`step * theme.spacing_unit * env.density_scale`).
    SpaceStep(f32),
    /// Built-in semantic corner radius token.
    Radius(SemanticRadius),
    /// Built-in semantic text-size token scaled by `env.text_scale`.
    TextSize(SemanticTextSize),
    /// OS safe-area inset for `SafeAreaEdge` (`env(safe-area-inset-*)`).
    SafeArea(SafeAreaEdge),
    /// Visible soft-keyboard bottom inset (`pb-kb`).
    KeyboardBottom,
    /// Single physical pixel hairline (`1.0 / env.dpr`, clamped to `0.25..=1.0`).
    Hairline,
    /// User-defined custom length token with compile-time pixel fallback.
    Custom {
        /// Stable 64-bit token identifier (`TokenId::of(...)`).
        id: TokenId,
        /// Fallback pixel length when `id` is absent or not a length token.
        fallback_px: f32,
    },
    /// Safe-area inset plus an additional pixel offset (`calc(env(safe-area-inset-*) + offset)`).
    CalcAdd {
        /// Safe-area edge forming the dynamic base inset.
        base_safe: SafeAreaEdge,
        /// Additional logical pixel offset added to the safe-area inset.
        offset_px: f32,
    },
}

impl LengthExpr {
    /// Returns `true` when resolution depends on [`ThemeValues`] or [`StyleEnv`].
    #[inline]
    pub const fn is_theme_dependent(&self) -> bool {
        !matches!(self, Self::Px(_) | Self::Pct(_))
    }

    /// Resolves this length expression to logical pixels against `theme` and `env` with zero heap
    /// allocations.
    #[inline]
    pub fn resolve_px(&self, theme: &ThemeValues, env: &StyleEnv) -> f32 {
        match *self {
            Self::Px(v) | Self::Pct(v) => sanitize_finite(v),
            Self::Rem(v) => {
                let base_px = sanitize_finite(theme.text_size(SemanticTextSize::Base).0).max(1.0);
                sanitize_finite(sanitize_finite(v) * base_px * env.sanitized_text_scale())
            }
            Self::SpaceStep(step) => {
                let unit = sanitize_finite(theme.spacing_unit).max(0.0);
                sanitize_finite(sanitize_finite(step) * unit * env.sanitized_density_scale())
            }
            Self::Radius(r) => sanitize_finite(theme.radius(r)).max(0.0),
            Self::TextSize(ts) => {
                let base = sanitize_finite(theme.text_size(ts).0).max(1.0);
                sanitize_finite(base * env.sanitized_text_scale())
            }
            Self::SafeArea(edge) => env.safe_inset(edge),
            Self::KeyboardBottom => env.sanitized_keyboard_bottom(),
            Self::Hairline => env.hairline_px(),
            Self::Custom { id, fallback_px } => theme
                .custom_length(id)
                .map_or_else(|| sanitize_finite(fallback_px), sanitize_finite),
            Self::CalcAdd {
                base_safe,
                offset_px,
            } => sanitize_finite(env.safe_inset(base_safe) + sanitize_finite(offset_px)).max(0.0),
        }
    }

    /// Resolves this length expression into a layout [`Dimension`] (`Pct` → `Dimension::Percent`,
    /// all other variants → `Dimension::Points`).
    #[inline]
    pub fn resolve_dimension(&self, theme: &ThemeValues, env: &StyleEnv) -> Dimension {
        match *self {
            Self::Pct(v) => Dimension::Percent(sanitize_finite(v)),
            _ => Dimension::Points(self.resolve_px(theme, env)),
        }
    }
}

#[inline]
const fn sanitize_alpha(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[inline]
fn sanitize_finite(v: f32) -> f32 {
    crate::TypedStyle::sanitize(v)
}
