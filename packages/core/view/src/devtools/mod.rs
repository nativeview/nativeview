//! Opt-in DevTools provenance, shared DevTools UI kit, and runtime `view!` plugin runtime
//! (`devtools` feature).

pub mod kit;
mod mirror_view;
mod plugin;
mod theme_plugin;
mod trace;

pub use mirror_view::PluginSurfaceView;
pub use plugin::{
    plugin_action, plugin_arg, plugin_arg_bool, plugin_arg_f32, plugin_arg_str, plugin_param,
    PluginUiContext, ViewDevToolsPlugin,
};
pub use theme_plugin::{
    theme_env_devtools_plugin, ThemeEnvDevToolsHandle, INSPECTED_SEMANTIC_COLORS,
};
pub use trace::{ComponentFrame, ComponentId, ComponentTrace};
