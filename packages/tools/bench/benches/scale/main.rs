//! End-to-end 10k/100k-node scale, allocation, and p50/p95/p99 input-to-frame latency
//! benchmarks establishing baselines for Phase 1 optimization slices:
//! - `runtime_hit`: 10k/100k-node paint mutation + publish (`SurfaceRuntime` with semantic tokens
//!   & `FrameTickHook`) + `LaidOutScene::hit_test_where_with_transform` with scroll/transform
//!   overrides, plus steady-state `NvSceneView` publish / read.
//! - `list_layout`: 10k-node keyed `For` reconciliation (single update, insert/remove, swap) and
//!   10k-node localized layout mutations inside `ContainerType::Size` containers.
//! - `skia_e2e`: Skia offscreen incremental 1-node repaint on 1k/4k UI boxes and deterministic
//!   p50/p95/p99 input-to-frame latency + `CountingAlloc` steady-state allocation report.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
nativeview_test_support::install_counting_allocator!();

#[cfg(not(target_arch = "wasm32"))]
mod list_layout;
#[cfg(not(target_arch = "wasm32"))]
mod runtime_hit;
#[cfg(not(target_arch = "wasm32"))]
mod skia_e2e;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct LatencyRow {
    pub label: &'static str,
    pub samples: usize,
    pub p50_us: f64,
    pub p95_us: f64,
    pub p99_us: f64,
    pub allocs_per_frame: f64,
    pub bytes_per_frame: f64,
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn percentile_us(sorted_us: &[f64], p: f64) -> f64 {
    assert!(!sorted_us.is_empty(), "percentile requires at least one sample");
    let rank = ((sorted_us.len() as f64 - 1.0) * p).round() as usize;
    sorted_us[rank.min(sorted_us.len() - 1)]
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn measure_latency_and_allocs(
    label: &'static str,
    warmup: usize,
    samples: usize,
    alloc_frames: usize,
    mut step: impl FnMut(usize),
) -> LatencyRow {
    use std::hint::black_box;
    use std::time::Instant;
    use nativeview_test_support::measure_allocs;

    for i in 0..warmup {
        black_box(step(black_box(i)));
    }

    let mut durations_us = Vec::with_capacity(samples);
    for i in 0..samples {
        let t0 = Instant::now();
        black_box(step(black_box(warmup + i)));
        durations_us.push(t0.elapsed().as_secs_f64() * 1_000_000.0);
    }
    durations_us.sort_by(|a, b| a.total_cmp(b));

    let (_, stats) = measure_allocs(|| {
        for i in 0..alloc_frames {
            black_box(step(black_box(warmup + samples + i)));
        }
    });

    LatencyRow {
        label,
        samples,
        p50_us: percentile_us(&durations_us, 0.50),
        p95_us: percentile_us(&durations_us, 0.95),
        p99_us: percentile_us(&durations_us, 0.99),
        allocs_per_frame: stats.allocs as f64 / alloc_frames as f64,
        bytes_per_frame: stats.bytes as f64 / alloc_frames as f64,
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn print_latency_report() {
    let mut rows = Vec::new();
    rows.extend(skia_e2e::collect_e2e_latency_rows());
    rows.push(runtime_hit::measure_10k_publish_and_hit_latency());

    eprintln!("\n=== E2E Scale Latency & Allocation Report ===");
    eprintln!(
        "| {:<46} | {:>7} | {:>9} | {:>9} | {:>9} | {:>10} | {:>11} |",
        "Scenario", "Samples", "p50 (us)", "p95 (us)", "p99 (us)", "Allocs/fr", "Bytes/fr"
    );
    eprintln!(
        "|{:-<48}|{:->9}|{:->11}|{:->11}|{:->11}|{:->12}|{:->13}|",
        "", "", "", "", "", "", ""
    );
    for r in &rows {
        eprintln!(
            "| {:<46} | {:>7} | {:>9.1} | {:>9.1} | {:>9.1} | {:>10.2} | {:>11.1} |",
            r.label,
            r.samples,
            r.p50_us,
            r.p95_us,
            r.p99_us,
            r.allocs_per_frame,
            r.bytes_per_frame,
        );
    }
    eprintln!();
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use criterion::criterion_group;

    criterion_group!(
        benches,
        super::runtime_hit::bench_runtime_and_hit,
        super::list_layout::bench_list_and_layout,
        super::skia_e2e::bench_skia_and_e2e
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    nativeview_tables::tables::register_core_tables();
    nativeview_test_support::assert_counts_only_this_thread();
    if !std::env::args().any(|arg| arg == "--list") {
        print_latency_report();
    }
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
