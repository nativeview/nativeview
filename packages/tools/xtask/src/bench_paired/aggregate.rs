//! Counterbalanced A/B/B/A block aggregation, strict metric completeness guards, and
//! multi-metric Bonferroni family analysis.

use super::BenchPairedArgs;
use super::metrics::TrialSample;
use super::perf::PerfCounterStatus;
use super::report::BlockSummary;
use super::schedule::BenchSide;
use super::stats::{
    MetricAnalysis, MetricDirection, MetricUnit, PairedMetricInput, StatsConfig,
    analyze_paired_metric, min_bootstrap_resamples,
};

/// Result of analyzing all active metric families across measured blocks.
#[derive(Debug, Clone, PartialEq)]
pub struct AnalyzedFamily {
    pub metrics: Vec<MetricAnalysis>,
    pub family_size: usize,
    pub effective_bootstrap_resamples: usize,
}

/// Collapses each 4-slot A/B/B/A (or B/A/A/B) measured block into one drift-cancelled pair
/// `(mean(A1, A2), mean(B1, B2))` per metric.
pub fn aggregate_measured_blocks(
    trials: &[TrialSample],
    expected_blocks: usize,
) -> Result<Vec<BlockSummary>, String> {
    let mut blocks = Vec::with_capacity(expected_blocks);
    for block_idx in 0..expected_blocks {
        let mut a_runs: Vec<&TrialSample> = Vec::with_capacity(2);
        let mut b_runs: Vec<&TrialSample> = Vec::with_capacity(2);
        let mut orientation = None;

        for t in trials
            .iter()
            .filter(|t| !t.is_warmup && t.block_index == block_idx)
        {
            orientation = Some(t.orientation);
            match t.variant {
                BenchSide::A => a_runs.push(t),
                BenchSide::B => b_runs.push(t),
            }
        }
        if a_runs.len() != 2 || b_runs.len() != 2 {
            return Err(format!(
                "measured block {block_idx} expected 2 A and 2 B trials, got {} A and {} B",
                a_runs.len(),
                b_runs.len()
            ));
        }
        let Some(orient) = orientation else {
            return Err(format!("measured block {block_idx} missing orientation"));
        };

        blocks.push(BlockSummary {
            block_index: block_idx,
            orientation: orient,
            wall_time_ns_a: mean_two_u64(a_runs[0].wall_time_ns, a_runs[1].wall_time_ns),
            wall_time_ns_b: mean_two_u64(b_runs[0].wall_time_ns, b_runs[1].wall_time_ns),
            hw_instructions_a: mean_opt_u64(a_runs[0].hw_instructions, a_runs[1].hw_instructions),
            hw_instructions_b: mean_opt_u64(b_runs[0].hw_instructions, b_runs[1].hw_instructions),
            hw_cycles_a: mean_opt_u64(a_runs[0].hw_cycles, a_runs[1].hw_cycles),
            hw_cycles_b: mean_opt_u64(b_runs[0].hw_cycles, b_runs[1].hw_cycles),
            peak_rss_bytes_a: mean_opt_u64(a_runs[0].peak_rss_bytes, a_runs[1].peak_rss_bytes),
            peak_rss_bytes_b: mean_opt_u64(b_runs[0].peak_rss_bytes, b_runs[1].peak_rss_bytes),
            frame_p95_ns_a: mean_opt_f64(
                a_runs[0].frame_jank.as_ref().map(|j| j.p95_ns),
                a_runs[1].frame_jank.as_ref().map(|j| j.p95_ns),
            ),
            frame_p95_ns_b: mean_opt_f64(
                b_runs[0].frame_jank.as_ref().map(|j| j.p95_ns),
                b_runs[1].frame_jank.as_ref().map(|j| j.p95_ns),
            ),
            frame_p99_ns_a: mean_opt_f64(
                a_runs[0].frame_jank.as_ref().map(|j| j.p99_ns),
                a_runs[1].frame_jank.as_ref().map(|j| j.p99_ns),
            ),
            frame_p99_ns_b: mean_opt_f64(
                b_runs[0].frame_jank.as_ref().map(|j| j.p99_ns),
                b_runs[1].frame_jank.as_ref().map(|j| j.p99_ns),
            ),
            jank_60hz_count_a: mean_opt_u64(
                a_runs[0].frame_jank.as_ref().map(|j| j.jank_60hz_count),
                a_runs[1].frame_jank.as_ref().map(|j| j.jank_60hz_count),
            ),
            jank_60hz_count_b: mean_opt_u64(
                b_runs[0].frame_jank.as_ref().map(|j| j.jank_60hz_count),
                b_runs[1].frame_jank.as_ref().map(|j| j.jank_60hz_count),
            ),
            jank_120hz_count_a: mean_opt_u64(
                a_runs[0].frame_jank.as_ref().map(|j| j.jank_120hz_count),
                a_runs[1].frame_jank.as_ref().map(|j| j.jank_120hz_count),
            ),
            jank_120hz_count_b: mean_opt_u64(
                b_runs[0].frame_jank.as_ref().map(|j| j.jank_120hz_count),
                b_runs[1].frame_jank.as_ref().map(|j| j.jank_120hz_count),
            ),
        });
    }
    Ok(blocks)
}

