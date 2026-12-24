//! End-to-end tests for pure-Rust multi-chunk `wasm-split`:
//! - Zero-overhead no-op on modules without `__nv_split_*` exports.
//! - Multi-chunk exclusive call-graph partitioning with zero code duplication (shared helpers
//!   between Primary and chunks, or between 2+ chunks, stay in Primary).
//! - Growing an existing `__indirect_function_table` vs creating a new dispatch table.
//! - `wasmparser::Validator` verification of Primary + all Secondary chunks.
//! - Live Node.js `WebAssembly.instantiate` execution verifying shared linear memory, mutable
//!   globals, trampolines, and lazy chunk instantiation.
//! - Full `pack_web_bundle` integration: `AssetManifest.wasm_chunks`, `.br`/`.gz`/SRI, non-preload
//!   guarantee in `WebBootPlan::head_link_entries()`, and live Node.js execution of the emitted
//!   `__nvHost.loadChunk` helper with in-flight promise deduplication, `prefetchChunk`, and SRI.
#![cfg(test)]

use std::borrow::Cow;
use std::fs;
use std::process::Command;

use nativeview_web_delivery::boot_plan::WebBootPlan;
use nativeview_web_pack::manifest_json::decode_asset_manifest;
use nativeview_web_pack::wasm_opt::WasmOptOptions;
use nativeview_web_pack::wasm_split::{SplitResult, split_wasm_module};
use nativeview_web_pack::{BundleInput, PackOptions, pack_web_bundle};
use wasm_encoder::{
    CodeSection, ConstExpr, CustomSection, DataSection, ElementSection, Elements, ExportKind,
    ExportSection, Function, FunctionSection, GlobalSection, GlobalType, Instruction, MemArg,
    MemorySection, MemoryType, Module, RefType, TableSection, TableType, TypeSection, ValType,
};
use wasmparser::{Parser, Payload, Validator, WasmFeatures};

fn memarg(offset: u64) -> MemArg {
    MemArg {
        offset,
        align: 2,
        memory_index: 0,
    }
}

/// Synthesizes a valid multi-function WASM module with:
/// - Memory 0 (1 page) + active data at offset 0
/// - Existing funcref table 0 (initial 1, slot 0 = `main_cb`)
/// - Mutable global 0 (`i32`, initial 1000)
/// - Func 0: `shared_helper(x) -> global0 + x * 2`
/// - Func 1: `main_cb(x) -> x + 7` (in table slot 0)
/// - Func 2: `main(x)` (exported): stores `x * 3` at mem[64], returns `shared_helper(x) + call_indirect(0, x)`
/// - Func 3: `cross_chunk_shared(x) -> x + 50` (called by BOTH alpha and beta, NOT main -> stays in Primary)
/// - Func 4: `alpha_exclusive(x)` (exclusive to alpha): loads mem[64], adds `x * 10 + 3` + padding ops,
///   stores `x + 111` at mem[68], increments global 0 by 5, returns sum
/// - Func 5: `__nv_split_alpha(x)` (exported): returns `alpha_exclusive(x) + shared_helper(x) + cross_chunk_shared(x)`
/// - Func 6: `beta_exclusive(x)` (exclusive to beta): loads mem[68], multiplies by `x`, adds `shared_helper(1)` + padding ops,
///   stores result at mem[72], returns result
/// - Func 7: `__nv_split_beta(x)` (exported): returns `beta_exclusive(x) + shared_helper(x) + cross_chunk_shared(x)`
fn build_multi_chunk_wasm() -> Vec<u8> {
    let mut m = Module::new();

    // Type 0: (i32) -> i32
    let mut types = TypeSection::new();
    types.ty().function([ValType::I32], [ValType::I32]);
    m.section(&types);

    // 8 defined functions, all type 0
    let mut funcs = FunctionSection::new();
    for _ in 0..8 {
        funcs.function(0);
    }
    m.section(&funcs);

    // Existing funcref table with 1 slot (slot 0 = main_cb)
    let mut tables = TableSection::new();
    tables.table(TableType {
        element_type: RefType::FUNCREF,
        minimum: 1,
        maximum: Some(8),
        table64: false,
        shared: false,
    });
    m.section(&tables);

    // Memory 0 (1..4 pages)
    let mut mems = MemorySection::new();
    mems.memory(MemoryType {
        minimum: 1,
        maximum: Some(4),
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    m.section(&mems);

    // Mutable global 0 = 1000
    let mut globals = GlobalSection::new();
    globals.global(
        GlobalType {
            val_type: ValType::I32,
            mutable: true,
            shared: false,
        },
        &ConstExpr::i32_const(1000),
    );
    m.section(&globals);

    // Exports: main, __nv_split_alpha, __nv_split_beta (intentionally omit memory/table exports
    // so wasm-split must also add them!)
    let mut exports = ExportSection::new();
    exports.export("main", ExportKind::Func, 2);
    exports.export("__nv_split_alpha", ExportKind::Func, 5);
    exports.export("__nv_split_beta", ExportKind::Func, 7);
    m.section(&exports);

    // Element segment: table[0] = func 1 (`main_cb`)
    let mut elems = ElementSection::new();
    elems.active(
        Some(0),
        &ConstExpr::i32_const(0),
        Elements::Functions(Cow::Borrowed(&[1])),
    );
    m.section(&elems);

    let mut code = CodeSection::new();

    // Func 0: shared_helper(x) -> global0 + x * 2
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::GlobalGet(0));
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(2));
        f.instruction(&Instruction::I32Mul);
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }

    // Func 1: main_cb(x) -> x + 7
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(7));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }

    // Func 2: main(x) -> mem[64] = x * 3; return shared_helper(x) + call_indirect(0, x)
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::I32Const(64));
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(3));
        f.instruction(&Instruction::I32Mul);
        f.instruction(&Instruction::I32Store(memarg(0)));
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::Call(0));
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(0));
        f.instruction(&Instruction::CallIndirect {
            type_index: 0,
            table_index: 0,
        });
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }

    // Func 3: cross_chunk_shared(x) -> x + 50
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(50));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }

    // Func 4: alpha_exclusive(x)
    {
        let mut f = Function::new([(1, ValType::I32)]);
        // mem[68] = x + 111
        f.instruction(&Instruction::I32Const(68));
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(111));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::I32Store(memarg(0)));
        // global0 += 5
        f.instruction(&Instruction::GlobalGet(0));
        f.instruction(&Instruction::I32Const(5));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::GlobalSet(0));
        // acc = mem[64] + x * 10 + 3
        f.instruction(&Instruction::I32Const(64));
        f.instruction(&Instruction::I32Load(memarg(0)));
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(10));
        f.instruction(&Instruction::I32Mul);
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::I32Const(3));
        f.instruction(&Instruction::I32Add);
        // Add non-trivial body bytes so Primary strictly shrinks when alpha_exclusive is split out.
        for _ in 0..32 {
            f.instruction(&Instruction::I32Const(1));
            f.instruction(&Instruction::I32Add);
            f.instruction(&Instruction::I32Const(1));
            f.instruction(&Instruction::I32Sub);
        }
        f.instruction(&Instruction::LocalSet(1));
        f.instruction(&Instruction::LocalGet(1));
        f.instruction(&Instruction::End);
        code.function(&f);
    }

    // Func 5: __nv_split_alpha(x) -> alpha_exclusive(x) + shared_helper(x) + cross_chunk_shared(x)
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::Call(4));
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::Call(0));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::Call(3));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }

    // Func 6: beta_exclusive(x) -> res = mem[68] * x + shared_helper(1); mem[72] = res; return res
    {
        let mut f = Function::new([(1, ValType::I32)]);
        f.instruction(&Instruction::I32Const(68));
        f.instruction(&Instruction::I32Load(memarg(0)));
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Mul);
        f.instruction(&Instruction::I32Const(1));
        f.instruction(&Instruction::Call(0));
        f.instruction(&Instruction::I32Add);
        for _ in 0..32 {
            f.instruction(&Instruction::I32Const(2));
            f.instruction(&Instruction::I32Add);
            f.instruction(&Instruction::I32Const(2));
            f.instruction(&Instruction::I32Sub);
        }
        f.instruction(&Instruction::LocalTee(1));
        f.instruction(&Instruction::Drop);
        f.instruction(&Instruction::I32Const(72));
        f.instruction(&Instruction::LocalGet(1));
        f.instruction(&Instruction::I32Store(memarg(0)));
        f.instruction(&Instruction::LocalGet(1));
        f.instruction(&Instruction::End);
        code.function(&f);
    }

    // Func 7: __nv_split_beta(x) -> beta_exclusive(x) + shared_helper(x) + cross_chunk_shared(x)
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::Call(6));
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::Call(0));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::Call(3));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }

    m.section(&code);

    // Active data segment in memory 0 at offset 0
    let mut datas = DataSection::new();
    datas.active(0, &ConstExpr::i32_const(0), b"NV_SPLIT".iter().copied());
    m.section(&datas);

    let bytes = m.finish();
    Validator::new_with_features(WasmFeatures::default())
        .validate_all(&bytes)
        .expect("synthetic input WASM must be valid");
    bytes
}

