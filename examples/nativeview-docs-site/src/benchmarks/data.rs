//! Fetched (browser) / build-time-embedded (native hosts and WASM guests) `benchmarks/baseline.json` &
//! `benchmarks/history.jsonl` dataset store plus `nativeview-charts` `ChartSpec` builders.

use std::sync::{Arc, OnceLock, RwLock};

use nativeview_charts::axes::truncate_label;
use nativeview_charts::{
    AxisFormat, AxisScale, ChartColorSlot, ChartPoint, ChartReferenceLine, ChartSeries, ChartSpec,
};
use nativeview_reactive::SharedSignal;

pub use super::codec::{
    BaselineEntry, BenchHistoryMetric, BenchHistorySnapshot, BenchmarksDataError,
    BenchmarksDataset,
};

#[cfg(not(all(target_arch = "wasm32", feature = "web")))]
include!(concat!(
    env!("OUT_DIR"),
    "/embedded_benchmarks.generated.rs"
));

#[cfg(not(all(target_arch = "wasm32", feature = "web")))]
fn build_embedded_dataset() -> BenchmarksDataset {
    BenchmarksDataset {
        generated_at: BASELINE_GENERATED_AT.to_owned(),
        commit: BASELINE_COMMIT.to_owned(),
        machine: BASELINE_MACHINE.to_owned(),
        machine_id: BASELINE_MACHINE_ID.to_owned(),
        baseline: BASELINE_BENCHMARKS
            .iter()
            .map(|e| BaselineEntry {
                key: e.key.to_owned(),
                name: e.name.to_owned(),
                group: e.group.to_owned(),
                suite: e.suite.to_owned(),
                median_ns: e.median_ns,
                ops_per_sec: e.ops_per_sec,
                tolerance_pct: e.tolerance_pct,
            })
            .collect(),
        history: BENCH_HISTORY_SNAPSHOTS
            .iter()
            .map(|s| BenchHistorySnapshot {
                date: s.date.to_owned(),
                short_date: s.short_date.to_owned(),
                commit: s.commit.to_owned(),
                kind: s.kind.to_owned(),
                machine_id: s.machine_id.to_owned(),
                machine_label: s.machine_label.to_owned(),
                metrics: s
                    .metrics
                    .iter()
                    .map(|m| BenchHistoryMetric {
                        key: m.key.to_owned(),
                        value: m.value,
                        unit: m.unit.to_owned(),
                        budget: m.budget,
                    })
                    .collect(),
            })
            .collect(),
    }
}

static BENCH_STORE: OnceLock<RwLock<Option<Arc<BenchmarksDataset>>>> = OnceLock::new();
static BENCH_REV: OnceLock<SharedSignal<u64>> = OnceLock::new();

fn store_lock() -> &'static RwLock<Option<Arc<BenchmarksDataset>>> {
    BENCH_STORE.get_or_init(|| {
        #[cfg(not(all(target_arch = "wasm32", feature = "web")))]
        {
            RwLock::new(Some(Arc::new(build_embedded_dataset())))
        }
        #[cfg(all(target_arch = "wasm32", feature = "web"))]
        {
            RwLock::new(None)
        }
    })
}

/// Reactive revision signal bumped whenever [`install_benchmarks_dataset_bytes`] installs data.
pub fn benchmarks_data_rev() -> SharedSignal<u64> {
    BENCH_REV.get_or_init(|| SharedSignal::new(0)).clone()
}

/// Returns `true` when the benchmarks dataset is loaded (always `true` on native/SSR).
pub fn is_benchmarks_dataset_loaded() -> bool {
    store_lock()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .is_some()
}

/// Returns the active [`BenchmarksDataset`] (or an empty default while `wasm32` fetches it).
pub fn benchmarks_dataset() -> Arc<BenchmarksDataset> {
    store_lock()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_else(|| Arc::new(BenchmarksDataset::default()))
}

/// Decodes a binary `data/benchmarks.<h>.nv-data` payload, installs it, and notifies subscribers.
pub fn install_benchmarks_dataset_bytes(bytes: &[u8]) -> Result<(), BenchmarksDataError> {
    let decoded = Arc::new(BenchmarksDataset::decode(bytes)?);
    *store_lock().write().unwrap_or_else(|e| e.into_inner()) = Some(decoded);
    benchmarks_data_rev().with_mut(|v| *v = v.wrapping_add(1));
    Ok(())
}

