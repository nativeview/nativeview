//! Multiplexed DevTools RPC dispatch from `DevControlServer` to connected `DevWsHub` hosts,
//! with automatic `SourceOriginIndex` enrichment.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossbeam_channel::{bounded, Sender};
use nativeview_engine::devtools::{DevToolsRequest, DevToolsResponse};
use nativeview_engine::HotPatchMsg;

use super::source_map::SourceOriginIndex;
use crate::dev::control::CoordinatorState;
use crate::dev::settle::{collect_hosts, make_error_resp, ControlResponse};
use crate::dev::ws::DevWsHub;

pub(crate) struct DebugRpcState {
    ws_hub: Mutex<Option<Arc<DevWsHub>>>,
    next_req_id: AtomicU64,
    pending: Mutex<HashMap<u64, Sender<Vec<u8>>>>,
    source_map: Mutex<SourceOriginIndex>,
}

impl DebugRpcState {
    pub(crate) fn new(watched_roots: Vec<PathBuf>) -> Self {
        Self {
            ws_hub: Mutex::new(None),
            next_req_id: AtomicU64::new(1),
            pending: Mutex::new(HashMap::new()),
            source_map: Mutex::new(SourceOriginIndex::new(watched_roots)),
        }
    }

    pub(crate) fn attach_ws_hub(&self, hub: Arc<DevWsHub>) {
        *self.ws_hub.lock().unwrap_or_else(|e| e.into_inner()) = Some(hub);
    }

    pub(crate) fn refresh_source_paths(&self, paths: &[PathBuf]) {
        self.source_map
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .refresh_paths(paths);
    }

    pub(crate) fn deliver_response(&self, req_id: u64, payload: Vec<u8>) {
        if let Some(tx) = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&req_id)
        {
            let _ = tx.send(payload);
        }
    }

    pub(crate) fn dispatch(
        &self,
        coord_state: &Mutex<CoordinatorState>,
        host_id: Option<&str>,
        request: DevToolsRequest,
        timeout_ms: u64,
    ) -> ControlResponse {
        let (peer_id, host_label, hosts, watched_roots) = {
            let st = coord_state.lock().unwrap_or_else(|e| e.into_inner());
            let hosts = collect_hosts(&st);
            let watched_roots: Vec<String> = st
                .watched_roots
                .iter()
                .map(|r| r.display().to_string())
                .collect();
            let (peer_id, host_label) = match select_ws_peer(&st, host_id) {
                Some((id, l)) => (Some(id), Some(l)),
                None => (None, None),
            };
            (peer_id, host_label, hosts, watched_roots)
        };

        let Some(peer_id) = peer_id else {
            let msg = match host_id {
                Some(filter) => format!("no connected WS host matching `{filter}`"),
                None => "no WS host is currently connected to `nv dev`".to_owned(),
            };
            return make_error_resp(
                "no_hosts_connected",
                "debug",
                0,
                0,
                0,
                hosts,
                watched_roots,
                msg,
                Some("Launch a Skia (`--skia`), Web (`--web`), or TUI (`-t tui`) preview, or run `nv debug hosts`.".to_owned()),
            );
        };

        let hub = self.ws_hub.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let Some(hub) = hub else {
            return make_error_resp(
                "unavailable",
                "debug",
                0,
                0,
                0,
                hosts,
                watched_roots,
                "WS hub is not attached to coordinator".to_owned(),
                None,
            );
        };

        let payload = match request.to_bytes() {
            Ok(b) => b,
            Err(err) => {
                return make_error_resp(
                    "bad_request",
                    "debug",
                    0,
                    0,
                    0,
                    hosts,
                    watched_roots,
                    format!("failed to encode devtools request: {err}"),
                    None,
                );
            }
        };

        let req_id = self.next_req_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = bounded::<Vec<u8>>(1);
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(req_id, tx);

        let send_res = hub.send_to_peer(peer_id, &HotPatchMsg::DebugRequest { req_id, payload });
        if let Err(err) = send_res {
            self.pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&req_id);
            return make_error_resp(
                "host_error",
                "debug",
                0,
                0,
                0,
                hosts,
                watched_roots,
                err,
                None,
            );
        }

        let wait = Duration::from_millis(timeout_ms.clamp(100, 30_000));
        let raw_resp = match rx.recv_timeout(wait) {
            Ok(bytes) => bytes,
            Err(_) => {
                self.pending
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&req_id);
                return make_error_resp(
                    "timeout",
                    "debug",
                    0,
                    0,
                    0,
                    hosts,
                    watched_roots,
                    format!(
                        "timed out waiting for DevTools response from {}",
                        host_label.unwrap_or_else(|| format!("ws-{peer_id}"))
                    ),
                    Some("Ensure the connected host was built with the `devtools` / `dev` feature.".to_owned()),
                );
            }
        };

        let mut decoded = if raw_resp.is_empty() {
            DevToolsResponse::Error {
                code: 501,
                message: "connected host does not have the `devtools` feature enabled".to_owned(),
            }
        } else {
            match DevToolsResponse::from_bytes(&raw_resp) {
                Ok(r) => r,
                Err(err) => {
                    return make_error_resp(
                        "host_error",
                        "debug",
                        0,
                        0,
                        0,
                        hosts,
                        watched_roots,
                        format!("failed to decode DevTools response: {err}"),
                        None,
                    );
                }
            }
        };

        self.source_map
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .enrich_response(&mut decoded);

        let ok = !matches!(decoded, DevToolsResponse::Error { .. });
        let err = match &decoded {
            DevToolsResponse::Error { message, .. } => Some(message.clone()),
            _ => None,
        };
        ControlResponse {
            ok,
            status: if ok { "ok" } else { "error" }.to_owned(),
            pid: None,
            package: None,
            seq: 0,
            generation: 0,
            tier: "debug".to_owned(),
            build_ms: 0,
            ack_ms: 0,
            connected_hosts: hosts.len(),
            acked_hosts: 0,
            hosts,
            watched_roots,
            diagnostics: Vec::new(),
            error: err,
            hint: None,
            debug_response: Some(decoded),
        }
    }
}

fn select_ws_peer(st: &CoordinatorState, filter: Option<&str>) -> Option<(u64, String)> {
    let mut peers: Vec<(u64, &str)> = st
        .ws_hosts
        .iter()
        .map(|(&id, entry)| (id, entry.client_kind.as_str()))
        .collect();
    peers.sort_by_key(|&(id, _)| id);

    match filter {
        None => peers
            .first()
            .map(|&(id, kind)| (id, format!("{kind} (ws-{id})"))),
        Some(f) => {
            let trimmed = f.trim();
            for &(id, kind) in &peers {
                let ws_id = format!("ws-{id}");
                if trimmed.eq_ignore_ascii_case(&ws_id)
                    || trimmed.eq_ignore_ascii_case(kind)
                    || trimmed == id.to_string()
                {
                    return Some((id, format!("{kind} ({ws_id})")));
                }
            }
            None
        }
    }
}
