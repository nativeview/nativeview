//! Strict-schema structural editing & component catalog MCP tools for `nv mcp`.
//!
//! Each structural operation is exposed as its own dedicated tool with `additionalProperties: false`
//! and exact required arguments (zero mutually-exclusive bag-of-optional-fields).

use nativeview_engine::devtools::{
    DevToolsRequest, SourceChange, SourceEdit, SourcePlacement, SourceRequest,
};
use serde_json::{Value, json};

use crate::source::parse_place;

fn placement_schema() -> Value {
    json!({
        "description": "Placement relative to the anchor element: \"before\", \"after\", \"inside_first\" (or \"first\"), \"inside_last\" (or \"last\"), or a 0-based child index (integer or numeric string).",
        "oneOf": [
            { "type": "string", "enum": ["before", "after", "inside_first", "inside_last", "first", "last"] },
            { "type": "integer", "minimum": 0, "maximum": 4294967295u64 },
            { "type": "string", "pattern": "^[0-9]+$" }
        ]
    })
}

fn props_schema() -> Value {
    json!({
        "type": "object",
        "description": "Map of prop names to Rust expression strings (e.g. {\"class\": \"\\\"p-4\\\"\", \"compact\": \"true\"}).",
        "additionalProperties": { "type": "string" }
    })
}

/// Returns the 7 strict-schema structural & component-catalog MCP tool definitions.
pub(crate) fn structural_tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "nv_insert_element",
            "description": "Insert a new `view!` primitive or component element relative to `place` (`FILE:LINE:COLUMN`). Applies live at Tier-1 when eligible and returns the new `focus_place`.",
            "inputSchema": {
                "type": "object",
                "required": ["place", "tag"],
                "additionalProperties": false,
                "properties": {
                    "place": { "type": "string", "description": "Anchor `FILE:LINE:COLUMN` of an existing element." },
                    "tag": { "type": "string", "description": "Element or component tag (e.g. `Node`, `Text`, `Button`, `ui::Badge`)." },
                    "placement": placement_schema(),
                    "props": props_schema(),
                    "text": { "type": "string", "description": "Optional text content for `Text(...)` or an inner text child." }
                }
            }
        }),
        json!({
            "name": "nv_remove_element",
            "description": "Remove the `view!` element at `place` (`FILE:LINE:COLUMN`) with full undo support.",
            "inputSchema": {
                "type": "object",
                "required": ["place"],
                "additionalProperties": false,
                "properties": {
                    "place": { "type": "string", "description": "Target element `FILE:LINE:COLUMN`." }
                }
            }
        }),
        json!({
            "name": "nv_move_element",
            "description": "Move the `view!` element at `place` to `target` at `placement` within the same file, preserving live element identities and undo history.",
            "inputSchema": {
                "type": "object",
                "required": ["place", "target", "placement"],
                "additionalProperties": false,
                "properties": {
                    "place": { "type": "string", "description": "Source element `FILE:LINE:COLUMN`." },
                    "target": { "type": "string", "description": "Destination anchor `FILE:LINE:COLUMN`." },
                    "placement": placement_schema()
                }
            }
        }),
        json!({
            "name": "nv_wrap_element",
            "description": "Wrap the `view!` element at `place` inside a new container `tag(props...) { ... }`.",
            "inputSchema": {
                "type": "object",
                "required": ["place", "tag"],
                "additionalProperties": false,
                "properties": {
                    "place": { "type": "string", "description": "Target element `FILE:LINE:COLUMN`." },
                    "tag": { "type": "string", "description": "Wrapper container tag (e.g. `Node`, `Card`)." },
                    "props": props_schema()
                }
            }
        }),
        json!({
            "name": "nv_unwrap_element",
            "description": "Unwrap the container element at `place`, hoisting its children into its parent.",
            "inputSchema": {
                "type": "object",
                "required": ["place"],
                "additionalProperties": false,
                "properties": {
                    "place": { "type": "string", "description": "Target container `FILE:LINE:COLUMN`." },
                    "force": { "type": "boolean", "description": "When true, unwrap even if the container carries non-trivial props or styles." }
                }
            }
        }),
        json!({
            "name": "nv_extract_component",
            "description": "Extract the `view!` subtree at `place` into a new `#[component] fn <name>` below the enclosing function, rebuilding and rolling back automatically if compilation fails.",
            "inputSchema": {
                "type": "object",
                "required": ["place", "name"],
                "additionalProperties": false,
                "properties": {
                    "place": { "type": "string", "description": "Subtree root `FILE:LINE:COLUMN`." },
                    "name": { "type": "string", "description": "PascalCase name for the extracted `#[component]`." }
                }
            }
        }),
        json!({
            "name": "nv_list_components",
            "description": "List all insertable built-in primitives, project `#[component]`s, and `nativeview-ui` library components with their prop signatures and children support.",
            "inputSchema": {
                "type": "object",
                "additionalProperties": false,
                "properties": {}
            }
        }),
    ]
}

