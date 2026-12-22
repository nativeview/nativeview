//! Compile-time CSS `@theme` / `@variant` / `:root` / `.dark` / `[data-theme="..."]` parser.

pub(crate) mod color_expr;
mod parser;
mod property;
mod relative_color;
mod scanner;
pub(crate) mod value;

use crate::error::CssParseError;
use crate::span::ByteSpan;

pub use color_expr::parse_color_expr;
pub use nativeview_abi::Polarity;
pub use parser::parse_css_theme;

/// Maximum nesting depth for CSS rule blocks, `var()`, `light-dark()`, and `color-mix()`.
pub(crate) const MAX_CSS_NESTING_DEPTH: usize = 64;

/// Parsed CSS theme stylesheet produced by [`parse_css_theme`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CssThemeSheet {
    /// `@import "..."` paths encountered in the stylesheet.
    pub imports: Vec<String>,
    /// `@custom-variant <name> (...);` declarations encountered in the stylesheet.
    pub custom_variants: Vec<CustomVariantDecl>,
    /// `@property --name { syntax; inherits; initial-value; }` typed custom-property rules.
    pub properties: Vec<CssPropertyRule>,
    /// Top-level theme rules (`@theme`, `:root`, `.dark`, `[data-theme="..."]`,
    /// `[data-skin="..."]`, `[data-polarity="..."]`, `@layer theme`, `@variant ...`).
    pub rules: Vec<ThemeRule>,
}

/// Validated CSS `@property` `syntax` descriptor (CSS Properties and Values API Level 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CssPropertySyntax {
    /// `"*"` — universal syntax accepting any token stream.
    Universal,
    /// `"<color>"` — CSS color value.
    Color,
    /// `"<length>"` — CSS length value.
    Length,
    /// `"<number>"` — unitless real number.
    Number,
    /// `"<integer>"` — signed integer.
    Integer,
    /// `"<percentage>"` — percentage value.
    Percentage,
    /// `"<length-percentage>"` — length or percentage.
    LengthPercentage,
    /// `"<angle>"` — angle (`deg`, `rad`, `grad`, `turn`).
    Angle,
    /// `"<time>"` — duration (`s`, `ms`).
    Time,
    /// `"<custom-ident>"` — CSS identifier keyword.
    CustomIdent,
}

impl CssPropertySyntax {
    /// Parses a CSS `@property` `syntax` string literal content (without surrounding quotes).
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "*" => Some(Self::Universal),
            "<color>" => Some(Self::Color),
            "<length>" => Some(Self::Length),
            "<number>" => Some(Self::Number),
            "<integer>" => Some(Self::Integer),
            "<percentage>" => Some(Self::Percentage),
            "<length-percentage>" => Some(Self::LengthPercentage),
            "<angle>" => Some(Self::Angle),
            "<time>" => Some(Self::Time),
            "<custom-ident>" => Some(Self::CustomIdent),
            _ => None,
        }
    }

    /// Canonical CSS syntax string (for example `"<color>"` or `"*"`).
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Universal => "*",
            Self::Color => "<color>",
            Self::Length => "<length>",
            Self::Number => "<number>",
            Self::Integer => "<integer>",
            Self::Percentage => "<percentage>",
            Self::LengthPercentage => "<length-percentage>",
            Self::Angle => "<angle>",
            Self::Time => "<time>",
            Self::CustomIdent => "<custom-ident>",
        }
    }
}

/// Parsed CSS `@property --name { syntax: "..."; inherits: true|false; initial-value: ...; }` rule.
#[derive(Debug, Clone, PartialEq)]
pub struct CssPropertyRule {
    /// Custom property name including the leading `--`.
    pub name: String,
    /// Validated syntax descriptor.
    pub syntax: CssPropertySyntax,
    /// Whether the property inherits down the tree (`inherits: true|false`).
    pub inherits: bool,
    /// Parsed initial value (always `Some` when `syntax != CssPropertySyntax::Universal`).
    pub initial_value: Option<CssValue>,
    /// Raw trimmed `initial-value` text for CSS emission and runtime inspection.
    pub initial_raw: Option<String>,
    /// Byte span covering the `@property` rule.
    pub span: ByteSpan,
}

/// A `@custom-variant <name> <selector>;` directive (common in Tailwind CSS v4 / shadcn themes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomVariantDecl {
    /// Variant name (for example `"dark"`).
    pub name: String,
    /// Raw selector or condition body (for example `"(&:is(.dark *))"`).
    pub condition: String,
    /// Byte span of the directive.
    pub span: ByteSpan,
}

