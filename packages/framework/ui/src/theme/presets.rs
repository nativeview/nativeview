//! The resolved [`Theme`], brand presets, OS-following [`ThemeConfig`], and compile-time preset
//! table (4 polarities × 4 brands, all `const`).

use nativeview_abi::{ColorRgba, ColorScheme, ContrastLevel};
#[cfg(feature = "charts")]
use nativeview_charts::ChartPalette;
use nativeview_interop::ThemeContext;
#[cfg(feature = "charts")]
use nativeview_store::Rgba;
use nativeview_interop::traits::{TextScale, UiDensity};

use super::lch::{with_alpha, Oklch};
use super::platform_look::{ChromeMaterial, NeutralTint, PlatformLook};
use super::scale::{Accent, Polarity, Scale, Tone};
use super::tokens::{
    Border, Elevation, Motion, Radius, Spacing, StateLayer, Status, Surface, Syntax, Text,
    Typography,
};

/// Product family member; each brand derives its accent (and for [`AppBrand::Editorial`], warm
/// alabaster / archival obsidian surfaces and editorial typography) at compile time.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AppBrand {
    /// Standard NativeView Cobalt brand preset.
    #[default]
    Default,
    /// Documentation site brand preset.
    Docs,
    /// Studio IDE brand preset (Cyan accent).
    Studio,
    /// Swiss Editorial / Warm Alabaster (Light) and Archival Obsidian (Dark) palette with
    /// serif-paired typography and restrained archival status tones.
    Editorial,
}

impl AppBrand {
    /// All built-in brand presets in declaration order.
    pub const ALL: [Self; 4] = [Self::Default, Self::Docs, Self::Studio, Self::Editorial];

    /// Returns the default [`Accent`] hue for this brand.
    pub const fn accent(self) -> Accent {
        match self {
            Self::Default => Accent::COBALT,
            Self::Docs => Accent::COBALT,
            Self::Studio => Accent::CYAN,
            Self::Editorial => Accent::new(72.0, 0.008, 0.20),
        }
    }

    /// Brand corner-radius scale before Dynamic Type (Docs: 6 / 8 / 12 / 16 for rows, controls,
    /// cards, and sheets).
    pub const fn base_radius(self) -> Radius {
        match self {
            Self::Docs => Radius { sm: 6.0, md: 8.0, lg: 12.0, xl: 16.0, full: 999.0 },
            Self::Default | Self::Studio | Self::Editorial => Radius::DEFAULT,
        }
    }

    pub(crate) const fn base_typography(self) -> Typography {
        match self {
            Self::Editorial => Typography::EDITORIAL,
            Self::Default | Self::Docs | Self::Studio => Typography::DEFAULT,
        }
    }
}

/// User color-scheme preference; [`ThemeMode::System`] follows the OS.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_abi::ReprEnum)]
#[repr_enum(fallback = System)]
pub enum ThemeMode {
    /// Follow the operating system's light/dark preference.
    #[default]
    System = 0,
    /// Force light appearance.
    Light = 1,
    /// Force dark appearance.
    Dark = 2,
}

impl ThemeMode {
    /// Resolves this mode against the host `os` color scheme.
    pub const fn resolve(self, os: ColorScheme) -> ColorScheme {
        match self {
            Self::System => os,
            Self::Light => ColorScheme::Light,
            Self::Dark => ColorScheme::Dark,
        }
    }

    /// Stable token for persistence and DOM attributes (`system` / `light` / `dark`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    /// Inverse of [`Self::as_str`].
    pub fn parse(token: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.as_str() == token)
    }

    /// Short control label (`Auto` / `Light` / `Dark`).
    pub const fn label(self) -> &'static str {
        match self {
            Self::System => "Auto",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }
}

/// The host's current appearance (`nativeview-system-env` / trait environment).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Appearance {
    /// Host light or dark color scheme.
    pub scheme: ColorScheme,
    /// Host standard or high contrast preference.
    pub contrast: ContrastLevel,
}

