//! Loopback `127.0.0.1:0` JSON-line control server and CLI handlers for `nv dev wait` and
//! `nv dev status`.

use std::io::{BufRead, BufReader, Read as _, Write as _};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use clap::Subcommand;

use super::control::{ControlRequest, ControlResponse, DevCoordinator, WaitForMode};
use super::session::{DevSessionInfo, discover_live_session};
use super::settle::make_error_resp;
use super::{
    DEFAULT_DEV_HOST, DEFAULT_DEV_PORT, DEFAULT_DEV_WEB_PORT, DEFAULT_PAIR_UDP_PORT,
    DEFAULT_PAIR_WS_PORT, DevOptions,
};

/// Client subcommands under `nv dev` (`nv dev wait`, `nv dev status`).
#[derive(Subcommand, Debug, Clone, PartialEq, Eq)]
pub(crate) enum DevAction {
    /// Block until `nv dev` processes recent edits and connected hosts acknowledge the new frame.
    Wait {
        /// Optional edited file path(s) to verify against watched roots and force-scan immediately.
        paths: Vec<PathBuf>,
        /// Target a specific package session when multiple `nv dev` daemons run in this worktree.
        #[arg(long, short = 'p')]
        package: Option<String>,
        /// Maximum time to wait in milliseconds before returning exit code 2.
        #[arg(long, default_value_t = 30_000)]
        timeout_ms: u64,
        /// Settlement condition: `auto` (wait for connected hosts, else build), `build`, or `ack`.
        #[arg(long, value_enum, default_value_t = WaitForMode::Auto)]
        wait_for: WaitForMode,
        /// Fail fast with exit code 2 if zero hosts are connected.
        #[arg(long, default_value_t = false)]
        require_host: bool,
        /// Emit machine-readable JSON output.
        #[arg(long, default_value_t = false)]
        json: bool,
    },
    /// Show the live worktree-scoped `nv dev` session endpoints, pair URI, and connected hosts.
    Status {
        /// Target a specific package session when multiple `nv dev` daemons run in this worktree.
        #[arg(long, short = 'p')]
        package: Option<String>,
        /// Emit machine-readable JSON output.
        #[arg(long, default_value_t = false)]
        json: bool,
    },
}

const MAX_CONTROL_CONNS: usize = 32;
const MAX_CONTROL_REQ_BYTES: u64 = 256 * 1024;

/// Loopback-only JSON-line TCP control server bound to `127.0.0.1:0`.
pub(crate) struct DevControlServer {
    local_addr: SocketAddr,
    stop: Arc<AtomicBool>,
}

impl DevControlServer {
    pub(crate) fn bind(coord: Arc<DevCoordinator>) -> Result<Self, String> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|e| format!("failed to bind dev control socket: {e}"))?;
        let local_addr = listener
            .local_addr()
            .map_err(|e| format!("failed to read dev control local_addr: {e}"))?;
        let stop = Arc::new(AtomicBool::new(false));
        let stop_ref = Arc::clone(&stop);
        let active = Arc::new(AtomicUsize::new(0));

        let _ = std::thread::Builder::new()
            .name("nv-dev-control".to_owned())
            .spawn(move || {
                while !stop_ref.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            if stop_ref.load(Ordering::Acquire) {
                                break;
                            }
                            if active.fetch_add(1, Ordering::AcqRel) >= MAX_CONTROL_CONNS {
                                active.fetch_sub(1, Ordering::AcqRel);
                                continue;
                            }
                            let c = Arc::clone(&coord);
                            let active_ref = Arc::clone(&active);
                            if std::thread::Builder::new()
                                .name("nv-dev-control-req".to_owned())
                                .spawn(move || {
                                    handle_control_conn(stream, &c);
                                    active_ref.fetch_sub(1, Ordering::AcqRel);
                                })
                                .is_err()
                            {
                                active.fetch_sub(1, Ordering::AcqRel);
                            }
                        }
                        Err(_) => {
                            if stop_ref.load(Ordering::Acquire) {
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(20));
                        }
                    }
                }
            });

        Ok(Self { local_addr, stop })
    }

    pub(crate) fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }
}

impl Drop for DevControlServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = TcpStream::connect_timeout(&self.local_addr, Duration::from_millis(50));
    }
}

fn handle_control_conn(stream: TcpStream, coord: &DevCoordinator) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let Ok(mut writer) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(stream.take(MAX_CONTROL_REQ_BYTES));
    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    let resp = match serde_json::from_str::<ControlRequest>(line.trim()) {
        Ok(req) => coord.handle_request(req),
        Err(err) => make_error_resp(
            "bad_request",
            "",
            0,
            0,
            0,
            Vec::new(),
            Vec::new(),
            format!("invalid control request: {err}"),
            None,
        ),
    };
    if let Ok(mut out) = serde_json::to_vec(&resp) {
        out.push(b'\n');
        let _ = writer.write_all(&out);
        let _ = writer.flush();
    }
}

