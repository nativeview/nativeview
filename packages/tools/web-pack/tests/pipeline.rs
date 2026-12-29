//! End-to-end tests for `nativeview-web-pack`:
//! - `oxc` ESM flattening & minification of a realistic `wasm-bindgen --target web` snippet graph
//!   with live `node` execution comparing unbundled vs bundled dev & release outputs.
//! - Independent per-file `xxh64` content hashing (editing JS never changes `.wasm` hash).
//! - Pure-Rust `.br` (quality 11) and `.gz` (level 9) bit-for-bit decompression round-trips.
//! - Multi-chunk `AssetManifest` JSON round-trip, preload/script HTML tags, SRI, and brotli budgets.
//! - Standalone HTML rewriting & idempotency.
#![cfg(test)]

use std::fs;
use std::io::Read;
use std::path::Path;
use std::process::Command;

use brotli_decompressor::Decompressor as BrotliDecompressor;
use flate2::read::GzDecoder;
use nativeview_web_pack::manifest_json::decode_asset_manifest;
use nativeview_web_pack::html::{rewrite_pkg_entry_specifiers, rewrite_standalone_html};
use nativeview_web_pack::js_bundle::{JsBundleOptions, WasmUrlRewrite, bundle_esm_entry};
use nativeview_web_delivery::manifest::ASSET_MANIFEST_SCHEMA_VERSION;
use nativeview_web_pack::wasm_opt::{WasmOptOptions, optimize_wasm};
use nativeview_web_pack::{BundleInput, ExtraAssetInput, PackError, PackOptions, pack_web_bundle};

const MINIMAL_WASM: &[u8] = &[0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];

fn write_wasm_bindgen_fixture(root: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let sn = root.join("snippets");
    let cam = sn.join("nativeview-camera-01234567");
    let aud = sn.join("nativeview-audio-89abcdef");
    let shared = sn.join("nativeview-shared-deadbeef");
    let ns_dir = sn.join("nativeview-ns-cafebabe");
    let reexp = sn.join("nativeview-reexport-11112222");
    let side = sn.join("nativeview-sideeffect-33334444");
    for d in [&cam, &aud, &shared, &ns_dir, &reexp, &side] {
        fs::create_dir_all(d).expect("mkdir snippet");
    }

    // Diamond dependency with shared singleton state + default export.
    fs::write(
        shared.join("inline0.js"),
        r#"
let initCount = 0;
initCount += 1;
export function getSharedInitCount() { return initCount; }
export default function formatTag(prefix, value) {
  return `${prefix}:${value}`;
}
"#,
    )
    .expect("write shared");

    // Snippet A: colliding `helper`, `cache`, `Box`, live `counter`, and shadowed inner `helper`.
    fs::write(
        cam.join("inline0.js"),
        r#"
import formatTag, { getSharedInitCount } from "../nativeview-shared-deadbeef/inline0.js";
const cache = new Map([["kind", "camera"]]);
class Box {
  constructor(v) { this.v = v; }
  read() { return `cam:${this.v}`; }
}
export let counter = 10;
export function incCounter(delta) {
  counter += delta;
  return counter;
}
export function helper(x) {
  const shadowed = (() => { const helper = 7; return helper; })();
  return formatTag(cache.get("kind"), new Box(x + shadowed + getSharedInitCount()).read());
}
export function start() { return helper(5); }
"#,
    )
    .expect("write camera snippet");

    // Snippet B: colliding `helper`, `cache`, `Box`, and default anonymous arrow export.
    fs::write(
        aud.join("inline0.js"),
        r#"
import formatTag, { getSharedInitCount } from "../nativeview-shared-deadbeef/inline0.js";
const cache = new Map([["kind", "audio"]]);
class Box {
  constructor(v) { this.v = v; }
  read() { return `aud:${this.v}`; }
}
export function helper(x) {
  return formatTag(cache.get("kind"), new Box(x * 2 + getSharedInitCount()).read());
}
export function start() { return helper(5); }
export default (v) => `aud-default:${v}`;
"#,
    )
    .expect("write audio snippet");

    // Namespace-imported module with mutable live binding + default export.
    fs::write(
        ns_dir.join("inline0.js"),
        r#"
export let mode = "idle";
export function setMode(next) { mode = next; }
export const { alpha, beta: renamedBeta } = { alpha: 11, beta: 22 };
export default "ns-default";
"#,
    )
    .expect("write ns snippet");

    // Re-export chain: `leaf.js` -> `inline0.js` -> entry.
    fs::write(
        reexp.join("leaf.js"),
        r#"
export function tagged(v) { return `leaf[${v}]`; }
export const VERSION = 42;
"#,
    )
    .expect("write reexport leaf");
    fs::write(
        reexp.join("inline0.js"),
        r#"
export { tagged as reexportedTag } from "./leaf.js";
export * from "./leaf.js";
"#,
    )
    .expect("write reexport barrel");

    // Side-effect-only import.
    fs::write(
        side.join("inline0.js"),
        r#"
globalThis.__nvSideEffects = (globalThis.__nvSideEffects || []);
globalThis.__nvSideEffects.push("side-effect-ran");
"#,
    )
    .expect("write sideeffect");

    // Entry ES module mirroring real `wasm-bindgen --target web` output.
    let entry_js = root.join("app.js");
    fs::write(
        &entry_js,
        r#"
import "./snippets/nativeview-sideeffect-33334444/inline0.js";
import { start as startCam, helper as camHelper, counter, incCounter } from "./snippets/nativeview-camera-01234567/inline0.js";
import audioDefault, { start as startAudio, helper as audioHelper } from "./snippets/nativeview-audio-89abcdef/inline0.js";
import * as nsMod from "./snippets/nativeview-ns-cafebabe/inline0.js";
import { reexportedTag, VERSION } from "./snippets/nativeview-reexport-11112222/inline0.js";

function helper(v) { return `entry:${v}`; }

async function __wbg_init(module_or_path) {
  if (typeof module_or_path === "undefined") {
    module_or_path = new URL("app_bg.wasm", import.meta.url);
  }
  return module_or_path instanceof URL ? module_or_path.pathname.split("/").pop() : String(module_or_path);
}

export function runAll() {
  const before = counter;
  incCounter(5);
  const after = counter;
  const nsBefore = nsMod.mode;
  nsMod.setMode("active");
  const nsAfter = nsMod.mode;
  const shorthand = { camHelper, audioHelper, counter };
  return {
    entryHelper: helper("ok"),
    camStart: startCam(),
    audStart: startAudio(),
    audDefault: audioDefault(9),
    counterFlow: [before, after, shorthand.counter],
    shorthandCall: [shorthand.camHelper(1), shorthand.audioHelper(1)],
    ns: { before: nsBefore, after: nsAfter, alpha: nsMod.alpha, beta: nsMod.renamedBeta, def: nsMod.default },
    reexport: [reexportedTag("x"), VERSION],
    sideEffects: globalThis.__nvSideEffects,
  };
}

export { __wbg_init as default, camHelper as exportedCamHelper };
"#,
    )
    .expect("write entry");

    let wasm_path = root.join("app_bg.wasm");
    fs::write(&wasm_path, MINIMAL_WASM).expect("write wasm");
    (entry_js, wasm_path)
}

