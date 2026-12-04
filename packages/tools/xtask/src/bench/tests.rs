//! Behavioral end-to-end tests for `nv bench capture`, `compare`, `record`, `check`,
//! manifest-driven WASM bundle metrics, and `min_mtime` filtering.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use nativeview_bench_schema::{
    BenchMetric, BenchSnapshot, BenchUnit, CompareOptions, MachineInfo, SCHEMA_VERSION,
    SnapshotKind, parse_history_jsonl, parse_snapshot_json,
};

use super::capture::{CaptureOptions, parse_criterion_dir};
use super::check::run_check;
use super::{run_capture_cmd, run_compare_cmd, run_record_cmd};

static NEXT_TMP_ID: AtomicU64 = AtomicU64::new(1);

fn make_temp_dir(tag: &str) -> PathBuf {
    let id = NEXT_TMP_ID.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "nv-cli-bench-behav-{tag}-{}-{id}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir temp dir");
    dir
}

fn write_wall_snapshot(path: &PathBuf, machine_id: &str, date: &str, ns: f64) {
    let mut snap = BenchSnapshot::new(
        date,
        Some("deadbeef".to_owned()),
        None,
        SnapshotKind::WallClock,
        MachineInfo {
            machine_id: machine_id.to_owned(),
            os: "Darwin".to_owned(),
            arch: "aarch64".to_owned(),
            cpu_model: "Apple M1 Ultra".to_owned(),
        },
    );
    snap.metrics.insert(
        "rust::abi/nv02_wire_encode/1000".to_owned(),
        BenchMetric::latency_ns(
            "abi/nv02_wire_encode/1000",
            "abi/nv02_wire_encode",
            ns,
            Some(50.0),
            None,
            Some(15.0),
        ),
    );
    let json = snap.to_canonical_json_pretty().expect("serialize");
    fs::write(path, json).expect("write snapshot");
}

