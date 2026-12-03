//! `machine_id`-safe benchmark comparison engine and Markdown / terminal report formatters.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::{
    BenchDirection, BenchSnapshot, BenchUnit, DEFAULT_IMPROVEMENT_PCT, DEFAULT_THRESHOLD_PCT,
    MachineInfo, SCHEMA_VERSION, SchemaError, SnapshotKind, metric_family, round_metric,
};

/// Options controlling [`compare_snapshots_with_options`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompareOptions {
    pub threshold_pct: f64,
    pub improvement_pct: f64,
    pub fail_on_missing: bool,
}

impl Default for CompareOptions {
    fn default() -> Self {
        Self {
            threshold_pct: DEFAULT_THRESHOLD_PCT,
            improvement_pct: DEFAULT_IMPROVEMENT_PCT,
            fail_on_missing: false,
        }
    }
}

/// Classification of a single metric row in a comparison report.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompareStatus {
    Ok,
    Improved,
    Regression,
    BudgetExceeded,
    New,
    Missing,
}

impl CompareStatus {
    pub const fn badge(self) -> &'static str {
        match self {
            Self::Ok => "OK",
            Self::Improved => "IMPROVED",
            Self::Regression => "REGRESSION",
            Self::BudgetExceeded => "OVER BUDGET",
            Self::New => "NEW",
            Self::Missing => "MISSING",
        }
    }
}

/// Overall comparison verdict.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompareVerdict {
    Pass,
    Regression,
    BudgetExceeded,
    MachineMismatch,
}

impl CompareVerdict {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pass => "PASS",
            Self::Regression => "FAIL (REGRESSION)",
            Self::BudgetExceeded => "FAIL (OVER BUDGET)",
            Self::MachineMismatch => "SKIPPED (MACHINE MISMATCH)",
        }
    }
}

/// Single metric comparison row.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CompareRow {
    pub key: String,
    pub family: String,
    pub group: String,
    pub name: String,
    pub unit: BenchUnit,
    pub direction: BenchDirection,
    pub baseline_value: Option<f64>,
    pub current_value: Option<f64>,
    pub delta_pct: Option<f64>,
    pub tolerance_pct: f64,
    pub budget: Option<f64>,
    pub status: CompareStatus,
}

/// Aggregated row counts in a [`ComparisonReport`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComparisonSummary {
    pub total: usize,
    pub compared: usize,
    pub ok: usize,
    pub improved: usize,
    pub regressions: usize,
    pub budget_exceeded: usize,
    pub new_metrics: usize,
    pub missing: usize,
    pub unbaselined_families: usize,
}

/// Complete machine-readable and human-renderable comparison report.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ComparisonReport {
    pub schema_version: u32,
    pub kind: SnapshotKind,
    pub verdict: CompareVerdict,
    pub machine_mismatch: bool,
    pub threshold_pct: f64,
    pub improvement_pct: f64,
    pub baseline_date: String,
    pub baseline_machine: MachineInfo,
    pub current_date: String,
    pub current_machine: MachineInfo,
    pub unbaselined_families: Vec<String>,
    pub summary: ComparisonSummary,
    pub rows: Vec<CompareRow>,
}

impl ComparisonReport {
    /// Returns `true` only when the verdict is [`CompareVerdict::Pass`].
    pub const fn passed(&self) -> bool {
        matches!(self.verdict, CompareVerdict::Pass)
    }

    /// Returns all rows classified as [`CompareStatus::Regression`] or
    /// [`CompareStatus::BudgetExceeded`].
    pub fn failures(&self) -> Vec<&CompareRow> {
        self.rows
            .iter()
            .filter(|r| matches!(r.status, CompareStatus::Regression | CompareStatus::BudgetExceeded))
            .collect()
    }
}

