//! WASM splitting, optimization, hashing, dictionary generation, and sidecar emission for
//! `pack_web_bundle`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::cache::{
    BuildCache, CacheStats, CachedWasmOptMeta, step_cache_key, wasm_opt_fingerprint,
};
use crate::compress::{
    content_hash_12, hashed_filename, sri_sha384, write_asset_with_sidecars_cached,
};
use crate::dictionary::{
    DCB_BROTLI_QUALITY, DictionaryOptions, generate_wasm_dictionaries,
};
use crate::js_bundle::WasmUrlRewrite;
use nativeview_web_delivery::manifest::{AssetRecord, DictionaryRecord};
use crate::pack::{PackError, PackOptions, join_rel};
use crate::wasm_opt::{WasmOptOptions, WasmOptReport, optimize_wasm};
use crate::wasm_split::{
    SPLIT_CHUNK_FILE_PREFIX, SPLIT_SHARED_CHUNK_ID, SPLIT_SHARED_FILE_STEM, SplitResult,
    may_contain_split_exports, split_wasm_module,
};

static WORK_WASM_SEQ: AtomicU64 = AtomicU64::new(1);

pub(crate) struct PackedWasmOutput {
    pub report: WasmOptReport,
    pub rewrite: WasmUrlRewrite,
    pub record: AssetRecord,
    pub wasm_chunks: BTreeMap<String, AssetRecord>,
    pub wasm_split_js_map: BTreeMap<String, String>,
    pub wasm_split_sri_map: BTreeMap<String, String>,
    pub wasm_split_shared_deps: BTreeSet<String>,
    pub dictionaries: Vec<DictionaryRecord>,
    pub warnings: Vec<String>,
}

pub(crate) fn pack_wasm_asset(
    wasm_src: &Path,
    assets_dir: &Path,
    assets_subdir: &str,
    opts: &PackOptions,
    cache: Option<&BuildCache>,
    cache_stats: &mut CacheStats,
) -> Result<PackedWasmOutput, PackError> {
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

    let raw_wasm = fs::read(wasm_src).map_err(|e| {
        PackError::Message(format!("failed to read WASM input {}: {e}", wasm_src.display()))
    })?;

    let (primary_raw, split_shared, split_chunks) =
        if opts.enable_wasm_split && may_contain_split_exports(&raw_wasm) {
            match split_wasm_module(&raw_wasm) {
                Ok(SplitResult::Unsplit) => (raw_wasm, None, BTreeMap::new()),
                Ok(SplitResult::Split(out)) => (out.primary, out.shared, out.chunks),
                Err(err) => return Err(PackError::Message(err.to_string())),
            }
        } else {
            (raw_wasm, None, BTreeMap::new())
        };

    let mut warnings = Vec::new();
    let (wasm_bytes, report) = optimize_wasm_bytes_cached(
        &primary_raw,
        assets_dir,
        clean_stem,
        &opts.wasm_opt,
        cache,
        cache_stats,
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
        cache,
        cache_stats,
    )
    .map_err(|e| PackError::Message(format!("failed to write {}: {e}", out_path.display())))?;

    let mut dictionaries = Vec::new();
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
            cache,
            cache_stats,
        )?;
    }

    let integrity = opts.emit_sri.then(|| sri_sha384(&wasm_bytes));
    let rewrite = WasmUrlRewrite {
        from_filename: orig_filename,
        to_url: hashed_name,
    };
    let record = AssetRecord {
        path: rel_path,
        hash,
        raw_bytes: sizes.raw_bytes,
        gz_bytes: sizes.gz_bytes,
        br_bytes: sizes.br_bytes,
        integrity,
    };

    let mut wasm_chunks = BTreeMap::new();
    let mut wasm_split_js_map = BTreeMap::new();
    let mut wasm_split_sri_map = BTreeMap::new();
    let mut wasm_split_shared_deps = BTreeSet::new();

    if let Some(shared_out) = split_shared {
        let (shared_bytes, shared_report) = optimize_wasm_bytes_cached(
            &shared_out.wasm,
            assets_dir,
            SPLIT_SHARED_FILE_STEM,
            &opts.wasm_opt,
            cache,
            cache_stats,
        )?;
        warnings.extend(shared_report.warnings);

        let shared_hash = content_hash_12(&shared_bytes);
        let shared_hashed_name = hashed_filename(SPLIT_SHARED_FILE_STEM, &shared_hash, "wasm");
        let shared_rel_path = join_rel(assets_subdir, &shared_hashed_name);
        let shared_out_path = opts.out_dir.join(&shared_rel_path);
        let shared_sizes = write_asset_with_sidecars_cached(
            &shared_out_path,
            &shared_bytes,
            opts.precompress,
            cache,
            cache_stats,
        )
        .map_err(|e| {
            PackError::Message(format!("failed to write {}: {e}", shared_out_path.display()))
        })?;
        let shared_integrity = opts.emit_sri.then(|| sri_sha384(&shared_bytes));
        if let Some(ref sri) = shared_integrity {
            wasm_split_sri_map.insert(SPLIT_SHARED_CHUNK_ID.to_owned(), sri.clone());
        }
        wasm_split_js_map.insert(SPLIT_SHARED_CHUNK_ID.to_owned(), shared_hashed_name);
        wasm_chunks.insert(
            SPLIT_SHARED_CHUNK_ID.to_owned(),
            AssetRecord {
                path: shared_rel_path,
                hash: shared_hash,
                raw_bytes: shared_sizes.raw_bytes,
                gz_bytes: shared_sizes.gz_bytes,
                br_bytes: shared_sizes.br_bytes,
                integrity: shared_integrity,
            },
        );
    }

    for (chunk_id, chunk_out) in split_chunks {
        if chunk_out.depends_on_shared {
            wasm_split_shared_deps.insert(chunk_id.clone());
        }
        let chunk_stem = format!("{SPLIT_CHUNK_FILE_PREFIX}{chunk_id}");
        let (chunk_bytes, chunk_report) = optimize_wasm_bytes_cached(
            &chunk_out.wasm,
            assets_dir,
            &chunk_stem,
            &opts.wasm_opt,
            cache,
            cache_stats,
        )?;
        warnings.extend(chunk_report.warnings);

        let chunk_hash = content_hash_12(&chunk_bytes);
        let chunk_hashed_name = hashed_filename(&chunk_stem, &chunk_hash, "wasm");
        let chunk_rel_path = join_rel(assets_subdir, &chunk_hashed_name);
        let chunk_out_path = opts.out_dir.join(&chunk_rel_path);
        let chunk_sizes = write_asset_with_sidecars_cached(
            &chunk_out_path,
            &chunk_bytes,
            opts.precompress,
            cache,
            cache_stats,
        )
        .map_err(|e| {
            PackError::Message(format!("failed to write {}: {e}", chunk_out_path.display()))
        })?;
        let chunk_integrity = opts.emit_sri.then(|| sri_sha384(&chunk_bytes));
        if let Some(ref sri) = chunk_integrity {
            wasm_split_sri_map.insert(chunk_id.clone(), sri.clone());
        }

        wasm_split_js_map.insert(chunk_id.clone(), chunk_hashed_name);
        wasm_chunks.insert(
            chunk_id,
            AssetRecord {
                path: chunk_rel_path,
                hash: chunk_hash,
                raw_bytes: chunk_sizes.raw_bytes,
                gz_bytes: chunk_sizes.gz_bytes,
                br_bytes: chunk_sizes.br_bytes,
                integrity: chunk_integrity,
            },
        );
    }

    Ok(PackedWasmOutput {
        report,
        rewrite,
        record,
        wasm_chunks,
        wasm_split_js_map,
        wasm_split_sri_map,
        wasm_split_shared_deps,
        dictionaries,
        warnings,
    })
}

