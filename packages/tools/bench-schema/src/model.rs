//! Strict v2 serde data model for benchmark snapshots and metrics.

use std::collections::BTreeMap;
use std::fmt;
use std::process::Command;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::{METRIC_FAMILY_PREFIXES, SCHEMA_VERSION, SchemaError};

/// Physical or logical measurement unit for a [`BenchMetric`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BenchUnit {
    Ns,
    Bytes,
    Allocs,
    Count,
}

impl BenchUnit {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ns => "ns",
            Self::Bytes => "bytes",
            Self::Allocs => "allocs",
            Self::Count => "count",
        }
    }
}

impl fmt::Display for BenchUnit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Optimization direction for a [`BenchMetric`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BenchDirection {
    LowerIsBetter,
    HigherIsBetter,
}

impl BenchDirection {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LowerIsBetter => "lower_is_better",
            Self::HigherIsBetter => "higher_is_better",
        }
    }
}

impl fmt::Display for BenchDirection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Classification separating hardware-dependent wall-clock runs from hardware-independent
/// deterministic measurements (WASM sizes, NVE2 wire bytes, `CountingAlloc` counts).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotKind {
    WallClock,
    Deterministic,
}

impl SnapshotKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WallClock => "wall_clock",
            Self::Deterministic => "deterministic",
        }
    }
}

impl fmt::Display for SnapshotKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SnapshotKind {
    type Err = SchemaError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim() {
            "wall_clock" | "wall-clock" => Ok(Self::WallClock),
            "deterministic" => Ok(Self::Deterministic),
            other => Err(SchemaError(format!(
                "invalid snapshot kind `{other}`; expected `wall_clock` or `deterministic`"
            ))),
        }
    }
}

/// One measured benchmark or deterministic size/allocation metric.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BenchMetric {
    pub name: String,
    pub group: String,
    pub unit: BenchUnit,
    pub direction: BenchDirection,
    pub value: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub median: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub std_dev: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ops_per_sec: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tolerance_pct: Option<f64>,
}

impl BenchMetric {
    /// Constructs a nanosecond latency metric (`LowerIsBetter`) with rounded values.
    pub fn latency_ns(
        name: impl Into<String>,
        group: impl Into<String>,
        median_ns: f64,
        std_dev_ns: Option<f64>,
        ops_per_sec: Option<f64>,
        tolerance_pct: Option<f64>,
    ) -> Self {
        let rounded = round_metric(median_ns);
        let computed_ops = ops_per_sec
            .or_else(|| (median_ns > 0.0).then(|| 1_000_000_000.0 / median_ns))
            .map(round_metric);
        Self {
            name: name.into(),
            group: group.into(),
            unit: BenchUnit::Ns,
            direction: BenchDirection::LowerIsBetter,
            value: rounded,
            median: Some(rounded),
            std_dev: std_dev_ns.map(round_metric),
            ops_per_sec: computed_ops,
            budget: None,
            tolerance_pct: tolerance_pct.map(round_metric),
        }
    }

    /// Constructs a deterministic lower-is-better metric (bytes, allocs, count) with optional budget.
    pub fn deterministic(
        name: impl Into<String>,
        group: impl Into<String>,
        unit: BenchUnit,
        value: f64,
        budget: Option<f64>,
    ) -> Self {
        Self {
            name: name.into(),
            group: group.into(),
            unit,
            direction: BenchDirection::LowerIsBetter,
            value: round_metric(value),
            median: None,
            std_dev: None,
            ops_per_sec: None,
            budget: budget.map(round_metric),
            tolerance_pct: None,
        }
    }
}

/// Hardware identity for a benchmark snapshot.
///
/// Wall-clock snapshots are only compared or plotted across matching `machine_id` values so
/// Apple Silicon local baselines are never mixed with heterogeneous cloud runner VMs.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MachineInfo {
    pub machine_id: String,
    pub os: String,
    pub arch: String,
    pub cpu_model: String,
}

impl MachineInfo {
    /// Canonical hardware-independent machine identity for `kind = "deterministic"` snapshots.
    pub fn deterministic() -> Self {
        Self {
            machine_id: "deterministic".to_owned(),
            os: "any".to_owned(),
            arch: "any".to_owned(),
            cpu_model: "deterministic".to_owned(),
        }
    }

