//! Semantic tokens, Tailwind palette ramps, arbitrary colors, custom var refs, and `/opacity` alpha.

use crate::classes::parse_util::{
    decode_tailwind_underscores, parse_strict_non_neg_f32, try_parse_custom_var_ref,
};
use crate::css::ColorExpr;
use crate::css::color_expr::parse_color_expr;
use crate::error::StyleSyntaxError;
use crate::span::ByteSpan;

/// Color specification parsed from `bg-*`, `text-*`, `border-*`, `outline-*`, or `ring-*`.
#[derive(Debug, Clone, PartialEq)]
pub struct ColorSpec {
    /// Base color value.
    pub color: ColorValue,
    /// Optional alpha modifier from `/80` or `/[0.45]`.
    pub alpha: Option<ColorAlpha>,
}

/// Alpha opacity modifier attached to a color utility via `/`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ColorAlpha {
    /// Percentage opacity `0.0..=100.0` (for example `/80` -> `80.0`).
    Percent(f32),
    /// Fractional opacity `0.0..=1.0` (for example `/[0.45]` -> `0.45`).
    Fraction(f32),
}

impl ColorAlpha {
    /// Returns the opacity normalized to `0.0..=1.0`.
    #[inline]
    pub const fn as_fraction(self) -> f32 {
        match self {
            Self::Percent(p) => p / 100.0,
            Self::Fraction(f) => f,
        }
    }
}

/// Parsed color target inside a [`ColorSpec`].
#[derive(Debug, Clone, PartialEq)]
pub enum ColorValue {
    /// Semantic design-system color token (`primary`, `surface-foreground`, `border-subtle`, ...).
    Semantic(SemanticColor),
    /// `transparent`
    Transparent,
    /// `white`
    White,
    /// `black`
    Black,
    /// `current` (`currentColor`)
    Current,
    /// `inherit`
    Inherit,
    /// Standard Tailwind CSS v4 palette ramp color (for example `slate-500`, `zinc-900`).
    Palette {
        /// Palette family (`slate`, `blue`, `emerald`, ...).
        family: PaletteFamily,
        /// Numeric shade step (`50`, `100`, ..., `950`).
        shade: PaletteShade,
    },
    /// Arbitrary CSS color literal (`bg-[#1e293b]`, `bg-[oklch(0.65_0.22_260)]`).
    Arbitrary(ColorExpr),
    /// Custom CSS variable reference (`bg-[--sidebar]`, `bg-(--sidebar)`, `bg-[var(--sidebar)]`).
    CustomVar(String),
}

/// Built-in semantic theme color tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SemanticColor {
    /// `background`
    Background,
    /// `foreground`
    Foreground,
    /// `surface`
    Surface,
    /// `surface-foreground`
    SurfaceForeground,
    /// `card`
    Card,
    /// `card-foreground`
    CardForeground,
    /// `popover`
    Popover,
    /// `popover-foreground`
    PopoverForeground,
    /// `sunken`
    Sunken,
    /// `muted`
    Muted,
    /// `muted-foreground`
    MutedForeground,
    /// `subtle`
    Subtle,
    /// `subtle-foreground`
    SubtleForeground,
    /// `primary`
    Primary,
    /// `primary-foreground`
    PrimaryForeground,
    /// `secondary`
    Secondary,
    /// `secondary-foreground`
    SecondaryForeground,
    /// `accent`
    Accent,
    /// `accent-foreground`
    AccentForeground,
    /// `destructive`
    Destructive,
    /// `destructive-foreground`
    DestructiveForeground,
    /// `destructive-subtle`
    DestructiveSubtle,
    /// `destructive-border`
    DestructiveBorder,
    /// `destructive-text`
    DestructiveText,
    /// `success`
    Success,
    /// `success-foreground`
    SuccessForeground,
    /// `success-subtle`
    SuccessSubtle,
    /// `success-border`
    SuccessBorder,
    /// `success-text`
    SuccessText,
    /// `warning`
    Warning,
    /// `warning-foreground`
    WarningForeground,
    /// `warning-subtle`
    WarningSubtle,
    /// `warning-border`
    WarningBorder,
    /// `warning-text`
    WarningText,
    /// `info`
    Info,
    /// `info-foreground`
    InfoForeground,
    /// `info-subtle`
    InfoSubtle,
    /// `info-border`
    InfoBorder,
    /// `info-text`
    InfoText,
    /// `border`
    Border,
    /// `border-subtle`
    BorderSubtle,
    /// `border-strong`
    BorderStrong,
    /// `input`
    Input,
    /// `ring`
    Ring,
}

