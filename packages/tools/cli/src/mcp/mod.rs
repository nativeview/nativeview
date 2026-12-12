//! `nv mcp` — Model Context Protocol (MCP) JSON-RPC 2.0 stdio server bridging AI coding agents
//! directly to live NativeView hosts connected to `nv dev`.

mod tools;

use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::time::Duration;

use nativeview_engine::devtools::{DevToolsRequest, DevToolsResponse};
use serde_json::{json, Value};

use crate::dev::control::ControlRequest;
use crate::dev::session::discover_live_session;
use crate::dev::wait::{resolve_dev_client_workspace_dirs, send_control_request};

use self::tools::{decode_tool_call, tool_definitions, DecodedToolCall};

const MCP_PROTOCOL_VERSION: &str = "2024-11-05";

pub(crate) struct McpOptions {
    pub app_path: Option<PathBuf>,
    pub package: Option<String>,
    pub host: Option<String>,
    pub timeout_ms: u64,
}

trait McpBackend {
    fn list_hosts(&mut self) -> Result<Value, String>;
    fn send_debug(
        &mut self,
        host: Option<&str>,
        request: DevToolsRequest,
    ) -> Result<DevToolsResponse, String>;
}

struct DevDaemonBackend {
    repo_root: PathBuf,
    target_dir: PathBuf,
    package: Option<String>,
    default_host: Option<String>,
    timeout_ms: u64,
}

impl McpBackend for DevDaemonBackend {
    fn list_hosts(&mut self) -> Result<Value, String> {
        let session = discover_live_session(
            &self.target_dir,
            &self.repo_root,
            self.package.as_deref(),
        )?;
        let resp = send_control_request(
            &session,
            &ControlRequest::Status,
            Duration::from_millis(self.timeout_ms.clamp(200, 10_000)),
        )?;
        Ok(json!({
            "package": session.package,
            "hosts": resp.hosts,
        }))
    }

    fn send_debug(
        &mut self,
        host: Option<&str>,
        request: DevToolsRequest,
    ) -> Result<DevToolsResponse, String> {
        let session = discover_live_session(
            &self.target_dir,
            &self.repo_root,
            self.package.as_deref(),
        )?;
        let host_id = host
            .map(str::to_owned)
            .or_else(|| self.default_host.clone());
        let ctrl = send_control_request(
            &session,
            &ControlRequest::Debug {
                host_id,
                request,
                timeout_ms: self.timeout_ms,
            },
            Duration::from_millis(self.timeout_ms.saturating_add(1_000)),
        )?;
        ctrl.debug_response.ok_or_else(|| {
            ctrl.error
                .unwrap_or_else(|| format!("dev daemon returned status `{}`", ctrl.status))
        })
    }
}

pub(crate) fn cmd_mcp(opts: McpOptions) {
    let (repo_root, target_dir) = resolve_dev_client_workspace_dirs(opts.app_path.as_deref(), &[]);
    let mut backend = DevDaemonBackend {
        repo_root,
        target_dir,
        package: opts.package,
        default_host: opts.host,
        timeout_ms: opts.timeout_ms,
    };

    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());

    for line in stdin.lock().lines() {
        let Ok(raw) = line else { break };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(reply) = handle_jsonrpc_line(trimmed, &mut backend) {
            if serde_json::to_writer(&mut out, &reply).is_err()
                || out.write_all(b"\n").is_err()
                || out.flush().is_err()
            {
                break;
            }
        }
    }
}

