//! Web (PWA + optional Manifest V3 browser extension) bundler for `nv build -t web` and
//! `nv dev --web`, with lock-free sibling staging, atomic directory publish, reusable
//! toolchain validation, and `nativeview-web-pack` release optimization.

mod fallback;
mod pack;

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_cli::manifest::{
    inject_apple_smart_app_banner_html, inject_web_manifest_link, inject_web_splash_html,
    ManifestAppInfo, NvManifest, SplashSection, WebEngine, WebSection,
};

use super::artwork::{Artwork, Image};
use super::pipeline::{app_wasm_spec, WASM_TARGET};
use crate::cargo_env::{
    build_artifact_with_log_sink, AppContext, BuildProfile, LogLineSink, NvSdkRoot,
};
use crate::web_shell::{self, WebShellToolchain};

static WEB_STAGE_SEQ: AtomicU64 = AtomicU64::new(1);

/// Paths emitted by [`build_web_app`] / [`publish_staged_web_app`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BuiltWebBundle {
    pub pwa_dir: PathBuf,
    pub extension_dir: Option<PathBuf>,
}

/// Lock-free staged standalone PWA (+ optional MV3 extension) ready for atomic swap into `out_dir`.
/// Dropping an unpublished bundle automatically cleans up temporary staging directories so build
/// failures never wipe or corrupt the live `pwa/` directory.
#[derive(Debug)]
pub(crate) struct StagedStandaloneWeb {
    pwa_stage: Option<PathBuf>,
    ext_stage: Option<PathBuf>,
    hash: String,
}

impl StagedStandaloneWeb {
    pub(crate) fn hash(&self) -> &str {
        &self.hash
    }

    /// Injects `window.__nvBundleHash = "<hash>"` into the staged standalone entry HTML so
    /// `nv dev` browser clients report the exact published bundle hash in `ClientHello`
    /// (matching `hosts/web-shell/index.html`). Idempotent if already present.
    pub(crate) fn inject_dev_bundle_hash(&self, web_index: &str) -> Result<(), String> {
        let Some(ref pwa_dir) = self.pwa_stage else {
            return Ok(());
        };
        let html_path = pwa_dir.join(web_index);
        if !html_path.is_file() {
            return Ok(());
        }
        let raw = fs::read_to_string(&html_path)
            .map_err(|e| format!("failed to read '{}': {e}", html_path.display()))?;
        let updated = inject_bundle_hash_script(&raw, &self.hash);
        fs::write(&html_path, updated)
            .map_err(|e| format!("failed to write '{}': {e}", html_path.display()))
    }

    #[cfg(test)]
    pub(crate) fn from_existing_stage(
        pwa_stage: PathBuf,
        ext_stage: Option<PathBuf>,
    ) -> Result<Self, String> {
        let hash = web_shell::hash_staged_bundle_dir(&pwa_stage)?;
        Ok(Self { pwa_stage: Some(pwa_stage), ext_stage, hash })
    }
}

