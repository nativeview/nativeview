use std::fs;
use std::path::Path;
use std::process::Command;

use super::*;
use crate::html::emit_js_fallback_boot_module;

#[test]
fn assemble_and_minify_real_runtime_shim() {
    let paths = resolve_toolchain_paths(Path::new(env!("CARGO_MANIFEST_DIR")))
        .expect("resolve workspace paths");
    let env_sh = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../rustc-codegen-js/scripts/env.sh");
    let env_src = fs::read_to_string(&env_sh).expect("read rustc-codegen-js env.sh");
    let env_parts = env_src
        .lines()
        .find_map(|line| line.strip_prefix("shim_parts=("))
        .and_then(|rest| rest.strip_suffix(')'))
        .expect("env.sh shim_parts")
        .split_whitespace()
        .collect::<Vec<_>>();
    assert_eq!(
        env_parts, RUNTIME_SHIM_PARTS,
        "web-pack RUNTIME_SHIM_PARTS must match rustc-codegen-js env.sh"
    );
    let raw = assemble_shim_js(&paths.runtime_dir, false).expect("assemble raw shim");
    let min = assemble_shim_js(&paths.runtime_dir, true).expect("minify shim");
    assert!(raw.contains("initWbg"));
    assert!(min.contains("initWbg"));
    // `pointer.js` no longer defines the address helpers; the packed shim must include `addrs.js`.
    assert!(raw.contains("rt.expose ="), "packed shim must define expose");
    assert!(raw.contains("rt.from_addr ="), "packed shim must define from_addr");
    assert!(raw.contains("rt.addr ="), "packed shim must define addr");
    assert!(
        min.len() < raw.len(),
        "minified shim ({}) should be smaller than raw ({})",
        min.len(),
        raw.len()
    );
    let esm_raw = assemble_esm_shim_js(&paths.runtime_dir, false).expect("raw esm shim");
    let esm_min = assemble_esm_shim_js(&paths.runtime_dir, true).expect("minified esm shim");
    assert!(esm_raw.ends_with("export const __rt = globalThis.__rt;\n"));
    assert!(esm_min.contains("export"), "ESM shim must preserve export: {esm_min}");
    assert!(esm_min.len() < esm_raw.len());
}

#[test]
fn minify_classic_vs_esm_respects_mangle_and_module_syntax() {
    let classic = minify_classic_script("function helper(longArg) { return longArg + 1; }")
        .expect("classic minify");
    assert!(classic.contains("function helper("), "{classic}");
    assert!(minify_classic_script("export const x = 1;").is_err());

    let esm = minify_esm_module("export function keepName(longArg) { return longArg + 1; }")
        .expect("esm minify");
    assert!(esm.contains("export function keepName(longArg)"), "{esm}");
}

#[test]
fn pack_js_fallback_from_compiled_hashes_sri_and_sidecars() {
    let dir = tempfile::tempdir().expect("tempdir");
    let paths = resolve_toolchain_paths(Path::new(env!("CARGO_MANIFEST_DIR")))
        .expect("resolve paths");
    let compiled = b"function demo_entry(){return 42;}globalThis.__wbg_programs=[];";
    let fb = pack_js_fallback_from_compiled(
        compiled,
        &paths.runtime_dir,
        "my_app",
        dir.path(),
        "assets",
        true,
        true,
        true,
        None,
    )
    .expect("pack js fallback");

    assert!(fb.shim.path.starts_with("assets/shim."));
    assert!(fb.shim.path.ends_with(".js"));
    assert!(fb.app.path.starts_with("assets/my_app.fallback."));
    assert!(fb.app.path.ends_with(".js"));
    assert!(fb.shim.integrity.as_deref().unwrap_or("").starts_with("sha384-"));
    assert!(fb.app.integrity.as_deref().unwrap_or("").starts_with("sha384-"));
    assert!(fb.shim.br_bytes.is_some());
    assert!(fb.app.gz_bytes.is_some());
    assert!(dir.path().join(&fb.shim.path).is_file());
    assert!(dir.path().join(format!("{}.br", fb.shim.path)).is_file());
    assert!(dir.path().join(format!("{}.gz", fb.app.path)).is_file());
}

