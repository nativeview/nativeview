//! Verify-only `cargo check` target planning (native `cdylib` + `wasm32-unknown-unknown` web
//! targets) and interruptible child-process execution for [`super::BgVerifier`].

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use crate::build::options::AppFeatureSelection;
use crate::build::pipeline::{WASM_TARGET, app_cdylib_spec, app_wasm_spec};
use crate::cargo_env::{self, AppContext, BuildProfile, NvSdkRoot};
use crate::dev::diag::{parse_compiler_diagnostics_from_json, summarize_stderr_error};
use crate::dev::web::DevWebTopology;

const CANCEL_POLL_INTERVAL: Duration = Duration::from_millis(20);

/// Cooperative cancellation handle handed to each [`super::VerifyFn`] invocation.
#[derive(Debug, Clone)]
pub(crate) struct VerifyCancelToken {
    shared_epoch: Arc<AtomicU64>,
    shutdown: Arc<AtomicBool>,
    epoch: u64,
}

impl VerifyCancelToken {
    pub(crate) fn new(shared_epoch: Arc<AtomicU64>, shutdown: Arc<AtomicBool>, epoch: u64) -> Self {
        Self {
            shared_epoch,
            shutdown,
            epoch,
        }
    }

    /// Returns `true` once a newer edit, cancel, Tier-2 build, or verifier drop has superseded
    /// this verification run.
    pub(crate) fn is_cancelled(&self) -> bool {
        self.shutdown.load(Ordering::Acquire)
            || self.shared_epoch.load(Ordering::Acquire) != self.epoch
    }
}

/// Result of running an interruptible verify-only command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum VerifyRunResult {
    /// Terminated early because [`VerifyCancelToken::is_cancelled`] became `true`.
    Cancelled,
    /// Ran to completion with `Ok(())` or a concise compiler diagnostic `Err(msg)`.
    Finished(Result<(), String>),
}

/// Pure, testable description of one verify-only `cargo check` invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VerifyCommandSpec {
    pub(crate) label: String,
    pub(crate) working_dir: PathBuf,
    pub(crate) target_dir: Option<PathBuf>,
    pub(crate) env: BTreeMap<String, String>,
    pub(crate) args: Vec<String>,
}

/// Builds the verify-only `cargo check` command specs matching the active `nv dev` session:
/// always verifies the native app target, and also verifies `wasm32-unknown-unknown` whenever
/// `web_topology` is enabled (`WorkspaceWebShell` or `StandaloneApp`).
pub(crate) fn build_verify_specs(
    app: &AppContext,
    sdk_root: Option<&NvSdkRoot>,
    web_topology: &DevWebTopology,
) -> Vec<VerifyCommandSpec> {
    let mut specs = Vec::with_capacity(2);

    // 1. Native app target (matches `DevBuildRunner`'s `app_cdylib_spec`).
    let native = app_cdylib_spec(
        app,
        BuildProfile::Debug,
        AppFeatureSelection {
            features: &app.dev_features,
            ..AppFeatureSelection::default()
        },
        std::env::consts::DLL_SUFFIX,
    );
    let mut native_args = native.cargo_args_with_extra_packages(&app.dev_feature_packages);
    if let Some(first) = native_args.first_mut() {
        *first = "check".to_owned();
    }
    native_args.push("--message-format=json-render-diagnostics".to_owned());
    specs.push(VerifyCommandSpec {
        label: format!("native ({})", app.package_name),
        working_dir: native.working_dir,
        target_dir: native.target_dir,
        env: native.env,
        args: native_args,
    });

    // 2. Active Web WASM target (`wasm32-unknown-unknown`).
    match web_topology {
        DevWebTopology::Disabled => {}
        DevWebTopology::StandaloneApp { .. } => {
            let wasm_features: &[String] = if app.dev_feature_packages.is_empty() {
                &app.dev_features
            } else {
                &[]
            };
            let wasm = app_wasm_spec(app, BuildProfile::Debug, wasm_features);
            let mut wasm_args = wasm.cargo_args();
            if let Some(first) = wasm_args.first_mut() {
                *first = "check".to_owned();
            }
            wasm_args.push("--message-format=json-render-diagnostics".to_owned());
            specs.push(VerifyCommandSpec {
                label: format!("{WASM_TARGET} ({})", app.package_name),
                working_dir: wasm.working_dir,
                target_dir: wasm.target_dir,
                env: wasm.env,
                args: wasm_args,
            });
        }
        DevWebTopology::WorkspaceWebShell {
            web_shell_dir,
            extra_features,
            ..
        } => {
            let repo_root = sdk_root
                .map(|s| s.path().to_path_buf())
                .or_else(|| {
                    web_shell_dir
                        .parent()
                        .and_then(Path::parent)
                        .map(Path::to_path_buf)
                })
                .unwrap_or_else(|| app.workspace_root.clone());
            let mut args = vec!["check".to_owned()];
            if repo_root.join("Cargo.lock").is_file() {
                args.push("--locked".to_owned());
            }
            args.extend([
                "-p".to_owned(),
                "nativeview-web-shell".to_owned(),
                "--lib".to_owned(),
                "--target".to_owned(),
                WASM_TARGET.to_owned(),
            ]);
            if !extra_features.is_empty() {
                args.push("--features".to_owned());
                args.push(extra_features.join(","));
            }
            args.push("--message-format=json-render-diagnostics".to_owned());
            specs.push(VerifyCommandSpec {
                label: format!("{WASM_TARGET} (nativeview-web-shell)"),
                working_dir: repo_root,
                target_dir: Some(app.target_directory.clone()),
                env: BTreeMap::new(),
                args,
            });
        }
    }

    specs
}

