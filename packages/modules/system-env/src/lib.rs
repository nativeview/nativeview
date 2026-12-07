//! Live system theme ([`ThemeSnapshot`]) and locale ([`LocaleSnapshot`]) capability module
//! (`NV_MOD_SYSTEM_ENV_SERVICE_ID = 0x0014`) for [Native View Engine](https://docs.rs/nativeview).
//!
//! `nativeview-system-env` provides a single-source hybrid spec (`src/spec.rs`) that exposes OS
//! appearance, contrast, reduced-motion, font scaling, accent color, locale, text direction, and
//! timezone through:
//! - Lock-free [`ServiceSlots`](nativeview_host_services::ServiceSlots) dispatch (`SLOT_SYSTEM_ENV`).
//! - Wire-free Direct-First C-ABI ops ([`NvModSystemEnvHostOps`] / [`DirectSystemEnvClient`]).
//! - Zero-serialization typed updates with retained replay via [`SystemEnvBridge`] and
//!   [`TypedEventBus`].
//! - Pure-Rust POSIX/BCP-47 locale and Linux text-scale parsers ([`parse_locale_tag`],
//!   [`parse_linux_text_scale`]) plus deterministic [`MemorySystemEnv`] for headless tests.
//!
//! ![Native View Engine Platform Host Integration](https://nativeview.org/assets/docs/module-platform-host.svg)
//!
//! ## Quick Start
//!
//! Publish and observe live system theme and locale snapshots through [`MemorySystemEnv`] and
//! [`SystemEnvBridge`]:
//!
//! ```rust
//! use nativeview_host_services::TypedEventBus;
//! use nativeview_system_env::{
//!     parse_locale_tag, ColorScheme, MemorySystemEnv, SystemEnvBridge, TextDirection, ThemeSnapshot,
//! };
//!
//! let env = MemorySystemEnv::new();
//! let bus = TypedEventBus::new();
//!
//! // Update the in-memory theme and publish a retained snapshot onto the event bus.
//! let dark = ThemeSnapshot {
//!     color_scheme: Some(ColorScheme::Dark),
//!     reduced_motion: true,
//!     ..ThemeSnapshot::default()
//! };
//! env.set_theme_and_publish(&bus, dark);
//! assert_eq!(env.theme().color_scheme, Some(ColorScheme::Dark));
//!
//! // Parse POSIX or BCP-47 locale identifiers into a normalized snapshot.
//! let locale = parse_locale_tag("ar_EG.UTF-8", Some("Africa/Cairo".into()), true);
//! assert_eq!(locale.tag, "ar-EG");
//! assert_eq!(locale.text_direction, TextDirection::Rtl);
//! ```
//!
//! ## Feature Flags
//!
//! | Feature | Enables |
//! | :--- | :--- |
//! | `spec` *(default)* | Pure-Rust ABI types, codecs, [`MemorySystemEnv`], [`SystemEnvBridge`], and parsers. |
//! | `native` | Links the canonical Apple/Win32/Linux OS cores and exposes `native::NativeSystemEnv`. |
//!
//! ## Key Types & Modules
//!
//! - [`ThemeSnapshot`] & [`RawThemeSnapshot`] — 12-byte `#[repr(C)]` POD theme/accessibility snapshot.
//! - [`LocaleSnapshot`] & [`TextDirection`] — normalized BCP-47 language/region, clock, and timezone info.
//! - [`SystemEnvBridge`] & [`SystemEnvEvent`] — zero-serialization [`TypedEventBus`] publisher and subscriber helpers.
//! - [`MemorySystemEnv`] — deterministic in-memory [`SystemEnvBackend`] for tests and headless surfaces.
//! - [`spec`] — generated hybrid C-ABI contract, host ops table, and event codecs.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod spec;
#[cfg(feature = "native")]
pub mod native;
mod parse;

use std::mem::{offset_of, size_of};
use std::sync::{Arc, Mutex};