/// Compares `current` against `baseline` using default improvement/missing options.
///
/// Wall-clock snapshots with differing `machine.machine_id` values are NEVER numerically
/// compared; instead a report with [`CompareVerdict::MachineMismatch`] is returned.
pub fn compare_snapshots(
    baseline: &BenchSnapshot,
    current: &BenchSnapshot,
    threshold_pct: f64,
) -> Result<ComparisonReport, SchemaError> {
    compare_snapshots_with_options(
        baseline,
        current,
        CompareOptions {
            threshold_pct,
            ..CompareOptions::default()
        },
    )
}

/// Compares `current` against `baseline` with explicit [`CompareOptions`].
pub fn compare_snapshots_with_options(
    baseline: &BenchSnapshot,
    current: &BenchSnapshot,
    opts: CompareOptions,
) -> Result<ComparisonReport, SchemaError> {
    if !opts.threshold_pct.is_finite() || opts.threshold_pct < 0.0 {
        return Err(SchemaError(format!(
            "threshold_pct must be finite and non-negative, got {}",
            opts.threshold_pct
        )));
    }
    if !opts.improvement_pct.is_finite() || opts.improvement_pct < 0.0 {
        return Err(SchemaError(format!(
            "improvement_pct must be finite and non-negative, got {}",
            opts.improvement_pct
        )));
    }
    if baseline.kind != current.kind {
        return Err(SchemaError(format!(
            "cannot compare `{}` baseline against `{}` snapshot",
            baseline.kind, current.kind
        )));
    }

    if baseline.kind == SnapshotKind::WallClock
        && baseline.machine.machine_id != current.machine.machine_id
    {
        return Ok(ComparisonReport {
            schema_version: SCHEMA_VERSION,
            kind: baseline.kind,
            verdict: CompareVerdict::MachineMismatch,
            machine_mismatch: true,
            threshold_pct: round_metric(opts.threshold_pct),
            improvement_pct: round_metric(opts.improvement_pct),
            baseline_date: baseline.date.clone(),
            baseline_machine: baseline.machine.clone(),
            current_date: current.date.clone(),
            current_machine: current.machine.clone(),
            unbaselined_families: Vec::new(),
            summary: ComparisonSummary::default(),
            rows: Vec::new(),
        });
    }

    let mut all_keys = BTreeSet::new();
    for k in baseline.metrics.keys() {
        all_keys.insert(k.as_str());
    }
    for k in current.metrics.keys() {
        all_keys.insert(k.as_str());
    }

    let mut rows = Vec::with_capacity(all_keys.len());
    let mut summary = ComparisonSummary::default();
    let mut current_families = BTreeSet::new();
    let mut compared_families = BTreeSet::new();

    for key in all_keys {
        let family = metric_family(key).unwrap_or("unknown").to_owned();
        match (baseline.metrics.get(key), current.metrics.get(key)) {
            (Some(b), Some(c)) => {
                if b.unit != c.unit || b.direction != c.direction {
                    return Err(SchemaError(format!(
                        "metric `{key}` changed unit/direction: baseline ({}, {}) vs current ({}, {})",
                        b.unit, b.direction, c.unit, c.direction
                    )));
                }
                current_families.insert(family.clone());
                compared_families.insert(family.clone());

                let tol_pct = b.tolerance_pct.unwrap_or(opts.threshold_pct);
                let budget = c.budget.or(b.budget);
                let delta_pct = compute_delta_pct(b.value, c.value);
                let status = classify_metric(
                    c.value,
                    delta_pct,
                    tol_pct,
                    opts.improvement_pct,
                    c.direction,
                    budget,
                );

                summary.compared += 1;
                match status {
                    CompareStatus::Ok => summary.ok += 1,
                    CompareStatus::Improved => summary.improved += 1,
                    CompareStatus::Regression => summary.regressions += 1,
                    CompareStatus::BudgetExceeded => summary.budget_exceeded += 1,
                    CompareStatus::New | CompareStatus::Missing => {}
                }

                rows.push(CompareRow {
                    key: key.to_owned(),
                    family,
                    group: c.group.clone(),
                    name: c.name.clone(),
                    unit: c.unit,
                    direction: c.direction,
                    baseline_value: Some(round_metric(b.value)),
                    current_value: Some(round_metric(c.value)),
                    delta_pct: delta_pct.map(|d| (d * 100.0).round() / 100.0),
                    tolerance_pct: round_metric(tol_pct),
                    budget: budget.map(round_metric),
                    status,
                });
            }
            (Some(b), None) => {
                let tol_pct = b.tolerance_pct.unwrap_or(opts.threshold_pct);
                summary.missing += 1;
                rows.push(CompareRow {
                    key: key.to_owned(),
                    family,
                    group: b.group.clone(),
                    name: b.name.clone(),
                    unit: b.unit,
                    direction: b.direction,
                    baseline_value: Some(round_metric(b.value)),
                    current_value: None,
                    delta_pct: None,
                    tolerance_pct: round_metric(tol_pct),
                    budget: b.budget.map(round_metric),
                    status: CompareStatus::Missing,
                });
            }
            (None, Some(c)) => {
                current_families.insert(family.clone());
                let budget = c.budget;
                let over_budget = budget.is_some_and(|b| exceeds_budget(c.value, b, c.direction));
                let status = if over_budget {
                    summary.budget_exceeded += 1;
                    CompareStatus::BudgetExceeded
                } else {
                    summary.new_metrics += 1;
                    CompareStatus::New
                };
                rows.push(CompareRow {
                    key: key.to_owned(),
                    family,
                    group: c.group.clone(),
                    name: c.name.clone(),
                    unit: c.unit,
                    direction: c.direction,
                    baseline_value: None,
                    current_value: Some(round_metric(c.value)),
                    delta_pct: None,
                    tolerance_pct: round_metric(c.tolerance_pct.unwrap_or(opts.threshold_pct)),
                    budget: budget.map(round_metric),
                    status,
                });
            }
            (None, None) => {}
        }
    }

    summary.total = rows.len();
    let unbaselined_families: Vec<String> = current_families
        .difference(&compared_families)
        .cloned()
        .collect();
    summary.unbaselined_families = unbaselined_families.len();

    let verdict = if summary.budget_exceeded > 0 {
        CompareVerdict::BudgetExceeded
    } else if summary.regressions > 0
        || !unbaselined_families.is_empty()
        || (opts.fail_on_missing && summary.missing > 0)
    {
        CompareVerdict::Regression
    } else {
        CompareVerdict::Pass
    };

    Ok(ComparisonReport {
        schema_version: SCHEMA_VERSION,
        kind: baseline.kind,
        verdict,
        machine_mismatch: false,
        threshold_pct: round_metric(opts.threshold_pct),
        improvement_pct: round_metric(opts.improvement_pct),
        baseline_date: baseline.date.clone(),
        baseline_machine: baseline.machine.clone(),
        current_date: current.date.clone(),
        current_machine: current.machine.clone(),
        unbaselined_families,
        summary,
        rows,
    })
}

