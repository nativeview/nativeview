//! Live System Theme ([`ThemeSnapshot`]) and Locale ([`LocaleSnapshot`]) capability
//! (`SERVICE_SYSTEM_ENV = 0x0014`) backed by `spec/system_env.nve.rs`.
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

use std::any::{Any, TypeId};
use std::mem::{offset_of, size_of};
use std::sync::{Arc, Mutex};

pub use generated::{
    box_system_env_host_ops, decode_system_env_locale_changed, decode_system_env_theme_changed,
    emit_system_env_locale_changed, emit_system_env_theme_changed, DirectSystemEnvClient,
    LocaleSnapshot, NveModSystemEnvHostOps, RawColorScheme, RawContrastLevel, RawThemeSnapshot,
    SystemEnvLocaleChangedEvent, SystemEnvThemeChangedEvent, TextDirection,
    NVE_MOD_SYSTEM_ENV_SCHEMA_HASH, NVE_MOD_SYSTEM_ENV_SERVICE_ID,
};
pub use nve_abi::{ColorScheme, ContrastLevel, SERVICE_SYSTEM_ENV};
use nve_abi::{NveModStatus, OwnedHostOps};
use nve_host_services::{
    dispatch_wire_to_reply, pack_typed, resolve_typed, CompletionSink, HandlerReply,
    HostServiceByteTransport, HostServiceHandler, HostServiceProvider, ServiceError, ServiceSlot,
    ServiceSlotId, TypedEventBus, TypedEventSubscription, SLOT_SYSTEM_ENV,
};

pub use native::{parse_locale_tag, NativeSystemEnv};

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
    pub fn font_scale(&self) -> f32 {
        f32::from(self.font_scale_x1000) / 1000.0
    }

    pub fn scale_factor(&self) -> f32 {
        f32::from(self.scale_factor_x100) / 100.0
    }

    /// Encodes this 12-byte POD snapshot into its canonical little-endian byte layout
    /// (byte-identical to [`RawThemeSnapshot::encode_wire`]) with zero heap allocation.
    #[inline]
    pub const fn to_repr_c_bytes(&self) -> [u8; THEME_SNAPSHOT_REPR_C_LEN] {
        let raw = RawThemeSnapshot::from_theme(*self);
        let [a0, a1, a2, a3] = raw.accent_rgba.to_le_bytes();
        let [f0, f1] = raw.font_scale_x1000.to_le_bytes();
        let [s0, s1] = raw.scale_factor_x100.to_le_bytes();
        [
            raw.color_scheme.to_u8(),
            raw.contrast.to_u8(),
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
    nve_abi::codec::with_stack_writer::<512, _>(|w| locale.encode_wire(w), |b| b.to_vec())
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

/// Direct typed in-process backend for [`SERVICE_SYSTEM_ENV`].
///
/// In-process Rust callers invoke this trait directly via [`nve_host_services::resolve_typed`]
/// or [`nve_host_services::ServiceSlots`] with zero serialization and zero byte allocation.
pub trait SystemEnvBackend: Send + Sync {
    fn get_theme(&self) -> Result<ThemeSnapshot, ServiceError>;
    fn get_locale(&self) -> Result<LocaleSnapshot, ServiceError>;
}

impl ServiceSlot for dyn SystemEnvBackend {
    const SLOT: ServiceSlotId = SLOT_SYSTEM_ENV;
}

struct WireAdapter<'a, B: SystemEnvBackend + ?Sized>(&'a B);

impl<B: SystemEnvBackend + ?Sized> generated::SystemEnvBackend for WireAdapter<'_, B> {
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

/// Dispatches a `SERVICE_SYSTEM_ENV` binary request via the generated zero-waste wire dispatcher,
/// keeping replies `<= 4096` bytes inline with zero heap allocation.
#[inline]
pub fn dispatch_host_service<B: SystemEnvBackend + ?Sized>(
    backend: &B,
    method_id: u32,
    request: &[u8],
) -> Result<HandlerReply, ServiceError> {
    dispatch_wire_to_reply(|on_reply| {
        generated::wire::dispatch_system_env_wire(
            &WireAdapter(backend),
            method_id,
            request,
            on_reply,
        )
    })
}

/// Typed ergonomic client for querying and subscribing to live system theme and locale updates.
#[derive(Debug, Clone, Copy)]
pub struct SystemEnvClient<'a, P: HostServiceProvider + ?Sized> {
    provider: &'a P,
}

