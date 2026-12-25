//! Regression tests for `nativeview-web-pack` covering:
//! - Entry root binding alpha-renaming against browser-global shadowing & TDZ in live Node ESM.
//! - Scoped `WasmUrlRewriter` preserving plain object keys and string literals.
//! - ESM `export *` local precedence, diamond deduplication, and conflicting-binding semantics.
//! - Bundler edge-case guards: direct `eval()`, dotted extensionless imports, non-relative
//!   dependency re-exports, unresolved local exports, and snippet relative URL/dynamic import.
//! - HTML rewriting for nested `../pkg/` paths, `?query`/`#hash`, dangling `.wasm` preloads,
//!   per-URL idempotent injection, and `<!doctype>` placement.
//! - Baseline Rust WASM feature flags on stripped `.wasm` binaries in `wasm-opt`.
#![cfg(test)]

use std::fs;
use std::path::Path;
use std::process::Command;

use nativeview_web_delivery::boot_plan::{SpeculationPolicy, WebBootPlan};
use nativeview_web_pack::html::{
    rewrite_pkg_entry_specifiers, rewrite_standalone_html, rewrite_standalone_html_with_plan,
};
use nativeview_web_pack::js_bundle::{JsBundleOptions, WasmUrlRewrite, bundle_esm_entry};
use nativeview_web_delivery::manifest::{AssetManifest, AssetRecord};
use nativeview_web_pack::wasm_opt::{WasmOptOptions, optimize_wasm};

fn run_node_json(script: &str) -> Option<serde_json::Value> {
    let output = match Command::new("node")
        .args(["--input-type=module", "-e", script])
        .output()
    {
        Ok(out) => out,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return None,
        Err(err) => {
            assert!(
                err.kind() == std::io::ErrorKind::NotFound,
                "failed to spawn node: {err}"
            );
            return None;
        }
    };
    assert!(
        output.status.success(),
        "node execution failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    let stdout = String::from_utf8(output.stdout).expect("utf8 stdout");
    Some(serde_json::from_str(stdout.trim()).expect("valid JSON from node"))
}

#[test]
fn entry_root_alpha_renaming_prevents_global_shadowing_and_tdz_in_node() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let sn = tmp.path().join("snippets/nv-dom-1234");
    fs::create_dir_all(&sn).expect("mkdir snippet");

    // Inlined snippet uses global `URL` and `Event` at top-level AND inside functions.
    // If entry's `export class URL {}` / `export class Event {}` were not alpha-renamed,
    // top-level evaluation of this snippet would throw TDZ ReferenceError and function calls
    // would construct the shadowed entry classes instead of browser/Node globals.
    fs::write(
        sn.join("inline0.js"),
        r#"
const topUrl = new URL("https://example.com/top?a=1");
const topEventType = typeof Event;
export function snippetInfo() {
  const fnUrl = new URL("https://example.com/fn");
  const ev = new Event("nv-ping");
  return {
    topHref: topUrl.href,
    topEventType,
    fnHref: fnUrl.href,
    evType: ev.type,
    isGlobalUrl: fnUrl instanceof globalThis.URL,
    isGlobalEvent: ev instanceof globalThis.Event,
  };
}
"#,
    )
    .expect("write snippet");

    let entry_js = tmp.path().join("app.js");
    fs::write(
        &entry_js,
        r#"
import { snippetInfo } from "./snippets/nv-dom-1234/inline0.js";

export class URL {
  constructor(tag) { this.customUrl = tag; }
}

export class Event {
  constructor(tag) { this.customEvent = tag; }
}

export function checkSnippet() {
  return snippetInfo();
}

export default function init() {
  return {
    customUrl: new URL("entry-url").customUrl,
    customEvent: new Event("entry-ev").customEvent,
  };
}
"#,
    )
    .expect("write entry");

    for minify in [false, true] {
        let bundled = bundle_esm_entry(
            &entry_js,
            &JsBundleOptions {
                minify,
                wasm_rewrite: None,
                ..Default::default()
            },
        )
        .expect("bundle entry with colliding global class names");
        assert_eq!(bundled.inlined_modules, 1);

        let isolated = tmp.path().join(if minify { "rel.mjs" } else { "dev.mjs" });
        fs::write(&isolated, &bundled.code).expect("write bundled mjs");

        let url = format!("file://{}", isolated.display());
        let script = format!(
            r#"import init, {{ URL as EntryURL, Event as EntryEvent, checkSnippet }} from {url:?};
const s = checkSnippet();
const d = init();
const u = new EntryURL("pub-u");
const e = new EntryEvent("pub-e");
console.log(JSON.stringify({{ s, d, pubU: u.customUrl, pubE: e.customEvent }}));
"#
        );
        if let Some(val) = run_node_json(&script) {
            assert_eq!(val["s"]["topHref"], "https://example.com/top?a=1");
            assert_eq!(val["s"]["topEventType"], "function");
            assert_eq!(val["s"]["fnHref"], "https://example.com/fn");
            assert_eq!(val["s"]["evType"], "nv-ping");
            assert_eq!(val["s"]["isGlobalUrl"], true);
            assert_eq!(val["s"]["isGlobalEvent"], true);
            assert_eq!(val["d"]["customUrl"], "entry-url");
            assert_eq!(val["d"]["customEvent"], "entry-ev");
            assert_eq!(val["pubU"], "pub-u");
            assert_eq!(val["pubE"], "pub-e");
        }
    }
}

