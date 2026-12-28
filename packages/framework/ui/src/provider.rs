//! Unified ergonomic root/subtree design-system provider ([`UiProvider`]).
//!
//! [`UiProvider`] composes [`ThemeProvider`](crate::ThemeProvider), [`ScopedTheme`],
//! [`RecipeThemeProvider`], and [`PresentationPolicyProvider`] from ONE single-sourced
//! `Skin × Polarity × TenantBrand` [`Theme`] so `use_theme()` and `use_theme_values()` stay in
//! exact 1:1 lockstep across every skin, polarity, tenant brand, density, and Dynamic Type update.

use nativeview_abi::{ContrastLevel, Polarity};
use nativeview_interop::traits::UiDensity;
use nativeview_reactive::{LocalSignal, create_effect, provide_context, untrack};
use nativeview_style::ThemeOverride;
use nativeview_view::{AnyView, OptProp, Prop, ScopedTheme, View, component};

use crate::presentation::{PresentationPolicy, PresentationPolicyProvider};
use crate::recipes::{RecipeTheme, RecipeThemeProvider};
use crate::theme::{
    Accent, Skin, TenantBrand, Theme, ThemeMode, normalized_theme_values, use_system_appearance,
    wrap_color_scheme_node,
};

/// Resolves ONE canonical [`Theme`] from orthogonal `Skin × Polarity × TenantBrand` axes against
/// the live ambient OS appearance.
fn resolve_ui_theme(
    skin: Skin,
    mode: ThemeMode,
    contrast: Option<ContrastLevel>,
    tenant: Option<TenantBrand>,
    accent: Option<Accent>,
    density: Option<UiDensity>,
) -> Theme {
    let appearance = use_system_appearance();
    let polarity = Polarity::new(
        mode.resolve(appearance.scheme),
        contrast.unwrap_or(appearance.contrast),
    );
    let mut theme = Theme::preset(polarity, skin);
    if let Some(t) = tenant {
        theme = theme.with_tenant(t);
    }
    if let Some(acc) = accent {
        theme = theme.with_accent(acc);
    }
    if let Some(den) = density {
        theme = theme.with_density(den);
    }
    theme
}

