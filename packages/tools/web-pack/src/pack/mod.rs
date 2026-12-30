//! Unified web asset packing pipeline (`pack_web_bundle`).

mod published;
mod wasm;

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_web_delivery::font::DEFAULT_INLINE_FONT_MAX_BYTES;
use nativeview_web_delivery::manifest::{
    ASSET_MANIFEST_FILENAME, ASSET_MANIFEST_SCHEMA_VERSION, AssetManifest, AssetRecord,
    BudgetExceeded,
};

use crate::cache::{BuildCache, CacheStats};
use crate::compress::{
    content_hash_12, hashed_filename, sri_sha384, write_asset_with_sidecars_cached,
};
use crate::dictionary::DEFAULT_DICTIONARY_HISTORY_LIMIT;
use crate::font::{FontAssetSpec, pack_font_assets};
use crate::hosting::{
    HostingAdapter, HostingConfigOptions, HostingConfigOutcome, emit_hosting_config,
};
use crate::image_pipeline::{ImagePipelineConfig, ImageSourceInput, pack_image_assets};
use crate::js_bundle::{JsBundleOptions, bundle_esm_entry};
use crate::wasm_opt::{WasmOptOptions, WasmOptReport};
use crate::wasm_split::SplitOptions;
use wasm::pack_wasm_asset;

/// Error returned by [`pack_web_bundle`].
#[derive(Debug)]
pub enum PackError {
    Message(String),
    Budget(BudgetExceeded),
}

impl fmt::Display for PackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Message(msg) => f.write_str(msg),
            Self::Budget(b) => b.fmt(f),
        }
    }
}

impl std::error::Error for PackError {}

impl From<String> for PackError {
    fn from(value: String) -> Self {
        Self::Message(value)
    }
}

/// Extra static asset (CSS, font, data file) to hash and optionally precompress alongside code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtraAssetInput {
    /// Logical key recorded in `AssetManifest::assets` (e.g. `"styles/app.css"`).
    pub logical_path: String,
    /// Source file on disk.
    pub source_path: PathBuf,
}

/// Multi-chunk, backend-agnostic input specification for [`pack_web_bundle`].
///
/// Supports single-entry `wasm-bindgen --target web` bundles as well as multi-chunk ESM or
/// pure-JS (`wasm: None`) outputs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundleInput {
    /// Primary ES module entry file (and optional extra entry/chunk JS files).
    /// `entries[0]` is recorded as `AssetManifest::entry`; any further entries are flattened
    /// and recorded in `AssetManifest::chunks` alongside `chunks`.
    pub entries: Vec<PathBuf>,
    /// Additional ES module chunks to flatten, hash, and emit.
    pub chunks: Vec<PathBuf>,
    /// Optional `.wasm` binary produced alongside the JS glue (e.g. `<stem>_bg.wasm`).
    pub wasm: Option<PathBuf>,
    /// Optional extra static assets (CSS, JSON/binary indices) to content-hash.
    pub extra_assets: Vec<ExtraAssetInput>,
    /// Optional first-class web font faces (threshold-inlined or content-hashed external).
    pub fonts: Vec<FontAssetSpec>,
    /// Optional raster image sources to resize into responsive original/WebP/AVIF variants.
    pub images: Vec<ImageSourceInput>,
}

impl BundleInput {
    /// Convenience constructor for a standard `wasm-bindgen --target web` output pair.
    pub fn single_wasm_bindgen(entry_js: PathBuf, wasm: PathBuf) -> Self {
        Self {
            entries: vec![entry_js],
            chunks: Vec::new(),
            wasm: Some(wasm),
            extra_assets: Vec::new(),
            fonts: Vec::new(),
            images: Vec::new(),
        }
    }

    /// Convenience constructor for a JS-only bundle with no `.wasm` binary.
    pub fn js_only(entry_js: PathBuf) -> Self {
        Self {
            entries: vec![entry_js],
            chunks: Vec::new(),
            wasm: None,
            extra_assets: Vec::new(),
            fonts: Vec::new(),
            images: Vec::new(),
        }
    }
}