fn compute_delta_pct(base: f64, curr: f64) -> Option<f64> {
    if base > 0.0 {
        Some(((curr - base) / base) * 100.0)
    } else if curr == 0.0 {
        Some(0.0)
    } else {
        None
    }
}

fn exceeds_budget(value: f64, budget: f64, direction: BenchDirection) -> bool {
    match direction {
        BenchDirection::LowerIsBetter => value > budget,
        BenchDirection::HigherIsBetter => value < budget,
    }
}

fn classify_metric(
    current: f64,
    delta_pct: Option<f64>,
    tolerance_pct: f64,
    improvement_pct: f64,
    direction: BenchDirection,
    budget: Option<f64>,
) -> CompareStatus {
    if let Some(limit) = budget
        && exceeds_budget(current, limit, direction)
    {
        return CompareStatus::BudgetExceeded;
    }
    match (direction, delta_pct) {
        (BenchDirection::LowerIsBetter, None) => CompareStatus::Regression,
        (BenchDirection::HigherIsBetter, None) => CompareStatus::Improved,
        (BenchDirection::LowerIsBetter, Some(delta)) => {
            if delta > tolerance_pct {
                CompareStatus::Regression
            } else if delta <= -improvement_pct {
                CompareStatus::Improved
            } else {
                CompareStatus::Ok
            }
        }
        (BenchDirection::HigherIsBetter, Some(delta)) => {
            if delta < -tolerance_pct {
                CompareStatus::Regression
            } else if delta >= improvement_pct {
                CompareStatus::Improved
            } else {
                CompareStatus::Ok
            }
        }
    }
}

