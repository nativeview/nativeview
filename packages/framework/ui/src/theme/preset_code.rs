//! Portable, versioned design-system preset codes (`nv1:...`) inspired by `shadcn --preset` and
//! `tweakcn`.
//!
//! Encodes a complete [`Skin`], [`ThemeMode`], optional high-contrast polarity, [`UiDensity`], base corner radius, optional
//! OKLCH [`Accent`], and [`PresentationPolicy`] into a compact URL-safe string with lossless
//! round-tripping for discrete fields (optional OKLCH accents are quantized to `1°` hue /
//! `0.001` chroma / `0.01` lightness) and one-click Rust / `nativeview.toml` export.

use core::fmt;

use nativeview_abi::{ColorRgba, ColorScheme, ContrastLevel, Polarity};
use nativeview_interop::traits::UiDensity;
use nativeview_style::{radii_from_base, SemanticRadius, ThemeOverride};

use crate::presentation::PresentationPolicy;
use crate::theme::scale::Accent;
use crate::theme::{Skin, Theme, ThemeMode};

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
    /// All supported presentation preset keys in declaration order.
    pub const ALL: [Self; 4] = [
        Self::Custom,
        Self::Adaptive,
        Self::NativePopup,
        Self::Native,
    ];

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
        Self::ALL.into_iter().find(|key| key.as_str() == raw)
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

    /// Rust constant expression path for [`Self::to_policy`].
    #[inline]
    pub const fn policy_const_path(self) -> &'static str {
        [
            "PresentationPolicy::CUSTOM",
            "PresentationPolicy::ADAPTIVE",
            "PresentationPolicy::NATIVE_POPUP",
            "PresentationPolicy::NATIVE",
        ][self as usize]
    }
}

#[inline]
const fn density_token(density: UiDensity) -> &'static str {
    match density {
        UiDensity::Compact => "compact",
        UiDensity::Comfortable => "comfortable",
        UiDensity::Spacious => "spacious",
    }
}

#[inline]
fn parse_density_token(raw: &str) -> Option<UiDensity> {
    UiDensity::ALL
        .into_iter()
        .find(|&d| density_token(d) == raw)
}

#[inline]
fn parse_ascii_u8(raw: &str, max: u8) -> Option<u8> {
    (!raw.is_empty() && raw.bytes().all(|b| b.is_ascii_digit()))
        .then(|| raw.parse::<u8>().ok())
        .flatten()
        .filter(|&v| v <= max)
}

#[inline]
fn parse_ascii_u16(raw: &str, max: u16) -> Option<u16> {
    (!raw.is_empty() && raw.bytes().all(|b| b.is_ascii_digit()))
        .then(|| raw.parse::<u16>().ok())
        .flatten()
        .filter(|&v| v <= max)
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

/// Portable design-system configuration serialized as `nv1:<skin>:<mode>:<density>:r<radius>[:hc][:a<h>_<c>_<l>][:p<pres>]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThemePresetCode {
    /// Base aesthetic skin (`Precision`, `Shadcn`, `Editorial`, `Soft`).
    pub skin: Skin,
    /// Light / Dark / System mode.
    pub mode: ThemeMode,
    /// High-contrast accessibility override (`false` follows OS contrast).
    pub high_contrast: bool,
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
            skin: Skin::Precision,
            mode: ThemeMode::System,
            high_contrast: false,
            density: UiDensity::Comfortable,
            radius_px: 8,
            accent: None,
            presentation: PresentationPresetKey::Custom,
        }
    }
}

impl ThemePresetCode {
    /// Encodes this configuration into a compact, URL-safe `nv1:...` string.
    ///
    /// Discrete fields (`skin`, `mode`, `high_contrast`, `density`, `radius_px`, `presentation`)
    /// round-trip losslessly; optional OKLCH [`Accent`] overrides are quantized to `1°` hue
    /// (`0..360`), `0.001` chroma, and `0.01` lightness.
    #[must_use]
    pub fn encode(&self) -> String {
        let mut out = format!(
            "nv1:{}:{}:{}:r{}",
            self.skin.id(),
            self.mode.as_str(),
            density_token(self.density),
            self.radius_px.min(32),
        );
        if self.high_contrast {
            out.push_str(":hc");
        }
        if let Some(acc) = self.accent {
            let h = if acc.hue.is_finite() {
                (acc.hue.rem_euclid(360.0).round() as u16) % 360
            } else {
                0
            };
            let c = if acc.chroma.is_finite() {
                (acc.chroma * 1000.0).round().clamp(0.0, 400.0) as u16
            } else {
                0
            };
            let l = if acc.solid_l.is_finite() {
                (acc.solid_l * 100.0).round().clamp(0.0, 100.0) as u16
            } else {
                0
            };
            out.push_str(&format!(":a{h}_{c}_{l}"));
        }
        if self.presentation != PresentationPresetKey::Custom {
            out.push_str(&format!(":p{}", self.presentation.as_str()));
        }
        out
    }

