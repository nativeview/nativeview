//! The resolved [`Theme`] and compile-time preset table (4 polarities × 4 skins, all `const`).

use nativeview_abi::{ColorRgba, ColorScheme, ContrastLevel};
#[cfg(feature = "charts")]
use nativeview_charts::ChartPalette;
use nativeview_interop::ThemeContext;
#[cfg(any(feature = "charts", feature = "icons"))]
use nativeview_store::Rgba;
use nativeview_interop::traits::{TextScale, UiDensity};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::BlendMode;

use super::lch::{with_alpha, Oklch};
use super::platform_look::{ChromeMaterial, NeutralTint, PlatformLook};
use super::scale::{polarity_profile, Accent, Polarity, Scale, Tone};
use super::skin::{build_shadcn, soft_neutral_tint, Skin, TenantBrand};
use super::tokens::{
    Border, Elevation, Motion, Radius, Spacing, StateLayer, Status, Surface, Syntax, Text,
    Typography,
};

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
    /// Aesthetic skin that seeded this theme (`Precision`, `Shadcn`, `Editorial`, `Soft`).
    pub skin: Skin,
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
    pub(super) base_radius: Radius,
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
    let (l, c) = polarity_profile(p).syntax;
    Oklch::new(l, c, hue).to_srgb()
}

#[cfg(any(feature = "charts", feature = "icons"))]
#[inline]
pub(crate) const fn to_rgba(c: ColorRgba) -> Rgba {
    Rgba::new(c.r, c.g, c.b, c.a)
}

impl Theme {
    /// Default standard-contrast light theme preset (`Precision × Light`).
    pub const LIGHT: Self = Self::build(Polarity::Light, Skin::Precision);
    /// Default standard-contrast dark theme preset (`Precision × Dark`).
    pub const DARK: Self = Self::build(Polarity::Dark, Skin::Precision);
    /// Default high-contrast light theme preset (`Precision × HighContrastLight`).
    pub const HIGH_CONTRAST_LIGHT: Self = Self::build(Polarity::HighContrastLight, Skin::Precision);
    /// Default high-contrast dark theme preset (`Precision × HighContrastDark`).
    pub const HIGH_CONTRAST_DARK: Self = Self::build(Polarity::HighContrastDark, Skin::Precision);

    const PRESETS: [[Self; 4]; 4] = {
        const fn row(p: Polarity) -> [Theme; 4] {
            [
                Theme::build(p, Skin::Precision),
                Theme::build(p, Skin::Shadcn),
                Theme::build(p, Skin::Editorial),
                Theme::build(p, Skin::Soft),
            ]
        }
        [
            row(Polarity::Light),
            row(Polarity::Dark),
            row(Polarity::HighContrastLight),
            row(Polarity::HighContrastDark),
        ]
    };

    /// Compile-time preset lookup (a 2D table index over `Polarity × Skin`; zero runtime math).
    pub const fn preset(polarity: Polarity, skin: Skin) -> Self {
        Self::PRESETS[polarity as usize][skin as usize]
    }

    /// Generates every token for `(polarity, skin)` from the shared base scales.
    pub const fn build(polarity: Polarity, skin: Skin) -> Self {
        match skin {
            Skin::Precision => Self::build_on(polarity, Skin::Precision, NeutralTint::DEFAULT),
            Skin::Shadcn => build_shadcn(polarity),
            Skin::Editorial => super::editorial::build_editorial(polarity),
            Skin::Soft => Self::build_on(polarity, Skin::Soft, soft_neutral_tint(polarity)),
        }
    }

