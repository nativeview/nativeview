//! Debounced, verify-only background `cargo check` controller and automatic `StepId` rollback
//! for Tier-1 Studio structural edits.
//!
//! Follows Opus F9 strictly: Tier-1 structural edits broadcast `LiveTemplate` patches and reply in
//! `< 10ms` while background verification runs interruptible verify-only `cargo check` (never
//! linking or swapping the running dylib/WASM so parked live undo slots stay 100% alive). On
//! compile failure, offending `StepId`(s) roll back cleanly via `nativeview_edit`'s buried-step
//! commuting rollback and immediately re-broadcast the restored Tier-1 state.

mod batch;
pub(crate) mod cargo;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, unbounded};
use nativeview_edit::StepId;
use nativeview_engine::HotPatchMsg;

use crate::cargo_env::{AppContext, NvSdkRoot};
use crate::dev::control::DevCoordinator;
use crate::dev::live::Live;
use crate::dev::tier1::Tier1;
use crate::dev::tty::DevLogSink;
use crate::dev::web::DevWebTopology;
use crate::source::{RollbackReport, SharedSources};

pub(crate) use batch::{
    SavedBatch, finish_verified_replies, handle_already_seen_saved, prepare_tier2_batch,
    queue_tier1_verified,
};
pub(crate) use cargo::{VerifyCancelToken, VerifyRunResult};
#[cfg(test)]
pub(crate) use cargo::{build_verify_specs, run_interruptible_command};

/// Default quiet debounce window before spawning background verify-only `cargo check`.
pub(crate) const DEFAULT_VERIFY_DEBOUNCE: Duration = Duration::from_millis(300);

/// Metadata handed to a [`VerifyFn`] invocation.
#[derive(Debug, Clone)]
pub(crate) struct VerifyContext {
    /// Monotonic edit watermark epoch at the time this check was scheduled.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) epoch: u64,
    /// `xxh64` content fingerprint of all tracked Rust sources at scheduling time.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) snapshot_hash: u64,
    /// Cooperative cancellation token polled by interruptible subprocesses.
    pub(crate) cancel: VerifyCancelToken,
}

/// Injectable verification function (real interruptible verify-only `cargo check` in `nv dev`,
/// deterministic mocks in unit tests).
pub(crate) trait VerifyFn: Send + Sync + 'static {
    fn verify(&self, ctx: VerifyContext) -> VerifyRunResult;
}

impl<F> VerifyFn for F
where
    F: Fn(VerifyContext) -> Result<(), String> + Send + Sync + 'static,
{
    fn verify(&self, ctx: VerifyContext) -> VerifyRunResult {
        VerifyRunResult::Finished((self)(ctx))
    }
}

struct InterruptibleFn<F>(F);

impl<F> VerifyFn for InterruptibleFn<F>
where
    F: Fn(VerifyContext) -> VerifyRunResult + Send + Sync + 'static,
{
    fn verify(&self, ctx: VerifyContext) -> VerifyRunResult {
        (self.0)(ctx)
    }
}

/// Result produced by the background verifier thread for a specific `(epoch, snapshot_hash)`.
#[derive(Debug, Clone)]
pub(crate) struct VerifyOutcome {
    pub(crate) epoch: u64,
    pub(crate) snapshot_hash: u64,
    pub(crate) result: Result<(), String>,
    pub(crate) elapsed_ms: u64,
}

enum VerifyCmd {
    Schedule { epoch: u64, snapshot_hash: u64 },
    Cancel,
    Shutdown,
}

/// Coalescing background verification controller owned by the watch loop.
pub(crate) struct BgVerifier {
    shared_epoch: Arc<AtomicU64>,
    shutdown: Arc<AtomicBool>,
    on_start: Arc<OnceLock<Arc<dyn Fn() + Send + Sync>>>,
    active_snapshot_hash: u64,
    pending_steps: Vec<(StepId, String)>,
    cmd_tx: Option<Sender<VerifyCmd>>,
    outcome_rx: Receiver<VerifyOutcome>,
    worker: Option<JoinHandle<()>>,
}

