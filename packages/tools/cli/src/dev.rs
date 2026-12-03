//! `nve dev` — 2-tier hot-reload daemon with optional `--skia` desktop preview, portable Rust
//! `--web` WASM dev builds, `--pair` live `NveWireFrame` streaming, worktree-scoped `session.json`
//! + `events.jsonl`, bi-directional host `ReloadAck`/`FrameAck`, and `nve dev wait` barrier.

use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use crossbeam_channel::{bounded, select, unbounded, Sender};
use notify::{Config, RecommendedWatcher, RecursiveMode, Watcher};
use nve_engine::HotPatchMsg;

#[path = "dev_skia.rs"]
mod dev_skia;
#[path = "dev_watch.rs"]
mod dev_watch;

use crate::cargo_diag;
use crate::cargo_env;
use crate::dev_control::{DevCoordinator, WatchTrigger};
use crate::dev_session::{now_unix_ms, DevEvent, DevSessionFiles, DevSessionInfo};
use crate::dev_wait::DevControlServer;
use crate::dev_ws::{DevWsHub, WsHubEvent};
use crate::pair::{self, PairControlMsg, PairDaemonEvent};
use crate::rsx_diff;
use crate::static_http;
use crate::web_shell::{self, WebShellToolchain};
#[cfg(test)]
use dev_skia::{resolve_explicit_skia_shell_bin, skia_shell_args, ChildProcessGuard};
use dev_skia::{run_skia_shell_subprocess, wait_for_skia_launch_ready};
pub(crate) use dev_watch::{
    classify_watch_changes, collect_relevant_paths, drain_notify_events, dylib_path_for_package_in,
    make_dylib_reload_msg, resolve_watch_roots, web_dev_redirect, ws_bind_addr,
};
#[cfg(test)]
use dev_watch::{default_watch_dir_for_package_in, is_relevant_source_path, should_trigger_rebuild};
#[cfg(test)]
use std::process::Command as ProcessCommand;

pub(crate) struct DevOptions {
    pub package: String,
    pub watch: Vec<PathBuf>,
    pub host: String,
    pub port: u16,
    pub web: bool,
    pub web_port: u16,
    pub no_web: bool,
    pub skia: bool,
    pub pair: bool,
    pub pair_udp_port: u16,
    pub pair_ws_port: u16,
    pub pair_token: Option<String>,
    pub auto_ports: bool,
}

#[cfg(test)]
pub(crate) fn default_watch_dir_for_package(package: &str) -> PathBuf {
    let meta = cargo_env::load_cargo_metadata(None).ok();
    default_watch_dir_for_package_in(meta.as_ref(), package)
}

