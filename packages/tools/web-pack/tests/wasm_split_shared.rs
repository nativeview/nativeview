//! Multi-route shared WASM chunk extraction, edge-case soundness, and 120-route scale tests.
#![cfg(all(test, feature = "bundle"))]

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::process::Command;
use std::time::Instant;

use nativeview_web_pack::wasm_opt::{WasmDebugInfo, WasmOptOptions};
use nativeview_web_pack::wasm_split::{
    SPLIT_ENV_MODULE, SplitError, SplitOptions, SplitOutput, SplitResult,
    render_chunk_loader_js_with_deps, shared_import_module_name, split_wasm_module,
    split_wasm_module_with_options,
};
use nativeview_web_pack::{BundleInput, PackOptions, pack_web_bundle};
use wasm_encoder::{
    CodeSection, ConstExpr, CustomSection, DataSection, ElementSection, Elements, ExportKind,
    ExportSection, Function, FunctionSection, ImportSection, Instruction, MemArg, MemorySection,
    MemoryType, Module, RefType, TableSection, TableType, TypeSection, ValType,
};
use wasmparser::{ExternalKind, Parser, Payload, Validator, WasmFeatures};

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

fn ext_kind_tag(kind: ExternalKind) -> u8 {
    match kind {
        ExternalKind::Func => 0,
        ExternalKind::Table => 1,
        ExternalKind::Memory => 2,
        ExternalKind::Global => 3,
        ExternalKind::Tag => 4,
    }
}

/// Validates every WASM module in `out` and mechanically verifies that every function/memory/table
/// import in every shared chunk and route chunk resolves to an exact export on Primary or an
/// upstream shared chunk declared in `shared_deps` (and earlier in `shared_order`).
fn verify_full_linkage_and_dag(out: &SplitOutput) {
    let mut primary_exports: BTreeSet<(u8, String)> = BTreeSet::new();
    for payload in Parser::new(0).parse_all(&out.primary) {
        if let Payload::ExportSection(reader) = payload.expect("parse primary") {
            for exp in reader {
                let exp = exp.expect("primary export");
                primary_exports.insert((ext_kind_tag(exp.kind), exp.name.to_owned()));
            }
        }
    }

    let mut shared_exports: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut order_pos: BTreeMap<String, usize> = BTreeMap::new();
    assert_eq!(out.shared_order.len(), out.shared_chunks.len());

    for (pos, sid) in out.shared_order.iter().enumerate() {
        order_pos.insert(sid.clone(), pos);
        let sc = &out.shared_chunks[sid];
        let validation = Validator::new_with_features(WasmFeatures::default()).validate_all(&sc.wasm);
        assert!(validation.is_ok(), "shared chunk {sid} invalid: {:?}", validation.err());

        // Every declared dep must appear strictly earlier in `shared_order`.
        let mut dep_mod_to_id = BTreeMap::new();
        for dep in &sc.shared_deps {
            let dep_pos = order_pos.get(dep);
            assert!(dep_pos.is_some(), "shared chunk {sid} dep {dep} not emitted before it");
            assert!(
                dep_pos.copied().is_some_and(|dp| dp < pos),
                "non-topological shared dep {sid} -> {dep}"
            );
            dep_mod_to_id.insert(shared_import_module_name(dep), dep.clone());
        }

        let mut exports = BTreeSet::new();
        for payload in Parser::new(0).parse_all(&sc.wasm) {
            match payload.expect("parse shared") {
                Payload::ImportSection(reader) => {
                    for imp in reader {
                        let imp = imp.expect("shared import");
                        if imp.module == SPLIT_ENV_MODULE {
                            let kind = match imp.ty {
                                wasmparser::TypeRef::Func(_) => ExternalKind::Func,
                                wasmparser::TypeRef::Table(_) => ExternalKind::Table,
                                wasmparser::TypeRef::Memory(_) => ExternalKind::Memory,
                                wasmparser::TypeRef::Global(_) => ExternalKind::Global,
                                wasmparser::TypeRef::Tag(_) => ExternalKind::Tag,
                            };
                            assert!(
                                primary_exports.contains(&(ext_kind_tag(kind), imp.name.to_owned())),
                                "shared {sid} imports missing primary {kind:?} {}",
                                imp.name
                            );
                        } else {
                            let dep_id = dep_mod_to_id.get(imp.module);
                            assert!(
                                dep_id.is_some(),
                                "shared {sid} imports from undeclared module {}",
                                imp.module
                            );
                            if let Some(dep_id) = dep_id {
                                assert!(
                                    shared_exports[dep_id].contains(imp.name),
                                    "shared {sid} imports missing {} from {dep_id}",
                                    imp.name
                                );
                            }
                        }
                    }
                }
                Payload::ExportSection(reader) => {
                    for exp in reader {
                        exports.insert(exp.expect("shared export").name.to_owned());
                    }
                }
                _ => {}
            }
        }
        shared_exports.insert(sid.clone(), exports);
    }

    for (cid, rc) in &out.chunks {
        let validation = Validator::new_with_features(WasmFeatures::default()).validate_all(&rc.wasm);
        assert!(validation.is_ok(), "route chunk {cid} invalid: {:?}", validation.err());
        assert_eq!(rc.depends_on_shared, !rc.shared_deps.is_empty());

        let mut prev_pos = None;
        let mut dep_mod_to_id = BTreeMap::new();
        for dep in &rc.shared_deps {
            let p = order_pos[dep];
            if let Some(prev) = prev_pos {
                assert!(prev < p, "route {cid} shared_deps not topologically ordered");
            }
            prev_pos = Some(p);
            dep_mod_to_id.insert(shared_import_module_name(dep), dep.clone());
        }

        for payload in Parser::new(0).parse_all(&rc.wasm) {
            if let Payload::ImportSection(reader) = payload.expect("parse route") {
                for imp in reader {
                    let imp = imp.expect("route import");
                    if imp.module != SPLIT_ENV_MODULE {
                        let dep_id = dep_mod_to_id.get(imp.module);
                        assert!(
                            dep_id.is_some(),
                            "route {cid} imports from undeclared module {}",
                            imp.module
                        );
                        if let Some(dep_id) = dep_id {
                            assert!(
                                shared_exports[dep_id].contains(imp.name),
                                "route {cid} imports missing {} from {dep_id}",
                                imp.name
                            );
                        }
                    }
                }
            }
        }
    }
}

fn pad_ops(f: &mut Function, reps: usize, c: i32) {
    for _ in 0..reps {
        f.instruction(&Instruction::I32Const(c));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::I32Const(c));
        f.instruction(&Instruction::I32Sub);
    }
}

/// Builds a diamond dependency graph across 3 routes:
/// - `main(x)` -> x + 1 (boot core)
/// - `base_shared(x)` -> x * 2 + 10 (used by ALL 3 routes via left & right)
/// - `left_shared(x)` -> `base_shared(x)` + 100 (used by `left` and `both`)
/// - `right_shared(x)` -> `base_shared(x)` + 200 (used by `right` and `both`)
/// - `__nv_split_left(x)` -> `left_shared(x)` + 1
/// - `__nv_split_right(x)` -> `right_shared(x)` + 2
/// - `__nv_split_both(x)` -> `left_shared(x)` + `right_shared(x)` + 3
fn build_diamond_wasm() -> Vec<u8> {
    let mut m = Module::new();
    let mut types = TypeSection::new();
    types.ty().function([ValType::I32], [ValType::I32]);
    m.section(&types);

    let mut funcs = FunctionSection::new();
    for _ in 0..7 {
        funcs.function(0);
    }
    m.section(&funcs);

    let mut exports = ExportSection::new();
    exports.export("main", ExportKind::Func, 0);
    exports.export("__nv_split_left", ExportKind::Func, 4);
    exports.export("__nv_split_right", ExportKind::Func, 5);
    exports.export("__nv_split_both", ExportKind::Func, 6);
    m.section(&exports);

    let mut code = CodeSection::new();
    // 0: main(x) = x + 1
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(1));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 1: base_shared(x) = x * 2 + 10
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(2));
        f.instruction(&Instruction::I32Mul);
        f.instruction(&Instruction::I32Const(10));
        f.instruction(&Instruction::I32Add);
        pad_ops(&mut f, 20, 7);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 2: left_shared(x) = base_shared(x) + 100
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::Call(1));
        f.instruction(&Instruction::I32Const(100));
        f.instruction(&Instruction::I32Add);
        pad_ops(&mut f, 20, 11);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 3: right_shared(x) = base_shared(x) + 200
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::Call(1));
        f.instruction(&Instruction::I32Const(200));
        f.instruction(&Instruction::I32Add);
        pad_ops(&mut f, 20, 13);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 4: __nv_split_left(x) = left_shared(x) + 1
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::Call(2));
        f.instruction(&Instruction::I32Const(1));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 5: __nv_split_right(x) = right_shared(x) + 2
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::Call(3));
        f.instruction(&Instruction::I32Const(2));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 6: __nv_split_both(x) = left_shared(x) + right_shared(x) + 3
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::Call(2));
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::Call(3));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::I32Const(3));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    m.section(&code);
    m.finish()
}

