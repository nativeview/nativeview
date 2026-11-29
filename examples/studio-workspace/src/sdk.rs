//! Lean `NVE_IFACE_HOST = 5` (`SERVICE_WINDOW` / `SERVICE_CHANNEL`) + single-binary
//! [`ServiceSlots`] fallback for **Aether Studio Workspace**.
//!
//! Direct-First `NVE_IFACE_DIRECT_HOST = 6` state lives exclusively on `DioxusSurface::direct_host()`
//! / `DioxusSurface::direct_events()` and is accessed via [`crate::direct_host`].

use std::any::{Any, TypeId};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use nve_abi::{NveHostBatchError, NveHostCallbacks};
use nve_clipboard::{ClipboardBackend, MemoryClipboard};
use nve_haptics::{HapticsBackend, MemoryHaptics};
use nve_host_services::{
    FfiHostServices, HostChannelEvent, HostEvent, HostServiceProvider, InvokeResult,
    MemoryHostServices, ServiceError, ServiceSlots, TypedEventBus,
};
use nve_linking::{LinkingBackend, MemoryLinking};
use nve_system_env::{
    ColorScheme, LocaleSnapshot, MemorySystemEnv, NativeSystemEnv, SystemEnvBackend,
    SystemEnvBridge, SystemEnvEvent, ThemeSnapshot,
};

/// Synchronized host system environment snapshot (theme + locale).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudioSystemEnv {
    pub theme: ThemeSnapshot,
    pub locale: LocaleSnapshot,
}

impl Default for StudioSystemEnv {
    fn default() -> Self {
        Self {
            theme: ThemeSnapshot {
                color_scheme: Some(ColorScheme::Dark),
                ..ThemeSnapshot::default()
            },
            locale: LocaleSnapshot::default(),
        }
    }
}

/// Summary returned when applying or draining typed [`SystemEnvEvent`] or lean host-batch updates.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HostEventSyncReport {
    pub processed_events: usize,
    pub non_cancelled_responses: usize,
    pub updated_theme: Option<ThemeSnapshot>,
    pub updated_locale: Option<LocaleSnapshot>,
}

impl HostEventSyncReport {
    pub const fn env_changed(&self) -> bool {
        self.updated_theme.is_some() || self.updated_locale.is_some()
    }
}

/// Builds the default headless single-binary [`ServiceSlots`] snapshot.
///
/// Seeds deterministic in-memory `clipboard`, `system-env`, `linking`, and `haptics` slots;
/// intentionally NEVER seeds `filesystem` or `secure-store` by default so unbound / Web runs
/// honestly report those OS capabilities as unavailable unless a host or test registers them.
fn default_slots(env: StudioSystemEnv) -> ServiceSlots {
    ServiceSlots::builder()
        .set::<dyn ClipboardBackend>(Arc::new(MemoryClipboard::new()))
        .set::<dyn SystemEnvBackend>(Arc::new(MemorySystemEnv::with_initial(
            env.theme, env.locale,
        )))
        .set::<dyn LinkingBackend>(Arc::new(MemoryLinking::new()))
        .set::<dyn HapticsBackend>(Arc::new(MemoryHaptics::new()))
        .build()
}

/// Lean `NVE_IFACE_HOST = 5` (`SERVICE_WINDOW` / `SERVICE_CHANNEL`) provider and single-binary
/// [`ServiceSlots`] fallback for Aether Studio Workspace.
pub struct StudioHostServices {
    ffi: FfiHostServices,
    slots: ServiceSlots,
    typed_events: Arc<TypedEventBus>,
    fallback: Arc<dyn HostServiceProvider>,
    memory_fallback: Option<Arc<MemoryHostServices>>,
    initial_url_applied: AtomicBool,
}

impl Default for StudioHostServices {
    fn default() -> Self {
        Self::new()
    }
}

impl StudioHostServices {
    /// Creates a [`StudioHostServices`] whose [`ServiceSlots`] fallback reports the Studio
    /// defaults (dark theme + `en-US` locale): deterministic for headless runs, tests, and SSR.
    pub fn new() -> Self {
        Self::with_slots(default_slots(StudioSystemEnv::default()))
    }

    /// Creates a [`StudioHostServices`] whose fallback reports the OS appearance and locale
    /// ([`NativeSystemEnv`]), so a natively hosted workspace paints the OS polarity from its first
    /// frame before a host binds `NVE_IFACE_DIRECT_HOST = 6`.
    pub fn native() -> Self {
        let os = NativeSystemEnv::new();
        let defaults = StudioSystemEnv::default();
        Self::with_slots(default_slots(StudioSystemEnv {
            theme: os.get_theme().unwrap_or(defaults.theme),
            locale: os.get_locale().unwrap_or(defaults.locale),
        }))
    }

