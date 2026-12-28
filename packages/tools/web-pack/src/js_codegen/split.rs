//! Dynamic ESM split-chunk packing and unified `document.__nvHost.loadChunk` loader for
//! `rustc-codegen-js` (`-Cllvm-args=js-split-prefix=__nv_split_`).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_web_delivery::manifest::{AssetRecord, JsFallbackAssets};
use oxc::allocator::Allocator;
use oxc::minifier::{CompressOptions, MangleOptions, Minifier, MinifierOptions};
use oxc::parser::Parser;
use oxc::span::SourceType;
use oxc_codegen::{Codegen, CodegenOptions};
use serde::Deserialize;

use crate::PackError;
use crate::cache::{BuildCache, CacheStats};

use super::{RUNTIME_SHIM_PARTS, pack_js_fallback_from_compiled, write_hashed_js_asset};

/// Manifest emitted beside the primary output by `rustc-codegen-js` when
/// `-Cllvm-args=js-split-prefix=<prefix>` partitions one or more lazy chunks.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct JsSplitManifest {
    /// Sibling filename used in chunk `import ... from "./<primary>"` specifiers.
    pub primary: String,
    /// Module specifier used in `import { __rt } from "<shim>"` (usually `"./shim.js"`).
    pub shim: String,
    /// Optional shared chunk filename (`"shared.js"`) holding items shared by `>= 2` lazy chunks.
    #[serde(default)]
    pub shared: Option<String>,
    /// Lazy split chunks keyed by `chunk_id` -> sibling filename (`"chunk_<id>.js"`).
    #[serde(default)]
    pub chunks: BTreeMap<String, String>,
}

/// Locates `<stem>.split-manifest.json` beside `compiled_primary_path`, falling back to Cargo's
/// `deps/<stem>-*.split-manifest.json` and `build/<pkg>/<hash>/out/<stem>.split-manifest.json`
/// layouts (since Cargo hardlinks only the primary `.wasm` artifact out of its build subdir).
pub fn find_split_manifest(compiled_primary_path: &Path) -> Option<(PathBuf, JsSplitManifest)> {
    let stem = compiled_primary_path.file_stem()?.to_str()?;
    let direct = compiled_primary_path.with_file_name(format!("{stem}.split-manifest.json"));
    if let Ok(raw) = fs::read_to_string(&direct)
        && let Ok(manifest) = serde_json::from_str::<JsSplitManifest>(&raw)
    {
        return Some((direct, manifest));
    }

    let parent = compiled_primary_path.parent()?;
    let primary_len = fs::metadata(compiled_primary_path).ok()?.len();
    let mut best: Option<(std::time::SystemTime, PathBuf, JsSplitManifest)> = None;
    let mut consider = |manifest_path: PathBuf, companion_wasm: PathBuf| {
        if fs::metadata(&companion_wasm).ok().map(|m| m.len()) != Some(primary_len) {
            return;
        }
        let Ok(raw) = fs::read_to_string(&manifest_path) else { return };
        let Ok(manifest) = serde_json::from_str::<JsSplitManifest>(&raw) else { return };
        let mtime = fs::metadata(&manifest_path)
            .and_then(|m| m.modified())
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        if best.as_ref().is_none_or(|(prev, _, _)| mtime >= *prev) {
            best = Some((mtime, manifest_path, manifest));
        }
    };

    let deps_dir = parent.join("deps");
    if deps_dir.is_dir() {
        let prefix = format!("{stem}-");
        if let Ok(entries) = fs::read_dir(&deps_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let Some(fname) = path.file_name().and_then(|n| n.to_str()) else { continue };
                let Some(stem_with_hash) = fname.strip_suffix(".split-manifest.json") else {
                    continue;
                };
                if !stem_with_hash.starts_with(&prefix) {
                    continue;
                }
                let companion_wasm = deps_dir.join(format!("{stem_with_hash}.wasm"));
                consider(path, companion_wasm);
            }
        }
    }

    let build_dir = parent.join("build");
    if build_dir.is_dir() {
        let manifest_name = format!("{stem}.split-manifest.json");
        let wasm_name = format!("{stem}.wasm");
        if let Ok(pkgs) = fs::read_dir(&build_dir) {
            for pkg_entry in pkgs.flatten() {
                let Ok(hashes) = fs::read_dir(pkg_entry.path()) else { continue };
                for hash_entry in hashes.flatten() {
                    let out_dir = hash_entry.path().join("out");
                    let manifest_path = out_dir.join(&manifest_name);
                    if manifest_path.is_file() {
                        consider(manifest_path, out_dir.join(&wasm_name));
                    }
                }
            }
        }
    }

    best.map(|(_, path, manifest)| (path, manifest))
}

