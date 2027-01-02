//! End-to-end CLI integration tests for `cargo xtask bench-paired` (and `cargo xtask bench paired`):
//! 1. `--dry-run` JSON + Markdown plan validation with zero child executions.
//! 2. Real compiled tiny paired binaries on the host OS proving exact A/B/B/A execution order,
//!    Unix `wait4` peak RSS / CPU collection, frame-deadline jank extraction via `NV_BENCH_METRICS_OUT`,
//!    `IMPROVED` / `REGRESSED` verdicts, exit-code gating (`--no-fail-on-regression`), and JSON +
//!    Markdown report output.
//! 3. Error handling for failing child commands and invalid statistical CLI flags.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_xtask::bench_paired::report::{DryRunPlan, PairedBenchReport};
use nativeview_xtask::bench_paired::schedule::BenchSide;
use nativeview_xtask::bench_paired::stats::Verdict;

static NEXT_DIR_ID: AtomicU64 = AtomicU64::new(1);

fn xtask_bin() -> &'static str {
    env!("CARGO_BIN_EXE_nativeview-xtask")
}

fn temp_dir(tag: &str) -> PathBuf {
    let id = NEXT_DIR_ID.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "nv-bench-paired-cli-{tag}-{}-{id}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

/// Compiles a tiny standalone Rust benchmark probe executable (`--sleep-ms <N>`, `--frames <json>`,
/// `--log <path>`, `--fail`) using `rustc` directly so integration tests run a real native binary
/// without touching Cargo or target directories.
fn compile_probe_binary(dir: &Path) -> PathBuf {
    let src = dir.join("probe.rs");
    let bin = dir.join(format!("probe{}", std::env::consts::EXE_SUFFIX));
    let code = r#"
use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::time::{Duration, Instant};

fn main() {
    let args: Vec<String> = env::args().collect();
    let mut sleep_ms: u64 = 0;
    let mut frames_json: Option<String> = None;
    let mut log_path: Option<String> = None;
    let mut fail = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--sleep-ms" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    sleep_ms = v.parse().unwrap_or(0);
                }
            }
            "--frames" => {
                i += 1;
                frames_json = args.get(i).cloned();
            }
            "--log" => {
                i += 1;
                log_path = args.get(i).cloned();
            }
            "--fail" => {
                fail = true;
            }
            _ => {}
        }
        i += 1;
    }

    if let Some(path) = log_path {
        let variant = env::var("NV_BENCH_VARIANT").unwrap_or_else(|_| "?".to_owned());
        let warmup = env::var("NV_BENCH_WARMUP").unwrap_or_else(|_| "?".to_owned());
        let block = env::var("NV_BENCH_BLOCK").unwrap_or_else(|_| "?".to_owned());
        let slot = env::var("NV_BENCH_SLOT").unwrap_or_else(|_| "?".to_owned());
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .expect("open order log");
        writeln!(f, "{warmup}:{block}:{slot}:{variant}").expect("write order log");
    }

    if fail {
        eprintln!("intentional benchmark binary failure");
        std::process::exit(42);
    }

    // Deterministic busy-wait + sleep hybrid so both wall clock and CPU counters register work.
    if sleep_ms > 0 {
        let target = Duration::from_millis(sleep_ms);
        let t0 = Instant::now();
        let mut acc: u64 = 1;
        while t0.elapsed() < target {
            for _ in 0..1_000 {
                acc = acc.wrapping_mul(6364136223846793005).wrapping_add(1);
            }
            std::hint::black_box(acc);
        }
    }

    if let (Some(frames), Ok(out_path)) = (frames_json, env::var("NV_BENCH_METRICS_OUT")) {
        fs::write(out_path, frames).expect("write NV_BENCH_METRICS_OUT");
    }
}
"#;
    fs::write(&src, code).expect("write probe.rs");
    let out = Command::new("rustc")
        .args(["-O", "-o"])
        .arg(&bin)
        .arg(&src)
        .output()
        .expect("invoke rustc for tiny probe binary");
    assert!(
        out.status.success(),
        "rustc probe compilation failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    bin
}

