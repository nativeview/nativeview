//! Physical iPhone (`iphoneos` / `aarch64-apple-ios`) static host builder, `NvApp.framework`
//! packager, `.xcodeproj` driver, and `xcodebuild -allowProvisioningUpdates` integration.

mod config;
mod host;
mod plan;
#[cfg(test)]
mod tests;
pub(crate) mod validate;
mod xcodebuild;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use nativeview_cli::manifest::NvManifest;

use super::clip::{
    app_clip_has_distinct_rust_config, app_clip_static_leaf_spec, merge_app_clip_features,
    resolve_app_clip_host_modules, ResolvedAppClipCrate,
};
use super::devicectl::resolve_apple_team_id;
use super::ios_bundle::{ios_cargo_env, resolve_apple_sdk};
use super::macos_bundle::run_checked;
use super::xcode_proj::emit_ios_xcode_project;
use super::xcode_script::{IosAppClipXcodeSpec, IosXcodeProjectSpec};
use crate::build::export_pkg::native_libs::{
    assemble_ios_framework_slice, has_rust_target_installed, ios_dynamic_framework_rustc_args,
    IOS_DEVICE_RUST_TARGET,
};
use crate::build::options::{resolve_build_profile, AppFeatureSelection};
use crate::build::static_leaf::{build_static_app_lib, BuiltStaticAppLib, StaticLeafSpec};
use crate::build::target::BuildTarget;
use crate::cargo_env::{build_artifact_with_rustc_args, AppContext, BuildProfile, NvSdkRoot};

#[allow(unused_imports)]
pub(crate) use config::{
    apply_plist_build_number, parse_ios_export_method, resolve_asc_auth, resolve_asc_auth_from,
    validate_build_number, AscAuthKey, IosExportMethod,
};
#[allow(unused_imports)]
pub(crate) use host::{
    build_host_archive,
    ensure_ios_static_host, ios_device_app_cdylib_spec, ios_device_app_clip_cdylib_spec,
    ios_device_app_clip_rustc_args, ios_static_host_cache_dir,
    ios_static_host_cmake_configure_args, parse_ios_link_manifest, IosLinkManifest,
    IOS_STATIC_HOST_CMAKE_TARGET, NV_APP_FRAMEWORK_NAME,
};
pub(crate) use plan::format_ios_device_plan;
#[allow(unused_imports)]
pub(crate) use validate::{
    extract_plist_cf_bundle_executable_from_bytes, inspect_macho_slices,
    inspect_macho_slices_from_bytes, is_disallowed_ios_dylib_load_for_distribution,
    reconcile_ios_framework_dir, validate_ios_device_bundle,
    validate_ios_device_bundle_distribution_eligibility, validate_ios_device_link_manifest,
    validate_ios_device_staging_frameworks, validate_ios_device_xcodeproj_distribution_eligibility,
    IosBundleValidationMode,
};

/// Options controlling `nv build/run -t ios`.
#[derive(Debug, Clone, Default)]
pub(crate) struct IosDeviceBuildOptions {
    pub pair_only: bool,
    pub pair_uri: Option<String>,
    pub team_id: Option<String>,
    pub xcode_only: bool,
    pub open_xcode: bool,
    pub app_clip: bool,
    pub clip_url: Option<String>,
    pub build_number: Option<String>,
    pub archive: bool,
    pub export_method: Option<IosExportMethod>,
    pub upload: bool,
    pub submit: bool,
    pub asc_auth: Option<AscAuthKey>,
}

/// Output produced by [`build_ios_device_app`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IosDeviceBuildOutput {
    pub xcodeproj_dir: PathBuf,
    pub app_bundle: Option<PathBuf>,
    pub archive_path: Option<PathBuf>,
    pub export_dir: Option<PathBuf>,
    pub ipa_path: Option<PathBuf>,
    pub uploaded: bool,
    pub submission_id: Option<String>,
    pub framework_dir: Option<PathBuf>,
    pub bundle_id: String,
    pub team_id: Option<String>,
}

