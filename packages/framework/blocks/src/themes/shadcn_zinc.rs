//! Copy-in theme pack: Shadcn Neutral Zinc (`theme-shadcn-zinc`).

use nativeview_interop::traits::UiDensity;
use nativeview_ui::{
    PresentationPresetKey, Skin, ThemeMode, ThemePresetCode, UiProvider,
};
use nativeview_view::{component, AnyView, View};

/// Portable `nv1:...` preset code for the Shadcn Neutral Zinc theme pack.
#[must_use]
pub fn shadcn_zinc_preset_code() -> ThemePresetCode {
    ThemePresetCode {
        skin: Skin::Shadcn,
        mode: ThemeMode::System,
        high_contrast: false,
        density: UiDensity::Comfortable,
        radius_px: 6,
        accent: None,
        presentation: PresentationPresetKey::Adaptive,
    }
}

/// Root provider applying the Shadcn Neutral Zinc theme pack.
#[component]
pub fn ShadcnZincThemeProvider(
    #[prop(default = ThemeMode::System)] mode: ThemeMode,
    children: AnyView,
) -> impl View {
    let mut cfg = shadcn_zinc_preset_code();
    cfg.mode = mode;
    UiProvider::builder()
        .skin(cfg.skin)
        .mode(cfg.mode)
        .density(Some(cfg.density))
        .theme_override(Some(cfg.to_theme_override()))
        .presentation(Some(cfg.to_presentation_policy()))
        .children(children)
        .build()
}