fn eval_module_with_node(module_path: &Path) -> Option<serde_json::Value> {
    let url = format!("file://{}", module_path.display());
    let script = format!(
        r#"import init, {{ runAll, exportedCamHelper }} from {url:?};
const wasmFile = await init();
const res = runAll();
console.log(JSON.stringify({{ wasmFile, res, exportedCam: exportedCamHelper(2) }}));
"#
    );
    let output = match Command::new("node")
        .args(["--input-type=module", "-e", &script])
        .output()
    {
        Ok(out) => out,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return None,
        Err(err) => {
            assert!(err.kind() == std::io::ErrorKind::NotFound, "failed to spawn node: {err}");
            return None;
        }
    };
    assert!(
        output.status.success(),
        "node execution failed for {}:\nstdout: {}\nstderr: {}",
        module_path.display(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    let stdout = String::from_utf8(output.stdout).expect("utf8 stdout");
    Some(serde_json::from_str(stdout.trim()).expect("valid JSON from node"))
}

#[test]
fn flattens_realistic_wasm_bindgen_snippets_and_executes_identically_in_node() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let src_dir = tmp.path().join("bindgen");
    let (entry_js, _wasm) = write_wasm_bindgen_fixture(&src_dir);

    let hashed_wasm = "app.deadbeef1234.wasm";
    let dev_bundle = bundle_esm_entry(
        &entry_js,
        &JsBundleOptions {
            minify: false,
            wasm_rewrite: Some(WasmUrlRewrite {
                from_filename: "app_bg.wasm".into(),
                to_url: hashed_wasm.into(),
            }),
            ..Default::default()
        },
    )
    .expect("dev bundle");
    assert_eq!(dev_bundle.inlined_modules, 7);
    assert_eq!(dev_bundle.wasm_urls_rewritten, 1);
    assert!(!dev_bundle.code.contains("./snippets/"), "snippets leaked:\n{}", dev_bundle.code);
    assert!(dev_bundle.code.contains(hashed_wasm));

    let rel_bundle = bundle_esm_entry(
        &entry_js,
        &JsBundleOptions {
            minify: true,
            wasm_rewrite: Some(WasmUrlRewrite {
                from_filename: "app_bg.wasm".into(),
                to_url: hashed_wasm.into(),
            }),
            ..Default::default()
        },
    )
    .expect("release bundle");
    assert_eq!(rel_bundle.inlined_modules, 7);
    assert_eq!(rel_bundle.wasm_urls_rewritten, 1);
    assert!(!rel_bundle.code.contains("./snippets/"));
    assert!(rel_bundle.code.contains(hashed_wasm));
    assert!(
        rel_bundle.code.len() < dev_bundle.code.len(),
        "expected minified ({}) < dev ({})",
        rel_bundle.code.len(),
        dev_bundle.code.len()
    );

    // Emit standalone files in a clean directory (zero snippets/ folder!) and execute in Node.
    let isolated = tmp.path().join("isolated");
    fs::create_dir_all(&isolated).expect("isolated dir");
    let dev_out = isolated.join("app.dev.mjs");
    let rel_out = isolated.join("app.rel.mjs");
    fs::write(&dev_out, &dev_bundle.code).expect("write dev mjs");
    fs::write(&rel_out, &rel_bundle.code).expect("write rel mjs");

    if let Some(orig_val) = eval_module_with_node(&entry_js) {
        let dev_val = eval_module_with_node(&dev_out).expect("node dev");
        let rel_val = eval_module_with_node(&rel_out).expect("node rel");

        assert_eq!(orig_val["wasmFile"], "app_bg.wasm");
        assert_eq!(dev_val["wasmFile"], hashed_wasm);
        assert_eq!(rel_val["wasmFile"], hashed_wasm);

        assert_eq!(dev_val["res"], orig_val["res"]);
        assert_eq!(rel_val["res"], orig_val["res"]);
        assert_eq!(dev_val["exportedCam"], orig_val["exportedCam"]);
        assert_eq!(rel_val["exportedCam"], orig_val["exportedCam"]);
        assert_eq!(rel_val["res"]["counterFlow"], serde_json::json!([10, 15, 15]));
        assert_eq!(rel_val["res"]["ns"]["before"], "idle");
        assert_eq!(rel_val["res"]["ns"]["after"], "active");
        assert_eq!(rel_val["res"]["sideEffects"], serde_json::json!(["side-effect-ran"]));
    }
}

#[test]
fn per_file_xxh64_hashing_keeps_wasm_hash_independent_from_js() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let src_dir = tmp.path().join("src");
    let (entry_js, wasm_path) = write_wasm_bindgen_fixture(&src_dir);

    let out_a = tmp.path().join("out_a");
    let mut opts_a = PackOptions::release(out_a.clone());
    opts_a.wasm_opt.sort_funcs = false;
    opts_a.wasm_opt.run_wasm_opt = false;
    opts_a.precompress = false;

    let input = BundleInput::single_wasm_bindgen(entry_js.clone(), wasm_path.clone());
    let res_a = pack_web_bundle(&input, &opts_a).expect("pack A");

    // Modify ONLY JS source; WASM bytes stay identical.
    let updated_js = format!(
        "{}\nexport const EXTRA_TAG = 'v2';\n",
        fs::read_to_string(&entry_js).expect("read entry")
    );
    fs::write(&entry_js, updated_js).expect("update entry");

    let out_b = tmp.path().join("out_b");
    let mut opts_b = opts_a.clone();
    opts_b.out_dir = out_b;
    let res_b = pack_web_bundle(&input, &opts_b).expect("pack B");

    assert_ne!(res_a.manifest.entry.hash, res_b.manifest.entry.hash);
    assert_ne!(res_a.manifest.entry.path, res_b.manifest.entry.path);
    assert_eq!(
        res_a.manifest.wasm.as_ref().map(|w| &w.hash),
        res_b.manifest.wasm.as_ref().map(|w| &w.hash),
        "editing JS must NOT invalidate the independent .wasm content hash"
    );
    assert_eq!(
        res_a.manifest.wasm.as_ref().map(|w| &w.path),
        res_b.manifest.wasm.as_ref().map(|w| &w.path),
    );
    assert_eq!(res_a.manifest.entry.hash.len(), 12);
    assert_eq!(
        res_a.manifest.wasm.as_ref().expect("wasm").hash.len(),
        12
    );
}

