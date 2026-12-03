//! Live verified benchmark data embedded from `benchmarks/baseline.json` and
//! `benchmarks/history.jsonl` at compile time plus `nve-charts` `ChartSpec` builders.

use nve_charts::{
    AxisFormat, AxisScale, ChartColorSlot, ChartPoint, ChartReferenceLine, ChartSeries, ChartSpec,
};

include!(concat!(
    env!("OUT_DIR"),
    "/embedded_benchmarks.generated.rs"
));

/// WASM release Brotli budget target in KiB (`350 KB` ceiling).
pub const WASM_BROTLI_BUDGET_KB: f32 = 350.0;
/// Verified Studio WASM gzip size in KiB (`hosts/web-shell/build.sh` `wasm-release` + `wasm-opt -Oz`).
pub const STUDIO_WASM_GZIP_KIB: f32 = 285.8;
/// Studio WASM Brotli budget ceiling from `packages/tools/bench/src/wasm_bundle_size.rs` (316,416 B).
pub const STUDIO_BROTLI_BUDGET_KB: f32 = 316.4;
/// Kitchen Sink WASM Brotli budget ceiling from `packages/tools/bench/src/wasm_bundle_size.rs` (315,392 B).
pub const KITCHEN_SINK_BROTLI_BUDGET_KB: f32 = 315.4;

/// Benchmark family filter categories covering every live `rust::*` and `cxx::*` entry.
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
            Self::Backends => "Backends & Dioxus",
            Self::LayoutInterop => "Layout & Interop",
        }
    }

    pub const fn color_slot(self) -> ChartColorSlot {
        match self {
            Self::All | Self::AbiWire => ChartColorSlot::Series0,
            Self::CxxScene => ChartColorSlot::Series4,
            Self::Backends => ChartColorSlot::Series1,
            Self::LayoutInterop => ChartColorSlot::Series3,
        }
    }
}

/// Classifies any baseline metric key into its [`BenchCategory`].
pub fn classify_metric(entry: &EmbeddedBaselineEntry) -> BenchCategory {
    if entry.key.starts_with("cxx::") {
        BenchCategory::CxxScene
    } else if entry.suite == "abi" {
        BenchCategory::AbiWire
    } else if matches!(entry.suite, "backend_web" | "backend_skia" | "dioxus") {
        BenchCategory::Backends
    } else {
        BenchCategory::LayoutInterop
    }
}

/// Curated cross-layer hot-path subset displayed in the primary comparison bar chart when
/// viewing `All` (when a specific category is selected, all metrics in that category are shown).
pub const HOT_PATH_KEYS: &[(&str, &str)] = &[
    ("get_iface", "rust::abi/nve_get_interface/lookup_interface"),
    ("cxx:dirty", "cxx::scene_read_dirty_10_of_1000"),
    ("Value FFI", "rust::abi/value/value_direct_ffi_read"),
    ("Gesture", "rust::interop/gesture_arbitration/nested_scroll_sequence"),
    ("Dioxus", "rust::dioxus/incremental_state_update_diff"),
    ("DOM p10", "rust::backend_web/incremental_dom_patch_10_nodes"),
    ("cxx:1k", "cxx::scene_read_all_1000"),
    ("Hit 1k", "rust::backend_headless/hit_test/rows/1000"),
    ("EventRing", "rust::abi/event_ring/decode/256"),
    ("SSR 100", "rust::backend_web/render_html_100_rows"),
    ("NVE2 1k", "rust::abi/nve2_wire_encode/1000"),
    ("Taffy 1k", "rust::backend_headless/taffy_layout/initial_rows/1000"),
];

/// Looks up one baseline entry by exact key.
pub fn lookup_baseline(key: &str) -> Option<&'static EmbeddedBaselineEntry> {
    BASELINE_BENCHMARKS.iter().find(|e| e.key == key)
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

/// Short readable label for a metric key when plotted on a bar chart X-axis.
pub fn short_metric_label(entry: &EmbeddedBaselineEntry) -> String {
    if let Some(&(short, _)) = HOT_PATH_KEYS.iter().find(|&&(_, k)| k == entry.key) {
        return short.to_owned();
    }
    let tail = entry.name.rsplit('/').next().unwrap_or(entry.name);
    if tail.len() <= 14 {
        tail.to_owned()
    } else {
        format!("{}…", &tail[..13])
    }
}

/// Returns the bars to display in the hot-path comparison chart for `category`.
pub fn filtered_hot_bars(category: BenchCategory) -> Vec<(String, &'static EmbeddedBaselineEntry)> {
    if category == BenchCategory::All {
        HOT_PATH_KEYS
            .iter()
            .filter_map(|&(short, key)| lookup_baseline(key).map(|e| (short.to_owned(), e)))
            .collect()
    } else {
        BASELINE_BENCHMARKS
            .iter()
            .filter(|e| classify_metric(e) == category)
            .take(12)
            .map(|e| (short_metric_label(e), e))
            .collect()
    }
}

