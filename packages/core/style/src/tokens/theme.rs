//! Resolved theme token tables ([`ThemeValues`]) and partial subtree overrides ([`ThemeOverride`]).

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};

use nativeview_abi::{ColorRgba, Polarity};
use nativeview_store::Rgba;
use nativeview_tables::tables::BoxShadow;

use crate::color::{best_foreground, Oklch};

use super::{SemanticColor, SemanticRadius, SemanticShadow, SemanticTextSize, TokenId, TokenValue};

/// Monotonic epoch allocator for overridden [`ThemeValues`] instances so distinct overrides never
/// collide in [`crate::ThemeStyleCache`]. Built-in presets reserve epochs `1..=4`.
static NEXT_THEME_EPOCH: AtomicU64 = AtomicU64::new(16);

const DEFAULT_FONT_SANS: &str = "system-ui, -apple-system, BlinkMacSystemFont, \"SF Pro Text\", \"Segoe UI\", Roboto, \"Helvetica Neue\", sans-serif";
const DEFAULT_FONT_SERIF: &str = "\"Iowan Old Style\", \"Charter\", \"Georgia\", \"Times New Roman\", ui-serif, serif";
const DEFAULT_FONT_MONO: &str = "\"JetBrains Mono\", \"Geist Mono\", ui-monospace, \"SF Mono\", Menlo, Consolas, monospace";

/// Default Tailwind v4 typography scale `(font_size_px, line_height_ratio)`.
pub const DEFAULT_TEXT_SIZES: [(f32, f32); SemanticTextSize::COUNT] = [
    (12.0, 16.0 / 12.0), // Xs
    (14.0, 20.0 / 14.0), // Sm
    (16.0, 24.0 / 16.0), // Base
    (18.0, 28.0 / 18.0), // Lg
    (20.0, 28.0 / 20.0), // Xl
    (24.0, 32.0 / 24.0), // Xl2
    (30.0, 36.0 / 30.0), // Xl3
    (36.0, 40.0 / 36.0), // Xl4
];

/// Derives the 9 semantic corner-radius steps from a single `base_radius` (default `8.0`).
///
/// Steps remain strictly non-decreasing (`None <= Xs <= Sm <= Md <= Lg <= Xl <= Xl2 <= Xl3 <= Full`)
/// for every `base_radius >= 0.0`, including sharp `0.0` themes.
#[inline]
pub const fn radii_from_base(base_radius: f32) -> [f32; SemanticRadius::COUNT] {
    const FULL: f32 = 9999.0;
    let base = if base_radius.is_finite() && base_radius >= 0.0 {
        if base_radius > FULL { FULL } else { base_radius }
    } else {
        8.0
    };
    let xs = if base >= 8.0 { base - 6.0 } else { base * 0.25 };
    let sm = if base >= 8.0 { base - 4.0 } else { base * 0.5 };
    let md = if base >= 8.0 { base - 2.0 } else { base * 0.75 };
    let xl = if base + 4.0 > FULL { FULL } else { base + 4.0 };
    let xl2 = if base + 8.0 > FULL { FULL } else { base + 8.0 };
    let xl3 = if base + 16.0 > FULL { FULL } else { base + 16.0 };
    [
        0.0,  // None
        xs,   // Xs (2.0 for base 8.0)
        sm,   // Sm (4.0)
        md,   // Md (6.0)
        base, // Lg (8.0)
        xl,   // Xl (12.0)
        xl2,  // Xl2 (16.0)
        xl3,  // Xl3 (24.0)
        FULL, // Full
    ]
}

fn default_shadows(is_dark: bool) -> [Arc<[BoxShadow]>; SemanticShadow::COUNT] {
    static LIGHT_SHADOWS: LazyLock<[Arc<[BoxShadow]>; SemanticShadow::COUNT]> =
        LazyLock::new(|| build_shadow_set(false));
    static DARK_SHADOWS: LazyLock<[Arc<[BoxShadow]>; SemanticShadow::COUNT]> =
        LazyLock::new(|| build_shadow_set(true));
    let src = if is_dark { &*DARK_SHADOWS } else { &*LIGHT_SHADOWS };
    core::array::from_fn(|i| Arc::clone(&src[i]))
}

