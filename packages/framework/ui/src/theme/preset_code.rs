//! Portable, versioned design-system preset codes (`nv1:...`) inspired by `shadcn --preset` and
//! `tweakcn`.
//!
//! Encodes a complete [`StylePreset`], [`ThemeMode`], [`UiDensity`], base corner radius, optional
//! OKLCH [`Accent`], and [`PresentationPolicy`] into a compact URL-safe string with lossless
//! round-tripping and one-click Rust / `nativeview.toml` export.

use core::fmt;

use nativeview_abi::ColorRgba;
use nativeview_interop::traits::UiDensity;
use nativeview_style::{radii_from_base, SemanticRadius, ThemeOverride};

use crate::presentation::PresentationPolicy;
use crate::recipes::StylePreset;
use crate::theme::scale::Accent;
use crate::theme::{Theme, ThemeMode};

/// Presentation preset key stored inside a [`ThemePresetCode`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PresentationPresetKey {
    /// Always custom design-system chrome.
    #[default]
    Custom = 0,
    /// Platform-adaptive (`PresentationPolicy::ADAPTIVE`).
    Adaptive = 1,
    /// Always native popup where supported.
    NativePopup = 2,
    /// Full native leaf where supported.
    Native = 3,
}

impl PresentationPresetKey {
    /// Canonical lowercase identifier.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Custom => "custom",
            Self::Adaptive => "adaptive",
            Self::NativePopup => "native-popup",
            Self::Native => "native",
        }
    }

    /// Parses a canonical identifier.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "custom" => Some(Self::Custom),
            "adaptive" => Some(Self::Adaptive),
            "native-popup" => Some(Self::NativePopup),
            "native" => Some(Self::Native),
            _ => None,
        }
    }

    /// Converts to the corresponding [`PresentationPolicy`].
    #[inline]
    pub const fn to_policy(self) -> PresentationPolicy {
        match self {
            Self::Custom => PresentationPolicy::CUSTOM,
            Self::Adaptive => PresentationPolicy::ADAPTIVE,
            Self::NativePopup => PresentationPolicy::NATIVE_POPUP,
            Self::Native => PresentationPolicy::NATIVE,
        }
    }
}

/// Errors returned by [`ThemePresetCode::decode`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PresetCodeError {
    /// Missing `nv1:` version prefix.
    UnsupportedVersion,
    /// Invalid or missing field inside the preset string.
    InvalidField(&'static str),
}

impl fmt::Display for PresetCodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedVersion => write!(f, "unsupported preset code version (expected `nv1:`)"),
            Self::InvalidField(field) => write!(f, "invalid preset code field `{field}`"),
        }
    }
}

impl std::error::Error for PresetCodeError {}

/// Portable design-system configuration serialized as `nv1:<preset>:<mode>:<density>:r<radius>[:a<h>_<c>_<l>][:p<pres>]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThemePresetCode {
    /// Base aesthetic preset (`Precision`, `Shadcn`, `Editorial`, `Soft`, `HighContrast`).
    pub preset: StylePreset,
    /// Light / Dark / System mode.
    pub mode: ThemeMode,
    /// Spacing density (`Compact`, `Comfortable`, `Spacious`).
    pub density: UiDensity,
    /// Base corner radius in logical px (0..=32).
    pub radius_px: u8,
    /// Optional custom OKLCH accent override.
    pub accent: Option<Accent>,
    /// Presentation policy preset.
    pub presentation: PresentationPresetKey,
}

impl Default for ThemePresetCode {
    fn default() -> Self {
        Self {
            preset: StylePreset::Precision,
            mode: ThemeMode::System,
            density: UiDensity::Comfortable,
            radius_px: 8,
            accent: None,
            presentation: PresentationPresetKey::Custom,
        }
    }
}

