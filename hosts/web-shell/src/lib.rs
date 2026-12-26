//! App-agnostic Web WASM host composition (`nativeview-web-shell`) mounting registered NV apps
//! onto browser DOM via [`nativeview_backend_web_runtime`] and [`registry::WebAppDescriptor`].

#[cfg(target_arch = "wasm32")]
#[global_allocator]
static ALLOC: talc::wasm::WasmDynamicTalc = talc::wasm::new_wasm_dynamic_allocator();

mod app_sessions;
pub mod apps;
#[cfg(all(test, feature = "ssr", not(target_arch = "wasm32")))]
mod close_bridge_session_tests;
#[cfg(feature = "host-hybrid-web")]
pub mod host;
#[cfg(all(test, feature = "dev", not(target_arch = "wasm32")))]
mod pairing_tests;
pub mod registry;
#[cfg(test)]
pub(crate) mod tests;
#[cfg(target_arch = "wasm32")]
pub mod wasm;

#[cfg(feature = "host-hybrid-web")]
pub use host as host_services;
#[cfg(target_arch = "wasm32")]
pub(crate) use wasm::appearance as wasm_appearance;
#[cfg(target_arch = "wasm32")]
pub use wasm::island as wasm_island;
#[cfg(all(target_arch = "wasm32", feature = "app-issues"))]
pub use wasm::issues as wasm_issues;
#[cfg(target_arch = "wasm32")]
pub use wasm::shell as wasm_shell;

pub mod session {
    #[cfg(feature = "dev")]
    pub use nativeview_backend_web_runtime::HotReloadAction;
    pub use nativeview_backend_web_runtime::{AsyncPumpOutcome, WebAppSession, DEFAULT_SURFACE_ID};
    pub use crate::app_sessions::WebAppSessionExt;
    #[cfg(feature = "app-kitchen-sink")]
    pub use crate::apps::kitchen_sink::KitchenSinkWebAppSessionExt;
    #[cfg(feature = "app-studio")]
    pub use crate::apps::studio::StudioWebAppSessionExt;
}

/// Installs the shell's input systems on `backend`: `nv.shortcuts` (synchronous `preventDefault`)
/// and `nv.gesture` (touch-action, pointer / trackpad gestures).
pub fn install_input_systems(backend: &mut nativeview_backend_web::WebBackend) {
    let _ = nativeview_shortcuts_web::install_shortcuts_web(backend);
    let _ = nativeview_gestures_web::install_gestures_web(backend);
}

#[cfg(feature = "app-issues")]
pub use nativeview_example_issues_client::register_web_systems as register_issues_web_systems;

#[cfg(feature = "dev")]
pub fn register_dev_web_systems(backend: &mut nativeview_backend_web::WebBackend) {
    let reg = backend.table_registry_mut();
    nativeview_adaptive_paint_web::register(reg);
    nativeview_paint_effects_web::register_paint_effects_web(reg);
    nativeview_web_html_web::register_web_html_systems(reg); nativeview_accessibility_web::register_accessibility_web_tables(reg); nativeview_linking_web::register_linking_web_tables(reg);
    nativeview_button_web::register(reg); nativeview_checkbox_web::register(reg); nativeview_color_picker_web::register(reg); nativeview_context_menu_web::register(reg); nativeview_date_picker_web::register(reg); nativeview_segmented_control_web::register(reg); nativeview_select_web::register(reg); nativeview_slider_web::register(reg); nativeview_stepper_web::register(reg); nativeview_time_picker_web::register(reg); nativeview_toggle_web::register(reg); nativeview_progress_web::register(reg);
    install_input_systems(backend);
    backend.register_table_system(nativeview_image_web::ImageWebSystem::new()).register_table_system(nativeview_canvas_web::CanvasWebSystem::new()).register_table_system(nativeview_motion_web::MotionWebSystem::new()).register_table_system(nativeview_svg_web::SvgWebSystem).register_table_system(nativeview_glass_web::GlassWebSystem).register_table_system(nativeview_lottie_web::LottieWebSystem::new()).register_table_system(nativeview_particles_web::ParticlesWebSystem::new()).register_table_system(nativeview_video_web::VideoWebSystem).register_table_system(nativeview_webview_web::WebViewWebSystem).register_table_system(nativeview_camera_web::CameraWebSystem::new()).register_table_system(nativeview_date_text_web::DateTextWebSystem::new()).register_table_system(nativeview_text_input_web::TextInputWebSystem::new()).register_table_system(nativeview_haptics_web::HapticWebSystem::new());
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| web_sys::console::error_1(&format!("[NV Web Panic] {info}").into())));
    #[cfg(feature = "dev-probes")]
    host::probe_hooks::register_host_services_probe_hooks();
}