#[test]
fn diamond_dependency_graph_emits_layered_shared_dag_and_loads_in_parallel_deduped_in_node() {
    let wasm = build_diamond_wasm();
    let SplitResult::Split(out) = split_wasm_module(&wasm).expect("split diamond") else {
        panic!("expected Split");
    };

    verify_full_linkage_and_dag(&out);
    assert_eq!(out.shared_chunks.len(), 3, "expected base + left + right shared chunks");
    assert!(out.shared.is_none(), "multi-shared output exposes all chunks in shared_chunks");
    assert_eq!(out.primary_defined_funcs, 4); // main + 3 trampolines (0 shared funcs in core!)

    let base_id = &out.shared_order[0];
    assert!(out.shared_chunks[base_id].shared_deps.is_empty());
    assert_eq!(
        out.shared_chunks[base_id].route_users,
        vec!["both", "left", "right"]
    );
    assert_eq!(out.chunks["left"].shared_deps.len(), 2);
    assert_eq!(out.chunks["right"].shared_deps.len(), 2);
    assert_eq!(out.chunks["both"].shared_deps.len(), 3);
    assert_eq!(&out.chunks["both"].shared_deps[0], base_id);

    // Pack end-to-end and verify live parallel `Promise.all` loading & deduplication in Node.js!
    let tmp = tempfile::tempdir().expect("tempdir");
    let src_dir = tmp.path().join("src");
    let out_dir = tmp.path().join("dist");
    fs::create_dir_all(&src_dir).expect("mkdir");
    let wasm_path = src_dir.join("diamond_bg.wasm");
    fs::write(&wasm_path, &wasm).expect("write wasm");
    let entry_js = src_dir.join("diamond.js");
    fs::write(
        &entry_js,
        r#"
let wasm;
async function init(moduleOrPath) {
  if (wasm !== undefined) return wasm;
  const url = moduleOrPath ?? new URL("diamond_bg.wasm", import.meta.url);
  const res = await fetch(url);
  const { instance } = await WebAssembly.instantiate(await res.arrayBuffer(), {});
  wasm = instance.exports;
  return wasm;
}
export { init as default };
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
    let packed = pack_web_bundle(&BundleInput::single_wasm_bindgen(entry_js, wasm_path), &opts)
        .expect("pack diamond");
    // 3 shared chunks + 3 route chunks = 6 lazy wasm_chunks.
    assert_eq!(packed.manifest.wasm_chunks.len(), 6);

    let entry_url = format!(
        "file://{}",
        out_dir
            .join(&packed.manifest.entry.path)
            .canonicalize()
            .expect("canon")
            .display()
    );
    let val = run_node_json(&format!(
        r#"
import fs from "node:fs";
import {{ fileURLToPath }} from "node:url";

const fetchCounts = {{}};
globalThis.fetch = async (url) => {{
  const p = fileURLToPath(url);
  fetchCounts[p] = (fetchCounts[p] || 0) + 1;
  // Tiny async tick so concurrent Promise.all calls overlap while in-flight!
  await new Promise((r) => setTimeout(r, 5));
  const buf = fs.readFileSync(p);
  return {{
    ok: true,
    status: 200,
    headers: new Headers({{ "content-type": "application/wasm" }}),
    arrayBuffer: async () => buf.buffer.slice(buf.byteOffset, buf.byteOffset + buf.byteLength),
  }};
}};
WebAssembly.instantiateStreaming = undefined;

const mod = await import({entry_url:?});
const host = globalThis.__nvHost;
const exp = await mod.default();
const fetchesAfterBoot = Object.values(fetchCounts).reduce((a, b) => a + b, 0);

// Concurrently load `both` twice AND `left` once: every shared chunk must be fetched ONCE!
await Promise.all([
  host.loadChunk("both"),
  host.loadChunk("both"),
  host.loadChunk("left"),
]);
// Re-entering `both` and loading `right` (which reuses already-loaded base & right_shared):
await host.loadChunk("both");
await host.loadChunk("right");

const maxSingleFileFetches = Math.max(...Object.values(fetchCounts));
console.log(JSON.stringify({{
  fetchesAfterBoot,
  totalUniqueFiles: Object.keys(fetchCounts).length,
  totalFetches: Object.values(fetchCounts).reduce((a, b) => a + b, 0),
  maxSingleFileFetches,
  mainRes: exp.main(5),
  leftRes: exp.__nv_split_left(5),
  rightRes: exp.__nv_split_right(5),
  bothRes: exp.__nv_split_both(5),
}}));
"#
    ));

    // Math at x=5: base=20, left_shared=120, right_shared=220
    // left(5)=121, right(5)=222, both(5)=120+220+3=343
    assert_eq!(val["fetchesAfterBoot"], 1);
    assert_eq!(val["totalUniqueFiles"], 7); // 1 primary + 3 shared + 3 routes
    assert_eq!(val["totalFetches"], 7);
    assert_eq!(val["maxSingleFileFetches"], 1, "every chunk must be fetched/instantiated once");
    assert_eq!(val["mainRes"], 6);
    assert_eq!(val["leftRes"], 121);
    assert_eq!(val["rightRes"], 222);
    assert_eq!(val["bothRes"], 343);
}

#[test]
fn shared_call_cycles_stay_in_one_shared_chunk_and_execute_in_node() {
    // Mutual recursion `even(n) <-> odd(n)` shared by routes `a` & `b`, plus a second shared
    // helper `helper_bc` shared by `b` & `c` so multiple shared chunks are emitted.
    let mut m = Module::new();
    let mut types = TypeSection::new();
    types.ty().function([ValType::I32], [ValType::I32]);
    m.section(&types);

    let mut funcs = FunctionSection::new();
    for _ in 0..7 {
        funcs.function(0);
    }
    m.section(&funcs);

    let mut exports = ExportSection::new();
    exports.export("main", ExportKind::Func, 0);
    exports.export("__nv_split_a", ExportKind::Func, 4);
    exports.export("__nv_split_b", ExportKind::Func, 5);
    exports.export("__nv_split_c", ExportKind::Func, 6);
    m.section(&exports);

    let mut code = CodeSection::new();
    // 0: main(x) = x
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 1: even(n): if n == 0 { 1 } else { odd(n - 1) }
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Eqz);
        f.instruction(&Instruction::If(wasm_encoder::BlockType::Result(ValType::I32)));
        f.instruction(&Instruction::I32Const(1));
        f.instruction(&Instruction::Else);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(1));
        f.instruction(&Instruction::I32Sub);
        f.instruction(&Instruction::Call(2));
        f.instruction(&Instruction::End);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 2: odd(n): if n == 0 { 0 } else { even(n - 1) }
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Eqz);
        f.instruction(&Instruction::If(wasm_encoder::BlockType::Result(ValType::I32)));
        f.instruction(&Instruction::I32Const(0));
        f.instruction(&Instruction::Else);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(1));
        f.instruction(&Instruction::I32Sub);
        f.instruction(&Instruction::Call(1));
        f.instruction(&Instruction::End);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 3: helper_bc(x) = x + 40
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(40));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 4: __nv_split_a(n) = even(n)
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::Call(1));
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 5: __nv_split_b(n) = odd(n) + helper_bc(n)
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::Call(2));
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::Call(3));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 6: __nv_split_c(n) = helper_bc(n)
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::Call(3));
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    m.section(&code);

    let wasm = m.finish();
    let SplitResult::Split(out) = split_wasm_module(&wasm).expect("split cycle") else {
        panic!("expected Split");
    };
    verify_full_linkage_and_dag(&out);
    assert_eq!(out.shared_chunks.len(), 2, "cycle {{even, odd}} and helper_bc are distinct clusters");
    assert_eq!(out.primary_defined_funcs, 4); // main + 3 trampolines

    let tmp = tempfile::tempdir().expect("tempdir");
    let p_path = tmp.path().join("primary.wasm");
    fs::write(&p_path, &out.primary).expect("write p");
    let mut s_files = Vec::new();
    for sid in &out.shared_order {
        let p = tmp.path().join(format!("{sid}.wasm"));
        fs::write(&p, &out.shared_chunks[sid].wasm).expect("write shared");
        s_files.push((shared_import_module_name(sid), p.to_string_lossy().into_owned()));
    }
    let mut r_files = BTreeMap::new();
    for (cid, rc) in &out.chunks {
        let p = tmp.path().join(format!("chunk_{cid}.wasm"));
        fs::write(&p, &rc.wasm).expect("write route");
        r_files.insert(cid.clone(), p.to_string_lossy().into_owned());
    }

    let s_files_json = serde_json::to_string(&s_files).expect("serialize s_files");
    let r_files_json = serde_json::to_string(&r_files).expect("serialize r_files");
    let val = run_node_json(&format!(
        r#"
import fs from "node:fs";
const {{ instance: p }} = await WebAssembly.instantiate(fs.readFileSync({p:?}), {{}});
const imports = {{ __nv_split_env: p.exports }};
for (const [modName, path] of {s_files_json}) {{
  const {{ instance: s }} = await WebAssembly.instantiate(fs.readFileSync(path), imports);
  imports[modName] = s.exports;
}}
for (const path of Object.values({r_files_json})) {{
  await WebAssembly.instantiate(fs.readFileSync(path), imports);
}}
console.log(JSON.stringify({{
  a6: p.exports.__nv_split_a(6),
  a7: p.exports.__nv_split_a(7),
  b7: p.exports.__nv_split_b(7),
  c5: p.exports.__nv_split_c(5),
}}));
"#,
        p = p_path.to_string_lossy(),
    ));
    assert_eq!(val["a6"], 1);
    assert_eq!(val["a7"], 0);
    assert_eq!(val["b7"], 48); // odd(7)=1 + helper_bc(7)=47
    assert_eq!(val["c5"], 45);
}

