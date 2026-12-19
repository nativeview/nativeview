//! One docs host session, shared by every host path (static SSR, browser hydration, native
//! module): zero-serialization [`ServiceSlots`] + [`TypedEventBus`] wiring
//! `WebClipboard`/`WebSystemEnv` on `wasm32`, pure-spec `DirectClipboardClient` + `MemoryClipboard`
//! / `MemorySystemEnv` (synced via `NV_IFACE_DIRECT_HOST = 6`) on native app modules, and
//! `MemoryClipboard`/`MemorySystemEnv` strictly for SSR/headless/tests.

use std::sync::{Arc, Mutex};

#[cfg(not(all(target_arch = "wasm32", feature = "web")))]
use nativeview_abi::{LocalAsyncTable, NvDirectHostEnv, NvModStatus};
use nativeview_abi::SurfaceId;
#[cfg(not(all(target_arch = "wasm32", feature = "web")))]
use nativeview_clipboard::{ClipboardAsyncBackend, ClipboardBackend, DirectClipboardClient};
use nativeview_clipboard::{ClipboardService, MemoryClipboard};
use nativeview_docs::{
    DemoManifest, DocsAppState, DocsHostServices, DocsLanguage, DocsLanguageCell, DocsRoute,
    DocsStateHandle, DocsViewport, LayoutInspectorHook, SearchIndexSource, ThemeModeCell,
    create_docs_surface_with_state, docs_theme_config, system_appearance,
};
#[cfg(not(all(target_arch = "wasm32", feature = "web")))]
use nativeview_abi::{METHOD_WINDOW_SET_INSPECTOR, NvHostCallbacks, SERVICE_WINDOW};
#[cfg(not(all(target_arch = "wasm32", feature = "web")))]
use nativeview_host_services::{FfiHostServices, HostServiceProvider};
use nativeview_inspector::InspectorFlags;
use nativeview_view::ReactiveSurface;
use nativeview_host_services::ServiceSlots;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
use nativeview_host_services::TypedEventBus;
use nativeview_mdx::{ApiIndex, ApiIndexError, CompiledSite, SearchIndex, SearchIndexError};
#[cfg(all(target_arch = "wasm32", feature = "web"))]
use nativeview_system_env::SystemEnvEvent;
use nativeview_system_env::{
    LocaleSnapshot, MemorySystemEnv, SystemEnvBridge, SystemEnvService, ThemeSnapshot,
};
use nativeview_ui::{Theme, ThemeMode};

use crate::landing::nv_site_custom_pages;
use crate::playgrounds::nv_docs_playground_registry;
use crate::site::nv_docs_site_config_with_theme;

/// `localStorage` key of the persisted user [`ThemeMode`] (read before first paint by
/// `ssr::THEME_MODE_BOOT_SCRIPT`).
pub const THEME_MODE_STORAGE_KEY: &str = "nv-docs-theme-mode";

/// Marker attribute of the node-override `<style>` the client removes after hydrating.
pub const APPEARANCE_STYLE_ATTR: &str = "data-nv-docs-appearance";

/// `<html data-nv-appearance>` value of an appearance (`light`, `dark`, `light-hc`, `dark-hc`).
pub const fn appearance_token(appearance: nativeview_ui::Appearance) -> &'static str {
    use nativeview_system_env::{ColorScheme, ContrastLevel};
    match (appearance.scheme, appearance.contrast) {
        (ColorScheme::Light, ContrastLevel::Standard) => "light",
        (ColorScheme::Dark, ContrastLevel::Standard) => "dark",
        (ColorScheme::Light, ContrastLevel::High) => "light-hc",
        (ColorScheme::Dark, ContrastLevel::High) => "dark-hc",
    }
}

/// `localStorage` key of the persisted SDK [`DocsLanguage`].
pub const LANGUAGE_STORAGE_KEY: &str = "nv-docs-language";

/// Overlays the workbench's **Layout inspector** switch shows on every host: the picker (hover
/// shows a node's box model — bounds, padding, margins; a click pins it and ends picking) and
/// layout warnings.
pub const LAYOUT_INSPECTOR_FLAGS: InspectorFlags = InspectorFlags::from_bits_truncate(
    InspectorFlags::BOX_MODEL.bits() | InspectorFlags::PICKER_MODE.bits() | InspectorFlags::LAYOUT_WARNINGS.bits(),
);

