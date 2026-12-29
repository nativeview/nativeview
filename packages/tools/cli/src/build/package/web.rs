//! Universal Web packager consuming [`BuiltWebBundle`] (`pwa/` + optional `extension/` +
//! `assets.manifest.json`) and emitting `sw-manifest.json`, production `sw.js` (precache,
//! `stale-while-revalidate` / `cache-first` / `network-first`, and `NV_SKIP_WAITING` message
//! handoff matching `packages/modules/updater`'s Web leaf), distributable PWA `.tar.zst`, and
//! MV3 browser extension `.zip`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{ManifestAppInfo, NvManifest, WebSwStrategy};
use nativeview_cli::release::{
    build_sw_manifest_from_precache, should_exclude_from_sw_precache, SwManifest, SwPrecacheEntry,
    SW_MANIFEST_FILENAME, SW_SCRIPT_FILENAME,
};
#[cfg(test)]
use nativeview_cli::release::SW_MANIFEST_SCHEMA_VERSION;
use nativeview_hash::sha256_hex;
use nativeview_web_delivery::manifest::{AssetManifest, ASSET_MANIFEST_FILENAME};

use crate::build::package::archive::{write_tar_zst, DEFAULT_ZSTD_LEVEL};
use crate::build::package::zip::write_zip_from_dir;
use crate::build::package::{resolved_artifact_stem, PackageArtifact, PackageFormat};
use crate::build::web_bundle::BuiltWebBundle;

/// Inputs for universal Web packaging (`nv package -t web`).
pub(crate) struct WebPackageSpec<'a> {
    pub bundle: &'a BuiltWebBundle,
    pub out_dir: &'a Path,
    pub manifest: &'a NvManifest,
    pub info: &'a ManifestAppInfo,
    pub host_modules: &'a [String],
    pub formats: &'a [PackageFormat],
}

/// Outputs emitted by [`package_web_app`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WebPackageOutput {
    pub sw_manifest_path: PathBuf,
    pub sw_script_path: PathBuf,
    pub sw_manifest: SwManifest,
    pub artifacts: Vec<PackageArtifact>,
}

/// Output PWA `.tar.zst` path for Web packaging.
pub(crate) fn web_pwa_tar_zst_path(out_dir: &Path, stem: &str, version: &str) -> PathBuf {
    out_dir.join(format!("{stem}-v{version}-web-pwa.tar.zst"))
}

/// Output MV3 browser extension `.zip` path for Web packaging.
pub(crate) fn web_extension_zip_path(out_dir: &Path, stem: &str, version: &str) -> PathBuf {
    out_dir.join(format!("{stem}-v{version}-web-extension.zip"))
}

/// Resolves the Service Worker cache prefix from `[package.web].sw_cache_prefix` or derives a
/// deterministic slug from `[app].id` via the shared `release::resolve_sw_cache_prefix` root.
pub(crate) fn resolved_sw_cache_prefix(manifest: &NvManifest, info: &ManifestAppInfo) -> String {
    let id = manifest.resolved_id(info);
    nativeview_cli::release::resolve_sw_cache_prefix(
        manifest.package.web.sw_cache_prefix.as_deref(),
        Some(&id),
    )
}

fn should_exclude_from_precache(rel_path: &str) -> bool {
    should_exclude_from_sw_precache(rel_path)
}

