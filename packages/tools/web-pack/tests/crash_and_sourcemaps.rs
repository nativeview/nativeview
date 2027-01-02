//! Integration tests for optional `.wasm.map` / DWARF preservation in `pack_web_bundle`
//! and host-side `WebAssembly.RuntimeError` trap-recovery in packed JS boot glue.
#![cfg(test)]

use std::fs;
use std::path::Path;
use std::process::Command;

use nativeview_web_pack::wasm_opt::{
    WasmDebugInfo, WasmOptOptions, build_wasm_opt_args, optimize_wasm, resolve_source_map_url,
    rewrite_source_mapping_url,
};
use nativeview_web_pack::{BundleInput, PackOptions, pack_web_bundle};
use wasm_encoder::{
    CodeSection, ExportKind, ExportSection, Function, FunctionSection, Instruction, Module,
    NameMap, NameSection, TypeSection, ValType,
};
use wasmparser::{Parser, Payload};

/// Valid WASM module exporting `ok() -> i32` and `trap()` (executing `unreachable`),
/// plus a `name` custom section naming functions 0 and 1.
fn trap_wasm_with_names() -> Vec<u8> {
    let mut module = Module::new();

    let mut types = TypeSection::new();
    types.ty().function([], [ValType::I32]);
    types.ty().function([], []);
    module.section(&types);

    let mut funcs = FunctionSection::new();
    funcs.function(0);
    funcs.function(1);
    module.section(&funcs);

    let mut exports = ExportSection::new();
    exports.export("ok", ExportKind::Func, 0);
    exports.export("trap", ExportKind::Func, 1);
    module.section(&exports);

    let mut code = CodeSection::new();
    let mut ok_fn = Function::new([]);
    ok_fn.instruction(&Instruction::I32Const(42));
    ok_fn.instruction(&Instruction::End);
    code.function(&ok_fn);

    let mut trap_fn = Function::new([]);
    trap_fn.instruction(&Instruction::Unreachable);
    trap_fn.instruction(&Instruction::End);
    code.function(&trap_fn);
    module.section(&code);

    let mut fn_names = NameMap::new();
    fn_names.append(0, "ok");
    fn_names.append(1, "trap");
    let mut names = NameSection::new();
    names.functions(&fn_names);
    module.section(&names);

    module.finish()
}

fn write_trap_app(dir: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let wasm = dir.join("app_bg.wasm");
    fs::write(&wasm, trap_wasm_with_names()).expect("write wasm");
    let entry = dir.join("app.js");
    fs::write(
        &entry,
        r#"import { readFileSync } from "node:fs";
let cachedExports = null;
async function __wbg_init(opts) {
  const url = new URL("app_bg.wasm", import.meta.url);
  const bytes = readFileSync(url);
  const { instance } = await WebAssembly.instantiate(bytes, {});
  cachedExports = instance.exports;
  if (opts && opts.triggerTrap) {
    instance.exports.trap();
  }
  return instance.exports.ok();
}
export function initSync(opts) {
  const url = new URL("app_bg.wasm", import.meta.url);
  const bytes = readFileSync(url);
  const mod = new WebAssembly.Module(bytes);
  const instance = new WebAssembly.Instance(mod, {});
  cachedExports = instance.exports;
  if (opts && opts.triggerTrap) {
    instance.exports.trap();
  }
  return instance.exports.ok();
}
export function triggerPostBootTrap() {
  return cachedExports.trap();
}
export class ExportedWidget {
  constructor(id) {
    this.id = id;
  }
}
export { __wbg_init as default };
"#,
    )
    .expect("write entry");
    (entry, wasm)
}