/// Ensures enabled hardware counters or partially reported optional metrics are never silently
/// omitted from the Bonferroni family.
pub fn validate_metric_completeness(
    trials: &[TrialSample],
    perf_status: &PerfCounterStatus,
) -> Result<(), String> {
    let measured: Vec<&TrialSample> = trials.iter().filter(|t| !t.is_warmup).collect();
    if measured.is_empty() {
        return Err("no measured trials were recorded".to_owned());
    }

    let check_no_partial_dropout = |name: &str, has_value: fn(&TrialSample) -> bool| -> Result<bool, String> {
        let present = measured.iter().filter(|t| has_value(t)).count();
        if present == 0 {
            return Ok(false);
        }
        if present < measured.len() {
            let missing_runs: Vec<String> = measured
                .iter()
                .filter(|t| !has_value(t))
                .take(5)
                .map(|t| format!("#{}", t.run_index))
                .collect();
            return Err(format!(
                "metric `{name}` was present in {present}/{} measured trials (missing in {}); refusing to silently drop `{name}` from Bonferroni analysis",
                measured.len(),
                missing_runs.join(", ")
            ));
        }
        Ok(true)
    };

    let has_instr = check_no_partial_dropout("hw_instructions", |t| t.hw_instructions.is_some())?;
    let has_cycles = check_no_partial_dropout("hw_cycles", |t| t.hw_cycles.is_some())?;
    let _ = check_no_partial_dropout("frame_jank", |t| t.frame_jank.is_some())?;

    if matches!(perf_status, PerfCounterStatus::Enabled { .. }) && (!has_instr || !has_cycles) {
        let missing = if !has_instr && !has_cycles {
            "`hw_instructions` and `hw_cycles`"
        } else if !has_instr {
            "`hw_instructions`"
        } else {
            "`hw_cycles`"
        };
        return Err(format!(
            "hardware perf counters were enabled but {missing} produced zero complete measured readings (possible PMU multiplexing starvation or read failure); refusing to silently drop hardware counters from Bonferroni analysis (re-run or pass --no-perf)"
        ));
    }

    Ok(())
}

