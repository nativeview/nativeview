//! Multiplexed DevTools RPC dispatch from `DevControlServer` to connected `DevWsHub` hosts, which
//! adds the source text to the places they report. Requests about the source stay here: the watch
//! loop answers them.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, bounded, unbounded};
use nativeview_engine::HotPatchMsg;
use nativeview_engine::devtools::{DevToolsRequest, DevToolsResponse, SourceRequest};

use crate::dev::control::{CoordinatorState, WatchTrigger};
use crate::dev::settle::{ControlResponse, HostSummary, collect_hosts, make_error_resp};
use crate::dev::ws::DevWsHub;
use crate::source::{SharedSources, Started};

pub(crate) struct DebugRpcState {
    ws_hub: Mutex<Option<Arc<DevWsHub>>>,
    next_req_id: Arc<AtomicU64>,
    pending: Arc<Mutex<HashMap<u64, Sender<Vec<u8>>>>>,
    pub(crate) sources: SharedSources,
    /// The host whose DevTools try something out.
    previewing: Mutex<Option<u64>>,
    /// Requests of hosts about the source, which one thread starts in the order they came in.
    requests: Sender<HostRequest>,
}

/// What a host asks about the source.
struct HostRequest {
    request: SourceRequest,
    watch_loop: Sender<WatchTrigger>,
    /// Takes the answer. `None`: the host is gone.
    respond: Option<Box<dyn FnOnce(DevToolsResponse) + Send>>,
}

fn serve_hosts(sources: &SharedSources, requests: &Receiver<HostRequest>) {
    for HostRequest {
        request,
        watch_loop,
        respond,
    } in requests
    {
        let started = sources.start(request, &watch_loop);
        let Some(respond) = respond else { continue };
        match started {
            Started::Answered(response) => respond(response),
            // The next request does not wait until this one is on screen.
            showing => drop(std::thread::spawn(move || respond(showing.finish()))),
        }
    }
}

impl DebugRpcState {
    pub(crate) fn with_library_roots(
        watched_roots: &[PathBuf],
        library_roots: &[PathBuf],
        app_root: Option<PathBuf>,
    ) -> Self {
        let sources =
            SharedSources::with_library_roots_and_app(watched_roots, library_roots, app_root);
        let (requests, incoming) = unbounded();
        let served = sources.clone();
        std::thread::spawn(move || serve_hosts(&served, &incoming));
        Self {
            ws_hub: Mutex::new(None),
            next_req_id: Arc::new(AtomicU64::new(1)),
            pending: Arc::new(Mutex::new(HashMap::new())),
            sources,
            previewing: Mutex::new(None),
            requests,
        }
    }