impl Appearance {
    /// Standard-contrast light appearance.
    pub const LIGHT: Self = Self { scheme: ColorScheme::Light, contrast: ContrastLevel::Standard };
    /// Standard-contrast dark appearance.
    pub const DARK: Self = Self { scheme: ColorScheme::Dark, contrast: ContrastLevel::Standard };
}

/// Unresolved theme preferences: resolved against the OS [`Appearance`] by [`Self::resolve`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThemeConfig {
    /// Light, dark, or OS-following mode preference.
    pub mode: ThemeMode,
    /// `None` follows the OS contrast preference.
    pub contrast: Option<ContrastLevel>,
    /// Product brand preset.
    pub brand: AppBrand,
    /// Runtime accent override (e.g. Studio's per-workspace accent).
    pub accent: Option<Accent>,
    /// Spacing density preset.
    pub density: UiDensity,
    /// Floating chrome surface material preference (`Platform` / `Glass` / `Flat`).
    pub chrome_material: ChromeMaterial,
}

impl ThemeConfig {
    /// Creates a system-following [`ThemeConfig`] for `brand` at comfortable density.
    pub const fn new(brand: AppBrand) -> Self {
        Self {
            mode: ThemeMode::System,
            contrast: None,
            brand,
            accent: None,
            density: UiDensity::Comfortable,
            chrome_material: ChromeMaterial::Platform,
        }
    }

    /// Resolves these preferences against the host `os` appearance into a [`Theme`].
    pub const fn resolve(self, os: Appearance) -> Theme {
        let contrast = match self.contrast {
            Some(c) => c,
            None => os.contrast,
        };
        let theme = Theme::preset(Polarity::new(self.mode.resolve(os.scheme), contrast), self.brand)
            .with_density(self.density)
            .with_chrome_material(self.chrome_material);
        match self.accent {
            Some(accent) => theme.with_accent(accent),
            None => theme,
        }
    }
}

/// Complete resolved design-token set consumed by every `nativeview-ui` component, `nativeview-docs`, and
/// Studio. `Copy`: reading it from context never allocates.
///
/// # Examples
///
/// ```
/// use nativeview_ui::{Accent, Theme, UiDensity};
///
/// let theme = Theme::DARK
///     .with_accent(Accent::CYAN)
///     .with_density(UiDensity::Compact);
/// assert!(theme.is_dark());
/// assert_eq!(theme.density, UiDensity::Compact);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    /// Resolved light/dark and contrast polarity.
    pub polarity: Polarity,
    /// Brand family that seeded this theme.
    pub brand: AppBrand,
    /// Operating-system design language applied by [`Self::with_platform_look`].
    pub look: PlatformLook,
    /// Material preference for floating chrome surfaces (`Platform`, `Glass`, or `Flat`).
    pub chrome_material: ChromeMaterial,
    /// Active accent hue specification.
    pub accent: Accent,
    /// Background and surface elevation colors.
    pub surface: Surface,
    /// Translucent hover, active, and selection overlay tints.
    pub state: StateLayer,
    /// Foreground text colors.
    pub text: Text,
    /// Border and focus-ring colors.
    pub border: Border,
    /// Semantic accent, success, warning, danger, and info tones.
    pub status: Status,
    /// Syntax-highlighting token colors.
    pub syntax: Syntax,
    /// Palette for data-visualization charts.
    #[cfg(feature = "charts")]
    pub charts: ChartPalette,
    /// Modal backdrop scrim color.
    pub scrim: ColorRgba,
    /// Elevation shadow presets.
    pub elevation: Elevation,
    /// Typography scale and font stacks.
    pub typography: Typography,
    /// Density- and text-scaled spacing rhythm.
    pub spacing: Spacing,
    /// Corner-radius tokens.
    pub radius: Radius,
    /// Animation durations, easing curves, and drag springs.
    pub motion: Motion,
    /// Active layout density tier.
    pub density: UiDensity,
    /// Active sanitized Dynamic Type scale multiplier (`[0.5, 3.5]`, default `1.0`).
    pub text_scale: f32,
    explicit_text_scale: bool,
    base_radius: Radius,
}