/// Concatenates the ordered `runtime/*.js` fragments into an ES module shim exporting the live
/// mutable runtime object (`export const __rt = globalThis.__rt;`) and optionally minifies it.
pub fn assemble_esm_shim_js(runtime_dir: &Path, minify: bool) -> Result<String, PackError> {
    let mut combined = String::with_capacity(200_000);
    for part in RUNTIME_SHIM_PARTS {
        let path = runtime_dir.join(format!("{part}.js"));
        let src = fs::read_to_string(&path).map_err(|e| {
            PackError::Message(format!(
                "failed to read rustc-codegen-js runtime fragment {}: {e}",
                path.display()
            ))
        })?;
        combined.push_str(&src);
        if !combined.ends_with('\n') {
            combined.push('\n');
        }
    }
    combined.push_str("export const __rt = globalThis.__rt;\n");
    if minify {
        minify_esm_shim(&combined).map_err(PackError::Message)
    } else {
        Ok(combined)
    }
}

/// Minifies an ES module runtime shim via `oxc_minifier` (mangle + compress).
fn minify_esm_shim(source: &str) -> Result<String, String> {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, SourceType::mjs()).parse();
    if !parsed.diagnostics.is_empty() {
        let details = parsed
            .diagnostics
            .iter()
            .take(5)
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; ");
        return Err(format!("oxc failed to parse ESM runtime shim: {details}"));
    }
    let mut program = parsed.program;
    let min_opts = MinifierOptions {
        mangle: Some(MangleOptions::default()),
        compress: Some(CompressOptions::smallest()),
        ..MinifierOptions::default()
    };
    let min_ret = Minifier::new(min_opts).minify(&allocator, &mut program);
    Ok(Codegen::new()
        .with_options(CodegenOptions::minify())
        .with_scoping(min_ret.scoping)
        .build(&program)
        .code)
}

/// Compresses a compiled ES module (primary, shared, or lazy chunk) via `oxc_minifier` without
/// re-mangling identifiers that `rustc-codegen-js` already synchronized across all units.
pub fn minify_esm_module(source: &str) -> Result<String, String> {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, SourceType::mjs()).parse();
    if !parsed.diagnostics.is_empty() {
        let details = parsed
            .diagnostics
            .iter()
            .take(5)
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; ");
        return Err(format!("oxc failed to parse compiled ESM module: {details}"));
    }
    let mut program = parsed.program;
    let min_opts = MinifierOptions {
        mangle: None,
        compress: Some(CompressOptions::smallest()),
        ..MinifierOptions::default()
    };
    let min_ret = Minifier::new(min_opts).minify(&allocator, &mut program);
    Ok(Codegen::new()
        .with_options(CodegenOptions::minify())
        .with_scoping(min_ret.scoping)
        .build(&program)
        .code)
}

