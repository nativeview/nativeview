//! `nv debug plugin`: plugins that an app registers in its DevTools.

use clap::Subcommand;
use nativeview_engine::devtools::{DevToolsRequest, PluginValue};

#[derive(Subcommand, Debug, Clone)]
pub(crate) enum PluginCliAction {
    /// List all runtime-registered DevTools plugins and their actions.
    List,
    /// Fetch a plugin's structured headless snapshot.
    Snapshot {
        /// Plugin identifier (e.g. `nv.router`, `nv.theme`).
        plugin_id: String,
    },
    /// Invoke a named action on a registered DevTools plugin.
    Invoke {
        /// Plugin identifier.
        plugin_id: String,
        /// Action name declared by the plugin.
        action: String,
        /// Optional `key=value` arguments (repeatable).
        #[arg(long = "arg")]
        args: Vec<String>,
    },
}

impl PluginCliAction {
    pub(super) fn request(&self) -> Result<DevToolsRequest, String> {
        Ok(match self {
            Self::List => DevToolsRequest::ListPlugins,
            Self::Snapshot { plugin_id } => DevToolsRequest::GetPluginSnapshot { plugin_id: plugin_id.clone() },
            Self::Invoke { plugin_id, action, args } => {
                let argument = |item: &String| {
                    let (key, value) = item
                        .split_once('=')
                        .ok_or_else(|| format!("expected `--arg key=value`, got `{item}`"))?;
                    Ok((key.to_owned(), PluginValue::parse_loose(value)))
                };
                DevToolsRequest::InvokePluginAction {
                    plugin_id: plugin_id.clone(),
                    action: action.clone(),
                    args: args.iter().map(argument).collect::<Result<_, String>>()?,
                }
            }
        })
    }
}