/// One scoped CSS block containing custom property declarations and/or nested theme rules.
#[derive(Debug, Clone, PartialEq)]
pub struct ThemeRule {
    /// Scope introducing this rule block.
    pub scope: ThemeScope,
    /// Declarations directly inside this block.
    pub declarations: Vec<ThemeDecl>,
    /// Nested scoped blocks (for example `@variant dark { ... }` inside `@layer theme` or `:root`).
    pub nested: Vec<ThemeRule>,
    /// Byte span covering the entire rule block.
    pub span: ByteSpan,
}

/// Selector or at-rule scope for a [`ThemeRule`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThemeScope {
    /// `@theme { ... }` or `@theme inline { ... }`.
    Theme {
        /// `true` for `@theme inline { ... }`.
        inline: bool,
    },
    /// `:root { ... }`.
    Root,
    /// `.light { ... }` (or `:root.light { ... }`).
    LightClass,
    /// `.dark { ... }` (or `:root.dark { ... }`).
    DarkClass,
    /// `[data-theme="<name>"] { ... }` (or `:root[data-theme="<name>"]`).
    DataTheme(String),
    /// Multi-axis skin/polarity selector (e.g. `[data-skin="editorial"]`,
    /// `[data-skin="editorial"].dark`, `[data-skin="editorial"][data-polarity="high-contrast-dark"]`,
    /// `[data-polarity="high-contrast-light"]`).
    Axis {
        /// Optional skin identifier from `[data-skin="..."]` (or `[data-theme="..."]` when combined
        /// with a polarity selector).
        skin: Option<String>,
        /// Optional explicit polarity axis value.
        polarity: Option<Polarity>,
    },
    /// `@layer theme { ... }`.
    LayerTheme,
    /// `@variant <name> { ... }` (for example `light`, `dark`, or a custom theme name).
    Variant(String),
    /// Comma-separated selector list combining multiple supported scopes (for example
    /// `.dark, [data-theme="dark"]`).
    SelectorList(Vec<ThemeScope>),
}

/// Custom property category inferred from its `--*` prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ThemePropKind {
    /// `--color-*` color token.
    Color,
    /// `--radius` or `--radius-*` corner radius token.
    Radius,
    /// `--spacing` or `--spacing-*` spacing scale token.
    Spacing,
    /// `--font-*` font family or typography token.
    Font,
    /// `--text-*` text scale token.
    Text,
    /// `--shadow` or `--shadow-*` shadow token.
    Shadow,
    /// Any other `--*` custom property (for example shadcn `--background`, `--primary`).
    Custom,
    /// Standard non-custom CSS property (for example `color-scheme`).
    Standard,
}

impl ThemePropKind {
    /// Classifies a CSS property name into a [`ThemePropKind`].
    pub fn classify(name: &str) -> Self {
        if !name.starts_with("--") {
            return Self::Standard;
        }
        if name.starts_with("--color-") {
            Self::Color
        } else if name == "--radius" || name.starts_with("--radius-") {
            Self::Radius
        } else if name == "--spacing" || name.starts_with("--spacing-") {
            Self::Spacing
        } else if name.starts_with("--font-") {
            Self::Font
        } else if name.starts_with("--text-") {
            Self::Text
        } else if name == "--shadow" || name.starts_with("--shadow-") {
            Self::Shadow
        } else {
            Self::Custom
        }
    }
}

/// One CSS property declaration inside a [`ThemeRule`].
#[derive(Debug, Clone, PartialEq)]
pub struct ThemeDecl {
    /// Full CSS property name (for example `"--color-primary"` or `"--radius"`).
    pub name: String,
    /// Inferred property category.
    pub kind: ThemePropKind,
    /// Parsed structured CSS value.
    pub value: CssValue,
    /// Byte span covering the declaration from property name through value.
    pub span: ByteSpan,
}