/// WASM release gzip budget target in KiB (`350 KiB` ceiling).
pub const WASM_GZIP_BUDGET_KIB: f32 = 350.0;
/// Verified Studio WASM gzip size in KiB (`hosts/web-shell/build.sh` `wasm-release` + `wasm-opt -Oz`).
pub const STUDIO_WASM_GZIP_KIB: f32 = 285.8;
/// Studio WASM Brotli budget ceiling from `packages/tools/bench/src/wasm_bundle_size.rs` (316,416 B).
pub const STUDIO_BROTLI_BUDGET_KIB: f32 = 316_416.0 / 1024.0;
/// Kitchen Sink WASM Brotli budget ceiling from `packages/tools/bench/src/wasm_bundle_size.rs` (315,392 B).
pub const KITCHEN_SINK_BROTLI_BUDGET_KIB: f32 = 315_392.0 / 1024.0;

/// Resolved WASM bundle size vs matching compression budget (all in KiB).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WasmBudgetSummary {
    pub measured_kib: f32,
    pub budget_kib: f32,
    pub compression: &'static str,
    pub from_history: bool,
}

impl WasmBudgetSummary {
    pub fn is_within_budget(&self) -> bool {
        self.measured_kib <= self.budget_kib
    }

    pub fn ratio(&self) -> f32 {
        if self.budget_kib <= 0.0 {
            return 0.0;
        }
        (self.measured_kib / self.budget_kib).clamp(0.0, 1.0)
    }

    pub fn pct(&self) -> f32 {
        if self.budget_kib <= 0.0 {
            return 0.0;
        }
        (self.measured_kib / self.budget_kib) * 100.0
    }

    pub fn status_label(&self) -> String {
        if self.is_within_budget() {
            format!("Within {:.0} KiB {} Budget", self.budget_kib, self.compression)
        } else {
            let over = self.measured_kib - self.budget_kib;
            format!(
                "Over {:.0} KiB {} Budget (+{over:.1} KiB)",
                self.budget_kib, self.compression
            )
        }
    }
}

/// Resolves the live WASM bundle budget from `benchmarks/history.jsonl`.
pub fn wasm_budget_summary() -> WasmBudgetSummary {
    let ds = benchmarks_dataset();
    wasm_budget_summary_for(&ds)
}

pub fn wasm_budget_summary_for(ds: &BenchmarksDataset) -> WasmBudgetSummary {
    for snap in ds.history.iter().rev() {
        for m in &snap.metrics {
            if m.unit == "bytes" && m.key.starts_with("wasm::") {
                let is_br = m.key.contains("brotli") || m.key.ends_with("_br");
                let compression = if is_br { "Brotli" } else { "gzip" };
                let default_budget = if is_br {
                    STUDIO_BROTLI_BUDGET_KIB
                } else {
                    WASM_GZIP_BUDGET_KIB
                };
                let budget_kib = m.budget.map_or(default_budget, |b| (b / 1024.0) as f32);
                return WasmBudgetSummary {
                    measured_kib: (m.value / 1024.0) as f32,
                    budget_kib,
                    compression,
                    from_history: true,
                };
            }
        }
    }
    WasmBudgetSummary {
        measured_kib: STUDIO_WASM_GZIP_KIB,
        budget_kib: WASM_GZIP_BUDGET_KIB,
        compression: "gzip",
        from_history: false,
    }
}

/// Benchmark family filter categories covering every live `rust::*` and `cxx::*` entry.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BenchCategory {
    All,
    AbiWire,
    CxxScene,
    Backends,
    LayoutInterop,
}