fn count_defined_funcs(wasm: &[u8]) -> usize {
    for payload in Parser::new(0).parse_all(wasm) {
        if let Payload::FunctionSection(reader) = payload.expect("parse") {
            return reader.count() as usize;
        }
    }
    0
}

fn run_node_json(script: &str) -> serde_json::Value {
    let output = Command::new("node")
        .arg("--input-type=module")
        .arg("-e")
        .arg(script)
        .output()
        .expect("spawn node");
    assert!(
        output.status.success(),
        "node failed (status={}):\nstdout:\n{}\nstderr:\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    serde_json::from_slice(&output.stdout).expect("parse node JSON stdout")
}

#[test]
fn unsplit_module_returns_noop() {
    let mut m = Module::new();
    let mut types = TypeSection::new();
    types.ty().function([], [ValType::I32]);
    m.section(&types);
    let mut funcs = FunctionSection::new();
    funcs.function(0);
    m.section(&funcs);
    let mut exports = ExportSection::new();
    exports.export("answer", ExportKind::Func, 0);
    m.section(&exports);
    let mut code = CodeSection::new();
    let mut f = Function::new([]);
    f.instruction(&Instruction::I32Const(42));
    f.instruction(&Instruction::End);
    code.function(&f);
    m.section(&code);

    let res = split_wasm_module(&m.finish()).expect("split");
    assert_eq!(res, SplitResult::Unsplit);
}

#[test]
fn multi_chunk_split_validates_partitions_and_executes_live_in_node() {
    let input = build_multi_chunk_wasm();
    let SplitResult::Split(out) = split_wasm_module(&input).expect("split multi-chunk") else {
        panic!("expected SplitResult::Split");
    };

    // 1. Validate Primary + both Secondary chunks with wasmparser::Validator.
    Validator::new_with_features(WasmFeatures::default())
        .validate_all(&out.primary)
        .expect("primary must validate");
    assert_eq!(out.chunks.len(), 2);
    let alpha = &out.chunks["alpha"];
    let beta = &out.chunks["beta"];
    Validator::new_with_features(WasmFeatures::default())
        .validate_all(&alpha.wasm)
        .expect("chunk_alpha must validate");
    Validator::new_with_features(WasmFeatures::default())
        .validate_all(&beta.wasm)
        .expect("chunk_beta must validate");

    // 2. Partitioning invariants: zero duplication, exclusive functions AND cross-chunk shared
    //    functions (unreachable from Primary) are dropped from Primary into lazy chunks / shared.wasm.
    let shared = out
        .shared
        .as_ref()
        .expect("cross_chunk_shared must be extracted into shared.wasm");
    Validator::new_with_features(WasmFeatures::default())
        .validate_all(&shared.wasm)
        .expect("shared.wasm must validate");
    assert_eq!(out.total_defined_funcs, 8);
    assert_eq!(out.primary_defined_funcs, 5); // 8 - alpha_exclusive - beta_exclusive - cross_chunk_shared
    assert_eq!(count_defined_funcs(&out.primary), 5);
    assert_eq!(shared.shared_funcs, 1); // cross_chunk_shared
    assert_eq!(count_defined_funcs(&shared.wasm), 1);
    assert_eq!(alpha.exclusive_funcs, 2); // __nv_split_alpha + alpha_exclusive
    assert_eq!(count_defined_funcs(&alpha.wasm), 2);
    assert_eq!(alpha.imported_shared_funcs, 1);
    assert!(alpha.depends_on_shared);
    assert_eq!(beta.exclusive_funcs, 2); // __nv_split_beta + beta_exclusive
    assert_eq!(count_defined_funcs(&beta.wasm), 2);
    assert_eq!(beta.imported_shared_funcs, 1);
    assert!(beta.depends_on_shared);
    assert!(
        out.primary.len() < input.len(),
        "Primary ({} B) should be strictly smaller than input ({} B)",
        out.primary.len(),
        input.len(),
    );
    assert_eq!(alpha.table_slot, 1); // slot 0 preserved for main_cb
    assert_eq!(beta.table_slot, 2);

    // 3. Live Node.js WebAssembly.instantiate verification!
    let tmp = tempfile::tempdir().expect("tempdir");
    let primary_path = tmp.path().join("primary.wasm");
    let shared_path = tmp.path().join("shared.wasm");
    let alpha_path = tmp.path().join("chunk_alpha.wasm");
    let beta_path = tmp.path().join("chunk_beta.wasm");
    fs::write(&primary_path, &out.primary).expect("write primary");
    fs::write(&shared_path, &shared.wasm).expect("write shared");
    fs::write(&alpha_path, &alpha.wasm).expect("write alpha");
    fs::write(&beta_path, &beta.wasm).expect("write beta");

    let script = format!(
        r#"
import fs from "node:fs";
const pBytes = fs.readFileSync({primary:?});
const sBytes = fs.readFileSync({shared:?});
const aBytes = fs.readFileSync({alpha:?});
const bBytes = fs.readFileSync({beta:?});

const {{ instance: primary }} = await WebAssembly.instantiate(pBytes, {{}});
const mem = new Int32Array(primary.exports.memory.buffer);
const header = new TextDecoder().decode(new Uint8Array(primary.exports.memory.buffer, 0, 8));

// main(10): mem[64] = 30; shared_helper(10) = 1000 + 20 = 1020; main_cb(10) = 17 => 1037
const mainRes = primary.exports.main(10);
const mem64 = mem[64 / 4];

// Calling __nv_split_alpha before loading chunk_alpha must trap (uninitialized table slot).
let trappedBeforeLoad = false;
try {{
  primary.exports.__nv_split_alpha(10);
}} catch (e) {{
  trappedBeforeLoad = e instanceof WebAssembly.RuntimeError;
}}

// Lazy-instantiate shared.wasm once against Primary, then alpha + beta against Primary + Shared.
const {{ instance: shared }} = await WebAssembly.instantiate(sBytes, {{ __nv_split_env: primary.exports }});
await WebAssembly.instantiate(aBytes, {{ __nv_split_env: primary.exports, __nv_split_shared: shared.exports }});
// alpha_exclusive(10): mem[68] = 121; global0 becomes 1005; returns mem[64](30) + 100 + 3 = 133
// shared_helper(10): global0(1005) + 20 = 1025
// cross_chunk_shared(10): 60
// total = 133 + 1025 + 60 = 1218
const alphaRes = primary.exports.__nv_split_alpha(10);
const mem68 = mem[68 / 4];

// Lazy-instantiate chunk_beta against the SAME Primary + Shared exports.
await WebAssembly.instantiate(bBytes, {{ __nv_split_env: primary.exports, __nv_split_shared: shared.exports }});
// beta_exclusive(3): mem[68](121) * 3 + shared_helper(1)(1005 + 2 = 1007) = 363 + 1007 = 1370; mem[72] = 1370
// shared_helper(3): 1005 + 6 = 1011
// cross_chunk_shared(3): 53
// total = 1370 + 1011 + 53 = 2434
const betaRes = primary.exports.__nv_split_beta(3);
const mem72 = mem[72 / 4];

console.log(JSON.stringify({{
  header, mainRes, mem64, trappedBeforeLoad, alphaRes, mem68, betaRes, mem72
}}));
"#,
        primary = primary_path.to_string_lossy(),
        shared = shared_path.to_string_lossy(),
        alpha = alpha_path.to_string_lossy(),
        beta = beta_path.to_string_lossy(),
    );

    let val = run_node_json(&script);
    assert_eq!(val["header"], "NV_SPLIT");
    assert_eq!(val["mainRes"], 1037);
    assert_eq!(val["mem64"], 30);
    assert_eq!(val["trappedBeforeLoad"], true);
    assert_eq!(val["alphaRes"], 1218);
    assert_eq!(val["mem68"], 121);
    assert_eq!(val["betaRes"], 2434);
    assert_eq!(val["mem72"], 1370);
}

#[test]
fn module_without_table_creates_dispatch_table_and_executes_in_node() {
    let mut m = Module::new();
    let mut types = TypeSection::new();
    types.ty().function([ValType::I32], [ValType::I32]);
    m.section(&types);

    let mut funcs = FunctionSection::new();
    funcs.function(0); // 0: lazy_helper
    funcs.function(0); // 1: __nv_split_only
    m.section(&funcs);

    let mut exports = ExportSection::new();
    exports.export("__nv_split_only", ExportKind::Func, 1);
    m.section(&exports);

    let mut code = CodeSection::new();
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(9));
        f.instruction(&Instruction::I32Mul);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::Call(0));
        f.instruction(&Instruction::I32Const(1));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    m.section(&code);

    let SplitResult::Split(out) = split_wasm_module(&m.finish()).expect("split no-table module")
    else {
        panic!("expected Split");
    };
    assert_eq!(out.primary_defined_funcs, 1); // only trampoline
    assert_eq!(out.chunks["only"].exclusive_funcs, 2);
    assert_eq!(out.chunks["only"].table_slot, 0);

    let tmp = tempfile::tempdir().expect("tempdir");
    let p_path = tmp.path().join("p.wasm");
    let c_path = tmp.path().join("c.wasm");
    fs::write(&p_path, &out.primary).expect("write p");
    fs::write(&c_path, &out.chunks["only"].wasm).expect("write c");

    let script = format!(
        r#"
import fs from "node:fs";
const {{ instance: p }} = await WebAssembly.instantiate(fs.readFileSync({p:?}), {{}});
await WebAssembly.instantiate(fs.readFileSync({c:?}), {{ __nv_split_env: p.exports }});
console.log(JSON.stringify({{ out: p.exports.__nv_split_only(7) }}));
"#,
        p = p_path.to_string_lossy(),
        c = c_path.to_string_lossy(),
    );
    let val = run_node_json(&script);
    assert_eq!(val["out"], 64);
}

