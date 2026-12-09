//! Call-cost benchmark of the generated TypeScript/WASM hybrid bindings on a real optimized
//! `wasm32-unknown-unknown` Rust module in Node (`fixtures/hybrid_bench/`): time per call and JS
//! heap + `ArrayBuffer` bytes allocated per call, per crossing shape and direction.
//!
//! `cargo test -p nativeview-codegen --test hybrid_ts_wasm_bench -- --ignored --nocapture` prints
//! the table (`NV_BENCH_FILTER=<substring>`, `NV_BENCH_SCALE=<factor>` narrow / lengthen a run).

use crate::common;

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::common::rustc::Rustc;
use nativeview_codegen::{HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec};

const SPEC: &str = include_str!("../../../fixtures/hybrid_bench/spec.rs");
const PROVIDER: &str = include_str!("../../../fixtures/hybrid_bench/provider.rs");
const DRIVER: &str = include_str!("../../../fixtures/hybrid_bench/driver.ts");

/// One measured case of the driver's `NV_BENCH_JSON` line.
struct BenchRow {
    name: String,
    ns_per_call: f64,
    bytes_per_call: f64,
    wasm_allocs_per_call: f64,
    rust_allocs_per_call: f64,
    gcs: u64,
}

/// Builds the bench module (optimized), generates its TypeScript, and returns the bench directory
/// and the `@nativeview/host` resolve hook, or `None` when `node` is missing.
fn prepare(tag: &str) -> Option<(PathBuf, PathBuf)> {
    if !common::require_tool("node") {
        return None;
    }
    let rustc = Rustc::locate_wasm32_release()
        .expect("wasm32-unknown-unknown target must be installed for the hybrid TS/WASM bench");
    let dir = std::env::temp_dir().join(format!("nv_hybrid_ts_bench_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create bench dir");
    let hook = common::ts::prepare_offline_host_ts_pkg(&dir);

    let spec = parse_hybrid_rust_spec(SPEC).expect("parse bench spec");
    generate_hybrid_target(&spec, HybridTarget::TypeScript)
        .expect("generate TS")
        .write_to_dir(&dir)
        .expect("write TS");
    let rust_out = generate_hybrid_target(&spec, HybridTarget::Rust).expect("generate Rust");
    rust_out.write_to_dir(&dir).expect("write Rust");

    let opt = ["--target=wasm32-unknown-unknown", "-C", "opt-level=3"];
    let lib = dir.join("libhybrid_bench.rlib");
    let lib_args = [&opt[..], &["--crate-type=lib", "--crate-name=hybrid_bench"]].concat();
    rustc.build(&dir, &lib_args, &[], &dir.join(&rust_out.files[0].relative_path), &lib);
    let provider = dir.join("provider.rs");
    std::fs::write(&provider, PROVIDER).expect("write provider");
    let cdylib_args = [&opt[..], &["--crate-type=cdylib"]].concat();
    let test_support = rustc.dep_rlib("nativeview_test_support");
    let externs = [("hybrid_bench", lib.as_path()), ("nativeview_test_support", test_support.as_path())];
    rustc.build(&dir, &cdylib_args, &externs, &provider, &dir.join("bench.wasm"));

    std::fs::write(dir.join("package.json"), "{\"type\":\"module\"}\n").expect("write package.json");
    std::fs::write(dir.join("driver.ts"), DRIVER).expect("write driver");
    Some((dir, hook))
}

/// Runs the driver with a 1 GiB semi-space (no scavenge inside a measured window) and parses it.
fn run(dir: &Path, hook: &Path, scale: &str, filter: &str) -> Vec<BenchRow> {
    let mut cmd = Command::new("node");
    cmd.args(["--expose-gc", "--min-semi-space-size=1024", "--max-semi-space-size=1024"])
        .arg("--import")
        .arg(hook)
        .arg(dir.join("driver.ts"))
        .env("NV_BENCH_SCALE", std::env::var("NV_BENCH_SCALE").unwrap_or_else(|_| scale.to_owned()))
        .env("NV_BENCH_FILTER", std::env::var("NV_BENCH_FILTER").unwrap_or_else(|_| filter.to_owned()));
    let out = cmd.output().expect("run node bench driver");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "bench driver failed:\nstdout:\n{stdout}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json = stdout
        .lines()
        .find_map(|l| l.strip_prefix("NV_BENCH_JSON "))
        .expect("driver prints NV_BENCH_JSON");
    parse_rows(json)
}

/// Minimal parser for the driver's flat `[{"name":..,"nsPerCall":..,..}]` array.
fn parse_rows(json: &str) -> Vec<BenchRow> {
    let field = |obj: &str, key: &str| -> String {
        let start = obj.find(&format!("\"{key}\":")).expect("bench field") + key.len() + 3;
        let rest = &obj[start..];
        let end = rest.find([',', '}']).unwrap_or(rest.len());
        rest[..end].trim_matches('"').to_owned()
    };
    json.trim_start_matches('[')
        .trim_end_matches(']')
        .split("},{")
        .map(|obj| BenchRow {
            name: field(obj, "name"),
            ns_per_call: field(obj, "nsPerCall").parse().expect("nsPerCall"),
            bytes_per_call: field(obj, "bytesPerCall").parse().expect("bytesPerCall"),
            wasm_allocs_per_call: field(obj, "wasmAllocsPerCall").parse().expect("wasmAllocsPerCall"),
            rust_allocs_per_call: field(obj, "rustAllocsPerCall").parse().expect("rustAllocsPerCall"),
            gcs: field(obj, "gcs").parse().expect("gcs"),
        })
        .collect()
}

#[test]
#[ignore = "benchmark: run with --ignored --nocapture"]
fn hybrid_ts_wasm_bench() {
    let Some((dir, hook)) = prepare("bench") else {
        return;
    };
    let rows = run(&dir, &hook, "1", "");
    println!("| case | ns/call (median of 5) | JS B/call | nv_hybrid_alloc/call | Rust allocs/call | GCs in window |");
    println!("|---|---:|---:|---:|---:|---:|");
    for r in &rows {
        println!(
            "| {} | {:.1} | {:.0} | {:.2} | {:.2} | {} |",
            r.name, r.ns_per_call, r.bytes_per_call, r.wasm_allocs_per_call, r.rust_allocs_per_call, r.gcs
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The per-call budget a `DirectWasmClient` crossing may spend, in JS heap + `ArrayBuffer` bytes
/// and `nv_hybrid_alloc` calls (arguments beyond the 64 KiB scratch spill once).
fn rust_case_budget(name: &str, payload: f64) -> (f64, f64) {
    let spills = matches!(name, "rust/str_in/utf8/65536" | "rust/bytes_in/1048576");
    let allocs = if spills { 1.0 } else { 0.0 };
    let js_bytes = match name {
        // The result itself (UTF-16 or Latin-1 string, or a byte copy) plus a constant.
        n if n.starts_with("rust/str_out/") => 2.0 * payload + 1024.0,
        n if n.starts_with("rust/bytes_out/") => payload + 1024.0,
        // A spilled string also encodes its remainder from a `substring`.
        _ if spills => 1024.0,
        // `encodeInto`'s `{ read, written }` result plus its destination `subarray`.
        n if n.starts_with("rust/str_in/") => 256.0,
        "rust/struct" => 512.0,
        _ => 32.0,
    };
    (js_bytes, allocs)
}

/// `[INV:hybrid-wasm-zero-copy-calls]`: generated `DirectWasmClient`s stage every argument in the
/// `DirectWasmHost` scratch and decode every result in place; per call they allocate no wasm
/// memory (beyond arguments larger than the scratch) and no JS buffers beyond the result itself.
#[test]
fn direct_wasm_client_calls_stay_within_allocation_budget() {
    let Some((dir, hook)) = prepare("guard") else {
        return;
    };
    let rows = run(&dir, &hook, "0.02", "rust/");
    assert!(rows.len() > 20, "every rust case ran");
    for r in &rows {
        let (js_budget, alloc_budget) = rust_case_budget(&r.name, payload_of(&r.name));
        assert_eq!(r.gcs, 0, "{}: a GC ran inside the measured window; the budget would be meaningless", r.name);
        assert!(
            r.wasm_allocs_per_call <= alloc_budget,
            "{}: {} nv_hybrid_alloc per call (budget {alloc_budget})",
            r.name,
            r.wasm_allocs_per_call
        );
        assert!(
            r.bytes_per_call <= js_budget,
            "{}: {:.0} JS bytes per call (budget {js_budget})",
            r.name,
            r.bytes_per_call
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Payload bytes of a case from its name (`…/<utf-16 units or bytes>`), `0` for scalar cases.
fn payload_of(name: &str) -> f64 {
    let n: f64 = name.rsplit('/').next().and_then(|t| t.parse().ok()).unwrap_or(0.0);
    if name.contains("/utf8/") { 3.0 * n } else { n }
}