/// Runs verify-only `cargo check` across every active session target, aborting immediately if
/// `cancel` fires so superseded checks never stall Cargo's `target/` lock or hang shutdown.
pub(crate) fn check_targets_verify_only(
    app: &AppContext,
    sdk_root: Option<&NvSdkRoot>,
    web_topology: &DevWebTopology,
    cancel: &VerifyCancelToken,
) -> VerifyRunResult {
    let specs = build_verify_specs(app, sdk_root, web_topology);
    for spec in &specs {
        if cancel.is_cancelled() {
            return VerifyRunResult::Cancelled;
        }
        let mut cmd = ProcessCommand::new("cargo");
        if spec.working_dir.is_dir() {
            cmd.current_dir(&spec.working_dir);
        }
        if let Some(td) = &spec.target_dir {
            cmd.env("CARGO_TARGET_DIR", td);
        }
        cargo_env::apply_default_public_cache_env(&mut cmd, &spec.working_dir);
        cmd.envs(&spec.env);
        cmd.args(&spec.args);
        let desc = format!("cargo {}", spec.args.join(" "));
        match run_interruptible_command(&mut cmd, &desc, cancel) {
            VerifyRunResult::Cancelled => return VerifyRunResult::Cancelled,
            VerifyRunResult::Finished(Ok(())) => {}
            VerifyRunResult::Finished(Err(diag)) => {
                let msg = if specs.len() > 1 && spec.label.starts_with(WASM_TARGET) {
                    format!("[{WASM_TARGET}] {diag}")
                } else {
                    diag
                };
                return VerifyRunResult::Finished(Err(msg));
            }
        }
    }
    VerifyRunResult::Finished(Ok(()))
}

/// Spawns `cmd` with piped stdout/stderr drained on short reader threads and polls
/// `child.try_wait()` against `cancel`. On cancellation, immediately kills and reaps the child
/// so zero zombies or Cargo lock stalls remain.
pub(crate) fn run_interruptible_command(
    cmd: &mut ProcessCommand,
    desc: &str,
    cancel: &VerifyCancelToken,
) -> VerifyRunResult {
    if cancel.is_cancelled() {
        return VerifyRunResult::Cancelled;
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return VerifyRunResult::Finished(Err(format!("failed to invoke `{desc}`: {e}")));
        }
    };

    let stdout_handle = child.stdout.take().map(|mut pipe| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = pipe.read_to_end(&mut buf);
            buf
        })
    });
    let stderr_handle = child.stderr.take().map(|mut pipe| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = pipe.read_to_end(&mut buf);
            buf
        })
    });

    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if cancel.is_cancelled() {
                    kill_process_tree(&mut child);
                    if let Some(h) = stdout_handle {
                        let _ = h.join();
                    }
                    if let Some(h) = stderr_handle {
                        let _ = h.join();
                    }
                    return VerifyRunResult::Cancelled;
                }
                std::thread::sleep(CANCEL_POLL_INTERVAL);
            }
            Err(e) => {
                kill_process_tree(&mut child);
                if let Some(h) = stdout_handle {
                    let _ = h.join();
                }
                if let Some(h) = stderr_handle {
                    let _ = h.join();
                }
                return VerifyRunResult::Finished(Err(format!("failed waiting for `{desc}`: {e}")));
            }
        }
    };

    let stdout = stdout_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let stderr = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();

    if cancel.is_cancelled() {
        return VerifyRunResult::Cancelled;
    }
    if status.success() {
        return VerifyRunResult::Finished(Ok(()));
    }

    let diags = parse_compiler_diagnostics_from_json(&stdout);
    if let Some(first) = diags.first() {
        let msg = if first.file.is_empty() {
            first.message.clone()
        } else {
            format!(
                "{}:{}:{}: {}",
                first.file, first.line, first.column, first.message
            )
        };
        return VerifyRunResult::Finished(Err(msg));
    }
    let stderr_str = String::from_utf8_lossy(&stderr);
    let summary = summarize_stderr_error(&stderr_str);
    if summary.is_empty() {
        VerifyRunResult::Finished(Err(format!("`{desc}` failed with {status}")))
    } else {
        VerifyRunResult::Finished(Err(summary))
    }
}

/// Terminates the entire subprocess tree (`cargo` plus any `rustc` / proc-macro grandchildren)
/// so pipe write ends close immediately and reader threads + `BgVerifier::drop` never hang.
pub(crate) fn kill_process_tree(child: &mut std::process::Child) {
    let pid = child.id();
    #[cfg(unix)]
    {
        let _ = ProcessCommand::new("kill")
            .args(["-KILL", "--", &format!("-{pid}")])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(windows)]
    {
        let _ = ProcessCommand::new("taskkill")
            .args(["/F", "/T", "/PID", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}
