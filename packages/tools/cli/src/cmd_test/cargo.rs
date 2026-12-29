//! Cargo manifest/package discovery, bounded-output timeout-enforced subprocess execution, and
//! libtest output parsing for `nv test`.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command as ProcessCommand, ExitStatus, Stdio};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use nativeview_test_driver::suite::{
    ENV_POLARITY, ENV_TIMEOUT_SECS, ENV_VIEWPORT, SuiteSummary, TestCaseOutcome, TestStatus,
    format_viewport, matches_filter,
};

use crate::cargo_env::{
    find_package, load_cargo_metadata_in, preserve_relative_cargo_target_dir_from,
    resolve_manifest_path_from_app_path,
};
use crate::dev::verify::cargo::kill_process_tree;

use super::{Args, ResolvedTestConfig};

const POLL_INTERVAL: Duration = Duration::from_millis(20);
const MAX_CAPTURED_OUTPUT_BYTES: usize = 8 * 1024 * 1024;

struct ChildKillGuard {
    child: Option<Child>,
}

impl ChildKillGuard {
    fn new(child: Child) -> Self {
        Self { child: Some(child) }
    }

    fn as_mut(&mut self) -> Option<&mut Child> {
        self.child.as_mut()
    }

    fn disarm(&mut self) {
        self.child = None;
    }
}

impl Drop for ChildKillGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            kill_process_tree(&mut child);
        }
    }
}

struct CommandOutcome {
    status: Option<ExitStatus>,
    timed_out: bool,
    stdout: String,
    stderr: String,
    elapsed_ms: u64,
}

struct CargoTestTarget {
    manifest_path: PathBuf,
    working_dir: PathBuf,
    package: Option<String>,
    locked: bool,
}

fn discover_cargo_target(args: &Args) -> Result<CargoTestTarget, String> {
    let cwd = std::env::current_dir()
        .map_err(|e| format!("failed to read current working directory: {e}"))?;

    let explicit_manifest = match args.path.as_deref() {
        Some(raw) => Some(resolve_manifest_path_from_app_path(raw, &cwd)?),
        None => {
            let local = cwd.join("Cargo.toml");
            local.is_file().then_some(local)
        }
    };

    let meta = load_cargo_metadata_in(explicit_manifest.as_deref(), &cwd)?;
    let locked = meta.workspace_root.join("Cargo.lock").is_file();

    let package = if let Some(req_pkg) = args.package.as_deref() {
        let Some(pkg) = find_package(&meta, req_pkg) else {
            let members: Vec<&str> = meta
                .packages
                .iter()
                .filter(|p| {
                    meta.workspace_members.is_empty()
                        || meta.workspace_members.iter().any(|m| m == &p.id)
                })
                .map(|p| p.name.as_str())
                .collect();
            return Err(if members.is_empty() {
                format!("package '{req_pkg}' not found in Cargo metadata")
            } else {
                format!(
                    "package '{req_pkg}' not found in Cargo metadata (workspace packages: {})",
                    members.join(", ")
                )
            });
        };
        Some(pkg.name.clone())
    } else if let Some(mp) = explicit_manifest.as_deref() {
        let canon = std::fs::canonicalize(mp).ok();
        meta.packages
            .iter()
            .find(|p| {
                p.manifest_path == mp
                    || canon
                        .as_ref()
                        .is_some_and(|c| std::fs::canonicalize(&p.manifest_path).ok().as_ref() == Some(c))
            })
            .map(|p| p.name.clone())
    } else {
        None
    };

    let manifest_path = explicit_manifest.unwrap_or_else(|| meta.workspace_root.join("Cargo.toml"));
    let working_dir = manifest_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| meta.workspace_root.clone());

    Ok(CargoTestTarget {
        manifest_path,
        working_dir,
        package,
        locked,
    })
}

fn validate_filter_pattern(filter: Option<&str>) -> Result<Option<&str>, String> {
    let cleaned = filter.map(str::trim).filter(|s| !s.is_empty());
    if let Some(pat) = cleaned
        && pat.starts_with('-')
    {
        return Err(format!(
            "invalid --filter '{pat}': filter pattern must not start with '-'"
        ));
    }
    Ok(cleaned)
}