#[test]
fn brotli_q11_and_gzip_l9_round_trip_bit_for_bit() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let src_dir = tmp.path().join("src");
    let (entry_js, wasm_path) = write_wasm_bindgen_fixture(&src_dir);
    let out_dir = tmp.path().join("dist");

    let mut opts = PackOptions::release(out_dir.clone());
    opts.wasm_opt.sort_funcs = false;
    opts.wasm_opt.run_wasm_opt = false;

    let input = BundleInput::single_wasm_bindgen(entry_js, wasm_path);
    let packed = pack_web_bundle(&input, &opts).expect("pack release");

    for (_, rec) in packed.manifest.code_records() {
        let raw_path = out_dir.join(&rec.path);
        let br_path = out_dir.join(format!("{}.br", rec.path));
        let gz_path = out_dir.join(format!("{}.gz", rec.path));

        let raw = fs::read(&raw_path).expect("read raw");
        let br = fs::read(&br_path).expect("read br");
        let gz = fs::read(&gz_path).expect("read gz");

        assert_eq!(rec.raw_bytes, raw.len() as u64);
        assert_eq!(rec.br_bytes, Some(br.len() as u64));
        assert_eq!(rec.gz_bytes, Some(gz.len() as u64));

        // Round-trip brotli q11 decompression.
        let mut br_decoded = Vec::new();
        BrotliDecompressor::new(br.as_slice(), 4096)
            .read_to_end(&mut br_decoded)
            .expect("brotli decompress");
        assert_eq!(br_decoded, raw, "brotli round-trip mismatch for {}", rec.path);

        // Round-trip gzip level 9 decompression.
        let mut gz_decoded = Vec::new();
        GzDecoder::new(gz.as_slice())
            .read_to_end(&mut gz_decoded)
            .expect("gzip decompress");
        assert_eq!(gz_decoded, raw, "gzip round-trip mismatch for {}", rec.path);
    }

    assert!(!out_dir.join("assets/snippets").exists());
    assert!(out_dir.join("assets.manifest.json").is_file());
}