fn collect_pwa_precache_files(
    pwa_dir: &Path,
    out: &mut BTreeMap<String, Vec<u8>>,
) -> Result<(), String> {
    if !pwa_dir.is_dir() {
        return Err(format!("web PWA directory does not exist: '{}'", pwa_dir.display()));
    }

    // If `assets.manifest.json` exists, validate it parses cleanly and seed any declared asset
    // paths (falling through to a full deterministic directory walk so HTML/icons/webmanifest are
    // also precached).
    let asset_manifest_path = pwa_dir.join(ASSET_MANIFEST_FILENAME);
    if asset_manifest_path.is_file() {
        let raw = fs::read_to_string(&asset_manifest_path).map_err(|e| {
            format!("failed to read '{}': {e}", asset_manifest_path.display())
        })?;
        let parsed: AssetManifest = serde_json::from_str(&raw).map_err(|e| {
            format!("invalid '{}': {e}", asset_manifest_path.display())
        })?;
        for (_, rec) in parsed.code_records() {
            let file = pwa_dir.join(&rec.path);
            if file.is_file() && !should_exclude_from_precache(&rec.path) {
                let bytes = fs::read(&file)
                    .map_err(|e| format!("failed to read '{}': {e}", file.display()))?;
                out.insert(rec.path.clone(), bytes);
            }
        }
        if let Some(fb) = &parsed.js_fallback {
            for rel in [&fb.shim.path, &fb.app.path] {
                let file = pwa_dir.join(rel);
                if file.is_file() && !should_exclude_from_precache(rel) {
                    let bytes = fs::read(&file)
                        .map_err(|e| format!("failed to read '{}': {e}", file.display()))?;
                    out.insert(rel.clone(), bytes);
                }
            }
        }
        for rec in parsed.external_font_assets() {
            let file = pwa_dir.join(&rec.path);
            if file.is_file() && !should_exclude_from_precache(&rec.path) {
                let bytes = fs::read(&file)
                    .map_err(|e| format!("failed to read '{}': {e}", file.display()))?;
                out.insert(rec.path.clone(), bytes);
            }
        }
    }

    let mut stack = vec![pwa_dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let mut children: Vec<PathBuf> = fs::read_dir(&dir)
            .map_err(|e| format!("failed to read '{}': {e}", dir.display()))?
            .flatten()
            .map(|e| e.path())
            .collect();
        children.sort();
        for path in children {
            if path.is_dir() {
                stack.push(path);
            } else if path.is_file() {
                let rel = path
                    .strip_prefix(pwa_dir)
                    .map_err(|e| format!("failed relative path for '{}': {e}", path.display()))?;
                let rel_str = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                if should_exclude_from_precache(&rel_str) || out.contains_key(&rel_str) {
                    continue;
                }
                let bytes = fs::read(&path)
                    .map_err(|e| format!("failed to read '{}': {e}", path.display()))?;
                out.insert(rel_str, bytes);
            }
        }
    }
    Ok(())
}

/// Builds a deterministic unified [`SwManifest`] from `pwa_dir`, `[package.web].sw_strategy`, and
/// `[package.web].sw_cache_prefix`.
pub(crate) fn build_sw_manifest(
    pwa_dir: &Path,
    manifest: &NvManifest,
    info: &ManifestAppInfo,
) -> Result<SwManifest, String> {
    let mut files = BTreeMap::new();
    collect_pwa_precache_files(pwa_dir, &mut files)?;

    let strategy = manifest.package.web.sw_strategy.as_str();
    let cache_prefix = resolved_sw_cache_prefix(manifest, info);
    let version = &info.package_version;

    let mut precache = Vec::with_capacity(files.len());
    for (rel, bytes) in files {
        let hash = sha256_hex(&bytes);
        let url = format!("/{}", rel.trim_start_matches('/'));
        precache.push(SwPrecacheEntry {
            url,
            revision: hash[..16].to_owned(),
            sha256: hash,
            size_bytes: bytes.len() as u64,
        });
    }

    let sw_js_path = pwa_dir.join(SW_SCRIPT_FILENAME);
    let sw_hash = if sw_js_path.is_file() {
        let bytes = fs::read(&sw_js_path)
            .map_err(|e| format!("failed to read '{}': {e}", sw_js_path.display()))?;
        Some(sha256_hex(&bytes))
    } else {
        None
    };

    Ok(build_sw_manifest_from_precache(version, strategy, &cache_prefix, precache, sw_hash))
}