fn build_runner_command(
    args: &Args,
    resolved: &ResolvedTestConfig,
    filter: Option<&str>,
    list_only: bool,
) -> Result<ProcessCommand, String> {
    let filter = validate_filter_pattern(filter)?;
    let mut cmd = if let Some(exe) = args.runner.as_deref() {
        let resolved_exe = if exe.components().count() == 1 {
            exe.to_path_buf()
        } else {
            exe.canonicalize()
                .map_err(|e| format!("invalid --runner '{}': {e}", exe.display()))?
        };
        let mut c = ProcessCommand::new(resolved_exe);
        if let Some(dir) = args.path.as_deref() {
            if !dir.is_dir() {
                return Err(format!("test directory does not exist: '{}'", dir.display()));
            }
            c.current_dir(dir);
        }
        if let Some(pat) = filter {
            c.arg(pat);
        }
        if list_only {
            c.args(["--list", "--format", "terse"]);
        }
        c
    } else {
        let target = discover_cargo_target(args)?;
        let mut c = ProcessCommand::new("cargo");
        c.current_dir(&target.working_dir);
        preserve_relative_cargo_target_dir_from(&mut c, None);
        c.args(["test", "--manifest-path"]);
        c.arg(&target.manifest_path);
        if target.locked {
            c.arg("--locked");
        }
        c.arg("--no-fail-fast");
        if let Some(pkg) = &target.package {
            c.args(["-p", pkg]);
        }
        c.arg("--");
        if let Some(pat) = filter {
            c.arg(pat);
        }
        if list_only {
            c.args(["--list", "--format", "terse"]);
        }
        c
    };

    cmd.env(ENV_VIEWPORT, format_viewport(resolved.driver_config.viewport));
    cmd.env(ENV_POLARITY, resolved.driver_config.polarity.as_str());
    cmd.env(ENV_TIMEOUT_SECS, resolved.timeout.as_secs().to_string());
    Ok(cmd)
}

fn read_bounded_and_drain<R: Read>(mut reader: R, limit: usize) -> Vec<u8> {
    let mut captured = Vec::new();
    let mut chunk = [0u8; 8192];
    let mut truncated = false;
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                if captured.len() < limit {
                    let take = n.min(limit - captured.len());
                    captured.extend_from_slice(&chunk[..take]);
                    if take < n {
                        truncated = true;
                    }
                } else {
                    truncated = true;
                }
            }
            Err(_) => break,
        }
    }
    if truncated {
        captured.extend_from_slice(b"\n... (output truncated after 8 MiB limit)\n");
    }
    captured
}

fn join_reader(handle: Option<JoinHandle<Vec<u8>>>) -> Vec<u8> {
    handle.and_then(|h| h.join().ok()).unwrap_or_default()
}

fn run_with_timeout(mut cmd: ProcessCommand, timeout: Duration) -> Result<CommandOutcome, String> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }

    let start = Instant::now();
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to launch test runner: {e}"))?;

    let stdout_handle = child.stdout.take().map(|pipe| {
        std::thread::spawn(move || read_bounded_and_drain(pipe, MAX_CAPTURED_OUTPUT_BYTES))
    });
    let stderr_handle = child.stderr.take().map(|pipe| {
        std::thread::spawn(move || read_bounded_and_drain(pipe, MAX_CAPTURED_OUTPUT_BYTES))
    });

    let mut guard = ChildKillGuard::new(child);
    let mut status = None;
    let mut timed_out = false;
    let mut wait_err = None;

    while let Some(child_ref) = guard.as_mut() {
        match child_ref.try_wait() {
            Ok(Some(st)) => {
                status = Some(st);
                guard.disarm();
                break;
            }
            Ok(None) => {
                if start.elapsed() >= timeout {
                    timed_out = true;
                    drop(guard);
                    break;
                }
                std::thread::sleep(POLL_INTERVAL);
            }
            Err(err) => {
                drop(guard);
                wait_err = Some(err);
                break;
            }
        }
    }

    let stdout_bytes = join_reader(stdout_handle);
    let stderr_bytes = join_reader(stderr_handle);
    if let Some(err) = wait_err {
        return Err(format!("failed waiting on test runner: {err}"));
    }

    Ok(CommandOutcome {
        status,
        timed_out,
        stdout: String::from_utf8_lossy(&stdout_bytes).into_owned(),
        stderr: String::from_utf8_lossy(&stderr_bytes).into_owned(),
        elapsed_ms: u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
    })
}