/// Decodes one of the 7 strict-schema structural MCP tools into a [`DevToolsRequest`].
/// Returns `None` if `name` is not a structural tool.
pub(crate) fn decode_structural_tool_call(
    name: &str,
    args: &Value,
) -> Option<Result<DevToolsRequest, String>> {
    Some(match name {
        "nv_insert_element" => decode_insert(args),
        "nv_remove_element" => decode_remove(args),
        "nv_move_element" => decode_move(args),
        "nv_wrap_element" => decode_wrap(args),
        "nv_unwrap_element" => decode_unwrap(args),
        "nv_extract_component" => decode_extract(args),
        "nv_list_components" => decode_list_components(args),
        _ => return None,
    })
}

fn require_object<'a>(
    args: &'a Value,
    allowed: &[&str],
) -> Result<&'a serde_json::Map<String, Value>, String> {
    let map = match args {
        Value::Object(m) => m,
        Value::Null if allowed.is_empty() => return Ok(&EMPTY_MAP),
        _ => return Err("arguments must be a JSON object".to_owned()),
    };
    for key in map.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(format!("unexpected argument `{key}`"));
        }
    }
    Ok(map)
}

static EMPTY_MAP: std::sync::LazyLock<serde_json::Map<String, Value>> =
    std::sync::LazyLock::new(serde_json::Map::new);

fn req_str<'a>(map: &'a serde_json::Map<String, Value>, key: &str) -> Result<&'a str, String> {
    let raw = map
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("missing or invalid string argument `{key}`"))?;
    if raw.is_empty() || raw.trim().is_empty() {
        return Err(format!(
            "missing or invalid non-empty string argument `{key}`"
        ));
    }
    if raw.trim() != raw {
        return Err(format!(
            "argument `{key}` must not have leading or trailing whitespace"
        ));
    }
    Ok(raw)
}

fn opt_str(map: &serde_json::Map<String, Value>, key: &str) -> Result<Option<String>, String> {
    match map.get(key) {
        None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("argument `{key}` must be a string")),
    }
}

fn opt_bool(map: &serde_json::Map<String, Value>, key: &str) -> Result<bool, String> {
    match map.get(key) {
        None => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(format!("argument `{key}` must be a boolean")),
    }
}

fn decode_placement_value(val: &Value) -> Result<SourcePlacement, String> {
    if let Some(n) = val.as_u64() {
        let idx =
            u32::try_from(n).map_err(|_| format!("placement index `{n}` exceeds u32 range"))?;
        return Ok(SourcePlacement::InsideAt(idx));
    }
    if let Some(s) = val.as_str() {
        return match s {
            "before" => Ok(SourcePlacement::Before),
            "after" => Ok(SourcePlacement::After),
            "inside_first" | "first" => Ok(SourcePlacement::InsideFirst),
            "inside_last" | "last" => Ok(SourcePlacement::InsideLast),
            digits if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) => digits
                .parse::<u32>()
                .map(SourcePlacement::InsideAt)
                .map_err(|_| format!("placement index `{s}` exceeds u32 range")),
            _ => Err(format!(
                "invalid `placement` \"{s}\": expected \"before\", \"after\", \"inside_first\", \"inside_last\", \"first\", \"last\", or ASCII digits"
            )),
        };
    }
    Err(format!(
        "invalid `placement`: expected \"before\", \"after\", \"inside_first\", \"inside_last\", \"first\", \"last\", or non-negative integer, got {val}"
    ))
}

