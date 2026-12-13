//! Unified ergonomic root/subtree design-system provider ([`UiProvider`]).
//!
//! [`UiProvider`] composes [`ThemeProvider`](crate::ThemeProvider),
//! [`ScopedTheme`](nativeview_view::ScopedTheme), [`RecipeThemeProvider`](crate::RecipeThemeProvider),
//! and [`PresentationPolicyProvider`](crate::PresentationPolicyProvider) into one wrapper while
//! leaving every underlying provider independently composable for targeted subtree overrides.

use nativeview_abi::{ColorScheme, ContrastLevel};
use nativeview_interop::traits::{
    use_trait, use_trait_with_source, TextScale, TraitScopeContext, UiDensity,
};
use nativeview_reactive::{create_effect, provide_context, try_use_context, untrack, LocalSignal};
use nativeview_style::ThemeOverride;
use nativeview_view::{component, AnyView, OptProp, Prop, ScopedTheme, View};

use crate::presentation::{PresentationPolicy, PresentationPolicyProvider};
use crate::recipes::{RecipeTheme, RecipeThemeProvider, StylePreset};
use crate::theme::bridge::compute_theme_epoch;
use crate::theme::{use_system_appearance, Accent, Theme, ThemeMode};

/// Resolves the active [`Theme`], effective [`StylePreset`] (promoting to
/// [`StylePreset::HighContrast`] when ambient OS High Contrast is active), and dark-mode flag
/// against the live ambient OS appearance.
fn resolve_ui_theme(
    preset: StylePreset,
    mode: ThemeMode,
    accent: Option<Accent>,
    density: Option<UiDensity>,
) -> (Theme, StylePreset, bool) {
    let appearance = use_system_appearance();
    let effective_preset = if appearance.contrast == ContrastLevel::High {
        StylePreset::HighContrast
    } else {
        preset
    };
    let dark = matches!(mode.resolve(appearance.scheme), ColorScheme::Dark);
    let mut theme = effective_preset.theme(dark);
    if let Some(acc) = accent {
        theme = theme.with_accent(acc);
    }
    if let Some(den) = density {
        theme = theme.with_density(den);
    }
    (theme, effective_preset, dark)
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

    let (initial_theme, _, _) = untrack(|| {
        resolve_ui_theme(preset.get(), mode.get(), accent.get(), density.get())
    });
    let theme_sig = LocalSignal::new(initial_theme);
    provide_context(theme_sig);

    create_effect(move || {
        let (next, _, _) = resolve_ui_theme(preset.get(), mode.get(), accent.get(), density.get());
        theme_sig.set_if_changed(next);
    });

    let scoped_values = Prop::Derived(Box::new(move || {
        let acc = accent.get();
        let den = density.get();
        let (base, effective_preset, dark) = resolve_ui_theme(preset.get(), mode.get(), acc, den);
        let mut tv = effective_preset.theme_values_with(dark, acc, den);
        if try_use_context::<TraitScopeContext>().is_some() {
            let (scale, is_scoped) = use_trait_with_source::<TextScale>();
            let eff = if is_scoped {
                base.apply_scoped_text_scale(scale)
            } else {
                base.apply_trait_text_scale(scale)
            };
            let env_text_scale = TextScale::sanitize(scale);
            let env_density_scale = [0.8f32, 1.0, 1.15][use_trait::<UiDensity>() as usize];
            let norm = eff.build_theme_values_normalized(env_text_scale, env_density_scale);
            tv.text_sizes = norm.text_sizes;
            tv.spacing_unit /= env_density_scale;
            tv.epoch = compute_theme_epoch(&tv);
        }
        if let Some(ov) = theme_override.get() {
            tv = tv.with_override(&ov);
        }
        tv
    }));

    let recipe_prop = Prop::Derived(Box::new(move || {
        recipes.get().unwrap_or_else(|| {
            let effective_preset = if use_system_appearance().contrast == ContrastLevel::High {
                StylePreset::HighContrast
            } else {
                preset.get()
            };
            RecipeTheme::for_preset(effective_preset)
        })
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
    #[cfg(feature = "button")]
    use std::cell::RefCell;
    use std::cell::Cell;
    use std::rc::Rc;

    #[cfg(feature = "button")]
    use nativeview_abi::{ColorRgba, EventBatchBuf, TimestampUs};
    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_backend_headless::HeadlessBackend;
    #[cfg(feature = "button")]
    use nativeview_reactive::Callback;
    #[cfg(feature = "button")]
    use nativeview_store::Rgba;
    #[cfg(feature = "button")]
    use nativeview_style::{tw, SemanticColor, SemanticRadius};
    #[cfg(feature = "button")]
    use nativeview_tables::tables::Visual;
    #[cfg(feature = "button")]
    use nativeview_tables::TestIdExt;
    #[cfg(feature = "button")]
    use nativeview_view::Node;
    use nativeview_view::{use_theme_values, ReactiveSurface, Text};

    #[cfg(feature = "button")]
    use crate::components::Button;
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

    #[cfg(feature = "button")]
    #[test]
    fn ui_provider_scoped_theme_reflects_reactive_accent_density_and_override() {
        let rose = Accent::from_srgb(ColorRgba::rgb(0xe1, 0x1d, 0x48));
        let observed = Rc::new(RefCell::new((
            ColorRgba::TRANSPARENT,
            ColorRgba::TRANSPARENT,
            0.0f32,
            0.0f32,
        )));
        let observed_c = Rc::clone(&observed);

        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let use_alt = LocalSignal::new(false);
            UiProvider::builder()
                .preset(StylePreset::Shadcn)
                .mode(ThemeMode::Light)
                .accent(move || Some(if use_alt.get() { rose } else { Accent::COBALT }))
                .density(move || {
                    Some(if use_alt.get() {
                        UiDensity::Spacious
                    } else {
                        UiDensity::Compact
                    })
                })
                .theme_override(Some(ThemeOverride::new().base_radius(12.0)))
                .children(AnyView::new(
                    Node::new()
                        .test_id("primary-box")
                        .class(tw!("bg-primary text-primary-foreground p-4"))
                        .child(Text(move || {
                            let tv = use_theme_values();
                            *observed_c.borrow_mut() = (
                                tv.color(SemanticColor::Primary),
                                tv.color(SemanticColor::PrimaryForeground),
                                tv.spacing_unit,
                                tv.radius(SemanticRadius::Lg),
                            );
                            "box"
                        }))
                        .child(
                            Button::builder()
                                .test_id("toggle-alt")
                                .on_press(Callback::new(move |()| use_alt.set(true)))
                                .children(AnyView::new(Text("Switch")))
                                .build(),
                        ),
                ))
                .build()
        });

        let mut headless = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut headless).unwrap();

        let cobalt_theme = StylePreset::Shadcn
            .theme(false)
            .with_accent(Accent::COBALT)
            .with_density(UiDensity::Compact);
        let (primary_1, fg_1, spacing_1, radius_1) = *observed.borrow();
        assert_eq!(primary_1, cobalt_theme.status.accent.solid);
        assert_eq!(fg_1, cobalt_theme.status.accent.on_solid);
        assert_eq!(spacing_1, 2.0, "Compact density must set ScopedTheme spacing_unit to 2.0");
        assert_eq!(radius_1, 12.0, "theme_override base_radius must still apply");

        let box_id = surface
            .store()
            .find_by_test_id("primary-box")
            .expect("primary-box mounted");
        let bg_1 = surface
            .store()
            .try_row::<Visual>(box_id)
            .expect("visual row")
            .background();
        let c1 = cobalt_theme.status.accent.solid;
        assert_eq!(bg_1, Rgba::new(c1.r, c1.g, c1.b, c1.a));

        // Update accent + density reactively via button press and verify ScopedTheme + paint update.
        let toggle_id = surface
            .store()
            .find_by_test_id("toggle-alt")
            .expect("toggle-alt mounted");
        let mut batch = EventBatchBuf::new();
        batch.push_press(SurfaceId::ROOT, toggle_id, TimestampUs(32_000), 8.0, 8.0);
        assert!(surface.dispatch_events(batch.as_validated()));
        surface.commit_to(FrameId(2), &mut headless).unwrap();

        let rose_theme = StylePreset::Shadcn
            .theme(false)
            .with_accent(rose)
            .with_density(UiDensity::Spacious);
        let (primary_2, fg_2, spacing_2, radius_2) = *observed.borrow();
        assert_eq!(primary_2, rose_theme.status.accent.solid);
        assert_eq!(fg_2, rose_theme.status.accent.on_solid);
        assert_ne!(primary_2, primary_1);
        assert_eq!(spacing_2, 6.0, "Spacious density must set ScopedTheme spacing_unit to 6.0");
        assert_eq!(radius_2, 12.0);

        let bg_2 = surface
            .store()
            .try_row::<Visual>(box_id)
            .expect("visual row")
            .background();
        let c2 = rose_theme.status.accent.solid;
        assert_eq!(bg_2, Rgba::new(c2.r, c2.g, c2.b, c2.a));
    }

    #[test]
    fn ui_provider_honors_high_contrast_soft_spacing_and_normalizes_trait_density() {
        use nativeview_interop::traits::{HighContrast, TraitOverrides};
        use nativeview_view::TraitScope;

        // 1. Soft preset preserves 4.5 base spacing proportionally across densities.
        assert_eq!(
            StylePreset::Soft
                .theme_values_with(false, None, Some(UiDensity::Comfortable))
                .spacing_unit,
            4.5
        );
        assert_eq!(
            StylePreset::Soft
                .theme_values_with(false, None, Some(UiDensity::Compact))
                .spacing_unit,
            2.25
        );
        assert_eq!(
            StylePreset::Soft
                .theme_values_with(false, None, Some(UiDensity::Spacious))
                .spacing_unit,
            6.75
        );

        // 2. Ambient OS HighContrast + TraitScope<UiDensity> normalize cleanly without double-scaling.
        let saw = Rc::new(Cell::new((false, false, 0.0f32)));
        let saw_c = Rc::clone(&saw);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            TraitScope::new(
                TraitOverrides::new()
                    .with::<HighContrast>(true)
                    .with::<UiDensity>(UiDensity::Compact),
                UiProvider::builder()
                    .preset(StylePreset::Shadcn)
                    .mode(ThemeMode::Dark)
                    .density(Some(UiDensity::Compact))
                    .children(AnyView::new(Text(move || {
                        let t = use_theme();
                        let tv = use_theme_values();
                        saw_c.set((t.is_high_contrast(), tv.high_contrast, tv.spacing_unit));
                        "hc"
                    })))
                    .build(),
            )
        });
        let mut headless = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut headless).unwrap();
        let (theme_hc, tv_hc, spacing_unit) = saw.get();
        assert!(theme_hc, "UiProvider theme must honor ambient HighContrast");
        assert!(tv_hc, "UiProvider ScopedTheme ThemeValues must honor ambient HighContrast");
        // Compact density (2.0) divided by ambient Compact StyleEnv density_scale (0.8) = 2.5,
        // so StyleEnv resolves `2.5 * 0.8 = 2.0` without double-scaling.
        assert!(
            (spacing_unit - 2.5).abs() < 1e-5,
            "expected normalized spacing_unit 2.5, got {spacing_unit}"
        );
    }
}