/// Renders a production Service Worker (`sw.js`) embedding `code_revision` (SHA-256 over `.wasm`,
/// `.js`, and `.html` only — NEVER `assets_hash` or per-asset precache lists): static-asset-only
/// updates keep `sw.js` and `sw_hash` identical while `assets_hash` changes (enabling live asset
/// refresh), whereas any `.wasm`/`.js`/`.html` code change updates `code_revision` and `sw_hash`
/// so browsers trigger a real Service Worker update.
///
/// When `manifest.web.pwa.service_worker` enables `push_hooks` (the default when `[web.pwa]`
/// configures a Service Worker), composes the single-source `nativeview_web_pack::pwa_sw` push
/// and same-origin `notificationclick` hooks so `nv package -t web` never strips push handlers.
pub(crate) fn render_service_worker_js_for_manifest(
    sw_manifest: &SwManifest,
    manifest: &NvManifest,
    info: &ManifestAppInfo,
) -> Result<String, String> {
    let mut js = render_service_worker_js(sw_manifest)?;
    if let Some(pwa) = manifest.web.pwa.as_ref()
        && let Some(sw_cfg) = pwa.service_worker.as_ref()
        && sw_cfg.push_hooks
    {
        let title = pwa
            .name
            .clone()
            .unwrap_or_else(|| manifest.resolved_name(info));
        let default_icon = manifest
            .app
            .icon
            .as_ref()
            .map(|_| format!("/{}", nativeview_cli::manifest::WebSection::icon_filename(192)))
            .or_else(|| {
                pwa.icons.first().map(|i| {
                    if i.src.starts_with('/') {
                        i.src.clone()
                    } else {
                        format!("/{}", i.src.trim_start_matches("./"))
                    }
                })
            });
        js.push('\n');
        js.push_str(&nativeview_web_pack::pwa_sw::render_pwa_push_hooks_js(
            Some(&title),
            default_icon.as_deref(),
        ));
    }
    Ok(js)
}

