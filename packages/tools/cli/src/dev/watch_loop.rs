//! File-watcher event loop and Tier-1/Tier-2 classification dispatch for `nv dev`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossbeam_channel::{select, unbounded, Receiver, Sender};
use nativeview_edit::StepId;
use notify::{Config, RecommendedWatcher, RecursiveMode, Watcher};

use crate::pair::PairControlMsg;

use super::control::{DevCoordinator, WatchTrigger};
use super::live::{Live, WatchSnapshot};
use super::tier1::Tier1;
use super::tty::DevLogSink;
use super::watch::{collect_relevant_paths, drain_notify_events};
use super::ws::DevWsHub;
use crate::source::{RollbackReport, Show, ShowReply};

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
    pub(crate) fn ok(native_ok: bool, web_hash: Option<String>) -> Self {
        Self { native_ok, web_hash, error: None, web_error: None }
    }

    pub(crate) fn with_web_error(
        native_ok: bool,
        web_hash: Option<String>,
        web_error: Option<String>,
    ) -> Self {
        Self { native_ok, web_hash, error: None, web_error }
    }

    pub(crate) fn failed(error: impl Into<String>) -> Self {
        Self { native_ok: false, web_hash: None, error: Some(error.into()), web_error: None }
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

/// Runs the blocking `notify` + `ForceScan` watch loop for `nv dev`, dispatching Tier-1 `view!`
/// hot-patches or Tier-2 incremental rebuilds.
pub(crate) fn run_watch_loop<FBuild, FPair, FWebSync>(
    state: WatchLoopState,
    build_once: FBuild,
    start_pair_server: FPair,
    sync_standalone_web: FWebSync,
) where
    FBuild: Fn(u64, &[PathBuf], &str, Option<&str>, &BuildRemap) -> BuildOutcome,
    FPair: Fn(),
    FWebSync: Fn() -> Option<String>,
{
    let WatchLoopState {
        workspace_root,
        watch_roots,
        web_asset_paths,
        excluded_dirs,
        force_tier2_for_web,
        sync_standalone_web_on_tier1,
        initial_outcome,
        initial_snapshot,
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
    let mut last_build_prev_web_failed = false;
    let mut live = Live::new(&workspace_root, coord.sources());
    let tier1 = Tier1 {
        ws_hub,
        pair_tx_slot: Arc::clone(&pair_tx_slot),
        coord: Arc::clone(&coord),
        dev_log: Arc::clone(&dev_log),
    };
    if let Some(ref hash) = initial_outcome.web_hash {
        live.adopt_web_snapshot(hash, &initial_snapshot);
    }
    if initial_outcome.native_ok {
        live.adopt_native_snapshot(1, initial_snapshot);
    } else {
        live.record_failed(initial_snapshot);
    }
    // Builds what is saved now, attaching independent place-remap tables for native hosts and
    // per-`bundle_hash` web tabs.
    let rebuild = |live: &mut Live, has_built_once: &mut bool, generation: u64, paths: &[PathBuf], why: &str| -> BuildOutcome {
        let snapshot = Live::snapshot(&watch_roots, &web_asset_paths, &excluded_dirs, paths);
        let remap = if *has_built_once {
            let (native_base_gen, native_remap) = live.compute_place_remap(&snapshot);
            let web_remaps = live.compute_web_place_remaps(&snapshot);
            BuildRemap { native_base_gen, native_remap, web_remaps }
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
        let mut show_replies: Vec<ShowReply> = Vec::new();
        let mut verify_replies: Vec<(StepId, String, ShowReply)> = Vec::new();
        let mut shutdown = false;

        let apply_trigger = |trig: Result<WatchTrigger, _>,
                                 live: &mut Live,
                                 generation: &mut u64,
                                 changed_paths: &mut Vec<PathBuf>,
                                 force_scan_epoch: &mut Option<u64>,
                                 rebuild_because: &mut Option<String>,
                                 show_replies: &mut Vec<ShowReply>,
                                 verify_replies: &mut Vec<(StepId, String, ShowReply)>,
                                 shutdown: &mut bool| {
            match trig {
                Ok(WatchTrigger::ForceScan { paths, target_scan_epoch }) => {
                    *force_scan_epoch = Some(target_scan_epoch);
                    drain_notify_events(&notify_rx, &watch_roots, &excluded_dirs, changed_paths);
                    for p in live.disk_changed_paths(&watch_roots, &web_asset_paths, &excluded_dirs, &paths) {
                        if !changed_paths.contains(&p) {
                            changed_paths.push(p);
                        }
                    }
                }
                Ok(WatchTrigger::ForceRebuild { why }) => {
                    *rebuild_because = Some(why);
                }
                // Several hosts can refuse the same edits, and one build is enough.
                Ok(WatchTrigger::HostNeedsBuild { refused, .. }) if refused <= built_generation => {}
                Ok(WatchTrigger::HostNeedsBuild { why, .. }) => {
                    *rebuild_because = Some(why);
                }
                Ok(WatchTrigger::Show(show)) if show.is_too_late() => {}
                Ok(WatchTrigger::Show(Show::Preview { path, text, reply, .. })) => {
                    let shown = live.preview(path, &text).and_then(|()| live.message(*generation + 1));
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
                Ok(WatchTrigger::Show(Show::Saved { paths, reply, rollback_on_failure })) => {
                    for path in paths {
                        if !changed_paths.contains(&path) {
                            changed_paths.push(path);
                        }
                    }
                    match rollback_on_failure {
                        Some((step_id, label)) => verify_replies.push((step_id, label, reply)),
                        None => show_replies.push(reply),
                    }
                }
                Ok(WatchTrigger::Shutdown) => {
                    if let Some(tx) = pair_tx_slot.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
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
                &mut show_replies,
                &mut verify_replies,
                &mut shutdown,
            );
        } else {
            select! {
                recv(notify_rx) -> ev => {
                    if let Ok(Ok(event)) = ev {
                        collect_relevant_paths(&event, &watch_roots, &excluded_dirs, &mut changed_paths);
                        if changed_paths.is_empty() {
                            continue;
                        }
                        std::thread::sleep(Duration::from_millis(40));
                        drain_notify_events(&notify_rx, &watch_roots, &excluded_dirs, &mut changed_paths);
                        // Drain ONLY leading `Show::Saved` triggers that arrived during the 40ms
                        // debounce window so `show_replies` / `verify_replies` get this save's
                        // exact outcome, while preserving any subsequent non-`Saved` trigger.
                        while let Ok(trig) = trigger_rx.try_recv() {
                            match trig {
                                WatchTrigger::Show(Show::Saved { paths, reply, rollback_on_failure }) => {
                                    for path in paths {
                                        if !changed_paths.contains(&path) {
                                            changed_paths.push(path);
                                        }
                                    }
                                    match rollback_on_failure {
                                        Some((step_id, label)) => verify_replies.push((step_id, label, reply)),
                                        None => show_replies.push(reply),
                                    }
                                }
                                other => {
                                    pending_trigger = Some(other);
                                    break;
                                }
                            }
                        }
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
                        &mut show_replies,
                        &mut verify_replies,
                        &mut shutdown,
                    );
                    if !show_replies.is_empty() || !verify_replies.is_empty() {
                        while let Ok(next_trig) = trigger_rx.try_recv() {
                            match next_trig {
                                WatchTrigger::Show(Show::Saved {
                                    paths,
                                    reply,
                                    rollback_on_failure,
                                }) => {
                                    for path in paths {
                                        if !changed_paths.contains(&path) {
                                            changed_paths.push(path);
                                        }
                                    }
                                    match rollback_on_failure {
                                        Some((step_id, label)) => {
                                            verify_replies.push((step_id, label, reply));
                                        }
                                        None => show_replies.push(reply),
                                    }
                                }
                                other => {
                                    pending_trigger = Some(other);
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }
        if shutdown {
            break;
        }

        if let Some(why) = rebuild_because {
            generation += 1;
            built_generation = generation;
            let prev_web_failed = web_was_failing;
            let outcome = rebuild(&mut live, &mut has_built_once, generation, &[], &why);
            web_was_failing = outcome.web_error.is_some();
            last_build_outcome = outcome.clone();
            last_build_prev_web_failed = prev_web_failed;
            for reply in show_replies.drain(..) {
                let _ = reply.send(Ok(Some(why.clone())));
            }
            if finish_verified_replies(
                &coord,
                &mut live,
                &dev_log,
                &mut verify_replies,
                &outcome,
                prev_web_failed,
            ) {
                web_was_failing = prev_web_failed;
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
                live.save(&changed_paths).and_then(|changed| Ok((live.message(generation)?, changed)))
            };
            for reply in show_replies.drain(..) {
                let _ = reply.send(Ok(saved.as_ref().err().cloned()));
            }
            let first = changed_paths[0].display();
            match saved {
                Err(reason) => {
                    if was_trying {
                        show_saved(&live, &tier1, generation);
                        generation += 1;
                    }
                    dev_log.info(&format!("[tier-2] {first} ({reason}) — rebuilding..."));
                    built_generation = generation;
                    let prev_web_failed = web_was_failing;
                    let outcome =
                        rebuild(&mut live, &mut has_built_once, generation, &changed_paths, &reason);
                    web_was_failing = outcome.web_error.is_some();
                    last_build_outcome = outcome.clone();
                    last_build_prev_web_failed = prev_web_failed;
                    if finish_verified_replies(
                        &coord,
                        &mut live,
                        &dev_log,
                        &mut verify_replies,
                        &outcome,
                        prev_web_failed,
                    ) {
                        web_was_failing = prev_web_failed;
                        follow_up_paths = live.disk_changed_paths(
                            &watch_roots,
                            &web_asset_paths,
                            &excluded_dirs,
                            &[],
                        );
                    }
                }
                Ok((_, changed)) if changed.is_empty() => {
                    dev_log.info(&format!("[watch] {first} — nothing on screen is different (no-op)"));
                    if was_trying {
                        show_saved(&live, &tier1, generation);
                    } else {
                        generation -= 1;
                    }
                    coord.record_noop(generation, &changed_paths);
                    for (_, _, reply) in verify_replies.drain(..) {
                        let _ = reply.send(Ok(None));
                    }
                }
                Ok((message, changed)) => {
                    tier1.save(&message, generation, &changed, since);
                    if sync_standalone_web_on_tier1 {
                        let web_snap = Live::snapshot(
                            &watch_roots,
                            &web_asset_paths,
                            &excluded_dirs,
                            &changed_paths,
                        );
                        if let Some(hash) = sync_standalone_web() {
                            live.adopt_web_snapshot(&hash, &web_snap);
                        }
                    }
                    for (_, _, reply) in verify_replies.drain(..) {
                        let _ = reply.send(Ok(None));
                    }
                }
            }
        }
        // The system was faster to report the file, and it is built or shown already. Something that was
        // tried out before the save can have come behind that.
        if !show_replies.is_empty() || !verify_replies.is_empty() {
            if live.end_preview() {
                generation += 1;
                show_saved(&live, &tier1, generation);
            }
            let failed = live.has_failed().then(|| "the build failed".to_owned());
            for reply in show_replies {
                let _ = reply.send(Ok(failed.clone()));
            }
            if !verify_replies.is_empty() {
                if finish_verified_replies(
                    &coord,
                    &mut live,
                    &dev_log,
                    &mut verify_replies,
                    &last_build_outcome,
                    last_build_prev_web_failed,
                ) {
                    web_was_failing = last_build_prev_web_failed;
                    follow_up_paths = live.disk_changed_paths(
                        &watch_roots,
                        &web_asset_paths,
                        &excluded_dirs,
                        &[],
                    );
                }
            }
        }

        if let Some(epoch) = force_scan_epoch {
            coord.mark_scan_completed(epoch);
        }
    }
}

/// Shows what is saved, after something else was tried out.
fn show_saved(live: &Live, tier1: &Tier1, generation: u64) {
    if let Ok(message) = live.message(generation) {
        tier1.preview(&message, generation);
    }
}

/// Resolves build-verified replies (e.g. `AddVariant`): on build success reports `Ok(None)`; on
/// native or web build failure automatically rolls back the exact [`StepId`]s of the failed
/// variant edits on disk and reports the compiler explanation. Returns `true` when files were
/// rolled back so the watch loop immediately scans for any pre-existing unbuilt saves (or native
/// resync after a web-only failure).
fn finish_verified_replies(
    coord: &DevCoordinator,
    live: &mut Live,
    dev_log: &DevLogSink,
    verify_replies: &mut Vec<(StepId, String, ShowReply)>,
    outcome: &BuildOutcome,
    prev_web_failed: bool,
) -> bool {
    if verify_replies.is_empty() {
        return false;
    }
    if outcome.is_verified_ok(prev_web_failed) {
        if outcome.web_error.is_some() && prev_web_failed {
            dev_log.info(
                "[tier-2] native build succeeded; ignoring pre-existing web build error for variant verification",
            );
        }
        for (_, _, reply) in verify_replies.drain(..) {
            let _ = reply.send(Ok(None));
        }
        return false;
    }
    let why = outcome.failure_reason();
    let step_ids: Vec<StepId> = verify_replies.iter().map(|(id, _, _)| *id).collect();
    // Bind outside `match` so the `SharedSources` MutexGuard is dropped BEFORE
    // `live.mark_rolled_back` acquires `self.sources.lock()` inside `edits_of`.
    let rollback = coord.sources().lock().rollback_steps(&step_ids);
    match rollback {
        Ok(RollbackReport::Reverted(restored)) => {
            live.mark_rolled_back(&restored, outcome.native_ok);
            dev_log.error(&format!(
                "[tier-2] build failed ({why}); automatically rolled back {} file(s)",
                restored.len()
            ));
            for (_, label, reply) in verify_replies.drain(..) {
                let _ = reply.send(Err(format!(
                    "rolled back {label} because the build failed: {why}"
                )));
            }
            true
        }
        Ok(RollbackReport::AlreadyUndone) => {
            live.mark_rolled_back(&[], outcome.native_ok);
            dev_log.error(&format!(
                "[tier-2] build failed ({why}); variant step was already undone"
            ));
            for (_, label, reply) in verify_replies.drain(..) {
                let _ = reply.send(Err(format!(
                    "build failed for {label} (already undone): {why}"
                )));
            }
            true
        }
        Ok(RollbackReport::Conflicted(paths)) => {
            let names: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
            dev_log.error(&format!(
                "[tier-2] build failed ({why}); skipped rollback because newer edits overlapped {}",
                names.join(", ")
            ));
            for (_, label, reply) in verify_replies.drain(..) {
                let _ = reply.send(Err(format!(
                    "build failed for {label} ({why}); skipped automatic rollback to preserve newer edits in {}",
                    names.join(", ")
                )));
            }
            false
        }
        Err(rb_err) => {
            dev_log.error(&format!(
                "[tier-2] build failed ({why}); rollback also failed: {rb_err}"
            ));
            for (_, label, reply) in verify_replies.drain(..) {
                let _ = reply.send(Err(format!(
                    "build failed for {label} ({why}), and automatic rollback failed: {rb_err}"
                )));
            }
            false
        }
    }
}
