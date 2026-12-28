//! Opt-in DevTools provenance, shared DevTools UI kit, structured console plugin, and runtime
//! `view!` plugin runtime (`devtools` feature).

pub mod console_plugin;
pub mod kit;
mod mirror;
mod plugin;
mod theme_plugin;
mod trace;

pub use console_plugin::{
    ConsoleLevelCounts, ConsoleLogEntry, ConsoleLogLevel, DEFAULT_CONSOLE_CAPACITY,
    DevToolsConsoleLog, console_devtools_plugin, devtools_console,
};
pub use mirror::{PluginSurfaceMirrorHandle, PluginSurfaceView, PluginTestHost};
pub use plugin::{
    PluginUiContext, ViewDevToolsPlugin, dt_build_recorder_plugin, plugin_action, plugin_arg,
    plugin_arg_bool, plugin_arg_f32, plugin_arg_str, plugin_arg_str_opt, plugin_param,
};
pub use theme_plugin::{
    INSPECTED_SEMANTIC_COLORS, ThemeEnvDevToolsHandle, theme_env_devtools_plugin,
};
pub use trace::{ComponentFrame, ComponentId, ComponentTrace};
