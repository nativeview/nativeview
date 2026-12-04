//! Browser `wasm32` leaf provider for `nativeview-system-env` (`NV_MOD_SYSTEM_ENV_SERVICE_ID`) and
//! live [`WebThemeWatcher`].
//!
//! Queries `matchMedia`, `devicePixelRatio`, `navigator.language`, and `Intl` timezone using
//! compact `#[wasm_bindgen(inline_js = ...)]` bindings in [`wasm`], watches media queries,
//! re-arming DPR `(resolution: <dpr>dppx)` queries, and `languagechange` events, and tracks live
//! listeners in a `thread_local!` slab detached cleanly on `Drop` (zero `unsafe impl Send`, zero
//! re-entrant closure UAF, zero leaked closures).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

#[cfg(target_arch = "wasm32")]
mod wasm;
#[cfg(target_arch = "wasm32")]
use wasm as wasm_impl;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{ColorScheme, ContrastLevel, NvDirectEventSink, SurfaceToken};
use nativeview_host_services::ServiceError;
pub use nativeview_system_env::{
    LocaleSnapshot, SystemEnvEvent, ThemeSnapshot, EVENT_LOCALE_CHANGED, EVENT_THEME_CHANGED,
};
use nativeview_system_env::{
    clamp_font_scale_x1000, emit_system_env_locale_changed, emit_system_env_theme_changed,
    parse_locale_tag, RawThemeSnapshot, SystemEnvBackend,
};

static NEXT_WATCHER_ID: AtomicU64 = AtomicU64::new(1);

/// Typed observer invoked whenever [`WebThemeWatcher`] detects a live theme or locale change.
pub type SystemEnvObserver = Arc<dyn Fn(SystemEnvEvent) + Send + Sync>;

/// Snapshot of live system-env watcher counts (for leak regression guards).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SystemEnvSlabCounts {
    pub rust_watchers: usize,
    pub js_watchers: usize,
}

/// Media-query bitmask bit for `(prefers-color-scheme: dark)`.
pub const MEDIA_FLAG_DARK: u32 = 1 << 0;
/// Media-query bitmask bit for `(prefers-contrast: more)`.
pub const MEDIA_FLAG_CONTRAST_MORE: u32 = 1 << 1;
/// Media-query bitmask bit for `(prefers-reduced-motion: reduce)`.
pub const MEDIA_FLAG_REDUCED_MOTION: u32 = 1 << 2;
/// Media-query bitmask bit for `(prefers-reduced-transparency: reduce)`.
pub const MEDIA_FLAG_REDUCED_TRANSPARENCY: u32 = 1 << 3;
/// Media-query bitmask bit for `(forced-colors: active)` (Windows High Contrast / Forced Colors).
pub const MEDIA_FLAG_FORCED_COLORS: u32 = 1 << 4;

/// Pure zero-allocation builder decoding the raw JS `matchMedia` bitmask (including bit 4
/// `(forced-colors: active)` mapped to [`ContrastLevel::High`]), `window.devicePixelRatio`,
/// and probed browser font-size multiplier (`1.0` = 16px default).
#[inline]
pub fn theme_from_media_flag_bits(
    flags: u32,
    device_pixel_ratio: f32,
    font_scale: f32,
) -> ThemeSnapshot {
    theme_from_media_flags(
        (flags & MEDIA_FLAG_DARK) != 0,
        (flags & (MEDIA_FLAG_CONTRAST_MORE | MEDIA_FLAG_FORCED_COLORS)) != 0,
        (flags & MEDIA_FLAG_REDUCED_MOTION) != 0,
        (flags & MEDIA_FLAG_REDUCED_TRANSPARENCY) != 0,
        device_pixel_ratio,
        font_scale,
    )
}