/// Unified ergonomic design-system provider configuring theme tokens, semantic palette, component
/// slot recipes, and adaptive native/custom presentation policy in one wrapper.
///
/// Low-level providers ([`ThemeProvider`](crate::ThemeProvider), [`ScopedTheme`],
/// [`RecipeThemeProvider`], and [`PresentationPolicyProvider`]) remain independently composable
/// inside any subtree.
///
/// # Examples
///
/// ```
/// # #[cfg(feature = "button")]
/// # fn main() {
/// use nativeview_ui::prelude::*;
/// use nativeview_view::{view, IntoAnyView};
///
/// let _app = view! {
///     UiProvider(
///         skin: Skin::Shadcn,
///         mode: ThemeMode::System,
///         presentation: PresentationPolicy::ADAPTIVE,
///     ) {
///         Button(variant: ButtonVariant::Primary) { "Continue" }
///     }
/// };
/// # }
/// # #[cfg(not(feature = "button"))]
/// # fn main() {}
/// ```
#[component]
pub fn UiProvider(
    #[prop(default)] skin: Prop<Skin>,
    #[prop(default)] mode: Prop<ThemeMode>,
    #[prop(default)] contrast: OptProp<ContrastLevel>,
    #[prop(default)] tenant: OptProp<TenantBrand>,
    #[prop(default)] accent: OptProp<Accent>,
    #[prop(default)] density: OptProp<UiDensity>,
    #[prop(default)] theme_override: OptProp<ThemeOverride>,
    #[prop(default)] recipes: OptProp<RecipeTheme>,
    #[prop(default)] presentation: OptProp<PresentationPolicy>,
    children: AnyView,
) -> impl View {
    let skin = skin.into_copy();
    let mode = mode.into_copy();
    let contrast = contrast.into_copy();
    let tenant = tenant.into_copy();
    let accent = accent.into_copy();
    let density = density.into_copy();
    let presentation = presentation.into_copy();

    let initial_theme = untrack(|| {
        resolve_ui_theme(
            skin.get(),
            mode.get(),
            contrast.get(),
            tenant.get(),
            accent.get(),
            density.get(),
        )
    });
    let theme_sig = LocalSignal::new(initial_theme);
    provide_context(theme_sig);

    create_effect(move || {
        let next = resolve_ui_theme(
            skin.get(),
            mode.get(),
            contrast.get(),
            tenant.get(),
            accent.get(),
            density.get(),
        );
        theme_sig.set_if_changed(next);
    });

    #[cfg(feature = "origins")]
    let scoped_values = {
        crate::register_dev_components();
        let theme_override_fn: std::rc::Rc<dyn Fn() -> Option<ThemeOverride>> =
            std::rc::Rc::new(move || theme_override.get());
        let theme_override_for_stage = std::rc::Rc::clone(&theme_override_fn);
        let tenant_for_stage: std::rc::Rc<dyn Fn() -> Option<TenantBrand>> =
            std::rc::Rc::new(move || tenant.get());
        crate::theme::provide_ui_surroundings_wrapper(
            theme_sig,
            Some(tenant_for_stage),
            Some(theme_override_for_stage),
        );
        Prop::Derived(Box::new(move || {
            let mut tv = normalized_theme_values(theme_sig.get());
            if let Some(ov) = (theme_override_fn)() {
                tv = tv.with_override(&ov);
            }
            tv
        }))
    };
    #[cfg(not(feature = "origins"))]
    let scoped_values = Prop::Derived(Box::new(move || {
        let mut tv = normalized_theme_values(theme_sig.get());
        if let Some(ov) = theme_override.get() {
            tv = tv.with_override(&ov);
        }
        tv
    }));

    let recipe_prop = Prop::Derived(Box::new(move || {
        recipes
            .get()
            .unwrap_or_else(|| RecipeTheme::for_skin(skin.get()))
    }));

    let policy_prop = Prop::Derived(Box::new(move || {
        presentation.get().unwrap_or(PresentationPolicy::ADAPTIVE)
    }));

    let inner = AnyView::new(
        PresentationPolicyProvider::builder()
            .policy(policy_prop)
            .children(children)
            .build(),
    );
    let wrapped = AnyView::new(
        RecipeThemeProvider::builder()
            .theme(recipe_prop)
            .children(inner)
            .build(),
    );
    let themed = wrap_color_scheme_node(theme_sig, wrapped);
    ScopedTheme::new(scoped_values).children(themed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    #[cfg(feature = "button")]
    use std::cell::RefCell;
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
    use nativeview_style::{SemanticColor, SemanticRadius, tw};
    #[cfg(feature = "button")]
    use nativeview_tables::TestIdExt;
    #[cfg(feature = "button")]
    use nativeview_tables::tables::Visual;
    #[cfg(feature = "button")]
    use nativeview_view::Node;
    use nativeview_view::{ReactiveSurface, Text, use_theme_values};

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
                .skin(Skin::Shadcn)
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

    #[test]
    fn use_theme_and_use_theme_values_are_identical_across_every_skin_and_polarity() {
        for skin in Skin::ALL {
            for polarity in Polarity::ALL {
                let observed = Rc::new(Cell::new(false));
                let observed_c = Rc::clone(&observed);
                let mode = match polarity.scheme() {
                    nativeview_abi::ColorScheme::Light => ThemeMode::Light,
                    nativeview_abi::ColorScheme::Dark => ThemeMode::Dark,
                };
                let contrast = polarity.contrast();

                let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
                    UiProvider::builder()
                        .skin(skin)
                        .mode(mode)
                        .contrast(Some(contrast))
                        .children(AnyView::new(Text(move || {
                            let t = use_theme();
                            let tv = use_theme_values();
                            let expected = t.to_theme_values();
                            assert_eq!(t.skin, skin);
                            assert_eq!(t.polarity, polarity);
                            assert_eq!(tv.is_dark, expected.is_dark);
                            assert_eq!(tv.high_contrast, expected.high_contrast);
                            assert_eq!(tv.colors, expected.colors);
                            assert_eq!(tv.radii, expected.radii);
                            assert_eq!(tv.spacing_unit, expected.spacing_unit);
                            assert_eq!(tv.font_sans, expected.font_sans);
                            assert_eq!(tv.font_serif, expected.font_serif);
                            observed_c.set(true);
                            "ok"
                        })))
                        .build()
                });
                let mut headless = HeadlessBackend::new();
                surface.commit_to(FrameId(1), &mut headless).unwrap();
                assert!(
                    observed.get(),
                    "parity check ran for {skin:?} × {polarity:?}"
                );
            }
        }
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
                .skin(Skin::Shadcn)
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

        let cobalt_theme = Skin::Shadcn
            .theme(Polarity::Light)
            .with_accent(Accent::COBALT)
            .with_density(UiDensity::Compact);
        let (primary_1, fg_1, spacing_1, radius_1) = *observed.borrow();
        assert_eq!(primary_1, cobalt_theme.status.accent.solid);
        assert_eq!(fg_1, cobalt_theme.status.accent.on_solid);
        assert_eq!(
            spacing_1, 2.0,
            "Compact density must set ScopedTheme spacing_unit to 2.0"
        );
        assert_eq!(
            radius_1, 12.0,
            "theme_override base_radius must still apply"
        );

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

        let rose_theme = Skin::Shadcn
            .theme(Polarity::Light)
            .with_accent(rose)
            .with_density(UiDensity::Spacious);
        let (primary_2, fg_2, spacing_2, radius_2) = *observed.borrow();
        assert_eq!(primary_2, rose_theme.status.accent.solid);
        assert_eq!(fg_2, rose_theme.status.accent.on_solid);
        assert_ne!(primary_2, primary_1);
        assert_eq!(
            spacing_2, 6.0,
            "Spacious density must set ScopedTheme spacing_unit to 6.0"
        );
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

        // 1. Soft skin preserves 4.5 base spacing proportionally across densities.
        assert_eq!(
            Skin::Soft
                .theme_values_with(Polarity::Light, None, None, Some(UiDensity::Comfortable))
                .spacing_unit,
            4.5
        );
        assert_eq!(
            Skin::Soft
                .theme_values_with(Polarity::Light, None, None, Some(UiDensity::Compact))
                .spacing_unit,
            2.25
        );
        assert_eq!(
            Skin::Soft
                .theme_values_with(Polarity::Light, None, None, Some(UiDensity::Spacious))
                .spacing_unit,
            6.75
        );

        // 2. Ambient OS HighContrast + TraitScope<UiDensity> normalize cleanly without double-scaling
        //    while preserving the active Skin (`Shadcn` + `HighContrastDark`)!
        let saw = Rc::new(Cell::new((Skin::Precision, false, false, 0.0f32)));
        let saw_c = Rc::clone(&saw);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            TraitScope::new(
                TraitOverrides::new()
                    .with::<HighContrast>(true)
                    .with::<UiDensity>(UiDensity::Compact),
                UiProvider::builder()
                    .skin(Skin::Shadcn)
                    .mode(ThemeMode::Dark)
                    .density(Some(UiDensity::Compact))
                    .children(AnyView::new(Text(move || {
                        let t = use_theme();
                        let tv = use_theme_values();
                        saw_c.set((
                            t.skin,
                            t.is_high_contrast(),
                            tv.high_contrast,
                            tv.spacing_unit,
                        ));
                        "hc"
                    })))
                    .build(),
            )
        });
        let mut headless = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut headless).unwrap();
        let (skin, theme_hc, tv_hc, spacing_unit) = saw.get();
        assert_eq!(
            skin,
            Skin::Shadcn,
            "HighContrast polarity preserves the orthogonal Skin"
        );
        assert!(theme_hc, "UiProvider theme must honor ambient HighContrast");
        assert!(
            tv_hc,
            "UiProvider ScopedTheme ThemeValues must honor ambient HighContrast"
        );
        assert!(
            (spacing_unit - 2.5).abs() < 1e-5,
            "expected normalized spacing_unit 2.5, got {spacing_unit}"
        );
    }

    #[test]
    fn ui_provider_propagates_color_scheme_and_theme_provider_binds_skin_recipes() {
        use nativeview_tables::tables::{ColorSchemeHint, Visual as VisualTable};

        // 1. UiProvider emits a Display::Contents wrapper node carrying the resolved ColorScheme.
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            UiProvider::builder()
                .skin(Skin::Shadcn)
                .mode(ThemeMode::Dark)
                .children(AnyView::new(Text("dark-child")))
                .build()
        });
        let mut headless = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut headless).unwrap();
        let has_dark_scheme = surface.store().live_nodes().any(|id| {
            surface
                .store()
                .try_row::<VisualTable>(id)
                .is_some_and(|row| row.color_scheme() == ColorSchemeHint::Dark)
        });
        assert!(
            has_dark_scheme,
            "UiProvider must propagate ColorSchemeHint::Dark onto its layout-transparent wrapper node"
        );

        // 2. ThemeProvider binds RecipeTheme to initial.skin (and updates reactively on skin change).
        let saw_recipe = Rc::new(core::cell::RefCell::new(RecipeTheme::new()));
        let saw_c = Rc::clone(&saw_recipe);
        let theme_sig = Rc::new(core::cell::Cell::new(None::<LocalSignal<Theme>>));
        let theme_sig_c = Rc::clone(&theme_sig);
        let mut tp_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let sig = LocalSignal::new(Theme::preset(Polarity::Light, Skin::Shadcn));
            theme_sig_c.set(Some(sig));
            crate::ThemeProvider::builder()
                .theme(sig)
                .children(AnyView::new(Text(move || {
                    *saw_c.borrow_mut() = use_recipe_theme();
                    "tp"
                })))
                .build()
        });
        tp_surface.commit_to(FrameId(1), &mut headless).unwrap();
        assert_eq!(
            *saw_recipe.borrow(),
            RecipeTheme::for_skin(Skin::Shadcn),
            "ThemeProvider must bind RecipeTheme to theme.skin"
        );
        tp_surface.run_in_runtime(|| {
            theme_sig
                .get()
                .unwrap()
                .set(Theme::preset(Polarity::Dark, Skin::Editorial));
        });
        tp_surface.commit_to(FrameId(2), &mut headless).unwrap();
        assert_eq!(
            *saw_recipe.borrow(),
            RecipeTheme::for_skin(Skin::Editorial),
            "ThemeProvider must update RecipeTheme when theme.skin changes"
        );
    }
}