impl Default for Theme {
    fn default() -> Self {
        Self::LIGHT
    }
}

const SUCCESS: Accent = Accent::GREEN;
const WARNING: Accent = Accent::AMBER;
const DANGER: Accent = Accent::RED;
const INFO: Accent = Accent::new(245.0, 0.16, 0.53);

pub(super) const fn syntax_hue(p: Polarity, hue: f32) -> ColorRgba {
    let (l, c) = p.profile().syntax;
    Oklch::new(l, c, hue).to_srgb()
}

#[cfg(feature = "charts")]
#[inline]
pub(super) const fn to_rgba(c: ColorRgba) -> Rgba {
    Rgba::new(c.r, c.g, c.b, c.a)
}

impl Theme {
    /// Default standard-contrast light theme preset.
    pub const LIGHT: Self = Self::build(Polarity::Light, AppBrand::Default);
    /// Default standard-contrast dark theme preset.
    pub const DARK: Self = Self::build(Polarity::Dark, AppBrand::Default);
    /// Default high-contrast light theme preset.
    pub const HIGH_CONTRAST_LIGHT: Self = Self::build(Polarity::HighContrastLight, AppBrand::Default);
    /// Default high-contrast dark theme preset.
    pub const HIGH_CONTRAST_DARK: Self = Self::build(Polarity::HighContrastDark, AppBrand::Default);

    const PRESETS: [[Self; 4]; 4] = {
        const fn row(p: Polarity) -> [Theme; 4] {
            [
                Theme::build(p, AppBrand::Default),
                Theme::build(p, AppBrand::Docs),
                Theme::build(p, AppBrand::Studio),
                Theme::build(p, AppBrand::Editorial),
            ]
        }
        [
            row(Polarity::Light),
            row(Polarity::Dark),
            row(Polarity::HighContrastLight),
            row(Polarity::HighContrastDark),
        ]
    };

    /// Compile-time preset lookup (a table index; no color math at runtime).
    pub const fn preset(polarity: Polarity, brand: AppBrand) -> Self {
        Self::PRESETS[polarity as usize][brand as usize]
    }

    /// Generates every token for `polarity` and `brand` from the shared base scales.
    pub const fn build(polarity: Polarity, brand: AppBrand) -> Self {
        if matches!(brand, AppBrand::Editorial) { return super::editorial::build_editorial(polarity); }
        Self::build_on(polarity, brand, NeutralTint::DEFAULT)
    }

