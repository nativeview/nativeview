//! Worktree-scoped `nve dev` session discovery (`session.json`), append-only JSONL event log
//! (`events.jsonl`), and structured compiler/host diagnostic types for agentic `nve dev wait`.

use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use nve_abi::xxh64;
use serde::{Deserialize, Serialize};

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

/// Worktree-scoped metadata written atomically to `session.json` by `nve dev` on startup.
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
    pub pair_cert_hash: Option<String>,
    pub control_addr: String,
    pub events_path: PathBuf,
}

/// One JSONL record appended to `events.jsonl` by `nve dev`.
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

/// Returns `<target_dir>/nve-dev/<worktree_hash>-<package>/`.
pub(crate) fn session_dir_for(target_dir: &Path, repo_root: &Path, package: &str) -> PathBuf {
    let slug = format!("{}-{}", worktree_hash_hex(repo_root), sanitize_package_slug(package));
    target_dir.join("nve-dev").join(slug)
}

/// Manages a live `nve dev` session directory (`session.json` + `events.jsonl`) with RAII cleanup.
pub(crate) struct DevSessionFiles {
    session_path: PathBuf,
    events_path: PathBuf,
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
        // Truncate events log for this fresh daemon run.
        fs::write(&events_path, b"")
            .map_err(|e| format!("failed to initialize {}: {e}", events_path.display()))?;
        Ok(Self {
            session_path,
            events_path,
            owner_pid: std::process::id(),
        })
    }

    pub(crate) fn events_path(&self) -> &Path {
        &self.events_path
    }

    /// Atomically writes `session.json` via temp file + rename.
    pub(crate) fn write_session_info(&self, info: &DevSessionInfo) -> Result<(), String> {
        let payload = serde_json::to_vec_pretty(info)
            .map_err(|e| format!("failed to serialize dev session info: {e}"))?;
        let tmp = self
            .session_path
            .with_extension(format!("json.tmp.{}", self.owner_pid));
        fs::write(&tmp, payload)
            .map_err(|e| format!("failed to write {}: {e}", tmp.display()))?;
        fs::rename(&tmp, &self.session_path)
            .map_err(|e| format!("failed to publish {}: {e}", self.session_path.display()))?;
        Ok(())
    }

    /// Appends one compact JSON line to `events.jsonl`.
    pub(crate) fn append_event(&self, event: &DevEvent) {
        let Ok(mut line) = serde_json::to_vec(event) else {
            return;
        };
        line.push(b'\n');
        if let Ok(mut file) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.events_path)
        {
            let _ = file.write_all(&line);
        }
    }
}

impl Drop for DevSessionFiles {
    fn drop(&mut self) {
        if let Ok(raw) = fs::read(&self.session_path)
            && let Ok(info) = serde_json::from_slice::<DevSessionInfo>(&raw)
            && info.pid == self.owner_pid
        {
            let _ = fs::remove_file(&self.session_path);
        }
    }
}

/// Probes whether a session's loopback control socket is actively listening.
pub(crate) fn is_session_reachable(info: &DevSessionInfo) -> bool {
    let Ok(addr) = info.control_addr.parse::<SocketAddr>() else {
        return false;
    };
    TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_ok()
}

/// Discovers a live `nve dev` session for the current worktree (optionally filtered by `package`).
pub(crate) fn discover_live_session(
    target_dir: &Path,
    repo_root: &Path,
    package: Option<&str>,
) -> Result<DevSessionInfo, String> {
    if let Some(pkg) = package {
        let path = session_dir_for(target_dir, repo_root, pkg).join("session.json");
        let raw = fs::read(&path).map_err(|_| {
            format!(
                "no `nve dev` session found for package '{pkg}' in this worktree (expected {}). Start one with `cargo nve dev --package {pkg}`.",
                path.display()
            )
        })?;
        let info: DevSessionInfo = serde_json::from_slice(&raw)
            .map_err(|e| format!("corrupt dev session file {}: {e}", path.display()))?;
        if !is_session_reachable(&info) {
            return Err(format!(
                "stale `nve dev` session for '{pkg}' (pid {} not listening on {}). Restart `cargo nve dev --package {pkg}`.",
                info.pid, info.control_addr
            ));
        }
        return Ok(info);
    }

    let root_dir = target_dir.join("nve-dev");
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
            }
        }
    }
    if live.is_empty() {
        return Err(format!(
            "no live `nve dev` session found for worktree '{}'. Start one with `cargo nve dev --package <pkg>`.",
            repo_root.display()
        ));
    }
    live.sort_by_key(|a| std::cmp::Reverse(a.started_ts_ms));
    Ok(live.remove(0))
}
