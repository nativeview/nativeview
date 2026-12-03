//! Structured Cargo compiler diagnostics (`--message-format=json-render-diagnostics`) and
//! transitive workspace path-dependency watch-root discovery for `nve dev`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, Stdio};

use crate::cargo_env::{self, CargoMetadata};
use crate::dev_session::CompilerDiagnostic;

const MAX_STDERR_TAIL_BYTES: usize = 16 * 1024;

/// Output of a Cargo JSON build capturing both stdout JSON lines and a bounded stderr tail
/// while streaming human-readable stderr live.
pub(crate) struct CargoJsonOutput {
    pub success: bool,
    pub status_desc: String,
    pub stdout: Vec<u8>,
    pub stderr_tail: String,
}

/// Runs `cmd` with `--message-format=json-render-diagnostics`, streaming stderr live to this
/// process's stderr while also capturing a bounded tail for linker/manifest fallback errors.
pub(crate) fn run_cargo_json_command_detailed(
    cmd: &mut ProcessCommand,
    description: &str,
) -> Result<CargoJsonOutput, String> {
    cmd.arg("--message-format=json-render-diagnostics")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to invoke `{description}`: {e}"))?;

    let stderr_pipe = child.stderr.take();
    let stderr_handle = std::thread::spawn(move || {
        let mut tail = String::new();
        if let Some(pipe) = stderr_pipe {
            let mut reader = BufReader::new(pipe);
            let mut raw = Vec::new();
            loop {
                raw.clear();
                match reader.read_until(b'\n', &mut raw) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let line = String::from_utf8_lossy(&raw);
                        let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
                        eprintln!("{trimmed}");
                        tail.push_str(trimmed);
                        tail.push('\n');
                        if tail.len() > MAX_STDERR_TAIL_BYTES * 2 {
                            let keep_from = tail.len().saturating_sub(MAX_STDERR_TAIL_BYTES);
                            let cut = tail.ceil_char_boundary(keep_from);
                            tail.drain(..cut);
                        }
                    }
                }
            }
        }
        tail
    });

    let out = child
        .wait_with_output()
        .map_err(|e| format!("failed waiting for `{description}`: {e}"))?;
    let stderr_tail = stderr_handle.join().unwrap_or_default();

    Ok(CargoJsonOutput {
        success: out.status.success(),
        status_desc: out.status.to_string(),
        stdout: out.stdout,
        stderr_tail,
    })
}

/// Extracts structured `rustc` compiler diagnostics from Cargo's JSON stdout stream.
pub(crate) fn parse_compiler_diagnostics_from_json(stdout: &[u8]) -> Vec<CompilerDiagnostic> {
    let mut errors = Vec::new();
    let mut others = Vec::new();
    for line in stdout.split(|&b| b == b'\n') {
        if line.is_empty() {
            continue;
        }
        let Ok(val) = serde_json::from_slice::<serde_json::Value>(line) else {
            continue;
        };
        if val.get("reason").and_then(serde_json::Value::as_str) != Some("compiler-message") {
            continue;
        }
        let Some(msg_obj) = val.get("message") else {
            continue;
        };
        let level = msg_obj
            .get("level")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("error")
            .to_owned();
        if level != "error" && level != "failure-note" {
            continue;
        }
        let message = msg_obj
            .get("message")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_owned();
        if message.is_empty() || message.starts_with("aborting due to") {
            continue;
        }
        let code = msg_obj
            .pointer("/code/code")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned);
        let rendered = msg_obj
            .get("rendered")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned);
        let spans = msg_obj
            .get("spans")
            .and_then(serde_json::Value::as_array);
        let primary = spans.and_then(|arr| {
            arr.iter()
                .find(|s| s.get("is_primary").and_then(serde_json::Value::as_bool) == Some(true))
                .or_else(|| arr.first())
        });
        let (file, line_no, col_no) = match primary {
            Some(s) => (
                s.get("file_name")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                s.get("line_start")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0) as u32,
                s.get("column_start")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0) as u32,
            ),
            None => (String::new(), 0, 0),
        };
        let diag = CompilerDiagnostic {
            file,
            line: line_no,
            column: col_no,
            level: level.clone(),
            code,
            message,
            rendered,
        };
        if level == "error" {
            errors.push(diag);
        } else {
            others.push(diag);
        }
    }
    if errors.is_empty() { others } else { errors }
}