/// Pure-spec [`ClipboardBackend`] that forwards through `DirectClipboardClient` while a native
/// host is bound via `NV_IFACE_DIRECT_HOST = 6` and falls back to [`MemoryClipboard`] when
/// headless or unbound.
#[cfg(not(all(target_arch = "wasm32", feature = "web")))]
struct DirectOrMemoryClipboard {
    bound: Mutex<Option<NvDirectHostEnv>>,
    local_async: Arc<LocalAsyncTable>,
    fallback: MemoryClipboard,
}

#[cfg(not(all(target_arch = "wasm32", feature = "web")))]
impl DirectOrMemoryClipboard {
    fn new() -> Self {
        Self {
            bound: Mutex::new(None),
            local_async: Arc::new(LocalAsyncTable::new()),
            fallback: MemoryClipboard::new(),
        }
    }

    fn bind(&self, env: Option<NvDirectHostEnv>) {
        *self.bound.lock().unwrap_or_else(|e| e.into_inner()) = env;
    }

    fn with_direct<T>(
        &self,
        f: impl FnOnce(&DirectClipboardClient) -> Result<T, NvModStatus>,
    ) -> Option<Result<T, NvModStatus>> {
        let guard = self.bound.lock().unwrap_or_else(|e| e.into_inner());
        let env = (*guard)?;
        // SAFETY: `env` was supplied by the host in `bind_direct_host(Some(env))` and remains
        // live while `guard` prevents `bind_direct_host(None)` or `DocsHost::drop` from clearing
        // it concurrently.
        let client = unsafe { DirectClipboardClient::from_env(env, Arc::clone(&self.local_async)) }?;
        Some(f(&client))
    }
}

#[cfg(not(all(target_arch = "wasm32", feature = "web")))]
impl ClipboardBackend for DirectOrMemoryClipboard {
    fn read_text(&self) -> Result<Option<String>, NvModStatus> {
        self.with_direct(|c| c.read_text())
            .unwrap_or_else(|| self.fallback.read_text())
    }

    fn write_text(&self, text: &str) -> Result<(), NvModStatus> {
        self.with_direct(|c| c.write_text(text))
            .unwrap_or_else(|| self.fallback.write_text(text))
    }

    fn has_text(&self) -> Result<bool, NvModStatus> {
        self.with_direct(|c| c.has_text())
            .unwrap_or_else(|| self.fallback.has_text())
    }

    fn clear(&self) -> Result<(), NvModStatus> {
        self.with_direct(|c| c.clear())
            .unwrap_or_else(|| self.fallback.clear())
    }

    fn read_rich(&self) -> Result<Option<nativeview_clipboard::RichClipboardPayload>, NvModStatus> {
        self.with_direct(|c| c.read_rich())
            .unwrap_or_else(|| self.fallback.read_rich())
    }

    fn write_rich(&self, payload: nativeview_clipboard::RichClipboardPayload) -> Result<(), NvModStatus> {
        self.with_direct(|c| c.write_rich(payload.clone()))
            .unwrap_or_else(|| self.fallback.write_rich(payload))
    }

    fn has_format(&self, format: nativeview_clipboard::ClipboardFormat) -> Result<bool, NvModStatus> {
        self.with_direct(|c| c.has_format(format))
            .unwrap_or_else(|| self.fallback.has_format(format))
    }

    fn read_image_png(&self) -> Result<Option<Vec<u8>>, NvModStatus> {
        self.with_direct(|c| c.read_image_png())
            .unwrap_or_else(|| self.fallback.read_image_png())
    }

    fn write_image_png(&self, png: &[u8]) -> Result<(), NvModStatus> {
        self.with_direct(|c| c.write_image_png(png))
            .unwrap_or_else(|| self.fallback.write_image_png(png))
    }

    fn read_files(&self) -> Result<Option<Vec<String>>, NvModStatus> {
        self.with_direct(|c| c.read_files())
            .unwrap_or_else(|| self.fallback.read_files())
    }

    fn write_files(&self, paths: Vec<String>) -> Result<(), NvModStatus> {
        self.with_direct(|c| c.write_files(paths.clone()))
            .unwrap_or_else(|| self.fallback.write_files(paths))
    }
}

#[cfg(not(all(target_arch = "wasm32", feature = "web")))]
impl ClipboardAsyncBackend for DirectOrMemoryClipboard {}

