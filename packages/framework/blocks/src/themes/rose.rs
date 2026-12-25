//! Copy-in theme pack: OKLCH Rose Accent (`theme-rose`).

use nativeview_abi::ColorRgba;
use nativeview_interop::traits::UiDensity;
use nativeview_ui::parts::preset_theme_provider;
use nativeview_ui::{Accent, PresentationPresetKey, Skin, ThemeMode, ThemePresetCode};
use nativeview_view::{component, AnyView, View};

/// Portable `nv1:...` preset code for the OKLCH Rose theme pack.
#[must_use]
pub fn rose_preset_code() -> ThemePresetCode {
    ThemePresetCode {
        skin: Skin::Shadcn,
        mode: ThemeMode::System,
        high_contrast: false,
        density: UiDensity::Comfortable,
        radius_px: 8,
        accent: Some(Accent::from_srgb(ColorRgba::rgb(0xe1, 0x1d, 0x48))),
        presentation: PresentationPresetKey::Adaptive,
    }
}

/// Root provider applying the OKLCH Rose theme pack.
#[component]
pub fn RoseThemeProvider(
    #[prop(default = ThemeMode::System)] mode: ThemeMode,
    children: AnyView,
) -> impl View {
    preset_theme_provider(rose_preset_code(), mode, children)
}
