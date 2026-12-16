//! Memoized ambient [`StyleEnv`] and [`ThemeValues`] synthesis from [`TraitScopeContext`].
//!
//! Instead of every themed `.class(...)` node subscribing to all 9 ambient trait signals
//! (`PlatformOs`, `Locale`, `SafeAreaInsets`, `KeyboardInsets`, `ScaleFactor`, `TextScale`,
//! `UiDensity`, `ReducedMotion`, `PointerKind`), each trait scope (`TraitProvider`, `TraitScope`,
//! or root `ScopedTheme`) provides one lazy `Memo` that computes `StyleEnv` once per change and
//! deduplicates bit-identical updates via [`style_env_bits_eq`].

use nativeview_interop::traits::{
    use_trait, ColorScheme, HighContrast, KeyboardInsets, Locale, PlatformOs, PointerKind,
    ReducedMotion, ScaleFactor, TextScale, TraitScopeContext, UiDensity,
};
use nativeview_reactive::{
    create_effect_in_scope, in_scope, provide_context_in_scope, try_use_context, untrack,
    LocalSignal, Memo, ScopeId,
};
use nativeview_style::{PlatformKind, StyleEnv, ThemeValues};

use super::fingerprint::{style_env_bits_eq, theme_values_content_eq};
use crate::safe_area::use_safe_area_insets;

#[derive(Clone, Copy)]
struct AmbientStyleEnvValue(StyleEnv);

impl PartialEq for AmbientStyleEnvValue {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        style_env_bits_eq(&self.0, &other.0)
    }
}

/// Context-provided lazy memo caching the synthesized ambient [`StyleEnv`] for the enclosing
/// [`TraitScopeContext`].
#[derive(Clone, Copy)]
pub(crate) struct AmbientStyleEnvMemo(Memo<AmbientStyleEnvValue>);

/// Installs a lazy [`AmbientStyleEnvMemo`] in `scope` that reads ambient traits from `scope`.
pub(crate) fn provide_ambient_style_env_in_scope(scope: ScopeId) -> AmbientStyleEnvMemo {
    let memo = Memo::new_in_scope(scope, move || {
        in_scope(scope, || AmbientStyleEnvValue(synthesize_ambient_style_env_uncached()))
    });
    let wrapper = AmbientStyleEnvMemo(memo);
    provide_context_in_scope(scope, wrapper);
    wrapper
}

pub(crate) fn ambient_theme_values() -> ThemeValues {
    if try_use_context::<TraitScopeContext>().is_none() {
        return ThemeValues::light();
    }
    let scheme = use_trait::<ColorScheme>();
    let high_contrast = use_trait::<HighContrast>();
    match (scheme, high_contrast) {
        (ColorScheme::Dark, true) => ThemeValues::high_contrast_dark(),
        (ColorScheme::Dark, false) => ThemeValues::dark(),
        (ColorScheme::Light, true) => ThemeValues::high_contrast_light(),
        (ColorScheme::Light, false) => ThemeValues::light(),
    }
}

pub(crate) fn synthesize_ambient_style_env() -> StyleEnv {
    if let Some(cached) = try_use_context::<AmbientStyleEnvMemo>() {
        return cached.0.get().0;
    }
    let Some(ctx) = try_use_context::<TraitScopeContext>() else {
        return StyleEnv::default();
    };
    if ctx.layers.is_none()
        && in_scope(ScopeId::ROOT, || {
            try_use_context::<TraitScopeContext>()
                .is_some_and(|root_ctx| root_ctx.root_store == ctx.root_store)
        })
    {
        let cached = provide_ambient_style_env_in_scope(ScopeId::ROOT);
        return cached.0.get().0;
    }
    synthesize_ambient_style_env_uncached()
}

fn synthesize_ambient_style_env_uncached() -> StyleEnv {
    if try_use_context::<TraitScopeContext>().is_none() {
        return StyleEnv::default();
    }
    let platform = platform_kind_from_os(use_trait::<PlatformOs>());
    let is_rtl = use_trait::<Locale>().is_rtl();
    let safe = use_safe_area_insets();
    let keyboard = use_trait::<KeyboardInsets>();
    let dpr = use_trait::<ScaleFactor>();
    let text_scale = use_trait::<TextScale>();
    let density_scale = match use_trait::<UiDensity>() {
        UiDensity::Compact => 0.8,
        UiDensity::Comfortable => 1.0,
        UiDensity::Spacious => 1.15,
    };
    let reduced_motion = use_trait::<ReducedMotion>();
    let coarse_pointer = matches!(use_trait::<PointerKind>(), PointerKind::Coarse);

    StyleEnv {
        platform,
        is_rtl,
        safe_insets: [safe.top, safe.right, safe.bottom, safe.left],
        keyboard_bottom: if keyboard.visible()
            && !keyboard.os_adjusts_resize()
            && keyboard.height.is_finite()
            && keyboard.height > 0.0
        {
            keyboard.height
        } else {
            0.0
        },
        dpr,
        text_scale,
        density_scale,
        reduced_motion,
        coarse_pointer,
    }
}

pub(super) fn mount_ambient_theme_signal(effect_scope: ScopeId) -> LocalSignal<ThemeValues> {
    if try_use_context::<TraitScopeContext>().is_none() {
        return LocalSignal::new_in_scope(effect_scope, ThemeValues::light());
    }
    let initial = in_scope(effect_scope, || untrack(ambient_theme_values));
    let sig = LocalSignal::new_in_scope(effect_scope, initial);
    create_effect_in_scope(effect_scope, move || {
        let next = ambient_theme_values();
        if sig.with_untracked(|cur| !theme_values_content_eq(cur, &next)) {
            let _ = sig.try_set(next);
        }
    });
    sig
}

#[inline]
fn platform_kind_from_os(os: PlatformOs) -> PlatformKind {
    match os {
        PlatformOs::Ios => PlatformKind::Ios,
        PlatformOs::Android => PlatformKind::Android,
        PlatformOs::MacOs => PlatformKind::Macos,
        PlatformOs::Windows => PlatformKind::Windows,
        PlatformOs::Linux => PlatformKind::Linux,
        PlatformOs::Web => PlatformKind::Web,
        PlatformOs::TvOs | PlatformOs::AndroidTv => PlatformKind::Tv,
        PlatformOs::Unknown | PlatformOs::WatchOs | PlatformOs::VisionOs => PlatformKind::runtime(),
    }
}
