//! JSONL history reader, writer, stream grouping, and strict v2 snapshot validators.

use std::collections::BTreeMap;

use crate::{
    BenchMetric, BenchSnapshot, RETIRED_KEY_PATTERNS, SCHEMA_VERSION, SchemaError, SnapshotKind,
    metric_family,
};

/// Grouping key that separates history curves by `(machine_id, kind)`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HistoryStreamKey {
    pub machine_id: String,
    pub kind: SnapshotKind,
}

impl HistoryStreamKey {
    pub fn from_snapshot(snapshot: &BenchSnapshot) -> Self {
        Self {
            machine_id: snapshot.machine.machine_id.clone(),
            kind: snapshot.kind,
        }
    }
}

/// One validation issue reported against a v2 benchmark baseline or history file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidationIssue {
    pub path: String,
    pub line: usize,
    pub snippet: String,
    pub reason: String,
}

impl std::fmt::Display for ValidationIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}: {} [{}]", self.path, self.line, self.reason, self.snippet)
    }
}

fn push_issue(
    out: &mut Vec<ValidationIssue>,
    path: impl Into<String>,
    line: usize,
    snippet: impl Into<String>,
    reason: impl Into<String>,
) {
    out.push(ValidationIssue {
        path: path.into(),
        line,
        snippet: snippet.into(),
        reason: reason.into(),
    });
}

/// Returns `true` iff `s` is either `YYYY-MM-DD` or UTC RFC-3339 `YYYY-MM-DDTHH:MM:SSZ`.
pub fn is_valid_iso_date_or_timestamp(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() != 10 && bytes.len() != 20 {
        return false;
    }
    if bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    let date_digits_ok = bytes[0..4].iter().all(u8::is_ascii_digit)
        && bytes[5..7].iter().all(u8::is_ascii_digit)
        && bytes[8..10].iter().all(u8::is_ascii_digit);
    if !date_digits_ok {
        return false;
    }
    let Ok(year) = s[0..4].parse::<u32>() else {
        return false;
    };
    let Ok(month) = s[5..7].parse::<u32>() else {
        return false;
    };
    let Ok(day) = s[8..10].parse::<u32>() else {
        return false;
    };
    if !(2020..=2100).contains(&year) || !(1..=12).contains(&month) {
        return false;
    }
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let leap =
                (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400);
            if leap { 29 } else { 28 }
        }
        _ => return false,
    };
    if !(1..=max_day).contains(&day) {
        return false;
    }
    if bytes.len() == 10 {
        return true;
    }
    if bytes[10] != b'T' || bytes[13] != b':' || bytes[16] != b':' || bytes[19] != b'Z' {
        return false;
    }
    let time_digits_ok = bytes[11..13].iter().all(u8::is_ascii_digit)
        && bytes[14..16].iter().all(u8::is_ascii_digit)
        && bytes[17..19].iter().all(u8::is_ascii_digit);
    if !time_digits_ok {
        return false;
    }
    let Ok(hour) = s[11..13].parse::<u32>() else {
        return false;
    };
    let Ok(min) = s[14..16].parse::<u32>() else {
        return false;
    };
    let Ok(sec) = s[17..19].parse::<u32>() else {
        return false;
    };
    hour <= 23 && min <= 59 && sec <= 59
}

/// Parses a v2 `history.jsonl` file (one JSON [`BenchSnapshot`] per non-empty line).
pub fn parse_history_jsonl(raw: &str) -> Result<Vec<BenchSnapshot>, SchemaError> {
    let mut out = Vec::new();
    for (idx, line) in raw.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let snap: BenchSnapshot = serde_json::from_str(trimmed).map_err(|e| {
            SchemaError(format!(
                "parse benchmark history JSONL line {}: {e}",
                idx + 1
            ))
        })?;
        out.push(snap);
    }
    Ok(out)
}

/// Serializes benchmark history entries as compact single-line JSONL with a trailing newline.
pub fn format_history_jsonl(entries: &[BenchSnapshot]) -> Result<String, SchemaError> {
    let mut out = String::new();
    for (idx, entry) in entries.iter().enumerate() {
        let line = entry.to_compact_json_line().map_err(|e| {
            SchemaError(format!(
                "serialize benchmark history entry {}: {}",
                idx + 1,
                e.0
            ))
        })?;
        out.push_str(&line);
        out.push('\n');
    }
    Ok(out)
}