#[test]
fn wasm_url_rewriter_only_rewrites_new_url_import_meta_url() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let entry_js = tmp.path().join("app.js");
    fs::write(
        &entry_js,
        r#"
export const meta = {
  "app_bg.wasm": "keep",
  raw: "app_bg.wasm",
  rel: "./app_bg.wasm",
  otherBase: new URL("app_bg.wasm", "https://example.com/").pathname,
};
export function wasmUrls() {
  return [
    new URL("app_bg.wasm", import.meta.url).pathname.split("/").pop(),
    new URL("./app_bg.wasm", import.meta.url).pathname.split("/").pop(),
  ];
}
"#,
    )
    .expect("write entry");

    let bundled = bundle_esm_entry(
        &entry_js,
        &JsBundleOptions {
            minify: false,
            wasm_rewrite: Some(WasmUrlRewrite {
                from_filename: "app_bg.wasm".into(),
                to_url: "app.1234567890ab.wasm".into(),
            }),
            ..Default::default()
        },
    )
    .expect("bundle");

    assert_eq!(bundled.wasm_urls_rewritten, 2);

    let out_mjs = tmp.path().join("out.mjs");
    fs::write(&out_mjs, &bundled.code).expect("write out.mjs");
    let url = format!("file://{}", out_mjs.display());
    let script = format!(
        r#"import {{ meta, wasmUrls }} from {url:?};
console.log(JSON.stringify({{ meta, urls: wasmUrls() }}));
"#
    );
    if let Some(val) = run_node_json(&script) {
        assert_eq!(val["meta"]["app_bg.wasm"], "keep");
        assert_eq!(val["meta"]["raw"], "app_bg.wasm");
        assert_eq!(val["meta"]["rel"], "./app_bg.wasm");
        assert_eq!(val["meta"]["otherBase"], "/app_bg.wasm");
        assert_eq!(
            val["urls"],
            serde_json::json!(["app.1234567890ab.wasm", "app.1234567890ab.wasm"])
        );
    }
}

