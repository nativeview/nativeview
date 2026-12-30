//! `nativeview-web-pack` integration for standalone web PWA and MV3 extension builds
//! (`nv build -t web --release` and fast dev flattening for `nv dev --web`).

use std::fs;
use std::path::Path;

use nativeview_cli::manifest::{WebExtensionSection, WebSection};
use nativeview_web_delivery::boot_plan::{PreconnectOrigin, SpeculationPolicy, WebBootPlan};
use nativeview_web_pack::font::FontAssetSpec;
use nativeview_web_pack::hosting::{HostingAdapter, HostingConfigOptions};
use nativeview_web_pack::html::{
    rewrite_pkg_entry_specifiers, rewrite_standalone_html_with_plan,
};
use nativeview_web_pack::image_pipeline::{ImagePipelineConfig, ImageSourceInput};
use nativeview_web_pack::js_bundle::{JsBundleOptions, bundle_esm_entry};
use nativeview_web_delivery::manifest::{ASSET_MANIFEST_FILENAME, AssetManifest};
use nativeview_web_pack::bindgen::Bindings;
use nativeview_web_pack::{PackOptions, pack_web_bundle};

use crate::cargo_env::LogLineSink;

use super::{copy_file_ensuring_parent, emit_web_info};

/// Packs the generated glue pair (`bindings`) into `pwa_stage` for a release build:
/// - Flattens all `./snippets/` and minifies JS via `oxc` (zero `snippets/` shipped).
/// - Optimizes `.wasm` with WAT function size-sorting + compression-tuned `wasm-opt`.
/// - Emits independent per-file `xxh64`-hashed assets under `pwa_stage/assets/` with `.br` (q11)
///   and `.gz` (level 9) sidecars plus `pwa_stage/assets.manifest.json`.
/// - Rewrites `pwa_stage/<index_rel>` to import the hashed JS entry and preload JS + WASM.
#[allow(clippy::too_many_arguments)]
pub(crate) fn pack_release_web_pwa(
    bindings: &Bindings,
    pwa_stage: &Path,
    publish_dir: Option<&Path>,
    lib_name: &str,
    web: &WebSection,
    font_search_roots: &[&Path],
    state_root: Option<&Path>,
    log_sink: Option<&LogLineSink>,
    rewrite_html: bool,
) -> Result<AssetManifest, String> {
    emit_web_info(
        log_sink,
        "==> Packing release web bundle (oxc flatten/minify + wasm-opt + brotli/gzip)...",
    );
    let mut input = bindings.bundle_input();
    for font in &web.fonts {
        let source_path = font_search_roots
            .iter()
            .map(|root| root.join(&font.path))
            .find(|p| p.is_file())
            .ok_or_else(|| {
                format!(
                    "declared web font '{}' not found under configured web/crate roots",
                    font.path
                )
            })?;
        input.fonts.push(FontAssetSpec {
            family: font.family.clone(),
            source_path,
            weight: font.weight.clone(),
            style: font.style.clone(),
            critical: font.critical,
            display: font.display,
            unicode_range: font.unicode_range.clone(),
        });
    }
    let mut opts = PackOptions::release(pwa_stage.to_path_buf());
    if let Some(ref img_cfg) = web.images {
        opts.images = ImagePipelineConfig {
            widths: img_cfg.widths.clone(),
            emit_webp: img_cfg.emit_webp,
            emit_avif: img_cfg.emit_avif,
            quality: img_cfg.quality,
            ..ImagePipelineConfig::default()
        };
        for rel in &img_cfg.sources {
            let source_path = font_search_roots
                .iter()
                .map(|root| root.join(rel))
                .find(|p| p.is_file())
                .ok_or_else(|| {
                    format!(
                        "declared web image '{}' not found under configured web/crate roots",
                        rel
                    )
                })?;
            input.images.push(ImageSourceInput {
                logical_path: rel.clone(),
                source_path,
            });
        }
    }
    opts.wasm_opt.debug_info = web.wasm_debug.clone();
    opts.brotli_budget_bytes = web.brotli_budget_bytes;
    opts.strict_budget = web.strict_budget;
    opts.inline_font_max_bytes = web.inline_font_max_bytes;
    let preconnect_origins: Vec<PreconnectOrigin> = web
        .preconnect
        .iter()
        .filter_map(|url| PreconnectOrigin::from_url(url, None))
        .collect();
    if let Some(root) = state_root {
        opts.cache_dir = Some(root.join("nv-web-cache"));
        if let Some(stable_dir) = publish_dir {
            opts.cache_scope = Some(stable_publish_cache_scope(stable_dir));
        }
        if web.dictionaries {
            opts.dictionary_history_dir = Some(root.join("nv-web-dict-history").join(lib_name));
            opts.dictionary_history_limit = web.dictionary_history;
        }
    } else if web.dictionaries
        && let Some(parent) = pwa_stage.parent()
    {
        opts.dictionary_history_dir = Some(parent.join(".nv-web-dict-history").join(lib_name));
        opts.dictionary_history_limit = web.dictionary_history;
    }
    if web.adapter != HostingAdapter::Static {
        opts.hosting_adapter = Some(web.adapter);
        let mut routes = vec!["/".to_owned()];
        let idx_route = format!("/{}", web.index.trim_start_matches('/'));
        if !routes.contains(&idx_route) {
            routes.push(idx_route);
        }
        let sw_cfg = web.pwa.as_ref().and_then(|p| p.service_worker.as_ref());
        let sw_scope = sw_cfg
            .and_then(|s| s.scope.clone())
            .or_else(|| web.pwa.as_ref().and_then(|p| p.scope.clone()));
        opts.hosting_options = HostingConfigOptions {
            base_path: "/".to_owned(),
            assets_subdir: opts.assets_subdir.clone(),
            html_routes: routes,
            enable_dictionaries: web.dictionaries,
            preconnect_origins: preconnect_origins.clone(),
            sw_path: sw_cfg.map(|_| format!("/{}", nativeview_web_pack::pwa_sw::PWA_SW_FILENAME)),
            sw_scope,
            manifest_path: web.pwa.as_ref().map(|_| "/manifest.webmanifest".to_owned()),
        };
    }

    let packed = pack_web_bundle(&input, &opts).map_err(|e| format!("web-pack failed: {e}"))?;

    for warning in &packed.warnings {
        emit_web_info(log_sink, &format!("==> Warning: {warning}"));
    }
    if let Some(note) = packed.hosting.as_ref().and_then(|h| h.note.as_deref()) {
        emit_web_info(log_sink, &format!("==> Info: {note}"));
    }
    for line in packed.format_size_table(web.brotli_budget_bytes).lines() {
        emit_web_info(log_sink, &format!("    {line}"));
    }

    if rewrite_html {
        let index_path = pwa_stage.join(&web.index);
        if index_path.is_file() {
            let html = fs::read_to_string(&index_path).map_err(|e| {
                format!("failed to read staged web index '{}': {e}", index_path.display())
            })?;
            let base_prefix = relative_base_prefix(&web.index);
            let mut boot_plan = WebBootPlan::from_manifest(&packed.manifest, &base_prefix);
            for origin in &preconnect_origins {
                boot_plan.add_preconnect_origin(origin.clone());
            }
            let rewritten = rewrite_standalone_html_with_plan(&html, lib_name, &boot_plan);
            if rewritten != html {
                fs::write(&index_path, rewritten).map_err(|e| {
                    format!(
                        "failed to write packed web index '{}': {e}",
                        index_path.display()
                    )
                })?;
            }
        }
    }

    Ok(packed.manifest)
}

