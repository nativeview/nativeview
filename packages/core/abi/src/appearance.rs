//! Canonical cross-crate appearance primitives (`ColorScheme` and `ContrastLevel`).
//!
//! All core, backend, framework, module, and host crates share these single canonical
//! `#[repr(u8)]` types. Non-zero discriminants on [`ColorScheme`] enable niche-optimized
//! `Option<ColorScheme>` (`size_of == 1`, `None == 0`, `Some(Light) == 1`, `Some(Dark) == 2`)
//! so "follow system / unspecified" is represented explicitly and never silently coerced to light.

use core::mem::{align_of, size_of};

use nativeview_abi_macros::ReprEnum;

/// Canonical light/dark color scheme (`Light = 1`, `Dark = 2`).
///
/// Use `Option<ColorScheme>` where "unspecified / follow system" is meaningful (`0` on the wire).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, ReprEnum)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum ColorScheme {
    /// Light appearance theme (`1`).
    Light = 1,
    /// Dark appearance theme (`2`).
    Dark = 2,
}

impl ColorScheme {
    /// Encodes `Option<ColorScheme>` into its canonical ABI byte (`0 = None`, `1 = Light`, `2 = Dark`).
    #[inline]
    pub const fn opt_to_u8(scheme: Option<Self>) -> u8 {
        match scheme {
            None => 0,
            Some(s) => s as u8,
        }
    }

    /// Decodes a canonical ABI byte (`0 => Ok(None)`, `1 => Ok(Some(Light))`, `2 => Ok(Some(Dark))`).
    #[inline]
    pub const fn opt_from_u8(raw: u8) -> Result<Option<Self>, u8> {
        if raw == 0 {
            Ok(None)
        } else {
            match Self::try_from_u8(raw) {
                Some(scheme) => Ok(Some(scheme)),
                None => Err(raw),
            }
        }
    }

    /// Returns `true` if this color scheme is [`ColorScheme::Dark`].
    #[inline]
    pub const fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }

    /// Returns `true` if this color scheme is [`ColorScheme::Light`].
    #[inline]
    pub const fn is_light(self) -> bool {
        matches!(self, Self::Light)
    }

    /// Canonical lowercase keyword (`"light"` / `"dark"`).
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    /// Parses [`Self::as_str`] (ASCII case-insensitive, trimmed).
    ///
    /// ```
    /// use nativeview_abi::ColorScheme;
    /// assert_eq!(ColorScheme::parse(" Dark "), Some(ColorScheme::Dark));
    /// assert_eq!(ColorScheme::parse("sepia"), None);
    /// ```
    pub fn parse(raw: &str) -> Option<Self> {
        let raw = raw.trim();
        Self::ALL.into_iter().find(|s| s.as_str().eq_ignore_ascii_case(raw))
    }
}

/// Canonical display contrast accessibility preference (`Standard = 0`, `High = 1`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, ReprEnum)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum ContrastLevel {
    /// Default standard contrast (`0`).
    #[default]
    Standard = 0,
    /// Increased / high contrast preference (`1`).
    High = 1,
}

impl ContrastLevel {
    /// Returns `true` if this contrast level is [`ContrastLevel::High`].
    #[inline]
    pub const fn is_high(self) -> bool {
        matches!(self, Self::High)
    }
}

/// Combined appearance polarity (`ColorScheme × ContrastLevel`).
///
/// Shared across `nativeview-style-syntax`, `nativeview-style`, `nativeview-ui`, and hosts so
/// multi-axis theming (`Skin × Polarity`) uses one canonical discriminant order.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, ReprEnum)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum Polarity {
    /// Standard-contrast light mode (`0`).
    #[default]
    Light = 0,
    /// Standard-contrast dark mode (`1`).
    Dark = 1,
    /// High-contrast light mode (`2`).
    HighContrastLight = 2,
    /// High-contrast dark mode (`3`).
    HighContrastDark = 3,
}

impl Polarity {
    /// Dense index into per-polarity tables (the order of [`Self::ALL`]).
    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// Combines a [`ColorScheme`] and [`ContrastLevel`] into a [`Polarity`].
    #[inline]
    pub const fn new(scheme: ColorScheme, contrast: ContrastLevel) -> Self {
        match (scheme, contrast) {
            (ColorScheme::Light, ContrastLevel::Standard) => Self::Light,
            (ColorScheme::Dark, ContrastLevel::Standard) => Self::Dark,
            (ColorScheme::Light, ContrastLevel::High) => Self::HighContrastLight,
            (ColorScheme::Dark, ContrastLevel::High) => Self::HighContrastDark,
        }
    }

    /// Returns the underlying light or dark [`ColorScheme`].
    #[inline]
    pub const fn scheme(self) -> ColorScheme {
        [
            ColorScheme::Light,
            ColorScheme::Dark,
            ColorScheme::Light,
            ColorScheme::Dark,
        ][self as usize]
    }