/// Appends a verified snapshot to `entries`, enforcing strictly ascending ISO dates within its
/// `(machine_id, kind)` stream.
pub fn append_history_entry(
    entries: &mut Vec<BenchSnapshot>,
    entry: BenchSnapshot,
) -> Result<(), SchemaError> {
    let issues = validate_snapshot(&entry, "history-entry", None);
    if let Some(first) = issues.first() {
        return Err(SchemaError(format!(
            "cannot append invalid snapshot: {} [{}]",
            first.reason, first.snippet
        )));
    }
    let key = HistoryStreamKey::from_snapshot(&entry);
    if let Some(prev) = entries
        .iter()
        .rev()
        .find(|e| HistoryStreamKey::from_snapshot(e) == key)
        && prev.date.as_str() >= entry.date.as_str()
    {
        return Err(SchemaError(format!(
            "history date `{}` is not strictly greater than previous `{}` for stream ({}, {})",
            entry.date, prev.date, key.machine_id, key.kind
        )));
    }
    entries.push(entry);
    Ok(())
}

/// Upserts a verified snapshot for `(machine_id, kind, date)` while preserving ascending date order.
pub fn upsert_history_entry(
    entries: &mut Vec<BenchSnapshot>,
    entry: BenchSnapshot,
) -> Result<(), SchemaError> {
    let issues = validate_snapshot(&entry, "history-entry", None);
    if let Some(first) = issues.first() {
        return Err(SchemaError(format!(
            "cannot upsert invalid snapshot: {} [{}]",
            first.reason, first.snippet
        )));
    }
    let key = HistoryStreamKey::from_snapshot(&entry);
    if let Some(existing) = entries
        .iter_mut()
        .find(|e| HistoryStreamKey::from_snapshot(e) == key && e.date == entry.date)
    {
        *existing = entry;
    } else {
        entries.push(entry);
    }
    entries.sort_by(|a, b| {
        a.date
            .cmp(&b.date)
            .then_with(|| a.machine.machine_id.cmp(&b.machine.machine_id))
            .then_with(|| a.kind.cmp(&b.kind))
    });
    Ok(())
}

/// Groups history entries by `(machine_id, kind)` so curves from distinct machines are never mixed.
pub fn group_history_by_stream(
    entries: &[BenchSnapshot],
) -> BTreeMap<HistoryStreamKey, Vec<&BenchSnapshot>> {
    let mut grouped: BTreeMap<HistoryStreamKey, Vec<&BenchSnapshot>> = BTreeMap::new();
    for entry in entries {
        grouped
            .entry(HistoryStreamKey::from_snapshot(entry))
            .or_default()
            .push(entry);
    }
    grouped
}

/// Validates a single v2 [`BenchSnapshot`].
///
/// When `live_rust_prefixes` is supplied, every `rust::*` metric name must start with at least
/// one live benchmark group/function prefix from `packages/tools/bench/benches/*.rs`.
pub fn validate_snapshot(
    snapshot: &BenchSnapshot,
    path: &str,
    live_rust_prefixes: Option<&[String]>,
) -> Vec<ValidationIssue> {
    validate_snapshot_at_line(snapshot, path, 1, live_rust_prefixes)
}

fn validate_snapshot_at_line(
    snapshot: &BenchSnapshot,
    path: &str,
    line: usize,
    live_rust_prefixes: Option<&[String]>,
) -> Vec<ValidationIssue> {
    let mut out = Vec::new();
    if snapshot.schema_version != SCHEMA_VERSION {
        push_issue(
            &mut out,
            path,
            line,
            format!("schema_version = {}", snapshot.schema_version),
            format!("Expected `schema_version = {SCHEMA_VERSION}`"),
        );
    }
    if !is_valid_iso_date_or_timestamp(&snapshot.date) {
        push_issue(
            &mut out,
            path,
            line,
            &snapshot.date,
            "`date` must be a valid ISO date (`YYYY-MM-DD`) or UTC timestamp (`YYYY-MM-DDTHH:MM:SSZ`)",
        );
    }
    if snapshot.machine.machine_id.trim().is_empty()
        || snapshot.machine.os.trim().is_empty()
        || snapshot.machine.arch.trim().is_empty()
        || snapshot.machine.cpu_model.trim().is_empty()
    {
        push_issue(
            &mut out,
            path,
            line,
            &snapshot.machine.machine_id,
            "`machine.{machine_id,os,arch,cpu_model}` must all be non-empty",
        );
    }
    if snapshot.metrics.is_empty() {
        push_issue(
            &mut out,
            path,
            line,
            "metrics = {}",
            "Snapshot `metrics` map must not be empty",
        );
    }

    for (key, metric) in &snapshot.metrics {
        validate_metric(path, line, key, metric, live_rust_prefixes, &mut out);
    }
    out
}

