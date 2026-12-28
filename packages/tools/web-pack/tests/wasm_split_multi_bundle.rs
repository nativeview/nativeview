//! Multi-bundle `wasm-split` isolation tests: verifies that two independent split bundles booted
//! on the same page keep isolated `_loadedChunks`, `_wasmChunks`, `_primaryExports`,
//! `_sharedExports`, and `"__shared"` entries and resolve chunk URLs strictly against the owning
//! bundle without cross-linking or overwriting each other.
#![cfg(test)]

use std::borrow::Cow;
use std::fs;
use std::path::Path;
use std::process::Command;

use nativeview_web_pack::wasm_opt::WasmOptOptions;
use nativeview_web_pack::{BundleInput, PackOptions, pack_web_bundle};
use wasm_encoder::{
    CodeSection, ConstExpr, ElementSection, Elements, ExportKind, ExportSection, Function,
    FunctionSection, GlobalSection, GlobalType, Instruction, MemorySection, MemoryType, Module,
    RefType, TableSection, TableType, TypeSection, ValType,
};
use wasmparser::{Validator, WasmFeatures};

/// Synthesizes a valid split WASM module parameterized by `shared_offset`, `unique_chunk_name`,
/// `unique_bonus`, and `common_bonus` so two independent bundles on one page produce distinct
/// `shared.wasm`, distinct exclusive chunks, and colliding `"common"` chunks with distinct math.
///
/// - Func 0 (`primary_helper`): `x -> global0 + x`
/// - Func 1 (`main`, exported): `x -> primary_helper(x) + call_indirect(0, x)` (`table[0] = func 2`)
/// - Func 2 (`main_cb`): `x -> x + 3`
/// - Func 3 (`cross_shared`): `x -> x * 2 + shared_offset` (called ONLY by both split chunks -> `shared.wasm`)
/// - Func 4 (`unique_exclusive`): `x -> x * 10 + unique_bonus` (+ padding)
/// - Func 5 (`__nv_split_<unique_chunk_name>`, exported): `x -> unique_exclusive(x) + cross_shared(x) + primary_helper(x)`
/// - Func 6 (`common_exclusive`): `x -> x * 100 + common_bonus` (+ padding)
/// - Func 7 (`__nv_split_common`, exported): `x -> common_exclusive(x) + cross_shared(x) + primary_helper(x)`
fn build_bundle_wasm(
    global_init: i32,
    shared_offset: i32,
    unique_chunk_name: &str,
    unique_bonus: i32,
    common_bonus: i32,
) -> Vec<u8> {
    let mut m = Module::new();

    let mut types = TypeSection::new();
    types.ty().function([ValType::I32], [ValType::I32]);
    m.section(&types);

    let mut funcs = FunctionSection::new();
    for _ in 0..8 {
        funcs.function(0);
    }
    m.section(&funcs);

    let mut tables = TableSection::new();
    tables.table(TableType {
        element_type: RefType::FUNCREF,
        minimum: 1,
        maximum: Some(8),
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

    let mut globals = GlobalSection::new();
    globals.global(
        GlobalType {
            val_type: ValType::I32,
            mutable: true,
            shared: false,
        },
        &ConstExpr::i32_const(global_init),
    );
    m.section(&globals);

    let unique_export = format!("__nv_split_{unique_chunk_name}");
    let mut exports = ExportSection::new();
    exports.export("main", ExportKind::Func, 1);
    exports.export(&unique_export, ExportKind::Func, 5);
    exports.export("__nv_split_common", ExportKind::Func, 7);
    m.section(&exports);

    let mut elems = ElementSection::new();
    elems.active(
        Some(0),
        &ConstExpr::i32_const(0),
        Elements::Functions(Cow::Borrowed(&[2])),
    );
    m.section(&elems);

    let mut code = CodeSection::new();
    // 0: primary_helper(x) = global0 + x
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::GlobalGet(0));
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 1: main(x) = primary_helper(x) + call_indirect(0, x)
    {
        let mut f = Function::new([]);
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
    // 2: main_cb(x) = x + 3
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(3));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 3: cross_shared(x) = x * 2 + shared_offset
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(2));
        f.instruction(&Instruction::I32Mul);
        f.instruction(&Instruction::I32Const(shared_offset));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 4: unique_exclusive(x) = x * 10 + unique_bonus
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(10));
        f.instruction(&Instruction::I32Mul);
        f.instruction(&Instruction::I32Const(unique_bonus));
        f.instruction(&Instruction::I32Add);
        for _ in 0..16 {
            f.instruction(&Instruction::I32Const(1));
            f.instruction(&Instruction::I32Add);
            f.instruction(&Instruction::I32Const(1));
            f.instruction(&Instruction::I32Sub);
        }
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 5: __nv_split_<unique>(x)
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::Call(4));
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::Call(3));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::Call(0));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 6: common_exclusive(x) = x * 100 + common_bonus
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(100));
        f.instruction(&Instruction::I32Mul);
        f.instruction(&Instruction::I32Const(common_bonus));
        f.instruction(&Instruction::I32Add);
        for _ in 0..16 {
            f.instruction(&Instruction::I32Const(2));
            f.instruction(&Instruction::I32Add);
            f.instruction(&Instruction::I32Const(2));
            f.instruction(&Instruction::I32Sub);
        }
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 7: __nv_split_common(x)
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::Call(6));
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::Call(3));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::Call(0));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    m.section(&code);

    let bytes = m.finish();
    Validator::new_with_features(WasmFeatures::default())
        .validate_all(&bytes)
        .expect("synthetic bundle WASM must validate");
    bytes
}