    /// Decodes an `nv1:...` preset code string.
    pub fn decode(raw: &str) -> Result<Self, PresetCodeError> {
        let mut parts = raw.trim().split(':');
        if parts.next() != Some("nv1") {
            return Err(PresetCodeError::UnsupportedVersion);
        }
        let (Some(skin_s), Some(mode_s), Some(density_s), Some(radius_s)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(PresetCodeError::InvalidField("format"));
        };
        let skin = Skin::from_id(skin_s).ok_or(PresetCodeError::InvalidField("skin"))?;
        let mode = ThemeMode::parse(mode_s).ok_or(PresetCodeError::InvalidField("mode"))?;
        let density =
            parse_density_token(density_s).ok_or(PresetCodeError::InvalidField("density"))?;
        let radius_px = radius_s
            .strip_prefix('r')
            .and_then(|s| parse_ascii_u8(s, 32))
            .ok_or(PresetCodeError::InvalidField("radius"))?;

        let mut high_contrast = false;
        let mut accent = None;
        let mut presentation = None;
        for part in parts {
            if part == "hc" {
                if high_contrast {
                    return Err(PresetCodeError::InvalidField("contrast"));
                }
                high_contrast = true;
            } else if let Some(rest) = part.strip_prefix('a') {
                if accent.is_some() {
                    return Err(PresetCodeError::InvalidField("accent"));
                }
                let mut nums = rest.split('_');
                let (Some(h_s), Some(c_s), Some(l_s), None) =
                    (nums.next(), nums.next(), nums.next(), nums.next())
                else {
                    return Err(PresetCodeError::InvalidField("accent"));
                };
                let h =
                    parse_ascii_u16(h_s, 360).ok_or(PresetCodeError::InvalidField("accent.hue"))?;
                let c = parse_ascii_u16(c_s, 400)
                    .ok_or(PresetCodeError::InvalidField("accent.chroma"))?;
                let l = parse_ascii_u16(l_s, 100)
                    .ok_or(PresetCodeError::InvalidField("accent.lightness"))?;
                accent = Some(Accent::new(f32::from(h), f32::from(c) / 1000.0, f32::from(l) / 100.0));
            } else if let Some(rest) = part.strip_prefix('p') {
                if presentation.is_some() {
                    return Err(PresetCodeError::InvalidField("presentation"));
                }
                presentation = Some(
                    PresentationPresetKey::parse(rest)
                        .ok_or(PresetCodeError::InvalidField("presentation"))?,
                );
            } else {
                return Err(PresetCodeError::InvalidField("extension"));
            }
        }

        Ok(Self {
            skin,
            mode,
            high_contrast,
            density,
            radius_px,
            accent,
            presentation: presentation.unwrap_or(PresentationPresetKey::Custom),
        })
    }

    /// Resolves this preset code into a [`Theme`] for `dark` polarity.
    #[must_use]
    pub fn to_theme(&self, dark: bool) -> Theme {
        let scheme = if dark {
            ColorScheme::Dark
        } else {
            ColorScheme::Light
        };
        let contrast = if self.high_contrast {
            ContrastLevel::High
        } else {
            ContrastLevel::Standard
        };
        let polarity = Polarity::new(scheme, contrast);
        let mut theme = self.skin.theme(polarity).with_density(self.density);
        if let Some(acc) = self.accent {
            theme = theme.with_accent(acc);
        }
        theme
    }

    /// Builds a [`ThemeOverride`] applying this code's radius scale on top of the active skin.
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

    /// Emits a copy-pasteable `UiProvider` Rust snippet preserving every configured field.
    #[must_use]
    pub fn to_rust_snippet(&self) -> String {
        let mut out = format!(
            "UiProvider(\n    skin: Skin::{:?},\n    mode: ThemeMode::{:?},\n",
            self.skin, self.mode,
        );
        if self.high_contrast {
            out.push_str("    contrast: ContrastLevel::High,\n");
        }
        if let Some(acc) = self.accent {
            let clean = Accent::new(acc.hue, acc.chroma, acc.solid_l);
            out.push_str(&format!(
                "    accent: Accent::new({:.1}, {:.3}, {:.2}),\n",
                clean.hue, clean.chroma, clean.solid_l,
            ));
        }
        out.push_str(&format!(
            "    density: UiDensity::{:?},\n    theme_override: ThemeOverride::new().base_radius({}.0),\n    presentation: {},\n) {{\n    App()\n}}",
            self.density,
            self.radius_px.min(32),
            self.presentation.policy_const_path(),
        ));
        out
    }

