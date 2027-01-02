//! File-watcher event loop and Tier-1/Tier-2 classification dispatch for `nv dev`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, select, unbounded};
use notify::{Config, RecommendedWatcher, RecursiveMode, Watcher};

use crate::pair::PairControlMsg;

use super::control::{DevCoordinator, WatchTrigger};
use super::live::{Live, WatchSnapshot};
use super::tier1::Tier1;
use super::tty::DevLogSink;
use super::verify::{
    BgVerifier, SavedBatch, finish_verified_replies, handle_already_seen_saved,
    prepare_tier2_batch, queue_tier1_verified,
};
use super::watch::{collect_relevant_paths, drain_notify_events};
use super::ws::DevWsHub;
use crate::source::Show;

/// Shared runtime handles consumed by [`run_watch_loop`].
pub(crate) struct WatchLoopState {
    pub workspace_root: PathBuf,
    pub watch_roots: Vec<PathBuf>,
    pub web_asset_paths: Vec<PathBuf>,
    pub excluded_dirs: Vec<PathBuf>,
    pub force_tier2_for_web: bool,
    pub sync_standalone_web_on_tier1: bool,
    pub initial_outcome: BuildOutcome,
    pub initial_snapshot: WatchSnapshot,
    pub ws_hub: Arc<DevWsHub>,
    pub pair_tx_slot: Arc<Mutex<Option<Sender<PairControlMsg>>>>,
    pub coord: Arc<DevCoordinator>,
    pub trigger_rx: Receiver<WatchTrigger>,
    pub skia_ready_tx: Sender<()>,
    pub dev_log: Arc<DevLogSink>,
}

/// Per-target place remaps computed for one Tier-2 rebuild: native hosts remap from
/// `native_base_gen`, while each web tab remaps from the snapshot matching its `bundle_hash`.
#[derive(Debug, Default)]
pub(crate) struct BuildRemap {
    pub native_base_gen: u64,
    pub native_remap: Vec<u8>,
    pub web_remaps: HashMap<String, Vec<u8>>,
}

/// Per-target result of one Tier-2 rebuild cycle.
#[derive(Debug, Clone)]
pub(crate) struct BuildOutcome {
    pub native_ok: bool,
    /// Content hash of the newly published web bundle when the web build succeeded.
    pub web_hash: Option<String>,
    /// Compiler / build error message when `native_ok` is `false`.
    pub error: Option<String>,
    /// Web WASM build error when web target is enabled and failed (even if native succeeded).
    pub web_error: Option<String>,
}

impl BuildOutcome {
    #[cfg(test)]
    pub(crate) fn ok(native_ok: bool, web_hash: Option<String>) -> Self {
        Self {
            native_ok,
            web_hash,
            error: None,
            web_error: None,
        }
    }

    pub(crate) fn with_web_error(
        native_ok: bool,
        web_hash: Option<String>,
        web_error: Option<String>,
    ) -> Self {
        Self {
            native_ok,
            web_hash,
            error: None,
            web_error,
        }
    }

    pub(crate) fn failed(error: impl Into<String>) -> Self {
        Self {
            native_ok: false,
            web_hash: None,
            error: Some(error.into()),
            web_error: None,
        }
    }

    /// Returns `true` if this build outcome passed verification for a variant step.
    ///
    /// A web-only build failure does not roll back a desktop variant if web was already broken
    /// before the variant step (`prev_web_failed == true`); standalone web mode reports web errors
    /// with `native_ok = false`, which always fails verification.
    pub(crate) fn is_verified_ok(&self, prev_web_failed: bool) -> bool {
        self.native_ok && (self.web_error.is_none() || prev_web_failed)
    }

    pub(crate) fn failure_reason(&self) -> &str {
        self.error
            .as_deref()
            .or(self.web_error.as_deref())
            .unwrap_or("compiler error")
    }
}

/// Watch-loop state whose initial build snapshot has already been adopted into [`Live`] and
/// `coord.sources()`, preventing DevTools `SourceRequest` races before the loop thread starts.
pub(crate) struct PreparedWatchLoop {
    state: WatchLoopState,
    live: Live,
    last_tier2_fingerprint: Option<u64>,
}