    /// Generates every token for `polarity` and `brand` on the neutral scale tinted by `tint`
    /// (tertiary text included).
    pub(super) const fn build_on(polarity: Polarity, brand: AppBrand, tint: NeutralTint) -> Self {
        let n = Scale::neutral_tinted(polarity, tint);
        let p = polarity.profile();
        let dark = polarity.is_dark();
        let hc = polarity.is_high_contrast();
        let ink = n.step::<12>();
        let white = ColorRgba::WHITE;
        let (base, raised, overlay, sunken, subtle) = if dark {
            (n.step::<2>(), n.step::<3>(), n.step::<4>(), n.step::<1>(), n.step::<3>())
        } else {
            (white, white, white, n.step::<2>(), n.step::<2>())
        };
        let tertiary = Oklch::new(p.tertiary_l, tint.chroma(p.neutral_c[10]), tint.hue).to_srgb();
        let (hairline_subtle, hairline_default) = match polarity {
            Polarity::Light => (with_alpha(ink, 0x12), with_alpha(ink, 0x1f)),
            Polarity::Dark => (with_alpha(ink, 0x10), with_alpha(ink, 0x1a)),
            Polarity::HighContrastLight | Polarity::HighContrastDark => (n.step::<6>(), n.step::<7>()),
        };
        let (hover_a, active_a) = match polarity {
            Polarity::Light => (0x0b, 0x14),
            Polarity::Dark => (0x0e, 0x17),
            Polarity::HighContrastLight => (0x12, 0x20),
            Polarity::HighContrastDark => (0x1a, 0x2e),
        };
        let success = Tone::derive(polarity, SUCCESS);
        let warning = Tone::derive(polarity, WARNING);
        let danger = Tone::derive(polarity, DANGER);
        let theme = Self {
            polarity,
            brand,
            look: PlatformLook::Auto,
            chrome_material: ChromeMaterial::Platform,
            accent: brand.accent(),
            surface: Surface { canvas: n.step::<1>(), base, raised, overlay, sunken, subtle },
            state: StateLayer {
                hover: with_alpha(ink, hover_a),
                active: with_alpha(ink, active_a),
                selected: ColorRgba::TRANSPARENT,
            },
            text: Text {
                primary: ink,
                secondary: n.step::<11>(),
                tertiary,
                link: ColorRgba::TRANSPARENT,
                on_accent: ColorRgba::TRANSPARENT,
            },
            border: Border {
                subtle: hairline_subtle,
                default: hairline_default,
                strong: n.step::<8>(),
                focus: ColorRgba::TRANSPARENT,
            },
            status: Status {
                // Derived once by the trailing `with_accent(brand.accent())`.
                accent: Tone::UNSET,
                success,
                warning,
                danger,
                info: Tone::derive(polarity, INFO),
            },
            syntax: Syntax {
                plain: ink,
                keyword: syntax_hue(polarity, 302.0),
                type_name: syntax_hue(polarity, 222.0),
                string: syntax_hue(polarity, 145.0),
                comment: tertiary,
                number: syntax_hue(polarity, 50.0),
                function: syntax_hue(polarity, 258.0),
                macro_name: syntax_hue(polarity, 350.0),
                attribute: syntax_hue(polarity, 85.0),
                punctuation: n.step::<11>(),
                diff_add: success.text,
                diff_del: danger.text,
            },
            #[cfg(feature = "charts")]
            charts: ChartPalette {
                bg: to_rgba(base),
                surface: to_rgba(raised),
                grid: to_rgba(hairline_default),
                axis: to_rgba(n.step::<8>()),
                text: to_rgba(ink),
                text_muted: to_rgba(n.step::<11>()),
                focus: to_rgba(ColorRgba::TRANSPARENT),
                threshold: to_rgba(warning.text),
                series: [
                    to_rgba(syntax_hue(polarity, 222.0)),
                    to_rgba(syntax_hue(polarity, 145.0)),
                    to_rgba(syntax_hue(polarity, 50.0)),
                    to_rgba(syntax_hue(polarity, 295.0)),
                    to_rgba(syntax_hue(polarity, 355.0)),
                    to_rgba(syntax_hue(polarity, 258.0)),
                ],
            },
            scrim: if dark {
                ColorRgba::rgba(0, 0, 0, 0xb3)
            } else {
                with_alpha(n.step::<12>(), 0x73)
            },
            elevation: if hc {
                Elevation::FLAT
            } else if dark {
                Elevation::DARK
            } else {
                Elevation::LIGHT
            },
            typography: Typography::DEFAULT,
            spacing: Spacing::for_density(UiDensity::Comfortable),
            radius: brand.base_radius(),
            motion: Motion::DEFAULT,
            density: UiDensity::Comfortable,
            text_scale: TextScale::DEFAULT,
            explicit_text_scale: false,
            base_radius: brand.base_radius(),
        };
        theme.with_accent(brand.accent())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) const fn from_editorial_parts(
        polarity: Polarity,
        surface: Surface,
        state: StateLayer,
        text: Text,
        border: Border,
        status: Status,
        syntax: Syntax,
        #[cfg(feature = "charts")]
        charts: ChartPalette,
        scrim: ColorRgba,
        elevation: Elevation,
        typography: Typography,
        spacing: Spacing,
        radius: Radius,
        motion: Motion,
        density: UiDensity,
        text_scale: f32,
    ) -> Self {
        Self {
            polarity,
            brand: AppBrand::Editorial,
            look: PlatformLook::Auto,
            chrome_material: ChromeMaterial::Platform,
            accent: AppBrand::Editorial.accent(),
            surface,
            state,
            text,
            border,
            status,
            syntax,
            #[cfg(feature = "charts")]
            charts,
            scrim,
            elevation,
            typography,
            spacing,
            radius,
            motion,
            density,
            text_scale,
            explicit_text_scale: false,
            base_radius: radius,
        }
    }