pub use spec::{
    box_system_env_host_ops, decode_system_env_locale_changed, decode_system_env_theme_changed,
    emit_system_env_locale_changed, emit_system_env_theme_changed, DirectSystemEnvClient,
    LocaleSnapshot, NvModSystemEnvHostOps, RawColorScheme, RawContrastLevel, RawThemeSnapshot,
    SystemEnvBackend, SystemEnvContract, SystemEnvLocaleChangedEvent, SystemEnvProvider,
    SystemEnvService, SystemEnvThemeChangedEvent, TextDirection, NV_MOD_SYSTEM_ENV_SCHEMA_HASH,
    NV_MOD_SYSTEM_ENV_SERVICE_ID,
};
pub use nativeview_abi::{ColorScheme, ContrastLevel};
use nativeview_abi::NvModStatus;
use nativeview_host_services::{
    ServiceError, ServiceSlot, ServiceSlotId, TypedEventBus, TypedEventSubscription,
    SLOT_SYSTEM_ENV,
};

#[cfg(feature = "native")]
pub use native::NativeSystemEnv;
pub use parse::{parse_linux_text_scale, parse_locale_tag};

/// Minimum sanitized `font_scale_x1000` (`0.5×`).
pub const FONT_SCALE_MIN_X1000: u16 = 500;
/// Default unscaled `font_scale_x1000` (`1.0×`).
pub const FONT_SCALE_DEFAULT_X1000: u16 = 1000;
/// Maximum sanitized `font_scale_x1000` (`3.5×`).
pub const FONT_SCALE_MAX_X1000: u16 = 3500;

/// Clamps a raw floating-point font-scale multiplier into `[500, 3500]` (`0.5×..=3.5×`),
/// mapping `NaN`, `±Inf`, and non-positive values (`<= 0.0`) back to `1000` (`1.0×`).
///
/// # Examples
///
/// ```rust
/// use nativeview_system_env::clamp_font_scale_x1000;
///
/// assert_eq!(clamp_font_scale_x1000(1.25), 1250);
/// assert_eq!(clamp_font_scale_x1000(f64::NAN), 1000);
/// assert_eq!(clamp_font_scale_x1000(10.0), 3500);
/// ```
#[inline]
pub fn clamp_font_scale_x1000(factor: f64) -> u16 {
    if !factor.is_finite() || factor <= 0.0 {
        return FONT_SCALE_DEFAULT_X1000;
    }
    (factor.clamp(0.5, 3.5) * 1000.0).round() as u16
}

/// Method ID for `SystemEnvSpec::get_theme`.
pub const METHOD_GET_THEME: u32 = spec::NV_MOD_SYSTEM_ENV_METHOD_GET_THEME;
/// Method ID for `SystemEnvSpec::get_locale`.
pub const METHOD_GET_LOCALE: u32 = spec::NV_MOD_SYSTEM_ENV_METHOD_GET_LOCALE;

/// Event ID for `SystemEnvSpec::theme_changed`.
pub const EVENT_THEME_CHANGED: u32 = spec::NV_MOD_SYSTEM_ENV_EVENT_THEME_CHANGED;
/// Event ID for `SystemEnvSpec::locale_changed`.
pub const EVENT_LOCALE_CHANGED: u32 = spec::NV_MOD_SYSTEM_ENV_EVENT_LOCALE_CHANGED;

/// Exact C-ABI POD size in bytes of [`ThemeSnapshot`] and [`RawThemeSnapshot`].
pub const THEME_SNAPSHOT_REPR_C_LEN: usize = 12;

/// Direct `#[repr(C)]` system theme & display accessibility snapshot.
///
/// `color_scheme: Option<ColorScheme>` uses niche optimization (`size_of == 1`: `None = 0`,
/// `Some(Light) = 1`, `Some(Dark) = 2`), matching [`RawThemeSnapshot`]'s 12-byte C-ABI layout.
///
/// # Examples
///
/// ```rust
/// use nativeview_system_env::ThemeSnapshot;
///
/// let snap = ThemeSnapshot { font_scale_x1000: 1500, scale_factor_x100: 200, ..Default::default() };
/// assert_eq!(snap.font_scale(), 1.5);
/// assert_eq!(snap.scale_factor(), 2.0);
///
/// let bytes = snap.to_repr_c_bytes();
/// assert_eq!(ThemeSnapshot::from_repr_c_bytes(&bytes).unwrap(), snap);
/// ```
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ThemeSnapshot {
    /// Preferred OS appearance (`None` when unspecified).
    pub color_scheme: Option<ColorScheme>,
    /// System contrast preference (`Standard` or `High`).
    pub contrast: ContrastLevel,
    /// Whether the user prefers reduced motion animations.
    pub reduced_motion: bool,
    /// Whether the user prefers reduced transparency / frosted effects.
    pub reduced_transparency: bool,
    /// System accent color packed as `0xRRGGBBAA` RGBA bytes.
    pub accent_rgba: u32,
    /// User typography scale multiplied by `1000` (e.g. `1000` = `1.0×`).
    pub font_scale_x1000: u16,
    /// Display backing scale factor multiplied by `100` (e.g. `200` = `2.0×`).
    pub scale_factor_x100: u16,
}

