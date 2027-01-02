//! Alternating A/B/B/A Hardware-Counter Paired Release Benchmark Runner (`cargo xtask bench-paired`).
//!
//! Executes counterbalanced 4-slot blocks (`A, B, B, A`, with optional seeded `ABBA`/`BAAB`
//! block orientation randomization and warmup blocks) to cancel thermal drift and background noise,
//! collects Linux/Android `perf_event_open` hardware retired-instruction & CPU-cycle counters plus
//! portable wall-clock, RSS, and frame-deadline jank metrics, and computes Bonferroni-corrected
//! deterministic bootstrap confidence intervals over exact Hodges-Lehmann paired differences.

pub mod aggregate;
pub mod metrics;
pub mod perf;
pub mod report;
pub mod runner;
pub mod schedule;
pub mod stats;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod validate_tests;
#[cfg(unix)]
mod unix_exec;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use clap::Args;
use nativeview_bench_schema::MachineInfo;

pub use self::aggregate::{aggregate_measured_blocks, validate_metric_completeness};
use self::aggregate::analyze_blocks;
use self::metrics::{DEFAULT_JANK_60HZ_MS, DEFAULT_JANK_120HZ_MS};
use self::perf::{PerfCounterStatus, probe_perf_availability};
use self::report::{
    DryRunPlan, PAIRED_REPORT_SCHEMA_VERSION, PairedBenchConfigSummary, PairedBenchReport,
    now_utc_iso8601, render_console, render_dry_run_console, render_dry_run_markdown,
    render_markdown,
};
use self::runner::{RunnerConfig, execute_scheduled_trial};
use self::schedule::{CommandSpec, BenchSide, build_schedule};
use self::stats::{MAX_BLOCKS, Verdict, overall_verdict};

/// Default deterministic PRNG seed (`"NVPAIRED"` in ASCII).
pub const DEFAULT_SEED: u64 = 0x4e56_5041_4952_4544;
/// Default number of measured A/B/B/A blocks (10 blocks = 40 measured trials).
pub const DEFAULT_BLOCKS: usize = 10;
/// Default number of warmup A/B/B/A blocks excluded from statistics.
pub const DEFAULT_WARMUP_BLOCKS: usize = 1;
/// Default family-wise significance level (`α = 0.05`, i.e. 95% family-wise CI).
pub const DEFAULT_ALPHA: f64 = 0.05;
/// Default number of deterministic bootstrap resamples.
pub const DEFAULT_BOOTSTRAP_RESAMPLES: usize = 10_000;
/// Default minimum paired blocks required before declaring `IMPROVED` or `REGRESSED`.
pub const DEFAULT_MIN_BLOCKS: usize = 3;
/// Default per-trial wall-clock timeout in seconds (`0` disables timeout).
pub const DEFAULT_TIMEOUT_SECS: f64 = 120.0;
/// Maximum allowed per-trial wall-clock timeout (24 hours), preventing `Duration::from_secs_f64` overflow.
pub const MAX_TIMEOUT_SECS: f64 = 86_400.0;