impl SemanticColor {
    /// Parses a semantic color token name with zero allocations.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "background" => Some(Self::Background),
            "foreground" => Some(Self::Foreground),
            "surface" => Some(Self::Surface),
            "surface-foreground" => Some(Self::SurfaceForeground),
            "card" => Some(Self::Card),
            "card-foreground" => Some(Self::CardForeground),
            "popover" => Some(Self::Popover),
            "popover-foreground" => Some(Self::PopoverForeground),
            "sunken" => Some(Self::Sunken),
            "muted" => Some(Self::Muted),
            "muted-foreground" => Some(Self::MutedForeground),
            "subtle" => Some(Self::Subtle),
            "subtle-foreground" => Some(Self::SubtleForeground),
            "primary" => Some(Self::Primary),
            "primary-foreground" => Some(Self::PrimaryForeground),
            "secondary" => Some(Self::Secondary),
            "secondary-foreground" => Some(Self::SecondaryForeground),
            "accent" => Some(Self::Accent),
            "accent-foreground" => Some(Self::AccentForeground),
            "destructive" => Some(Self::Destructive),
            "destructive-foreground" => Some(Self::DestructiveForeground),
            "destructive-subtle" => Some(Self::DestructiveSubtle),
            "destructive-border" => Some(Self::DestructiveBorder),
            "destructive-text" => Some(Self::DestructiveText),
            "success" => Some(Self::Success),
            "success-foreground" => Some(Self::SuccessForeground),
            "success-subtle" => Some(Self::SuccessSubtle),
            "success-border" => Some(Self::SuccessBorder),
            "success-text" => Some(Self::SuccessText),
            "warning" => Some(Self::Warning),
            "warning-foreground" => Some(Self::WarningForeground),
            "warning-subtle" => Some(Self::WarningSubtle),
            "warning-border" => Some(Self::WarningBorder),
            "warning-text" => Some(Self::WarningText),
            "info" => Some(Self::Info),
            "info-foreground" => Some(Self::InfoForeground),
            "info-subtle" => Some(Self::InfoSubtle),
            "info-border" => Some(Self::InfoBorder),
            "info-text" => Some(Self::InfoText),
            "border" => Some(Self::Border),
            "border-subtle" => Some(Self::BorderSubtle),
            "border-strong" => Some(Self::BorderStrong),
            "input" => Some(Self::Input),
            "ring" => Some(Self::Ring),
            _ => None,
        }
    }
}

/// Standard Tailwind CSS v4 palette families.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PaletteFamily {
    /// `slate`
    Slate,
    /// `gray`
    Gray,
    /// `zinc`
    Zinc,
    /// `neutral`
    Neutral,
    /// `stone`
    Stone,
    /// `red`
    Red,
    /// `orange`
    Orange,
    /// `amber`
    Amber,
    /// `yellow`
    Yellow,
    /// `lime`
    Lime,
    /// `green`
    Green,
    /// `emerald`
    Emerald,
    /// `teal`
    Teal,
    /// `cyan`
    Cyan,
    /// `sky`
    Sky,
    /// `blue`
    Blue,
    /// `indigo`
    Indigo,
    /// `violet`
    Violet,
    /// `purple`
    Purple,
    /// `fuchsia`
    Fuchsia,
    /// `pink`
    Pink,
    /// `rose`
    Rose,
}

impl PaletteFamily {
    /// Parses a Tailwind palette family name with zero allocations.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "slate" => Some(Self::Slate),
            "gray" => Some(Self::Gray),
            "zinc" => Some(Self::Zinc),
            "neutral" => Some(Self::Neutral),
            "stone" => Some(Self::Stone),
            "red" => Some(Self::Red),
            "orange" => Some(Self::Orange),
            "amber" => Some(Self::Amber),
            "yellow" => Some(Self::Yellow),
            "lime" => Some(Self::Lime),
            "green" => Some(Self::Green),
            "emerald" => Some(Self::Emerald),
            "teal" => Some(Self::Teal),
            "cyan" => Some(Self::Cyan),
            "sky" => Some(Self::Sky),
            "blue" => Some(Self::Blue),
            "indigo" => Some(Self::Indigo),
            "violet" => Some(Self::Violet),
            "purple" => Some(Self::Purple),
            "fuchsia" => Some(Self::Fuchsia),
            "pink" => Some(Self::Pink),
            "rose" => Some(Self::Rose),
            _ => None,
        }
    }
}