#[test]
fn shared_rodata_referenced_by_both_shared_chunk_and_route_chunk_is_ordered_upstream() {
    // `rodata_common` at [64..96) is read by:
    // - `shared_ab()` (called by routes `a` and `b`)
    // - directly by route `c` (NOT calling `shared_ab`)
    // Thus:
    // - `rodata_common` has routes {a, b, c} -> upstream shared chunk S_data
    // - `shared_ab` has routes {a, b} -> downstream shared chunk S_ab (depends on S_data!)
    // - Primary contains ZERO bytes of `rodata_common`!
    let primary_ro = b"PRIMARY_ONLY_BYTES_0123456789!!!";
    let common_ro = b"COMMON_SHARED_AND_ROUTE_RODATA!!";
    let mut seg = Vec::new();
    seg.extend_from_slice(primary_ro);
    seg.extend_from_slice(common_ro);

    let mut m = Module::new();
    let mut types = TypeSection::new();
    types.ty().function([], [ValType::I32]);
    m.section(&types);

    let mut funcs = FunctionSection::new();
    for _ in 0..5 {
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
    exports.export("__nv_split_a", ExportKind::Func, 2);
    exports.export("__nv_split_b", ExportKind::Func, 3);
    exports.export("__nv_split_c", ExportKind::Func, 4);
    m.section(&exports);

    let u8_ma = MemArg {
        offset: 0,
        align: 0,
        memory_index: 0,
    };
    let mut code = CodeSection::new();
    // 0: main() -> mem[32] ('P')
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::I32Const(32));
        f.instruction(&Instruction::I32Load8U(u8_ma));
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 1: shared_ab() -> mem[64] ('C') + 10
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::I32Const(64));
        f.instruction(&Instruction::I32Load8U(u8_ma));
        f.instruction(&Instruction::I32Const(10));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 2: __nv_split_a() -> shared_ab() + 1
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::Call(1));
        f.instruction(&Instruction::I32Const(1));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 3: __nv_split_b() -> shared_ab() + 2
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::Call(1));
        f.instruction(&Instruction::I32Const(2));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 4: __nv_split_c() -> mem[64] ('C') + 3
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::I32Const(64));
        f.instruction(&Instruction::I32Load8U(u8_ma));
        f.instruction(&Instruction::I32Const(3));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    m.section(&code);

    let mut datas = DataSection::new();
    datas.active(0, &ConstExpr::i32_const(32), seg.iter().copied());
    m.section(&datas);

    let mut symtab = Vec::new();
    push_uleb(&mut symtab, 2);
    for (name, off, sz) in [
        (b"primary_ro".as_slice(), 0u64, 32u64),
        (b"common_ro".as_slice(), 32u64, 32u64),
    ] {
        symtab.push(1);
        push_uleb(&mut symtab, 0);
        push_uleb(&mut symtab, name.len() as u64);
        symtab.extend_from_slice(name);
        push_uleb(&mut symtab, 0);
        push_uleb(&mut symtab, off);
        push_uleb(&mut symtab, sz);
    }
    let mut linking = Vec::new();
    push_uleb(&mut linking, 2);
    linking.push(8);
    push_uleb(&mut linking, symtab.len() as u64);
    linking.extend_from_slice(&symtab);
    m.section(&CustomSection {
        name: Cow::Borrowed("linking"),
        data: Cow::Borrowed(&linking),
    });

    let mut reloc_data = Vec::new();
    push_uleb(&mut reloc_data, 11);
    push_uleb(&mut reloc_data, 0);
    m.section(&CustomSection {
        name: Cow::Borrowed("reloc.DATA"),
        data: Cow::Borrowed(&reloc_data),
    });

    let pre = m.clone().finish();
    let mut code_start = 0usize;
    let mut code_bytes = Vec::new();
    let mut body_ranges = Vec::new();
    for payload in Parser::new(0).parse_all(&pre) {
        match payload.expect("parse") {
            Payload::CodeSectionStart { range, .. } => {
                code_start = range.start;
                code_bytes = pre[range].to_vec();
            }
            Payload::CodeSectionEntry(body) => {
                let r = body.range();
                body_ranges.push((r.start - code_start, r.end - code_start));
            }
            _ => {}
        }
    }
    let find_const = |def_idx: usize, val: i32| -> usize {
        let mut needle = vec![0x41u8];
        let mut v = i64::from(val);
        loop {
            let byte = (v & 0x7f) as u8;
            v >>= 7;
            if (v == 0 && (byte & 0x40) == 0) || (v == -1 && (byte & 0x40) != 0) {
                needle.push(byte);
                break;
            }
            needle.push(byte | 0x80);
        }
        let (s, e) = body_ranges[def_idx];
        s + code_bytes[s..e]
            .windows(needle.len())
            .position(|w| w == needle.as_slice())
            .expect("const")
            + 1
    };
    let entries = [
        (find_const(0, 32), 0u64),
        (find_const(1, 64), 1u64),
        (find_const(4, 64), 1u64),
    ];
    let mut reloc_code = Vec::new();
    push_uleb(&mut reloc_code, 10);
    push_uleb(&mut reloc_code, entries.len() as u64);
    for (off, sym) in entries {
        reloc_code.push(4);
        push_uleb(&mut reloc_code, off as u64);
        push_uleb(&mut reloc_code, sym);
        reloc_code.push(0);
    }
    m.section(&CustomSection {
        name: Cow::Borrowed("reloc.CODE"),
        data: Cow::Borrowed(&reloc_code),
    });

    let wasm = m.finish();
    let SplitResult::Split(out) = split_wasm_module(&wasm).expect("split rodata dag") else {
        panic!("expected Split");
    };
    verify_full_linkage_and_dag(&out);
    assert!(!out.primary.windows(common_ro.len()).any(|w| w == common_ro));
    assert_eq!(out.shared_chunks.len(), 2, "rodata_common ({{a,b,c}}) + shared_ab ({{a,b}})");

    let data_chunk_id = &out.shared_order[0];
    let fn_chunk_id = &out.shared_order[1];
    assert_eq!(out.shared_chunks[data_chunk_id].shared_data_bytes, common_ro.len());
    assert_eq!(out.shared_chunks[fn_chunk_id].shared_deps, vec![data_chunk_id.clone()]);
    assert_eq!(out.chunks["c"].shared_deps, vec![data_chunk_id.clone()]);
    assert_eq!(
        out.chunks["a"].shared_deps,
        vec![data_chunk_id.clone(), fn_chunk_id.clone()]
    );

    // Live Node.js check: loading ONLY route `c` + its declared deps reads exact `'C' + 3`!
    let tmp = tempfile::tempdir().expect("tempdir");
    let p_path = tmp.path().join("p.wasm");
    let d_path = tmp.path().join("d.wasm");
    let c_path = tmp.path().join("c.wasm");
    fs::write(&p_path, &out.primary).expect("write p");
    fs::write(&d_path, &out.shared_chunks[data_chunk_id].wasm).expect("write d");
    fs::write(&c_path, &out.chunks["c"].wasm).expect("write c");

    let val = run_node_json(&format!(
        r#"
import fs from "node:fs";
const {{ instance: p }} = await WebAssembly.instantiate(fs.readFileSync({p:?}), {{}});
await WebAssembly.instantiate(fs.readFileSync({d:?}), {{ __nv_split_env: p.exports }});
await WebAssembly.instantiate(fs.readFileSync({c:?}), {{ __nv_split_env: p.exports }});
console.log(JSON.stringify({{ main: p.exports.main(), c: p.exports.__nv_split_c() }}));
"#,
        p = p_path.to_string_lossy(),
        d = d_path.to_string_lossy(),
        c = c_path.to_string_lossy(),
    ));
    assert_eq!(val["main"], i64::from(b'P'));
    assert_eq!(val["c"], i64::from(b'C') + 3);
}

