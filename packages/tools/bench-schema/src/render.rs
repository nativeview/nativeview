//! Markdown and terminal renderers for [`ComparisonReport`].

use std::fmt::Write as _;

use crate::{BenchDirection, BenchUnit, CompareRow, ComparisonReport};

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

fn format_budget_constraint(budget: f64, unit: BenchUnit, direction: BenchDirection) -> String {
    let op = match direction {
        BenchDirection::LowerIsBetter => "<=",
        BenchDirection::HigherIsBetter => ">=",
    };
    format!("{op} {}", format_metric_value(Some(budget), unit))
}

fn format_row_limit(row: &CompareRow) -> String {
    row.budget
        .map(|b| format_budget_constraint(b, row.unit, row.direction))
        .unwrap_or_else(|| format!("±{:.1}%", row.tolerance_pct))
}

/// Renders a concise GitHub-flavored Markdown comparison report.
pub fn render_markdown(report: &ComparisonReport) -> String {
    let mut out = String::with_capacity(1024);
    let _ = writeln!(out, "## Benchmark Report (v2) — {}\n", report.verdict.label());
    let _ = writeln!(out, "- **Kind:** `{}`", report.kind);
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
                .map(|b| {
                    format!(
                        ", budget `{}`",
                        format_budget_constraint(b, row.unit, row.direction)
                    )
                })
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
        let _ = writeln!(
            out,
            "| `{}` | `{}` | {} | {} | {} | {} | **{}** |",
            row.family,
            row.name,
            format_metric_value(row.baseline_value, row.unit),
            format_metric_value(row.current_value, row.unit),
            format_delta_pct(row.delta_pct),
            format_row_limit(row),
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
    if !report.unbaselined_families.is_empty() {
        let _ = writeln!(
            out,
            "Unbaselined families (zero baseline matches): {}",
            report.unbaselined_families.join(", ")
        );
    }
    let sep = "-".repeat(120);
    let _ = writeln!(out, "{sep}");
    let _ = writeln!(
        out,
        "{:<8} {:<46} {:>12} {:>12} {:>9} {:>14} {:>11}",
        "Family", "Benchmark", "Baseline", "Current", "Delta", "Limit", "Status"
    );
    let _ = writeln!(out, "{sep}");
    for row in &report.rows {
        let _ = writeln!(
            out,
            "{:<8} {:<46} {:>12} {:>12} {:>9} {:>14} {:>11}",
            row.family,
            row.name,
            format_metric_value(row.baseline_value, row.unit),
            format_metric_value(row.current_value, row.unit),
            format_delta_pct(row.delta_pct),
            format_row_limit(row),
            row.status.badge(),
        );
    }
    let _ = writeln!(out, "{sep}");
    out
}
