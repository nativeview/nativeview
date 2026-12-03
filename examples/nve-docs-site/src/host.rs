//! One docs host session, shared by every host path (static SSR, browser hydration, native
//! module): zero-serialization [`ServiceSlots`] + [`TypedEventBus`] wiring
//! `WebClipboard`/`WebSystemEnv` on `wasm32`, pure-spec `DirectClipboardClient` + `MemoryClipboard`
//! / `MemorySystemEnv` (synced via `NVE_IFACE_DIRECT_HOST = 6`) on native app modules, and
//! `MemoryClipboard`/`MemorySystemEnv` strictly for SSR/headless/tests.

use std::sync::{Arc, Mutex};

#[cfg(not(target_arch = "wasm32"))]
use nve_abi::{LocalAsyncTable, NveDirectHostEnv, NveModStatus};
use nve_abi::SurfaceId;
#[cfg(not(target_arch = "wasm32"))]
use nve_clipboard::spec::ClipboardBackend as DirectClipboardOps;
#[cfg(not(target_arch = "wasm32"))]
use nve_clipboard::DirectClipboardClient;
use nve_clipboard::{ClipboardBackend, MemoryClipboard};
use nve_dioxus::DioxusSurface;
use nve_docs::{
    DocsAppState, DocsHostServices, DocsRoute, DocsStateHandle, DocsViewport, SearchIndexSource,
    ThemeModeCell, create_docs_surface_with_state, docs_theme_config, system_appearance,
};
#[cfg(not(target_arch = "wasm32"))]
use nve_host_services::ServiceError;
use nve_host_services::ServiceSlots;
#[cfg(target_arch = "wasm32")]
use nve_host_services::TypedEventBus;
use nve_mdx::{CompiledSite, SearchIndex, SearchIndexError};
#[cfg(target_arch = "wasm32")]
use nve_system_env::SystemEnvEvent;
use nve_system_env::{
    LocaleSnapshot, MemorySystemEnv, SystemEnvBackend, SystemEnvBridge, ThemeSnapshot,
};
use nve_ui::{Theme, ThemeMode};

use crate::landing::nve_site_custom_pages;
use crate::playgrounds::nve_docs_playground_registry;
use crate::site::nve_docs_site_config_with_theme;

/// `localStorage` key of the persisted user [`ThemeMode`] (read before first paint by
/// [`crate::ssr::THEME_MODE_BOOT_SCRIPT`]).
pub const THEME_MODE_STORAGE_KEY: &str = "nve-docs-theme-mode";

#[cfg(not(target_arch = "wasm32"))]
struct BoundDirectEnv {
    env: Option<NveDirectHostEnv>,
    local_async: Option<Arc<LocalAsyncTable>>,
}

// SAFETY: `NveDirectHostEnv` is synchronized by the host for the lifetime of the binding
// (`bind_direct_host(Some(env))` until `bind_direct_host(None)`), and every access occurs while
// holding `DirectOrMemoryClipboard::bound`.
#[cfg(not(target_arch = "wasm32"))]
unsafe impl Send for BoundDirectEnv {}

/// Pure-spec [`ClipboardBackend`] that forwards through `DirectClipboardClient` while a native
/// host is bound via `NVE_IFACE_DIRECT_HOST = 6` and falls back to [`MemoryClipboard`] when
/// headless or unbound.
#[cfg(not(target_arch = "wasm32"))]
struct DirectOrMemoryClipboard {
    bound: Mutex<BoundDirectEnv>,
    fallback: MemoryClipboard,
}

#[cfg(not(target_arch = "wasm32"))]
impl DirectOrMemoryClipboard {
    fn new() -> Self {
        Self {
            bound: Mutex::new(BoundDirectEnv {
                env: None,
                local_async: None,
            }),
            fallback: MemoryClipboard::new(),
        }
    }

    fn bind(&self, env: Option<NveDirectHostEnv>, local_async: Option<Arc<LocalAsyncTable>>) {
        let mut guard = self.bound.lock().unwrap_or_else(|e| e.into_inner());
        guard.env = env;
        guard.local_async = env.and(local_async);
    }

