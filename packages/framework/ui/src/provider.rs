//! Unified ergonomic root/subtree design-system provider ([`UiProvider`]).
//!
//! [`UiProvider`] composes [`ThemeProvider`](crate::ThemeProvider),
//! [`ScopedTheme`](nativeview_view::ScopedTheme), [`RecipeThemeProvider`](crate::RecipeThemeProvider),
//! and [`PresentationPolicyProvider`](crate::PresentationPolicyProvider) into one wrapper while
//! leaving every underlying provider independently composable for targeted subtree overrides.

use nativeview_abi::ColorScheme;
use nativeview_interop::traits::UiDensity;
use nativeview_reactive::{create_effect, provide_context, untrack, LocalSignal};
use nativeview_style::ThemeOverride;
use nativeview_view::{component, AnyView, OptProp, Prop, ScopedTheme, View};

use crate::presentation::{PresentationPolicy, PresentationPolicyProvider};
use crate::recipes::{RecipeTheme, RecipeThemeProvider, StylePreset};
use crate::theme::{use_system_appearance, Accent, Theme, ThemeMode};

/// Resolves the active [`Theme`] for `preset`, `mode`, `accent`, and `density` against the live
/// ambient OS appearance.
fn resolve_ui_theme(
    preset: StylePreset,
    mode: ThemeMode,
    accent: Option<Accent>,
    density: Option<UiDensity>,
) -> (Theme, bool) {
    let appearance = use_system_appearance();
    let dark = matches!(mode.resolve(appearance.scheme), ColorScheme::Dark);
    let mut theme = preset.theme(dark);
    if let Some(acc) = accent {
        theme = theme.with_accent(acc);
    }
    if let Some(den) = density {
        theme = theme.with_density(den);
    }
    (theme, dark)
}

/// Unified ergonomic design-system provider configuring theme tokens, semantic palette, component
/// slot recipes, and adaptive native/custom presentation policy in one wrapper.
///
/// Low-level providers ([`ThemeProvider`](crate::ThemeProvider),
/// [`ScopedTheme`](nativeview_view::ScopedTheme),
/// [`RecipeThemeProvider`](crate::RecipeThemeProvider), and
/// [`PresentationPolicyProvider`](crate::PresentationPolicyProvider)) remain independently
/// composable inside any subtree.
///
/// # Examples
///
/// ```
/// use nativeview_ui::prelude::*;
/// use nativeview_view::{view, IntoAnyView};
///
/// let _app = view! {
///     UiProvider(
///         preset: StylePreset::Shadcn,
///         mode: ThemeMode::System,
///         presentation: PresentationPolicy::ADAPTIVE,
///     ) {
///         Button(variant: ButtonVariant::Primary) { "Continue" }
///     }
/// };
/// ```
#[component]
pub fn UiProvider(
    #[prop(default)] preset: Prop<StylePreset>,
    #[prop(default)] mode: Prop<ThemeMode>,
    #[prop(default)] accent: OptProp<Accent>,
    #[prop(default)] density: OptProp<UiDensity>,
    #[prop(default)] theme_override: OptProp<ThemeOverride>,
    #[prop(default)] recipes: OptProp<RecipeTheme>,
    #[prop(default)] presentation: OptProp<PresentationPolicy>,
    children: AnyView,
) -> impl View {
    let preset = preset.into_copy();
    let mode = mode.into_copy();
    let accent = accent.into_copy();
    let density = density.into_copy();
    let presentation = presentation.into_copy();

    let (initial_theme, _) = untrack(|| {
        resolve_ui_theme(preset.get(), mode.get(), accent.get(), density.get())
    });
    let theme_sig = LocalSignal::new(initial_theme);
    provide_context(theme_sig);

    create_effect(move || {
        let (next, _) = resolve_ui_theme(preset.get(), mode.get(), accent.get(), density.get());
        theme_sig.set_if_changed(next);
    });

    let scoped_values = Prop::Derived(Box::new(move || {
        let p = preset.get();
        let m = mode.get();
        let dark = matches!(m.resolve(use_system_appearance().scheme), ColorScheme::Dark);
        let mut tv = p.theme_values(dark);
        if let Some(ov) = theme_override.get() {
            tv = tv.with_override(&ov);
        }
        tv
    }));

    let recipe_prop = Prop::Derived(Box::new(move || {
        recipes
            .get()
            .unwrap_or_else(|| RecipeTheme::for_preset(preset.get()))
    }));

    let policy_prop = Prop::Derived(Box::new(move || {
        presentation.get().unwrap_or(PresentationPolicy::CUSTOM)
    }));

    let inner = AnyView::new(
        PresentationPolicyProvider::builder()
            .policy(policy_prop)
            .children(children)
            .build(),
    );
    let wrapped = RecipeThemeProvider::builder()
        .theme(recipe_prop)
        .children(inner)
        .build();
    ScopedTheme::new(scoped_values).children(wrapped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_view::{ReactiveSurface, Text};

    use crate::presentation::use_presentation_policy;
    use crate::recipes::use_recipe_theme;
    use crate::theme::use_theme;

    #[test]
    fn ui_provider_wires_theme_recipes_and_presentation_policy() {
        let saw_dark = Rc::new(Cell::new(false));
        let saw_policy = Rc::new(Cell::new(PresentationPolicy::CUSTOM));
        let saw_dark_c = Rc::clone(&saw_dark);
        let saw_policy_c = Rc::clone(&saw_policy);

        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            UiProvider::builder()
                .preset(StylePreset::Shadcn)
                .mode(ThemeMode::Dark)
                .presentation(PresentationPolicy::ADAPTIVE)
                .children(AnyView::new(Text(move || {
                    let t = use_theme();
                    let _r = use_recipe_theme();
                    let p = use_presentation_policy();
                    saw_dark_c.set(t.is_dark());
                    saw_policy_c.set(p);
                    "ok"
                })))
                .build()
        });

        let mut headless = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut headless).unwrap();
        assert!(saw_dark.get(), "expected dark theme inside UiProvider");
        assert_eq!(saw_policy.get(), PresentationPolicy::ADAPTIVE);
    }
}