    /// Generates every token for `(polarity, skin)` on the neutral scale tinted by `tint`
    /// (tertiary text included).
    pub(super) const fn build_on(polarity: Polarity, skin: Skin, tint: NeutralTint) -> Self {
        let n = Scale::neutral_tinted(polarity, tint);
        let p = polarity_profile(polarity);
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
            skin,
            look: PlatformLook::Auto,
            chrome_material: ChromeMaterial::Platform,
            accent: skin.default_accent(),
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
                // Derived once by the trailing `with_accent(skin.default_accent())`.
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
            typography: skin.base_typography(),
            spacing: skin.base_spacing(UiDensity::Comfortable),
            radius: skin.base_radius(),
            motion: Motion::DEFAULT,
            density: UiDensity::Comfortable,
            text_scale: TextScale::DEFAULT,
            base_radius: skin.base_radius(),
        };
        theme.with_accent(skin.default_accent())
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
            skin: Skin::Editorial,
            look: PlatformLook::Auto,
            chrome_material: ChromeMaterial::Platform,
            accent: Skin::Editorial.default_accent(),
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
            base_radius: radius,
        }
    }

    /// Layers a contrast-clamped runtime [`TenantBrand`] override onto this theme (accent roles,
    /// optional corner-radius scale, and optional neutral surface hue tint in standard contrast).
    pub const fn with_tenant(mut self, tenant: TenantBrand) -> Self {
        if let Some(hue) = tenant.neutral_hue
            && !self.polarity.is_high_contrast()
        {
            let tinted = Self::build_on(
                self.polarity,
                self.skin,
                NeutralTint {
                    hue,
                    chroma_scale: 1.0,
                    chroma_add: 0.004,
                },
            );
            self = self.with_neutral_roles(&tinted);
        }
        self = self.with_accent(tenant.primary);
        if let Some(r) = tenant.radius {
            self = self.with_radius(r);
        }
        if let Some(el) = tenant.elevation {
            self.elevation = el;
        }
        self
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

    /// Unscaled base spacing scale for this theme's active look, skin, and density.
    pub(super) const fn base_spacing(&self) -> Spacing {
        match self.look.spacing_override() {
            Some(sp) => sp,
            None => self.skin.base_spacing(self.density),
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
    const fn with_text_scale_inner(mut self, scale: f32) -> Self {
        let s = TextScale::sanitize(scale);
        self.text_scale = s;
        self.typography = Typography::scaled_from(self.skin.base_typography(), s);
        self.spacing = self.base_spacing().scaled(s);
        self.radius = self.base_radius.scaled(s);
        self
    }

    /// Derives a Dynamic-Type-scaled theme from canonical base tokens (idempotent, never
    /// double-scales, strictly 0 heap allocations).
    #[inline]
    pub const fn with_text_scale(self, scale: f32) -> Self {
        self.with_text_scale_inner(scale)
    }

    /// Applies an ambient [`TextScale`] trait value.
    ///
    /// Preserves any pre-scaled theme (`with_text_scale` or `apply_trait_text_scale`) when
    /// `trait_scale` is at the default `1.0×` baseline; any non-default `trait_scale` rescales
    /// cleanly from the skin's canonical base tokens (`self.skin.base_typography()`) with zero
    /// double-scaling and zero heap allocations.
    #[inline]
    pub const fn apply_trait_text_scale(self, trait_scale: f32) -> Self {
        let s = TextScale::sanitize(trait_scale);
        let default_diff = s - 1.0;
        if default_diff >= -f32::EPSILON && default_diff <= f32::EPSILON {
            return self;
        }
        let diff = self.text_scale - s;
        if diff >= -f32::EPSILON && diff <= f32::EPSILON {
            return self;
        }
        self.with_text_scale_inner(s)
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
        self.with_text_scale_inner(s)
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
    pub const fn from_theme_context(ctx: &ThemeContext, os: ColorScheme, skin: Skin) -> Self {
        let scheme = match ctx.color_scheme {
            Some(s) => s,
            None => os,
        };
        let theme = Self::preset(Polarity::new(scheme, ctx.contrast), skin);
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

    /// Resolves the foreground color for chromatic muted secondary labels rendered over tinted,
    /// glass, or photo surfaces (falling back to opaque [`Text::secondary`] under forced colors
    /// or high-contrast polarities).
    #[inline]
    #[must_use]
    pub const fn chromatic_muted_text_color(&self, forced_colors: bool) -> ColorRgba {
        if forced_colors || self.is_high_contrast() {
            self.text.secondary
        } else if self.is_dark() {
            with_alpha(self.text.primary, 0xB8)
        } else {
            with_alpha(self.text.secondary, 0xD8)
        }
    }

    /// Resolves the blend mode for chromatic muted secondary labels:
    /// - Dark standard polarities use [`BlendMode::PlusLighter`] so light translucent ink lifts
    ///   luminance while inheriting underlying surface hue without muddy opacity wash.
    /// - Light standard polarities use [`BlendMode::Multiply`] so dark ink darkens and absorbs the
    ///   light tinted surface while preserving WCAG AA (`>= 4.5:1`) contrast (never washing light
    ///   text toward white).
    /// - Forced-colors and high-contrast polarities fall back to opaque [`BlendMode::Normal`].
    #[inline]
    #[must_use]
    pub const fn chromatic_muted_text_blend(&self, forced_colors: bool) -> BlendMode {
        if forced_colors || self.is_high_contrast() {
            BlendMode::Normal
        } else if self.is_dark() {
            BlendMode::PlusLighter
        } else {
            BlendMode::Multiply
        }
    }

    /// Builds a [`TypedStyle`] configuring `plus-lighter` chromatic muted secondary text with
    /// automatic forced-colors / high-contrast opaque fallback.
    #[inline]
    #[must_use]
    pub fn chromatic_muted_text_style(&self, forced_colors: bool) -> TypedStyle {
        TypedStyle::new()
            .color(self.chromatic_muted_text_color(forced_colors))
            .mix_blend_mode(self.chromatic_muted_text_blend(forced_colors))
    }
}
