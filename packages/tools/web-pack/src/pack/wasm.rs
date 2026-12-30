//! WASM splitting, optimization, hashing, dictionary generation, and sidecar emission for
//! `pack_web_bundle`.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::cache::{CachedWasmOptMeta, step_cache_key, wasm_opt_fingerprint};
use crate::dictionary::{DCB_BROTLI_QUALITY, DictionaryHistory, DictionaryOptions};
use crate::html::asset_filename;
use crate::js_bundle::WasmUrlRewrite;
use nativeview_web_delivery::manifest::{AssetRecord, DictionaryRecord};
use crate::pack::{AssetWriter, PackError, PackOptions, bundle_scope_key};
use crate::wasm_opt::{
    TempFile, WasmDebugInfo, WasmOptOptions, WasmOptReport, optimize_wasm, resolve_source_map_url,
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
    /// Waits for the finished build before it records `wasm`.
    pub dictionary_history: Option<DictionaryHistory>,
    /// Bytes of the packed Primary module.
    pub wasm: Vec<u8>,
    pub warnings: Vec<String>,
}

pub(crate) fn pack_wasm_asset(
    wasm_src: &Path,
    opts: &PackOptions,
    writer: &mut AssetWriter<'_>,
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

    let mut warnings = Vec::new();
    let split_dir = writer
        .cache
        .map(|c| {
            let key = bundle_scope_key(
                "wasm-split",
                &writer.assets_dir(),
                opts.assets_subdir.trim_matches('/'),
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
            writer.stats.split_hits += delta.reused.len();
            writer.stats.split_misses += delta.emitted.len();
            warnings.extend(delta.cache_error.map(split_cache_warning));
            split
        } else {
            split_wasm_module_with_options(&raw_wasm, &opts.wasm_split)
                .map_err(|e| PackError::Message(e.to_string()))?
        }
    } else {
        let cleared = split_dir.as_deref().and_then(clear_split_cache);
        warnings.extend(cleared.map(split_cache_warning));
        SplitResult::Unsplit
    };
    let (primary_raw, split_shared_order, split_shared_chunks, split_chunks) = match split {
        SplitResult::Unsplit => (raw_wasm, Vec::new(), BTreeMap::new(), BTreeMap::new()),
        SplitResult::Split(out) => (out.primary, out.shared_order, out.shared_chunks, out.chunks),
    };

    let mut source_maps = BTreeMap::new();
    let (primary_unit, report) =
        emit_wasm_unit(&primary_raw, clean_stem, false, opts, writer, &mut source_maps)?;
    warnings.extend(report.warnings.clone());
    let wasm = primary_unit.bytes;
    let record = primary_unit.record;

    let mut dictionaries = Vec::new();
    let mut dictionary_history = None;
    if let Some(ref history_dir) = opts.dictionary_history_dir
        && opts.precompress
    {
        match DictionaryHistory::open(&DictionaryOptions {
            history_dir: history_dir.clone(),
            max_history: opts.dictionary_history_limit,
            quality: DCB_BROTLI_QUALITY,
        }) {
            Ok(history) => {
                dictionaries = history.emit_deltas(&wasm, clean_stem, &record.hash, writer)?;
                dictionary_history = Some(history);
            }
            Err(e) => warnings.push(format!("skipped dictionary deltas: {e}")),
        }
    }

    let rewrite = WasmUrlRewrite {
        from_filename: orig_filename,
        to_url: asset_filename(&record.path).to_owned(),
    };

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
        let (shared_unit, shared_report) =
            emit_wasm_unit(&shared_out.wasm, &stem, true, opts, writer, &mut source_maps)?;
        warnings.extend(shared_report.warnings);

        if let Some(ref sri) = shared_unit.record.integrity {
            wasm_split_sri_map.insert(shared_id.clone(), sri.clone());
        }
        let file = asset_filename(&shared_unit.record.path).to_owned();
        wasm_split_js_map.insert(shared_id.clone(), file);
        wasm_chunks.insert(shared_id, shared_unit.record);
    }

    for (chunk_id, chunk_out) in split_chunks {
        if !chunk_out.shared_deps.is_empty() {
            wasm_split_chunk_deps.insert(chunk_id.clone(), chunk_out.shared_deps);
        }
        let chunk_stem = format!("{SPLIT_CHUNK_FILE_PREFIX}{chunk_id}");
        let (chunk_unit, chunk_report) =
            emit_wasm_unit(&chunk_out.wasm, &chunk_stem, true, opts, writer, &mut source_maps)?;
        warnings.extend(chunk_report.warnings);

        if let Some(ref sri) = chunk_unit.record.integrity {
            wasm_split_sri_map.insert(chunk_id.clone(), sri.clone());
        }
        let file = asset_filename(&chunk_unit.record.path).to_owned();
        wasm_split_js_map.insert(chunk_id.clone(), file);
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
        dictionary_history,
        wasm,
        warnings,
    })
}