fn build_shadow_set(is_dark: bool) -> [Arc<[BoxShadow]>; SemanticShadow::COUNT] {
    let a = |light: u8, dark: u8| -> Rgba {
        Rgba::new(0, 0, 0, if is_dark { dark } else { light })
    };
    [
        Arc::from([]),
        Arc::from([BoxShadow::new(0.0, 1.0, 2.0, a(14, 56))]),
        Arc::from([
            BoxShadow::new(0.0, 1.0, 3.0, a(24, 72)),
            BoxShadow::new(0.0, 1.0, 2.0, a(16, 48)),
        ]),
        Arc::from([
            BoxShadow::new(0.0, 4.0, 6.0, a(26, 84)),
            BoxShadow::new(0.0, 2.0, 4.0, a(16, 56)),
        ]),
        Arc::from([
            BoxShadow::new(0.0, 10.0, 15.0, a(28, 96)),
            BoxShadow::new(0.0, 4.0, 6.0, a(18, 64)),
        ]),
        Arc::from([
            BoxShadow::new(0.0, 20.0, 25.0, a(32, 112)),
            BoxShadow::new(0.0, 8.0, 10.0, a(20, 72)),
        ]),
    ]
}

const DARK_INK: ColorRgba = Oklch::new(0.141, 0.005, 260.0).to_srgb();

const fn oklch(l: f32, c: f32, h: f32) -> ColorRgba {
    Oklch::new(l, c, h).to_srgb()
}

const fn build_light_colors(hc: bool) -> [ColorRgba; SemanticColor::COUNT] {
    let bg = if hc { ColorRgba::WHITE } else { oklch(0.985, 0.003, 260.0) };
    let fg = if hc { ColorRgba::BLACK } else { oklch(0.16, 0.01, 260.0) };
    let surface = ColorRgba::WHITE;
    let card = ColorRgba::WHITE;
    let popover = ColorRgba::WHITE;
    let sunken = if hc { oklch(0.95, 0.003, 260.0) } else { oklch(0.96, 0.004, 260.0) };
    let muted = if hc { oklch(0.94, 0.004, 260.0) } else { oklch(0.95, 0.005, 260.0) };
    let muted_fg = if hc { oklch(0.28, 0.01, 260.0) } else { oklch(0.45, 0.012, 260.0) };
    let subtle = if hc { oklch(0.93, 0.005, 260.0) } else { oklch(0.94, 0.006, 260.0) };
    let subtle_fg = if hc { ColorRgba::BLACK } else { oklch(0.24, 0.01, 260.0) };

    let primary = if hc { oklch(0.38, 0.21, 264.0) } else { oklch(0.49, 0.21, 264.0) };
    let primary_fg = best_foreground(primary, ColorRgba::WHITE, DARK_INK);
    let secondary = if hc { oklch(0.92, 0.008, 260.0) } else { oklch(0.93, 0.008, 260.0) };
    let secondary_fg = if hc { ColorRgba::BLACK } else { oklch(0.20, 0.012, 260.0) };
    let accent = if hc { oklch(0.91, 0.025, 264.0) } else { oklch(0.94, 0.02, 264.0) };
    let accent_fg = if hc { oklch(0.16, 0.05, 264.0) } else { oklch(0.22, 0.04, 264.0) };
    let accent_border = if hc { oklch(0.45, 0.15, 264.0) } else { oklch(0.78, 0.08, 264.0) };

    let destructive = if hc { oklch(0.40, 0.20, 25.0) } else { oklch(0.49, 0.20, 25.0) };
    let destructive_fg = best_foreground(destructive, ColorRgba::WHITE, DARK_INK);
    let destructive_subtle = oklch(0.95, 0.025, 25.0);
    let destructive_border = if hc { oklch(0.42, 0.19, 25.0) } else { oklch(0.74, 0.12, 25.0) };
    let destructive_text = if hc { oklch(0.32, 0.18, 25.0) } else { oklch(0.42, 0.19, 25.0) };

    let success = if hc { oklch(0.38, 0.14, 152.0) } else { oklch(0.47, 0.15, 152.0) };
    let success_fg = best_foreground(success, ColorRgba::WHITE, DARK_INK);
    let success_subtle = oklch(0.95, 0.03, 152.0);
    let success_border = if hc { oklch(0.45, 0.14, 152.0) } else { oklch(0.74, 0.10, 152.0) };
    let success_text = if hc { oklch(0.28, 0.12, 152.0) } else { oklch(0.38, 0.13, 152.0) };

    let warning = if hc { oklch(0.84, 0.16, 78.0) } else { oklch(0.79, 0.16, 76.0) };
    let warning_fg = best_foreground(warning, ColorRgba::WHITE, DARK_INK);
    let warning_subtle = oklch(0.96, 0.035, 78.0);
    let warning_border = if hc { oklch(0.46, 0.12, 70.0) } else { oklch(0.76, 0.11, 75.0) };
    let warning_text = if hc { oklch(0.30, 0.10, 62.0) } else { oklch(0.40, 0.12, 65.0) };

    let info = if hc { oklch(0.38, 0.16, 245.0) } else { oklch(0.49, 0.17, 245.0) };
    let info_fg = best_foreground(info, ColorRgba::WHITE, DARK_INK);
    let info_subtle = oklch(0.95, 0.025, 245.0);
    let info_border = if hc { oklch(0.45, 0.15, 245.0) } else { oklch(0.75, 0.09, 245.0) };
    let info_text = if hc { oklch(0.28, 0.13, 245.0) } else { oklch(0.39, 0.14, 245.0) };

    let border = if hc { oklch(0.45, 0.01, 260.0) } else { oklch(0.87, 0.008, 260.0) };
    let border_subtle = if hc { oklch(0.58, 0.01, 260.0) } else { oklch(0.92, 0.005, 260.0) };
    let border_strong = if hc { oklch(0.34, 0.01, 260.0) } else { oklch(0.56, 0.012, 260.0) };
    let input = if hc { oklch(0.40, 0.01, 260.0) } else { oklch(0.83, 0.008, 260.0) };
    let ring = primary;

    [
        bg, fg, surface, fg, card, fg, popover, fg, sunken, muted, muted_fg, subtle, subtle_fg,
        primary, primary_fg, secondary, secondary_fg, accent, accent_fg, destructive,
        destructive_fg, destructive_subtle, destructive_border, destructive_text, success,
        success_fg, success_subtle, success_border, success_text, warning, warning_fg,
        warning_subtle, warning_border, warning_text, info, info_fg, info_subtle, info_border,
        info_text, border, border_subtle, border_strong, input, ring, accent_border,
    ]
}

