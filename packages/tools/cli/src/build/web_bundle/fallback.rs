//! Zero-WASM (`rustc-codegen-js`) fallback and JS-only web bundling for `nv build -t web`.

use std::fs;
use std::path::Path;

use nativeview_cli::manifest::{BuildStdMode, WebSection};
use nativeview_web_delivery::boot_plan::{PreconnectOrigin, WebBootPlan};
use nativeview_web_delivery::manifest::{
    ASSET_MANIFEST_FILENAME, AssetManifest, JsFallbackAssets, resolve_asset_url,
};
use nativeview_web_pack::hosting::{HostingAdapter, HostingConfigOptions, emit_hosting_config};
use nativeview_web_pack::html::{
    emit_js_fallback_boot_module, rewrite_pkg_entry_specifiers, rewrite_standalone_html_with_plan,
};
use nativeview_web_pack::js_codegen::{
    BuildStdSupport, JsCodegenBuildSpec, pack_js_fallback, probe_build_std_support,
    wasm_build_std_cargo_args,
};
use nativeview_web_pack::manifest_json::encode_asset_manifest;
use nativeview_web_pack::wasm_split::SPLIT_SYMBOL_PREFIX;

use crate::cargo_env::{AppContext, BuildProfile, LogLineSink};

use super::emit_web_info;
use super::pack::relative_base_prefix;

/// Resolves optional Cargo `-Zbuild-std` flags for size-optimized `std` on `wasm32` release builds,
/// preserving a clean fallback to prebuilt `std` when `-Zbuild-std` is unavailable under `Auto`.
pub(super) fn resolve_wasm_build_std_args(
    mode: BuildStdMode,
    profile: BuildProfile,
    working_dir: &Path,
    log_sink: Option<&LogLineSink>,
) -> Result<Vec<String>, String> {
    if !profile.is_release() || mode == BuildStdMode::Off {
        return Ok(Vec::new());
    }
    let support = probe_build_std_support(working_dir);
    resolve_wasm_build_std_args_with_support(mode, profile, &support, log_sink)
}