impl BgVerifier {
    /// Creates an inert verifier (no background thread) that still tracks unverified `StepId`s
    /// for Tier-2 fallback rollback.
    #[cfg(test)]
    pub(crate) fn disabled() -> Self {
        Self {
            shared_epoch: Arc::new(AtomicU64::new(0)),
            shutdown: Arc::new(AtomicBool::new(false)),
            on_start: Arc::new(OnceLock::new()),
            active_snapshot_hash: 0,
            pending_steps: Vec::new(),
            cmd_tx: None,
            outcome_rx: crossbeam_channel::never(),
            worker: None,
        }
    }

    /// Installs a hook invoked on the worker thread right before each background check starts
    /// (used by `nv dev` to broadcast `HotPatchMsg::DevStatus { message: "Verifying…" }`).
    pub(crate) fn with_on_start(self, f: impl Fn() + Send + Sync + 'static) -> Self {
        let _ = self.on_start.set(Arc::new(f));
        self
    }

    /// Creates a live verifier running interruptible verify-only `cargo check` across every active
    /// session target (native `cdylib` + `wasm32-unknown-unknown` when `web_topology` is enabled)
    /// after [`DEFAULT_VERIFY_DEBOUNCE`].
    pub(crate) fn cargo_check(
        app: AppContext,
        sdk_root: Option<NvSdkRoot>,
        web_topology: DevWebTopology,
    ) -> Self {
        Self::with_interruptible_fn(DEFAULT_VERIFY_DEBOUNCE, move |ctx| {
            cargo::check_targets_verify_only(&app, sdk_root.as_ref(), &web_topology, &ctx.cancel)
        })
    }

    /// Creates a verifier backed by a custom [`VerifyFn`] and debounce duration.
    #[cfg(test)]
    pub(crate) fn with_fn(debounce: Duration, verify_fn: impl VerifyFn) -> Self {
        Self::spawn(debounce, verify_fn)
    }

    /// Creates a verifier backed by a cancellation-aware closure returning [`VerifyRunResult`].
    pub(crate) fn with_interruptible_fn(
        debounce: Duration,
        f: impl Fn(VerifyContext) -> VerifyRunResult + Send + Sync + 'static,
    ) -> Self {
        Self::spawn(debounce, InterruptibleFn(f))
    }

    fn spawn(debounce: Duration, verify_fn: impl VerifyFn) -> Self {
        let shared_epoch = Arc::new(AtomicU64::new(0));
        let shutdown = Arc::new(AtomicBool::new(false));
        let on_start: Arc<OnceLock<Arc<dyn Fn() + Send + Sync>>> = Arc::new(OnceLock::new());
        let (cmd_tx, cmd_rx) = unbounded::<VerifyCmd>();
        let (outcome_tx, outcome_rx) = unbounded::<VerifyOutcome>();
        let worker_epoch = Arc::clone(&shared_epoch);
        let worker_shutdown = Arc::clone(&shutdown);
        let worker_on_start = Arc::clone(&on_start);
        let worker = std::thread::Builder::new()
            .name("nv-dev-bg-verify".to_owned())
            .spawn(move || {
                run_verify_worker(
                    debounce,
                    worker_epoch,
                    worker_shutdown,
                    worker_on_start,
                    cmd_rx,
                    outcome_tx,
                    verify_fn,
                );
            })
            .ok();
        Self {
            shared_epoch,
            shutdown,
            on_start,
            active_snapshot_hash: 0,
            pending_steps: Vec::new(),
            cmd_tx: Some(cmd_tx),
            outcome_rx,
            worker,
        }
    }

    /// Receiver selected alongside `notify_rx` and `trigger_rx` inside the watch loop.
    pub(crate) fn outcome_rx(&self) -> &Receiver<VerifyOutcome> {
        &self.outcome_rx
    }

    /// Returns `true` when there is at least one unverified Studio `StepId` waiting in the queue.
    pub(crate) fn has_pending(&self) -> bool {
        !self.pending_steps.is_empty()
    }

