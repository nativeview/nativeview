//! User theme-mode preference, host [`Appearance`], and unresolved orthogonal [`ThemeConfig`].

use nativeview_abi::{ColorScheme, ContrastLevel};
use nativeview_interop::traits::UiDensity;

use super::platform_look::ChromeMaterial;
use super::presets::Theme;
use super::scale::{Accent, Polarity};
use super::skin::{Skin, TenantBrand};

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

/// Unresolved orthogonal theme configuration (`Skin × Polarity × TenantBrand`): resolved against
/// the OS [`Appearance`] by [`Self::resolve`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThemeConfig {
    /// Visual aesthetic skin (`Precision`, `Shadcn`, `Editorial`, `Soft`).
    pub skin: Skin,
    /// Light, dark, or OS-following mode preference.
    pub mode: ThemeMode,
    /// `None` follows the OS contrast preference.
    pub contrast: Option<ContrastLevel>,
    /// Optional runtime contrast-clamped tenant brand override.
    pub tenant: Option<TenantBrand>,
    /// Optional standalone accent override (takes precedence over `tenant.primary` if both set).
    pub accent: Option<Accent>,
    /// Spacing density preset.
    pub density: UiDensity,
    /// Floating chrome surface material preference (`Platform` / `Glass` / `Flat`).
    pub chrome_material: ChromeMaterial,
}

impl Default for ThemeConfig {
    #[inline]
    fn default() -> Self {
        Self::new(Skin::Precision)
    }
}

impl ThemeConfig {
    /// Creates a system-following [`ThemeConfig`] for `skin` at comfortable density.
    pub const fn new(skin: Skin) -> Self {
        Self {
            skin,
            mode: ThemeMode::System,
            contrast: None,
            tenant: None,
            accent: None,
            density: UiDensity::Comfortable,
            chrome_material: ChromeMaterial::Platform,
        }
    }

    /// Sets the light/dark/system [`ThemeMode`].
    #[inline]
    pub const fn with_mode(mut self, mode: ThemeMode) -> Self {
        self.mode = mode;
        self
    }

    /// Fixes an explicit [`Polarity`] (`mode` + `contrast`).
    #[inline]
    pub const fn with_polarity(mut self, polarity: Polarity) -> Self {
        self.mode = match polarity.scheme() {
            ColorScheme::Light => ThemeMode::Light,
            ColorScheme::Dark => ThemeMode::Dark,
        };
        self.contrast = Some(polarity.contrast());
        self
    }

    /// Sets an explicit [`ContrastLevel`] override (`Standard` or `High`).
    #[inline]
    pub const fn with_contrast(mut self, contrast: ContrastLevel) -> Self {
        self.contrast = Some(contrast);
        self
    }

    /// Applies an orthogonal runtime [`TenantBrand`] override.
    #[inline]
    pub const fn with_tenant(mut self, tenant: TenantBrand) -> Self {
        self.tenant = Some(tenant);
        self
    }

    /// Sets a runtime [`Accent`] override.
    #[inline]
    pub const fn with_accent(mut self, accent: Accent) -> Self {
        self.accent = Some(accent);
        self
    }

    /// Sets the layout [`UiDensity`].
    #[inline]
    pub const fn with_density(mut self, density: UiDensity) -> Self {
        self.density = density;
        self
    }

    /// Sets the floating [`ChromeMaterial`].
    #[inline]
    pub const fn with_chrome_material(mut self, material: ChromeMaterial) -> Self {
        self.chrome_material = material;
        self
    }

    /// Resolves these preferences against the host `os` appearance into a [`Theme`].
    pub const fn resolve(self, os: Appearance) -> Theme {
        let contrast = match self.contrast {
            Some(c) => c,
            None => os.contrast,
        };
        let mut theme = Theme::preset(Polarity::new(self.mode.resolve(os.scheme), contrast), self.skin)
            .with_density(self.density)
            .with_chrome_material(self.chrome_material);
        if let Some(tenant) = self.tenant {
            theme = theme.with_tenant(tenant);
        }
        match self.accent {
            Some(accent) => theme.with_accent(accent),
            None => theme,
        }
    }
}