/// Formats a metric value cleanly according to its [`BenchUnit`].
pub fn format_metric_value(value: Option<f64>, unit: BenchUnit) -> String {
    let Some(v) = value else {
        return "—".to_owned();
    };
    if !v.is_finite() {
        return "∞".to_owned();
    }
    match unit {
        BenchUnit::Ns => {
            let abs = v.abs();
            if abs >= 1_000_000_000.0 {
                format!("{:.2} s", v / 1_000_000_000.0)
            } else if abs >= 1_000_000.0 {
                format!("{:.2} ms", v / 1_000_000.0)
            } else if abs >= 1_000.0 {
                format!("{:.2} µs", v / 1_000.0)
            } else {
                format!("{v:.2} ns")
            }
        }
        BenchUnit::Bytes => {
            let abs = v.abs();
            if abs >= 1024.0 * 1024.0 {
                format!("{:.2} MiB", v / (1024.0 * 1024.0))
            } else if abs >= 1024.0 {
                format!("{:.1} KiB", v / 1024.0)
            } else {
                format!("{v:.0} B")
            }
        }
        BenchUnit::Allocs => format!("{v:.0} allocs"),
        BenchUnit::Count => {
            if (v - v.round()).abs() < 1e-6 {
                format!("{v:.0}")
            } else {
                format!("{v:.2}")
            }
        }
    }
}

/// Formats a percentage delta with explicit sign.
pub fn format_delta_pct(delta_pct: Option<f64>) -> String {
    let Some(d) = delta_pct else {
        return "—".to_owned();
    };
    if !d.is_finite() {
        return if d.is_sign_positive() { "+∞%" } else { "-∞%" }.to_owned();
    }
    if d > 0.0 {
        format!("+{d:.2}%")
    } else {
        format!("{d:.2}%")
    }
}