/// Renders the base production Service Worker (`sw.js`) without PWA push hook composition.
pub(crate) fn render_service_worker_js(sw_manifest: &SwManifest) -> Result<String, String> {
    let cache_prefix_json = serde_json::to_string(sw_manifest.cache_prefix())
        .map_err(|e| format!("failed serializing SW cache_prefix: {e}"))?;
    let strategy_json = serde_json::to_string(&sw_manifest.strategy)
        .map_err(|e| format!("failed serializing SW strategy: {e}"))?;
    let code_rev_json = serde_json::to_string(sw_manifest.code_revision.as_deref().unwrap_or(""))
        .map_err(|e| format!("failed serializing SW code_revision: {e}"))?;
    let same_origin_helper = nativeview_web_pack::pwa_sw::NV_SW_SAME_ORIGIN_SOURCE_JS;

    Ok(format!(
        "// Generated by Native View Engine (`nv package -t web`). Do not edit by hand.\n\
         const NV_CACHE_PREFIX = {cache_prefix_json};\n\
         const NV_SW_STRATEGY = {strategy_json};\n\
         const NV_CODE_REVISION = {code_rev_json};\n\
         const NV_SW_MANIFEST_URL = \"./{SW_MANIFEST_FILENAME}\";\n\
         {same_origin_helper}\n\
         \n\
         let nvCachedManifestPromise = null;\n\
         \n\
         async function loadSwManifest(forceReload = false) {{\n\
         \x20 if (forceReload || !nvCachedManifestPromise) {{\n\
         \x20   nvCachedManifestPromise = fetch(NV_SW_MANIFEST_URL, {{ cache: \"no-cache\" }})\n\
         \x20     .then((resp) => {{\n\
         \x20       if (!resp.ok) throw new Error(`sw-manifest fetch failed (${{resp.status}})`);\n\
         \x20       return resp.json();\n\
         \x20     }})\n\
         \x20     .catch((err) => {{\n\
         \x20       nvCachedManifestPromise = null;\n\
         \x20       throw err;\n\
         \x20     }});\n\
         \x20 }}\n\
         \x20 return nvCachedManifestPromise;\n\
         }}\n\
         \n\
         async function resolveActiveCacheName(forceReload = false) {{\n\
         \x20 try {{\n\
         \x20   const manifest = await loadSwManifest(forceReload);\n\
         \x20   if (manifest && typeof manifest.cache_name === \"string\" && manifest.cache_name.length > 0) {{\n\
         \x20     return manifest.cache_name;\n\
         \x20   }}\n\
         \x20 }} catch (_) {{}}\n\
         \x20 const keys = await caches.keys();\n\
         \x20 const matching = keys.filter((k) => k.startsWith(NV_CACHE_PREFIX + \"-\"));\n\
         \x20 return matching.length > 0 ? matching[matching.length - 1] : NV_CACHE_PREFIX + \"-runtime\";\n\
         }}\n\
         \n\
         self.addEventListener(\"install\", (event) => {{\n\
         \x20 event.waitUntil(\n\
         \x20   (async () => {{\n\
         \x20     const manifest = await loadSwManifest(true);\n\
         \x20     const cacheName = manifest.cache_name || (NV_CACHE_PREFIX + \"-runtime\");\n\
         \x20     const urls = Array.isArray(manifest.precache)\n\
         \x20       ? manifest.precache.map((e) => (typeof e === \"string\" ? e : e && e.url)).filter(Boolean)\n\
         \x20       : [];\n\
         \x20     const cache = await caches.open(cacheName);\n\
         \x20     await cache.addAll(urls);\n\
         \x20   }})()\n\
         \x20 );\n\
         }});\n\
         \n\
         self.addEventListener(\"activate\", (event) => {{\n\
         \x20 event.waitUntil(\n\
         \x20   (async () => {{\n\
         \x20     const activeCache = await resolveActiveCacheName(true);\n\
         \x20     const keys = await caches.keys();\n\
         \x20     await Promise.all(\n\
         \x20       keys\n\
         \x20         .filter((k) => k.startsWith(NV_CACHE_PREFIX + \"-\") && k !== activeCache)\n\
         \x20         .map((k) => caches.delete(k))\n\
         \x20     );\n\
         \x20     await self.clients.claim();\n\
         \x20   }})()\n\
         \x20 );\n\
         }});\n\
         \n\
         self.addEventListener(\"message\", (event) => {{\n\
         \x20 const msg = event.data;\n\
         \x20 if (!msg || typeof msg !== \"object\") return;\n\
         \x20 if (msg.type === \"NV_SKIP_WAITING\") {{\n\
         \x20   if (!isSameOriginSource(event.source)) return;\n\
         \x20   self.skipWaiting();\n\
         \x20   if (event.ports && event.ports[0]) {{\n\
         \x20     loadSwManifest(true)\n\
         \x20       .then((m) => event.ports[0].postMessage({{ type: \"NV_SKIP_WAITING_ACK\", revision: m.revision || null }}))\n\
         \x20       .catch(() => event.ports[0].postMessage({{ type: \"NV_SKIP_WAITING_ACK\", revision: null }}));\n\
         \x20   }}\n\
         \x20 }} else if (msg.type === \"NV_GET_VERSION\" && event.ports && event.ports[0]) {{\n\
         \x20   loadSwManifest(false)\n\
         \x20     .then((m) => event.ports[0].postMessage({{\n\
         \x20       version: m.version || null,\n\
         \x20       revision: m.revision || null,\n\
         \x20       cacheName: m.cache_name || null,\n\
         \x20       strategy: m.strategy || NV_SW_STRATEGY,\n\
         \x20     }}))\n\
         \x20     .catch(() => event.ports[0].postMessage({{\n\
         \x20       version: null,\n\
         \x20       revision: null,\n\
         \x20       cacheName: null,\n\
         \x20       strategy: NV_SW_STRATEGY,\n\
         \x20     }}));\n\
         \x20 }}\n\
         }});\n\
         \n\
         function isCacheableResponse(response) {{\n\
         \x20 return Boolean(response && response.ok && response.type === \"basic\");\n\
         }}\n\
         \n\
         async function fetchAndCache(request) {{\n\
         \x20 const response = await fetch(request);\n\
         \x20 if (isCacheableResponse(response)) {{\n\
         \x20   const cacheName = await resolveActiveCacheName(false);\n\
         \x20   const cache = await caches.open(cacheName);\n\
         \x20   await cache.put(request, response.clone());\n\
         \x20 }}\n\
         \x20 return response;\n\
         }}\n\
         \n\
         self.addEventListener(\"fetch\", (event) => {{\n\
         \x20 const request = event.request;\n\
         \x20 if (request.method !== \"GET\") return;\n\
         \x20 const url = new URL(request.url);\n\
         \x20 if (url.origin !== self.location.origin) return;\n\
         \x20 if (url.pathname.endsWith(\"/{SW_SCRIPT_FILENAME}\") || url.pathname.endsWith(\"/{SW_MANIFEST_FILENAME}\")) {{\n\
         \x20   return;\n\
         \x20 }}\n\
         \n\
         \x20 if (NV_SW_STRATEGY === \"cache-first\") {{\n\
         \x20   event.respondWith(\n\
         \x20     caches.match(request).then((cached) => cached || fetchAndCache(request))\n\
         \x20   );\n\
         \x20 }} else if (NV_SW_STRATEGY === \"network-first\") {{\n\
         \x20   event.respondWith(\n\
         \x20     fetchAndCache(request).catch(() => caches.match(request))\n\
         \x20   );\n\
         \x20 }} else {{\n\
         \x20   // stale-while-revalidate (default)\n\
         \x20   event.respondWith(\n\
         \x20     caches.match(request).then((cached) => {{\n\
         \x20       const revalidation = fetchAndCache(request).catch(() => cached);\n\
         \x20       if (cached) {{\n\
         \x20         event.waitUntil(revalidation);\n\
         \x20         return cached;\n\
         \x20       }}\n\
         \x20       return revalidation;\n\
         \x20     }})\n\
         \x20   );\n\
         \x20 }}\n\
         }});\n"
    ))
}