    /// Re-derives every accent-bound role (tone, link, focus ring, selection layer) for `accent`.
    pub const fn with_accent(mut self, accent: Accent) -> Self {
        let tone = Tone::derive(self.polarity, accent);
        self.accent = accent;
        self.status.accent = tone;
        self.text.link = tone.text;
        self.text.on_accent = tone.on_solid;
        self.border.focus = Tone::focus(self.polarity, accent);
        #[cfg(feature = "charts")]
        { self.charts.focus = to_rgba(self.border.focus); }
        let selected_a = match self.polarity {
            Polarity::Light => 0x24,
            Polarity::Dark => 0x2e,
            Polarity::HighContrastLight => 0x22,
            Polarity::HighContrastDark => 0x38,
        };
        self.state.selected = with_alpha(tone.solid, selected_a);
        self
    }

    /// Copies every neutral-derived color role (surfaces, hover/active layers, text inks,
    /// hairlines, neutral syntax and chart roles, scrim) from `reference`.
    pub(super) const fn with_neutral_roles(mut self, reference: &Self) -> Self {
        self.surface = reference.surface;
        self.state.hover = reference.state.hover;
        self.state.active = reference.state.active;
        self.text.primary = reference.text.primary;
        self.text.secondary = reference.text.secondary;
        self.text.tertiary = reference.text.tertiary;
        self.border.subtle = reference.border.subtle;
        self.border.default = reference.border.default;
        self.border.strong = reference.border.strong;
        self.syntax.plain = reference.syntax.plain;
        self.syntax.comment = reference.syntax.comment;
        self.syntax.punctuation = reference.syntax.punctuation;
        #[cfg(feature = "charts")]
        { self.charts = ChartPalette { focus: self.charts.focus, threshold: self.charts.threshold, series: self.charts.series, ..reference.charts }; }
        self.scrim = reference.scrim;
        self
    }

    /// Unscaled base corner-radius scale (before Dynamic Type).
    pub const fn base_radius(&self) -> Radius {
        self.base_radius
    }

    /// Unscaled base spacing scale for this theme's active look and density.
    pub(super) const fn base_spacing(&self) -> Spacing {
        match self.look.spacing_override() {
            Some(sp) => sp,
            None => Spacing::for_density(self.density),
        }
    }

    /// Returns a copy of this theme with spacing re-derived for `density` (preserving look-owned
    /// spacing such as [`Spacing::TERMINAL`] when [`PlatformLook::Terminal`] is active).
    pub const fn with_density(mut self, density: UiDensity) -> Self {
        self.density = density;
        self.spacing = self.base_spacing().scaled(self.text_scale);
        self
    }

    /// Returns a copy of this theme using `radius` as its base corner-radius scale.
    pub const fn with_radius(mut self, radius: Radius) -> Self {
        self.base_radius = radius;
        self.radius = radius.scaled(self.text_scale);
        self
    }

    #[inline]
    const fn with_text_scale_inner(mut self, scale: f32, explicit: bool) -> Self {
        let s = TextScale::sanitize(scale);
        self.text_scale = s;
        if explicit {
            self.explicit_text_scale = true;
        }
        self.typography = Typography::scaled_from(self.brand.base_typography(), s);
        self.spacing = self.base_spacing().scaled(s);
        self.radius = self.base_radius.scaled(s);
        self
    }

    /// Derives a Dynamic-Type-scaled theme from canonical base tokens (idempotent, never
    /// double-scales, strictly 0 heap allocations).
    #[inline]
    pub const fn with_text_scale(self, scale: f32) -> Self {
        self.with_text_scale_inner(scale, true)
    }