#[cfg(all(target_arch = "wasm32", feature = "web"))]
type ThemeChangeSlot = Arc<Mutex<Option<Arc<dyn Fn() + Send + Sync>>>>;

/// A docs host: publish appearance changes with [`Self::publish_theme`], read the user's mode
/// with [`Self::theme_mode`], inspect or drive live mounted docs state via [`Self::state_handle`],
/// and mount (or remount) surfaces with [`Self::mount`]. Remounts keep the user's mode because
/// every surface shares the host's [`ThemeModeCell`].
pub struct DocsHost {
    /// The in-memory appearance [`Self::publish_theme`] updates (`None` on the live browser host).
    memory_env: Option<Arc<MemorySystemEnv>>,
    #[cfg(not(all(target_arch = "wasm32", feature = "web")))]
    direct_clipboard: Option<Arc<DirectOrMemoryClipboard>>,
    /// Host capability callbacks (`NV_IFACE_HOST`) of a native host shell, bound in
    /// [`Self::bind_host`]; the layout inspector hook invokes `SERVICE_WINDOW` through it.
    #[cfg(not(all(target_arch = "wasm32", feature = "web")))]
    host_ffi: Option<Arc<FfiHostServices>>,
    services: DocsHostServices,
    theme_mode: ThemeModeCell,
    language: DocsLanguageCell,
    state_handle: DocsStateHandle,
    cached_search_index: Mutex<Option<Arc<SearchIndex>>>,
    cached_api_index: Mutex<Option<Arc<ApiIndex>>>,
    cached_demo_manifest: Mutex<Option<Arc<DemoManifest>>>,
    default_dark: bool,
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    _theme_watcher: Option<nativeview_system_env_web::SystemEnvObservation>,
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    on_theme_change: ThemeChangeSlot,
}

