//! Opt-in DevTools bridge wiring [`MemorySystemEnv`] and [`TypedEventBus`] to the
//! `"nv.theme_env"` [`ViewDevToolsPlugin`] (`devtools` feature).
//!
//! Toggling appearance, high contrast, reduced motion, typography scale, or locale in DevTools
//! updates the shared [`MemorySystemEnv`] and publishes live [`SystemEnvThemeChangedEvent`],
//! [`SystemEnvLocaleChangedEvent`], and [`crate::SystemEnvEvent`] notifications onto
//! [`TypedEventBus`].

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_host_services::TypedEventBus;
use nativeview_interop::traits::{
    ColorScheme, HighContrast, Locale, ReactiveTraitStore, ReducedMotion, ScaleFactor, TextScale,
    TraitEnvironment, TraitStore,
};
use nativeview_view::devtools::{
    theme_env_devtools_plugin, ThemeEnvDevToolsHandle, ViewDevToolsPlugin,
};

use crate::{
    clamp_font_scale_x1000, parse_locale_tag, ContrastLevel, MemorySystemEnv, RawThemeSnapshot,
    SystemEnvLocaleChangedEvent, SystemEnvThemeChangedEvent, ThemeSnapshot,
};

/// Bridges [`ThemeEnvDevToolsHandle`] trait edits into a [`MemorySystemEnv`] and [`TypedEventBus`].
#[derive(Clone)]
pub struct SystemEnvDevToolsBridge {
    env: Arc<MemorySystemEnv>,
    bus: Arc<TypedEventBus>,
}

impl SystemEnvDevToolsBridge {
    /// Creates a bridge synchronizing DevTools environment overrides to `env` and `bus`.
    pub fn new(env: Arc<MemorySystemEnv>, bus: Arc<TypedEventBus>) -> Self {
        Self { env, bus }
    }

    /// Returns the shared [`MemorySystemEnv`] backing this bridge.
    #[inline]
    pub fn env(&self) -> &Arc<MemorySystemEnv> {
        &self.env
    }

    /// Returns the shared [`TypedEventBus`] receiving live system-env events.
    #[inline]
    pub fn bus(&self) -> &Arc<TypedEventBus> {
        &self.bus
    }

    /// Builds a root [`ReactiveTraitStore`] seeded from the current `MemorySystemEnv` theme and locale.
    pub fn seed_trait_store(&self) -> ReactiveTraitStore {
        let theme = self.env.theme();
        let locale = self.env.locale();
        let mut store = TraitStore::new();
        store.set::<ColorScheme>(theme.color_scheme.unwrap_or(ColorScheme::Light));
        store.set::<HighContrast>(theme.contrast == ContrastLevel::High);
        store.set::<ReducedMotion>(theme.reduced_motion);
        store.set::<TextScale>(theme.font_scale());
        if theme.scale_factor_x100 > 0 {
            store.set::<ScaleFactor>(theme.scale_factor());
        }
        store.set::<Locale>(Locale::new(&locale.tag));
        ReactiveTraitStore::new_root(store)
    }

    /// Synchronizes `traits` to match the current `MemorySystemEnv` theme and locale snapshots.
    pub fn sync_into_traits(&self, traits: &ReactiveTraitStore) {
        let theme = self.env.theme();
        let locale = self.env.locale();
        let _ = traits.set::<ColorScheme>(theme.color_scheme.unwrap_or(ColorScheme::Light));
        let _ = traits.set::<HighContrast>(theme.contrast == ContrastLevel::High);
        let _ = traits.set::<ReducedMotion>(theme.reduced_motion);
        let _ = traits.set::<TextScale>(theme.font_scale());
        if theme.scale_factor_x100 > 0 {
            let _ = traits.set::<ScaleFactor>(theme.scale_factor());
        }
        let _ = traits.set::<Locale>(Locale::new(&locale.tag));
    }

    /// Applies updated appearance, accessibility, font scale, and locale fields from `trait_env`
    /// onto [`MemorySystemEnv`] and publishes real [`SystemEnvThemeChangedEvent`] /
    /// [`SystemEnvLocaleChangedEvent`] events on [`TypedEventBus`] whenever values change.
    pub fn apply_environment(&self, trait_env: &TraitEnvironment) {
        let prev_theme = self.env.theme();
        let next_theme = ThemeSnapshot {
            color_scheme: Some(trait_env.get::<ColorScheme>()),
            contrast: if trait_env.get::<HighContrast>() {
                ContrastLevel::High
            } else {
                ContrastLevel::Standard
            },
            reduced_motion: trait_env.get::<ReducedMotion>(),
            font_scale_x1000: clamp_font_scale_x1000(f64::from(trait_env.get::<TextScale>())),
            ..prev_theme
        };
        if next_theme != prev_theme {
            self.env.set_theme_and_publish(&self.bus, next_theme);
            let _ = self.bus.publish_retained(SystemEnvThemeChangedEvent {
                snapshot: RawThemeSnapshot::from(next_theme),
            });
        }

        let prev_locale = self.env.locale();
        let next_tag = trait_env.get::<Locale>();
        let next_locale = parse_locale_tag(
            next_tag.as_str(),
            Some(prev_locale.timezone.clone()),
            prev_locale.uses_24h_clock,
        );
        if next_locale != prev_locale {
            self.env
                .set_locale_and_publish(&self.bus, next_locale.clone());
            let _ = self.bus.publish_retained(SystemEnvLocaleChangedEvent {
                locale: next_locale,
            });
        }
    }

    /// Attaches this bridge as the `on_env_change` listener on `handle`.
    pub fn wire_handle(&self, handle: ThemeEnvDevToolsHandle) -> ThemeEnvDevToolsHandle {
        let bridge = self.clone();
        handle.on_env_change(move |trait_env| bridge.apply_environment(trait_env))
    }
}

/// Constructs a `"nv.theme_env"` [`ViewDevToolsPlugin`] wired to `env` and `bus`.
///
/// Seeds an internal [`ReactiveTraitStore`] from `env` so DevTools overrides immediately update
/// `MemorySystemEnv` and publish [`SystemEnvThemeChangedEvent`] and [`SystemEnvLocaleChangedEvent`]
/// onto `bus`.
pub fn system_env_devtools_plugin(
    env: Arc<MemorySystemEnv>,
    bus: Arc<TypedEventBus>,
) -> ViewDevToolsPlugin {
    let bridge = SystemEnvDevToolsBridge::new(env, bus);
    let traits = bridge.seed_trait_store();
    let handle = bridge.wire_handle(ThemeEnvDevToolsHandle::new(traits));
    theme_env_devtools_plugin(Rc::new(RefCell::new(handle)))
}

/// Constructs a `"nv.theme_env"` [`ViewDevToolsPlugin`] sharing an existing application `traits`
/// store while also publishing system-env changes onto `env` and `bus`.
pub fn system_env_devtools_plugin_with_traits(
    traits: ReactiveTraitStore,
    env: Arc<MemorySystemEnv>,
    bus: Arc<TypedEventBus>,
) -> ViewDevToolsPlugin {
    let bridge = SystemEnvDevToolsBridge::new(env, bus);
    bridge.sync_into_traits(&traits);
    let handle = bridge.wire_handle(ThemeEnvDevToolsHandle::new(traits));
    theme_env_devtools_plugin(Rc::new(RefCell::new(handle)))
}
