//! `nv dev` — 2-tier hot-reload daemon unified onto `AppSelector`, `AppContext`, `NvSdkRoot`,
//! and `NvManifest`, with `--skia` desktop preview (including macOS `.app` TCC wrapping),
//! dual-mode `--web` rebuilds (`hosts/web-shell` or standalone `[features] web` PWA), `--pair`
//! live `NvWireFrame` streaming, worktree-scoped `session.json` + `events.jsonl`, and `nv dev wait`.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;

use crossbeam_channel::{bounded, unbounded, Sender};
use nativeview_cli::manifest::NvManifest;

pub(crate) mod control;
mod diag;
pub(crate) mod launch;
pub(crate) mod session;
pub(crate) mod settle;
mod skia;
mod tty;
pub(crate) mod wait;
mod watch;
mod watch_loop;
mod web;
pub(crate) mod ws;

use crate::build::host_cache::HostShell;
use crate::cargo_env::{self, AppSelector};
use diag as cargo_diag;
use crate::pair::{self, PairControlMsg, PairDaemonEvent};
use crate::hot_diff;
use crate::web_shell::WebShellToolchain;
use control::{DevCoordinator, WatchTrigger};
use session::{now_unix_ms, DevEvent, DevSessionFiles, DevSessionInfo};
#[cfg(test)]
use skia::{
    plan_desktop_dev_launch, plan_skia_dev_launch, resolve_explicit_skia_shell_bin,
    skia_shell_args, wait_for_skia_launch_ready, ChildProcessGuard, SkiaLaunchMode,
};
use skia::run_preview_or_tui_mode;
use tty::DevLogSink;
use wait::DevControlServer;
#[cfg(test)]
use watch::{
    classify_watch_changes, is_relevant_source_path, is_relevant_source_path_in,
    should_trigger_rebuild, web_dev_redirect,
};
pub(crate) use watch::{
    dylib_path_for_package_in, make_dylib_reload_msg, resolve_watch_roots, ws_bind_addr,
};
use ws::{DevWsHub, WsHubEvent};
#[cfg(test)]
use std::process::Command as ProcessCommand;
#[cfg(test)]
use std::time::Duration;
use watch_loop::{run_watch_loop, spawn_shutdown_signal_cleaner, WatchLoopState};
#[cfg(test)]
use web::{
    format_standalone_web_url, resolve_dev_web_topology, should_force_tier2_for_web,
    web_asset_watch_paths, DevWebTopology,
};

pub(crate) struct DevOptions {
    pub app_path: Option<PathBuf>,
    pub package: Option<String>,
    pub sdk_root: Option<PathBuf>,
    pub watch: Vec<PathBuf>,
    pub host: String,
    pub port: u16,
    pub web: bool,
    pub web_port: u16,
    pub no_web: bool,
    pub skia: bool,
    pub shell: Option<String>,
    pub pair: bool,
    pub no_pair: bool,
    pub pair_udp_port: u16,
    pub pair_ws_port: u16,
    pub pair_token: Option<String>,
    pub auto_ports: bool,
    pub target: Option<String>,
    pub device: Option<String>,
    pub team: Option<String>,
    pub headless: bool,
}