/// Configuration for [`pack_web_bundle`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackOptions {
    /// Output root directory where `assets.manifest.json` and `assets_subdir/` are written.
    pub out_dir: PathBuf,
    /// Relative subdirectory inside `out_dir` where hashed assets are placed (default `"assets"`).
    pub assets_subdir: String,
    /// Minify flattened JS bundles with `oxc_minifier` (true for release, false for dev).
    pub minify_js: bool,
    /// Post-process `.wasm` with WAT function sorting + compression-tuned `wasm-opt`.
    pub wasm_opt: WasmOptOptions,
    /// Run pure-Rust multi-chunk `wasm-split` when `__nv_split_<chunk_id>` exports are present
    /// (default `true`; zero-overhead no-op when no split exports exist).
    pub enable_wasm_split: bool,
    /// Shared multi-route chunk extraction budget & thresholds for `wasm-split`.
    pub wasm_split: SplitOptions,
    /// Emit `.br` (quality 11) and `.gz` (level 9) precompressed sidecars alongside raw files.
    pub precompress: bool,
    /// Compute and record `sha384-` Subresource Integrity digests in `AssetManifest`.
    pub emit_sri: bool,
    /// Emit `assets.manifest.json` in `out_dir`.
    pub write_manifest: bool,
    /// Optional brotli size budget (bytes, JS+WASM total).
    pub brotli_budget_bytes: Option<u64>,
    /// Fail with [`PackError::Budget`] when `brotli_budget_bytes` is exceeded (otherwise warns).
    pub strict_budget: bool,
    /// Enables per-bundle split snapshots and pruning of replaced published assets.
    /// Optional step-level `xxh64` build cache directory (e.g. `target/nv-web-cache`).
    pub cache_dir: Option<PathBuf>,
    /// Optional stable bundle scope used to isolate per-bundle split snapshots and
    /// published-output inventories inside `cache_dir` (for example when packing into ephemeral
    /// staging directories before an atomic publish). When `None`, keys are derived from the
    /// canonicalized output asset directory.
    pub cache_scope: Option<String>,
    /// Optional history directory of prior release `.wasm` binaries for RFC 9842 `.dcb` deltas.
    pub dictionary_history_dir: Option<PathBuf>,
    /// Maximum number of prior `.wasm` binaries kept in `dictionary_history_dir` (default 5).
    pub dictionary_history_limit: usize,
    /// Optional hosting adapter (`cloudflare`, `netlify`, `vercel`, `static`, `server`) to
    /// emit `_headers` or `vercel.json` into `out_dir`.
    pub hosting_adapter: Option<HostingAdapter>,
    /// Options applied when `hosting_adapter` is `Some(...)`.
    pub hosting_options: HostingConfigOptions,
    /// Maximum raw byte size for inlining critical `.woff2` fonts into `<style data-nv-fonts>`
    /// (default 32 KiB; set `0` to disable font inlining).
    pub inline_font_max_bytes: usize,
    /// Wrap WASM entry `default`/`initSync` exports in a host-side `WebAssembly.RuntimeError`
    /// trap-recovery guard forwarding traps to `globalThis.__nvOnCrash`,
    /// `document.__nvHost.onWasmTrap`, and `[data-nv-crash-fallback]` DOM fallbacks (default `true`
    /// when a `.wasm` binary is packed).
    pub wasm_trap_guard: bool,
    /// Build-time responsive image resizing & WebP/AVIF encoding configuration.
    pub images: ImagePipelineConfig,
}

impl PackOptions {
    /// Production preset: minify JS, sort + optimize WASM (graceful tool skip), split `__nv_split_*`
    /// chunks when present, precompress `.br`/`.gz`, emit SRI hashes and `assets.manifest.json`.
    pub fn release(out_dir: PathBuf) -> Self {
        Self {
            out_dir,
            assets_subdir: "assets".to_owned(),
            minify_js: true,
            wasm_opt: WasmOptOptions::default(),
            enable_wasm_split: true,
            wasm_split: SplitOptions::default(),
            precompress: true,
            emit_sri: true,
            write_manifest: true,
            brotli_budget_bytes: None,
            strict_budget: false,
            cache_dir: None,
            cache_scope: None,
            dictionary_history_dir: None,
            dictionary_history_limit: DEFAULT_DICTIONARY_HISTORY_LIMIT,
            hosting_adapter: None,
            hosting_options: HostingConfigOptions::default(),
            inline_font_max_bytes: DEFAULT_INLINE_FONT_MAX_BYTES,
            wasm_trap_guard: true,
            images: ImagePipelineConfig::default(),
        }
    }

