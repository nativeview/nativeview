//! Origin-root PWA Service Worker (`sw.js`) and configured `[web.pwa].icons` staging for
//! `nv build -t web` and `nv dev --web`.

use std::fs;
use std::path::Path;

use nativeview_cli::manifest::{ManifestAppInfo, NvManifest};
use nativeview_resources::{DEFAULT_MAX_ASSET_BYTES, read_contained_file};
use nativeview_web_pack::pwa_sw::{
    PWA_SW_FILENAME, PwaSwOptions, inject_sw_registration_html_at_depth,
    render_pwa_service_worker_js,
};

fn normalize_relative_asset_subpath(raw: &str) -> &str {
    let mut rel = raw.split(['?', '#']).next().unwrap_or(raw).trim();
    loop {
        if let Some(rest) = rel.strip_prefix('/') {
            rel = rest;
        } else if let Some(rest) = rel.strip_prefix("./") {
            rel = rest;
        } else {
            break;
        }
    }
    rel
}

/// Copies any configured relative `[web.pwa].icons` files from `web_src` (falling back to
/// `manifest_dir`) into `stage` without overwriting already-staged artwork icons.
///
/// Fails with a clear error when a configured icon file is missing under `stage`, `web_src`, and
/// `manifest_dir` (never silently skipping missing icons).
pub(crate) fn stage_web_pwa_configured_icons(
    stage: &Path,
    web_src: &Path,
    manifest_dir: &Path,
    manifest: &NvManifest,
) -> Result<(), String> {
    let Some(pwa) = manifest.web.pwa.as_ref() else {
        return Ok(());
    };
    for icon in &pwa.icons {
        let rel = normalize_relative_asset_subpath(&icon.src);
        if rel.is_empty() {
            return Err(format!(
                "configured [web.pwa].icons entry '{}' resolved to an empty path",
                icon.src
            ));
        }
        let dst = stage.join(rel);
        if dst.is_file() {
            continue;
        }
        let encoded_rel = rel.replace('%', "%25");
        let payload = read_contained_file(web_src, &encoded_rel, DEFAULT_MAX_ASSET_BYTES)
            .or_else(|_| read_contained_file(manifest_dir, &encoded_rel, DEFAULT_MAX_ASSET_BYTES))
            .map_err(|e| {
                format!(
                    "configured [web.pwa].icons file '{}' not found under '{}' or '{}': {e}",
                    icon.src,
                    web_src.display(),
                    manifest_dir.display()
                )
            })?;
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
        }
        fs::write(&dst, &*payload.bytes)
            .map_err(|e| format!("failed to stage PWA icon '{}': {e}", dst.display()))?;
    }
    Ok(())
}

/// Stages an origin-root Service Worker (`<stage>/sw.js`) when `[web.pwa].service_worker` (or
/// `[web].service_worker`) is configured, and idempotently injects `<script data-nv-sw-register>`
/// into `<stage>/<index_rel>` with `{ scope: "<configured scope or />" }`.
pub(crate) fn stage_web_pwa_service_worker(
    stage: &Path,
    web_src: &Path,
    manifest_dir: &Path,
    index_rel: &str,
    manifest: &NvManifest,
    info: &ManifestAppInfo,
) -> Result<(), String> {
    let Some(pwa) = manifest.web.pwa.as_ref() else {
        return Ok(());
    };
    let Some(sw_cfg) = pwa.service_worker.as_ref() else {
        return Ok(());
    };

    let sw_dst = stage.join(PWA_SW_FILENAME);
    if let Some(ref custom_rel) = sw_cfg.src {
        let encoded_rel = custom_rel.replace('%', "%25");
        let payload = read_contained_file(web_src, &encoded_rel, DEFAULT_MAX_ASSET_BYTES)
            .or_else(|_| read_contained_file(manifest_dir, &encoded_rel, DEFAULT_MAX_ASSET_BYTES))
            .map_err(|e| {
                format!(
                    "failed to read custom PWA service worker '{custom_rel}' under '{}' or '{}': {e}",
                    web_src.display(),
                    manifest_dir.display()
                )
            })?;
        fs::write(&sw_dst, &*payload.bytes)
            .map_err(|e| format!("failed to write '{}': {e}", sw_dst.display()))?;
    } else {
        let app_id = manifest.resolved_id(info);
        let cache_prefix = nativeview_cli::release::resolve_sw_cache_prefix(
            manifest.package.web.sw_cache_prefix.as_deref(),
            Some(&app_id),
        );
        let default_push_icon = manifest
            .app
            .icon
            .as_ref()
            .map(|_| format!("/{}", nativeview_cli::manifest::WebSection::icon_filename(192)))
            .or_else(|| {
                pwa.icons.first().map(|i| {
                    let norm = normalize_relative_asset_subpath(&i.src);
                    format!("/{norm}")
                })
            });
        let js = render_pwa_service_worker_js(&PwaSwOptions {
            cache_prefix,
            cache_version: info.package_version.clone(),
            precache_urls: Vec::new(),
            immediate_skip_waiting: sw_cfg.immediate_skip_waiting,
            push_hooks: sw_cfg.push_hooks,
            default_push_title: Some(
                pwa.name
                    .clone()
                    .unwrap_or_else(|| manifest.resolved_name(info)),
            ),
            default_push_icon,
        });
        fs::write(&sw_dst, js.as_bytes())
            .map_err(|e| format!("failed to write '{}': {e}", sw_dst.display()))?;
    }

    let configured_scope = sw_cfg.scope.as_deref().or(pwa.scope.as_deref());
    let depth = Path::new(index_rel).components().count().saturating_sub(1);
    let index_path = stage.join(index_rel);
    if index_path.is_file() {
        let html = fs::read_to_string(&index_path)
            .map_err(|e| format!("failed to read staged web index '{}': {e}", index_path.display()))?;
        let registered = inject_sw_registration_html_at_depth(&html, depth, configured_scope, None)?;
        if registered != html {
            fs::write(&index_path, registered).map_err(|e| {
                format!(
                    "failed to write SW-registered web index '{}': {e}",
                    index_path.display()
                )
            })?;
        }
    }
    Ok(())
}
