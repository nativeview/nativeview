//! `nve dev` — 2-tier hot-reload daemon with optional `--skia` desktop preview, portable Rust
//! `--web` WASM dev builds, and `--pair` live `NveWireFrame` streaming.

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use crossbeam_channel::{bounded, unbounded, Sender};
use notify::{Config, RecommendedWatcher, RecursiveMode, Watcher};
use nve_engine::HotPatchMsg;

#[path = "dev_skia.rs"]
mod dev_skia;

use crate::cargo_env::{self, CargoMetadata};
use crate::pair::{self, PairControlMsg};
use crate::rsx_diff;
use crate::static_http;
use crate::web_shell::{self, WebShellToolchain};
#[cfg(test)]
use dev_skia::{resolve_explicit_skia_shell_bin, skia_shell_args, ChildProcessGuard};
use dev_skia::{run_skia_shell_subprocess, wait_for_skia_launch_ready};

pub(crate) struct DevOptions {
    pub package: String,
    pub watch: Option<PathBuf>,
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
}

pub(crate) fn dylib_path_for_package_in(target_dir: &Path, package: &str) -> PathBuf {
    cargo_env::dylib_path_in(target_dir, package, false)
}

pub(crate) fn default_watch_dir_for_package_in(
    meta: Option<&CargoMetadata>,
    package: &str,
) -> PathBuf {
    if let Some(m) = meta
        && let Some(src) = cargo_env::package_src_dir_in(m, package)
    {
        return src;
    }
    match package {
        "nve-studio-workspace" => PathBuf::from("examples/studio-workspace/src"),
        "nve-example-kitchen-sink" => PathBuf::from("examples/kitchen-sink/src"),
        other => {
            let stripped = other
                .strip_prefix("nve-example-")
                .or_else(|| other.strip_prefix("nve-"))
                .unwrap_or(other);
            let backend_stripped = stripped.strip_prefix("backend-").unwrap_or(stripped);
            for candidate in [
                format!("examples/{stripped}/src"),
                format!("packages/core/{stripped}/src"),
                format!("packages/backends/{backend_stripped}/src"),
                format!("packages/framework/{stripped}/src"),
                format!("packages/tools/{stripped}/src"),
                format!("packages/modules/{stripped}/src"),
            ] {
                let path = PathBuf::from(candidate);
                if path.exists() {
                    return path;
                }
            }
            PathBuf::from("examples")
        }
    }
}

#[cfg(test)]
pub(crate) fn default_watch_dir_for_package(package: &str) -> PathBuf {
    let meta = cargo_env::load_cargo_metadata(None).ok();
    default_watch_dir_for_package_in(meta.as_ref(), package)
}

pub(crate) fn ws_url_for_port(port: u16) -> String {
    format!("ws://127.0.0.1:{port}")
}

pub(crate) fn ws_bind_addr(host: &str, port: u16) -> String {
    format!("{host}:{port}")
}

/// `nve dev` serves `hosts/web-shell`. A bare `/` or `/index.html` (no `ws`, `dev`, `pair` or
/// `bundle` parameter) redirects to itself plus `ws=ws://<request host>:<ws_port>`, which makes
/// `index.html` load the dev bundle connected to this daemon: the dev loop needs no URL flags,
/// and production bundles stay free of hot-reload code.
pub(crate) fn web_dev_redirect(target: &str, host: Option<&str>, ws_port: u16) -> Option<String> {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if path != "/" && path != "/index.html" {
        return None;
    }
    let selects_mode = query.split('&').any(|kv| {
        let key = kv.split_once('=').map_or(kv, |(k, _)| k);
        matches!(key, "ws" | "dev" | "pair" | "bundle")
    });
    if selects_mode {
        return None;
    }
    let hostname = host
        .map(host_without_port)
        .filter(|h| !h.is_empty())
        .unwrap_or("127.0.0.1");
    let sep = if query.is_empty() { "" } else { "&" };
    Some(format!("{path}?{query}{sep}ws=ws://{hostname}:{ws_port}"))
}

/// `example.com:8088` -> `example.com`, `[::1]:8088` -> `[::1]`, `host` -> `host`.
fn host_without_port(host: &str) -> &str {
    if host.starts_with('[') {
        return host.find(']').map_or(host, |end| &host[..=end]);
    }
    host.rsplit_once(':').map_or(host, |(h, _)| h)
}

pub(crate) fn should_trigger_rebuild(kind: &notify::EventKind) -> bool {
    matches!(kind, notify::EventKind::Any) || kind.is_modify() || kind.is_create()
}

pub(crate) fn is_relevant_source_path(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    !(name.starts_with('.')
        || name.ends_with('~')
        || name.ends_with(".swp")
        || name.ends_with(".tmp"))
}