/// Builds the cross-layer hot-path latency `ChartSpec` (`Bar`, `DurationNs`, Linear or Log10).
pub fn build_hot_path_bar_spec(category: BenchCategory, log_scale: bool) -> ChartSpec {
    let bars = filtered_hot_bars(category);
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
pub fn latest_deterministic_metrics() -> &'static [EmbeddedBenchHistoryMetric] {
    BENCH_HISTORY_SNAPSHOTS
        .iter()
        .rev()
        .find(|s| s.kind == "deterministic")
        .map_or(&[], |s| s.metrics)
}

/// Builds the machine-scoped wall-clock trend `ChartSpec` strictly filtered to
/// `BASELINE_MACHINE_ID` and `kind == "wall_clock"` (explicit Y-axis + clean short dates).
pub fn build_wall_clock_trend_spec(log_scale: bool) -> ChartSpec {
    let snaps: Vec<&EmbeddedBenchHistorySnapshot> = BENCH_HISTORY_SNAPSHOTS
        .iter()
        .filter(|s| s.kind == "wall_clock" && s.machine_id == BASELINE_MACHINE_ID)
        .collect();
    let x_labels: Vec<String> = snaps.iter().map(|s| s.short_date.to_owned()).collect();
    let tracked: [(&str, &str, ChartColorSlot); 3] = [
        ("C++ all 1k", "cxx::scene_read_all_1000", ChartColorSlot::Series4),
        ("SSR 100 rows", "rust::backend_web/render_html_100_rows", ChartColorSlot::Series1),
        ("NVE2 enc 1k", "rust::abi/nve2_wire_encode/1000", ChartColorSlot::Series0),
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
                    .map(|m| ChartPoint::new(i as f32, m.value as f32).with_label(s.short_date))
            })
            .collect();
        if !pts.is_empty() {
            spec = spec.series(ChartSeries::new(label, slot).points(pts));
        }
    }
    spec
}

/// Builds the deterministic `NVE2` wire-size bar/trend `ChartSpec` strictly scoped to
/// `kind == "deterministic"` snapshots (`AxisFormat::Bytes`, explicit Y-axis + clean dates).
pub fn build_deterministic_spec() -> ChartSpec {
    let snaps: Vec<&EmbeddedBenchHistorySnapshot> = BENCH_HISTORY_SNAPSHOTS
        .iter()
        .filter(|s| s.kind == "deterministic")
        .collect();
    if snaps.len() >= 2 {
        let x_labels: Vec<String> = snaps.iter().map(|s| s.short_date.to_owned()).collect();
        let mut spec = ChartSpec::line()
            .show_axes(true)
            .show_grid(true)
            .show_legend(true)
            .y_format(AxisFormat::Bytes)
            .y_bounds(Some(0.0), None)
            .x_labels(x_labels);
        for (label, key, slot) in [
            ("1k Init", "runtime::nve2_wire/rows_1000_init_bytes", ChartColorSlot::Series0),
            ("100 Init", "runtime::nve2_wire/rows_100_init_bytes", ChartColorSlot::Series1),
            ("Patch 10", "runtime::nve2_wire/rows_1000_patch_10_bytes", ChartColorSlot::Series3),
        ] {
            let pts: Vec<ChartPoint> = snaps
                .iter()
                .enumerate()
                .filter_map(|(i, s)| {
                    s.metrics
                        .iter()
                        .find(|m| m.key == key)
                        .map(|m| ChartPoint::new(i as f32, m.value as f32).with_label(s.short_date))
                })
                .collect();
            if !pts.is_empty() {
                spec = spec.series(ChartSeries::new(label, slot).points(pts));
            }
        }
        return spec;
    }

    // With 1 deterministic snapshot recorded so far, show the exact byte breakdown cleanly on
    // a log10 bar chart with explicit Y-axis byte labels and a 350 KB reference line.
    let metrics = latest_deterministic_metrics();
    let pairs: [(&str, &str); 4] = [
        ("Empty F0", "runtime::nve2_wire/frame0_empty_bytes"),
        ("Patch 10", "runtime::nve2_wire/rows_1000_patch_10_bytes"),
        ("100 Rows", "runtime::nve2_wire/rows_100_init_bytes"),
        ("1k Rows", "runtime::nve2_wire/rows_1000_init_bytes"),
    ];
    let mut labels = Vec::new();
    let mut pts = Vec::new();
    for (short, key) in pairs {
        if let Some(m) = metrics.iter().find(|m| m.key == key) {
            pts.push(ChartPoint::new(labels.len() as f32, m.value as f32).with_label(short));
            labels.push(short.to_owned());
        }
    }
    ChartSpec::bar()
        .show_axes(true)
        .show_grid(true)
        .show_legend(false)
        .y_scale(AxisScale::Log10)
        .y_format(AxisFormat::Bytes)
        .x_labels(labels)
        .series(ChartSeries::new("Wire Bytes", ChartColorSlot::Series3).points(pts))
        .reference_line(
            ChartReferenceLine::y_threshold(WASM_BROTLI_BUDGET_KB * 1024.0, "350 KB")
                .color_slot(ChartColorSlot::Threshold),
        )
}