#[test]
fn edge_cases_empty_routes_single_route_reserved_ids_and_budget_thresholds() {
    // 1. Single-route app emits zero shared chunks.
    {
        let mut m = Module::new();
        let mut types = TypeSection::new();
        types.ty().function([], []);
        m.section(&types);
        let mut funcs = FunctionSection::new();
        funcs.function(0);
        funcs.function(0);
        m.section(&funcs);
        let mut exports = ExportSection::new();
        exports.export("__nv_split_solo", ExportKind::Func, 1);
        m.section(&exports);
        let mut code = CodeSection::new();
        let mut helper = Function::new([]);
        helper.instruction(&Instruction::End);
        code.function(&helper);
        let mut root = Function::new([]);
        root.instruction(&Instruction::Call(0));
        root.instruction(&Instruction::End);
        code.function(&root);
        m.section(&code);

        let SplitResult::Split(out) = split_wasm_module(&m.finish()).expect("single route") else {
            panic!("expected Split");
        };
        assert!(out.shared_chunks.is_empty());
        assert!(out.shared.is_none());
        assert!(out.chunks["solo"].shared_deps.is_empty());
        assert_eq!(out.chunks["solo"].exclusive_funcs, 2);
    }

    // 2. Empty routes emit valid chunks with 0 shared chunks.
    {
        let mut m = Module::new();
        let mut types = TypeSection::new();
        types.ty().function([], []);
        m.section(&types);
        let mut funcs = FunctionSection::new();
        funcs.function(0);
        funcs.function(0);
        m.section(&funcs);
        let mut exports = ExportSection::new();
        exports.export("__nv_split_empty_a", ExportKind::Func, 0);
        exports.export("__nv_split_empty_b", ExportKind::Func, 1);
        m.section(&exports);
        let mut code = CodeSection::new();
        for _ in 0..2 {
            let mut f = Function::new([]);
            f.instruction(&Instruction::End);
            code.function(&f);
        }
        m.section(&code);

        let SplitResult::Split(out) = split_wasm_module(&m.finish()).expect("empty routes") else {
            panic!("expected Split");
        };
        verify_full_linkage_and_dag(&out);
        assert!(out.shared_chunks.is_empty());
        assert_eq!(out.chunks.len(), 2);
        assert_eq!(out.chunks["empty_a"].exclusive_funcs, 1);
        assert_eq!(out.chunks["empty_b"].exclusive_funcs, 1);
    }

    // 3. Reserved `__shared*` export chunk IDs are rejected.
    for bad_export in ["__nv_split___shared", "__nv_split___shared_deadbeef"] {
        let mut m = Module::new();
        let mut types = TypeSection::new();
        types.ty().function([], []);
        m.section(&types);
        let mut funcs = FunctionSection::new();
        funcs.function(0);
        m.section(&funcs);
        let mut exports = ExportSection::new();
        exports.export(bad_export, ExportKind::Func, 0);
        m.section(&exports);
        let mut code = CodeSection::new();
        let mut f = Function::new([]);
        f.instruction(&Instruction::End);
        code.function(&f);
        m.section(&code);

        assert!(matches!(
            split_wasm_module(&m.finish()),
            Err(SplitError::InvalidChunkId { .. })
        ));
    }

    // 4. `min_shared_routes`, `min_shared_bytes`, and `max_shared_chunks` thresholds on diamond graph.
    let diamond = build_diamond_wasm();

    // `max_shared_chunks = 0` disables shared extraction completely.
    let SplitResult::Split(no_shared) = split_wasm_module_with_options(
        &diamond,
        &SplitOptions {
            max_shared_chunks: 0,
            ..Default::default()
        },
    )
    .expect("max=0")
    else {
        panic!("expected Split");
    };
    assert!(no_shared.shared_chunks.is_empty());
    assert_eq!(no_shared.primary_defined_funcs, 7); // all 3 shared funcs kept in Primary

    // `max_shared_chunks = 2` merges 3 shared clusters down to <= 2 without breaking DAG!
    let SplitResult::Split(capped) = split_wasm_module_with_options(
        &diamond,
        &SplitOptions {
            max_shared_chunks: 2,
            ..Default::default()
        },
    )
    .expect("max=2")
    else {
        panic!("expected Split");
    };
    verify_full_linkage_and_dag(&capped);
    assert_eq!(capped.shared_chunks.len(), 2);
    assert_eq!(capped.primary_defined_funcs, 4); // still zero shared funcs in core!

    // `min_shared_routes = 3` extracts only `base_shared` (used by 3 routes), keeping 2-route
    // `left_shared` and `right_shared` in Primary (and since they call `base_shared`, Primary
    // closure pulls `base_shared` too -> 0 shared chunks, sound!).
    let SplitResult::Split(min3) = split_wasm_module_with_options(
        &diamond,
        &SplitOptions {
            min_shared_routes: 3,
            ..Default::default()
        },
    )
    .expect("min3")
    else {
        panic!("expected Split");
    };
    verify_full_linkage_and_dag(&min3);
    assert!(min3.shared_chunks.is_empty());

    // `min_shared_bytes` higher than total shared bytes falls back cleanly to Primary.
    let SplitResult::Split(high_bytes) = split_wasm_module_with_options(
        &diamond,
        &SplitOptions {
            min_shared_bytes: 1_000_000,
            ..Default::default()
        },
    )
    .expect("high min_shared_bytes")
    else {
        panic!("expected Split");
    };
    verify_full_linkage_and_dag(&high_bytes);
    assert!(high_bytes.shared_chunks.is_empty());
    assert_eq!(high_bytes.primary_defined_funcs, 7);
}

/// Synthesizes a 120-route WASM module with overlapping feature clusters:
/// - Boot core: 3 functions (`boot_core_0..2`, exported `main`)
/// - Global lazy utility cluster (`util`, 10 funcs including a 2-func mutual-recursion cycle):
///   reached by ALL 120 routes, NOT by boot!
/// - `forms` cross-cutting utility (8 funcs, calls `util`): reached by `auth` (0..24) ∪ `settings` (92..120)
/// - 5 overlapping domain clusters (each calls `util`, some overlap on boundary routes!):
///   - `auth`     (routes  0..24): 12 funcs (also calls `forms`)
///   - `charts`   (routes 20..48): 16 funcs (overlaps `auth` on 20..24)
///   - `editor`   (routes 44..72): 16 funcs (overlaps `charts` on 44..48)
///   - `tables`   (routes 68..96): 16 funcs (overlaps `editor` on 68..72)
///   - `settings` (routes 92..120): 12 funcs (overlaps `tables` on 92..96, also calls `forms`)
/// - 120 routes (`route_000`..`route_119`), each with 2 exclusive helpers + 1 split root (360 funcs).
///
/// Total: 3 + 10 + 8 + 12 + 16 + 16 + 16 + 12 + 360 = 453 defined functions.
fn build_120_route_scale_wasm() -> Vec<u8> {
    const NUM_ROUTES: usize = 120;

    let mut m = Module::new();
    let mut types = TypeSection::new();
    types.ty().function([ValType::I32], [ValType::I32]);
    m.section(&types);

    // Function index layout:
    //   0..3:     boot core (main = 0)
    //   3..13:    util (10 funcs; 3 <-> 4 cycle, 5..13 chain -> 3)
    //   13..21:   forms (8 funcs; 13 calls util[5], 14..21 chain -> 13)
    //   21..33:   auth (12 funcs; 21 calls forms[20] + util[12], 22..33 chain)
    //   33..49:   charts (16 funcs; 33 calls util[12], 34..49 chain)
    //   49..65:   editor (16 funcs; 49 calls util[12], 50..65 chain)
    //   65..81:   tables (16 funcs; 65 calls util[12], 66..81 chain)
    //   81..93:   settings (12 funcs; 81 calls forms[20] + util[12], 82..93 chain)
    //   93..453:  120 routes * 3 funcs each (excl_a, excl_b, __nv_split_route_NNN)
    let total_funcs = 93 + NUM_ROUTES * 3;
    let mut funcs = FunctionSection::new();
    for _ in 0..total_funcs {
        funcs.function(0);
    }
    m.section(&funcs);

    let mut tables = TableSection::new();
    tables.table(TableType {
        element_type: RefType::FUNCREF,
        minimum: 1,
        maximum: Some(256),
        table64: false,
        shared: false,
    });
    m.section(&tables);

    let mut exports = ExportSection::new();
    exports.export("main", ExportKind::Func, 0);
    for r in 0..NUM_ROUTES {
        let root_idx = (93 + r * 3 + 2) as u32;
        exports.export(&format!("__nv_split_route_{r:03}"), ExportKind::Func, root_idx);
    }
    m.section(&exports);

    let mut code = CodeSection::new();

    // Boot core: 0 -> 1 -> 2
    for i in 0..3u32 {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        if i < 2 {
            f.instruction(&Instruction::Call(i + 1));
        }
        f.instruction(&Instruction::I32Const(1));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }

    // util[3..13]: 3 <-> 4 cycle (bounded countdown), 5..13 linear chain calling previous
    {
        // 3: even_step(n) -> if n <= 0 { 10 } else { odd_step(n - 1) + 1 }
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(0));
        f.instruction(&Instruction::I32LeS);
        f.instruction(&Instruction::If(wasm_encoder::BlockType::Result(ValType::I32)));
        f.instruction(&Instruction::I32Const(10));
        f.instruction(&Instruction::Else);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(1));
        f.instruction(&Instruction::I32Sub);
        f.instruction(&Instruction::Call(4));
        f.instruction(&Instruction::I32Const(1));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        pad_ops(&mut f, 10, 3);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    {
        // 4: odd_step(n) -> if n <= 0 { 10 } else { even_step(n - 1) + 1 }
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(0));
        f.instruction(&Instruction::I32LeS);
        f.instruction(&Instruction::If(wasm_encoder::BlockType::Result(ValType::I32)));
        f.instruction(&Instruction::I32Const(10));
        f.instruction(&Instruction::Else);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(1));
        f.instruction(&Instruction::I32Sub);
        f.instruction(&Instruction::Call(3));
        f.instruction(&Instruction::I32Const(1));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        pad_ops(&mut f, 10, 4);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    for idx in 5..13u32 {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::Call(if idx == 5 { 3 } else { idx - 1 }));
        f.instruction(&Instruction::I32Const(1));
        f.instruction(&Instruction::I32Add);
        pad_ops(&mut f, 12, idx as i32);
        f.instruction(&Instruction::End);
        code.function(&f);
    }

    // Helper for chained shared cluster functions.
    let mut emit_cluster = |start: u32, len: u32, base_callees: &[u32], pad: usize| {
        for off in 0..len {
            let mut f = Function::new([]);
            if off == 0 {
                f.instruction(&Instruction::LocalGet(0));
                f.instruction(&Instruction::Call(base_callees[0]));
                for &extra in &base_callees[1..] {
                    f.instruction(&Instruction::LocalGet(0));
                    f.instruction(&Instruction::Call(extra));
                    f.instruction(&Instruction::I32Add);
                }
                f.instruction(&Instruction::I32Const(1));
                f.instruction(&Instruction::I32Add);
            } else {
                f.instruction(&Instruction::LocalGet(0));
                f.instruction(&Instruction::Call(start + off - 1));
                f.instruction(&Instruction::I32Const(1));
                f.instruction(&Instruction::I32Add);
            }
            pad_ops(&mut f, pad, (start + off) as i32);
            f.instruction(&Instruction::End);
            code.function(&f);
        }
    };

    emit_cluster(13, 8, &[5], 14); // forms (entry = 20)
    emit_cluster(21, 12, &[20, 12], 16); // auth (entry = 32)
    emit_cluster(33, 16, &[12], 20); // charts (entry = 48)
    emit_cluster(49, 16, &[12], 20); // editor (entry = 64)
    emit_cluster(65, 16, &[12], 20); // tables (entry = 80)
    emit_cluster(81, 12, &[20, 12], 16); // settings (entry = 92)

    // 120 routes, each with 2 exclusive helpers + split root calling its cluster entries.
    for r in 0..NUM_ROUTES {
        let excl_a = (93 + r * 3) as u32;
        let excl_b = excl_a + 1;

        // excl_a(x) = x + r
        {
            let mut f = Function::new([]);
            f.instruction(&Instruction::LocalGet(0));
            f.instruction(&Instruction::I32Const(r as i32));
            f.instruction(&Instruction::I32Add);
            pad_ops(&mut f, 8, (r + 1) as i32);
            f.instruction(&Instruction::End);
            code.function(&f);
        }
        // excl_b(x) = excl_a(x) + 2
        {
            let mut f = Function::new([]);
            f.instruction(&Instruction::LocalGet(0));
            f.instruction(&Instruction::Call(excl_a));
            f.instruction(&Instruction::I32Const(2));
            f.instruction(&Instruction::I32Add);
            pad_ops(&mut f, 8, (r + 2) as i32);
            f.instruction(&Instruction::End);
            code.function(&f);
        }
        // __nv_split_route_NNN(x) = excl_b(x) + sum(cluster entries)
        {
            let mut f = Function::new([]);
            f.instruction(&Instruction::LocalGet(0));
            f.instruction(&Instruction::Call(excl_b));
            if r < 24 {
                f.instruction(&Instruction::LocalGet(0));
                f.instruction(&Instruction::Call(32)); // auth
                f.instruction(&Instruction::I32Add);
            }
            if (20..48).contains(&r) {
                f.instruction(&Instruction::LocalGet(0));
                f.instruction(&Instruction::Call(48)); // charts
                f.instruction(&Instruction::I32Add);
            }
            if (44..72).contains(&r) {
                f.instruction(&Instruction::LocalGet(0));
                f.instruction(&Instruction::Call(64)); // editor
                f.instruction(&Instruction::I32Add);
            }
            if (68..96).contains(&r) {
                f.instruction(&Instruction::LocalGet(0));
                f.instruction(&Instruction::Call(80)); // tables
                f.instruction(&Instruction::I32Add);
            }
            if r >= 92 {
                f.instruction(&Instruction::LocalGet(0));
                f.instruction(&Instruction::Call(92)); // settings
                f.instruction(&Instruction::I32Add);
            }
            f.instruction(&Instruction::End);
            code.function(&f);
        }
    }

    m.section(&code);
    let bytes = m.finish();
    Validator::new_with_features(WasmFeatures::default())
        .validate_all(&bytes)
        .expect("120-route synthetic input WASM must validate");
    bytes
}

