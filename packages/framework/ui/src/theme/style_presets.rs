//! Curated contrast-verified [`StylePreset`] design-system presets (`Precision`, `Shadcn`,
//! `Editorial`, `Soft`, `HighContrast`).

use nativeview_abi::ColorRgba;
use nativeview_interop::traits::UiDensity;
use nativeview_style::{
    best_foreground, radii_from_base, Oklch as StyleOklch, SemanticColor, SemanticRadius,
    SemanticShadow, SemanticTextSize, ThemeOverride, ThemeValues,
};

use crate::theme::bridge::compute_theme_epoch;
use crate::theme::{Accent, AppBrand, Polarity, Radius, Theme};

/// Curated aesthetic language presets for [`ThemeValues`] and [`crate::RecipeTheme`].
///
/// Every preset provides verified light and dark palettes meeting WCAG 2.1 AA (AAA for
/// [`Self::HighContrast`]) and APCA contrast contracts across all [`SemanticColor`] roles.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum StylePreset {
    /// Swiss / Precision Instrument graphite neutrals with Cobalt accent and crisp 1px hairlines.
    #[default]
    Precision = 0,
    /// Neutral monochrome Zinc aesthetic inspired by shadcn/ui with high-contrast monochrome
    /// primary actions and clean 8px corner radius.
    Shadcn = 1,
    /// Warm Alabaster (light) and Archival Obsidian (dark) editorial palette with serif typography
    /// and restrained archival status tones.
    Editorial = 2,
    /// Friendly rounded aesthetic with generous corner radii, calm indigo-tinted surfaces, and
    /// open spacing rhythm.
    Soft = 3,
    /// WCAG AAA high-contrast preset with pure black/white grounds, bold borders, and flat
    /// elevation (zero drop shadows).
    HighContrast = 4,
}

impl StylePreset {
    /// All built-in [`StylePreset`] variants in declaration order.
    pub const ALL: [Self; 5] = [
        Self::Precision,
        Self::Shadcn,
        Self::Editorial,
        Self::Soft,
        Self::HighContrast,
    ];

    /// Stable lowercase identifier (`"precision"`, `"shadcn"`, `"editorial"`, `"soft"`, `"high-contrast"`).
    #[inline]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Precision => "precision",
            Self::Shadcn => "shadcn",
            Self::Editorial => "editorial",
            Self::Soft => "soft",
            Self::HighContrast => "high-contrast",
        }
    }

    /// Parses a [`StylePreset`] from its canonical lowercase [`Self::id`].
    #[inline]
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|preset| preset.id() == id)
    }

    /// Human-readable display label.
    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Precision => "Precision",
            Self::Shadcn => "Shadcn",
            Self::Editorial => "Editorial",
            Self::Soft => "Soft",
            Self::HighContrast => "High Contrast",
        }
    }

    /// Returns the matching [`Theme`] backing this preset for `dark` polarity.
    pub const fn theme(self, dark: bool) -> Theme {
        let p = match (self, dark) {
            (Self::HighContrast, false) => Polarity::HighContrastLight,
            (Self::HighContrast, true) => Polarity::HighContrastDark,
            (_, false) => Polarity::Light,
            (_, true) => Polarity::Dark,
        };
        match self {
            Self::Precision | Self::HighContrast => Theme::preset(p, AppBrand::Default),
            Self::Editorial => Theme::preset(p, AppBrand::Editorial),
            Self::Shadcn => Theme::preset(p, AppBrand::Default),
            Self::Soft => Theme::preset(p, AppBrand::Default)
                .with_accent(Accent::INDIGO)
                .with_radius(Radius {
                    sm: 8.0,
                    md: 12.0,
                    lg: 16.0,
                    xl: 20.0,
                    full: 999.0,
                }),
        }
    }

    /// Builds a resolved [`ThemeValues`] table for this preset and `dark` polarity.
    pub fn theme_values(self, dark: bool) -> ThemeValues {
        match self {
            Self::Precision => self.theme(dark).to_theme_values(),
            Self::Editorial => {
                let mut tv = self.theme(dark).to_theme_values();
                tv.base_radius = 4.0;
                tv.radii = [0.0, 1.0, 2.0, 4.0, 6.0, 8.0, 12.0, 16.0, 999.0];
                tv.epoch = compute_theme_epoch(&tv);
                tv
            }
            Self::HighContrast => self.theme(dark).to_theme_values(),
            Self::Shadcn => build_shadcn_theme_values(dark),
            Self::Soft => build_soft_theme_values(dark),
        }
    }

    /// Builds a resolved [`ThemeValues`] table for this preset and `dark` polarity, applying
    /// optional runtime [`Accent`] and [`UiDensity`] overrides on top of the preset palette.
    pub fn theme_values_with(
        self,
        dark: bool,
        accent: Option<Accent>,
        density: Option<UiDensity>,
    ) -> ThemeValues {
        let mut tv = self.theme_values(dark);
        if accent.is_none() && density.is_none() {
            return tv;
        }
        let mut theme = self.theme(dark);
        if let Some(acc) = accent {
            theme = theme.with_accent(acc);
        }
        if let Some(den) = density {
            theme = theme.with_density(den);
        }
        let derived = theme.to_theme_values();
        if accent.is_some() {
            for role in [
                SemanticColor::Primary,
                SemanticColor::PrimaryForeground,
                SemanticColor::Accent,
                SemanticColor::AccentForeground,
                SemanticColor::AccentBorder,
                SemanticColor::Ring,
            ] {
                tv.colors[role.index()] = derived.color(role);
            }
        }
        if density.is_some() {
            tv.spacing_unit *= derived.spacing_unit / 4.0;
        }
        tv.epoch = compute_theme_epoch(&tv);
        tv
    }

    /// Builds a complete [`ThemeOverride`] for applying this preset inside a [`nativeview_view::ScopedTheme`].
    pub fn override_for(self, dark: bool) -> ThemeOverride {
        theme_values_to_override(&self.theme_values(dark))
    }
}