/// Resolves which Web package formats to produce from CLI overrides or `[package.web].formats`.
pub(crate) fn resolve_web_package_formats(
    manifest: &NvManifest,
    requested: &[PackageFormat],
    has_extension: bool,
) -> Result<Vec<PackageFormat>, String> {
    let mut out = Vec::new();
    let validate = |fmt: PackageFormat| -> Result<(), String> {
        if matches!(
            fmt,
            PackageFormat::Pwa
                | PackageFormat::Extension
                | PackageFormat::SwManifest
                | PackageFormat::TarZst
                | PackageFormat::Zip
        ) {
            Ok(())
        } else {
            Err(format!(
                "unsupported Web package format '{}' (expected pwa, extension, sw-manifest, tar.zst, or zip)",
                fmt.as_str()
            ))
        }
    };
    if !requested.is_empty() {
        for &fmt in requested {
            validate(fmt)?;
            if !out.contains(&fmt) {
                out.push(fmt);
            }
        }
        return Ok(out);
    }
    if !manifest.package.web.formats.is_empty() {
        for raw in &manifest.package.web.formats {
            let fmt = PackageFormat::parse(raw)?;
            validate(fmt)?;
            if !out.contains(&fmt) {
                out.push(fmt);
            }
        }
        return Ok(out);
    }
    out.push(PackageFormat::SwManifest);
    out.push(PackageFormat::TarZst);
    if has_extension {
        out.push(PackageFormat::Zip);
    }
    Ok(out)
}