/// Sends one [`ControlRequest`] to a live `nv dev` session over its loopback control socket.
pub(crate) fn send_control_request(
    session: &DevSessionInfo,
    req: &ControlRequest,
    read_timeout: Duration,
) -> Result<ControlResponse, String> {
    let addr: SocketAddr = session
        .control_addr
        .parse()
        .map_err(|e| format!("invalid control_addr '{}': {e}", session.control_addr))?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2))
        .map_err(|e| format!("failed to connect to `nv dev` control socket {addr}: {e}"))?;
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(read_timeout));
    let mut payload =
        serde_json::to_vec(req).map_err(|e| format!("serialize control request: {e}"))?;
    payload.push(b'\n');
    stream
        .write_all(&payload)
        .map_err(|e| format!("write control request: {e}"))?;
    stream
        .flush()
        .map_err(|e| format!("flush control request: {e}"))?;

    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .map_err(|e| format!("read control response: {e}"))?;
    serde_json::from_str(line.trim()).map_err(|e| format!("decode control response: {e}"))
}

/// Executes `nv dev wait` and returns the exit code (`0` = ok, `1` = build/host error, `2` = timeout/unavailable).
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_dev_wait(
    target_dir: &Path,
    repo_root: &Path,
    package: Option<&str>,
    paths: Vec<PathBuf>,
    timeout_ms: u64,
    wait_for: WaitForMode,
    require_host: bool,
    json_output: bool,
) -> i32 {
    let session = match discover_live_session(target_dir, repo_root, package) {
        Ok(s) => s,
        Err(err) => {
            if json_output {
                println!(
                    "{}",
                    serde_json::json!({ "ok": false, "status": "not_running", "error": err })
                );
            } else {
                eprintln!("nv dev wait: {err}");
            }
            return 2;
        }
    };
    let abs_paths: Vec<PathBuf> = paths
        .into_iter()
        .map(|p| {
            if p.is_absolute() {
                p
            } else {
                std::env::current_dir().map(|cwd| cwd.join(&p)).unwrap_or(p)
            }
        })
        .collect();
    let req = ControlRequest::Settle {
        paths: abs_paths,
        timeout_ms,
        wait_for,
        require_host,
    };
    let read_timeout = Duration::from_millis(timeout_ms.saturating_add(5_000));
    match send_control_request(&session, &req, read_timeout) {
        Ok(resp) => {
            if json_output {
                if let Ok(text) = serde_json::to_string_pretty(&resp) {
                    println!("{text}");
                }
            } else {
                print_human_wait_response(&resp);
            }
            if resp.ok {
                0
            } else if matches!(
                resp.status.as_str(),
                "timeout" | "outside_watch_roots" | "no_hosts_connected"
            ) {
                2
            } else {
                1
            }
        }
        Err(err) => {
            if json_output {
                println!(
                    "{}",
                    serde_json::json!({ "ok": false, "status": "control_error", "error": err })
                );
            } else {
                eprintln!("nv dev wait: {err}");
            }
            2
        }
    }
}

/// Executes `nv dev status` and returns the exit code (`0` = live, `2` = not running).
pub(crate) fn run_dev_status(
    target_dir: &Path,
    repo_root: &Path,
    package: Option<&str>,
    json_output: bool,
) -> i32 {
    let session = match discover_live_session(target_dir, repo_root, package) {
        Ok(s) => s,
        Err(err) => {
            if json_output {
                println!(
                    "{}",
                    serde_json::json!({ "ok": false, "status": "not_running", "error": err })
                );
            } else {
                eprintln!("nv dev status: {err}");
            }
            return 2;
        }
    };
    let resp = send_control_request(&session, &ControlRequest::Status, Duration::from_secs(3));
    match resp {
        Ok(st) => {
            if json_output {
                let payload = serde_json::json!({
                    "ok": st.ok,
                    "status": st.status,
                    "session": session,
                    "state": st,
                });
                if let Ok(text) = serde_json::to_string_pretty(&payload) {
                    println!("{text}");
                }
            } else {
                println!(
                    "nv dev session '{}' (pid {}):",
                    session.package, session.pid
                );
                println!("  ws:      {}", session.ws_url);
                if let Some(ref web) = session.web_url {
                    println!("  web:     {web}");
                }
                if let Some(ref uri) = session.pair_uri {
                    println!("  pair:    {uri}");
                }
                println!("  events:  {}", session.events_path.display());
                println!(
                    "  state:   {} (gen #{}, tier {}, hosts={}/{})",
                    st.status, st.generation, st.tier, st.acked_hosts, st.connected_hosts
                );
            }
            0
        }
        Err(err) => {
            if json_output {
                println!(
                    "{}",
                    serde_json::json!({
                        "ok": false,
                        "status": "control_error",
                        "session": session,
                        "error": err,
                    })
                );
            } else {
                eprintln!("nv dev status: {err}");
            }
            2
        }
    }
}

