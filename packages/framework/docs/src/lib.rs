//! Reusable Fumadocs × Linear documentation framework (`nativeview-docs`) built 100% on
//! `nativeview-view`, `nativeview-ui`, `nativeview-router`, `nativeview-host-services`,
//! `nativeview-clipboard`, `nativeview-system-env`, and `nativeview-mdx`.
//!
//! The exact same compiled docs application renders cleanly for Web SSR + Progressive Hydration
//! as well as Native Desktop/Mobile hosts (`nativeview-skia-shell`, macOS, Windows, iOS, Android).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

pub mod config;
pub mod hooks;
pub mod registry;
pub mod render;
pub mod route;
pub mod scroll_spy;
pub mod search_helpers;
pub mod shell;
pub mod state;
pub mod theme;

use std::sync::Arc;

use nativeview_abi::SurfaceId;
use nativeview_interop::traits::reactive::{
    provide_root_trait_store, use_trait_store, ReactiveTraitStore,
};
use nativeview_interop::traits::{TextScale, TraitStore};
use nativeview_mdx::CompiledSite;
use nativeview_reactive::{create_effect, on_cleanup, provide_context};
use nativeview_router::view_ui::{use_route, RouterProvider};
use nativeview_view::{component, ReactiveSurface, View};

pub use config::{normalize_base_path, DocsNavSection, DocsSiteConfig};
pub use hooks::{try_use_docs_state, DocsUiSignals, DocsUiSignalsStore};
pub use registry::{
    default_component_registry, CustomPageRegistry, CustomPageRenderer, PlaygroundEntry,
    PlaygroundMeta, PlaygroundRegistry, PlaygroundRenderer,
};
pub use route::DocsRoute;
pub use scroll_spy::{
    use_copy_reset_timer, DocsScrollSpyState, DEFAULT_COPY_RESET_MS, SCROLL_JUMP_TOP_PADDING_PT,
    SCROLL_SPY_OFFSET_PT,
};
pub use search_helpers::{active_heading_for_scroll, search_match_segments};
pub use shell::{
    Breadcrumbs, DocsNavbar, DocsShell, DocsSidebar, DocsToc, DocsTocMobile, PageFooter,
    SearchModal,
};
pub use state::{
    navigate_to, navigate_to_target, use_docs_state, DocsAppState, DocsState, DocsStateHandle,
    DocsViewport, SearchIndexSource, MOBILE_BREAKPOINT_PT, TOC_BREAKPOINT_PT,
};
pub use theme::{
    callout_tone, docs_theme_config, snapshot_appearance, syntax_color, system_appearance,
    CalloutTone, DocsHostServices, ThemeModeCell,
};

#[component]
fn RouterRouteSync(state: DocsState) -> impl View {
    let route = use_route::<DocsRoute>();
    create_effect(move || {
        let current = route.get();
        state::sync_route_from_router(state, &current);
    });
}

/// Root `nativeview-view` component for a mounted `nativeview-docs` documentation application.
///
/// Wraps [`DocsShell`] inside `nativeview_router::view_ui::RouterProvider<DocsRoute>`, ensures a
/// root [`ReactiveTraitStore`] carries [`TextScale`], binds [`DocsStateHandle`], and follows live
/// OS appearance + Dynamic Type changes via `nativeview-system-env`.
#[component]
pub fn DocsApp(initial: DocsAppState) -> impl View {
    let initial_route = initial.active_route.clone();
    let initial_scale = initial.text_scale;
    let state_handle = initial.config.state_handle.clone();
    if let Some(linking) = initial
        .host_services
        .slots()
        .get::<nativeview_ui::LinkingService>()
    {
        nativeview_ui::provide_linking_backend(linking.clone());
    }

    if let Some(store) = use_trait_store() {
        let _ = store.set::<TextScale>(initial_scale);
    } else {
        let mut ts = TraitStore::new();
        let _ = ts.set::<TextScale>(initial_scale);
        provide_root_trait_store(ReactiveTraitStore::new(ts));
    }

    let (docs_state, shared_sig) = DocsState::mount_from(initial);
    provide_context(docs_state);
    let bind_token = state_handle.bind(shared_sig);
    on_cleanup(move || {
        state_handle.unbind_if_same(bind_token);
    });
    state::use_follow_os_appearance(docs_state);
    scroll_spy::use_copy_reset_timer(docs_state);

    RouterProvider::new(initial_route, |_route: &DocsRoute| ())
        .child((RouterRouteSync::new(docs_state), DocsShell::new()))
}

/// Create a mounted [`ReactiveSurface`] for a compiled documentation site at the root route `"/"`.
pub fn create_docs_surface(
    surface_id: SurfaceId,
    config: DocsSiteConfig,
    site: Arc<CompiledSite>,
    playgrounds: Arc<PlaygroundRegistry>,
    host_services: DocsHostServices,
) -> ReactiveSurface {
    create_docs_surface_with_viewport(
        surface_id,
        "/",
        DocsViewport::desktop_default(),
        config,
        site,
        playgrounds,
        host_services,
    )
}

/// Create a [`ReactiveSurface`] initialized directly at `initial_route` (ideal for per-route static SSR).
pub fn create_docs_surface_at_route(
    surface_id: SurfaceId,
    initial_route: impl AsRef<str>,
    config: DocsSiteConfig,
    site: Arc<CompiledSite>,
    playgrounds: Arc<PlaygroundRegistry>,
    host_services: DocsHostServices,
) -> ReactiveSurface {
    create_docs_surface_with_viewport(
        surface_id,
        initial_route,
        DocsViewport::desktop_default(),
        config,
        site,
        playgrounds,
        host_services,
    )
}

/// Create a [`ReactiveSurface`] initialized at `initial_route` with an explicit responsive [`DocsViewport`].
pub fn create_docs_surface_with_viewport(
    surface_id: SurfaceId,
    initial_route: impl AsRef<str>,
    viewport: DocsViewport,
    config: DocsSiteConfig,
    site: Arc<CompiledSite>,
    playgrounds: Arc<PlaygroundRegistry>,
    host_services: DocsHostServices,
) -> ReactiveSurface {
    create_docs_surface_with_pages(
        surface_id,
        initial_route,
        viewport,
        config,
        site,
        playgrounds,
        Arc::new(CustomPageRegistry::new()),
        host_services,
    )
}

/// Create a [`ReactiveSurface`] with full-bleed custom routes (e.g. `/` landing and `/examples`
/// gallery) sharing the unified navbar, theme toggle, and `⌘K` search modal with MDX docs pages.
#[allow(clippy::too_many_arguments)]
pub fn create_docs_surface_with_pages(
    surface_id: SurfaceId,
    initial_route: impl AsRef<str>,
    viewport: DocsViewport,
    config: DocsSiteConfig,
    site: Arc<CompiledSite>,
    playgrounds: Arc<PlaygroundRegistry>,
    custom_pages: Arc<CustomPageRegistry>,
    host_services: DocsHostServices,
) -> ReactiveSurface {
    let initial_state = DocsAppState::new_with_pages(
        config,
        site,
        playgrounds,
        custom_pages,
        host_services,
        DocsRoute::new(initial_route),
        viewport,
    );
    create_docs_surface_with_state(surface_id, initial_state)
}

/// Create a [`ReactiveSurface`] directly from a pre-configured [`DocsAppState`] (e.g. carrying a
/// cached `SearchIndex` across `popstate` remounts).
pub fn create_docs_surface_with_state(
    surface_id: SurfaceId,
    initial_state: DocsAppState,
) -> ReactiveSurface {
    ReactiveSurface::new(surface_id, move || DocsApp::new(initial_state))
}