fn handle_jsonrpc_line(line: &str, backend: &mut dyn McpBackend) -> Option<Value> {
    let msg: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(err) => {
            return Some(json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": { "code": -32700, "message": format!("parse error: {err}") }
            }));
        }
    };

    let id = msg.get("id").cloned();
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");

    // Notifications (no `id`) receive no response per JSON-RPC 2.0.
    let Some(req_id) = id else {
        return None;
    };

    match method {
        "initialize" => Some(json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": {
                "protocolVersion": MCP_PROTOCOL_VERSION,
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": {
                    "name": "nativeview-devtools",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }
        })),
        "ping" => Some(json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": {}
        })),
        "tools/list" => Some(json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": { "tools": tool_definitions() }
        })),
        "tools/call" => {
            let params = msg.get("params").unwrap_or(&Value::Null);
            let tool_name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").unwrap_or(&Value::Null);
            let (text, is_error) = match decode_tool_call(tool_name, args) {
                Ok(DecodedToolCall::ListHosts) => match backend.list_hosts() {
                    Ok(v) => (serde_json::to_string_pretty(&v).unwrap_or_default(), false),
                    Err(err) => (err, true),
                },
                Ok(DecodedToolCall::Debug { host, request }) => {
                    match backend.send_debug(host.as_deref(), request) {
                        Ok(resp) => {
                            let is_err = matches!(resp, DevToolsResponse::Error { .. });
                            (serde_json::to_string_pretty(&resp).unwrap_or_default(), is_err)
                        }
                        Err(err) => (err, true),
                    }
                }
                Err(err) => (err, true),
            };
            Some(json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "content": [{ "type": "text", "text": text }],
                    "isError": is_error
                }
            }))
        }
        other => Some(json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "error": { "code": -32601, "message": format!("method not found: `{other}`") }
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_engine::devtools::{A11yAuditSnapshot, ReactiveGraphWire};

    struct MockMcpBackend {
        last_request: Option<DevToolsRequest>,
    }

    impl McpBackend for MockMcpBackend {
        fn list_hosts(&mut self) -> Result<Value, String> {
            Ok(json!({ "package": "demo", "hosts": [{ "id": "skia-1", "kind": "skia" }] }))
        }
        fn send_debug(
            &mut self,
            _host: Option<&str>,
            request: DevToolsRequest,
        ) -> Result<DevToolsResponse, String> {
            self.last_request = Some(request.clone());
            Ok(match request {
                DevToolsRequest::GetReactivityGraph => {
                    DevToolsResponse::ReactivityGraph(ReactiveGraphWire::default())
                }
                DevToolsRequest::GetA11yAudit => {
                    DevToolsResponse::A11yAudit(A11yAuditSnapshot::default())
                }
                _ => DevToolsResponse::Ack {
                    ok: true,
                    message: "ok".to_owned(),
                },
            })
        }
    }

    #[test]
    fn mcp_server_handles_initialize_list_tools_and_tool_calls() {
        let mut mock = MockMcpBackend { last_request: None };

        // 1. initialize
        let init = handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
            &mut mock,
        )
        .expect("init reply");
        assert_eq!(init["result"]["protocolVersion"], MCP_PROTOCOL_VERSION);

        // 2. notification -> no reply
        assert!(handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            &mut mock
        )
        .is_none());

        // 3. tools/list exposes all 15 DevTools tools (12 core + 3 runtime plugin tools)
        let list = handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
            &mut mock,
        )
        .expect("list reply");
        assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 15);

        // 4. tools/call -> nv_set_override dispatches exact DevToolsRequest
        let call = handle_jsonrpc_line(
            r##"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"nv_set_override","arguments":{"node_id":9,"table":"nv.visual","field":"background","value":"#ff0055"}}}"##,
            &mut mock,
        )
        .expect("call reply");
        assert_eq!(call["result"]["isError"], false);
        assert!(matches!(
            mock.last_request,
            Some(DevToolsRequest::SetFieldOverride { node_id: 9, .. })
        ));

        // 5. tools/call -> nv_get_a11y_audit
        let a11y = handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"nv_get_a11y_audit","arguments":{}}}"#,
            &mut mock,
        )
        .expect("a11y reply");
        assert_eq!(a11y["result"]["isError"], false);
        assert_eq!(mock.last_request, Some(DevToolsRequest::GetA11yAudit));

        // 5b. tools/call -> nv_plugin_invoke decodes typed args into InvokePluginAction
        let inv = handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","id":41,"method":"tools/call","params":{"name":"nv_plugin_invoke","arguments":{"plugin_id":"nv.theme","action":"set_dark","args":{"enabled":true,"scale":1.25}}}}"#,
            &mut mock,
        )
        .expect("invoke reply");
        assert_eq!(inv["result"]["isError"], false);
        assert!(matches!(
            mock.last_request,
            Some(DevToolsRequest::InvokePluginAction { ref plugin_id, ref action, .. })
                if plugin_id == "nv.theme" && action == "set_dark"
        ));

        // 6. unknown tool returns isError: true
        let bad = handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"nv_nonexistent","arguments":{}}}"#,
            &mut mock,
        )
        .expect("bad reply");
        assert_eq!(bad["result"]["isError"], true);
    }
}
