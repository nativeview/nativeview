//! Opt-in DevTools provenance, shared DevTools UI kit, structured console plugin, and runtime
//! `view!` plugin runtime (`devtools` feature).

pub mod console_plugin;
pub mod kit;
mod mirror_view;
mod plugin;
mod theme_plugin;
mod trace;

pub use console_plugin::{
    console_devtools_plugin, devtools_console, ConsoleLevelCounts, ConsoleLogEntry,
    ConsoleLogLevel, DevToolsConsoleLog, DEFAULT_CONSOLE_CAPACITY,
};
pub use mirror_view::{PluginSurfaceMirrorHandle, PluginSurfaceView, PluginTestHost};
pub use plugin::{
    plugin_action, plugin_arg, plugin_arg_bool, plugin_arg_f32, plugin_arg_str, plugin_param,
    PluginUiContext, ViewDevToolsPlugin,
};
pub use theme_plugin::{
    theme_env_devtools_plugin, ThemeEnvDevToolsHandle, INSPECTED_SEMANTIC_COLORS,
};
pub use trace::{ComponentFrame, ComponentId, ComponentTrace};
