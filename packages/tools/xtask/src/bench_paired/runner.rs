//! Child process runner coordinating timeouts, reserved `NV_BENCH_*` environment injection,
//! deadlock-free stdout/stderr capture, and platform-specific resource/perf collectors.

use std::fs;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
#[cfg(not(unix))]
use std::time::Instant;

use super::metrics::{TrialSample, compute_frame_jank, extract_frame_times_ns};
use super::perf::{PerfCounterStatus, PerfReading};
use super::schedule::{CommandSpec, ScheduledTrial};

static NEXT_METRICS_FILE_ID: AtomicU64 = AtomicU64::new(1);

/// Execution settings shared across all trials in a paired benchmark run.
#[derive(Debug, Clone)]
pub struct RunnerConfig {
    pub cwd: Option<PathBuf>,
    pub env: Vec<(String, String)>,
    pub enable_perf: bool,
    pub timeout: Option<Duration>,
    pub jank_60hz_ms: f64,
    pub jank_120hz_ms: f64,
    pub treat_trial_as_frame: bool,
}

/// Output captured from one child execution.
pub(super) struct ExecOutcome {
    pub wall_time_ns: u64,
    pub cpu_time_ns: Option<u64>,
    pub peak_rss_bytes: Option<u64>,
    pub perf: PerfReading,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub exit_code: Option<i32>,
    pub term_signal: Option<i32>,
    pub timed_out: bool,
}

/// Executes one scheduled trial and collects all available hardware & portable metrics.
pub fn execute_scheduled_trial(
    trial: ScheduledTrial,
    spec: &CommandSpec,
    cfg: &RunnerConfig,
) -> Result<(TrialSample, PerfCounterStatus), String> {
    let metrics_file = make_temp_metrics_path(trial.run_index);
    let _cleanup = TempFileGuard(metrics_file.clone());

    let mut cmd = Command::new(&spec.program);
    cmd.args(&spec.args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    if let Some(cwd) = &cfg.cwd {
        cmd.current_dir(cwd);
    }
    // Apply user-supplied env first, then runner-owned `NV_BENCH_*` variables last so user flags
    // can never shadow the trial protocol metadata.
    for (k, v) in &cfg.env {
        cmd.env(k, v);
    }
    cmd.env("NV_BENCH_METRICS_OUT", &metrics_file)
        .env("NV_BENCH_VARIANT", trial.variant.as_str())
        .env("NV_BENCH_BLOCK", trial.block_index.to_string())
        .env("NV_BENCH_SLOT", trial.slot_in_block.to_string())
        .env("NV_BENCH_WARMUP", if trial.is_warmup { "1" } else { "0" });

    let outcome = execute_command(cmd, cfg.enable_perf, cfg.timeout)?;

    if outcome.timed_out {
        let limit_secs = cfg.timeout.map_or(0.0, |d| d.as_secs_f64());
        return Err(format!(
            "trial #{} (variant {}, block {}, slot {}) `{}` timed out after {limit_secs:.3}s and was killed (SIGKILL)",
            trial.run_index,
            trial.variant,
            trial.block_index,
            trial.slot_in_block,
            spec.display_command(),
        ));
    }

    if outcome.exit_code != Some(0) {
        let stderr_preview = String::from_utf8_lossy(&outcome.stderr);
        let stderr_trimmed = stderr_preview.trim();
        let status_desc = match (outcome.exit_code, outcome.term_signal) {
            (Some(code), _) => format!("exit code {code}"),
            (None, Some(sig)) => format!("signal {sig}"),
            (None, None) => "unknown failure".to_owned(),
        };
        let suffix = if stderr_trimmed.is_empty() {
            String::new()
        } else {
            let truncated: String = stderr_trimmed.chars().take(400).collect();
            format!(": {truncated}")
        };
        return Err(format!(
            "trial #{} (variant {}, block {}, slot {}) `{}` failed with {status_desc}{suffix}",
            trial.run_index,
            trial.variant,
            trial.block_index,
            trial.slot_in_block,
            spec.display_command(),
        ));
    }

    let metrics_file_text = fs::read_to_string(&metrics_file).ok();
    let stdout_text = String::from_utf8_lossy(&outcome.stdout);
    let frame_jank = extract_frame_times_ns(
        metrics_file_text.as_deref(),
        &stdout_text,
        outcome.wall_time_ns,
        cfg.treat_trial_as_frame,
    )
    .and_then(|frames| compute_frame_jank(&frames, cfg.jank_60hz_ms, cfg.jank_120hz_ms));

    let perf_status = outcome.perf.status.clone();
    let sample = TrialSample {
        run_index: trial.run_index,
        block_index: trial.block_index,
        slot_in_block: trial.slot_in_block,
        is_warmup: trial.is_warmup,
        orientation: trial.orientation,
        variant: trial.variant,
        wall_time_ns: outcome.wall_time_ns,
        cpu_time_ns: outcome.cpu_time_ns,
        peak_rss_bytes: outcome.peak_rss_bytes,
        hw_instructions: outcome.perf.instructions,
        hw_cycles: outcome.perf.cycles,
        ipc: outcome.perf.ipc,
        frame_jank,
    };

    Ok((sample, perf_status))
}

fn make_temp_metrics_path(run_index: usize) -> PathBuf {
    let seq = NEXT_METRICS_FILE_ID.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "nv-bench-paired-{}-{run_index}-{seq}.json",
        std::process::id()
    ))
}

