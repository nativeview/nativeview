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
//!   `__nvHost.loadWasmChunk` helper with in-flight promise deduplication.

use std::borrow::Cow;
use std::fs;
use std::process::Command;

use nativeview_web_pack::boot_plan::WebBootPlan;
use nativeview_web_pack::manifest::AssetManifest;
use nativeview_web_pack::wasm_opt::WasmOptOptions;
use nativeview_web_pack::wasm_split::{SplitResult, split_wasm_module};
use nativeview_web_pack::{BundleInput, PackOptions, pack_web_bundle};
use wasm_encoder::{
    CodeSection, ConstExpr, DataSection, ElementSection, Elements, ExportKind, ExportSection,
    Function, FunctionSection, GlobalSection, GlobalType, Instruction, MemArg, MemorySection,
    MemoryType, Module, RefType, TableSection, TableType, TypeSection, ValType,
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
///           stores `x + 111` at mem[68], increments global 0 by 5, returns sum
/// - Func 5: `__nv_split_alpha(x)` (exported): returns `alpha_exclusive(x) + shared_helper(x) + cross_chunk_shared(x)`
/// - Func 6: `beta_exclusive(x)` (exclusive to beta): loads mem[68], multiplies by `x`, adds `shared_helper(1)` + padding ops,
///           stores result at mem[72], returns result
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

    // 2. Partitioning invariants: zero duplication, exclusive functions dropped from Primary.
    assert_eq!(out.total_defined_funcs, 8);
    assert_eq!(out.primary_defined_funcs, 6); // 8 - alpha_exclusive - beta_exclusive
    assert_eq!(count_defined_funcs(&out.primary), 6);
    assert_eq!(alpha.exclusive_funcs, 2); // __nv_split_alpha + alpha_exclusive
    assert_eq!(count_defined_funcs(&alpha.wasm), 2);
    assert_eq!(beta.exclusive_funcs, 2); // __nv_split_beta + beta_exclusive
    assert_eq!(count_defined_funcs(&beta.wasm), 2);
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
    let alpha_path = tmp.path().join("chunk_alpha.wasm");
    let beta_path = tmp.path().join("chunk_beta.wasm");
    fs::write(&primary_path, &out.primary).expect("write primary");
    fs::write(&alpha_path, &alpha.wasm).expect("write alpha");
    fs::write(&beta_path, &beta.wasm).expect("write beta");

    let script = format!(
        r#"
import fs from "node:fs";
const pBytes = fs.readFileSync({primary:?});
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

// Lazy-instantiate chunk_alpha against Primary's shared memory, table, globals & helpers.
await WebAssembly.instantiate(aBytes, {{ __nv_split_env: primary.exports }});
// alpha_exclusive(10): mem[68] = 121; global0 becomes 1005; returns mem[64](30) + 100 + 3 = 133
// shared_helper(10): global0(1005) + 20 = 1025
// cross_chunk_shared(10): 60
// total = 133 + 1025 + 60 = 1218
const alphaRes = primary.exports.__nv_split_alpha(10);
const mem68 = mem[68 / 4];

// Lazy-instantiate chunk_beta against the SAME Primary exports.
await WebAssembly.instantiate(bBytes, {{ __nv_split_env: primary.exports }});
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
async function __wbg_init(moduleOrPath) {
  const url = moduleOrPath ?? new URL("app_bg.wasm", import.meta.url);
  const res = await fetch(url);
  const { instance } = await WebAssembly.instantiate(await res.arrayBuffer(), {});
  return instance.exports;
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

    // 1. Manifest records primary wasm + lazy wasm_chunks with SRI and .br/.gz sidecars.
    let manifest_raw = fs::read_to_string(out_dir.join("assets.manifest.json")).expect("manifest");
    let manifest = AssetManifest::from_json(&manifest_raw).expect("parse manifest");
    assert_eq!(manifest.wasm_chunks.len(), 2);
    for id in ["alpha", "beta"] {
        let rec = &manifest.wasm_chunks[id];
        assert!(rec.path.starts_with(&format!("assets/chunk_{id}.")));
        assert!(rec.path.ends_with(".wasm"));
        assert!(rec.integrity.as_deref().unwrap_or("").starts_with("sha384-"));
        assert!(rec.br_bytes.is_some());
        assert!(rec.gz_bytes.is_some());
        assert!(out_dir.join(&rec.path).is_file());
        assert!(out_dir.join(format!("{}.br", rec.path)).is_file());
        assert!(out_dir.join(format!("{}.gz", rec.path)).is_file());
    }

    // 2. Lazy wasm_chunks MUST NOT be eagerly preloaded by WebBootPlan or AssetManifest!
    let boot_plan = WebBootPlan::from_manifest(&manifest, "/");
    let head_links = boot_plan
        .head_link_entries()
        .into_iter()
        .map(|(_, _, tag)| tag)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        !head_links.contains("chunk_alpha") && !head_links.contains("chunk_beta"),
        "WebBootPlan::head_link_entries() must NOT preload lazy wasm_chunks:\n{head_links}"
    );
    let early_hints = manifest.early_hints_link_header("/");
    assert!(
        !early_hints.contains("chunk_alpha") && !early_hints.contains("chunk_beta"),
        "early_hints_link_header must NOT preload lazy wasm_chunks:\n{early_hints}"
    );

    // 3. Live Node.js execution of the emitted JS bundle + automatic `__nvHost` capture via
    //    `await init()` + `__nvHost.loadWasmChunk` deduplication!
    let entry_out = out_dir.join(&res.manifest.entry.path);
    let entry_url = format!("file://{}", entry_out.display());

    let script = format!(
        r#"
import fs from "node:fs";
import {{ fileURLToPath }} from "node:url";

// Polyfill fetch for file:// URLs and count calls per URL to verify deduplication.
const fetchCounts = {{}};
globalThis.fetch = async (url) => {{
  const p = fileURLToPath(url);
  fetchCounts[p] = (fetchCounts[p] || 0) + 1;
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
// Concurrent loadWasmChunk("alpha") must deduplicate into a single fetch.
await Promise.all([host.loadWasmChunk("alpha"), host.loadWasmChunk("alpha")]);
const alphaRes = primaryExports.__nv_split_alpha(10);
// Second load after completion is cached (0 additional fetches).
await host.loadWasmChunk("alpha");
await host.loadWasmChunk("beta");
const betaRes = primaryExports.__nv_split_beta(3);

console.log(JSON.stringify({{
  wasmUrl: mod.wasmUrl(),
  mainRes,
  alphaRes,
  betaRes,
  totalFetches: Object.values(fetchCounts).reduce((a, b) => a + b, 0),
}}));
"#,
        entry_url = entry_url,
    );

    let val = run_node_json(&script);
    assert_eq!(val["mainRes"], 1037);
    assert_eq!(val["alphaRes"], 1218);
    assert_eq!(val["betaRes"], 2434);
    assert_eq!(val["totalFetches"], 3); // 1 primary + 1 alpha (deduped + cached) + 1 beta
}