#[test]
fn minify_app_script_wraps_wbg_in_iife_without_duplicating_hoisted_consts() {
    let blob = "X".repeat(2048);
    let src = format!(
        "const $blob=\"{blob}\";function entry(){{return $blob;}}\
         globalThis.__wbg_programs=[{{exports:[{{fn:entry}}]}}];"
    );
    let out = minify_app_script(&src).expect("minify wbg app script");
    assert_eq!(out.matches(&blob).count(), 1, "hoisted const must not be duplicated");
    assert!(out.contains("globalThis.__wbg_programs"), "{out}");
}

#[test]
fn pack_js_fallback_from_split_dir_executes_lazy_esm_chunks_in_node() {
    let dir = tempfile::tempdir().expect("tempdir");
    let src_dir = dir.path().join("compiled");
    let out_dir = dir.path().join("dist");
    fs::create_dir_all(&src_dir).expect("mkdir src");
    fs::create_dir_all(&out_dir).expect("mkdir out");

    let primary_js = r#"import { __rt } from "./shim.js";
function $h(v){return (v.a + v.b) | 0;}
function __nv_split_lazy(...a){return __rt.__nv_split_table.lazy(...a);}
function __nv_split_extra(...a){return __rt.__nv_split_table.extra(...a);}
function run_primary(){return $h({a:10,b:32});}
function call_lazy(x){return __nv_split_lazy({a:x,b:5});}
function call_extra(x){return __nv_split_extra(x);}
export { $h, __nv_split_lazy, __nv_split_extra, run_primary, call_lazy, call_extra };
globalThis.__wbg_programs=[{inline_js:[],imports:[],exports:[
  {name:"run_primary",fn:()=>({prim1:run_primary()}),desc:()=>{for(const t of [15,0,0,4,4])__rt.__wbindgen_describe(t);}},
  {name:"call_lazy",fn:(x)=>({prim1:call_lazy(x|0)}),desc:()=>{for(const t of [15,0,1,4,4,4])__rt.__wbindgen_describe(t);}},
  {name:"call_extra",fn:(x)=>({prim1:call_extra(x|0)}),desc:()=>{for(const t of [15,0,1,4,4,4])__rt.__wbindgen_describe(t);}}
]}];
"#;
    let shared_js = r#"import { __rt } from "./shim.js";
import { $h } from "./demo.js";
function $sh(obj){return ($h(obj) * 2) | 0;}
export { $sh };
"#;
    let chunk_lazy_js = r#"import { __rt } from "./shim.js";
import { $sh } from "./shared.js";
function __nv_split_lazy(obj){
  const bonus = __rt.__wbg_lazy_bonus_1234().prim1 | 0;
  return ($sh(obj) + bonus) | 0;
}
__rt.bindWbgChunk([{
  inline_js:["export function lazyBonus(){return 7;}"],
  imports:[{
    module:{inline:0},kind:"fn",shim:"__wbg_lazy_bonus_1234",name:"lazyBonus",
    desc:()=>{for(const t of [15,0,0,4,4])__rt.__wbindgen_describe(t);}
  }],
  exports:[]
}],null,null);
__rt.__nv_split_table.lazy=__nv_split_lazy;
"#;
    let chunk_extra_js = r#"import { __rt } from "./shim.js";
import { $sh } from "./shared.js";
function __nv_split_extra(x){return $sh({a:x,b:1});}
__rt.__nv_split_table.extra=__nv_split_extra;
"#;
    let manifest_json = r#"{
  "primary": "demo.js",
  "shim": "./shim.js",
  "shared": "shared.js",
  "chunks": {
    "lazy": "chunk_lazy.js",
    "extra": "chunk_extra.js"
  }
}"#;
    let primary_path = src_dir.join("demo.js");
    fs::write(&primary_path, primary_js).expect("write primary");
    fs::write(src_dir.join("shared.js"), shared_js).expect("write shared");
    fs::write(src_dir.join("chunk_lazy.js"), chunk_lazy_js).expect("write chunk_lazy");
    fs::write(src_dir.join("chunk_extra.js"), chunk_extra_js).expect("write chunk_extra");
    fs::write(src_dir.join("demo.split-manifest.json"), manifest_json).expect("write manifest");

    let paths = resolve_toolchain_paths(Path::new(env!("CARGO_MANIFEST_DIR")))
        .expect("resolve toolchain paths");
    let fb = pack_js_fallback_from_split_dir(
        &primary_path,
        &paths.runtime_dir,
        "demo",
        &out_dir,
        "assets",
        true,
        true,
        true,
        None,
    )
    .expect("pack split dir");

    assert!(fb.shared.is_some(), "shared chunk should be emitted");
    assert_eq!(fb.chunks.len(), 2);
    assert!(fb.chunks["lazy"].integrity.as_deref().unwrap_or("").starts_with("sha384-"));
    assert!(fb.chunks["lazy"].br_bytes.is_some());
    assert!(fb.chunks["lazy"].gz_bytes.is_some());
    assert!(out_dir.join(format!("{}.br", fb.chunks["lazy"].path)).is_file());

    let boot = emit_js_fallback_boot_module(&out_dir, "assets", "demo", None, &fb, false, true)
        .expect("emit boot module");
    fs::write(out_dir.join("package.json"), r#"{"type":"module"}"#).expect("pkg json");
    let runner = format!(
        r#"import assert from "node:assert/strict";
import init from "./{}";
const exp = await init();
assert.equal(exp.run_primary(), 42);
assert.equal(globalThis.__nvHost.isChunkLoaded("lazy"), false);
assert.equal(globalThis.__nvHost.isChunkLoaded("extra"), false);
await Promise.all([
  globalThis.__nvHost.loadChunk("lazy"),
  globalThis.__nvHost.loadChunk("lazy"),
]);
assert.equal(globalThis.__nvHost.isChunkLoaded("lazy"), true);
assert.equal(exp.call_lazy(10), (10 + 5) * 2 + 7);
await globalThis.__nvHost.loadChunk("extra");
assert.equal(globalThis.__nvHost.isChunkLoaded("extra"), true);
assert.equal(exp.call_extra(20), (20 + 1) * 2);
console.log("SPLIT_ESM_OK");
"#,
        boot.path
    );
    let runner_path = out_dir.join("run.mjs");
    fs::write(&runner_path, runner).expect("write runner");

    let out = Command::new("node").arg(&runner_path).output().expect("run node");
    assert!(
        out.status.success(),
        "node ESM split test failed:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("SPLIT_ESM_OK"));

    let runner = format!(
        r#"import assert from "node:assert/strict";
import init from "./{}";
const host = (globalThis.__nvHost = {{ _initialChunks: ["lazy", "unknown_chunk"] }});
const loadedAfterInit = async () => {{
  const exp = await init();
  return [exp, host.isChunkLoaded("lazy")];
}};
const [[exp, first], [again, second]] = await Promise.all([loadedAfterInit(), loadedAfterInit()]);
assert.equal(exp, again);
assert.deepEqual([first, second, host.isChunkLoaded("extra")], [true, true, false]);
assert.equal(exp.call_lazy(10), (10 + 5) * 2 + 7);

const {{ loadChunk }} = host;
host._initialChunks = ["extra"];
host.loadChunk = () => Promise.reject(new Error("offline"));
await assert.rejects(init(), /offline/);
host.loadChunk = loadChunk;
await init();
assert.equal(host.isChunkLoaded("extra"), true);
"#,
        boot.path
    );
    fs::write(&runner_path, runner).expect("write initial-chunks runner");
    let out = Command::new("node").arg(&runner_path).output().expect("run node");
    assert!(
        out.status.success(),
        "init() must load declared initial chunks:\n{}",
        String::from_utf8_lossy(&out.stderr),
    );
}
