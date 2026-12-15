//! `nv bench check`: validates `benchmarks/baseline.json` and `benchmarks/history.jsonl`
//! against v2 schema rules and live `packages/tools/bench/benches/*.rs` benchmark prefixes.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use nativeview_bench_schema::{
    ValidationIssue, parse_snapshot_json, validate_history_jsonl, validate_snapshot,
};

/// Discovers live Criterion group/function prefixes declared in `packages/tools/bench/benches/*.rs`.
pub(crate) fn discover_live_rust_bench_prefixes(repo_root: &Path) -> Result<Vec<String>, String> {
    let benches_dir = repo_root.join("packages/tools/bench/benches");
    if !benches_dir.is_dir() {
        return Err(format!(
            "benchmark directory not found: {}",
            benches_dir.display()
        ));
    }

    let mut prefixes = BTreeSet::new();
    collect_bench_prefixes_recursive(&benches_dir, &mut prefixes)?;

    Ok(prefixes.into_iter().collect())
}

fn collect_bench_prefixes_recursive(dir: &Path, prefixes: &mut BTreeSet<String>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("read {}: {e}", dir.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_bench_prefixes_recursive(&path, prefixes)?;
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let src = fs::read_to_string(&path)
            .map_err(|e| format!("read {}: {e}", path.display()))?;
        extract_bench_prefixes_from_source(&src, prefixes);
    }
    Ok(())
}

fn insert_prefix(lit: &str, out: &mut BTreeSet<String>) {
    let prefix = lit.split('{').next().unwrap_or(lit).trim_end_matches('/');
    if !prefix.is_empty() {
        out.insert(prefix.to_owned());
    }
}

fn extract_bench_prefixes_from_source(src: &str, out: &mut BTreeSet<String>) {
    // Strip `//` line comments while keeping multi-line calls (`bench_case(\n c,\n "...")`)
    // intact so rustfmt line wrapping never hides a live benchmark group/function prefix.
    let mut cleaned = String::with_capacity(src.len());
    for line in src.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("//") {
            continue;
        }
        cleaned.push_str(trimmed);
        cleaned.push(' ');
    }
    for needle in ["benchmark_group(", "c.bench_function(", "bench_case("] {
        let mut cursor = cleaned.as_str();
        while let Some(pos) = cursor.find(needle) {
            let rest = &cursor[pos + needle.len()..];
            let call_end = rest.find(')').unwrap_or(rest.len());
            if let Some(lit) = extract_first_quoted_string(&rest[..call_end]) {
                insert_prefix(lit, out);
            }
            cursor = rest;
        }
    }
}

fn extract_first_quoted_string(s: &str) -> Option<&str> {
    let start = s.find('"')?;
    let after = &s[start + 1..];
    let end = after.find('"')?;
    Some(&after[..end])
}