    pub(crate) fn attach_ws_hub(&self, hub: Arc<DevWsHub>) {
        *self.ws_hub.lock().unwrap_or_else(|e| e.into_inner()) = Some(hub);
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

    /// Answers a request about the source, which the DevTools inside of a host sent. It may have to
    /// wait for the watch loop, and nothing else should wait for it. A phone in the same network can
    /// show the app, but whoever writes source code can run anything on this computer.
    pub(crate) fn answer_host(
        &self,
        watch_loop: Sender<WatchTrigger>,
        peer_id: u64,
        req_id: u64,
        payload: Vec<u8>,
        is_local: bool,
    ) {
        let Some(hub) = self
            .ws_hub
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        else {
            return;
        };
        let respond = move |response: DevToolsResponse| {
            if let Ok(payload) = response.to_bytes() {
                let _ = hub.send_to_peer(peer_id, &HotPatchMsg::DebugResponse { req_id, payload });
            }
        };
        let (code, message) = match DevToolsRequest::from_bytes(&payload) {
            Ok(DevToolsRequest::Source(request)) if is_local => {
                if !matches!(
                    request,
                    SourceRequest::Read(_)
                        | SourceRequest::Open(_)
                        | SourceRequest::Component(_)
                        | SourceRequest::ListComponents
                ) {
                    let is_preview = matches!(request, SourceRequest::Preview(_));
                    *self.previewing.lock().unwrap_or_else(|e| e.into_inner()) =
                        is_preview.then_some(peer_id);
                }
                let _ = self.requests.send(HostRequest {
                    request,
                    watch_loop,
                    respond: Some(Box::new(respond)),
                });
                return;
            }
            Ok(DevToolsRequest::Source(_)) => (
                403,
                "the source can only be read and changed on the computer that runs `nv dev`"
                    .to_owned(),
            ),
            Ok(_) => (501, "ask the app itself".to_owned()),
            Err(e) => (400, e.to_string()),
        };
        respond(DevToolsResponse::Error { code, message });
    }

    /// Answers a [`HotPatchMsg::DebugRequest`] sent by a detached `client_kind == "devtools"`
    /// WebSocket observer, routing `Source` to `nv dev` and forwarding live inspection/mutation
    /// requests asynchronously to `target_host` so the WS event pump never blocks.
    pub(crate) fn answer_devtools_peer(
        &self,
        watch_loop: Sender<WatchTrigger>,
        peer_id: u64,
        target_host: Option<(u64, String)>,
        req_id: u64,
        payload: Vec<u8>,
        is_local: bool,
    ) {
        let Some(hub) = self
            .ws_hub
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        else {
            return;
        };
        let send_resp = |hub: &DevWsHub, response: DevToolsResponse| {
            if let Ok(bytes) = response.to_bytes() {
                let _ = hub.send_to_peer(
                    peer_id,
                    &HotPatchMsg::DebugResponse {
                        req_id,
                        payload: bytes,
                    },
                );
            }
        };
        let request = match DevToolsRequest::from_bytes(&payload) {
            Ok(req) => req,
            Err(e) => {
                send_resp(
                    &hub,
                    DevToolsResponse::Error {
                        code: 400,
                        message: e.to_string(),
                    },
                );
                return;
            }
        };
        if matches!(request, DevToolsRequest::Source(_)) {
            self.answer_host(watch_loop, peer_id, req_id, payload, is_local);
            return;
        }
        if !is_local && is_mutating_devtools_request(&request) {
            send_resp(
                &hub,
                DevToolsResponse::Error {
                    code: 403,
                    message: "remote DevTools mutations require a local connection to `nv dev`"
                        .to_owned(),
                },
            );
            return;
        }
        let Some((target_peer, host_label)) = target_host else {
            send_resp(
                &hub,
                DevToolsResponse::Error {
                    code: 503,
                    message: "no WS app host is currently connected to `nv dev`".to_owned(),
                },
            );
            return;
        };

        let fwd_req_id = self.next_req_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = bounded::<Vec<u8>>(1);
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(fwd_req_id, tx);

        if let Err(err) = hub.send_to_peer(
            target_peer,
            &HotPatchMsg::DebugRequest {
                req_id: fwd_req_id,
                payload,
            },
        ) {
            self.pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&fwd_req_id);
            send_resp(
                &hub,
                DevToolsResponse::Error {
                    code: 503,
                    message: err,
                },
            );
            return;
        }

        let pending = Arc::clone(&self.pending);
        let sources = self.sources.clone();
        let _ = std::thread::Builder::new()
            .name(format!("nv-devtools-fwd-{fwd_req_id}"))
            .spawn(move || {
                let response = match rx.recv_timeout(Duration::from_secs(5)) {
                    Ok(raw) if raw.is_empty() => DevToolsResponse::Error {
                        code: 501,
                        message: "connected host does not have the `devtools` feature enabled"
                            .to_owned(),
                    },
                    Ok(raw) => match DevToolsResponse::from_bytes(&raw) {
                        Ok(mut decoded) => {
                            sources.lock().fill(&mut decoded);
                            decoded
                        }
                        Err(e) => DevToolsResponse::Error {
                            code: 502,
                            message: format!("failed to decode DevTools response: {e}"),
                        },
                    },
                    Err(_) => {
                        pending
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .remove(&fwd_req_id);
                        DevToolsResponse::Error {
                            code: 504,
                            message: format!(
                                "timed out waiting for DevTools response from {host_label}"
                            ),
                        }
                    }
                };
                if let Ok(bytes) = response.to_bytes() {
                    let _ = hub.send_to_peer(
                        peer_id,
                        &HotPatchMsg::DebugResponse {
                            req_id,
                            payload: bytes,
                        },
                    );
                }
            });
    }

    /// A host is gone. Nobody is left to end what its DevTools tried out.
    pub(crate) fn host_left(&self, peer_id: u64, watch_loop: &Sender<WatchTrigger>) {
        let mut previewing = self.previewing.lock().unwrap_or_else(|e| e.into_inner());
        if previewing.take_if(|peer| *peer == peer_id).is_some() {
            // Behind what the host asked for before it left.
            let (request, watch_loop) = (SourceRequest::EndPreview, watch_loop.clone());
            let _ = self.requests.send(HostRequest {
                request,
                watch_loop,
                respond: None,
            });
        }
    }

    pub(crate) fn dispatch(
        &self,
        coord_state: &Mutex<CoordinatorState>,
        watch_loop: &Sender<WatchTrigger>,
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
        let request = match request {
            // No host is needed to change the source.
            DevToolsRequest::Source(request) => {
                return answer(
                    self.sources.serve(request, watch_loop),
                    hosts,
                    watched_roots,
                );
            }
            request => request,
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

        let hub = self
            .ws_hub
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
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
                    Some(
                        "Ensure the connected host was built with the `devtools` / `dev` feature."
                            .to_owned(),
                    ),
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

        self.sources.lock().fill(&mut decoded);
        answer(decoded, hosts, watched_roots)
    }
}

fn answer(
    response: DevToolsResponse,
    hosts: Vec<HostSummary>,
    watched_roots: Vec<String>,
) -> ControlResponse {
    let error = match &response {
        DevToolsResponse::Error { message, .. } => Some(message.clone()),
        _ => None,
    };
    ControlResponse {
        ok: error.is_none(),
        status: if error.is_none() { "ok" } else { "error" }.to_owned(),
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
        error,
        hint: None,
        debug_response: Some(response),
    }
}

fn is_mutating_devtools_request(req: &DevToolsRequest) -> bool {
    matches!(
        req,
        DevToolsRequest::SetOverlay { .. }
            | DevToolsRequest::SetFieldOverride { .. }
            | DevToolsRequest::ResetOverrides { .. }
            | DevToolsRequest::SetForcedPseudo { .. }
            | DevToolsRequest::SetTimeControl { .. }
            | DevToolsRequest::InvokePluginAction { .. }
            | DevToolsRequest::DispatchPluginUiEvent { .. }
            | DevToolsRequest::SetComponentPage(_)
            | DevToolsRequest::Source(_)
    )
}

pub(crate) fn select_ws_peer(st: &CoordinatorState, filter: Option<&str>) -> Option<(u64, String)> {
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