/// Runs multi-metric paired analysis over counterbalanced blocks with exact Hodges-Lehmann and
/// Bonferroni family-wise bootstrap confidence intervals.
pub fn analyze_blocks(
    blocks: &[BlockSummary],
    trials: &[TrialSample],
    perf_status: &PerfCounterStatus,
    args: &BenchPairedArgs,
) -> Result<AnalyzedFamily, String> {
    validate_metric_completeness(trials, perf_status)?;

    let mut series = Vec::new();
    if let Some(pairs) = collect_opt_pairs(blocks, |b| (b.hw_instructions_a, b.hw_instructions_b)) {
        series.push(MetricSeries {
            id: "hw_instructions",
            label: "HW Instructions",
            unit: MetricUnit::Instructions,
            direction: MetricDirection::LowerIsBetter,
            pairs,
        });
    }
    if let Some(pairs) = collect_opt_pairs(blocks, |b| (b.hw_cycles_a, b.hw_cycles_b)) {
        series.push(MetricSeries {
            id: "hw_cycles",
            label: "HW CPU Cycles",
            unit: MetricUnit::Cycles,
            direction: MetricDirection::LowerIsBetter,
            pairs,
        });
    }

    series.push(MetricSeries {
        id: "wall_time_ns",
        label: "Wall Time",
        unit: MetricUnit::Ns,
        direction: MetricDirection::LowerIsBetter,
        pairs: blocks
            .iter()
            .map(|b| (b.wall_time_ns_a, b.wall_time_ns_b))
            .collect(),
    });

    if let Some(pairs) = collect_opt_pairs(blocks, |b| (b.peak_rss_bytes_a, b.peak_rss_bytes_b)) {
        series.push(MetricSeries {
            id: "peak_rss_bytes",
            label: "Peak RSS",
            unit: MetricUnit::Bytes,
            direction: MetricDirection::LowerIsBetter,
            pairs,
        });
    }
    if let Some(pairs) = collect_opt_pairs(blocks, |b| (b.frame_p95_ns_a, b.frame_p95_ns_b)) {
        series.push(MetricSeries {
            id: "frame_p95_ns",
            label: "Frame p95",
            unit: MetricUnit::Ns,
            direction: MetricDirection::LowerIsBetter,
            pairs,
        });
    }
    if let Some(pairs) = collect_opt_pairs(blocks, |b| (b.frame_p99_ns_a, b.frame_p99_ns_b)) {
        series.push(MetricSeries {
            id: "frame_p99_ns",
            label: "Frame p99",
            unit: MetricUnit::Ns,
            direction: MetricDirection::LowerIsBetter,
            pairs,
        });
    }
    if let Some(pairs) = collect_opt_pairs(blocks, |b| (b.jank_60hz_count_a, b.jank_60hz_count_b)) {
        series.push(MetricSeries {
            id: "jank_60hz_count",
            label: "Jank (>16.67ms)",
            unit: MetricUnit::Count,
            direction: MetricDirection::LowerIsBetter,
            pairs,
        });
    }
    if let Some(pairs) =
        collect_opt_pairs(blocks, |b| (b.jank_120hz_count_a, b.jank_120hz_count_b))
    {
        series.push(MetricSeries {
            id: "jank_120hz_count",
            label: "Jank (>8.33ms)",
            unit: MetricUnit::Count,
            direction: MetricDirection::LowerIsBetter,
            pairs,
        });
    }

    let family_size = series.len().max(1);
    let min_resamples = min_bootstrap_resamples(args.alpha, family_size);
    let effective_bootstrap_resamples = args.bootstrap_resamples.max(min_resamples);

    let stats_cfg = StatsConfig {
        alpha: args.alpha,
        family_size,
        bootstrap_resamples: effective_bootstrap_resamples,
        seed: args.seed,
        min_blocks: args.min_blocks,
        min_effect_pct: args.min_effect_pct,
    };

    let mut metrics = Vec::with_capacity(series.len());
    for item in &series {
        metrics.push(analyze_paired_metric(
            &PairedMetricInput {
                id: item.id,
                label: item.label,
                unit: item.unit,
                direction: item.direction,
                pairs: &item.pairs,
            },
            &stats_cfg,
        )?);
    }

    Ok(AnalyzedFamily {
        metrics,
        family_size,
        effective_bootstrap_resamples,
    })
}

struct MetricSeries {
    id: &'static str,
    label: &'static str,
    unit: MetricUnit,
    direction: MetricDirection,
    pairs: Vec<(f64, f64)>,
}

fn mean_two_u64(x: u64, y: u64) -> f64 {
    0.5 * (x as f64 + y as f64)
}

fn mean_opt_u64(x: Option<u64>, y: Option<u64>) -> Option<f64> {
    match (x, y) {
        (Some(a), Some(b)) => Some(mean_two_u64(a, b)),
        _ => None,
    }
}

fn mean_opt_f64(x: Option<f64>, y: Option<f64>) -> Option<f64> {
    match (x, y) {
        (Some(a), Some(b)) => Some(0.5 * (a + b)),
        _ => None,
    }
}

fn collect_opt_pairs(
    blocks: &[BlockSummary],
    extract: impl Fn(&BlockSummary) -> (Option<f64>, Option<f64>),
) -> Option<Vec<(f64, f64)>> {
    let mut pairs = Vec::with_capacity(blocks.len());
    for b in blocks {
        match extract(b) {
            (Some(a), Some(c)) => pairs.push((a, c)),
            _ => return None,
        }
    }
    (!pairs.is_empty()).then_some(pairs)
}