/// Packages a [`BuiltWebBundle`] into `sw-manifest.json`, production `sw.js`, distributable PWA
/// `.tar.zst`, and (when an MV3 extension was built) extension `.zip`.
pub(crate) fn package_web_app(spec: &WebPackageSpec<'_>) -> Result<WebPackageOutput, String> {
    let has_extension = spec.bundle.extension_dir.as_deref().is_some_and(Path::is_dir);
    let formats = resolve_web_package_formats(spec.manifest, spec.formats, has_extension)?;
    let stem = resolved_artifact_stem(spec.manifest, spec.info);

    crate::build::package::updater_config::stage_updater_config_if_needed(
        spec.manifest,
        spec.info,
        Some("web"),
        Some("wasm32"),
        spec.host_modules,
        &spec.bundle.pwa_dir,
    )?;

    let mut sw_manifest = build_sw_manifest(&spec.bundle.pwa_dir, spec.manifest, spec.info)?;
    let sw_script_path = spec.bundle.pwa_dir.join(SW_SCRIPT_FILENAME);
    let has_custom_sw = spec
        .manifest
        .web
        .pwa
        .as_ref()
        .and_then(|p| p.service_worker.as_ref())
        .is_some_and(|sw| sw.src.is_some());
    if has_custom_sw && sw_script_path.is_file() {
        // Preserve the user-authored custom Service Worker staged by `nv build -t web`.
        let existing_bytes = fs::read(&sw_script_path)
            .map_err(|e| format!("failed to read custom '{}': {e}", sw_script_path.display()))?;
        sw_manifest.sw_hash = Some(sha256_hex(&existing_bytes));
    } else {
        let sw_js = render_service_worker_js_for_manifest(&sw_manifest, spec.manifest, spec.info)?;
        fs::write(&sw_script_path, sw_js.as_bytes())
            .map_err(|e| format!("failed to write '{}': {e}", sw_script_path.display()))?;
        sw_manifest.sw_hash = Some(sha256_hex(sw_js.as_bytes()));
    }

    let sw_manifest_path = spec.bundle.pwa_dir.join(SW_MANIFEST_FILENAME);
    let mut sw_json = serde_json::to_string_pretty(&sw_manifest)
        .map_err(|e| format!("failed serializing sw-manifest.json: {e}"))?;
    sw_json.push('\n');
    fs::write(&sw_manifest_path, sw_json.as_bytes())
        .map_err(|e| format!("failed to write '{}': {e}", sw_manifest_path.display()))?;

    let mut artifacts = Vec::new();
    if formats.contains(&PackageFormat::SwManifest) || formats.contains(&PackageFormat::Pwa) {
        artifacts.push(PackageArtifact::from_file(
            PackageFormat::SwManifest,
            "web",
            "wasm32",
            &sw_manifest_path,
            false,
            None,
            Some("application/json"),
        )?);
    }

    if formats.contains(&PackageFormat::TarZst) {
        let tar_path = web_pwa_tar_zst_path(spec.out_dir, &stem, &spec.info.package_version);
        write_tar_zst(&spec.bundle.pwa_dir, &tar_path, DEFAULT_ZSTD_LEVEL)?;
        artifacts.push(PackageArtifact::from_file(
            PackageFormat::TarZst,
            "web",
            "wasm32",
            &tar_path,
            false,
            None,
            Some("application/zstd"),
        )?);
    }

    if formats.contains(&PackageFormat::Zip) || formats.contains(&PackageFormat::Extension) {
        if let Some(ext_dir) = spec.bundle.extension_dir.as_deref() {
            let zip_path = web_extension_zip_path(spec.out_dir, &stem, &spec.info.package_version);
            write_zip_from_dir(ext_dir, &zip_path)?;
            artifacts.push(PackageArtifact::from_file(
                PackageFormat::Zip,
                "web",
                "wasm32",
                &zip_path,
                false,
                None,
                Some("application/zip"),
            )?);
        } else if formats.contains(&PackageFormat::Extension) {
            return Err(
                "Web extension packaging requested, but no MV3 extension was built (configure `[web.extension]` in nativeview.toml)"
                    .to_owned(),
            );
        }
    }

    Ok(WebPackageOutput { sw_manifest_path, sw_script_path, sw_manifest, artifacts })
}

/// Deterministic `--dry-run` plan formatter for universal Web packaging.
pub(crate) fn format_web_package_plan(
    out_dir: &Path,
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    formats: &[PackageFormat],
) -> Result<String, String> {
    let has_ext = manifest.web.extension.is_some();
    let resolved = resolve_web_package_formats(manifest, formats, has_ext)?;
    let stem = resolved_artifact_stem(manifest, info);
    let strategy: WebSwStrategy = manifest.package.web.sw_strategy;
    let cache_prefix = resolved_sw_cache_prefix(manifest, info);

    let mut out = format!(
        "Web Packaging Plan ({})\n\
         \x20 sw_strategy   {}\n\
         \x20 cache_prefix  {cache_prefix}\n\
         \x20 sw_manifest   {}\n\
         \x20 sw_script     {}\n",
        manifest.resolved_name(info),
        strategy.as_str(),
        out_dir.join("pwa").join(SW_MANIFEST_FILENAME).display(),
        out_dir.join("pwa").join(SW_SCRIPT_FILENAME).display(),
    );
    if resolved.contains(&PackageFormat::TarZst) {
        let tar = web_pwa_tar_zst_path(out_dir, &stem, &info.package_version);
        out.push_str(&format!("  pwa_tar_zst   {}\n", tar.display()));
    }
    if has_ext && (resolved.contains(&PackageFormat::Zip) || resolved.contains(&PackageFormat::Extension))
    {
        let zip = web_extension_zip_path(out_dir, &stem, &info.package_version);
        out.push_str(&format!("  ext_zip       {}\n", zip.display()));
    }
    Ok(out)
}

#[cfg(test)]
#[path = "web_tests.rs"]
mod tests;
