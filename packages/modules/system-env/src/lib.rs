//! Live System Theme ([`ThemeSnapshot`]) and Locale ([`LocaleSnapshot`]) capability
//! (`NVE_MOD_SYSTEM_ENV_SERVICE_ID`) backed by `spec/system_env.nve.rs`.
//!
//! Supports lock-free single-binary [`ServiceSlots`](nve_host_services::ServiceSlots) dispatch
//! (`SLOT_SYSTEM_ENV`), wire-free Direct-First C-ABI ops ([`NveModSystemEnvHostOps`] /
//! [`DirectSystemEnvClient`]), generated retained snapshot events (`theme_changed`,
//! `locale_changed`), and direct typed in-process delivery ([`SystemEnvEvent`] / [`SystemEnvBridge`]).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod generated {
    include!(concat!(env!("OUT_DIR"), "/system_env_hybrid.generated.rs"));
}
pub mod native;

use std::mem::{offset_of, size_of};
use std::sync::{Arc, Mutex};

pub use generated::{
    box_system_env_host_ops, decode_system_env_locale_changed, decode_system_env_theme_changed,
    emit_system_env_locale_changed, emit_system_env_theme_changed, DirectSystemEnvClient,
    LocaleSnapshot, NveModSystemEnvHostOps, RawColorScheme, RawContrastLevel, RawThemeSnapshot,
    SystemEnvLocaleChangedEvent, SystemEnvThemeChangedEvent, TextDirection,
    NVE_MOD_SYSTEM_ENV_SCHEMA_HASH, NVE_MOD_SYSTEM_ENV_SERVICE_ID,
};
pub use nve_abi::{ColorScheme, ContrastLevel};
use nve_abi::{NveModStatus, OwnedHostOps};
use nve_host_services::{
    ServiceError, ServiceSlot, ServiceSlotId, TypedEventBus, TypedEventSubscription,
    SLOT_SYSTEM_ENV,
};

pub use native::{parse_linux_text_scale, parse_locale_tag, NativeSystemEnv};

/// Minimum sanitized `font_scale_x1000` (`0.5×`).
pub const FONT_SCALE_MIN_X1000: u16 = 500;
/// Default unscaled `font_scale_x1000` (`1.0×`).
pub const FONT_SCALE_DEFAULT_X1000: u16 = 1000;
/// Maximum sanitized `font_scale_x1000` (`3.5×`).
pub const FONT_SCALE_MAX_X1000: u16 = 3500;

/// Clamps a raw floating-point font-scale multiplier into `[500, 3500]` (`0.5×..=3.5×`),
/// mapping `NaN`, `±Inf`, and non-positive values (`<= 0.0`) back to `1000` (`1.0×`).
#[inline]
pub fn clamp_font_scale_x1000(factor: f64) -> u16 {
    if !factor.is_finite() || factor <= 0.0 {
        return FONT_SCALE_DEFAULT_X1000;
    }
    (factor.clamp(0.5, 3.5) * 1000.0).round() as u16
}

pub const METHOD_GET_THEME: u32 = generated::NVE_MOD_SYSTEM_ENV_METHOD_GET_THEME;
pub const METHOD_GET_LOCALE: u32 = generated::NVE_MOD_SYSTEM_ENV_METHOD_GET_LOCALE;

pub const EVENT_THEME_CHANGED: u32 = generated::NVE_MOD_SYSTEM_ENV_EVENT_THEME_CHANGED;
pub const EVENT_LOCALE_CHANGED: u32 = generated::NVE_MOD_SYSTEM_ENV_EVENT_LOCALE_CHANGED;

/// Exact C-ABI POD size in bytes of [`ThemeSnapshot`] and [`RawThemeSnapshot`].
pub const THEME_SNAPSHOT_REPR_C_LEN: usize = 12;