    /// Enqueues newly applied Tier-1 `(StepId, label)` pairs and (re-)arms the coalescing
    /// debounce timer for `snapshot_hash`.
    pub(crate) fn enqueue_steps(
        &mut self,
        steps: impl IntoIterator<Item = (StepId, String)>,
        snapshot_hash: u64,
    ) {
        let mut added = false;
        for (id, label) in steps {
            if !self
                .pending_steps
                .iter()
                .any(|(existing, _)| *existing == id)
            {
                self.pending_steps.push((id, label));
            }
            added = true;
        }
        if added || !self.pending_steps.is_empty() {
            self.schedule(snapshot_hash);
        }
    }

    /// Called after any non-structural Tier-1 save or undo. Prunes undone `StepId`s, attaches any
    /// follow-up non-structural `StepId`s into the pending batch so blame stays accurate, and
    /// bumps the watermark epoch so stale in-flight checks never roll back a newer fix.
    pub(crate) fn on_non_structural_save(
        &mut self,
        sources: &SharedSources,
        attach: impl IntoIterator<Item = (StepId, String)>,
    ) {
        let (still_pending, snapshot_hash) = {
            let guard = sources.lock();
            self.pending_steps
                .retain(|(id, _)| guard.has_undo_step(*id));
            if !self.pending_steps.is_empty() {
                for (id, label) in attach {
                    if guard.has_undo_step(id)
                        && !self
                            .pending_steps
                            .iter()
                            .any(|(existing, _)| *existing == id)
                    {
                        self.pending_steps.push((id, label));
                    }
                }
            }
            (!self.pending_steps.is_empty(), guard.content_fingerprint())
        };
        if still_pending {
            self.schedule(snapshot_hash);
        } else {
            self.cancel();
        }
    }

    /// Re-arms background verification on the latest tracked snapshot if any unverified
    /// `pending_steps` survived a cancelled/failed external-edit Tier-2 build.
    pub(crate) fn rearm_if_pending(&mut self, sources: &SharedSources) {
        self.on_non_structural_save(sources, std::iter::empty());
    }

    /// Drains all currently unverified `StepId`s to attach onto a Tier-2 `rebuild(...)`
    /// (`HostNeedsBuild`, `ForceRebuild`, `NeedsBuild` structural fallback, or `Tier2Sync`),
    /// cancelling any in-flight check immediately so it releases Cargo's `target/` lock.
    pub(crate) fn take_pending_for_tier2(&mut self) -> Vec<(StepId, String)> {
        self.cancel();
        std::mem::take(&mut self.pending_steps)
    }

    /// Clears pending unverified `StepId`s after a full Tier-2 build compiled cleanly.
    pub(crate) fn clear_after_tier2_success(&mut self) {
        self.cancel();
        self.pending_steps.clear();
    }

    /// Supersedes any pending debounce timer or in-flight check by bumping the watermark epoch.
    pub(crate) fn cancel(&mut self) {
        self.shared_epoch.fetch_add(1, Ordering::AcqRel);
        self.active_snapshot_hash = 0;
        if let Some(ref tx) = self.cmd_tx {
            let _ = tx.send(VerifyCmd::Cancel);
        }
    }

    fn schedule(&mut self, snapshot_hash: u64) {
        let epoch = self.shared_epoch.fetch_add(1, Ordering::AcqRel) + 1;
        self.active_snapshot_hash = snapshot_hash;
        if let Some(ref tx) = self.cmd_tx {
            let _ = tx.send(VerifyCmd::Schedule {
                epoch,
                snapshot_hash,
            });
        }
    }