#[test]
fn scale_120_routes_overlapping_clusters_deterministic_fast_and_valid() {
    let wasm = build_120_route_scale_wasm();

    // Baseline: naive core fallback (`max_shared_chunks = 0`) keeps all 90 shared funcs in core.
    let SplitResult::Split(naive_core) = split_wasm_module_with_options(
        &wasm,
        &SplitOptions {
            max_shared_chunks: 0,
            ..Default::default()
        },
    )
    .expect("naive split")
    else {
        panic!("expected Split");
    };

    // Run default multi-route shared extraction (`max_shared_chunks = 8`) and time it.
    let default_opts = SplitOptions::default();
    let t0 = Instant::now();
    let SplitResult::Split(out1) =
        split_wasm_module_with_options(&wasm, &default_opts).expect("split 120 routes")
    else {
        panic!("expected Split");
    };
    let elapsed_default = t0.elapsed();

    // Repeat run to verify strict byte-for-byte & content-hash determinism.
    let SplitResult::Split(out2) =
        split_wasm_module_with_options(&wasm, &default_opts).expect("repeat split 120 routes")
    else {
        panic!("expected Split");
    };
    assert_eq!(out1.primary, out2.primary, "primary bytes must be deterministic");
    assert_eq!(out1.shared_order, out2.shared_order, "shared_order must be deterministic");
    assert_eq!(out1.shared_chunks, out2.shared_chunks, "shared_chunks must be deterministic");
    assert_eq!(out1.chunks, out2.chunks, "route chunks must be deterministic");
    assert_eq!(
        serde_json::to_string(&out1.chunk_manifest()).expect("manifest 1"),
        serde_json::to_string(&out2.chunk_manifest()).expect("manifest 2"),
    );

    // 1. Boot core invariants: zero non-boot shared functions pulled into core!
    assert_eq!(out1.chunks.len(), 120);
    assert_eq!(out1.total_defined_funcs, 453);
    assert_eq!(
        out1.primary_defined_funcs, 123,
        "boot core must keep ONLY 3 boot funcs + 120 trampolines (zero shared funcs)"
    );
    assert_eq!(naive_core.primary_defined_funcs, 123 + 90);
    assert!(
        out1.primary.len() < naive_core.primary.len(),
        "boot core ({} B) must be strictly smaller than naive-core fallback ({} B)",
        out1.primary.len(),
        naive_core.primary.len()
    );
    assert!(
        out1.primary.len() * 5 < wasm.len(),
        "boot core ({} B) must be drastically smaller than monolithic ({} B)",
        out1.primary.len(),
        wasm.len()
    );

    // 2. Zero duplicated functions across primary, shared chunks, and route chunks!
    let total_exclusive: usize = out1.chunks.values().map(|c| c.exclusive_funcs).sum();
    let total_shared_funcs: usize = out1.shared_chunks.values().map(|s| s.shared_funcs).sum();
    let primary_non_trampoline = out1.primary_defined_funcs - out1.chunks.len();
    assert_eq!(total_exclusive, 360);
    assert_eq!(total_shared_funcs, 90);
    assert_eq!(
        primary_non_trampoline + total_exclusive + total_shared_funcs,
        out1.total_defined_funcs,
        "exact partition with zero duplicated or dropped functions"
    );

    // 3. Bounded shared chunk count (7 natural clusters <= default budget 8).
    assert_eq!(out1.shared_chunks.len(), 7, "expected util + forms + 5 domain clusters");
    assert!(out1.shared_chunks.len() <= default_opts.max_shared_chunks);

    // Non-overlapping routes only depend on their own cluster + upstream utilities (NOT sibling clusters!).
    assert_eq!(out1.chunks["route_000"].shared_deps.len(), 3); // util + forms + auth
    assert_eq!(out1.chunks["route_030"].shared_deps.len(), 2); // util + charts
    assert_eq!(out1.chunks["route_022"].shared_deps.len(), 4); // util + forms + auth + charts (overlap!)
    assert_eq!(out1.chunks["route_055"].shared_deps.len(), 2); // util + editor
    assert_eq!(out1.chunks["route_110"].shared_deps.len(), 3); // util + forms + settings

    // 4. Full WASM validation + import/export/table linkage + topological DAG check.
    verify_full_linkage_and_dag(&out1);

    // 5. Tight HTTP/2 budget (`max_shared_chunks = 4`) merges gracefully without cycles or core bloat!
    let t1 = Instant::now();
    let SplitResult::Split(budget4) = split_wasm_module_with_options(
        &wasm,
        &SplitOptions {
            max_shared_chunks: 4,
            ..Default::default()
        },
    )
    .expect("split 120 routes budget=4")
    else {
        panic!("expected Split");
    };
    let elapsed_budget4 = t1.elapsed();
    verify_full_linkage_and_dag(&budget4);
    assert_eq!(budget4.shared_chunks.len(), 4);
    assert_eq!(budget4.primary_defined_funcs, 123);

    // 6. Fast runtime check (typically ~10-40ms; generous 5s bound guards against O(R^2*F) blowup).
    assert!(
        elapsed_default.as_secs() < 5 && elapsed_budget4.as_secs() < 5,
        "120-route split took too long: default={elapsed_default:?}, budget4={elapsed_budget4:?}"
    );

    // 7. Live Node.js execution verifying exact results across pure + overlapping routes!
    let tmp = tempfile::tempdir().expect("tempdir");
    let p_path = tmp.path().join("primary.wasm");
    fs::write(&p_path, &out1.primary).expect("write primary");
    let mut shared_paths = BTreeMap::new();
    for sid in &out1.shared_order {
        let p = tmp.path().join(format!("{sid}.wasm"));
        fs::write(&p, &out1.shared_chunks[sid].wasm).expect("write shared");
        shared_paths.insert(sid.clone(), p.to_string_lossy().into_owned());
    }
    let sample_routes = ["route_000", "route_022", "route_030", "route_055", "route_080", "route_110"];
    let mut route_specs = Vec::new();
    for rid in sample_routes {
        let rc = &out1.chunks[rid];
        let p = tmp.path().join(format!("chunk_{rid}.wasm"));
        fs::write(&p, &rc.wasm).expect("write route");
        let dep_mods: Vec<(String, String)> = rc
            .shared_deps
            .iter()
            .map(|sid| (sid.clone(), shared_import_module_name(sid)))
            .collect();
        route_specs.push((rid.to_owned(), p.to_string_lossy().into_owned(), dep_mods));
    }

    let shared_paths_json = serde_json::to_string(&shared_paths).expect("serialize shared_paths");
    let route_specs_json = serde_json::to_string(&route_specs).expect("serialize route_specs");
    let val = run_node_json(&format!(
        r#"
import fs from "node:fs";
const {{ instance: mono }} = await WebAssembly.instantiate(new Uint8Array({mono:?}), {{}});
const {{ instance: p }} = await WebAssembly.instantiate(fs.readFileSync({p:?}), {{}});
const sharedInst = new Map();
const sharedDeps = {shared_deps_json};
const sharedPaths = {shared_paths_json};
const loadShared = async (sid) => {{
  if (sharedInst.has(sid)) return sharedInst.get(sid);
  const imports = {{ __nv_split_env: p.exports }};
  for (const [depId, modName] of sharedDeps[sid]) {{
    imports[modName] = await loadShared(depId);
  }}
  const {{ instance }} = await WebAssembly.instantiate(fs.readFileSync(sharedPaths[sid]), imports);
  sharedInst.set(sid, instance.exports);
  return instance.exports;
}};
const mismatches = [];
for (const [rid, rpath, depMods] of {route_specs_json}) {{
  const imports = {{ __nv_split_env: p.exports }};
  for (const [sid, modName] of depMods) {{
    imports[modName] = await loadShared(sid);
  }}
  await WebAssembly.instantiate(fs.readFileSync(rpath), imports);
  const got = p.exports["__nv_split_" + rid](4);
  const exp = mono.exports["__nv_split_" + rid](4);
  if (got !== exp) mismatches.push({{ rid, got, exp }});
}}
console.log(JSON.stringify({{
  mainMatch: p.exports.main(4) === mono.exports.main(4),
  loadedSharedCount: sharedInst.size,
  mismatches,
}}));
"#,
        mono = wasm,
        p = p_path.to_string_lossy(),
        shared_deps_json = serde_json::to_string(
            &out1
                .shared_chunks
                .iter()
                .map(|(sid, sc)| {
                    let deps: Vec<(String, String)> = sc
                        .shared_deps
                        .iter()
                        .map(|d| (d.clone(), shared_import_module_name(d)))
                        .collect();
                    (sid.clone(), deps)
                })
                .collect::<BTreeMap<_, _>>()
        )
        .expect("serialize shared deps"),
    ));
    assert_eq!(val["mainMatch"], true);
    assert_eq!(val["loadedSharedCount"], 7);
    assert_eq!(val["mismatches"], serde_json::json!([]));

    eprintln!(
        "120-route scale metrics: monolithic={}B naive_core={}B boot_core={}B shared_chunks={} (budget4={}) elapsed={:?} (budget4={:?})",
        wasm.len(),
        naive_core.primary.len(),
        out1.primary.len(),
        out1.shared_chunks.len(),
        budget4.shared_chunks.len(),
        elapsed_default,
        elapsed_budget4,
    );
}