/// Validates baseline and history files against v2 schema and live `nativeview-bench` prefixes.
pub(crate) fn run_check(
    repo_root: &Path,
    baseline_path: &Path,
    history_path: &Path,
) -> Result<String, String> {
    let live_prefixes = discover_live_rust_bench_prefixes(repo_root)?;
    let mut issues: Vec<ValidationIssue> = Vec::new();

    let baseline_raw = fs::read_to_string(baseline_path)
        .map_err(|e| format!("read {}: {e}", baseline_path.display()))?;
    let baseline = parse_snapshot_json(&baseline_raw).map_err(|e| e.0)?;
    issues.extend(validate_snapshot(
        &baseline,
        &baseline_path.display().to_string(),
        Some(&live_prefixes),
    ));

    let history_raw = fs::read_to_string(history_path)
        .map_err(|e| format!("read {}: {e}", history_path.display()))?;
    issues.extend(validate_history_jsonl(
        &history_raw,
        &history_path.display().to_string(),
        Some(&live_prefixes),
    ));

    if !issues.is_empty() {
        let mut msg = format!("{} benchmark v2 validation issue(s) found:\n", issues.len());
        for issue in &issues {
            msg.push_str(&format!(
                "  - {}:{}: {} [{}]\n",
                issue.path, issue.line, issue.reason, issue.snippet
            ));
        }
        return Err(msg.trim_end().to_owned());
    }

    let history_lines = history_raw.lines().filter(|l| !l.trim().is_empty()).count();
    Ok(format!(
        "OK: {} ({} metrics, kind={}, machine={}) and {} ({} snapshots) pass v2 schema & live nativeview-bench prefix checks ({} live prefixes).",
        baseline_path.display(),
        baseline.metrics.len(),
        baseline.kind,
        baseline.machine.machine_id,
        history_path.display(),
        history_lines,
        live_prefixes.len(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bench::capture::{
        collect_wasm_bundle_metrics, parse_criterion_dir, parse_cxx_json,
    };
    use nativeview_bench_schema::{DEFAULT_MICROBENCH_TOLERANCE_PCT, DEFAULT_THRESHOLD_PCT};
    use std::collections::BTreeMap;

    #[test]
    fn extract_bench_prefixes_handles_groups_format_macros_and_top_level_benches() {
        let sample = r#"
            let mut g = c.benchmark_group("abi/nv02_wire_encode");
            let mut d = c.benchmark_group(format!("store_handoff/{label}"));
            c.bench_function("shortcut_resolve_hit_16_bindings", |b| {});
            c.bench_function(&format!("input_dispatch/{name}"), |b| {});
            bench_case(c, "skia_plugin/canvas_recorded", &id, fx);
            // c.benchmark_group("commented_out_should_be_ignored");
        "#;
        let mut out = BTreeSet::new();
        extract_bench_prefixes_from_source(sample, &mut out);
        assert!(out.contains("abi/nv02_wire_encode"));
        assert!(out.contains("store_handoff"));
        assert!(out.contains("shortcut_resolve_hit_16_bindings"));
        assert!(out.contains("input_dispatch"));
        assert!(out.contains("skia_plugin/canvas_recorded"));
        assert!(!out.contains("commented_out_should_be_ignored"));
    }

    #[test]
    fn parse_criterion_cxx_and_wasm_collectors_produce_valid_v2_metrics() {
        let tmp = std::env::temp_dir().join(format!("nv-cli-bench-cap-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let crit_new = tmp.join("criterion/abi/nv02_wire_encode/1000/new");
        fs::create_dir_all(&crit_new).expect("mkdir criterion");
        fs::write(
            crit_new.join("estimates.json"),
            r#"{"median":{"point_estimate":21170.5},"std_dev":{"point_estimate":120.25}}"#,
        )
        .expect("write estimates");
        fs::write(
            crit_new.join("benchmark.json"),
            r#"{"full_id":"abi/nv02_wire_encode/1000"}"#,
        )
        .expect("write benchmark.json");

        let rust_metrics = parse_criterion_dir(
            &tmp.join("criterion"),
            None,
            DEFAULT_THRESHOLD_PCT,
            DEFAULT_MICROBENCH_TOLERANCE_PCT,
            &BTreeMap::new(),
        )
        .expect("parse criterion");
        let m = rust_metrics
            .get("rust::abi/nv02_wire_encode/1000")
            .expect("rust metric");
        assert_eq!(m.value, 21170.5);
        assert_eq!(m.std_dev, Some(120.25));
        assert_eq!(m.group, "abi/nv02_wire_encode");

        let cxx_raw = r#"{"suite":"nv_host_cxx_bench","benchmarks":[{"name":"scene_read_dirty_10_of_1000","p50_ns":15.8,"ops_per_sec":63151247.2}]}"#;
        let cxx_metrics = parse_cxx_json(
            cxx_raw,
            DEFAULT_THRESHOLD_PCT,
            DEFAULT_MICROBENCH_TOLERANCE_PCT,
            &BTreeMap::new(),
        )
        .expect("parse cxx");
        let cm = cxx_metrics
            .get("cxx::scene_read_dirty_10_of_1000")
            .expect("cxx metric");
        assert_eq!(cm.tolerance_pct, Some(25.0));

        let studio_dir = tmp.join("pkg/studio");
        let active_hash = studio_dir.join("abcdef0123456789");
        let stale_hash = studio_dir.join("0000000000000000");
        fs::create_dir_all(&active_hash).expect("mkdir active studio");
        fs::create_dir_all(&stale_hash).expect("mkdir stale studio");
        fs::write(
            studio_dir.join("manifest.json"),
            r#"{"js":"abcdef0123456789/nativeview_web_shell.js","wasm":"abcdef0123456789/nativeview_web_shell_bg.wasm"}"#,
        )
        .expect("write manifest");
        fs::write(active_hash.join("nativeview_web_shell_bg.wasm"), vec![0u8; 400_000])
            .expect("write wasm");
        fs::write(active_hash.join("nativeview_web_shell_bg.wasm.br"), vec![0u8; 290_000])
            .expect("write br");
        // Stale hash dir & dotfiles must NOT be double-counted.
        fs::write(stale_hash.join("nativeview_web_shell_bg.wasm"), vec![0u8; 999_999])
            .expect("write stale wasm");
        fs::write(stale_hash.join("nativeview_web_shell_bg.wasm.br"), vec![0u8; 999_999])
            .expect("write stale br");
        let stage_dir = active_hash.join(".stage-tmp");
        fs::create_dir_all(&stage_dir).expect("mkdir stage");
        fs::write(stage_dir.join("tmp.wasm.br"), vec![0u8; 111_111]).expect("write stage");

        let wasm_metrics = collect_wasm_bundle_metrics(&tmp.join("pkg"));
        let wm = wasm_metrics
            .get("wasm::web-shell/studio/total.brotli")
            .expect("wasm brotli");
        assert_eq!(wm.value, 290_000.0);
        assert_eq!(wm.budget, Some(358_400.0));

        let _ = fs::remove_dir_all(&tmp);
    }
}