impl Drop for StagedStandaloneWeb {
    fn drop(&mut self) {
        if let Some(dir) = self.pwa_stage.take() {
            let _ = fs::remove_dir_all(dir);
        }
        if let Some(dir) = self.ext_stage.take() {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

struct TempDirGuard(Option<PathBuf>);

impl TempDirGuard {
    fn path(&self) -> &Path {
        self.0.as_deref().unwrap_or_else(|| Path::new(""))
    }

    fn disarm(mut self) -> Option<PathBuf> {
        self.0.take()
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        if let Some(dir) = self.0.take() {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

pub(crate) fn copy_file_ensuring_parent(src: &Path, dst: &Path) -> Result<(), String> {
    if !src.is_file() {
        return Err(format!("required asset not found: '{}'", src.display()));
    }
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    fs::copy(src, dst)
        .map_err(|e| format!("failed to copy '{}' -> '{}': {e}", src.display(), dst.display()))?;
    Ok(())
}

fn copy_dir_contents(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("failed to create '{}': {e}", dst.display()))?;
    let entries = fs::read_dir(src)
        .map_err(|e| format!("failed to read '{}': {e}", src.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("failed to iterate '{}': {e}", src.display()))?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_dir_contents(&from, &to)?;
        } else {
            fs::copy(&from, &to).map_err(|e| {
                format!("failed to copy '{}' -> '{}': {e}", from.display(), to.display())
            })?;
        }
    }
    Ok(())
}

/// Copies the app crate's `assets/` (when present) to `<stage>/assets/`, where the web image leaf
/// points `asset://<rel>` (`assets/<rel>` relative to the document).
#[cfg(test)]
pub(crate) fn stage_app_assets(manifest_dir: &Path, stage: &Path) -> Result<(), String> {
    let default_assets = nativeview_cli::manifest::AssetsSection::default();
    super::assets_stage::stage_assets(&super::assets_stage::AssetStageSpec {
        manifest_dir,
        bundle_root: stage,
        cdn_out_dir: stage,
        assets: &default_assets,
        bundle_is_assets_dir: false,
    })?;
    Ok(())
}

/// Stages `[app.splash]` image assets under `<stage>/assets/...` and injects `#nv-splash` markup
/// and CSS into the staged `index.html` (idempotent if `#nv-splash` is already authored).
pub(crate) fn stage_web_splash(
    artwork: &mut Artwork<'_>,
    stage: &Path,
    index_rel: &str,
    splash: &SplashSection,
) -> Result<(), String> {
    for rel in [splash.image.as_deref(), splash.dark_image.as_deref()].into_iter().flatten() {
        let bytes = artwork.bytes(rel)?;
        let dst = stage.join(SplashSection::web_asset_rel_path(rel));
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
        }
        fs::write(&dst, bytes).map_err(|e| format!("failed to write '{}': {e}", dst.display()))?;
    }
    let index_path = stage.join(index_rel);
    let html = fs::read_to_string(&index_path)
        .map_err(|e| format!("failed to read staged web index '{}': {e}", index_path.display()))?;
    let injected = inject_web_splash_html(&html, splash);
    if injected != html {
        fs::write(&index_path, injected).map_err(|e| {
            format!("failed to write splash-injected web index '{}': {e}", index_path.display())
        })?;
    }
    Ok(())
}

/// A fresh web stage can also contain explicit extension assets. Never replace
/// an authored file with a generated icon of the same name.
pub(crate) fn stage_web_icons(stage: &Path, image: &Image, sizes: &[u32]) -> Result<(), String> {
    for &side in sizes {
        let path = stage.join(WebSection::icon_filename(side));
        let png = image.icon(side)?;
        fs::File::create_new(&path).and_then(|mut file| file.write_all(&png))
            .map_err(|e| format!("failed to stage web app icon '{}': {e}", path.display()))?;
    }
    Ok(())
}

/// Emits `manifest.webmanifest` into `<stage>/` and injects `<link rel="manifest" href="manifest.webmanifest">`
/// into the staged HTML document (idempotent when a `rel="manifest"` link is already authored).
pub(crate) fn stage_web_pwa_manifest(
    stage: &Path,
    index_rel: &str,
    manifest: &NvManifest,
    info: &ManifestAppInfo,
) -> Result<(), String> {
    let pwa_json = manifest.emit_web_pwa_manifest_json(info).map_err(|e| e.to_string())?;
    let manifest_path = stage.join("manifest.webmanifest");
    fs::write(&manifest_path, pwa_json).map_err(|e| {
        format!("failed to write web manifest '{}': {e}", manifest_path.display())
    })?;
    let index_path = stage.join(index_rel);
    let html = fs::read_to_string(&index_path)
        .map_err(|e| format!("failed to read staged web index '{}': {e}", index_path.display()))?;
    let depth = Path::new(index_rel).components().count().saturating_sub(1);
    let linked = inject_web_manifest_link(&html, &format!("{}manifest.webmanifest", "../".repeat(depth)));
    if linked != html {
        fs::write(&index_path, linked).map_err(|e| {
            format!("failed to write manifest-linked web index '{}': {e}", index_path.display())
        })?;
    }
    Ok(())
}

/// Stages `.well-known/apple-app-site-association`, `.well-known/assetlinks.json`, and Safari
/// Smart App Banner `<meta name="apple-itunes-app">` injection into the staged web bundle when
/// configured in `nativeview.toml`.
pub(crate) fn stage_web_associations(
    stage: &Path,
    index_rel: &str,
    manifest: &NvManifest,
    info: &ManifestAppInfo,
) -> Result<(), String> {
    if let Some(aasa) = manifest.emit_apple_app_site_association(info, None) {
        let well_known = stage.join(".well-known");
        fs::create_dir_all(&well_known)
            .map_err(|e| format!("failed to create '{}': {e}", well_known.display()))?;
        let path = well_known.join("apple-app-site-association");
        fs::write(&path, aasa)
            .map_err(|e| format!("failed to write '{}': {e}", path.display()))?;
    }
    if let Some(assetlinks) = manifest.emit_android_asset_links(info) {
        let well_known = stage.join(".well-known");
        fs::create_dir_all(&well_known)
            .map_err(|e| format!("failed to create '{}': {e}", well_known.display()))?;
        let path = well_known.join("assetlinks.json");
        fs::write(&path, assetlinks)
            .map_err(|e| format!("failed to write '{}': {e}", path.display()))?;
    }
    if let Some(meta) = manifest.emit_apple_smart_app_banner_meta(info) {
        let index_path = stage.join(index_rel);
        let html = fs::read_to_string(&index_path)
            .map_err(|e| format!("failed to read staged web index '{}': {e}", index_path.display()))?;
        let injected = inject_apple_smart_app_banner_html(&html, &meta);
        if injected != html {
            fs::write(&index_path, injected).map_err(|e| {
                format!(
                    "failed to write Smart App Banner web index '{}': {e}",
                    index_path.display()
                )
            })?;
        }
    }
    Ok(())
}

/// Performs one-time generated-policy codegen + `wasm32-unknown-unknown` target validation for
/// `app`, routing subprocess output through `log_sink` when provided.
pub(crate) fn prepare_web_app_toolchain_logged(
    app: &AppContext,
    sdk_root: Option<&NvSdkRoot>,
    log_sink: Option<&LogLineSink>,
) -> Result<WebShellToolchain, String> {
    if let Some(sdk_root) = sdk_root {
        crate::codegen::ensure_sdk_abi_headers_logged(sdk_root, log_sink)?;
    }
    web_shell::ensure_wasm32_target_logged(&app.manifest_dir, log_sink)?;
    Ok(WebShellToolchain)
}

/// Performs one-time generated-policy codegen + `wasm32-unknown-unknown` target validation for
/// `app`.
pub(crate) fn prepare_web_app_toolchain(
    app: &AppContext,
    sdk_root: Option<&NvSdkRoot>,
) -> Result<WebShellToolchain, String> {
    prepare_web_app_toolchain_logged(app, sdk_root, None)
}

pub(super) fn emit_web_info(log_sink: Option<&LogLineSink>, line: &str) {
    if let Some(sink) = log_sink {
        sink(false, line);
    } else {
        println!("{line}");
    }
}

/// Lock-free staging phase: compiles `app` to `wasm32-unknown-unknown --features web`, generates
/// the glue (`nativeview_web_pack::bindgen`), runs `nativeview-web-pack` (release: full flatten/minify/wasm-opt/hashing/
/// precompress/manifest/preload; debug: fast snippet flatten only), and populates unique sibling
/// staging directories under `out_dir` without touching any existing live `pwa/` or `extension/`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn stage_web_app_with_toolchain_logged(
    app: &AppContext,
    manifest: &NvManifest,
    out_dir: &Path,
    profile: BuildProfile,
    web_engine: WebEngine,
    extra_features: &[String],
    _prepared: &WebShellToolchain,
    log_sink: Option<&LogLineSink>,
) -> Result<StagedStandaloneWeb, String> {
    if !app.has_web_feature {
        return Err(format!(
            "package '{}' does not declare a `[features] web` feature in {}",
            app.package_name,
            app.manifest_path.display()
        ));
    }

    fs::create_dir_all(out_dir)
        .map_err(|e| format!("failed to create '{}': {e}", out_dir.display()))?;
    let seq = WEB_STAGE_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let pwa_stage_path = out_dir.join(format!(".pwa.staging-{pid}-{seq}"));
    if pwa_stage_path.exists() {
        fs::remove_dir_all(&pwa_stage_path)
            .map_err(|e| format!("failed to clean '{}': {e}", pwa_stage_path.display()))?;
    }
    fs::create_dir_all(&pwa_stage_path)
        .map_err(|e| format!("failed to create '{}': {e}", pwa_stage_path.display()))?;
    let pwa_guard = TempDirGuard(Some(pwa_stage_path));

    let is_release = profile != BuildProfile::Debug;
    let mut raw_bindgen_guard = None;
    let mut bindings_opt = None;
    let mut bindgen_target_opt = None;
    if web_engine != WebEngine::Js {
        emit_web_info(
            log_sink,
            &format!("==> Building '{}' for {WASM_TARGET} (--features web)...", app.package_name),
        );
        let wasm_path =
            build_artifact_with_log_sink(&app_wasm_spec(app, profile, extra_features), log_sink)?;

        raw_bindgen_guard = if is_release {
            let raw_dir = out_dir.join(format!(".bindgen.staging-{pid}-{seq}"));
            if raw_dir.exists() {
                fs::remove_dir_all(&raw_dir)
                    .map_err(|e| format!("failed to clean '{}': {e}", raw_dir.display()))?;
            }
            fs::create_dir_all(&raw_dir)
                .map_err(|e| format!("failed to create '{}': {e}", raw_dir.display()))?;
            Some(TempDirGuard(Some(raw_dir)))
        } else {
            fs::create_dir_all(pwa_guard.path().join("pkg"))
                .map_err(|e| format!("failed to create '{}': {e}", pwa_guard.path().join("pkg").display()))?;
            None
        };

        emit_web_info(log_sink, "==> Generating JS/WASM bindings...");
        let bindgen_out = raw_bindgen_guard
            .as_ref()
            .map(TempDirGuard::path)
            .unwrap_or_else(|| pwa_guard.path());
        let bindgen_target = if is_release {
            bindgen_out.to_path_buf()
        } else {
            bindgen_out.join("pkg")
        };
        let bindings = nativeview_web_pack::bindgen::bindgen_web(
            &wasm_path,
            &bindgen_target,
            &nativeview_web_pack::bindgen::BindgenOptions {
                remove_producers_section: is_release,
                ..Default::default()
            },
        )?;
        bindgen_target_opt = Some(bindgen_target);
        bindings_opt = Some(bindings);
    }

    let web_src = app.manifest_dir.join(&manifest.web.root);
    copy_file_ensuring_parent(
        &web_src.join(&manifest.web.index),
        &pwa_guard.path().join(&manifest.web.index),
    )?;
    let mut artwork = Artwork::new(&app.manifest_dir);
    if let Some(rel) = &manifest.app.icon {
        stage_web_icons(pwa_guard.path(), artwork.image(rel)?, &WebSection::PWA_ICON_SIZES)?;
    }
    super::assets_stage::stage_assets(&super::assets_stage::AssetStageSpec {
        manifest_dir: &app.manifest_dir, bundle_root: pwa_guard.path(),
        cdn_out_dir: out_dir, assets: &manifest.assets, bundle_is_assets_dir: false,
    })?;
    if let Some(splash) = &manifest.app.splash {
        stage_web_splash(&mut artwork, pwa_guard.path(), &manifest.web.index, splash)?;
    }
    let info = app.manifest_app_info();
    crate::build::package::updater_config::stage_updater_config_if_needed(
        manifest, &info, Some("web"), Some("wasm32"), &app.host_modules, pwa_guard.path(),
    )?;
    if manifest.app.has_package_artwork() {
        stage_web_pwa_manifest(pwa_guard.path(), &manifest.web.index, manifest, &info)?;
    }
    stage_web_associations(pwa_guard.path(), &manifest.web.index, manifest, &info)?;

    let state_root = app.workspace_root.join("target");
    let release_manifest = if web_engine == WebEngine::Js {
        Some(fallback::pack_js_only_web_pwa(
            app,
            pwa_guard.path(),
            &manifest.web,
            profile,
            extra_features,
            Some(&state_root),
            log_sink,
        )?)
    } else if is_release {
        let bindings = bindings_opt.as_ref().ok_or_else(|| "missing web bindings".to_owned())?;
        let mut packed_manifest = pack::pack_release_web_pwa(
            bindings,
            pwa_guard.path(),
            &app.lib_name,
            &manifest.web,
            &[web_src.as_path(), app.manifest_dir.as_path()],
            Some(&state_root),
            log_sink,
            web_engine == WebEngine::Wasm,
        )?;
        if web_engine == WebEngine::Dual {
            let split_prefix = (!packed_manifest.wasm_chunks.is_empty())
                .then_some(nativeview_web_pack::wasm_split::SPLIT_SYMBOL_PREFIX);
            let fb = fallback::build_js_fallback_for_app(
                app,
                pwa_guard.path(),
                profile,
                extra_features,
                true,
                true,
                split_prefix,
                Some(&state_root),
                log_sink,
            )?;
            packed_manifest = fallback::attach_dual_boot_to_release_manifest(
                packed_manifest,
                pwa_guard.path(),
                &app.lib_name,
                &manifest.web,
                fb,
            )?;
        }
        Some(packed_manifest)
    } else {
        let bindings = bindings_opt.as_ref().ok_or_else(|| "missing web bindings".to_owned())?;
        pack::flatten_dev_web_pkg(bindings)?;
        if web_engine == WebEngine::Dual {
            fallback::attach_dev_dual_boot(
                app,
                pwa_guard.path(),
                &manifest.web,
                extra_features,
                log_sink,
            )?;
        }
        None
    };

    let ext_guard = if let Some(ext) = &manifest.web.extension {
        let ext_stage_path = out_dir.join(format!(".extension.staging-{pid}-{seq}"));
        if ext_stage_path.exists() {
            fs::remove_dir_all(&ext_stage_path)
                .map_err(|e| format!("failed to clean '{}': {e}", ext_stage_path.display()))?;
        }
        fs::create_dir_all(&ext_stage_path)
            .map_err(|e| format!("failed to create '{}': {e}", ext_stage_path.display()))?;
        let guard = TempDirGuard(Some(ext_stage_path));
        let info = app.manifest_app_info();
        let mv3_json = manifest.emit_web_mv3_manifest_json(&info).map_err(|e| e.to_string())?;
        fs::write(guard.path().join("manifest.json"), mv3_json)
            .map_err(|e| format!("failed to write extension manifest.json: {e}"))?;
        copy_file_ensuring_parent(&web_src.join(&ext.popup), &guard.path().join(&ext.popup))?;
        copy_file_ensuring_parent(
            &web_src.join(&ext.service_worker),
            &guard.path().join(&ext.service_worker),
        )?;
        for asset in &ext.assets {
            copy_file_ensuring_parent(&web_src.join(asset), &guard.path().join(asset))?;
        }
        if let Some(rel) = &manifest.app.icon {
            stage_web_icons(guard.path(), artwork.image(rel)?, &WebSection::EXTENSION_ICON_SIZES)?;
        }
        if let Some(ref packed_manifest) = release_manifest {
            pack::stage_release_extension_assets(
                pwa_guard.path(),
                guard.path(),
                packed_manifest,
                &app.lib_name,
                ext,
            )?;
        } else if let Some(ref bindgen_target) = bindgen_target_opt {
            copy_dir_contents(bindgen_target, &guard.path().join("pkg"))?;
        }
        Some(guard)
    } else {
        None
    };

    drop(raw_bindgen_guard);

    let hash = web_shell::hash_staged_bundle_dir(pwa_guard.path())?;
    Ok(StagedStandaloneWeb {
        pwa_stage: pwa_guard.disarm(),
        ext_stage: ext_guard.and_then(TempDirGuard::disarm),
        hash,
    })
}

fn swap_staged_dir(stage: &Path, live: &Path) -> Result<(), String> {
    let parent = live.parent().unwrap_or(live);
    let seq = WEB_STAGE_SEQ.fetch_add(1, Ordering::Relaxed);
    let backup = parent.join(format!(
        ".{}.prev-{}-{seq}",
        live.file_name().and_then(|n| n.to_str()).unwrap_or("dir"),
        std::process::id()
    ));
    let had_live = live.exists();
    if had_live {
        fs::rename(live, &backup).map_err(|e| {
            format!("failed to rotate '{}' -> '{}': {e}", live.display(), backup.display())
        })?;
    }
    if let Err(err) = fs::rename(stage, live) {
        if had_live {
            let _ = fs::rename(&backup, live);
        }
        return Err(format!(
            "failed to publish '{}' -> '{}': {err}",
            stage.display(),
            live.display()
        ));
    }
    if had_live {
        let _ = fs::remove_dir_all(&backup);
    }
    Ok(())
}

/// Atomic directory-swap publish phase (intended to run under the short HTTP `web_lock.write()`).
pub(crate) fn publish_staged_web_app(
    mut staged: StagedStandaloneWeb,
    out_dir: &Path,
) -> Result<BuiltWebBundle, String> {
    let pwa_stage = staged
        .pwa_stage
        .take()
        .ok_or_else(|| "staged standalone web bundle already consumed".to_owned())?;
    let pwa_guard = TempDirGuard(Some(pwa_stage));
    let ext_guard = staged.ext_stage.take().map(|p| TempDirGuard(Some(p)));

    fs::create_dir_all(out_dir)
        .map_err(|e| format!("failed to create '{}': {e}", out_dir.display()))?;
    let pwa_dir = out_dir.join("pwa");
    swap_staged_dir(pwa_guard.path(), &pwa_dir)?;
    let _ = pwa_guard.disarm();

    let extension_dir = if let Some(guard) = ext_guard {
        let ext_dir = out_dir.join("extension");
        swap_staged_dir(guard.path(), &ext_dir)?;
        let _ = guard.disarm();
        Some(ext_dir)
    } else {
        None
    };

    Ok(BuiltWebBundle { pwa_dir, extension_dir })
}

/// Compiles `app` to `wasm32-unknown-unknown --features web`, generates the glue, and stages
/// `<out_dir>/pwa/` (plus `<out_dir>/extension/` when `[web.extension]` is present).
pub(crate) fn build_web_app(
    app: &AppContext,
    sdk_root: Option<&NvSdkRoot>,
    manifest: &NvManifest,
    out_dir: &Path,
    profile: BuildProfile,
    web_engine: WebEngine,
    extra_features: &[String],
) -> Result<BuiltWebBundle, String> {
    if !app.has_web_feature {
        return Err(format!(
            "package '{}' does not declare a `[features] web` feature in {}",
            app.package_name,
            app.manifest_path.display()
        ));
    }
    let toolchain = prepare_web_app_toolchain(app, sdk_root)?;
    let staged = stage_web_app_with_toolchain_logged(
        app,
        manifest,
        out_dir,
        profile,
        web_engine,
        extra_features,
        &toolchain,
        None,
    )?;
    publish_staged_web_app(staged, out_dir)
}

/// Serves a built Web PWA bundle over `127.0.0.1:<http_port>`, redirecting `/` to
/// `/{manifest.web.index}` when a non-default index filename is configured.
pub(crate) fn serve_web_bundle(
    pwa_dir: PathBuf,
    extension_dir: Option<PathBuf>,
    index: &str,
    http_port: u16,
) -> Result<(), String> {
    use std::net::TcpListener;
    use std::sync::{Arc, RwLock};

    let listener = TcpListener::bind(("127.0.0.1", http_port))
        .map_err(|e| format!("failed to bind http://127.0.0.1:{http_port}: {e}"))?;
    let bound_port = listener.local_addr().map(|a| a.port()).unwrap_or(http_port);
    println!("==> Serving {} at http://localhost:{bound_port}/", pwa_dir.display());
    if let Some(ext) = extension_dir {
        println!("    Extension (MV3): {}", ext.display());
    }
    let redirect = crate::static_http::custom_index_redirect(index);
    crate::static_http::serve(listener, pwa_dir, Arc::new(RwLock::new(())), redirect);
    Ok(())
}

fn inject_bundle_hash_script(html: &str, hash: &str) -> String {
    let cleaned = if let Some(start) = html.find("<script data-nv-bundle-hash>")
        && let Some(end_rel) = html[start..].find("</script>")
    {
        format!("{}{}", &html[..start], &html[start + end_rel + "</script>".len()..])
    } else {
        html.to_owned()
    };
    let tag = format!("<script data-nv-bundle-hash>window.__nvBundleHash=\"{hash}\";</script>");
    let bytes = cleaned.as_bytes();
    let find_tag = |needle: &[u8]| bytes.windows(needle.len()).position(|w| w.eq_ignore_ascii_case(needle));
    if let Some(pos) = find_tag(b"</head>").or_else(|| find_tag(b"</body>")) {
        format!("{}{tag}{}", &cleaned[..pos], &cleaned[pos..])
    } else {
        format!("{tag}{cleaned}")
    }
}

#[cfg(test)]
mod tests;
