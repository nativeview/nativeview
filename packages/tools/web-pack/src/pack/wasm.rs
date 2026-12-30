//! WASM splitting, optimization, hashing, dictionary generation, and sidecar emission for
//! `pack_web_bundle`.

use std::collections::BTreeMap;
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
use crate::pack::{PackError, PackOptions, bundle_scope_key, join_rel};
use crate::wasm_opt::{
    WasmDebugInfo, WasmOptOptions, WasmOptReport, optimize_wasm, resolve_source_map_url,
    rewrite_source_mapping_url,
};
use crate::wasm_split::{
    SPLIT_CHUNK_FILE_PREFIX, SplitResult, may_contain_split_exports, shared_file_stem,
    clear_split_cache, split_wasm_module_incremental, split_wasm_module_with_options,
};

static WORK_WASM_SEQ: AtomicU64 = AtomicU64::new(1);

pub(crate) struct PackedWasmOutput {
    pub report: WasmOptReport,
    pub rewrite: WasmUrlRewrite,
    pub record: AssetRecord,
    pub wasm_chunks: BTreeMap<String, AssetRecord>,
    pub wasm_split_js_map: BTreeMap<String, String>,
    pub wasm_split_sri_map: BTreeMap<String, String>,
    pub wasm_split_chunk_deps: BTreeMap<String, Vec<String>>,
    pub source_maps: BTreeMap<String, AssetRecord>,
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

    let split_dir = cache
        .map(|c| {
            let key = bundle_scope_key(
                "wasm-split",
                assets_dir,
                assets_subdir,
                opts.cache_scope.as_deref(),
                &orig_filename,
            )?;
            Ok::<_, std::io::Error>(c.root().join("wasm-split").join(key))
        })
        .transpose()
        .map_err(|e| PackError::Message(format!("failed to resolve split cache scope: {e}")))?;
    let split = if opts.enable_wasm_split && may_contain_split_exports(&raw_wasm) {
        if let Some(dir) = &split_dir {
            let (split, delta) = split_wasm_module_incremental(&raw_wasm, &opts.wasm_split, dir)
                .map_err(|e| PackError::Message(e.to_string()))?;
            cache_stats.split_hits += delta.reused.len();
            cache_stats.split_misses += delta.emitted.len();
            split
        } else {
            split_wasm_module_with_options(&raw_wasm, &opts.wasm_split)
                .map_err(|e| PackError::Message(e.to_string()))?
        }
    } else {
        if let Some(dir) = &split_dir
            && dir.symlink_metadata().is_ok_and(|m| m.is_dir())
        {
            clear_split_cache(dir).map_err(|e| PackError::Message(e.to_string()))?;
        }
        SplitResult::Unsplit
    };
    let (primary_raw, split_shared_order, split_shared_chunks, split_chunks) = match split {
        SplitResult::Unsplit => (raw_wasm, Vec::new(), BTreeMap::new(), BTreeMap::new()),
        SplitResult::Split(out) => (out.primary, out.shared_order, out.shared_chunks, out.chunks),
    };

    let mut warnings = Vec::new();
    let mut source_maps = BTreeMap::new();
    let (primary_unit, report) = emit_wasm_unit(
        &primary_raw,
        assets_dir,
        assets_subdir,
        clean_stem,
        false,
        opts,
        cache,
        cache_stats,
        &mut source_maps,
    )?;
    warnings.extend(report.warnings.clone());
    let wasm_bytes = primary_unit.bytes;
    let hash = primary_unit.record.hash.clone();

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

    let rewrite = WasmUrlRewrite {
        from_filename: orig_filename,
        to_url: primary_unit.hashed_name,
    };
    let record = primary_unit.record;

    let mut wasm_chunks = BTreeMap::new();
    let mut wasm_split_js_map = BTreeMap::new();
    let mut wasm_split_sri_map = BTreeMap::new();
    let mut wasm_split_chunk_deps: BTreeMap<String, Vec<String>> = BTreeMap::new();

    for shared_id in split_shared_order {
        let Some(shared_out) = split_shared_chunks.get(&shared_id) else {
            continue;
        };
        if !shared_out.shared_deps.is_empty() {
            wasm_split_chunk_deps.insert(shared_id.clone(), shared_out.shared_deps.clone());
        }
        let stem = shared_file_stem(&shared_id);
        let (shared_unit, shared_report) = emit_wasm_unit(
            &shared_out.wasm,
            assets_dir,
            assets_subdir,
            &stem,
            true,
            opts,
            cache,
            cache_stats,
            &mut source_maps,
        )?;
        warnings.extend(shared_report.warnings);

        if let Some(ref sri) = shared_unit.record.integrity {
            wasm_split_sri_map.insert(shared_id.clone(), sri.clone());
        }
        wasm_split_js_map.insert(shared_id.clone(), shared_unit.hashed_name);
        wasm_chunks.insert(shared_id, shared_unit.record);
    }