/// Parsed CSS property value inside a theme declaration.
#[derive(Debug, Clone, PartialEq)]
pub enum CssValue {
    /// Color expression (`#hex`, `rgb()`, `rgba()`, `hsl()`, `oklch()`, `oklab()`, `light-dark()`,
    /// `color-mix()`).
    Color(CssColorExpr),
    /// CSS custom property reference `var(--name[, fallback])`.
    Var {
        /// Custom property name including the leading `--`.
        name: String,
        /// Optional parsed fallback value.
        fallback: Option<Box<CssValue>>,
    },
    /// Numeric length with unit (`px`, `rem`, `em`, `%`, etc.).
    Length(CssLength),
    /// `calc(...)` expression preserved as trimmed inner/full expression.
    Calc(String),
    /// Comma-separated font family stack (`"Inter", system-ui, sans-serif`).
    FontStack(Vec<String>),
    /// Unstructured value (for example multi-layer `--shadow-md` lists or keywords like `dark`).
    Raw(String),
}

/// 8-bit sRGBA color decoded from a CSS hex literal (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgba8 {
    /// Red channel `0..=255`.
    pub r: u8,
    /// Green channel `0..=255`.
    pub g: u8,
    /// Blue channel `0..=255`.
    pub b: u8,
    /// Alpha channel `0..=255`.
    pub a: u8,
}

impl Rgba8 {
    /// Creates a new [`Rgba8`].
    #[inline]
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }
}

/// Interpolation color space inside CSS `color-mix(in <space>, ...)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CssColorMixSpace {
    /// `oklch` perceptual polar color space.
    Oklch,
    /// `oklab` perceptual Cartesian color space.
    Oklab,
    /// `srgb` gamma-encoded RGB.
    Srgb,
    /// `srgb-linear` linear-light RGB.
    SrgbLinear,
    /// `display-p3` wide-gamut RGB.
    DisplayP3,
    /// `hsl` cylindrical RGB.
    Hsl,
}

/// Hue interpolation method for polar `color-mix` color spaces (`oklch`, `hsl`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HueInterpolation {
    /// `shorter hue` (CSS default).
    Shorter,
    /// `longer hue`.
    Longer,
    /// `increasing hue`.
    Increasing,
    /// `decreasing hue`.
    Decreasing,
}

/// One color stop inside a CSS `color-mix(...)` expression.
#[derive(Debug, Clone, PartialEq)]
pub struct ColorMixStop {
    /// Color expression for this stop.
    pub color: Box<CssColorExpr>,
    /// Optional mixing percentage (`0.0..=100.0`).
    pub percent: Option<f32>,
}

/// Channel keyword inside CSS Color 5 Relative Color Syntax `oklch(from ...)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OklchChannel {
    /// Origin perceptual lightness `l` (`0.0..=1.0`).
    L,
    /// Origin chroma `c` (`>= 0.0`).
    C,
    /// Origin hue `h` in degrees (`0.0..360.0`).
    H,
    /// Origin alpha `alpha` (`0.0..=1.0`).
    Alpha,
}

/// Expression for one output channel in CSS `oklch(from <origin> <l> <c> <h> [/ <alpha>])`.
#[derive(Debug, Clone, PartialEq)]
pub enum RelativeChannelExpr {
    /// Direct reference to an origin channel (`l`, `c`, `h`, or `alpha`).
    Channel(OklchChannel),
    /// Constant normalized value (`l`: `0..1`, `c`: `>= 0`, `h`: degrees, `alpha`: `0..1`).
    Literal(f32),
    /// Validated CSS math expression (`calc(...)`, `min(...)`, `max(...)`, `clamp(...)`) over
    /// origin channels `l`, `c`, `h`, `alpha`.
    Calc(String),
}