#[test]
fn cli_dry_run_emits_valid_json_and_markdown_via_both_entry_points() {
    let dir = temp_dir("dry-run");
    let json_path = dir.join("plan.json");
    let md_path = dir.join("plan.md");

    let out = Command::new(xtask_bin())
        .args([
            "bench-paired",
            "--dry-run",
            "--a",
            "./baseline_bin --iters 10",
            "--b",
            "./candidate_bin --iters 10",
            "--blocks",
            "4",
            "--warmup-blocks",
            "1",
            "--seed",
            "12345",
            "--json",
            json_path.to_str().expect("utf8 json path"),
            "--markdown",
            md_path.to_str().expect("utf8 md path"),
        ])
        .output()
        .expect("run xtask bench-paired --dry-run");

    assert!(
        out.status.success(),
        "bench-paired --dry-run failed:\nstderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let plan: DryRunPlan =
        serde_json::from_str(&fs::read_to_string(&json_path).expect("read plan.json"))
            .expect("parse DryRunPlan JSON");
    assert!(plan.dry_run);
    assert_eq!(plan.warmup_runs, 4);
    assert_eq!(plan.measured_runs, 16);
    assert_eq!(plan.total_runs, 20);
    assert_eq!(plan.schedule.len(), 20);
    assert_eq!(
        plan.schedule[4..8].iter().map(|t| t.variant).collect::<Vec<_>>(),
        vec![BenchSide::A, BenchSide::B, BenchSide::B, BenchSide::A]
    );

    let md = fs::read_to_string(&md_path).expect("read plan.md");
    assert!(md.contains("## Paired Release Benchmark — `DRY-RUN`"));
    assert!(md.contains("a b b a A B B A"));

    // Verify `cargo xtask bench paired --dry-run` subcommand parity.
    let sub_out = Command::new(xtask_bin())
        .args([
            "bench",
            "paired",
            "--dry-run",
            "--a",
            "./a",
            "--b",
            "./b",
            "--blocks",
            "2",
            "--warmup-blocks",
            "0",
            "--json",
            "-",
        ])
        .output()
        .expect("run xtask bench paired --dry-run");
    assert!(sub_out.status.success());
    let sub_plan: DryRunPlan =
        serde_json::from_slice(&sub_out.stdout).expect("parse subcommand stdout JSON");
    assert_eq!(sub_plan.total_runs, 8);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_runs_real_paired_binaries_verifies_abba_order_jank_rss_and_verdicts() {
    let dir = temp_dir("real-run");
    let probe = compile_probe_binary(&dir);
    let probe_str = probe.to_str().expect("utf8 probe path");
    let order_log = dir.join("order.log");
    let json_imp = dir.join("improved.json");
    let md_imp = dir.join("improved.md");

    // 1. Candidate B is clearly faster (2 ms vs 22 ms) and eliminates 60Hz/120Hz jank -> IMPROVED, exit 0.
    let out_imp = Command::new(xtask_bin())
        .args([
            "bench-paired",
            "--a",
            probe_str,
            "--a-arg",
            "--sleep-ms",
            "--a-arg",
            "22",
            "--a-arg",
            "--frames",
            "--a-arg",
            r#"{"frame_times_ms":[7.0,10.0,18.0,21.0]}"#,
            "--a-arg",
            "--log",
            "--a-arg",
            order_log.to_str().expect("utf8 log"),
            "--b",
            probe_str,
            "--b-arg",
            "--sleep-ms",
            "--b-arg",
            "2",
            "--b-arg",
            "--frames",
            "--b-arg",
            r#"{"frame_times_ms":[4.0,5.0,6.0,7.0]}"#,
            "--b-arg",
            "--log",
            "--b-arg",
            order_log.to_str().expect("utf8 log"),
            "--label-a",
            "main",
            "--label-b",
            "optimized",
            "--blocks",
            "4",
            "--warmup-blocks",
            "1",
            "--bootstrap-resamples",
            "1000",
            "--seed",
            "2026",
            "--json",
            json_imp.to_str().expect("utf8 json"),
            "--markdown",
            md_imp.to_str().expect("utf8 md"),
        ])
        .output()
        .expect("run paired benchmark (improved)");

    assert!(
        out_imp.status.success(),
        "expected exit 0 for improved paired run:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out_imp.stdout),
        String::from_utf8_lossy(&out_imp.stderr)
    );

    // Verify exact A/B/B/A execution order recorded by the child binary itself.
    let log_lines: Vec<String> = fs::read_to_string(&order_log)
        .expect("read order.log")
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(log_lines.len(), 20);
    assert_eq!(
        &log_lines[0..4],
        &["1:0:0:A", "1:0:1:B", "1:0:2:B", "1:0:3:A"]
    );
    assert_eq!(
        &log_lines[4..8],
        &["0:0:0:A", "0:0:1:B", "0:0:2:B", "0:0:3:A"]
    );
    assert_eq!(
        &log_lines[16..20],
        &["0:3:0:A", "0:3:1:B", "0:3:2:B", "0:3:3:A"]
    );

    let report: PairedBenchReport =
        serde_json::from_str(&fs::read_to_string(&json_imp).expect("read improved.json"))
            .expect("parse PairedBenchReport");
    assert_eq!(report.verdict, Verdict::Improved);
    assert_eq!(report.blocks.len(), 4);
    assert_eq!(report.trials.len(), 20);
    assert!(report.config.family_size >= 5);

    // Wall time, frame p95/p99, and jank counts must all report Improved.
    let wall = report
        .metrics
        .iter()
        .find(|m| m.id == "wall_time_ns")
        .expect("wall_time_ns metric");
    assert_eq!(wall.verdict, Verdict::Improved);
    assert!(wall.hodges_lehmann_diff < 0.0);

    let jank60 = report
        .metrics
        .iter()
        .find(|m| m.id == "jank_60hz_count")
        .expect("jank_60hz_count metric");
    assert_eq!(jank60.baseline_median, 2.0);
    assert_eq!(jank60.candidate_median, 0.0);
    assert_eq!(jank60.verdict, Verdict::Improved);

    #[cfg(unix)]
    {
        let rss = report
            .metrics
            .iter()
            .find(|m| m.id == "peak_rss_bytes")
            .expect("peak_rss_bytes metric via wait4");
        assert!(rss.baseline_median > 0.0);
        assert!(rss.candidate_median > 0.0);
    }

    let md = fs::read_to_string(&md_imp).expect("read improved.md");
    assert!(md.contains("## Paired Release Benchmark — `IMPROVED`"));
    assert!(md.contains("| Wall Time |"));
    assert!(md.contains("| Jank (>16.67ms) |"));

    // 2. Reverse (A = 2 ms, B = 22 ms) -> REGRESSED: exit 1 by default, exit 0 with --no-fail-on-regression.
    let out_reg = Command::new(xtask_bin())
        .args([
            "bench-paired",
            "--a",
            probe_str,
            "--a-arg",
            "--sleep-ms",
            "--a-arg",
            "2",
            "--b",
            probe_str,
            "--b-arg",
            "--sleep-ms",
            "--b-arg",
            "22",
            "--blocks",
            "4",
            "--warmup-blocks",
            "0",
            "--bootstrap-resamples",
            "1000",
        ])
        .output()
        .expect("run paired benchmark (regressed)");
    assert_eq!(
        out_reg.status.code(),
        Some(1),
        "regressed paired run must exit 1 by default"
    );

    let out_reg_nofail = Command::new(xtask_bin())
        .args([
            "bench-paired",
            "--a",
            probe_str,
            "--a-arg",
            "--sleep-ms",
            "--a-arg",
            "2",
            "--b",
            probe_str,
            "--b-arg",
            "--sleep-ms",
            "--b-arg",
            "22",
            "--blocks",
            "4",
            "--warmup-blocks",
            "0",
            "--bootstrap-resamples",
            "1000",
            "--no-fail-on-regression",
        ])
        .output()
        .expect("run paired benchmark (--no-fail-on-regression)");
    assert_eq!(out_reg_nofail.status.code(), Some(0));

    // 3. Failing child binary surfaces exit code & stderr cleanly.
    let out_fail = Command::new(xtask_bin())
        .args([
            "bench-paired",
            "--a",
            probe_str,
            "--b",
            probe_str,
            "--b-arg",
            "--fail",
            "--blocks",
            "1",
            "--warmup-blocks",
            "0",
        ])
        .output()
        .expect("run failing child");
    assert!(!out_fail.status.success());
    let err_txt = String::from_utf8_lossy(&out_fail.stderr);
    assert!(
        err_txt.contains("exit code 42") && err_txt.contains("intentional benchmark binary failure"),
        "expected rich child failure diagnostic, got:\n{err_txt}"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_rejects_invalid_arguments_cleanly() {
    let bad_alpha = Command::new(xtask_bin())
        .args([
            "bench-paired",
            "--dry-run",
            "--a",
            "./a",
            "--b",
            "./b",
            "--alpha",
            "1.5",
        ])
        .output()
        .expect("run invalid alpha");
    assert!(!bad_alpha.status.success());
    assert!(String::from_utf8_lossy(&bad_alpha.stderr).contains("--alpha must be in (0, 1)"));

    let bad_blocks = Command::new(xtask_bin())
        .args([
            "bench-paired",
            "--dry-run",
            "--a",
            "./a",
            "--b",
            "./b",
            "--blocks",
            "0",
        ])
        .output()
        .expect("run invalid blocks");
    assert!(!bad_blocks.status.success());
    assert!(String::from_utf8_lossy(&bad_blocks.stderr).contains("--blocks must be in 1..=256"));

    let too_many_blocks = Command::new(xtask_bin())
        .args([
            "bench-paired",
            "--dry-run",
            "--a",
            "./a",
            "--b",
            "./b",
            "--blocks",
            "257",
        ])
        .output()
        .expect("run blocks > MAX_BLOCKS");
    assert!(!too_many_blocks.status.success());
    assert!(
        String::from_utf8_lossy(&too_many_blocks.stderr).contains("--blocks must be in 1..=256")
    );

    let reserved_env = Command::new(xtask_bin())
        .args([
            "bench-paired",
            "--dry-run",
            "--a",
            "./a",
            "--b",
            "./b",
            "--env",
            "NV_BENCH_VARIANT=B",
        ])
        .output()
        .expect("run reserved env");
    assert!(!reserved_env.status.success());
    assert!(String::from_utf8_lossy(&reserved_env.stderr).contains("reserved"));

    let huge_timeout = Command::new(xtask_bin())
        .args([
            "bench-paired",
            "--dry-run",
            "--a",
            "./a",
            "--b",
            "./b",
            "--timeout-secs",
            "1e300",
        ])
        .output()
        .expect("run huge timeout");
    assert!(!huge_timeout.status.success());
    assert!(String::from_utf8_lossy(&huge_timeout.stderr).contains("--timeout-secs must be finite"));
}

#[test]
fn cli_kills_hung_child_on_timeout_secs_without_hanging() {
    let dir = temp_dir("timeout");
    let probe = compile_probe_binary(&dir);
    let probe_str = probe.to_str().expect("utf8 probe path");

    let t0 = std::time::Instant::now();
    let out = Command::new(xtask_bin())
        .args([
            "bench-paired",
            "--a",
            probe_str,
            "--a-arg",
            "--sleep-ms",
            "--a-arg",
            "5000",
            "--b",
            probe_str,
            "--b-arg",
            "--sleep-ms",
            "--b-arg",
            "1",
            "--blocks",
            "1",
            "--warmup-blocks",
            "0",
            "--timeout-secs",
            "0.2",
        ])
        .output()
        .expect("run hung child with --timeout-secs 0.2");
    let elapsed = t0.elapsed();

    assert!(
        !out.status.success(),
        "timed-out trial must fail with non-zero exit"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("timed out after 0.200s") && stderr.contains("SIGKILL"),
        "expected crisp timeout diagnostic, got:\n{stderr}"
    );
    assert!(
        elapsed < std::time::Duration::from_secs(3),
        "timeout kill took too long ({elapsed:?}); watchdog or pipe drain hung"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_completes_normally_when_child_finishes_before_short_timeout() {
    let dir = temp_dir("near-timeout");
    let probe = compile_probe_binary(&dir);
    let probe_str = probe.to_str().expect("utf8 probe path");

    let t0 = std::time::Instant::now();
    let out = Command::new(xtask_bin())
        .args([
            "bench-paired",
            "--a",
            probe_str,
            "--a-arg",
            "--sleep-ms",
            "--a-arg",
            "20",
            "--b",
            probe_str,
            "--b-arg",
            "--sleep-ms",
            "--b-arg",
            "20",
            "--blocks",
            "1",
            "--warmup-blocks",
            "0",
            "--bootstrap-resamples",
            "1000",
            "--timeout-secs",
            "2.0",
            "--no-fail-on-regression",
        ])
        .output()
        .expect("run near-timeout paired benchmark");
    let elapsed = t0.elapsed();

    assert!(
        out.status.success(),
        "child finishing before timeout must succeed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !stderr.contains("timed out"),
        "normal completion near timeout must not report timeout, got:\n{stderr}"
    );
    assert!(
        elapsed < std::time::Duration::from_secs(15),
        "near-timeout completion took too long ({elapsed:?}); waitid/watchdog join hung"
    );

    let _ = fs::remove_dir_all(&dir);
}