    /// Fast dev preset: flatten snippets without minification, skip `wasm-opt` and `.br`/`.gz`.
    pub fn dev(out_dir: PathBuf) -> Self {
        Self {
            out_dir,
            assets_subdir: "assets".to_owned(),
            minify_js: false,
            wasm_opt: WasmOptOptions {
                sort_funcs: false,
                run_wasm_opt: false,
                strict_tools: false,
                ..Default::default()
            },
            enable_wasm_split: true,
            wasm_split: SplitOptions::default(),
            precompress: false,
            emit_sri: false,
            write_manifest: true,
            brotli_budget_bytes: None,
            strict_budget: false,
            cache_dir: None,
            cache_scope: None,
            dictionary_history_dir: None,
            dictionary_history_limit: DEFAULT_DICTIONARY_HISTORY_LIMIT,
            hosting_adapter: None,
            hosting_options: HostingConfigOptions::default(),
            inline_font_max_bytes: DEFAULT_INLINE_FONT_MAX_BYTES,
            wasm_trap_guard: true,
            images: ImagePipelineConfig::default(),
        }
    }
}

/// Output returned by [`pack_web_bundle`].
#[derive(Debug, Clone)]
pub struct PackResult {
    /// Canonical asset manifest written to `manifest_path` (when enabled).
    pub manifest: AssetManifest,
    /// Path to written `assets.manifest.json`, if `write_manifest` was true.
    pub manifest_path: Option<PathBuf>,
    /// WASM optimization report, if a `.wasm` binary was supplied.
    pub wasm_report: Option<WasmOptReport>,
    /// Total local JS snippets inlined across all entry/chunk bundles.
    pub inlined_snippets: usize,
    /// Step-level cache hit/miss statistics when `cache_dir` was configured.
    pub cache_stats: CacheStats,
    /// Hosting configuration output when `hosting_adapter` was configured.
    pub hosting: Option<HostingConfigOutcome>,
    /// Non-fatal warnings (missing optional tools, soft budget overrun).
    pub warnings: Vec<String>,
}

impl PackResult {
    /// Formats the factual raw/gz/br size summary table for this packed bundle.
    pub fn format_size_table(&self, budget_bytes: Option<u64>) -> String {
        self.manifest.format_size_table(budget_bytes)
    }
}