    for (chunk_id, chunk_out) in split_chunks {
        if !chunk_out.shared_deps.is_empty() {
            wasm_split_chunk_deps.insert(chunk_id.clone(), chunk_out.shared_deps);
        }
        let chunk_stem = format!("{SPLIT_CHUNK_FILE_PREFIX}{chunk_id}");
        let (chunk_unit, chunk_report) = emit_wasm_unit(
            &chunk_out.wasm,
            assets_dir,
            assets_subdir,
            &chunk_stem,
            true,
            opts,
            cache,
            cache_stats,
            &mut source_maps,
        )?;
        warnings.extend(chunk_report.warnings);

        if let Some(ref sri) = chunk_unit.record.integrity {
            wasm_split_sri_map.insert(chunk_id.clone(), sri.clone());
        }
        wasm_split_js_map.insert(chunk_id.clone(), chunk_unit.hashed_name);
        wasm_chunks.insert(chunk_id, chunk_unit.record);
    }

    Ok(PackedWasmOutput {
        report,
        rewrite,
        record,
        wasm_chunks,
        wasm_split_js_map,
        wasm_split_sri_map,
        wasm_split_chunk_deps,
        source_maps,
        dictionaries,
        warnings,
    })
}

struct EmittedWasmUnit {
    bytes: Vec<u8>,
    hashed_name: String,
    record: AssetRecord,
}

#[allow(clippy::too_many_arguments)]
fn emit_wasm_unit(
    raw_input: &[u8],
    assets_dir: &Path,
    assets_subdir: &str,
    stem: &str,
    is_chunk: bool,
    opts: &PackOptions,
    cache: Option<&BuildCache>,
    cache_stats: &mut CacheStats,
    source_maps: &mut BTreeMap<String, AssetRecord>,
) -> Result<(EmittedWasmUnit, WasmOptReport), PackError> {
    let OptimizedWasm {
        bytes: mut wasm_bytes,
        source_map: maybe_map,
        report,
    } = optimize_wasm_bytes_cached(
        raw_input,
        assets_dir,
        stem,
        &opts.wasm_opt,
        cache,
        cache_stats,
    )?;

    if let Some(map_bytes) = maybe_map {
        let map_hash = content_hash_12(&map_bytes);
        let map_hashed_name = hashed_filename(stem, &map_hash, "wasm.map");
        let configured_url = match &opts.wasm_opt.debug_info {
            WasmDebugInfo::SourceMap { source_map_url } => source_map_url.as_deref(),
            _ => None,
        };
        let resolved_url = resolve_source_map_url(configured_url, &map_hashed_name, is_chunk)
            .map_err(PackError::Message)?;
        wasm_bytes =
            rewrite_source_mapping_url(&wasm_bytes, &resolved_url).map_err(PackError::Message)?;

        let map_rel_path = join_rel(assets_subdir, &map_hashed_name);
        let map_out_path = opts.out_dir.join(&map_rel_path);
        let map_sizes = write_asset_with_sidecars_cached(
            &map_out_path,
            &map_bytes,
            opts.precompress,
            cache,
            cache_stats,
        )
        .map_err(|e| {
            PackError::Message(format!("failed to write {}: {e}", map_out_path.display()))
        })?;
        let map_integrity = opts.emit_sri.then(|| sri_sha384(&map_bytes));
        let map_key = format!("{stem}.wasm.map");
        source_maps.insert(
            map_key,
            AssetRecord {
                path: map_rel_path,
                hash: map_hash,
                raw_bytes: map_sizes.raw_bytes,
                gz_bytes: map_sizes.gz_bytes,
                br_bytes: map_sizes.br_bytes,
                integrity: map_integrity,
            },
        );
    }

    let hash = content_hash_12(&wasm_bytes);
    let hashed_name = hashed_filename(stem, &hash, "wasm");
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
    let integrity = opts.emit_sri.then(|| sri_sha384(&wasm_bytes));

    Ok((
        EmittedWasmUnit {
            bytes: wasm_bytes,
            hashed_name,
            record: AssetRecord {
                path: rel_path,
                hash,
                raw_bytes: sizes.raw_bytes,
                gz_bytes: sizes.gz_bytes,
                br_bytes: sizes.br_bytes,
                integrity,
            },
        },
        report,
    ))
}