impl WatchLoopState {
    /// Synchronously adopts `initial_snapshot` into [`Live`] and `coord.sources()` before the
    /// watch loop runs or is spawned on a background thread.
    pub(crate) fn prepare(mut self) -> PreparedWatchLoop {
        let initial_snapshot = std::mem::take(&mut self.initial_snapshot);
        let mut live = Live::new(&self.workspace_root, self.coord.sources());
        if let Some(ref hash) = self.initial_outcome.web_hash {
            live.adopt_web_snapshot(hash, &initial_snapshot);
        }
        if self.initial_outcome.native_ok {
            live.adopt_native_snapshot(1, initial_snapshot);
        } else {
            live.record_failed(initial_snapshot);
        }
        let last_tier2_fingerprint = Some(self.coord.sources().lock().content_fingerprint());
        PreparedWatchLoop { state: self, live, last_tier2_fingerprint }
    }
}

/// Runs the blocking `notify` + `ForceScan` watch loop for `nv dev`, dispatching Tier-1 `view!`
/// hot-patches or Tier-2 incremental rebuilds.
#[cfg(test)]
pub(crate) fn run_watch_loop<FBuild, FPair, FWebSync>(
    state: PreparedWatchLoop,
    build_once: FBuild,
    start_pair_server: FPair,
    sync_standalone_web: FWebSync,
) where
    FBuild: Fn(u64, &[PathBuf], &str, Option<&str>, &BuildRemap) -> BuildOutcome,
    FPair: Fn(),
    FWebSync: Fn() -> Option<String>,
{
    run_watch_loop_with_verifier(
        state,
        build_once,
        start_pair_server,
        sync_standalone_web,
        BgVerifier::disabled(),
    );
}

