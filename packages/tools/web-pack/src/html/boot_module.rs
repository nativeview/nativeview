//! Zero-WASM / dual-engine ES module boot wrapper generator and emitter.

use std::collections::BTreeMap;
use std::path::Path;

use nativeview_web_delivery::manifest::{AssetRecord, JsFallbackAssets};

use crate::PackError;
use crate::compress::{content_hash_12, hashed_filename, sri_sha384, write_asset_with_sidecars};
use crate::pack::join_rel;

/// Renders a compact ES module boot wrapper (`~250–350 B`) that:
/// - In dual mode (`wasm_entry_specifier: Some(...)`): dynamically imports the packed WASM entry
///   when `typeof WebAssembly === "object"` (fetching 0 bytes of fallback JS), and otherwise loads
///   `fallback.shim` then `fallback.app` with SRI and invokes `globalThis.__rt.initWbg()`.
/// - In JS-only mode (`wasm_entry_specifier: None`): skips WebAssembly entirely and loads
///   `fallback.shim` + `fallback.app` with SRI before invoking `globalThis.__rt.initWbg()`.
pub fn render_js_fallback_boot_module(
    wasm_entry_specifier: Option<&str>,
    fallback: &JsFallbackAssets,
) -> String {
    let shim_file = asset_filename(&fallback.shim.path);
    let app_file = asset_filename(&fallback.app.path);
    let is_esm_split = !fallback.chunks.is_empty() || fallback.shared.is_some();
    if is_esm_split {
        let mut chunk_files: BTreeMap<String, String> = BTreeMap::new();
        let mut chunk_sri: BTreeMap<String, String> = BTreeMap::new();
        for (id, rec) in &fallback.chunks {
            chunk_files.insert(id.clone(), format!("./{}", asset_filename(&rec.path)));
            if let Some(ref integrity) = rec.integrity {
                chunk_sri.insert(id.clone(), integrity.clone());
            }
        }
        let loader = crate::js_codegen::render_js_chunk_loader_js(&chunk_files, &chunk_sri);
        let mut preloads = String::new();
        for rec in [&fallback.shim, &fallback.app] {
            if let Some(ref sri) = rec.integrity
                && !sri.is_empty()
            {
                let u = js_string_literal(&format!("./{}", asset_filename(&rec.path)));
                let i = js_string_literal(sri);
                preloads.push_str(&format!("p({u},{i});"));
            }
        }
        let shared_preload = fallback
            .shared
            .as_ref()
            .and_then(|rec| {
                let sri = rec.integrity.as_deref().filter(|s| !s.is_empty())?;
                let u = js_string_literal(&format!("./{}", asset_filename(&rec.path)));
                let i = js_string_literal(sri);
                Some(format!("p({u},{i});"))
            })
            .unwrap_or_default();
        let app_url = js_string_literal(&format!("./{app_file}"));
        let preload_helper = if preloads.is_empty() && shared_preload.is_empty() {
            ""
        } else {
            "const p=(u,i)=>{if(typeof document===\"undefined\")return;const k=document.createElement(\"link\");k.rel=\"modulepreload\";k.href=new URL(u,import.meta.url).href;k.integrity=i;k.crossOrigin=\"anonymous\";document.head.appendChild(k);};"
        };
        let boot_once = format!(
            "let booted;\
             const boot=async()=>{{const {{h,b}}=__nvInstallJsChunks();\
             try{{{preloads}await import({app_url});\
             return{{h,b,exp:globalThis.__rt.initWbg()}};}}\
             catch(e){{h._bundles?.delete(b.id);throw e;}}}};"
        );
        let boot_body = format!(
            "globalThis.__nvWebEngine=\"js\";\
             const {{h,b,exp}}=await(booted??=boot().catch((e)=>{{booted=undefined;throw e;}}));\
             const todo=(h._initialChunks||[]).filter((id)=>b.hasChunk(id)&&!b.isChunkLoaded(id));\
             if(todo.length){{{shared_preload}await Promise.all(todo.map((id)=>h.loadChunk(id,b.id)));}}\
             return exp;"
        );
        return match wasm_entry_specifier {
            Some(wasm_spec) => {
                let escaped_wasm = js_string_literal(wasm_spec);
                format!(
                    "{loader}{preload_helper}{boot_once}export default async function init(a){{if(typeof WebAssembly===\"object\"){{globalThis.__nvWebEngine=\"wasm\";const m=await import({escaped_wasm});await m.default(a);return m;}}{boot_body}}}\n"
                )
            }
            None => format!(
                "{loader}{preload_helper}{boot_once}export default async function init(){{{boot_body}}}\n"
            ),
        };
    }

    let shim_call = format_load_call(&format!("./{shim_file}"), fallback.shim.integrity.as_deref());
    let app_call = format_load_call(&format!("./{app_file}"), fallback.app.integrity.as_deref());
    let loader = "const l=(u,i)=>new Promise((r,j)=>{const s=document.createElement(\"script\");s.src=new URL(u,import.meta.url).href;if(i){s.integrity=i;s.crossOrigin=\"anonymous\";}s.onload=r;s.onerror=j;document.head.appendChild(s);});";
    match wasm_entry_specifier {
        Some(wasm_spec) => {
            let escaped_wasm = js_string_literal(wasm_spec);
            format!(
                "{loader}export default async function init(a){{if(typeof WebAssembly===\"object\"){{globalThis.__nvWebEngine=\"wasm\";const m=await import({escaped_wasm});await m.default(a);return m;}}globalThis.__nvWebEngine=\"js\";if(globalThis.__wbg_exports)return globalThis.__wbg_exports;await {shim_call};await {app_call};return globalThis.__rt.initWbg();}}\n"
            )
        }
        None => format!(
            "{loader}export default async function init(){{globalThis.__nvWebEngine=\"js\";if(globalThis.__wbg_exports)return globalThis.__wbg_exports;await {shim_call};await {app_call};return globalThis.__rt.initWbg();}}\n"
        ),
    }
}

