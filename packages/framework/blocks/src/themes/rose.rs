//! Copy-in theme pack: OKLCH Rose Accent (`theme-rose`).

use nativeview_abi::ColorRgba;
use nativeview_interop::traits::UiDensity;
use nativeview_ui::{
    Accent, PresentationPresetKey, Skin, ThemeMode, ThemePresetCode, UiProvider,
};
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
    let mut cfg = rose_preset_code();
    cfg.mode = mode;
    UiProvider::builder()
        .skin(cfg.skin)
        .mode(cfg.mode)
        .accent(cfg.accent)
        .density(Some(cfg.density))
        .theme_override(Some(cfg.to_theme_override()))
        .presentation(Some(cfg.to_presentation_policy()))
        .children(children)
        .build()
}
