# `nativeview-bench-schema`

Shared v2 benchmark snapshot schema, `machine_id`-safe regression comparison engine, and JSONL
history parser/validator for `benchmarks/baseline.json` and `benchmarks/history.jsonl`.

Consumed by `nativeview-cli` (`cargo nv bench capture|compare|record|check`) and `nativeview-docs-site/build.rs`
so Rust Criterion (`rust::*`), C++20 host (`cxx::*`), WASM bundle size (`wasm::*`), and runtime
wire/alloc/binary (`runtime::*`) metrics share a single strict schema across the workspace.

```rust
use std::collections::BTreeMap;
use nativeview_bench_schema::{
    BenchDirection, BenchMetric, BenchSnapshot, BenchUnit, MachineInfo, SCHEMA_VERSION,
    SnapshotKind, compare_snapshots,
};

let mut metrics = BTreeMap::new();
metrics.insert(
    "wasm::web-shell/studio/total.brotli".to_owned(),
    BenchMetric::deterministic(
        "web-shell/studio/total.brotli",
        "web-shell/studio",
        BenchUnit::Bytes,
        290_000.0,
        Some(358_400.0),
    ),
);
let base = BenchSnapshot {
    schema_version: SCHEMA_VERSION,
    date: "2026-12-03".to_owned(),
    commit: Some("a038113e".to_owned()),
    label: None,
    kind: SnapshotKind::Deterministic,
    machine: MachineInfo::deterministic(),
    metrics,
};
let report = compare_snapshots(&base, &base, 5.0).expect("valid comparison");
assert!(report.passed());
assert_eq!(report.summary.compared, 1);
```