#[test]
fn pack_web_bundle_emits_hashed_source_map_registers_manifest_and_caches_cleanly() {
    if Command::new("wasm-opt").arg("--version").output().is_err() {
        return;
    }
    let tmp = tempfile::tempdir().expect("tempdir");
    let src = tmp.path().join("src");
    fs::create_dir_all(&src).expect("mkdir src");
    let (entry, wasm) = write_trap_app(&src);
    let cache_dir = tmp.path().join("cache");

    let make_opts = |out: std::path::PathBuf| {
        let mut opts = PackOptions::release(out);
        opts.wasm_opt.debug_info = WasmDebugInfo::SourceMap {
            source_map_url: Some("https://maps.example.com/release/".into()),
        };
        opts.cache_dir = Some(cache_dir.clone());
        opts
    };

    let input = BundleInput::single_wasm_bindgen(entry, wasm);
    let first = pack_web_bundle(&input, &make_opts(tmp.path().join("dist1"))).expect("pack 1");
    assert_eq!(first.cache_stats.wasm_opt_misses, 1);
    assert_eq!(first.cache_stats.wasm_opt_hits, 0);

    let map_rec = first
        .manifest
        .assets
        .get("app.wasm.map")
        .expect("app.wasm.map registered in AssetManifest::assets");
    assert!(map_rec.path.starts_with("assets/app."));
    assert!(map_rec.path.ends_with(".wasm.map"));
    let map_file = tmp.path().join("dist1").join(&map_rec.path);
    assert!(map_file.is_file());
    let parsed_map: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&map_file).expect("read map"))
            .expect("valid source map JSON");
    assert_eq!(parsed_map["version"], 3);

    // Verify the packed `.wasm` binary embeds the exact resolved URL pointing at the hashed map.
    let wasm_rec = first.manifest.wasm.as_ref().expect("wasm record");
    let packed_wasm = fs::read(tmp.path().join("dist1").join(&wasm_rec.path)).expect("read wasm");
    let map_filename = Path::new(&map_rec.path)
        .file_name()
        .and_then(|n| n.to_str())
        .expect("map filename");
    let expected_url = format!("https://maps.example.com/release/{map_filename}");
    let mut sm_url_sections = Vec::new();
    for payload in Parser::new(0).parse_all(&packed_wasm) {
        if let Ok(Payload::CustomSection(s)) = payload
            && s.name() == "sourceMappingURL"
        {
            sm_url_sections.push(s.data().to_vec());
        }
    }
    assert_eq!(sm_url_sections.len(), 1);
    assert!(
        String::from_utf8_lossy(&sm_url_sections[0]).ends_with(&expected_url),
        "expected sourceMappingURL ending with {expected_url}"
    );

    // Second pack hits the step cache AND still emits the exact same `.wasm.map`!
    let second = pack_web_bundle(&input, &make_opts(tmp.path().join("dist2"))).expect("pack 2");
    assert_eq!(second.cache_stats.wasm_opt_hits, 1);
    assert_eq!(second.cache_stats.wasm_opt_misses, 0);
    let second_map = second
        .manifest
        .assets
        .get("app.wasm.map")
        .expect("cached app.wasm.map");
    assert_eq!(second_map.hash, map_rec.hash);
    assert!(tmp.path().join("dist2").join(&second_map.path).is_file());
}