/// CLI arguments for `cargo xtask bench-paired` (also available as `cargo xtask bench paired`).
#[derive(Args, Debug, Clone, PartialEq)]
pub struct BenchPairedArgs {
    /// Baseline (A) command line (split via POSIX shell words; executed directly without `/bin/sh`).
    #[arg(long = "a", alias = "baseline", value_name = "CMD")]
    pub cmd_a: String,
    /// Candidate (B) command line (split via POSIX shell words; executed directly without `/bin/sh`).
    #[arg(long = "b", alias = "candidate", value_name = "CMD")]
    pub cmd_b: String,
    /// Additional literal argument appended to baseline (A); repeatable.
    #[arg(long = "a-arg", value_name = "ARG", allow_hyphen_values = true)]
    pub args_a: Vec<String>,
    /// Additional literal argument appended to candidate (B); repeatable.
    #[arg(long = "b-arg", value_name = "ARG", allow_hyphen_values = true)]
    pub args_b: Vec<String>,
    /// Human-readable label for baseline (A).
    #[arg(long, default_value = "baseline")]
    pub label_a: String,
    /// Human-readable label for candidate (B).
    #[arg(long, default_value = "candidate")]
    pub label_b: String,
    /// Working directory for child benchmark executions.
    #[arg(long)]
    pub cwd: Option<PathBuf>,
    /// Extra environment variable (`KEY=VALUE`) passed to both A and B; repeatable.
    #[arg(long = "env", value_name = "KEY=VALUE")]
    pub env_vars: Vec<String>,
    /// Number of measured counterbalanced 4-slot blocks (`A/B/B/A` or `B/A/A/B`, `1..=256`).
    #[arg(long, default_value_t = DEFAULT_BLOCKS)]
    pub blocks: usize,
    /// Number of warmup 4-slot blocks executed before measured trials and excluded from statistics.
    #[arg(long, default_value_t = DEFAULT_WARMUP_BLOCKS)]
    pub warmup_blocks: usize,
    /// Randomize each block's orientation (`ABBA` vs `BAAB`) using `--seed`.
    #[arg(long, default_value_t = false)]
    pub randomize_blocks: bool,
    /// Deterministic PRNG seed controlling block orientation randomization and bootstrap resampling.
    #[arg(long, default_value_t = DEFAULT_SEED)]
    pub seed: u64,
    /// Family-wise significance level `alpha` in `(0, 1)` (Bonferroni divides by metric count `m`).
    #[arg(long, default_value_t = DEFAULT_ALPHA)]
    pub alpha: f64,
    /// Number of deterministic bootstrap resamples for confidence intervals.
    #[arg(long, default_value_t = DEFAULT_BOOTSTRAP_RESAMPLES)]
    pub bootstrap_resamples: usize,
    /// Minimum paired blocks required before declaring `IMPROVED` or `REGRESSED`.
    #[arg(long, default_value_t = DEFAULT_MIN_BLOCKS)]
    pub min_blocks: usize,
    /// Minimum practical effect size percentage required to flag `IMPROVED`/`REGRESSED`.
    #[arg(long, default_value_t = 0.0)]
    pub min_effect_pct: f64,
    /// Per-trial wall-clock timeout in seconds before killing the child process group (`0` = unlimited).
    #[arg(long, default_value_t = DEFAULT_TIMEOUT_SECS)]
    pub timeout_secs: f64,
    /// 60 Hz frame deadline in milliseconds for jank counting (`> threshold`).
    #[arg(long, default_value_t = DEFAULT_JANK_60HZ_MS)]
    pub jank_60hz_ms: f64,
    /// 120 Hz frame deadline in milliseconds for jank counting (`> threshold`).
    #[arg(long, default_value_t = DEFAULT_JANK_120HZ_MS)]
    pub jank_120hz_ms: f64,
    /// Treat each trial's wall-clock duration as a single frame when no frame-time array is emitted.
    #[arg(long, default_value_t = false)]
    pub treat_trial_as_frame: bool,
    /// Disable Linux/Android `perf_event_open` hardware counter collection.
    #[arg(long, default_value_t = false)]
    pub no_perf: bool,
    /// Emit machine-readable JSON report (pass a file path or `-` for stdout).
    #[arg(long, num_args = 0..=1, default_missing_value = "-")]
    pub json: Option<String>,
    /// Emit Markdown summary table (pass a file path or `-` for stdout).
    #[arg(long, num_args = 0..=1, default_missing_value = "-")]
    pub markdown: Option<String>,
    /// Validate arguments, build schedule, probe `perf_event_open`, and print the plan without running A/B.
    #[arg(long, default_value_t = false)]
    pub dry_run: bool,
    /// Exit 0 even when the overall Bonferroni-corrected verdict is `REGRESSED`.
    #[arg(long, default_value_t = false)]
    pub no_fail_on_regression: bool,
}

/// Outcome returned by [`run_paired_bench`].
#[derive(Debug, Clone, PartialEq)]
pub enum PairedBenchOutcome {
    DryRun(DryRunPlan),
    Completed(PairedBenchReport),
}

/// Executes the `bench-paired` CLI command and returns a process exit code (`0` = pass/dry-run,
/// `1` = regression detected when `--no-fail-on-regression` is not set).
pub fn cmd_bench_paired(args: BenchPairedArgs) -> Result<i32, String> {
    let outcome = run_paired_bench(&args)?;

    let mut printed_stdout = false;
    match &outcome {
        PairedBenchOutcome::DryRun(plan) => {
            if let Some(json_target) = args.json.as_deref() {
                let mut encoded = serde_json::to_string_pretty(plan)
                    .map_err(|e| format!("serialize dry-run plan JSON: {e}"))?;
                encoded.push('\n');
                printed_stdout |= write_output_target(json_target, &encoded)?;
            }
            if let Some(md_target) = args.markdown.as_deref() {
                let md = render_dry_run_markdown(plan);
                printed_stdout |= write_output_target(md_target, &md)?;
            }
            if !printed_stdout {
                print!("{}", render_dry_run_console(plan));
            }
            Ok(0)
        }
        PairedBenchOutcome::Completed(report) => {
            if let Some(json_target) = args.json.as_deref() {
                let mut encoded = serde_json::to_string_pretty(report)
                    .map_err(|e| format!("serialize paired benchmark report JSON: {e}"))?;
                encoded.push('\n');
                printed_stdout |= write_output_target(json_target, &encoded)?;
            }
            if let Some(md_target) = args.markdown.as_deref() {
                let md = render_markdown(report);
                printed_stdout |= write_output_target(md_target, &md)?;
            }
            if !printed_stdout {
                print!("{}", render_console(report));
            }
            if report.verdict == Verdict::Regressed && !args.no_fail_on_regression {
                Ok(1)
            } else {
                Ok(0)
            }
        }
    }
}

