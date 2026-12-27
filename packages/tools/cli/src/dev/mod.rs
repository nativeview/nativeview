//! `nv dev` — 2-tier hot-reload daemon unified onto `AppSelector`, `AppContext`, `NvSdkRoot`,
//! and `NvManifest`, with `--skia` desktop preview (including macOS `.app` TCC wrapping),
//! dual-mode `--web` rebuilds (`hosts/web-shell` or standalone `[features] web` PWA), `--pair`
//! live `NvWireFrame` streaming, worktree-scoped `session.json` + `events.jsonl`, and `nv dev wait`.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;

use crossbeam_channel::{bounded, unbounded, Sender};
use nativeview_cli::manifest::NvManifest;

pub(crate) mod companion;
pub(crate) mod control;
mod diag;
pub(crate) mod launch;
mod live;
pub(crate) mod session;
pub(crate) mod settle;
mod shutdown;
mod skia;
mod tier1;
mod tty;
mod tui;
pub(crate) mod wait;
mod watch;
mod watch_loop;
mod web;
pub(crate) mod ws;

use crate::cargo_env::{self, AppSelector};
use diag as cargo_diag;
use crate::pair::{self, PairControlMsg, PairDaemonEvent};
use crate::web_shell::WebShellToolchain;
use control::{DevCoordinator, WatchTrigger};
use session::{print_dev_banner, DevSessionFiles, DevSessionInfo};
#[cfg(test)]
use skia::{
    plan_desktop_dev_launch, plan_skia_dev_launch, resolve_explicit_skia_shell_bin,
    skia_shell_args, wait_for_skia_launch_ready, ChildProcessGuard, SkiaLaunchMode,
};
use shutdown::DevShutdownCoordinator;
use tty::DevLogSink;
use tui::{prepare_tui_dev_runtime, run_preview_or_tui_mode, PreviewModeConfig};
use wait::DevControlServer;
#[cfg(test)]
use watch::{
    is_relevant_source_path, is_relevant_source_path_in, should_trigger_rebuild, web_dev_redirect,
};
pub(crate) use watch::{
    dylib_path_for_package_in, make_dylib_reload_msg, resolve_watch_roots, ws_bind_addr,
};
use ws::{DevWsHub, WebDylibReload, WsHubEvent};
#[cfg(test)]
use std::process::Command as ProcessCommand;
#[cfg(test)]
use std::time::Duration;
use watch_loop::{run_watch_loop, BuildOutcome, BuildRemap, WatchLoopState};
#[cfg(test)]
use web::{
    format_standalone_web_url, resolve_dev_web_topology, should_force_tier2_for_web,
    web_asset_watch_paths, DevWebTopology,
};

pub(crate) const DEFAULT_DEV_HOST: &str = "0.0.0.0";
pub(crate) const DEFAULT_DEV_PORT: u16 = 8089;
pub(crate) const DEFAULT_DEV_WEB_PORT: u16 = 8088;
pub(crate) const DEFAULT_PAIR_UDP_PORT: u16 = 8091;
pub(crate) const DEFAULT_PAIR_WS_PORT: u16 = 8092;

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
    pub companion: bool,
    pub companion_target: Option<String>,
    pub no_mdns: bool,
}

