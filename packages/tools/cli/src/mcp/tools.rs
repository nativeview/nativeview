//! MCP tool definitions (JSON Schema) and argument-to-[`DevToolsRequest`] decoding for `nv mcp`.

use nativeview_engine::devtools::{
    ComponentQuery, DevToolsRequest, PluginValue, SourceChange, SourceEdit, SourceRequest,
    WireValue,
};
use serde_json::{Value, json};

use crate::debug::parse_pseudo_mask;
use crate::source::{parse_component_query, parse_place};

/// Returns the JSON array of MCP `tools/list` descriptors exposed by `nv mcp`.
pub(crate) fn tool_definitions() -> Value {
    let mut defs = json!([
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
            "name": "nv_edit_source",
            "description": "Change the source of the running app at one place and save the file. Every use of the component shows it at once; what only the compiler can do is built. Give exactly one of: add_classes/remove_classes, text, input+value, argument+value, remove_input, new_variant.",
            "inputSchema": {
                "type": "object",
                "required": ["place"],
                "properties": {
                    "place": { "type": "string", "description": "FILE:LINE:COLUMN where the class string, element, component, or builder call stands in the file now. nv_inspect_node gives the places of a node, with `now` when code moved since the build." },
                    "remove_classes": { "type": "array", "items": { "type": "string" }, "description": "Classes to take out of the class string at the place." },
                    "add_classes": { "type": "array", "items": { "type": "string" }, "description": "Classes to add. The first one takes the place of the first removed one, and so on." },
                    "text": { "type": "string", "description": "New text of the string or Text(..) at the place." },
                    "input": { "type": "string", "description": "Named input of the element or component at the place. Needs `value`." },
                    "argument": { "type": "integer", "description": "Number of an argument, from 0, such as 0 in padding(4.0). Needs `value`." },
                    "value": { "type": "string", "description": "New value, a Rust expression." },
                    "remove_input": { "type": "string", "description": "Named input to take away, so it has its default again." },
                    "new_variant": { "type": "string", "description": "PascalCase name of a new variant (e.g. `Compact`) to derive or add on the component at `place`, switching the call site and rebuilding." },
                    "preview": { "type": "boolean", "description": "Show the change without saving it, until the next edit or nv_end_preview." }
                }
            }
        },
        {
            "name": "nv_end_preview",
            "description": "Show what is saved again after nv_edit_source with `preview`.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "nv_undo_source_edit",
            "description": "Take the last change of nv_edit_source or of the DevTools back, byte for byte. With `redo`, make it again.",
            "inputSchema": {
                "type": "object",
                "properties": { "redo": { "type": "boolean" } }
            }
        },
        {
            "name": "nv_get_component",
            "description": "Inspect a #[component] definition: props (name, type, default, required), associated recipe! (name, slots, axes with enum name, cases, default), all call sites across the project, and styles shared across variants.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Component name (e.g. `KpiCard`). Give either `name` or `place`." },
                    "place": { "type": "string", "description": "FILE:LINE:COLUMN of the component definition, a call site, or a node inside its body. Give either `name` or `place`." }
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
    ]);
    if let Value::Array(arr) = &mut defs {
        arr.extend(super::structure::structural_tool_definitions());
    }
    defs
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
        request: Box<DevToolsRequest>,
    },
}