/// Runs validation, scheduling, execution (unless `dry_run`), and paired Bonferroni analysis.
pub fn run_paired_bench(args: &BenchPairedArgs) -> Result<PairedBenchOutcome, String> {
    validate_args(args)?;

    let spec_a = CommandSpec::parse(&args.cmd_a, &args.args_a)
        .map_err(|e| format!("invalid --a command: {e}"))?;
    let spec_b = CommandSpec::parse(&args.cmd_b, &args.args_b)
        .map_err(|e| format!("invalid --b command: {e}"))?;
    let parsed_env = parse_env_pairs(&args.env_vars)?;

    let schedule = build_schedule(
        args.warmup_blocks,
        args.blocks,
        args.randomize_blocks,
        args.seed,
    );
    let machine = MachineInfo::detect();

    if args.dry_run {
        let perf_status = if args.no_perf {
            PerfCounterStatus::DisabledByUser
        } else {
            probe_perf_availability()
        };
        let warmup_runs = args.warmup_blocks.saturating_mul(4);
        let measured_runs = args.blocks.saturating_mul(4);
        let config = PairedBenchConfigSummary {
            label_a: args.label_a.clone(),
            label_b: args.label_b.clone(),
            cmd_a: spec_a.display_command(),
            cmd_b: spec_b.display_command(),
            blocks: args.blocks,
            warmup_blocks: args.warmup_blocks,
            randomize_blocks: args.randomize_blocks,
            seed: args.seed,
            alpha: args.alpha,
            bonferroni_alpha: args.alpha,
            family_size: 1,
            bootstrap_resamples: args.bootstrap_resamples,
            min_blocks: args.min_blocks,
            min_effect_pct: args.min_effect_pct,
            timeout_secs: args.timeout_secs,
            jank_60hz_ms: args.jank_60hz_ms,
            jank_120hz_ms: args.jank_120hz_ms,
        };
        return Ok(PairedBenchOutcome::DryRun(DryRunPlan {
            schema_version: PAIRED_REPORT_SCHEMA_VERSION,
            dry_run: true,
            generated_at: now_utc_iso8601(),
            machine,
            config,
            perf_counters: perf_status,
            total_runs: schedule.len(),
            warmup_runs,
            measured_runs,
            schedule,
        }));
    }

    let timeout = if args.timeout_secs > 0.0 {
        Some(
            Duration::try_from_secs_f64(args.timeout_secs)
                .map_err(|e| format!("invalid --timeout-secs ({}): {e}", args.timeout_secs))?,
        )
    } else {
        None
    };
    let runner_cfg = RunnerConfig {
        cwd: args.cwd.clone(),
        env: parsed_env,
        enable_perf: !args.no_perf,
        timeout,
        jank_60hz_ms: args.jank_60hz_ms,
        jank_120hz_ms: args.jank_120hz_ms,
        treat_trial_as_frame: args.treat_trial_as_frame,
    };

    let mut trials = Vec::with_capacity(schedule.len());
    let mut perf_status = if args.no_perf {
        PerfCounterStatus::DisabledByUser
    } else {
        PerfCounterStatus::UnsupportedPlatform {
            os: std::env::consts::OS.to_owned(),
        }
    };
    let mut any_multiplexed = false;
    let mut observed_perf_status = false;

    for scheduled in schedule {
        let spec = match scheduled.variant {
            BenchSide::A => &spec_a,
            BenchSide::B => &spec_b,
        };
        let (sample, status) = execute_scheduled_trial(scheduled, spec, &runner_cfg)?;
        if !observed_perf_status {
            perf_status = status.clone();
            observed_perf_status = true;
        }
        if let PerfCounterStatus::Enabled { multiplexed } = status {
            any_multiplexed |= multiplexed;
            perf_status = PerfCounterStatus::Enabled {
                multiplexed: any_multiplexed,
            };
        }
        trials.push(sample);
    }

    let block_summaries = aggregate_measured_blocks(&trials, args.blocks)?;
    let analyzed = analyze_blocks(&block_summaries, &trials, &perf_status, args)?;
    let verdict = overall_verdict(&analyzed.metrics);
    let bonferroni_alpha = args.alpha / (analyzed.family_size.max(1) as f64);

    let config = PairedBenchConfigSummary {
        label_a: args.label_a.clone(),
        label_b: args.label_b.clone(),
        cmd_a: spec_a.display_command(),
        cmd_b: spec_b.display_command(),
        blocks: args.blocks,
        warmup_blocks: args.warmup_blocks,
        randomize_blocks: args.randomize_blocks,
        seed: args.seed,
        alpha: args.alpha,
        bonferroni_alpha,
        family_size: analyzed.family_size,
        bootstrap_resamples: analyzed.effective_bootstrap_resamples,
        min_blocks: args.min_blocks,
        min_effect_pct: args.min_effect_pct,
        timeout_secs: args.timeout_secs,
        jank_60hz_ms: args.jank_60hz_ms,
        jank_120hz_ms: args.jank_120hz_ms,
    };

    Ok(PairedBenchOutcome::Completed(PairedBenchReport {
        schema_version: PAIRED_REPORT_SCHEMA_VERSION,
        verdict,
        generated_at: now_utc_iso8601(),
        machine,
        config,
        perf_counters: perf_status,
        metrics: analyzed.metrics,
        blocks: block_summaries,
        trials,
    }))
}

