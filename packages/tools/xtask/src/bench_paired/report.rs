//! Machine-readable JSON report model, crisp Markdown summary table, and console renderer
//! for alternating A/B/B/A paired release benchmarks.

use std::fmt::Write as _;
use std::time::{SystemTime, UNIX_EPOCH};

use nativeview_bench_schema::MachineInfo;
use serde::{Deserialize, Serialize};

use super::metrics::TrialSample;
use super::perf::PerfCounterStatus;
use super::schedule::{BlockOrientation, ScheduledTrial, BenchSide};
use super::stats::{ConfidenceInterval, MetricAnalysis, MetricUnit, Verdict};

/// Schema version for [`PairedBenchReport`] JSON output.
pub const PAIRED_REPORT_SCHEMA_VERSION: u32 = 1;

/// Configuration summary embedded in reports and dry-run plans.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PairedBenchConfigSummary {
    pub label_a: String,
    pub label_b: String,
    pub cmd_a: String,
    pub cmd_b: String,
    pub blocks: usize,
    pub warmup_blocks: usize,
    pub randomize_blocks: bool,
    pub seed: u64,
    pub alpha: f64,
    pub bonferroni_alpha: f64,
    pub family_size: usize,
    pub bootstrap_resamples: usize,
    pub min_blocks: usize,
    pub min_effect_pct: f64,
    #[serde(default)]
    pub timeout_secs: f64,
    pub jank_60hz_ms: f64,
    pub jank_120hz_ms: f64,
}

/// Counterbalanced block-level paired averages (`(A1 + A2) / 2` vs `(B1 + B2) / 2`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlockSummary {
    pub block_index: usize,
    pub orientation: BlockOrientation,
    pub wall_time_ns_a: f64,
    pub wall_time_ns_b: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hw_instructions_a: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hw_instructions_b: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hw_cycles_a: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hw_cycles_b: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak_rss_bytes_a: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak_rss_bytes_b: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_p95_ns_a: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_p95_ns_b: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_p99_ns_a: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_p99_ns_b: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jank_60hz_count_a: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jank_60hz_count_b: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jank_120hz_count_a: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jank_120hz_count_b: Option<f64>,
}

/// Complete JSON-serializable paired release benchmark report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PairedBenchReport {
    pub schema_version: u32,
    pub verdict: Verdict,
    pub generated_at: String,
    pub machine: MachineInfo,
    pub config: PairedBenchConfigSummary,
    pub perf_counters: PerfCounterStatus,
    pub metrics: Vec<MetricAnalysis>,
    pub blocks: Vec<BlockSummary>,
    pub trials: Vec<TrialSample>,
}

/// Dry-run plan emitted when `--dry-run` is passed (zero child binaries executed).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DryRunPlan {
    pub schema_version: u32,
    pub dry_run: bool,
    pub generated_at: String,
    pub machine: MachineInfo,
    pub config: PairedBenchConfigSummary,
    pub perf_counters: PerfCounterStatus,
    pub total_runs: usize,
    pub warmup_runs: usize,
    pub measured_runs: usize,
    pub schedule: Vec<ScheduledTrial>,
}

/// Returns the current UTC timestamp in ISO-8601 format (`YYYY-MM-DDTHH:MM:SSZ`).
pub fn now_utc_iso8601() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format_unix_secs_utc(secs)
}

/// Converts Unix epoch seconds to ISO-8601 UTC string using Howard Hinnant's civil-from-days.
pub fn format_unix_secs_utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };

    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Renders a crisp GitHub-Flavored Markdown summary table suitable for PR comments and CI logs.
pub fn render_markdown(report: &PairedBenchReport) -> String {
    let mut out = String::with_capacity(2048);
    let badge = match report.verdict {
        Verdict::Improved => "IMPROVED",
        Verdict::Regressed => "REGRESSED",
        Verdict::Inconclusive => "INCONCLUSIVE",
    };

    let _ = writeln!(out, "## Paired Release Benchmark — `{badge}`\n");
    let _ = writeln!(
        out,
        "- **Comparison:** {} (A) vs {} (B)",
        format_md_code_span(&report.config.label_a),
        format_md_code_span(&report.config.label_b)
    );
    let _ = writeln!(
        out,
        "- **Design:** {} measured × 4-slot A/B/B/A blocks ({} warmup blocks, randomize={}, seed=`0x{:x}`)",
        report.config.blocks,
        report.config.warmup_blocks,
        report.config.randomize_blocks,
        report.config.seed
    );
    let _ = writeln!(
        out,
        "- **Inference:** Hodges-Lehmann paired Δ, {} bootstrap resamples, family-wise α={:.4} → Bonferroni α/m={:.5} (m={}, CI={:.2}%)",
        report.config.bootstrap_resamples,
        report.config.alpha,
        report.config.bonferroni_alpha,
        report.config.family_size,
        (1.0 - report.config.bonferroni_alpha) * 100.0
    );
    let _ = writeln!(
        out,
        "- **Machine:** {}",
        format_md_code_span(&report.machine.display_label())
    );
    let _ = writeln!(
        out,
        "- **Hardware Counters:** {}\n",
        escape_md_inline(&report.perf_counters.summary())
    );

    let _ = writeln!(
        out,
        "| Metric | {} (A) | {} (B) | HL Δ (B − A) | Ratio (B/A) | Bonferroni CI (Δ) | Verdict |",
        escape_md_cell(&report.config.label_a),
        escape_md_cell(&report.config.label_b)
    );
    let _ = writeln!(out, "| :--- | ---: | ---: | ---: | ---: | ---: | :--- |");

    for m in &report.metrics {
        let a_str = format_value(m.baseline_median, m.unit);
        let b_str = format_value(m.candidate_median, m.unit);
        let diff_str = format_signed_value(m.hodges_lehmann_diff, m.unit);
        let ratio_str = format_ratio(m.paired_median_ratio, m.pct_change);
        let ci_str = format_ci(m.bonferroni_diff_ci, m.unit);
        let verdict_str = match &m.note {
            Some(note) => format!("`{}` ({})", m.verdict.label(), escape_md_cell(note)),
            None => format!("`{}`", m.verdict.label()),
        };
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} | {} |",
            escape_md_cell(&m.label),
            a_str,
            b_str,
            diff_str,
            ratio_str,
            ci_str,
            verdict_str
        );
    }

    out
}