#[test]
fn export_star_local_precedence_diamond_and_conflict_semantics() {
    let tmp = tempfile::tempdir().expect("tempdir");

    fs::write(
        tmp.path().join("leaf.js"),
        "export const DIAMOND = 'leaf';\nexport const OVERRIDDEN = 'from-leaf';\n",
    )
    .expect("write leaf");
    fs::write(
        tmp.path().join("a.js"),
        "export * from './leaf.js';\nexport const DUP = 'from-a';\nexport const ONLY_A = 'a';\nexport default 'a-def';\n",
    )
    .expect("write a");
    fs::write(
        tmp.path().join("b.js"),
        "export * from './leaf.js';\nexport const DUP = 'from-b';\nexport const ONLY_B = 'b';\nexport default 'b-def';\n",
    )
    .expect("write b");

    // Entry puts `export *` BEFORE local `export const OVERRIDDEN` to test order independence,
    // combines diamond `DIAMOND` (same binding -> unambiguous), and conflicting `DUP` (omitted).
    let entry_js = tmp.path().join("entry.js");
    fs::write(
        &entry_js,
        r#"
export * from "./a.js";
export * from "./b.js";
export const OVERRIDDEN = "from-entry";
"#,
    )
    .expect("write entry");

    let bundled = bundle_esm_entry(
        &entry_js,
        &JsBundleOptions {
            minify: false,
            wasm_rewrite: None,
            ..Default::default()
        },
    )
    .expect("bundle export* precedence & conflicts");

    let out_mjs = tmp.path().join("bundled.mjs");
    fs::write(&out_mjs, &bundled.code).expect("write bundled");

    let orig_url = format!("file://{}", entry_js.display());
    let bund_url = format!("file://{}", out_mjs.display());
    let script = format!(
        r#"import * as orig from {orig_url:?};
import * as bund from {bund_url:?};
console.log(JSON.stringify({{
  origKeys: Object.keys(orig).sort(),
  bundKeys: Object.keys(bund).sort(),
  origVals: {{ DIAMOND: orig.DIAMOND, OVERRIDDEN: orig.OVERRIDDEN, ONLY_A: orig.ONLY_A, ONLY_B: orig.ONLY_B }},
  bundVals: {{ DIAMOND: bund.DIAMOND, OVERRIDDEN: bund.OVERRIDDEN, ONLY_A: bund.ONLY_A, ONLY_B: bund.ONLY_B }},
}}));
"#
    );
    if let Some(val) = run_node_json(&script) {
        assert_eq!(val["origKeys"], val["bundKeys"]);
        assert_eq!(
            val["bundKeys"],
            serde_json::json!(["DIAMOND", "ONLY_A", "ONLY_B", "OVERRIDDEN"])
        );
        assert_eq!(val["origVals"], val["bundVals"]);
        assert_eq!(val["bundVals"]["OVERRIDDEN"], "from-entry");
        assert_eq!(val["bundVals"]["DIAMOND"], "leaf");
    }

    // Importing a conflicting `export *` binding from a dependency barrel MUST fail loudly.
    fs::write(
        tmp.path().join("barrel.js"),
        "export * from './a.js';\nexport * from './b.js';\n",
    )
    .expect("write barrel");
    let bad_entry = tmp.path().join("bad_import.js");
    fs::write(&bad_entry, "import { DUP } from './barrel.js';\nexport const x = DUP;\n")
        .expect("write bad entry");
    let err = bundle_esm_entry(&bad_entry, &JsBundleOptions::default())
        .expect_err("importing ambiguous export* binding must fail");
    assert!(err.contains("ambiguous"), "expected ambiguous error, got: {err}");
}

