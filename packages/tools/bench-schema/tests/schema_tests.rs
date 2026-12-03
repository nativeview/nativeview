use std::collections::BTreeMap;

use nve_bench_schema::{
    BenchDirection, BenchMetric, BenchSnapshot, BenchUnit, CompareOptions, CompareStatus,
    CompareVerdict, HistoryStreamKey, MachineInfo, SCHEMA_VERSION, SnapshotKind,
    append_history_entry, compare_snapshots, compare_snapshots_with_options, derive_metric_group,
    format_history_jsonl, group_history_by_stream, is_valid_iso_date_or_timestamp,
    parse_history_jsonl, parse_snapshot_json, render_console, render_markdown,
    upsert_history_entry, validate_history_jsonl, validate_snapshot,
};

fn sample_machine(id: &str) -> MachineInfo {
    MachineInfo {
        machine_id: id.to_owned(),
        os: "Darwin".to_owned(),
        arch: "arm64".to_owned(),
        cpu_model: "Apple M1 Ultra".to_owned(),
    }
}

fn sample_wall_clock(machine_id: &str, date: &str, wire_ns: f64) -> BenchSnapshot {
    let mut metrics = BTreeMap::new();
    metrics.insert(
        "rust::abi/nve2_wire_encode/1000".to_owned(),
        BenchMetric::latency_ns(
            "abi/nve2_wire_encode/1000",
            "abi/nve2_wire_encode",
            wire_ns,
            Some(120.0),
            None,
            Some(15.0),
        ),
    );
    metrics.insert(
        "cxx::scene_read_all_1000".to_owned(),
        BenchMetric::latency_ns(
            "scene_read_all_1000",
            "scene_reader",
            1250.0,
            None,
            Some(800_000.0),
            Some(15.0),
        ),
    );
    BenchSnapshot {
        schema_version: SCHEMA_VERSION,
        date: date.to_owned(),
        commit: Some("a038113e".to_owned()),
        label: Some("baseline".to_owned()),
        kind: SnapshotKind::WallClock,
        machine: sample_machine(machine_id),
        metrics,
    }
}

fn sample_deterministic(date: &str, brotli_bytes: f64, budget: Option<f64>) -> BenchSnapshot {
    let mut metrics = BTreeMap::new();
    metrics.insert(
        "wasm::web-shell/studio/total.brotli".to_owned(),
        BenchMetric::deterministic(
            "web-shell/studio/total.brotli",
            "web-shell/studio",
            BenchUnit::Bytes,
            brotli_bytes,
            budget,
        ),
    );
    metrics.insert(
        "runtime::nve2_wire/rows_1000_init_bytes".to_owned(),
        BenchMetric::deterministic(
            "nve2_wire/rows_1000_init_bytes",
            "nve2_wire",
            BenchUnit::Bytes,
            82_400.0,
            None,
        ),
    );
    metrics.insert(
        "runtime::alloc/hot_frame_dispatch".to_owned(),
        BenchMetric::deterministic(
            "alloc/hot_frame_dispatch",
            "alloc",
            BenchUnit::Allocs,
            0.0,
            Some(2.0),
        ),
    );
    BenchSnapshot {
        schema_version: SCHEMA_VERSION,
        date: date.to_owned(),
        commit: Some("a038113e".to_owned()),
        label: None,
        kind: SnapshotKind::Deterministic,
        machine: MachineInfo::deterministic(),
        metrics,
    }
}

#[test]
fn v2_snapshot_roundtrip_and_deny_unknown_fields() {
    let snap = sample_wall_clock("darwin-arm64-apple-m1-ultra", "2026-12-03", 21_170.0);
    let json = snap.to_canonical_json_pretty().expect("serialize");
    let parsed = parse_snapshot_json(&json).expect("parse");
    assert_eq!(parsed, snap);

    let with_extra = json.replace(
        "\"schema_version\": 2,",
        "\"schema_version\": 2,\n  \"unknown_extra\": true,",
    );
    assert!(parse_snapshot_json(&with_extra).is_err());
}

