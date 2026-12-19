//! Official `native-view-engine` documentation site & native desktop/mobile docs app.
//!
//! Shares one compiled Rust `nativeview-docs` (`nativeview-view`) application across:
//! - Static Semantic HTML5 + Option 5 Hybrid CSS SSR (`cargo nv docs build`)
//! - Progressive `wasm32` browser hydration + SPA routing (`wasm::hydrate_docs_app`)
//! - Native Desktop/Mobile hosts via `native_app::DocsSiteModule`, exported by the `cdylib/` crate

#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

pub mod benchmarks;
pub mod bento;
pub mod host;
pub mod landing;
pub mod native_app;
pub mod playgrounds;
pub mod progress;
pub mod site;
#[cfg(all(feature = "web", not(target_arch = "wasm32")))]
pub mod ssr;
pub mod stage_capture;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod wasm;

/// The docs site's web table plugins (`nativeview-web-html`, canvas, and island), shared by its SSR/SSG
/// builders and browser hydration.
#[cfg(feature = "web")]
pub fn register_web_systems(registry: &mut nativeview_backend_web::WebTableRegistry) {
    register_web_systems_with_island(registry, nativeview_island_web::IslandWebSystem::new());
}

/// Same as [`register_web_systems`], with a custom [`nativeview_island_web::IslandWebSystem`] (e.g.
/// `with_frame0(...)` during static SSG builds).
#[cfg(feature = "web")]
pub fn register_web_systems_with_island(
    registry: &mut nativeview_backend_web::WebTableRegistry,
    island: nativeview_island_web::IslandWebSystem,
) {
    nativeview_paint_effects_web::register_paint_effects_web(registry);
    nativeview_web_html_web::register_web_html_systems(registry);
    nativeview_accessibility_web::register_accessibility_web_tables(registry);
    nativeview_linking_web::register_linking_web_tables(registry);
    nativeview_button_web::register(registry);
    nativeview_toggle_web::register(registry);
    nativeview_checkbox_web::register(registry);
    nativeview_slider_web::register(registry);
    nativeview_progress_web::register(registry);
    nativeview_select_web::register(registry);
    nativeview_date_picker_web::register(registry);
    nativeview_time_picker_web::register(registry);
    nativeview_stepper_web::register(registry);
    nativeview_segmented_control_web::register(registry);
    nativeview_color_picker_web::register(registry);
    nativeview_context_menu_web::register(registry);
    registry
        .register(nativeview_camera_web::CameraWebSystem::new())
        .register(nativeview_image_web::ImageWebSystem::new())
        .register(nativeview_canvas_web::CanvasWebSystem::new())
        .register(nativeview_charts_web::ChartWebSystem)
        .register(nativeview_gauge_web::GaugeWebSystem)
        .register(nativeview_gestures_web::WebGestureSystem::new())
        .register(nativeview_motion_web::MotionWebSystem::new())
        .register(nativeview_svg_web::SvgWebSystem)
        .register(nativeview_text_input_web::TextInputWebSystem::new());
    nativeview_island_web::register_island_systems(registry, island);
}

use std::sync::Arc;

use nativeview_abi::SurfaceId;
use nativeview_docs::{DocsViewport, PlaygroundRegistry};
use nativeview_mdx::CompiledSite;
use nativeview_view::ReactiveSurface;

pub use host::{DocsHost, LANGUAGE_STORAGE_KEY, THEME_MODE_STORAGE_KEY};
pub use landing::island_page::{
    encode_island_srcs, parse_and_set_island_srcs, resolve_island_src, set_island_module_srcs,
};
pub use landing::nv_site_custom_pages;
#[cfg(all(feature = "web", not(target_arch = "wasm32")))]
pub use ssr::{
    DocsSsr, render_docs_ssr, render_docs_ssr_with_api, render_docs_ssr_with_island,
    render_nv_docs_ssr,
};
pub use native_app::DocsSiteModule;
pub use playgrounds::{build_playground_registry, nv_docs_playground_registry};
pub use stage_capture::{StageCaptureApp, StageDemoKind};
pub use site::{
    CUSTOM_ROUTES, CustomRouteMeta, DOCS_ROUTE_PREFIX, EMBEDDED_DOCS_BLOB_DEFLATE,
    EMBEDDED_DOCS_INDEX, EMBEDDED_DOCS_RAW_LEN, GITHUB_EDIT_BASE_URL, GITHUB_REPO_URL,
    custom_route_meta, embedded_compiled_site, embedded_doc, embedded_docs_files,
    embedded_site_source, nv_docs_site_config, nv_docs_site_config_with_theme,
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