/// Pure zero-allocation builder constructing a [`ThemeSnapshot`] from browser media-query flags,
/// `window.devicePixelRatio`, and probed browser font-size multiplier (`1.0` = 16px default).
#[inline]
pub fn theme_from_media_flags(
    dark: bool,
    high_contrast: bool,
    reduced_motion: bool,
    reduced_transparency: bool,
    device_pixel_ratio: f32,
    font_scale: f32,
) -> ThemeSnapshot {
    let scale_x100 = if device_pixel_ratio.is_finite() && device_pixel_ratio > 0.0 {
        (device_pixel_ratio * 100.0)
            .round()
            .clamp(1.0, f32::from(u16::MAX)) as u16
    } else {
        100
    };
    ThemeSnapshot {
        color_scheme: Some(if dark {
            ColorScheme::Dark
        } else {
            ColorScheme::Light
        }),
        contrast: if high_contrast {
            ContrastLevel::High
        } else {
            ContrastLevel::Standard
        },
        reduced_motion,
        reduced_transparency,
        accent_rgba: 0x007A_FFFF,
        font_scale_x1000: clamp_font_scale_x1000(f64::from(font_scale)),
        scale_factor_x100: scale_x100,
    }
}

/// Pure builder constructing a [`LocaleSnapshot`] from browser `navigator.language` and `Intl`
/// timezone fields.
pub fn locale_from_browser_fields(
    lang_tag: &str,
    timezone: Option<&str>,
    uses_24h_clock: bool,
) -> LocaleSnapshot {
    let tz = timezone.filter(|s| !s.is_empty()).map(str::to_owned);
    parse_locale_tag(lang_tag, tz, uses_24h_clock)
}

/// Browser [`SystemEnvBackend`] for Direct-FFI and `ServiceSlots`.
pub struct WebSystemEnv {
    theme: Mutex<ThemeSnapshot>,
    locale: Mutex<LocaleSnapshot>,
}

impl Default for WebSystemEnv {
    fn default() -> Self {
        Self::new()
    }
}

impl WebSystemEnv {
    /// Captures the live browser theme & locale snapshot (or defaults on non-wasm32 hosts).
    pub fn new() -> Self {
        Self::with_initial(query_live_theme(), query_live_locale())
    }

    /// Creates an instance seeded with explicit snapshots (deterministic tests).
    pub fn with_initial(theme: ThemeSnapshot, locale: LocaleSnapshot) -> Self {
        let theme = Mutex::new(theme);
        let locale = Mutex::new(locale);
        drop(theme.lock());
        drop(locale.lock());
        Self { theme, locale }
    }

    /// Re-queries live browser media flags and updates the cached [`ThemeSnapshot`].
    pub fn refresh_theme(&self) -> ThemeSnapshot {
        let next = query_live_theme();
        *self.theme.lock().unwrap_or_else(|e| e.into_inner()) = next;
        next
    }

    /// Re-queries live browser `navigator.language` / `Intl` timezone and updates the cached
    /// [`LocaleSnapshot`].
    pub fn refresh_locale(&self) -> LocaleSnapshot {
        let next = query_live_locale();
        *self.locale.lock().unwrap_or_else(|e| e.into_inner()) = next.clone();
        next
    }

    /// Overwrites the cached [`ThemeSnapshot`] (used by [`WebThemeWatcher`] and tests).
    pub fn set_theme(&self, theme: ThemeSnapshot) {
        *self.theme.lock().unwrap_or_else(|e| e.into_inner()) = theme;
    }

    /// Overwrites the cached [`LocaleSnapshot`] (used by [`WebThemeWatcher`] and tests).
    pub fn set_locale(&self, locale: LocaleSnapshot) {
        *self.locale.lock().unwrap_or_else(|e| e.into_inner()) = locale;
    }

