//! `machine_id`-safe benchmark comparison engine.

use std::collections::BTreeSet;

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
    #[serde(default)]
    pub fail_on_missing: bool,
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

    /// Returns all failing rows: `Regression`, `BudgetExceeded`, and (when `fail_on_missing` is
    /// enabled) `Missing`.
    pub fn failures(&self) -> Vec<&CompareRow> {
        self.rows
            .iter()
            .filter(|r| {
                matches!(
                    r.status,
                    CompareStatus::Regression | CompareStatus::BudgetExceeded
                ) || (self.fail_on_missing && r.status == CompareStatus::Missing)
            })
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
    if !opts.improvement_pct.is_finite() || opts.improvement_pct <= 0.0 {
        return Err(SchemaError(format!(
            "improvement_pct must be finite and strictly positive (> 0.0), got {}",
            opts.improvement_pct
        )));
    }
    if baseline.kind != current.kind {
        return Err(SchemaError(format!(
            "cannot compare `{}` baseline against `{}` snapshot",
            baseline.kind, current.kind
        )));
    }
    validate_metric_numerics("baseline", baseline)?;
    validate_metric_numerics("current", current)?;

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
            fail_on_missing: opts.fail_on_missing,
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
                let budget = combine_strict_budget(b.budget, c.budget, c.direction);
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
        fail_on_missing: opts.fail_on_missing,
        baseline_date: baseline.date.clone(),
        baseline_machine: baseline.machine.clone(),
        current_date: current.date.clone(),
        current_machine: current.machine.clone(),
        unbaselined_families,
        summary,
        rows,
    })
}

fn validate_metric_numerics(label: &str, snap: &BenchSnapshot) -> Result<(), SchemaError> {
    for (key, m) in &snap.metrics {
        check_non_negative_finite(label, key, "value", m.value)?;
        if let Some(t) = m.tolerance_pct {
            check_non_negative_finite(label, key, "tolerance_pct", t)?;
        }
        if let Some(b) = m.budget {
            check_non_negative_finite(label, key, "budget", b)?;
        }
    }
    Ok(())
}

fn check_non_negative_finite(
    label: &str,
    key: &str,
    field: &str,
    val: f64,
) -> Result<(), SchemaError> {
    if !val.is_finite() || val < 0.0 {
        return Err(SchemaError(format!(
            "{label} metric `{key}` has invalid `{field}` ({val}); must be finite and non-negative"
        )));
    }
    Ok(())
}

/// Combines baseline and current hard budgets strictly so `current` can never weaken `baseline`.
fn combine_strict_budget(
    baseline: Option<f64>,
    current: Option<f64>,
    direction: BenchDirection,
) -> Option<f64> {
    match (baseline, current) {
        (Some(b), Some(c)) => Some(match direction {
            BenchDirection::LowerIsBetter => b.min(c),
            BenchDirection::HigherIsBetter => b.max(c),
        }),
        (Some(b), None) => Some(b),
        (None, Some(c)) => Some(c),
        (None, None) => None,
    }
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
