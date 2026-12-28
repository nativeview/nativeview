//! Official `native-view-engine` documentation site & native desktop/mobile docs app.
//!
//! Shares one compiled Rust `nativeview-docs` (`nativeview-view`) application across:
//! - Static Semantic HTML5 + Option 5 Hybrid CSS SSR (`cargo nv docs build`)
//! - Progressive `wasm32` browser hydration + SPA routing (`wasm::hydrate_docs_app`)
//! - Native Desktop/Mobile hosts via `native_app::DocsSiteModule`, exported by the `cdylib/` crate

#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

pub mod benchmarks;
pub mod bento;
pub mod demos;
pub mod host;
pub mod landing;
pub mod native_app;
pub mod playgrounds;
pub mod progress;
pub mod site;
#[cfg(all(feature = "web", not(target_arch = "wasm32")))]
pub mod ssr;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod wasm;
#[cfg(feature = "web")]
pub mod web_systems;

#[cfg(all(feature = "web", not(target_arch = "wasm32")))]
pub use web_systems::{register_web_systems, register_web_systems_with_island};
#[cfg(feature = "web")]
pub use web_systems::{register_shell_web_systems, register_shell_web_systems_with_island};

use std::sync::{Arc, OnceLock, RwLock};

use nativeview_abi::SurfaceId;
use nativeview_docs::{DocsViewport, PlaygroundRegistry};
use nativeview_mdx::CompiledSite;
use nativeview_reactive::SharedSignal;
use nativeview_view::ReactiveSurface;

/// Shared lazily-fetched dataset cell backing both `benchmarks` and `progress` pages (embedded
/// synchronously on native/SSR, populated asynchronously via `.nv-data` fetch on `wasm32`).
pub(crate) struct LazyDatasetSlot<T: Default + Send + Sync + 'static> {
    store: OnceLock<RwLock<Option<Arc<T>>>>,
    rev: OnceLock<SharedSignal<u64>>,
    #[cfg(not(all(target_arch = "wasm32", feature = "web")))]
    embedded: fn() -> T,
}

impl<T: Default + Send + Sync + 'static> LazyDatasetSlot<T> {
    #[cfg(not(all(target_arch = "wasm32", feature = "web")))]
    pub(crate) const fn new(embedded: fn() -> T) -> Self {
        Self { store: OnceLock::new(), rev: OnceLock::new(), embedded }
    }

    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    pub(crate) const fn new_lazy() -> Self {
        Self { store: OnceLock::new(), rev: OnceLock::new() }
    }

    fn lock(&self) -> &RwLock<Option<Arc<T>>> {
        self.store.get_or_init(|| {
            #[cfg(not(all(target_arch = "wasm32", feature = "web")))]
            {
                RwLock::new(Some(Arc::new((self.embedded)())))
            }
            #[cfg(all(target_arch = "wasm32", feature = "web"))]
            {
                RwLock::new(None)
            }
        })
    }

    pub(crate) fn rev(&self) -> SharedSignal<u64> {
        self.rev.get_or_init(|| SharedSignal::new(0)).clone()
    }

    pub(crate) fn is_loaded(&self) -> bool {
        self.lock().read().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    pub(crate) fn get(&self) -> Arc<T> {
        self.lock()
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .unwrap_or_else(|| Arc::new(T::default()))
    }

    pub(crate) fn install(&self, value: T) {
        *self.lock().write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(value));
        self.rev().with_mut(|v| *v = v.wrapping_add(1));
    }
}

pub use host::{DocsHost, LANGUAGE_STORAGE_KEY, THEME_MODE_STORAGE_KEY};
pub use landing::island_page::{
    encode_island_srcs, parse_and_set_island_srcs, resolve_island_src, set_island_module_srcs,
};
pub use landing::nv_site_custom_pages;
#[cfg(all(feature = "web", not(target_arch = "wasm32")))]
pub use ssr::{
    DocsSsr, render_docs_ssr, render_docs_ssr_with_api, render_docs_ssr_with_chunks,
    render_docs_ssr_with_island, render_nv_docs_ssr,
};
pub use native_app::DocsSiteModule;
pub use playgrounds::{build_playground_registry, nv_docs_playground_registry};
#[cfg(not(target_arch = "wasm32"))]
pub use site::{
    EMBEDDED_DOCS_BLOB_DEFLATE, EMBEDDED_DOCS_INDEX, EMBEDDED_DOCS_RAW_LEN, embedded_doc,
    embedded_docs_files, embedded_site_source,
};
pub use site::{
    CUSTOM_ROUTES, CustomRouteMeta, DOCS_ROUTE_PREFIX, GITHUB_EDIT_BASE_URL, GITHUB_REPO_URL,
    custom_route_meta, embedded_compiled_site, nv_docs_site_config, nv_docs_site_config_with_theme,
};

/// Return the shared playground registry for CLI validation and site mounting.
pub fn playground_registry() -> Arc<PlaygroundRegistry> {
    nv_docs_playground_registry()
}

/// Create a [`ReactiveSurface`] for the official embedded `docs/content/` at `route`.
pub fn create_nv_docs_surface(
    route: &str,
    base_path: &str,
    viewport: DocsViewport,
) -> ReactiveSurface {
    create_nv_docs_surface_on(SurfaceId::ROOT, route, base_path, viewport)
}

/// Create a [`ReactiveSurface`] for the official embedded `docs/content/` on an explicit `surface_id`.
pub fn create_nv_docs_surface_on(
    surface_id: SurfaceId,
    route: &str,
    base_path: &str,
    viewport: DocsViewport,
) -> ReactiveSurface {
    create_nv_docs_surface_full(
        surface_id,
        embedded_compiled_site(),
        route,
        base_path,
        viewport,
        true,
    )
}

/// Create a [`ReactiveSurface`] for an arbitrary [`CompiledSite`] on a headless host (no OS
/// appearance: `default_dark` decides). Used by `cargo nv docs dev` and tests.
pub fn create_nv_docs_surface_full(
    surface_id: SurfaceId,
    compiled_site: Arc<CompiledSite>,
    route: &str,
    base_path: &str,
    viewport: DocsViewport,
    default_dark: bool,
) -> ReactiveSurface {
    DocsHost::headless(default_dark).mount_eager(
        surface_id,
        compiled_site,
        route,
        base_path,
        viewport,
    )
}
