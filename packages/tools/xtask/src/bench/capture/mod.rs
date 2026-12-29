//! Benchmark capture collectors for Criterion (`rust::*`), `nv_host_cxx_bench` (`cxx::*`),
//! web-shell WASM bundles (`wasm::*`), and deterministic NV02 wire / artifact metrics (`runtime::*`).

mod collectors;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use nativeview_bench_schema::{
    BenchMetric, BenchSnapshot, DEFAULT_MICROBENCH_TOLERANCE_PCT, DEFAULT_THRESHOLD_PCT,
    MachineInfo, SnapshotKind, is_valid_iso_date_or_timestamp, parse_snapshot_json,
};

pub(crate) use collectors::{
    collect_deterministic_runtime_metrics, collect_native_artifact_metrics,
    collect_wasm_bundle_metrics, parse_criterion_dir, parse_cxx_json,
};
use collectors::ensure_dir_exists;
use nativeview_cli::cargo_env::{find_workspace_root, resolve_cargo_target_dir_or_fallback};
use crate::progress::{git_head_short, now_utc_timestamp, today_utc_iso};

/// Filesystem mtime granularity slack so coarse-clock ext4/overlayfs never drops fresh Criterion outputs.
const CRITERION_MTIME_SLACK: Duration = Duration::from_secs(2);

/// Options controlling `nv bench capture`.
#[derive(Debug, Clone)]
pub(crate) struct CaptureOptions {
    pub kind: SnapshotKind,
    pub criterion_dir: Option<PathBuf>,
    pub run_rust: bool,
    pub package: String,
    pub sample_size: u32,
    pub warm_up_time: f64,
    pub measurement_time: f64,
    pub filter: Option<String>,
    pub cxx_bin: Option<PathBuf>,
    pub cxx_json: Option<PathBuf>,
    pub cxx_iters: Option<u32>,
    pub cxx_warmup: Option<u32>,
    pub wasm_pkg_dir: Option<PathBuf>,
    pub include_runtime: bool,
    pub machine_id: Option<String>,
    pub date: Option<String>,
    pub label: Option<String>,
    pub preserve_tolerances: Option<PathBuf>,
    pub default_tolerance: f64,
    pub microbench_tolerance: f64,
}

impl Default for CaptureOptions {
    fn default() -> Self {
        Self {
            kind: SnapshotKind::WallClock,
            criterion_dir: None,
            run_rust: false,
            package: "nativeview-bench".to_owned(),
            sample_size: 20,
            warm_up_time: 0.3,
            measurement_time: 0.5,
            filter: None,
            cxx_bin: None,
            cxx_json: None,
            cxx_iters: None,
            cxx_warmup: None,
            wasm_pkg_dir: None,
            include_runtime: false,
            machine_id: None,
            date: None,
            label: None,
            preserve_tolerances: None,
            default_tolerance: DEFAULT_THRESHOLD_PCT,
            microbench_tolerance: DEFAULT_MICROBENCH_TOLERANCE_PCT,
        }
    }
}

/// Captures a v2 [`BenchSnapshot`] from the requested sources.
pub(crate) fn capture_snapshot(opts: &CaptureOptions) -> Result<BenchSnapshot, String> {
    let repo_root = find_workspace_root();
    let target_dir = resolve_cargo_target_dir_or_fallback(&repo_root);
    let date = resolve_snapshot_date(opts.date.as_deref(), opts.kind)?;
    let commit = git_head_short(&repo_root);

    let mut machine = match opts.kind {
        SnapshotKind::Deterministic => MachineInfo::deterministic(),
        SnapshotKind::WallClock => MachineInfo::detect(),
    };
    if let Some(explicit_id) = &opts.machine_id
        && !explicit_id.trim().is_empty()
    {
        machine.machine_id = explicit_id.trim().to_owned();
    }

    let preserved_tols = load_preserved_tolerances(opts.preserve_tolerances.as_deref())?;
    let mut metrics: BTreeMap<String, BenchMetric> = BTreeMap::new();

    match opts.kind {
        SnapshotKind::WallClock => {
            let criterion_dir = opts
                .criterion_dir
                .clone()
                .unwrap_or_else(|| target_dir.join("criterion"));

            if opts.run_rust {
                let start = SystemTime::now()
                    .checked_sub(CRITERION_MTIME_SLACK)
                    .unwrap_or(SystemTime::UNIX_EPOCH);
                run_rust_criterion(&repo_root, opts)?;
                let parsed = parse_criterion_dir(
                    &criterion_dir,
                    Some(start),
                    opts.default_tolerance,
                    opts.microbench_tolerance,
                    &preserved_tols,
                )?;
                if parsed.is_empty() {
                    return Err(format!(
                        "no fresh Criterion estimates.json files found under {}",
                        criterion_dir.display()
                    ));
                }
                metrics.extend(parsed);
            } else if opts.criterion_dir.is_some()
                || (opts.cxx_bin.is_none()
                    && opts.cxx_json.is_none()
                    && opts.wasm_pkg_dir.is_none()
                    && !opts.include_runtime
                    && criterion_dir.is_dir())
            {
                let parsed = parse_criterion_dir(
                    &criterion_dir,
                    None,
                    opts.default_tolerance,
                    opts.microbench_tolerance,
                    &preserved_tols,
                )?;
                metrics.extend(parsed);
            }

            if let Some(cxx_bin) = &opts.cxx_bin {
                let raw = run_cxx_bench_binary(
                    cxx_bin,
                    opts.cxx_iters,
                    opts.cxx_warmup,
                    opts.filter.as_deref(),
                )?;
                metrics.extend(parse_cxx_json(
                    &raw,
                    opts.default_tolerance,
                    opts.microbench_tolerance,
                    &preserved_tols,
                )?);
            } else if let Some(cxx_json) = &opts.cxx_json {
                let raw = fs::read_to_string(cxx_json)
                    .map_err(|e| format!("read {}: {e}", cxx_json.display()))?;
                metrics.extend(parse_cxx_json(
                    &raw,
                    opts.default_tolerance,
                    opts.microbench_tolerance,
                    &preserved_tols,
                )?);
            }

            if let Some(pkg_dir) = &opts.wasm_pkg_dir {
                ensure_dir_exists("WASM pkg directory", pkg_dir)?;
                metrics.extend(collect_wasm_bundle_metrics(pkg_dir));
            }
            if opts.include_runtime {
                metrics.extend(collect_deterministic_runtime_metrics());
                metrics.extend(collect_native_artifact_metrics(&repo_root, &target_dir));
            }
        }
        SnapshotKind::Deterministic => {
            if let Some(explicit_pkg_dir) = &opts.wasm_pkg_dir {
                ensure_dir_exists("WASM pkg directory", explicit_pkg_dir)?;
                metrics.extend(collect_wasm_bundle_metrics(explicit_pkg_dir));
            } else {
                let default_pkg = repo_root.join("hosts/web-shell/pkg");
                if default_pkg.is_dir() {
                    metrics.extend(collect_wasm_bundle_metrics(&default_pkg));
                }
            }
            // Deterministic snapshots record strictly hardware-independent metrics (no host native binaries).
            metrics.extend(collect_deterministic_runtime_metrics());
        }
    }

    if metrics.is_empty() {
        return Err(
            "captured zero benchmark metrics; pass --run-rust, --criterion-dir, --cxx-bin, --cxx-json, --wasm-pkg-dir, or --kind deterministic"
                .to_owned(),
        );
    }

    let mut snapshot = BenchSnapshot::new(date, commit, opts.label.clone(), opts.kind, machine);
    snapshot.metrics = metrics;
    Ok(snapshot)
}