pub(crate) fn list_cargo_or_runner_tests(
    args: &Args,
    resolved: &ResolvedTestConfig,
    filter: Option<&str>,
) -> Result<Vec<String>, String> {
    let cmd = build_runner_command(args, resolved, filter, true)?;
    let out = run_with_timeout(cmd, resolved.timeout)?;
    if out.timed_out {
        return Err(format!(
            "listing tests timed out after {}s",
            resolved.timeout.as_secs()
        ));
    }
    if !out.status.is_some_and(|s| s.success()) {
        let detail = out.stderr.trim();
        return Err(if detail.is_empty() {
            "test runner failed while listing tests".to_owned()
        } else {
            format!("test runner failed while listing tests: {detail}")
        });
    }
    Ok(parse_libtest_list(&out.stdout, filter))
}

fn stderr_has_compile_error(stderr: &str) -> bool {
    stderr.lines().any(|line| {
        let trimmed = line.trim_start();
        trimmed.starts_with("error[E")
            || trimmed.starts_with("error: could not compile ")
            || trimmed.starts_with("error: aborting due to ")
            || trimmed.starts_with("error: failed to compile ")
    })
}

pub(crate) fn run_cargo_or_runner_tests(
    args: &Args,
    resolved: &ResolvedTestConfig,
    filter: Option<&str>,
) -> Result<SuiteSummary, String> {
    let cmd = build_runner_command(args, resolved, filter, false)?;
    let out = run_with_timeout(cmd, resolved.timeout)?;

    let mut outcomes = parse_libtest_results(&out.stdout);
    if out.timed_out {
        outcomes.push(TestCaseOutcome {
            name: "<timeout>".to_owned(),
            status: TestStatus::Failed,
            duration_ms: out.elapsed_ms,
            message: Some(format!(
                "test run timed out after {}s",
                resolved.timeout.as_secs()
            )),
        });
        return Ok(SuiteSummary::from_outcomes(
            "cargo",
            resolved.driver_config.viewport,
            resolved.driver_config.polarity,
            out.elapsed_ms,
            outcomes,
        ));
    }

    let ok = out.status.is_some_and(|s| s.success());
    let has_failed_case = outcomes.iter().any(|o| o.status == TestStatus::Failed);
    if !ok {
        let detail = out.stderr.trim();
        if !has_failed_case {
            let fallback = out.stdout.trim();
            let msg = if !detail.is_empty() {
                detail
            } else if !fallback.is_empty() {
                fallback
            } else {
                "test runner exited unsuccessfully with no parsed test results"
            };
            return Err(format!("test runner failed: {msg}"));
        }
        // Under `--no-fail-fast`, a later test target may fail to compile even after an earlier
        // target recorded failing tests; preserve the compiler diagnostic explicitly.
        if stderr_has_compile_error(detail) {
            outcomes.push(TestCaseOutcome {
                name: "<compile_error>".to_owned(),
                status: TestStatus::Failed,
                duration_ms: 0,
                message: Some(detail.to_owned()),
            });
        }
    }

    Ok(SuiteSummary::from_outcomes(
        "cargo",
        resolved.driver_config.viewport,
        resolved.driver_config.polarity,
        out.elapsed_ms,
        outcomes,
    ))
}

/// Parses `libtest --list --format terse` output (`<name>: test`).
pub(crate) fn parse_libtest_list(stdout: &str, filter: Option<&str>) -> Vec<String> {
    let mut names = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if let Some(name) = trimmed.strip_suffix(": test") {
            let name = name.trim();
            if !name.is_empty() && matches_filter(name, filter) {
                names.push(name.to_owned());
            }
        }
    }
    names
}

