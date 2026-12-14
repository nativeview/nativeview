//! Pure-Rust web asset packer for Native View Engine (`nativeview-web-pack`).
//!
//! Provides:
//! - `wasm_opt` (`wasm-opt` feature): single-source WAT function size-sorting (`sort_wat`/`sort_funcs`)
//!   and compression-tuned `wasm-opt` pass list (`WASM_OPT_PASSES`), without `oxc` or compression.
//! - `js_bundle`: `oxc`-based pure-Rust ESM glue flattener & minifier (zero Node/Bun/terser).
//! - `compress`: per-file `xxh64` 12-hex content hashing, `sha384-` SRI, and pure-Rust `.br`
//!   (q11) / `.gz` (level 9) precompression.
//! - `manifest` (`manifest` feature): backend-agnostic canonical `AssetManifest`
//!   (`assets.manifest.json`, schema v1), HTML preload/script tag helpers, brotli budget checking,
//!   and size table formatting.
//! - `html`: standalone HTML entry URL rewriting and preload tag injection.

#[cfg(feature = "wasm-opt")]
pub mod wasm_opt;

#[cfg(feature = "manifest")]
pub mod boot_plan;
#[cfg(feature = "manifest")]
pub mod font;
#[cfg(feature = "manifest")]
pub mod hosting;
#[cfg(feature = "manifest")]
pub mod manifest;

#[cfg(feature = "manifest")]
pub use boot_plan::{PreconnectOrigin, SpeculationPolicy, WebBootPlan};

#[cfg(feature = "bundle")]
pub mod cache;
#[cfg(feature = "bundle")]
pub mod compress;
#[cfg(feature = "bundle")]
pub mod dictionary;
#[cfg(feature = "bundle")]
pub mod html;
#[cfg(feature = "bundle")]
pub mod js_bundle;

#[cfg(feature = "bundle")]
mod pack {
    use std::collections::BTreeMap;
    use std::fmt;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    static WORK_WASM_SEQ: AtomicU64 = AtomicU64::new(1);