/// Packs a dynamically split `rustc-codegen-js` ESM output directory (`<stem>.split-manifest.json`,
/// primary, optional `shared.js`, and `chunk_<id>.js` files) into content-hashed files under
/// `<out_dir>/<assets_subdir>/` with rewritten sibling imports, `.br`/`.gz` sidecars, and
/// `sha384-` SRI digests.
///
/// Falls back to classic [`pack_js_fallback_from_compiled`] when no split manifest or zero chunks
/// exist beside `compiled_primary_path`.
#[allow(clippy::too_many_arguments)]
pub fn pack_js_fallback_from_split_dir(
    compiled_primary_path: &Path,
    runtime_dir: &Path,
    lib_stem: &str,
    out_dir: &Path,
    assets_subdir: &str,
    release: bool,
    precompress: bool,
    emit_sri: bool,
    cache_dir: Option<&Path>,
) -> Result<JsFallbackAssets, PackError> {
    let primary_bytes = fs::read(compiled_primary_path).map_err(|e| {
        PackError::Message(format!(
            "failed to read rustc-codegen-js output {}: {e}",
            compiled_primary_path.display()
        ))
    })?;
    let Some((manifest_path, manifest)) = find_split_manifest(compiled_primary_path) else {
        return pack_js_fallback_from_compiled(
            &primary_bytes,
            runtime_dir,
            lib_stem,
            out_dir,
            assets_subdir,
            release,
            precompress,
            emit_sri,
            cache_dir,
        );
    };
    if manifest.chunks.is_empty() {
        return pack_js_fallback_from_compiled(
            &primary_bytes,
            runtime_dir,
            lib_stem,
            out_dir,
            assets_subdir,
            release,
            precompress,
            emit_sri,
            cache_dir,
        );
    }

    let manifest_dir = manifest_path.parent().unwrap_or_else(|| Path::new("."));
    let assets_subdir = assets_subdir.trim_matches('/');
    let cache = cache_dir.map(|d| BuildCache::new(d.to_path_buf()));
    let mut stats = CacheStats::default();

    // 1. Assemble and hash ESM shim first (leaf of the module DAG).
    let shim_src = assemble_esm_shim_js(runtime_dir, release)?;
    let shim = write_hashed_js_asset(
        "shim",
        shim_src.as_bytes(),
        out_dir,
        assets_subdir,
        precompress,
        emit_sri,
        cache.as_ref(),
        &mut stats,
    )?;
    let shim_hashed_spec = format!("./{}", asset_filename(&shim.path));

    // 2. Rewrite Primary's shim import, minify ESM in release mode, and hash.
    let primary_str = std::str::from_utf8(&primary_bytes).map_err(|e| {
        PackError::Message(format!("compiled primary ESM is not valid UTF-8: {e}"))
    })?;
    let primary_rewritten = rewrite_esm_specifier(primary_str, &manifest.shim, &shim_hashed_spec);
    let primary_final = if release {
        minify_esm_module(&primary_rewritten).map_err(PackError::Message)?
    } else {
        primary_rewritten
    };
    let app = write_hashed_js_asset(
        &format!("{lib_stem}.fallback"),
        primary_final.as_bytes(),
        out_dir,
        assets_subdir,
        precompress,
        emit_sri,
        cache.as_ref(),
        &mut stats,
    )?;
    let primary_old_spec = format!("./{}", manifest.primary);
    let primary_hashed_spec = format!("./{}", asset_filename(&app.path));

    // 3. Optional shared chunk (imports shim + primary).
    let (shared, shared_old_spec, shared_hashed_spec) = if let Some(ref shared_file) = manifest.shared
    {
        let src_path = manifest_dir.join(shared_file);
        let raw = fs::read_to_string(&src_path).map_err(|e| {
            PackError::Message(format!("failed to read shared JS chunk {}: {e}", src_path.display()))
        })?;
        let mut rewritten = rewrite_esm_specifier(&raw, &manifest.shim, &shim_hashed_spec);
        rewritten = rewrite_esm_specifier(&rewritten, &primary_old_spec, &primary_hashed_spec);
        let final_src = if release {
            minify_esm_module(&rewritten).map_err(PackError::Message)?
        } else {
            rewritten
        };
        let rec = write_hashed_js_asset(
            "shared",
            final_src.as_bytes(),
            out_dir,
            assets_subdir,
            precompress,
            emit_sri,
            cache.as_ref(),
            &mut stats,
        )?;
        let hashed_spec = format!("./{}", asset_filename(&rec.path));
        (Some(rec), Some(format!("./{shared_file}")), Some(hashed_spec))
    } else {
        (None, None, None)
    };

    // 4. Lazy split chunks (each imports shim, primary, and optional shared).
    let mut chunks: BTreeMap<String, AssetRecord> = BTreeMap::new();
    for (chunk_id, chunk_file) in &manifest.chunks {
        let src_path = manifest_dir.join(chunk_file);
        let raw = fs::read_to_string(&src_path).map_err(|e| {
            PackError::Message(format!(
                "failed to read lazy JS chunk `{chunk_id}` at {}: {e}",
                src_path.display()
            ))
        })?;
        let mut rewritten = rewrite_esm_specifier(&raw, &manifest.shim, &shim_hashed_spec);
        rewritten = rewrite_esm_specifier(&rewritten, &primary_old_spec, &primary_hashed_spec);
        if let (Some(old_s), Some(new_s)) = (&shared_old_spec, &shared_hashed_spec) {
            rewritten = rewrite_esm_specifier(&rewritten, old_s, new_s);
        }
        let final_src = if release {
            minify_esm_module(&rewritten).map_err(PackError::Message)?
        } else {
            rewritten
        };
        let rec = write_hashed_js_asset(
            &format!("chunk_{chunk_id}"),
            final_src.as_bytes(),
            out_dir,
            assets_subdir,
            precompress,
            emit_sri,
            cache.as_ref(),
            &mut stats,
        )?;
        chunks.insert(chunk_id.clone(), rec);
    }

    Ok(JsFallbackAssets { shim, app, shared, chunks })
}