impl BenchCategory {
    pub const ALL: [Self; 5] = [
        Self::All,
        Self::AbiWire,
        Self::CxxScene,
        Self::Backends,
        Self::LayoutInterop,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::AbiWire => "abi-wire",
            Self::CxxScene => "cxx-scene",
            Self::Backends => "backends",
            Self::LayoutInterop => "layout-interop",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::AbiWire => "ABI & Wire",
            Self::CxxScene => "C++ SceneReader",
            Self::Backends => "Backends & Reactive View",
            Self::LayoutInterop => "Layout & Interop",
        }
    }

    pub const fn color_slot(self) -> ChartColorSlot {
        [
            ChartColorSlot::Series0,
            ChartColorSlot::Series0,
            ChartColorSlot::Series4,
            ChartColorSlot::Series1,
            ChartColorSlot::Series3,
        ][self as usize]
    }
}

/// Classifies any baseline metric key into its [`BenchCategory`].
pub fn classify_metric(entry: &BaselineEntry) -> BenchCategory {
    if entry.key.starts_with("cxx::") {
        BenchCategory::CxxScene
    } else if entry.suite == "abi" {
        BenchCategory::AbiWire
    } else if matches!(entry.suite.as_str(), "backend_web" | "backend_skia" | "reactive_view") {
        BenchCategory::Backends
    } else {
        BenchCategory::LayoutInterop
    }
}

/// Curated cross-layer hot-path subset displayed in the primary comparison bar chart.
pub const HOT_PATH_KEYS: &[(&str, &str)] = &[
    ("get_iface", "rust::abi/nv_get_interface/lookup_interface"),
    ("cxx:dirty", "cxx::scene_read_dirty_10_of_1000"),
    ("Value FFI", "rust::abi/value/value_direct_ffi_read"),
    ("View diff", "rust::reactive_view/incremental_state_update_diff"),
    ("DOM p10", "rust::backend_web/incremental_dom_patch_10_nodes"),
    ("cxx:1k", "cxx::scene_read_all_1000"),
    ("Hit 1k", "rust::backend_headless/hit_test/rows/1000"),
    ("EventRing", "rust::abi/event_ring/decode/256"),
    ("SSR 100", "rust::backend_web/render_html_100_rows"),
    ("NV02 1k", "rust::abi/nv02_wire_encode/1000"),
    ("Taffy 1k", "rust::backend_headless/taffy_layout/initial_rows/1000"),
];

/// Looks up one baseline entry by exact key.
pub fn lookup_baseline<'a>(ds: &'a BenchmarksDataset, key: &str) -> Option<&'a BaselineEntry> {
    ds.baseline.iter().find(|e| e.key == key)
}

/// Formats a nanosecond duration cleanly (`0.98 ns`, `5.10 µs`, `1.77 ms`).
pub fn format_ns(ns: f64) -> String {
    if ns >= 1_000_000.0 {
        format!("{:.2} ms", ns / 1_000_000.0)
    } else if ns >= 1_000.0 {
        format!("{:.2} µs", ns / 1_000.0)
    } else if ns >= 10.0 {
        format!("{:.1} ns", ns)
    } else {
        format!("{:.2} ns", ns)
    }
}

/// Formats throughput (`1.02G/s`, `63.2M/s`, `80.3K/s`).
pub fn format_ops(ops: Option<f64>) -> String {
    match ops {
        Some(v) if v >= 1_000_000_000.0 => format!("{:.2}G/s", v / 1_000_000_000.0),
        Some(v) if v >= 1_000_000.0 => format!("{:.1}M/s", v / 1_000_000.0),
        Some(v) if v >= 1_000.0 => format!("{:.1}K/s", v / 1_000.0),
        Some(v) => format!("{v:.0}/s"),
        None => "—".to_owned(),
    }
}

/// Formats byte sizes concisely (`36 B`, `25.5 KiB`, `250.5 KiB`).
pub fn format_bytes(bytes: f64) -> String {
    if bytes >= 1_048_576.0 {
        format!("{:.2} MiB", bytes / 1_048_576.0)
    } else if bytes >= 1_024.0 {
        format!("{:.1} KiB", bytes / 1_024.0)
    } else {
        format!("{:.0} B", bytes)
    }
}

/// Formats a history metric strictly according to its declared `unit`.
pub fn format_metric_value(value: f64, unit: &str) -> String {
    match unit {
        "bytes" => format_bytes(value),
        "ns" => format_ns(value),
        "allocs" => format!("{value:.0} allocs"),
        "count" => format!("{value:.0}"),
        other => format!("{value:.1} {other}"),
    }
}