/// Parses an MCP `tools/call` `(name, arguments)` pair into a [`DecodedToolCall`].
pub(crate) fn decode_tool_call(name: &str, args: &Value) -> Result<DecodedToolCall, String> {
    let host = args.get("host").and_then(Value::as_str).map(str::to_owned);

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
    if let Some(res) = super::structure::decode_structural_tool_call(name, args) {
        return Ok(DecodedToolCall::Debug {
            host: None,
            request: Box::new(res?),
        });
    }

    let request = match name {
        "nv_get_tree" => DevToolsRequest::GetTree {
            root: args.get("root").and_then(Value::as_u64).map(|v| v as u32),
            max_depth: args.get("max_depth").and_then(Value::as_u64).unwrap_or(0) as u16,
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
            node_id: args
                .get("node_id")
                .and_then(Value::as_u64)
                .map(|v| v as u32),
        },
        "nv_edit_source" => {
            let edit = SourceEdit {
                place: parse_place(req_str(args, "place")?)?,
                change: decode_change(args)?,
                component: None,
            };
            let preview = args
                .get("preview")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            DevToolsRequest::Source(if preview {
                SourceRequest::preview(edit)
            } else {
                SourceRequest::edit(edit)
            })
        }
        "nv_end_preview" => DevToolsRequest::Source(SourceRequest::EndPreview),
        "nv_undo_source_edit" => {
            let redo = args.get("redo").and_then(Value::as_bool).unwrap_or(false);
            DevToolsRequest::Source(if redo {
                SourceRequest::Redo
            } else {
                SourceRequest::Undo
            })
        }
        "nv_get_component" => {
            let query = if let Some(place) = args.get("place").and_then(Value::as_str) {
                ComponentQuery::Place(parse_place(place)?)
            } else if let Some(name) = args.get("name").and_then(Value::as_str) {
                parse_component_query(name)?
            } else {
                return Err("`nv_get_component` requires either `name` or `place`".to_owned());
            };
            DevToolsRequest::Source(SourceRequest::Component(query))
        }
        "nv_set_forced_pseudo" => DevToolsRequest::SetForcedPseudo {
            node_id: req_u32(args, "node_id")?,
            pseudo_mask: parse_pseudo_mask(req_str(args, "states")?)?,
        },
        "nv_get_reactivity" => DevToolsRequest::GetReactivityGraph,
        "nv_get_a11y_audit" => DevToolsRequest::GetA11yAudit,
        "nv_get_timeline" => DevToolsRequest::GetTimeline,
        "nv_set_time_control" => DevToolsRequest::SetTimeControl {
            paused: args.get("paused").and_then(Value::as_bool),
            time_scale: args
                .get("time_scale")
                .and_then(Value::as_f64)
                .map(|v| v as f32),
            step_ms: args
                .get("step_ms")
                .and_then(Value::as_f64)
                .map(|v| v as f32),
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

    Ok(DecodedToolCall::Debug {
        host,
        request: Box::new(request),
    })
}

/// The one kind of change that `args` name.
fn decode_change(args: &Value) -> Result<SourceChange, String> {
    let classes = |key: &str| match args.get(key) {
        None => Ok(None),
        Some(list) => serde_json::from_value::<Vec<String>>(list.clone())
            .map(Some)
            .map_err(|_| format!("`{key}` has to be a list of classes")),
    };
    let (remove, add) = (classes("remove_classes")?, classes("add_classes")?);
    let text = |key: &str| args.get(key).and_then(Value::as_str).map(str::to_owned);
    let mut changes = Vec::new();
    if remove.is_some() || add.is_some() {
        changes.push(SourceChange::Classes {
            remove: remove.unwrap_or_default(),
            add: add.unwrap_or_default(),
        });
    }
    changes.extend(text("text").map(SourceChange::Text));
    if let Some(name) = text("input") {
        changes.push(SourceChange::Input {
            name,
            value: req_str(args, "value")?.to_owned(),
        });
    }
    if args.get("argument").is_some() {
        let (index, value) = (
            req_u32(args, "argument")?,
            req_str(args, "value")?.to_owned(),
        );
        changes.push(SourceChange::Argument { index, value });
    }
    changes.extend(text("remove_input").map(SourceChange::RemoveInput));
    changes.extend(text("new_variant").map(|name| SourceChange::AddVariant { name }));
    match changes.len() {
        1 => Ok(changes.remove(0)),
        _ => Err("give exactly one of add_classes/remove_classes, text, input, argument, remove_input, new_variant".to_owned()),
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(name: &str, args: Value) -> Result<SourceRequest, String> {
        match decode_tool_call(name, &args)? {
            DecodedToolCall::Debug { request, .. } => match *request {
                DevToolsRequest::Source(req) => Ok(req),
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn an_agent_edits_the_source_like_everybody_else() {
        let change = |mut args: Value| {
            args["place"] = json!("app/src/card.rs:12:9");
            decode("nv_edit_source", args).map(|request| match request {
                SourceRequest::Edit(edit) => {
                    assert_eq!(
                        (edit.place.file.as_str(), edit.place.now),
                        ("app/src/card.rs", Some((12, 9)))
                    );
                    edit.change
                }
                other => panic!("{other:?}"),
            })
        };
        assert_eq!(
            change(json!({ "remove_classes": ["p-4"], "add_classes": ["p-6", "gap-2"] })),
            Ok(SourceChange::Classes {
                remove: vec!["p-4".into()],
                add: vec!["p-6".into(), "gap-2".into()]
            })
        );
        assert_eq!(
            change(json!({ "text": "Prices" })),
            Ok(SourceChange::Text("Prices".into()))
        );
        assert_eq!(
            change(json!({ "input": "wide", "value": "true" })),
            Ok(SourceChange::Input {
                name: "wide".into(),
                value: "true".into()
            })
        );
        assert_eq!(
            change(json!({ "argument": 0, "value": "8.0" })),
            Ok(SourceChange::Argument {
                index: 0,
                value: "8.0".into()
            })
        );
        assert_eq!(
            change(json!({ "remove_input": "wide" })),
            Ok(SourceChange::RemoveInput("wide".into()))
        );
        assert_eq!(
            change(json!({ "new_variant": "Compact" })),
            Ok(SourceChange::AddVariant {
                name: "Compact".into()
            })
        );
        for wrong in [
            json!({}),
            json!({ "text": "a", "add_classes": ["b"] }),
            json!({ "text": "a", "new_variant": "Compact" }),
            json!({ "input": "wide" }),
            json!({ "add_classes": "p-4" }),
        ] {
            assert!(change(wrong.clone()).is_err(), "{wrong}");
        }
        assert!(
            decode("nv_edit_source", json!({ "text": "a" })).is_err(),
            "a place is needed"
        );
    }

    #[test]
    fn a_preview_ends_and_an_edit_is_undone() {
        let preview = json!({ "place": "a.rs:1:1", "text": "b", "preview": true });
        assert!(matches!(
            decode("nv_edit_source", preview),
            Ok(SourceRequest::Preview(_))
        ));
        assert_eq!(
            decode("nv_end_preview", json!({})),
            Ok(SourceRequest::EndPreview)
        );
        assert_eq!(
            decode("nv_undo_source_edit", json!({})),
            Ok(SourceRequest::Undo)
        );
        assert_eq!(
            decode("nv_undo_source_edit", json!({ "redo": true })),
            Ok(SourceRequest::Redo)
        );
        assert_eq!(
            decode("nv_get_component", json!({ "name": "KpiCard" })),
            Ok(SourceRequest::Component(ComponentQuery::Name(
                "KpiCard".into()
            )))
        );
        assert!(matches!(
            decode("nv_get_component", json!({ "place": "src/card.rs:10:5" })),
            Ok(SourceRequest::Component(ComponentQuery::Place(_)))
        ));
        assert!(decode("nv_get_component", json!({})).is_err());
    }
}