const fn build_dark_colors(hc: bool) -> [ColorRgba; SemanticColor::COUNT] {
    let bg = if hc { ColorRgba::BLACK } else { oklch(0.14, 0.008, 260.0) };
    let fg = if hc { ColorRgba::WHITE } else { oklch(0.96, 0.005, 260.0) };
    let surface = if hc { oklch(0.11, 0.006, 260.0) } else { oklch(0.17, 0.009, 260.0) };
    let card = if hc { oklch(0.15, 0.008, 260.0) } else { oklch(0.20, 0.010, 260.0) };
    let popover = if hc { oklch(0.17, 0.008, 260.0) } else { oklch(0.22, 0.010, 260.0) };
    let sunken = if hc { ColorRgba::BLACK } else { oklch(0.12, 0.008, 260.0) };
    let muted = if hc { oklch(0.20, 0.008, 260.0) } else { oklch(0.24, 0.010, 260.0) };
    let muted_fg = if hc { oklch(0.86, 0.008, 260.0) } else { oklch(0.75, 0.012, 260.0) };
    let subtle = if hc { oklch(0.21, 0.008, 260.0) } else { oklch(0.25, 0.010, 260.0) };
    let subtle_fg = if hc { ColorRgba::WHITE } else { oklch(0.93, 0.006, 260.0) };

    let primary = if hc { oklch(0.80, 0.14, 255.0) } else { oklch(0.73, 0.16, 255.0) };
    let primary_fg = best_foreground(primary, ColorRgba::WHITE, DARK_INK);
    let secondary = if hc { oklch(0.22, 0.010, 260.0) } else { oklch(0.26, 0.012, 260.0) };
    let secondary_fg = if hc { ColorRgba::WHITE } else { oklch(0.95, 0.005, 260.0) };
    let accent = if hc { oklch(0.24, 0.03, 255.0) } else { oklch(0.28, 0.03, 255.0) };
    let accent_fg = if hc { ColorRgba::WHITE } else { oklch(0.95, 0.01, 255.0) };
    let accent_border = if hc { oklch(0.68, 0.11, 255.0) } else { oklch(0.44, 0.09, 255.0) };

    let destructive = if hc { oklch(0.78, 0.16, 25.0) } else { oklch(0.72, 0.17, 25.0) };
    let destructive_fg = best_foreground(destructive, ColorRgba::WHITE, DARK_INK);
    let destructive_subtle = oklch(0.22, 0.045, 25.0);
    let destructive_border = if hc { oklch(0.72, 0.14, 25.0) } else { oklch(0.48, 0.12, 25.0) };
    let destructive_text = if hc { oklch(0.90, 0.12, 25.0) } else { oklch(0.82, 0.14, 25.0) };

    let success = if hc { oklch(0.82, 0.15, 152.0) } else { oklch(0.76, 0.16, 152.0) };
    let success_fg = best_foreground(success, ColorRgba::WHITE, DARK_INK);
    let success_subtle = oklch(0.21, 0.04, 152.0);
    let success_border = if hc { oklch(0.68, 0.12, 152.0) } else { oklch(0.42, 0.09, 152.0) };
    let success_text = if hc { oklch(0.90, 0.11, 152.0) } else { oklch(0.83, 0.13, 152.0) };

    let warning = if hc { oklch(0.86, 0.15, 78.0) } else { oklch(0.81, 0.15, 78.0) };
    let warning_fg = best_foreground(warning, ColorRgba::WHITE, DARK_INK);
    let warning_subtle = oklch(0.22, 0.04, 75.0);
    let warning_border = if hc { oklch(0.70, 0.12, 76.0) } else { oklch(0.46, 0.09, 75.0) };
    let warning_text = if hc { oklch(0.91, 0.11, 80.0) } else { oklch(0.86, 0.13, 80.0) };

    let info = if hc { oklch(0.82, 0.12, 245.0) } else { oklch(0.76, 0.14, 245.0) };
    let info_fg = best_foreground(info, ColorRgba::WHITE, DARK_INK);
    let info_subtle = oklch(0.21, 0.04, 245.0);
    let info_border = if hc { oklch(0.68, 0.11, 245.0) } else { oklch(0.44, 0.09, 245.0) };
    let info_text = if hc { oklch(0.90, 0.10, 245.0) } else { oklch(0.84, 0.11, 245.0) };

    let border = if hc { oklch(0.62, 0.010, 260.0) } else { oklch(0.32, 0.010, 260.0) };
    let border_subtle = if hc { oklch(0.48, 0.008, 260.0) } else { oklch(0.25, 0.008, 260.0) };
    let border_strong = if hc { oklch(0.75, 0.010, 260.0) } else { oklch(0.56, 0.012, 260.0) };
    let input = if hc { oklch(0.66, 0.010, 260.0) } else { oklch(0.34, 0.010, 260.0) };
    let ring = primary;

    [
        bg, fg, surface, fg, card, fg, popover, fg, sunken, muted, muted_fg, subtle, subtle_fg,
        primary, primary_fg, secondary, secondary_fg, accent, accent_fg, destructive,
        destructive_fg, destructive_subtle, destructive_border, destructive_text, success,
        success_fg, success_subtle, success_border, success_text, warning, warning_fg,
        warning_subtle, warning_border, warning_text, info, info_fg, info_subtle, info_border,
        info_text, border, border_subtle, border_strong, input, ring, accent_border,
    ]
}