/// Structured CSS color expression.
#[derive(Debug, Clone, PartialEq)]
pub enum CssColorExpr {
    /// Hex color literal (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`).
    Hex(Rgba8),
    /// `rgb(...)` or `rgba(...)` with channels normalized to `0.0..=255.0` and optional alpha in
    /// `0.0..=1.0`.
    Rgb {
        /// Red channel (`0.0..=255.0`).
        r: f32,
        /// Green channel (`0.0..=255.0`).
        g: f32,
        /// Blue channel (`0.0..=255.0`).
        b: f32,
        /// Optional alpha (`0.0..=1.0`).
        alpha: Option<f32>,
    },
    /// `hsl(...)` or `hsla(...)` with hue in degrees, `s` and `l` as percentages (`0.0..=100.0`),
    /// and optional alpha in `0.0..=1.0`.
    Hsl {
        /// Hue angle in degrees.
        h: f32,
        /// Saturation percentage (`0.0..=100.0`).
        s: f32,
        /// Lightness percentage (`0.0..=100.0`).
        l: f32,
        /// Optional alpha (`0.0..=1.0`).
        alpha: Option<f32>,
    },
    /// `oklch(L C H [/ alpha])` with `L` normalized to `0.0..=1.0`, chroma `C`, hue in degrees,
    /// and optional alpha in `0.0..=1.0`.
    Oklch {
        /// Lightness (`0.0..=1.0`).
        l: f32,
        /// Chroma (`>= 0.0`).
        c: f32,
        /// Hue angle in degrees (0.0 when `none`).
        h: f32,
        /// Optional alpha (`0.0..=1.0`).
        alpha: Option<f32>,
    },
    /// `oklch(from <origin> <l> <c> <h> [/ <alpha>])` CSS Color 5 relative color expression.
    RelativeOklch {
        /// Origin color converted to OKLCH `(l, c, h)` + `alpha`.
        origin: Box<CssColorExpr>,
        /// Lightness channel expression (`0.0..=1.0`).
        l: RelativeChannelExpr,
        /// Chroma channel expression (`>= 0.0`).
        c: RelativeChannelExpr,
        /// Hue angle expression in degrees.
        h: RelativeChannelExpr,
        /// Optional alpha expression (`0.0..=1.0`); `None` preserves origin `alpha`.
        alpha: Option<RelativeChannelExpr>,
    },
    /// `oklab(L a b [/ alpha])` with `L` normalized to `0.0..=1.0` and optional alpha in `0.0..=1.0`.
    Oklab {
        /// Lightness (`0.0..=1.0`).
        l: f32,
        /// Green-red axis `a`.
        a: f32,
        /// Blue-yellow axis `b`.
        b: f32,
        /// Optional alpha (`0.0..=1.0`).
        alpha: Option<f32>,
    },
    /// `light-dark(<light>, <dark>)`.
    LightDark {
        /// Color used in light color scheme.
        light: Box<CssColorExpr>,
        /// Color used in dark color scheme.
        dark: Box<CssColorExpr>,
    },
    /// `color-mix(in <space> [<hue>], <first>, <second>)`.
    ColorMix {
        /// Interpolation color space.
        space: CssColorMixSpace,
        /// Optional explicit hue interpolation method.
        hue: Option<HueInterpolation>,
        /// First color stop.
        first: ColorMixStop,
        /// Second color stop.
        second: ColorMixStop,
    },
    /// `var(--name[, fallback])` used inside a color context (such as `light-dark` or `color-mix`).
    Var {
        /// Custom property name including leading `--`.
        name: String,
        /// Optional fallback value.
        fallback: Option<Box<CssValue>>,
    },
    /// CSS named color keyword (for example `transparent`, `white`, `black`, `currentcolor`).
    Named(String),
}

/// Numeric CSS length value with unit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CssLength {
    /// Numeric magnitude.
    pub value: f32,
    /// Unit suffix.
    pub unit: LengthUnit,
}

impl CssLength {
    /// Creates a new [`CssLength`].
    #[inline]
    pub const fn new(value: f32, unit: LengthUnit) -> Self {
        Self { value, unit }
    }
}

/// Supported CSS length units.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LengthUnit {
    /// `px` logical pixels.
    Px,
    /// `rem` root ems.
    Rem,
    /// `em` local ems.
    Em,
    /// `ch` character width (`0` advance measure).
    Ch,
    /// `%` percentage.
    Percent,
    /// `vw` viewport width percentage.
    Vw,
    /// `vh` viewport height percentage.
    Vh,
    /// `svw` small viewport width percentage.
    Svw,
    /// `svh` small viewport height percentage.
    Svh,
    /// `lvw` large viewport width percentage.
    Lvw,
    /// `lvh` large viewport height percentage.
    Lvh,
    /// `dvw` dynamic viewport width percentage.
    Dvw,
    /// `dvh` dynamic viewport height percentage.
    Dvh,
    /// `cqw` container query width percentage.
    Cqw,
    /// `cqh` container query height percentage.
    Cqh,
    /// `cqi` container query inline-size percentage.
    Cqi,
    /// `cqb` container query block-size percentage.
    Cqb,
    /// Unitless zero (`0`) or scalar ratio.
    Unitless,
}

/// Parses a single standalone CSS value string (primarily for testing and reuse).
pub fn parse_css_value(raw: &str, prop_kind: ThemePropKind) -> Result<CssValue, CssParseError> {
    value::parse_value(raw, raw, ByteSpan::new(0, raw.len()), prop_kind, 0)
}