#[test]
fn bundler_guards_eval_dotted_paths_non_relative_dep_reexports_and_snippet_refs() {
    let tmp = tempfile::tempdir().expect("tempdir");

    // 1. Direct `eval()` rejected (top-level and nested), indirect `(0, eval)` allowed.
    let eval_top = tmp.path().join("eval_top.js");
    fs::write(&eval_top, "const secret = 1; export const v = eval('secret');\n").expect("write");
    let err = bundle_esm_entry(&eval_top, &JsBundleOptions::default())
        .expect_err("direct top-level eval must fail");
    assert!(err.contains("eval"), "got: {err}");

    let eval_nested = tmp.path().join("eval_nested.js");
    fs::write(&eval_nested, "const secret = 1; export function f() { return eval('secret'); }\n")
        .expect("write");
    let err = bundle_esm_entry(&eval_nested, &JsBundleOptions::default())
        .expect_err("direct nested eval must fail");
    assert!(err.contains("eval"), "got: {err}");

    let indirect_eval = tmp.path().join("indirect_eval.js");
    fs::write(&indirect_eval, "export const v = (0, eval)('1 + 1');\n").expect("write");
    bundle_esm_entry(&indirect_eval, &JsBundleOptions::default())
        .expect("indirect eval should be allowed");

    // 2. Dotted extensionless import `./foo.generated` resolves `foo.generated.js`, NOT `foo.js`.
    fs::write(tmp.path().join("foo.js"), "export const SRC = 'wrong-foo';\n").expect("write");
    fs::write(tmp.path().join("foo.generated.js"), "export const SRC = 'right-generated';\n")
        .expect("write");
    let dotted_entry = tmp.path().join("dotted.js");
    fs::write(
        &dotted_entry,
        "import { SRC } from './foo.generated';\nexport const out = SRC;\n",
    )
    .expect("write");
    let dotted = bundle_esm_entry(&dotted_entry, &JsBundleOptions::default()).expect("dotted");
    assert!(dotted.code.contains("right-generated"), "got: {}", dotted.code);
    assert!(!dotted.code.contains("wrong-foo"), "got: {}", dotted.code);

    // 3. Dependency non-relative re-exports (`export { x } from "ext"` and `export * from "ext"`) rejected.
    fs::write(tmp.path().join("dep_reexp.js"), "export { a } from 'some-pkg';\n").expect("write");
    let entry_dep_reexp = tmp.path().join("entry_dep_reexp.js");
    fs::write(&entry_dep_reexp, "import './dep_reexp.js';\nexport const ok = 1;\n").expect("write");
    let err = bundle_esm_entry(&entry_dep_reexp, &JsBundleOptions::default())
        .expect_err("dep non-relative ExportFromDeclaration must fail");
    assert!(err.contains("non-relative"), "got: {err}");

    fs::write(tmp.path().join("dep_star.js"), "export * from 'some-pkg';\n").expect("write");
    let entry_dep_star = tmp.path().join("entry_dep_star.js");
    fs::write(&entry_dep_star, "import './dep_star.js';\nexport const ok = 1;\n").expect("write");
    let err = bundle_esm_entry(&entry_dep_star, &JsBundleOptions::default())
        .expect_err("dep non-relative ExportAllDeclaration must fail");
    assert!(err.contains("non-relative"), "got: {err}");

    // 4. Unresolved local export returns error instead of silently succeeding.
    let unresolved = tmp.path().join("unresolved.js");
    fs::write(&unresolved, "export { doesNotExist };\n").expect("write");
    let err = bundle_esm_entry(&unresolved, &JsBundleOptions::default())
        .expect_err("unresolved local export must fail");
    assert!(err.contains("unresolved"), "got: {err}");

    // 5. Non-WASM relative `new URL('./...', import.meta.url)` in a flattened snippet rejected.
    fs::write(
        tmp.path().join("sn_url.js"),
        "export function worker() { return new URL('./worklet.js', import.meta.url); }\n",
    )
    .expect("write");
    let entry_sn_url = tmp.path().join("entry_sn_url.js");
    fs::write(&entry_sn_url, "import { worker } from './sn_url.js';\nexport { worker };\n")
        .expect("write");
    let err = bundle_esm_entry(&entry_sn_url, &JsBundleOptions::default())
        .expect_err("relative new URL in flattened snippet must fail");
    assert!(err.contains("worklet.js"), "got: {err}");

    // 6. Relative dynamic `import('./...')` in a flattened snippet rejected.
    fs::write(
        tmp.path().join("sn_dyn.js"),
        "export function load() { return import('./lazy.js'); }\n",
    )
    .expect("write");
    let entry_sn_dyn = tmp.path().join("entry_sn_dyn.js");
    fs::write(&entry_sn_dyn, "import { load } from './sn_dyn.js';\nexport { load };\n")
        .expect("write");
    let err = bundle_esm_entry(&entry_sn_dyn, &JsBundleOptions::default())
        .expect_err("relative dynamic import in flattened snippet must fail");
    assert!(err.contains("lazy.js"), "got: {err}");

    // 7. Absolute/non-relative URLs and dynamic imports inside snippets remain allowed.
    fs::write(
        tmp.path().join("sn_abs.js"),
        "export const u = new URL('https://example.com/a.js', import.meta.url);\nexport function load() { return import('https://cdn.example.com/a.js'); }\n",
    )
    .expect("write");
    let entry_sn_abs = tmp.path().join("entry_sn_abs.js");
    fs::write(&entry_sn_abs, "import { u, load } from './sn_abs.js';\nexport { u, load };\n")
        .expect("write");
    bundle_esm_entry(&entry_sn_abs, &JsBundleOptions::default())
        .expect("absolute URLs in snippets must be allowed");

    // 8. Entry non-relative imports preserve external import name while alpha-renaming local binding.
    let ext_entry = tmp.path().join("ext_entry.js");
    fs::write(
        &ext_entry,
        "import { URL } from 'node:url';\nexport const make = (s) => new URL(s);\n",
    )
    .expect("write");
    let ext_bundled = bundle_esm_entry(
        &ext_entry,
        &JsBundleOptions {
            minify: false,
            wasm_rewrite: None,
            ..Default::default()
        },
    )
    .expect("entry external import");
    assert!(
        ext_bundled.code.contains("URL as __nv_e_URL"),
        "expected external import specifier to keep external name and alpha-rename local:\n{}",
        ext_bundled.code
    );
}