const LIGHT_COLORS: [ColorRgba; SemanticColor::COUNT] = build_light_colors(false);
const DARK_COLORS: [ColorRgba; SemanticColor::COUNT] = build_dark_colors(false);
const HC_LIGHT_COLORS: [ColorRgba; SemanticColor::COUNT] = build_light_colors(true);
const HC_DARK_COLORS: [ColorRgba; SemanticColor::COUNT] = build_dark_colors(true);

/// Resolved open theme token values consumed by [`crate::ColorExpr`], [`crate::LengthExpr`], and
/// [`crate::StyleSpec`].
///
/// Built-in semantic tokens live in flat fixed-size arrays for O(1) zero-alloc lookup; custom
/// user/module tokens live in an optional `Arc`-shared `BTreeMap<TokenId, TokenValue>`.
#[derive(Debug, Clone, PartialEq)]
pub struct ThemeValues {
    /// `true` for dark polarity (`dark:` variant).
    pub is_dark: bool,
    /// `true` for high-contrast polarity (`hc:` / `high-contrast:` variant).
    pub high_contrast: bool,
    /// Base spacing scale unit in logical pixels (default `4.0`, matching Tailwind's `0.25rem`).
    pub spacing_unit: f32,
    /// Base corner radius in logical pixels (default `8.0`) from which [`Self::radii`] derives.
    pub base_radius: f32,
    /// Dense table of built-in [`SemanticColor`] values.
    pub colors: [ColorRgba; SemanticColor::COUNT],
    /// Dense table of built-in [`SemanticRadius`] lengths in logical pixels.
    pub radii: [f32; SemanticRadius::COUNT],
    /// Dense table of built-in [`SemanticTextSize`] `(size_px, line_height_ratio)` pairs.
    pub text_sizes: [(f32, f32); SemanticTextSize::COUNT],
    /// Sans-serif UI font stack (`font-sans`).
    pub font_sans: Cow<'static, str>,
    /// Serif editorial font stack (`font-serif`).
    pub font_serif: Cow<'static, str>,
    /// Monospace code font stack (`font-mono`).
    pub font_mono: Cow<'static, str>,
    /// Dense table of built-in [`SemanticShadow`] presets.
    pub shadows: [Arc<[BoxShadow]>; SemanticShadow::COUNT],
    /// Optional custom token map populated by `define_tokens!` / `ThemeOverride`.
    pub custom: Option<Arc<BTreeMap<TokenId, TokenValue>>>,
    /// Monotonic cache epoch uniquely identifying this resolved theme revision.
    pub epoch: u64,
}

