//! `[INV:hybrid-wasm-zero-copy-calls]`: generated `_Nv<Pascal>WasmBackend`s (backing
//! `<Pascal>Client.fromWasm(...)` for JS -> Rust `wasm32` exports) stage arguments in the
//! `DirectWasmHost` scratch and decode results in place, so their method bodies hold no per-call
//! copy, buffer, allocation, or closure registration.

use std::path::{Path, PathBuf};

use nativeview_codegen::{HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec_file};

/// Tokens that mean a per-call copy, JS buffer, or wasm allocation.
const BANNED: &[&str] = &[
    ".slice(",
    "toBytes(",
    "nv_hybrid_alloc",
    "nv_hybrid_free",
    "new Uint8Array",
    "new DataView",
    "new _nv.WireWriter",
    "new _nv.WireReader",
];

/// `(class, banned token)` for every `_Nv<Pascal>WasmBackend` body in `ts` holding a banned token.
fn copying_wasm_clients(ts: &str) -> Vec<(String, &'static str)> {
    let mut found = Vec::new();
    for class in ts.split("class ").skip(1) {
        let Some((name, body)) = class.split_once(' ') else { continue };
        if !(name.starts_with("_Nv") && name.ends_with("WasmBackend")) {
            continue;
        }
        let body = body.split("\nexport ").next().unwrap_or(body);
        found.extend(BANNED.iter().filter(|t| body.contains(**t)).map(|t| (name.to_owned(), *t)));
    }
    found
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// Every spec carrying an `impl = "rust"` module: production `spec.rs` files and the codegen
/// fixtures that exercise every crossing shape.
fn rust_impl_specs() -> Vec<(PathBuf, String)> {
    let root = workspace_root();
    let mut paths: Vec<PathBuf> = std::fs::read_dir(root.join("packages/modules"))
        .expect("read packages/modules")
        .flatten()
        .map(|e| e.path().join("src/spec.rs"))
        .collect();
    paths.push(root.join("packages/core/codegen/tests/fixtures/direct_services.rs"));
    paths.push(root.join("packages/core/codegen/tests/fixtures/hybrid_bench/spec.rs"));
    paths
        .into_iter()
        .filter_map(|p| std::fs::read_to_string(&p).ok().map(|src| (p, src)))
        .filter(|(_, src)| src.contains("impl = \"rust\""))
        .collect()
}

/// [INV:hybrid-wasm-zero-copy-calls] every generated `_Nv<Pascal>WasmBackend` body is free of
/// per-call copies, buffers, and wasm allocations.
#[test]
fn generated_direct_wasm_clients_have_zero_copy_hot_paths() {
    let specs = rust_impl_specs();
    assert!(specs.len() >= 3, "expected storage + codegen fixtures, found {}", specs.len());
    let mut clients = 0;
    for (path, _src) in specs {
        let spec = parse_hybrid_rust_spec_file(&path)
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let ts = generate_hybrid_target(&spec, HybridTarget::TypeScript).expect("generate TS");
        let content = &ts.files[0].content;
        clients += content.matches("WasmBackend implements").count();
        let found = copying_wasm_clients(content);
        assert!(found.is_empty(), "{}: per-call copies in {found:?}", path.display());
    }
    assert!(clients >= 3, "expected generated _Nv*WasmBackend classes, found {clients}");
}

/// [INV:hybrid-wasm-zero-copy-calls] the scanner flags each banned token inside a backend body
/// and ignores the same token outside `_Nv*WasmBackend` classes.
#[test]
fn copying_wasm_client_scanner_detects_banned_tokens() {
    let bad = "class _NvFooWasmBackend implements X {\n  f() { return this.buf.slice(0); }\n}\nexport class FooClient {\n  g() { return w.toBytes(); }\n}\n";
    assert_eq!(copying_wasm_clients(bad), vec![("_NvFooWasmBackend".to_owned(), ".slice(")]);
    let good = "class _NvFooWasmBackend implements X {\n  f() { return _h.ok(_f); }\n}\n";
    assert!(copying_wasm_clients(good).is_empty());
}