/// Emits the hashed boot wrapper module `<assets_subdir>/<lib_stem>.boot.<12hex>.js` (plus
/// optional `.br`/`.gz` sidecars and `sha384-` SRI) and returns its [`AssetRecord`].
#[allow(clippy::too_many_arguments)]
pub fn emit_js_fallback_boot_module(
    out_dir: &Path,
    assets_subdir: &str,
    lib_stem: &str,
    wasm_entry_specifier: Option<&str>,
    fallback: &JsFallbackAssets,
    precompress: bool,
    emit_sri: bool,
) -> Result<AssetRecord, PackError> {
    let code = render_js_fallback_boot_module(wasm_entry_specifier, fallback);
    let bytes = code.as_bytes();
    let hash = content_hash_12(bytes);
    let filename = hashed_filename(&format!("{lib_stem}.boot"), &hash, "js");
    let rel_path = join_rel(assets_subdir.trim_matches('/'), &filename);
    let out_path = out_dir.join(&rel_path);
    let sizes = write_asset_with_sidecars(&out_path, bytes, precompress)
        .map_err(|e| PackError::Message(format!("failed to write {}: {e}", out_path.display())))?;
    let integrity = emit_sri.then(|| sri_sha384(bytes));
    Ok(AssetRecord {
        path: rel_path,
        hash,
        raw_bytes: sizes.raw_bytes,
        gz_bytes: sizes.gz_bytes,
        br_bytes: sizes.br_bytes,
        integrity,
    })
}

pub(crate) fn asset_filename(rel_path: &str) -> &str {
    rel_path.rsplit('/').next().unwrap_or(rel_path)
}

fn js_string_literal(raw: &str) -> String {
    serde_json::to_string(raw)
        .unwrap_or_else(|_| "\"\"".to_owned())
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

fn format_load_call(rel_url: &str, sri: Option<&str>) -> String {
    let u = js_string_literal(rel_url);
    match sri {
        Some(integrity) if !integrity.is_empty() => format!("l({u},{})", js_string_literal(integrity)),
        _ => format!("l({u})"),
    }
}
