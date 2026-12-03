//! Web WASM shell mounting NVE apps onto browser DOM with live interactive events and SSR
//! hydration. Cargo features select what a bundle contains (see `Cargo.toml`): one app per
//! production bundle (`app-studio` / `app-kitchen-sink`), plus `dev` (binary `NVE_HOT_PATCH` hot reload,
//! `NveWireFrame` pairing) and `multi-window` (popups + `WindowManager` window sync).

#[cfg(not(any(feature = "app-studio", feature = "app-kitchen-sink", feature = "app-issues")))]
compile_error!(
    "nve-web-shell bundles at least one app: enable `app-studio`, `app-kitchen-sink`, and/or `app-issues`"
);

#[cfg(target_arch = "wasm32")]
#[global_allocator]
static ALLOC: talc::wasm::WasmDynamicTalc = talc::wasm::new_wasm_dynamic_allocator();

#[cfg(feature = "web-host-services")]
pub mod host;
pub mod hydrate;
#[cfg(feature = "multi-window")]
pub mod multi_window;
#[cfg(feature = "dev")]
pub mod pairing;
pub mod session;
/// The issues family's web plugin set, exactly as the browser shell boots it (its SSR server's
/// `issues_web_backend` must register the same tables).
#[cfg(feature = "app-issues")]
pub use nve_example_issues_client::register_web_systems as register_issues_web_systems;
#[cfg(test)]
pub(crate) mod tests;
#[cfg(any(
    all(test, not(target_arch = "wasm32")),
    all(target_arch = "wasm32", feature = "app-issues")
))]
pub(crate) mod query_stream_state;
#[cfg(any(
    all(test, not(target_arch = "wasm32")),
    target_arch = "wasm32"
))]
pub(crate) mod wake;
#[cfg(target_arch = "wasm32")]
pub mod wasm;

#[cfg(feature = "web-host-services")]
pub use host::WebHostServices;
pub use hydrate::{CapturedInteraction, IslandHydrationScheduler, IslandSpec, IslandTrigger};

/// Plugin set for dev sessions rendering arbitrary remote apps (pairing, probes). App sessions
/// register their family's shared set (`SessionApp::register_web_systems`).
#[cfg(feature = "dev")]
pub fn register_dev_web_systems(backend: &mut nve_backend_web::WebBackend) {
    nve_web_html_web::register_web_html_systems(backend.table_registry_mut());
    backend
        .register_table_system(nve_canvas_web::CanvasWebSystem::new())
        .register_table_system(nve_motion_web::MotionWebSystem::new())
        .register_table_system(nve_svg_web::SvgWebSystem)
        .register_table_system(nve_blur_web::BlurWebSystem)
        .register_table_system(nve_video_web::VideoWebSystem::default())
        .register_table_system(nve_webview_web::WebViewWebSystem::default())
        .register_table_system(nve_camera_web::CameraWebSystem::new())
        .register_table_system(nve_date_text_web::DateTextWebSystem::new());
}
#[cfg(feature = "multi-window")]
pub use multi_window::{
    PopupWindowError, PopupWindowSpec, WebMultiWindowHost, DEFAULT_WINDOW_SYNC_CHANNEL,
};
#[cfg(feature = "dev")]
pub use pairing::{
    PairClientMachine, PairClientState, PairInboundOutcome, PairedWebSession,
};
#[cfg(feature = "dev")]
pub use session::HotReloadAction;
pub use session::{WebAppSession, DEFAULT_SURFACE_ID};
#[cfg(target_arch = "wasm32")]
pub use wasm::api::{active_shell_count, active_surface_ids, WebAppController};
#[cfg(all(target_arch = "wasm32", feature = "app-kitchen-sink"))]
pub use wasm::api::{start_kitchen_sink_app, start_kitchen_sink_app_on_surface};
#[cfg(all(target_arch = "wasm32", feature = "app-studio"))]
pub use wasm::api::{start_studio_workspace_app, start_studio_workspace_app_on_surface};
#[cfg(all(target_arch = "wasm32", feature = "app-issues"))]
pub use wasm::issues::start_issues_app;
#[cfg(all(target_arch = "wasm32", feature = "issues-probes"))]
pub use wasm::probes::dom::{nve_probe_container_root_hydration, nve_probe_native_overlays};
#[cfg(all(target_arch = "wasm32", feature = "issues-probes"))]
pub use wasm::issues::{nve_probe_cross_origin_cors, nve_probe_fetch_transport};
#[cfg(target_arch = "wasm32")]
pub use wasm::hydrate::{ProgressiveIslandHost, SsrRenderResult};
#[cfg(all(target_arch = "wasm32", feature = "app-kitchen-sink"))]
pub use wasm::hydrate::{
    hydrate_kitchen_sink_app, hydrate_kitchen_sink_app_on_surface, render_kitchen_sink_ssr_bundle,
};
#[cfg(all(target_arch = "wasm32", feature = "app-studio"))]
pub use wasm::hydrate::{
    hydrate_studio_workspace_app, hydrate_studio_workspace_app_on_surface,
    render_studio_ssr_bundle, render_studio_ssr_document,
};
#[cfg(all(target_arch = "wasm32", feature = "dev"))]
pub use wasm::dev::pair::NveWebHost;
#[cfg(all(target_arch = "wasm32", feature = "multi-window"))]
pub use wasm::popup::{
    broadcast_window_commands, close_popup_window, open_popup_window, WebPopupController,
};
#[cfg(all(target_arch = "wasm32", feature = "dev"))]
pub use wasm::probes::semantic_style::run_semantic_style_hydration_probe;