    /// Detects the host OS, architecture, and CPU model, forming a stable kebab-case `machine_id`.
    ///
    /// Honors `NVE_BENCH_MACHINE_ID` when explicitly configured (e.g. on dedicated CI runners).
    pub fn detect() -> Self {
        let os = detect_os_name();
        let arch = std::env::consts::ARCH.to_owned();
        let cpu_model = detect_cpu_model();
        let machine_id = std::env::var("NVE_BENCH_MACHINE_ID")
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| Self::slugify_id(&os, &arch, &cpu_model));
        Self {
            machine_id,
            os,
            arch,
            cpu_model,
        }
    }

    /// Builds a deterministic kebab-case machine identifier from OS, arch, and CPU model.
    pub fn slugify_id(os: &str, arch: &str, cpu_model: &str) -> String {
        let mut raw = String::with_capacity(os.len() + arch.len() + cpu_model.len() + 2);
        raw.push_str(os);
        raw.push('-');
        raw.push_str(arch);
        raw.push('-');
        raw.push_str(cpu_model);

        let mut slug = String::with_capacity(raw.len());
        let mut prev_dash = true;
        for ch in raw.chars() {
            if ch.is_ascii_alphanumeric() {
                slug.push(ch.to_ascii_lowercase());
                prev_dash = false;
            } else if !prev_dash {
                slug.push('-');
                prev_dash = true;
            }
        }
        while slug.ends_with('-') {
            slug.pop();
        }
        if slug.is_empty() {
            "unknown-machine".to_owned()
        } else {
            slug
        }
    }

    /// Concise human-readable display string for UI and reports.
    pub fn display_label(&self) -> String {
        if self.machine_id == "deterministic" {
            "deterministic".to_owned()
        } else {
            format!("{} · {} · {}", self.arch, self.os, self.cpu_model)
        }
    }
}

/// Complete v2 benchmark snapshot (`schema_version = 2`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BenchSnapshot {
    pub schema_version: u32,
    pub date: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub kind: SnapshotKind,
    pub machine: MachineInfo,
    pub metrics: BTreeMap<String, BenchMetric>,
}

impl BenchSnapshot {
    /// Creates an empty v2 snapshot for the given date, kind, and machine.
    pub fn new(
        date: impl Into<String>,
        commit: Option<String>,
        label: Option<String>,
        kind: SnapshotKind,
        machine: MachineInfo,
    ) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            date: date.into(),
            commit,
            label,
            kind,
            machine,
            metrics: BTreeMap::new(),
        }
    }

    /// Serializes this snapshot as canonical pretty-printed JSON with a trailing newline.
    pub fn to_canonical_json_pretty(&self) -> Result<String, SchemaError> {
        let mut out = serde_json::to_string_pretty(self)
            .map_err(|e| SchemaError(format!("serialize v2 benchmark snapshot: {e}")))?;
        out.push('\n');
        Ok(out)
    }

    /// Serializes this snapshot as a compact single-line JSON string (suitable for JSONL).
    pub fn to_compact_json_line(&self) -> Result<String, SchemaError> {
        serde_json::to_string(self)
            .map_err(|e| SchemaError(format!("serialize compact v2 benchmark snapshot: {e}")))
    }
}

/// Parses a v2 [`BenchSnapshot`] from JSON text.
pub fn parse_snapshot_json(raw: &str) -> Result<BenchSnapshot, SchemaError> {
    serde_json::from_str(raw)
        .map_err(|e| SchemaError(format!("parse v2 benchmark snapshot JSON: {e}")))
}

/// Rounds floating-point metric values to 3 decimal places for stable diffs.
#[inline]
pub fn round_metric(value: f64) -> f64 {
    (value * 1_000.0).round() / 1_000.0
}

/// Extracts the canonical metric family prefix (`"rust"`, `"cxx"`, `"wasm"`, `"runtime"`).
pub fn metric_family(key: &str) -> Option<&'static str> {
    for &prefix in METRIC_FAMILY_PREFIXES {
        if key.starts_with(prefix) {
            return prefix.strip_suffix("::");
        }
    }
    None
}

/// Derives a logical benchmark group from a metric family and name.
pub fn derive_metric_group(family: &str, name: &str) -> String {
    if family == "cxx" {
        return "scene_reader".to_owned();
    }
    let parts: Vec<&str> = name.split('/').collect();
    match parts.len() {
        0 => family.to_owned(),
        1 => parts[0].to_owned(),
        2 => parts[0].to_owned(),
        _ => format!("{}/{}", parts[0], parts[1]),
    }
}

fn detect_os_name() -> String {
    match std::env::consts::OS {
        "macos" => "Darwin".to_owned(),
        "linux" => "Linux".to_owned(),
        "windows" => "Windows".to_owned(),
        other => other.to_owned(),
    }
}

fn detect_cpu_model() -> String {
    #[cfg(target_os = "macos")]
    if let Ok(out) = Command::new("sysctl")
        .args(["-n", "machdep.cpu.brand_string"])
        .output()
        && out.status.success()
    {
        let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        if !s.is_empty() {
            return s;
        }
    }

    #[cfg(target_os = "linux")]
    if let Ok(raw) = std::fs::read_to_string("/proc/cpuinfo") {
        for line in raw.lines() {
            if let Some((k, v)) = line.split_once(':')
                && matches!(k.trim(), "model name" | "Model" | "Hardware")
            {
                let trimmed = v.trim();
                if !trimmed.is_empty() {
                    return trimmed.to_owned();
                }
            }
        }
    }

    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    format!("{} ({cores} cores)", std::env::consts::ARCH)
}
