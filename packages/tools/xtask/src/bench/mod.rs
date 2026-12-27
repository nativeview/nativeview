//! `nv bench` — Multi-backend frame profiler (`profile` / default) and v2 benchmark regression
//! pipeline (`capture`, `compare`, `record`, `check`) backed by `nativeview-bench-schema`.

mod capture;
mod check;
mod profile;
#[cfg(test)]
mod tests;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::exit;

use clap::Subcommand;
use nativeview_bench_schema::{
    BASELINE_JSON_PATH, CompareOptions, CompareVerdict, DEFAULT_IMPROVEMENT_PCT,
    DEFAULT_MICROBENCH_TOLERANCE_PCT, DEFAULT_THRESHOLD_PCT, HISTORY_JSONL_PATH, SnapshotKind,
    compare_snapshots_with_options, format_history_jsonl, parse_history_jsonl, parse_snapshot_json,
    render_console, render_markdown, upsert_history_entry, validate_history_jsonl,
    validate_snapshot,
};
use nativeview_xtask::bench_paired::{self, BenchPairedArgs};

use capture::{CaptureOptions, capture_snapshot};

#[derive(Subcommand, Debug, Clone, PartialEq)]
pub(crate) enum BenchAction {
    /// Run the interactive multi-backend frame benchmark, cold-start/RSS profiler, and Perfetto trace export.
    Profile {
        /// Number of rows to benchmark in the virtual tree.
        #[arg(long, default_value_t = 1000)]
        rows: usize,
        /// Number of incremental update frames to run.
        #[arg(long, default_value_t = 50)]
        frames: usize,
        /// Optional path to write a Perfetto/Chrome trace JSON file.
        #[arg(long)]
        trace: Option<PathBuf>,
    },
    /// Capture Criterion (`rust::*`), C++ host (`cxx::*`), WASM (`wasm::*`), and runtime metrics into a v2 snapshot JSON.
    Capture {
        /// Output snapshot JSON path (prints to stdout when omitted).
        #[arg(long)]
        out: Option<PathBuf>,
        /// Snapshot kind: `wall-clock` (`wall_clock`) or `deterministic`.
        #[arg(long, default_value = "wall-clock")]
        kind: SnapshotKind,
        /// Criterion output directory (defaults to `<target_dir>/criterion`).
        #[arg(long)]
        criterion_dir: Option<PathBuf>,
        /// Run `cargo bench -p <package>` before reading Criterion estimates.
        #[arg(long, default_value_t = false)]
        run_rust: bool,
        /// Cargo package to benchmark with `--run-rust`.
        #[arg(long, default_value = "nativeview-bench")]
        package: String,
        /// Criterion `--sample-size` when `--run-rust` is enabled.
        #[arg(long, default_value_t = 20)]
        sample_size: u32,
        /// Criterion `--warm-up-time` seconds when `--run-rust` is enabled.
        #[arg(long, default_value_t = 0.3)]
        warm_up_time: f64,
        /// Criterion `--measurement-time` seconds when `--run-rust` is enabled.
        #[arg(long, default_value_t = 0.5)]
        measurement_time: f64,
        /// Optional benchmark substring filter for Rust / C++ runs.
        #[arg(long)]
        filter: Option<String>,
        /// Path to compiled `nv_host_cxx_bench` binary to execute with `--json`.
        #[arg(long)]
        cxx_bin: Option<PathBuf>,
        /// Path to pre-captured `nv_host_cxx_bench --json` output file.
        #[arg(long)]
        cxx_json: Option<PathBuf>,
        /// Optional `--iters` override passed to `nv_host_cxx_bench`.
        #[arg(long)]
        cxx_iters: Option<u32>,
        /// Optional `--warmup` override passed to `nv_host_cxx_bench`.
        #[arg(long)]
        cxx_warmup: Option<u32>,
        /// Web-shell `pkg/` directory containing `{studio,kitchen-sink,dev}` bundles.
        #[arg(long)]
        wasm_pkg_dir: Option<PathBuf>,
        /// Include runtime NV02 wire payload & native release artifact size metrics (`runtime::*`).
        #[arg(long, default_value_t = false)]
        include_runtime: bool,
        /// Override `machine.machine_id` (defaults to detected host or `deterministic`).
        #[arg(long)]
        machine_id: Option<String>,
        /// Override snapshot ISO date (`YYYY-MM-DD` or `YYYY-MM-DDTHH:MM:SSZ`).
        #[arg(long)]
        date: Option<String>,
        /// Optional milestone label attached to the snapshot.
        #[arg(long)]
        label: Option<String>,
        /// Preserve per-metric `tolerance_pct` from an existing v2 baseline JSON.
        #[arg(long)]
        preserve_tolerances: Option<PathBuf>,
        /// Default per-benchmark regression tolerance percentage.
        #[arg(long, default_value_t = DEFAULT_THRESHOLD_PCT)]
        default_tolerance: f64,
        /// Tolerance percentage for sub-50 ns microbenchmarks.
        #[arg(long, default_value_t = DEFAULT_MICROBENCH_TOLERANCE_PCT)]
        microbench_tolerance: f64,
    },
    /// Compare a current v2 benchmark snapshot against a baseline with strict `machine_id` safety.
    Compare {
        /// Path to baseline v2 snapshot JSON.
        #[arg(long, default_value = BASELINE_JSON_PATH)]
        baseline: PathBuf,
        /// Path to current v2 snapshot JSON (or `"run"` to capture live before comparing).
        #[arg(long)]
        current: PathBuf,
        /// Global regression threshold percentage when a metric has no per-metric tolerance.
        #[arg(long, default_value_t = DEFAULT_THRESHOLD_PCT)]
        threshold: f64,
        /// Minimum percentage improvement highlighted in reports.
        #[arg(long, default_value_t = DEFAULT_IMPROVEMENT_PCT)]
        improvement_pct: f64,
        /// Emit Markdown report (pass a file path or omit value / pass `-` for stdout).
        #[arg(long, num_args = 0..=1, default_missing_value = "-")]
        markdown: Option<String>,
        /// Optional path to write the full machine-readable comparison report JSON.
        #[arg(long)]
        report_json: Option<PathBuf>,
        /// Exit non-zero if baseline metrics are missing from current.
        #[arg(long, default_value_t = false)]
        fail_on_missing: bool,
        /// Exit 0 instead of 2 when comparing wall-clock snapshots from different `machine_id`s.
        #[arg(long, default_value_t = false)]
        skip_on_machine_mismatch: bool,
        /// Snapshot kind when `--current run` is used.
        #[arg(long, default_value = "wall-clock")]
        kind: SnapshotKind,
        /// Run Rust Criterion benchmarks when `--current run` is used.
        #[arg(long, default_value_t = false)]
        run_rust: bool,
        /// Path to `nv_host_cxx_bench` binary when `--current run` is used.
        #[arg(long)]
        cxx_bin: Option<PathBuf>,
        /// Optional path to save the captured current snapshot when `--current run` is used.
        #[arg(long)]
        save_current: Option<PathBuf>,
    },
    /// Record a verified v2 snapshot into `benchmarks/history.jsonl` (and optionally refresh baseline).
    Record {
        /// Existing captured v2 snapshot JSON to record (captures live if omitted).
        #[arg(long)]
        snapshot: Option<PathBuf>,
        /// Baseline path to refresh when `--update-baseline` is set.
        #[arg(long, default_value = BASELINE_JSON_PATH)]
        baseline: PathBuf,
        /// History JSONL file to append/upsert into.
        #[arg(long, default_value = HISTORY_JSONL_PATH)]
        history: PathBuf,
        /// Also write the recorded snapshot to `--baseline`.
        #[arg(long, default_value_t = false)]
        update_baseline: bool,
        /// Allow `--update-baseline` to overwrite an existing baseline of a different `SnapshotKind`.
        #[arg(long, default_value_t = false)]
        force_kind: bool,
        /// Snapshot kind when capturing live (`wall-clock` or `deterministic`).
        #[arg(long, default_value = "deterministic")]
        kind: SnapshotKind,
        /// Optional Criterion directory when capturing live wall-clock snapshots.
        #[arg(long)]
        criterion_dir: Option<PathBuf>,
        /// Optional `nv_host_cxx_bench --json` file when capturing live wall-clock snapshots.
        #[arg(long)]
        cxx_json: Option<PathBuf>,
        /// Optional web-shell `pkg/` directory for WASM bundle size capture.
        #[arg(long)]
        wasm_pkg_dir: Option<PathBuf>,
        /// Optional milestone label attached to the snapshot.
        #[arg(long)]
        label: Option<String>,
        /// Override snapshot ISO date (`YYYY-MM-DD` or `YYYY-MM-DDTHH:MM:SSZ`).
        #[arg(long)]
        date: Option<String>,
        /// Override `machine.machine_id` (applies to both `--snapshot` and live capture).
        #[arg(long)]
        machine_id: Option<String>,
    },
    /// Validate `benchmarks/baseline.json` and `benchmarks/history.jsonl` against v2 schema & live `nativeview-bench` prefixes.
    Check {
        /// Repository root containing `packages/tools/bench/benches/`.
        #[arg(long, default_value = ".")]
        root: PathBuf,
        /// Baseline v2 JSON path (resolved relative to `--root` if relative).
        #[arg(long, default_value = BASELINE_JSON_PATH)]
        baseline: PathBuf,
        /// History v2 JSONL path (resolved relative to `--root` if relative).
        #[arg(long, default_value = HISTORY_JSONL_PATH)]
        history: PathBuf,
    },
    /// Alternating A/B/B/A hardware-counter paired release benchmark runner with Bonferroni-corrected CIs.
    Paired(BenchPairedArgs),
}