/// Renders a concise GitHub-flavored Markdown comparison report.
pub fn render_markdown(report: &ComparisonReport) -> String {
    let mut out = String::with_capacity(1024);
    let _ = writeln!(out, "## Benchmark Report (v2) — {}\n", report.verdict.label());
    let _ = writeln!(
        out,
        "- **Kind:** `{}`",
        report.kind
    );
    let _ = writeln!(
        out,
        "- **Baseline:** `{}` ({}, {})",
        report.baseline_machine.machine_id,
        report.baseline_machine.display_label(),
        report.baseline_date
    );
    let _ = writeln!(
        out,
        "- **Current:** `{}` ({}, {})",
        report.current_machine.machine_id,
        report.current_machine.display_label(),
        report.current_date
    );

    if report.machine_mismatch {
        let _ = writeln!(
            out,
            "\n> **Skipped wall-clock comparison:** `machine_id` mismatch (`{}` vs `{}`). \
             Wall-clock timings are never compared across different hardware.",
            report.baseline_machine.machine_id, report.current_machine.machine_id
        );
        return out;
    }

    let s = &report.summary;
    let _ = writeln!(
        out,
        "\n**Summary:** {} compared · {} regressions · {} over budget · {} improved · {} ok · {} new · {} missing (default threshold: `±{:.1}%`)",
        s.compared,
        s.regressions,
        s.budget_exceeded,
        s.improved,
        s.ok,
        s.new_metrics,
        s.missing,
        report.threshold_pct
    );

    if !report.unbaselined_families.is_empty() {
        let families = report
            .unbaselined_families
            .iter()
            .map(|f| format!("`{f}`"))
            .collect::<Vec<_>>()
            .join(", ");
        let _ = writeln!(
            out,
            "\n### Unbaselined Families\n\n- Families with zero baseline matches: {families}."
        );
    }

    let failures = report.failures();
    if !failures.is_empty() {
        let _ = writeln!(out, "\n### Failures\n");
        for row in failures {
            let budget_note = row
                .budget
                .map(|b| format!(", budget `{}`", format_metric_value(Some(b), row.unit)))
                .unwrap_or_default();
            let _ = writeln!(
                out,
                "- `{}`: {} -> {} (**{}**, limit `±{:.1}%`{budget_note}) [{}]",
                row.key,
                format_metric_value(row.baseline_value, row.unit),
                format_metric_value(row.current_value, row.unit),
                format_delta_pct(row.delta_pct),
                row.tolerance_pct,
                row.status.badge(),
            );
        }
    }

    let _ = writeln!(
        out,
        "\n| Family | Benchmark | Baseline | Current | Delta | Limit | Status |"
    );
    let _ = writeln!(out, "| :--- | :--- | ---: | ---: | ---: | ---: | :---: |");
    for row in &report.rows {
        let limit = row
            .budget
            .map(|b| format!("<= {}", format_metric_value(Some(b), row.unit)))
            .unwrap_or_else(|| format!("±{:.1}%", row.tolerance_pct));
        let _ = writeln!(
            out,
            "| `{}` | `{}` | {} | {} | {} | {} | **{}** |",
            row.family,
            row.name,
            format_metric_value(row.baseline_value, row.unit),
            format_metric_value(row.current_value, row.unit),
            format_delta_pct(row.delta_pct),
            limit,
            row.status.badge(),
        );
    }
    out
}

/// Renders a compact aligned terminal table for local CLI runs.
pub fn render_console(report: &ComparisonReport) -> String {
    let mut out = String::with_capacity(1024);
    if report.machine_mismatch {
        let _ = writeln!(
            out,
            "Benchmark Comparison [{}]: baseline machine_id=`{}` != current machine_id=`{}` (wall-clock cross-machine comparison refused)",
            report.verdict.label(),
            report.baseline_machine.machine_id,
            report.current_machine.machine_id
        );
        return out;
    }

    let s = &report.summary;
    let _ = writeln!(
        out,
        "Benchmark Comparison [{}] ({}): {} compared, {} regressions, {} over budget, {} improved, {} ok, {} new, {} missing",
        report.verdict.label(),
        report.kind,
        s.compared,
        s.regressions,
        s.budget_exceeded,
        s.improved,
        s.ok,
        s.new_metrics,
        s.missing
    );
    let sep = "-".repeat(114);
    let _ = writeln!(out, "{sep}");
    let _ = writeln!(
        out,
        "{:<8} {:<48} {:>12} {:>12} {:>9} {:>8} {:>11}",
        "Family", "Benchmark", "Baseline", "Current", "Delta", "Limit", "Status"
    );
    let _ = writeln!(out, "{sep}");
    for row in &report.rows {
        let limit = format!("±{:.1}%", row.tolerance_pct);
        let _ = writeln!(
            out,
            "{:<8} {:<48} {:>12} {:>12} {:>9} {:>8} {:>11}",
            row.family,
            row.name,
            format_metric_value(row.baseline_value, row.unit),
            format_metric_value(row.current_value, row.unit),
            format_delta_pct(row.delta_pct),
            limit,
            row.status.badge(),
        );
    }
    let _ = writeln!(out, "{sep}");
    out
}