/// Runs the unified web-pack pipeline:
/// 1. Optionally splits `.wasm` along `__nv_split_<chunk_id>` boundaries, optimizes Primary and
///    each lazy `chunk_<chunk_id>.<12hex>.wasm`, and writes hashed files (+ optional `.br`/`.gz`).
/// 2. Flattens and optionally minifies every JS entry and chunk via `oxc`, rewriting
///    `new URL('<orig>.wasm', import.meta.url)` to the independent hashed `.wasm` filename and
///    injecting `document.__nvHost.loadChunk` when split chunks exist.
/// 3. Hashes and writes any extra static assets and web fonts.
/// 4. Writes `assets.manifest.json` and checks the optional brotli budget.
pub fn pack_web_bundle(input: &BundleInput, opts: &PackOptions) -> Result<PackResult, PackError> {
    let primary_entry = input.entries.first().ok_or_else(|| {
        PackError::Message("BundleInput.entries must contain at least one JS entry".to_owned())
    })?;

    let assets_subdir = opts.assets_subdir.trim_matches('/');
    let assets_dir = if assets_subdir.is_empty() {
        opts.out_dir.clone()
    } else {
        opts.out_dir.join(assets_subdir)
    };
    fs::create_dir_all(&assets_dir).map_err(|e| {
        PackError::Message(format!("failed to create {}: {e}", assets_dir.display()))
    })?;

    let mut warnings = Vec::new();
    let cache = opts.cache_dir.clone().map(BuildCache::new);
    let mut cache_stats = CacheStats::default();

    // 1. Process optional WASM first so its independent content hash (and any split chunks) are
    //    known before JS bundling.
    let mut wasm_report = None;
    let mut wasm_rewrite = None;
    let mut wasm_record = None;
    let mut wasm_chunks = BTreeMap::new();
    let mut wasm_split_js_map = BTreeMap::new();
    let mut wasm_split_sri_map = BTreeMap::new();
    let mut wasm_split_chunk_deps = BTreeMap::new();
    let mut wasm_source_maps = BTreeMap::new();
    let mut dictionaries = Vec::new();

    if let Some(ref wasm_src) = input.wasm {
        let packed = pack_wasm_asset(
            wasm_src,
            &assets_dir,
            assets_subdir,
            opts,
            cache.as_ref(),
            &mut cache_stats,
        )?;
        warnings.extend(packed.warnings);
        wasm_report = Some(packed.report);
        wasm_rewrite = Some(packed.rewrite);
        wasm_record = Some(packed.record);
        wasm_chunks = packed.wasm_chunks;
        wasm_split_js_map = packed.wasm_split_js_map;
        wasm_split_sri_map = packed.wasm_split_sri_map;
        wasm_split_chunk_deps = packed.wasm_split_chunk_deps;
        wasm_source_maps = packed.source_maps;
        dictionaries = packed.dictionaries;
    }

    // 2. Flatten, rewrite WASM URLs, inject split loader + trap guard (primary entry only),
    //    minify, hash, and precompress entry + chunks.
    let entry_js_opts = JsBundleOptions {
        minify: opts.minify_js,
        wasm_rewrite: wasm_rewrite.clone(),
        wasm_split_chunks: wasm_split_js_map,
        wasm_split_chunk_sri: wasm_split_sri_map,
        wasm_split_chunk_deps,
        wasm_trap_guard: opts.wasm_trap_guard && input.wasm.is_some(),
    };
    let mut inlined_snippets = 0usize;
    let (entry_record, primary_inlined) = emit_js_asset(
        primary_entry,
        &opts.out_dir,
        assets_subdir,
        &entry_js_opts,
        input.wasm.is_some(),
        opts.precompress,
        opts.emit_sri,
        cache.as_ref(),
        &mut cache_stats,
    )?;
    inlined_snippets += primary_inlined;

    let chunk_js_opts = JsBundleOptions {
        minify: opts.minify_js,
        wasm_rewrite,
        wasm_split_chunks: BTreeMap::new(),
        wasm_split_chunk_sri: BTreeMap::new(),
        wasm_split_chunk_deps: BTreeMap::new(),
        wasm_trap_guard: false,
    };
    let mut chunk_records = Vec::new();
    for extra_js in input.entries.iter().skip(1).chain(input.chunks.iter()) {
        let (rec, n) = emit_js_asset(
            extra_js,
            &opts.out_dir,
            assets_subdir,
            &chunk_js_opts,
            false,
            opts.precompress,
            opts.emit_sri,
            cache.as_ref(),
            &mut cache_stats,
        )?;
        inlined_snippets += n;
        chunk_records.push(rec);
    }

    // 3. Content-hash extra static assets and web fonts (preserving emitted `.wasm.map` records).
    let mut assets_map = wasm_source_maps;
    for extra in &input.extra_assets {
        let bytes = fs::read(&extra.source_path).map_err(|e| {
            PackError::Message(format!(
                "failed to read extra asset {}: {e}",
                extra.source_path.display()
            ))
        })?;
        let stem = extra
            .source_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("asset");
        let ext = extra
            .source_path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        let hash = content_hash_12(&bytes);
        let hashed_name = hashed_filename(stem, &hash, ext);
        let rel_path = join_rel(assets_subdir, &hashed_name);
        let out_path = opts.out_dir.join(&rel_path);
        let sizes = write_asset_with_sidecars_cached(
            &out_path,
            &bytes,
            opts.precompress,
            cache.as_ref(),
            &mut cache_stats,
        )
        .map_err(|e| PackError::Message(format!("failed to write {}: {e}", out_path.display())))?;
        let integrity = opts.emit_sri.then(|| sri_sha384(&bytes));
        assets_map.insert(
            extra.logical_path.clone(),
            AssetRecord {
                path: rel_path,
                hash,
                raw_bytes: sizes.raw_bytes,
                gz_bytes: sizes.gz_bytes,
                br_bytes: sizes.br_bytes,
                integrity,
            },
        );
    }

    let fonts = pack_font_assets(
        &input.fonts,
        &opts.out_dir,
        assets_subdir,
        opts.inline_font_max_bytes,
        opts.precompress,
        opts.emit_sri,
        cache.as_ref(),
        &mut cache_stats,
    )?;

    let images = pack_image_assets(
        &input.images,
        &opts.out_dir,
        assets_subdir,
        &opts.images,
        None,
        cache.as_ref(),
        &mut cache_stats,
        &mut warnings,
    )?;

    let manifest = AssetManifest {
        schema_version: ASSET_MANIFEST_SCHEMA_VERSION,
        entry: entry_record,
        chunks: chunk_records,
        wasm: wasm_record,
        wasm_chunks,
        js_fallback: None,
        assets: assets_map,
        dictionaries,
        fonts,
        images,
    };

    // 4. Write canonical `assets.manifest.json`.
    let manifest_path = if opts.write_manifest {
        let path = opts.out_dir.join(ASSET_MANIFEST_FILENAME);
        let json = crate::manifest_json::encode_asset_manifest(&manifest)
            .map_err(|e| PackError::Message(format!("failed to serialize manifest: {e}")))?;
        crate::cache::write_if_changed(&path, json.as_bytes())
            .map_err(|e| PackError::Message(format!("failed to write {}: {e}", path.display())))?;
        Some(path)
    } else {
        None
    };

    // 5. Optional hosting adapter config (`_headers` / `vercel.json`).
    let hosting = if let Some(adapter) = opts.hosting_adapter {
        let mut hosting_opts = opts.hosting_options.clone();
        hosting_opts.assets_subdir = assets_subdir.to_owned();
        Some(emit_hosting_config(
            &opts.out_dir,
            &manifest,
            adapter,
            &hosting_opts,
        )?)
    } else {
        None
    };

    // 6. Reconcile tracked published outputs before strict budget enforcement so newly written
    //    hashed files are recorded even when a strict budget fails.
    if let Some(cache) = &cache {
        published::reconcile(
            cache,
            &assets_dir,
            assets_subdir,
            opts.cache_scope.as_deref(),
            &manifest,
        )
        .map_err(|e| PackError::Message(format!("failed to reconcile split outputs: {e}")))?;
    }

    // 7. Optional brotli size budget check.
    if let Some(budget) = opts.brotli_budget_bytes
        && let Err(exceeded) = manifest.check_brotli_budget(budget)
    {
        if opts.strict_budget {
            return Err(PackError::Budget(exceeded));
        }
        warnings.push(exceeded.to_string());
    }

    Ok(PackResult {
        manifest,
        manifest_path,
        wasm_report,
        inlined_snippets,
        cache_stats,
        hosting,
        warnings,
    })
}

