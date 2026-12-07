//! Theme/locale preset definitions, reactive context handles, and readout formatters for the
//! `nativeview-system-env` showcase.

use std::sync::Arc;

use nativeview_abi::{ColorScheme, ContrastLevel};
use nativeview_system_env::{
    parse_locale_tag, LocaleSnapshot, MemorySystemEnv, RawColorScheme, RawContrastLevel,
    RawThemeSnapshot, TextDirection, ThemeSnapshot,
};
use nativeview_ui::Appearance;

/// Optional reactive-context handle exposing the backing [`MemorySystemEnv`] on desktop preview
/// so interactive preset buttons can mutate the in-memory host before re-querying Direct-FFI.
#[derive(Clone)]
pub struct MemorySystemEnvHandle {
    memory: Arc<MemorySystemEnv>,
}

impl MemorySystemEnvHandle {
    /// Wraps a shared [`MemorySystemEnv`] handle.
    #[must_use]
    pub fn new(memory: Arc<MemorySystemEnv>) -> Self {
        Self { memory }
    }

    /// Clones the shared [`Arc<MemorySystemEnv>`].
    #[must_use]
    pub fn arc(&self) -> Arc<MemorySystemEnv> {
        Arc::clone(&self.memory)
    }
}

/// Interactive theme preset applied to [`MemorySystemEnv`] on desktop preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemePreset {
    pub test_id: &'static str,
    pub label: &'static str,
    pub snapshot: ThemeSnapshot,
}

/// Three desktop preview theme presets covering Light, Dark Retina, and Dark High Contrast.
pub const THEME_PRESETS: [ThemePreset; 3] = [
    ThemePreset {
        test_id: "preset-theme-light",
        label: "Light Standard",
        snapshot: ThemeSnapshot {
            color_scheme: Some(ColorScheme::Light),
            contrast: ContrastLevel::Standard,
            reduced_motion: false,
            reduced_transparency: false,
            accent_rgba: 0x007A_FFFF,
            font_scale_x1000: 1000,
            scale_factor_x100: 100,
        },
    },
    ThemePreset {
        test_id: "preset-theme-dark",
        label: "Dark Retina 2x",
        snapshot: ThemeSnapshot {
            color_scheme: Some(ColorScheme::Dark),
            contrast: ContrastLevel::Standard,
            reduced_motion: false,
            reduced_transparency: false,
            accent_rgba: 0x5E5C_E6FF,
            font_scale_x1000: 1250,
            scale_factor_x100: 200,
        },
    },
    ThemePreset {
        test_id: "preset-theme-high-contrast",
        label: "High Contrast + Reduced Motion",
        snapshot: ThemeSnapshot {
            color_scheme: Some(ColorScheme::Dark),
            contrast: ContrastLevel::High,
            reduced_motion: true,
            reduced_transparency: true,
            accent_rgba: 0xFFB8_00FF,
            font_scale_x1000: 1500,
            scale_factor_x100: 200,
        },
    },
];

/// Interactive locale preset applied to [`MemorySystemEnv`] on desktop preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalePreset {
    pub test_id: &'static str,
    pub label: &'static str,
    pub raw_tag: &'static str,
    pub timezone: &'static str,
    pub uses_24h_clock: bool,
}

/// Three locale presets covering LTR 12h (`en-US`), RTL 24h (`ar-EG`), and CJK 24h (`ja-JP`).
pub const LOCALE_PRESETS: [LocalePreset; 3] = [
    LocalePreset {
        test_id: "preset-locale-en",
        label: "en-US (LTR 12h)",
        raw_tag: "en_US.UTF-8",
        timezone: "America/New_York",
        uses_24h_clock: false,
    },
    LocalePreset {
        test_id: "preset-locale-ar",
        label: "ar-EG (RTL 24h)",
        raw_tag: "ar_EG.UTF-8",
        timezone: "Africa/Cairo",
        uses_24h_clock: true,
    },
    LocalePreset {
        test_id: "preset-locale-ja",
        label: "ja-JP (LTR 24h)",
        raw_tag: "ja-JP",
        timezone: "Asia/Tokyo",
        uses_24h_clock: true,
    },
];

impl LocalePreset {
    /// Parses this preset into a normalized [`LocaleSnapshot`] via [`parse_locale_tag`].
    #[must_use]
    pub fn to_snapshot(self) -> LocaleSnapshot {
        parse_locale_tag(
            self.raw_tag,
            Some(self.timezone.to_owned()),
            self.uses_24h_clock,
        )
    }
}

/// Live UI state hydrated from `DirectSystemEnvClient::get_theme` and `get_locale`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemEnvShowcaseState {
    pub raw_theme: Option<RawThemeSnapshot>,
    pub locale: Option<LocaleSnapshot>,
    pub event_updates: u32,
    pub last_op: String,
    pub status_line: String,
    pub has_error: bool,
}

impl Default for SystemEnvShowcaseState {
    fn default() -> Self {
        Self {
            raw_theme: None,
            locale: None,
            event_updates: 0,
            last_op: "Booting".to_owned(),
            status_line: "Status: Waiting for Direct-FFI host".to_owned(),
            has_error: false,
        }
    }
}

/// Resolves a live [`Appearance`] for [`nativeview_ui::ThemeProvider`] from `raw_theme`.
#[must_use]
pub fn resolve_showcase_appearance(raw_theme: Option<RawThemeSnapshot>) -> Appearance {
    let Some(raw) = raw_theme else {
        return Appearance::DARK;
    };
    let scheme = match raw.color_scheme {
        RawColorScheme::Light => ColorScheme::Light,
        RawColorScheme::Dark | RawColorScheme::Unspecified => ColorScheme::Dark,
    };
    let contrast = match raw.contrast {
        RawContrastLevel::High => ContrastLevel::High,
        RawContrastLevel::Standard => ContrastLevel::Standard,
    };
    Appearance { scheme, contrast }
}

/// Human-readable label for [`RawColorScheme`].
#[must_use]
pub const fn color_scheme_label(scheme: RawColorScheme) -> &'static str {
    match scheme {
        RawColorScheme::Unspecified => "Unspecified",
        RawColorScheme::Light => "Light",
        RawColorScheme::Dark => "Dark",
    }
}

/// Human-readable label for [`RawContrastLevel`].
#[must_use]
pub const fn contrast_label(contrast: RawContrastLevel) -> &'static str {
    match contrast {
        RawContrastLevel::Standard => "Standard",
        RawContrastLevel::High => "High",
    }
}

/// Human-readable label for [`TextDirection`].
#[must_use]
pub const fn direction_label(direction: TextDirection) -> &'static str {
    match direction {
        TextDirection::Ltr => "LTR",
        TextDirection::Rtl => "RTL",
    }
}

/// Formats a packed `0xRRGGBBAA` accent color as `#RRGGBBAA`.
#[must_use]
pub fn format_accent_hex(accent_rgba: u32) -> String {
    format!("#{accent_rgba:08X}")
}

/// Formats `font_scale_x1000` and `scale_factor_x100` (DPR) into a single metric readout.
#[must_use]
pub fn format_scale_metrics(raw: RawThemeSnapshot) -> String {
    let snap = ThemeSnapshot::from(raw);
    format!(
        "Scale: font={:.2}x ({}) | DPR={:.2}x ({})",
        snap.font_scale(),
        raw.font_scale_x1000,
        snap.scale_factor(),
        raw.scale_factor_x100,
    )
}