impl Default for ThemeValues {
    #[inline]
    fn default() -> Self {
        Self::light()
    }
}

impl ThemeValues {
    /// Default WCAG-verified light theme preset (epoch `1`).
    pub fn light() -> Self {
        Self::preset(false, false, LIGHT_COLORS, 1)
    }

    /// Default WCAG-verified dark theme preset (epoch `2`).
    pub fn dark() -> Self {
        Self::preset(true, false, DARK_COLORS, 2)
    }

    /// High-contrast WCAG AAA light theme preset (epoch `3`).
    pub fn high_contrast_light() -> Self {
        Self::preset(false, true, HC_LIGHT_COLORS, 3)
    }

    /// High-contrast WCAG AAA dark theme preset (epoch `4`).
    pub fn high_contrast_dark() -> Self {
        Self::preset(true, true, HC_DARK_COLORS, 4)
    }

    /// Returns the built-in [`ThemeValues`] preset for `polarity`.
    #[inline]
    pub fn for_polarity(polarity: Polarity) -> Self {
        match polarity {
            Polarity::Light => Self::light(),
            Polarity::Dark => Self::dark(),
            Polarity::HighContrastLight => Self::high_contrast_light(),
            Polarity::HighContrastDark => Self::high_contrast_dark(),
        }
    }

    fn preset(
        is_dark: bool,
        high_contrast: bool,
        colors: [ColorRgba; SemanticColor::COUNT],
        epoch: u64,
    ) -> Self {
        Self {
            is_dark,
            high_contrast,
            spacing_unit: 4.0,
            base_radius: 8.0,
            colors,
            radii: radii_from_base(8.0),
            text_sizes: DEFAULT_TEXT_SIZES,
            font_sans: Cow::Borrowed(DEFAULT_FONT_SANS),
            font_serif: Cow::Borrowed(DEFAULT_FONT_SERIF),
            font_mono: Cow::Borrowed(DEFAULT_FONT_MONO),
            shadows: default_shadows(is_dark),
            custom: None,
            epoch,
        }
    }

    /// O(1) lookup of a built-in semantic color role (zero heap allocations).
    #[inline]
    pub const fn color(&self, role: SemanticColor) -> ColorRgba {
        self.colors[role.index()]
    }

    /// O(1) lookup of a built-in semantic radius in logical pixels (zero heap allocations).
    #[inline]
    pub const fn radius(&self, radius: SemanticRadius) -> f32 {
        self.radii[radius.index()]
    }

    /// O(1) lookup of a built-in semantic text size `(size_px, line_height_ratio)`.
    #[inline]
    pub const fn text_size(&self, size: SemanticTextSize) -> (f32, f32) {
        self.text_sizes[size.index()]
    }

    /// O(1) lookup of a built-in semantic shadow list.
    #[inline]
    pub fn shadow(&self, shadow: SemanticShadow) -> &Arc<[BoxShadow]> {
        &self.shadows[shadow.index()]
    }

    /// Looks up a custom token by [`TokenId`] with zero heap allocations.
    #[inline]
    pub fn custom_token(&self, id: TokenId) -> Option<&TokenValue> {
        self.custom.as_deref().and_then(|map| map.get(&id))
    }

