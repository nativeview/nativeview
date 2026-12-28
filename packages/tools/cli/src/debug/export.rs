//! Unified DevTools diagnostic bundle export shared by `nv debug export` and `nv_export_bundle`.

use std::fs;
use std::path::Path;
use std::time::Duration;

use nativeview_engine::devtools::{
    DevToolsPluginMeta, DevToolsRequest, DevToolsResponse, PluginValue,
};
use serde_json::{Map, Value, json};

use crate::dev::control::ControlRequest;
use crate::dev::session::DevSessionInfo;
use crate::dev::wait::send_control_request;

/// Converts a wire-portable [`PluginValue`] into native ergonomic JSON for diagnostic bundles.
pub(crate) fn plugin_value_to_json(v: &PluginValue) -> Value {
    match v {
        PluginValue::Null => Value::Null,
        PluginValue::Bool(b) => Value::Bool(*b),
        PluginValue::Int(i) => json!(*i),
        PluginValue::Float(f) => json!(*f),
        PluginValue::Str(s) => Value::String(s.clone()),
        PluginValue::List(items) => Value::Array(items.iter().map(plugin_value_to_json).collect()),
        PluginValue::Map(entries) => {
            let mut obj = Map::with_capacity(entries.len());
            for (k, val) in entries {
                obj.insert(k.clone(), plugin_value_to_json(val));
            }
            Value::Object(obj)
        }
    }
}

fn response_section_json(resp: DevToolsResponse) -> Value {
    match resp {
        DevToolsResponse::Tree(t) => serde_json::to_value(t).unwrap_or(Value::Null),
        DevToolsResponse::Warnings(w) => serde_json::to_value(w).unwrap_or(Value::Null),
        DevToolsResponse::ReactivityGraph(g) => serde_json::to_value(g).unwrap_or(Value::Null),
        DevToolsResponse::A11yAudit(a) => serde_json::to_value(a).unwrap_or(Value::Null),
        DevToolsResponse::Timeline(t) => serde_json::to_value(t).unwrap_or(Value::Null),
        DevToolsResponse::PluginList(p) => serde_json::to_value(p).unwrap_or(Value::Null),
        DevToolsResponse::PluginData { value, .. } => plugin_value_to_json(&value),
        DevToolsResponse::Error { code, message } => {
            json!({ "error": { "code": code, "message": message } })
        }
        other => serde_json::to_value(other).unwrap_or(Value::Null),
    }
}

/// Collects a complete diagnostic report (`GetTree`, `GetWarnings`, `GetReactivityGraph`,
/// `GetA11yAudit`, `GetTimeline`, `ListPlugins`, and `GetPluginSnapshot` for every registered
/// plugin) into one structured JSON object.
pub(crate) fn collect_diagnostic_bundle<F>(
    package: Option<&str>,
    host: Option<&str>,
    mut send: F,
) -> Result<Value, String>
where
    F: FnMut(DevToolsRequest) -> Result<DevToolsResponse, String>,
{
    let tree = response_section_json(send(DevToolsRequest::GetTree {
        root: None,
        max_depth: 0,
    })?);
    let warnings = response_section_json(send(DevToolsRequest::GetWarnings)?);
    let reactivity = response_section_json(send(DevToolsRequest::GetReactivityGraph)?);
    let a11y = response_section_json(send(DevToolsRequest::GetA11yAudit)?);
    let timeline = response_section_json(send(DevToolsRequest::GetTimeline)?);

    let plugins_resp = send(DevToolsRequest::ListPlugins)?;
    let (plugins_json, plugin_metas): (Value, Vec<DevToolsPluginMeta>) = match plugins_resp {
        DevToolsResponse::PluginList(list) => (
            serde_json::to_value(&list).unwrap_or(Value::Array(Vec::new())),
            list,
        ),
        other => (response_section_json(other), Vec::new()),
    };

    let mut snapshots = Map::with_capacity(plugin_metas.len());
    for meta in &plugin_metas {
        let snap_resp = send(DevToolsRequest::GetPluginSnapshot {
            plugin_id: meta.id.clone(),
        })?;
        snapshots.insert(meta.id.clone(), response_section_json(snap_resp));
    }

    Ok(json!({
        "schema_version": 1,
        "package": package,
        "host": host,
        "tree": tree,
        "warnings": warnings,
        "reactivity": reactivity,
        "a11y": a11y,
        "timeline": timeline,
        "plugins": plugins_json,
        "plugin_snapshots": Value::Object(snapshots),
    }))
}

/// Writes a diagnostic bundle JSON string to `path`, creating parent directories as needed.
pub(crate) fn write_bundle_file(path: &Path, pretty_json: &str) -> Result<usize, String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create directory `{}`: {e}", parent.display()))?;
    }
    fs::write(path, pretty_json)
        .map_err(|e| format!("failed to write diagnostic bundle to `{}`: {e}", path.display()))?;
    Ok(pretty_json.len())
}