struct TempFileGuard(PathBuf);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Drains a spawned child's piped stdout and stderr concurrently so large output never deadlocks.
pub(super) fn drain_stdio(
    stdout: Option<std::process::ChildStdout>,
    stderr: Option<std::process::ChildStderr>,
) -> (Vec<u8>, Vec<u8>) {
    std::thread::scope(|scope| {
        let out_handle = scope.spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut reader) = stdout {
                let _ = reader.read_to_end(&mut buf);
            }
            buf
        });
        let err_handle = scope.spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut reader) = stderr {
                let _ = reader.read_to_end(&mut buf);
            }
            buf
        });
        let out_bytes = out_handle.join().unwrap_or_default();
        let err_bytes = err_handle.join().unwrap_or_default();
        (out_bytes, err_bytes)
    })
}

#[cfg(not(unix))]
fn execute_command(
    mut cmd: Command,
    enable_perf: bool,
    timeout: Option<Duration>,
) -> Result<ExecOutcome, String> {
    let t0 = Instant::now();
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to spawn benchmark command: {e}"))?;
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let mut timed_out = false;

    let (exit_code, stdout, stderr) = std::thread::scope(|scope| {
        let stdio_handle = scope.spawn(move || drain_stdio(stdout_pipe, stderr_pipe));
        let exit_code = match timeout {
            None => child.wait().ok().and_then(|s| s.code()),
            Some(limit) => loop {
                match child.try_wait() {
                    Ok(Some(status)) => break status.code(),
                    Ok(None) => {
                        if t0.elapsed() >= limit {
                            timed_out = true;
                            let _ = child.kill();
                            let _ = child.wait();
                            break None;
                        }
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break None,
                }
            },
        };
        let (out_bytes, err_bytes) = stdio_handle.join().unwrap_or_default();
        (exit_code, out_bytes, err_bytes)
    });

    let wall_time_ns = u64::try_from(t0.elapsed().as_nanos()).unwrap_or(u64::MAX);
    let status = if enable_perf {
        PerfCounterStatus::UnsupportedPlatform {
            os: std::env::consts::OS.to_owned(),
        }
    } else {
        PerfCounterStatus::DisabledByUser
    };
    Ok(ExecOutcome {
        wall_time_ns,
        cpu_time_ns: None,
        peak_rss_bytes: None,
        perf: PerfReading::none(status),
        stdout,
        stderr,
        exit_code,
        term_signal: None,
        timed_out,
    })
}

#[cfg(unix)]
fn execute_command(
    cmd: Command,
    enable_perf: bool,
    timeout: Option<Duration>,
) -> Result<ExecOutcome, String> {
    super::unix_exec::execute_command_unix(cmd, enable_perf, timeout)
}