#[test]
fn manifest_json_round_trip_preload_tags_multi_chunk_and_budget() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let src_dir = tmp.path().join("src");
    let (entry_js, wasm_path) = write_wasm_bindgen_fixture(&src_dir);
    let chunk_js = src_dir.join("worker_chunk.js");
    fs::write(&chunk_js, "export const WORKER = 'ready';\n").expect("write chunk");
    let css_file = src_dir.join("app.css");
    fs::write(&css_file, "body { margin: 0; padding: 0; }\n").expect("write css");

    let out_dir = tmp.path().join("dist");
    let mut opts = PackOptions::release(out_dir.clone());
    opts.wasm_opt.sort_funcs = false;
    opts.wasm_opt.run_wasm_opt = false;
    opts.brotli_budget_bytes = Some(10); // intentionally tiny
    opts.strict_budget = true;

    let input = BundleInput {
        entries: vec![entry_js.clone()],
        chunks: vec![chunk_js.clone()],
        wasm: Some(wasm_path.clone()),
        extra_assets: vec![ExtraAssetInput {
            logical_path: "styles/app.css".into(),
            source_path: css_file.clone(),
        }],
        fonts: Vec::new(),
        images: Vec::new(),
    };
    let err = pack_web_bundle(&input, &opts).expect_err("must enforce strict brotli budget");
    assert!(matches!(err, PackError::Budget(_)), "expected Budget error, got {err}");

    // Soft budget warns instead of failing.
    opts.strict_budget = false;
    let packed = pack_web_bundle(&input, &opts).expect("soft budget packs");
    assert_eq!(packed.warnings.len(), 1);
    assert!(packed.warnings[0].contains("exceeds budget"));

    let manifest_raw =
        fs::read_to_string(out_dir.join("assets.manifest.json")).expect("read manifest");
    let parsed = decode_asset_manifest(&manifest_raw).expect("parse manifest");
    assert_eq!(parsed, packed.manifest);
    assert_eq!(parsed.schema_version, ASSET_MANIFEST_SCHEMA_VERSION);
    assert_eq!(parsed.chunks.len(), 1);
    assert!(parsed.assets.contains_key("styles/app.css"));
    assert!(
        parsed
            .entry
            .integrity
            .as_deref()
            .is_some_and(|s| s.starts_with("sha384-"))
    );

    let root_preloads = parsed.head_preload_tags("");
    assert!(root_preloads.contains("<link rel=\"modulepreload\" href=\"/assets/app."));
    assert!(root_preloads.contains("<link rel=\"modulepreload\" href=\"/assets/worker_chunk."));
    assert!(root_preloads.contains("as=\"fetch\""));
    assert!(root_preloads.contains("integrity=\"sha384-"));

    let sub_preloads = parsed.head_preload_tags("/nv");
    assert!(sub_preloads.contains("href=\"/nv/assets/app."));

    let rel_script = parsed.entry_script_tag("./");
    assert!(rel_script.starts_with("<script type=\"module\" src=\"./assets/app."));
    assert!(rel_script.contains("integrity=\"sha384-"));

    let table = packed.format_size_table(Some(1024 * 512));
    assert!(table.contains("Total (JS+WASM)"));
    assert!(table.contains("Brotli budget:"));
    assert!(table.contains("[PASS]"));
}