pub use app_sessions::WebAppSessionExt;
#[cfg(feature = "app-kitchen-sink")]
pub use apps::kitchen_sink::KitchenSinkWebAppSessionExt;
#[cfg(feature = "app-studio")]
pub use apps::studio::StudioWebAppSessionExt;
#[cfg(feature = "host-hybrid-web")]
pub use host_services::WebHostServices;
#[cfg(feature = "dev")]
pub use nativeview_backend_web_runtime::{HotReloadAction, PairClientMachine, PairClientState, PairInboundOutcome, PairedWebSession};
#[cfg(feature = "multi-window")]
pub use nativeview_backend_web_runtime::{PopupWindowError, PopupWindowSpec, WebMultiWindowHost, DEFAULT_WINDOW_SYNC_CHANNEL};
pub use nativeview_backend_web_runtime::{WebAppSession, DEFAULT_SURFACE_ID};
pub use registry::{find_app, register_web_app, registered_apps, registered_apps_json, schema_version_for_slug, WebAppDescriptor};
#[cfg(all(target_arch = "wasm32", feature = "dev"))]
pub use wasm::devtools::{mount_devtools_dock, WebDevToolsController};
#[cfg(all(target_arch = "wasm32", feature = "dev"))]
pub use wasm_shell::NvWebHost;
#[cfg(all(target_arch = "wasm32", feature = "ssr"))]
pub use nativeview_backend_web_runtime::SsrRenderResult;
#[cfg(all(target_arch = "wasm32", feature = "multi-window"))]
pub use nativeview_backend_web_runtime::{broadcast_window_commands, close_popup_window, open_popup_window, WebPopupController};
#[cfg(all(target_arch = "wasm32", feature = "app-issues"))]
pub use wasm_issues::start_issues_app;
#[cfg(all(target_arch = "wasm32", feature = "issues-probes"))]
pub use nativeview_example_issues_client::wasm_probe::{
    nv_probe_cross_origin_cors, nv_probe_fetch_transport,
};
#[cfg(all(target_arch = "wasm32", any(feature = "issues-probes", feature = "dev-probes")))]
pub use nativeview_web_probes::*;
#[cfg(target_arch = "wasm32")]
pub use wasm_shell::{
    active_shell_count, active_surface_ids, registered_web_apps, start_web_app,
    start_web_app_on_surface, WebAppController,
};
#[cfg(all(target_arch = "wasm32", feature = "hydrate"))]
pub use wasm_shell::{hydrate_web_app, hydrate_web_app_on_surface};
#[cfg(all(target_arch = "wasm32", feature = "ssr"))]
pub use wasm_shell::{render_web_app_ssr_bundle, render_web_app_ssr_document};
#[cfg(all(target_arch = "wasm32", feature = "app-kitchen-sink"))]
pub use apps::kitchen_sink::wasm_exports::{
    start_kitchen_sink_app, start_kitchen_sink_app_on_surface,
};
#[cfg(all(target_arch = "wasm32", feature = "hydrate", feature = "app-kitchen-sink"))]
pub use apps::kitchen_sink::wasm_exports::{
    hydrate_kitchen_sink_app, hydrate_kitchen_sink_app_on_surface,
};
#[cfg(all(target_arch = "wasm32", feature = "ssr", feature = "app-kitchen-sink"))]
pub use apps::kitchen_sink::wasm_exports::render_kitchen_sink_ssr_bundle;
#[cfg(all(target_arch = "wasm32", feature = "app-studio"))]
pub use apps::studio::wasm_exports::{
    start_studio_workspace_app, start_studio_workspace_app_on_surface,
};
#[cfg(all(target_arch = "wasm32", feature = "hydrate", feature = "app-studio"))]
pub use apps::studio::wasm_exports::{
    hydrate_studio_workspace_app, hydrate_studio_workspace_app_on_surface,
};
#[cfg(all(target_arch = "wasm32", feature = "ssr", feature = "app-studio"))]
pub use apps::studio::wasm_exports::{render_studio_ssr_bundle, render_studio_ssr_document};