struct OptimizedWasm {
    bytes: Vec<u8>,
    source_map: Option<Vec<u8>>,
    report: WasmOptReport,
}

fn optimize_wasm_bytes_cached(
    raw_input: &[u8],
    assets_dir: &Path,
    clean_stem: &str,
    wasm_opts: &WasmOptOptions,
    cache: Option<&BuildCache>,
    stats: &mut CacheStats,
) -> Result<OptimizedWasm, PackError> {
    let input_bytes = raw_input.len() as u64;
    let should_sort = wasm_opts.sort_funcs && !wasm_opts.debug_info.preserves_debug_info();

    if !should_sort && !wasm_opts.run_wasm_opt {
        return Ok(OptimizedWasm {
            bytes: raw_input.to_vec(),
            source_map: None,
            report: WasmOptReport {
                sorted_funcs: None,
                wasm_opt_applied: false,
                input_bytes,
                output_bytes: input_bytes,
                source_map_path: None,
                source_map_bytes: None,
                warnings: Vec::new(),
            },
        });
    }

    let cache_key = cache.map(|_| {
        let fp = wasm_opt_fingerprint(wasm_opts);
        step_cache_key("wasm-opt", raw_input, &fp)
    });

    if let (Some(c), Some(key)) = (cache, cache_key.as_deref())
        && let Some((cached_bytes, cached_map, meta)) = c.get_wasm_opt_with_map(key)
        && (!should_sort || meta.sorted_funcs.is_some())
        && (!wasm_opts.run_wasm_opt || meta.wasm_opt_applied)
        && (!wasm_opts.debug_info.emits_source_map() || !wasm_opts.run_wasm_opt || meta.has_source_map)
    {
        stats.wasm_opt_hits += 1;
        let output_bytes = cached_bytes.len() as u64;
        let source_map_bytes = cached_map.as_ref().map(|m| m.len() as u64);
        return Ok(OptimizedWasm {
            bytes: cached_bytes,
            source_map: cached_map,
            report: WasmOptReport {
                sorted_funcs: meta.sorted_funcs,
                wasm_opt_applied: meta.wasm_opt_applied,
                input_bytes,
                output_bytes,
                source_map_path: None,
                source_map_bytes,
                warnings: Vec::new(),
            },
        });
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

    let mut report = match optimize_wasm(&tmp_in, &tmp_out, wasm_opts) {
        Ok(report) => report,
        Err(err) => {
            let _ = fs::remove_file(&tmp_in);
            let _ = fs::remove_file(&tmp_out);
            return Err(PackError::Message(err));
        }
    };
    let map_tmp_path = report.source_map_path.take();
    let map_bytes = match map_tmp_path.as_deref() {
        Some(p) => {
            let bytes = fs::read(p).map_err(|e| {
                let _ = fs::remove_file(&tmp_in);
                let _ = fs::remove_file(&tmp_out);
                let _ = fs::remove_file(p);
                PackError::Message(format!("failed to read emitted source map {}: {e}", p.display()))
            })?;
            let _ = fs::remove_file(p);
            Some(bytes)
        }
        None => None,
    };
    let wasm_bytes = fs::read(&tmp_out).map_err(|e| {
        let _ = fs::remove_file(&tmp_in);
        let _ = fs::remove_file(&tmp_out);
        PackError::Message(format!("failed to read optimized WASM: {e}"))
    })?;
    let _ = fs::remove_file(&tmp_in);
    let _ = fs::remove_file(&tmp_out);

    let all_requested_tools_ran = (!should_sort || report.sorted_funcs.is_some())
        && (!wasm_opts.run_wasm_opt || report.wasm_opt_applied);
    if all_requested_tools_ran
        && report.warnings.is_empty()
        && let (Some(c), Some(key)) = (cache, cache_key.as_deref())
    {
        let meta = CachedWasmOptMeta {
            sorted_funcs: report.sorted_funcs,
            wasm_opt_applied: report.wasm_opt_applied,
            has_source_map: map_bytes.is_some(),
        };
        let _ = c.put_wasm_opt_with_map(key, &wasm_bytes, map_bytes.as_deref(), &meta);
    }

    Ok(OptimizedWasm {
        bytes: wasm_bytes,
        source_map: map_bytes,
        report,
    })
}
