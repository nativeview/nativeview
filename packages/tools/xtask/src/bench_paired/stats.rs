//! Exact paired nonparametric statistics: Hodges-Lehmann location estimator, paired median ratio,
//! deterministic seeded bootstrap confidence intervals, and Bonferroni family-wise verdicts.

use std::fmt;

use serde::{Deserialize, Serialize};

use super::metrics::sorted_percentile;
use super::schedule::SplitMix64;

/// Maximum paired blocks accepted by the exact Hodges-Lehmann Walsh-average estimator.
///
/// At `n = 256`, `n * (n + 1) / 2 = 32,896` Walsh averages are evaluated exactly with zero
/// silent fallback to a plain median.
pub const MAX_BLOCKS: usize = 256;

/// Minimum bootstrap resamples required to resolve the two-sided Bonferroni tail `alpha / (2 * m)`.
pub fn min_bootstrap_resamples(alpha: f64, family_size: usize) -> usize {
    if !(0.0 < alpha && alpha < 1.0) || !alpha.is_finite() {
        return 1;
    }
    let m = family_size.max(1) as f64;
    ((2.0 * m) / alpha).ceil().max(1.0) as usize
}

/// Optimization polarity for a metric.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetricDirection {
    LowerIsBetter,
    HigherIsBetter,
}

/// Physical unit for formatting and JSON export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetricUnit {
    Ns,
    Bytes,
    Instructions,
    Cycles,
    Count,
}

impl MetricUnit {
    /// Returns the canonical unit tag.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ns => "ns",
            Self::Bytes => "bytes",
            Self::Instructions => "instructions",
            Self::Cycles => "cycles",
            Self::Count => "count",
        }
    }
}

/// Statistical verdict derived from the Bonferroni-corrected confidence interval.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Improved,
    Regressed,
    Inconclusive,
}

impl Verdict {
    /// Uppercase label used in Markdown tables and console output.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Improved => "IMPROVED",
            Self::Regressed => "REGRESSED",
            Self::Inconclusive => "INCONCLUSIVE",
        }
    }
}

impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Closed confidence interval `[low, high]` at confidence `level` (`0.0..1.0`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ConfidenceInterval {
    pub level: f64,
    pub low: f64,
    pub high: f64,
}

/// Configuration controlling paired bootstrap inference and Bonferroni correction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StatsConfig {
    /// Family-wise significance level (e.g. `0.05` for 95% family-wise confidence).
    pub alpha: f64,
    /// Number of metrics tested simultaneously in the Bonferroni family (`m >= 1`).
    pub family_size: usize,
    /// Number of deterministic bootstrap resamples (`>= 100`).
    pub bootstrap_resamples: usize,
    /// Deterministic PRNG seed.
    pub seed: u64,
    /// Minimum paired blocks required before claiming `IMPROVED` or `REGRESSED`.
    pub min_blocks: usize,
    /// Practical significance floor in percent (`0.0` = pure statistical significance).
    pub min_effect_pct: f64,
}

impl Default for StatsConfig {
    fn default() -> Self {
        Self {
            alpha: 0.05,
            family_size: 1,
            bootstrap_resamples: 10_000,
            seed: 0x4e56_5041_4952_4544,
            min_blocks: 3,
            min_effect_pct: 0.0,
        }
    }
}

/// Input paired observations `[(a_0, b_0), ...]` for a single metric.
#[derive(Debug, Clone, Copy)]
pub struct PairedMetricInput<'a> {
    pub id: &'a str,
    pub label: &'a str,
    pub unit: MetricUnit,
    pub direction: MetricDirection,
    pub pairs: &'a [(f64, f64)],
}

/// Complete statistical analysis result for one metric.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetricAnalysis {
    pub id: String,
    pub label: String,
    pub unit: MetricUnit,
    pub direction: MetricDirection,
    pub blocks: usize,
    pub baseline_median: f64,
    pub candidate_median: f64,
    pub baseline_mean: f64,
    pub candidate_mean: f64,
    pub median_diff: f64,
    pub hodges_lehmann_diff: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paired_median_ratio: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pct_change: Option<f64>,
    pub nominal_diff_ci: ConfidenceInterval,
    pub bonferroni_diff_ci: ConfidenceInterval,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nominal_ratio_ci: Option<ConfidenceInterval>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bonferroni_ratio_ci: Option<ConfidenceInterval>,
    pub verdict: Verdict,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Finds the exact median of a non-empty slice of finite floats in `O(n)` time via quickselect.
