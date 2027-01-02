//! Structured Cargo compiler diagnostics (`--message-format=json-render-diagnostics`) for `nv dev`.

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Command as ProcessCommand, Stdio};
use std::sync::Arc;

use nativeview_cargo::artifact::{ArtifactOwner, parse_cdylib_artifact};

use crate::build::options::AppFeatureSelection;
use crate::build::pipeline::app_cdylib_spec;
use crate::cargo_env::{self, AppContext, BuildProfile};
use crate::dev::session::CompilerDiagnostic;
use crate::dev::tty::DevLogSink;

const MAX_STDERR_TAIL_BYTES: usize = 16 * 1024;

/// Output of a Cargo JSON build capturing both stdout JSON lines and a bounded stderr tail
/// while streaming human-readable stderr live.
pub(crate) struct CargoJsonOutput {
    pub success: bool,
    pub status_desc: String,
    pub stdout: Vec<u8>,
    pub stderr_tail: String,
}

/// Runs `cmd` with `--message-format=json-render-diagnostics`, streaming stderr through `dev_log`
/// while also capturing a bounded tail for linker/manifest fallback errors.
pub(crate) fn run_cargo_json_command_detailed(
    cmd: &mut ProcessCommand,
    description: &str,
    dev_log: &Arc<DevLogSink>,
) -> Result<CargoJsonOutput, String> {
    cmd.arg("--message-format=json-render-diagnostics")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to invoke `{description}`: {e}"))?;

    let stderr_pipe = child.stderr.take();
    let stderr_log = Arc::clone(dev_log);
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
                        stderr_log.error(trimmed);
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
        let spans = msg_obj.get("spans").and_then(serde_json::Value::as_array);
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

/// Builds an NV app's `cdylib` using its resolved [`AppContext`] (`manifest_path`,
/// `has_lockfile`, `target_directory`, `package_name`, `package_id`, `lib_name`), returning either
/// its authoritative path or `(summary_message, structured_diagnostics)` (falling back to stderr
/// tail for linker/manifest errors).
pub(crate) fn build_package_cdylib_detailed(
    app: &AppContext,
    dev_log: &Arc<DevLogSink>,
) -> Result<PathBuf, (String, Vec<CompilerDiagnostic>)> {
    let spec = app_cdylib_spec(
        app,
        BuildProfile::Debug,
        AppFeatureSelection {
            features: &app.dev_features,
            ..AppFeatureSelection::default()
        },
        std::env::consts::DLL_SUFFIX,
    );
    let mut cmd = ProcessCommand::new("cargo");
    if spec.working_dir.is_dir() {
        cmd.current_dir(&spec.working_dir);
    }
    if let Some(td) = &spec.target_dir {
        cmd.env("CARGO_TARGET_DIR", td);
    }
    cargo_env::apply_default_public_cache_env(&mut cmd, &spec.working_dir);
    cmd.envs(&spec.env);
    let args = spec.cargo_args_with_extra_packages(&app.dev_feature_packages);
    cmd.args(&args);
    let env_id = spec.env.iter().map(|(name, value)| format!("{name}={value}"));
    let identity: Vec<String> = args.iter().cloned().chain(env_id).collect();
    cargo_env::give_own_output_dir(&mut cmd, &spec.working_dir, spec.target_dir.as_deref(), &identity);
    let desc = format!("cargo {}", args.join(" "));
    let out =
        run_cargo_json_command_detailed(&mut cmd, &desc, dev_log).map_err(|e| (e, Vec::new()))?;
    if !out.success {
        let mut diags = parse_compiler_diagnostics_from_json(&out.stdout);
        let msg = if let Some(first) = diags.first() {
            if first.file.is_empty() {
                first.message.clone()
            } else {
                format!(
                    "{}:{}:{}: {}",
                    first.file, first.line, first.column, first.message
                )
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

    let owner = if app.package_id.is_empty() {
        ArtifactOwner::Name(&app.lib_name)
    } else {
        ArtifactOwner::PackageId(&app.package_id)
    };
    let dylib_path = parse_cdylib_artifact(&out.stdout, owner, std::env::consts::DLL_SUFFIX)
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