/// Parses Rust `libtest` execution output (including failure `---- <name> stdout/stderr ----`
/// blocks).
pub(crate) fn parse_libtest_results(stdout: &str) -> Vec<TestCaseOutcome> {
    let mut outcomes: Vec<TestCaseOutcome> = Vec::new();
    let mut failure_logs: HashMap<String, String> = HashMap::new();
    let mut active_failure: Option<String> = None;

    for raw_line in stdout.lines() {
        let line = raw_line.trim_end_matches('\r');
        if let Some(rest) = line.strip_prefix("---- ")
            && let Some(name) = rest
                .strip_suffix(" stdout ----")
                .or_else(|| rest.strip_suffix(" stderr ----"))
        {
            active_failure = Some(name.trim().to_owned());
            continue;
        }
        if line == "failures:" || line.starts_with("test result: ") {
            active_failure = None;
            continue;
        }
        if let Some(target) = active_failure.as_ref() {
            let entry = failure_logs.entry(target.clone()).or_default();
            if !entry.is_empty() {
                entry.push('\n');
            }
            entry.push_str(line);
            continue;
        }

        if let Some(rest) = line.strip_prefix("test ")
            && let Some((name_part, status_part)) = rest.rsplit_once(" ... ")
        {
            let name = name_part.trim();
            if name.is_empty() {
                continue;
            }
            let status_token = status_part.trim();
            let (status, message) = if status_token == "ok" {
                (TestStatus::Passed, None)
            } else if status_token == "FAILED" {
                (TestStatus::Failed, None)
            } else if let Some(reason) = status_token.strip_prefix("ignored") {
                let note = reason.trim_start_matches(',').trim();
                let msg = (!note.is_empty()).then(|| note.to_owned());
                (TestStatus::Skipped, msg)
            } else {
                continue;
            };
            outcomes.push(TestCaseOutcome {
                name: name.to_owned(),
                status,
                duration_ms: 0,
                message,
            });
        }
    }

    for outcome in &mut outcomes {
        if outcome.status == TestStatus::Failed
            && let Some(log) = failure_logs.get(&outcome.name)
        {
            let trimmed = log.trim();
            if !trimmed.is_empty() {
                outcome.message = Some(trimmed.to_owned());
            }
        }
    }
    outcomes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_libtest_list_and_run_results_including_result_named_tests() {
        let list_out = "\
api::result::parses_ok: test
result::fails: test
ui::modal_dismiss: test
benches::frame_time: benchmark
3 tests, 1 benchmark
";
        assert_eq!(
            parse_libtest_list(list_out, None),
            vec!["api::result::parses_ok", "result::fails", "ui::modal_dismiss"]
        );
        assert_eq!(
            parse_libtest_list(list_out, Some("result::")),
            vec!["api::result::parses_ok", "result::fails"]
        );

        let run_out = "\
running 4 tests
test api::result::parses_ok ... ok
test ui::pending_case ... ignored, needs GPU
test result::fails ... FAILED
test ui::contrast_check ... FAILED

failures:

---- result::fails stdout ----
assertion failed: result mismatch

---- ui::contrast_check stdout ----
thread 'ui::contrast_check' panicked at src/lib.rs:42:5:
LOW_CONTRAST on node #3

failures:
    result::fails
    ui::contrast_check

test result: FAILED. 1 passed; 2 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.01s
";
        let outcomes = parse_libtest_results(run_out);
        assert_eq!(outcomes.len(), 4);
        assert_eq!(outcomes[0].name, "api::result::parses_ok");
        assert_eq!(outcomes[0].status, TestStatus::Passed);
        assert_eq!(outcomes[1].status, TestStatus::Skipped);
        assert_eq!(outcomes[1].message.as_deref(), Some("needs GPU"));
        assert_eq!(outcomes[2].name, "result::fails");
        assert_eq!(outcomes[2].status, TestStatus::Failed);
        assert!(
            outcomes[2]
                .message
                .as_deref()
                .unwrap_or("")
                .contains("result mismatch")
        );
        assert_eq!(outcomes[3].status, TestStatus::Failed);
        assert!(
            outcomes[3]
                .message
                .as_deref()
                .unwrap_or("")
                .contains("LOW_CONTRAST")
        );
    }

    #[test]
    fn bounded_reader_truncates_oversized_output_and_detects_compile_errors() {
        let data = vec![b'x'; 256];
        let captured = read_bounded_and_drain(std::io::Cursor::new(data), 32);
        let text = String::from_utf8_lossy(&captured);
        assert!(text.starts_with(&"x".repeat(32)));
        assert!(text.contains("truncated"));

        assert!(stderr_has_compile_error("error[E0425]: cannot find value `x`"));
        assert!(stderr_has_compile_error("error: could not compile `demo` (test \"ui\")"));
        assert!(!stderr_has_compile_error("warning: unused variable"));
    }
}