    /// Creates a [`StudioHostServices`] backed by an explicit [`ServiceSlots`] snapshot.
    pub fn with_slots(slots: ServiceSlots) -> Self {
        let mem = Arc::new(MemoryHostServices::new());
        let fallback: Arc<dyn HostServiceProvider> = mem.clone();
        Self {
            ffi: FfiHostServices::new(),
            slots,
            typed_events: Arc::new(TypedEventBus::new()),
            fallback,
            memory_fallback: Some(mem),
            initial_url_applied: AtomicBool::new(false),
        }
    }

    /// Creates a [`StudioHostServices`] using an explicit lean [`MemoryHostServices`] fallback
    /// for `SERVICE_WINDOW`/`SERVICE_CHANNEL` alongside default in-memory `ServiceSlots`.
    pub fn with_memory(memory: Arc<MemoryHostServices>) -> Self {
        let fallback: Arc<dyn HostServiceProvider> = memory.clone();
        Self {
            ffi: FfiHostServices::new(),
            slots: default_slots(StudioSystemEnv::default()),
            typed_events: Arc::new(TypedEventBus::new()),
            fallback,
            memory_fallback: Some(memory),
            initial_url_applied: AtomicBool::new(false),
        }
    }

    /// Creates a [`StudioHostServices`] using any custom lean [`HostServiceProvider`] fallback.
    pub fn with_fallback(fallback: Arc<dyn HostServiceProvider>) -> Self {
        Self {
            ffi: FfiHostServices::new(),
            slots: default_slots(StudioSystemEnv::default()),
            typed_events: Arc::new(TypedEventBus::new()),
            fallback,
            memory_fallback: None,
            initial_url_applied: AtomicBool::new(false),
        }
    }

    /// Marks whether the current Direct-FFI binding's launch `initial_url()` has been evaluated.
    pub(crate) fn set_initial_url_applied(&self, applied: bool) {
        self.initial_url_applied.store(applied, Ordering::Release);
    }

    /// Atomically swaps `initial_url_applied`, returning the previous flag.
    pub(crate) fn swap_initial_url_applied(&self, applied: bool) -> bool {
        self.initial_url_applied.swap(applied, Ordering::AcqRel)
    }

    /// Binds or unbinds lean `NVE_IFACE_HOST = 5` callbacks (`SERVICE_WINDOW` / `SERVICE_CHANNEL`).
    pub fn bind_host(&self, callbacks: Option<NveHostCallbacks>) {
        self.ffi.bind(callbacks);
    }

    /// Returns `true` when lean `NVE_IFACE_HOST = 5` native host callbacks are currently bound.
    pub fn is_ffi_bound(&self) -> bool {
        self.ffi.is_bound()
    }

    /// Returns the lock-free [`ServiceSlots`] snapshot used when Direct-FFI is unbound.
    pub fn slots(&self) -> &ServiceSlots {
        &self.slots
    }

    /// Returns the underlying lean [`MemoryHostServices`] fallback, if configured.
    pub fn memory_fallback(&self) -> Option<&Arc<MemoryHostServices>> {
        self.memory_fallback.as_ref()
    }

    /// Returns the typed event bus carrying [`SystemEnvEvent`] updates.
    pub fn system_env_events(&self) -> &TypedEventBus {
        &self.typed_events
    }

    /// Applies direct typed [`SystemEnvEvent`]s and publishes them onto [`Self::system_env_events`]
    /// with zero byte serialization.
    pub fn dispatch_system_env_events(&self, events: &[SystemEnvEvent]) -> HostEventSyncReport {
        let mut report = HostEventSyncReport {
            processed_events: events.len(),
            ..HostEventSyncReport::default()
        };
        for ev in events {
            match ev {
                SystemEnvEvent::ThemeChanged(theme) => {
                    report.updated_theme = Some(*theme);
                    SystemEnvBridge::publish_theme(&self.typed_events, *theme);
                }
                SystemEnvEvent::LocaleChanged(locale) => {
                    report.updated_locale = Some(locale.clone());
                    SystemEnvBridge::publish_locale(&self.typed_events, locale.clone());
                }
            }
        }
        report
    }