pub(crate) fn make_dylib_reload_msg(
    generation: u64,
    dylib_path: &Path,
    build_ms: u64,
) -> HotPatchMsg {
    HotPatchMsg::DylibReload {
        generation,
        dylib_path: dylib_path.to_string_lossy().into_owned(),
        build_ms,
    }
}

pub(crate) fn cmd_dev(opts: DevOptions) {
    let meta = cargo_env::load_cargo_metadata(None).ok();
    let repo_root = cargo_env::workspace_root_from_meta(meta.as_ref());
    let web_shell_dir = repo_root.join("hosts").join("web-shell");
    let watch_dir = opts
        .watch
        .unwrap_or_else(|| default_watch_dir_for_package_in(meta.as_ref(), &opts.package));
    let rebuild_web = !opts.no_web && (opts.web || web_shell_dir.join("Cargo.toml").is_file());
    let bind_addr = ws_bind_addr(&opts.host, opts.port);
    let client_ws_url = if opts.host == "0.0.0.0" || opts.host == "::" {
        ws_url_for_port(opts.port)
    } else {
        format!("ws://{}:{}", opts.host, opts.port)
    };

    println!("nve dev — 2-Tier Hot Reload Daemon");
    println!("  package: {}", opts.package);
    println!("  watch:   {}", watch_dir.display());
    println!("  ws:      ws://{bind_addr} (local: {client_ws_url})");
    let web_lock = Arc::new(RwLock::new(()));
    if rebuild_web {
        let web_bind = ws_bind_addr(&opts.host, opts.web_port);
        let listener = match TcpListener::bind(&web_bind) {
            Ok(l) => l,
            Err(e) => {
                eprintln!("error: failed to bind web-shell HTTP {web_bind}: {e}");
                std::process::exit(1);
            }
        };
        let ws_port = opts.port;
        let redirect: static_http::Redirect =
            Arc::new(move |target, host| web_dev_redirect(target, host, ws_port));
        let lock = Arc::clone(&web_lock);
        let serve_root = web_shell_dir.clone();
        std::thread::spawn(move || {
            static_http::serve(listener, serve_root, lock, Some(redirect));
        });
        println!(
            "  web:     http://127.0.0.1:{}/ (dev bundle, rebuilt on save; pass --no-web to skip)",
            opts.web_port
        );
    }
    if opts.skia {
        println!("  preview: live desktop window enabled (--skia)");
    }
    if opts.pair {
        println!(
            "  pair:    enabled (udp:{}, tcp/ws:{})",
            opts.pair_udp_port, opts.pair_ws_port
        );
    }
    println!();

    let clients: Arc<Mutex<Vec<tungstenite::WebSocket<std::net::TcpStream>>>> =
        Arc::new(Mutex::new(Vec::new()));
    let ws_clients = Arc::clone(&clients);
    let bind_addr_thread = bind_addr.clone();

    let ws_listener = match TcpListener::bind(&bind_addr_thread) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("error: failed to bind hot-reload WS {bind_addr_thread}: {e}");
            std::process::exit(1);
        }
    };
    std::thread::spawn(move || {
        for stream in ws_listener.incoming().flatten() {
            let _ = stream.set_nodelay(true);
            if let Ok(mut ws) = tungstenite::accept(stream) {
                let status = HotPatchMsg::DevStatus {
                    message: "Hot reload: connected".into(),
                    latency_ms: 0,
                };
                match status.to_bytes() {
                    Ok(bytes) => {
                        let _ = ws.send(tungstenite::Message::Binary(bytes.into()));
                    }
                    Err(err) => eprintln!("[dev] failed to encode DevStatus: {err}"),
                }
                ws_clients
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(ws);
            }
        }
    });

    let broadcast_msg = |clients: &Arc<Mutex<Vec<tungstenite::WebSocket<std::net::TcpStream>>>>,
                         msg: &HotPatchMsg| {
        let bytes = match msg.to_bytes() {
            Ok(b) => b,
            Err(err) => {
                eprintln!("[dev] failed to encode HotPatchMsg: {err}");
                return;
            }
        };
        let payload = tungstenite::Message::Binary(bytes.into());
        let mut guard = clients.lock().unwrap_or_else(|e| e.into_inner());
        guard.retain_mut(|ws| ws.send(payload.clone()).is_ok());
    };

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
        let clients = Arc::clone(&clients);
        let pair_tx_slot = Arc::clone(&pair_tx_slot);
        let web_lock = Arc::clone(&web_lock);
        move |generation: u64| -> bool {
            let t0 = Instant::now();
            let build_res: Result<PathBuf, String> = match meta_for_build.as_ref() {
                Some(m) => cargo_env::build_package_cdylib_in(m, Some(&package), None, false, false)
                    .map(|b| b.dylib_path),
                None => {
                    let mut cmd = ProcessCommand::new("cargo");
                    cmd.current_dir(&repo_root_for_build)
                        .env("CARGO_TARGET_DIR", &target_dir_for_build)
                        .args(["build", "-p", &package, "--lib"]);
                    cargo_env::run_cargo_json_command(&mut cmd, &format!("cargo build -p {package} --lib"))
                        .and_then(|out| {
                            cargo_env::parse_cdylib_artifact_from_json(
                                &out,
                                "",
                                &package,
                                std::env::consts::DLL_SUFFIX,
                            )
                        })
                }
            };
            let built_dylib = match build_res {
                Ok(path) => {
                    *dylib_for_build.lock().unwrap_or_else(|e| e.into_inner()) = path.clone();
                    Some(path)
                }
                Err(err) => {
                    eprintln!("[dev] {err}");
                    None
                }
            };
            let web_ok = if rebuild_web && built_dylib.is_some() {
                let toolchain_res = {
                    let mut guard = web_toolchain_slot
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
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
                    // Lock-free build + wasm-bindgen staging; HTTP readers remain unblocked.
                    let staged = web_shell::stage_web_shell_dev_bundle(
                        &repo_root_for_build,
                        &target_dir_for_build,
                        &web_out_for_build,
                        &tc,
                    )?;
                    // Hold `web_lock.write()` strictly around atomic publish.
                    let _serving_paused = web_lock.write();
                    web_shell::publish_staged_bundle(staged, &web_out_for_build)
                }) {
                    Ok(_) => true,
                    Err(err) => {
                        eprintln!("[dev] web-shell WASM dev build failed: {err}");
                        false
                    }
                }
            } else {
                true
            };
            let elapsed_ms = t0.elapsed().as_millis() as u64;
            match built_dylib {
                Some(ref built_path) if web_ok => {
                    let msg = make_dylib_reload_msg(generation, built_path, elapsed_ms);
                    println!(
                        "[gen {generation}] rebuilt {package}{} in {elapsed_ms}ms -> {}",
                        if rebuild_web { " + web-wasm" } else { "" },
                        built_path.display()
                    );
                    broadcast_msg(&clients, &msg);
                    if let Some(tx) = pair_tx_slot
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .as_ref()
                    {
                        let _ = tx.send(PairControlMsg::DylibReload(built_path.clone()));
                    }
                    true
                }
                _ => {
                    eprintln!("[gen {generation}] build failed after {elapsed_ms}ms");
                    false
                }
            }
        }
    };

    let start_pair_server = {
        let pair_enabled = opts.pair;
        let pair_host = opts.host.clone();
        let pair_udp_port = opts.pair_udp_port;
        let pair_ws_port = opts.pair_ws_port;
        let pair_token = opts.pair_token.clone();
        let dylib_for_pair = Arc::clone(&dylib_path);
        let pair_tx_slot = Arc::clone(&pair_tx_slot);
        move || {
            if !pair_enabled
                || pair_tx_slot
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .is_some()
            {
                return;
            }
            let token = pair::resolve_or_generate_token(pair_token.clone());
            let live_dylib = dylib_for_pair.lock().unwrap_or_else(|e| e.into_inner()).clone();
            match pair::spawn_dylib_pair_thread(
                live_dylib,
                pair_host.clone(),
                pair_udp_port,
                pair_ws_port,
                token,
                393.0,
                852.0,
                60,
            ) {
                Ok((tx, banner)) => {
                    println!("{banner}");
                    *pair_tx_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
                }
                Err(err) => {
                    eprintln!("[pair] failed to start live pairing server: {err}");
                }
            }
        }
    };

    let initial_ok = build_once(1);
    if initial_ok {
        start_pair_server();
    }

    let watch_owned = watch_dir.clone();
    let clients_for_watch = Arc::clone(&clients);
    let pair_tx_for_watch = Arc::clone(&pair_tx_slot);
    let run_watch_loop = move || {
        let mut has_built_once = initial_ok;
        let mut rsx_cache = rsx_diff::RsxWatchCache::new();
        if has_built_once {
            rsx_cache.seed_dir(&watch_owned);
        }

        let (tx, rx) = unbounded();
        let mut watcher = RecommendedWatcher::new(
            move |res| {
                let _ = tx.send(res);
            },
            Config::default(),
        )
        .expect("create file watcher");
        watcher
            .watch(&watch_owned, RecursiveMode::Recursive)
            .expect("watch directory");

        let mut generation = 1u64;
        println!(
            "Watching for changes ({} cached .rs file(s) for Tier-1 hot-patch; Ctrl-C to stop)...",
            rsx_cache.len()
        );
        loop {
            let Ok(Ok(event)) = rx.recv() else { continue };
            let mut changed_paths: Vec<PathBuf> = event
                .paths
                .iter()
                .filter(|p| is_relevant_source_path(p))
                .cloned()
                .collect();
            if !(should_trigger_rebuild(&event.kind)
                && (event.paths.is_empty() || !changed_paths.is_empty()))
            {
                continue;
            }
            std::thread::sleep(Duration::from_millis(40));
            while let Ok(Ok(extra)) = rx.try_recv() {
                if should_trigger_rebuild(&extra.kind) {
                    for p in extra.paths {
                        if is_relevant_source_path(&p) && !changed_paths.contains(&p) {
                            changed_paths.push(p);
                        }
                    }
                }
            }

            let t_diff = Instant::now();
            let (tier1_patches, fallback_reason) = classify_watch_changes(
                has_built_once,
                &changed_paths,
                &mut rsx_cache,
                generation + 1,
            );

            if let Some(reason) = fallback_reason {
                if let Some(first) = changed_paths.first() {
                    println!("[tier-2] {} ({reason}) — rebuilding...", first.display());
                }
                generation += 1;
                if build_once(generation) {
                    let first_success = !has_built_once;
                    has_built_once = true;
                    rsx_cache.seed_dir(&watch_owned);
                    if first_success {
                        start_pair_server();
                        let _ = skia_ready_tx.try_send(());
                    }
                }
            } else if tier1_patches.is_empty() {
                if let Some(first) = changed_paths.first() {
                    println!(
                        "[watch] {} — comment/whitespace-only edit (no-op)",
                        first.display()
                    );
                }
            } else {
                let elapsed_ms = t_diff.elapsed().as_millis() as u64;
                for (path, messages) in tier1_patches {
                    for mut msg in messages {
                        generation += 1;
                        if let HotPatchMsg::TemplatePatch {
                            generation: ref mut g,
                            ..
                        } = msg
                        {
                            *g = generation;
                        }
                        broadcast_msg(&clients_for_watch, &msg);
                        if let Some(tx) = pair_tx_for_watch
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .as_ref()
                        {
                            match msg.to_bytes() {
                                Ok(bytes) => {
                                    let _ = tx.send(PairControlMsg::Tier1Patch(bytes));
                                }
                                Err(err) => {
                                    eprintln!("[dev] failed to encode Tier-1 HotPatchMsg: {err}");
                                }
                            }
                        }
                    }
                    let status = HotPatchMsg::DevStatus {
                        message: format!(
                            "[tier-1] patched {} in {}ms (0 cargo build)",
                            path.display(),
                            elapsed_ms
                        ),
                        latency_ms: elapsed_ms,
                    };
                    broadcast_msg(&clients_for_watch, &status);
                    println!(
                        "[tier-1] patched {} in {elapsed_ms}ms (0 cargo build)",
                        path.display()
                    );
                }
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
        if let Some(tx) = pair_tx_slot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            let _ = tx.send(PairControlMsg::Shutdown);
        }
        if let Err(err) = preview_res {
            eprintln!("Desktop preview exited with error: {err}");
            std::process::exit(1);
        }
    } else {
        run_watch_loop();
    }
}

