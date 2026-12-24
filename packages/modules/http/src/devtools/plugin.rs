//! Runtime Network DevTools plugin metadata, headless snapshot, and action dispatcher
//! (`"nv.http"`, title `"Network"`, category `"network"`).

use std::sync::Arc;

use nativeview_engine::devtools::{
    DevToolsPluginMeta, PluginActionDesc, PluginParamDesc, PluginValue,
};
use nativeview_view::devtools::ViewDevToolsPlugin;

use super::recorder::{HttpDevToolsRecorder, HttpTraceEntry, HttpTraceInput};
use super::view::build_network_view;

/// Builds the runtime Network DevTools plugin (`id = "nv.http"`, `title = "Network"`,
/// `category = "network"`) for `recorder`.
///
/// Register it on a live `DevToolsAgent` via `agent.register_plugin(Box::new(http_devtools_plugin(rec)))`
/// or globally on the UI thread via `register_global_devtools_plugin`.
#[must_use]
pub fn http_devtools_plugin(recorder: Arc<HttpDevToolsRecorder>) -> ViewDevToolsPlugin {
    let meta = DevToolsPluginMeta {
        id: "nv.http".to_owned(),
        title: "Network".to_owned(),
        category: "network".to_owned(),
        has_ui: true,
        has_node_inspector: false,
        actions: action_descriptors(),
    };

    let ui_rec = Arc::clone(&recorder);
    let snap_rec = Arc::clone(&recorder);
    let act_rec = recorder;

    ViewDevToolsPlugin::new(meta, move |ctx| {
        build_network_view(Arc::clone(&ui_rec), ctx)
    })
    .with_snapshot(move |_| build_snapshot(&snap_rec))
    .with_action_handler(move |action, args, _| handle_action(&act_rec, action, args))
}

fn action_descriptors() -> Vec<PluginActionDesc> {
    vec![
        PluginActionDesc {
            name: "set_offline".to_owned(),
            description: "Toggle simulated offline mode for outbound HTTP requests.".to_owned(),
            params: vec![PluginParamDesc {
                name: "offline".to_owned(),
                kind: "bool".to_owned(),
                required: true,
                description:
                    "True to fail requests with an offline error; false to restore normal traffic."
                        .to_owned(),
            }],
        },
        PluginActionDesc {
            name: "set_latency_ms".to_owned(),
            description: "Inject artificial response latency in milliseconds (0 disables)."
                .to_owned(),
            params: vec![PluginParamDesc {
                name: "latency_ms".to_owned(),
                kind: "int".to_owned(),
                required: true,
                description: "Delay in milliseconds (clamped to 0..=60000).".to_owned(),
            }],
        },
        PluginActionDesc {
            name: "set_force_status".to_owned(),
            description: "Force a synthetic HTTP response status code (null or 0 disables)."
                .to_owned(),
            params: vec![PluginParamDesc {
                name: "status".to_owned(),
                kind: "int".to_owned(),
                required: false,
                description: "HTTP status code (100..=599), or null/0 to disable override."
                    .to_owned(),
            }],
        },
        PluginActionDesc {
            name: "clear".to_owned(),
            description: "Clear all recorded network trace entries.".to_owned(),
            params: Vec::new(),
        },
        PluginActionDesc {
            name: "record_entry".to_owned(),
            description:
                "Append a synthetic trace entry into the recorder (useful for testing/diagnostics)."
                    .to_owned(),
            params: vec![
                PluginParamDesc {
                    name: "url".to_owned(),
                    kind: "string".to_owned(),
                    required: true,
                    description: "Request URL or procedure path.".to_owned(),
                },
                PluginParamDesc {
                    name: "method".to_owned(),
                    kind: "string".to_owned(),
                    required: false,
                    description: "HTTP method (default \"GET\").".to_owned(),
                },
                PluginParamDesc {
                    name: "kind".to_owned(),
                    kind: "string".to_owned(),
                    required: false,
                    description: "Traffic kind (\"http\" or \"rpc\", default \"http\").".to_owned(),
                },
                PluginParamDesc {
                    name: "status".to_owned(),
                    kind: "int".to_owned(),
                    required: false,
                    description: "HTTP status code (omit for transport error).".to_owned(),
                },
                PluginParamDesc {
                    name: "duration_ms".to_owned(),
                    kind: "int".to_owned(),
                    required: false,
                    description: "Elapsed duration in milliseconds.".to_owned(),
                },
                PluginParamDesc {
                    name: "req_bytes".to_owned(),
                    kind: "int".to_owned(),
                    required: false,
                    description: "Request body size in bytes.".to_owned(),
                },
                PluginParamDesc {
                    name: "resp_bytes".to_owned(),
                    kind: "int".to_owned(),
                    required: false,
                    description: "Response body size in bytes.".to_owned(),
                },
                PluginParamDesc {
                    name: "error".to_owned(),
                    kind: "string".to_owned(),
                    required: false,
                    description: "Optional error message.".to_owned(),
                },
                PluginParamDesc {
                    name: "body_preview".to_owned(),
                    kind: "string".to_owned(),
                    required: false,
                    description: "Optional bounded response body preview.".to_owned(),
                },
            ],
        },
    ]
}