const _: () = {
    assert!(size_of::<ThemeSnapshot>() == THEME_SNAPSHOT_REPR_C_LEN);
    assert!(offset_of!(ThemeSnapshot, color_scheme) == 0);
    assert!(offset_of!(ThemeSnapshot, contrast) == 1);
    assert!(offset_of!(ThemeSnapshot, reduced_motion) == 2);
    assert!(offset_of!(ThemeSnapshot, reduced_transparency) == 3);
    assert!(offset_of!(ThemeSnapshot, accent_rgba) == 4);
    assert!(offset_of!(ThemeSnapshot, font_scale_x1000) == 8);
    assert!(offset_of!(ThemeSnapshot, scale_factor_x100) == 10);

    assert!(size_of::<RawThemeSnapshot>() == THEME_SNAPSHOT_REPR_C_LEN);
    assert!(offset_of!(RawThemeSnapshot, color_scheme) == 0);
    assert!(offset_of!(RawThemeSnapshot, contrast) == 1);
    assert!(offset_of!(RawThemeSnapshot, reduced_motion) == 2);
    assert!(offset_of!(RawThemeSnapshot, reduced_transparency) == 3);
    assert!(offset_of!(RawThemeSnapshot, accent_rgba) == 4);
    assert!(offset_of!(RawThemeSnapshot, font_scale_x1000) == 8);
    assert!(offset_of!(RawThemeSnapshot, scale_factor_x100) == 10);
};

impl Default for ThemeSnapshot {
    fn default() -> Self {
        Self {
            color_scheme: Some(ColorScheme::Light),
            contrast: ContrastLevel::Standard,
            reduced_motion: false,
            reduced_transparency: false,
            accent_rgba: 0x007A_FFFF,
            font_scale_x1000: 1000,
            scale_factor_x100: 100,
        }
    }
}

impl RawThemeSnapshot {
    #[inline]
    const fn from_theme(s: ThemeSnapshot) -> Self {
        Self {
            color_scheme: match s.color_scheme {
                None => RawColorScheme::Unspecified,
                Some(ColorScheme::Light) => RawColorScheme::Light,
                Some(ColorScheme::Dark) => RawColorScheme::Dark,
            },
            contrast: match s.contrast {
                ContrastLevel::Standard => RawContrastLevel::Standard,
                ContrastLevel::High => RawContrastLevel::High,
            },
            reduced_motion: s.reduced_motion,
            reduced_transparency: s.reduced_transparency,
            accent_rgba: s.accent_rgba,
            font_scale_x1000: s.font_scale_x1000,
            scale_factor_x100: s.scale_factor_x100,
        }
    }
}

impl From<ThemeSnapshot> for RawThemeSnapshot {
    #[inline]
    fn from(s: ThemeSnapshot) -> Self {
        Self::from_theme(s)
    }
}

impl From<RawThemeSnapshot> for ThemeSnapshot {
    #[inline]
    fn from(r: RawThemeSnapshot) -> Self {
        Self {
            color_scheme: match r.color_scheme {
                RawColorScheme::Unspecified => None,
                RawColorScheme::Light => Some(ColorScheme::Light),
                RawColorScheme::Dark => Some(ColorScheme::Dark),
            },
            contrast: match r.contrast {
                RawContrastLevel::Standard => ContrastLevel::Standard,
                RawContrastLevel::High => ContrastLevel::High,
            },
            reduced_motion: r.reduced_motion,
            reduced_transparency: r.reduced_transparency,
            accent_rgba: r.accent_rgba,
            font_scale_x1000: r.font_scale_x1000,
            scale_factor_x100: r.scale_factor_x100,
        }
    }
}

impl ThemeSnapshot {
    /// Returns the sanitized typography scale multiplier in `[0.5, 3.5]` (`0` defaults to `1.0`).
    #[inline]
    pub fn font_scale(&self) -> f32 {
        if self.font_scale_x1000 == 0 {
            return 1.0;
        }
        (f32::from(self.font_scale_x1000) / 1000.0).clamp(0.5, 3.5)
    }