fn validate_metric(
    path: &str,
    line: usize,
    key: &str,
    metric: &BenchMetric,
    live_rust_prefixes: Option<&[String]>,
    out: &mut Vec<ValidationIssue>,
) {
    let Some(family) = metric_family(key) else {
        push_issue(
            out,
            path,
            line,
            key,
            "Metric key must start with `rust::`, `cxx::`, `wasm::`, or `runtime::`",
        );
        return;
    };
    let expected_name = key.split_once("::").map_or(key, |(_, rest)| rest);
    if metric.name.trim().is_empty() || metric.name != expected_name {
        push_issue(
            out,
            path,
            line,
            key,
            format!(
                "Metric `name` (`{}`) must match key suffix (`{expected_name}`)",
                metric.name
            ),
        );
    }
    if metric.group.trim().is_empty() {
        push_issue(out, path, line, key, "Metric `group` must be non-empty");
    }
    for &retired in RETIRED_KEY_PATTERNS {
        if key.contains(retired) || metric.name.contains(retired) || metric.group.contains(retired) {
            push_issue(
                out,
                path,
                line,
                key,
                format!("Retired benchmark key pattern `{retired}` is forbidden in v2 snapshots"),
            );
        }
    }
    if !metric.value.is_finite() || metric.value < 0.0 {
        push_issue(
            out,
            path,
            line,
            key,
            format!("Metric `value` must be finite and non-negative, got {}", metric.value),
        );
    }
    for (field, val) in [
        ("median", metric.median),
        ("std_dev", metric.std_dev),
        ("ops_per_sec", metric.ops_per_sec),
        ("budget", metric.budget),
        ("tolerance_pct", metric.tolerance_pct),
    ] {
        if let Some(v) = val
            && (!v.is_finite() || v < 0.0)
        {
            push_issue(
                out,
                path,
                line,
                key,
                format!("Metric `{field}` must be finite and non-negative, got {v}"),
            );
        }
    }

    if family == "rust"
        && let Some(prefixes) = live_rust_prefixes
        && !prefixes
            .iter()
            .any(|p| metric.name == *p || metric.name.starts_with(&format!("{p}/")))
    {
        push_issue(
            out,
            path,
            line,
            key,
            format!(
                "Rust benchmark `{}` does not match any live `nativeview-bench` group/function prefix",
                metric.name
            ),
        );
    }
}

/// Validates a v2 `benchmarks/history.jsonl` document: non-empty, zero blank lines, valid v2
/// snapshots, and strictly ascending ISO dates within each `(machine_id, kind)` stream.
pub fn validate_history_jsonl(
    raw: &str,
    path: &str,
    live_rust_prefixes: Option<&[String]>,
) -> Vec<ValidationIssue> {
    let mut out = Vec::new();
    let mut count = 0usize;
    let mut last_date_by_stream: BTreeMap<HistoryStreamKey, String> = BTreeMap::new();

    for (idx, line) in raw.lines().enumerate() {
        let line_no = idx + 1;
        if line.trim().is_empty() {
            push_issue(
                &mut out,
                path,
                line_no,
                line,
                "Blank line inside benchmark history JSONL is not allowed",
            );
            continue;
        }
        count += 1;
        let snap: BenchSnapshot = match serde_json::from_str(line) {
            Ok(s) => s,
            Err(e) => {
                push_issue(
                    &mut out,
                    path,
                    line_no,
                    line,
                    format!("Invalid v2 JSONL snapshot object: {e}"),
                );
                continue;
            }
        };
        out.extend(validate_snapshot_at_line(
            &snap,
            path,
            line_no,
            live_rust_prefixes,
        ));
        let stream = HistoryStreamKey::from_snapshot(&snap);
        if let Some(prev) = last_date_by_stream.get(&stream)
            && prev.as_str() >= snap.date.as_str()
        {
            push_issue(
                &mut out,
                path,
                line_no,
                &snap.date,
                format!(
                    "History dates for stream ({}, {}) must be strictly ascending (`{prev}` >= `{}`)",
                    stream.machine_id, stream.kind, snap.date
                ),
            );
        }
        last_date_by_stream.insert(stream, snap.date);
    }

    if count == 0 {
        push_issue(
            &mut out,
            path,
            1,
            "",
            "Benchmark history JSONL must contain at least one snapshot entry",
        );
    }
    out
}
