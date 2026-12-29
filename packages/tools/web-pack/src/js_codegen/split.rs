//! Dynamic ESM split-chunk packing and unified `document.__nvHost.loadChunk` loader for
//! `rustc-codegen-js` (`-Cllvm-args=js-split-prefix=__nv_split_`).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_web_delivery::manifest::{AssetRecord, JsFallbackAssets};
use oxc::span::SourceType;
use serde::Deserialize;

use crate::PackError;
use crate::cache::{BuildCache, CacheStats};

use super::{
    assemble_shim_with_format, minify_js, pack_js_fallback_from_compiled, write_hashed_js_asset,
};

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
    assemble_shim_with_format(runtime_dir, minify, true)
}

/// Compresses a compiled ES module (primary, shared, or lazy chunk) via `oxc_minifier` without
/// re-mangling identifiers that `rustc-codegen-js` already synchronized across all units.
pub fn minify_esm_module(source: &str) -> Result<String, String> {
    minify_js(source, SourceType::mjs(), false, "compiled ESM module")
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
    let app = write_rewritten_esm_unit(
        &format!("{lib_stem}.fallback"),
        primary_str,
        &[(&manifest.shim, &shim_hashed_spec)],
        out_dir,
        assets_subdir,
        release,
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
        let rec = write_rewritten_esm_unit(
            "shared",
            &raw,
            &[
                (&manifest.shim, &shim_hashed_spec),
                (&primary_old_spec, &primary_hashed_spec),
            ],
            out_dir,
            assets_subdir,
            release,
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
        let mut rewrites: Vec<(&str, &str)> = vec![
            (&manifest.shim, &shim_hashed_spec),
            (&primary_old_spec, &primary_hashed_spec),
        ];
        if let (Some(old_s), Some(new_s)) = (&shared_old_spec, &shared_hashed_spec) {
            rewrites.push((old_s.as_str(), new_s.as_str()));
        }
        let rec = write_rewritten_esm_unit(
            &format!("chunk_{chunk_id}"),
            &raw,
            &rewrites,
            out_dir,
            assets_subdir,
            release,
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

#[allow(clippy::too_many_arguments)]
fn write_rewritten_esm_unit(
    stem: &str,
    raw: &str,
    rewrites: &[(&str, &str)],
    out_dir: &Path,
    assets_subdir: &str,
    release: bool,
    precompress: bool,
    emit_sri: bool,
    cache: Option<&BuildCache>,
    stats: &mut CacheStats,
) -> Result<AssetRecord, PackError> {
    let mut rewritten = raw.to_owned();
    for &(old_spec, new_spec) in rewrites {
        rewritten = rewrite_esm_specifier(&rewritten, old_spec, new_spec);
    }
    let final_src = if release {
        minify_esm_module(&rewritten).map_err(PackError::Message)?
    } else {
        rewritten
    };
    write_hashed_js_asset(
        stem,
        final_src.as_bytes(),
        out_dir,
        assets_subdir,
        precompress,
        emit_sri,
        cache,
        stats,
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
