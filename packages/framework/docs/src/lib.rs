//! Reusable Fumadocs × Linear documentation framework (`nativeview-docs`) built 100% on
//! `nativeview-ui`, `nativeview-router`, `nativeview-host-services`, `nativeview-clipboard`, `nativeview-system-env`, and `nativeview-mdx`.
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
pub mod search_helpers;
pub mod shell;
pub mod state;
pub mod theme;

use std::sync::Arc;

use dioxus_core::{consume_context, provide_context, use_drop, use_hook};
use nativeview_abi::SurfaceId;
use nativeview_dioxus::DioxusSurface;
use nativeview_dioxus::prelude::*;
use nativeview_mdx::CompiledSite;
use nativeview_router::{RouteRenderer, RouterProvider};

pub use config::{DocsNavSection, DocsSiteConfig};
pub use registry::{
    CustomPageRegistry, CustomPageRenderer, PlaygroundEntry, PlaygroundMeta, PlaygroundRegistry,
    PlaygroundRenderer, default_component_registry,
};
pub use route::DocsRoute;
pub use search_helpers::{active_heading_for_scroll, search_match_segments};
pub use shell::{
    Breadcrumbs, DocsNavbar, DocsShell, DocsSidebar, DocsToc, DocsTocMobile, PageFooter,
    SearchModal,
};
pub use state::{
    DocsAppState, DocsState, DocsStateHandle, DocsViewport, MOBILE_BREAKPOINT_PT,
    SearchIndexSource, TOC_BREAKPOINT_PT, navigate_to, navigate_to_target, use_docs_state,
};
pub use theme::{
    CalloutTone, DocsHostServices, ThemeModeCell, callout_tone, docs_theme_config,
    snapshot_appearance, syntax_color, system_appearance,
};

/// Root Dioxus component for a mounted `nativeview-docs` documentation application.
///
/// Consumes its initial [`DocsAppState`] injected via [`DioxusSurface::new_with_context`]
/// by [`create_docs_surface`] / [`create_docs_surface_at_route`] / [`create_docs_surface_with_viewport`],
/// wraps the shell in `nativeview_router::RouterProvider<DocsRoute>`, and provides reactive
/// [`DocsState`] context to all shell and MDX AST renderer components, following live OS
/// appearance changes.
#[component]
pub fn DocsApp() -> Element {
    let initial = use_hook(consume_context::<DocsAppState>);
    let initial_route = initial.active_route.clone();
    let state_handle = initial.config.state_handle.clone();
    let state_sig = use_hook(move || {
        if let Some(linking) = initial.host_services.slots().get_arc::<dyn nativeview_ui::LinkingBackend>() {
            nativeview_ui::provide_linking_backend(linking);
        }
        let sig = provide_context(DocsState::new_maybe_sync(initial));
        state_handle.bind(sig);
        sig
    });
    let drop_handle = state_sig.peek().config.state_handle.clone();
    use_drop(move || {
        drop_handle.unbind_if_same(state_sig);
    });
    state::use_follow_os_appearance(state_sig);

    let renderer = RouteRenderer::new(move |route: &DocsRoute| {
        state::sync_route_from_router(state_sig, route);
        rsx! { DocsShell {} }
    });

    rsx! {
        RouterProvider::<DocsRoute> {
            initial: initial_route,
            render: renderer,
        }
    }
}

/// Create a mounted [`DioxusSurface`] for a compiled documentation site at the root route `"/"`.
pub fn create_docs_surface(
    surface_id: SurfaceId,
    config: DocsSiteConfig,
    site: Arc<CompiledSite>,
    playgrounds: Arc<PlaygroundRegistry>,
    host_services: DocsHostServices,
) -> DioxusSurface {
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

/// Create a [`DioxusSurface`] initialized directly at `initial_route` (ideal for per-route static SSR).
pub fn create_docs_surface_at_route(
    surface_id: SurfaceId,
    initial_route: impl AsRef<str>,
    config: DocsSiteConfig,
    site: Arc<CompiledSite>,
    playgrounds: Arc<PlaygroundRegistry>,
    host_services: DocsHostServices,
) -> DioxusSurface {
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

/// Create a [`DioxusSurface`] initialized at `initial_route` with an explicit responsive [`DocsViewport`].
pub fn create_docs_surface_with_viewport(
    surface_id: SurfaceId,
    initial_route: impl AsRef<str>,
    viewport: DocsViewport,
    config: DocsSiteConfig,
    site: Arc<CompiledSite>,
    playgrounds: Arc<PlaygroundRegistry>,
    host_services: DocsHostServices,
) -> DioxusSurface {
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

/// Create a [`DioxusSurface`] with full-bleed custom routes (e.g. `/` landing and `/examples`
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
) -> DioxusSurface {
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

/// Create a [`DioxusSurface`] directly from a pre-configured [`DocsAppState`] (e.g. carrying a
/// cached `SearchIndex` across `popstate` remounts).
pub fn create_docs_surface_with_state(
    surface_id: SurfaceId,
    initial_state: DocsAppState,
) -> DioxusSurface {
    let initial_scale = initial_state.text_scale;
    let mut surface = DioxusSurface::new_with_context(surface_id, DocsApp, initial_state);
    let _ = surface.set_text_scale(initial_scale);
    surface
}