/// Full physical iPhone build: builds `NvApp.framework` (unless `pair_only`), cached `libnv_ios_host.a`,
/// emits `<Executable>.xcodeproj`, and optionally builds & signs via `xcodebuild -allowProvisioningUpdates`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_ios_device_app(
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    out_dir: &Path,
    profile: BuildProfile,
    clip_profile_opt: Option<BuildProfile>,
    wire_enabled: bool,
    static_link: bool,
    features: AppFeatureSelection<'_>,
    clip_crate: Option<&ResolvedAppClipCrate>,
    opts: &IosDeviceBuildOptions,
) -> Result<IosDeviceBuildOutput, String> {
    let release = profile.is_release();
    let clip_profile = clip_profile_opt.unwrap_or_else(|| {
        resolve_build_profile(release, profile.is_size_opt(), manifest.build.size_profile, BuildTarget::Ios, true)
    });
    if opts.app_clip && manifest.apple.app_clip.is_none() {
        return Err("--app-clip requires an `[apple.app_clip]` section in nativeview.toml".to_owned());
    }
    if !has_rust_target_installed(IOS_DEVICE_RUST_TARGET, &app.workspace_root) {
        return Err(format!("Rust target '{IOS_DEVICE_RUST_TARGET}' is not installed. Run: rustup target add {IOS_DEVICE_RUST_TARGET}"));
    }
    let sdkroot = resolve_apple_sdk("iphoneos")?;
    let min_ios = manifest.apple.min_ios.as_str();
    let info = app.manifest_app_info();
    let executable = manifest.resolved_executable(&info);
    let display_name = manifest.resolved_name(&info);
    let bundle_id = manifest.resolved_id(&info);
    let framework_bundle_id = format!("{bundle_id}.nvapp");
    fs::create_dir_all(out_dir).map_err(|e| format!("failed to create '{}': {e}", out_dir.display()))?;
    let clip_merged_features = manifest.apple.app_clip.as_ref().map(|c| merge_app_clip_features(c, features));
    let clip_distinct_fw = manifest
        .apple
        .app_clip
        .as_ref()
        .is_some_and(|c| app_clip_has_distinct_rust_config(c, features) || clip_profile != profile);
    let (framework_dir, static_app_lib, clip_static_app_lib): (Option<PathBuf>, Option<BuiltStaticAppLib>, Option<BuiltStaticAppLib>) =
        if opts.pair_only {
            println!("==> Skipping iOS (aarch64-apple-ios) app cross-compile (live-pairing thin client; Rust app runs on Mac).");
            (None, None, None)
        } else if static_link {
            let env = ios_cargo_env(Some(&sdkroot), min_ios);
            let leaf_spec = StaticLeafSpec::for_app(
                app, sdk_root.path(), wire_enabled, features, profile,
                Some(IOS_DEVICE_RUST_TARGET), env.clone(), false,
            );
            println!("==> Building unified static runtime+app archive '{}' ({IOS_DEVICE_RUST_TARGET}, min_ios={min_ios})...", app.package_name);
            let main_static_lib = build_static_app_lib(&leaf_spec)?;
            let clip_static_lib = if let Some(clip) = manifest.apple.app_clip.as_ref()
                && let Some((clip_ndf, clip_feats)) = clip_merged_features.as_ref()
                && clip_distinct_fw
            {
                let clip_leaf = app_clip_static_leaf_spec(
                    app, clip_crate, sdk_root.path(), clip, wire_enabled, *clip_ndf, clip_feats,
                    clip_profile, IOS_DEVICE_RUST_TARGET, env,
                );
                println!("==> Building unified static App Clip archive '{}' ({IOS_DEVICE_RUST_TARGET}, min_ios={min_ios})...", clip_leaf.app_package_name);
                Some(build_static_app_lib(&clip_leaf)?)
            } else {
                None
            };
            (None, Some(main_static_lib), clip_static_lib)
        } else {
        println!(
            "==> Building app cdylib '{}' ({IOS_DEVICE_RUST_TARGET}, min_ios={min_ios})...",
            app.package_name
        );
        let rustc_args = ios_dynamic_framework_rustc_args(NV_APP_FRAMEWORK_NAME, release);
        let dylib = build_artifact_with_rustc_args(
            &ios_device_app_cdylib_spec(app, profile, features, Some(&sdkroot), min_ios),
            &rustc_args,
        )?;
        let fw_root = out_dir.join("Frameworks");
        let fw = assemble_ios_framework_slice(
            &fw_root,
            NV_APP_FRAMEWORK_NAME,
            &framework_bundle_id,
            &info.package_version,
            opts.build_number.as_deref(),
            min_ios,
            "iPhoneOS",
            &dylib,
        )?;
        if release && cfg!(target_os = "macos") {
            let bin = fw.join(NV_APP_FRAMEWORK_NAME);
            let dsym_root = out_dir.join("FrameworkDSYMs");
            fs::create_dir_all(&dsym_root)
                .map_err(|e| format!("failed to create '{}': {e}", dsym_root.display()))?;
            let dsym = dsym_root.join(format!("{NV_APP_FRAMEWORK_NAME}.framework.dSYM"));
            if dsym.exists() {
                let _ = fs::remove_dir_all(&dsym);
            }
            run_checked(
                "dsymutil",
                &[bin.display().to_string(), "-o".to_owned(), dsym.display().to_string()],
            )?;
            run_checked("strip", &["-x".to_owned(), bin.display().to_string()])?;
        }
        if let Some(clip) = manifest.apple.app_clip.as_ref()
            && clip_distinct_fw
        {
            let clip_spec = ios_device_app_clip_cdylib_spec(
                app,
                clip_crate,
                clip,
                clip_profile,
                features,
                Some(&sdkroot),
                min_ios,
            );
            let clip_rustc_args = if clip_profile.is_size_opt() {
                ios_dynamic_framework_rustc_args(NV_APP_FRAMEWORK_NAME, release)
            } else {
                ios_device_app_clip_rustc_args(NV_APP_FRAMEWORK_NAME, clip, release)
            };
            println!(
                "==> Building App Clip cdylib '{}' ({IOS_DEVICE_RUST_TARGET}, min_ios={min_ios})...",
                clip_spec.package
            );
            let clip_dylib = build_artifact_with_rustc_args(&clip_spec, &clip_rustc_args)?;
            let clip_fw_root = out_dir.join("ClipFrameworks");
            let clip_fw_id = format!("{}.nvapp", manifest.resolved_app_clip_id(&info));
            let clip_fw = assemble_ios_framework_slice(
                &clip_fw_root,
                NV_APP_FRAMEWORK_NAME,
                &clip_fw_id,
                &info.package_version,
                opts.build_number.as_deref(),
                min_ios,
                "iPhoneOS",
                &clip_dylib,
            )?;
            if release && cfg!(target_os = "macos") {
                let bin = clip_fw.join(NV_APP_FRAMEWORK_NAME);
                let dsym_root = out_dir.join("ClipFrameworkDSYMs");
                fs::create_dir_all(&dsym_root)
                    .map_err(|e| format!("failed to create '{}': {e}", dsym_root.display()))?;
                let dsym = dsym_root.join(format!("{NV_APP_FRAMEWORK_NAME}.framework.dSYM"));
                if dsym.exists() {
                    let _ = fs::remove_dir_all(&dsym);
                }
                run_checked(
                    "dsymutil",
                    &[bin.display().to_string(), "-o".to_owned(), dsym.display().to_string()],
                )?;
                run_checked("strip", &["-x".to_owned(), bin.display().to_string()])?;
            }
        }
        (Some(fw), None, None)
    };
    let keep_main_dsym = release && !opts.pair_only && !static_link;
    let keep_clip_dsym = keep_main_dsym && manifest.apple.app_clip.is_some() && clip_distinct_fw;
    crate::build::hygiene::privacy::reconcile_framework_dsym_dirs(out_dir, keep_main_dsym, keep_clip_dsym)?;

    let (merged_host_lib, link_manifest) = ensure_ios_static_host(
        sdk_root,
        &app.target_directory,
        "iphoneos",
        IOS_DEVICE_RUST_TARGET,
        profile,
        wire_enabled,
        &app.host_modules,
        min_ios,
        &sdkroot,
        static_app_lib.as_ref().map(BuiltStaticAppLib::as_cache_input),
    )?;

    let host_lib_dest = out_dir.join("HostLibs").join("iphoneos").join("libnv_ios_host.a");
    if let Some(p) = host_lib_dest.parent() {
        fs::create_dir_all(p).map_err(|e| format!("failed to create '{}': {e}", p.display()))?;
    }
    fs::copy(&merged_host_lib, &host_lib_dest).map_err(|e| {
        format!("failed to copy '{}' -> '{}': {e}", merged_host_lib.display(), host_lib_dest.display())
    })?;

    let sim_cached = ios_static_host_cache_dir(
        &app.target_directory,
        "iphonesimulator",
        profile,
        wire_enabled,
        static_app_lib.as_ref().map(|s| s.cache_key.as_str()),
        min_ios,
        &app.host_modules,
    )
    .join("libnv_ios_host.a");
    if sim_cached.is_file() {
        let sim_dest = out_dir.join("HostLibs").join("iphonesimulator").join("libnv_ios_host.a");
        if let Some(p) = sim_dest.parent() {
            let _ = fs::create_dir_all(p);
        }
        let _ = fs::copy(&sim_cached, &sim_dest);
    }

    let resolved_clip_mods = match (clip_crate, manifest.apple.app_clip.as_ref()) {
        (Some(cc), _) => Some(cc.host_modules.clone()),
        (None, Some(clip)) => Some(resolve_app_clip_host_modules(
            app,
            manifest,
            clip,
            BuildTarget::Ios,
            features,
            Some(sdk_root.path()),
            &app.manifest_dir,
        )?),
        (None, None) => None,
    };
    let clip_needs_distinct_host = manifest.apple.app_clip.is_some()
        && (resolved_clip_mods
            .as_deref()
            .is_some_and(|mods| mods != app.host_modules.as_slice())
            || clip_static_app_lib.is_some()
            || clip_profile != profile);
    let clip_link_manifest = if clip_needs_distinct_host {
        let clip_mods = resolved_clip_mods.as_deref().unwrap_or(&app.host_modules);
        let eff_clip_static = clip_static_app_lib.as_ref().or(static_app_lib.as_ref());
        let (clip_merged_lib, clip_manifest) = ensure_ios_static_host(
            sdk_root,
            &app.target_directory,
            "iphoneos",
            IOS_DEVICE_RUST_TARGET,
            clip_profile,
            wire_enabled,
            clip_mods,
            min_ios,
            &sdkroot,
            eff_clip_static.map(BuiltStaticAppLib::as_cache_input),
        )?;
        let clip_host_dest = out_dir
            .join("HostLibs")
            .join("iphoneos")
            .join("libnv_ios_clip_host.a");
        if let Some(p) = clip_host_dest.parent() {
            fs::create_dir_all(p)
                .map_err(|e| format!("failed to create '{}': {e}", p.display()))?;
        }
        fs::copy(&clip_merged_lib, &clip_host_dest).map_err(|e| {
            format!(
                "failed to copy '{}' -> '{}': {e}",
                clip_merged_lib.display(),
                clip_host_dest.display()
            )
        })?;
        let clip_sim_cached = ios_static_host_cache_dir(
            &app.target_directory,
            "iphonesimulator",
            clip_profile,
            wire_enabled,
            eff_clip_static.map(|s| s.cache_key.as_str()),
            min_ios,
            clip_mods,
        )
        .join("libnv_ios_host.a");
        if clip_sim_cached.is_file() {
            let sim_dest = out_dir
                .join("HostLibs")
                .join("iphonesimulator")
                .join("libnv_ios_clip_host.a");
            if let Some(p) = sim_dest.parent() {
                let _ = fs::create_dir_all(p);
            }
            let _ = fs::copy(&clip_sim_cached, &sim_dest);
        }
        Some(clip_manifest)
    } else {
        None
    };

    let env_team = env::var("NV_SIGN_APPLE_TEAM_ID")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| env::var("NV_APPLE_TEAM_ID").ok());
    let manifest_team = manifest
        .signing
        .apple
        .team_id
        .as_deref()
        .or(manifest.apple.team_id.as_deref());
    let (team_id, discovered_teams) = resolve_apple_team_id(
        opts.team_id.as_deref(),
        env_team.as_deref(),
        manifest_team,
        true,
    )?;

    let (pruned_main, main_prune_report) = crate::build::hygiene::permissions::prune_unreachable_permissions(
        manifest, &app.host_modules, &app.module_permissions, wire_enabled,
    );
    if let Some(msg) = main_prune_report.summary_line() { println!("==> iOS packaging hygiene: {msg}"); }
    crate::build::hygiene::permissions::verify_apple_purpose_strings(
        &pruned_main, &app.host_modules, &app.module_permissions,
    )?;
    let mut info_plist_xml = if !release || opts.pair_only {
        pruned_main.emit_ios_sim_info_plist(&info)
    } else {
        pruned_main.emit_ios_info_plist(&info)
    };
    info_plist_xml = apply_plist_build_number(&info_plist_xml, opts.build_number.as_deref());
    if let Some(uri) = opts.pair_uri.as_deref().map(str::trim).filter(|s| !s.is_empty())
        && let Some(pos) = info_plist_xml.rfind("</dict>")
    {
        let escaped = nativeview_codegen::xml_escape(uri);
        info_plist_xml.insert_str(
            pos,
            &format!("  <key>NvPairURI</key>\n  <string>{escaped}</string>\n"),
        );
    }
    let entitlements_xml = pruned_main.emit_ios_entitlements_plist_with_team(team_id.as_deref());

    let clip_exe = manifest.apple.app_clip.as_ref().map(|_| manifest.resolved_app_clip_executable(&info));
    let clip_disp = manifest.apple.app_clip.as_ref().map(|_| manifest.resolved_app_clip_name(&info));
    let clip_bid = manifest.apple.app_clip.as_ref().map(|_| manifest.resolved_app_clip_id(&info));
    let clip_fw_bid = clip_bid.as_deref().map(|id| format!("{id}.nvapp"));
    let clip_manifest_path = clip_crate.map_or(app.manifest_path.as_path(), |cc| cc.manifest_path.as_path());
    let clip_pkg = manifest.apple.app_clip.as_ref().map(|c| {
        clip_crate.map(|cc| cc.package_name.clone()).or_else(|| c.package.clone()).unwrap_or_else(|| app.package_name.clone())
    });
    let clip_lib = manifest.apple.app_clip.as_ref().map(|c| {
        clip_crate.map(|cc| cc.lib_name.clone()).or_else(|| c.package.as_deref().map(|p| p.replace('-', "_"))).unwrap_or_else(|| app.lib_name.clone())
    });
    let clip_mods_slice = resolved_clip_mods.as_deref().unwrap_or(&app.host_modules);
    let clip_mod_perms = manifest.apple.app_clip.as_ref().map(|_| {
        super::clip::effective_app_clip_module_permissions(app, clip_mods_slice, clip_crate)
    });
    let clip_mod_perms_slice: &[nativeview_cli::manifest::ModulePermission] =
        clip_mod_perms.as_deref().unwrap_or(&[]);
    let clip_plist = manifest.apple.app_clip.as_ref().map(|_| -> Result<Option<String>, String> {
        let clip_manifest = if clip_mod_perms_slice != app.module_permissions.as_slice() {
            NvManifest::load_for_app(&app.manifest_dir, clip_mod_perms_slice)
                .map_err(|e| e.to_string())?
        } else {
            manifest.clone()
        };
        let (pruned_clip, _) = crate::build::hygiene::permissions::prune_unreachable_permissions(
            &clip_manifest, clip_mods_slice, clip_mod_perms_slice, wire_enabled,
        );
        crate::build::hygiene::permissions::verify_apple_purpose_strings(&pruned_clip, clip_mods_slice, clip_mod_perms_slice)?;
        let raw = if !release || opts.pair_only {
            pruned_clip.emit_ios_app_clip_sim_info_plist(&info)
        } else {
            pruned_clip.emit_ios_app_clip_info_plist(&info)
        };
        Ok(raw.map(|xml| apply_plist_build_number(&xml, opts.build_number.as_deref())))
    }).transpose()?.flatten();
    let clip_ent = manifest.emit_ios_app_clip_entitlements_plist_for_xcode(&info);
    let main_privacy_xml =
        crate::build::hygiene::privacy::render_apple_privacy_manifest_xml(&app.host_modules);
    let clip_privacy_xml = manifest
        .apple
        .app_clip
        .as_ref()
        .map(|_| crate::build::hygiene::privacy::render_apple_privacy_manifest_xml(clip_mods_slice));
    let main_assets = manifest.resolved_assets(false);
    crate::build::assets_stage::stage_assets(&crate::build::assets_stage::AssetStageSpec {
        manifest_dir: &app.manifest_dir, bundle_root: out_dir, cdn_out_dir: out_dir,
        assets: &main_assets, bundle_is_assets_dir: false,
    })?;
    crate::build::package::updater_config::stage_updater_config_if_needed(
        manifest, &info, Some("ios"), Some("arm64"), &app.host_modules, out_dir,
    )?;
    validate::validate_ios_device_link_manifest(&link_manifest)?;
    let main_extra_fws = validate::reconcile_ios_framework_dir(
        &out_dir.join("Frameworks"),
        &link_manifest.framework_bundles,
        !opts.pair_only && !static_link,
    )?;
    let clip_extra_fws = if manifest.apple.app_clip.is_some() {
        let bundles = if let Some(cm) = clip_link_manifest.as_ref() {
            validate::validate_ios_device_link_manifest(cm)?;
            &cm.framework_bundles
        } else {
            &link_manifest.framework_bundles
        };
        validate::reconcile_ios_framework_dir(
            &out_dir.join("ClipFrameworks"), bundles, !opts.pair_only && !static_link && clip_distinct_fw,
        )?
    } else {
        Vec::new()
    };
    validate::validate_ios_device_staging_frameworks(out_dir)?;
    let clip_assets_stage_rel = if manifest.apple.app_clip.as_ref().is_some_and(|c| c.assets.is_some()) {
        let clip_stage_dir = out_dir.join("clip-assets-stage");
        let clip_assets = manifest.resolved_assets(true);
        crate::build::assets_stage::stage_assets(&crate::build::assets_stage::AssetStageSpec {
            manifest_dir: &app.manifest_dir, bundle_root: &clip_stage_dir, cdn_out_dir: &clip_stage_dir,
            assets: &clip_assets, bundle_is_assets_dir: false,
        })?;
        Some("clip-assets-stage")
    } else {
        let stale_clip_stage = out_dir.join("clip-assets-stage");
        if stale_clip_stage.is_dir() {
            fs::remove_dir_all(&stale_clip_stage)
                .map_err(|e| format!("failed to remove stale '{}': {e}", stale_clip_stage.display()))?;
        }
        None
    };

    let missing = |what: &str| format!("[app_clip] is configured but its {what} could not be resolved");
    let app_clip_spec = manifest.apple.app_clip.as_ref().map(|clip| -> Result<_, String> {
        let (clip_host_lib_name, clip_fws, clip_flags) = match clip_link_manifest.as_ref() {
            Some(cm) => ("libnv_ios_clip_host.a", cm.frameworks.as_slice(), cm.link_flags.as_slice()),
            None => ("libnv_ios_host.a", link_manifest.frameworks.as_slice(), link_manifest.link_flags.as_slice()),
        };
        let (clip_ndf, clip_feats) =
            clip_merged_features.as_ref().ok_or_else(|| missing("feature set"))?;
        Ok(IosAppClipXcodeSpec {
            executable: clip_exe.as_deref().ok_or_else(|| missing("executable"))?,
            display_name: clip_disp.as_deref().ok_or_else(|| missing("display name"))?,
            bundle_id: clip_bid.as_deref().ok_or_else(|| missing("bundle id"))?,
            info_plist_xml: clip_plist.as_deref().ok_or_else(|| missing("Info.plist"))?,
            entitlements_xml: clip_ent.as_deref().ok_or_else(|| missing("entitlements"))?,
            invocation_url: opts.clip_url.as_deref().or(clip.invocation_url.as_deref()),
            app_manifest_path: clip_manifest_path,
            app_package_name: clip_pkg.as_deref().ok_or_else(|| missing("package"))?,
            app_lib_name: clip_lib.as_deref().ok_or_else(|| missing("library name"))?,
            no_default_features: *clip_ndf,
            features: clip_feats,
            profile: clip.profile.as_deref().or_else(|| clip_profile.is_size_opt().then_some("nv-size")),
            distinct_framework: clip_distinct_fw,
            framework_bundle_id: clip_fw_bid.as_deref().ok_or_else(|| missing("framework bundle id"))?,
            host_lib_name: clip_host_lib_name,
            frameworks: clip_fws,
            link_flags: clip_flags,
            extra_framework_bundles: &clip_extra_fws,
            privacy_manifest_xml: clip_privacy_xml.as_deref(),
            assets_stage_rel_dir: clip_assets_stage_rel,
        })
    })
    .transpose()?;

    println!("==> Generating {executable}.xcodeproj...");
    let xcode_out = emit_ios_xcode_project(&IosXcodeProjectSpec {
        out_dir,
        executable: &executable,
        display_name: &display_name,
        bundle_id: &bundle_id,
        version: &info.package_version,
        build_number: opts.build_number.as_deref(),
        min_ios,
        team_id: team_id.as_deref(),
        info_plist_xml: &info_plist_xml,
        entitlements_xml: entitlements_xml.as_deref(),
        pair_only: opts.pair_only,
        static_app: static_link,
        frameworks: &link_manifest.frameworks,
        link_flags: &link_manifest.link_flags,
        extra_framework_bundles: &main_extra_fws,
        privacy_manifest_xml: Some(&main_privacy_xml),
        app_manifest_path: &app.manifest_path,
        app_package_name: &app.package_name,
        app_lib_name: &app.lib_name,
        cargo_target_dir: &app.target_directory,
        framework_bundle_id: &framework_bundle_id,
        app: &manifest.app,
        app_clip: app_clip_spec,
        size_opt: profile.is_size_opt(),
    })?;

    if opts.open_xcode {
        println!("==> Opening {} in Xcode...", xcode_out.xcodeproj_dir.display());
        let _ = Command::new("open").arg(&xcode_out.xcodeproj_dir).status();
    }

    if opts.submit && manifest.resolved_testflight_internal_only() {
        return Err("--submit cannot be combined with testflight_internal_only = true (App Store submission conflicts with TestFlight internal-testing-only exports)".to_owned());
    }
    if opts.xcode_only {
        return Ok(IosDeviceBuildOutput {
            xcodeproj_dir: xcode_out.xcodeproj_dir,
            app_bundle: None,
            archive_path: None,
            export_dir: None,
            ipa_path: None,
            uploaded: false,
            submission_id: None,
            framework_dir,
            bundle_id: if opts.app_clip { clip_bid.unwrap_or(bundle_id) } else { bundle_id },
            team_id,
        });
    }

    let Some(resolved_team) = team_id.clone() else {
        let hint = if discovered_teams.len() > 1 {
            format!(
                "multiple Apple signing teams found in keychain ({}); pass `--team <TEAM_ID>`, set `NV_APPLE_TEAM_ID`, or add `[apple] team_id = \"...\"` to `nativeview.toml`",
                discovered_teams.join(", ")
            )
        } else {
            "no Apple Development signing team found; sign in via Xcode -> Settings -> Accounts and pass `--team <TEAM_ID>` (or set `[apple] team_id` in `nativeview.toml`)".to_owned()
        };
        return Err(format!(
            "cannot sign physical iOS app without an Apple Team ID: {hint}.\n\
             Xcode project generated at: {}\n\
             Tip: run `open {}` (or pass `--xcode-only --open`) to pick your Team in Xcode -> Signing & Capabilities and press Cmd+R.",
            xcode_out.xcodeproj_dir.display(),
            xcode_out.xcodeproj_dir.display(),
        ));
    };

    let scheme_name = if opts.app_clip {
        clip_exe.as_deref().unwrap_or(&executable)
    } else {
        &executable
    };
    let parent_bundle_id = bundle_id.clone();
    let result_bundle_id = if opts.app_clip {
        clip_bid.unwrap_or(bundle_id)
    } else {
        bundle_id
    };
    let config = if release { "Release" } else { "Debug" };
    let effective_upload = opts.upload || opts.submit;
    let effective_archive = opts.archive || opts.export_method.is_some() || effective_upload;

    if effective_archive {
        xcodebuild::run_xcodebuild_archive_and_export(
            out_dir, &xcode_out.xcodeproj_dir, scheme_name, config, &resolved_team,
            &parent_bundle_id, &result_bundle_id, clip_exe.as_deref(), &info.package_version,
            manifest.apple.app_store_id.clone(), manifest.resolved_testflight_internal_only(),
            framework_dir, team_id, opts,
        )
    } else {
        xcodebuild::run_xcodebuild_device_build(
            out_dir,
            &xcode_out.xcodeproj_dir,
            scheme_name,
            config,
            &resolved_team,
            &result_bundle_id,
            clip_exe.as_deref(),
            framework_dir,
            team_id,
            opts,
        )
    }
}
