//! Unified compile-time OKLCH design-token system for the whole NV product family.
//!
//! Orthogonal `Skin × Polarity × TenantBrand` axes generate every preset at compile time
//! ([`Theme::preset`]): Light / Dark / High-Contrast Light / High-Contrast Dark ×
//! [`Skin::Precision`] / [`Skin::Shadcn`] / [`Skin::Editorial`] / [`Skin::Soft`], plus optional
//! runtime contrast-clamped [`TenantBrand`] overrides. [`ThemeConfig`] follows the OS
//! [`Appearance`] by default ([`ThemeMode::System`]). Contrast of every role pair is verified by
//! `tests/suite/theme/contrast.rs` (WCAG 2.1 + APCA).

pub(crate) mod bridge;
mod config;
mod editorial;
mod icon_tile;
mod lch;
mod platform_look;
mod preset_code;
mod presets;
mod scale;
mod skin;
pub(crate) mod style_cache;
mod tokens;

use core::fmt;

use nativeview_abi::{ColorRgba, ColorScheme, ContrastLevel};
use nativeview_interop::traits::{
    TextScale, TraitScopeContext, UiDensity, use_trait, use_trait_with_source,
};
use nativeview_reactive::{LocalSignal, create_effect, provide_context, try_use_context, untrack};
use nativeview_view::{AnyView, Node, OptProp, Prop, ScopedTheme, View, component};

pub use config::{Appearance, ThemeConfig, ThemeMode};
pub use icon_tile::{IconTilePalette, IconTileTone};
pub use lch::{Oklch, apca_contrast, composite, relative_luminance, wcag_contrast, with_alpha};
#[cfg(feature = "charts")]
pub use nativeview_charts::ChartPalette;
pub use platform_look::{ChromeMaterial, PlatformLook};
pub use preset_code::{PresentationPresetKey, PresetCodeError, ThemePresetCode};
pub use presets::Theme;
#[cfg(feature = "icons")]
pub(crate) use presets::to_rgba;
pub use scale::{Accent, Polarity, Scale, Tone};
pub use skin::{Skin, TenantBrand};
pub use style_cache::{UiStyleCache, cached_theme_style, clear_ui_style_cache, ui_preset_key};
pub use tokens::{
    Border, Breakpoint, CubicBezier, Elevation, FontStack, Layer, Motion, Radius, Spacing,
    SpringSpec, StateLayer, Status, Surface, Syntax, Text, TypeStyle, Typography,
};

/// Zero-allocation `#rrggbb` / `#rrggbbaa` formatter for debug / CSS color display.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hex(pub ColorRgba);

impl Hex {
    /// Fully transparent hex color (`#00000000`).
    pub const TRANSPARENT: Self = Self(ColorRgba::TRANSPARENT);
}

impl fmt::Display for Hex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ColorRgba { r, g, b, a } = self.0;
        if a == 0xff {
            write!(f, "#{r:02x}{g:02x}{b:02x}")
        } else {
            write!(f, "#{r:02x}{g:02x}{b:02x}{a:02x}")
        }
    }
}

/// `color.hex()` color formatting helper.
pub trait ColorHex {
    /// Wraps `self` in a zero-allocation [`Hex`] formatter.
    fn hex(self) -> Hex;
}

impl ColorHex for ColorRgba {
    #[inline]
    fn hex(self) -> Hex {
        Hex(self)
    }
}

/// Subscribes to the live ambient OS [`Appearance`] (`ColorScheme` + `HighContrast` traits from
/// the nearest [`nativeview_view::TraitScope`] or root host runtime).
#[inline]
pub fn use_system_appearance() -> Appearance {
    let scheme = nativeview_interop::traits::use_trait::<ColorScheme>();
    let contrast =
        if nativeview_interop::traits::use_trait::<nativeview_interop::traits::HighContrast>() {
            ContrastLevel::High
        } else {
            ContrastLevel::Standard
        };
    Appearance { scheme, contrast }
}

/// Wraps `children` in a layout-transparent (`display: contents`) node carrying `ctx`'s resolved
/// light/dark `color-scheme` so host controls (OS-native leaves, browser form controls, scrollbars)
/// follow the app's appearance rather than the OS's.
pub(crate) fn wrap_color_scheme_node(ctx: LocalSignal<Theme>, children: AnyView) -> AnyView {
    AnyView::new(
        Node::new()
            .class(move || style_cache::color_scheme_contents_spec(ctx.get().scheme()))
            .child(children),
    )
}

