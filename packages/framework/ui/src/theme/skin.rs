//! Orthogonal visual aesthetic [`Skin`] (`Precision`, `Shadcn`, `Editorial`, `Soft`) and
//! contrast-clamped runtime [`TenantBrand`] overrides.
//!
//! Every `(Skin, Polarity)` cell resolves through ONE single-sourced `const fn` [`Theme`]
//! constructor (`Theme::preset(polarity, skin)`), and [`Theme::to_theme_values`] projects that
//! exact [`Theme`] 1:1 into [`ThemeValues`] — guaranteeing `use_theme()` and `use_theme_values()`
//! never diverge.

use nativeview_abi::{ColorRgba, Polarity};
#[cfg(feature = "charts")]
use nativeview_charts::ChartPalette;
use nativeview_interop::traits::UiDensity;
use nativeview_style::{ThemeOverride, ThemeValues};

use super::lch::with_alpha;
use super::platform_look::NeutralTint;
#[cfg(feature = "charts")]
use super::presets::to_rgba;
use super::presets::Theme;
use super::scale::{Accent, Tone};
use super::tokens::{Border, Elevation, Radius, Spacing, StateLayer, Surface, Text, Typography};

/// Orthogonal visual aesthetic skin (`Precision`, `Shadcn`, `Editorial`, `Soft`).
///
/// Combines freely with any [`Polarity`] (`Light`, `Dark`, `HighContrastLight`,
/// `HighContrastDark`) and any optional runtime [`TenantBrand`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_abi::ReprEnum)]
#[repr_enum(fallback = Precision)]
pub enum Skin {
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
}

impl Skin {
    /// Stable lowercase identifier (`"precision"`, `"shadcn"`, `"editorial"`, `"soft"`).
    #[inline]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Precision => "precision",
            Self::Shadcn => "shadcn",
            Self::Editorial => "editorial",
            Self::Soft => "soft",
        }
    }

    /// Parses a [`Skin`] from its canonical lowercase [`Self::id`] (ASCII case-insensitive).
    #[inline]
    pub fn from_id(id: &str) -> Option<Self> {
        let trimmed = id.trim();
        Self::ALL
            .into_iter()
            .find(|skin| skin.id().eq_ignore_ascii_case(trimmed))
    }

    /// Human-readable display label.
    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Precision => "Precision",
            Self::Shadcn => "Shadcn",
            Self::Editorial => "Editorial",
            Self::Soft => "Soft",
        }
    }

    /// Default [`Accent`] hue for this skin.
    #[inline]
    pub const fn default_accent(self) -> Accent {
        match self {
            Self::Precision => Accent::COBALT,
            Self::Shadcn => Accent::new(286.0, 0.005, 0.21),
            Self::Editorial => Accent::new(72.0, 0.008, 0.20),
            Self::Soft => Accent::INDIGO,
        }
    }

    /// Base corner-radius scale before Dynamic Type scaling.
    #[inline]
    pub const fn base_radius(self) -> Radius {
        match self {
            Self::Precision | Self::Editorial => Radius::DEFAULT,
            Self::Shadcn => Radius {
                sm: 4.0,
                md: 6.0,
                lg: 8.0,
                xl: 12.0,
                full: 999.0,
            },
            Self::Soft => Radius {
                sm: 8.0,
                md: 12.0,
                lg: 16.0,
                xl: 20.0,
                full: 999.0,
            },
        }
    }

    /// Base typography scale before Dynamic Type scaling.
    #[inline]
    pub(crate) const fn base_typography(self) -> Typography {
        match self {
            Self::Editorial => Typography::EDITORIAL,
            Self::Precision | Self::Shadcn | Self::Soft => Typography::DEFAULT,
        }
    }

    /// Base spacing scale for `density` under this skin.
    #[inline]
    pub(crate) const fn base_spacing(self, density: UiDensity) -> Spacing {
        let base = Spacing::for_density(density);
        match self {
            Self::Soft => base.mul(1.125),
            Self::Precision | Self::Shadcn | Self::Editorial => base,
        }
    }

    /// O(1) compile-time [`Theme`] lookup for `(self, polarity)`.
    #[inline]
    pub const fn theme(self, polarity: Polarity) -> Theme {
        Theme::preset(polarity, self)
    }

    /// Builds a resolved [`ThemeValues`] table 1:1 from [`Self::theme`].
    #[inline]
    pub fn theme_values(self, polarity: Polarity) -> ThemeValues {
        self.theme(polarity).to_theme_values()
    }

    /// Builds a resolved [`ThemeValues`] table applying optional runtime [`TenantBrand`],
    /// [`Accent`], and [`UiDensity`] overrides on top of [`Self::theme`].
    pub fn theme_values_with(
        self,
        polarity: Polarity,
        tenant: Option<TenantBrand>,
        accent: Option<Accent>,
        density: Option<UiDensity>,
    ) -> ThemeValues {
        let mut theme = self.theme(polarity);
        if let Some(t) = tenant {
            theme = theme.with_tenant(t);
        }
        if let Some(acc) = accent {
            theme = theme.with_accent(acc);
        }
        if let Some(den) = density {
            theme = theme.with_density(den);
        }
        theme.to_theme_values()
    }

    /// Builds a complete [`ThemeOverride`] for applying `(self, polarity)` inside a
    /// [`nativeview_view::ScopedTheme`].
    #[inline]
    pub fn override_for(self, polarity: Polarity) -> ThemeOverride {
        self.theme(polarity).to_theme_override()
    }
}

