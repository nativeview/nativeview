//! Worktree-scoped `nv dev` session discovery (`session.json`), append-only JSONL event log
//! (`events.jsonl`), and structured compiler/host diagnostic types for agentic `nv dev wait`.

use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Seek, SeekFrom, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use nativeview_abi::xxh64;
use serde::{Deserialize, Serialize};

const MAX_EVENTS_LOG_BYTES: u64 = 8 * 1024 * 1024;

/// Structured `rustc` / Cargo diagnostic parsed from `--message-format=json-render-diagnostics`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct CompilerDiagnostic {
    pub file: String,
    pub line: u32,
    pub column: u32,
    pub level: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rendered: Option<String>,
}

/// Worktree-scoped metadata written atomically to `session.json` by `nv dev` on startup.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct DevSessionInfo {
    pub pid: u32,
    pub started_ts_ms: u64,
    pub repo_root: PathBuf,
    pub package: String,
    pub watched_roots: Vec<PathBuf>,
    pub ws_url: String,
    pub ws_port: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub web_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub web_port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pair_ws_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pair_udp_addr: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pair_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pair_uri: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pair_lan_uri: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pair_cert_hash: Option<String>,
    pub control_addr: String,
    pub events_path: PathBuf,
}

/// One JSONL record appended to `events.jsonl` by `nv dev`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub(crate) enum DevEvent {
    Ready {
        ts_ms: u64,
        pid: u32,
        package: String,
        ws_url: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        web_url: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pair_uri: Option<String>,
        watched_roots: Vec<String>,
    },
    CycleStarted {
        ts_ms: u64,
        seq: u64,
        generation: u64,
        tier: String,
        files: Vec<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    NoOp {
        ts_ms: u64,
        seq: u64,
        generation: u64,
        files: Vec<String>,
    },
    Built {
        ts_ms: u64,
        seq: u64,
        generation: u64,
        tier: String,
        files: Vec<String>,
        build_ms: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        dylib_path: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        web_bundle_hash: Option<String>,
        clients_notified: usize,
    },
    Error {
        ts_ms: u64,
        seq: u64,
        generation: u64,
        tier: String,
        files: Vec<String>,
        build_ms: u64,
        message: String,
        diagnostics: Vec<CompilerDiagnostic>,
    },
    HostAck {
        ts_ms: u64,
        seq: u64,
        generation: u64,
        host_kind: String,
        host_id: String,
        ok: bool,
        applied: bool,
        applied_ms: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
    HostConnection {
        ts_ms: u64,
        host_kind: String,
        host_id: String,
        connected: bool,
    },
}

impl DevSessionInfo {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn initial(
        repo_root: PathBuf,
        package: String,
        watched_roots: Vec<PathBuf>,
        ws_url: String,
        ws_port: u16,
        web_url: Option<String>,
        web_port: Option<u16>,
        control_addr: String,
        events_path: PathBuf,
    ) -> Self {
        Self {
            pid: std::process::id(),
            started_ts_ms: now_unix_ms(),
            repo_root,
            package,
            watched_roots,
            ws_url,
            ws_port,
            web_url,
            web_port,
            pair_ws_url: None,
            pair_udp_addr: None,
            pair_token: None,
            pair_uri: None,
            pair_lan_uri: None,
            pair_cert_hash: None,
            control_addr,
            events_path,
        }
    }

    pub(crate) fn ready_event(&self) -> DevEvent {
        DevEvent::Ready {
            ts_ms: now_unix_ms(),
            pid: self.pid,
            package: self.package.clone(),
            ws_url: self.ws_url.clone(),
            web_url: self.web_url.clone(),
            pair_uri: self.pair_uri.clone(),
            watched_roots: self
                .watched_roots
                .iter()
                .map(|r| r.display().to_string())
                .collect(),
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn print_dev_banner(
    package_name: &str,
    manifest_dir: &Path,
    watch_roots: &[PathBuf],
    host: &str,
    ws_port: u16,
    client_ws_url: &str,
    control_addr: SocketAddr,
    events_path: &Path,
    web_banner: Option<(&str, &str)>,
    desktop_shell: Option<crate::build::host_cache::HostShell>,
    pair_ports: Option<(u16, u16)>,
    target_label: Option<&str>,
    companion_label: Option<&str>,
) {
    println!("nv dev — 2-Tier Hot Reload Daemon");
    println!("  package: {package_name} ({})", manifest_dir.display());
    println!(
        "  watch:   {} root(s) (primary: {})",
        watch_roots.len(),
        watch_roots[0].display()
    );
    println!("  ws:      ws://{host}:{ws_port} (local: {client_ws_url})");
    println!(
        "  control: {control_addr} (events: {})",
        events_path.display()
    );
    if let Some((url, detail)) = web_banner {
        println!("  web:     {url} ({detail})");
    }
    if let Some(shell) = desktop_shell {
        let label = if shell == crate::build::host_cache::HostShell::Tui {
            "terminal TUI"
        } else {
            "live desktop window"
        };
        println!("  preview: {label} enabled (shell={})", shell.as_str());
    }
    if let Some((udp, ws)) = pair_ports {
        println!("  pair:    enabled (udp:{udp}, tcp/ws:{ws}; pass --no-pair to disable)");
    }
    if let Some(label) = target_label {
        println!("  target:  {label} (will launch automatically after initial build)");
    }
    if let Some(label) = companion_label {
        println!("  companion: {label} (opens installed Companion Shell via nv://pair)");
    }
    println!();
}

#[inline]
pub(crate) fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Computes the deterministic worktree hash prefix (`16` lowercase hex digits) via `xxh64`.
pub(crate) fn worktree_hash_hex(repo_root: &Path) -> String {
    let canon = fs::canonicalize(repo_root).unwrap_or_else(|_| repo_root.to_path_buf());
    let h = xxh64(canon.to_string_lossy().as_bytes(), 0);
    format!("{h:016x}")
}

fn sanitize_package_slug(package: &str) -> String {
    package
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Returns `<target_dir>/nv-dev/<worktree_hash>-<package>/`.
pub(crate) fn session_dir_for(target_dir: &Path, repo_root: &Path, package: &str) -> PathBuf {
    let slug = format!(
        "{}-{}",
        worktree_hash_hex(repo_root),
        sanitize_package_slug(package)
    );
    target_dir.join("nv-dev").join(slug)
}

/// Manages a live `nv dev` session directory (`session.json` + `events.jsonl`) with RAII cleanup
/// and serialized, size-bounded JSONL writes.
pub(crate) struct DevSessionFiles {
    session_path: PathBuf,
    events_path: PathBuf,
    events_file: Mutex<(File, u64)>,
    owner_pid: u32,
}

impl DevSessionFiles {
    pub(crate) fn create(
        target_dir: &Path,
        repo_root: &Path,
        package: &str,
    ) -> Result<Self, String> {
        let dir = session_dir_for(target_dir, repo_root, package);
        fs::create_dir_all(&dir)
            .map_err(|e| format!("failed to create dev session dir {}: {e}", dir.display()))?;
        let session_path = dir.join("session.json");
        let events_path = dir.join("events.jsonl");
        let file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&events_path)
            .map_err(|e| format!("failed to initialize {}: {e}", events_path.display()))?;
        Ok(Self {
            session_path,
            events_path,
            events_file: Mutex::new((file, 0)),
            owner_pid: std::process::id(),
        })
    }

    pub(crate) fn events_path(&self) -> &Path {
        &self.events_path
    }

    #[cfg(test)]
    pub(crate) fn session_path(&self) -> &Path {
        &self.session_path
    }

    /// Path to the worktree-scoped dev log file used when a foreground TUI host owns the terminal.
    pub(crate) fn tui_log_path(&self) -> PathBuf {
        self.events_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("tui-dev.log")
    }

    /// Path to the headless text cell-grid snapshot emitted when `nv dev -t tui` runs without a TTY
    /// or with `--headless`.
    pub(crate) fn tui_screenshot_path(&self) -> PathBuf {
        self.events_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("tui-screenshot.txt")
    }

    /// Removes `session.json` if it still belongs to this process (called on SIGINT/SIGTERM and `Drop`).
    pub(crate) fn cleanup_session_file(&self) {
        if let Ok(raw) = fs::read(&self.session_path)
            && let Ok(info) = serde_json::from_slice::<DevSessionInfo>(&raw)
            && info.pid == self.owner_pid
        {
            let _ = fs::remove_file(&self.session_path);
        }
    }

    /// Atomically writes `session.json` via temp file + cross-platform replace.
    pub(crate) fn write_session_info(&self, info: &DevSessionInfo) -> Result<(), String> {
        let payload = serde_json::to_vec_pretty(info)
            .map_err(|e| format!("failed to serialize dev session info: {e}"))?;
        let tmp = self
            .session_path
            .with_extension(format!("json.tmp.{}", self.owner_pid));
        fs::write(&tmp, payload).map_err(|e| format!("failed to write {}: {e}", tmp.display()))?;
        crate::web_shell::atomic_replace_file(&tmp, &self.session_path)?;
        Ok(())
    }

    /// Appends one serialized compact JSON line to `events.jsonl` (capped at `MAX_EVENTS_LOG_BYTES`).
    pub(crate) fn append_event(&self, event: &DevEvent) {
        let Ok(mut line) = serde_json::to_vec(event) else {
            return;
        };
        line.push(b'\n');
        let mut guard = self.events_file.lock().unwrap_or_else(|e| e.into_inner());
        let (ref mut file, ref mut written) = *guard;
        if *written + line.len() as u64 > MAX_EVENTS_LOG_BYTES {
            let _ = file.set_len(0);
            let _ = file.seek(SeekFrom::Start(0));
            *written = 0;
        }
        if file.write_all(&line).is_ok() {
            *written += line.len() as u64;
        }
    }
}

impl Drop for DevSessionFiles {
    fn drop(&mut self) {
        self.cleanup_session_file();
    }
}

/// Fast filesystem resolution of `(session_root, target_dir)` from `start_dir` without spawning
/// `cargo metadata`. For in-SDK standalone `[workspace]` examples, walks up to the enclosing NV
/// SDK root so `nv dev wait`, `nv dev status`, and `nv run --pair-dev` resolve the same session
/// directory from either the repo root or the example directory.
pub(crate) fn fast_workspace_and_target_dir_from(start_dir: &Path) -> Option<(PathBuf, PathBuf)> {
    let mut cur = start_dir;
    let mut workspace_root = None;
    loop {
        let manifest = cur.join("Cargo.toml");
        if manifest.is_file() {
            let text = fs::read_to_string(&manifest).unwrap_or_default();
            if text.contains("[workspace]") || cur.join("Cargo.lock").is_file() {
                workspace_root = Some(cur.to_path_buf());
                break;
            }
            if workspace_root.is_none() {
                workspace_root = Some(cur.to_path_buf());
            }
        }
        let Some(parent) = cur.parent() else {
            break;
        };
        cur = parent;
    }
    let ws_root = workspace_root?;
    let session_root = ws_root
        .ancestors()
        .find(|d| {
            crate::cargo_env::app_context::is_nv_sdk_root(d)
                && !d
                    .join(crate::cargo_env::sdk::SDK_MANIFEST_FILENAME)
                    .is_file()
        })
        .map(Path::to_path_buf)
        .unwrap_or(ws_root);
    let target_dir = crate::cargo_env::resolve_target_dir_with_env(
        &session_root,
        start_dir,
        None,
        std::env::var_os("CARGO_TARGET_DIR").as_deref(),
    );
    Some((session_root, target_dir))
}

/// Verifies that a session's loopback control socket is live AND belongs to `info.pid` +
/// `info.package` (preventing stale ephemeral-port reuse from spoofing a dead session).
pub(crate) fn is_session_reachable(info: &DevSessionInfo) -> bool {
    let Ok(addr) = info.control_addr.parse::<SocketAddr>() else {
        return false;
    };
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(250)) else {
        return false;
    };
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(400)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(400)));
    if stream.write_all(b"{\"cmd\":\"status\"}\n").is_err() || stream.flush().is_err() {
        return false;
    }
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return false;
    }
    let Ok(val) = serde_json::from_str::<serde_json::Value>(line.trim()) else {
        return false;
    };
    let pid_ok = val
        .get("pid")
        .and_then(serde_json::Value::as_u64)
        .is_none_or(|p| p == u64::from(info.pid));
    let pkg_ok = val
        .get("package")
        .and_then(serde_json::Value::as_str)
        .is_none_or(|p| p.is_empty() || p == info.package);
    val.get("status").is_some() && pid_ok && pkg_ok
}