fn resolve_snapshot_date(explicit: Option<&str>, kind: SnapshotKind) -> Result<String, String> {
    if let Some(raw) = explicit {
        if !is_valid_iso_date_or_timestamp(raw) {
            return Err(format!(
                "`{raw}` is not a valid ISO date (`YYYY-MM-DD`) or UTC timestamp (`YYYY-MM-DDTHH:MM:SSZ`)"
            ));
        }
        return Ok(raw.to_owned());
    }
    Ok(match kind {
        SnapshotKind::Deterministic => now_utc_timestamp(),
        SnapshotKind::WallClock => today_utc_iso(),
    })
}

fn load_preserved_tolerances(path: Option<&Path>) -> Result<BTreeMap<String, f64>, String> {
    let Some(path) = path else {
        return Ok(BTreeMap::new());
    };
    if !path.is_file() {
        return Err(format!(
            "preserve-tolerances baseline not found: {}",
            path.display()
        ));
    }
    let raw = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let prev = parse_snapshot_json(&raw).map_err(|e| e.0)?;
    Ok(prev
        .metrics
        .into_iter()
        .filter_map(|(k, m)| m.tolerance_pct.map(|t| (k, t)))
        .collect())
}

fn run_rust_criterion(repo_root: &Path, opts: &CaptureOptions) -> Result<(), String> {
    let mut cmd = Command::new("cargo");
    cmd.current_dir(repo_root).args([
        "bench",
        "-p",
        &opts.package,
        "--",
        "--sample-size",
        &opts.sample_size.to_string(),
        "--warm-up-time",
        &opts.warm_up_time.to_string(),
        "--measurement-time",
        &opts.measurement_time.to_string(),
        "--noplot",
    ]);
    if let Some(filter) = &opts.filter {
        cmd.arg(filter);
    }
    eprintln!("[nv bench] running Rust Criterion suite (`{}`)...", opts.package);
    let status = cmd
        .status()
        .map_err(|e| format!("spawn `cargo bench`: {e}"))?;
    if !status.success() {
        return Err(format!(
            "`cargo bench -p {}` failed with status {status}",
            opts.package
        ));
    }
    Ok(())
}

fn run_cxx_bench_binary(
    cxx_bin: &Path,
    iters: Option<u32>,
    warmup: Option<u32>,
    filter: Option<&str>,
) -> Result<String, String> {
    if !cxx_bin.is_file() {
        return Err(format!("C++ benchmark binary not found: {}", cxx_bin.display()));
    }
    let mut cmd = Command::new(cxx_bin);
    cmd.arg("--json");
    if let Some(w) = warmup {
        cmd.args(["--warmup", &w.to_string()]);
    }
    if let Some(it) = iters {
        cmd.args(["--iters", &it.to_string()]);
    }
    if let Some(f) = filter {
        cmd.args(["--filter", f]);
    }
    eprintln!("[nv bench] running C++ host benchmark `{}`...", cxx_bin.display());
    let output = cmd
        .output()
        .map_err(|e| format!("run {}: {e}", cxx_bin.display()))?;
    if !output.status.success() {
        return Err(format!(
            "C++ benchmark failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    String::from_utf8(output.stdout).map_err(|e| format!("C++ benchmark stdout UTF-8: {e}"))
}