    fn with_direct<T>(
        &self,
        f: impl FnOnce(&DirectClipboardClient) -> Result<T, NveModStatus>,
    ) -> Option<Result<T, ServiceError>> {
        let guard = self.bound.lock().unwrap_or_else(|e| e.into_inner());
        let env = guard.env?;
        let local_async = Arc::clone(guard.local_async.as_ref()?);
        // SAFETY: `env` was supplied by the host in `bind_direct_host(Some(env))` and remains
        // live while `guard` prevents `bind_direct_host(None)` from clearing it concurrently.
        let client = unsafe { DirectClipboardClient::from_env(env, local_async) }?;
        Some(f(&client).map_err(ServiceError::from))
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl ClipboardBackend for DirectOrMemoryClipboard {
    fn read_text(&self) -> Result<Option<String>, ServiceError> {
        self.with_direct(|c| c.read_text())
            .unwrap_or_else(|| self.fallback.read_text())
    }

    fn write_text(&self, text: &str) -> Result<(), ServiceError> {
        self.with_direct(|c| c.write_text(text))
            .unwrap_or_else(|| self.fallback.write_text(text))
    }

    fn has_text(&self) -> Result<bool, ServiceError> {
        self.with_direct(|c| c.has_text())
            .unwrap_or_else(|| self.fallback.has_text())
    }

    fn clear(&self) -> Result<(), ServiceError> {
        self.with_direct(|c| c.clear())
            .unwrap_or_else(|| self.fallback.clear())
    }
}

#[cfg(target_arch = "wasm32")]
type ThemeChangeSlot = Arc<Mutex<Option<Arc<dyn Fn() + Send + Sync>>>>;

enum ThemeBackend {
    Memory(Arc<MemorySystemEnv>),
    #[cfg(target_arch = "wasm32")]
    Web(Arc<nve_system_env_web::WebSystemEnv>),
}

/// A docs host: publish appearance changes with [`Self::publish_theme`], read the user's mode
/// with [`Self::theme_mode`], inspect or drive live mounted docs state via [`Self::state_handle`],
/// and mount (or remount) surfaces with [`Self::mount`]. Remounts keep the user's mode because
/// every surface shares the host's [`ThemeModeCell`].
pub struct DocsHost {
    theme_backend: ThemeBackend,
    #[cfg(not(target_arch = "wasm32"))]
    direct_clipboard: Option<Arc<DirectOrMemoryClipboard>>,
    services: DocsHostServices,
    theme_mode: ThemeModeCell,
    state_handle: DocsStateHandle,
    cached_search_index: Mutex<Option<Arc<SearchIndex>>>,
    default_dark: bool,
    #[cfg(target_arch = "wasm32")]
    _theme_watcher: Option<nve_system_env_web::WebThemeWatcher>,
    #[cfg(target_arch = "wasm32")]
    on_theme_change: ThemeChangeSlot,
}

impl DocsHost {
    /// A deterministic in-memory host reporting `theme` (for SSR, static builds, and headless tests).
    pub fn new(theme: ThemeSnapshot, mode: ThemeMode, default_dark: bool) -> Self {
        let system_env = Arc::new(MemorySystemEnv::with_initial(theme, LocaleSnapshot::default()));
        let slots = ServiceSlots::builder()
            .set::<dyn ClipboardBackend>(Arc::new(MemoryClipboard::new()))
            .set::<dyn SystemEnvBackend>(Arc::clone(&system_env) as _)
            .build();
        let services = DocsHostServices::from_slots(slots);
        Self {
            theme_backend: ThemeBackend::Memory(system_env),
            #[cfg(not(target_arch = "wasm32"))]
            direct_clipboard: None,
            services,
            theme_mode: ThemeModeCell::new(mode),
            state_handle: DocsStateHandle::new(),
            cached_search_index: Mutex::new(None),
            default_dark,
            #[cfg(target_arch = "wasm32")]
            _theme_watcher: None,
            #[cfg(target_arch = "wasm32")]
            on_theme_change: Arc::new(Mutex::new(None)),
        }
    }

    /// A host without an OS appearance (SSR, static builds, tests): `default_dark` decides.
    pub fn headless(default_dark: bool) -> Self {
        Self::new(
            ThemeSnapshot {
                color_scheme: None,
                ..ThemeSnapshot::default()
            },
            ThemeMode::System,
            default_dark,
        )
    }

    /// A pure-spec native app-module host backed by `ServiceSlots` + `DirectClipboardClient`
    /// (falling back to `MemoryClipboard` when unbound) and `MemorySystemEnv` synced live via
    /// `NVE_IFACE_DIRECT_HOST = 6` (or [`Self::web`] on `wasm32`).
    pub fn native() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let system_env = Arc::new(MemorySystemEnv::with_initial(
                ThemeSnapshot {
                    color_scheme: None,
                    ..ThemeSnapshot::default()
                },
                LocaleSnapshot::default(),
            ));
            let clipboard = Arc::new(DirectOrMemoryClipboard::new());
            let slots = ServiceSlots::builder()
                .set::<dyn ClipboardBackend>(Arc::clone(&clipboard) as _)
                .set::<dyn SystemEnvBackend>(Arc::clone(&system_env) as _)
                .build();
            let services = DocsHostServices::from_slots(slots);
            Self {
                theme_backend: ThemeBackend::Memory(system_env),
                direct_clipboard: Some(clipboard),
                services,
                theme_mode: ThemeModeCell::new(ThemeMode::System),
                state_handle: DocsStateHandle::new(),
                cached_search_index: Mutex::new(None),
                default_dark: true,
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            Self::web(ThemeMode::System, true)
        }
    }

    /// Binds or unbinds the Direct-FFI host environment used to forward clipboard operations when
    /// running inside a native host shell.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn bind_direct_host(
        &self,
        env: Option<NveDirectHostEnv>,
        local_async: Option<Arc<LocalAsyncTable>>,
    ) {
        if let Some(clip) = &self.direct_clipboard {
            clip.bind(env, local_async);
        }
    }