/// Standard Tailwind palette shade step (`50` through `950`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PaletteShade {
    /// `50`
    S50 = 0,
    /// `100`
    S100 = 1,
    /// `200`
    S200 = 2,
    /// `300`
    S300 = 3,
    /// `400`
    S400 = 4,
    /// `500`
    S500 = 5,
    /// `600`
    S600 = 6,
    /// `700`
    S700 = 7,
    /// `800`
    S800 = 8,
    /// `900`
    S900 = 9,
    /// `950`
    S950 = 10,
}

impl PaletteShade {
    /// Parses a Tailwind shade string with zero allocations.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "50" => Some(Self::S50),
            "100" => Some(Self::S100),
            "200" => Some(Self::S200),
            "300" => Some(Self::S300),
            "400" => Some(Self::S400),
            "500" => Some(Self::S500),
            "600" => Some(Self::S600),
            "700" => Some(Self::S700),
            "800" => Some(Self::S800),
            "900" => Some(Self::S900),
            "950" => Some(Self::S950),
            _ => None,
        }
    }

    /// Returns the numeric shade value (`50`..=`950`).
    #[inline]
    pub const fn as_u16(self) -> u16 {
        match self {
            Self::S50 => 50,
            Self::S100 => 100,
            Self::S200 => 200,
            Self::S300 => 300,
            Self::S400 => 400,
            Self::S500 => 500,
            Self::S600 => 600,
            Self::S700 => 700,
            Self::S800 => 800,
            Self::S900 => 900,
            Self::S950 => 950,
        }
    }
}

/// Splits a color utility suffix into `(color_part, optional_alpha_part)` at the first top-level
/// `/` outside brackets, parentheses, and quoted strings.
pub(crate) fn split_color_alpha(raw: &str) -> (&str, Option<&str>) {
    let mut depth = 0usize;
    let mut quote: Option<u8> = None;
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                let next_len = raw
                    .get(i + 1..)
                    .and_then(|r| r.chars().next())
                    .map_or(0, char::len_utf8);
                i += 1 + next_len;
                continue;
            }
            if b == q {
                quote = None;
            }
        } else {
            match b {
                b'"' | b'\'' if depth > 0 => quote = Some(b),
                b'[' | b'(' => depth += 1,
                b']' | b')' => depth = depth.saturating_sub(1),
                b'/' if depth == 0 => return (&raw[..i], Some(&raw[i + 1..])),
                _ => {}
            }
        }
        i += 1;
    }
    (raw, None)
}

/// Parses an alpha modifier suffix (the part after `/`, e.g. `80`, `[0.45]`, `[45%]`).
pub(crate) fn parse_color_alpha(raw: &str, span: ByteSpan) -> Result<ColorAlpha, StyleSyntaxError> {
    if raw.is_empty() {
        return Err(StyleSyntaxError::new(span, "empty opacity modifier after `/`"));
    }
    if let Some(inner) = raw.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let t = inner.trim();
        if let Some(pct_raw) = t.strip_suffix('%') {
            if let Some(v) = parse_strict_non_neg_f32(pct_raw)
                && (0.0..=100.0).contains(&v)
            {
                return Ok(ColorAlpha::Percent(v));
            }
        } else if let Some(v) = parse_strict_non_neg_f32(t)
            && (0.0..=1.0).contains(&v)
        {
            return Ok(ColorAlpha::Fraction(v));
        }
        return Err(StyleSyntaxError::new(
            span,
            format!("invalid arbitrary alpha modifier `/{raw}` (expected `[0..=1]` or `[0%..=100%]`)"),
        ));
    }
    if let Some(v) = parse_strict_non_neg_f32(raw)
        && (0.0..=100.0).contains(&v)
    {
        return Ok(ColorAlpha::Percent(v));
    }
    Err(StyleSyntaxError::new(
        span,
        format!("invalid opacity modifier `/{raw}` (expected `0..=100` or `/[0.45]`)"),
    ))
}