/// Fast dev path for `nv dev --web` / debug `nv build -t web`: skips `wasm-opt`, minification,
/// and `.br`/`.gz`, while flattening `pkg/snippets/` into `pkg/<lib_name>.js` when present so
/// dev sessions stay fast with zero snippet waterfall and unchanged `./pkg/<lib_name>.js` paths.
pub(crate) fn flatten_dev_web_pkg(bindings: &Bindings) -> Result<(), String> {
    let entry_js = &bindings.entry_js;
    let snippets_dir = entry_js.with_file_name("snippets");
    if !snippets_dir.is_dir() {
        return Ok(());
    }
    let bundled = bundle_esm_entry(
        entry_js,
        &JsBundleOptions {
            minify: false,
            wasm_rewrite: None,
            ..Default::default()
        },
    )
    .map_err(|e| format!("failed to flatten dev JS snippets in '{}': {e}", entry_js.display()))?;
    fs::write(entry_js, bundled.code)
        .map_err(|e| format!("failed to write flattened '{}': {e}", entry_js.display()))?;
    fs::remove_dir_all(&snippets_dir)
        .map_err(|e| format!("failed to remove '{}': {e}", snippets_dir.display()))?;
    Ok(())
}

/// Copies packed release JS/WASM assets (without `.br`/`.gz` server sidecars) and
/// `assets.manifest.json` into an MV3 browser extension stage and rewrites `./pkg/<lib>.js`
/// references in extension HTML/JS files.
pub(crate) fn stage_release_extension_assets(
    pwa_stage: &Path,
    ext_stage: &Path,
    manifest: &AssetManifest,
    lib_name: &str,
    ext: &WebExtensionSection,
) -> Result<(), String> {
    for (_, rec) in manifest.code_records() {
        copy_file_ensuring_parent(&pwa_stage.join(&rec.path), &ext_stage.join(&rec.path))?;
    }
    if let Some(fb) = &manifest.js_fallback {
        copy_file_ensuring_parent(&pwa_stage.join(&fb.shim.path), &ext_stage.join(&fb.shim.path))?;
        copy_file_ensuring_parent(&pwa_stage.join(&fb.app.path), &ext_stage.join(&fb.app.path))?;
    }
    for rec in manifest.external_font_assets() {
        copy_file_ensuring_parent(&pwa_stage.join(&rec.path), &ext_stage.join(&rec.path))?;
    }
    let manifest_src = pwa_stage.join(ASSET_MANIFEST_FILENAME);
    if manifest_src.is_file() {
        copy_file_ensuring_parent(&manifest_src, &ext_stage.join(ASSET_MANIFEST_FILENAME))?;
    }

    let popup_path = ext_stage.join(&ext.popup);
    if popup_path.is_file() {
        let html = fs::read_to_string(&popup_path)
            .map_err(|e| format!("failed to read extension popup '{}': {e}", popup_path.display()))?;
        let base_prefix = relative_base_prefix(&ext.popup);
        let boot_plan = WebBootPlan::from_manifest(manifest, &base_prefix)
            .with_speculation(SpeculationPolicy::Disabled);
        let rewritten = rewrite_standalone_html_with_plan(&html, lib_name, &boot_plan);
        if rewritten != html {
            fs::write(&popup_path, rewritten).map_err(|e| {
                format!("failed to write extension popup '{}': {e}", popup_path.display())
            })?;
        }
    }

    for rel in std::iter::once(&ext.service_worker).chain(ext.assets.iter()) {
        let path = ext_stage.join(rel);
        if !path.is_file() || !is_text_script_or_html(&path) {
            continue;
        }
        let raw = fs::read_to_string(&path)
            .map_err(|e| format!("failed to read extension asset '{}': {e}", path.display()))?;
        let base_prefix = relative_base_prefix(rel);
        let entry_url = manifest.entry_url(&base_prefix);
        let rewritten = rewrite_pkg_entry_specifiers(&raw, lib_name, &entry_url);
        if rewritten != raw {
            fs::write(&path, rewritten)
                .map_err(|e| format!("failed to write extension asset '{}': {e}", path.display()))?;
        }
    }

    Ok(())
}

