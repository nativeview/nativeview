//! Opt-in DevTools provenance, shared DevTools UI kit, and runtime `view!` plugin runtime
//! (`devtools` feature).

pub mod kit;
mod mirror_view;
mod plugin;
mod trace;

pub use mirror_view::PluginSurfaceView;
pub use plugin::{PluginUiContext, ViewDevToolsPlugin};
pub use trace::{ComponentFrame, ComponentId, ComponentTrace};