fn pack_test_bundle(src_dir: &Path, out_dir: &Path, stem: &str, wasm_bytes: Vec<u8>) -> String {
    fs::create_dir_all(src_dir).expect("mkdir src");
    let wasm_name = format!("{stem}_bg.wasm");
    let wasm_path = src_dir.join(&wasm_name);
    fs::write(&wasm_path, wasm_bytes).expect("write wasm");

    let entry_js = src_dir.join(format!("{stem}.js"));
    fs::write(
        &entry_js,
        format!(
            r#"
let wasm;
async function __wbg_init(moduleOrPath) {{
  if (wasm !== undefined) return wasm;
  const url = moduleOrPath ?? new URL("{wasm_name}", import.meta.url);
  const res = await fetch(url);
  const {{ instance }} = await WebAssembly.instantiate(await res.arrayBuffer(), {{}});
  wasm = instance.exports;
  return wasm;
}}
export {{ __wbg_init as default }};
"#
        ),
    )
    .expect("write entry");

    let mut opts = PackOptions::release(out_dir.to_path_buf());
    opts.wasm_opt = WasmOptOptions {
        sort_funcs: false,
        run_wasm_opt: false,
        strict_tools: false,
        ..Default::default()
    };
    let packed = pack_web_bundle(&BundleInput::single_wasm_bindgen(entry_js, wasm_path), &opts)
        .expect("pack_web_bundle");
    let entry_path = out_dir
        .join(&packed.manifest.entry.path)
        .canonicalize()
        .expect("canonicalize entry path");
    format!("file://{}", entry_path.display())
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
fn two_split_bundles_on_one_page_isolate_chunks_shared_exports_and_urls() {
    let tmp = tempfile::tempdir().expect("tempdir");

    // Bundle A in `dist-a/`: global0=1000, shared(x)=2x+100, alpha(x)=10x+11, common(x)=100x+22
    let url_a = pack_test_bundle(
        &tmp.path().join("src-a"),
        &tmp.path().join("dist-a"),
        "app_a",
        build_bundle_wasm(1000, 100, "alpha", 11, 22),
    );
    // Bundle B in `dist-b/`: global0=5000, shared(x)=2x+700, beta(x)=10x+33, common(x)=100x+44
    let url_b = pack_test_bundle(
        &tmp.path().join("src-b"),
        &tmp.path().join("dist-b"),
        "app_b",
        build_bundle_wasm(5000, 700, "beta", 33, 44),
    );

    // Scenario 1: Disjoint chunks + shared.wasm + colliding `"common"` chunk loaded per bundle.
    let val = run_node_json(&format!(
        r#"
import fs from "node:fs";
import {{ fileURLToPath }} from "node:url";

const fetchedPaths = [];
const fetchSri = {{}};
globalThis.fetch = async (url, init) => {{
  const p = fileURLToPath(url);
  fetchedPaths.push(p);
  if (init && init.integrity) fetchSri[p] = init.integrity;
  const buf = fs.readFileSync(p);
  return {{
    ok: true,
    status: 200,
    headers: new Headers({{ "content-type": "application/wasm" }}),
    arrayBuffer: async () => buf.buffer.slice(buf.byteOffset, buf.byteOffset + buf.byteLength),
  }};
}};
WebAssembly.instantiateStreaming = undefined;

const urlA = {url_a:?};
const urlB = {url_b:?};
const modA = await import(urlA);
const modB = await import(urlB);
const host = globalThis.__nvHost;
const expA = await modA.default();
const expB = await modB.default();

const bundleA = host._bundles.get(urlA);
const bundleB = host._bundles.get(urlB);

// Prototype keys must never resolve as chunks.
const protoLoaded = host.isChunkLoaded("toString");
let protoRejected = false;
try {{
  await host.loadChunk("constructor");
}} catch {{
  protoRejected = true;
}}

// 1. Load Bundle A's exclusive chunk `"alpha"` via unscoped `host.loadChunk("alpha")`.
const fetchesBeforeAlpha = fetchedPaths.length;
await host.loadChunk("alpha");
const fetchesForAlpha = fetchedPaths.slice(fetchesBeforeAlpha);

// Bundle A has loaded `"__shared"` and `"alpha"`; Bundle B must remain completely untouched.
const aLoadedAfterAlpha = [...bundleA._loadedChunks].sort();
const bLoadedAfterAlpha = [...bundleB._loadedChunks].sort();
const bSharedNullAfterAlpha = bundleB._sharedExports === null;
const hostSharedAfterAlpha = host.isChunkLoaded("__shared");
const hostSharedAAfterAlpha = host.isChunkLoaded("__shared", urlA);
const hostSharedBAfterAlpha = host.isChunkLoaded("__shared", urlB);

// Calling Bundle B's `__nv_split_beta` must still trap!
let bBetaTrappedBeforeLoad = false;
try {{
  expB.__nv_split_beta(5);
}} catch (e) {{
  bBetaTrappedBeforeLoad = e instanceof WebAssembly.RuntimeError;
}}
const alphaRes = expA.__nv_split_alpha(5);

// 2. Load Bundle B's exclusive chunk `"beta"` via unscoped `host.loadChunk("beta")`.
const fetchesBeforeBeta = fetchedPaths.length;
await host.loadChunk("beta");
const fetchesForBeta = fetchedPaths.slice(fetchesBeforeBeta);

const betaRes = expB.__nv_split_beta(5);
const sharedExportsDistinct =
  bundleA._sharedExports !== null &&
  bundleB._sharedExports !== null &&
  bundleA._sharedExports !== bundleB._sharedExports;
const hostSharedAfterBoth = host.isChunkLoaded("__shared");

// 3. Colliding `"common"` chunk: load strictly for Bundle A first via `bundleId`.
const fetchesBeforeCommonA = fetchedPaths.length;
await host.loadChunk("common", urlA);
const fetchesForCommonA = fetchedPaths.slice(fetchesBeforeCommonA);
const commonARes = expA.__nv_split_common(5);
const bCommonLoadedAfterA = host.isChunkLoaded("common", urlB);
let bCommonTrappedAfterA = false;
try {{
  expB.__nv_split_common(5);
}} catch (e) {{
  bCommonTrappedAfterA = e instanceof WebAssembly.RuntimeError;
}}

// Now load `"common"` strictly for Bundle B via `bundleId`.
const fetchesBeforeCommonB = fetchedPaths.length;
await host.loadChunk("common", urlB);
const fetchesForCommonB = fetchedPaths.slice(fetchesBeforeCommonB);
const commonBRes = expB.__nv_split_common(5);

// Bundle A's functions must still return exact A values (zero overwrite!).
const alphaResAfterB = expA.__nv_split_alpha(5);
const commonAResAfterB = expA.__nv_split_common(5);

console.log(JSON.stringify({{
  bundleCount: host._bundles.size,
  noGlobalLeak:
    host._loadedChunks === undefined &&
    host._wasmChunks === undefined &&
    host._primaryExports === undefined &&
    host._sharedExports === undefined,
  primaryDistinct: bundleA._primaryExports === expA && bundleB._primaryExports === expB && expA !== expB,
  protoLoaded,
  protoRejected,
  fetchesForAlphaInA: fetchesForAlpha.length === 2 && fetchesForAlpha.every((p) => p.includes("dist-a")),
  fetchesForBetaInB: fetchesForBeta.length === 2 && fetchesForBeta.every((p) => p.includes("dist-b")),
  fetchesForCommonAInA: fetchesForCommonA.length === 1 && fetchesForCommonA[0].includes("dist-a"),
  fetchesForCommonBInB: fetchesForCommonB.length === 1 && fetchesForCommonB[0].includes("dist-b"),
  aLoadedAfterAlpha,
  bLoadedAfterAlpha,
  bSharedNullAfterAlpha,
  hostSharedAfterAlpha,
  hostSharedAAfterAlpha,
  hostSharedBAfterAlpha,
  hostSharedAfterBoth,
  bBetaTrappedBeforeLoad,
  sharedExportsDistinct,
  bCommonLoadedAfterA,
  bCommonTrappedAfterA,
  mainA: expA.main(5),
  mainB: expB.main(5),
  alphaRes,
  alphaResAfterB,
  betaRes,
  commonARes,
  commonAResAfterB,
  commonBRes,
  sriCount: Object.keys(fetchSri).length,
}}));
"#
    ));

    // Expected math at x = 5:
    // Bundle A: primary_helper(5) = 1005, main_cb(5) = 8 => main(5) = 1013
    //           cross_shared(5) = 10 + 100 = 110
    //           alpha(5) = (50 + 11) + 110 + 1005 = 1176
    //           common(5) = (500 + 22) + 110 + 1005 = 1637
    // Bundle B: primary_helper(5) = 5005, main_cb(5) = 8 => main(5) = 5013
    //           cross_shared(5) = 10 + 700 = 710
    //           beta(5) = (50 + 33) + 710 + 5005 = 5798
    //           common(5) = (500 + 44) + 710 + 5005 = 6259
    assert_eq!(val["bundleCount"], 2);
    assert_eq!(val["noGlobalLeak"], true);
    assert_eq!(val["primaryDistinct"], true);
    assert_eq!(val["protoLoaded"], false);
    assert_eq!(val["protoRejected"], true);
    assert_eq!(val["fetchesForAlphaInA"], true);
    assert_eq!(val["fetchesForBetaInB"], true);
    assert_eq!(val["fetchesForCommonAInA"], true);
    assert_eq!(val["fetchesForCommonBInB"], true);
    assert_eq!(val["aLoadedAfterAlpha"], serde_json::json!(["__shared", "alpha"]));
    assert_eq!(val["bLoadedAfterAlpha"], serde_json::json!([]));
    assert_eq!(val["bSharedNullAfterAlpha"], true);
    assert_eq!(val["hostSharedAfterAlpha"], false);
    assert_eq!(val["hostSharedAAfterAlpha"], true);
    assert_eq!(val["hostSharedBAfterAlpha"], false);
    assert_eq!(val["hostSharedAfterBoth"], true);
    assert_eq!(val["bBetaTrappedBeforeLoad"], true);
    assert_eq!(val["sharedExportsDistinct"], true);
    assert_eq!(val["bCommonLoadedAfterA"], false);
    assert_eq!(val["bCommonTrappedAfterA"], true);
    assert_eq!(val["mainA"], 1013);
    assert_eq!(val["mainB"], 5013);
    assert_eq!(val["alphaRes"], 1176);
    assert_eq!(val["alphaResAfterB"], 1176);
    assert_eq!(val["betaRes"], 5798);
    assert_eq!(val["commonARes"], 1637);
    assert_eq!(val["commonAResAfterB"], 1637);
    assert_eq!(val["commonBRes"], 6259);
    assert_eq!(val["sriCount"], 6); // 2 shared + alpha + beta + 2 common

    // Scenario 2: `_initialChunks` + unscoped `loadChunk("common")` across two booted bundles.
    let val2 = run_node_json(&format!(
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

const urlA = {url_a:?};
const urlB = {url_b:?};
globalThis.__nvHost = {{ _initialChunks: ["alpha", "beta"] }};

const modA = await import(urlA);
const modB = await import(urlB);
const host = globalThis.__nvHost;

// Boot only A first: A loads ONLY `"alpha"` + A's `"__shared"`, leaving B untouched.
const expA = await modA.default();
const aAfterBootA = [...host._bundles.get(urlA)._loadedChunks].sort();
const bAfterBootA = [...host._bundles.get(urlB)._loadedChunks].sort();

// Unscoped `loadChunk("common")` while only A is booted loads ONLY A's `"common"` without failing on B!
await host.loadChunk("common");
const aCommonOnlyRes = expA.__nv_split_common(5);
const unscopedCommonLoadedWhileBUnbooted = host.isChunkLoaded("common");
const bAfterUnscopedCommon = [...host._bundles.get(urlB)._loadedChunks].sort();

// Now boot B: B loads `"beta"` + B's `"__shared"`, then unscoped `loadChunk("common")` loads B's `"common"`.
const expB = await modB.default();
const unscopedCommonLoadedAfterBBooted = host.isChunkLoaded("common");
const bAfterBootB = [...host._bundles.get(urlB)._loadedChunks].sort();
await host.loadChunk("common");

console.log(JSON.stringify({{
  aAfterBootA,
  bAfterBootA,
  aCommonOnlyRes,
  unscopedCommonLoadedWhileBUnbooted,
  unscopedCommonLoadedAfterBBooted,
  bAfterUnscopedCommon,
  bAfterBootB,
  alphaRes: expA.__nv_split_alpha(5),
  betaRes: expB.__nv_split_beta(5),
  commonARes: expA.__nv_split_common(5),
  commonBRes: expB.__nv_split_common(5),
}}));
"#
    ));

    assert_eq!(val2["aAfterBootA"], serde_json::json!(["__shared", "alpha"]));
    assert_eq!(val2["bAfterBootA"], serde_json::json!([]));
    assert_eq!(val2["aCommonOnlyRes"], 1637);
    assert_eq!(val2["unscopedCommonLoadedWhileBUnbooted"], true);
    assert_eq!(val2["unscopedCommonLoadedAfterBBooted"], false);
    assert_eq!(val2["bAfterUnscopedCommon"], serde_json::json!([]));
    assert_eq!(val2["bAfterBootB"], serde_json::json!(["__shared", "beta"]));
    assert_eq!(val2["alphaRes"], 1176);
    assert_eq!(val2["betaRes"], 5798);
    assert_eq!(val2["commonARes"], 1637);
    assert_eq!(val2["commonBRes"], 6259);
}

#[test]
fn mixed_wasm_and_js_and_js_plus_js_split_bundles_isolate_and_coexist() {
    use std::collections::BTreeMap;

    use nativeview_web_delivery::manifest::{AssetRecord, JsFallbackAssets};
    use nativeview_web_pack::html::emit_js_fallback_boot_module;
    use nativeview_web_pack::js_codegen::render_js_chunk_loader_js;

    let tmp = tempfile::tempdir().expect("tempdir");

    // 1. Pack a real WASM split bundle (has `"alpha"` and `"common"`).
    let wasm_url = pack_test_bundle(
        &tmp.path().join("src-wasm"),
        &tmp.path().join("dist-wasm"),
        "app_wasm",
        build_bundle_wasm(1000, 100, "alpha", 11, 22),
    );

    // 2. Emit two independent JS-only split bundles in separate directories, each with `"common"` + unique chunk.
    let make_js_bundle = |dir_name: &str, unique_id: &str, tag: &str| -> String {
        let dir = tmp.path().join(dir_name);
        let assets = dir.join("assets");
        fs::create_dir_all(&assets).expect("mkdir js assets");
        fs::write(dir.join("package.json"), r#"{"type":"module"}"#).expect("pkg json");
        fs::write(
            assets.join(format!("chunk_{unique_id}.js")),
            format!("globalThis.__loadedLog.push({tag:?} + ':' + {unique_id:?});\n"),
        )
        .expect("write unique js chunk");
        fs::write(
            assets.join("chunk_common.js"),
            format!("globalThis.__loadedLog.push({tag:?} + ':common');\n"),
        )
        .expect("write common js chunk");
        let mut chunks = BTreeMap::new();
        chunks.insert(unique_id.to_owned(), format!("./chunk_{unique_id}.js"));
        chunks.insert("common".to_owned(), "./chunk_common.js".to_owned());
        let loader = render_js_chunk_loader_js(&chunks, &BTreeMap::new());
        let entry = assets.join("entry.mjs");
        fs::write(&entry, format!("{loader}\nexport const {{ h, b }} = __nvInstallJsChunks();\n"))
            .expect("write js entry");
        format!("file://{}", entry.canonicalize().expect("canon").display())
    };

    let js_a_url = make_js_bundle("dist-js-a", "js_only_a", "jsA");
    let js_b_url = make_js_bundle("dist-js-b", "js_only_b", "jsB");

    let val = run_node_json(&format!(
        r#"
import fs from "node:fs";
import {{ fileURLToPath }} from "node:url";

globalThis.__loadedLog = [];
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

const wasmMod = await import({wasm_url:?});
const expWasm = await wasmMod.default();
const jsA = await import({js_a_url:?});
const jsB = await import({js_b_url:?});
const host = globalThis.__nvHost;

// Unscoped loadChunk("common") must load ALL three: WASM + jsA + jsB (no WebAssembly suppression!).
await host.loadChunk("common");
await host.loadChunk("js_only_a");
await host.loadChunk("js_only_b");

console.log(JSON.stringify({{
  bundleCount: host._bundles.size,
  wasmCommonRes: expWasm.__nv_split_common(5),
  wasmCommonLoaded: host.isChunkLoaded("common", {wasm_url:?}),
  jsACommonLoaded: host.isChunkLoaded("common", {js_a_url:?}),
  jsBCommonLoaded: host.isChunkLoaded("common", {js_b_url:?}),
  jsAOnlyLoaded: host.isChunkLoaded("js_only_a"),
  jsBOnlyLoaded: host.isChunkLoaded("js_only_b"),
  loadedLog: globalThis.__loadedLog.slice().sort(),
}}));
"#
    ));

    assert_eq!(val["bundleCount"], 3);
    assert_eq!(val["wasmCommonRes"], 1637);
    assert_eq!(val["wasmCommonLoaded"], true);
    assert_eq!(val["jsACommonLoaded"], true);
    assert_eq!(val["jsBCommonLoaded"], true);
    assert_eq!(val["jsAOnlyLoaded"], true);
    assert_eq!(val["jsBOnlyLoaded"], true);
    assert_eq!(
        val["loadedLog"],
        serde_json::json!(["jsA:common", "jsA:js_only_a", "jsB:common", "jsB:js_only_b"])
    );

    // 3. P1 #2: JS fallback boot module must unregister its bundle from `_bundles` if `import(app_url)` fails.
    let retry_dir = tmp.path().join("dist-retry");
    let retry_assets = retry_dir.join("assets");
    fs::create_dir_all(&retry_assets).expect("mkdir retry");
    fs::write(retry_dir.join("package.json"), r#"{"type":"module"}"#).expect("pkg");
    fs::write(retry_assets.join("shim.111111111111.js"), "export const __rt = {};\n").expect("shim");
    fs::write(retry_assets.join("chunk_lazy.333333333333.js"), "globalThis.__lazyLoaded = true;\n")
        .expect("chunk");
    let make_rec = |p: &str| AssetRecord {
        path: p.to_owned(),
        hash: "111111111111".to_owned(),
        raw_bytes: 10,
        gz_bytes: None,
        br_bytes: None,
        integrity: None,
    };
    let mut fb_chunks = BTreeMap::new();
    fb_chunks.insert("lazy".to_owned(), make_rec("assets/chunk_lazy.333333333333.js"));
    let fb = JsFallbackAssets {
        shim: make_rec("assets/shim.111111111111.js"),
        app: make_rec("assets/demo.fallback.222222222222.js"),
        shared: None,
        chunks: fb_chunks,
    };
    let boot = emit_js_fallback_boot_module(&retry_dir, "assets", "demo", None, &fb, false, false)
        .expect("emit boot");
    let boot_url = format!(
        "file://{}",
        retry_dir.join(&boot.path).canonicalize().expect("canon").display()
    );
    let app_file_path = retry_assets.join("demo.fallback.222222222222.js");

    let retry_val = run_node_json(&format!(
        r#"
import fs from "node:fs";
import init from {boot_url:?};

globalThis.__rt = {{ initWbg: () => ({{ ok: 1 }}) }};
let firstFailed = false;
try {{
  await init();
}} catch {{
  firstFailed = true;
}}
const bundlesAfterFail = globalThis.__nvHost._bundles.size;

// Now write the missing app file and retry init().
fs.writeFileSync({app_file_path:?}, "export const ready = true;\n");
const exp = await init();
const bundlesAfterRetry = globalThis.__nvHost._bundles.size;
await globalThis.__nvHost.loadChunk("lazy");
const lazyLoaded = globalThis.__nvHost.isChunkLoaded("lazy");

console.log(JSON.stringify({{ firstFailed, bundlesAfterFail, bundlesAfterRetry, ok: exp.ok, lazyLoaded }}));
"#
    ));
    assert_eq!(retry_val["firstFailed"], true);
    assert_eq!(retry_val["bundlesAfterFail"], 0);
    assert_eq!(retry_val["bundlesAfterRetry"], 1);
    assert_eq!(retry_val["ok"], 1);
    assert_eq!(retry_val["lazyLoaded"], true);
}

#[test]
fn proto_chunk_id_sri_and_dual_fetch_failure_have_no_unhandled_rejection() {
    use std::collections::{BTreeMap, BTreeSet};

    use nativeview_web_pack::wasm_split::render_chunk_loader_js_full;

    let tmp = tempfile::tempdir().expect("tempdir");
    let dir = tmp.path().join("proto-test");
    fs::create_dir_all(&dir).expect("mkdir");
    fs::write(dir.join("package.json"), r#"{"type":"module"}"#).expect("pkg");

    let mut chunks = BTreeMap::new();
    chunks.insert("__proto__".to_owned(), "./chunk___proto__.wasm".to_owned());
    chunks.insert("__shared".to_owned(), "./shared.wasm".to_owned());
    chunks.insert("dep".to_owned(), "./chunk_dep.wasm".to_owned());

    let mut sri = BTreeMap::new();
    sri.insert("__proto__".to_owned(), "sha384-protoDigest".to_owned());
    sri.insert("__shared".to_owned(), "sha384-sharedDigest".to_owned());
    sri.insert("dep".to_owned(), "sha384-depDigest".to_owned());

    let mut shared_deps = BTreeSet::new();
    shared_deps.insert("dep".to_owned());

    let loader_js = render_chunk_loader_js_full(&chunks, &sri, &shared_deps);
    let mod_path = dir.join("entry.mjs");
    fs::write(
        &mod_path,
        format!("{loader_js}\nexport default __nv_wrap_split_init(async () => ({{ __indirect_function_table: {{}} }}));\n"),
    )
    .expect("write entry");
    let mod_url = format!("file://{}", mod_path.canonicalize().expect("canon").display());

    // Build a valid minimal empty WASM module bytes (8-byte header).
    let minimal_wasm: [u8; 8] = [0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];

    let val = run_node_json(&format!(
        r#"
let unhandled = 0;
process.on("unhandledRejection", () => {{ unhandled += 1; }});

const seenSri = new Map();
const minimal = new Uint8Array({minimal_wasm:?});
globalThis.fetch = async (url, init) => {{
  const href = String(url);
  if (href.includes("chunk___proto__.wasm")) {{
    seenSri.set("__proto__", init?.integrity || null);
    return {{
      ok: true,
      status: 200,
      headers: new Headers({{ "content-type": "application/wasm" }}),
      arrayBuffer: async () => minimal.buffer.slice(0),
    }};
  }}
  // Simulate BOTH chunk_dep and shared.wasm failing simultaneously!
  return {{ ok: false, status: 503, headers: new Headers() }};
}};
WebAssembly.instantiateStreaming = undefined;

const mod = await import({mod_url:?});
await mod.default();
const host = globalThis.__nvHost;

// 1. `"__proto__"` chunk ID must work with SRI and must NOT mutate Object.prototype.
const protoCleanBefore = ({{}}).toString === Object.prototype.toString;
await host.loadChunk("__proto__");
const protoLoaded = host.isChunkLoaded("__proto__");
const protoCleanAfter = ({{}}).toString === Object.prototype.toString;

// 2. Dual failure (chunk_dep + shared.wasm) must reject loadChunk cleanly with 0 unhandledRejection events.
let depRejected = false;
try {{
  await host.loadChunk("dep");
}} catch {{
  depRejected = true;
}}
await new Promise((r) => setTimeout(r, 30));

console.log(JSON.stringify({{
  protoCleanBefore,
  protoLoaded,
  protoCleanAfter,
  protoSri: seenSri.get("__proto__"),
  depRejected,
  unhandled,
}}));
"#
    ));

    assert_eq!(val["protoCleanBefore"], true);
    assert_eq!(val["protoLoaded"], true);
    assert_eq!(val["protoCleanAfter"], true);
    assert_eq!(val["protoSri"], "sha384-protoDigest");
    assert_eq!(val["depRejected"], true);
    assert_eq!(val["unhandled"], 0);
}