    /// Ingests a canonical lean `NveHostEventBatch` (`NVHB` v1) through `FfiHostServices`
    /// (`SERVICE_WINDOW` / `SERVICE_CHANNEL` responses & broadcasts).
    pub fn ingest_host_batch(&self, batch: &[u8]) -> Result<HostEventSyncReport, NveHostBatchError> {
        let stats = self.ffi.ingest_batch(batch)?;
        let _ = self.ffi.typed_events().drain_typed::<HostChannelEvent>();
        Ok(HostEventSyncReport {
            processed_events: stats.total(),
            non_cancelled_responses: stats.non_cancelled_responses(),
            ..HostEventSyncReport::default()
        })
    }

    /// Drains any queued typed [`SystemEnvEvent`]s from [`Self::system_env_events`].
    pub fn drain_system_env_events(&self) -> HostEventSyncReport {
        let events = self.typed_events.drain_typed::<SystemEnvEvent>();
        let mut report = HostEventSyncReport {
            processed_events: events.len(),
            ..HostEventSyncReport::default()
        };
        for ev in events {
            match ev.as_ref() {
                SystemEnvEvent::ThemeChanged(theme) => report.updated_theme = Some(*theme),
                SystemEnvEvent::LocaleChanged(locale) => {
                    report.updated_locale = Some(locale.clone())
                }
            }
        }
        report
    }
}

impl HostServiceProvider for StudioHostServices {
    fn invoke_raw_with_id(
        &self,
        service_id: u32,
        method_id: u32,
        request_id: u64,
        request: &[u8],
    ) -> Result<InvokeResult, ServiceError> {
        if self.ffi.is_bound() {
            self.ffi
                .invoke_raw_with_id(service_id, method_id, request_id, request)
        } else {
            self.fallback
                .invoke_raw_with_id(service_id, method_id, request_id, request)
        }
    }

    fn invoke_raw_with_id_for_owner(
        &self,
        owner_tag: u64,
        service_id: u32,
        method_id: u32,
        request_id: u64,
        request: &[u8],
    ) -> Result<InvokeResult, ServiceError> {
        if self.ffi.is_bound() {
            self.ffi.invoke_raw_with_id_for_owner(
                owner_tag,
                service_id,
                method_id,
                request_id,
                request,
            )
        } else {
            self.fallback.invoke_raw_with_id_for_owner(
                owner_tag,
                service_id,
                method_id,
                request_id,
                request,
            )
        }
    }

    fn channel_publish(
        &self,
        channel_id: u32,
        retain: bool,
        payload: &[u8],
    ) -> Result<(), ServiceError> {
        if self.ffi.is_bound() {
            self.ffi.channel_publish(channel_id, retain, payload)
        } else {
            self.fallback.channel_publish(channel_id, retain, payload)
        }
    }

    fn poll_host_events(&self) -> Vec<HostEvent> {
        if self.ffi.is_bound() {
            self.ffi.poll_host_events()
        } else {
            self.fallback.poll_host_events()
        }
    }

    fn typed_event_bus(&self) -> Option<&TypedEventBus> {
        if self.ffi.is_bound() {
            self.ffi.typed_event_bus()
        } else {
            Some(&self.typed_events)
        }
    }

    fn host_completion_sink(&self) -> Option<&nve_host_services::CompletionSink> {
        if self.ffi.is_bound() {
            self.ffi.host_completion_sink()
        } else {
            self.fallback.host_completion_sink()
        }
    }

    fn typed_service(
        &self,
        service_id: u32,
        method_id: u32,
        type_id: TypeId,
    ) -> Option<Arc<dyn Any + Send + Sync>> {
        if self.ffi.is_bound() {
            None
        } else {
            self.fallback.typed_service(service_id, method_id, type_id)
        }
    }

    fn take_async_response(&self, request_id: u64) -> Option<Result<Vec<u8>, ServiceError>> {
        if self.ffi.is_bound() {
            self.ffi.take_async_response(request_id)
        } else {
            self.fallback.take_async_response(request_id)
        }
    }

    fn cancel_pending(&self) -> usize {
        if self.ffi.is_bound() {
            self.ffi.cancel_pending()
        } else {
            self.fallback.cancel_pending()
        }
    }

    fn discard_pending(&self) -> usize {
        if self.ffi.is_bound() {
            self.ffi.discard_pending()
        } else {
            self.fallback.discard_pending()
        }
    }

    fn discard_pending_for_owner(&self, owner_tag: u64) -> usize {
        if self.ffi.is_bound() {
            self.ffi.discard_pending_for_owner(owner_tag)
        } else {
            self.fallback.discard_pending_for_owner(owner_tag)
        }
    }
}