fn print_human_wait_response(resp: &ControlResponse) {
    if resp.ok {
        println!(
            "[{}] gen #{} ({}) build={}ms ack={}ms hosts={}/{}",
            resp.status,
            resp.generation,
            resp.tier,
            resp.build_ms,
            resp.ack_ms,
            resp.acked_hosts,
            resp.connected_hosts
        );
        return;
    }
    eprintln!(
        "[{}] {}",
        resp.status,
        resp.error.as_deref().unwrap_or("reload failed")
    );
    for d in &resp.diagnostics {
        if d.file.is_empty() {
            eprintln!("  {}: {}", d.level, d.message);
            if let Some(ref rendered) = d.rendered {
                eprintln!("{rendered}");
            }
        } else {
            eprintln!(
                "  {}:{}:{}: {}: {}",
                d.file, d.line, d.column, d.level, d.message
            );
        }
    }
    if let Some(ref hint) = resp.hint {
        eprintln!("hint: {hint}");
    }
}

/// Rejects daemon-only `nv dev` flags when a client subcommand (`wait` / `status`) is invoked.
pub(crate) fn validate_dev_subcommand_flags(
    action: &DevAction,
    opts: &DevOptions,
) -> Result<(), String> {
    let sub = match action {
        DevAction::Wait { .. } => "nv dev wait",
        DevAction::Status { .. } => "nv dev status",
    };
    let rejected: &[(&str, bool)] = &[
        ("--sdk-root", opts.sdk_root.is_some()),
        ("--watch", !opts.watch.is_empty()),
        ("--host", opts.host != DEFAULT_DEV_HOST),
        ("--port", opts.port != DEFAULT_DEV_PORT),
        ("--web", opts.web),
        ("--web-port", opts.web_port != DEFAULT_DEV_WEB_PORT),
        ("--no-web", opts.no_web),
        ("--skia", opts.skia),
        ("--shell", opts.shell.is_some()),
        ("--pair", opts.pair),
        ("--no-pair", opts.no_pair),
        (
            "--pair-udp-port",
            opts.pair_udp_port != DEFAULT_PAIR_UDP_PORT,
        ),
        ("--pair-ws-port", opts.pair_ws_port != DEFAULT_PAIR_WS_PORT),
        ("--pair-token", opts.pair_token.is_some()),
        ("--auto-ports", opts.auto_ports),
        ("--target", opts.target.is_some()),
        ("--device", opts.device.is_some()),
        ("--team", opts.team.is_some()),
        ("--headless", opts.headless),
        ("--companion", opts.companion),
        ("--companion-target", opts.companion_target.is_some()),
        ("--no-mdns", opts.no_mdns),
    ];
    let bad: Vec<&str> = rejected
        .iter()
        .filter_map(|&(flag, set)| set.then_some(flag))
        .collect();
    if !bad.is_empty() {
        return Err(format!(
            "daemon-only flag(s) {} cannot be used with `{sub}`",
            bad.join(", ")
        ));
    }
    Ok(())
}

fn nearest_existing_dir(path: &Path) -> Option<PathBuf> {
    if path.is_dir() {
        return Some(path.to_path_buf());
    }
    path.ancestors()
        .skip(1)
        .find(|a| a.is_dir())
        .map(Path::to_path_buf)
}

/// Resolves `(session_root, target_dir)` for `nv dev wait` / `nv dev status`, checking
/// `app_path` and the first `wait_paths` entry before falling back to `cwd`.
pub(crate) fn resolve_dev_client_workspace_dirs_from(
    app_path: Option<&Path>,
    wait_paths: &[PathBuf],
    cwd: &Path,
) -> Option<(PathBuf, PathBuf)> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(ap) = app_path {
        let abs = crate::cargo_env::absolutize_path_from(ap, cwd);
        if let Some(dir) = nearest_existing_dir(&abs) {
            candidates.push(dir);
        }
    }
    if let Some(first) = wait_paths.first() {
        let abs = crate::cargo_env::absolutize_path_from(first, cwd);
        if let Some(dir) = nearest_existing_dir(&abs) {
            candidates.push(dir);
        }
    }
    candidates.push(cwd.to_path_buf());

    for dir in candidates {
        if let Some(found) = super::session::fast_workspace_and_target_dir_from(&dir) {
            return Some(found);
        }
    }
    None
}

pub(crate) fn resolve_dev_client_workspace_dirs(
    app_path: Option<&Path>,
    wait_paths: &[PathBuf],
) -> (PathBuf, PathBuf) {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    if let Some(fast) = resolve_dev_client_workspace_dirs_from(app_path, wait_paths, &cwd) {
        return fast;
    }
    let meta = crate::cargo_env::load_cargo_metadata(None).ok();
    let repo_root = crate::cargo_env::workspace_root_from_meta(meta.as_ref());
    let target_dir = meta
        .as_ref()
        .map(|m| m.target_directory.clone())
        .unwrap_or_else(|| crate::cargo_env::resolve_cargo_target_dir_or_fallback(&repo_root));
    (repo_root, target_dir)
}
