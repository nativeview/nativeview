//! Shared v2 benchmark schema, `machine_id`-safe comparison engine, and JSONL history validator
//! for `benchmarks/baseline.json` and `benchmarks/history.jsonl`.
#![cfg_attr(doctest, doc = include_str!("../README.md"))]

mod compare;
mod history;
mod model;
mod render;

use std::fmt;

pub use compare::{
    CompareOptions, CompareRow, CompareStatus, CompareVerdict, ComparisonReport, ComparisonSummary,
    compare_snapshots, compare_snapshots_with_options,
};
pub use render::{format_delta_pct, format_metric_value, render_console, render_markdown};
pub use history::{
    HistoryStreamKey, ValidationIssue, append_history_entry, format_history_jsonl,
    group_history_by_stream, is_valid_iso_date_or_timestamp, parse_history_jsonl,
    upsert_history_entry, validate_history_jsonl, validate_snapshot,
};
pub use model::{
    BenchDirection, BenchMetric, BenchSnapshot, BenchUnit, MachineInfo, SnapshotKind,
    derive_metric_group, metric_family, parse_snapshot_json, round_metric, slugify_segment,
};

/// Repository-relative path to the checked-in v2 benchmark baseline snapshot.
pub const BASELINE_JSON_PATH: &str = "benchmarks/baseline.json";

/// Repository-relative path to the append-only v2 benchmark history log.
pub const HISTORY_JSONL_PATH: &str = "benchmarks/history.jsonl";

/// Current benchmark snapshot schema version (v2).
pub const SCHEMA_VERSION: u32 = 2;

/// Default regression threshold percentage for wall-clock benchmarks.
pub const DEFAULT_THRESHOLD_PCT: f64 = 15.0;

/// Default improvement highlight threshold percentage.
pub const DEFAULT_IMPROVEMENT_PCT: f64 = 5.0;

/// Nanosecond threshold below which microbenchmarks receive a wider default tolerance.
pub const MICROBENCH_THRESHOLD_NS: f64 = 50.0;

/// Default tolerance percentage for sub-50 ns microbenchmarks.
pub const DEFAULT_MICROBENCH_TOLERANCE_PCT: f64 = 25.0;

/// Default deterministic brotli size budget (350 KiB = 358,400 bytes) for web-shell release bundles.
pub const DEFAULT_WASM_BROTLI_BUDGET_BYTES: f64 = 358_400.0;

/// Canonical metric key family prefixes supported by v2 snapshots.
pub const METRIC_FAMILY_PREFIXES: &[&str] = &["rust::", "cxx::", "wasm::", "runtime::"];

/// Retired benchmark key substrings that v2 validation strictly rejects.
pub const RETIRED_KEY_PATTERNS: &[&str] = &["command_buffer_"];

/// Parse, serialization, or comparison error returned by `nativeview-bench-schema`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchemaError(pub String);

impl fmt::Display for SchemaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SchemaError {}