#[test]
fn pack_web_bundle_emits_lazy_wasm_chunks_manifest_and_working_js_loader() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let src_dir = tmp.path().join("src");
    let out_dir = tmp.path().join("dist");
    fs::create_dir_all(&src_dir).expect("mkdir src");

    let wasm_path = src_dir.join("app_bg.wasm");
    fs::write(&wasm_path, build_multi_chunk_wasm()).expect("write wasm");

    let entry_js = src_dir.join("app.js");
    fs::write(
        &entry_js,
        r#"
export function wasmUrl() {
  return new URL("app_bg.wasm", import.meta.url).href;
}
let wasm;
async function __wbg_init(moduleOrPath) {
  if (wasm !== undefined) return wasm;
  const url = moduleOrPath ?? new URL("app_bg.wasm", import.meta.url);
  const res = await fetch(url);
  const { instance } = await WebAssembly.instantiate(await res.arrayBuffer(), {});
  wasm = instance.exports;
  return wasm;
}
export { __wbg_init as default };
"#,
    )
    .expect("write entry");

    let mut opts = PackOptions::release(out_dir.clone());
    opts.wasm_opt = WasmOptOptions {
        sort_funcs: false,
        run_wasm_opt: false,
        strict_tools: false,
        ..Default::default()
    };

    let res = pack_web_bundle(&BundleInput::single_wasm_bindgen(entry_js, wasm_path), &opts)
        .expect("pack_web_bundle");

    // 1. Manifest records primary wasm + lazy shared.wasm + lazy wasm_chunks with SRI and .br/.gz sidecars.
    let manifest_raw = fs::read_to_string(out_dir.join("assets.manifest.json")).expect("manifest");
    let manifest = decode_asset_manifest(&manifest_raw).expect("parse manifest");
    assert_eq!(manifest.wasm_chunks.len(), 3);
    for (id, prefix) in [
        ("__shared", "assets/shared."),
        ("alpha", "assets/chunk_alpha."),
        ("beta", "assets/chunk_beta."),
    ] {
        let rec = &manifest.wasm_chunks[id];
        assert!(rec.path.starts_with(prefix), "unexpected path {}", rec.path);
        assert!(rec.path.ends_with(".wasm"));
        assert!(rec.integrity.as_deref().unwrap_or("").starts_with("sha384-"));
        assert!(rec.br_bytes.is_some());
        assert!(rec.gz_bytes.is_some());
        assert!(out_dir.join(&rec.path).is_file());
        assert!(out_dir.join(format!("{}.br", rec.path)).is_file());
        assert!(out_dir.join(format!("{}.gz", rec.path)).is_file());
    }

    // 2. Lazy wasm_chunks (including shared.wasm) MUST NOT be eagerly preloaded!
    let boot_plan = WebBootPlan::from_manifest(&manifest, "/");
    let head_links = boot_plan
        .head_link_entries()
        .into_iter()
        .map(|(_, _, tag)| tag)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        !head_links.contains("chunk_alpha")
            && !head_links.contains("chunk_beta")
            && !head_links.contains("shared."),
        "WebBootPlan::head_link_entries() must NOT preload lazy wasm_chunks:\n{head_links}"
    );
    let early_hints = manifest.early_hints_link_header("/");
    assert!(
        !early_hints.contains("chunk_alpha")
            && !early_hints.contains("chunk_beta")
            && !early_hints.contains("shared."),
        "early_hints_link_header must NOT preload lazy wasm_chunks:\n{early_hints}"
    );

    // 3. Live Node.js execution of the emitted JS bundle + automatic `__nvHost` capture via
    //    `await init()` + `__nvHost.loadChunk` / `prefetchChunk` deduplication & SRI!
    let entry_out = out_dir.join(&res.manifest.entry.path);
    let entry_url = format!("file://{}", entry_out.display());

    let script = format!(
        r#"
import fs from "node:fs";
import {{ fileURLToPath }} from "node:url";

// Polyfill fetch for file:// URLs and count calls + capture SRI options per URL.
const fetchCounts = {{}};
const fetchSri = {{}};
globalThis.fetch = async (url, init) => {{
  const p = fileURLToPath(url);
  fetchCounts[p] = (fetchCounts[p] || 0) + 1;
  if (init && init.integrity) fetchSri[p] = init.integrity;
  const buf = fs.readFileSync(p);
  return {{
    ok: true,
    status: 200,
    headers: new Headers({{ "content-type": "application/wasm" }}),
    arrayBuffer: async () => buf.buffer.slice(buf.byteOffset, buf.byteOffset + buf.byteLength),
  }};
}};
// Disable instantiateStreaming so Node's Response mock exercises the fetch+ArrayBuffer fallback cleanly.
WebAssembly.instantiateStreaming = undefined;

const mod = await import({entry_url:?});
const host = globalThis.__nvHost;
// Standard wasm-bindgen boot: `await mod.default()` automatically registers primaryExports!
const primaryExports = await mod.default();

const mainRes = primaryExports.main(10);
// Before any lazy chunk is loaded, shared.wasm must NOT have been fetched (0 bytes for Primary routes).
const fetchesBeforeLazy = Object.values(fetchCounts).reduce((a, b) => a + b, 0);
const sharedLoadedBeforeLazy = host.isChunkLoaded("__shared");
// Prefetching beta twice must deduplicate into a single fetch (+ shared) reused by loadChunk("beta").
host.prefetchChunk("beta");
host.prefetchChunk("beta");
// Concurrent loadChunk("alpha") must deduplicate both alpha and shared.wasm into a single fetch each.
await Promise.all([host.loadChunk("alpha"), host.loadChunk("alpha")]);
const alphaLoaded = host.isChunkLoaded("alpha");
const sharedLoadedAfterAlpha = host.isChunkLoaded("__shared");
const alphaRes = primaryExports.__nv_split_alpha(10);
// Second load after completion is cached (0 additional fetches).
await host.loadChunk("alpha");
await host.loadChunk("beta");
const betaLoaded = host.isChunkLoaded("beta");
const betaRes = primaryExports.__nv_split_beta(3);

console.log(JSON.stringify({{
  wasmUrl: mod.wasmUrl(),
  mainRes,
  fetchesBeforeLazy,
  sharedLoadedBeforeLazy,
  sharedLoadedAfterAlpha,
  alphaRes,
  betaRes,
  alphaLoaded,
  betaLoaded,
  totalFetches: Object.values(fetchCounts).reduce((a, b) => a + b, 0),
  sriCount: Object.keys(fetchSri).length,
}}));
"#,
        entry_url = entry_url,
    );

    let val = run_node_json(&script);
    assert_eq!(val["mainRes"], 1037);
    assert_eq!(val["fetchesBeforeLazy"], 1); // only primary.wasm
    assert_eq!(val["sharedLoadedBeforeLazy"], false);
    assert_eq!(val["sharedLoadedAfterAlpha"], true);
    assert_eq!(val["alphaRes"], 1218);
    assert_eq!(val["betaRes"], 2434);
    assert_eq!(val["alphaLoaded"], true);
    assert_eq!(val["betaLoaded"], true);
    assert_eq!(val["totalFetches"], 4); // 1 primary + 1 shared (deduped) + 1 alpha + 1 beta
    assert_eq!(val["sriCount"], 3); // shared + alpha + beta all passed SRI integrity to fetch()

    // 4. `init()` alone loads chunks declared in `_initialChunks` (and ignores unknown ids), so a
    //    page can hydrate synchronously after it, including when `init()` runs a second time.
    let val = run_node_json(&format!(
        r#"
import fs from "node:fs";
import {{ fileURLToPath }} from "node:url";
globalThis.fetch = async (url) => {{
  const buf = fs.readFileSync(fileURLToPath(url));
  return {{
    ok: true,
    status: 200,
    headers: new Headers({{ "content-type": "application/wasm" }}),
    arrayBuffer: async () => buf.buffer.slice(buf.byteOffset, buf.byteOffset + buf.byteLength),
  }};
}};
WebAssembly.instantiateStreaming = undefined;
globalThis.__nvHost = {{ _initialChunks: ["alpha", "unknown_chunk"] }};
const mod = await import({entry_url:?});
const exports = await mod.default();
const host = globalThis.__nvHost;
const alphaAfterInit = host.isChunkLoaded("alpha");
const betaAfterInit = host.isChunkLoaded("beta");
const mainRes = exports.main(10);
const alphaRes = exports.__nv_split_alpha(10);
host._initialChunks = ["beta"];
await mod.default();
console.log(JSON.stringify({{
  alphaAfterInit,
  betaAfterInit,
  mainRes,
  alphaRes,
  betaAfterReinit: host.isChunkLoaded("beta"),
}}));
"#
    ));
    assert_eq!(val["alphaAfterInit"], true);
    assert_eq!(val["betaAfterInit"], false);
    assert_eq!(val["mainRes"], 1037);
    assert_eq!(val["alphaRes"], 1218);
    assert_eq!(val["betaAfterReinit"], true);
}

