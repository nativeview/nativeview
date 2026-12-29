//! Browser `wasm32` surface lifecycle, controllers, pairing, popups, snapshots, and SSR bindings.

#[cfg(target_arch = "wasm32")]
pub mod api;
pub mod computed_color;
#[cfg(target_arch = "wasm32")]
pub mod controller;
#[cfg(target_arch = "wasm32")]
pub mod crash;
pub mod device_tier;
#[cfg(target_arch = "wasm32")]
pub mod drag;
#[cfg(all(target_arch = "wasm32", feature = "dev"))]
pub mod hotreload;
#[cfg(all(target_arch = "wasm32", feature = "dev"))]
pub mod pair;
#[cfg(all(target_arch = "wasm32", feature = "multi-window"))]
pub mod popup;
#[cfg(target_arch = "wasm32")]
pub(crate) mod pwa;
#[cfg(target_arch = "wasm32")]
pub(crate) mod registry;
#[cfg(target_arch = "wasm32")]
pub mod snapshot;
#[cfg(all(target_arch = "wasm32", feature = "ssr"))]
pub mod ssr;
#[cfg(target_arch = "wasm32")]
pub mod view_host;
#[cfg(target_arch = "wasm32")]
pub mod wake;
pub mod window_env;

/// Resolves an element's solid sRGB background through the browser's CSS cascade.
#[cfg(target_arch = "wasm32")]
pub fn computed_srgb_background(element: &web_sys::Element) -> Option<nativeview_store::Rgba> {
    let style = web_sys::window()?.get_computed_style(element).ok()??;
    computed_color::parse_computed_srgb(&style.get_property_value("background-color").ok()?)
}