#[test]
fn wall_clock_comparison_refuses_mismatched_machine_ids() {
    let darwin = sample_wall_clock("darwin-arm64-apple-m1-ultra", "2026-12-03", 20_000.0);
    let linux = sample_wall_clock("linux-x86_64-ubuntu-runner", "2026-12-03", 90_000.0);

    let report = compare_snapshots(&darwin, &linux, 15.0).expect("mismatch report");
    assert_eq!(report.verdict, CompareVerdict::MachineMismatch);
    assert!(report.machine_mismatch);
    assert!(!report.passed());
    assert!(report.rows.is_empty());

    let md = render_markdown(&report);
    assert!(md.contains("SKIPPED (MACHINE MISMATCH)"));
    assert!(md.contains("darwin-arm64-apple-m1-ultra"));
    assert!(md.contains("linux-x86_64-ubuntu-runner"));

    let console = render_console(&report);
    assert!(console.contains("wall-clock cross-machine comparison refused"));
}

#[test]
fn wall_clock_comparison_detects_regressions_and_improvements() {
    let base = sample_wall_clock("darwin-arm64-apple-m1-ultra", "2026-12-01", 20_000.0);
    let regressed = sample_wall_clock("darwin-arm64-apple-m1-ultra", "2026-12-03", 25_000.0);
    let report = compare_snapshots(&base, &regressed, 15.0).expect("compare");
    assert_eq!(report.verdict, CompareVerdict::Regression);
    assert!(!report.passed());
    assert_eq!(report.summary.regressions, 1);
    assert_eq!(report.summary.ok, 1);
    assert!(render_markdown(&report).contains("REGRESSION"));
    assert!(render_console(&report).contains("FAIL (REGRESSION)"));

    let improved = sample_wall_clock("darwin-arm64-apple-m1-ultra", "2026-12-03", 17_000.0);
    let ok_report = compare_snapshots(&base, &improved, 15.0).expect("compare");
    assert_eq!(ok_report.verdict, CompareVerdict::Pass);
    assert!(ok_report.passed());
    assert_eq!(ok_report.summary.improved, 1);
}

#[test]
fn deterministic_comparison_allows_different_hosts_and_enforces_hard_budget() {
    let mut base = sample_deterministic("2026-12-01", 290_000.0, Some(358_400.0));
    base.machine = sample_machine("darwin-arm64-apple-m1-ultra");
    let mut curr = sample_deterministic("2026-12-03", 360_000.0, Some(358_400.0));
    curr.machine = sample_machine("linux-x86_64-github-runner");

    let report = compare_snapshots(&base, &curr, 50.0).expect("deterministic compare");
    assert_eq!(report.verdict, CompareVerdict::BudgetExceeded);
    assert!(!report.machine_mismatch);
    assert_eq!(report.summary.budget_exceeded, 1);
    assert!(report.rows.iter().any(|r| r.status == CompareStatus::BudgetExceeded));
    assert!(render_markdown(&report).contains("OVER BUDGET"));
}

#[test]
fn higher_is_better_direction_inverts_regression_and_improvement() {
    let mut base = BenchSnapshot::new(
        "2026-12-01",
        None,
        None,
        SnapshotKind::Deterministic,
        MachineInfo::deterministic(),
    );
    base.metrics.insert(
        "runtime::throughput/ops_count".to_owned(),
        BenchMetric {
            name: "throughput/ops_count".to_owned(),
            group: "throughput".to_owned(),
            unit: BenchUnit::Count,
            direction: BenchDirection::HigherIsBetter,
            value: 1000.0,
            median: None,
            std_dev: None,
            ops_per_sec: None,
            budget: Some(800.0),
            tolerance_pct: Some(10.0),
        },
    );
    let mut faster = base.clone();
    faster
        .metrics
        .get_mut("runtime::throughput/ops_count")
        .expect("metric")
        .value = 1200.0;
    let r_fast = compare_snapshots_with_options(&base, &faster, CompareOptions::default())
        .expect("compare");
    assert!(r_fast.passed());
    assert_eq!(r_fast.summary.improved, 1);

    let mut slower = base.clone();
    slower
        .metrics
        .get_mut("runtime::throughput/ops_count")
        .expect("metric")
        .value = 850.0;
    let r_slow = compare_snapshots_with_options(&base, &slower, CompareOptions::default())
        .expect("compare");
    assert_eq!(r_slow.verdict, CompareVerdict::Regression);
    assert_eq!(r_slow.summary.regressions, 1);
}