    /// Returns the cached [`ThemeSnapshot`] without heap allocation.
    pub fn current_theme(&self) -> ThemeSnapshot {
        *self.theme.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Returns a cloned snapshot of the cached [`LocaleSnapshot`].
    pub fn current_locale(&self) -> LocaleSnapshot {
        self.locale
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

impl SystemEnvBackend for WebSystemEnv {
    fn get_theme(&self) -> Result<ThemeSnapshot, ServiceError> {
        #[cfg(target_arch = "wasm32")]
        {
            Ok(self.refresh_theme())
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            Ok(self.current_theme())
        }
    }

    fn get_locale(&self) -> Result<LocaleSnapshot, ServiceError> {
        #[cfg(target_arch = "wasm32")]
        {
            Ok(self.refresh_locale())
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            Ok(self.current_locale())
        }
    }
}

/// Live browser `matchMedia` (color scheme, contrast, reduced motion, reduced transparency,
/// re-arming DPR `resolution: <dpr>dppx`) and `languagechange` watcher emitting retained
/// Direct-FFI `theme_changed`/`locale_changed` events or invoking a typed observer callback.
pub struct WebThemeWatcher {
    watcher_id: u64,
    env: Arc<WebSystemEnv>,
    on_event: SystemEnvObserver,
}

impl WebThemeWatcher {
    /// Installs live browser `matchMedia`, DPR, and `languagechange` listeners emitting retained
    /// `theme_changed` / `locale_changed` events directly into `sink` (e.g. `DirectEventHub`).
    pub fn install(env: Arc<WebSystemEnv>, sink: NvDirectEventSink) -> Self {
        let on_event: SystemEnvObserver = Arc::new(move |ev| match ev {
            SystemEnvEvent::ThemeChanged(theme) => {
                let _ = emit_system_env_theme_changed(
                    sink,
                    SurfaceToken::NULL,
                    RawThemeSnapshot::from(theme),
                );
            }
            SystemEnvEvent::LocaleChanged(locale) => {
                let _ = emit_system_env_locale_changed(sink, SurfaceToken::NULL, locale);
            }
        });
        Self::install_observer(env, on_event)
    }

    /// Installs live browser `matchMedia`, DPR, and `languagechange` listeners delivering typed
    /// [`SystemEnvEvent`]s directly to `on_event` (zero byte encoding).
    pub fn install_observer(env: Arc<WebSystemEnv>, on_event: SystemEnvObserver) -> Self {
        let watcher_id = NEXT_WATCHER_ID.fetch_add(1, Ordering::Relaxed);
        #[cfg(target_arch = "wasm32")]
        wasm_impl::install_watcher(watcher_id, Arc::clone(&env), Arc::clone(&on_event));
        Self {
            watcher_id,
            env,
            on_event,
        }
    }

    /// Updates the cached [`ThemeSnapshot`] and emits [`SystemEnvEvent::ThemeChanged`].
    pub fn notify_theme_change(&self, theme: ThemeSnapshot) {
        self.env.set_theme(theme);
        (self.on_event)(SystemEnvEvent::ThemeChanged(theme));
    }

    /// Updates the cached [`LocaleSnapshot`] and emits [`SystemEnvEvent::LocaleChanged`].
    pub fn notify_locale_change(&self, locale: LocaleSnapshot) {
        self.env.set_locale(locale.clone());
        (self.on_event)(SystemEnvEvent::LocaleChanged(locale));
    }

    /// Returns raw live Rust and JS watcher slab counts WITHOUT triggering a hidden reap so leak
    /// tests verify automatic deferred reaping directly.
    pub fn debug_slab_counts() -> SystemEnvSlabCounts {
        #[cfg(target_arch = "wasm32")]
        {
            wasm_impl::debug_slab_counts()
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            SystemEnvSlabCounts::default()
        }
    }

    /// Returns how many times the live re-arming `matchMedia("(resolution: <dpr>dppx)")` change
    /// listener (excluding `resize` fallbacks) has fired in this browser instance.
    pub fn debug_dpr_mql_fire_count() -> u32 {
        #[cfg(target_arch = "wasm32")]
        {
            wasm_impl::debug_dpr_mql_fire_count()
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            0
        }
    }
}

impl Drop for WebThemeWatcher {
    fn drop(&mut self) {
        #[cfg(target_arch = "wasm32")]
        wasm_impl::uninstall_watcher(self.watcher_id);
        let _ = self.watcher_id;
    }
}

pub(crate) fn query_live_theme() -> ThemeSnapshot {
    #[cfg(target_arch = "wasm32")]
    {
        let flags = wasm_impl::query_media_flags();
        let dpr = wasm_impl::query_dpr();
        let font_scale = wasm_impl::query_font_scale();
        theme_from_media_flag_bits(flags, dpr, font_scale)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        ThemeSnapshot::default()
    }
}

pub(crate) fn query_live_locale() -> LocaleSnapshot {
    #[cfg(target_arch = "wasm32")]
    {
        let lang = wasm_impl::query_language();
        let tz = wasm_impl::query_timezone();
        let hour24 = wasm_impl::query_uses_24h();
        locale_from_browser_fields(
            if lang.is_empty() { "en-US" } else { &lang },
            (!tz.is_empty()).then_some(tz.as_str()),
            hour24,
        )
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        LocaleSnapshot::default()
    }
}