#[test]
fn capture_cmd_deterministic_and_missing_explicit_paths_error() {
    let tmp = make_temp_dir("capture");
    let out_path = tmp.join("det.json");

    // 1. Deterministic capture produces hardware-independent runtime::nv02_wire metrics only.
    let code = run_capture_cmd(
        Some(&out_path),
        &CaptureOptions {
            kind: SnapshotKind::Deterministic,
            date: Some("2026-12-03".to_owned()),
            ..CaptureOptions::default()
        },
    )
    .expect("deterministic capture");
    assert_eq!(code, 0);
    let snap = parse_snapshot_json(&fs::read_to_string(&out_path).expect("read det"))
        .expect("parse det");
    assert_eq!(snap.kind, SnapshotKind::Deterministic);
    assert!(snap.metrics.contains_key("runtime::nv02_wire/rows_1000_init_bytes"));
    assert!(
        snap.metrics.keys().all(|k| !k.starts_with("runtime::artifact/")),
        "deterministic capture must not include host-dependent native binaries"
    );

    // 2. Missing explicit --wasm-pkg-dir MUST error.
    let err_wasm = run_capture_cmd(
        Some(&out_path),
        &CaptureOptions {
            kind: SnapshotKind::Deterministic,
            wasm_pkg_dir: Some(tmp.join("does-not-exist")),
            ..CaptureOptions::default()
        },
    )
    .expect_err("missing wasm_pkg_dir must fail");
    assert!(err_wasm.contains("WASM pkg directory not found"));

    // 3. Missing explicit --preserve-tolerances MUST error.
    let err_tol = run_capture_cmd(
        Some(&out_path),
        &CaptureOptions {
            kind: SnapshotKind::Deterministic,
            preserve_tolerances: Some(tmp.join("missing-baseline.json")),
            ..CaptureOptions::default()
        },
    )
    .expect_err("missing preserve_tolerances must fail");
    assert!(err_tol.contains("preserve-tolerances baseline not found"));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn compare_cmd_exit_codes_markdown_report_json_and_validation() {
    let tmp = make_temp_dir("compare");
    let base_path = tmp.join("base.json");
    let ok_path = tmp.join("ok.json");
    let reg_path = tmp.join("reg.json");
    let other_host_path = tmp.join("linux.json");
    let bad_path = tmp.join("bad.json");
    let md_path = tmp.join("summary.md");
    let report_path = tmp.join("report.json");

    write_wall_snapshot(&base_path, "darwin-arm64-m1", "2026-12-01", 10_000.0);
    write_wall_snapshot(&ok_path, "darwin-arm64-m1", "2026-12-03", 10_200.0);
    write_wall_snapshot(&reg_path, "darwin-arm64-m1", "2026-12-03", 15_000.0);
    write_wall_snapshot(&other_host_path, "linux-x86_64-ci", "2026-12-03", 99_000.0);

    // Exit 0 on pass + writes markdown and report-json.
    let c0 = run_compare_cmd(
        &base_path,
        &ok_path,
        CompareOptions::default(),
        Some(&md_path.display().to_string()),
        Some(&report_path),
        false,
        SnapshotKind::WallClock,
        false,
        None,
        None,
    )
    .expect("pass compare");
    assert_eq!(c0, 0);
    assert!(fs::read_to_string(&md_path).expect("md").contains("PASS"));
    assert!(fs::read_to_string(&report_path).expect("json").contains("\"verdict\": \"pass\""));

    // Exit 1 on regression.
    let c1 = run_compare_cmd(
        &base_path,
        &reg_path,
        CompareOptions::default(),
        None,
        None,
        false,
        SnapshotKind::WallClock,
        false,
        None,
        None,
    )
    .expect("regression compare");
    assert_eq!(c1, 1);

    // Exit 2 on machine_id mismatch without --skip-on-machine-mismatch, 0 with it.
    let c2 = run_compare_cmd(
        &base_path,
        &other_host_path,
        CompareOptions::default(),
        None,
        None,
        false,
        SnapshotKind::WallClock,
        false,
        None,
        None,
    )
    .expect("mismatch compare");
    assert_eq!(c2, 2);

    let c_skip = run_compare_cmd(
        &base_path,
        &other_host_path,
        CompareOptions::default(),
        None,
        None,
        true,
        SnapshotKind::WallClock,
        false,
        None,
        None,
    )
    .expect("skip mismatch compare");
    assert_eq!(c_skip, 0);

    // Invalid snapshot (retired command_buffer_ key) rejected before comparing.
    let mut bad = BenchSnapshot::new(
        "2026-12-03",
        None,
        None,
        SnapshotKind::WallClock,
        MachineInfo {
            machine_id: "darwin-arm64-m1".to_owned(),
            os: "Darwin".to_owned(),
            arch: "aarch64".to_owned(),
            cpu_model: "Apple M1 Ultra".to_owned(),
        },
    );
    bad.metrics.insert(
        "rust::abi/command_buffer_encode/1000".to_owned(),
        BenchMetric::latency_ns(
            "abi/command_buffer_encode/1000",
            "abi/command_buffer_encode",
            1000.0,
            None,
            None,
            None,
        ),
    );
    fs::write(&bad_path, bad.to_canonical_json_pretty().expect("ser")).expect("write bad");
    let err = run_compare_cmd(
        &base_path,
        &bad_path,
        CompareOptions::default(),
        None,
        None,
        false,
        SnapshotKind::WallClock,
        false,
        None,
        None,
    )
    .expect_err("retired key must be rejected");
    assert!(err.contains("command_buffer_"));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn record_cmd_machine_override_upsert_and_baseline_kind_guard() {
    let tmp = make_temp_dir("record");
    let wall_snap = tmp.join("wall.json");
    let det_snap = tmp.join("det.json");
    let baseline = tmp.join("baseline.json");
    let history = tmp.join("history.jsonl");

    write_wall_snapshot(&wall_snap, "original-host", "2026-12-01", 10_000.0);
    let mut det = BenchSnapshot::new(
        "2026-12-02",
        None,
        None,
        SnapshotKind::Deterministic,
        MachineInfo::deterministic(),
    );
    det.metrics.insert(
        "runtime::nv02_wire/frame0_empty_bytes".to_owned(),
        BenchMetric::deterministic("nv02_wire/frame0_empty_bytes", "nv02_wire", BenchUnit::Bytes, 36.0, None),
    );
    fs::write(&det_snap, det.to_canonical_json_pretty().expect("ser det")).expect("write det");

    // Record wall snapshot with --machine-id override and --update-baseline.
    run_record_cmd(
        Some(&wall_snap),
        &baseline,
        &history,
        true,
        false,
        SnapshotKind::WallClock,
        None,
        None,
        None,
        Some("initial".to_owned()),
        None,
        Some("override-machine".to_owned()),
    )
    .expect("record wall");

    let recorded_base =
        parse_snapshot_json(&fs::read_to_string(&baseline).expect("read base")).expect("parse base");
    assert_eq!(recorded_base.machine.machine_id, "override-machine");
    assert_eq!(recorded_base.schema_version, SCHEMA_VERSION);

    // Upsert same (machine_id, kind, date) updates in place instead of duplicating.
    run_record_cmd(
        Some(&wall_snap),
        &baseline,
        &history,
        false,
        false,
        SnapshotKind::WallClock,
        None,
        None,
        None,
        Some("updated".to_owned()),
        None,
        Some("override-machine".to_owned()),
    )
    .expect("upsert wall");
    let hist = parse_history_jsonl(&fs::read_to_string(&history).expect("read hist")).expect("hist");
    assert_eq!(hist.len(), 1);
    assert_eq!(hist[0].label.as_deref(), Some("updated"));

    // Attempting --update-baseline with a deterministic snapshot over wall_clock baseline MUST fail.
    let kind_err = run_record_cmd(
        Some(&det_snap),
        &baseline,
        &history,
        true,
        false,
        SnapshotKind::Deterministic,
        None,
        None,
        None,
        None,
        None,
        None,
    )
    .expect_err("kind mismatch overwrite must be refused");
    assert!(kind_err.contains("--force-kind"));

    // With --force-kind=true, overwrite succeeds.
    run_record_cmd(
        Some(&det_snap),
        &baseline,
        &history,
        true,
        true,
        SnapshotKind::Deterministic,
        None,
        None,
        None,
        None,
        None,
        None,
    )
    .expect("force-kind overwrite");
    let overwritten =
        parse_snapshot_json(&fs::read_to_string(&baseline).expect("read base")).expect("parse");
    assert_eq!(overwritten.kind, SnapshotKind::Deterministic);

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn check_and_criterion_min_mtime_filtering() {
    let tmp = make_temp_dir("mtime_check");
    let crit_new = tmp.join("criterion/abi/nv02_wire_encode/100/new");
    fs::create_dir_all(&crit_new).expect("mkdir crit");
    fs::write(
        crit_new.join("estimates.json"),
        r#"{"median":{"point_estimate":500.0}}"#,
    )
    .expect("write estimates");
    fs::write(
        crit_new.join("benchmark.json"),
        r#"{"full_id":"abi/nv02_wire_encode/100"}"#,
    )
    .expect("write bench");

    // Cutoff in the future skips older estimates; cutoff 10s in the past keeps fresh ones.
    let future = SystemTime::now() + Duration::from_secs(60);
    let skipped =
        parse_criterion_dir(&tmp.join("criterion"), Some(future), 15.0, 25.0, &BTreeMap::new())
            .expect("future cutoff");
    assert!(skipped.is_empty());

    let past = SystemTime::now()
        .checked_sub(Duration::from_secs(10))
        .unwrap_or(SystemTime::UNIX_EPOCH);
    let kept =
        parse_criterion_dir(&tmp.join("criterion"), Some(past), 15.0, 25.0, &BTreeMap::new())
            .expect("past cutoff");
    assert_eq!(kept.len(), 1);

    // run_check validates live repo baseline + history cleanly.
    let repo_root = nativeview_cli::cargo_env::find_workspace_root();
    let msg = run_check(
        &repo_root,
        &repo_root.join("benchmarks/baseline.json"),
        &repo_root.join("benchmarks/history.jsonl"),
    )
    .expect("repo bench check");
    assert!(msg.starts_with("OK:"));

    let _ = fs::remove_dir_all(&tmp);
}