#[test]
fn packed_wasm_trap_guard_recovers_real_wasm_unreachable_in_node() {
    if Command::new("node").arg("--version").output().is_err() {
        return;
    }
    let tmp = tempfile::tempdir().expect("tempdir");
    let src = tmp.path().join("src");
    let out = tmp.path().join("dist");
    fs::create_dir_all(&src).expect("mkdir src");
    let (entry, wasm) = write_trap_app(&src);

    let mut opts = PackOptions::release(out.clone());
    opts.wasm_opt.sort_funcs = false;
    opts.wasm_opt.run_wasm_opt = false;
    opts.precompress = false;
    opts.wasm_trap_guard = true;

    let packed = pack_web_bundle(&BundleInput::single_wasm_bindgen(entry, wasm), &opts)
        .expect("pack trap app");
    fs::write(out.join("package.json"), r#"{"type":"module"}"#).expect("package.json");

    let runner = out.join("verify_trap.mjs");
    fs::write(
        &runner,
        format!(
            r#"import assert from "node:assert/strict";

// Stub globalThis.addEventListener BEFORE importing the bundle so boot registers listeners.
const listeners = new Map();
globalThis.addEventListener = (type, fn) => {{
  if (!listeners.has(type)) listeners.set(type, []);
  listeners.get(type).push(fn);
}};

const mod = await import("./{}");
const {{ default: init, initSync, triggerPostBootTrap, ExportedWidget }} = mod;

// 1. Healthy boot & exported ES class constructor pass through untouched.
assert.equal(await init({{ triggerTrap: false }}), 42);
assert.equal(initSync({{ triggerTrap: false }}), 42);
assert.equal(new ExportedWidget(7).id, 7);

// 2. Async WebAssembly.RuntimeError triggers __nvOnCrash + custom onWasmTrap recovery.
const reports = [];
let trapHandledArgs = null;
globalThis.__nvOnCrash = (report) => {{
  reports.push(report);
  // Re-entrancy check: a throwing crash hook must never abort recovery or loop.
  throw new Error("nested crash hook error");
}};
globalThis.__nvHost = {{
  onWasmTrap(err, report) {{
    trapHandledArgs = {{ isRuntimeError: err instanceof WebAssembly.RuntimeError, report }};
    return true; // handled cleanly: suppress rethrow
  }},
}};
assert.equal(await init({{ triggerTrap: true }}), undefined);
assert.equal(reports.length, 1);
assert.equal(reports[0].kind, "wasm_trap");
assert.equal(reports[0].fatal, true);
assert.match(reports[0].message, /unreachable/i);
assert.equal(trapHandledArgs.isRuntimeError, true);

// 2b. Named exported function traps post-boot through __nv_wrap_wasm_trap too.
assert.equal(triggerPostBootTrap(), undefined);
assert.equal(reports.length, 2);

// 2c. Post-boot uncaught WebAssembly.RuntimeError via globalThis "error" & "unhandledrejection"
//     (e.g. rAF / DOM event / timer callback after WASM abort — zero WASM re-entry!).
let errorPrevented = false;
const errListeners = listeners.get("error") || [];
assert.equal(errListeners.length, 1);
for (const fn of errListeners) {{
  fn({{
    error: new WebAssembly.RuntimeError("unreachable post-boot"),
    preventDefault() {{ errorPrevented = true; }},
  }});
}}
assert.equal(errorPrevented, true);
assert.equal(reports.length, 3);
assert.match(reports[2].message, /unreachable post-boot/i);

let rejPrevented = false;
const rejListeners = listeners.get("unhandledrejection") || [];
assert.equal(rejListeners.length, 1);
for (const fn of rejListeners) {{
  fn({{
    reason: new WebAssembly.RuntimeError("unreachable async post-boot"),
    preventDefault() {{ rejPrevented = true; }},
  }});
}}
assert.equal(rejPrevented, true);
assert.equal(reports.length, 4);

// 2d. Custom JS `class RuntimeError extends Error` MUST NOT be misclassified as a WASM trap.
class RuntimeError extends Error {{
  constructor(msg) {{ super(msg); this.name = "RuntimeError"; }}
}}
let customPrevented = false;
for (const fn of errListeners) {{
  fn({{
    error: new RuntimeError("ordinary JS runtime error"),
    preventDefault() {{ customPrevented = true; }},
  }});
}}
assert.equal(customPrevented, false);
assert.equal(reports.length, 4);

// 3. Double-trap against <template data-nv-crash-fallback>: must mount ONCE and never wipe
//    existing fallback DOM/focus state on a second queued trap!
globalThis.__nvHost = {{}};
let cloneCount = 0;
let replaceCount = 0;
const msgNode = {{ textContent: "" }};
const mountEl = {{
  userFocusMarker: "preserved",
  replaceChildren(node) {{ replaceCount += 1; this.lastChild = node; }},
  querySelector(sel) {{ return sel === "[data-nv-crash-message]" ? msgNode : null; }},
}};
const templateEl = {{
  tagName: "TEMPLATE",
  content: {{ cloneNode(deep) {{ cloneCount += 1; return {{ cloned: deep }}; }} }},
}};
const docAttrs = new Map();
globalThis.document = {{
  documentElement: {{ setAttribute(k, v) {{ docAttrs.set(k, v); }} }},
  getElementById(id) {{ return id === "nv-root" ? mountEl : null; }},
  querySelector(sel) {{ return sel === "[data-nv-crash-fallback]" ? templateEl : null; }},
}};
assert.throws(() => initSync({{ triggerTrap: true }}), WebAssembly.RuntimeError);
assert.equal(reports.length, 5);
assert.equal(docAttrs.get("data-nv-crashed"), "1");
assert.equal(cloneCount, 1);
assert.equal(replaceCount, 1);
assert.match(msgNode.textContent, /unreachable/i);

// Second queued trap MUST still notify __nvOnCrash, but MUST NOT re-clone/wipe <template> fallback!
mountEl.userFocusMarker = "user-typed-bug-report";
assert.throws(() => initSync({{ triggerTrap: true }}), WebAssembly.RuntimeError);
assert.equal(reports.length, 6);
assert.equal(cloneCount, 1, "second trap must never re-clone <template> fallback");
assert.equal(replaceCount, 1, "second trap must never wipe mounted fallback DOM");
assert.equal(mountEl.userFocusMarker, "user-typed-bug-report");
console.log("WASM_TRAP_GUARD_OK");
"#,
            packed.manifest.entry.path
        ),
    )
    .expect("write runner");

    let res = Command::new("node").arg(&runner).output().expect("run node");
    assert!(
        res.status.success(),
        "node trap-guard verification failed:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&res.stdout),
        String::from_utf8_lossy(&res.stderr),
    );
    assert!(String::from_utf8_lossy(&res.stdout).contains("WASM_TRAP_GUARD_OK"));
}

#[test]
fn build_wasm_opt_args_matches_strip_dwarf_and_source_map_modes() {
    let src = Path::new("in.wasm");
    let dst = Path::new("out.wasm");
    let map = Path::new("out.wasm.map");

    let strip_args: Vec<String> = build_wasm_opt_args(src, dst, &WasmOptOptions::default(), None, None)
        .expect("strip args")
        .into_iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    assert!(strip_args.iter().any(|a| a == "--strip-debug"));
    assert!(!strip_args.iter().any(|a| a == "-g"));
    assert!(!strip_args.iter().any(|a| a == "--output-source-map"));

    let dwarf_opts = WasmOptOptions {
        debug_info: WasmDebugInfo::Dwarf,
        ..Default::default()
    };
    let dwarf_args: Vec<String> = build_wasm_opt_args(src, dst, &dwarf_opts, None, None)
        .expect("dwarf args")
        .into_iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    assert!(dwarf_args.iter().any(|a| a == "-g"));
    assert!(!dwarf_args.iter().any(|a| a == "--strip-debug"));
    assert!(!dwarf_args.iter().any(|a| a == "--output-source-map"));

    let sm_opts = WasmOptOptions {
        debug_info: WasmDebugInfo::SourceMap {
            source_map_url: Some("https://maps.example.com/v1/".into()),
        },
        ..Default::default()
    };
    let sm_args: Vec<String> = build_wasm_opt_args(src, dst, &sm_opts, Some(map), None)
        .expect("sourcemap args")
        .into_iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    assert!(sm_args.iter().any(|a| a == "-g"));
    assert!(!sm_args.iter().any(|a| a == "--strip-debug"));
    let osm_idx = sm_args
        .iter()
        .position(|a| a == "--output-source-map")
        .expect("--output-source-map");
    assert_eq!(sm_args[osm_idx + 1], "out.wasm.map");
    let osu_idx = sm_args
        .iter()
        .position(|a| a == "--output-source-map-url")
        .expect("--output-source-map-url");
    assert_eq!(sm_args[osu_idx + 1], "https://maps.example.com/v1/out.wasm.map");
}

#[test]
fn resolve_source_map_url_handles_chunks_query_fragment_and_rejects_unsafe_urls() {
    assert_eq!(
        resolve_source_map_url(None, "app.abc.wasm.map", false).expect("default"),
        "app.abc.wasm.map"
    );
    assert_eq!(
        resolve_source_map_url(Some("https://cdn.example.com/maps/"), "chunk_a.123.wasm.map", true)
            .expect("prefix"),
        "https://cdn.example.com/maps/chunk_a.123.wasm.map"
    );
    assert_eq!(
        resolve_source_map_url(Some("https://cdn.example.com/maps/app.wasm.map"), "chunk_a.123.wasm.map", true)
            .expect("sibling chunk"),
        "https://cdn.example.com/maps/chunk_a.123.wasm.map"
    );
    // Query & fragment suffixes must be preserved cleanly after sibling filename resolution.
    assert_eq!(
        resolve_source_map_url(
            Some("https://maps.example.com/app.wasm.map?v=1"),
            "chunk_a.123.wasm.map",
            true
        )
        .expect("query preserved"),
        "https://maps.example.com/chunk_a.123.wasm.map?v=1"
    );
    assert_eq!(
        resolve_source_map_url(
            Some("https://maps.example.com/dir/?token=abc#frag"),
            "chunk_a.123.wasm.map",
            true
        )
        .expect("dir query + fragment preserved"),
        "https://maps.example.com/dir/chunk_a.123.wasm.map?token=abc#frag"
    );
    assert_eq!(
        resolve_source_map_url(Some("/maps/app.wasm.map?v=2"), "chunk_b.456.wasm.map", true)
            .expect("root-relative query preserved"),
        "/maps/chunk_b.456.wasm.map?v=2"
    );

    // Reject dangerous schemes, protocol-relative URLs, path traversal, backslashes, whitespace, control chars.
    for bad in [
        "javascript:alert(1)",
        "JavaScript:alert(1)",
        "data:application/json,{}",
        "file:///etc/passwd",
        "vbscript:msgbox(1)",
        "//evil.example.com/app.wasm.map",
        "../secret.wasm.map",
        "maps/../secret.wasm.map",
        "https://maps.example.com/v1/../secret.wasm.map",
        "maps/%2e%2e/secret.wasm.map",
        r"maps\app.wasm.map",
        "https://maps.example.com/my map.wasm.map",
        "bad\nurl",
        "  ",
        "",
        "https:///missing-host.wasm.map",
    ] {
        assert!(
            resolve_source_map_url(Some(bad), "a.wasm.map", false).is_err(),
            "expected unsafe URL {bad:?} to be rejected"
        );
    }
}

#[test]
fn real_wasm_opt_preserves_dwarf_and_emits_source_map_when_available() {
    if Command::new("wasm-opt").arg("--version").output().is_err() {
        return;
    }
    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join("demo.wasm");
    fs::write(&src, trap_wasm_with_names()).expect("write wasm");

    let has_custom = |bytes: &[u8], target: &str| -> bool {
        Parser::new(0).parse_all(bytes).any(|p| {
            matches!(p, Ok(Payload::CustomSection(s)) if s.name() == target)
        })
    };

    let strip_dst = dir.path().join("strip.wasm");
    let strip_rep = optimize_wasm(&src, &strip_dst, &WasmOptOptions::default()).expect("strip");
    assert!(strip_rep.wasm_opt_applied);
    assert_eq!(strip_rep.source_map_path, None);
    assert!(!has_custom(&fs::read(&strip_dst).expect("read strip"), "name"));

    let dwarf_dst = dir.path().join("dwarf.wasm");
    let dwarf_opts = WasmOptOptions {
        debug_info: WasmDebugInfo::Dwarf,
        ..Default::default()
    };
    let dwarf_rep = optimize_wasm(&src, &dwarf_dst, &dwarf_opts).expect("dwarf");
    assert!(dwarf_rep.wasm_opt_applied);
    assert_eq!(dwarf_rep.sorted_funcs, None);
    assert!(has_custom(&fs::read(&dwarf_dst).expect("read dwarf"), "name"));

    let sm_dst = dir.path().join("sm.wasm");
    let sm_opts = WasmOptOptions {
        debug_info: WasmDebugInfo::SourceMap {
            source_map_url: None,
        },
        ..Default::default()
    };
    let sm_rep = optimize_wasm(&src, &sm_dst, &sm_opts).expect("source map");
    assert!(sm_rep.wasm_opt_applied);
    assert_eq!(sm_rep.sorted_funcs, None);
    let map_path = sm_rep.source_map_path.expect("source_map_path");
    assert!(map_path.is_file());
    let map_json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&map_path).expect("read map"))
            .expect("valid JSON source map");
    assert_eq!(map_json["version"], 3);
    let sm_bytes = fs::read(&sm_dst).expect("read sm wasm");
    assert!(has_custom(&sm_bytes, "sourceMappingURL"));
    let rewritten =
        rewrite_source_mapping_url(&sm_bytes, "https://maps.example.com/sm.hash.wasm.map")
            .expect("rewrite url");
    let mut found_urls = Vec::new();
    for payload in Parser::new(0).parse_all(&rewritten) {
        if let Ok(Payload::CustomSection(s)) = payload
            && s.name() == "sourceMappingURL"
        {
            found_urls.push(s.data().to_vec());
        }
    }
    assert_eq!(found_urls.len(), 1);
    assert!(
        String::from_utf8_lossy(&found_urls[0])
            .ends_with("https://maps.example.com/sm.hash.wasm.map")
    );
}