fn build_snapshot(recorder: &HttpDevToolsRecorder) -> PluginValue {
    let fault = recorder.fault_config();
    let entries = recorder.entries();
    let total = entries.len();
    let error_count = entries.iter().filter(|e| e.is_error()).count();
    let ok_count = total.saturating_sub(error_count);

    PluginValue::map([
        ("offline", PluginValue::Bool(fault.offline)),
        ("latency_ms", PluginValue::Int(i64::from(fault.latency_ms))),
        (
            "force_status",
            fault
                .force_status
                .map_or(PluginValue::Null, |c| PluginValue::Int(i64::from(c))),
        ),
        ("total", PluginValue::Int(total as i64)),
        ("ok_count", PluginValue::Int(ok_count as i64)),
        ("error_count", PluginValue::Int(error_count as i64)),
        ("capacity", PluginValue::Int(recorder.capacity() as i64)),
        (
            "entries",
            PluginValue::list(entries.into_iter().map(entry_to_value)),
        ),
    ])
}

fn entry_to_value(e: HttpTraceEntry) -> PluginValue {
    PluginValue::map([
        ("id", PluginValue::Int(e.id as i64)),
        ("kind", PluginValue::str(e.kind)),
        ("method", PluginValue::str(e.method)),
        ("url_or_proc", PluginValue::str(e.url_or_proc)),
        (
            "status",
            e.status
                .map_or(PluginValue::Null, |s| PluginValue::Int(i64::from(s))),
        ),
        ("duration_ms", PluginValue::Int(i64::from(e.duration_ms))),
        ("req_bytes", PluginValue::Int(e.req_bytes as i64)),
        ("resp_bytes", PluginValue::Int(e.resp_bytes as i64)),
        ("headers_summary", PluginValue::str(e.headers_summary)),
        ("body_preview", PluginValue::str(e.body_preview)),
        ("error", e.error.map_or(PluginValue::Null, PluginValue::str)),
        ("timestamp_ms", PluginValue::Int(e.timestamp_ms as i64)),
    ])
}

fn find_arg<'a>(args: &'a [(String, PluginValue)], name: &str) -> Option<&'a PluginValue> {
    args.iter().find(|(k, _)| k == name).map(|(_, v)| v)
}

fn handle_action(
    recorder: &HttpDevToolsRecorder,
    action: &str,
    args: &[(String, PluginValue)],
) -> Result<PluginValue, String> {
    match action {
        "set_offline" => {
            let offline = find_arg(args, "offline")
                .and_then(PluginValue::as_bool)
                .ok_or_else(|| "missing required bool arg `offline`".to_owned())?;
            recorder.set_offline(offline);
            Ok(build_snapshot(recorder))
        }
        "set_latency_ms" => {
            let raw = find_arg(args, "latency_ms")
                .and_then(PluginValue::as_i64)
                .ok_or_else(|| "missing required int arg `latency_ms`".to_owned())?;
            if raw < 0 {
                return Err("`latency_ms` must be non-negative".to_owned());
            }
            let ms = u32::try_from(raw).unwrap_or(u32::MAX);
            recorder.set_latency_ms(ms);
            Ok(build_snapshot(recorder))
        }
        "set_force_status" => {
            let next = match find_arg(args, "status") {
                None | Some(PluginValue::Null) | Some(PluginValue::Int(0)) => None,
                Some(PluginValue::Int(n)) if (100..=599).contains(n) => Some(*n as u16),
                Some(other) => {
                    return Err(format!(
                        "invalid `status` value {other:?}: expected 100..=599, 0, or null"
                    ));
                }
            };
            recorder.set_force_status(next);
            Ok(build_snapshot(recorder))
        }
        "clear" => {
            recorder.clear();
            Ok(build_snapshot(recorder))
        }
        "record_entry" => {
            let url = find_arg(args, "url")
                .or_else(|| find_arg(args, "url_or_proc"))
                .and_then(PluginValue::as_str)
                .ok_or_else(|| "missing required string arg `url`".to_owned())?
                .to_owned();
            let method = find_arg(args, "method")
                .and_then(PluginValue::as_str)
                .unwrap_or("GET")
                .to_owned();
            let kind = find_arg(args, "kind")
                .and_then(PluginValue::as_str)
                .unwrap_or("http")
                .to_owned();
            let status = find_arg(args, "status")
                .and_then(PluginValue::as_i64)
                .and_then(|n| u16::try_from(n).ok())
                .filter(|&c| (100..=599).contains(&c));
            let duration_ms = find_arg(args, "duration_ms")
                .and_then(PluginValue::as_i64)
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(0);
            let req_bytes = find_arg(args, "req_bytes")
                .and_then(PluginValue::as_i64)
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or(0);
            let resp_bytes = find_arg(args, "resp_bytes")
                .and_then(PluginValue::as_i64)
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or(0);
            let error = find_arg(args, "error")
                .and_then(PluginValue::as_str)
                .map(str::to_owned);
            let body_preview = find_arg(args, "body_preview")
                .and_then(PluginValue::as_str)
                .unwrap_or("")
                .to_owned();
            let headers_summary = find_arg(args, "headers_summary")
                .and_then(PluginValue::as_str)
                .unwrap_or("")
                .to_owned();
            let id = recorder.record(HttpTraceInput {
                kind,
                method,
                url_or_proc: url,
                status,
                duration_ms,
                req_bytes,
                resp_bytes,
                headers_summary,
                body_preview,
                error,
                timestamp_ms: 0,
                metrics: None,
            });
            Ok(PluginValue::map([
                ("id", PluginValue::Int(id as i64)),
                ("total", PluginValue::Int(recorder.len() as i64)),
            ]))
        }
        _ => Err(format!("unknown nv.http action `{action}`")),
    }
}