/// Attempts to parse `raw` (the suffix after `bg-`, `text-`, `border-`, `outline-`, or `ring-`)
/// as a [`ColorSpec`].
///
/// Returns `Ok(None)` when the base token is not a recognized color (allowing the caller to fall
/// through to suggestions or other parsers), and `Err(...)` when the syntax clearly targeted an
/// arbitrary color/var/alpha that is malformed.
pub(crate) fn try_parse_color_spec(
    raw: &str,
    span: ByteSpan,
) -> Result<Option<ColorSpec>, StyleSyntaxError> {
    let (base, alpha_raw) = split_color_alpha(raw);
    if base.is_empty() {
        return Ok(None);
    }

    let color = match try_parse_color_value(base, span)? {
        Some(c) => c,
        None => return Ok(None),
    };

    let alpha = match alpha_raw {
        Some(a) => Some(parse_color_alpha(a, span)?),
        None => None,
    };

    Ok(Some(ColorSpec { color, alpha }))
}

/// Zero-alloc classifier for non-arbitrary, non-var color bases (`primary`, `white`, `slate-500`).
pub fn classify_static_color(base: &str) -> Option<ColorValue> {
    match base {
        "transparent" => return Some(ColorValue::Transparent),
        "white" => return Some(ColorValue::White),
        "black" => return Some(ColorValue::Black),
        "current" => return Some(ColorValue::Current),
        "inherit" => return Some(ColorValue::Inherit),
        _ => {}
    }
    if let Some(sem) = SemanticColor::parse(base) {
        return Some(ColorValue::Semantic(sem));
    }
    if let Some((fam_raw, shade_raw)) = base.rsplit_once('-')
        && let (Some(family), Some(shade)) =
            (PaletteFamily::parse(fam_raw), PaletteShade::parse(shade_raw))
    {
        return Some(ColorValue::Palette { family, shade });
    }
    None
}

fn try_parse_color_value(
    base: &str,
    span: ByteSpan,
) -> Result<Option<ColorValue>, StyleSyntaxError> {
    if let Some(static_color) = classify_static_color(base) {
        return Ok(Some(static_color));
    }

    // Custom property reference: `bg-(--sidebar)`, `bg-[--sidebar]`, `bg-[var(--sidebar)]`
    match try_parse_custom_var_ref(base) {
        Ok(Some(name)) => return Ok(Some(ColorValue::CustomVar(name))),
        Err(msg) => return Err(StyleSyntaxError::new(span, msg)),
        Ok(None) => {}
    }

    // Arbitrary color literal: `bg-[#1e293b]`, `bg-[oklch(0.65_0.22_260)]`
    if let Some(inner) = base.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let inner = inner.trim();
        if inner.is_empty() {
            return Err(StyleSyntaxError::new(span, "empty arbitrary color `[]`"));
        }
        let css_raw = decode_tailwind_underscores(inner.strip_prefix("color:").unwrap_or(inner));
        let expr = parse_color_expr(&css_raw).map_err(|e| {
            StyleSyntaxError::new(span, format!("invalid arbitrary color `[{inner}]`: {}", e.message))
        })?;
        return Ok(Some(ColorValue::Arbitrary(expr)));
    }

    Ok(None)
}

/// Returns `true` when an arbitrary bracket payload `[...]` looks like a CSS color rather than a
/// numeric length (used to disambiguate `text-[...]` and `border-[...]`).
pub(crate) fn looks_like_arbitrary_color(inner: &str) -> bool {
    let t = inner.trim();
    t.starts_with('#')
        || t.starts_with("--")
        || t.starts_with("color:")
        || t.starts_with("var(")
        || starts_with_ci(t, "rgb(")
        || starts_with_ci(t, "rgba(")
        || starts_with_ci(t, "hsl(")
        || starts_with_ci(t, "hsla(")
        || starts_with_ci(t, "oklch(")
        || starts_with_ci(t, "oklab(")
        || starts_with_ci(t, "light-dark(")
        || starts_with_ci(t, "color-mix(")
}

fn starts_with_ci(s: &str, prefix: &str) -> bool {
    s.get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}
