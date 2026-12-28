//! What `nv dev` did with a change: built it, showed it without a build, or failed.

use std::path::{Path, PathBuf};
use std::time::Instant;

use super::super::session::{CompilerDiagnostic, DevEvent, now_unix_ms};
use super::{CycleSnapshot, DevCoordinator};

impl DevCoordinator {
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
            // Whoever waits for the change before this one goes on waiting for it.
            let is_awaited = st.last_cycle.as_ref().is_some_and(|cycle| {
                cycle.ok
                    && cycle.tier != "noop"
                    && st
                        .ws_hosts
                        .values()
                        .any(|h| h.last_acked_gen < cycle.generation)
            });
            let noop = (!is_awaited).then(|| CycleSnapshot {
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
            if noop.is_some() {
                st.last_cycle = noop;
            }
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
}