impl ThemePresetCode {
    /// Encodes this configuration into a compact, URL-safe `nv1:...` string.
    #[must_use]
    pub fn encode(&self) -> String {
        let density = match self.density {
            UiDensity::Compact => "compact",
            UiDensity::Comfortable => "comfortable",
            UiDensity::Spacious => "spacious",
        };
        let mut out = format!(
            "nv1:{}:{}:{}:r{}",
            self.preset.id(),
            self.mode.as_str(),
            density,
            self.radius_px.min(32),
        );
        if let Some(acc) = self.accent {
            let h = acc.hue.round().clamp(0.0, 360.0) as u16;
            let c = (acc.chroma * 1000.0).round().clamp(0.0, 400.0) as u16;
            let l = (acc.solid_l * 100.0).round().clamp(0.0, 100.0) as u16;
            out.push_str(&format!(":a{h}_{c}_{l}"));
        }
        if self.presentation != PresentationPresetKey::Custom {
            out.push_str(&format!(":p{}", self.presentation.as_str()));
        }
        out
    }

    /// Decodes an `nv1:...` preset code string.
    pub fn decode(raw: &str) -> Result<Self, PresetCodeError> {
        let parts: Vec<&str> = raw.trim().split(':').collect();
        if parts.first().copied() != Some("nv1") {
            return Err(PresetCodeError::UnsupportedVersion);
        }
        if parts.len() < 5 {
            return Err(PresetCodeError::InvalidField("format"));
        }
        let preset = StylePreset::from_id(parts[1]).ok_or(PresetCodeError::InvalidField("preset"))?;
        let mode = ThemeMode::parse(parts[2]).ok_or(PresetCodeError::InvalidField("mode"))?;
        let density = match parts[3] {
            "compact" => UiDensity::Compact,
            "comfortable" => UiDensity::Comfortable,
            "spacious" => UiDensity::Spacious,
            _ => return Err(PresetCodeError::InvalidField("density")),
        };
        let radius_px = parts[4]
            .strip_prefix('r')
            .and_then(|s| s.parse::<u8>().ok())
            .filter(|&r| r <= 32)
            .ok_or(PresetCodeError::InvalidField("radius"))?;

        let mut accent = None;
        let mut presentation = PresentationPresetKey::Custom;
        for &part in &parts[5..] {
            if let Some(rest) = part.strip_prefix('a') {
                let nums: Vec<&str> = rest.split('_').collect();
                if nums.len() != 3 {
                    return Err(PresetCodeError::InvalidField("accent"));
                }
                let h = nums[0]
                    .parse::<u16>()
                    .map_err(|_| PresetCodeError::InvalidField("accent.hue"))?;
                let c = nums[1]
                    .parse::<u16>()
                    .map_err(|_| PresetCodeError::InvalidField("accent.chroma"))?;
                let l = nums[2]
                    .parse::<u16>()
                    .map_err(|_| PresetCodeError::InvalidField("accent.lightness"))?;
                accent = Some(Accent::new(f32::from(h), f32::from(c) / 1000.0, f32::from(l) / 100.0));
            } else if let Some(rest) = part.strip_prefix('p') {
                presentation = PresentationPresetKey::parse(rest)
                    .ok_or(PresetCodeError::InvalidField("presentation"))?;
            } else {
                return Err(PresetCodeError::InvalidField("extension"));
            }
        }

        Ok(Self {
            preset,
            mode,
            density,
            radius_px,
            accent,
            presentation,
        })
    }

    /// Resolves this preset code into a [`Theme`] for `dark` polarity.
    #[must_use]
    pub fn to_theme(&self, dark: bool) -> Theme {
        let mut theme = self.preset.theme(dark).with_density(self.density);
        if let Some(acc) = self.accent {
            theme = theme.with_accent(acc);
        }
        theme
    }

    /// Builds a [`ThemeOverride`] applying this code's radius scale on top of the active preset.
    #[must_use]
    pub fn to_theme_override(&self) -> ThemeOverride {
        let radii = radii_from_base(f32::from(self.radius_px));
        let mut ov = ThemeOverride::new().base_radius(f32::from(self.radius_px));
        for step in SemanticRadius::ALL {
            ov = ov.radius(step, radii[step.index()]);
        }
        ov
    }