#[test]
fn can_partition_data_false_preserves_unowned_data_object_to_shared_slot_dag_edges() {
    // Module with `linking` + `reloc.DATA` but NO `reloc.CODE` -> `can_partition_data == false`,
    // so DataObjects remain in Primary's DataSection while `elem[0]` table slots ARE partitioned!
    // Graph:
    // - `elem[0]` offset 1:
    //   - slot 1 -> func 0 (`primary_cb`: x + 10) called by `main`
    //   - slot 2 -> func 1 (`shared_cb_abc`: x * 5) reached by `c` directly AND by `shared_fn_ab`
    //     through a 2-hop unowned `.rodata` vtable chain: `vtable_outer` (addr 64) -> `vtable_inner` (addr 80) -> slot 2!
    // - func 2 (`shared_fn_ab`): loads ptr = mem[64] (= 80), loads slot = mem[ptr] (= 2), calls call_indirect(slot, x) + 1
    // - func 3 (`main`, exported): call_indirect(1, x)
    // - func 4 (`__nv_split_a`): shared_fn_ab(x) + 100
    // - func 5 (`__nv_split_b`): shared_fn_ab(x) + 200
    // - func 6 (`__nv_split_c`): call_indirect(2, x) + 300
    let mut m = Module::new();
    let mut types = TypeSection::new();
    types.ty().function([ValType::I32], [ValType::I32]);
    m.section(&types);

    let mut funcs = FunctionSection::new();
    for _ in 0..7 {
        funcs.function(0);
    }
    m.section(&funcs);

    let mut tables = TableSection::new();
    tables.table(TableType {
        element_type: RefType::FUNCREF,
        minimum: 3,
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
    exports.export("main", ExportKind::Func, 3);
    exports.export("__nv_split_a", ExportKind::Func, 4);
    exports.export("__nv_split_b", ExportKind::Func, 5);
    exports.export("__nv_split_c", ExportKind::Func, 6);
    m.section(&exports);

    let mut elems = ElementSection::new();
    elems.active(
        Some(0),
        &ConstExpr::i32_const(1),
        Elements::Functions(Cow::Borrowed(&[0, 1])),
    );
    m.section(&elems);

    let ma = MemArg {
        offset: 0,
        align: 2,
        memory_index: 0,
    };
    let mut code = CodeSection::new();
    // 0: primary_cb(x) = x + 10
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(10));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 1: shared_cb_abc(x) = x * 5
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(5));
        f.instruction(&Instruction::I32Mul);
        pad_ops(&mut f, 12, 3);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 2: shared_fn_ab(x) = call_indirect(mem[mem[64]], x) + 1
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(64));
        f.instruction(&Instruction::I32Load(ma));
        f.instruction(&Instruction::I32Load(ma));
        f.instruction(&Instruction::CallIndirect {
            type_index: 0,
            table_index: 0,
        });
        f.instruction(&Instruction::I32Const(1));
        f.instruction(&Instruction::I32Add);
        pad_ops(&mut f, 12, 5);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 3: main(x) = call_indirect(1, x)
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
    // 4: __nv_split_a(x) = shared_fn_ab(x) + 100
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::Call(2));
        f.instruction(&Instruction::I32Const(100));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 5: __nv_split_b(x) = shared_fn_ab(x) + 200
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::Call(2));
        f.instruction(&Instruction::I32Const(200));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 6: __nv_split_c(x) = call_indirect(2, x) + 300
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(2));
        f.instruction(&Instruction::CallIndirect {
            type_index: 0,
            table_index: 0,
        });
        f.instruction(&Instruction::I32Const(300));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    m.section(&code);

    // Data segment at addr 64, length 20:
    //   [64..68) vtable_outer = 80u32 (pointer to vtable_inner)
    //   [80..84) vtable_inner = 2u32 (elem[0] slot 2)
    let mut seg = [0u8; 20];
    seg[0..4].copy_from_slice(&80u32.to_le_bytes());
    seg[16..20].copy_from_slice(&2u32.to_le_bytes());
    let mut datas = DataSection::new();
    datas.active(0, &ConstExpr::i32_const(64), seg.iter().copied());
    m.section(&datas);

    // `linking` v2 with 2 SYMTAB_DATA objects: sym 0 = vtable_outer [64..68), sym 1 = vtable_inner [80..84)
    let mut symtab = Vec::new();
    push_uleb(&mut symtab, 2);
    for (name, off, sz) in [
        (b"vtable_outer".as_slice(), 0u64, 4u64),
        (b"vtable_inner".as_slice(), 16u64, 4u64),
    ] {
        symtab.push(1);
        push_uleb(&mut symtab, 0);
        push_uleb(&mut symtab, name.len() as u64);
        symtab.extend_from_slice(name);
        push_uleb(&mut symtab, 0);
        push_uleb(&mut symtab, off);
        push_uleb(&mut symtab, sz);
    }
    let mut linking = Vec::new();
    push_uleb(&mut linking, 2);
    linking.push(8);
    push_uleb(&mut linking, symtab.len() as u64);
    linking.extend_from_slice(&symtab);
    m.section(&CustomSection {
        name: Cow::Borrowed("linking"),
        data: Cow::Borrowed(&linking),
    });

    // Locate DataSection payload offset for `reloc.DATA` (intentionally omitting `reloc.CODE` so
    // `can_partition_data == false`!).
    let pre = m.clone().finish();
    let mut data_off = 0usize;
    for payload in Parser::new(0).parse_all(&pre) {
        if let Payload::DataSection(reader) = payload.expect("parse") {
            let sec_start = reader.range().start;
            let base_ptr = pre.as_ptr() as usize;
            for d in reader {
                let d = d.expect("data");
                data_off = (d.data.as_ptr() as usize - base_ptr) - sec_start;
            }
        }
    }
    let mut reloc_data = Vec::new();
    push_uleb(&mut reloc_data, 11);
    push_uleb(&mut reloc_data, 2);
    // Entry 0: vtable_outer[0] -> R_WASM_MEMORY_ADDR_I32 (5) to sym 1 (vtable_inner), addend 0
    reloc_data.push(5);
    push_uleb(&mut reloc_data, data_off as u64);
    push_uleb(&mut reloc_data, 1);
    reloc_data.push(0);
    // Entry 1: vtable_inner[0] -> R_WASM_TABLE_INDEX_I32 (2) at data_off + 16
    reloc_data.push(2);
    push_uleb(&mut reloc_data, (data_off + 16) as u64);
    push_uleb(&mut reloc_data, 0);
    m.section(&CustomSection {
        name: Cow::Borrowed("reloc.DATA"),
        data: Cow::Borrowed(&reloc_data),
    });

    let wasm = m.finish();
    let SplitResult::Split(out) = split_wasm_module(&wasm).expect("split unowned vtable dag")
    else {
        panic!("expected Split");
    };
    verify_full_linkage_and_dag(&out);

    assert_eq!(out.shared_chunks.len(), 2, "expected S_abc (slot 2 + cb) and S_ab (shared_fn_ab)");
    let s_abc_id = &out.shared_order[0];
    let s_ab_id = &out.shared_order[1];
    assert_eq!(out.shared_chunks[s_abc_id].shared_table_slots, 1);
    assert_eq!(out.shared_chunks[s_abc_id].shared_funcs, 1);
    assert_eq!(out.shared_chunks[s_abc_id].shared_data_bytes, 0);
    assert_eq!(
        out.shared_chunks[s_ab_id].shared_deps,
        vec![s_abc_id.clone()],
        "unowned 2-hop DataObject -> slot DAG edge must link S_ab -> S_abc"
    );
    assert_eq!(out.chunks["c"].shared_deps, vec![s_abc_id.clone()]);
    assert_eq!(
        out.chunks["a"].shared_deps,
        vec![s_abc_id.clone(), s_ab_id.clone()]
    );

    // Live Node.js check: slot 2 starts null, populates when S_abc loads, and routes execute accurately.
    let tmp = tempfile::tempdir().expect("tempdir");
    let p_path = tmp.path().join("p.wasm");
    let s_abc_path = tmp.path().join("s_abc.wasm");
    let s_ab_path = tmp.path().join("s_ab.wasm");
    let a_path = tmp.path().join("a.wasm");
    let c_path = tmp.path().join("c.wasm");
    fs::write(&p_path, &out.primary).expect("write p");
    fs::write(&s_abc_path, &out.shared_chunks[s_abc_id].wasm).expect("write s_abc");
    fs::write(&s_ab_path, &out.shared_chunks[s_ab_id].wasm).expect("write s_ab");
    fs::write(&a_path, &out.chunks["a"].wasm).expect("write a");
    fs::write(&c_path, &out.chunks["c"].wasm).expect("write c");

    let s_ab_mod = shared_import_module_name(s_ab_id);
    let val = run_node_json(&format!(
        r#"
import fs from "node:fs";
const {{ instance: p }} = await WebAssembly.instantiate(fs.readFileSync({p:?}), {{}});
const tbl = p.exports.__indirect_function_table;
const slot2Before = tbl.get(2) === null;
await WebAssembly.instantiate(fs.readFileSync({s_abc:?}), {{ __nv_split_env: p.exports }});
const slot2After = tbl.get(2) !== null;
const {{ instance: sab }} = await WebAssembly.instantiate(fs.readFileSync({s_ab:?}), {{ __nv_split_env: p.exports }});
await WebAssembly.instantiate(fs.readFileSync({a:?}), {{ __nv_split_env: p.exports, [{s_ab_mod:?}]: sab.exports }});
await WebAssembly.instantiate(fs.readFileSync({c:?}), {{ __nv_split_env: p.exports }});
console.log(JSON.stringify({{
  slot2Before,
  slot2After,
  mainRes: p.exports.main(4),
  aRes: p.exports.__nv_split_a(4),
  cRes: p.exports.__nv_split_c(4),
}}));
"#,
        p = p_path.to_string_lossy(),
        s_abc = s_abc_path.to_string_lossy(),
        s_ab = s_ab_path.to_string_lossy(),
        a = a_path.to_string_lossy(),
        c = c_path.to_string_lossy(),
    ));
    assert_eq!(val["slot2Before"], true);
    assert_eq!(val["slot2After"], true);
    assert_eq!(val["mainRes"], 14);
    assert_eq!(val["aRes"], 121); // 4*5 + 1 + 100
    assert_eq!(val["cRes"], 320); // 4*5 + 300
}

