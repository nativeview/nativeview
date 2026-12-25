//! File-watcher event loop and Tier-1/Tier-2 classification dispatch for `nv dev`.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossbeam_channel::{select, unbounded, Receiver, Sender};
use notify::{Config, RecommendedWatcher, RecursiveMode, Watcher};

use crate::pair::PairControlMsg;

use super::control::{DevCoordinator, WatchTrigger};
use super::live::{Live, WatchSnapshot};
use super::tier1::Tier1;
use super::tty::DevLogSink;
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
    pub initial_ok: bool,
    pub initial_snapshot: WatchSnapshot,
    pub ws_hub: Arc<DevWsHub>,
    pub pair_tx_slot: Arc<Mutex<Option<Sender<PairControlMsg>>>>,
    pub coord: Arc<DevCoordinator>,
    pub trigger_rx: Receiver<WatchTrigger>,
    pub skia_ready_tx: Sender<()>,
    pub dev_log: Arc<DevLogSink>,
}

/// Runs the blocking `notify` + `ForceScan` watch loop for `nv dev`, dispatching Tier-1 `view!`
/// hot-patches or Tier-2 incremental rebuilds.
pub(crate) fn run_watch_loop<FBuild, FPair, FWebSync>(
    state: WatchLoopState,
    build_once: FBuild,
    start_pair_server: FPair,
    sync_standalone_web: FWebSync,
) where
    FBuild: Fn(u64, &[PathBuf], &str, Option<&str>, &[u8]) -> bool,
    FPair: Fn(),
    FWebSync: Fn(),
{
    let WatchLoopState {
        workspace_root,
        watch_roots,
        web_asset_paths,
        excluded_dirs,
        force_tier2_for_web,
        sync_standalone_web_on_tier1,
        initial_ok,
        initial_snapshot,
        ws_hub,
        pair_tx_slot,
        coord,
        trigger_rx,
        skia_ready_tx,
        dev_log,
    } = state;

    let mut has_built_once = initial_ok;
    let mut live = Live::new(&workspace_root, coord.sources());
    let tier1 = Tier1 {
        ws_hub,
        pair_tx_slot: Arc::clone(&pair_tx_slot),
        coord: Arc::clone(&coord),
        dev_log: Arc::clone(&dev_log),
    };
    if has_built_once {
        live.adopt_snapshot(initial_snapshot);
    } else {
        live.record_failed(initial_snapshot);
    }
    // Builds what is saved now, attaching the place-remap table from the running build to the new
    // snapshot so Tier-2 reloads preserve reactive signal state across line/column shifts.
    let rebuild = |live: &mut Live, has_built_once: &mut bool, generation: u64, paths: &[PathBuf], why: &str| {
        let snapshot = Live::snapshot(&watch_roots, &web_asset_paths, &excluded_dirs, paths);
        let place_remap = if *has_built_once {
            live.place_remap_to(&snapshot)
        } else {
            Vec::new()
        };
        if !build_once(generation, paths, "tier2", Some(why), &place_remap) {
            live.record_failed(snapshot);
            return;
        }
        live.adopt_snapshot(snapshot);
        if !std::mem::replace(has_built_once, true) {
            start_pair_server();
            let _ = skia_ready_tx.try_send(());
        }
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
    dev_log.info(&format!(
        "Watching {} root(s) ({} cached .rs file(s) for Tier-1 hot-patch; Ctrl-C to stop)...",
        watch_roots.len(),
        live.len()
    ));
    loop {
        let mut changed_paths: Vec<PathBuf> = Vec::new();
        let mut force_scan_epoch: Option<u64> = None;
        let mut rebuild_because: Option<String> = None;
        let mut show_reply: Option<Sender<Option<String>>> = None;

        select! {
            recv(notify_rx) -> ev => {
                if let Ok(Ok(event)) = ev {
                    collect_relevant_paths(&event, &watch_roots, &excluded_dirs, &mut changed_paths);
                    if changed_paths.is_empty() {
                        continue;
                    }
                    std::thread::sleep(Duration::from_millis(40));
                    drain_notify_events(&notify_rx, &watch_roots, &excluded_dirs, &mut changed_paths);
                }
            }
            recv(trigger_rx) -> trig => {
                match trig {
                    Ok(WatchTrigger::ForceScan { paths, target_scan_epoch }) => {
                        force_scan_epoch = Some(target_scan_epoch);
                        drain_notify_events(&notify_rx, &watch_roots, &excluded_dirs, &mut changed_paths);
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
                        rebuild_because = Some(why);
                    }
                    // Several hosts can refuse the same edits, and one build is enough.
                    Ok(WatchTrigger::HostNeedsBuild { refused, .. }) if refused <= built_generation => continue,
                    Ok(WatchTrigger::HostNeedsBuild { why, .. }) => {
                        rebuild_because = Some(why);
                    }
                    Ok(WatchTrigger::Show(show)) if show.is_too_late() => {}
                    Ok(WatchTrigger::Show(Show::Preview { path, text, reply, .. })) => {
                        let shown = live.preview(path, &text).and_then(|()| live.message(generation + 1));
                        if let Ok(message) = &shown {
                            generation += 1;
                            tier1.preview(message, generation);
                        }
                        // What was shown before stays.
                        let _ = reply.send(shown.err());
                    }
                    Ok(WatchTrigger::Show(Show::EndPreview { reply })) => {
                        if live.end_preview() {
                            generation += 1;
                            show_saved(&live, &tier1, generation);
                        }
                        let _ = reply.send(None);
                    }
                    Ok(WatchTrigger::Show(Show::Saved { paths, reply })) => {
                        for path in paths {
                            if !changed_paths.contains(&path) {
                                changed_paths.push(path);
                            }
                        }
                        show_reply = Some(reply);
                    }
                    Ok(WatchTrigger::Shutdown) => {
                        if let Some(tx) = pair_tx_slot
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .as_ref()
                        {
                            let _ = tx.send(PairControlMsg::Shutdown);
                        }
                        break;
                    }
                    Err(_) => break,
                }
            }
        }

        if let Some(why) = rebuild_because {
            generation += 1;
            built_generation = generation;
            rebuild(&mut live, &mut has_built_once, generation, &[], &why);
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
            if let Some(reply) = show_reply.take() {
                let _ = reply.send(saved.as_ref().err().cloned());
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
                    rebuild(&mut live, &mut has_built_once, generation, &changed_paths, &reason);
                }
                Ok((_, changed)) if changed.is_empty() => {
                    dev_log.info(&format!("[watch] {first} — nothing on screen is different (no-op)"));
                    if was_trying {
                        show_saved(&live, &tier1, generation);
                    } else {
                        generation -= 1;
                    }
                    coord.record_noop(generation, &changed_paths);
                }
                Ok((message, changed)) => {
                    tier1.save(&message, generation, &changed, since);
                    if sync_standalone_web_on_tier1 {
                        sync_standalone_web();
                    }
                }
            }
        }
        // The system was faster to report the file, and it is built or shown already. Something that was
        // tried out before the save can have come behind that.
        if let Some(reply) = show_reply {
            if live.end_preview() {
                generation += 1;
                show_saved(&live, &tier1, generation);
            }
            let _ = reply.send(live.has_failed().then(|| "the build failed".to_owned()));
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