    /// Returns the display scale factor as a floating-point ratio (`scale_factor_x100 / 100.0`).
    pub fn scale_factor(&self) -> f32 {
        f32::from(self.scale_factor_x100) / 100.0
    }

    /// Encodes this 12-byte POD snapshot into its canonical little-endian byte layout
    /// (byte-identical to `<RawThemeSnapshot as nativeview_abi::codec::NvEncode>::encode`) with zero heap allocation.
    #[inline]
    pub const fn to_repr_c_bytes(&self) -> [u8; THEME_SNAPSHOT_REPR_C_LEN] {
        let raw = RawThemeSnapshot::from_theme(*self);
        let [a0, a1, a2, a3] = raw.accent_rgba.to_le_bytes();
        let [f0, f1] = raw.font_scale_x1000.to_le_bytes();
        let [s0, s1] = raw.scale_factor_x100.to_le_bytes();
        [
            raw.color_scheme.as_u8(),
            raw.contrast.as_u8(),
            raw.reduced_motion as u8,
            raw.reduced_transparency as u8,
            a0,
            a1,
            a2,
            a3,
            f0,
            f1,
            s0,
            s1,
        ]
    }

    /// Decodes a validated 12-byte little-endian [`ThemeSnapshot`] via
    /// [`decode_system_env_theme_changed`].
    #[inline]
    pub fn from_repr_c_bytes(bytes: &[u8]) -> Result<Self, ServiceError> {
        let ev = decode_system_env_theme_changed(bytes)?;
        Ok(Self::from(ev.snapshot))
    }
}

/// Ergonomic alias for [`LocaleSnapshot`].
pub type LocaleInfo = LocaleSnapshot;

impl Default for LocaleSnapshot {
    fn default() -> Self {
        Self {
            tag: "en-US".to_owned(),
            language: "en".to_owned(),
            region: "US".to_owned(),
            text_direction: TextDirection::Ltr,
            uses_24h_clock: false,
            timezone: "UTC".to_owned(),
        }
    }
}

/// Encodes a [`LocaleSnapshot`] push-event payload via the generated wire codec (stack-first).
#[inline]
pub fn encode_locale_changed_event(locale: &LocaleSnapshot) -> Result<Vec<u8>, ServiceError> {
    nativeview_abi::codec::with_stack_writer::<512, _>(
        |w| nativeview_abi::codec::NvEncode::encode(locale, w),
        |b| b.to_vec(),
    )
    .map_err(ServiceError::from)
}

/// Decodes a [`LocaleSnapshot`] push-event payload via [`decode_system_env_locale_changed`].
#[inline]
pub fn decode_locale_changed_event(bytes: &[u8]) -> Result<LocaleSnapshot, ServiceError> {
    Ok(decode_system_env_locale_changed(bytes)?.locale)
}

/// Direct typed system environment update event delivered with zero serialization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SystemEnvEvent {
    /// Emitted when system appearance, contrast, motion, accent, or scale factor changes.
    ThemeChanged(ThemeSnapshot),
    /// Emitted when system language, region, clock preference, or timezone changes.
    LocaleChanged(LocaleSnapshot),
}

impl ServiceSlot for SystemEnvService {
    const SLOT: ServiceSlotId = SLOT_SYSTEM_ENV;
}

impl SystemEnvService {
    /// Returns the current system theme decoded into [`ThemeSnapshot`].
    #[inline]
    pub fn theme_snapshot(&self) -> Result<ThemeSnapshot, NvModStatus> {
        self.get_theme().map(ThemeSnapshot::from)
    }
}

/// Zero-serialization bridge delivering live [`ThemeSnapshot`] and [`LocaleSnapshot`] updates
/// over [`TypedEventBus`] with retained snapshot replay.
///
/// # Examples
///
/// ```rust
/// use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
/// use nativeview_host_services::TypedEventBus;
/// use nativeview_system_env::{SystemEnvBridge, ThemeSnapshot};
///
/// let bus = TypedEventBus::new();
/// let saw_dark = Arc::new(AtomicBool::new(false));
/// let flag = Arc::clone(&saw_dark);
/// let _sub = SystemEnvBridge::subscribe_theme(&bus, false, move |t| {
///     flag.store(t.reduced_motion, Ordering::Relaxed);
/// });
/// SystemEnvBridge::publish_theme(&bus, ThemeSnapshot { reduced_motion: true, ..Default::default() });
/// assert!(saw_dark.load(Ordering::Relaxed));
/// ```
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemEnvBridge;

