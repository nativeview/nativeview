//! MCP tool definitions (JSON Schema) and argument-to-[`DevToolsRequest`] decoding for `nv mcp`.

use nativeview_engine::devtools::{DevToolsRequest, PluginValue, WireValue};
use serde_json::{json, Value};

use crate::debug::parse_pseudo_mask;

/// Returns the JSON array of MCP `tools/list` descriptors exposed by `nv mcp`.
pub(crate) fn tool_definitions() -> Value {
    json!([
        {
            "name": "nv_list_hosts",
            "description": "List live NativeView hosts (Skia, Web, TUI, mobile) currently connected to `nv dev`.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        },
        {
            "name": "nv_get_tree",
            "description": "Fetch the live element and #[component] tree with rects, warnings, and resolved Rust source locations.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "root": { "type": "integer", "description": "Optional subtree root NodeId." },
                    "max_depth": { "type": "integer", "description": "Optional max traversal depth (0 = unlimited)." },
                    "host": { "type": "string", "description": "Optional target host id." }
                }
            }
        },
        {
            "name": "nv_inspect_node",
            "description": "Inspect full box model, component stack, source origin, and all decoded tables/fields for one NodeId.",
            "inputSchema": {
                "type": "object",
                "required": ["node_id"],
                "properties": {
                    "node_id": { "type": "integer" },
                    "include_defaults": { "type": "boolean" },
                    "host": { "type": "string" }
                }
            }
        },
        {
            "name": "nv_hit_test",
            "description": "Hit-test logical surface coordinates (x, y) and return the deepest NodeId and component stack.",
            "inputSchema": {
                "type": "object",
                "required": ["x", "y"],
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "select": { "type": "boolean", "description": "Also pin the hit node in the host overlay." },
                    "host": { "type": "string" }
                }
            }
        },
        {
            "name": "nv_get_warnings",
            "description": "List live nodes with layout warnings (ZERO_SIZE, OVERFLOW_CLIP, OFFSCREEN).",
            "inputSchema": {
                "type": "object",
                "properties": { "host": { "type": "string" } }
            }
        },
        {
            "name": "nv_set_override",
            "description": "Apply a live ephemeral style/layout/text field override to a NodeId (reverted on reset or reload).",
            "inputSchema": {
                "type": "object",
                "required": ["node_id", "table", "field", "value"],
                "properties": {
                    "node_id": { "type": "integer" },
                    "table": { "type": "string", "description": "Canonical table name (e.g. nv.visual, nv.layout, nv.text)." },
                    "field": { "type": "string", "description": "Field name (e.g. background, padding_top, text)." },
                    "value": { "type": "string", "description": "Value parsed according to FieldDesc (e.g. #ff0055, 16px, true)." },
                    "host": { "type": "string" }
                }
            }
        },
        {
            "name": "nv_reset_overrides",
            "description": "Revert ephemeral DevTools overrides for one NodeId or all nodes (when node_id is omitted).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "node_id": { "type": "integer" },
                    "host": { "type": "string" }
                }
            }
        },
        {
            "name": "nv_set_forced_pseudo",
            "description": "Force pseudo-states on a NodeId (hover|active|focus|focus-visible|disabled|none).",
            "inputSchema": {
                "type": "object",
                "required": ["node_id", "states"],
                "properties": {
                    "node_id": { "type": "integer" },
                    "states": { "type": "string" },
                    "host": { "type": "string" }
                }
            }
        },
        {
            "name": "nv_get_reactivity",
            "description": "Inspect the live Signal -> Memo -> Effect -> Node causality graph and recent reactive flushes.",
            "inputSchema": {
                "type": "object",
                "properties": { "host": { "type": "string" } }
            }
        },
        {
            "name": "nv_get_a11y_audit",
            "description": "Inspect the live semantic Accessibility tree and automated WCAG 2.x audit findings (contrast, missing names, touch target size, heading skips).",
            "inputSchema": {
                "type": "object",
                "properties": { "host": { "type": "string" } }
            }
        },
        {
            "name": "nv_get_timeline",
            "description": "Inspect animation playback state, active motion tracks, and recent recomposition flush durations.",
            "inputSchema": {
                "type": "object",
                "properties": { "host": { "type": "string" } }
            }
        },
        {
            "name": "nv_set_time_control",
            "description": "Pause/resume animations, set slow-motion time_scale, or step-scrub forward by step_ms milliseconds.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "paused": { "type": "boolean" },
                    "time_scale": { "type": "number" },
                    "step_ms": { "type": "number" },
                    "host": { "type": "string" }
                }
            }
        },
        {
            "name": "nv_list_plugins",
            "description": "List all runtime-registered DevTools plugins (e.g. router, query, theme, storage, or custom app plugins) and their callable actions.",
            "inputSchema": {
                "type": "object",
                "properties": { "host": { "type": "string" } }
            }
        },
        {
            "name": "nv_plugin_snapshot",
            "description": "Fetch a structured state snapshot from a runtime-registered DevTools plugin.",
            "inputSchema": {
                "type": "object",
                "required": ["plugin_id"],
                "properties": {
                    "plugin_id": { "type": "string" },
                    "host": { "type": "string" }
                }
            }
        },
        {
            "name": "nv_plugin_invoke",
            "description": "Invoke a named action with typed arguments on a runtime-registered DevTools plugin.",
            "inputSchema": {
                "type": "object",
                "required": ["plugin_id", "action"],
                "properties": {
                    "plugin_id": { "type": "string" },
                    "action": { "type": "string" },
                    "args": { "type": "object", "description": "Key-value map of action arguments." },
                    "host": { "type": "string" }
                }
            }
        },
        {
            "name": "nv_export_bundle",
            "description": "Export a unified JSON diagnostic bundle combining tree, layout warnings, reactivity graph, a11y audit, timeline, and snapshots from every registered DevTools plugin.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "out": { "type": "string", "description": "Optional file path to write the diagnostic bundle JSON." },
                    "host": { "type": "string" }
                }
            }
        }
    ])
}