    /// Looks up a custom [`TokenValue::Color`] by [`TokenId`] with zero heap allocations.
    #[inline]
    pub fn custom_color(&self, id: TokenId) -> Option<ColorRgba> {
        match self.custom_token(id)? {
            TokenValue::Color(c) => Some(*c),
            _ => None,
        }
    }

    /// Looks up a custom [`TokenValue::Length`] by [`TokenId`] with zero heap allocations.
    #[inline]
    pub fn custom_length(&self, id: TokenId) -> Option<f32> {
        match self.custom_token(id)? {
            TokenValue::Length(px) => Some(*px),
            _ => None,
        }
    }

    /// Produces a derived [`ThemeValues`] by inheriting every unset token from `self` and applying
    /// every override present in `ov`, assigning a fresh unique cache `epoch`.
    pub fn with_override(&self, ov: &ThemeOverride) -> Self {
        let mut next = self.clone();
        if let Some(dark) = ov.is_dark {
            if dark != next.is_dark {
                next.shadows = default_shadows(dark);
            }
            next.is_dark = dark;
        }
        if let Some(hc) = ov.high_contrast {
            next.high_contrast = hc;
        }
        if let Some(unit) = ov.spacing_unit
            && unit.is_finite()
            && unit >= 0.0
        {
            next.spacing_unit = unit;
        }
        if let Some(base) = ov.base_radius
            && base.is_finite()
            && base >= 0.0
        {
            next.base_radius = base;
            next.radii = radii_from_base(base);
        }
        for (i, c) in ov.colors.iter().enumerate() {
            if let Some(color) = *c {
                next.colors[i] = color;
            }
        }
        for (i, r) in ov.radii.iter().enumerate() {
            if let Some(radius) = *r
                && radius.is_finite()
                && radius >= 0.0
            {
                next.radii[i] = radius;
            }
        }
        for (i, ts) in ov.text_sizes.iter().enumerate() {
            if let Some((size, lh)) = *ts
                && size.is_finite()
                && size > 0.0
                && lh.is_finite()
                && lh > 0.0
            {
                next.text_sizes[i] = (size, lh);
            }
        }
        if let Some(ref f) = ov.font_sans {
            next.font_sans = f.clone();
        }
        if let Some(ref f) = ov.font_serif {
            next.font_serif = f.clone();
        }
        if let Some(ref f) = ov.font_mono {
            next.font_mono = f.clone();
        }
        for (i, sh) in ov.shadows.iter().enumerate() {
            if let Some(shadow) = sh {
                next.shadows[i] = Arc::clone(shadow);
            }
        }
        if !ov.custom.is_empty() {
            let mut merged = match &next.custom {
                Some(existing) => (**existing).clone(),
                None => BTreeMap::new(),
            };
            for (k, v) in &ov.custom {
                merged.insert(*k, v.clone());
            }
            next.custom = Some(Arc::new(merged));
        }
        next.epoch = NEXT_THEME_EPOCH.fetch_add(1, Ordering::Relaxed);
        next
    }
}

/// Partial theme override applied via [`ThemeValues::with_override`] (only explicitly set fields
/// replace the parent theme; unset fields inherit cleanly).
#[derive(Debug, Clone, PartialEq)]
pub struct ThemeOverride {
    /// Optional dark-mode polarity override.
    pub is_dark: Option<bool>,
    /// Optional high-contrast override.
    pub high_contrast: Option<bool>,
    /// Optional spacing-unit override in logical pixels.
    pub spacing_unit: Option<f32>,
    /// Optional base-radius override (recomputes derived radii before explicit `radii` overrides).
    pub base_radius: Option<f32>,
    /// Sparse per-role semantic color overrides.
    pub colors: [Option<ColorRgba>; SemanticColor::COUNT],
    /// Sparse per-step semantic radius overrides.
    pub radii: [Option<f32>; SemanticRadius::COUNT],
    /// Sparse per-step semantic text-size `(size_px, line_height_ratio)` overrides.
    pub text_sizes: [Option<(f32, f32)>; SemanticTextSize::COUNT],
    /// Optional `font-sans` stack override.
    pub font_sans: Option<Cow<'static, str>>,
    /// Optional `font-serif` stack override.
    pub font_serif: Option<Cow<'static, str>>,
    /// Optional `font-mono` stack override.
    pub font_mono: Option<Cow<'static, str>>,
    /// Sparse per-level semantic shadow overrides.
    pub shadows: [Option<Arc<[BoxShadow]>>; SemanticShadow::COUNT],
    /// Custom token overrides merged into [`ThemeValues::custom`].
    pub custom: BTreeMap<TokenId, TokenValue>,
}