fn candidate_session_packages(pkg: &str) -> Vec<String> {
    let mut out = vec![pkg.to_owned()];
    if !pkg.ends_with("-cdylib") {
        out.push(format!("{pkg}-cdylib"));
    }
    if let Some(stripped) = pkg.strip_suffix("-app")
        && !stripped.is_empty()
    {
        out.push(stripped.to_owned());
    }
    out
}

/// Discovers a live `nv dev` session for the current worktree (optionally filtered by `package`),
/// pruning verified-dead `session.json` files along the way.
pub(crate) fn discover_live_session(
    target_dir: &Path,
    repo_root: &Path,
    package: Option<&str>,
) -> Result<DevSessionInfo, String> {
    if let Some(pkg) = package {
        let candidates = candidate_session_packages(pkg);
        let primary_path = session_dir_for(target_dir, repo_root, pkg).join("session.json");
        let Some((matched_pkg, path, raw)) = candidates.iter().find_map(|cand| {
            let p = session_dir_for(target_dir, repo_root, cand).join("session.json");
            fs::read(&p).ok().map(|bytes| (cand.as_str(), p, bytes))
        }) else {
            return Err(format!(
                "no `nv dev` session found for package '{pkg}' in this worktree (expected {}). Start one with `cargo nv dev --package {pkg}`.",
                primary_path.display()
            ));
        };
        let info: DevSessionInfo = serde_json::from_slice(&raw)
            .map_err(|e| format!("corrupt dev session file {}: {e}", path.display()))?;
        if !is_session_reachable(&info) {
            let _ = fs::remove_file(&path);
            return Err(format!(
                "stale `nv dev` session for '{matched_pkg}' (pid {} not listening on {}). Restart `cargo nv dev --package {pkg}`.",
                info.pid, info.control_addr
            ));
        }
        return Ok(info);
    }

    let root_dir = target_dir.join("nv-dev");
    let prefix = format!("{}-", worktree_hash_hex(repo_root));
    let mut live: Vec<DevSessionInfo> = Vec::new();
    if let Ok(entries) = fs::read_dir(&root_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name_str) = name.to_str() else {
                continue;
            };
            if !name_str.starts_with(&prefix) {
                continue;
            }
            let session_path = entry.path().join("session.json");
            let Ok(raw) = fs::read(&session_path) else {
                continue;
            };
            let Ok(info) = serde_json::from_slice::<DevSessionInfo>(&raw) else {
                continue;
            };
            if is_session_reachable(&info) {
                live.push(info);
            } else {
                let _ = fs::remove_file(&session_path);
            }
        }
    }
    if live.is_empty() {
        return Err(format!(
            "no live `nv dev` session found for worktree '{}'. Start one with `cargo nv dev --package <pkg>`.",
            repo_root.display()
        ));
    }
    live.sort_by_key(|a| std::cmp::Reverse(a.started_ts_ms));
    Ok(live.remove(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidate_session_packages_covers_split_cdylib_and_app_suffixes() {
        assert_eq!(
            candidate_session_packages("nativeview-docs-site"),
            vec!["nativeview-docs-site", "nativeview-docs-site-cdylib"]
        );
        assert_eq!(
            candidate_session_packages("nativeview-studio-workspace-app"),
            vec![
                "nativeview-studio-workspace-app",
                "nativeview-studio-workspace-app-cdylib",
                "nativeview-studio-workspace",
            ]
        );
        assert_eq!(
            candidate_session_packages("nativeview-docs-site-cdylib"),
            vec!["nativeview-docs-site-cdylib"]
        );
    }
}