/// Renders a clean plain-text terminal summary.
pub fn render_console(report: &PairedBenchReport) -> String {
    let mut out = String::with_capacity(2048);
    let _ = writeln!(
        out,
        "Paired Release Benchmark [{}] — {} (A) vs {} (B)",
        report.verdict.label(),
        report.config.label_a,
        report.config.label_b
    );
    let _ = writeln!(
        out,
        "  machine: {} | blocks: {} (+{} warmup) | randomize: {} | seed: 0x{:x}",
        report.machine.display_label(),
        report.config.blocks,
        report.config.warmup_blocks,
        report.config.randomize_blocks,
        report.config.seed
    );
    let _ = writeln!(out, "  perf:    {}", report.perf_counters.summary());
    let _ = writeln!(
        out,
        "  stats:   Bonferroni CI {:.2}% (α={:.4}, m={}, {} bootstrap resamples)\n",
        (1.0 - report.config.bonferroni_alpha) * 100.0,
        report.config.alpha,
        report.config.family_size,
        report.config.bootstrap_resamples
    );

    let _ = writeln!(
        out,
        "  {:<22} {:>12} {:>12} {:>14} {:>16} {:>26}  Verdict",
        "Metric", "Baseline(A)", "Cand(B)", "HL Δ(B-A)", "Ratio(B/A)", "Bonferroni CI(Δ)"
    );
    let _ = writeln!(out, "  {}", "-".repeat(118));
    for m in &report.metrics {
        let _ = writeln!(
            out,
            "  {:<22} {:>12} {:>12} {:>14} {:>16} {:>26}  {}",
            m.label,
            format_value(m.baseline_median, m.unit),
            format_value(m.candidate_median, m.unit),
            format_signed_value(m.hodges_lehmann_diff, m.unit),
            format_ratio(m.paired_median_ratio, m.pct_change),
            format_ci(m.bonferroni_diff_ci, m.unit),
            m.verdict.label(),
        );
    }
    out
}

/// Renders a dry-run schedule summary in Markdown.
pub fn render_dry_run_markdown(plan: &DryRunPlan) -> String {
    let mut out = String::with_capacity(1024);
    let _ = writeln!(out, "## Paired Release Benchmark — `DRY-RUN`\n");
    let _ = writeln!(
        out,
        "- **A ({}):** {}",
        format_md_code_span(&plan.config.label_a),
        format_md_code_span(&plan.config.cmd_a)
    );
    let _ = writeln!(
        out,
        "- **B ({}):** {}",
        format_md_code_span(&plan.config.label_b),
        format_md_code_span(&plan.config.cmd_b)
    );
    let _ = writeln!(
        out,
        "- **Schedule:** {} total runs ({} warmup, {} measured across {} blocks, randomize={}, seed=`0x{:x}`)",
        plan.total_runs,
        plan.warmup_runs,
        plan.measured_runs,
        plan.config.blocks,
        plan.config.randomize_blocks,
        plan.config.seed
    );
    let _ = writeln!(
        out,
        "- **Machine:** {}",
        format_md_code_span(&plan.machine.display_label())
    );
    let _ = writeln!(
        out,
        "- **Hardware Counters:** {}\n",
        escape_md_inline(&plan.perf_counters.summary())
    );
    let seq = format_schedule_order(&plan.schedule);
    let _ = writeln!(out, "Order (`a/b` = warmup, `A/B` = measured): `{seq}`");
    out
}