    /// Returns the underlying [`ContrastLevel`].
    #[inline]
    pub const fn contrast(self) -> ContrastLevel {
        [
            ContrastLevel::Standard,
            ContrastLevel::Standard,
            ContrastLevel::High,
            ContrastLevel::High,
        ][self as usize]
    }

    /// Returns `true` for dark and high-contrast dark modes.
    #[inline]
    pub const fn is_dark(self) -> bool {
        matches!(self, Self::Dark | Self::HighContrastDark)
    }

    /// Returns `true` for high-contrast light and dark modes.
    #[inline]
    pub const fn is_high_contrast(self) -> bool {
        matches!(self, Self::HighContrastLight | Self::HighContrastDark)
    }

    /// Canonical lowercase kebab-case identifier (`"light"`, `"dark"`, `"high-contrast-light"`,
    /// `"high-contrast-dark"`).
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::HighContrastLight => "high-contrast-light",
            Self::HighContrastDark => "high-contrast-dark",
        }
    }

    /// Parses a case-insensitive polarity token (`"light"`, `"dark"`, `"high-contrast-light"`,
    /// `"hc-light"`, `"high-contrast-dark"`, `"hc-dark"`).
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("light") {
            Some(Self::Light)
        } else if s.eq_ignore_ascii_case("dark") {
            Some(Self::Dark)
        } else if s.eq_ignore_ascii_case("high-contrast-light")
            || s.eq_ignore_ascii_case("hc-light")
        {
            Some(Self::HighContrastLight)
        } else if s.eq_ignore_ascii_case("high-contrast-dark")
            || s.eq_ignore_ascii_case("hc-dark")
        {
            Some(Self::HighContrastDark)
        } else {
            None
        }
    }
}

/// Coarse client device/network capability tier derived from HTTP Client Hints or runtime probing.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum DeviceTier {
    /// Save-Data, slow/high-latency network, or low-memory (`<= 2 GiB`) client.
    Constrained = 0,
    /// Balanced default capability tier when signals are mixed or absent.
    #[default]
    Standard = 1,
    /// Fast network (`4g` or `>= 5 Mbps`, `RTT < 100 ms`) with ample memory (`>= 4 GiB`).
    High = 2,
}

impl DeviceTier {
    /// Returns the canonical lowercase string token (`"constrained"`, `"standard"`, or `"high"`).
    #[inline]
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Constrained => "constrained",
            Self::Standard => "standard",
            Self::High => "high",
        }
    }

    /// Parses a case-insensitive [`DeviceTier`] token (`"constrained"`, `"standard"`, `"high"`).
    #[inline]
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("constrained") {
            Some(Self::Constrained)
        } else if trimmed.eq_ignore_ascii_case("standard") {
            Some(Self::Standard)
        } else if trimmed.eq_ignore_ascii_case("high") {
            Some(Self::High)
        } else {
            None
        }
    }
}

/// Validated CSS `@property` `syntax` descriptor (CSS Properties and Values API Level 1).
///
/// Single-sourced across `nativeview-style-syntax`, `nativeview-style-macros`, and `nativeview-style`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, ReprEnum)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum CssPropertySyntax {
    /// `"*"` — universal syntax accepting any safe token stream.
    Universal = 0,
    /// `"<color>"` — CSS color value.
    Color = 1,
    /// `"<length>"` — CSS absolute length value.
    Length = 2,
    /// `"<number>"` — unitless real number.
    Number = 3,
    /// `"<integer>"` — signed integer.
    Integer = 4,
    /// `"<percentage>"` — percentage value.
    Percentage = 5,
    /// `"<length-percentage>"` — absolute length or percentage.
    LengthPercentage = 6,
    /// `"<angle>"` — angle (`deg`, `rad`, `grad`, `turn`).
    Angle = 7,
    /// `"<time>"` — duration (`s`, `ms`).
    Time = 8,
    /// `"<custom-ident>"` — CSS identifier keyword.
    CustomIdent = 9,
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

const _: () = {
    assert!(size_of::<ColorScheme>() == 1);
    assert!(align_of::<ColorScheme>() == 1);
    assert!(size_of::<Option<ColorScheme>>() == 1);
    assert!(align_of::<Option<ColorScheme>>() == 1);
    assert!(size_of::<ContrastLevel>() == 1);
    assert!(align_of::<ContrastLevel>() == 1);
    assert!(size_of::<Polarity>() == 1);
    assert!(align_of::<Polarity>() == 1);
    assert!(size_of::<DeviceTier>() == 1);
    assert!(align_of::<DeviceTier>() == 1);
    assert!(size_of::<CssPropertySyntax>() == 1);
    assert!(align_of::<CssPropertySyntax>() == 1);
};