/// Renders the self-contained ES module snippet that installs the unified per-bundle
/// `document.__nvHost.{loadChunk, prefetchChunk, isChunkLoaded}` API (with `globalThis.__nvHost`
/// fallback for Node.js/Workers) for lazy ES module chunks, using
/// `await import(new URL(rel, baseUrl).href)` with concurrent-load deduplication and
/// browser `<link rel="modulepreload" integrity="...">` SRI.
#[must_use]
pub fn render_js_chunk_loader_js(
    chunk_filenames: &BTreeMap<String, String>,
    chunk_sri: &BTreeMap<String, String>,
) -> String {
    let chunks_entries_json =
        crate::wasm_split::runtime_js::encode_js_map_entries(chunk_filenames);
    let sri_entries_json = crate::wasm_split::runtime_js::encode_js_map_entries(chunk_sri);
    let preamble = crate::wasm_split::runtime_js::HOST_SPLIT_PREAMBLE_JS;
    let dispatcher = crate::wasm_split::runtime_js::HOST_SPLIT_DISPATCHER_JS;
    format!(
        r#"const __nvInstallJsChunks = () => {{
{preamble}
  const {{ host: h, bundles, baseUrl, bundleId }} =
    __nvInitSplitBundle(typeof import.meta !== "undefined" ? import.meta.url : "");
  const chunks = new Map({chunks_entries_json});
  const sri = new Map({sri_entries_json});
  const loaded = new Set();
  const inFlight = new Map();
  const primed = new Set();
  const resolveUrl = (rel) => (baseUrl ? new URL(rel, baseUrl).href : new URL(rel).href);
  const primeLink = (url, integrity) => {{
    if (typeof document === "undefined" || !integrity || primed.has(url)) return;
    primed.add(url);
    const link = document.createElement("link");
    link.rel = "modulepreload";
    link.href = url;
    link.integrity = integrity;
    link.crossOrigin = "anonymous";
    document.head.appendChild(link);
  }};
  const b = {{
    id: bundleId,
    kind: "js",
    baseUrl,
    _jsChunks: chunks,
    _jsChunkSri: sri,
    _loadedChunks: loaded,
    hasChunk: (id) => chunks.has(id),
    isChunkLoaded: (id) => loaded.has(id),
    prefetchChunk: (id) => {{
      if (loaded.has(id) || inFlight.has(id) || !chunks.has(id)) return;
      primeLink(resolveUrl(chunks.get(id)), sri.get(id));
    }},
    loadChunk: (id) => {{
      if (loaded.has(id)) return Promise.resolve();
      const pending = inFlight.get(id);
      if (pending) return pending;
      const rel = chunks.get(id);
      if (rel === undefined) return Promise.reject(new Error(`unknown JS split chunk: ${{id}}`));
      const url = resolveUrl(rel);
      primeLink(url, sri.get(id));
      const task = import(url).then(() => {{
        loaded.add(id);
      }}).finally(() => {{
        inFlight.delete(id);
      }});
      inFlight.set(id, task);
      return task;
    }},
  }};
  bundles.set(bundleId, b);
{dispatcher}
  __nvEnsureHostDispatch(h);
  return {{ h, b }};
}};
"#
    )
}

fn rewrite_esm_specifier(source: &str, old_spec: &str, new_spec: &str) -> String {
    let mut out = source.to_owned();
    for (q, space) in [('"', ""), ('"', " "), ('\'', ""), ('\'', " ")] {
        let needle = format!("from{space}{q}{old_spec}{q}");
        let replacement = format!("from{space}{q}{new_spec}{q}");
        if out.contains(&needle) {
            out = out.replace(&needle, &replacement);
        }
    }
    out
}

use crate::html::asset_filename;

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;
    use crate::html::emit_js_fallback_boot_module;
    use crate::js_codegen::resolve_toolchain_paths;

    #[test]
    fn pack_js_fallback_from_split_dir_executes_lazy_esm_chunks_in_node() {
        let dir = tempfile::tempdir().expect("tempdir");
        let src_dir = dir.path().join("compiled");
        let out_dir = dir.path().join("dist");
        fs::create_dir_all(&src_dir).expect("mkdir src");
        fs::create_dir_all(&out_dir).expect("mkdir out");

        // Primary ESM module: imports `__rt`, exports shared minified helper `$h`,
        // exposes stub `__nv_split_lazy` + `__nv_split_extra` forwarding through `__rt.__nv_split_table`,
        // and registers a primary wbg export `run_primary` + `call_lazy`.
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
        // Lazy chunk `lazy` binds its own wbg import via `__rt.bindWbgChunk` and registers on `__nv_split_table`.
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

        // Emit ESM boot wrapper and run live under Node.js ESM.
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
// Concurrent loadChunk deduplication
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

        let out = Command::new("node")
            .arg(&runner_path)
            .output()
            .expect("run node");
        assert!(
            out.status.success(),
            "node ESM split test failed:\nstdout={}\nstderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
        );
        assert!(String::from_utf8_lossy(&out.stdout).contains("SPLIT_ESM_OK"));

        // Every `init()` loads the chunks declared in `_initialChunks`: concurrent calls all wait
        // for them, a retry after a failed chunk loads it, and later calls see new declarations.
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
        let out = Command::new("node")
            .arg(&runner_path)
            .output()
            .expect("run node");
        assert!(
            out.status.success(),
            "init() must load declared initial chunks:\n{}",
            String::from_utf8_lossy(&out.stderr),
        );
    }
}