/// Builds a workspace package's `cdylib`, returning either its authoritative path or
/// `(summary_message, structured_diagnostics)` (falling back to stderr tail for linker/manifest errors).
pub(crate) fn build_package_cdylib_detailed(
    meta: Option<&CargoMetadata>,
    repo_root: &Path,
    target_dir: &Path,
    package: &str,
) -> Result<PathBuf, (String, Vec<CompilerDiagnostic>)> {
    let (pkg_id, lib_name) = match meta.and_then(|m| cargo_env::find_package(m, package)) {
        Some(pkg) => (
            pkg.id.clone(),
            pkg.cdylib_name
                .clone()
                .unwrap_or_else(|| package.replace('-', "_")),
        ),
        None => (String::new(), package.replace('-', "_")),
    };

    let mut cmd = ProcessCommand::new("cargo");
    cmd.current_dir(repo_root)
        .env("CARGO_TARGET_DIR", target_dir)
        .arg("build");
    if repo_root.join("Cargo.lock").is_file() {
        cmd.arg("--locked");
    }
    cmd.args(["-p", package, "--lib"]);
    let desc = format!("cargo build -p {package} --lib");
    let out = run_cargo_json_command_detailed(&mut cmd, &desc)
        .map_err(|e| (e, Vec::new()))?;
    if !out.success {
        let mut diags = parse_compiler_diagnostics_from_json(&out.stdout);
        let msg = if let Some(first) = diags.first() {
            if first.file.is_empty() {
                first.message.clone()
            } else {
                format!("{}:{}:{}: {}", first.file, first.line, first.column, first.message)
            }
        } else {
            let tail = out.stderr_tail.trim();
            let summary = summarize_stderr_error(tail);
            if !tail.is_empty() {
                diags.push(CompilerDiagnostic {
                    file: String::new(),
                    line: 0,
                    column: 0,
                    level: "error".to_owned(),
                    code: None,
                    message: summary.clone(),
                    rendered: Some(tail.to_owned()),
                });
            }
            if summary.is_empty() {
                format!("`{desc}` failed with {}", out.status_desc)
            } else {
                summary
            }
        };
        return Err((msg, diags));
    }

    let dylib_path = cargo_env::parse_cdylib_artifact_from_json(
        &out.stdout,
        &pkg_id,
        &lib_name,
        std::env::consts::DLL_SUFFIX,
    )
    .map_err(|e| (e, Vec::new()))?;
    Ok(dylib_path)
}

pub(crate) fn summarize_stderr_error(stderr_tail: &str) -> String {
    let trimmed = stderr_tail.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    for line in trimmed.lines() {
        let l = line.trim();
        if l.starts_with("error:")
            || l.starts_with("error[")
            || l.starts_with("Caused by:")
            || l.contains("undefined reference")
            || l.contains("Undefined symbols")
        {
            return l.to_owned();
        }
    }
    trimmed
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with("note:") && !l.starts_with('|'))
        .unwrap_or(trimmed)
        .to_owned()
}

/// Walks the transitive non-dev workspace path-dependency closure of `package` directly from
/// already-loaded [`CargoMetadata`] (zero extra `cargo metadata` subprocesses).
pub(crate) fn workspace_dep_watch_roots_from_meta(
    meta: &CargoMetadata,
    package: &str,
) -> Vec<PathBuf> {
    let mut by_manifest_dir: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
    let mut start_dir: Option<PathBuf> = None;
    for pkg in &meta.packages {
        let Some(dir) = pkg.manifest_dir() else {
            continue;
        };
        let canon_dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        let dep_dirs: Vec<PathBuf> = pkg
            .path_deps
            .iter()
            .map(|dp| std::fs::canonicalize(dp).unwrap_or_else(|_| dp.clone()))
            .collect();
        if pkg.name == package {
            start_dir = Some(canon_dir.clone());
        }
        by_manifest_dir.insert(canon_dir, dep_dirs);
    }

    let Some(start) = start_dir else {
        return Vec::new();
    };
    let mut visited = HashSet::new();
    let mut queue = VecDeque::new();
    visited.insert(start.clone());
    queue.push_back(start);

    let mut roots = Vec::new();
    while let Some(dir) = queue.pop_front() {
        if let Some(deps) = by_manifest_dir.get(&dir) {
            let src = dir.join("src");
            if src.is_dir() {
                roots.push(std::fs::canonicalize(&src).unwrap_or(src));
            }
            for dep_dir in deps {
                if visited.insert(dep_dir.clone()) {
                    queue.push_back(dep_dir.clone());
                }
            }
        }
    }
    roots
}

#[cfg(test)]
pub(crate) fn parse_workspace_dep_watch_roots(metadata_json: &[u8], package: &str) -> Vec<PathBuf> {
    let Ok(meta) = cargo_env::parse_cargo_metadata(metadata_json) else {
        return Vec::new();
    };
    workspace_dep_watch_roots_from_meta(&meta, package)
}