pub(crate) fn cmd_bench(
    action: Option<BenchAction>,
    rows: usize,
    frames: usize,
    trace: Option<PathBuf>,
) {
    let result = match action {
        None => {
            profile::run_profile(rows, frames, trace);
            Ok(0)
        }
        Some(BenchAction::Profile {
            rows,
            frames,
            trace,
        }) => {
            profile::run_profile(rows, frames, trace);
            Ok(0)
        }
        Some(BenchAction::Capture {
            out,
            kind,
            criterion_dir,
            run_rust,
            package,
            sample_size,
            warm_up_time,
            measurement_time,
            filter,
            cxx_bin,
            cxx_json,
            cxx_iters,
            cxx_warmup,
            wasm_pkg_dir,
            include_runtime,
            machine_id,
            date,
            label,
            preserve_tolerances,
            default_tolerance,
            microbench_tolerance,
        }) => run_capture_cmd(
            out.as_deref(),
            &CaptureOptions {
                kind,
                criterion_dir,
                run_rust,
                package,
                sample_size,
                warm_up_time,
                measurement_time,
                filter,
                cxx_bin,
                cxx_json,
                cxx_iters,
                cxx_warmup,
                wasm_pkg_dir,
                include_runtime,
                machine_id,
                date,
                label,
                preserve_tolerances,
                default_tolerance,
                microbench_tolerance,
            },
        ),
        Some(BenchAction::Compare {
            baseline,
            current,
            threshold,
            improvement_pct,
            markdown,
            report_json,
            fail_on_missing,
            skip_on_machine_mismatch,
            kind,
            run_rust,
            cxx_bin,
            save_current,
        }) => run_compare_cmd(
            &baseline,
            &current,
            CompareOptions {
                threshold_pct: threshold,
                improvement_pct,
                fail_on_missing,
            },
            markdown.as_deref(),
            report_json.as_deref(),
            skip_on_machine_mismatch,
            kind,
            run_rust,
            cxx_bin,
            save_current.as_deref(),
        ),
        Some(BenchAction::Record {
            snapshot,
            baseline,
            history,
            update_baseline,
            force_kind,
            kind,
            criterion_dir,
            cxx_json,
            wasm_pkg_dir,
            label,
            date,
            machine_id,
        }) => run_record_cmd(
            snapshot.as_deref(),
            &baseline,
            &history,
            update_baseline,
            force_kind,
            kind,
            criterion_dir,
            cxx_json,
            wasm_pkg_dir,
            label,
            date,
            machine_id,
        ),
        Some(BenchAction::Check {
            root,
            baseline,
            history,
        }) => {
            let baseline_path = resolve_under(&root, &baseline);
            let history_path = resolve_under(&root, &history);
            check::run_check(&root, &baseline_path, &history_path).map(|summary| {
                println!("{summary}");
                0
            })
        }
        Some(BenchAction::Paired(args)) => bench_paired::cmd_bench_paired(args),
    };

    match result {
        Ok(0) => {}
        Ok(code) => exit(code),
        Err(err) => {
            eprintln!("nv bench: {err}");
            exit(1);
        }
    }
}