/// Runtime contrast-clamped brand override layered orthogonally on top of any `(Skin, Polarity)`.
///
/// Primary colors are normalized through [`Accent`] (OKLCH lightness snapped outside the
/// low-contrast mid-band) so every foreground/fill, link, border, and focus-ring pairing preserves
/// WCAG 2.1 AA / AAA and APCA contrast contracts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TenantBrand {
    /// Primary contrast-clamped OKLCH brand accent.
    pub primary: Accent,
    /// Optional base corner-radius override (e.g. `TenantBrand::DOCS` 6px controls / 8px frames).
    pub radius: Option<Radius>,
    /// Optional subtle neutral hue tint (degrees) applied to surfaces/borders in standard contrast.
    pub neutral_hue: Option<f32>,
    /// Optional elevation override (e.g. `Elevation::FLAT` for `TenantBrand::DOCS`).
    pub elevation: Option<Elevation>,
}

impl TenantBrand {
    /// NativeView documentation site brand (`Cobalt` accent, 6px controls / 8px frames, flat elevation).
    pub const DOCS: Self = Self::new(Accent::COBALT)
        .with_radius(Radius {
            sm: 6.0,
            md: 6.0,
            lg: 8.0,
            xl: 8.0,
            full: 999.0,
        })
        .with_elevation(Elevation::FLAT);

    /// NativeView Studio IDE brand (`Cyan` accent).
    pub const STUDIO: Self = Self::new(Accent::CYAN);

    /// Creates a runtime tenant brand seeded by a contrast-safe [`Accent`].
    #[inline]
    pub const fn new(primary: Accent) -> Self {
        Self {
            primary,
            radius: None,
            neutral_hue: None,
            elevation: None,
        }
    }

    /// Creates a contrast-clamped [`TenantBrand`] from any arbitrary sRGB brand color.
    #[inline]
    pub const fn from_srgb(color: ColorRgba) -> Self {
        Self::new(Accent::from_srgb(color))
    }

    /// Overrides the base corner-radius scale for this tenant.
    #[inline]
    pub const fn with_radius(mut self, radius: Radius) -> Self {
        self.radius = Some(radius);
        self
    }

    /// Overrides the elevation shadow ladder for this tenant (e.g. [`Elevation::FLAT`]).
    #[inline]
    pub const fn with_elevation(mut self, elevation: Elevation) -> Self {
        self.elevation = Some(elevation);
        self
    }

    /// Applies a subtle OKLCH hue tint (`0..360` degrees) to neutral surfaces in standard contrast.
    #[inline]
    pub const fn with_neutral_hue(mut self, hue: f32) -> Self {
        let h = if hue.is_finite() { hue % 360.0 } else { 0.0 };
        let h = if h < 0.0 { h + 360.0 } else { h };
        self.neutral_hue = Some(if h >= 360.0 { 0.0 } else { h });
        self
    }
}

