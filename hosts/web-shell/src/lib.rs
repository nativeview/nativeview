//! Thin Web WASM host composition (`nve-web-shell`) mounting NVE apps onto browser DOM via
//! [`nve_backend_web_runtime`] with feature-gated app modules and `wasm_bindgen` entrypoints.

#[cfg(not(any(feature = "app-studio", feature = "app-kitchen-sink", feature = "app-issues")))]
compile_error!("nve-web-shell bundles at least one app: enable `app-studio`, `app-kitchen-sink`, and/or `app-issues`");

#[cfg(target_arch = "wasm32")]
#[global_allocator]
static ALLOC: talc::wasm::WasmDynamicTalc = talc::wasm::new_wasm_dynamic_allocator();

mod app_sessions;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod close_bridge_session_tests;
#[cfg(feature = "web-host-services")]
pub mod host;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod hydrate_tests;
#[cfg(all(test, feature = "dev", not(target_arch = "wasm32")))]
mod pairing_tests;
#[cfg(test)]
pub(crate) mod tests;
#[cfg(target_arch = "wasm32")]
pub mod wasm;

#[cfg(feature = "web-host-services")]
pub use host as host_services;
#[cfg(target_arch = "wasm32")]
pub(crate) use wasm::appearance as wasm_appearance;
#[cfg(all(target_arch = "wasm32", feature = "issues-probes"))]
pub use wasm::issues::probe as wasm_issues_probe;
#[cfg(all(target_arch = "wasm32", any(feature = "app-studio", feature = "app-kitchen-sink")))]
pub use wasm::island as wasm_island;
#[cfg(all(target_arch = "wasm32", feature = "app-issues"))]
pub use wasm::issues as wasm_issues;
#[cfg(all(target_arch = "wasm32", feature = "issues-probes"))]
pub use wasm::probes::{
    close_bridge as wasm_close_bridge_probe, dom as wasm_dom_probe, overlay as wasm_overlay_probe,
    tv as wasm_tv_probe,
};
#[cfg(all(target_arch = "wasm32", feature = "dev-probes"))]
pub use wasm::probes::semantic_style as wasm_probe;
#[cfg(target_arch = "wasm32")]
pub use wasm::shell as wasm_shell;

pub mod session {
    #[cfg(feature = "dev")]
    pub use nve_backend_web_runtime::HotReloadAction;
    pub use nve_backend_web_runtime::{AsyncPumpOutcome, WebAppSession, DEFAULT_SURFACE_ID};
    pub use crate::app_sessions::WebAppSessionExt;
}

#[cfg(feature = "app-issues")]
pub use nve_example_issues_client::register_web_systems as register_issues_web_systems;

#[cfg(feature = "dev")]
pub fn register_dev_web_systems(backend: &mut nve_backend_web::WebBackend) {
    nve_web_html_web::register_web_html_systems(backend.table_registry_mut());
    nve_accessibility_web::register_accessibility_web_tables(backend.table_registry_mut());
    nve_linking_web::register_linking_web_tables(backend.table_registry_mut());
    let _ = nve_shortcuts_web::install_shortcuts_web(backend);
    backend
        .register_table_system(nve_image_web::ImageWebSystem)
        .register_table_system(nve_canvas_web::CanvasWebSystem::new())
        .register_table_system(nve_motion_web::MotionWebSystem::new())
        .register_table_system(nve_svg_web::SvgWebSystem)
        .register_table_system(nve_blur_web::BlurWebSystem)
        .register_table_system(nve_video_web::VideoWebSystem::default())
        .register_table_system(nve_webview_web::WebViewWebSystem::default())
        .register_table_system(nve_camera_web::CameraWebSystem::new())
        .register_table_system(nve_date_text_web::DateTextWebSystem::new())
        .register_table_system(nve_text_input_web::TextInputWebSystem::new());
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| web_sys::console::error_1(&format!("[NVE Web Panic] {info}").into())));
}

pub use app_sessions::WebAppSessionExt;
#[cfg(feature = "web-host-services")]
pub use host_services::WebHostServices;
#[cfg(feature = "dev")]
pub use nve_backend_web_runtime::{HotReloadAction, PairClientMachine, PairClientState, PairInboundOutcome, PairedWebSession};
#[cfg(feature = "multi-window")]
pub use nve_backend_web_runtime::{PopupWindowError, PopupWindowSpec, WebMultiWindowHost, DEFAULT_WINDOW_SYNC_CHANNEL};
pub use nve_backend_web_runtime::{WebAppSession, DEFAULT_SURFACE_ID};
#[cfg(all(target_arch = "wasm32", feature = "dev"))]
pub use wasm_shell::NveWebHost;
#[cfg(target_arch = "wasm32")]
pub use nve_backend_web_runtime::SsrRenderResult;
#[cfg(all(target_arch = "wasm32", feature = "multi-window"))]
pub use nve_backend_web_runtime::{broadcast_window_commands, close_popup_window, open_popup_window, WebPopupController};
pub use nve_island::{CapturedInteraction, IslandHydrationScheduler, IslandSpec, IslandTrigger};
#[cfg(target_arch = "wasm32")]
pub use nve_island_web::ProgressiveIslandHost;
#[cfg(all(target_arch = "wasm32", feature = "issues-probes"))]
pub use wasm_dom_probe::{nve_probe_container_root_hydration, nve_probe_native_overlays};
#[cfg(all(target_arch = "wasm32", feature = "app-issues"))]
pub use wasm_issues::start_issues_app;
#[cfg(all(target_arch = "wasm32", feature = "issues-probes"))]
pub use wasm_issues_probe::{nve_probe_cross_origin_cors, nve_probe_fetch_transport};
#[cfg(all(target_arch = "wasm32", feature = "dev-probes"))]
pub use wasm_probe::run_semantic_style_hydration_probe;
#[cfg(target_arch = "wasm32")]
pub use wasm_shell::{active_shell_count, active_surface_ids, WebAppController};
#[cfg(all(target_arch = "wasm32", feature = "app-kitchen-sink"))]
pub use wasm_shell::{hydrate_kitchen_sink_app, hydrate_kitchen_sink_app_on_surface, render_kitchen_sink_ssr_bundle, start_kitchen_sink_app, start_kitchen_sink_app_on_surface};
#[cfg(all(target_arch = "wasm32", feature = "app-studio"))]
pub use wasm_shell::{hydrate_studio_workspace_app, hydrate_studio_workspace_app_on_surface, render_studio_ssr_bundle, render_studio_ssr_document, start_studio_workspace_app, start_studio_workspace_app_on_surface};
