//! Browser `wasm32` surface lifecycle, controllers, pairing, popups, snapshots, and SSR bindings.

#[cfg(target_arch = "wasm32")]
pub mod api;
pub mod color_scheme;
#[cfg(target_arch = "wasm32")]
pub mod controller;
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
pub(crate) mod registry;
pub mod safe_area;
#[cfg(target_arch = "wasm32")]
pub mod snapshot;
#[cfg(all(target_arch = "wasm32", feature = "ssr"))]
pub mod ssr;
#[cfg(target_arch = "wasm32")]
pub(crate) mod view_host;
#[cfg(target_arch = "wasm32")]
pub mod wake;