    /// Emits a copy-pasteable `[ui]` `nativeview.toml` snippet for this preset configuration.
    #[must_use]
    pub fn to_toml_snippet(&self) -> String {
        format!("[ui]\ndir = \"src/ui\"\npreset = \"{}\"\n", self.encode())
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
            skin: Skin::Shadcn,
            mode: ThemeMode::Dark,
            high_contrast: false,
            density: UiDensity::Compact,
            radius_px: 12,
            accent: Some(Accent::new(250.0, 0.18, 0.55)),
            presentation: PresentationPresetKey::Adaptive,
        };
        let encoded = code.encode();
        assert_eq!(encoded, "nv1:shadcn:dark:compact:r12:a250_180_53:padaptive");
        let decoded = ThemePresetCode::decode(&encoded).expect("decode succeeds");
        assert_eq!(decoded.encode(), encoded);
        assert_eq!(decoded.skin, Skin::Shadcn);
        assert_eq!(decoded.mode, ThemeMode::Dark);
        assert!(!decoded.high_contrast);
        assert_eq!(decoded.density, UiDensity::Compact);
        assert_eq!(decoded.radius_px, 12);
        assert_eq!(decoded.presentation, PresentationPresetKey::Adaptive);
        assert!(decoded.accent.is_some());
        assert!(decoded.to_theme(true).is_dark());
        let rust = decoded.to_rust_snippet();
        assert!(rust.contains("skin: Skin::Shadcn,"));
        assert!(rust.contains("mode: ThemeMode::Dark,"));
        assert!(rust.contains("accent: Accent::new(250.0, 0.180, 0.53),"));
        assert!(rust.contains("density: UiDensity::Compact,"));
        assert!(rust.contains("theme_override: ThemeOverride::new().base_radius(12.0),"));
        assert!(rust.contains("presentation: PresentationPolicy::ADAPTIVE,"));
        assert_eq!(
            decoded.to_toml_snippet(),
            format!("[ui]\ndir = \"src/ui\"\npreset = \"{encoded}\"\n")
        );