fn sample_manifest_with_chunk() -> AssetManifest {
    AssetManifest {
        chunks: vec![AssetRecord {
            path: "assets/worker.bbbbbbbbbbbb.js".into(),
            hash: "bbbbbbbbbbbb".into(),
            raw_bytes: 500,
            gz_bytes: None,
            br_bytes: None,
            integrity: Some("sha384-chunk".into()),
        }],
        wasm: Some(AssetRecord {
            path: "assets/app.cccccccccccc.wasm".into(),
            hash: "cccccccccccc".into(),
            raw_bytes: 2000,
            gz_bytes: None,
            br_bytes: None,
            integrity: Some("sha384-wasm".into()),
        }),
        ..AssetManifest::new(AssetRecord {
            path: "assets/app.aaaaaaaaaaaa.js".into(),
            hash: "aaaaaaaaaaaa".into(),
            raw_bytes: 1000,
            gz_bytes: None,
            br_bytes: None,
            integrity: Some("sha384-entry".into()),
        })
    }
}

#[test]
fn html_rewriting_handles_nested_paths_query_hash_dangling_wasm_per_url_and_doctype() {
    let manifest = sample_manifest_with_chunk();

    // 1. Arbitrary relative prefixes + ?query / #hash suffixes.
    let js_variants = r#"
import a from "../pkg/app.js";
import b from '../../pkg/app.js?v=1#boot';
import c from "pkg/app.js?t=99";
import d from '/pkg/app.js#hash';
import e from "./pkg/app.js?x=1&y=2";
import keep from "./notpkg/app.js";
"#;
    let rewritten_js = rewrite_pkg_entry_specifiers(js_variants, "app", "../assets/app.aaaaaaaaaaaa.js");
    assert_eq!(rewritten_js.matches("../assets/app.aaaaaaaaaaaa.js").count(), 5);
    assert!(rewritten_js.contains("./notpkg/app.js"));
    assert!(!rewritten_js.contains("/pkg/app.js"));
    assert!(!rewritten_js.contains("\"pkg/app.js"));

    // 2. Existing entry modulepreload + dangling `.wasm` preload -> rewrites `.wasm` preload,
    //    skips already-present entry & wasm preloads, and still injects missing chunk preload!
    let nested_html = r#"<!doctype html>
<html>
<head>
  <link rel="modulepreload" href="../../pkg/app.js?v=1">
  <link rel="preload" href="../../pkg/app_bg.wasm?v=1" as="fetch" crossorigin>
</head>
<body>
  <script type="module">import init from "../../pkg/app.js?v=1"; init();</script>
</body>
</html>
"#;
    let out = rewrite_standalone_html(nested_html, "app", &manifest, "../../");
    assert!(!out.contains("pkg/app.js"), "unhashed JS leaked:\n{out}");
    assert!(!out.contains("pkg/app_bg.wasm"), "dangling unhashed wasm preload:\n{out}");
    assert_eq!(
        out.matches("href=\"../../assets/app.aaaaaaaaaaaa.js\"").count(),
        1,
        "must not duplicate existing entry modulepreload:\n{out}"
    );
    assert_eq!(
        out.matches("href=\"../../assets/app.cccccccccccc.wasm\"").count(),
        1,
        "must rewrite existing wasm preload without duplicating:\n{out}"
    );
    assert_eq!(
        out.matches("href=\"../../assets/worker.bbbbbbbbbbbb.js\"").count(),
        1,
        "must still inject missing chunk preload even when entry_url was present:\n{out}"
    );
    assert_eq!(rewrite_standalone_html(&out, "app", &manifest, "../../"), out);

    // 3. Special characters in base_prefix are escaped cleanly and remain idempotent.
    let amp_html = "<!doctype html><html><head></head><body></body></html>";
    let amp_out = rewrite_standalone_html(amp_html, "app", &manifest, "/a&b");
    assert!(amp_out.contains("href=\"/a&amp;b/assets/app.aaaaaaaaaaaa.js\""));
    assert_eq!(rewrite_standalone_html(&amp_out, "app", &manifest, "/a&b"), amp_out);

    // 4. Missing `</head>` never prepends `<link>` before `<!doctype html>`.
    let no_head = "<!doctype html>\n<html lang=\"en\">\n<body><script type=\"module\" src=\"./pkg/app.js\"></script></body>\n</html>\n";
    let no_head_out = rewrite_standalone_html(no_head, "app", &manifest, "./");
    assert!(
        no_head_out.starts_with("<!doctype html>"),
        "must keep <!doctype html> first:\n{no_head_out}"
    );
    assert!(no_head_out.contains("<link rel=\"modulepreload\""));
    assert!(no_head_out.contains("<link rel=\"preload\""));
    assert_eq!(rewrite_standalone_html(&no_head_out, "app", &manifest, "./"), no_head_out);

    let doctype_only = "<!DOCTYPE html>\n<body>hi</body>\n";
    let doctype_only_out = rewrite_standalone_html(doctype_only, "app", &manifest, "./");
    assert!(
        doctype_only_out.starts_with("<!DOCTYPE html>"),
        "must keep <!DOCTYPE html> first:\n{doctype_only_out}"
    );
    assert!(doctype_only_out.contains("<link rel=\"modulepreload\""));
    assert_eq!(
        rewrite_standalone_html(&doctype_only_out, "app", &manifest, "./"),
        doctype_only_out
    );

    // 5. `rewrite_standalone_html_with_plan` injects preconnect + speculationrules idempotently
    //    and respects `SpeculationPolicy::Disabled`.
    let plan = WebBootPlan::from_manifest(&manifest, "./")
        .with_preconnect_url("wss://sync.example.com:443/ws", None);
    let plan_out = rewrite_standalone_html_with_plan(amp_html, "app", &plan);
    assert!(plan_out.contains("<link rel=\"preconnect\" href=\"https://sync.example.com\" crossorigin>"));
    assert_eq!(plan_out.matches("type=\"speculationrules\"").count(), 1);
    assert_eq!(rewrite_standalone_html_with_plan(&plan_out, "app", &plan), plan_out);

    let disabled_plan = plan.with_speculation(SpeculationPolicy::Disabled);
    let disabled_out = rewrite_standalone_html_with_plan(amp_html, "app", &disabled_plan);
    assert!(!disabled_out.contains("speculationrules"));
    assert!(!disabled_out.contains("data-nv-early"));

    // 6. `<script data-nv-early>` injects idempotently and auto-registers preconnect origins.
    let early_plan = WebBootPlan::from_manifest(&manifest, "./")
        .with_early_rpc_query("https://rpc.example.com", "/rpc", "demo.v1.Health/Ping", "GCo");
    let early_out = rewrite_standalone_html_with_plan(amp_html, "app", &early_plan);
    assert_eq!(early_out.matches("<script data-nv-early>").count(), 1);
    assert!(early_out.contains("<link rel=\"preconnect\" href=\"https://rpc.example.com\" crossorigin>"));
    assert_eq!(
        rewrite_standalone_html_with_plan(&early_out, "app", &early_plan),
        early_out
    );
}