/// Renders a dry-run schedule summary for terminal output.
pub fn render_dry_run_console(plan: &DryRunPlan) -> String {
    let mut out = String::with_capacity(1024);
    let _ = writeln!(
        out,
        "Paired Release Benchmark [DRY-RUN] — {} (A) vs {} (B)",
        plan.config.label_a, plan.config.label_b
    );
    let _ = writeln!(out, "  A: {}", plan.config.cmd_a);
    let _ = writeln!(out, "  B: {}", plan.config.cmd_b);
    let _ = writeln!(
        out,
        "  runs: {} total ({} warmup, {} measured across {} blocks, randomize={}, seed=0x{:x})",
        plan.total_runs,
        plan.warmup_runs,
        plan.measured_runs,
        plan.config.blocks,
        plan.config.randomize_blocks,
        plan.config.seed
    );
    let _ = writeln!(out, "  perf: {}", plan.perf_counters.summary());
    let order = format_schedule_order(&plan.schedule);
    let _ = writeln!(out, "  order: {order}");
    out
}

fn format_schedule_order(schedule: &[ScheduledTrial]) -> String {
    let mut out = String::with_capacity(schedule.len().saturating_mul(2));
    for (idx, t) in schedule.iter().enumerate() {
        if idx > 0 {
            out.push(' ');
        }
        let ch = match (t.is_warmup, t.variant) {
            (true, BenchSide::A) => 'a',
            (true, BenchSide::B) => 'b',
            (false, BenchSide::A) => 'A',
            (false, BenchSide::B) => 'B',
        };
        out.push(ch);
    }
    out
}

/// Formats an unsigned metric magnitude cleanly according to its unit.
pub fn format_value(value: f64, unit: MetricUnit) -> String {
    let abs = value.abs();
    match unit {
        MetricUnit::Ns => {
            if abs >= 1_000_000_000.0 {
                format!("{:.3} s", value / 1_000_000_000.0)
            } else if abs >= 1_000_000.0 {
                format!("{:.3} ms", value / 1_000_000.0)
            } else if abs >= 1_000.0 {
                format!("{:.2} µs", value / 1_000.0)
            } else {
                format!("{value:.1} ns")
            }
        }
        MetricUnit::Bytes => {
            if abs >= 1024.0 * 1024.0 {
                format!("{:.2} MiB", value / (1024.0 * 1024.0))
            } else if abs >= 1024.0 {
                format!("{:.1} KiB", value / 1024.0)
            } else {
                format!("{value:.0} B")
            }
        }
        MetricUnit::Instructions | MetricUnit::Cycles => {
            if abs >= 1_000_000_000.0 {
                format!("{:.3} G", value / 1_000_000_000.0)
            } else if abs >= 1_000_000.0 {
                format!("{:.3} M", value / 1_000_000.0)
            } else if abs >= 1_000.0 {
                format!("{:.2} k", value / 1_000.0)
            } else {
                format!("{value:.0}")
            }
        }
        MetricUnit::Count => {
            if (value - value.round()).abs() < 1e-6 {
                format!("{value:.0}")
            } else {
                format!("{value:.2}")
            }
        }
    }
}

/// Formats a signed delta (`+` / `-`) using the metric unit.
pub fn format_signed_value(value: f64, unit: MetricUnit) -> String {
    if value > 0.0 {
        format!("+{}", format_value(value, unit))
    } else if value < 0.0 {
        format!("-{}", format_value(value.abs(), unit))
    } else {
        format_value(0.0, unit)
    }
}

fn format_ratio(ratio: Option<f64>, pct_change: Option<f64>) -> String {
    match (ratio, pct_change) {
        (Some(r), Some(pct)) => {
            let sign = if pct > 0.0 { "+" } else { "" };
            format!("{r:.4}× ({sign}{pct:.2}%)")
        }
        (Some(r), None) => format!("{r:.4}×"),
        _ => "n/a".to_owned(),
    }
}

fn format_ci(ci: ConfidenceInterval, unit: MetricUnit) -> String {
    format!(
        "[{}, {}]",
        format_signed_value(ci.low, unit),
        format_signed_value(ci.high, unit)
    )
}

/// Escapes Markdown table cell delimiters (`|`), backticks, and line breaks.
pub fn escape_md_cell(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '|' => out.push_str("\\|"),
            '`' => out.push_str("\\`"),
            '\r' | '\n' => out.push(' '),
            other => out.push(other),
        }
    }
    out
}

fn escape_md_inline(raw: &str) -> String {
    raw.replace(['\r', '\n'], " ")
}

/// Wraps arbitrary text in a CommonMark-safe inline code span using enough backticks to never
/// collide with backticks inside `raw`.
pub fn format_md_code_span(raw: &str) -> String {
    let clean = escape_md_inline(raw);
    let mut max_run = 0usize;
    let mut cur_run = 0usize;
    for ch in clean.chars() {
        if ch == '`' {
            cur_run += 1;
            max_run = max_run.max(cur_run);
        } else {
            cur_run = 0;
        }
    }
    let fence = "`".repeat(max_run + 1);
    let needs_space = clean.starts_with('`') || clean.ends_with('`');
    if needs_space {
        format!("{fence} {clean} {fence}")
    } else {
        format!("{fence}{clean}{fence}")
    }
}