#[test]
fn wrapped_default_function_and_class_declarations_survive_minification() {
    use nativeview_web_pack::js_bundle::{JsBundleOptions, bundle_esm_entry};

    let tmp = tempfile::tempdir().expect("tempdir");
    let snippets = tmp.path().join("snippets");
    fs::create_dir_all(&snippets).expect("mkdir snippets");
    fs::write(
        snippets.join("helper.js"),
        "export function greet() { return 'hello-from-helper'; }\nexport function tag() { return 'class-from-helper'; }\n",
    )
    .expect("write helper");

    let fn_entry = tmp.path().join("fn_entry.js");
    fs::write(
        &fn_entry,
        "import { greet } from './snippets/helper.js';\nexport default async function init() { return greet(); }\n",
    )
    .expect("write fn_entry");

    let cls_entry = tmp.path().join("cls_entry.js");
    fs::write(
        &cls_entry,
        "import { tag } from './snippets/helper.js';\nexport default class Widget { label() { return tag(); } }\n",
    )
    .expect("write cls_entry");

    let opts = JsBundleOptions {
        minify: true,
        wasm_trap_guard: true,
        ..JsBundleOptions::default()
    };

    let fn_bundled = bundle_esm_entry(&fn_entry, &opts).expect("bundle fn_entry");
    assert!(
        fn_bundled.code.contains("hello-from-helper"),
        "minified wrapped default function dropped called helper: {}",
        fn_bundled.code
    );

    let cls_bundled = bundle_esm_entry(&cls_entry, &opts).expect("bundle cls_entry");
    assert!(
        cls_bundled.code.contains("class-from-helper"),
        "minified wrapped default class dropped called helper: {}",
        cls_bundled.code
    );

    if Command::new("node").arg("--version").output().is_err() {
        return;
    }
    let run_dir = tmp.path().join("run");
    fs::create_dir_all(&run_dir).expect("mkdir run");
    fs::write(run_dir.join("package.json"), r#"{"type":"module"}"#).expect("package.json");
    fs::write(run_dir.join("fn.mjs"), &fn_bundled.code).expect("write fn.mjs");
    fs::write(run_dir.join("cls.mjs"), &cls_bundled.code).expect("write cls.mjs");
    let out = Command::new("node")
        .current_dir(&run_dir)
        .args([
            "-e",
            "const {default:init}=await import('./fn.mjs'); const {default:Widget}=await import('./cls.mjs'); if (await init()!=='hello-from-helper' || new Widget().label()!=='class-from-helper') process.exit(1);",
        ])
        .output()
        .expect("run node");
    assert!(
        out.status.success(),
        "node check failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}