pub(super) fn relative_base_prefix(rel_file: &str) -> String {
    let depth = Path::new(rel_file).components().count().saturating_sub(1);
    if depth == 0 {
        "./".to_owned()
    } else {
        "../".repeat(depth)
    }
}

/// Derives a canonical, stable cache scope from the final publish directory so consecutive
/// release builds packing into ephemeral `.pwa.staging-*` / `.bindgen.staging-*` directories
/// hit the same `wasm-split` snapshot before and after `publish_dir` exists on disk.
fn stable_publish_cache_scope(stable_dir: &Path) -> String {
    let mut suffix = Vec::new();
    let mut cursor = stable_dir;
    let canonical = loop {
        if let Ok(canon) = cursor.canonicalize() {
            let mut out = canon;
            for part in suffix.into_iter().rev() {
                out.push(part);
            }
            break out;
        }
        let Some(name) = cursor.file_name() else {
            break stable_dir.to_path_buf();
        };
        suffix.push(name.to_os_string());
        let Some(parent) = cursor.parent() else {
            break stable_dir.to_path_buf();
        };
        cursor = if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        };
    };
    canonical.to_str().map(str::to_owned).unwrap_or_else(|| {
        nativeview_web_pack::cache::step_cache_key(
            "publish-dir",
            canonical.as_os_str().as_encoded_bytes(),
            "v1",
        )
    })
}

fn is_text_script_or_html(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            ext.eq_ignore_ascii_case("js")
                || ext.eq_ignore_ascii_case("mjs")
                || ext.eq_ignore_ascii_case("html")
        })
}

#[cfg(test)]
#[path = "pack_tests.rs"]
mod tests;