pub(crate) fn cmd_dev(opts: DevOptions) {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let parsed_target = match opts.target.as_deref() {
        Some(raw) => match launch::DevLaunchTarget::parse(raw) {
            Ok(t) => Some(t),
            Err(e) => {
                eprintln!("error: {e}");
                std::process::exit(1);
            }
        },
        None => None,
    };
    let web_requested = opts.web || parsed_target == Some(launch::DevLaunchTarget::Web);
    // Validate CLI flag conflicts immediately before invoking `cargo metadata`.
    if let Err(err) = launch::resolve_dev_mode_for_os(
        opts.skia,
        opts.shell.as_deref(),
        parsed_target,
        opts.headless,
        web_requested,
        opts.pair,
        opts.no_pair,
        &NvManifest::default(),
        true,
        std::env::consts::OS,
        crate::build::pipeline::detect_linux_default_shell,
    ) {
        eprintln!("error: {err}");
        std::process::exit(1);
    }

    let selector = AppSelector {
        app_path: opts.app_path.clone(),
        package: opts.package.clone(),
    };
    let (mut app, sdk_root) = cargo_env::resolve_app_and_optional_sdk(
        &selector,
        opts.sdk_root.as_deref(),
        &cwd,
        cargo_env::host_target_triple(),
    )
    .unwrap_or_else(|e| {
        eprintln!("error: {e}");
        std::process::exit(1);
    });
    let manifest = NvManifest::load_for_dir(&app.manifest_dir).unwrap_or_else(|e| {
        eprintln!("error: {e}");
        std::process::exit(1);
    });
    app.apply_manifest_host_modules(&manifest);
    let dev_mode = launch::resolve_dev_mode_for_os(
        opts.skia,
        opts.shell.as_deref(),
        parsed_target,
        opts.headless,
        web_requested,
        opts.pair,
        opts.no_pair,
        &manifest,
        sdk_root.is_some(),
        std::env::consts::OS,
        crate::build::pipeline::detect_linux_default_shell,
    )
    .unwrap_or_else(|e| {
        eprintln!("error: {e}");
        std::process::exit(1);
    });
    let desktop_shell = dev_mode.desktop_shell;
    let desktop_enabled = desktop_shell.is_some();
    if desktop_enabled && sdk_root.is_none() {
        eprintln!(
            "error: `nv dev` desktop preview requires an NV SDK root (run `nv sdk install`, pass --sdk-root <DIR>, or set NV_SDK_ROOT)"
        );
        std::process::exit(1);
    }
    let pair_enabled = !opts.no_pair;
    let suppress_auto_web = desktop_enabled
        || opts.pair
        || parsed_target.is_some_and(|t| t != launch::DevLaunchTarget::Web);
    let session_root = app.dev_session_root(sdk_root.as_ref());

    // Expo-style reuse: when invoked with `-t ios` / `-t ios-sim` / `-t android` and a live paired
    // daemon for this package is already running, reuse it instead of spawning a duplicate server.
    if let Some(target) = parsed_target
        && let Some(res) = launch::try_reuse_running_session_for_target(
            target,
            &app,
            sdk_root.as_ref(),
            &manifest,
            &session_root,
            opts.device.as_deref(),
            opts.team.as_deref(),
            opts.headless,
            dev_mode.android_shell,
        )
    {
        if let Err(err) = res {
            eprintln!("error: {err}");
            std::process::exit(1);
        }
        return;
    }

    let web_topology = web::resolve_dev_web_topology(
        &app,
        sdk_root.as_ref(),
        &manifest,
        web_requested,
        opts.no_web,
        desktop_enabled,
        suppress_auto_web,
    )
    .unwrap_or_else(|e| {
        eprintln!("error: {e}");
        std::process::exit(1);
    });

    let web_asset_paths = web::web_asset_watch_paths(&web_topology, &app, &manifest);
    let watch_roots = resolve_watch_roots(&opts.watch, &app, &web_asset_paths);
    let mut excluded_dirs = vec![hot_diff::cache::canonicalize_preserving_missing(
        &app.target_directory,
    )];
    if let Some(web_out) = web_topology.excluded_output_dir() {
        let canon = hot_diff::cache::canonicalize_preserving_missing(web_out);
        if !excluded_dirs.contains(&canon) {
            excluded_dirs.push(canon);
        }
    }

    let ws_port_req = if opts.auto_ports { 0 } else { opts.port };
    let web_port_req = if opts.auto_ports { 0 } else { opts.web_port };
    let pair_udp_req = if opts.auto_ports { 0 } else { opts.pair_udp_port };
    let pair_ws_req = if opts.auto_ports { 0 } else { opts.pair_ws_port };

    let session_files = Arc::new(
        DevSessionFiles::create(&app.target_directory, &session_root, &app.package_name)
            .unwrap_or_else(|e| {
                eprintln!("error: {e}");
                std::process::exit(1);
            }),
    );

    let (trigger_tx, trigger_rx) = unbounded::<WatchTrigger>();
    let coord = DevCoordinator::new(
        app.package_name.clone(),
        watch_roots.clone(),
        Arc::clone(&session_files),
        trigger_tx.clone(),
    );
    let control_server = DevControlServer::bind(Arc::clone(&coord)).unwrap_or_else(|e| {
        eprintln!("error: {e}");
        std::process::exit(1);
    });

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
    let client_ws_url = crate::pair::format::format_ws_url(&opts.host, ws_port);
    let coord_ws = Arc::clone(&coord);
    std::thread::Builder::new()
        .name("nv-dev-ws-events".to_owned())
        .spawn(move || {
            while let Ok(ev) = ws_ev_rx.recv() {
                coord_ws.on_ws_event(ev);
            }
        })
        .ok();

    let web_lock = Arc::new(RwLock::new(()));
    let started_web = web::start_dev_web_server(
        &web_topology,
        &opts.host,
        web_port_req,
        ws_port,
        Arc::clone(&web_lock),
    )
    .unwrap_or_else(|e| {
        eprintln!("error: {e}");
        std::process::exit(1);
    });

    println!("nv dev — 2-Tier Hot Reload Daemon");
    println!("  package: {} ({})", app.package_name, app.manifest_dir.display());
    println!("  watch:   {} root(s) (primary: {})", watch_roots.len(), watch_roots[0].display());
    println!("  ws:      ws://{}:{ws_port} (local: {client_ws_url})", opts.host);
    println!("  control: {} (events: {})", control_server.local_addr(), session_files.events_path().display());
    if let Some(ref w) = started_web {
        println!("  web:     {} ({})", w.url, w.banner_detail);
    }
    if let Some(shell) = desktop_shell {
        let label = if shell == HostShell::Tui { "terminal TUI" } else { "live desktop window" };
        println!("  preview: {label} enabled (shell={})", shell.as_str());
    }
    if pair_enabled {
        println!("  pair:    enabled (udp:{pair_udp_req}, tcp/ws:{pair_ws_req}; pass --no-pair to disable)");
    }
    if let Some(t) = parsed_target {
        println!("  target:  {} (will launch automatically after initial build)", t.label());
    }
    println!();

    let session_info = Arc::new(Mutex::new(DevSessionInfo {
        pid: std::process::id(),
        started_ts_ms: now_unix_ms(),
        repo_root: session_root,
        package: app.package_name.clone(),
        watched_roots: watch_roots.clone(),
        ws_url: client_ws_url.clone(),
        ws_port,
        web_url: started_web.as_ref().map(|w| w.url.clone()),
        web_port: started_web.as_ref().map(|w| w.port),
        pair_ws_url: None,
        pair_udp_addr: None,
        pair_token: None,
        pair_uri: None,
        pair_lan_uri: None,
        pair_cert_hash: None,
        control_addr: control_server.local_addr().to_string(),
        events_path: session_files.events_path().to_path_buf(),
    }));
    let _ = session_files.write_session_info(&session_info.lock().unwrap_or_else(|e| e.into_inner()));

    let dylib_path = Arc::new(Mutex::new(dylib_path_for_package_in(
        &app.target_directory,
        &app.lib_name,
    )));
    let web_toolchain_slot: Arc<Mutex<Option<WebShellToolchain>>> = Arc::new(Mutex::new(None));
    let pair_tx_slot: Arc<Mutex<Option<Sender<PairControlMsg>>>> = Arc::new(Mutex::new(None));
    let (skia_ready_tx, skia_ready_rx) = bounded::<()>(1);
    let dev_log = DevLogSink::console();
    let tui_log_path = session_files.tui_log_path();
    let tui_screenshot_path = session_files.tui_screenshot_path();

    let build_once = {
        let app_for_build = app.clone();
        let sdk_for_build = sdk_root.clone();
        let manifest_for_build = manifest.clone();
        let web_topology_for_build = web_topology.clone();
        let dylib_for_build = Arc::clone(&dylib_path);
        let web_toolchain_slot = Arc::clone(&web_toolchain_slot);
        let ws_hub = Arc::clone(&ws_hub);
        let pair_tx_slot = Arc::clone(&pair_tx_slot);
        let web_lock = Arc::clone(&web_lock);
        let coord = Arc::clone(&coord);
        let dev_log = Arc::clone(&dev_log);
        move |generation: u64, files: &[PathBuf], tier: &str, reason: Option<&str>| -> bool {
            let seq = coord.begin_cycle(generation, tier, files, reason);
            let t0 = Instant::now();
            let build_res = cargo_diag::build_package_cdylib_detailed(&app_for_build, &dev_log);
            let built_dylib = match build_res {
                Ok(path) => {
                    *dylib_for_build.lock().unwrap_or_else(|e| e.into_inner()) = path.clone();
                    path
                }
                Err((err_msg, diags)) => {
                    let elapsed_ms = t0.elapsed().as_millis() as u64;
                    dev_log.error(&format!(
                        "[gen {generation}] build failed after {elapsed_ms}ms: {err_msg}"
                    ));
                    coord.record_error(seq, generation, tier, files, elapsed_ms, err_msg, diags);
                    return false;
                }
            };

            // Decouple optional web WASM rebuild from native `DylibReload` so a wasm-bindgen
            // mismatch never blocks Skia/TUI/iOS Simulator hot reload.
            let mut web_hash: Option<String> = None;
            let mut web_err: Option<String> = None;
            if web_topology_for_build.is_enabled() {
                match web::rebuild_dev_web(
                    &web_topology_for_build,
                    &app_for_build,
                    sdk_for_build.as_ref(),
                    &manifest_for_build,
                    &web_toolchain_slot,
                    &web_lock,
                ) {
                    Ok(hash) => web_hash = hash,
                    Err(err) => {
                        dev_log.error(&format!("[dev] web WASM dev build failed: {err}"));
                        web_err = Some(err);
                    }
                }
            }

            let elapsed_ms = t0.elapsed().as_millis() as u64;
            let web_failed = web_err.is_some();
            if let Some(err) = web_err
                && web_topology_for_build.is_enabled()
                && !desktop_enabled
                && !pair_enabled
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
            dev_log.info(&format!(
                "[gen {generation}] rebuilt {}{} in {elapsed_ms}ms -> {}",
                app_for_build.package_name,
                if web_hash.is_some() { " + web-wasm" } else { "" },
                built_dylib.display()
            ));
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
        let pair_host = opts.host.clone();
        let pair_token = opts.pair_token.clone();
        let dylib_for_pair = Arc::clone(&dylib_path);
        let pair_tx_slot = Arc::clone(&pair_tx_slot);
        let coord = Arc::clone(&coord);
        let session_info = Arc::clone(&session_info);
        let session_files = Arc::clone(&session_files);
        let dev_log = Arc::clone(&dev_log);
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
                .name("nv-dev-pair-events".to_owned())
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
                    dev_log.info(&started.banner);
                    *pair_tx_slot.lock().unwrap_or_else(|e| e.into_inner()) =
                        Some(started.control_tx);
                    let mut info = session_info.lock().unwrap_or_else(|e| e.into_inner());
                    info.pair_ws_url = Some(started.ws_url);
                    info.pair_udp_addr = Some(started.udp_addr.to_string());
                    info.pair_token = Some(started.token);
                    info.pair_uri = Some(started.uri);
                    info.pair_lan_uri = started.lan_uri;
                    info.pair_cert_hash = Some(started.cert_hash_hex);
                    let _ = session_files.write_session_info(&info);
                }
                Err(err) => dev_log.error(&format!("[pair] failed to start live pairing server: {err}")),
            }
        }
    };

    let initial_snapshot = hot_diff::WatchCache::snapshot_roots_with_assets(
        &watch_roots,
        &web_asset_paths,
        &excluded_dirs,
    );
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

    let force_tier2_for_web =
        web::should_force_tier2_for_web(&web_topology, desktop_enabled, suppress_auto_web);
    let sync_standalone_web_on_tier1 = web_topology.is_standalone() && !force_tier2_for_web;
    let sync_standalone_web = {
        let app_for_sync = app.clone();
        let sdk_for_sync = sdk_root.clone();
        let manifest_for_sync = manifest.clone();
        let web_topology_for_sync = web_topology.clone();
        let web_toolchain_slot = Arc::clone(&web_toolchain_slot);
        let web_lock = Arc::clone(&web_lock);
        let dev_log = Arc::clone(&dev_log);
        move || match web::rebuild_dev_web(
            &web_topology_for_sync,
            &app_for_sync,
            sdk_for_sync.as_ref(),
            &manifest_for_sync,
            &web_toolchain_slot,
            &web_lock,
        ) {
            Ok(Some(hash)) => dev_log.info(&format!("[tier-1] synced standalone web PWA ({hash})")),
            Ok(None) => {}
            Err(err) => dev_log.error(&format!(
                "[dev] standalone web PWA sync failed after Tier-1 patch: {err}"
            )),
        }
    };

    let watch_state = WatchLoopState {
        workspace_root: app.workspace_root.clone(),
        watch_roots,
        web_asset_paths,
        excluded_dirs,
        force_tier2_for_web,
        sync_standalone_web_on_tier1,
        initial_ok,
        initial_snapshot,
        ws_hub,
        pair_tx_slot: Arc::clone(&pair_tx_slot),
        coord,
        trigger_rx,
        skia_ready_tx,
        dev_log: Arc::clone(&dev_log),
    };

    let launch_ctx = launch::DevLaunchContext {
        app: app.clone(),
        sdk_root: sdk_root.clone(),
        manifest: manifest.clone(),
        device: opts.device.clone(),
        team: opts.team.clone(),
        headless: opts.headless,
        android_shell: dev_mode.android_shell,
        client_ws_url: client_ws_url.clone(),
        web_url: started_web.as_ref().map(|w| w.url.clone()),
        dylib_path: Arc::clone(&dylib_path),
        session_info: Arc::clone(&session_info),
        dev_log: Arc::clone(&dev_log),
        tui_log_path: tui_log_path.clone(),
        tui_screenshot_path: tui_screenshot_path.clone(),
    };

    // Launch requested `-t ios` / `-t ios-sim` / `-t android` / `-t web` sequentially after the
    // initial build so there is zero Cargo `target/` lock contention with the server build.
    if initial_ok
        && let Some(target) = parsed_target
        && !target.is_desktop()
        && let Err(err) = launch::launch_target_for_session(target, &launch_ctx)
    {
        eprintln!("[dev] failed to launch {}: {err}", target.label());
        eprintln!("[dev] daemon remains running — press the shortcut key to retry or scan the QR code.");
    }

    if let Some(shell) = desktop_shell {
        let sdk_for_desktop = sdk_root.as_ref().expect("validated sdk_root for desktop preview");
        let mut watch_slot = Some((watch_state, build_once, start_pair_server, sync_standalone_web));
        let preview_res = run_preview_or_tui_mode(
            shell,
            &app,
            sdk_for_desktop,
            &manifest,
            &dylib_path,
            &client_ws_url,
            &tui_log_path,
            &tui_screenshot_path,
            &dev_log,
            opts.headless,
            initial_ok,
            &skia_ready_rx,
            || {
                if let Some((ws, bo, sp, sw)) = watch_slot.take() {
                    std::thread::spawn(move || run_watch_loop(ws, bo, sp, sw));
                }
            },
        );
        match preview_res {
            Ok(false) => {
                if let Some((ws, bo, sp, sw)) = watch_slot.take() {
                    run_watch_loop(ws, bo, sp, sw);
                }
            }
            Ok(true) => {}
            Err(err) => {
                if let Some(tx) = pair_tx_slot.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                    let _ = tx.send(PairControlMsg::Shutdown);
                }
                drop(control_server);
                drop(session_files);
                eprintln!("Desktop preview exited with error: {err}");
                std::process::exit(1);
            }
        }
        if let Some(tx) = pair_tx_slot.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let _ = tx.send(PairControlMsg::Shutdown);
        }
        drop(control_server);
        drop(session_files);
    } else {
        let _tty_guard = tty::spawn_tty_shortcuts(launch_ctx, trigger_tx);
        run_watch_loop(watch_state, build_once, start_pair_server, sync_standalone_web);
        drop(_tty_guard);
        drop(control_server);
        drop(session_files);
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod agent_tests;
#[cfg(test)]
mod review_tests;