    /// A browser `wasm32` host backed by `ServiceSlots`, `WebClipboard`, `WebSystemEnv`,
    /// and a live [`nve_system_env_web::WebThemeWatcher`] forwarding `matchMedia` theme/contrast
    /// updates directly onto the `TypedEventBus` with zero byte serialization.
    #[cfg(target_arch = "wasm32")]
    pub fn web(mode: ThemeMode, default_dark: bool) -> Self {
        let web_env = Arc::new(nve_system_env_web::WebSystemEnv::new());
        let typed_events = Arc::new(TypedEventBus::new());
        let slots = ServiceSlots::builder()
            .set::<dyn ClipboardBackend>(Arc::new(nve_clipboard_web::WebClipboard::new()))
            .set::<dyn SystemEnvBackend>(Arc::clone(&web_env) as _)
            .build();
        let services = DocsHostServices::from_parts(slots, Arc::clone(&typed_events));

        let on_theme_change: ThemeChangeSlot = Arc::new(Mutex::new(None));
        let events_weak = Arc::downgrade(&typed_events);
        let notify_slot = Arc::clone(&on_theme_change);
        let watcher = nve_system_env_web::WebThemeWatcher::install_observer(
            Arc::clone(&web_env),
            Arc::new(move |ev| {
                if let SystemEnvEvent::ThemeChanged(snapshot) = ev {
                    if let Some(bus) = events_weak.upgrade() {
                        SystemEnvBridge::publish_theme(&bus, snapshot);
                    }
                    let cb = notify_slot
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .clone();
                    if let Some(cb) = cb {
                        cb();
                    }
                }
            }),
        );
        Self {
            theme_backend: ThemeBackend::Web(web_env),
            services,
            theme_mode: ThemeModeCell::new(mode),
            state_handle: DocsStateHandle::new(),
            cached_search_index: Mutex::new(None),
            default_dark,
            _theme_watcher: Some(watcher),
            on_theme_change,
        }
    }

    /// Registers a repaint callback invoked whenever `WebThemeWatcher` publishes a live OS theme
    /// or contrast change on `wasm32`.
    #[cfg(target_arch = "wasm32")]
    pub fn set_on_theme_change(&self, cb: impl Fn() + Send + Sync + 'static) {
        *self
            .on_theme_change
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(cb));
    }

    /// Publishes a host appearance change to every mounted surface (no rebuild).
    pub fn publish_theme(&self, theme: ThemeSnapshot) {
        match &self.theme_backend {
            ThemeBackend::Memory(env) => env.set_theme(theme),
            #[cfg(target_arch = "wasm32")]
            ThemeBackend::Web(env) => env.set_theme(theme),
        }
        SystemEnvBridge::publish_theme(self.services.typed_events(), theme);
    }

    /// The user's color-scheme preference, as last set on a mounted surface.
    pub fn theme_mode(&self) -> ThemeMode {
        self.theme_mode.get()
    }

    /// Sets the user's preference before mounting (e.g. restored from storage).
    pub fn restore_theme_mode(&self, mode: ThemeMode) {
        self.theme_mode.set(mode);
    }

    /// The theme mounted surfaces resolve: user mode over the host appearance.
    pub fn theme(&self) -> Theme {
        docs_theme_config(self.theme_mode())
            .resolve(system_appearance(&self.services, self.default_dark))
    }

    pub fn services(&self) -> &DocsHostServices {
        &self.services
    }

    /// Thread-safe handle bound to the currently mounted [`nve_docs::DocsState`].
    pub fn state_handle(&self) -> &DocsStateHandle {
        &self.state_handle
    }

    /// Decodes a binary `search.nve-idx` payload, caches the resulting `Arc<SearchIndex>` across
    /// future [`Self::mount`] / `popstate` rebuilds, and installs it into the live docs state.
    pub fn install_search_index_bytes(&self, bytes: &[u8]) -> Result<usize, SearchIndexError> {
        let index = Arc::new(SearchIndex::decode(bytes)?);
        let doc_count = index.docs.len();
        *self
            .cached_search_index
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(&index));
        let _ = self
            .state_handle
            .replace_search_index(index, SearchIndexSource::BinaryFetched);
        Ok(doc_count)
    }

    /// Mounts the official docs app for `site` at `route` on this host, preserving any cached
    /// binary-fetched [`SearchIndex`].
    pub fn mount(
        &self,
        surface_id: SurfaceId,
        site: Arc<CompiledSite>,
        route: &str,
        base_path: &str,
        viewport: DocsViewport,
    ) -> DioxusSurface {
        let mut initial_state = DocsAppState::new_with_pages(
            nve_docs_site_config_with_theme(base_path, self.default_dark)
                .with_theme_mode(self.theme_mode.clone())
                .with_state_handle(self.state_handle.clone()),
            site,
            nve_docs_playground_registry(),
            nve_site_custom_pages(),
            self.services.clone(),
            DocsRoute::new(route),
            viewport,
        );
        if let Some(cached) = self
            .cached_search_index
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            initial_state = initial_state.with_search_index(cached, SearchIndexSource::BinaryFetched);
        }
        create_docs_surface_with_state(surface_id, initial_state)
    }
}