    /// Returns the [`PresentationPolicy`] for this preset code.
    #[inline]
    pub const fn to_presentation_policy(&self) -> PresentationPolicy {
        self.presentation.to_policy()
    }

    /// Emits a copy-pasteable `UiProvider` Rust snippet for this preset configuration.
    #[must_use]
    pub fn to_rust_snippet(&self) -> String {
        let preset_ident = match self.preset {
            StylePreset::Precision => "StylePreset::Precision",
            StylePreset::Shadcn => "StylePreset::Shadcn",
            StylePreset::Editorial => "StylePreset::Editorial",
            StylePreset::Soft => "StylePreset::Soft",
            StylePreset::HighContrast => "StylePreset::HighContrast",
        };
        let mode_ident = match self.mode {
            ThemeMode::System => "ThemeMode::System",
            ThemeMode::Light => "ThemeMode::Light",
            ThemeMode::Dark => "ThemeMode::Dark",
        };
        let pres_ident = match self.presentation {
            PresentationPresetKey::Custom => "PresentationPolicy::CUSTOM",
            PresentationPresetKey::Adaptive => "PresentationPolicy::ADAPTIVE",
            PresentationPresetKey::NativePopup => "PresentationPolicy::NATIVE_POPUP",
            PresentationPresetKey::Native => "PresentationPolicy::NATIVE",
        };
        format!(
            "UiProvider(\n    preset: {preset_ident},\n    mode: {mode_ident},\n    presentation: {pres_ident},\n) {{\n    App()\n}}"
        )
    }

    /// Emits a copy-pasteable `[ui]` `nativeview.toml` snippet for this preset configuration.
    #[must_use]
    pub fn to_toml_snippet(&self) -> String {
        format!(
            "[ui]\ndir = \"src/ui\"\npreset = \"{}\"\n# preset_code = \"{}\"\n",
            self.preset.id(),
            self.encode()
        )
    }

    /// Convenience helper building an [`Accent`] from an sRGB color.
    #[inline]
    pub fn with_srgb_accent(mut self, color: ColorRgba) -> Self {
        self.accent = Some(Accent::from_srgb(color));
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_code_roundtrips_with_accent_and_presentation() {
        let code = ThemePresetCode {
            preset: StylePreset::Shadcn,
            mode: ThemeMode::Dark,
            density: UiDensity::Compact,
            radius_px: 12,
            accent: Some(Accent::new(250.0, 0.18, 0.55)),
            presentation: PresentationPresetKey::Adaptive,
        };
        let encoded = code.encode();
        assert_eq!(encoded, "nv1:shadcn:dark:compact:r12:a250_180_53:padaptive");
        let decoded = ThemePresetCode::decode(&encoded).expect("decode succeeds");
        assert_eq!(decoded.encode(), encoded);
        assert_eq!(decoded.preset, StylePreset::Shadcn);
        assert_eq!(decoded.mode, ThemeMode::Dark);
        assert_eq!(decoded.density, UiDensity::Compact);
        assert_eq!(decoded.radius_px, 12);
        assert_eq!(decoded.presentation, PresentationPresetKey::Adaptive);
        assert!(decoded.accent.is_some());
        assert!(decoded.to_theme(true).is_dark());
        assert!(decoded.to_rust_snippet().contains("StylePreset::Shadcn"));
        assert!(decoded.to_toml_snippet().contains("preset = \"shadcn\""));
    }

    #[test]
    fn preset_code_rejects_bad_version_and_fields() {
        assert_eq!(
            ThemePresetCode::decode("nv2:shadcn:dark:compact:r8"),
            Err(PresetCodeError::UnsupportedVersion)
        );
        assert_eq!(
            ThemePresetCode::decode("nv1:unknown:dark:compact:r8"),
            Err(PresetCodeError::InvalidField("preset"))
        );
        assert_eq!(
            ThemePresetCode::decode("nv1:shadcn:dark:compact:r99"),
            Err(PresetCodeError::InvalidField("radius"))
        );
    }
}