/// Like [`run_watch_loop`], wiring an explicit debounced [`BgVerifier`] for Tier-1 structural
/// edits (real verify-only `cargo check` in `nv dev`, injectable mocks in unit tests).
pub(crate) fn run_watch_loop_with_verifier<FBuild, FPair, FWebSync>(
    state: PreparedWatchLoop,
    build_once: FBuild,
    start_pair_server: FPair,
    sync_standalone_web: FWebSync,
    mut bg_verifier: BgVerifier,
) where
    FBuild: Fn(u64, &[PathBuf], &str, Option<&str>, &BuildRemap) -> BuildOutcome,
    FPair: Fn(),
    FWebSync: Fn() -> Option<String>,
{
    let PreparedWatchLoop {
        state,
        mut live,
        mut last_tier2_fingerprint,
    } = state;
    let WatchLoopState {
        workspace_root: _,
        watch_roots,
        web_asset_paths,
        excluded_dirs,
        force_tier2_for_web,
        sync_standalone_web_on_tier1,
        initial_outcome,
        initial_snapshot: _,
        ws_hub,
        pair_tx_slot,
        coord,
        trigger_rx,
        skia_ready_tx,
        dev_log,
    } = state;

    let mut has_built_once = initial_outcome.native_ok;
    let mut web_was_failing = initial_outcome.web_error.is_some();
    let mut last_build_outcome = initial_outcome.clone();
    let mut last_build_prev_web_failed = initial_outcome.web_error.is_some();
    let tier1 = Tier1 {
        ws_hub,
        pair_tx_slot: Arc::clone(&pair_tx_slot),
        coord: Arc::clone(&coord),
        dev_log: Arc::clone(&dev_log),
    };

    let sync_web_after_tier1 = |live: &mut Live, changed: &[PathBuf]| {
        if sync_standalone_web_on_tier1 {
            let web_snap = Live::snapshot(&watch_roots, &web_asset_paths, &excluded_dirs, changed);
            if let Some(hash) = sync_standalone_web() {
                live.adopt_web_snapshot(&hash, &web_snap);
            }
        }
    };

    // Builds what is saved now, attaching independent place-remap tables for native hosts and
    // per-`bundle_hash` web tabs.
    let rebuild = |live: &mut Live,
                   has_built_once: &mut bool,
                   generation: u64,
                   paths: &[PathBuf],
                   why: &str|
     -> BuildOutcome {
        let snapshot = Live::snapshot(&watch_roots, &web_asset_paths, &excluded_dirs, paths);
        let remap = if *has_built_once {
            let (native_base_gen, native_remap) = live.compute_place_remap(&snapshot);
            let web_remaps = live.compute_web_place_remaps(&snapshot);
            BuildRemap {
                native_base_gen,
                native_remap,
                web_remaps,
            }
        } else {
            BuildRemap::default()
        };
        let outcome = build_once(generation, paths, "tier2", Some(why), &remap);
        if let Some(ref hash) = outcome.web_hash {
            live.adopt_web_snapshot(hash, &snapshot);
        }
        if !outcome.native_ok {
            live.record_failed(snapshot);
            return outcome;
        }
        live.adopt_native_snapshot(generation, snapshot);
        if !std::mem::replace(has_built_once, true) {
            start_pair_server();
            let _ = skia_ready_tx.try_send(());
        }
        outcome
    };

    let (notify_tx, notify_rx) = unbounded();
    let mut watcher = RecommendedWatcher::new(
        move |res| {
            let _ = notify_tx.send(res);
        },
        Config::default(),
    )
    .expect("create file watcher");
    for root in &watch_roots {
        if root.exists() {
            let _ = watcher.watch(root, RecursiveMode::Recursive);
        }
    }

    let mut generation = 1u64;
    let mut built_generation = generation;
    let mut pending_trigger: Option<WatchTrigger> = None;
    let mut follow_up_paths: Vec<PathBuf> = Vec::new();
    dev_log.info(&format!(
        "Watching {} root(s) ({} cached .rs file(s) for Tier-1 hot-patch; Ctrl-C to stop)...",
        watch_roots.len(),
        live.len()
    ));
    loop {
        let mut changed_paths: Vec<PathBuf> = Vec::new();
        let mut force_scan_epoch: Option<u64> = None;
        let mut rebuild_because: Option<String> = None;
        let mut batch = SavedBatch::default();
        let mut shutdown = false;

        let apply_trigger = |trig: Result<WatchTrigger, _>,
                             live: &mut Live,
                             generation: &mut u64,
                             changed_paths: &mut Vec<PathBuf>,
                             force_scan_epoch: &mut Option<u64>,
                             rebuild_because: &mut Option<String>,
                             batch: &mut SavedBatch,
                             shutdown: &mut bool| {
            match trig {
                Ok(WatchTrigger::ForceScan {
                    paths,
                    target_scan_epoch,
                }) => {
                    *force_scan_epoch = Some(target_scan_epoch);
                    drain_notify_events(&notify_rx, &watch_roots, &excluded_dirs, changed_paths);
                    for p in live.disk_changed_paths(
                        &watch_roots,
                        &web_asset_paths,
                        &excluded_dirs,
                        &paths,
                    ) {
                        if !changed_paths.contains(&p) {
                            changed_paths.push(p);
                        }
                    }
                }
                Ok(WatchTrigger::ForceRebuild { why }) => {
                    *rebuild_because = Some(why);
                }
                // Several hosts can refuse the same edits, and one build is enough.
                Ok(WatchTrigger::HostNeedsBuild { refused, .. }) if refused <= built_generation => {
                }
                Ok(WatchTrigger::HostNeedsBuild { why, .. }) => {
                    *rebuild_because = Some(why);
                }
                Ok(WatchTrigger::Show(show)) if show.is_too_late() => {}
                Ok(WatchTrigger::Show(Show::Preview {
                    path,
                    text,
                    precomputed_edits,
                    reply,
                    ..
                })) => {
                    let shown = live
                        .preview_with_edits(path, &text, precomputed_edits)
                        .and_then(|()| live.message(*generation + 1));
                    if let Ok(message) = &shown {
                        *generation += 1;
                        tier1.preview(message, *generation);
                    }
                    // What was shown before stays.
                    let _ = reply.send(Ok(shown.err()));
                }
                Ok(WatchTrigger::Show(Show::EndPreview { reply })) => {
                    if live.end_preview() {
                        *generation += 1;
                        show_saved(live, &tier1, *generation);
                    }
                    let _ = reply.send(Ok(None));
                }
                Ok(WatchTrigger::Show(Show::Saved {
                    paths,
                    reply,
                    verify,
                })) => {
                    for path in paths {
                        if !changed_paths.contains(&path) {
                            changed_paths.push(path);
                        }
                    }
                    batch.push_saved(reply, verify);
                }
                Ok(WatchTrigger::Shutdown) => {
                    if let Some(tx) = pair_tx_slot
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .as_ref()
                    {
                        let _ = tx.send(PairControlMsg::Shutdown);
                    }
                    *shutdown = true;
                }
                Err(_) => *shutdown = true,
            }
        };

        if !follow_up_paths.is_empty() {
            changed_paths = std::mem::take(&mut follow_up_paths);
        } else if let Some(trig) = pending_trigger.take() {
            apply_trigger(
                Ok(trig),
                &mut live,
                &mut generation,
                &mut changed_paths,
                &mut force_scan_epoch,
                &mut rebuild_because,
                &mut batch,
                &mut shutdown,
            );
        } else {
            select! {
                recv(bg_verifier.outcome_rx()) -> outcome => {
                    if let Ok(outcome) = outcome {
                        follow_up_paths = bg_verifier.handle_outcome(
                            outcome,
                            &coord,
                            &mut live,
                            &tier1,
                            &dev_log,
                            &mut generation,
                            sync_web_after_tier1,
                        );
                    }
                    continue;
                }
                recv(notify_rx) -> ev => {
                    if let Ok(Ok(event)) = ev {
                        collect_relevant_paths(&event, &watch_roots, &excluded_dirs, &mut changed_paths);
                        if changed_paths.is_empty() {
                            continue;
                        }
                        std::thread::sleep(Duration::from_millis(40));
                        drain_notify_events(&notify_rx, &watch_roots, &excluded_dirs, &mut changed_paths);
                        drain_leading_saved(&trigger_rx, &mut changed_paths, &mut batch, &mut pending_trigger);
                    }
                }
                recv(trigger_rx) -> trig => {
                    apply_trigger(
                        trig,
                        &mut live,
                        &mut generation,
                        &mut changed_paths,
                        &mut force_scan_epoch,
                        &mut rebuild_because,
                        &mut batch,
                        &mut shutdown,
                    );
                    if !batch.is_empty() {
                        drain_leading_saved(&trigger_rx, &mut changed_paths, &mut batch, &mut pending_trigger);
                    }
                }
            }
        }
        if shutdown {
            break;
        }

        if let Some(why) = rebuild_because {
            // Both `ForceRebuild` and `HostNeedsBuild` drain any pending unverified Studio steps
            // so a failing Tier-2 build rolls them back cleanly instead of orphaning them.
            prepare_tier2_batch(&mut bg_verifier, &mut batch, &why, true);
            generation += 1;
            built_generation = generation;
            let prev_web_failed = web_was_failing;
            let outcome = rebuild(&mut live, &mut has_built_once, generation, &[], &why);
            web_was_failing = outcome.web_error.is_some();
            if last_build_outcome.web_error.is_none() || outcome.web_error.is_none() {
                last_build_prev_web_failed = prev_web_failed;
            }
            last_build_outcome = outcome.clone();
            last_tier2_fingerprint = Some(coord.sources().lock().content_fingerprint());
            if outcome.is_verified_ok(prev_web_failed) {
                bg_verifier.clear_after_tier2_success();
            }
            if finish_verified_replies(
                &coord,
                &mut live,
                &tier1,
                &dev_log,
                &mut batch.tier2_sync,
                &outcome,
                prev_web_failed,
            ) {
                web_was_failing = prev_web_failed;
                last_tier2_fingerprint = None;
                follow_up_paths =
                    live.disk_changed_paths(&watch_roots, &web_asset_paths, &excluded_dirs, &[]);
            }
            if let Some(epoch) = force_scan_epoch {
                coord.mark_scan_completed(epoch);
            }
            continue;
        }

        // What a tool saved is seen a second time when the system reports it.
        changed_paths.retain(|path| live.is_new(path));
        if !changed_paths.is_empty() {
            // What was tried out ends with the save. The message about the save says so too: what was
            // there before is not shown in between.
            let was_trying = live.end_preview();
            generation += 1;
            let since = Instant::now();
            let saved = if force_tier2_for_web {
                Err("standalone web PWA requires WASM rebuild".to_owned())
            } else if !has_built_once {
                Err("awaiting first successful build".to_owned())
            } else {
                live.save(&changed_paths)
                    .and_then(|changed| Ok((live.message(generation)?, changed)))
            };
            let first = changed_paths[0].display();
            match saved {
                Err(reason) => {
                    let triggered_by_verified = batch.has_verified_steps();
                    prepare_tier2_batch(
                        &mut bg_verifier,
                        &mut batch,
                        &reason,
                        triggered_by_verified,
                    );
                    if was_trying {
                        show_saved(&live, &tier1, generation);
                        generation += 1;
                    }
                    dev_log.info(&format!("[tier-2] {first} ({reason}) — rebuilding..."));
                    built_generation = generation;
                    let prev_web_failed = web_was_failing;
                    let outcome = rebuild(
                        &mut live,
                        &mut has_built_once,
                        generation,
                        &changed_paths,
                        &reason,
                    );
                    web_was_failing = outcome.web_error.is_some();
                    last_build_outcome = outcome.clone();
                    last_build_prev_web_failed = prev_web_failed;
                    last_tier2_fingerprint = Some(coord.sources().lock().content_fingerprint());
                    if outcome.is_verified_ok(prev_web_failed) {
                        bg_verifier.clear_after_tier2_success();
                    } else if !triggered_by_verified && bg_verifier.has_pending() {
                        // External disk edit failed Tier-2 while unverified Studio steps existed:
                        // re-arm background verification so those steps are never left orphaned.
                        bg_verifier.rearm_if_pending(&coord.sources());
                    }
                    if finish_verified_replies(
                        &coord,
                        &mut live,
                        &tier1,
                        &dev_log,
                        &mut batch.tier2_sync,
                        &outcome,
                        prev_web_failed,
                    ) {
                        web_was_failing = prev_web_failed;
                        last_tier2_fingerprint = None;
                        follow_up_paths = live.disk_changed_paths(
                            &watch_roots,
                            &web_asset_paths,
                            &excluded_dirs,
                            &[],
                        );
                    }
                }
                Ok((_, changed)) if changed.is_empty() => {
                    last_tier2_fingerprint = None;
                    dev_log.info(&format!(
                        "[watch] {first} — nothing on screen is different (no-op)"
                    ));
                    if was_trying {
                        show_saved(&live, &tier1, generation);
                    } else {
                        generation -= 1;
                    }
                    coord.record_noop(generation, &changed_paths);
                    queue_tier1_verified(&coord, &mut bg_verifier, &mut batch);
                }
                Ok((message, changed)) => {
                    last_tier2_fingerprint = None;
                    tier1.save(&message, generation, &changed, since);
                    sync_web_after_tier1(&mut live, &changed_paths);
                    queue_tier1_verified(&coord, &mut bg_verifier, &mut batch);
                }
            }
        }
        // The system was faster to report the file, and it is built or shown already. Something that was
        // tried out before the save can have come behind that.
        if !batch.is_empty() {
            if live.end_preview() {
                generation += 1;
                show_saved(&live, &tier1, generation);
            }
            if handle_already_seen_saved(
                &coord,
                &mut live,
                &tier1,
                &dev_log,
                &mut bg_verifier,
                &mut batch,
                &last_build_outcome,
                last_build_prev_web_failed,
                last_tier2_fingerprint,
            ) {
                web_was_failing = last_build_prev_web_failed;
                last_tier2_fingerprint = None;
                follow_up_paths =
                    live.disk_changed_paths(&watch_roots, &web_asset_paths, &excluded_dirs, &[]);
            }
        }

        if let Some(epoch) = force_scan_epoch {
            coord.mark_scan_completed(epoch);
        }
    }
}

/// Drains ONLY leading `Show::Saved` triggers queued in `trigger_rx`, stashing any subsequent
/// non-`Saved` trigger into `pending_trigger` to preserve exact trigger ordering.
fn drain_leading_saved(
    trigger_rx: &Receiver<WatchTrigger>,
    changed_paths: &mut Vec<PathBuf>,
    batch: &mut SavedBatch,
    pending_trigger: &mut Option<WatchTrigger>,
) {
    while let Ok(trig) = trigger_rx.try_recv() {
        match trig {
            WatchTrigger::Show(Show::Saved {
                paths,
                reply,
                verify,
            }) => {
                for path in paths {
                    if !changed_paths.contains(&path) {
                        changed_paths.push(path);
                    }
                }
                batch.push_saved(reply, verify);
            }
            other => {
                *pending_trigger = Some(other);
                break;
            }
        }
    }
}

/// Shows what is saved, after something else was tried out.
fn show_saved(live: &Live, tier1: &Tier1, generation: u64) {
    if let Ok(message) = live.message(generation) {
        tier1.preview(&message, generation);
    }
}