#[allow(clippy::too_many_arguments)]
fn emit_js_asset(
    js_src: &Path,
    out_dir: &Path,
    assets_subdir: &str,
    js_opts: &JsBundleOptions,
    loads_wasm: bool,
    precompress: bool,
    emit_sri: bool,
    cache: Option<&BuildCache>,
    stats: &mut CacheStats,
) -> Result<(AssetRecord, usize), PackError> {
    let bundled = bundle_esm_entry(js_src, js_opts)?;
    // The hashed `.wasm` is reachable only through the rewritten default URL: an entry without
    // one (e.g. `wasm_bindgen_cli_support::Bindgen::new()`, whose default omits it) would ship a
    // bare `init()` that fetches nothing.
    if loads_wasm
        && bundled.wasm_urls_rewritten == 0
        && let Some(rw) = &js_opts.wasm_rewrite
    {
        return Err(PackError::Message(format!(
            "{} never references `new URL('{}', import.meta.url)`, so `init()` cannot find the \
             packed WASM; generate the glue with wasm-bindgen's default module path \
             (`Bindgen::omit_default_module_path(false)`)",
            js_src.display(),
            rw.from_filename,
        )));
    }
    let stem = js_src
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("app");
    let bytes = bundled.code.as_bytes();
    let hash = content_hash_12(bytes);
    let hashed_name = hashed_filename(stem, &hash, "js");
    let rel_path = join_rel(assets_subdir, &hashed_name);
    let out_path = out_dir.join(&rel_path);
    let sizes =
        write_asset_with_sidecars_cached(&out_path, bytes, precompress, cache, stats).map_err(
            |e| PackError::Message(format!("failed to write {}: {e}", out_path.display())),
        )?;
    let integrity = emit_sri.then(|| sri_sha384(bytes));
    Ok((
        AssetRecord {
            path: rel_path,
            hash,
            raw_bytes: sizes.raw_bytes,
            gz_bytes: sizes.gz_bytes,
            br_bytes: sizes.br_bytes,
            integrity,
        },
        bundled.inlined_modules,
    ))
}

pub(crate) fn join_rel(subdir: &str, filename: &str) -> String {
    if subdir.is_empty() {
        filename.to_owned()
    } else {
        format!("{subdir}/{filename}")
    }
}

pub(super) fn bundle_scope_key(
    step: &str,
    assets_dir: &Path,
    assets_subdir: &str,
    cache_scope: Option<&str>,
    qualifier: &str,
) -> std::io::Result<String> {
    if let Some(scope) = cache_scope.filter(|s| !s.is_empty()) {
        let fp = format!("v2|scope|{}:{assets_subdir}|{qualifier}", assets_subdir.len());
        return Ok(crate::cache::step_cache_key(step, scope.as_bytes(), &fp));
    }
    let canonical = assets_dir.canonicalize()?;
    let fp = format!("v2|dir|{qualifier}");
    Ok(crate::cache::step_cache_key(
        step,
        canonical.as_os_str().as_encoded_bytes(),
        &fp,
    ))
}