impl DocsHost {
    /// A deterministic in-memory host reporting `theme` (for SSR, static builds, and headless tests).
    pub fn new(theme: ThemeSnapshot, mode: ThemeMode, default_dark: bool) -> Self {
        let system_env = Arc::new(MemorySystemEnv::with_initial(theme, LocaleSnapshot::default()));
        let slots = ServiceSlots::builder()
            .set_value(ClipboardService::new(Arc::new(MemoryClipboard::new())))
            .set_value(SystemEnvService::new(Arc::clone(&system_env)))
            .build();
        let services = DocsHostServices::from_slots(slots);
        Self {
            memory_env: Some(system_env),
            #[cfg(not(all(target_arch = "wasm32", feature = "web")))]
            direct_clipboard: None,
            #[cfg(not(all(target_arch = "wasm32", feature = "web")))]
            host_ffi: None,
            services,
            theme_mode: ThemeModeCell::new(mode),
            language: DocsLanguageCell::default(),
            state_handle: DocsStateHandle::new(),
            cached_search_index: Mutex::new(None),
            cached_api_index: Mutex::new(None),
            cached_demo_manifest: Mutex::new(None),
            default_dark,
            #[cfg(all(target_arch = "wasm32", feature = "web"))]
            _theme_watcher: None,
            #[cfg(all(target_arch = "wasm32", feature = "web"))]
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
    /// `NV_IFACE_DIRECT_HOST = 6` (or [`Self::web`] on browser `wasm32` with `feature = "web"`).
    pub fn native() -> Self {
        #[cfg(not(all(target_arch = "wasm32", feature = "web")))]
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
                .set_value(ClipboardService::new(Arc::clone(&clipboard)))
                .set_value(SystemEnvService::new(Arc::clone(&system_env)))
                .build();
            let host_ffi = Arc::new(FfiHostServices::new());
            let window = Arc::clone(&host_ffi);
            let services = DocsHostServices::from_slots(slots).with_layout_inspector(LayoutInspectorHook(Arc::new(
                move |open| {
                    let flags = if open { LAYOUT_INSPECTOR_FLAGS } else { InspectorFlags::NONE };
                    // Unbound (headless) or a host without SERVICE_WINDOW: the switch only flips state.
                    let _ = window.invoke_sync(SERVICE_WINDOW, METHOD_WINDOW_SET_INSPECTOR, &[flags.bits()]);
                },
            )));
            let initial_api = std::env::var_os("NV_DOCS_API_INDEX")
                .and_then(|p| std::fs::read(p).ok())
                .and_then(|bytes| ApiIndex::decode(&bytes).ok())
                .map(Arc::new);
            Self {
                memory_env: Some(system_env),
                direct_clipboard: Some(clipboard),
                host_ffi: Some(host_ffi),
                services,
                theme_mode: ThemeModeCell::new(ThemeMode::System),
                language: DocsLanguageCell::default(),
                state_handle: DocsStateHandle::new(),
                cached_search_index: Mutex::new(None),
                cached_api_index: Mutex::new(initial_api),
                cached_demo_manifest: Mutex::new(None),
                default_dark: true,
            }
        }
        #[cfg(all(target_arch = "wasm32", feature = "web"))]
        {
            Self::web(ThemeMode::System, true)
        }
    }

    /// Binds or unbinds the native host's capability callbacks (`NV_IFACE_HOST = 5`).
    #[cfg(not(all(target_arch = "wasm32", feature = "web")))]
    pub(crate) fn bind_host(&self, callbacks: Option<NvHostCallbacks>) {
        if let Some(ffi) = &self.host_ffi {
            ffi.bind(callbacks);
        }
    }

    /// Binds or unbinds the Direct-FFI host environment used to forward clipboard operations when
    /// running inside a native host shell.
    #[cfg(not(all(target_arch = "wasm32", feature = "web")))]
    pub(crate) fn bind_direct_host(&self, env: Option<NvDirectHostEnv>) {
        if let Some(clip) = &self.direct_clipboard {
            clip.bind(env);
        }
    }

    /// A browser `wasm32` host backed by `ServiceSlots`, `WebClipboard`, `WebSystemEnv`, and a
    /// [`nativeview_system_env_web::observe`] subscription forwarding live theme / contrast
    /// changes onto the `TypedEventBus`.
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    pub fn web(mode: ThemeMode, default_dark: bool) -> Self {
        let web_env = Arc::new(nativeview_system_env_web::WebSystemEnv::default());
        let typed_events = Arc::new(TypedEventBus::new());
        let slots = ServiceSlots::builder()
            .set_value(nativeview_clipboard_web::web_clipboard_service())
            .set_value(SystemEnvService::new(Arc::clone(&web_env)))
            .build();
        let services = DocsHostServices::from_parts(slots, Arc::clone(&typed_events))
            .with_layout_inspector(LayoutInspectorHook(Arc::new(crate::wasm::inspector::request)));

        let on_theme_change: ThemeChangeSlot = Arc::new(Mutex::new(None));
        let events_weak = Arc::downgrade(&typed_events);
        let notify_slot = Arc::clone(&on_theme_change);
        let watcher = nativeview_system_env_web::observe(move |ev| {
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
            })
            .ok();
        Self {
            memory_env: None,
            services,
            theme_mode: ThemeModeCell::new(mode),
            language: DocsLanguageCell::default(),
            state_handle: DocsStateHandle::new(),
            cached_search_index: Mutex::new(None),
            cached_api_index: Mutex::new(None),
            cached_demo_manifest: Mutex::new(None),
            default_dark,
            _theme_watcher: watcher,
            on_theme_change,
        }
    }

    /// Registers a repaint callback invoked whenever the browser host reports a live OS theme
    /// or contrast change on `wasm32`.
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    pub fn set_on_theme_change(&self, cb: impl Fn() + Send + Sync + 'static) {
        *self
            .on_theme_change
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(cb));
    }

