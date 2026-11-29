//! Native platform capability integration (`DirectClipboardClient` + `DirectSystemEnvClient` +
//! `ServiceSlots` + lean `NVE_IFACE_HOST = 5`) for **Aether Studio Workspace**.
//!
//! Wires clipboard (Markdown export + deep-link route URLs) and system environment (theme + locale
//! sync) across both:
//! - Bound `NVE_IFACE_DIRECT_HOST = 6` Direct-FFI ops (`NveDirectHostEnv` + `LocalAsyncTable`), and
//! - Zero-serialization single-binary [`ServiceSlots`] fallback for headless/WASM/standalone runs.

use std::any::{Any, TypeId};
use std::sync::{Arc, Mutex};

use nve_abi::{
    HostServiceId, LocalAsyncTable, NveDirectHostEnv, NveHostBatchError, NveHostCallbacks,
};
use nve_clipboard::generated::ClipboardBackend as DirectClipboardOps;
use nve_clipboard::{ClipboardBackend, DirectClipboardClient, MemoryClipboard};
use nve_desktop_menu::generated::DesktopMenuBackend as DirectDesktopMenuOps;
use nve_desktop_menu::{
    ContextMenuRequest, DesktopMenuBackend, DesktopMenuCapabilities, DesktopMenuEvent,
    DirectDesktopMenuClient, MenuItemPatch, MenuItemSpec, NVE_MOD_DESKTOP_MENU_SERVICE_ID,
};
use nve_host_services::{
    FfiHostServices, HostChannelEvent, HostEvent, HostPushEvent, HostServiceProvider, InvokeResult,
    MemoryHostServices, ServiceError, ServiceSlots, TypedEventBus,
};
use nve_system_env::generated::SystemEnvBackend as DirectSystemEnvOps;
use nve_system_env::{
    decode_system_env_locale_changed, decode_system_env_theme_changed, ColorScheme,
    DirectSystemEnvClient, LocaleSnapshot, MemorySystemEnv, NativeSystemEnv, SystemEnvBackend,
    SystemEnvBridge, SystemEnvEvent, ThemeSnapshot, EVENT_LOCALE_CHANGED, EVENT_THEME_CHANGED,
    NVE_MOD_SYSTEM_ENV_SERVICE_ID,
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

/// Summary returned when applying or draining typed [`SystemEnvEvent`] & [`DesktopMenuEvent`] updates.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HostEventSyncReport {
    pub processed_events: usize,
    pub non_cancelled_responses: usize,
    pub updated_theme: Option<ThemeSnapshot>,
    pub updated_locale: Option<LocaleSnapshot>,
    pub desktop_menu_event: Option<DesktopMenuEvent>,
}

impl HostEventSyncReport {
    pub const fn env_changed(&self) -> bool {
        self.updated_theme.is_some() || self.updated_locale.is_some()
    }
}