pub fn median_in_place(buf: &mut [f64]) -> Option<f64> {
    let n = buf.len();
    if n == 0 {
        return None;
    }
    let mid = n / 2;
    if n % 2 == 1 {
        let (_, median, _) = buf.select_nth_unstable_by(mid, f64::total_cmp);
        Some(*median)
    } else {
        let (left, hi, _) = buf.select_nth_unstable_by(mid, f64::total_cmp);
        let lo = left.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        Some(0.5 * (lo + *hi))
    }
}

/// Computes the exact 1-sample Hodges-Lehmann pseudomedian: the exact median of all
/// `n * (n + 1) / 2` Walsh averages `(d_i + d_j) / 2` for `0 <= i <= j < n`, reusing `scratch`
/// with zero per-call heap allocations.
pub fn hodges_lehmann_1sample(diffs: &[f64], scratch: &mut Vec<f64>) -> Option<f64> {
    let n = diffs.len();
    if n == 0 {
        return None;
    }
    scratch.clear();
    for i in 0..n {
        for j in i..n {
            scratch.push(0.5 * (diffs[i] + diffs[j]));
        }
    }
    median_in_place(scratch)
}

/// Computes the paired median ratio `median(b_i / a_i)`.
///
/// Returns `Some(1.0)` if every pair is `(0.0, 0.0)`, and `None` if any baseline value `a_i <= 0.0`
/// prevents a finite ratio.
pub fn paired_median_ratio(pairs: &[(f64, f64)], scratch: &mut Vec<f64>) -> Option<f64> {
    if pairs.is_empty() {
        return None;
    }
    if pairs.iter().all(|&(a, b)| a == 0.0 && b == 0.0) {
        return Some(1.0);
    }
    scratch.clear();
    for &(a, b) in pairs {
        if a <= 0.0 || !a.is_finite() || !b.is_finite() {
            return None;
        }
        scratch.push(b / a);
    }
    median_in_place(scratch)
}