/// Human-readable label for deterministic `NV02` / runtime wire metrics.
pub fn friendly_deterministic_label(key: &str) -> String {
    match key {
        "runtime::nv02_wire/frame0_empty_bytes" => "Frame-0 empty".to_owned(),
        "runtime::nv02_wire/rows_100_init_bytes" => "100-row init".to_owned(),
        "runtime::nv02_wire/rows_1000_init_bytes" => "1,000-row init".to_owned(),
        "runtime::nv02_wire/rows_1000_patch_10_bytes" => "1,000-row 10-patch".to_owned(),
        other => other
            .rsplit('/')
            .next()
            .unwrap_or(other)
            .replace('_', " "),
    }
}

/// Short UTF-8-safe label for a metric key when plotted on a bar chart X-axis.
pub fn short_metric_label(entry: &BaselineEntry) -> String {
    if let Some(&(short, _)) = HOT_PATH_KEYS.iter().find(|&&(_, k)| k == entry.key) {
        return short.to_owned();
    }
    let tail = entry.name.rsplit('/').next().unwrap_or(&entry.name);
    truncate_label(tail, 14)
}

/// Returns the bars to display in the hot-path comparison chart for `category`.
pub fn filtered_hot_bars<'a>(
    ds: &'a BenchmarksDataset,
    category: BenchCategory,
) -> Vec<(String, &'a BaselineEntry)> {
    if category == BenchCategory::All {
        HOT_PATH_KEYS
            .iter()
            .filter_map(|&(short, key)| lookup_baseline(ds, key).map(|e| (short.to_owned(), e)))
            .collect()
    } else {
        ds.baseline
            .iter()
            .filter(|e| classify_metric(e) == category)
            .take(12)
            .map(|e| (short_metric_label(e), e))
            .collect()
    }
}

/// Builds the cross-layer hot-path latency `ChartSpec` (`Bar`, `DurationNs`, Linear or Log10).
pub fn build_hot_path_bar_spec(category: BenchCategory, log_scale: bool) -> ChartSpec {
    let ds = benchmarks_dataset();
    let bars = filtered_hot_bars(&ds, category);
    let x_labels: Vec<String> = bars.iter().map(|(lbl, _)| lbl.clone()).collect();
    let points: Vec<ChartPoint> = bars
        .iter()
        .enumerate()
        .map(|(i, (lbl, e))| ChartPoint::new(i as f32, e.median_ns as f32).with_label(lbl.clone()))
        .collect();

    ChartSpec::bar()
        .show_axes(true)
        .show_grid(true)
        .show_legend(false)
        .y_scale(if log_scale {
            AxisScale::Log10
        } else {
            AxisScale::Linear
        })
        .y_format(AxisFormat::DurationNs)
        .x_labels(x_labels)
        .series(ChartSeries::new("Median Latency", category.color_slot()).points(points))
}

/// Returns deterministic metrics from the latest `kind == "deterministic"` history snapshot.
pub fn latest_deterministic_metrics(ds: &BenchmarksDataset) -> &[BenchHistoryMetric] {
    ds.history
        .iter()
        .rev()
        .find(|s| s.kind == "deterministic")
        .map_or(&[], |s| s.metrics.as_slice())
}