    /// Processes a completed [`VerifyOutcome`] on the watch loop thread. Syncs all tracked files
    /// from disk BEFORE trusting `outcome` (preventing stale checks from rolling back external
    /// fixes made before FSEvents fires). On failure, clears any active preview, rolls back
    /// unverified `StepId`s on disk, re-broadcasts clean Tier-1 `SourceEdits`, and triggers
    /// standalone web PWA sync when enabled.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn handle_outcome(
        &mut self,
        outcome: VerifyOutcome,
        coord: &DevCoordinator,
        live: &mut Live,
        tier1: &Tier1,
        dev_log: &DevLogSink,
        generation: &mut u64,
        mut on_tier1_web_sync: impl FnMut(&mut Live, &[PathBuf]),
    ) -> Vec<PathBuf> {
        let cur_epoch = self.shared_epoch.load(Ordering::Acquire);
        if outcome.epoch != cur_epoch
            || outcome.snapshot_hash != self.active_snapshot_hash
            || self.pending_steps.is_empty()
        {
            return Vec::new();
        }

        // Sync tracked files from disk before trusting `Ok` or `Err`: an external save may have
        // already landed before FSEvents delivered the change.
        let (fresh_hash, has_remaining) = {
            let shared = coord.sources();
            let mut sources = shared.lock();
            let fresh_hash = sources.sync_all_from_disk();
            if fresh_hash != outcome.snapshot_hash {
                self.pending_steps
                    .retain(|(id, _)| sources.has_undo_step(*id));
                (fresh_hash, !self.pending_steps.is_empty())
            } else {
                (fresh_hash, true)
            }
        };
        if fresh_hash != outcome.snapshot_hash {
            if has_remaining {
                self.schedule(fresh_hash);
            } else {
                self.cancel();
            }
            return Vec::new();
        }

        match outcome.result {
            Ok(()) => {
                let count = self.pending_steps.len();
                self.pending_steps.clear();
                let message = format!(
                    "Background check passed ({count} structural edit{} verified)",
                    if count == 1 { "" } else { "s" }
                );
                dev_log.info(&format!("[verify] {message} in {}ms", outcome.elapsed_ms));
                let _ = tier1.ws_hub.broadcast(&HotPatchMsg::DevStatus {
                    message,
                    latency_ms: outcome.elapsed_ms,
                });
                Vec::new()
            }
            Err(diag) => {
                let failed = std::mem::take(&mut self.pending_steps);
                self.cancel();
                let step_ids: Vec<StepId> = failed.iter().map(|(id, _)| *id).collect();
                let labels: Vec<String> = failed.into_iter().map(|(_, lbl)| lbl).collect();
                let action_desc = labels.join(", ");
                let since = Instant::now();
                let rollback = coord.sources().lock().rollback_steps(&step_ids);
                match rollback {
                    Ok(RollbackReport::Reverted(restored)) => {
                        live.mark_rolled_back(&restored, false);
                        let was_previewing = live.end_preview();
                        let mut follow_up = Vec::new();
                        if !restored.is_empty() {
                            match live.save(&restored) {
                                Ok(changed) => {
                                    if !changed.is_empty() || was_previewing {
                                        *generation += 1;
                                        if let Ok(msg) = live.message(*generation) {
                                            tier1.save(&msg, *generation, &changed, since);
                                        }
                                    }
                                    if !changed.is_empty() {
                                        on_tier1_web_sync(live, &restored);
                                    }
                                }
                                Err(_) => {
                                    if was_previewing {
                                        *generation += 1;
                                        if let Ok(msg) = live.message(*generation) {
                                            tier1.preview(&msg, *generation);
                                        }
                                    }
                                    follow_up = restored;
                                }
                            }
                        } else if was_previewing {
                            *generation += 1;
                            if let Ok(msg) = live.message(*generation) {
                                tier1.preview(&msg, *generation);
                            }
                        }
                        let message = format!(
                            "Rolled back {action_desc} because background check failed: {diag}"
                        );
                        dev_log.error(&format!("[verify] {message}"));
                        let _ = tier1.ws_hub.broadcast(&HotPatchMsg::DevStatus {
                            message,
                            latency_ms: outcome.elapsed_ms,
                        });
                        follow_up
                    }
                    Ok(RollbackReport::AlreadyUndone) => {
                        dev_log.info(&format!(
                            "[verify] background check failed ({diag}); {action_desc} was already undone"
                        ));
                        Vec::new()
                    }
                    Ok(RollbackReport::Conflicted(paths)) => {
                        let names: Vec<String> =
                            paths.iter().map(|p| p.display().to_string()).collect();
                        let message = format!(
                            "Background check failed for {action_desc} ({diag}); skipped rollback to preserve newer edits in {}",
                            names.join(", ")
                        );
                        dev_log.error(&format!("[verify] {message}"));
                        let _ = tier1.ws_hub.broadcast(&HotPatchMsg::DevStatus {
                            message,
                            latency_ms: outcome.elapsed_ms,
                        });
                        Vec::new()
                    }
                    Err(rb_err) => {
                        let message = format!(
                            "Background check failed for {action_desc} ({diag}), and rollback failed: {rb_err}"
                        );
                        dev_log.error(&format!("[verify] {message}"));
                        let _ = tier1.ws_hub.broadcast(&HotPatchMsg::DevStatus {
                            message,
                            latency_ms: outcome.elapsed_ms,
                        });
                        Vec::new()
                    }
                }
            }
        }
    }
}