/// Executes `nv debug export [--out <path>]` against a live `nv dev` session.
pub(crate) fn run_debug_export(
    session: &DevSessionInfo,
    host: Option<&str>,
    timeout_ms: u64,
    out: Option<&Path>,
    json_flag: bool,
) -> Result<(), String> {
    let bundle = collect_diagnostic_bundle(Some(&session.package), host, |request| {
        let ctrl = send_control_request(
            session,
            &ControlRequest::Debug {
                host_id: host.map(str::to_owned),
                request,
                timeout_ms,
            },
            Duration::from_millis(timeout_ms.saturating_add(1_000)),
        )?;
        ctrl.debug_response.ok_or_else(|| {
            ctrl.error
                .unwrap_or_else(|| format!("dev daemon returned status `{}`", ctrl.status))
        })
    })?;

    let pretty = serde_json::to_string_pretty(&bundle)
        .map_err(|e| format!("failed to serialize diagnostic bundle: {e}"))?;

    if let Some(path) = out {
        let bytes = write_bundle_file(path, &pretty)?;
        if json_flag {
            println!(
                "{}",
                json!({ "ok": true, "path": path.display().to_string(), "bytes": bytes })
            );
        } else {
            println!("Exported diagnostic bundle to {} ({bytes} bytes).", path.display());
        }
    } else {
        println!("{pretty}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use nativeview_engine::devtools::{
        A11yAuditSnapshot, DevToolsPluginMeta, PluginValue, ReactiveGraphWire, TimelineSnapshot,
        TreeSnapshot,
    };

    use super::*;

    #[test]
    fn collect_diagnostic_bundle_aggregates_all_sections_and_plugin_snapshots() {
        let mut seen = Vec::new();
        let bundle = collect_diagnostic_bundle(Some("demo-app"), Some("skia-1"), |req| {
            seen.push(req.clone());
            Ok(match req {
                DevToolsRequest::GetTree { .. } => DevToolsResponse::Tree(TreeSnapshot {
                    viewport_w: 800.0,
                    viewport_h: 600.0,
                    scale_factor: 1.0,
                    total_live_nodes: 0,
                    overlay_flags: nativeview_engine::devtools::OverlayFlags::EMPTY,
                    selected_node: None,
                    hovered_node: None,
                    nodes: Vec::new(),
                }),
                DevToolsRequest::GetWarnings => DevToolsResponse::Warnings(Vec::new()),
                DevToolsRequest::GetReactivityGraph => {
                    DevToolsResponse::ReactivityGraph(ReactiveGraphWire::default())
                }
                DevToolsRequest::GetA11yAudit => {
                    DevToolsResponse::A11yAudit(A11yAuditSnapshot::default())
                }
                DevToolsRequest::GetTimeline => {
                    DevToolsResponse::Timeline(TimelineSnapshot::default())
                }
                DevToolsRequest::ListPlugins => DevToolsResponse::PluginList(vec![
                    DevToolsPluginMeta {
                        id: "nv.notifications".into(),
                        title: "Notifications".into(),
                        category: "os".into(),
                        has_ui: true,
                        has_node_inspector: false,
                        actions: vec![],
                    },
                    DevToolsPluginMeta {
                        id: "nv.linking".into(),
                        title: "Linking".into(),
                        category: "os".into(),
                        has_ui: true,
                        has_node_inspector: false,
                        actions: vec![],
                    },
                ]),
                DevToolsRequest::GetPluginSnapshot { plugin_id } => DevToolsResponse::PluginData {
                    plugin_id: plugin_id.clone(),
                    value: PluginValue::map([
                        ("plugin", PluginValue::str(plugin_id)),
                        ("ok", PluginValue::Bool(true)),
                    ]),
                },
                other => panic!("unexpected request: {other:?}"),
            })
        })
        .expect("bundle");

        assert_eq!(bundle["schema_version"], 1);
        assert_eq!(bundle["package"], "demo-app");
        assert_eq!(bundle["host"], "skia-1");
        assert!(bundle["tree"].is_object());
        assert!(bundle["warnings"].is_array());
        assert!(bundle["reactivity"].is_object());
        assert!(bundle["a11y"].is_object());
        assert!(bundle["timeline"].is_object());
        assert_eq!(bundle["plugins"].as_array().unwrap().len(), 2);
        assert_eq!(bundle["plugin_snapshots"]["nv.notifications"]["ok"], true);
        assert_eq!(bundle["plugin_snapshots"]["nv.linking"]["plugin"], "nv.linking");
        assert_eq!(seen.len(), 8);

        // Verify file writing helper.
        let tmp = tempfile::tempdir().unwrap();
        let out_path = tmp.path().join("nested/report.json");
        let pretty = serde_json::to_string_pretty(&bundle).unwrap();
        let written = write_bundle_file(&out_path, &pretty).unwrap();
        assert_eq!(written, pretty.len());
        let parsed: Value = serde_json::from_str(&fs::read_to_string(&out_path).unwrap()).unwrap();
        assert_eq!(parsed["plugin_snapshots"]["nv.notifications"]["ok"], true);
    }
}