#[test]
fn standalone_html_rewriting_updates_pkg_specifiers_and_is_idempotent() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let src_dir = tmp.path().join("src");
    let (entry_js, wasm_path) = write_wasm_bindgen_fixture(&src_dir);
    let out_dir = tmp.path().join("dist");
    let mut opts = PackOptions::release(out_dir);
    opts.wasm_opt.sort_funcs = false;
    opts.wasm_opt.run_wasm_opt = false;
    opts.precompress = false;
    let packed = pack_web_bundle(&BundleInput::single_wasm_bindgen(entry_js, wasm_path), &opts)
        .expect("pack");

    let html = r#"<!doctype html>
<html>
<head>
  <title>Demo</title>
</head>
<body>
  <script type="module">
    import init from "./pkg/app.js";
    init();
  </script>
</body>
</html>
"#;
    let rewritten = rewrite_standalone_html(html, "app", &packed.manifest, "./");
    let entry_url = packed.manifest.entry_url("./");
    assert!(rewritten.contains(&format!("import init from \"{entry_url}\";")));
    assert!(rewritten.contains(&format!("<link rel=\"modulepreload\" href=\"{entry_url}\"")));
    assert!(rewritten.contains("as=\"fetch\""));
    assert!(!rewritten.contains("./pkg/app.js"));

    // Idempotent on second call.
    let rewritten_twice = rewrite_standalone_html(&rewritten, "app", &packed.manifest, "./");
    assert_eq!(rewritten_twice, rewritten);

    // Works on standalone JS files (e.g. MV3 extension popup.js).
    let popup_js = "import init from './pkg/app.js';\ninit();\n";
    let popup_rewritten = rewrite_pkg_entry_specifiers(popup_js, "app", &entry_url);
    assert_eq!(popup_rewritten, format!("import init from '{entry_url}';\ninit();\n"));
}

/// An exported function of several instructions, a small exported one and an unused one.
fn three_functions() -> Vec<u8> {
    use wasm_encoder::{
        CodeSection, ExportKind, ExportSection, Function, FunctionSection, Instruction as I,
        Module, TypeSection, ValType,
    };
    let mut types = TypeSection::new();
    types.ty().function([ValType::I32], [ValType::I32]);
    types.ty().function([], [ValType::I32]);
    let mut funcs = FunctionSection::new();
    funcs.function(0).function(1).function(1);
    let mut exports = ExportSection::new();
    exports.export("big", ExportKind::Func, 0).export("tiny", ExportKind::Func, 1);
    let mut code = CodeSection::new();
    for body in [
        &[I::LocalGet(0), I::I32Const(1), I::I32Add, I::I32Const(2), I::I32Mul, I::End][..],
        &[I::I32Const(7), I::End],
        &[I::I32Const(99), I::End],
    ] {
        let mut function = Function::new([]);
        for op in body {
            function.instruction(op);
        }
        code.function(&function);
    }
    let mut module = Module::new();
    module.section(&types).section(&funcs).section(&exports).section(&code);
    module.finish()
}

#[test]
fn wasm_opt_pipeline_runs_when_installed() {
    let has_wasm_opt =
        Command::new("wasm-opt").arg("--version").output().is_ok_and(|o| o.status.success());
    if !has_wasm_opt {
        return;
    }

    let tmp = tempfile::tempdir().expect("tempdir");
    let raw_wasm = tmp.path().join("sample.wasm");
    let opt_wasm = tmp.path().join("sample.opt.wasm");
    fs::write(&raw_wasm, three_functions()).expect("write wasm");

    let report = optimize_wasm(
        &raw_wasm,
        &opt_wasm,
        &WasmOptOptions {
            strict_tools: true,
            ..Default::default()
        },
    )
    .expect("optimize_wasm");
    assert_eq!(report.sorted_funcs, Some(3));
    assert!(report.wasm_opt_applied);
    assert!(report.warnings.is_empty());
    assert!(report.output_bytes > 0);
}
