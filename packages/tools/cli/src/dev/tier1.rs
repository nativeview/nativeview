//! Sends changes to the hosts that they show without a build.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crossbeam_channel::Sender;
use nativeview_engine::HotPatchMsg;

use super::control::DevCoordinator;
use super::tty::DevLogSink;
use super::ws::DevWsHub;
use crate::pair::PairControlMsg;

pub(crate) struct Tier1 {
    pub(crate) ws_hub: Arc<DevWsHub>,
    pub(crate) pair_tx_slot: Arc<Mutex<Option<Sender<PairControlMsg>>>>,
    pub(crate) coord: Arc<DevCoordinator>,
    pub(crate) dev_log: Arc<DevLogSink>,
}

impl Tier1 {
    fn pair_tx(&self) -> Option<Sender<PairControlMsg>> {
        self.pair_tx_slot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn send_paired(&self, message: &HotPatchMsg, generation: u64, is_preview: bool) {
        if let Some(tx) = self.pair_tx()
            && let Ok(message) = message.to_bytes()
            && tx
                .send(PairControlMsg::Tier1 {
                    generation,
                    message,
                    is_preview,
                })
                .is_err()
        {
            self.coord
                .mark_pair_send_failed(generation, "pairing session thread exited".to_owned());
        }
    }

    /// Shows something that is not saved, or what is saved again after it. It is no build cycle that
    /// anybody waits for, and never needs a build.
    pub(crate) fn preview(&self, message: &HotPatchMsg, generation: u64) {
        self.ws_hub.preview(message);
        self.send_paired(message, generation, true);
    }

    /// Shows saved files, with what the log says about each. The coordinator learns the generation
    /// before the hosts get it.
    pub(crate) fn save(
        &self,
        message: &HotPatchMsg,
        generation: u64,
        changed: &[(PathBuf, String)],
        since: Instant,
    ) {
        let paths: Vec<PathBuf> = changed.iter().map(|(path, _)| path.clone()).collect();
        let seq = self.coord.begin_cycle(generation, "tier1", &paths, None);
        let elapsed_ms = since.elapsed().as_millis() as u64;
        let has_pair = self.pair_tx().is_some();
        self.coord.record_built(
            seq, generation, "tier1", &paths, elapsed_ms, None, None, 0, has_pair,
        );
        self.ws_hub.broadcast(message);
        self.send_paired(message, generation, false);
        for (path, log) in changed {
            let message = format!(
                "[tier-1] {}: {log} in {elapsed_ms}ms (0 cargo build)",
                path.display()
            );
            self.dev_log.info(&message);
            let _ = self.ws_hub.broadcast(&HotPatchMsg::DevStatus {
                message,
                latency_ms: elapsed_ms,
            });
        }
    }
}