/// Decoded MCP tool invocation mapped onto either `ListHosts`, `ExportBundle`, or a [`DevToolsRequest`].
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum DecodedToolCall {
    ListHosts,
    ExportBundle {
        host: Option<String>,
        out: Option<std::path::PathBuf>,
    },
    Debug {
        host: Option<String>,
        request: DevToolsRequest,
    },
}

/// Parses an MCP `tools/call` `(name, arguments)` pair into a [`DecodedToolCall`].
pub(crate) fn decode_tool_call(name: &str, args: &Value) -> Result<DecodedToolCall, String> {
    let host = args
        .get("host")
        .and_then(Value::as_str)
        .map(str::to_owned);

    if name == "nv_list_hosts" {
        return Ok(DecodedToolCall::ListHosts);
    }
    if name == "nv_export_bundle" {
        let out = args
            .get("out")
            .and_then(Value::as_str)
            .map(std::path::PathBuf::from);
        return Ok(DecodedToolCall::ExportBundle { host, out });
    }

    let request = match name {
        "nv_get_tree" => DevToolsRequest::GetTree {
            root: args.get("root").and_then(Value::as_u64).map(|v| v as u32),
            max_depth: args
                .get("max_depth")
                .and_then(Value::as_u64)
                .unwrap_or(0) as u16,
        },
        "nv_inspect_node" => DevToolsRequest::GetNodeDetail {
            node_id: req_u32(args, "node_id")?,
            include_defaults: args
                .get("include_defaults")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        },
        "nv_hit_test" => DevToolsRequest::HitTest {
            x: req_f32(args, "x")?,
            y: req_f32(args, "y")?,
            select: args.get("select").and_then(Value::as_bool).unwrap_or(false),
        },
        "nv_get_warnings" => DevToolsRequest::GetWarnings,
        "nv_set_override" => DevToolsRequest::SetFieldOverride {
            node_id: req_u32(args, "node_id")?,
            table: req_str(args, "table")?.to_owned(),
            field: req_str(args, "field")?.to_owned(),
            value: WireValue::None,
            raw_text: Some(req_str(args, "value")?.to_owned()),
        },
        "nv_reset_overrides" => DevToolsRequest::ResetOverrides {
            node_id: args.get("node_id").and_then(Value::as_u64).map(|v| v as u32),
        },
        "nv_set_forced_pseudo" => DevToolsRequest::SetForcedPseudo {
            node_id: req_u32(args, "node_id")?,
            pseudo_mask: parse_pseudo_mask(req_str(args, "states")?)?,
        },
        "nv_get_reactivity" => DevToolsRequest::GetReactivityGraph,
        "nv_get_a11y_audit" => DevToolsRequest::GetA11yAudit,
        "nv_get_timeline" => DevToolsRequest::GetTimeline,
        "nv_set_time_control" => DevToolsRequest::SetTimeControl {
            paused: args.get("paused").and_then(Value::as_bool),
            time_scale: args.get("time_scale").and_then(Value::as_f64).map(|v| v as f32),
            step_ms: args.get("step_ms").and_then(Value::as_f64).map(|v| v as f32),
        },
        "nv_list_plugins" => DevToolsRequest::ListPlugins,
        "nv_plugin_snapshot" => DevToolsRequest::GetPluginSnapshot {
            plugin_id: req_str(args, "plugin_id")?.to_owned(),
        },
        "nv_plugin_invoke" => DevToolsRequest::InvokePluginAction {
            plugin_id: req_str(args, "plugin_id")?.to_owned(),
            action: req_str(args, "action")?.to_owned(),
            args: args
                .get("args")
                .and_then(Value::as_object)
                .map(|obj| {
                    obj.iter()
                        .map(|(k, v)| (k.clone(), json_to_plugin_value(v)))
                        .collect()
                })
                .unwrap_or_default(),
        },
        other => return Err(format!("unknown MCP tool `{other}`")),
    };

    Ok(DecodedToolCall::Debug { host, request })
}

fn req_u32(args: &Value, key: &str) -> Result<u32, String> {
    args.get(key)
        .and_then(Value::as_u64)
        .and_then(|v| u32::try_from(v).ok())
        .ok_or_else(|| format!("missing or invalid integer argument `{key}`"))
}

fn req_f32(args: &Value, key: &str) -> Result<f32, String> {
    args.get(key)
        .and_then(Value::as_f64)
        .map(|v| v as f32)
        .ok_or_else(|| format!("missing or invalid number argument `{key}`"))
}

fn req_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("missing or invalid string argument `{key}`"))
}

fn json_to_plugin_value(v: &Value) -> PluginValue {
    match v {
        Value::Null => PluginValue::Null,
        Value::Bool(b) => PluginValue::Bool(*b),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                PluginValue::Int(i)
            } else {
                PluginValue::Float(n.as_f64().unwrap_or(0.0))
            }
        }
        Value::String(s) => PluginValue::Str(s.clone()),
        Value::Array(arr) => PluginValue::List(arr.iter().map(json_to_plugin_value).collect()),
        Value::Object(map) => PluginValue::Map(
            map.iter()
                .map(|(k, val)| (k.clone(), json_to_plugin_value(val)))
                .collect(),
        ),
    }
}
