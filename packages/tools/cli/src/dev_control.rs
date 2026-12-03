//! Race-free `Settle` coordinator tracking builds, WebSocket `ReloadAck`s, and paired `FrameAck`s.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;
use serde::{Deserialize, Serialize};

use crate::dev_session::{now_unix_ms, CompilerDiagnostic, DevEvent, DevSessionFiles};
use crate::dev_settle::{
    build_status_response, build_timeout_response, evaluate_settled, make_error_resp,
};
use crate::dev_ws::WsHubEvent;
use crate::pair::PairDaemonEvent;

/// Wake trigger sent from the control server into the `nve dev` watch loop.
#[derive(Debug)]
pub(crate) enum WatchTrigger {
    ForceScan {
        paths: Vec<PathBuf>,
        target_scan_epoch: u64,
    },
}

/// Wait mode for `nve dev wait`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WaitForMode {
    /// Wait for host acks when at least one host is connected; otherwise return on build completion.
    #[default]
    Auto,
    /// Return as soon as the daemon finishes patching/building (do not wait for host acks).
    Build,
    /// Require host acknowledgement (fails fast if zero hosts are connected).
    Ack,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub(crate) enum ControlRequest {
    Status,
    Settle {
        paths: Vec<PathBuf>,
        timeout_ms: u64,
        wait_for: WaitForMode,
        require_host: bool,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct HostSummary {
    pub kind: String,
    pub id: String,
    pub last_acked_generation: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_acked_wire_seq: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bundle_hash: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ControlResponse {
    pub ok: bool,
    pub status: String,
    pub seq: u64,
    pub generation: u64,
    pub tier: String,
    pub build_ms: u64,
    pub ack_ms: u64,
    pub connected_hosts: usize,
    pub acked_hosts: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<HostSummary>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub watched_roots: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diagnostics: Vec<CompilerDiagnostic>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct CycleSnapshot {
    pub seq: u64,
    pub generation: u64,
    pub tier: String,
    pub build_ms: u64,
    pub ok: bool,
    pub error: Option<String>,
    pub diagnostics: Vec<CompilerDiagnostic>,
    pub web_bundle_hash: Option<String>,
    pub built_at: Instant,
    pub pair_done: bool,
    pub pair_target_wire_seq: Option<u32>,
    pub pair_error: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct WsHostEntry {
    pub client_kind: String,
    pub bundle_hash: String,
    pub last_acked_gen: u64,
    pub last_ack_ok: bool,
    pub last_ack_ms: u64,
    pub last_ack_detail: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct PairHostEntry {
    pub last_acked_seq: u32,
    pub last_ack_status: u8,
}

pub(crate) struct CoordinatorState {
    pub watched_roots: Vec<PathBuf>,
    pub scan_epoch: u64,
    pub next_scan_epoch: u64,
    pub next_seq: u64,
    pub in_flight: bool,
    pub last_cycle: Option<CycleSnapshot>,
    pub ws_hosts: HashMap<u64, WsHostEntry>,
    pub pair_hosts: HashMap<u32, PairHostEntry>,
    pub pending_web_reload: Option<(u64, Instant)>,
    pub host_disconnect_err: Option<(u64, String)>,
}

/// Thread-safe coordinator shared by the watch loop, WS/pair event pumps, and control server.
pub(crate) struct DevCoordinator {
    inner: Mutex<CoordinatorState>,
    cv: Condvar,
    files: Arc<DevSessionFiles>,
    trigger_tx: Sender<WatchTrigger>,
}

impl DevCoordinator {
    pub(crate) fn new(
        watched_roots: Vec<PathBuf>,
        files: Arc<DevSessionFiles>,
        trigger_tx: Sender<WatchTrigger>,
    ) -> Arc<Self> {
        let canon_roots = watched_roots
            .into_iter()
            .map(|p| std::fs::canonicalize(&p).unwrap_or(p))
            .collect();
        Arc::new(Self {
            inner: Mutex::new(CoordinatorState {
                watched_roots: canon_roots,
                scan_epoch: 0,
                next_scan_epoch: 0,
                next_seq: 0,
                in_flight: false,
                last_cycle: None,
                ws_hosts: HashMap::new(),
                pair_hosts: HashMap::new(),
                pending_web_reload: None,
                host_disconnect_err: None,
            }),
            cv: Condvar::new(),
            files,
            trigger_tx,
        })
    }

    pub(crate) fn mark_scan_completed(&self, epoch: u64) {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if epoch > st.scan_epoch {
            st.scan_epoch = epoch;
        }
        self.cv.notify_all();
    }

    pub(crate) fn begin_cycle(
        &self,
        generation: u64,
        tier: &str,
        files: &[PathBuf],
        reason: Option<&str>,
    ) -> u64 {
        let file_strs: Vec<String> = files.iter().map(|p| p.display().to_string()).collect();
        let seq = {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            st.next_seq += 1;
            st.in_flight = true;
            st.host_disconnect_err = None;
            st.next_seq
        };
        self.files.append_event(&DevEvent::CycleStarted {
            ts_ms: now_unix_ms(),
            seq,
            generation,
            tier: tier.to_owned(),
            files: file_strs,
            reason: reason.map(str::to_owned),
        });
        seq
    }

    pub(crate) fn record_noop(&self, generation: u64, files: &[PathBuf]) {
        let file_strs: Vec<String> = files.iter().map(|p| p.display().to_string()).collect();
        let seq = {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            st.next_seq += 1;
            let seq = st.next_seq;
            st.in_flight = false;
            st.last_cycle = Some(CycleSnapshot {
                seq,
                generation,
                tier: "noop".to_owned(),
                build_ms: 0,
                ok: true,
                error: None,
                diagnostics: Vec::new(),
                web_bundle_hash: None,
                built_at: Instant::now(),
                pair_done: true,
                pair_target_wire_seq: None,
                pair_error: None,
            });
            seq
        };
        self.files.append_event(&DevEvent::NoOp {
            ts_ms: now_unix_ms(),
            seq,
            generation,
            files: file_strs,
        });
        self.cv.notify_all();
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn record_built(
        &self,
        seq: u64,
        generation: u64,
        tier: &str,
        files: &[PathBuf],
        build_ms: u64,
        dylib_path: Option<&Path>,
        web_bundle_hash: Option<String>,
        clients_notified: usize,
        sent_to_pair: bool,
    ) {
        let file_strs: Vec<String> = files.iter().map(|p| p.display().to_string()).collect();
        {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            st.in_flight = false;
            st.last_cycle = Some(CycleSnapshot {
                seq,
                generation,
                tier: tier.to_owned(),
                build_ms,
                ok: true,
                error: None,
                diagnostics: Vec::new(),
                web_bundle_hash: web_bundle_hash.clone(),
                built_at: Instant::now(),
                pair_done: !sent_to_pair,
                pair_target_wire_seq: None,
                pair_error: None,
            });
        }
        self.files.append_event(&DevEvent::Built {
            ts_ms: now_unix_ms(),
            seq,
            generation,
            tier: tier.to_owned(),
            files: file_strs,
            build_ms,
            dylib_path: dylib_path.map(|p| p.display().to_string()),
            web_bundle_hash,
            clients_notified,
        });
        self.cv.notify_all();
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn record_error(
        &self,
        seq: u64,
        generation: u64,
        tier: &str,
        files: &[PathBuf],
        build_ms: u64,
        message: String,
        diagnostics: Vec<CompilerDiagnostic>,
    ) {
        let file_strs: Vec<String> = files.iter().map(|p| p.display().to_string()).collect();
        {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            st.in_flight = false;
            st.last_cycle = Some(CycleSnapshot {
                seq,
                generation,
                tier: tier.to_owned(),
                build_ms,
                ok: false,
                error: Some(message.clone()),
                diagnostics: diagnostics.clone(),
                web_bundle_hash: None,
                built_at: Instant::now(),
                pair_done: true,
                pair_target_wire_seq: None,
                pair_error: None,
            });
        }
        self.files.append_event(&DevEvent::Error {
            ts_ms: now_unix_ms(),
            seq,
            generation,
            tier: tier.to_owned(),
            files: file_strs,
            build_ms,
            message,
            diagnostics,
        });
        self.cv.notify_all();
    }

    pub(crate) fn on_ws_event(&self, ev: WsHubEvent) {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        match ev {
            WsHubEvent::Connected { peer_id } => {
                st.ws_hosts.insert(
                    peer_id,
                    WsHostEntry {
                        client_kind: "ws".to_owned(),
                        bundle_hash: String::new(),
                        last_acked_gen: 0,
                        last_ack_ok: true,
                        last_ack_ms: 0,
                        last_ack_detail: None,
                    },
                );
                self.files.append_event(&DevEvent::HostConnection {
                    ts_ms: now_unix_ms(),
                    host_kind: "ws".to_owned(),
                    host_id: format!("ws-{peer_id}"),
                    connected: true,
                });
            }
            WsHubEvent::Hello { peer_id, client_kind, bundle_hash, reloaded_generation } => {
                let mut acked_gen = reloaded_generation;
                if let Some(ref cycle) = st.last_cycle {
                    let hash_matches = !bundle_hash.is_empty()
                        && cycle.web_bundle_hash.as_deref() == Some(bundle_hash.as_str());
                    if hash_matches && acked_gen < cycle.generation {
                        acked_gen = cycle.generation;
                    }
                    if client_kind == "web"
                        && st.pending_web_reload.is_some_and(|(g, _)| acked_gen >= g)
                    {
                        st.pending_web_reload = None;
                    }
                }
                let entry = st.ws_hosts.entry(peer_id).or_insert_with(|| WsHostEntry {
                    client_kind: client_kind.clone(),
                    bundle_hash: bundle_hash.clone(),
                    last_acked_gen: 0,
                    last_ack_ok: true,
                    last_ack_ms: 0,
                    last_ack_detail: None,
                });
                entry.client_kind = client_kind.clone();
                entry.bundle_hash = bundle_hash;
                if acked_gen > entry.last_acked_gen {
                    entry.last_acked_gen = acked_gen;
                    entry.last_ack_ok = true;
                    entry.last_ack_detail = None;
                }
                if acked_gen > 0 {
                    self.files.append_event(&DevEvent::HostAck {
                        ts_ms: now_unix_ms(),
                        seq: st.last_cycle.as_ref().map_or(0, |c| c.seq),
                        generation: acked_gen,
                        host_kind: client_kind,
                        host_id: format!("ws-{peer_id}"),
                        ok: true,
                        applied: true,
                        applied_ms: 0,
                        detail: None,
                    });
                }
            }
            WsHubEvent::ReloadAck { peer_id, generation, ok, applied, applied_ms, detail } => {
                let eff_gen = if generation == 0 {
                    st.last_cycle.as_ref().map_or(0, |c| c.generation)
                } else {
                    generation
                };
                let host_kind = if let Some(entry) = st.ws_hosts.get_mut(&peer_id) {
                    if eff_gen >= entry.last_acked_gen {
                        entry.last_acked_gen = eff_gen;
                        entry.last_ack_ok = ok;
                        entry.last_ack_ms = applied_ms;
                        entry.last_ack_detail = (!detail.is_empty()).then_some(detail.clone());
                    }
                    entry.client_kind.clone()
                } else {
                    "ws".to_owned()
                };
                self.files.append_event(&DevEvent::HostAck {
                    ts_ms: now_unix_ms(),
                    seq: st.last_cycle.as_ref().map_or(0, |c| c.seq),
                    generation: eff_gen,
                    host_kind,
                    host_id: format!("ws-{peer_id}"),
                    ok,
                    applied,
                    applied_ms,
                    detail: (!detail.is_empty()).then_some(detail),
                });
            }
            WsHubEvent::Disconnected { peer_id } => {
                if let Some(removed) = st.ws_hosts.remove(&peer_id) {
                    if let Some(ref cycle) = st.last_cycle
                        && cycle.ok
                        && removed.last_acked_gen < cycle.generation
                    {
                        if removed.client_kind == "web" && cycle.tier == "tier2" {
                            st.pending_web_reload = Some((cycle.generation, Instant::now()));
                        } else {
                            st.host_disconnect_err = Some((
                                cycle.generation,
                                format!("{} host (ws-{peer_id}) disconnected before acking generation {}", removed.client_kind, cycle.generation),
                            ));
                        }
                    }
                    self.files.append_event(&DevEvent::HostConnection {
                        ts_ms: now_unix_ms(),
                        host_kind: removed.client_kind,
                        host_id: format!("ws-{peer_id}"),
                        connected: false,
                    });
                }
            }
        }
        self.cv.notify_all();
    }

    pub(crate) fn on_pair_event(&self, ev: PairDaemonEvent) {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        match ev {
            PairDaemonEvent::PeerConnected { session_id } => {
                st.pair_hosts.insert(session_id, PairHostEntry { last_acked_seq: 0, last_ack_status: 0 });
                self.files.append_event(&DevEvent::HostConnection {
                    ts_ms: now_unix_ms(),
                    host_kind: "pair".to_owned(),
                    host_id: format!("pair-{session_id}"),
                    connected: true,
                });
            }
            PairDaemonEvent::PeerDisconnected { session_id } => {
                if st.pair_hosts.remove(&session_id).is_some() {
                    if let Some(ref cycle) = st.last_cycle
                        && cycle.ok
                        && let Some(target_seq) = cycle.pair_target_wire_seq
                    {
                        st.host_disconnect_err = Some((
                            cycle.generation,
                            format!("paired peer-{session_id} disconnected before acking wire seq {target_seq}"),
                        ));
                    }
                    self.files.append_event(&DevEvent::HostConnection {
                        ts_ms: now_unix_ms(),
                        host_kind: "pair".to_owned(),
                        host_id: format!("pair-{session_id}"),
                        connected: false,
                    });
                }
            }
            PairDaemonEvent::ReloadApplied { generation, wire_seq } => {
                if let Some(ref mut cycle) = st.last_cycle
                    && cycle.generation == generation
                {
                    cycle.pair_done = true;
                    cycle.pair_target_wire_seq = wire_seq;
                }
            }
            PairDaemonEvent::ReloadFailed { generation, error } => {
                if let Some(ref mut cycle) = st.last_cycle
                    && cycle.generation == generation
                {
                    cycle.pair_done = true;
                    cycle.pair_error = Some(error.clone());
                }
                self.files.append_event(&DevEvent::HostAck {
                    ts_ms: now_unix_ms(),
                    seq: st.last_cycle.as_ref().map_or(0, |c| c.seq),
                    generation,
                    host_kind: "pair".to_owned(),
                    host_id: "pair-server".to_owned(),
                    ok: false,
                    applied: false,
                    applied_ms: 0,
                    detail: Some(error),
                });
            }
            PairDaemonEvent::PeerFrameAck { session_id, acked_seq, status } => {
                let entry = st.pair_hosts.entry(session_id).or_insert(PairHostEntry {
                    last_acked_seq: 0,
                    last_ack_status: 0,
                });
                if acked_seq >= entry.last_acked_seq {
                    entry.last_acked_seq = acked_seq;
                    entry.last_ack_status = status;
                }
                let (seq, generation, applied_ms) = st.last_cycle.as_ref().map_or((0, 0, 0), |c| {
                    (c.seq, c.generation, c.built_at.elapsed().as_millis() as u64)
                });
                let ok = status == nve_wire::FRAME_ACK_STATUS_APPLIED;
                self.files.append_event(&DevEvent::HostAck {
                    ts_ms: now_unix_ms(),
                    seq,
                    generation,
                    host_kind: "pair".to_owned(),
                    host_id: format!("pair-{session_id}"),
                    ok,
                    applied: ok,
                    applied_ms,
                    detail: (!ok).then(|| format!("paired client decode error on wire seq {acked_seq}")),
                });
            }
        }
        self.cv.notify_all();
    }

    pub(crate) fn handle_request(&self, req: ControlRequest) -> ControlResponse {
        match req {
            ControlRequest::Status => {
                let st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                build_status_response(&st)
            }
            ControlRequest::Settle { paths, timeout_ms, wait_for, require_host } => {
                self.handle_settle(paths, timeout_ms, wait_for, require_host)
            }
        }
    }

    fn handle_settle(
        &self,
        paths: Vec<PathBuf>,
        timeout_ms: u64,
        wait_for: WaitForMode,
        require_host: bool,
    ) -> ControlResponse {
        let (target_scan_epoch, outside) = {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let mut outside_path = None;
            for p in &paths {
                let canon = std::fs::canonicalize(p).unwrap_or_else(|_| p.clone());
                if !st.watched_roots.iter().any(|root| canon.starts_with(root)) {
                    outside_path = Some((p.clone(), st.watched_roots.clone()));
                    break;
                }
            }
            if let Some((bad, roots)) = outside_path {
                (0, Some((bad, roots)))
            } else {
                st.next_scan_epoch += 1;
                (st.next_scan_epoch, None)
            }
        };

        if let Some((bad, roots)) = outside {
            let watched_roots: Vec<String> = roots.iter().map(|r| r.display().to_string()).collect();
            return make_error_resp(
                "outside_watch_roots",
                "tier3",
                0,
                0,
                0,
                Vec::new(),
                watched_roots,
                format!("'{}' is outside watched Rust roots; hot reload will not trigger for this file", bad.display()),
                Some("Tier-3 host/runtime/ABI changes require rebuilding the host shell, or restart `nve dev` with `--watch <dir>`.".to_owned()),
            );
        }

        let _ = self.trigger_tx.send(WatchTrigger::ForceScan { paths, target_scan_epoch });

        let deadline = Instant::now() + Duration::from_millis(timeout_ms.max(50));
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if st.scan_epoch >= target_scan_epoch
                && !st.in_flight
                && let Some(resp) = evaluate_settled(&st, wait_for, require_host)
            {
                return resp;
            }
            let now = Instant::now();
            if now >= deadline {
                return build_timeout_response(&st);
            }
            let wait_dur = (deadline - now).min(Duration::from_millis(100));
            let (guard, _) = self.cv.wait_timeout(st, wait_dur).unwrap_or_else(|e| e.into_inner());
            st = guard;
        }
    }
}