fn split_cache_warning(error: String) -> String {
    format!("the wasm-split cache is out of date and only costs the next build time: {error}")
}

struct EmittedWasmUnit {
    bytes: Vec<u8>,
    record: AssetRecord,
}

fn emit_wasm_unit(
    raw_input: &[u8],
    stem: &str,
    is_chunk: bool,
    opts: &PackOptions,
    writer: &mut AssetWriter<'_>,
    source_maps: &mut BTreeMap<String, AssetRecord>,
) -> Result<(EmittedWasmUnit, WasmOptReport), PackError> {
    let OptimizedWasm {
        mut bytes,
        source_map,
        report,
    } = optimize_wasm_bytes_cached(raw_input, stem, &opts.wasm_opt, writer)?;

    if let Some(map_bytes) = source_map {
        let map = writer.emit(stem, "wasm.map", &map_bytes)?;
        let configured_url = match &opts.wasm_opt.debug_info {
            WasmDebugInfo::SourceMap { source_map_url } => source_map_url.as_deref(),
            _ => None,
        };
        let url = resolve_source_map_url(configured_url, asset_filename(&map.path), is_chunk)
            .map_err(PackError::Message)?;
        bytes = rewrite_source_mapping_url(&bytes, &url).map_err(PackError::Message)?;
        source_maps.insert(format!("{stem}.wasm.map"), map);
    }

    let record = writer.emit(stem, "wasm", &bytes)?;
    Ok((EmittedWasmUnit { bytes, record }, report))
}

struct OptimizedWasm {
    bytes: Vec<u8>,
    source_map: Option<Vec<u8>>,
    report: WasmOptReport,
}

fn optimize_wasm_bytes_cached(
    raw_input: &[u8],
    clean_stem: &str,
    wasm_opts: &WasmOptOptions,
    writer: &mut AssetWriter<'_>,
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

    let cache = writer.cache;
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
        writer.stats.wasm_opt_hits += 1;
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
        writer.stats.wasm_opt_misses += 1;
    }
    let seq = WORK_WASM_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let dir = writer.scratch_dir();
    let input = TempFile(dir.join(format!(".{clean_stem}.opt-in-{pid}-{seq}.wasm")));
    let output = TempFile(dir.join(format!(".{clean_stem}.opt-out-{pid}-{seq}.wasm")));
    fs::write(&input.0, raw_input).map_err(|e| {
        PackError::Message(format!("failed to write temp WASM {}: {e}", input.0.display()))
    })?;
    let mut report =
        optimize_wasm(&input.0, &output.0, wasm_opts).map_err(PackError::Message)?;
    let map_bytes = match report.source_map_path.take().map(TempFile) {
        Some(map) => Some(fs::read(&map.0).map_err(|e| {
            PackError::Message(format!("failed to read source map {}: {e}", map.0.display()))
        })?),
        None => None,
    };
    let wasm_bytes = fs::read(&output.0)
        .map_err(|e| PackError::Message(format!("failed to read optimized WASM: {e}")))?;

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