/// Runs exact paired statistical inference with deterministic seeded bootstrap and Bonferroni CIs.
pub fn analyze_paired_metric(
    input: &PairedMetricInput<'_>,
    cfg: &StatsConfig,
) -> Result<MetricAnalysis, String> {
    let n = input.pairs.len();
    if n == 0 {
        return Err(format!("metric `{}` has zero paired blocks", input.id));
    }
    if n > MAX_BLOCKS {
        return Err(format!(
            "metric `{}` has {n} paired blocks, exceeding MAX_BLOCKS ({MAX_BLOCKS}) for exact Hodges-Lehmann",
            input.id
        ));
    }
    if !(0.0 < cfg.alpha && cfg.alpha < 1.0) || !cfg.alpha.is_finite() {
        return Err(format!(
            "alpha must be in (0, 1), got {}",
            cfg.alpha
        ));
    }
    let family_size = cfg.family_size.max(1);
    let min_resamples = min_bootstrap_resamples(cfg.alpha, family_size);
    if cfg.bootstrap_resamples < min_resamples {
        return Err(format!(
            "bootstrap_resamples ({}) must be >= {min_resamples} to resolve Bonferroni tail alpha/(2*m) (alpha={}, m={family_size})",
            cfg.bootstrap_resamples, cfg.alpha
        ));
    }
    if !cfg.min_effect_pct.is_finite() || cfg.min_effect_pct < 0.0 {
        return Err(format!(
            "min_effect_pct must be finite and >= 0, got {}",
            cfg.min_effect_pct
        ));
    }

    let mut a_vals = Vec::with_capacity(n);
    let mut b_vals = Vec::with_capacity(n);
    let mut diffs = Vec::with_capacity(n);
    for (idx, &(a, b)) in input.pairs.iter().enumerate() {
        if !a.is_finite() || !b.is_finite() {
            return Err(format!(
                "metric `{}` block {idx} contains non-finite value ({a}, {b})",
                input.id
            ));
        }
        a_vals.push(a);
        b_vals.push(b);
        diffs.push(b - a);
    }

    let baseline_mean = a_vals.iter().sum::<f64>() / (n as f64);
    let candidate_mean = b_vals.iter().sum::<f64>() / (n as f64);

    let baseline_median = median_in_place(&mut a_vals).unwrap_or(baseline_mean);
    let candidate_median = median_in_place(&mut b_vals).unwrap_or(candidate_mean);

    let mut scratch = Vec::with_capacity(n * (n + 1) / 2);
    let mut diffs_copy = diffs.clone();
    let median_diff = median_in_place(&mut diffs_copy).unwrap_or(0.0);
    let hodges_lehmann_diff = hodges_lehmann_1sample(&diffs, &mut scratch).unwrap_or(median_diff);
    let ratio = paired_median_ratio(input.pairs, &mut scratch);
    let pct_change = ratio.map(|r| (r - 1.0) * 100.0);

    let nominal_level = 1.0 - cfg.alpha;
    let bonf_alpha = (cfg.alpha / (family_size as f64)).clamp(1e-12, 1.0 - 1e-12);
    let bonf_level = 1.0 - bonf_alpha;

    let all_diffs_equal = diffs.iter().all(|&d| (d - diffs[0]).abs() == 0.0);
    let (nominal_diff_ci, bonferroni_diff_ci, nominal_ratio_ci, bonferroni_ratio_ci) =
        if n == 1 || all_diffs_equal {
            let nom_d = ConfidenceInterval {
                level: nominal_level,
                low: hodges_lehmann_diff,
                high: hodges_lehmann_diff,
            };
            let bonf_d = ConfidenceInterval {
                level: bonf_level,
                low: hodges_lehmann_diff,
                high: hodges_lehmann_diff,
            };
            let (nom_r, bonf_r) = if let Some(r) = ratio {
                (
                    Some(ConfidenceInterval {
                        level: nominal_level,
                        low: r,
                        high: r,
                    }),
                    Some(ConfidenceInterval {
                        level: bonf_level,
                        low: r,
                        high: r,
                    }),
                )
            } else {
                (None, None)
            };
            (nom_d, bonf_d, nom_r, bonf_r)
        } else {
            bootstrap_intervals(
                input.id,
                input.pairs,
                &diffs,
                ratio.is_some(),
                cfg,
                nominal_level,
                bonf_alpha,
                bonf_level,
            )
        };

    let (verdict, note) = classify_verdict(
        n,
        cfg.min_blocks,
        input.direction,
        bonferroni_diff_ci,
        bonferroni_ratio_ci,
        pct_change,
        cfg.min_effect_pct,
    );

    Ok(MetricAnalysis {
        id: input.id.to_owned(),
        label: input.label.to_owned(),
        unit: input.unit,
        direction: input.direction,
        blocks: n,
        baseline_median,
        candidate_median,
        baseline_mean,
        candidate_mean,
        median_diff,
        hodges_lehmann_diff,
        paired_median_ratio: ratio,
        pct_change,
        nominal_diff_ci,
        bonferroni_diff_ci,
        nominal_ratio_ci,
        bonferroni_ratio_ci,
        verdict,
        note,
    })
}