impl SystemEnvBridge {
    /// Creates a new [`SystemEnvBridge`] handle.
    pub const fn new() -> Self {
        Self
    }

    /// Publishes a retained [`ThemeSnapshot`] (notify-only, zero pull-queue growth) and queues
    /// [`SystemEnvEvent::ThemeChanged`] onto `bus` with zero byte encoding.
    pub fn publish_theme(bus: &TypedEventBus, theme: ThemeSnapshot) -> usize {
        let notified_snap = bus.publish_retained_notify(theme);
        let notified_ev = bus.publish(SystemEnvEvent::ThemeChanged(theme));
        notified_snap + notified_ev
    }

    /// Publishes a retained [`LocaleSnapshot`] (notify-only, zero pull-queue growth) and queues
    /// [`SystemEnvEvent::LocaleChanged`] onto `bus` with zero byte encoding.
    pub fn publish_locale(bus: &TypedEventBus, locale: LocaleSnapshot) -> usize {
        let notified_snap = bus.publish_retained_notify(locale.clone());
        let notified_ev = bus.publish(SystemEnvEvent::LocaleChanged(locale));
        notified_snap + notified_ev
    }

    /// Updates retained [`ThemeSnapshot`] & [`SystemEnvEvent::ThemeChanged`] and notifies live
    /// subscribers without appending to the pull queue.
    pub fn publish_theme_snapshot(bus: &TypedEventBus, theme: ThemeSnapshot) -> usize {
        let notified_snap = bus.publish_retained_notify(theme);
        let notified_ev = bus.publish_retained_notify(SystemEnvEvent::ThemeChanged(theme));
        notified_snap + notified_ev
    }

    /// Updates retained [`LocaleSnapshot`] & [`SystemEnvEvent::LocaleChanged`] and notifies live
    /// subscribers without appending to the pull queue.
    pub fn publish_locale_snapshot(bus: &TypedEventBus, locale: LocaleSnapshot) -> usize {
        let notified_snap = bus.publish_retained_notify(locale.clone());
        let notified_ev = bus.publish_retained_notify(SystemEnvEvent::LocaleChanged(locale));
        notified_snap + notified_ev
    }

    /// Fetches the current theme and locale from `backend` and publishes both retained snapshots
    /// onto `bus` with zero serialization.
    pub fn sync_from_backend<B: SystemEnvBackend + ?Sized>(
        &self,
        backend: &B,
        bus: &TypedEventBus,
    ) -> Result<(ThemeSnapshot, LocaleSnapshot), ServiceError> {
        let theme = ThemeSnapshot::from(backend.get_theme().map_err(ServiceError::from)?);
        let locale = backend.get_locale().map_err(ServiceError::from)?;
        Self::publish_theme(bus, theme);
        Self::publish_locale(bus, locale.clone());
        Ok((theme, locale))
    }

    /// Subscribes to [`ThemeSnapshot`] updates on `bus`, optionally replaying the latest retained snapshot.
    pub fn subscribe_theme<F>(
        bus: &TypedEventBus,
        replay_retained: bool,
        handler: F,
    ) -> TypedEventSubscription
    where
        F: Fn(&ThemeSnapshot) + Send + Sync + 'static,
    {
        bus.subscribe::<ThemeSnapshot, F>(replay_retained, handler)
    }

    /// Subscribes to [`LocaleSnapshot`] updates on `bus`, optionally replaying the latest retained snapshot.
    pub fn subscribe_locale<F>(
        bus: &TypedEventBus,
        replay_retained: bool,
        handler: F,
    ) -> TypedEventSubscription
    where
        F: Fn(&LocaleSnapshot) + Send + Sync + 'static,
    {
        bus.subscribe::<LocaleSnapshot, F>(replay_retained, handler)
    }

    /// Subscribes to combined [`SystemEnvEvent`] notifications on `bus`.
    pub fn subscribe_events<F>(bus: &TypedEventBus, handler: F) -> TypedEventSubscription
    where
        F: Fn(&SystemEnvEvent) + Send + Sync + 'static,
    {
        bus.subscribe::<SystemEnvEvent, F>(false, handler)
    }
}