    /// Applies an ambient [`TextScale`] trait value.
    ///
    /// Preserves an explicit [`Self::with_text_scale`] pin when `trait_scale` is at the default
    /// `1.0×` baseline; any non-default `trait_scale` rescales cleanly from canonical base tokens
    /// (`Typography::DEFAULT`) with zero double-scaling and zero heap allocations.
    #[inline]
    pub const fn apply_trait_text_scale(self, trait_scale: f32) -> Self {
        let s = TextScale::sanitize(trait_scale);
        let default_diff = s - 1.0;
        if self.explicit_text_scale && default_diff >= -f32::EPSILON && default_diff <= f32::EPSILON {
            return self;
        }
        let diff = self.text_scale - s;
        if diff >= -f32::EPSILON && diff <= f32::EPSILON {
            return self;
        }
        self.with_text_scale_inner(s, false)
    }

    /// Applies an explicit `<TraitScope::<TextScale>>` override unconditionally (including back
    /// to `1.0×` inside an explicitly scaled `ThemeProvider`), rescaling from canonical base
    /// tokens with zero double-scaling and zero heap allocations.
    #[inline]
    pub const fn apply_scoped_text_scale(self, scoped_scale: f32) -> Self {
        let s = TextScale::sanitize(scoped_scale);
        let diff = self.text_scale - s;
        if diff >= -f32::EPSILON && diff <= f32::EPSILON {
            return self;
        }
        self.with_text_scale_inner(s, false)
    }

    /// Scales a base minimum interactive control dimension (button/input height, icon button,
    /// checkbox, switch) smoothly with `self.text_scale` (`0` heap allocations).
    #[inline]
    pub const fn scaled_control_px(&self, base_px: f32) -> f32 {
        let s = TextScale::sanitize(self.text_scale);
        let factor = if s <= 1.0 {
            if s < 0.85 { 0.85 } else { s }
        } else {
            1.0 + (s - 1.0) * 0.65
        };
        base_px * factor
    }

    /// Maps an island/host [`ThemeContext`] (scheme with OS fallback, contrast, accent RGBA).
    pub const fn from_theme_context(ctx: &ThemeContext, os: ColorScheme, brand: AppBrand) -> Self {
        let scheme = match ctx.color_scheme {
            Some(s) => s,
            None => os,
        };
        let theme = Self::preset(Polarity::new(scheme, ctx.contrast), brand);
        if ctx.accent_rgba == 0 {
            theme
        } else {
            let [r, g, b, _] = ctx.accent_rgba.to_be_bytes();
            theme.with_accent(Accent::from_srgb(ColorRgba::rgb(r, g, b)))
        }
    }

    /// Returns the resolved light or dark [`ColorScheme`].
    pub const fn scheme(&self) -> ColorScheme {
        self.polarity.scheme()
    }

    /// Returns the resolved [`ContrastLevel`].
    pub const fn contrast(&self) -> ContrastLevel {
        self.polarity.contrast()
    }

    /// Returns `true` when this theme uses a dark polarity.
    pub const fn is_dark(&self) -> bool {
        self.polarity.is_dark()
    }

    /// Returns `true` when this theme uses a high-contrast polarity.
    pub const fn is_high_contrast(&self) -> bool {
        self.polarity.is_high_contrast()
    }

    /// WCAG 1.4.11 minimum for non-text boundaries and indicators in this polarity.
    pub const fn non_text_min(&self) -> f64 {
        if self.is_high_contrast() { 4.5 } else { 3.0 }
    }

    /// Hue-less tone for idle / unclassified states, built from neutral roles so every pairing
    /// meets the same contrast contract as the chromatic tones.
    pub const fn neutral_tone(&self) -> Tone {
        Tone {
            solid: self.text.secondary,
            on_solid: self.surface.base,
            subtle: self.surface.subtle,
            border: self.border.strong,
            text: self.text.secondary,
        }
    }
}
