//! Opt-in browser `wasm32` E2E probe harnesses for `hosts/web-shell` (`dev-probes` and
//! `issues-probes`). Compiles as an empty `rlib` on native targets.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#[cfg(all(target_arch = "wasm32", feature = "issues-probes"))]
pub(crate) fn register_ui_web_systems(registry: &mut nativeview_backend_web::WebTableRegistry) {
    nativeview_web_html_web::register_web_html_systems(registry);
    nativeview_accessibility_web::register_accessibility_web_tables(registry);
    nativeview_linking_web::register_linking_web_tables(registry);
    registry.register(nativeview_image_web::ImageWebSystem::new());
    registry.register(nativeview_text_input_web::TextInputWebSystem::new());
}

#[cfg(all(target_arch = "wasm32", feature = "issues-probes"))]
pub mod close_bridge;
#[cfg(all(target_arch = "wasm32", feature = "issues-probes"))]
pub mod dom;
#[cfg(all(target_arch = "wasm32", feature = "issues-probes"))]
pub mod overlay;

#[cfg(all(target_arch = "wasm32", feature = "dev-probes"))]
pub mod conformance;
#[cfg(all(target_arch = "wasm32", feature = "dev-probes"))]
pub mod filesystem;
#[cfg(all(target_arch = "wasm32", feature = "dev-probes"))]
pub mod gesture_claims;
#[cfg(all(target_arch = "wasm32", feature = "dev-probes"))]
pub mod gestures;
#[cfg(all(target_arch = "wasm32", feature = "dev-probes"))]
pub mod native_component;
#[cfg(all(target_arch = "wasm32", feature = "dev-probes"))]
pub mod parity;
#[cfg(all(target_arch = "wasm32", feature = "dev-probes"))]
pub mod semantic_style;
#[cfg(all(target_arch = "wasm32", feature = "dev-probes"))]
pub mod services;

#[cfg(all(target_arch = "wasm32", any(feature = "issues-probes", feature = "dev-probes")))]
pub mod tv;

#[cfg(all(target_arch = "wasm32", feature = "issues-probes"))]
pub use close_bridge::{
    nv_probe_close_bridge_arm, nv_probe_close_bridge_check, nv_probe_close_bridge_finish,
};
#[cfg(all(target_arch = "wasm32", feature = "issues-probes"))]
pub use dom::{
    nv_probe_container_root_hydration, nv_probe_native_overlays, nv_probe_select_hydration,
};
#[cfg(all(target_arch = "wasm32", feature = "issues-probes"))]
pub use overlay::{
    nv_probe_dialog_after_backdrop_click, nv_probe_dialog_mount,
    nv_probe_dialog_synthetic_backdrop, nv_probe_dialog_unmount,
};
#[cfg(all(target_arch = "wasm32", feature = "dev-probes"))]
pub use conformance::{nv_conformance_parse_aria_role, NvWebConformanceProbe};
#[cfg(all(target_arch = "wasm32", feature = "dev-probes"))]
pub use filesystem::host_services_filesystem;
#[cfg(all(target_arch = "wasm32", feature = "dev-probes"))]
pub use gesture_claims::{
    nv_probe_gesture_claims_mount, nv_probe_gesture_claims_take, nv_probe_gesture_claims_unmount,
};
#[cfg(all(target_arch = "wasm32", feature = "dev-probes"))]
pub use gestures::{
    nv_probe_gestures_drain, nv_probe_gestures_mount, nv_probe_gestures_remove_card,
    nv_probe_gestures_set_rows, nv_probe_gestures_unmount,
};
#[cfg(all(target_arch = "wasm32", feature = "dev-probes"))]
pub use native_component::NvNativeComponentWebProbe;
#[cfg(all(target_arch = "wasm32", feature = "dev-probes"))]
pub use parity::{
    nv_probe_canvas_parity_mount, nv_probe_canvas_parity_unmount, nv_probe_canvas_parity_verify,
    nv_probe_charts_parity_mount, nv_probe_charts_parity_unmount, nv_probe_charts_parity_verify,
};
#[cfg(all(target_arch = "wasm32", feature = "dev-probes"))]
pub use semantic_style::{
    panic_probe, run_hostile_frame_probe, run_semantic_style_hydration_probe, Track2aProbe,
};
#[cfg(all(target_arch = "wasm32", feature = "dev-probes"))]
pub use services::{
    canvas_dpr_watcher_counts, host_services_clipboard, host_services_delivered_theme,
    host_services_linking, host_services_slab_counts, register_host_services_probe_hooks,
    HostServicesProbeHooks,
};
#[cfg(all(target_arch = "wasm32", any(feature = "issues-probes", feature = "dev-probes")))]
pub use tv::{nv_probe_tv_mount, nv_probe_tv_reentrancy, nv_probe_tv_unmount};