/// Projects `base` into [`nativeview_style::ThemeValues`] normalized against ambient
/// `TraitScope<TextScale>` / `TraitScope<UiDensity>` without double-scaling.
pub(crate) fn normalized_theme_values(base: Theme) -> nativeview_style::ThemeValues {
    let (effective, env_text_scale, env_density_scale) =
        if try_use_context::<TraitScopeContext>().is_some() {
            let (scale, is_scoped) = use_trait_with_source::<TextScale>();
            let eff = if is_scoped {
                base.apply_scoped_text_scale(scale)
            } else {
                base.apply_trait_text_scale(scale)
            };
            let density_scale = [0.8f32, 1.0, 1.15][use_trait::<UiDensity>() as usize];
            (eff, TextScale::sanitize(scale), density_scale)
        } else {
            (base, 1.0, 1.0)
        };
    effective.build_theme_values_normalized(env_text_scale, env_density_scale)
}

/// Provides a reactive [`Theme`] to all descendants; updates propagate without remounting subtrees.
///
/// Pass `config: ThemeConfig` (e.g. `ThemeConfig::new(Skin::Editorial)`) to automatically
/// follow the live OS Light/Dark and High-Contrast appearance via [`use_system_appearance`], or
/// pass `theme: ...` for an explicit [`Theme`] value or reactive signal.
///
/// # Examples
///
/// ```
/// use nativeview_ui::{Card, Theme, ThemeProvider};
/// use nativeview_view::{view, IntoAnyView};
///
/// let _tree = view! {
///     ThemeProvider(theme: Theme::DARK) {
///         Card { "Dark-themed surface" }
///     }
/// };
/// ```
#[component]
pub fn ThemeProvider(
    #[prop(default)] theme: Prop<Theme>,
    #[prop(default)] config: OptProp<ThemeConfig>,
    children: AnyView,
) -> impl View {
    let has_config = untrack(|| config.get().is_some());
    let needs_effect = has_config || config.is_reactive() || theme.is_reactive();
    let initial = untrack(|| match config.get() {
        Some(cfg) => cfg.resolve(use_system_appearance()),
        None => theme.get(),
    });
    let ctx = LocalSignal::new(initial);
    provide_context(ctx);
    #[cfg(feature = "origins")]
    {
        crate::register_dev_components();
        provide_ui_surroundings_wrapper(ctx, None, None);
    }
    let has_explicit_recipe = crate::recipes::has_explicit_recipe_theme();
    let needs_recipe_ctx = !has_explicit_recipe
        && (initial.look == PlatformLook::Terminal
            || initial.skin != Skin::Precision
            || needs_effect
            || crate::recipes::try_use_recipe_theme().is_some());
    let recipe_ctx = needs_recipe_ctx.then(|| {
        let sig = LocalSignal::new(crate::recipes::RecipeTheme::for_skin_and_look(
            initial.skin,
            initial.look,
        ));
        provide_context(sig);
        sig
    });
    if needs_effect {
        let prev_key = core::cell::Cell::new((initial.skin, initial.look));
        create_effect(move || {
            let next = match config.get() {
                Some(cfg) => cfg.resolve(use_system_appearance()),
                None => theme.get(),
            };
            ctx.set_if_changed(next);
            let next_key = (next.skin, next.look);
            if let Some(rc) = recipe_ctx
                && next_key != prev_key.get()
            {
                prev_key.set(next_key);
                rc.set(crate::recipes::RecipeTheme::for_skin_and_look(
                    next.skin, next.look,
                ));
            }
        });
    }
    let children = wrap_color_scheme_node(ctx, children);
    let has_trait_scope = try_use_context::<TraitScopeContext>().is_some();
    if !needs_effect && !has_trait_scope {
        return ScopedTheme::new(initial.to_theme_values()).children(children);
    }
    ScopedTheme::new(move || normalized_theme_values(ctx.get())).children(children)
}

/// Reads the nearest [`Theme`] (subscribing to theme switches and live
/// [`nativeview_interop::traits::TextScale`] updates); falls back to [`Theme::LIGHT`] outside a provider.
///
/// Strictly zero heap allocations in steady state.
///
/// # Examples
///
/// ```
/// use nativeview_ui::use_theme;
///
/// let theme = use_theme();
/// assert!(!theme.is_dark());
/// ```
pub fn use_theme() -> Theme {
    let base = try_use_context::<LocalSignal<Theme>>().map_or(Theme::LIGHT, |sig| sig.get());
    let (scale, is_scoped) = nativeview_interop::traits::use_trait_with_source::<
        nativeview_interop::traits::TextScale,
    >();
    if is_scoped {
        base.apply_scoped_text_scale(scale)
    } else {
        base.apply_trait_text_scale(scale)
    }
}