fn push_uleb(buf: &mut Vec<u8>, mut val: u64) {
    loop {
        let mut byte = (val & 0x7f) as u8;
        val >>= 7;
        if val != 0 {
            byte |= 0x80;
        }
        buf.push(byte);
        if val == 0 {
            break;
        }
    }
}

/// Synthesizes a valid WASM module with `elem[0]` slots, a `.rodata` vtable, `linking` (`SYMTAB_DATA`),
/// and `reloc.DATA` (`R_WASM_TABLE_INDEX_I32`), optionally with `reloc.CODE`:
/// - `elem[0]` offset 1, length 4:
///   - slot 1 -> func 0 (`primary_cb`: x + 10) — called by `main` via `i32.const 1`
///   - slot 2 -> func 1 (`alpha_closure`: calls `alpha_closure_helper(x)`) — ONLY via `.rodata` vtable at addr 64
///   - slot 3 -> func 3 (`shared_cb`: x + 30) — called by BOTH `__nv_split_alpha` and `__nv_split_beta`
///   - slot 4 -> func 4 (`beta_direct_cb`: x * 5 + padding) — called ONLY by `__nv_split_beta` via `i32.const 4`
/// - func 2: `alpha_closure_helper(x)` (only called by `alpha_closure`, with padding ops)
/// - func 5: `main(x)` (exported): `call_indirect(1, x)`
/// - func 6: `__nv_split_alpha(x)` (exported): loads slot from `.rodata` vtable at addr 64, calls it + `call_indirect(3, x)`
/// - func 7: `__nv_split_beta(x)` (exported): `call_indirect(4, x) + call_indirect(3, x)`
fn build_reloc_table_slot_wasm(include_reloc_code: bool) -> Vec<u8> {
    let mut m = Module::new();

    let mut types = TypeSection::new();
    types.ty().function([ValType::I32], [ValType::I32]);
    m.section(&types);

    let mut funcs = FunctionSection::new();
    for _ in 0..8 {
        funcs.function(0);
    }
    m.section(&funcs);

    // Table 0: 5 slots (slot 0 unused, slots 1..=4 populated by elem[0])
    let mut tables = TableSection::new();
    tables.table(TableType {
        element_type: RefType::FUNCREF,
        minimum: 5,
        maximum: Some(16),
        table64: false,
        shared: false,
    });
    m.section(&tables);

    let mut mems = MemorySection::new();
    mems.memory(MemoryType {
        minimum: 1,
        maximum: Some(2),
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    m.section(&mems);

    let mut exports = ExportSection::new();
    exports.export("main", ExportKind::Func, 5);
    exports.export("__nv_split_alpha", ExportKind::Func, 6);
    exports.export("__nv_split_beta", ExportKind::Func, 7);
    m.section(&exports);

    let mut elems = ElementSection::new();
    elems.active(
        Some(0),
        &ConstExpr::i32_const(1),
        Elements::Functions(Cow::Borrowed(&[0, 1, 3, 4])),
    );
    m.section(&elems);

    let mut code = CodeSection::new();
    // 0: primary_cb(x) -> x + 10
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(10));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 1: alpha_closure(x) -> alpha_closure_helper(x) + 1
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::Call(2));
        f.instruction(&Instruction::I32Const(1));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 2: alpha_closure_helper(x) -> x * 40 (with padding ops)
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(40));
        f.instruction(&Instruction::I32Mul);
        for _ in 0..24 {
            f.instruction(&Instruction::I32Const(100));
            f.instruction(&Instruction::I32Add);
            f.instruction(&Instruction::I32Const(100));
            f.instruction(&Instruction::I32Sub);
        }
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 3: shared_cb(x) -> x + 30
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(30));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 4: beta_direct_cb(x) -> x * 50 (with padding ops)
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(50));
        f.instruction(&Instruction::I32Mul);
        for _ in 0..24 {
            f.instruction(&Instruction::I32Const(200));
            f.instruction(&Instruction::I32Add);
            f.instruction(&Instruction::I32Const(200));
            f.instruction(&Instruction::I32Sub);
        }
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 5: main(x) -> call_indirect(slot 1, x)
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(1));
        f.instruction(&Instruction::CallIndirect {
            type_index: 0,
            table_index: 0,
        });
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 6: __nv_split_alpha(x) -> call_indirect(mem[32], x) + call_indirect(slot 3, x)
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(32));
        f.instruction(&Instruction::I32Load(memarg(0)));
        f.instruction(&Instruction::CallIndirect {
            type_index: 0,
            table_index: 0,
        });
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(3));
        f.instruction(&Instruction::CallIndirect {
            type_index: 0,
            table_index: 0,
        });
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 7: __nv_split_beta(x) -> call_indirect(slot 4, x) + call_indirect(slot 3, x)
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(4));
        f.instruction(&Instruction::CallIndirect {
            type_index: 0,
            table_index: 0,
        });
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(3));
        f.instruction(&Instruction::CallIndirect {
            type_index: 0,
            table_index: 0,
        });
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    m.section(&code);

    // Data segment 0 at addr 32: 4-byte LE u32 = 2 (vtable entry -> elem[0] slot 2)
    let mut datas = DataSection::new();
    datas.active(0, &ConstExpr::i32_const(32), 2u32.to_le_bytes());
    m.section(&datas);

    // Minimal standard `linking` v2 custom section with 1 `SYMTAB_DATA` symbol for the vtable.
    let mut symtab = Vec::new();
    push_uleb(&mut symtab, 1); // count = 1
    symtab.push(1); // SYMTAB_DATA
    push_uleb(&mut symtab, 0); // flags = 0 (defined)
    let sym_name = b"alpha_vtable";
    push_uleb(&mut symtab, sym_name.len() as u64);
    symtab.extend_from_slice(sym_name);
    push_uleb(&mut symtab, 0); // seg_idx = 0
    push_uleb(&mut symtab, 0); // offset = 0
    push_uleb(&mut symtab, 4); // size = 4

    let mut linking = Vec::new();
    push_uleb(&mut linking, 2); // version = 2
    linking.push(8); // WASM_SYMBOL_TABLE
    push_uleb(&mut linking, symtab.len() as u64);
    linking.extend_from_slice(&symtab);
    m.section(&CustomSection {
        name: Cow::Borrowed("linking"),
        data: Cow::Borrowed(&linking),
    });

    // Compute exact DataSection-relative offset of the 4-byte payload in `m` so `reloc.DATA` is exact.
    let pre_bytes = m.clone().finish();
    let mut data_payload_rel_off = None;
    let mut code_sec_start = 0usize;
    let mut code_sec_bytes: Vec<u8> = Vec::new();
    let mut body_ranges: Vec<(usize, usize)> = Vec::new();
    for payload in Parser::new(0).parse_all(&pre_bytes) {
        match payload.expect("parse") {
            Payload::CodeSectionStart { range, .. } => {
                code_sec_start = range.start;
                code_sec_bytes = pre_bytes[range].to_vec();
            }
            Payload::CodeSectionEntry(body) => {
                let r = body.range();
                body_ranges.push((r.start - code_sec_start, r.end - code_sec_start));
            }
            Payload::DataSection(reader) => {
                let data_sec_start = reader.range().start;
                let base_ptr = pre_bytes.as_ptr() as usize;
                for d in reader {
                    let d = d.expect("data");
                    let abs = (d.data.as_ptr() as usize) - base_ptr;
                    data_payload_rel_off = Some(abs - data_sec_start);
                }
            }
            _ => {}
        }
    }
    let data_off = data_payload_rel_off.expect("data payload offset");

    // `reloc.DATA`: 1 entry of R_WASM_TABLE_INDEX_I32 (type 2) at `data_off`.
    let mut reloc_data = Vec::new();
    push_uleb(&mut reloc_data, 11); // section index
    push_uleb(&mut reloc_data, 1); // count = 1
    reloc_data.push(2); // R_WASM_TABLE_INDEX_I32
    push_uleb(&mut reloc_data, data_off as u64);
    push_uleb(&mut reloc_data, 0); // sym_idx
    m.section(&CustomSection {
        name: Cow::Borrowed("reloc.DATA"),
        data: Cow::Borrowed(&reloc_data),
    });

    if include_reloc_code {
        // Locate exact `i32.const` operand offsets in funcs 5, 6, 7 for exact `reloc.CODE`.
        let mut entries: Vec<(u8, usize, bool)> = Vec::new();
        for &(def_idx, rtype, needle, has_addend) in &[
            (5usize, 1u8, 1u8, false),  // main: i32.const 1 (R_WASM_TABLE_INDEX_SLEB)
            (6usize, 4u8, 32u8, true),  // alpha: i32.const 32 (R_WASM_MEMORY_ADDR_SLEB)
            (6usize, 1u8, 3u8, false),  // alpha: i32.const 3 (R_WASM_TABLE_INDEX_SLEB)
            (7usize, 1u8, 4u8, false),  // beta: i32.const 4 (R_WASM_TABLE_INDEX_SLEB)
            (7usize, 1u8, 3u8, false),  // beta: i32.const 3 (R_WASM_TABLE_INDEX_SLEB)
        ] {
            let (s, e) = body_ranges[def_idx];
            let slice = &code_sec_bytes[s..e];
            let pos = slice
                .windows(2)
                .position(|w| w[0] == 0x41 && w[1] == needle)
                .expect("find i32.const operand");
            entries.push((rtype, s + pos + 1, has_addend));
        }
        let mut reloc_code = Vec::new();
        push_uleb(&mut reloc_code, 10); // section index
        push_uleb(&mut reloc_code, entries.len() as u64);
        for (rtype, off, has_addend) in entries {
            reloc_code.push(rtype);
            push_uleb(&mut reloc_code, off as u64);
            push_uleb(&mut reloc_code, 0); // sym_idx
            if has_addend {
                reloc_code.push(0); // signed addend = 0
            }
        }
        m.section(&CustomSection {
            name: Cow::Borrowed("reloc.CODE"),
            data: Cow::Borrowed(&reloc_code),
        });
    }

    let bytes = m.finish();
    Validator::new_with_features(WasmFeatures::default())
        .validate_all(&bytes)
        .expect("synthetic reloc WASM must validate");
    bytes
}