fn resolve_wasm_build_std_args_with_support(
    mode: BuildStdMode,
    profile: BuildProfile,
    support: &BuildStdSupport,
    log_sink: Option<&LogLineSink>,
) -> Result<Vec<String>, String> {
    if !profile.is_release() || mode == BuildStdMode::Off {
        return Ok(Vec::new());
    }
    if support.supported {
        return Ok(wasm_build_std_cargo_args().into_iter().map(str::to_owned).collect());
    }
    let reason = support
        .reason
        .as_deref()
        .unwrap_or("nightly rustc with `rust-src` is required");
    match mode {
        BuildStdMode::On => Err(format!(
            "[web].optimize_std = \"on\" requires `-Zbuild-std` with `optimize_for_size`, \
             but it is unavailable: {reason}"
        )),
        BuildStdMode::Auto => {
            emit_web_info(
                log_sink,
                &format!(
                    "==> Info: skipping `-Zbuild-std` optimize_for_size ({reason}); \
                     using prebuilt wasm32 std"
                ),
            );
            Ok(Vec::new())
        }
        BuildStdMode::Off => Ok(Vec::new()),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_js_fallback_for_app(
    app: &AppContext,
    pwa_stage: &Path,
    profile: BuildProfile,
    optimize_std: bool,
    extra_features: &[String],
    precompress: bool,
    emit_sri: bool,
    split_prefix: Option<&str>,
    state_root: Option<&Path>,
    log_sink: Option<&LogLineSink>,
) -> Result<JsFallbackAssets, String> {
    let is_release = profile.is_release();
    emit_web_info(
        log_sink,
        &format!(
            "==> Compiling zero-WASM JS fallback for '{}' (rustc-codegen-js, {})...",
            app.package_name,
            if is_release { "release" } else { "dev" }
        ),
    );
    let mut features = vec!["web".to_owned()];
    for f in extra_features {
        if !features.iter().any(|existing| existing == f) {
            features.push(f.clone());
        }
    }
    let spec = JsCodegenBuildSpec {
        manifest_path: app.manifest_path.clone(),
        package: Some(app.package_name.clone()),
        lib: true,
        crate_type_override: None,
        locked: app.has_lockfile,
        lib_stem: app.lib_name.clone(),
        profile: if is_release { "release" } else { "dev" }.to_owned(),
        features,
        no_default_features: true,
        extra_cargo_args: Vec::new(),
        target_dir: app.target_directory.clone(),
        out_dir: pwa_stage.to_path_buf(),
        assets_subdir: "assets".to_owned(),
        release: is_release,
        optimize_std,
        precompress,
        emit_sri,
        cache_dir: state_root.map(|r| r.join("nv-web-cache")),
        split_prefix: split_prefix.map(str::to_owned),
    };
    pack_js_fallback(&spec).map_err(|e| format!("js-codegen fallback failed: {e}"))
}

/// Attaches a `JsFallbackAssets` pair and hashed dual-boot wrapper (`assets/<lib>.boot.<h>.js`)
/// to a packed release `AssetManifest`, rewriting `assets.manifest.json`, optional hosting config,
/// and `pwa_stage/<web.index>` (zero user HTML changes).
pub(super) fn attach_dual_boot_to_release_manifest(
    mut manifest: AssetManifest,
    pwa_stage: &Path,
    lib_name: &str,
    web: &WebSection,
    fallback: JsFallbackAssets,
) -> Result<AssetManifest, String> {
    let wasm_entry_file = manifest
        .entry
        .path
        .rsplit('/')
        .next()
        .unwrap_or(&manifest.entry.path)
        .to_owned();
    let boot_rec = emit_js_fallback_boot_module(
        pwa_stage,
        "assets",
        lib_name,
        Some(&format!("./{wasm_entry_file}")),
        &fallback,
        true,
        true,
    )
    .map_err(|e| format!("failed to emit dual-boot wrapper: {e}"))?;

    let prev_entry = std::mem::replace(&mut manifest.entry, boot_rec);
    manifest.chunks.insert(0, prev_entry);
    manifest.js_fallback = Some(fallback);

    write_manifest_and_hosting(pwa_stage, &manifest, web)?;
    rewrite_index_with_manifest(pwa_stage, lib_name, web, &manifest)?;
    Ok(manifest)
}

/// Builds a JS-only (`WebEngine::Js`) web bundle without running LLVM `wasm32`, `wasm-bindgen`,
/// or `wasm-opt`.
#[allow(clippy::too_many_arguments)]
pub(super) fn pack_js_only_web_pwa(
    app: &AppContext,
    pwa_stage: &Path,
    web: &WebSection,
    profile: BuildProfile,
    extra_features: &[String],
    state_root: Option<&Path>,
    log_sink: Option<&LogLineSink>,
) -> Result<AssetManifest, String> {
    let is_release = profile.is_release();
    let fallback = build_js_fallback_for_app(
        app,
        pwa_stage,
        profile,
        web.optimize_std.resolve_js_std(is_release),
        extra_features,
        is_release,
        is_release,
        is_release.then_some(SPLIT_SYMBOL_PREFIX),
        state_root,
        log_sink,
    )?;
    let boot_rec = emit_js_fallback_boot_module(
        pwa_stage,
        "assets",
        &app.lib_name,
        None,
        &fallback,
        is_release,
        is_release,
    )
    .map_err(|e| format!("failed to emit JS-only boot wrapper: {e}"))?;

    let manifest = AssetManifest {
        js_fallback: Some(fallback),
        ..AssetManifest::new(boot_rec)
    };
    write_manifest_and_hosting(pwa_stage, &manifest, web)?;
    rewrite_index_with_manifest(pwa_stage, &app.lib_name, web, &manifest)?;
    for line in manifest.format_size_table(None).lines() {
        emit_web_info(log_sink, &format!("    {line}"));
    }
    Ok(manifest)
}

/// Attaches a dev dual-boot wrapper (`assets/<lib>.boot.<h>.js`) pointing to `../pkg/<lib>.js`
/// when `WebAssembly` is present and `./shim.<h>.js` + `./<lib>.fallback.<h>.js` otherwise.
pub(super) fn attach_dev_dual_boot(
    app: &AppContext,
    pwa_stage: &Path,
    web: &WebSection,
    extra_features: &[String],
    log_sink: Option<&LogLineSink>,
) -> Result<(), String> {
    let fallback = build_js_fallback_for_app(
        app,
        pwa_stage,
        BuildProfile::Debug,
        false,
        extra_features,
        false,
        false,
        None,
        None,
        log_sink,
    )?;
    let boot_rec = emit_js_fallback_boot_module(
        pwa_stage,
        "assets",
        &app.lib_name,
        Some(&format!("../pkg/{}.js", app.lib_name)),
        &fallback,
        false,
        false,
    )
    .map_err(|e| format!("failed to emit dev dual-boot wrapper: {e}"))?;

    let index_path = pwa_stage.join(&web.index);
    if index_path.is_file() {
        let html = fs::read_to_string(&index_path)
            .map_err(|e| format!("failed to read '{}': {e}", index_path.display()))?;
        let base_prefix = relative_base_prefix(&web.index);
        let boot_url = resolve_asset_url(&base_prefix, &boot_rec.path);
        let rewritten = rewrite_pkg_entry_specifiers(&html, &app.lib_name, &boot_url);
        if rewritten != html {
            fs::write(&index_path, rewritten)
                .map_err(|e| format!("failed to write '{}': {e}", index_path.display()))?;
        }
    }
    Ok(())
}

fn write_manifest_and_hosting(
    pwa_stage: &Path,
    manifest: &AssetManifest,
    web: &WebSection,
) -> Result<(), String> {
    let manifest_path = pwa_stage.join(ASSET_MANIFEST_FILENAME);
    let json = encode_asset_manifest(manifest)
        .map_err(|e| format!("failed to serialize {ASSET_MANIFEST_FILENAME}: {e}"))?;
    fs::write(&manifest_path, json)
        .map_err(|e| format!("failed to write '{}': {e}", manifest_path.display()))?;

    if web.adapter != HostingAdapter::Static {
        let preconnect_origins: Vec<PreconnectOrigin> = web
            .preconnect
            .iter()
            .filter_map(|url| PreconnectOrigin::from_url(url, None))
            .collect();
        let mut routes = vec!["/".to_owned()];
        let idx_route = format!("/{}", web.index.trim_start_matches('/'));
        if !routes.contains(&idx_route) {
            routes.push(idx_route);
        }
        let sw_cfg = web.pwa.as_ref().and_then(|p| p.service_worker.as_ref());
        let sw_scope = sw_cfg
            .and_then(|s| s.scope.clone())
            .or_else(|| web.pwa.as_ref().and_then(|p| p.scope.clone()));
        let hosting_opts = HostingConfigOptions {
            base_path: "/".to_owned(),
            assets_subdir: "assets".to_owned(),
            html_routes: routes,
            enable_dictionaries: web.dictionaries,
            preconnect_origins,
            sw_path: sw_cfg.map(|_| format!("/{}", nativeview_web_pack::pwa_sw::PWA_SW_FILENAME)),
            sw_scope,
            manifest_path: web.pwa.as_ref().map(|_| "/manifest.webmanifest".to_owned()),
        };
        emit_hosting_config(pwa_stage, manifest, web.adapter, &hosting_opts)
            .map_err(|e| format!("failed to emit hosting config: {e}"))?;
    }
    Ok(())
}

fn rewrite_index_with_manifest(
    pwa_stage: &Path,
    lib_name: &str,
    web: &WebSection,
    manifest: &AssetManifest,
) -> Result<(), String> {
    let index_path = pwa_stage.join(&web.index);
    if !index_path.is_file() {
        return Ok(());
    }
    let html = fs::read_to_string(&index_path)
        .map_err(|e| format!("failed to read staged web index '{}': {e}", index_path.display()))?;
    let base_prefix = relative_base_prefix(&web.index);
    let preconnect_origins: Vec<PreconnectOrigin> = web
        .preconnect
        .iter()
        .filter_map(|url| PreconnectOrigin::from_url(url, None))
        .collect();
    let mut boot_plan = WebBootPlan::from_manifest(manifest, &base_prefix);
    for origin in &preconnect_origins {
        boot_plan.add_preconnect_origin(origin.clone());
    }
    let rewritten = rewrite_standalone_html_with_plan(&html, lib_name, &boot_plan);
    if rewritten != html {
        fs::write(&index_path, rewritten).map_err(|e| {
            format!("failed to write packed web index '{}': {e}", index_path.display())
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_wasm_build_std_respects_mode_profile_and_fallback() {
        let supported = BuildStdSupport { supported: true, reason: None };
        let unsupported = BuildStdSupport {
            supported: false,
            reason: Some("stable rustc".to_owned()),
        };

        assert!(
            resolve_wasm_build_std_args_with_support(
                BuildStdMode::Auto,
                BuildProfile::Debug,
                &supported,
                None,
            )
            .expect("debug")
            .is_empty()
        );
        assert!(
            resolve_wasm_build_std_args_with_support(
                BuildStdMode::Off,
                BuildProfile::Release,
                &supported,
                None,
            )
            .expect("off")
            .is_empty()
        );
        assert_eq!(
            resolve_wasm_build_std_args_with_support(
                BuildStdMode::Auto,
                BuildProfile::Release,
                &supported,
                None,
            )
            .expect("auto supported"),
            vec![
                "-Zbuild-std=std,panic_abort".to_owned(),
                "-Zbuild-std-features=optimize_for_size".to_owned(),
            ]
        );
        assert!(
            resolve_wasm_build_std_args_with_support(
                BuildStdMode::Auto,
                BuildProfile::Release,
                &unsupported,
                None,
            )
            .expect("auto fallback")
            .is_empty()
        );
        let err = resolve_wasm_build_std_args_with_support(
            BuildStdMode::On,
            BuildProfile::Release,
            &unsupported,
            None,
        )
        .expect_err("explicit on must fail when unsupported");
        assert!(err.contains("stable rustc"), "{err}");
    }
}