/// Direct `#[repr(C)]` system theme & display accessibility snapshot.
///
/// `color_scheme: Option<ColorScheme>` uses niche optimization (`size_of == 1`: `None = 0`,
/// `Some(Light) = 1`, `Some(Dark) = 2`), matching [`RawThemeSnapshot`]'s 12-byte C-ABI layout.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ThemeSnapshot {
    pub color_scheme: Option<ColorScheme>,
    pub contrast: ContrastLevel,
    pub reduced_motion: bool,
    pub reduced_transparency: bool,
    pub accent_rgba: u32,
    pub font_scale_x1000: u16,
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

    pub fn scale_factor(&self) -> f32 {
        f32::from(self.scale_factor_x100) / 100.0
    }

    /// Encodes this 12-byte POD snapshot into its canonical little-endian byte layout
    /// (byte-identical to `<RawThemeSnapshot as nve_abi::codec::NveEncode>::encode`) with zero heap allocation.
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
    nve_abi::codec::with_stack_writer::<512, _>(
        |w| nve_abi::codec::NveEncode::encode(locale, w),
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
    ThemeChanged(ThemeSnapshot),
    LocaleChanged(LocaleSnapshot),
}

/// Direct typed in-process backend for live system theme and locale queries.
pub trait SystemEnvBackend: Send + Sync {
    fn get_theme(&self) -> Result<ThemeSnapshot, ServiceError>;
    fn get_locale(&self) -> Result<LocaleSnapshot, ServiceError>;
}

impl ServiceSlot for dyn SystemEnvBackend {
    const SLOT: ServiceSlotId = SLOT_SYSTEM_ENV;
}

struct OwnedBackendAdapter<B: SystemEnvBackend + ?Sized>(Arc<B>);

impl<B: SystemEnvBackend + ?Sized> generated::SystemEnvBackend for OwnedBackendAdapter<B> {
    #[inline]
    fn get_theme(&self) -> Result<RawThemeSnapshot, NveModStatus> {
        self.0
            .get_theme()
            .map(RawThemeSnapshot::from)
            .map_err(NveModStatus::from)
    }

    #[inline]
    fn get_locale(&self) -> Result<LocaleSnapshot, NveModStatus> {
        self.0.get_locale().map_err(NveModStatus::from)
    }
}

/// Boxes any [`SystemEnvBackend`] into a Direct-First C-ABI [`NveModSystemEnvHostOps`] table.
pub fn box_system_env_backend_host_ops<B: SystemEnvBackend + 'static>(
    backend: Arc<B>,
) -> OwnedHostOps<NveModSystemEnvHostOps> {
    box_system_env_host_ops(Arc::new(OwnedBackendAdapter(backend)))
}

/// Zero-serialization bridge delivering live [`ThemeSnapshot`] and [`LocaleSnapshot`] updates
/// over [`TypedEventBus`] with retained snapshot replay.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemEnvBridge;

impl SystemEnvBridge {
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
        let theme = backend.get_theme()?;
        let locale = backend.get_locale()?;
        Self::publish_theme(bus, theme);
        Self::publish_locale(bus, locale.clone());
        Ok((theme, locale))
    }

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
pub struct MemorySystemEnv {
    state: Mutex<MemorySystemEnvState>,
}

impl Default for MemorySystemEnv {
    fn default() -> Self {
        Self::new()
    }
}

impl MemorySystemEnv {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(MemorySystemEnvState {
                theme: ThemeSnapshot::default(),
                locale: LocaleSnapshot::default(),
                listeners: Vec::new(),
            }),
        }
    }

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

    pub fn set_theme_and_publish(&self, bus: &TypedEventBus, theme: ThemeSnapshot) -> usize {
        self.set_theme(theme);
        SystemEnvBridge::publish_theme(bus, theme)
    }

    pub fn set_locale_and_publish(&self, bus: &TypedEventBus, locale: LocaleSnapshot) -> usize {
        self.set_locale(locale.clone());
        SystemEnvBridge::publish_locale(bus, locale)
    }

    pub fn theme(&self) -> ThemeSnapshot {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).theme
    }

    pub fn locale(&self) -> LocaleSnapshot {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .locale
            .clone()
    }
}

impl SystemEnvBackend for MemorySystemEnv {
    fn get_theme(&self) -> Result<ThemeSnapshot, ServiceError> {
        Ok(self.theme())
    }

    fn get_locale(&self) -> Result<LocaleSnapshot, ServiceError> {
        Ok(self.locale())
    }
}