impl<'a, P: HostServiceProvider + ?Sized> SystemEnvClient<'a, P> {
    pub const fn new(provider: &'a P) -> Self {
        Self { provider }
    }

    pub fn get_theme(&self) -> Result<ThemeSnapshot, ServiceError> {
        use generated::SystemEnvBackend as _;
        if let Some(backend) = resolve_typed::<dyn SystemEnvBackend>(
            self.provider,
            SERVICE_SYSTEM_ENV,
            METHOD_GET_THEME,
        ) {
            return backend.get_theme();
        }
        let wire = generated::wire::WireSystemEnvClient::new(HostServiceByteTransport::new(
            self.provider,
        ));
        let res = wire.get_theme();
        wire.into_inner().finish(res).map(ThemeSnapshot::from)
    }

    pub fn get_locale(&self) -> Result<LocaleSnapshot, ServiceError> {
        use generated::SystemEnvBackend as _;
        if let Some(backend) = resolve_typed::<dyn SystemEnvBackend>(
            self.provider,
            SERVICE_SYSTEM_ENV,
            METHOD_GET_LOCALE,
        ) {
            return backend.get_locale();
        }
        let wire = generated::wire::WireSystemEnvClient::new(HostServiceByteTransport::new(
            self.provider,
        ));
        let res = wire.get_locale();
        wire.into_inner().finish(res)
    }

    /// Subscribes directly to typed [`ThemeSnapshot`] updates on the provider's [`TypedEventBus`].
    pub fn subscribe_theme<F>(
        &self,
        replay_retained: bool,
        handler: F,
    ) -> Result<TypedEventSubscription, ServiceError>
    where
        F: Fn(&ThemeSnapshot) + Send + Sync + 'static,
    {
        let bus = self
            .provider
            .typed_event_bus()
            .ok_or(ServiceError::Unsupported)?;
        Ok(SystemEnvBridge::subscribe_theme(
            bus,
            replay_retained,
            handler,
        ))
    }

    /// Subscribes directly to typed [`LocaleSnapshot`] updates on the provider's [`TypedEventBus`].
    pub fn subscribe_locale<F>(
        &self,
        replay_retained: bool,
        handler: F,
    ) -> Result<TypedEventSubscription, ServiceError>
    where
        F: Fn(&LocaleSnapshot) + Send + Sync + 'static,
    {
        let bus = self
            .provider
            .typed_event_bus()
            .ok_or(ServiceError::Unsupported)?;
        Ok(SystemEnvBridge::subscribe_locale(
            bus,
            replay_retained,
            handler,
        ))
    }

    /// Drains queued [`SystemEnvEvent`]s directly from the provider's [`TypedEventBus`].
    pub fn drain_events(&self) -> Vec<Arc<SystemEnvEvent>> {
        self.provider
            .typed_event_bus()
            .map(|bus| bus.drain_typed::<SystemEnvEvent>())
            .unwrap_or_default()
    }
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

    /// Fetches the current theme and locale from `provider` and publishes both retained snapshots
    /// onto `bus` with zero serialization.
    pub fn sync_from_provider<P: HostServiceProvider + ?Sized>(
        &self,
        provider: &P,
        bus: &TypedEventBus,
    ) -> Result<(ThemeSnapshot, LocaleSnapshot), ServiceError> {
        let client = SystemEnvClient::new(provider);
        let theme = client.get_theme()?;
        let locale = client.get_locale()?;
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

/// Deterministic in-memory [`HostServiceHandler`] for [`SERVICE_SYSTEM_ENV`].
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

impl HostServiceHandler for MemorySystemEnv {
    fn service_id(&self) -> u32 {
        SERVICE_SYSTEM_ENV
    }

    fn handle(
        &self,
        method_id: u32,
        _request_id: u64,
        request: &[u8],
        _done: &CompletionSink,
    ) -> Result<HandlerReply, ServiceError> {
        dispatch_host_service(self, method_id, request)
    }

    fn typed_backend(self: Arc<Self>) -> Option<(TypeId, Arc<dyn Any + Send + Sync>)> {
        Some(pack_typed::<dyn SystemEnvBackend>(self))
    }
}