/// Neutral tint used by [`Skin::Soft`] (indigo-tinted surfaces in standard contrast; crisp
/// near-neutral in high contrast so black/white AAA grounds stay uncompromised).
pub(super) const fn soft_neutral_tint(polarity: Polarity) -> NeutralTint {
    if polarity.is_high_contrast() {
        NeutralTint {
            hue: 272.0,
            chroma_scale: 0.5,
            chroma_add: 0.0,
        }
    } else {
        NeutralTint {
            hue: 272.0,
            chroma_scale: 1.5,
            chroma_add: 0.008,
        }
    }
}

/// Generates the monochrome Zinc [`Skin::Shadcn`] [`Theme`] across all four [`Polarity`] modes,
/// meeting WCAG 2.1 AA (AAA in HighContrast) and APCA contrast contracts on every role pair.
pub(super) const fn build_shadcn(polarity: Polarity) -> Theme {
    let mut t = Theme::build_on(
        polarity,
        Skin::Shadcn,
        NeutralTint {
            hue: 286.0,
            chroma_scale: 0.0,
            chroma_add: 0.0,
        },
    );

    let (surface, text, border, state, accent_tone, scrim) = match polarity {
        Polarity::Light => {
            let ink = ColorRgba::rgb(0x09, 0x09, 0x0B); // zinc-950
            let zinc_900 = ColorRgba::rgb(0x18, 0x18, 0x1B);
            let zinc_100 = ColorRgba::rgb(0xF4, 0xF4, 0xF5);
            let accent = Tone {
                solid: zinc_900,
                on_solid: ColorRgba::rgb(0xFA, 0xFA, 0xFA),
                subtle: zinc_100,
                border: ColorRgba::rgb(0x52, 0x52, 0x5B), // zinc-600 (≥ 6.5:1 on white & subtle)
                text: zinc_900,
            };
            (
                Surface {
                    canvas: ColorRgba::WHITE,
                    base: ColorRgba::WHITE,
                    raised: ColorRgba::WHITE,
                    overlay: ColorRgba::WHITE,
                    sunken: zinc_100,
                    subtle: zinc_100,
                },
                Text {
                    primary: ink,
                    secondary: ColorRgba::rgb(0x48, 0x48, 0x50), // ≥ 7.8:1 on subtle & white
                    tertiary: ColorRgba::rgb(0x5D, 0x5D, 0x66),  // ≥ 5.8:1 on subtle & white
                    link: accent.text,
                    on_accent: accent.on_solid,
                },
                Border {
                    subtle: ColorRgba::rgb(0xE9, 0xE9, 0xEC),
                    default: ColorRgba::rgb(0xDC, 0xDC, 0xE0),
                    strong: ColorRgba::rgb(0x71, 0x71, 0x7A), // zinc-500 (≥ 4.8:1 on white)
                    focus: zinc_900,
                },
                StateLayer {
                    hover: with_alpha(ink, 0x0B),
                    active: with_alpha(ink, 0x14),
                    selected: with_alpha(zinc_900, 0x1A),
                },
                accent,
                with_alpha(ink, 0x73),
            )
        }
        Polarity::Dark => {
            let bg = ColorRgba::rgb(0x09, 0x09, 0x0B); // zinc-950
            let fg = ColorRgba::rgb(0xFA, 0xFA, 0xFA); // zinc-50
            let subtle = ColorRgba::rgb(0x20, 0x20, 0x24);
            let accent = Tone {
                solid: fg,
                on_solid: ColorRgba::rgb(0x18, 0x18, 0x1B),
                subtle,
                border: ColorRgba::rgb(0x9A, 0x9A, 0xA4), // ≥ 5.5:1 on subtle & bg
                text: fg,
            };
            (
                Surface {
                    canvas: bg,
                    base: bg,
                    raised: ColorRgba::rgb(0x11, 0x11, 0x13),
                    overlay: ColorRgba::rgb(0x18, 0x18, 0x1B), // zinc-900
                    sunken: ColorRgba::rgb(0x05, 0x05, 0x07),
                    subtle,
                },
                Text {
                    primary: fg,
                    secondary: ColorRgba::rgb(0xC8, 0xC8, 0xD0), // ≥ 9.0:1 & APCA ≥ 72 on subtle/bg
                    tertiary: ColorRgba::rgb(0xAE, 0xAE, 0xB8),  // ≥ 7.2:1 & APCA ≥ 57 on subtle/bg
                    link: accent.text,
                    on_accent: accent.on_solid,
                },
                Border {
                    subtle: ColorRgba::rgb(0x27, 0x27, 0x2A),
                    default: ColorRgba::rgb(0x33, 0x33, 0x38),
                    strong: ColorRgba::rgb(0x7E, 0x7E, 0x88), // ≥ 4.0:1 on overlay
                    focus: ColorRgba::rgb(0xD4, 0xD4, 0xD8),  // zinc-300
                },
                StateLayer {
                    hover: with_alpha(fg, 0x0E),
                    active: with_alpha(fg, 0x17),
                    selected: with_alpha(fg, 0x22),
                },
                accent,
                ColorRgba::rgba(0, 0, 0, 0xB3),
            )
        }
        Polarity::HighContrastLight => {
            let ink = ColorRgba::BLACK;
            let paper = ColorRgba::WHITE;
            let subtle = ColorRgba::rgb(0xF2, 0xF2, 0xF5);
            let accent = Tone {
                solid: ink,
                on_solid: paper,
                subtle,
                border: ColorRgba::rgb(0x3F, 0x3F, 0x46),
                text: ink,
            };
            (
                Surface {
                    canvas: paper,
                    base: paper,
                    raised: paper,
                    overlay: paper,
                    sunken: subtle,
                    subtle,
                },
                Text {
                    primary: ink,
                    secondary: ColorRgba::rgb(0x22, 0x22, 0x26),
                    tertiary: ColorRgba::rgb(0x3F, 0x3F, 0x46),
                    link: accent.text,
                    on_accent: accent.on_solid,
                },
                Border {
                    subtle: ColorRgba::rgb(0x5C, 0x5C, 0x64),
                    default: ColorRgba::rgb(0x45, 0x45, 0x4D),
                    strong: ColorRgba::rgb(0x27, 0x27, 0x2A),
                    focus: ink,
                },
                StateLayer {
                    hover: with_alpha(ink, 0x12),
                    active: with_alpha(ink, 0x20),
                    selected: with_alpha(ink, 0x22),
                },
                accent,
                with_alpha(ink, 0x73),
            )
        }
        Polarity::HighContrastDark => {
            let void = ColorRgba::BLACK;
            let fg = ColorRgba::WHITE;
            let subtle = ColorRgba::rgb(0x1B, 0x1B, 0x1F);
            let accent = Tone {
                solid: fg,
                on_solid: void,
                subtle,
                border: ColorRgba::rgb(0xC4, 0xC4, 0xCC),
                text: fg,
            };
            (
                Surface {
                    canvas: void,
                    base: ColorRgba::rgb(0x0C, 0x0C, 0x0E),
                    raised: ColorRgba::rgb(0x14, 0x14, 0x17),
                    overlay: subtle,
                    sunken: void,
                    subtle,
                },
                Text {
                    primary: fg,
                    secondary: ColorRgba::rgb(0xE4, 0xE4, 0xE7),
                    tertiary: ColorRgba::rgb(0xD4, 0xD4, 0xD8),
                    link: accent.text,
                    on_accent: accent.on_solid,
                },
                Border {
                    subtle: ColorRgba::rgb(0xA1, 0xA1, 0xAA),
                    default: ColorRgba::rgb(0xC4, 0xC4, 0xCC),
                    strong: ColorRgba::rgb(0xE4, 0xE4, 0xE7),
                    focus: fg,
                },
                StateLayer {
                    hover: with_alpha(fg, 0x18),
                    active: with_alpha(fg, 0x24),
                    selected: with_alpha(fg, 0x26),
                },
                accent,
                ColorRgba::rgba(0, 0, 0, 0xB3),
            )
        }
    };

    t.surface = surface;
    t.text = text;
    t.border = border;
    t.state = state;
    t.status.accent = accent_tone;
    t.scrim = scrim;
    t.syntax.plain = text.primary;
    t.syntax.comment = text.tertiary;
    t.syntax.punctuation = text.secondary;
    #[cfg(feature = "charts")]
    {
        t.charts = ChartPalette {
            bg: to_rgba(surface.base),
            surface: to_rgba(surface.raised),
            grid: to_rgba(border.default),
            axis: to_rgba(border.strong),
            text: to_rgba(text.primary),
            text_muted: to_rgba(text.secondary),
            focus: to_rgba(border.focus),
            ..t.charts
        };
    }
    t
}