#[expect(
    clippy::too_many_arguments,
    reason = "internal bootstrap helper receives pre-validated slices and family alpha levels"
)]
fn bootstrap_intervals(
    metric_id: &str,
    pairs: &[(f64, f64)],
    diffs: &[f64],
    compute_ratio: bool,
    cfg: &StatsConfig,
    nominal_level: f64,
    bonf_alpha: f64,
    bonf_level: f64,
) -> (
    ConfidenceInterval,
    ConfidenceInterval,
    Option<ConfidenceInterval>,
    Option<ConfidenceInterval>,
) {
    let n = diffs.len();
    let resamples = cfg.bootstrap_resamples;
    let mut rng = SplitMix64::new(SplitMix64::derive_seed(cfg.seed, metric_id));

    let mut boot_diffs = Vec::with_capacity(resamples);
    let mut boot_ratios = if compute_ratio {
        Vec::with_capacity(resamples)
    } else {
        Vec::new()
    };

    let mut sample_diffs = Vec::with_capacity(n);
    let mut sample_pairs = Vec::with_capacity(n);
    let mut scratch = Vec::with_capacity(n * (n + 1) / 2);

    for _ in 0..resamples {
        sample_diffs.clear();
        if compute_ratio {
            sample_pairs.clear();
        }
        for _ in 0..n {
            let idx = rng.next_usize(n);
            sample_diffs.push(diffs[idx]);
            if compute_ratio {
                sample_pairs.push(pairs[idx]);
            }
        }
        if let Some(hl) = hodges_lehmann_1sample(&sample_diffs, &mut scratch) {
            boot_diffs.push(hl);
        }
        if compute_ratio && let Some(r) = paired_median_ratio(&sample_pairs, &mut scratch) {
            boot_ratios.push(r);
        }
    }

    boot_diffs.sort_by(f64::total_cmp);
    let nom_q_lo = cfg.alpha * 0.5;
    let nom_q_hi = 1.0 - nom_q_lo;
    let bonf_q_lo = bonf_alpha * 0.5;
    let bonf_q_hi = 1.0 - bonf_q_lo;

    let nom_diff_ci = ConfidenceInterval {
        level: nominal_level,
        low: sorted_percentile(&boot_diffs, nom_q_lo).unwrap_or(0.0),
        high: sorted_percentile(&boot_diffs, nom_q_hi).unwrap_or(0.0),
    };
    let bonf_diff_ci = ConfidenceInterval {
        level: bonf_level,
        low: sorted_percentile(&boot_diffs, bonf_q_lo).unwrap_or(0.0),
        high: sorted_percentile(&boot_diffs, bonf_q_hi).unwrap_or(0.0),
    };

    let (nom_ratio_ci, bonf_ratio_ci) = if !boot_ratios.is_empty() {
        boot_ratios.sort_by(f64::total_cmp);
        (
            Some(ConfidenceInterval {
                level: nominal_level,
                low: sorted_percentile(&boot_ratios, nom_q_lo).unwrap_or(1.0),
                high: sorted_percentile(&boot_ratios, nom_q_hi).unwrap_or(1.0),
            }),
            Some(ConfidenceInterval {
                level: bonf_level,
                low: sorted_percentile(&boot_ratios, bonf_q_lo).unwrap_or(1.0),
                high: sorted_percentile(&boot_ratios, bonf_q_hi).unwrap_or(1.0),
            }),
        )
    } else {
        (None, None)
    };

    (nom_diff_ci, bonf_diff_ci, nom_ratio_ci, bonf_ratio_ci)
}

fn classify_verdict(
    blocks: usize,
    min_blocks: usize,
    direction: MetricDirection,
    bonf_diff_ci: ConfidenceInterval,
    bonf_ratio_ci: Option<ConfidenceInterval>,
    pct_change: Option<f64>,
    min_effect_pct: f64,
) -> (Verdict, Option<String>) {
    if blocks < min_blocks {
        return (
            Verdict::Inconclusive,
            Some(format!(
                "insufficient paired blocks ({blocks} < min_blocks {min_blocks})"
            )),
        );
    }

    let strictly_positive = bonf_diff_ci.low > 0.0;
    let strictly_negative = bonf_diff_ci.high < 0.0;

    if !strictly_positive && !strictly_negative {
        return (Verdict::Inconclusive, None);
    }

    if min_effect_pct > 0.0 {
        let ratio_meets = match bonf_ratio_ci {
            Some(r_ci) if strictly_positive => r_ci.low >= 1.0 + (min_effect_pct / 100.0),
            Some(r_ci) if strictly_negative => r_ci.high <= 1.0 - (min_effect_pct / 100.0),
            _ => pct_change.is_some_and(|p| p.abs() >= min_effect_pct),
        };
        if !ratio_meets {
            return (
                Verdict::Inconclusive,
                Some(format!(
                    "statistically nonzero but below --min-effect-pct ({min_effect_pct:.2}%)"
                )),
            );
        }
    }

    let verdict = match direction {
        MetricDirection::LowerIsBetter => {
            if strictly_negative {
                Verdict::Improved
            } else {
                Verdict::Regressed
            }
        }
        MetricDirection::HigherIsBetter => {
            if strictly_positive {
                Verdict::Improved
            } else {
                Verdict::Regressed
            }
        }
    };
    (verdict, None)
}

/// Aggregates per-metric verdicts conservatively: any regression yields `Regressed`; otherwise any
/// improvement yields `Improved`; otherwise `Inconclusive`.
pub fn overall_verdict(analyses: &[MetricAnalysis]) -> Verdict {
    if analyses.iter().any(|m| m.verdict == Verdict::Regressed) {
        Verdict::Regressed
    } else if analyses.iter().any(|m| m.verdict == Verdict::Improved) {
        Verdict::Improved
    } else {
        Verdict::Inconclusive
    }
}
