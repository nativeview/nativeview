//! One docs host session, shared by every host path (static SSR, browser hydration, native
//! module): real `HostServiceRegistry` (`NVE_IFACE_HOST = 5`) wiring `WebClipboard`/`WebSystemEnv`
//! on `wasm32`, `NativeClipboard`/`NativeSystemEnv` on native desktop/mobile, and
//! `MemoryClipboard`/`MemorySystemEnv` strictly for SSR/headless/tests.

#[cfg(not(target_arch = "wasm32"))]
use std::any::{Any, TypeId};
use std::sync::Arc;
#[cfg(any(not(target_arch = "wasm32"), target_arch = "wasm32"))]
use std::sync::Mutex;

use nve_abi::SurfaceId;
use nve_clipboard::MemoryClipboard;
#[cfg(not(target_arch = "wasm32"))]
use nve_clipboard::NativeClipboard;
use nve_dioxus::DioxusSurface;
use nve_docs::{
    DocsAppState, DocsRoute, DocsStateHandle, DocsViewport, SearchIndexSource, ThemeModeCell,
    create_docs_surface_with_state, docs_theme_config, system_appearance,
};
#[cfg(target_arch = "wasm32")]
use nve_host_services::{HostEvent, HostServiceProvider};
use nve_host_services::HostServiceRegistry;
#[cfg(not(target_arch = "wasm32"))]
use nve_host_services::{
    CompletionSink, HandlerReply, HostServiceHandler, ServiceError, pack_typed,
};
use nve_mdx::{CompiledSite, SearchIndex, SearchIndexError};
#[cfg(not(target_arch = "wasm32"))]
use nve_system_env::{NativeSystemEnv, SERVICE_SYSTEM_ENV, dispatch_host_service};
use nve_system_env::{LocaleSnapshot, MemorySystemEnv, SystemEnvBridge, ThemeSnapshot};
#[cfg(not(target_arch = "wasm32"))]
use nve_system_env::SystemEnvBackend;
#[cfg(target_arch = "wasm32")]
use nve_system_env::{EVENT_THEME_CHANGED, SERVICE_SYSTEM_ENV};
use nve_ui::{Theme, ThemeMode};

use crate::landing::nve_site_custom_pages;
use crate::playgrounds::nve_docs_playground_registry;
use crate::site::nve_docs_site_config_with_theme;

/// `localStorage` key of the persisted user [`ThemeMode`] (read before first paint by
/// [`crate::ssr::THEME_MODE_BOOT_SCRIPT`]).
pub const THEME_MODE_STORAGE_KEY: &str = "nve-docs-theme-mode";

#[cfg(not(target_arch = "wasm32"))]
struct NativeDocsSystemEnv {
    inner: NativeSystemEnv,
    pushed_theme: Mutex<Option<ThemeSnapshot>>,
}

#[cfg(not(target_arch = "wasm32"))]
impl NativeDocsSystemEnv {
    fn new() -> Self {
        Self {
            inner: NativeSystemEnv::new(),
            pushed_theme: Mutex::new(None),
        }
    }

    fn set_pushed_theme(&self, theme: ThemeSnapshot) {
        *self.pushed_theme.lock().unwrap_or_else(|e| e.into_inner()) = Some(theme);
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl SystemEnvBackend for NativeDocsSystemEnv {
    fn get_theme(&self) -> Result<ThemeSnapshot, ServiceError> {
        if let Some(pushed) = *self.pushed_theme.lock().unwrap_or_else(|e| e.into_inner()) {
            return Ok(pushed);
        }
        self.inner.get_theme()
    }

    fn get_locale(&self) -> Result<LocaleSnapshot, ServiceError> {
        self.inner.get_locale()
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl HostServiceHandler for NativeDocsSystemEnv {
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

#[cfg(target_arch = "wasm32")]
type ThemeChangeSlot = Arc<Mutex<Option<Arc<dyn Fn() + Send + Sync>>>>;

enum ThemeBackend {
    Memory(Arc<MemorySystemEnv>),
    #[cfg(not(target_arch = "wasm32"))]
    Native(Arc<NativeDocsSystemEnv>),
    #[cfg(target_arch = "wasm32")]
    Web(Arc<nve_system_env_web::WebSystemEnv>),
}

/// A docs host: publish appearance changes with [`Self::publish_theme`], read the user's mode
/// with [`Self::theme_mode`], inspect or drive live mounted docs state via [`Self::state_handle`],
/// and mount (or remount) surfaces with [`Self::mount`]. Remounts keep the user's mode because
/// every surface shares the host's [`ThemeModeCell`].
pub struct DocsHost {
    theme_backend: ThemeBackend,
    services: Arc<HostServiceRegistry>,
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
        let services = Arc::new(HostServiceRegistry::new());
        services.register(MemoryClipboard::new());
        services.register_arc(system_env.clone());
        Self {
            theme_backend: ThemeBackend::Memory(system_env),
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

    /// A native desktop/mobile host backed by `HostServiceRegistry` + `NativeClipboard` +
    /// `NativeSystemEnv` (or [`Self::web`] on `wasm32`); later OS changes pushed by the host
    /// arrive via [`Self::publish_theme`].
    pub fn native() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let system_env = Arc::new(NativeDocsSystemEnv::new());
            let services = Arc::new(HostServiceRegistry::new());
            services.register(NativeClipboard::new());
            services.register_arc(system_env.clone());
            Self {
                theme_backend: ThemeBackend::Native(system_env),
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

    /// A browser `wasm32` host backed by `HostServiceRegistry`, `WebClipboard`, `WebSystemEnv`,
    /// and a live [`nve_system_env_web::WebThemeWatcher`] forwarding `matchMedia` theme/contrast
    /// updates onto the registry's `TypedEventBus`.
    #[cfg(target_arch = "wasm32")]
    pub fn web(mode: ThemeMode, default_dark: bool) -> Self {
        let web_env = Arc::new(nve_system_env_web::WebSystemEnv::new());
        let services = Arc::new(HostServiceRegistry::new());
        services.register(nve_clipboard_web::WebClipboard::new());
        services.register_arc(web_env.clone());

        let on_theme_change: ThemeChangeSlot = Arc::new(Mutex::new(None));
        let services_weak = Arc::downgrade(&services);
        let notify_slot = Arc::clone(&on_theme_change);
        services.completion_sink().set_on_ready(Some(Arc::new(move || {
            let Some(reg) = services_weak.upgrade() else {
                return;
            };
            let mut theme_updated = false;
            for ev in reg.poll_host_events() {
                if let HostEvent::Push(p) = ev
                    && p.service_id == SERVICE_SYSTEM_ENV
                    && p.event_id == EVENT_THEME_CHANGED
                    && let Ok(snapshot) = ThemeSnapshot::from_repr_c_bytes(&p.payload)
                {
                    SystemEnvBridge::publish_theme(reg.typed_events(), snapshot);
                    theme_updated = true;
                }
            }
            if theme_updated {
                let cb = notify_slot
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();
                if let Some(cb) = cb {
                    cb();
                }
            }
        })));

        let watcher = nve_system_env_web::WebThemeWatcher::install(
            Arc::clone(&web_env),
            services.completion_sink().clone(),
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
            #[cfg(not(target_arch = "wasm32"))]
            ThemeBackend::Native(env) => env.set_pushed_theme(theme),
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
            .resolve(system_appearance(self.services.as_ref(), self.default_dark))
    }

    pub fn services(&self) -> &Arc<HostServiceRegistry> {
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
            Arc::clone(&self.services) as _,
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
