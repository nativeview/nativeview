//! Copy-in theme pack: OKLCH Emerald Accent (`theme-emerald`).

use nativeview_abi::ColorRgba;
use nativeview_interop::traits::UiDensity;
use nativeview_ui::parts::preset_theme_provider;
use nativeview_ui::{Accent, PresentationPresetKey, Skin, ThemeMode, ThemePresetCode};
use nativeview_view::{component, AnyView, View};

/// Portable `nv1:...` preset code for the OKLCH Emerald theme pack.
#[must_use]
pub fn emerald_preset_code() -> ThemePresetCode {
    ThemePresetCode {
        skin: Skin::Precision,
        mode: ThemeMode::System,
        high_contrast: false,
        density: UiDensity::Comfortable,
        radius_px: 8,
        accent: Some(Accent::from_srgb(ColorRgba::rgb(0x10, 0xb9, 0x81))),
        presentation: PresentationPresetKey::Adaptive,
    }
}

/// Root provider applying the OKLCH Emerald theme pack.
#[component]
pub fn EmeraldThemeProvider(
    #[prop(default = ThemeMode::System)] mode: ThemeMode,
    children: AnyView,
) -> impl View {
    preset_theme_provider(emerald_preset_code(), mode, children)
}