fn theme_values_to_override(tv: &ThemeValues) -> ThemeOverride {
    let mut ov = ThemeOverride::new()
        .dark(tv.is_dark)
        .high_contrast(tv.high_contrast)
        .spacing_unit(tv.spacing_unit)
        .base_radius(tv.base_radius)
        .font_sans(tv.font_sans.clone())
        .font_serif(tv.font_serif.clone())
        .font_mono(tv.font_mono.clone());
    for role in SemanticColor::ALL {
        ov = ov.color(role, tv.color(role));
    }
    for step in SemanticRadius::ALL {
        ov = ov.radius(step, tv.radius(step));
    }
    for step in SemanticTextSize::ALL {
        let (sz, lh) = tv.text_size(step);
        ov = ov.text_size(step, sz, lh);
    }
    for level in SemanticShadow::ALL {
        ov.shadows[level.index()] = Some(std::sync::Arc::clone(tv.shadow(level)));
    }
    ov
}

const DARK_INK: ColorRgba = ColorRgba::rgb(0x18, 0x18, 0x1B);

const fn oklch(l: f32, c: f32, h: f32) -> ColorRgba {
    StyleOklch::new(l, c, h).to_srgb()
}

fn build_shadcn_theme_values(dark: bool) -> ThemeValues {
    let mut tv = if dark {
        Theme::DARK.to_theme_values()
    } else {
        Theme::LIGHT.to_theme_values()
    };

    if dark {
        let bg = ColorRgba::rgb(0x09, 0x09, 0x0B); // zinc-950
        let fg = ColorRgba::rgb(0xFA, 0xFA, 0xFA); // zinc-50
        let card = ColorRgba::rgb(0x11, 0x11, 0x13);
        let popover = ColorRgba::rgb(0x18, 0x18, 0x1B); // zinc-900
        let muted = ColorRgba::rgb(0x27, 0x27, 0x2A); // zinc-800
        let muted_fg = ColorRgba::rgb(0xB4, 0xB4, 0xBC);
        let primary = ColorRgba::rgb(0xFA, 0xFA, 0xFA);
        let primary_fg = DARK_INK;
        let accent = ColorRgba::rgb(0x27, 0x27, 0x2A);
        let accent_fg = fg;
        let border = ColorRgba::rgb(0x2E, 0x2E, 0x33);
        let border_subtle = ColorRgba::rgb(0x22, 0x22, 0x26);
        let border_strong = ColorRgba::rgb(0x71, 0x71, 0x7A); // zinc-500 (≥ 3:1)
        let ring = ColorRgba::rgb(0xD4, 0xD4, 0xD8); // zinc-300

        tv.colors[SemanticColor::Background.index()] = bg;
        tv.colors[SemanticColor::Foreground.index()] = fg;
        tv.colors[SemanticColor::Surface.index()] = bg;
        tv.colors[SemanticColor::SurfaceForeground.index()] = fg;
        tv.colors[SemanticColor::Card.index()] = card;
        tv.colors[SemanticColor::CardForeground.index()] = fg;
        tv.colors[SemanticColor::Popover.index()] = popover;
        tv.colors[SemanticColor::PopoverForeground.index()] = fg;
        tv.colors[SemanticColor::Sunken.index()] = ColorRgba::rgb(0x05, 0x05, 0x07);
        tv.colors[SemanticColor::Muted.index()] = muted;
        tv.colors[SemanticColor::MutedForeground.index()] = muted_fg;
        tv.colors[SemanticColor::Subtle.index()] = muted;
        tv.colors[SemanticColor::SubtleForeground.index()] = fg;
        tv.colors[SemanticColor::Primary.index()] = primary;
        tv.colors[SemanticColor::PrimaryForeground.index()] = primary_fg;
        tv.colors[SemanticColor::Secondary.index()] = muted;
        tv.colors[SemanticColor::SecondaryForeground.index()] = fg;
        tv.colors[SemanticColor::Accent.index()] = accent;
        tv.colors[SemanticColor::AccentForeground.index()] = accent_fg;
        tv.colors[SemanticColor::AccentBorder.index()] = border;
        tv.colors[SemanticColor::Border.index()] = border;
        tv.colors[SemanticColor::BorderSubtle.index()] = border_subtle;
        tv.colors[SemanticColor::BorderStrong.index()] = border_strong;
        tv.colors[SemanticColor::Input.index()] = border_strong;
        tv.colors[SemanticColor::Ring.index()] = ring;
    } else {
        let bg = ColorRgba::WHITE;
        let fg = ColorRgba::rgb(0x09, 0x09, 0x0B); // zinc-950
        let muted = ColorRgba::rgb(0xF4, 0xF4, 0xF5); // zinc-100
        let muted_fg = ColorRgba::rgb(0x52, 0x52, 0x5B); // zinc-600 (≥ 7:1 on white)
        let primary = ColorRgba::rgb(0x18, 0x18, 0x1B); // zinc-900
        let primary_fg = ColorRgba::rgb(0xFA, 0xFA, 0xFA);
        let accent = ColorRgba::rgb(0xF4, 0xF4, 0xF5);
        let accent_fg = primary;
        let border = ColorRgba::rgb(0xE4, 0xE4, 0xE7); // zinc-200
        let border_subtle = ColorRgba::rgb(0xF0, 0xF0, 0xF2);
        let border_strong = ColorRgba::rgb(0x71, 0x71, 0x7A); // zinc-500 (≥ 3:1)
        let ring = ColorRgba::rgb(0x18, 0x18, 0x1B);

        tv.colors[SemanticColor::Background.index()] = bg;
        tv.colors[SemanticColor::Foreground.index()] = fg;
        tv.colors[SemanticColor::Surface.index()] = bg;
        tv.colors[SemanticColor::SurfaceForeground.index()] = fg;
        tv.colors[SemanticColor::Card.index()] = bg;
        tv.colors[SemanticColor::CardForeground.index()] = fg;
        tv.colors[SemanticColor::Popover.index()] = bg;
        tv.colors[SemanticColor::PopoverForeground.index()] = fg;
        tv.colors[SemanticColor::Sunken.index()] = muted;
        tv.colors[SemanticColor::Muted.index()] = muted;
        tv.colors[SemanticColor::MutedForeground.index()] = muted_fg;
        tv.colors[SemanticColor::Subtle.index()] = muted;
        tv.colors[SemanticColor::SubtleForeground.index()] = fg;
        tv.colors[SemanticColor::Primary.index()] = primary;
        tv.colors[SemanticColor::PrimaryForeground.index()] = primary_fg;
        tv.colors[SemanticColor::Secondary.index()] = muted;
        tv.colors[SemanticColor::SecondaryForeground.index()] = primary;
        tv.colors[SemanticColor::Accent.index()] = accent;
        tv.colors[SemanticColor::AccentForeground.index()] = accent_fg;
        tv.colors[SemanticColor::AccentBorder.index()] = border;
        tv.colors[SemanticColor::Border.index()] = border;
        tv.colors[SemanticColor::BorderSubtle.index()] = border_subtle;
        tv.colors[SemanticColor::BorderStrong.index()] = border_strong;
        tv.colors[SemanticColor::Input.index()] = border_strong;
        tv.colors[SemanticColor::Ring.index()] = ring;
    }

    tv.base_radius = 8.0;
    tv.radii = radii_from_base(8.0);
    tv.spacing_unit = 4.0;
    tv.epoch = compute_theme_epoch(&tv);
    tv
}