impl Drop for BgVerifier {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        self.shared_epoch.fetch_add(1, Ordering::AcqRel);
        if let Some(tx) = self.cmd_tx.take() {
            let _ = tx.send(VerifyCmd::Shutdown);
        }
        if let Some(handle) = self.worker.take()
            && !std::thread::panicking()
        {
            let _ = handle.join();
        }
    }
}

fn run_verify_worker(
    debounce: Duration,
    shared_epoch: Arc<AtomicU64>,
    shutdown: Arc<AtomicBool>,
    on_start: Arc<OnceLock<Arc<dyn Fn() + Send + Sync>>>,
    cmd_rx: Receiver<VerifyCmd>,
    outcome_tx: Sender<VerifyOutcome>,
    verify_fn: impl VerifyFn,
) {
    let mut pending: Option<(u64, u64, Instant)> = None;
    loop {
        if shutdown.load(Ordering::Acquire) {
            break;
        }
        let cmd = match pending {
            None => match cmd_rx.recv() {
                Ok(cmd) => Some(cmd),
                Err(_) => break,
            },
            Some((_, _, run_at)) => {
                let wait = run_at.saturating_duration_since(Instant::now());
                match cmd_rx.recv_timeout(wait) {
                    Ok(cmd) => Some(cmd),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        };

        match cmd {
            Some(VerifyCmd::Shutdown) => break,
            Some(VerifyCmd::Cancel) => {
                pending = None;
            }
            Some(VerifyCmd::Schedule {
                epoch,
                snapshot_hash,
            }) => {
                if epoch >= shared_epoch.load(Ordering::Acquire) {
                    pending = Some((epoch, snapshot_hash, Instant::now() + debounce));
                }
            }
            None => {
                let Some((epoch, snapshot_hash, _)) = pending.take() else {
                    continue;
                };
                if shutdown.load(Ordering::Acquire) || shared_epoch.load(Ordering::Acquire) != epoch
                {
                    continue;
                }
                let cancel =
                    VerifyCancelToken::new(Arc::clone(&shared_epoch), Arc::clone(&shutdown), epoch);
                if let Some(notify_start) = on_start.get() {
                    notify_start();
                }
                let t0 = Instant::now();
                let run_res = verify_fn.verify(VerifyContext {
                    epoch,
                    snapshot_hash,
                    cancel,
                });
                let elapsed_ms = t0.elapsed().as_millis() as u64;
                if let VerifyRunResult::Finished(result) = run_res
                    && !shutdown.load(Ordering::Acquire)
                    && shared_epoch.load(Ordering::Acquire) == epoch
                {
                    let _ = outcome_tx.send(VerifyOutcome {
                        epoch,
                        snapshot_hash,
                        result,
                        elapsed_ms,
                    });
                }
            }
        }
    }
}