#[test]
fn indirect_table_slot_partitioning_moves_chunk_exclusive_closures_and_vtables_live_in_node() {
    for include_reloc_code in [true, false] {
        let input = build_reloc_table_slot_wasm(include_reloc_code);
        let SplitResult::Split(out) = split_wasm_module(&input).expect("split reloc wasm") else {
            panic!("expected Split");
        };

        // Total 8 funcs:
        // Primary keeps: primary_cb (0), main (5), __nv_split_alpha trampoline (6),
        //                __nv_split_beta trampoline (7) => 4 funcs!
        // shared gets: shared_cb (3) + slot 3 => 1 func!
        // alpha gets: __nv_split_alpha (6), alpha_closure (1), alpha_closure_helper (2) => 3 funcs!
        // beta gets:  __nv_split_beta (7), beta_direct_cb (4) => 2 funcs!
        let shared = out
            .shared
            .as_ref()
            .expect("shared_cb (slot 3) must move to shared.wasm");
        assert_eq!(out.total_defined_funcs, 8);
        assert_eq!(
            out.primary_defined_funcs, 4,
            "include_reloc_code={include_reloc_code}: alpha_closure, alpha_closure_helper, beta_direct_cb, and shared_cb must leave Primary"
        );
        assert_eq!(shared.shared_funcs, 1);
        assert_eq!(shared.shared_table_slots, 1);
        assert_eq!(out.chunks["alpha"].exclusive_funcs, 3);
        assert!(out.chunks["alpha"].depends_on_shared);
        assert_eq!(out.chunks["beta"].exclusive_funcs, 2);
        assert!(out.chunks["beta"].depends_on_shared);

        let tmp = tempfile::tempdir().expect("tempdir");
        let p_path = tmp.path().join("primary.wasm");
        let s_path = tmp.path().join("shared.wasm");
        let a_path = tmp.path().join("chunk_alpha.wasm");
        let b_path = tmp.path().join("chunk_beta.wasm");
        fs::write(&p_path, &out.primary).expect("write primary");
        fs::write(&s_path, &shared.wasm).expect("write shared");
        fs::write(&a_path, &out.chunks["alpha"].wasm).expect("write alpha");
        fs::write(&b_path, &out.chunks["beta"].wasm).expect("write beta");

        let script = format!(
            r#"
import fs from "node:fs";
const {{ instance: p }} = await WebAssembly.instantiate(fs.readFileSync({p:?}), {{}});
const tbl = p.exports.__indirect_function_table;

const mainRes = p.exports.main(7); // primary_cb(7) = 17
const slot1Before = tbl.get(1) !== null;
const slot2Before = tbl.get(2) === null; // chunk-exclusive vtable closure -> null before load!
const slot3Before = tbl.get(3) === null; // shared_cb moved to shared.wasm -> null before load!
const slot4Before = tbl.get(4) === null; // chunk-exclusive beta cb -> null before load!

let alphaTrappedBefore = false;
try {{ p.exports.__nv_split_alpha(5); }} catch (e) {{ alphaTrappedBefore = e instanceof WebAssembly.RuntimeError; }}

const {{ instance: s }} = await WebAssembly.instantiate(fs.readFileSync({s:?}), {{ __nv_split_env: p.exports }});
const slot3AfterShared = tbl.get(3) !== null;

await WebAssembly.instantiate(fs.readFileSync({a:?}), {{ __nv_split_env: p.exports, __nv_split_shared: s.exports }});
const slot2AfterAlpha = tbl.get(2) !== null;
// alpha(5): alpha_closure(5) = (5 * 40) + 1 = 201; shared_cb(5) = 35 => 236
const alphaRes = p.exports.__nv_split_alpha(5);

await WebAssembly.instantiate(fs.readFileSync({b:?}), {{ __nv_split_env: p.exports, __nv_split_shared: s.exports }});
const slot4AfterBeta = tbl.get(4) !== null;
// beta(6): beta_direct_cb(6) = 300; shared_cb(6) = 36 => 336
const betaRes = p.exports.__nv_split_beta(6);

console.log(JSON.stringify({{
  mainRes, slot1Before, slot2Before, slot3Before, slot4Before,
  alphaTrappedBefore, slot3AfterShared, slot2AfterAlpha, alphaRes, slot4AfterBeta, betaRes
}}));
"#,
            p = p_path.to_string_lossy(),
            s = s_path.to_string_lossy(),
            a = a_path.to_string_lossy(),
            b = b_path.to_string_lossy(),
        );

        let val = run_node_json(&script);
        assert_eq!(val["mainRes"], 17);
        assert_eq!(val["slot1Before"], true);
        assert_eq!(val["slot2Before"], true);
        assert_eq!(val["slot3Before"], true);
        assert_eq!(val["slot4Before"], true);
        assert_eq!(val["alphaTrappedBefore"], true);
        assert_eq!(val["slot3AfterShared"], true);
        assert_eq!(val["slot2AfterAlpha"], true);
        assert_eq!(val["alphaRes"], 236);
        assert_eq!(val["slot4AfterBeta"], true);
        assert_eq!(val["betaRes"], 336);
    }
}