        let hc = ThemePresetCode {
            skin: Skin::Editorial,
            high_contrast: true,
            ..code
        };
        let hc_enc = hc.encode();
        assert!(hc_enc.contains(":hc:"));
        let hc_dec = ThemePresetCode::decode(&hc_enc).expect("hc decode");
        assert!(hc_dec.high_contrast);
        assert!(hc_dec.to_theme(true).is_high_contrast());
        assert!(hc_dec.to_rust_snippet().contains("contrast: ContrastLevel::High,"));
    }

    #[test]
    fn to_rust_snippet_omits_accent_when_none_and_keeps_density_and_radius() {
        let code = ThemePresetCode {
            skin: Skin::Editorial,
            mode: ThemeMode::Light,
            high_contrast: false,
            density: UiDensity::Spacious,
            radius_px: 4,
            accent: None,
            presentation: PresentationPresetKey::NativePopup,
        };
        let rust = code.to_rust_snippet();
        assert!(!rust.contains("accent:"));
        assert!(rust.contains("skin: Skin::Editorial,"));
        assert!(rust.contains("mode: ThemeMode::Light,"));
        assert!(rust.contains("density: UiDensity::Spacious,"));
        assert!(rust.contains("theme_override: ThemeOverride::new().base_radius(4.0),"));
        assert!(rust.contains("presentation: PresentationPolicy::NATIVE_POPUP,"));
    }

    #[test]
    fn preset_code_validates_accent_bounds_and_rejects_duplicate_segments() {
        // Boundary maxima succeed.
        assert!(ThemePresetCode::decode("nv1:shadcn:dark:compact:r32:a360_400_100").is_ok());

        // Out-of-bounds hue, chroma, and lightness fail with specific field tags.
        assert_eq!(
            ThemePresetCode::decode("nv1:shadcn:dark:compact:r8:a361_180_53"),
            Err(PresetCodeError::InvalidField("accent.hue"))
        );
        assert_eq!(
            ThemePresetCode::decode("nv1:shadcn:dark:compact:r8:a250_401_53"),
            Err(PresetCodeError::InvalidField("accent.chroma"))
        );
        assert_eq!(
            ThemePresetCode::decode("nv1:shadcn:dark:compact:r8:a250_180_101"),
            Err(PresetCodeError::InvalidField("accent.lightness"))
        );

        // Duplicate extension segments are rejected (including `:pcustom:pcustom`).
        assert_eq!(
            ThemePresetCode::decode("nv1:shadcn:dark:compact:r8:a250_180_53:a200_150_50"),
            Err(PresetCodeError::InvalidField("accent"))
        );
        assert_eq!(
            ThemePresetCode::decode("nv1:shadcn:dark:compact:r8:padaptive:pnative"),
            Err(PresetCodeError::InvalidField("presentation"))
        );
        assert_eq!(
            ThemePresetCode::decode("nv1:shadcn:dark:compact:r8:pcustom:pcustom"),
            Err(PresetCodeError::InvalidField("presentation"))
        );
        assert_eq!(
            ThemePresetCode::decode("nv1:shadcn:dark:compact:r8:xfoo"),
            Err(PresetCodeError::InvalidField("extension"))
        );
    }

    #[test]
    fn presentation_preset_key_roundtrips_all_variants() {
        for key in PresentationPresetKey::ALL {
            assert_eq!(PresentationPresetKey::parse(key.as_str()), Some(key));
        }
        assert_eq!(PresentationPresetKey::parse("invalid"), None);
    }

    #[test]
    fn crate_root_and_prelude_reexport_preset_code_and_snippet_types() {
        let key: crate::PresentationPresetKey = crate::PresentationPresetKey::Adaptive;
        let _ov: crate::ThemeOverride = crate::ThemeOverride::new().base_radius(8.0);
        let code: crate::ThemePresetCode = crate::ThemePresetCode {
            presentation: key,
            ..crate::ThemePresetCode::default()
        };
        let err: Result<crate::ThemePresetCode, crate::PresetCodeError> =
            crate::ThemePresetCode::decode("bad");
        assert_eq!(err, Err(crate::PresetCodeError::UnsupportedVersion));
        assert!(code.encode().starts_with("nv1:"));

        // Verify everything emitted by `to_rust_snippet()` + `ThemeStudio` is in `prelude`.
        {
            use crate::prelude::*;
            let _: fn() -> ThemeOverride = ThemeOverride::new;
            let _d: UiDensity = UiDensity::Compact;
            let _s: Skin = Skin::Shadcn;
            let _m: ThemeMode = ThemeMode::Dark;
            let _a: Accent = Accent::COBALT;
            let _pol: PresentationPolicy = PresentationPolicy::ADAPTIVE;
            #[cfg(all(feature = "button", feature = "toggle"))]
            let _ = ThemeStudio::builder();
            let _ = UiProvider::builder();
        }
    }

    #[test]
    fn preset_code_rejects_bad_version_and_fields() {
        assert_eq!(
            ThemePresetCode::decode("nv2:shadcn:dark:compact:r8"),
            Err(PresetCodeError::UnsupportedVersion)
        );
        assert_eq!(
            ThemePresetCode::decode("nv1:shadcn:dark"),
            Err(PresetCodeError::InvalidField("format"))
        );
        assert_eq!(
            ThemePresetCode::decode("nv1:unknown:dark:compact:r8"),
            Err(PresetCodeError::InvalidField("skin"))
        );
        assert_eq!(
            ThemePresetCode::decode("nv1:shadcn:dark:compact:r99"),
            Err(PresetCodeError::InvalidField("radius"))
        );
        // Leading '+' signs are rejected in all numeric fields.
        assert_eq!(
            ThemePresetCode::decode("nv1:shadcn:dark:compact:r+8"),
            Err(PresetCodeError::InvalidField("radius"))
        );
        assert_eq!(
            ThemePresetCode::decode("nv1:shadcn:dark:compact:r8:a+250_180_53"),
            Err(PresetCodeError::InvalidField("accent.hue"))
        );
        assert_eq!(
            ThemePresetCode::decode("nv1:shadcn:dark:compact:r8:a250_+180_53"),
            Err(PresetCodeError::InvalidField("accent.chroma"))
        );
        assert_eq!(
            ThemePresetCode::decode("nv1:shadcn:dark:compact:r8:a250_180_+53"),
            Err(PresetCodeError::InvalidField("accent.lightness"))
        );
    }

    #[test]
    fn encode_wraps_hue_modulo_360_and_rust_snippet_sanitizes_non_finite_accent() {
        let near_wrap = ThemePresetCode {
            accent: Some(Accent::new(359.7, 0.18, 0.53)),
            ..ThemePresetCode::default()
        };
        let encoded = near_wrap.encode();
        assert!(encoded.ends_with(":a0_180_53"), "got {encoded}");
        let decoded = ThemePresetCode::decode(&encoded).expect("decode wraps cleanly");
        assert_eq!(decoded.encode(), encoded, "round-trip must be idempotent");

        let non_finite = ThemePresetCode {
            accent: Some(Accent {
                hue: f32::NAN,
                chroma: f32::INFINITY,
                solid_l: f32::NEG_INFINITY,
            }),
            ..ThemePresetCode::default()
        };
        let rust = non_finite.to_rust_snippet();
        assert!(!rust.contains("NaN") && !rust.contains("inf"), "got {rust}");
        assert!(rust.contains("accent: Accent::new(0.0,"));
        assert!(non_finite.encode().contains(":a0_0_0"));
    }
}