pub(crate) fn cmd_dev(opts: DevOptions) {
    let meta = cargo_env::load_cargo_metadata(None).ok();
    let repo_root = cargo_env::workspace_root_from_meta(meta.as_ref());
    let web_shell_dir = repo_root.join("hosts").join("web-shell");
    let watch_roots = resolve_watch_roots(&opts.watch, meta.as_ref(), &opts.package);
    let rebuild_web = !opts.no_web
        && (opts.web
            || (!opts.skia && !opts.pair && web_shell_dir.join("Cargo.toml").is_file()));

    let ws_port_req = if opts.auto_ports { 0 } else { opts.port };
    let web_port_req = if opts.auto_ports { 0 } else { opts.web_port };
    let pair_udp_req = if opts.auto_ports { 0 } else { opts.pair_udp_port };
    let pair_ws_req = if opts.auto_ports { 0 } else { opts.pair_ws_port };

    let (target_dir, dylib_lib_name) = match meta.as_ref() {
        Some(m) => {
            let lib = cargo_env::find_package(m, &opts.package)
                .and_then(|p| p.cdylib_name.clone())
                .unwrap_or_else(|| opts.package.replace('-', "_"));
            (m.target_directory.clone(), lib)
        }
        None => (
            cargo_env::resolve_cargo_target_dir_or_fallback(&repo_root),
            opts.package.replace('-', "_"),
        ),
    };

    let session_files = Arc::new(
        DevSessionFiles::create(&target_dir, &repo_root, &opts.package).unwrap_or_else(|e| {
            eprintln!("error: {e}");
            std::process::exit(1);
        }),
    );

    let (trigger_tx, trigger_rx) = unbounded::<WatchTrigger>();
    let coord = DevCoordinator::new(
        opts.package.clone(),
        watch_roots.clone(),
        Arc::clone(&session_files),
        trigger_tx,
    );
    let control_server = DevControlServer::bind(Arc::clone(&coord)).unwrap_or_else(|e| {
        eprintln!("error: {e}");
        std::process::exit(1);
    });

    // Clean up `session.json` on Ctrl-C / SIGTERM so killed daemons leave zero stale discovery files.
    spawn_shutdown_signal_cleaner(Arc::clone(&session_files));

    // Bind WS hub FIRST so ephemeral `--port 0` / `--auto-ports` resolves before web redirects and skia args.
    let (ws_ev_tx, ws_ev_rx) = unbounded::<WsHubEvent>();
    let ws_hub = Arc::new(
        DevWsHub::bind(&ws_bind_addr(&opts.host, ws_port_req), ws_ev_tx).unwrap_or_else(|e| {
            eprintln!("error: {e}");
            std::process::exit(1);
        }),
    );
    let ws_port = ws_hub.local_addr().port();
    let client_ws_url = crate::pair::pair_format::format_ws_url(&opts.host, ws_port);
    let coord_ws = Arc::clone(&coord);
    std::thread::Builder::new()
        .name("nve-dev-ws-events".to_owned())
        .spawn(move || {
            while let Ok(ev) = ws_ev_rx.recv() {
                coord_ws.on_ws_event(ev);
            }
        })
        .ok();

    let web_lock = Arc::new(RwLock::new(()));
    let mut resolved_web_port: Option<u16> = None;
    if rebuild_web {
        let web_bind = ws_bind_addr(&opts.host, web_port_req);
        let listener = match TcpListener::bind(&web_bind) {
            Ok(l) => l,
            Err(e) => {
                eprintln!("error: failed to bind web-shell HTTP {web_bind}: {e}");
                std::process::exit(1);
            }
        };
        let actual_web_port = listener.local_addr().map(|a| a.port()).unwrap_or(web_port_req);
        resolved_web_port = Some(actual_web_port);
        let redirect: static_http::Redirect =
            Arc::new(move |target, host| web_dev_redirect(target, host, ws_port));
        let lock = Arc::clone(&web_lock);
        let serve_root = web_shell_dir.clone();
        std::thread::spawn(move || {
            static_http::serve(listener, serve_root, lock, Some(redirect));
        });
    }

    println!("nve dev — 2-Tier Hot Reload Daemon");
    println!("  package: {}", opts.package);
    println!("  watch:   {} root(s) (primary: {})", watch_roots.len(), watch_roots[0].display());
    println!("  ws:      ws://{}:{ws_port} (local: {client_ws_url})", opts.host);
    println!("  control: {} (events: {})", control_server.local_addr(), session_files.events_path().display());
    if let Some(wp) = resolved_web_port {
        println!("  web:     http://127.0.0.1:{wp}/ (dev bundle, rebuilt on save; pass --no-web to skip)");
    }
    if opts.skia {
        println!("  preview: live desktop window enabled (--skia)");
    }
    if opts.pair {
        println!("  pair:    enabled (udp:{pair_udp_req}, tcp/ws:{pair_ws_req})");
    }
    println!();

    let session_info = Arc::new(Mutex::new(DevSessionInfo {
        pid: std::process::id(),
        started_ts_ms: now_unix_ms(),
        repo_root: repo_root.clone(),
        package: opts.package.clone(),
        watched_roots: watch_roots.clone(),
        ws_url: client_ws_url.clone(),
        ws_port,
        web_url: resolved_web_port.map(|p| format!("http://127.0.0.1:{p}/")),
        web_port: resolved_web_port,
        pair_ws_url: None,
        pair_udp_addr: None,
        pair_token: None,
        pair_uri: None,
        pair_cert_hash: None,
        control_addr: control_server.local_addr().to_string(),
        events_path: session_files.events_path().to_path_buf(),
    }));
    let _ = session_files.write_session_info(&session_info.lock().unwrap_or_else(|e| e.into_inner()));

    let dylib_path = Arc::new(Mutex::new(dylib_path_for_package_in(
        &target_dir,
        &dylib_lib_name,
    )));
    let web_out_dir = web_shell_dir.join("pkg").join("dev");
    let web_toolchain_slot: Arc<Mutex<Option<WebShellToolchain>>> = Arc::new(Mutex::new(None));
    let pair_tx_slot: Arc<Mutex<Option<Sender<PairControlMsg>>>> = Arc::new(Mutex::new(None));
    let (skia_ready_tx, skia_ready_rx) = bounded::<()>(1);

    let build_once = {
        let package = opts.package.clone();
        let meta_for_build = meta.clone();
        let dylib_for_build = Arc::clone(&dylib_path);
        let repo_root_for_build = repo_root.clone();
        let target_dir_for_build = target_dir.clone();
        let web_out_for_build = web_out_dir.clone();
        let web_toolchain_slot = Arc::clone(&web_toolchain_slot);
        let ws_hub = Arc::clone(&ws_hub);
        let pair_tx_slot = Arc::clone(&pair_tx_slot);
        let web_lock = Arc::clone(&web_lock);
        let coord = Arc::clone(&coord);
        move |generation: u64, files: &[PathBuf], tier: &str, reason: Option<&str>| -> bool {
            let seq = coord.begin_cycle(generation, tier, files, reason);
            let t0 = Instant::now();
            let build_res = cargo_diag::build_package_cdylib_detailed(
                meta_for_build.as_ref(),
                &repo_root_for_build,
                &target_dir_for_build,
                &package,
            );
            let built_dylib = match build_res {
                Ok(path) => {
                    *dylib_for_build.lock().unwrap_or_else(|e| e.into_inner()) = path.clone();
                    path
                }
                Err((err_msg, diags)) => {
                    let elapsed_ms = t0.elapsed().as_millis() as u64;
                    eprintln!("[gen {generation}] build failed after {elapsed_ms}ms: {err_msg}");
                    coord.record_error(seq, generation, tier, files, elapsed_ms, err_msg, diags);
                    return false;
                }
            };

            // Decouple optional web WASM rebuild from native `DylibReload` so a wasm-bindgen
            // mismatch never blocks Skia/iOS Simulator hot reload.
            let mut web_hash: Option<String> = None;
            let mut web_err: Option<String> = None;
            if rebuild_web {
                let toolchain_res = {
                    let mut guard = web_toolchain_slot.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(tc) = guard.clone() {
                        Ok(tc)
                    } else {
                        match web_shell::prepare_web_shell_toolchain(&repo_root_for_build) {
                            Ok(tc) => {
                                *guard = Some(tc.clone());
                                Ok(tc)
                            }
                            Err(err) => Err(err),
                        }
                    }
                };
                match toolchain_res.and_then(|tc| {
                    let staged = web_shell::stage_web_shell_dev_bundle(
                        &repo_root_for_build,
                        &target_dir_for_build,
                        &web_out_for_build,
                        &tc,
                    )?;
                    let hash = staged.hash().to_owned();
                    let _serving_paused = web_lock.write();
                    web_shell::publish_staged_bundle(staged, &web_out_for_build)?;
                    Ok(hash)
                }) {
                    Ok(hash) => web_hash = Some(hash),
                    Err(err) => {
                        eprintln!("[dev] web-shell WASM dev build failed: {err}");
                        web_err = Some(err);
                    }
                }
            }

            let elapsed_ms = t0.elapsed().as_millis() as u64;
            let web_failed = web_err.is_some();
            if let Some(err) = web_err
                && rebuild_web
                && !opts.skia
                && !opts.pair
            {
                coord.record_error(seq, generation, tier, files, elapsed_ms, err, Vec::new());
                return false;
            }
            let msg = make_dylib_reload_msg(generation, &built_dylib, elapsed_ms);
            let pair_tx = pair_tx_slot
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            // Publish cycle state to coordinator BEFORE broadcasting/sending to pair so fast
            // host acks, browser reload disconnects, or `ReloadApplied` events are never dropped.
            coord.record_built(
                seq,
                generation,
                tier,
                files,
                elapsed_ms,
                Some(&built_dylib),
                web_hash.clone(),
                0,
                pair_tx.is_some(),
            );
            println!(
                "[gen {generation}] rebuilt {package}{} in {elapsed_ms}ms -> {}",
                if web_hash.is_some() { " + web-wasm" } else { "" },
                built_dylib.display()
            );
            let _ = ws_hub.broadcast_filtered(&msg, web_failed);
            if let Some(tx) = pair_tx
                && tx
                    .send(PairControlMsg::DylibReload {
                        generation,
                        path: built_dylib.clone(),
                    })
                    .is_err()
            {
                coord.mark_pair_send_failed(generation, "pairing session thread exited".to_owned());
            }
            true
        }
    };

    let start_pair_server = {
        let pair_enabled = opts.pair;
        let pair_host = opts.host.clone();
        let pair_token = opts.pair_token.clone();
        let dylib_for_pair = Arc::clone(&dylib_path);
        let pair_tx_slot = Arc::clone(&pair_tx_slot);
        let coord = Arc::clone(&coord);
        let session_info = Arc::clone(&session_info);
        let session_files = Arc::clone(&session_files);
        move || {
            if !pair_enabled
                || pair_tx_slot.lock().unwrap_or_else(|e| e.into_inner()).is_some()
            {
                return;
            }
            let token = pair::resolve_or_generate_token(pair_token.clone());
            let live_dylib = dylib_for_pair.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let (pair_ev_tx, pair_ev_rx) = unbounded::<PairDaemonEvent>();
            let coord_pair = Arc::clone(&coord);
            let _ = std::thread::Builder::new()
                .name("nve-dev-pair-events".to_owned())
                .spawn(move || {
                    while let Ok(ev) = pair_ev_rx.recv() {
                        coord_pair.on_pair_event(ev);
                    }
                });
            match pair::spawn_dylib_pair_thread(
                live_dylib,
                pair_host.clone(),
                pair_udp_req,
                pair_ws_req,
                token,
                393.0,
                852.0,
                60,
                Some(pair_ev_tx),
            ) {
                Ok(started) => {
                    println!("{}", started.banner);
                    *pair_tx_slot.lock().unwrap_or_else(|e| e.into_inner()) =
                        Some(started.control_tx);
                    let mut info = session_info.lock().unwrap_or_else(|e| e.into_inner());
                    info.pair_ws_url = Some(started.ws_url);
                    info.pair_udp_addr = Some(started.udp_addr.to_string());
                    info.pair_token = Some(started.token);
                    info.pair_uri = Some(started.uri);
                    info.pair_cert_hash = Some(started.cert_hash_hex);
                    let _ = session_files.write_session_info(&info);
                }
                Err(err) => eprintln!("[pair] failed to start live pairing server: {err}"),
            }
        }
    };

    let initial_snapshot = rsx_diff::RsxWatchCache::snapshot_roots(&watch_roots);
    let initial_ok = build_once(1, &[], "initial", None);
    if initial_ok {
        start_pair_server();
    }
    {
        let info = session_info.lock().unwrap_or_else(|e| e.into_inner());
        session_files.append_event(&DevEvent::Ready {
            ts_ms: now_unix_ms(),
            pid: info.pid,
            package: info.package.clone(),
            ws_url: info.ws_url.clone(),
            web_url: info.web_url.clone(),
            pair_uri: info.pair_uri.clone(),
            watched_roots: info
                .watched_roots
                .iter()
                .map(|r| r.display().to_string())
                .collect(),
        });
    }

    let watch_roots_owned = watch_roots.clone();
    let ws_hub_for_watch = Arc::clone(&ws_hub);
    let pair_tx_for_watch = Arc::clone(&pair_tx_slot);
    let coord_for_watch = Arc::clone(&coord);
    let run_watch_loop = move || {
        let mut has_built_once = initial_ok;
        let mut rsx_cache = rsx_diff::RsxWatchCache::new();
        if has_built_once {
            rsx_cache.adopt_snapshot(initial_snapshot);
        } else {
            rsx_cache.record_attempted_snapshot(&initial_snapshot, &[]);
        }

        let (notify_tx, notify_rx) = unbounded();
        let mut watcher = RecommendedWatcher::new(
            move |res| {
                let _ = notify_tx.send(res);
            },
            Config::default(),
        )
        .expect("create file watcher");
        for root in &watch_roots_owned {
            if root.exists() {
                let _ = watcher.watch(root, RecursiveMode::Recursive);
            }
        }

        let mut generation = 1u64;
        println!(
            "Watching {} root(s) ({} cached .rs file(s) for Tier-1 hot-patch; Ctrl-C to stop)...",
            watch_roots_owned.len(),
            rsx_cache.len()
        );
        loop {
            let mut changed_paths: Vec<PathBuf> = Vec::new();
            let mut force_scan_epoch: Option<u64> = None;

            select! {
                recv(notify_rx) -> ev => {
                    if let Ok(Ok(event)) = ev {
                        collect_relevant_paths(&event, &mut changed_paths);
                        if changed_paths.is_empty() {
                            continue;
                        }
                        std::thread::sleep(Duration::from_millis(40));
                        drain_notify_events(&notify_rx, &mut changed_paths);
                    }
                }
                recv(trigger_rx) -> trig => {
                    if let Ok(WatchTrigger::ForceScan { paths, target_scan_epoch }) = trig {
                        force_scan_epoch = Some(target_scan_epoch);
                        drain_notify_events(&notify_rx, &mut changed_paths);
                        for p in rsx_cache.disk_changed_paths(&watch_roots_owned, &paths) {
                            if !changed_paths.contains(&p) {
                                changed_paths.push(p);
                            }
                        }
                    }
                }
            }

            if !changed_paths.is_empty() {
                let next_gen = generation + 1;
                let t_diff = Instant::now();
                let (tier1_patches, fallback_reason) = classify_watch_changes(
                    has_built_once,
                    &changed_paths,
                    &mut rsx_cache,
                    next_gen,
                );
                if let Some(reason) = fallback_reason {
                    if let Some(first) = changed_paths.first() {
                        println!("[tier-2] {} ({reason}) — rebuilding...", first.display());
                    }
                    // Snapshot watched `.rs` files BEFORE invoking Cargo so any edit saved
                    // mid-build differs from the adopted baseline on the next scan.
                    let pre_build_snap = rsx_diff::RsxWatchCache::snapshot_roots(&watch_roots_owned);
                    generation = next_gen;
                    if build_once(generation, &changed_paths, "tier2", Some(&reason)) {
                        let first_success = !has_built_once;
                        has_built_once = true;
                        rsx_cache.adopt_snapshot(pre_build_snap);
                        if first_success {
                            start_pair_server();
                            let _ = skia_ready_tx.try_send(());
                        }
                    } else {
                        rsx_cache.record_attempted_snapshot(&pre_build_snap, &changed_paths);
                    }
                } else if tier1_patches.is_empty() {
                    if let Some(first) = changed_paths.first() {
                        println!(
                            "[watch] {} — comment/whitespace-only edit (no-op)",
                            first.display()
                        );
                    }
                    coord_for_watch.record_noop(generation, &changed_paths);
                } else {
                    // Assign a distinct monotonic generation to each Tier-1 patch message and
                    // publish `last_gen` to `coord` BEFORE broadcasting / batch-sending to pair
                    // so multi-element edits settle only after the final patch is rendered.
                    let mut stamped_ws: Vec<HotPatchMsg> = Vec::new();
                    let mut pair_batch: Vec<Vec<u8>> = Vec::new();
                    let mut patched_paths: Vec<PathBuf> = Vec::new();
                    for (path, messages) in tier1_patches {
                        patched_paths.push(path);
                        for mut msg in messages {
                            generation += 1;
                            if let HotPatchMsg::TemplatePatch { generation: ref mut g, .. } = msg {
                                *g = generation;
                            }
                            if let Ok(bytes) = msg.to_bytes() {
                                pair_batch.push(bytes);
                            }
                            stamped_ws.push(msg);
                        }
                    }
                    let last_gen = generation;
                    let seq = coord_for_watch.begin_cycle(last_gen, "tier1", &changed_paths, None);
                    let elapsed_ms = t_diff.elapsed().as_millis() as u64;
                    let pair_tx = pair_tx_for_watch
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .clone();
                    let has_pair = pair_tx.is_some() && !pair_batch.is_empty();
                    coord_for_watch.record_built(
                        seq,
                        last_gen,
                        "tier1",
                        &changed_paths,
                        elapsed_ms,
                        None,
                        None,
                        0,
                        has_pair,
                    );
                    for msg in &stamped_ws {
                        let _ = ws_hub_for_watch.broadcast(msg);
                    }
                    if let Some(tx) = pair_tx
                        && !pair_batch.is_empty()
                        && tx
                            .send(PairControlMsg::Tier1Batch {
                                generation: last_gen,
                                patches: pair_batch,
                            })
                            .is_err()
                    {
                        coord_for_watch.mark_pair_send_failed(
                            last_gen,
                            "pairing session thread exited".to_owned(),
                        );
                    }
                    for path in patched_paths {
                        let status = HotPatchMsg::DevStatus {
                            message: format!("[tier-1] patched {} in {}ms (0 cargo build)", path.display(), elapsed_ms),
                            latency_ms: elapsed_ms,
                        };
                        let _ = ws_hub_for_watch.broadcast(&status);
                        println!("[tier-1] patched {} in {elapsed_ms}ms (0 cargo build)", path.display());
                    }
                }
            }

            if let Some(epoch) = force_scan_epoch {
                coord_for_watch.mark_scan_completed(epoch);
            }
        }
    };

    if opts.skia {
        std::thread::spawn(run_watch_loop);
        if !initial_ok {
            eprintln!(
                "[dev] initial build of '{}' failed; waiting for first successful rebuild to launch `--skia` desktop preview...",
                opts.package
            );
        }
        if let Err(err) = wait_for_skia_launch_ready(initial_ok, &skia_ready_rx) {
            eprintln!("[dev] {err}");
            std::process::exit(1);
        }
        let live_dylib = dylib_path.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let preview_res = run_skia_shell_subprocess(meta.as_ref(), &live_dylib, &client_ws_url);
        if let Some(tx) = pair_tx_slot.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let _ = tx.send(PairControlMsg::Shutdown);
        }
        drop(control_server);
        drop(session_files);
        if let Err(err) = preview_res {
            eprintln!("Desktop preview exited with error: {err}");
            std::process::exit(1);
        }
    } else {
        run_watch_loop();
    }
}

fn spawn_shutdown_signal_cleaner(session_files: Arc<DevSessionFiles>) {
    let _ = std::thread::Builder::new()
        .name("nve-dev-signal".to_owned())
        .spawn(move || {
            let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            rt.block_on(async move {
                #[cfg(unix)]
                {
                    let mut sigterm =
                        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                            .ok();
                    tokio::select! {
                        _ = tokio::signal::ctrl_c() => {
                            session_files.cleanup_session_file();
                            std::process::exit(130);
                        }
                        _ = async {
                            if let Some(ref mut s) = sigterm {
                                let _ = s.recv().await;
                            } else {
                                std::future::pending::<()>().await;
                            }
                        } => {
                            session_files.cleanup_session_file();
                            std::process::exit(143);
                        }
                    }
                }
                #[cfg(not(unix))]
                {
                    let _ = tokio::signal::ctrl_c().await;
                    session_files.cleanup_session_file();
                    std::process::exit(130);
                }
            });
        });
}

#[cfg(test)]
#[path = "dev_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "dev_agent_tests.rs"]
mod agent_tests;