    use crate::cache::{
        BuildCache, CacheStats, CachedWasmOptMeta, step_cache_key, wasm_opt_fingerprint,
    };
    use crate::compress::{
        content_hash_12, hashed_filename, sri_sha384, write_asset_with_sidecars_cached,
    };
    use crate::dictionary::{
        DCB_BROTLI_QUALITY, DEFAULT_DICTIONARY_HISTORY_LIMIT, DictionaryOptions,
        generate_wasm_dictionaries,
    };
    use crate::font::{DEFAULT_INLINE_FONT_MAX_BYTES, FontAssetSpec, pack_font_assets};
    use crate::hosting::{
        HostingAdapter, HostingConfigOptions, HostingConfigOutcome, emit_hosting_config,
    };
    use crate::js_bundle::{JsBundleOptions, WasmUrlRewrite, bundle_esm_entry};
    use crate::manifest::{
        ASSET_MANIFEST_FILENAME, ASSET_MANIFEST_SCHEMA_VERSION, AssetManifest, AssetRecord,
        BudgetExceeded,
    };
    use crate::wasm_opt::{WasmOptOptions, WasmOptReport, optimize_wasm};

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
        /// Optional step-level `xxh64` build cache directory (e.g. `target/nv-web-cache`).
        pub cache_dir: Option<PathBuf>,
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
    }

    impl PackOptions {
        /// Production preset: minify JS, sort + optimize WASM (graceful tool skip), precompress
        /// `.br`/`.gz`, emit SRI hashes and `assets.manifest.json`, and enable RFC 9842 `.dcb`
        /// dictionary headers in `hosting_options` (`nv build -t web --release` enables `.dcb`
        /// history generation by default via `web.dictionaries = true` and `dictionary_history_dir`).
        pub fn release(out_dir: PathBuf) -> Self {
            Self {
                out_dir,
                assets_subdir: "assets".to_owned(),
                minify_js: true,
                wasm_opt: WasmOptOptions::default(),
                precompress: true,
                emit_sri: true,
                write_manifest: true,
                brotli_budget_bytes: None,
                strict_budget: false,
                cache_dir: None,
                dictionary_history_dir: None,
                dictionary_history_limit: DEFAULT_DICTIONARY_HISTORY_LIMIT,
                hosting_adapter: None,
                hosting_options: HostingConfigOptions::default(),
                inline_font_max_bytes: DEFAULT_INLINE_FONT_MAX_BYTES,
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
                precompress: false,
                emit_sri: false,
                write_manifest: true,
                brotli_budget_bytes: None,
                strict_budget: false,
                cache_dir: None,
                dictionary_history_dir: None,
                dictionary_history_limit: DEFAULT_DICTIONARY_HISTORY_LIMIT,
                hosting_adapter: None,
                hosting_options: HostingConfigOptions::default(),
                inline_font_max_bytes: DEFAULT_INLINE_FONT_MAX_BYTES,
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
    /// 1. Optimizes `.wasm` (when present) and writes hashed `<assets_subdir>/<stem>.<12hex>.wasm`
    ///    (+ optional `.br`/`.gz`).
    /// 2. Flattens and optionally minifies every JS entry and chunk via `oxc`, rewriting
    ///    `new URL('<orig>.wasm', import.meta.url)` to the independent hashed `.wasm` filename,
    ///    and writes `<assets_subdir>/<stem>.<12hex>.js` (+ optional `.br`/`.gz`).
    /// 3. Hashes and writes any extra static assets.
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

        // 1. Process optional WASM first so its independent content hash is known before JS bundling.
        let mut wasm_report = None;
        let mut wasm_rewrite = None;
        let mut wasm_record = None;
        let mut dictionaries = Vec::new();

        if let Some(ref wasm_src) = input.wasm {
            let orig_filename = wasm_src
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| {
                    PackError::Message(format!("invalid WASM filename: {}", wasm_src.display()))
                })?
                .to_owned();
            let raw_stem = wasm_src
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("app");
            let clean_stem = raw_stem.strip_suffix("_bg").unwrap_or(raw_stem);

            let (wasm_bytes, report) = optimize_wasm_cached(
                wasm_src,
                &assets_dir,
                clean_stem,
                &opts.wasm_opt,
                cache.as_ref(),
                &mut cache_stats,
            )?;
            warnings.extend(report.warnings.clone());

            let hash = content_hash_12(&wasm_bytes);
            let hashed_name = hashed_filename(clean_stem, &hash, "wasm");
            let rel_path = join_rel(assets_subdir, &hashed_name);
            let out_path = opts.out_dir.join(&rel_path);
            let sizes = write_asset_with_sidecars_cached(
                &out_path,
                &wasm_bytes,
                opts.precompress,
                cache.as_ref(),
                &mut cache_stats,
            )
            .map_err(|e| {
                PackError::Message(format!("failed to write {}: {e}", out_path.display()))
            })?;

            if let Some(ref history_dir) = opts.dictionary_history_dir
                && opts.precompress
            {
                let dict_opts = DictionaryOptions {
                    history_dir: history_dir.clone(),
                    max_history: opts.dictionary_history_limit,
                    quality: DCB_BROTLI_QUALITY,
                };
                dictionaries = generate_wasm_dictionaries(
                    &wasm_bytes,
                    clean_stem,
                    &hash,
                    &opts.out_dir,
                    assets_subdir,
                    &dict_opts,
                    cache.as_ref(),
                    &mut cache_stats,
                )?;
            }

            let integrity = opts.emit_sri.then(|| sri_sha384(&wasm_bytes));
            wasm_rewrite = Some(WasmUrlRewrite {
                from_filename: orig_filename,
                to_url: hashed_name,
            });
            wasm_record = Some(AssetRecord {
                path: rel_path,
                hash,
                raw_bytes: sizes.raw_bytes,
                gz_bytes: sizes.gz_bytes,
                br_bytes: sizes.br_bytes,
                integrity,
            });
            wasm_report = Some(report);
        }

        // 2. Flatten, rewrite WASM URLs, minify, hash, and precompress entry + chunks.
        let js_opts = JsBundleOptions {
            minify: opts.minify_js,
            wasm_rewrite,
        };
        let mut inlined_snippets = 0usize;
        let (entry_record, primary_inlined) = emit_js_asset(
            primary_entry,
            &opts.out_dir,
            assets_subdir,
            &js_opts,
            opts.precompress,
            opts.emit_sri,
            cache.as_ref(),
            &mut cache_stats,
        )?;
        inlined_snippets += primary_inlined;

        let mut chunk_records = Vec::new();
        for extra_js in input.entries.iter().skip(1).chain(input.chunks.iter()) {
            let (rec, n) = emit_js_asset(
                extra_js,
                &opts.out_dir,
                assets_subdir,
                &js_opts,
                opts.precompress,
                opts.emit_sri,
                cache.as_ref(),
                &mut cache_stats,
            )?;
            inlined_snippets += n;
            chunk_records.push(rec);
        }

        // 3. Content-hash extra static assets.
        let mut assets_map = BTreeMap::new();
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
            .map_err(|e| {
                PackError::Message(format!("failed to write {}: {e}", out_path.display()))
            })?;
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

        let manifest = AssetManifest {
            schema_version: ASSET_MANIFEST_SCHEMA_VERSION,
            entry: entry_record,
            chunks: chunk_records,
            wasm: wasm_record,
            assets: assets_map,
            dictionaries,
            fonts,
        };

        // 4. Write canonical `assets.manifest.json`.
        let manifest_path = if opts.write_manifest {
            let path = opts.out_dir.join(ASSET_MANIFEST_FILENAME);
            let json = manifest
                .to_json_pretty()
                .map_err(|e| PackError::Message(format!("failed to serialize manifest: {e}")))?;
            fs::write(&path, json).map_err(|e| {
                PackError::Message(format!("failed to write {}: {e}", path.display()))
            })?;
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

        // 6. Optional brotli size budget check.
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

    fn optimize_wasm_cached(
        wasm_src: &Path,
        assets_dir: &Path,
        clean_stem: &str,
        wasm_opts: &WasmOptOptions,
        cache: Option<&BuildCache>,
        stats: &mut CacheStats,
    ) -> Result<(Vec<u8>, WasmOptReport), PackError> {
        let raw_input = fs::read(wasm_src).map_err(|e| {
            PackError::Message(format!("failed to read WASM input {}: {e}", wasm_src.display()))
        })?;
        let input_bytes = raw_input.len() as u64;

        let cache_key = cache.map(|_| {
            let fp = wasm_opt_fingerprint(wasm_opts);
            step_cache_key("wasm-opt", &raw_input, &fp)
        });

        if let (Some(c), Some(key)) = (cache, cache_key.as_deref())
            && let Some((cached_bytes, meta)) = c.get_wasm_opt(key)
            && (!wasm_opts.sort_funcs || meta.sorted_funcs.is_some())
            && (!wasm_opts.run_wasm_opt || meta.wasm_opt_applied)
        {
            stats.wasm_opt_hits += 1;
            let output_bytes = cached_bytes.len() as u64;
            return Ok((
                cached_bytes,
                WasmOptReport {
                    sorted_funcs: meta.sorted_funcs,
                    wasm_opt_applied: meta.wasm_opt_applied,
                    input_bytes,
                    output_bytes,
                    warnings: Vec::new(),
                },
            ));
        }

        if cache.is_some() {
            stats.wasm_opt_misses += 1;
        }
        let seq = WORK_WASM_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_wasm = assets_dir.join(format!(
            ".{clean_stem}.opt-work-{}-{seq}.wasm",
            std::process::id()
        ));
        let report = match optimize_wasm(wasm_src, &tmp_wasm, wasm_opts) {
            Ok(report) => report,
            Err(err) => {
                let _ = fs::remove_file(&tmp_wasm);
                return Err(PackError::Message(err));
            }
        };
        let wasm_bytes = fs::read(&tmp_wasm).map_err(|e| {
            let _ = fs::remove_file(&tmp_wasm);
            PackError::Message(format!("failed to read optimized WASM: {e}"))
        })?;
        let _ = fs::remove_file(&tmp_wasm);

        let all_requested_tools_ran = (!wasm_opts.sort_funcs || report.sorted_funcs.is_some())
            && (!wasm_opts.run_wasm_opt || report.wasm_opt_applied);
        if all_requested_tools_ran
            && report.warnings.is_empty()
            && let (Some(c), Some(key)) = (cache, cache_key.as_deref())
        {
            let meta = CachedWasmOptMeta {
                sorted_funcs: report.sorted_funcs,
                wasm_opt_applied: report.wasm_opt_applied,
            };
            let _ = c.put_wasm_opt(key, &wasm_bytes, &meta);
        }

        Ok((wasm_bytes, report))
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_js_asset(
        js_src: &Path,
        out_dir: &Path,
        assets_subdir: &str,
        js_opts: &JsBundleOptions,
        precompress: bool,
        emit_sri: bool,
        cache: Option<&BuildCache>,
        stats: &mut CacheStats,
    ) -> Result<(AssetRecord, usize), PackError> {
        let bundled = bundle_esm_entry(js_src, js_opts)?;
        let stem = js_src
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("app");
        let bytes = bundled.code.as_bytes();
        let hash = content_hash_12(bytes);
        let hashed_name = hashed_filename(stem, &hash, "js");
        let rel_path = join_rel(assets_subdir, &hashed_name);
        let out_path = out_dir.join(&rel_path);
        let sizes = write_asset_with_sidecars_cached(
            &out_path,
            bytes,
            precompress,
            cache,
            stats,
        )
        .map_err(|e| {
            PackError::Message(format!("failed to write {}: {e}", out_path.display()))
        })?;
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

    fn join_rel(subdir: &str, filename: &str) -> String {
        if subdir.is_empty() {
            filename.to_owned()
        } else {
            format!("{subdir}/{filename}")
        }
    }
}

#[cfg(feature = "manifest")]
pub use font::{
    DEFAULT_INLINE_FONT_MAX_BYTES, FontAssetRecord, FontAssetSpec, FontDelivery, FontDisplay,
    FontPreload,
};
#[cfg(feature = "bundle")]
pub use pack::{BundleInput, ExtraAssetInput, PackError, PackOptions, PackResult, pack_web_bundle};