type EnvListener = Arc<dyn Fn(&SystemEnvEvent) + Send + Sync>;

struct MemorySystemEnvState {
    theme: ThemeSnapshot,
    locale: LocaleSnapshot,
    listeners: Vec<EnvListener>,
}

/// Deterministic in-memory [`SystemEnvBackend`] for tests and headless environments.
///
/// # Examples
///
/// ```rust
/// use nativeview_system_env::{ColorScheme, MemorySystemEnv, ThemeSnapshot};
///
/// let env = MemorySystemEnv::new();
/// env.set_theme(ThemeSnapshot { color_scheme: Some(ColorScheme::Dark), ..Default::default() });
/// assert_eq!(env.theme().color_scheme, Some(ColorScheme::Dark));
/// ```
pub struct MemorySystemEnv {
    state: Mutex<MemorySystemEnvState>,
}

impl Default for MemorySystemEnv {
    fn default() -> Self {
        Self::new()
    }
}

impl MemorySystemEnv {
    /// Creates an in-memory backend seeded with [`ThemeSnapshot::default`] and [`LocaleSnapshot::default`].
    pub fn new() -> Self {
        Self {
            state: Mutex::new(MemorySystemEnvState {
                theme: ThemeSnapshot::default(),
                locale: LocaleSnapshot::default(),
                listeners: Vec::new(),
            }),
        }
    }

    /// Creates an in-memory backend seeded with explicit `theme` and `locale` snapshots.
    pub fn with_initial(theme: ThemeSnapshot, locale: LocaleSnapshot) -> Self {
        Self {
            state: Mutex::new(MemorySystemEnvState {
                theme,
                locale,
                listeners: Vec::new(),
            }),
        }
    }

    /// Registers a direct typed callback invoked whenever [`Self::set_theme`] or
    /// [`Self::set_locale`] updates the in-memory environment snapshot.
    pub fn add_listener<F>(&self, listener: F)
    where
        F: Fn(&SystemEnvEvent) + Send + Sync + 'static,
    {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .listeners
            .push(Arc::new(listener));
    }

    /// Replaces the current theme snapshot and notifies registered listeners.
    pub fn set_theme(&self, theme: ThemeSnapshot) {
        let listeners = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.theme = theme;
            st.listeners.clone()
        };
        if !listeners.is_empty() {
            let ev = SystemEnvEvent::ThemeChanged(theme);
            for cb in listeners {
                cb(&ev);
            }
        }
    }

    /// Replaces the current locale snapshot and notifies registered listeners.
    pub fn set_locale(&self, locale: LocaleSnapshot) {
        let listeners = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.locale = locale.clone();
            st.listeners.clone()
        };
        if !listeners.is_empty() {
            let ev = SystemEnvEvent::LocaleChanged(locale);
            for cb in listeners {
                cb(&ev);
            }
        }
    }

    /// Updates the theme snapshot and publishes it onto `bus` via [`SystemEnvBridge::publish_theme`].
    pub fn set_theme_and_publish(&self, bus: &TypedEventBus, theme: ThemeSnapshot) -> usize {
        self.set_theme(theme);
        SystemEnvBridge::publish_theme(bus, theme)
    }

    /// Updates the locale snapshot and publishes it onto `bus` via [`SystemEnvBridge::publish_locale`].
    pub fn set_locale_and_publish(&self, bus: &TypedEventBus, locale: LocaleSnapshot) -> usize {
        self.set_locale(locale.clone());
        SystemEnvBridge::publish_locale(bus, locale)
    }

    /// Returns the currently stored [`ThemeSnapshot`].
    pub fn theme(&self) -> ThemeSnapshot {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).theme
    }

    /// Returns a clone of the currently stored [`LocaleSnapshot`].
    pub fn locale(&self) -> LocaleSnapshot {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .locale
            .clone()
    }
}

impl SystemEnvBackend for MemorySystemEnv {
    fn get_theme(&self) -> Result<RawThemeSnapshot, NvModStatus> {
        Ok(RawThemeSnapshot::from(self.theme()))
    }

    fn get_locale(&self) -> Result<LocaleSnapshot, NvModStatus> {
        Ok(self.locale())
    }
}

