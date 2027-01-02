//! Trial measurement types, portable RSS normalization, and frame-deadline jank collectors.

use serde::{Deserialize, Serialize};

use super::schedule::{BlockOrientation, BenchSide};

/// Default 60 Hz frame deadline in milliseconds (`1000 / 60 ≈ 16.67 ms`).
pub const DEFAULT_JANK_60HZ_MS: f64 = 16.67;
/// Default 120 Hz ProMotion / high-refresh frame deadline in milliseconds (`1000 / 120 ≈ 8.33 ms`).
pub const DEFAULT_JANK_120HZ_MS: f64 = 8.33;

/// Frame-deadline jank and tail-latency summary extracted from per-frame durations in a trial.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrameJankSummary {
    pub frame_count: usize,
    pub p50_ns: f64,
    pub p95_ns: f64,
    pub p99_ns: f64,
    pub jank_60hz_count: u64,
    pub jank_120hz_count: u64,
    pub jank_60hz_pct: f64,
    pub jank_120hz_pct: f64,
}

/// Complete set of measurements collected from one child trial execution.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrialSample {
    pub run_index: usize,
    pub block_index: usize,
    pub slot_in_block: usize,
    pub is_warmup: bool,
    pub orientation: BlockOrientation,
    pub(crate) variant: BenchSide,
    pub wall_time_ns: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_time_ns: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak_rss_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hw_instructions: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hw_cycles: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ipc: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_jank: Option<FrameJankSummary>,
}

/// Normalizes `rusage.ru_maxrss` to bytes: Apple platforms report bytes directly, while Linux,
/// Android, and BSDs report kibibytes (KiB).
#[inline]
pub fn normalize_maxrss_to_bytes(raw_maxrss: i64, is_apple_os: bool) -> u64 {
    if raw_maxrss <= 0 {
        return 0;
    }
    let v = raw_maxrss as u64;
    if is_apple_os {
        v
    } else {
        v.saturating_mul(1024)
    }
}

/// Computes linear-interpolated quantile `p` (`0.0..=1.0`) from a non-empty sorted finite slice.
pub fn sorted_percentile(sorted: &[f64], p: f64) -> Option<f64> {
    if sorted.is_empty() || !p.is_finite() {
        return None;
    }
    let p_clamped = p.clamp(0.0, 1.0);
    if sorted.len() == 1 {
        return Some(sorted[0]);
    }
    let pos = p_clamped * ((sorted.len() - 1) as f64);
    let lo_idx = (pos.floor() as usize).min(sorted.len() - 1);
    let hi_idx = (pos.ceil() as usize).min(sorted.len() - 1);
    if lo_idx == hi_idx {
        Some(sorted[lo_idx])
    } else {
        let frac = pos - (lo_idx as f64);
        Some(sorted[lo_idx] + frac * (sorted[hi_idx] - sorted[lo_idx]))
    }
}

/// Computes p50/p95/p99 and 60 Hz / 120 Hz missed-frame jank counts from raw frame times in ns.
///
/// Returns `None` if no finite non-negative frame durations are present.
pub fn compute_frame_jank(
    frame_times_ns: &[f64],
    jank_60hz_ms: f64,
    jank_120hz_ms: f64,
) -> Option<FrameJankSummary> {
    let mut sorted: Vec<f64> = frame_times_ns
        .iter()
        .copied()
        .filter(|v| v.is_finite() && *v >= 0.0)
        .collect();
    if sorted.is_empty() {
        return None;
    }
    sorted.sort_by(f64::total_cmp);

    let budget_60_ns = jank_60hz_ms * 1_000_000.0;
    let budget_120_ns = jank_120hz_ms * 1_000_000.0;

    let mut jank_60hz_count = 0u64;
    let mut jank_120hz_count = 0u64;
    for &ns in &sorted {
        if ns > budget_60_ns {
            jank_60hz_count += 1;
        }
        if ns > budget_120_ns {
            jank_120hz_count += 1;
        }
    }

    let frame_count = sorted.len();
    let count_f = frame_count as f64;
    let p50_ns = sorted_percentile(&sorted, 0.50)?;
    let p95_ns = sorted_percentile(&sorted, 0.95)?;
    let p99_ns = sorted_percentile(&sorted, 0.99)?;

    Some(FrameJankSummary {
        frame_count,
        p50_ns,
        p95_ns,
        p99_ns,
        jank_60hz_count,
        jank_120hz_count,
        jank_60hz_pct: (jank_60hz_count as f64 / count_f) * 100.0,
        jank_120hz_pct: (jank_120hz_count as f64 / count_f) * 100.0,
    })
}

/// Parses frame durations (normalized to nanoseconds) from a JSON object.
///
/// Recognizes `frame_times_ns`, `frames_ns`, `frame_times_us`, `frames_us`, `frame_times_ms`,
/// and `frames_ms`. Non-finite or negative entries are ignored; returns `None` if no valid array
/// is present.
pub fn parse_frame_times_ns_from_json(raw: &str) -> Option<Vec<f64>> {
    let val: serde_json::Value = serde_json::from_str(raw.trim()).ok()?;
    let obj = val.as_object()?;

    let specs: [(&str, f64); 6] = [
        ("frame_times_ns", 1.0),
        ("frames_ns", 1.0),
        ("frame_times_us", 1_000.0),
        ("frames_us", 1_000.0),
        ("frame_times_ms", 1_000_000.0),
        ("frames_ms", 1_000_000.0),
    ];

    for (key, scale) in specs {
        if let Some(arr) = obj.get(key).and_then(serde_json::Value::as_array) {
            let parsed: Vec<f64> = arr
                .iter()
                .filter_map(serde_json::Value::as_f64)
                .filter(|v| v.is_finite() && *v >= 0.0)
                .map(|v| v * scale)
                .collect();
            if !parsed.is_empty() {
                return Some(parsed);
            }
        }
    }
    None
}

/// Resolves frame durations for a trial from `NV_BENCH_METRICS_OUT`, stdout JSON lines, or
/// optional `--treat-trial-as-frame` fallback.
pub fn extract_frame_times_ns(
    metrics_file_content: Option<&str>,
    stdout: &str,
    wall_time_ns: u64,
    treat_trial_as_frame: bool,
) -> Option<Vec<f64>> {
    if let Some(content) = metrics_file_content
        && !content.trim().is_empty()
        && let Some(frames) = parse_frame_times_ns_from_json(content)
    {
        return Some(frames);
    }

    if let Some(frames) = parse_frame_times_ns_from_json(stdout) {
        return Some(frames);
    }

    for line in stdout.lines().rev() {
        let trimmed = line.trim();
        if trimmed.starts_with('{')
            && trimmed.ends_with('}')
            && let Some(frames) = parse_frame_times_ns_from_json(trimmed)
        {
            return Some(frames);
        }
    }

    if treat_trial_as_frame {
        return Some(vec![wall_time_ns as f64]);
    }
    None
}