#[cfg(unix)]
#[test]
fn source_map_manifest_keys_never_collide_for_route_named_shared() {
    use std::os::unix::fs::PermissionsExt as _;

    // Module with a route literally named `"shared"` (`__nv_split_shared`) and `"other"`
    // (`__nv_split_other`) sharing a common helper -> emits BOTH `"__shared"` (stem `"shared"`)
    // AND route `"shared"` (stem `"chunk_shared"`).
    let mut m = Module::new();
    let mut types = TypeSection::new();
    types.ty().function([ValType::I32], [ValType::I32]);
    m.section(&types);
    let mut funcs = FunctionSection::new();
    for _ in 0..4 {
        funcs.function(0);
    }
    m.section(&funcs);
    let mut exports = ExportSection::new();
    exports.export("main", ExportKind::Func, 0);
    exports.export("__nv_split_shared", ExportKind::Func, 2);
    exports.export("__nv_split_other", ExportKind::Func, 3);
    m.section(&exports);
    let mut code = CodeSection::new();
    for idx in 0..4u32 {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        if idx >= 2 {
            f.instruction(&Instruction::Call(1));
        }
        f.instruction(&Instruction::I32Const(idx as i32 + 1));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    m.section(&code);
    let wasm = m.finish();

    let tmp = tempfile::tempdir().expect("tempdir");
    let src_dir = tmp.path().join("src");
    let out_dir = tmp.path().join("dist");
    fs::create_dir_all(&src_dir).expect("mkdir");

    // Portable stub `wasm-opt` that copies input to `-o` and writes a distinct JSON source map.
    let fake_opt = tmp.path().join("fake-wasm-opt.sh");
    fs::write(
        &fake_opt,
        r#"#!/bin/sh
set -eu
out=""
map=""
src=""
while [ "$#" -gt 0 ]; do
  case "$1" in
    -o) out="$2"; shift 2 ;;
    --output-source-map) map="$2"; shift 2 ;;
    --output-source-map-url) shift 2 ;;
    -*) shift 1 ;;
    *) src="$1"; shift 1 ;;
  esac
done
cp "$src" "$out"
if [ -n "$map" ]; then
  printf '{"version":3,"file":"%s","sources":["%s"],"mappings":""}\n' "$(basename "$out")" "$(basename "$src")" > "$map"
fi
"#,
    )
    .expect("write fake wasm-opt");
    let mut perms = fs::metadata(&fake_opt).expect("stat").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&fake_opt, perms).expect("chmod");

    let wasm_path = src_dir.join("app_bg.wasm");
    fs::write(&wasm_path, &wasm).expect("write wasm");
    let entry_js = src_dir.join("app.js");
    fs::write(
        &entry_js,
        r#"export default async function init(){return fetch(new URL("app_bg.wasm", import.meta.url));}"#,
    )
    .expect("write entry");

    let mut opts = PackOptions::release(out_dir.clone());
    opts.precompress = false;
    opts.wasm_opt = WasmOptOptions {
        sort_funcs: false,
        run_wasm_opt: true,
        strict_tools: true,
        wasm_opt_bin: Some(fake_opt.to_string_lossy().into_owned()),
        extra_passes: Vec::new(),
        debug_info: WasmDebugInfo::SourceMap {
            source_map_url: None,
        },
    };
    let packed = pack_web_bundle(&BundleInput::single_wasm_bindgen(entry_js, wasm_path), &opts)
        .expect("pack with source maps");

    for expected_key in [
        "app.wasm.map",
        "shared.wasm.map",
        "chunk_shared.wasm.map",
        "chunk_other.wasm.map",
    ] {
        assert!(
            packed.manifest.assets.contains_key(expected_key),
            "missing distinct source map key {expected_key}; keys={:?}",
            packed.manifest.assets.keys().collect::<Vec<_>>()
        );
        let rec = &packed.manifest.assets[expected_key];
        assert!(out_dir.join(&rec.path).is_file(), "map file missing: {}", rec.path);
    }
    assert_ne!(
        packed.manifest.assets["shared.wasm.map"].path,
        packed.manifest.assets["chunk_shared.wasm.map"].path,
        "shared chunk and route named 'shared' must have distinct source-map assets"
    );
}

#[test]
fn over_128_initial_subsets_triggers_fast_pre_reduction_and_preserves_dag() {
    // 18 routes => C(18, 2) = 153 distinct 2-route shared helpers + 1 global 18-route helper
    // = 154 distinct initial shared subsets (> EXACT_MERGE_LIMIT = 128).
    const N_ROUTES: usize = 18;
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    for i in 0..N_ROUTES {
        for j in (i + 1)..N_ROUTES {
            pairs.push((i, j));
        }
    }
    assert_eq!(pairs.len(), 153);

    let mut m = Module::new();
    let mut types = TypeSection::new();
    types.ty().function([ValType::I32], [ValType::I32]);
    m.section(&types);

    // 0: main, 1: global_util, 2..155: 153 pair helpers, 155..173: 18 route roots.
    let pair_base = 2u32;
    let route_base = pair_base + pairs.len() as u32;
    let total_funcs = route_base + N_ROUTES as u32;
    let mut funcs = FunctionSection::new();
    for _ in 0..total_funcs {
        funcs.function(0);
    }
    m.section(&funcs);

    let mut exports = ExportSection::new();
    exports.export("main", ExportKind::Func, 0);
    for r in 0..N_ROUTES {
        exports.export(
            &format!("__nv_split_r{r:02}"),
            ExportKind::Func,
            route_base + r as u32,
        );
    }
    m.section(&exports);

    let mut code = CodeSection::new();
    // 0: main
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 1: global_util
    {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Const(7));
        f.instruction(&Instruction::I32Add);
        pad_ops(&mut f, 8, 1);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 2..155: each pair helper calls global_util
    for idx in 0..pairs.len() {
        let mut f = Function::new([]);
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::Call(1));
        f.instruction(&Instruction::I32Const(idx as i32 + 1));
        f.instruction(&Instruction::I32Add);
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    // 155..173: each route calls every pair helper containing it
    for r in 0..N_ROUTES {
        let mut f = Function::new([]);
        f.instruction(&Instruction::I32Const(0));
        for (pi, &(a, b)) in pairs.iter().enumerate() {
            if a == r || b == r {
                f.instruction(&Instruction::LocalGet(0));
                f.instruction(&Instruction::Call(pair_base + pi as u32));
                f.instruction(&Instruction::I32Add);
            }
        }
        f.instruction(&Instruction::End);
        code.function(&f);
    }
    m.section(&code);
    let wasm = m.finish();

    let opts = SplitOptions {
        max_shared_chunks: 8,
        ..Default::default()
    };
    let SplitResult::Split(out1) =
        split_wasm_module_with_options(&wasm, &opts).expect("split >128 subsets")
    else {
        panic!("expected Split");
    };
    let SplitResult::Split(out2) =
        split_wasm_module_with_options(&wasm, &opts).expect("repeat split >128 subsets")
    else {
        panic!("expected Split");
    };
    assert_eq!(out1, out2, ">128-subset pre-reduction must be deterministic");
    assert_eq!(out1.shared_chunks.len(), 8);
    assert_eq!(out1.primary_defined_funcs, 1 + N_ROUTES); // zero shared funcs in boot core!
    verify_full_linkage_and_dag(&out1);
}