fn decode_props(map: &serde_json::Map<String, Value>) -> Result<Vec<(String, String)>, String> {
    let Some(val) = map.get("props") else {
        return Ok(Vec::new());
    };
    let Some(obj) = val.as_object() else {
        return Err(
            "`props` must be a JSON object mapping prop names to Rust expression strings"
                .to_owned(),
        );
    };
    let mut pairs = Vec::with_capacity(obj.len());
    for (k, v) in obj {
        if k.is_empty() || k.trim().is_empty() {
            return Err("prop name in `props` must not be empty".to_owned());
        }
        if k.trim() != k {
            return Err(format!(
                "prop name `{k}` in `props` must not have leading or trailing whitespace"
            ));
        }
        let expr = v
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| format!("prop `{k}` value must be a non-empty string expression"))?;
        pairs.push((k.clone(), expr.to_owned()));
    }
    Ok(pairs)
}

fn decode_insert(args: &Value) -> Result<DevToolsRequest, String> {
    let map = require_object(args, &["place", "tag", "placement", "props", "text"])?;
    let place = parse_place(req_str(map, "place")?)?;
    let tag = req_str(map, "tag")?.to_owned();
    let placement = match map.get("placement") {
        None => SourcePlacement::After,
        Some(v) => decode_placement_value(v)?,
    };
    let props = decode_props(map)?;
    let text = opt_str(map, "text")?;
    Ok(DevToolsRequest::Source(SourceRequest::Edit(SourceEdit {
        place,
        change: SourceChange::Insert {
            placement,
            tag,
            props,
            text,
        },
        component: None,
    })))
}

fn decode_remove(args: &Value) -> Result<DevToolsRequest, String> {
    let map = require_object(args, &["place"])?;
    let place = parse_place(req_str(map, "place")?)?;
    Ok(DevToolsRequest::Source(SourceRequest::Edit(SourceEdit {
        place,
        change: SourceChange::Remove,
        component: None,
    })))
}

fn decode_move(args: &Value) -> Result<DevToolsRequest, String> {
    let map = require_object(args, &["place", "target", "placement"])?;
    let place = parse_place(req_str(map, "place")?)?;
    let target = parse_place(req_str(map, "target")?)?;
    let placement_val = map
        .get("placement")
        .ok_or_else(|| "missing required argument `placement`".to_owned())?;
    let placement = decode_placement_value(placement_val)?;
    Ok(DevToolsRequest::Source(SourceRequest::Edit(SourceEdit {
        place,
        change: SourceChange::Move { target, placement },
        component: None,
    })))
}

fn decode_wrap(args: &Value) -> Result<DevToolsRequest, String> {
    let map = require_object(args, &["place", "tag", "props"])?;
    let place = parse_place(req_str(map, "place")?)?;
    let tag = req_str(map, "tag")?.to_owned();
    let props = decode_props(map)?;
    Ok(DevToolsRequest::Source(SourceRequest::Edit(SourceEdit {
        place,
        change: SourceChange::Wrap { tag, props },
        component: None,
    })))
}

fn decode_unwrap(args: &Value) -> Result<DevToolsRequest, String> {
    let map = require_object(args, &["place", "force"])?;
    let place = parse_place(req_str(map, "place")?)?;
    let force = opt_bool(map, "force")?;
    Ok(DevToolsRequest::Source(SourceRequest::Edit(SourceEdit {
        place,
        change: SourceChange::Unwrap { force },
        component: None,
    })))
}