/// Uses bulk-memory (`memory.fill`), sign-ext (`i32.extend8_s`), nontrapping-float-to-int
/// (`i32.trunc_sat_f32_s`), mutable-globals and reference-types (`ref.null func`) without a
/// `target_features` custom section.
fn baseline_feature_module() -> Vec<u8> {
    use wasm_encoder::{
        CodeSection, ConstExpr, ExportKind, ExportSection, Function, FunctionSection,
        GlobalSection, GlobalType, HeapType, Instruction as I, MemorySection, MemoryType, Module,
        TypeSection, ValType,
    };
    let mut types = TypeSection::new();
    types.ty().function([ValType::F32], [ValType::I32]);
    let mut funcs = FunctionSection::new();
    funcs.function(0);
    let mut memories = MemorySection::new();
    memories.memory(MemoryType {
        minimum: 1,
        maximum: None,
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    let mut globals = GlobalSection::new();
    globals.global(
        GlobalType { val_type: ValType::I32, mutable: true, shared: false },
        &ConstExpr::i32_const(1),
    );
    let mut exports = ExportSection::new();
    exports.export("g", ExportKind::Global, 0).export("f", ExportKind::Func, 0);
    let mut body = Function::new([]);
    for op in [
        I::I32Const(0),
        I::I32Const(0),
        I::I32Const(16),
        I::MemoryFill(0),
        I::RefNull(HeapType::FUNC),
        I::Drop,
        I::LocalGet(0),
        I::I32TruncSatF32S,
        I::I32Extend8S,
        I::End,
    ] {
        body.instruction(&op);
    }
    let mut code = CodeSection::new();
    code.function(&body);
    let mut module = Module::new();
    module
        .section(&types)
        .section(&funcs)
        .section(&memories)
        .section(&globals)
        .section(&exports)
        .section(&code);
    module.finish()
}

#[test]
fn wasm_opt_handles_stripped_binary_with_rust_baseline_features() {
    let has_wasm_opt =
        Command::new("wasm-opt").arg("--version").output().is_ok_and(|o| o.status.success());
    if !has_wasm_opt {
        return;
    }

    let tmp = tempfile::tempdir().expect("tempdir");
    let raw_wasm = tmp.path().join("features.wasm");
    let opt_wasm = tmp.path().join("features.opt.wasm");

    fs::write(&raw_wasm, baseline_feature_module()).expect("write wasm");

    let report = optimize_wasm(
        &raw_wasm,
        &opt_wasm,
        &WasmOptOptions {
            strict_tools: true,
            ..Default::default()
        },
    )
    .expect("wasm-opt must succeed on stripped binary using Rust baseline features");
    assert!(report.wasm_opt_applied);
    assert!(Path::new(&opt_wasm).is_file());
}