#[test]
fn validator_rejects_retired_command_buffer_and_unknown_rust_prefixes() {
    let mut snap = sample_wall_clock("darwin-arm64-apple-m1-ultra", "2026-12-03", 1000.0);
    snap.metrics.insert(
        "rust::abi/command_buffer_encode/1000".to_owned(),
        BenchMetric::latency_ns(
            "abi/command_buffer_encode/1000",
            "abi/command_buffer_encode",
            21_000.0,
            None,
            None,
            None,
        ),
    );
    let issues = validate_snapshot(&snap, "benchmarks/baseline.json", None);
    assert!(issues.iter().any(|i| i.reason.contains("command_buffer_")));

    let clean = sample_wall_clock("darwin-arm64-apple-m1-ultra", "2026-12-03", 1000.0);
    let live = vec!["abi/nve2_wire_encode".to_owned()];
    assert!(validate_snapshot(&clean, "benchmarks/baseline.json", Some(&live)).is_empty());

    let mismatched_live = vec!["dioxus".to_owned()];
    let orphan_issues =
        validate_snapshot(&clean, "benchmarks/baseline.json", Some(&mismatched_live));
    assert_eq!(orphan_issues.len(), 1);
}

#[test]
fn history_jsonl_roundtrip_stream_grouping_and_strict_dates() {
    let mut entries = Vec::new();
    append_history_entry(
        &mut entries,
        sample_wall_clock("darwin-arm64-apple-m1-ultra", "2026-12-01", 21_000.0),
    )
    .expect("append 1");
    append_history_entry(
        &mut entries,
        sample_deterministic("2026-12-01", 295_000.0, Some(358_400.0)),
    )
    .expect("append deterministic same day");
    append_history_entry(
        &mut entries,
        sample_wall_clock("darwin-arm64-apple-m1-ultra", "2026-12-03", 20_500.0),
    )
    .expect("append 2");

    // Duplicate date in same stream must fail append.
    assert!(
        append_history_entry(
            &mut entries,
            sample_wall_clock("darwin-arm64-apple-m1-ultra", "2026-12-03", 19_000.0),
        )
        .is_err()
    );

    // Upsert replaces exact same (machine_id, kind, date).
    upsert_history_entry(
        &mut entries,
        sample_wall_clock("darwin-arm64-apple-m1-ultra", "2026-12-03", 19_500.0),
    )
    .expect("upsert");

    let jsonl = format_history_jsonl(&entries).expect("format jsonl");
    assert!(validate_history_jsonl(&jsonl, "benchmarks/history.jsonl", None).is_empty());
    let parsed = parse_history_jsonl(&jsonl).expect("parse jsonl");
    assert_eq!(parsed.len(), 3);

    let grouped = group_history_by_stream(&parsed);
    assert_eq!(grouped.len(), 2);
    let wall_key = HistoryStreamKey {
        machine_id: "darwin-arm64-apple-m1-ultra".to_owned(),
        kind: SnapshotKind::WallClock,
    };
    assert_eq!(grouped[&wall_key].len(), 2);

    assert!(is_valid_iso_date_or_timestamp("2026-12-03"));
    assert!(is_valid_iso_date_or_timestamp("2026-12-03T16:30:00Z"));
    assert!(!is_valid_iso_date_or_timestamp("2026-02-30"));
    assert!(!is_valid_iso_date_or_timestamp("2026-12-03T25:00:00Z"));
    assert_eq!(
        derive_metric_group("rust", "abi/nve2_wire_encode/1000"),
        "abi/nve2_wire_encode"
    );
    assert_eq!(
        MachineInfo::slugify_id("Darwin", "arm64", "Apple M1 Ultra"),
        "darwin-arm64-apple-m1-ultra"
    );
}
