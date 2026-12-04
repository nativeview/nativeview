//! Benchmark capture collectors for Criterion (`rust::*`), `nv_host_cxx_bench` (`cxx::*`),
//! web-shell WASM bundles (`wasm::*`), and deterministic NV02 wire / artifact metrics (`runtime::*`).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use nativeview_bench_schema::{
    BenchMetric, BenchSnapshot, BenchUnit, DEFAULT_MICROBENCH_TOLERANCE_PCT, DEFAULT_THRESHOLD_PCT,
    DEFAULT_WASM_BROTLI_BUDGET_BYTES, MICROBENCH_THRESHOLD_NS, MachineInfo, SnapshotKind,
    derive_metric_group, is_valid_iso_date_or_timestamp, parse_snapshot_json, slugify_segment,
};

use super::profile::{BenchFeedSource, collect_artifact_sizes};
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

fn ensure_dir_exists(label: &str, path: &Path) -> Result<(), String> {
    if !path.is_dir() {
        return Err(format!("{label} not found: {}", path.display()));
    }
    Ok(())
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

fn resolve_tolerance(
    key: &str,
    median_ns: f64,
    default_tol: f64,
    microbench_tol: f64,
    preserved: &BTreeMap<String, f64>,
) -> f64 {
    if let Some(&existing) = preserved.get(key) {
        existing
    } else if median_ns < MICROBENCH_THRESHOLD_NS {
        default_tol.max(microbench_tol)
    } else {
        default_tol
    }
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

/// Parses Criterion `**/new/estimates.json` files under `criterion_dir` into `rust::*` metrics.
pub(crate) fn parse_criterion_dir(
    criterion_dir: &Path,
    min_mtime: Option<SystemTime>,
    default_tol: f64,
    microbench_tol: f64,
    preserved_tols: &BTreeMap<String, f64>,
) -> Result<BTreeMap<String, BenchMetric>, String> {
    ensure_dir_exists("Criterion directory", criterion_dir)?;
    let mut estimate_paths = Vec::new();
    collect_estimates_files(criterion_dir, &mut estimate_paths);
    estimate_paths.sort();

    let mut out = BTreeMap::new();
    for path in estimate_paths {
        if let Some(cutoff) = min_mtime
            && let Ok(meta) = fs::metadata(&path)
            && let Ok(mtime) = meta.modified()
            && mtime < cutoff
        {
            continue;
        }
        let raw = fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
        let val: serde_json::Value =
            serde_json::from_str(&raw).map_err(|e| format!("parse {}: {e}", path.display()))?;
        let median_ns = val
            .get("median")
            .and_then(|m| m.get("point_estimate"))
            .and_then(serde_json::Value::as_f64)
            .filter(|v| v.is_finite() && *v >= 0.0)
            .ok_or_else(|| format!("missing finite median.point_estimate in {}", path.display()))?;
        let std_dev_ns = val
            .get("std_dev")
            .and_then(|m| m.get("point_estimate"))
            .and_then(serde_json::Value::as_f64)
            .filter(|v| v.is_finite() && *v >= 0.0);

        let bench_name = read_criterion_full_id(&path, criterion_dir);
        let key = format!("rust::{bench_name}");
        let group = derive_metric_group("rust", &bench_name);
        let tol = resolve_tolerance(&key, median_ns, default_tol, microbench_tol, preserved_tols);
        out.insert(
            key,
            BenchMetric::latency_ns(bench_name, group, median_ns, std_dev_ns, None, Some(tol)),
        );
    }
    Ok(out)
}

fn collect_estimates_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_estimates_files(&path, out);
        } else if path.file_name().and_then(|n| n.to_str()) == Some("estimates.json")
            && path
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                == Some("new")
        {
            out.push(path);
        }
    }
}

fn read_criterion_full_id(estimates_path: &Path, criterion_dir: &Path) -> String {
    if let Some(parent) = estimates_path.parent() {
        let meta_path = parent.join("benchmark.json");
        if let Ok(raw) = fs::read_to_string(meta_path)
            && let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw)
            && let Some(full_id) = v.get("full_id").and_then(serde_json::Value::as_str)
        {
            let trimmed = full_id.trim();
            if !trimmed.is_empty() {
                return trimmed.to_owned();
            }
        }
    }
    estimates_path
        .parent()
        .and_then(Path::parent)
        .and_then(|p| p.strip_prefix(criterion_dir).ok())
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|| "unknown".to_owned())
}

/// Parses `nv_host_cxx_bench --json` output into `cxx::*` metrics.
pub(crate) fn parse_cxx_json(
    raw: &str,
    default_tol: f64,
    microbench_tol: f64,
    preserved_tols: &BTreeMap<String, f64>,
) -> Result<BTreeMap<String, BenchMetric>, String> {
    let payload: serde_json::Value =
        serde_json::from_str(raw).map_err(|e| format!("parse C++ benchmark JSON: {e}"))?;
    let items = if let Some(arr) = payload.as_array() {
        arr
    } else if let Some(arr) = payload.get("benchmarks").and_then(serde_json::Value::as_array) {
        arr
    } else {
        return Err(
            "C++ benchmark JSON must be an array or an object with a `benchmarks` array"
                .to_owned(),
        );
    };

    let mut out = BTreeMap::new();
    for (idx, item) in items.iter().enumerate() {
        let name = item
            .get("name")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("C++ benchmark[{idx}] missing non-empty `name`"))?;
        let median_ns = item
            .get("median_ns")
            .or_else(|| item.get("p50_ns"))
            .and_then(serde_json::Value::as_f64)
            .filter(|v| v.is_finite() && *v >= 0.0)
            .ok_or_else(|| format!("C++ benchmark `{name}` missing finite `median_ns`/`p50_ns`"))?;
        let ops_per_sec = item
            .get("ops_per_sec")
            .or_else(|| item.get("throughput"))
            .and_then(serde_json::Value::as_f64)
            .filter(|v| v.is_finite() && *v >= 0.0);

        let key = format!("cxx::{name}");
        let group = derive_metric_group("cxx", name);
        let tol = resolve_tolerance(&key, median_ns, default_tol, microbench_tol, preserved_tols);
        out.insert(
            key,
            BenchMetric::latency_ns(name, group, median_ns, None, ops_per_sec, Some(tol)),
        );
    }
    Ok(out)
}

