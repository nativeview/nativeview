//! Race-free `Settle` coordinator tracking builds, WebSocket `ReloadAck`s, and paired `FrameAck`s.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;

use super::session::{CompilerDiagnostic, DevSessionFiles};
pub(crate) use super::settle::{ControlRequest, ControlResponse, WaitForMode};
use super::settle::{
    build_status_response, build_timeout_response, evaluate_settled, make_error_resp,
};
use super::ws::DevWsHub;
use crate::debug::rpc::DebugRpcState;
use crate::source::{SharedSources, Show};

mod cycles;
mod hosts;

/// Wake trigger sent from the control server or TTY shortcut reader into the `nv dev` watch loop.
#[derive(Debug)]
pub(crate) enum WatchTrigger {
    ForceScan {
        paths: Vec<PathBuf>,
        target_scan_epoch: u64,
    },
    ForceRebuild {
        why: String,
    },
    /// A host cannot show the saved edits of generation `refused`.
    HostNeedsBuild {
        refused: u64,
        why: String,
    },
    /// A tool changed the source, or shows how it would look.
    Show(Show),
    Shutdown,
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
    pub last_acked_gen: u64,
    pub last_ack_ms: u64,
}

pub(crate) struct CoordinatorState {
    pub pid: u32,
    pub package: String,
    pub watched_roots: Vec<PathBuf>,
    pub scan_epoch: u64,
    pub next_scan_epoch: u64,
    pub next_seq: u64,
    pub in_flight: bool,
    pub last_cycle: Option<CycleSnapshot>,
    pub ws_hosts: HashMap<u64, WsHostEntry>,
    pub devtools_peers: HashSet<u64>,
    pub pair_hosts: HashMap<u32, PairHostEntry>,
    pub pending_web_reloads: HashMap<u64, (usize, Instant)>,
    pub host_disconnect_err: Option<(u64, String)>,
}

/// Thread-safe coordinator shared by the watch loop, WS/pair event pumps, and control server.
pub(crate) struct DevCoordinator {
    inner: Mutex<CoordinatorState>,
    cv: Condvar,
    files: Arc<DevSessionFiles>,
    trigger_tx: Sender<WatchTrigger>,
    debug_rpc: DebugRpcState,
}

impl DevCoordinator {
    #[cfg(test)]
    pub(crate) fn new(
        package: String,
        watched_roots: Vec<PathBuf>,
        files: Arc<DevSessionFiles>,
        trigger_tx: Sender<WatchTrigger>,
    ) -> Arc<Self> {
        Self::with_library_roots(package, watched_roots, Vec::new(), None, files, trigger_tx)
    }

    pub(crate) fn with_library_roots(
        package: String,
        watched_roots: Vec<PathBuf>,
        library_roots: Vec<PathBuf>,
        app_root: Option<PathBuf>,
        files: Arc<DevSessionFiles>,
        trigger_tx: Sender<WatchTrigger>,
    ) -> Arc<Self> {
        let canon_roots: Vec<PathBuf> = watched_roots
            .into_iter()
            .map(|p| nativeview_cargo::canonicalize_preserving_missing(&p))
            .collect();
        let debug_rpc = DebugRpcState::with_library_roots(&canon_roots, &library_roots, app_root);
        Arc::new(Self {
            inner: Mutex::new(CoordinatorState {
                pid: std::process::id(),
                package,
                watched_roots: canon_roots,
                scan_epoch: 0,
                next_scan_epoch: 0,
                next_seq: 0,
                in_flight: false,
                last_cycle: None,
                ws_hosts: HashMap::new(),
                devtools_peers: HashSet::new(),
                pair_hosts: HashMap::new(),
                pending_web_reloads: HashMap::new(),
                host_disconnect_err: None,
            }),
            cv: Condvar::new(),
            files,
            trigger_tx,
            debug_rpc,
        })
    }

    pub(crate) fn sources(&self) -> SharedSources {
        self.debug_rpc.sources.clone()
    }

    pub(crate) fn attach_ws_hub(&self, hub: Arc<DevWsHub>) {
        self.debug_rpc.attach_ws_hub(hub);
    }

    pub(crate) fn mark_pair_send_failed(&self, generation: u64, error: String) {
        {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(ref mut cycle) = st.last_cycle
                && cycle.generation == generation
            {
                cycle.pair_done = true;
                cycle.pair_error = Some(error);
            }
        }
        self.cv.notify_all();
    }

    pub(crate) fn mark_scan_completed(&self, epoch: u64) {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if epoch > st.scan_epoch {
            st.scan_epoch = epoch;
        }
        self.cv.notify_all();
    }

    #[cfg(test)]
    pub(crate) fn last_cycle(&self) -> Option<CycleSnapshot> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .last_cycle
            .clone()
    }

    pub(crate) fn handle_request(&self, req: ControlRequest) -> ControlResponse {
        match req {
            ControlRequest::Status => {
                let st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                build_status_response(&st)
            }
            ControlRequest::Settle {
                paths,
                timeout_ms,
                wait_for,
                require_host,
            } => self.handle_settle(paths, timeout_ms, wait_for, require_host),
            ControlRequest::Debug {
                host_id,
                request,
                timeout_ms,
            } => self.debug_rpc.dispatch(
                &self.inner,
                &self.trigger_tx,
                host_id.as_deref(),
                request,
                timeout_ms,
            ),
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
                let canon = nativeview_cargo::canonicalize_preserving_missing(p);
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
            let watched_roots: Vec<String> =
                roots.iter().map(|r| r.display().to_string()).collect();
            return make_error_resp(
                "outside_watch_roots",
                "tier3",
                0,
                0,
                0,
                Vec::new(),
                watched_roots,
                format!("'{}' is outside watched Rust roots; hot reload will not trigger for this file", bad.display()),
                Some("Tier-3 host/runtime/ABI changes require rebuilding the host shell, or restart `nv dev` with `--watch <dir>`.".to_owned()),
            );
        }

        let _ = self.trigger_tx.send(WatchTrigger::ForceScan {
            paths,
            target_scan_epoch,
        });

        let deadline = Instant::now() + Duration::from_millis(timeout_ms.clamp(50, 600_000));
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
            let (guard, _) = self
                .cv
                .wait_timeout(st, wait_dur)
                .unwrap_or_else(|e| e.into_inner());
            st = guard;
        }
    }
}