#[test]
fn max_shared_chunks_one_and_min_shared_routes_one_clamping() {
    let diamond = build_diamond_wasm();

    // `max_shared_chunks = 1` emits one `"__shared"` chunk populated in `out.shared`.
    let SplitResult::Split(single) = split_wasm_module_with_options(
        &diamond,
        &SplitOptions {
            max_shared_chunks: 1,
            ..Default::default()
        },
    )
    .expect("max_shared_chunks = 1")
    else {
        panic!("expected Split");
    };
    verify_full_linkage_and_dag(&single);
    assert_eq!(single.shared_chunks.len(), 1);
    let sh = single.shared.as_ref().expect("single shared chunk populates out.shared");
    assert_eq!(sh.chunk_id, "__shared");
    assert_eq!(sh.shared_funcs, 3);
    assert_eq!(single.primary_defined_funcs, 4);

    // `min_shared_routes = 1` clamps to `2`, producing identical output to default.
    let SplitResult::Split(default_out) =
        split_wasm_module_with_options(&diamond, &SplitOptions::default()).expect("default")
    else {
        panic!("expected Split");
    };
    let SplitResult::Split(clamped) = split_wasm_module_with_options(
        &diamond,
        &SplitOptions {
            min_shared_routes: 1,
            ..Default::default()
        },
    )
    .expect("min_shared_routes = 1")
    else {
        panic!("expected Split");
    };
    assert_eq!(clamped, default_out);
}

#[test]
fn runtime_js_hardening_concurrent_error_recovery_cycles_missing_deps_cancel_and_custom_deps() {
    // Minimal valid WASM modules:
    // - `vendor`: exports `f` () -> i32 { 42 }
    // - `consumer`: imports `__nv_split_shared_vendor.f` and exports `g` () -> i32 { call 0 }
    // - `empty`: minimal 8-byte valid WASM module
    let vendor_wasm = {
        let mut m = Module::new();
        let mut t = TypeSection::new();
        t.ty().function([], [ValType::I32]);
        m.section(&t);
        let mut fs = FunctionSection::new();
        fs.function(0);
        m.section(&fs);
        let mut ex = ExportSection::new();
        ex.export("f", ExportKind::Func, 0);
        m.section(&ex);
        let mut cs = CodeSection::new();
        let mut f = Function::new([]);
        f.instruction(&Instruction::I32Const(42));
        f.instruction(&Instruction::End);
        cs.function(&f);
        m.section(&cs);
        m.finish()
    };
    let consumer_wasm = {
        let mut m = Module::new();
        let mut t = TypeSection::new();
        t.ty().function([], [ValType::I32]);
        m.section(&t);
        let mut im = ImportSection::new();
        im.import("__nv_split_shared_vendor", "f", wasm_encoder::EntityType::Function(0));
        m.section(&im);
        let mut fs = FunctionSection::new();
        fs.function(0);
        m.section(&fs);
        let mut ex = ExportSection::new();
        ex.export("g", ExportKind::Func, 1);
        m.section(&ex);
        let mut cs = CodeSection::new();
        let mut f = Function::new([]);
        f.instruction(&Instruction::Call(0));
        f.instruction(&Instruction::End);
        cs.function(&f);
        m.section(&cs);
        m.finish()
    };
    let empty_wasm: Vec<u8> = vec![0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];

    let mut chunks = BTreeMap::new();
    for id in [
        "__shared_x",
        "route_a",
        "route_b",
        "broken",
        "cycle_a",
        "cycle_b",
        "leaf",
        "mid",
        "top",
        "vendor",
        "consumer",
    ] {
        chunks.insert(id.to_owned(), format!("./{id}.wasm"));
    }
    let mut deps = BTreeMap::new();
    deps.insert("route_a".to_owned(), vec!["__shared_x".to_owned()]);
    deps.insert("route_b".to_owned(), vec!["__shared_x".to_owned()]);
    deps.insert("broken".to_owned(), vec!["ghost".to_owned()]);
    deps.insert("cycle_a".to_owned(), vec!["cycle_b".to_owned()]);
    deps.insert("cycle_b".to_owned(), vec!["cycle_a".to_owned()]);
    deps.insert("mid".to_owned(), vec!["leaf".to_owned()]);
    deps.insert("top".to_owned(), vec!["mid".to_owned()]);
    deps.insert("consumer".to_owned(), vec!["vendor".to_owned()]);

    let loader_js = render_chunk_loader_js_with_deps(&chunks, &BTreeMap::new(), &deps);
    let tmp = tempfile::tempdir().expect("tempdir");
    fs::write(tmp.path().join("package.json"), r#"{"type":"module"}"#).expect("pkg");
    let entry = tmp.path().join("entry.mjs");
    fs::write(
        &entry,
        format!("{loader_js}\nexport default __nv_wrap_split_init(async () => ({{ __indirect_function_table: {{}} }}));\n"),
    )
    .expect("write entry");
    let entry_url = format!(
        "file://{}",
        entry.canonicalize().expect("canon").display()
    );

    let val = run_node_json(&format!(
        r#"
let unhandled = 0;
process.on("unhandledRejection", () => {{ unhandled += 1; }});

const vendorBytes = new Uint8Array({vendor_wasm:?});
const consumerBytes = new Uint8Array({consumer_wasm:?});
const emptyBytes = new Uint8Array({empty_wasm:?});

let failSharedX = true;
const fetchCounts = {{}};
const cancelled = [];
let streamingUsed = 0;

WebAssembly.instantiateStreaming = async (res, imports) => {{
  streamingUsed += 1;
  return WebAssembly.instantiate(await res.arrayBuffer(), imports);
}};

globalThis.fetch = async (url) => {{
  const name = String(url).split("/").pop().replace(".wasm", "");
  fetchCounts[name] = (fetchCounts[name] || 0) + 1;
  if (name === "__shared_x" && failSharedX) {{
    await new Promise((r) => setTimeout(r, 10));
    return {{
      ok: false,
      status: 503,
      headers: new Headers(),
      body: {{ cancel: () => {{ cancelled.push("__shared_x_503"); }} }},
    }};
  }}
  const bytes =
    name === "vendor" ? vendorBytes :
    name === "consumer" ? consumerBytes :
    emptyBytes;
  return {{
    ok: true,
    status: 200,
    headers: new Headers({{ "content-type": "Application/WASM; charset=binary" }}),
    body: {{ cancel: () => {{ cancelled.push(name); }} }},
    arrayBuffer: async () => bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength),
  }};
}};

const mod = await import({entry_url:?});
await mod.default();
const host = globalThis.__nvHost;

// 1. Concurrent failure recovery + body cancellation on route_a/route_b when __shared_x returns 503.
const [r1, r2] = await Promise.allSettled([host.loadChunk("route_a"), host.loadChunk("route_b")]);
const firstBothRejected = r1.status === "rejected" && r2.status === "rejected";
const routeACancelledOnDepFail = cancelled.includes("route_a") && cancelled.includes("route_b");
const unloadedAfterFail = !host.isChunkLoaded("route_a") && !host.isChunkLoaded("route_b") && !host.isChunkLoaded("__shared_x");

// Retry after __shared_x recovers: must succeed with exactly 1 additional __shared_x fetch!
failSharedX = false;
const sharedBeforeRetry = fetchCounts.__shared_x || 0;
await Promise.all([host.loadChunk("route_a"), host.loadChunk("route_b")]);
const loadedAfterRetry = host.isChunkLoaded("route_a") && host.isChunkLoaded("route_b") && host.isChunkLoaded("__shared_x");
const sharedRetryFetches = (fetchCounts.__shared_x || 0) - sharedBeforeRetry;

// 2. Explicit missing dependency rejection.
let missingErr = "";
try {{ await host.loadChunk("broken"); }} catch (e) {{ missingErr = e.message; }}

// 3. Cycle rejection (no stack overflow, no hang) + cycle-safe prefetchChunk.
let cycleErr = "";
try {{ await host.loadChunk("cycle_a"); }} catch (e) {{ cycleErr = e.message; }}
host.prefetchChunk("cycle_a");

// 4. Transitive prefetchChunk (`top -> mid -> leaf`).
host.prefetchChunk("top");
const transitivePrefetched = (fetchCounts.leaf || 0) === 1 && (fetchCounts.mid || 0) === 1 && (fetchCounts.top || 0) === 1;

// 5. Custom non-`__shared_` dep ID ("vendor") caches exports and links `__nv_split_shared_vendor`.
await host.loadChunk("consumer");
const bundle = [...host._bundles.values()][0];
const vendorExported = bundle._sharedExportsMap.get("vendor")?.f?.();

await new Promise((r) => setTimeout(r, 20));

console.log(JSON.stringify({{
  firstBothRejected,
  routeACancelledOnDepFail,
  unloadedAfterFail,
  loadedAfterRetry,
  sharedRetryFetches,
  missingErr,
  cycleErr,
  transitivePrefetched,
  vendorExported,
  streamingUsed,
  unhandled,
}}));
"#
    ));

    assert_eq!(val["firstBothRejected"], true);
    assert_eq!(val["routeACancelledOnDepFail"], true);
    assert_eq!(val["unloadedAfterFail"], true);
    assert_eq!(val["loadedAfterRetry"], true);
    assert_eq!(val["sharedRetryFetches"], 1);
    assert!(
        val["missingErr"]
            .as_str()
            .unwrap_or("")
            .contains("missing WASM split dependency ghost")
    );
    assert!(
        val["cycleErr"]
            .as_str()
            .unwrap_or("")
            .contains("circular WASM split dependency")
    );
    assert_eq!(val["transitivePrefetched"], true);
    assert_eq!(val["vendorExported"], 42);
    assert!(val["streamingUsed"].as_u64().unwrap_or(0) >= 4);
    assert_eq!(val["unhandled"], 0);
}