fn resolve_under(root: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    }
}

fn write_parent_and_file(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("create directory {}: {e}", parent.display()))?;
    }
    fs::write(path, content).map_err(|e| format!("write {}: {e}", path.display()))
}

pub(crate) fn run_capture_cmd(out: Option<&Path>, opts: &CaptureOptions) -> Result<i32, String> {
    let snapshot = capture_snapshot(opts)?;
    let issues = validate_snapshot(&snapshot, "captured-snapshot", None);
    if let Some(first) = issues.first() {
        return Err(format!(
            "captured snapshot failed v2 validation: {} [{}]",
            first.reason, first.snippet
        ));
    }
    let json = snapshot.to_canonical_json_pretty().map_err(|e| e.0)?;
    if let Some(out_path) = out {
        write_parent_and_file(out_path, &json)?;
        eprintln!(
            "[nv bench] captured {} metrics (kind={}, machine={}) -> {}",
            snapshot.metrics.len(),
            snapshot.kind,
            snapshot.machine.machine_id,
            out_path.display()
        );
    } else {
        print!("{json}");
    }
    Ok(0)
}

#[expect(
    clippy::too_many_arguments,
    reason = "maps CLI flags of `nv bench compare` cleanly in one place"
)]
pub(crate) fn run_compare_cmd(
    baseline_path: &Path,
    current_arg: &Path,
    opts: CompareOptions,
    markdown: Option<&str>,
    report_json: Option<&Path>,
    skip_on_machine_mismatch: bool,
    kind: SnapshotKind,
    run_rust: bool,
    cxx_bin: Option<PathBuf>,
    save_current: Option<&Path>,
) -> Result<i32, String> {
    let baseline_raw = fs::read_to_string(baseline_path)
        .map_err(|e| format!("read {}: {e}", baseline_path.display()))?;
    let baseline = parse_snapshot_json(&baseline_raw).map_err(|e| e.0)?;
    let base_issues = validate_snapshot(&baseline, &baseline_path.display().to_string(), None);
    if let Some(first) = base_issues.first() {
        return Err(format!("baseline failed v2 validation: {first}"));
    }

    let current = if current_arg == Path::new("run") {
        let snap = capture_snapshot(&CaptureOptions {
            kind,
            run_rust,
            cxx_bin,
            ..CaptureOptions::default()
        })?;
        if let Some(save_path) = save_current {
            let json = snap.to_canonical_json_pretty().map_err(|e| e.0)?;
            write_parent_and_file(save_path, &json)?;
        }
        snap
    } else {
        let current_raw = fs::read_to_string(current_arg)
            .map_err(|e| format!("read {}: {e}", current_arg.display()))?;
        parse_snapshot_json(&current_raw).map_err(|e| e.0)?
    };
    let curr_issues = validate_snapshot(&current, &current_arg.display().to_string(), None);
    if let Some(first) = curr_issues.first() {
        return Err(format!("current snapshot failed v2 validation: {first}"));
    }

    let report = compare_snapshots_with_options(&baseline, &current, opts).map_err(|e| e.0)?;

    if let Some(md_target) = markdown {
        let md = render_markdown(&report);
        if md_target == "-" {
            print!("{md}");
        } else {
            write_parent_and_file(Path::new(md_target), &md)?;
            print!("{}", render_console(&report));
        }
    } else {
        print!("{}", render_console(&report));
    }

    if let Some(json_path) = report_json {
        let mut encoded = serde_json::to_string_pretty(&report)
            .map_err(|e| format!("serialize comparison report: {e}"))?;
        encoded.push('\n');
        write_parent_and_file(json_path, &encoded)?;
    }

    match report.verdict {
        CompareVerdict::Pass => Ok(0),
        CompareVerdict::MachineMismatch => Ok(if skip_on_machine_mismatch { 0 } else { 2 }),
        CompareVerdict::Regression | CompareVerdict::BudgetExceeded => Ok(1),
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "maps CLI flags of `nv bench record` cleanly in one place"
)]
pub(crate) fn run_record_cmd(
    snapshot_path: Option<&Path>,
    baseline_path: &Path,
    history_path: &Path,
    update_baseline: bool,
    force_kind: bool,
    kind: SnapshotKind,
    criterion_dir: Option<PathBuf>,
    cxx_json: Option<PathBuf>,
    wasm_pkg_dir: Option<PathBuf>,
    label: Option<String>,
    date: Option<String>,
    machine_id: Option<String>,
) -> Result<i32, String> {
    let mut snapshot = if let Some(path) = snapshot_path {
        let raw = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
        parse_snapshot_json(&raw).map_err(|e| e.0)?
    } else {
        capture_snapshot(&CaptureOptions {
            kind,
            criterion_dir,
            cxx_json,
            wasm_pkg_dir,
            label: label.clone(),
            date: date.clone(),
            machine_id: machine_id.clone(),
            ..CaptureOptions::default()
        })?
    };

    if let Some(mid) = machine_id
        && !mid.trim().is_empty()
    {
        snapshot.machine.machine_id = mid.trim().to_owned();
    }
    if let Some(l) = label {
        snapshot.label = Some(l);
    }
    if let Some(d) = date {
        snapshot.date = d;
    }

    let issues = validate_snapshot(&snapshot, "record-snapshot", None);
    if let Some(first) = issues.first() {
        return Err(format!("cannot record invalid snapshot: {first}"));
    }

    if update_baseline && !force_kind && baseline_path.is_file() {
        let existing_raw = fs::read_to_string(baseline_path)
            .map_err(|e| format!("read {}: {e}", baseline_path.display()))?;
        let existing = parse_snapshot_json(&existing_raw).map_err(|e| e.0)?;
        if existing.kind != snapshot.kind {
            return Err(format!(
                "refusing to overwrite `{}` baseline ({}) with `{}` snapshot; pass --force-kind to override",
                existing.kind,
                baseline_path.display(),
                snapshot.kind
            ));
        }
    }

    let mut entries = if history_path.is_file() {
        let raw = fs::read_to_string(history_path)
            .map_err(|e| format!("read {}: {e}", history_path.display()))?;
        parse_history_jsonl(&raw).map_err(|e| e.0)?
    } else {
        Vec::new()
    };

    upsert_history_entry(&mut entries, snapshot.clone()).map_err(|e| e.0)?;
    let formatted = format_history_jsonl(&entries).map_err(|e| e.0)?;
    let history_issues =
        validate_history_jsonl(&formatted, &history_path.display().to_string(), None);
    if let Some(first) = history_issues.first() {
        return Err(format!("recorded history failed validation: {first}"));
    }
    write_parent_and_file(history_path, &formatted)?;

    if update_baseline {
        let pretty = snapshot.to_canonical_json_pretty().map_err(|e| e.0)?;
        write_parent_and_file(baseline_path, &pretty)?;
        println!(
            "recorded {} ({} metrics, kind={}, machine={}) into {} and updated {}",
            snapshot.date,
            snapshot.metrics.len(),
            snapshot.kind,
            snapshot.machine.machine_id,
            history_path.display(),
            baseline_path.display(),
        );
    } else {
        println!(
            "recorded {} ({} metrics, kind={}, machine={}) into {}",
            snapshot.date,
            snapshot.metrics.len(),
            snapshot.kind,
            snapshot.machine.machine_id,
            history_path.display(),
        );
    }
    Ok(0)
}