fn optimize_wasm_bytes_cached(
    raw_input: &[u8],
    assets_dir: &Path,
    clean_stem: &str,
    wasm_opts: &WasmOptOptions,
    cache: Option<&BuildCache>,
    stats: &mut CacheStats,
) -> Result<(Vec<u8>, WasmOptReport), PackError> {
    let input_bytes = raw_input.len() as u64;

    if !wasm_opts.sort_funcs && !wasm_opts.run_wasm_opt {
        return Ok((
            raw_input.to_vec(),
            WasmOptReport {
                sorted_funcs: None,
                wasm_opt_applied: false,
                input_bytes,
                output_bytes: input_bytes,
                warnings: Vec::new(),
            },
        ));
    }

    let cache_key = cache.map(|_| {
        let fp = wasm_opt_fingerprint(wasm_opts);
        step_cache_key("wasm-opt", raw_input, &fp)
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
    let pid = std::process::id();
    let tmp_in = assets_dir.join(format!(".{clean_stem}.opt-in-{pid}-{seq}.wasm"));
    let tmp_out = assets_dir.join(format!(".{clean_stem}.opt-out-{pid}-{seq}.wasm"));
    fs::write(&tmp_in, raw_input).map_err(|e| {
        PackError::Message(format!(
            "failed to write temp WASM {}: {e}",
            tmp_in.display()
        ))
    })?;

    let report = match optimize_wasm(&tmp_in, &tmp_out, wasm_opts) {
        Ok(report) => report,
        Err(err) => {
            let _ = fs::remove_file(&tmp_in);
            let _ = fs::remove_file(&tmp_out);
            return Err(PackError::Message(err));
        }
    };
    let wasm_bytes = fs::read(&tmp_out).map_err(|e| {
        let _ = fs::remove_file(&tmp_in);
        let _ = fs::remove_file(&tmp_out);
        PackError::Message(format!("failed to read optimized WASM: {e}"))
    })?;
    let _ = fs::remove_file(&tmp_in);
    let _ = fs::remove_file(&tmp_out);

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