fn validate_args(args: &BenchPairedArgs) -> Result<(), String> {
    if args.blocks == 0 || args.blocks > MAX_BLOCKS {
        return Err(format!(
            "--blocks must be in 1..={MAX_BLOCKS} for exact Hodges-Lehmann evaluation, got {}",
            args.blocks
        ));
    }
    if !(0.0 < args.alpha && args.alpha < 1.0) || !args.alpha.is_finite() {
        return Err(format!("--alpha must be in (0, 1), got {}", args.alpha));
    }
    if args.bootstrap_resamples < 100 {
        return Err(format!(
            "--bootstrap-resamples must be >= 100, got {}",
            args.bootstrap_resamples
        ));
    }
    if !args.min_effect_pct.is_finite() || args.min_effect_pct < 0.0 {
        return Err(format!(
            "--min-effect-pct must be finite and >= 0, got {}",
            args.min_effect_pct
        ));
    }
    if !args.timeout_secs.is_finite()
        || args.timeout_secs < 0.0
        || args.timeout_secs > MAX_TIMEOUT_SECS
    {
        return Err(format!(
            "--timeout-secs must be finite and in 0..={MAX_TIMEOUT_SECS}, got {}",
            args.timeout_secs
        ));
    }
    if !args.jank_60hz_ms.is_finite() || args.jank_60hz_ms <= 0.0 {
        return Err(format!(
            "--jank-60hz-ms must be finite and > 0, got {}",
            args.jank_60hz_ms
        ));
    }
    if !args.jank_120hz_ms.is_finite() || args.jank_120hz_ms <= 0.0 {
        return Err(format!(
            "--jank-120hz-ms must be finite and > 0, got {}",
            args.jank_120hz_ms
        ));
    }
    if let Some(cwd) = &args.cwd
        && !cwd.is_dir()
    {
        return Err(format!("--cwd directory not found: {}", cwd.display()));
    }
    Ok(())
}

/// Parses `--env KEY=VALUE` pairs and rejects runner-owned `NV_BENCH_*` protocol variables.
pub fn parse_env_pairs(raw: &[String]) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::with_capacity(raw.len());
    for entry in raw {
        let Some((k, v)) = entry.split_once('=') else {
            return Err(format!("invalid --env `{entry}`: expected `KEY=VALUE`"));
        };
        let key = k.trim();
        if key.is_empty() {
            return Err(format!("invalid --env `{entry}`: empty variable name"));
        }
        if key.starts_with("NV_BENCH_") {
            return Err(format!(
                "invalid --env `{entry}`: `NV_BENCH_*` environment variables are reserved by bench-paired"
            ));
        }
        out.push((k.to_owned(), v.to_owned()));
    }
    Ok(out)
}

fn write_output_target(target: &str, content: &str) -> Result<bool, String> {
    if target == "-" {
        print!("{content}");
        return Ok(true);
    }
    let path = Path::new(target);
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("create directory {}: {e}", parent.display()))?;
    }
    fs::write(path, content).map_err(|e| format!("write {}: {e}", path.display()))?;
    Ok(false)
}