pub(crate) fn cmd_dev(opts: DevOptions) {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let parsed_target = opts.target.as_deref().map(|raw| {
        launch::DevLaunchTarget::parse(raw).unwrap_or_else(|e| {
            eprintln!("error: {e}");
            std::process::exit(1);
        })
    });
    let parsed_companion = companion::resolve_cli_companion_target(
        opts.companion,
        opts.companion_target.as_deref(),
        std::env::consts::OS,
    )
    .unwrap_or_else(|e| {
        eprintln!("error: {e}");
        std::process::exit(1);
    });
    let companion_requested = parsed_companion.is_some();
    let web_requested = opts.web || parsed_target == Some(launch::DevLaunchTarget::Web);
    // Validate CLI flag conflicts immediately before invoking `cargo metadata`.
    if let Err(err) = launch::resolve_dev_mode_for_os(
        opts.skia, opts.shell.as_deref(), parsed_target, opts.headless, web_requested,
        opts.pair, opts.no_pair, companion_requested, &NvManifest::default(), true,
        std::env::consts::OS, crate::build::pipeline::detect_linux_default_shell,
    ) {
        eprintln!("error: {err}");
        std::process::exit(1);
    }

    let selector = AppSelector { app_path: opts.app_path.clone(), package: opts.package.clone() };
    let (mut app, sdk_root) = cargo_env::resolve_app_and_optional_sdk(
        &selector, opts.sdk_root.as_deref(), &cwd, cargo_env::host_target_triple(),
    )
    .unwrap_or_else(|e| {
        eprintln!("error: {e}");
        std::process::exit(1);
    });
    let manifest = app.load_manifest().unwrap_or_else(|e| {
        eprintln!("error: {e}");
        std::process::exit(1);
    });
    app.apply_manifest_host_modules(&manifest);
    let dev_mode = launch::resolve_dev_mode_for_os(
        opts.skia, opts.shell.as_deref(), parsed_target, opts.headless, web_requested,
        opts.pair, opts.no_pair, companion_requested, &manifest, sdk_root.is_some(),
        std::env::consts::OS, crate::build::pipeline::detect_linux_default_shell,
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
        || companion_requested
        || parsed_target.is_some_and(|t| t != launch::DevLaunchTarget::Web);
    let session_root = app.dev_session_root(sdk_root.as_ref());

    // Expo-style reuse: when invoked with `-t ios` / `-t ios-sim` / `-t android` or bare
    // `--companion` (without conflicting daemon-startup flags) and a live paired daemon for this
    // package is already running, reuse it instead of spawning a duplicate server.
    if let Some(target) = parsed_target
        && launch::can_reuse_running_daemon_for_target(&opts)
        && let Some(res) = launch::try_reuse_running_session_for_target(
            target, &app, sdk_root.as_ref(), &manifest, &session_root,
            opts.device.as_deref(), opts.team.as_deref(), opts.headless, dev_mode.android_shell,
        )
    {
        if let Err(err) = res {
            eprintln!("error: {err}");
            std::process::exit(1);
        }
        return;
    }
    if let Some(ct) = parsed_companion
        && companion::can_reuse_running_daemon_for_companion(&opts)
        && let Some(res) = companion::try_reuse_running_session_for_companion(
            ct, &app, &session_root, opts.device.as_deref(),
        )
    {
        if let Err(err) = res {
            eprintln!("error: {err}");
            std::process::exit(1);
        }
        return;
    }

    let web_topology = web::resolve_dev_web_topology(
        &app, sdk_root.as_ref(), &manifest, web_requested, opts.no_web, desktop_enabled,
        suppress_auto_web,
    )
    .unwrap_or_else(|e| {
        eprintln!("error: {e}");
        std::process::exit(1);
    });

    let web_asset_paths = web::web_asset_watch_paths(&web_topology, &app, &manifest);
    let watch_roots = resolve_watch_roots(&opts.watch, &app, &web_asset_paths);
    let mut excluded_dirs = vec![nativeview_cargo::canonicalize_preserving_missing(
        &app.target_directory,
    )];
    if let Some(web_out) = web_topology.excluded_output_dir() {
        let canon = nativeview_cargo::canonicalize_preserving_missing(web_out);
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
    let coord = DevCoordinator::with_library_roots(
        app.package_name.clone(),
        watch_roots.clone(),
        app.library_roots.clone(),
        Some(app.manifest_dir.clone()),
        Arc::clone(&session_files),
        trigger_tx.clone(),
    );
    let control_server = DevControlServer::bind(Arc::clone(&coord)).unwrap_or_else(|e| {
        eprintln!("error: {e}");
        std::process::exit(1);
    });

    let shutdown = DevShutdownCoordinator::new(Arc::clone(&session_files), trigger_tx.clone());
    shutdown.install_signal_handler();

    let dev_log = DevLogSink::console();
    // Bind WS hub FIRST so ephemeral `--port 0` / `--auto-ports` resolves before web redirects and skia args.
    let (ws_ev_tx, ws_ev_rx) = unbounded::<WsHubEvent>();
    let ws_hub = Arc::new(
        DevWsHub::bind_with_log(
            &ws_bind_addr(&opts.host, ws_port_req),
            ws_ev_tx,
            Some(Arc::clone(&dev_log)),
        )
        .unwrap_or_else(|e| {
            eprintln!("error: {e}");
            std::process::exit(1);
        }),
    );
    let ws_port = ws_hub.local_addr().port();
    coord.attach_ws_hub(Arc::clone(&ws_hub));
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

    print_dev_banner(
        &app.package_name, &app.manifest_dir, &watch_roots, &opts.host, ws_port, &client_ws_url,
        control_server.local_addr(), session_files.events_path(),
        started_web.as_ref().map(|w| (w.url.as_str(), w.banner_detail)), desktop_shell,
        pair_enabled.then_some((pair_udp_req, pair_ws_req)),
        parsed_target.map(launch::DevLaunchTarget::label),
        parsed_companion.map(companion::CompanionTarget::label),
    );

    let session_info = Arc::new(Mutex::new(DevSessionInfo::initial(
        session_root,
        app.package_name.clone(),
        watch_roots.clone(),
        client_ws_url.clone(),
        ws_port,
        started_web.as_ref().map(|w| w.url.clone()),
        started_web.as_ref().map(|w| w.port),
        control_server.local_addr().to_string(),
        session_files.events_path().to_path_buf(),
    )));
    let _ = session_files.write_session_info(&session_info.lock().unwrap_or_else(|e| e.into_inner()));

    let dylib_path = Arc::new(Mutex::new(dylib_path_for_package_in(
        &app.target_directory,
        &app.lib_name,
    )));
    let web_toolchain_slot: Arc<Mutex<Option<WebShellToolchain>>> = Arc::new(Mutex::new(None));
    let pair_tx_slot: Arc<Mutex<Option<Sender<PairControlMsg>>>> = Arc::new(Mutex::new(None));
    let mdns_slot: Arc<Mutex<Option<companion::mdns::MdnsAdvertisementGuard>>> =
        Arc::new(Mutex::new(None));
    let companion_auto_launched = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (skia_ready_tx, skia_ready_rx) = bounded::<()>(1);
    let tui_log_path = session_files.tui_log_path();
    let tui_screenshot_path = session_files.tui_screenshot_path();
    let tui_runtime = match prepare_tui_dev_runtime(
        desktop_shell,
        sdk_root.as_ref(),
        &app.target_directory,
        &tui_screenshot_path,
        &dev_log,
        opts.headless,
    ) {
        Ok(rt) => rt,
        Err(err) => {
            drop(control_server);
            drop(session_files);
            eprintln!("error: {err}");
            std::process::exit(1);
        }
    };
    let tui_handoff = tui_runtime.handoff;
    let pre_resolved_tui_bin = tui_runtime.shell_bin;
    let headless_tui_snapshot = tui_runtime.headless_snapshot;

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
        let headless_tui_snapshot = headless_tui_snapshot.clone();
        move |generation: u64, files: &[PathBuf], tier: &str, reason: Option<&str>, remap: &BuildRemap| -> BuildOutcome {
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
                    coord.record_error(seq, generation, tier, files, elapsed_ms, err_msg.clone(), diags);
                    return BuildOutcome::failed(err_msg);
                }
            };

            // Decouple optional web WASM rebuild from native `DylibReload` so a web build
            // failure never blocks Skia/TUI/iOS Simulator hot reload.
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
                    &dev_log,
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
            if let Some(ref err) = web_err
                && web_topology_for_build.is_enabled()
                && !desktop_enabled
                && !pair_enabled
            {
                coord.record_error(seq, generation, tier, files, elapsed_ms, err.clone(), Vec::new());
                return BuildOutcome::failed(err.clone());
            }
            let native_msg = make_dylib_reload_msg(generation, remap.native_base_gen, &built_dylib, elapsed_ms, &remap.native_remap);
            let web_reload = (!web_failed).then(|| WebDylibReload {
                generation,
                dylib_path: built_dylib.to_string_lossy().into_owned(),
                build_ms: elapsed_ms,
                remaps_by_hash: remap.web_remaps.clone(),
            });
            if let Some(ref refresh_snapshot) = headless_tui_snapshot {
                refresh_snapshot(&built_dylib);
            }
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
            let _ = ws_hub.broadcast_dylib_reload(&native_msg, web_reload);
            if let Some(tx) = pair_tx
                && tx
                    .send(PairControlMsg::DylibReload {
                        generation,
                        base_generation: remap.native_base_gen,
                        path: built_dylib.clone(),
                        place_remap: remap.native_remap.clone(),
                    })
                    .is_err()
            {
                coord.mark_pair_send_failed(generation, "pairing session thread exited".to_owned());
            }
            BuildOutcome::with_web_error(true, if web_failed { None } else { web_hash }, web_err)
        }
    };

    let start_pair_server = {
        let pair_host = opts.host.clone();
        let pair_token = opts.pair_token.clone();
        let pkg_for_mdns = app.package_name.clone();
        let no_mdns = opts.no_mdns;
        let companion_device = opts.device.clone();
        let dylib_for_pair = Arc::clone(&dylib_path);
        let pair_tx_slot = Arc::clone(&pair_tx_slot);
        let mdns_slot = Arc::clone(&mdns_slot);
        let companion_auto_launched = Arc::clone(&companion_auto_launched);
        let coord = Arc::clone(&coord);
        let session_info = Arc::clone(&session_info);
        let session_files = Arc::clone(&session_files);
        let dev_log = Arc::clone(&dev_log);
        let shutdown_for_mdns = Arc::clone(&shutdown);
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
                live_dylib, pair_host.clone(), pair_udp_req, pair_ws_req, token, 393.0, 852.0, 60,
                Some(pair_ev_tx), Some(dev_log.error_sink()),
            ) {
                Ok(started) => {
                    dev_log.info(&started.banner);
                    *pair_tx_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(started.control_tx);
                    let launch_uri = started.uri.clone();
                    let mdns_guard = companion::maybe_start_dev_mdns(
                        &pkg_for_mdns, started.lan_host.as_deref(),
                        started.udp_addr.port(), started.ws_addr.port(), no_mdns, &dev_log,
                        Some(&shutdown_for_mdns),
                    );
                    *mdns_slot.lock().unwrap_or_else(|e| e.into_inner()) = mdns_guard;
                    let mut info = session_info.lock().unwrap_or_else(|e| e.into_inner());
                    info.pair_ws_url = Some(started.ws_url);
                    info.pair_udp_addr = Some(started.udp_addr.to_string());
                    info.pair_token = Some(started.token);
                    info.pair_uri = Some(started.uri);
                    info.pair_lan_uri = started.lan_uri;
                    info.pair_cert_hash = Some(started.cert_hash_hex);
                    let _ = session_files.write_session_info(&info);
                    drop(info);
                    companion::auto_launch_companion_once(
                        parsed_companion, &companion_auto_launched, &launch_uri,
                        companion_device.as_deref(), &dev_log,
                    );
                }
                Err(err) => dev_log.error(&format!("[pair] failed to start live pairing server: {err}")),
            }
        }
    };

    let initial_snapshot = live::Live::snapshot(&watch_roots, &web_asset_paths, &excluded_dirs, &[]);
    let initial_outcome = build_once(1, &[], "initial", None, &BuildRemap::default());
    let initial_ok = initial_outcome.native_ok;
    if initial_ok {
        start_pair_server();
    }
    {
        let info = session_info.lock().unwrap_or_else(|e| e.into_inner());
        session_files.append_event(&info.ready_event());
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
            &web_topology_for_sync, &app_for_sync, sdk_for_sync.as_ref(), &manifest_for_sync,
            &web_toolchain_slot, &web_lock, &dev_log,
        ) {
            Ok(Some(hash)) => { dev_log.info(&format!("[tier-1] synced standalone web PWA ({hash})")); Some(hash) }
            Ok(None) => None,
            Err(err) => { dev_log.error(&format!("[dev] standalone web PWA sync failed after Tier-1 patch: {err}")); None }
        }
    };

    let watch_state = WatchLoopState {
        workspace_root: app.workspace_root.clone(),
        watch_roots,
        web_asset_paths,
        excluded_dirs,
        force_tier2_for_web,
        sync_standalone_web_on_tier1,
        initial_outcome,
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
        companion_target: parsed_companion,
        android_shell: dev_mode.android_shell,
        client_ws_url: client_ws_url.clone(),
        web_url: started_web.as_ref().map(|w| w.url.clone()),
        dylib_path: Arc::clone(&dylib_path),
        session_info: Arc::clone(&session_info),
        dev_log: Arc::clone(&dev_log),
        shutdown: Arc::clone(&shutdown),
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

    let mut exit_err: Option<String> = None;
    if let Some(shell) = desktop_shell {
        let sdk_for_desktop = sdk_root.as_ref().expect("validated sdk_root for desktop preview");
        let mut watch_slot = Some((watch_state, build_once, start_pair_server, sync_standalone_web));
        let preview_res = run_preview_or_tui_mode(
            PreviewModeConfig {
                shell, pre_resolved_tui_bin, tui_handoff, app: &app, sdk_root: sdk_for_desktop,
                manifest: &manifest, dylib_path: &dylib_path, ws_url: &client_ws_url,
                tui_log_path: &tui_log_path, tui_screenshot_path: &tui_screenshot_path,
                dev_log: &dev_log, initial_ok, ready_rx: &skia_ready_rx,
                trigger_tx: &trigger_tx, shutdown: &shutdown,
            },
            || {
                watch_slot.take().map(|(ws, bo, sp, sw)| {
                    std::thread::spawn(move || run_watch_loop(ws, bo, sp, sw))
                })
            },
        );
        match preview_res {
            Ok(false) => {
                if let Some((ws, bo, sp, sw)) = watch_slot.take() {
                    run_watch_loop(ws, bo, sp, sw);
                }
            }
            Ok(true) => {}
            Err(err) if !shutdown.is_shutdown_requested() => exit_err = Some(err),
            Err(_) => {}
        }
    } else {
        let _tty_guard = tty::spawn_tty_shortcuts(launch_ctx, trigger_tx, Arc::clone(&shutdown));
        run_watch_loop(watch_state, build_once, start_pair_server, sync_standalone_web);
    }

    if let Some(tx) = pair_tx_slot.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        let _ = tx.send(PairControlMsg::Shutdown);
    }
    *mdns_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
    drop((control_server, session_files));

    if let Some(err) = exit_err {
        eprintln!("Desktop preview exited with error: {err}");
        std::process::exit(1);
    }
    if shutdown.signal_exit_code() != 0 {
        std::process::exit(shutdown.signal_exit_code());
    }
}

#[cfg(test)]
mod tests;