/// Builds the machine-scoped wall-clock trend `ChartSpec`.
pub fn build_wall_clock_trend_spec(log_scale: bool) -> ChartSpec {
    let ds = benchmarks_dataset();
    let snaps: Vec<&BenchHistorySnapshot> = ds
        .history
        .iter()
        .filter(|s| s.kind == "wall_clock" && s.machine_id == ds.machine_id)
        .collect();
    let x_labels: Vec<String> = snaps.iter().map(|s| s.short_date.clone()).collect();
    let tracked: [(&str, &str, ChartColorSlot); 4] = [
        (
            "Taffy 1k",
            "rust::backend_headless/taffy_layout/initial_rows/1000",
            ChartColorSlot::Series0,
        ),
        (
            "SSR 100",
            "rust::backend_web/render_html_100_rows",
            ChartColorSlot::Series1,
        ),
        (
            "Hit 1k",
            "rust::backend_headless/hit_test/rows/1000",
            ChartColorSlot::Series4,
        ),
        (
            "EventRing",
            "rust::abi/event_ring/decode/256",
            ChartColorSlot::Series3,
        ),
    ];

    let mut spec = ChartSpec::line()
        .show_axes(true)
        .show_grid(true)
        .show_legend(true)
        .y_scale(if log_scale {
            AxisScale::Log10
        } else {
            AxisScale::Linear
        })
        .y_format(AxisFormat::DurationNs)
        .x_labels(x_labels);

    for (label, key, slot) in tracked {
        let pts: Vec<ChartPoint> = snaps
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                s.metrics
                    .iter()
                    .find(|m| m.key == key)
                    .map(|m| ChartPoint::new(i as f32, m.value as f32).with_label(s.short_date.as_str()))
            })
            .collect();
        if !pts.is_empty() {
            spec = spec.series(ChartSeries::new(label, slot).points(pts));
        }
    }
    spec
}

/// Builds the deterministic `NV02` wire-size bar/trend `ChartSpec`.
pub fn build_deterministic_spec() -> ChartSpec {
    let ds = benchmarks_dataset();
    let snaps: Vec<&BenchHistorySnapshot> = ds
        .history
        .iter()
        .filter(|s| s.kind == "deterministic")
        .collect();
    if snaps.len() >= 2 {
        let x_labels: Vec<String> = snaps.iter().map(|s| s.short_date.clone()).collect();
        let mut spec = ChartSpec::line()
            .show_axes(true)
            .show_grid(true)
            .show_legend(true)
            .y_format(AxisFormat::Bytes)
            .y_bounds(Some(0.0), None)
            .x_labels(x_labels);
        for (label, key, slot) in [
            (
                "1k Init",
                "runtime::nv02_wire/rows_1000_init_bytes",
                ChartColorSlot::Series0,
            ),
            (
                "100 Init",
                "runtime::nv02_wire/rows_100_init_bytes",
                ChartColorSlot::Series1,
            ),
            (
                "Patch 10",
                "runtime::nv02_wire/rows_1000_patch_10_bytes",
                ChartColorSlot::Series3,
            ),
        ] {
            let pts: Vec<ChartPoint> = snaps
                .iter()
                .enumerate()
                .filter_map(|(i, s)| {
                    s.metrics
                        .iter()
                        .find(|m| m.key == key)
                        .map(|m| {
                            ChartPoint::new(i as f32, m.value as f32)
                                .with_label(s.short_date.as_str())
                        })
                })
                .collect();
            if !pts.is_empty() {
                spec = spec.series(ChartSeries::new(label, slot).points(pts));
            }
        }
        return spec;
    }

    let metrics = latest_deterministic_metrics(&ds);
    let pairs: [(&str, &str); 4] = [
        ("Empty F0", "runtime::nv02_wire/frame0_empty_bytes"),
        ("Patch 10", "runtime::nv02_wire/rows_1000_patch_10_bytes"),
        ("100 Rows", "runtime::nv02_wire/rows_100_init_bytes"),
        ("1k Rows", "runtime::nv02_wire/rows_1000_init_bytes"),
    ];
    let mut labels = Vec::new();
    let mut pts = Vec::new();
    for (short, key) in pairs {
        if let Some(m) = metrics.iter().find(|m| m.key == key) {
            pts.push(ChartPoint::new(labels.len() as f32, m.value as f32).with_label(short));
            labels.push(short.to_owned());
        }
    }
    let budget = wasm_budget_summary_for(&ds);
    ChartSpec::bar()
        .show_axes(true)
        .show_grid(true)
        .show_legend(false)
        .y_scale(AxisScale::Log10)
        .y_format(AxisFormat::Bytes)
        .x_labels(labels)
        .series(ChartSeries::new("Wire Bytes", ChartColorSlot::Series3).points(pts))
        .reference_line(
            ChartReferenceLine::y_threshold(
                budget.budget_kib * 1024.0,
                format!("{:.0} KiB", budget.budget_kib),
            )
            .color_slot(ChartColorSlot::Threshold),
        )
}