fn build_soft_theme_values(dark: bool) -> ThemeValues {
    let mut tv = StylePreset::Soft.theme(dark).to_theme_values();

    if dark {
        let bg = oklch(0.14, 0.018, 272.0);
        let surface = oklch(0.17, 0.020, 272.0);
        let card = oklch(0.20, 0.022, 272.0);
        let popover = oklch(0.22, 0.024, 272.0);
        let sunken = oklch(0.12, 0.016, 272.0);
        let subtle = oklch(0.24, 0.026, 272.0);
        let fg = oklch(0.96, 0.008, 272.0);
        let muted_fg = oklch(0.78, 0.018, 272.0);
        let primary = oklch(0.75, 0.16, 278.0);
        let primary_fg = best_foreground(primary, ColorRgba::WHITE, DARK_INK);
        let accent = oklch(0.26, 0.045, 278.0);
        let accent_fg = oklch(0.92, 0.05, 278.0);

        tv.colors[SemanticColor::Background.index()] = bg;
        tv.colors[SemanticColor::Foreground.index()] = fg;
        tv.colors[SemanticColor::Surface.index()] = surface;
        tv.colors[SemanticColor::SurfaceForeground.index()] = fg;
        tv.colors[SemanticColor::Card.index()] = card;
        tv.colors[SemanticColor::CardForeground.index()] = fg;
        tv.colors[SemanticColor::Popover.index()] = popover;
        tv.colors[SemanticColor::PopoverForeground.index()] = fg;
        tv.colors[SemanticColor::Sunken.index()] = sunken;
        tv.colors[SemanticColor::Muted.index()] = subtle;
        tv.colors[SemanticColor::MutedForeground.index()] = muted_fg;
        tv.colors[SemanticColor::Subtle.index()] = subtle;
        tv.colors[SemanticColor::SubtleForeground.index()] = fg;
        tv.colors[SemanticColor::Primary.index()] = primary;
        tv.colors[SemanticColor::PrimaryForeground.index()] = primary_fg;
        tv.colors[SemanticColor::Secondary.index()] = subtle;
        tv.colors[SemanticColor::SecondaryForeground.index()] = fg;
        tv.colors[SemanticColor::Accent.index()] = accent;
        tv.colors[SemanticColor::AccentForeground.index()] = accent_fg;
        tv.colors[SemanticColor::AccentBorder.index()] = oklch(0.44, 0.09, 278.0);
        tv.colors[SemanticColor::Ring.index()] = primary;
    } else {
        let bg = oklch(0.975, 0.010, 272.0);
        let surface = ColorRgba::WHITE;
        let card = ColorRgba::WHITE;
        let sunken = oklch(0.955, 0.012, 272.0);
        let subtle = oklch(0.945, 0.016, 272.0);
        let fg = oklch(0.17, 0.018, 272.0);
        let muted_fg = oklch(0.43, 0.020, 272.0);
        let primary = oklch(0.48, 0.21, 278.0);
        let primary_fg = best_foreground(primary, ColorRgba::WHITE, DARK_INK);
        let accent = oklch(0.935, 0.032, 278.0);
        let accent_fg = oklch(0.32, 0.14, 278.0);

        tv.colors[SemanticColor::Background.index()] = bg;
        tv.colors[SemanticColor::Foreground.index()] = fg;
        tv.colors[SemanticColor::Surface.index()] = surface;
        tv.colors[SemanticColor::SurfaceForeground.index()] = fg;
        tv.colors[SemanticColor::Card.index()] = card;
        tv.colors[SemanticColor::CardForeground.index()] = fg;
        tv.colors[SemanticColor::Popover.index()] = surface;
        tv.colors[SemanticColor::PopoverForeground.index()] = fg;
        tv.colors[SemanticColor::Sunken.index()] = sunken;
        tv.colors[SemanticColor::Muted.index()] = subtle;
        tv.colors[SemanticColor::MutedForeground.index()] = muted_fg;
        tv.colors[SemanticColor::Subtle.index()] = subtle;
        tv.colors[SemanticColor::SubtleForeground.index()] = fg;
        tv.colors[SemanticColor::Primary.index()] = primary;
        tv.colors[SemanticColor::PrimaryForeground.index()] = primary_fg;
        tv.colors[SemanticColor::Secondary.index()] = subtle;
        tv.colors[SemanticColor::SecondaryForeground.index()] = fg;
        tv.colors[SemanticColor::Accent.index()] = accent;
        tv.colors[SemanticColor::AccentForeground.index()] = accent_fg;
        tv.colors[SemanticColor::AccentBorder.index()] = oklch(0.78, 0.08, 278.0);
        tv.colors[SemanticColor::Ring.index()] = primary;
    }

    tv.base_radius = 14.0;
    tv.radii = [0.0, 4.0, 8.0, 12.0, 16.0, 20.0, 24.0, 28.0, 999.0];
    tv.spacing_unit = 4.5;
    tv.epoch = compute_theme_epoch(&tv);
    tv
}