fn classify_watch_changes(
    has_built_once: bool,
    changed_paths: &[PathBuf],
    rsx_cache: &mut rsx_diff::RsxWatchCache,
    next_generation: u64,
) -> (Vec<(PathBuf, Vec<HotPatchMsg>)>, Option<String>) {
    if !has_built_once {
        return (Vec::new(), Some("awaiting first successful build".into()));
    }
    if changed_paths.is_empty() {
        return (Vec::new(), Some("unspecified path event".into()));
    }
    let mut tier1_patches = Vec::new();
    let mut typed_changes = Vec::new();
    for path in changed_paths {
        match std::fs::read_to_string(path) {
            Ok(new_src) => match rsx_cache.diff_file(path, &new_src, next_generation) {
                rsx_diff::DiffOutcome::NoOp => {}
                rsx_diff::DiffOutcome::Tier1Patch { patch, messages } => {
                    let file = path.display();
                    typed_changes.extend(patch.attr_changes.iter().map(|c| format!("{file}: {c}")));
                    typed_changes.extend(patch.text_changes.iter().map(|c| format!("{file}: {c}")));
                    tier1_patches.push((path.clone(), messages));
                }
                rsx_diff::DiffOutcome::RequireTier2Rebuild { reason } => {
                    return (Vec::new(), Some(reason));
                }
            },
            Err(err) => {
                return (
                    Vec::new(),
                    Some(format!("could not read {}: {err}", path.display())),
                );
            }
        }
    }
    for change in typed_changes {
        println!("[tier-1] {change}");
    }
    (tier1_patches, None)
}

#[cfg(test)]
#[path = "dev_tests.rs"]
mod tests;