impl Default for ThemeOverride {
    fn default() -> Self {
        Self::new()
    }
}

impl ThemeOverride {
    /// Creates an empty [`ThemeOverride`] that inherits every token from its parent theme.
    pub fn new() -> Self {
        Self {
            is_dark: None,
            high_contrast: None,
            spacing_unit: None,
            base_radius: None,
            colors: [None; SemanticColor::COUNT],
            radii: [None; SemanticRadius::COUNT],
            text_sizes: [None; SemanticTextSize::COUNT],
            font_sans: None,
            font_serif: None,
            font_mono: None,
            shadows: core::array::from_fn(|_| None),
            custom: BTreeMap::new(),
        }
    }

    /// Overrides the theme's dark polarity flag.
    #[inline]
    pub fn dark(mut self, is_dark: bool) -> Self {
        self.is_dark = Some(is_dark);
        self
    }

    /// Overrides the theme's high-contrast flag.
    #[inline]
    pub fn high_contrast(mut self, high_contrast: bool) -> Self {
        self.high_contrast = Some(high_contrast);
        self
    }

    /// Overrides the spacing scale base unit in logical pixels.
    #[inline]
    pub fn spacing_unit(mut self, unit_px: f32) -> Self {
        self.spacing_unit = Some(unit_px);
        self
    }

    /// Overrides the base corner radius (and re-derives all unset radius steps).
    #[inline]
    pub fn base_radius(mut self, radius_px: f32) -> Self {
        self.base_radius = Some(radius_px);
        self
    }

    /// Overrides one built-in [`SemanticColor`] role.
    #[inline]
    pub fn color(mut self, role: SemanticColor, value: ColorRgba) -> Self {
        self.colors[role.index()] = Some(value);
        self
    }

    /// Overrides one built-in [`SemanticRadius`] step in logical pixels.
    #[inline]
    pub fn radius(mut self, step: SemanticRadius, px: f32) -> Self {
        self.radii[step.index()] = Some(px);
        self
    }

    /// Overrides one built-in [`SemanticTextSize`] step `(size_px, line_height_ratio)`.
    #[inline]
    pub fn text_size(mut self, step: SemanticTextSize, size_px: f32, line_height_ratio: f32) -> Self {
        self.text_sizes[step.index()] = Some((size_px, line_height_ratio));
        self
    }

    /// Overrides the `font-sans` stack.
    #[inline]
    pub fn font_sans(mut self, family: impl Into<Cow<'static, str>>) -> Self {
        self.font_sans = Some(family.into());
        self
    }

    /// Overrides the `font-serif` stack.
    #[inline]
    pub fn font_serif(mut self, family: impl Into<Cow<'static, str>>) -> Self {
        self.font_serif = Some(family.into());
        self
    }

    /// Overrides the `font-mono` stack.
    #[inline]
    pub fn font_mono(mut self, family: impl Into<Cow<'static, str>>) -> Self {
        self.font_mono = Some(family.into());
        self
    }

    /// Overrides one built-in [`SemanticShadow`] elevation level.
    #[inline]
    pub fn shadow(
        mut self,
        level: SemanticShadow,
        shadows: impl IntoIterator<Item = BoxShadow>,
    ) -> Self {
        self.shadows[level.index()] = Some(shadows.into_iter().collect());
        self
    }

    /// Inserts or overrides a custom [`TokenValue`] identified by `id`.
    #[inline]
    pub fn custom(mut self, id: TokenId, value: TokenValue) -> Self {
        self.custom.insert(id, value);
        self
    }

    /// Inserts or overrides a custom [`TokenValue::Color`] identified by `id`.
    #[inline]
    pub fn custom_color(mut self, id: TokenId, color: ColorRgba) -> Self {
        self.custom.insert(id, TokenValue::Color(color));
        self
    }

    /// Inserts or overrides a custom [`TokenValue::Length`] identified by `id`.
    #[inline]
    pub fn custom_length(mut self, id: TokenId, px: f32) -> Self {
        self.custom.insert(id, TokenValue::Length(px));
        self
    }
}