fn decode_extract(args: &Value) -> Result<DevToolsRequest, String> {
    let map = require_object(args, &["place", "name"])?;
    let place = parse_place(req_str(map, "place")?)?;
    let name = req_str(map, "name")?.to_owned();
    Ok(DevToolsRequest::Source(SourceRequest::Edit(SourceEdit {
        place,
        change: SourceChange::ExtractComponent { name },
        component: None,
    })))
}

fn decode_list_components(args: &Value) -> Result<DevToolsRequest, String> {
    let _ = require_object(args, &[])?;
    Ok(DevToolsRequest::Source(SourceRequest::ListComponents))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_seven_structural_tools_have_strict_schemas() {
        let defs = structural_tool_definitions();
        assert_eq!(defs.len(), 7);
        let names: Vec<&str> = defs.iter().map(|d| d["name"].as_str().unwrap()).collect();
        assert_eq!(
            names,
            [
                "nv_insert_element",
                "nv_remove_element",
                "nv_move_element",
                "nv_wrap_element",
                "nv_unwrap_element",
                "nv_extract_component",
                "nv_list_components",
            ]
        );
        for def in &defs {
            assert_eq!(
                def["inputSchema"]["additionalProperties"],
                Value::Bool(false),
                "strict schema required for {}",
                def["name"]
            );
        }
    }

    #[test]
    fn structural_mcp_decoders_handle_valid_and_reject_invalid_inputs() {
        let ins = decode_structural_tool_call(
            "nv_insert_element",
            &json!({
                "place": "src/app.rs:5:9",
                "tag": "Text",
                "placement": "before",
                "props": { "class": "\"text-sm\"" },
                "text": "Hi"
            }),
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            ins,
            DevToolsRequest::Source(SourceRequest::Edit(SourceEdit {
                place: parse_place("src/app.rs:5:9").unwrap(),
                change: SourceChange::Insert {
                    placement: SourcePlacement::Before,
                    tag: "Text".into(),
                    props: vec![("class".into(), "\"text-sm\"".into())],
                    text: Some("Hi".into()),
                },
                component: None,
            }))
        );

        let mv = decode_structural_tool_call(
            "nv_move_element",
            &json!({
                "place": "src/app.rs:5:9",
                "target": "src/app.rs:9:9",
                "placement": 2
            }),
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            mv,
            DevToolsRequest::Source(SourceRequest::Edit(SourceEdit {
                place: parse_place("src/app.rs:5:9").unwrap(),
                change: SourceChange::Move {
                    target: parse_place("src/app.rs:9:9").unwrap(),
                    placement: SourcePlacement::InsideAt(2),
                },
                component: None,
            }))
        );

        assert_eq!(
            decode_structural_tool_call("nv_remove_element", &json!({ "place": "a.rs:2:3" }))
                .unwrap()
                .unwrap(),
            DevToolsRequest::Source(SourceRequest::Edit(SourceEdit {
                place: parse_place("a.rs:2:3").unwrap(),
                change: SourceChange::Remove,
                component: None,
            }))
        );

        assert_eq!(
            decode_structural_tool_call(
                "nv_wrap_element",
                &json!({ "place": "a.rs:2:3", "tag": "Card", "props": { "compact": "true" } })
            )
            .unwrap()
            .unwrap(),
            DevToolsRequest::Source(SourceRequest::Edit(SourceEdit {
                place: parse_place("a.rs:2:3").unwrap(),
                change: SourceChange::Wrap {
                    tag: "Card".into(),
                    props: vec![("compact".into(), "true".into())],
                },
                component: None,
            }))
        );

        assert_eq!(
            decode_structural_tool_call(
                "nv_unwrap_element",
                &json!({ "place": "a.rs:2:3", "force": true })
            )
            .unwrap()
            .unwrap(),
            DevToolsRequest::Source(SourceRequest::Edit(SourceEdit {
                place: parse_place("a.rs:2:3").unwrap(),
                change: SourceChange::Unwrap { force: true },
                component: None,
            }))
        );

        assert_eq!(
            decode_structural_tool_call(
                "nv_extract_component",
                &json!({ "place": "a.rs:2:3", "name": "Header" })
            )
            .unwrap()
            .unwrap(),
            DevToolsRequest::Source(SourceRequest::Edit(SourceEdit {
                place: parse_place("a.rs:2:3").unwrap(),
                change: SourceChange::ExtractComponent {
                    name: "Header".into(),
                },
                component: None,
            }))
        );

        assert_eq!(
            decode_structural_tool_call("nv_list_components", &json!({}))
                .unwrap()
                .unwrap(),
            DevToolsRequest::Source(SourceRequest::ListComponents)
        );

        // Strict rejections: unknown fields, missing required fields, bad types,
        // non-nullable nulls, leading `+`, non-schema placement spellings, padded whitespace.
        for (tool, bad_args) in [
            ("nv_insert_element", json!({ "place": "a.rs:1:1" })),
            (
                "nv_insert_element",
                json!({ "place": "a.rs:1:1", "tag": "Node", "extra": 1 }),
            ),
            (
                "nv_insert_element",
                json!({ "place": "a.rs:1:1", "tag": "Node", "props": { "x": 42 } }),
            ),
            (
                "nv_insert_element",
                json!({ "place": "a.rs:1:1", "tag": "Node", "placement": null }),
            ),
            (
                "nv_insert_element",
                json!({ "place": "a.rs:1:1", "tag": "Node", "props": null }),
            ),
            (
                "nv_insert_element",
                json!({ "place": "a.rs:1:1", "tag": "Node", "text": null }),
            ),
            (
                "nv_insert_element",
                json!({ "place": "a.rs:1:1", "tag": "Node", "placement": "+1" }),
            ),
            (
                "nv_insert_element",
                json!({ "place": "a.rs:1:1", "tag": "Node", "placement": "BEFORE" }),
            ),
            (
                "nv_insert_element",
                json!({ "place": "a.rs:1:1", "tag": "Node", "placement": "inside-first" }),
            ),
            (
                "nv_insert_element",
                json!({ "place": "a.rs:1:1", "tag": " Node " }),
            ),
            (
                "nv_insert_element",
                json!({ "place": " a.rs:1:1 ", "tag": "Node" }),
            ),
            (
                "nv_insert_element",
                json!({ "place": "a.rs:1:1", "tag": "Node", "props": { " class ": "\"p-4\"" } }),
            ),
            (
                "nv_remove_element",
                json!({ "place": "a.rs:1:1", "force": true }),
            ),
            (
                "nv_move_element",
                json!({ "place": "a.rs:1:1", "target": "a.rs:2:1" }),
            ),
            (
                "nv_move_element",
                json!({ "place": "a.rs:1:1", "target": "a.rs:2:1", "placement": -1 }),
            ),
            (
                "nv_move_element",
                json!({ "place": "a.rs:1:1", "target": "a.rs:2:1", "placement": "+0" }),
            ),
            (
                "nv_wrap_element",
                json!({ "place": "a.rs:1:1", "tag": "Node", "text": "nope" }),
            ),
            (
                "nv_wrap_element",
                json!({ "place": "a.rs:1:1", "tag": "Node", "props": null }),
            ),
            (
                "nv_unwrap_element",
                json!({ "place": "a.rs:1:1", "force": "yes" }),
            ),
            (
                "nv_unwrap_element",
                json!({ "place": "a.rs:1:1", "force": null }),
            ),
            ("nv_extract_component", json!({ "place": "a.rs:1:1" })),
            (
                "nv_extract_component",
                json!({ "place": "a.rs:1:1", "name": " Hero " }),
            ),
            ("nv_list_components", json!({ "filter": "ui" })),
        ] {
            assert!(
                decode_structural_tool_call(tool, &bad_args)
                    .unwrap()
                    .is_err(),
                "{tool} should reject {bad_args}"
            );
        }
    }
}
