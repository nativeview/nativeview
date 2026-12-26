use std::collections::BTreeSet;

use nativeview_bench_schema::{
    BenchSnapshot, parse_history_jsonl, parse_snapshot_json, validate_history_jsonl,
};

const HISTORY: &str = include_str!("../../../../benchmarks/history.jsonl");
const BASELINE: &str = include_str!("../../../../benchmarks/baseline.json");
const RETIRED: &str = include_str!("../../../../benchmarks/retired.jsonl");

fn same_capture(a: &BenchSnapshot, b: &BenchSnapshot) -> bool {
    a.date == b.date
        && a.commit == b.commit
        && a.machine == b.machine
        && a.kind == b.kind
        && a.label == b.label
}

#[test]
fn baseline_and_history_keep_the_same_metrics_for_the_same_capture() {
    // Prefix checks alone miss a retired function inside a still-live Criterion group.
    let baseline = parse_snapshot_json(BASELINE).expect("baseline");
    let history = parse_history_jsonl(HISTORY).expect("history");
    let row = history
        .iter()
        .find(|row| same_capture(row, &baseline))
        .expect("bench record --update-baseline writes the same capture to history");
    let expected: BTreeSet<_> = baseline.metrics.keys().collect();
    let actual: BTreeSet<_> = row.metrics.keys().collect();
    let drift: Vec<_> = expected.symmetric_difference(&actual).collect();
    assert!(drift.is_empty(), "baseline/history metric drift: {drift:?}");
}

#[test]
fn retired_measurements_keep_their_provenance_and_stay_out_of_live_history() {
    let issues = validate_history_jsonl(RETIRED, "benchmarks/retired.jsonl", None);
    assert!(issues.is_empty(), "{issues:?}");
    let history = parse_history_jsonl(HISTORY).expect("history");
    for retired in parse_history_jsonl(RETIRED).expect("retired measurements") {
        let original = history
            .iter()
            .find(|row| same_capture(row, &retired))
            .expect("retired measurements must identify their original capture");
        for key in retired.metrics.keys() {
            assert!(!original.metrics.contains_key(key), "{key} is still live");
        }
    }
}
