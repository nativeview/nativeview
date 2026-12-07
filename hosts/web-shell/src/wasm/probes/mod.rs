//! E2E probe modules gated behind `issues-probes` and `dev-probes`.

#[cfg(feature = "issues-probes")]
pub mod close_bridge;
#[cfg(feature = "issues-probes")]
pub mod dom;
#[cfg(feature = "issues-probes")]
pub mod overlay;
#[cfg(feature = "dev-probes")]
pub mod conformance;
#[cfg(feature = "dev-probes")]
pub use nativeview_canvas_web::parity as canvas_parity;
#[cfg(feature = "dev-probes")]
pub use nativeview_charts_web::parity as charts_parity;
#[cfg(feature = "dev-probes")]
pub mod native_component;
#[cfg(feature = "dev-probes")]
pub mod services;
#[cfg(feature = "dev-probes")]
pub mod semantic_style;
#[cfg(any(feature = "issues-probes", feature = "dev-probes"))]
pub mod tv;