    /// Publishes a host appearance change to every mounted surface (no rebuild).
    pub fn publish_theme(&self, theme: ThemeSnapshot) {
        if let Some(env) = &self.memory_env {
            env.set_theme(theme);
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

    /// The reader's SDK language, as last set on a mounted surface.
    pub fn language(&self) -> DocsLanguage {
        self.language.get()
    }

    /// Sets the reader's SDK language before mounting (e.g. from native launch props or storage).
    pub fn restore_language(&self, language: DocsLanguage) {
        self.language.set(language);
    }

    /// The theme mounted surfaces resolve: user mode over the host appearance.
    pub fn theme(&self) -> Theme {
        docs_theme_config(self.theme_mode())
            .resolve(system_appearance(&self.services, self.default_dark))
    }

    pub fn services(&self) -> &DocsHostServices {
        &self.services
    }

    /// Thread-safe handle bound to the currently mounted [`nativeview_docs::DocsState`].
    pub fn state_handle(&self) -> &DocsStateHandle {
        &self.state_handle
    }

    /// Attaches a pre-decoded [`ApiIndex`] to this host before its first [`Self::mount`] (SSR and
    /// browser hydration mount against the same index).
    pub fn with_api_index(self, index: Arc<ApiIndex>) -> Self {
        *self
            .cached_api_index
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(index);
        self
    }

    /// Returns the currently cached [`ApiIndex`], if loaded.
    pub fn api_index(&self) -> Option<Arc<ApiIndex>> {
        self.cached_api_index
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Attaches a pre-decoded [`DemoManifest`] to this host before its first [`Self::mount`]
    /// (SSR and browser hydration mount against the same manifest).
    pub fn with_demo_manifest(self, manifest: Arc<DemoManifest>) -> Self {
        *self
            .cached_demo_manifest
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(manifest);
        self
    }

    /// Returns the currently cached [`DemoManifest`], if loaded.
    pub fn demo_manifest(&self) -> Option<Arc<DemoManifest>> {
        self.cached_demo_manifest
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Decodes a binary `api-manifest.nv-api` (or full `api.nv-api`) payload, caches the resulting
    /// `Arc<ApiIndex>` across future [`Self::mount`] / `popstate` rebuilds, and installs it into
    /// the live docs state.
    pub fn install_api_index_bytes(&self, bytes: &[u8]) -> Result<usize, ApiIndexError> {
        let index = Arc::new(ApiIndex::decode(bytes)?);
        let item_count = index.items.len();
        *self
            .cached_api_index
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(&index));
        let _ = self.state_handle.replace_api_index(index);
        Ok(item_count)
    }

    /// Decodes a per-crate `api/<crate>.nv-api` shard, merges it into the cached [`ApiIndex`]
    /// (upgrading that crate in place to full docs/signatures), and installs the merged index
    /// into the live docs state.
    pub fn merge_api_shard_bytes(&self, bytes: &[u8]) -> Result<usize, ApiIndexError> {
        let shard = ApiIndex::decode(bytes)?;
        let item_count = shard.items.len();
        let merged = {
            let mut slot = self
                .cached_api_index
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let next = match slot.as_ref() {
                Some(existing) => Arc::new(existing.merge_crate_shard(&shard)),
                None => Arc::new(shard),
            };
            *slot = Some(Arc::clone(&next));
            next
        };
        let _ = self.state_handle.replace_api_index(merged);
        Ok(item_count)
    }

    /// Decodes a binary `search.nv-idx` payload, caches the resulting `Arc<SearchIndex>` across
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
    ) -> ReactiveSurface {
        let mut config = nv_docs_site_config_with_theme(base_path, self.default_dark)
            .with_state_handle(self.state_handle.clone());
        if let Some(manifest) = self
            .cached_demo_manifest
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            config = config.with_shared_demo_manifest(manifest);
        }
        let mut initial_state = DocsAppState::new_with_pages(
            config,
            site,
            nv_docs_playground_registry(),
            nv_site_custom_pages(),
            self.services.clone(),
            DocsRoute::new(route),
            viewport,
        )
        .with_theme_mode(self.theme_mode.clone())
        .with_language(self.language.clone());
        if let Some(cached) = self
            .cached_search_index
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            initial_state = initial_state.with_search_index(cached, SearchIndexSource::BinaryFetched);
        }
        if let Some(api) = self
            .cached_api_index
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            initial_state = initial_state.with_api_index(api);
        }
        create_docs_surface_with_state(surface_id, initial_state)
    }

    /// Like [`Self::mount`], installing [`nativeview_view::MountBudget::EAGER`] in `ScopeId::ROOT`
    /// so long articles emit 100% of their blocks on Frame 1 (used by static SSR and browser
    /// hydration so static HTML is never truncated and Frame-0 adoption stays zero-mismatch).
    pub fn mount_eager(
        &self,
        surface_id: SurfaceId,
        site: Arc<CompiledSite>,
        route: &str,
        base_path: &str,
        viewport: DocsViewport,
    ) -> ReactiveSurface {
        let surface = self.mount(surface_id, site, route, base_path, viewport);
        {
            let _enter = surface.runtime().enter();
            nativeview_reactive::provide_context_in_scope(
                nativeview_reactive::ScopeId::ROOT,
                nativeview_view::MountBudget::EAGER,
            );
        }
        surface
    }
}

impl Drop for DocsHost {
    fn drop(&mut self) {
        #[cfg(not(all(target_arch = "wasm32", feature = "web")))]
        self.bind_direct_host(None);
    }
}