/// Resolves the active published directory named by `pkg/<bundle>/manifest.json` so stale
/// content-hash directories and `.stage-*` directories are never double-counted.
fn resolve_active_wasm_bundle_dir(bundle_dir: &Path) -> Option<PathBuf> {
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(bundle_dir.join("manifest.json")).ok()?).ok()?;
    let rel_str = manifest
        .get("wasm")
        .and_then(serde_json::Value::as_str)
        .or_else(|| manifest.get("js").and_then(serde_json::Value::as_str))?;
    let rel = Path::new(rel_str);
    if rel.is_absolute()
        || rel
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_)))
    {
        return None;
    }
    let entry_file = bundle_dir.join(rel);
    if !entry_file.is_file() {
        return None;
    }
    Some(entry_file.parent()?.to_path_buf())
}

/// Collects deterministic raw/gzip/brotli byte sizes for active published web-shell bundles (`wasm::*`).
pub(crate) fn collect_wasm_bundle_metrics(pkg_root: &Path) -> BTreeMap<String, BenchMetric> {
    let mut out = BTreeMap::new();
    for bundle in ["studio", "kitchen-sink", "dev"] {
        let dir = pkg_root.join(bundle);
        let Some(active_dir) = resolve_active_wasm_bundle_dir(&dir) else {
            continue;
        };
        let mut raw_bytes = 0u64;
        let mut gzip_bytes = 0u64;
        let mut brotli_bytes = 0u64;
        accumulate_wasm_bundle_bytes(&active_dir, &mut raw_bytes, &mut gzip_bytes, &mut brotli_bytes);
        if raw_bytes == 0 && gzip_bytes == 0 && brotli_bytes == 0 {
            continue;
        }
        let group = format!("web-shell/{bundle}");
        let brotli_budget = matches!(bundle, "studio" | "kitchen-sink")
            .then_some(DEFAULT_WASM_BROTLI_BUDGET_BYTES);
        for (suffix, bytes, budget) in [
            ("raw", raw_bytes, None),
            ("gzip", gzip_bytes, None),
            ("brotli", brotli_bytes, brotli_budget),
        ] {
            if bytes > 0 {
                let name = format!("web-shell/{bundle}/total.{suffix}");
                out.insert(
                    format!("wasm::{name}"),
                    BenchMetric::deterministic(name, &group, BenchUnit::Bytes, bytes as f64, budget),
                );
            }
        }
    }
    out
}

fn accumulate_wasm_bundle_bytes(dir: &Path, raw: &mut u64, gzip: &mut u64, brotli: &mut u64) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(fname) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if fname.starts_with('.') {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            accumulate_wasm_bundle_bytes(&path, raw, gzip, brotli);
            continue;
        }
        if !meta.is_file() {
            continue;
        }
        let len = meta.len();
        if fname.ends_with(".wasm") || fname.ends_with(".js") {
            *raw = raw.saturating_add(len);
        } else if fname.ends_with(".wasm.gz") || fname.ends_with(".js.gz") {
            *gzip = gzip.saturating_add(len);
        } else if fname.ends_with(".wasm.br") || fname.ends_with(".js.br") {
            *brotli = brotli.saturating_add(len);
        }
    }
}

/// Collects hardware-independent `runtime::*` metrics (deterministic NV02 wire payload sizes).
pub(crate) fn collect_deterministic_runtime_metrics() -> BTreeMap<String, BenchMetric> {
    let mut feed0 = BenchFeedSource::new(0);
    let mut feed100 = BenchFeedSource::new(100);
    let mut feed1000 = BenchFeedSource::new(1000);
    let entries = [
        ("nv02_wire/frame0_empty_bytes", feed0.build_initial_frame().len()),
        ("nv02_wire/rows_100_init_bytes", feed100.build_initial_frame().len()),
        ("nv02_wire/rows_1000_init_bytes", feed1000.build_initial_frame().len()),
        ("nv02_wire/rows_1000_patch_10_bytes", feed1000.build_incremental_frame(2).len()),
    ];
    let mut out = BTreeMap::new();
    for (name, bytes) in entries {
        out.insert(
            format!("runtime::{name}"),
            BenchMetric::deterministic(name, "nv02_wire", BenchUnit::Bytes, bytes as f64, None),
        );
    }
    out
}

/// Collects machine-dependent native release binary / cdylib artifact sizes (for wall-clock snapshots).
pub(crate) fn collect_native_artifact_metrics(
    workspace_root: &Path,
    target_dir: &Path,
) -> BTreeMap<String, BenchMetric> {
    let mut out = BTreeMap::new();
    for art in collect_artifact_sizes(workspace_root, target_dir, None) {
        if !art.label.contains("(release)") && !art.label.contains("(wasm-release)") {
            continue;
        }
        let name = format!("artifact/{}", slugify_segment(&art.label));
        out.insert(
            format!("runtime::{name}"),
            BenchMetric::deterministic(name, "artifact", BenchUnit::Bytes, art.bytes as f64, None),
        );
    }
    out
}