/// The backing `LocalSignal<Theme>` of the nearest [`ThemeProvider`], if mounted.
pub fn use_theme_signal() -> Option<LocalSignal<Theme>> {
    try_use_context::<LocalSignal<Theme>>()
}

/// Registers the Component Page [`nativeview_view::origins::SurroundingsWrapper`] hook inside
/// [`ThemeProvider`] and [`crate::UiProvider`] so toggling polarity or high contrast on the
/// Component Page updates `use_theme()` and `ScopedTheme` together with zero remounts while
/// preserving custom `RecipeTheme`, nested `ScopedTheme` brand tokens, and already-matching
/// custom dark/light themes. Compiled strictly under `feature = "origins"`.
#[cfg(feature = "origins")]
pub(crate) fn provide_ui_surroundings_wrapper(
    base_theme: LocalSignal<Theme>,
    tenant: Option<std::rc::Rc<dyn Fn() -> Option<TenantBrand>>>,
    theme_override: Option<std::rc::Rc<dyn Fn() -> Option<nativeview_style::ThemeOverride>>>,
) {
    nativeview_view::provide_surroundings_wrapper(move |surr_sig, children| {
        let inherited_theme = try_use_context::<LocalSignal<Theme>>().unwrap_or(base_theme);
        let inherited_tv =
            try_use_context::<nativeview_view::ThemeScope>().map(|ts| ts.theme_signal());
        let tenant = tenant.clone();
        let theme_override = theme_override.clone();

        // Returns `Some(overridden_theme)` ONLY when the user requested a polarity or contrast
        // level that differs from the effective inherited theme (reading a nested `ScopedTheme`'s
        // polarity when present so dark `ScopedTheme` inside a light `ThemeProvider` keeps its
        // dark colors on "Dark" and switches to light on "Light").
        let resolve_override = move || -> Option<Theme> {
            let base = inherited_theme.get();
            let surr = surr_sig.get();
            if surr.dark.is_none() && surr.high_contrast.is_none() {
                return None;
            }
            let (eff_scheme, eff_contrast) = if let Some(tv_sig) = inherited_tv {
                let tv = tv_sig.get();
                (
                    if tv.is_dark {
                        nativeview_abi::ColorScheme::Dark
                    } else {
                        nativeview_abi::ColorScheme::Light
                    },
                    if tv.high_contrast {
                        nativeview_abi::ContrastLevel::High
                    } else {
                        nativeview_abi::ContrastLevel::Standard
                    },
                )
            } else {
                (base.polarity.scheme(), base.polarity.contrast())
            };
            let eff_pol = Polarity::new(eff_scheme, eff_contrast);
            let scheme = surr.dark.map_or(eff_scheme, |d| {
                if d {
                    nativeview_abi::ColorScheme::Dark
                } else {
                    nativeview_abi::ColorScheme::Light
                }
            });
            let contrast = surr.high_contrast.map_or(eff_contrast, |hc| {
                if hc {
                    nativeview_abi::ContrastLevel::High
                } else {
                    nativeview_abi::ContrastLevel::Standard
                }
            });
            let target_pol = Polarity::new(scheme, contrast);
            if target_pol == eff_pol {
                return None;
            }
            let mut next = Theme::preset(target_pol, base.skin);
            if let Some(t) = tenant.as_ref().and_then(|f| f()) {
                next = next.with_tenant(t);
            }
            Some(
                next.with_accent(base.accent)
                    .with_density(base.density)
                    .with_platform_look(base.look)
                    .with_chrome_material(base.chrome_material),
            )
        };

        let resolve_override_eff = resolve_override.clone();
        let initial = untrack(|| resolve_override().unwrap_or_else(|| inherited_theme.get()));
        let stage_theme = LocalSignal::new(initial);
        provide_context(stage_theme);
        // Never overwrite `RecipeTheme`: switching light/dark or high-contrast never changes
        // `(skin, look)`, so custom recipes passed to `UiProvider(recipes: ...)` or
        // `RecipeThemeProvider` remain 100% intact.
        create_effect(move || {
            let next = resolve_override_eff().unwrap_or_else(|| inherited_theme.get());
            stage_theme.set_if_changed(next);
        });
        let scoped = ScopedTheme::new(move || {
            if let Some(overridden) = resolve_override() {
                let mut tv = normalized_theme_values(overridden);
                if let Some(ov) = theme_override.as_ref().and_then(|f| f()) {
                    tv = tv.with_override(&ov);
                }
                tv
            } else if let Some(tv_sig) = inherited_tv {
                tv_sig.get()
            } else {
                normalized_theme_values(stage_theme.get())
            }
        })
        .children(wrap_color_scheme_node(stage_theme, children));
        AnyView::new(scoped)
    });
}