/// Dual-mode host service facade for Aether Studio Workspace.
///
/// Routes OS capabilities (`clipboard`, `system-env`) through bound `NVE_IFACE_DIRECT_HOST = 6`
/// (`DirectClipboardClient` / `DirectSystemEnvClient`) when hosted, falling back seamlessly to
/// single-binary lock-free [`ServiceSlots`] in headless/standalone runs, while keeping lean
/// `NVE_IFACE_HOST = 5` (`FfiHostServices`) strictly for `SERVICE_WINDOW` / `SERVICE_CHANNEL`.
pub struct StudioHostServices {
    ffi: FfiHostServices,
    direct_env: Mutex<Option<NveDirectHostEnv>>,
    local_async: Arc<LocalAsyncTable>,
    slots: ServiceSlots,
    typed_events: Arc<TypedEventBus>,
    fallback: Arc<dyn HostServiceProvider>,
    memory_fallback: Option<Arc<MemoryHostServices>>,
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
        Self::seeded(StudioSystemEnv::default())
    }

    /// Creates a [`StudioHostServices`] whose fallback reports the OS appearance and locale
    /// ([`NativeSystemEnv`]), so a natively hosted workspace paints the OS polarity from its first
    /// frame before a host binds `NVE_IFACE_DIRECT_HOST = 6`.
    pub fn native() -> Self {
        let os = NativeSystemEnv::new();
        let defaults = StudioSystemEnv::default();
        Self::seeded(StudioSystemEnv {
            theme: os.get_theme().unwrap_or(defaults.theme),
            locale: os.get_locale().unwrap_or(defaults.locale),
        })
    }

    fn seeded(env: StudioSystemEnv) -> Self {
        let slots = ServiceSlots::builder()
            .set::<dyn ClipboardBackend>(Arc::new(MemoryClipboard::new()))
            .set::<dyn SystemEnvBackend>(Arc::new(MemorySystemEnv::with_initial(
                env.theme, env.locale,
            )))
            .build();
        Self::with_slots(slots)
    }

    /// Creates a [`StudioHostServices`] backed by an explicit [`ServiceSlots`] snapshot.
    pub fn with_slots(slots: ServiceSlots) -> Self {
        let mem = Arc::new(MemoryHostServices::new());
        let fallback: Arc<dyn HostServiceProvider> = mem.clone();
        Self {
            ffi: FfiHostServices::new(),
            direct_env: Mutex::new(None),
            local_async: Arc::new(LocalAsyncTable::new()),
            slots,
            typed_events: Arc::new(TypedEventBus::new()),
            fallback,
            memory_fallback: Some(mem),
        }
    }

    /// Creates a [`StudioHostServices`] using an explicit lean [`MemoryHostServices`] fallback
    /// for `SERVICE_WINDOW`/`SERVICE_CHANNEL` alongside default in-memory `ServiceSlots`.
    pub fn with_memory(memory: Arc<MemoryHostServices>) -> Self {
        let env = StudioSystemEnv::default();
        let slots = ServiceSlots::builder()
            .set::<dyn ClipboardBackend>(Arc::new(MemoryClipboard::new()))
            .set::<dyn SystemEnvBackend>(Arc::new(MemorySystemEnv::with_initial(
                env.theme, env.locale,
            )))
            .build();
        let fallback: Arc<dyn HostServiceProvider> = memory.clone();
        Self {
            ffi: FfiHostServices::new(),
            direct_env: Mutex::new(None),
            local_async: Arc::new(LocalAsyncTable::new()),
            slots,
            typed_events: Arc::new(TypedEventBus::new()),
            fallback,
            memory_fallback: Some(memory),
        }
    }

    /// Creates a [`StudioHostServices`] using any custom lean [`HostServiceProvider`] fallback.
    pub fn with_fallback(fallback: Arc<dyn HostServiceProvider>) -> Self {
        let env = StudioSystemEnv::default();
        let slots = ServiceSlots::builder()
            .set::<dyn ClipboardBackend>(Arc::new(MemoryClipboard::new()))
            .set::<dyn SystemEnvBackend>(Arc::new(MemorySystemEnv::with_initial(
                env.theme, env.locale,
            )))
            .build();
        Self {
            ffi: FfiHostServices::new(),
            direct_env: Mutex::new(None),
            local_async: Arc::new(LocalAsyncTable::new()),
            slots,
            typed_events: Arc::new(TypedEventBus::new()),
            fallback,
            memory_fallback: None,
        }
    }

    /// Binds or unbinds lean `NVE_IFACE_HOST = 5` callbacks (`SERVICE_WINDOW` / `SERVICE_CHANNEL`).
    pub fn bind_host(&self, callbacks: Option<NveHostCallbacks>) {
        self.ffi.bind(callbacks);
    }

    /// Returns `true` when lean `NVE_IFACE_HOST = 5` native host callbacks are currently bound.
    pub fn is_ffi_bound(&self) -> bool {
        self.ffi.is_bound()
    }

    /// Binds or unbinds `NVE_IFACE_DIRECT_HOST = 6` (`NveDirectHostEnv`), clearing any in-flight
    /// local async callbacks when unbinding.
    pub fn bind_direct_host(&self, env: Option<NveDirectHostEnv>) {
        if env.is_none() {
            self.local_async.clear();
        }
        *self.direct_env.lock().unwrap_or_else(|e| e.into_inner()) = env;
    }

    /// Returns `true` when `NVE_IFACE_DIRECT_HOST = 6` is currently bound.
    pub fn is_direct_bound(&self) -> bool {
        self.direct_env
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    /// Returns a copy of the currently bound [`NveDirectHostEnv`], if any.
    pub fn direct_env(&self) -> Option<NveDirectHostEnv> {
        *self.direct_env.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Returns the local async completion table backing Direct-FFI async calls.
    pub fn local_async(&self) -> &Arc<LocalAsyncTable> {
        &self.local_async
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

    /// Writes `text` via [`DirectClipboardClient`] (when direct-bound) or [`ServiceSlots`].
    pub fn copy_text(&self, text: &str) -> Result<(), ServiceError> {
        if let Some(env) = self.direct_env() {
            // SAFETY: `env` stays live until the host calls `bind_direct_host(None)`.
            let client =
                unsafe { DirectClipboardClient::from_env(env, Arc::clone(&self.local_async)) };
            if let Some(client) = client {
                return client.write_text(text).map_err(ServiceError::from);
            }
        }
        self.slots
            .get::<dyn ClipboardBackend>()
            .ok_or(ServiceError::Unsupported)?
            .write_text(text)
    }

    /// Reads text back via [`DirectClipboardClient`] (when direct-bound) or [`ServiceSlots`].
    pub fn read_clipboard_text(&self) -> Result<Option<String>, ServiceError> {
        if let Some(env) = self.direct_env() {
            // SAFETY: `env` stays live until the host calls `bind_direct_host(None)`.
            let client =
                unsafe { DirectClipboardClient::from_env(env, Arc::clone(&self.local_async)) };
            if let Some(client) = client {
                return client.read_text().map_err(ServiceError::from);
            }
        }
        self.slots
            .get::<dyn ClipboardBackend>()
            .ok_or(ServiceError::Unsupported)?
            .read_text()
    }

    /// Queries the live system theme and locale via [`DirectSystemEnvClient`] or [`ServiceSlots`].
    pub fn fetch_system_env(&self) -> Result<StudioSystemEnv, ServiceError> {
        if let Some(env) = self.direct_env() {
            // SAFETY: `env` stays live until the host calls `bind_direct_host(None)`.
            let client =
                unsafe { DirectSystemEnvClient::from_env(env, Arc::clone(&self.local_async)) };
            if let Some(client) = client {
                let theme = ThemeSnapshot::from(client.get_theme().map_err(ServiceError::from)?);
                let locale = client.get_locale().map_err(ServiceError::from)?;
                return Ok(StudioSystemEnv { theme, locale });
            }
        }
        let backend = self
            .slots
            .get::<dyn SystemEnvBackend>()
            .ok_or(ServiceError::Unsupported)?;
        let theme = backend.get_theme()?;
        let locale = backend.get_locale()?;
        Ok(StudioSystemEnv { theme, locale })
    }

    /// Queries native desktop menu / tray capabilities via Direct-FFI or [`ServiceSlots`].
    /// Returns all-`false` on Web, mobile, or unbound hosts so `nve-ui` renders fallback menus.
    pub fn desktop_menu_capabilities(&self) -> DesktopMenuCapabilities {
        if let Some(env) = self.direct_env() {
            // SAFETY: `env` stays live until the host calls `bind_direct_host(None)`.
            let client =
                unsafe { DirectDesktopMenuClient::from_env(env, Arc::clone(&self.local_async)) };
            if let Some(client) = client
                && let Ok(caps) = client.capabilities()
            {
                return caps;
            }
        }
        self.slots
            .get::<dyn DesktopMenuBackend>()
            .and_then(|b| b.capabilities().ok())
            .unwrap_or_default()
    }

    /// Installs the Studio menu bar on the active host (`set_app_menu` on macOS, `set_window_menu`
    /// on Windows/Linux), returning `false` cleanly on Web/mobile hosts with no native menu bar.
    pub fn install_desktop_menu(&self, window_id: u64, items: Vec<MenuItemSpec>) -> bool {
        let caps = self.desktop_menu_capabilities();
        if !caps.has_app_menu_bar && !caps.has_window_menu_bar {
            return false;
        }
        if let Some(env) = self.direct_env() {
            // SAFETY: `env` stays live until the host calls `bind_direct_host(None)`.
            let client =
                unsafe { DirectDesktopMenuClient::from_env(env, Arc::clone(&self.local_async)) };
            if let Some(client) = client {
                let res = if caps.has_app_menu_bar {
                    client.set_app_menu(items)
                } else {
                    client.set_window_menu(window_id, items)
                };
                return res.is_ok();
            }
        }
        if let Some(backend) = self.slots.get::<dyn DesktopMenuBackend>() {
            let res = if caps.has_app_menu_bar {
                backend.set_app_menu(items)
            } else {
                backend.set_window_menu(window_id, items)
            };
            return res.is_ok();
        }
        false
    }

    /// Applies an O(1) incremental [`MenuItemPatch`] to the installed native desktop menu.
    pub fn update_desktop_menu_item(&self, patch: MenuItemPatch) -> bool {
        if let Some(env) = self.direct_env() {
            // SAFETY: `env` stays live until the host calls `bind_direct_host(None)`.
            let client =
                unsafe { DirectDesktopMenuClient::from_env(env, Arc::clone(&self.local_async)) };
            if let Some(client) = client {
                return client.update_item(patch).is_ok();
            }
        }
        self.slots
            .get::<dyn DesktopMenuBackend>()
            .is_some_and(|b| b.update_item(patch).is_ok())
    }

    /// Opens a native OS context menu if `capabilities().has_native_context_menu` is `true`,
    /// returning `false` on Web/mobile so callers fall back to `nve-ui::DropdownMenu`.
    pub fn show_desktop_context_menu(&self, req: ContextMenuRequest) -> bool {
        if !self.desktop_menu_capabilities().has_native_context_menu {
            return false;
        }
        if let Some(env) = self.direct_env() {
            // SAFETY: `env` stays live until the host calls `bind_direct_host(None)`.
            let client =
                unsafe { DirectDesktopMenuClient::from_env(env, Arc::clone(&self.local_async)) };
            if let Some(client) = client {
                return client.show_context_menu(req).is_ok();
            }
        }
        self.slots
            .get::<dyn DesktopMenuBackend>()
            .is_some_and(|b| b.show_context_menu(req).is_ok())
    }

    /// Completes an in-flight Direct-FFI async callback registered in [`Self::local_async`].
    pub fn dispatch_direct_completion(&self, local_req_id: u64, status: i32, payload: &[u8]) -> bool {
        self.local_async.complete(local_req_id, status, payload)
    }

    /// Dispatches one Direct-FFI push event (`NVE_IFACE_DIRECT_HOST = 6`), decoding
    /// `NVE_MOD_SYSTEM_ENV_SERVICE_ID` theme/locale updates and publishing retained snapshots.
    pub fn dispatch_direct_event(
        &self,
        service_id: HostServiceId,
        event_id: u32,
        _flags: u32,
        payload: &[u8],
    ) -> HostEventSyncReport {
        let mut report = HostEventSyncReport::default();
        if service_id == NVE_MOD_DESKTOP_MENU_SERVICE_ID {
            if let Some(ev) = DesktopMenuEvent::read_direct(event_id, payload) {
                report.processed_events = 1;
                report.desktop_menu_event = Some(ev);
            }
            return report;
        }
        if service_id != NVE_MOD_SYSTEM_ENV_SERVICE_ID {
            let ev = HostPushEvent {
                service_id: service_id.0,
                event_id,
                payload: payload.to_vec(),
            };
            if let Some(bus) = self.typed_event_bus() {
                let _ = bus.publish(ev);
            } else {
                let _ = self.typed_events.publish(ev);
            }
            report.processed_events = 1;
            return report;
        }
        match event_id {
            EVENT_THEME_CHANGED => {
                if let Ok(ev) = decode_system_env_theme_changed(payload) {
                    let theme = ThemeSnapshot::from(ev.snapshot);
                    report.processed_events = 1;
                    report.updated_theme = Some(theme);
                    let _ = self
                        .typed_events
                        .publish_retained_notify(SystemEnvEvent::ThemeChanged(theme));
                }
            }
            EVENT_LOCALE_CHANGED => {
                if let Ok(ev) = decode_system_env_locale_changed(payload) {
                    report.processed_events = 1;
                    report.updated_locale = Some(ev.locale.clone());
                    let _ = self
                        .typed_events
                        .publish_retained_notify(SystemEnvEvent::LocaleChanged(ev.locale));
                }
            }
            _ => {}
        }
        report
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