#[test]
fn data_section_partitioning_moves_chunk_exclusive_rodata_out_of_primary_and_intact_after_load() {
    // Active memory-0 data segment at addr 64 containing 3 disjoint SYMTAB_DATA objects:
    //   [64..96)  primary_rodata ("PRIMARY_BANNER_0123456789ABCDEF!") — referenced by main
    //   [96..160) alpha_rodata   ("ALPHA_EXCLUSIVE_RODATA_PAYLOAD_0123456789_UNIQUE_MARKER_BYTES!!!") — ONLY __nv_split_alpha
    //   [160..192) shared_rodata ("SHARED_RODATA_USED_BY_BOTH_CHUNK") — referenced by alpha AND beta
    let primary_bytes = b"PRIMARY_BANNER_0123456789ABCDEF!";
    let alpha_bytes = b"ALPHA_EXCLUSIVE_RODATA_PAYLOAD_0123456789_UNIQUE_MARKER_BYTES!!!";
    let shared_bytes = b"SHARED_RODATA_USED_BY_BOTH_CHUNK";
    assert_eq!(primary_bytes.len(), 32);
    assert_eq!(alpha_bytes.len(), 64);
    assert_eq!(shared_bytes.len(), 32);

    let mut seg_bytes = Vec::new();
    seg_bytes.extend_from_slice(primary_bytes);
    seg_bytes.extend_from_slice(alpha_bytes);
    seg_bytes.extend_from_slice(shared_bytes);

    let mut m = Module::new();
    let mut types = TypeSection::new();
    types.ty().function([], [ValType::I32]);
    m.section(&types);

    let mut funcs = FunctionSection::new();
    for _ in 0..3 {
        funcs.function(0);
    }
    m.section(&funcs);

    let mut mems = MemorySection::new();
    mems.memory(MemoryType {
        minimum: 1,
        maximum: Some(2),
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    m.section(&mems);

    let mut exports = ExportSection::new();
    exports.export("main", ExportKind::Func, 0);
    exports.export("__nv_split_alpha", ExportKind::Func, 1);
    exports.export("__nv_split_beta", ExportKind::Func, 2);
    m.section(&exports);

    let byte_memarg = || wasm_encoder::MemArg {
        offset: 0,
        align: 0,
        memory_index: 0,
    };

    let mut code = CodeSection::new();
    // 0: main() -> loads byte from primary_rodata[0] (addr 64)
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::I32Const(64));
        f.instruction(&Instruction::I32Load8U(byte_memarg()));
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 1: __nv_split_alpha() -> loads byte from alpha_rodata[0] (addr 96) + shared_rodata[0] (addr 160)
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::I32Const(96));
        f.instruction(&Instruction::I32Load8U(byte_memarg()));
        f.instruction(&Instruction::I32Const(160));
        f.instruction(&Instruction::I32Load8U(byte_memarg()));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 2: __nv_split_beta() -> loads byte from shared_rodata[0] (addr 160)
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::I32Const(160));
        f.instruction(&Instruction::I32Load8U(byte_memarg()));
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    m.section(&code);

    let mut datas = DataSection::new();
    datas.active(0, &ConstExpr::i32_const(64), seg_bytes.iter().copied());
    m.section(&datas);

    // `linking` v2 custom section with 3 SYMTAB_DATA symbols.
    let mut symtab = Vec::new();
    push_uleb(&mut symtab, 3);
    for (name, off, sz) in [
        (b"primary_rodata".as_slice(), 0u64, 32u64),
        (b"alpha_rodata".as_slice(), 32u64, 64u64),
        (b"shared_rodata".as_slice(), 96u64, 32u64),
    ] {
        symtab.push(1); // SYMTAB_DATA
        push_uleb(&mut symtab, 0);
        push_uleb(&mut symtab, name.len() as u64);
        symtab.extend_from_slice(name);
        push_uleb(&mut symtab, 0); // seg_idx = 0
        push_uleb(&mut symtab, off);
        push_uleb(&mut symtab, sz);
    }
    let mut linking = Vec::new();
    push_uleb(&mut linking, 2);
    linking.push(8); // WASM_SYMBOL_TABLE
    push_uleb(&mut linking, symtab.len() as u64);
    linking.extend_from_slice(&symtab);
    m.section(&CustomSection {
        name: Cow::Borrowed("linking"),
        data: Cow::Borrowed(&linking),
    });

    // Empty `reloc.DATA` custom section + exact `reloc.CODE` entries for `i32.const 64/96/160`
    // (matching standard `wasm-ld --emit-relocs` output).
    let mut reloc_data = Vec::new();
    push_uleb(&mut reloc_data, 11);
    push_uleb(&mut reloc_data, 0);
    m.section(&CustomSection {
        name: Cow::Borrowed("reloc.DATA"),
        data: Cow::Borrowed(&reloc_data),
    });

    let pre = m.clone().finish();
    let mut code_sec_start = 0usize;
    let mut code_sec_bytes: Vec<u8> = Vec::new();
    let mut body_ranges: Vec<(usize, usize)> = Vec::new();
    for payload in Parser::new(0).parse_all(&pre) {
        match payload.expect("parse") {
            Payload::CodeSectionStart { range, .. } => {
                code_sec_start = range.start;
                code_sec_bytes = pre[range].to_vec();
            }
            Payload::CodeSectionEntry(body) => {
                let r = body.range();
                body_ranges.push((r.start - code_sec_start, r.end - code_sec_start));
            }
            _ => {}
        }
    }
    let find_i32_const = |def_idx: usize, val: i32| -> usize {
        let mut needle = vec![0x41u8];
        let mut v = i64::from(val);
        loop {
            let byte = (v & 0x7f) as u8;
            v >>= 7;
            let done = (v == 0 && (byte & 0x40) == 0) || (v == -1 && (byte & 0x40) != 0);
            if done {
                needle.push(byte);
                break;
            }
            needle.push(byte | 0x80);
        }
        let (s, e) = body_ranges[def_idx];
        let pos = code_sec_bytes[s..e]
            .windows(needle.len())
            .position(|w| w == needle.as_slice())
            .expect("find i32.const in body");
        s + pos + 1
    };
    let reloc_entries = [
        (find_i32_const(0, 64), 0u64),  // main -> primary_rodata
        (find_i32_const(1, 96), 1u64),  // alpha -> alpha_rodata
        (find_i32_const(1, 160), 2u64), // alpha -> shared_rodata
        (find_i32_const(2, 160), 2u64), // beta -> shared_rodata
    ];
    let mut reloc_code = Vec::new();
    push_uleb(&mut reloc_code, 10);
    push_uleb(&mut reloc_code, reloc_entries.len() as u64);
    for (off, sym_idx) in reloc_entries {
        reloc_code.push(4); // R_WASM_MEMORY_ADDR_SLEB
        push_uleb(&mut reloc_code, off as u64);
        push_uleb(&mut reloc_code, sym_idx);
        reloc_code.push(0); // addend = 0
    }
    m.section(&CustomSection {
        name: Cow::Borrowed("reloc.CODE"),
        data: Cow::Borrowed(&reloc_code),
    });

    let input = m.finish();
    Validator::new_with_features(WasmFeatures::default())
        .validate_all(&input)
        .expect("input rodata wasm validates");

    let SplitResult::Split(out) = split_wasm_module(&input).expect("split rodata wasm") else {
        panic!("expected Split");
    };

    // 1. Chunk-exclusive `.rodata` AND cross-chunk shared `.rodata` MUST be absent from Primary's
    //    binary and placed into chunk_alpha / shared.wasm respectively!
    let shared = out
        .shared
        .as_ref()
        .expect("shared .rodata (used by alpha and beta, not Primary) must move to shared.wasm");
    assert!(
        !out.primary
            .windows(alpha_bytes.len())
            .any(|w| w == alpha_bytes),
        "alpha_exclusive .rodata must be stripped out of Primary binary"
    );
    assert!(
        out.primary
            .windows(primary_bytes.len())
            .any(|w| w == primary_bytes),
        "primary .rodata must remain in Primary binary"
    );
    assert!(
        !out.primary
            .windows(shared_bytes.len())
            .any(|w| w == shared_bytes),
        "cross-chunk shared .rodata must be stripped out of Primary binary into shared.wasm"
    );
    assert_eq!(shared.shared_data_bytes, shared_bytes.len());
    assert!(
        shared
            .wasm
            .windows(shared_bytes.len())
            .any(|w| w == shared_bytes),
        "cross-chunk shared .rodata must be present in shared.wasm"
    );
    assert_eq!(out.chunks["alpha"].exclusive_data_bytes, alpha_bytes.len());
    assert!(out.chunks["alpha"].depends_on_shared);
    assert_eq!(out.chunks["beta"].exclusive_data_bytes, 0);
    assert!(out.chunks["beta"].depends_on_shared);
    assert!(
        out.chunks["alpha"]
            .wasm
            .windows(alpha_bytes.len())
            .any(|w| w == alpha_bytes),
        "alpha_exclusive .rodata must be present in chunk_alpha binary"
    );

    // 2. Verify live in Node.js: before loading shared.wasm + chunk_alpha, memory[96..192) is zero;
    //    after instantiating shared.wasm + chunk_alpha, both payloads are intact at their original
    //    addresses and `__nv_split_alpha()` / `__nv_split_beta()` read the exact expected bytes!
    let tmp = tempfile::tempdir().expect("tempdir");
    let p_path = tmp.path().join("primary.wasm");
    let s_path = tmp.path().join("shared.wasm");
    let a_path = tmp.path().join("chunk_alpha.wasm");
    let b_path = tmp.path().join("chunk_beta.wasm");
    fs::write(&p_path, &out.primary).expect("write primary");
    fs::write(&s_path, &shared.wasm).expect("write shared");
    fs::write(&a_path, &out.chunks["alpha"].wasm).expect("write alpha");
    fs::write(&b_path, &out.chunks["beta"].wasm).expect("write beta");

    let script = format!(
        r#"
import fs from "node:fs";
const {{ instance: p }} = await WebAssembly.instantiate(fs.readFileSync({p:?}), {{}});
const mem = new Uint8Array(p.exports.memory.buffer);
const td = new TextDecoder();
const primaryBefore = td.decode(mem.slice(64, 96));
const alphaZeroBefore = mem.slice(96, 160).every((b) => b === 0);
const sharedZeroBefore = mem.slice(160, 192).every((b) => b === 0);
const mainRes = p.exports.main();

const {{ instance: s }} = await WebAssembly.instantiate(fs.readFileSync({s:?}), {{ __nv_split_env: p.exports }});
const sharedAfter = td.decode(mem.slice(160, 192));

await WebAssembly.instantiate(fs.readFileSync({a:?}), {{ __nv_split_env: p.exports, __nv_split_shared: s.exports }});
const alphaAfter = td.decode(mem.slice(96, 160));
const alphaRes = p.exports.__nv_split_alpha();

await WebAssembly.instantiate(fs.readFileSync({b:?}), {{ __nv_split_env: p.exports, __nv_split_shared: s.exports }});
const betaRes = p.exports.__nv_split_beta();

console.log(JSON.stringify({{
  primaryBefore, alphaZeroBefore, sharedZeroBefore, sharedAfter, alphaAfter, mainRes, alphaRes, betaRes
}}));
"#,
        p = p_path.to_string_lossy(),
        s = s_path.to_string_lossy(),
        a = a_path.to_string_lossy(),
        b = b_path.to_string_lossy(),
    );

    let val = run_node_json(&script);
    assert_eq!(val["primaryBefore"], "PRIMARY_BANNER_0123456789ABCDEF!");
    assert_eq!(val["alphaZeroBefore"], true);
    assert_eq!(val["sharedZeroBefore"], true);
    assert_eq!(val["sharedAfter"], "SHARED_RODATA_USED_BY_BOTH_CHUNK");
    assert_eq!(
        val["alphaAfter"],
        "ALPHA_EXCLUSIVE_RODATA_PAYLOAD_0123456789_UNIQUE_MARKER_BYTES!!!"
    );
    assert_eq!(val["mainRes"], i64::from(b'P'));
    assert_eq!(val["alphaRes"], i64::from(b'A') + i64::from(b'S'));
    assert_eq!(val["betaRes"], i64::from(b'S'));
}
